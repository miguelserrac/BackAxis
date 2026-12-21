import { i18n } from "../i18n";
import { api } from "./api";
import type { BacktestResult } from "./types";
import { useApp } from "../store/app";
import { useSync } from "../store/sync";

/**
 * Records the latest signal of a backtest as a pending paper trade: theoretical
 * signal at the last close, the strategy's average trade as the expected return
 * (the reference for the live drift). The simulated fill is added later by hand.
 */
export async function sendResultToPaper(r: BacktestResult): Promise<void> {
  const tr = i18n();
  const n = r.candles.t.length;
  const lastTrade = r.trades[r.trades.length - 1];
  const params = Object.entries(r.request.params).map(([k, v]) => `${k}=${v}`).join(" ");
  try {
    await api.savePaperTrade({
      symbol: r.request.symbol,
      strategy: r.strategy.id,
      reference: `${tr.strategyName(r.strategy.id, r.strategy.name)} ${params} · ${r.request.timeframe}`.trim(),
      direction: lastTrade?.direction === -1 ? -1 : 1,
      signal_time: r.candles.t[n - 1] ?? null,
      signal_price: r.candles.c[n - 1] ?? null,
      quantity: 0,
      fees: 0,
      expected_return_pct: r.metrics.avg_trade_pct ?? null,
      notes: "",
      source: "backtest",
    });
    useSync.getState().bump("paper");
    useApp.getState().toast({ kind: "success", title: tr.t("paper.sent"), body: tr.t("paper.sentBody", { symbol: r.request.symbol, strategy: tr.strategyName(r.strategy.id, r.strategy.name) }) });
  } catch (e) {
    useApp.getState().toast({ kind: "error", title: tr.t("scanner.sendPaper"), body: (e as Error).message });
  }
}
