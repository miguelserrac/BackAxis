//! Redaction of private data and the diagnostics bundle.
//!
//! The bundle is a `.zip` with the recent logs and a summary of the environment. Tokens, keys,
//! passwords, e-mail addresses and user names in paths are redacted from everything it holds.

use std::collections::BTreeSet;
use std::fs::File;
use std::io::{self, BufRead, BufReader, Cursor, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex, PoisonError};

use backaxis_engine::{Error, Result, VERSION};
use regex::Regex;
use serde_json::{json, Value};
use zip::write::SimpleFileOptions;

use crate::mcp::settings::SETTINGS_FILE;
use crate::store::Store;
use crate::webhooks::SECRET_KEYS;

const REDACTED: &str = "[REDACTED]";
/// Bytes of each log kept in the bundle, from its end.
const TAIL: u64 = 4 * 1024 * 1024;
const README: &str = "BackAxis diagnostics bundle. Tokens, keys, credentials, e-mail addresses and user names in \
                      paths have been redacted.\n";

static SECRETS: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());

/// Adds a value that must never appear in the logs or in the diagnostics bundle.
pub fn register_secret(value: &str) {
    let value = value.trim();
    if value.len() >= 4 {
        SECRETS.lock().unwrap_or_else(PoisonError::into_inner).insert(value.into());
    }
}

pub fn known_secrets() -> Vec<String> {
    SECRETS.lock().unwrap_or_else(PoisonError::into_inner).iter().cloned().collect()
}

