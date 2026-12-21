"""Market data providers.

* ``yfinance`` for stocks, ETFs, indices and forex (``AAPL``, ``SPY``, ``EURUSD=X``).
* ``ccxt`` for crypto pairs (``BTC/USDT``) with Binance as the default exchange.
* CSV import for user supplied files (stored in the cache under ``CSV:<name>``).

Every provider returns a DataFrame indexed by a UTC ``DatetimeIndex`` with the
columns ``open, high, low, close, volume``.
"""

from __future__ import annotations

import io
from datetime import datetime, timedelta, timezone

import numpy as np
import pandas as pd

from ..i18n import tr
from .cache import PRICE_RETURN, TOTAL_RETURN, empty_ohlcv, to_unix
from .retry import OfflineError, is_offline_error, with_retries

TIMEFRAMES: dict[str, int] = {
    "15m": 15 * 60,
    "1h": 60 * 60,
    "4h": 4 * 60 * 60,
    "1d": 24 * 60 * 60,
    "1wk": 7 * 24 * 60 * 60,
}

# yfinance only serves intraday data for a limited look-back window.
YF_MAX_LOOKBACK_DAYS = {"15m": 59, "1h": 729, "4h": 729}

CCXT_TIMEFRAMES = {"15m": "15m", "1h": "1h", "4h": "4h", "1d": "1d", "1wk": "1w"}
#: Default backup exchanges tried, in order, when the preferred one fails for a pair
#: (network error, regional restriction, symbol not listed). Configurable in Settings.
CCXT_FALLBACK_EXCHANGES = ["kraken", "coinbase", "okx", "kucoin", "bybit", "binance"]

OHLCV = ["open", "high", "low", "close", "volume"]


class DataError(RuntimeError):
    """Raised when market data cannot be obtained."""

    def __init__(self, message: str = "", offline: bool = False) -> None:
        super().__init__(message)
        self.offline = offline


def supports_adjustment(symbol: str) -> bool:
    """True when the provider distinguishes total return from price return for the symbol."""
    from ..assets import classify

    return detect_source(symbol) == "yfinance" and classify(symbol) in ("equity", "index", "future")


def detect_source(symbol: str) -> str:
    s = symbol.strip()
    if s.upper().startswith("CSV:"):
        return "csv"
    if s.upper().startswith("DEMO:"):
        return "demo"
    if "/" in s:
        return "ccxt"
    return "yfinance"


def normalize_symbol(symbol: str) -> str:
    s = symbol.strip()
    if s.upper().startswith("CSV:"):
        return "CSV:" + s[4:].strip()
    return s.upper()


def _to_utc(dt: datetime) -> datetime:
    return dt.replace(tzinfo=timezone.utc) if dt.tzinfo is None else dt.astimezone(timezone.utc)


def _clean(df: pd.DataFrame) -> pd.DataFrame:
    """Normalizes a provider frame; the repairs made are recorded in ``df.attrs["repairs"]``."""
    if df is None or df.empty:
        return empty_ohlcv()
    df = df[OHLCV].astype(float)
    n0 = len(df)
    dups = int(df.index.duplicated(keep="last").sum())
    df = df[~df.index.duplicated(keep="last")].sort_index()
    n1 = len(df)
    df = df.dropna(subset=["open", "high", "low", "close"])
    missing = n1 - len(df)
    n2 = len(df)
    df = df[(df["close"] > 0) & (df["open"] > 0)]
    non_positive = n2 - len(df)
    # Repair inconsistent bars (some feeds report high < open, etc.)
    hi = df[["open", "high", "close"]].max(axis=1)
    lo = df[["open", "low", "close"]].min(axis=1)
    repaired = int(((hi != df["high"]) | (lo != df["low"])).sum())
    df = df.assign(high=hi, low=lo)
    df.attrs["repairs"] = {"rows_in": n0, "duplicates": dups, "missing": missing, "non_positive": non_positive,
                           "ohlc_repaired": repaired}
    return df


