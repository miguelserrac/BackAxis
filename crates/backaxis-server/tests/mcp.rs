//! The MCP server, compared with a session recorded with the Python application.

mod common;

#[path = "common/replay.rs"]
mod replay;

#[allow(dead_code)]
#[path = "../../backaxis-engine/tests/common/services.rs"]
mod services;

use std::collections::BTreeSet;
use std::io::{BufRead, BufReader, Write};
use std::net::SocketAddr;
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::Duration;

use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::http::Request;
use backaxis_engine::host::{Host, Query};
use backaxis_engine::logbook::RunLog;
use backaxis_engine::validate::Object;
use backaxis_server::events::EventHub;
use backaxis_server::mcp::service::{Limits, Live, McpService};
use backaxis_server::mcp::settings::{McpSettingsStore, McpSettingsUpdate};
use backaxis_server::runs::RunStore;
use backaxis_server::services::Services;
use common::{market, rows, temp_store, FakeProvider};
use replay::Server;
use serde_json::{json, Value};
use tempfile::TempDir;
use tower::ServiceExt;

/// The tools without a server.
struct Tools {
    mcp: McpService,
    services: Arc<Services>,
    runs: Arc<RunStore>,
    provider: Arc<FakeProvider>,
    _dir: TempDir,
}

impl Tools {
    fn new() -> Self {
        Self::with(Limits::default(), None)
    }

    fn with(limits: Limits, live: Option<Live>) -> Self {
        let (dir, store) = temp_store();
        let provider = FakeProvider::walk();
        let services = Arc::new(Services::new(market(&store, provider.clone())));
        let runs = Arc::new(RunStore::default());
        let mcp = McpService::new(services.clone(), runs.clone(), live, limits);
        Tools { mcp, services, runs, provider, _dir: dir }
    }

    fn call(&self, tool: &str, args: Value) -> Result<Value, String> {
        self.mcp.call(tool, args.as_object().unwrap().clone())
    }

    fn ok(&self, tool: &str, args: Value) -> Value {
        self.call(tool, args).unwrap_or_else(|e| panic!("{e}"))
    }

    /// The call must be refused with a message that contains `expected`.
    fn refused(&self, tool: &str, args: Value, expected: &str) {
        let error = self.call(tool, args.clone()).expect_err(&format!("{tool} accepted {args}"));
        assert!(error.contains(expected), "{args}: {error}");
    }
}

/// `base` with other values in some fields.
fn with(base: Value, changes: Value) -> Value {
    let mut out: Object = base.as_object().unwrap().clone();
    out.extend(changes.as_object().unwrap().clone());
    out.into()
}

fn five_years(changes: Value) -> Value {
    with(json!({"symbol": "AAPL", "start": "2016-01-01", "end": "2020-12-31"}), changes)
}

fn keys(v: &Value) -> BTreeSet<&str> {
    v.as_object().unwrap().keys().map(String::as_str).collect()
}

fn numbers(list: &Value, key: &str) -> Vec<f64> {
    rows(list).iter().map(|r| r[key].as_f64().unwrap()).collect()
}

fn is_descending(v: &[f64]) -> bool {
    v.windows(2).all(|w| w[0] >= w[1])
}

#[test]
fn recorded_session() {
    replay::replay("mcp", |path, expected, ours| {
        let json = &mut expected["json"];
        // The recorded application did not know its release.
        if json["result"]["serverInfo"]["version"] == "0.1.0" {
            json["result"]["serverInfo"]["version"] = backaxis_engine::VERSION.into();
        }
        for v in [&mut *expected, &mut *ours] {
            let json = &mut v["json"];
            if path.starts_with("/api/mcp/") {
                json["stdio"] = Value::Null;
                if !json["activity"]["last_at"].is_null() {
                    json["activity"]["last_at"] = "<hidden>".into();
                }
                continue;
            }
            let result = &mut json["result"];
            if result.get("structuredContent").is_none() {
                continue;
            }
            // The text is the same JSON, for clients that do not read structured content.
            let text: Value = serde_json::from_str(result["content"][0]["text"].as_str().unwrap()).unwrap();
            assert_eq!(text, result["structuredContent"]);
            result["content"][0]["text"] = Value::Null;
            let content = &mut result["structuredContent"];
            if let Some(ms) = content.get_mut("elapsed_ms") {
                *ms = Value::Null;
            }
            for series in content.get_mut("series").and_then(Value::as_array_mut).into_iter().flatten() {
                series["updated"] = Value::Null;
            }
        }
    });
}

// ---------------------------------------------------------------- catalogue

