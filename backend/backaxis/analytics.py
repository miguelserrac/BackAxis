"""Tearsheet analytics: monthly returns, trade breakdowns, rolling statistics, IS/OOS split."""

from __future__ import annotations

import math

import numpy as np
import pandas as pd

from . import indicators as ind
from .engine import Trade
from .metrics import compute_metrics


def _clean(values) -> list:
    out = []
    for v in np.asarray(values, dtype=float).tolist():
        out.append(None if (v is None or not math.isfinite(v)) else round(v, 6))
    return out


def monthly_returns(equity: pd.Series) -> list[dict]:
    if equity.empty:
        return []
    idx = equity.index.tz_localize(None) if equity.index.tz is not None else equity.index
    eq = pd.Series(equity.to_numpy(), index=idx)
    month_end = eq.resample("ME").last().dropna()
    prev = month_end.shift(1)
    prev.iloc[0] = eq.iloc[0]
    rets = month_end / prev - 1.0
    year_end = eq.resample("YE").last().dropna()
    yprev = year_end.shift(1)
    yprev.iloc[0] = eq.iloc[0]
    yrets = year_end / yprev - 1.0
    out = []
    for year in sorted({d.year for d in rets.index}):
        months: list[float | None] = [None] * 12
        for d, v in rets[rets.index.year == year].items():
            months[d.month - 1] = round(float(v) * 100.0, 4)
        total = yrets[yrets.index.year == year]
        out.append({"year": int(year), "months": months, "total": round(float(total.iloc[0]) * 100.0, 4) if len(total) else None})
    return out


def _group_stats(trades: list[Trade], key) -> dict:
    groups: dict = {}
    for t in trades:
        k = key(t)
        if k is None:
            continue
        groups.setdefault(k, []).append(t)
    out = {}
    for k, ts in groups.items():
        rets = [t.return_pct * 100.0 for t in ts]
        out[k] = {
            "trades": len(ts),
            "win_rate_pct": 100.0 * sum(1 for t in ts if t.pnl > 0) / len(ts),
            "avg_return_pct": float(np.mean(rets)),
            "pnl": float(sum(t.pnl for t in ts)),
        }
    return out


def breakdowns(trades: list[Trade], df: pd.DataFrame, intraday: bool) -> dict:
    atr_pct = (ind.atr(df["high"], df["low"], df["close"], 14) / df["close"]).to_numpy()
    valid = atr_pct[~np.isnan(atr_pct)]
    q1, q2 = (np.percentile(valid, [33.3, 66.7]) if len(valid) else (np.nan, np.nan))

    def regime(t: Trade):
        v = atr_pct[t.signal_index] if t.signal_index < len(atr_pct) else np.nan
        if np.isnan(v):
            return None
        return "low" if v <= q1 else "mid" if v <= q2 else "high"

    return {
        "weekday": _group_stats(trades, lambda t: int(t.entry_time.dayofweek)),
        "hour": _group_stats(trades, lambda t: int(t.entry_time.hour)) if intraday else {},
        "regime": _group_stats(trades, regime),
        "direction": _group_stats(trades, lambda t: "long" if t.direction == 1 else "short"),
        "regime_thresholds_pct": [None if np.isnan(q1) else float(q1 * 100), None if np.isnan(q2) else float(q2 * 100)],
    }


def rolling(equity: pd.Series, bench_close: pd.Series, window: int, ppy: float) -> dict:
    r = equity.pct_change()
    b = bench_close.reindex(equity.index).ffill().pct_change()
    mean = r.rolling(window, min_periods=window).mean()
    sd = r.rolling(window, min_periods=window).std()
    sharpe = mean / sd.replace(0, np.nan) * math.sqrt(ppy)
    cov = r.rolling(window, min_periods=window).cov(b)
    var_b = b.rolling(window, min_periods=window).var()
    beta = cov / var_b.replace(0, np.nan)
    corr = r.rolling(window, min_periods=window).corr(b)
    return {"window": int(window), "sharpe": _clean(sharpe), "beta": _clean(beta), "correlation": _clean(corr)}


def split_index(index: pd.DatetimeIndex, mode: str, ratio: float, date: str | None) -> int | None:
    n = len(index)
    if mode == "ratio":
        cut = int(round(n * (1.0 - ratio)))
    elif mode == "date" and date:
        ts = pd.Timestamp(date)
        ts = ts.tz_localize("UTC") if ts.tzinfo is None else ts.tz_convert("UTC")
        cut = int(index.searchsorted(ts))
    else:
        return None
    return cut if 20 <= cut <= n - 20 else None


def split_metrics(equity: pd.Series, benchmark: pd.Series, trades: list[Trade], position: pd.Series,
                  cut: int, initial: float, ppy: float) -> dict:
    is_eq, oos_eq = equity.iloc[:cut], equity.iloc[cut - 1 :]
    is_b, oos_b = benchmark.iloc[:cut], benchmark.iloc[cut - 1 :]
    is_tr = [t for t in trades if t.entry_index < cut]
    oos_tr = [t for t in trades if t.entry_index >= cut]
    is_m = compute_metrics(is_eq, is_b * (initial / is_b.iloc[0]), is_tr, float(is_eq.iloc[0]), position.iloc[:cut], ppy)
    oos_start = float(oos_eq.iloc[0])
    oos_m = compute_metrics(oos_eq, oos_b * (oos_start / oos_b.iloc[0]), oos_tr, oos_start, position.iloc[cut - 1 :], ppy)
    return {"index": int(cut), "time": int(equity.index[cut].timestamp()), "is": is_m, "oos": oos_m}
