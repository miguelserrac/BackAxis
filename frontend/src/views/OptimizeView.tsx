import clsx from "clsx";
import { Crosshair, Grid3x3, Play, Route, Sparkles } from "lucide-react";
import { motion } from "motion/react";
import { useEffect, useMemo, useState } from "react";
import { Bar, BarChart, CartesianGrid, Cell, Line, LineChart, ResponsiveContainer, Tooltip, XAxis, YAxis } from "recharts";
import { create } from "zustand";
import { Button } from "../components/ui/Button";
import { Label, NumberInput, Segmented, Select } from "../components/ui/Field";
import { Badge, Card, EmptyState, Skeleton } from "../components/ui/Misc";
import { i18n, useT } from "../i18n";
import { api } from "../lib/api";
import { fmt } from "../lib/format";
import type { CellMetrics, GridAxis, OptimizeCell, OptimizeResult, WalkForwardResult } from "../lib/types";
import { buildRequest, useApp } from "../store/app";
import { PopOutButton } from "../components/windows/PopOutButton";
import { JobProgress } from "../components/ui/JobProgress";
import { TrialCounter } from "../components/optimize/TrialCounter";
import { SkillPanel } from "../components/optimize/SkillPanel";
import { useJob } from "../hooks/useJob";
import { LONG_RUN_MS } from "../lib/constants";
import { recordOptimization, walkForwardResult } from "../lib/robustness";
import { notify } from "../lib/notify";

const METRICS: { value: keyof CellMetrics; f: (v: number | null) => string; diverging: boolean }[] = [
  { value: "sharpe", f: (v) => fmt.num(v), diverging: true },
  { value: "total_return_pct", f: (v) => fmt.pct(v, 1), diverging: true },
  { value: "cagr_pct", f: (v) => fmt.pct(v, 1), diverging: true },
  { value: "alpha_pct", f: (v) => fmt.pct(v, 1), diverging: true },
  { value: "sortino", f: (v) => fmt.num(v), diverging: true },
  { value: "calmar", f: (v) => fmt.num(v), diverging: true },
  { value: "max_drawdown_pct", f: (v) => fmt.pct(v, 1, false), diverging: false },
  { value: "win_rate_pct", f: (v) => fmt.pct(v, 1, false), diverging: false },
  { value: "profit_factor", f: (v) => fmt.num(v), diverging: false },
  { value: "total_trades", f: (v) => fmt.int(v), diverging: false },
];

type Mode = "grid" | "wfa";

const useOpt = create<{
  result: OptimizeResult | null;
  wfa: WalkForwardResult | null;
  running: boolean;
  mode: Mode;
  set: (p: Partial<{ result: OptimizeResult | null; wfa: WalkForwardResult | null; running: boolean; mode: Mode }>) => void;
}>((set) => ({ result: null, wfa: null, running: false, mode: "grid", set }));

/** Diverging red–neutral–green scale around zero, sequential accent otherwise. */
function cellColor(v: number | null, min: number, max: number, diverging: boolean, dark: boolean): string {
  if (v === null) return "transparent";
  if (diverging && min < 0 && max > 0) {
    const t = v >= 0 ? v / max : v / -min;
    const a = 0.12 + Math.min(1, Math.abs(t)) * 0.78;
    return v >= 0 ? `rgba(18, 120, 79, ${a})` : `rgba(184, 58, 50, ${a})`;
  }
  const t = max === min ? 0.5 : (v - min) / (max - min);
  const a = diverging && min < 0 ? 0.12 + (1 - t) * 0.78 : 0.08 + t * 0.8;
  const alpha = dark ? a * 0.9 : a;
  if (diverging) return min >= 0 ? `rgba(18, 120, 79, ${alpha})` : `rgba(184, 58, 50, ${alpha})`;
  return `rgba(var(--accent-rgb), ${alpha})`;
}

