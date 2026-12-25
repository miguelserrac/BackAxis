//! What each tool does.
//!
//! It wraps the engine and the candles stored locally and adds what an automated client needs:
//! strict validation (unknown or out-of-range strategy parameters are refused instead of
//! adjusted), limits on the size of the jobs and on the downloads, and compact answers.

use std::collections::VecDeque;
use std::sync::{Arc, Condvar, LazyLock, Mutex, PoisonError};
use std::time::{Duration, Instant};

use backaxis_engine::backtest::{run_backtest, run_compare};
use backaxis_engine::context::Context;
use backaxis_engine::frame::Frame;
use backaxis_engine::host::{Host, Query};
use backaxis_engine::logbook::RunLog;
use backaxis_engine::montecarlo::monte_carlo;
use backaxis_engine::num::{mean, parse_py_float, py_repr, py_str, std};
use backaxis_engine::optimizer::{axis_values, run_optimization, CELL_METRICS};
use backaxis_engine::portfolio::run_portfolio;
use backaxis_engine::scanner::run_scan;
use backaxis_engine::schemas::{
    backtest_model, BacktestRequest, CompareRequest, GridAxis, MonteCarloRequest, OptimizeRequest, PortfolioRequest,
    Request, ScanRequest, WalkForwardRequest,
};
use backaxis_engine::strategies::{Params, Strategy};
use backaxis_engine::validate::Object;
use backaxis_engine::walkforward::walk_forward;
use backaxis_engine::{assets, quality, timeframe, Error, Result};
use chrono::NaiveDate;
use regex::Regex;
use serde::de::DeserializeOwned;
use serde_json::{json, Value};

use super::settings::McpSettingsStore;
use super::summary::{
    compact, describe_param, explain, iso, optimization_warnings, pick, rows, trade_row, trade_summary, warnings,
    METRICS,
};
use super::tools::TOOLS;
use super::Activity;
use crate::events::EventHub;
use crate::runs::RunStore;
use crate::services::Services;

/// Limits that depend on more than one argument. The rest are in the schemas of the tools.
#[derive(Debug, Clone)]
pub struct Limits {
    pub combinations: usize,
    pub compare_runs: usize,
    /// Combinations × folds of a walk-forward analysis.
    pub evaluations: usize,
    pub concurrent_jobs: usize,
    /// Network downloads allowed per window. Candles in the cache are free.
    pub downloads: usize,
    pub download_window: Duration,
}

impl Default for Limits {
    fn default() -> Self {
        Limits {
            combinations: 400,
            compare_runs: 8,
            evaluations: 1200,
            concurrent_jobs: 2,
            downloads: 20,
            download_window: Duration::from_secs(300),
        }
    }
}

/// Sliding window of network downloads.
struct Budget {
    limit: usize,
    window: Duration,
    used: Mutex<VecDeque<Instant>>,
}

impl Budget {
    fn spend(&self, symbol: &str, timeframe: &str) -> Result<()> {
        let now = Instant::now();
        let mut used = self.used.lock().unwrap_or_else(PoisonError::into_inner);
        while used.front().is_some_and(|t| now - *t > self.window) {
            used.pop_front();
        }
        if used.len() >= self.limit {
            let oldest = used.front().map_or(Duration::ZERO, |t| now - *t);
            let (limit, window) = (self.limit, self.window.as_secs());
            let wait = (self.window - oldest).as_secs() + 1;
            return Err(Error::data(format!(
                "Download limit reached ({limit} downloads per {window} s) while fetching {symbol} {timeframe}. \
                 Cached data is still available; retry in about {wait} s."
            )));
        }
        used.push_back(now);
        Ok(())
    }
}

/// Heavy jobs that may run at the same time.
struct Slots {
    free: Mutex<usize>,
    released: Condvar,
}

pub struct Slot<'a>(&'a Slots);

impl Slots {
    fn take(&self, wait: Duration) -> Option<Slot<'_>> {
        let free = self.free.lock().unwrap_or_else(PoisonError::into_inner);
        let (mut free, _) =
            self.released.wait_timeout_while(free, wait, |n| *n == 0).unwrap_or_else(PoisonError::into_inner);
        (*free > 0).then(|| {
            *free -= 1;
            Slot(self)
        })
    }
}

impl Drop for Slot<'_> {
    fn drop(&mut self) {
        *self.0.free.lock().unwrap_or_else(PoisonError::into_inner) += 1;
        self.0.released.notify_one();
    }
}

/// The open application, which shows the runs of the clients.
pub struct Live {
    pub events: Arc<EventHub>,
    pub settings: Arc<McpSettingsStore>,
}

pub struct McpService {
    services: Arc<Services>,
    runs: Arc<RunStore>,
    live: Option<Live>,
    limits: Limits,
    budget: Arc<Budget>,
    slots: Slots,
    pub activity: Activity,
}

/// Fields of a backtest that `advanced` may not set.
const RESERVED: [&str; 9] =
    ["symbol", "timeframe", "start", "end", "strategy", "params", "custom_spec", "refresh", "label"];

