//! Routes of the HTTP API.

use axum::http::Method;
use backaxis_engine::assets::{classify, profile};
use backaxis_engine::host::{parallel, Query, When};
use backaxis_engine::jobs::{self, checkpoint};
use backaxis_engine::logbook::RunLog;
use backaxis_engine::num::py_round;
use backaxis_engine::schemas::{
    optional, BacktestRequest, CompareRequest, MonteCarloRequest, OptimizeRequest, PortfolioRequest, ScanRequest,
    WalkForwardRequest,
};
use backaxis_engine::trials::Scope;
use backaxis_engine::validate::{above, field, required, string, text, Bounds, Field, Ty};
use backaxis_engine::{
    backtest, builder, montecarlo, optimizer, portfolio, quality, sample, scanner, sensitivity, studies, timeframe, tr,
    walkforward, VERSION,
};
use serde_json::{json, Map, Value};

use super::models::{
    paper_trade_model, CsvImportRequest, CustomStrategyRequest, IndicatorsRequest, NotifyRequest, RestoreRequest,
    SaveBacktestRequest, SeriesRef, SnapshotUpdate, WatchlistRequest, WebhookTestRequest,
};
use super::{App, Endpoint, Fault, Input, Reply};
use crate::data::symbols::POPULAR;
use crate::mcp::settings::McpSettingsUpdate;
use crate::store::{split_key, Snapshot};
use crate::{diagnostics, paper, webhooks};

type Answer = Result<Reply, Fault>;

const MAX_JOB_ID: usize = 64;
const MAX_SEARCH: usize = 30;
/// Online searches remembered.
const KEEP_SEARCHES: usize = 256;
const REFRESH_WORKERS: usize = 6;

fn get(path: &'static str, run: super::Handler) -> Endpoint {
    Endpoint::new(Method::GET, path, run)
}

fn post(path: &'static str, run: super::Handler) -> Endpoint {
    Endpoint::new(Method::POST, path, run)
}

fn put(path: &'static str, run: super::Handler) -> Endpoint {
    Endpoint::new(Method::PUT, path, run)
}

fn delete(path: &'static str, run: super::Handler) -> Endpoint {
    Endpoint::new(Method::DELETE, path, run)
}

/// Numeric identifier in the path.
fn id(name: &'static str) -> Field {
    required(name, Ty::Int(Bounds::default()))
}

/// Optional id chosen by the client to follow or cancel the work.
fn job_id() -> Field {
    let ty = Ty::Custom(|v, loc, errors| {
        let valid = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-');
        let v = text(0, MAX_JOB_ID).validate(v, loc, errors)?;
        Ty::Pattern("^[A-Za-z0-9_-]+$", valid).validate(&v, loc, errors)
    });
    optional("job_id", ty)
}

