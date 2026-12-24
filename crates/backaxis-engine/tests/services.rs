//! Backtest, comparison, optimization, walk-forward, Monte Carlo, portfolio and scanner
//! requests against the reference, on an in-memory source of candles.

mod common;
#[path = "common/services.rs"]
mod services;

use std::collections::HashMap;
use std::sync::OnceLock;

use backaxis_engine::assets::{detect_source, normalize_symbol, Source};
use backaxis_engine::calendar::{now, parse_iso, ymd, DAY};
use backaxis_engine::context::Context;
use backaxis_engine::engine::Direction;
use backaxis_engine::frame::Frame;
use backaxis_engine::host::{Host, Query, When};
use backaxis_engine::jobs::JobManager;
use backaxis_engine::logbook::RunLog;
use backaxis_engine::rng::Rng;
use backaxis_engine::schemas::{BacktestRequest, OptimizeRequest, Request, WalkForwardRequest};
use backaxis_engine::{num, optimizer, sample, tr, walkforward, Error, Result};
use common::*;
use serde_json::{json, Value};

/// Same rules as the market data service, without cache.
struct MemoryHost;

fn provider() -> &'static HashMap<(String, String), Frame> {
    static DATA: OnceLock<HashMap<(String, String), Frame>> = OnceLock::new();
    DATA.get_or_init(|| {
        let mut series = SeriesCache::default();
        let text = |v: &Value| v.as_str().unwrap().to_string();
        rows(&fixture("provider"))
            .iter()
            .map(|e| ((text(&e["symbol"]), text(&e["timeframe"])), series.get(e["series"].as_str().unwrap())))
            .collect()
    })
}

impl Host for MemoryHost {
    fn candles(&self, q: &Query<'_>, log: &RunLog) -> Result<Frame> {
        let symbol = normalize_symbol(q.symbol);
        let at = |w: When<'_>, default: i64| match w {
            When::Default => default,
            When::Date(s) => parse_iso(s).expect("date"),
            When::At(t) => t,
        };
        let start = at(q.start, now() - 5 * 365 * DAY);
        let mut end = at(q.end, now()).min(now());
        if end % DAY == 0 && end < now() - DAY {
            end += DAY - 1;
        }
        if start >= end {
            return Err(Error::data(tr!("Start date must be before end date")));
        }
        let df = if detect_source(&symbol) == Source::Demo {
            let df = sample::load(&symbol).ok_or_else(|| {
                let options = "DEMO:INDEX, DEMO:CRYPTO";
                Error::data(tr!(
                    "Unknown demo series {symbol}. Available: {options}",
                    symbol = symbol,
                    options = options
                ))
            })?;
            if q.timeframe != "1d" {
                return Err(Error::data(tr!("The demo dataset is daily only: use the 1D timeframe")));
            }
            df
        } else {
            log.add_download(&symbol);
            let found = provider().get(&(symbol.clone(), q.timeframe.to_string()));
            found.cloned().ok_or_else(|| Error::data(format!("No data for {symbol}")))?
        };
        let df = df.between(start, end);
        if df.is_empty() {
            return Err(Error::data(tr!(
                "No data for {symbol} ({timeframe}) between {start} and {end}",
                symbol = symbol,
                timeframe = q.timeframe,
                start = ymd(start),
                end = ymd(end)
            )));
        }
        Ok(df)
    }
}

fn check(part: &str) {
    services::check(part, || Box::new(MemoryHost), false);
}

#[test]
fn backtests_match_reference() {
    check("backtest");
}

#[test]
fn comparisons_match_reference() {
    check("compare");
}

#[test]
fn optimizations_match_reference() {
    check("optimize");
}

#[test]
fn walk_forward_matches_reference() {
    check("walkforward");
    for b in rows(&fixture("walkforward")["bounds"]) {
        let n = |k: &str| b[k].as_u64().unwrap() as usize;
        let ours = walkforward::fold_bounds(n("n"), n("folds"), dec(&b["ratio"]), b["mode"] == "anchored");
        let ours: Value = ours.iter().map(|(a, b, c)| json!([a, b, c])).collect();
        assert_eq!(ours, b["bounds"], "{b}");
    }
}

#[test]
fn monte_carlo_matches_reference() {
    check("montecarlo");
}

#[test]
fn portfolios_match_reference() {
    check("portfolio");
}

#[test]
fn scans_match_reference() {
    check("scanner");
}

