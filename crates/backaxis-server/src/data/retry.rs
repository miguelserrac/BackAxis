//! Provider resilience: retries with exponential backoff and jitter, and offline detection.
//!
//! Transient failures (rate limits, timeouts, 5xx, dropped connections) are retried with full
//! jitter so several windows or symbols never retry in lockstep. Permanent ones (unknown ticker,
//! regional restriction) fail at once. When there is no connection every download is skipped for a
//! while and the local data is served, so the interface never waits on timeouts.

use std::fmt;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

/// Time during which downloads are skipped after a connectivity failure.
pub const OFFLINE_HOLD: Duration = Duration::from_secs(45);

const TRANSIENT_HINTS: [&str; 24] = [
    "429",
    "too many requests",
    "rate limit",
    "ratelimit",
    "rate-limit",
    "timed out",
    "timeout",
    "temporarily",
    "temporary",
    "try again",
    "service unavailable",
    "bad gateway",
    "gateway time",
    "502",
    "503",
    "504",
    "connection reset",
    "connection aborted",
    "remote end closed",
    "remotedisconnected",
    "incomplete read",
    "ddos",
    "yfratelimiterror",
    "connectionerror",
];

const OFFLINE_HINTS: [&str; 14] = [
    "name or service not known",
    "nodename nor servname",
    "getaddrinfo failed",
    "failed to resolve",
    "temporary failure in name resolution",
    "no address associated",
    "network is unreachable",
    "no route to host",
    "connection refused",
    "could not resolve host",
    "failed to establish a new connection",
    "nameresolutionerror",
    "max retries exceeded",
    "offline",
];

/// Regional restrictions and unknown symbols: retrying the same source never helps.
const PERMANENT_HINTS: [&str; 11] = [
    " 451",
    "451 ",
    "restricted location",
    "not available in your",
    "unavailable for legal reasons",
    "badsymbol",
    "does not have market symbol",
    "not found",
    "delisted",
    "no data found",
    "invalid symbol",
];

/// Failures of an exchange that are transient whatever their message says.
const TRANSIENT_CLASSES: [&str; 7] = [
    "NetworkError",
    "RequestTimeout",
    "DDoSProtection",
    "RateLimitExceeded",
    "ExchangeNotAvailable",
    "OnMaintenance",
    "Timeout",
];

/// A failed request to a provider. `class` is a short name of the kind of failure, shown to the
/// user next to the message.
#[derive(Debug, Clone, PartialEq)]
pub struct Failure {
    pub class: &'static str,
    pub msg: String,
    /// The provider could not be reached at all.
    pub unreachable: bool,
}

impl Failure {
    pub fn new(class: &'static str, msg: impl Into<String>) -> Self {
        Failure { class, msg: msg.into(), unreachable: false }
    }

    fn mentions(&self, hints: &[&str]) -> bool {
        let text = format!(" {} {} ", self.class, self.msg).to_lowercase();
        hints.iter().any(|h| text.contains(h))
    }

    pub fn is_offline(&self) -> bool {
        self.unreachable || self.mentions(&OFFLINE_HINTS)
    }

    pub fn is_transient(&self) -> bool {
        self.is_offline()
            || (!self.mentions(&PERMANENT_HINTS)
                && (TRANSIENT_CLASSES.contains(&self.class) || self.mentions(&TRANSIENT_HINTS)))
    }
}

impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.msg)
    }
}

#[derive(Default)]
struct Hold {
    until: Option<Instant>,
    reason: String,
}

/// Offline circuit breaker shared by every provider.
pub struct NetworkState {
    hold: Duration,
    state: Mutex<Hold>,
}

impl Default for NetworkState {
    fn default() -> Self {
        NetworkState { hold: OFFLINE_HOLD, state: Mutex::default() }
    }
}

impl NetworkState {
    fn lock(&self) -> MutexGuard<'_, Hold> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn mark_offline(&self, reason: &str) {
        let reason: String = reason.chars().take(200).collect();
        log::warn!("Network unavailable, serving local data for {} s: {reason}", self.hold.as_secs());
        *self.lock() = Hold { until: Some(Instant::now() + self.hold), reason };
    }

    pub fn mark_online(&self) {
        *self.lock() = Hold::default();
    }

    pub fn is_offline(&self) -> bool {
        self.lock().until.is_some_and(|t| Instant::now() < t)
    }

    pub fn reason(&self) -> String {
        self.lock().reason.clone()
    }
}

/// Uniform in `[0, min(cap, base * 2^attempt)]`; `unit` is a random number in `[0, 1)`.
pub fn backoff_delay(attempt: u32, base: Duration, cap: Duration, unit: f64) -> Duration {
    cap.min(base.saturating_mul(1 << attempt.min(16))).mul_f64(unit)
}

fn random_unit() -> f64 {
    use std::hash::{BuildHasher, Hasher};
    let bits = std::collections::hash_map::RandomState::new().build_hasher().finish();
    (bits >> 11) as f64 / (1u64 << 53) as f64
}

/// Retry policy. `sleep` can be replaced in tests.
#[derive(Clone)]
pub struct Retry {
    pub attempts: u32,
    pub base: Duration,
    pub cap: Duration,
    pub sleep: Arc<dyn Fn(Duration) + Send + Sync>,
    pub network: Arc<NetworkState>,
}

impl Default for Retry {
    fn default() -> Self {
        Retry {
            attempts: 4,
            base: Duration::from_millis(800),
            cap: Duration::from_secs(8),
            sleep: Arc::new(std::thread::sleep),
            network: Arc::default(),
        }
    }
}

impl Retry {
    /// Calls `f` and retries transient failures. Without a connection it retries once at most.
    pub fn run<T>(&self, mut f: impl FnMut() -> Result<T, Failure>) -> Result<T, Failure> {
        if self.network.is_offline() {
            let reason = self.network.reason();
            let msg = if reason.is_empty() { "offline".into() } else { reason };
            return Err(Failure { class: "OfflineError", msg, unreachable: true });
        }
        let mut attempt = 0;
        loop {
            let failure = match f() {
                Ok(v) => {
                    self.network.mark_online();
                    return Ok(v);
                }
                Err(e) => e,
            };
            let offline = failure.is_offline();
            if !failure.is_transient() || attempt + 1 >= self.attempts || (offline && attempt >= 1) {
                if offline {
                    self.network.mark_offline(&format!("{}: {failure}", failure.class));
                }
                return Err(failure);
            }
            let delay = backoff_delay(attempt, self.base, self.cap, random_unit());
            attempt += 1;
            log::info!("Transient provider error ({}), retry {attempt} in {:.2} s", failure.class, delay.as_secs_f64());
            (self.sleep)(delay);
        }
    }
}
