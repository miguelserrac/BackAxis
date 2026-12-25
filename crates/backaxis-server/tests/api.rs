//! The HTTP API, compared with a session recorded with the Python application.

mod common;

#[path = "common/replay.rs"]
mod replay;

#[allow(dead_code)]
#[path = "../../backaxis-engine/tests/common/services.rs"]
mod services;

use std::io::{BufRead, BufReader};
use std::sync::Mutex;
use std::time::Duration;

use backaxis_engine::schemas::{BacktestRequest, Request};
use backaxis_server::{diagnostics, logging, paper, webhooks};
use common::rows;
use log::Level;
use replay::Server;
use serde_json::{json, Map, Value};

/// A request with other values in some fields.
fn with(base: &Value, changes: Value) -> Value {
    let mut out = base.clone();
    out.as_object_mut().unwrap().extend(changes.as_object().unwrap().clone());
    out
}

fn base() -> Value {
    json!({"symbol": "AAPL", "timeframe": "1d", "start": "2016-01-01", "end": "2020-12-31", "strategy": "ma_cross"})
}

/// The answer of a request that must succeed.
fn ok((status, body): (u16, Value)) -> Value {
    assert_eq!(status, 200, "{body}");
    body
}

fn number(v: &Value) -> f64 {
    v.as_f64().unwrap_or_else(|| panic!("not a number: {v}"))
}

fn near(v: &Value, expected: f64) {
    assert!((number(v) - expected).abs() <= 1e-9 * expected.abs().max(1.0), "{v} != {expected}");
}

/// Replaces values of the clock or of the machine, wherever they are.
fn hide(v: &mut Value, keys: &[&str]) {
    match v {
        Value::Object(m) => {
            for (k, x) in m.iter_mut() {
                if keys.contains(&k.as_str()) && !x.is_null() {
                    *x = "<hidden>".into();
                } else {
                    hide(x, keys);
                }
            }
        }
        Value::Array(a) => a.iter_mut().for_each(|x| hide(x, keys)),
        _ => {}
    }
}

/// Ids that the server chose.
fn hide_random_ids(jobs: &mut Value) {
    for job in jobs.as_array_mut().unwrap() {
        if job["id"].as_str().is_some_and(|id| id.len() == 32) {
            job["id"] = "<random>".into();
        }
    }
}

/// Symbols are downloaded in parallel, so their lines are mixed. Without an end date they
/// include the current day.
fn sort_log(result: &mut Value) {
    let Some(log) = result.get_mut("log").and_then(Value::as_array_mut) else { return };
    for entry in log.iter_mut() {
        let text = entry["msg"].as_str().unwrap();
        let open_ended = text.starts_with("Downloading").then(|| text.split_once(" → ")).flatten();
        if let Some((start, _)) = open_ended {
            entry["msg"] = start.into();
        }
    }
    log.sort_by_key(|e| e["msg"].to_string());
}

/// The cached series go from the last updated to the first, in whole seconds, so their order depends
/// on whether two downloads fell in the same second. Checks that order, and sorts them by name.
fn sort_series(series: &mut [Value]) {
    assert!(series.is_sorted_by_key(|s| -s["updated_at"].as_i64().unwrap()), "{series:?}");
    series.sort_by_key(|s| [&s["key"], &s["timeframe"]].map(Value::to_string));
}

#[test]
fn recorded_session() {
    replay::replay("api", |path, expected, ours| {
        // The recorded application did not know its release.
        if expected["json"]["version"] == "0.1.0" {
            expected["json"]["version"] = backaxis_engine::VERSION.into();
        }
        for v in [&mut *expected, &mut *ours] {
            if let ("/api/cache", Some(Value::Array(series))) = (path, v.pointer_mut("/json/series")) {
                sort_series(series);
            }
            hide(
                v,
                &[
                    "created_at",
                    "updated_at",
                    "elapsed",
                    "db_size_bytes",
                    "exported_at",
                    "generated_at",
                    "coverage_end",
                ],
            );
            let json = &mut v["json"];
            match path {
                "/api/jobs" => hide_random_ids(json),
                "/api/portfolio" => sort_log(json),
                p if p.starts_with("/api/watchlists/1/refresh") => sort_log(json),
                "/api/jobs/wl-1" => json["message"] = Value::Null, // the last symbol to finish
                // The interpreter is no longer part of the engine.
                "/api/health" => json["python"] = Value::Null,
                "/api/diagnostics/environment" => {
                    for key in ["os", "python", "packages", "sqlite", "cpu_count"] {
                        json.as_object_mut().unwrap().remove(key);
                    }
                    // The temporary directory of Windows contains the user name, which is hidden.
                    if cfg!(windows) {
                        json["log_dir"] = Value::Null;
                    }
                }
                "/api/user-strategies" | "/api/user-strategies/reload" => {
                    json.as_object_mut().unwrap().remove("python_missing");
                    json["folder"] = Value::Null; // the recorder used another directory
                }
                p if p.starts_with("/api/mcp/") => json["stdio"] = Value::Null,
                "/api/diagnostics/bundle" => v["headers"]["content-disposition"] = Value::Null,
                _ => {}
            }
        }
    });
}

