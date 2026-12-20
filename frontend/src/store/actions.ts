import { i18n } from "../i18n";
import { api } from "../lib/api";
import { buildRequest, useApp } from "./app";

export async function saveCurrent() {
  const { result, toast, config, strategies } = useApp.getState();
  const { t, strategyName } = i18n();
  if (!result) return toast({ kind: "info", title: t("toast.runBeforeSave") });
  const r = result.request;
  const name = `${r.symbol} · ${strategyName(result.strategy.id, result.strategy.name)} · ${r.timeframe}`;
  const m = result.metrics;
  await api.saveBacktest(name, { ...buildRequest(config, strategies), ...r }, {
    total_return_pct: m.total_return_pct,
    sharpe: m.sharpe,
    max_drawdown_pct: m.max_drawdown_pct,
    total_trades: m.total_trades,
    win_rate_pct: m.win_rate_pct,
    strategy_name: result.strategy.name,
  });
  toast({ kind: "success", title: t("toast.saved"), body: name });
}
