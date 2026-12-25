//! Execution model, with results worked out by hand from `docs/methodology.md`. The tests keep
//! the names they had in the Python suite.

#[path = "common/synth.rs"]
#[macro_use]
mod synth;

use backaxis_engine::backtest::{run_backtest, run_core, CoreRun};
use backaxis_engine::calendar::{hour, local_clock, DAY};
use backaxis_engine::engine::config::SlippageMode;
use backaxis_engine::engine::{
    simulate, DdAction, Direction, EngineConfig, OrderType, Policy, SignalSet, Simulation, Sizing, SubBarResolver,
    Trade,
};
use backaxis_engine::frame::Frame;
use backaxis_engine::metrics::metric;
use backaxis_engine::schemas::{BacktestRequest, Request};
use backaxis_engine::strategies::{find, Params, Strategy, StrategyCtx, STRATEGIES};
use serde_json::{json, Value};
use synth::*;

const HOUR: i64 = 3600;

/// Dual momentum needs a benchmark, which these tests do not have; it then uses the asset alone.
fn core(df: &Frame, s: &Strategy, params: Value, cfg: &EngineConfig) -> CoreRun {
    let params = s.resolve_params(params.as_object().unwrap()).unwrap();
    run_core(df, s, &params, cfg, &StrategyCtx::default(), 252.0).unwrap()
}

fn closed_before(sim: &Simulation, k: usize) -> Vec<Trade> {
    sim.trades.iter().filter(|t| t.exit_index < k).cloned().collect()
}

#[test]
fn test_signal_executes_on_next_bar_open_with_slippage_and_commission() {
    let df =
        frame(&[(100., 101., 99., 100.), (110., 112., 108., 111.), (120., 121., 119., 120.), (130., 131., 129., 130.)]);
    let cfg = EngineConfig { commission: 0.001, slippage: 0.01, ..EngineConfig::default() };
    let res = long(&df, &[0], &[1], &cfg, false);
    assert_eq!(res.trades.len(), 1);
    let t = &res.trades[0];
    // Signal on the close of bar 0, filled at the open of bar 1 (110), never at 100.
    assert_eq!(t.entry_time, df.ts[1]);
    approx!(t.entry_price, 110.0 * 1.01);
    // Exit signal at the close of bar 1, filled at the open of bar 2 minus slippage.
    assert_eq!(t.exit_time, df.ts[2]);
    approx!(t.exit_price, 120.0 * 0.99);
    let shares = 10_000.0 / (110.0 * 1.01 * 1.001);
    approx!(t.shares, shares);
    approx!(t.entry_fee, shares * 110.0 * 1.01 * 0.001);
    approx!(t.exit_fee, shares * 120.0 * 0.99 * 0.001);
    let cash = shares * 120.0 * 0.99 * (1.0 - 0.001);
    approx!(res.equity[3], cash);
    approx!(t.pnl, cash - 10_000.0);
}

const ROUND_TRIP: [(f64, f64, f64, f64); 5] = [
    (100., 101., 99., 100.),  // 0  entry signal at this close
    (102., 103., 101., 102.), // 1  the entry fills at this open (102)
    (104., 106., 103., 105.), // 2  exit signal at this close
    (106., 107., 104., 104.), // 3  the exit fills at this open (106)
    (103., 104., 102., 103.), // 4
];

#[test]
fn test_signal_on_last_bar_is_never_executed() {
    for events in [false, true] {
        let res = long(&frame(&ROUND_TRIP), &[4], &[], &EngineConfig::default(), events);
        assert!(res.trades.is_empty());
        assert!(res.equity.iter().all(|e| *e == 10_000.0));
    }
}

#[test]
fn test_equity_marks_to_market_and_open_position_closed_at_end() {
    let df = frame(&[
        (100., 100., 100., 100.),
        (100., 100., 100., 100.),
        (100., 110., 100., 110.),
        (110., 120., 110., 120.),
    ]);
    let res = long(&df, &[0], &[], &free(), false);
    approx!(res.equity[2], 11_000.0);
    assert_eq!(res.trades[0].exit_reason, "End of data");
    approx!(res.equity[3], 12_000.0);
}