#[test]
fn test_health_and_strategies() {
    let s = Server::start();
    assert_eq!(ok(s.get("/api/health"))["status"], "ok");
    let strategies = ok(s.get("/api/strategies"));
    for id in ["ma_cross", "rsi_reversion", "bollinger", "macd", "donchian"] {
        assert!(rows(&strategies).iter().any(|s| s["id"] == id), "{id}");
    }
}

#[test]
fn test_backtest_payload() {
    let s = Server::start();
    let req = with(&base(), json!({"params": {"fast": 10, "slow": 40}, "stop_loss_pct": 8}));
    let body = ok(s.post("/api/backtest", &req));
    let n = rows(&body["candles"]["t"]).len();
    assert!(n > 1000);
    for key in ["equity", "benchmark", "drawdown"] {
        assert_eq!(rows(&body[key]).len(), n, "{key}");
    }
    let m = &body["metrics"];
    for key in [
        "total_return_pct",
        "cagr_pct",
        "benchmark_return_pct",
        "alpha_pct",
        "max_drawdown_pct",
        "sharpe",
        "sortino",
        "win_rate_pct",
        "profit_factor",
        "total_trades",
        "avg_duration_days",
    ] {
        assert!(m.get(key).is_some(), "{key}");
    }
    assert!(!rows(&body["trades"]).is_empty());
    assert_eq!(m["total_trades"], rows(&body["trades"]).len());
    assert!(!rows(&body["log"]).is_empty() && !rows(&body["overlays"]).is_empty());
}

#[test]
fn test_backtest_errors() {
    let s = Server::start();
    let status = |changes| s.post("/api/backtest", &with(&base(), changes)).0;
    assert_eq!(status(json!({"params": {"fast": 60, "slow": 20}})), 400);
    assert_eq!(status(json!({"strategy": "nope"})), 400);
    assert_eq!(status(json!({"timeframe": "3m"})), 422);
}

#[test]
fn test_compare() {
    let s = Server::start();
    let runs: Value = ["ma_cross", "macd", "donchian"].iter().map(|x| with(&base(), json!({"strategy": x}))).collect();
    let body = ok(s.post("/api/compare", &json!({"runs": runs})));
    assert_eq!(rows(&body["runs"]).len(), 3);
    assert!(rows(&body["runs"]).iter().all(|r| r["ok"] == true));
    let last = rows(&body["series"]).last().unwrap();
    assert!(["s0", "s1", "s2"].iter().all(|k| last.get(k).is_some()));
}

#[test]
fn test_optimize_grid() {
    let s = Server::start();
    let req = json!({"base": base(), "x": {"key": "fast", "start": 5, "stop": 30, "step": 5},
                     "y": {"key": "slow", "start": 20, "stop": 80, "step": 10}, "metric": "sharpe"});
    let body = ok(s.post("/api/optimize", &req));
    assert_eq!(body["combinations"], 6 * 7);
    // A fast period that is not shorter than the slow one is rejected.
    let invalid = rows(&body["cells"]).iter().filter(|c| c["valid"] == false);
    assert!(invalid.into_iter().all(|c| number(&c["x"]) >= number(&c["y"])));
    assert_eq!(body["best"]["valid"], true);
}

