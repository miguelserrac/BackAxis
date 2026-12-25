//! Grid search over strategy parameters on all the cores. Results do not depend on the number
//! of threads: every cell is independent and they are collected in order.

use std::collections::HashMap;
use std::time::Instant;

use rayon::prelude::*;
use serde_json::{json, Map, Value};

use crate::analytics;
use crate::backtest::{prepare, reproducibility, run_core};
use crate::context::Context;
use crate::engine::EngineConfig;
use crate::error::{Error, Result};
use crate::frame::Frame;
use crate::host::Host;
use crate::i18n::num;
use crate::jobs;
use crate::logbook::RunLog;
use crate::metrics::{metric, Metrics};
use crate::num::py_round;
use crate::overfitting::{deflate, pbo, ReturnStats};
use crate::schemas::{GridAxis, OptimizeRequest};
use crate::strategies::{Params, Strategy, StrategyCtx};
use crate::trials::{run_key, Rules, Scope, Trial};
use crate::{calendar, tr};

pub const MAX_COMBINATIONS: usize = 2500;
/// Smaller grids run on the calling thread.
const SERIAL_THRESHOLD: usize = 24;
/// Metrics of a cell; any of them can rank a grid.
pub const CELL_METRICS: [&str; 10] = [
    "total_return_pct",
    "cagr_pct",
    "sharpe",
    "sortino",
    "max_drawdown_pct",
    "win_rate_pct",
    "profit_factor",
    "total_trades",
    "calmar",
    "alpha_pct",
];

/// Metric used for ranking; unknown names fall back to Sharpe.
pub fn ranking_metric(name: &str) -> &str {
    if CELL_METRICS.contains(&name) {
        name
    } else {
        "sharpe"
    }
}

/// Everything shared by the cells of a grid.
pub struct Grid<'a> {
    pub df: &'a Frame,
    pub strategy: &'a Strategy,
    pub cfg: &'a EngineConfig,
    pub ctx: &'a StrategyCtx,
    pub ppy: f64,
    /// First out-of-sample bar; cells then rank on in-sample metrics.
    pub cut: Option<usize>,
    /// Keeps the statistics of the bar returns that measure overfitting.
    pub stats: bool,
}

pub struct Cell {
    pub params: Params,
    /// `None` for an invalid parameter combination.
    pub metrics: Option<Metrics>,
    pub oos: Option<Metrics>,
    /// In-sample returns; only when the grid asks for them.
    pub returns: Option<ReturnStats>,
}

fn cell_metrics(m: &Metrics) -> Metrics {
    CELL_METRICS.iter().map(|k| (k.to_string(), m.get(*k).cloned().unwrap_or(Value::Null))).collect()
}

fn worker_count(max: Option<usize>) -> usize {
    let cores = std::thread::available_parallelism().map_or(2, usize::from);
    max.filter(|w| *w > 0).unwrap_or_else(|| (cores - 1).clamp(1, 8))
}

impl Grid<'_> {
    fn evaluate(&self, params: &Params) -> Result<Cell> {
        let invalid = Cell { params: params.clone(), metrics: None, oos: None, returns: None };
        let resolved = self.strategy.resolve_params(params)?;
        if self.strategy.validate(&resolved)?.is_some() {
            return Ok(invalid);
        }
        let run = match run_core(self.df, self.strategy, &resolved, self.cfg, self.ctx, self.ppy) {
            Ok(run) => run,
            Err(e @ Error::Cancelled { .. }) => return Err(e),
            Err(_) => return Ok(invalid),
        };
        let in_sample = &run.sim.equity[..self.cut.unwrap_or(run.sim.equity.len())];
        let returns = self.stats.then(|| ReturnStats::of(in_sample));
        let Some(cut) = self.cut else {
            return Ok(Cell { metrics: Some(cell_metrics(&run.metrics)), returns, ..invalid });
        };
        let split = analytics::split_metrics(&self.df.ts, &run.sim, cut, self.cfg.initial_capital, self.ppy);
        Ok(Cell { metrics: Some(cell_metrics(&split.is)), oos: Some(cell_metrics(&split.oos)), returns, ..invalid })
    }

    /// Evaluates every combination, in order, and returns a description of the mode used.
    pub fn run(&self, combos: &[Params], max_workers: Option<usize>) -> Result<(Vec<Cell>, String)> {
        let workers = worker_count(max_workers);
        let ctx = Context::current();
        let one = |p: &Params| {
            jobs::checkpoint()?;
            let cell = self.evaluate(p)?;
            jobs::progress(1, None);
            Ok(cell)
        };
        if combos.len() <= SERIAL_THRESHOLD || workers == 1 {
            return Ok((combos.iter().map(one).collect::<Result<_>>()?, tr!("serial")));
        }
        let pool =
            rayon::ThreadPoolBuilder::new().num_threads(workers).build().map_err(|e| Error::Internal(e.to_string()))?;
        let cells = pool.install(|| combos.par_iter().map(|p| ctx.enter(|| one(p))).collect::<Result<Vec<_>>>())?;
        jobs::checkpoint()?;
        Ok((cells, tr!("{n} threads", n = workers)))
    }
}

