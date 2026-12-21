"""Typed, validated operations exposed to MCP clients.

This module wraps the real engine (``backtest``, ``optimizer``, ``validation``,
``portfolio``) and the SQLite cache; it holds no quantitative logic of its own.
It is independent of the MCP SDK so it can be tested directly, and it adds what
an external, automated client needs on top of the UI API:

* strict validation (unknown strategy parameters and out-of-range values are
  rejected instead of silently clamped),
* conservative limits (grid size, Monte Carlo iterations, walk-forward folds,
  portfolio size, concurrent jobs and a download budget, so a client cannot
  saturate Yahoo Finance or Binance; cached data is always used first),
* compact JSON answers (KPIs and summaries, never thousands of raw candles).
"""

from __future__ import annotations

import collections
import contextlib
import math
import re
import threading
import time
from dataclasses import dataclass
from datetime import datetime, timezone
from typing import Any, Callable, Iterator

import numpy as np
from pydantic import BaseModel, Field, ValidationError

from . import presets, registry
from .assets import periods_per_year, profile
from .backtest import run_backtest, run_compare
from .data import DataError, MarketData, Store
from .data.providers import TIMEFRAMES, normalize_symbol
from .data.quality import compact_summary, inspect_series
from .data.service import fetch_guard
from .logbook import RunLog
from .notify import EventHub
from .optimizer import CELL_METRICS, cast_values, run_optimization
from .portfolio import run_portfolio
from .runs import RunStore
from .schemas import (
    BacktestRequest,
    CompareRequest,
    GridAxis,
    MonteCarloRequest,
    OptimizeRequest,
    PortfolioRequest,
    WalkForwardRequest,
)
from .validation import monte_carlo, walk_forward


class ToolInputError(ValueError):
    """Invalid arguments or a refused request; the message is meant for the client."""


@dataclass(frozen=True)
class McpLimits:
    max_combinations: int = 400
    max_compare_runs: int = 8
    max_mc_iterations: int = 2000
    max_wf_folds: int = 10
    max_wf_evaluations: int = 1200  # combinations x folds
    max_portfolio_symbols: int = 10
    max_trade_page: int = 200
    max_concurrent_jobs: int = 2
    max_scan_symbols: int = 15
    max_scan_strategies: int = 3
    #: Network downloads allowed per sliding window (cache hits are free).
    downloads_per_window: int = 20
    download_window_s: float = 300.0


#: Metrics that can rank comparison tables and grid searches.
RANK_METRICS = tuple(CELL_METRICS)
SUMMARY_METRICS = (
    "total_return_pct", "cagr_pct", "benchmark_return_pct", "alpha_pct", "max_drawdown_pct", "volatility_pct",
    "sharpe", "sortino", "calmar", "profit_factor", "win_rate_pct", "total_trades", "expectancy_r", "exposure_pct",
)
#: BacktestRequest fields a client may not set through ``advanced`` (handled elsewhere or unsafe).
_RESERVED = {"symbol", "timeframe", "start", "end", "strategy", "params", "custom_spec", "refresh", "label"}
_SYMBOL_RE = re.compile(r"^(CSV:[A-Za-z0-9 _.\-]{1,64}|[A-Za-z0-9^=._\-/]{1,32})$")
_DATE_RE = re.compile(r"^\d{4}-\d{2}-\d{2}$")

WARNING_TEXT = {
    "few_trades": "Fewer than 30 trades: metrics are statistically weak.",
    "no_oos": "No out-of-sample split: results are in-sample only (set oos_ratio to validate).",
    "zero_costs": "Commission, slippage and spread are all zero: results are optimistic.",
    "short_history": "Fewer than 250 bars of history.",
    "params_vs_trades": "Few trades per strategy parameter: high risk of overfitting.",
    "too_good": "Sharpe above 3 with fewer than 100 trades: likely overfitted or a data artefact.",
}


# ------------------------------------------------------------------ input models
class StrategyChoice(BaseModel):
    strategy: str = Field(..., min_length=1, max_length=80, description="Strategy id from list_strategies")
    params: dict[str, float | int | str] = Field(default_factory=dict, description="Parameter overrides")
    label: str | None = Field(None, max_length=80)


class GridAxisInput(BaseModel):
    key: str = Field(..., min_length=1, max_length=40, description="Numeric parameter of the strategy")
    start: float
    stop: float
    step: float = Field(..., gt=0)


# ----------------------------------------------------------------------- helpers
def _num(v: Any, digits: int = 4) -> Any:
    if isinstance(v, bool) or v is None:
        return v
    if isinstance(v, (int, np.integer)):
        return int(v)
    if isinstance(v, (float, np.floating)):
        f = float(v)
        if not math.isfinite(f):
            return None
        if f != 0 and abs(f) < 10 ** -digits:
            return float(f"{f:.3g}")
        return round(f, digits)
    return v


