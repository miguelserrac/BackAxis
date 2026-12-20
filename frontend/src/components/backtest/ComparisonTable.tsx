import clsx from "clsx";
import { motion } from "motion/react";
import { useT } from "../../i18n";
import { fmt } from "../../lib/format";
import type { Metrics } from "../../lib/types";

export function ComparisonTable({ m }: { m: Metrics }) {
  const { t } = useT();
  const rows: { k: string; s: number | null; b: number | null; f: (v: number | null) => string; higherBetter: boolean }[] = [
    { k: t("comparison.totalReturn"), s: m.total_return_pct, b: m.benchmark_return_pct, f: (v) => fmt.pct(v), higherBetter: true },
    { k: t("comparison.cagr"), s: m.cagr_pct, b: m.benchmark_cagr_pct, f: (v) => fmt.pct(v), higherBetter: true },
    { k: t("comparison.maxDD"), s: m.max_drawdown_pct, b: m.benchmark_max_drawdown_pct, f: (v) => fmt.pct(v, 2, false), higherBetter: true },
    { k: t("comparison.sharpe"), s: m.sharpe, b: m.benchmark_sharpe, f: (v) => fmt.num(v), higherBetter: true },
    { k: t("comparison.finalEquity"), s: m.final_equity, b: m.initial_capital * (1 + m.benchmark_return_pct / 100), f: (v) => fmt.money(v, 0), higherBetter: true },
    { k: t("comparison.exposure"), s: m.exposure_pct, b: 100, f: (v) => fmt.pct(v, 1, false), higherBetter: false },
  ];
  return (
    <div className="h-full overflow-auto p-3" data-selectable>
      <table className="w-full max-w-3xl text-xs">
        <thead>
          <tr className="eyebrow">
            <th className="py-1.5 text-left font-semibold">{t("comparison.metric")}</th>
            <th className="py-1.5 text-right font-semibold">{t("comparison.strategy")}</th>
            <th className="py-1.5 text-right font-semibold">{t("comparison.bh")}</th>
            <th className="py-1.5 text-right font-semibold">{t("comparison.difference")}</th>
            <th className="w-40 py-1.5 pl-4 text-left font-semibold">{t("comparison.edge")}</th>
          </tr>
        </thead>
        <tbody className="divide-y divide-line/70">
          {rows.map((r, ri) => {
            const diff = r.s !== null && r.b !== null ? r.s - r.b : null;
            const better = diff === null ? null : r.higherBetter ? diff > 0 : diff < 0;
            const mag = diff === null ? 0 : Math.min(1, Math.abs(diff) / (Math.abs(r.b ?? 1) + Math.abs(r.s ?? 1) || 1));
            return (
              <tr key={r.k}>
                <td className="py-1.5 text-ink-2">{r.k}</td>
                <td className="num py-1.5 text-right font-medium text-ink">{r.f(r.s)}</td>
                <td className="num py-1.5 text-right text-ink-2">{r.f(r.b)}</td>
                <td className={clsx("num py-1.5 text-right font-medium", better === null ? "text-ink-3" : better ? "text-pos" : "text-neg")}>
                  {diff === null ? "—" : `${diff > 0 ? "+" : ""}${fmt.num(diff)}`}
                </td>
                <td className="py-1.5 pl-4">
                  <div className="h-1 w-full overflow-hidden rounded-full bg-surface-3">
                    <motion.div
                      className={clsx("h-full rounded-full", better ? "bg-pos" : "bg-neg")}
                      initial={{ width: 0 }}
                      animate={{ width: `${Math.max(4, mag * 100)}%` }}
                      transition={{ delay: 0.1 + ri * 0.05, duration: 0.6, ease: [0.22, 1, 0.36, 1] }}
                    />
                  </div>
                </td>
              </tr>
            );
          })}
        </tbody>
      </table>
    </div>
  );
}
