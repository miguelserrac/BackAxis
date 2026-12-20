import { api } from "../lib/api";
import { buildRequest, useApp } from "./app";

export async function saveCurrent() {
  const { result, toast, config, strategies } = useApp.getState();
  if (!result) return toast({ kind: "info", title: "Run a backtest before saving" });
  const r = result.request;
  const name = `${r.symbol} · ${result.strategy.name} · ${r.timeframe}`;
  const m = result.metrics;
  await api.saveBacktest(name, { ...buildRequest(config, strategies), ...r }, {
    total_return_pct: m.total_return_pct,
    sharpe: m.sharpe,
    max_drawdown_pct: m.max_drawdown_pct,
    total_trades: m.total_trades,
    win_rate_pct: m.win_rate_pct,
    strategy_name: result.strategy.name,
  });
  toast({ kind: "success", title: "Backtest saved", body: name });
}
