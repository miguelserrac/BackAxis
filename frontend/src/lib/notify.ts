/**
 * Notifications for long runs, circuit breakers, engine failures and new scanner
 * signals. Each event can be switched off in Settings → Notifications.
 *
 * * Desktop app: native notification through the official Tauri plugin (the OS
 *   permission is requested once); falls back to an in-app message if denied.
 * * Browser: a discreet in-app message.
 * * Webhooks (Discord / Telegram) are delivered by the engine on a background
 *   thread with a short timeout, only when enabled for that event.
 */
import { api } from "./api";
import { isTauri } from "./tauri";
import type { NotifyEvent } from "./types";
import { useApp } from "../store/app";

let permission: Promise<boolean> | null = null;

async function nativeAllowed(): Promise<boolean> {
  permission ??= (async () => {
    try {
      const { isPermissionGranted, requestPermission } = await import("@tauri-apps/plugin-notification");
      if (await isPermissionGranted()) return true;
      return (await requestPermission()) === "granted";
    } catch {
      return false;
    }
  })();
  return permission;
}

export function eventEnabled(event: NotifyEvent): boolean {
  const events = useApp.getState().settings?.notify_events;
  return events?.[event] ?? true;
}

export async function notify(event: NotifyEvent, title: string, body = "", opts: { webhook?: boolean } = {}): Promise<void> {
  if (!eventEnabled(event)) return;
  const settings = useApp.getState().settings;
  if (settings?.notify_desktop ?? true) {
    let shown = false;
    if (isTauri() && (await nativeAllowed())) {
      try {
        const { sendNotification } = await import("@tauri-apps/plugin-notification");
        sendNotification({ title, body });
        shown = true;
      } catch {
        shown = false;
      }
    }
    if (!shown) useApp.getState().toast({ kind: "info", title, body });
  }
  if (opts.webhook !== false && settings?.webhook_enabled) api.notify(event, title, body).catch(() => undefined);
}
