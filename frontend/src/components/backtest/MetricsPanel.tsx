import clsx from "clsx";
import { motion } from "motion/react";
import { memo } from "react";
import { useT, type TFn } from "../../i18n";
import { Bar, BarChart, Cell, ResponsiveContainer, Tooltip, XAxis, YAxis } from "recharts";
import { fmt, toneClass } from "../../lib/format";
import type { BacktestResult, Metrics } from "../../lib/types";

type Row = [string, string, string?];

function groups(m: Metrics, t: TFn): { title: string; rows: Row[] }[] {
  return [
    {
      title: t("metrics.groups.returns"),
      rows: [
        [t("metrics.initialCapital"), fmt.money(m.initial_capital)],
        [t("metrics.finalEquity"), fmt.money(m.final_equity)],
        [t("metrics.netProfit"), fmt.money(m.net_profit), toneClass(m.net_profit)],
        [t("metrics.totalReturn"), fmt.pct(m.total_return_pct), toneClass(m.total_return_pct)],
        [t("metrics.cagr"), fmt.pct(m.cagr_pct), toneClass(m.cagr_pct)],
        [t("metrics.exposure"), fmt.pct(m.exposure_pct, 1, false)],
      ],
    },
    {
      title: t("metrics.groups.risk"),
      rows: [
        [t("metrics.maxDD"), fmt.pct(m.max_drawdown_pct, 2, false), "text-neg"],
        [t("metrics.volatility"), fmt.pct(m.volatility_pct, 2, false)],
        [t("metrics.sharpe"), fmt.num(m.sharpe)],
        [t("metrics.sortino"), fmt.num(m.sortino)],
        [t("metrics.calmar"), fmt.num(m.calmar)],
        [t("metrics.beta"), fmt.num(m.beta)],
      ],
    },
    {
      title: t("metrics.groups.trades"),
      rows: [
        [t("metrics.totalTrades"), fmt.int(m.total_trades)],
        [t("metrics.winRate"), fmt.pct(m.win_rate_pct, 1, false)],
        [t("metrics.profitFactor"), m.profit_factor === null ? (m.total_trades ? "∞" : "—") : fmt.num(m.profit_factor)],
        [t("metrics.avgTrade"), fmt.pct(m.avg_trade_pct), toneClass(m.avg_trade_pct)],
        [t("metrics.bestWorst"), `${fmt.pct(m.best_trade_pct, 1)} / ${fmt.pct(m.worst_trade_pct, 1)}`],
        [t("metrics.avgWinLoss"), `${fmt.money(m.avg_win, 0)} / ${fmt.money(m.avg_loss, 0)}`],
      ],
    },
    {
      title: t("metrics.groups.execution"),
      rows: [
        [t("metrics.avgDuration"), m.avg_duration_days === null ? "—" : `${fmt.num(m.avg_duration_days, 1)} ${t("common.days")}`],
        [t("metrics.avgBars"), fmt.num(m.avg_bars_held, 1)],
        [t("metrics.totalCommission"), fmt.money(m.total_commission)],
        [t("metrics.expectancy"), fmt.money(m.expectancy), toneClass(m.expectancy)],
        [t("metrics.bars"), fmt.int(m.bars)],
        [t("metrics.barsPerYear"), fmt.num(m.periods_per_year, 0)],
      ],
    },
  ];
}

function histogram(r: BacktestResult) {
  const rets = r.trades.map((t) => t.return_pct);
  if (!rets.length) return [];
  const lo = Math.floor(Math.min(...rets));
  const hi = Math.ceil(Math.max(...rets));
  const bins = Math.min(24, Math.max(6, Math.round(Math.sqrt(rets.length) * 2)));
  const w = Math.max((hi - lo) / bins, 0.25);
  const out = Array.from({ length: bins }, (_, i) => ({ x: lo + i * w, n: 0 }));
  rets.forEach((v) => {
    const i = Math.min(bins - 1, Math.max(0, Math.floor((v - lo) / w)));
    out[i].n++;
  });
  return out.map((b) => ({ label: `${b.x.toFixed(1)}%`, mid: b.x + w / 2, n: b.n }));
}

function MetricsPanelImpl({ result }: { result: BacktestResult }) {
  const { t } = useT();
  const hist = histogram(result);
  return (
    <div className="flex h-full min-h-0 gap-3 overflow-auto p-3" data-selectable>
      <div className="grid min-w-0 flex-[3] grid-cols-2 gap-x-6 gap-y-3 xl:grid-cols-4">
        {groups(result.metrics, t).map((g, gi) => (
          <motion.div key={gi} initial={{ opacity: 0, y: 6 }} animate={{ opacity: 1, y: 0 }} transition={{ delay: gi * 0.06, duration: 0.35, ease: [0.22, 1, 0.36, 1] }}>
            <div className="eyebrow mb-1.5 font-semibold">{g.title}</div>
            <div className="divide-y divide-line/70">
              {g.rows.map(([k, v, cls]) => (
                <div key={k} className="flex items-center justify-between py-1 text-xs">
                  <span className="text-ink-2">{k}</span>
                  <span className={clsx("num font-medium", cls ?? "text-ink")}>{v}</span>
                </div>
              ))}
            </div>
          </motion.div>
        ))}
      </div>
      <div className="hidden min-w-[260px] flex-[1.2] flex-col lg:flex">
        <div className="eyebrow mb-1.5 font-semibold">{t("metrics.distribution")}</div>
        <div className="min-h-0 flex-1">
          <ResponsiveContainer width="100%" height="100%">
            <BarChart data={hist} margin={{ top: 4, right: 4, left: -24, bottom: 0 }}>
              <XAxis dataKey="label" tick={{ fontSize: 9, fill: "var(--text-3)" }} interval="preserveStartEnd" tickLine={false} axisLine={{ stroke: "var(--border)" }} />
              <YAxis allowDecimals={false} tick={{ fontSize: 9, fill: "var(--text-3)" }} tickLine={false} axisLine={false} />
              <Tooltip
                cursor={{ fill: "var(--surface-3)" }}
                contentStyle={{ background: "var(--surface-solid)", border: "1px solid var(--border)", borderRadius: 8, fontSize: 11 }}
                formatter={(v) => [v, t("metrics.tradesUnit")]}
              />
              <Bar dataKey="n" radius={[2, 2, 0, 0]} animationDuration={700} animationEasing="ease-out">
                {hist.map((b, i) => (
                  <Cell key={i} fill={b.mid >= 0 ? "var(--pos)" : "var(--neg)"} fillOpacity={0.6} />
                ))}
              </Bar>
            </BarChart>
          </ResponsiveContainer>
        </div>
      </div>
    </div>
  );
}

export const MetricsPanel = memo(MetricsPanelImpl);
