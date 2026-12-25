//! Statistics that tell skill from luck in a parameter search.

#[path = "common/synth.rs"]
#[macro_use]
mod synth;

use backaxis_engine::context::Context;
use backaxis_engine::jobs::JobManager;
use backaxis_engine::metrics;
use backaxis_engine::optimizer::run_optimization;
use backaxis_engine::overfitting::{deflate, deflated_sharpe, normal_cdf, normal_quantile, pbo, Block, ReturnStats};
use backaxis_engine::rng::Rng;
use backaxis_engine::schemas::{OptimizeRequest, Request};
use backaxis_engine::Error;
use serde_json::{json, Value};
use std::time::{Duration, Instant};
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
    ReturnStats { bars, sharpe: Some(sharpe), skewness, kurtosis, blocks: [Block::default(); 16] }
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

// ------------------------------------------------------ probability of backtest overfitting

fn noise(rng: &mut Rng, n: usize) -> Vec<f64> {
    (0..n).map(|_| 0.02 * (rng.random() - 0.5)).collect()
}

fn of_returns(returns: &[f64]) -> ReturnStats {
    let mut equity = vec![1.0];
    equity.extend(returns.iter().scan(1.0, |e, r| {
        *e *= 1.0 + r;
        Some(*e)
    }));
    ReturnStats::of(&equity)
}

fn pbo_of(matrix: &[Vec<f64>], workers: usize) -> Option<(f64, f64)> {
    let cells: Vec<ReturnStats> = matrix.iter().map(|r| of_returns(r)).collect();
    let p = pbo(&cells.iter().collect::<Vec<_>>(), matrix[0].len(), workers).unwrap()?;
    Some((p.probability, p.loss_probability))
}

/// The definition, step by step, on the returns themselves.
fn direct_pbo(matrix: &[Vec<f64>]) -> (f64, f64) {
    let size = matrix[0].len() / 16;
    let skip = matrix[0].len() - 16 * size;
    let (mut partitions, mut overfit, mut losses) = (0.0, 0.0, 0.0);
    for mask in 0u32..1 << 16 {
        if mask.count_ones() != 8 {
            continue;
        }
        let sharpes = |inside: bool| -> Vec<f64> {
            let half = |r: &Vec<f64>| -> Vec<f64> {
                let chosen = r[skip..].iter().enumerate().filter(|(i, _)| (mask >> (i / size) & 1 == 1) == inside);
                chosen.map(|x| *x.1).collect()
            };
            matrix.iter().map(|r| metrics::sharpe(&half(r), 1.0).unwrap_or(0.0)).collect()
        };
        let (is, oos) = (sharpes(true), sharpes(false));
        let top = is.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        let chosen = oos[is.iter().position(|x| *x == top).unwrap()];
        let mut sorted = oos.clone();
        sorted.sort_by(f64::total_cmp);
        let ranks: Vec<f64> = (1..=sorted.len()).filter(|r| sorted[r - 1] == chosen).map(|r| r as f64).collect();
        let rank = ranks.iter().sum::<f64>() / ranks.len() as f64;
        let w = rank / (matrix.len() as f64 + 1.0);
        partitions += 1.0;
        overfit += f64::from(u8::from((w / (1.0 - w)).ln() <= 0.0));
        losses += f64::from(u8::from(chosen < 0.0));
    }
    assert_eq!(partitions, 12_870.0);
    (overfit / partitions, losses / partitions)
}

#[test]
fn pbo_is_zero_when_one_combination_is_always_better() {
    let base = noise(&mut Rng::new(3), 800);
    let matrix: Vec<Vec<f64>> = (0..12).map(|k| base.iter().map(|r| r + 0.0005 * f64::from(k)).collect()).collect();
    assert_eq!(pbo_of(&matrix, 2).unwrap().0, 0.0);
}