# --------------------------------------------------------------------------- yfinance
def fetch_yfinance(symbol: str, timeframe: str, start: datetime, end: datetime,
                   adjustment: str = TOTAL_RETURN, sleep=None) -> pd.DataFrame:
    """Yahoo Finance candles. ``total_return`` adjusts for splits and dividends;
    ``price_return`` is adjusted for splits only (dividends are not reinvested)."""
    import yfinance as yf  # imported lazily: heavy module

    start, end = _to_utc(start), _to_utc(end)
    if timeframe in YF_MAX_LOOKBACK_DAYS:
        earliest = datetime.now(timezone.utc) - timedelta(days=YF_MAX_LOOKBACK_DAYS[timeframe])
        if start < earliest:
            start = earliest
        if start >= end:
            return empty_ohlcv()
    interval = "1h" if timeframe == "4h" else timeframe
    adjusted = adjustment != PRICE_RETURN

    def call():
        return yf.Ticker(symbol).history(
            start=start.strftime("%Y-%m-%d") if timeframe in ("1d", "1wk") else start,
            end=(end + timedelta(days=1)).strftime("%Y-%m-%d") if timeframe in ("1d", "1wk") else end,
            interval=interval,
            auto_adjust=adjusted,
            actions=False,
            raise_errors=True,
            timeout=15,
        )

    try:
        raw = with_retries(call, **({"sleep": sleep} if sleep else {}))
    except OfflineError as exc:
        raise DataError(tr("No connection: {error}", error=exc), offline=True) from exc
    except Exception as exc:  # network errors, delisted tickers, rate limits...
        raise DataError(tr("Yahoo Finance request failed for {symbol}: {error}", symbol=symbol, error=exc),
                        offline=is_offline_error(exc)) from exc
    if raw is None or raw.empty:
        return empty_ohlcv()
    raw = raw.rename(columns=str.lower)
    if not adjusted and "adj close" in raw:
        raw = raw.drop(columns=["adj close"])
    if "volume" not in raw:
        raw["volume"] = 0.0
    idx = pd.DatetimeIndex(raw.index)
    if timeframe in ("1d", "1wk"):
        # Daily/weekly bars: keep the exchange calendar date at 00:00 UTC.
        local = idx.tz_localize(None) if idx.tz is not None else idx
        idx = pd.DatetimeIndex(local.normalize()).tz_localize("UTC")
    else:
        idx = idx.tz_convert("UTC") if idx.tz is not None else idx.tz_localize("UTC")
    raw.index = idx
    df = _clean(raw)
    if timeframe == "4h":
        df = resample_ohlcv(df, "4h")
    return df


def resample_ohlcv(df: pd.DataFrame, rule: str) -> pd.DataFrame:
    if df.empty:
        return df
    agg = df.resample(rule, origin="start_day", label="left", closed="left").agg(
        {"open": "first", "high": "max", "low": "min", "close": "last", "volume": "sum"}
    )
    return agg.dropna(subset=["open", "close"])


# --------------------------------------------------------------------------- ccxt
def _make_exchange(name: str):
    import ccxt  # imported lazily: heavy module

    if not hasattr(ccxt, name):
        raise DataError(tr("Unknown exchange '{name}'", name=name))
    return getattr(ccxt, name)({"enableRateLimit": True, "timeout": 20_000})


