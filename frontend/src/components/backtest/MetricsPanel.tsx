import clsx from "clsx";
import { motion } from "motion/react";
import { memo } from "react";
import { useT, type TFn } from "../../i18n";
import { fmt, toneClass } from "../../lib/format";
import type { BacktestResult, Metrics } from "../../lib/types";
import { AssumptionsList } from "./Assumptions";

type Row = [string, string, string?];

function groups(m: Metrics, t: TFn, ppy: number): { title: string; rows: Row[] }[] {
  return [
    {
      title: t("metrics.groups.returns"),
      rows: [
        [t("metrics.initialCapital"), fmt.money(m.initial_capital)],
        [t("metrics.finalEquity"), fmt.money(m.final_equity)],
        [t("metrics.netProfit"), fmt.money(m.net_profit), toneClass(m.net_profit)],
        [t("metrics.totalReturn"), fmt.pct(m.total_return_pct), toneClass(m.total_return_pct)],
        [t("metrics.cagr"), fmt.pct(m.cagr_pct), toneClass(m.cagr_pct)],
        [t("metricsPro.timeInMarket"), fmt.pct(m.exposure_pct, 1, false)],
        [t("metricsPro.financing"), fmt.money(m.total_financing)],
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
        [t("metricsPro.omega"), fmt.num(m.omega)],
        [t("metrics.beta"), fmt.num(m.beta)],
      ],
    },
    {
      title: t("metrics.groups.trades"),
      rows: [
        [t("metrics.totalTrades"), fmt.int(m.total_trades)],
        [t("metricsPro.longShort"), `${m.long_trades} / ${m.short_trades}`],
        [t("metrics.winRate"), fmt.pct(m.win_rate_pct, 1, false)],
        [t("metrics.profitFactor"), m.profit_factor === null ? (m.total_trades ? "∞" : "—") : fmt.num(m.profit_factor)],
        [t("metricsPro.payoff"), fmt.num(m.payoff_ratio)],
        [t("metrics.avgTrade"), fmt.pct(m.avg_trade_pct), toneClass(m.avg_trade_pct)],
        [t("metricsPro.streaks"), `${m.max_consec_wins} / ${m.max_consec_losses}`],
      ],
    },
    {
      title: t("metricsPro.advanced"),
      rows: [
        [t("metricsPro.sqn"), fmt.num(m.sqn)],
        [t("metrics.expectancy"), fmt.money(m.expectancy), toneClass(m.expectancy)],
        [t("metricsPro.expectancyR"), m.expectancy_r === null ? "—" : `${fmt.num(m.expectancy_r)} R`, toneClass(m.expectancy_r)],
        [t("metricsPro.kelly"), fmt.pct(m.kelly_pct, 1, false)],
        [t("metricsPro.recovery"), fmt.num(m.recovery_factor)],
        [t("metricsPro.ulcer"), fmt.num(m.ulcer_index)],
        [t("metrics.avgDuration"), m.avg_duration_days === null ? "—" : `${fmt.num(m.avg_duration_days, 1)} ${t("common.days")}`],
      ],
    },
    {
      title: t("metricsPro.distribution"),
      rows: [
        [t("metricsPro.var95"), fmt.pct(m.var_95_pct, 2, false), "text-neg"],
        [t("metricsPro.var99"), fmt.pct(m.var_99_pct, 2, false), "text-neg"],
        [t("metricsPro.cvar95"), fmt.pct(m.cvar_95_pct, 2, false), "text-neg"],
        [t("metricsPro.skew"), fmt.num(m.skewness)],
        [t("metricsPro.kurt"), fmt.num(m.kurtosis)],
        [t("metrics.totalCommission"), fmt.money(m.total_commission)],
        [t("metricsPro.annualization"), fmt.num(ppy, 0)],
      ],
    },
  ];
}

