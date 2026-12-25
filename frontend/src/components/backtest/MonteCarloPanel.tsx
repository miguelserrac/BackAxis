import clsx from "clsx";
import { Dices, Shuffle } from "lucide-react";
import { motion } from "motion/react";
import { useMemo, useState } from "react";
import { Area, Bar, BarChart, CartesianGrid, ComposedChart, Line, ReferenceLine, ResponsiveContainer, Tooltip, XAxis, YAxis } from "recharts";
import { create } from "zustand";
import { i18n, useT } from "../../i18n";
import { api } from "../../lib/api";
import { fmt } from "../../lib/format";
import type { HistBin, MonteCarloResult } from "../../lib/types";
import { buildRequest, useApp } from "../../store/app";
import { useJob } from "../../hooks/useJob";
import { monteCarloResult } from "../../lib/robustness";
import { notify } from "../../lib/notify";
import { LONG_RUN_MS } from "../../lib/constants";
import { Button, IconButton } from "../ui/Button";
import { JobProgress } from "../ui/JobProgress";
import { NumberInput, Select, Switch } from "../ui/Field";
import { EmptyState, Skeleton } from "../ui/Misc";

const useMc = create<{ result: MonteCarloResult | null; running: boolean; runId: number; set: (p: Partial<{ result: MonteCarloResult | null; running: boolean; runId: number }>) => void }>((set) => ({
  result: null,
  running: false,
  runId: -1,
  set,
}));

const tooltipStyle = { background: "var(--surface-solid)", border: "1px solid var(--border)", borderRadius: 6, fontSize: 11 };
const axisTick = { fontSize: 9.5, fill: "var(--chart-text)" };

function Distribution({ title, bins, marker }: { title: string; bins: HistBin[]; marker: number }) {
  const data = bins.map((b) => ({ x: (b.x0 + b.x1) / 2, n: b.n }));
  return (
    <div className="flex min-h-0 flex-col">
      <div className="mb-1 text-[11px] font-medium text-ink-2">{title}</div>
      <div className="min-h-0 flex-1">
        <ResponsiveContainer width="100%" height="100%">
          <BarChart data={data} margin={{ top: 2, right: 4, left: -22, bottom: 0 }}>
            <XAxis dataKey="x" type="number" domain={["dataMin", "dataMax"]} tickFormatter={(v) => `${fmt.num(v, 0)}%`} tick={axisTick} tickLine={false} axisLine={{ stroke: "var(--border)" }} />
            <YAxis allowDecimals={false} tick={axisTick} tickLine={false} axisLine={false} />
            <Tooltip contentStyle={tooltipStyle} cursor={{ fill: "var(--surface-3)" }} labelFormatter={(v) => `${fmt.num(Number(v), 1)}%`} />
            <ReferenceLine x={marker} stroke="var(--accent)" strokeDasharray="3 3" />
            <Bar dataKey="n" fill="var(--accent)" fillOpacity={0.35} radius={[2, 2, 0, 0]} animationDuration={700} />
          </BarChart>
        </ResponsiveContainer>
      </div>
    </div>
  );
}

