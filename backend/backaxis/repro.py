"""Reproducibility metadata: a deterministic fingerprint of the candles behind a result.

``data_hash`` is the SHA-256 of the exact candle subset a run used: UTC unix
timestamps (int64, little endian) followed by open/high/low/close/volume
(float64, rounded to 8 decimals so storage round-trips never change it), plus
the symbol, timeframe and price-adjustment mode. Two runs with the same hash saw
byte-identical data; a snapshot whose hash no longer matches the cache was
created before the cached history changed (revised candles, new adjustment,
refreshed series).
"""

from __future__ import annotations

import hashlib

import numpy as np
import pandas as pd

from . import __version__
from .data.cache import to_unix
from .data.providers import normalize_symbol

HASH_PREFIX = "sha256:"
#: Hex characters kept in the displayed hash (96 bits: collisions are not a concern here).
HASH_LEN = 24
COLUMNS = ("open", "high", "low", "close", "volume")


def data_hash(df: pd.DataFrame, symbol: str = "", timeframe: str = "", adjustment: str | None = None) -> str:
    h = hashlib.sha256()
    h.update(f"{normalize_symbol(symbol)}|{timeframe}|{adjustment or 'n/a'}|".encode())
    if len(df):
        h.update(np.ascontiguousarray(to_unix(df.index), dtype="<i8").tobytes())
        vals = np.round(df[list(COLUMNS)].to_numpy(dtype=np.float64), 8)
        vals = np.where(vals == 0.0, 0.0, vals)  # -0.0 and 0.0 hash alike
        h.update(np.ascontiguousarray(vals, dtype="<f8").tobytes())
    return HASH_PREFIX + h.hexdigest()[:HASH_LEN]


def data_fingerprint(df: pd.DataFrame, symbol: str, timeframe: str, adjustment: str | None) -> dict:
    ts = to_unix(df.index) if len(df) else np.array([], dtype=np.int64)
    return {
        "data_hash": data_hash(df, symbol, timeframe, adjustment),
        "symbol": normalize_symbol(symbol),
        "timeframe": timeframe,
        "adjustment": adjustment,
        "bars": int(len(df)),
        "start": int(ts[0]) if len(ts) else None,
        "end": int(ts[-1]) if len(ts) else None,
    }


def costs_of(req) -> dict:
    return {
        "commission_pct": req.commission_pct,
        "commission_maker_pct": req.commission_maker_pct,
        "min_commission": req.min_commission,
        "slippage_pct": req.slippage_pct,
        "slippage_mode": req.slippage_mode,
        "spread_pct": req.spread_pct,
        "borrow_rate_pct": req.borrow_rate_pct,
        "funding_rate_pct": req.funding_rate_pct,
    }


def reproducibility(df: pd.DataFrame, req, adjustment: str | None, engine_kind: str, seed: int | None = None) -> dict:
    return {
        "app_version": __version__,
        "engine": engine_kind,
        "data": data_fingerprint(df, req.symbol, req.timeframe, adjustment),
        "intrabar_policy": req.intrabar_policy,
        "price_adjustment": adjustment,
        "costs": costs_of(req),
        "seed": seed,
    }


def check(store_md, fingerprint: dict) -> dict:
    """Compares a stored fingerprint with the candles cached now (never downloads)."""
    if not fingerprint or not fingerprint.get("data_hash") or fingerprint.get("start") is None:
        return {"status": "unknown"}
    key = store_md.cache_key(fingerprint["symbol"], fingerprint.get("adjustment"))
    df = store_md.store.load_candles(key, fingerprint["timeframe"], fingerprint["start"], fingerprint["end"])
    if df.empty:
        return {"status": "missing"}
    current = data_hash(df, fingerprint["symbol"], fingerprint["timeframe"], fingerprint.get("adjustment"))
    return {"status": "match" if current == fingerprint["data_hash"] else "changed", "current_hash": current,
            "bars": int(len(df))}