#[test]
fn trials_are_counted_and_reset() {
    let s = Server::start();
    let url = "/api/trials?symbol=spy&timeframe=1d&strategy=ma_cross";
    let trials = || ok(s.get(url))["trials"].as_i64().unwrap();
    let base = with(&base(), json!({"symbol": "SPY", "strategy": "ma_cross", "timeframe": "1d"}));
    assert_eq!(trials(), 0);
    let manual = with(&base, json!({"params": {"fast": 7, "slow": 35}}));
    ok(s.post("/api/backtest", &manual));
    ok(s.post("/api/backtest", &with(&manual, json!({"commission_pct": 0.5}))));
    assert_eq!(trials(), 1, "other costs are not another combination");
    let grid = json!({"base": base, "x": {"key": "fast", "start": 5, "stop": 15, "step": 5},
                      "y": {"key": "slow", "start": 20, "stop": 40, "step": 10}, "metric": "sharpe"});
    let dsr = |out: Value| ["trials", "run_trials", "previous_trials"].map(|k| out["dsr"][k].as_i64().unwrap());
    assert_eq!(dsr(ok(s.post("/api/optimize", &grid))), [10, 9, 1]);
    assert_eq!((trials(), dsr(ok(s.post("/api/optimize", &grid)))), (10, [10, 9, 1]));
    // Comparisons, simulations and walk-forward folds are not trials.
    ok(s.post("/api/compare", &json!({"runs": [with(&base, json!({"params": {"fast": 8, "slow": 36}}))]})));
    ok(s.post(
        "/api/montecarlo",
        &json!({"base": with(&base, json!({"params": {"fast": 9, "slow": 37}})), "iterations": 100}),
    ));
    assert_eq!(trials(), 10);
    assert_eq!(ok(s.send("DELETE", url, None)), json!({"deleted": 10}));
    assert_eq!(trials(), 0);
    assert_eq!(s.get("/api/trials?symbol=SPY").0, 422);
}

#[test]
fn test_settings_and_saved_backtests() {
    let s = Server::start();
    let settings = ok(s.send("PUT", "/api/settings", Some(&json!({"initial_capital": 25000, "unknown": 1}))));
    assert_eq!(settings["initial_capital"], 25000);
    assert!(settings.get("unknown").is_none());
    let saved = ok(s.post("/api/backtests", &json!({"name": "test", "request": base(), "summary": {"x": 1}})));
    let path = format!("/api/backtests/{}", saved["id"]);
    assert_eq!(ok(s.get(&path))["name"], "test");
    assert_eq!(rows(&ok(s.get("/api/backtests"))).len(), 1);
    assert_eq!(ok(s.send("DELETE", &path, None))["ok"], true);
}

#[test]
fn test_cache_endpoints() {
    let s = Server::start();
    ok(s.post("/api/backtest", &base()));
    assert_eq!(ok(s.get("/api/cache"))["series"][0]["symbol"], "AAPL");
    assert_eq!(ok(s.get("/api/symbols/search?q=aap&online=false"))[0]["cached"], true);
    ok(s.send("DELETE", "/api/cache/series?symbol=AAPL&timeframe=1d", None));
    assert_eq!(ok(s.get("/api/cache"))["series"], json!([]));
}

#[test]
fn test_engine_messages_follow_accept_language() {
    let s = Server::start();
    let spanish = |path: &str, body: &Value| -> Value {
        let request = s.client.post(format!("{}{path}", s.url)).header("accept-language", "es");
        let response = request.header("content-type", "application/json").body(body.to_string()).send().unwrap();
        serde_json::from_slice(&response.bytes().unwrap()).unwrap()
    };
    let body = spanish("/api/backtest", &base());
    assert!(rows(&body["log"]).iter().any(|e| e["msg"].as_str().unwrap().contains("velas listas")));
    let wrong = with(&base(), json!({"params": {"fast": 60, "slow": 20}}));
    assert_eq!(spanish("/api/backtest", &wrong)["detail"], "El periodo rápido debe ser menor que el lento");
    assert_eq!(s.post("/api/backtest", &wrong).1["detail"], "Fast period must be shorter than slow period");
    let req = json!({"base": base(), "x": {"key": "fast", "start": 5, "stop": 10, "step": 5}, "metric": "sharpe"});
    assert_eq!(spanish("/api/optimize", &req)["mode"], "secuencial");
}

fn rsi_spec() -> Value {
    let group = |op: &str, cmp: &str, value: i64| {
        json!({"type": "group", "op": op, "rules": [{"type": "rule", "left": {"kind": "indicator", "name": "rsi"},
               "cmp": cmp, "right": {"kind": "number", "value": value}}]})
    };
    json!({"long_entry": group("and", "crosses_above", 30), "long_exit": group("or", "gt", 70)})
}