/// Perturbing the bars after `k` must not alter equity or trades before it.
#[test]
fn test_future_data_does_not_change_past_results() {
    let (df, k) = (make_ohlcv(500, 7), 300);
    let tampered = tamper(&df, k);
    let cfg = EngineConfig { stop_loss: Some(0.05), take_profit: Some(0.1), ..EngineConfig::default() };
    for s in STRATEGIES.iter() {
        let (a, b) = (core(&df, s, json!({}), &cfg).sim, core(&tampered, s, json!({}), &cfg).sim);
        assert_eq!(a.equity[..k], b.equity[..k], "{}", s.id);
        assert_eq!(closed_before(&a, k), closed_before(&b, k), "{}", s.id);
    }
}

#[test]
fn test_truncated_history_gives_identical_signals() {
    let df = make_ohlcv(400, 7);
    let ctx = StrategyCtx::default();
    for s in STRATEGIES.iter() {
        let full = s.run(&df, &Params::new(), &ctx).unwrap();
        for cut in [120, 250, 399] {
            let part = s.run(&df.slice(0, cut + 1), &Params::new(), &ctx).unwrap();
            assert_eq!(full.entries[..=cut], part.entries, "{}", s.id);
            assert_eq!(full.exits[..=cut], part.exits, "{}", s.id);
        }
    }
}

#[test]
fn test_entries_always_follow_their_signal_bar() {
    let df = make_ohlcv(800, 7);
    for s in STRATEGIES.iter() {
        let run = core(&df, s, json!({}), &EngineConfig::default());
        for t in &run.sim.trades {
            assert_eq!(t.entry_index, t.signal_index + 1);
            assert!(run.signals.entries[t.signal_index]);
            approx!(t.entry_price, df.open[t.entry_index] * 1.0005);
        }
    }
}

#[test]
fn test_stop_loss_intrabar_and_gap() {
    let cfg = EngineConfig { stop_loss: Some(0.05), ..free() };
    // Entry at 100 on bar 1; bar 2 trades down to 94, so the stop fills at 95.
    let df = frame(&[(100., 100., 100., 100.), (100., 101., 99., 100.), (99., 99., 94., 96.), (96., 97., 95., 96.)]);
    let t = &long(&df, &[0], &[], &cfg, false).trades[0];
    assert_eq!((t.exit_reason, t.exit_index), ("Stop-Loss", 2));
    approx!(t.exit_price, 95.0);
}

#[test]
fn test_take_profit_and_conservative_same_bar_resolution() {
    let cfg = EngineConfig { take_profit: Some(0.10), ..free() };
    let df =
        frame(&[(100., 100., 100., 100.), (100., 101., 99., 100.), (101., 111., 100., 105.), (105., 106., 104., 105.)]);
    let t = &long(&df, &[0], &[], &cfg, false).trades[0];
    assert_eq!(t.exit_reason, "Take-Profit");
    approx!(t.exit_price, 110.0);
    // A bar that touches both levels is assumed to hit the stop first.
    let df =
        frame(&[(100., 100., 100., 100.), (100., 101., 99., 100.), (100., 115., 90., 100.), (100., 100., 100., 100.)]);
    let t = &long(&df, &[0], &[], &EngineConfig { stop_loss: Some(0.05), ..cfg }, false).trades[0];
    assert_eq!(t.exit_reason, "Stop-Loss");
}

#[test]
fn test_position_size_keeps_cash_aside() {
    let flat = |p| (p, p, p, p);
    let df = frame(&[flat(100.), flat(100.), flat(200.), flat(200.)]);
    let res = long(&df, &[0], &[2], &EngineConfig { position_size: 0.5, ..free() }, false);
    approx!(res.equity[3], 15_000.0); // half of the capital doubles
}

#[test]
fn test_no_reentry_until_new_signal_after_stop() {
    let after = (85., 86., 84., 85.);
    let df = frame(&[(100., 100., 100., 100.), (100., 100., 100., 100.), (100., 100., 80., 85.), after, after, after]);
    // The signal still on at bar 1 must not open again after the stop.
    let res = long(&df, &[0, 1], &[], &EngineConfig { stop_loss: Some(0.1), ..free() }, false);
    assert_eq!(res.trades.len(), 1);
}

