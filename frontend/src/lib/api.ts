import { i18n, useI18n } from "../i18n";
import { notifyData, useSync, type DataTopic } from "../store/sync";
import { getBackendUrl } from "./tauri";
import type {
  AssetProfile,
  BuilderCatalog,
  BuilderSpec,
  CostSensitivityResult,
  CustomStrategy,
  IndicatorsResult,
  McpSettingsPatch,
  McpStatus,
  MonteCarloResult,
  PortfolioRequest,
  PortfolioResult,
  UserStrategiesInfo,
  Watchlist,
  WalkForwardResult,
  BacktestRequest,
  BacktestResult,
  CachedSeries,
  CompareResult,
  GridAxis,
  JobStatus,
  NotifyEvent,
  PaperJournal,
  PaperTradeInput,
  QualityReport,
  Reproducibility,
  ScanResult,
  OptimizeResult,
  SavedBacktest,
  Settings,
  StrategyInfo,
  SymbolHit,
  TrialScope,
} from "./types";

let basePromise: Promise<string> | null = null;
const base = () => (basePromise ??= getBackendUrl());

/** Forget the cached engine URL (the shell restarted the engine, possibly on another port). */
export function resetBackendUrl(url?: string) {
  basePromise = url ? Promise.resolve(url) : null;
}

export class ApiError extends Error {
  constructor(
    message: string,
    public status: number,
    /** The run was cancelled on request (HTTP 409 from a job endpoint). */
    public cancelled = false,
    /** The provider was unreachable and no local data could be used. */
    public offline = false,
  ) {
    super(message);
  }
}

/** Short random id for a long-running job (sent as ?job_id=, used to cancel it). */
export const newJobId = () => Math.random().toString(36).slice(2, 10) + Date.now().toString(36);
const withJob = (path: string, jobId?: string) => (jobId ? `${path}${path.includes("?") ? "&" : "?"}job_id=${encodeURIComponent(jobId)}` : path);

async function request<T>(path: string, init?: RequestInit & { timeoutMs?: number; raw?: boolean }): Promise<T> {
  const url = (await base()) + path;
  const ctrl = new AbortController();
  const timer = setTimeout(() => ctrl.abort(), init?.timeoutMs ?? 180_000);
  try {
    const res = await fetch(url, {
      ...init,
      signal: init?.signal ?? ctrl.signal,
      // The engine translates its log lines and error messages to the UI language.
      headers: { "Content-Type": "application/json", "Accept-Language": useI18n.getState().lang, ...(init?.headers ?? {}) },
    });
    if (!res.ok) {
      let detail = res.statusText;
      let cancelled = false;
      let offline = false;
      try {
        const body = await res.json();
        cancelled = body.cancelled === true;
        offline = body.offline === true;
        detail =
          typeof body.detail === "string"
            ? body.detail
            : Array.isArray(body.detail)
              ? body.detail
                  .map((d: { msg: string; loc?: (string | number)[] }) => `${(d.loc ?? []).filter((x) => typeof x === "string" && !String(x).startsWith("function")).slice(-1)[0] ?? ""}: ${d.msg.replace(/^Value error, /, "")}`)
                  .join("; ")
              : JSON.stringify(body);
      } catch {
        /* non-JSON error */
      }
      throw new ApiError(detail, res.status, cancelled, offline);
    }
    if (init?.raw) return (await res.arrayBuffer()) as T;
    return (await res.json()) as T;
  } catch (err) {
    if (err instanceof ApiError) throw err;
    if ((err as Error).name === "AbortError") throw new ApiError(i18n().t("errors.timeout"), 0);
    throw new ApiError(i18n().t("errors.unreachable"), 0);
  } finally {
    clearTimeout(timer);
  }
}

const post = <T>(path: string, body: unknown) => request<T>(path, { method: "POST", body: JSON.stringify(body) });

/** Requests that change the counter of trials, which this window also shows. */
const counting = <T>(p: Promise<T>): Promise<T> =>
  notifying(p, "trials").then((v) => {
    useSync.getState().bump("trials");
    return v;
  });

/** Mutations of shared engine data notify the other windows once they succeed. */
const notifying = <T>(p: Promise<T>, ...topics: DataTopic[]): Promise<T> =>
  p.then((r) => {
    notifyData(...topics);
    return r;
  });

