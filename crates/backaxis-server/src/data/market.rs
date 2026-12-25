//! Candles with an incremental SQLite cache.
//!
//! The first request of a (symbol, timeframe, range) downloads it and stores it. Later ones are
//! served from disk, and only the missing head and tail are downloaded. The last stored candle is
//! always downloaded again, because it may have been saved while it was still forming.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

use backaxis_engine::assets::{
    detect_source, normalize_symbol, resolve_adjustment, Source, PRICE_RETURN, TOTAL_RETURN,
};
use backaxis_engine::calendar::{self, ymd, DAY};
use backaxis_engine::context::fetch_guard;
use backaxis_engine::frame::Frame;
use backaxis_engine::host::{Host, Query, When};
use backaxis_engine::i18n::num;
use backaxis_engine::logbook::RunLog;
use backaxis_engine::{sample, timeframe, tr, Error, Result};
use serde_json::{json, Value};

use super::exchanges::{Crypto, FALLBACKS};
use super::http::{Http, Net};
use super::retry::{NetworkState, Retry};
use super::yahoo::Yahoo;
use super::{csv, Candles, DataProvider, Download, SECOND};
use crate::store::{split_key, storage_key, SeriesMeta, Store};

/// Current time in UTC microseconds.
pub type Clock = Arc<dyn Fn() -> i64 + Send + Sync>;

pub fn system_clock() -> Clock {
    Arc::new(|| chrono::Utc::now().timestamp_micros())
}

/// Online symbol search.
pub type Search = Arc<dyn Fn(&str, usize) -> Vec<Value> + Send + Sync>;

/// One lock per (cache key, timeframe), so a series is never downloaded twice at once.
type SeriesLocks = Mutex<HashMap<(String, String), Arc<Mutex<()>>>>;

pub struct MarketData {
    store: Arc<Store>,
    stocks: Arc<dyn DataProvider>,
    crypto: Arc<dyn DataProvider>,
    search: Search,
    network: Arc<NetworkState>,
    now: Clock,
    locks: SeriesLocks,
}

fn count(n: usize) -> String {
    num(n as f64, 0)
}

fn seconds(us: i64) -> i64 {
    us.div_euclid(SECOND)
}

impl MarketData {
    /// Market data from Yahoo Finance and the crypto exchanges.
    pub fn new(store: Arc<Store>) -> Self {
        Self::with_http(store, Arc::new(Net::default()), Retry::default(), system_clock())
    }

    pub fn with_http(store: Arc<Store>, http: Arc<dyn Http>, retry: Retry, now: Clock) -> Self {
        let network = retry.network.clone();
        let yahoo = Arc::new(Yahoo::new(http.clone(), retry.clone(), now.clone()));
        let crypto = Arc::new(Crypto::new(http, retry, now.clone()));
        let finder = yahoo.clone();
        let search: Search = Arc::new(move |text, limit| finder.search(text, limit));
        MarketData { search, now, network, ..Self::with_providers(store, yahoo, crypto) }
    }

    /// Market data from other sources, without online search.
    pub fn with_providers(store: Arc<Store>, stocks: Arc<dyn DataProvider>, crypto: Arc<dyn DataProvider>) -> Self {
        MarketData {
            store,
            stocks,
            crypto,
            search: Arc::new(|_, _| Vec::new()),
            network: Arc::default(),
            now: system_clock(),
            locks: Mutex::default(),
        }
    }

    pub fn with_search(self, search: Search) -> Self {
        MarketData { search, ..self }
    }

    /// Reads the time from `now`, in UTC microseconds.
    pub fn with_clock(self, now: Clock) -> Self {
        MarketData { now, ..self }
    }

    /// Current time in UTC seconds.
    pub fn now(&self) -> i64 {
        seconds((self.now)())
    }

    pub fn store(&self) -> &Arc<Store> {
        &self.store
    }

    pub fn network(&self) -> &NetworkState {
        &self.network
    }

    /// Symbols of the provider that match a text. Empty on any failure.
    pub fn search_online(&self, text: &str, limit: usize) -> Vec<Value> {
        (self.search)(text, limit)
    }

    /// Key under which a series is stored.
    pub fn cache_key(symbol: &str, adjustment: Option<&str>) -> String {
        let symbol = normalize_symbol(symbol);
        storage_key(&symbol, resolve_adjustment(&symbol, adjustment))
    }

    fn lock_for(&self, key: &str, tf: &str) -> Arc<Mutex<()>> {
        let mut locks = self.locks.lock().unwrap_or_else(PoisonError::into_inner);
        locks.entry((key.to_string(), tf.to_string())).or_default().clone()
    }