export function MonteCarloPanel() {
  const { t, tx } = useT();
  const { result, running, runId: mcRun, set } = useMc();
  const backtest = useApp((s) => s.result);
  const appRun = useApp((s) => s.runId);
  const [iterations, setIterations] = useState(1000);
  const [method, setMethod] = useState("trades_bootstrap");
  const [threshold, setThreshold] = useState(30);

  const job = useJob();
  const seedFixed = useApp((s) => s.config.mcSeedFixed);
  const seed = useApp((s) => s.config.mcSeed);
  // Written directly so changing the seed never detaches the active risk preset.
  const setSeed = (patch: Partial<{ mcSeedFixed: boolean; mcSeed: number }>) => useApp.setState((s) => ({ config: { ...s.config, ...patch } }));

  const run = async () => {
    const st = useApp.getState();
    set({ running: true });
    try {
      const req = buildRequest(st.config, st.strategies, backtest ? { ...backtest.request } : undefined);
      const res = await job.run((id) => api.monteCarlo(req, iterations, method, threshold, id, st.config.mcSeedFixed ? st.config.mcSeed : null));
      if (!res) {
        set({ running: false });
        st.log("backtest", i18n().t("robust.jobs.cancelled"), "warn");
        return;
      }
      set({ result: res, running: false, runId: appRun });
      st.recordRobust(res.reproducibility?.run_key, monteCarloResult(res));
      if (res.elapsed_ms >= LONG_RUN_MS) {
        const tr = i18n();
        void notify("jobs", tr.t("notifications.messages.mcDone"), tr.t("notifications.messages.mcBody", { n: res.iterations, thr: fmt.num(res.ruin_threshold_pct, 0), p: fmt.num(res.prob_ruin_pct, 1) }));
      }
      st.log("backtest", res.log);
    } catch (e) {
      set({ running: false });
      st.toast({ kind: "error", title: i18n().t("mc.title"), body: (e as Error).message });
    }
  };

  const fan = useMemo(() => {
    if (!result) return [];
    return result.steps.map((s, i) => ({
      s,
      band95: [result.fan.p5[i], result.fan.p95[i]],
      band50: [result.fan.p25[i], result.fan.p75[i]],
      p50: result.fan.p50[i],
    }));
  }, [result]);

  const stale = result && mcRun !== appRun;
  const kpis = result
    ? [
        { l: t("mc.median"), v: fmt.pct(result.final_return.p50, 1), tone: result.final_return.p50 },
        { l: t("mc.p5"), v: fmt.pct(result.final_return.p5, 1), tone: result.final_return.p5 },
        { l: t("mc.p95"), v: fmt.pct(result.final_return.p95, 1), tone: result.final_return.p95 },
        { l: t("mc.ddMedian"), v: fmt.pct(result.max_drawdown.p50, 1, false), tone: 0 },
        { l: t("mc.ddP5"), v: fmt.pct(result.max_drawdown.p5, 1, false), tone: 0 },
        { l: t("mc.probLoss"), v: fmt.pct(result.prob_loss_pct, 1, false), tone: 0 },
        { l: t("mc.probRuin", { thr: fmt.num(result.ruin_threshold_pct, 0) }), v: fmt.pct(result.prob_ruin_pct, 1, false), tone: 0 },
        { l: t("mc.probBelow", { thr: fmt.num(result.ruin_threshold_pct, 0) }), v: fmt.pct(result.prob_final_below_pct, 1, false), tone: 0 },
      ]
    : [];

  return (
    <div className="flex h-full min-h-0 flex-col">
      <div className="flex shrink-0 flex-wrap items-center gap-3 border-b border-line px-3 py-2 text-[11px]">
        <span className="flex items-center gap-1.5 text-ink-2">
          {t("mc.iterations")}
          <NumberInput value={iterations} onChange={setIterations} min={100} max={5000} step={100} integer className="w-[76px]" />
        </span>
        <span className="flex items-center gap-1.5 text-ink-2">
          {t("mc.method")}
          <Select value={method} onChange={setMethod} options={["trades_bootstrap", "trades_shuffle", "returns_bootstrap"].map((m) => ({ value: m, label: tx(`mc.methods.${m}`, m) }))} className="w-[200px]" />
        </span>
        <span className="flex items-center gap-1.5 text-ink-2">
          {t("mc.ruinThreshold")}
          <NumberInput value={threshold} onChange={setThreshold} min={1} max={100} step={5} suffix="%" className="w-[70px]" />
        </span>
        <span className="flex items-center gap-1.5 text-ink-2" title={t("repro.fixedSeedHint")}>
          <Switch checked={seedFixed} onChange={(v) => setSeed({ mcSeedFixed: v })} label={t("repro.fixedSeed")} />
          {t("repro.seed")}
          <NumberInput value={seed} onChange={(v) => setSeed({ mcSeed: v })} min={0} max={2147483646} step={1} integer disabled={!seedFixed} className="w-[96px]" />
          <IconButton label={t("repro.randomSeed")} disabled={!seedFixed} onClick={() => setSeed({ mcSeed: Math.floor(Math.random() * 2147483646) })}>
            <Shuffle className="h-3.5 w-3.5" />
          </IconButton>
        </span>
        {result?.seed !== undefined && <span className="num text-ink-3">{t("repro.usedSeed", { seed: result.seed })}</span>}
        <Button size="sm" variant="primary" icon={<Dices className="h-3 w-3" />} loading={running} disabled={!backtest} onClick={run} className="ml-auto">
          {t("mc.run")}
        </Button>
        {job.running && <JobProgress job={job} onCancel={job.cancel} className="w-full basis-full" />}
      </div>
      <div className="min-h-0 flex-1 overflow-auto">
        {running ? (
          <div className="grid h-full grid-cols-3 gap-3 p-3">
            <Skeleton className="col-span-2 h-full" />
            <Skeleton className="h-full" />
          </div>
        ) : !result ? (
          <EmptyState icon={<Dices className="h-5 w-5" />} title={t("mc.title")} body={t("mc.empty")} />
        ) : (
          <div className={clsx("grid h-full min-h-[260px] grid-cols-1 gap-3 p-3 lg:grid-cols-[minmax(0,1.5fr)_minmax(0,1fr)]", stale && "opacity-60")}>
            <div className="flex min-h-0 flex-col">
              <div className="mb-1 flex items-center justify-between">
                <span className="eyebrow font-semibold">{t("mc.fan")}</span>
                <span className="num text-[10.5px] text-ink-3">
                  {result.iterations} · {tx(`mc.methods.${result.method}`, result.method)} · {fmt.num(result.elapsed_ms, 0)} ms
                </span>
              </div>
              <div className="grid shrink-0 grid-cols-4 gap-px overflow-hidden rounded-[5px] border border-line bg-line">
                {kpis.map((k, i) => (
                  <motion.div key={k.l} initial={{ opacity: 0, y: 4 }} animate={{ opacity: 1, y: 0 }} transition={{ delay: i * 0.03 }} className="bg-surface-solid px-2.5 py-1.5">
                    <div className="truncate text-[10px] text-ink-3">{k.l}</div>
                    <div className={clsx("num text-[13px] font-medium", k.tone > 0 ? "text-pos" : k.tone < 0 ? "text-neg" : "text-ink")}>{k.v}</div>
                  </motion.div>
                ))}
              </div>
              <div className="mt-2 min-h-0 flex-1">
                <ResponsiveContainer width="100%" height="100%">
                  <ComposedChart data={fan} margin={{ top: 4, right: 8, left: 0, bottom: 0 }}>
                    <CartesianGrid stroke="var(--chart-grid)" vertical={false} />
                    <XAxis dataKey="s" tick={axisTick} tickLine={false} axisLine={{ stroke: "var(--border)" }} label={{ value: tx(`mc.step`, "step"), position: "insideBottomRight", offset: -2, fontSize: 9.5, fill: "var(--text-3)" }} />
                    <YAxis tick={axisTick} tickLine={false} axisLine={false} width={56} tickFormatter={(v) => fmt.compact(v)} />
                    <Tooltip contentStyle={tooltipStyle} formatter={(v) => (Array.isArray(v) ? `${fmt.money(Number(v[0]), 0)} – ${fmt.money(Number(v[1]), 0)}` : fmt.money(Number(v), 0))} />
                    <Area dataKey="band95" stroke="none" fill="var(--accent)" fillOpacity={0.08} isAnimationActive animationDuration={700} />
                    <Area dataKey="band50" stroke="none" fill="var(--accent)" fillOpacity={0.16} isAnimationActive animationDuration={700} />
                    <Line dataKey="p50" stroke="var(--accent)" strokeWidth={1.6} dot={false} isAnimationActive animationDuration={700} />
                    <ReferenceLine y={backtest?.request.initial_capital} stroke="var(--chart-bench)" strokeDasharray="3 3" />
                  </ComposedChart>
                </ResponsiveContainer>
              </div>
            </div>
            <div className="grid min-h-0 grid-rows-2 gap-3">
              <Distribution title={t("mc.finalDist")} bins={result.final_return.hist} marker={result.original.return_pct} />
              <Distribution title={t("mc.ddDist")} bins={result.max_drawdown.hist} marker={result.original.max_drawdown_pct} />
            </div>
          </div>
        )}
      </div>
    </div>
  );
}
