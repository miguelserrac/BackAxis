//! Signal scanner: the current signal of one or more strategies on a list of assets.
//!
//! Each strategy is evaluated on the last closed bar exactly as the backtester would at that
//! close. The still-forming bar is never used.

use std::sync::Arc;
use std::time::Instant;

use serde_json::{json, Map, Value};

use crate::assets::{detect_source, normalize_symbol, profile, Source};
use crate::backtest::strategy_benchmark;
use crate::calendar::DAY;
use crate::context;
use crate::engine::Direction;
use crate::error::{Error, Result};
use crate::frame::{align, Frame};
use crate::host::{parallel, Host, Query, When};
use crate::i18n::num;
use crate::indicators::ema;
use crate::logbook::RunLog;
use crate::schemas::{ScanRequest, ScanStrategy};
use crate::strategies::{Params, Signals, Strategy, StrategyCtx};
use crate::{jobs, timeframe, tr};

const MAX_WORKERS: usize = 4;

/// Bars whose period has ended at `now`.
pub fn last_closed(mut df: Frame, bar: i64, now: i64) -> Frame {
    if df.ts.last().is_some_and(|t| t + bar > now) {
        df = df.slice(0, df.len() - 1);
    }
    df
}

/// Start of a window that surely contains `bars` bars.
fn start_for(tf: &str, bars: usize, continuous: bool, now: i64) -> i64 {
    let seconds = (timeframe::seconds(tf).unwrap_or(DAY) * bars as i64) as f64;
    let mut factor = if continuous { 1.15 } else { (7.0 / 5.0) * 1.25 }; // weekends and holidays
    if timeframe::is_intraday(tf) && !continuous {
        factor *= 3.5; // roughly 6.5 trading hours a day
    }
    (now as f64 - seconds * factor).floor() as i64
}

/// Signal at bar `i` as the backtester reads it for the traded direction: a long-only strategy
/// ignores short entries and vice versa, and entries go before exits.
pub fn classify_signal(s: &Signals, i: usize, direction: Direction) -> &'static str {
    let at = |v: Option<&Vec<bool>>| v.is_some_and(|v| v[i]);
    let (long, short) = (direction.long(), direction.short());
    if long && s.entries[i] {
        "long_entry"
    } else if short && at(s.short_entries.as_ref()) {
        "short_entry"
    } else if (long && s.exits[i]) || (short && at(s.short_exits.as_ref())) {
        "exit"
    } else {
        "none"
    }
}

/// Trend regime of the last close against an EMA, and the EMA.
pub fn regime_of(close: &[f64], period: usize) -> Option<(&'static str, f64)> {
    let last = *close.last().filter(|_| close.len() >= period)?;
    let e = *ema(close, period).last()?;
    e.is_finite().then_some((if last >= e { "bull" } else { "bear" }, e))
}

type Choice<'a> = (&'a ScanStrategy, Strategy, Params);

