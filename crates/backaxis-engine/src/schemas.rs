//! Requests of the engine: declarative validation and typed access.

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};

use crate::engine::config::{DdAction, Direction, OrderType, Sizing, SlippageMode};
use crate::engine::{EngineConfig, Policy};
use crate::error::{Error, Result};
use crate::num::py_round;
use crate::validate::{
    above, at_least, between, dict, field, float, greater, list, opt, required, string, text, Bounds, Field, Model, Ty,
    NO_LIMIT,
};

const TIMEFRAMES: Ty = Ty::Literal(&["15m", "1h", "4h", "1d", "1wk"]);
const ADJUSTMENTS: Ty = Ty::Literal(&["total_return", "price_return"]);
const DIRECTIONS: Ty = Ty::Literal(&["long", "short", "both"]);

/// A request type with its validation model.
pub trait Request: DeserializeOwned {
    fn model() -> Model;

    fn parse(v: &Value) -> Result<Self> {
        let normalized = Self::model().validate(v)?;
        serde_json::from_value(Value::Object(normalized)).map_err(|e| Error::Internal(e.to_string()))
    }
}

pub fn timeframe(name: &'static str) -> Field {
    field(name, TIMEFRAMES, json!("1d"))
}

pub fn optional(name: &'static str, ty: Ty) -> Field {
    field(name, opt(ty), Value::Null)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BacktestRequest {
    pub symbol: String,
    pub timeframe: String,
    pub start: Option<String>,
    pub end: Option<String>,
    pub strategy: String,
    pub params: Map<String, Value>,
    /// Builder spec of an unsaved strategy.
    pub custom_spec: Option<Value>,
    pub initial_capital: f64,
    pub refresh: bool,
    pub label: Option<String>,

    // Costs and microstructure, in percent.
    pub commission_pct: f64,
    pub commission_maker_pct: Option<f64>,
    pub min_commission: f64,
    pub slippage_pct: f64,
    pub spread_pct: f64,
    pub slippage_mode: SlippageMode,
    pub slippage_atr: f64,
    pub borrow_rate_pct: f64,
    pub funding_rate_pct: f64,

    pub direction: Direction,
    pub order_type: OrderType,
    pub order_offset_pct: f64,
    pub order_valid_bars: i64,

    pub sizing: Sizing,
    pub position_size_pct: f64,
    pub risk_per_trade_pct: f64,
    pub fixed_amount: f64,
    pub vol_target_pct: f64,
    pub kelly_fraction: f64,
    pub kelly_cap_pct: f64,
    pub max_leverage: f64,

    pub stop_loss_pct: Option<f64>,
    pub stop_atr: Option<f64>,
    pub take_profit_pct: Option<f64>,
    pub trailing_stop_pct: Option<f64>,
    pub trailing_atr: Option<f64>,
    pub breakeven_trigger_pct: Option<f64>,
    pub breakeven_trigger_r: Option<f64>,
    pub scale_out_trigger_pct: Option<f64>,
    pub scale_out_trigger_r: Option<f64>,
    pub scale_out_fraction_pct: f64,
    pub time_stop_bars: Option<i64>,
    pub time_stop_min_return_pct: f64,
    pub max_entries: usize,
    pub atr_period: usize,

    pub trend_filter_ema: Option<usize>,
    pub adx_min: Option<f64>,
    pub atr_pct_min: Option<f64>,
    pub atr_pct_max: Option<f64>,
    pub weekdays: Option<Vec<u32>>,
    pub hour_start: Option<u32>,
    pub hour_end: Option<u32>,
    pub cooldown_bars: i64,

    pub daily_loss_limit_pct: Option<f64>,
    pub max_dd_limit_pct: Option<f64>,
    pub dd_action: DdAction,
    pub dd_pause_bars: i64,
    pub max_consecutive_losses: Option<i64>,
    pub loss_pause_bars: i64,

    pub intrabar_policy: Policy,
    pub price_adjustment: String,
    /// Clock of the weekday / hour filters: `utc` or `exchange`.
    pub session_timezone: String,

    pub annualization: String,
    pub oos_mode: String,
    pub oos_ratio: f64,
    pub oos_date: Option<String>,
    /// Reference of the rolling beta and correlation; the asset itself by default.
    pub benchmark: Option<String>,
}

fn strip(v: Value) -> std::result::Result<Value, String> {
    Ok(json!(v.as_str().unwrap_or("").trim()))
}

/// Sorted unique weekdays; none or all of them mean no filter.
fn weekdays(v: Value) -> std::result::Result<Value, String> {
    let mut days: Vec<i64> = v.as_array().into_iter().flatten().filter_map(Value::as_i64).collect();
    days.retain(|d| (0..=6).contains(d));
    days.sort_unstable();
    days.dedup();
    Ok(if matches!(days.len(), 0 | 7) { Value::Null } else { json!(days) })
}

pub fn backtest_model() -> Model {
    let pct = |name, default: f64, max: f64| field(name, Ty::Float(between(0.0, max)), json!(default));
    let maybe = |name, max: f64| optional(name, Ty::Float(between(0.0, max)));
    let positive = |name, default: f64, max: f64| field(name, Ty::Float(above(0.0, max)), json!(default));
    let count =
        |name, default: i64, min: i64, max: i64| field(name, Ty::Int(between(min as f64, max as f64)), json!(default));
    let maybe_count = |name, min: i64, max: i64| optional(name, Ty::Int(between(min as f64, max as f64)));
    let choice = |name, options, default: &str| field(name, Ty::Literal(options), json!(default));
    Model {
        name: "BacktestRequest",
        fields: vec![
            required("symbol", text(1, 64)).after(strip),
            timeframe("timeframe"),
            optional("start", string()),
            optional("end", string()),
            field("strategy", string(), json!("ma_cross")),
            field("params", dict(), json!({})),
            optional("custom_spec", dict()),
            field("initial_capital", Ty::Float(greater(0.0)), json!(10_000.0)),
            field("refresh", Ty::Bool, json!(false)),
            optional("label", string()),
            pct("commission_pct", 0.1, 10.0),
            maybe("commission_maker_pct", 10.0),
            field("min_commission", Ty::Float(at_least(0.0)), json!(0.0)),
            pct("slippage_pct", 0.05, 10.0),
            pct("spread_pct", 0.0, 10.0),
            choice("slippage_mode", &["fixed", "atr"], "fixed"),
            pct("slippage_atr", 0.0, 5.0),
            pct("borrow_rate_pct", 0.0, 100.0),
            field("funding_rate_pct", Ty::Float(between(-100.0, 100.0)), json!(0.0)),
            field("direction", DIRECTIONS, json!("long")),
            choice("order_type", &["market", "limit", "stop"], "market"),
            pct("order_offset_pct", 0.0, 20.0),
            count("order_valid_bars", 1, 1, 100),
            choice("sizing", &["percent", "risk", "fixed", "vol_target", "kelly"], "percent"),
            positive("position_size_pct", 100.0, 1000.0),
            positive("risk_per_trade_pct", 1.0, 20.0),
            field("fixed_amount", Ty::Float(at_least(0.0)), json!(1000.0)),
            positive("vol_target_pct", 15.0, 200.0),
            positive("kelly_fraction", 0.5, 1.0),
            positive("kelly_cap_pct", 25.0, 100.0),
            positive("max_leverage", 1.0, 20.0),
            maybe("stop_loss_pct", 99.0),
            maybe("stop_atr", 20.0),
            maybe("take_profit_pct", 10_000.0),
            maybe("trailing_stop_pct", 99.0),
            maybe("trailing_atr", 20.0),
            maybe("breakeven_trigger_pct", 1000.0),
            maybe("breakeven_trigger_r", 50.0),
            maybe("scale_out_trigger_pct", 1000.0),
            maybe("scale_out_trigger_r", 50.0),
            positive("scale_out_fraction_pct", 50.0, 100.0),
            maybe_count("time_stop_bars", 1, 10_000),
            field("time_stop_min_return_pct", Ty::Float(between(-100.0, 1000.0)), json!(0.0)),
            count("max_entries", 1, 1, 20),
            count("atr_period", 14, 2, 200),
            maybe_count("trend_filter_ema", 2, 1000),
            maybe("adx_min", 100.0),
            maybe("atr_pct_min", 100.0),
            maybe("atr_pct_max", 100.0),
            optional("weekdays", list(Ty::Int(Bounds::default()), 0, NO_LIMIT)).after(weekdays),
            maybe_count("hour_start", 0, 23),
            maybe_count("hour_end", 0, 24),
            count("cooldown_bars", 0, 0, 10_000),
            maybe("daily_loss_limit_pct", 100.0),
            maybe("max_dd_limit_pct", 100.0),
            choice("dd_action", &["pause", "reduce"], "pause"),
            count("dd_pause_bars", 20, 1, 10_000),
            maybe_count("max_consecutive_losses", 1, 100),
            count("loss_pause_bars", 10, 1, 10_000),
            choice("intrabar_policy", &["conservative", "optimistic", "sub_timeframe"], "conservative"),
            field("price_adjustment", ADJUSTMENTS, json!("total_return")),
            choice("session_timezone", &["utc", "exchange"], "utc"),
            choice("annualization", &["auto", "observed"], "auto"),
            choice("oos_mode", &["none", "ratio", "date"], "none"),
            field("oos_ratio", Ty::Float(open_range(0.05, 0.95)), json!(0.3)),
            optional("oos_date", string()),
            optional("benchmark", string()),
        ],
        after: None,
    }
}

fn open_range(gt: f64, lt: f64) -> Bounds {
    Bounds { gt: Some(gt), lt: Some(lt), ..Bounds::default() }
}

impl Request for BacktestRequest {
    fn model() -> Model {
        backtest_model()
    }
}

impl BacktestRequest {
    pub fn to_json(&self) -> Value {
        serde_json::to_value(self).unwrap_or(Value::Null)
    }

    pub fn engine_config(&self, periods_per_year: f64) -> EngineConfig {
        // Zero means "off" for every distance and limit.
        let on = |v: Option<f64>| v.filter(|x| *x != 0.0);
        let pct = |v: Option<f64>| on(v).map(|x| x / 100.0);
        EngineConfig {
            initial_capital: self.initial_capital,
            commission: self.commission_pct / 100.0,
            commission_maker: self.commission_maker_pct.map(|x| x / 100.0),
            min_commission: self.min_commission,
            slippage: self.slippage_pct / 100.0,
            spread: self.spread_pct / 100.0,
            slippage_mode: self.slippage_mode,
            slippage_atr: self.slippage_atr,
            borrow_rate: self.borrow_rate_pct / 100.0,
            funding_rate: self.funding_rate_pct / 100.0,
            direction: self.direction,
            order_type: self.order_type,
            order_offset: self.order_offset_pct / 100.0,
            order_valid_bars: self.order_valid_bars,
            sizing: self.sizing,
            position_size: self.position_size_pct / 100.0,
            risk_per_trade: self.risk_per_trade_pct / 100.0,
            fixed_amount: self.fixed_amount,
            vol_target: self.vol_target_pct / 100.0,
            kelly_fraction: self.kelly_fraction,
            kelly_cap: self.kelly_cap_pct / 100.0,
            max_leverage: self.max_leverage,
            periods_per_year,
            stop_loss: pct(self.stop_loss_pct),
            stop_atr: on(self.stop_atr),
            take_profit: pct(self.take_profit_pct),
            intrabar_policy: self.intrabar_policy,
            trailing_stop: pct(self.trailing_stop_pct),
            trailing_atr: on(self.trailing_atr),
            breakeven_trigger: pct(self.breakeven_trigger_pct),
            breakeven_trigger_r: on(self.breakeven_trigger_r),
            scale_out_trigger: pct(self.scale_out_trigger_pct),
            scale_out_trigger_r: on(self.scale_out_trigger_r),
            scale_out_fraction: self.scale_out_fraction_pct / 100.0,
            time_stop_bars: self.time_stop_bars,
            time_stop_min_return: self.time_stop_min_return_pct / 100.0,
            max_entries: self.max_entries,
            atr_period: self.atr_period,
            trend_filter_ema: self.trend_filter_ema,
            adx_min: on(self.adx_min),
            atr_pct_min: self.atr_pct_min.map(|x| x / 100.0),
            atr_pct_max: self.atr_pct_max.map(|x| x / 100.0),
            weekdays: self.weekdays.clone(),
            hour_start: self.hour_start,
            hour_end: self.hour_end,
            cooldown_bars: self.cooldown_bars,
            daily_loss_limit: pct(self.daily_loss_limit_pct),
            max_dd_limit: pct(self.max_dd_limit_pct),
            dd_action: self.dd_action,
            dd_pause_bars: self.dd_pause_bars,
            max_consecutive_losses: self.max_consecutive_losses,
            loss_pause_bars: self.loss_pause_bars,
            ..EngineConfig::default()
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct CompareRequest {
    pub runs: Vec<BacktestRequest>,
}

impl Request for CompareRequest {
    fn model() -> Model {
        let runs = required("runs", list(Ty::Model(backtest_model), 1, 12));
        Model { name: "CompareRequest", fields: vec![runs], after: None }
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct GridAxis {
    pub key: String,
    pub start: f64,
    pub stop: f64,
    pub step: f64,
}

fn axis_model() -> Model {
    Model {
        name: "GridAxis",
        fields: vec![
            required("key", string()),
            required("start", float()),
            required("stop", float()),
            required("step", Ty::Float(greater(0.0))),
        ],
        after: None,
    }
}

impl GridAxis {
    /// Values from `start` to `stop`, at most 500.
    pub fn values(&self) -> Vec<f64> {
        let mut out = Vec::new();
        let mut v = self.start;
        while v <= self.stop + 1e-9 && out.len() < 500 {
            out.push(py_round(v, 10));
            v += self.step;
        }
        out
    }
}

fn grid_fields() -> Vec<Field> {
    vec![
        required("base", Ty::Model(backtest_model)),
        required("x", Ty::Model(axis_model)),
        optional("y", Ty::Model(axis_model)),
        field("metric", string(), json!("sharpe")),
    ]
}

#[derive(Debug, Clone, Deserialize)]
pub struct OptimizeRequest {
    pub base: BacktestRequest,
    pub x: GridAxis,
    pub y: Option<GridAxis>,
    pub metric: String,
}

impl Request for OptimizeRequest {
    fn model() -> Model {
        Model { name: "OptimizeRequest", fields: grid_fields(), after: None }
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct WalkForwardRequest {
    pub base: BacktestRequest,
    pub x: GridAxis,
    pub y: Option<GridAxis>,
    pub metric: String,
    pub folds: usize,
    pub train_ratio: f64,
    pub mode: String,
}

impl Request for WalkForwardRequest {
    fn model() -> Model {
        let mut fields = grid_fields();
        fields.extend([
            field("folds", Ty::Int(between(2.0, 20.0)), json!(5)),
            field("train_ratio", Ty::Float(open_range(0.3, 0.95)), json!(0.7)),
            field("mode", Ty::Literal(&["rolling", "anchored"]), json!("rolling")),
        ]);
        Model { name: "WalkForwardRequest", fields, after: None }
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct MonteCarloRequest {
    pub base: BacktestRequest,
    pub iterations: usize,
    pub method: String,
    pub ruin_threshold_pct: f64,
    /// Without a seed one is drawn and reported.
    pub seed: Option<u32>,
}

impl Request for MonteCarloRequest {
    fn model() -> Model {
        let methods = Ty::Literal(&["trades_bootstrap", "trades_shuffle", "returns_bootstrap"]);
        let fields = vec![
            required("base", Ty::Model(backtest_model)),
            field("iterations", Ty::Int(between(100.0, 5000.0)), json!(1000)),
            field("method", methods, json!("trades_bootstrap")),
            field("ruin_threshold_pct", Ty::Float(above(0.0, 100.0)), json!(30.0)),
            field("seed", opt(Ty::Int(between(0.0, f64::from(i32::MAX)))), json!(42)),
        ];
        Model { name: "MonteCarloRequest", fields, after: None }
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct PortfolioRequest {
    pub symbols: Vec<String>,
    pub weights: Option<Vec<f64>>,
    pub weighting: String,
    pub rebalance: String,
    pub threshold_pct: f64,
    pub vol_lookback: usize,
    pub timeframe: String,
    pub start: Option<String>,
    pub end: Option<String>,
    pub initial_capital: f64,
    pub commission_pct: f64,
    pub slippage_pct: f64,
    pub benchmark: Option<String>,
    /// Prices are converted to this currency with historical rates; `auto` picks the most common.
    pub base_currency: String,
    /// Native currency of a symbol, when the detected one is wrong.
    pub currencies: Option<Map<String, Value>>,
    pub price_adjustment: String,
}

fn is_currency(s: &str) -> bool {
    s == "auto" || ((3..=5).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_alphabetic()))
}

fn currencies(v: Value) -> std::result::Result<Value, String> {
    let mut out = Map::new();
    for (sym, cur) in v.as_object().into_iter().flatten() {
        let c = cur.as_str().unwrap_or("").trim().to_uppercase();
        if c.is_empty() {
            continue;
        }
        if !((3..=5).contains(&c.chars().count()) && c.chars().all(char::is_alphabetic)) {
            return Err(format!("Invalid currency code '{}'", cur.as_str().unwrap_or("")));
        }
        out.insert(sym.trim().to_uppercase(), json!(c));
    }
    Ok(if out.is_empty() { Value::Null } else { Value::Object(out) })
}

impl Request for PortfolioRequest {
    fn model() -> Model {
        let costs = |name, default: f64| field(name, Ty::Float(between(0.0, 10.0)), json!(default));
        let rebalance = Ty::Literal(&["none", "monthly", "quarterly", "annual", "threshold"]);
        let currency = Ty::Pattern("^(auto|[A-Za-z]{3,5})$", is_currency);
        let fields = vec![
            required("symbols", list(string(), 1, 25)),
            optional("weights", list(float(), 0, NO_LIMIT)),
            field("weighting", Ty::Literal(&["manual", "equal", "inverse_vol"]), json!("equal")),
            field("rebalance", rebalance, json!("monthly")),
            field("threshold_pct", Ty::Float(above(0.0, 50.0)), json!(5.0)),
            field("vol_lookback", Ty::Int(between(10.0, 500.0)), json!(60)),
            timeframe("timeframe"),
            optional("start", string()),
            optional("end", string()),
            field("initial_capital", Ty::Float(greater(0.0)), json!(10_000.0)),
            costs("commission_pct", 0.1),
            costs("slippage_pct", 0.05),
            field("benchmark", opt(string()), json!("SPY")),
            field("base_currency", currency, json!("auto")),
            optional("currencies", Ty::Dict(Box::new(string()))).after(currencies),
            field("price_adjustment", ADJUSTMENTS, json!("total_return")),
        ];
        Model { name: "PortfolioRequest", fields, after: None }
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct ScanStrategy {
    pub strategy: String,
    pub params: Map<String, Value>,
    pub custom_spec: Option<Value>,
}

fn scan_strategy_model() -> Model {
    let fields =
        vec![required("strategy", text(1, 80)), field("params", dict(), json!({})), optional("custom_spec", dict())];
    Model { name: "ScanStrategy", fields, after: None }
}

#[derive(Debug, Clone, Deserialize)]
pub struct ScanRequest {
    pub symbols: Vec<String>,
    pub watchlist_id: Option<i64>,
    pub strategies: Vec<ScanStrategy>,
    pub timeframe: String,
    pub lookback_bars: usize,
    pub trend_ema: usize,
    pub price_adjustment: String,
    pub direction: Direction,
}

impl Request for ScanRequest {
    fn model() -> Model {
        let fields = vec![
            field("symbols", list(string(), 0, 100), json!([])),
            optional("watchlist_id", Ty::Int(Bounds::default())),
            required("strategies", list(Ty::Model(scan_strategy_model), 1, 6)),
            timeframe("timeframe"),
            field("lookback_bars", Ty::Int(between(60.0, 5000.0)), json!(400)),
            field("trend_ema", Ty::Int(between(5.0, 1000.0)), json!(200)),
            field("price_adjustment", ADJUSTMENTS, json!("total_return")),
            field("direction", DIRECTIONS, json!("long")),
        ];
        Model { name: "ScanRequest", fields, after: None }
    }
}
