//! Backtest orchestration and the JSON payloads of the interface.

use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::Instant;

use serde_json::{json, Map, Value};

use crate::analytics;
use crate::assets::{self, market_timezone, AssetProfile};
use crate::crises;
use crate::engine::{self, intrabar::sub_timeframe, EngineConfig, Policy, SignalSet, Simulation, SubBarResolver};
use crate::error::Result;
use crate::frame::{align, Frame};
use crate::host::{parallel, Host, Query, When};
use crate::i18n::{num, tr as translate};
use crate::logbook::RunLog;
use crate::metrics::{self, drawdown, metric, Metrics};
use crate::num::{json_num, py_float_repr, py_repr, py_round, py_str, rounded};
use crate::quality;
use crate::repro;
use crate::schemas::{BacktestRequest, CompareRequest};
use crate::strategies::{Params, Signals, Strategy, StrategyCtx};
use crate::timeframe;
use crate::trials::run_key;
use crate::{calendar, tr};

const MAX_LOGGED_EVENTS: usize = 40;

fn event_message(kind: &str) -> Option<&'static str> {
    Some(match kind {
        "daily_loss" => "Circuit breaker: daily loss {loss}% reached, entries blocked until the next session",
        "dd_pause" => "Circuit breaker: drawdown {drawdown}%, trading paused for {bars} bars",
        "dd_reduce_on" => "Circuit breaker: drawdown {drawdown}%, position size halved",
        "dd_reduce_off" => "Circuit breaker: drawdown recovered ({drawdown}%), full position size restored",
        "loss_streak" => "Circuit breaker: {losses} consecutive losses, trading paused for {bars} bars",
        "kelly_warmup" => "Kelly sizing: fewer than 10 closed trades, using the base position size",
        "risk_no_stop" => "Risk sizing needs a stop-loss (% or ATR); falling back to percent sizing",
        _ => return None,
    })
}

/// Everything a run needs once data and strategy are resolved.
pub struct Prepared {
    pub df: Frame,
    pub strategy: Strategy,
    pub params: Params,
    pub ctx: StrategyCtx,
    pub profile: AssetProfile,
    pub ppy: f64,
    pub cfg: EngineConfig,
    pub bench_close: Vec<f64>,
    pub sub_timeframe: Option<&'static str>,
}

fn query<'a>(req: &'a BacktestRequest, symbol: &'a str) -> Query<'a> {
    Query {
        symbol,
        timeframe: &req.timeframe,
        start: When::from(&req.start),
        end: When::from(&req.end),
        refresh: false,
        adjustment: Some(&req.price_adjustment),
    }
}

/// Benchmark closes on the calendar of `df`. A benchmark is optional: failures only warn.
fn benchmark_close(host: &dyn Host, symbol: &str, req: &BacktestRequest, df: &Frame, log: &RunLog) -> Option<Vec<f64>> {
    match host.candles(&query(req, symbol), log) {
        Ok(b) => Some(align(&b.ts, &b.close, &df.ts)),
        Err(e) => {
            log.warn(tr!("Benchmark {symbol} unavailable: {error}", symbol = symbol, error = e));
            None
        }
    }
}

/// Symbol that a strategy compares the asset with: its `benchmark` parameter or the usual one.
pub fn strategy_benchmark(params: &Params, profile: &AssetProfile) -> String {
    let chosen = params.get("benchmark").map(py_str).filter(|s| !s.is_empty() && s != "None");
    chosen.unwrap_or_else(|| profile.benchmark.clone())
}

