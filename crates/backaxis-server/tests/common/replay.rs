//! A running server, and the replay of the sessions recorded with the Python application
//!.
#![allow(dead_code)]

use std::io::Read;
use std::path::PathBuf;
use std::sync::Arc;

use backaxis_server::api::{listen, App, Options, StdioCommand};
use backaxis_server::data::market::MarketData;
use backaxis_server::store::Store;
use reqwest::blocking::{Client, Response};
use reqwest::Method;
use serde_json::{json, Map, Value};
use tempfile::TempDir;

use crate::common::{fixture, market, reference_market, rows, Diff, FakeProvider};
use crate::services::Stable;

/// The application listening on a free port.
pub struct Server {
    pub app: Arc<App>,
    pub url: String,
    pub client: Client,
    pub dir: TempDir,
    _runtime: tokio::runtime::Runtime,
}

impl Server {
    /// Every symbol has the same candles.
    pub fn start() -> Self {
        Self::open("api", |store| market(store, FakeProvider::walk()))
    }

    /// The offline provider of the recorded sessions.
    fn reference(name: &str) -> Self {
        let found = json!([
            {"symbol": "ZZZT", "name": "Zeta Tech", "type": "EQUITY"},
            {"symbol": "AAPL", "name": "Apple", "type": "EQUITY"},
        ]);
        Self::open(name, |store| reference_market(store).with_search(Arc::new(move |_, _| rows(&found).clone())))
    }

    /// `name` is the directory of the data.
    fn open(name: &str, market: impl FnOnce(&Arc<Store>) -> MarketData) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let store = Arc::new(Store::open(dir.path().join(name).join("backaxis_cache.db")).unwrap());
        let market = market(&store);
        let options = Options {
            port: 8765,
            log_dir: dir.path().join("logs"),
            stdio: StdioCommand { program: PathBuf::from("backaxis-engine"), args: Vec::new() },
        };
        let app = App::new(market, options);
        let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
        let listener = runtime.block_on(listen(0)).unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        runtime.spawn(app.clone().serve(listener));
        // The HTTP client asks for a TLS provider even when it only speaks plain HTTP.
        #[allow(deprecated)] // the same provider as the application
        let _ = rustls::crypto::ring::default_provider().install_default();
        // Encodings are handled by the tests, which check the headers.
        let client = Client::builder().no_proxy().gzip(false).timeout(None).build().unwrap();
        Server { app, url, client, dir, _runtime: runtime }
    }

    pub fn send(&self, method: &str, path: &str, body: Option<&Value>) -> (u16, Value) {
        let method = Method::from_bytes(method.as_bytes()).unwrap();
        let mut request = self.client.request(method, format!("{}{path}", self.url));
        if let Some(body) = body {
            request = request.header("content-type", "application/json").body(body.to_string());
        }
        let response = request.send().unwrap();
        (response.status().as_u16(), serde_json::from_slice(&response.bytes().unwrap()).unwrap())
    }

    pub fn get(&self, path: &str) -> (u16, Value) {
        self.send("GET", path, None)
    }

    pub fn post(&self, path: &str, body: &Value) -> (u16, Value) {
        self.send("POST", path, Some(body))
    }
}

/// Values taken from earlier answers, and the directory of the session.
struct Names(Vec<(String, String)>);

impl Names {
    fn fill(&self, text: &str) -> String {
        self.0.iter().fold(text.to_string(), |t, (name, value)| t.replace(&format!("{{{name}}}"), value))
    }
}

/// Replaces the data directory of the test and writes the paths inside it as on Linux.
fn portable_paths(json: &str, root: &str) -> String {
    let escaped = json!(root).to_string();
    let mut parts = json.split(escaped.trim_matches('"'));
    let mut out = parts.next().unwrap_or_default().to_string();
    for part in parts {
        let end = part.find('"').unwrap_or(part.len());
        out += &format!("{{data}}{}{}", part[..end].replace(r"\\", "/"), &part[end..]);
    }
    out
}

fn text_of(response: Response) -> Vec<u8> {
    let packed = response.headers().get("content-encoding").is_some_and(|v| v == "gzip");
    let body = response.bytes().unwrap();
    if !packed {
        return body.to_vec();
    }
    let mut out = Vec::new();
    flate2::read::GzDecoder::new(&body[..]).read_to_end(&mut out).unwrap();
    out
}

