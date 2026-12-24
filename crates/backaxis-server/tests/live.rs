//! Real network, run by hand: `cargo test -p backaxis-server --test live -- --ignored --nocapture`.

use std::sync::Arc;

use backaxis_server::data::exchanges::Crypto;
use backaxis_server::data::http::Net;
use backaxis_server::data::market::system_clock;
use backaxis_server::data::retry::Retry;
use backaxis_server::data::yahoo::Yahoo;
use backaxis_server::data::{DataProvider, Download};

const DAY: i64 = 86_400_000_000;

fn request<'a>(symbol: &'a str, timeframe: &'a str, exchange: &'a str) -> Download<'a> {
    let end = system_clock()();
    let start = end - 20 * DAY;
    Download { symbol, timeframe, start, end, adjustment: Some("total_return"), exchange, fallbacks: &[] }
}

#[test]
#[ignore = "needs the network"]
fn yahoo() {
    let yahoo = Yahoo::new(Arc::new(Net::default()), Retry::default(), system_clock());
    for (symbol, tf) in [("AAPL", "1d"), ("^GSPC", "1d"), ("EURUSD=X", "1h"), ("ITX.MC", "4h"), ("SPY", "1wk")] {
        let got = yahoo.fetch(&request(symbol, tf, "")).unwrap_or_else(|e| panic!("{symbol}: {e}"));
        println!("{symbol} {tf}: {} candles, last close {:?}", got.frame.len(), got.frame.close.last());
        assert!(!got.frame.is_empty());
    }
    let e = yahoo.fetch(&request("NOPE-NOT-A-TICKER", "1d", "")).unwrap_err();
    println!("{e}");
    assert!(!yahoo.search("apple", 8).is_empty());
}

#[test]
#[ignore = "needs the network; some exchanges block some regions"]
fn exchanges() {
    let crypto = Crypto::new(Arc::new(Net::default()), Retry::default(), system_clock());
    let mut failed = Vec::new();
    for name in ["binance", "kraken", "coinbase", "okx", "kucoin", "bybit", "bitstamp"] {
        let symbol = if matches!(name, "kraken" | "coinbase" | "bitstamp") { "BTC/USD" } else { "BTC/USDT" };
        match crypto.fetch(&request(symbol, "1h", name)) {
            Ok(got) => println!("{name}: {} candles, last close {:?}", got.frame.len(), got.frame.close.last()),
            Err(e) => failed.push(format!("{name}: {e}")),
        }
    }
    println!("{}", failed.join("\n"));
    assert!(failed.len() < 7);
}
