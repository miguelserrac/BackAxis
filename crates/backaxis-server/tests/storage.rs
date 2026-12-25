//! SQLite store, incremental cache, imports and provider resilience.
//! The tests keep the names of the Python suite.

mod common;

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use backaxis_engine::assets::{detect_source, Source};
use backaxis_engine::host::{Query, When};
use backaxis_engine::logbook::RunLog;
use backaxis_engine::schemas::{BacktestRequest, Request, ScanRequest};
use backaxis_engine::trials::{Scope, Trial};
use backaxis_engine::{backtest, builder, calendar, sample, scanner, Error, Result};
use backaxis_server::data::retry::{backoff_delay, Failure, NetworkState, Retry};
use backaxis_server::data::{clean, csv, DataProvider, Download};
use backaxis_server::data::{market::MarketData, SECOND};
use backaxis_server::store::{backup_database, list_backups, Snapshot, Store, SCHEMA, SCHEMA_VERSION};
use common::synth::{days, make_ohlcv, ts, walk};
use common::*;
use rusqlite::Connection;
use serde_json::{json, Map, Value};

fn candles(md: &MarketData, symbol: &str, start: &str, end: &str) -> Result<backaxis_engine::frame::Frame> {
    candles_as(md, symbol, start, end, None, &RunLog::default())
}

fn candles_as(
    md: &MarketData,
    symbol: &str,
    start: &str,
    end: &str,
    adjustment: Option<&str>,
    log: &RunLog,
) -> Result<backaxis_engine::frame::Frame> {
    let (start, end) = (When::Date(start), When::Date(end));
    md.get_candles(&Query { symbol, timeframe: "1d", start, end, refresh: false, adjustment }, log)
}

// -------------------------------------------------------------------------- cache

#[test]
fn test_first_request_downloads_then_serves_from_cache() {
    let (_dir, store) = temp_store();
    let fake = FakeProvider::walk();
    let md = market(&store, fake.clone());
    let a = candles(&md, "AAPL", "2018-01-01", "2019-12-31").unwrap();
    assert_eq!(fake.calls().len(), 1);
    let b = candles(&md, "AAPL", "2018-01-01", "2019-12-31").unwrap();
    assert_eq!(fake.calls().len(), 1); // pure cache hit
    assert_eq!(a, b);
    assert!(a.ts.windows(2).all(|w| w[0] < w[1]) && a.len() == 730);
}

#[test]
fn test_only_missing_segments_are_downloaded() {
    let (_dir, store) = temp_store();
    let fake = FakeProvider::walk();
    let md = market(&store, fake.clone());
    candles(&md, "AAPL", "2018-01-01", "2018-12-31").unwrap();
    candles(&md, "AAPL", "2017-06-01", "2019-06-30").unwrap();
    let calls = fake.calls();
    let [_, head, tail] = &calls[..] else { panic!("{calls:?}") };
    assert!(head.start == ts("2017-06-01") && head.end <= ts("2018-01-01"));
    // The tail starts at the last stored candle: it may have been incomplete.
    assert!(ts("2018-12-01") < tail.start && tail.start <= ts("2018-12-31"));
    assert!(tail.end >= ts("2019-06-30"));
    let df = candles(&md, "AAPL", "2017-06-01", "2019-06-30").unwrap();
    assert_eq!(fake.calls().len(), 3);
    assert!(df.ts.windows(2).all(|w| w[0] < w[1]));
}

#[test]
fn test_cache_listing_and_delete() {
    let (_dir, store) = temp_store();
    let md = market(&store, FakeProvider::walk());
    candles(&md, "MSFT", "2019-01-01", "2019-03-01").unwrap();
    let series = store.list_series().unwrap();
    assert!(series[0]["symbol"] == "MSFT" && series[0]["rows"].as_i64().unwrap() > 0);
    store.delete_series("MSFT", Some("1d")).unwrap();
    assert!(store.list_series().unwrap().is_empty());
}

#[test]
fn test_fetch_failure_falls_back_to_cache() {
    let (_dir, store) = temp_store();
    candles(&market(&store, FakeProvider::walk()), "SPY", "2018-01-01", "2018-06-30").unwrap();
    let md = market(&store, FakeProvider::failing("broken", false));
    let log = RunLog::default();
    let df = candles_as(&md, "SPY", "2018-01-01", "2018-09-30", None, &log).unwrap();
    assert!(df.len() > 100 && log.data_status(None)["fetch_failed"] == true);
    assert!(matches!(candles(&md, "QQQ", "2018-01-01", "2018-09-30"), Err(Error::Data { .. })));
}

#[test]
fn test_source_detection() {
    assert_eq!(detect_source("AAPL"), Source::Yahoo);
    assert_eq!(detect_source("EURUSD=X"), Source::Yahoo);
    assert_eq!(detect_source("BTC/USDT"), Source::Crypto);
    assert_eq!(detect_source("csv:my file"), Source::Csv);
}

