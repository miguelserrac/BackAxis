//! MCP server: the engine as tools for AI assistants.
//!
//! The same tools are served over HTTP at `/mcp`, inside the local API, and over standard input
//! and output by the console executable.

mod http;
mod server;
pub mod service;
pub mod settings;
mod summary;
mod tools;

pub use http::Gate;
pub use server::serve_stdio;

use std::sync::{Mutex, PoisonError};
use std::time::{SystemTime, UNIX_EPOCH};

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
    /// Notes a finished call and returns how many there were.
    fn record(&self, tool: &str, error: Option<&str>) -> u64 {
        let mut a = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        a.calls += 1;
        a.last_tool = Some(tool.to_string());
        a.last_at = SystemTime::now().duration_since(UNIX_EPOCH).ok().map(|t| t.as_secs_f64());
        if let Some(error) = error {
            a.errors += 1;
            a.last_error = Some(error.chars().take(300).collect());
        }
        a.calls
    }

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