def compact(obj: Any, digits: int = 4) -> Any:
    """Rounds floats recursively and replaces NaN/inf with ``None``."""
    if isinstance(obj, dict):
        return {k: compact(v, digits) for k, v in obj.items()}
    if isinstance(obj, (list, tuple)):
        return [compact(v, digits) for v in obj]
    return _num(obj, digits)


def iso(ts: int | float | None) -> str | None:
    if ts is None:
        return None
    dt = datetime.fromtimestamp(int(ts), tz=timezone.utc)
    return dt.strftime("%Y-%m-%d") if dt.hour == dt.minute == 0 else dt.strftime("%Y-%m-%dT%H:%MZ")


def _pick(d: dict | None, keys: tuple[str, ...]) -> dict:
    d = d or {}
    return {k: d.get(k) for k in keys if k in d}


def _validation_message(exc: ValidationError) -> str:
    parts = []
    for err in exc.errors(include_url=False, include_context=False):
        loc = ".".join(str(x) for x in err.get("loc", ()) if not str(x).startswith("function"))
        parts.append(f"{loc}: {err.get('msg', '').removeprefix('Value error, ')}" if loc else err.get("msg", ""))
    return "; ".join(parts) or str(exc)


def check_symbol(symbol: str) -> str:
    s = (symbol or "").strip()
    if not _SYMBOL_RE.match(s):
        raise ToolInputError(f"Invalid symbol '{symbol}'. Examples: AAPL, SPY, ^GSPC, EURUSD=X, BTC/USDT.")
    return s


def check_timeframe(timeframe: str) -> str:
    if timeframe not in TIMEFRAMES:
        raise ToolInputError(f"Unsupported timeframe '{timeframe}'. Use one of: {', '.join(TIMEFRAMES)}.")
    return timeframe


def check_dates(start: str | None, end: str | None) -> tuple[str | None, str | None]:
    for name, v in (("start", start), ("end", end)):
        if v is None or v == "":
            continue
        if not _DATE_RE.match(v):
            raise ToolInputError(f"{name} must be an ISO date (YYYY-MM-DD), got '{v}'.")
        try:
            datetime.strptime(v, "%Y-%m-%d")
        except ValueError as exc:
            raise ToolInputError(f"{name} is not a valid date: '{v}'.") from exc
        if not ("1970-01-01" <= v <= "2100-01-01"):
            raise ToolInputError(f"{name} is out of range: '{v}'.")
    if start and end and start >= end:
        raise ToolInputError("start must be before end.")
    return start or None, end or None


def check_params(strategy, params: dict[str, Any] | None) -> dict[str, Any]:
    """Strict parameter validation: unknown keys, wrong types and out-of-range values are errors."""
    params = dict(params or {})
    specs = {p.key: p for p in strategy.params}
    unknown = sorted(set(params) - set(specs))
    if unknown:
        valid = ", ".join(specs) or "none"
        raise ToolInputError(f"Unknown parameter(s) for '{strategy.id}': {', '.join(unknown)}. Valid: {valid}.")
    for key, value in params.items():
        p = specs[key]
        if p.type == "choice":
            if str(value) not in (p.options or []):
                raise ToolInputError(f"{key} must be one of {p.options}, got '{value}'.")
            continue
        if isinstance(value, bool) or not isinstance(value, (int, float)):
            try:
                value = float(value)
            except (TypeError, ValueError) as exc:
                raise ToolInputError(f"{key} must be a number, got '{value}'.") from exc
        if not math.isfinite(float(value)):
            raise ToolInputError(f"{key} must be a finite number.")
        if p.type == "int" and float(value) != int(float(value)):
            raise ToolInputError(f"{key} must be an integer, got {value}.")
        if p.min is not None and float(value) < p.min:
            raise ToolInputError(f"{key} must be >= {p.min}, got {value}.")
        if p.max is not None and float(value) > p.max:
            raise ToolInputError(f"{key} must be <= {p.max}, got {value}.")
        params[key] = int(float(value)) if p.type == "int" else float(value)
    err = strategy.validate(strategy.resolve_params(params))
    if err:
        raise ToolInputError(err)
    return params


def describe_param(p: dict) -> dict:
    """Compact parameter spec (key, type, default, range or options) for clients."""
    out: dict[str, Any] = {"key": p["key"], "type": p["type"], "default": p["default"]}
    if p["type"] == "choice":
        out["options"] = p.get("options")
    else:
        out.update({"min": p.get("min"), "max": p.get("max"), "step": p.get("step")})
    if p.get("help"):
        out["help"] = p["help"]
    return {k: v for k, v in out.items() if v is not None}


