//! Providers against recorded responses (`tests/fixtures/providers`): the same requests
//! must be made and the same candles obtained from the answers as yfinance and ccxt did.

mod common;

use std::sync::{Arc, Mutex};
use std::time::Duration;

use backaxis_engine::Error;
use backaxis_server::data::exchanges::Crypto;
use backaxis_server::data::http::{Http, Query, Response};
use backaxis_server::data::retry::{Failure, Retry};
use backaxis_server::data::yahoo::Yahoo;
use backaxis_server::data::{csv, Candles, DataProvider, Download, SECOND};
use common::*;
use serde_json::{json, Value};

/// Answers with recorded responses, and checks that each one is requested.
struct Replay {
    /// Requests of this case, and the ones of the whole file (timezones are asked only once).
    own: Vec<Value>,
    all: Vec<Value>,
    used: Mutex<Vec<bool>>,
}

impl Replay {
    fn new(case: &Value, all: &Value) -> Arc<Self> {
        let own = rows(&case["http"]).clone();
        let all = rows(all).iter().flat_map(|c| rows(&c["http"]).clone()).collect();
        Arc::new(Replay { used: Mutex::new(vec![false; own.len()]), own, all })
    }

    fn matches(entry: &Value, url: &str, query: &Query) -> bool {
        let recorded = entry["query"].as_object().unwrap();
        entry["url"].as_str().unwrap().replace('^', "%5E") == url
            && recorded.len() == query.len()
            && query.iter().all(|(k, v)| {
                let expected = recorded.get(*k).and_then(Value::as_str).unwrap_or("<none>");
                match *k {
                    // ccxt uses the internal name of the pair, which is an alias.
                    "pair" => match expected {
                        "XXBTZUSD" => v == "BTCUSD",
                        "XDGUSD" => v == "DOGEUSD",
                        expected => v == expected,
                    },
                    // The look-back limit was computed some seconds after the recorded clock.
                    "period1" if recorded["interval"] != "1d" && recorded["interval"] != "1wk" => {
                        let ts = |s: &str| s.parse::<i64>().unwrap();
                        (ts(v) - ts(expected)).abs() < 60
                    }
                    _ => v == expected,
                }
            })
    }

    fn unused(&self) -> usize {
        self.used.lock().unwrap().iter().filter(|u| !**u).count()
    }
}

impl Http for Replay {
    fn get(&self, url: &str, query: &Query, _: Duration) -> Result<Response, Failure> {
        let entry = match self.own.iter().position(|e| Self::matches(e, url, query)) {
            Some(i) => {
                self.used.lock().unwrap()[i] = true;
                &self.own[i]
            }
            None => self
                .all
                .iter()
                .find(|e| query.iter().any(|q| q.0 == "range") && Self::matches(e, url, query))
                .unwrap_or_else(|| {
                    let recorded: Vec<_> = self.own.iter().map(|e| json!([e["url"], e["query"]])).collect();
                    panic!("not recorded: {url} {query:?}\nrecorded: {recorded:?}")
                }),
        };
        Ok(Response {
            status: entry["status"].as_u64().unwrap() as u16,
            reason: String::new(),
            body: entry["body"].as_str().unwrap().into(),
        })
    }
}

fn no_wait() -> Retry {
    Retry { sleep: Arc::new(|_| {}), ..Retry::default() }
}

fn to_json(r: backaxis_engine::Result<Candles>, default_repairs: bool) -> Value {
    match r {
        Ok(c) => {
            let f = &c.frame;
            let repairs = if default_repairs && f.is_empty() { Value::Null } else { c.repairs.to_json() };
            json!({
                "ok": {"t": f.ts, "o": f.open, "h": f.high, "l": f.low, "c": f.close, "v": f.volume, "repairs": repairs},
                "source": c.source,
            })
        }
        Err(Error::Data { msg, offline }) => json!({"error": msg, "offline": offline}),
        Err(e) => panic!("{e}"),
    }
}

fn check(file: &str, run: impl Fn(&Value, Arc<Replay>) -> Value) {
    let data = fixture(&format!("providers/{file}"));
    let mut d = Diff::default();
    for case in rows(&data) {
        let name = case["name"].as_str().unwrap();
        let http = Replay::new(case, &data);
        let ours = run(case, http.clone());
        d.check(name, &case["result"], &ours);
        // yfinance looks for the timezone of an unknown ticker in a second place.
        assert_eq!(http.unused(), usize::from(name == "unknown"), "{name}: recorded requests that were not made");
    }
    eprintln!("{file}: {} cases", rows(&data).len());
    d.finish(file);
}

fn clock(case: &Value) -> Arc<dyn Fn() -> i64 + Send + Sync> {
    let now = case["now"].as_i64().unwrap_or(0) * SECOND;
    Arc::new(move || now)
}

fn request<'a>(case: &'a Value, fallbacks: &'a [String]) -> Download<'a> {
    Download {
        symbol: case["symbol"].as_str().unwrap(),
        timeframe: case["timeframe"].as_str().unwrap(),
        start: case["start"].as_i64().unwrap() * SECOND,
        end: case["end"].as_i64().unwrap() * SECOND,
        adjustment: case["adjustment"].as_str(),
        exchange: case["exchange"].as_str().unwrap_or(""),
        fallbacks,
    }
}

