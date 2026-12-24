"""Shared helpers of the reference exporter: encoding, synthetic series and the offline provider."""

from __future__ import annotations

import gzip
import json
import math
import re
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
FIXTURES = ROOT / "tests" / "fixtures"
sys.path.insert(0, str(ROOT / "backend"))

import numpy as np  # noqa: E402
import pandas as pd  # noqa: E402

COLS = ("open", "high", "low", "close", "volume")


# ------------------------------------------------------------------ encoding
def enc(x):
    """JSON-safe copy: NaN and infinities become the strings "nan", "inf" and "-inf" (None stays null)."""
    if isinstance(x, dict):
        return {str(k): enc(v) for k, v in x.items()}
    if isinstance(x, (list, tuple)):
        return [enc(v) for v in x]
    if isinstance(x, (pd.Series, pd.Index, np.ndarray)):
        return enc(np.asarray(x).tolist())
    if isinstance(x, np.generic):
        return enc(x.item())
    if isinstance(x, float) and not math.isfinite(x):
        return "nan" if math.isnan(x) else ("inf" if x > 0 else "-inf")
    return x


def write(name: str, data) -> None:
    """Deterministic gzip (fixed mtime), so regenerating identical data gives identical files."""
    path = FIXTURES / f"{name}.json.gz"
    path.parent.mkdir(parents=True, exist_ok=True)
    raw = json.dumps(enc(data), ensure_ascii=False, separators=(",", ":"), allow_nan=False).encode("utf-8")
    with open(path, "wb") as f, gzip.GzipFile(filename="", mode="wb", fileobj=f, mtime=0, compresslevel=9) as gz:
        gz.write(raw)
    print(f"{name}: {len(raw) / 1e6:.2f} MB raw, {path.stat().st_size / 1e6:.2f} MB gz", flush=True)


def on(flags) -> list[int]:
    return np.flatnonzero(np.asarray(flags, dtype=bool)).tolist()


TIMING = [
    (re.compile(r"(data|datos) [\d.,]+ ms · (engine|motor) [\d.,]+ ms"), r"\1 <T> ms · \2 <T> ms"),
    (re.compile(r"[\d.,]+ ?s \("), "<T>s ("),
    (re.compile(r"(folds in|ventanas en) [\d.,]+ ?s"), r"\1 <T>s"),
    (re.compile(r"(errors|errores) · [\d.,]+ ?s$"), r"\1 · <T>s"),
]
VOLATILE = {"elapsed_ms", "timing_ms", "scanned_at", "run_ref", "run_id", "uptime_s", "elapsed_s"}


def stable(x, key: str | None = None):
    """Drops wall-clock values: timing fields, log offsets and the timings written inside log lines."""
    if isinstance(x, dict):
        out = {}
        for k, v in x.items():
            if k in VOLATILE:
                continue
            if k == "log" and isinstance(v, list):
                out[k] = [{"level": e["level"], "msg": mask(e["msg"])} for e in v]
            else:
                out[k] = stable(v, k)
        return out
    if isinstance(x, (list, tuple)):
        return [stable(v) for v in x]
    return x


def mask(msg: str) -> str:
    for rx, rep in TIMING:
        msg = rx.sub(rep, msg)
    return msg


# -------------------------------------------------------------------- series
def make_ohlcv(n=600, seed=7, start="2020-01-01", freq="D", vol=0.015, drift=0.0004, base=100.0, gap=0.003,
               wick=0.006) -> pd.DataFrame:
    """Same recipe as backend/tests/conftest.py, with configurable volatility, gaps and price scale."""
    rng = np.random.default_rng(seed)
    rets = rng.normal(drift, vol, n)
    close = base * np.exp(np.cumsum(rets))
    open_ = np.r_[close[0], close[:-1]] * (1 + rng.normal(0, gap, n))
    high = np.maximum(open_, close) * (1 + np.abs(rng.normal(0, wick, n)))
    low = np.minimum(open_, close) * (1 - np.abs(rng.normal(0, wick, n)))
    volume = rng.integers(1_000, 10_000, n).astype(float)
    idx = pd.date_range(start, periods=n, freq=freq, tz="UTC")
    return pd.DataFrame({"open": open_, "high": high, "low": low, "close": close, "volume": volume}, index=idx)


def session_hours(n_days: int, seed: int, start: str = "2023-10-02", hours=range(14, 21), **kw) -> pd.DataFrame:
    """Hourly bars of a US-like session on business days (crosses two daylight-saving changes)."""
    days = pd.date_range(start, periods=n_days, freq="B", tz="UTC")
    idx = pd.DatetimeIndex([d + pd.Timedelta(hours=h, minutes=30) for d in days for h in hours])
    df = make_ohlcv(len(idx), seed=seed, vol=0.004, gap=0.001, wick=0.002, **kw)
    df.index = idx
    return df


