"""High level backtest orchestration and JSON serialization for the UI."""

from __future__ import annotations

import contextvars
import math
import time
from concurrent.futures import ThreadPoolExecutor
from dataclasses import dataclass, field, replace

import numpy as np
import pandas as pd

from . import analytics
from .assets import AssetProfile, market_timezone, periods_per_year, profile
from .data import MarketData
from .data.cache import to_unix
from .data.providers import TIMEFRAMES
from .data.quality import compact_summary, inspect_series
from .engine import SUB_TIMEFRAME, EngineConfig, SimulationResult, SubBarResolver, simulate
from .guard import warnings_for
from .i18n import num, tr
from .logbook import RunLog
from .metrics import compute_metrics, drawdown
from .metrics import periods_per_year as observed_ppy
from .registry import resolve
from .repro import reproducibility
from .schemas import BacktestRequest, CompareRequest
from .strategies import Signals, Strategy

EVENT_MESSAGES = {
    "daily_loss": "Circuit breaker: daily loss {loss}% reached, entries blocked until the next session",
    "dd_pause": "Circuit breaker: drawdown {drawdown}%, trading paused for {bars} bars",
    "dd_reduce_on": "Circuit breaker: drawdown {drawdown}%, position size halved",
    "dd_reduce_off": "Circuit breaker: drawdown recovered ({drawdown}%), full position size restored",
    "loss_streak": "Circuit breaker: {losses} consecutive losses, trading paused for {bars} bars",
    "kelly_warmup": "Kelly sizing: fewer than 10 closed trades, using the base position size",
    "risk_no_stop": "Risk sizing needs a stop-loss (% or ATR); falling back to percent sizing",
}
MAX_LOGGED_EVENTS = 40
#: Asset classes evaluated on today's listings, exposed to survivorship bias.
SURVIVORSHIP_CLASSES = ("equity", "index")
#: Context key carrying the lower-timeframe resolver (also shipped to optimizer workers).
RESOLVER_KEY = "intrabar_resolver"


@dataclass
class Prepared:
    df: pd.DataFrame
    strategy: Strategy
    params: dict
    ctx: dict
    profile: AssetProfile
    ppy: float
    cfg: EngineConfig
    bench_close: pd.Series
    log: RunLog = field(default_factory=RunLog)
    sub_timeframe: str | None = None


def align(series: pd.Series, index: pd.DatetimeIndex) -> pd.Series:
    """Align a series to another calendar using only past values (forward fill)."""
    union = series.index.union(index)
    return series.reindex(union).ffill().reindex(index)


def _benchmark_close(md: MarketData, symbol: str, req: BacktestRequest, df: pd.DataFrame, log: RunLog) -> pd.Series | None:
    try:
        b = md.get_candles(symbol, req.timeframe, req.start, req.end, log=log, adjustment=req.price_adjustment)
    except Exception as exc:  # benchmark is optional context: warn and continue
        log.warn(tr("Benchmark {symbol} unavailable: {error}", symbol=symbol, error=exc))
        return None
    return align(b["close"], df.index)


def prepare(md: MarketData, req: BacktestRequest, store=None, log: RunLog | None = None) -> Prepared:
    log = log or RunLog()
    strategy = resolve(req.strategy, store, req.custom_spec)
    params = strategy.resolve_params(req.params)
    df = md.get_candles(req.symbol, req.timeframe, req.start, req.end, refresh=req.refresh, log=log,
                        adjustment=req.price_adjustment)
    prof = profile(req.symbol, float(df["close"].iloc[-1]))
    if req.annualization == "auto":
        ppy = periods_per_year(df.index, prof.trading_days)
        log.info(tr("Annualization: {ppy} bars/year ({cls}, {days} trading days)", ppy=num(ppy), cls=prof.asset_class, days=prof.trading_days))
    else:
        ppy = observed_ppy(df.index)
    ctx: dict = {}
    if strategy.needs_benchmark:
        bsym = str(params.get("benchmark") or prof.benchmark)
        bc = _benchmark_close(md, bsym, req, df, log)
        if bc is not None:
            ctx["benchmark_close"] = bc
    bench_close = df["close"]
    if req.benchmark and req.benchmark.strip().upper() != req.symbol.strip().upper():
        bc = _benchmark_close(md, req.benchmark.strip(), req, df, log)
        if bc is not None:
            bench_close = bc
    cfg = req.engine_config(ppy)
    if req.session_timezone == "exchange":
        tz = market_timezone(req.symbol)
        cfg = replace(cfg, session_tz=tz)
        if req.weekdays or req.hour_start is not None or req.hour_end is not None:
            log.info(tr("Session filters on exchange time ({tz})", tz=tz))
    sub_tf = None
    if req.intrabar_policy == "sub_timeframe" and (cfg.stop_loss or cfg.stop_atr or cfg.trailing_stop or cfg.trailing_atr):
        resolver, sub_tf = _intrabar_resolver(md, req, df, log)
        if resolver is not None:
            ctx[RESOLVER_KEY] = resolver
    return Prepared(df, strategy, params, ctx, prof, ppy, cfg, bench_close, log, sub_tf)


