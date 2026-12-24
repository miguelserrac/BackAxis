//! Data integrity inspector for OHLCV series.
//!
//! Structural errors (duplicate or unsorted timestamps, missing or non-positive prices, OHLC
//! inconsistencies) are defects. Extreme moves and calendar gaps are informational: they usually
//! reflect genuine market behaviour and never count as issues.

use serde_json::{json, Map, Value};

use crate::frame::Frame;
use crate::num::py_round;
use crate::timeframe;
use crate::window;

/// Extreme-move threshold, in robust standard deviations of the recent returns.
pub const EXTREME_SIGMA: f64 = 12.0;
/// Bars of history used to measure the recent volatility.
const EXTREME_WINDOW: usize = 50;
const SAMPLES: usize = 5;

/// Calendar days without bars tolerated by markets with weekends and holidays.
fn market_gap_days(tf: &str) -> f64 {
    match tf {
        "1d" => 5.0,
        "1wk" => 15.0,
        _ => 4.0,
    }
}

/// Integrity report. `severity` is `error` with structural errors, `info` with informational
/// findings only, else `ok`.
pub fn inspect(df: &Frame, tf: Option<&str>, asset_class: Option<&str>) -> Value {
    inspect_with(df, tf, asset_class, EXTREME_SIGMA)
}

/// [`inspect`] with another extreme-move threshold.
pub fn inspect_with(df: &Frame, tf: Option<&str>, asset_class: Option<&str>, sigma: f64) -> Value {
    let n = df.len();
    let ts = &df.ts;
    let continuous = asset_class == Some("crypto");
    let [mut dup, mut back, mut missing, mut nonpos, mut bad, mut extreme] = [(); 6].map(|()| vec![false; n]);
    let mut gaps: Vec<i64> = vec![];
    let mut max_gap_days = 0.0;

    if n > 0 {
        let mut seen = std::collections::HashSet::with_capacity(n);
        for i in 0..n {
            dup[i] = !seen.insert(ts[i]);
            back[i] = i > 0 && ts[i] < ts[i - 1];
            let [o, h, l, c, v] = df.row(i);
            let prices = [o, h, l, c];
            missing[i] = prices.iter().any(|x| x.is_nan());
            nonpos[i] = (!missing[i] && prices.iter().any(|x| *x <= 0.0)) || v < 0.0;
            bad[i] = !missing[i] && (h < l || o > h || o < l || c > h || c < l);
        }
        let moves = extreme_moves(df, sigma);
        for i in 0..n {
            extreme[i] = moves[i] && !(missing[i] || nonpos[i] || bad[i]);
        }
    }
    if let Some(bar) = tf.and_then(timeframe::seconds).filter(|_| n > 2) {
        let mut uniq = ts.clone();
        uniq.sort_unstable();
        uniq.dedup();
        let bar = bar as f64;
        let mut limit = bar * 1.5;
        if !continuous {
            limit = limit.max(market_gap_days(tf.unwrap_or("")) * 86_400.0);
        }
        let mut widest = 0.0f64;
        for w in uniq.windows(2) {
            let step = (w[1] - w[0]) as f64;
            widest = widest.max(step);
            if step > limit {
                gaps.push(w[1]);
            }
        }
        max_gap_days = py_round(widest / 86_400.0, 2);
    }

    let count = |m: &[bool]| m.iter().filter(|x| **x).count();
    let sample = |m: &[bool]| -> Vec<i64> { (0..n).filter(|i| m[*i]).take(SAMPLES).map(|i| ts[i]).collect() };
    let masks = [
        ("duplicates", &dup),
        ("unsorted", &back),
        ("missing", &missing),
        ("non_positive", &nonpos),
        ("ohlc_inconsistent", &bad),
    ];
    let issues: Map<String, Value> = masks.iter().map(|(k, m)| (k.to_string(), json!(count(m)))).collect();
    let total: usize = masks.iter().map(|(_, m)| count(m)).sum();
    let mut samples: Map<String, Value> = masks.iter().map(|(k, m)| (k.to_string(), json!(sample(m)))).collect();
    samples.insert("extreme_moves".into(), json!(sample(&extreme)));
    samples.insert("gaps".into(), json!(gaps[..gaps.len().min(SAMPLES)]));
    let moves = count(&extreme);
    let severity = if total > 0 {
        "error"
    } else if moves > 0 || !gaps.is_empty() {
        "info"
    } else {
        "ok"
    };
    json!({
        "rows": n,
        "timeframe": tf,
        "asset_class": asset_class,
        "calendar": if continuous { "24/7" } else { "sessions" },
        "extreme_sigma": sigma,
        "first_ts": ts.iter().min(),
        "last_ts": ts.iter().max(),
        "issues": issues,
        "informational": {"extreme_moves": moves, "gaps": gaps.len()},
        "samples": samples,
        "total": total,
        "structural_errors": total,
        "extreme_moves": moves,
        "gaps": gaps.len(),
        "severity": severity,
        "max_gap_days": max_gap_days,
    })
}

/// Bars whose log return is far outside the recent volatility, measured with a causal rolling
/// median absolute deviation.
fn extreme_moves(df: &Frame, sigma: f64) -> Vec<bool> {
    let n = df.len();
    let mut order: Vec<usize> = (0..n).collect();
    order.sort_by_key(|i| df.ts[*i]);
    let c: Vec<f64> = order.iter().map(|i| df.close[*i]).collect();
    let r: Vec<f64> = (0..n)
        .map(|i| if i > 0 && c[i].is_finite() && c[i] > 0.0 { (c[i] / c[i - 1]).ln() } else { f64::NAN })
        .collect();
    let min_periods = 10.max(EXTREME_WINDOW / 3);
    let median = |v: &[f64]| window::shift(&window::median(v, EXTREME_WINDOW, min_periods), 1);
    let med = median(&r);
    let dev: Vec<f64> = r.iter().zip(&med).map(|(a, b)| (a - b).abs()).collect();
    let mad = median(&dev);
    let mut out = vec![false; n];
    for i in 0..n {
        let scale = 1.4826 * mad[i];
        // A floor on the move keeps near-constant series (stablecoins, pegged FX) quiet.
        out[order[i]] = scale > 0.0 && dev[i] / scale > sigma && dev[i] > 0.002;
    }
    out
}

/// The few fields shown next to a backtest result.
pub fn compact(report: &Value) -> Value {
    let issues: Map<String, Value> = report["issues"]
        .as_object()
        .into_iter()
        .flatten()
        .filter(|(_, v)| **v != 0)
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    json!({
        "severity": report["severity"],
        "total": report["total"],
        "structural_errors": report["structural_errors"],
        "issues": issues,
        "extreme_moves": report["extreme_moves"],
        "gaps": report["gaps"],
        "rows": report["rows"],
        "calendar": report["calendar"],
        "max_gap_days": report["max_gap_days"],
    })
}
