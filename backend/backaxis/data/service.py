"""Market data service with an incremental SQLite cache.

The first request for a (symbol, timeframe, range) downloads the data and stores
it. Later requests are served from disk; only the missing head/tail segments are
downloaded (the most recent stored candle is always refreshed because it may have
been incomplete when it was saved).
"""

from __future__ import annotations

import threading
from contextvars import ContextVar
from datetime import datetime, timedelta, timezone
from typing import Callable

import pandas as pd

from ..i18n import num, tr
from ..logbook import RunLog
from .cache import Store, empty_ohlcv
from .providers import (
    TIMEFRAMES,
    DataError,
    detect_source,
    fetch_ccxt,
    fetch_yfinance,
    infer_timeframe,
    normalize_symbol,
    parse_csv,
)

Fetcher = Callable[[str, str, datetime, datetime], pd.DataFrame]

#: Optional guard called before every network download in the current context.
#: Callers that must not saturate the data providers (the MCP server) set it for the
#: duration of a request; it raises ``DataError`` to refuse a download. Cache hits
#: never reach it, and requests from the desktop UI run without a guard.
fetch_guard: ContextVar[Callable[[str, str], None] | None] = ContextVar("backaxis_fetch_guard", default=None)


def _ts(dt: datetime) -> int:
    return int(dt.timestamp())


def _dt(ts: int) -> datetime:
    return datetime.fromtimestamp(ts, tz=timezone.utc)


def parse_date(value: str | datetime | None, default: datetime) -> datetime:
    if value is None or value == "":
        return default
    if isinstance(value, datetime):
        return value if value.tzinfo else value.replace(tzinfo=timezone.utc)
    ts = pd.Timestamp(value)
    ts = ts.tz_localize("UTC") if ts.tzinfo is None else ts.tz_convert("UTC")
    return ts.to_pydatetime()


