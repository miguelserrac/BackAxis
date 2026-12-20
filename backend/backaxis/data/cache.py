"""SQLite persistence: OHLCV candle cache, saved backtests and user settings.

All candles are stored with UTC unix timestamps (seconds). Each (symbol, timeframe)
pair keeps a coverage window that records which date range has already been
requested from the provider, so that later requests only download what is missing.
"""

from __future__ import annotations

import json
import sqlite3
import threading
import time
from contextlib import contextmanager
from dataclasses import dataclass
from pathlib import Path
from typing import Iterator

import numpy as np
import pandas as pd

from ..config import DEFAULT_SETTINGS, cache_db_path

SCHEMA = """
CREATE TABLE IF NOT EXISTS candles (
    symbol    TEXT    NOT NULL,
    timeframe TEXT    NOT NULL,
    ts        INTEGER NOT NULL,
    open      REAL    NOT NULL,
    high      REAL    NOT NULL,
    low       REAL    NOT NULL,
    close     REAL    NOT NULL,
    volume    REAL    NOT NULL DEFAULT 0,
    PRIMARY KEY (symbol, timeframe, ts)
) WITHOUT ROWID;

CREATE TABLE IF NOT EXISTS series_meta (
    symbol         TEXT    NOT NULL,
    timeframe      TEXT    NOT NULL,
    source         TEXT    NOT NULL,
    coverage_start INTEGER NOT NULL,
    coverage_end   INTEGER NOT NULL,
    updated_at     INTEGER NOT NULL,
    PRIMARY KEY (symbol, timeframe)
);

CREATE TABLE IF NOT EXISTS backtests (
    id         INTEGER PRIMARY KEY AUTOINCREMENT,
    name       TEXT    NOT NULL,
    created_at INTEGER NOT NULL,
    request    TEXT    NOT NULL,
    summary    TEXT    NOT NULL
);

CREATE TABLE IF NOT EXISTS settings (
    key   TEXT PRIMARY KEY,
    value TEXT NOT NULL
);
"""


@dataclass(frozen=True)
class SeriesMeta:
    symbol: str
    timeframe: str
    source: str
    coverage_start: int
    coverage_end: int
    updated_at: int