def _intrabar_resolver(md: MarketData, req: BacktestRequest, df: pd.DataFrame, log: RunLog) -> tuple[SubBarResolver | None, str | None]:
    """Lower-timeframe bars (cached or downloaded) used to order stop/target touches inside a bar."""
    sub_tf = SUB_TIMEFRAME.get(req.timeframe)
    if not sub_tf:
        log.warn(tr("No lower timeframe below {tf}: ambiguous bars use the conservative assumption", tf=req.timeframe))
        return None, None
    bar = TIMEFRAMES[req.timeframe]
    start = df.index[0]
    end = df.index[-1] + pd.Timedelta(seconds=bar)
    try:
        sub = md.get_candles(req.symbol, sub_tf, start.to_pydatetime(), end.to_pydatetime(), log=log,
                             adjustment=req.price_adjustment)
    except Exception as exc:  # partial coverage is normal (intraday history is limited)
        log.warn(tr("Sub-timeframe {tf} data unavailable ({error}); ambiguous bars use the conservative assumption",
                    tf=sub_tf, error=exc))
        return None, sub_tf
    log.info(tr("Intrabar resolution with {tf} bars: {n} candles ({start} → {end})", tf=sub_tf, n=num(len(sub)),
                start=f"{sub.index[0]:%Y-%m-%d}", end=f"{sub.index[-1]:%Y-%m-%d}"))
    return SubBarResolver(sub, bar, sub_tf), sub_tf


def run_core(df: pd.DataFrame, strategy: Strategy, params: dict, cfg: EngineConfig, ctx: dict | None = None,
             ppy: float | None = None) -> tuple[Signals, SimulationResult, dict]:
    signals = strategy.run(df, params, ctx)
    long_ok = cfg.direction in ("long", "both")
    short_ok = cfg.direction in ("short", "both")
    entries = signals.entries if long_ok else pd.Series(False, index=df.index)
    exits = signals.exits if long_ok else pd.Series(False, index=df.index)
    sim = simulate(
        df,
        entries,
        exits,
        cfg,
        signals.short_entries if short_ok else None,
        signals.short_exits if short_ok else None,
        resolver=(ctx or {}).get(RESOLVER_KEY),
    )
    metrics = compute_metrics(sim.equity, sim.benchmark, sim.trades, cfg.initial_capital, sim.position, ppy or cfg.periods_per_year)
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
        "position": _arr(np.sign(sim.position.to_numpy()), 0),
        "overlays": overlays,
        "oscillator": osc,
        "trades": [t.to_dict() for t in sim.trades],
        "metrics": metrics,
    }


def _log_events(log: RunLog, events: list[dict]) -> None:
    for ev in events[:MAX_LOGGED_EVENTS]:
        template = EVENT_MESSAGES.get(ev["kind"])
        if not template:
            continue
        data = {k: (num(v * 100, 2) if k in ("loss", "drawdown") else v) for k, v in ev.items()}
        date = pd.Timestamp(ev["time"], unit="s", tz="UTC").strftime("%Y-%m-%d")
        log.warn(f"{date} · {tr(template, **data)}")
    if len(events) > MAX_LOGGED_EVENTS:
        log.warn(tr("… and {n} more risk events", n=len(events) - MAX_LOGGED_EVENTS))


POLICY_LABELS = {"conservative": "conservative (stop first)", "optimistic": "optimistic (target first)",
                 "sub_timeframe": "sub-timeframe"}


def _log_intrabar(log: RunLog, ib: dict) -> None:
    policy = tr(POLICY_LABELS.get(ib["policy"], ib["policy"]))
    if ib["policy"] == "sub_timeframe":
        log.info(tr("Intrabar policy: {policy} · {n} ambiguous bars · {ok} resolved with {tf} · {fb} conservative fallback",
                    policy=policy, n=ib["ambiguous_bars"], ok=ib.get("resolved", 0), tf=ib.get("sub_timeframe") or "—",
                    fb=ib.get("unresolved", 0)))
        if ib.get("unresolved"):
            log.warn(tr("{n} ambiguous bars had no usable lower-timeframe data: stop assumed first", n=ib["unresolved"]))
    else:
        log.info(tr("Intrabar policy: {policy} · {n} ambiguous bars (stop and target inside the same bar)",
                    policy=policy, n=ib["ambiguous_bars"]))


def data_status(log: RunLog, symbol: str, adjustment: str | None) -> dict:
    return {
        "offline": bool(log.flags.get("offline")),
        "fetch_failed": bool(log.flags.get("fetch_failed")),
        "sources": dict(log.flags.get("sources", {})),
        "adjustment": adjustment,
    }


def is_demo(symbol: str) -> bool:
    return symbol.strip().upper().startswith("DEMO:")


def notes_for(*asset_classes: str) -> list[str]:
    return ["survivorship_bias"] if any(c in SURVIVORSHIP_CLASSES for c in asset_classes) else []