class MarketData:
    def __init__(self, store: Store, settings_provider: Callable[[], dict] | None = None,
                 fetchers: dict[str, Fetcher] | None = None) -> None:
        self.store = store
        self._settings = settings_provider or store.get_settings
        self._fetchers = fetchers or {}
        self._locks: dict[tuple[str, str], threading.Lock] = {}
        self._locks_guard = threading.Lock()

    def _lock_for(self, key: tuple[str, str]) -> threading.Lock:
        with self._locks_guard:
            return self._locks.setdefault(key, threading.Lock())

    # ------------------------------------------------------------------ fetching
    def _fetch(self, symbol: str, timeframe: str, start: datetime, end: datetime, log: RunLog) -> tuple[pd.DataFrame, str]:
        source = detect_source(symbol)
        guard = fetch_guard.get()
        if guard is not None and source != "csv":
            guard(symbol, timeframe)
        if source in self._fetchers:
            return self._fetchers[source](symbol, timeframe, start, end), source
        if source == "yfinance":
            return fetch_yfinance(symbol, timeframe, start, end), "yfinance"
        if source == "ccxt":
            exchange = str(self._settings().get("crypto_exchange", "binance"))
            df, used = fetch_ccxt(symbol, timeframe, start, end, exchange=exchange)
            if used != exchange:
                log.warn(tr("{exchange} unavailable, data served by {used}", exchange=exchange, used=used))
            return df, f"ccxt:{used}"
        raise DataError(tr("Imported series {symbol} not found in cache; import the CSV again", symbol=symbol))

    def get_candles(
        self,
        symbol: str,
        timeframe: str,
        start: str | datetime | None = None,
        end: str | datetime | None = None,
        refresh: bool = False,
        log: RunLog | None = None,
    ) -> pd.DataFrame:
        log = log or RunLog()
        symbol = normalize_symbol(symbol)
        if timeframe not in TIMEFRAMES:
            raise DataError(tr("Unsupported timeframe '{timeframe}'. Use one of {options}", timeframe=timeframe, options=", ".join(TIMEFRAMES)))
        now = datetime.now(timezone.utc)
        start_dt = parse_date(start, now - timedelta(days=365 * 5))
        end_dt = min(parse_date(end, now), now)
        if end_dt.hour == 0 and end_dt.minute == 0 and end_dt < now - timedelta(days=1):
            end_dt = end_dt + timedelta(days=1) - timedelta(seconds=1)  # inclusive end date
        if start_dt >= end_dt:
            raise DataError(tr("Start date must be before end date"))

        source = detect_source(symbol)
        bar = TIMEFRAMES[timeframe]
        with self._lock_for((symbol, timeframe)):
            meta = self.store.get_meta(symbol, timeframe)
            if source == "csv":
                if meta is None:
                    raise DataError(tr("Imported series {symbol} not found in cache; import the CSV again", symbol=symbol))
                df = self.store.load_candles(symbol, timeframe, _ts(start_dt), _ts(end_dt))
                if df.empty:
                    raise DataError(
                        tr("No data for {symbol} ({timeframe}) between {start} and {end}",
                           symbol=symbol, timeframe=timeframe, start=f"{start_dt:%Y-%m-%d}", end=f"{end_dt:%Y-%m-%d}")
                    )
                log.info(tr("Loaded {n} candles for {symbol} from imported CSV", n=num(len(df)), symbol=symbol))
                return df

            segments: list[tuple[datetime, datetime]] = []
            if meta is None or refresh:
                segments.append((start_dt, end_dt))
            else:
                cov_s, cov_e = _dt(meta.coverage_start), _dt(meta.coverage_end)
                if start_dt < cov_s - timedelta(seconds=bar):
                    segments.append((start_dt, cov_s))
                if end_dt > cov_e + timedelta(seconds=bar):
                    last = self.store.last_ts(symbol, timeframe)
                    tail_start = _dt(last) if last is not None else cov_e
                    segments.append((min(tail_start, cov_e), end_dt))

            if not segments:
                log.info(tr("Cache hit: {symbol} {timeframe} served from local SQLite", symbol=symbol, timeframe=timeframe))
            fetched_any = False
            used_source = meta.source if meta else source
            for seg_start, seg_end in segments:
                log.info(
                    tr(
                        "Downloading {symbol} {timeframe} {start} → {end} ({source})",
                        symbol=symbol, timeframe=timeframe, start=f"{seg_start:%Y-%m-%d}", end=f"{seg_end:%Y-%m-%d}", source=source,
                    )
                )
                try:
                    df_new, used_source = self._fetch(symbol, timeframe, seg_start, seg_end, log)
                except DataError as exc:
                    if meta is not None:
                        log.warn(tr("{error}. Using cached data only.", error=exc))
                        continue
                    raise
                n = self.store.upsert_candles(symbol, timeframe, df_new)
                log.info(tr("Stored {n} candles in cache", n=num(n)))
                fetched_any = fetched_any or n > 0
                cov_start = min(_ts(seg_start), meta.coverage_start) if meta else _ts(seg_start)
                cov_end = max(_ts(seg_end), meta.coverage_end) if meta else _ts(seg_end)
                if meta is not None and refresh:
                    cov_start, cov_end = _ts(seg_start), _ts(seg_end)
                self.store.set_meta(symbol, timeframe, used_source, cov_start, cov_end)
                meta = self.store.get_meta(symbol, timeframe)

            df = self.store.load_candles(symbol, timeframe, _ts(start_dt), _ts(end_dt))
        if df.empty:
            raise DataError(
                tr("No data for {symbol} ({timeframe}) between {start} and {end}",
                   symbol=symbol, timeframe=timeframe, start=f"{start_dt:%Y-%m-%d}", end=f"{end_dt:%Y-%m-%d}")
            )
        log.info(tr("{n} candles ready ({start} → {end})", n=num(len(df)), start=f"{df.index[0]:%Y-%m-%d}", end=f"{df.index[-1]:%Y-%m-%d}"))
        return df

    # -------------------------------------------------------------------- cache
    def refresh_series(self, symbol: str, timeframe: str, log: RunLog | None = None) -> pd.DataFrame:
        meta = self.store.get_meta(normalize_symbol(symbol), timeframe)
        start = _dt(meta.coverage_start) if meta else None
        return self.get_candles(symbol, timeframe, start=start, end=None, log=log)

    def import_csv(self, name: str, content: str, timeframe: str | None = None) -> dict:
        df = parse_csv(content)
        tf = timeframe or infer_timeframe(df)
        clean_name = "".join(ch for ch in name.rsplit(".", 1)[0] if ch.isalnum() or ch in "-_ .").strip() or "data"
        symbol = f"CSV:{clean_name.upper()}"
        self.store.delete_series(symbol, tf)
        self.store.upsert_candles(symbol, tf, df)
        self.store.set_meta(symbol, tf, "csv", int(df.index[0].timestamp()), int(df.index[-1].timestamp()))
        return {
            "symbol": symbol,
            "timeframe": tf,
            "rows": len(df),
            "start": df.index[0].isoformat(),
            "end": df.index[-1].isoformat(),
        }


__all__ = ["MarketData", "DataError", "parse_date", "empty_ohlcv"]
