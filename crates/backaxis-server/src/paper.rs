//! Paper trading journal: simulated positions compared with what the backtest expected.
//!
//! No broker and no real money. Each record is typed by hand or sent from the scanner or a
//! backtest. Open trades are marked to the last cached close; nothing is downloaded here.

use std::collections::HashMap;

use backaxis_engine::num::{json_num, opt_num, py_float, py_float_repr, py_round, py_sum};
use backaxis_engine::Result;
use serde_json::{json, Map, Value};

use crate::store::{split_key, Store};

type Trade = Map<String, Value>;

const CSV_COLUMNS: [&str; 23] = [
    "id",
    "symbol",
    "strategy",
    "reference",
    "direction",
    "status",
    "signal_time",
    "signal_price",
    "entry_time",
    "entry_price",
    "quantity",
    "stop_loss",
    "take_profit",
    "exit_time",
    "exit_price",
    "fees",
    "pnl",
    "return_pct",
    "expected_return_pct",
    "slippage_drift_pct",
    "live_drift_pct",
    "source",
    "notes",
];

/// Finite number stored under `key`.
fn number(t: &Trade, key: &str) -> Option<f64> {
    t.get(key).filter(|v| !v.is_null()).and_then(|v| py_float(v).ok()).filter(|x| x.is_finite())
}

fn time(t: &Trade, key: &str) -> i64 {
    t.get(key).and_then(Value::as_i64).unwrap_or(0)
}

/// Adds the status and the computed figures of a trade.
///
/// - `slippage_drift_pct`: how much worse (positive) the entry was than the signal price.
/// - `return_pct`: realized return net of fees.
/// - `live_drift_pct`: realized return minus the return the backtest expected.
/// - `theoretical_return_pct`: return of the signal price over the same exit.
pub fn enrich(trade: &Trade, mark: Option<f64>) -> Trade {
    let side = trade.get("direction").and_then(Value::as_i64).filter(|d| *d != 0).unwrap_or(1) as f64;
    let (entry, exit) = (number(trade, "entry_price"), number(trade, "exit_price"));
    let nonzero = |x: Option<f64>| x.filter(|x| *x != 0.0);
    let signal = nonzero(number(trade, "signal_price"));
    let quantity = number(trade, "quantity").unwrap_or(0.0);
    let fees = number(trade, "fees").unwrap_or(0.0);
    let status = match (entry, exit) {
        (None, _) => "pending",
        (Some(_), Some(_)) => "closed",
        (Some(_), None) => "open",
    };
    let closed = status == "closed";
    let open = status == "open";
    let price = if closed { exit } else { mark };
    let result = nonzero(entry).zip(price).filter(|_| quantity > 0.0).map(|(entry, price)| {
        let pnl = side * (price - entry) * quantity - if closed { fees } else { 0.0 };
        (pnl, pnl / (entry * quantity) * 100.0)
    });
    let ret = result.map(|r| r.1).filter(|_| closed);
    let drift = nonzero(entry).zip(signal).map(|(e, s)| side * (e - s) / s * 100.0);
    let theoretical = exit.zip(signal).filter(|_| closed).map(|(e, s)| side * (e - s) / s * 100.0);
    let mut out = trade.clone();
    let mut set = |key: &str, v: Value| out.insert(key.into(), v);
    set("status", json!(status));
    set("slippage_drift_pct", opt_num(drift));
    set("pnl", opt_num(result.map(|r| r.0).filter(|_| closed)));
    set("return_pct", opt_num(ret));
    set("unrealized_pnl", opt_num(result.map(|r| r.0).filter(|_| open)));
    set("mark_price", opt_num(mark.filter(|_| open)));
    set("live_drift_pct", opt_num(ret.zip(number(trade, "expected_return_pct")).map(|(r, e)| r - e)));
    set("theoretical_return_pct", opt_num(theoretical));
    out
}

