//! Cost sensitivity, crisis periods and the key that ties a result to its run.

#[path = "common/synth.rs"]
#[macro_use]
mod synth;

use backaxis_engine::backtest::run_backtest;
use backaxis_engine::calendar::DAY;
use backaxis_engine::crises::crises;
use backaxis_engine::jobs::JobManager;
use backaxis_engine::schemas::{BacktestRequest, Request, WalkForwardRequest};
use backaxis_engine::sensitivity::{cost_sensitivity, MULTIPLIERS};
use backaxis_engine::walkforward::walk_forward;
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
    let wfa = json!({"base": request(json!({})).to_json(), "x": {"key": "fast", "start": 5, "stop": 15, "step": 5}});
    let wfa = walk_forward(&TableHost::market(), &WalkForwardRequest::parse(&wfa).unwrap(), None).unwrap();
    assert_eq!(key(&wfa), base);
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

// -------------------------------------------------------------- crisis periods

fn ids(list: &[Value]) -> Vec<&str> {
    list.iter().map(|c| c["id"].as_str().unwrap()).collect()
}

/// Crises of flat curves on the given bars.
fn covered(times: &[i64], bar: i64, crypto: bool) -> Vec<Value> {
    let flat = vec![1.0; times.len()];
    crises(times, bar, &flat, &flat, crypto)
}

#[test]
fn crises_need_to_be_covered_completely() {
    let all = days("1999-01-01", 9200);
    assert_eq!(ids(&covered(&all, DAY, false)), ["dotcom", "financial", "covid", "rates"]);
    let crypto = ["dotcom", "financial", "covid", "rates", "crypto2018", "crypto2022"];
    assert_eq!(ids(&covered(&all, DAY, true)), crypto);
    let between =
        |a: &str, b: &str| -> Vec<i64> { all.iter().copied().filter(|t| (ts(a)..=ts(b)).contains(t)).collect() };
    assert_eq!(ids(&covered(&between("2020-02-19", "2020-03-23"), DAY, false)), ["covid"]);
    assert!(covered(&between("2020-02-20", "2020-03-23"), DAY, false).is_empty());
    assert!(covered(&between("2020-02-19", "2020-03-22"), DAY, false).is_empty());
    assert!(covered(&[], DAY, true).is_empty());
    // Hourly bars that end on the last day, and the weekly bar that contains it.
    let hourly: Vec<i64> = (0..=33 * 24 + 15).map(|h| ts("2020-02-19") + h * 3600).collect();
    assert_eq!(ids(&covered(&hourly, 3600, false)), ["covid"]);
    let weekly = |n: i64| -> Vec<i64> { (0..n).map(|w| ts("2020-01-06") + w * 7 * DAY).collect() };
    assert_eq!(ids(&covered(&weekly(12), 7 * DAY, false)), ["covid"], "the last week starts on 2020-03-23");
    assert!(covered(&weekly(11), 7 * DAY, false).is_empty());
}

#[test]
fn crises_cut_the_curves_from_the_close_of_the_first_day() {
    let times = days("2020-02-01", 90);
    let at = |d: &str| times.iter().position(|t| *t == ts(d)).unwrap();
    let mut equity = vec![100.0; 90];
    let mut benchmark = vec![100.0; 90];
    // Outside the period nothing counts.
    equity[at("2020-02-10")] = 500.0;
    equity[at("2020-03-24")] = 1.0;
    equity[at("2020-02-19")] = 200.0;
    for i in at("2020-02-20")..=at("2020-03-23") {
        equity[i] = 180.0;
        benchmark[i] = 60.0;
    }
    equity[at("2020-03-01")] = 150.0;
    equity[at("2020-03-10")] = 220.0;
    benchmark[at("2020-03-23")] = 70.0;
    let out = &crises(&times, DAY, &equity, &benchmark, false)[0];
    approx!(out["strategy"]["return_pct"].as_f64().unwrap(), -10.0);
    approx!(out["strategy"]["max_drawdown_pct"].as_f64().unwrap(), -25.0);
    approx!(out["benchmark"]["return_pct"].as_f64().unwrap(), -30.0);
    approx!(out["benchmark"]["max_drawdown_pct"].as_f64().unwrap(), -40.0);
    assert_eq!((&out["start"], &out["end"]), (&json!("2020-02-19"), &json!("2020-03-23")));
}

#[test]
fn backtests_report_the_crises_of_their_asset() {
    let of = |extra: Value| backtest(extra)["crises"].as_array().unwrap().clone();
    // The synthetic market goes from 2015-01-01 to 2023-03-19.
    assert_eq!(ids(&of(json!({}))), ["covid", "rates"]);
    assert_eq!(ids(&of(json!({"symbol": "BTC-USD"}))), ["covid", "rates", "crypto2018", "crypto2022"]);
    assert!(of(json!({"symbol": "DEMO:INDEX"})).is_empty());
    let out = backtest(json!({}));
    let index = |d: &str| out["candles"]["t"].as_array().unwrap().iter().position(|t| *t == ts(d)).unwrap();
    let value = |d: &str| out["benchmark"][index(d)].as_f64().unwrap();
    let expected = (value("2020-03-23") / value("2020-02-19") - 1.0) * 100.0;
    assert!((out["crises"][0]["benchmark"]["return_pct"].as_f64().unwrap() - expected).abs() < 0.01);
}
