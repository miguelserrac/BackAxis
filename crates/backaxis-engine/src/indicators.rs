//! Technical indicators. Missing values are NaN.

use crate::calendar;
use crate::frame::Frame;
use crate::window as w;

const NAN: f64 = f64::NAN;

fn zip(a: &[f64], b: &[f64], f: impl Fn(f64, f64) -> f64) -> Vec<f64> {
    a.iter().zip(b).map(|(x, y)| f(*x, *y)).collect()
}

fn no_zero(x: f64) -> f64 {
    if x == 0.0 {
        NAN
    } else {
        x
    }
}

pub fn sma(s: &[f64], n: usize) -> Vec<f64> {
    w::mean(s, n)
}

pub fn ema(s: &[f64], n: usize) -> Vec<f64> {
    w::ewm_span(s, n)
}

pub fn wma(s: &[f64], n: usize) -> Vec<f64> {
    w::weighted(s, n)
}

fn diff(s: &[f64]) -> Vec<f64> {
    (0..s.len()).map(|i| if i == 0 { NAN } else { s[i] - s[i - 1] }).collect()
}

/// Wilder's RSI.
pub fn rsi(close: &[f64], n: usize) -> Vec<f64> {
    let d = diff(close);
    let gain: Vec<f64> = d.iter().map(|x| if *x < 0.0 { 0.0 } else { *x }).collect();
    let loss: Vec<f64> = d.iter().map(|x| -(if *x > 0.0 { 0.0 } else { *x })).collect();
    let (g, l) = (w::ewm_wilder(&gain, n), w::ewm_wilder(&loss, n));
    zip(&g, &l, |g, l| {
        if g.is_nan() {
            NAN
        } else if l == 0.0 {
            100.0
        } else {
            100.0 - 100.0 / (1.0 + g / l)
        }
    })
}

/// Lower, middle and upper bands (population standard deviation).
pub fn bollinger(close: &[f64], n: usize, k: f64) -> [Vec<f64>; 3] {
    let mid = sma(close, n);
    let sd = w::std(close, n, 0);
    [zip(&mid, &sd, |m, s| m - k * s), mid.clone(), zip(&mid, &sd, |m, s| m + k * s)]
}

/// MACD line, signal and histogram.
pub fn macd(close: &[f64], fast: usize, slow: usize, signal: usize) -> [Vec<f64>; 3] {
    let line = zip(&ema(close, fast), &ema(close, slow), |a, b| a - b);
    let sig = ema(&line, signal);
    let hist = zip(&line, &sig, |a, b| a - b);
    [line, sig, hist]
}

/// Upper / lower channel of the previous `n` bars (excludes the current bar).
pub fn donchian(high: &[f64], low: &[f64], n: usize) -> [Vec<f64>; 2] {
    [w::shift(&w::max(high, n), 1), w::shift(&w::min(low, n), 1)]
}

/// Right-hand side of a comparison: another series or a constant level.
#[derive(Clone, Copy)]
pub enum Rhs<'a> {
    Series(&'a [f64]),
    Level(f64),
}

impl Rhs<'_> {
    pub fn at(&self, i: usize) -> f64 {
        match self {
            Rhs::Series(s) => s[i],
            Rhs::Level(v) => *v,
        }
    }
}

impl<'a> From<&'a [f64]> for Rhs<'a> {
    fn from(s: &'a [f64]) -> Self {
        Rhs::Series(s)
    }
}

impl<'a> From<&'a Vec<f64>> for Rhs<'a> {
    fn from(s: &'a Vec<f64>) -> Self {
        Rhs::Series(s)
    }
}

impl From<f64> for Rhs<'_> {
    fn from(v: f64) -> Self {
        Rhs::Level(v)
    }
}

pub fn cross_above<'a>(a: &[f64], b: impl Into<Rhs<'a>>) -> Vec<bool> {
    let b = b.into();
    (0..a.len()).map(|i| i > 0 && a[i] > b.at(i) && a[i - 1] <= b.at(i - 1)).collect()
}

