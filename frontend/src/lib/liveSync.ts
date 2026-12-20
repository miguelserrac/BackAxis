/**
 * Live UI sync for runs started by MCP clients.
 *
 * Every workspace window (main, workspace-*) keeps one EventSource on the engine's
 * `/api/events`. When an MCP client finishes a backtest the engine sends a light
 * `mcp_run` event (a reference, never the payload). Exactly one window, the
 * designated one, fetches the run from 127.0.0.1 and loads it as its current result;
 * the existing parent → pop-out sync then streams it to its chart, trade log,
 * metrics… windows on every monitor.
 *
 * Designated window: "main" (default) is the main window, or the most recently
 * focused workspace while the main window is closed; "focused" is always the most
 * recently focused workspace.
 */
import { i18n } from "../i18n";
import { useApp } from "../store/app";
import { useMcp } from "../store/mcp";
import { api } from "./api";
import { fmt } from "./format";
import type { McpRunEvent } from "./types";
import { windowLabel, windowMode } from "./windowing";

const LAST_FOCUSED_KEY = "backaxis-last-workspace";
const MAIN_OPEN_KEY = "backaxis-main-open";

function storageGet(key: string): string | null {
  try {
    return localStorage.getItem(key);
  } catch {
    return null;
  }
}

function storageSet(key: string, value: string | null) {
  try {
    if (value === null) localStorage.removeItem(key);
    else localStorage.setItem(key, value);
  } catch {
    /* non-critical */
  }
}

/** True when this window should load runs announced by the engine. */
export function isDesignatedWindow(target: "main" | "focused"): boolean {
  const last = storageGet(LAST_FOCUSED_KEY) ?? "main";
  if (target === "focused") return last === windowLabel;
  if (windowLabel === "main") return true;
  // Main window closed: the most recently focused workspace takes over.
  return storageGet(MAIN_OPEN_KEY) === "0" && last === windowLabel;
}

function trackWindow() {
  const markFocused = () => storageSet(LAST_FOCUSED_KEY, windowLabel);
  if (document.hasFocus()) markFocused();
  window.addEventListener("focus", markFocused);
  if (windowLabel === "main") storageSet(MAIN_OPEN_KEY, "1");
  window.addEventListener("pagehide", () => {
    if (windowLabel === "main") storageSet(MAIN_OPEN_KEY, "0");
    else if (storageGet(LAST_FOCUSED_KEY) === windowLabel) storageSet(LAST_FOCUSED_KEY, "main");
  });
}

const handled = new Set<string>();

async function loadRun(ev: McpRunEvent) {
  if (handled.has(ev.run_ref)) return;
  handled.add(ev.run_ref);
  const status = useMcp.getState().status;
  if (status && (!status.live_sync || !isDesignatedWindow(status.sync_target))) return;
  if (!status && windowLabel !== "main") return;
  try {
    const result = await api.run(ev.run_ref);
    const req = result.request;
    const st = useApp.getState();
    useApp.setState((s) => ({
      result,
      runId: s.runId + 1,
      running: false,
      error: null,
      focusTrade: null,
      profile: result.profile,
      // Keep the parameter panel consistent with what is on screen.
      config: {
        ...s.config,
        symbol: req.symbol,
        timeframe: req.timeframe,
        start: req.start ?? "",
        end: req.end ?? "",
        strategy: req.strategy,
        params: { ...s.config.params, [req.strategy]: { ...req.params } },
      },
    }));
    const tr = i18n();
    st.log("mcp", tr.t("mcp.consoleReceived", { symbol: ev.symbol, strategy: tr.strategyName(ev.strategy, ev.strategy_name) }), "success");
    st.log("mcp", result.log);
    st.toast({
      kind: "info",
      title: tr.t("mcp.received"),
      body: tr.t("mcp.receivedBody", {
        symbol: ev.symbol,
        strategy: tr.strategyName(ev.strategy, ev.strategy_name),
        ret: fmt.num(ev.total_return_pct ?? 0, 2),
        trades: ev.total_trades ?? 0,
      }),
    });
  } catch {
    handled.delete(ev.run_ref);
  }
}

let source: EventSource | null = null;

async function connect() {
  if (typeof EventSource === "undefined" || source) return;
  try {
    source = new EventSource(await api.eventsUrl());
  } catch {
    source = null;
    return;
  }
  source.addEventListener("open", () => void useMcp.getState().load());
  source.addEventListener("mcp_run", (e) => {
    try {
      void loadRun(JSON.parse((e as MessageEvent).data) as McpRunEvent);
    } catch {
      /* malformed event */
    }
  });
  // Settings changed in another window or by the engine; activity updates the status line.
  source.addEventListener("mcp_settings", () => void useMcp.getState().load());
  source.addEventListener("mcp_activity", () => void useMcp.getState().load());
}

let started = false;
/** Starts live sync in workspace windows (pop-outs receive results from their workspace). */
export function initLiveSync() {
  if (started || windowMode === "panel") return;
  started = true;
  trackWindow();
  void connect();
}
