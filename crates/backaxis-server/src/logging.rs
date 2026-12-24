//! Log files.
//!
//! The engine writes `backend.log` (rotated) into the log directory of the desktop shell, next to
//! the shell's own `host.log`. Every line is redacted before it is written.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use log::{LevelFilter, Log, Metadata, Record};

use crate::diagnostics::{known_secrets, sanitize};

pub const LOG_FILE: &str = "backend.log";
pub const MAX_BYTES: u64 = 5 * 1024 * 1024;
pub const BACKUPS: usize = 3;

/// A file that is renamed to `<name>.1`, `.2`... when it reaches its maximum size.
pub struct RotatingFile {
    path: PathBuf,
    max_bytes: u64,
    backups: usize,
    /// Open file and its size.
    file: Option<(File, u64)>,
}

impl RotatingFile {
    pub fn new(path: impl Into<PathBuf>, max_bytes: u64, backups: usize) -> Self {
        RotatingFile { path: path.into(), max_bytes, backups, file: None }
    }

    fn numbered(&self, n: usize) -> PathBuf {
        let mut p = self.path.clone().into_os_string();
        p.push(format!(".{n}"));
        p.into()
    }

    fn open(&self) -> io::Result<(File, u64)> {
        let file = OpenOptions::new().create(true).append(true).open(&self.path)?;
        let size = file.metadata()?.len();
        Ok((file, size))
    }

    pub fn write(&mut self, text: &str) -> io::Result<()> {
        let n = text.len() as u64;
        let mut current = self.file.take().map_or_else(|| self.open(), Ok)?;
        if current.1 > 0 && current.1 + n > self.max_bytes {
            drop(current);
            for i in (1..self.backups).rev() {
                let _ = fs::rename(self.numbered(i), self.numbered(i + 1));
            }
            fs::rename(&self.path, self.numbered(1))?;
            current = self.open()?;
        }
        current.0.write_all(text.as_bytes())?;
        current.1 += n;
        self.file = Some(current);
        Ok(())
    }
}

/// One log line: time, level, source and redacted message.
pub fn line(record: &Record<'_>) -> String {
    let now = chrono::Local::now().format("%Y-%m-%d %H:%M:%S,%3f");
    let message = sanitize(&record.args().to_string(), &known_secrets(), &[]);
    format!("{now} {} {}: {message}\n", record.level(), record.target())
}

struct Logger {
    file: Mutex<RotatingFile>,
    level: LevelFilter,
}

impl Log for Logger {
    fn enabled(&self, m: &Metadata<'_>) -> bool {
        // Libraries only report problems; their routine messages are noise here.
        let own = m.target().starts_with("backaxis");
        m.level() <= if own { self.level } else { self.level.min(LevelFilter::Warn) }
    }

    fn log(&self, record: &Record<'_>) {
        if !self.enabled(record.metadata()) {
            return;
        }
        let text = line(record);
        // A full disk or a closed terminal must not stop the engine.
        let _ = self.file.lock().unwrap_or_else(PoisonError::into_inner).write(&text);
        let _ = io::stderr().write_all(text.as_bytes());
    }

    fn flush(&self) {}
}

/// Starts logging to `backend.log` in `dir` and to the standard error. Standard output is never
/// used: it carries the protocol of the MCP server.
pub fn init(dir: &Path, level: LevelFilter) -> io::Result<()> {
    fs::create_dir_all(dir)?;
    let file = RotatingFile::new(dir.join(LOG_FILE), MAX_BYTES, BACKUPS);
    log::set_max_level(level);
    // Fails only when the process already has a logger.
    if log::set_boxed_logger(Box::new(Logger { file: Mutex::new(file), level })).is_ok() {
        // The desktop application has no terminal where a panic could be read.
        std::panic::set_hook(Box::new(|info| log::error!(target: "backaxis", "{info}")));
    }
    Ok(())
}
