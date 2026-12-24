//! Python plugins, in the interpreter of the system. They need pandas and numpy; `BACKAXIS_PYTHON`
//! chooses another interpreter.

mod common;

#[path = "common/replay.rs"]
mod replay;

#[allow(dead_code)]
#[path = "../../backaxis-engine/tests/common/services.rs"]
mod services;

use std::path::PathBuf;
use std::time::{Duration, Instant};

use backaxis_engine::strategies::{Params, StrategyCtx};
use backaxis_server::plugins::Plugins;
use common::{rows, synth};
use replay::Server;
use serde_json::{json, Value};
use tempfile::TempDir;

fn plugins(files: &[(&str, &str)]) -> (TempDir, Plugins) {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("strategies")).unwrap();
    for (name, code) in files {
        std::fs::write(dir.path().join("strategies").join(name), code).unwrap();
    }
    let plugins = Plugins::new(dir.path());
    (dir, plugins)
}

const TEMPLATE: &str = include_str!("../plugins/template.py");

fn params(v: Value) -> Params {
    v.as_object().unwrap().clone()
}

#[test]
fn test_user_strategy_loading_and_validation() {
    let bad = "STRATEGY = {'name': 'Bad'}\ndef signals(df):\n    return {}\n";
    let (dir, plugins) = plugins(&[("good.py", TEMPLATE), ("bad.py", bad)]);
    let res = plugins.status();
    assert_eq!(res["python_missing"], Value::Null, "these tests need Python with pandas and numpy");
    let ids: Vec<_> = rows(&res["loaded"]).iter().map(|s| s["id"].as_str().unwrap()).collect();
    assert_eq!(ids, ["user:good"]);
    assert_eq!(
        res["errors"],
        json!([{"file": "bad.py", "error": "ValueError: signals() must accept (df, params) or (df, params, ctx)"}])
    );
    let df = synth::make_ohlcv(300, 7);
    let good = plugins.find("user:good").unwrap();
    let out = good.run(&df, &params(json!({"period": 20})), &StrategyCtx::default()).unwrap();
    assert_eq!(out.entries.len(), 300);
    // The template, computed here: price above a rising average of 20 bars.
    let sma = backaxis_engine::indicators::sma(&df.close, 20);
    let up: Vec<bool> = (0..300).map(|i| i >= 5 && df.close[i] > sma[i] && sma[i] > sma[i - 5]).collect();
    let changes = |to: bool| (0..300).map(|i| up[i] == to && i > 0 && up[i - 1] != to).collect::<Vec<_>>();
    assert!(out.entries.iter().any(|x| *x));
    assert_eq!(out.entries, changes(true));
    assert_eq!(out.exits, changes(false));
    // Without a short side the opposite signals are used.
    assert_eq!(out.short_entries.unwrap(), out.exits);

    // A file that changes is read again on reload.
    std::fs::remove_file(dir.path().join("strategies/bad.py")).unwrap();
    plugins.reload();
    assert_eq!(plugins.status()["errors"], json!([]));
    assert!(dir.path().join("strategies/TEMPLATE.py.txt").exists());
}

/// Writes its process id and what it received, and has a context and short signals.
const PROBE: &str = r#"
import os, time
print("printed by a plugin")
STRATEGY = {"name": "Probe", "params": [
    {"key": "period", "type": "int", "default": 5, "min": 2, "max": 50},
    {"key": "mode", "type": "choice", "default": "ok", "options": ["ok", "value", "other", "hang", "exit"]},
]}
def signals(df, params, ctx):
    print("printed while it runs")
    with open(os.path.join(os.path.dirname(__file__), "pids.txt"), "a") as f:
        f.write(f"{os.getpid()}\n")
    df["scratch"] = 1.0  # must not reach the next run
    assert list(df.columns)[:5] == ["open", "high", "low", "close", "volume"] and len(df.columns) == 6
    assert str(df.index.tz) == "UTC"
    if params["mode"] == "value":
        raise ValueError("a readable message")
    if params["mode"] == "other":
        raise KeyError("x")
    if params["mode"] == "hang":
        time.sleep(600)
    if params["mode"] == "exit":
        os._exit(3)
    up = df["close"] > df["close"].rolling(params["period"]).mean()
    return {"entries": up, "exits": (~up).to_numpy(), "short_entries": ~up}
"#;

fn pids(dir: &std::path::Path) -> Vec<String> {
    let text = std::fs::read_to_string(dir.join("pids.txt")).unwrap();
    text.lines().map(str::to_string).collect()
}

#[test]
fn a_helper_is_reused_and_survives_plugin_errors() {
    let (dir, plugins) = plugins(&[("probe.py", PROBE)]);
    let probe = plugins.find("user:probe").unwrap_or_else(|| panic!("{}", plugins.status()));
    let run = |df, mode: &str| probe.run(df, &params(json!({"mode": mode})), &StrategyCtx::default());
    let frames: Vec<_> = (0..6).map(|k| synth::make_ohlcv(100 + k, k as u128)).collect();
    // More series than a helper remembers, twice.
    for df in frames.iter().chain(&frames) {
        let out = run(df, "ok").unwrap();
        assert_eq!(out.entries.len(), df.len());
        assert_eq!(out.short_entries.as_ref().unwrap(), &out.exits);
    }
    assert_eq!(run(&frames[0], "value").err().unwrap().to_string(), "a readable message");
    assert_eq!(run(&frames[0], "other").err().unwrap().to_string(), "KeyError: 'x'");
    run(&frames[0], "ok").unwrap();
    let folder = dir.path().join("strategies");
    let mut used = pids(&folder);
    used.dedup();
    assert_eq!(used.len(), 1, "a single process");

    // A plugin that kills its process gives an error, and the next run starts another.
    let error = run(&frames[0], "exit").err().unwrap().to_string();
    assert!(error.contains("ended unexpectedly"), "{error}");
    run(&frames[0], "ok").unwrap();
    let last = pids(&folder).pop().unwrap();
    assert_ne!(last, used[0]);
}

