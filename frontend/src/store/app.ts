import { create } from "zustand";
import { createJSONStorage, persist, type StateStorage } from "zustand/middleware";
import { i18n } from "../i18n";
import { api } from "../lib/api";
import { isoDate } from "../lib/format";
import { seedKey, windowLabel, windowMode } from "../lib/windowing";
import type {
  AssetProfile,
  BacktestRequest,
  BacktestResult,
  BuilderSpec,
  Direction,
  IntrabarPolicy,
  OrderType,
  PriceAdjustment,
  SizingMode,
  LogEntry,
  ParamValue,
  Settings,
  StrategyInfo,
  Timeframe,
  RobustResults,
} from "../lib/types";

export type View = "backtest" | "compare" | "optimize" | "portfolio" | "builder" | "data" | "settings" | "scanner" | "paper";
export type ThemeMode = "light" | "dark" | "system";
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
  // direction & orders
  direction: Direction;
  orderType: OrderType;
  orderOffsetPct: number;
  orderValidBars: number;
  // costs
  makerEnabled: boolean;
  commissionMakerPct: number;
  minCommission: number;
  spreadPct: number;
  slippageMode: "fixed" | "atr";
  slippageAtr: number;
  borrowRatePct: number;
  fundingRatePct: number;
  // sizing
  sizing: SizingMode;
  riskPerTradePct: number;
  fixedAmount: number;
  volTargetPct: number;
  kellyFraction: number;
  kellyCapPct: number;
  maxLeverage: number;
  // exits
  stopMode: "pct" | "atr";
  stopAtr: number;
  trailingEnabled: boolean;
  trailingMode: "pct" | "atr";
  trailingPct: number;
  trailingAtr: number;
  breakevenEnabled: boolean;
  breakevenMode: "pct" | "r";
  breakevenValue: number;
  scaleOutEnabled: boolean;
  scaleOutMode: "pct" | "r";
  scaleOutValue: number;
  scaleOutFractionPct: number;
  timeStopEnabled: boolean;
  timeStopBars: number;
  timeStopMinReturnPct: number;
  maxEntries: number;
  atrPeriod: number;
  // filters
  trendFilterEnabled: boolean;
  trendEma: number;
  adxEnabled: boolean;
  adxMin: number;
  atrFilterEnabled: boolean;
  atrPctMin: number;
  atrPctMax: number;
  weekdays: number[];
  hoursEnabled: boolean;
  hourStart: number;
  hourEnd: number;
  cooldownBars: number;
  // circuit breakers
  dailyLossEnabled: boolean;
  dailyLossPct: number;
  maxDdEnabled: boolean;
  maxDdPct: number;
  ddAction: "pause" | "reduce";
  ddPauseBars: number;
  lossStreakEnabled: boolean;
  lossStreak: number;
  lossPauseBars: number;
  // data & execution assumptions
  intrabarPolicy: IntrabarPolicy;
  priceAdjustment: PriceAdjustment;
  sessionTimezone: "utc" | "exchange";
  // validation & analytics
  annualization: "auto" | "observed";
  oosMode: "none" | "ratio" | "date";
  oosRatioPct: number;
  oosDate: string;
  benchmark: string;
  // Monte Carlo reproducibility (persisted with the workspace configuration)
  mcSeedFixed: boolean;
  mcSeed: number;
  autoAsset: boolean;
  activePreset: string | null;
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
  direction: "long",
  orderType: "market",
  orderOffsetPct: 0.5,
  orderValidBars: 1,
  makerEnabled: false,
  commissionMakerPct: 0.05,
  minCommission: 0,
  spreadPct: 0,
  slippageMode: "fixed",
  slippageAtr: 0.1,
  borrowRatePct: 0,
  fundingRatePct: 0,
  sizing: "percent",
  riskPerTradePct: 1,
  fixedAmount: 5000,
  volTargetPct: 15,
  kellyFraction: 0.5,
  kellyCapPct: 25,
  maxLeverage: 1,
  stopMode: "pct",
  stopAtr: 2.5,
  trailingEnabled: false,
  trailingMode: "atr",
  trailingPct: 8,
  trailingAtr: 3,
  breakevenEnabled: false,
  breakevenMode: "r",
  breakevenValue: 1,
  scaleOutEnabled: false,
  scaleOutMode: "r",
  scaleOutValue: 2,
  scaleOutFractionPct: 50,
  timeStopEnabled: false,
  timeStopBars: 20,
  timeStopMinReturnPct: 1,
  maxEntries: 1,
  atrPeriod: 14,
  trendFilterEnabled: false,
  trendEma: 200,
  adxEnabled: false,
  adxMin: 20,
  atrFilterEnabled: false,
  atrPctMin: 0.5,
  atrPctMax: 6,
  weekdays: [0, 1, 2, 3, 4, 5, 6],
  hoursEnabled: false,
  hourStart: 14,
  hourEnd: 21,
  cooldownBars: 0,
  dailyLossEnabled: false,
  dailyLossPct: 3,
  maxDdEnabled: false,
  maxDdPct: 20,
  ddAction: "pause",
  ddPauseBars: 20,
  lossStreakEnabled: false,
  lossStreak: 5,
  lossPauseBars: 10,
  intrabarPolicy: "conservative",
  priceAdjustment: "total_return",
  sessionTimezone: "utc",
  annualization: "auto",
  oosMode: "none",
  oosRatioPct: 30,
  oosDate: "",
  benchmark: "",
  mcSeedFixed: true,
  mcSeed: 42,
  autoAsset: true,
  activePreset: null,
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
  /** Robustness results by the `run_key` of the run they belong to. */
  robust: Record<string, RobustResults>;
  running: boolean;
  error: string | null;
  sideOpen: boolean;
  bottomOpen: boolean;
  bottomHeight: number;
  bottomTab: "trades" | "metrics" | "tearsheet" | "mae" | "montecarlo" | "robustness" | "comparison" | "log";
  paletteOpen: boolean;
  focusTrade: number | null;
  toasts: Toast[];
  console: ConsoleLine[];
  theme: "light" | "dark";
  themeMode: ThemeMode;
  profile: AssetProfile | null;
  fullscreenChart: boolean;
  shortcutsOpen: boolean;
  saveDialogOpen: boolean;
  customSpecs: Record<string, BuilderSpec>;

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
  setThemeMode: (m: ThemeMode) => void;
  setProfile: (p: AssetProfile | null) => void;
  setFullscreenChart: (v: boolean) => void;
  setShortcutsOpen: (v: boolean) => void;
  setSaveDialogOpen: (v: boolean) => void;
  recordRobust: (key: string | undefined, results: RobustResults) => void;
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
  const c = config;
  const pctOrNull = (on: boolean, v: number) => (on ? v : null);
  return {
    symbol: c.symbol,
    timeframe: c.timeframe,
    start: c.start || null,
    end: c.end || null,
    strategy: c.strategy,
    params: resolveParams(c, strategies),
    initial_capital: c.initialCapital,
    commission_pct: c.commissionPct,
    commission_maker_pct: c.makerEnabled ? c.commissionMakerPct : null,
    min_commission: c.minCommission,
    slippage_pct: c.slippagePct,
    spread_pct: c.spreadPct,
    slippage_mode: c.slippageMode,
    slippage_atr: c.slippageAtr,
    borrow_rate_pct: c.borrowRatePct,
    funding_rate_pct: c.fundingRatePct,
    direction: c.direction,
    order_type: c.orderType,
    order_offset_pct: c.orderOffsetPct,
    order_valid_bars: c.orderValidBars,
    sizing: c.sizing,
    position_size_pct: c.positionSizePct,
    risk_per_trade_pct: c.riskPerTradePct,
    fixed_amount: c.fixedAmount,
    vol_target_pct: c.volTargetPct,
    kelly_fraction: c.kellyFraction,
    kelly_cap_pct: c.kellyCapPct,
    max_leverage: c.maxLeverage,
    stop_loss_pct: c.stopLossEnabled && c.stopMode === "pct" ? c.stopLossPct : null,
    stop_atr: c.stopLossEnabled && c.stopMode === "atr" ? c.stopAtr : null,
    take_profit_pct: pctOrNull(c.takeProfitEnabled, c.takeProfitPct),
    trailing_stop_pct: c.trailingEnabled && c.trailingMode === "pct" ? c.trailingPct : null,
    trailing_atr: c.trailingEnabled && c.trailingMode === "atr" ? c.trailingAtr : null,
    breakeven_trigger_pct: c.breakevenEnabled && c.breakevenMode === "pct" ? c.breakevenValue : null,
    breakeven_trigger_r: c.breakevenEnabled && c.breakevenMode === "r" ? c.breakevenValue : null,
    scale_out_trigger_pct: c.scaleOutEnabled && c.scaleOutMode === "pct" ? c.scaleOutValue : null,
    scale_out_trigger_r: c.scaleOutEnabled && c.scaleOutMode === "r" ? c.scaleOutValue : null,
    scale_out_fraction_pct: c.scaleOutFractionPct,
    time_stop_bars: c.timeStopEnabled ? c.timeStopBars : null,
    time_stop_min_return_pct: c.timeStopMinReturnPct,
    max_entries: c.maxEntries,
    atr_period: c.atrPeriod,
    trend_filter_ema: c.trendFilterEnabled ? c.trendEma : null,
    adx_min: c.adxEnabled ? c.adxMin : null,
    atr_pct_min: c.atrFilterEnabled ? c.atrPctMin : null,
    atr_pct_max: c.atrFilterEnabled ? c.atrPctMax : null,
    weekdays: c.weekdays.length === 7 ? null : c.weekdays,
    hour_start: c.hoursEnabled ? c.hourStart : null,
    hour_end: c.hoursEnabled ? c.hourEnd : null,
    cooldown_bars: c.cooldownBars,
    daily_loss_limit_pct: pctOrNull(c.dailyLossEnabled, c.dailyLossPct),
    max_dd_limit_pct: pctOrNull(c.maxDdEnabled, c.maxDdPct),
    dd_action: c.ddAction,
    dd_pause_bars: c.ddPauseBars,
    max_consecutive_losses: c.lossStreakEnabled ? c.lossStreak : null,
    loss_pause_bars: c.lossPauseBars,
    annualization: c.annualization,
    oos_mode: c.oosMode,
    oos_ratio: c.oosRatioPct / 100,
    oos_date: c.oosDate || null,
    benchmark: c.benchmark.trim() || null,
    intrabar_policy: c.intrabarPolicy,
    price_adjustment: c.priceAdjustment,
    session_timezone: c.sessionTimezone,
    ...patch,
  };
}

