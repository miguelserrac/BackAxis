//! Market data: providers, retries and the incremental cache.

pub mod csv;
pub mod exchanges;
pub mod http;
pub mod market;
pub mod retry;
pub mod symbols;
pub mod yahoo;

use backaxis_engine::frame::Frame;
use backaxis_engine::Result;
use serde_json::{json, Map, Value};

/// Microseconds per second. Request limits carry microseconds, like the clock.
pub const SECOND: i64 = 1_000_000;

/// A range of candles to download. `start` and `end` are UTC microseconds.
#[derive(Debug, Clone, Copy)]
pub struct Download<'a> {
    pub symbol: &'a str,
    pub timeframe: &'a str,
    pub start: i64,
    pub end: i64,
    /// `total_return` or `price_return`, for sources that tell them apart.
    pub adjustment: Option<&'a str>,
    /// Preferred exchange and its backups, for crypto pairs.
    pub exchange: &'a str,
    pub fallbacks: &'a [String],
}

/// Repairs made while normalizing a download.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Repairs {
    pub rows_in: usize,
    pub duplicates: usize,
    pub missing: usize,
    pub non_positive: usize,
    pub ohlc_repaired: usize,
}

impl Repairs {
    pub fn to_json(&self) -> Value {
        json!({
            "rows_in": self.rows_in,
            "duplicates": self.duplicates,
            "missing": self.missing,
            "non_positive": self.non_positive,
            "ohlc_repaired": self.ohlc_repaired,
        })
    }

    /// The repairs that changed something, by name.
    pub fn made(&self) -> Map<String, Value> {
        let Value::Object(all) = self.to_json() else { return Map::new() };
        all.into_iter().filter(|(k, v)| k != "rows_in" && *v != 0).collect()
    }
}

#[derive(Debug, Clone, Default)]
pub struct Candles {
    pub frame: Frame,
    pub repairs: Repairs,
    /// Where they came from: `yfinance`, `ccxt:kraken`...
    pub source: String,
}

/// A source of historical candles.
pub trait DataProvider: Send + Sync {
    fn fetch(&self, request: &Download<'_>) -> Result<Candles>;
}

/// Sorts a download, drops repeated and unusable bars, and widens high and low where they do not
/// contain the open and the close.
pub fn clean(raw: &Frame) -> (Frame, Repairs) {
    let mut done = Repairs { rows_in: raw.len(), ..Repairs::default() };
    let mut order: Vec<usize> = (0..raw.len()).collect();
    order.sort_by_key(|i| raw.ts[*i]);
    let mut out = Frame::with_capacity(raw.len());
    for (k, &i) in order.iter().enumerate() {
        // The sort is stable, so the last of the repeated bars is the last one received.
        if order.get(k + 1).is_some_and(|j| raw.ts[*j] == raw.ts[i]) {
            done.duplicates += 1;
            continue;
        }
        let [o, h, l, c, v] = raw.row(i);
        if [o, h, l, c].iter().any(|x| x.is_nan()) {
            done.missing += 1;
            continue;
        }
        if !(c > 0.0 && o > 0.0) {
            done.non_positive += 1;
            continue;
        }
        let (high, low) = (o.max(h).max(c), o.min(l).min(c));
        if high != h || low != l {
            done.ohlc_repaired += 1;
        }
        out.push(raw.ts[i], [o, high, low, c, v]);
    }
    (out, done)
}
