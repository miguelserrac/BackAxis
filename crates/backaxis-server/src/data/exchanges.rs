//! Crypto candles from the public REST API of the exchanges, with backups.
//!
//! Pairs are written `BASE/QUOTE` (spot) or `BASE/QUOTE:QUOTE` (linear perpetual, where the
//! exchange has them). Pages are requested one after another until the end of the range.

use std::sync::Arc;
use std::time::{Duration, Instant};

use backaxis_engine::frame::Frame;
use backaxis_engine::{timeframe, tr, Error, Result};
use serde_json::Value;

use super::http::{Http, Query, Response};
use super::retry::{Failure, Retry};
use super::{clean, Candles, DataProvider, Download, SECOND};

/// Backups tried in order when the settings have none.
pub const FALLBACKS: [&str; 6] = ["kraken", "coinbase", "okx", "kucoin", "bybit", "binance"];

const TIMEOUT: Duration = Duration::from_secs(20);
const PAGE: i64 = 1000;
const MAX_PAGES: usize = 2000;

/// Timestamp in milliseconds, then open, high, low, close and volume.
type Candle = (i64, [f64; 5]);

#[derive(Clone, Copy, PartialEq, Debug)]
enum Exchange {
    Binance,
    Bitstamp,
    Bybit,
    Coinbase,
    Kraken,
    Kucoin,
    Okx,
}

use Exchange::*;

struct Market<'a> {
    base: &'a str,
    quote: &'a str,
    perpetual: bool,
}

struct PageRequest<'a> {
    symbol: &'a str,
    timeframe: &'a str,
    /// First candle wanted and current time, in milliseconds.
    since: i64,
    now: i64,
}

fn bad_symbol(name: &str, symbol: &str) -> Failure {
    Failure::new("BadSymbol", format!("{name} does not have market symbol {symbol}"))
}

impl Exchange {
    fn find(name: &str) -> Option<Exchange> {
        [Binance, Bitstamp, Bybit, Coinbase, Kraken, Kucoin, Okx].into_iter().find(|e| e.name() == name)
    }