#[test]
fn test_pro_endpoints() {
    let s = Server::start();
    let created = ok(s.post("/api/custom-strategies", &json!({"name": "RSI", "spec": rsi_spec()})));
    let id = format!("custom:{}", created["id"]);
    assert!(rows(&ok(s.get("/api/strategies"))).iter().any(|s| s["id"] == *id));
    let req = with(&base(), json!({"strategy": id, "direction": "both", "stop_atr": 2, "oos_mode": "ratio"}));
    let bt = ok(s.post("/api/backtest", &req));
    assert_eq!(bt["engine"], "events");
    assert!(bt["split"].is_object() && !rows(&bt["analytics"]["monthly"]).is_empty());
    let empty = json!({"name": "bad", "spec": {"long_entry": {"type": "group", "rules": []}}});
    assert_eq!(s.post("/api/custom-strategies", &empty).0, 422);
    let req = json!({"symbol": "AAPL", "start": "2018-01-01", "end": "2019-01-01",
                     "items": [{"type": "keltner"}, {"type": "stochastic"}]});
    let ind = ok(s.post("/api/indicators", &req));
    assert_eq!(ind["overlays"][0]["band"], true);
    assert_eq!(ind["oscillators"][0]["levels"], json!([20, 80]));
    assert_eq!(ok(s.get("/api/assets/profile?symbol=EURUSD=X"))["price_decimals"], 5);
    let wid = ok(s.post("/api/watchlists", &json!({"name": "Core", "symbols": ["AAPL", "MSFT"]})))["id"].clone();
    let refreshed = ok(s.send("POST", &format!("/api/watchlists/{wid}/refresh?start=2019-01-01"), None));
    assert!(rows(&refreshed["results"]).iter().all(|r| r["ok"] == true));
    let snap = json!({"name": "s", "request": base(), "summary": {}, "tags": ["a"], "curve": [[1, 100]]});
    let id = ok(s.post("/api/backtests", &snap))["id"].clone();
    let patched = s.send("PATCH", &format!("/api/backtests/{id}"), Some(&json!({"notes": "n"})));
    assert_eq!(ok(patched)["ok"], true);
    let backup = ok(s.get("/api/backup"));
    assert_eq!(ok(s.post("/api/restore", &json!({"data": backup, "replace": true})))["watchlists"], 1);
    let req = json!({"symbols": ["AAPL", "MSFT"], "start": "2016-01-01", "end": "2020-12-31", "benchmark": null});
    assert_eq!(rows(&ok(s.post("/api/portfolio", &req))["components"]).len(), 2);
}

/// Pop-out windows fetch a run by reference instead of receiving the full payload.
#[test]
fn test_run_cache_by_reference() {
    let s = Server::start();
    let first = ok(s.post("/api/backtest", &base()));
    let path = format!("/api/runs/{}", first["run_ref"].as_str().unwrap());
    assert_eq!(ok(s.get(&path)), first);
    // Only the most recent runs are kept.
    for _ in 0..backaxis_server::runs::KEEP {
        ok(s.post("/api/backtest", &base()));
    }
    assert_eq!(s.get(&path).0, 404);
}

#[test]
fn test_scanner_endpoint_uses_watchlists() {
    let s = Server::start();
    let wid = ok(s.post("/api/watchlists", &json!({"name": "Core", "symbols": ["SPY", "QQQ"]})))["id"].clone();
    let body = ok(s.post("/api/scanner", &json!({"watchlist_id": wid, "strategies": [{"strategy": "ma_cross"}]})));
    let mut symbols: Vec<_> = rows(&body["rows"]).iter().map(|r| r["symbol"].as_str().unwrap()).collect();
    symbols.sort_unstable();
    symbols.dedup();
    assert_eq!(symbols, ["QQQ", "SPY"]);
}

/// A complete request, with the default of every field.
fn complete(req: Value) -> Value {
    BacktestRequest::model().check(&req, &mut Vec::new(), &mut Vec::new()).expect("valid request").into()
}

