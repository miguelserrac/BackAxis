//! Indicators, metrics, analytics, validation, portfolio, FX, data quality and scanner. The
//! tests keep the names they had in the Python suite.

#[path = "common/synth.rs"]
#[macro_use]
mod synth;

use backaxis_engine::assets;
use backaxis_engine::builder;
use backaxis_engine::calendar::{now, DAY};
use backaxis_engine::context::Context;
use backaxis_engine::engine::{Direction, EngineConfig, SignalSet, Simulation, Trade};
use backaxis_engine::frame::{align, Frame};
use backaxis_engine::indicators as ind;
use backaxis_engine::jobs::{Job, JobManager};
use backaxis_engine::metrics::{self, metric, Metrics};
use backaxis_engine::montecarlo::monte_carlo;
use backaxis_engine::num::{mean, percentile, std};
use backaxis_engine::optimizer::run_optimization;
use backaxis_engine::portfolio::run_portfolio;
use backaxis_engine::quality::inspect;
use backaxis_engine::repro::{data_hash, same_candles, tolerant_fingerprint};
use backaxis_engine::rng::Rng;
use backaxis_engine::scanner::{classify_signal, last_closed, run_scan};
use backaxis_engine::schemas::{
    MonteCarloRequest, OptimizeRequest, PortfolioRequest, Request, ScanRequest, WalkForwardRequest,
};
use backaxis_engine::strategies::{find, Params, Signals, StrategyCtx, STRATEGIES};
use backaxis_engine::walkforward::{fold_bounds, walk_forward};
use backaxis_engine::{analytics, engine, sample, Error};
use serde_json::{json, Value};
use std::sync::Arc;
use std::time::{Duration, Instant};
use synth::*;

const HOUR: i64 = 3600;

fn num(v: &Value) -> f64 {
    v.as_f64().unwrap_or_else(|| panic!("not a number: {v}"))
}

fn params(v: Value) -> Params {
    v.as_object().unwrap().clone()
}

// ------------------------------------------------------------------------------ indicators

#[test]
fn test_sma_ema_basic() {
    let s: Vec<f64> = (1..11).map(f64::from).collect();
    approx!(ind::sma(&s, 3)[9], 9.0);
    assert_eq!(ind::sma(&s, 3).iter().filter(|x| x.is_nan()).count(), 2);
    assert!(ind::ema(&s, 3)[9] > ind::sma(&s, 3)[8]);
}

#[test]
fn test_rsi_bounds_and_extremes() {
    let r = ind::rsi(&make_ohlcv(300, 7).close, 14);
    assert!(r.iter().filter(|x| !x.is_nan()).all(|x| (0.0..=100.0).contains(x)));
    let up: Vec<f64> = (1..50).map(f64::from).collect();
    approx!(ind::rsi(&up, 14)[48], 100.0);
}

#[test]
fn test_donchian_excludes_current_bar() {
    let [upper, _] = ind::donchian(&[1., 2., 3., 4., 10.], &[1.; 5], 3);
    assert_eq!(upper[4], 4.0); // the maximum of bars 1 to 3, without the 10
}

#[test]
fn test_crossovers() {
    let (a, b) = ([1., 2., 3., 2., 1.], vec![2.0; 5]);
    assert_eq!(ind::cross_above(&a, &b[..]), [false, false, true, false, false]);
    assert_eq!(ind::cross_below(&a, &b[..]), [false, false, false, false, true]);
}

#[test]
fn test_all_strategies_produce_clean_boolean_signals() {
    let df = make_ohlcv(500, 7);
    assert_eq!(STRATEGIES.len(), 11);
    for s in STRATEGIES.iter() {
        let sig = s.run(&df, &Params::new(), &StrategyCtx::default()).unwrap();
        assert_eq!((sig.entries.len(), sig.exits.len()), (500, 500));
        assert!(sig.entries.contains(&true), "{} never enters on synthetic data", s.id);
    }
}

#[test]
fn test_param_validation_and_clamping() {
    let s = find("ma_cross").unwrap();
    let bad = s.run(&make_ohlcv(100, 7), &params(json!({"fast": 50, "slow": 20})), &StrategyCtx::default());
    assert!(matches!(bad, Err(Error::Value(_))));
    let p = s.resolve_params(&params(json!({"fast": "7.6", "slow": 100_000, "ma_type": "bogus"}))).unwrap();
    assert_eq!(p, params(json!({"fast": 8, "slow": 400, "ma_type": "SMA"})));
}

// --------------------------------------------------------------------------------- metrics

fn kpis(equity: &[f64], benchmark: &[f64], trades: &[Trade], initial: f64, ppy: f64) -> Metrics {
    metrics::compute(&metrics::Input {
        ts: &days("2020-01-01", equity.len()),
        equity,
        benchmark,
        trades: &trades.iter().collect::<Vec<_>>(),
        initial_capital: initial,
        position: None,
        ppy: Some(ppy),
    })
}

fn trade(pnl: f64, held_days: usize) -> Trade {
    let t0 = ts("2021-01-01");
    Trade {
        exit_index: held_days,
        entry_time: t0,
        exit_time: t0 + held_days as i64 * DAY,
        entry_price: 100.0,
        exit_price: 100.0,
        shares: 1.0,
        entry_fee: 0.5,
        exit_fee: 0.5,
        pnl,
        return_pct: pnl / 1000.0,
        bars_held: held_days,
        exit_reason: "Signal",
        direction: 1,
        ..Trade::default()
    }
}