/// Values of an axis in the type of the parameter, sorted and without repetitions.
pub fn axis_values(strategy: &Strategy, axis: &GridAxis) -> Result<Vec<Value>> {
    let key = &axis.key;
    let Some(p) = strategy.param(key) else {
        return Err(Error::Value(tr!("Strategy has no parameter '{key}'", key = key)));
    };
    let mut values = axis.values();
    match p.kind.as_str() {
        "choice" => return Err(Error::Value(tr!("Parameter '{key}' is not numeric", key = key))),
        "int" => values.iter_mut().for_each(|v| *v = v.round_ties_even()),
        _ => values.iter_mut().for_each(|v| *v = py_round(*v, 6)),
    }
    values.sort_by(f64::total_cmp);
    values.dedup();
    Ok(values.into_iter().map(|v| if p.kind == "int" { json!(v as i64) } else { json!(v) }).collect())
}

/// Both axes of a grid; without a second one, `ys` is empty.
pub struct Axes<'a> {
    pub x: (&'a str, Vec<Value>),
    pub y: Option<(&'a str, Vec<Value>)>,
}

impl<'a> Axes<'a> {
    pub fn new(strategy: &Strategy, x: &'a GridAxis, y: Option<&'a GridAxis>) -> Result<Self> {
        let xs = axis_values(strategy, x)?;
        let ys = y.map(|y| Ok::<_, Error>((y.key.as_str(), axis_values(strategy, y)?))).transpose()?;
        Ok(Axes { x: (&x.key, xs), y: ys })
    }

    pub fn len(&self) -> usize {
        self.x.1.len() * self.y.as_ref().map_or(1, |y| y.1.len())
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn combos(&self, base: &Params) -> Vec<Params> {
        let mut out = Vec::with_capacity(self.len());
        for x in &self.x.1 {
            let mut p = base.clone();
            p.insert(self.x.0.into(), x.clone());
            match &self.y {
                None => out.push(p),
                Some((key, ys)) => out.extend(ys.iter().map(|y| {
                    let mut p = p.clone();
                    p.insert((*key).into(), y.clone());
                    p
                })),
            }
        }
        out
    }
}

/// Valid cell with the highest value of a metric; the first one on ties. Drawdowns are
/// negative, so the highest is the best for every metric.
pub fn best_cell<'a>(cells: &'a [Cell], name: &str) -> Option<&'a Cell> {
    let mut best: Option<(&Cell, f64)> = None;
    for c in cells {
        let Some(v) = c.metrics.as_ref().and_then(|m| metric(m, name)) else { continue };
        if best.is_none_or(|b| v > b.1) {
            best = Some((c, v));
        }
    }
    best.map(|b| b.0)
}

pub fn grid_too_large(total: usize, max: usize) -> Error {
    Error::Value(tr!("Grid too large ({total} combinations, max {max})", total = total, max = max))
}

