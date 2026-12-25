//! SQLite persistence: candle cache, snapshots, strategies, watchlists, paper trades, trials and
//! settings.
//!
//! Candles are stored with UTC timestamps in seconds. Each (symbol, timeframe) pair keeps the date
//! range that was already requested from the provider, so later requests download only what is
//! missing. Price-return series are stored under their own key (`AAPL#PR`).
//!
//! Every connection runs in WAL mode with a 10 s busy timeout. Writes go through one lock per
//! database file and `BEGIN IMMEDIATE`, so readers never block and writers queue instead of failing.
//!
//! The Python releases used the same file up to schema version 4. Before migrating an older one a
//! consistent copy is written next to it (`<name>.bak-v<old>-<timestamp>`); the last three are kept.

use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use backaxis_engine::assets::{PRICE_RETURN, TOTAL_RETURN};
use backaxis_engine::frame::Frame;
use backaxis_engine::trials::{Scope, Trial};
use backaxis_engine::{calendar, Error, Result};
use rusqlite::types::{Value as Sql, ValueRef};
use rusqlite::{params, params_from_iter, Connection, OptionalExtension, Row};
use serde_json::{json, Map, Value};

use crate::config::DEFAULT_SETTINGS;

pub const SCHEMA_VERSION: i64 = 5;
const BUSY_TIMEOUT: Duration = Duration::from_secs(10);
const BACKUPS_KEPT: usize = 3;
const PRICE_RETURN_SUFFIX: &str = "#PR";

const TRIAL_FIELDS: [&str; 6] = ["symbol", "timeframe", "strategy", "combination", "sharpe", "updated_at"];
/// The most recent result of a combination is the one that stays.
const UPSERT_TRIAL: &str = "INSERT INTO trials (symbol, timeframe, strategy, combination, sharpe, updated_at) \
     VALUES (?,?,?,?,?,?) \
     ON CONFLICT DO UPDATE SET sharpe=excluded.sharpe, updated_at=excluded.updated_at \
     WHERE excluded.updated_at >= updated_at";

/// Schema version 1. Later versions are reached with [`migrate`].
pub const SCHEMA: &str = "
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
";

const SCHEMA_V2: &str = "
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
";

const SCHEMA_V4: &str = "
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
";

const SCHEMA_V5: &str = "
CREATE TABLE IF NOT EXISTS trials (
    symbol      TEXT    NOT NULL,
    timeframe   TEXT    NOT NULL,
    strategy    TEXT    NOT NULL,
    combination TEXT    NOT NULL,
    sharpe      REAL    NOT NULL,
    updated_at  INTEGER NOT NULL,
    PRIMARY KEY (symbol, timeframe, strategy, combination)
) WITHOUT ROWID;
";

pub const PAPER_FIELDS: [&str; 17] = [
    "symbol",
    "strategy",
    "reference",
    "direction",
    "signal_time",
    "signal_price",
    "entry_time",
    "entry_price",
    "quantity",
    "stop_loss",
    "take_profit",
    "exit_time",
    "exit_price",
    "fees",
    "expected_return_pct",
    "notes",
    "source",
];

const SNAPSHOT_COLUMNS: &str = "id, name, created_at, request, summary, tags, notes, curve, repro";

/// Cache key of a series: price-return candles have their own.
pub fn storage_key(symbol: &str, adjustment: Option<&str>) -> String {
    if adjustment == Some(PRICE_RETURN) && !symbol.ends_with(PRICE_RETURN_SUFFIX) {
        format!("{symbol}{PRICE_RETURN_SUFFIX}")
    } else {
        symbol.to_string()
    }
}

/// Display symbol and adjustment of a cache key.
pub fn split_key(key: &str) -> (&str, &'static str) {
    match key.strip_suffix(PRICE_RETURN_SUFFIX) {
        Some(symbol) => (symbol, PRICE_RETURN),
        None => (key, TOTAL_RETURN),
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct SeriesMeta {
    pub symbol: String,
    pub timeframe: String,
    pub source: String,
    pub coverage_start: i64,
    pub coverage_end: i64,
    pub updated_at: i64,
    pub adjustment: String,
}

/// A backtest to be saved.
#[derive(Debug, Clone, Default)]
pub struct Snapshot<'a> {
    pub name: &'a str,
    /// UTC seconds; the current time when it is missing.
    pub created_at: Option<i64>,
    pub request: Value,
    pub summary: Value,
    pub tags: Value,
    pub notes: &'a str,
    pub curve: Value,
    pub repro: Value,
}

fn sql(e: rusqlite::Error) -> Error {
    Error::Internal(e.to_string())
}

fn io(e: std::io::Error) -> Error {
    Error::Internal(e.to_string())
}

/// Reads JSON written by Python, whose `NaN` and `Infinity` literals are not valid JSON: they
/// become null.
fn loads(text: &str) -> Result<Value> {
    if let Ok(v) = serde_json::from_str(text) {
        return Ok(v);
    }
    let mut out = String::with_capacity(text.len());
    let (mut rest, mut quoted) = (text, false);
    'scan: while let Some(c) = rest.chars().next() {
        if !quoted {
            for token in ["NaN", "-Infinity", "Infinity"] {
                if let Some(tail) = rest.strip_prefix(token) {
                    out.push_str("null");
                    rest = tail;
                    continue 'scan;
                }
            }
        }
        let mut len = c.len_utf8();
        if quoted && c == '\\' {
            len += rest[len..].chars().next().map_or(0, char::len_utf8);
        } else if c == '"' {
            quoted = !quoted;
        }
        out.push_str(&rest[..len]);
        rest = &rest[len..];
    }
    serde_json::from_str(&out).map_err(|e| Error::Internal(format!("Damaged record in the database: {e}")))
}

