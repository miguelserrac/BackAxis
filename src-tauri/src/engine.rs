//! The Python quantitative engine (sidecar): launch, supervision and logs.
//!
//! * One engine process is shared by every window. It listens on a loopback port
//!   and receives the per-user data directory, the log directory and the shell PID.
//! * A light watchdog thread checks the child process and a liveness endpoint
//!   (`GET /api/ping`) every few seconds, but only while the app is not shutting
//!   down. A crash or a hang is reported to every window through the
//!   `engine-status` event; the engine is restarted automatically a limited number
//!   of times, after which the UI offers a manual "Restart engine" action.
//! * Cold start: until the first successful probe the status is `starting`, so the
//!   UI shows a calm start-up state while PyInstaller unpacks and FastAPI boots on
//!   slow machines. A clear `failed` status follows if it never comes up.
//! * Logs live in Tauri's `app_log_dir()`: `host.log` (shell events, rotated),
//!   `engine.log` (the sidecar's stdout/stderr, previous runs kept as `.1`–`.3`)
//!   and the engine's own rotating `backend.log`.

use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, State};

const ENGINE_NAME: &str = "backaxis-engine";
pub(crate) const DEV_PORT: u16 = 8765;
/// MCP server settings written by the engine next to its cache database.
const MCP_SETTINGS_FILE: &str = "mcp.json";
/// Event emitted to every window when the engine status changes.
pub(crate) const STATUS_EVENT: &str = "engine-status";

/// Seconds between watchdog probes.
const PROBE_INTERVAL: Duration = Duration::from_secs(3);
/// Timeout of one liveness probe.
const PROBE_TIMEOUT: Duration = Duration::from_millis(2500);
/// Consecutive failed probes (with the process alive) before the engine counts as hung.
const HUNG_AFTER: u32 = 6;
/// Time allowed for a cold start (PyInstaller unpacking + imports on slow disks).
const STARTUP_TIMEOUT: Duration = Duration::from_secs(150);
/// Automatic restarts allowed within `AUTO_RESTART_WINDOW` before asking the user.
const MAX_AUTO_RESTARTS: usize = 2;
const AUTO_RESTART_WINDOW: Duration = Duration::from_secs(600);
/// Rotation of `host.log`.
const HOST_LOG_MAX: u64 = 5 * 1024 * 1024;
const LOG_BACKUPS: u32 = 3;

#[derive(Clone, Serialize, PartialEq, Eq, Debug)]
#[serde(rename_all = "camelCase")]
pub(crate) enum Status {
    Starting,
    Online,
    Restarting,
    /// The process exited unexpectedly or stopped answering; a restart may follow.
    Crashed,
    /// Start-up or repeated restarts failed: waiting for a manual restart.
    Failed,
    Stopped,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct StatusPayload {
    pub status: Status,
    pub url: String,
    pub port: u16,
    pub managed: bool,
    pub restarts: u32,
    pub auto_restart: bool,
    pub message: Option<String>,
    pub log_dir: String,
}

struct Inner {
    url: String,
    port: u16,
    status: Status,
    message: Option<String>,
    started: Instant,
    failures: u32,
    restarts: u32,
    auto_restarts: Vec<Instant>,
    ever_online: bool,
}

/// The one engine process shared by every window of the app.
pub(crate) struct Engine {
    inner: Mutex<Inner>,
    child: Mutex<Option<Child>>,
    /// True when the engine runs outside the app (`BACKAXIS_BACKEND_URL`): probe only, never restart.
    external: bool,
    data_dir: PathBuf,
    log_dir: PathBuf,
    shutting_down: AtomicBool,
    restart_lock: Mutex<()>,
}

impl Engine {
    pub(crate) fn url(&self) -> String {
        self.inner.lock().map(|i| i.url.clone()).unwrap_or_default()
    }

    pub(crate) fn port(&self) -> u16 {
        self.inner.lock().map(|i| i.port).unwrap_or(0)
    }