function AxisEditor({ label, axis, onChange, options }: { label: string; axis: GridAxis; onChange: (a: GridAxis) => void; options: { value: string; label: string }[] }) {
  const { t } = useT();
  return (
    <div className="rounded-[5px] border border-line bg-surface-2/50 p-2.5">
      <Label>{label}</Label>
      <Select value={axis.key} onChange={(key) => onChange({ ...axis, key })} options={options} />
      <div className="mt-2 grid grid-cols-3 gap-1.5">
        {(["start", "stop", "step"] as const).map((k) => (
          <div key={k}>
            <div className="mb-0.5 text-[10px] text-ink-3">{t(`optimize.${k}`)}</div>
            <NumberInput value={axis[k]} onChange={(v) => onChange({ ...axis, [k]: v })} min={k === "step" ? 0.0001 : undefined} step={k === "step" ? 1 : axis.step} />
          </div>
        ))}
      </div>
    </div>
  );
}

const count = (a: GridAxis) => (a.step > 0 && a.stop >= a.start ? Math.floor((a.stop - a.start) / a.step + 1e-9) + 1 : 0);

function WalkForwardPanel({ wfa, xLabel }: { wfa: WalkForwardResult; xLabel: (k: string) => string }) {
  const { t, tx } = useT();
  const data = wfa.equity.t.map((ts, i) => ({ t: ts, v: wfa.equity.v[i], b: wfa.equity.b[i] }));
  const metricLabel = tx(`optimize.metricLabels.${wfa.metric}`, wfa.metric);
  const m = wfa.metrics;
  const kpis = [
    { l: t("optimizePro.wfe"), v: wfa.wfe_pct === null ? "—" : `${fmt.num(wfa.wfe_pct, 0)}%`, hint: t("optimizePro.wfeHint") },
    { l: t("kpi.return"), v: fmt.pct(m.total_return_pct) },
    { l: t("kpi.cagr"), v: fmt.pct(m.cagr_pct) },
    { l: t("kpi.sharpe"), v: fmt.num(m.sharpe) },
    { l: t("kpi.maxDD"), v: fmt.pct(m.max_drawdown_pct, 2, false) },
    { l: t("kpi.buyHold"), v: fmt.pct(m.benchmark_return_pct) },
  ];
  return (
    <div className="flex h-full min-h-0 flex-col gap-3 p-4">
      <div className="grid shrink-0 grid-cols-6 gap-px overflow-hidden rounded-[6px] border border-line bg-line">
        {kpis.map((k, i) => (
          <motion.div key={k.l} title={k.hint} initial={{ opacity: 0, y: 5 }} animate={{ opacity: 1, y: 0 }} transition={{ delay: i * 0.04 }} className="bg-surface-solid px-3 py-2">
            <div className="truncate text-[11px] text-ink-3">{k.l}</div>
            <div className="num text-[15px] font-medium text-ink">{k.v}</div>
          </motion.div>
        ))}
      </div>
      <div className="flex min-h-[180px] flex-1 flex-col">
        <div className="mb-1 flex items-baseline justify-between">
          <span className="eyebrow font-semibold">{t("optimizePro.oosCurve")}</span>
          <span className="text-[10.5px] text-ink-3">{t("optimizePro.oosOnly")}</span>
        </div>
        <div className="min-h-0 flex-1">
          <ResponsiveContainer width="100%" height="100%">
            <LineChart data={data} margin={{ top: 4, right: 8, left: 0, bottom: 0 }}>
              <CartesianGrid stroke="var(--chart-grid)" vertical={false} />
              <XAxis dataKey="t" type="number" domain={["dataMin", "dataMax"]} tickFormatter={(v) => fmt.month(v)} tick={{ fontSize: 10, fill: "var(--chart-text)" }} tickLine={false} axisLine={{ stroke: "var(--border)" }} minTickGap={48} />
              <YAxis tick={{ fontSize: 10, fill: "var(--chart-text)" }} tickLine={false} axisLine={false} width={56} tickFormatter={(v) => fmt.compact(v)} domain={["auto", "auto"]} />
              <Tooltip contentStyle={{ background: "var(--surface-solid)", border: "1px solid var(--border)", borderRadius: 6, fontSize: 11 }} labelFormatter={(v) => fmt.date(Number(v))} formatter={(v) => fmt.money(Number(v), 0)} />
              <Line dataKey="b" name={t("common.bh")} stroke="var(--chart-bench)" strokeDasharray="4 3" dot={false} strokeWidth={1.1} animationDuration={700} />
              <Line dataKey="v" name="OOS" stroke="var(--accent)" dot={false} strokeWidth={1.7} animationDuration={900} />
            </LineChart>
          </ResponsiveContainer>
        </div>
      </div>
      <div className="max-h-[40%] shrink-0 overflow-auto rounded-[6px] border border-line">
        <table className="w-full text-xs" data-selectable>
          <thead className="eyebrow sticky top-0 bg-surface-2">
            <tr>
              {(["fold", "train", "test", "params", "is", "oos", "trades"] as const).map((c, i) => (
                <th key={c} className={clsx("px-3 py-1.5 font-semibold", i >= 4 ? "text-right" : "text-left")}>
                  {c === "is" || c === "oos" ? `${t(`optimizePro.cols.${c}`)} ${metricLabel}` : t(`optimizePro.cols.${c}`)}
                </th>
              ))}
            </tr>
          </thead>
          <tbody className="divide-y divide-line/70">
            {wfa.folds.map((f, i) => (
              <motion.tr key={f.fold} initial={{ opacity: 0, y: 4 }} animate={{ opacity: 1, y: 0 }} transition={{ delay: 0.1 + i * 0.05 }}>
                <td className="num px-3 py-1.5 text-ink-3">{f.fold}</td>
                <td className="num px-3 py-1.5 text-ink-2">{fmt.date(f.train[0])} → {fmt.date(f.train[1])}</td>
                <td className="num px-3 py-1.5 text-ink">{fmt.date(f.test[0])} → {fmt.date(f.test[1])}</td>
                <td className="num px-3 py-1.5 text-ink-2">{Object.entries(f.params).map(([k, v]) => `${xLabel(k)} ${v}`).join(" · ")}</td>
                <td className="num px-3 py-1.5 text-right text-ink-2">{fmt.num(f.is_metric)}</td>
                <td className={clsx("num px-3 py-1.5 text-right font-medium", (f.oos_metric ?? 0) >= 0 ? "text-pos" : "text-neg")}>{fmt.num(f.oos_metric)}</td>
                <td className="num px-3 py-1.5 text-right text-ink-3">{fmt.int(f.oos_trades)}</td>
              </motion.tr>
            ))}
          </tbody>
        </table>
      </div>
    </div>
  );
}

