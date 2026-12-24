//! Historical currency conversion of portfolio components.
//!
//! The rate of a pair comes from the direct series (`EURUSD=X`), else the inverse one, else a
//! cross through USD. Each asset bar uses the last rate at or before it, never a later one, and
//! bars before the first rate stay unconverted. An asset that cannot be converted is reported,
//! so currencies are never mixed silently.

use std::collections::HashMap;

use serde_json::{json, Map, Value};

use crate::assets::profile;
use crate::calendar::DAY;
use crate::frame::{align, Frame};
use crate::host::{Host, Query, When};
use crate::logbook::RunLog;
use crate::num::py_round;
use crate::tr;

const STABLECOINS: [&str; 8] = ["USDT", "USDC", "BUSD", "DAI", "TUSD", "FDUSD", "USDP", "PYUSD"];
/// Minimum share of an asset's bars that must have a rate.
const MIN_COVERAGE: f64 = 0.9;

pub fn native_currency(symbol: &str, overrides: Option<&Map<String, Value>>) -> String {
    let s = symbol.trim().to_uppercase();
    match overrides.and_then(|o| o.get(&s)).and_then(Value::as_str) {
        Some(c) => c.to_string(),
        None => profile(&s, None).currency.to_uppercase(),
    }
}

/// Currency used to look rates up: stablecoins behave as USD.
pub fn fx_family(currency: &str) -> String {
    let c = currency.to_uppercase();
    if STABLECOINS.contains(&c.as_str()) {
        "USD".into()
    } else {
        c
    }
}

/// Explicit base currency, or the most common one of the portfolio (USD on ties).
pub fn resolve_base(base: &str, currencies: &[String]) -> String {
    if !base.is_empty() && base.to_lowercase() != "auto" {
        return base.to_uppercase();
    }
    let mut counts: Vec<(String, usize)> = Vec::new();
    for c in currencies.iter().map(|c| fx_family(c)) {
        match counts.iter_mut().find(|x| x.0 == c) {
            Some(x) => x.1 += 1,
            None => counts.push((c, 1)),
        }
    }
    let top = counts.iter().map(|c| c.1).max().unwrap_or(0);
    let tied: Vec<&String> = counts.iter().filter(|c| c.1 == top).map(|c| &c.0).collect();
    match tied.first() {
        Some(first) if !tied.iter().any(|c| *c == "USD") => (*first).clone(),
        _ => "USD".into(),
    }
}

#[derive(Debug, Clone)]
struct Leg {
    pair: String,
    invert: bool,
}

/// Candidate routes between two currencies; the legs of a route multiply together.
fn routes(src: &str, dst: &str) -> Vec<Vec<Leg>> {
    let leg = |pair: String, invert| Leg { pair, invert };
    if src == dst {
        return vec![vec![]];
    }
    if matches!(src, "BTC" | "ETH") {
        let first = leg(format!("{src}-USD"), false);
        if dst == "USD" {
            return vec![vec![first]];
        }
        return routes("USD", dst).into_iter().map(|r| [vec![first.clone()], r].concat()).collect();
    }
    let mut out = vec![vec![leg(format!("{src}{dst}=X"), false)], vec![leg(format!("{dst}{src}=X"), true)]];
    if src != "USD" && dst != "USD" {
        out.push(vec![leg(format!("{src}USD=X"), false), leg(format!("USD{dst}=X"), false)]);
        out.push(vec![leg(format!("USD{src}=X"), true), leg(format!("{dst}USD=X"), true)]);
    }
    out
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Same,
    Converted,
    Partial,
    Failed,
}

#[derive(Debug, Clone)]
pub struct Conversion {
    pub symbol: String,
    pub currency: String,
    pub base: String,
    pub status: Status,
    pub pairs: Vec<String>,
    pub coverage_pct: Option<f64>,
    pub message: Option<String>,
}

impl Conversion {
    pub fn to_json(&self) -> Value {
        json!({
            "symbol": self.symbol,
            "currency": self.currency,
            "base": self.base,
            "status": match self.status {
                Status::Same => "same",
                Status::Converted => "converted",
                Status::Partial => "partial",
                Status::Failed => "failed",
            },
            "pairs": self.pairs,
            "coverage_pct": self.coverage_pct.map(|c| py_round(c, 1)),
            "message": self.message,
        })
    }
}

/// Closes of a component: timestamps and prices.
pub type Series = (Vec<i64>, Vec<f64>);