def fetch_ccxt(
    symbol: str,
    timeframe: str,
    start: datetime,
    end: datetime,
    exchange: str = "binance",
    exchange_factory=None,
    fallbacks: list[str] | None = None,
    sleep=None,
) -> tuple[pd.DataFrame, str]:
    """Download OHLCV from a ccxt exchange, paginating until ``end``.

    Every page is retried with exponential backoff and jitter on rate limits and
    timeouts. When the preferred exchange still fails for the pair (network error,
    regional restriction, symbol not listed), the backup exchanges are tried in
    order. Returns the data and the exchange that answered.
    """
    factory = exchange_factory or _make_exchange
    tf = CCXT_TIMEFRAMES[timeframe]
    start_ms = int(_to_utc(start).timestamp() * 1000)
    end_ms = int(_to_utc(end).timestamp() * 1000)
    backups = CCXT_FALLBACK_EXCHANGES if fallbacks is None else fallbacks
    candidates = list(dict.fromkeys([exchange] + [str(e).strip().lower() for e in backups if str(e).strip()]))
    errors: list[str] = []
    retry_kw = {"sleep": sleep} if sleep else {}
    offline = False
    for name in candidates:
        try:
            ex = factory(name)
            rows: list[list[float]] = []
            since = start_ms
            step_ms = TIMEFRAMES[timeframe] * 1000
            guard = 0
            while since <= end_ms and guard < 2000:
                guard += 1
                batch = with_retries(lambda: ex.fetch_ohlcv(symbol, tf, since=since, limit=1000), **retry_kw)
                if not batch:
                    break
                rows.extend(batch)
                last = int(batch[-1][0])
                if last < since:
                    break
                since = last + step_ms
                if len(batch) < 2:
                    break
            if not rows:
                return empty_ohlcv(), name
            arr = np.asarray(rows, dtype=np.float64)
            arr = arr[(arr[:, 0] >= start_ms) & (arr[:, 0] <= end_ms)]
            idx = pd.to_datetime(arr[:, 0].astype(np.int64), unit="ms", utc=True)
            df = pd.DataFrame(arr[:, 1:6], index=idx, columns=OHLCV)
            return _clean(df), name
        except DataError:
            raise
        except OfflineError as exc:
            errors.append(f"{name}: offline")
            offline = True
            break  # no connectivity at all: the backups would fail the same way
        except Exception as exc:
            msg = str(exc)
            errors.append(f"{name}: {type(exc).__name__} {msg[:160]}")
            if is_offline_error(exc):
                offline = True
                break
            # Symbol simply not listed or regional restriction: try the next exchange as well.
            continue
    raise DataError(tr("Crypto data unavailable. {details}", details=" | ".join(errors)), offline=offline)


# --------------------------------------------------------------------------- CSV
_DATE_COLS = ("date", "datetime", "timestamp", "time", "open time", "open_time")


def parse_csv(content: str) -> pd.DataFrame:
    """Parse a user CSV with a date column and OHLC(V) columns (case-insensitive)."""
    try:
        df = pd.read_csv(io.StringIO(content), sep=None, engine="python")
    except Exception as exc:
        raise DataError(tr("Could not read CSV: {error}", error=exc)) from exc
    cols = {c.lower().strip(): c for c in df.columns}
    date_col = next((cols[c] for c in _DATE_COLS if c in cols), None)
    if date_col is None:
        raise DataError(tr("CSV must contain a date/datetime/timestamp column"))
    missing = [c for c in ("open", "high", "low", "close") if c not in cols]
    if missing:
        raise DataError(tr("CSV is missing columns: {columns}", columns=", ".join(missing)))
    raw_dates = df[date_col]
    if pd.api.types.is_numeric_dtype(raw_dates):
        unit = "ms" if raw_dates.abs().max() > 1e11 else "s"
        idx = pd.to_datetime(raw_dates, unit=unit, utc=True)
    else:
        idx = pd.to_datetime(raw_dates, utc=True, errors="coerce")
    out = pd.DataFrame(
        {
            "open": pd.to_numeric(df[cols["open"]], errors="coerce").values,
            "high": pd.to_numeric(df[cols["high"]], errors="coerce").values,
            "low": pd.to_numeric(df[cols["low"]], errors="coerce").values,
            "close": pd.to_numeric(df[cols["close"]], errors="coerce").values,
            "volume": pd.to_numeric(df[cols["volume"]], errors="coerce").values if "volume" in cols else 0.0,
        },
        index=pd.DatetimeIndex(idx),
    )
    out = out[out.index.notna()]
    out = _clean(out)
    if out.empty:
        raise DataError(tr("CSV contains no valid rows"))
    return out


def infer_timeframe(df: pd.DataFrame) -> str:
    if len(df) < 3:
        return "1d"
    step = float(np.median(np.diff(to_unix(df.index))))
    return min(TIMEFRAMES, key=lambda k: abs(TIMEFRAMES[k] - step))


