/** Texts of the crisis periods, shared by the panel and the tearsheet. */
import type { useT } from "../i18n";
import { fmt } from "./format";
import type { BacktestResult, CrisisResult } from "./types";

type T = ReturnType<typeof useT>["t"];

export const crisisDates = (c: CrisisResult) => `${fmt.date(Date.parse(c.start) / 1000)} → ${fmt.date(Date.parse(c.end) / 1000)}`;

export function crisisSummary(result: BacktestResult, t: T): string {
  const list = result.crises ?? [];
  if (result.notes?.includes("demo_data")) return t("crises.demo");
  if (!list.length) return t("crises.none");
  return t("crises.better", { n: list.filter((c) => (c.strategy.return_pct ?? 0) > (c.benchmark.return_pct ?? 0)).length, total: list.length });
}
