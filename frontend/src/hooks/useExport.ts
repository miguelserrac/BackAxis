import { useCallback } from "react";
import { i18n } from "../i18n";
import { equityToCsv, metricsToCsv, tradesToCsv } from "../lib/csv";
import { saveTextFile } from "../lib/tauri";
import { useApp } from "../store/app";

export type ExportKind = "trades" | "equity" | "metrics";

export function useExport() {
  return useCallback(async (kind: ExportKind = "trades") => {
    const { result, toast } = useApp.getState();
    const { t, tx } = i18n();
    if (!result) {
      toast({ kind: "info", title: t("toast.nothingToExport"), body: t("toast.runFirst") });
      return;
    }
    const r = result.request;
    const stamp = new Date().toISOString().slice(0, 10);
    const base = `BackAxis_${r.symbol.replace(/[^A-Za-z0-9]+/g, "-")}_${r.strategy}_${r.timeframe}_${stamp}`;
    const content = kind === "trades" ? tradesToCsv(result) : kind === "equity" ? equityToCsv(result) : metricsToCsv(result);
    try {
      const path = await saveTextFile(`${base}_${kind}.csv`, content, t("ribbon.export").replace(/\s*\(.*\)$/, ""));
      if (path) toast({ kind: "success", title: t("toast.exported", { kind: tx(`toast.exportKinds.${kind}`, kind) }), body: path });
    } catch (e) {
      toast({ kind: "error", title: t("toast.exportFailed"), body: String(e) });
    }
  }, []);
}
