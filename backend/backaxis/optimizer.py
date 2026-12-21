"""Parallel grid search over strategy parameters.

Market data is loaded once, shipped to each worker process a single time (pool
initializer) and every parameter combination is evaluated on all CPU cores with
``concurrent.futures.ProcessPoolExecutor``. When an out-of-sample split is set,
each cell reports in-sample metrics (used for ranking) and out-of-sample metrics.

Work is submitted in chunks and collected as it completes, so the running job
reports real progress and can be cancelled: pending chunks are dropped and the
worker processes are terminated instead of finishing the whole grid.
"""

from __future__ import annotations

import itertools
import multiprocessing
import os
import time
from concurrent.futures import FIRST_COMPLETED, ProcessPoolExecutor, ThreadPoolExecutor, wait
from typing import Any

import pandas as pd

from . import analytics, jobs
from .backtest import prepare, run_core
from .data import MarketData
from .engine import EngineConfig
from .i18n import num, tr
from .logbook import RunLog
from .registry import descriptor, from_descriptor
from .schemas import OptimizeRequest

MAX_COMBINATIONS = 2500
SERIAL_THRESHOLD = 24
CELL_METRICS = (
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
)

_WORKER: dict[str, Any] = {}


def _init_worker(df: pd.DataFrame, desc: tuple, cfg: EngineConfig, ctx: dict, ppy: float, cut: int | None) -> None:
    _WORKER.update(df=df, strategy=from_descriptor(desc), cfg=cfg, ctx=ctx, ppy=ppy, cut=cut)


def _evaluate(params: dict) -> dict:
    w = _WORKER
    return evaluate(w["df"], w["strategy"], w["cfg"], params, w["ctx"], w["ppy"], w["cut"])


def _evaluate_chunk(chunk: list[dict]) -> list[dict]:
    return [_evaluate(p) for p in chunk]


#: Seconds between cancellation checks while waiting for workers.
POLL_S = 0.2


def _collect(pool, fn, chunks: list[list[dict]], total: int) -> list[dict]:
    """Submits every chunk, collects results in order and honours cancellation."""
    futures = {pool.submit(fn, ch): k for k, ch in enumerate(chunks)}
    results: list[list[dict] | None] = [None] * len(chunks)
    pending = set(futures)
    while pending:
        jobs.checkpoint()
        done, pending = wait(pending, timeout=POLL_S, return_when=FIRST_COMPLETED)
        for fut in done:
            k = futures[fut]
            results[k] = fut.result()
            jobs.progress(len(chunks[k]))
    jobs.checkpoint()
    return [r for chunk in results for r in (chunk or [])]


def evaluate(df, strategy, cfg: EngineConfig, params: dict, ctx: dict | None = None, ppy: float | None = None,
             cut: int | None = None) -> dict:
    resolved = strategy.resolve_params(params)
    if strategy.validate(resolved):
        return {"params": params, "valid": False}
    try:
        _, sim, m = run_core(df, strategy, resolved, cfg, ctx, ppy)
    except Exception as exc:  # pragma: no cover - defensive
        return {"params": params, "valid": False, "error": str(exc)}
    out = {"params": params, "valid": True, "metrics": {k: m.get(k) for k in CELL_METRICS}}
    if cut is not None:
        split = analytics.split_metrics(sim.equity, sim.benchmark, sim.trades, sim.position, cut, cfg.initial_capital, ppy or cfg.periods_per_year)
        out["metrics"] = {k: split["is"].get(k) for k in CELL_METRICS}
        out["oos"] = {k: split["oos"].get(k) for k in CELL_METRICS}
    return out


def cast_values(strategy, key: str, values: list[float]) -> list[Any]:
    spec = next((p for p in strategy.params if p.key == key), None)
    if spec is None:
        raise ValueError(tr("Strategy has no parameter '{key}'", key=key))
    if spec.type == "choice":
        raise ValueError(tr("Parameter '{key}' is not numeric", key=key))
    if spec.type == "int":
        return sorted({int(round(v)) for v in values})
    return sorted({round(float(v), 6) for v in values})