#[test]
fn test_max_drawdown_known_path() {
    approx!(metrics::max_drawdown(&[100., 120., 90., 130., 104., 140.]), 90.0 / 120.0 - 1.0);
}

#[test]
fn test_cagr_doubling_over_two_years() {
    let ends = |last: f64| {
        let input = metrics::Input {
            ts: &[0, 2 * 31_557_600], // two years of 365.25 days
            equity: &[100.0, last],
            benchmark: &[100.0, 100.0],
            trades: &[],
            initial_capital: 100.0,
            position: None,
            ppy: Some(252.0),
        };
        metric(&metrics::compute(&input), "cagr_pct").unwrap()
    };
    approx!(ends(200.0), (2f64.sqrt() - 1.0) * 100.0);
    approx!(ends(0.0), -100.0);
}

#[test]
fn test_sharpe_and_sortino_match_manual_formula() {
    let eq = make_ohlcv(1000, 3).close;
    let r: Vec<f64> = eq.windows(2).map(|w| w[1] / w[0] - 1.0).collect();
    let m = kpis(&eq, &eq, &[], eq[0], 252.0);
    approx!(metric(&m, "sharpe").unwrap(), mean(&r) / std(&r, 1) * 252f64.sqrt());
    let downside = mean(&r.iter().map(|x| x.min(0.0).powi(2)).collect::<Vec<_>>()).sqrt();
    approx!(metric(&m, "sortino").unwrap(), mean(&r) / downside * 252f64.sqrt());
    let flat = [100.0; 5];
    assert_eq!(kpis(&flat, &flat, &[], 100.0, 252.0)["sharpe"], Value::Null); // no volatility
}

#[test]
fn test_periods_per_year_infers_calendar() {
    approx!(metrics::periods_per_year(&days("2020-01-01", 366)), 365.25, 1e-6);
    let business = metrics::periods_per_year(&business_days("2020-01-01", 523));
    assert!((255.0..265.0).contains(&business));
}

#[test]
fn test_compute_metrics_trade_statistics() {
    let line = |end: f64| (0..400).map(|i| 10_000.0 + (end - 10_000.0) * f64::from(i) / 399.0).collect::<Vec<_>>();
    let trades = [trade(300.0, 4), trade(-100.0, 2), trade(200.0, 6), trade(-50.0, 8)];
    let m = kpis(&line(12_000.0), &line(11_000.0), &trades, 10_000.0, 365.0);
    let years = 399.0 / 365.25;
    let expected = [
        ("total_return_pct", 20.0),
        ("benchmark_return_pct", 10.0),
        ("alpha_pct", 10.0),
        ("win_rate_pct", 50.0),
        ("profit_factor", 500.0 / 150.0),
        ("total_trades", 4.0),
        ("avg_duration_days", 5.0),
        ("max_drawdown_pct", 0.0),
        ("total_commission", 4.0),
        ("cagr_pct", (1.2f64.powf(1.0 / years) - 1.0) * 100.0),
    ];
    for (k, v) in expected {
        approx!(metric(&m, k).unwrap(), v);
    }
}

#[test]
fn test_profit_factor_undefined_without_losses_and_json_safe() {
    let eq = [10_000.0, 10_100.0, 10_200.0];
    let m = kpis(&eq, &eq, &[trade(100.0, 5)], 10_000.0, 252.0);
    assert_eq!(m["profit_factor"], Value::Null);
}

/// Bar returns of +10, −10, +10 and +20 %.
#[test]
fn test_kpis_on_a_known_equity_curve() {
    let eq = [100.0, 110.0, 99.0, 108.9, 130.68];
    let result = |pnl: f64, ret: f64| Trade { return_pct: ret, ..trade(pnl, 1) };
    let trades = [result(50.0, 0.05), result(-20.0, -0.02), result(30.0, 0.03), result(-10.0, -0.01)];
    let m = kpis(&eq, &eq, &trades, 100.0, 4.0);
    let expected = [
        ("final_equity", 130.68),
        ("total_return_pct", 30.68),
        ("max_drawdown_pct", -10.0),
        ("win_rate_pct", 50.0),
        ("profit_factor", 80.0 / 30.0),
        ("sharpe", 1.1920791213585396), // 0.075 / sqrt(0.0475 / 3) × sqrt(4)
        ("sortino", 3.0),               // 0.075 / sqrt(0.01 / 4) × sqrt(4)
        ("expectancy", 12.5),
        ("avg_trade_pct", 1.25),
    ];
    for (k, v) in expected {
        approx!(metric(&m, k).unwrap(), v);
    }
}