#[test]
fn test_list_strategies_describes_params_and_presets() {
    let out = Tools::new().ok("list_strategies", json!({}));
    let find = |list: &Value, key: &str, id: &str| rows(list).iter().find(|s| s[key] == id).unwrap().clone();
    for id in ["ma_cross", "rsi_reversion", "bollinger", "macd", "donchian"] {
        find(&out["strategies"], "id", id);
    }
    let params = &find(&out["strategies"], "id", "ma_cross")["params"];
    let fast = find(params, "key", "fast");
    assert_eq!(fast["type"], "int");
    assert!(keys(&fast).is_superset(&["min", "max", "default"].into()));
    let ma_type = find(params, "key", "ma_type");
    assert!(ma_type["type"] == "choice" && rows(&ma_type["options"]).contains(&json!("SMA")));
    let presets: BTreeSet<_> = rows(&out["presets"]).iter().map(|p| p["id"].as_str().unwrap()).collect();
    assert_eq!(presets, ["conservative", "balanced", "momentum", "crypto_spot", "crypto_perp", "intraday"].into());
    assert!(rows(&out["timeframes"]).contains(&json!("1d")) && rows(&out["rank_metrics"]).contains(&json!("sharpe")));
}

#[test]
fn test_list_cached_tickers_and_summary_use_cache_first() {
    let t = Tools::new();
    assert_eq!(t.ok("list_cached_tickers", json!({}))["count"], 0);
    let summary = |start: &str, end: &str| {
        t.ok("get_market_data_summary", json!({"symbol": "AAPL", "timeframe": "1d", "start": start, "end": end}))
    };
    let first = summary("2018-01-01", "2020-12-31");
    let calls = t.provider.calls().len();
    assert!(first["from_cache"] == false && first["bars"].as_u64().unwrap() > 500);
    assert!(first["asset"]["asset_class"] == "equity" && first["volatility_ann_pct"].as_f64().unwrap() > 0.0);
    assert!(first.get("candles").is_none()); // summaries never carry raw history
    assert_eq!(summary("2018-06-01", "2020-06-30")["from_cache"], true);
    assert_eq!(t.provider.calls().len(), calls);
    let listed = t.ok("list_cached_tickers", json!({}));
    assert!(listed["count"] == 1 && listed["series"][0]["symbol"] == "AAPL");
    assert_eq!(t.ok("list_cached_tickers", json!({"query": "msft"}))["count"], 0);
}

// --------------------------------------------------------------- validation

#[test]
fn test_run_backtest_rejects_invalid_input() {
    let t = Tools::new();
    for (args, message) in [
        (json!({"symbol": "AA PL; rm"}), "Invalid symbol"),
        (json!({"symbol": " "}), "Invalid symbol"),
        (json!({"symbol": ""}), "symbol\n  String should have at least 1 character"),
        (json!({"timeframe": "3m"}), "timeframe\n  Input should be '15m', '1h', '4h', '1d' or '1wk'"),
        (json!({"start": "01/02/2020"}), "ISO date"),
        (json!({"start": "2020-02-30"}), "not a valid date"),
        (json!({"start": "2021-01-01", "end": "2020-01-01"}), "start must be before end"),
        (json!({"strategy": "nope"}), "Unknown strategy"),
        (json!({"params": {"speed": 3}}), "Unknown parameter"),
        (json!({"params": {"fast": 0}}), "must be >="),
        (json!({"params": {"fast": 10.5}}), "must be an integer"),
        (json!({"params": {"fast": "ten"}}), "must be a number"),
        (json!({"params": {"ma_type": "WMA"}}), "must be one of"),
        (json!({"params": {"fast": 60, "slow": 20}}), "Fast period must be shorter"),
        (json!({"preset": "yolo"}), "preset\n  Input should be 'conservative'"),
        (json!({"advanced": {"custom_spec": {}}}), "reserved"),
        (json!({"advanced": {"exec": "import os"}}), "Unknown or reserved"),
        (json!({"advanced": {"max_leverage": 500}}), "max_leverage"),
        (json!({"commission_pct": -1}), "commission_pct"),
    ] {
        t.refused("run_backtest", five_years(args), message);
    }
    assert!(t.provider.calls().is_empty());
}

#[test]
fn arguments_sent_as_json_text_are_understood() {
    let t = Tools::new();
    let out = t.ok("run_backtest", five_years(json!({"params": "{\"fast\": 10, \"slow\": 40}"})));
    assert_eq!(out["params"], json!({"fast": 10, "slow": 40, "ma_type": out["params"]["ma_type"]}));
    let out = t.ok("run_portfolio_backtest", json!({"symbols": "[\"AAPL\", \"MSFT\"]", "start": "2016-01-01"}));
    assert_eq!(out["symbols"], json!(["AAPL", "MSFT"]));
    t.refused("run_portfolio_backtest", json!({"symbols": "AAPL"}), "symbols\n  Input should be a valid list");
}

