/** UI-level window actions: titles, opening workspaces and popping panels out / back in. */
import { i18n } from "../i18n";
import { PANELS, type PanelKind } from "../components/windows/panels";
import { useApp, workspaceSnapshot, type Config, type View } from "../store/app";
import { useWindows } from "../store/windows";
import { bringAllToFront, closePanelWindow, focusWindow, multiWindow, openPanelWindow, openWorkspaceWindow, quitApp, windowLabel } from "./windowing";

const VIEW_KEYS: Record<View, string> = {
  backtest: "nav.backtest",
  compare: "nav.compare",
  optimize: "nav.optimize",
  portfolio: "navPro.portfolio",
  builder: "navPro.builder",
  data: "nav.data",
  settings: "nav.settings",
  scanner: "navDaily.scanner",
  paper: "navDaily.paper",
};

const tfLabel = (tf: string) => (tf === "1wk" ? "1W" : tf.toUpperCase());

export const panelName = (kind: PanelKind) => i18n().tx(`windows.panels.${kind}`, kind);

/** "BackAxis — BTC/USDT · 1D" on the backtest module, "BackAxis — Optimize" elsewhere. */
export function workspaceTitle(): string {
  const { view, config } = useApp.getState();
  const tr = i18n();
  if (view === "backtest" && config.symbol.trim()) return `BackAxis — ${config.symbol} · ${tfLabel(config.timeframe)}`;
  return `BackAxis — ${tr.tx(VIEW_KEYS[view], view)}`;
}

/** "BackAxis — Trade log · BTC/USDT · 1D". */
export function panelTitle(kind: PanelKind): string {
  const { config, result } = useApp.getState();
  const symbol = result?.request.symbol ?? config.symbol;
  const tf = result?.request.timeframe ?? config.timeframe;
  return `BackAxis — ${panelName(kind)}${symbol ? ` · ${symbol} · ${tfLabel(tf)}` : ""}`;
}

function failed(e: unknown) {
  const tr = i18n();
  useApp.getState().toast({ kind: "error", title: tr.t("windows.failed"), body: String((e as Error)?.message ?? e) });
}

export async function newWorkspaceWindow() {
  if (!multiWindow) return;
  try {
    await openWorkspaceWindow(workspaceTitle(), workspaceSnapshot());
  } catch (e) {
    failed(e);
  }
}

/** Opens a new workspace window on the Backtest module with `patch` applied to this window's configuration. */
export async function openInNewWorkspace(patch: Partial<Config>) {
  if (!multiWindow) return;
  const snap = workspaceSnapshot();
  const state = { ...snap.state, view: "backtest" as View, config: { ...snap.state.config, ...patch } };
  const tf = state.config.timeframe;
  try {
    await openWorkspaceWindow(`BackAxis — ${state.config.symbol} · ${tf === "1wk" ? "1W" : tf.toUpperCase()}`, { ...snap, state });
  } catch (e) {
    failed(e);
  }
}

export async function popOut(kind: PanelKind) {
  if (!multiWindow) return;
  try {
    const res = await openPanelWindow(kind, panelTitle(kind), PANELS[kind].size);
    if (res) useWindows.getState().setDetached(kind, res.label);
  } catch (e) {
    failed(e);
  }
}

export async function dockPanel(kind: PanelKind) {
  const label = useWindows.getState().detached[kind];
  useWindows.getState().setDetached(kind, null);
  if (label) await closePanelWindow(label).catch(() => undefined);
}

export async function focusPanel(kind: PanelKind) {
  const label = useWindows.getState().detached[kind];
  if (!label) return;
  try {
    await focusWindow(label);
  } catch {
    // The pop-out is gone (e.g. closed while this window was reloading).
    useWindows.getState().setDetached(kind, null);
  }
}

export const bringAllWindowsToFront = () => bringAllToFront().catch(() => undefined);
export const quitBackAxis = () => quitApp().catch(() => undefined);

/** From inside a pop-out: close it; the parent shows the panel docked again. */
export async function dockPanelFromPopout() {
  await closePanelWindow(windowLabel).catch(() => undefined);
}
