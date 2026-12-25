/**
 * Robustness report: grades of each test and the requests that run the pending ones.
 * Shared by the Robustness tab and the HTML/PDF tearsheet. The limits are documented in
 * docs/methodology.md.
 */
import type { I18n } from "../i18n";
import { useApp } from "../store/app";
import { api } from "./api";
import { fmt } from "./format";
import type { BacktestResult, CostSensitivityResult, GridAxis, MonteCarloResult, OptimizeResult, ParamSpec, RobustResults, WalkForwardResult } from "./types";

export const TESTS = ["trades", "oos", "walkforward", "dsr", "pbo", "costs", "montecarlo"] as const;
export type TestId = (typeof TESTS)[number];
/** `none` is a test that ran without a conclusion; `pending` one that did not run. */
export type Grade = "good" | "caution" | "bad" | "none" | "pending";

export interface RobustTest {
  id: TestId;
  grade: Grade;
  text: string;
}

type Outcome = { grade: Exclude<Grade, "pending">; vars?: Record<string, string> };

/** Grade of a value where higher is better; both limits belong to the better side. */
const atLeast = (v: number, good: number, caution: number): "good" | "caution" | "bad" => (v >= good ? "good" : v >= caution ? "caution" : "bad");
const pct = (v: number, digits = 1) => fmt.pct(v, digits, false);

function outcome(id: TestId, r: BacktestResult, results: RobustResults): Outcome | null {
  switch (id) {
    case "trades":
      return { grade: atLeast(r.metrics.total_trades, 100, 30), vars: { n: fmt.int(r.metrics.total_trades) } };
    case "oos": {
      const oos = r.split ? { sharpe: r.split.oos.sharpe, time: r.split.time } : results.oos;
      if (!oos) return null;
      return oos.sharpe === null ? { grade: "none" } : { grade: atLeast(oos.sharpe, 0.5, 0), vars: { v: fmt.num(oos.sharpe), date: fmt.date(oos.time) } };
    }
    case "walkforward": {
      const w = results.walkforward;
      if (!w) return null;
      return w.wfe_pct === null ? { grade: "none" } : { grade: atLeast(w.wfe_pct, 50, 25), vars: { v: pct(w.wfe_pct), n: fmt.int(w.folds) } };
    }
    case "dsr": {
      const d = results.dsr;
      if (d === undefined) return null;
      return d === null ? { grade: "none" } : { grade: atLeast(d.probability, 0.95, 0.8), vars: { v: pct(d.probability * 100), n: fmt.int(d.trials) } };
    }
    case "pbo": {
      const p = results.pbo;
      if (p === undefined) return null;
      if (p === null) return { grade: "none" };
      return { grade: p.probability <= 0.2 ? "good" : p.probability <= 0.5 ? "caution" : "bad", vars: { v: pct(p.probability * 100) } };
    }
    case "costs": {
      if (!results.costs) return null;
      const at = (k: number) => results.costs?.rows.find((x) => x.multiplier === k)?.total_return_pct ?? null;
      const [base, twice] = [at(1), at(2)];
      if (results.costs.zero_costs || base === null || twice === null) return { grade: "none" };
      return { grade: twice <= 0 ? "bad" : twice < base / 2 ? "caution" : "good", vars: { v: fmt.pct(twice, 1), base: fmt.pct(base, 1) } };
    }
    case "montecarlo": {
      const m = results.montecarlo;
      if (!m) return null;
      const p = m.prob_ruin_pct;
      return { grade: p < 5 ? "good" : p <= 20 ? "caution" : "bad", vars: { v: pct(p), thr: pct(m.ruin_threshold_pct, 0), n: fmt.int(m.iterations) } };
    }
  }
}

/** Every test for a run, given the results recorded with its key. */
export function robustnessTests(r: BacktestResult, results: RobustResults | undefined, { t }: Pick<I18n, "t">): RobustTest[] {
  return TESTS.map((id) => {
    const o = outcome(id, r, results ?? {});
    return o ? { id, grade: o.grade, text: t(`robustness.tests.${id}.${o.grade}`, o.vars) } : { id, grade: "pending", text: t("robustness.pending") };
  });
}

export function costVerdict(res: CostSensitivityResult, { t }: Pick<I18n, "t">): string {
  if (res.zero_costs) return t("costs.zero");
  const k = res.stops_winning_at;
  if (k === null) return t("costs.survives", { k: fmt.num(res.rows[res.rows.length - 1].multiplier, 0) });
  return k === 0 ? t("costs.breaksFree") : k === 1 ? t("costs.breaksNow") : t("costs.breaks", { k: fmt.num(k, 0) });
}

export const costCase = (k: number, { t }: Pick<I18n, "t">) => (k === 0 ? t("costs.without") : k === 1 ? t("costs.current") : t("costs.times", { k: fmt.num(k, 0) }));