#[test]
fn test_pro_metrics_formulas() {
    let eq = [100., 110., 99., 120., 108., 130.];
    let m = kpis(&eq, &eq, &[], 100.0, 252.0);
    let r: Vec<f64> = eq.windows(2).map(|w| w[1] / w[0] - 1.0).collect();
    let total = |up: bool| r.iter().filter(|x| (**x > 0.0) == up).sum::<f64>().abs();
    approx!(metric(&m, "omega").unwrap(), total(true) / total(false));
    let dd: Vec<f64> = metrics::drawdown(&eq).iter().map(|x| (x * 100.0).powi(2)).collect();
    approx!(metric(&m, "ulcer_index").unwrap(), mean(&dd).sqrt());
    approx!(metric(&m, "recovery_factor").unwrap(), 30.0 / 12.0);
    approx!(metric(&m, "var_95_pct").unwrap(), percentile(&r, 5.0) * 100.0);
}

fn run(df: &Frame, id: &str, p: Value, cfg: &EngineConfig) -> Simulation {
    let s = find(id).unwrap().run(df, &params(p), &StrategyCtx::default()).unwrap();
    let set = SignalSet { entries: &s.entries, exits: &s.exits, short_entries: None, short_exits: None };
    engine::simulate(df, set, cfg, false, None)
}

#[test]
fn test_trade_streaks_payoff_kelly_and_sqn() {
    let cfg = EngineConfig { stop_loss: Some(0.03), ..EngineConfig::default() };
    let res = run(&make_ohlcv(400, 7), "ma_cross", json!({"fast": 5, "slow": 20}), &cfg);
    let m = kpis(&res.equity, &res.benchmark, &res.trades, 10_000.0, 252.0);
    let (wins, losses): (Vec<f64>, Vec<f64>) = res.trades.iter().map(|t| t.pnl).partition(|p| *p > 0.0);
    let w = wins.len() as f64 / res.trades.len() as f64;
    let payoff = mean(&wins) / -mean(&losses);
    approx!(metric(&m, "payoff_ratio").unwrap(), payoff);
    approx!(metric(&m, "kelly_pct").unwrap(), (w - (1.0 - w) / payoff) * 100.0);
    let rs: Vec<f64> = res.trades.iter().map(|t| t.r_multiple.unwrap()).collect();
    approx!(metric(&m, "sqn").unwrap(), (rs.len() as f64).sqrt() * mean(&rs) / std(&rs, 1));
    assert!(metric(&m, "max_consec_losses").unwrap() >= 1.0);
    assert_eq!(m["long_trades"], json!(res.trades.len()));
}

// ------------------------------------------------------------------------------- analytics

#[test]
fn test_monthly_returns_matrix() {
    let t = days("2021-01-01", 90);
    let level = |x: &i64| match x {
        x if *x >= ts("2021-03-01") => 99.0,
        x if *x >= ts("2021-02-01") => 110.0,
        _ => 100.0,
    };
    let rows = analytics::monthly_returns(&t, &t.iter().map(level).collect::<Vec<_>>());
    assert_eq!(rows[0]["year"], 2021);
    for (i, v) in [0.0, 10.0, -10.0].into_iter().enumerate() {
        approx!(num(&rows[0]["months"][i]), v);
    }
    approx!(num(&rows[0]["total"]), -1.0);
}

#[test]
fn test_split_metrics_partition_trades() {
    let df = make_ohlcv(500, 7);
    let res = run(&df, "ma_cross", json!({"fast": 10, "slow": 30}), &EngineConfig::default());
    let cut = analytics::split_index(&df.ts, "ratio", 0.3, None).unwrap().unwrap();
    assert_eq!(cut, 350);
    let split = analytics::split_metrics(&df.ts, &res, cut, 10_000.0, 252.0);
    let count = |m| metric(m, "total_trades").unwrap();
    assert_eq!(count(&split.is) + count(&split.oos), res.trades.len() as f64);
    let after = res.equity[499] / res.equity[cut - 1] - 1.0;
    approx!(metric(&split.oos, "total_return_pct").unwrap(), after * 100.0);
}

#[test]
fn test_mae_mfe_bounded_by_exit() {
    let cfg = EngineConfig { stop_loss: Some(0.03), take_profit: Some(0.06), ..EngineConfig::default() };
    let res = run(&make_ohlcv(400, 2), "donchian", json!({}), &cfg);
    assert!(!res.trades.is_empty());
    for t in &res.trades {
        assert!(t.mae <= 0.0 && t.mfe >= 0.0);
        if t.exit_reason == "Stop-Loss" {
            assert!(t.mae >= -0.03 - 1e-9 || t.exit_index > t.entry_index); // a gap can exceed the stop
        }
    }
}

// ---------------------------------------------------------------------- assets and builder

#[test]
fn test_asset_classification() {
    let cases = [
        ("AAPL", "equity", 252),
        ("^GSPC", "index", 252),
        ("EURUSD=X", "forex", 260),
        ("BTC/USDT", "crypto", 365),
        ("ETH-USD", "crypto", 365),
        ("SAN.MC", "equity", 252),
    ];
    for (symbol, class, trading_days) in cases {
        let p = assets::profile(symbol, None);
        assert_eq!((p.asset_class, p.trading_days), (class, trading_days), "{symbol}");
    }
    assert_eq!(assets::profile("SAN.MC", None).currency_symbol, "€");
}