pub fn prepare(host: &dyn Host, req: &BacktestRequest, log: &RunLog) -> Result<Prepared> {
    let strategy = host.strategy(&req.strategy, req.custom_spec.as_ref())?;
    let params = strategy.resolve_params(&req.params)?;
    let df = host.candles(&Query { refresh: req.refresh, ..query(req, &req.symbol) }, log)?;
    let profile = assets::profile(&req.symbol, df.close.last().copied());
    let ppy = if req.annualization == "auto" {
        let ppy = assets::periods_per_year(&df.ts, profile.trading_days);
        log.info(tr!(
            "Annualization: {ppy} bars/year ({cls}, {days} trading days)",
            ppy = num(ppy, 0),
            cls = profile.asset_class,
            days = profile.trading_days
        ));
        ppy
    } else {
        metrics::periods_per_year(&df.ts)
    };
    let mut ctx = StrategyCtx::default();
    if strategy.needs_benchmark {
        let symbol = strategy_benchmark(&params, &profile);
        ctx.benchmark_close = benchmark_close(host, &symbol, req, &df, log).map(Arc::new);
    }
    let other =
        req.benchmark.as_deref().map(str::trim).filter(|b| b.to_uppercase() != req.symbol.trim().to_uppercase());
    let bench_close = req
        .benchmark
        .as_ref()
        .filter(|b| !b.is_empty())
        .and(other)
        .and_then(|b| benchmark_close(host, b, req, &df, log))
        .unwrap_or_else(|| df.close.clone());
    let mut cfg = req.engine_config(ppy);
    if req.session_timezone == "exchange" {
        let tz = market_timezone(&req.symbol);
        cfg.session_tz = tz.parse().ok();
        if req.weekdays.is_some() || req.hour_start.is_some() || req.hour_end.is_some() {
            log.info(tr!("Session filters on exchange time ({tz})", tz = tz));
        }
    }
    let mut sub_tf = None;
    let has_stop =
        cfg.stop_loss.is_some() || cfg.stop_atr.is_some() || cfg.trailing_stop.is_some() || cfg.trailing_atr.is_some();
    if req.intrabar_policy == Policy::SubTimeframe && has_stop {
        let (resolver, tf) = intrabar_resolver(host, req, &df, log);
        ctx.resolver = resolver.map(Arc::new);
        sub_tf = tf;
    }
    Ok(Prepared { df, strategy, params, ctx, profile, ppy, cfg, bench_close, sub_timeframe: sub_tf })
}

/// Lower-timeframe bars that order the stop and target touches inside a bar.
fn intrabar_resolver(
    host: &dyn Host,
    req: &BacktestRequest,
    df: &Frame,
    log: &RunLog,
) -> (Option<SubBarResolver>, Option<&'static str>) {
    let (Some(sub_tf), Some(bar)) = (sub_timeframe(&req.timeframe), timeframe::seconds(&req.timeframe)) else {
        let msg = "No lower timeframe below {tf}: ambiguous bars use the conservative assumption";
        log.warn(tr!(msg, tf = req.timeframe));
        return (None, None);
    };
    let range = Query {
        timeframe: sub_tf,
        start: When::At(df.ts[0]),
        end: When::At(df.ts[df.len() - 1] + bar),
        ..query(req, &req.symbol)
    };
    match host.candles(&range, log) {
        Ok(sub) => {
            log.info(tr!(
                "Intrabar resolution with {tf} bars: {n} candles ({start} → {end})",
                tf = sub_tf,
                n = num(sub.len() as f64, 0),
                start = calendar::ymd(sub.ts[0]),
                end = calendar::ymd(sub.ts[sub.len() - 1])
            ));
            (Some(SubBarResolver::new(&sub, bar)), Some(sub_tf))
        }
        // Partial coverage is normal: intraday history is limited.
        Err(e) => {
            log.warn(tr!(
                "Sub-timeframe {tf} data unavailable ({error}); ambiguous bars use the conservative assumption",
                tf = sub_tf,
                error = e
            ));
            (None, Some(sub_tf))
        }
    }
}

pub struct CoreRun {
    pub signals: Signals,
    pub sim: Simulation,
    pub metrics: Metrics,
}

/// Signals, simulation and metrics of one parameter set.
pub fn run_core(
    df: &Frame,
    strategy: &Strategy,
    params: &Params,
    cfg: &EngineConfig,
    ctx: &StrategyCtx,
    ppy: f64,
) -> Result<CoreRun> {
    let signals = strategy.run(df, params, ctx)?;
    let none = vec![false; df.len()];
    let long = cfg.direction.long();
    let short = cfg.direction.short();
    let set = SignalSet {
        entries: if long { &signals.entries } else { &none },
        exits: if long { &signals.exits } else { &none },
        short_entries: signals.short_entries.as_deref().filter(|_| short),
        short_exits: signals.short_exits.as_deref().filter(|_| short),
    };
    let sim = engine::simulate(df, set, cfg, false, ctx.resolver.as_deref());
    let trades: Vec<_> = sim.trades.iter().collect();
    let metrics = metrics::compute(&metrics::Input {
        ts: &df.ts,
        equity: &sim.equity,
        benchmark: &sim.benchmark,
        trades: &trades,
        initial_capital: cfg.initial_capital,
        position: Some(&sim.position),
        ppy: Some(if ppy == 0.0 { cfg.periods_per_year } else { ppy }),
    });
    Ok(CoreRun { signals, sim, metrics })
}

