//! The `/mcp` endpoint of the local API.
//!
//! It is hidden while MCP is disabled, answers only programs of this computer and may ask for a
//! token. Requests with the name of another host or from another web page are refused, so that a
//! page open in the browser cannot reach it.

use std::net::SocketAddr;
use std::sync::Arc;

use axum::body::{Body, Bytes};
use axum::extract::{ConnectInfo, Request};
use axum::http::{header, HeaderMap, HeaderValue, Method, StatusCode};
use axum::response::Response;
use rmcp::model::ProtocolVersion;
use rmcp::transport::streamable_http_server::session::never::NeverSessionManager;
use rmcp::transport::{StreamableHttpServerConfig, StreamableHttpService};
use serde_json::{json, Value};

use super::server::Handler;
use super::service::McpService;
use super::settings::McpSettingsStore;
use crate::api::{json_response, respond};

const VERSION_HEADER: &str = "mcp-protocol-version";
const HOSTS: [&str; 3] = ["127.0.0.1", "localhost", "[::1]"];

const PARSE_ERROR: i64 = -32700;
const INVALID_REQUEST: i64 = -32600;
const INVALID_PARAMS: i64 = -32602;

pub struct Gate {
    settings: Arc<McpSettingsStore>,
    server: StreamableHttpService<Handler, NeverSessionManager>,
}

impl Gate {
    pub fn new(service: Arc<McpService>, settings: Arc<McpSettingsStore>) -> Self {
        // Each request stands alone and gets a JSON answer. The gate checks the host and origin.
        let config = StreamableHttpServerConfig::default()
            .with_legacy_session_mode(false)
            .with_json_response(true)
            .disable_allowed_hosts();
        let handler = Handler(service);
        Gate { settings, server: StreamableHttpService::new(move || Ok(handler.clone()), Arc::default(), config) }
    }

    pub async fn handle(&self, request: Request) -> Response {
        match self.check(request).await {
            Ok(request) => self.server.handle(request).await.map(Body::new),
            Err(refusal) => *refusal,
        }
    }

    /// Request for the SDK, or the answer when it does not get that far.
    async fn check(&self, request: Request) -> Result<Request, Box<Response>> {
        self.authorize(&request)?;
        let (mut parts, body) = request.into_parts();
        let headers = &mut parts.headers;
        let post = parts.method == Method::POST;
        if post && !text(headers, header::CONTENT_TYPE).to_ascii_lowercase().starts_with("application/json") {
            return Err(plain(StatusCode::BAD_REQUEST, "Invalid Content-Type header"));
        }
        if !HOSTS.contains(&without_port(&text(headers, header::HOST).to_ascii_lowercase())) {
            return Err(plain(StatusCode::MISDIRECTED_REQUEST, "Invalid Host header"));
        }
        let origin = text(headers, header::ORIGIN).to_ascii_lowercase();
        if !origin.is_empty() && !is_local(&origin) {
            return Err(plain(StatusCode::FORBIDDEN, "Invalid Origin header"));
        }
        if !post {
            let mut answer =
                refusal(StatusCode::METHOD_NOT_ALLOWED, INVALID_REQUEST, "Method Not Allowed", &Value::Null);
            answer.headers_mut().insert(header::ALLOW, HeaderValue::from_static("POST"));
            return Err(answer);
        }
        if !accepts_json(&text(headers, header::ACCEPT)) {
            let msg = "Not Acceptable: Client must accept application/json";
            return Err(refusal(StatusCode::NOT_ACCEPTABLE, INVALID_REQUEST, msg, &Value::Null));
        }
        let Ok(body) = axum::body::to_bytes(body, usize::MAX).await else {
            return Err(plain(StatusCode::BAD_REQUEST, ""));
        };
        let Ok(mut message) = serde_json::from_slice::<Value>(&body) else {
            return Err(refusal(StatusCode::BAD_REQUEST, PARSE_ERROR, "Parse error", &Value::Null));
        };
        let id = Some(&message["id"]).filter(|id| id.is_string() || id.is_i64()).cloned();
        if !is_message(&message) {
            let msg = "Body must be a single JSON-RPC message";
            return Err(refusal(StatusCode::BAD_REQUEST, INVALID_REQUEST, msg, &id.unwrap_or_default()));
        }
        let version = text(headers, VERSION_HEADER);
        if !version.is_empty() && !ProtocolVersion::KNOWN_VERSIONS.iter().any(|v| v.as_str() == version) {
            let msg = "params._meta must be an object carrying the required \
                       'io.modelcontextprotocol/protocolVersion' and \
                       'io.modelcontextprotocol/clientCapabilities' envelope keys";
            return Err(refusal(StatusCode::BAD_REQUEST, INVALID_PARAMS, msg, &id.unwrap_or_default()));
        }
        if id.is_none() || message.get("method").is_none() {
            // Notifications and answers need nothing from a server without sessions.
            let accepted = [("content-type", "application/json")];
            return Err(Box::new(respond(StatusCode::ACCEPTED, &accepted, Body::empty())));
        }
        if message["method"] == "initialize" {
            // The version is negotiated from the message.
            headers.remove(VERSION_HEADER);
        }
        if let Some(params) = message["params"].as_object_mut().filter(|p| p.get("arguments") == Some(&Value::Null)) {
            params.shift_remove("arguments");
        }
        // The SDK wants a client that also reads event streams, but it never sends one here.
        headers.insert(header::ACCEPT, HeaderValue::from_static("application/json, text/event-stream"));
        headers.remove(header::CONTENT_LENGTH);
        Ok(Request::from_parts(parts, Body::from(message.to_string())))
    }

