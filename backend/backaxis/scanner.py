"""Signal scanner: the current signal of one or more strategies on a list of assets.

For every asset the scanner loads a recent window of candles (served from the
SQLite cache, downloading only the missing tail), keeps the **last closed bar**
(a bar whose period has ended; the still-forming bar is dropped) and evaluates
each strategy on it exactly as the backtester would at that close:

* ``long_entry`` / ``short_entry``: the strategy would queue an entry for the
  next open,
* ``exit``: the strategy would close an open position at the next open,
* ``none``: no signal on that bar.

Each row also reports the trend regime (close vs. EMA(N)), whether the signal
agrees with that regime, and whether the candles came from the cache, the
network or the offline cache. Work is split per asset, reports progress and
honours job cancellation.
"""

from __future__ import annotations

import contextvars
import math
import time
from concurrent.futures import FIRST_COMPLETED, ThreadPoolExecutor, wait
from datetime import datetime, timedelta, timezone

import numpy as np
import pandas as pd

from . import indicators as ind
from . import jobs
from .assets import profile
from .data import MarketData
from .data.cache import to_unix
from .data.providers import TIMEFRAMES, detect_source, normalize_symbol
from .i18n import num, tr
from .logbook import RunLog
from .registry import resolve
from .schemas import ScanRequest

SIGNALS = ("long_entry", "short_entry", "exit", "none")
MAX_WORKERS = 4


def last_closed(df: pd.DataFrame, timeframe: str, now: datetime | None = None) -> pd.DataFrame:
    """Drops the still-forming bar: a bar is closed once ``open time + bar length <= now``."""
    if df.empty:
        return df
    now = now or datetime.now(timezone.utc)
    bar = TIMEFRAMES[timeframe]
    last_open = df.index[-1].to_pydatetime()
    if last_open + timedelta(seconds=bar) > now:
        return df.iloc[:-1]
    return df


def _start_for(timeframe: str, bars: int, continuous: bool, now: datetime | None = None) -> datetime:
    seconds = TIMEFRAMES[timeframe] * bars
    factor = 1.15 if continuous else (7 / 5) * 1.25  # weekends and holidays on session markets
    if timeframe in ("15m", "1h", "4h") and not continuous:
        factor *= 3.5  # roughly 6.5 trading hours a day
    return (now or datetime.now(timezone.utc)) - timedelta(seconds=seconds * factor)


def classify_signal(signals, i: int, direction: str = "long") -> str:
    """Signal at bar ``i`` for the traded direction, exactly as the backtester reads it:
    long-only ignores short entries (a bearish cross is an exit), short-only ignores
    long entries, and both directions report entries before exits."""
    def at(series) -> bool:
        return series is not None and bool(np.asarray(series)[i])

    long_ok = direction in ("long", "both")
    short_ok = direction in ("short", "both")
    if long_ok and at(signals.entries):
        return "long_entry"
    if short_ok and at(signals.short_entries):
        return "short_entry"
    if (long_ok and at(signals.exits)) or (short_ok and at(signals.short_exits)):
        return "exit"
    return "none"


def regime_of(close: pd.Series, period: int) -> tuple[str | None, float | None]:
    if len(close) < period:
        return None, None
    ema = float(ind.ema(close, period).iloc[-1])
    if not math.isfinite(ema):
        return None, None
    return ("bull" if float(close.iloc[-1]) >= ema else "bear"), ema