#[test]
fn test_run_backtest_uses_real_engine() {
    let t = Tools::new();
    let args =
        json!({"strategy": "ma_cross", "params": {"fast": 10, "slow": 40}, "stop_loss_pct": 8, "oos_ratio": 0.3});
    let out = t.ok("run_backtest", five_years(args));
    let id = out["run_id"].as_str().unwrap();
    assert_eq!(out["strategy"]["id"], "ma_cross");
    assert!(out["params"]["fast"] == 10 && out["settings"]["stop_loss_pct"] == 8.0);
    assert_eq!(out["metrics"]["total_trades"], out["trades_summary"]["total"]);
    assert!(out["trades_summary"]["total"].as_u64().unwrap() > 0);
    assert!(!keys(&out["split"]["is"]).is_empty() && !keys(&out["split"]["oos"]).is_empty());
    for warning in rows(&out["validation_warnings"]) {
        assert!(keys(warning).is_superset(&["code", "message"].into()));
    }
    assert!(out.get("candles").is_none() && out.to_string().len() < 20_000); // compact answer
    let stored = t.runs.get(id).unwrap();
    // The full run stays available to the UI.
    assert_eq!(rows(&stored["candles"]["t"]).len() as u64, out["period"]["bars"]);
}

#[test]
fn test_preset_then_explicit_fields() {
    let out = Tools::new().ok("run_backtest", five_years(json!({"preset": "balanced", "commission_pct": 0.2})));
    assert!(out["settings"]["sizing"] == "vol_target" && out["settings"]["stop_atr"] == 2.5);
    assert_eq!(out["settings"]["commission_pct"], 0.2); // the explicit field wins over the preset
}

#[test]
fn test_short_and_both_directions() {
    let args = json!({"direction": "both", "params": {"fast": 10, "slow": 40}});
    let trades = &Tools::new().ok("run_backtest", five_years(args))["trades_summary"];
    assert!(trades["long"].as_u64().unwrap() > 0 && trades["short"].as_u64().unwrap() > 0);
}

#[test]
fn test_run_id_reuses_settings() {
    let t = Tools::new();
    let args = json!({"params": {"fast": 12, "slow": 48}, "trailing_stop_pct": 5});
    let first = t.ok("run_backtest", five_years(args));
    let second = t.ok("run_backtest", json!({"symbol": "AAPL", "run_id": first["run_id"], "commission_pct": 0.3}));
    assert!(second["params"]["fast"] == 12 && second["settings"]["trailing_stop_pct"] == 5.0);
    assert!(second["settings"]["commission_pct"] == 0.3 && second["period"] == first["period"]);
    t.refused("run_backtest", json!({"symbol": "AAPL", "run_id": "missing"}), "not found");
}

// ---------------------------------------------------------------- trade log

#[test]
fn test_trade_log_pagination_and_filters() {
    let t = Tools::new();
    t.refused("get_trade_log", json!({}), "No backtest");
    let run = t.ok("run_backtest", five_years(json!({"direction": "both", "params": {"fast": 10, "slow": 40}})));
    let total = run["trades_summary"]["total"].as_u64().unwrap();
    let page = t.ok("get_trade_log", json!({"page_size": 5}));
    assert!(page["run_id"] == run["run_id"] && page["total"] == total && rows(&page["trades"]).len() == 5);
    assert_eq!(page["pages"], total.div_ceil(5));
    let log = |extra: Value| t.ok("get_trade_log", with(json!({"run_id": run["run_id"], "page_size": 200}), extra));
    let wins = log(json!({"filter": "wins"}));
    assert_eq!(wins["total"], run["trades_summary"]["wins"]);
    assert!(numbers(&wins["trades"], "pnl").iter().all(|p| *p > 0.0));
    assert!(rows(&log(json!({"filter": "short"}))["trades"]).iter().all(|t| t["side"] == "short"));
    assert!(is_descending(&numbers(&log(json!({"sort": "pnl"}))["trades"], "pnl")));
    t.refused("get_trade_log", json!({"page_size": 10_000}), "page_size");
    t.refused("get_trade_log", json!({"filter": "everything"}), "filter");
    t.refused("get_trade_log", json!({"run_id": "nope"}), "not found");
}

// ------------------------------------------------------- compare / optimize

