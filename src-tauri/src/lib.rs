//! BackAxis desktop shell.
//!
//! Responsibilities of the native layer:
//! * own the application windows and their lifecycle (see `windows`),
//! * start the Python quantitative engine as a background sidecar on a free
//!   localhost port, pass it the per-user data and log directories and its own PID,
//!   supervise it (crash / hang detection, limited automatic restarts, manual
//!   restart from any window) and keep the shell's logs (see `engine`),
//! * share that single engine with every window and expose native file dialogs,
//! * keep the engine on a stable, user-configured port while its MCP server is
//!   enabled (read from `mcp.json`), so external MCP clients keep working across restarts,
//! * terminate the engine cleanly when the last workspace window closes or the app
//!   exits (the engine also watches the parent PID, so it never outlives a crashed shell).

mod engine;
mod windows;

use std::fs;
use std::path::Path;
use std::sync::Mutex;

use serde::Serialize;
use tauri::ipc::Channel;
use tauri::{AppHandle, Manager, RunEvent, State};
use tauri_plugin_dialog::DialogExt;
use tauri_plugin_updater::{Update, UpdaterExt};

pub(crate) use engine::Engine;
use windows::WindowRegistry;

/// Update manifests published by the release workflow.
const STABLE_ENDPOINT: &str = "https://github.com/miguelserrac/BackAxis/releases/latest/download/latest.json";
const PRERELEASE_ENDPOINT: &str =
    "https://github.com/miguelserrac/BackAxis/releases/download/updater-channel/prerelease.json";

#[tauri::command]
fn backend_url(engine: State<'_, Engine>) -> String {
    engine.url()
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
/// Windows call it again after an `engine-status` event, since a restart may change the port.
#[tauri::command]
fn get_backend_info(engine: State<'_, Engine>) -> BackendInfo {
    BackendInfo { url: engine.url(), port: engine.port(), token: None, managed: engine.managed() }
}

#[tauri::command]
fn engine_log_path(engine: State<'_, Engine>) -> String {
    engine.log_path().display().to_string()
}

/// Decodes standard base64 (with or without padding) without extra dependencies.
fn decode_base64(input: &str) -> Result<Vec<u8>, String> {
    fn val(c: u8) -> Option<u32> {
        match c {
            b'A'..=b'Z' => Some(u32::from(c - b'A')),
            b'a'..=b'z' => Some(u32::from(c - b'a') + 26),
            b'0'..=b'9' => Some(u32::from(c - b'0') + 52),
            b'+' | b'-' => Some(62),
            b'/' | b'_' => Some(63),
            _ => None,
        }
    }
    let clean: Vec<u8> = input.bytes().filter(|c| !c.is_ascii_whitespace() && *c != b'=').collect();
    let mut out = Vec::with_capacity(clean.len() * 3 / 4);
    for chunk in clean.chunks(4) {
        let mut acc: u32 = 0;
        for (k, c) in chunk.iter().enumerate() {
            acc |= val(*c).ok_or_else(|| "invalid base64".to_string())? << (18 - 6 * k as u32);
        }
        let bytes = acc.to_be_bytes();
        let n = match chunk.len() {
            4 => 3,
            3 => 2,
            2 => 1,
            _ => return Err("invalid base64 length".into()),
        };
        out.extend_from_slice(&bytes[1..1 + n]);
    }
    Ok(out)
}

/// Native "Save as…" dialog followed by a binary write (diagnostics `.zip`). Returns the chosen path.
#[tauri::command]
async fn save_binary_file(
    app: AppHandle,
    default_name: String,
    data_base64: String,
    title: Option<String>,
) -> Result<Option<String>, String> {
    let ext = Path::new(&default_name)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("bin")
        .to_lowercase();
    let bytes = decode_base64(&data_base64)?;
    let picked = app
        .dialog()
        .file()
        .set_title(title.as_deref().unwrap_or("Export"))
        .set_file_name(&default_name)
        .add_filter(ext.to_uppercase(), &[ext.as_str()])
        .blocking_save_file();
    let Some(file_path) = picked else {
        return Ok(None);
    };
    let path = file_path.into_path().map_err(|e| e.to_string())?;
    fs::write(&path, bytes).map_err(|e| e.to_string())?;
    Ok(Some(path.display().to_string()))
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
        .plugin(tauri_plugin_notification::init())
        .manage(PendingUpdate::default())
        .manage(WindowRegistry::default())
        .setup(|app| {
            let engine = engine::start(app.handle());
            app.manage(engine);
            engine::watch(app.handle());
            app.state::<WindowRegistry>().load(app.handle());
            windows::restore_main(app.handle());
            Ok(())
        })
        .on_window_event(windows::on_window_event)
        .invoke_handler(tauri::generate_handler![
            backend_url,
            get_backend_info,
            engine_log_path,
            engine::engine_status,
            engine::restart_engine,
            engine::engine_log_dir,
            save_text_file,
            save_binary_file,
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
        if let RunEvent::ExitRequested { .. } = event {
            // The watchdog must not mistake a normal shutdown for a crash.
            if let Some(engine) = handle.try_state::<Engine>() {
                engine::host_log(engine.log_dir(), "exit requested");
            }
        }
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