    pub(crate) fn managed(&self) -> bool {
        !self.external && self.child.lock().map(|c| c.is_some()).unwrap_or(false)
    }

    pub(crate) fn log_path(&self) -> PathBuf {
        self.log_dir.join("engine.log")
    }

    pub(crate) fn log_dir(&self) -> &Path {
        &self.log_dir
    }

    pub(crate) fn payload(&self) -> StatusPayload {
        let i = self.inner.lock().expect("engine state");
        StatusPayload {
            status: i.status.clone(),
            url: i.url.clone(),
            port: i.port,
            managed: !self.external,
            restarts: i.restarts,
            auto_restart: auto_restart_allowed(&i.auto_restarts),
            message: i.message.clone(),
            log_dir: self.log_dir.display().to_string(),
        }
    }

    /// Stops the engine for good (last window closed or app exit): the watchdog stands down first.
    pub(crate) fn stop(&self) {
        self.shutting_down.store(true, Ordering::SeqCst);
        self.kill_child();
        if let Ok(mut i) = self.inner.lock() {
            i.status = Status::Stopped;
        }
        host_log(&self.log_dir, "engine stopped (shutdown)");
    }

    fn kill_child(&self) {
        if let Ok(mut guard) = self.child.lock() {
            if let Some(mut child) = guard.take() {
                let _ = child.kill();
                let _ = child.wait();
            }
        }
    }

    fn set_status(&self, app: &AppHandle, status: Status, message: Option<String>) {
        let changed = {
            let mut i = self.inner.lock().expect("engine state");
            let changed = i.status != status || i.message != message;
            if status == Status::Online {
                i.ever_online = true;
                i.failures = 0;
            }
            i.status = status.clone();
            i.message = message.clone();
            changed
        };
        if changed {
            host_log(&self.log_dir, &format!("engine status: {status:?}{}", message.map(|m| format!(" ({m})")).unwrap_or_default()));
            let _ = app.emit(STATUS_EVENT, self.payload());
        }
    }

    /// Launches a new engine process (after killing any previous one).
    fn spawn(&self, app: &AppHandle, preferred: Option<u16>) {
        self.kill_child();
        let bundled = engine_executable(app).is_some();
        let preferred = preferred
            .or_else(|| mcp_preferred_port(&self.data_dir))
            .or(if bundled { None } else { Some(DEV_PORT) });
        let port = free_port(preferred);
        let url = format!("http://127.0.0.1:{port}");
        let log_path = self.log_path();
        rotate(&log_path, LOG_BACKUPS);

        let child = engine_command(app).and_then(|mut cmd| {
            cmd.arg("--port")
                .arg(port.to_string())
                .arg("--data-dir")
                .arg(&self.data_dir)
                .arg("--log-dir")
                .arg(&self.log_dir)
                .arg("--parent-pid")
                .arg(std::process::id().to_string())
                .stdin(Stdio::null());
            match log_file(&log_path) {
                Some(f) => {
                    let err = f.try_clone().map(Stdio::from).unwrap_or_else(|_| Stdio::null());
                    cmd.stdout(Stdio::from(f)).stderr(err);
                }
                None => {
                    cmd.stdout(Stdio::null()).stderr(Stdio::null());
                }
            }
            hide_console(&mut cmd);
            match cmd.spawn() {
                Ok(child) => Some(child),
                Err(err) => {
                    host_log(&self.log_dir, &format!("failed to start engine: {err}"));
                    None
                }
            }
        });
        let started = child.is_some();
        if let Ok(mut guard) = self.child.lock() {
            *guard = child;
        }
        {
            let mut i = self.inner.lock().expect("engine state");
            i.url = url.clone();
            i.port = port;
            i.started = Instant::now();
            i.failures = 0;
            i.status = Status::Starting;
            i.message = if started { None } else { Some("spawn_failed".into()) };
        }
        host_log(&self.log_dir, &format!("engine launched on {url} (spawned: {started})"));
        let _ = app.emit(STATUS_EVENT, self.payload());
    }

