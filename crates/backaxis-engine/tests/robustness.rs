//! Cost sensitivity, crisis periods and the key that ties a result to its run.

#[path = "common/synth.rs"]
#[macro_use]
mod synth;

use backaxis_engine::backtest::run_backtest;
use backaxis_engine::jobs::JobManager;
use backaxis_engine::schemas::{BacktestRequest, Request};
use backaxis_engine::sensitivity::{cost_sensitivity, MULTIPLIERS};
use backaxis_engine::Error;
use serde_json::{json, Value};
use synth::*;

fn request(extra: Value) -> BacktestRequest {
    let mut base = json!({"symbol": "AAPL", "strategy": "ma_cross", "params": {"fast": 10, "slow": 60}});
    base.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
    BacktestRequest::parse(&base).unwrap()
}

fn costs(extra: Value) -> Value {
    cost_sensitivity(&TableHost::market(), &request(extra)).unwrap()
}

fn backtest(extra: Value) -> Value {
    run_backtest(&TableHost::market(), &request(extra)).unwrap()
}

fn column(out: &Value, key: &str) -> Vec<f64> {
    out["rows"].as_array().unwrap().iter().map(|r| r[key].as_f64().unwrap()).collect()
}

#[test]
fn costs_are_multiplied_together() {
    let extra = |k: f64| {
        json!({"commission_pct": 0.1 * k, "commission_maker_pct": 0.05 * k, "min_commission": 2.0 * k,
               "spread_pct": 0.04 * k, "slippage_pct": 0.03 * k, "order_type": "limit", "order_offset_pct": 0.2})
    };
    let out = costs(extra(1.0));
    assert_eq!(column(&out, "multiplier"), MULTIPLIERS);
    assert_eq!(out["zero_costs"], false);
    for (row, k) in out["rows"].as_array().unwrap().iter().zip(MULTIPLIERS) {
        let expected = backtest(extra(k));
        for key in ["total_return_pct", "sharpe", "max_drawdown_pct"] {
            approx!(row[key].as_f64().unwrap(), expected["metrics"][key].as_f64().unwrap());
        }
        assert_eq!(row["total_trades"], expected["metrics"]["total_trades"]);
    }
    let returns = column(&out, "total_return_pct");
    assert!(returns.windows(2).all(|w| w[0] > w[1]), "{returns:?}");
}

#[test]
fn slippage_in_atr_is_also_a_cost() {
    let atr = |k: f64| json!({"commission_pct": 0, "spread_pct": 0, "slippage_mode": "atr", "slippage_atr": 0.1 * k});
    let out = costs(atr(1.0));
    let expected = backtest(atr(3.0));
    approx!(column(&out, "total_return_pct")[3], expected["metrics"]["total_return_pct"].as_f64().unwrap());
    // The fixed slippage is not used in this mode.
    assert_eq!(
        costs(json!({"commission_pct": 0, "spread_pct": 0, "slippage_mode": "atr", "slippage_atr": 0,
                            "slippage_pct": 0.1}))["zero_costs"],
        true
    );
}

#[test]
fn the_first_multiplier_that_does_not_win_is_reported() {
    let cheap = costs(json!({"commission_pct": 0.0001, "spread_pct": 0, "slippage_pct": 0}));
    let returns = column(&cheap, "total_return_pct");
    assert!(returns[4] > 0.0 && cheap["stops_winning_at"].is_null(), "{returns:?}");
    let expensive = costs(json!({"commission_pct": 1.0}));
    let returns = column(&expensive, "total_return_pct");
    let first = returns.iter().position(|r| *r <= 0.0).unwrap();
    assert!(first > 0, "{returns:?}");
    assert_eq!(expensive["stops_winning_at"], MULTIPLIERS[first]);
}

#[test]
fn without_costs_there_is_nothing_to_compare() {
    let out = costs(json!({"commission_pct": 0, "spread_pct": 0, "slippage_pct": 0, "borrow_rate_pct": 3}));
    assert_eq!((&out["zero_costs"], &out["rows"], &out["stops_winning_at"]), (&json!(true), &json!([]), &Value::Null));
    assert!(out["log"].to_string().contains("The costs are zero"));
}

#[test]
fn cost_sensitivity_can_be_cancelled_and_reports_progress() {
    let jobs = JobManager::default();
    let run = |id: &str| jobs.run("costs", id, || cost_sensitivity(&TableHost::market(), &request(json!({}))));
    assert!(run("a").is_ok());
    let job = jobs.get("a").unwrap().to_json();
    assert_eq!((&job["done"], &job["total"]), (&json!(5), &json!(5)));
    jobs.cancel("b");
    assert!(matches!(run("b"), Err(Error::Cancelled { .. })));
}

#[test]
fn the_run_key_changes_with_strategy_parameters_data_and_costs() {
    let key = |v: &Value| v["reproducibility"]["run_key"].as_str().unwrap().to_string();
    let base = key(&backtest(json!({})));
    assert_eq!(key(&costs(json!({}))), base);
    // How the result is reported does not matter, nor does the way of writing the same values.
    for same in [
        json!({"oos_mode": "ratio", "oos_ratio": 0.3, "label": "x", "benchmark": "SPY"}),
        json!({"params": {"fast": 10.0, "slow": 60, "ma_type": "sma"}}),
        json!({"start": "2000-01-01"}),
    ] {
        assert_eq!(key(&backtest(same.clone())), base, "{same}");
    }
    for other in [
        json!({"strategy": "rsi_reversion", "params": {}}),
        json!({"params": {"fast": 11, "slow": 60}}),
        json!({"start": "2016-01-01"}),
        json!({"symbol": "MSFT"}),
        json!({"commission_pct": 0.07}),
        json!({"initial_capital": 5000}),
        json!({"stop_loss_pct": 5}),
    ] {
        assert_ne!(key(&backtest(other.clone())), base, "{other}");
    }
}
