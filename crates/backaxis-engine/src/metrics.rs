//! Performance metrics of an equity curve and its trades.

use serde_json::{json, Map, Value};

use crate::engine::Trade;
use crate::num::{json_num, mean, opt_num, percentile_sorted, pow3, pow4, py_sum, std, sum, var};
use crate::window::pct_change;

const SECONDS_PER_YEAR: f64 = 365.25 * 24.0 * 3600.0;

/// Metrics by name, in the order of the API. Undefined values are null.
pub type Metrics = Map<String, Value>;

pub fn metric(m: &Metrics, key: &str) -> Option<f64> {
    m.get(key).and_then(Value::as_f64)
}

pub fn years_between(ts: &[i64]) -> f64 {
    if ts.len() < 2 {
        return 0.0;
    }
    ((ts[ts.len() - 1] - ts[0]) as f64 / SECONDS_PER_YEAR).max(1e-9)
}

/// Observed bars per year (about 252 for equities, 365 for daily crypto...).
pub fn periods_per_year(ts: &[i64]) -> f64 {
    let years = years_between(ts);
    if years <= 0.0 {
        return 252.0;
    }
    (ts.len() - 1) as f64 / years
}

/// Running maximum; missing values stay missing and do not reset it.
fn cummax(v: &[f64]) -> Vec<f64> {
    let mut peak = f64::NEG_INFINITY;
    v.iter()
        .map(|x| {
            if x.is_nan() {
                return f64::NAN;
            }
            peak = peak.max(*x);
            peak
        })
        .collect()
}

pub fn drawdown(equity: &[f64]) -> Vec<f64> {
    cummax(equity).iter().zip(equity).map(|(p, e)| e / p - 1.0).collect()
}

/// Minimum skipping missing values, NaN when there is none.
fn nan_min(v: &[f64]) -> f64 {
    v.iter().copied().fold(f64::NAN, f64::min)
}

pub fn max_drawdown(equity: &[f64]) -> f64 {
    if equity.is_empty() {
        0.0
    } else {
        nan_min(&drawdown(equity))
    }
}

fn present(v: &[f64]) -> Vec<f64> {
    v.iter().copied().filter(|x| !x.is_nan()).collect()
}

/// Annualized Sharpe ratio of returns without missing values.
pub fn sharpe(r: &[f64], ppy: f64) -> Option<f64> {
    if r.len() < 2 {
        return None;
    }
    let sd = std(r, 1);
    (sd != 0.0 && sd.is_finite()).then(|| mean(r) / sd * ppy.sqrt())
}

/// Skewness and excess kurtosis of returns without missing values; `None` without variation.
pub fn shape(r: &[f64]) -> Option<(f64, f64)> {
    if r.len() <= 2 {
        return None;
    }
    let (mu, sd) = (mean(r), std(r, 0));
    let moment = |pow: fn(f64) -> f64| mean(&r.iter().map(|x| pow(x - mu)).collect::<Vec<_>>()) / pow(sd);
    (sd > 0.0).then(|| (moment(pow3), moment(pow4) - 3.0))
}

fn sortino(r: &[f64], ppy: f64) -> Option<f64> {
    if r.len() < 2 {
        return None;
    }
    let sq: Vec<f64> = r.iter().map(|x| x.min(0.0).powi(2)).collect();
    let downside = mean(&sq).sqrt();
    (downside != 0.0 && downside.is_finite()).then(|| mean(r) / downside * ppy.sqrt())
}

fn cagr(start: f64, end: f64, years: f64) -> Option<f64> {
    if years <= 0.0 || start <= 0.0 {
        None
    } else if end <= 0.0 {
        Some(-1.0)
    } else {
        Some((end / start).powf(1.0 / years) - 1.0)
    }
}

/// Longest runs of wins and of losses.
fn streaks(flags: impl Iterator<Item = bool>) -> (usize, usize) {
    let (mut best_w, mut best_l, mut w, mut l) = (0, 0, 0, 0);
    for win in flags {
        (w, l) = if win { (w + 1, 0) } else { (0, l + 1) };
        best_w = best_w.max(w);
        best_l = best_l.max(l);
    }
    (best_w, best_l)
}

/// Extremes that propagate missing values.
fn extreme(v: &[f64], pick: fn(f64, f64) -> f64) -> f64 {
    v.iter().copied().reduce(|a, b| if a.is_nan() || b.is_nan() { f64::NAN } else { pick(a, b) }).unwrap_or(f64::NAN)
}

