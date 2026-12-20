"""Vectorized technical indicators (pandas/numpy, no Python loops)."""

from __future__ import annotations

import numpy as np
import pandas as pd


def sma(s: pd.Series, n: int) -> pd.Series:
    return s.rolling(int(n), min_periods=int(n)).mean()


def ema(s: pd.Series, n: int) -> pd.Series:
    return s.ewm(span=int(n), adjust=False, min_periods=int(n)).mean()


def rsi(close: pd.Series, n: int = 14) -> pd.Series:
    """Wilder's RSI."""
    delta = close.diff()
    gain = delta.clip(lower=0.0)
    loss = -delta.clip(upper=0.0)
    alpha = 1.0 / int(n)
    avg_gain = gain.ewm(alpha=alpha, adjust=False, min_periods=int(n)).mean()
    avg_loss = loss.ewm(alpha=alpha, adjust=False, min_periods=int(n)).mean()
    rs = avg_gain / avg_loss.replace(0.0, np.nan)
    out = 100.0 - 100.0 / (1.0 + rs)
    out = out.where(avg_loss != 0.0, 100.0)
    return out.where(avg_gain.notna())


def bollinger(close: pd.Series, n: int = 20, k: float = 2.0) -> tuple[pd.Series, pd.Series, pd.Series]:
    mid = sma(close, n)
    std = close.rolling(int(n), min_periods=int(n)).std(ddof=0)
    return mid - k * std, mid, mid + k * std


def macd(close: pd.Series, fast: int = 12, slow: int = 26, signal: int = 9) -> tuple[pd.Series, pd.Series, pd.Series]:
    line = ema(close, fast) - ema(close, slow)
    sig = line.ewm(span=int(signal), adjust=False, min_periods=int(signal)).mean()
    return line, sig, line - sig


def donchian(high: pd.Series, low: pd.Series, n: int) -> tuple[pd.Series, pd.Series]:
    """Upper/lower channel of the *previous* n bars (excludes the current bar)."""
    upper = high.rolling(int(n), min_periods=int(n)).max().shift(1)
    lower = low.rolling(int(n), min_periods=int(n)).min().shift(1)
    return upper, lower


def cross_above(a: pd.Series, b: pd.Series | float) -> pd.Series:
    b_prev = b.shift(1) if isinstance(b, pd.Series) else b
    return ((a > b) & (a.shift(1) <= b_prev)).fillna(False)


def cross_below(a: pd.Series, b: pd.Series | float) -> pd.Series:
    b_prev = b.shift(1) if isinstance(b, pd.Series) else b
    return ((a < b) & (a.shift(1) >= b_prev)).fillna(False)


# --------------------------------------------------------------------------- extended set
def wma(s: pd.Series, n: int) -> pd.Series:
    n = int(n)
    w = np.arange(1, n + 1, dtype=float)
    return s.rolling(n, min_periods=n).apply(lambda x: np.dot(x, w) / w.sum(), raw=True)


def true_range(high: pd.Series, low: pd.Series, close: pd.Series) -> pd.Series:
    prev = close.shift(1)
    return pd.concat([high - low, (high - prev).abs(), (low - prev).abs()], axis=1).max(axis=1)


def atr(high: pd.Series, low: pd.Series, close: pd.Series, n: int = 14) -> pd.Series:
    """Wilder's Average True Range."""
    return true_range(high, low, close).ewm(alpha=1.0 / int(n), adjust=False, min_periods=int(n)).mean()


def adx(high: pd.Series, low: pd.Series, close: pd.Series, n: int = 14) -> tuple[pd.Series, pd.Series, pd.Series]:
    """Wilder's ADX with +DI / -DI."""
    up = high.diff()
    down = -low.diff()
    plus_dm = pd.Series(np.where((up > down) & (up > 0), up, 0.0), index=high.index)
    minus_dm = pd.Series(np.where((down > up) & (down > 0), down, 0.0), index=high.index)
    alpha = 1.0 / int(n)
    tr = true_range(high, low, close).ewm(alpha=alpha, adjust=False, min_periods=int(n)).mean()
    plus_di = 100 * plus_dm.ewm(alpha=alpha, adjust=False, min_periods=int(n)).mean() / tr
    minus_di = 100 * minus_dm.ewm(alpha=alpha, adjust=False, min_periods=int(n)).mean() / tr
    dx = 100 * (plus_di - minus_di).abs() / (plus_di + minus_di).replace(0, np.nan)
    return dx.ewm(alpha=alpha, adjust=False, min_periods=int(n)).mean(), plus_di, minus_di


def keltner(high: pd.Series, low: pd.Series, close: pd.Series, n: int = 20, mult: float = 2.0, atr_n: int = 10) -> tuple[pd.Series, pd.Series, pd.Series]:
    mid = ema(close, n)
    rng = atr(high, low, close, atr_n)
    return mid - mult * rng, mid, mid + mult * rng


