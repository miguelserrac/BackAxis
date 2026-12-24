//! Bar sizes offered by the application.

pub const TIMEFRAMES: [(&str, i64); 5] = [("15m", 900), ("1h", 3600), ("4h", 14_400), ("1d", 86_400), ("1wk", 604_800)];

/// Seconds of a bar.
pub fn seconds(tf: &str) -> Option<i64> {
    TIMEFRAMES.iter().find(|t| t.0 == tf).map(|t| t.1)
}

pub fn is_intraday(tf: &str) -> bool {
    !matches!(tf, "1d" | "1wk")
}