    fn limit(&self, when: When<'_>, default: i64) -> Result<i64> {
        match when {
            When::Default => Ok(default),
            When::At(ts) => Ok(ts * SECOND),
            When::Date(text) => calendar::parse_iso_micros(text)
                .ok_or_else(|| Error::value(format!("Unknown datetime string format, unable to parse: {text}"))),
        }
    }

    fn fetch(&self, q: &Request<'_>, start: i64, end: i64, log: &RunLog) -> Result<Candles> {
        if let Some(guard) = fetch_guard() {
            guard(q.symbol, q.timeframe)?;
        }
        let settings = self.store.get_settings()?;
        let exchange = settings.get("crypto_exchange").map_or("binance".into(), backaxis_engine::num::py_str);
        let fallbacks: Vec<String> = match settings.get("crypto_fallback_exchanges") {
            None => FALLBACKS.map(String::from).to_vec(),
            Some(Value::String(s)) => s.split([',', ';']).map(str::to_string).collect(),
            Some(v) => v.as_array().into_iter().flatten().map(backaxis_engine::num::py_str).collect(),
        };
        let request = Download {
            symbol: q.symbol,
            timeframe: q.timeframe,
            start,
            end,
            adjustment: q.adjustment,
            exchange: &exchange,
            fallbacks: &fallbacks,
        };
        if detect_source(q.symbol) != Source::Crypto {
            return self.stocks.fetch(&request);
        }
        let mut got = self.crypto.fetch(&request)?;
        // Exchanges answer with their name; other providers with a source of their own.
        if got.source != "ccxt" {
            if got.source != exchange {
                log.warn(tr!("{exchange} unavailable, data served by {used}", exchange = exchange, used = got.source));
            }
            got.source = format!("ccxt:{}", got.source);
        }
        Ok(got)
    }

    pub fn get_candles(&self, query: &Query<'_>, log: &RunLog) -> Result<Frame> {
        let symbol = normalize_symbol(query.symbol);
        let tf = query.timeframe;
        let adjustment = resolve_adjustment(&symbol, query.adjustment);
        let Some(bar) = timeframe::seconds(tf) else {
            let options: Vec<&str> = timeframe::TIMEFRAMES.iter().map(|t| t.0).collect();
            let text = "Unsupported timeframe '{timeframe}'. Use one of {options}";
            return Err(Error::data(tr!(text, timeframe = tf, options = options.join(", "))));
        };
        let day = DAY * SECOND;
        let now = (self.now)();
        let start = self.limit(query.start, now - 365 * 5 * day)?;
        let mut end = self.limit(query.end, now)?.min(now);
        if end.rem_euclid(day) < 60 * SECOND && end < now - day {
            end += day - SECOND; // the end date is included
        }
        if start >= end {
            return Err(Error::data(tr!("Start date must be before end date")));
        }
        let key = storage_key(&symbol, adjustment);
        let request = Request { symbol: &symbol, key: &key, timeframe: tf, adjustment, start, end, bar: bar * SECOND };
        let lock = self.lock_for(&key, tf);
        let _guard = lock.lock().unwrap_or_else(PoisonError::into_inner);
        let source = detect_source(&symbol);
        let df = if matches!(source, Source::Csv | Source::Demo) {
            self.local_series(&request, source, log)?
        } else {
            self.update_series(&request, query.refresh, log)?;
            self.store.load_candles(&key, tf, Some(seconds(start)), Some(seconds(end)))?
        };
        let (Some(first), Some(last)) = (df.ts.first(), df.ts.last()) else {
            let text = "No data for {symbol} ({timeframe}) between {start} and {end}";
            let (a, b) = (ymd(seconds(start)), ymd(seconds(end)));
            return Err(Error::data(tr!(text, symbol = symbol, timeframe = tf, start = a, end = b)));
        };
        match source {
            Source::Demo => {
                let text = "Loaded {n} candles of the demo dataset {symbol} (synthetic)";
                log.info(tr!(text, n = count(df.len()), symbol = symbol));
                log.add_source(&symbol, "demo");
            }
            Source::Csv => {
                let text = "Loaded {n} candles for {symbol} from imported CSV";
                log.info(tr!(text, n = count(df.len()), symbol = symbol));
                log.add_source(&symbol, "csv");
            }
            _ => {
                let text = "{n} candles ready ({start} → {end})";
                log.info(tr!(text, n = count(df.len()), start = ymd(*first), end = ymd(*last)));
            }
        }
        Ok(df)
    }

