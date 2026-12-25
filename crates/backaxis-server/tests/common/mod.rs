//! Shared helpers of the server tests.
#![allow(dead_code)]

#[path = "../../../backaxis-engine/tests/common/mod.rs"]
mod engine;

#[path = "../../../backaxis-engine/tests/common/synth.rs"]
pub mod synth;

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

use backaxis_engine::frame::Frame;
use backaxis_engine::{Error, Result};
use backaxis_server::data::market::MarketData;
use backaxis_server::data::{Candles, DataProvider, Download, Repairs, SECOND};
use backaxis_server::store::Store;
pub use engine::*;
use serde_json::Value;
use tempfile::TempDir;

/// A store in its own directory, removed with it.
pub fn temp_store() -> (TempDir, Arc<Store>) {
    let dir = tempfile::tempdir().expect("temporary directory");
    let store = Store::open(dir.path().join("test_cache.db")).expect("store");
    (dir, Arc::new(store))
}

/// A request received by a [`FakeProvider`], in seconds.
#[derive(Debug, Clone, PartialEq)]
pub struct Call {
    pub symbol: String,
    pub timeframe: String,
    pub start: i64,
    pub end: i64,
    pub adjustment: Option<String>,
}

type Answer = Box<dyn Fn(&Call) -> Result<Frame> + Send + Sync>;

/// Serves candles from memory and records every request.
pub struct FakeProvider {
    source: &'static str,
    answer: Answer,
    calls: Mutex<Vec<Call>>,
}

impl FakeProvider {
    pub fn new(source: &'static str, answer: impl Fn(&Call) -> Result<Frame> + Send + Sync + 'static) -> Arc<Self> {
        Arc::new(FakeProvider { source, answer: Box::new(answer), calls: Mutex::default() })
    }

    /// The same daily series for every symbol: 3000 days from 2015.
    pub fn walk() -> Arc<Self> {
        let data = synth::walk(&synth::days("2015-01-01", 3000), 7);
        Self::new("yfinance", move |c| Ok(data.between(c.start, c.end)))
    }

    pub fn failing(msg: &'static str, offline: bool) -> Arc<Self> {
        Self::new("yfinance", move |_| Err(Error::Data { msg: msg.into(), offline }))
    }

    pub fn calls(&self) -> Vec<Call> {
        self.calls.lock().unwrap().clone()
    }
}

impl DataProvider for FakeProvider {
    fn fetch(&self, d: &Download<'_>) -> Result<Candles> {
        let call = Call {
            symbol: d.symbol.into(),
            timeframe: d.timeframe.into(),
            start: d.start.div_euclid(SECOND),
            end: d.end.div_euclid(SECOND),
            adjustment: d.adjustment.map(str::to_string),
        };
        self.calls.lock().unwrap().push(call.clone());
        let frame = (self.answer)(&call)?;
        Ok(Candles { frame, repairs: Repairs::default(), source: self.source.into() })
    }
}

/// Market data where every symbol comes from the same provider.
pub fn market(store: &Arc<Store>, provider: Arc<FakeProvider>) -> MarketData {
    MarketData::with_providers(store.clone(), provider.clone(), provider)
}

fn reference_series() -> &'static HashMap<(String, String), Frame> {
    static DATA: OnceLock<HashMap<(String, String), Frame>> = OnceLock::new();
    DATA.get_or_init(|| {
        let mut series = SeriesCache::default();
        let text = |v: &Value| v.as_str().unwrap().to_string();
        let entries = fixture("provider");
        let entry =
            |e: &Value| ((text(&e["symbol"]), text(&e["timeframe"])), series.get(e["series"].as_str().unwrap()));
        rows(&entries).iter().map(entry).collect()
    })
}

/// The offline provider used to export the reference results.
pub fn reference_market(store: &Arc<Store>) -> MarketData {
    let serve = |c: &Call| {
        let series = reference_series().get(&(c.symbol.clone(), c.timeframe.clone()));
        let series = series.ok_or_else(|| Error::data(format!("No data for {}", c.symbol)))?;
        Ok(series.between(c.start, c.end))
    };
    MarketData::with_providers(store.clone(), FakeProvider::new("yfinance", serve), FakeProvider::new("ccxt", serve))
        .with_clock(Arc::new(|| RECORDED_AT * SECOND))
}
