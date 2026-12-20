//! BackAxis desktop shell.
//!
//! Responsibilities of the native layer:
//! * own the application windows and their lifecycle (see `windows`),
//! * start the Python quantitative engine as a background sidecar on a free
//!   localhost port, pass it the per-user data directory and its own PID,
//! * share that single engine with every window and expose native file dialogs,
//! * keep the engine on a stable, user-configured port while its MCP server is
//!   enabled (read from `mcp.json`), so external MCP clients keep working across restarts,
//! * terminate the engine cleanly when the last workspace window closes or the app
//!   exits (the engine also watches the parent PID, so it never outlives a crashed shell).

mod windows;

use std::fs::{self, File, OpenOptions};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;

use serde::Serialize;
use tauri::ipc::Channel;
use tauri::{AppHandle, Manager, RunEvent, State};
use tauri_plugin_dialog::DialogExt;
use tauri_plugin_updater::{Update, UpdaterExt};

use windows::WindowRegistry;

const ENGINE_NAME: &str = "backaxis-engine";
const DEV_PORT: u16 = 8765;
/// MCP server settings written by the engine next to its cache database.
const MCP_SETTINGS_FILE: &str = "mcp.json";

/// Update manifests published by the release workflow.
const STABLE_ENDPOINT: &str = "https://github.com/miguelserrac/BackAxis/releases/latest/download/latest.json";
const PRERELEASE_ENDPOINT: &str =
    "https://github.com/miguelserrac/BackAxis/releases/download/updater-channel/prerelease.json";

/// The one engine process shared by every window of the app.
pub(crate) struct Engine {
    url: String,
    port: u16,
    log_path: PathBuf,
    child: Mutex<Option<Child>>,
}

impl Engine {
    pub(crate) fn stop(&self) {
        if let Ok(mut guard) = self.child.lock() {
            if let Some(mut child) = guard.take() {
                let _ = child.kill();
                let _ = child.wait();
            }
        }
    }
}

fn free_port(preferred: Option<u16>) -> u16 {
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

fn start_engine(app: &AppHandle) -> Engine {
    let log_dir = app
        .path()
        .app_log_dir()
        .unwrap_or_else(|_| std::env::temp_dir().join("BackAxis"));
    let log_path = log_dir.join("engine.log");

    // An externally managed engine (e.g. `python -m backaxis` in a terminal).
    if let Ok(url) = std::env::var("BACKAXIS_BACKEND_URL") {
        let port = url.rsplit(':').next().and_then(|p| p.trim_end_matches('/').parse().ok()).unwrap_or(0);
        return Engine { url, port, log_path, child: Mutex::new(None) };
    }

    let data_dir = app
        .path()
        .app_local_data_dir()
        .unwrap_or_else(|_| std::env::temp_dir().join("BackAxis"));
    let _ = fs::create_dir_all(&data_dir);

    // Stable port while the MCP server is enabled (falls back to a free port if it is taken;
    // Settings then shows the port actually in use). Otherwise any free loopback port.
    let bundled = engine_executable(app).is_some();
    let preferred = mcp_preferred_port(&data_dir).or(if bundled { None } else { Some(DEV_PORT) });
    let port = free_port(preferred);
    let url = format!("http://127.0.0.1:{port}");

    let child = engine_command(app).and_then(|mut cmd| {
        cmd.arg("--port")
            .arg(port.to_string())
            .arg("--data-dir")
            .arg(&data_dir)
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
                eprintln!("BackAxis: failed to start engine: {err}");
                None
            }
        }
    });

    Engine { url, port, log_path, child: Mutex::new(child) }
}