#[test]
fn pbo_matches_a_direct_implementation() {
    let mut rng = Rng::new(11);
    // 170 returns: the 10 oldest are left out.
    let mut matrix: Vec<Vec<f64>> = (0..9).map(|_| noise(&mut rng, 170)).collect();
    matrix[2].iter_mut().for_each(|r| *r += 0.001);
    // Ties, a combination that never trades and one that only trades in the last half.
    matrix.push(matrix[2].clone());
    matrix.push(vec![0.0; 170]);
    matrix.push((0..170).map(|i| if i < 90 { 0.0 } else { matrix[0][i] }).collect());
    let expected = direct_pbo(&matrix);
    assert!(expected.0 > 0.0 && expected.0 < 1.0 && expected.1 > 0.0, "{expected:?}");
    for workers in [1, 3] {
        assert_eq!(pbo_of(&matrix, workers).unwrap(), expected);
    }
}

#[test]
fn pbo_of_noise_is_high() {
    let mut rng = Rng::new(5);
    let matrix: Vec<Vec<f64>> = (0..40).map(|_| noise(&mut rng, 640)).collect();
    let (probability, _) = pbo_of(&matrix, 2).unwrap();
    assert!((0.25..=0.8).contains(&probability), "{probability}");
}

#[test]
fn pbo_needs_ten_combinations_and_160_returns() {
    let mut rng = Rng::new(1);
    let mut matrix = |n: usize, bars: usize| -> Vec<Vec<f64>> { (0..n).map(|_| noise(&mut rng, bars)).collect() };
    assert!(pbo_of(&matrix(9, 400), 1).is_none());
    assert!(pbo_of(&matrix(10, 159), 1).is_none());
    assert!(pbo_of(&matrix(10, 160), 1).is_some());
}

#[test]
fn pbo_reports_its_own_progress_and_stops_when_cancelled() {
    let mut rng = Rng::new(2);
    let cells: Vec<ReturnStats> = (0..400).map(|_| of_returns(&noise(&mut rng, 320))).collect();
    let cells: Vec<&ReturnStats> = cells.iter().collect();
    let jobs = JobManager::default();
    let job = jobs.create("optimize", "a");
    job.set_total(400);
    job.advance(400, None);
    let run = || Context { job: Some(job.clone()), ..Context::default() }.enter(|| pbo(&cells, 320, 1));
    std::thread::scope(|s| {
        let work = s.spawn(run);
        let limit = Instant::now() + Duration::from_secs(10);
        loop {
            let j = job.to_json();
            if j["message"] == "pbo" && j["done"].as_i64().unwrap() > 0 {
                assert!(j["total"].as_i64().unwrap() < 100 && j["progress_pct"].as_f64().unwrap() <= 100.0, "{j}");
                break;
            }
            assert!(Instant::now() < limit && !work.is_finished(), "no progress seen: {j}");
            std::thread::yield_now();
        }
        job.cancel();
        assert!(matches!(work.join().unwrap(), Err(Error::Cancelled { .. })));
    });
    // The progress of the grid is back.
    let j = job.to_json();
    assert_eq!((&j["done"], &j["total"], &j["message"]), (&json!(400), &json!(400), &json!("")));
}

#[test]
fn optimization_reports_pbo() {
    let out = optimize(json!({}), [5, 25, 5], Some([30, 80, 10]));
    let p = &out["pbo"];
    assert_eq!((&p["combinations"], &p["partitions"]), (&json!(30), &json!(12_870)));
    assert_eq!(p["bars"], json!((out["bars"].as_u64().unwrap() - 1) / 16 * 16));
    let share = |k: &str| (0.0..=1.0).contains(&p[k].as_f64().unwrap());
    assert!(share("probability") && share("loss_probability"));
    assert_eq!(optimize(json!({}), [5, 25, 5], None)["pbo"], Value::Null, "five combinations");
    // Twelve combinations, but the fast average is only shorter than the slow one in six.
    let narrow = optimize(json!({}), [10, 40, 10], Some([20, 40, 10]));
    assert_eq!((&narrow["combinations"], &narrow["pbo"]), (&json!(12), &Value::Null));
}

#[test]
fn pbo_only_uses_in_sample_bars() {
    let out = optimize(json!({"oos_mode": "ratio", "oos_ratio": 0.3}), [5, 25, 5], Some([30, 80, 10]));
    let cut = out["split"]["index"].as_u64().unwrap();
    assert_eq!(out["pbo"]["bars"], json!((cut - 1) / 16 * 16));
}
