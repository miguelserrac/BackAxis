//! The quantitative engine, which runs inside this process.
//!
//! * One engine is shared by every window. It serves its HTTP API and the MCP server on a
//!   loopback port, with the per-user data and log directories.
//! * The port is reserved before the windows open, so they know the address from the start; the
//!   database opens in the background. The status goes from `starting` to `online`, or to
//!   `failed`, and then the UI offers a "Restart engine" action. Every change is sent to every
//!   window with the `engine-status` event.
//! * Logs live in Tauri's `app_log_dir()`: `host.log` (shell events) and `backend.log` (engine).

use std::fs;
use std::net::{Ipv4Addr, TcpListener};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::Duration;

use backaxis_server::api::{App, Options, StdioCommand};
use backaxis_server::logging::{self, RotatingFile};
use backaxis_server::mcp::settings::{McpSettingsStore, SETTINGS_FILE};
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, State};
use tokio::runtime::Runtime;

const DEV_PORT: u16 = 8765;
/// Event emitted to every window when the engine status changes.
const STATUS_EVENT: &str = "engine-status";
/// Time that a restart gives to the work in progress before it starts the new engine.
const STOP_TIMEOUT: Duration = Duration::from_secs(2);

type Failure = Box<dyn std::error::Error + Send + Sync>;

#[derive(Clone, Copy, Serialize, PartialEq, Eq, Debug)]
#[serde(rename_all = "camelCase")]
enum Status {
    Starting,
    Online,
    Restarting,
    /// The engine could not start: waiting for a manual restart.
    Failed,
    Stopped,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct StatusPayload {
    status: Status,
    url: String,
    port: u16,
    managed: bool,
    restarts: u32,
    /// Always false: only the user restarts the engine.
    auto_restart: bool,
    message: Option<String>,
    log_dir: String,
}

struct Inner {
    url: String,
    port: u16,
    status: Status,
    message: Option<String>,
    restarts: u32,
    /// Threads of the running engine.
    runtime: Option<Runtime>,
}

/// The one engine shared by every window of the app.
pub(crate) struct Engine {
    inner: Mutex<Inner>,
    /// True when the engine runs outside the app (`BACKAXIS_BACKEND_URL`).
    external: bool,
    data_dir: PathBuf,
    log_dir: PathBuf,
    restart_lock: Mutex<()>,
}

impl Engine {
    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn url(&self) -> String {
        self.lock().url.clone()
    }

    pub(crate) fn port(&self) -> u16 {
        self.lock().port
    }

    pub(crate) fn managed(&self) -> bool {
        !self.external
    }

    pub(crate) fn log_path(&self) -> PathBuf {
        self.log_dir.join(logging::LOG_FILE)
    }

    pub(crate) fn log_dir(&self) -> &Path {
        &self.log_dir
    }

    fn payload(&self) -> StatusPayload {
        let i = self.lock();
        StatusPayload {
            status: i.status,
            url: i.url.clone(),
            port: i.port,
            managed: self.managed(),
            restarts: i.restarts,
            auto_restart: false,
            message: i.message.clone(),
            log_dir: self.log_dir.display().to_string(),
        }
    }

    /// Stops the engine for good (last window closed or app exit).
    pub(crate) fn stop(&self) {
        let runtime = {
            let mut i = self.lock();
            if i.status == Status::Stopped {
                return;
            }
            i.status = Status::Stopped;
            i.runtime.take()
        };
        if let Some(runtime) = runtime {
            runtime.shutdown_background();
        }
        host_log(&self.log_dir, "engine stopped (shutdown)");
    }

    /// Changes the status unless the app is closing.
    fn set_status(&self, app: &AppHandle, status: Status, message: Option<String>) {
        {
            let mut i = self.lock();
            if i.status == Status::Stopped {
                return;
            }
            i.status = status;
            i.message = message.clone();
        }
        let detail = message.map(|m| format!(" ({m})")).unwrap_or_default();
        host_log(&self.log_dir, &format!("engine status: {status:?}{detail}"));
        let _ = app.emit(STATUS_EVENT, self.payload());
    }

    /// Reserves the port of the engine. From here the windows can send requests: they wait until
    /// the engine is ready.
    fn listen(&self, preferred: Option<u16>) -> std::io::Result<TcpListener> {
        let bind = |port: u16| TcpListener::bind((Ipv4Addr::LOCALHOST, port));
        let listener = match preferred.map(bind) {
            Some(Ok(listener)) => listener,
            _ => bind(0)?,
        };
        listener.set_nonblocking(true)?;
        let port = listener.local_addr()?.port();
        let mut i = self.lock();
        i.port = port;
        i.url = format!("http://127.0.0.1:{port}");
        Ok(listener)
    }