    fn name(self) -> &'static str {
        match self {
            Binance => "binance",
            Bitstamp => "bitstamp",
            Bybit => "bybit",
            Coinbase => "coinbase",
            Kraken => "kraken",
            Kucoin => "kucoin",
            Okx => "okx",
        }
    }

    /// Minimum time between requests, from the published limits.
    fn pace(self) -> Duration {
        Duration::from_millis(match self {
            Binance => 20,
            Bitstamp => 75,
            Bybit => 100,
            Coinbase => 100,
            Kraken => 1200,
            Kucoin => 23,
            Okx => 110,
        })
    }

    /// Candles that the exchange returns at most in a page.
    fn page_limit(self) -> i64 {
        match self {
            Coinbase | Okx => 300,
            _ => PAGE,
        }
    }

    /// Name of a bar size. Sizes that the exchange lacks are sent as they are, and it refuses them.
    fn interval(self, tf: &str) -> &'static str {
        let row = match self {
            Binance => ["15m", "1h", "4h", "1d", "1w"],
            Bitstamp => ["900", "3600", "14400", "86400", ""], // no weekly bars
            Bybit => ["15", "60", "240", "D", "W"],
            Coinbase => ["FIFTEEN_MINUTE", "ONE_HOUR", "4h", "ONE_DAY", "1w"],
            Kraken => ["15", "60", "240", "1440", "10080"],
            Kucoin => ["15min", "1hour", "4hour", "1day", "1week"],
            Okx => ["15m", "1H", "4H", "1Dutc", "1Wutc"],
        };
        let i = timeframe::TIMEFRAMES.iter().position(|t| t.0 == tf).unwrap_or(3);
        row[i]
    }

    fn market(self, symbol: &str) -> std::result::Result<Market<'_>, Failure> {
        let unknown = || bad_symbol(self.name(), symbol);
        let (base, quote) = symbol.split_once('/').ok_or_else(unknown)?;
        let (quote, settle) = quote.split_once(':').map_or((quote, None), |(q, s)| (q, Some(s)));
        let valid = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric());
        let listed = settle.is_none_or(|s| s == quote && matches!(self, Binance | Bybit | Okx));
        if !valid(base) || !valid(quote) || !listed {
            return Err(unknown());
        }
        Ok(Market { base, quote, perpetual: settle.is_some() })
    }

    fn request(self, m: &Market<'_>, p: &PageRequest<'_>) -> (String, Query) {
        let (interval, limit, since) = (self.interval(p.timeframe).to_string(), self.page_limit(), p.since);
        let step = timeframe::seconds(p.timeframe).unwrap_or(86_400) * 1000;
        let joined = format!("{}{}", m.base, m.quote);
        let dashed = format!("{}-{}", m.base, m.quote);
        let seconds = |ms: i64| ms.div_euclid(1000).to_string();
        match self {
            Binance => {
                let host =
                    if m.perpetual { "https://fapi.binance.com/fapi/v1" } else { "https://api.binance.com/api/v3" };
                let query = vec![
                    ("symbol", joined),
                    ("interval", interval),
                    ("limit", limit.to_string()),
                    ("startTime", since.to_string()),
                ];
                (format!("{host}/klines"), query)
            }
            Bitstamp => {
                let query = vec![
                    ("step", interval),
                    ("start", seconds(since)),
                    ("end", (since.div_euclid(1000) + step / 1000 * limit - 1).to_string()),
                    ("limit", limit.to_string()),
                ];
                (format!("https://www.bitstamp.net/api/v2/ohlc/{}/", joined.to_lowercase()), query)
            }
            Bybit => {
                let query = vec![
                    ("category", if m.perpetual { "linear" } else { "spot" }.to_string()),
                    ("symbol", joined),
                    ("interval", interval),
                    ("start", ((since + step - 1).div_euclid(step) * step).to_string()),
                    ("limit", limit.to_string()),
                ];
                ("https://api.bybit.com/v5/market/kline".into(), query)
            }
            Coinbase => {
                let end = since.div_euclid(1000) + step / 1000 * limit;
                let query = vec![("granularity", interval), ("start", seconds(since)), ("end", end.to_string())];
                (format!("https://api.coinbase.com/api/v3/brokerage/market/products/{dashed}/candles"), query)
            }
            Kraken => {
                let from = since.div_euclid(1000) - step / 1000;
                let query = vec![("pair", joined), ("interval", interval), ("since", from.to_string())];
                ("https://api.kraken.com/0/public/OHLC".into(), query)
            }
            Kucoin => {
                let query = vec![
                    ("symbol", dashed),
                    ("type", interval),
                    ("startAt", seconds(since)),
                    ("endAt", seconds(since + step * limit)),
                ];
                ("https://api.kucoin.com/api/v1/market/candles".into(), query)
            }
            Okx => {
                // Older candles are served by another address.
                let recent = since >= p.now - 1439 * step;
                let query = vec![
                    ("instId", if m.perpetual { format!("{dashed}-SWAP") } else { dashed }),
                    ("bar", interval),
                    ("limit", limit.to_string()),
                    ("before", (since - 1).max(0).to_string()),
                    ("after", (since + step * limit).to_string()),
                ];
                let path = if recent { "candles" } else { "history-candles" };
                (format!("https://www.okx.com/api/v5/market/{path}"), query)
            }
        }
    }

    /// Failure reported by the exchange, if the response is one.
    fn failure(self, r: &Response, data: &Value, symbol: &str, url: &str) -> Option<Failure> {
        let id = self.name();
        let text = |v: &Value| v.as_str().map_or_else(|| v.to_string(), str::to_string);
        let unknown = || Some(bad_symbol(id, symbol));
        let class = match self {
            Binance if data["code"] == -1121 => return unknown(),
            Binance => None,
            Bitstamp if r.status == 404 => return unknown(),
            Bitstamp => None,
            Bybit => {
                let msg = text(&data["retMsg"]).to_lowercase();
                match data["retCode"].as_i64() {
                    None | Some(0) => None,
                    Some(_) if msg.contains("symbol") => return unknown(),
                    Some(10006 | 10018) => Some("RateLimitExceeded"),
                    Some(_) => Some("ExchangeError"),
                }
            }
            Coinbase if text(&data["message"]).contains("product_id") => return unknown(),
            Coinbase if r.status == 400 && data["error"].is_string() => Some("ExchangeError"),
            Coinbase => None,
            Kraken => match data["error"][0].as_str() {
                None => None,
                Some(e) if e.contains("Unknown asset pair") || e.contains("Invalid asset pair") => return unknown(),
                Some(e) if ["ate limit", "Too many requests", "lockout"].iter().any(|h| e.contains(h)) => {
                    Some("DDoSProtection")
                }
                Some(e) if e.starts_with("EService") || e.contains("Internal error") => Some("ExchangeNotAvailable"),
                Some(_) => Some("ExchangeError"),
            },
            Kucoin => match text(&data["code"]).as_str() {
                "null" | "200000" => None,
                _ if text(&data["msg"]).contains("trading pair") => return unknown(),
                "429" | "429000" => Some("RateLimitExceeded"),
                "500" | "503" | "500000" => Some("ExchangeNotAvailable"),
                _ => Some("ExchangeError"),
            },
            Okx => match text(&data["code"]).as_str() {
                "null" | "0" => None,
                "51001" => return unknown(),
                "50011" | "50040" | "50061" => Some("RateLimitExceeded"),
                "50001" | "50005" | "50013" | "50026" => Some("ExchangeNotAvailable"),
                _ => Some("ExchangeError"),
            },
        };
        if let Some(class) = class {
            return Some(Failure::new(class, format!("{id} {}", r.body)));
        }
        let class = match r.status {
            200..=299 => return None,
            403 if self == Bybit => "RateLimitExceeded",
            429 => "RateLimitExceeded",
            418 => "DDoSProtection",
            408 | 504 => "RequestTimeout",
            401 | 407 | 511 => "AuthenticationError",
            422 => "ExchangeError",
            _ => "ExchangeNotAvailable",
        };
        Some(Failure::new(class, format!("{id} GET {url} {} {} {}", r.status, r.reason, r.body)))
    }

    /// Candles of a response, sorted.
    fn parse(self, data: &Value, m: &Market<'_>) -> Vec<Candle> {
        let list = match self {
            Binance => data,
            Bitstamp => &data["data"]["ohlc"],
            Bybit => &data["result"]["list"],
            Coinbase => &data["candles"],
            // The pair is keyed by the exchange's own name for it.
            Kraken => {
                let result = data["result"].as_object().into_iter().flatten();
                result.filter(|(k, _)| *k != "last").map(|x| x.1).next().unwrap_or(&Value::Null)
            }
            Kucoin | Okx => &data["data"],
        };
        let num = |v: &Value| match v {
            Value::String(s) => s.parse().unwrap_or(f64::NAN),
            v => v.as_f64().unwrap_or(f64::NAN),
        };
        let time = |v: &Value| v.as_i64().or_else(|| v.as_str()?.parse().ok());
        let row = |c: &Value| -> Option<Candle> {
            let by_index = |ix: [usize; 5]| ix.map(|i| num(&c[i]));
            let by_name = || ["open", "high", "low", "close", "volume"].map(|k| num(&c[k]));
            Some(match self {
                Binance | Bybit => (time(&c[0])?, by_index([1, 2, 3, 4, 5])),
                Okx => (time(&c[0])?, by_index([1, 2, 3, 4, if m.perpetual { 6 } else { 5 }])),
                Kraken => (time(&c[0])? * 1000, by_index([1, 2, 3, 4, 6])),
                Kucoin => (time(&c[0])? * 1000, by_index([1, 3, 4, 2, 5])),
                Bitstamp => (time(&c["timestamp"])? * 1000, by_name()),
                Coinbase => (time(&c["start"])? * 1000, by_name()),
            })
        };
        let mut out: Vec<Candle> = list.as_array().into_iter().flatten().filter_map(row).collect();
        out.sort_by_key(|c| c.0);
        out
    }

    fn page(self, http: &dyn Http, p: &PageRequest<'_>) -> std::result::Result<Vec<Candle>, Failure> {
        let id = self.name();
        let market = self.market(p.symbol)?;
        let (url, query) = self.request(&market, p);
        let r = http.get(&url, &query, TIMEOUT).map_err(|e| Failure {
            class: if e.class == "Timeout" { "RequestTimeout" } else { "NetworkError" },
            msg: format!("{id} GET {url}"),
            unreachable: e.is_offline(),
        })?;
        let data: Option<Value> = serde_json::from_str(&r.body).ok();
        if let Some(e) = self.failure(&r, data.as_ref().unwrap_or(&Value::Null), p.symbol, &url) {
            return Err(e);
        }
        let data = data.ok_or_else(|| Failure::new("BadResponse", format!("{id} GET {url} is not JSON")))?;
        let mut rows = self.parse(&data, &market);
        rows.retain(|c| c.0 >= p.since && c.0 != 0);
        rows.truncate(self.page_limit() as usize);
        Ok(rows)
    }
}

