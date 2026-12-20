import clsx from "clsx";
import { Crosshair, Grid3x3, Play, Sparkles } from "lucide-react";
import { useEffect, useMemo, useState } from "react";
import { i18n, useT } from "../i18n";
import { Bar, BarChart, CartesianGrid, Cell, ResponsiveContainer, Tooltip, XAxis, YAxis } from "recharts";
import { create } from "zustand";
import { Button } from "../components/ui/Button";
import { Label, NumberInput, Select } from "../components/ui/Field";
import { Badge, Card, EmptyState, Skeleton } from "../components/ui/Misc";
import { api } from "../lib/api";
import { fmt } from "../lib/format";
import type { CellMetrics, GridAxis, OptimizeCell, OptimizeResult } from "../lib/types";
import { buildRequest, useApp } from "../store/app";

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

const useOpt = create<{ result: OptimizeResult | null; running: boolean; set: (p: Partial<{ result: OptimizeResult | null; running: boolean }>) => void }>((set) => ({
  result: null,
  running: false,
  set,
}));

/** Diverging red–neutral–green scale around zero, sequential blue otherwise. */
function cellColor(v: number | null, min: number, max: number, diverging: boolean, dark: boolean): string {
  if (v === null) return "transparent";
  if (diverging && min < 0 && max > 0) {
    const t = v >= 0 ? v / max : v / -min; // -1..1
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

export function OptimizeView() {
  const { t, tx, param, strategyName } = useT();
  const strategies = useApp((s) => s.strategies);
  const config = useApp((s) => s.config);
  const engine = useApp((s) => s.engine);
  const theme = useApp((s) => s.theme);
  const { result, running, set } = useOpt();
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

  useEffect(() => {
    setX(defaultAxis(0));
    setY(defaultAxis(1));
    setUseY(numeric.length > 1);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [config.strategy, numeric.length]);

  const combos = count(x) * (useY && numeric.length > 1 ? count(y) : 1);
  const metricDef = METRICS.find((m) => m.value === metric)!;
  const metricLabel = (k: string) => tx(`optimize.metricLabels.${k}`, k);

  const run = async () => {
    const { toast, log } = useApp.getState();
    const tr = i18n();
    if (useY && x.key === y.key) return toast({ kind: "error", title: tr.t("optimize.differentParams") });
    set({ running: true });
    try {
      const res = await api.optimize(buildRequest(config, strategies), x, useY && numeric.length > 1 ? y : null, metric);
      set({ result: res, running: false });
      log("optimize", res.log);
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

  const stats = useMemo(() => {
    if (!result) return null;
    const vals = result.cells.filter((c) => c.valid && c.metrics?.[metric] !== null && c.metrics?.[metric] !== undefined).map((c) => c.metrics![metric] as number);
    if (!vals.length) return { min: 0, max: 0, best: null as OptimizeCell | null };
    const best = result.cells.filter((c) => c.valid && c.metrics?.[metric] != null).reduce((a, b) => ((b.metrics![metric] as number) > (a.metrics![metric] as number) ? b : a));
    return { min: Math.min(...vals), max: Math.max(...vals), best };
  }, [result, metric]);

  const grid = useMemo(() => {
    if (!result) return null;
    const map = new Map<string, OptimizeCell>();
    result.cells.forEach((c) => map.set(`${c.x}|${c.y ?? ""}`, c));
    return map;
  }, [result]);

  const xLabel = (k: string) => param(config.strategy, k, strategy?.params.find((p) => p.key === k)?.label ?? k);

  return (
    <div className="flex min-h-0 min-w-0 flex-1 gap-2.5 p-2.5">
      <Card className="w-[300px] shrink-0" title={<><Grid3x3 className="h-4 w-4 text-ink-3" /> {t("optimize.title")}</>} bodyClass="overflow-y-auto">
        <div className="space-y-3 p-3">
          <div className="text-xs text-ink-2">
            <span className="font-semibold text-ink">{strategy ? strategyName(strategy.id, strategy.name) : "—"}</span> {t("optimize.on")}{" "}
            <span className="num font-semibold text-ink">{config.symbol}</span> ·{" "}
            <span className="num">{config.timeframe}</span>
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
          <div className="flex items-center justify-between rounded-[5px] border border-line bg-surface-2/50 px-2.5 py-2 text-xs">
            <span className="text-ink-2">{t("optimize.combinations")}</span>
            <span className={clsx("num font-semibold", combos > 2500 ? "text-neg" : "text-ink")}>{fmt.int(combos)}</span>
          </div>
          <Button variant="primary" className="w-full" icon={<Play className="h-3.5 w-3.5" fill="currentColor" />} loading={running} disabled={engine !== "online" || combos === 0 || combos > 2500} onClick={run}>
            {t("optimize.run")}
          </Button>
          <p className="text-[11px] leading-relaxed text-ink-3">{t("optimize.note")}</p>
        </div>
      </Card>

      <Card
        className="min-w-0 flex-1"
        title={
          <>
            <Sparkles className="h-4 w-4 text-ink-3" /> {metricLabel(metric)} · {result?.y ? t("optimize.heatmap") : t("optimize.profile")}
            {result && (
              <span className="num truncate text-[11px] font-normal text-ink-3">
                {t("optimize.summary", { n: result.combinations, s: fmt.num(result.elapsed_ms / 1000, 2), mode: result.mode, bars: fmt.int(result.bars) })}
              </span>
            )}
          </>
        }
        actions={
          stats?.best && (
            <Button size="sm" icon={<Crosshair className="h-3 w-3" />} onClick={() => apply(stats.best!)}>
              {t("optimize.applyBest", { v: metricDef.f(stats.best.metrics![metric] as number) })}
            </Button>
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
        ) : result.y ? (
          <div className="flex h-full min-h-0 flex-col p-4">
            <div className="flex min-h-0 flex-1">
              <div className="flex w-10 items-center justify-center">
                <span className="-rotate-90 text-[11px] font-medium whitespace-nowrap text-ink-2">{xLabel(result.y.key)}</span>
              </div>
              <div className="flex min-h-0 min-w-0 flex-1 flex-col">
                <div
                  className="grid min-h-0 flex-1 gap-[2px]"
                  style={{ gridTemplateColumns: `44px repeat(${result.x.values.length}, minmax(0, 1fr))`, gridTemplateRows: `repeat(${result.y.values.length}, minmax(0, 1fr)) 22px` }}
                  onMouseLeave={() => setHover(null)}
                >
                  {[...result.y.values].reverse().map((yv, ri) => (
                    <div key={`row-${yv}`} className="contents">
                      <div className="num flex items-center justify-end pr-2 text-[10.5px] text-ink-3">{yv}</div>
                      {result.x.values.map((xv, ci) => {
                        const c = grid.get(`${xv}|${yv}`);
                        const v = c?.valid ? ((c.metrics![metric] as number | null) ?? null) : null;
                        const isBest = c === stats.best;
                        return (
                          <button
                            key={`${xv}|${yv}`}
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
                  <span className="text-[11px] text-ink-3">{t("optimize.hover")}</span>
                )}
              </div>
            </div>
          </div>
        ) : (
          <div className="h-full p-4">
            <ResponsiveContainer width="100%" height="100%">
              <BarChart data={result.cells.map((c) => ({ x: c.x, v: c.valid ? (c.metrics![metric] as number | null) : null, c }))} margin={{ top: 8, right: 8, left: 0, bottom: 4 }}>
                <CartesianGrid stroke="var(--chart-grid)" vertical={false} />
                <XAxis dataKey="x" tick={{ fontSize: 10, fill: "var(--chart-text)" }} tickLine={false} axisLine={{ stroke: "var(--border)" }} />
                <YAxis tick={{ fontSize: 10, fill: "var(--chart-text)" }} tickLine={false} axisLine={false} width={48} />
                <Tooltip contentStyle={{ background: "var(--surface-solid)", border: "1px solid var(--border)", borderRadius: 8, fontSize: 11 }} formatter={(v) => [metricDef.f(Number(v)), metricLabel(metric)]} labelFormatter={(l) => `${result.x.key} = ${l}`} />
                <Bar dataKey="v" radius={[3, 3, 0, 0]} onClick={(d) => apply((d as unknown as { c: OptimizeCell }).c)} cursor="pointer">
                  {result.cells.map((c, i) => (
                    <Cell key={i} fill={c === stats.best ? "var(--accent)" : (c.metrics?.[metric] ?? 0) >= 0 ? "var(--pos)" : "var(--neg)"} fillOpacity={c === stats.best ? 1 : 0.55} />
                  ))}
                </Bar>
              </BarChart>
            </ResponsiveContainer>
          </div>
        )}
      </Card>
    </div>
  );
}
