import { useEffect } from "react";
import { i18n } from "../i18n";
import { api } from "../lib/api";
import { isTauri } from "../lib/tauri";
import { useApp } from "../store/app";
import { useEngine } from "../store/engine";

/** Probes during a cold start before reporting the engine offline (≈150 s at 500 ms; the shell decides in Tauri). */
const STARTUP_PROBES = 300;

/**
 * Waits for the local engine, then loads strategies and settings. Keeps polling health.
 * While the engine boots (PyInstaller unpacking on slow machines) the state stays
 * "starting" with a calm banner instead of transient connection errors.
 */
export function useBootstrap() {
  useEffect(() => {
    let cancelled = false;
    let timer: ReturnType<typeof setTimeout>;
    let loaded = false;
    let failures = 0;

    const tick = async () => {
      const { setEngine, setStrategies, setSettings, log, engine } = useApp.getState();
      try {
        const h = await api.health();
        failures = 0;
        if (engine !== "online") {
          const recovered = loaded;
          setEngine("online", h.version);
          log("engine", i18n().t("console.engineOnline", { v: h.version, py: h.python, db: h.db_path }), "success");
          if (recovered) useApp.getState().toast({ kind: "success", title: i18n().t("robust.engine.back") });
        }
        if (!loaded) {
          const [strategies, settings] = await Promise.all([api.strategies(), api.settings()]);
          if (cancelled) return;
          setStrategies(strategies);
          setSettings(settings);
          loaded = true;
        }
      } catch {
        failures += 1;
        const state = useApp.getState().engine;
        const shell = useEngine.getState().shell?.status;
        // In the desktop app the shell's watchdog owns the verdict during start-up and restarts.
        const shellBusy = isTauri() && (shell === "starting" || shell === "restarting" || shell === "crashed");
        if (state === "online" && failures >= 2) {
          setEngine(shellBusy ? "starting" : "offline");
          log("engine", i18n().t("console.engineDown"), "error");
        } else if (state === "starting" && !shellBusy && (shell === "failed" || failures > STARTUP_PROBES)) {
          setEngine("offline");
          log("engine", i18n().t("console.engineDown"), "error");
        }
      }
      if (!cancelled) timer = setTimeout(tick, loaded && useApp.getState().engine === "online" ? 8000 : 500);
    };
    tick();
    return () => {
      cancelled = true;
      clearTimeout(timer);
    };
  }, []);
}
