//! What the engine asks for: candles, and strategies of every origin.

use backaxis_engine::frame::Frame;
use backaxis_engine::host::{Host, Query};
use backaxis_engine::logbook::RunLog;
use backaxis_engine::repro::{data_hash, same_candles, tolerant_fingerprint};
use backaxis_engine::schemas::BacktestRequest;
use backaxis_engine::strategies::{self, Strategy, STRATEGIES};
use backaxis_engine::trials::{self, Scope, Trial};
use backaxis_engine::{backtest, builder, Result};
use serde_json::{json, Value};

use crate::data::market::MarketData;
use crate::plugins::Plugins;
use crate::store::Store;

pub struct Services {
    pub market: MarketData,
    pub plugins: Plugins,
}

impl Services {
    pub fn new(market: MarketData) -> Self {
        let plugins = Plugins::new(market.store().path().parent().unwrap_or_else(|| "".as_ref()));
        Services { market, plugins }
    }

    pub fn store(&self) -> &Store {
        self.market.store()
    }

    /// A backtest asked for by the user, which counts as a trial.
    pub fn backtest(&self, req: &BacktestRequest) -> Result<Value> {
        let result = backtest::run_backtest(self, req)?;
        let counted = trials::of_backtest(self, req, &result)
            .and_then(|trial| self.record_trials(&Scope::of(req), trial.as_slice()));
        if let Err(e) = counted {
            log::warn!("The trial counter could not be updated: {e}");
        }
        Ok(result)
    }

    /// Every strategy: built-in, Python plugins and those of the Strategy Builder.
    pub fn strategies(&self) -> Result<Vec<Value>> {
        let mut out: Vec<Value> = STRATEGIES.iter().map(Strategy::describe).collect();
        out.extend(self.plugins.all().iter().map(Strategy::describe));
        // A stored strategy that is no longer valid only appears in the Strategy Builder.
        let custom = self.store().list_custom_strategies()?;
        let compiled = custom.iter().filter_map(|r| builder::compile(&r["spec"], &format!("custom:{}", r["id"])).ok());
        out.extend(compiled.map(|s| s.describe()));
        Ok(out)
    }

    /// Compares the fingerprint of a snapshot with the candles stored now. Nothing is downloaded.
    /// Snapshots of earlier versions only have the exact hash.
    pub fn check_data(&self, fingerprint: &Value) -> Result<Value> {
        let text = |key: &str| fingerprint[key].as_str();
        let time = |key: &str| fingerprint[key].as_i64();
        let (Some(hash), Some(symbol), Some(tf), Some(start)) =
            (text("data_hash"), text("symbol"), text("timeframe"), time("start"))
        else {
            return Ok(json!({"status": "unknown"}));
        };
        let adjustment = text("adjustment");
        let key = MarketData::cache_key(symbol, adjustment);
        let df = self.store().load_candles(&key, tf, Some(start), time("end"))?;
        if df.is_empty() {
            return Ok(json!({"status": "missing"}));
        }
        let current = data_hash(&df, symbol, tf, adjustment);
        let same = current == hash
            || same_candles(&fingerprint["tolerant"], &tolerant_fingerprint(&df, symbol, tf, adjustment));
        let status = if same { "match" } else { "changed" };
        Ok(json!({"status": status, "current_hash": current, "bars": df.len()}))
    }
}

impl Host for Services {
    fn candles(&self, query: &Query<'_>, log: &RunLog) -> Result<Frame> {
        self.market.get_candles(query, log)
    }

    fn strategy(&self, id: &str, spec: Option<&Value>) -> Result<Strategy> {
        if let Some(s) = strategies::find(id) {
            return Ok(s.clone());
        }
        if id.starts_with("user:") {
            return self.plugins.find(id).ok_or_else(|| strategies::unknown(id));
        }
        let Some(number) = id.strip_prefix("custom:") else {
            return Err(strategies::unknown(id));
        };
        if let Some(spec) = spec {
            return builder::compile(spec, id);
        }
        let row = number.parse().ok().map(|n| self.store().get_custom_strategy(n)).transpose()?.flatten();
        builder::compile(&row.ok_or_else(|| strategies::unknown(id))?["spec"], id)
    }

    fn trials(&self, scope: &Scope) -> Result<Vec<Trial>> {
        self.store().list_trials(scope)
    }

    fn record_trials(&self, scope: &Scope, trials: &[Trial]) -> Result<()> {
        self.store().save_trials(scope, trials)
    }
}
