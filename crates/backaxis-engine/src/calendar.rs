//! Calendar arithmetic over UTC timestamps in seconds.

use chrono::{DateTime, Datelike, NaiveDate, NaiveDateTime, Offset, TimeZone, Timelike, Utc};
use chrono_tz::Tz;

pub const DAY: i64 = 86_400;

/// Days since 1970-01-01 (UTC).
pub fn day(ts: i64) -> i64 {
    ts.div_euclid(DAY)
}

pub fn utc(ts: i64) -> DateTime<Utc> {
    DateTime::from_timestamp(ts, 0).unwrap_or(DateTime::UNIX_EPOCH)
}

/// Monday-based week number, one per calendar week.
pub fn week(ts: i64) -> i64 {
    (day(ts) + 3).div_euclid(7)
}

/// Months since year 0.
pub fn month(ts: i64) -> i64 {
    let d = utc(ts);
    i64::from(d.year()) * 12 + i64::from(d.month0())
}

/// Weekday with Monday = 0.
pub fn weekday(ts: i64) -> u32 {
    (day(ts) + 3).rem_euclid(7) as u32
}

pub fn hour(ts: i64) -> u32 {
    (ts.rem_euclid(DAY) / 3600) as u32
}

/// `YYYY-MM-DD`.
pub fn ymd(ts: i64) -> String {
    let d = utc(ts);
    format!("{:04}-{:02}-{:02}", d.year(), d.month(), d.day())
}

/// Weekday (Monday = 0) and hour of a timestamp on the clock of an IANA zone.
pub fn local_clock(ts: i64, tz: Tz) -> (u32, u32) {
    let local = tz.from_utc_datetime(&utc(ts).naive_utc());
    (local.weekday().num_days_from_monday(), local.hour())
}

/// UTC offset in seconds of a zone at an instant.
pub fn offset(ts: i64, tz: Tz) -> i64 {
    i64::from(tz.offset_from_utc_datetime(&utc(ts).naive_utc()).fix().local_minus_utc())
}

/// Parses an ISO date or date-time; values without an offset are UTC.
pub fn parse_iso(s: &str) -> Option<i64> {
    parse_iso_micros(s).map(|us| us.div_euclid(1_000_000))
}

pub fn parse_iso_micros(s: &str) -> Option<i64> {
    let s = s.trim();
    if let Ok(d) = DateTime::parse_from_rfc3339(s) {
        return Some(d.timestamp_micros());
    }
    for f in [
        "%Y-%m-%dT%H:%M:%S%.f%z",
        "%Y-%m-%d %H:%M:%S%.f%z",
        "%Y-%m-%dT%H:%M%z",
        "%Y-%m-%d %H:%M%z",
        "%Y-%m-%d %H:%M:%S%.f%:z",
    ] {
        if let Ok(d) = DateTime::parse_from_str(s, f) {
            return Some(d.timestamp_micros());
        }
    }
    let naive = s.strip_suffix(['Z', 'z']).unwrap_or(s);
    for f in ["%Y-%m-%dT%H:%M:%S%.f", "%Y-%m-%d %H:%M:%S%.f", "%Y-%m-%dT%H:%M", "%Y-%m-%d %H:%M"] {
        if let Ok(d) = NaiveDateTime::parse_from_str(naive, f) {
            return Some(d.and_utc().timestamp_micros());
        }
    }
    for f in ["%Y-%m-%d", "%Y/%m/%d", "%Y%m%d", "%m/%d/%Y"] {
        if let Ok(d) = NaiveDate::parse_from_str(naive, f) {
            return Some(d.and_hms_opt(0, 0, 0)?.and_utc().timestamp_micros());
        }
    }
    let first = format!("{naive}-01");
    if let Ok(d) = NaiveDate::parse_from_str(&first, "%Y-%m-%d") {
        return Some(d.and_hms_opt(0, 0, 0)?.and_utc().timestamp_micros());
    }
    let first = format!("{naive}-01-01");
    let d = NaiveDate::parse_from_str(&first, "%Y-%m-%d").ok()?;
    Some(d.and_hms_opt(0, 0, 0)?.and_utc().timestamp_micros())
}

/// Current time in UTC seconds.
pub fn now() -> i64 {
    Utc::now().timestamp()
}