fn loads_or(text: Option<String>, default: Value) -> Result<Value> {
    text.filter(|t| !t.is_empty()).map_or(Ok(default), |t| loads(&t))
}

/// Column value of a JSON value.
fn bind(v: &Value) -> Sql {
    match v {
        Value::Null => Sql::Null,
        Value::Bool(b) => Sql::Integer(i64::from(*b)),
        Value::Number(n) => n.as_i64().map_or_else(|| Sql::Real(n.as_f64().unwrap_or(0.0)), Sql::Integer),
        Value::String(s) => Sql::Text(s.clone()),
        v => Sql::Text(v.to_string()),
    }
}

fn cell(v: ValueRef<'_>) -> Value {
    match v {
        ValueRef::Null => Value::Null,
        ValueRef::Integer(i) => json!(i),
        ValueRef::Real(x) => json!(x),
        ValueRef::Text(t) | ValueRef::Blob(t) => json!(String::from_utf8_lossy(t)),
    }
}

/// One write lock per database file, shared by every [`Store`] on it.
fn write_lock_for(path: &Path) -> Arc<Mutex<()>> {
    static LOCKS: LazyLock<Mutex<HashMap<PathBuf, Arc<Mutex<()>>>>> = LazyLock::new(Mutex::default);
    let dir = path.parent().and_then(|d| d.canonicalize().ok()).unwrap_or_default();
    let key = dir.join(path.file_name().unwrap_or_default());
    LOCKS.lock().unwrap_or_else(PoisonError::into_inner).entry(key).or_default().clone()
}

fn connect(path: &Path) -> Result<Connection> {
    let con = Connection::open(path).map_err(sql)?;
    con.busy_timeout(BUSY_TIMEOUT).map_err(sql)?;
    con.pragma_update(None, "journal_mode", "WAL").map_err(sql)?;
    con.pragma_update(None, "synchronous", "NORMAL").map_err(sql)?;
    con.pragma_update(None, "foreign_keys", "ON").map_err(sql)?;
    Ok(con)
}

fn user_version(con: &Connection) -> Result<i64> {
    con.query_row("PRAGMA user_version", [], |r| r.get(0)).map_err(sql)
}

/// Copies the database with the SQLite backup API and prunes older copies.
pub fn backup_database(path: &Path, version: i64, keep: usize) -> Result<Option<PathBuf>> {
    if std::fs::metadata(path).map_or(0, |m| m.len()) == 0 {
        return Ok(None);
    }
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let stamp = chrono::Utc::now().format("%Y%m%dT%H%M%S%6fZ");
    let target = path.with_file_name(format!("{name}.bak-v{version}-{stamp}"));
    let src = Connection::open(path).map_err(sql)?;
    src.busy_timeout(BUSY_TIMEOUT).map_err(sql)?;
    let mut dst = Connection::open(&target).map_err(sql)?;
    let copy = rusqlite::backup::Backup::new(&src, &mut dst).map_err(sql)?;
    copy.run_to_completion(1000, Duration::ZERO, None).map_err(sql)?;
    drop(copy);
    prune_backups(path, keep);
    log::info!("Database backup before migration: {}", target.file_name().unwrap_or_default().to_string_lossy());
    Ok(Some(target))
}

/// Pre-migration copies of a database, oldest first.
pub fn list_backups(path: &Path) -> Vec<PathBuf> {
    let prefix = format!("{}.bak-", path.file_name().unwrap_or_default().to_string_lossy());
    let entries = path.parent().and_then(|d| std::fs::read_dir(d).ok()).into_iter().flatten().flatten();
    let mut found: Vec<_> = entries
        .filter(|e| e.file_name().to_string_lossy().starts_with(&prefix))
        .map(|e| (e.metadata().and_then(|m| m.modified()).ok(), e.file_name(), e.path()))
        .collect();
    found.sort();
    found.into_iter().map(|x| x.2).collect()
}

fn prune_backups(path: &Path, keep: usize) {
    let backups = list_backups(path);
    for old in &backups[..backups.len().saturating_sub(keep)] {
        // One that is in use or already gone is retried at the next migration.
        let _ = std::fs::remove_file(old);
    }
}

