import clsx from "clsx";
import { Coins } from "lucide-react";
import { useJob } from "../../hooks/useJob";
import { i18n, useT } from "../../i18n";
import { api } from "../../lib/api";
import { fmt } from "../../lib/format";
import type { BacktestResult, CostSensitivityResult } from "../../lib/types";
import { useApp } from "../../store/app";
import { Button } from "../ui/Button";
import { JobProgress } from "../ui/JobProgress";

type T = ReturnType<typeof useT>["t"];

export function costVerdict(res: CostSensitivityResult, t: T): string {
  if (res.zero_costs) return t("costs.zero");
  const k = res.stops_winning_at;
  if (k === null) return t("costs.survives", { k: fmt.num(res.rows[res.rows.length - 1].multiplier, 0) });
  return k === 0 ? t("costs.breaksFree") : k === 1 ? t("costs.breaksNow") : t("costs.breaks", { k: fmt.num(k, 0) });
}

export const costCase = (k: number, t: T) => (k === 0 ? t("costs.without") : k === 1 ? t("costs.current") : t("costs.times", { k: fmt.num(k, 0) }));

export function CostSensitivity({ result }: { result: BacktestResult }) {
  const { t } = useT();
  const key = result.reproducibility?.run_key;
  const res = useApp((s) => (key ? s.robust[key]?.costs : undefined));
  const job = useJob();

  const run = async () => {
    const { toast, log, recordRobust } = useApp.getState();
    try {
      const out = await job.run((id) => api.costSensitivity(result.request, id));
      if (!out) return log("backtest", i18n().t("robust.jobs.cancelled"), "warn");
      recordRobust(out.reproducibility.run_key, { costs: out });
      log("backtest", out.log);
    } catch (e) {
      toast({ kind: "error", title: i18n().t("costs.failed"), body: (e as Error).message });
    }
  };

  const carry = !!result.request.borrow_rate_pct || !!result.request.funding_rate_pct;
  return (
    <section>
      <div className="mb-1.5 flex items-center gap-2">
        <h3 title={t("costs.hint")} className="eyebrow font-semibold">{t("costs.title")}</h3>
        {!res && (
          <Button size="sm" className="ml-auto" icon={<Coins className="h-3 w-3" />} loading={job.running} onClick={run}>
            {t("costs.run")}
          </Button>
        )}
      </div>
      <JobProgress job={job} onCancel={job.cancel} />
      <p className={clsx("text-xs", res ? "text-ink" : "text-ink-3")}>{res ? costVerdict(res, t) : t("costs.empty")}</p>
      {res && !res.zero_costs && (
        <table className="mt-1.5 w-full text-xs" data-selectable>
          <thead>
            <tr className="eyebrow border-b border-line">
              {(["case", "ret", "sharpe", "dd", "trades"] as const).map((c, i) => (
                <th key={c} className={clsx("py-1 font-semibold", i ? "pl-3 text-right" : "text-left")}>{t(`costs.cols.${c}`)}</th>
              ))}
            </tr>
          </thead>
          <tbody className="divide-y divide-line/60">
            {res.rows.map((r) => (
              <tr key={r.multiplier} className={r.multiplier === 1 ? "font-semibold" : undefined}>
                <td className="py-1 text-ink-2">{costCase(r.multiplier, t)}</td>
                <td className={clsx("num py-1 pl-3 text-right", (r.total_return_pct ?? 0) > 0 ? "text-pos" : "text-neg")}>{fmt.pct(r.total_return_pct, 1)}</td>
                <td className="num py-1 pl-3 text-right text-ink">{fmt.num(r.sharpe)}</td>
                <td className="num py-1 pl-3 text-right text-ink">{fmt.pct(r.max_drawdown_pct, 1, false)}</td>
                <td className="num py-1 pl-3 text-right text-ink-2">{fmt.int(r.total_trades)}</td>
              </tr>
            ))}
          </tbody>
        </table>
      )}
      {res && !res.zero_costs && carry && <p className="mt-1.5 text-[11px] text-ink-3">{t("costs.carry")}</p>}
    </section>
  );
}