def supertrend(high: pd.Series, low: pd.Series, close: pd.Series, n: int = 10, mult: float = 3.0) -> tuple[pd.Series, pd.Series]:
    """SuperTrend line and direction (+1 up / -1 down). Recursive by definition (single pass)."""
    a = atr(high, low, close, n).to_numpy()
    hl2 = ((high + low) / 2).to_numpy()
    c = close.to_numpy()
    upper = hl2 + mult * a
    lower = hl2 - mult * a
    m = len(c)
    line = np.full(m, np.nan)
    direction = np.zeros(m)
    fu, fl = np.nan, np.nan
    d = 1
    for i in range(m):
        if np.isnan(a[i]):
            continue
        if np.isnan(fu):
            fu, fl = upper[i], lower[i]
        else:
            fu = upper[i] if (upper[i] < fu or c[i - 1] > fu) else fu
            fl = lower[i] if (lower[i] > fl or c[i - 1] < fl) else fl
        if d == 1 and c[i] < fl:
            d = -1
        elif d == -1 and c[i] > fu:
            d = 1
        line[i] = fl if d == 1 else fu
        direction[i] = d
    return pd.Series(line, index=close.index), pd.Series(direction, index=close.index)


def stochastic(high: pd.Series, low: pd.Series, close: pd.Series, k: int = 14, d: int = 3, smooth: int = 3) -> tuple[pd.Series, pd.Series]:
    ll = low.rolling(int(k), min_periods=int(k)).min()
    hh = high.rolling(int(k), min_periods=int(k)).max()
    raw = 100 * (close - ll) / (hh - ll).replace(0, np.nan)
    k_line = raw.rolling(int(smooth), min_periods=int(smooth)).mean()
    return k_line, k_line.rolling(int(d), min_periods=int(d)).mean()


def stoch_rsi(close: pd.Series, rsi_n: int = 14, stoch_n: int = 14, k: int = 3, d: int = 3) -> tuple[pd.Series, pd.Series]:
    r = rsi(close, rsi_n)
    ll = r.rolling(int(stoch_n), min_periods=int(stoch_n)).min()
    hh = r.rolling(int(stoch_n), min_periods=int(stoch_n)).max()
    raw = 100 * (r - ll) / (hh - ll).replace(0, np.nan)
    k_line = raw.rolling(int(k), min_periods=int(k)).mean()
    return k_line, k_line.rolling(int(d), min_periods=int(d)).mean()


def vwap(df: pd.DataFrame, anchor: str = "session", n: int = 20) -> pd.Series:
    """Anchored VWAP: 'session' (daily), 'week', 'month' or 'rolling' (n bars)."""
    tp = (df["high"] + df["low"] + df["close"]) / 3
    vol = df["volume"].where(df["volume"] > 0, 1.0)  # forex/indices often have no volume
    pv = tp * vol
    if anchor == "rolling":
        return pv.rolling(int(n), min_periods=int(n)).sum() / vol.rolling(int(n), min_periods=int(n)).sum()
    idx = df.index
    if anchor == "week":
        key = idx.tz_localize(None).to_period("W").astype(str) if idx.tz is not None else idx.to_period("W").astype(str)
    elif anchor == "month":
        key = idx.tz_localize(None).to_period("M").astype(str) if idx.tz is not None else idx.to_period("M").astype(str)
    else:
        key = idx.normalize()
    return pv.groupby(key).cumsum() / vol.groupby(key).cumsum()


def relative_volume(volume: pd.Series, n: int = 20) -> pd.Series:
    avg = volume.rolling(int(n), min_periods=int(n)).mean().shift(1)
    return volume / avg.replace(0, np.nan)


def rolling_vol(close: pd.Series, n: int = 20) -> pd.Series:
    """Per-bar standard deviation of returns over the trailing n bars."""
    return close.pct_change().rolling(int(n), min_periods=int(n)).std()


def heikin_ashi(df: pd.DataFrame) -> pd.DataFrame:
    ha_close = (df["open"] + df["high"] + df["low"] + df["close"]) / 4
    o = df["open"].to_numpy().copy()
    hc = ha_close.to_numpy()
    for i in range(1, len(o)):
        o[i] = (o[i - 1] + hc[i - 1]) / 2
    ha_open = pd.Series(o, index=df.index)
    return pd.DataFrame(
        {
            "open": ha_open,
            "high": pd.concat([df["high"], ha_open, ha_close], axis=1).max(axis=1),
            "low": pd.concat([df["low"], ha_open, ha_close], axis=1).min(axis=1),
            "close": ha_close,
        }
    )
