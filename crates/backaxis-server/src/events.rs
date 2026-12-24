//! Server-sent events for the windows of the application.
//!
//! The engine publishes small JSON events ("an MCP client finished a backtest, this is its run
//! id"). Heavy payloads never travel here: the window fetches the run by its reference.

use std::sync::Arc;
use std::time::Duration;

use axum::body::{Body, Bytes};
use futures_util::stream;
use serde_json::Value;
use tokio::sync::broadcast::{self, error::RecvError};

/// Events kept for a slow window before the oldest are dropped.
const QUEUE: usize = 64;
/// Interval of the comments that keep an idle stream open.
const KEEP_ALIVE: Duration = Duration::from_secs(15);

pub struct EventHub(broadcast::Sender<Arc<str>>);

impl Default for EventHub {
    fn default() -> Self {
        EventHub(broadcast::channel(QUEUE).0)
    }
}

impl EventHub {
    /// Open windows listening to events.
    pub fn listeners(&self) -> usize {
        self.0.receiver_count()
    }

    pub fn publish(&self, event: &str, data: &Value) {
        // Fails only when nobody listens.
        let _ = self.0.send(format!("event: {event}\ndata: {data}\n\n").into());
    }

    /// Body of an event stream. It ends when the client disconnects.
    pub fn stream(&self) -> Body {
        let frames = stream::unfold((self.0.subscribe(), true), |(mut events, first)| async move {
            if first {
                return Some((": connected\n\n".into(), (events, false)));
            }
            loop {
                let frame: Bytes = match tokio::time::timeout(KEEP_ALIVE, events.recv()).await {
                    Ok(Ok(event)) => event.as_bytes().to_vec().into(),
                    Ok(Err(RecvError::Lagged(_))) => continue,
                    Ok(Err(RecvError::Closed)) => return None,
                    Err(_) => ": keep-alive\n\n".into(),
                };
                return Some((frame, (events, false)));
            }
        });
        Body::from_stream(futures_util::StreamExt::map(frames, Ok::<Bytes, std::convert::Infallible>))
    }
}