    /// Restarts the engine. `manual` restarts reset the automatic budget.
    pub(crate) fn restart(&self, app: &AppHandle, manual: bool) {
        if self.external || self.shutting_down.load(Ordering::SeqCst) {
            return;
        }
        let Ok(_guard) = self.restart_lock.try_lock() else {
            return; // a restart is already in progress
        };
        let previous = {
            let mut i = self.inner.lock().expect("engine state");
            i.restarts += 1;
            if manual {
                i.auto_restarts.clear();
            } else {
                i.auto_restarts.push(Instant::now());
            }
            i.port
        };
        self.set_status(app, Status::Restarting, None);
        host_log(&self.log_dir, if manual { "manual engine restart" } else { "automatic engine restart" });
        self.spawn(app, Some(previous));
    }

    /// One watchdog step: probe the process and the liveness endpoint, react to failures.
    fn tick(&self, app: &AppHandle) {
        if self.shutting_down.load(Ordering::SeqCst) {
            return;
        }
        let (status, port, started, ever_online) = {
            let i = self.inner.lock().expect("engine state");
            (i.status.clone(), i.port, i.started, i.ever_online)
        };
        if matches!(status, Status::Failed | Status::Stopped | Status::Restarting) {
            return;
        }
        let exited = if self.external {
            None
        } else {
            match self.child.lock() {
                Ok(mut guard) => match guard.as_mut() {
                    Some(child) => match child.try_wait() {
                        Ok(Some(code)) => Some(format!("exit_code:{}", code.code().map(|c| c.to_string()).unwrap_or_else(|| "signal".into()))),
                        Ok(None) => None,
                        Err(e) => Some(format!("wait_error:{e}")),
                    },
                    None => Some("not_running".into()),
                },
                Err(_) => None,
            }
        };
        if self.shutting_down.load(Ordering::SeqCst) {
            return;
        }
        if let Some(reason) = exited {
            if let Ok(mut guard) = self.child.lock() {
                guard.take();
            }
            host_log(&self.log_dir, &format!("engine process ended unexpectedly ({reason})"));
            self.on_failure(app, reason, ever_online);
            return;
        }
        let healthy = probe(port);
        match status {
            Status::Starting => {
                if healthy {
                    self.set_status(app, Status::Online, None);
                } else if started.elapsed() > STARTUP_TIMEOUT {
                    host_log(&self.log_dir, "engine did not answer within the start-up timeout");
                    self.kill_child();
                    self.on_failure(app, "startup_timeout".into(), ever_online);
                }
            }
            Status::Online | Status::Crashed => {
                if healthy {
                    if status != Status::Online {
                        self.set_status(app, Status::Online, None);
                    } else if let Ok(mut i) = self.inner.lock() {
                        i.failures = 0;
                    }
                    return;
                }
                let failures = {
                    let mut i = self.inner.lock().expect("engine state");
                    i.failures += 1;
                    i.failures
                };
                if failures >= HUNG_AFTER && !self.external {
                    host_log(&self.log_dir, &format!("engine unresponsive after {failures} probes; restarting"));
                    self.kill_child();
                    self.on_failure(app, "unresponsive".into(), true);
                } else if failures >= HUNG_AFTER {
                    self.set_status(app, Status::Crashed, Some("unreachable".into()));
                }
            }
            _ => {}
        }
    }