const SPLIT_ROWS: { key: keyof Metrics; label: string; f: (v: number | null) => string }[] = [
  { key: "total_return_pct", label: "metrics.totalReturn", f: (v) => fmt.pct(v) },
  { key: "cagr_pct", label: "metrics.cagr", f: (v) => fmt.pct(v) },
  { key: "sharpe", label: "metrics.sharpe", f: (v) => fmt.num(v) },
  { key: "sortino", label: "metrics.sortino", f: (v) => fmt.num(v) },
  { key: "max_drawdown_pct", label: "metrics.maxDD", f: (v) => fmt.pct(v, 2, false) },
  { key: "win_rate_pct", label: "metrics.winRate", f: (v) => fmt.pct(v, 1, false) },
  { key: "profit_factor", label: "metrics.profitFactor", f: (v) => fmt.num(v) },
  { key: "total_trades", label: "metrics.totalTrades", f: (v) => fmt.int(v) },
];

function MetricsPanelImpl({ result }: { result: BacktestResult }) {
  const { t, tx } = useT();
  const split = result.split;
  return (
    <div className="flex h-full min-h-0 gap-4 overflow-auto p-3" data-selectable>
      <div className="grid min-w-0 flex-[3] grid-cols-2 gap-x-6 gap-y-3 xl:grid-cols-5">
        {groups(result.metrics, t, result.annualization?.periods_per_year ?? result.metrics.periods_per_year).map((g, gi) => (
          <motion.div key={gi} initial={{ opacity: 0, y: 6 }} animate={{ opacity: 1, y: 0 }} transition={{ delay: gi * 0.05, duration: 0.35, ease: [0.22, 1, 0.36, 1] }}>
            <div className="eyebrow mb-1.5 font-semibold">{g.title}</div>
            <div className="divide-y divide-line/70">
              {g.rows.map(([k, v, cls]) => (
                <div key={k} className="flex items-center justify-between gap-2 py-1 text-xs">
                  <span className="truncate text-ink-2">{k}</span>
                  <span className={clsx("num shrink-0 font-medium", cls ?? "text-ink")}>{v}</span>
                </div>
              ))}
            </div>
          </motion.div>
        ))}
      </div>
      <div className="hidden min-w-[300px] flex-[1.15] lg:block">
        <div className="eyebrow mb-1.5 font-semibold">{t("metricsPro.isOos")}</div>
        {split ? (
          <table className="w-full text-xs">
            <thead>
              <tr className="text-[10px] text-ink-3">
                <th className="py-1 text-left font-medium" />
                <th className="py-1 text-right font-medium">{t("metricsPro.is")}</th>
                <th className="py-1 text-right font-medium">{t("metricsPro.oos")}</th>
                <th className="py-1 text-right font-medium">{t("metricsPro.delta")}</th>
              </tr>
            </thead>
            <tbody className="divide-y divide-line/70">
              {SPLIT_ROWS.map((r, i) => {
                const a = split.is[r.key] as number | null;
                const b = split.oos[r.key] as number | null;
                const d = a !== null && b !== null ? b - a : null;
                return (
                  <motion.tr key={r.key} initial={{ opacity: 0 }} animate={{ opacity: 1 }} transition={{ delay: 0.1 + i * 0.03 }}>
                    <td className="py-1 text-ink-2">{tx(r.label, r.label)}</td>
                    <td className="num py-1 text-right text-ink-2">{r.f(a)}</td>
                    <td className="num py-1 text-right font-medium text-ink">{r.f(b)}</td>
                    <td className={clsx("num py-1 text-right", d === null ? "text-ink-3" : d >= 0 ? "text-pos" : "text-neg")}>{d === null ? "—" : fmt.num(d)}</td>
                  </motion.tr>
                );
              })}
            </tbody>
          </table>
        ) : (
          <p className="text-[11px] leading-relaxed text-ink-3">{t("metricsPro.noSplit")}</p>
        )}
        <AssumptionsList result={result} className="mt-4 border-t border-line px-0 pt-3" />
      </div>
    </div>
  );
}

export const MetricsPanel = memo(MetricsPanelImpl);
