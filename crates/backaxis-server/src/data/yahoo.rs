//! Yahoo Finance: stocks, ETFs, indices, futures and forex (`AAPL`, `^GSPC`, `EURUSD=X`).
//!
//! Prices adjusted for splits and dividends (`total_return`) or for splits only (`price_return`).

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use backaxis_engine::assets::PRICE_RETURN;
use backaxis_engine::calendar::{self, DAY};
use backaxis_engine::frame::Frame;
use backaxis_engine::{tr, Error, Result};
use chrono::{NaiveDate, TimeZone};
use chrono_tz::Tz;
use serde_json::{json, Value};

use super::http::{Http, Query, Response};
use super::retry::{Failure, Retry};
use super::{clean, Candles, DataProvider, Download, SECOND};

const BASE: &str = "https://query2.finance.yahoo.com";
const TIMEOUT: Duration = Duration::from_secs(15);
const HOUR: i64 = 3600;

/// Yahoo serves intraday candles for a limited number of days.
fn max_lookback_days(timeframe: &str) -> Option<i64> {
    match timeframe {
        "15m" => Some(59),
        "1h" | "4h" => Some(729),
        _ => None,
    }
}

pub struct Yahoo {
    http: Arc<dyn Http>,
    retry: Retry,
    now: Arc<dyn Fn() -> i64 + Send + Sync>,
    timezones: Mutex<HashMap<String, Tz>>,
    crumb: Mutex<Option<String>>,
}

/// Percent-encodes a ticker as a path segment.
fn encode(symbol: &str) -> String {
    let safe = |b: u8| b.is_ascii_alphanumeric() || b"-._~=".contains(&b);
    symbol.bytes().map(|b| if safe(b) { char::from(b).to_string() } else { format!("%{b:02X}") }).collect()
}

fn as_f64(v: &Value) -> f64 {
    match v {
        Value::String(s) => s.parse().unwrap_or(f64::NAN),
        v => v.as_f64().unwrap_or(f64::NAN),
    }
}

fn weekday_is_same_week(a: i64, b: i64) -> bool {
    calendar::week(a) == calendar::week(b)
}

/// One bar as Yahoo sends it. `key` is the local date at 00:00 (daily bars) or the UTC time.
#[derive(Clone, Copy)]
struct Bar {
    key: i64,
    open: f64,
    high: f64,
    low: f64,
    close: f64,
    adj: f64,
    volume: f64,
}

/// Candles of a chart response. `end` is the exclusive limit that was requested.
fn parse_chart(result: &Value, interval: &str, end: i64, adjusted: bool) -> std::result::Result<Frame, Failure> {
    let broken = |what: &str| Failure::new("KeyError", format!("'{what}'"));
    let tz: Tz = result["meta"]["exchangeTimezoneName"]
        .as_str()
        .and_then(|t| t.parse().ok())
        .ok_or_else(|| broken("exchangeTimezoneName"))?;
    let times = result["timestamp"].as_array().ok_or_else(|| broken("timestamp"))?;
    let quote = &result["indicators"]["quote"][0];
    let column = |name: &str| quote[name].as_array().ok_or_else(|| broken(name));
    let (open, high, low) = (column("open")?, column("high")?, column("low")?);
    let (close, volume) = (column("close")?, column("volume")?);
    let adj = result["indicators"]["adjclose"][0]["adjclose"].as_array().unwrap_or(close);
    let at = |c: &[Value], i: usize| c.get(i).map_or(f64::NAN, as_f64);
    let mut bars: Vec<Bar> = times
        .iter()
        .enumerate()
        .filter_map(|(i, t)| {
            Some(Bar {
                key: t.as_i64()?,
                open: at(open, i),
                high: at(high, i),
                low: at(low, i),
                close: at(close, i),
                adj: at(adj, i),
                volume: at(volume, i),
            })
        })
        .collect();
    bars.sort_by_key(|b| b.key);
    // Yahoo often appends the latest price even when it is past the requested end.
    if bars.last().is_some_and(|b| b.key >= end) {
        bars.pop();
    }
    let intraday = interval.ends_with(['m', 'h']);
    if intraday {
        drop_out_of_hours(&mut bars, interval, tz, &result["meta"]["tradingPeriods"]);
    } else {
        for b in &mut bars {
            let mut local = b.key + calendar::offset(b.key, tz);
            // Around clock changes some markets are off by one or two hours before midnight.
            let hour = calendar::hour(local);
            if local.rem_euclid(HOUR) < 60 && hour >= 22 {
                local += i64::from(24 - hour) * HOUR;
            }
            b.key = calendar::day(local) * DAY;
        }
    }
    merge_live_bar(&mut bars, interval);
    bars.dedup_by_key(|b| b.key);

    let blank = |x: f64| x.is_nan() || x == 0.0;
    let mut df = Frame::with_capacity(bars.len());
    for b in bars {
        let ratio = if adjusted { b.adj / b.close } else { 1.0 };
        let last = if adjusted { b.adj } else { b.close };
        let volume = if b.volume.is_nan() { 0.0 } else { b.volume };
        let row = [b.open * ratio, b.high * ratio, b.low * ratio, last, volume];
        if !(row.iter().all(|x| blank(*x)) && (adjusted || blank(b.adj))) {
            df.push(b.key, row);
        }
    }
    Ok(df)
}