pub(super) fn endpoints() -> Vec<Endpoint> {
    vec![
        get("/api/health", health),
        get("/api/strategies", |app, _| json_of(app.services.strategies()?)),
        get("/api/timeframes", |_, _| json_of(timeframe::TIMEFRAMES.map(|t| t.0))),
        get("/api/assets/profile", |_, i| json_of(profile(i.text("symbol").unwrap_or(""), None)))
            .query(required("symbol", text(1, 64))),
        get("/api/symbols/search", search).query(field("q", text(0, 40), json!(""))).query(field(
            "online",
            Ty::Bool,
            json!(true),
        )),
        // Runs and validation.
        post("/api/backtest", run_backtest).body::<BacktestRequest>(),
        get("/api/runs/{ref}", get_run).at(required("ref", string())),
        post("/api/compare", |app, i| {
            Ok(Reply::Json(backtest::run_compare(&*app.services, &i.body::<CompareRequest>()?)))
        })
        .body::<CompareRequest>(),
        post("/api/optimize", |app, i| {
            let req = i.body()?;
            job(app, i, "optimize", || optimizer::run_optimization(&*app.services, &req, None))
        })
        .query(job_id())
        .body::<OptimizeRequest>(),
        post("/api/walkforward", |app, i| {
            let req = i.body()?;
            job(app, i, "walkforward", || walkforward::walk_forward(&*app.services, &req, None))
        })
        .query(job_id())
        .body::<WalkForwardRequest>(),
        post("/api/montecarlo", |app, i| {
            let req = i.body()?;
            job(app, i, "montecarlo", || montecarlo::monte_carlo(&*app.services, &req))
        })
        .query(job_id())
        .body::<MonteCarloRequest>(),
        post("/api/cost-sensitivity", |app, i| {
            let req = i.body()?;
            job(app, i, "costs", || sensitivity::cost_sensitivity(&*app.services, &req))
        })
        .query(job_id())
        .body::<BacktestRequest>(),
        post("/api/portfolio", |app, i| {
            Ok(Reply::Json(portfolio::run_portfolio(&*app.services, &i.body::<PortfolioRequest>()?)?))
        })
        .body::<PortfolioRequest>(),
        post("/api/indicators", indicators).body::<IndicatorsRequest>(),
        post("/api/scanner", scan).query(job_id()).body::<ScanRequest>(),
        // Jobs.
        get("/api/jobs", |app, _| json_of(app.jobs.list())),
        get("/api/jobs/{job_id}", get_job).at(required("job_id", string())),
        post("/api/jobs/{job_id}/cancel", cancel_job).at(required("job_id", string())),
        // Paper trading.
        get("/api/paper", |app, _| Ok(Reply::Json(paper::journal(app.services.store())?))),
        post("/api/paper", |app, i| saved(app.services.store().save_paper_trade(&i.body()?, None)?))
            .model(paper_trade_model),
        put("/api/paper/{tid}", update_paper_trade).at(id("tid")).model(paper_trade_model),
        delete("/api/paper/{tid}", |app, i| {
            found(app.services.store().delete_paper_trade(i.id("tid"))?, tr!("Paper trade not found"))
        })
        .at(id("tid")),
        get("/api/paper/export.csv", export_paper_trades),
        // Notifications.
        post("/api/notify", notify).body::<NotifyRequest>(),
        post("/api/notify/test", test_webhooks).body::<WebhookTestRequest>(),
        // Snapshots.
        get("/api/backtests", |app, i| json_of(app.services.store().list_backtests(i.flag("with_curve"))?))
            .query(field("with_curve", Ty::Bool, json!(false))),
        post("/api/backtests", save_backtest).body::<SaveBacktestRequest>(),
        get("/api/backtests/data-check", check_snapshots),
        get("/api/backtests/{bt_id}", get_backtest).at(id("bt_id")),
        Endpoint::new(Method::PATCH, "/api/backtests/{bt_id}", update_backtest)
            .at(id("bt_id"))
            .body::<SnapshotUpdate>(),
        delete("/api/backtests/{bt_id}", |app, i| {
            found(app.services.store().delete_backtest(i.id("bt_id"))?, tr!("Backtest not found"))
        })
        .at(id("bt_id")),
        // Strategy Builder and plugins.
        get("/api/builder/catalog", |_, _| Ok(Reply::Json(builder::catalog()))),
        post("/api/builder/validate", validate_spec).object(),
        get("/api/custom-strategies", |app, _| json_of(app.services.store().list_custom_strategies()?)),
        post("/api/custom-strategies", |app, i| save_custom_strategy(app, &i.body()?, None))
            .body::<CustomStrategyRequest>(),
        put("/api/custom-strategies/{sid}", update_custom_strategy).at(id("sid")).body::<CustomStrategyRequest>(),
        delete("/api/custom-strategies/{sid}", |app, i| {
            found(app.services.store().delete_custom_strategy(i.id("sid"))?, tr!("Strategy not found"))
        })
        .at(id("sid")),
        get("/api/user-strategies", |app, _| Ok(Reply::Json(app.services.plugins.status()))),
        post("/api/user-strategies/reload", |app, _| {
            app.services.plugins.reload();
            Ok(Reply::Json(app.services.plugins.status()))
        }),
        // Cache.
        get("/api/cache", cache),
        delete("/api/cache", |app, _| {
            app.services.store().clear_cache()?;
            ok()
        }),
        post("/api/cache/refresh", refresh_series).body::<SeriesRef>(),
        get("/api/cache/quality", cache_quality)
            .query(required("symbol", text(1, 80)))
            .query(field("timeframe", string(), json!("1d")))
            .query(field("extreme_sigma", Ty::Float(above(1.0, 100.0)), json!(quality::EXTREME_SIGMA))),
        // Combinations tried, counted by the deflated Sharpe ratio.
        get("/api/trials", |app, i| Ok(Reply::Json(json!({"trials": app.services.store().count_trials(&scope(i))?}))))
            .query(required("symbol", text(1, 64)))
            .query(field("timeframe", string(), json!("1d")))
            .query(required("strategy", string())),
        delete("/api/trials", |app, i| {
            Ok(Reply::Json(json!({"deleted": app.services.store().delete_trials(&scope(i))?})))
        })
        .query(required("symbol", text(1, 64)))
        .query(field("timeframe", string(), json!("1d")))
        .query(required("strategy", string())),
        delete("/api/cache/series", |app, i| {
            let rows = app.services.store().delete_series(i.text("symbol").unwrap_or(""), i.text("timeframe"))?;
            Ok(Reply::Json(json!({"deleted_rows": rows})))
        })
        .query(required("symbol", string()))
        .query(optional("timeframe", string())),
        post("/api/import/csv", |app, i| {
            let req: CsvImportRequest = i.body()?;
            Ok(Reply::Json(app.services.market.import_csv(&req.name, &req.content, req.timeframe.as_deref())?))
        })
        .body::<CsvImportRequest>(),
        // Watchlists.
        get("/api/watchlists", |app, _| json_of(app.services.store().list_watchlists()?)),
        post("/api/watchlists", |app, i| save_watchlist(app, i, None)).body::<WatchlistRequest>(),
        put("/api/watchlists/{wid}", |app, i| save_watchlist(app, i, Some(i.id("wid"))))
            .at(id("wid"))
            .body::<WatchlistRequest>(),
        delete("/api/watchlists/{wid}", |app, i| {
            found(app.services.store().delete_watchlist(i.id("wid"))?, tr!("Watchlist not found"))
        })
        .at(id("wid")),
        post("/api/watchlists/{wid}/refresh", refresh_watchlist)
            .at(id("wid"))
            .query(field("timeframe", string(), json!("1d")))
            .query(optional("start", string()))
            .query(job_id()),
        // Settings and backup.
        get("/api/settings", |app, _| json_of(app.services.store().get_settings()?)),
        put("/api/settings", update_settings).object(),
        post("/api/settings/reset", |app, _| json_of(app.services.store().reset_settings()?)),
        get("/api/backup", |app, _| Ok(Reply::Json(app.services.store().export_backup()?))),
        post("/api/restore", |app, i| {
            let req: RestoreRequest = i.body()?;
            Ok(Reply::Json(app.services.store().import_backup(&req.data, req.replace)?))
        })
        .body::<RestoreRequest>(),
        // MCP server.
        get("/api/mcp/status", |app, _| Ok(Reply::Json(app.mcp_status()))),
        put("/api/mcp/settings", update_mcp_settings).body::<McpSettingsUpdate>(),
        post("/api/mcp/token", |app, _| {
            app.mcp_settings.regenerate_token()?;
            app.events.publish("mcp_settings", &json!({"token_changed": true}));
            Ok(Reply::Json(app.mcp_status()))
        }),
        // Diagnostics.
        get("/api/diagnostics/environment", |app, _| {
            let (store, python) = (app.services.store(), app.services.plugins.python());
            Ok(Reply::Json(diagnostics::sanitized_environment(store, python, &app.options.log_dir)?))
        }),
        get("/api/diagnostics/bundle", diagnostics_bundle),
    ]
}