    /// Opens the database and serves the API on a reserved port.
    fn serve(&self, app: &AppHandle, listener: std::io::Result<TcpListener>) {
        let run = || -> Result<Runtime, Failure> {
            let listener = listener?;
            let options = Options {
                port: listener.local_addr()?.port(),
                log_dir: self.log_dir.clone(),
                stdio: StdioCommand { program: console_executable(app), args: Vec::new() },
            };
            let engine = App::open(&self.data_dir, options)?;
            let runtime = tokio::runtime::Builder::new_multi_thread().thread_name("engine").enable_all().build()?;
            let listener = {
                let _context = runtime.enter();
                tokio::net::TcpListener::from_std(listener)?
            };
            let handle = app.clone();
            runtime.spawn(async move {
                if let Err(e) = engine.serve(listener).await {
                    handle.state::<Engine>().set_status(&handle, Status::Failed, Some(e.to_string()));
                }
            });
            Ok(runtime)
        };
        match run() {
            Ok(runtime) => {
                {
                    let mut i = self.lock();
                    if i.status == Status::Stopped {
                        return runtime.shutdown_background();
                    }
                    i.runtime = Some(runtime);
                }
                self.set_status(app, Status::Online, None);
            }
            Err(e) => self.set_status(app, Status::Failed, Some(e.to_string())),
        }
    }

    /// Starts the engine again on the same port.
    fn restart(&self, app: &AppHandle) {
        let Ok(_guard) = self.restart_lock.try_lock() else {
            return; // a restart is already in progress
        };
        if self.external {
            return;
        }
        let (previous, runtime) = {
            let mut i = self.lock();
            // The first start may still be opening the database.
            if matches!(i.status, Status::Starting | Status::Stopped) {
                return;
            }
            i.restarts += 1;
            (i.port, i.runtime.take())
        };
        self.set_status(app, Status::Restarting, None);
        if let Some(runtime) = runtime {
            runtime.shutdown_timeout(STOP_TIMEOUT);
        }
        let preferred = Some(previous).filter(|p| *p != 0).or_else(|| preferred_port(&self.data_dir));
        let listener = self.listen(preferred);
        self.serve(app, listener);
    }
}

/// The port of the MCP server when it is enabled: its clients are set up with a fixed URL, so the
/// engine must not move to a random port between launches.
fn preferred_port(data_dir: &Path) -> Option<u16> {
    let settings = McpSettingsStore::open(data_dir.join(SETTINGS_FILE)).get();
    if settings.enabled {
        Some(settings.port)
    } else {
        tauri::is_dev().then_some(DEV_PORT)
    }
}

/// The console executable that MCP clients start with `--mcp`. The installer keeps it in the
/// folder of the previous engine, because that path is in the settings of those clients.
fn console_executable(app: &AppHandle) -> PathBuf {
    let name = format!("backaxis-engine{}", std::env::consts::EXE_SUFFIX);
    let bundled = app.path().resource_dir().map(|dir| dir.join("engine").join(&name));
    match bundled {
        Ok(path) if path.is_file() => path,
        // During development it is next to this program.
        _ => std::env::current_exe().unwrap_or_default().with_file_name(name),
    }
}

/// Appends one line to `host.log`.
pub(crate) fn host_log(dir: &Path, msg: &str) {
    let now = chrono::Utc::now().format("%Y-%m-%dT%H:%M:%SZ");
    // The shell works without its log.
    let _ =
        RotatingFile::new(dir.join("host.log"), logging::MAX_BYTES, logging::BACKUPS).write(&format!("{now} {msg}\n"));
}

/// Creates the shared engine and starts it, unless an external one is configured.
pub(crate) fn start(app: &AppHandle) {
    let fallback = || std::env::temp_dir().join("BackAxis");
    let log_dir = app.path().app_log_dir().unwrap_or_else(|_| fallback().join("logs"));
    let data_dir = app.path().app_local_data_dir().unwrap_or_else(|_| fallback());
    let _ = fs::create_dir_all(&data_dir);
    if let Err(e) = logging::init(&log_dir, log::LevelFilter::Info) {
        eprintln!("log file unavailable: {e}");
    }
    host_log(&log_dir, &format!("BackAxis {} starting", app.package_info().version));

    let external = std::env::var("BACKAXIS_BACKEND_URL").ok();
    let url = external.clone().unwrap_or_default();
    let port = url.rsplit(':').next().and_then(|p| p.trim_end_matches('/').parse().ok()).unwrap_or(0);
    let status = if external.is_some() { Status::Online } else { Status::Starting };
    let preferred = preferred_port(&data_dir);
    let engine = Engine {
        inner: Mutex::new(Inner { url, port, status, message: None, restarts: 0, runtime: None }),
        external: external.is_some(),
        data_dir,
        log_dir,
        restart_lock: Mutex::new(()),
    };
    let listener = external.is_none().then(|| engine.listen(preferred));
    host_log(&engine.log_dir, &format!("engine address: {}", engine.url()));
    app.manage(engine);
    if let Some(listener) = listener {
        let app = app.clone();
        thread::spawn(move || app.state::<Engine>().serve(&app, listener));
    }
}

// ------------------------------------------------------------------ commands

#[tauri::command]
pub(crate) fn engine_status(engine: State<'_, Engine>) -> StatusPayload {
    engine.payload()
}

/// Manual "Restart engine" from any window (runs off the UI thread).
#[tauri::command]
pub(crate) fn restart_engine(app: AppHandle) {
    thread::spawn(move || app.state::<Engine>().restart(&app));
}

#[tauri::command]
pub(crate) fn engine_log_dir(engine: State<'_, Engine>) -> String {
    engine.log_dir().display().to_string()
}