/// Totals and equity curve: the capital plus the result of each closed trade, in exit order.
pub fn summarize(trades: &[Trade], capital: f64) -> Value {
    let status = |s: &str| trades.iter().filter(|t| t["status"] == s).count();
    let mut closed: Vec<(&Trade, f64)> = trades.iter().filter_map(|t| Some((t, t["pnl"].as_f64()?))).collect();
    closed.sort_by_key(|(t, _)| (time(t, "exit_time"), time(t, "id")));
    let (mut equity, mut peak, mut max_dd) = (capital, capital, 0.0f64);
    let mut curve = Vec::new();
    let point = |time: i64, equity: f64| json!({"time": time, "equity": json_num(py_round(equity, 2))});
    if let Some((first, _)) = closed.first() {
        let start = Some(time(first, "entry_time")).filter(|t| *t != 0).unwrap_or_else(|| time(first, "exit_time"));
        curve.push(point(start, capital));
    }
    for (t, pnl) in &closed {
        equity += pnl;
        peak = peak.max(equity);
        if peak > 0.0 {
            max_dd = max_dd.min(equity / peak - 1.0);
        }
        curve.push(point(time(t, "exit_time"), equity));
    }
    let wins: Vec<f64> = closed.iter().map(|c| c.1).filter(|p| *p > 0.0).collect();
    let gross_loss = -py_sum(closed.iter().map(|c| c.1).filter(|p| *p <= 0.0));
    let average = |key: &str, rows: &mut dyn Iterator<Item = &Trade>| {
        let values: Vec<f64> = rows.filter_map(|t| t[key].as_f64()).collect();
        opt_num((!values.is_empty()).then(|| py_sum(values.iter().copied()) / values.len() as f64))
    };
    let share = |n: usize| (!closed.is_empty()).then_some(n as f64 / closed.len() as f64 * 100.0);
    json!({
        "capital": json_num(capital),
        "trades": trades.len(),
        "open": status("open"),
        "pending": status("pending"),
        "closed": closed.len(),
        "win_rate_pct": opt_num(share(wins.len())),
        "net_pnl": json_num(py_sum(closed.iter().map(|c| c.1))),
        "unrealized_pnl": json_num(py_sum(trades.iter().filter_map(|t| t["unrealized_pnl"].as_f64()))),
        "fees": json_num(py_sum(trades.iter().map(|t| number(t, "fees").unwrap_or(0.0)))),
        "profit_factor": opt_num((gross_loss > 0.0).then(|| py_sum(wins.iter().copied()) / gross_loss)),
        "avg_return_pct": average("return_pct", &mut closed.iter().map(|c| c.0)),
        "avg_slippage_drift_pct": average("slippage_drift_pct", &mut trades.iter()),
        "avg_live_drift_pct": average("live_drift_pct", &mut closed.iter().map(|c| c.0)),
        "final_equity": json_num(equity),
        "return_pct": opt_num((capital != 0.0).then_some((equity / capital - 1.0) * 100.0)),
        "max_drawdown_pct": json_num(max_dd * 100.0),
        "curve": curve,
    })
}

/// Every trade with its figures, newest first.
fn trades(store: &Store) -> Result<Vec<Trade>> {
    let mut marks: HashMap<String, Option<f64>> = HashMap::new();
    let mut out = Vec::new();
    for t in store.list_paper_trades()? {
        let Value::Object(t) = t else { continue };
        let mut mark = None;
        if !t["entry_price"].is_null() && t["exit_price"].is_null() {
            let symbol = t["symbol"].as_str().unwrap_or("");
            mark = match marks.get(symbol) {
                Some(m) => *m,
                None => {
                    let last = store.load_candles(split_key(symbol).0, "1d", None, None)?.close.last().copied();
                    marks.insert(symbol.into(), last);
                    last
                }
            };
        }
        out.push(enrich(&t, mark));
    }
    Ok(out)
}

pub fn journal(store: &Store) -> Result<Value> {
    let capital = store.get_settings()?.get("initial_capital").map_or(Ok(10_000.0), py_float)?;
    let trades = trades(store)?;
    let summary = summarize(&trades, capital);
    Ok(json!({"trades": trades, "summary": summary}))
}

fn csv_cell(column: &str, v: Option<&Value>) -> String {
    let text = match v {
        Some(v) if column == "direction" => if v == 1 { "long" } else { "short" }.to_string(),
        None | Some(Value::Null) => String::new(),
        Some(Value::String(s)) => match s.chars().next() {
            // Keeps a spreadsheet from running the text as a formula.
            Some('=' | '+' | '-' | '@' | '\t' | '\r') => format!("'{s}"),
            _ => s.clone(),
        },
        Some(Value::Number(n)) if n.is_f64() => py_float_repr(py_round(n.as_f64().unwrap_or(f64::NAN), 6)),
        Some(v) => v.to_string(),
    };
    if text.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", text.replace('"', "\"\""))
    } else {
        text
    }
}

pub fn to_csv(trades: &[Trade]) -> String {
    let mut out = CSV_COLUMNS.join(",") + "\n";
    for t in trades {
        out.push_str(&CSV_COLUMNS.map(|c| csv_cell(c, t.get(c))).join(","));
        out.push('\n');
    }
    out
}

pub fn export_csv(store: &Store) -> Result<String> {
    Ok(to_csv(&trades(store)?))
}
