"""SQLite persistence: OHLCV candle cache, saved backtests and user settings.

All candles are stored with UTC unix timestamps (seconds). Each (symbol, timeframe)
pair keeps a coverage window that records which date range has already been
requested from the provider, so that later requests only download what is missing.

Concurrency: every connection runs in WAL mode with ``synchronous=NORMAL``, a
10 s busy timeout and foreign keys enabled. Writes from every window, the
incremental cache, background jobs and the MCP server go through one write lock
per database file (``BEGIN IMMEDIATE`` inside it), so readers never block and
writers queue instead of failing with ``database is locked``.

Price adjustment: series from providers that distinguish splits and dividends
are stored under separate keys (``AAPL`` for total return, ``AAPL#PR`` for price
return), so adjusted and unadjusted candles are never mixed.

Migrations: before any schema migration of an existing database, a consistent
copy is written with the SQLite online backup API
(``backaxis_cache.db.bak-v<old>-<timestamp>``); only the newest three are kept.
"""

from __future__ import annotations

import json
import logging
import sqlite3
import threading
import time
from contextlib import contextmanager
from dataclasses import dataclass
from datetime import datetime, timezone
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


SCHEMA_VERSION = 4
#: SQLite busy timeout in milliseconds (waits for a concurrent writer instead of failing).
BUSY_TIMEOUT_MS = 10_000
#: Pre-migration backups kept next to the database.
BACKUPS_KEPT = 3

logger = logging.getLogger("backaxis.cache")

# ------------------------------------------------------------- price adjustment
TOTAL_RETURN = "total_return"
PRICE_RETURN = "price_return"
ADJUSTMENTS = (TOTAL_RETURN, PRICE_RETURN)
PRICE_RETURN_SUFFIX = "#PR"


def storage_key(symbol: str, adjustment: str = TOTAL_RETURN) -> str:
    """Cache key of a series: price-return candles get their own key."""
    if adjustment == PRICE_RETURN and not symbol.endswith(PRICE_RETURN_SUFFIX):
        return symbol + PRICE_RETURN_SUFFIX
    return symbol


def split_key(key: str) -> tuple[str, str]:
    """(display symbol, adjustment) of a cache key."""
    if key.endswith(PRICE_RETURN_SUFFIX):
        return key[: -len(PRICE_RETURN_SUFFIX)], PRICE_RETURN
    return key, TOTAL_RETURN


# ------------------------------------------------------------------ write locks
_WRITE_LOCKS: dict[str, threading.RLock] = {}
_WRITE_LOCKS_GUARD = threading.Lock()


def write_lock_for(path: Path) -> threading.RLock:
    """One re-entrant write lock per database file, shared by every Store on it."""
    key = str(Path(path).resolve())
    with _WRITE_LOCKS_GUARD:
        return _WRITE_LOCKS.setdefault(key, threading.RLock())


def configure(con: sqlite3.Connection) -> sqlite3.Connection:
    con.execute(f"PRAGMA busy_timeout={BUSY_TIMEOUT_MS}")
    con.execute("PRAGMA journal_mode=WAL")
    con.execute("PRAGMA synchronous=NORMAL")
    con.execute("PRAGMA foreign_keys=ON")
    return con


def backup_database(path: Path, version: int, keep: int = BACKUPS_KEPT) -> Path | None:
    """Consistent copy of ``path`` using the SQLite backup API; prunes older copies."""
    path = Path(path)
    if not path.exists() or path.stat().st_size == 0:
        return None
    stamp = datetime.now(timezone.utc).strftime("%Y%m%dT%H%M%S%fZ")
    target = path.with_name(f"{path.name}.bak-v{version}-{stamp}")
    src = sqlite3.connect(path, timeout=BUSY_TIMEOUT_MS / 1000)
    dst = sqlite3.connect(target)
    try:
        src.execute(f"PRAGMA busy_timeout={BUSY_TIMEOUT_MS}")
        src.backup(dst)
    finally:
        dst.close()
        src.close()
    prune_backups(path, keep)
    logger.info("Database backup before migration: %s", target.name)
    return target


