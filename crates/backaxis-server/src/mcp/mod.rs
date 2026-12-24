//! MCP server: the engine as tools for AI assistants.

pub mod settings;

use std::sync::{Mutex, PoisonError};

use serde_json::{json, Value};

#[derive(Default)]
struct Calls {
    calls: u64,
    errors: u64,
    last_tool: Option<String>,
    last_at: Option<f64>,
    last_error: Option<String>,
}

/// What the MCP clients did, as shown in the settings.
#[derive(Default)]
pub struct Activity(Mutex<Calls>);

impl Activity {
    pub fn to_json(&self) -> Value {
        let a = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        json!({
            "calls": a.calls,
            "errors": a.errors,
            "last_tool": a.last_tool,
            "last_at": a.last_at,
            "last_error": a.last_error,
        })
    }
}