// --------------------------------------------------------------- answers

fn json_of(v: impl serde::Serialize) -> Answer {
    serde_json::to_value(v).map(Reply::Json).map_err(|e| backaxis_engine::Error::Internal(e.to_string()).into())
}

fn ok() -> Answer {
    Ok(Reply::Json(json!({"ok": true})))
}

fn saved(id: i64) -> Answer {
    Ok(Reply::Json(json!({"id": id})))
}

fn not_found(message: String) -> Fault {
    Fault::Status(404, message)
}

fn found(found: bool, message: String) -> Answer {
    if found {
        ok()
    } else {
        Err(not_found(message))
    }
}

/// Runs work that reports progress and can be cancelled under the job id of the request.
fn job(app: &App, i: &Input, kind: &str, work: impl FnOnce() -> backaxis_engine::Result<Value>) -> Answer {
    let id = i.text("job_id").map_or_else(crate::random_hex, str::to_string);
    Ok(Reply::Json(app.jobs.run(kind, &id, work)?))
}

// ------------------------------------------------------------------ meta

fn health(app: &App, _: &Input) -> Answer {
    let store = app.services.store();
    Ok(Reply::Json(json!({
        "status": "ok",
        "version": VERSION,
        "uptime_s": py_round(app.started.elapsed().as_secs_f64(), 1),
        "python": null, // the engine no longer runs on Python; kept for older windows
        "db_path": store.path().to_string_lossy(),
        "schema_version": store.schema_version()?,
        "offline": app.services.market.network().is_offline(),
    })))
}