pub struct Crypto {
    http: Arc<dyn Http>,
    retry: Retry,
    now: Arc<dyn Fn() -> i64 + Send + Sync>,
}

impl Crypto {
    /// `now` returns UTC microseconds.
    pub fn new(http: Arc<dyn Http>, retry: Retry, now: Arc<dyn Fn() -> i64 + Send + Sync>) -> Self {
        Crypto { http, retry, now }
    }

    /// Every candle of the range in one exchange.
    fn download(&self, ex: Exchange, d: &Download<'_>) -> std::result::Result<Vec<Candle>, Failure> {
        if ex == Bitstamp && d.timeframe == "1wk" {
            return Err(Failure::new("NotSupported", "bitstamp has no weekly candles"));
        }
        let (start, end) = (d.start.div_euclid(1000), d.end.div_euclid(1000));
        let step = timeframe::seconds(d.timeframe).unwrap_or(86_400) * 1000;
        let mut rows = Vec::new();
        let mut since = start;
        let mut last_call: Option<Instant> = None;
        for _ in 0..MAX_PAGES {
            if since > end {
                break;
            }
            let batch = self.retry.run(|| {
                if let Some(wait) = last_call.and_then(|t| ex.pace().checked_sub(t.elapsed())) {
                    (self.retry.sleep)(wait);
                }
                last_call = Some(Instant::now());
                let now = (self.now)().div_euclid(1000);
                ex.page(self.http.as_ref(), &PageRequest { symbol: d.symbol, timeframe: d.timeframe, since, now })
            })?;
            let Some(&(last, _)) = batch.last() else { break };
            let n = batch.len();
            rows.extend(batch);
            since = last + step;
            if n < 2 {
                break;
            }
        }
        rows.retain(|c| c.0 >= start && c.0 <= end);
        Ok(rows)
    }
}