pub fn cross_below<'a>(a: &[f64], b: impl Into<Rhs<'a>>) -> Vec<bool> {
    let b = b.into();
    (0..a.len()).map(|i| i > 0 && a[i] < b.at(i) && a[i - 1] >= b.at(i - 1)).collect()
}

/// Largest value, ignoring missing ones.
fn nanmax(v: [f64; 3]) -> f64 {
    v.into_iter().fold(NAN, f64::max)
}

fn nanmin(v: [f64; 3]) -> f64 {
    v.into_iter().fold(NAN, f64::min)
}

pub fn true_range(high: &[f64], low: &[f64], close: &[f64]) -> Vec<f64> {
    (0..close.len())
        .map(|i| {
            let prev = if i == 0 { NAN } else { close[i - 1] };
            nanmax([high[i] - low[i], (high[i] - prev).abs(), (low[i] - prev).abs()])
        })
        .collect()
}

/// Wilder's Average True Range.
pub fn atr(high: &[f64], low: &[f64], close: &[f64], n: usize) -> Vec<f64> {
    w::ewm_wilder(&true_range(high, low, close), n)
}

/// Wilder's ADX, +DI and -DI.
pub fn adx(high: &[f64], low: &[f64], close: &[f64], n: usize) -> [Vec<f64>; 3] {
    let up = diff(high);
    let down: Vec<f64> = diff(low).iter().map(|x| -x).collect();
    let plus = zip(&up, &down, |u, d| if u > d && u > 0.0 { u } else { 0.0 });
    let minus = zip(&up, &down, |u, d| if d > u && d > 0.0 { d } else { 0.0 });
    let tr = atr(high, low, close, n);
    let pdi = zip(&w::ewm_wilder(&plus, n), &tr, |x, t| 100.0 * x / t);
    let mdi = zip(&w::ewm_wilder(&minus, n), &tr, |x, t| 100.0 * x / t);
    let dx = zip(&pdi, &mdi, |p, m| 100.0 * (p - m).abs() / no_zero(p + m));
    [w::ewm_wilder(&dx, n), pdi, mdi]
}

/// Lower, middle and upper Keltner channel.
pub fn keltner(high: &[f64], low: &[f64], close: &[f64], n: usize, mult: f64, atr_n: usize) -> [Vec<f64>; 3] {
    let mid = ema(close, n);
    let rng = atr(high, low, close, atr_n);
    [zip(&mid, &rng, |m, r| m - mult * r), mid.clone(), zip(&mid, &rng, |m, r| m + mult * r)]
}

/// SuperTrend line and direction (+1 up, -1 down, 0 while undefined).
pub fn supertrend(high: &[f64], low: &[f64], close: &[f64], n: usize, mult: f64) -> [Vec<f64>; 2] {
    let a = atr(high, low, close, n);
    let m = close.len();
    let (mut line, mut direction) = (vec![NAN; m], vec![0.0; m]);
    let (mut fu, mut fl) = (NAN, NAN);
    let mut d = 1;
    for i in 0..m {
        if a[i].is_nan() {
            continue;
        }
        let hl2 = (high[i] + low[i]) / 2.0;
        let (upper, lower) = (hl2 + mult * a[i], hl2 - mult * a[i]);
        if fu.is_nan() {
            (fu, fl) = (upper, lower);
        } else {
            let prev = close[i - 1]; // the bands exist, so this is not the first bar
            if upper < fu || prev > fu {
                fu = upper;
            }
            if lower > fl || prev < fl {
                fl = lower;
            }
        }
        if d == 1 && close[i] < fl {
            d = -1;
        } else if d == -1 && close[i] > fu {
            d = 1;
        }
        line[i] = if d == 1 { fl } else { fu };
        direction[i] = f64::from(d);
    }
    [line, direction]
}

