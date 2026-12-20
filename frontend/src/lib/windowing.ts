/**
 * Window identity and native window operations.
 *
 * Every window loads the same app; the URL tells it what to be:
 *   (no params)                          → the main workspace (label "main")
 *   ?mode=workspace                      → an independent workspace (label "workspace-*")
 *   ?mode=panel&panel=<kind>&parent=<l>  → a pop-out panel of workspace <l> (label "panel-*")
 *
 * Multi-window features exist only in the desktop app; in a plain browser every
 * helper is a no-op and `multiWindow` is false so the UI hides those controls.
 */
import { isTauri } from "./tauri";

export type WindowMode = "main" | "workspace" | "panel";

const params = typeof location !== "undefined" ? new URLSearchParams(location.search) : new URLSearchParams();
const rawMode = params.get("mode");

export const windowMode: WindowMode = rawMode === "panel" ? "panel" : rawMode === "workspace" ? "workspace" : "main";
export const panelParam: string | null = params.get("panel");
export const parentLabel: string | null = params.get("parent");

/** This window's label, read synchronously from the native shell metadata. */
export const windowLabel: string = (() => {
  try {
    const meta = (window as unknown as { __TAURI_INTERNALS__?: { metadata?: { currentWindow?: { label?: string } } } }).__TAURI_INTERNALS__?.metadata;
    return meta?.currentWindow?.label ?? "main";
  } catch {
    return "main";
  }
})();

/** Random id of this document (distinguishes browser tabs that share the "main" label). */
export const instanceId = Math.random().toString(36).slice(2) + Date.now().toString(36);

export const multiWindow: boolean = isTauri();
export const isPanelWindow = windowMode === "panel";

async function invoke<T>(cmd: string, args?: Record<string, unknown>): Promise<T> {
  const { invoke } = await import("@tauri-apps/api/core");
  return invoke<T>(cmd, args);
}

export interface PanelWindowInfo {
  label: string;
  parent: string;
  kind: string;
}

/** Storage key where an opener leaves a copy of its analysis state for a new workspace. */
export const seedKey = (label: string) => `backaxis-seed:${label}`;

/** Opens an independent workspace window; `seed` is the opener's analysis state. */
export async function openWorkspaceWindow(title: string, seed: unknown): Promise<string | null> {
  if (!multiWindow) return null;
  const label = `workspace-${Date.now().toString(36)}${Math.random().toString(36).slice(2, 6)}`;
  try {
    localStorage.setItem(seedKey(label), JSON.stringify(seed));
  } catch {
    /* storage full: the new window starts from the saved main workspace */
  }
  try {
    return await invoke<string>("open_workspace_window", { label, title });
  } catch (e) {
    localStorage.removeItem(seedKey(label));
    throw e;
  }
}

/** Opens (or focuses) the pop-out of `kind` for this window. */
export async function openPanelWindow(kind: string, title: string, size: [number, number]): Promise<{ label: string; existed: boolean } | null> {
  if (!multiWindow) return null;
  return invoke("open_panel", { parent: windowLabel, kind, title, width: size[0], height: size[1] });
}

export const panelLabel = (kind: string, parent = windowLabel) => `panel-${parent}-${kind}`;

export async function closePanelWindow(label: string): Promise<void> {
  if (multiWindow) await invoke("close_panel", { label });
}

export async function focusWindow(label: string): Promise<void> {
  if (multiWindow) await invoke("focus_window", { label });
}

export async function listPanelWindows(): Promise<PanelWindowInfo[]> {
  if (!multiWindow) return [];
  try {
    return await invoke<PanelWindowInfo[]>("list_panels");
  } catch {
    return [];
  }
}

export async function bringAllToFront(): Promise<void> {
  if (multiWindow) await invoke("bring_all_to_front");
}

export async function setPinned(on: boolean): Promise<boolean> {
  if (!multiWindow) return false;
  return invoke<boolean>("set_always_on_top", { on });
}

export async function isPinned(): Promise<boolean> {
  if (!multiWindow) return false;
  try {
    const { getCurrentWindow } = await import("@tauri-apps/api/window");
    return await getCurrentWindow().isAlwaysOnTop();
  } catch {
    return false;
  }
}

export async function quitApp(): Promise<void> {
  if (multiWindow) await invoke("quit_app");
}

let lastTitle = "";
export async function setWindowTitle(title: string): Promise<void> {
  if (title === lastTitle) return;
  lastTitle = title;
  document.title = title;
  if (!multiWindow) return;
  try {
    const { getCurrentWindow } = await import("@tauri-apps/api/window");
    await getCurrentWindow().setTitle(title);
  } catch {
    /* title is cosmetic */
  }
}

/** Subscribes to "a pop-out panel was closed" notifications from the shell. */
export async function onPanelClosed(cb: (info: PanelWindowInfo) => void): Promise<() => void> {
  if (!multiWindow) return () => undefined;
  const { listen } = await import("@tauri-apps/api/event");
  return listen<PanelWindowInfo>("backaxis://panel-closed", (e) => cb(e.payload));
}
