import clsx from "clsx";
import { Archive, GitCompareArrows, History, Pencil, Play, Trash2, X } from "lucide-react";
import { AnimatePresence, motion } from "motion/react";
import { useEffect, useMemo, useState } from "react";
import { CartesianGrid, Legend, Line, LineChart, ResponsiveContainer, Tooltip, XAxis, YAxis } from "recharts";
import { useT } from "../../i18n";
import { api } from "../../lib/api";
import { fmt, toneClass } from "../../lib/format";
import { seriesColor } from "../../lib/palette";
import type { Metrics, SavedBacktest } from "../../lib/types";
import { useApp, type Config } from "../../store/app";
import { Button, IconButton } from "../ui/Button";
import { Label, TextInput } from "../ui/Field";
import { Badge, EmptyState, Skeleton } from "../ui/Misc";
import { Dialog } from "../ui/Overlay";
import { useDataVersion } from "../../store/sync";

const DELTA_ROWS: { key: keyof Metrics; label: string; f: (v: number | null) => string; higher: boolean }[] = [
  { key: "total_return_pct", label: "metrics.totalReturn", f: (v) => fmt.pct(v), higher: true },
  { key: "cagr_pct", label: "metrics.cagr", f: (v) => fmt.pct(v), higher: true },
  { key: "sharpe", label: "metrics.sharpe", f: (v) => fmt.num(v), higher: true },
  { key: "sortino", label: "metrics.sortino", f: (v) => fmt.num(v), higher: true },
  { key: "max_drawdown_pct", label: "metrics.maxDD", f: (v) => fmt.pct(v, 2, false), higher: true },
  { key: "win_rate_pct", label: "metrics.winRate", f: (v) => fmt.pct(v, 1, false), higher: true },
  { key: "profit_factor", label: "metrics.profitFactor", f: (v) => fmt.num(v), higher: true },
  { key: "total_trades", label: "metrics.totalTrades", f: (v) => fmt.int(v), higher: false },
];

export function openSnapshot(b: SavedBacktest) {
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
    stopLossEnabled: r.stop_loss_pct !== null || !!r.stop_atr,
    stopMode: r.stop_atr ? "atr" : "pct",
    stopLossPct: r.stop_loss_pct ?? st.config.stopLossPct,
    stopAtr: r.stop_atr ?? st.config.stopAtr,
    takeProfitEnabled: r.take_profit_pct !== null,
    takeProfitPct: r.take_profit_pct ?? st.config.takeProfitPct,
    direction: r.direction ?? "long",
    sizing: r.sizing ?? "percent",
    spreadPct: r.spread_pct ?? 0,
  };
  st.runBacktest(patch);
}

