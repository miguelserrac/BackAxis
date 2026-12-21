/**
 * The data and execution assumptions behind a result (intrabar policy, price
 * adjustment, data sources, offline data, structural integrity, extreme moves,
 * survivorship bias). Shared by the metrics panel, the result chip, the HTML/PDF
 * tearsheet and the exported summaries, so every surface states the same hypotheses.
 *
 * Structural errors (duplicates, NaN, OHLC inconsistencies…) are real defects;
 * extreme moves are genuine volatility and stay informational.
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

/** Structural integrity line: "OK · 0 errors" or the detail of each error kind. */
export function structuralText(q: DataQualitySummary | undefined, tr: I18n): string {
  const n = q?.structural_errors ?? q?.total ?? 0;
  if (!q || n === 0) return tr.t("robust.quality.structuralOk");
  const detail = Object.entries(q.issues)
    .filter(([, v]) => (v ?? 0) > 0)
    .map(([k, v]) => `${tr.tx(`robust.quality.issues.${k}`, k)}: ${v}`)
    .join(" · ");
  return `${tr.t("robust.quality.structuralErrors", { n })} · ${detail}`;
}

export function extremeText(q: DataQualitySummary | undefined, tr: I18n): string {
  const n = q?.extreme_moves ?? 0;
  return n > 0 ? tr.t("robust.quality.extremeValue", { n }) : tr.t("robust.quality.extremeNone");
}

export function adjustmentText(r: BacktestResult, tr: I18n): string {
  const adj = r.data_status?.adjustment;
  return adj ? tr.tx(`robust.adjustment.modes.${adj}`, adj) : tr.t("robust.adjustment.na");
}

/** True only for conditions that deserve the discreet warning state: structural errors, failed downloads, offline data. */
export function needsAttention(r: BacktestResult): boolean {
  return (r.data_quality?.structural_errors ?? r.data_quality?.total ?? 0) > 0 || !!r.data_status?.offline || !!r.data_status?.fetch_failed;
}

/** Label/value rows describing the assumptions of a run (one line each). */
export function assumptionRows(r: BacktestResult, tr: I18n): [string, string][] {
  const rows: [string, string][] = [
    [tr.t("robust.intrabar.metaLabel"), intrabarText(r.intrabar, tr)],
    [tr.t("robust.adjustment.metaLabel"), adjustmentText(r, tr)],
    [tr.t("robust.quality.structural"), structuralText(r.data_quality, tr)],
    [tr.t("robust.quality.extreme"), extremeText(r.data_quality, tr)],
  ];
  const sources = Object.entries(r.data_status?.sources ?? {});
  if (sources.length) rows.push([tr.t("robust.sources"), sources.map(([s, src]) => `${s}: ${src}`).join(" · ")]);
  if (r.reproducibility) {
    rows.push([tr.t("repro.dataHash"), `${r.reproducibility.data.data_hash} · ${r.reproducibility.data.bars} ${tr.t("risk.bars")}`]);
    rows.push([tr.t("repro.version"), `${r.reproducibility.app_version} · ${r.reproducibility.engine}`]);
  }
  if (r.data_status?.offline) rows.push([tr.t("robust.offline.badge"), tr.t("robust.offline.hint")]);
  else if (r.data_status?.fetch_failed) rows.push([tr.t("robust.fetchFailed.title"), tr.t("robust.fetchFailed.hint")]);
  return rows;
}

export function noteTexts(notes: ResultNote[] | undefined, tr: I18n): { title: string; body: string }[] {
  const out: { title: string; body: string }[] = [];
  if ((notes ?? []).includes("demo_data")) out.push({ title: tr.t("onboarding.demoTitle"), body: tr.t("onboarding.demoBody") });
  if ((notes ?? []).includes("survivorship_bias")) out.push({ title: tr.t("robust.survivorship.title"), body: tr.t("robust.survivorship.body") });
  return out;
}
