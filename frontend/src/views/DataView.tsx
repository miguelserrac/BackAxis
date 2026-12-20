import { Archive, Database, ExternalLink, HardDrive, RefreshCw, Trash2 } from "lucide-react";
import { motion } from "motion/react";
import { useCallback, useEffect, useState } from "react";
import { i18n, useT } from "../i18n";
import { Button, IconButton, Spinner } from "../components/ui/Button";
import { Badge, Card, EmptyState, Skeleton, Tabs } from "../components/ui/Misc";
import { api } from "../lib/api";
import { fmt, toneClass } from "../lib/format";
import type { CachedSeries, SavedBacktest } from "../lib/types";
import { useApp, type Config } from "../store/app";

export function DataView() {
  const { t, strategyName } = useT();
  const [tab, setTab] = useState<"cache" | "saved">("cache");
  const [cache, setCache] = useState<{ series: CachedSeries[]; db_size_bytes: number; db_path: string } | null>(null);
  const [saved, setSaved] = useState<SavedBacktest[] | null>(null);
  const [busy, setBusy] = useState<string | null>(null);
  const engine = useApp((s) => s.engine);
  const toast = useApp((s) => s.toast);

  const load = useCallback(async () => {
    try {
      const [c, s] = await Promise.all([api.cache(), api.savedBacktests()]);
      setCache(c);
      setSaved(s);
    } catch (e) {
      toast({ kind: "error", title: i18n().t("data.loadFailed"), body: (e as Error).message });
    }
  }, [toast]);

  useEffect(() => {
    if (engine === "online") load();
  }, [engine, load]);

  const refresh = async (s: CachedSeries) => {
    setBusy(`${s.symbol}|${s.timeframe}`);
    try {
      const r = await api.refreshSeries(s.symbol, s.timeframe);
      const tr = i18n();
      toast({ kind: "success", title: tr.t("data.updated", { symbol: s.symbol, tf: s.timeframe }), body: tr.t("data.updatedBody", { n: r.rows.toLocaleString(tr.locale) }) });
      await load();
    } catch (e) {
      toast({ kind: "error", title: i18n().t("data.updateFailed"), body: (e as Error).message });
    } finally {
      setBusy(null);
    }
  };

  const remove = async (s: CachedSeries) => {
    await api.deleteSeries(s.symbol, s.timeframe);
    toast({ kind: "info", title: i18n().t("data.removed", { symbol: s.symbol, tf: s.timeframe }) });
    load();
  };

  const clearAll = async () => {
    if (!window.confirm(i18n().t("data.confirmClear"))) return;
    await api.clearCache();
    toast({ kind: "info", title: i18n().t("data.cleared") });
    load();
  };

  const openSeries = (s: CachedSeries) => {
    const st = useApp.getState();
    st.setConfig({ symbol: s.symbol, timeframe: s.timeframe, start: fmt.date(s.first_ts), end: fmt.date(s.last_ts) });
    st.setView("backtest");
  };

  const openSaved = (b: SavedBacktest) => {
    const st = useApp.getState();
    const r = b.request;
    const patch: Partial<Config> = {
      symbol: r.symbol,
      timeframe: r.timeframe,
      start: r.start ?? st.config.start,
      end: r.end ?? st.config.end,
      strategy: r.strategy,
      params: { ...st.config.params, [r.strategy]: r.params },
      initialCapital: r.initial_capital,
      commissionPct: r.commission_pct,
      slippagePct: r.slippage_pct,
      positionSizePct: r.position_size_pct,
      stopLossEnabled: r.stop_loss_pct !== null,
      stopLossPct: r.stop_loss_pct ?? st.config.stopLossPct,
      takeProfitEnabled: r.take_profit_pct !== null,
      takeProfitPct: r.take_profit_pct ?? st.config.takeProfitPct,
    };
    st.runBacktest(patch);
  };

  const removeSaved = async (b: SavedBacktest) => {
    await api.deleteBacktest(b.id);
    load();
  };

  const totalRows = cache?.series.reduce((s, x) => s + x.rows, 0) ?? 0;

  return (
    <div className="flex min-h-0 min-w-0 flex-1 flex-col gap-2.5 p-2.5">
      <div className="grid grid-cols-4 gap-px overflow-hidden rounded-[6px] border border-line bg-line">
        {[
          { label: t("data.cachedSeries"), value: cache ? fmt.int(cache.series.length) : null, icon: <Database className="h-4 w-4" /> },
          { label: t("data.storedCandles"), value: cache ? fmt.int(totalRows) : null, icon: <Archive className="h-4 w-4" /> },
          { label: t("data.dbSize"), value: cache ? fmt.bytes(cache.db_size_bytes) : null, icon: <HardDrive className="h-4 w-4" /> },
          { label: t("data.savedBacktests"), value: saved ? fmt.int(saved.length) : null, icon: <Archive className="h-4 w-4" /> },
        ].map((k, i) => (
          <motion.div
            key={i}
            initial={{ opacity: 0, y: 6 }}
            animate={{ opacity: 1, y: 0 }}
            transition={{ delay: i * 0.05, duration: 0.4, ease: [0.22, 1, 0.36, 1] }}
            className="flex items-center gap-3 bg-surface-solid px-3.5 py-3"
          >
            <div className="flex h-8 w-8 items-center justify-center rounded-full border border-line text-ink-3">{k.icon}</div>
            <div className="min-w-0">
              <div className="eyebrow truncate">{k.label}</div>
              {k.value === null ? <Skeleton className="mt-1 h-5 w-16" /> : <div className="num text-lg font-medium text-ink">{k.value}</div>}
            </div>
          </motion.div>
        ))}
      </div>

      <Card className="min-h-0 flex-1" bodyClass="flex flex-col">
        <Tabs
          value={tab}
          onChange={setTab}
          tabs={[
            { value: "cache", label: t("data.tabCache"), icon: <Database className="h-3.5 w-3.5" />, count: cache?.series.length },
            { value: "saved", label: t("data.tabSaved"), icon: <Archive className="h-3.5 w-3.5" />, count: saved?.length },
          ]}
          right={
            <>
              <Button size="sm" variant="ghost" icon={<RefreshCw className="h-3 w-3" />} onClick={load}>
                {t("common.reload")}
              </Button>
              {tab === "cache" && (
                <Button size="sm" variant="danger" icon={<Trash2 className="h-3 w-3" />} onClick={clearAll} disabled={!cache?.series.length}>
                  {t("data.clearCache")}
                </Button>
              )}
            </>
          }
        />
        <div className="min-h-0 flex-1 overflow-auto" data-selectable>
          {tab === "cache" ? (
            !cache ? (
              <div className="space-y-2 p-3">{Array.from({ length: 5 }).map((_, i) => <Skeleton key={i} className="h-7" />)}</div>
            ) : !cache.series.length ? (
              <EmptyState icon={<Database className="h-5 w-5" />} title={t("data.cacheEmptyTitle")} body={t("data.cacheEmptyBody")} />
            ) : (
              <table className="w-full text-xs">
                <thead className="eyebrow sticky top-0 bg-surface-2">
                  <tr>
                    {[t("data.cols.symbol"), t("data.cols.timeframe"), t("data.cols.source"), t("data.cols.first"), t("data.cols.last"), t("data.cols.candles"), t("data.cols.size"), t("data.cols.updated"), ""].map((h, i) => (
                      <th key={h + i} className={`px-3 py-2 font-semibold ${i >= 5 && i <= 6 ? "text-right" : "text-left"}`}>
                        {h}
                      </th>
                    ))}
                  </tr>
                </thead>
                <tbody className="divide-y divide-line/70">
                  {cache.series.map((s, ri) => {
                    const key = `${s.symbol}|${s.timeframe}`;
                    const intraday = s.timeframe !== "1d" && s.timeframe !== "1wk";
                    return (
                      <tr key={key} className="row-in hover:bg-surface-2" style={{ animationDelay: `${Math.min(ri, 20) * 25}ms` }}>
                        <td className="num px-3 py-1.5 font-semibold text-ink">{s.symbol}</td>
                        <td className="num px-3 py-1.5 text-ink-2">{s.timeframe}</td>
                        <td className="px-3 py-1.5">
                          <Badge>{s.source}</Badge>
                        </td>
                        <td className="num px-3 py-1.5 text-ink-2">{fmt.date(s.first_ts, intraday)}</td>
                        <td className="num px-3 py-1.5 text-ink-2">{fmt.date(s.last_ts, intraday)}</td>
                        <td className="num px-3 py-1.5 text-right text-ink">{fmt.int(s.rows)}</td>
                        <td className="num px-3 py-1.5 text-right text-ink-3">{fmt.bytes(s.size_bytes)}</td>
                        <td className="px-3 py-1.5 text-ink-3">{fmt.ago(s.updated_at)}</td>
                        <td className="px-3 py-1.5">
                          <div className="flex justify-end gap-0.5">
                            <IconButton label={t("data.open")} onClick={() => openSeries(s)}>
                              <ExternalLink className="h-3.5 w-3.5" />
                            </IconButton>
                            <IconButton label={t("data.refresh")} onClick={() => refresh(s)} disabled={s.source === "csv" || busy === key}>
                              {busy === key ? <Spinner /> : <RefreshCw className="h-3.5 w-3.5" />}
                            </IconButton>
                            <IconButton label={t("data.remove")} onClick={() => remove(s)}>
                              <Trash2 className="h-3.5 w-3.5" />
                            </IconButton>
                          </div>
                        </td>
                      </tr>
                    );
                  })}
                </tbody>
              </table>
            )
          ) : !saved ? (
            <div className="space-y-2 p-3">{Array.from({ length: 5 }).map((_, i) => <Skeleton key={i} className="h-7" />)}</div>
          ) : !saved.length ? (
            <EmptyState icon={<Archive className="h-5 w-5" />} title={t("data.savedEmptyTitle")} body={t("data.savedEmptyBody")} />
          ) : (
            <table className="w-full text-xs">
              <thead className="eyebrow sticky top-0 bg-surface-2">
                <tr>
                  {[t("data.cols.name"), t("data.cols.saved"), t("data.cols.range"), t("data.cols.ret"), t("data.cols.sharpe"), t("data.cols.maxDD"), t("data.cols.trades"), ""].map((h, i) => (
                    <th key={h + i} className={`px-3 py-2 font-semibold ${i >= 3 && i <= 6 ? "text-right" : "text-left"}`}>
                      {h}
                    </th>
                  ))}
                </tr>
              </thead>
              <tbody className="divide-y divide-line/70">
                {saved.map((b, ri) => (
                  <tr key={b.id} className="row-in hover:bg-surface-2" style={{ animationDelay: `${Math.min(ri, 20) * 25}ms` }}>
                    <td className="px-3 py-1.5">
                      <div className="font-medium text-ink">
                        {b.request.symbol} · {strategyName(b.request.strategy, b.summary.strategy_name ?? b.request.strategy)} · {b.request.timeframe}
                      </div>
                      <div className="num text-[10.5px] text-ink-3">
                        {Object.entries(b.request.params)
                          .map(([k, v]) => `${k}=${v}`)
                          .join(" · ")}
                      </div>
                    </td>
                    <td className="px-3 py-1.5 text-ink-3">{fmt.ago(b.created_at)}</td>
                    <td className="num px-3 py-1.5 text-ink-2">
                      {b.request.start ?? "…"} → {b.request.end ?? t("data.today")}
                    </td>
                    <td className={`num px-3 py-1.5 text-right font-medium ${toneClass(b.summary.total_return_pct)}`}>{fmt.pct(b.summary.total_return_pct)}</td>
                    <td className="num px-3 py-1.5 text-right text-ink">{fmt.num(b.summary.sharpe)}</td>
                    <td className="num px-3 py-1.5 text-right text-neg">{fmt.pct(b.summary.max_drawdown_pct, 1, false)}</td>
                    <td className="num px-3 py-1.5 text-right text-ink-2">{fmt.int(b.summary.total_trades)}</td>
                    <td className="px-3 py-1.5">
                      <div className="flex justify-end gap-1">
                        <Button size="sm" onClick={() => openSaved(b)}>
                          {t("data.openRun")}
                        </Button>
                        <IconButton label={t("common.delete")} onClick={() => removeSaved(b)}>
                          <Trash2 className="h-3.5 w-3.5" />
                        </IconButton>
                      </div>
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          )}
        </div>
        {cache && (
          <div className="num truncate border-t border-line px-3.5 py-1.5 text-[10.5px] text-ink-3" title={cache.db_path}>
            {cache.db_path}
          </div>
        )}
      </Card>
    </div>
  );
}