export function Journal({ saved, reload }: { saved: SavedBacktest[] | null; reload: () => void }) {
  const { t, tx, strategyName } = useT();
  const [selected, setSelected] = useState<number[]>([]);
  const [comparing, setComparing] = useState<SavedBacktest[] | null>(null);
  const [editing, setEditing] = useState<SavedBacktest | null>(null);
  const [form, setForm] = useState({ name: "", tags: "", notes: "" });
  const [dataCheck, setDataCheck] = useState<Record<string, { status: string }>>({});
  const cacheVersion = useDataVersion("cache");
  useEffect(() => {
    if (!saved?.some((b) => b.repro?.data)) return;
    api.snapshotDataCheck().then(setDataCheck).catch(() => undefined);
  }, [saved, cacheVersion]);

  const toggle = (id: number) => setSelected((s) => (s.includes(id) ? s.filter((x) => x !== id) : [...s, id]));

  const startCompare = async () => {
    const all = await api.savedBacktests(true);
    setComparing(selected.map((id) => all.find((b) => b.id === id)!).filter(Boolean));
  };

  const saveEdit = async () => {
    if (!editing) return;
    await api.updateBacktest(editing.id, { name: form.name, tags: form.tags.split(",").map((x) => x.trim()).filter(Boolean), notes: form.notes });
    setEditing(null);
    reload();
  };

  const curves = useMemo(() => {
    if (!comparing) return [];
    const rows = new Map<number, Record<string, number>>();
    comparing.forEach((b, k) => (b.curve ?? []).forEach(([ts, v]) => rows.set(ts, { ...(rows.get(ts) ?? { t: ts }), [`s${k}`]: v })));
    return [...rows.values()].sort((a, b) => a.t - b.t);
  }, [comparing]);

  if (!saved) return <div className="space-y-2 p-3">{Array.from({ length: 5 }).map((_, i) => <Skeleton key={i} className="h-7" />)}</div>;
  if (!saved.length) return <EmptyState icon={<Archive className="h-5 w-5" />} title={t("data.savedEmptyTitle")} body={t("data.savedEmptyBody")} />;

  return (
    <div className="flex h-full min-h-0 flex-col">
      <div className="flex h-9 shrink-0 items-center gap-2 border-b border-line px-3 text-[11px] text-ink-3">
        <span>{t("journal.selectHint")}</span>
        <Button size="sm" className="ml-auto" icon={<GitCompareArrows className="h-3 w-3" />} disabled={selected.length < 2} onClick={startCompare}>
          {t("journal.compare")} {selected.length > 1 && `(${selected.length})`}
        </Button>
      </div>
      <div className="min-h-0 flex-1 overflow-auto" data-selectable>
        <table className="w-full text-xs">
          <thead className="eyebrow sticky top-0 z-10 bg-surface-2">
            <tr>
              <th className="w-8 px-3 py-2" />
              {[t("data.cols.name"), t("journal.tags"), t("data.cols.saved"), t("data.cols.ret"), t("data.cols.sharpe"), t("data.cols.maxDD"), t("data.cols.trades"), ""].map((h, i) => (
                <th key={i} className={clsx("px-3 py-2 font-semibold", i >= 3 && i <= 6 ? "text-right" : "text-left")}>{h}</th>
              ))}
            </tr>
          </thead>
          <tbody className="divide-y divide-line/70">
            {saved.map((b, ri) => {
              const on = selected.includes(b.id);
              const k = selected.indexOf(b.id);
              return (
                <tr key={b.id} className={clsx("row-in", on ? "bg-accent-soft" : "hover:bg-surface-2")} style={{ animationDelay: `${Math.min(ri, 20) * 25}ms` }}>
                  <td className="px-3 py-1.5">
                    <button onClick={() => toggle(b.id)} className={clsx("focus-ring flex h-3.5 w-3.5 items-center justify-center rounded-[3px] border transition-colors", on ? "border-accent bg-accent" : "border-line-strong")}
                      style={on ? { background: seriesColor(k), borderColor: seriesColor(k) } : undefined} title={t("journal.select")}
                      role="checkbox" aria-checked={on} aria-label={t("a11y.selectRow", { name: b.name })} />
                  </td>
                  <td className="max-w-[320px] px-3 py-1.5">
                    <div className="flex min-w-0 items-center gap-1.5">
                      <span className="truncate font-medium text-ink">{b.name}</span>
                      {dataCheck[String(b.id)]?.status === "changed" && (
                        <span className="inline-flex shrink-0 items-center gap-1 text-[10.5px] text-warn" title={t("repro.changedHint")}>
                          <History className="h-3 w-3" aria-hidden /> {t("repro.changed")}
                        </span>
                      )}
                    </div>
                    <div className="num truncate text-[10.5px] text-ink-3">
                      {b.request.symbol} · {strategyName(b.request.strategy, b.summary.strategy_name ?? b.request.strategy)} · {b.request.timeframe}
                      {b.notes && <span className="font-sans"> — {b.notes}</span>}
                    </div>
                  </td>
                  <td className="px-3 py-1.5">
                    <div className="flex flex-wrap gap-1">{b.tags.map((tag) => <Badge key={tag}>{tag}</Badge>)}</div>
                  </td>
                  <td className="px-3 py-1.5 whitespace-nowrap text-ink-3">{fmt.ago(b.created_at)}</td>
                  <td className={`num px-3 py-1.5 text-right font-medium ${toneClass(b.summary.total_return_pct)}`}>{fmt.pct(b.summary.total_return_pct)}</td>
                  <td className="num px-3 py-1.5 text-right text-ink">{fmt.num(b.summary.sharpe)}</td>
                  <td className="num px-3 py-1.5 text-right text-neg">{fmt.pct(b.summary.max_drawdown_pct, 1, false)}</td>
                  <td className="num px-3 py-1.5 text-right text-ink-2">{fmt.int(b.summary.total_trades)}</td>
                  <td className="px-3 py-1.5">
                    <div className="flex justify-end gap-0.5">
                      <IconButton label={t("journal.edit")} onClick={() => { setEditing(b); setForm({ name: b.name, tags: b.tags.join(", "), notes: b.notes }); }}>
                        <Pencil className="h-3.5 w-3.5" />
                      </IconButton>
                      <IconButton label={t("data.openRun")} onClick={() => openSnapshot(b)}>
                        <Play className="h-3.5 w-3.5" />
                      </IconButton>
                      <IconButton label={t("common.delete")} onClick={async () => { await api.deleteBacktest(b.id); reload(); }}>
                        <Trash2 className="h-3.5 w-3.5" />
                      </IconButton>
                    </div>
                  </td>
                </tr>
              );
            })}
          </tbody>
        </table>
      </div>

      <AnimatePresence>
        {comparing && (
          <motion.div initial={{ height: 0, opacity: 0 }} animate={{ height: "55%", opacity: 1 }} exit={{ height: 0, opacity: 0 }} transition={{ type: "spring", stiffness: 380, damping: 40 }}
            className="shrink-0 overflow-hidden border-t border-line">
            <div className="flex h-full min-h-0 flex-col">
              <div className="flex h-9 shrink-0 items-center justify-between px-3">
                <span className="text-[12px] font-semibold text-ink">{t("journal.deltaTitle")}</span>
                <IconButton label="×" onClick={() => setComparing(null)}>
                  <X className="h-3.5 w-3.5" />
                </IconButton>
              </div>
              <div className="grid min-h-0 flex-1 grid-cols-1 gap-3 px-3 pb-3 xl:grid-cols-[minmax(0,1fr)_minmax(0,1fr)]">
                <div className="overflow-auto rounded-[6px] border border-line">
                  <table className="w-full text-xs">
                    <thead className="eyebrow sticky top-0 bg-surface-2">
                      <tr>
                        <th className="px-3 py-1.5 text-left font-semibold" />
                        {comparing.map((b, k) => (
                          <th key={b.id} className="px-3 py-1.5 text-right font-semibold">
                            <span className="inline-flex items-center gap-1"><span className="h-2 w-2 rounded-sm" style={{ background: seriesColor(k) }} />{b.name.slice(0, 18)}</span>
                          </th>
                        ))}
                      </tr>
                    </thead>
                    <tbody className="divide-y divide-line/70">
                      {DELTA_ROWS.map((r) => {
                        const base = comparing[0].summary[r.key] as number | null | undefined;
                        return (
                          <tr key={r.key}>
                            <td className="px-3 py-1.5 text-ink-2">{tx(r.label, r.label)}</td>
                            {comparing.map((b, k) => {
                              const v = (b.summary[r.key] as number | null | undefined) ?? null;
                              const d = k > 0 && v !== null && base !== null && base !== undefined ? v - base : null;
                              return (
                                <td key={b.id} className="num px-3 py-1.5 text-right">
                                  <span className="text-ink">{r.f(v)}</span>
                                  {d !== null && <span className={clsx("ml-1.5 text-[10.5px]", d === 0 ? "text-ink-3" : (d > 0) === r.higher ? "text-pos" : "text-neg")}>{d > 0 ? "+" : ""}{fmt.num(d)}</span>}
                                </td>
                              );
                            })}
                          </tr>
                        );
                      })}
                    </tbody>
                  </table>
                </div>
                <div className="flex min-h-[160px] flex-col">
                  <div className="mb-1 text-[11px] font-medium text-ink-2">{t("journal.curves")}</div>
                  <div className="min-h-0 flex-1">
                    <ResponsiveContainer width="100%" height="100%">
                      <LineChart data={curves} margin={{ top: 4, right: 8, left: 0, bottom: 0 }}>
                        <CartesianGrid stroke="var(--chart-grid)" vertical={false} />
                        <XAxis dataKey="t" type="number" domain={["dataMin", "dataMax"]} tickFormatter={(v) => fmt.month(v)} tick={{ fontSize: 10, fill: "var(--chart-text)" }} tickLine={false} axisLine={{ stroke: "var(--border)" }} minTickGap={48} />
                        <YAxis tick={{ fontSize: 10, fill: "var(--chart-text)" }} tickLine={false} axisLine={false} width={44} domain={["auto", "auto"]} />
                        <Tooltip contentStyle={{ background: "var(--surface-solid)", border: "1px solid var(--border)", borderRadius: 6, fontSize: 11 }} labelFormatter={(v) => fmt.date(Number(v))} formatter={(v) => fmt.num(Number(v))} />
                        <Legend wrapperStyle={{ fontSize: 11 }} />
                        {comparing.map((b, k) => (
                          <Line key={b.id} dataKey={`s${k}`} name={b.name.slice(0, 24)} stroke={seriesColor(k)} dot={false} strokeWidth={1.6} connectNulls animationDuration={800} />
                        ))}
                      </LineChart>
                    </ResponsiveContainer>
                  </div>
                </div>
              </div>
            </div>
          </motion.div>
        )}
      </AnimatePresence>

      <Dialog open={!!editing} onClose={() => setEditing(null)} title={t("journal.edit")}
        footer={<><Button size="sm" variant="ghost" onClick={() => setEditing(null)}>{t("common.cancel")}</Button><Button size="sm" variant="primary" onClick={saveEdit}>{t("journal.saveEdit")}</Button></>}>
        <div className="space-y-3">
          <div><Label>{t("snapshot.name")}</Label><TextInput value={form.name} onChange={(e) => setForm({ ...form, name: e.target.value })} className="w-full" /></div>
          <div><Label hint={t("snapshot.tagsHint")}>{t("snapshot.tags")}</Label><TextInput value={form.tags} onChange={(e) => setForm({ ...form, tags: e.target.value })} className="w-full" /></div>
          <div><Label>{t("snapshot.notes")}</Label>
            <textarea value={form.notes} onChange={(e) => setForm({ ...form, notes: e.target.value })} rows={4}
              className="focus-ring w-full resize-none rounded-[5px] border border-line bg-surface-solid px-2 py-1.5 text-xs text-ink outline-none" />
          </div>
        </div>
      </Dialog>
    </div>
  );
}