fn columns(con: &Connection, table: &str) -> Result<BTreeSet<String>> {
    let mut q = con.prepare(&format!("PRAGMA table_info({table})")).map_err(sql)?;
    let names = q.query_map([], |r| r.get(1)).map_err(sql)?;
    names.collect::<rusqlite::Result<_>>().map_err(sql)
}

/// Brings any existing database up to [`SCHEMA_VERSION`]. Every step can be repeated.
fn migrate(con: &Connection) -> Result<()> {
    con.execute_batch(SCHEMA).map_err(sql)?;
    let version = user_version(con)?;
    let add = |table: &str, column: &str, ddl: &str| -> Result<()> {
        if !columns(con, table)?.contains(column) {
            con.execute_batch(&format!("ALTER TABLE {table} ADD COLUMN {column} TEXT NOT NULL DEFAULT {ddl}"))
                .map_err(sql)?;
        }
        Ok(())
    };
    if version < 2 {
        add("backtests", "tags", "'[]'")?;
        add("backtests", "notes", "''")?;
        add("backtests", "curve", "'[]'")?;
        con.execute_batch(SCHEMA_V2).map_err(sql)?;
    }
    if version < 3 {
        add("series_meta", "adjustment", &format!("'{TOTAL_RETURN}'"))?;
    }
    if version < 4 {
        add("backtests", "repro", "'{}'")?;
        con.execute_batch(SCHEMA_V4).map_err(sql)?;
    }
    if version < 5 {
        con.execute_batch(SCHEMA_V5).map_err(sql)?;
    }
    if version != SCHEMA_VERSION {
        con.pragma_update(None, "user_version", SCHEMA_VERSION).map_err(sql)?;
    }
    Ok(())
}

pub struct Store {
    path: PathBuf,
    lock: Arc<Mutex<()>>,
    last_backup: Option<PathBuf>,
}

impl Store {
    /// Opens a database, creating or migrating it when needed.
    pub fn open(path: impl Into<PathBuf>) -> Result<Store> {
        let path = path.into();
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(io)?;
        }
        let mut store = Store { lock: write_lock_for(&path), path, last_backup: None };
        let lock = store.lock.clone();
        let _guard = lock.lock().unwrap_or_else(PoisonError::into_inner);
        let con = connect(&store.path)?;
        let version = user_version(&con)?;
        let tables: i64 =
            con.query_row("SELECT COUNT(*) FROM sqlite_master WHERE type='table'", [], |r| r.get(0)).map_err(sql)?;
        if tables > 0 && version < SCHEMA_VERSION {
            store.last_backup = backup_database(&store.path, version, BACKUPS_KEPT)?;
        }
        migrate(&con)?;
        drop(con);
        Ok(store)
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Copy written by the migration that ran when the store was opened.
    pub fn last_backup(&self) -> Option<&Path> {
        self.last_backup.as_deref()
    }

    /// A configured connection for reading.
    pub fn connect(&self) -> Result<Connection> {
        connect(&self.path)
    }

    fn lock(&self) -> MutexGuard<'_, ()> {
        self.lock.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Serialized write transaction, rolled back on error.
    fn write<T>(&self, f: impl FnOnce(&Connection) -> rusqlite::Result<T>) -> Result<T> {
        let _guard = self.lock();
        let con = self.connect()?;
        let mut attempt = 0;
        // Another process may hold the write lock beyond the busy timeout.
        while let Err(e) = con.execute_batch("BEGIN IMMEDIATE") {
            use rusqlite::ErrorCode::{DatabaseBusy, DatabaseLocked};
            if attempt == 5 || !matches!(e.sqlite_error_code(), Some(DatabaseBusy | DatabaseLocked)) {
                return Err(sql(e));
            }
            std::thread::sleep(Duration::from_millis(50 << attempt));
            attempt += 1;
        }
        // Closing the connection without a commit rolls back.
        let out = f(&con).map_err(sql)?;
        con.execute_batch("COMMIT").map_err(sql)?;
        Ok(out)
    }

