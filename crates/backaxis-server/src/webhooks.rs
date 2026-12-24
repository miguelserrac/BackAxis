//! Optional Discord and Telegram notifications.
//!
//! The settings live in the local database. Automatic deliveries run on their own thread with a
//! short timeout, so a slow service never blocks the engine. The address, the token and the chat
//! are redacted from logs and diagnostics, and error messages never contain them.

use std::sync::OnceLock;
use std::time::Duration;

use reqwest::{blocking::Client, Url};
use serde_json::{json, Map, Value};

use crate::data::http::{self, chain};
use crate::diagnostics;

const TIMEOUT: Duration = Duration::from_secs(5);
const DISCORD_HOSTS: [&str; 4] = ["discord.com", "discordapp.com", "ptb.discord.com", "canary.discord.com"];
const TELEGRAM_API: &str = "https://api.telegram.org";
/// Settings that must never leave the database.
pub const SECRET_KEYS: [&str; 3] = ["webhook_discord_url", "webhook_telegram_token", "webhook_telegram_chat_id"];
const MAX_CHARS: usize = 1900;

type Settings = Map<String, Value>;

/// Sends a JSON payload to an address. The error is shown to the user.
pub trait Post: Send + Sync {
    fn post(&self, url: &str, payload: &Value) -> Result<(), String>;
}

/// The real network.
pub struct Net;

impl Post for Net {
    fn post(&self, url: &str, payload: &Value) -> Result<(), String> {
        static CLIENT: OnceLock<Option<Client>> = OnceLock::new();
        let client = CLIENT.get_or_init(|| http::builder().user_agent("BackAxis").timeout(TIMEOUT).build().ok());
        let client = client.as_ref().ok_or("network error")?;
        let request = client.post(url).header("Content-Type", "application/json").body(payload.to_string());
        let response = request.send().map_err(|e| {
            log::debug!("Webhook request failed: {}", chain(e.without_url()));
            // Only the kind of failure: the details could repeat the address.
            "network error".to_string()
        });
        match response?.status() {
            s if s.is_success() => Ok(()),
            s => Err(format!("HTTP {}", s.as_u16())),
        }
    }
}

fn text(settings: &Settings, key: &str) -> String {
    match settings.get(key) {
        Some(Value::String(s)) => s.trim().to_string(),
        Some(Value::Number(n)) => n.to_string(),
        _ => String::new(),
    }
}

/// Redacts the configured secrets from every log line from now on.
pub fn register_secrets(settings: &Settings) {
    for key in SECRET_KEYS {
        diagnostics::register_secret(&text(settings, key));
    }
}

pub fn check_discord_url(url: &str) -> Result<&str, String> {
    let url = url.trim();
    let valid = Url::parse(url).is_ok_and(|u| {
        u.scheme() == "https"
            && u.host_str().is_some_and(|h| DISCORD_HOSTS.contains(&h))
            && u.path().starts_with("/api/webhooks/")
    });
    valid.then_some(url).ok_or_else(|| "Discord webhook URL must be https://discord.com/api/webhooks/…".to_string())
}

fn cut(s: &str) -> String {
    s.chars().take(MAX_CHARS).collect()
}

fn send_discord(net: &dyn Post, settings: &Settings, title: &str, body: &str) -> Result<(), String> {
    let url = text(settings, "webhook_discord_url");
    let payload = json!({"content": cut(&format!("**{title}**\n{body}")), "username": "BackAxis"});
    net.post(check_discord_url(&url)?, &payload)
}

fn send_telegram(net: &dyn Post, settings: &Settings, title: &str, body: &str) -> Result<(), String> {
    let (token, chat) = (text(settings, "webhook_telegram_token"), text(settings, "webhook_telegram_chat_id"));
    if token.is_empty() || chat.is_empty() || token.contains('/') {
        return Err("Telegram needs a bot token and a chat id".into());
    }
    let message = cut(format!("{title}\n{body}").trim());
    let payload = json!({"chat_id": chat, "text": message, "disable_web_page_preview": true});
    net.post(&format!("{TELEGRAM_API}/bot{token}/sendMessage"), &payload)
}

/// Whether each channel is configured.
pub fn channels(settings: &Settings) -> [(&'static str, bool); 2] {
    let set = |key: &str| !text(settings, key).is_empty();
    [
        ("discord", set("webhook_discord_url")),
        ("telegram", set("webhook_telegram_token") && set("webhook_telegram_chat_id")),
    ]
}

/// Sends a message to the configured channels (all, or `only` one) and returns `ok` or the error
/// of each.
pub fn deliver(net: &dyn Post, settings: &Settings, title: &str, body: &str, only: Option<&str>) -> Settings {
    let chosen = channels(settings).into_iter().filter(|(name, set)| *set && only.is_none_or(|o| o == *name));
    let results = chosen.map(|(name, _)| {
        let send = if name == "discord" { send_discord } else { send_telegram };
        let result = send(net, settings, title, body);
        match &result {
            Ok(()) => log::info!("Webhook {name} delivered"),
            Err(e) => log::warn!("Webhook {name} failed: {e}"),
        }
        (name.to_string(), json!(result.err().unwrap_or_else(|| "ok".into())))
    });
    results.collect()
}

pub fn event_enabled(settings: &Settings, event: &str) -> bool {
    let on = |v: &Value| v.as_bool().unwrap_or(!v.is_null());
    settings.get("webhook_enabled").is_some_and(on)
        && (event == "test" || settings.get("notify_events").and_then(|e| e.get(event)).is_none_or(on))
}

/// Delivers an event in the background. Returns whether something was queued.
pub fn dispatch(settings: &Settings, event: &str, title: &str, body: &str) -> bool {
    if !event_enabled(settings, event) || !channels(settings).iter().any(|c| c.1) {
        return false;
    }
    let (settings, title, body) = (settings.clone(), title.to_string(), body.to_string());
    let job = move || {
        deliver(&Net, &settings, &title, &body, None);
    };
    std::thread::Builder::new().name("webhook".into()).spawn(job).is_ok()
}
