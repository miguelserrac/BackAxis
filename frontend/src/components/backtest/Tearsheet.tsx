import clsx from "clsx";
import { motion } from "motion/react";
import { memo, useMemo } from "react";
import { CartesianGrid, Line, LineChart, ReferenceLine, ResponsiveContainer, Tooltip, XAxis, YAxis } from "recharts";
import { useT } from "../../i18n";
import { fmt } from "../../lib/format";
import type { BacktestResult, GroupStat } from "../../lib/types";
import { AssumptionsList } from "./Assumptions";

/** Very sober tint: alpha grows with magnitude, capped low so text stays primary. */
function tint(v: number | null, scale: number) {
  if (v === null || !Number.isFinite(v) || scale <= 0) return undefined;
  const a = Math.min(0.16, (Math.abs(v) / scale) * 0.16);
  return v >= 0 ? `rgba(18, 120, 79, ${a})` : `rgba(184, 58, 50, ${a})`;
}

function MonthlyMatrix({ rows }: { rows: BacktestResult["analytics"]["monthly"] }) {
  const { t, arr } = useT();
  const months = arr("tearsheet.months");
  const scale = useMemo(() => Math.max(1, ...rows.flatMap((r) => r.months.map((m) => Math.abs(m ?? 0)))), [rows]);
  return (
    <table className="w-full text-[11px]" data-selectable>
      <thead>
        <tr className="eyebrow">
          <th className="py-1 pr-2 text-left font-semibold">{t("tearsheet.year")}</th>
          {months.map((m) => (
            <th key={m} className="px-1 py-1 text-right font-semibold">
              {m}
            </th>
          ))}
          <th className="py-1 pl-2 text-right font-semibold">{t("tearsheet.total")}</th>
        </tr>
      </thead>
      <tbody>
        {rows.map((r, ri) => (
          <motion.tr key={r.year} initial={{ opacity: 0 }} animate={{ opacity: 1 }} transition={{ delay: ri * 0.025 }} className="border-t border-line/60">
            <td className="num py-1 pr-2 font-medium text-ink">{r.year}</td>
            {r.months.map((m, i) => (
              <td key={i} className={clsx("num px-1 py-1 text-right", m === null ? "text-ink-3/40" : m >= 0 ? "text-pos" : "text-neg")} style={{ background: tint(m, scale) }}>
                {m === null ? "·" : fmt.num(m, 1)}
              </td>
            ))}
            <td className={clsx("num py-1 pl-2 text-right font-semibold", (r.total ?? 0) >= 0 ? "text-pos" : "text-neg")}>{fmt.pct(r.total, 1)}</td>
          </motion.tr>
        ))}
      </tbody>
    </table>
  );
}

function Breakdown({ title, data, labelOf }: { title: string; data: Record<string, GroupStat>; labelOf: (k: string) => string }) {
  const { t } = useT();
  const keys = Object.keys(data).sort((a, b) => (isNaN(Number(a)) ? 0 : Number(a) - Number(b)));
  const maxAbs = Math.max(0.01, ...keys.map((k) => Math.abs(data[k].avg_return_pct)));
  return (
    <div>
      <div className="eyebrow mb-1.5 font-semibold">{title}</div>
      {keys.length === 0 ? (
        <div className="text-[11px] text-ink-3">{t("tearsheet.noData")}</div>
      ) : (
        <table className="w-full text-[11px]">
          <thead>
            <tr className="text-[10px] text-ink-3">
              <th className="text-left font-medium" />
              <th className="text-right font-medium">{t("tearsheet.trades")}</th>
              <th className="text-right font-medium">{t("tearsheet.winRate")}</th>
              <th className="w-[38%] pl-3 text-left font-medium">{t("tearsheet.avgRet")}</th>
            </tr>
          </thead>
          <tbody>
            {keys.map((k) => {
              const s = data[k];
              const w = (Math.abs(s.avg_return_pct) / maxAbs) * 50;
              return (
                <tr key={k} className="border-t border-line/50">
                  <td className="py-1 text-ink-2">{labelOf(k)}</td>
                  <td className="num py-1 text-right text-ink-2">{s.trades}</td>
                  <td className="num py-1 text-right text-ink-2">{fmt.pct(s.win_rate_pct, 0, false)}</td>
                  <td className="py-1 pl-3">
                    <div className="flex items-center gap-1.5">
                      <div className="relative h-1.5 flex-1 rounded-full bg-surface-3">
                        <span className="absolute top-0 left-1/2 h-full w-px bg-line-strong" />
                        <motion.span
                          initial={{ width: 0 }}
                          animate={{ width: `${w}%` }}
                          transition={{ duration: 0.5, ease: [0.22, 1, 0.36, 1] }}
                          className={clsx("absolute top-0 h-full rounded-full", s.avg_return_pct >= 0 ? "left-1/2 bg-pos/70" : "right-1/2 bg-neg/70")}
                        />
                      </div>
                      <span className={clsx("num w-12 text-right", s.avg_return_pct >= 0 ? "text-pos" : "text-neg")}>{fmt.pct(s.avg_return_pct, 2)}</span>
                    </div>
                  </td>
                </tr>
              );
            })}
          </tbody>
        </table>
      )}
    </div>
  );
}