fn search(app: &App, i: &Input) -> Answer {
    let q = i.text("q").unwrap_or("").trim().to_lowercase();
    let series = app.services.store().list_series()?;
    let mut cached: Vec<&str> = series.iter().filter_map(|r| Some(split_key(r["symbol"].as_str()?).0)).collect();
    cached.sort_unstable();
    cached.dedup();
    let mut out: Vec<Value> = Vec::new();
    let push = |out: &mut Vec<Value>, mut item: Value| {
        if out.iter().all(|r| r["symbol"] != item["symbol"]) {
            item["cached"] = json!(cached.iter().any(|c| item["symbol"] == *c));
            out.push(item);
        }
    };
    let matches = |s: &str| q.is_empty() || s.to_lowercase().contains(&q);
    for symbol in cached.iter().filter(|s| matches(s)) {
        push(&mut out, json!({"symbol": symbol, "name": "Cached series", "type": "Cached"}));
    }
    let demo = sample::DEMO_SERIES.iter().map(|d| (d.symbol, d.name, "Demo"));
    for (symbol, name, kind) in demo.chain(POPULAR.iter().map(|k| (k.symbol, k.name, k.kind))) {
        if matches(symbol) || matches(name) {
            push(&mut out, json!({"symbol": symbol, "name": name, "type": kind}));
        }
    }
    if i.flag("online") && q.chars().count() >= 2 && out.len() < 8 {
        for item in app.search_online(&q) {
            push(&mut out, item);
        }
    }
    out.truncate(MAX_SEARCH);
    json_of(out)
}

impl App {
    fn search_online(&self, q: &str) -> Vec<Value> {
        let searches = || self.searches.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(known) = searches().get(q) {
            return known.clone();
        }
        let results = self.services.market.search_online(q, 8);
        let mut known = searches();
        if known.len() >= KEEP_SEARCHES {
            known.clear();
        }
        known.insert(q.into(), results.clone());
        results
    }

    fn mcp_status(&self) -> Value {
        let cfg = self.mcp_settings.get();
        let port = self.options.port;
        let mut args = self.options.stdio.args.clone();
        let store = self.services.store();
        let data_dir = store.path().parent().unwrap_or(store.path()).to_string_lossy().into_owned();
        args.extend(["--mcp".to_string(), "--data-dir".to_string(), data_dir]);
        json!({
            "available": true,
            "error": null,
            "enabled": cfg.enabled,
            "running": cfg.enabled,
            "port": port,
            "configured_port": cfg.port,
            "port_matches": port == cfg.port,
            "url": format!("http://127.0.0.1:{port}/mcp"),
            "require_token": cfg.require_token,
            "token": cfg.require_token.then_some(cfg.token),
            "live_sync": cfg.live_sync,
            "sync_target": cfg.sync_target,
            "ui_listeners": self.events.listeners(),
            "activity": self.mcp.activity.to_json(),
            "stdio": {"command": self.options.stdio.program.to_string_lossy(), "args": args, "env": {}},
            "settings_path": self.mcp_settings.path().to_string_lossy(),
        })
    }
}

