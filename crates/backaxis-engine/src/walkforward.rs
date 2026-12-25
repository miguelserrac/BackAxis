//! Walk-forward analysis: parameters are optimized on each training window and judged on the
//! unseen window that follows.

use std::time::Instant;

use serde_json::{json, Map, Value};

use crate::backtest::{prepare, reproducibility, run_core};
use crate::error::{Error, Result};
use crate::host::Host;
use crate::i18n::num;
use crate::logbook::RunLog;
use crate::metrics::{self, metric};
use crate::num::{mean, py_repr, rounded};
use crate::optimizer::{best_cell, grid_too_large, ranking_metric, Axes, Grid, MAX_COMBINATIONS};
use crate::schemas::WalkForwardRequest;
use crate::window::pct_change;
use crate::{jobs, tr};

/// `(train_start, test_start, test_end)` of each fold; the test windows tile the tail of the data.
pub fn fold_bounds(n: usize, folds: usize, train_ratio: f64, anchored: bool) -> Vec<(usize, usize, usize)> {
    // The first training window has `train_ratio` of a fold block.
    let test_len = (n as f64 * (1.0 - train_ratio) / (folds as f64 * (1.0 - train_ratio) + train_ratio)) as usize;
    let train_len = (test_len as f64 * train_ratio / (1.0 - train_ratio)) as usize;
    (0..folds)
        .filter_map(|k| {
            let start = train_len + k * test_len;
            let end = n.min(start + test_len);
            let usable = end >= start + 10 && start >= 30;
            usable.then(|| (if anchored { 0 } else { start.saturating_sub(train_len) }, start, end))
        })
        .collect()
}