fn stoch_lines(x: &[f64], low: &[f64], high: &[f64], n: usize, smooth: usize, d: usize) -> [Vec<f64>; 2] {
    let (ll, hh) = (w::min(low, n), w::max(high, n));
    let raw: Vec<f64> = (0..x.len()).map(|i| 100.0 * (x[i] - ll[i]) / no_zero(hh[i] - ll[i])).collect();
    let k = w::mean(&raw, smooth);
    let d = w::mean(&k, d);
    [k, d]
}

/// Stochastic %K and %D.
pub fn stochastic(high: &[f64], low: &[f64], close: &[f64], k: usize, d: usize, smooth: usize) -> [Vec<f64>; 2] {
    stoch_lines(close, low, high, k, smooth, d)
}

/// Stochastic RSI %K and %D.
pub fn stoch_rsi(close: &[f64], rsi_n: usize, stoch_n: usize, k: usize, d: usize) -> [Vec<f64>; 2] {
    let r = rsi(close, rsi_n);
    stoch_lines(&r, &r, &r, stoch_n, k, d)
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Anchor {
    Session,
    Week,
    Month,
    Rolling,
}

impl Anchor {
    /// Unknown names mean the daily session.
    pub fn parse(s: &str) -> Anchor {
        match s {
            "rolling" => Anchor::Rolling,
            "week" => Anchor::Week,
            "month" => Anchor::Month,
            _ => Anchor::Session,
        }
    }
}

/// Running sum per period (compensated), skipping missing values.
fn grouped_cumsum(values: &[f64], keys: &[i64]) -> Vec<f64> {
    let (mut acc, mut comp) = (0.0, 0.0);
    let mut out = Vec::with_capacity(values.len());
    for (i, &v) in values.iter().enumerate() {
        if i > 0 && keys[i] != keys[i - 1] {
            (acc, comp) = (0.0, 0.0);
        }
        if v.is_nan() {
            out.push(NAN);
            continue;
        }
        let y = v - comp;
        let t = acc + y;
        comp = t - acc - y;
        acc = t;
        out.push(t);
    }
    out
}

/// Anchored or rolling VWAP. Bars without volume weigh 1.
pub fn vwap(df: &Frame, anchor: Anchor, n: usize) -> Vec<f64> {
    let vol: Vec<f64> = df.volume.iter().map(|v| if *v > 0.0 { *v } else { 1.0 }).collect();
    let pv: Vec<f64> = (0..df.len()).map(|i| (df.high[i] + df.low[i] + df.close[i]) / 3.0 * vol[i]).collect();
    if anchor == Anchor::Rolling {
        return zip(&w::sum(&pv, n), &w::sum(&vol, n), |a, b| a / b);
    }
    let key = match anchor {
        Anchor::Week => calendar::week,
        Anchor::Month => calendar::month,
        _ => calendar::day,
    };
    let keys: Vec<i64> = df.ts.iter().map(|t| key(*t)).collect();
    zip(&grouped_cumsum(&pv, &keys), &grouped_cumsum(&vol, &keys), |a, b| a / b)
}

/// Volume divided by the average of the previous `n` bars.
pub fn relative_volume(volume: &[f64], n: usize) -> Vec<f64> {
    zip(volume, &w::shift(&w::mean(volume, n), 1), |v, a| v / no_zero(a))
}

/// Per-bar standard deviation of returns over the trailing `n` bars.
pub fn rolling_vol(close: &[f64], n: usize) -> Vec<f64> {
    w::std(&w::pct_change(close), n, 1)
}

/// Heikin-Ashi open, high, low and close.
pub fn heikin_ashi(df: &Frame) -> [Vec<f64>; 4] {
    let n = df.len();
    let close: Vec<f64> = (0..n).map(|i| (df.open[i] + df.high[i] + df.low[i] + df.close[i]) / 4.0).collect();
    let mut open = df.open.clone();
    for i in 1..n {
        open[i] = (open[i - 1] + close[i - 1]) / 2.0;
    }
    let high = (0..n).map(|i| nanmax([df.high[i], open[i], close[i]])).collect();
    let low = (0..n).map(|i| nanmin([df.low[i], open[i], close[i]])).collect();
    [open, high, low, close]
}
