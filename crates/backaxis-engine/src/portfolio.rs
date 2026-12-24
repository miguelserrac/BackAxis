//! Multi-asset portfolio backtest with rebalancing.
//!
//! Prices are aligned on the union calendar (a closed market contributes a zero return). Target
//! weights only use data up to each rebalance date and turnover pays commission and slippage.

use std::collections::BTreeSet;
use std::time::Instant;

use serde_json::{json, Map, Value};

use crate::assets::{periods_per_year, profile};
use crate::backtest::{keep_points, notes_for};
use crate::calendar;
use crate::error::{Error, Result};
use crate::frame::align;
use crate::fx::{native_currency, resolve_base, FxConverter, Series, Status};
use crate::host::{parallel, Host, Query, When};
use crate::i18n::num;
use crate::logbook::RunLog;
use crate::metrics::{self, metric, Metrics};
use crate::num::{json_num, mean, np_round, rounded, std, sum};
use crate::schemas::PortfolioRequest;
use crate::tr;

/// First bar of each new period, which needs no knowledge of the next bar.
fn rebalance_flags(ts: &[i64], rule: &str) -> Vec<bool> {
    let months = match rule {
        "monthly" => 1,
        "quarterly" => 3,
        "annual" => 12,
        _ => return vec![false; ts.len()],
    };
    let period = |t: i64| calendar::month(t).div_euclid(months);
    (0..ts.len()).map(|i| i > 0 && period(ts[i]) != period(ts[i - 1])).collect()
}

fn weights_mismatch(weights: usize, symbols: usize) -> Error {
    let msg = "Manual weighting needs one weight per asset ({weights} weights for {symbols} assets)";
    Error::Value(tr!(msg, weights = weights, symbols = symbols))
}

pub struct Basket {
    pub symbols: Vec<String>,
    pub weights: Option<Vec<f64>>,
    /// Tickers that appeared more than once.
    pub merged: Vec<String>,
}

/// Joins repeated tickers (any case) into one component. Their manual weights add up, so
/// `QQQ 10 / GLD 80 / QQQ 10` keeps its intent.
pub fn merge_duplicates(symbols: &[String], weights: Option<&[f64]>) -> Result<Basket> {
    if let Some(w) = weights.filter(|w| w.len() != symbols.len()) {
        return Err(weights_mismatch(w.len(), symbols.len()));
    }
    let mut out = Basket { symbols: vec![], weights: weights.map(|_| vec![]), merged: vec![] };
    for (i, raw) in symbols.iter().enumerate() {
        let sym = raw.trim();
        if sym.is_empty() {
            continue;
        }
        let key = sym.to_uppercase();
        let w = weights.map_or(0.0, |w| w[i].max(0.0));
        if let Some(k) = out.symbols.iter().position(|s| s.to_uppercase() == key) {
            if !out.merged.contains(&key) {
                out.merged.push(key);
            }
            if let Some(ws) = &mut out.weights {
                ws[k] += w;
            }
            continue;
        }
        out.symbols.push(sym.to_string());
        if let Some(ws) = &mut out.weights {
            ws.push(w);
        }
    }
    Ok(out)
}

fn dot(a: &[f64], b: &[f64]) -> f64 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

/// Sample covariance of two series without missing values.
fn cov(a: &[f64], b: &[f64]) -> f64 {
    let (ma, mb) = (mean(a), mean(b));
    let p: Vec<f64> = a.iter().zip(b).map(|(x, y)| (x - ma) * (y - mb)).collect();
    sum(&p) / (a.len() - 1) as f64
}

/// Prices on the union calendar, from the first bar on which every asset has one.
struct Prices {
    ts: Vec<i64>,
    /// One series per asset.
    columns: Vec<Vec<f64>>,
}

impl Prices {
    fn new(frames: &[Series]) -> Prices {
        let ts: Vec<i64> =
            frames.iter().flat_map(|f| f.0.iter().copied()).collect::<BTreeSet<_>>().into_iter().collect();
        let mut columns: Vec<Vec<f64>> = frames.iter().map(|(t, v)| align(t, v, &ts)).collect();
        let first = (0..ts.len()).find(|i| columns.iter().all(|c| !c[*i].is_nan())).unwrap_or(ts.len());
        columns.iter_mut().for_each(|c| drop(c.drain(..first)));
        Prices { ts: ts[first..].to_vec(), columns }
    }