fn server(files: &[(&str, &str)]) -> (Server, PathBuf) {
    let s = Server::start();
    let folder = s.app.services.store().path().parent().unwrap().join("strategies");
    std::fs::create_dir_all(&folder).unwrap();
    for (name, code) in files {
        std::fs::write(folder.join(name), code).unwrap();
    }
    (s, folder)
}

fn request(strategy: &str, params: Value) -> Value {
    json!({"symbol": "AAPL", "start": "2018-01-01", "end": "2019-12-31", "strategy": strategy, "params": params})
}

/// The same strategy as a plugin and built in must give the same results everywhere.
#[test]
fn a_plugin_matches_the_built_in_strategy() {
    let code = r#"
STRATEGY = {"name": "Cross", "params": [
    {"key": "fast", "type": "int", "default": 20, "min": 2, "max": 400},
    {"key": "slow", "type": "int", "default": 50, "min": 5, "max": 600},
]}
def signals(df, params):
    if params["fast"] >= params["slow"]:
        raise ValueError("Fast period must be shorter than slow period")
    fast = df["close"].rolling(params["fast"]).mean()
    slow = df["close"].rolling(params["slow"]).mean()
    above, before = fast > slow, fast.shift(1) > slow.shift(1)
    known = slow.shift(1).notna()
    return {"entries": above & ~before & known, "exits": (fast < slow) & (fast.shift(1) >= slow.shift(1)) & known}
"#;
    let (s, folder) = server(&[("cross.py", code)]);
    let sma = |mut p: Value| {
        p["ma_type"] = json!("SMA");
        p
    };
    let p = json!({"fast": 10, "slow": 30});
    let (status, plugin) = s.post("/api/backtest", &request("user:cross", p.clone()));
    assert_eq!(status, 200, "{plugin}");
    let (_, builtin) = s.post("/api/backtest", &request("ma_cross", sma(p)));
    assert!(rows(&plugin["trades"]).len() > 3);
    for key in ["trades", "equity", "metrics"] {
        assert_eq!(plugin[key], builtin[key], "{key}");
    }
    let grid = |strategy: &str, params: Value| {
        json!({"base": request(strategy, params), "x": {"key": "fast", "start": 5, "stop": 40, "step": 5},
               "y": {"key": "slow", "start": 20, "stop": 60, "step": 10}, "metric": "sharpe"})
    };
    let (status, plugin) = s.post("/api/optimize", &grid("user:cross", json!({})));
    assert_eq!(status, 200, "{plugin}");
    let (_, builtin) = s.post("/api/optimize", &grid("ma_cross", sma(json!({}))));
    assert_eq!(plugin["best"], builtin["best"]);
    assert_eq!(rows(&plugin["cells"]).len(), rows(&builtin["cells"]).len());
    assert_eq!(plugin["cells"], builtin["cells"]);
    assert!(!folder.join("pids.txt").exists());
    let (_, environment) = s.get("/api/diagnostics/environment");
    assert!(environment["python"]["pandas"].is_string(), "{environment}");
}

#[test]
fn cancelling_a_job_stops_a_plugin_that_hangs() {
    let (s, folder) = server(&[("probe.py", PROBE)]);
    let req = json!({"base": request("user:probe", json!({"mode": "hang"})), "iterations": 200});
    std::thread::scope(|scope| {
        let run = scope.spawn(|| s.post("/api/montecarlo?job_id=stuck", &req));
        // The first call is the check of the plugin; the second one hangs.
        let start = Instant::now();
        while !folder.join("pids.txt").exists() || pids(&folder).len() < 2 {
            assert!(start.elapsed() < Duration::from_secs(60) && !run.is_finished());
            std::thread::sleep(Duration::from_millis(20));
        }
        s.send("POST", "/api/jobs/stuck/cancel", None);
        let cancelled = Instant::now();
        let (status, body) = run.join().unwrap();
        assert_eq!((status, &body["cancelled"]), (409, &json!(true)));
        assert!(cancelled.elapsed() < Duration::from_secs(5));
    });
    let pid = pids(&folder).pop().unwrap();
    #[cfg(target_os = "linux")]
    assert!(!PathBuf::from(format!("/proc/{pid}")).exists(), "the process must be gone");
    let _ = pid;
    // The plugin works again afterwards.
    assert_eq!(s.post("/api/backtest", &request("user:probe", json!({}))).0, 200);
}

#[test]
fn errors_of_a_plugin_reach_the_user() {
    let (s, _) = server(&[("probe.py", PROBE), ("syntax.py", "def signals(:\n")]);
    let (status, body) = s.post("/api/backtest", &request("user:probe", json!({"mode": "value"})));
    assert_eq!((status, &body["detail"]), (400, &json!("a readable message")));
    let (_, body) = s.get("/api/user-strategies");
    let error = body["errors"][0]["error"].as_str().unwrap();
    assert!(error.starts_with("SyntaxError: "), "{error}");
}
