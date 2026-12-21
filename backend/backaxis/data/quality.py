"""Data integrity inspector for OHLCV series.

``inspect_series`` works on any frame (raw provider data, an imported CSV or a
series read back from the SQLite cache) and reports, without modifying it:

* duplicate or out-of-order timestamps,
* missing (NaN / null) and non-positive prices,
* OHLC inconsistencies (``high < low``, open/close outside ``[low, high]``),
* bad ticks: log returns far outside the recent volatility, measured with a
  causal rolling robust scale (median absolute deviation of the previous bars,
  so a spike never hides itself), above a configurable threshold,
* unexpected gaps, with calendars that distinguish 24/7 crypto from markets that
  close on weekends, holidays and overnight.

Timestamps are always interpreted as UTC. The same function backs the API,
the Data view, the backtest result badge and the MCP server.
"""

from __future__ import annotations

from typing import Any

import numpy as np
import pandas as pd

from .providers import TIMEFRAMES

#: Default bad-tick threshold, in robust standard deviations of the recent returns.
BAD_TICK_SIGMA = 12.0
#: Bars of history used to measure the recent volatility for bad ticks.
BAD_TICK_WINDOW = 50
#: Calendar days without bars tolerated by markets with weekends and holidays.
MARKET_GAP_DAYS = {"15m": 4.0, "1h": 4.0, "4h": 4.0, "1d": 5.0, "1wk": 15.0}
SAMPLES = 5
ISSUE_KINDS = ("duplicates", "unsorted", "missing", "non_positive", "ohlc_inconsistent", "bad_ticks", "gaps")
#: Issues that make the series unusable as-is (as opposed to suspicious).
ERROR_KINDS = {"duplicates", "unsorted", "missing", "non_positive", "ohlc_inconsistent"}


def _ts_list(index: pd.Index, mask: np.ndarray) -> list[int]:
    pos = np.flatnonzero(mask)[:SAMPLES]
    out = []
    for p in pos:
        ts = index[p]
        try:
            out.append(int(pd.Timestamp(ts).timestamp()))
        except Exception:  # noqa: BLE001 - non-datetime index
            continue
    return out


