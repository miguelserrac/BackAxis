import clsx from "clsx";
import { AppWindow, ArrowDown, ArrowUp, CloudOff, ExternalLink, NotebookPen, Plus, Radar, Trash2 } from "lucide-react";
import { motion } from "motion/react";
import { useEffect, useMemo, useState } from "react";
import { create } from "zustand";
import { persist } from "zustand/middleware";
import { Button, IconButton } from "../components/ui/Button";
import { Label, NumberInput, Segmented, Select } from "../components/ui/Field";
import { JobProgress } from "../components/ui/JobProgress";
import { Badge, Card, EmptyState, Skeleton } from "../components/ui/Misc";
import { PopOutButton } from "../components/windows/PopOutButton";
import { useJob } from "../hooks/useJob";
import { i18n, useT } from "../i18n";
import { api } from "../lib/api";
import { fmt } from "../lib/format";
import { notify } from "../lib/notify";
import { multiWindow } from "../lib/windowing";
import { openInNewWorkspace } from "../lib/windowActions";
import type { ScanResult, ScanRow, Timeframe, Watchlist } from "../lib/types";
import { resolveParams, useApp } from "../store/app";
import { useDataVersion } from "../store/sync";

type Filter = "all" | "active" | "buy" | "sell";
type SortKey = "symbol" | "bar_time" | "close" | "strategy" | "signal" | "regime" | "source";

interface ScannerState {
  watchlistId: number | null;
  symbols: string;
  strategies: string[];
  timeframe: Timeframe;
  lookback: number;
  result: ScanResult | null;
  /** Active signals of the previous scan, to notify only about new ones. */
  seen: string[];
  set: (p: Partial<Omit<ScannerState, "set">>) => void;
}

const useScanner = create<ScannerState>()(
  persist(
    (set) => ({
      watchlistId: null,
      symbols: "SPY, QQQ, GLD, TLT, BTC/USDT",
      strategies: ["ma_cross"],
      timeframe: "1d",
      lookback: 400,
      result: null,
      seen: [],
      set,
    }),
    {
      name: "backaxis-scanner",
      partialize: (s) => ({ watchlistId: s.watchlistId, symbols: s.symbols, strategies: s.strategies, timeframe: s.timeframe, lookback: s.lookback, seen: s.seen }),
    },
  ),
);

const SIGNAL_ORDER = { long_entry: 0, short_entry: 1, exit: 2, none: 3 } as const;
const TIMEFRAMES: Timeframe[] = ["15m", "1h", "4h", "1d", "1wk"];
const activeKey = (r: ScanRow) => `${r.symbol}|${r.strategy}|${r.signal}|${r.bar_time}`;