#[test]
fn test_periods_per_year_by_class_and_timeframe() {
    let daily = business_days("2020-01-01", 500);
    approx!(assets::periods_per_year(&daily, 252), 252.0);
    let hourly: Vec<i64> = daily[..100].iter().flat_map(|d| (14..21).map(move |h| d + h * HOUR)).collect();
    approx!(assets::periods_per_year(&hourly, 252), 252.0 * 7.0);
    let weekly: Vec<i64> = (0..300).map(|i| ts("2015-01-04") + i * 7 * DAY).collect();
    assert!((50.0..54.0).contains(&assets::periods_per_year(&weekly, 252)));
}

fn cross_spec() -> Value {
    let sma = |n: i64| json!({"kind": "indicator", "name": "sma", "params": {"period": n}});
    let rule = |cmp: &str| json!({"type": "rule", "left": sma(10), "cmp": cmp, "right": sma(30)});
    let rsi = json!({"type": "rule", "left": {"kind": "indicator", "name": "rsi"}, "cmp": "between",
                     "right": {"kind": "number", "value": 90}, "right2": {"kind": "number", "value": 100}});
    json!({
        "name": "Cross",
        "long_entry": {"type": "group", "op": "and", "rules": [rule("crosses_above")]},
        "long_exit": {"type": "group", "op": "or", "rules": [rule("crosses_below"), rsi]},
    })
}

#[test]
fn test_builder_matches_equivalent_builtin_strategy() {
    let df = make_ohlcv(600, 7);
    let mut spec = cross_spec();
    spec["long_exit"]["rules"].as_array_mut().unwrap().truncate(1);
    let ctx = StrategyCtx::default();
    let custom = builder::compile(&spec, "custom:x").unwrap().run(&df, &Params::new(), &ctx).unwrap();
    let same = params(json!({"fast": 10, "slow": 30, "ma_type": "SMA"}));
    let builtin = find("ma_cross").unwrap().run(&df, &same, &ctx).unwrap();
    assert_eq!((custom.entries, custom.exits), (builtin.entries, builtin.exits));
}

#[test]
fn test_builder_validation_and_causality() {
    let invalid = |spec: Value| assert!(matches!(builder::compile(&spec, "custom:x"), Err(Error::Validation { .. })));
    invalid(json!({"name": "x", "long_entry": {"type": "group", "rules": []}}));
    let mut spec = cross_spec();
    spec["long_entry"]["rules"][0]["left"] = json!({"kind": "indicator", "name": "macd", "output": "nope"});
    invalid(spec);
    let s = builder::compile(&cross_spec(), "custom:x").unwrap();
    let df = make_ohlcv(300, 7);
    let run = |df: &Frame| s.run(df, &Params::new(), &StrategyCtx::default()).unwrap().entries;
    assert_eq!(run(&df)[..201], run(&df.slice(0, 201)));
}

// ------------------------------------------------------------------------------ validation

#[test]
fn test_parallel_matches_serial() {
    let req = json!({
        "base": {"symbol": "SPY", "start": "2015-01-01", "end": "2022-12-31", "strategy": "rsi_reversion"},
        "x": {"key": "period", "start": 5, "stop": 25, "step": 2},
        "y": {"key": "oversold", "start": 20, "stop": 40, "step": 5},
    });
    let req = OptimizeRequest::parse(&req).unwrap();
    let [serial, parallel] = [1, 2].map(|w| run_optimization(&TableHost::market(), &req, Some(w)).unwrap());
    assert_eq!((&serial["combinations"], &parallel["combinations"]), (&json!(55), &json!(55)));
    assert_eq!((&serial["mode"], &parallel["mode"]), (&json!("serial"), &json!("2 threads")));
    assert_eq!(serial["cells"], parallel["cells"]);
}

#[test]
fn test_walk_forward_folds_are_out_of_sample() {
    let bounds = fold_bounds(1000, 5, 0.7, false);
    assert!(bounds.iter().all(|(a, b, c)| a < b && b < c));
    assert!(bounds.windows(2).all(|w| w[0].2 <= w[1].1));
    let req = json!({
        "base": {"symbol": "SPY", "start": "2015-01-01", "end": "2022-12-31", "strategy": "ma_cross"},
        "x": {"key": "fast", "start": 5, "stop": 20, "step": 5},
        "y": {"key": "slow", "start": 30, "stop": 60, "step": 15},
        "folds": 4,
    });
    let res = walk_forward(&TableHost::market(), &WalkForwardRequest::parse(&req).unwrap(), Some(1)).unwrap();
    let folds = res["folds"].as_array().unwrap();
    assert_eq!(folds.len(), 4);
    assert!(num(&res["equity"]["t"][0]) >= num(&folds[0]["test"][0])); // test windows only
    assert!(folds.iter().all(|f| num(&f["train"][1]) < num(&f["test"][0])));
}

fn mc(extra: Value) -> MonteCarloRequest {
    let mut req = json!({"base": {"symbol": "SPY", "start": "2015-01-01", "end": "2022-12-31",
                                  "params": {"fast": 5, "slow": 20}}});
    req.as_object_mut().unwrap().extend(params(extra));
    MonteCarloRequest::parse(&req).unwrap()
}

