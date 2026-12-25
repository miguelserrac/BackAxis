//! Built-in strategies and the common strategy interface.
//!
//! A strategy turns candles into boolean signals evaluated at the close of each bar; the engine
//! executes them on the next bar. Strategies without short signals get mirrored ones (short
//! entry = long exit, short exit = long entry).

use std::sync::{Arc, LazyLock};

use serde::Serialize;
use serde_json::{json, Map, Value};

use crate::builder::BuilderSpec;
use crate::calendar;
use crate::engine::SubBarResolver;
use crate::error::{Error, Result};
use crate::frame::Frame;
use crate::i18n::tr;
use crate::indicators::{self as ind, cross_above as xa, cross_below as xb};
use crate::num::{py_float, py_str};
use crate::window::shift;

pub type Params = Map<String, Value>;

#[derive(Debug, Clone, Serialize)]
pub struct Param {
    pub key: String,
    pub label: String,
    /// `int`, `float` or `choice`.
    #[serde(rename = "type")]
    pub kind: String,
    pub default: Value,
    pub min: Value,
    pub max: Value,
    pub step: Value,
    pub options: Option<Vec<String>>,
    pub help: String,
}

/// A named line of the price chart or of the lower pane. Colours are tokens of the UI theme.
#[derive(Debug, Clone, PartialEq)]
pub struct Line {
    pub name: String,
    pub color: String,
    pub style: String,
    pub values: Vec<f64>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Oscillator {
    pub name: String,
    pub levels: Vec<Value>,
    pub lines: Vec<Line>,
    pub histogram: Option<Vec<f64>>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Signals {
    pub entries: Vec<bool>,
    pub exits: Vec<bool>,
    pub short_entries: Option<Vec<bool>>,
    pub short_exits: Option<Vec<bool>>,
    pub overlays: Vec<Line>,
    pub oscillator: Option<Oscillator>,
}

/// Extra inputs of a run besides the candles.
#[derive(Clone, Default)]
pub struct StrategyCtx {
    /// Benchmark closes aligned to the candles.
    pub benchmark_close: Option<Arc<Vec<f64>>>,
    /// Lower-timeframe bars for the `sub_timeframe` intrabar policy.
    pub resolver: Option<Arc<SubBarResolver>>,
}

impl StrategyCtx {
    /// The inputs of the bars `[a, b)`. Lower-timeframe bars are found by time and stay whole.
    pub fn slice(&self, a: usize, b: usize) -> StrategyCtx {
        let benchmark_close = self.benchmark_close.as_ref().map(|v| Arc::new(v[a..b].to_vec()));
        StrategyCtx { benchmark_close, resolver: self.resolver.clone() }
    }
}

/// A strategy whose signals are computed outside the engine (user plugins).
pub trait ExternalStrategy: Send + Sync {
    /// A message when the parameters are not valid.
    fn validate(&self, params: &Params) -> Result<Option<String>>;
    fn signals(&self, df: &Frame, params: &Params, ctx: &StrategyCtx) -> Result<Signals>;
    /// Text that changes with the rules of the strategy, to tell its versions apart.
    fn version(&self) -> String {
        String::new()
    }
}

type SignalFn = fn(&Frame, &Params, &StrategyCtx) -> Signals;
type ValidateFn = fn(&Params) -> Option<&'static str>;

#[derive(Clone)]
pub enum Runner {
    Builtin(SignalFn, ValidateFn),
    Builder(Arc<BuilderSpec>),
    External(Arc<dyn ExternalStrategy>),
}

#[derive(Clone)]
pub struct Strategy {
    pub id: String,
    pub name: String,
    pub category: String,
    pub description: String,
    pub params: Vec<Param>,
    pub needs_benchmark: bool,
    /// `builtin`, `user` or `custom`.
    pub source: &'static str,
    pub runner: Runner,
}

fn as_param_int(v: &Value) -> Result<i64> {
    let x = py_float(v)?;
    if x.is_nan() {
        return Err(Error::value("cannot convert float NaN to integer"));
    }
    if x.is_infinite() {
        return Err(Error::Internal("cannot convert float infinity to integer".into()));
    }
    Ok(x.round_ties_even() as i64)
}

impl Param {
    fn resolve(&self, raw: Option<&Value>) -> Result<Value> {
        let v = raw.unwrap_or(&self.default);
        let limit = |b: &Value| b.as_f64();
        // A plugin may declare another type: a number is still a number.
        let kind = match (self.kind.as_str(), v) {
            (k @ ("int" | "float" | "choice"), _) => k,
            (_, Value::Number(n)) => {
                if n.is_f64() {
                    "float"
                } else {
                    "int"
                }
            }
            (k, _) => k,
        };
        Ok(match kind {
            "int" => {
                let mut v = as_param_int(v)?;
                if let Some(lo) = limit(&self.min) {
                    v = v.max(lo as i64);
                }
                if let Some(hi) = limit(&self.max) {
                    v = v.min(hi as i64);
                }
                json!(v)
            }
            "float" => {
                let mut v = py_float(v)?;
                if let Some(lo) = limit(&self.min).filter(|lo| *lo > v) {
                    v = lo;
                }
                if let Some(hi) = limit(&self.max).filter(|hi| *hi < v) {
                    v = hi;
                }
                json!(v)
            }
            "choice" => {
                let s = py_str(v);
                match &self.options {
                    Some(o) if !o.is_empty() && !o.contains(&s) => self.default.clone(),
                    _ => json!(s),
                }
            }
            _ => v.clone(),
        })
    }
}

impl Strategy {
    /// Coerces, clamps and completes the parameters.
    pub fn resolve_params(&self, raw: &Params) -> Result<Params> {
        self.params.iter().map(|p| Ok((p.key.clone(), p.resolve(raw.get(&p.key))?))).collect()
    }

    /// Error message (untranslated) for an invalid combination of resolved parameters.
    pub fn validate(&self, params: &Params) -> Result<Option<String>> {
        match &self.runner {
            Runner::Builtin(_, check) => Ok(check(params).map(str::to_string)),
            Runner::Builder(_) => Ok(None),
            Runner::External(e) => e.validate(params),
        }
    }

    pub fn run(&self, df: &Frame, raw: &Params, ctx: &StrategyCtx) -> Result<Signals> {
        let params = self.resolve_params(raw)?;
        if let Some(err) = self.validate(&params)? {
            return Err(Error::Value(tr(&err, &[])));
        }
        // The reference refuses to compare series of different length; walk-forward folds do it.
        if self.needs_benchmark && ctx.benchmark_close.as_ref().is_some_and(|b| b.len() != df.len()) {
            return Err(Error::value("Can only compare identically-labeled Series objects"));
        }
        let mut sig = match &self.runner {
            Runner::Builtin(f, _) => f(df, &params, ctx),
            Runner::Builder(spec) => spec.signals(df)?,
            Runner::External(e) => e.signals(df, &params, ctx)?,
        };
        if sig.short_entries.is_none() {
            sig.short_entries = Some(sig.exits.clone());
        }
        if sig.short_exits.is_none() {
            sig.short_exits = Some(sig.entries.clone());
        }
        Ok(sig)
    }

    pub fn describe(&self) -> Value {
        json!({
            "id": self.id,
            "name": self.name,
            "category": self.category,
            "description": self.description,
            "params": self.params,
            "needs_benchmark": self.needs_benchmark,
            "source": self.source,
        })
    }

    pub fn param(&self, key: &str) -> Option<&Param> {
        self.params.iter().find(|p| p.key == key)
    }
}

/// Typed access to resolved parameters.
trait Get {
    fn n(&self, key: &str) -> usize;
    fn f(&self, key: &str) -> f64;
    fn s(&self, key: &str) -> &str;
    fn show(&self, key: &str) -> String;
}

impl Get for Params {
    fn n(&self, key: &str) -> usize {
        self.get(key).and_then(Value::as_i64).unwrap_or(1).max(1) as usize
    }
    fn f(&self, key: &str) -> f64 {
        self.get(key).and_then(Value::as_f64).unwrap_or(f64::NAN)
    }
    fn s(&self, key: &str) -> &str {
        self.get(key).and_then(Value::as_str).unwrap_or("")
    }
    fn show(&self, key: &str) -> String {
        self.get(key).map(py_str).unwrap_or_default()
    }
}

pub fn line(name: impl Into<String>, values: Vec<f64>, color: &str, style: &str) -> Line {
    Line { name: name.into(), color: color.into(), style: style.into(), values }
}

fn both(a: Vec<bool>, b: Vec<bool>, f: impl Fn(bool, bool) -> bool) -> Vec<bool> {
    a.into_iter().zip(b).map(|(x, y)| f(x, y)).collect()
}

fn cmp(a: &[f64], b: &[f64], f: impl Fn(f64, f64) -> bool) -> Vec<bool> {
    a.iter().zip(b).map(|(x, y)| f(*x, *y)).collect()
}

fn gt(a: &[f64], b: &[f64]) -> Vec<bool> {
    cmp(a, b, |x, y| x > y)
}

fn lt(a: &[f64], b: &[f64]) -> Vec<bool> {
    cmp(a, b, |x, y| x < y)
}

fn ma_cross(df: &Frame, p: &Params, _: &StrategyCtx) -> Signals {
    let f = if p.s("ma_type") == "EMA" { ind::ema } else { ind::sma };
    let (fast, slow) = (f(&df.close, p.n("fast")), f(&df.close, p.n("slow")));
    Signals {
        entries: xa(&fast, &slow),
        exits: xb(&fast, &slow),
        overlays: vec![
            line(format!("{} {}", p.s("ma_type"), p.show("fast")), fast, "ind1", "solid"),
            line(format!("{} {}", p.s("ma_type"), p.show("slow")), slow, "ind2", "solid"),
        ],
        ..Signals::default()
    }
}

fn zone_signals(x: &[f64], lo: f64, hi: f64) -> Signals {
    Signals {
        entries: xa(x, lo),
        exits: xa(x, hi),
        short_entries: Some(xb(x, hi)),
        short_exits: Some(xb(x, lo)),
        ..Signals::default()
    }
}

fn rsi_reversion(df: &Frame, p: &Params, _: &StrategyCtx) -> Signals {
    let r = ind::rsi(&df.close, p.n("period"));
    let (lo, hi) = (p.f("oversold"), p.f("overbought"));
    let mut s = zone_signals(&r, lo, hi);
    s.oscillator = Some(Oscillator {
        name: format!("RSI {}", p.show("period")),
        levels: vec![json!(lo), json!(hi)],
        lines: vec![line("RSI", r, "ind1", "solid")],
        histogram: None,
    });
    s
}

fn band_lines(names: [&str; 3], [lower, mid, upper]: [Vec<f64>; 3]) -> Vec<Line> {
    vec![
        line(names[0], upper, "muted", "dashed"),
        line(names[1], mid, "ind1", "solid"),
        line(names[2], lower, "muted", "dashed"),
    ]
}

/// Close outside the band enters, crossing the middle line exits.
fn breakout(c: &[f64], [lower, mid, upper]: &[Vec<f64>; 3]) -> Signals {
    Signals {
        entries: xa(c, upper),
        exits: xb(c, mid),
        short_entries: Some(xb(c, lower)),
        short_exits: Some(xa(c, mid)),
        ..Signals::default()
    }
}

/// Re-entering the band enters, reaching the middle (or the far band) exits.
fn reversion(c: &[f64], [lower, mid, upper]: &[Vec<f64>; 3], far: bool) -> Signals {
    Signals {
        entries: xa(c, lower),
        exits: xa(c, if far { upper } else { mid }),
        short_entries: Some(xb(c, upper)),
        short_exits: Some(xb(c, if far { lower } else { mid })),
        ..Signals::default()
    }
}

fn bollinger(df: &Frame, p: &Params, _: &StrategyCtx) -> Signals {
    let bands = ind::bollinger(&df.close, p.n("period"), p.f("std"));
    let mut s = if p.s("mode") == "Breakout" {
        breakout(&df.close, &bands)
    } else {
        reversion(&df.close, &bands, p.s("exit_at") != "Middle")
    };
    s.overlays = band_lines(["Upper", "Middle", "Lower"], bands);
    s
}

fn macd(df: &Frame, p: &Params, _: &StrategyCtx) -> Signals {
    let [l, sig, hist] = ind::macd(&df.close, p.n("fast"), p.n("slow"), p.n("signal"));
    let (up, down) = (xa(&l, &sig), xb(&l, &sig));
    let (mut entries, mut short_entries) = (up.clone(), down.clone());
    if p.s("zero_filter") == "Above zero" {
        for i in 0..l.len() {
            entries[i] &= l[i] > 0.0;
            short_entries[i] &= l[i] < 0.0;
        }
    }
    Signals {
        entries,
        exits: down,
        short_entries: Some(short_entries),
        short_exits: Some(up),
        overlays: vec![],
        oscillator: Some(Oscillator {
            name: format!("MACD {}/{}/{}", p.show("fast"), p.show("slow"), p.show("signal")),
            levels: vec![json!(0.0)],
            lines: vec![line("MACD", l, "ind1", "solid"), line("Signal", sig, "ind2", "solid")],
            histogram: Some(hist),
        }),
    }
}

fn donchian(df: &Frame, p: &Params, _: &StrategyCtx) -> Signals {
    let c = &df.close;
    let [upper, lower_e] = ind::donchian(&df.high, &df.low, p.n("entry_period"));
    let [upper_x, lower] = ind::donchian(&df.high, &df.low, p.n("exit_period"));
    Signals {
        entries: gt(c, &upper),
        exits: lt(c, &lower),
        short_entries: Some(lt(c, &lower_e)),
        short_exits: Some(gt(c, &upper_x)),
        overlays: vec![
            line(format!("High {}", p.show("entry_period")), upper, "pos", "dashed"),
            line(format!("Low {}", p.show("exit_period")), lower, "neg", "dashed"),
        ],
        oscillator: None,
    }
}

fn turtle(df: &Frame, p: &Params, _: &StrategyCtx) -> Signals {
    let (h, l, c) = (&df.high, &df.low, &df.close);
    let n = p.n("entry_period");
    let [hi_e, lo_e] = ind::donchian(h, l, n);
    let [hi_x, lo_x] = ind::donchian(h, l, p.n("exit_period"));
    let trend = ind::ema(c, p.n("trend_ema"));
    let a = ind::atr(h, l, c, p.n("atr_period"));
    let mult = p.f("atr_mult");
    let top = crate::window::max(h, n);
    let bottom = crate::window::min(l, n);
    let chand_long: Vec<f64> = top.iter().zip(&a).map(|(x, a)| x - mult * a).collect();
    let chand_short: Vec<f64> = bottom.iter().zip(&a).map(|(x, a)| x + mult * a).collect();
    Signals {
        entries: both(gt(c, &hi_e), gt(c, &trend), |x, y| x && y),
        exits: both(lt(c, &lo_x), lt(c, &chand_long), |x, y| x || y),
        short_entries: Some(both(lt(c, &lo_e), lt(c, &trend), |x, y| x && y)),
        short_exits: Some(both(gt(c, &hi_x), gt(c, &chand_short), |x, y| x || y)),
        overlays: vec![
            line(format!("High {}", p.show("entry_period")), hi_e, "pos", "dashed"),
            line(format!("Low {}", p.show("exit_period")), lo_x, "neg", "dashed"),
            line(format!("EMA {}", p.show("trend_ema")), trend, "ind2", "solid"),
        ],
        oscillator: None,
    }
}

fn keltner(df: &Frame, p: &Params, _: &StrategyCtx) -> Signals {
    let bands = ind::keltner(&df.high, &df.low, &df.close, p.n("period"), p.f("mult"), p.n("atr_period"));
    let mut s =
        if p.s("mode") == "Breakout" { breakout(&df.close, &bands) } else { reversion(&df.close, &bands, false) };
    s.overlays = band_lines(["Keltner upper", "Keltner mid", "Keltner lower"], bands);
    s
}

fn supertrend(df: &Frame, p: &Params, _: &StrategyCtx) -> Signals {
    let [l, d] = ind::supertrend(&df.high, &df.low, &df.close, p.n("period"), p.f("mult"));
    let flip = |to: f64| -> Vec<bool> { (0..d.len()).map(|i| i > 0 && d[i] == to && d[i - 1] == -to).collect() };
    let (up, down) = (flip(1.0), flip(-1.0));
    Signals {
        entries: up.clone(),
        exits: down.clone(),
        short_entries: Some(down),
        short_exits: Some(up),
        overlays: vec![line("SuperTrend", l, "ind2", "solid")],
        oscillator: None,
    }
}

fn stoch_rsi(df: &Frame, p: &Params, _: &StrategyCtx) -> Signals {
    let [k, d] = ind::stoch_rsi(&df.close, p.n("rsi_period"), p.n("stoch_period"), p.n("k"), p.n("d"));
    let (lo, hi) = (p.f("oversold"), p.f("overbought"));
    let mut s = zone_signals(&k, lo, hi);
    s.oscillator = Some(Oscillator {
        name: format!("StochRSI {}/{}", p.show("rsi_period"), p.show("stoch_period")),
        levels: vec![json!(lo), json!(hi)],
        lines: vec![line("%K", k, "ind1", "solid"), line("%D", d, "ind2", "solid")],
        histogram: None,
    });
    s
}

fn vwap_reversion(df: &Frame, p: &Params, _: &StrategyCtx) -> Signals {
    let v = ind::vwap(df, ind::Anchor::parse(&p.s("anchor").to_lowercase()), p.n("rolling_period"));
    let band = p.f("band") / 100.0;
    let lower: Vec<f64> = v.iter().map(|x| x * (1.0 - band)).collect();
    let upper: Vec<f64> = v.iter().map(|x| x * (1.0 + band)).collect();
    let c = &df.close;
    Signals {
        entries: lt(c, &lower),
        exits: cmp(c, &v, |x, y| x >= y),
        short_entries: Some(gt(c, &upper)),
        short_exits: Some(cmp(c, &v, |x, y| x <= y)),
        overlays: vec![
            line("VWAP", v, "ind2", "solid"),
            line("VWAP -", lower, "muted", "dashed"),
            line("VWAP +", upper, "muted", "dashed"),
        ],
        oscillator: None,
    }
}

fn dual_momentum(df: &Frame, p: &Params, ctx: &StrategyCtx) -> Signals {
    let n = p.n("lookback");
    let momentum = |s: &[f64]| -> Vec<f64> { s.iter().zip(shift(s, n)).map(|(a, b)| a / b - 1.0).collect() };
    let ret = momentum(&df.close);
    let bench = ctx.benchmark_close.as_ref().map_or_else(|| vec![0.0; ret.len()], |b| momentum(b));
    // Evaluated only on the first bar of each new period, which needs no knowledge of the next bar.
    let period = match p.s("rebalance") {
        "Daily" => None,
        "Monthly" => Some(calendar::month as fn(i64) -> i64),
        _ => Some(calendar::week as fn(i64) -> i64),
    };
    let due: Vec<bool> =
        (0..ret.len()).map(|i| i == 0 || period.is_none_or(|f| f(df.ts[i]) != f(df.ts[i - 1]))).collect();
    let long: Vec<bool> = ret.iter().zip(&bench).map(|(r, b)| *r > 0.0 && r > b).collect();
    let short: Vec<bool> = ret.iter().zip(&bench).map(|(r, b)| *r < 0.0 && r < b).collect();
    let when = |ok: &[bool], want: bool| -> Vec<bool> { ok.iter().zip(&due).map(|(x, d)| *x == want && *d).collect() };
    let pct = |v: &[f64]| -> Vec<f64> { v.iter().map(|x| x * 100.0).collect() };
    Signals {
        entries: when(&long, true),
        exits: when(&long, false),
        short_entries: Some(when(&short, true)),
        short_exits: Some(when(&short, false)),
        overlays: vec![],
        oscillator: Some(Oscillator {
            name: format!("Momentum {n}"),
            levels: vec![json!(0.0)],
            lines: vec![line("Asset", pct(&ret), "ind1", "solid"), line("Benchmark", pct(&bench), "ind2", "solid")],
            histogram: None,
        }),
    }
}

fn number(key: &str, label: &str, kind: &str, [default, min, max, step]: [Value; 4]) -> Param {
    Param {
        key: key.into(),
        label: label.into(),
        kind: kind.into(),
        default,
        min,
        max,
        step,
        options: None,
        help: String::new(),
    }
}

fn int(key: &str, label: &str, d: i64, min: i64, max: i64, step: i64) -> Param {
    number(key, label, "int", [json!(d), json!(min), json!(max), json!(step)])
}

/// Integral limits stay integers in the public description, as they were declared.
fn flt(key: &str, label: &str, v: [&str; 4]) -> Param {
    number(key, label, "float", v.map(|x| serde_json::from_str(x).unwrap_or(Value::Null)))
}

fn choice(key: &str, label: &str, default: &str, options: &[&str]) -> Param {
    let mut p = number(key, label, "choice", [json!(default), Value::Null, Value::Null, Value::Null]);
    p.options = Some(options.iter().map(|s| s.to_string()).collect());
    p
}

fn always_valid(_: &Params) -> Option<&'static str> {
    None
}

fn fast_below_slow(p: &Params) -> Option<&'static str> {
    (p.n("fast") >= p.n("slow")).then_some("Fast period must be shorter than slow period")
}