/// Benchmark returns used by beta: covariance with missing values as zero.
fn beta(rets: &[f64], bench: &[f64]) -> Option<f64> {
    let var_b = var(&present(bench), 1);
    if rets.len() <= 2 || var_b.is_nan() || var_b <= 0.0 {
        return None;
    }
    let zeroed = |v: &[f64]| -> Vec<f64> { v.iter().map(|x| if x.is_nan() { 0.0 } else { *x }).collect() };
    let (a, b) = (zeroed(rets), zeroed(bench));
    let (ma, mb) = (mean(&a), mean(&b));
    let prod: Vec<f64> = a.iter().zip(&b).map(|(x, y)| (x - ma) * (y - mb)).collect();
    Some(sum(&prod) / (a.len() - 1) as f64 / var_b)
}

pub struct Input<'a> {
    pub ts: &'a [i64],
    pub equity: &'a [f64],
    pub benchmark: &'a [f64],
    pub trades: &'a [&'a Trade],
    pub initial_capital: f64,
    pub position: Option<&'a [f64]>,
    /// Annualization factor; the observed frequency when missing.
    pub ppy: Option<f64>,
}

pub fn compute(input: &Input<'_>) -> Metrics {
    let Input { ts, equity, benchmark, trades, initial_capital: initial, position, ppy } = *input;
    let years = years_between(ts);
    let ppy = ppy.filter(|p| *p != 0.0).unwrap_or_else(|| periods_per_year(ts));
    let returns = |v: &[f64]| -> Vec<f64> { pct_change(v).into_iter().skip(1).collect() };
    let rets = returns(equity);
    let bench_rets = returns(benchmark);
    let r = present(&rets);
    let bench_r = present(&bench_rets);

    let last = equity.last().copied().unwrap_or(initial);
    let total_ret = last / initial - 1.0;
    let (b0, b1) = match benchmark {
        [] => (f64::NAN, f64::NAN),
        b => (b[0], b[b.len() - 1]),
    };
    let bench_ret = if benchmark.is_empty() { 0.0 } else { b1 / b0 - 1.0 };

    let pnls: Vec<f64> = trades.iter().map(|t| t.pnl).collect();
    let wins: Vec<f64> = pnls.iter().copied().filter(|p| *p > 0.0).collect();
    let losses: Vec<f64> = pnls.iter().copied().filter(|p| *p < 0.0).collect();
    let gross_profit = sum(&wins);
    let gross_loss = if losses.is_empty() { 0.0 } else { -sum(&losses) };
    let trade_rets: Vec<f64> = trades.iter().map(|t| t.return_pct).collect();
    let durations: Vec<f64> = trades.iter().map(|t| (t.exit_time - t.entry_time) as f64).collect();
    let held: Vec<f64> = trades.iter().map(|t| t.bars_held as f64).collect();

    let mdd = max_drawdown(equity);
    let growth = cagr(initial, last, years);
    let bench_growth = if benchmark.is_empty() { None } else { cagr(b0, b1, years) };
    let avg = |v: &[f64], k: f64| if v.is_empty() { Value::Null } else { json_num(mean(v) * k) };
    let pct = |v: Option<f64>| opt_num(v.map(|x| x * 100.0));
    let exposure =
        position.filter(|p| !p.is_empty()).map(|p| p.iter().filter(|x| **x != 0.0).count() as f64 / p.len() as f64);

    let mut m = Map::new();
    let mut put = |k: &str, v: Value| {
        m.insert(k.to_string(), v);
    };
    put("initial_capital", json_num(initial));
    put("final_equity", json_num(last));
    put("net_profit", json_num(last - initial));
    put("total_return_pct", json_num(total_ret * 100.0));
    put("cagr_pct", pct(growth));
    put("benchmark_return_pct", json_num(bench_ret * 100.0));
    put("benchmark_cagr_pct", pct(bench_growth));
    put("alpha_pct", json_num((total_ret - bench_ret) * 100.0));
    put("beta", opt_num(beta(&rets, &bench_rets)));
    put("max_drawdown_pct", json_num(mdd * 100.0));
    put("benchmark_max_drawdown_pct", json_num(max_drawdown(benchmark) * 100.0));
    put("volatility_pct", if rets.len() > 1 { json_num(std(&r, 1) * ppy.sqrt() * 100.0) } else { Value::Null });
    put("sharpe", opt_num(sharpe(&r, ppy)));
    put("sortino", opt_num(sortino(&r, ppy)));
    put("benchmark_sharpe", opt_num(sharpe(&bench_r, ppy)));
    put("calmar", opt_num(growth.filter(|_| mdd < 0.0).map(|g| g / mdd.abs())));
    put(
        "win_rate_pct",
        if trades.is_empty() { Value::Null } else { json!(wins.len() as f64 / trades.len() as f64 * 100.0) },
    );
    // Undefined without losing trades.
    put("profit_factor", if gross_loss > 0.0 { json_num(gross_profit / gross_loss) } else { Value::Null });
    put("total_trades", json!(trades.len()));
    put("winning_trades", json!(wins.len()));
    put("losing_trades", json!(losses.len()));
    put("avg_trade_pct", avg(&trade_rets, 100.0));
    put("best_trade_pct", json_num(extreme(&trade_rets, f64::max) * 100.0));
    put("worst_trade_pct", json_num(extreme(&trade_rets, f64::min) * 100.0));
    put("avg_win", avg(&wins, 1.0));
    put("avg_loss", avg(&losses, 1.0));
    put("expectancy", avg(&pnls, 1.0));
    put("avg_duration_days", if durations.is_empty() { Value::Null } else { json_num(mean(&durations) / 86_400.0) });
    put("avg_bars_held", avg(&held, 1.0));
    put("total_commission", json_num(py_sum(trades.iter().map(|t| t.commission()))));
    put("exposure_pct", pct(exposure));
    put("years", json_num(years));
    put("bars", json!(equity.len()));
    put("periods_per_year", json_num(ppy));

    let up: Vec<f64> = r.iter().copied().filter(|x| *x > 0.0).collect();
    let down: Vec<f64> = r.iter().copied().filter(|x| *x < 0.0).collect();
    let neg = -sum(&down);
    put("omega", if neg > 0.0 { json_num(sum(&up) / neg) } else { Value::Null });
    let peak = cummax(equity);
    let sq: Vec<f64> = peak.iter().zip(equity).map(|(p, e)| ((e / p - 1.0) * 100.0).powi(2)).collect();
    put("ulcer_index", json_num(mean(&sq).sqrt()));
    let max_dd_cash = peak.iter().zip(equity).map(|(p, e)| p - e).fold(f64::NAN, f64::max);
    put("recovery_factor", if max_dd_cash > 0.0 { json_num((last - initial) / max_dd_cash) } else { Value::Null });
    let mut tail_stats = [Value::Null, Value::Null, Value::Null, Value::Null, Value::Null];
    if r.len() > 2 {
        let mut sorted = r.clone();
        sorted.sort_by(f64::total_cmp);
        let p5 = percentile_sorted(&sorted, 5.0);
        let tail: Vec<f64> = r.iter().copied().filter(|x| *x <= p5).collect();
        let shape = shape(&r);
        tail_stats = [
            json_num(p5 * 100.0),
            json_num(percentile_sorted(&sorted, 1.0) * 100.0),
            avg(&tail, 100.0),
            opt_num(shape.map(|s| s.0)),
            opt_num(shape.map(|s| s.1)),
        ];
    }
    for (k, v) in ["var_95_pct", "var_99_pct", "cvar_95_pct", "skewness", "kurtosis"].into_iter().zip(tail_stats) {
        put(k, v);
    }
    let rs: Vec<f64> = trades.iter().filter_map(|t| t.r_multiple).collect();
    let basis = if rs.len() >= 2 { &rs } else { &trade_rets };
    let sd = std(basis, 1);
    let sqn = (basis.len() >= 2 && sd > 0.0).then(|| (basis.len() as f64).sqrt() * mean(basis) / sd);
    put("sqn", opt_num(sqn));
    put("expectancy_r", avg(&rs, 1.0));
    let n_losses = trades.len() - wins.len();
    let part = |total: f64, n: usize| (n > 0).then_some(total / n as f64).filter(|x| *x != 0.0);
    let payoff = part(gross_profit, wins.len()).zip(part(gross_loss, n_losses)).map(|(w, l)| w / l);
    put("payoff_ratio", opt_num(payoff));
    let kelly = payoff.filter(|p| *p != 0.0).map(|p| {
        let w = wins.len() as f64 / trades.len() as f64;
        (w - (1.0 - w) / p) * 100.0
    });
    put("kelly_pct", opt_num(kelly));
    let (best_w, best_l) = streaks(trades.iter().map(|t| t.pnl > 0.0));
    put("max_consec_wins", json!(best_w));
    put("max_consec_losses", json!(best_l));
    put("long_trades", json!(trades.iter().filter(|t| t.direction == 1).count()));
    put("short_trades", json!(trades.iter().filter(|t| t.direction == -1).count()));
    put("total_financing", json_num(py_sum(trades.iter().map(|t| t.financing))));
    m
}
