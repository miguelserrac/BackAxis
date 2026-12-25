import clsx from "clsx";
import { useT } from "../../i18n";
import { crisisDates, crisisSummary } from "../../lib/crises";
import { fmt } from "../../lib/format";
import type { BacktestResult } from "../../lib/types";

export function CrisisPeriods({ result }: { result: BacktestResult }) {
  const { t } = useT();
  const list = result.crises ?? [];
  const ret = (v: number | null) => <td className={clsx("num py-1 pl-3 text-right", (v ?? 0) >= 0 ? "text-pos" : "text-neg")}>{fmt.pct(v, 1)}</td>;
  const dd = (v: number | null) => <td className="num py-1 pl-3 text-right text-ink">{fmt.pct(v, 1, false)}</td>;
  return (
    <section>
      <h3 title={t("crises.hint")} className="eyebrow mb-1.5 font-semibold">{t("crises.title")}</h3>
      <p className={clsx("text-xs", list.length ? "text-ink" : "text-ink-3")}>{crisisSummary(result, t)}</p>
      {list.length > 0 && (
        <table className="mt-1.5 w-full text-xs" data-selectable>
          <thead>
            <tr className="eyebrow border-b border-line">
              {(["period", "strategy", "strategyDd", "bh", "bhDd"] as const).map((c, i) => (
                <th key={c} className={clsx("py-1 font-semibold", i ? "pl-3 text-right" : "text-left")}>{t(`crises.cols.${c}`)}</th>
              ))}
            </tr>
          </thead>
          <tbody className="divide-y divide-line/60">
            {list.map((c) => (
              <tr key={c.id}>
                <td className="py-1">
                  <div className="text-ink">{t(`crises.names.${c.id}`)}</div>
                  <div className="num text-[10.5px] text-ink-3">{crisisDates(c)}</div>
                </td>
                {ret(c.strategy.return_pct)}
                {dd(c.strategy.max_drawdown_pct)}
                {ret(c.benchmark.return_pct)}
                {dd(c.benchmark.max_drawdown_pct)}
              </tr>
            ))}
          </tbody>
        </table>
      )}
    </section>
  );
}