#[test]
fn test_commission_and_slippage_reduce_returns() {
    let df = make_ohlcv(600, 7);
    let run = |cfg| core(&df, find("ma_cross").unwrap(), json!({"fast": 10, "slow": 30}), &cfg).metrics;
    let m0 = run(free());
    let m1 = run(EngineConfig { commission: 0.002, slippage: 0.002, ..EngineConfig::default() });
    assert_eq!(m0["total_trades"], m1["total_trades"]);
    assert!(metric(&m0, "total_trades").unwrap() > 0.0);
    assert!(metric(&m1, "total_return_pct") < metric(&m0, "total_return_pct"));
}

// ---------------------------------------------------------------------------------- golden

#[test]
fn test_signal_at_close_fills_next_open_with_costs() {
    for events in [false, true] {
        let cfg = EngineConfig { commission: 0.001, slippage: 0.002, ..EngineConfig::default() };
        let sim = long(&frame(&ROUND_TRIP), &[0], &[2], &cfg, events);
        let [t] = &sim.trades[..] else { panic!("one trade") };
        assert_eq!((t.signal_index, t.entry_index, t.exit_index), (0, 1, 3));
        approx!(t.entry_price, 102.204); // 102 × 1.002
        approx!(t.shares, 97.74578284617033); // 10 000 / (102.204 × 1.001)
        approx!(t.entry_fee, 9.99000999000999);
        approx!(t.exit_price, 105.788); // 106 × 0.998
        approx!(t.exit_fee, 10.340330875730666);
        approx!(t.pnl, 329.99054485493434); // 10 340.33… × 0.999 − 10 000
        approx!(t.return_pct, 329.99054485493434 / 10_000.0);
        approx!(sim.equity[4], 10_329.990544854934);
    }
}

#[test]
fn test_future_bars_never_change_past_decisions() {
    let run = |rows: [_; 5]| long(&frame(&rows), &[0], &[2], &free(), false).trades.remove(0);
    let base = run(ROUND_TRIP);
    let mut future = ROUND_TRIP;
    future[4] = (50., 51., 40., 45.); // crash after the exit
    let t = run(future);
    assert_eq!((t.entry_price, t.exit_price, t.pnl), (base.entry_price, base.exit_price, base.pnl));
    let mut moved = ROUND_TRIP;
    moved[1].0 = 101.; // the open of the fill bar is the price traded
    assert_eq!(run(moved).entry_price, 101.0);
}

#[test]
fn test_minimum_commission_per_fill() {
    let df = frame(&[(100., 100., 100., 100.), (100., 101., 99., 100.), (110., 111., 109., 110.)]);
    let cfg = EngineConfig { commission: 0.001, position_size: 0.1, min_commission: 5.0, ..free() };
    let t = &long(&df, &[0], &[1], &cfg, false).trades[0];
    approx!(t.shares, 9.990009990009991); // 1 000 / (100 × 1.001)
    approx!(t.entry_fee, 5.0); // the percent fees would be 0.999 and 1.0989
    approx!(t.exit_fee, 5.0);
    approx!(t.pnl, 89.90009990009992);
}

#[test]
fn test_gap_through_stop_fills_at_the_open() {
    // Bar 2 opens at 90, below the stop at 95.
    let df = frame(&[(100., 100., 100., 100.), (100., 101., 99., 100.), (90., 92., 88., 91.), (91., 92., 90., 91.)]);
    for events in [false, true] {
        let t = &long(&df, &[0], &[], &EngineConfig { stop_loss: Some(0.05), ..free() }, events).trades[0];
        assert_eq!((t.exit_reason, t.exit_index), ("Stop-Loss", 2));
        approx!(t.exit_price, 90.0);
        approx!(t.shares, 100.0);
        approx!(t.pnl, -1_000.0);
    }
}

/// Bar 2 spans both the 5 % stop (95) and the 5 % target (105) without gapping through them.
fn ambiguous() -> Frame {
    frame(&[(100., 101., 99., 100.), (100., 101., 99.5, 100.), (100., 106., 94., 100.), (100., 101., 99., 100.)])
}