def aggregate(df: pd.DataFrame, rule: str) -> pd.DataFrame:
    return df.resample(rule).agg({"open": "first", "high": "max", "low": "min", "close": "last", "volume": "sum"}).dropna()


def build_series() -> dict[str, pd.DataFrame]:
    s: dict[str, pd.DataFrame] = {}
    s["daily"] = make_ohlcv(600, seed=7)
    for k in (1, 2, 3):
        s[f"daily{k}"] = make_ohlcv(700, seed=k)
    s["business"] = make_ohlcv(1300, seed=11, start="2017-01-02", freq="B")
    s["gappy"] = make_ohlcv(700, seed=21, start="2018-01-01", freq="B", vol=0.03, gap=0.035, wick=0.012)
    s["volatile"] = make_ohlcv(900, seed=22, start="2019-01-01", vol=0.045, gap=0.004, wick=0.02, base=20_000.0)
    s["uptrend"] = make_ohlcv(500, seed=23, drift=0.004, vol=0.01)
    s["downtrend"] = make_ohlcv(500, seed=24, drift=-0.004, vol=0.012)
    s["penny"] = make_ohlcv(500, seed=25, vol=0.05, wick=0.02, base=0.000012)
    s["session_1h"] = session_hours(130, seed=31)
    s["crypto_15m"] = make_ohlcv(2000, seed=32, start="2024-02-20", freq="15min", vol=0.003, gap=0.0004, wick=0.0015, base=50_000)
    s["crypto_4h"] = make_ohlcv(900, seed=33, start="2023-06-01", freq="4h", vol=0.012, gap=0.0005, wick=0.004, base=30_000)
    s["weekly"] = make_ohlcv(320, seed=34, start="2016-01-04", freq="7D", vol=0.028, gap=0.006, wick=0.012)

    # Hourly bars and the daily bars built from them: lower timeframe of the sub_timeframe policy.
    sub = make_ohlcv(24 * 220, seed=41, start="2022-01-01", freq="h", vol=0.006, gap=0.0002, wick=0.002)
    s["sub_daily"] = aggregate(sub, "1D")
    holes = np.ones(len(sub), dtype=bool)
    holes[24 * 60 : 24 * 75] = False  # no lower-timeframe data for two weeks
    s["sub_hourly"] = sub[holes]

    nan = make_ohlcv(400, seed=51)
    rng = np.random.default_rng(52)
    for col, k in zip(COLS, (6, 6, 6, 8, 10)):
        nan.iloc[np.sort(rng.choice(np.arange(5, 395), size=k, replace=False)), nan.columns.get_loc(col)] = np.nan
    s["nan"] = nan
    lead = make_ohlcv(200, seed=53)
    lead.iloc[:12, :4] = np.nan
    s["nan_lead"] = lead
    zero = make_ohlcv(400, seed=54)
    zero.iloc[50:120, 4] = 0.0
    zero.iloc[200:203, 4] = 0.0
    s["zero_volume"] = zero
    allzero = make_ohlcv(300, seed=55)
    allzero["volume"] = 0.0
    s["no_volume"] = allzero

    flat = make_ohlcv(150, seed=56)
    flat[["open", "high", "low", "close"]] = 100.0
    s["flat"] = flat
    steps = make_ohlcv(300, seed=57)
    level = np.repeat([100.0, 100.0, 103.0, 97.0, 97.0, 110.0, 110.0, 99.0, 99.0, 99.0], 30)
    for col in COLS[:4]:
        steps[col] = level
    s["steps"] = steps
    ticks = make_ohlcv(600, seed=58, vol=0.02)
    for col in COLS[:4]:  # coarse tick size: many exact ties between prices, levels and averages
        ticks[col] = np.round(ticks[col] * 2) / 2
    s["ticks"] = ticks
    for n in (1, 2, 3, 5, 14, 15, 20, 21, 30, 45):
        s[f"short{n}"] = make_ohlcv(n, seed=60 + n, vol=0.03)
    return s


