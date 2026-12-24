//! Local HTTP API of the application.
//!
//! Every route is an [`Endpoint`]: its method, path and expected input, and a blocking function.
//! The dispatcher validates the input and runs the function on a worker thread with the language
//! of the request.

mod models;
mod routes;
mod web;

use std::collections::HashMap;
use std::net::{Ipv4Addr, SocketAddr};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use axum::body::{Body, Bytes};
use axum::extract::connect_info::IntoMakeServiceWithConnectInfo;
use axum::extract::{Path, Request as HttpRequest, State};
use axum::http::{header, HeaderMap, Method, StatusCode, Uri};
use axum::response::Response;
use axum::routing::{any, get};
use axum::Router;
use backaxis_engine::context::{Context, Lang};
use backaxis_engine::error::FieldError;
use backaxis_engine::jobs::JobManager;
use backaxis_engine::schemas::Request;
use backaxis_engine::validate::{Field, Model, Object};
use backaxis_engine::{Error, Result};
use serde::de::DeserializeOwned;
use serde_json::{json, Map, Value};
use tokio::net::TcpListener;

use crate::config::CACHE_DB_NAME;
use crate::data::market::MarketData;
use crate::events::EventHub;
use crate::mcp::service::{Limits, Live, McpService};
use crate::mcp::settings::{McpSettingsStore, SETTINGS_FILE};
use crate::mcp::Gate;
use crate::runs::RunStore;
use crate::services::Services;
use crate::store::Store;
use crate::webhooks;

/// Command that starts the engine as an MCP server over standard input and output.
#[derive(Debug, Clone, Default)]
pub struct StdioCommand {
    pub program: PathBuf,
    pub args: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct Options {
    /// Port where the API listens, shown in the MCP settings.
    pub port: u16,
    /// Directory of `backend.log` and of the logs of the desktop shell.
    pub log_dir: PathBuf,
    pub stdio: StdioCommand,
}

/// State shared by every request.
pub struct App {
    pub services: Arc<Services>,
    pub jobs: JobManager,
    pub events: Arc<EventHub>,
    pub runs: Arc<RunStore>,
    pub mcp_settings: Arc<McpSettingsStore>,
    pub mcp: Arc<McpService>,
    options: Options,
    started: Instant,
    /// Answers of the online symbol search by text.
    searches: Mutex<HashMap<String, Vec<Value>>>,
}

impl App {
    /// Opens the database of a data directory, with real market data.
    pub fn open(data_dir: &std::path::Path, options: Options) -> Result<Arc<App>> {
        let store = Arc::new(Store::open(data_dir.join(CACHE_DB_NAME))?);
        Ok(Self::new(MarketData::new(store), options))
    }

    pub fn new(market: MarketData, options: Options) -> Arc<App> {
        let services = Arc::new(Services::new(market));
        match services.store().get_settings() {
            Ok(settings) => webhooks::register_secrets(&settings),
            Err(e) => log::warn!("Could not read the webhook settings: {e}"),
        }
        let settings_path = services.store().path().with_file_name(SETTINGS_FILE);
        let mcp_settings = Arc::new(McpSettingsStore::open(settings_path));
        let (events, runs) = (Arc::<EventHub>::default(), Arc::<RunStore>::default());
        let live = Live { events: events.clone(), settings: mcp_settings.clone() };
        let mcp = McpService::new(services.clone(), runs.clone(), Some(live), Limits::default());
        Arc::new(App {
            services,
            jobs: JobManager::default(),
            events,
            runs,
            mcp_settings,
            mcp: Arc::new(mcp),
            options,
            started: Instant::now(),
            searches: Mutex::default(),
        })
    }