#[tauri::command]
fn backend_url(engine: State<'_, Engine>) -> String {
    engine.url.clone()
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct BackendInfo {
    url: String,
    port: u16,
    /// Reserved for an authenticated engine; the local engine currently needs none.
    token: Option<String>,
    /// False when the engine is managed outside the app (BACKAXIS_BACKEND_URL).
    managed: bool,
}

/// Connection details of the shared engine, for any window (including ones opened later).
#[tauri::command]
fn get_backend_info(engine: State<'_, Engine>) -> BackendInfo {
    let managed = engine.child.lock().map(|c| c.is_some()).unwrap_or(false);
    BackendInfo { url: engine.url.clone(), port: engine.port, token: None, managed }
}

#[tauri::command]
fn engine_log_path(engine: State<'_, Engine>) -> String {
    engine.log_path.display().to_string()
}

/// Native "Save as…" dialog followed by a UTF-8 write. Returns the chosen path.
#[tauri::command]
async fn save_text_file(
    app: AppHandle,
    default_name: String,
    contents: String,
    title: Option<String>,
) -> Result<Option<String>, String> {
    let ext = Path::new(&default_name)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("txt")
        .to_lowercase();
    let label = match ext.as_str() {
        "csv" => "CSV",
        "json" => "JSON",
        "html" | "htm" => "HTML",
        _ => "File",
    };
    let picked = app
        .dialog()
        .file()
        .set_title(title.as_deref().unwrap_or("Export"))
        .set_file_name(&default_name)
        .add_filter(label, &[ext.as_str()])
        .blocking_save_file();
    let Some(file_path) = picked else {
        return Ok(None);
    };
    let path = file_path.into_path().map_err(|e| e.to_string())?;
    fs::write(&path, contents).map_err(|e| e.to_string())?;
    Ok(Some(path.display().to_string()))
}

// ------------------------------------------------------------------ updates

#[derive(Default)]
struct PendingUpdate(Mutex<Option<Update>>);

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct UpdateInfo {
    version: String,
    current_version: String,
    notes: Option<String>,
    date: Option<String>,
}

#[derive(Clone, Serialize)]
#[serde(tag = "event", content = "data", rename_all = "camelCase")]
enum DownloadEvent {
    #[serde(rename_all = "camelCase")]
    Started { content_length: Option<u64> },
    #[serde(rename_all = "camelCase")]
    Progress { chunk_length: usize },
    Finished,
}

/// Checks the selected channel ("stable" or "prerelease") and keeps the result
/// so `install_update` can download exactly what the user was shown.
#[tauri::command]
async fn check_update(
    app: AppHandle,
    pending: State<'_, PendingUpdate>,
    channel: String,
) -> Result<Option<UpdateInfo>, String> {
    let endpoint = if channel == "prerelease" { PRERELEASE_ENDPOINT } else { STABLE_ENDPOINT };
    let url = endpoint.parse().map_err(|e| format!("{e}"))?;
    let updater = app
        .updater_builder()
        .endpoints(vec![url])
        .map_err(|e| e.to_string())?
        .build()
        .map_err(|e| e.to_string())?;
    let update = updater.check().await.map_err(|e| e.to_string())?;
    let info = update.as_ref().map(|u| UpdateInfo {
        version: u.version.clone(),
        current_version: u.current_version.clone(),
        notes: u.body.clone(),
        date: u.date.map(|d| d.to_string()),
    });
    *pending.0.lock().map_err(|e| e.to_string())? = update;
    Ok(info)
}

/// Downloads and installs the pending update, streaming progress to the UI.
/// On Windows the installer takes over and the app exits when it starts.
#[tauri::command]
async fn install_update(pending: State<'_, PendingUpdate>, on_event: Channel<DownloadEvent>) -> Result<(), String> {
    let update = pending
        .0
        .lock()
        .map_err(|e| e.to_string())?
        .take()
        .ok_or_else(|| "No pending update".to_string())?;
    let mut started = false;
    let progress = on_event.clone();
    update
        .download_and_install(
            move |chunk, total| {
                if !started {
                    let _ = progress.send(DownloadEvent::Started { content_length: total });
                    started = true;
                }
                let _ = progress.send(DownloadEvent::Progress { chunk_length: chunk });
            },
            move || {
                let _ = on_event.send(DownloadEvent::Finished);
            },
        )
        .await
        .map_err(|e| e.to_string())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let app = tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _argv, _cwd| {
            // A second launch focuses an existing workspace instead of starting another engine.
            let target = app.get_webview_window(windows::MAIN_LABEL).or_else(|| {
                app.webview_windows().into_iter().find(|(l, _)| windows::is_workspace(l)).map(|(_, w)| w)
            });
            if let Some(window) = target {
                let _ = window.unminimize();
                let _ = window.show();
                let _ = window.set_focus();
            }
        }))
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_process::init())
        .manage(PendingUpdate::default())
        .manage(WindowRegistry::default())
        .setup(|app| {
            let engine = start_engine(app.handle());
            app.manage(engine);
            app.state::<WindowRegistry>().load(app.handle());
            windows::restore_main(app.handle());
            Ok(())
        })
        .on_window_event(windows::on_window_event)
        .invoke_handler(tauri::generate_handler![
            backend_url,
            get_backend_info,
            engine_log_path,
            save_text_file,
            check_update,
            install_update,
            windows::open_workspace_window,
            windows::open_panel,
            windows::close_panel,
            windows::list_panels,
            windows::focus_window,
            windows::bring_all_to_front,
            windows::set_always_on_top,
            windows::quit_app
        ])
        .build(tauri::generate_context!())
        .expect("error while building BackAxis");

    app.run(|handle, event| {
        if let RunEvent::Exit = event {
            if let Some(registry) = handle.try_state::<WindowRegistry>() {
                registry.save();
            }
            if let Some(engine) = handle.try_state::<Engine>() {
                engine.stop();
            }
        }
    });
}