def run_backtest(md: MarketData, req: BacktestRequest, store=None) -> dict:
    log = RunLog()
    t0 = time.perf_counter()
    prep = prepare(md, req, store, log)
    log.info(tr("Backtest {symbol} · {timeframe} · {strategy} {params}", symbol=req.symbol, timeframe=req.timeframe,
                strategy=tr(prep.strategy.name), params=prep.params))
    t_data = time.perf_counter()
    df, cfg = prep.df, prep.cfg
    engine_kind = "events" if cfg.needs_event_engine() else "vectorized"
    log.info(tr("Engine: {kind}", kind=tr("event-driven") if engine_kind == "events" else tr("vectorized")))
    signals, sim, metrics = run_core(df, prep.strategy, prep.params, cfg, prep.ctx, prep.ppy)
    t_sim = time.perf_counter()
    log.info(
        tr(
            "Signals: {entries} entries / {exits} exits · commission {commission}% · slippage {slippage}%",
            entries=int(signals.entries.sum()), exits=int(signals.exits.sum()),
            commission=req.commission_pct, slippage=req.slippage_pct,
        )
    )
    _log_events(log, sim.events)
    intrabar = sim.intrabar.to_dict(prep.sub_timeframe)
    _log_intrabar(log, intrabar)
    quality = inspect_series(df, req.timeframe, prep.profile.asset_class)
    if quality["structural_errors"]:
        issues = ", ".join(f"{k}={v}" for k, v in quality["issues"].items() if v)
        log.warn(tr("Data quality: {details} (see Data / Cache inspector)", details=issues))
    if quality["extreme_moves"]:
        log.info(tr("Extreme moves: {n} bars far outside recent volatility (informational, usually genuine market moves)",
                    n=quality["extreme_moves"]))

    cut = analytics.split_index(df.index, req.oos_mode, req.oos_ratio, req.oos_date)
    split = None
    if cut is not None:
        split = analytics.split_metrics(sim.equity, sim.benchmark, sim.trades, sim.position, cut, cfg.initial_capital, prep.ppy)
        log.info(tr("In-sample / out-of-sample split at {date}", date=df.index[cut].strftime("%Y-%m-%d")))
    elif req.oos_mode != "none":
        log.warn(tr("Out-of-sample split ignored: each segment needs at least 20 bars"))

    intraday = req.timeframe not in ("1d", "1wk")
    window = max(20, int(round(prep.ppy / 4)))
    an = {
        "monthly": analytics.monthly_returns(sim.equity),
        "breakdowns": analytics.breakdowns(sim.trades, df, intraday),
        "rolling": analytics.rolling(sim.equity, prep.bench_close, min(window, max(20, len(df) // 4)), prep.ppy),
        "benchmark_symbol": req.benchmark or req.symbol,
    }
    warnings = warnings_for(metrics, req, len(prep.strategy.params), split is not None)

    log.success(
        tr(
            "{trades} trades · return {ret}% · data {data} ms · engine {engine} ms",
            trades=metrics["total_trades"], ret=num(metrics["total_return_pct"], 2),
            data=num(1000 * (t_data - t0)), engine=num(1000 * (t_sim - t_data), 1),
        )
    )
    out = serialize(df, signals, sim, metrics)
    out["request"] = req.model_dump() | {"params": prep.params}
    out["strategy"] = prep.strategy.describe()
    out["profile"] = prep.profile.to_dict()
    out["annualization"] = {"periods_per_year": prep.ppy, "mode": req.annualization}
    out["engine"] = engine_kind
    out["analytics"] = an
    out["split"] = split
    out["warnings"] = warnings
    out["events"] = sim.events
    out["intrabar"] = intrabar
    out["data_quality"] = compact_summary(quality)
    out["data_status"] = data_status(log, req.symbol, md.resolve_adjustment(req.symbol, req.price_adjustment))
    adjustment = md.resolve_adjustment(req.symbol, req.price_adjustment)
    out["notes"] = ["demo_data"] if is_demo(req.symbol) else notes_for(prep.profile.asset_class)
    out["reproducibility"] = reproducibility(df, req, adjustment, engine_kind)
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


def run_compare(md: MarketData, req: CompareRequest, store=None) -> dict:
    def one(i_run: tuple[int, BacktestRequest]) -> dict:
        i, run = i_run
        log = RunLog()
        label = run.label or run.symbol
        try:
            prep = prepare(md, run, store, log)
            label = run.label or f"{run.symbol} · {prep.strategy.name}"
            _, sim, metrics = run_core(prep.df, prep.strategy, prep.params, prep.cfg, prep.ctx, prep.ppy)
            growth = sim.equity / run.initial_capital * 100.0
            bench = sim.benchmark / sim.benchmark.iloc[0] * 100.0
            return {"key": f"s{i}", "label": label, "ok": True, "metrics": metrics, "growth": growth,
                    "bench": bench, "symbol": run.symbol, "strategy": prep.strategy.name, "params": prep.params,
                    "log": log.entries}
        except Exception as exc:  # report per-run failures without failing the batch
            return {"key": f"s{i}", "label": label, "ok": False, "error": str(exc), "symbol": run.symbol,
                    "strategy": run.strategy, "params": run.params, "log": log.entries}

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