    fn authorize(&self, request: &Request) -> Result<(), Box<Response>> {
        let refuse = |status, detail: &str| Err(Box::new(json_response(status, &json!({"detail": detail}))));
        let settings = self.settings.get();
        if !settings.enabled {
            let detail = "The MCP server is disabled. Enable it in BackAxis > Settings > MCP Server.";
            return refuse(StatusCode::NOT_FOUND, detail);
        }
        let client = request.extensions().get::<ConnectInfo<SocketAddr>>();
        if !client.is_some_and(|c| c.0.ip().is_loopback()) {
            return refuse(StatusCode::FORBIDDEN, "The MCP server only accepts connections from this computer.");
        }
        if settings.require_token {
            let sent = text(request.headers(), header::AUTHORIZATION);
            let (scheme, token) = sent.split_once(' ').unwrap_or((&sent, ""));
            if !scheme.eq_ignore_ascii_case("bearer") || !self.settings.check_token(Some(token.trim())) {
                let headers =
                    [("content-type", "application/json"), ("www-authenticate", r#"Bearer realm="backaxis""#)];
                let body = json!({"detail": "Missing or invalid bearer token."});
                return Err(Box::new(respond(StatusCode::UNAUTHORIZED, &headers, Bytes::from(body.to_string()))));
            }
        }
        Ok(())
    }
}

fn text(headers: &HeaderMap, name: impl header::AsHeaderName) -> String {
    headers.get(name).map(|v| String::from_utf8_lossy(v.as_bytes()).into_owned()).unwrap_or_default()
}

fn plain(status: StatusCode, body: &'static str) -> Box<Response> {
    Box::new(respond(status, &[], body))
}

fn refusal(status: StatusCode, code: i64, message: &str, id: &Value) -> Box<Response> {
    let body = json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}});
    Box::new(json_response(status, &body))
}

fn without_port(host: &str) -> &str {
    match host.rsplit_once(':') {
        Some((name, port)) if !port.is_empty() && port.bytes().all(|b| b.is_ascii_digit()) => name,
        _ => host,
    }
}

/// Whether an origin is a page served by this computer, on any port.
fn is_local(origin: &str) -> bool {
    let host = without_port(origin);
    host != origin && host.strip_prefix("http://").is_some_and(|h| HOSTS.contains(&h))
}

fn accepts_json(accept: &str) -> bool {
    let mut types = accept.split(',').map(|t| t.split(';').next().unwrap_or("").trim().to_ascii_lowercase());
    types.any(|t| ["application/json", "application/*", "*/*"].contains(&t.as_str()))
}

/// Whether a value is one JSON-RPC message: a request, a notification or an answer.
fn is_message(v: &Value) -> bool {
    let valid_id = |id: &Value| id.is_string() || id.is_i64();
    if v["jsonrpc"] != "2.0" {
        return false;
    }
    match v.get("method") {
        Some(method) => {
            let params = v.get("params").unwrap_or(&Value::Null);
            method.is_string() && v.get("id").is_none_or(valid_id) && (params.is_object() || params.is_null())
        }
        None => v.get("id").is_some_and(valid_id) && (v.get("result").is_some() || v.get("error").is_some()),
    }
}
