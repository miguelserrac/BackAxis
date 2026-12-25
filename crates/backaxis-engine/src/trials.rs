//! Combinations tried on a series with a strategy. The host keeps their Sharpe ratios, so the
//! deflated Sharpe ratio counts every attempt and not only those of the last search.

use std::collections::BTreeMap;

use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use crate::assets::normalize_symbol;
use crate::error::Result;
use crate::host::Host;
use crate::schemas::{BacktestRequest, Request};
use crate::strategies::{Params, Runner, Strategy};

/// Fields of a request that do not make another combination: the series and its dates, the costs,
/// the capital and what is only reported.
const IGNORED: [&str; 26] = [
    "symbol",
    "timeframe",
    "start",
    "end",
    "strategy",
    "params",
    "custom_spec",
    "initial_capital",
    "refresh",
    "label",
    "commission_pct",
    "commission_maker_pct",
    "min_commission",
    "slippage_pct",
    "spread_pct",
    "slippage_mode",
    "slippage_atr",
    "borrow_rate_pct",
    "funding_rate_pct",
    "intrabar_policy",
    "price_adjustment",
    "annualization",
    "oos_mode",
    "oos_ratio",
    "oos_date",
    "benchmark",
];
/// Optional distances and limits where zero means "off".
const ZERO_IS_OFF: [&str; 12] = [
    "stop_loss_pct",
    "stop_atr",
    "take_profit_pct",
    "trailing_stop_pct",
    "trailing_atr",
    "breakeven_trigger_pct",
    "breakeven_trigger_r",
    "scale_out_trigger_pct",
    "scale_out_trigger_r",
    "adx_min",
    "daily_loss_limit_pct",
    "max_dd_limit_pct",
];
/// Characters kept of the hash of a combination.
const HASH_LEN: usize = 32;

/// What a counter of trials refers to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Scope {
    pub symbol: String,
    pub timeframe: String,
    pub strategy: String,
}

impl Scope {
    pub fn new(symbol: &str, timeframe: &str, strategy: &str) -> Self {
        Scope { symbol: normalize_symbol(symbol), timeframe: timeframe.into(), strategy: strategy.into() }
    }

    pub fn of(req: &BacktestRequest) -> Self {
        Scope::new(&req.symbol, &req.timeframe, &req.strategy)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Trial {
    /// Hash of the parameters and the trading rules.
    pub combination: String,
    /// Per bar, not annualized.
    pub sharpe: f64,
}

/// Trading rules of a request that differ from the defaults, so rules added by later versions do
/// not change the hash of the combinations already counted.
pub struct Rules(BTreeMap<String, Value>);

impl Rules {
    pub fn new(strategy: &Strategy, req: &BacktestRequest) -> Result<Self> {
        let defaults = BacktestRequest::parse(&json!({"symbol": "X"}))?.to_json();
        let mut rules = BTreeMap::new();
        for (key, value) in req.to_json().as_object().into_iter().flatten() {
            let off = ZERO_IS_OFF.contains(&key.as_str()) && value.as_f64() == Some(0.0);
            if !IGNORED.contains(&key.as_str()) && !off && *value != defaults[key] {
                rules.insert(key.clone(), value.clone());
            }
        }
        if let Runner::Builder(spec) = &strategy.runner {
            rules.insert("rules".into(), json!([spec.long_entry, spec.long_exit, spec.short_entry, spec.short_exit]));
        }
        Ok(Rules(rules))
    }

    /// Identifies the combination of these rules with some resolved parameters.
    pub fn combination(&self, params: &Params) -> String {
        let params: BTreeMap<_, _> = params.iter().collect();
        let hash = Sha256::digest(json!([params, self.0]).to_string());
        let hex: String = hash.iter().map(|b| format!("{b:02x}")).collect();
        hex[..HASH_LEN].into()
    }
}

/// The trial of a finished backtest: in sample when it has a split. `None` without a Sharpe ratio.
pub fn of_backtest(host: &dyn Host, req: &BacktestRequest, result: &Value) -> Result<Option<Trial>> {
    let metrics = if result["split"].is_object() { &result["split"]["is"] } else { &result["metrics"] };
    let (Some(sharpe), Some(ppy)) =
        (metrics["sharpe"].as_f64(), result["annualization"]["periods_per_year"].as_f64().filter(|p| *p > 0.0))
    else {
        return Ok(None);
    };
    let strategy = host.strategy(&req.strategy, req.custom_spec.as_ref())?;
    let combination = Rules::new(&strategy, req)?.combination(&strategy.resolve_params(&req.params)?);
    Ok(Some(Trial { combination, sharpe: sharpe / ppy.sqrt() }))
}