class DownloadBudget:
    """Sliding-window budget of network downloads (thread-safe)."""

    def __init__(self, limit: int, window_s: float) -> None:
        self.limit = limit
        self.window_s = window_s
        self._stamps: collections.deque[float] = collections.deque()
        self._lock = threading.Lock()

    def remaining(self) -> int:
        with self._lock:
            self._trim(time.monotonic())
            return max(0, self.limit - len(self._stamps))

    def _trim(self, now: float) -> None:
        while self._stamps and now - self._stamps[0] > self.window_s:
            self._stamps.popleft()

    def __call__(self, symbol: str, timeframe: str) -> None:
        now = time.monotonic()
        with self._lock:
            self._trim(now)
            if len(self._stamps) >= self.limit:
                wait = int(self.window_s - (now - self._stamps[0])) + 1
                raise DataError(
                    f"Download limit reached ({self.limit} downloads per {int(self.window_s)} s) while fetching "
                    f"{symbol} {timeframe}. Cached data is still available; retry in about {wait} s."
                )
            self._stamps.append(now)


# ----------------------------------------------------------------------- service
class McpService:
    def __init__(
        self,
        md: Callable[[], MarketData],
        store: Callable[[], Store],
        runs: RunStore,
        hub: EventHub | None = None,
        live_sync: Callable[[], bool] | None = None,
        limits: McpLimits | None = None,
    ) -> None:
        self._md = md
        self._store = store
        self.runs = runs
        self.hub = hub
        self._live_sync = live_sync or (lambda: False)
        self.limits = limits or McpLimits()
        self.budget = DownloadBudget(self.limits.downloads_per_window, self.limits.download_window_s)
        self._jobs = threading.BoundedSemaphore(self.limits.max_concurrent_jobs)
        self._activity_lock = threading.Lock()
        self.activity: dict[str, Any] = {"calls": 0, "errors": 0, "last_tool": None, "last_at": None, "last_error": None}

    # -------------------------------------------------------------- plumbing
    def record(self, tool: str, error: str | None = None) -> None:
        with self._activity_lock:
            self.activity["calls"] += 1
            self.activity["last_tool"] = tool
            self.activity["last_at"] = time.time()
            if error:
                self.activity["errors"] += 1
                self.activity["last_error"] = error[:300]
            snapshot = dict(self.activity)
        if self.hub is not None:
            self.hub.publish("mcp_activity", {"tool": tool, "ok": error is None, "calls": snapshot["calls"]})

    @contextlib.contextmanager
    def _guarded(self, heavy: bool = False) -> Iterator[None]:
        """Download budget for this call and, for heavy jobs, a concurrency slot."""
        token = fetch_guard.set(self.budget)
        acquired = False
        try:
            if heavy:
                acquired = self._jobs.acquire(timeout=1.0)
                if not acquired:
                    raise ToolInputError(
                        f"BackAxis is busy with {self.limits.max_concurrent_jobs} heavy jobs; retry when they finish."
                    )
            yield
        finally:
            if acquired:
                self._jobs.release()
            fetch_guard.reset(token)

    def _request(self, args: dict[str, Any], base: dict[str, Any] | None = None) -> BacktestRequest:
        """Builds a validated BacktestRequest: base, then preset, then ``advanced``, then explicit fields."""
        fields: dict[str, Any] = dict(base or {})
        preset = args.get("preset")
        if preset:
            if preset not in presets.PRESETS:
                raise ToolInputError(f"Unknown preset '{preset}'. Valid: {', '.join(presets.PRESETS)}.")
            fields.update(presets.PRESETS[preset])
        advanced = args.get("advanced") or {}
        if not isinstance(advanced, dict):
            raise ToolInputError("advanced must be an object of BacktestRequest fields.")
        allowed = set(BacktestRequest.model_fields) - _RESERVED
        bad = sorted(set(advanced) - allowed)
        if bad:
            raise ToolInputError(f"Unknown or reserved field(s) in advanced: {', '.join(bad)}.")
        fields.update(advanced)
        for key, value in args.items():
            if key in ("preset", "advanced", "oos_ratio") or value is None:
                continue
            fields[key] = value
        if "oos_ratio" in args and args["oos_ratio"] is not None:
            ratio = float(args["oos_ratio"])
            if ratio <= 0:
                fields["oos_mode"] = "none"
            else:
                fields.update(oos_mode="ratio", oos_ratio=ratio)

        fields["symbol"] = check_symbol(str(fields.get("symbol", "")))
        fields["timeframe"] = check_timeframe(str(fields.get("timeframe", "1d")))
        fields["start"], fields["end"] = check_dates(fields.get("start"), fields.get("end"))
        strategy = self._strategy(str(fields.get("strategy", "ma_cross")))
        fields["strategy"] = strategy.id
        fields["params"] = check_params(strategy, fields.get("params"))
        fields.pop("custom_spec", None)
        fields.pop("refresh", None)
        try:
            return BacktestRequest.model_validate(fields)
        except ValidationError as exc:
            raise ToolInputError(_validation_message(exc)) from exc

    def _strategy(self, sid: str):
        try:
            return registry.resolve(sid, self._store())
        except ValueError as exc:
            raise ToolInputError(f"{exc}. Call list_strategies for valid ids.") from exc

    def _base_from_run(self, run_id: str | None) -> dict[str, Any] | None:
        if not run_id:
            return None
        run = self.runs.get(run_id)
        if run is None:
            raise ToolInputError(f"Run '{run_id}' not found (only the {len(self.runs)} most recent runs are kept).")
        return dict(run["request"])

    # ----------------------------------------------------------------- tools
    def list_strategies(self) -> dict:
        items = []
        for s in registry.list_all(self._store()):
            items.append(
                {
                    "id": s["id"],
                    "name": s["name"],
                    "category": s["category"],
                    "source": s["source"],
                    "description": s["description"],
                    "params": [describe_param(p) for p in s["params"]],
                }
            )
        return {
            "strategies": items,
            "presets": [{"id": p["id"], "description": p["description"]} for p in presets.describe()],
            "timeframes": list(TIMEFRAMES),
            "directions": ["long", "short", "both"],
            "rank_metrics": list(RANK_METRICS),
        }

    def list_cached_tickers(self, query: str | None = None) -> dict:
        q = (query or "").strip().lower()
        rows = []
        for r in self._store().list_series():
            if q and q not in r["symbol"].lower():
                continue
            rows.append(
                {
                    "symbol": r["symbol"],
                    "timeframe": r["timeframe"],
                    "source": r["source"],
                    "bars": r["rows"],
                    "first": iso(r["first_ts"]),
                    "last": iso(r["last_ts"]),
                    "updated": iso(r["updated_at"]),
                }
            )
        return {"count": len(rows), "series": rows[:500]}

    def get_market_data_summary(self, symbol: str, timeframe: str = "1d", start: str | None = None,
                                end: str | None = None) -> dict:
        symbol = check_symbol(symbol)
        timeframe = check_timeframe(timeframe)
        start, end = check_dates(start, end)
        store = self._store()
        before = store.get_meta(normalize_symbol(symbol), timeframe)
        log = RunLog()
        with self._guarded():
            df = self._md().get_candles(symbol, timeframe, start, end, log=log)
        after = store.get_meta(normalize_symbol(symbol), timeframe)
        downloaded = after is not None and (before is None or after.updated_at != before.updated_at)
        close = df["close"]
        prof = profile(symbol, float(close.iloc[-1]))
        ppy = periods_per_year(df.index, prof.trading_days)
        rets = np.log(close / close.shift(1)).dropna()
        dd = (close / close.cummax() - 1.0).min()
        years = max((df.index[-1] - df.index[0]).total_seconds() / (365.25 * 86400), 1e-9)
        total = float(close.iloc[-1] / close.iloc[0] - 1.0)
        out = {
            "symbol": normalize_symbol(symbol),
            "timeframe": timeframe,
            "source": after.source if after else None,
            "from_cache": not downloaded,
            "first": iso(df.index[0].timestamp()),
            "last": iso(df.index[-1].timestamp()),
            "bars": int(len(df)),
            "last_close": float(close.iloc[-1]),
            "period_high": float(df["high"].max()),
            "period_low": float(df["low"].min()),
            "change_pct": total * 100.0,
            "cagr_pct": ((1 + total) ** (1 / years) - 1) * 100.0 if years >= 0.25 and total > -1 else None,
            "volatility_ann_pct": float(rets.std() * math.sqrt(ppy) * 100.0) if len(rets) > 2 else None,
            "max_drawdown_pct": float(dd * 100.0),
            "avg_volume": float(df["volume"].mean()),
            "bars_per_year": ppy,
            "asset": {k: v for k, v in prof.to_dict().items() if k in ("asset_class", "currency", "trading_days", "benchmark",
                                                                   "commission_taker", "spread", "slippage")},
            "data_quality": compact_summary(inspect_series(df, timeframe, prof.asset_class)),
            "offline": bool(log.flags.get("offline")),
            "warnings": [e["msg"] for e in log.entries if e["level"] == "warn"],
        }
        return compact(out)

    def run_backtest(self, **args: Any) -> dict:
        base = self._base_from_run(args.pop("run_id", None))
        req = self._request(args, base)
        with self._guarded(heavy=True):
            result = run_backtest(self._md(), req, self._store())
        ref = self.runs.add(result, source="mcp")
        synced = self._announce(result)
        return self._summarize(result, ref, synced)

    def _announce(self, result: dict) -> bool:
        if self.hub is None or not self._live_sync():
            return False
        req, m = result["request"], result["metrics"]
        self.hub.publish(
            "mcp_run",
            compact(
                {
                    "run_ref": result["run_ref"],
                    "symbol": req["symbol"],
                    "timeframe": req["timeframe"],
                    "strategy": req["strategy"],
                    "strategy_name": result["strategy"]["name"],
                    "total_return_pct": m.get("total_return_pct"),
                    "total_trades": m.get("total_trades"),
                },
                2,
            ),
        )
        return self.hub.subscribers > 0

    def _summarize(self, result: dict, ref: str, synced: bool) -> dict:
        req = result["request"]
        t = result["candles"]["t"]
        trades = result["trades"]
        split = result.get("split")
        out = {
            "run_id": ref,
            "symbol": req["symbol"],
            "timeframe": req["timeframe"],
            "strategy": {"id": result["strategy"]["id"], "name": result["strategy"]["name"]},
            "params": req["params"],
            "period": {"start": iso(t[0]) if t else None, "end": iso(t[-1]) if t else None, "bars": len(t)},
            "asset_class": result["profile"].get("asset_class"),
            "currency": result["profile"].get("currency"),
            "engine": result["engine"],
            "settings": _pick(req, ("initial_capital", "direction", "sizing", "commission_pct", "slippage_pct", "spread_pct",
                                    "stop_loss_pct", "stop_atr", "take_profit_pct", "trailing_stop_pct", "trailing_atr",
                                    "max_leverage", "oos_mode", "oos_ratio")),
            "metrics": result["metrics"],
            "split": None if not split else {"is": _pick(split.get("is"), SUMMARY_METRICS),
                                             "oos": _pick(split.get("oos"), SUMMARY_METRICS)},
            "validation_warnings": [{"code": w["code"], "message": WARNING_TEXT.get(w["code"], w["code"])}
                                    for w in result.get("warnings", [])],
            "engine_warnings": [e["msg"] for e in result.get("log", []) if e["level"] == "warn"][:20],
            "trades_summary": trade_summary(trades),
            "shown_in_app": synced,
            "next": "Use get_trade_log with this run_id for individual trades.",
        }
        return compact(out)

    def compare_strategies(self, symbol: str | None = None, strategies: list[dict] | None = None,
                           symbols: list[str] | None = None, rank_by: str = "sharpe", **common: Any) -> dict:
        if rank_by not in RANK_METRICS:
            raise ToolInputError(f"rank_by must be one of: {', '.join(RANK_METRICS)}.")
        choices = [StrategyChoice.model_validate(s) for s in (strategies or [])]
        assets = [check_symbol(s) for s in (symbols or [])] or ([check_symbol(symbol)] if symbol else [])
        if not assets:
            raise ToolInputError("Give symbol (one asset) or symbols (several assets).")
        if not choices:
            choices = [StrategyChoice(strategy=common.pop("strategy", None) or "ma_cross", params=common.pop("params", None) or {})]
        common.pop("strategy", None)
        common.pop("params", None)
        total = len(assets) * len(choices)
        if total > self.limits.max_compare_runs:
            raise ToolInputError(f"Too many runs ({total}); the limit is {self.limits.max_compare_runs} per comparison.")
        runs = []
        for sym in dict.fromkeys(assets):
            for ch in choices:
                req = self._request({**common, "symbol": sym, "strategy": ch.strategy, "params": ch.params})
                runs.append(req.model_copy(update={"label": ch.label or f"{sym} · {ch.strategy}"}))
        with self._guarded(heavy=True):
            res = run_compare(self._md(), CompareRequest(runs=runs), self._store())
        rows, failed = [], []
        for r in res["runs"]:
            if not r["ok"]:
                failed.append({"label": r["label"], "error": r["error"]})
                continue
            rows.append({"label": r["label"], "symbol": r["symbol"], "strategy": r["strategy"], "params": r["params"],
                         **_pick(r["metrics"], SUMMARY_METRICS)})
        rows.sort(key=lambda row: (row.get(rank_by) is None, -(row.get(rank_by) or 0)))
        for i, row in enumerate(rows, start=1):
            row["rank"] = i
        return compact({"rank_by": rank_by, "rows": rows, "failed": failed,
                        "note": "Higher is better for every metric (max_drawdown_pct is negative)."})

    def optimize_parameters(self, x: dict, y: dict | None = None, metric: str = "sharpe", top_n: int = 10,
                            **args: Any) -> dict:
        if metric not in RANK_METRICS:
            raise ToolInputError(f"metric must be one of: {', '.join(RANK_METRICS)}.")
        if "oos_ratio" not in args or args["oos_ratio"] is None:
            args["oos_ratio"] = 0.3  # rank in-sample, report out-of-sample by default
        run_base = self._base_from_run(args.pop("run_id", None))
        base = self._request(args, run_base)
        gx, gy = self._grid(base, x, y)
        req = OptimizeRequest(base=base, x=gx, y=gy, metric=metric)
        with self._guarded(heavy=True):
            res = run_optimization(self._md(), req, store=self._store())
        valid = [c for c in res["cells"] if c["valid"] and c["metrics"].get(metric) is not None]
        valid.sort(key=lambda c: c["metrics"][metric], reverse=True)
        top_n = max(1, min(int(top_n), 25))
        keys = [gx.key] + ([gy.key] if gy else [])
        top = []
        for c in valid[:top_n]:
            params = {gx.key: c["x"], **({gy.key: c["y"]} if gy else {})}
            row = {"params": params, "is": c["metrics"]}
            if "oos" in c:
                row["oos"] = c["oos"]
            top.append(row)
        warnings = optimization_warnings(valid, metric, res, keys)
        return compact({
            "strategy": base.strategy,
            "symbol": base.symbol,
            "timeframe": base.timeframe,
            "metric": metric,
            "combinations": res["combinations"],
            "valid_combinations": len(valid),
            "ranking": "in-sample" if res.get("split") else "full period",
            "base_params": res["base_params"],
            "top": top,
            "warnings": warnings,
            "elapsed_ms": res["elapsed_ms"],
        })

    def _grid(self, base: BacktestRequest, x: dict, y: dict | None) -> tuple[GridAxis, GridAxis | None]:
        strategy = self._strategy(base.strategy)
        try:
            gx = GridAxis.model_validate(GridAxisInput.model_validate(x).model_dump())
            gy = GridAxis.model_validate(GridAxisInput.model_validate(y).model_dump()) if y else None
        except ValidationError as exc:
            raise ToolInputError(_validation_message(exc)) from exc
        if gy and gy.key == gx.key:
            raise ToolInputError("x and y must be different parameters.")
        count = 1
        for axis in (gx, gy):
            if axis is None:
                continue
            if axis.stop < axis.start:
                raise ToolInputError(f"{axis.key}: stop must be >= start.")
            raw = (axis.stop - axis.start) / axis.step + 1
            if raw > self.limits.max_combinations:
                raise ToolInputError(f"{axis.key}: too many values ({int(raw)}); max {self.limits.max_combinations}.")
            try:
                n = len(cast_values(strategy, axis.key, axis.values()))
            except ValueError as exc:
                raise ToolInputError(str(exc)) from exc
            spec = next(p for p in strategy.params if p.key == axis.key)
            if (spec.min is not None and axis.start < spec.min) or (spec.max is not None and axis.stop > spec.max):
                raise ToolInputError(f"{axis.key} range must stay within [{spec.min}, {spec.max}].")
            count *= n
        if count > self.limits.max_combinations:
            raise ToolInputError(
                f"Grid too large ({count} combinations); the MCP limit is {self.limits.max_combinations}. "
                "Use a larger step or a narrower range."
            )
        return gx, gy

    def get_trade_log(self, run_id: str | None = None, filter: str = "all", page: int = 1, page_size: int = 50,
                      sort: str = "entry") -> dict:
        if filter not in ("all", "wins", "losses", "long", "short"):
            raise ToolInputError("filter must be one of: all, wins, losses, long, short.")
        if sort not in ("entry", "pnl", "return"):
            raise ToolInputError("sort must be one of: entry, pnl, return.")
        page = max(1, int(page))
        page_size = max(1, min(int(page_size), self.limits.max_trade_page))
        run = self.runs.get(run_id) if run_id else self.runs.latest()
        if run is None:
            recent = [r["run_id"] for r in self.runs.list()]
            msg = f"Run '{run_id}' not found." if run_id else "No backtest has been run yet; call run_backtest first."
            raise ToolInputError(msg + (f" Recent run ids: {', '.join(recent)}." if recent else ""))
        trades = run["trades"]
        pick = {
            "all": lambda t: True,
            "wins": lambda t: t["pnl"] > 0,
            "losses": lambda t: t["pnl"] <= 0,
            "long": lambda t: t["direction"] == 1,
            "short": lambda t: t["direction"] == -1,
        }[filter]
        selected = [t for t in trades if pick(t)]
        if sort == "pnl":
            selected.sort(key=lambda t: t["pnl"], reverse=True)
        elif sort == "return":
            selected.sort(key=lambda t: t["return_pct"], reverse=True)
        pages = max(1, math.ceil(len(selected) / page_size))
        chunk = selected[(page - 1) * page_size : page * page_size]
        req = run["request"]
        return compact({
            "run_id": run["run_ref"],
            "symbol": req["symbol"],
            "strategy": req["strategy"],
            "filter": filter,
            "total": len(selected),
            "page": page,
            "pages": pages,
            "trades": [trade_row(t) for t in chunk],
        })

    def run_monte_carlo(self, iterations: int = 1000, method: str = "trades_bootstrap", ruin_threshold_pct: float = 30.0,
                        seed: int | None = 42, **args: Any) -> dict:
        if not (100 <= int(iterations) <= self.limits.max_mc_iterations):
            raise ToolInputError(f"iterations must be between 100 and {self.limits.max_mc_iterations}.")
        run_base = self._base_from_run(args.pop("run_id", None))
        base = self._request(args, run_base)
        try:
            req = MonteCarloRequest(base=base, iterations=int(iterations), method=method,
                                    ruin_threshold_pct=ruin_threshold_pct, seed=seed)
        except ValidationError as exc:
            raise ToolInputError(_validation_message(exc)) from exc
        with self._guarded(heavy=True):
            res = monte_carlo(self._md(), req, self._store())
        return compact({
            "symbol": base.symbol,
            "strategy": base.strategy,
            "method": res["method"],
            "iterations": res["iterations"],
            "unit": res["unit"],
            "original": res["original"],
            "final_return_pct": {k: v for k, v in res["final_return"].items() if k != "hist"},
            "max_drawdown_pct": {k: v for k, v in res["max_drawdown"].items() if k != "hist"},
            "prob_loss_pct": res["prob_loss_pct"],
            "prob_ruin_pct": res["prob_ruin_pct"],
            "prob_final_below_pct": res["prob_final_below_pct"],
            "ruin_threshold_pct": res["ruin_threshold_pct"],
            "elapsed_ms": res["elapsed_ms"],
        })

    def run_signal_scanner(self, symbols: list[str], strategies: list[dict], timeframe: str = "1d",
                           only_active: bool = False) -> dict:
        from .scanner import run_scan
        from .schemas import ScanRequest

        clean = list(dict.fromkeys(check_symbol(s) for s in symbols))
        if not clean:
            raise ToolInputError("symbols must contain at least one ticker.")
        if len(clean) > self.limits.max_scan_symbols:
            raise ToolInputError(f"Too many symbols ({len(clean)}); max {self.limits.max_scan_symbols}.")
        if not strategies or len(strategies) > self.limits.max_scan_strategies:
            raise ToolInputError(f"Give between 1 and {self.limits.max_scan_strategies} strategies.")
        choices = []
        for raw in strategies:
            try:
                ch = StrategyChoice.model_validate(raw)
            except ValidationError as exc:
                raise ToolInputError(_validation_message(exc)) from exc
            strat = self._strategy(ch.strategy)
            choices.append({"strategy": ch.strategy, "params": check_params(strat, ch.params)})
        try:
            req = ScanRequest(symbols=clean, strategies=choices, timeframe=check_timeframe(timeframe))
        except ValidationError as exc:
            raise ToolInputError(_validation_message(exc)) from exc
        with self._guarded(heavy=True):
            res = run_scan(self._md(), req, self._store())
        rows = [
            {k: r.get(k) for k in ("symbol", "strategy", "signal", "regime", "regime_aligned", "close", "source", "error")}
            | {"bar_time": iso(r.get("bar_time"))}
            for r in res["rows"] if not only_active or (r.get("ok") and r.get("signal") != "none")
        ]
        return compact({"timeframe": res["timeframe"], "scanned": len(clean), "active": res["active"],
                        "errors": res["errors"], "rows": rows,
                        "note": "Signals are evaluated on the last closed bar and would execute at the next open."})

    def run_walk_forward(self, x: dict, y: dict | None = None, metric: str = "sharpe", folds: int = 5,
                         train_ratio: float = 0.7, mode: str = "rolling", **args: Any) -> dict:
        if metric not in RANK_METRICS:
            raise ToolInputError(f"metric must be one of: {', '.join(RANK_METRICS)}.")
        if not (2 <= int(folds) <= self.limits.max_wf_folds):
            raise ToolInputError(f"folds must be between 2 and {self.limits.max_wf_folds}.")
        args.pop("oos_ratio", None)
        run_base = self._base_from_run(args.pop("run_id", None))
        base = self._request(args, run_base)
        base = base.model_copy(update={"oos_mode": "none"})
        gx, gy = self._grid(base, x, y)
        strategy = self._strategy(base.strategy)
        combos = len(cast_values(strategy, gx.key, gx.values())) * (len(cast_values(strategy, gy.key, gy.values())) if gy else 1)
        if combos * int(folds) > self.limits.max_wf_evaluations:
            raise ToolInputError(
                f"Walk-forward too large ({combos} combinations x {folds} folds); max {self.limits.max_wf_evaluations} evaluations."
            )
        try:
            req = WalkForwardRequest(base=base, x=gx, y=gy, metric=metric, folds=int(folds), train_ratio=train_ratio, mode=mode)
        except ValidationError as exc:
            raise ToolInputError(_validation_message(exc)) from exc
        with self._guarded(heavy=True):
            res = walk_forward(self._md(), req, self._store())
        folds_out = [{**f, "train": [iso(f["train"][0]), iso(f["train"][1])], "test": [iso(f["test"][0]), iso(f["test"][1])]}
                     for f in res["folds"]]
        wfe = res["wfe_pct"]
        notes = []
        if wfe is not None and wfe < 50:
            notes.append("Walk-forward efficiency below 50%: out-of-sample performance degrades strongly (overfitting risk).")
        changes = len({tuple(sorted(f["params"].items())) for f in res["folds"]})
        if len(res["folds"]) >= 3 and changes == len(res["folds"]):
            notes.append("Optimal parameters change in every fold: the edge is unstable.")
        return compact({
            "symbol": base.symbol,
            "strategy": base.strategy,
            "metric": metric,
            "mode": res["mode"],
            "wfe_pct": wfe,
            "oos_metrics": _pick(res["metrics"], SUMMARY_METRICS),
            "folds": folds_out,
            "warnings": notes,
            "elapsed_ms": res["elapsed_ms"],
        })

    def run_portfolio_backtest(self, symbols: list[str], **args: Any) -> dict:
        checked = [check_symbol(s) for s in symbols]
        if not checked:
            raise ToolInputError("symbols must contain at least one ticker.")
        # Repeated tickers are merged by the engine (weights added) and reported in its warnings.
        clean = list(dict.fromkeys(s.upper() for s in checked))
        if len(clean) > self.limits.max_portfolio_symbols:
            raise ToolInputError(f"Too many symbols ({len(clean)}); max {self.limits.max_portfolio_symbols}.")
        args["start"], args["end"] = check_dates(args.get("start"), args.get("end"))
        if args.get("timeframe"):
            check_timeframe(args["timeframe"])
        if args.get("benchmark"):
            args["benchmark"] = check_symbol(args["benchmark"])
        weights = args.get("weights")
        if weights is not None and len(weights) != len(checked):
            raise ToolInputError("weights must have one value per symbol.")
        if weights is not None and not args.get("weighting"):
            args["weighting"] = "manual"
        try:
            req = PortfolioRequest.model_validate({k: v for k, v in args.items() if v is not None} | {"symbols": checked})
        except ValidationError as exc:
            raise ToolInputError(_validation_message(exc)) from exc
        with self._guarded(heavy=True):
            res = run_portfolio(self._md(), req)
        return compact({
            "symbols": res["symbols"],
            "weighting": req.weighting,
            "rebalance": req.rebalance,
            "benchmark": res["benchmark_symbol"],
            "metrics": _pick(res["metrics"], SUMMARY_METRICS + ("final_equity",)),
            "components": res["components"],
            "correlation": res["correlation"],
            "rebalances": res["rebalances"],
            "turnover": res["turnover"],
            "total_costs": res["total_costs"],
            "warnings": [w.get("message") or w.get("symbol") for w in res.get("warnings", [])],
            "elapsed_ms": res["elapsed_ms"],
        })


