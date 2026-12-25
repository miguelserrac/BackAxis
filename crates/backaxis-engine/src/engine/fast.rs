//! Trade-by-trade simulator of the classic model: long only, one position, market orders.
//!
//! Signals are evaluated at the close of bar `t` and executed at the open of `t + 1`. Stops and
//! targets are checked from the entry bar on; gaps through a level fill at the open.

use super::intrabar::{Bar, Touch};
use super::{active, benchmark, pmax, pmin, EngineConfig, IntrabarStats, Simulation, SubBarResolver, Trade};
use crate::frame::Frame;
use crate::window::ffill;

pub fn simulate(
    df: &Frame,
    entries: &[bool],
    exits: &[bool],
    cfg: &EngineConfig,
    resolver: Option<&SubBarResolver>,
) -> Simulation {
    let n = df.len();
    let mut stats = IntrabarStats::new(cfg.intrabar_policy);
    if n == 0 {
        return Simulation { intrabar: stats, ..Simulation::default() };
    }
    let (o, h, l, c) = (&df.open, &df.high, &df.low, &df.close);
    let (comm, slip) = (cfg.commission, cfg.slippage);
    let size = cfg.position_size.clamp(0.0, 1.0);
    let sl = active(cfg.stop_loss).filter(|x| *x > 0.0);
    let tp = active(cfg.take_profit).filter(|x| *x > 0.0);

    let mut cash = cfg.initial_capital;
    let mut position = vec![0.0; n];
    let mut cash_events = vec![f64::NAN; n];
    let mut trades: Vec<Trade> = Vec::new();
    let mut next_signal = 0;

    // A signal on the last close has no bar to execute on.
    while let Some(sig) = (next_signal..n - 1).find(|i| entries[*i]) {
        let ei = sig + 1;
        let raw_entry = o[ei];
        if raw_entry.is_nan() {
            next_signal = ei; // no price to buy at: the order is dropped
            continue;
        }
        let fill_entry = raw_entry * (1.0 + slip);
        let budget = cash * size;
        if budget <= 0.0 || fill_entry <= 0.0 {
            break;
        }
        let shares = budget / (fill_entry * (1.0 + comm));
        let entry_fee = shares * fill_entry * comm;
        let cost = shares * fill_entry + entry_fee;
        cash -= cost;
        let cash_after_entry = cash;

        // First open with a price after the first exit signal; `n` holds to the end.
        let signal_exit = (ei..n).find(|i| exits[*i]).and_then(|i| (i + 1..n).find(|b| !o[*b].is_nan())).unwrap_or(n);

        let sl_px = sl.map_or(f64::NEG_INFINITY, |s| raw_entry * (1.0 - s));
        let tp_px = tp.map_or(f64::INFINITY, |t| raw_entry * (1.0 + t));
        let mut exit = None;
        if sl.is_some() || tp.is_some() {
            if let Some(b) = (ei..signal_exit).find(|b| l[*b] <= sl_px || h[*b] >= tp_px) {
                let open = o[b];
                let (stop, target) = ((sl_px, "Stop-Loss", false), (tp_px, "Take-Profit", false));
                exit = Some(if b > ei && open <= sl_px {
                    (b, (open, "Stop-Loss", true))
                } else if b > ei && open >= tp_px {
                    (b, (open, "Take-Profit", true))
                } else if l[b] <= sl_px && h[b] >= tp_px {
                    match stats.decide(resolver, Bar::at(&df.ts, b), sl_px, tp_px, true) {
                        Touch::Stop => (b, stop),
                        Touch::Target => (b, target),
                    }
                } else if l[b] <= sl_px {
                    (b, stop)
                } else {
                    (b, target)
                });
            }
        }
        let (exit_bar, (exit_raw, reason, at_open)) = exit.unwrap_or(if signal_exit < n {
            (signal_exit, (o[signal_exit], "Signal", true))
        } else {
            (n - 1, (c[n - 1], "End of data", false))
        });

        let fill_exit = exit_raw * (1.0 - slip);
        let proceeds = shares * fill_exit;
        let exit_fee = proceeds * comm;
        cash += proceeds - exit_fee;
        let pnl = (proceeds - exit_fee) - cost;

        // Prices reached while the trade was open: the exit bar only counts up to its levels, and
        // not at all, except for its open, when the trade leaves there.
        let mut lowest = l[ei..exit_bar].iter().fold(pmin(raw_entry, exit_raw), |a, x| pmin(a, *x));
        let mut highest = h[ei..exit_bar].iter().fold(pmax(raw_entry, exit_raw), |a, x| pmax(a, *x));
        if !at_open {
            lowest = pmin(lowest, pmax(l[exit_bar], sl_px));
            highest = pmax(highest, pmin(h[exit_bar], tp_px));
        }
        position[ei..exit_bar].fill(shares);
        cash_events[ei] = cash_after_entry;
        cash_events[exit_bar] = cash;

        trades.push(Trade {
            id: trades.len() + 1,
            entry_index: ei,
            exit_index: exit_bar,
            signal_index: sig,
            entry_time: df.ts[ei],
            exit_time: df.ts[exit_bar],
            entry_price: fill_entry,
            exit_price: fill_exit,
            shares,
            entry_fee,
            exit_fee,
            pnl,
            return_pct: if cost != 0.0 { pnl / cost } else { 0.0 },
            bars_held: exit_bar - ei,
            exit_reason: reason,
            direction: 1,
            mae: lowest / raw_entry - 1.0,
            mfe: highest / raw_entry - 1.0,
            r_multiple: sl.map(|s| raw_entry * s).filter(|r| *r != 0.0).map(|r| pnl / (r * shares)),
            financing: 0.0,
            partial_exits: 0,
            initial_stop: sl.map(|s| raw_entry * (1.0 - s)),
            initial_target: tp.map(|t| raw_entry * (1.0 + t)),
            equity_at_entry: cash_after_entry + shares * fill_entry + entry_fee,
        });
        if reason == "End of data" {
            break;
        }
        next_signal = exit_bar;
    }

    if cash_events[0].is_nan() {
        cash_events[0] = cfg.initial_capital;
    }
    ffill(&mut cash_events);
    let equity = (0..n).map(|i| cash_events[i] + position[i] * c[i]).collect();
    Simulation { equity, position, trades, benchmark: benchmark(df, cfg), events: vec![], intrabar: stats }
}