pub fn walk_forward(host: &dyn Host, req: &WalkForwardRequest, max_workers: Option<usize>) -> Result<Value> {
    let log = RunLog::default();
    let prep = prepare(host, &req.base, &log)?;
    let (df, strategy, cfg) = (&prep.df, &prep.strategy, &prep.cfg);
    let initial = cfg.initial_capital;
    let axes = Axes::new(strategy, &req.x, req.y.as_ref())?;
    if axes.len() * req.folds > MAX_COMBINATIONS * 4 {
        return Err(grid_too_large(axes.len() * req.folds, MAX_COMBINATIONS * 4));
    }
    let ranking = ranking_metric(&req.metric);
    let combos = axes.combos(&prep.params);
    let bounds = fold_bounds(df.len(), req.folds, req.train_ratio, req.mode == "anchored");
    if bounds.is_empty() {
        return Err(Error::Value(tr!("Not enough data for {n} walk-forward folds", n = req.folds)));
    }
    jobs::set_total(bounds.len() * (combos.len() + 1));
    let t0 = Instant::now();
    let mut folds = Vec::new();
    let mut stitched: Vec<(i64, f64)> = Vec::new();
    let (mut is_growth, mut oos_growth) = (Vec::new(), Vec::new());
    for (i, &(train_start, test_start, test_end)) in bounds.iter().enumerate() {
        let k = i + 1;
        jobs::checkpoint()?;
        // In-sample: only data up to the end of the training window.
        let train = df.slice(train_start, test_start);
        let train_ctx = prep.ctx.slice(train_start, test_start);
        let grid = Grid { df: &train, strategy, cfg, ctx: &train_ctx, ppy: prep.ppy, cut: None, stats: false };
        let (cells, _) = grid.run(&combos, max_workers)?;
        let Some(best) = best_cell(&cells, ranking) else {
            log.warn(tr!("Fold {k}: no valid parameter combination", k = k));
            continue;
        };
        let best_metric = |name: &str| best.metrics.as_ref().and_then(|m| metric(m, name));
        // Out-of-sample: run on all the history up to the end of the test window, so indicators
        // warm up on past data, and keep the returns of the test window.
        let hist = df.slice(0, test_end);
        let ctx = prep.ctx.slice(0, test_end);
        let run = run_core(&hist, strategy, &strategy.resolve_params(&best.params)?, cfg, &ctx, prep.ppy)?;
        jobs::progress(1, Some(&format!("fold {k}/{}", bounds.len())));
        let segment = test_start - 1..test_end;
        let equity = &run.sim.equity[segment.clone()];
        let closes = &hist.close[segment.clone()];
        stitched.extend(hist.ts[test_start..].iter().copied().zip(pct_change(equity).into_iter().skip(1)));
        let rebase = |v: &[f64]| v.iter().map(|x| x / v[0] * initial).collect::<Vec<_>>();
        let trades: Vec<_> =
            run.sim.trades.iter().filter(|t| (test_start..test_end).contains(&t.entry_index)).collect();
        let oos = metrics::compute(&metrics::Input {
            ts: &hist.ts[segment],
            equity: &rebase(equity),
            benchmark: &rebase(closes),
            trades: &trades,
            initial_capital: initial,
            position: None,
            ppy: Some(prep.ppy),
        });
        if let (Some(a), Some(b)) = (best_metric("cagr_pct"), metric(&oos, "cagr_pct")) {
            is_growth.push(a);
            oos_growth.push(b);
        }
        let mut params = Map::new();
        for key in std::iter::once(axes.x.0).chain(axes.y.as_ref().map(|y| y.0)) {
            params.insert(key.into(), best.params[key].clone());
        }
        let text = |v: Option<f64>| num(v.unwrap_or(0.0), 2);
        log.info(tr!(
            "Fold {k}: best {params} · IS {metric} {is_v} · OOS {oos_v}",
            k = k,
            params = py_repr(&json!(params)),
            metric = ranking,
            is_v = text(best_metric(ranking)),
            oos_v = text(metric(&oos, ranking))
        ));
        let is = |name: &str| best.metrics.as_ref().and_then(|m| m.get(name)).cloned();
        folds.push(json!({
            "fold": k,
            "train": [df.ts[train_start], df.ts[test_start - 1]],
            "test": [df.ts[test_start], df.ts[test_end - 1]],
            "params": params,
            "is_metric": is(ranking),
            "oos_metric": oos.get(ranking),
            "is_return_pct": is("total_return_pct"),
            "oos_return_pct": oos.get("total_return_pct"),
            "oos_trades": oos.get("total_trades"),
        }));
    }
    if stitched.is_empty() {
        return Err(Error::Value(tr!("Walk-forward produced no out-of-sample segments")));
    }

    let ts: Vec<i64> = stitched.iter().map(|x| x.0).collect();
    let mut growth = 1.0;
    let equity: Vec<f64> = stitched
        .iter()
        .map(|(_, r)| {
            growth *= 1.0 + r;
            growth * initial
        })
        .collect();
    let base = df.close[bounds[0].1 - 1];
    let bench: Vec<f64> =
        ts.iter().map(|t| df.ts.binary_search(t).map_or(f64::NAN, |i| df.close[i] / base * initial)).collect();
    let summary = metrics::compute(&metrics::Input {
        ts: &ts,
        equity: &equity,
        benchmark: &bench,
        trades: &[],
        initial_capital: initial,
        position: None,
        ppy: Some(prep.ppy),
    });
    // Efficiency: annualized out-of-sample growth relative to the in-sample one. The ratio means
    // nothing when the optimized parameters already lose money in sample.
    let wfe = (!is_growth.is_empty() && mean(&is_growth) > 0.0).then(|| mean(&oos_growth) / mean(&is_growth) * 100.0);
    let elapsed = t0.elapsed().as_secs_f64();
    log.success(tr!(
        "Walk-forward: {n} folds in {seconds}s · WFE {wfe}",
        n = folds.len(),
        seconds = num(elapsed, 2),
        wfe = wfe.map_or("—".into(), |w| num(w, 1) + "%")
    ));
    Ok(json!({
        "metric": ranking,
        "mode": req.mode,
        "folds": folds,
        "wfe_pct": wfe,
        "metrics": summary,
        "equity": {"t": ts, "v": rounded(&equity, 2), "b": rounded(&bench, 2)},
        "reproducibility": reproducibility(&prep, &req.base),
        "elapsed_ms": elapsed * 1000.0,
        "log": log.entries(),
    }))
}
