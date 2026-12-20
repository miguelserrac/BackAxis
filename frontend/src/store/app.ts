import { create } from "zustand";
import { persist } from "zustand/middleware";
import { i18n } from "../i18n";
import { api } from "../lib/api";
import { isoDate } from "../lib/format";
import type {
  BacktestRequest,
  BacktestResult,
  LogEntry,
  ParamValue,
  Settings,
  StrategyInfo,
  Timeframe,
} from "../lib/types";

export type View = "backtest" | "compare" | "optimize" | "data" | "settings";
export type EngineStatus = "starting" | "online" | "offline";

export interface Config {
  symbol: string;
  timeframe: Timeframe;
  start: string;
  end: string;
  strategy: string;
  params: Record<string, Record<string, ParamValue>>;
  initialCapital: number;
  commissionPct: number;
  slippagePct: number;
  positionSizePct: number;
  stopLossEnabled: boolean;
  stopLossPct: number;
  takeProfitEnabled: boolean;
  takeProfitPct: number;
}

export interface Toast {
  id: number;
  kind: "info" | "success" | "error";
  title: string;
  body?: string;
}

export interface ConsoleLine extends LogEntry {
  at: number; // wall clock (ms)
  scope: string;
}

const yearsAgo = (n: number) => {
  const d = new Date();
  d.setFullYear(d.getFullYear() - n);
  return isoDate(d);
};

export const defaultConfig: Config = {
  symbol: "SPY",
  timeframe: "1d",
  start: yearsAgo(10),
  end: isoDate(new Date()),
  strategy: "ma_cross",
  params: {},
  initialCapital: 10_000,
  commissionPct: 0.1,
  slippagePct: 0.05,
  positionSizePct: 100,
  stopLossEnabled: false,
  stopLossPct: 5,
  takeProfitEnabled: false,
  takeProfitPct: 15,
};

interface AppState {
  view: View;
  config: Config;
  strategies: StrategyInfo[];
  settings: Settings | null;
  engine: EngineStatus;
  engineVersion: string | null;
  result: BacktestResult | null;
  runId: number;
  running: boolean;
  error: string | null;
  sideOpen: boolean;
  bottomOpen: boolean;
  bottomHeight: number;
  bottomTab: "trades" | "metrics" | "comparison" | "log";
  paletteOpen: boolean;
  focusTrade: number | null;
  toasts: Toast[];
  console: ConsoleLine[];
  theme: "light" | "dark";

  setView: (v: View) => void;
  setConfig: (patch: Partial<Config>) => void;
  setParam: (key: string, value: ParamValue) => void;
  resetParams: () => void;
  setStrategies: (s: StrategyInfo[]) => void;
  setSettings: (s: Settings) => void;
  setEngine: (s: EngineStatus, version?: string | null) => void;
  toggleSide: () => void;
  toggleBottom: () => void;
  setBottomHeight: (h: number) => void;
  setBottomTab: (t: AppState["bottomTab"]) => void;
  setPalette: (open: boolean) => void;
  setFocusTrade: (id: number | null) => void;
  toast: (t: Omit<Toast, "id">) => void;
  dismissToast: (id: number) => void;
  log: (scope: string, entries: LogEntry[] | string, level?: LogEntry["level"]) => void;
  clearConsole: () => void;
  setTheme: (t: "light" | "dark") => void;
  runBacktest: (override?: Partial<Config>) => Promise<void>;
}

/** Resolved parameter values for the active strategy (defaults + user overrides). */
export function resolveParams(config: Config, strategies: StrategyInfo[], strategyId = config.strategy) {
  const s = strategies.find((x) => x.id === strategyId);
  const out: Record<string, ParamValue> = {};
  s?.params.forEach((p) => {
    out[p.key] = config.params[strategyId]?.[p.key] ?? p.default;
  });
  return out;
}

export function buildRequest(config: Config, strategies: StrategyInfo[], patch?: Partial<BacktestRequest>): BacktestRequest {
  return {
    symbol: config.symbol,
    timeframe: config.timeframe,
    start: config.start || null,
    end: config.end || null,
    strategy: config.strategy,
    params: resolveParams(config, strategies),
    initial_capital: config.initialCapital,
    commission_pct: config.commissionPct,
    slippage_pct: config.slippagePct,
    position_size_pct: config.positionSizePct,
    stop_loss_pct: config.stopLossEnabled ? config.stopLossPct : null,
    take_profit_pct: config.takeProfitEnabled ? config.takeProfitPct : null,
    ...patch,
  };
}