export const api = {
  baseUrl: base,
  health: () =>
    request<{ status: string; version: string; uptime_s: number; db_path: string; schema_version?: number; offline?: boolean }>("/api/health", {
      timeoutMs: 2500,
    }),
  strategies: () => request<StrategyInfo[]>("/api/strategies"),
  searchSymbols: (q: string, signal?: AbortSignal) =>
    request<SymbolHit[]>(`/api/symbols/search?q=${encodeURIComponent(q)}`, { signal, timeoutMs: 8000 }),
  backtest: (req: BacktestRequest) => counting(notifying(post<BacktestResult>("/api/backtest", req), "cache")),
  run: (ref: string) => request<BacktestResult>(`/api/runs/${encodeURIComponent(ref)}`, { timeoutMs: 20_000 }),
  compare: (runs: BacktestRequest[]) => post<CompareResult>("/api/compare", { runs }),
  optimize: (base: BacktestRequest, x: GridAxis, y: GridAxis | null, metric: string, jobId?: string) =>
    counting(request<OptimizeResult>(withJob("/api/optimize", jobId), { method: "POST", body: JSON.stringify({ base, x, y, metric }), timeoutMs: 1_800_000 })),
  trials: (scope: TrialScope) => request<{ trials: number }>(`/api/trials?${new URLSearchParams({ ...scope })}`, { timeoutMs: 10_000 }),
  resetTrials: (scope: TrialScope) =>
    counting(request<{ deleted: number }>(`/api/trials?${new URLSearchParams({ ...scope })}`, { method: "DELETE" })),
  cache: () => request<{ series: CachedSeries[]; db_size_bytes: number; db_path: string; schema_version?: number; offline?: boolean }>("/api/cache"),
  refreshSeries: (symbol: string, timeframe: string) =>
    notifying(post<{ rows: number; offline?: boolean }>("/api/cache/refresh", { symbol, timeframe }), "cache"),
  deleteSeries: (symbol: string, timeframe?: string) =>
    notifying(
      request<{ deleted_rows: number }>(
        `/api/cache/series?symbol=${encodeURIComponent(symbol)}${timeframe ? `&timeframe=${timeframe}` : ""}`,
        { method: "DELETE" },
      ),
      "cache",
    ),
  clearCache: () => notifying(request<{ ok: boolean }>("/api/cache", { method: "DELETE" }), "cache"),
  importCsv: (name: string, content: string) =>
    notifying(
      post<{ symbol: string; timeframe: string; rows: number; start: string; end: string }>("/api/import/csv", {
        name,
        content,
      }),
      "cache",
    ),
  savedBacktests: (withCurve = false) => request<SavedBacktest[]>(`/api/backtests${withCurve ? "?with_curve=true" : ""}`),
  saveBacktest: (name: string, req: BacktestRequest, summary: Record<string, unknown>, tags: string[] = [], notes = "", curve: [number, number][] = [], repro: Partial<Reproducibility> = {}) =>
    notifying(post<{ id: number }>("/api/backtests", { name, request: req, summary, tags, notes, curve, repro }), "snapshots"),
  snapshotDataCheck: () => request<Record<string, { status: "match" | "changed" | "missing" | "unknown"; current_hash?: string }>>("/api/backtests/data-check", { timeoutMs: 30_000 }),
  updateBacktest: (id: number, patch: { name?: string; tags?: string[]; notes?: string }) =>
    notifying(request<{ ok: boolean }>(`/api/backtests/${id}`, { method: "PATCH", body: JSON.stringify(patch) }), "snapshots"),
  walkForward: (base: BacktestRequest, x: GridAxis, y: GridAxis | null, metric: string, folds: number, train_ratio: number, mode: "rolling" | "anchored", jobId?: string) =>
    request<WalkForwardResult>(withJob("/api/walkforward", jobId), {
      method: "POST",
      body: JSON.stringify({ base, x, y, metric, folds, train_ratio, mode }),
      timeoutMs: 1_800_000,
    }),
  costSensitivity: (req: BacktestRequest, jobId?: string) =>
    request<CostSensitivityResult>(withJob("/api/cost-sensitivity", jobId), { method: "POST", body: JSON.stringify(req), timeoutMs: 600_000 }),
  monteCarlo: (base: BacktestRequest, iterations: number, method: string, ruin_threshold_pct: number, jobId?: string, seed: number | null = null) =>
    request<MonteCarloResult>(withJob("/api/montecarlo", jobId), {
      method: "POST",
      body: JSON.stringify({ base, iterations, method, ruin_threshold_pct, seed }),
      timeoutMs: 600_000,
    }),
  scan: (body: { symbols: string[]; watchlist_id: number | null; strategies: { strategy: string; params: Record<string, unknown>; custom_spec?: unknown }[]; timeframe: string; lookback_bars: number; price_adjustment?: string; direction?: string }, jobId?: string) =>
    notifying(request<ScanResult>(withJob("/api/scanner", jobId), { method: "POST", body: JSON.stringify(body), timeoutMs: 900_000 }), "cache"),
  paper: () => request<PaperJournal>("/api/paper"),
  savePaperTrade: (t: Partial<PaperTradeInput>, id?: number) =>
    notifying(
      id ? request<{ id: number }>(`/api/paper/${id}`, { method: "PUT", body: JSON.stringify(t) }) : post<{ id: number }>("/api/paper", t),
      "paper",
    ),
  deletePaperTrade: (id: number) => notifying(request<{ ok: boolean }>(`/api/paper/${id}`, { method: "DELETE" }), "paper"),
  paperCsv: async () => {
    const buf = await request<ArrayBuffer>("/api/paper/export.csv", { raw: true });
    return new TextDecoder().decode(buf);
  },
  notify: (event: NotifyEvent, title: string, body: string) => post<{ queued: boolean }>("/api/notify", { event, title, body }),
  notifyTest: (channel: "discord" | "telegram" | "all" = "all") =>
    post<{ results: Record<string, string>; configured: Record<string, boolean> }>("/api/notify/test", { channel }),
  job: (id: string) => request<JobStatus>(`/api/jobs/${encodeURIComponent(id)}`, { timeoutMs: 5000 }),
  cancelJob: (id: string) => post<JobStatus>(`/api/jobs/${encodeURIComponent(id)}/cancel`, {}),
  quality: (key: string, timeframe: string, extremeSigma?: number) =>
    request<QualityReport>(
      `/api/cache/quality?symbol=${encodeURIComponent(key)}&timeframe=${timeframe}${extremeSigma ? `&extreme_sigma=${extremeSigma}` : ""}`,
      { timeoutMs: 30_000 },
    ),
  diagnosticsBundle: () => request<ArrayBuffer>("/api/diagnostics/bundle", { raw: true, timeoutMs: 60_000 }),
  diagnosticsEnvironment: () => request<Record<string, unknown>>("/api/diagnostics/environment", { timeoutMs: 10_000 }),
  portfolio: (req: PortfolioRequest) => post<PortfolioResult>("/api/portfolio", req),
  indicators: (symbol: string, timeframe: string, start: string | null, end: string | null, items: { type: string; params?: Record<string, unknown> }[]) =>
    post<IndicatorsResult>("/api/indicators", { symbol, timeframe, start, end, items }),
  assetProfile: (symbol: string) => request<AssetProfile>(`/api/assets/profile?symbol=${encodeURIComponent(symbol)}`, { timeoutMs: 5000 }),
  builderCatalog: () => request<BuilderCatalog>("/api/builder/catalog"),
  validateSpec: (spec: BuilderSpec) => post<{ ok: boolean; spec: BuilderSpec }>("/api/builder/validate", spec),
  customStrategies: () => request<CustomStrategy[]>("/api/custom-strategies"),
  createCustomStrategy: (name: string, spec: BuilderSpec) => notifying(post<{ id: number }>("/api/custom-strategies", { name, spec }), "strategies"),
  updateCustomStrategy: (id: number, name: string, spec: BuilderSpec) =>
    notifying(request<{ id: number }>(`/api/custom-strategies/${id}`, { method: "PUT", body: JSON.stringify({ name, spec }) }), "strategies"),
  deleteCustomStrategy: (id: number) => notifying(request<{ ok: boolean }>(`/api/custom-strategies/${id}`, { method: "DELETE" }), "strategies"),
  userStrategies: () => request<UserStrategiesInfo>("/api/user-strategies"),
  reloadUserStrategies: () => notifying(post<UserStrategiesInfo>("/api/user-strategies/reload", {}), "strategies"),
  watchlists: () => request<Watchlist[]>("/api/watchlists"),
  saveWatchlist: (name: string, symbols: string[], id?: number) =>
    notifying(
      id ? request<{ id: number }>(`/api/watchlists/${id}`, { method: "PUT", body: JSON.stringify({ name, symbols }) }) : post<{ id: number }>("/api/watchlists", { name, symbols }),
      "watchlists",
    ),
  deleteWatchlist: (id: number) => notifying(request<{ ok: boolean }>(`/api/watchlists/${id}`, { method: "DELETE" }), "watchlists"),
  refreshWatchlist: (id: number, timeframe: string, jobId?: string) =>
    notifying(
      request<{ results: { symbol: string; ok: boolean; rows?: number; error?: string }[]; offline?: boolean }>(
        withJob(`/api/watchlists/${id}/refresh?timeframe=${timeframe}`, jobId),
        { method: "POST", body: "{}", timeoutMs: 900_000 },
      ),
      "cache",
    ),
  backup: () => request<Record<string, unknown>>("/api/backup"),
  restore: (data: Record<string, unknown>, replace: boolean) =>
    notifying(post<Record<string, number>>("/api/restore", { data, replace }), "cache", "watchlists", "snapshots", "strategies", "settings"),
  deleteBacktest: (id: number) => notifying(request<{ ok: boolean }>(`/api/backtests/${id}`, { method: "DELETE" }), "snapshots"),
  settings: () => request<Settings>("/api/settings"),
  updateSettings: (values: Partial<Settings>) =>
    notifying(request<Settings>("/api/settings", { method: "PUT", body: JSON.stringify(values) }), "settings"),
  resetSettings: () => notifying(post<Settings>("/api/settings/reset", {}), "settings"),
  mcpStatus: () => request<McpStatus>("/api/mcp/status", { timeoutMs: 5000 }),
  updateMcp: (patch: McpSettingsPatch) =>
    notifying(request<McpStatus>("/api/mcp/settings", { method: "PUT", body: JSON.stringify(patch) }), "mcp"),
  regenerateMcpToken: () => notifying(post<McpStatus>("/api/mcp/token", {}), "mcp"),
  /** Server-sent events of the engine (MCP runs, settings and activity). */
  eventsUrl: async () => (await base()) + "/api/events",
};