fn fast_ema_below_slow(p: &Params) -> Option<&'static str> {
    (p.n("fast") >= p.n("slow")).then_some("Fast EMA must be shorter than slow EMA")
}

fn oversold_below_overbought(p: &Params) -> Option<&'static str> {
    (p.f("oversold") >= p.f("overbought")).then_some("Oversold must be below overbought")
}

fn builtin(
    id: &str,
    name: &str,
    category: &str,
    description: &str,
    params: Vec<Param>,
    f: SignalFn,
    check: ValidateFn,
) -> Strategy {
    Strategy {
        id: id.into(),
        name: name.into(),
        category: category.into(),
        description: description.into(),
        params,
        needs_benchmark: id == "dual_momentum",
        source: "builtin",
        runner: Runner::Builtin(f, check),
    }
}

/// The strategies shipped with BackAxis, in display order.
pub static STRATEGIES: LazyLock<Vec<Strategy>> = LazyLock::new(|| {
    vec![
        builtin(
            "ma_cross",
            "Moving Average Crossover",
            "Trend",
            "Goes long when the fast moving average crosses above the slow one and exits on the opposite cross.",
            vec![
                int("fast", "Fast period", 20, 2, 200, 1),
                int("slow", "Slow period", 50, 5, 400, 1),
                choice("ma_type", "Average type", "SMA", &["SMA", "EMA"]),
            ],
            ma_cross,
            fast_below_slow,
        ),
        builtin(
            "rsi_reversion",
            "RSI Mean Reversion",
            "Mean reversion",
            "Buys when RSI recovers from oversold territory and sells when it reaches overbought.",
            vec![
                int("period", "RSI period", 14, 2, 100, 1),
                flt("oversold", "Oversold", ["30", "5", "50", "1"]),
                flt("overbought", "Overbought", ["70", "50", "95", "1"]),
            ],
            rsi_reversion,
            oversold_below_overbought,
        ),
        builtin(
            "bollinger",
            "Bollinger Bands",
            "Volatility",
            "Reversion: buy the re-entry above the lower band. Breakout: buy the close above the upper band.",
            vec![
                int("period", "Period", 20, 5, 200, 1),
                flt("std", "Std. deviations", ["2.0", "0.5", "4.0", "0.1"]),
                choice("mode", "Mode", "Reversion", &["Reversion", "Breakout"]),
                choice("exit_at", "Reversion exit", "Middle", &["Middle", "Upper"]),
            ],
            bollinger,
            always_valid,
        ),
        builtin(
            "macd",
            "MACD Signal Crossover",
            "Momentum",
            "Long when the MACD line crosses above its signal line, flat on the opposite cross.",
            vec![
                int("fast", "Fast EMA", 12, 2, 100, 1),
                int("slow", "Slow EMA", 26, 5, 200, 1),
                int("signal", "Signal EMA", 9, 2, 50, 1),
                choice("zero_filter", "Entry filter", "None", &["None", "Above zero"]),
            ],
            macd,
            fast_ema_below_slow,
        ),
        builtin(
            "donchian",
            "Donchian Channel Breakout",
            "Trend",
            "Turtle-style trend following: buy a close above the N-bar high, exit below the M-bar low.",
            vec![int("entry_period", "Entry channel", 20, 5, 200, 1), int("exit_period", "Exit channel", 10, 2, 200, 1)],
            donchian,
            always_valid,
        ),
        builtin(
            "turtle",
            "Turtle Trend (Donchian + EMA + ATR)",
            "Trend",
            "Donchian breakout traded only in the direction of the long-term EMA, with a channel exit and an ATR chandelier exit.",
            vec![
                int("entry_period", "Entry channel", 55, 10, 250, 1),
                int("exit_period", "Exit channel", 20, 5, 120, 1),
                int("trend_ema", "Trend EMA", 200, 20, 400, 5),
                int("atr_period", "ATR period", 20, 5, 100, 1),
                flt("atr_mult", "ATR multiple", ["2.5", "0.5", "8.0", "0.1"]),
            ],
            turtle,
            always_valid,
        ),
        builtin(
            "keltner",
            "Keltner Channel",
            "Volatility",
            "Breakout: trade closes outside the EMA ± ATR channel. Reversion: fade moves back inside the channel.",
            vec![
                int("period", "EMA period", 20, 5, 200, 1),
                flt("mult", "ATR multiple", ["2.0", "0.5", "5.0", "0.1"]),
                int("atr_period", "ATR period", 10, 2, 100, 1),
                choice("mode", "Mode", "Breakout", &["Breakout", "Reversion"]),
            ],
            keltner,
            always_valid,
        ),
        builtin(
            "supertrend",
            "SuperTrend",
            "Trend",
            "Follows the SuperTrend direction: enters when the ATR-based trend line flips and reverses on the opposite flip.",
            vec![
                int("period", "ATR period", 10, 2, 100, 1),
                flt("mult", "ATR multiple", ["3.0", "0.5", "10.0", "0.1"]),
            ],
            supertrend,
            always_valid,
        ),
        builtin(
            "stoch_rsi",
            "Stochastic RSI Reversion",
            "Mean reversion",
            "Buys when Stochastic RSI %K leaves the oversold zone and exits when it reaches overbought.",
            vec![
                int("rsi_period", "RSI period", 14, 2, 100, 1),
                int("stoch_period", "Stochastic period", 14, 2, 100, 1),
                int("k", "%K smoothing", 3, 1, 20, 1),
                int("d", "%D smoothing", 3, 1, 20, 1),
                flt("oversold", "Oversold", ["20", "1", "50", "1"]),
                flt("overbought", "Overbought", ["80", "50", "99", "1"]),
            ],
            stoch_rsi,
            oversold_below_overbought,
        ),
        builtin(
            "vwap_reversion",
            "VWAP Reversion",
            "Mean reversion",
            "Buys stretches below the anchored VWAP band and exits on the return to VWAP (shorts mirror above).",
            vec![
                choice("anchor", "VWAP anchor", "Session", &["Session", "Week", "Month", "Rolling"]),
                flt("band", "Band (%)", ["1.0", "0.1", "10.0", "0.1"]),
                int("rolling_period", "Rolling bars", 20, 5, 500, 1),
            ],
            vwap_reversion,
            always_valid,
        ),
        builtin(
            "dual_momentum",
            "Dual Momentum",
            "Momentum",
            "Holds the asset only when its trailing return is positive (absolute) and beats the benchmark (relative).",
            vec![
                int("lookback", "Lookback (bars)", 126, 10, 400, 1),
                choice("benchmark", "Benchmark", "SPY", &["SPY", "QQQ", "^GSPC", "ACWI", "TLT", "BTC-USD"]),
                choice("rebalance", "Rebalance", "Monthly", &["Monthly", "Weekly", "Daily"]),
            ],
            dual_momentum,
            always_valid,
        ),
    ]
});

pub fn find(id: &str) -> Option<&'static Strategy> {
    STRATEGIES.iter().find(|s| s.id == id)
}

pub fn unknown(id: &str) -> Error {
    Error::Value(crate::tr!("Unknown strategy '{id}'", id = id))
}
