/**
 * Auto-update bridge.
 *
 * Stable channel: the official `@tauri-apps/plugin-updater` JS API, which reads the
 * endpoint configured in tauri.conf.json (GitHub `releases/latest/download/latest.json`).
 * Pre-release channel: a Rust command that checks the rolling pre-release manifest.
 * Both are exposed through the same `UpdateHandle` contract.
 */
import { isTauri } from "./tauri";

export type UpdateChannel = "stable" | "prerelease";

export interface UpdateProgress {
  downloaded: number;
  total: number | null;
}

export interface UpdateHandle {
  version: string;
  currentVersion: string;
  notes: string;
  date: string | null;
  install: (onProgress: (p: UpdateProgress) => void) => Promise<void>;
}

type DownloadEvent =
  | { event: "Started"; data: { contentLength?: number | null } }
  | { event: "Progress"; data: { chunkLength: number } }
  | { event: "Finished" };

function tracker(onProgress: (p: UpdateProgress) => void) {
  let downloaded = 0;
  let total: number | null = null;
  return (e: DownloadEvent) => {
    if (e.event === "Started") total = e.data.contentLength ?? null;
    else if (e.event === "Progress") downloaded += e.data.chunkLength;
    else if (e.event === "Finished" && total) downloaded = total;
    onProgress({ downloaded, total });
  };
}

async function relaunchApp() {
  // On Windows the installer closes the app itself; elsewhere relaunch explicitly.
  const { relaunch } = await import("@tauri-apps/plugin-process");
  await relaunch();
}

export async function installedVersion(): Promise<string | null> {
  if (!isTauri()) return null;
  const { getVersion } = await import("@tauri-apps/api/app");
  return getVersion();
}

export async function checkForUpdate(channel: UpdateChannel): Promise<UpdateHandle | null> {
  if (!isTauri()) throw new Error("desktop-only");

  if (channel === "stable") {
    const { check } = await import("@tauri-apps/plugin-updater");
    const update = await check({ timeout: 20_000 });
    if (!update) return null;
    return {
      version: update.version,
      currentVersion: update.currentVersion,
      notes: update.body ?? "",
      date: update.date ?? null,
      install: async (onProgress) => {
        await update.downloadAndInstall(tracker(onProgress) as (e: unknown) => void);
        await relaunchApp();
      },
    };
  }

  const { invoke, Channel } = await import("@tauri-apps/api/core");
  const info = await invoke<{ version: string; currentVersion: string; notes: string | null; date: string | null } | null>("check_update", {
    channel,
  });
  if (!info) return null;
  return {
    version: info.version,
    currentVersion: info.currentVersion,
    notes: info.notes ?? "",
    date: info.date,
    install: async (onProgress) => {
      const ch = new Channel<DownloadEvent>();
      ch.onmessage = tracker(onProgress);
      await invoke("install_update", { onEvent: ch });
      await relaunchApp();
    },
  };
}

/** First lines of the release notes as plain text (markdown stripped). */
export function summarizeNotes(notes: string, maxLines = 4): string[] {
  return notes
    .split(/\r?\n/)
    .map((l) => l.replace(/^#+\s*/, "").replace(/^[-*]\s+/, "• ").replace(/\*\*|__|`/g, "").trim())
    .filter(Boolean)
    .slice(0, maxLines);
}