/// Drops the bars outside the regular session, which Yahoo returns on some half days and markets.
fn drop_out_of_hours(bars: &mut Vec<Bar>, interval: &str, tz: Tz, periods: &Value) {
    let step = if interval == "15m" { 900 } else { HOUR };
    let day_of = |ts: i64| calendar::day(ts + calendar::offset(ts, tz));
    let sessions: HashMap<i64, (i64, i64)> = periods
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_array)
        .flatten()
        .filter_map(|p| Some((p["start"].as_i64()?, p["end"].as_i64()?)))
        .map(|(start, end)| (day_of(start), (start, end)))
        .collect();
    bars.retain(|b| match sessions.get(&day_of(b.key)) {
        Some((start, end)) => b.key < *end && b.key + step > *start,
        None => true,
    });
}

/// While a market is open Yahoo sends the current bar apart from the interval it belongs to.
fn merge_live_bar(bars: &mut Vec<Bar>, interval: &str) {
    let [.., prev, last] = bars.as_mut_slice() else { return };
    if interval == "1d" {
        if prev.key == last.key {
            *prev = *last;
            bars.pop();
        }
        return;
    }
    let same = if interval == "1wk" {
        weekday_is_same_week(prev.key, last.key)
    } else {
        last.key - prev.key < if interval == "15m" { 900 } else { HOUR }
    };
    if !same || prev.key == last.key {
        return;
    }
    if prev.open.is_nan() {
        prev.open = last.open;
    }
    // `max` and `min` skip missing values.
    prev.high = prev.high.max(last.high);
    prev.low = prev.low.min(last.low);
    prev.close = last.close;
    prev.adj = last.adj;
    prev.volume += last.volume;
    bars.pop();
}

/// Aggregates hourly candles into 4 h bars aligned to 00:00 UTC.
pub fn resample_4h(df: &Frame) -> Frame {
    let mut out = Frame::default();
    for i in 0..df.len() {
        let key = df.ts[i].div_euclid(4 * HOUR) * 4 * HOUR;
        let [o, h, l, c, v] = df.row(i);
        if out.ts.last() != Some(&key) {
            out.push(key, [o, h, l, c, v]);
            continue;
        }
        let k = out.len() - 1;
        out.high[k] = out.high[k].max(h);
        out.low[k] = out.low[k].min(l);
        out.close[k] = c;
        out.volume[k] += v;
    }
    out
}

/// UTC time of 00:00 of a date on the clock of `tz`, or the first instant after it when the clock
/// skips midnight.
fn local_midnight(day: i64, tz: Tz) -> i64 {
    let date = NaiveDate::from_ymd_opt(1970, 1, 1).unwrap_or_default() + chrono::Duration::days(day);
    let midnight = date.and_hms_opt(0, 0, 0).unwrap_or_default();
    (0..=12)
        .find_map(|k| tz.from_local_datetime(&(midnight + chrono::Duration::minutes(15 * k))).earliest())
        .map_or(day * DAY, |t| t.timestamp())
}

