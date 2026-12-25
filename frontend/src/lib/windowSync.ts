/**
 * Keeps windows in step with each other.
 *
 * - Global preferences (language, theme, accent, density, number/date formats,
 *   shortcuts, presets) follow the last change made in any window.
 * - Shared engine data (cache, watchlists, journal, strategies, settings) is
 *   refetched when another window changes it.
 * - A workspace streams its analysis state to its pop-out panels; pop-outs send
 *   their actions (run, change parameters, focus a trade…) back to it.
 *
 * Workspaces never share analysis state with each other.
 */
import { useI18n, type Lang } from "../i18n";
import { useApp, writeGlobalTheme, type ThemeMode, type View } from "../store/app";
import { usePrefs } from "../store/prefs";
import { useMcp } from "../store/mcp";
import { useSync, type DataTopic } from "../store/sync";
import { useWindows } from "../store/windows";
import { isPanelKind } from "../components/windows/panels";
import { api } from "./api";
import { useAppearance, type AccentId } from "./appearance";
import { on, send, type Envelope } from "./bus";
import type { BacktestResult, ParamValue } from "./types";
import { focusWindow, listPanelWindows, onPanelClosed, panelParam, parentLabel, windowLabel, windowMode } from "./windowing";

let applying = 0;
/** Applies a change that came from another window without echoing it back. */
function remote(fn: () => void) {
  applying++;
  try {
    fn();
  } finally {
    applying--;
  }
}

const GLOBAL_PREF_KEYS = ["density", "currency", "dateFormat", "decimals", "hotkeys", "customPresets", "tradeColumns"] as const;

function globalPrefs() {
  const s = usePrefs.getState();
  return Object.fromEntries(GLOBAL_PREF_KEYS.map((k) => [k, s[k]]));
}

function initGlobalSync() {
  let lastPrefs = JSON.stringify(globalPrefs());
  usePrefs.subscribe(() => {
    const next = JSON.stringify(globalPrefs());
    if (next === lastPrefs) return;
    lastPrefs = next;
    if (!applying) send({ type: "prefs", data: JSON.parse(next) });
  });
  useAppearance.subscribe((s, prev) => {
    if (!applying && (s.accent !== prev.accent || s.custom !== prev.custom)) send({ type: "appearance", accent: s.accent, custom: s.custom });
  });
  useI18n.subscribe((s, prev) => {
    if (!applying && s.lang !== prev.lang) send({ type: "lang", lang: s.lang });
  });
  useApp.subscribe((s, prev) => {
    const modeChanged = s.themeMode !== prev.themeMode;
    const manualTheme = s.themeMode !== "system" && s.theme !== prev.theme;
    if (!modeChanged && !manualTheme) return;
    writeGlobalTheme(s.themeMode, s.theme);
    if (!applying) send({ type: "theme", themeMode: s.themeMode, theme: s.theme });
  });

  on("prefs", (m) => remote(() => usePrefs.setState(m.data as Partial<ReturnType<typeof usePrefs.getState>>)));
  on("appearance", (m) => remote(() => useAppearance.setState({ accent: m.accent as AccentId, custom: m.custom as string })));
  on("lang", (m) => remote(() => useI18n.getState().setLang(m.lang as Lang)));
  on("theme", (m) =>
    remote(() => {
      const themeMode = m.themeMode as ThemeMode;
      // The appearance hook resolves "system" locally and applies explicit themes.
      useApp.setState(themeMode === "system" ? { themeMode } : { themeMode, theme: themeMode });
      if (themeMode !== "system") document.documentElement.dataset.theme = themeMode;
    }),
  );
  on("data", (m) => {
    const { bump } = useSync.getState();
    for (const topic of (m.topics as DataTopic[]) ?? []) {
      bump(topic);
      if (topic === "strategies") api.strategies().then(useApp.getState().setStrategies).catch(() => undefined);
      if (topic === "settings") api.settings().then(useApp.getState().setSettings).catch(() => undefined);
      if (topic === "mcp") void useMcp.getState().load();
    }
  });
}

// ------------------------------------------------------------ parent ↔ pop-out

/** Analysis state a workspace shares with its pop-outs (the result travels separately). */
const SHARED_KEYS = ["config", "strategies", "settings", "profile", "runId", "running", "error", "focusTrade", "robust"] as const;
type SharedKey = (typeof SHARED_KEYS)[number];