# ------------------------------------------------------------------- summaries
def trade_row(t: dict) -> dict:
    return {
        "id": t["id"],
        "side": "long" if t["direction"] == 1 else "short",
        "entry": iso(t["entry_time"]),
        "exit": iso(t["exit_time"]),
        "entry_price": t["entry_price"],
        "exit_price": t["exit_price"],
        "size": t["shares"],
        "pnl": t["pnl"],
        "return_pct": t["return_pct"],
        "r": t.get("r_multiple"),
        "bars": t["bars_held"],
        "exit_reason": t["exit_reason"],
        "mae_pct": t.get("mae_pct"),
        "mfe_pct": t.get("mfe_pct"),
    }


def trade_summary(trades: list[dict]) -> dict:
    if not trades:
        return {"total": 0}
    rets = np.array([t["return_pct"] for t in trades], dtype=float)
    pnl = np.array([t["pnl"] for t in trades], dtype=float)
    reasons = collections.Counter(t["exit_reason"] for t in trades)
    best, worst = int(np.argmax(rets)), int(np.argmin(rets))
    return {
        "total": len(trades),
        "wins": int((pnl > 0).sum()),
        "losses": int((pnl <= 0).sum()),
        "long": sum(1 for t in trades if t["direction"] == 1),
        "short": sum(1 for t in trades if t["direction"] == -1),
        "avg_return_pct": float(rets.mean()),
        "median_return_pct": float(np.median(rets)),
        "avg_bars_held": float(np.mean([t["bars_held"] for t in trades])),
        "best": trade_row(trades[best]),
        "worst": trade_row(trades[worst]),
        "exit_reasons": dict(reasons.most_common()),
        "last_trades": [trade_row(t) for t in trades[-5:]],
    }