fn touch_both(policy: Policy, resolver: Option<&SubBarResolver>, events: bool) -> Simulation {
    let cfg = EngineConfig { stop_loss: Some(0.05), take_profit: Some(0.05), intrabar_policy: policy, ..free() };
    let (entries, exits) = (set(4, &[0]), set(4, &[]));
    let signals = SignalSet { entries: &entries, exits: &exits, short_entries: None, short_exits: None };
    simulate(&ambiguous(), signals, &cfg, events, resolver)
}

#[test]
fn test_stop_and_target_in_one_bar() {
    let cases = [(Policy::Conservative, "Stop-Loss", 95.0, -500.0), (Policy::Optimistic, "Take-Profit", 105.0, 500.0)];
    for (policy, reason, price, pnl) in cases {
        for events in [false, true] {
            let sim = touch_both(policy, None, events);
            let t = &sim.trades[0];
            assert_eq!((t.exit_reason, t.exit_index), (reason, 2));
            approx!(t.exit_price, price);
            approx!(t.pnl, pnl);
            assert_eq!(sim.intrabar.ambiguous, 1);
        }
    }
}

/// The excursions only cover the prices reached while the trade was open.
#[test]
fn excursions_end_with_the_trade() {
    let stops = EngineConfig { stop_loss: Some(0.05), take_profit: Some(0.10), ..free() };
    let enter = [(100., 100., 100., 100.), (100., 104., 98., 101.)];
    // Exit signals, bar 2, then the reason and the excursions of the trade.
    let cases = [
        (vec![1], (107., 130., 60., 100.), "Signal", -0.02, 0.07),
        (vec![], (90., 120., 80., 100.), "Stop-Loss", -0.10, 0.04),
        (vec![], (115., 120., 80., 100.), "Take-Profit", -0.02, 0.15),
        (vec![], (101., 106., 80., 90.), "Stop-Loss", -0.05, 0.06),
        (vec![], (101., 120., 97., 110.), "Take-Profit", -0.03, 0.10),
        (vec![], (101., 120., 80., 100.), "Stop-Loss", -0.05, 0.10),
    ];
    for (exits, bar, reason, mae, mfe) in cases {
        let df = frame(&[enter[0], enter[1], bar, (100., 200., 10., 100.)]);
        for events in [false, true] {
            let t = &long(&df, &[0], &exits, &stops, events).trades[0];
            assert_eq!((t.exit_reason, t.exit_index), (reason, 2));
            approx!(t.mae, mae);
            approx!(t.mfe, mfe);
        }
    }
}

#[test]
fn a_scale_out_of_the_whole_trade_ends_its_excursions() {
    let cfg = EngineConfig { scale_out_trigger: Some(0.05), scale_out_fraction: 1.0, ..free() };
    let df =
        frame(&[(100., 100., 100., 100.), (100., 101., 98., 100.), (100., 120., 99., 110.), (110., 150., 50., 100.)]);
    let t = &long(&df, &[0], &[], &cfg, true).trades[0];
    assert_eq!((t.exit_reason, t.exit_index), ("TP1", 2));
    approx!(t.mae, -0.02);
    approx!(t.mfe, 0.05);
}

#[test]
fn atr_slippage_does_not_read_the_execution_bar() {
    let cfg = EngineConfig { slippage_mode: SlippageMode::Atr, slippage_atr: 0.1, atr_period: 5, ..free() };
    let df = make_ohlcv(60, 4);
    let before = long(&df, &[30], &[40], &cfg, false).trades[0].clone();
    let mut wild = df;
    for i in [31, 41] {
        (wild.high[i], wild.low[i]) = (wild.high[i] * 1.5, wild.low[i] * 0.5);
    }
    let after = long(&wild, &[30], &[], &cfg, false).trades[0].clone();
    assert_eq!(before.entry_price, after.entry_price);
    // The exit reads the bar before it, not its own.
    let atr = backaxis_engine::indicators::atr(&wild.high, &wild.low, &wild.close, 5);
    let after = long(&wild, &[30], &[40], &cfg, false).trades[0].clone();
    approx!(after.exit_price, wild.open[41] - 0.1 * atr[40]);
}