#[test]
fn test_csv_import_roundtrip() {
    let (_dir, store) = temp_store();
    let md = market(&store, FakeProvider::walk());
    let mut text = "Date,Open,High,Low,Close,Volume\n".to_string();
    for d in 1..29 {
        text += &format!("2024-01-{d:02},{},{},{},{},1000\n", 100 + d, 101 + d, 99 + d, 100.5 + f64::from(d));
    }
    let info = md.import_csv("my_data.csv", &text, None).unwrap();
    assert_eq!(
        info,
        json!({
            "symbol": "CSV:MY_DATA", "timeframe": "1d", "rows": 28,
            "start": "2024-01-01T00:00:00+00:00", "end": "2024-01-28T00:00:00+00:00",
        })
    );
    assert_eq!(candles(&md, "CSV:MY_DATA", "2024-01-01", "2024-01-31").unwrap().len(), 28);
}

#[test]
fn test_csv_parser_rejects_bad_files() {
    assert!(matches!(csv::parse("foo,bar\n1,2\n3,4"), Err(Error::Data { .. })));
    let text = "timestamp;open;high;low;close\n1704067200;1;2;0.5;1.5\n1704070800;1.5;2;1;1.8\n1704074400;1.8;2;1;1.2";
    assert_eq!(csv::infer_timeframe(&csv::parse(text).unwrap().0), "1h");
}

#[test]
fn csv_rows_with_empty_cells_at_the_end_and_compact_dates() {
    let parse = |text: &str| csv::parse(text).unwrap().0;
    let plain = parse("Date,Open,High,Low,Close\n2024-01-02,1,3,0.5,2\n2024-01-03,2,4,1,3\n");
    assert_eq!((plain.ts[0], plain.open[1]), (ts("2024-01-02"), 2.0));
    for text in [
        "Date,Open,High,Low,Close\n2024-01-02,1,3,0.5,2,\n2024-01-03,2,4,1,3,,\n",
        "Date,Open,High,Low,Close\n2024-01-02,1,3,0.5,2\n2024-01-03,2,4,1,3,\n",
        "Date,Open,High,Low,Close,\n2024-01-02,1,3,0.5,2,\n2024-01-03,2,4,1,3,\n",
        "Date;Open;High;Low;Close\n20240102;1;3;0.5;2;\n20240103;2;4;1;3;\n",
        // An index without a name, as pandas writes it.
        "Date,Open,High,Low,Close\n0,2024-01-02,1,3,0.5,2\n1,2024-01-03,2,4,1,3\n",
    ] {
        assert_eq!(parse(text), plain, "{text}");
    }
    let timed = parse("Date,Open,High,Low,Close\n20240102 10:30,1,3,0.5,2\n20240102 11:30,2,4,1,3\n");
    assert_eq!(timed.ts, [ts("2024-01-02T10:30"), ts("2024-01-02T11:30")]);
    // Numbers that are not dates are still Unix times.
    let unix = parse("time,open,high,low,close\n86400000,1,3,0.5,2\n86486400,2,4,1,3\n");
    assert_eq!(unix.ts, [86_400_000, 86_486_400]);
}

/// Hourly candles from Binance's and OKX's public formats; Binance is restricted.
struct FakeExchanges {
    urls: Mutex<Vec<String>>,
}

impl backaxis_server::data::http::Http for FakeExchanges {
    fn get(
        &self,
        url: &str,
        query: &backaxis_server::data::http::Query,
        _: Duration,
    ) -> std::result::Result<backaxis_server::data::http::Response, Failure> {
        self.urls.lock().unwrap().push(url.to_string());
        let response = |status, body: String| backaxis_server::data::http::Response { status, reason: "".into(), body };
        if url.contains("binance") {
            return Ok(response(451, "restricted location".into()));
        }
        let get = |k: &str| query.iter().find(|q| q.0 == k).unwrap().1.parse::<i64>().unwrap();
        let (since, until) = (get("before") + 1, get("after").min(ts("2024-03-01") * 1000));
        let times = (0..).map(|k| since + k * 3_600_000).take_while(|t| *t < until);
        let rows: Vec<Value> = times.map(|t| json!([t.to_string(), "100", "101", "99", "100.5", "10"])).collect();
        Ok(response(200, json!({"code": "0", "data": rows}).to_string()))
    }
}

#[test]
fn test_ccxt_paginates_and_falls_back() {
    use backaxis_server::data::exchanges::Crypto;
    let http = Arc::new(FakeExchanges { urls: Mutex::default() });
    let retry = Retry { sleep: Arc::new(|_| {}), ..Retry::default() };
    let crypto = Crypto::new(http.clone(), retry, Arc::new(|| ts("2024-06-01") * SECOND));
    let (start, end) = (ts("2024-01-01"), ts("2024-02-29T23:00"));
    let got = crypto
        .fetch(&Download {
            symbol: "BTC/USDT",
            timeframe: "1h",
            start: start * SECOND,
            end: end * SECOND,
            adjustment: None,
            exchange: "binance",
            fallbacks: &["okx".into(), "kraken".into()],
        })
        .unwrap();
    assert_eq!(got.source, "okx");
    let urls = http.urls.lock().unwrap();
    let to = |name: &str| urls.iter().filter(|u| u.contains(name)).count();
    // Restricted: not retried, and the first backup answers in several pages.
    assert!(to("binance") == 1 && to("kraken") == 0 && to("okx") >= 2);
    assert_eq!(got.frame.len() as i64, (end - start) / 3600 + 1);
}