function RollingChart({ title, data, dataKey, refLine }: { title: string; data: Record<string, number | null>[]; dataKey: string; refLine?: number }) {
  return (
    <div className="flex min-h-[110px] flex-1 flex-col">
      <div className="mb-1 text-[11px] font-medium text-ink-2">{title}</div>
      <div className="min-h-0 flex-1">
        <ResponsiveContainer width="100%" height="100%">
          <LineChart data={data} margin={{ top: 2, right: 6, left: -18, bottom: 0 }}>
            <CartesianGrid stroke="var(--chart-grid)" vertical={false} />
            <XAxis dataKey="t" type="number" domain={["dataMin", "dataMax"]} tickFormatter={(v) => fmt.month(v)} tick={{ fontSize: 9, fill: "var(--chart-text)" }} tickLine={false} axisLine={{ stroke: "var(--border)" }} minTickGap={50} />
            <YAxis tick={{ fontSize: 9, fill: "var(--chart-text)" }} tickLine={false} axisLine={false} width={42} tickFormatter={(v) => fmt.num(v, 1)} />
            {refLine !== undefined && <ReferenceLine y={refLine} stroke="var(--chart-bench)" strokeDasharray="3 3" />}
            <Tooltip
              contentStyle={{ background: "var(--surface-solid)", border: "1px solid var(--border)", borderRadius: 6, fontSize: 11 }}
              labelFormatter={(v) => fmt.date(Number(v))}
              formatter={(v) => [fmt.num(Number(v)), title]}
            />
            <Line type="monotone" dataKey={dataKey} stroke="var(--accent)" dot={false} strokeWidth={1.3} isAnimationActive animationDuration={700} connectNulls />
          </LineChart>
        </ResponsiveContainer>
      </div>
    </div>
  );
}

function TearsheetImpl({ result }: { result: BacktestResult }) {
  const { t, tx, arr } = useT();
  const an = result.analytics;
  const days = arr("tearsheet.days");
  const rolling = useMemo(() => {
    const step = Math.max(1, Math.ceil(result.candles.t.length / 600));
    const out: Record<string, number | null>[] = [];
    for (let i = 0; i < result.candles.t.length; i += step) {
      out.push({ t: result.candles.t[i], sharpe: an.rolling.sharpe[i], beta: an.rolling.beta[i], corr: an.rolling.correlation[i] });
    }
    return out;
  }, [result, an]);
  const intraday = result.request.timeframe !== "1d" && result.request.timeframe !== "1wk";
  const vs = t("tearsheet.vs", { symbol: an.benchmark_symbol });

  return (
    <div className="grid h-full min-h-0 grid-cols-1 gap-4 overflow-auto p-3 xl:grid-cols-[minmax(0,1.35fr)_minmax(0,1fr)]">
      <div className="min-w-0 space-y-4">
        <div>
          <div className="eyebrow mb-1.5 font-semibold">{t("tearsheet.monthly")}</div>
          <MonthlyMatrix rows={an.monthly} />
        </div>
        <div className="grid grid-cols-1 gap-4 lg:grid-cols-3">
          <Breakdown title={t("tearsheet.weekday")} data={an.breakdowns.weekday} labelOf={(k) => days[Number(k)] ?? k} />
          {intraday ? (
            <Breakdown title={t("tearsheet.hour")} data={an.breakdowns.hour} labelOf={(k) => `${k.padStart(2, "0")}:00`} />
          ) : (
            <Breakdown title={t("tradesPro.side")} data={an.breakdowns.direction} labelOf={(k) => tx(`tradesPro.${k}`, k)} />
          )}
          <Breakdown title={t("tearsheet.regime")} data={an.breakdowns.regime} labelOf={(k) => tx(`tearsheet.regimes.${k}`, k)} />
        </div>
      </div>
      <div className="flex min-h-[380px] flex-col gap-2">
        <div className="flex shrink-0 items-baseline justify-between">
          <span className="eyebrow font-semibold">{t("tearsheet.rolling")}</span>
          <span className="num text-[10.5px] text-ink-3">
            {t("tearsheet.window", { n: an.rolling.window })} · {vs}
          </span>
        </div>
        <RollingChart title={t("tearsheet.sharpe")} data={rolling} dataKey="sharpe" refLine={0} />
        <RollingChart title={`${t("tearsheet.beta")} ${vs}`} data={rolling} dataKey="beta" refLine={1} />
        <RollingChart title={`${t("tearsheet.corr")} ${vs}`} data={rolling} dataKey="corr" refLine={0} />
        <AssumptionsList result={result} className="border-t border-line px-0 pt-3" />
      </div>
    </div>
  );
}

export const Tearsheet = memo(TearsheetImpl);