#[test]
fn a_missing_open_only_affects_its_own_order() {
    let mut df = make_ohlcv(60, 5);
    // The buys of bars 11 and 41 and the sale of bar 31 have no price.
    for i in [11, 31, 41] {
        df.open[i] = f64::NAN;
    }
    let cfg = EngineConfig { commission: 0.001, ..free() };
    for events in [false, true] {
        let sim = long(&df, &[10, 20, 40, 50], &[15, 30, 45, 55], &cfg, events);
        let bars: Vec<_> = sim.trades.iter().map(|t| (t.entry_index, t.exit_index)).collect();
        assert_eq!(bars, [(21, 32), (51, 56)]);
        assert!(sim.trades.iter().all(|t| t.pnl.is_finite()) && sim.equity.iter().all(|e| e.is_finite()));
    }
}

#[test]
fn test_engines_reconcile_on_the_golden_round_trip() {
    let cfg = EngineConfig { commission: 0.001, slippage: 0.002, ..EngineConfig::default() };
    let [fast, events] = [false, true].map(|e| long(&frame(&ROUND_TRIP), &[0], &[2], &cfg, e));
    for (a, b) in fast.equity.iter().zip(&events.equity) {
        approx!(*a, *b, 1e-12);
    }
    approx!(fast.trades[0].pnl, events.trades[0].pnl, 1e-12);
}

// -------------------------------------------------------------------------------- intrabar

#[test]
fn test_intrabar_conservative_assumes_stop_first() {
    for events in [false, true] {
        let sim = touch_both(Policy::Conservative, None, events);
        assert_eq!(sim.trades[0].exit_reason, "Stop-Loss");
        assert_eq!((sim.intrabar.ambiguous, sim.intrabar.stop_first), (1, 1));
    }
}

#[test]
fn test_intrabar_optimistic_assumes_target_first() {
    for events in [false, true] {
        let sim = touch_both(Policy::Optimistic, None, events);
        assert_eq!(sim.trades[0].exit_reason, "Take-Profit");
        assert_eq!(sim.intrabar.to_json(None)["target_first"], 1);
    }
}

/// Hourly bars given as (high, low).
fn hourly(day: i64, path: &[(f64, f64)]) -> SubBarResolver {
    let mut df = Frame::default();
    for (i, (h, l)) in path.iter().enumerate() {
        df.push(day + i as i64 * HOUR, [*l, *h, *l, *l, 1.0]);
    }
    SubBarResolver::new(&df, DAY)
}

#[test]
fn test_intrabar_sub_timeframe_resolves_real_order() {
    let day = ambiguous().ts[2];
    let target_first = hourly(day, &[(101., 99.), (106., 100.), (103., 97.), (100., 94.)]);
    let stop_first = hourly(day, &[(101., 94.), (106., 100.)]);
    for events in [false, true] {
        let sim = touch_both(Policy::SubTimeframe, Some(&target_first), events);
        assert_eq!(sim.trades[0].exit_reason, "Take-Profit");
        let ib = sim.intrabar.to_json(Some("1h"));
        assert_eq!((&ib["resolved"], &ib["unresolved"], &ib["sub_timeframe"]), (&json!(1), &json!(0), &json!("1h")));
        assert_eq!(touch_both(Policy::SubTimeframe, Some(&stop_first), events).trades[0].exit_reason, "Stop-Loss");
    }
}

#[test]
fn test_intrabar_sub_timeframe_falls_back_to_conservative() {
    let other_day = hourly(ts("2023-01-01"), &[(101., 99.), (102., 98.)]);
    for events in [false, true] {
        for resolver in [Some(&other_day), None] {
            let sim = touch_both(Policy::SubTimeframe, resolver, events);
            assert_eq!(sim.trades[0].exit_reason, "Stop-Loss");
            assert_eq!((sim.intrabar.unresolved, sim.intrabar.resolved), (1, 0));
        }
    }
}

