//! Multi-window management.
//!
//! Window families (by label):
//! * `main` and `workspace-*`: full, independent BackAxis workspaces. All of them
//!   talk to the single engine process owned by the shell.
//! * `panel-*`: pop-out windows that render one panel of a parent workspace.
//!
//! Lifecycle rules:
//! * closing a panel only closes that panel (its parent is notified so it can
//!   show the panel docked again);
//! * closing a workspace while others remain closes that workspace and its panels;
//! * closing the last workspace closes every remaining panel and stops the engine.
//!
//! Window geometry (position, size, maximized, always-on-top) is remembered per
//! window family and validated against the monitors connected at restore time.

use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use tauri::{
    AppHandle, Emitter, Manager, Monitor, PhysicalPosition, PhysicalSize, Runtime, WebviewUrl, WebviewWindow,
    WebviewWindowBuilder, Window, WindowEvent,
};

pub const MAIN_LABEL: &str = "main";
pub const WORKSPACE_PREFIX: &str = "workspace-";
pub const PANEL_PREFIX: &str = "panel-";
pub const PANEL_CLOSED_EVENT: &str = "backaxis://panel-closed";

const GEOMETRY_FILE: &str = "windows.json";
/// Height of the strip (title bar) that must stay reachable on some monitor.
const GRAB_STRIP: i64 = 32;
/// Minimum visible width of that strip, in physical pixels.
const MIN_VISIBLE_WIDTH: i64 = 120;
/// Offset applied to each additional workspace window so they do not stack exactly.
const CASCADE: i32 = 32;

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Geometry {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    #[serde(default)]
    pub maximized: bool,
    #[serde(default)]
    pub always_on_top: bool,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PanelInfo {
    pub label: String,
    pub parent: String,
    pub kind: String,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct PanelClosed {
    label: String,
    parent: String,
    kind: String,
}

#[derive(Default)]
pub struct WindowRegistry {
    panels: Mutex<HashMap<String, PanelInfo>>,
    geometry: Mutex<HashMap<String, Geometry>>,
    path: Mutex<Option<PathBuf>>,
    quitting: AtomicBool,
}

pub fn is_workspace(label: &str) -> bool {
    label == MAIN_LABEL || label.starts_with(WORKSPACE_PREFIX)
}

pub fn is_panel(label: &str) -> bool {
    label.starts_with(PANEL_PREFIX)
}

/// Labels are created from UI input: keep them to a safe, bounded alphabet.
fn valid_suffix(s: &str, max: usize) -> bool {
    !s.is_empty() && s.len() <= max && s.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

impl WindowRegistry {
    pub fn load(&self, app: &AppHandle<impl Runtime>) {
        let Ok(dir) = app.path().app_config_dir() else { return };
        let path = dir.join(GEOMETRY_FILE);
        if let Ok(text) = fs::read_to_string(&path) {
            if let Ok(map) = serde_json::from_str::<HashMap<String, Geometry>>(&text) {
                *self.geometry.lock().unwrap() = map;
            }
        }
        *self.path.lock().unwrap() = Some(path);
    }

    pub fn save(&self) {
        let Some(path) = self.path.lock().unwrap().clone() else { return };
        let map = self.geometry.lock().unwrap().clone();
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        if let Ok(text) = serde_json::to_string_pretty(&map) {
            let _ = fs::write(path, text);
        }
    }

    pub fn quitting(&self) -> bool {
        self.quitting.load(Ordering::SeqCst)
    }

    fn geometry_key(&self, label: &str) -> Option<String> {
        if label == MAIN_LABEL {
            Some("main".into())
        } else if label.starts_with(WORKSPACE_PREFIX) {
            Some("workspace".into())
        } else if is_panel(label) {
            self.panels.lock().unwrap().get(label).map(|p| format!("panel:{}", p.kind))
        } else {
            None
        }
    }

    fn stored(&self, key: &str) -> Option<Geometry> {
        self.geometry.lock().unwrap().get(key).copied()
    }

    fn remember(&self, key: String, f: impl FnOnce(&mut Geometry)) {
        let mut map = self.geometry.lock().unwrap();
        let entry = map.entry(key).or_default();
        f(entry);
    }

    pub fn panels(&self) -> Vec<PanelInfo> {
        self.panels.lock().unwrap().values().cloned().collect()
    }
}

// ------------------------------------------------------------ monitor checks

fn overlap(a0: i64, a1: i64, b0: i64, b1: i64) -> i64 {
    (a1.min(b1) - a0.max(b0)).max(0)
}

/// A window is restorable if its title strip is reachable on some connected
/// monitor's work area (so the user can always grab and move it).
fn monitor_for(monitors: &[Monitor], g: &Geometry) -> Option<usize> {
    let (x, y, w) = (g.x as i64, g.y as i64, g.width as i64);
    monitors.iter().position(|m| {
        let wa = m.work_area();
        let (mx, my) = (wa.position.x as i64, wa.position.y as i64);
        let (mw, mh) = (wa.size.width as i64, wa.size.height as i64);
        let vis_w = overlap(x, x + w, mx, mx + mw);
        let vis_h = overlap(y, y + GRAB_STRIP, my, my + mh);
        vis_w >= MIN_VISIBLE_WIDTH.min(w.max(1)) && vis_h >= GRAB_STRIP / 2
    })
}

/// Centers a window of the default logical size on a monitor, clamped to 90 % of its work area.
fn centered_on(m: &Monitor, default_logical: (f64, f64)) -> Geometry {
    let wa = m.work_area();
    let scale = m.scale_factor();
    let max_w = (wa.size.width as f64 * 0.9) as u32;
    let max_h = (wa.size.height as f64 * 0.9) as u32;
    let width = ((default_logical.0 * scale) as u32).min(max_w).max(320);
    let height = ((default_logical.1 * scale) as u32).min(max_h).max(240);
    Geometry {
        x: wa.position.x + (wa.size.width as i32 - width as i32) / 2,
        y: wa.position.y + (wa.size.height as i32 - height as i32) / 2,
        width,
        height,
        maximized: false,
        always_on_top: false,
    }
}

/// Validates a stored geometry against the monitors connected right now. Falls back
/// to the preferred monitor (parent window's), then to the primary monitor, centered
/// with a safe size. Returns `None` only when no monitor information is available.
fn resolve_geometry<R: Runtime>(
    app: &AppHandle<R>,
    stored: Option<Geometry>,
    preferred: Option<Monitor>,
    default_logical: (f64, f64),
) -> Option<Geometry> {
    let monitors = app.available_monitors().unwrap_or_default();
    if let Some(g) = stored {
        if g.width > 0 && g.height > 0 {
            if let Some(i) = monitor_for(&monitors, &g) {
                // Shrink to the monitor if the stored size no longer fits (e.g. resolution change).
                let wa = monitors[i].work_area();
                return Some(Geometry {
                    width: g.width.min(wa.size.width),
                    height: g.height.min(wa.size.height),
                    ..g
                });
            }
        }
    }
    let fallback = preferred
        .or_else(|| app.primary_monitor().ok().flatten())
        .or_else(|| monitors.into_iter().next())?;
    let mut g = centered_on(&fallback, default_logical);
    g.always_on_top = stored.map(|s| s.always_on_top).unwrap_or(false);
    Some(g)
}

fn apply_geometry<R: Runtime>(window: &WebviewWindow<R>, g: &Geometry) {
    let _ = window.set_size(PhysicalSize::new(g.width, g.height));
    let _ = window.set_position(PhysicalPosition::new(g.x, g.y));
    if g.maximized {
        let _ = window.maximize();
    }
}

/// Restores the main window (created hidden from tauri.conf.json) and shows it.
pub fn restore_main<R: Runtime>(app: &AppHandle<R>) {
    let Some(window) = app.get_webview_window(MAIN_LABEL) else { return };
    let registry = app.state::<WindowRegistry>();
    if let Some(stored) = registry.stored("main") {
        if let Some(g) = resolve_geometry(app, Some(stored), None, (1480.0, 920.0)) {
            apply_geometry(&window, &g);
        }
    }
    let _ = window.show();
    let _ = window.set_focus();
}

// ------------------------------------------------------------ window events

/// Tracks geometry and enforces the lifecycle rules. Registered with
/// `Builder::on_window_event`, so it sees every window of the app.
pub fn on_window_event<R: Runtime>(window: &Window<R>, event: &WindowEvent) {
    let app = window.app_handle();
    let registry = app.state::<WindowRegistry>();
    let label = window.label().to_string();
    match event {
        WindowEvent::Moved(pos) => {
            if window.is_minimized().unwrap_or(false) || window.is_maximized().unwrap_or(false) {
                return;
            }
            if let Some(key) = registry.geometry_key(&label) {
                registry.remember(key, |g| {
                    g.x = pos.x;
                    g.y = pos.y;
                });
            }
        }
        WindowEvent::Resized(size) => {
            if size.width == 0 || size.height == 0 || window.is_minimized().unwrap_or(false) {
                return;
            }
            let maximized = window.is_maximized().unwrap_or(false);
            if let Some(key) = registry.geometry_key(&label) {
                registry.remember(key, |g| {
                    g.maximized = maximized;
                    if !maximized {
                        g.width = size.width;
                        g.height = size.height;
                    }
                });
            }
        }
        WindowEvent::CloseRequested { .. } if is_workspace(&label) => {
            let others = app
                .webview_windows()
                .keys()
                .filter(|l| is_workspace(l) && **l != label)
                .count();
            let panels = registry.panels();
            if others == 0 {
                // Last workspace: close every pop-out and stop the shared engine.
                registry.quitting.store(true, Ordering::SeqCst);
                for p in &panels {
                    if let Some(w) = app.get_webview_window(&p.label) {
                        let _ = w.destroy();
                    }
                }
                registry.save();
                if let Some(engine) = app.try_state::<crate::Engine>() {
                    engine.stop();
                }
            } else {
                for p in panels.iter().filter(|p| p.parent == label) {
                    if let Some(w) = app.get_webview_window(&p.label) {
                        let _ = w.destroy();
                    }
                }
                registry.save();
            }
        }
        WindowEvent::Destroyed => {
            if is_panel(&label) {
                let info = registry.panels.lock().unwrap().remove(&label);
                if let (Some(info), false) = (info, registry.quitting()) {
                    let _ = app.emit(
                        PANEL_CLOSED_EVENT,
                        PanelClosed { label: info.label, parent: info.parent, kind: info.kind },
                    );
                }
            }
            registry.save();
        }
        _ => {}
    }
}

// ------------------------------------------------------------ commands

/// Opens a new, independent workspace window. The label is chosen by the UI (so it
/// can hand the new window a copy of its analysis state) and validated here.
#[tauri::command]
pub async fn open_workspace_window(
    app: AppHandle,
    registry: tauri::State<'_, WindowRegistry>,
    label: String,
    title: String,
) -> Result<String, String> {
    let suffix = label.strip_prefix(WORKSPACE_PREFIX).ok_or("invalid label")?;
    if !valid_suffix(suffix, 40) {
        return Err("invalid label".into());
    }
    if let Some(existing) = app.get_webview_window(&label) {
        let _ = existing.set_focus();
        return Ok(label);
    }
    let stored = registry.stored("workspace").or_else(|| registry.stored("main")).map(|mut g| {
        // Cascade from the last remembered workspace position.
        let n = app.webview_windows().keys().filter(|l| is_workspace(l)).count() as i32;
        g.x += CASCADE * (n % 6);
        g.y += CASCADE * (n % 6);
        g.maximized = false;
        g
    });
    let preferred = app
        .get_webview_window(MAIN_LABEL)
        .and_then(|w| w.current_monitor().ok().flatten());
    let window = WebviewWindowBuilder::new(&app, &label, WebviewUrl::App("index.html?mode=workspace".into()))
        .title(title)
        .inner_size(1480.0, 920.0)
        .min_inner_size(1120.0, 700.0)
        .disable_drag_drop_handler()
        .visible(false)
        .build()
        .map_err(|e| e.to_string())?;
    if let Some(g) = resolve_geometry(&app, stored, preferred, (1480.0, 920.0)) {
        apply_geometry(&window, &g);
    } else {
        let _ = window.center();
    }
    let _ = window.show();
    let _ = window.set_focus();
    Ok(label)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OpenedPanel {
    label: String,
    existed: bool,
}

/// Opens (or focuses, if already open for that parent) the pop-out window of a panel.
#[tauri::command]
pub async fn open_panel(
    app: AppHandle,
    registry: tauri::State<'_, WindowRegistry>,
    parent: String,
    kind: String,
    title: String,
    width: Option<f64>,
    height: Option<f64>,
) -> Result<OpenedPanel, String> {
    if !is_workspace(&parent) || !valid_suffix(&kind, 24) {
        return Err("invalid panel".into());
    }
    let parent_window = app.get_webview_window(&parent).ok_or("unknown parent window")?;
    let label = format!("{PANEL_PREFIX}{parent}-{kind}");
    if let Some(existing) = app.get_webview_window(&label) {
        let _ = existing.unminimize();
        let _ = existing.show();
        let _ = existing.set_focus();
        return Ok(OpenedPanel { label, existed: true });
    }
    registry.panels.lock().unwrap().insert(
        label.clone(),
        PanelInfo { label: label.clone(), parent: parent.clone(), kind: kind.clone() },
    );
    let default_size = (width.unwrap_or(960.0).clamp(360.0, 2400.0), height.unwrap_or(640.0).clamp(260.0, 1600.0));
    let stored = registry.stored(&format!("panel:{kind}"));
    let url = format!("index.html?mode=panel&panel={kind}&parent={parent}");
    let built = WebviewWindowBuilder::new(&app, &label, WebviewUrl::App(url.into()))
        .title(title)
        .inner_size(default_size.0, default_size.1)
        .min_inner_size(360.0, 260.0)
        .disable_drag_drop_handler()
        .visible(false)
        .build();
    let window = match built {
        Ok(w) => w,
        Err(e) => {
            registry.panels.lock().unwrap().remove(&label);
            return Err(e.to_string());
        }
    };
    let preferred = parent_window.current_monitor().ok().flatten();
    match resolve_geometry(&app, stored, preferred, default_size) {
        Some(g) => {
            apply_geometry(&window, &g);
            let _ = window.set_always_on_top(g.always_on_top);
        }
        None => {
            let _ = window.center();
        }
    }
    let _ = window.show();
    let _ = window.set_focus();
    Ok(OpenedPanel { label, existed: false })
}

/// Docks a panel back into its parent: the pop-out closes and the parent is notified.
#[tauri::command]
pub fn close_panel(app: AppHandle, label: String) -> Result<(), String> {
    if !is_panel(&label) {
        return Err("not a panel".into());
    }
    if let Some(w) = app.get_webview_window(&label) {
        w.destroy().map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[tauri::command]
pub fn list_panels(registry: tauri::State<'_, WindowRegistry>) -> Vec<PanelInfo> {
    registry.panels()
}

#[tauri::command]
pub fn focus_window(app: AppHandle, label: String) -> Result<(), String> {
    let w = app.get_webview_window(&label).ok_or("unknown window")?;
    let _ = w.unminimize();
    let _ = w.show();
    w.set_focus().map_err(|e| e.to_string())
}

/// Raises every window of the app; the calling window ends on top.
#[tauri::command]
pub fn bring_all_to_front(app: AppHandle, window: Window) {
    let caller = window.label().to_string();
    let mut labels: Vec<String> = app.webview_windows().keys().cloned().collect();
    // Workspaces first, then panels (so pop-outs float over their parents), caller last.
    labels.sort_by_key(|l| (l == &caller, is_panel(l)));
    for l in labels {
        if let Some(w) = app.get_webview_window(&l) {
            let _ = w.unminimize();
            let _ = w.show();
            let _ = w.set_focus();
        }
    }
}

/// Pins or unpins the calling pop-out and remembers the choice for that panel type.
#[tauri::command]
pub fn set_always_on_top(
    window: Window,
    registry: tauri::State<'_, WindowRegistry>,
    on: bool,
) -> Result<bool, String> {
    window.set_always_on_top(on).map_err(|e| e.to_string())?;
    if let Some(key) = registry.geometry_key(window.label()) {
        registry.remember(key, |g| g.always_on_top = on);
        registry.save();
    }
    Ok(on)
}

/// Explicit "Quit": closes every window and stops the engine.
#[tauri::command]
pub fn quit_app(app: AppHandle, registry: tauri::State<'_, WindowRegistry>) {
    registry.quitting.store(true, Ordering::SeqCst);
    registry.save();
    if let Some(engine) = app.try_state::<crate::Engine>() {
        engine.stop();
    }
    app.exit(0);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels() {
        assert!(is_workspace("main"));
        assert!(is_workspace("workspace-ab12"));
        assert!(!is_workspace("panel-main-chart"));
        assert!(is_panel("panel-main-chart"));
        assert!(valid_suffix("ab-12", 40));
        assert!(!valid_suffix("AB", 40));
        assert!(!valid_suffix("a/b", 40));
        assert!(!valid_suffix("", 40));
    }

    #[test]
    fn overlap_math() {
        assert_eq!(overlap(0, 100, 50, 200), 50);
        assert_eq!(overlap(0, 100, 100, 200), 0);
        assert_eq!(overlap(-50, 50, 0, 1920), 50);
    }
}
