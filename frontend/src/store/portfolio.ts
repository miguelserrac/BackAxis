import { create } from "zustand";
import { persist } from "zustand/middleware";
import { i18n } from "../i18n";
import { api } from "../lib/api";
import type { PortfolioRequest, PortfolioResult } from "../lib/types";
import { useApp } from "./app";

export interface PortfolioAsset {
  id: number;
  symbol: string;
  /** Target weight in percent (manual weighting only). */
  weight: number;
  /** Native currency override ("" or undefined = detected from the ticker). */
  currency?: string;
}

export type Weighting = PortfolioRequest["weighting"];

interface PortfolioData {
  assets: PortfolioAsset[];
  weighting: Weighting;
  rebalance: PortfolioRequest["rebalance"];
  threshold: number;
  volLookback: number;
  benchmark: string;
  baseCurrency: string;
  result: PortfolioResult | null;
  running: boolean;
}

interface PortfolioActions {
  set: (p: Partial<PortfolioData>) => void;
  setWeighting: (w: Weighting) => void;
  updateAsset: (id: number, patch: Partial<Omit<PortfolioAsset, "id">>) => void;
  addAsset: () => void;
  removeAsset: (id: number) => void;
  normalizeWeights: () => void;
}

export const MAX_ASSETS = 25;
export const BASE_CURRENCIES = ["auto", "USD", "EUR", "GBP", "CHF", "JPY", "CAD", "AUD"] as const;
/** Native currencies offered per asset ("" = detected from the ticker). */
export const ASSET_CURRENCIES = ["", "USD", "EUR", "GBP", "CHF", "JPY", "CAD", "AUD", "HKD", "USDT"] as const;

/** Distinct, representative assets offered by "Add asset" (first one not already in the basket). */
const SUGGESTIONS = ["SPY", "QQQ", "TLT", "GLD", "BTC/USDT", "IWM", "EFA", "EEM", "VNQ", "ETH/USDT", "IEF", "DBC"];

const DEFAULT_ASSETS: PortfolioAsset[] = [
  { id: 1, symbol: "SPY", weight: 40 },
  { id: 2, symbol: "QQQ", weight: 30 },
  { id: 3, symbol: "GLD", weight: 20 },
  { id: 4, symbol: "BTC/USDT", weight: 10 },
];

export const symbolKey = (s: string) => s.trim().toUpperCase();

/** Upper-cased tickers that appear more than once in the basket. */
export function duplicateSymbols(assets: PortfolioAsset[]): Set<string> {
  const seen = new Set<string>();
  const dup = new Set<string>();
  for (const a of assets) {
    const k = symbolKey(a.symbol);
    if (!k) continue;
    if (seen.has(k)) dup.add(k);
    seen.add(k);
  }
  return dup;
}

export const weightTotal = (assets: PortfolioAsset[]) => assets.reduce((s, a) => s + (Number.isFinite(a.weight) ? a.weight : 0), 0);
export const isFullAllocation = (total: number) => Math.abs(total - 100) < 0.05;

/**
 * Scale weights to add up to exactly 100 with one decimal (largest-remainder
 * rounding, so 3 × 33.3 becomes 33.4 / 33.3 / 33.3). Zero totals become equal weights.
 */
export function normalizeTo100(weights: number[]): number[] {
  if (!weights.length) return [];
  const clean = weights.map((w) => (Number.isFinite(w) && w > 0 ? w : 0));
  const total = clean.reduce((a, b) => a + b, 0);
  const shares = total > 0 ? clean.map((w) => (w / total) * 1000) : clean.map(() => 1000 / clean.length);
  const floors = shares.map(Math.floor);
  let left = 1000 - floors.reduce((a, b) => a + b, 0);
  const order = shares.map((s, i) => [s - floors[i], i] as const).sort((a, b) => b[0] - a[0]);
  for (const [, i] of order) {
    if (left <= 0) break;
    floors[i] += 1;
    left -= 1;
  }
  return floors.map((t) => t / 10);
}

const withWeights = (assets: PortfolioAsset[], weights: number[]) => assets.map((a, i) => ({ ...a, weight: weights[i] }));

/** Persisted baskets from older versions: unique ids, no duplicated tickers, finite weights. */
function sanitize(assets: unknown): PortfolioAsset[] {
  if (!Array.isArray(assets)) return DEFAULT_ASSETS;
  const seen = new Set<string>();
  const out: PortfolioAsset[] = [];
  for (const raw of assets as Partial<PortfolioAsset>[]) {
    const symbol = typeof raw?.symbol === "string" ? raw.symbol.trim() : "";
    const k = symbolKey(symbol);
    if (!k || seen.has(k)) continue;
    seen.add(k);
    out.push({ id: out.length + 1, symbol, weight: Number.isFinite(raw.weight) ? Math.max(0, Number(raw.weight)) : 0, currency: raw.currency || undefined });
  }
  return out.length ? out.slice(0, MAX_ASSETS) : DEFAULT_ASSETS;
}

const nextId = (assets: PortfolioAsset[]) => assets.reduce((m, a) => Math.max(m, a.id), 0) + 1;