// ------------------------------------------------------------------ runs

fn scope(i: &Input) -> Scope {
    let arg = |name: &str| i.text(name).unwrap_or("");
    Scope::new(arg("symbol"), arg("timeframe"), arg("strategy"))
}

fn run_backtest(app: &App, i: &Input) -> Answer {
    let result = app.services.backtest(&i.body::<BacktestRequest>()?)?;
    Ok(Reply::Shared(app.runs.add(result).1))
}

fn get_run(app: &App, i: &Input) -> Answer {
    let run = app.runs.get(i.text("ref").unwrap_or(""));
    run.map(Reply::Shared).ok_or_else(|| not_found(tr!("Run not found")))
}

fn indicators(app: &App, i: &Input) -> Answer {
    let req: IndicatorsRequest = i.body()?;
    let query = Query {
        symbol: &req.symbol,
        timeframe: &req.timeframe,
        start: (&req.start).into(),
        end: (&req.end).into(),
        ..Query::default()
    };
    let df = app.services.market.get_candles(&query, &RunLog::default())?;
    Ok(Reply::Json(studies::compute(&df, &req.items)?))
}

fn watchlist_symbols(app: &App, id: i64) -> Result<Vec<String>, Fault> {
    let lists = app.services.store().list_watchlists()?;
    let list = lists.iter().find(|w| w["id"] == id).ok_or_else(|| not_found(tr!("Watchlist not found")))?;
    Ok(list["symbols"].as_array().into_iter().flatten().filter_map(|s| Some(s.as_str()?.to_string())).collect())
}

fn scan(app: &App, i: &Input) -> Answer {
    let req: ScanRequest = i.body()?;
    let mut symbols = req.symbols.clone();
    if let Some(id) = req.watchlist_id {
        for s in std::mem::take(&mut symbols).into_iter().chain(watchlist_symbols(app, id)?) {
            if !symbols.contains(&s) {
                symbols.push(s);
            }
        }
    }
    let now = app.services.market.now();
    job(app, i, "scanner", || scanner::run_scan(&*app.services, &req, Some(&symbols), now))
}

fn get_job(app: &App, i: &Input) -> Answer {
    let job = app.jobs.get(i.text("job_id").unwrap_or("")).filter(|j| j.status() != "pending");
    job.map(|j| Reply::Json(j.to_json())).ok_or_else(|| not_found(tr!("Job not found")))
}

fn cancel_job(app: &App, i: &Input) -> Answer {
    let id = i.text("job_id").unwrap_or("");
    if id.chars().count() > MAX_JOB_ID {
        return Err(Fault::Status(400, tr!("Job not found")));
    }
    Ok(Reply::Json(app.jobs.cancel(id).to_json()))
}

// --------------------------------------------------------- paper trading

fn update_paper_trade(app: &App, i: &Input) -> Answer {
    let (store, id) = (app.services.store(), i.id("tid"));
    if store.get_paper_trade(id)?.is_none() {
        return Err(not_found(tr!("Paper trade not found")));
    }
    saved(store.save_paper_trade(&i.body()?, Some(id))?)
}

fn export_paper_trades(app: &App, _: &Input) -> Answer {
    Ok(Reply::File {
        kind: "text/csv; charset=utf-8",
        name: "backaxis_paper_trades.csv".into(),
        cache: true,
        content: paper::export_csv(app.services.store())?.into(),
    })
}

// --------------------------------------------------------- notifications