    pub fn router(self: &Arc<Self>) -> Router {
        let mut paths: Vec<(&'static str, Vec<Endpoint>)> = Vec::new();
        for e in routes::endpoints() {
            match paths.iter_mut().find(|p| p.0 == e.path) {
                Some(p) => p.1.push(e),
                None => paths.push((e.path, vec![e])),
            }
        }
        let gate = Arc::new(Gate::new(self.mcp.clone(), self.mcp_settings.clone()));
        let mut router = Router::new()
            .route("/mcp", any(move |request| async move { gate.handle(request).await }))
            // Answered without a worker thread: they tell whether the engine is alive.
            .route("/api/ping", get(async || json_response(StatusCode::OK, &json!({"ok": true}))))
            .route("/api/events", get(events));
        for (path, endpoints) in paths {
            let endpoints: Arc<[Endpoint]> = endpoints.into();
            let handler = move |State(app): State<Arc<App>>, params: Path<HashMap<String, String>>, request| {
                dispatch(app, endpoints, params.0, request)
            };
            router = router.route(path, any(handler));
        }
        router
            .method_not_allowed_fallback(async || method_not_allowed("GET"))
            .fallback(async || json_response(StatusCode::NOT_FOUND, &json!({"detail": "Not Found"})))
            .layer(axum::middleware::from_fn(web::finish))
            .with_state(self.clone())
    }

    /// Serves the API until the task is dropped.
    pub async fn serve(self: Arc<Self>, listener: TcpListener) -> std::io::Result<()> {
        // The MCP endpoint checks the address of its clients.
        let service: IntoMakeServiceWithConnectInfo<Router, SocketAddr> =
            self.router().into_make_service_with_connect_info();
        axum::serve(listener, service).await
    }
}

/// Listens on the loopback interface. Port 0 takes a free one.
pub async fn listen(port: u16) -> std::io::Result<TcpListener> {
    TcpListener::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, port))).await
}

// ------------------------------------------------------------- endpoints

enum Payload {
    None,
    /// Any JSON object.
    Object,
    Model(fn() -> Model),
}

type Handler = fn(&App, &Input) -> std::result::Result<Reply, Fault>;

struct Endpoint {
    method: Method,
    path: &'static str,
    path_fields: Vec<Field>,
    query: Vec<Field>,
    payload: Payload,
    run: Handler,
}

/// Validated input of a request.
#[derive(Default)]
struct Input {
    path: Object,
    query: Object,
    body: Value,
}

impl Input {
    fn body<T: DeserializeOwned>(&self) -> Result<T> {
        serde_json::from_value(self.body.clone()).map_err(|e| Error::Internal(e.to_string()))
    }

    fn id(&self, name: &str) -> i64 {
        self.path.get(name).and_then(Value::as_i64).unwrap_or_default()
    }

    fn text(&self, key: &str) -> Option<&str> {
        self.query.get(key).or_else(|| self.path.get(key)).and_then(Value::as_str)
    }

    fn flag(&self, key: &str) -> bool {
        self.query.get(key) == Some(&Value::Bool(true))
    }
}

enum Reply {
    Json(Value),
    /// A result that stays in memory.
    Shared(Arc<Value>),
    File {
        kind: &'static str,
        name: String,
        /// Whether the client may keep a copy in its cache.
        cache: bool,
        content: Vec<u8>,
    },
}

enum Fault {
    Engine(Error),
    Status(u16, String),
}

impl From<Error> for Fault {
    fn from(e: Error) -> Self {
        Fault::Engine(e)
    }
}

impl Endpoint {
    fn new(method: Method, path: &'static str, run: Handler) -> Self {
        Endpoint { method, path, path_fields: Vec::new(), query: Vec::new(), payload: Payload::None, run }
    }

    fn at(mut self, field: Field) -> Self {
        self.path_fields.push(field);
        self
    }

    fn query(mut self, field: Field) -> Self {
        self.query.push(field);
        self
    }

    fn body<T: Request>(self) -> Self {
        self.model(T::model)
    }

    fn model(mut self, model: fn() -> Model) -> Self {
        self.payload = Payload::Model(model);
        self
    }

    fn object(mut self) -> Self {
        self.payload = Payload::Object;
        self
    }

