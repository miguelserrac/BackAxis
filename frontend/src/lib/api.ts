import { i18n, useI18n } from "../i18n";
import { getBackendUrl } from "./tauri";
import type {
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
              ? body.detail.map((d: { msg: string; loc?: string[] }) => `${d.loc?.slice(-1)[0] ?? ""}: ${d.msg}`).join("; ")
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

export const api = {
  baseUrl: base,
  health: () =>
    request<{ status: string; version: string; uptime_s: number; db_path: string; python: string }>("/api/health", {
      timeoutMs: 2500,
    }),
  strategies: () => request<StrategyInfo[]>("/api/strategies"),
  searchSymbols: (q: string, signal?: AbortSignal) =>
    request<SymbolHit[]>(`/api/symbols/search?q=${encodeURIComponent(q)}`, { signal, timeoutMs: 8000 }),
  backtest: (req: BacktestRequest) => post<BacktestResult>("/api/backtest", req),
  compare: (runs: BacktestRequest[]) => post<CompareResult>("/api/compare", { runs }),
  optimize: (base: BacktestRequest, x: GridAxis, y: GridAxis | null, metric: string) =>
    post<OptimizeResult>("/api/optimize", { base, x, y, metric }),
  cache: () => request<{ series: CachedSeries[]; db_size_bytes: number; db_path: string }>("/api/cache"),
  refreshSeries: (symbol: string, timeframe: string) => post<{ rows: number }>("/api/cache/refresh", { symbol, timeframe }),
  deleteSeries: (symbol: string, timeframe?: string) =>
    request<{ deleted_rows: number }>(
      `/api/cache/series?symbol=${encodeURIComponent(symbol)}${timeframe ? `&timeframe=${timeframe}` : ""}`,
      { method: "DELETE" },
    ),
  clearCache: () => request<{ ok: boolean }>("/api/cache", { method: "DELETE" }),
  importCsv: (name: string, content: string) =>
    post<{ symbol: string; timeframe: string; rows: number; start: string; end: string }>("/api/import/csv", {
      name,
      content,
    }),
  savedBacktests: () => request<SavedBacktest[]>("/api/backtests"),
  saveBacktest: (name: string, req: BacktestRequest, summary: Record<string, unknown>) =>
    post<{ id: number }>("/api/backtests", { name, request: req, summary }),
  deleteBacktest: (id: number) => request<{ ok: boolean }>(`/api/backtests/${id}`, { method: "DELETE" }),
  settings: () => request<Settings>("/api/settings"),
  updateSettings: (values: Partial<Settings>) =>
    request<Settings>("/api/settings", { method: "PUT", body: JSON.stringify(values) }),
  resetSettings: () => post<Settings>("/api/settings/reset", {}),
};
