import clsx from "clsx";
import { Scale } from "lucide-react";
import type { ReactNode } from "react";
import { useT } from "../../i18n";
import { fmt } from "../../lib/format";
import type { OptimizeResult } from "../../lib/types";

export function Figure({ label, value, hint, tone }: { label: string; value: ReactNode; hint?: string; tone?: string }) {
  return (
    <div title={hint} className="min-w-0 bg-surface-solid px-3 py-1.5">
      <div className="truncate text-[10.5px] text-ink-3">{label}</div>
      <div className={clsx("num truncate text-[13px] font-medium", tone ?? "text-ink")}>{value}</div>
    </div>
  );
}

/** Whether the best combination of a grid can be explained by the number of combinations tried. */
export function SkillPanel({ result }: { result: OptimizeResult }) {
  const { t } = useT();
  const d = result.dsr;
  const p = result.pbo;
  const dsrTone = !d ? undefined : d.probability >= 0.95 ? "text-pos" : d.probability >= 0.8 ? "text-warn" : "text-neg";
  const pboTone = !p ? undefined : p.probability <= 0.2 ? "text-pos" : p.probability <= 0.5 ? "text-warn" : "text-neg";
  return (
    <section className="shrink-0 border-t border-line px-4 py-3">
      <h3 className="eyebrow mb-2 flex items-center gap-1.5 font-semibold text-ink-2">
        <Scale className="h-3 w-3" /> {t("skill.title")}
      </h3>
      <div className="grid grid-cols-2 gap-px overflow-hidden rounded-[5px] border border-line bg-line lg:grid-cols-4">
        <Figure label={t("skill.dsr")} hint={d ? t("skill.dsrHint") : t("skill.dsrNone")} value={d ? fmt.pct(d.probability * 100, 1, false) : "—"} tone={dsrTone} />
        <Figure label={t("skill.sharpe")} value={fmt.num(d?.sharpe)} />
        <Figure label={t("skill.luck")} hint={t("skill.luckHint")} value={fmt.num(d?.expected_max_sharpe)} />
        <Figure
          label={t("skill.track")}
          hint={!d ? undefined : d.min_track_record_bars === null ? t("skill.trackNever") : t("skill.trackHint", { n: fmt.int(d.bars) })}
          value={!d || d.min_track_record_bars === null ? "—" : t("skill.trackValue", { bars: fmt.int(d.min_track_record_bars), years: fmt.num(d.min_track_record_years, 1) })}
        />
        <Figure label={t("skill.trials")} hint={t("skill.trialsHint")} value={fmt.int(d?.trials)} />
        <Figure label={t("skill.split")} hint={t("skill.trialsHint")} value={d ? `${fmt.int(d.run_trials)} / ${fmt.int(d.previous_trials)}` : "—"} />
        <Figure
          label={t("skill.pbo")}
          hint={p ? t("skill.pboHint", { n: fmt.int(p.partitions) }) : t("skill.pboNone")}
          value={p ? fmt.pct(p.probability * 100, 1, false) : "—"}
          tone={pboTone}
        />
        <Figure label={t("skill.loss")} hint={p ? t("skill.lossHint") : t("skill.pboNone")} value={p ? fmt.pct(p.loss_probability * 100, 1, false) : "—"} />
      </div>
    </section>
  );
}
