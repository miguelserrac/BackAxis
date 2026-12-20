"""On-the-fly chart studies (overlays and oscillator panes) computed from cached candles."""

from __future__ import annotations

import math

import numpy as np
import pandas as pd

from . import indicators as ind

OVERLAYS = {"sma", "ema", "bollinger", "donchian", "keltner", "vwap", "supertrend", "atr_bands"}
OSCILLATORS = {"rsi", "macd", "stochastic", "adx", "atr"}


def _vals(s: pd.Series) -> list:
    return [None if not math.isfinite(v) else round(v, 6) for v in np.asarray(s, dtype=float).tolist()]


def _i(p: dict, k: str, d: int) -> int:
    return int(round(float(p.get(k, d))))


def _f(p: dict, k: str, d: float) -> float:
    return float(p.get(k, d))


def compute(df: pd.DataFrame, items: list[dict]) -> dict:
    h, l, c = df["high"], df["low"], df["close"]
    overlays, oscillators = [], []
    for it in items:
        t, p = it["type"], it.get("params", {}) or {}
        if t == "sma":
            n = _i(p, "period", 50)
            overlays.append({"id": f"sma{n}", "name": f"SMA {n}", "lines": [{"name": f"SMA {n}", "values": _vals(ind.sma(c, n))}]})
        elif t == "ema":
            n = _i(p, "period", 21)
            overlays.append({"id": f"ema{n}", "name": f"EMA {n}", "lines": [{"name": f"EMA {n}", "values": _vals(ind.ema(c, n))}]})
        elif t == "bollinger":
            n, k = _i(p, "period", 20), _f(p, "std", 2.0)
            lo, mid, up = ind.bollinger(c, n, k)
            overlays.append({"id": "bb", "name": f"BB {n} {k:g}", "band": True, "lines": [
                {"name": "Upper", "values": _vals(up)}, {"name": "Middle", "values": _vals(mid)}, {"name": "Lower", "values": _vals(lo)}]})
        elif t == "donchian":
            n = _i(p, "period", 20)
            up, lo = ind.donchian(h, l, n)
            overlays.append({"id": "dc", "name": f"Donchian {n}", "band": True, "lines": [
                {"name": "Upper", "values": _vals(up)}, {"name": "Lower", "values": _vals(lo)}]})
        elif t == "keltner":
            n, k = _i(p, "period", 20), _f(p, "mult", 2.0)
            lo, mid, up = ind.keltner(h, l, c, n, k, _i(p, "atr_period", 10))
            overlays.append({"id": "kc", "name": f"Keltner {n} {k:g}", "band": True, "lines": [
                {"name": "Upper", "values": _vals(up)}, {"name": "Middle", "values": _vals(mid)}, {"name": "Lower", "values": _vals(lo)}]})
        elif t == "vwap":
            anchor = str(p.get("anchor", "session"))
            overlays.append({"id": "vwap", "name": f"VWAP ({anchor})", "lines": [{"name": "VWAP", "values": _vals(ind.vwap(df, anchor, _i(p, "period", 20)))}]})
        elif t == "supertrend":
            n, k = _i(p, "period", 10), _f(p, "mult", 3.0)
            line, _ = ind.supertrend(h, l, c, n, k)
            overlays.append({"id": "st", "name": f"SuperTrend {n} {k:g}", "lines": [{"name": "SuperTrend", "values": _vals(line)}]})
        elif t == "atr_bands":
            n, k = _i(p, "period", 14), _f(p, "mult", 2.0)
            a = ind.atr(h, l, c, n)
            overlays.append({"id": "atrb", "name": f"ATR bands {n} {k:g}", "band": True, "lines": [
                {"name": "Upper", "values": _vals(c + k * a)}, {"name": "Lower", "values": _vals(c - k * a)}]})
        elif t == "rsi":
            n = _i(p, "period", 14)
            oscillators.append({"id": "rsi", "name": f"RSI {n}", "levels": [30, 70], "lines": [{"name": "RSI", "values": _vals(ind.rsi(c, n))}]})
        elif t == "macd":
            m, s, hist = ind.macd(c, _i(p, "fast", 12), _i(p, "slow", 26), _i(p, "signal", 9))
            oscillators.append({"id": "macd", "name": "MACD", "levels": [0], "histogram": _vals(hist), "lines": [
                {"name": "MACD", "values": _vals(m)}, {"name": "Signal", "values": _vals(s)}]})
        elif t == "stochastic":
            k_, d_ = ind.stochastic(h, l, c, _i(p, "k", 14), _i(p, "d", 3), _i(p, "smooth", 3))
            oscillators.append({"id": "stoch", "name": "Stochastic", "levels": [20, 80], "lines": [
                {"name": "%K", "values": _vals(k_)}, {"name": "%D", "values": _vals(d_)}]})
        elif t == "adx":
            a, pdi, mdi = ind.adx(h, l, c, _i(p, "period", 14))
            oscillators.append({"id": "adx", "name": "ADX", "levels": [20, 25], "lines": [
                {"name": "ADX", "values": _vals(a)}, {"name": "+DI", "values": _vals(pdi)}, {"name": "-DI", "values": _vals(mdi)}]})
        elif t == "atr":
            n = _i(p, "period", 14)
            oscillators.append({"id": "atr", "name": f"ATR {n}", "levels": [], "lines": [{"name": "ATR", "values": _vals(ind.atr(h, l, c, n))}]})
    return {"overlays": overlays, "oscillators": oscillators}