    fn rows<T>(
        &self,
        query: &str,
        args: impl rusqlite::Params,
        f: impl FnMut(&Row<'_>) -> rusqlite::Result<T>,
    ) -> Result<Vec<T>> {
        let con = self.connect()?;
        let mut q = con.prepare(query).map_err(sql)?;
        let rows = q.query_map(args, f).map_err(sql)?;
        rows.collect::<rusqlite::Result<_>>().map_err(sql)
    }

    pub fn schema_version(&self) -> Result<i64> {
        user_version(&self.connect()?)
    }

    // -------------------------------------------------------------- candles

    pub fn upsert_candles(&self, symbol: &str, timeframe: &str, df: &Frame) -> Result<usize> {
        if df.is_empty() {
            return Ok(0);
        }
        self.write(|con| {
            let mut q = con.prepare("INSERT OR REPLACE INTO candles VALUES (?,?,?,?,?,?,?,?)")?;
            for i in 0..df.len() {
                let [o, h, l, c, v] = df.row(i);
                q.execute(params![symbol, timeframe, df.ts[i], o, h, l, c, if v.is_nan() { 0.0 } else { v }])?;
            }
            Ok(df.len())
        })
    }

    /// Candles inside `[start, end]`.
    pub fn load_candles(&self, symbol: &str, timeframe: &str, start: Option<i64>, end: Option<i64>) -> Result<Frame> {
        let con = self.connect()?;
        let mut q = con
            .prepare(
                "SELECT ts, open, high, low, close, volume FROM candles \
                 WHERE symbol=? AND timeframe=? AND ts>=? AND ts<=? ORDER BY ts",
            )
            .map_err(sql)?;
        let args = params![symbol, timeframe, start.unwrap_or(i64::MIN), end.unwrap_or(i64::MAX)];
        let mut rows = q.query(args).map_err(sql)?;
        let mut df = Frame::default();
        while let Some(r) = rows.next().map_err(sql)? {
            let row = || Ok([r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?]);
            df.push(r.get(0).map_err(sql)?, row().map_err(sql)?);
        }
        Ok(df)
    }

    pub fn last_ts(&self, symbol: &str, timeframe: &str) -> Result<Option<i64>> {
        let args = params![symbol, timeframe];
        self.connect()?
            .query_row("SELECT MAX(ts) FROM candles WHERE symbol=? AND timeframe=?", args, |r| r.get(0))
            .map_err(sql)
    }

    // ----------------------------------------------------------------- meta

    pub fn get_meta(&self, symbol: &str, timeframe: &str) -> Result<Option<SeriesMeta>> {
        self.connect()?
            .query_row(
                "SELECT symbol, timeframe, source, coverage_start, coverage_end, updated_at, adjustment \
                 FROM series_meta WHERE symbol=? AND timeframe=?",
                params![symbol, timeframe],
                |r| {
                    Ok(SeriesMeta {
                        symbol: r.get(0)?,
                        timeframe: r.get(1)?,
                        source: r.get(2)?,
                        coverage_start: r.get(3)?,
                        coverage_end: r.get(4)?,
                        updated_at: r.get(5)?,
                        adjustment: r.get(6)?,
                    })
                },
            )
            .optional()
            .map_err(sql)
    }

    /// Records the range covered by a series. The adjustment comes from the key unless given.
    pub fn set_meta(
        &self,
        symbol: &str,
        timeframe: &str,
        source: &str,
        (start, end): (i64, i64),
        adjustment: Option<&str>,
    ) -> Result<()> {
        let adjustment = adjustment.unwrap_or(split_key(symbol).1);
        self.write(|con| {
            con.execute(
                "INSERT OR REPLACE INTO series_meta (symbol, timeframe, source, coverage_start, coverage_end, \
                 updated_at, adjustment) VALUES (?,?,?,?,?,?,?)",
                params![symbol, timeframe, source, start, end, calendar::now(), adjustment],
            )
        })?;
        Ok(())
    }

    pub fn list_series(&self) -> Result<Vec<Value>> {
        self.rows(
            "SELECT m.symbol, m.timeframe, m.source, m.coverage_start, m.coverage_end, m.updated_at, \
                    COUNT(c.ts), MIN(c.ts), MAX(c.ts), m.adjustment \
             FROM series_meta m \
             LEFT JOIN candles c ON c.symbol = m.symbol AND c.timeframe = m.timeframe \
             GROUP BY m.symbol, m.timeframe \
             ORDER BY m.updated_at DESC",
            [],
            |r| {
                let (key, tf, n): (String, String, i64) = (r.get(0)?, r.get(1)?, r.get(6)?);
                let (display, key_adjustment) = split_key(&key);
                let adjustment: Option<String> = r.get(9)?;
                // About 8 numeric columns of 8 bytes plus the key, per row.
                let row_size = 64 + key.chars().count() as i64 + tf.chars().count() as i64;
                Ok(json!({
                    "symbol": display,
                    "key": key,
                    "adjustment": adjustment.filter(|a| !a.is_empty()).unwrap_or_else(|| key_adjustment.into()),
                    "timeframe": tf,
                    "source": cell(r.get_ref(2)?),
                    "coverage_start": cell(r.get_ref(3)?),
                    "coverage_end": cell(r.get_ref(4)?),
                    "updated_at": cell(r.get_ref(5)?),
                    "rows": n,
                    "first_ts": cell(r.get_ref(7)?),
                    "last_ts": cell(r.get_ref(8)?),
                    "size_bytes": n * row_size,
                }))
            },
        )
    }

    /// Deletes one timeframe of a series, or all of them. Returns the number of candles.
    pub fn delete_series(&self, symbol: &str, timeframe: Option<&str>) -> Result<usize> {
        self.write(|con| match timeframe.filter(|t| !t.is_empty()) {
            Some(tf) => {
                let n = con.execute("DELETE FROM candles WHERE symbol=? AND timeframe=?", params![symbol, tf])?;
                con.execute("DELETE FROM series_meta WHERE symbol=? AND timeframe=?", params![symbol, tf])?;
                Ok(n)
            }
            None => {
                let n = con.execute("DELETE FROM candles WHERE symbol=?", [symbol])?;
                con.execute("DELETE FROM series_meta WHERE symbol=?", [symbol])?;
                Ok(n)
            }
        })
    }

    pub fn clear_cache(&self) -> Result<()> {
        self.write(|con| {
            con.execute("DELETE FROM candles", [])?;
            con.execute("DELETE FROM series_meta", [])
        })?;
        self.vacuum()
    }

    pub fn vacuum(&self) -> Result<()> {
        let _guard = self.lock();
        self.connect()?.execute_batch("VACUUM").map_err(sql)
    }

    /// Counts for the diagnostics bundle (no symbols, no personal data).
    pub fn stats(&self) -> Result<Value> {
        let con = self.connect()?;
        let count = |q: &str| con.query_row(q, [], |r| r.get::<_, i64>(0)).map_err(sql);
        let journal: String = con.query_row("PRAGMA journal_mode", [], |r| r.get(0)).map_err(sql)?;
        let names = list_backups(&self.path);
        let names = names.iter().map(|p| json!(p.file_name().unwrap_or_default().to_string_lossy()));
        Ok(json!({
            "schema_version": user_version(&con)?,
            "journal_mode": journal,
            "series": count("SELECT COUNT(*) FROM series_meta")?,
            "cached_tickers": count("SELECT COUNT(DISTINCT symbol) FROM series_meta")?,
            "candles": count("SELECT COUNT(*) FROM candles")?,
            "snapshots": count("SELECT COUNT(*) FROM backtests")?,
            "paper_trades": count("SELECT COUNT(*) FROM paper_trades")?,
            "trials": count("SELECT COUNT(*) FROM trials")?,
            "db_size_bytes": self.file_size(),
            "backups": names.collect::<Value>(),
        }))
    }

    /// Size on disk, journal included.
    pub fn file_size(&self) -> u64 {
        let size = |suffix: &str| {
            let mut p = self.path.clone().into_os_string();
            p.push(suffix);
            std::fs::metadata(p).map_or(0, |m| m.len())
        };
        ["", "-wal", "-shm"].map(size).iter().sum()
    }

    // ------------------------------------------------------------ snapshots

    pub fn save_backtest(&self, s: &Snapshot<'_>) -> Result<i64> {
        let or = |v: &Value, default: &str| {
            let empty = v.is_null() || v.as_array().is_some_and(Vec::is_empty);
            if empty {
                default.to_string()
            } else {
                v.to_string()
            }
        };
        self.write(|con| {
            con.execute(
                "INSERT INTO backtests (name, created_at, request, summary, tags, notes, curve, repro) \
                 VALUES (?,?,?,?,?,?,?,?)",
                params![
                    s.name,
                    s.created_at.unwrap_or_else(calendar::now),
                    s.request.to_string(),
                    s.summary.to_string(),
                    or(&s.tags, "[]"),
                    s.notes,
                    or(&s.curve, "[]"),
                    or(&s.repro, "{}"),
                ],
            )?;
            Ok(con.last_insert_rowid())
        })
    }

    fn snapshots(&self, tail: &str, args: impl rusqlite::Params, with_curve: bool) -> Result<Vec<Value>> {
        type Raw = (i64, String, i64, String, String, [Option<String>; 4]);
        let raw: Vec<Raw> = self.rows(&format!("SELECT {SNAPSHOT_COLUMNS} FROM backtests {tail}"), args, |r| {
            let text = [r.get(5)?, r.get(6)?, r.get(7)?, r.get(8)?];
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, text))
        })?;
        raw.into_iter()
            .map(|(id, name, created_at, request, summary, [tags, notes, curve, repro])| {
                let mut out = json!({
                    "id": id,
                    "name": name,
                    "created_at": created_at,
                    "request": loads(&request)?,
                    "summary": loads(&summary)?,
                    "tags": loads_or(tags, json!([]))?,
                    "notes": notes.unwrap_or_default(),
                    "repro": loads_or(repro, json!({}))?,
                });
                if with_curve {
                    out["curve"] = loads_or(curve, json!([]))?;
                }
                Ok(out)
            })
            .collect()
    }

    pub fn list_backtests(&self, with_curve: bool) -> Result<Vec<Value>> {
        self.snapshots("ORDER BY created_at DESC, id DESC", [], with_curve)
    }

    pub fn get_backtest(&self, id: i64) -> Result<Option<Value>> {
        Ok(self.snapshots("WHERE id=?", [id], true)?.pop())
    }

    pub fn update_backtest(
        &self,
        id: i64,
        name: Option<&str>,
        tags: Option<&[String]>,
        notes: Option<&str>,
    ) -> Result<bool> {
        let mut set: Vec<(&str, Value)> = Vec::new();
        set.extend(name.map(|v| ("name=?", json!(v))));
        set.extend(tags.map(|v| ("tags=?", json!(v))));
        set.extend(notes.map(|v| ("notes=?", json!(v))));
        if set.is_empty() {
            return Ok(false);
        }
        let names: Vec<_> = set.iter().map(|x| x.0).collect();
        let query = format!("UPDATE backtests SET {} WHERE id=?", names.join(", "));
        set.push(("id", json!(id)));
        self.write(|con| Ok(con.execute(&query, params_from_iter(set.iter().map(|x| bind(&x.1))))? > 0))
    }

    fn delete(&self, table: &str, id: i64) -> Result<bool> {
        self.write(|con| Ok(con.execute(&format!("DELETE FROM {table} WHERE id=?"), [id])? > 0))
    }

    pub fn delete_backtest(&self, id: i64) -> Result<bool> {
        self.delete("backtests", id)
    }

    // ---------------------------------------------------- custom strategies

    fn custom_strategies(&self, tail: &str, args: impl rusqlite::Params) -> Result<Vec<Value>> {
        let query = format!("SELECT id, name, spec, created_at, updated_at FROM custom_strategies {tail}");
        let raw: Vec<(i64, String, String, i64, i64)> =
            self.rows(&query, args, |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)))?;
        raw.into_iter()
            .map(|(id, name, spec, created, updated)| {
                Ok(json!({
                    "id": id, "name": name, "spec": loads(&spec)?, "created_at": created, "updated_at": updated,
                }))
            })
            .collect()
    }

    pub fn list_custom_strategies(&self) -> Result<Vec<Value>> {
        self.custom_strategies("ORDER BY updated_at DESC", [])
    }

    pub fn get_custom_strategy(&self, id: i64) -> Result<Option<Value>> {
        Ok(self.custom_strategies("WHERE id=?", [id])?.pop())
    }

    /// Updates the strategy `id`, or creates one when it does not exist.
    pub fn save_custom_strategy(&self, name: &str, spec: &Value, id: Option<i64>) -> Result<i64> {
        let (now, spec) = (calendar::now(), spec.to_string());
        self.write(|con| {
            if let Some(id) = id {
                let args = params![name, spec, now, id];
                if con.execute("UPDATE custom_strategies SET name=?, spec=?, updated_at=? WHERE id=?", args)? > 0 {
                    return Ok(id);
                }
            }
            con.execute(
                "INSERT INTO custom_strategies (name, spec, created_at, updated_at) VALUES (?,?,?,?)",
                params![name, spec, now, now],
            )?;
            Ok(con.last_insert_rowid())
        })
    }

    pub fn delete_custom_strategy(&self, id: i64) -> Result<bool> {
        self.delete("custom_strategies", id)
    }

    // ----------------------------------------------------------- watchlists

    pub fn list_watchlists(&self) -> Result<Vec<Value>> {
        let raw: Vec<(i64, String, String, i64)> =
            self.rows("SELECT id, name, symbols, created_at FROM watchlists ORDER BY name", [], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
            })?;
        raw.into_iter()
            .map(|(id, name, symbols, created)| {
                Ok(json!({"id": id, "name": name, "symbols": loads(&symbols)?, "created_at": created}))
            })
            .collect()
    }

    /// Updates the list `id`, or creates one when it does not exist. Repeated symbols are dropped.
    pub fn save_watchlist(&self, name: &str, symbols: &[String], id: Option<i64>) -> Result<i64> {
        let mut clean: Vec<&str> = Vec::new();
        for s in symbols.iter().map(|s| s.trim()).filter(|s| !s.is_empty()) {
            if !clean.contains(&s) {
                clean.push(s);
            }
        }
        let clean = json!(clean).to_string();
        self.write(|con| {
            if let Some(id) = id {
                if con.execute("UPDATE watchlists SET name=?, symbols=? WHERE id=?", params![name, clean, id])? > 0 {
                    return Ok(id);
                }
            }
            let args = params![name, clean, calendar::now()];
            con.execute("INSERT INTO watchlists (name, symbols, created_at) VALUES (?,?,?)", args)?;
            Ok(con.last_insert_rowid())
        })
    }

    pub fn delete_watchlist(&self, id: i64) -> Result<bool> {
        self.delete("watchlists", id)
    }

    // --------------------------------------------------------------- trials

    pub fn list_trials(&self, scope: &Scope) -> Result<Vec<Trial>> {
        self.rows(
            "SELECT combination, sharpe FROM trials WHERE symbol=? AND timeframe=? AND strategy=? ORDER BY combination",
            params![scope.symbol, scope.timeframe, scope.strategy],
            |r| Ok(Trial { combination: r.get(0)?, sharpe: r.get(1)? }),
        )
    }

    pub fn count_trials(&self, scope: &Scope) -> Result<i64> {
        self.connect()?
            .query_row(
                "SELECT COUNT(*) FROM trials WHERE symbol=? AND timeframe=? AND strategy=?",
                params![scope.symbol, scope.timeframe, scope.strategy],
                |r| r.get(0),
            )
            .map_err(sql)
    }

    pub fn save_trials(&self, scope: &Scope, trials: &[Trial]) -> Result<()> {
        if trials.is_empty() {
            return Ok(());
        }
        let now = calendar::now();
        self.write(|con| {
            let mut q = con.prepare(UPSERT_TRIAL)?;
            for t in trials {
                q.execute(params![scope.symbol, scope.timeframe, scope.strategy, t.combination, t.sharpe, now])?;
            }
            Ok(())
        })
    }

    pub fn delete_trials(&self, scope: &Scope) -> Result<usize> {
        self.write(|con| {
            con.execute(
                "DELETE FROM trials WHERE symbol=? AND timeframe=? AND strategy=?",
                params![scope.symbol, scope.timeframe, scope.strategy],
            )
        })
    }

    fn export_trials(&self) -> Result<Vec<Value>> {
        let query =
            format!("SELECT {} FROM trials ORDER BY symbol, timeframe, strategy, combination", TRIAL_FIELDS.join(", "));
        self.rows(&query, [], |r| {
            TRIAL_FIELDS.iter().enumerate().map(|(i, k)| Ok((k.to_string(), cell(r.get_ref(i)?)))).collect()
        })
    }

    // --------------------------------------------------------------- backup

    pub fn export_backup(&self) -> Result<Value> {
        let pick = |rows: Vec<Value>, keys: &[&str]| -> Value {
            rows.iter().map(|r| keys.iter().map(|k| (k.to_string(), r[*k].clone())).collect::<Value>()).collect()
        };
        let snapshot = ["name", "created_at", "request", "summary", "tags", "notes", "curve", "repro"];
        Ok(json!({
            "format": "backaxis-backup",
            "version": 1,
            "schema": SCHEMA_VERSION,
            "created_at": calendar::now(),
            "settings": self.get_settings()?,
            "custom_strategies": pick(self.list_custom_strategies()?, &["id", "name", "spec"]),
            "watchlists": pick(self.list_watchlists()?, &["name", "symbols"]),
            "snapshots": pick(self.list_backtests(true)?, &snapshot),
            "paper_trades": pick(self.list_paper_trades()?, &PAPER_FIELDS),
            "trials": self.export_trials()?,
        }))
    }

    /// Adds the contents of a backup file, or replaces the current ones with them.
    pub fn import_backup(&self, data: &Value, replace: bool) -> Result<Value> {
        if data["format"] != "backaxis-backup" {
            return Err(Error::value("Not a BackAxis backup file"));
        }
        let list = |key: &str| data[key].as_array().map_or(&[][..], Vec::as_slice);
        let name = |v: &Value| match &v["name"] {
            Value::Null => Err(Error::value("Not a BackAxis backup file")),
            v => Ok(backaxis_engine::num::py_str(v)),
        };
        // Checked before anything is deleted.
        for key in ["custom_strategies", "watchlists", "snapshots"] {
            list(key).iter().try_for_each(|v| name(v).map(drop))?;
        }
        let mut trials = Vec::new();
        for t in list("trials") {
            let text = |k: &str| t[k].as_str().map(str::to_string);
            let row = || {
                let key = [text("symbol")?, text("timeframe")?, text("strategy")?, text("combination")?];
                Some((key, t["sharpe"].as_f64()?, t["updated_at"].as_i64()?))
            };
            trials.push(row().ok_or_else(|| Error::value("Not a BackAxis backup file"))?);
        }
        if replace {
            self.write(|con| {
                for table in ["custom_strategies", "watchlists", "backtests", "paper_trades", "trials"] {
                    con.execute(&format!("DELETE FROM {table}"), [])?;
                }
                Ok(())
            })?;
        }
        if let Some(settings) = data["settings"].as_object() {
            self.update_settings(settings)?;
        }
        // Restored strategies get another id, which their trials follow.
        let mut ids: HashMap<String, String> = HashMap::new();
        for c in list("custom_strategies") {
            let id = self.save_custom_strategy(&name(c)?, &c["spec"], None)?;
            ids.insert(format!("custom:{}", c["id"]), format!("custom:{id}"));
        }
        trials.retain(|t| !t.0[2].starts_with("custom:") || ids.contains_key(&t.0[2]));
        self.write(|con| {
            let mut q = con.prepare(UPSERT_TRIAL)?;
            for ([symbol, timeframe, strategy, combination], sharpe, updated_at) in &trials {
                let strategy = ids.get(strategy).unwrap_or(strategy);
                q.execute(params![symbol, timeframe, strategy, combination, sharpe, updated_at])?;
            }
            Ok(())
        })?;
        for w in list("watchlists") {
            let symbols = w["symbols"].as_array().into_iter().flatten().filter_map(Value::as_str);
            self.save_watchlist(&name(w)?, &symbols.map(str::to_string).collect::<Vec<_>>(), None)?;
        }
        // Exported from the newest to the oldest: the ids follow the dates again.
        for b in list("snapshots").iter().rev() {
            let get = |k: &str| b.get(k).cloned().unwrap_or_else(|| json!({}));
            self.save_backtest(&Snapshot {
                name: &name(b)?,
                created_at: b["created_at"].as_i64(),
                request: get("request"),
                summary: get("summary"),
                tags: b["tags"].clone(),
                notes: b["notes"].as_str().unwrap_or(""),
                curve: b["curve"].clone(),
                repro: b["repro"].clone(),
            })?;
        }
        for t in list("paper_trades") {
            if let Some(t) = t.as_object() {
                self.save_paper_trade(t, None)?;
            }
        }
        Ok(json!({
            "custom_strategies": list("custom_strategies").len(),
            "watchlists": list("watchlists").len(),
            "snapshots": list("snapshots").len(),
            "paper_trades": list("paper_trades").len(),
            "trials": trials.len(),
        }))
    }

    // --------------------------------------------------------- paper trades

    pub fn list_paper_trades(&self) -> Result<Vec<Value>> {
        let keys: Vec<&str> = ["id"].into_iter().chain(PAPER_FIELDS).chain(["created_at", "updated_at"]).collect();
        let query = format!(
            "SELECT {} FROM paper_trades ORDER BY COALESCE(entry_time, signal_time, created_at), id",
            keys.join(", ")
        );
        self.rows(&query, [], |r| {
            keys.iter().enumerate().map(|(i, k)| Ok((k.to_string(), cell(r.get_ref(i)?)))).collect()
        })
    }

    pub fn get_paper_trade(&self, id: i64) -> Result<Option<Value>> {
        Ok(self.list_paper_trades()?.into_iter().find(|t| t["id"] == id))
    }

    /// Updates the given fields of the trade `id`, or creates one when it does not exist.
    pub fn save_paper_trade(&self, values: &Map<String, Value>, id: Option<i64>) -> Result<i64> {
        let mut clean: Vec<(&str, Value)> =
            PAPER_FIELDS.iter().filter_map(|k| Some((*k, values.get(*k)?.clone()))).collect();
        for k in ["strategy", "reference", "notes"] {
            if !values.contains_key(k) {
                clean.push((k, json!("")));
            }
        }
        let now = Sql::Integer(calendar::now());
        self.write(|con| {
            let args = |last: Sql| {
                let values = clean.iter().map(|x| bind(&x.1));
                params_from_iter(values.chain([now.clone(), last]).collect::<Vec<_>>())
            };
            if let Some(id) = id {
                let set: Vec<_> = clean.iter().map(|x| format!("{}=?", x.0)).collect();
                let query = format!("UPDATE paper_trades SET {}, updated_at=? WHERE id=?", set.join(", "));
                if con.execute(&query, args(Sql::Integer(id)))? > 0 {
                    return Ok(id);
                }
            }
            let names: Vec<_> = clean.iter().map(|x| x.0).collect();
            let query = format!(
                "INSERT INTO paper_trades ({}, created_at, updated_at) VALUES ({}?, ?)",
                names.join(", "),
                "?, ".repeat(names.len())
            );
            con.execute(&query, args(now.clone()))?;
            Ok(con.last_insert_rowid())
        })
    }

    pub fn delete_paper_trade(&self, id: i64) -> Result<bool> {
        self.delete("paper_trades", id)
    }

    // ------------------------------------------------------------- settings

    pub fn get_settings(&self) -> Result<Map<String, Value>> {
        let rows: Vec<(String, String)> =
            self.rows("SELECT key, value FROM settings", [], |r| Ok((r.get(0)?, r.get(1)?)))?;
        let mut out = DEFAULT_SETTINGS.clone();
        out.extend(rows.into_iter().filter_map(|(k, v)| Some((k, loads(&v).ok()?))));
        Ok(out)
    }

    /// Stores the known keys of `values`.
    pub fn update_settings(&self, values: &Map<String, Value>) -> Result<Map<String, Value>> {
        self.write(|con| {
            for (k, v) in values.iter().filter(|x| DEFAULT_SETTINGS.contains_key(x.0)) {
                con.execute("INSERT OR REPLACE INTO settings VALUES (?,?)", params![k, v.to_string()])?;
            }
            Ok(())
        })?;
        self.get_settings()
    }

    pub fn reset_settings(&self) -> Result<Map<String, Value>> {
        self.write(|con| con.execute("DELETE FROM settings", []))?;
        self.get_settings()
    }
}