static PRESETS: LazyLock<Value> =
    LazyLock::new(|| serde_json::from_str(include_str!("presets.json")).expect("presets.json is valid"));

fn fail<T>(msg: impl Into<String>) -> Result<T> {
    Err(Error::value(msg))
}

fn is_set(v: &Value) -> bool {
    !v.is_null() && *v != ""
}

fn text<'a>(args: &'a Object, key: &str) -> &'a str {
    args.get(key).and_then(Value::as_str).unwrap_or_default()
}

fn take(args: &mut Object, key: &str) -> Value {
    args.remove(key).unwrap_or(Value::Null)
}

fn parse<T: DeserializeOwned>(v: Value) -> Result<T> {
    serde_json::from_value(v).map_err(|e| Error::Internal(e.to_string()))
}

fn check_symbol(symbol: &str) -> Result<String> {
    static VALID: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^(CSV:[A-Za-z0-9 _.\-]{1,64}|[A-Za-z0-9^=._\-/]{1,32})$").expect("the pattern is valid")
    });
    let clean = symbol.trim();
    if !VALID.is_match(clean) {
        return fail(format!("Invalid symbol '{symbol}'. Examples: AAPL, SPY, ^GSPC, EURUSD=X, BTC/USDT."));
    }
    Ok(clean.to_string())
}

fn check_symbols(symbols: &[Value]) -> Result<Vec<String>> {
    symbols.iter().map(|s| check_symbol(s.as_str().unwrap_or_default())).collect()
}

/// Checks the dates `start` and `end` of the arguments. An empty one becomes null.
fn check_dates(args: &mut Object) -> Result<()> {
    static FORMAT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[0-9]{4}-[0-9]{2}-[0-9]{2}$").expect("valid"));
    for name in ["start", "end"] {
        let date = text(args, name);
        if date.is_empty() {
            args.insert(name.into(), Value::Null);
            continue;
        }
        if !FORMAT.is_match(date) {
            return fail(format!("{name} must be an ISO date (YYYY-MM-DD), got '{date}'."));
        }
        if NaiveDate::parse_from_str(date, "%Y-%m-%d").is_err() {
            return fail(format!("{name} is not a valid date: '{date}'."));
        }
        if !("1970-01-01"..="2100-01-01").contains(&date) {
            return fail(format!("{name} is out of range: '{date}'."));
        }
    }
    let (start, end) = (text(args, "start"), text(args, "end"));
    if !start.is_empty() && !end.is_empty() && start >= end {
        return fail("start must be before end.");
    }
    Ok(())
}

/// Strict validation: unknown keys, wrong types and values out of range are errors.
fn check_params(strategy: &Strategy, mut params: Params) -> Result<Params> {
    let mut unknown: Vec<&str> = params.keys().map(String::as_str).filter(|k| strategy.param(k).is_none()).collect();
    if !unknown.is_empty() {
        unknown.sort_unstable();
        let mut valid = strategy.params.iter().map(|p| p.key.as_str()).collect::<Vec<_>>().join(", ");
        if valid.is_empty() {
            valid = "none".into();
        }
        let (id, unknown) = (&strategy.id, unknown.join(", "));
        return fail(format!("Unknown parameter(s) for '{id}': {unknown}. Valid: {valid}."));
    }
    for (key, value) in &mut params {
        let Some(p) = strategy.param(key) else { continue };
        if p.kind == "choice" {
            let options = p.options.as_deref().unwrap_or_default();
            if !options.contains(&py_str(value)) {
                let (options, value) = (py_repr(&json!(options)), py_str(value));
                return fail(format!("{key} must be one of {options}, got '{value}'."));
            }
            continue;
        }
        let number = match &*value {
            Value::String(s) => parse_py_float(s),
            other => other.as_f64(),
        };
        let Some(x) = number else {
            return fail(format!("{key} must be a number, got '{}'.", py_str(value)));
        };
        if !x.is_finite() {
            return fail(format!("{key} must be a finite number."));
        }
        let shown = if value.is_string() { py_str(&json!(x)) } else { py_str(value) };
        if p.kind == "int" && x.fract() != 0.0 {
            return fail(format!("{key} must be an integer, got {shown}."));
        }
        if p.min.as_f64().is_some_and(|min| x < min) {
            return fail(format!("{key} must be >= {}, got {shown}.", py_str(&p.min)));
        }
        if p.max.as_f64().is_some_and(|max| x > max) {
            return fail(format!("{key} must be <= {}, got {shown}.", py_str(&p.max)));
        }
        *value = if p.kind == "int" { json!(x as i64) } else { json!(x) };
    }
    match strategy.validate(&strategy.resolve_params(&params)?)? {
        Some(problem) => fail(problem),
        None => Ok(params),
    }
}

/// Text of an error for the client: `field: problem` for each field of an invalid request.
fn message(e: &Error) -> String {
    let Error::Validation { errors, .. } = e else {
        return e.to_string();
    };
    let parts = errors.iter().map(|e| {
        let loc: Vec<String> = e.loc.iter().map(|p| p.as_str().map_or_else(|| p.to_string(), Into::into)).collect();
        let msg = e.msg.strip_prefix("Value error, ").unwrap_or(&e.msg);
        if loc.is_empty() {
            msg.to_string()
        } else {
            format!("{}: {msg}", loc.join("."))
        }
    });
    parts.collect::<Vec<_>>().join("; ")
}