#[test]
fn test_monte_carlo_shuffle_preserves_final_return() {
    let host = TableHost::market();
    let s = monte_carlo(&host, &mc(json!({"iterations": 200, "method": "trades_shuffle"}))).unwrap();
    // The order of the trades changes the path, never the compounded return.
    let f = &s["final_return"];
    approx!(num(&f["p5"]), num(&f["p95"]), 1e-6);
    approx!(num(&f["p50"]), num(&s["original"]["return_pct"]), 1e-6);
    let boot = monte_carlo(&host, &mc(json!({"iterations": 300, "seed": 7}))).unwrap();
    assert!(num(&boot["final_return"]["p5"]) < num(&boot["final_return"]["p95"]));
    assert!((0.0..=100.0).contains(&num(&boot["prob_ruin_pct"])));
}

#[test]
fn test_monte_carlo_seed_reproduces_paths() {
    let host = TableHost::market();
    let run = |seed: Value| monte_carlo(&host, &mc(json!({"iterations": 300, "seed": seed}))).unwrap();
    let (a, b) = (run(json!(1234)), run(json!(1234)));
    assert_eq!((&a["seed"], &a["fan"], &a["final_return"]), (&json!(1234), &b["fan"], &b["final_return"]));
    let random = run(Value::Null);
    assert_eq!(run(random["seed"].clone())["fan"], random["fan"]);
    assert_eq!(a["reproducibility"]["seed"], 1234);
    assert!(a["reproducibility"]["data"]["data_hash"].as_str().unwrap().starts_with("sha256:"));
}

#[test]
fn test_monte_carlo_cancel_requested_before_start() {
    let jobs = JobManager::default();
    jobs.cancel("mc-1"); // the cancellation arrives before the request
    let req = mc(json!({"iterations": 5000, "method": "trades_shuffle"}));
    let out = jobs.run("montecarlo", "mc-1", || monte_carlo(&TableHost::market(), &req));
    assert!(matches!(out, Err(Error::Cancelled { .. })));
    assert_eq!(jobs.get("mc-1").unwrap().status(), "cancelled");
}

/// Runs `work` on another thread, cancels it once it has made progress and returns the job
/// and how long it took to stop.
fn cancel_midway<T: Send>(work: impl FnOnce() -> backaxis_engine::Result<T> + Send) -> (Arc<Job>, Duration) {
    let jobs = JobManager::default();
    std::thread::scope(|s| {
        let running = s.spawn(|| jobs.run("test", "job", work).err());
        let done = || jobs.get("job").is_some_and(|j| j.to_json()["done"].as_i64().unwrap() > 1);
        while !done() && !running.is_finished() {
            std::thread::yield_now();
        }
        let at = Instant::now();
        jobs.cancel("job");
        assert!(matches!(running.join().unwrap(), Some(Error::Cancelled { .. })), "it was not cancelled");
        (jobs.get("job").unwrap(), at.elapsed())
    })
}

fn assert_stopped_midway((job, elapsed): (Arc<Job>, Duration)) {
    assert!(elapsed < Duration::from_secs(5), "{elapsed:?}");
    let j = job.to_json();
    assert_eq!(j["status"], "cancelled");
    assert!(num(&j["done"]) > 0.0 && num(&j["done"]) < num(&j["total"]), "{j}");
}

#[test]
fn test_monte_carlo_cancel_midway() {
    let req = mc(json!({"iterations": 5000, "method": "returns_bootstrap"}));
    assert_stopped_midway(cancel_midway(|| monte_carlo(&TableHost::market(), &req)));
}

#[test]
fn test_grid_search_cancellation_terminates_workers() {
    let req = json!({
        "base": {"symbol": "SPY", "start": "2015-01-01", "end": "2022-12-31"},
        "x": {"key": "fast", "start": 2, "stop": 41, "step": 1},
        "y": {"key": "slow", "start": 50, "stop": 109, "step": 1},
    });
    let req = OptimizeRequest::parse(&req).unwrap();
    // The pool is dropped inside `run_optimization`, so no worker outlives it.
    assert_stopped_midway(cancel_midway(|| run_optimization(&TableHost::market(), &req, Some(2))));
}

// ------------------------------------------------------------------------------- portfolio

fn portfolio(host: &TableHost, req: Value) -> backaxis_engine::Result<Value> {
    let mut full = json!({"rebalance": "none", "start": "2020-01-01", "commission_pct": 0, "slippage_pct": 0,
                          "benchmark": null});
    full.as_object_mut().unwrap().extend(params(req));
    run_portfolio(host, &PortfolioRequest::parse(&full).unwrap())
}

fn pair() -> TableHost {
    TableHost::new([("AAA", make_ohlcv(400, 1)), ("BBB", make_ohlcv(400, 2))])
}

fn growth(host: &TableHost, symbol: &str) -> f64 {
    let c = &host.table[symbol].close;
    c[c.len() - 1] / c[0]
}

fn last(v: &Value) -> f64 {
    num(v.as_array().unwrap().last().unwrap())
}

fn weights(res: &Value) -> Vec<f64> {
    let c = res["components"].as_array().unwrap();
    c.iter().map(|c| (num(&c["avg_weight_pct"]) * 1e6).round() / 1e6).collect()
}

#[test]
fn test_portfolio_equal_weight_buy_and_hold() {
    let host = pair();
    let res = portfolio(&host, json!({"symbols": ["AAA", "BBB"]})).unwrap();
    approx!(last(&res["equity"]), 5_000.0 * (growth(&host, "AAA") + growth(&host, "BBB")), 1e-6);
    approx!(num(&res["correlation"][0][0]), 1.0);
    let risk = res["components"].as_array().unwrap().iter().map(|c| num(&c["risk_contribution_pct"]));
    approx!(risk.sum(), 100.0);
}

