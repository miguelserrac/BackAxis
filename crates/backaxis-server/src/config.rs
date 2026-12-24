//! Data directory and default settings.

use std::path::PathBuf;
use std::sync::LazyLock;

use serde_json::{json, Map, Value};

pub const APP_NAME: &str = "BackAxis";
pub const CACHE_DB_NAME: &str = "backaxis_cache.db";

/// Data directory when none is given: `BACKAXIS_DATA_DIR` or the usual place of each system.
pub fn default_data_dir() -> PathBuf {
    let var = |k: &str| std::env::var_os(k).filter(|v| !v.is_empty()).map(PathBuf::from);
    if let Some(dir) = var("BACKAXIS_DATA_DIR") {
        return dir;
    }
    let home = std::env::home_dir().unwrap_or_default();
    let base = if cfg!(windows) {
        var("LOCALAPPDATA").unwrap_or_else(|| home.join("AppData").join("Local"))
    } else if cfg!(target_os = "macos") {
        home.join("Library").join("Application Support")
    } else {
        var("XDG_DATA_HOME").unwrap_or_else(|| home.join(".local").join("share"))
    };
    base.join(APP_NAME)
}

/// Settings of a new installation. Only these keys can be stored.
pub static DEFAULT_SETTINGS: LazyLock<Map<String, Value>> = LazyLock::new(|| {
    let v = json!({
        "initial_capital": 10_000.0,
        "commission_pct": 0.10,
        "slippage_pct": 0.05,
        "position_size_pct": 100.0,
        "crypto_exchange": "binance",
        // Backup exchanges tried in order when the preferred one fails for a pair.
        "crypto_fallback_exchanges": ["kraken", "coinbase", "okx", "kucoin", "bybit"],
        "theme": "light",
        // Per-event switches (desktop notifications and webhooks) and webhook channels.
        "notify_events": {"jobs": true, "breakers": true, "engine": true, "scanner": true},
        "notify_desktop": true,
        "webhook_enabled": false,
        "webhook_discord_url": "",
        "webhook_telegram_token": "",
        "webhook_telegram_chat_id": "",
    });
    match v {
        Value::Object(m) => m,
        _ => Map::new(),
    }
});