export function OptimizeView() {
  const { t, tx, param, strategyName } = useT();
  const strategies = useApp((s) => s.strategies);
  const config = useApp((s) => s.config);
  const engine = useApp((s) => s.engine);
  const theme = useApp((s) => s.theme);
  const { result, wfa, running, mode, set } = useOpt();
  const strategy = strategies.find((s) => s.id === config.strategy);
  const numeric = useMemo(() => strategy?.params.filter((p) => p.type !== "choice") ?? [], [strategy]);
  const options = numeric.map((p) => ({ value: p.key, label: param(config.strategy, p.key, p.label) }));

  const defaultAxis = (i: number): GridAxis => {
    const p = numeric[i] ?? numeric[0];
    if (!p) return { key: "", start: 0, stop: 0, step: 1 };
    const d = Number(p.default);
    const step = p.type === "int" ? Math.max(1, Math.round(d / 5)) : (p.step ?? 0.1) * 5;
    const start = Math.max(p.min ?? 0, d - step * 4);
    return { key: p.key, start, stop: Math.min(p.max ?? d * 3, start + step * 9), step };
  };

  const [x, setX] = useState<GridAxis>(defaultAxis(0));
  const [y, setY] = useState<GridAxis>(defaultAxis(1));
  const [useY, setUseY] = useState(true);
  const [metric, setMetric] = useState<keyof CellMetrics>("sharpe");
  const [hover, setHover] = useState<OptimizeCell | null>(null);
  const [view, setView] = useState<"raw" | "plateau">("raw");
  const [segment, setSegment] = useState<"is" | "oos">("is");
  const [folds, setFolds] = useState(5);
  const [trainPct, setTrainPct] = useState(70);
  const [wfaMode, setWfaMode] = useState<"rolling" | "anchored">("rolling");

  useEffect(() => {
    setX(defaultAxis(0));
    setY(defaultAxis(1));
    setUseY(numeric.length > 1);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [config.strategy, numeric.length]);

  const combos = count(x) * (useY && numeric.length > 1 ? count(y) : 1);
  const metricDef = METRICS.find((m) => m.value === metric)!;
  const metricLabel = (k: string) => tx(`optimize.metricLabels.${k}`, k);
  const yAxis = useY && numeric.length > 1 ? y : null;
  const job = useJob();
  const cancelled = () => {
    set({ running: false });
    const tr = i18n();
    useApp.getState().log("optimize", tr.t("robust.jobs.cancelled"), "warn");
    useApp.getState().toast({ kind: "info", title: tr.t("robust.jobs.cancelled"), body: tr.t("robust.jobs.cancelledBody") });
  };

  const run = async () => {
    const { toast, log } = useApp.getState();
    const tr = i18n();
    if (yAxis && x.key === yAxis.key) return toast({ kind: "error", title: tr.t("optimize.differentParams") });
    set({ running: true });
    try {
      const base = buildRequest(config, strategies);
      if (mode === "grid") {
        const res = await job.run((id) => api.optimize(base, x, yAxis, metric, id));
        if (!res) return cancelled();
        set({ result: res, running: false });
        recordOptimization(res);
        log("optimize", res.log);
        if (res.elapsed_ms >= LONG_RUN_MS) {
          const best = res.best?.metrics?.[res.metric as keyof NonNullable<typeof res.best>["metrics"]];
          void notify("jobs", tr.t("notifications.messages.optimizeDone"), tr.t("notifications.messages.optimizeBody", {
            n: res.combinations, s: fmt.num(res.elapsed_ms / 1000, 1), metric: tr.tx(`optimize.metricLabels.${res.metric}`, res.metric), value: fmt.num(best ?? null),
          }));
        }
      } else {
        const res = await job.run((id) => api.walkForward(base, x, yAxis, metric, folds, trainPct / 100, wfaMode, id));
        if (!res) return cancelled();
        set({ wfa: res, running: false });
        useApp.getState().recordRobust(res.reproducibility.run_key, walkForwardResult(res));
        log("optimize", res.log);
        if (res.elapsed_ms >= LONG_RUN_MS) {
          void notify("jobs", tr.t("notifications.messages.wfaDone"), tr.t("notifications.messages.wfaBody", { n: res.folds.length, wfe: res.wfe_pct === null ? "—" : `${fmt.num(res.wfe_pct, 1)}%` }));
        }
      }
    } catch (e) {
      set({ running: false });
      toast({ kind: "error", title: tr.t("optimize.failed"), body: (e as Error).message });
    }
  };

  const apply = (c: OptimizeCell) => {
    if (!result || !c.valid) return;
    const st = useApp.getState();
    st.setParam(result.x.key, c.x);
    if (result.y && c.y !== undefined) st.setParam(result.y.key, c.y);
    st.toast({ kind: "success", title: i18n().t("optimize.applied"), body: `${result.x.key}=${c.x}${result.y ? ` · ${result.y.key}=${c.y}` : ""}` });
    st.runBacktest();
  };

  const grid = useMemo(() => {
    if (!result) return null;
    const map = new Map<string, OptimizeCell>();
    result.cells.forEach((c) => map.set(`${c.x}|${c.y ?? ""}`, c));
    return map;
  }, [result]);

  /** Value shown per cell: IS/OOS segment and raw or neighbourhood-smoothed (plateau). */
  const values = useMemo(() => {
    const out = new Map<string, number | null>();
    if (!result || !grid) return out;
    const raw = (c: OptimizeCell | undefined) => {
      if (!c?.valid) return null;
      const src = segment === "oos" && c.oos ? c.oos : c.metrics;
      const v = src?.[metric];
      return v === null || v === undefined ? null : (v as number);
    };
    const xs = result.x.values;
    const ys = result.y?.values ?? [null];
    xs.forEach((xv, i) =>
      ys.forEach((yv, j) => {
        const key = `${xv}|${yv ?? ""}`;
        if (view === "raw") {
          out.set(key, raw(grid.get(key)));
          return;
        }
        const own = raw(grid.get(key));
        if (own === null) return out.set(key, null);
        const neigh: number[] = [];
        for (let di = -1; di <= 1; di++)
          for (let dj = -1; dj <= 1; dj++) {
            const nx = xs[i + di];
            const ny = result.y ? ys[j + dj] : null;
            if (nx === undefined || (result.y && ny === undefined) || (!result.y && dj !== 0)) continue;
            const v = raw(grid.get(`${nx}|${ny ?? ""}`));
            if (v !== null) neigh.push(v);
          }
        out.set(key, neigh.reduce((a, b) => a + b, 0) / neigh.length);
      }),
    );
    return out;
  }, [result, grid, metric, view, segment]);

  const stats = useMemo(() => {
    if (!result) return null;
    let best: OptimizeCell | null = null;
    let bestV = -Infinity;
    const vals: number[] = [];
    result.cells.forEach((c) => {
      const v = values.get(`${c.x}|${c.y ?? ""}`);
      if (v === null || v === undefined) return;
      vals.push(v);
      if (v > bestV) {
        bestV = v;
        best = c;
      }
    });
    if (!vals.length) return { min: 0, max: 0, best: null as OptimizeCell | null, bestV: null as number | null };
    return { min: Math.min(...vals), max: Math.max(...vals), best: best as OptimizeCell | null, bestV };
  }, [result, values]);

  const xLabel = (k: string) => param(config.strategy, k, strategy?.params.find((p) => p.key === k)?.label ?? k);
  const hasOos = !!result?.split;

  return (
    <div className="flex min-h-0 min-w-0 flex-1 gap-2.5 p-2.5">
      <Card
        className="w-[300px] shrink-0"
        actions={<PopOutButton kind="optimize" />}
        title={
          <>
            {mode === "grid" ? <Grid3x3 className="h-4 w-4 text-ink-3" /> : <Route className="h-4 w-4 text-ink-3" />} {t(`optimizePro.modes.${mode}`)}
          </>
        }
        bodyClass="overflow-y-auto"
      >
        <div className="space-y-3 p-3">
          <Segmented value={mode} onChange={(m: Mode) => set({ mode: m })} options={(["grid", "wfa"] as const).map((m) => ({ value: m, label: t(`optimizePro.modes.${m}`) }))} />
          <div className="text-xs text-ink-2">
            <span className="font-semibold text-ink">{strategy ? strategyName(strategy.id, strategy.name) : "—"}</span> {t("optimize.on")} <span className="num font-semibold text-ink">{config.symbol}</span> · <span className="num">{config.timeframe}</span>
          </div>
          {numeric.length === 0 ? (
            <Skeleton className="h-24" />
          ) : (
            <>
              <AxisEditor label={t("optimize.xAxis")} axis={x} onChange={setX} options={options} />
              {numeric.length > 1 && (
                <>
                  <label className="flex items-center gap-2 text-[11px] text-ink-2">
                    <input type="checkbox" checked={useY} onChange={(e) => setUseY(e.target.checked)} className="accent-[var(--accent)]" /> {t("optimize.grid2d")}
                  </label>
                  {useY && <AxisEditor label={t("optimize.yAxis")} axis={y} onChange={setY} options={options} />}
                </>
              )}
            </>
          )}
          <div>
            <Label>{t("optimize.objective")}</Label>
            <Select value={metric} onChange={setMetric} options={METRICS.map((m) => ({ value: m.value, label: metricLabel(m.value) }))} />
          </div>
          {mode === "wfa" && (
            <div className="space-y-2 rounded-[5px] border border-line bg-surface-2/50 p-2.5">
              <div className="flex items-center justify-between text-[11px] text-ink-2">
                {t("optimizePro.folds")}
                <NumberInput value={folds} onChange={setFolds} min={2} max={20} integer className="w-[64px]" />
              </div>
              <div className="flex items-center justify-between text-[11px] text-ink-2">
                {t("optimizePro.trainRatio")}
                <NumberInput value={trainPct} onChange={setTrainPct} min={40} max={90} step={5} suffix="%" className="w-[64px]" />
              </div>
              <Segmented size="sm" value={wfaMode} onChange={setWfaMode} options={(["rolling", "anchored"] as const).map((m) => ({ value: m, label: t(`optimizePro.wfaModes.${m}`) }))} />
            </div>
          )}
          <div className="flex items-center justify-between rounded-[5px] border border-line bg-surface-2/50 px-2.5 py-2 text-xs">
            <span className="text-ink-2">{t("optimize.combinations")}</span>
            <span className={clsx("num font-semibold", combos > 2500 ? "text-neg" : "text-ink")}>
              {fmt.int(combos)}
              {mode === "wfa" && <span className="font-normal text-ink-3"> × {folds}</span>}
            </span>
          </div>
          {mode === "grid" && <TrialCounter />}
          <Button variant="primary" className="w-full" icon={<Play className="h-3 w-3" fill="currentColor" />} loading={running} disabled={engine !== "online" || combos === 0 || combos > 2500} onClick={run}>
            {mode === "grid" ? t("optimize.run") : t("optimizePro.runWfa")}
          </Button>
          <JobProgress job={job} onCancel={job.cancel} />
          <p className="text-[11px] leading-relaxed text-ink-3">{mode === "grid" ? t("optimize.note") : t("optimizePro.emptyWfa")}</p>
          {mode === "grid" && config.oosMode !== "none" && <p className="text-[11px] text-ink-2">· {t("optimizePro.isSplit")}</p>}
        </div>
      </Card>

      {mode === "wfa" ? (
        <Card className="min-w-0 flex-1" title={<><Route className="h-4 w-4 text-ink-3" /> {t("optimizePro.modes.wfa")} {wfa && <span className="num text-[11px] font-normal text-ink-3">{wfa.folds.length} · {t(`optimizePro.wfaModes.${wfa.mode as "rolling"}`)} · {fmt.num(wfa.elapsed_ms / 1000, 1)} s</span>}</>}>
          {running ? (
            <div className="space-y-3 p-4">
              <Skeleton className="h-14" />
              <Skeleton className="h-48" />
              <Skeleton className="h-32" />
            </div>
          ) : wfa ? (
            <WalkForwardPanel wfa={wfa} xLabel={xLabel} />
          ) : (
            <EmptyState icon={<Route className="h-5 w-5" />} title={t("optimizePro.modes.wfa")} body={t("optimizePro.emptyWfa")} />
          )}
        </Card>
      ) : (
        <Card
          className="min-w-0 flex-1"
          title={
            <>
              <Sparkles className="h-4 w-4 text-ink-3" /> {metricLabel(metric)} · {result?.y ? t("optimize.heatmap") : t("optimize.profile")}
              {result && (
                <span className="num hidden truncate text-[11px] font-normal text-ink-3 xl:inline">
                  {t("optimize.summary", { n: result.combinations, s: fmt.num(result.elapsed_ms / 1000, 2), mode: result.mode, bars: fmt.int(result.bars) })}
                </span>
              )}
            </>
          }
          actions={
            result && (
              <>
                {hasOos && <Segmented size="sm" value={segment} onChange={setSegment} options={(["is", "oos"] as const).map((s) => ({ value: s, label: t(`optimizePro.segment.${s}`) }))} />}
                <span title={t("optimizePro.plateauHint")}>
                  <Segmented size="sm" value={view} onChange={setView} options={(["raw", "plateau"] as const).map((v) => ({ value: v, label: t(`optimizePro.view.${v}`) }))} />
                </span>
                {stats?.best && (
                  <Button size="sm" icon={<Crosshair className="h-3 w-3" />} onClick={() => apply(stats.best!)}>
                    {t("optimize.applyBest", { v: metricDef.f(stats.bestV) })}
                  </Button>
                )}
              </>
            )
          }
        >
          {running ? (
            <div className="grid h-full grid-cols-10 gap-1 p-6">
              {Array.from({ length: 80 }).map((_, i) => (
                <Skeleton key={i} className="h-full min-h-6" />
              ))}
            </div>
          ) : !result || !grid || !stats ? (
            <EmptyState icon={<Grid3x3 className="h-5 w-5" />} title={t("optimize.emptyTitle")} body={t("optimize.emptyBody")} />
          ) : (
            <div className="flex h-full min-h-0 flex-col">
              <div className="min-h-0 flex-1">
                {result.y ? (
                  <div className="flex h-full min-h-0 flex-col p-4">
                    <div className="flex min-h-0 flex-1">
                      <div className="flex w-10 items-center justify-center">
                        <span className="-rotate-90 text-[11px] font-medium whitespace-nowrap text-ink-2">{xLabel(result.y.key)}</span>
                      </div>
                      <div className="flex min-h-0 min-w-0 flex-1 flex-col">
                        <div
                          key={`${view}-${segment}-${metric}`}
                          className="grid min-h-0 flex-1 gap-[2px]"
                          style={{ gridTemplateColumns: `44px repeat(${result.x.values.length}, minmax(0, 1fr))`, gridTemplateRows: `repeat(${result.y.values.length}, minmax(0, 1fr)) 22px` }}
                          onMouseLeave={() => setHover(null)}
                        >
                          {[...result.y.values].reverse().map((yv, ri) => (
                            <div key={`row-${yv}`} className="contents">
                              <div className="num flex items-center justify-end pr-2 text-[10.5px] text-ink-3">{yv}</div>
                              {result.x.values.map((xv, ci) => {
                                const key = `${xv}|${yv}`;
                                const c = grid.get(key);
                                const v = values.get(key) ?? null;
                                const isBest = c === stats.best;
                                return (
                                  <button
                                    key={key}
                                    onMouseEnter={() => setHover(c ?? null)}
                                    onClick={() => c && apply(c)}
                                    disabled={!c?.valid}
                                    className={clsx(
                                      "cell-in num relative flex min-h-0 items-center justify-center overflow-hidden rounded-[2px] text-[10px] transition-[transform,box-shadow] duration-150 hover:z-10 hover:scale-[1.08] hover:shadow-[var(--shadow-lg)]",
                                      c?.valid ? "text-ink" : "cursor-not-allowed bg-[repeating-linear-gradient(45deg,var(--surface-3),var(--surface-3)_3px,transparent_3px,transparent_6px)]",
                                      isBest && "ring-2 ring-ink ring-offset-1 ring-offset-[var(--surface-solid)]",
                                    )}
                                    style={{
                                      background: c?.valid ? cellColor(v, stats.min, stats.max, metricDef.diverging, theme === "dark") : undefined,
                                      animationDelay: `${Math.min((ri + ci) * 14, 700)}ms`,
                                    }}
                                  >
                                    {result.x.values.length <= 14 && result.y!.values.length <= 16 && c?.valid ? metricDef.f(v).replace("%", "") : ""}
                                  </button>
                                );
                              })}
                            </div>
                          ))}
                          <div />
                          {result.x.values.map((xv) => (
                            <div key={`x-${xv}`} className="num flex items-center justify-center text-[10.5px] text-ink-3">
                              {xv}
                            </div>
                          ))}
                        </div>
                        <div className="mt-1 text-center text-[11px] font-medium text-ink-2">{xLabel(result.x.key)}</div>
                      </div>
                    </div>
                    <div className="mt-3 flex items-center gap-4 border-t border-line pt-3 text-xs">
                      <div className="flex items-center gap-2">
                        <span className="num text-ink-3">{metricDef.f(stats.min)}</span>
                        <div
                          className="h-2 w-40 rounded-full"
                          style={{
                            background: `linear-gradient(90deg, ${[0, 0.25, 0.5, 0.75, 1]
                              .map((f) => cellColor(stats.min + (stats.max - stats.min) * f, stats.min, stats.max, metricDef.diverging, theme === "dark"))
                              .join(", ")})`,
                          }}
                        />
                        <span className="num text-ink-3">{metricDef.f(stats.max)}</span>
                        {view === "plateau" && <Badge>{t("optimizePro.view.plateau")}</Badge>}
                        {hasOos && <Badge>{t(`optimizePro.segment.${segment}`)}</Badge>}
                      </div>
                      <div className="ml-auto min-h-5">
                        {hover?.valid ? (
                          <span className="num flex flex-wrap items-center gap-3 text-[11px] text-ink-2">
                            <Badge tone="accent">
                              {result.x.key}={hover.x} · {result.y.key}={hover.y}
                            </Badge>
                            <span>
                              {t("optimize.cell.ret")} {fmt.pct(hover.metrics!.total_return_pct, 1)}
                            </span>
                            <span>
                              {t("optimize.cell.sharpe")} {fmt.num(hover.metrics!.sharpe)}
                              {hover.oos && ` · OOS ${fmt.num(hover.oos.sharpe)}`}
                            </span>
                            <span>
                              {t("optimize.cell.maxDD")} {fmt.pct(hover.metrics!.max_drawdown_pct, 1, false)}
                            </span>
                            <span>
                              {t("optimize.cell.trades")} {hover.metrics!.total_trades}
                            </span>
                          </span>
                        ) : hover ? (
                          <span className="text-[11px] text-ink-3">{t("optimize.invalid")}</span>
                        ) : (
                          <span className="text-[11px] text-ink-3">{view === "plateau" ? t("optimizePro.plateauHint") : t("optimize.hover")}</span>
                        )}
                      </div>
                    </div>
                  </div>
                ) : (
                  <div className="h-full p-4">
                    <ResponsiveContainer width="100%" height="100%">
                      <BarChart data={result.cells.map((c) => ({ x: c.x, v: values.get(`${c.x}|`) ?? null, c }))} margin={{ top: 8, right: 8, left: 0, bottom: 4 }}>
                        <CartesianGrid stroke="var(--chart-grid)" vertical={false} />
                        <XAxis dataKey="x" tick={{ fontSize: 10, fill: "var(--chart-text)" }} tickLine={false} axisLine={{ stroke: "var(--border)" }} />
                        <YAxis tick={{ fontSize: 10, fill: "var(--chart-text)" }} tickLine={false} axisLine={false} width={48} />
                        <Tooltip contentStyle={{ background: "var(--surface-solid)", border: "1px solid var(--border)", borderRadius: 8, fontSize: 11 }} formatter={(v) => [metricDef.f(Number(v)), metricLabel(metric)]} labelFormatter={(l) => `${result.x.key} = ${l}`} />
                        <Bar dataKey="v" radius={[3, 3, 0, 0]} onClick={(d) => apply((d as unknown as { c: OptimizeCell }).c)} cursor="pointer">
                          {result.cells.map((c, i) => (
                            <Cell key={i} fill={c === stats.best ? "var(--accent)" : (values.get(`${c.x}|`) ?? 0) >= 0 ? "var(--pos)" : "var(--neg)"} fillOpacity={c === stats.best ? 1 : 0.55} />
                          ))}
                        </Bar>
                      </BarChart>
                    </ResponsiveContainer>
                  </div>
                )}
              </div>
              <SkillPanel result={result} />
            </div>
          )}
        </Card>
      )}
    </div>
  );
}