# --------------------------------------------------------------------------- search
POPULAR_SYMBOLS: list[dict[str, str]] = [
    {"symbol": s, "name": n, "type": t}
    for s, n, t in [
        ("SPY", "SPDR S&P 500 ETF", "ETF"),
        ("QQQ", "Invesco QQQ Trust", "ETF"),
        ("IWM", "iShares Russell 2000 ETF", "ETF"),
        ("DIA", "SPDR Dow Jones Industrial Average ETF", "ETF"),
        ("VTI", "Vanguard Total Stock Market ETF", "ETF"),
        ("GLD", "SPDR Gold Shares", "ETF"),
        ("TLT", "iShares 20+ Year Treasury Bond ETF", "ETF"),
        ("AAPL", "Apple Inc.", "Equity"),
        ("MSFT", "Microsoft Corporation", "Equity"),
        ("NVDA", "NVIDIA Corporation", "Equity"),
        ("AMZN", "Amazon.com Inc.", "Equity"),
        ("GOOGL", "Alphabet Inc. Class A", "Equity"),
        ("META", "Meta Platforms Inc.", "Equity"),
        ("TSLA", "Tesla Inc.", "Equity"),
        ("BRK-B", "Berkshire Hathaway Inc. Class B", "Equity"),
        ("JPM", "JPMorgan Chase & Co.", "Equity"),
        ("V", "Visa Inc.", "Equity"),
        ("JNJ", "Johnson & Johnson", "Equity"),
        ("XOM", "Exxon Mobil Corporation", "Equity"),
        ("KO", "The Coca-Cola Company", "Equity"),
        ("NFLX", "Netflix Inc.", "Equity"),
        ("AMD", "Advanced Micro Devices Inc.", "Equity"),
        ("INTC", "Intel Corporation", "Equity"),
        ("SAN.MC", "Banco Santander S.A.", "Equity"),
        ("ITX.MC", "Industria de Diseño Textil S.A.", "Equity"),
        ("^GSPC", "S&P 500 Index", "Index"),
        ("^NDX", "Nasdaq 100 Index", "Index"),
        ("^DJI", "Dow Jones Industrial Average", "Index"),
        ("^IBEX", "IBEX 35", "Index"),
        ("^GDAXI", "DAX Performance Index", "Index"),
        ("^STOXX50E", "EURO STOXX 50", "Index"),
        ("EURUSD=X", "EUR/USD", "Forex"),
        ("GBPUSD=X", "GBP/USD", "Forex"),
        ("USDJPY=X", "USD/JPY", "Forex"),
        ("EURGBP=X", "EUR/GBP", "Forex"),
        ("GC=F", "Gold Futures", "Future"),
        ("CL=F", "Crude Oil Futures", "Future"),
        ("BTC/USDT", "Bitcoin / Tether", "Crypto"),
        ("ETH/USDT", "Ethereum / Tether", "Crypto"),
        ("SOL/USDT", "Solana / Tether", "Crypto"),
        ("BNB/USDT", "BNB / Tether", "Crypto"),
        ("XRP/USDT", "XRP / Tether", "Crypto"),
        ("ADA/USDT", "Cardano / Tether", "Crypto"),
        ("DOGE/USDT", "Dogecoin / Tether", "Crypto"),
        ("BTC-USD", "Bitcoin USD (Yahoo)", "Crypto"),
    ]
]


def search_online(query: str, limit: int = 8) -> list[dict[str, str]]:
    """Best-effort Yahoo symbol search; returns [] on any failure."""
    try:
        import yfinance as yf

        res = yf.Search(query, max_results=limit, news_count=0, timeout=4)
        quotes = getattr(res, "quotes", []) or []
        out = []
        for q in quotes:
            sym = q.get("symbol")
            if not sym:
                continue
            out.append(
                {
                    "symbol": sym,
                    "name": q.get("shortname") or q.get("longname") or sym,
                    "type": (q.get("quoteType") or "").title(),
                    "exchange": q.get("exchange") or "",
                }
            )
        return out
    except Exception:
        return []