    /// Validates the path, the query and the body, and reports every problem at once.
    fn input(
        &self,
        path: HashMap<String, String>,
        query: HashMap<String, String>,
        body: Option<Value>,
    ) -> std::result::Result<Input, Vec<FieldError>> {
        let mut errors = Vec::new();
        let mut input = Input::default();
        for (part, fields, values, out) in
            [("path", &self.path_fields, path, &mut input.path), ("query", &self.query, query, &mut input.query)]
        {
            let values: Object = values.into_iter().map(|(k, v)| (k, Value::from(v))).collect();
            let model = Model { name: part, fields: fields.clone(), after: None };
            let before = errors.len();
            *out = model.check(&values.into(), &mut vec![json!(part)], &mut errors).unwrap_or_default();
            // A missing parameter has no input of its own.
            errors[before..].iter_mut().filter(|e| e.kind == "missing").for_each(|e| e.input = Value::Null);
        }
        let loc = || vec![json!("body")];
        let error = |kind: &str, msg: &str, input: Value| FieldError {
            kind: kind.into(),
            loc: loc(),
            msg: msg.into(),
            input,
            ctx: None,
        };
        input.body = match (&self.payload, body) {
            (Payload::None, _) => Value::Null,
            (_, None) => {
                errors.push(error("missing", "Field required", Value::Null));
                Value::Null
            }
            (Payload::Object, Some(v @ Value::Object(_))) => v,
            (Payload::Object, Some(v)) => {
                errors.push(error("dict_type", "Input should be a valid dictionary", v));
                Value::Null
            }
            (Payload::Model(model), Some(v @ Value::Object(_))) => {
                model().check(&v, &mut loc(), &mut errors).unwrap_or_default().into()
            }
            (Payload::Model(_), Some(v)) => {
                let msg = "Input should be a valid dictionary or object to extract fields from";
                errors.push(error("model_attributes_type", msg, v));
                Value::Null
            }
        };
        if errors.is_empty() {
            Ok(input)
        } else {
            Err(errors)
        }
    }
}

// -------------------------------------------------------------- dispatch

/// Text of a JSON syntax error in the words of the API, and its position in the body.
fn syntax_error(e: &serde_json::Error, body: &str) -> (String, usize) {
    let text = e.to_string();
    let words = [
        ("key must be a string", "Expecting property name enclosed in double quotes"),
        ("expected `:`", "Expecting ':' delimiter"),
        ("expected `,`", "Expecting ',' delimiter"),
        ("trailing characters", "Extra data"),
        ("control character", "Invalid control character at"),
        ("invalid escape", "Invalid \\escape"),
    ];
    let msg = words.iter().find(|w| text.contains(w.0)).map_or("Expecting value", |w| w.1);
    let before: usize = body.split_inclusive('\n').take(e.line().saturating_sub(1)).map(|l| l.chars().count()).sum();
    (msg.into(), before + e.column().saturating_sub(1))
}

/// JSON of the body: `None` when it is empty, and the raw text when it is not declared as JSON.
fn parse_body(headers: &HeaderMap, body: &[u8]) -> std::result::Result<Option<Value>, Vec<FieldError>> {
    if body.is_empty() {
        return Ok(None);
    }
    let kind = headers.get(header::CONTENT_TYPE).and_then(|v| v.to_str().ok()).unwrap_or("");
    let kind = kind.split(';').next().unwrap_or("").trim().to_lowercase();
    let text = String::from_utf8_lossy(body);
    if !(kind == "application/json" || kind.starts_with("application/") && kind.ends_with("+json")) {
        return Ok(Some(json!(text)));
    }
    serde_json::from_str(&text).map(Some).map_err(|e| {
        let (msg, at) = syntax_error(&e, &text);
        vec![FieldError {
            kind: "json_invalid".into(),
            loc: vec![json!("body"), json!(at)],
            msg: "JSON decode error".into(),
            input: json!({}),
            ctx: Some(json!({"error": msg})),
        }]
    })
}

fn query_of(uri: &Uri) -> HashMap<String, String> {
    reqwest::Url::parse(&format!("http://localhost/?{}", uri.query().unwrap_or("")))
        .map(|u| u.query_pairs().into_owned().collect())
        .unwrap_or_default()
}

async fn dispatch(
    app: Arc<App>,
    endpoints: Arc<[Endpoint]>,
    path: HashMap<String, String>,
    request: HttpRequest,
) -> Response {
    let (parts, body) = request.into_parts();
    let Some(index) = endpoints.iter().position(|e| e.method == parts.method) else {
        let allowed: Vec<&str> = endpoints.iter().map(|e| e.method.as_str()).collect();
        return method_not_allowed(&allowed.join(", "));
    };
    let Ok(body) = axum::body::to_bytes(body, usize::MAX).await else {
        return json_response(StatusCode::BAD_REQUEST, &json!({"detail": "There was an error parsing the body"}));
    };
    let work = move || {
        let language = parts.headers.get(header::ACCEPT_LANGUAGE).and_then(|v| v.to_str().ok());
        let context = Context { lang: Lang::from_header(language), ..Context::default() };
        context.enter(|| {
            let endpoint = &endpoints[index];
            let input =
                parse_body(&parts.headers, &body).and_then(|body| endpoint.input(path, query_of(&parts.uri), body));
            match input {
                Ok(input) => reply((endpoint.run)(&app, &input)),
                Err(errors) => invalid(&errors, true),
            }
        })
    };
    tokio::task::spawn_blocking(work).await.unwrap_or_else(|_| internal("a request panicked"))
}