// --------------------------------------------------------------- price adjustment

#[test]
fn test_adjusted_and_unadjusted_candles_are_cached_separately() {
    let (_dir, store) = temp_store();
    let data = walk(&days("2015-01-01", 1500), 7);
    let fake = FakeProvider::new("yfinance", move |c| {
        let mut df = data.between(c.start, c.end);
        if c.adjustment.as_deref() == Some("price_return") {
            for x in [&mut df.open, &mut df.high, &mut df.low, &mut df.close] {
                x.iter_mut().for_each(|x| *x *= 0.5);
            }
        }
        Ok(df)
    });
    let md = market(&store, fake.clone());
    let get =
        |symbol, end, adjustment| candles_as(&md, symbol, "2016-01-01", end, adjustment, &RunLog::default()).unwrap();
    let total = get("AAPL", "2016-12-31", Some("total_return"));
    let price = get("AAPL", "2016-12-31", Some("price_return"));
    let modes: Vec<_> = fake.calls().into_iter().map(|c| c.adjustment.unwrap()).collect();
    assert_eq!(modes, ["total_return", "price_return"]);
    assert!(price.close.iter().zip(&total.close).all(|(p, t)| (p - t * 0.5).abs() < 1e-12));
    // Both are cache hits afterwards, each from its own key.
    get("AAPL", "2016-12-31", Some("price_return"));
    get("AAPL", "2016-12-31", None);
    assert_eq!(fake.calls().len(), 2);
    let series = store.list_series().unwrap();
    let find = |adj: &str| series.iter().find(|s| s["symbol"] == "AAPL" && s["adjustment"] == adj).unwrap();
    assert!(find("total_return")["key"] == "AAPL" && find("price_return")["key"] == "AAPL#PR");
    // Providers without the distinction (crypto) keep a single key.
    get("BTC/USDT", "2016-03-31", Some("price_return"));
    assert!(store.get_meta("BTC/USDT", "1d").unwrap().is_some());
    assert!(store.get_meta("BTC/USDT#PR", "1d").unwrap().is_none());
}

// --------------------------------------------------------------------- resilience

#[test]
fn test_retries_rate_limits_with_backoff_then_succeeds() {
    let sleeps = Arc::new(Mutex::new(Vec::new()));
    let slept = sleeps.clone();
    let (base, cap) = (Duration::from_millis(500), Duration::from_secs(4));
    let retry = Retry { base, cap, sleep: Arc::new(move |d| slept.lock().unwrap().push(d)), ..Retry::default() };
    let mut calls = 0;
    let out = retry.run(|| {
        calls += 1;
        if calls < 3 {
            Err(Failure::new("RuntimeError", "HTTP Error 429: Too Many Requests"))
        } else {
            Ok("ok")
        }
    });
    assert_eq!((out, calls), (Ok("ok"), 3));
    let sleeps = sleeps.lock().unwrap();
    assert!(sleeps.len() == 2 && sleeps[0] <= base && sleeps[1] <= base * 2);
    assert!((0..10).all(|k| backoff_delay(k, base, cap, 1.0) <= cap && backoff_delay(k, base, cap, 0.0).is_zero()));
    assert_eq!(backoff_delay(1, base, cap, 1.0), base * 2);
}

#[test]
fn test_permanent_errors_are_not_retried_and_offline_trips_breaker() {
    let network = Arc::new(NetworkState::default());
    let retry = Retry { sleep: Arc::new(|_| {}), network: network.clone(), ..Retry::default() };
    let mut calls = 0;
    let missing = retry.run(|| -> std::result::Result<(), _> {
        calls += 1;
        Err(Failure::new("ValueError", "No data found, symbol may be delisted"))
    });
    assert!(missing.is_err() && calls == 1 && !network.is_offline());
    calls = 0;
    let no_dns = retry.run(|| -> std::result::Result<(), _> {
        calls += 1;
        Err(Failure::new("ConnectionError", "Failed to resolve 'query1.finance.yahoo.com' (getaddrinfo failed)"))
    });
    // Without a connection there is a single retry.
    assert!(no_dns.is_err() && calls == 2 && network.is_offline());
    let skipped = retry.run(|| Ok("never")).unwrap_err(); // later downloads are skipped at once
    assert_eq!(skipped.class, "OfflineError");
}

#[test]
fn test_offline_serves_cached_data_with_notice() {
    let (_dir, store) = temp_store();
    candles(&market(&store, FakeProvider::walk()), "SPY", "2018-01-01", "2018-06-30").unwrap();

    let md = market(&store, FakeProvider::failing("Failed to resolve host", true));
    let log = RunLog::default();
    let df = candles_as(&md, "SPY", "2018-01-01", "2018-09-30", None, &log).unwrap();
    assert!(df.len() > 100 && log.is_offline());
    let entries = log.entries();
    assert!(rows(&entries).iter().any(|e| e["msg"].as_str().unwrap().to_lowercase().contains("offline")));
    assert!(candles(&md, "QQQ", "2018-01-01", "2018-09-30").unwrap_err().is_offline());

    // Known to be offline: cached series are served without touching the provider.
    let fake = FakeProvider::walk();
    let md = market(&store, fake.clone());
    md.network().mark_offline("test");
    let log = RunLog::default();
    candles_as(&md, "SPY", "2018-01-01", "2018-12-31", None, &log).unwrap();
    assert!(fake.calls().is_empty() && log.is_offline());
}