// ------------------------------------------------------------ recorded results

export const monteCarloResult = (r: MonteCarloResult): RobustResults => ({
  montecarlo: { prob_ruin_pct: r.prob_ruin_pct, ruin_threshold_pct: r.ruin_threshold_pct, iterations: r.iterations },
});

export const walkForwardResult = (r: WalkForwardResult): RobustResults => ({ walkforward: { wfe_pct: r.wfe_pct, folds: r.folds.length } });

/** A grid tells about its best combination and about the parameters it started from. */
export function recordOptimization(r: OptimizeResult) {
  const { recordRobust } = useApp.getState();
  if (r.best_run_key) recordRobust(r.best_run_key, { dsr: r.dsr, pbo: r.pbo });
  if (r.dsr_base) recordRobust(r.reproducibility.run_key, { dsr: r.dsr_base, pbo: r.pbo });
}

// ---------------------------------------------------------------- pending tests

const round = (v: number) => Math.round(v * 1e6) / 1e6;

/** Up to `n` values around the current one, which is always among them. */
function axisAround(p: ParamSpec, value: number, n: number): GridAxis {
  const unit = p.type === "int" ? 1 : (p.step ?? 0.01);
  const step = round(Math.max(1, Math.round((Math.abs(value) * 0.15) / unit)) * unit);
  const room = (limit: number | null | undefined, sign: number) => (limit === null || limit === undefined ? n : Math.max(0, Math.floor((sign * (limit - value)) / step + 1e-9)));
  const [down, up] = [room(p.min, -1), room(p.max, 1)];
  const above = Math.min(up, n - 1 - Math.min(down, Math.floor(n / 2)));
  const below = Math.min(down, n - 1 - above);
  return { key: p.key, start: round(value - below * step), stop: round(value + above * step), step };
}

/** Grid around the parameters of a run: its first two numeric parameters, or the only one. */
export function gridAround(r: BacktestResult): [GridAxis, GridAxis | null] | null {
  const numeric = r.strategy.params.filter((p) => p.type !== "choice" && typeof r.request.params[p.key] === "number");
  const axis = (p: ParamSpec, n: number) => axisAround(p, Number(r.request.params[p.key]), n);
  if (!numeric.length) return null;
  return numeric.length === 1 ? [axis(numeric[0], 11), null] : [axis(numeric[0], 5), axis(numeric[1], 5)];
}

/** One request that answers one or more tests. `null` when it was cancelled. */
export interface Step {
  tests: TestId[];
  needsGrid: boolean;
  run: (r: BacktestResult, job: <T>(fn: (id: string) => Promise<T>) => Promise<T | null>) => Promise<true | null>;
}

const OOS_RATIO = 0.3;

export const STEPS: Step[] = [
  {
    tests: ["oos"],
    needsGrid: false,
    run: async (r, job) => {
      const out = await job(() => api.backtest({ ...r.request, oos_mode: "ratio", oos_ratio: OOS_RATIO }));
      if (!out) return null;
      // Too few bars for a split: the test ran without a conclusion.
      useApp.getState().recordRobust(out.reproducibility?.run_key, { oos: out.split ? { sharpe: out.split.oos.sharpe, time: out.split.time } : { sharpe: null, time: 0 } });
      return true;
    },
  },
  {
    tests: ["walkforward"],
    needsGrid: true,
    run: async (r, job) => {
      const [x, y] = gridAround(r)!;
      const out = await job((id) => api.walkForward(r.request, x, y, "sharpe", 5, 0.7, "rolling", id));
      if (!out) return null;
      useApp.getState().recordRobust(out.reproducibility.run_key, walkForwardResult(out));
      return true;
    },
  },
  {
    tests: ["dsr", "pbo"],
    needsGrid: true,
    run: async (r, job) => {
      const [x, y] = gridAround(r)!;
      const out = await job((id) => api.optimize(r.request, x, y, "sharpe", id));
      if (!out) return null;
      recordOptimization(out);
      useApp.getState().recordRobust(out.reproducibility.run_key, { dsr: out.dsr_base, pbo: out.pbo });
      return true;
    },
  },
  {
    tests: ["costs"],
    needsGrid: false,
    run: async (r, job) => {
      const out = await job((id) => api.costSensitivity(r.request, id));
      if (!out) return null;
      useApp.getState().recordRobust(out.reproducibility.run_key, { costs: out });
      return true;
    },
  },
  {
    tests: ["montecarlo"],
    needsGrid: false,
    run: async (r, job) => {
      const { mcSeedFixed, mcSeed } = useApp.getState().config;
      const out = await job((id) => api.monteCarlo(r.request, 1000, "trades_bootstrap", 30, id, mcSeedFixed ? mcSeed : null));
      if (!out) return null;
      useApp.getState().recordRobust(out.reproducibility?.run_key, monteCarloResult(out));
      return true;
    },
  },
];