#[test]
fn test_portfolio_duplicate_tickers_merge_manual_weights() {
    let host = pair();
    let req = json!({"symbols": ["AAA", "BBB", "aaa"], "weights": [10, 80, 10], "weighting": "manual"});
    let res = portfolio(&host, req).unwrap();
    assert_eq!(res["symbols"], json!(["AAA", "BBB"]));
    assert_eq!(weights(&res), [20.0, 80.0]);
    approx!(last(&res["equity"]), 10_000.0 * (0.2 * growth(&host, "AAA") + 0.8 * growth(&host, "BBB")), 1e-6);
    let warnings = res["warnings"].as_array().unwrap();
    assert_eq!((warnings.len(), &warnings[0]["code"]), (1, &json!("duplicate_symbol")));
    assert_eq!(warnings[0]["symbol"], "AAA");
}

#[test]
fn test_portfolio_rejects_mismatched_or_empty_manual_weights() {
    let host = pair();
    let run = |weights: Value, weighting: &str| {
        portfolio(&host, json!({"symbols": ["AAA", "BBB"], "weights": weights, "weighting": weighting}))
    };
    let error = |weights| run(weights, "manual").unwrap_err().to_string();
    assert!(error(json!([100])).contains("one weight per asset"));
    assert!(error(Value::Null).contains("one weight per asset"));
    assert!(error(json!([0, 0])).contains("add up to zero"));
    // The automatic schemes ignore stray weights.
    assert_eq!(weights(&run(json!([100]), "equal").unwrap()), [50.0, 50.0]);
}

#[test]
fn test_portfolio_benchmark_symbol_only_when_its_curve_exists() {
    let host = pair();
    let run = |symbols: Value, benchmark: &str| {
        let req =
            json!({"symbols": symbols, "benchmark": benchmark, "weighting": "inverse_vol", "rebalance": "monthly"});
        portfolio(&host, req).unwrap()
    };
    let ok = run(json!(["AAA"]), "BBB");
    assert!(ok["benchmark_symbol"] == "BBB" && ok["benchmark"].is_array());
    let missing = run(json!(["AAA", "BBB"]), "ZZZ");
    assert!(missing["benchmark"].is_null() && missing["benchmark_symbol"].is_null());
    assert!(missing["correlation"].as_array().unwrap().len() == 2 && num(&missing["rebalances"]) > 0.0);
}

fn constant(n: usize, f: impl Fn(usize) -> f64) -> Frame {
    let mut df = Frame::default();
    for (i, t) in days("2020-01-01", n).into_iter().enumerate() {
        df.push(t, [f(i), f(i), f(i), f(i), 0.0]);
    }
    df
}

#[test]
fn test_align_asof_never_looks_ahead() {
    let fx = [ts("2024-01-01"), ts("2024-01-03"), ts("2024-01-05")];
    let out = align(&fx, &[1.0, 2.0, 3.0], &days("2023-12-31", 7));
    assert!(out[0].is_nan()); // no rate before the first observation
    assert_eq!(out[1..], [1.0, 1.0, 2.0, 2.0, 3.0, 3.0]);
}

#[test]
fn test_portfolio_converts_foreign_assets_with_historical_fx() {
    let rate = |i: usize| 1.0 + 0.5 * i as f64 / 299.0;
    let host = TableHost::new([
        ("AAA", make_ohlcv(300, 1)),
        ("SAN.MC", make_ohlcv(300, 2)),
        ("EURUSD=X", constant(300, rate)),
    ]);
    let res = portfolio(&host, json!({"symbols": ["AAA", "SAN.MC"], "base_currency": "USD"})).unwrap();
    assert_eq!(res["fx"]["base_currency"], "USD");
    let conv = &res["fx"]["conversions"];
    assert_eq!((&conv[0]["status"], &conv[1]["status"]), (&json!("same"), &json!("converted")));
    assert_eq!(conv[1]["pairs"], json!(["EURUSD=X"]));
    approx!(last(&res["equity"]), 5_000.0 * (growth(&host, "AAA") + growth(&host, "SAN.MC") * 1.5), 1e-6);
    assert_eq!(res["warnings"], json!([]));
}

#[test]
fn test_portfolio_warns_when_fx_is_missing() {
    let host = TableHost::new([("AAA", make_ohlcv(200, 1)), ("VOD.L", make_ohlcv(200, 3))]);
    let res = portfolio(&host, json!({"symbols": ["AAA", "VOD.L"], "base_currency": "USD"})).unwrap();
    let w = res["warnings"].as_array().unwrap().iter().find(|w| w["code"] == "fx_failed").expect("a warning");
    assert_eq!((&w["symbol"], &w["currency"]), (&json!("VOD.L"), &json!("GBP")));
    let log = res["log"].as_array().unwrap();
    assert!(log.iter().any(|e| e["level"] == "warn" && e["msg"].as_str().unwrap().contains("VOD.L")));
}