let toastId = 0;
/** Runs whose robustness results are kept in memory. */
const MAX_ROBUST_RUNS = 60;

/** Engine risk events that count as a circuit breaker firing. */
const BREAKER_EVENTS = new Set(["daily_loss", "dd_pause", "dd_reduce_on", "loss_streak"]);

/** Theme mode shared by every window (each workspace keeps its own analysis state). */
export const GLOBAL_THEME_KEY = "backaxis-theme";

export function readGlobalTheme(): { themeMode: ThemeMode; theme: "light" | "dark" } | null {
  try {
    const raw = localStorage.getItem(GLOBAL_THEME_KEY);
    if (!raw) return null;
    const v = JSON.parse(raw) as { themeMode?: ThemeMode; theme?: "light" | "dark" };
    if (v.themeMode !== "light" && v.themeMode !== "dark" && v.themeMode !== "system") return null;
    return { themeMode: v.themeMode, theme: v.theme === "dark" ? "dark" : "light" };
  } catch {
    return null;
  }
}

export function writeGlobalTheme(themeMode: ThemeMode, theme: "light" | "dark") {
  try {
    localStorage.setItem(GLOBAL_THEME_KEY, JSON.stringify({ themeMode, theme }));
  } catch {
    /* non-critical */
  }
}

/**
 * Additional workspace windows and pop-outs keep their analysis state per window
 * (sessionStorage). On first load a new workspace starts from the copy its opener
 * left under `seedKey(label)`, else from the saved main workspace.
 */