    fn row(&self, i: usize) -> Vec<f64> {
        self.columns.iter().map(|c| c[i]).collect()
    }
}

struct Path {
    equity: Vec<f64>,
    /// Time and target weights of every rebalance, the initial one included.
    weights: Vec<(i64, Vec<f64>)>,
    turnover: f64,
    costs: f64,
}

fn simulate(req: &PortfolioRequest, prices: &Prices, returns: &[Vec<f64>], fixed: &[f64]) -> Path {
    let k = fixed.len();
    let equal = vec![1.0 / k as f64; k];
    let target = |i: usize| -> Vec<f64> {
        if req.weighting != "inverse_vol" {
            return fixed.to_vec();
        }
        let window = 1.max((i + 1).saturating_sub(req.vol_lookback))..i + 1;
        if window.len() < 5 {
            return equal.clone();
        }
        let vol: Vec<f64> = returns.iter().map(|r| std(&r[window.clone()], 1)).collect();
        if vol.iter().any(|v| !v.is_finite() || *v <= 0.0) {
            return equal.clone();
        }
        let inv: Vec<f64> = vol.iter().map(|v| 1.0 / v).collect();
        let total = sum(&inv);
        inv.iter().map(|x| x / total).collect()
    };
    let rate = (req.commission_pct + req.slippage_pct) / 100.0;
    let flags = rebalance_flags(&prices.ts, &req.rebalance);
    let by_threshold = req.rebalance == "threshold";
    let capital = req.initial_capital;
    let w0 = target(0);
    let px = prices.row(0);
    let mut units: Vec<f64> = w0.iter().zip(&px).map(|(w, p)| capital * (1.0 - rate) * w / p).collect();
    let mut path = Path {
        equity: vec![dot(&units, &px)],
        weights: vec![(prices.ts[0], w0)],
        turnover: 1.0,
        costs: capital * rate,
    };
    for (i, due) in flags.iter().enumerate().skip(1) {
        let px = prices.row(i);
        let mut value = dot(&units, &px);
        if *due || by_threshold {
            let current: Vec<f64> =
                units.iter().zip(&px).map(|(u, p)| if value > 0.0 { u * p / value } else { 0.0 }).collect();
            let goal = target(i);
            let gaps: Vec<f64> = goal.iter().zip(&current).map(|(a, b)| (a - b).abs()).collect();
            let widest = gaps.iter().copied().fold(0.0, f64::max);
            if value > 0.0 && (!by_threshold || widest * 100.0 >= req.threshold_pct) {
                let traded = sum(&gaps) / 2.0;
                let cost = value * traded * 2.0 * rate;
                value -= cost;
                path.costs += cost;
                path.turnover += traded;
                units = goal.iter().zip(&px).map(|(w, p)| value * w / p).collect();
                path.weights.push((prices.ts[i], goal));
            }
        }
        path.equity.push(dot(&units, &px));
    }
    path
}