let toastId = 0;

export const useApp = create<AppState>()(
  persist(
    (set, get) => ({
      view: "backtest",
      config: defaultConfig,
      strategies: [],
      settings: null,
      engine: "starting",
      engineVersion: null,
      result: null,
      runId: 0,
      running: false,
      error: null,
      sideOpen: true,
      bottomOpen: true,
      bottomHeight: 260,
      bottomTab: "trades",
      paletteOpen: false,
      focusTrade: null,
      toasts: [],
      console: [],
      theme: "light",

      setView: (view) => set({ view }),
      setConfig: (patch) => set((s) => ({ config: { ...s.config, ...patch } })),
      setParam: (key, value) =>
        set((s) => {
          const sid = s.config.strategy;
          return {
            config: {
              ...s.config,
              params: { ...s.config.params, [sid]: { ...(s.config.params[sid] ?? {}), [key]: value } },
            },
          };
        }),
      resetParams: () =>
        set((s) => {
          const params = { ...s.config.params };
          delete params[s.config.strategy];
          return { config: { ...s.config, params } };
        }),
      setStrategies: (strategies) => set({ strategies }),
      setSettings: (settings) => set({ settings }),
      setEngine: (engine, version) => set({ engine, engineVersion: version ?? get().engineVersion }),
      toggleSide: () => set((s) => ({ sideOpen: !s.sideOpen })),
      toggleBottom: () => set((s) => ({ bottomOpen: !s.bottomOpen })),
      setBottomHeight: (h) => set({ bottomHeight: Math.max(140, Math.min(h, window.innerHeight * 0.7)) }),
      setBottomTab: (bottomTab) => set({ bottomTab, bottomOpen: true }),
      setPalette: (paletteOpen) => set({ paletteOpen }),
      setFocusTrade: (focusTrade) => set({ focusTrade }),
      toast: (t) => {
        const id = ++toastId;
        set((s) => ({ toasts: [...s.toasts.slice(-3), { ...t, id }] }));
        setTimeout(() => get().dismissToast(id), t.kind === "error" ? 6500 : 3500);
      },
      dismissToast: (id) => set((s) => ({ toasts: s.toasts.filter((t) => t.id !== id) })),
      log: (scope, entries, level = "info") =>
        set((s) => {
          const now = Date.now();
          const lines: ConsoleLine[] =
            typeof entries === "string"
              ? [{ t: 0, level, msg: entries, at: now, scope }]
              : entries.map((e) => ({ ...e, at: now, scope }));
          return { console: [...s.console, ...lines].slice(-500) };
        }),
      clearConsole: () => set({ console: [] }),
      setTheme: (theme) => {
        document.documentElement.dataset.theme = theme;
        set({ theme });
      },

      runBacktest: async (override) => {
        const s = get();
        if (s.running) return;
        if (override) s.setConfig(override);
        const config = { ...get().config };
        if (!config.symbol.trim()) {
          s.toast({ kind: "error", title: i18n().t("toast.selectSymbol") });
          return;
        }
        const req = buildRequest(config, get().strategies);
        set({ running: true, error: null, view: "backtest", focusTrade: null });
        const tr = i18n();
        s.log("backtest", tr.t("console.running", { symbol: req.symbol, tf: req.timeframe, strategy: tr.strategyName(req.strategy) }));
        try {
          const result = await api.backtest(req);
          set((st) => ({ result, running: false, runId: st.runId + 1 }));
          get().log("backtest", result.log);
        } catch (e) {
          const msg = (e as Error).message;
          set({ running: false, error: msg });
          get().log("backtest", msg, "error");
          get().toast({ kind: "error", title: i18n().t("toast.backtestFailed"), body: msg });
        }
      },
    }),
    {
      name: "backaxis-workspace",
      version: 1,
      partialize: (s) => ({
        config: s.config,
        sideOpen: s.sideOpen,
        bottomOpen: s.bottomOpen,
        bottomHeight: s.bottomHeight,
        bottomTab: s.bottomTab,
        theme: s.theme,
        view: s.view,
      }),
      onRehydrateStorage: () => (state) => {
        if (state) document.documentElement.dataset.theme = state.theme;
      },
    },
  ),
);
