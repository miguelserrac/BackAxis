//! Complete requests through the cache, compared with the Python application, log lines included.

mod common;

#[path = "../../backaxis-engine/tests/common/services.rs"]
mod services;

use backaxis_engine::frame::Frame;
use backaxis_engine::host::{Host, Query};
use backaxis_engine::logbook::RunLog;
use backaxis_engine::Result;
use backaxis_server::data::market::MarketData;
use common::{reference_market, temp_store};
use tempfile::TempDir;

/// Market data that owns the directory of its database.
struct Owned(MarketData, #[allow(dead_code)] TempDir);

impl Host for Owned {
    fn candles(&self, q: &Query<'_>, log: &RunLog) -> Result<Frame> {
        self.0.candles(q, log)
    }
}

/// Every request starts with an empty cache, like the exporter.
fn check(part: &str) {
    let host = || {
        let (dir, store) = temp_store();
        Box::new(Owned(reference_market(&store), dir)) as Box<dyn Host>
    };
    services::check(part, host, true);
}

#[test]
fn backtests() {
    check("backtest");
}

#[test]
fn comparisons() {
    check("compare");
}

#[test]
fn optimizations() {
    check("optimize");
}

#[test]
fn walk_forward() {
    check("walkforward");
}

#[test]
fn monte_carlo() {
    check("montecarlo");
}

#[test]
fn portfolios() {
    check("portfolio");
}

#[test]
fn scans() {
    check("scanner");
}
