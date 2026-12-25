//! Compact answers for MCP clients: rounded figures and summaries, never thousands of candles.

use backaxis_engine::num::{median, py_round};
use backaxis_engine::validate::Object;
use chrono::DateTime;
use serde_json::{json, Map, Value};

pub const METRICS: [&str; 14] = [
    "total_return_pct",
    "cagr_pct",
    "benchmark_return_pct",
    "alpha_pct",
    "max_drawdown_pct",
    "volatility_pct",
    "sharpe",
    "sortino",
    "calmar",
    "profit_factor",
    "win_rate_pct",
    "total_trades",
    "expectancy_r",
    "exposure_pct",
];

/// Rounds every number with decimals. Very small ones keep three significant digits.
pub fn compact(v: Value, digits: usize) -> Value {
    match v {
        Value::Number(n) if n.is_f64() => {
            let x = n.as_f64().unwrap_or_default();
            if x != 0.0 && x.abs() < 10f64.powi(-(digits as i32)) {
                json!(format!("{x:.2e}").parse::<f64>().unwrap_or(x))
            } else {
                json!(py_round(x, digits))
            }
        }
        Value::Array(a) => a.into_iter().map(|v| compact(v, digits)).collect(),
        Value::Object(m) => m.into_iter().map(|(k, v)| (k, compact(v, digits))).collect(),
        other => other,
    }
}

/// Date of a UTC time, with the hour when it is not midnight.
pub fn iso(ts: &Value) -> Value {
    let ts = ts.as_i64().or_else(|| ts.as_f64().map(|x| x as i64));
    let Some(t) = ts.and_then(|ts| DateTime::from_timestamp(ts, 0)) else {
        return Value::Null;
    };
    let midnight = t.format("%H:%M").to_string() == "00:00";
    json!(t.format(if midnight { "%Y-%m-%d" } else { "%Y-%m-%dT%H:%MZ" }).to_string())
}

/// The given keys of an object, those it has.
pub fn pick(v: &Value, keys: &[&str]) -> Object {
    keys.iter().filter_map(|k| Some((k.to_string(), v.get(k)?.clone()))).collect()
}

/// Messages of the warnings of a run log.
pub fn warnings(log: &Value) -> Vec<Value> {
    rows(log).iter().filter(|e| e["level"] == "warn").map(|e| e["msg"].clone()).collect()
}

pub fn rows(v: &Value) -> &[Value] {
    v.as_array().map_or(&[], Vec::as_slice)
}

fn number(v: &Value) -> f64 {
    v.as_f64().unwrap_or(f64::NAN)
}

/// Explanation of the code of a validation warning.
pub fn explain(code: &str) -> &str {
    match code {
        "few_trades" => "Fewer than 30 trades: metrics are statistically weak.",
        "no_oos" => "No out-of-sample split: results are in-sample only (set oos_ratio to validate).",
        "zero_costs" => "Commission, slippage and spread are all zero: results are optimistic.",
        "short_history" => "Fewer than 250 bars of history.",
        "params_vs_trades" => "Few trades per strategy parameter: high risk of overfitting.",
        "too_good" => "Sharpe above 3 with fewer than 100 trades: likely overfitted or a data artefact.",
        other => other,
    }
}

/// Compact parameter spec: key, type, default, and range or options.
pub fn describe_param(p: &Value) -> Value {
    let limits: &[&str] = if p["type"] == "choice" { &["options"] } else { &["min", "max", "step"] };
    let mut out = pick(p, &["key", "type", "default"]);
    out.extend(pick(p, limits));
    out.extend(pick(p, &["help"]).into_iter().filter(|(_, v)| *v != ""));
    out.retain(|_, v| !v.is_null());
    out.into()
}

pub fn trade_row(t: &Value) -> Value {
    json!({
        "id": t["id"],
        "side": if t["direction"] == 1 { "long" } else { "short" },
        "entry": iso(&t["entry_time"]),
        "exit": iso(&t["exit_time"]),
        "entry_price": t["entry_price"],
        "exit_price": t["exit_price"],
        "size": t["shares"],
        "pnl": t["pnl"],
        "return_pct": t["return_pct"],
        "r": t["r_multiple"],
        "bars": t["bars_held"],
        "exit_reason": t["exit_reason"],
        "mae_pct": t["mae_pct"],
        "mfe_pct": t["mfe_pct"],
    })
}

