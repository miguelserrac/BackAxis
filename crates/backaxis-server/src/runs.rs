//! Recent backtest results in memory.
//!
//! Other windows fetch a run by its reference, and MCP clients read the trades of a previous run,
//! so a run started by an MCP client can be shown in the application and vice versa.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use serde_json::Value;

/// Results kept. They are full payloads, so the number is small.
pub const KEEP: usize = 8;

#[derive(Default)]
pub struct RunStore(Mutex<VecDeque<(String, Arc<Value>)>>);

impl RunStore {
    fn lock(&self) -> MutexGuard<'_, VecDeque<(String, Arc<Value>)>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Stores a result with its new reference in `run_ref`.
    pub fn add(&self, mut result: Value) -> (String, Arc<Value>) {
        let id = crate::random_hex();
        result["run_ref"] = Value::from(id.as_str());
        let result = Arc::new(result);
        let mut runs = self.lock();
        runs.push_back((id.clone(), result.clone()));
        if runs.len() > KEEP {
            runs.pop_front();
        }
        (id, result)
    }

    pub fn get(&self, id: &str) -> Option<Arc<Value>> {
        self.lock().iter().find(|r| r.0 == id).map(|r| r.1.clone())
    }

    pub fn latest(&self) -> Option<Arc<Value>> {
        self.lock().back().map(|r| r.1.clone())
    }

    /// References, newest first.
    pub fn ids(&self) -> Vec<String> {
        self.lock().iter().rev().map(|r| r.0.clone()).collect()
    }
}