fn serialize(df: &Frame, run: &CoreRun) -> Map<String, Value> {
    let CoreRun { signals, sim, metrics } = run;
    let dd = |v: &[f64]| -> Vec<f64> { drawdown(v).iter().map(|x| x * 100.0).collect() };
    let sign = |x: &f64| {
        if *x > 0.0 {
            1.0
        } else if *x < 0.0 {
            -1.0
        } else {
            *x
        }
    };
    let overlays: Vec<Value> = signals
        .overlays
        .iter()
        .map(|o| json!({"name": o.name, "color": o.color, "style": o.style, "values": rounded(&o.values, 6)}))
        .collect();
    let oscillator = signals.oscillator.as_ref().map(|o| {
        let lines: Vec<Value> = o
            .lines
            .iter()
            .map(|l| json!({"name": l.name, "color": l.color, "values": rounded(&l.values, 6)}))
            .collect();
        json!({
            "name": o.name,
            "levels": o.levels,
            "lines": lines,
            "histogram": o.histogram.as_ref().map(|h| rounded(h, 6)),
        })
    });
    let mut out = Map::new();
    out.insert(
        "candles".into(),
        json!({
            "t": df.ts,
            "o": rounded(&df.open, 6),
            "h": rounded(&df.high, 6),
            "l": rounded(&df.low, 6),
            "c": rounded(&df.close, 6),
            "v": rounded(&df.volume, 2),
        }),
    );
    out.insert("equity".into(), rounded(&sim.equity, 2));
    out.insert("benchmark".into(), rounded(&sim.benchmark, 2));
    out.insert("drawdown".into(), rounded(&dd(&sim.equity), 3));
    out.insert("benchmark_drawdown".into(), rounded(&dd(&sim.benchmark), 3));
    out.insert("position".into(), rounded(&sim.position.iter().map(sign).collect::<Vec<_>>(), 0));
    out.insert("overlays".into(), json!(overlays));
    out.insert("oscillator".into(), json!(oscillator));
    out.insert("trades".into(), sim.trades.iter().map(engine::Trade::to_json).collect());
    out.insert("metrics".into(), json!(metrics));
    out
}

fn log_events(log: &RunLog, events: &[Map<String, Value>]) {
    for ev in events.iter().take(MAX_LOGGED_EVENTS) {
        let Some(template) = ev["kind"].as_str().and_then(event_message) else { continue };
        let data: Vec<(&str, String)> = ev
            .iter()
            .map(|(k, v)| {
                let percent = matches!(k.as_str(), "loss" | "drawdown");
                (k.as_str(), if percent { num(v.as_f64().unwrap_or(f64::NAN) * 100.0, 2) } else { py_str(v) })
            })
            .collect();
        let args: Vec<(&str, &str)> = data.iter().map(|(k, v)| (*k, v.as_str())).collect();
        let date = calendar::ymd(ev["time"].as_i64().unwrap_or(0));
        log.warn(format!("{date} · {}", translate(template, &args)));
    }
    if events.len() > MAX_LOGGED_EVENTS {
        log.warn(tr!("… and {n} more risk events", n = events.len() - MAX_LOGGED_EVENTS));
    }
}