#[test]
fn test_backtest_reports_intrabar_assumption() {
    let run = |policy: &str| {
        let req = json!({"symbol": "SPY", "start": "2016-01-01", "end": "2019-12-31", "stop_loss_pct": 1,
                         "take_profit_pct": 1, "intrabar_policy": policy});
        run_backtest(&TableHost::market(), &BacktestRequest::parse(&req).unwrap()).unwrap()
    };
    let res = run("optimistic");
    assert_eq!(res["intrabar"]["policy"], "optimistic");
    assert!(res["log"].as_array().unwrap().iter().any(|e| e["msg"].as_str().unwrap().contains("ambiguous")));
    assert_eq!(res["request"]["intrabar_policy"], "optimistic");
    assert_eq!(res["notes"], json!(["survivorship_bias"]));
    assert_eq!(res["data_status"]["offline"], false);
    let ib = &run("sub_timeframe")["intrabar"];
    assert_eq!((&ib["policy"], &ib["sub_timeframe"]), (&json!("sub_timeframe"), &json!("1h")));
    let n = |k: &str| ib[k].as_i64().unwrap();
    assert_eq!(n("resolved") + n("unresolved"), n("ambiguous_bars"));
}

// ----------------------------------------------------------------------------- event engine

#[test]
fn test_event_engine_matches_vectorized_engine() {
    let base = EngineConfig::default();
    let configs = [
        base.clone(),
        EngineConfig { stop_loss: Some(0.04), take_profit: Some(0.08), ..base.clone() },
        EngineConfig { commission: 0.002, slippage: 0.001, position_size: 0.6, stop_loss: Some(0.03), ..base },
    ];
    for seed in [1, 2, 3] {
        let df = make_ohlcv(700, seed);
        for s in STRATEGIES.iter().filter(|s| !s.needs_benchmark) {
            let sig = s.run(&df, &Params::new(), &StrategyCtx::default()).unwrap();
            let set = SignalSet { entries: &sig.entries, exits: &sig.exits, short_entries: None, short_exits: None };
            for cfg in &configs {
                let (a, b) = (simulate(&df, set, cfg, false, None), simulate(&df, set, cfg, true, None));
                assert_eq!(a.trades.len(), b.trades.len(), "{}", s.id);
                for (x, y) in a.equity.iter().zip(&b.equity) {
                    approx!(*x, *y);
                }
                for (x, y) in a.trades.iter().zip(&b.trades) {
                    approx!(x.mae, y.mae);
                    approx!(x.mfe, y.mfe);
                }
            }
        }
    }
}

#[test]
fn test_short_trade_profits_when_price_falls_and_pays_adverse_costs() {
    let df = frame(&[(100., 100., 100., 100.), (100., 101., 99., 100.), (90., 91., 89., 90.), (80., 81., 79., 80.)]);
    let cfg = EngineConfig { direction: Direction::Short, commission: 0.001, spread: 0.002, ..free() };
    let res = short(&df, &[0], &[1], &cfg);
    let t = &res.trades[0];
    assert_eq!(t.direction, -1);
    approx!(t.entry_price, 100.0 * 0.999); // sells at the bid, half a spread below
    approx!(t.exit_price, 90.0 * 1.001);
    assert!(t.pnl > 0.0);
    approx!(t.pnl, t.shares * (t.entry_price - t.exit_price) - t.entry_fee - t.exit_fee);
    approx!(res.equity[3], 10_000.0 + t.pnl);
}

#[test]
fn test_borrow_cost_accrues_on_short_positions() {
    let df = frame(&[(100., 100., 100., 100.); 40]);
    let cfg = EngineConfig { direction: Direction::Short, borrow_rate: 0.365, ..free() };
    let t = &short(&df, &[0], &[30], &cfg).trades[0];
    approx!(t.financing, t.shares * 100.0 * 0.365 * 30.0 / 365.25, 0.05); // about 30 daily accruals
    approx!(t.pnl, -t.financing);
}

#[test]
fn test_limit_order_fills_only_when_touched_and_pays_maker_fee() {
    let df = frame(&[(100., 100., 100., 100.), (100., 101., 99.5, 100.), (99., 99., 97., 98.), (98., 99., 97., 98.)]);
    let cfg = EngineConfig {
        order_type: OrderType::Limit,
        order_offset: 0.02,
        order_valid_bars: 3,
        commission: 0.002,
        commission_maker: Some(0.0005),
        ..free()
    };
    let t = &long(&df, &[0], &[], &cfg, false).trades[0];
    assert_eq!(t.entry_index, 2); // the low of bar 1 (99.5) stays above the limit (98)
    approx!(t.entry_price, 98.0);
    approx!(t.entry_fee, t.shares * 98.0 * 0.0005);
}