static PATTERNS: LazyLock<Vec<(Regex, &str)>> = LazyLock::new(|| {
    let keys = "(?:x-)?(?:api[_-]?key|apikey|api[_-]?secret|secret(?:[_-]?key)?|access[_-]?token|refresh[_-]?token|\
                chat[_-]?id|webhook[_-]?url|webhook_telegram_token|webhook_discord_url|auth[_-]?token|\
                session[_-]?token|token|password|passwd|pwd|private[_-]?key|client[_-]?secret|credentials?)";
    let assignment = format!(r#"(?i)(["']?{keys}["']?\s*[:=]\s*["']?)([^\s"',;&}}]+)"#);
    let patterns = [
        (
            r#"(?i)https?://(?:ptb\.|canary\.)?discord(?:app)?\.com/api/webhooks/[^\s"'<>]+"#,
            "https://discord.com/api/webhooks/[REDACTED]",
        ),
        // Telegram bot tokens, also inside an address.
        (r"\b(?:bot)?\d{6,12}:[A-Za-z0-9_-]{30,}", REDACTED),
        (r#"(?i)(authorization\s*[:=]\s*)(bearer|basic|token)?\s*[^\s"',;]+"#, "${1}${2} [REDACTED]"),
        (r"(?i)\b(bearer)\s+[A-Za-z0-9._~+/=-]{8,}", "${1} [REDACTED]"),
        (assignment.as_str(), "${1}[REDACTED]"),
        (r"[A-Za-z0-9._%+-]+@[A-Za-z0-9.-]+\.[A-Za-z]{2,}", "<email>"),
        // User names inside home directories.
        (r#"(?i)([A-Z]:[\\/]+(?:Users|Documents and Settings)[\\/]+)([^\\/\s"']+)"#, "${1}<user>"),
        (r#"(/Users/|/home/)([^/\s"']+)"#, "${1}<user>"),
    ];
    patterns.into_iter().filter_map(|(p, to)| Some((Regex::new(p).ok()?, to))).collect()
});

/// Replaces whole words only: a short user name may be part of another word.
fn replace_word(text: &str, word: &str, to: &str) -> String {
    let joined = |c: Option<char>| c.is_some_and(|c| c.is_ascii_alphanumeric());
    let mut out = String::with_capacity(text.len());
    let mut last = 0;
    for (i, _) in text.match_indices(word) {
        let end = i + word.len();
        if !joined(text[..i].chars().next_back()) && !joined(text[end..].chars().next()) {
            out.push_str(&text[last..i]);
            out.push_str(to);
            last = end;
        }
    }
    out + &text[last..]
}

pub fn sanitize(text: &str, secrets: &[String], users: &[String]) -> String {
    let longest_first = |values: &[String]| {
        let mut v: Vec<String> = values.iter().filter(|s| !s.is_empty()).cloned().collect();
        v.sort_by_key(|s| std::cmp::Reverse(s.len()));
        v
    };
    let mut text = text.to_string();
    for s in longest_first(secrets) {
        text = text.replace(&s, REDACTED);
    }
    for (pattern, to) in PATTERNS.iter() {
        text = pattern.replace_all(&text, *to).into_owned();
    }
    for name in longest_first(users) {
        text = replace_word(&text, &name, "<user>");
    }
    text
}

/// Secrets in use: webhook settings and MCP tokens.
fn secrets(store: &Store, log_dir: &Path) -> Vec<String> {
    let mut out = known_secrets();
    if let Ok(settings) = store.get_settings() {
        let values = SECRET_KEYS.iter().filter_map(|k| settings.get(*k)?.as_str());
        out.extend(values.map(str::trim).filter(|v| v.len() >= 4).map(str::to_string));
    }
    for dir in [store.path().parent(), log_dir.parent()].into_iter().flatten() {
        let settings = std::fs::read_to_string(dir.join(SETTINGS_FILE)).ok();
        let settings: Option<Value> = settings.and_then(|t| serde_json::from_str(&t).ok());
        let token = settings.as_ref().and_then(|s| s.get("token")?.as_str()).filter(|t| t.len() >= 8);
        out.extend(token.map(str::to_string));
    }
    out
}

fn user_names() -> Vec<String> {
    let names = ["LOGNAME", "USER", "LNAME", "USERNAME"].iter().filter_map(|k| std::env::var(k).ok());
    names.filter(|n| n.len() >= 3 && !["root", "user", "admin", "runner"].contains(&&*n.to_lowercase())).collect()
}

/// Summary of the environment for a bug report.
pub fn environment(store: &Store, python: Value) -> Value {
    let os = os_info::get();
    let system = match std::env::consts::OS {
        "linux" => "Linux",
        "macos" => "Darwin",
        "windows" => "Windows",
        other => other,
    };
    json!({
        "app": "BackAxis",
        "version": VERSION,
        "generated_at": chrono::Utc::now().format("%Y-%m-%dT%H:%M:%SZ").to_string(),
        "os": {
            "system": system,
            "release": os.edition().map_or_else(|| os.os_type().to_string(), str::to_string),
            "version": os.version().to_string(),
            "machine": std::env::consts::ARCH,
        },
        // Interpreter that runs the user's plugins, if any was needed.
        "python": python,
        "sqlite": {"library": rusqlite::version()},
        "cpu_count": std::thread::available_parallelism().map_or(Value::Null, |n| json!(n.get())),
        "database": store.stats().unwrap_or_else(|e| json!({"error": e.to_string()})),
    })
}

/// [`environment`] with the private data redacted.
pub fn sanitized_environment(store: &Store, python: Value, log_dir: &Path) -> Result<Value> {
    let mut env = environment(store, python);
    env["log_dir"] = json!(log_dir.to_string_lossy());
    serde_json::from_str(&sanitize(&env.to_string(), &[], &[])).map_err(|e| Error::Internal(e.to_string()))
}

fn tail(path: &Path) -> io::Result<String> {
    let mut file = File::open(path)?;
    let size = file.metadata()?.len();
    let mut bytes = Vec::new();
    if size > TAIL {
        file.seek(SeekFrom::Start(size - TAIL))?;
        let mut reader = BufReader::new(file);
        reader.read_until(b'\n', &mut Vec::new())?; // drops the partial first line
        reader.read_to_end(&mut bytes)?;
    } else {
        file.read_to_end(&mut bytes)?;
    }
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

fn log_files(dir: &Path) -> Vec<(String, PathBuf)> {
    let entries = std::fs::read_dir(dir).into_iter().flatten().flatten();
    let files = entries.map(|e| (e.file_name().to_string_lossy().into_owned(), e.path()));
    let mut files: Vec<_> = files.filter(|(name, path)| name.contains(".log") && path.is_file()).collect();
    files.sort();
    files
}

/// The diagnostics `.zip`.
pub fn bundle(store: &Store, python: Value, log_dir: &Path, offline: bool) -> Result<Vec<u8>> {
    let (secrets, users) = (secrets(store, log_dir), user_names());
    let clean = |text: &str| sanitize(text, &secrets, &users);
    let logs = log_files(log_dir);
    let mut env = environment(store, python);
    env["offline"] = json!(offline);
    env["logs"] = logs.iter().map(|l| json!(l.0)).collect();
    let mut files = vec![("environment.json".to_string(), clean(&format!("{env:#}")))];
    for (name, path) in logs {
        files.push(match tail(&path) {
            Ok(text) => (format!("logs/{name}"), clean(&text)),
            Err(e) => (format!("logs/{name}.unavailable.txt"), format!("{:?}", e.kind())),
        });
    }
    files.push(("README.txt".into(), README.into()));

    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let write = |zip: &mut zip::ZipWriter<Cursor<Vec<u8>>>| -> io::Result<()> {
        for (name, text) in &files {
            zip.start_file(name.as_str(), SimpleFileOptions::default())?;
            zip.write_all(text.as_bytes())?;
        }
        Ok(())
    };
    let done = write(&mut zip).and_then(|()| Ok(zip.finish()?));
    done.map(Cursor::into_inner).map_err(|e| Error::Internal(e.to_string()))
}