pub fn zip_names(content: Vec<u8>) -> Value {
    let archive = zip::ZipArchive::new(std::io::Cursor::new(content)).unwrap();
    let mut names: Vec<_> = archive.file_names().map(|n| n.unwrap().into_owned()).collect();
    names.sort_unstable();
    json!(names)
}

fn send(server: &Server, step: &Value, names: &Names) -> (Map<String, Value>, Vec<u8>) {
    let method = Method::from_bytes(step["method"].as_str().unwrap().as_bytes()).unwrap();
    let url = format!("{}{}", server.url, names.fill(step["path"].as_str().unwrap()));
    let mut request = server.client.request(method, url).header("accept-encoding", "gzip");
    let headers = step["headers"].as_object().unwrap();
    let has = |name: &str| headers.keys().any(|k| k.eq_ignore_ascii_case(name));
    if !has("accept") {
        request = request.header("accept", "*/*");
    }
    for (k, v) in headers.iter().filter(|h| !h.0.eq_ignore_ascii_case("accept-encoding")) {
        request = request.header(k, names.fill(v.as_str().unwrap()));
    }
    if let Some(body) = step.get("body").filter(|b| !b.is_null()) {
        if !has("content-type") {
            request = request.header("content-type", "application/json");
        }
        request = request.body(names.fill(&body.to_string()));
    } else if let Some(raw) = step.get("raw").and_then(Value::as_str) {
        request = request.body(names.fill(raw));
    }
    let response = request.send().unwrap();
    let mut answer = Map::new();
    answer.insert("status".into(), json!(response.status().as_u16()));
    let headers = response.headers().iter().map(|(k, v)| (k.to_string(), json!(v.to_str().unwrap())));
    answer.insert("headers".into(), Value::Object(headers.collect()));
    (answer, text_of(response))
}

fn at<'a>(v: &'a Value, path: &str) -> &'a Value {
    path.split('.').fold(v, |v, k| &v[k])
}

/// Sends every recorded request to a new server and compares the answers. `adapt` receives the
/// path and both answers and may remove what cannot agree.
pub fn replay(name: &str, adapt: impl Fn(&str, &mut Value, &mut Value)) {
    let server = Server::reference(name);
    let root = server.dir.path().to_string_lossy().into_owned();
    let mut names = Names(vec![("data".into(), root.clone())]);
    let stable = Stable::new();
    let mut d = Diff::default();
    let steps = fixture(&format!("server/{name}"));
    for (i, step) in rows(&steps).iter().enumerate() {
        let mut expected = step["answer"].clone();
        let (mut ours, content) = send(&server, step, &names);
        for kind in ["json", "text", "files"] {
            if expected.get(kind).is_some() {
                let value = match kind {
                    "files" => zip_names(content.clone()),
                    "json" => {
                        let text = portable_paths(&String::from_utf8_lossy(&content), &root);
                        serde_json::from_str(&text).unwrap_or_else(|_| json!({"not JSON": text}))
                    }
                    _ => json!(String::from_utf8_lossy(&content)),
                };
                ours.insert(kind.into(), value);
            }
        }
        let mut ours = Value::Object(ours);
        for (name, path) in step.get("save").and_then(Value::as_object).into_iter().flatten() {
            let value = at(&ours["json"], path.as_str().unwrap()).as_str().unwrap_or("<missing>").to_string();
            names.0.push((name.clone(), value));
        }
        // Ours says `{data}` too, so only the values taken from answers are filled in.
        expected = serde_json::from_str(&Names(names.0[1..].to_vec()).fill(&expected.to_string())).unwrap();
        ours["headers"].as_object_mut().unwrap().retain(|k, _| RECORDED_HEADERS.contains(&k.as_str()));
        let path = step["path"].as_str().unwrap();
        adapt(path, &mut expected, &mut ours);
        let label = format!("{i} {} {path}", step["method"].as_str().unwrap());
        d.check(&label, &stable.apply(expected), &stable.apply(ours));
    }
    eprintln!("{name}: {} requests", rows(&steps).len());
    d.finish(name);
}

/// Headers kept by the recorder.
const RECORDED_HEADERS: [&str; 12] = [
    "content-type",
    "content-disposition",
    "cache-control",
    "x-accel-buffering",
    "www-authenticate",
    "allow",
    "access-control-allow-origin",
    "access-control-allow-methods",
    "access-control-allow-headers",
    "vary",
    "content-encoding",
    "access-control-max-age",
];
