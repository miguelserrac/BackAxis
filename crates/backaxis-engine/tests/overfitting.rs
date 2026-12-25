//! Statistics that tell skill from luck in a parameter search.

#[path = "common/synth.rs"]
#[macro_use]
mod synth;

use backaxis_engine::optimizer::run_optimization;
use backaxis_engine::overfitting::{deflate, deflated_sharpe, normal_cdf, normal_quantile, ReturnStats};
use backaxis_engine::schemas::{OptimizeRequest, Request};
use serde_json::{json, Value};
use synth::*;

/// Optimization of a moving average cross on synthetic data.
fn optimize(extra: Value, fast: [i64; 3], slow: Option<[i64; 3]>) -> Value {
    let axis =
        |key: &str, [start, stop, step]: [i64; 3]| json!({"key": key, "start": start, "stop": stop, "step": step});
    let mut base = json!({
        "symbol": "AAPL", "strategy": "ma_cross", "params": {"fast": 10, "slow": 60},
        "start": "2015-01-01", "end": "2020-12-31",
    });
    base.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
    let req = json!({"base": base, "x": axis("fast", fast), "y": slow.map(|s| axis("slow", s)), "metric": "sharpe"});
    run_optimization(&TableHost::market(), &OptimizeRequest::parse(&req).unwrap(), Some(2)).unwrap()
}

fn stats(sharpe: f64, bars: usize, skewness: f64, kurtosis: f64) -> ReturnStats {
    ReturnStats { bars, sharpe: Some(sharpe), skewness, kurtosis }
}

#[test]
fn normal_distribution_matches_reference_values() {
    // Reference values from the `statistics` module of Python.
    for (x, p) in [
        (0.0, 0.5),
        (1.0, 0.841_344_746_068_542_9),
        (-1.96, 0.024_997_895_148_220_435),
        (3.0, 0.998_650_101_968_369_9),
        (-8.0, 6.220_960_574_271_785e-16),
    ] {
        assert!((normal_cdf(x) - p).abs() < 1e-12, "{x}: {}", normal_cdf(x));
    }
    approx!(normal_quantile(0.95), 1.644_853_626_951_472_7);
    approx!(normal_quantile(0.001), -3.090_232_306_167_813);
    for i in 1..1000 {
        let p = f64::from(i) / 1000.0;
        assert!((normal_cdf(normal_quantile(p)) - p).abs() < 1e-12, "{p}");
    }
    assert!(normal_quantile(1.0).is_infinite() && normal_quantile(1.5).is_nan());
}

#[test]
fn deflated_sharpe_matches_the_reference_case() {
    let year = 252f64;
    let best = stats(1.5 / year.sqrt(), 1000, -0.5, 3.0 + 3.0);
    let d = deflated_sharpe(&best, 100, 0.25 / year).unwrap();
    assert!((d.expected_max * year.sqrt() - 1.2653).abs() < 5e-5, "{}", d.expected_max * year.sqrt());
    assert!((d.probability - 0.6752).abs() < 5e-5, "{}", d.probability);
    // With exactly the minimum track record the confidence reaches 95 %.
    let bars = d.min_bars.unwrap() as usize;
    let at = |n| deflated_sharpe(&ReturnStats { bars: n, ..best.clone() }, 100, 0.25 / year).unwrap().probability;
    assert!(at(bars) >= 0.95 && at(bars - 1) < 0.95);
    let v = d.to_json(year);
    approx!(v["sharpe"].as_f64().unwrap(), 1.5);
    approx!(v["min_track_record_years"].as_f64().unwrap(), bars as f64 / year);
}

#[test]
fn deflated_sharpe_is_undefined_without_enough_evidence() {
    let best = stats(0.1, 500, 0.0, 3.0);
    assert!(deflate(&best, &[0.1]).is_none(), "one trial");
    assert!(deflate(&stats(0.1, 29, 0.0, 3.0), &[0.0, 0.1]).is_none(), "29 returns");
    assert!(deflate(&stats(0.1, 30, 0.0, 3.0), &[0.0, 0.1]).is_some());
    assert!(deflate(&ReturnStats { sharpe: None, ..best.clone() }, &[0.0, 0.1]).is_none(), "no Sharpe");
    assert!(deflate(&stats(0.1, 500, f64::NAN, f64::NAN), &[0.0, 0.1]).is_none(), "not finite");
    assert!(deflate(&stats(2.0, 500, 5.0, 3.0), &[0.0, 0.1]).is_none(), "negative variance of the estimator");
    // A Sharpe ratio that is not above the luck of the search never gets there.
    let unlucky = deflate(&stats(0.01, 500, 0.0, 3.0), &[-0.3, 0.0, 0.3]).unwrap();
    assert!(unlucky.probability < 0.5 && unlucky.min_bars.is_none());
    assert_eq!(unlucky.to_json(252.0)["min_track_record_bars"], Value::Null);
}

#[test]
fn more_trials_deflate_more() {
    let p = |n| deflated_sharpe(&stats(0.1, 1000, 0.0, 3.0), n, 0.001).unwrap().probability;
    assert!(p(2) > p(10) && p(10) > p(1000));
}

#[test]
fn optimization_reports_the_deflated_sharpe_of_its_best_cell() {
    let out = optimize(json!({}), [5, 25, 5], Some([30, 80, 10]));
    let d = &out["dsr"];
    let sharpes = out["cells"].as_array().unwrap().iter().filter(|c| c["metrics"]["sharpe"].is_number()).count();
    assert_eq!(d["trials"], json!(sharpes));
    assert_eq!(d["bars"], json!(out["bars"].as_u64().unwrap() - 1));
    approx!(d["sharpe"].as_f64().unwrap(), out["best"]["metrics"]["sharpe"].as_f64().unwrap());
    let p = d["probability"].as_f64().unwrap();
    assert!((0.0..=1.0).contains(&p));
    assert_eq!(optimize(json!({}), [5, 5, 5], None)["dsr"], Value::Null, "a single combination");
}

#[test]
fn deflated_sharpe_only_uses_in_sample_bars() {
    let out = optimize(json!({"oos_mode": "ratio", "oos_ratio": 0.3}), [5, 25, 5], None);
    let cut = out["split"]["index"].as_u64().unwrap();
    assert_eq!(out["dsr"]["bars"], json!(cut - 1));
    approx!(out["dsr"]["sharpe"].as_f64().unwrap(), out["best"]["metrics"]["sharpe"].as_f64().unwrap());
}