def _unix(index: pd.Index) -> np.ndarray:
    if isinstance(index, pd.DatetimeIndex):
        idx = index if index.tz is not None else index.tz_localize("UTC")
        return np.asarray(idx.as_unit("ns").asi8 // 1_000_000_000, dtype=np.int64)
    return np.asarray(index, dtype=np.int64)


def is_continuous_market(asset_class: str | None) -> bool:
    return asset_class == "crypto"


def inspect_series(
    df: pd.DataFrame,
    timeframe: str | None = None,
    asset_class: str | None = None,
    bad_tick_sigma: float = BAD_TICK_SIGMA,
    window: int = BAD_TICK_WINDOW,
) -> dict[str, Any]:
    """Summary of the integrity issues of an OHLCV frame (never modifies it)."""
    counts = {k: 0 for k in ISSUE_KINDS}
    samples: dict[str, list[int]] = {k: [] for k in ISSUE_KINDS}
    n = 0 if df is None else len(df)
    base: dict[str, Any] = {
        "rows": n,
        "timeframe": timeframe,
        "asset_class": asset_class,
        "calendar": "24/7" if is_continuous_market(asset_class) else "sessions",
        "bad_tick_sigma": bad_tick_sigma,
        "first_ts": None,
        "last_ts": None,
    }
    if n == 0:
        return base | {"issues": counts, "samples": samples, "total": 0, "severity": "ok", "max_gap_days": 0.0}

    index = df.index
    ts = _unix(index)
    base["first_ts"] = int(ts.min())
    base["last_ts"] = int(ts.max())

    # ---------------------------------------------------------------- timestamps
    dup = pd.Index(ts).duplicated(keep="first")
    counts["duplicates"] = int(dup.sum())
    samples["duplicates"] = _ts_list(index, dup)
    back = np.r_[False, np.diff(ts) < 0]
    counts["unsorted"] = int(back.sum())
    samples["unsorted"] = _ts_list(index, back)

    # -------------------------------------------------------------------- prices
    cols = [c for c in ("open", "high", "low", "close") if c in df.columns]
    vals = df[cols].apply(pd.to_numeric, errors="coerce") if cols else pd.DataFrame(index=index)
    missing = vals.isna().any(axis=1).to_numpy() if cols else np.zeros(n, dtype=bool)
    if len(cols) < 4:
        missing = np.ones(n, dtype=bool)
    counts["missing"] = int(missing.sum())
    samples["missing"] = _ts_list(index, missing)
    nonpos = (vals <= 0).any(axis=1).to_numpy() & ~missing if cols else np.zeros(n, dtype=bool)
    if "volume" in df.columns:
        v = pd.to_numeric(df["volume"], errors="coerce").to_numpy(dtype=float)
        nonpos |= np.nan_to_num(v, nan=0.0) < 0
    counts["non_positive"] = int(nonpos.sum())
    samples["non_positive"] = _ts_list(index, nonpos)

    if len(cols) == 4:
        o, h, lo, c = (vals[k].to_numpy(dtype=float) for k in ("open", "high", "low", "close"))
        with np.errstate(invalid="ignore"):
            bad = (h < lo) | (o > h) | (o < lo) | (c > h) | (c < lo)
        bad &= ~missing
        counts["ohlc_inconsistent"] = int(bad.sum())
        samples["ohlc_inconsistent"] = _ts_list(index, bad)

        # ------------------------------------------------------------- bad ticks
        order = np.argsort(ts, kind="stable")
        cs = c[order]
        valid = np.isfinite(cs) & (cs > 0)
        with np.errstate(divide="ignore", invalid="ignore"):
            lr = np.full(len(cs), np.nan)
            lr[1:] = np.log(cs[1:] / cs[:-1])
        lr[~valid] = np.nan
        r = pd.Series(lr)
        med = r.rolling(window, min_periods=max(10, window // 3)).median().shift(1)
        mad = (r - med).abs().rolling(window, min_periods=max(10, window // 3)).median().shift(1)
        scale = (1.4826 * mad).to_numpy()
        z = np.abs((r - med).to_numpy()) / np.where(scale > 0, scale, np.nan)
        # A floor on the scale keeps near-constant series (stablecoins, pegged FX) quiet.
        floor_hit = np.abs(lr - med.to_numpy()) > 0.002
        spikes = np.nan_to_num(z, nan=0.0) > bad_tick_sigma
        spikes &= np.nan_to_num(floor_hit, nan=False).astype(bool)
        mask = np.zeros(n, dtype=bool)
        mask[order[spikes]] = True
        counts["bad_ticks"] = int(mask.sum())
        samples["bad_ticks"] = _ts_list(index, mask)

    # ---------------------------------------------------------------------- gaps
    max_gap_days = 0.0
    if timeframe in TIMEFRAMES and n > 2:
        uniq = np.unique(ts)
        step = np.diff(uniq).astype(float)
        bar = float(TIMEFRAMES[timeframe])
        if is_continuous_market(asset_class):
            limit = bar * 1.5
        else:
            limit = max(bar * 1.5, MARKET_GAP_DAYS.get(timeframe, 5.0) * 86_400)
        gap = step > limit
        counts["gaps"] = int(gap.sum())
        gap_ts = uniq[1:][gap][:SAMPLES]
        samples["gaps"] = [int(x) for x in gap_ts]
        max_gap_days = round(float(step.max()) / 86_400, 2) if len(step) else 0.0

    total = int(sum(counts.values()))
    severity = "ok"
    if any(counts[k] for k in ERROR_KINDS):
        severity = "error"
    elif total:
        severity = "warn"
    return base | {"issues": counts, "samples": samples, "total": total, "severity": severity,
                   "max_gap_days": max_gap_days}


def compact_summary(report: dict[str, Any]) -> dict[str, Any]:
    """The few fields shown next to a backtest result."""
    issues = {k: v for k, v in report.get("issues", {}).items() if v}
    return {
        "severity": report.get("severity", "ok"),
        "total": report.get("total", 0),
        "issues": issues,
        "rows": report.get("rows", 0),
        "calendar": report.get("calendar"),
        "max_gap_days": report.get("max_gap_days", 0.0),
    }
