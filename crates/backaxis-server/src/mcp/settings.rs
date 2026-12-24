//! Settings of the MCP server (`mcp.json`, next to the database).
//!
//! The desktop shell reads the port from this file before it starts the engine. The rest applies
//! at once, without a restart.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};

use backaxis_engine::schemas::{optional, Request};
use backaxis_engine::validate::{between, field, string, Model, Ty};
use backaxis_engine::{Error, Result};
use base64::prelude::{Engine as _, BASE64_URL_SAFE_NO_PAD};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

pub const SETTINGS_FILE: &str = "mcp.json";
pub const DEFAULT_PORT: u16 = 8765;

fn port() -> Ty {
    Ty::Int(between(1024.0, 65535.0))
}

const SYNC_TARGETS: Ty = Ty::Literal(&["main", "focused"]);

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct McpSettings {
    pub enabled: bool,
    pub port: u16,
    pub require_token: bool,
    pub token: String,
    /// Shows the runs of MCP clients in the open windows.
    pub live_sync: bool,
    pub sync_target: String,
}

impl Request for McpSettings {
    fn model() -> Model {
        let fields = vec![
            field("enabled", Ty::Bool, json!(false)),
            field("port", port(), json!(DEFAULT_PORT)),
            field("require_token", Ty::Bool, json!(false)),
            field("token", string(), json!("")),
            field("live_sync", Ty::Bool, json!(true)),
            field("sync_target", SYNC_TARGETS, json!("main")),
        ];
        Model { name: "McpSettings", fields, after: None }
    }
}

impl Default for McpSettings {
    fn default() -> Self {
        McpSettings {
            enabled: false,
            port: DEFAULT_PORT,
            require_token: false,
            token: String::new(),
            live_sync: true,
            sync_target: "main".into(),
        }
    }
}

/// The fields that the application may change. Only the engine creates tokens.
#[derive(Debug, Default, Deserialize)]
pub struct McpSettingsUpdate {
    pub enabled: Option<bool>,
    pub port: Option<u16>,
    pub require_token: Option<bool>,
    pub live_sync: Option<bool>,
    pub sync_target: Option<String>,
}

impl Request for McpSettingsUpdate {
    fn model() -> Model {
        let fields = vec![
            optional("enabled", Ty::Bool),
            optional("port", port()),
            optional("require_token", Ty::Bool),
            optional("live_sync", Ty::Bool),
            optional("sync_target", SYNC_TARGETS),
        ];
        Model { name: "McpSettingsUpdate", fields, after: None }
    }
}

fn new_token() -> String {
    BASE64_URL_SAFE_NO_PAD.encode(crate::random::<24>())
}

/// Compares without revealing how many characters match.
fn same(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0, |acc, (x, y)| acc | (x ^ y)) == 0
}

pub struct McpSettingsStore {
    path: PathBuf,
    value: Mutex<McpSettings>,
}

impl McpSettingsStore {
    /// Reads the file. A missing or invalid one gives the defaults.
    pub fn open(path: impl Into<PathBuf>) -> Self {
        let path = path.into();
        let raw = fs::read_to_string(&path).ok().and_then(|t| serde_json::from_str::<Value>(&t).ok());
        let value = raw.filter(Value::is_object).and_then(|v| McpSettings::parse(&v).ok()).unwrap_or_default();
        McpSettingsStore { path, value: Mutex::new(value) }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    fn lock(&self) -> MutexGuard<'_, McpSettings> {
        self.value.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn write(&self, value: &McpSettings) -> Result<()> {
        let save = || -> io::Result<()> {
            if let Some(dir) = self.path.parent() {
                fs::create_dir_all(dir)?;
            }
            let temporary = self.path.with_extension("json.tmp");
            fs::write(&temporary, serde_json::to_string_pretty(value)?)?;
            fs::rename(&temporary, &self.path)
        };
        save().map_err(|e| Error::Internal(format!("Could not save {}: {e}", self.path.display())))
    }

    pub fn get(&self) -> McpSettings {
        self.lock().clone()
    }

    pub fn update(&self, patch: McpSettingsUpdate) -> Result<McpSettings> {
        let mut current = self.lock();
        let old = current.clone();
        let mut value = McpSettings {
            enabled: patch.enabled.unwrap_or(old.enabled),
            port: patch.port.unwrap_or(old.port),
            require_token: patch.require_token.unwrap_or(old.require_token),
            token: old.token,
            live_sync: patch.live_sync.unwrap_or(old.live_sync),
            sync_target: patch.sync_target.unwrap_or(old.sync_target),
        };
        if value.require_token && value.token.is_empty() {
            value.token = new_token();
        }
        self.write(&value)?;
        *current = value.clone();
        Ok(value)
    }

    pub fn regenerate_token(&self) -> Result<McpSettings> {
        let mut current = self.lock();
        let value = McpSettings { token: new_token(), ..current.clone() };
        self.write(&value)?;
        *current = value.clone();
        Ok(value)
    }

    /// Whether a client may enter: no token is needed, or it presented the right one.
    pub fn check_token(&self, presented: Option<&str>) -> bool {
        let value = self.lock();
        !value.require_token || (!value.token.is_empty() && presented.is_some_and(|t| same(t, &value.token)))
    }
}