def list_backups(path: Path) -> list[Path]:
    path = Path(path)
    return sorted(path.parent.glob(f"{path.name}.bak-*"), key=lambda p: (p.stat().st_mtime, p.name))


def prune_backups(path: Path, keep: int = BACKUPS_KEPT) -> None:
    backups = list_backups(path)
    for old in backups[: max(0, len(backups) - keep)]:
        try:
            old.unlink()
        except OSError:  # in use or already gone: try again next migration
            continue


def _columns(con: sqlite3.Connection, table: str) -> set[str]:
    return {r[1] for r in con.execute(f"PRAGMA table_info({table})").fetchall()}


PAPER_SCHEMA = """
CREATE TABLE IF NOT EXISTS paper_trades (
    id                  INTEGER PRIMARY KEY AUTOINCREMENT,
    symbol              TEXT    NOT NULL,
    strategy            TEXT    NOT NULL DEFAULT '',
    reference           TEXT    NOT NULL DEFAULT '',
    direction           INTEGER NOT NULL DEFAULT 1 CHECK (direction IN (1, -1)),
    signal_time         INTEGER,
    signal_price        REAL,
    entry_time          INTEGER,
    entry_price         REAL,
    quantity            REAL    NOT NULL DEFAULT 0,
    stop_loss           REAL,
    take_profit         REAL,
    exit_time           INTEGER,
    exit_price          REAL,
    fees                REAL    NOT NULL DEFAULT 0,
    expected_return_pct REAL,
    notes               TEXT    NOT NULL DEFAULT '',
    source              TEXT    NOT NULL DEFAULT 'manual',
    created_at          INTEGER NOT NULL,
    updated_at          INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS paper_trades_symbol ON paper_trades (symbol);
"""

PAPER_FIELDS = (
    "symbol", "strategy", "reference", "direction", "signal_time", "signal_price", "entry_time", "entry_price",
    "quantity", "stop_loss", "take_profit", "exit_time", "exit_price", "fees", "expected_return_pct", "notes", "source",
)


def needs_migration(con: sqlite3.Connection) -> int | None:
    """Current schema version of an existing database that must be migrated, else None."""
    version = con.execute("PRAGMA user_version").fetchone()[0]
    has_tables = con.execute("SELECT COUNT(*) FROM sqlite_master WHERE type='table'").fetchone()[0] > 0
    return int(version) if has_tables and version < SCHEMA_VERSION else None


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
    if version < 3 and "adjustment" not in _columns(con, "series_meta"):
        con.execute(f"ALTER TABLE series_meta ADD COLUMN adjustment TEXT NOT NULL DEFAULT '{TOTAL_RETURN}'")
    if version < 4:
        if "repro" not in _columns(con, "backtests"):
            con.execute("ALTER TABLE backtests ADD COLUMN repro TEXT NOT NULL DEFAULT '{}'")
        con.executescript(PAPER_SCHEMA)
    con.execute(f"PRAGMA user_version = {SCHEMA_VERSION}")


@dataclass(frozen=True)
class SeriesMeta:
    symbol: str
    timeframe: str
    source: str
    coverage_start: int
    coverage_end: int
    updated_at: int
    adjustment: str = TOTAL_RETURN