fn log_intrabar(log: &RunLog, sim: &Simulation, sub_tf: Option<&str>) {
    let ib = &sim.intrabar;
    let policy = tr!(match ib.policy {
        Policy::Conservative => "conservative (stop first)",
        Policy::Optimistic => "optimistic (target first)",
        Policy::SubTimeframe => "sub-timeframe",
    });
    if ib.policy == Policy::SubTimeframe {
        log.info(tr!(
            "Intrabar policy: {policy} · {n} ambiguous bars · {ok} resolved with {tf} · {fb} conservative fallback",
            policy = policy,
            n = ib.ambiguous,
            ok = ib.resolved,
            tf = sub_tf.unwrap_or("—"),
            fb = ib.unresolved
        ));
        if ib.unresolved > 0 {
            let msg = "{n} ambiguous bars had no usable lower-timeframe data: stop assumed first";
            log.warn(tr!(msg, n = ib.unresolved));
        }
    } else {
        log.info(tr!(
            "Intrabar policy: {policy} · {n} ambiguous bars (stop and target inside the same bar)",
            policy = policy,
            n = ib.ambiguous
        ));
    }
}

/// Classes evaluated on today's listings are exposed to survivorship bias.
pub fn notes_for<'a>(classes: impl IntoIterator<Item = &'a str>) -> Vec<&'static str> {
    let biased = classes.into_iter().any(|c| matches!(c, "equity" | "index"));
    if biased {
        vec!["survivorship_bias"]
    } else {
        vec![]
    }
}

/// Technical warnings about fragile configurations.
fn overfitting_warnings(m: &Metrics, req: &BacktestRequest, n_params: usize, has_split: bool) -> Vec<Value> {
    let mut out = Vec::new();
    let trades = metric(m, "total_trades").unwrap_or(0.0) as usize;
    let bars = metric(m, "bars").unwrap_or(0.0) as usize;
    if trades < 30 {
        out.push(json!({"code": "few_trades", "trades": trades}));
    }
    if !has_split {
        out.push(json!({"code": "no_oos"}));
    }
    if req.commission_pct == 0.0 && req.slippage_pct == 0.0 && req.spread_pct == 0.0 {
        out.push(json!({"code": "zero_costs"}));
    }
    if bars < 250 {
        out.push(json!({"code": "short_history", "bars": bars}));
    }
    if n_params > 0 && trades > 0 && trades < n_params * 10 {
        out.push(json!({"code": "params_vs_trades", "params": n_params, "trades": trades}));
    }
    if let Some(sharpe) = metric(m, "sharpe").filter(|s| *s > 3.0 && trades < 100) {
        out.push(json!({"code": "too_good", "sharpe": py_round(sharpe, 2)}));
    }
    out
}

fn costs_of(req: &BacktestRequest) -> Value {
    json!({
        "commission_pct": req.commission_pct,
        "commission_maker_pct": req.commission_maker_pct,
        "min_commission": req.min_commission,
        "slippage_pct": req.slippage_pct,
        "slippage_mode": req.slippage_mode,
        "spread_pct": req.spread_pct,
        "borrow_rate_pct": req.borrow_rate_pct,
        "funding_rate_pct": req.funding_rate_pct,
    })
}

fn engine_kind(cfg: &EngineConfig) -> &'static str {
    if cfg.needs_event_engine() {
        "events"
    } else {
        "vectorized"
    }
}

/// What a result was computed with.
pub fn reproducibility(prep: &Prepared, req: &BacktestRequest) -> Value {
    let adjustment = assets::resolve_adjustment(&req.symbol, Some(&req.price_adjustment));
    let data = repro::data_fingerprint(&prep.df, &req.symbol, &req.timeframe, adjustment);
    let run_key = run_key(&prep.strategy, req, &prep.params, data["data_hash"].as_str().unwrap_or(""));
    json!({
        "app_version": crate::VERSION,
        "engine": engine_kind(&prep.cfg),
        "data": data,
        "intrabar_policy": req.intrabar_policy.name(),
        "price_adjustment": adjustment,
        "costs": costs_of(req),
        "seed": null,
        "run_key": run_key,
    })
}

