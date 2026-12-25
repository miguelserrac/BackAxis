//! Backtesting engine.
//!
//! [`simulate`] uses the trade-by-trade path for the classic long-only model and the
//! bar-by-bar simulator when any advanced feature is enabled. Both give the same trades for the
//! classic model; the first one is faster in optimizations.

pub mod config;
pub mod events;
pub mod fast;
pub mod intrabar;

pub use config::{DdAction, Direction, EngineConfig, OrderType, Sizing};
pub use intrabar::{IntrabarStats, Policy, SubBarResolver};

use serde_json::{json, Map, Value};

use crate::frame::Frame;
use crate::num::opt_num;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Trade {
    pub id: usize,
    pub entry_index: usize,
    pub exit_index: usize,
    pub signal_index: usize,
    pub entry_time: i64,
    pub exit_time: i64,
    pub entry_price: f64,
    pub exit_price: f64,
    pub shares: f64,
    pub entry_fee: f64,
    pub exit_fee: f64,
    pub pnl: f64,
    pub return_pct: f64,
    pub bars_held: usize,
    pub exit_reason: &'static str,
    /// +1 long, -1 short.
    pub direction: i8,
    /// Maximum adverse / favourable excursion while the trade was open, as a fraction of the entry.
    /// The bar where a stop or a target closes the trade counts up to those levels, and a bar where
    /// it leaves at the open, only with that price.
    pub mae: f64,
    pub mfe: f64,
    pub r_multiple: Option<f64>,
    pub financing: f64,
    pub partial_exits: usize,
    pub initial_stop: Option<f64>,
    pub initial_target: Option<f64>,
    pub equity_at_entry: f64,
}

impl Trade {
    pub fn commission(&self) -> f64 {
        self.entry_fee + self.exit_fee
    }

    pub fn to_json(&self) -> Value {
        json!({
            "id": self.id,
            "entry_time": self.entry_time,
            "exit_time": self.exit_time,
            "entry_price": self.entry_price,
            "exit_price": self.exit_price,
            "shares": self.shares,
            "commission": self.commission(),
            "pnl": self.pnl,
            "return_pct": self.return_pct * 100.0,
            "bars_held": self.bars_held,
            "duration_s": self.exit_time - self.entry_time,
            "exit_reason": self.exit_reason,
            "direction": self.direction,
            "mae_pct": self.mae * 100.0,
            "mfe_pct": self.mfe * 100.0,
            "r_multiple": opt_num(self.r_multiple),
            "financing": self.financing,
            "partial_exits": self.partial_exits,
            "initial_stop": opt_num(self.initial_stop),
            "initial_target": opt_num(self.initial_target),
            "equity_at_entry": self.equity_at_entry,
        })
    }
}

/// Outcome of a simulation; every series has one value per bar.
#[derive(Debug, Clone, Default)]
pub struct Simulation {
    pub equity: Vec<f64>,
    /// Signed shares held at each close.
    pub position: Vec<f64>,
    pub trades: Vec<Trade>,
    pub benchmark: Vec<f64>,
    pub events: Vec<Map<String, Value>>,
    pub intrabar: IntrabarStats,
}

/// Signals of one run. Short signals are `None` when shorts are not traded.
#[derive(Clone, Copy)]
pub struct SignalSet<'a> {
    pub entries: &'a [bool],
    pub exits: &'a [bool],
    pub short_entries: Option<&'a [bool]>,
    pub short_exits: Option<&'a [bool]>,
}

pub fn simulate(
    df: &Frame,
    signals: SignalSet<'_>,
    cfg: &EngineConfig,
    force_events: bool,
    resolver: Option<&SubBarResolver>,
) -> Simulation {
    if force_events || cfg.needs_event_engine() {
        events::simulate(df, signals, cfg, resolver)
    } else {
        fast::simulate(df, signals.entries, signals.exits, cfg, resolver)
    }
}

/// `min(a, b)` with Python's rule for NaN: `a` unless `b < a`.
pub(crate) fn pmin(a: f64, b: f64) -> f64 {
    if b < a {
        b
    } else {
        a
    }
}

/// `max(a, b)` with Python's rule for NaN: `a` unless `b > a`.
pub(crate) fn pmax(a: f64, b: f64) -> f64 {
    if b > a {
        b
    } else {
        a
    }
}

/// An option that is set and not zero.
pub(crate) fn active(x: Option<f64>) -> Option<f64> {
    x.filter(|v| *v != 0.0)
}

fn benchmark(df: &Frame, cfg: &EngineConfig) -> Vec<f64> {
    df.close.iter().map(|c| cfg.initial_capital * c / df.close[0]).collect()
}
