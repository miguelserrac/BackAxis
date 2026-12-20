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


SCHEMA_VERSION = 2


def _columns(con: sqlite3.Connection, table: str) -> set[str]:
    return {r[1] for r in con.execute(f"PRAGMA table_info({table})").fetchall()}


def migrate(con: sqlite3.Connection) -> None:
    """Bring any existing database up to SCHEMA_VERSION. Every step is idempotent."""
    con.executescript(SCHEMA)
    version = con.execute("PRAGMA user_version").fetchone()[0]
    if version < 2:
        cols = _columns(con, "backtests")
        for name, ddl in (
            ("tags", "ALTER TABLE backtests ADD COLUMN tags TEXT NOT NULL DEFAULT '[]'"),
            ("notes", "ALTER TABLE backtests ADD COLUMN notes TEXT NOT NULL DEFAULT ''"),
            ("curve", "ALTER TABLE backtests ADD COLUMN curve TEXT NOT NULL DEFAULT '[]'"),
        ):
            if name not in cols:
                con.execute(ddl)
        con.executescript(
            """
            CREATE TABLE IF NOT EXISTS custom_strategies (
                id         INTEGER PRIMARY KEY AUTOINCREMENT,
                name       TEXT    NOT NULL,
                spec       TEXT    NOT NULL,
                created_at INTEGER NOT NULL,
                updated_at INTEGER NOT NULL
            );
            CREATE TABLE IF NOT EXISTS watchlists (
                id         INTEGER PRIMARY KEY AUTOINCREMENT,
                name       TEXT    NOT NULL,
                symbols    TEXT    NOT NULL DEFAULT '[]',
                created_at INTEGER NOT NULL
            );
            """
        )
    con.execute(f"PRAGMA user_version = {SCHEMA_VERSION}")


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
            migrate(con)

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

    # ------------------------------------------------- backtests / snapshots
    _BT_COLS = "id, name, created_at, request, summary, tags, notes, curve"

    @staticmethod
    def _bt_row(r: tuple, with_curve: bool = True) -> dict:
        out = {
            "id": r[0],
            "name": r[1],
            "created_at": r[2],
            "request": json.loads(r[3]),
            "summary": json.loads(r[4]),
            "tags": json.loads(r[5] or "[]"),
            "notes": r[6] or "",
        }
        if with_curve:
            out["curve"] = json.loads(r[7] or "[]")
        return out

    def save_backtest(self, name: str, request: dict, summary: dict, tags: list[str] | None = None,
                      notes: str = "", curve: list | None = None) -> int:
        with self._lock, self._conn() as con:
            cur = con.execute(
                "INSERT INTO backtests (name, created_at, request, summary, tags, notes, curve) VALUES (?,?,?,?,?,?,?)",
                (name, int(time.time()), json.dumps(request), json.dumps(summary), json.dumps(tags or []), notes,
                 json.dumps(curve or [])),
            )
            return int(cur.lastrowid)

    def list_backtests(self, with_curve: bool = False) -> list[dict]:
        with self._conn() as con:
            rows = con.execute(f"SELECT {self._BT_COLS} FROM backtests ORDER BY created_at DESC, id DESC").fetchall()
        return [self._bt_row(r, with_curve) for r in rows]

    def get_backtest(self, bt_id: int) -> dict | None:
        with self._conn() as con:
            r = con.execute(f"SELECT {self._BT_COLS} FROM backtests WHERE id=?", (bt_id,)).fetchone()
        return self._bt_row(r) if r else None

    def update_backtest(self, bt_id: int, name: str | None = None, tags: list[str] | None = None,
                        notes: str | None = None) -> bool:
        sets, args = [], []
        if name is not None:
            sets.append("name=?"); args.append(name)
        if tags is not None:
            sets.append("tags=?"); args.append(json.dumps(tags))
        if notes is not None:
            sets.append("notes=?"); args.append(notes)
        if not sets:
            return False
        with self._lock, self._conn() as con:
            return con.execute(f"UPDATE backtests SET {', '.join(sets)} WHERE id=?", (*args, bt_id)).rowcount > 0

    def delete_backtest(self, bt_id: int) -> bool:
        with self._lock, self._conn() as con:
            return con.execute("DELETE FROM backtests WHERE id=?", (bt_id,)).rowcount > 0

    # ------------------------------------------------------- custom strategies
    def list_custom_strategies(self) -> list[dict]:
        with self._conn() as con:
            rows = con.execute("SELECT id, name, spec, created_at, updated_at FROM custom_strategies ORDER BY updated_at DESC").fetchall()
        return [{"id": r[0], "name": r[1], "spec": json.loads(r[2]), "created_at": r[3], "updated_at": r[4]} for r in rows]

    def get_custom_strategy(self, sid: int) -> dict | None:
        with self._conn() as con:
            r = con.execute("SELECT id, name, spec, created_at, updated_at FROM custom_strategies WHERE id=?", (sid,)).fetchone()
        return {"id": r[0], "name": r[1], "spec": json.loads(r[2]), "created_at": r[3], "updated_at": r[4]} if r else None

    def save_custom_strategy(self, name: str, spec: dict, sid: int | None = None) -> int:
        now = int(time.time())
        with self._lock, self._conn() as con:
            if sid is not None and con.execute("SELECT 1 FROM custom_strategies WHERE id=?", (sid,)).fetchone():
                con.execute("UPDATE custom_strategies SET name=?, spec=?, updated_at=? WHERE id=?", (name, json.dumps(spec), now, sid))
                return sid
            cur = con.execute(
                "INSERT INTO custom_strategies (name, spec, created_at, updated_at) VALUES (?,?,?,?)",
                (name, json.dumps(spec), now, now),
            )
            return int(cur.lastrowid)

    def delete_custom_strategy(self, sid: int) -> bool:
        with self._lock, self._conn() as con:
            return con.execute("DELETE FROM custom_strategies WHERE id=?", (sid,)).rowcount > 0

    # --------------------------------------------------------------- watchlists
    def list_watchlists(self) -> list[dict]:
        with self._conn() as con:
            rows = con.execute("SELECT id, name, symbols, created_at FROM watchlists ORDER BY name").fetchall()
        return [{"id": r[0], "name": r[1], "symbols": json.loads(r[2]), "created_at": r[3]} for r in rows]

    def save_watchlist(self, name: str, symbols: list[str], wid: int | None = None) -> int:
        clean = list(dict.fromkeys(s.strip() for s in symbols if s.strip()))
        with self._lock, self._conn() as con:
            if wid is not None and con.execute("SELECT 1 FROM watchlists WHERE id=?", (wid,)).fetchone():
                con.execute("UPDATE watchlists SET name=?, symbols=? WHERE id=?", (name, json.dumps(clean), wid))
                return wid
            cur = con.execute("INSERT INTO watchlists (name, symbols, created_at) VALUES (?,?,?)",
                              (name, json.dumps(clean), int(time.time())))
            return int(cur.lastrowid)

    def delete_watchlist(self, wid: int) -> bool:
        with self._lock, self._conn() as con:
            return con.execute("DELETE FROM watchlists WHERE id=?", (wid,)).rowcount > 0

    # ----------------------------------------------------------------- backup
    def export_backup(self) -> dict:
        return {
            "format": "backaxis-backup",
            "version": 1,
            "schema": SCHEMA_VERSION,
            "created_at": int(time.time()),
            "settings": self.get_settings(),
            "custom_strategies": [{"name": c["name"], "spec": c["spec"]} for c in self.list_custom_strategies()],
            "watchlists": [{"name": w["name"], "symbols": w["symbols"]} for w in self.list_watchlists()],
            "snapshots": [
                {k: b[k] for k in ("name", "created_at", "request", "summary", "tags", "notes", "curve")}
                for b in self.list_backtests(with_curve=True)
            ],
        }

    def import_backup(self, data: dict, replace: bool = False) -> dict:
        if data.get("format") != "backaxis-backup":
            raise ValueError("Not a BackAxis backup file")
        with self._lock, self._conn() as con:
            if replace:
                con.execute("DELETE FROM custom_strategies")
                con.execute("DELETE FROM watchlists")
                con.execute("DELETE FROM backtests")
        if isinstance(data.get("settings"), dict):
            self.update_settings(data["settings"])
        for c in data.get("custom_strategies", []):
            self.save_custom_strategy(str(c["name"]), c["spec"])
        for w in data.get("watchlists", []):
            self.save_watchlist(str(w["name"]), list(w.get("symbols", [])))
        for b in data.get("snapshots", []):
            self.save_backtest(str(b["name"]), b.get("request", {}), b.get("summary", {}), b.get("tags", []),
                               b.get("notes", ""), b.get("curve", []))
        return {
            "custom_strategies": len(data.get("custom_strategies", [])),
            "watchlists": len(data.get("watchlists", [])),
            "snapshots": len(data.get("snapshots", [])),
        }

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