#[test]
fn test_portfolio_fx_inverse_pair_and_manual_currency() {
    let yen = constant(200, |_| 100.0);
    let host = TableHost::new([("AAA", make_ohlcv(200, 1)), ("BBB", make_ohlcv(200, 4)), ("USDJPY=X", yen)]);
    let req = json!({"symbols": ["AAA", "BBB"], "base_currency": "USD", "currencies": {"BBB": "JPY"}});
    let conv = &portfolio(&host, req).unwrap()["fx"]["conversions"][1];
    assert_eq!((&conv["status"], &conv["pairs"]), (&json!("converted"), &json!(["1/USDJPY=X"])));
}

// ---------------------------------------------------------------------------- data quality

#[test]
fn test_inspector_detects_every_issue_kind() {
    let mut df = walk(&business_days("2023-01-02", 200), 7);
    df.close[50] = f64::NAN;
    df.high[60] = df.low[60] * 0.9;
    df.close[70] *= 4.0;
    df.high[70] = df.close[70];
    df.open[80] = -1.0;
    let missing_at = df.ts[50];
    let mut broken = Frame::default();
    for i in (0..120).chain(130..200).chain([10]) {
        broken.push(df.ts[i], df.row(i)); // two business weeks missing and a repeated bar at the end
    }
    let rep = inspect(&broken, Some("1d"), Some("equity"));
    let issue = |k: &str| num(&rep["issues"][k]);
    assert_eq!((issue("duplicates"), issue("missing"), issue("non_positive")), (1.0, 1.0, 1.0));
    assert!(issue("unsorted") >= 1.0 && issue("ohlc_inconsistent") >= 1.0);
    let issues = rep["issues"].as_object().unwrap();
    assert!(!issues.contains_key("extreme_moves") && !issues.contains_key("gaps"));
    assert!(num(&rep["extreme_moves"]) >= 1.0 && rep["gaps"] == 1);
    assert_eq!(num(&rep["total"]), issues.values().map(num).sum::<f64>());
    assert_eq!((&rep["structural_errors"], &rep["severity"]), (&rep["total"], &json!("error")));
    assert_eq!(rep["samples"]["missing"], json!([missing_at]));
}

#[test]
fn test_inspector_calendars_crypto_vs_sessions() {
    let weekdays = walk(&business_days("2023-01-02", 120), 7);
    assert_eq!(inspect(&weekdays, Some("1d"), Some("equity"))["gaps"], 0); // weekends are normal
    let crypto = inspect(&weekdays, Some("1d"), Some("crypto"));
    assert!(num(&crypto["gaps"]) > 0.0 && crypto["severity"] == "info");
    let clean = inspect(&make_ohlcv(300, 7), Some("1d"), Some("crypto"));
    assert_eq!((&clean["severity"], &clean["total"]), (&json!("ok"), &json!(0)));
}

#[test]
fn test_extreme_moves_are_informational_not_errors() {
    let (mut df, k) = (make_ohlcv(300, 7), 200);
    df.close[k] = df.close[k - 1] * 0.55; // -45 % in one bar
    df.low[k] = df.close[k] * 0.99;
    let sampled = |rep: &Value| rep["samples"]["extreme_moves"].as_array().unwrap().contains(&json!(df.ts[k]));
    let rep = inspect(&df, Some("1d"), Some("crypto"));
    assert!(num(&rep["extreme_moves"]) >= 1.0 && sampled(&rep));
    assert_eq!((&rep["structural_errors"], &rep["severity"]), (&json!(0), &json!("info")));
    // The same bar with a broken range is an error, not an extreme move.
    let mut bad = df.clone();
    bad.high[k] = bad.low[k] * 0.5;
    let rep = inspect(&bad, Some("1d"), Some("crypto"));
    assert_eq!((&rep["issues"]["ohlc_inconsistent"], &rep["severity"]), (&json!(1), &json!("error")));
    assert!(!sampled(&rep));
}

#[test]
fn test_data_hash_is_deterministic_and_sensitive() {
    let df = make_ohlcv(200, 7);
    let hash = |df: &Frame, symbol, adjustment| data_hash(df, symbol, "1d", Some(adjustment));
    let h = hash(&df, "spy", "total_return");
    assert!(h == hash(&df, "SPY", "total_return") && h.starts_with("sha256:"));
    assert_ne!(h, hash(&df, "SPY", "price_return"));
    let mut changed = df.clone();
    changed.close[100] += 0.01;
    assert_ne!(h, hash(&changed, "SPY", "total_return"));
}