fn notify(app: &App, i: &Input) -> Answer {
    let req: NotifyRequest = i.body()?;
    let settings = app.services.store().get_settings()?;
    Ok(Reply::Json(json!({"queued": webhooks::dispatch(&settings, &req.event, &req.title, &req.body)})))
}

fn test_webhooks(app: &App, i: &Input) -> Answer {
    let req: WebhookTestRequest = i.body()?;
    let settings = app.services.store().get_settings()?;
    webhooks::register_secrets(&settings);
    let only = Some(&*req.channel).filter(|c| *c != "all");
    let text = tr!("Test notification from BackAxis");
    let results = webhooks::deliver(&webhooks::Net, &settings, "BackAxis", &text, only);
    let configured: Map<String, Value> =
        webhooks::channels(&settings).into_iter().map(|(name, set)| (name.into(), json!(set))).collect();
    Ok(Reply::Json(json!({"results": results, "configured": configured})))
}

// ------------------------------------------------------------- snapshots

fn save_backtest(app: &App, i: &Input) -> Answer {
    let req: SaveBacktestRequest = i.body()?;
    saved(app.services.store().save_backtest(&Snapshot {
        name: &req.name,
        created_at: None,
        request: req.request,
        summary: req.summary,
        tags: json!(req.tags),
        notes: &req.notes,
        curve: req.curve,
        repro: req.repro,
    })?)
}

fn check_snapshots(app: &App, _: &Input) -> Answer {
    let mut out = Map::new();
    for snapshot in app.services.store().list_backtests(false)? {
        let data = &snapshot["repro"]["data"];
        if data.as_object().is_some_and(|d| !d.is_empty()) {
            out.insert(snapshot["id"].to_string(), app.services.check_data(data)?);
        }
    }
    Ok(Reply::Json(out.into()))
}

fn get_backtest(app: &App, i: &Input) -> Answer {
    let snapshot = app.services.store().get_backtest(i.id("bt_id"))?;
    snapshot.map(Reply::Json).ok_or_else(|| not_found(tr!("Backtest not found")))
}

fn update_backtest(app: &App, i: &Input) -> Answer {
    let req: SnapshotUpdate = i.body()?;
    let store = app.services.store();
    let updated =
        store.update_backtest(i.id("bt_id"), req.name.as_deref(), req.tags.as_deref(), req.notes.as_deref())?;
    found(updated, tr!("Backtest not found"))
}

// ------------------------------------------------------------ strategies

fn validate_spec(_: &App, i: &Input) -> Answer {
    let spec = builder::validate(&i.body)?;
    builder::compile(&i.body, "custom:inline")?;
    Ok(Reply::Json(json!({"ok": true, "spec": spec})))
}

fn save_custom_strategy(app: &App, req: &CustomStrategyRequest, id: Option<i64>) -> Answer {
    let mut spec = req.spec.clone();
    spec.insert("name".into(), json!(req.name));
    let spec = builder::validate(&spec.into())?;
    saved(app.services.store().save_custom_strategy(&req.name, &spec.into(), id)?)
}

fn update_custom_strategy(app: &App, i: &Input) -> Answer {
    let id = i.id("sid");
    if app.services.store().get_custom_strategy(id)?.is_none() {
        return Err(not_found(tr!("Strategy not found")));
    }
    save_custom_strategy(app, &i.body()?, Some(id))
}

// ----------------------------------------------------------------- cache

fn cache(app: &App, _: &Input) -> Answer {
    let store = app.services.store();
    Ok(Reply::Json(json!({
        "series": store.list_series()?,
        "db_size_bytes": store.file_size(),
        "db_path": store.path().to_string_lossy(),
        "schema_version": store.schema_version()?,
        "offline": app.services.market.network().is_offline(),
    })))
}

fn refresh_series(app: &App, i: &Input) -> Answer {
    let req: SeriesRef = i.body()?;
    let log = RunLog::default();
    let df = app.services.market.refresh_series(&req.symbol, &req.timeframe, &log, None)?;
    Ok(Reply::Json(json!({"rows": df.len(), "log": log.entries(), "offline": log.is_offline()})))
}