fn scan_symbol(host: &dyn Host, req: &ScanRequest, sym: &str, choices: &[Choice<'_>], now: i64) -> Vec<Value> {
    let log = RunLog::default();
    let prof = profile(sym, None);
    let row = |c: &Choice<'_>, extra: Value| {
        let mut out = Map::new();
        out.insert("symbol".into(), json!(sym));
        out.insert("timeframe".into(), json!(req.timeframe));
        out.insert("asset_class".into(), json!(prof.asset_class));
        out.insert("strategy".into(), json!(c.0.strategy));
        out.insert("strategy_name".into(), json!(c.1.name));
        if let Value::Object(extra) = extra {
            out.extend(extra);
        }
        Value::Object(out)
    };
    // Fixed datasets are scanned on their latest bars.
    let start = if matches!(detect_source(sym), Source::Csv | Source::Demo) {
        DAY
    } else {
        start_for(&req.timeframe, req.lookback_bars, prof.asset_class == "crypto", now)
    };
    let load = |symbol: &str| {
        let adjustment = Some(req.price_adjustment.as_str());
        let start = When::At(start);
        host.candles(&Query { symbol, timeframe: &req.timeframe, start, adjustment, ..Query::default() }, &log)
    };
    let bar = timeframe::seconds(&req.timeframe).unwrap_or(DAY);
    let loaded = load(sym).and_then(|df| {
        let df = last_closed(df, bar, now);
        let df = df.slice(df.len().saturating_sub(req.lookback_bars), df.len());
        if df.len() < 30 {
            return Err(Error::Value(tr!("Not enough closed bars for {symbol}", symbol = sym)));
        }
        Ok(df)
    });
    jobs::progress(1, Some(sym));
    let df = match loaded {
        Ok(df) => df,
        // The failure of an asset never fails the scan.
        Err(e) => {
            let msg = e.to_string();
            return choices.iter().map(|c| row(c, json!({"ok": false, "error": msg}))).collect();
        }
    };
    let source = if log.is_offline() {
        "offline"
    } else if log.was_downloaded(sym) {
        "network"
    } else {
        "cache"
    };
    let last = df.len() - 1;
    let regime = regime_of(&df.close, req.trend_ema);
    let run = |c: &Choice<'_>| -> Result<(&'static str, Option<bool>)> {
        let mut ctx = StrategyCtx::default();
        if c.1.needs_benchmark {
            let b = load(&strategy_benchmark(&c.2, &prof))?;
            ctx.benchmark_close = Some(Arc::new(align(&b.ts, &b.close, &df.ts)));
        }
        let signal = classify_signal(&c.1.run(&df, &c.2, &ctx)?, last, req.direction);
        let aligned = match (signal, regime) {
            ("long_entry", Some((r, _))) => Some(r == "bull"),
            ("short_entry", Some((r, _))) => Some(r == "bear"),
            _ => None,
        };
        Ok((signal, aligned))
    };
    choices
        .iter()
        .map(|c| {
            let mut extra = json!({
                "params": c.2,
                "bar_time": df.ts[last],
                "close": df.close[last],
                "source": source,
                "regime": regime.map(|r| r.0),
                "ema": regime.map(|r| r.1),
                "bars": df.len(),
            });
            match run(c) {
                Ok((signal, aligned)) => {
                    extra["ok"] = json!(true);
                    extra["signal"] = json!(signal);
                    extra["regime_aligned"] = json!(aligned);
                }
                Err(e) => {
                    extra["ok"] = json!(false);
                    extra["error"] = json!(e.to_string());
                }
            }
            row(c, extra)
        })
        .collect()
}

/// Scans `symbols` (those of the request by default) as of `now`, in UTC seconds.
pub fn run_scan(host: &dyn Host, req: &ScanRequest, symbols: Option<&[String]>, now: i64) -> Result<Value> {
    let log = RunLog::default();
    let t0 = Instant::now();
    let mut syms: Vec<String> = Vec::new();
    for s in symbols.filter(|s| !s.is_empty()).unwrap_or(&req.symbols) {
        let n = normalize_symbol(s);
        if !s.trim().is_empty() && !syms.contains(&n) {
            syms.push(n);
        }
    }
    if syms.is_empty() {
        return Err(Error::Value(tr!("Add at least one symbol to scan")));
    }
    let mut choices: Vec<Choice<'_>> = Vec::new();
    for c in &req.strategies {
        let strategy = host.strategy(&c.strategy, c.custom_spec.as_ref())?;
        let params = strategy.resolve_params(&c.params)?;
        if let Some(e) = strategy.validate(&params)? {
            return Err(Error::Value(tr!(&e)));
        }
        choices.push((c, strategy, params));
    }
    jobs::set_total(syms.len());
    let cancelled = || context::job().is_some_and(|j| j.cancelled());
    let rows: Vec<Value> =
        parallel(
            &syms,
            MAX_WORKERS,
            |_, sym| {
                if cancelled() {
                    vec![]
                } else {
                    scan_symbol(host, req, sym, &choices, now)
                }
            },
        )
        .into_iter()
        .flatten()
        .collect();
    jobs::checkpoint()?;

    let errors = rows.iter().filter(|r| r["ok"] == false).count();
    let active = rows.iter().filter(|r| r["ok"] == true && r["signal"] != "none").count();
    let elapsed = t0.elapsed().as_secs_f64();
    log.success(tr!(
        "Scanner: {n} assets · {k} strategies · {a} active signals · {e} errors · {s}s",
        n = syms.len(),
        k = choices.len(),
        a = active,
        e = errors,
        s = num(elapsed, 2)
    ));
    Ok(json!({
        "rows": rows,
        "scanned_at": crate::calendar::now(),
        "timeframe": req.timeframe,
        "strategies": choices.iter().map(|c| json!({"id": c.0.strategy, "name": c.1.name})).collect::<Vec<_>>(),
        "symbols": syms,
        "active": active,
        "errors": errors,
        "elapsed_ms": elapsed * 1000.0,
        "log": log.entries(),
    }))
}