#[test]
fn test_snapshot_data_check_detects_changed_history() {
    let s = Server::start();
    let req = complete(json!({"symbol": "SPY", "start": "2018-01-01", "end": "2019-12-31"}));
    let res = ok(s.post("/api/backtest", &req));
    let repro = &res["reproducibility"];
    assert_eq!(repro["data"]["bars"], rows(&res["candles"]["t"]).len());
    assert_eq!(repro["intrabar_policy"], "conservative");
    assert_eq!(repro["costs"]["commission_pct"], 0.1);
    assert_eq!(repro["app_version"], backaxis_engine::VERSION);
    let id = ok(s.post("/api/backtests", &json!({"name": "snap", "request": req, "repro": repro})))["id"].clone();
    let saved = ok(s.get("/api/backtests"));
    assert_eq!(saved[0]["repro"]["data"]["data_hash"], repro["data"]["data_hash"]);
    let status = || ok(s.get("/api/backtests/data-check"))[id.to_string()]["status"].clone();
    assert_eq!(status(), "match");
    // A snapshot of an earlier version only has the exact hash.
    let mut old = repro.clone();
    old["data"].as_object_mut().unwrap().remove("tolerant").unwrap();
    let old = ok(s.post("/api/backtests", &json!({"name": "old", "request": req, "repro": old})))["id"].clone();
    // The adjusted prices of another download differ in the last digits.
    let store = s.app.services.store();
    let (start, end) = (repro["data"]["start"].as_i64(), repro["data"]["end"].as_i64());
    let candles = store.load_candles("SPY", "1d", start, end).unwrap();
    let mut noisy = candles.clone();
    for i in 0..noisy.len() {
        let factor = 1.0 + (i % 5) as f64 * 5e-7;
        for x in [&mut noisy.open, &mut noisy.high, &mut noisy.low, &mut noisy.close] {
            x[i] *= factor;
        }
    }
    store.upsert_candles("SPY", "1d", &noisy).unwrap();
    assert_eq!(status(), "match");
    assert_eq!(ok(s.get("/api/backtests/data-check"))[old.to_string()]["status"], "changed");
    // A revised candle inside the snapshot's range changes the fingerprint.
    let mut revised = candles.slice(10, 11);
    revised.close[0] *= 1.01;
    store.upsert_candles("SPY", "1d", &revised).unwrap();
    assert_eq!(status(), "changed");
}

fn trade(v: Value) -> Map<String, Value> {
    v.as_object().unwrap().clone()
}

#[test]
fn test_paper_trade_drift_and_pnl_are_exact() {
    let t = paper::enrich(
        &trade(json!({"id": 1, "direction": 1, "signal_price": 100.0, "entry_price": 100.5, "quantity": 10,
                      "exit_price": 110.0, "fees": 2.0, "expected_return_pct": 8.0})),
        None,
    );
    assert_eq!(t["status"], "closed");
    near(&t["slippage_drift_pct"], 0.5); // paid 0.5 % above the signal
    near(&t["pnl"], 93.0);
    near(&t["return_pct"], 93.0 / 1005.0 * 100.0);
    near(&t["live_drift_pct"], 93.0 / 1005.0 * 100.0 - 8.0);
    near(&t["theoretical_return_pct"], 10.0);
    let short = paper::enrich(
        &trade(json!({"id": 2, "direction": -1, "signal_price": 50.0, "entry_price": 49.5, "quantity": 4,
                      "exit_price": 45.0, "fees": 0.0})),
        None,
    );
    near(&short["slippage_drift_pct"], 1.0); // sold 1 % below the signal: adverse for a short
    near(&short["pnl"], (49.5 - 45.0) * 4.0);
    let opened =
        paper::enrich(&trade(json!({"id": 3, "direction": 1, "entry_price": 10.0, "quantity": 5})), Some(12.0));
    assert_eq!(opened["status"], "open");
    near(&opened["unrealized_pnl"], 10.0);
    assert!(opened["pnl"].is_null());
}

#[test]
fn test_paper_summary_equity_curve_and_drawdown() {
    let closed = |(id, exit): (i64, i64)| {
        let t = json!({"id": id, "direction": 1, "entry_price": 100, "exit_price": exit, "quantity": 10, "fees": 0,
                       "exit_time": id});
        paper::enrich(&trade(t), None)
    };
    let s = paper::summarize(&[(1, 110), (2, 80), (3, 105)].map(closed), 1000.0);
    let equity: Vec<f64> = rows(&s["curve"]).iter().map(|p| number(&p["equity"])).collect();
    assert_eq!(equity, [1000.0, 1100.0, 900.0, 950.0]);
    near(&s["net_pnl"], -50.0);
    near(&s["win_rate_pct"], 200.0 / 3.0);
    near(&s["max_drawdown_pct"], (900.0 / 1100.0 - 1.0) * 100.0);
    near(&s["profit_factor"], 150.0 / 200.0);
}