export const usePortfolio = create<PortfolioData & PortfolioActions>()(
  persist(
    (set, get) => ({
      assets: DEFAULT_ASSETS,
      weighting: "inverse_vol",
      rebalance: "monthly",
      threshold: 5,
      volLookback: 60,
      benchmark: "SPY",
      baseCurrency: "auto",
      result: null,
      running: false,
      set,
      setWeighting: (weighting) => {
        const { assets } = get();
        // Entering manual mode always starts from a full allocation.
        const fix = weighting === "manual" && !isFullAllocation(weightTotal(assets));
        set({ weighting, ...(fix ? { assets: withWeights(assets, normalizeTo100(assets.map((a) => a.weight))) } : {}) });
      },
      updateAsset: (id, patch) => set({ assets: get().assets.map((a) => (a.id === id ? { ...a, ...patch } : a)) }),
      addAsset: () => {
        const { assets } = get();
        if (assets.length >= MAX_ASSETS) return;
        const used = new Set(assets.map((a) => symbolKey(a.symbol)));
        const symbol = SUGGESTIONS.find((s) => !used.has(s)) ?? "";
        const full = isFullAllocation(weightTotal(assets));
        const next = [...assets, { id: nextId(assets), symbol, weight: 0 }];
        // Keep a full allocation full: the newcomer gets an equal share and the rest scale down.
        const weights = full || !assets.length ? normalizeTo100([...assets.map((a) => a.weight * assets.length), 100]) : next.map((a) => a.weight);
        set({ assets: withWeights(next, weights) });
      },
      removeAsset: (id) => {
        const { assets } = get();
        const full = isFullAllocation(weightTotal(assets));
        const next = assets.filter((a) => a.id !== id);
        set({ assets: full && next.length ? withWeights(next, normalizeTo100(next.map((a) => a.weight))) : next });
      },
      normalizeWeights: () => {
        const { assets } = get();
        set({ assets: withWeights(assets, normalizeTo100(assets.map((a) => a.weight))) });
      },
    }),
    {
      name: "backaxis-portfolio",
      version: 1,
      // v0 baskets could hold the same ticker twice and colliding row ids.
      migrate: (persisted) => {
        const p = (persisted ?? {}) as Partial<PortfolioData>;
        return { ...p, assets: sanitize(p.assets) } as PortfolioData & PortfolioActions;
      },
      partialize: (s) => ({
        assets: s.assets,
        weighting: s.weighting,
        rebalance: s.rebalance,
        threshold: s.threshold,
        volLookback: s.volLookback,
        benchmark: s.benchmark,
        baseCurrency: s.baseCurrency,
      }),
    },
  ),
);

/** Why the basket cannot run yet (null when it can). */
export function basketProblem(assets: PortfolioAsset[]): "empty" | "duplicates" | "noSymbol" | "zeroWeights" | null {
  if (!assets.length) return "empty";
  if (assets.some((a) => !a.symbol.trim())) return "noSymbol";
  if (duplicateSymbols(assets).size) return "duplicates";
  if (usePortfolio.getState().weighting === "manual" && weightTotal(assets) <= 0) return "zeroWeights";
  return null;
}

/** Run the basket with the top-bar timeframe and date range (button, Ctrl+R and F5). */
export async function runPortfolio() {
  const s = usePortfolio.getState();
  const { config, toast, log, engine } = useApp.getState();
  const tr = i18n();
  if (s.running || engine !== "online") return;
  const problem = basketProblem(s.assets);
  if (problem) {
    toast({ kind: "error", title: tr.t("portfolio.failed"), body: tr.t(`portfolio.problems.${problem}`) });
    return;
  }
  s.set({ running: true });
  try {
    const res = await api.portfolio({
      symbols: s.assets.map((a) => a.symbol.trim()),
      // Manual weights are sent normalized, so the request always describes a 100 % allocation.
      weights: s.weighting === "manual" ? normalizeTo100(s.assets.map((a) => a.weight)) : null,
      weighting: s.weighting,
      rebalance: s.rebalance,
      threshold_pct: s.threshold,
      vol_lookback: s.volLookback,
      timeframe: portfolioTimeframe(config.timeframe),
      start: config.start || null,
      end: config.end || null,
      initial_capital: config.initialCapital,
      commission_pct: config.commissionPct,
      slippage_pct: config.slippagePct,
      benchmark: s.benchmark.trim() || null,
      base_currency: s.baseCurrency || "auto",
      currencies: Object.fromEntries(s.assets.filter((a) => a.currency?.trim()).map((a) => [symbolKey(a.symbol), a.currency!.trim().toUpperCase()])),
      price_adjustment: config.priceAdjustment,
    });
    usePortfolio.getState().set({ result: res, running: false });
    log("data", res.log);
    const fxFailed = (res.warnings ?? []).filter((w) => w.code === "fx_failed");
    if (fxFailed.length) toast({ kind: "error", title: tr.t("robust.fx.warningTitle"), body: fxFailed.map((w) => w.message ?? w.symbol).join(" · ") });
  } catch (e) {
    usePortfolio.getState().set({ running: false });
    toast({ kind: "error", title: tr.t("portfolio.failed"), body: (e as Error).message });
  }
}

/** Portfolios run on daily or weekly bars; intraday ribbon timeframes fall back to daily. */
export const portfolioTimeframe = (tf: string): "1d" | "1wk" => (tf === "1wk" ? "1wk" : "1d");
