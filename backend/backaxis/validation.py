"""Statistical validation: walk-forward analysis and Monte Carlo simulation."""

from __future__ import annotations

import math
import secrets
import time

import numpy as np
import pandas as pd

from . import jobs
from .backtest import prepare, run_backtest, run_core
from .data import MarketData
from .data.cache import to_unix
from .i18n import num, tr
from .logbook import RunLog
from .metrics import compute_metrics
from .optimizer import CELL_METRICS, MAX_COMBINATIONS, build_combos, cast_values, run_grid
from .registry import descriptor
from .schemas import MonteCarloRequest, WalkForwardRequest


def _fold_bounds(n: int, folds: int, train_ratio: float, mode: str) -> list[tuple[int, int, int]]:
    """(train_start, test_start, test_end) index triples; test windows tile the tail of the data."""
    # Choose a test length so that the first train window has `train_ratio` of a fold block.
    test_len = int(n * (1 - train_ratio) / (folds * (1 - train_ratio) + train_ratio))
    train_len = int(test_len * train_ratio / (1 - train_ratio))
    out = []
    for k in range(folds):
        test_start = train_len + k * test_len
        test_end = min(n, test_start + test_len)
        if test_end - test_start < 10 or test_start < 30:
            continue
        train_start = 0 if mode == "anchored" else max(0, test_start - train_len)
        out.append((train_start, test_start, test_end))
    return out