def run_scan(md: MarketData, req: ScanRequest, store=None, symbols: list[str] | None = None,
             now: datetime | None = None) -> dict:
    log = RunLog()
    t0 = time.perf_counter()
    syms = list(dict.fromkeys(normalize_symbol(s) for s in (symbols or req.symbols) if s.strip()))
    if not syms:
        raise ValueError(tr("Add at least one symbol to scan"))
    strategies = []
    for choice in req.strategies:
        strat = resolve(choice.strategy, store, choice.custom_spec)
        params = strat.resolve_params(choice.params)
        err = strat.validate(params)
        if err:
            raise ValueError(tr(err))
        strategies.append((choice, strat, params))
    job = jobs.current()
    if job is not None:
        job.set_total(len(syms))
    ctx_vars = contextvars.copy_context()

    def scan_symbol(sym: str) -> list[dict]:
        slog = RunLog()
        prof = profile(sym)
        base = {"symbol": sym, "timeframe": req.timeframe, "asset_class": prof.asset_class}
        if job is not None and job.cancelled:
            return []
        try:
            static = detect_source(sym) in ("csv", "demo")  # fixed datasets: scan their latest bars
            start = datetime(1970, 1, 2, tzinfo=timezone.utc) if static else _start_for(
                req.timeframe, req.lookback_bars, prof.asset_class == "crypto", now)
            df = md.get_candles(sym, req.timeframe, start, None, log=slog, adjustment=req.price_adjustment)
            df = last_closed(df, req.timeframe, now).iloc[-req.lookback_bars:]
            if len(df) < 30:
                raise ValueError(tr("Not enough closed bars for {symbol}", symbol=sym))
        except Exception as exc:  # per-asset failures never fail the scan
            return [base | {"strategy": c.strategy, "strategy_name": s.name, "ok": False, "error": str(exc)}
                    for c, s, _ in strategies]
        finally:
            if job is not None:
                job.advance(1, sym)
        source = "offline" if slog.flags.get("offline") else ("network" if sym in slog.flags.get("downloaded", []) else "cache")
        close = df["close"]
        regime, ema = regime_of(close, req.trend_ema)
        bar_time = int(to_unix(df.index[-1:])[0])
        rows = []
        for choice, strat, params in strategies:
            row = base | {"strategy": choice.strategy, "strategy_name": strat.name, "params": params,
                          "bar_time": bar_time, "close": float(close.iloc[-1]), "source": source,
                          "regime": regime, "ema": ema, "bars": len(df)}
            try:
                ctx: dict = {}
                if strat.needs_benchmark:
                    b = md.get_candles(prof.benchmark, req.timeframe, start, None, log=slog)["close"]
                    ctx["benchmark_close"] = b.reindex(b.index.union(df.index)).ffill().reindex(df.index)
                sig = strat.run(df, params, ctx)
                signal = classify_signal(sig, len(df) - 1, req.direction)
                aligned = None
                if signal == "long_entry" and regime:
                    aligned = regime == "bull"
                elif signal == "short_entry" and regime:
                    aligned = regime == "bear"
                rows.append(row | {"ok": True, "signal": signal, "regime_aligned": aligned})
            except Exception as exc:  # noqa: BLE001
                rows.append(row | {"ok": False, "error": str(exc)})
        return rows

    pool = ThreadPoolExecutor(max_workers=min(MAX_WORKERS, len(syms)))
    try:
        futures = [pool.submit(lambda s=s: ctx_vars.copy().run(scan_symbol, s)) for s in syms]
        pending = set(futures)
        while pending:
            jobs.checkpoint()
            _, pending = wait(pending, timeout=0.2, return_when=FIRST_COMPLETED)
        rows = [r for f in futures for r in f.result()]
    finally:
        pool.shutdown(wait=False, cancel_futures=True)
    jobs.checkpoint()

    active = sum(1 for r in rows if r.get("ok") and r.get("signal") != "none")
    errors = sum(1 for r in rows if not r.get("ok"))
    log.success(tr("Scanner: {n} assets · {k} strategies · {a} active signals · {e} errors · {s}s",
                   n=len(syms), k=len(strategies), a=active, e=errors, s=num(time.perf_counter() - t0, 2)))
    return {
        "rows": rows,
        "scanned_at": int(time.time()),
        "timeframe": req.timeframe,
        "strategies": [{"id": c.strategy, "name": s.name} for c, s, _ in strategies],
        "symbols": syms,
        "active": active,
        "errors": errors,
        "elapsed_ms": (time.perf_counter() - t0) * 1000,
        "log": log.entries,
    }