pub fn run_optimization(host: &dyn Host, req: &OptimizeRequest, max_workers: Option<usize>) -> Result<Value> {
    let log = RunLog::default();
    let base = &req.base;
    let prep = prepare(host, base, &log)?;
    let axes = Axes::new(&prep.strategy, &req.x, req.y.as_ref())?;
    let total = axes.len();
    if total == 0 {
        return Err(Error::Value(tr!("Empty parameter grid")));
    }
    if total > MAX_COMBINATIONS {
        return Err(grid_too_large(total, MAX_COMBINATIONS));
    }
    let ts = &prep.df.ts;
    let cut = analytics::split_index(ts, &base.oos_mode, base.oos_ratio, base.oos_date.as_deref())?;
    if let Some(c) = cut {
        log.info(tr!("Ranking on in-sample data only (split at {date})", date = calendar::ymd(ts[c])));
    }
    jobs::set_total(total);
    let t0 = Instant::now();
    let grid = Grid {
        df: &prep.df,
        strategy: &prep.strategy,
        cfg: &prep.cfg,
        ctx: &prep.ctx,
        ppy: prep.ppy,
        cut,
        stats: true,
    };
    let (cells, mode) = grid.run(&axes.combos(&prep.params), max_workers)?;
    let seconds = t0.elapsed().as_secs_f64();
    log.success(tr!(
        "Evaluated {total} combinations in {seconds}s ({mode})",
        total = total,
        seconds = num(seconds, 2),
        mode = mode
    ));

    let ranking = ranking_metric(&req.metric);
    let best = best_cell(&cells, ranking);
    // Cells that round to the same parameters are one combination.
    let rules = Rules::new(&prep.strategy, base)?;
    let mut stats: Vec<&ReturnStats> = Vec::new();
    let mut tried: HashMap<String, Option<f64>> = HashMap::new();
    let mut run_trials: Vec<Trial> = Vec::new();
    for c in &cells {
        let Some(s) = &c.returns else { continue };
        let combination = rules.combination(&prep.strategy.resolve_params(&c.params)?);
        if tried.insert(combination.clone(), s.sharpe).is_none() {
            stats.push(s);
            run_trials.extend(s.sharpe.map(|sharpe| Trial { combination, sharpe }));
        }
    }
    let scope = Scope::of(base);
    let mut earlier = host.trials(&scope).unwrap_or_else(|e| {
        log.warn(tr!("The trial counter could not be read: {error}", error = e));
        vec![]
    });
    earlier.retain(|t| !tried.contains_key(&t.combination));
    let sharpes: Vec<f64> = run_trials.iter().chain(&earlier).map(|t| t.sharpe).collect();
    let deflated = |c: &Cell| Some(deflate(c.returns.as_ref()?, &sharpes)?.to_json(prep.ppy, earlier.len()));
    // The parameters of the request, when the grid contains them.
    let base_cell = cells.iter().find(|c| c.params == prep.params);
    let reproducibility = reproducibility(&prep, base);
    let data_hash = reproducibility["data"]["data_hash"].as_str().unwrap_or("");
    let best_run_key = best
        .map(|c| Ok::<_, Error>(run_key(&prep.strategy, base, &prep.strategy.resolve_params(&c.params)?, data_hash)))
        .transpose()?;
    let pbo = pbo(&stats, cut.unwrap_or(ts.len()) - 1, worker_count(max_workers))?;
    // Only now: a cancelled search shows no results.
    if let Err(e) = host.record_trials(&scope, &run_trials) {
        log.warn(tr!("The trial counter could not be updated: {error}", error = e));
    }
    let describe = |c: &Cell| {
        let mut out = Map::new();
        out.insert("x".into(), c.params[axes.x.0].clone());
        out.insert("valid".into(), json!(c.metrics.is_some()));
        if let Some((key, _)) = &axes.y {
            out.insert("y".into(), c.params[*key].clone());
        }
        if let Some(m) = &c.metrics {
            out.insert("metrics".into(), json!(m));
        }
        if let Some(m) = &c.oos {
            out.insert("oos".into(), json!(m));
        }
        Value::Object(out)
    };
    Ok(json!({
        "x": {"key": axes.x.0, "values": axes.x.1},
        "y": axes.y.as_ref().map(|(key, values)| json!({"key": key, "values": values})),
        "metric": ranking,
        "cells": cells.iter().map(describe).collect::<Vec<_>>(),
        "best": best.map(describe),
        "dsr": best.and_then(deflated),
        "dsr_base": base_cell.and_then(deflated),
        "pbo": pbo.map(|p| p.to_json()),
        "base_params": prep.params,
        "best_run_key": best_run_key,
        "reproducibility": reproducibility,
        "elapsed_ms": t0.elapsed().as_secs_f64() * 1000.0,
        "combinations": total,
        "mode": mode,
        "split": cut.map(|c| json!({"index": c, "time": ts[c]})),
        "log": log.entries(),
        "bars": prep.df.len(),
    }))
}