#[test]
fn incomplete_repeated_and_inconsistent_bars_are_repaired() {
    let mut raw = make_ohlcv(5, 1);
    raw.ts[1] = raw.ts[0]; // repeated: the last one stays
    raw.high[2] = raw.low[2] - 1.0;
    raw.close[3] = f64::NAN;
    raw.open[4] = 0.0;
    let (df, made) = clean(&raw);
    assert_eq!(df.ts, [raw.ts[1], raw.ts[2]]);
    assert_eq!(df.close[0], raw.close[1]);
    assert_eq!(df.high[1], raw.open[2].max(raw.close[2]));
    let names: Vec<_> = made.made().into_iter().map(|(k, v)| format!("{k}={v}")).collect();
    assert_eq!(names, ["duplicates=1", "missing=1", "non_positive=1", "ohlc_repaired=1"]);
}

/// The last candle may have been saved while it was forming: the next download replaces it.
#[test]
fn the_last_candle_is_corrected_in_both_adjustments() {
    for adjustment in ["total_return", "price_return"] {
        let (_dir, store) = temp_store();
        let data = walk(&days("2018-01-01", 300), 7);
        let forming = ts("2018-06-30");
        let fake = FakeProvider::new("yfinance", move |c| {
            let mut df = data.between(c.start, c.end);
            if c.end < forming + calendar::DAY {
                *df.close.last_mut().unwrap() = 1.0;
            }
            Ok(df)
        });
        let md = market(&store, fake);
        let get = |end| {
            let df = candles_as(&md, "AAPL", "2018-01-01", end, Some(adjustment), &RunLog::default()).unwrap();
            df.close[df.ts.binary_search(&forming).unwrap()]
        };
        assert_eq!(get("2018-06-30T12:00"), 1.0);
        assert!(get("2018-09-30") > 10.0, "{adjustment}");
    }
}

/// Releases before 0.8.0 stored bars of three days from Bitstamp as weekly ones.
#[test]
fn weekly_candles_of_bitstamp_are_downloaded_again() {
    let (_dir, store) = temp_store();
    let wrong: Vec<i64> = (0..100).map(|k| ts("2023-01-02") + 3 * k * calendar::DAY).collect();
    store.upsert_candles("BTC/USD", "1wk", &walk(&wrong, 1)).unwrap();
    store.set_meta("BTC/USD", "1wk", "ccxt:bitstamp", (wrong[0], wrong[99]), None).unwrap();
    let weeks: Vec<i64> = (0..60).map(|k| ts("2023-01-02") + 7 * k * calendar::DAY).collect();
    let data = walk(&weeks, 2);
    let md = market(&store, FakeProvider::new("kraken", move |c| Ok(data.between(c.start, c.end))));
    let (start, end) = (When::Date("2023-01-02"), When::Date("2023-06-30"));
    let query = Query { symbol: "BTC/USD", timeframe: "1wk", start, end, ..Query::default() };
    let df = md.get_candles(&query, &RunLog::default()).unwrap();
    assert!(df.len() == 26 && df.ts.windows(2).all(|w| w[1] - w[0] == 7 * calendar::DAY));
}

// ------------------------------------------------------------------------- SQLite

#[test]
fn test_migration_from_v1_database() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("old.db");
    let con = Connection::open(&path).unwrap();
    con.execute_batch(SCHEMA).unwrap();
    con.execute("INSERT INTO backtests (name, created_at, request, summary) VALUES ('legacy', 1, '{}', '{}')", [])
        .unwrap();
    drop(con);
    let s = Store::open(&path).unwrap();
    assert_eq!(s.list_backtests(false).unwrap()[0]["tags"], json!([]));
    assert_eq!(s.schema_version().unwrap(), SCHEMA_VERSION);
    let name = s.last_backup().unwrap().file_name().unwrap().to_string_lossy().into_owned();
    assert!(name.starts_with("old.db.bak-v0-"));
    assert!(Store::open(&path).unwrap().last_backup().is_none()); // no migration, no new backup
}

#[test]
fn test_migration_adds_adjustment_label_to_existing_series() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("legacy.db");
    let con = Connection::open(&path).unwrap();
    con.execute_batch(SCHEMA).unwrap();
    con.execute("INSERT INTO series_meta VALUES ('SPY','1d','yfinance',0,100,1)", []).unwrap();
    con.execute_batch("PRAGMA user_version = 2").unwrap();
    drop(con);
    let s = Store::open(&path).unwrap();
    assert_eq!(s.get_meta("SPY", "1d").unwrap().unwrap().adjustment, "total_return");
    assert!(s.last_backup().unwrap().to_string_lossy().contains("legacy.db.bak-v2-"));
}

