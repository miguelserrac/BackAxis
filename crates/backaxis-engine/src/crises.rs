//! The strategy and buy & hold in well-known market crashes.

use serde_json::{json, Value};

use crate::calendar::{parse_iso, DAY};
use crate::metrics::drawdown;
use crate::num::json_num;

struct Crisis {
    id: &'static str,
    start: &'static str,
    end: &'static str,
    crypto: bool,
}

const fn crisis(id: &'static str, start: &'static str, end: &'static str, crypto: bool) -> Crisis {
    Crisis { id, start, end, crypto }
}

const CRISES: [Crisis; 6] = [
    crisis("dotcom", "2000-03-24", "2002-10-09", false),
    crisis("financial", "2007-10-09", "2009-03-09", false),
    crisis("covid", "2020-02-19", "2020-03-23", false),
    crisis("rates", "2022-01-03", "2022-10-12", false),
    crisis("crypto2018", "2017-12-17", "2018-12-15", true),
    crisis("crypto2022", "2021-11-10", "2022-11-21", true),
];

/// Return and maximum drawdown between two bars, from the close of the first one.
fn cut(curve: &[f64], from: usize, to: usize) -> Value {
    let part = &curve[from..=to];
    let worst = drawdown(part).into_iter().fold(0.0, f64::min);
    json!({
        "return_pct": json_num((part[part.len() - 1] / part[0] - 1.0) * 100.0),
        "max_drawdown_pct": json_num(worst * 100.0),
    })
}

/// Crashes completely covered by bars of `bar` seconds. Those of crypto only apply to it.
pub fn crises(ts: &[i64], bar: i64, equity: &[f64], benchmark: &[f64], crypto: bool) -> Vec<Value> {
    let (Some(first), Some(last)) = (ts.first(), ts.last()) else { return vec![] };
    let applicable = CRISES.iter().filter(|c| crypto || !c.crypto);
    let found = applicable.filter_map(|c| {
        let (start, end) = (parse_iso(c.start)?, parse_iso(c.end)?);
        // The first bar is not later than the first day and the last one reaches the last day.
        if first.div_euclid(DAY) > start / DAY || (last + bar - 1).div_euclid(DAY) < end / DAY {
            return None;
        }
        // Last bar that starts on that day or before it.
        let at = |day: i64| ts.partition_point(|t| *t < day + DAY).checked_sub(1);
        let (from, to) = (at(start)?, at(end)?);
        (from < to).then(|| {
            json!({
                "id": c.id,
                "start": c.start,
                "end": c.end,
                "strategy": cut(equity, from, to),
                "benchmark": cut(benchmark, from, to),
            })
        })
    });
    found.collect()
}