pub fn trade_summary(trades: &[Value]) -> Value {
    if trades.is_empty() {
        return json!({"total": 0});
    }
    let column = |key: &str| trades.iter().map(|t| number(&t[key])).collect::<Vec<f64>>();
    let mean = |v: &[f64]| backaxis_engine::num::mean(v);
    let count = |f: &dyn Fn(&Value) -> bool| trades.iter().filter(|t| f(t)).count();
    let returns = column("return_pct");
    // The first one of several equal trades.
    let extreme = |better: fn(f64, f64) -> bool| {
        (1..returns.len()).fold(0, |best, i| if better(returns[i], returns[best]) { i } else { best })
    };
    let wins = count(&|t| number(&t["pnl"]) > 0.0);
    let mut reasons: Vec<(&str, usize)> = Vec::new();
    for reason in trades.iter().filter_map(|t| t["exit_reason"].as_str()) {
        match reasons.iter_mut().find(|r| r.0 == reason) {
            Some(r) => r.1 += 1,
            None => reasons.push((reason, 1)),
        }
    }
    reasons.sort_by_key(|r| std::cmp::Reverse(r.1));
    json!({
        "total": trades.len(),
        "wins": wins,
        "losses": trades.len() - wins,
        "long": count(&|t| t["direction"] == 1),
        "short": count(&|t| t["direction"] == -1),
        "avg_return_pct": mean(&returns),
        "median_return_pct": median(&returns),
        "avg_bars_held": mean(&column("bars_held")),
        "best": trade_row(&trades[extreme(|a, b| a > b)]),
        "worst": trade_row(&trades[extreme(|a, b| a < b)]),
        "exit_reasons": reasons.into_iter().map(|(k, n)| (k.to_string(), json!(n))).collect::<Map<_, _>>(),
        "last_trades": trades[trades.len().saturating_sub(5)..].iter().map(trade_row).collect::<Vec<_>>(),
    })
}

/// Signs of overfitting in a grid search. `valid` holds its valid cells, best first.
pub fn optimization_warnings(valid: &[&Value], metric: &str, result: &Value) -> Vec<String> {
    let Some(best) = valid.first() else {
        return vec!["No valid parameter combination (check parameter constraints such as fast < slow).".into()];
    };
    let mut out = Vec::new();
    let trades = best["metrics"]["total_trades"].as_i64().unwrap_or(0);
    if trades < 30 {
        out.push(format!("Best combination has only {trades} trades: the ranking is statistically weak."));
    }
    if valid.len() < 10 {
        out.push("Fewer than 10 valid combinations: the search space is too small to judge robustness.".into());
    }
    let values: Vec<f64> = valid.iter().map(|c| number(&c["metrics"][metric])).collect();
    let top = values[0];
    if values.len() >= 10 && top > 0.0 {
        let middle = median(&values);
        if middle <= 0.0 || top > 3.0 * middle {
            out.push(
                "Isolated peak: the best value is far above the median of the grid \
                 (plateau weak, overfitting risk)."
                    .into(),
            );
        }
    }
    if let Some(oos) = best.get("oos") {
        if oos[metric].as_f64().is_none_or(|v| top > 0.0 && (v <= 0.0 || v < 0.5 * top)) {
            out.push(
                "Out-of-sample result of the best combination is less than half the in-sample value \
                 (overfitting risk)."
                    .into(),
            );
        }
    } else {
        out.push("Ranking used the full period without an out-of-sample check.".into());
    }
    if let Some(p) = result["dsr"]["probability"].as_f64().filter(|p| *p < 0.95) {
        out.push(format!(
            "Deflated Sharpe ratio of {:.0}%: after {} trials the best Sharpe can be explained by luck (95% or more \
             would be convincing).",
            100.0 * p,
            result["dsr"]["trials"]
        ));
    }
    if let Some(p) = result["pbo"]["probability"].as_f64().filter(|p| *p > 0.2) {
        out.push(format!(
            "Probability of backtest overfitting of {:.0}%: the best in-sample combination often falls in the worse \
             half out of sample (20% or less would be reassuring).",
            100.0 * p
        ));
    }
    for name in ["x", "y"] {
        let axis = &result[name];
        let values = rows(&axis["values"]);
        let chosen = best[name].as_f64();
        let edges = [values.first(), values.last()].map(|v| v.and_then(Value::as_f64));
        if values.len() > 2 && chosen.is_some() && edges.contains(&chosen) {
            let key = axis["key"].as_str().unwrap_or_default();
            out.push(format!(
                "Best {key} lies on the edge of the grid: widen the range to confirm it is a true optimum."
            ));
        }
    }
    out
}