def optimization_warnings(valid: list[dict], metric: str, res: dict, keys: list[str]) -> list[str]:
    out: list[str] = []
    if not valid:
        return ["No valid parameter combination (check parameter constraints such as fast < slow)."]
    best = valid[0]
    trades = best["metrics"].get("total_trades") or 0
    if trades < 30:
        out.append(f"Best combination has only {trades} trades: the ranking is statistically weak.")
    if len(valid) < 10:
        out.append("Fewer than 10 valid combinations: the search space is too small to judge robustness.")
    values = np.array([c["metrics"][metric] for c in valid], dtype=float)
    top = values[0]
    if len(values) >= 10 and top > 0:
        median = float(np.median(values))
        if median <= 0 or top > 3 * median:
            out.append("Isolated peak: the best value is far above the median of the grid (plateau weak, overfitting risk).")
    if "oos" in best:
        oos_v = best["oos"].get(metric)
        if oos_v is None or (top > 0 and (oos_v <= 0 or oos_v < 0.5 * top)):
            out.append("Out-of-sample result of the best combination is less than half the in-sample value (overfitting risk).")
    else:
        out.append("Ranking used the full period without an out-of-sample check.")
    axes = [res["x"]] + ([res["y"]] if res.get("y") else [])
    for axis, key in zip(axes, keys):
        v = best["x"] if key == res["x"]["key"] else best.get("y")
        if axis["values"] and len(axis["values"]) > 2 and v in (axis["values"][0], axis["values"][-1]):
            out.append(f"Best {key} lies on the edge of the grid: widen the range to confirm it is a true optimum.")
    return out
