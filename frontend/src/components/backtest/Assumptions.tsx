import clsx from "clsx";
import { CloudOff, Info } from "lucide-react";
import { useT } from "../../i18n";
import { assumptionRows, noteTexts } from "../../lib/assumptions";
import type { BacktestResult } from "../../lib/types";
import { Popover } from "../ui/Overlay";

/**
 * Discreet chip next to a result: the intrabar hypothesis behind the figures, plus
 * markers for offline (cached) data and data-integrity issues. The popover lists
 * every assumption and the survivorship-bias note when it applies.
 */
export function AssumptionsChip({ result }: { result: BacktestResult }) {
  const tr = useT();
  const { t, tx } = tr;
  const ib = result.intrabar;
  const offline = !!result.data_status?.offline;
  const q = result.data_quality;
  const issues = q?.total ?? 0;
  const policy = tx(`robust.intrabar.policies.${ib?.policy ?? "conservative"}`, ib?.policy ?? "");
  return (
    <Popover
      align="right"
      width={340}
      trigger={(open, toggle) => (
        <button
          onClick={toggle}
          title={t("robust.assumptions")}
          className={clsx(
            "flex h-6 max-w-[260px] items-center gap-1.5 rounded-[4px] border px-1.5 text-[11px] text-ink-3 transition-colors",
            open ? "border-line-strong bg-surface-3" : "border-transparent hover:bg-surface-3",
          )}
        >
          {offline ? <CloudOff className="h-3.5 w-3.5 shrink-0" /> : <Info className="h-3.5 w-3.5 shrink-0" />}
          <span className="truncate">{offline ? t("robust.offline.badge") : t("robust.intrabar.badge", { policy })}</span>
          {!!ib?.ambiguous_bars && <span className="num shrink-0">· {ib.ambiguous_bars}</span>}
          {issues > 0 && <span className={clsx("num shrink-0", q?.severity === "error" ? "text-neg" : "text-warn")}>· {t("robust.quality.badge", { n: issues })}</span>}
        </button>
      )}
    >
      <AssumptionsList result={result} />
    </Popover>
  );
}

export function AssumptionsList({ result, className }: { result: BacktestResult; className?: string }) {
  const tr = useT();
  const rows = assumptionRows(result, tr);
  const notes = noteTexts(result.notes, tr);
  return (
    <div className={clsx("p-2", className)}>
      <div className="eyebrow mb-1.5">{tr.t("robust.assumptions")}</div>
      <dl className="space-y-1.5">
        {rows.map(([k, v]) => (
          <div key={k} className="grid grid-cols-[110px_1fr] gap-2 text-[11.5px] leading-snug">
            <dt className="text-ink-3">{k}</dt>
            <dd className="text-ink-2" data-selectable>
              {v}
            </dd>
          </div>
        ))}
      </dl>
      {notes.map((n) => (
        <p key={n.title} className="mt-2.5 border-t border-line pt-2 text-[11px] leading-relaxed text-ink-3">
          <span className="font-medium text-ink-2">{n.title}.</span> {n.body}
        </p>
      ))}
    </div>
  );
}
