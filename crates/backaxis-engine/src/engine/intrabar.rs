//! Which level was touched first when one bar spans both the stop and the target.
//!
//! * `conservative` (default): the stop.
//! * `optimistic`: the target.
//! * `sub_timeframe`: lower-timeframe bars decide; without them, or when one of them still
//!   spans both levels, the stop is assumed and the bar is counted as unresolved.

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::frame::Frame;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Policy {
    #[default]
    Conservative,
    Optimistic,
    SubTimeframe,
}

impl Policy {
    pub fn name(self) -> &'static str {
        match self {
            Policy::Conservative => "conservative",
            Policy::Optimistic => "optimistic",
            Policy::SubTimeframe => "sub_timeframe",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Touch {
    Stop,
    Target,
}

/// Lower timeframe that resolves each timeframe.
pub fn sub_timeframe(tf: &str) -> Option<&'static str> {
    Some(match tf {
        "1wk" => "1d",
        "1d" => "1h",
        "4h" => "1h",
        "1h" => "15m",
        _ => return None,
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct IntrabarStats {
    pub policy: Policy,
    pub ambiguous: u32,
    pub resolved: u32,
    pub unresolved: u32,
    pub stop_first: u32,
    pub target_first: u32,
}

impl IntrabarStats {
    pub fn new(policy: Policy) -> Self {
        IntrabarStats { policy, ..Default::default() }
    }

    pub fn to_json(&self, sub_tf: Option<&str>) -> Value {
        let mut out = json!({
            "policy": self.policy.name(),
            "ambiguous_bars": self.ambiguous,
            "stop_first": self.stop_first,
            "target_first": self.target_first,
        });
        if self.policy == Policy::SubTimeframe {
            out["resolved"] = json!(self.resolved);
            out["unresolved"] = json!(self.unresolved);
            out["sub_timeframe"] = json!(sub_tf);
        }
        out
    }

    /// Records an ambiguous bar and returns the level that fills first.
    pub fn decide(&mut self, resolver: Option<&SubBarResolver>, bar: Bar, stop: f64, target: f64, long: bool) -> Touch {
        self.ambiguous += 1;
        let mut outcome = Touch::Stop;
        match self.policy {
            Policy::Conservative => {}
            Policy::Optimistic => outcome = Touch::Target,
            Policy::SubTimeframe => match resolver.and_then(|r| r.first_touch(bar, stop, target, long)) {
                None => self.unresolved += 1,
                Some(t) => {
                    self.resolved += 1;
                    outcome = t;
                }
            },
        }
        match outcome {
            Touch::Stop => self.stop_first += 1,
            Touch::Target => self.target_first += 1,
        }
        outcome
    }
}

/// Start of a bar and of the next one, when there is one.
#[derive(Debug, Clone, Copy)]
pub struct Bar {
    pub start: i64,
    pub next: Option<i64>,
}

impl Bar {
    pub fn at(ts: &[i64], i: usize) -> Bar {
        Bar { start: ts[i], next: ts.get(i + 1).copied() }
    }
}

/// Lower-timeframe highs and lows, sorted by time.
#[derive(Debug, Clone)]
pub struct SubBarResolver {
    ts: Vec<i64>,
    high: Vec<f64>,
    low: Vec<f64>,
    bar_seconds: i64,
}

impl SubBarResolver {
    pub fn new(sub: &Frame, bar_seconds: i64) -> Self {
        let mut order: Vec<usize> = (0..sub.len()).collect();
        order.sort_by_key(|i| sub.ts[*i]);
        SubBarResolver {
            ts: order.iter().map(|i| sub.ts[*i]).collect(),
            high: order.iter().map(|i| sub.high[*i]).collect(),
            low: order.iter().map(|i| sub.low[*i]).collect(),
            bar_seconds,
        }
    }

    pub fn len(&self) -> usize {
        self.ts.len()
    }

    pub fn is_empty(&self) -> bool {
        self.ts.is_empty()
    }

    /// First level crossed inside the bar; `None` when it cannot be decided.
    pub fn first_touch(&self, bar: Bar, stop: f64, target: f64, long: bool) -> Option<Touch> {
        let end = bar.next.filter(|n| *n > bar.start).unwrap_or(bar.start + self.bar_seconds);
        let a = self.ts.partition_point(|t| *t < bar.start);
        let b = self.ts.partition_point(|t| *t < end);
        for k in a..b {
            let (h, l) = (self.high[k], self.low[k]);
            let (hit_stop, hit_target) = if long { (l <= stop, h >= target) } else { (h >= stop, l <= target) };
            match (hit_stop, hit_target) {
                (true, true) => return None,
                (true, false) => return Some(Touch::Stop),
                (false, true) => return Some(Touch::Target),
                _ => {}
            }
        }
        None
    }
}
