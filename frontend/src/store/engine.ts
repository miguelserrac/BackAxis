import { create } from "zustand";
import { i18n } from "../i18n";
import { resetBackendUrl } from "../lib/api";
import { engineStatus, onEngineStatus, type EngineStatusPayload } from "../lib/tauri";
import { useApp } from "./app";

/** Engine status as supervised by the desktop shell's watchdog (null in a plain browser). */
export const useEngine = create<{ shell: EngineStatusPayload | null }>(() => ({ shell: null }));

let started = false;

/**
 * Follows the shell's `engine-status` events in this window: keeps the API base URL
 * in step after a restart (the port may change), mirrors crashes and restarts into
 * the app state, and reports when the engine is back.
 */
export function initEngineWatch() {
  if (started) return;
  started = true;
  const apply = (s: EngineStatusPayload) => {
    const prev = useEngine.getState().shell;
    if (s.url && s.url !== prev?.url) resetBackendUrl(s.url);
    useEngine.setState({ shell: s });
    const app = useApp.getState();
    if (s.status === "crashed" || s.status === "failed" || s.status === "restarting") {
      if (app.engine === "online") {
        void import("../lib/notify").then(({ notify }) => notify("engine", i18n().t("notifications.messages.engine"), "", { webhook: false }));
        app.setEngine(s.status === "failed" ? "offline" : "starting");
        app.log("engine", i18n().t(s.message === "unresponsive" ? "robust.engine.unresponsive" : s.status === "failed" ? "robust.engine.failed" : "robust.engine.crashed"), "error");
      } else if (s.status === "failed") {
        app.setEngine("offline");
      }
    }
  };
  void onEngineStatus(apply);
  void engineStatus().then((s) => s && apply(s));
}