#[test]
fn test_stop_entry_triggers_on_breakout_and_expires_otherwise() {
    let df =
        frame(&[(100., 100., 100., 100.), (100., 101., 99., 100.), (100., 106., 99., 105.), (105., 106., 104., 105.)]);
    let cfg = EngineConfig { order_type: OrderType::Stop, order_offset: 0.05, order_valid_bars: 2, ..free() };
    let t = &long(&df, &[0], &[], &cfg, false).trades[0];
    assert_eq!(t.entry_index, 2);
    approx!(t.entry_price, 105.0);
    assert!(long(&df, &[0], &[], &EngineConfig { order_valid_bars: 1, ..cfg }, false).trades.is_empty());
}

#[test]
fn test_trailing_stop_uses_only_previous_bars() {
    let df = frame(&[
        (100., 100., 100., 100.),
        (100., 100., 100., 100.),
        (100., 120., 99., 118.),
        (118., 119., 105., 106.),
        (106., 107., 105., 106.),
    ]);
    // The high of bar 2 (120) sets the trail at 108 for bar 3, not for bar 2 itself.
    let t = &long(&df, &[0], &[], &EngineConfig { trailing_stop: Some(0.10), ..free() }, false).trades[0];
    assert_eq!((t.exit_reason, t.exit_index), ("Trailing stop", 3));
    approx!(t.exit_price, 108.0);
}

#[test]
fn test_breakeven_moves_stop_to_entry_plus_costs() {
    let df = frame(&[
        (100., 100., 100., 100.),
        (100., 100., 100., 100.),
        (100., 106., 100., 105.),
        (105., 105., 99., 100.),
        (100., 100., 100., 100.),
    ]);
    let cfg = EngineConfig { stop_loss: Some(0.05), breakeven_trigger: Some(0.05), commission: 0.001, ..free() };
    let t = &long(&df, &[0], &[], &cfg, false).trades[0];
    assert_eq!((t.exit_reason, t.exit_index), ("Break-even", 3));
    approx!(t.exit_price, 100.0 * 1.002);
}

#[test]
fn test_scale_out_then_target() {
    let df = frame(&[
        (100., 100., 100., 100.),
        (100., 100., 100., 100.),
        (100., 106., 100., 105.),
        (105., 111., 104., 110.),
        (110., 110., 110., 110.),
    ]);
    let cfg = EngineConfig { scale_out_trigger: Some(0.05), take_profit: Some(0.10), ..free() };
    let t = &long(&df, &[0], &[], &cfg, false).trades[0];
    assert_eq!((t.partial_exits, t.exit_reason), (1, "Take-Profit"));
    approx!(t.exit_price, (105.0 + 110.0) / 2.0); // half at each target
    approx!(t.pnl, t.shares * 0.5 * 5.0 + t.shares * 0.5 * 10.0);
}

#[test]
fn test_time_stop_exits_stalled_trades() {
    let df = frame(&[(100., 100.5, 99.5, 100.); 12]);
    let cfg = EngineConfig { time_stop_bars: Some(5), time_stop_min_return: 0.01, ..free() };
    let t = &long(&df, &[0], &[], &cfg, false).trades[0];
    assert_eq!((t.exit_reason, t.bars_held), ("Time stop", 6));
}

#[test]
fn test_pyramiding_respects_max_entries() {
    let all: Vec<usize> = (0..200).collect();
    let cfg = EngineConfig { max_entries: 3, position_size: 0.3, ..free() };
    let res = long(&make_ohlcv(200, 7), &all, &[150], &cfg, false);
    assert_eq!(res.trades.iter().filter(|t| t.entry_index < 150).count(), 3);
}

#[test]
fn test_risk_sizing_loses_risk_fraction_at_stop() {
    let df = frame(&[(100., 100., 100., 100.), (100., 100., 100., 100.), (100., 100., 94., 95.), (95., 95., 95., 95.)]);
    let cfg = EngineConfig { sizing: Sizing::Risk, stop_loss: Some(0.05), max_leverage: 10.0, ..free() };
    let t = &long(&df, &[0], &[], &cfg, false).trades[0];
    assert_eq!(t.exit_reason, "Stop-Loss");
    approx!(t.pnl, -100.0, 1e-6); // 1 % of 10 000
    approx!(t.r_multiple.unwrap(), -1.0);
}