export function ScannerView() {
  const { t, tx, strategyName } = useT();
  const s = useScanner();
  const engine = useApp((st) => st.engine);
  const strategies = useApp((st) => st.strategies);
  const [watchlists, setWatchlists] = useState<Watchlist[]>([]);
  const [filter, setFilter] = useState<Filter>("all");
  const [strategyFilter, setStrategyFilter] = useState("all");
  const [sort, setSort] = useState<{ key: SortKey; dir: 1 | -1 }>({ key: "signal", dir: 1 });
  const job = useJob();
  const wlVersion = useDataVersion("watchlists");

  useEffect(() => {
    if (engine === "online") api.watchlists().then(setWatchlists).catch(() => undefined);
  }, [engine, wlVersion]);

  const symbolsList = s.symbols.split(/[,\s]+/).map((x) => x.trim().toUpperCase()).filter(Boolean);

  const run = async () => {
    const st = useApp.getState();
    const tr = i18n();
    const chosen = s.strategies.filter((id) => strategies.some((x) => x.id === id));
    if (!chosen.length) return;
    try {
      const res = await job.run((id) =>
        api.scan(
          {
            symbols: s.watchlistId ? [] : symbolsList,
            watchlist_id: s.watchlistId,
            strategies: chosen.map((sid) => ({ strategy: sid, params: resolveParams(st.config, strategies, sid), custom_spec: st.customSpecs[sid] })),
            timeframe: s.timeframe,
            lookback_bars: s.lookback,
            price_adjustment: st.config.priceAdjustment,
            direction: st.config.direction,
          },
          id,
        ),
      );
      if (!res) {
        st.toast({ kind: "info", title: tr.t("robust.jobs.cancelled") });
        return;
      }
      st.log("scanner", res.log);
      const active = res.rows.filter((r) => r.ok && r.signal && r.signal !== "none");
      const fresh = active.filter((r) => !s.seen.includes(activeKey(r)));
      s.set({ result: res, seen: active.map(activeKey) });
      if (fresh.length) {
        const list = fresh.slice(0, 6).map((r) => `${r.symbol} · ${tr.tx(`scanner.signals.${r.signal}`, r.signal ?? "")} · ${tr.strategyName(r.strategy, r.strategy_name)}`).join("\n");
        void notify("scanner", tr.t("scanner.notifyTitle"), tr.t("scanner.notifyBody", { list: fresh.length > 6 ? `${list}\n…` : list }));
      }
    } catch (e) {
      st.toast({ kind: "error", title: tr.t("scanner.failed"), body: (e as Error).message });
    }
  };

  const rows = useMemo(() => {
    const all = s.result?.rows ?? [];
    const filtered = all.filter((r) => {
      if (strategyFilter !== "all" && r.strategy !== strategyFilter) return false;
      if (filter === "active") return r.ok && r.signal !== "none";
      if (filter === "buy") return r.ok && r.signal === "long_entry";
      if (filter === "sell") return r.ok && (r.signal === "short_entry" || r.signal === "exit");
      return true;
    });
    const val = (r: ScanRow): string | number => {
      switch (sort.key) {
        case "signal":
          return r.ok ? SIGNAL_ORDER[r.signal ?? "none"] : 9;
        case "bar_time":
          return r.bar_time ?? 0;
        case "close":
          return r.close ?? 0;
        case "strategy":
          return r.strategy_name;
        case "regime":
          return r.regime ?? "z";
        case "source":
          return r.source ?? "z";
        default:
          return r.symbol;
      }
    };
    return [...filtered].sort((a, b) => {
      const x = val(a);
      const y = val(b);
      return (x < y ? -1 : x > y ? 1 : a.symbol.localeCompare(b.symbol)) * sort.dir;
    });
  }, [s.result, filter, strategyFilter, sort]);

  const openBacktest = (r: ScanRow, newWindow = false) => {
    const st = useApp.getState();
    const patch = {
      symbol: r.symbol,
      timeframe: r.timeframe,
      strategy: r.strategy,
      params: { ...st.config.params, ...(r.params ? { [r.strategy]: r.params } : {}) },
    };
    if (newWindow) return void openInNewWorkspace(patch);
    st.setConfig(patch);
    void st.runBacktest();
  };

  const sendPaper = async (r: ScanRow) => {
    const tr = i18n();
    try {
      await api.savePaperTrade({
        symbol: r.symbol,
        strategy: r.strategy,
        reference: `${tr.strategyName(r.strategy, r.strategy_name)} · ${tr.tx(`scanner.signals.${r.signal}`, r.signal ?? "")} · ${r.timeframe}`,
        direction: r.signal === "short_entry" ? -1 : 1,
        signal_time: r.bar_time ?? null,
        signal_price: r.close ?? null,
        quantity: 0,
        fees: 0,
        notes: "",
        source: "scanner",
      });
      useApp.getState().toast({ kind: "success", title: tr.t("paper.sent"), body: tr.t("paper.sentBody", { symbol: r.symbol, strategy: tr.strategyName(r.strategy, r.strategy_name) }) });
    } catch (e) {
      useApp.getState().toast({ kind: "error", title: tr.t("scanner.sendPaper"), body: (e as Error).message });
    }
  };

  const cols: { key: SortKey | null; label: string; right?: boolean }[] = [
    { key: "symbol", label: t("scanner.cols.symbol") },
    { key: null, label: t("scanner.cols.timeframe") },
    { key: "bar_time", label: t("scanner.cols.bar") },
    { key: "close", label: t("scanner.cols.close"), right: true },
    { key: "strategy", label: t("scanner.cols.strategy") },
    { key: "signal", label: t("scanner.cols.signal") },
    { key: "regime", label: t("scanner.cols.regime") },
    { key: "source", label: t("scanner.cols.source") },
    { key: null, label: t("scanner.cols.actions") },
  ];
  const summary = s.result ? t("scanner.summary", { n: s.result.symbols.length, a: s.result.active, e: s.result.errors }) : null;

  return (
    <div className="flex min-h-0 min-w-0 flex-1 gap-2.5 p-2.5">
      <Card
        className="w-[320px] shrink-0"
        title={
          <>
            <Radar className="h-4 w-4 text-ink-3" aria-hidden /> {t("scanner.title")}
          </>
        }
        actions={<PopOutButton kind="scanner" />}
        bodyClass="flex flex-col"
      >
        <div className="min-h-0 flex-1 space-y-3 overflow-y-auto p-3">
          <div>
            <Label>{t("scanner.universe")}</Label>
            <Select
              value={String(s.watchlistId ?? "")}
              onChange={(v) => s.set({ watchlistId: v ? Number(v) : null })}
              options={[{ value: "", label: t("scanner.noWatchlist") }, ...watchlists.map((w) => ({ value: String(w.id), label: `${w.name} (${w.symbols.length})` }))]}
            />
            {!s.watchlistId && (
              <textarea
                value={s.symbols}
                onChange={(e) => s.set({ symbols: e.target.value })}
                rows={3}
                aria-label={t("scanner.universe")}
                placeholder={t("scanner.symbolsPlaceholder")}
                className="num focus-ring mt-1.5 w-full resize-none rounded-[5px] border border-line bg-surface-solid px-2 py-1.5 text-xs text-ink outline-none"
              />
            )}
          </div>
          <div>
            <Label>{t("scanner.strategies")}</Label>
            <div className="space-y-1.5">
              {s.strategies.map((sid, i) => (
                <div key={`${sid}-${i}`} className="flex items-center gap-1.5">
                  <Select
                    className="min-w-0 flex-1"
                    value={sid}
                    onChange={(v) => s.set({ strategies: s.strategies.map((x, k) => (k === i ? v : x)) })}
                    options={strategies.map((x) => ({ value: x.id, label: strategyName(x.id, x.name) }))}
                  />
                  <IconButton label={t("scanner.removeStrategy")} disabled={s.strategies.length === 1} onClick={() => s.set({ strategies: s.strategies.filter((_, k) => k !== i) })}>
                    <Trash2 className="h-3.5 w-3.5" />
                  </IconButton>
                </div>
              ))}
              {s.strategies.length < 6 && (
                <Button size="sm" variant="ghost" icon={<Plus className="h-3 w-3" />} onClick={() => s.set({ strategies: [...s.strategies, strategies.find((x) => !s.strategies.includes(x.id))?.id ?? "ma_cross"] })}>
                  {t("scanner.addStrategy")}
                </Button>
              )}
            </div>
          </div>
          <div className="grid grid-cols-2 gap-2">
            <div>
              <Label>{t("scanner.cols.timeframe")}</Label>
              <Select value={s.timeframe} onChange={(timeframe) => s.set({ timeframe })} options={TIMEFRAMES.map((x) => ({ value: x, label: x === "1wk" ? "1W" : x.toUpperCase() }))} />
            </div>
            <div>
              <Label>
                <span title={t("scanner.lookbackHint")}>{t("scanner.lookback")}</span>
              </Label>
              <NumberInput value={s.lookback} onChange={(lookback) => s.set({ lookback })} min={60} max={5000} step={50} integer />
            </div>
          </div>
          <Button variant="primary" className="w-full" icon={<Radar className="h-3.5 w-3.5" />} loading={job.running} disabled={engine !== "online" || (!s.watchlistId && !symbolsList.length)} onClick={run}>
            {t("scanner.run")}
          </Button>
          <JobProgress job={job} onCancel={job.cancel} />
          <p className="text-[11px] leading-relaxed text-ink-3">{t("scanner.note")}</p>
        </div>
      </Card>

      <Card
        className="min-w-0 flex-1"
        title={
          <>
            {t("scanner.title")} {summary && <span className="num text-[11px] font-normal text-ink-3">{summary}</span>}
          </>
        }
        actions={
          <div className="flex items-center gap-1.5">
            <Segmented size="sm" value={filter} onChange={setFilter} options={(["all", "active", "buy", "sell"] as const).map((f) => ({ value: f, label: t(`scanner.filters.${f}`) }))} />
            <Select
              className="w-[170px]"
              value={strategyFilter}
              onChange={setStrategyFilter}
              options={[{ value: "all", label: t("scanner.allStrategies") }, ...(s.result?.strategies ?? []).map((x) => ({ value: x.id, label: strategyName(x.id, x.name) }))]}
            />
          </div>
        }
        bodyClass="overflow-auto"
      >
        {job.running && !s.result ? (
          <div className="space-y-2 p-3">
            {Array.from({ length: 8 }).map((_, i) => (
              <Skeleton key={i} className="h-7" />
            ))}
          </div>
        ) : !s.result ? (
          <EmptyState icon={<Radar className="h-5 w-5" />} title={t("scanner.emptyTitle")} body={t("scanner.emptyBody")} />
        ) : (
          <table className="w-full text-xs" data-selectable>
            <thead className="eyebrow sticky top-0 z-10 bg-surface-2">
              <tr>
                {cols.map((c, i) => (
                  <th key={i} scope="col" aria-sort={c.key && sort.key === c.key ? (sort.dir === 1 ? "ascending" : "descending") : undefined} className={clsx("px-3 py-2 font-semibold whitespace-nowrap", c.right ? "text-right" : "text-left")}>
                    {c.key ? (
                      <button
                        className="focus-ring inline-flex items-center gap-1 rounded-[3px] hover:text-ink"
                        title={t("scanner.sortBy", { col: c.label })}
                        onClick={() => setSort((p) => ({ key: c.key as SortKey, dir: p.key === c.key ? (-p.dir as 1 | -1) : 1 }))}
                      >
                        {c.label}
                        {sort.key === c.key && (sort.dir === 1 ? <ArrowUp className="h-3 w-3" aria-hidden /> : <ArrowDown className="h-3 w-3" aria-hidden />)}
                      </button>
                    ) : (
                      c.label
                    )}
                  </th>
                ))}
              </tr>
            </thead>
            <tbody className="divide-y divide-line/70">
              {rows.map((r, ri) => {
                const intraday = r.timeframe !== "1d" && r.timeframe !== "1wk";
                const active = r.ok && r.signal !== "none";
                return (
                  <motion.tr key={`${r.symbol}|${r.strategy}`} initial={{ opacity: 0 }} animate={{ opacity: 1 }} transition={{ delay: Math.min(ri, 20) * 0.02 }} className="hover:bg-surface-2">
                    <td className="num px-3 py-1.5 font-semibold text-ink">{r.symbol}</td>
                    <td className="num px-3 py-1.5 text-ink-2">{r.timeframe === "1wk" ? "1W" : r.timeframe.toUpperCase()}</td>
                    <td className="num px-3 py-1.5 text-ink-2">{r.bar_time ? fmt.date(r.bar_time, intraday) : "—"}</td>
                    <td className="num px-3 py-1.5 text-right text-ink">{r.close !== undefined ? fmt.price(r.close) : "—"}</td>
                    <td className="px-3 py-1.5 text-ink-2">{strategyName(r.strategy, r.strategy_name)}</td>
                    <td className="px-3 py-1.5">
                      {r.ok ? (
                        <span className={clsx("inline-flex items-center gap-1.5 font-medium", active ? "text-ink" : "text-ink-3")}>
                          {active && <span className={clsx("h-1.5 w-1.5 rounded-full", r.signal === "long_entry" ? "bg-pos" : r.signal === "short_entry" ? "bg-neg" : "bg-ink-3")} aria-hidden />}
                          {tx(`scanner.signals.${r.signal}`, r.signal ?? "")}
                        </span>
                      ) : (
                        <span className="text-neg" title={r.error}>
                          {r.error?.slice(0, 60)}
                        </span>
                      )}
                    </td>
                    <td className="px-3 py-1.5 whitespace-nowrap text-ink-2">
                      {r.ok ? (
                        <>
                          {r.regime ? tx(`scanner.regimes.${r.regime}`, r.regime, { n: 200 }) : t("scanner.regimes.na")}
                          {r.regime_aligned !== null && r.regime_aligned !== undefined && (
                            <span className="ml-1.5 text-ink-3">· {r.regime_aligned ? t("scanner.aligned") : t("scanner.against")}</span>
                          )}
                        </>
                      ) : (
                        "—"
                      )}
                    </td>
                    <td className="px-3 py-1.5">
                      {r.source && (
                        <span className="inline-flex items-center gap-1 text-ink-2">
                          {r.source === "offline" && <CloudOff className="h-3 w-3" aria-hidden />}
                          <Badge>{tx(`scanner.sources.${r.source}`, r.source)}</Badge>
                        </span>
                      )}
                    </td>
                    <td className="px-3 py-1.5">
                      {r.ok && (
                        <div className="flex justify-end gap-0.5">
                          <IconButton label={t("scanner.openBacktest")} onClick={() => openBacktest(r)}>
                            <ExternalLink className="h-3.5 w-3.5" />
                          </IconButton>
                          {multiWindow && (
                            <IconButton label={t("scanner.openWindow")} onClick={() => openBacktest(r, true)}>
                              <AppWindow className="h-3.5 w-3.5" />
                            </IconButton>
                          )}
                          <IconButton label={t("scanner.sendPaper")} onClick={() => sendPaper(r)}>
                            <NotebookPen className="h-3.5 w-3.5" />
                          </IconButton>
                        </div>
                      )}
                    </td>
                  </motion.tr>
                );
              })}
            </tbody>
          </table>
        )}
      </Card>
    </div>
  );
}