#[test]
fn tolerant_fingerprint_only_ignores_the_noise_of_adjusted_prices() {
    let df = make_ohlcv(3000, 7);
    let print = |df: &Frame, symbol| tolerant_fingerprint(df, symbol, "1d", Some("total_return"));
    let reference = print(&df, "SPY");
    let same = |df: &Frame| same_candles(&reference, &print(df, "SPY"));
    let scale = |df: &mut Frame, i: usize, f: f64| {
        for x in [&mut df.open, &mut df.high, &mut df.low, &mut df.close] {
            x[i] *= f;
        }
    };
    // Each download scales every bar by a slightly different factor.
    let mut rng = Rng::new(3);
    for _ in 0..50 {
        let mut noisy = df.clone();
        (0..df.len()).for_each(|i| scale(&mut noisy, i, 1.0 + (rng.random() - 0.5) * 5e-6));
        assert_ne!(data_hash(&noisy, "SPY", "1d", None), data_hash(&df, "SPY", "1d", None));
        assert!(same(&noisy));
    }
    // Any revision of one candle is seen.
    for i in [0, 1234, 2999] {
        for column in 0..5 {
            let mut revised = df.clone();
            let columns =
                [&mut revised.open, &mut revised.high, &mut revised.low, &mut revised.close, &mut revised.volume];
            columns.into_iter().nth(column).unwrap()[i] *= 1.0001;
            assert!(!same(&revised), "column {column} of bar {i}");
        }
    }
    // A new dividend scales all the bars before it.
    for until in [100, 1500, 3000] {
        let mut paid = df.clone();
        (0..until).for_each(|i| scale(&mut paid, i, 0.999));
        assert!(!same(&paid));
    }
    let mut late = df.clone();
    late.ts[5] += 60;
    assert!(!same(&late) && !same(&df.slice(1, 3000)) && !same(&Frame::default()));
    assert!(!same_candles(&reference, &print(&df, "QQQ")));
    // Snapshots of earlier versions have none.
    assert!(!same_candles(&json!(null), &reference) && !same_candles(&json!(null), &json!(null)));
}

// --------------------------------------------------------------------------------- scanner

#[test]
fn test_last_closed_drops_the_forming_bar() {
    let df = walk(&days("2024-01-01", 5), 7);
    let len = |now: &str| last_closed(df.clone(), DAY, ts(now)).len();
    assert_eq!((len("2024-01-05T12:00:00"), len("2024-01-06")), (4, 5));
}

#[test]
fn test_scanner_matches_the_strategy_on_the_last_closed_bar() {
    let host = TableHost::market();
    let df = host.any.as_ref().unwrap();
    let req = json!({"symbols": ["SPY", "QQQ"], "lookback_bars": 300,
                     "strategies": [{"strategy": "ma_cross", "params": {"fast": 5, "slow": 20}},
                                    {"strategy": "rsi_reversion"}]});
    let end = df.ts[df.len() - 1] + DAY;
    let res = run_scan(&host, &ScanRequest::parse(&req).unwrap(), None, end).unwrap();
    let rows = res["rows"].as_array().unwrap();
    assert_eq!((rows.len(), &res["errors"]), (4, &json!(0)));
    for r in rows {
        let at = df.ts.binary_search(&r["bar_time"].as_i64().unwrap()).unwrap();
        let used = df.slice(at + 1 - r["bars"].as_u64().unwrap() as usize, at + 1);
        let s = find(r["strategy"].as_str().unwrap()).unwrap();
        let sig = s.run(&used, &params(r["params"].clone()), &StrategyCtx::default()).unwrap();
        assert_eq!(r["signal"], classify_signal(&sig, used.len() - 1, Direction::Long));
        assert!(r["ok"] == true && r["signal"] != "short_entry");
        assert!(r["regime"] == "bull" || r["regime"] == "bear");
    }
}

#[test]
fn test_scanner_reports_per_asset_errors_and_cancels() {
    let scan = |host: &TableHost, symbols: Value| {
        let req = json!({"symbols": symbols, "strategies": [{"strategy": "ma_cross"}]});
        run_scan(host, &ScanRequest::parse(&req).unwrap(), None, now())
    };
    let res = scan(&TableHost::default(), json!(["NOPE"])).unwrap();
    assert_eq!((&res["errors"], &res["rows"][0]["ok"]), (&json!(1), &json!(false)));
    assert!(res["rows"][0]["error"].as_str().unwrap().contains("No data for NOPE"));
    let job = Arc::new(Job::new("scan-1", "scanner"));
    job.cancel();
    let ctx = Context { job: Some(job), ..Context::default() };
    let out = ctx.enter(|| scan(&TableHost::market(), json!(["SPY", "QQQ", "IWM"])));
    assert!(matches!(out, Err(Error::Cancelled { .. })));
}

/// A bearish cross is an exit for long-only runs and a short entry when shorts are allowed.
#[test]
fn test_scanner_signal_follows_the_traded_direction() {
    let sig = |entries, exits, short_entries, short_exits| Signals {
        entries: vec![entries],
        exits: vec![exits],
        short_entries: Some(vec![short_entries]),
        short_exits: Some(vec![short_exits]),
        ..Signals::default()
    };
    let bear = sig(false, true, true, false);
    assert_eq!(classify_signal(&bear, 0, Direction::Long), "exit");
    assert_eq!(classify_signal(&bear, 0, Direction::Short), "short_entry");
    assert_eq!(classify_signal(&bear, 0, Direction::Both), "short_entry");
    let bull = sig(true, false, false, true);
    assert_eq!(classify_signal(&bull, 0, Direction::Long), "long_entry");
    assert_eq!(classify_signal(&bull, 0, Direction::Short), "exit");
}

#[test]
fn demo_series_are_complete() {
    for d in &sample::DEMO_SERIES {
        let rep = inspect(&sample::load(d.symbol).unwrap(), Some("1d"), None);
        assert_eq!(rep["structural_errors"], 0, "{}", d.symbol);
    }
    assert!(sample::load("DEMO:NOPE").is_none());
}