#[test]
fn test_paper_api_crud_csv_and_formula_guard() {
    let s = Server::start();
    let new = json!({"symbol": "spy", "strategy": "ma_cross", "direction": 1, "signal_price": 400, "entry_price": 401,
                     "quantity": 2, "notes": "=HYPERLINK(\"x\")", "source": "scanner"});
    let path = format!("/api/paper/{}", ok(s.post("/api/paper", &new))["id"]);
    let closed = json!({"symbol": "SPY", "direction": 1, "signal_price": 400, "entry_price": 401, "quantity": 2,
                        "exit_price": 420, "fees": 1, "expected_return_pct": 4});
    ok(s.send("PUT", &path, Some(&closed)));
    let body = ok(s.get("/api/paper"));
    let t = &body["trades"][0];
    assert_eq!((&t["symbol"], &t["status"]), (&json!("SPY"), &json!("closed")));
    near(&t["pnl"], 37.0);
    assert_eq!(body["summary"]["closed"], 1);
    let csv = || s.client.get(format!("{}/api/paper/export.csv", s.url)).send().unwrap().text().unwrap();
    let text = csv();
    assert!(text.starts_with("id,symbol,strategy"));
    assert!(!text.contains("'=HYPERLINK")); // the update had no notes and replaced them
    ok(s.send("PUT", &path, Some(&json!({"symbol": "SPY", "notes": "=cmd|' /C calc'!A0"}))));
    assert!(csv().contains("'=cmd"));
    assert_eq!(ok(s.send("DELETE", &path, None))["ok"], true);
    assert_eq!(ok(s.get("/api/paper"))["trades"], json!([]));
}

/// Records the messages instead of sending them.
#[derive(Default)]
struct Outbox {
    sent: Mutex<Vec<(String, Value)>>,
    discord_fails: bool,
}

impl webhooks::Post for Outbox {
    fn post(&self, url: &str, payload: &Value) -> Result<(), String> {
        if self.discord_fails && url.contains("discord") {
            return Err("HTTP 404".into());
        }
        self.sent.lock().unwrap().push((url.into(), payload.clone()));
        Ok(())
    }
}

#[test]
fn test_webhook_delivery_validation_and_dispatch_rules() {
    let token = format!("123456789:{}", "A".repeat(35));
    let settings = trade(json!({
        "webhook_enabled": true, "webhook_discord_url": "https://discord.com/api/webhooks/1/abc",
        "webhook_telegram_token": token, "webhook_telegram_chat_id": "-1001",
        "notify_events": {"jobs": true, "scanner": false},
    }));
    let outbox = Outbox::default();
    let out = webhooks::deliver(&outbox, &settings, "T", "B", None);
    assert_eq!(Value::Object(out), json!({"discord": "ok", "telegram": "ok"}));
    let sent = outbox.sent.into_inner().unwrap();
    assert_eq!(sent[0].0, "https://discord.com/api/webhooks/1/abc");
    assert_eq!(sent[0].1, json!({"content": "**T**\nB", "username": "BackAxis"}));
    assert_eq!(sent[1].0, format!("https://api.telegram.org/bot{token}/sendMessage"));
    assert_eq!(sent[1].1, json!({"chat_id": "-1001", "text": "T\nB", "disable_web_page_preview": true}));
    assert!(webhooks::event_enabled(&settings, "jobs") && !webhooks::event_enabled(&settings, "scanner"));
    let mut disabled = settings.clone();
    disabled.insert("webhook_enabled".into(), json!(false));
    assert!(!webhooks::event_enabled(&disabled, "jobs"));
    assert!(webhooks::check_discord_url("http://evil.example.com/api/webhooks/1/abc").is_err());
    let failing = Outbox { discord_fails: true, ..Outbox::default() };
    let out = webhooks::deliver(&failing, &settings, "T", "B", None);
    assert_eq!(Value::Object(out), json!({"discord": "HTTP 404", "telegram": "ok"}));
    let one = webhooks::deliver(&Outbox::default(), &settings, "T", "B", Some("telegram"));
    assert_eq!(Value::Object(one), json!({"telegram": "ok"}));
}

fn log_line(message: std::fmt::Arguments<'_>) -> String {
    logging::line(&log::Record::builder().args(message).level(Level::Warn).target("backaxis::test").build())
}

/// Every text of the diagnostics bundle, by name.
fn bundle(s: &Server) -> Vec<(String, String)> {
    let content = diagnostics::bundle(s.app.services.store(), Value::Null, &s.dir.path().join("logs"), false).unwrap();
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(content)).unwrap();
    let texts = (0..archive.len()).map(|i| {
        let file = archive.by_index(i).unwrap();
        let name = file.name().unwrap().into_owned();
        (name, std::io::read_to_string(file).unwrap())
    });
    texts.collect()
}