impl Yahoo {
    /// `now` returns UTC microseconds.
    pub fn new(http: Arc<dyn Http>, retry: Retry, now: Arc<dyn Fn() -> i64 + Send + Sync>) -> Self {
        Yahoo { http, retry, now, timezones: Mutex::default(), crumb: Mutex::default() }
    }

    /// GET with a session token when Yahoo asks for one.
    fn get(&self, path: &str, query: &Query, timeout: Duration) -> std::result::Result<Response, Failure> {
        let url = format!("{BASE}{path}");
        let crumb = self.crumb.lock().unwrap_or_else(PoisonError::into_inner).clone();
        let with = |crumb: Option<String>| {
            let mut q = query.clone();
            q.extend(crumb.map(|c| ("crumb", c)));
            q
        };
        let mut r = self.http.get(&url, &with(crumb), timeout)?;
        if matches!(r.status, 401 | 403 | 429 | 999) {
            let crumb = self.new_crumb(timeout);
            *self.crumb.lock().unwrap_or_else(PoisonError::into_inner) = crumb.clone();
            r = self.http.get(&url, &with(crumb), timeout)?;
        }
        if r.status == 429 {
            let msg = "Too Many Requests. Rate limited. Try after a while.";
            return Err(Failure::new("YFRateLimitError", msg));
        }
        Ok(r)
    }

    fn new_crumb(&self, timeout: Duration) -> Option<String> {
        // The answer is an error page: only its cookies matter.
        let _ = self.http.get("https://fc.yahoo.com", &Vec::new(), timeout);
        let r = self.http.get("https://query1.finance.yahoo.com/v1/test/getcrumb", &Vec::new(), timeout).ok()?;
        (r.status == 200 && !r.body.is_empty() && !r.body.contains('<')).then_some(r.body)
    }

    fn chart(&self, symbol: &str, query: &Query) -> std::result::Result<Value, Failure> {
        let r = self.get(&format!("/v8/finance/chart/{}", encode(symbol)), query, TIMEOUT)?;
        serde_json::from_str(&r.body).map_err(|_| {
            Failure::new(
                "YFDataException",
                format!("Unexpected answer from Yahoo Finance (HTTP {} {})", r.status, r.reason),
            )
        })
    }

    fn timezone(&self, symbol: &str) -> std::result::Result<Tz, Failure> {
        let cache = || self.timezones.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(tz) = cache().get(symbol) {
            return Ok(*tz);
        }
        let data = self.chart(symbol, &vec![("range", "1d".into()), ("interval", "1d".into())])?;
        let name = data["chart"]["result"][0]["meta"]["exchangeTimezoneName"].as_str();
        let tz: Tz = name.and_then(|n| n.parse().ok()).ok_or_else(|| {
            Failure::new("YFTzMissingError", format!("${symbol}: possibly delisted; no timezone found"))
        })?;
        cache().insert(symbol.to_string(), tz);
        Ok(tz)
    }

    fn history(&self, d: &Download<'_>, start: i64, interval: &str) -> std::result::Result<Frame, Failure> {
        let tz = self.timezone(d.symbol)?;
        let daily = matches!(d.timeframe, "1d" | "1wk");
        // Daily requests are made in days of the exchange, end day included.
        let (from, to) = if daily {
            let last = calendar::day(d.end.div_euclid(SECOND)) + 1;
            (local_midnight(calendar::day(start.div_euclid(SECOND)), tz), local_midnight(last, tz))
        } else {
            (start.div_euclid(SECOND), d.end.div_euclid(SECOND))
        };
        let query = vec![
            ("period1", from.to_string()),
            ("period2", to.to_string()),
            ("interval", interval.to_string()),
            ("includePrePost", "False".into()),
            ("events", "div,splits,capitalGains".into()),
        ];
        let data = self.chart(d.symbol, &query)?;
        let chart = &data["chart"];
        if let Some(reason) = chart["error"]["description"].as_str() {
            return Err(Failure::new("YFPricesMissingError", format!("${}: {reason}", d.symbol)));
        }
        let result = &chart["result"][0];
        if result["indicators"]["quote"][0].as_object().is_none_or(|q| q.is_empty()) {
            let limit = |us: i64, extra: i64| {
                let ts = us.div_euclid(SECOND) + extra;
                if daily {
                    calendar::ymd(ts)
                } else {
                    calendar::utc(ts).format("%Y-%m-%d %H:%M:%S+00:00").to_string()
                }
            };
            let (a, b) = (limit(start, 0), limit(d.end, if daily { DAY } else { 0 }));
            let msg = format!("${}: possibly delisted; no price data found  ({interval} {a} -> {b})", d.symbol);
            return Err(Failure::new("YFPricesMissingError", msg));
        }
        parse_chart(result, interval, to, d.adjustment != Some(PRICE_RETURN))
    }

