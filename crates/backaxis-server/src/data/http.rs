//! Blocking HTTP client shared by the providers.

use std::error::Error as _;
use std::sync::OnceLock;
use std::time::Duration;

use reqwest::blocking::{Client, ClientBuilder};
use reqwest::Url;

use super::retry::Failure;

/// Data providers answer browsers; some of them reject clients that do not look like one.
const USER_AGENT: &str =
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/133.0.0.0 Safari/537.36";

pub type Query = Vec<(&'static str, String)>;

#[derive(Debug, Clone, PartialEq)]
pub struct Response {
    pub status: u16,
    pub reason: String,
    pub body: String,
}

/// Transport of the providers. Any HTTP status is a response; only failures to get one are errors.
pub trait Http: Send + Sync {
    fn get(&self, url: &str, query: &Query, timeout: Duration) -> Result<Response, Failure>;
}

/// Client builder with the TLS provider in place.
pub(crate) fn builder() -> ClientBuilder {
    // Ring is what the updater of the desktop shell uses too, and it builds without a C toolchain
    // on Windows. An error means that another part of the process installed a provider already.
    #[allow(deprecated)]
    let _ = rustls::crypto::ring::default_provider().install_default();
    Client::builder()
}

/// The real network. The client is created on first use, outside any async runtime.
#[derive(Default)]
pub struct Net(OnceLock<Client>);

impl Net {
    fn client(&self) -> Result<&Client, Failure> {
        if let Some(c) = self.0.get() {
            return Ok(c);
        }
        let client = builder().user_agent(USER_AGENT).cookie_store(true).build().map_err(failure)?;
        Ok(self.0.get_or_init(|| client))
    }
}

/// Message of an error and its causes.
pub(crate) fn chain(e: reqwest::Error) -> String {
    let mut msg = e.to_string();
    let mut cause = e.source();
    while let Some(c) = cause {
        let text = c.to_string();
        if !msg.contains(&text) {
            msg = format!("{msg}: {text}");
        }
        cause = c.source();
    }
    msg
}

/// Error without the address of the request.
fn failure(e: reqwest::Error) -> Failure {
    let (class, unreachable) = match (e.is_timeout(), e.is_connect()) {
        (_, true) => ("ConnectionError", true),
        (true, false) => ("Timeout", false),
        _ => ("ConnectionError", false),
    };
    Failure { class, msg: chain(e.without_url()), unreachable }
}

impl Http for Net {
    fn get(&self, url: &str, query: &Query, timeout: Duration) -> Result<Response, Failure> {
        let mut url = Url::parse(url).map_err(|e| Failure::new("InvalidURL", e.to_string()))?;
        if !query.is_empty() {
            url.query_pairs_mut().extend_pairs(query);
        }
        let r = self.client()?.get(url).timeout(timeout).send().map_err(failure)?;
        let status = r.status();
        Ok(Response {
            status: status.as_u16(),
            reason: status.canonical_reason().unwrap_or("").into(),
            body: r.text().map_err(failure)?,
        })
    }
}