#[test]
fn test_compare_strategies_ranks_and_limits() {
    let t = Tools::new();
    let strategies = |ids: &[&str]| ids.iter().map(|id| json!({"strategy": id})).collect::<Vec<_>>();
    let three = strategies(&["ma_cross", "macd", "donchian"]);
    let out = t.ok("compare_strategies", five_years(json!({"strategies": three, "rank_by": "total_return_pct"})));
    let values = numbers(&out["rows"], "total_return_pct");
    assert!(values.len() == 3 && is_descending(&values) && out["rows"][0]["rank"] == 1);
    let one = strategies(&["ma_cross"]);
    let several = json!({"symbols": ["AAPL", "MSFT"], "strategies": one, "start": "2016-01-01"});
    let out = t.ok("compare_strategies", several);
    let symbols: BTreeSet<_> = rows(&out["rows"]).iter().map(|r| r["symbol"].as_str().unwrap()).collect();
    assert_eq!(symbols, ["AAPL", "MSFT"].into());
    let nine = json!({"symbols": ["A", "B", "C"], "strategies": strategies(&["ma_cross", "macd", "rsi_reversion"])});
    t.refused("compare_strategies", nine, "Too many runs");
    t.refused("compare_strategies", json!({"symbol": "AAPL", "rank_by": "luck"}), "rank_by");
    let bogus = json!({"symbol": "AAPL", "strategies": [{"strategy": "ma_cross", "params": {"bogus": 1}}]});
    t.refused("compare_strategies", bogus, "Unknown parameter");
}

fn axis(key: &str, start: f64, stop: f64, step: f64) -> Value {
    json!({"key": key, "start": start, "stop": stop, "step": step})
}

fn ma_cross(changes: Value) -> Value {
    five_years(with(json!({"strategy": "ma_cross"}), changes))
}

#[test]
fn test_optimize_returns_top_and_overfitting_warnings() {
    let args = json!({
        "x": axis("fast", 5.0, 25.0, 5.0), "y": axis("slow", 40.0, 100.0, 20.0), "metric": "sharpe", "top_n": 3,
    });
    let out = Tools::new().ok("optimize_parameters", ma_cross(args));
    assert!(out["combinations"] == 5 * 4 && rows(&out["top"]).len() == 3);
    // Overfitting is controlled with a split by default.
    assert!(out["ranking"] == "in-sample" && out["top"][0]["oos"].is_object());
    let sharpe: Vec<f64> = rows(&out["top"]).iter().map(|t| t["is"]["sharpe"].as_f64().unwrap()).collect();
    assert!(is_descending(&sharpe));
    assert!(!rows(&out["warnings"]).is_empty());
}

#[test]
fn test_optimize_limits_prevent_huge_grids() {
    let t = Tools::new();
    let refused = |args: Value, message: &str| t.refused("optimize_parameters", ma_cross(args), message);
    let (x, y) = (axis("fast", 2.0, 100.0, 1.0), axis("slow", 10.0, 300.0, 5.0));
    refused(json!({"x": x, "y": y}), "Grid too large");
    refused(json!({"x": axis("fast", 2.0, 1e7, 1.0)}), "too many values");
    refused(json!({"x": axis("ma_type", 1.0, 2.0, 1.0)}), "not numeric");
    refused(json!({"x": axis("fast", -50.0, 10.0, 5.0)}), "within");
    let fast = axis("fast", 5.0, 10.0, 5.0);
    refused(json!({"x": fast, "y": fast}), "different");
}

#[test]
fn test_custom_limits_are_respected() {
    let t = Tools::with(Limits { combinations: 10, ..Limits::default() }, None);
    let args = json!({"x": axis("fast", 5.0, 30.0, 5.0), "y": axis("slow", 40.0, 60.0, 10.0)});
    t.refused("optimize_parameters", ma_cross(args), "limit is 10");
}

// ------------------------------------------------------- validation suites

#[test]
fn test_monte_carlo_limits_and_result() {
    let t = Tools::new();
    t.refused("run_monte_carlo", five_years(json!({"iterations": 50_000})), "iterations");
    let run = t.ok("run_backtest", five_years(json!({"params": {"fast": 10, "slow": 40}})));
    let out = t.ok("run_monte_carlo", json!({"run_id": run["run_id"], "iterations": 200, "seed": 1}));
    assert!(out["iterations"] == 200 && (0.0..=100.0).contains(&out["prob_ruin_pct"].as_f64().unwrap()));
    let final_return = keys(&out["final_return_pct"]);
    assert!(final_return.is_superset(&["p5", "p50", "p95"].into()) && !final_return.contains("hist"));
}

#[test]
fn test_walk_forward_limits_and_result() {
    let t = Tools::new();
    let x = axis("fast", 5.0, 20.0, 5.0);
    t.refused("run_walk_forward", ma_cross(json!({"x": x, "folds": 50})), "folds");
    // 150 combinations x 10 folds
    let large = json!({"x": axis("fast", 2.0, 31.0, 1.0), "y": axis("slow", 50.0, 90.0, 10.0), "folds": 10});
    t.refused("run_walk_forward", ma_cross(large), "Walk-forward too large");
    let out = t.ok("run_walk_forward", ma_cross(json!({"x": x, "folds": 3})));
    assert!(out.get("wfe_pct").is_some() && out["folds"][0]["test"][0].as_str().unwrap().starts_with("20"));
}