#[test]
fn test_webhook_secrets_never_reach_logs_or_the_bundle() {
    let s = Server::start();
    let url = "https://discord.com/api/webhooks/987654321/SuperSecretWebhookPath_xyz";
    let token = format!("123456789:AAH{}", "z".repeat(33));
    let chat = "-1009988776655";
    let settings = json!({"webhook_enabled": true, "webhook_discord_url": url, "webhook_telegram_token": token,
                          "webhook_telegram_chat_id": chat});
    ok(s.send("PUT", "/api/settings", Some(&settings)));
    let wrong = json!({"webhook_discord_url": "https://example.com/x"});
    assert_eq!(s.send("PUT", "/api/settings", Some(&wrong)).0, 422);
    let line = log_line(format_args!("posting to {url} with {token} for chat {chat}"));
    assert!(line.contains("[REDACTED]"));
    // A log written by something else is redacted when it enters the bundle.
    let logs = s.dir.path().join("logs");
    std::fs::create_dir_all(&logs).unwrap();
    std::fs::write(logs.join("host.log"), format!("{url} {token} {chat}\n")).unwrap();
    let content: String = bundle(&s).into_iter().map(|f| f.1).collect();
    for secret in [url, &token, chat, "SuperSecretWebhookPath_xyz"] {
        assert!(!line.contains(secret) && !content.contains(secret), "{secret}");
    }
}

#[test]
fn test_notify_endpoints() {
    let s = Server::start();
    assert_eq!(ok(s.post("/api/notify", &json!({"event": "jobs", "title": "Done"}))), json!({"queued": false}));
    let res = ok(s.post("/api/notify/test", &json!({"channel": "all"})));
    assert_eq!(res, json!({"results": {}, "configured": {"discord": false, "telegram": false}}));
}

#[test]
fn test_demo_symbols_are_searchable() {
    let s = Server::start();
    let hits = ok(s.get("/api/symbols/search?q=demo&online=false"));
    for symbol in ["DEMO:INDEX", "DEMO:CRYPTO"] {
        assert!(rows(&hits).iter().any(|h| h["symbol"] == symbol), "{symbol}");
    }
}

#[test]
fn test_cache_quality_endpoint() {
    let s = Server::start();
    ok(s.post("/api/backtest", &with(&base(), json!({"symbol": "SPY", "start": "2018-01-01", "end": "2018-12-31"}))));
    let body = ok(s.get("/api/cache/quality?symbol=SPY&timeframe=1d"));
    assert!(number(&body["rows"]) > 200.0);
    assert_eq!((&body["symbol"], &body["timezone"]), (&json!("SPY"), &json!("America/New_York")));
    let keys = |v: &Value| v.as_object().unwrap().keys().cloned().collect::<Vec<_>>();
    let mut issues = keys(&body["issues"]);
    issues.sort();
    assert_eq!(issues, ["duplicates", "missing", "non_positive", "ohlc_inconsistent", "unsorted"]);
    assert_eq!(keys(&body["informational"]).len(), 2);
}

#[test]
fn test_cancel_endpoint_and_job_status() {
    let s = Server::start();
    assert_eq!(ok(s.send("POST", "/api/jobs/abc123/cancel", None))["id"], "abc123");
    let base = with(&base(), json!({"symbol": "SPY", "start": "2015-01-01", "params": {"fast": 5, "slow": 20}}));
    let req = json!({"base": base, "iterations": 500});
    let (status, body) = s.post("/api/montecarlo?job_id=abc123", &req);
    assert_eq!((status, &body["cancelled"]), (409, &json!(true)));
    assert_eq!(ok(s.get("/api/jobs/abc123"))["status"], "cancelled");
    ok(s.post("/api/montecarlo?job_id=def456", &req));
    let job = ok(s.get("/api/jobs/def456"));
    assert_eq!((&job["status"], &job["progress_pct"]), (&json!("done"), &json!(100.0)));
}

/// A job is cancelled by another request while it runs.
#[test]
fn a_running_job_can_be_cancelled() {
    let s = Server::start();
    let grid = json!({"base": base(), "x": {"key": "fast", "start": 2, "stop": 51, "step": 1},
                      "y": {"key": "slow", "start": 60, "stop": 109, "step": 1}, "metric": "sharpe"});
    std::thread::scope(|scope| {
        let run = scope.spawn(|| s.post("/api/optimize?job_id=long", &grid));
        while number(&s.get("/api/jobs/long").1.get("done").cloned().unwrap_or(json!(0))) < 1.0 {
            assert!(!run.is_finished(), "too fast to be cancelled");
            std::thread::sleep(Duration::from_millis(2));
        }
        ok(s.send("POST", "/api/jobs/long/cancel", None));
        let (status, body) = run.join().unwrap();
        assert_eq!((status, &body["job_id"]), (409, &json!("long")));
    });
    assert_eq!(ok(s.get("/api/jobs/long"))["status"], "cancelled");
}