def walk_forward(md: MarketData, req: WalkForwardRequest, store=None, max_workers: int | None = None) -> dict:
    log = RunLog()
    base = req.base
    prep = prepare(md, base, store, log)
    df, strategy, cfg = prep.df, prep.strategy, prep.cfg
    xs = cast_values(strategy, req.x.key, req.x.values())
    ys = cast_values(strategy, req.y.key, req.y.values()) if req.y else [None]
    if len(xs) * len(ys) * req.folds > MAX_COMBINATIONS * 4:
        raise ValueError(tr("Grid too large ({total} combinations, max {max})", total=len(xs) * len(ys) * req.folds, max=MAX_COMBINATIONS * 4))
    metric = req.metric if req.metric in CELL_METRICS else "sharpe"
    combos = build_combos(prep.params, req.x.key, xs, req.y.key if req.y else None, ys)
    desc = descriptor(strategy, store, base.custom_spec)
    bounds = _fold_bounds(len(df), req.folds, req.train_ratio, req.mode)
    if not bounds:
        raise ValueError(tr("Not enough data for {n} walk-forward folds", n=req.folds))

    job = jobs.current()
    if job is not None:
        job.set_total(len(bounds) * (len(combos) + 1))
    t0 = time.perf_counter()
    folds = []
    oos_returns: list[pd.Series] = []
    is_ann, oos_ann = [], []
    for k, (tr_s, te_s, te_e) in enumerate(bounds, start=1):
        jobs.checkpoint()
        train = df.iloc[tr_s:te_s]
        # In-sample: optimize using only data available up to the end of the train window.
        results, mode = run_grid(train, strategy, desc, cfg, combos, prep.ctx, prep.ppy, None, max_workers, log)
        valid = [r for r in results if r["valid"] and r["metrics"].get(metric) is not None]
        if not valid:
            log.warn(tr("Fold {k}: no valid parameter combination", k=k))
            continue
        best = max(valid, key=lambda r: r["metrics"][metric])
        params = strategy.resolve_params(best["params"])
        # Out-of-sample: run the chosen parameters on all history up to the end of the test
        # window (indicators warm up on past data only) and keep the test-window returns.
        hist = df.iloc[:te_e]
        _, sim, _ = run_core(hist, strategy, params, cfg, prep.ctx, prep.ppy)
        jobs.progress(1, f"fold {k}/{len(bounds)}")
        seg = sim.equity.iloc[te_s - 1 : te_e]
        r = seg.pct_change().iloc[1:]
        oos_returns.append(r)
        oos_eq = seg / seg.iloc[0] * cfg.initial_capital
        bench = hist["close"].iloc[te_s - 1 : te_e]
        oos_tr = [t for t in sim.trades if te_s <= t.entry_index < te_e]
        m_oos = compute_metrics(oos_eq, bench / bench.iloc[0] * cfg.initial_capital, oos_tr, cfg.initial_capital, None, prep.ppy)
        is_cagr = best["metrics"].get("cagr_pct")
        if is_cagr is not None and m_oos.get("cagr_pct") is not None:
            is_ann.append(is_cagr)
            oos_ann.append(m_oos["cagr_pct"])
        folds.append(
            {
                "fold": k,
                "train": [int(df.index[tr_s].timestamp()), int(df.index[te_s - 1].timestamp())],
                "test": [int(df.index[te_s].timestamp()), int(df.index[te_e - 1].timestamp())],
                "params": {req.x.key: best["params"][req.x.key], **({req.y.key: best["params"][req.y.key]} if req.y else {})},
                "is_metric": best["metrics"].get(metric),
                "oos_metric": m_oos.get(metric),
                "is_return_pct": best["metrics"].get("total_return_pct"),
                "oos_return_pct": m_oos.get("total_return_pct"),
                "oos_trades": m_oos.get("total_trades"),
            }
        )
        log.info(tr("Fold {k}: best {params} · IS {metric} {is_v} · OOS {oos_v}", k=k, params=folds[-1]["params"], metric=metric,
                    is_v=num(best["metrics"][metric] or 0, 2), oos_v=num(m_oos.get(metric) or 0, 2)))
    if not oos_returns:
        raise ValueError(tr("Walk-forward produced no out-of-sample segments"))

    stitched = pd.concat(oos_returns)
    stitched = stitched[~stitched.index.duplicated(keep="first")]
    equity = (1 + stitched).cumprod() * cfg.initial_capital
    first_test = bounds[0][1]
    bench_close = df["close"].reindex(equity.index)
    bench = bench_close / df["close"].iloc[first_test - 1] * cfg.initial_capital
    metrics = compute_metrics(equity, bench, [], cfg.initial_capital, None, prep.ppy)
    # Walk-forward efficiency: annualized OOS performance relative to annualized IS performance.
    wfe = None
    if is_ann and np.mean(is_ann) != 0:
        wfe = float(np.mean(oos_ann) / np.mean(is_ann) * 100.0)
    elapsed = time.perf_counter() - t0
    log.success(tr("Walk-forward: {n} folds in {seconds}s · WFE {wfe}%", n=len(folds), seconds=num(elapsed, 2), wfe=num(wfe or 0, 1)))
    return {
        "metric": metric,
        "mode": req.mode,
        "folds": folds,
        "wfe_pct": wfe,
        "metrics": metrics,
        "equity": {"t": to_unix(equity.index).tolist(), "v": np.round(equity.to_numpy(), 2).tolist(),
                   "b": np.round(bench.to_numpy(), 2).tolist()},
        "elapsed_ms": elapsed * 1000,
        "log": log.entries,
    }


def _max_dd(paths: np.ndarray) -> np.ndarray:
    peak = np.maximum.accumulate(paths, axis=1)
    return (paths / peak - 1.0).min(axis=1)


#: Monte Carlo paths generated between cancellation checks.
MC_BATCH = 100


def _batched(iterations: int, make) -> np.ndarray:
    """Generates ``iterations`` rows in batches, checking for cancellation between them."""
    parts = []
    done = 0
    while done < iterations:
        jobs.checkpoint()
        size = min(MC_BATCH, iterations - done)
        parts.append(make(size))
        done += size
        jobs.progress(size)
    return np.concatenate(parts, axis=0)


