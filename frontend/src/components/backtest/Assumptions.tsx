import clsx from "clsx";
import { CloudOff, Info } from "lucide-react";
import { useT } from "../../i18n";
import { assumptionRows, needsAttention, noteTexts } from "../../lib/assumptions";
import type { BacktestResult } from "../../lib/types";
import { Popover } from "../ui/Overlay";

/**
 * Compact, monochrome "ⓘ Assumptions" chip next to a result. It switches to the
 * discreet warning tone only for structural data errors, a failed download or
 * offline data, never for extreme (but genuine) market moves. The popover lists
 * every assumption on its own line, plus the demo / survivorship notes.
 */
export function AssumptionsChip({ result }: { result: BacktestResult }) {
  const { t } = useT();
  const attention = needsAttention(result);
  const offline = !!result.data_status?.offline;
  const label = t("robust.assumptions");
  return (
    <Popover
      align="right"
      width={360}
      trigger={(open, toggle) => (
        <button
          onClick={toggle}
          aria-label={label}
          aria-expanded={open}
          aria-haspopup="dialog"
          title={label}
          className={clsx(
            "focus-ring flex h-6 shrink-0 items-center gap-1.5 rounded-[4px] border px-1.5 text-[11px] transition-colors",
            open ? "border-line-strong bg-surface-3" : "border-transparent hover:bg-surface-3",
            attention ? "text-warn" : "text-ink-2",
          )}
        >
          {offline ? <CloudOff className="h-3.5 w-3.5 shrink-0" aria-hidden /> : <Info className="h-3.5 w-3.5 shrink-0" aria-hidden />}
          <span className="whitespace-nowrap">{label}</span>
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
          <div key={k} className="grid grid-cols-[124px_1fr] gap-2 text-[11.5px] leading-snug">
            <dt className="text-ink-3">{k}</dt>
            <dd className="text-ink-2" data-selectable>
              {v}
            </dd>
          </div>
        ))}
      </dl>
      {(result.data_quality?.extreme_moves ?? 0) > 0 && (
        <p className="mt-2 text-[10.5px] leading-relaxed text-ink-3">{tr.t("robust.quality.extremeHint")}</p>
      )}
      {notes.map((n) => (
        <p key={n.title} className="mt-2.5 border-t border-line pt-2 text-[11px] leading-relaxed text-ink-3">
          <span className="font-medium text-ink-2">{n.title}.</span> {n.body}
        </p>
      ))}
    </div>
  );
}