#[test]
fn test_migration_to_v4_backs_up_and_adds_paper_trades() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("v3.db");
    Store::open(&path).unwrap().save_backtest(&Snapshot { name: "old", ..Snapshot::default() }).unwrap();
    let con = Connection::open(&path).unwrap(); // turned back into a schema 3 database
    con.execute_batch(
        "DROP TABLE paper_trades; ALTER TABLE backtests DROP COLUMN repro; PRAGMA user_version = 3;
         UPDATE backtests SET request='{}', summary='{\"kelly\": NaN, \"note\": \"NaN \\\" Infinity\"}'",
    )
    .unwrap();
    drop(con);
    let s = Store::open(&path).unwrap();
    assert!(s.last_backup().unwrap().to_string_lossy().contains("v3.db.bak-v3-"));
    let snapshot = &s.list_backtests(false).unwrap()[0];
    assert_eq!(snapshot["repro"], json!({}));
    // Python wrote NaN as such, which is not JSON.
    assert_eq!(snapshot["summary"], json!({"kelly": null, "note": "NaN \" Infinity"}));
    let trade = json!({"symbol": "SPY", "direction": 1});
    assert_eq!(s.save_paper_trade(trade.as_object().unwrap(), None).unwrap(), 1);
    assert_eq!(s.stats().unwrap()["paper_trades"], 1);
}

fn trial(combination: &str, sharpe: f64) -> Trial {
    Trial { combination: combination.into(), sharpe }
}

#[test]
fn migration_to_v5_backs_up_and_adds_the_trials() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("v4.db");
    Store::open(&path).unwrap().save_backtest(&Snapshot { name: "old", ..Snapshot::default() }).unwrap();
    let con = Connection::open(&path).unwrap(); // turned back into a schema 4 database
    con.execute_batch("DROP TABLE trials; PRAGMA user_version = 4").unwrap();
    drop(con);
    let s = Store::open(&path).unwrap();
    let copy = s.last_backup().unwrap().to_path_buf();
    assert!(copy.to_string_lossy().contains("v4.db.bak-v4-"));
    let old = Connection::open(copy).unwrap();
    assert_eq!(old.query_row("SELECT name FROM backtests", [], |r| r.get::<_, String>(0)).unwrap(), "old");
    assert_eq!((s.schema_version().unwrap(), s.list_backtests(false).unwrap().len()), (5, 1));
    let scope = Scope::new("SPY", "1d", "ma_cross");
    s.save_trials(&scope, &[trial("a", 0.1)]).unwrap();
    assert!(Store::open(&path).unwrap().last_backup().is_none());
    assert_eq!(s.count_trials(&scope).unwrap(), 1);
}

#[test]
fn trials_are_counted_once_per_symbol_timeframe_and_strategy() {
    let (_dir, s) = temp_store();
    let scope = Scope::new(" spy", "1d", "ma_cross");
    s.save_trials(&scope, &[trial("a", 0.1), trial("b", 0.2)]).unwrap();
    s.save_trials(&Scope::new("SPY", "1d", "ma_cross"), &[trial("a", 0.3), trial("c", -0.1)]).unwrap();
    assert_eq!(s.list_trials(&scope).unwrap(), [trial("a", 0.3), trial("b", 0.2), trial("c", -0.1)]);
    let others = [("QQQ", "1d", "ma_cross"), ("SPY", "1h", "ma_cross"), ("SPY", "1d", "rsi_reversion")];
    for (symbol, tf, strategy) in others {
        let other = Scope::new(symbol, tf, strategy);
        assert_eq!(s.count_trials(&other).unwrap(), 0);
        s.save_trials(&other, &[trial("a", 0.0)]).unwrap();
    }
    assert_eq!((s.delete_trials(&scope).unwrap(), s.count_trials(&scope).unwrap()), (3, 0));
    assert_eq!(s.stats().unwrap()["trials"], 3);
}

#[test]
fn trials_are_restored_with_their_strategy() {
    let ((_a, a), (_b, b)) = (temp_store(), temp_store());
    let spec = json!({"name": "Mine"});
    let gone = a.save_custom_strategy("Gone", &spec, None).unwrap();
    let mine = a.save_custom_strategy("Mine", &spec, None).unwrap();
    a.delete_custom_strategy(gone).unwrap();
    let custom = |id: i64| Scope::new("SPY", "1d", &format!("custom:{id}"));
    let builtin = Scope::new("SPY", "1d", "ma_cross");
    a.save_trials(&builtin, &[trial("x", 0.1), trial("y", 0.2)]).unwrap();
    a.save_trials(&custom(gone), &[trial("z", 0.4)]).unwrap();
    a.save_trials(&custom(mine), &[trial("z", 0.5)]).unwrap();
    let mut file: Value = serde_json::from_str(&a.export_backup().unwrap().to_string()).unwrap();
    for t in file["trials"].as_array_mut().unwrap() {
        t["updated_at"] = json!(1_600_000_000);
    }
    // Merging keeps the most recent result and does not count a combination twice.
    b.save_trials(&builtin, &[trial("y", 0.9), trial("w", 0.3)]).unwrap();
    assert_eq!(b.import_backup(&file, false).unwrap()["trials"], 3);
    assert_eq!(b.list_trials(&builtin).unwrap(), [trial("w", 0.3), trial("x", 0.1), trial("y", 0.9)]);
    let id = b.list_custom_strategies().unwrap()[0]["id"].as_i64().unwrap();
    assert_eq!(b.list_trials(&custom(id)).unwrap(), [trial("z", 0.5)]);
    assert_eq!(b.stats().unwrap()["trials"], 4, "the trials of a deleted strategy are left out");
    // Replacing leaves only those of the file, and a damaged file changes nothing.
    b.import_backup(&file, true).unwrap();
    assert_eq!(b.list_trials(&builtin).unwrap(), [trial("x", 0.1), trial("y", 0.2)]);
    file["trials"][0]["sharpe"] = json!("high");
    assert!(b.import_backup(&file, true).is_err());
    assert_eq!(b.count_trials(&builtin).unwrap(), 2);
}