def monte_carlo(md: MarketData, req: MonteCarloRequest, store=None) -> dict:
    log = RunLog()
    t0 = time.perf_counter()
    job = jobs.current()
    if job is not None:
        job.set_total(req.iterations + 1)
    res = run_backtest(md, req.base, store)
    jobs.progress(1)
    jobs.checkpoint()
    # A fixed seed reproduces the paths exactly; without one a seed is drawn and reported.
    seed = int(req.seed) if req.seed is not None else int(secrets.randbelow(2**31 - 1))
    rng = np.random.default_rng(seed)
    trades = res["trades"]
    init = req.base.initial_capital
    if req.method == "returns_bootstrap":
        eq = np.asarray(res["equity"], dtype=float)
        r = eq[1:] / eq[:-1] - 1.0
        r = r[np.isfinite(r)]
        if len(r) < 20:
            raise ValueError(tr("Not enough data for Monte Carlo"))
        block = 5  # stationary-ish block bootstrap keeps short-term autocorrelation
        n_blocks = math.ceil(len(r) / block)
        def blocks(size: int) -> np.ndarray:
            starts = rng.integers(0, len(r) - block + 1, size=(size, n_blocks))
            idx = (starts[:, :, None] + np.arange(block)[None, None, :]).reshape(size, -1)[:, : len(r)]
            return r[idx]

        sample = _batched(req.iterations, blocks)
        unit = "bars"
    else:
        # Per-trade return on account equity at entry, so resampled paths compound correctly.
        pnl = np.array([t["pnl"] for t in trades], dtype=float)
        if len(pnl) < 5:
            raise ValueError(tr("Monte Carlo needs at least 5 trades"))
        eq_entry = np.array([t.get("equity_at_entry") or init for t in trades], dtype=float)
        frac = pnl / np.maximum(eq_entry, 1e-9)
        if req.method == "trades_shuffle":
            sample = _batched(req.iterations, lambda size: np.array([rng.permutation(frac) for _ in range(size)]))
        else:
            sample = _batched(req.iterations, lambda size: frac[rng.integers(0, len(frac), size=(size, len(frac)))])
        unit = "trades"
    sample = np.clip(sample, -0.999, None)
    paths = init * np.cumprod(1.0 + sample, axis=1)
    paths = np.concatenate([np.full((req.iterations, 1), init), paths], axis=1)
    final = paths[:, -1] / init - 1.0
    mdd = _max_dd(paths)
    steps = paths.shape[1]
    keep = np.unique(np.linspace(0, steps - 1, min(steps, 240)).astype(int))
    pct = np.percentile(paths[:, keep], [5, 25, 50, 75, 95], axis=0)
    thr = req.ruin_threshold_pct / 100.0

    def hist(values: np.ndarray, bins: int = 30) -> list[dict]:
        counts, edges = np.histogram(values * 100.0, bins=bins)
        return [{"x0": float(edges[i]), "x1": float(edges[i + 1]), "n": int(counts[i])} for i in range(len(counts))]

    original_dd = res["metrics"]["max_drawdown_pct"]
    out = {
        "method": req.method,
        "iterations": req.iterations,
        "seed": seed,
        "reproducibility": (res.get("reproducibility") or {}) | {"seed": seed},
        "unit": unit,
        "steps": [int(k) for k in keep],
        "fan": {f"p{p}": np.round(row, 2).tolist() for p, row in zip((5, 25, 50, 75, 95), pct)},
        "final_return": {
            "p5": float(np.percentile(final, 5) * 100), "p50": float(np.percentile(final, 50) * 100),
            "p95": float(np.percentile(final, 95) * 100), "mean": float(final.mean() * 100), "hist": hist(final),
        },
        "max_drawdown": {
            "p5": float(np.percentile(mdd, 5) * 100), "p50": float(np.percentile(mdd, 50) * 100),
            "p95": float(np.percentile(mdd, 95) * 100), "hist": hist(mdd),
        },
        "prob_loss_pct": float((final < 0).mean() * 100),
        "prob_ruin_pct": float((mdd <= -thr).mean() * 100),
        "prob_final_below_pct": float((final <= -thr).mean() * 100),
        "ruin_threshold_pct": req.ruin_threshold_pct,
        "original": {"return_pct": res["metrics"]["total_return_pct"], "max_drawdown_pct": original_dd},
        "elapsed_ms": (time.perf_counter() - t0) * 1000,
    }
    log.success(tr("Monte Carlo: {n} paths · P(drawdown ≤ -{thr}%) = {p}%", n=req.iterations, thr=num(req.ruin_threshold_pct), p=num(out["prob_ruin_pct"], 1)))
    out["log"] = log.entries
    return out
