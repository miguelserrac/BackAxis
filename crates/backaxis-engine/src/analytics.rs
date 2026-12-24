//! Tearsheet analytics: monthly returns, trade breakdowns, rolling statistics, IS/OOS split.

use serde_json::{json, Map, Value};

use crate::calendar;
use crate::engine::{Simulation, Trade};
use crate::error::{Error, Result};
use crate::frame::Frame;
use crate::indicators as ind;
use crate::metrics::{self, Metrics};
use crate::num::{json_num, mean, percentile, py_round, py_round_int, py_sum};
use crate::window;

fn clean(values: &[f64]) -> Value {
    values.iter().map(|v| json_num(py_round(*v, 6))).collect()
}

/// Return of each period (`key` identifies it) against the previous one; the first against the
/// first value of the curve.
fn period_returns(ts: &[i64], equity: &[f64], key: fn(i64) -> i64) -> Vec<(i64, f64)> {
    let mut ends: Vec<(i64, f64)> = Vec::new();
    for (t, e) in ts.iter().zip(equity).filter(|(_, e)| !e.is_nan()) {
        let k = key(*t);
        match ends.last_mut() {
            Some(last) if last.0 == k => last.1 = *e,
            _ => ends.push((k, *e)),
        }
    }
    let mut prev = equity.first().copied().unwrap_or(f64::NAN);
    ends.into_iter()
        .map(|(k, e)| {
            let r = e / prev - 1.0;
            prev = e;
            (k, r)
        })
        .collect()
}

pub fn monthly_returns(ts: &[i64], equity: &[f64]) -> Value {
    let pct = |r: f64| json_num(py_round(r * 100.0, 4));
    let months = period_returns(ts, equity, calendar::month);
    let years = period_returns(ts, equity, |t| calendar::month(t).div_euclid(12));
    years
        .into_iter()
        .map(|(year, total)| {
            let mut row = vec![Value::Null; 12];
            for (m, r) in months.iter().filter(|(m, _)| m.div_euclid(12) == year) {
                row[m.rem_euclid(12) as usize] = pct(*r);
            }
            json!({"year": year, "months": row, "total": pct(total)})
        })
        .collect()
}

fn group_stats(trades: &[Trade], key: impl Fn(&Trade) -> Option<String>) -> Value {
    let mut groups: Vec<(String, Vec<&Trade>)> = Vec::new();
    for t in trades {
        let Some(k) = key(t) else { continue };
        match groups.iter_mut().find(|g| g.0 == k) {
            Some(g) => g.1.push(t),
            None => groups.push((k, vec![t])),
        }
    }
    let stats = |ts: Vec<&Trade>| {
        let rets: Vec<f64> = ts.iter().map(|t| t.return_pct * 100.0).collect();
        json!({
            "trades": ts.len(),
            "win_rate_pct": 100.0 * ts.iter().filter(|t| t.pnl > 0.0).count() as f64 / ts.len() as f64,
            "avg_return_pct": json_num(mean(&rets)),
            "pnl": json_num(py_sum(ts.iter().map(|t| t.pnl))),
        })
    };
    Value::Object(groups.into_iter().map(|(k, ts)| (k, stats(ts))).collect::<Map<_, _>>())
}

pub fn breakdowns(trades: &[Trade], df: &Frame, intraday: bool) -> Value {
    let atr = ind::atr(&df.high, &df.low, &df.close, 14);
    let atr_pct: Vec<f64> = atr.iter().zip(&df.close).map(|(a, c)| a / c).collect();
    let valid: Vec<f64> = atr_pct.iter().copied().filter(|x| !x.is_nan()).collect();
    let (q1, q2) = (percentile(&valid, 33.3), percentile(&valid, 66.7));
    let regime = |t: &Trade| {
        let v = atr_pct.get(t.signal_index).copied().filter(|v| !v.is_nan())?;
        Some(
            if v <= q1 {
                "low"
            } else if v <= q2 {
                "mid"
            } else {
                "high"
            }
            .to_string(),
        )
    };
    json!({
        "weekday": group_stats(trades, |t| Some(calendar::weekday(t.entry_time).to_string())),
        "hour": if intraday { group_stats(trades, |t| Some(calendar::hour(t.entry_time).to_string())) } else { json!({}) },
        "regime": group_stats(trades, regime),
        "direction": group_stats(trades, |t| Some(if t.direction == 1 { "long" } else { "short" }.to_string())),
        "regime_thresholds_pct": [json_num(q1 * 100.0), json_num(q2 * 100.0)],
    })
}

/// Rolling Sharpe, beta and correlation against a benchmark with the same bars.
pub fn rolling(equity: &[f64], bench_close: &[f64], n: usize, ppy: f64) -> Value {
    let r = window::pct_change(equity);
    let mut b = bench_close.to_vec();
    window::ffill(&mut b);
    let b = window::pct_change(&b);
    let ratio = |a: Vec<f64>, d: Vec<f64>, k: f64| -> Vec<f64> {
        a.iter().zip(d).map(|(x, y)| if y == 0.0 { f64::NAN } else { x / y * k }).collect()
    };
    let sharpe = ratio(window::mean(&r, n), window::std(&r, n, 1), ppy.sqrt());
    let beta = ratio(window::cov(&r, &b, n), window::var(&b, n, 1), 1.0);
    let corr = window::corr(&r, &b, n);
    json!({"window": n, "sharpe": clean(&sharpe), "beta": clean(&beta), "correlation": clean(&corr)})
}

/// First out-of-sample bar, or `None` when there is no split or a segment is under 20 bars.
pub fn split_index(ts: &[i64], mode: &str, ratio: f64, date: Option<&str>) -> Result<Option<usize>> {
    let n = ts.len();
    let cut = match (mode, date.filter(|d| !d.is_empty())) {
        ("ratio", _) => py_round_int(n as f64 * (1.0 - ratio)) as usize,
        ("date", Some(d)) => {
            let at = calendar::parse_iso_micros(d)
                .ok_or_else(|| Error::Value(format!("Unknown datetime string format, unable to parse: {d}")))?;
            ts.partition_point(|t| t * 1_000_000 < at)
        }
        _ => return Ok(None),
    };
    Ok((cut >= 20 && cut + 20 <= n).then_some(cut))
}

pub struct Split {
    pub cut: usize,
    pub time: i64,
    pub is: Metrics,
    pub oos: Metrics,
}

impl Split {
    pub fn to_json(&self) -> Value {
        json!({"index": self.cut, "time": self.time, "is": self.is, "oos": self.oos})
    }
}

/// Metrics of both segments; each one starts from its own first equity value.
pub fn split_metrics(ts: &[i64], sim: &Simulation, cut: usize, initial: f64, ppy: f64) -> Split {
    let segment = |a: usize, b: usize, start: f64, trades: Vec<&Trade>| {
        let bench = &sim.benchmark[a..b];
        let k = start / bench[0];
        metrics::compute(&metrics::Input {
            ts: &ts[a..b],
            equity: &sim.equity[a..b],
            benchmark: &bench.iter().map(|x| x * k).collect::<Vec<_>>(),
            trades: &trades,
            initial_capital: sim.equity[a],
            position: Some(&sim.position[a..b]),
            ppy: Some(ppy),
        })
    };
    let (before, after): (Vec<&Trade>, Vec<&Trade>) = sim.trades.iter().partition(|t| t.entry_index < cut);
    Split {
        cut,
        time: ts[cut],
        is: segment(0, cut, initial, before),
        oos: segment(cut - 1, ts.len(), sim.equity[cut - 1], after),
    }
}