pub fn run_backtest(host: &dyn Host, req: &BacktestRequest) -> Result<Value> {
    let log = RunLog::default();
    let t0 = Instant::now();
    let prep = prepare(host, req, &log)?;
    log.info(tr!(
        "Backtest {symbol} · {timeframe} · {strategy} {params}",
        symbol = req.symbol,
        timeframe = req.timeframe,
        strategy = tr!(&prep.strategy.name),
        params = py_repr(&json!(prep.params))
    ));
    let data_ms = t0.elapsed().as_secs_f64() * 1000.0;
    let (df, cfg) = (&prep.df, &prep.cfg);
    let kind = engine_kind(cfg);
    log.info(tr!("Engine: {kind}", kind = tr!(if kind == "events" { "event-driven" } else { "vectorized" })));
    let t1 = Instant::now();
    let run = run_core(df, &prep.strategy, &prep.params, cfg, &prep.ctx, prep.ppy)?;
    let engine_ms = t1.elapsed().as_secs_f64() * 1000.0;
    let CoreRun { signals, sim, metrics: m } = &run;
    let on = |v: &[bool]| v.iter().filter(|x| **x).count();
    log.info(tr!(
        "Signals: {entries} entries / {exits} exits · commission {commission}% · slippage {slippage}%",
        entries = on(&signals.entries),
        exits = on(&signals.exits),
        commission = py_float_repr(req.commission_pct),
        slippage = py_float_repr(req.slippage_pct)
    ));
    log_events(&log, &sim.events);
    log_intrabar(&log, sim, prep.sub_timeframe);
    let report = quality::inspect(df, Some(&req.timeframe), Some(prep.profile.asset_class));
    let quality = quality::compact(&report);
    if quality["structural_errors"] != 0 {
        let issues = quality["issues"].as_object().into_iter().flatten().map(|(k, v)| format!("{k}={v}"));
        let details = issues.collect::<Vec<_>>().join(", ");
        log.warn(tr!("Data quality: {details} (see Data / Cache inspector)", details = details));
    }
    if quality["extreme_moves"] != 0 {
        log.info(tr!(
            "Extreme moves: {n} bars far outside recent volatility (informational, usually genuine market moves)",
            n = quality["extreme_moves"]
        ));
    }

    let split = analytics::split_index(&df.ts, &req.oos_mode, req.oos_ratio, req.oos_date.as_deref())?
        .map(|cut| analytics::split_metrics(&df.ts, sim, cut, cfg.initial_capital, prep.ppy));
    if let Some(s) = &split {
        log.info(tr!("In-sample / out-of-sample split at {date}", date = calendar::ymd(s.time)));
    } else if req.oos_mode != "none" {
        log.warn(tr!("Out-of-sample split ignored: each segment needs at least 20 bars"));
    }

    let window = 20.max((prep.ppy / 4.0).round_ties_even() as usize).min(20.max(df.len() / 4));
    let analytics = json!({
        "monthly": analytics::monthly_returns(&df.ts, &sim.equity),
        "breakdowns": analytics::breakdowns(&sim.trades, df, timeframe::is_intraday(&req.timeframe)),
        "rolling": analytics::rolling(&sim.equity, &prep.bench_close, window, prep.ppy),
        "benchmark_symbol": req.benchmark.as_deref().filter(|b| !b.is_empty()).unwrap_or(&req.symbol),
    });
    // Synthetic candles did not live through any of them.
    let crises = if assets::is_demo(&req.symbol) {
        vec![]
    } else {
        let bar = timeframe::seconds(&req.timeframe).unwrap_or(calendar::DAY);
        crises::crises(&df.ts, bar, &sim.equity, &sim.benchmark, prep.profile.asset_class == "crypto")
    };
    let warnings = overfitting_warnings(m, req, prep.strategy.params.len(), split.is_some());
    log.success(tr!(
        "{trades} trades · return {ret}% · data {data} ms · engine {engine} ms",
        trades = sim.trades.len(),
        ret = num(metric(m, "total_return_pct").unwrap_or(f64::NAN), 2),
        data = num(data_ms, 0),
        engine = num(engine_ms, 1)
    ));

    let adjustment = assets::resolve_adjustment(&req.symbol, Some(&req.price_adjustment));
    let demo = assets::is_demo(&req.symbol);
    let mut request = req.to_json();
    request["params"] = json!(prep.params);
    let mut out = serialize(df, &run);
    let extra = json!({
        "request": request,
        "strategy": prep.strategy.describe(),
        "profile": prep.profile,
        "annualization": {"periods_per_year": prep.ppy, "mode": req.annualization},
        "engine": kind,
        "analytics": analytics,
        "crises": crises,
        "split": split.map(|s| s.to_json()),
        "warnings": warnings,
        "events": sim.events,
        "intrabar": sim.intrabar.to_json(prep.sub_timeframe),
        "data_quality": quality,
        "data_status": log.data_status(adjustment),
        "notes": if demo { vec!["demo_data"] } else { notes_for([prep.profile.asset_class]) },
        "reproducibility": reproducibility(&prep, req),
        "log": log.entries(),
        "timing_ms": {"data": data_ms, "engine": engine_ms},
    });
    if let Value::Object(extra) = extra {
        out.extend(extra);
    }
    Ok(Value::Object(out))
}

