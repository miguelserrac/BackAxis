/** Thin bridge to the native shell. Every call degrades gracefully in a plain browser. */

export const isTauri = (): boolean =>
  typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;

async function invoke<T>(cmd: string, args?: Record<string, unknown>): Promise<T> {
  const { invoke } = await import("@tauri-apps/api/core");
  return invoke<T>(cmd, args);
}

export interface BackendInfo {
  url: string;
  port: number;
  token: string | null;
  managed: boolean;
}

/** URL of the single engine shared by every window of the app. */
export async function getBackendUrl(): Promise<string> {
  if (isTauri()) {
    try {
      return (await invoke<BackendInfo>("get_backend_info")).url;
    } catch {
      try {
        return await invoke<string>("backend_url");
      } catch {
        /* fall through to the dev default */
      }
    }
  }
  return (import.meta.env.VITE_API_URL as string | undefined) ?? "http://127.0.0.1:8765";
}

/** Save a text file. Native "Save as" dialog in the desktop app, download in the browser. */
export async function saveTextFile(defaultName: string, contents: string, title?: string): Promise<string | null> {
  if (isTauri()) {
    return invoke<string | null>("save_text_file", { defaultName, contents, title: title ?? null });
  }
  const type = defaultName.endsWith(".html") ? "text/html" : defaultName.endsWith(".json") ? "application/json" : "text/csv";
  const blob = new Blob([contents], { type: `${type};charset=utf-8` });
  const url = URL.createObjectURL(blob);
  const a = document.createElement("a");
  a.href = url;
  a.download = defaultName;
  document.body.appendChild(a);
  a.click();
  a.remove();
  setTimeout(() => URL.revokeObjectURL(url), 1000);
  return defaultName;
}

export async function engineLogPath(): Promise<string | null> {
  if (!isTauri()) return null;
  try {
    return await invoke<string>("engine_log_path");
  } catch {
    return null;
  }
}

/** Open a URL in the system browser. */
export async function openExternal(url: string): Promise<void> {
  if (isTauri()) {
    const { openUrl } = await import("@tauri-apps/plugin-opener");
    await openUrl(url);
    return;
  }
  window.open(url, "_blank", "noopener");
}