def encode_series(df: pd.DataFrame) -> dict:
    out = {"t": (df.index.as_unit("ns").asi8 // 1_000_000_000).tolist()}
    for col, key in zip(COLS, "ohlcv"):
        out[key] = df[col].tolist()
    return out


_series: dict[str, pd.DataFrame] = {}


def series(name: str) -> pd.DataFrame:
    """The series as read back from its fixture file (what the Rust tests see)."""
    if name not in _series:
        with gzip.open(FIXTURES / "series" / f"{name}.json.gz", "rt", encoding="utf-8") as f:
            d = json.load(f)
        idx = pd.to_datetime(np.asarray(d["t"], dtype=np.int64), unit="s", utc=True)
        arr = {c: np.array([np.nan if v == "nan" else v for v in d[k]], dtype=np.float64) for c, k in zip(COLS, "ohlcv")}
        _series[name] = pd.DataFrame(arr, index=idx)
    return _series[name].copy()


# ------------------------------------------------------------------ provider
#: (symbol, timeframe) -> series served by the offline provider, shared with the Rust tests.
PROVIDER: dict[tuple[str, str], str] = {}


def build_provider() -> dict[tuple[str, str], pd.DataFrame]:
    def eq(seed, **kw):
        return make_ohlcv(2300, seed=seed, start="2014-01-02", freq="B", **kw)

    fx = make_ohlcv(2300, seed=110, start="2014-01-02", freq="B", vol=0.004, gap=0.0005, wick=0.001, base=1.1, drift=0.0)
    late = make_ohlcv(1900, seed=111, start="2015-07-16", freq="B", vol=0.005, gap=0.0005, wick=0.001, base=1.5, drift=0.0)
    partial = make_ohlcv(2240, seed=112, start="2014-03-27", freq="B", vol=0.005, gap=0.0005, wick=0.001, base=110.0, drift=0.0)
    hourly = make_ohlcv(24 * 400, seed=113, start="2021-01-01", freq="h", vol=0.006, gap=0.0002, wick=0.002, base=30_000)
    aapl_1h = session_hours(520, seed=114, start="2020-01-02")
    spy_h = session_hours(500, seed=115, start="2020-01-02")
    return {
        ("AAPL", "1d"): eq(101),
        ("MSFT", "1d"): eq(102, vol=0.012),
        ("SPY", "1d"): eq(103, vol=0.01, drift=0.0005),
        ("QQQ", "1d"): eq(104, vol=0.013),
        ("GLD", "1d"): eq(105, vol=0.009, drift=0.0001),
        ("SAN.MC", "1d"): eq(106, base=4.0),
        ("VOD.L", "1d"): eq(107, base=150.0, vol=0.014),
        ("7203.T", "1d"): eq(108, base=2000.0),
        ("EURUSD=X", "1d"): fx,
        ("GBPUSD=X", "1d"): late,
        ("USDJPY=X", "1d"): partial,
        ("BTC-USD", "1d"): make_ohlcv(3200, seed=109, start="2014-01-01", vol=0.035, base=700.0, drift=0.001),
        ("BTC/USDT", "1h"): hourly,
        ("BTC/USDT", "1d"): aggregate(hourly, "1D"),
        ("BTC/USDT", "4h"): aggregate(hourly, "4h"),
        ("AAPL", "1h"): aapl_1h,
        ("SPY", "1h"): spy_h,
        ("SPY", "1wk"): make_ohlcv(460, seed=116, start="2014-01-06", freq="7D", vol=0.022, wick=0.01),
        ("TINY", "1d"): make_ohlcv(40, seed=117, start="2019-01-01"),
        ("DIRTY", "1d"): dirty(),
    }


def dirty() -> pd.DataFrame:
    """Structurally valid rows with crash bars and calendar holes (data-quality findings in a backtest)."""
    df = make_ohlcv(700, seed=118, start="2016-01-04", freq="B")
    for k in (200, 420):
        df.iloc[k, 3] = df.iloc[k - 1, 3] * 0.6
        df.iloc[k, 2] = df.iloc[k, 3] * 0.99
    return df.drop(df.index[300:312])


def provider_name(symbol: str, tf: str) -> str:
    return "provider/" + re.sub(r"[^A-Za-z0-9]+", "_", symbol).strip("_") + "_" + tf


def load_provider() -> dict[tuple[str, str], str]:
    if not PROVIDER:
        with gzip.open(FIXTURES / "provider.json.gz", "rt", encoding="utf-8") as f:
            for e in json.load(f):
                PROVIDER[(e["symbol"], e["timeframe"])] = e["series"]
    return PROVIDER


def fake_fetch(symbol, timeframe, start, end):
    from backaxis.data import DataError

    name = load_provider().get((symbol, timeframe))
    if name is None:
        raise DataError(f"No data for {symbol}")
    d = series(name)
    return d[(d.index >= pd.Timestamp(start)) & (d.index <= pd.Timestamp(end))]


def market_data():
    from backaxis.data import MarketData, Store

    store = Store(Path(tempfile.mkdtemp(prefix="backaxis-ref-")) / "ref.db")
    return MarketData(store, fetchers={"yfinance": fake_fetch, "ccxt": fake_fetch})