class Store:
    """Thread-safe SQLite store (one connection per call, WAL journal)."""

    def __init__(self, path: Path | str | None = None) -> None:
        self.path = Path(path) if path else cache_db_path()
        self.path.parent.mkdir(parents=True, exist_ok=True)
        self._lock = threading.RLock()
        with self._conn() as con:
            con.executescript(SCHEMA)

    @contextmanager
    def _conn(self) -> Iterator[sqlite3.Connection]:
        con = sqlite3.connect(self.path, timeout=30)
        try:
            con.execute("PRAGMA journal_mode=WAL")
            con.execute("PRAGMA synchronous=NORMAL")
            yield con
            con.commit()
        finally:
            con.close()

    # ------------------------------------------------------------------ candles
    def upsert_candles(self, symbol: str, timeframe: str, df: pd.DataFrame) -> int:
        if df is None or df.empty:
            return 0
        ts = to_unix(df.index) if isinstance(df.index, pd.DatetimeIndex) else df.index.values
        rows = list(
            zip(
                [symbol] * len(df),
                [timeframe] * len(df),
                np.asarray(ts, dtype=np.int64).tolist(),
                df["open"].astype(float).tolist(),
                df["high"].astype(float).tolist(),
                df["low"].astype(float).tolist(),
                df["close"].astype(float).tolist(),
                df["volume"].fillna(0).astype(float).tolist(),
            )
        )
        with self._lock, self._conn() as con:
            con.executemany(
                "INSERT OR REPLACE INTO candles VALUES (?,?,?,?,?,?,?,?)",
                rows,
            )
        return len(rows)

    def load_candles(self, symbol: str, timeframe: str, start: int | None = None, end: int | None = None) -> pd.DataFrame:
        q = "SELECT ts, open, high, low, close, volume FROM candles WHERE symbol=? AND timeframe=?"
        args: list[object] = [symbol, timeframe]
        if start is not None:
            q += " AND ts>=?"
            args.append(int(start))
        if end is not None:
            q += " AND ts<=?"
            args.append(int(end))
        q += " ORDER BY ts"
        with self._conn() as con:
            rows = con.execute(q, args).fetchall()
        if not rows:
            return empty_ohlcv()
        arr = np.asarray(rows, dtype=np.float64)
        idx = pd.to_datetime(arr[:, 0].astype(np.int64), unit="s", utc=True)
        return pd.DataFrame(arr[:, 1:], index=idx, columns=["open", "high", "low", "close", "volume"])

    def last_ts(self, symbol: str, timeframe: str) -> int | None:
        with self._conn() as con:
            row = con.execute(
                "SELECT MAX(ts) FROM candles WHERE symbol=? AND timeframe=?", (symbol, timeframe)
            ).fetchone()
        return int(row[0]) if row and row[0] is not None else None

    # --------------------------------------------------------------------- meta
    def get_meta(self, symbol: str, timeframe: str) -> SeriesMeta | None:
        with self._conn() as con:
            row = con.execute(
                "SELECT symbol, timeframe, source, coverage_start, coverage_end, updated_at "
                "FROM series_meta WHERE symbol=? AND timeframe=?",
                (symbol, timeframe),
            ).fetchone()
        return SeriesMeta(*row) if row else None

    def set_meta(self, symbol: str, timeframe: str, source: str, start: int, end: int) -> None:
        with self._lock, self._conn() as con:
            con.execute(
                "INSERT OR REPLACE INTO series_meta VALUES (?,?,?,?,?,?)",
                (symbol, timeframe, source, int(start), int(end), int(time.time())),
            )

    def list_series(self) -> list[dict]:
        with self._conn() as con:
            rows = con.execute(
                """
                SELECT m.symbol, m.timeframe, m.source, m.coverage_start, m.coverage_end, m.updated_at,
                       COUNT(c.ts), MIN(c.ts), MAX(c.ts)
                FROM series_meta m
                LEFT JOIN candles c ON c.symbol = m.symbol AND c.timeframe = m.timeframe
                GROUP BY m.symbol, m.timeframe
                ORDER BY m.updated_at DESC
                """
            ).fetchall()
        out = []
        for sym, tf, src, cs, ce, upd, n, first, last in rows:
            out.append(
                {
                    "symbol": sym,
                    "timeframe": tf,
                    "source": src,
                    "coverage_start": cs,
                    "coverage_end": ce,
                    "updated_at": upd,
                    "rows": int(n or 0),
                    "first_ts": first,
                    "last_ts": last,
                    # ~ 8 numeric columns * 8 bytes + key overhead per row
                    "size_bytes": int((n or 0) * (64 + len(sym) + len(tf))),
                }
            )
        return out

    def delete_series(self, symbol: str, timeframe: str | None = None) -> int:
        with self._lock, self._conn() as con:
            if timeframe:
                cur = con.execute("DELETE FROM candles WHERE symbol=? AND timeframe=?", (symbol, timeframe))
                con.execute("DELETE FROM series_meta WHERE symbol=? AND timeframe=?", (symbol, timeframe))
            else:
                cur = con.execute("DELETE FROM candles WHERE symbol=?", (symbol,))
                con.execute("DELETE FROM series_meta WHERE symbol=?", (symbol,))
            return cur.rowcount

    def clear_cache(self) -> None:
        with self._lock, self._conn() as con:
            con.execute("DELETE FROM candles")
            con.execute("DELETE FROM series_meta")
        self.vacuum()

    def vacuum(self) -> None:
        con = sqlite3.connect(self.path, timeout=30)
        try:
            con.execute("VACUUM")
        finally:
            con.close()

    def file_size(self) -> int:
        total = 0
        for suffix in ("", "-wal", "-shm"):
            p = Path(str(self.path) + suffix)
            if p.exists():
                total += p.stat().st_size
        return total

    # ---------------------------------------------------------------- backtests
    def save_backtest(self, name: str, request: dict, summary: dict) -> int:
        with self._lock, self._conn() as con:
            cur = con.execute(
                "INSERT INTO backtests (name, created_at, request, summary) VALUES (?,?,?,?)",
                (name, int(time.time()), json.dumps(request), json.dumps(summary)),
            )
            return int(cur.lastrowid)

    def list_backtests(self) -> list[dict]:
        with self._conn() as con:
            rows = con.execute(
                "SELECT id, name, created_at, request, summary FROM backtests ORDER BY created_at DESC, id DESC"
            ).fetchall()
        return [
            {"id": r[0], "name": r[1], "created_at": r[2], "request": json.loads(r[3]), "summary": json.loads(r[4])}
            for r in rows
        ]

    def get_backtest(self, bt_id: int) -> dict | None:
        with self._conn() as con:
            r = con.execute(
                "SELECT id, name, created_at, request, summary FROM backtests WHERE id=?", (bt_id,)
            ).fetchone()
        if not r:
            return None
        return {"id": r[0], "name": r[1], "created_at": r[2], "request": json.loads(r[3]), "summary": json.loads(r[4])}

    def delete_backtest(self, bt_id: int) -> bool:
        with self._lock, self._conn() as con:
            return con.execute("DELETE FROM backtests WHERE id=?", (bt_id,)).rowcount > 0

    # ----------------------------------------------------------------- settings
    def get_settings(self) -> dict:
        with self._conn() as con:
            rows = con.execute("SELECT key, value FROM settings").fetchall()
        out = dict(DEFAULT_SETTINGS)
        for k, v in rows:
            try:
                out[k] = json.loads(v)
            except json.JSONDecodeError:
                continue
        return out

    def update_settings(self, values: dict) -> dict:
        with self._lock, self._conn() as con:
            con.executemany(
                "INSERT OR REPLACE INTO settings VALUES (?,?)",
                [(k, json.dumps(v)) for k, v in values.items() if k in DEFAULT_SETTINGS],
            )
        return self.get_settings()

    def reset_settings(self) -> dict:
        with self._lock, self._conn() as con:
            con.execute("DELETE FROM settings")
        return self.get_settings()


def empty_ohlcv() -> pd.DataFrame:
    return pd.DataFrame(
        {c: pd.Series(dtype=float) for c in ("open", "high", "low", "close", "volume")},
        index=pd.DatetimeIndex([], tz="UTC"),
    )


def to_unix(index: pd.DatetimeIndex) -> np.ndarray:
    """UTC unix seconds for a DatetimeIndex, independent of its time unit (ns/us/s)."""
    return np.asarray(index.as_unit("ns").asi8 // 1_000_000_000, dtype=np.int64)