/// Integrity report of a cached series; `symbol` is its cache key (`AAPL#PR`).
fn cache_quality(app: &App, i: &Input) -> Answer {
    let (key, tf) = (i.text("symbol").unwrap_or(""), i.text("timeframe").unwrap_or(""));
    if timeframe::seconds(tf).is_none() {
        let options = timeframe::TIMEFRAMES.map(|t| t.0).join(", ");
        let message =
            tr!("Unsupported timeframe '{timeframe}'. Use one of {options}", timeframe = tf, options = options);
        return Err(Fault::Status(422, message));
    }
    let df = app.services.market.load_cached(key, tf)?;
    let (symbol, adjustment) = split_key(key);
    let sigma = i.query.get("extreme_sigma").and_then(Value::as_f64).unwrap_or(quality::EXTREME_SIGMA);
    let mut report = quality::inspect_with(&df, Some(tf), Some(classify(symbol)), sigma);
    report["symbol"] = json!(symbol);
    report["key"] = json!(key);
    report["adjustment"] = json!(adjustment);
    report["timezone"] = json!(profile(symbol, None).timezone);
    Ok(Reply::Json(report))
}

// ------------------------------------------------------------ watchlists

fn save_watchlist(app: &App, i: &Input, id: Option<i64>) -> Answer {
    let req: WatchlistRequest = i.body()?;
    saved(app.services.store().save_watchlist(&req.name, &req.symbols, id)?)
}

fn refresh_watchlist(app: &App, i: &Input) -> Answer {
    let symbols = watchlist_symbols(app, i.id("wid"))?;
    let (tf, start) = (i.text("timeframe").unwrap_or("1d"), i.text("start").map(str::to_string));
    job(app, i, "watchlist", || {
        jobs::set_total(symbols.len());
        let log = RunLog::default();
        let results = parallel(&symbols, REFRESH_WORKERS, |_, symbol| {
            if checkpoint().is_err() {
                return json!({"symbol": symbol, "ok": false, "cancelled": true});
            }
            let query = Query { symbol, timeframe: tf, start: When::from(&start), ..Query::default() };
            let out = match app.services.market.get_candles(&query, &log) {
                Ok(df) => json!({"symbol": symbol, "ok": true, "rows": df.len(), "last": df.close.last()}),
                Err(e) => json!({"symbol": symbol, "ok": false, "error": e.to_string()}),
            };
            jobs::progress(1, Some(symbol));
            out
        });
        checkpoint()?;
        Ok(json!({"results": results, "log": log.entries(), "offline": log.is_offline()}))
    })
}

// -------------------------------------------------- settings, diagnostics

fn update_settings(app: &App, i: &Input) -> Answer {
    let empty = Map::new();
    let values = i.body.as_object().unwrap_or(&empty);
    if let Some(url) = values.get("webhook_discord_url").filter(|v| !v.is_null() && *v != "") {
        webhooks::check_discord_url(url.as_str().unwrap_or("")).map_err(|e| Fault::Status(422, e))?;
    }
    let updated = app.services.store().update_settings(values)?;
    webhooks::register_secrets(&updated);
    json_of(updated)
}

fn update_mcp_settings(app: &App, i: &Input) -> Answer {
    app.mcp_settings.update(i.body()?)?;
    let status = app.mcp_status();
    let shown = ["enabled", "live_sync", "sync_target", "require_token"].map(|k| (k.to_string(), status[k].clone()));
    app.events.publish("mcp_settings", &Value::Object(shown.into_iter().collect()));
    Ok(Reply::Json(status))
}

fn diagnostics_bundle(app: &App, _: &Input) -> Answer {
    let (store, python) = (app.services.store(), app.services.plugins.python());
    let offline = app.services.market.network().is_offline();
    Ok(Reply::File {
        kind: "application/zip",
        name: format!("backaxis-diagnostics-{}.zip", chrono::Local::now().format("%Y%m%d-%H%M%S")),
        cache: false,
        content: diagnostics::bundle(store, python, &app.options.log_dir, offline)?,
    })
}
