import { memo, useMemo, useState } from "react";
import { Bar, BarChart, CartesianGrid, Cell, ReferenceLine, ResponsiveContainer, Scatter, ScatterChart, Tooltip, XAxis, YAxis, ZAxis } from "recharts";
import { useT } from "../../i18n";
import { fmt } from "../../lib/format";
import type { BacktestResult } from "../../lib/types";
import { Segmented } from "../ui/Field";

function histogram(values: number[], bins = 20) {
  if (!values.length) return [];
  const lo = Math.min(...values);
  const hi = Math.max(...values);
  const w = Math.max((hi - lo) / bins, 1e-9);
  const out = Array.from({ length: bins }, (_, i) => ({ x: lo + (i + 0.5) * w, n: 0 }));
  values.forEach((v) => {
    out[Math.min(bins - 1, Math.max(0, Math.floor((v - lo) / w)))].n++;
  });
  return out;
}

const tooltipStyle = { background: "var(--surface-solid)", border: "1px solid var(--border)", borderRadius: 6, fontSize: 11 };
const axisTick = { fontSize: 9.5, fill: "var(--chart-text)" };

function Hist({ title, data, unit }: { title: string; data: { x: number; n: number }[]; unit: string }) {
  return (
    <div className="flex min-h-0 flex-col">
      <div className="mb-1 text-[11px] font-medium text-ink-2">{title}</div>
      <div className="min-h-0 flex-1">
        <ResponsiveContainer width="100%" height="100%">
          <BarChart data={data} margin={{ top: 2, right: 4, left: -22, bottom: 0 }}>
            <XAxis dataKey="x" tickFormatter={(v) => `${fmt.num(v, 1)}${unit}`} tick={axisTick} tickLine={false} axisLine={{ stroke: "var(--border)" }} minTickGap={24} />
            <YAxis allowDecimals={false} tick={axisTick} tickLine={false} axisLine={false} />
            <Tooltip contentStyle={tooltipStyle} cursor={{ fill: "var(--surface-3)" }} labelFormatter={(v) => `${fmt.num(Number(v), 2)}${unit}`} />
            <ReferenceLine x={0} stroke="var(--chart-bench)" />
            <Bar dataKey="n" radius={[2, 2, 0, 0]} animationDuration={600}>
              {data.map((b, i) => (
                <Cell key={i} fill={b.x >= 0 ? "var(--pos)" : "var(--neg)"} fillOpacity={0.6} />
              ))}
            </Bar>
          </BarChart>
        </ResponsiveContainer>
      </div>
    </div>
  );
}

function MaeMfeImpl({ result }: { result: BacktestResult }) {
  const { t } = useT();
  const [view, setView] = useState<"mae" | "mfe">("mae");
  const pts = useMemo(
    () => result.trades.map((tr) => ({ x: view === "mae" ? tr.mae_pct : tr.mfe_pct, y: tr.return_pct, win: tr.pnl > 0, id: tr.id })),
    [result, view],
  );
  const wins = pts.filter((p) => p.win);
  const losses = pts.filter((p) => !p.win);
  const histPct = useMemo(() => histogram(result.trades.map((tr) => tr.return_pct)), [result]);
  const rs = result.trades.map((tr) => tr.r_multiple).filter((r): r is number => r !== null);
  const histR = useMemo(() => histogram(rs), [rs.join(",")]); // eslint-disable-line react-hooks/exhaustive-deps

  return (
    <div className="grid h-full min-h-0 grid-cols-1 gap-4 p-3 lg:grid-cols-[minmax(0,1.3fr)_minmax(0,1fr)]">
      <div className="flex min-h-[220px] flex-col">
        <div className="mb-1 flex items-center justify-between gap-2">
          <span className="eyebrow font-semibold">{t("maeMfe.scatter")}</span>
          <Segmented size="sm" value={view} onChange={setView} options={(["mae", "mfe"] as const).map((v) => ({ value: v, label: t(`maeMfe.view.${v}`) }))} />
        </div>
        <div className="min-h-0 flex-1">
          <ResponsiveContainer width="100%" height="100%">
            <ScatterChart margin={{ top: 6, right: 10, left: -10, bottom: 14 }}>
              <CartesianGrid stroke="var(--chart-grid)" />
              <XAxis type="number" dataKey="x" name={view === "mae" ? t("maeMfe.xLabel") : t("maeMfe.mfeLabel")} tick={axisTick} tickFormatter={(v) => `${fmt.num(v, 1)}%`}
                label={{ value: view === "mae" ? t("maeMfe.xLabel") : t("maeMfe.mfeLabel"), position: "insideBottom", offset: -8, fontSize: 10, fill: "var(--text-3)" }} />
              <YAxis type="number" dataKey="y" name={t("maeMfe.yLabel")} tick={axisTick} tickFormatter={(v) => `${fmt.num(v, 0)}%`} />
              <ZAxis range={[28, 28]} />
              <ReferenceLine y={0} stroke="var(--chart-bench)" />
              <Tooltip contentStyle={tooltipStyle} cursor={{ strokeDasharray: "3 3" }} formatter={(v) => `${fmt.num(Number(v), 2)}%`} />
              <Scatter data={wins} fill="var(--pos)" fillOpacity={0.65} animationDuration={600} />
              <Scatter data={losses} fill="var(--neg)" fillOpacity={0.65} animationDuration={600} />
            </ScatterChart>
          </ResponsiveContainer>
        </div>
        <p className="mt-1 text-[10.5px] leading-snug text-ink-3">{t("maeMfe.hint")}</p>
      </div>
      <div className="grid min-h-[220px] grid-rows-2 gap-3">
        <Hist title={t("maeMfe.histPct")} data={histPct} unit="%" />
        {rs.length ? <Hist title={t("maeMfe.histR")} data={histR} unit="R" /> : <div className="flex items-center justify-center text-[11px] text-ink-3">{t("maeMfe.noR")}</div>}
      </div>
    </div>
  );
}

export const MaeMfe = memo(MaeMfeImpl);