#[test]
fn test_rotating_log_and_sanitized_bundle() {
    let s = Server::start();
    let logs = s.dir.path().join("logs");
    std::fs::create_dir_all(&logs).unwrap();
    ok(s.send("PUT", "/api/mcp/settings", Some(&json!({"enabled": true, "require_token": true}))));
    let token = ok(s.get("/api/mcp/status"))["token"].as_str().unwrap().to_string();
    let host = format!(
        "engine restarted, url http://127.0.0.1:9000/mcp?token={token}\n\
         Authorization: Bearer abcdefghijklmnop1234\n\
         data dir C:\\Users\\miguel.serra\\AppData\\Local\\BackAxis\n\
         contact someone@example.com, api_key=sk-live-999999, password: hunter2secret\n"
    );
    std::fs::write(logs.join("host.log"), host).unwrap();
    let mut file = logging::RotatingFile::new(logs.join(logging::LOG_FILE), 4096, 3);
    for k in 0..200 {
        file.write(&log_line(format_args!("line {k} /home/jdoe/projects secret_key=abc{k}"))).unwrap();
    }
    file.write(&log_line(format_args!("MCP token {token} leaked"))).unwrap();
    let entries = std::fs::read_dir(&logs).unwrap().map(|e| e.unwrap());
    let mut rotated: Vec<_> = entries.filter(|e| e.file_name().to_string_lossy().starts_with("backend")).collect();
    rotated.sort_by_key(|e| e.file_name());
    assert_eq!(rotated.len(), 4);
    assert_eq!(rotated[1].file_name(), "backend.log.1");
    assert!(rotated.iter().all(|e| e.metadata().unwrap().len() <= 4096));

    let files = bundle(&s);
    let text = |name: &str| &files.iter().find(|f| f.0 == name).unwrap_or_else(|| panic!("{name}")).1;
    text("logs/host.log");
    text("logs/backend.log");
    let content: String = files.iter().map(|f| f.1.as_str()).collect();
    for secret in [
        &token,
        "abcdefghijklmnop1234",
        "miguel.serra",
        "someone@example.com",
        "sk-live-999999",
        "hunter2secret",
        "jdoe",
        "abc199",
    ] {
        assert!(!content.contains(secret), "{secret}");
    }
    assert!(content.contains("[REDACTED]") && content.contains("C:\\Users\\<user>"));
    let environment: Value = serde_json::from_str(text("environment.json")).unwrap();
    assert_eq!(environment["version"], backaxis_engine::VERSION);
    assert!(number(&environment["database"]["schema_version"]) >= 3.0);
    assert!(environment["database"].get("cached_tickers").is_some());
}

#[test]
fn test_diagnostics_endpoint_returns_zip() {
    let s = Server::start();
    let response = s.client.get(format!("{}/api/diagnostics/bundle", s.url)).send().unwrap();
    assert_eq!(response.status(), 200);
    assert_eq!(response.headers()["content-type"], "application/zip");
    let names = replay::zip_names(response.bytes().unwrap().to_vec());
    assert!(rows(&names).contains(&json!("environment.json")));
    assert!(number(&ok(s.get("/api/diagnostics/environment"))["database"]["schema_version"]) >= 3.0);
}

#[test]
fn events_reach_every_listener() {
    let s = Server::start();
    let listen = || {
        let response = s.client.get(format!("{}/api/events", s.url)).send().unwrap();
        assert_eq!(response.headers()["content-type"], "text/event-stream; charset=utf-8");
        let mut lines = BufReader::new(response).lines().map(Result::unwrap);
        assert_eq!(lines.next().unwrap(), ": connected");
        assert_eq!(lines.next().unwrap(), "");
        lines
    };
    let mut listeners = [listen(), listen()];
    assert_eq!(ok(s.get("/api/mcp/status"))["ui_listeners"], 2);
    ok(s.send("PUT", "/api/mcp/settings", Some(&json!({"live_sync": false}))));
    for lines in &mut listeners {
        assert_eq!(lines.next().unwrap(), "event: mcp_settings");
        let data: Value = serde_json::from_str(lines.next().unwrap().strip_prefix("data: ").unwrap()).unwrap();
        assert_eq!(data["live_sync"], false);
        assert_eq!(lines.next().unwrap(), "");
    }
    drop(listeners);
    // A closed connection is noticed when the server writes to it, or at once if it was idle.
    for _ in 0..100 {
        if ok(s.get("/api/mcp/status"))["ui_listeners"] == 0 {
            return;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    panic!("the listeners were not released");
}