    /// Symbols that match a text. Empty on any failure.
    pub fn search(&self, text: &str, limit: usize) -> Vec<Value> {
        let flag = |on: bool| if on { "True" } else { "False" }.to_string();
        let query = vec![
            ("q", text.to_string()),
            ("quotesCount", limit.to_string()),
            ("enableFuzzyQuery", flag(false)),
            ("newsCount", "0".into()),
            ("quotesQueryId", "tss_match_phrase_query".into()),
            ("newsQueryId", "news_cie_vespa".into()),
            ("listsCount", "8".into()),
            ("enableCb", flag(true)),
            ("enableNavLinks", flag(false)),
            ("enableResearchReports", flag(false)),
            ("enableCulturalAssets", flag(false)),
            ("recommendedCount", "8".into()),
        ];
        let answer = self.get("/v1/finance/search", &query, Duration::from_secs(4)).ok();
        let data: Value = answer.and_then(|r| serde_json::from_str(&r.body).ok()).unwrap_or_default();
        let text = |q: &Value, k: &str| q[k].as_str().filter(|s| !s.is_empty()).map(str::to_string);
        let quotes = data["quotes"].as_array().into_iter().flatten();
        quotes
            .filter_map(|q| {
                let symbol = text(q, "symbol")?;
                let name = text(q, "shortname").or_else(|| text(q, "longname")).unwrap_or_else(|| symbol.clone());
                Some(json!({
                    "symbol": symbol,
                    "name": name,
                    "type": title(q["quoteType"].as_str().unwrap_or("")),
                    "exchange": text(q, "exchange").unwrap_or_default(),
                }))
            })
            .collect()
    }
}

/// `EQUITY` to `Equity`.
fn title(s: &str) -> String {
    let mut start = true;
    let step = |c: char| {
        let out: String = if start { c.to_uppercase().collect() } else { c.to_lowercase().collect() };
        start = !c.is_alphabetic();
        out
    };
    s.chars().map(step).collect()
}

impl DataProvider for Yahoo {
    fn fetch(&self, d: &Download<'_>) -> Result<Candles> {
        let empty = Candles { source: "yfinance".into(), ..Candles::default() };
        let mut start = d.start;
        if let Some(days) = max_lookback_days(d.timeframe) {
            start = start.max((self.now)() - days * DAY * SECOND);
            if start >= d.end {
                return Ok(empty);
            }
        }
        let interval = if d.timeframe == "4h" { "1h" } else { d.timeframe };
        let raw = self.retry.run(|| self.history(d, start, interval)).map_err(|e| Error::Data {
            offline: e.is_offline(),
            msg: if e.class == "OfflineError" {
                tr!("No connection: {error}", error = e)
            } else {
                tr!("Yahoo Finance request failed for {symbol}: {error}", symbol = d.symbol, error = e)
            },
        })?;
        if raw.is_empty() {
            return Ok(empty);
        }
        let (frame, repairs) = clean(&raw);
        Ok(if d.timeframe == "4h" {
            Candles { frame: resample_4h(&frame), repairs, ..empty }
        } else {
            Candles { frame, repairs, ..empty }
        })
    }
}