pub fn run_portfolio(host: &dyn Host, req: &PortfolioRequest) -> Result<Value> {
    let log = RunLog::default();
    let t0 = Instant::now();
    let manual = req.weighting == "manual";
    if manual && req.weights.as_ref().is_none_or(Vec::is_empty) {
        return Err(weights_mismatch(0, req.symbols.len()));
    }
    let basket = merge_duplicates(&req.symbols, req.weights.as_deref().filter(|_| manual))?;
    let symbols = &basket.symbols;
    if symbols.is_empty() {
        return Err(Error::Value(tr!("Add at least one asset to the portfolio")));
    }
    if basket.weights.as_ref().is_some_and(|w| w.iter().sum::<f64>() <= 0.0) {
        return Err(Error::Value(tr!("Manual weights add up to zero")));
    }
    let (start, end) = (When::from(&req.start), When::from(&req.end));
    let candles = |symbol: &str| {
        let adjustment = Some(req.price_adjustment.as_str());
        host.candles(&Query { symbol, timeframe: &req.timeframe, start, end, refresh: false, adjustment }, &log)
    };
    let mut frames: Vec<Series> = Vec::new();
    for df in parallel(symbols, 6, |_, s| candles(s)) {
        let df = df?;
        frames.push((df.ts, df.close));
    }

    // Currency normalization.
    let overrides = req.currencies.as_ref();
    let currencies: Vec<String> = symbols.iter().map(|s| native_currency(s, overrides)).collect();
    let base = resolve_base(&req.base_currency, &currencies);
    let mut fx = FxConverter::new(host, &req.timeframe, start, end, &log);
    let mut conversions = Vec::new();
    let mut warnings = Vec::new();
    for key in &basket.merged {
        let msg = tr!("{symbol} appears more than once; its rows were merged into one component", symbol = key);
        log.warn(&*msg);
        warnings.push(json!({"code": "duplicate_symbol", "symbol": key, "message": msg}));
    }
    for ((sym, frame), cur) in symbols.iter().zip(&mut frames).zip(&currencies) {
        let (converted, conv) = fx.convert(sym, std::mem::take(frame), cur, &base);
        *frame = converted.0.into_iter().zip(converted.1).filter(|(_, v)| !v.is_nan()).unzip();
        let message = conv.message.clone().unwrap_or_default();
        match conv.status {
            Status::Converted => log.info(tr!(
                "FX: {symbol} {src} → {dst} via {pairs}",
                symbol = sym,
                src = cur,
                dst = base,
                pairs = conv.pairs.join(" × ")
            )),
            Status::Partial => {
                warnings.push(json!({"code": "fx_partial", "symbol": sym, "message": message}));
                log.warn(message);
            }
            Status::Failed => {
                warnings.push(json!({"code": "fx_failed", "symbol": sym, "currency": cur, "message": message}));
                log.warn(message);
            }
            Status::Same if !message.is_empty() => log.info(message),
            Status::Same => {}
        }
        conversions.push(conv);
    }
    let failed: Vec<&str> =
        conversions.iter().filter(|c| c.status == Status::Failed).map(|c| c.symbol.as_str()).collect();
    if !failed.is_empty() {
        let msg = "Mixed currencies: {symbols} not converted to {base}";
        log.warn(tr!(msg, symbols = failed.join(", "), base = base));
    }

    let prices = Prices::new(&frames);
    let (n, k) = (prices.ts.len(), symbols.len());
    if n < 30 {
        return Err(Error::Value(tr!("Not enough overlapping history between the selected assets")));
    }
    let returns: Vec<Vec<f64>> = prices
        .columns
        .iter()
        .map(|c| (0..n).map(|i| if i == 0 { 0.0 } else { c[i] / c[i - 1] - 1.0 }).collect())
        .collect();
    let fixed = match &basket.weights {
        Some(w) => w.iter().map(|x| x / sum(w)).collect(),
        None => vec![1.0 / k as f64; k],
    };
    let path = simulate(req, &prices, &returns, &fixed);

    let first = profile(&symbols[0], None);
    let has_crypto = symbols.iter().any(|s| profile(s, None).asset_class == "crypto");
    let ppy = periods_per_year(&prices.ts, if has_crypto { 365 } else { first.trading_days });
    let capital = req.initial_capital;
    let bench_curve = req.benchmark.as_deref().filter(|b| !b.is_empty()).and_then(|symbol| {
        let b = match candles(symbol) {
            Ok(b) => b,
            Err(e) => {
                log.warn(tr!("Benchmark {symbol} unavailable: {error}", symbol = symbol, error = e));
                return None;
            }
        };
        let cur = native_currency(symbol, overrides);
        let ((ts, close), conv) = fx.convert(symbol, (b.ts, b.close), &cur, &base);
        if conv.status == Status::Failed {
            warnings.push(json!({"code": "fx_failed", "symbol": symbol, "currency": cur, "message": conv.message}));
        }
        let mut curve = align(&ts, &close, &prices.ts);
        let Some(start) = curve.iter().position(|x| !x.is_nan()) else {
            let error = "single positional indexer is out-of-bounds";
            log.warn(tr!("Benchmark {symbol} unavailable: {error}", symbol = symbol, error = error));
            return None;
        };
        let b0 = curve[start];
        curve[..start].fill(b0);
        curve.iter_mut().for_each(|x| *x = *x / b0 * capital);
        Some(curve)
    });
    // Without a benchmark the reference is an equal-weight buy and hold of the components.
    let equal_weight = || -> Vec<f64> {
        let growth = |i: usize| prices.columns.iter().map(|c| c[i] / c[0]).collect::<Vec<_>>();
        (0..n).map(|i| mean(&growth(i)) * capital).collect()
    };
    let curve_metrics = |equity: &[f64], benchmark: &[f64]| -> Metrics {
        metrics::compute(&metrics::Input {
            ts: &prices.ts,
            equity,
            benchmark,
            trades: &[],
            initial_capital: capital,
            position: None,
            ppy: Some(ppy),
        })
    };
    let summary = match &bench_curve {
        Some(b) => curve_metrics(&path.equity, b),
        None => curve_metrics(&path.equity, &equal_weight()),
    };

    // Risk and return contributions with the average weights of the period.
    let shown: Vec<Vec<f64>> = path.weights.iter().map(|(_, w)| w.iter().map(|x| np_round(*x, 4)).collect()).collect();
    let avg: Vec<f64> = if req.rebalance == "none" {
        path.weights[0].1.clone()
    } else {
        (0..k).map(|j| shown.iter().map(|w| w[j]).sum::<f64>() / shown.len() as f64).collect()
    };
    let marginal: Vec<f64> =
        (0..k).map(|i| (0..k).map(|j| cov(&returns[i], &returns[j]) * ppy * avg[j]).sum()).collect();
    let variance = dot(&avg, &marginal);
    let components: Vec<Value> = (0..k)
        .map(|j| {
            let c = &prices.columns[j];
            let growth: Vec<f64> = c.iter().map(|x| x / c[0] * capital).collect();
            let m = curve_metrics(&growth, &growth);
            json!({
                "symbol": symbols[j],
                "avg_weight_pct": avg[j] * 100.0,
                "risk_contribution_pct": if variance > 0.0 { avg[j] * marginal[j] / variance * 100.0 } else { 0.0 },
                "return_contribution_pct": avg[j] * (mean(&returns[j]) * ppy) * 100.0,
                "total_return_pct": m["total_return_pct"],
                "cagr_pct": m["cagr_pct"],
                "volatility_pct": m["volatility_pct"],
                "max_drawdown_pct": m["max_drawdown_pct"],
                "sharpe": m["sharpe"],
            })
        })
        .collect();
    let correlation = |i: usize, j: usize| {
        let (a, b) = (&returns[i][1..], &returns[j][1..]);
        json_num(np_round((cov(a, b) / (cov(a, a).sqrt() * cov(b, b).sqrt())).clamp(-1.0, 1.0), 4))
    };
    let correlation: Vec<Vec<Value>> = (0..k).map(|i| (0..k).map(|j| correlation(i, j)).collect()).collect();

    let keep = keep_points(n, 1500);
    let pick = |v: &[f64], digits: i32| rounded(&keep.iter().map(|i| v[*i]).collect::<Vec<_>>(), digits);
    let growth: Map<String, Value> = symbols
        .iter()
        .zip(&prices.columns)
        .map(|(s, c)| (s.clone(), pick(&c.iter().map(|x| x / c[0] * 100.0).collect::<Vec<_>>(), 3)))
        .collect();
    let history: Vec<Value> =
        path.weights.iter().zip(&shown).map(|((t, _), w)| json!({"time": t, "weights": w})).collect();
    log.success(tr!(
        "Portfolio: {k} assets · {n} bars · return {ret}% · costs {costs}",
        k = k,
        n = n,
        ret = num(metric(&summary, "total_return_pct").unwrap_or(f64::NAN), 2),
        costs = num(path.costs, 2)
    ));
    Ok(json!({
        "symbols": symbols,
        "t": keep.iter().map(|i| prices.ts[*i]).collect::<Vec<_>>(),
        "equity": pick(&path.equity, 2),
        "growth": growth,
        "benchmark": bench_curve.as_ref().map(|b| pick(b, 2)),
        "benchmark_symbol": req.benchmark.as_ref().filter(|_| bench_curve.is_some()),
        "metrics": summary,
        "components": components,
        "correlation": correlation,
        "weights_history": history[history.len().saturating_sub(120)..],
        "rebalances": history.len() - 1,
        "turnover": path.turnover,
        "total_costs": path.costs,
        "elapsed_ms": t0.elapsed().as_secs_f64() * 1000.0,
        "fx": {
            "base_currency": base,
            "conversions": conversions.iter().map(|c| c.to_json()).collect::<Vec<_>>(),
        },
        "warnings": warnings,
        "notes": notes_for(symbols.iter().map(|s| profile(s, None).asset_class)),
        "data_status": log.data_status(Some(&req.price_adjustment)),
        "log": log.entries(),
    }))
}