#[test]
fn test_portfolio_limits_and_result() {
    let t = Tools::new();
    let many: Vec<String> = (0..11).map(|i| format!("S{i}")).collect();
    t.refused("run_portfolio_backtest", json!({"symbols": many}), "at most 10 items");
    let weights = json!({"symbols": ["AAPL", "MSFT"], "weights": [1.0]});
    t.refused("run_portfolio_backtest", weights, "one value per symbol");
    let period = |args: Value| with(json!({"start": "2016-01-01", "end": "2020-12-31"}), args);
    let out = t.ok("run_portfolio_backtest", period(json!({"symbols": ["AAPL", "MSFT"]})));
    assert!(rows(&out["components"]).len() == 2 && rows(&out["correlation"]).len() == 2);
    assert!(out["metrics"].get("total_return_pct").is_some());
    // A repeated ticker keeps its weights (merged) and is reported.
    let repeated = json!({"symbols": ["AAPL", "MSFT", "aapl"], "weights": [10, 80, 10], "rebalance": "none"});
    let out = t.ok("run_portfolio_backtest", period(repeated));
    assert_eq!(out["symbols"], json!(["AAPL", "MSFT"]));
    let weights: Vec<f64> = numbers(&out["components"], "avg_weight_pct").iter().map(|w| w.round()).collect();
    assert_eq!(weights, [20.0, 80.0]);
    assert!(rows(&out["warnings"]).iter().any(|w| w.as_str().unwrap().contains("AAPL")));
}

// ------------------------------------------------ downloads and concurrency

#[test]
fn test_download_budget_limits_network_requests() {
    let t = Tools::with(Limits { downloads: 1, ..Limits::default() }, None);
    let args = |symbol: &str, start: &str, end: &str| json!({"symbol": symbol, "start": start, "end": end});
    t.ok("get_market_data_summary", args("AAPL", "2019-01-01", "2020-01-01"));
    t.refused("get_market_data_summary", args("MSFT", "2019-01-01", "2020-01-01"), "Download limit reached (1 ");
    // Candles in the cache are free, and the application itself has no budget at all.
    t.ok("get_market_data_summary", args("AAPL", "2019-03-01", "2019-12-01"));
    let query = Query {
        symbol: "MSFT",
        timeframe: "1d",
        start: backaxis_engine::host::When::Date("2019-01-01"),
        end: backaxis_engine::host::When::Date("2020-01-01"),
        ..Query::default()
    };
    t.services.candles(&query, &RunLog::default()).unwrap();
}

#[test]
fn test_concurrent_heavy_jobs_are_bounded() {
    let t = Tools::with(Limits { concurrent_jobs: 1, ..Limits::default() }, None);
    let busy = t.mcp.slot().unwrap();
    t.refused("run_backtest", five_years(json!({})), "busy with 1 heavy jobs");
    drop(busy);
    assert!(t.ok("run_backtest", five_years(json!({})))["run_id"].is_string());
}

#[test]
fn test_live_sync_announces_runs() {
    let dir = tempfile::tempdir().unwrap();
    let settings = Arc::new(McpSettingsStore::open(dir.path().join("mcp.json")));
    let events = Arc::new(EventHub::default());
    let t = Tools::with(Limits::default(), Some(Live { events: events.clone(), settings: settings.clone() }));
    let sync = |on: bool| {
        settings.update(McpSettingsUpdate { live_sync: Some(on), ..McpSettingsUpdate::default() }).unwrap();
    };
    let _window = events.stream();
    sync(false);
    assert_eq!(t.ok("run_backtest", five_years(json!({})))["shown_in_app"], false);
    sync(true);
    assert_eq!(t.ok("run_backtest", five_years(json!({})))["shown_in_app"], true);
}