#[test]
fn yahoo_candles_match_yfinance() {
    check("yahoo", |case, http| {
        let yahoo = Yahoo::new(http, no_wait(), clock(case));
        match case["query"].as_str() {
            Some(text) => Value::Array(yahoo.search(text, 8)),
            None => to_json(yahoo.fetch(&request(case, &[])), true),
        }
    });
}

#[test]
fn exchange_candles_match_ccxt() {
    check("crypto", |case, http| to_json(Crypto::new(http, no_wait(), clock(case)).fetch(&request(case, &[])), true));
}

#[test]
fn csv_files_match_pandas() {
    let data = fixture("providers/csv");
    let mut d = Diff::default();
    for (name, case) in data.as_object().unwrap() {
        let ours = match csv::parse(case["csv"].as_str().unwrap()) {
            Ok((f, repairs)) => json!({"ok": {
                "t": f.ts, "o": f.open, "h": f.high, "l": f.low, "c": f.close, "v": enc_all(&f.volume),
                "repairs": repairs.to_json(), "timeframe": csv::infer_timeframe(&f),
            }}),
            Err(e) => json!({"error": e.to_string()}),
        };
        let mut expected = case.clone();
        expected.as_object_mut().unwrap().remove("csv");
        d.check(name, &expected, &ours);
    }
    d.finish("csv");
}

/// OKX has the pair but not the range; Kraken has candles.
struct Listings(Mutex<Vec<String>>);

impl Http for Listings {
    fn get(&self, url: &str, _: &Query, _: Duration) -> Result<Response, Failure> {
        self.0.lock().unwrap().push(url.into());
        let body = if url.contains("okx") {
            json!({"code": "0", "data": []})
        } else {
            let row = |k: i64| json!([1_700_006_400 + k * 86_400, "1", "2", "0.5", "1.5", "1", "10", 3]);
            json!({"error": [], "result": {"SOLUSD": (0..5).map(row).collect::<Vec<_>>(), "last": 0}})
        };
        Ok(Response { status: 200, reason: "".into(), body: body.to_string() })
    }
}

#[test]
fn the_next_exchange_is_tried_when_one_has_no_candles() {
    let fetch = |timeframe, exchange, fallbacks: &[&str]| {
        let fallbacks: Vec<String> = fallbacks.iter().map(|s| s.to_string()).collect();
        let d = Download {
            symbol: "SOL/USD",
            timeframe,
            start: 1_600_000_000 * SECOND,
            end: 1_710_000_000 * SECOND,
            adjustment: None,
            exchange,
            fallbacks: &fallbacks,
        };
        let http = Arc::new(Listings(Mutex::default()));
        let got = Crypto::new(http.clone(), no_wait(), Arc::new(|| 1_720_000_000 * SECOND)).fetch(&d);
        let urls = http.0.lock().unwrap().clone();
        (got, urls)
    };
    let (got, _) = fetch("1d", "okx", &["kraken"]);
    let got = got.unwrap();
    assert_eq!((got.source.as_str(), got.frame.len()), ("kraken", 5));
    // Nobody has candles: an empty answer, not a failure.
    let (got, _) = fetch("1d", "okx", &[]);
    assert!(got.unwrap().frame.is_empty());
    // Bitstamp has no weekly candles and is not even asked.
    let (got, urls) = fetch("1wk", "bitstamp", &["kraken"]);
    assert_eq!(got.unwrap().source, "kraken");
    assert!(urls.iter().all(|u| u.contains("kraken")), "{urls:?}");
}

/// Answers every request with the same response and counts them.
struct Always(u16, &'static str, Mutex<usize>);

impl Http for Always {
    fn get(&self, _: &str, _: &Query, _: Duration) -> Result<Response, Failure> {
        *self.2.lock().unwrap() += 1;
        Ok(Response { status: self.0, reason: "".into(), body: self.1.into() })
    }
}

#[test]
fn regional_restrictions_are_not_retried() {
    let fetch = |status, body| {
        let d = Download {
            symbol: "BTC/USDT",
            timeframe: "1d",
            start: 1_700_000_000 * SECOND,
            end: 1_710_000_000 * SECOND,
            adjustment: None,
            exchange: "binance",
            fallbacks: &[],
        };
        let http = Arc::new(Always(status, body, Mutex::default()));
        let e = Crypto::new(http.clone(), no_wait(), Arc::new(|| 1_720_000_000 * SECOND)).fetch(&d).unwrap_err();
        let calls = *http.2.lock().unwrap();
        (e, calls)
    };
    let body = r#"{"code":0,"msg":"Service unavailable from a restricted location according to 'b. Eligibility'"}"#;
    let (e, calls) = fetch(451, body);
    assert!(e.to_string().contains("binance: ExchangeNotAvailable binance GET https://api.binance.com"), "{e}");
    assert!(!e.is_offline() && calls == 1);
    // A rate limit is retried three times.
    let (e, calls) = fetch(429, "slow down");
    assert!(e.to_string().contains("RateLimitExceeded") && calls == 4, "{e} {calls}");
}