async fn events(State(app): State<Arc<App>>) -> Response {
    let headers = [
        ("content-type", "text/event-stream; charset=utf-8"),
        ("cache-control", "no-cache"),
        ("x-accel-buffering", "no"),
    ];
    respond(StatusCode::OK, &headers, app.events.stream())
}

// -------------------------------------------------------------- answers

pub(crate) fn respond(status: StatusCode, headers: &[(&str, &str)], body: impl Into<Body>) -> Response {
    let builder = headers.iter().fold(Response::builder().status(status), |b, (k, v)| b.header(*k, *v));
    // Fails only with an invalid header, and ours are fixed texts.
    builder.body(body.into()).unwrap_or_default()
}

pub(crate) fn json_response(status: StatusCode, body: &Value) -> Response {
    respond(status, &[("content-type", "application/json")], Bytes::from(body.to_string()))
}

fn method_not_allowed(allowed: &str) -> Response {
    let headers = [("content-type", "application/json"), ("allow", allowed)];
    respond(StatusCode::METHOD_NOT_ALLOWED, &headers, r#"{"detail":"Method Not Allowed"}"#)
}

fn internal(error: &str) -> Response {
    log::error!("Request failed: {error}");
    let headers = [("content-type", "text/plain; charset=utf-8")];
    respond(StatusCode::INTERNAL_SERVER_ERROR, &headers, "Internal Server Error")
}

/// 422 with the validation errors. Their context is only part of the errors of the request itself.
fn invalid(errors: &[FieldError], context: bool) -> Response {
    let detail = errors.iter().map(|e| {
        let mut out = Map::new();
        out.insert("type".into(), json!(e.kind));
        out.insert("loc".into(), json!(e.loc));
        out.insert("msg".into(), json!(e.msg));
        out.insert("input".into(), e.input.clone());
        if let Some(ctx) = e.ctx.as_ref().filter(|_| context) {
            out.insert("ctx".into(), ctx.clone());
        }
        Value::Object(out)
    });
    json_response(StatusCode::UNPROCESSABLE_ENTITY, &json!({"detail": detail.collect::<Value>()}))
}

fn reply(result: std::result::Result<Reply, Fault>) -> Response {
    let error = match result {
        Ok(Reply::Json(v)) => return json_response(StatusCode::OK, &v),
        Ok(Reply::Shared(v)) => return json_response(StatusCode::OK, &v),
        Ok(Reply::File { kind, name, cache, content }) => {
            let disposition = format!("attachment; filename=\"{name}\"");
            let mut headers = vec![("content-type", kind), ("content-disposition", &*disposition)];
            if !cache {
                headers.push(("cache-control", "no-store"));
            }
            return respond(StatusCode::OK, &headers, content);
        }
        Err(Fault::Status(status, detail)) => {
            let status = StatusCode::from_u16(status).unwrap_or(StatusCode::BAD_REQUEST);
            return json_response(status, &json!({"detail": detail}));
        }
        Err(Fault::Engine(e)) => e,
    };
    let detail = error.to_string();
    match error {
        Error::Value(_) => json_response(StatusCode::BAD_REQUEST, &json!({"detail": detail})),
        Error::Data { offline, .. } => {
            json_response(StatusCode::UNPROCESSABLE_ENTITY, &json!({"detail": detail, "offline": offline}))
        }
        Error::Cancelled { job_id } => {
            json_response(StatusCode::CONFLICT, &json!({"detail": detail, "cancelled": true, "job_id": job_id}))
        }
        Error::Validation { errors, .. } => invalid(&errors, false),
        Error::Internal(_) => internal(&detail),
    }
}