pub struct FxConverter<'a> {
    host: &'a dyn Host,
    log: &'a RunLog,
    timeframe: &'a str,
    start: When<'a>,
    end: When<'a>,
    /// Intraday assets use daily rates, and a daily bar is only known at the end of its day.
    delay: i64,
    cache: HashMap<String, Option<Frame>>,
}

impl<'a> FxConverter<'a> {
    pub fn new(host: &'a dyn Host, timeframe: &'a str, start: When<'a>, end: When<'a>, log: &'a RunLog) -> Self {
        let daily = matches!(timeframe, "1d" | "1wk");
        let timeframe = if daily { timeframe } else { "1d" };
        FxConverter { host, log, timeframe, start, end, delay: if daily { 0 } else { DAY }, cache: HashMap::new() }
    }

    fn series(&mut self, pair: &str) -> Option<&Frame> {
        if !self.cache.contains_key(pair) {
            let q =
                Query { symbol: pair, timeframe: self.timeframe, start: self.start, end: self.end, ..Query::default() };
            let found = match self.host.candles(&q, self.log) {
                Ok(mut df) => {
                    df.ts.iter_mut().for_each(|t| *t += self.delay);
                    Some(df)
                }
                Err(e) => {
                    self.log.info(tr!("FX series {pair} unavailable: {error}", pair = pair, error = e));
                    None
                }
            };
            self.cache.insert(pair.to_string(), found);
        }
        self.cache[pair].as_ref()
    }

    /// Units of `dst` per unit of `src` at each timestamp, and the pairs used.
    fn rate(&mut self, src: &str, dst: &str, index: &[i64]) -> Option<(Vec<f64>, Vec<String>)> {
        'route: for route in routes(src, dst) {
            let mut total = vec![1.0; index.len()];
            let mut used = Vec::new();
            for leg in &route {
                let Some(s) = self.series(&leg.pair).filter(|s| !s.is_empty()) else { continue 'route };
                for (t, r) in total.iter_mut().zip(align(&s.ts, &s.close, index)) {
                    *t *= if leg.invert { 1.0 / r } else { r };
                }
                used.push(if leg.invert { format!("1/{}", leg.pair) } else { leg.pair.clone() });
            }
            return Some((total, used));
        }
        None
    }

    pub fn convert(&mut self, symbol: &str, close: Series, currency: &str, base: &str) -> (Series, Conversion) {
        let mut conv = Conversion {
            symbol: symbol.into(),
            currency: currency.into(),
            base: base.into(),
            status: Status::Same,
            pairs: vec![],
            coverage_pct: None,
            message: None,
        };
        let (src, dst) = (fx_family(currency), fx_family(base));
        if src == dst {
            let cur = currency.to_uppercase();
            if STABLECOINS.contains(&cur.as_str()) && cur != base.to_uppercase() {
                conv.message = Some(tr!("{cur} treated as USD (stablecoin)", cur = currency));
            }
            return (close, conv);
        }
        conv.status = Status::Failed;
        let (ts, values) = close;
        let Some((rate, used)) = self.rate(&src, &dst, &ts) else {
            let msg = "No FX series for {src}→{dst}: {symbol} left in {src}";
            conv.message = Some(tr!(msg, src = src, dst = dst, symbol = symbol));
            return ((ts, values), conv);
        };
        let pairs = used.join(" × ");
        conv.pairs = used;
        let missing = rate.iter().filter(|r| r.is_nan()).count();
        let coverage = if rate.is_empty() { 0.0 } else { (rate.len() - missing) as f64 / rate.len() as f64 };
        conv.coverage_pct = Some(coverage * 100.0);
        if coverage < MIN_COVERAGE {
            conv.message = Some(tr!(
                "FX {pairs} covers only {pct}% of {symbol}: left in {src}",
                pairs = pairs,
                pct = format!("{:.0}", coverage * 100.0),
                symbol = symbol,
                src = src
            ));
            return ((ts, values), conv);
        }
        conv.status = if coverage >= 0.999 { Status::Converted } else { Status::Partial };
        if conv.status == Status::Partial {
            let msg = "FX {pairs} starts after {symbol}: {n} early bars dropped";
            conv.message = Some(tr!(msg, pairs = pairs, symbol = symbol, n = missing));
        }
        let converted = values.iter().zip(&rate).map(|(v, r)| v * r).collect();
        ((ts, converted), conv)
    }
}
