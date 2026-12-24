//! Monte Carlo resampling of the trades or returns of a backtest.

use std::hash::{BuildHasher, Hasher};
use std::time::Instant;

use serde_json::{json, Map, Value};

use crate::backtest::run_backtest;
use crate::error::{Error, Result};
use crate::host::Host;
use crate::i18n::num;
use crate::logbook::RunLog;
use crate::num::{histogram, linspace, mean, percentile, percentile_sorted, rounded};
use crate::rng::Rng;
use crate::schemas::MonteCarloRequest;
use crate::{jobs, tr};

/// Paths generated between cancellation checks.
const BATCH: usize = 100;
/// Bars of each resampled block of returns, which keeps their short-term autocorrelation.
const BLOCK: usize = 5;
const FAN: [f64; 5] = [5.0, 25.0, 50.0, 75.0, 95.0];

fn random_seed() -> u32 {
    let noise = std::collections::hash_map::RandomState::new().build_hasher().finish();
    (noise % (i32::MAX as u64)) as u32
}

/// Per-trade returns on the account equity at entry, so resampled paths compound correctly.
fn trade_returns(result: &Value, initial: f64) -> Vec<f64> {
    let num = |v: &Value| v.as_f64().unwrap_or(f64::NAN);
    result["trades"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|t| {
            let base = t["equity_at_entry"].as_f64().filter(|x| *x != 0.0).unwrap_or(initial);
            num(&t["pnl"]) / base.max(1e-9)
        })
        .collect()
}

fn bar_returns(result: &Value) -> Vec<f64> {
    let eq: Vec<f64> =
        result["equity"].as_array().into_iter().flatten().map(|v| v.as_f64().unwrap_or(f64::NAN)).collect();
    eq.windows(2).map(|w| w[1] / w[0] - 1.0).filter(|r| r.is_finite()).collect()
}

pub fn monte_carlo(host: &dyn Host, req: &MonteCarloRequest) -> Result<Value> {
    let log = RunLog::default();
    let t0 = Instant::now();
    jobs::set_total(req.iterations + 1);
    let res = run_backtest(host, &req.base)?;
    jobs::progress(1, None);
    jobs::checkpoint()?;
    let seed = req.seed.unwrap_or_else(random_seed);
    let mut rng = Rng::new(u128::from(seed));
    let init = req.base.initial_capital;
    let by_bars = req.method == "returns_bootstrap";
    let source = if by_bars { bar_returns(&res) } else { trade_returns(&res, init) };
    let n = source.len();
    if by_bars && n < 20 {
        return Err(Error::Value(tr!("Not enough data for Monte Carlo")));
    }
    if !by_bars && n < 5 {
        return Err(Error::Value(tr!("Monte Carlo needs at least 5 trades")));
    }
    let mut draw = || -> Vec<f64> {
        match req.method.as_str() {
            "returns_bootstrap" => {
                let starts = (0..n.div_ceil(BLOCK)).map(|_| rng.integer((n - BLOCK + 1) as u64) as usize);
                starts.flat_map(|s| s..s + BLOCK).take(n).map(|i| source[i]).collect()
            }
            "trades_shuffle" => rng.permutation(&source),
            _ => (0..n).map(|_| source[rng.integer(n as u64) as usize]).collect(),
        }
    };

    // Only the plotted steps of each path are kept.
    let steps = n + 1;
    let mut keep: Vec<usize> = linspace(0.0, (steps - 1) as f64, steps.min(240)).iter().map(|x| *x as usize).collect();
    keep.dedup();
    let mut columns = vec![Vec::with_capacity(req.iterations); keep.len()];
    let mut finals = Vec::with_capacity(req.iterations);
    let mut drawdowns = Vec::with_capacity(req.iterations);
    for i in 0..req.iterations {
        if i % BATCH == 0 {
            jobs::checkpoint()?;
        }
        let mut path = Vec::with_capacity(steps);
        path.push(init);
        let mut growth = 1.0;
        let (mut peak, mut worst) = (init, 0.0f64);
        for r in draw() {
            growth *= 1.0 + r.max(-0.999);
            let v = init * growth;
            peak = peak.max(v);
            worst = worst.min(v / peak - 1.0);
            path.push(v);
        }
        for (col, k) in columns.iter_mut().zip(&keep) {
            col.push(path[*k]);
        }
        finals.push(path[steps - 1] / init - 1.0);
        drawdowns.push(worst);
        if (i + 1) % BATCH == 0 || i + 1 == req.iterations {
            jobs::progress(i % BATCH + 1, None);
        }
    }

    let mut fan = [(); 5].map(|()| Vec::with_capacity(keep.len()));
    for col in &mut columns {
        col.sort_by(f64::total_cmp);
        for (row, q) in fan.iter_mut().zip(FAN) {
            row.push(percentile_sorted(col, q));
        }
    }
    let fan: Map<String, Value> = FAN.iter().zip(&fan).map(|(q, row)| (format!("p{q}"), rounded(row, 2))).collect();
    let hist = |v: &[f64]| -> Value {
        let (counts, edges) = histogram(&v.iter().map(|x| x * 100.0).collect::<Vec<_>>(), 30);
        counts.iter().enumerate().map(|(i, n)| json!({"x0": edges[i], "x1": edges[i + 1], "n": n})).collect()
    };
    let share =
        |v: &[f64], f: &dyn Fn(f64) -> bool| v.iter().filter(|x| f(**x)).count() as f64 / v.len() as f64 * 100.0;
    let pct = |v: &[f64], q: f64| percentile(v, q) * 100.0;
    let ruin = -req.ruin_threshold_pct / 100.0;
    let prob_ruin = share(&drawdowns, &|x| x <= ruin);
    let mut reproducibility = res["reproducibility"].clone();
    reproducibility["seed"] = json!(seed);
    log.success(tr!(
        "Monte Carlo: {n} paths · P(drawdown ≤ -{thr}%) = {p}%",
        n = req.iterations,
        thr = num(req.ruin_threshold_pct, 0),
        p = num(prob_ruin, 1)
    ));
    Ok(json!({
        "method": req.method,
        "iterations": req.iterations,
        "seed": seed,
        "reproducibility": reproducibility,
        "unit": if by_bars { "bars" } else { "trades" },
        "steps": keep,
        "fan": fan,
        "final_return": {
            "p5": pct(&finals, 5.0), "p50": pct(&finals, 50.0), "p95": pct(&finals, 95.0),
            "mean": mean(&finals) * 100.0, "hist": hist(&finals),
        },
        "max_drawdown": {
            "p5": pct(&drawdowns, 5.0), "p50": pct(&drawdowns, 50.0), "p95": pct(&drawdowns, 95.0),
            "hist": hist(&drawdowns),
        },
        "prob_loss_pct": share(&finals, &|x| x < 0.0),
        "prob_ruin_pct": prob_ruin,
        "prob_final_below_pct": share(&finals, &|x| x <= ruin),
        "ruin_threshold_pct": req.ruin_threshold_pct,
        "original": {
            "return_pct": res["metrics"]["total_return_pct"],
            "max_drawdown_pct": res["metrics"]["max_drawdown_pct"],
        },
        "elapsed_ms": t0.elapsed().as_secs_f64() * 1000.0,
        "log": log.entries(),
    }))
}