impl DataProvider for Crypto {
    fn fetch(&self, d: &Download<'_>) -> Result<Candles> {
        let mut names = vec![d.exchange.to_string()];
        for name in d.fallbacks.iter().map(|n| n.trim().to_lowercase()).filter(|n| !n.is_empty()) {
            if !names.contains(&name) {
                names.push(name);
            }
        }
        let mut errors = Vec::new();
        let mut offline = false;
        let mut empty = None;
        for name in names {
            let ex = Exchange::find(&name).ok_or_else(|| Error::data(tr!("Unknown exchange '{name}'", name = name)))?;
            match self.download(ex, d) {
                Ok(rows) => {
                    let mut raw = Frame::with_capacity(rows.len());
                    rows.iter().for_each(|(ms, row)| raw.push(ms.div_euclid(SECOND / 1000), *row));
                    let (frame, repairs) = clean(&raw);
                    let candles = Candles { frame, repairs, source: name };
                    if !candles.frame.is_empty() {
                        return Ok(candles);
                    }
                    // Some exchanges answer nothing when the range starts before the listing.
                    empty.get_or_insert(candles);
                    continue;
                }
                Err(e) if e.class == "OfflineError" => errors.push(format!("{name}: offline")),
                Err(e) => {
                    let msg: String = e.msg.chars().take(160).collect();
                    errors.push(format!("{name}: {} {msg}", e.class));
                    if !e.is_offline() {
                        // Pair not listed, regional restriction...: another exchange may have it.
                        continue;
                    }
                }
            }
            // Without a connection the backups would fail the same way.
            offline = true;
            break;
        }
        if let Some(candles) = empty.filter(|_| !offline) {
            return Ok(candles);
        }
        let msg = tr!("Crypto data unavailable. {details}", details = errors.join(" | "));
        Err(Error::Data { msg, offline })
    }
}
