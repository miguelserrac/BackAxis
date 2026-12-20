"""Parallel grid search over strategy parameters.

Market data is loaded once, shipped to each worker process a single time (via the
pool initializer), and every parameter combination is evaluated on all CPU cores
with ``concurrent.futures.ProcessPoolExecutor``.
"""

from __future__ import annotations

import itertools
import multiprocessing
import os
import time
from concurrent.futures import ProcessPoolExecutor, ThreadPoolExecutor
from typing import Any

import pandas as pd

from .backtest import run_core
from .data import MarketData
from .engine import EngineConfig
from .i18n import num, tr
from .logbook import RunLog
from .schemas import OptimizeRequest
from .strategies import get_strategy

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


def _init_worker(df: pd.DataFrame, strategy_id: str, cfg: EngineConfig) -> None:
    _WORKER["df"] = df
    _WORKER["strategy"] = strategy_id
    _WORKER["cfg"] = cfg


def _evaluate(params: dict) -> dict:
    return evaluate(_WORKER["df"], _WORKER["strategy"], _WORKER["cfg"], params)


def evaluate(df: pd.DataFrame, strategy_id: str, cfg: EngineConfig, params: dict) -> dict:
    strategy = get_strategy(strategy_id)
    resolved = strategy.resolve_params(params)
    if strategy.validate(resolved):
        return {"params": params, "valid": False}
    try:
        _, _, m = run_core(df, strategy_id, resolved, cfg)
    except Exception as exc:  # pragma: no cover - defensive
        return {"params": params, "valid": False, "error": str(exc)}
    return {"params": params, "valid": True, "metrics": {k: m.get(k) for k in CELL_METRICS}}


def _cast(strategy_id: str, key: str, values: list[float]) -> list[Any]:
    spec = next((p for p in get_strategy(strategy_id).params if p.key == key), None)
    if spec is None:
        raise ValueError(tr("Strategy has no parameter '{key}'", key=key))
    if spec.type == "choice":
        raise ValueError(tr("Parameter '{key}' is not numeric", key=key))
    if spec.type == "int":
        return sorted({int(round(v)) for v in values})
    return sorted({round(float(v), 6) for v in values})


def run_optimization(md: MarketData, req: OptimizeRequest, max_workers: int | None = None) -> dict:
    log = RunLog()
    base = req.base
    strategy = get_strategy(base.strategy)
    xs = _cast(base.strategy, req.x.key, req.x.values())
    ys = _cast(base.strategy, req.y.key, req.y.values()) if req.y else [None]
    total = len(xs) * len(ys)
    if total == 0:
        raise ValueError(tr("Empty parameter grid"))
    if total > MAX_COMBINATIONS:
        raise ValueError(tr("Grid too large ({total} combinations, max {max})", total=total, max=MAX_COMBINATIONS))

    df = md.get_candles(base.symbol, base.timeframe, base.start, base.end, log=log)
    cfg = base.engine_config()
    base_params = strategy.resolve_params(base.params)
    combos = []
    for x, y in itertools.product(xs, ys):
        p = dict(base_params)
        p[req.x.key] = x
        if req.y is not None:
            p[req.y.key] = y
        combos.append(p)

    workers = max_workers or max(1, min(8, (os.cpu_count() or 2) - 1))
    t0 = time.perf_counter()
    mode = tr("serial")
    if total <= SERIAL_THRESHOLD or workers == 1:
        results = [evaluate(df, base.strategy, cfg, p) for p in combos]
    else:
        chunk = max(1, total // (workers * 4))
        try:
            with ProcessPoolExecutor(max_workers=workers, mp_context=multiprocessing.get_context("spawn"),
                                     initializer=_init_worker,
                                     initargs=(df, base.strategy, cfg)) as pool:
                results = list(pool.map(_evaluate, combos, chunksize=chunk))
            mode = tr("{n} processes", n=workers)
        except Exception as exc:  # e.g. restricted environments without process spawning
            log.warn(tr("Process pool unavailable ({error}); falling back to threads", error=exc))
            with ThreadPoolExecutor(max_workers=workers) as pool:
                results = list(pool.map(lambda p: evaluate(df, base.strategy, cfg, p), combos))
            mode = tr("{n} threads", n=workers)
    elapsed = time.perf_counter() - t0
    log.success(tr("Evaluated {total} combinations in {seconds}s ({mode})", total=total, seconds=num(elapsed, 2), mode=mode))

    cells = []
    for r in results:
        cell = {"x": r["params"][req.x.key], "valid": r["valid"]}
        if req.y is not None:
            cell["y"] = r["params"][req.y.key]
        if r["valid"]:
            cell["metrics"] = r["metrics"]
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
        "base_params": base_params,
        "elapsed_ms": elapsed * 1000.0,
        "combinations": total,
        "mode": mode,
        "log": log.entries,
        "bars": len(df),
    }