    fn on_failure(&self, app: &AppHandle, reason: String, ever_online: bool) {
        let allowed = self.inner.lock().map(|i| auto_restart_allowed(&i.auto_restarts)).unwrap_or(false);
        if self.external {
            self.set_status(app, Status::Crashed, Some(reason));
            return;
        }
        if allowed {
            self.set_status(app, Status::Crashed, Some(reason));
            self.restart(app, false);
        } else {
            let msg = if ever_online { reason } else { format!("startup:{reason}") };
            self.set_status(app, Status::Failed, Some(msg));
        }
    }
}

fn auto_restart_allowed(history: &[Instant]) -> bool {
    history.iter().filter(|t| t.elapsed() < AUTO_RESTART_WINDOW).count() < MAX_AUTO_RESTARTS
}

/// Liveness probe: a bare HTTP/1.1 request to `/api/ping` on the loopback port.
fn probe(port: u16) -> bool {
    if port == 0 {
        return false;
    }
    let addr = SocketAddr::from(([127, 0, 0, 1], port));
    let Ok(mut stream) = TcpStream::connect_timeout(&addr, PROBE_TIMEOUT) else {
        return false;
    };
    let _ = stream.set_read_timeout(Some(PROBE_TIMEOUT));
    let _ = stream.set_write_timeout(Some(PROBE_TIMEOUT));
    let req = format!("GET /api/ping HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n");
    if stream.write_all(req.as_bytes()).is_err() {
        return false;
    }
    let mut buf = [0u8; 64];
    match stream.read(&mut buf) {
        Ok(n) if n >= 12 => {
            let head = String::from_utf8_lossy(&buf[..n]);
            head.starts_with("HTTP/1.1 200") || head.starts_with("HTTP/1.0 200")
        }
        _ => false,
    }
}

pub(crate) fn free_port(preferred: Option<u16>) -> u16 {
    if let Some(p) = preferred {
        if TcpListener::bind(("127.0.0.1", p)).is_ok() {
            return p;
        }
    }
    TcpListener::bind(("127.0.0.1", 0))
        .and_then(|l| l.local_addr())
        .map(|a| a.port())
        .unwrap_or(DEV_PORT)
}

/// The port configured for the MCP server, when it is enabled. Clients are set up
/// with a fixed URL, so the engine must not move to a random port between launches.
fn mcp_preferred_port(data_dir: &Path) -> Option<u16> {
    let raw = fs::read_to_string(data_dir.join(MCP_SETTINGS_FILE)).ok()?;
    let value: serde_json::Value = serde_json::from_str(&raw).ok()?;
    if !value.get("enabled").and_then(|v| v.as_bool()).unwrap_or(false) {
        return None;
    }
    let port = value.get("port").and_then(|v| v.as_u64()).unwrap_or(u64::from(DEV_PORT));
    u16::try_from(port).ok().filter(|p| *p >= 1024)
}

fn engine_executable(app: &AppHandle) -> Option<PathBuf> {
    let file = if cfg!(windows) {
        format!("{ENGINE_NAME}.exe")
    } else {
        ENGINE_NAME.to_string()
    };
    let dir = app.path().resource_dir().ok()?.join("engine");
    let exe = dir.join(file);
    exe.is_file().then_some(exe)
}

fn log_file(path: &Path) -> Option<File> {
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    OpenOptions::new().create(true).write(true).truncate(true).open(path).ok()
}

/// `name` → `name.1` → `name.2` … keeping `keep` previous files.
fn rotate(path: &Path, keep: u32) {
    if !path.exists() {
        return;
    }
    let numbered = |k: u32| PathBuf::from(format!("{}.{k}", path.display()));
    let _ = fs::remove_file(numbered(keep));
    for k in (1..keep).rev() {
        let _ = fs::rename(numbered(k), numbered(k + 1));
    }
    let _ = fs::rename(path, numbered(1));
}

/// UTC timestamp `YYYY-MM-DDTHH:MM:SSZ` without extra dependencies.
fn utc_now() -> String {
    let secs = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
    let (days, rem) = (secs.div_euclid(86_400), secs.rem_euclid(86_400));
    // Civil date from days since 1970-01-01 (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z", rem / 3600, (rem % 3600) / 60, rem % 60)
}

/// Appends one line to `host.log` (rotated at 5 MB, 3 backups).
pub(crate) fn host_log(dir: &Path, msg: &str) {
    let path = dir.join("host.log");
    if fs::metadata(&path).map(|m| m.len() > HOST_LOG_MAX).unwrap_or(false) {
        rotate(&path, LOG_BACKUPS);
    }
    let _ = fs::create_dir_all(dir);
    if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(&path) {
        let _ = writeln!(f, "{} {}", utc_now(), msg);
    }
}

#[cfg(windows)]
fn hide_console(cmd: &mut Command) {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    cmd.creation_flags(CREATE_NO_WINDOW);
}

#[cfg(not(windows))]
fn hide_console(_cmd: &mut Command) {}

/// Build the command that launches the engine: the bundled PyInstaller build in
/// production, or `python -m backaxis` from the source tree during development.
fn engine_command(app: &AppHandle) -> Option<Command> {
    if let Some(exe) = engine_executable(app) {
        let mut cmd = Command::new(&exe);
        if let Some(dir) = exe.parent() {
            cmd.current_dir(dir);
        }
        return Some(cmd);
    }
    let backend = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..").join("backend");
    if !backend.join("backaxis").is_dir() {
        return None;
    }
    let python = std::env::var("BACKAXIS_PYTHON").unwrap_or_else(|_| {
        if cfg!(windows) { "python".into() } else { "python3".into() }
    });
    let mut cmd = Command::new(python);
    cmd.arg("-m").arg("backaxis").current_dir(backend);
    Some(cmd)
}

/// Creates the engine (launching the sidecar unless an external one is configured).
pub(crate) fn start(app: &AppHandle) -> Engine {
    let log_dir = app
        .path()
        .app_log_dir()
        .unwrap_or_else(|_| std::env::temp_dir().join("BackAxis").join("logs"));
    let _ = fs::create_dir_all(&log_dir);
    let data_dir = app
        .path()
        .app_local_data_dir()
        .unwrap_or_else(|_| std::env::temp_dir().join("BackAxis"));
    let _ = fs::create_dir_all(&data_dir);
    host_log(&log_dir, &format!("BackAxis {} starting", app.package_info().version));

    let external_url = std::env::var("BACKAXIS_BACKEND_URL").ok();
    let (url, port) = match &external_url {
        Some(url) => {
            let port = url.rsplit(':').next().and_then(|p| p.trim_end_matches('/').parse().ok()).unwrap_or(0);
            (url.clone(), port)
        }
        None => (String::new(), 0),
    };
    let engine = Engine {
        inner: Mutex::new(Inner {
            url,
            port,
            status: Status::Starting,
            message: None,
            started: Instant::now(),
            failures: 0,
            restarts: 0,
            auto_restarts: Vec::new(),
            ever_online: false,
        }),
        child: Mutex::new(None),
        external: external_url.is_some(),
        data_dir,
        log_dir,
        shutting_down: AtomicBool::new(false),
        restart_lock: Mutex::new(()),
    };
    if !engine.external {
        engine.spawn(app, None);
    }
    engine
}

/// Starts the watchdog thread (stops by itself once the app shuts down).
pub(crate) fn watch(app: &AppHandle) {
    let handle = app.clone();
    let _ = thread::Builder::new().name("engine-watchdog".into()).spawn(move || loop {
        thread::sleep(PROBE_INTERVAL);
        let Some(engine) = handle.try_state::<Engine>() else {
            continue;
        };
        if engine.shutting_down.load(Ordering::SeqCst) {
            break;
        }
        engine.tick(&handle);
    });
}

// ------------------------------------------------------------------ commands

#[tauri::command]
pub(crate) fn engine_status(engine: State<'_, Engine>) -> StatusPayload {
    engine.payload()
}

/// Manual "Restart engine" from any window (runs off the UI thread).
#[tauri::command]
pub(crate) fn restart_engine(app: AppHandle) {
    thread::spawn(move || {
        if let Some(engine) = app.try_state::<Engine>() {
            engine.restart(&app, true);
        }
    });
}

#[tauri::command]
pub(crate) fn engine_log_dir(engine: State<'_, Engine>) -> String {
    engine.log_dir().display().to_string()
}