#[test]
fn test_backup_before_migration_keeps_last_three() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("backaxis_cache.db");
    let con = Connection::open(&path).unwrap();
    con.execute_batch(SCHEMA).unwrap();
    con.execute("INSERT INTO backtests (name, created_at, request, summary) VALUES ('keep me', 1, '{}', '{}')", [])
        .unwrap();
    drop(con);
    let store = Store::open(&path).unwrap();
    let first = store.last_backup().unwrap().to_path_buf();
    assert!(first.to_string_lossy().contains("backaxis_cache.db.bak-v0-"));
    let copy = Connection::open(&first).unwrap();
    let name: String = copy.query_row("SELECT name FROM backtests", [], |r| r.get(0)).unwrap();
    let version: i64 = copy.query_row("PRAGMA user_version", [], |r| r.get(0)).unwrap();
    assert_eq!((name.as_str(), version), ("keep me", 0)); // the state before the migration
    drop(copy);
    for _ in 0..4 {
        std::thread::sleep(Duration::from_millis(10));
        backup_database(&path, 3, 3).unwrap();
    }
    let backups = list_backups(&path);
    assert!(backups.len() == 3 && !backups.contains(&first));
    // New databases are not backed up.
    assert!(Store::open(dir.path().join("fresh.db")).unwrap().last_backup().is_none());
}

/// Body of the second process of the next test; does nothing on its own.
#[test]
fn writer_process() {
    let Some(path) = std::env::var_os("BACKAXIS_TEST_WRITER") else { return };
    let s = Store::open(path).unwrap();
    for k in 0..25 {
        s.upsert_candles("PROC", "1d", &make_ohlcv(20, k)).unwrap();
        s.set_meta("PROC", "1d", "test", (0, k as i64), None).unwrap();
    }
}

#[test]
fn test_sqlite_wal_concurrent_reads_and_writes() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("concurrent.db");
    let stores = [Store::open(&path).unwrap(), Store::open(&path).unwrap()];
    let con = stores[0].connect().unwrap();
    let pragma = |name: &str| con.query_row(&format!("PRAGMA {name}"), [], |r| r.get::<_, i64>(0)).unwrap();
    let journal: String = con.query_row("PRAGMA journal_mode", [], |r| r.get(0)).unwrap();
    assert_eq!(journal, "wal");
    assert_eq!([pragma("busy_timeout"), pragma("foreign_keys"), pragma("synchronous")], [10_000, 1, 1]);
    drop(con);
    let mut other = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "writer_process"])
        .env("BACKAXIS_TEST_WRITER", &path)
        .stdout(std::process::Stdio::null())
        .spawn()
        .unwrap();
    std::thread::scope(|s| {
        for i in 0..6 {
            let store = &stores[i % 2];
            s.spawn(move || {
                let symbol = format!("W{i}");
                for k in 0..25 {
                    store.upsert_candles(&symbol, "1d", &make_ohlcv(30, k)).unwrap();
                    store.set_meta(&symbol, "1d", "test", (0, k as i64), None).unwrap();
                    let name = format!("{symbol}-{k}");
                    store.save_backtest(&Snapshot { name: &name, ..Snapshot::default() }).unwrap();
                }
            });
        }
        for _ in 0..3 {
            s.spawn(|| {
                for _ in 0..60 {
                    stores[0].list_series().unwrap();
                    stores[0].load_candles("W0", "1d", None, None).unwrap();
                }
            });
        }
    });
    assert!(other.wait().unwrap().success());
    let mut keys: Vec<_> =
        stores[0].list_series().unwrap().iter().map(|s| s["symbol"].as_str().unwrap().to_string()).collect();
    keys.sort();
    assert_eq!(keys, ["PROC", "W0", "W1", "W2", "W3", "W4", "W5"]);
    assert_eq!(stores[0].list_backtests(false).unwrap().len(), 6 * 25);
}