const windowStorage: StateStorage = {
  getItem: (name) => {
    const own = sessionStorage.getItem(name);
    if (own !== null) return own;
    const key = seedKey(windowLabel);
    const seed = localStorage.getItem(key);
    if (seed !== null) {
      localStorage.removeItem(key);
      return seed;
    }
    return localStorage.getItem(name);
  },
  setItem: (name, value) => sessionStorage.setItem(name, value),
  removeItem: (name) => sessionStorage.removeItem(name),
};

const PERSIST_VERSION = 2;
const partializeWorkspace = (s: AppState) => ({
  config: s.config,
  sideOpen: s.sideOpen,
  bottomOpen: s.bottomOpen,
  bottomHeight: s.bottomHeight,
  bottomTab: s.bottomTab,
  theme: s.theme,
  themeMode: s.themeMode,
  view: s.view,
});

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
      robust: {},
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
      themeMode: "light",
      profile: null,
      fullscreenChart: false,
      shortcutsOpen: false,
      saveDialogOpen: false,
      customSpecs: {},

      setView: (view) => set({ view }),
      setConfig: (patch) =>
        set((s) => {
          // Any manual change to a preset-controlled field detaches the active preset label.
          const keepPreset = Object.keys(patch).every((k) => k === "activePreset" || k === "symbol" || k === "timeframe" || k === "start" || k === "end" || k === "strategy" || k === "params");
          return { config: { ...s.config, ...patch, activePreset: "activePreset" in patch ? patch.activePreset ?? null : keepPreset ? s.config.activePreset : null } };
        }),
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
        set({ theme, themeMode: get().themeMode === "system" ? "system" : theme });
      },
      setThemeMode: (themeMode) => set({ themeMode }),
      setProfile: (profile) => set({ profile }),
      setFullscreenChart: (fullscreenChart) => set({ fullscreenChart }),
      setShortcutsOpen: (shortcutsOpen) => set({ shortcutsOpen }),
      setSaveDialogOpen: (saveDialogOpen) => set({ saveDialogOpen }),

      recordRobust: (key, results) => {
        if (!key) return;
        set((s) => {
          const { [key]: current, ...others } = s.robust;
          return { robust: { ...Object.fromEntries(Object.entries(others).slice(-MAX_ROBUST_RUNS + 1)), [key]: { ...current, ...results } } };
        });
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
          set((st) => ({ result, running: false, runId: st.runId + 1, profile: result.profile }));
          get().log("backtest", result.log);
          const breakers = (result.events ?? []).filter((ev) => BREAKER_EVENTS.has(ev.kind));
          if (breakers.length) {
            const tr2 = i18n();
            const { notify } = await import("../lib/notify");
            void notify("breakers", tr2.t("notifications.messages.breaker"), tr2.t("notifications.messages.breakerBody", {
              symbol: result.request.symbol, strategy: tr2.strategyName(result.strategy.id, result.strategy.name), n: breakers.length,
            }));
          }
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
      version: PERSIST_VERSION,
      storage: createJSONStorage(() => (windowMode === "main" ? localStorage : windowStorage)),
      migrate: (persisted) => persisted as AppState,
      // New config keys get their defaults when an older workspace is loaded; the
      // theme follows the value shared by all windows when there is one.
      merge: (persisted, current) => {
        const p = (persisted ?? {}) as Partial<AppState>;
        return { ...current, ...p, ...(readGlobalTheme() ?? {}), config: { ...defaultConfig, ...(p.config ?? {}) } };
      },
      partialize: partializeWorkspace,
      onRehydrateStorage: () => (state) => {
        if (state) document.documentElement.dataset.theme = state.theme;
      },
    },
  ),
);

/** Persisted form of this window's analysis state, used to seed a new workspace window. */
export function workspaceSnapshot() {
  return { state: partializeWorkspace(useApp.getState()), version: PERSIST_VERSION };
}