#[test]
fn test_min_commission_and_cooldown_after_stop() {
    let mut rows = vec![(100., 100., 100., 100.), (100., 100., 100., 100.), (100., 100., 94., 95.)];
    rows.extend([(95., 96., 94., 95.); 6]);
    let cfg = EngineConfig { stop_loss: Some(0.05), cooldown_bars: 4, min_commission: 25.0, ..free() };
    let res = long(&frame(&rows), &(0..9).collect::<Vec<_>>(), &[], &cfg, false);
    approx!(res.trades[0].entry_fee, 25.0);
    assert!(res.trades[1].signal_index >= res.trades[0].exit_index + 4);
}

#[test]
fn test_trend_filter_blocks_counter_trend_entries() {
    let falling = (0..300).map(|i| 200.0 - f64::from(i) * 0.5);
    let df = frame(&falling.map(|c| (c, c + 0.2, c - 0.2, c)).collect::<Vec<_>>());
    let cfg = EngineConfig { trend_filter_ema: Some(50), ..free() };
    assert!(long(&df, &(0..300).collect::<Vec<_>>(), &[], &cfg, false).trades.is_empty());
}

#[test]
fn test_loss_streak_circuit_breaker_pauses_trading() {
    let rows = [(100., 100., 100., 100.), (100., 100., 94., 95.)].repeat(12);
    let cfg = EngineConfig { stop_loss: Some(0.05), max_consecutive_losses: Some(3), loss_pause_bars: 6, ..free() };
    let res = long(&frame(&rows), &(0..24).collect::<Vec<_>>(), &[], &cfg, false);
    let streak = res.events.iter().find(|e| e["kind"] == "loss_streak").expect("the breaker trips");
    let at = streak["index"].as_u64().unwrap() as usize;
    assert!(res.trades.iter().all(|t| !(at + 1..at + 6).contains(&t.signal_index)));
}

#[test]
fn test_advanced_engine_has_no_lookahead() {
    let (df, k) = (make_ohlcv(600, 4), 350);
    let tampered = tamper(&df, k);
    let cfg = EngineConfig {
        direction: Direction::Both,
        stop_atr: Some(2.0),
        trailing_atr: Some(3.0),
        breakeven_trigger_r: Some(1.0),
        scale_out_trigger_r: Some(1.5),
        sizing: Sizing::Risk,
        max_leverage: 3.0,
        trend_filter_ema: Some(50),
        spread: 0.001,
        borrow_rate: 0.05,
        max_dd_limit: Some(0.15),
        dd_action: DdAction::Reduce,
        max_consecutive_losses: Some(4),
        time_stop_bars: Some(40),
        ..EngineConfig::default()
    };
    for s in STRATEGIES.iter().filter(|s| !s.needs_benchmark) {
        let (a, b) = (core(&df, s, json!({}), &cfg).sim, core(&tampered, s, json!({}), &cfg).sim);
        assert_eq!(a.equity[..k], b.equity[..k], "{}", s.id);
        assert_eq!(closed_before(&a, k), closed_before(&b, k), "{}", s.id);
    }
}

#[test]
fn test_session_filter_follows_exchange_clock_across_dst() {
    let mut df = Frame::default();
    for week in ["2024-01-08", "2024-07-08"] {
        (0..5 * 24).for_each(|h| df.push(ts(week) + h * HOUR, [100.0, 101.0, 99.0, 100.0, 1.0]));
    }
    let tz = "America/New_York".parse().unwrap();
    let cfg = EngineConfig { hour_start: Some(10), hour_end: Some(11), session_tz: Some(tz), ..free() };
    let all: Vec<usize> = (0..df.len()).collect();
    let sim = long(&df, &all, &all, &cfg, false);
    let hours = |f: &dyn Fn(i64) -> u32| {
        let mut out: Vec<u32> = sim.trades.iter().map(|t| f(t.entry_time)).collect();
        out.sort_unstable();
        out.dedup();
        out
    };
    assert_eq!(hours(&|t| local_clock(t, tz).1), [10]);
    assert_eq!(hours(&|t| hour(t)), [14, 15]); // 15:00 UTC in winter, 14:00 in summer
}