fn without_histogram(v: &Value) -> Value {
    let mut out = v.clone();
    if let Some(m) = out.as_object_mut() {
        m.shift_remove("hist");
    }
    out
}

/// Strategies and their parameters chosen in a list.
fn choices(v: Value) -> Vec<Object> {
    match v {
        Value::Array(a) => a.into_iter().filter_map(|c| c.as_object().cloned()).collect(),
        _ => Vec::new(),
    }
}

fn descending(a: f64, b: f64) -> std::cmp::Ordering {
    b.partial_cmp(&a).unwrap_or(std::cmp::Ordering::Equal)
}

fn unique(symbols: impl IntoIterator<Item = String>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for s in symbols {
        if !out.contains(&s) {
            out.push(s);
        }
    }
    out
}

impl McpService {
    pub fn new(services: Arc<Services>, runs: Arc<RunStore>, live: Option<Live>, limits: Limits) -> Self {
        let budget = Budget { limit: limits.downloads, window: limits.download_window, used: Mutex::default() };
        McpService {
            services,
            runs,
            live,
            slots: Slots { free: Mutex::new(limits.concurrent_jobs), released: Condvar::new() },
            budget: Arc::new(budget),
            limits,
            activity: Activity::default(),
        }
    }

    /// Runs a tool. The error is the text for the client.
    pub fn call(&self, name: &str, arguments: Object) -> std::result::Result<Value, String> {
        let Some(tool) = TOOLS.iter().find(|t| t.name() == name) else {
            return Err(format!("Unknown tool: {name}"));
        };
        let failed = |e: String| format!("Error executing tool {name}: {e}");
        let args = tool.arguments(arguments).map_err(failed)?;
        let budget = self.budget.clone();
        let guard = Arc::new(move |symbol: &str, tf: &str| budget.spend(symbol, tf));
        let context = Context { fetch_guard: Some(guard), ..Context::default() };
        let result = context.enter(|| self.run(name, args));
        let error = result.as_ref().err().map(message);
        self.record(name, error.as_deref());
        match result {
            // The details of an unexpected failure stay in the log.
            Err(Error::Internal(e)) => {
                log::error!("MCP tool {name} failed: {e}");
                Err(format!("Error executing tool {name}"))
            }
            Err(_) => Err(failed(error.unwrap_or_default())),
            Ok(v) => Ok(compact(v, 4)),
        }
    }

    fn run(&self, name: &str, args: Object) -> Result<Value> {
        match name {
            "list_strategies" => self.list_strategies(),
            "list_cached_tickers" => self.list_cached_tickers(&args),
            "get_market_data_summary" => self.market_data_summary(args),
            "run_backtest" => self.backtest(args),
            "compare_strategies" => self.compare(args),
            "optimize_parameters" => self.optimize(args),
            "get_trade_log" => self.trade_log(&args),
            "run_monte_carlo" => self.monte_carlo(args),
            "run_walk_forward" => self.walk_forward(args),
            "run_signal_scanner" => self.scan(args),
            "run_portfolio_backtest" => self.portfolio(args),
            _ => Err(Error::Internal(format!("tool {name} has no implementation"))),
        }
    }

    fn record(&self, tool: &str, error: Option<&str>) {
        let calls = self.activity.record(tool, error);
        if let Some(live) = &self.live {
            live.events.publish("mcp_activity", &json!({"tool": tool, "ok": error.is_none(), "calls": calls}));
        }
    }

