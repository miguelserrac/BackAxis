/**
 * The data and execution assumptions behind a result (intrabar policy, price
 * adjustment, data sources, offline data, integrity issues, survivorship bias).
 * Shared by the metrics panel, the result chip, the HTML/PDF tearsheet and the
 * exported summaries, so every surface states the same hypotheses.
 */
import type { I18n } from "../i18n";
import type { BacktestResult, DataQualitySummary, IntrabarInfo, ResultNote } from "./types";

export function intrabarText(ib: IntrabarInfo | undefined, tr: I18n): string {
  if (!ib) return tr.t("robust.intrabar.policies.conservative");
  const policy = tr.tx(`robust.intrabar.policies.${ib.policy}`, ib.policy);
  const parts = [policy, tr.t("robust.intrabar.ambiguous", { n: ib.ambiguous_bars })];
  if (ib.policy === "sub_timeframe" && ib.ambiguous_bars > 0) {
    parts.push(tr.t("robust.intrabar.resolved", { ok: ib.resolved ?? 0, tf: ib.sub_timeframe ?? "—", fb: ib.unresolved ?? 0 }));
  }
  return parts.join(" · ");
}

export function qualityText(q: DataQualitySummary | undefined, tr: I18n): string {
  if (!q || q.total === 0) return tr.t("robust.quality.none");
  return Object.entries(q.issues)
    .filter(([, n]) => (n ?? 0) > 0)
    .map(([k, n]) => `${tr.tx(`robust.quality.issues.${k}`, k)}: ${n}`)
    .join(" · ");
}

export function adjustmentText(r: BacktestResult, tr: I18n): string {
  const adj = r.data_status?.adjustment;
  return adj ? tr.tx(`robust.adjustment.modes.${adj}`, adj) : tr.t("robust.adjustment.na");
}

/** Label/value rows describing the assumptions of a run. */
export function assumptionRows(r: BacktestResult, tr: I18n): [string, string][] {
  const rows: [string, string][] = [
    [tr.t("robust.intrabar.metaLabel"), intrabarText(r.intrabar, tr)],
    [tr.t("robust.adjustment.metaLabel"), adjustmentText(r, tr)],
    [tr.t("robust.quality.title"), qualityText(r.data_quality, tr)],
  ];
  const sources = Object.entries(r.data_status?.sources ?? {});
  if (sources.length) rows.push([tr.t("robust.sources"), sources.map(([s, src]) => `${s}: ${src}`).join(" · ")]);
  if (r.data_status?.offline) rows.push([tr.t("robust.offline.badge"), tr.t("robust.offline.hint")]);
  return rows;
}

export function noteTexts(notes: ResultNote[] | undefined, tr: I18n): { title: string; body: string }[] {
  return (notes ?? []).includes("survivorship_bias") ? [{ title: tr.t("robust.survivorship.title"), body: tr.t("robust.survivorship.body") }] : [];
}
