//! Reproducibility metadata: a deterministic fingerprint of the candles behind a result.
//!
//! `data_hash` is the SHA-256 of the exact candles of a run: symbol, timeframe and adjustment,
//! then UTC timestamps (int64, little endian) and OHLCV (float64, 8 decimals, row by row).
//! Saved snapshots store it, so its bytes must never change.

use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use crate::assets::normalize_symbol;
use crate::frame::Frame;
use crate::num::np_round;

const HASH_PREFIX: &str = "sha256:";
/// Hex characters kept in the displayed hash.
const HASH_LEN: usize = 24;

pub fn data_hash(df: &Frame, symbol: &str, timeframe: &str, adjustment: Option<&str>) -> String {
    let adjustment = adjustment.filter(|a| !a.is_empty()).unwrap_or("n/a");
    let mut h = Sha256::new();
    h.update(format!("{}|{timeframe}|{adjustment}|", normalize_symbol(symbol)));
    let mut bytes = Vec::with_capacity(df.len() * 48);
    for t in &df.ts {
        bytes.extend(t.to_le_bytes());
    }
    for i in 0..df.len() {
        for x in df.row(i) {
            let x = np_round(x, 8);
            // -0.0 and 0.0 hash alike.
            bytes.extend(if x == 0.0 { 0.0 } else { x }.to_le_bytes());
        }
    }
    h.update(&bytes);
    let hex: String = h.finalize().iter().map(|b| format!("{b:02x}")).collect();
    format!("{HASH_PREFIX}{}", &hex[..HASH_LEN])
}

pub fn data_fingerprint(df: &Frame, symbol: &str, timeframe: &str, adjustment: Option<&str>) -> Value {
    json!({
        "data_hash": data_hash(df, symbol, timeframe, adjustment),
        "symbol": normalize_symbol(symbol),
        "timeframe": timeframe,
        "adjustment": adjustment,
        "bars": df.len(),
        "start": df.ts.first(),
        "end": df.ts.last(),
    })
}