#[test]
fn test_event_hub_streams_to_subscribers() {
    let s = Server::start();
    let response = s.client.get(format!("{}/api/events", s.url)).send().unwrap();
    let mut lines = BufReader::new(response).lines().map(Result::unwrap).filter(|l| !l.is_empty());
    assert_eq!(lines.next().unwrap(), ": connected");
    assert_eq!(s.app.events.listeners(), 1);
    enable(&s);
    assert_eq!(lines.next().unwrap(), "event: mcp_settings");
    lines.next();
    let out = call(&s, "run_backtest", five_years(json!({})))["structuredContent"].clone();
    assert_eq!(out["shown_in_app"], true);
    assert_eq!(lines.next().unwrap(), "event: mcp_run");
    let data: Value = serde_json::from_str(lines.next().unwrap().strip_prefix("data: ").unwrap()).unwrap();
    assert!(data["run_ref"] == out["run_id"] && data["symbol"] == "AAPL");
    assert_eq!(lines.next().unwrap(), "event: mcp_activity");
    assert_eq!(lines.next().unwrap(), r#"data: {"tool":"run_backtest","ok":true,"calls":1}"#);
    s.app.events.publish("mcp_run", &json!({"run_ref": "abc"}));
    assert_eq!(lines.next().unwrap(), "event: mcp_run");
    assert_eq!(lines.next().unwrap(), r#"data: {"run_ref":"abc"}"#);
}

// ----------------------------------------------------------------- settings

#[test]
fn test_settings_store_persists_and_validates() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("mcp.json");
    let s = McpSettingsStore::open(&path);
    assert!(!s.get().enabled && s.get().port == 8765);
    let none = McpSettingsUpdate::default;
    s.update(McpSettingsUpdate { enabled: Some(true), port: Some(9123), require_token: Some(true), ..none() }).unwrap();
    let reloaded = McpSettingsStore::open(&path).get();
    assert!(reloaded.enabled && reloaded.port == 9123 && reloaded.token.len() >= 24);
    assert!(s.check_token(Some(&reloaded.token)) && !s.check_token(Some("wrong")) && !s.check_token(None));
    assert_ne!(s.regenerate_token().unwrap().token, reloaded.token);
    std::fs::write(&path, "{not json").unwrap();
    assert!(!McpSettingsStore::open(&path).get().enabled); // a corrupt file falls back to safe defaults
}

// --------------------------------------------------------------- HTTP rules

fn enable(s: &Server) {
    assert_eq!(s.send("PUT", "/api/mcp/settings", Some(&json!({"enabled": true}))).0, 200);
}

fn message(method: &str, params: Value) -> Value {
    json!({"jsonrpc": "2.0", "id": 1, "method": method, "params": params})
}

fn initialize() -> Value {
    let client = json!({"name": "test", "version": "1"});
    message("initialize", json!({"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": client}))
}

fn rpc_with(s: &Server, body: &str, headers: &[(&str, &str)]) -> (u16, Value) {
    let mut request = s.client.post(format!("{}/mcp", s.url)).body(body.to_string());
    let usual = [("accept", "application/json, text/event-stream"), ("content-type", "application/json")];
    for (k, v) in usual.iter().chain(headers) {
        request = request.header(*k, *v);
    }
    let response = request.send().unwrap();
    let status = response.status().as_u16();
    (status, serde_json::from_slice(&response.bytes().unwrap()).unwrap_or_default())
}

fn rpc(s: &Server, body: &Value) -> (u16, Value) {
    rpc_with(s, &body.to_string(), &[("mcp-protocol-version", "2025-06-18")])
}

fn call(s: &Server, tool: &str, arguments: Value) -> Value {
    let (status, body) = rpc(s, &message("tools/call", json!({"name": tool, "arguments": arguments})));
    assert_eq!(status, 200, "{body}");
    body["result"].clone()
}

#[test]
fn test_mcp_endpoint_hidden_while_disabled() {
    let s = Server::start();
    assert_eq!(s.get("/api/mcp/status").1["enabled"], false);
    assert_eq!(rpc(&s, &initialize()).0, 404);
}

#[test]
fn test_mcp_endpoint_end_to_end() {
    let s = Server::start();
    let status = s.send("PUT", "/api/mcp/settings", Some(&json!({"enabled": true}))).1;
    assert!(status["running"] == true && status["url"] == "http://127.0.0.1:8765/mcp");
    let (code, answer) = rpc(&s, &initialize());
    assert!(code == 200 && answer["result"]["serverInfo"]["name"] == "backaxis");
    let tools = rpc(&s, &message("tools/list", json!({}))).1;
    let names: Vec<_> = rows(&tools["result"]["tools"]).iter().map(|t| t["name"].as_str().unwrap()).collect();
    let expected = [
        "list_strategies",
        "list_cached_tickers",
        "get_market_data_summary",
        "run_backtest",
        "compare_strategies",
        "optimize_parameters",
        "get_trade_log",
        "run_monte_carlo",
        "run_walk_forward",
        "run_signal_scanner",
        "run_portfolio_backtest",
    ];
    assert_eq!(names, expected);
    let run = call(&s, "run_backtest", five_years(json!({"params": {"fast": 10, "slow": 40}})));
    assert!(run["isError"] == false);
    assert!(run["structuredContent"]["metrics"]["total_trades"].as_u64().unwrap() > 0);
    let id = &run["structuredContent"]["run_id"];
    // The UI can load the run of the MCP client.
    assert_eq!(s.get(&format!("/api/runs/{}", id.as_str().unwrap())).0, 200);
    let log = call(&s, "get_trade_log", json!({"run_id": id, "page_size": 3}));
    assert_eq!(rows(&log["structuredContent"]["trades"]).len(), 3);
    let bad = call(&s, "run_backtest", five_years(json!({"params": {"fast": 60, "slow": 20}})));
    assert!(bad["isError"] == true && bad["content"][0]["text"].as_str().unwrap().contains("Fast period"));
    assert_eq!(call(&s, "run_backtest", json!({"symbol": "AAPL", "timeframe": "2m"}))["isError"], true);
    assert_eq!(call(&s, "run_monte_carlo", json!({"symbol": "AAPL", "iterations": 100_000}))["isError"], true);
    assert_eq!(s.get("/api/mcp/status").1["activity"]["calls"], 3);
    // Disabled at once, without a restart.
    s.send("PUT", "/api/mcp/settings", Some(&json!({"enabled": false})));
    assert_eq!(rpc(&s, &initialize()).0, 404);
}

#[test]
fn test_mcp_endpoint_rejects_remote_clients_and_foreign_hosts() {
    let s = Server::start();
    enable(&s);
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    let from = |client: Option<&str>| {
        let mut request = Request::post("/mcp")
            .header("host", "127.0.0.1:8765")
            .header("accept", "application/json")
            .header("content-type", "application/json")
            .body(Body::from(initialize().to_string()))
            .unwrap();
        if let Some(client) = client {
            request.extensions_mut().insert(ConnectInfo(client.parse::<SocketAddr>().unwrap()));
        }
        runtime.block_on(s.app.router().oneshot(request)).unwrap().status().as_u16()
    };
    assert_eq!(from(Some("192.168.1.20:40000")), 403);
    assert_eq!(from(None), 403);
    assert_eq!(from(Some("127.0.0.1:40001")), 200);
    // Protection against DNS rebinding.
    let body = initialize().to_string();
    assert_eq!(rpc_with(&s, &body, &[("host", "attacker.example:8765")]).0, 421);
    for origin in ["https://localhost:1", "http://localhost.evil.example:80", "null"] {
        assert_eq!(rpc_with(&s, &body, &[("origin", origin)]).0, 403, "{origin}");
    }
}

/// Answers of the Python server to requests that are not part of the recorded session.
#[test]
fn unusual_messages_are_answered() {
    let s = Server::start();
    enable(&s);
    let error = |body: Value, status: u16, code: i64, id: Value| {
        let (got, answer) = rpc(&s, &body);
        assert_eq!((got, &answer["error"]["code"], &answer["id"]), (status, &json!(code), &id), "{body}: {answer}");
    };
    error(message("tools/call", json!({})), 200, -32602, json!(1));
    error(message("tools/call", json!({"name": 5})), 200, -32602, json!(1));
    error(message("tools/call", json!({"name": "list_strategies", "arguments": [1]})), 200, -32602, json!(1));
    error(message("resources/read", json!({"uri": "x://y"})), 200, -32602, json!(1));
    error(message("prompts/get", json!({"name": "x"})), 200, -32602, json!(1));
    error(message("logging/setLevel", json!({"level": "info"})), 200, -32601, json!(1));
    error(message("initialize", json!({})), 200, -32602, json!(1));
    error(message("ping", json!([1])), 400, -32600, json!(1));
    error(json!([message("ping", json!({}))]), 400, -32600, Value::Null);
    error(json!({"jsonrpc": "2.0", "id": 1.5, "method": "ping"}), 400, -32600, Value::Null);
    error(json!({"jsonrpc": "1.0", "id": 4, "method": "ping"}), 400, -32600, json!(4));
    assert_eq!(rpc(&s, &json!({"jsonrpc": "2.0", "id": 4, "result": {}})), (202, Value::Null));
    let ping = json!({"jsonrpc": "2.0", "id": "abc", "method": "ping"});
    assert_eq!(rpc(&s, &ping), (200, json!({"jsonrpc": "2.0", "id": "abc", "result": {}})));
    let nothing = message("tools/call", json!({"name": "list_cached_tickers", "arguments": null}));
    assert_eq!(rpc(&s, &nothing).1["result"]["structuredContent"]["count"], 0);
    // A client may announce one version in the header and negotiate another one.
    let other = [("mcp-protocol-version", "2025-11-25")];
    assert_eq!(rpc_with(&s, &initialize().to_string(), &other).1["result"]["protocolVersion"], "2025-06-18");
}

/// The protocol without handshake: every request carries its version.
#[test]
fn clients_of_the_newest_protocol_are_served() {
    let s = Server::start();
    enable(&s);
    let meta = json!({
        "io.modelcontextprotocol/protocolVersion": "2026-07-28",
        "io.modelcontextprotocol/clientCapabilities": {},
        "io.modelcontextprotocol/clientInfo": {"name": "test", "version": "1"},
    });
    let send = |method: &str, params: Value, extra: &[(&str, &str)]| {
        let body = message(method, with(params, json!({"_meta": meta}))).to_string();
        let headers = [&[("mcp-protocol-version", "2026-07-28"), ("mcp-method", method)], extra].concat();
        let (status, answer) = rpc_with(&s, &body, &headers);
        assert_eq!(status, 200, "{answer}");
        answer["result"].clone()
    };
    assert_eq!(rows(&send("tools/list", json!({}), &[])["tools"]).len(), 11);
    assert!(send("server/discover", json!({}), &[])["instructions"].is_string());
    let args = json!({"name": "list_cached_tickers", "arguments": {}});
    let answer = send("tools/call", args, &[("mcp-name", "list_cached_tickers")]);
    assert_eq!(answer["structuredContent"]["count"], 0);
}

#[test]
fn test_mcp_bearer_token() {
    let s = Server::start();
    let secure = json!({"enabled": true, "require_token": true});
    let status = s.send("PUT", "/api/mcp/settings", Some(&secure)).1;
    let token = status["token"].as_str().unwrap();
    let body = initialize().to_string();
    let response = s.client.post(format!("{}/mcp", s.url)).body(body.clone()).send().unwrap();
    assert_eq!(response.status(), 401);
    assert!(response.headers()["www-authenticate"].to_str().unwrap().starts_with("Bearer"));
    let with_token = |t: &str| rpc_with(&s, &body, &[("authorization", &format!("Bearer {t}"))]).0;
    assert_eq!((with_token("nope"), with_token(token)), (401, 200));
    let new = s.post("/api/mcp/token", &json!({})).1["token"].as_str().unwrap().to_string();
    assert_ne!(new, token);
    assert_eq!((with_token(token), with_token(&new)), (401, 200));
}

#[test]
fn test_status_exposes_connection_snippets() {
    let s = Server::start();
    let update = |v: Value| s.send("PUT", "/api/mcp/settings", Some(&v));
    let status = update(json!({"port": 9100, "live_sync": false, "sync_target": "focused"})).1;
    assert!(status["port"] == 8765 && status["configured_port"] == 9100 && status["port_matches"] == false);
    assert!(status["live_sync"] == false && status["sync_target"] == "focused" && status["token"].is_null());
    let args = rows(&status["stdio"]["args"]);
    let data_dir = s.app.services.store().path().parent().unwrap().to_string_lossy();
    assert!(args.contains(&json!("--mcp")) && args.last() == Some(&json!(data_dir)));
    assert_eq!(update(json!({"port": 22})).0, 422);
    assert_eq!(update(json!({"token": "chosen"})).0, 200); // ignored field
    assert_eq!(s.get("/api/mcp/status").1["require_token"], false);
}

// -------------------------------------------------------------- entry point

#[test]
fn test_engine_refuses_non_loopback_host() {
    let out = Command::new(env!("CARGO_BIN_EXE_backaxis-engine")).args(["--host", "0.0.0.0"]).output().unwrap();
    assert!(out.status.code() == Some(2) && String::from_utf8_lossy(&out.stderr).contains("loopback"));
}

#[test]
fn test_stdio_mode_serves_tools() {
    let dir = tempfile::tempdir().unwrap();
    let mut engine = Command::new(env!("CARGO_BIN_EXE_backaxis-engine"))
        .args(["--mcp", "--log-level", "warning", "--data-dir"])
        .arg(dir.path())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = engine.stdin.take().unwrap();
    let mut output = BufReader::new(engine.stdout.take().unwrap()).lines();
    let mut send = |v: Value| writeln!(input, "{v}").unwrap();
    let mut answer = || -> Value { serde_json::from_str(&output.next().unwrap().unwrap()).unwrap() };
    send(initialize());
    assert_eq!(answer()["result"]["serverInfo"]["name"], "backaxis");
    send(json!({"jsonrpc": "2.0", "method": "notifications/initialized"}));
    send(message("tools/list", json!({})));
    assert!(rows(&answer()["result"]["tools"]).iter().any(|t| t["name"] == "run_backtest"));
    send(message("tools/call", json!({"name": "list_cached_tickers", "arguments": {}})));
    assert_eq!(answer()["result"]["structuredContent"]["count"], 0);
    assert!(dir.path().join("backaxis_cache.db").exists()); // the data directory it was given
    drop(input);
    for _ in 0..150 {
        if let Some(status) = engine.try_wait().unwrap() {
            assert!(status.success());
            return;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    engine.kill().unwrap();
    panic!("the engine is still running after its client left");
}

#[test]
fn test_imported_csv_outside_requested_range_is_a_clear_error() {
    let t = Tools::new();
    let days: Vec<String> = (1..29).map(|d| format!("2020-01-{d:02},1,2,0.5,1.5,10")).collect();
    let csv = format!("Date,Open,High,Low,Close,Volume\n{}", days.join("\n"));
    let info = t.services.market.import_csv("tiny.csv", &csv, None).unwrap();
    let args = |start: &str, end: &str| json!({"symbol": info["symbol"], "start": start, "end": end});
    t.refused("get_market_data_summary", args("2023-01-01", "2023-06-01"), "No data");
    assert_eq!(t.ok("get_market_data_summary", args("2020-01-01", "2020-02-01"))["bars"], 28);
}