def run_grid(df, strategy, desc: tuple, cfg: EngineConfig, combos: list[dict], ctx: dict, ppy: float,
             cut: int | None, max_workers: int | None, log: RunLog) -> tuple[list[dict], str]:
    total = len(combos)
    workers = max_workers or max(1, min(8, (os.cpu_count() or 2) - 1))
    if total <= SERIAL_THRESHOLD or workers == 1:
        out = []
        for p in combos:
            jobs.checkpoint()
            out.append(evaluate(df, strategy, cfg, p, ctx, ppy, cut))
            jobs.progress(1)
        return out, tr("serial")
    size = max(1, min(64, total // (workers * 4)))
    chunks = [combos[k : k + size] for k in range(0, total, size)]
    jobs.checkpoint()
    pool = None
    try:
        pool = ProcessPoolExecutor(max_workers=workers, mp_context=multiprocessing.get_context("spawn"),
                                   initializer=_init_worker, initargs=(df, desc, cfg, ctx, ppy, cut))
        res = _collect(pool, _evaluate_chunk, chunks, total)
        pool.shutdown(wait=True)
        return res, tr("{n} processes", n=workers)
    except jobs.JobCancelled:
        if pool is not None:
            jobs.terminate_pool(pool)
        raise
    except Exception as exc:  # e.g. restricted environments without process spawning
        if pool is not None:
            jobs.terminate_pool(pool)
        log.warn(tr("Process pool unavailable ({error}); falling back to threads", error=exc))
        tpool = ThreadPoolExecutor(max_workers=workers)
        try:
            res = _collect(tpool, lambda ch: [evaluate(df, strategy, cfg, p, ctx, ppy, cut) for p in ch], chunks, total)
        finally:
            tpool.shutdown(wait=False, cancel_futures=True)
        return res, tr("{n} threads", n=workers)


def build_combos(base_params: dict, xkey: str, xs: list, ykey: str | None, ys: list) -> list[dict]:
    combos = []
    for x, y in itertools.product(xs, ys):
        p = dict(base_params)
        p[xkey] = x
        if ykey is not None:
            p[ykey] = y
        combos.append(p)
    return combos


def run_optimization(md: MarketData, req: OptimizeRequest, max_workers: int | None = None, store=None) -> dict:
    log = RunLog()
    base = req.base
    prep = prepare(md, base, store, log)
    strategy = prep.strategy
    xs = cast_values(strategy, req.x.key, req.x.values())
    ys = cast_values(strategy, req.y.key, req.y.values()) if req.y else [None]
    total = len(xs) * len(ys)
    if total == 0:
        raise ValueError(tr("Empty parameter grid"))
    if total > MAX_COMBINATIONS:
        raise ValueError(tr("Grid too large ({total} combinations, max {max})", total=total, max=MAX_COMBINATIONS))

    cut = analytics.split_index(prep.df.index, base.oos_mode, base.oos_ratio, base.oos_date)
    if cut is not None:
        log.info(tr("Ranking on in-sample data only (split at {date})", date=prep.df.index[cut].strftime("%Y-%m-%d")))
    combos = build_combos(prep.params, req.x.key, xs, req.y.key if req.y else None, ys)
    desc = descriptor(strategy, store, base.custom_spec)
    job = jobs.current()
    if job is not None:
        job.set_total(total)
    t0 = time.perf_counter()
    results, mode = run_grid(prep.df, strategy, desc, prep.cfg, combos, prep.ctx, prep.ppy, cut, max_workers, log)
    elapsed = time.perf_counter() - t0
    log.success(tr("Evaluated {total} combinations in {seconds}s ({mode})", total=total, seconds=num(elapsed, 2), mode=mode))

    cells = []
    for r in results:
        cell = {"x": r["params"][req.x.key], "valid": r["valid"]}
        if req.y is not None:
            cell["y"] = r["params"][req.y.key]
        if r["valid"]:
            cell["metrics"] = r["metrics"]
            if "oos" in r:
                cell["oos"] = r["oos"]
        cells.append(cell)

    metric = req.metric if req.metric in CELL_METRICS else "sharpe"
    valid = [c for c in cells if c["valid"] and c["metrics"].get(metric) is not None]
    # Max drawdown is negative, so "highest" is also "best" for every metric.
    best = max(valid, key=lambda c: c["metrics"][metric]) if valid else None
    return {
        "x": {"key": req.x.key, "values": xs},
        "y": {"key": req.y.key, "values": ys} if req.y else None,
        "metric": metric,
        "cells": cells,
        "best": best,
        "base_params": prep.params,
        "elapsed_ms": elapsed * 1000.0,
        "combinations": total,
        "mode": mode,
        "split": None if cut is None else {"index": cut, "time": int(prep.df.index[cut].timestamp())},
        "log": log.entries,
        "bars": len(prep.df),
    }