function initParentSync() {
  const last: Partial<Record<SharedKey | "result", unknown>> = {};
  let timer: ReturnType<typeof setTimeout> | null = null;

  const flush = (full: boolean, to?: string) => {
    const s = useApp.getState();
    const state: Record<string, unknown> = {};
    for (const k of SHARED_KEYS) {
      if (full || s[k] !== last[k]) state[k] = s[k];
      if (!to) last[k] = s[k];
    }
    const resultChanged = full || s.result !== last.result;
    if (!to) last.result = s.result;
    const resultRef = s.result?.run_ref ?? null;
    const base = { type: "panel:state", parent: windowLabel, to, state, resultRef };
    // The full result only travels in-process; the shell relays the reference.
    send(resultChanged ? { ...base, result: s.result } : base, base);
  };

  const schedule = () => {
    if (!Object.keys(useWindows.getState().detached).length || timer) return;
    timer = setTimeout(() => {
      timer = null;
      flush(false);
    }, 40);
  };

  useApp.subscribe((s, prev) => {
    if (s.result !== prev.result || SHARED_KEYS.some((k) => s[k] !== prev[k])) schedule();
  });

  on("panel:hello", (m) => {
    if (m.parent !== windowLabel) return;
    if (isPanelKind(m.kind as string)) useWindows.getState().setDetached(m.kind as never, m.fromLabel);
    flush(true, m.fromLabel);
  });

  on("panel:action", (m) => {
    if (m.parent !== windowLabel) return;
    const st = useApp.getState();
    const args = (m.args as unknown[]) ?? [];
    switch (m.action) {
      case "setConfig":
        st.setConfig(args[0] as never);
        break;
      case "setParam":
        st.setParam(args[0] as string, args[1] as ParamValue);
        break;
      case "resetParams":
        st.resetParams();
        break;
      case "runBacktest":
        void st.runBacktest(args[0] as never);
        break;
      case "recordRobust":
        st.recordRobust(args[0] as string, args[1] as never);
        break;
      case "setFocusTrade":
        st.setFocusTrade(args[0] as number | null);
        break;
      case "setView":
        st.setView(args[0] as View);
        void focusWindow(windowLabel).catch(() => undefined);
        break;
    }
  });

  // Reconcile with the shell: pop-outs survive a reload of their parent.
  void listPanelWindows().then((panels) => {
    for (const p of panels) if (p.parent === windowLabel && isPanelKind(p.kind)) useWindows.getState().setDetached(p.kind, p.label);
    send({ type: "parent:ready", parent: windowLabel });
  });
  void onPanelClosed((info) => {
    if (info.parent === windowLabel && isPanelKind(info.kind)) useWindows.getState().setDetached(info.kind, null);
  });
}

function initPanelSync() {
  const parent = parentLabel ?? "main";
  const forward = (action: string, ...args: unknown[]) => send({ type: "panel:action", parent, to: parent, action, args });

  // Analysis actions belong to the parent workspace: forward them.
  useApp.setState({
    setConfig: (patch) => forward("setConfig", patch),
    setParam: (key, value) => forward("setParam", key, value),
    resetParams: () => forward("resetParams"),
    runBacktest: async (override) => forward("runBacktest", override),
    recordRobust: (key, results) => forward("recordRobust", key, results),
    setFocusTrade: (id) => {
      useApp.setState({ focusTrade: id });
      forward("setFocusTrade", id);
    },
    setView: (view) => forward("setView", view),
  });

  let fetching: string | null = null;
  const apply = (m: Envelope) => {
    if (m.parent !== parent) return;
    const patch = (m.state ?? {}) as Record<string, unknown>;
    const local = useApp.getState();
    if ("result" in m) {
      patch.result = m.result as BacktestResult | null;
    } else {
      const ref = (m.resultRef as string | null) ?? null;
      if (ref && local.result?.run_ref !== ref && fetching !== ref) {
        // Fallback transport: fetch the run from the local engine by reference.
        fetching = ref;
        api
          .run(ref)
          .then((result) => useApp.setState({ result }))
          .catch(() => undefined)
          .finally(() => (fetching = null));
      }
    }
    useApp.setState(patch as never);
    useWindows.getState().setLinked(true);
  };
  on("panel:state", apply);

  const hello = () => send({ type: "panel:hello", parent, to: parent, kind: panelParam });
  on("parent:ready", (m) => m.parent === parent && hello());
  hello();
  const retry = setInterval(() => (useWindows.getState().linked ? clearInterval(retry) : hello()), 800);
}

let started = false;
export function initWindowSync() {
  if (started) return;
  started = true;
  initGlobalSync();
  if (windowMode === "panel") initPanelSync();
  else initParentSync();
}
