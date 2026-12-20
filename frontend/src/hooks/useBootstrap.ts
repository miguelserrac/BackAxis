import { useEffect } from "react";
import { i18n } from "../i18n";
import { api } from "../lib/api";
import { useApp } from "../store/app";

/** Waits for the local engine, then loads strategies and settings. Keeps polling health. */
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
          setEngine("online", h.version);
          log("engine", i18n().t("console.engineOnline", { v: h.version, py: h.python, db: h.db_path }), "success");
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
        if (state === "online" || (state === "starting" && failures > 40)) {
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
