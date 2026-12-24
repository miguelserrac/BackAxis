//! Execution log of a request, shown in the console of the interface, plus structured facts
//! about the run (offline data, sources...). Shared by the threads of the run.

use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Instant;

use serde_json::{json, Map, Value};

use crate::num::py_round;

#[derive(Default)]
struct Inner {
    entries: Vec<Value>,
    sources: Map<String, Value>,
    downloaded: Vec<String>,
    offline: bool,
    fetch_failed: bool,
}

pub struct RunLog {
    t0: Instant,
    inner: Mutex<Inner>,
}

impl Default for RunLog {
    fn default() -> Self {
        RunLog { t0: Instant::now(), inner: Mutex::default() }
    }
}

impl RunLog {
    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn add(&self, level: &str, msg: String) {
        match level {
            "warn" => log::warn!("{msg}"),
            "error" => log::error!("{msg}"),
            _ => log::info!("{msg}"),
        }
        let t = py_round(self.t0.elapsed().as_secs_f64() * 1000.0, 1);
        self.lock().entries.push(json!({"t": t, "level": level, "msg": msg}));
    }

    pub fn info(&self, msg: impl Into<String>) {
        self.add("info", msg.into());
    }

    pub fn warn(&self, msg: impl Into<String>) {
        self.add("warn", msg.into());
    }

    pub fn error(&self, msg: impl Into<String>) {
        self.add("error", msg.into());
    }

    pub fn success(&self, msg: impl Into<String>) {
        self.add("success", msg.into());
    }

    pub fn entries(&self) -> Value {
        Value::Array(self.lock().entries.clone())
    }

    pub fn add_source(&self, symbol: &str, source: &str) {
        self.lock().sources.insert(symbol.into(), json!(source));
    }

    pub fn mark_offline(&self) {
        self.lock().offline = true;
    }

    pub fn is_offline(&self) -> bool {
        self.lock().offline
    }

    pub fn mark_fetch_failed(&self) {
        self.lock().fetch_failed = true;
    }

    pub fn add_download(&self, symbol: &str) {
        let mut inner = self.lock();
        if !inner.downloaded.iter().any(|s| s == symbol) {
            inner.downloaded.push(symbol.into());
        }
    }

    pub fn was_downloaded(&self, symbol: &str) -> bool {
        self.lock().downloaded.iter().any(|s| s == symbol)
    }

    pub fn data_status(&self, adjustment: Option<&str>) -> Value {
        let inner = self.lock();
        json!({
            "offline": inner.offline,
            "fetch_failed": inner.fetch_failed,
            "sources": inner.sources,
            "adjustment": adjustment,
        })
    }
}
