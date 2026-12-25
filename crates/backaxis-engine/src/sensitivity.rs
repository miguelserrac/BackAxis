//! The same backtest with higher and lower costs.

use std::time::Instant;

use serde_json::{json, Value};

use crate::backtest::{prepare, reproducibility, run_core};
use crate::error::Result;
use crate::host::Host;
use crate::i18n::num;
use crate::jobs;
use crate::logbook::RunLog;
use crate::metrics::metric;
use crate::schemas::BacktestRequest;
use crate::tr;

/// Multipliers of commission, spread and slippage.
pub const MULTIPLIERS: [f64; 5] = [0.0, 1.0, 2.0, 3.0, 5.0];

/// Runs the backtest once per multiplier. Without costs there is nothing to compare and the list
/// is empty.
pub fn cost_sensitivity(host: &dyn Host, req: &BacktestRequest) -> Result<Value> {
    let log = RunLog::default();
    let t0 = Instant::now();
    let prep = prepare(host, req, &log)?;
    let free = prep.cfg.is_free();
    let mut rows = Vec::new();
    let mut stops_winning_at = None;
    if free {
        log.warn(tr!("The costs are zero: there is nothing to multiply"));
    } else {
        jobs::set_total(MULTIPLIERS.len());
        for k in MULTIPLIERS {
            jobs::checkpoint()?;
            let cfg = prep.cfg.with_costs(k);
            let m = run_core(&prep.df, &prep.strategy, &prep.params, &cfg, &prep.ctx, prep.ppy)?.metrics;
            if stops_winning_at.is_none() && metric(&m, "total_return_pct").is_none_or(|r| r <= 0.0) {
                stops_winning_at = Some(k);
            }
            let mut row = json!({"multiplier": k});
            for key in ["total_return_pct", "sharpe", "max_drawdown_pct", "total_trades"] {
                row[key] = m.get(key).cloned().unwrap_or(Value::Null);
            }
            rows.push(row);
            jobs::progress(1, None);
        }
        let (msg, k) = match stops_winning_at {
            Some(k) => ("Cost sensitivity: {strategy} stops making money with costs ×{k}", k),
            None => ("Cost sensitivity: {strategy} still makes money with costs ×{k}", MULTIPLIERS[4]),
        };
        log.info(tr!(msg, strategy = tr!(&prep.strategy.name), k = num(k, 0)));
    }
    Ok(json!({
        "zero_costs": free,
        "rows": rows,
        // First of the multipliers where the return is not positive.
        "stops_winning_at": stops_winning_at,
        "reproducibility": reproducibility(&prep, req),
        "elapsed_ms": t0.elapsed().as_secs_f64() * 1000.0,
        "log": log.entries(),
    }))
}
