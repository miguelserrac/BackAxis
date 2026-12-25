import { useCallback } from "react";
import { i18n } from "../i18n";
import { equityToCsv, metricsToCsv, tradesToCsv } from "../lib/csv";
import { buildTearsheet } from "../lib/report";
import { saveTextFile } from "../lib/tauri";
import { buildRequest, useApp } from "../store/app";

export type ExportKind = "trades" | "equity" | "metrics" | "config" | "result" | "tearsheet";

export function useExport() {
  return useCallback(async (kind: ExportKind = "trades") => {
    const { result, toast, config, strategies, robust } = useApp.getState();
    const { t, tx } = i18n();
    if (!result && kind !== "config") {
      toast({ kind: "info", title: t("toast.nothingToExport"), body: t("toast.runFirst") });
      return;
    }
    const r = result?.request ?? buildRequest(config, strategies);
    const stamp = new Date().toISOString().slice(0, 10);
    const base = `BackAxis_${r.symbol.replace(/[^A-Za-z0-9]+/g, "-")}_${r.strategy.replace(/[^A-Za-z0-9]+/g, "-")}_${r.timeframe}_${stamp}`;
    let name = `${base}_${kind}.csv`;
    let content = "";
    if (kind === "trades") content = tradesToCsv(result!);
    else if (kind === "equity") content = equityToCsv(result!);
    else if (kind === "metrics") content = metricsToCsv(result!);
    else if (kind === "config") {
      name = `${base}_config.json`;
      content = JSON.stringify({ format: "backaxis-config", version: 1, request: buildRequest(config, strategies), workspace: config }, null, 2);
    } else if (kind === "result") {
      name = `${base}_result.json`;
      content = JSON.stringify(result, null, 1);
    } else {
      name = `${base}_tearsheet.html`;
      content = buildTearsheet(result!, robust[result!.reproducibility?.run_key ?? ""]);
    }
    try {
      const path = await saveTextFile(name, content, t("exportMenu.title"));
      if (path) toast({ kind: "success", title: t("toast.exported", { kind: tx(`exportMenu.${kind}`, kind) }), body: path });
    } catch (e) {
      toast({ kind: "error", title: t("toast.exportFailed"), body: String(e) });
    }
  }, []);
}
