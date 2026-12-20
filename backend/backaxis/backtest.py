"""High level backtest orchestration and JSON serialization for the UI."""

from __future__ import annotations

import contextvars
import math
import time
from concurrent.futures import ThreadPoolExecutor

import numpy as np
import pandas as pd

from .data import MarketData
from .data.cache import to_unix
from .i18n import num, tr
from .engine import EngineConfig, SimulationResult, simulate
from .logbook import RunLog
from .metrics import compute_metrics, drawdown
from .schemas import BacktestRequest, CompareRequest
from .strategies import Signals, get_strategy


def run_core(df: pd.DataFrame, strategy_id: str, params: dict, cfg: EngineConfig) -> tuple[Signals, SimulationResult, dict]:
    strategy = get_strategy(strategy_id)
    signals = strategy.run(df, params)
    sim = simulate(df, signals.entries, signals.exits, cfg)
    metrics = compute_metrics(sim.equity, sim.benchmark, sim.trades, cfg.initial_capital, sim.position)
    return signals, sim, metrics


def _arr(values: pd.Series | np.ndarray, digits: int = 6) -> list[float | None]:
    a = np.asarray(values, dtype=np.float64)
    out = np.round(a, digits).tolist()
    return [None if (v is None or (isinstance(v, float) and not math.isfinite(v))) else v for v in out]


def _times(index: pd.DatetimeIndex) -> list[int]:
    return to_unix(index).tolist()


def serialize(df: pd.DataFrame, signals: Signals, sim: SimulationResult, metrics: dict) -> dict:
    dd = drawdown(sim.equity) * 100.0
    bench_dd = drawdown(sim.benchmark) * 100.0
    overlays = [
        {"name": o["name"], "color": o["color"], "style": o.get("style", "solid"), "values": _arr(o["series"])}
        for o in signals.overlays
    ]
    osc = None
    if signals.oscillator:
        osc = {
            "name": signals.oscillator["name"],
            "levels": signals.oscillator.get("levels", []),
            "lines": [
                {"name": ln["name"], "color": ln["color"], "values": _arr(ln["series"])}
                for ln in signals.oscillator["lines"]
            ],
            "histogram": _arr(signals.oscillator["histogram"]) if "histogram" in signals.oscillator else None,
        }
    return {
        "candles": {
            "t": _times(df.index),
            "o": _arr(df["open"]),
            "h": _arr(df["high"]),
            "l": _arr(df["low"]),
            "c": _arr(df["close"]),
            "v": _arr(df["volume"], 2),
        },
        "equity": _arr(sim.equity, 2),
        "benchmark": _arr(sim.benchmark, 2),
        "drawdown": _arr(dd, 3),
        "benchmark_drawdown": _arr(bench_dd, 3),
        "overlays": overlays,
        "oscillator": osc,
        "trades": [t.to_dict() for t in sim.trades],
        "metrics": metrics,
    }


def run_backtest(md: MarketData, req: BacktestRequest) -> dict:
    log = RunLog()
    t0 = time.perf_counter()
    strategy = get_strategy(req.strategy)
    params = strategy.resolve_params(req.params)
    log.info(tr("Backtest {symbol} · {timeframe} · {strategy} {params}", symbol=req.symbol, timeframe=req.timeframe, strategy=tr(strategy.name), params=params))
    df = md.get_candles(req.symbol, req.timeframe, req.start, req.end, refresh=req.refresh, log=log)
    t_data = time.perf_counter()
    cfg = req.engine_config()
    signals, sim, metrics = run_core(df, req.strategy, params, cfg)
    t_sim = time.perf_counter()
    log.info(
        tr(
            "Signals: {entries} entries / {exits} exits · commission {commission}% · slippage {slippage}%",
            entries=int(signals.entries.sum()), exits=int(signals.exits.sum()),
            commission=req.commission_pct, slippage=req.slippage_pct,
        )
    )
    log.success(
        tr(
            "{trades} trades · return {ret}% · data {data} ms · engine {engine} ms",
            trades=metrics["total_trades"], ret=num(metrics["total_return_pct"], 2),
            data=num(1000 * (t_data - t0)), engine=num(1000 * (t_sim - t_data), 1),
        )
    )
    out = serialize(df, signals, sim, metrics)
    out["request"] = req.model_dump() | {"params": params}
    out["strategy"] = strategy.describe()
    out["log"] = log.entries
    out["timing_ms"] = {"data": (t_data - t0) * 1000, "engine": (t_sim - t_data) * 1000}
    return out


def _resample_merge(curves: dict[str, pd.Series], max_points: int = 1500) -> list[dict]:
    frame = pd.concat(curves, axis=1).sort_index().ffill()
    if len(frame) > max_points:
        step = math.ceil(len(frame) / max_points)
        keep = np.r_[np.arange(0, len(frame) - 1, step), len(frame) - 1]
        frame = frame.iloc[keep]
    rows = []
    for ts, row in zip(_times(frame.index), frame.itertuples(index=False)):
        rec: dict = {"time": ts}
        for key, val in zip(frame.columns, row):
            rec[key] = None if (val is None or not math.isfinite(val)) else round(float(val), 3)
        rows.append(rec)
    return rows


def run_compare(md: MarketData, req: CompareRequest) -> dict:
    def one(i_run: tuple[int, BacktestRequest]) -> dict:
        i, run = i_run
        log = RunLog()
        strategy = get_strategy(run.strategy)
        params = strategy.resolve_params(run.params)
        label = run.label or f"{run.symbol} · {strategy.name.split()[0]}"
        try:
            df = md.get_candles(run.symbol, run.timeframe, run.start, run.end, log=log)
            _, sim, metrics = run_core(df, run.strategy, params, run.engine_config())
            growth = sim.equity / run.initial_capital * 100.0
            bench = sim.benchmark / sim.benchmark.iloc[0] * 100.0
            return {"key": f"s{i}", "label": label, "ok": True, "metrics": metrics, "growth": growth,
                    "bench": bench, "symbol": run.symbol, "strategy": strategy.name, "params": params,
                    "log": log.entries}
        except Exception as exc:  # report per-run failures without failing the batch
            return {"key": f"s{i}", "label": label, "ok": False, "error": str(exc), "symbol": run.symbol,
                    "strategy": strategy.name, "params": params, "log": log.entries}

    ctx = contextvars.copy_context()  # keep the request language inside worker threads
    with ThreadPoolExecutor(max_workers=min(6, len(req.runs))) as pool:
        results = list(pool.map(lambda item: ctx.copy().run(one, item), enumerate(req.runs)))

    curves: dict[str, pd.Series] = {}
    seen_bench: set[str] = set()
    for r in results:
        if r["ok"]:
            curves[r["key"]] = r.pop("growth")
            bench = r.pop("bench")
            if r["symbol"] not in seen_bench:
                seen_bench.add(r["symbol"])
                r["bench_key"] = f"bh_{r['key']}"
                curves[r["bench_key"]] = bench
    series = _resample_merge(curves) if curves else []
    return {"runs": results, "series": series}
