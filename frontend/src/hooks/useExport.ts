import { useCallback } from "react";
import { equityToCsv, metricsToCsv, tradesToCsv } from "../lib/csv";
import { saveTextFile } from "../lib/tauri";
import { useApp } from "../store/app";

export type ExportKind = "trades" | "equity" | "metrics";

export function useExport() {
  return useCallback(async (kind: ExportKind = "trades") => {
    const { result, toast } = useApp.getState();
    if (!result) {
      toast({ kind: "info", title: "Nothing to export yet", body: "Run a backtest first (Ctrl+R)." });
      return;
    }
    const r = result.request;
    const stamp = new Date().toISOString().slice(0, 10);
    const base = `BackAxis_${r.symbol.replace(/[^A-Za-z0-9]+/g, "-")}_${r.strategy}_${r.timeframe}_${stamp}`;
    const content = kind === "trades" ? tradesToCsv(result) : kind === "equity" ? equityToCsv(result) : metricsToCsv(result);
    try {
      const path = await saveTextFile(`${base}_${kind}.csv`, content);
      if (path) toast({ kind: "success", title: `Exported ${kind} CSV`, body: path });
    } catch (e) {
      toast({ kind: "error", title: "Export failed", body: String(e) });
    }
  }, []);
}