    /// Reserves one of the slots for heavy jobs.
    pub fn slot(&self) -> Result<Slot<'_>> {
        self.slots.take(Duration::from_secs(1)).ok_or_else(|| {
            let n = self.limits.concurrent_jobs;
            Error::value(format!("BackAxis is busy with {n} heavy jobs; retry when they finish."))
        })
    }

    // ---------------------------------------------------------- requests

    fn strategy(&self, id: &str) -> Result<Strategy> {
        self.services.strategy(id, None).map_err(|e| match e {
            Error::Value(m) => Error::value(format!("{m}. Call list_strategies for valid ids.")),
            other => other,
        })
    }

    /// Settings of the previous run named by `run_id`.
    fn base_run(&self, args: &mut Object) -> Result<Object> {
        let id = take(args, "run_id");
        let Some(id) = id.as_str().filter(|id| !id.is_empty()) else {
            return Ok(Object::new());
        };
        let Some(run) = self.runs.get(id) else {
            let kept = self.runs.ids().len();
            return fail(format!("Run '{id}' not found (only the {kept} most recent runs are kept)."));
        };
        Ok(run["request"].as_object().cloned().unwrap_or_default())
    }

    /// Request of a backtest: the base run, then the preset, then `advanced`, then the arguments.
    fn request(&self, mut args: Object, base: Object) -> Result<BacktestRequest> {
        let mut fields = base;
        let preset = take(&mut args, "preset");
        let preset = rows(&PRESETS).iter().find(|p| p["id"] == preset);
        fields.extend(preset.and_then(|p| p["fields"].as_object()).cloned().unwrap_or_default());
        if let Value::Object(advanced) = take(&mut args, "advanced") {
            let known = backtest_model().fields;
            let allowed = |k: &str| !RESERVED.contains(&k) && known.iter().any(|f| f.name == k);
            let mut bad: Vec<&str> = advanced.keys().map(String::as_str).filter(|k| !allowed(k)).collect();
            if !bad.is_empty() {
                bad.sort_unstable();
                return fail(format!("Unknown or reserved field(s) in advanced: {}.", bad.join(", ")));
            }
            fields.extend(advanced);
        }
        let oos_ratio = take(&mut args, "oos_ratio").as_f64();
        fields.extend(args.into_iter().filter(|(_, v)| !v.is_null()));
        if let Some(ratio) = oos_ratio {
            fields.insert("oos_mode".into(), json!(if ratio <= 0.0 { "none" } else { "ratio" }));
            if ratio > 0.0 {
                fields.insert("oos_ratio".into(), json!(ratio));
            }
        }
        let symbol = check_symbol(text(&fields, "symbol"))?;
        fields.insert("symbol".into(), json!(symbol));
        check_dates(&mut fields)?;
        let id = fields.get("strategy").and_then(Value::as_str).unwrap_or("ma_cross");
        let strategy = self.strategy(id)?;
        let params = take(&mut fields, "params").as_object().cloned().unwrap_or_default();
        fields.insert("params".into(), check_params(&strategy, params)?.into());
        fields.shift_remove("custom_spec");
        fields.shift_remove("refresh");
        BacktestRequest::parse(&fields.into())
    }

    /// Axes of a grid search and its number of combinations.
    fn grid(&self, base: &BacktestRequest, x: Value, y: Value) -> Result<(GridAxis, Option<GridAxis>, usize)> {
        let strategy = self.strategy(&base.strategy)?;
        let (x, y): (GridAxis, Option<GridAxis>) = (parse(x)?, parse(y)?);
        if y.as_ref().is_some_and(|y| y.key == x.key) {
            return fail("x and y must be different parameters.");
        }
        let max = self.limits.combinations;
        let mut count = 1;
        for axis in std::iter::once(&x).chain(&y) {
            let key = &axis.key;
            if axis.stop < axis.start {
                return fail(format!("{key}: stop must be >= start."));
            }
            let values = (axis.stop - axis.start) / axis.step + 1.0;
            if values > max as f64 {
                return fail(format!("{key}: too many values ({}); max {max}.", values.trunc()));
            }
            count *= axis_values(&strategy, axis)?.len();
            let limits = strategy.param(key).map(|p| (&p.min, &p.max));
            if let Some((min, max)) = limits {
                if min.as_f64().is_some_and(|m| axis.start < m) || max.as_f64().is_some_and(|m| axis.stop > m) {
                    let (min, max) = (py_str(min), py_str(max));
                    return fail(format!("{key} range must stay within [{min}, {max}]."));
                }
            }
        }
        if count > max {
            return fail(format!(
                "Grid too large ({count} combinations); the MCP limit is {max}. \
                 Use a larger step or a narrower range."
            ));
        }
        Ok((x, y, count))
    }

    // ------------------------------------------------------------- tools

    fn list_strategies(&self) -> Result<Value> {
        let strategies = self.services.strategies()?.into_iter().map(|s| {
            let mut out = pick(&s, &["id", "name", "category", "source", "description"]);
            out.insert("params".into(), rows(&s["params"]).iter().map(describe_param).collect());
            Value::Object(out)
        });
        Ok(json!({
            "strategies": strategies.collect::<Vec<_>>(),
            "presets": rows(&PRESETS).iter().map(|p| pick(p, &["id", "description"])).collect::<Vec<_>>(),
            "timeframes": timeframe::TIMEFRAMES.map(|t| t.0),
            "directions": ["long", "short", "both"],
            "rank_metrics": CELL_METRICS,
        }))
    }

    fn list_cached_tickers(&self, args: &Object) -> Result<Value> {
        let query = text(args, "query").trim().to_lowercase();
        let mut series = self.services.store().list_series()?;
        series.retain(|r| r["symbol"].as_str().is_some_and(|s| s.to_lowercase().contains(&query)));
        let shown = series.iter().take(500).map(|r| {
            json!({
                "symbol": r["symbol"],
                "timeframe": r["timeframe"],
                "source": r["source"],
                "bars": r["rows"],
                "first": iso(&r["first_ts"]),
                "last": iso(&r["last_ts"]),
                "updated": iso(&r["updated_at"]),
            })
        });
        Ok(json!({"count": series.len(), "series": shown.collect::<Vec<_>>()}))
    }

    fn market_data_summary(&self, mut args: Object) -> Result<Value> {
        let symbol = check_symbol(text(&args, "symbol"))?;
        check_dates(&mut args)?;
        let tf = text(&args, "timeframe");
        let [start, end] = ["start", "end"].map(|k| args[k].as_str().map(str::to_string));
        let name = assets::normalize_symbol(&symbol);
        let store = self.services.store();
        let before = store.get_meta(&name, tf)?;
        let log = RunLog::default();
        let query =
            Query { symbol: &symbol, timeframe: tf, start: (&start).into(), end: (&end).into(), ..Query::default() };
        let df = self.services.candles(&query, &log)?;
        let after = store.get_meta(&name, tf)?;
        let updated = |m: &Option<crate::store::SeriesMeta>| m.as_ref().map(|m| m.updated_at);
        let downloaded = after.is_some() && updated(&before) != updated(&after);
        let Some(last) = df.close.last().copied() else {
            return Err(Error::data(format!("No data for {name}")));
        };
        let profile = assets::profile(&symbol, Some(last));
        let mut asset = serde_json::to_value(&profile).unwrap_or_default();
        asset = pick(
            &asset,
            &["asset_class", "currency", "trading_days", "benchmark", "commission_taker", "spread", "slippage"],
        )
        .into();
        let quality = quality::compact(&quality::inspect(&df, Some(tf), Some(profile.asset_class)));
        let mut out = json!({
            "symbol": name,
            "timeframe": tf,
            "source": after.map(|m| m.source),
            "from_cache": !downloaded,
        });
        let prices = price_summary(&df, assets::periods_per_year(&df.ts, profile.trading_days));
        let rest = json!({
            "asset": asset,
            "data_quality": quality,
            "offline": log.is_offline(),
            "warnings": warnings(&log.entries()),
        });
        for (k, v) in [prices, rest].into_iter().filter_map(|v| v.as_object().cloned()).flatten() {
            out[k] = v;
        }
        Ok(out)
    }

    fn backtest(&self, mut args: Object) -> Result<Value> {
        let base = self.base_run(&mut args)?;
        let request = self.request(args, base)?;
        let result = {
            let _slot = self.slot()?;
            run_backtest(&*self.services, &request)?
        };
        let (id, result) = self.runs.add(result);
        let shown = self.announce(&result);
        let request = &result["request"];
        let times = rows(&result["candles"]["t"]);
        let ends = |t: Option<&Value>| t.map_or(Value::Null, iso);
        let split = &result["split"];
        let codes = rows(&result["warnings"]).iter().filter_map(|w| w["code"].as_str());
        let mut engine_warnings = warnings(&result["log"]);
        engine_warnings.truncate(20);
        Ok(json!({
            "run_id": id,
            "symbol": request["symbol"],
            "timeframe": request["timeframe"],
            "strategy": {"id": result["strategy"]["id"], "name": result["strategy"]["name"]},
            "params": request["params"],
            "period": {"start": ends(times.first()), "end": ends(times.last()), "bars": times.len()},
            "asset_class": result["profile"]["asset_class"],
            "currency": result["profile"]["currency"],
            "engine": result["engine"],
            "settings": pick(request, &[
                "initial_capital", "direction", "sizing", "commission_pct", "slippage_pct", "spread_pct",
                "stop_loss_pct", "stop_atr", "take_profit_pct", "trailing_stop_pct", "trailing_atr",
                "max_leverage", "oos_mode", "oos_ratio",
            ]),
            "metrics": result["metrics"],
            "split": split.is_object().then(|| json!({
                "is": pick(&split["is"], &METRICS),
                "oos": pick(&split["oos"], &METRICS),
            })),
            "validation_warnings": codes.map(|c| json!({"code": c, "message": explain(c)})).collect::<Vec<_>>(),
            "engine_warnings": engine_warnings,
            "trades_summary": trade_summary(rows(&result["trades"])),
            "shown_in_app": shown,
            "next": "Use get_trade_log with this run_id for individual trades.",
        }))
    }

    /// Tells the open application about a finished run. True when a window received it.
    fn announce(&self, result: &Value) -> bool {
        let Some(live) = self.live.as_ref().filter(|l| l.settings.get().live_sync) else {
            return false;
        };
        let (request, metrics) = (&result["request"], &result["metrics"]);
        let run = json!({
            "run_ref": result["run_ref"],
            "symbol": request["symbol"],
            "timeframe": request["timeframe"],
            "strategy": request["strategy"],
            "strategy_name": result["strategy"]["name"],
            "total_return_pct": metrics["total_return_pct"],
            "total_trades": metrics["total_trades"],
        });
        live.events.publish("mcp_run", &compact(run, 2));
        live.events.listeners() > 0
    }

    fn compare(&self, mut args: Object) -> Result<Value> {
        let rank_by = take(&mut args, "rank_by");
        let rank_by = rank_by.as_str().unwrap_or("sharpe");
        let mut strategies = choices(take(&mut args, "strategies"));
        let (symbol, symbols) = (take(&mut args, "symbol"), take(&mut args, "symbols"));
        let wanted = match rows(&symbols) {
            [] if is_set(&symbol) => std::slice::from_ref(&symbol),
            several => several,
        };
        let symbols = check_symbols(wanted)?;
        if symbols.is_empty() {
            return fail("Give symbol (one asset) or symbols (several assets).");
        }
        if strategies.is_empty() {
            strategies.push(Object::from_iter([("strategy".to_string(), json!("ma_cross"))]));
        }
        let (total, max) = (symbols.len() * strategies.len(), self.limits.compare_runs);
        if total > max {
            return fail(format!("Too many runs ({total}); the limit is {max} per comparison."));
        }
        let mut runs = Vec::new();
        for symbol in unique(symbols) {
            for choice in &strategies {
                let mut fields = args.clone();
                fields.insert("symbol".into(), json!(symbol));
                fields.extend(choice.iter().filter(|(k, _)| *k != "label").map(|(k, v)| (k.clone(), v.clone())));
                let label = Some(text(choice, "label")).filter(|l| !l.is_empty()).map(str::to_string);
                let label = label.unwrap_or_else(|| format!("{symbol} · {}", text(choice, "strategy")));
                runs.push(BacktestRequest { label: Some(label), ..self.request(fields, Object::new())? });
            }
        }
        let result = {
            let _slot = self.slot()?;
            run_compare(&*self.services, &CompareRequest { runs })
        };
        let (done, failed): (Vec<&Value>, Vec<&Value>) =
            rows(&result["runs"]).iter().partition(|r| r["ok"] == Value::Bool(true));
        let failed: Vec<Object> = failed.into_iter().map(|r| pick(r, &["label", "error"])).collect();
        let mut table: Vec<Object> = done
            .into_iter()
            .map(|r| {
                let mut row = pick(r, &["label", "symbol", "strategy", "params"]);
                row.extend(pick(&r["metrics"], &METRICS));
                row
            })
            .collect();
        let rank = |row: &Object| row.get(rank_by).and_then(Value::as_f64).unwrap_or(f64::NEG_INFINITY);
        table.sort_by(|a, b| descending(rank(a), rank(b)));
        for (i, row) in table.iter_mut().enumerate() {
            row.insert("rank".into(), json!(i + 1));
        }
        Ok(json!({
            "rank_by": rank_by,
            "rows": table,
            "failed": failed,
            "note": "Higher is better for every metric (max_drawdown_pct is negative).",
        }))
    }

    fn optimize(&self, mut args: Object) -> Result<Value> {
        let metric = take(&mut args, "metric").as_str().unwrap_or("sharpe").to_string();
        let top_n = take(&mut args, "top_n").as_u64().unwrap_or(10) as usize;
        let (x, y) = (take(&mut args, "x"), take(&mut args, "y"));
        if args.get("oos_ratio").is_none_or(Value::is_null) {
            // Ranks in-sample and reports out-of-sample unless told otherwise.
            args.insert("oos_ratio".into(), json!(0.3));
        }
        let run = self.base_run(&mut args)?;
        let base = self.request(args, run)?;
        let (x, y, _) = self.grid(&base, x, y)?;
        let request = OptimizeRequest { base, x, y, metric };
        let result = {
            let _slot = self.slot()?;
            run_optimization(&*self.services, &request, None)?
        };
        let OptimizeRequest { base, x, y, metric } = request;
        let score = |c: &Value| c["metrics"][&metric].as_f64();
        let mut valid: Vec<&Value> =
            rows(&result["cells"]).iter().filter(|c| c["valid"] == true && score(c).is_some()).collect();
        valid.sort_by(|a, b| descending(score(a).unwrap_or_default(), score(b).unwrap_or_default()));
        let top = valid.iter().take(top_n).map(|c| {
            let mut params = Object::from_iter([(x.key.clone(), c["x"].clone())]);
            if let Some(y) = &y {
                params.insert(y.key.clone(), c["y"].clone());
            }
            let mut row = json!({"params": params, "is": c["metrics"]});
            if let Some(oos) = c.get("oos") {
                row["oos"] = oos.clone();
            }
            row
        });
        Ok(json!({
            "strategy": base.strategy,
            "symbol": base.symbol,
            "timeframe": base.timeframe,
            "metric": metric,
            "combinations": result["combinations"],
            "valid_combinations": valid.len(),
            "ranking": if result["split"].is_object() { "in-sample" } else { "full period" },
            "base_params": result["base_params"],
            "top": top.collect::<Vec<_>>(),
            "dsr": result["dsr"],
            "pbo": result["pbo"],
            "warnings": optimization_warnings(&valid, &metric, &result),
            "elapsed_ms": result["elapsed_ms"],
        }))
    }

    fn trade_log(&self, args: &Object) -> Result<Value> {
        let id = text(args, "run_id");
        let run = if id.is_empty() { self.runs.latest() } else { self.runs.get(id) };
        let Some(run) = run else {
            let mut msg = if id.is_empty() {
                "No backtest has been run yet; call run_backtest first.".to_string()
            } else {
                format!("Run '{id}' not found.")
            };
            let recent = self.runs.ids();
            if !recent.is_empty() {
                msg += &format!(" Recent run ids: {}.", recent.join(", "));
            }
            return fail(msg);
        };
        let number = |t: &Value, key: &str| t[key].as_f64().unwrap_or_default();
        let filter = text(args, "filter");
        let mut selected: Vec<&Value> = rows(&run["trades"])
            .iter()
            .filter(|t| match filter {
                "wins" => number(t, "pnl") > 0.0,
                "losses" => number(t, "pnl") <= 0.0,
                "long" => t["direction"] == 1,
                "short" => t["direction"] == -1,
                _ => true,
            })
            .collect();
        match text(args, "sort") {
            "pnl" => selected.sort_by(|a, b| descending(number(a, "pnl"), number(b, "pnl"))),
            "return" => selected.sort_by(|a, b| descending(number(a, "return_pct"), number(b, "return_pct"))),
            _ => {}
        }
        let size = |key: &str| args[key].as_u64().unwrap_or(1) as usize;
        let (page, page_size) = (size("page"), size("page_size"));
        let shown = selected.iter().skip((page - 1) * page_size).take(page_size);
        Ok(json!({
            "run_id": run["run_ref"],
            "symbol": run["request"]["symbol"],
            "strategy": run["request"]["strategy"],
            "filter": filter,
            "total": selected.len(),
            "page": page,
            "pages": selected.len().div_ceil(page_size).max(1),
            "trades": shown.map(|t| trade_row(t)).collect::<Vec<_>>(),
        }))
    }

    fn monte_carlo(&self, mut args: Object) -> Result<Value> {
        let mut request = Object::new();
        for key in ["iterations", "method", "ruin_threshold_pct", "seed"] {
            request.insert(key.into(), take(&mut args, key));
        }
        let run = self.base_run(&mut args)?;
        request.insert("base".into(), self.request(args, run)?.to_json());
        let request = MonteCarloRequest::parse(&request.into())?;
        let result = {
            let _slot = self.slot()?;
            monte_carlo(&*self.services, &request)?
        };
        Ok(json!({
            "symbol": request.base.symbol,
            "strategy": request.base.strategy,
            "method": result["method"],
            "iterations": result["iterations"],
            "unit": result["unit"],
            "original": result["original"],
            "final_return_pct": without_histogram(&result["final_return"]),
            "max_drawdown_pct": without_histogram(&result["max_drawdown"]),
            "prob_loss_pct": result["prob_loss_pct"],
            "prob_ruin_pct": result["prob_ruin_pct"],
            "prob_final_below_pct": result["prob_final_below_pct"],
            "ruin_threshold_pct": result["ruin_threshold_pct"],
            "elapsed_ms": result["elapsed_ms"],
        }))
    }

    fn walk_forward(&self, mut args: Object) -> Result<Value> {
        let metric = take(&mut args, "metric").as_str().unwrap_or("sharpe").to_string();
        let mode = take(&mut args, "mode").as_str().unwrap_or("rolling").to_string();
        let folds = take(&mut args, "folds").as_u64().unwrap_or(5) as usize;
        let train_ratio = take(&mut args, "train_ratio").as_f64().unwrap_or(0.7);
        let (x, y) = (take(&mut args, "x"), take(&mut args, "y"));
        let run = self.base_run(&mut args)?;
        // The windows are the validation: no other split applies.
        let base = BacktestRequest { oos_mode: "none".into(), ..self.request(args, run)? };
        let (x, y, combinations) = self.grid(&base, x, y)?;
        let max = self.limits.evaluations;
        if combinations * folds > max {
            return fail(format!(
                "Walk-forward too large ({combinations} combinations x {folds} folds); max {max} evaluations."
            ));
        }
        let request = WalkForwardRequest { base, x, y, metric, folds, train_ratio, mode };
        let result = {
            let _slot = self.slot()?;
            walk_forward(&*self.services, &request, None)?
        };
        let folds = rows(&result["folds"]);
        let mut chosen: Vec<&Value> = Vec::new();
        for fold in folds {
            if !chosen.contains(&&fold["params"]) {
                chosen.push(&fold["params"]);
            }
        }
        let mut notes = Vec::new();
        if result["wfe_pct"].as_f64().is_some_and(|w| w < 50.0) {
            notes.push(
                "Walk-forward efficiency below 50%: out-of-sample performance degrades strongly (overfitting risk).",
            );
        }
        if folds.len() >= 3 && chosen.len() == folds.len() {
            notes.push("Optimal parameters change in every fold: the edge is unstable.");
        }
        let dated = folds.iter().map(|fold| {
            let mut fold = fold.clone();
            for window in ["train", "test"] {
                fold[window] = rows(&fold[window]).iter().map(iso).collect();
            }
            fold
        });
        Ok(json!({
            "symbol": request.base.symbol,
            "strategy": request.base.strategy,
            "metric": request.metric,
            "mode": result["mode"],
            "wfe_pct": result["wfe_pct"],
            "oos_metrics": pick(&result["metrics"], &METRICS),
            "folds": dated.collect::<Vec<_>>(),
            "warnings": notes,
            "elapsed_ms": result["elapsed_ms"],
        }))
    }

    fn scan(&self, mut args: Object) -> Result<Value> {
        let symbols = unique(check_symbols(rows(&take(&mut args, "symbols")))?);
        let mut strategies = Vec::new();
        for choice in choices(take(&mut args, "strategies")) {
            let id = text(&choice, "strategy");
            let params = choice.get("params").and_then(Value::as_object).cloned().unwrap_or_default();
            strategies.push(json!({"strategy": id, "params": check_params(&self.strategy(id)?, params)?}));
        }
        let request = json!({"symbols": symbols, "strategies": strategies, "timeframe": take(&mut args, "timeframe")});
        let request = ScanRequest::parse(&request)?;
        let result = {
            let _slot = self.slot()?;
            run_scan(&*self.services, &request, None, self.services.market.now())?
        };
        let only_active = args["only_active"] == true;
        let shown = rows(&result["rows"]).iter();
        let shown = shown.filter(|r| !only_active || r["ok"] == true && r["signal"] != "none").map(|r| {
            let keys = ["symbol", "strategy", "signal", "regime", "regime_aligned", "close", "source", "error"];
            let mut row: Object = keys.iter().map(|k| (k.to_string(), r[*k].clone())).collect();
            row.insert("bar_time".into(), iso(&r["bar_time"]));
            row
        });
        Ok(json!({
            "timeframe": result["timeframe"],
            "scanned": symbols.len(),
            "active": result["active"],
            "errors": result["errors"],
            "rows": shown.collect::<Vec<_>>(),
            "note": "Signals are evaluated on the last closed bar and would execute at the next open.",
        }))
    }

    fn portfolio(&self, mut args: Object) -> Result<Value> {
        // The engine merges repeated tickers (adding their weights) and reports it.
        let symbols = check_symbols(rows(&take(&mut args, "symbols")))?;
        check_dates(&mut args)?;
        if !text(&args, "benchmark").is_empty() {
            let benchmark = check_symbol(text(&args, "benchmark"))?;
            args.insert("benchmark".into(), json!(benchmark));
        }
        if let Some(weights) = args["weights"].as_array() {
            if weights.len() != symbols.len() {
                return fail("weights must have one value per symbol.");
            }
            if args["weighting"].is_null() {
                args.insert("weighting".into(), json!("manual"));
            }
        }
        args.retain(|_, v| !v.is_null());
        args.insert("symbols".into(), json!(symbols));
        let request = PortfolioRequest::parse(&args.into())?;
        let result = {
            let _slot = self.slot()?;
            run_portfolio(&*self.services, &request)?
        };
        let warnings = rows(&result["warnings"]).iter();
        let warnings = warnings.map(|w| if is_set(&w["message"]) { &w["message"] } else { &w["symbol"] });
        let mut metrics = pick(&result["metrics"], &METRICS);
        metrics.extend(pick(&result["metrics"], &["final_equity"]));
        Ok(json!({
            "symbols": result["symbols"],
            "weighting": request.weighting,
            "rebalance": request.rebalance,
            "benchmark": result["benchmark_symbol"],
            "metrics": metrics,
            "components": result["components"],
            "correlation": result["correlation"],
            "rebalances": result["rebalances"],
            "turnover": result["turnover"],
            "total_costs": result["total_costs"],
            "warnings": warnings.collect::<Vec<_>>(),
            "elapsed_ms": result["elapsed_ms"],
        }))
    }
}

