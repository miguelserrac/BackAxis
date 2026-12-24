//! Small hand-made and random series for the unit tests.
#![allow(dead_code)]

use std::collections::HashMap;

use backaxis_engine::calendar::{parse_iso, weekday, DAY};
use backaxis_engine::engine::{simulate, EngineConfig, SignalSet, Simulation};
use backaxis_engine::frame::Frame;
use backaxis_engine::host::{Host, Query, When};
use backaxis_engine::logbook::RunLog;
use backaxis_engine::rng::Rng;
use backaxis_engine::{Error, Result};

pub fn ts(date: &str) -> i64 {
    parse_iso(date).expect("date")
}

fn normal(rng: &mut Rng) -> f64 {
    let (a, b) = (1.0 - rng.random(), rng.random());
    (-2.0 * a.ln()).sqrt() * (std::f64::consts::TAU * b).cos()
}

/// Random walk on the given timestamps.
pub fn walk(times: &[i64], seed: u128) -> Frame {
    let mut rng = Rng::new(seed);
    let mut df = Frame::default();
    let mut close = 100.0;
    for t in times {
        let open = close * (1.0 + 0.003 * normal(&mut rng));
        close *= (0.0004 + 0.015 * normal(&mut rng)).exp();
        let high = open.max(close) * (1.0 + (0.006 * normal(&mut rng)).abs());
        let low = open.min(close) * (1.0 - (0.006 * normal(&mut rng)).abs());
        df.push(*t, [open, high, low, close, 1000.0 + rng.integer(9000) as f64]);
    }
    df
}

pub fn days(start: &str, n: usize) -> Vec<i64> {
    (0..n as i64).map(|i| ts(start) + i * DAY).collect()
}

pub fn business_days(start: &str, n: usize) -> Vec<i64> {
    (0..).map(|i| ts(start) + i * DAY).filter(|t| weekday(*t) < 5).take(n).collect()
}

pub fn make_ohlcv(n: usize, seed: u128) -> Frame {
    walk(&days("2020-01-01", n), seed)
}

pub fn frame(rows: &[(f64, f64, f64, f64)]) -> Frame {
    let mut df = Frame::default();
    for (i, (o, h, l, c)) in rows.iter().enumerate() {
        df.push(ts("2024-01-01") + i as i64 * DAY, [*o, *h, *l, *c, 1.0]);
    }
    df
}

/// Multiplies every price from bar `k` on by a random factor.
pub fn tamper(df: &Frame, k: usize) -> Frame {
    let mut rng = Rng::new(1);
    let mut out = df.clone();
    for i in k..df.len() {
        let f = 0.5 + rng.random();
        let [o, h, l, c, _] = df.row(i).map(|x| x * f);
        (out.open[i], out.close[i]) = (o, c);
        out.high[i] = o.max(h).max(c);
        out.low[i] = o.min(l).min(c);
    }
    out
}

pub fn set(n: usize, at: &[usize]) -> Vec<bool> {
    let mut v = vec![false; n];
    at.iter().for_each(|i| v[*i] = true);
    v
}

/// Long-only simulation with signals at the given bars.
pub fn long(df: &Frame, entries: &[usize], exits: &[usize], cfg: &EngineConfig, events: bool) -> Simulation {
    let n = df.len();
    let (e, x) = (set(n, entries), set(n, exits));
    simulate(df, SignalSet { entries: &e, exits: &x, short_entries: None, short_exits: None }, cfg, events, None)
}

pub fn short(df: &Frame, entries: &[usize], exits: &[usize], cfg: &EngineConfig) -> Simulation {
    let n = df.len();
    let (none, e, x) = (set(n, &[]), set(n, entries), set(n, exits));
    let signals = SignalSet { entries: &none, exits: &none, short_entries: Some(&e), short_exits: Some(&x) };
    simulate(df, signals, cfg, false, None)
}

pub fn free() -> EngineConfig {
    EngineConfig { commission: 0.0, slippage: 0.0, ..EngineConfig::default() }
}

/// Serves fixed frames; `any` answers for the symbols that are not in the table.
#[derive(Default)]
pub struct TableHost {
    pub table: HashMap<String, Frame>,
    pub any: Option<Frame>,
}

impl TableHost {
    pub fn new(table: impl IntoIterator<Item = (&'static str, Frame)>) -> Self {
        TableHost { table: table.into_iter().map(|(k, v)| (k.to_string(), v)).collect(), any: None }
    }

    /// The same 3000 daily bars since 2015 for every symbol.
    pub fn market() -> Self {
        TableHost { any: Some(walk(&days("2015-01-01", 3000), 7)), ..TableHost::default() }
    }
}

impl Host for TableHost {
    fn candles(&self, q: &Query<'_>, _: &RunLog) -> Result<Frame> {
        let at = |w: When<'_>, default| match w {
            When::Default => default,
            When::Date(d) => ts(d),
            When::At(t) => t,
        };
        let key = q.symbol.to_uppercase();
        let df = self.table.get(&key).or(self.any.as_ref());
        let df =
            df.ok_or_else(|| Error::data(format!("No data for {key}")))?.between(at(q.start, 0), at(q.end, i64::MAX));
        if df.is_empty() {
            return Err(Error::data(format!("No data for {key}")));
        }
        Ok(df)
    }
}

/// Equality within a relative tolerance, as the reference tests compare.
#[macro_export]
macro_rules! approx {
    ($a:expr, $b:expr) => {
        $crate::approx!($a, $b, 1e-9)
    };
    ($a:expr, $b:expr, $rel:expr) => {{
        let (a, b): (f64, f64) = ($a, $b);
        assert!((a - b).abs() <= ($rel * b.abs()).max(1e-12), "{a} is not {b}");
    }};
}