#[test]
fn test_backup_roundtrip_and_snapshots() {
    let (_a, a) = temp_store();
    let (_b, b) = temp_store();
    a.update_settings(json!({"initial_capital": 50_000}).as_object().unwrap()).unwrap();
    let spec = json!({
        "name": "Cross",
        "long_entry": {"op": "and", "conditions": [{
            "left": {"kind": "indicator", "name": "sma", "params": {"period": 10}},
            "comparator": "cross_above",
            "right": {"kind": "indicator", "name": "sma", "params": {"period": 30}},
        }]},
    });
    a.save_custom_strategy("Cross", &spec, None).unwrap();
    let list = |s: &[&str]| s.iter().map(|x| x.to_string()).collect::<Vec<_>>();
    a.save_watchlist("Core", &list(&["SPY", "QQQ", "SPY"]), None).unwrap();
    let id = a
        .save_backtest(&Snapshot {
            name: "snap",
            created_at: Some(1_600_000_000),
            request: json!({"symbol": "SPY"}),
            summary: json!({"sharpe": 1.2}),
            tags: json!(["v1"]),
            notes: "first",
            curve: json!([[1, 100.0], [2, 101.0]]),
            repro: Value::Null,
        })
        .unwrap();
    assert!(a.update_backtest(id, None, Some(&list(&["v1", "best"])), Some("edited")).unwrap());
    let file: Value = serde_json::from_str(&a.export_backup().unwrap().to_string()).unwrap();
    let counts = b.import_backup(&file, false).unwrap();
    assert_eq!(
        counts,
        json!({"custom_strategies": 1, "watchlists": 1, "snapshots": 1, "paper_trades": 0, "trials": 0})
    );
    assert_eq!(b.get_settings().unwrap()["initial_capital"], 50_000);
    assert_eq!(b.list_watchlists().unwrap()[0]["symbols"], json!(["SPY", "QQQ"]));
    assert_eq!(b.list_custom_strategies().unwrap()[0]["spec"], spec);
    let snap = &b.list_backtests(true).unwrap()[0];
    assert_eq!(snap["tags"], json!(["v1", "best"]));
    assert_eq!(snap["created_at"], 1_600_000_000);
    assert!(snap["notes"] == "edited" && snap["curve"][1] == json!([2, 101.0]));
    assert!(matches!(b.import_backup(&json!({"format": "x"}), true), Err(Error::Value(_))));
    // Replacing leaves only the contents of the file.
    b.import_backup(&file, true).unwrap();
    assert_eq!(b.list_backtests(false).unwrap().len(), 1);
}

// ---------------------------------------------------------- files written by Python

fn python_database() -> (tempfile::TempDir, Store) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("backaxis_cache.db");
    std::fs::copy(concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures/store/v4.db"), &path).unwrap();
    let store = Store::open(path).unwrap();
    (dir, store)
}

/// NaN and infinities were stored by Python and are read as null.
fn finite(v: &Value) -> Value {
    match v {
        Value::String(s) if ["nan", "inf", "-inf"].contains(&s.as_str()) => Value::Null,
        Value::Array(a) => a.iter().map(finite).collect(),
        Value::Object(m) => m.iter().map(|(k, v)| (k.clone(), finite(v))).collect(),
        v => v.clone(),
    }
}

#[test]
fn a_database_written_by_python_opens_unchanged() {
    let (_dir, store) = python_database();
    assert!(store.last_backup().unwrap().to_string_lossy().contains(".bak-v4-"));
    let expected = finite(&fixture("store/v4"));
    let mut backup = store.export_backup().unwrap();
    backup["created_at"] = expected["backup"]["created_at"].clone();
    // Added by schema 5.
    assert_eq!(std::mem::replace(&mut backup["schema"], json!(4)), SCHEMA_VERSION);
    assert_eq!(backup.as_object_mut().unwrap().remove("trials"), Some(json!([])));
    for s in backup["custom_strategies"].as_array_mut().unwrap() {
        assert!(s.as_object_mut().unwrap().shift_remove("id").unwrap().is_i64());
    }
    let candles: Map<String, Value> = expected["candles"]
        .as_object()
        .unwrap()
        .keys()
        .map(|key| {
            let (symbol, tf) = key.split_once('|').unwrap();
            let f = store.load_candles(symbol, tf, None, None).unwrap();
            let value = json!({"t": f.ts, "o": f.open, "h": f.high, "l": f.low, "c": f.close, "v": f.volume});
            (key.clone(), value)
        })
        .collect();
    let ours = json!({
        "series": store.list_series().unwrap(),
        "candles": candles,
        "snapshots": store.list_backtests(true).unwrap(),
        "strategies": store.list_custom_strategies().unwrap(),
        "watchlists": store.list_watchlists().unwrap(),
        "paper_trades": store.list_paper_trades().unwrap(),
        "settings": store.get_settings().unwrap(),
        "backup": backup,
    });
    assert_eq!(ours.to_string(), expected.to_string());
    assert!(ours["snapshots"].as_array().unwrap().len() == 2 && ours["series"].as_array().unwrap().len() == 4);
}

