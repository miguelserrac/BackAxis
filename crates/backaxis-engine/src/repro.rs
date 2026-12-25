//! Reproducibility metadata: a deterministic fingerprint of the candles behind a result.
//!
//! `data_hash` is the SHA-256 of the exact candles of a run: symbol, timeframe and adjustment,
//! then UTC timestamps (int64, little endian) and OHLCV (float64, 8 decimals, row by row).
//! Saved snapshots store it, so its bytes must never change.
//!
//! Yahoo recomputes the adjusted prices for each request and every bar comes scaled by a slightly
//! different factor (up to 2.2e-6 measured). The `tolerant` fingerprint ignores that noise. Rounding
//! the prices would not: among thousands of bars some are always next to a rounding limit.

use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use crate::assets::normalize_symbol;
use crate::frame::Frame;
use crate::num::{json_num, np_round};

const HASH_PREFIX: &str = "sha256:";
/// Hex characters kept in the displayed hash.
const HASH_LEN: usize = 24;
/// Step of the hashed proportions of a bar, in log units. The noise does not reach them.
const SHAPE_STEP: f64 = 1e-6;
/// Largest difference of level taken as noise, in log units.
const LEVEL_TOLERANCE: f64 = 1e-5;
const LEVEL_BLOCKS: usize = 32;

/// Hash of the series identity, the timestamps and `row(i)` of every bar.
fn digest<const N: usize>(
    df: &Frame,
    (symbol, timeframe, adjustment): (&str, &str, Option<&str>),
    row: impl Fn(usize) -> [[u8; 8]; N],
) -> String {
    let adjustment = adjustment.filter(|a| !a.is_empty()).unwrap_or("n/a");
    let mut h = Sha256::new();
    h.update(format!("{}|{timeframe}|{adjustment}|", normalize_symbol(symbol)));
    let mut bytes = Vec::with_capacity(df.len() * 8 * (N + 1));
    for t in &df.ts {
        bytes.extend(t.to_le_bytes());
    }
    for i in 0..df.len() {
        row(i).iter().for_each(|x| bytes.extend(x));
    }
    h.update(&bytes);
    let hex: String = h.finalize().iter().map(|b| format!("{b:02x}")).collect();
    format!("{HASH_PREFIX}{}", &hex[..HASH_LEN])
}

/// 8 decimals; -0.0 and 0.0 hash alike.
fn rounded(x: f64) -> [u8; 8] {
    let x = np_round(x, 8);
    if x == 0.0 { 0.0 } else { x }.to_le_bytes()
}

pub fn data_hash(df: &Frame, symbol: &str, timeframe: &str, adjustment: Option<&str>) -> String {
    digest(df, (symbol, timeframe, adjustment), |i| df.row(i).map(rounded))
}

/// Fingerprint that ignores the noise of the adjusted prices: `shape` is an exact hash of the
/// timestamps, the volumes and the proportions between the prices of each bar, and `level` holds
/// the mean log close of consecutive blocks of bars.
pub fn tolerant_fingerprint(df: &Frame, symbol: &str, timeframe: &str, adjustment: Option<&str>) -> Value {
    let shape = digest(df, (symbol, timeframe, adjustment), |i| {
        let [o, h, l, c, v] = df.row(i);
        let part = |x: f64| (((x / c).ln() / SHAPE_STEP).round() as i64).to_le_bytes();
        [part(o), part(h), part(l), rounded(v)]
    });
    let blocks = df.close.chunks(df.len().div_ceil(LEVEL_BLOCKS).max(1));
    let level = blocks.map(|b| json_num(np_round(b.iter().map(|c| c.ln()).sum::<f64>() / b.len() as f64, 8)));
    json!({"shape": shape, "level": level.collect::<Vec<_>>()})
}

/// Whether two tolerant fingerprints describe the same candles.
pub fn same_candles(a: &Value, b: &Value) -> bool {
    let (Some(x), Some(y)) = (a["level"].as_array(), b["level"].as_array()) else { return false };
    let near = |(p, q): (&Value, &Value)| match (p.as_f64(), q.as_f64()) {
        (Some(p), Some(q)) => (p - q).abs() <= LEVEL_TOLERANCE,
        _ => p == q,
    };
    a["shape"].is_string() && a["shape"] == b["shape"] && x.len() == y.len() && x.iter().zip(y).all(near)
}

pub fn data_fingerprint(df: &Frame, symbol: &str, timeframe: &str, adjustment: Option<&str>) -> Value {
    json!({
        "data_hash": data_hash(df, symbol, timeframe, adjustment),
        "tolerant": tolerant_fingerprint(df, symbol, timeframe, adjustment),
        "symbol": normalize_symbol(symbol),
        "timeframe": timeframe,
        "adjustment": adjustment,
        "bars": df.len(),
        "start": df.ts.first(),
        "end": df.ts.last(),
    })
}