    /// Imported and demo series, which are only in the cache.
    fn local_series(&self, q: &Request<'_>, source: Source, log: &RunLog) -> Result<Frame> {
        if self.store.get_meta(q.key, q.timeframe)?.is_none() {
            if source != Source::Demo {
                let text = "Imported series {symbol} not found in cache; import the CSV again";
                return Err(Error::data(tr!(text, symbol = q.symbol)));
            }
            self.import_demo(q.symbol, q.timeframe, log)?;
        }
        self.store.load_candles(q.symbol, q.timeframe, Some(seconds(q.start)), Some(seconds(q.end)))
    }

    /// Ranges of a request that are not in the cache.
    fn missing(&self, q: &Request<'_>, meta: Option<&SeriesMeta>, refresh: bool) -> Result<Vec<(i64, i64)>> {
        let Some(meta) = meta.filter(|_| !refresh) else { return Ok(vec![(q.start, q.end)]) };
        let (from, to) = (meta.coverage_start * SECOND, meta.coverage_end * SECOND);
        let mut out = Vec::new();
        if q.start < from - q.bar {
            out.push((q.start, from));
        }
        if q.end > to + q.bar {
            let last = self.store.last_ts(q.key, q.timeframe)?.map_or(to, |t| t * SECOND);
            out.push((last.min(to), q.end));
        }
        Ok(out)
    }

    /// Downloads what is missing of a request.
    fn update_series(&self, q: &Request<'_>, refresh: bool, log: &RunLog) -> Result<()> {
        let (symbol, tf) = (q.symbol, q.timeframe);
        let source = if detect_source(symbol) == Source::Crypto { "ccxt" } else { "yfinance" };
        let mut meta = self.store.get_meta(q.key, tf)?;
        if tf == "1wk" && meta.as_ref().is_some_and(|m| m.source == "ccxt:bitstamp") {
            // Releases before 0.8.0 stored bars of three days as weekly ones.
            self.store.delete_series(q.key, Some(tf))?;
            meta = None;
        }
        if self.store.last_ts(q.key, tf)?.is_none() {
            meta = None; // a range without any candle is not known
        }
        let mut segments = self.missing(q, meta.as_ref(), refresh)?;
        let serve_offline = || {
            let text = "Local data (offline): {symbol} {timeframe} served from the SQLite cache";
            log.warn(tr!(text, symbol = symbol, timeframe = tf));
            log.mark_offline();
        };
        if q.adjustment == Some(PRICE_RETURN) {
            log.info(tr!("Price return series (splits only, dividends excluded): {symbol}", symbol = symbol));
        }
        if segments.is_empty() {
            log.info(tr!("Cache hit: {symbol} {timeframe} served from local SQLite", symbol = symbol, timeframe = tf));
        } else if meta.is_some() && self.network.is_offline() {
            serve_offline();
            segments.clear();
        }
        let mut used = meta.as_ref().map_or(source.to_string(), |m| m.source.clone());
        for (start, end) in segments {
            let (from, to) = (ymd(seconds(start)), ymd(seconds(end)));
            let text = "Downloading {symbol} {timeframe} {start} → {end} ({source})";
            log.info(tr!(text, symbol = symbol, timeframe = tf, start = from, end = to, source = source));
            let got = match self.fetch(q, start, end, log) {
                Ok(got) => got,
                Err(e @ Error::Data { .. }) => {
                    let offline = e.is_offline() || self.network.is_offline();
                    if meta.is_none() {
                        let text = "No connection and no local data for {symbol} ({timeframe})";
                        let msg = tr!(text, symbol = symbol, timeframe = tf);
                        return Err(if offline { Error::Data { msg, offline } } else { e });
                    }
                    if offline {
                        serve_offline();
                        break;
                    }
                    log.warn(tr!("{error}. Using cached data only.", error = e));
                    log.mark_fetch_failed();
                    continue;
                }
                Err(e) => return Err(e),
            };
            used = got.source;
            let made = got.repairs.made();
            if !made.is_empty() {
                let details: Vec<String> = made.iter().map(|(k, v)| format!("{k}={v}")).collect();
                let msg = tr!("Data cleaning for {symbol}: {details}", symbol = symbol, details = details.join(", "));
                // Repaired bounds are routine in forex series; dropped rows deserve a warning.
                if made.keys().any(|k| k != "ohlc_repaired") {
                    log.warn(msg);
                } else {
                    log.info(msg);
                }
            }
            let n = self.store.upsert_candles(q.key, tf, &got.frame)?;
            log.info(tr!("Stored {n} candles in cache", n = count(n)));
            log.info(tr!("Source: {source}", source = used));
            log.add_download(symbol);
            if n == 0 && meta.is_none() {
                continue; // nothing is known yet: the next request asks again
            }
            let mut range = (seconds(start), seconds(end));
            if let Some(m) = meta.as_ref().filter(|_| !refresh) {
                range = (range.0.min(m.coverage_start), range.1.max(m.coverage_end));
            }
            self.store.set_meta(q.key, tf, &used, range, Some(q.adjustment.unwrap_or(TOTAL_RETURN)))?;
            meta = self.store.get_meta(q.key, tf)?;
        }
        log.add_source(symbol, &used);
        Ok(())
    }