#[test]
fn backups_of_python_releases_are_restored() {
    let expected = finite(&fixture("store/v4"));
    let old = fixture("store/backup_v3");
    for file in [&expected["backup"], &old] {
        let (_dir, store) = temp_store();
        store.import_backup(file, true).unwrap();
        let again = store.export_backup().unwrap();
        for key in ["settings", "watchlists"] {
            assert_eq!(again[key], file[key], "{key}");
        }
        assert_eq!(rows(&again["snapshots"]).len(), 2);
        for (ours, theirs) in rows(&again["snapshots"]).iter().zip(rows(&file["snapshots"])) {
            assert_eq!([&ours["name"], &ours["created_at"]], [&theirs["name"], &theirs["created_at"]]);
        }
        assert_eq!(again["custom_strategies"].as_array().unwrap().len(), 2);
        if let Some(trades) = file.get("paper_trades") {
            assert_eq!(&again["paper_trades"], trades);
        }
    }
}

// --------------------------------------------------------------------- demo data

#[test]
fn test_demo_dataset_is_bundled_deterministic_and_offline() {
    let (_dir, store) = temp_store();
    let calls = Arc::new(AtomicU32::new(0));
    let counted = calls.clone();
    let md = market(
        &store,
        FakeProvider::new("yfinance", move |_| {
            counted.fetch_add(1, Ordering::Relaxed);
            Err(Error::data("the demo dataset must never hit the network"))
        }),
    );
    let df = candles(&md, "DEMO:INDEX", "2016-01-01", "2020-12-31").unwrap();
    assert!(df.len() > 1200 && store.get_meta("DEMO:INDEX", "1d").unwrap().unwrap().source == "demo");
    let hourly = Query { symbol: "DEMO:INDEX", timeframe: "1h", ..Query::default() };
    assert!(matches!(md.get_candles(&hourly, &RunLog::default()), Err(Error::Data { .. })));
    let run = |symbol: &str, start: &str| {
        let req = json!({"symbol": symbol, "start": start, "end": "2024-12-31"});
        backtest::run_backtest(&md, &BacktestRequest::parse(&req).unwrap()).unwrap()
    };
    let res = run("DEMO:INDEX", "2015-01-01");
    assert_eq!(res["notes"], json!(["demo_data"]));
    assert!(res["metrics"]["total_trades"].as_i64().unwrap() > 5);
    assert_eq!(res["data_status"]["sources"], json!({"DEMO:INDEX": "demo"}));
    let crypto = run("DEMO:CRYPTO", "2018-01-01");
    assert!(crypto["profile"]["asset_class"] == "crypto");
    assert_eq!(crypto["annualization"]["periods_per_year"].as_f64(), Some(365.0));
    assert_eq!(calls.load(Ordering::Relaxed), 0);
}

#[test]
fn test_scanner_reads_static_datasets_up_to_their_last_bar() {
    let (_dir, store) = temp_store();
    let md = market(&store, FakeProvider::failing("no network", true));
    let req = json!({
        "symbols": ["DEMO:INDEX", "DEMO:CRYPTO"], "strategies": [{"strategy": "ma_cross"}], "lookback_bars": 300,
    });
    let res = scanner::run_scan(&md, &ScanRequest::parse(&req).unwrap(), None, calendar::now()).unwrap();
    assert_eq!(res["errors"], 0);
    let last = *sample::load("DEMO:INDEX").unwrap().ts.last().unwrap();
    let row = rows(&res["rows"]).iter().find(|r| r["symbol"] == "DEMO:INDEX").unwrap();
    assert!(row["bar_time"] == last && row["bars"] == 300 && row["source"] == "cache");
}

/// The Strategy Builder files of the Python version stay valid.
#[test]
fn stored_builder_strategies_compile() {
    let builder_cases = fixture("builder");
    let specs = rows(builder_cases.get("cases").unwrap_or(&builder_cases));
    let (_dir, store) = temp_store();
    let mut compiled = 0;
    for spec in specs.iter().filter_map(|c| c.get("spec")) {
        let id = store.save_custom_strategy("x", spec, None).unwrap();
        let saved = store.get_custom_strategy(id).unwrap().unwrap();
        assert_eq!(&saved["spec"], spec);
        compiled += usize::from(builder::compile(&saved["spec"], "custom:1").is_ok());
    }
    assert!(compiled > 0);
}

/// A range without any candle is not remembered as downloaded, not even one left by an older release.
#[test]
fn empty_answers_are_asked_again() {
    let (_dir, store) = temp_store();
    store.set_meta("SOL/USDT", "1d", "ccxt:okx", (ts("2016-01-01"), ts("2021-12-31")), None).unwrap();
    let md = market(&store, FakeProvider::new("okx", |_| Ok(Default::default())));
    let e = candles(&md, "SOL/USDT", "2016-01-01", "2021-12-31").unwrap_err();
    assert_eq!(e.to_string(), "No data for SOL/USDT (1d) between 2016-01-01 and 2021-12-31");
    let md = market(&store, FakeProvider::walk());
    assert!(candles(&md, "SOL/USDT", "2016-01-01", "2021-12-31").unwrap().len() > 2000);
    // An empty head before the first candle is known.
    let fake = FakeProvider::new("okx", |_| Ok(Default::default()));
    let md = market(&store, fake.clone());
    for _ in 0..2 {
        candles(&md, "SOL/USDT", "2014-01-01", "2021-12-31").unwrap();
    }
    assert_eq!(fake.calls().len(), 1);
}