struct Curve {
    key: String,
    ts: Vec<i64>,
    values: Vec<f64>,
}

/// Curves on their common calendar, carried forward and thinned out to `max_points`.
fn merge_curves(curves: &[Curve], max_points: usize) -> Value {
    let times: Vec<i64> =
        curves.iter().flat_map(|c| c.ts.iter().copied()).collect::<BTreeSet<_>>().into_iter().collect();
    let columns: Vec<Vec<f64>> = curves.iter().map(|c| align(&c.ts, &c.values, &times)).collect();
    keep_points(times.len(), max_points)
        .into_iter()
        .map(|i| {
            let mut row = Map::new();
            row.insert("time".into(), json!(times[i]));
            for (c, v) in curves.iter().zip(&columns) {
                row.insert(c.key.clone(), json_num(py_round(v[i], 3)));
            }
            Value::Object(row)
        })
        .collect()
}

/// Evenly spaced positions, always with the last one.
pub fn keep_points(n: usize, max_points: usize) -> Vec<usize> {
    if n == 0 {
        return vec![];
    }
    let step = n.div_ceil(max_points).max(1);
    (0..n - 1).step_by(step).chain([n - 1]).collect()
}

pub fn run_compare(host: &dyn Host, req: &CompareRequest) -> Value {
    let results = parallel(&req.runs, 6, |i, run| {
        let log = RunLog::default();
        let mut label = run.label.clone().filter(|l| !l.is_empty()).unwrap_or_else(|| run.symbol.clone());
        let key = format!("s{i}");
        let done = prepare(host, run, &log).and_then(|prep| {
            if run.label.as_ref().is_none_or(String::is_empty) {
                label = format!("{} · {}", run.symbol, prep.strategy.name);
            }
            let core = run_core(&prep.df, &prep.strategy, &prep.params, &prep.cfg, &prep.ctx, prep.ppy)?;
            Ok((prep, core))
        });
        match done {
            Ok((prep, core)) => {
                let scale = |v: &[f64], base: f64| v.iter().map(|x| x / base * 100.0).collect::<Vec<_>>();
                let growth = Curve {
                    key: key.clone(),
                    values: scale(&core.sim.equity, run.initial_capital),
                    ts: prep.df.ts.clone(),
                };
                let bench = Curve {
                    key: format!("bh_{key}"),
                    values: scale(&core.sim.benchmark, core.sim.benchmark[0]),
                    ts: prep.df.ts,
                };
                let row = json!({
                    "key": key, "label": label, "ok": true, "metrics": core.metrics, "symbol": run.symbol,
                    "strategy": prep.strategy.name, "params": prep.params, "log": log.entries(),
                });
                (row, Some((growth, bench)))
            }
            // A failed run never fails the batch.
            Err(e) => {
                let row = json!({
                    "key": key, "label": label, "ok": false, "error": e.to_string(), "symbol": run.symbol,
                    "strategy": run.strategy, "params": run.params, "log": log.entries(),
                });
                (row, None)
            }
        }
    });
    let mut curves = Vec::new();
    let mut seen: Vec<String> = Vec::new();
    let mut runs = Vec::new();
    for (mut row, lines) in results {
        if let Some((growth, bench)) = lines {
            curves.push(growth);
            let symbol = py_str(&row["symbol"]);
            if !seen.contains(&symbol) {
                seen.push(symbol);
                row["bench_key"] = json!(bench.key);
                curves.push(bench);
            }
        }
        runs.push(row);
    }
    json!({"runs": runs, "series": merge_curves(&curves, 1500)})
}