/// Dates, prices and risk of a series. Missing prices are left out.
fn price_summary(df: &Frame, periods_per_year: f64) -> Value {
    let present = |v: &[f64]| v.iter().copied().filter(|x| !x.is_nan()).collect::<Vec<f64>>();
    let number = |x: f64| x.is_finite().then_some(x);
    let (first_ts, last_ts) = (df.ts[0], df.ts[df.len() - 1]);
    let (first, last) = (df.close[0], df.close[df.len() - 1]);
    let years = ((last_ts - first_ts) as f64 / (365.25 * 86400.0)).max(1e-9);
    let change = last / first - 1.0;
    let returns = present(&df.close.windows(2).map(|w| (w[1] / w[0]).ln()).collect::<Vec<_>>());
    let mut peak = f64::NEG_INFINITY;
    let mut drawdown = f64::INFINITY;
    for close in present(&df.close) {
        peak = peak.max(close);
        drawdown = drawdown.min(close / peak - 1.0);
    }
    json!({
        "first": iso(&json!(first_ts)),
        "last": iso(&json!(last_ts)),
        "bars": df.len(),
        "last_close": number(last),
        "period_high": number(present(&df.high).into_iter().fold(f64::NEG_INFINITY, f64::max)),
        "period_low": number(present(&df.low).into_iter().fold(f64::INFINITY, f64::min)),
        "change_pct": number(change * 100.0),
        "cagr_pct": (years >= 0.25 && change > -1.0).then(|| ((1.0 + change).powf(1.0 / years) - 1.0) * 100.0),
        "volatility_ann_pct": (returns.len() > 2).then(|| std(&returns, 1) * periods_per_year.sqrt() * 100.0),
        "max_drawdown_pct": number(drawdown * 100.0),
        "avg_volume": number(mean(&present(&df.volume))),
        "bars_per_year": periods_per_year,
    })
}
