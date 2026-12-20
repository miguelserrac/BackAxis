import { i18n, useI18n } from "../i18n";
import { notifyData, type DataTopic } from "../store/sync";
import { getBackendUrl } from "./tauri";
import type {
  AssetProfile,
  BuilderCatalog,
  BuilderSpec,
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
  OptimizeResult,
  SavedBacktest,
  Settings,
  StrategyInfo,
  SymbolHit,
} from "./types";

let basePromise: Promise<string> | null = null;
const base = () => (basePromise ??= getBackendUrl());

export class ApiError extends Error {
  constructor(
    message: string,
    public status: number,
  ) {
    super(message);
  }
}

async function request<T>(path: string, init?: RequestInit & { timeoutMs?: number }): Promise<T> {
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
      try {
        const body = await res.json();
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
      throw new ApiError(detail, res.status);
    }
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

/** Mutations of shared engine data notify the other windows once they succeed. */
const notifying = <T>(p: Promise<T>, ...topics: DataTopic[]): Promise<T> =>
  p.then((r) => {
    notifyData(...topics);
    return r;
  });

export const api = {
  baseUrl: base,
  health: () =>
    request<{ status: string; version: string; uptime_s: number; db_path: string; python: string }>("/api/health", {
      timeoutMs: 2500,
    }),
  strategies: () => request<StrategyInfo[]>("/api/strategies"),
  searchSymbols: (q: string, signal?: AbortSignal) =>
    request<SymbolHit[]>(`/api/symbols/search?q=${encodeURIComponent(q)}`, { signal, timeoutMs: 8000 }),
  backtest: (req: BacktestRequest) => notifying(post<BacktestResult>("/api/backtest", req), "cache"),
  run: (ref: string) => request<BacktestResult>(`/api/runs/${encodeURIComponent(ref)}`, { timeoutMs: 20_000 }),
  compare: (runs: BacktestRequest[]) => post<CompareResult>("/api/compare", { runs }),
  optimize: (base: BacktestRequest, x: GridAxis, y: GridAxis | null, metric: string) =>
    post<OptimizeResult>("/api/optimize", { base, x, y, metric }),
  cache: () => request<{ series: CachedSeries[]; db_size_bytes: number; db_path: string }>("/api/cache"),
  refreshSeries: (symbol: string, timeframe: string) => notifying(post<{ rows: number }>("/api/cache/refresh", { symbol, timeframe }), "cache"),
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
  saveBacktest: (name: string, req: BacktestRequest, summary: Record<string, unknown>, tags: string[] = [], notes = "", curve: [number, number][] = []) =>
    notifying(post<{ id: number }>("/api/backtests", { name, request: req, summary, tags, notes, curve }), "snapshots"),
  updateBacktest: (id: number, patch: { name?: string; tags?: string[]; notes?: string }) =>
    notifying(request<{ ok: boolean }>(`/api/backtests/${id}`, { method: "PATCH", body: JSON.stringify(patch) }), "snapshots"),
  walkForward: (base: BacktestRequest, x: GridAxis, y: GridAxis | null, metric: string, folds: number, train_ratio: number, mode: "rolling" | "anchored") =>
    post<WalkForwardResult>("/api/walkforward", { base, x, y, metric, folds, train_ratio, mode }),
  monteCarlo: (base: BacktestRequest, iterations: number, method: string, ruin_threshold_pct: number) =>
    post<MonteCarloResult>("/api/montecarlo", { base, iterations, method, ruin_threshold_pct }),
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
  refreshWatchlist: (id: number, timeframe: string) =>
    notifying(
      post<{ results: { symbol: string; ok: boolean; rows?: number; error?: string }[] }>(`/api/watchlists/${id}/refresh?timeframe=${timeframe}`, {}),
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