/// Every generator output is compared exactly, not within a tolerance.
#[test]
fn random_generator_is_numpy_bit_for_bit() {
    let data = fixture("numeric");
    for r in rows(&data["rng"]) {
        let seed = r["seed"].as_str().unwrap();
        let new = || Rng::new(seed.parse().unwrap());
        let texts = |v: Vec<u64>| -> Value { v.iter().map(|x| json!(x.to_string())).collect() };
        let (state, inc) = new().state();
        assert_eq!(state.to_string(), r["state"], "state of {seed}");
        assert_eq!(inc.to_string(), r["inc"], "inc of {seed}");
        let mut g = new();
        assert_eq!(texts((0..8).map(|_| g.next_u64()).collect()), r["raw"], "raw of {seed}");
        for (hi, v) in r["integers"].as_object().unwrap() {
            let mut g = new();
            let ours: Vec<u64> = (0..35).map(|_| g.integer(hi.parse().unwrap())).collect();
            assert_eq!(json!(ours), *v, "integers {hi} of {seed}");
        }
        for (hi, v) in r["integers_big"].as_object().unwrap() {
            let mut g = new();
            assert_eq!(texts((0..9).map(|_| g.integer(hi.parse().unwrap())).collect()), *v, "integers {hi} of {seed}");
        }
        let range = |n: usize| (0..n).map(|x| x as f64).collect::<Vec<_>>();
        for (n, v) in r["permutation"].as_object().unwrap() {
            assert_eq!(json!(new().permutation(&range(n.parse().unwrap()))), *v, "permutation {n} of {seed}");
        }
        let mut g = new();
        assert_eq!(json!((0..6).map(|_| g.random()).collect::<Vec<_>>()), r["random"], "random of {seed}");
        // Interleaved calls share the buffered half of each 64-bit output.
        let mut g = new();
        let mixed = json!([
            (0..3).map(|_| g.integer(11)).collect::<Vec<_>>(),
            g.permutation(&range(9)),
            (0..4).map(|_| g.integer(5)).collect::<Vec<_>>(),
            g.permutation(&range(4)),
            (0..3).map(|_| g.random()).collect::<Vec<_>>(),
        ]);
        assert_eq!(mixed, r["mixed"], "mixed of {seed}");
    }
    for (n, v) in data["linspace_int"].as_object().unwrap() {
        let n: usize = n.parse().unwrap();
        let mut ours: Vec<usize> = num::linspace(0.0, (n - 1) as f64, n.min(240)).iter().map(|x| *x as usize).collect();
        ours.dedup();
        assert_eq!(json!(ours), *v, "linspace {n}");
    }
}

fn grid(steps: f64) -> OptimizeRequest {
    let base = json!({"symbol": "AAPL", "start": "2016-01-01", "end": "2020-12-31"});
    OptimizeRequest::parse(&json!({
        "base": base,
        "x": {"key": "fast", "start": 5, "stop": 30, "step": steps},
        "y": {"key": "slow", "start": 40, "stop": 100, "step": 5},
    }))
    .unwrap()
}

#[test]
fn optimization_does_not_depend_on_the_number_of_threads() {
    let run = |workers| {
        let mut out = optimizer::run_optimization(&MemoryHost, &grid(1.0), Some(workers)).unwrap();
        for k in ["elapsed_ms", "log", "mode"] {
            out.as_object_mut().unwrap().remove(k);
        }
        out.to_string()
    };
    let serial = run(1);
    for workers in [2, 3, 8] {
        assert!(serial == run(workers), "{workers} threads give another result");
    }
}

#[test]
fn a_cancelled_job_stops_the_grid() {
    let jobs = JobManager::default();
    for workers in [1, 4] {
        let id = format!("job{workers}");
        jobs.cancel(&id); // cancelled before the request starts
        let out = jobs.run("optimize", &id, || optimizer::run_optimization(&MemoryHost, &grid(1.0), Some(workers)));
        assert!(matches!(out, Err(Error::Cancelled { job_id }) if job_id == id));
        assert_eq!(jobs.get(&id).unwrap().to_json()["status"], "cancelled");
    }
    let out = jobs.run("optimize", "ok", || optimizer::run_optimization(&MemoryHost, &grid(5.0), Some(4)));
    assert!(out.is_ok());
    let job = jobs.get("ok").unwrap().to_json();
    assert_eq!((&job["status"], &job["done"], &job["total"]), (&json!("done"), &json!(78), &json!(78)));
    assert_eq!(job["progress_pct"], 100.0);
}

/// Known defect of the reference, kept on purpose (D8 in docs/migration-notes.md).
#[test]
fn walk_forward_of_dual_momentum_finds_no_segments() {
    let base = json!({"symbol": "AAPL", "start": "2016-01-01", "end": "2020-12-31", "strategy": "dual_momentum",
                      "params": {"benchmark": "QQQ", "lookback": 60}});
    let axis = json!({"key": "lookback", "start": 40, "stop": 80, "step": 20});
    let req = WalkForwardRequest::parse(&json!({"base": base, "x": axis, "folds": 3})).unwrap();
    let err = walkforward::walk_forward(&MemoryHost, &req, None).unwrap_err();
    assert_eq!(err.to_string(), "Walk-forward produced no out-of-sample segments");
}

#[test]
fn threads_keep_the_language_of_the_request() {
    let ctx = Context { lang: backaxis_engine::context::Lang::Es, ..Context::default() };
    let out = ctx.enter(|| optimizer::run_optimization(&MemoryHost, &grid(1.0), Some(3)).unwrap());
    assert_eq!(out["mode"], "3 hilos");
}

#[test]
fn requests_apply_defaults_and_reject_bad_values() {
    let req = BacktestRequest::parse(&json!({"symbol": " spy ", "weekdays": [4, 0, 4, 9]})).unwrap();
    assert_eq!((req.symbol.as_str(), req.direction), ("spy", Direction::Long));
    assert_eq!(req.weekdays, Some(vec![0, 4]));
    let all = BacktestRequest::parse(&json!({"symbol": "SPY", "weekdays": [0, 1, 2, 3, 4, 5, 6]})).unwrap();
    assert_eq!(all.weekdays, None);
    let Err(Error::Validation { errors, .. }) =
        BacktestRequest::parse(&json!({"commission_pct": 11, "max_entries": 0}))
    else {
        panic!("accepted")
    };
    let kinds: Vec<&str> = errors.iter().map(|e| e.kind.as_str()).collect();
    assert_eq!(kinds, ["missing", "less_than_equal", "greater_than_equal"]);
}
