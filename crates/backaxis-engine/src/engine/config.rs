//! Engine configuration. Every field defaults to the classic long-only behaviour. Rates and
//! distances are fractions (0.01 = 1 %).

use chrono_tz::Tz;
use serde::{Deserialize, Serialize};

use super::intrabar::Policy;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Direction {
    #[default]
    Long,
    Short,
    Both,
}

impl Direction {
    pub fn long(self) -> bool {
        self != Direction::Short
    }

    pub fn short(self) -> bool {
        self != Direction::Long
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum OrderType {
    #[default]
    Market,
    Limit,
    Stop,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Sizing {
    #[default]
    Percent,
    Risk,
    Fixed,
    VolTarget,
    Kelly,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SlippageMode {
    #[default]
    Fixed,
    Atr,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DdAction {
    #[default]
    Pause,
    Reduce,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct EngineConfig {
    pub initial_capital: f64,
    /// Taker commission.
    pub commission: f64,
    /// Fraction of the price per fill.
    pub slippage: f64,
    /// Fraction of the equity per entry (percent sizing).
    pub position_size: f64,
    pub stop_loss: Option<f64>,
    pub take_profit: Option<f64>,
    pub intrabar_policy: Policy,

    pub direction: Direction,
    pub order_type: OrderType,
    /// Distance from the signal close for limit / stop orders.
    pub order_offset: f64,
    /// Bars a limit / stop order stays working.
    pub order_valid_bars: i64,

    /// Limit fills; defaults to the taker rate.
    pub commission_maker: Option<f64>,
    pub min_commission: f64,
    /// Full bid/ask spread; half is paid on each fill.
    pub spread: f64,
    pub slippage_mode: SlippageMode,
    pub slippage_atr: f64,
    /// Annual borrow cost on short notional.
    pub borrow_rate: f64,
    /// Annual funding: longs pay, shorts receive.
    pub funding_rate: f64,

    pub sizing: Sizing,
    pub risk_per_trade: f64,
    pub fixed_amount: f64,
    pub vol_target: f64,
    pub vol_lookback: usize,
    pub kelly_fraction: f64,
    pub kelly_cap: f64,
    /// Gross exposure cap as a multiple of the equity.
    pub max_leverage: f64,
    pub periods_per_year: f64,

    pub stop_atr: Option<f64>,
    pub trailing_stop: Option<f64>,
    pub trailing_atr: Option<f64>,
    pub breakeven_trigger: Option<f64>,
    pub breakeven_trigger_r: Option<f64>,
    /// The break-even level covers the round-trip commissions.
    pub breakeven_with_costs: bool,
    pub scale_out_trigger: Option<f64>,
    pub scale_out_trigger_r: Option<f64>,
    pub scale_out_fraction: f64,
    pub time_stop_bars: Option<i64>,
    pub time_stop_min_return: f64,
    /// Simultaneous entries in the same direction.
    pub max_entries: usize,
    pub atr_period: usize,

    pub trend_filter_ema: Option<usize>,
    pub adx_min: Option<f64>,
    pub adx_period: usize,
    pub atr_pct_min: Option<f64>,
    pub atr_pct_max: Option<f64>,
    /// Weekdays allowed for the execution bar (0 = Monday).
    pub weekdays: Option<Vec<u32>>,
    /// Hours allowed for the execution bar, `[start, end)`.
    pub hour_start: Option<u32>,
    pub hour_end: Option<u32>,
    /// Clock of the weekday / hour filters (UTC when not set).
    pub session_tz: Option<Tz>,
    /// Bars without new entries after a stop-loss.
    pub cooldown_bars: i64,

    pub daily_loss_limit: Option<f64>,
    pub max_dd_limit: Option<f64>,
    pub dd_action: DdAction,
    pub dd_pause_bars: i64,
    pub max_consecutive_losses: Option<i64>,
    pub loss_pause_bars: i64,
}

impl Default for EngineConfig {
    fn default() -> Self {
        EngineConfig {
            initial_capital: 10_000.0,
            commission: 0.001,
            slippage: 0.0005,
            position_size: 1.0,
            stop_loss: None,
            take_profit: None,
            intrabar_policy: Policy::Conservative,
            direction: Direction::Long,
            order_type: OrderType::Market,
            order_offset: 0.0,
            order_valid_bars: 1,
            commission_maker: None,
            min_commission: 0.0,
            spread: 0.0,
            slippage_mode: SlippageMode::Fixed,
            slippage_atr: 0.0,
            borrow_rate: 0.0,
            funding_rate: 0.0,
            sizing: Sizing::Percent,
            risk_per_trade: 0.01,
            fixed_amount: 0.0,
            vol_target: 0.15,
            vol_lookback: 20,
            kelly_fraction: 0.5,
            kelly_cap: 0.25,
            max_leverage: 1.0,
            periods_per_year: 252.0,
            stop_atr: None,
            trailing_stop: None,
            trailing_atr: None,
            breakeven_trigger: None,
            breakeven_trigger_r: None,
            breakeven_with_costs: true,
            scale_out_trigger: None,
            scale_out_trigger_r: None,
            scale_out_fraction: 0.5,
            time_stop_bars: None,
            time_stop_min_return: 0.0,
            max_entries: 1,
            atr_period: 14,
            trend_filter_ema: None,
            adx_min: None,
            adx_period: 14,
            atr_pct_min: None,
            atr_pct_max: None,
            weekdays: None,
            hour_start: None,
            hour_end: None,
            session_tz: None,
            cooldown_bars: 0,
            daily_loss_limit: None,
            max_dd_limit: None,
            dd_action: DdAction::Pause,
            dd_pause_bars: 20,
            max_consecutive_losses: None,
            loss_pause_bars: 10,
        }
    }
}

impl EngineConfig {
    /// Commission, spread and slippage multiplied by `k`. Borrow and funding stay the same.
    pub fn with_costs(&self, k: f64) -> Self {
        EngineConfig {
            commission: self.commission * k,
            commission_maker: self.commission_maker.map(|c| c * k),
            min_commission: self.min_commission * k,
            spread: self.spread * k,
            slippage: self.slippage * k,
            slippage_atr: self.slippage_atr * k,
            ..self.clone()
        }
    }

    /// Whether orders pay no commission, spread or slippage.
    pub fn is_free(&self) -> bool {
        let slippage = if self.slippage_mode == SlippageMode::Atr { self.slippage_atr } else { self.slippage };
        [self.commission, self.maker(), self.min_commission, self.spread, slippage].iter().all(|c| *c == 0.0)
    }

    pub fn maker(&self) -> f64 {
        self.commission_maker.unwrap_or(self.commission)
    }

    /// True when any feature beyond the classic long-only model is enabled.
    pub fn needs_event_engine(&self) -> bool {
        let on = |x: Option<f64>| x.is_some_and(|v| v != 0.0);
        self.direction != Direction::Long
            || self.order_type != OrderType::Market
            || self.min_commission > 0.0
            || self.spread > 0.0
            || self.slippage_mode != SlippageMode::Fixed
            || self.borrow_rate != 0.0
            || self.funding_rate != 0.0
            || self.sizing != Sizing::Percent
            || self.max_leverage != 1.0
            || on(self.stop_atr)
            || on(self.trailing_stop)
            || on(self.trailing_atr)
            || on(self.breakeven_trigger)
            || on(self.breakeven_trigger_r)
            || on(self.scale_out_trigger)
            || on(self.scale_out_trigger_r)
            || self.time_stop_bars.is_some_and(|b| b != 0)
            || self.max_entries > 1
            || self.trend_filter_ema.is_some_and(|n| n != 0)
            || on(self.adx_min)
            || on(self.atr_pct_min)
            || on(self.atr_pct_max)
            || self.weekdays.as_ref().is_some_and(|w| !w.is_empty())
            || self.hour_start.is_some()
            || self.hour_end.is_some()
            || self.cooldown_bars > 0
            || on(self.daily_loss_limit)
            || on(self.max_dd_limit)
            || self.max_consecutive_losses.is_some_and(|n| n != 0)
    }
}