class Store:
    """Thread-safe SQLite store (one connection per call, WAL journal, serialized writes)."""

    def __init__(self, path: Path | str | None = None) -> None:
        self.path = Path(path) if path else cache_db_path()
        self.path.parent.mkdir(parents=True, exist_ok=True)
        self._lock = write_lock_for(self.path)
        self.last_backup: Path | None = None
        with self._lock:
            con = configure(sqlite3.connect(self.path, timeout=BUSY_TIMEOUT_MS / 1000))
            try:
                old = needs_migration(con)
            finally:
                con.close()
            if old is not None:
                self.last_backup = backup_database(self.path, old)
            with self._conn() as con:
                migrate(con)

    def _connect(self) -> sqlite3.Connection:
        return configure(sqlite3.connect(self.path, timeout=BUSY_TIMEOUT_MS / 1000))

    @contextmanager
    def _conn(self) -> Iterator[sqlite3.Connection]:
        con = self._connect()
        try:
            yield con
            con.commit()
        finally:
            con.close()

    @contextmanager
    def _write(self) -> Iterator[sqlite3.Connection]:
        """Serialized write transaction (process-wide lock + ``BEGIN IMMEDIATE``)."""
        with self._lock:
            con = self._connect()
            try:
                for attempt in range(6):
                    try:
                        con.execute("BEGIN IMMEDIATE")
                        break
                    except sqlite3.OperationalError as exc:  # another process holds the write lock
                        if ("locked" not in str(exc) and "busy" not in str(exc)) or attempt == 5:
                            raise
                        time.sleep(0.05 * 2 ** attempt)
                yield con
                con.commit()
            except BaseException:
                con.rollback()
                raise
            finally:
                con.close()

    def schema_version(self) -> int:
        with self._conn() as con:
            return int(con.execute("PRAGMA user_version").fetchone()[0])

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
        with self._write() as con:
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
                "SELECT symbol, timeframe, source, coverage_start, coverage_end, updated_at, adjustment "
                "FROM series_meta WHERE symbol=? AND timeframe=?",
                (symbol, timeframe),
            ).fetchone()
        return SeriesMeta(*row) if row else None

    def set_meta(self, symbol: str, timeframe: str, source: str, start: int, end: int,
                 adjustment: str | None = None) -> None:
        adj = adjustment or split_key(symbol)[1]
        with self._write() as con:
            con.execute(
                "INSERT OR REPLACE INTO series_meta (symbol, timeframe, source, coverage_start, coverage_end, "
                "updated_at, adjustment) VALUES (?,?,?,?,?,?,?)",
                (symbol, timeframe, source, int(start), int(end), int(time.time()), adj),
            )

    def list_series(self) -> list[dict]:
        with self._conn() as con:
            rows = con.execute(
                """
                SELECT m.symbol, m.timeframe, m.source, m.coverage_start, m.coverage_end, m.updated_at,
                       COUNT(c.ts), MIN(c.ts), MAX(c.ts), m.adjustment
                FROM series_meta m
                LEFT JOIN candles c ON c.symbol = m.symbol AND c.timeframe = m.timeframe
                GROUP BY m.symbol, m.timeframe
                ORDER BY m.updated_at DESC
                """
            ).fetchall()
        out = []
        for sym, tf, src, cs, ce, upd, n, first, last, adj in rows:
            display, key_adj = split_key(sym)
            out.append(
                {
                    "symbol": display,
                    "key": sym,
                    "adjustment": adj or key_adj,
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
        with self._write() as con:
            if timeframe:
                cur = con.execute("DELETE FROM candles WHERE symbol=? AND timeframe=?", (symbol, timeframe))
                con.execute("DELETE FROM series_meta WHERE symbol=? AND timeframe=?", (symbol, timeframe))
            else:
                cur = con.execute("DELETE FROM candles WHERE symbol=?", (symbol,))
                con.execute("DELETE FROM series_meta WHERE symbol=?", (symbol,))
            return cur.rowcount

    def clear_cache(self) -> None:
        with self._write() as con:
            con.execute("DELETE FROM candles")
            con.execute("DELETE FROM series_meta")
        self.vacuum()

    def vacuum(self) -> None:
        with self._lock:
            con = self._connect()
            try:
                con.execute("VACUUM")
            finally:
                con.close()

    def stats(self) -> dict:
        """Counts used by the diagnostics bundle (no symbols, no personal data)."""
        with self._conn() as con:
            series = con.execute("SELECT COUNT(*), COUNT(DISTINCT symbol) FROM series_meta").fetchone()
            candles = con.execute("SELECT COUNT(*) FROM candles").fetchone()[0]
            snapshots = con.execute("SELECT COUNT(*) FROM backtests").fetchone()[0]
            paper_trades = con.execute("SELECT COUNT(*) FROM paper_trades").fetchone()[0]
            journal = con.execute("PRAGMA journal_mode").fetchone()[0]
            version = con.execute("PRAGMA user_version").fetchone()[0]
        return {
            "schema_version": int(version),
            "journal_mode": journal,
            "series": int(series[0]),
            "cached_tickers": int(series[1]),
            "candles": int(candles),
            "snapshots": int(snapshots),
            "paper_trades": int(paper_trades),
            "db_size_bytes": self.file_size(),
            "backups": [p.name for p in list_backups(self.path)],
        }

    def file_size(self) -> int:
        total = 0
        for suffix in ("", "-wal", "-shm"):
            p = Path(str(self.path) + suffix)
            if p.exists():
                total += p.stat().st_size
        return total

    # ------------------------------------------------- backtests / snapshots
    _BT_COLS = "id, name, created_at, request, summary, tags, notes, curve, repro"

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
            "repro": json.loads(r[8] or "{}"),
        }
        if with_curve:
            out["curve"] = json.loads(r[7] or "[]")
        return out

    def save_backtest(self, name: str, request: dict, summary: dict, tags: list[str] | None = None,
                      notes: str = "", curve: list | None = None, repro: dict | None = None) -> int:
        with self._write() as con:
            cur = con.execute(
                "INSERT INTO backtests (name, created_at, request, summary, tags, notes, curve, repro) VALUES (?,?,?,?,?,?,?,?)",
                (name, int(time.time()), json.dumps(request), json.dumps(summary), json.dumps(tags or []), notes,
                 json.dumps(curve or []), json.dumps(repro or {})),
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
        with self._write() as con:
            return con.execute(f"UPDATE backtests SET {', '.join(sets)} WHERE id=?", (*args, bt_id)).rowcount > 0

    def delete_backtest(self, bt_id: int) -> bool:
        with self._write() as con:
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
        with self._write() as con:
            if sid is not None and con.execute("SELECT 1 FROM custom_strategies WHERE id=?", (sid,)).fetchone():
                con.execute("UPDATE custom_strategies SET name=?, spec=?, updated_at=? WHERE id=?", (name, json.dumps(spec), now, sid))
                return sid
            cur = con.execute(
                "INSERT INTO custom_strategies (name, spec, created_at, updated_at) VALUES (?,?,?,?)",
                (name, json.dumps(spec), now, now),
            )
            return int(cur.lastrowid)

    def delete_custom_strategy(self, sid: int) -> bool:
        with self._write() as con:
            return con.execute("DELETE FROM custom_strategies WHERE id=?", (sid,)).rowcount > 0

    # --------------------------------------------------------------- watchlists
    def list_watchlists(self) -> list[dict]:
        with self._conn() as con:
            rows = con.execute("SELECT id, name, symbols, created_at FROM watchlists ORDER BY name").fetchall()
        return [{"id": r[0], "name": r[1], "symbols": json.loads(r[2]), "created_at": r[3]} for r in rows]

    def save_watchlist(self, name: str, symbols: list[str], wid: int | None = None) -> int:
        clean = list(dict.fromkeys(s.strip() for s in symbols if s.strip()))
        with self._write() as con:
            if wid is not None and con.execute("SELECT 1 FROM watchlists WHERE id=?", (wid,)).fetchone():
                con.execute("UPDATE watchlists SET name=?, symbols=? WHERE id=?", (name, json.dumps(clean), wid))
                return wid
            cur = con.execute("INSERT INTO watchlists (name, symbols, created_at) VALUES (?,?,?)",
                              (name, json.dumps(clean), int(time.time())))
            return int(cur.lastrowid)

    def delete_watchlist(self, wid: int) -> bool:
        with self._write() as con:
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
                {k: b[k] for k in ("name", "created_at", "request", "summary", "tags", "notes", "curve", "repro")}
                for b in self.list_backtests(with_curve=True)
            ],
            "paper_trades": [{k: t[k] for k in PAPER_FIELDS} for t in self.list_paper_trades()],
        }

    def import_backup(self, data: dict, replace: bool = False) -> dict:
        if data.get("format") != "backaxis-backup":
            raise ValueError("Not a BackAxis backup file")
        with self._write() as con:
            if replace:
                con.execute("DELETE FROM custom_strategies")
                con.execute("DELETE FROM watchlists")
                con.execute("DELETE FROM backtests")
                con.execute("DELETE FROM paper_trades")
        if isinstance(data.get("settings"), dict):
            self.update_settings(data["settings"])
        for c in data.get("custom_strategies", []):
            self.save_custom_strategy(str(c["name"]), c["spec"])
        for w in data.get("watchlists", []):
            self.save_watchlist(str(w["name"]), list(w.get("symbols", [])))
        for b in data.get("snapshots", []):
            self.save_backtest(str(b["name"]), b.get("request", {}), b.get("summary", {}), b.get("tags", []),
                               b.get("notes", ""), b.get("curve", []), b.get("repro", {}))
        for t in data.get("paper_trades", []):
            self.save_paper_trade({k: t.get(k) for k in PAPER_FIELDS if k in t})
        return {
            "custom_strategies": len(data.get("custom_strategies", [])),
            "watchlists": len(data.get("watchlists", [])),
            "snapshots": len(data.get("snapshots", [])),
            "paper_trades": len(data.get("paper_trades", [])),
        }

    # ------------------------------------------------------------ paper trades
    def list_paper_trades(self) -> list[dict]:
        cols = ", ".join(("id",) + PAPER_FIELDS + ("created_at", "updated_at"))
        with self._conn() as con:
            rows = con.execute(f"SELECT {cols} FROM paper_trades ORDER BY COALESCE(entry_time, signal_time, created_at), id").fetchall()
        keys = ("id",) + PAPER_FIELDS + ("created_at", "updated_at")
        return [dict(zip(keys, r)) for r in rows]

    def get_paper_trade(self, tid: int) -> dict | None:
        return next((t for t in self.list_paper_trades() if t["id"] == tid), None)

    def save_paper_trade(self, values: dict, tid: int | None = None) -> int:
        clean = {k: values.get(k) for k in PAPER_FIELDS if k in values}
        clean.setdefault("strategy", "")
        clean.setdefault("reference", "")
        clean.setdefault("notes", "")
        now = int(time.time())
        with self._write() as con:
            if tid is not None and con.execute("SELECT 1 FROM paper_trades WHERE id=?", (tid,)).fetchone():
                sets = ", ".join(f"{k}=?" for k in clean)
                con.execute(f"UPDATE paper_trades SET {sets}, updated_at=? WHERE id=?", (*clean.values(), now, tid))
                return tid
            cols = ", ".join(clean)
            marks = ", ".join("?" for _ in clean)
            cur = con.execute(f"INSERT INTO paper_trades ({cols}, created_at, updated_at) VALUES ({marks}, ?, ?)",
                              (*clean.values(), now, now))
            return int(cur.lastrowid)

    def delete_paper_trade(self, tid: int) -> bool:
        with self._write() as con:
            return con.execute("DELETE FROM paper_trades WHERE id=?", (tid,)).rowcount > 0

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
        with self._write() as con:
            con.executemany(
                "INSERT OR REPLACE INTO settings VALUES (?,?)",
                [(k, json.dumps(v)) for k, v in values.items() if k in DEFAULT_SETTINGS],
            )
        return self.get_settings()

    def reset_settings(self) -> dict:
        with self._write() as con:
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