    /// Downloads again a cached series. `symbol` may be a cache key (`AAPL#PR`).
    pub fn refresh_series(&self, symbol: &str, tf: &str, log: &RunLog, adjustment: Option<&str>) -> Result<Frame> {
        let normalized = normalize_symbol(symbol);
        let (display, key_adjustment) = split_key(&normalized);
        let adjustment = Some(adjustment.unwrap_or(key_adjustment));
        let meta = self.store.get_meta(&Self::cache_key(display, adjustment), tf)?;
        let start = meta.map_or(When::Default, |m| When::At(m.coverage_start));
        self.get_candles(&Query { symbol: display, timeframe: tf, start, adjustment, ..Query::default() }, log)
    }

    /// Copies a bundled demo series into the cache.
    fn import_demo(&self, symbol: &str, tf: &str, log: &RunLog) -> Result<()> {
        let Some(df) = sample::load(symbol) else {
            let options: Vec<&str> = sample::DEMO_SERIES.iter().map(|d| d.symbol).collect();
            let text = "Unknown demo series {symbol}. Available: {options}";
            return Err(Error::data(tr!(text, symbol = symbol, options = options.join(", "))));
        };
        if tf != "1d" {
            return Err(Error::data(tr!("The demo dataset is daily only: use the 1D timeframe")));
        }
        self.store_whole(symbol, tf, "demo", &df)?;
        log.info(tr!("Demo dataset {symbol} loaded (synthetic, bundled with BackAxis)", symbol = symbol));
        Ok(())
    }

    fn store_whole(&self, symbol: &str, tf: &str, source: &str, df: &Frame) -> Result<()> {
        self.store.upsert_candles(symbol, tf, df)?;
        self.store.set_meta(symbol, tf, source, (df.ts[0], df.ts[df.len() - 1]), None)
    }

    /// Candles stored under a cache key, without any download.
    pub fn load_cached(&self, key: &str, tf: &str) -> Result<Frame> {
        self.store.load_candles(&normalize_symbol(key), tf, None, None)
    }

    /// Stores a CSV file as `CSV:<NAME>`, replacing the previous one.
    pub fn import_csv(&self, name: &str, content: &str, tf: Option<&str>) -> Result<Value> {
        let (df, _) = csv::parse(content)?;
        let tf = tf.filter(|t| !t.is_empty()).unwrap_or_else(|| csv::infer_timeframe(&df));
        let stem = name.rsplit_once('.').map_or(name, |x| x.0);
        let clean: String = stem.chars().filter(|c| c.is_alphanumeric() || "-_ .".contains(*c)).collect();
        let clean = Some(clean.trim()).filter(|c| !c.is_empty()).unwrap_or("data");
        let symbol = format!("CSV:{}", clean.to_uppercase());
        self.store.delete_series(&symbol, Some(tf))?;
        self.store_whole(&symbol, tf, "csv", &df)?;
        let iso = |ts: i64| calendar::utc(ts).format("%Y-%m-%dT%H:%M:%S+00:00").to_string();
        Ok(json!({
            "symbol": symbol,
            "timeframe": tf,
            "rows": df.len(),
            "start": iso(df.ts[0]),
            "end": iso(df.ts[df.len() - 1]),
        }))
    }
}

/// A normalized request. Times are UTC microseconds.
struct Request<'a> {
    symbol: &'a str,
    key: &'a str,
    timeframe: &'a str,
    adjustment: Option<&'static str>,
    start: i64,
    end: i64,
    bar: i64,
}

impl Host for MarketData {
    fn candles(&self, query: &Query<'_>, log: &RunLog) -> Result<Frame> {
        self.get_candles(query, log)
    }
}
