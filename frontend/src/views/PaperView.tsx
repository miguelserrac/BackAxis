import clsx from "clsx";
import { Download, NotebookPen, Pencil, Plus, Trash2 } from "lucide-react";
import { motion } from "motion/react";
import { useCallback, useEffect, useMemo, useState } from "react";
import { CartesianGrid, Line, LineChart, ResponsiveContainer, Tooltip, XAxis, YAxis } from "recharts";
import { Button, IconButton } from "../components/ui/Button";
import { Label, NumberInput, Segmented, TextInput } from "../components/ui/Field";
import { Badge, Card, EmptyState, Skeleton } from "../components/ui/Misc";
import { Dialog } from "../components/ui/Overlay";
import { PopOutButton } from "../components/windows/PopOutButton";
import { i18n, useT } from "../i18n";
import { api } from "../lib/api";
import { fmt, toneClass } from "../lib/format";
import { saveTextFile } from "../lib/tauri";
import type { PaperJournal, PaperTrade, PaperTradeInput } from "../lib/types";
import { useApp } from "../store/app";
import { useDataVersion, useSync } from "../store/sync";

type Draft = Omit<PaperTradeInput, "source"> & { id?: number; source: PaperTradeInput["source"] };

const EMPTY: Draft = {
  symbol: "",
  strategy: "",
  reference: "",
  direction: 1,
  signal_time: null,
  signal_price: null,
  entry_time: null,
  entry_price: null,
  quantity: 0,
  stop_loss: null,
  take_profit: null,
  exit_time: null,
  exit_price: null,
  fees: 0,
  expected_return_pct: null,
  notes: "",
  source: "manual",
};

const toDay = (ts: number | null) => (ts ? new Date(ts * 1000).toISOString().slice(0, 10) : "");
const fromDay = (v: string) => (v ? Math.floor(Date.parse(`${v}T00:00:00Z`) / 1000) : null);

function OptionalNumber({ value, onChange, label, suffix }: { value: number | null; onChange: (v: number | null) => void; label: string; suffix?: string }) {
  const [text, setText] = useState(value === null ? "" : String(value));
  useEffect(() => setText(value === null ? "" : String(value)), [value]);
  const commit = () => {
    const v = text.trim() === "" ? null : Number(text.replace(",", "."));
    onChange(v === null || Number.isFinite(v) ? v : value);
  };
  return (
    <div>
      <Label>{label}</Label>
      <div className="relative">
        <TextInput value={text} inputMode="decimal" aria-label={label} onChange={(e) => setText(e.target.value)} onBlur={commit} className={clsx("num w-full text-right", suffix && "pr-6")} />
        {suffix && <span className="pointer-events-none absolute top-1/2 right-2 -translate-y-1/2 text-[11px] text-ink-3">{suffix}</span>}
      </div>
    </div>
  );
}

function DateField({ value, onChange, label }: { value: number | null; onChange: (v: number | null) => void; label: string }) {
  return (
    <div>
      <Label>{label}</Label>
      <input type="date" aria-label={label} value={toDay(value)} onChange={(e) => onChange(fromDay(e.target.value))}
        className="focus-ring num h-7 w-full rounded-[5px] border border-line bg-surface-solid px-2 text-xs text-ink outline-none" />
    </div>
  );
}

export function PaperView() {
  const { t, tx, strategyName } = useT();
  const engine = useApp((s) => s.engine);
  const [data, setData] = useState<PaperJournal | null>(null);
  const [draft, setDraft] = useState<Draft | null>(null);
  const version = useDataVersion("paper");

  const load = useCallback(() => {
    api
      .paper()
      .then(setData)
      .catch((e) => useApp.getState().toast({ kind: "error", title: i18n().t("paper.title"), body: (e as Error).message }));
  }, []);

  useEffect(() => {
    if (engine === "online") load();
  }, [engine, load, version]);

  const save = async () => {
    if (!draft || !draft.symbol.trim()) return;
    const { id, ...body } = draft;
    await api.savePaperTrade(body, id);
    useSync.getState().bump("paper");
    useApp.getState().toast({ kind: "success", title: i18n().t("paper.saved"), body: draft.symbol });
    setDraft(null);
  };

  const remove = async (tr: PaperTrade) => {
    if (!window.confirm(i18n().t("paper.confirmDelete"))) return;
    await api.deletePaperTrade(tr.id);
    useSync.getState().bump("paper");
    useApp.getState().toast({ kind: "info", title: i18n().t("paper.deleted"), body: tr.symbol });
  };

  const exportCsv = async () => {
    const csv = await api.paperCsv();
    await saveTextFile(`BackAxis_paper_trades_${new Date().toISOString().slice(0, 10)}.csv`, csv, t("paper.exportCsv"));
  };

  const s = data?.summary;
  const kpis = s
    ? [
        { l: t("paper.kpis.trades"), v: fmt.int(s.trades), tone: 0 },
        { l: t("paper.kpis.open"), v: fmt.int(s.open), tone: 0 },
        { l: t("paper.kpis.winRate"), v: fmt.pct(s.win_rate_pct, 1, false), tone: 0 },
        { l: t("paper.kpis.netPnl"), v: fmt.money(s.net_pnl), tone: s.net_pnl },
        { l: t("paper.kpis.unrealized"), v: fmt.money(s.unrealized_pnl), tone: s.unrealized_pnl },
        { l: t("paper.kpis.slippage"), v: fmt.pct(s.avg_slippage_drift_pct, 2), tone: -(s.avg_slippage_drift_pct ?? 0), hint: t("paper.slippageHint") },
        { l: t("paper.kpis.liveDrift"), v: fmt.pct(s.avg_live_drift_pct, 2), tone: s.avg_live_drift_pct ?? 0, hint: t("paper.liveDriftHint") },
        { l: t("paper.kpis.maxDd"), v: fmt.pct(s.max_drawdown_pct, 1, false), tone: 0 },
      ]
    : [];
  const curve = useMemo(() => (s?.curve ?? []).map((p) => ({ t: p.time, v: p.equity })), [s]);
  const set = (patch: Partial<Draft>) => setDraft((d) => (d ? { ...d, ...patch } : d));

  return (
    <div className="flex min-h-0 min-w-0 flex-1 flex-col gap-2.5 p-2.5">
      <div className="grid grid-cols-4 gap-px overflow-hidden rounded-[6px] border border-line bg-line xl:grid-cols-8">
        {(kpis.length ? kpis : Array.from({ length: 8 }, () => null)).map((k, i) => (
          <motion.div key={i} initial={{ opacity: 0, y: 6 }} animate={{ opacity: 1, y: 0 }} transition={{ delay: i * 0.035 }} className="min-w-0 bg-surface-solid px-3 py-2.5" title={k?.hint}>
            {k ? (
              <>
                <div className="truncate text-[11px] text-ink-3">{k.l}</div>
                <div className={clsx("num truncate text-[15px] font-medium", k.tone > 0 ? "text-pos" : k.tone < 0 ? "text-neg" : "text-ink")}>{k.v}</div>
              </>
            ) : (
              <Skeleton className="h-9" />
            )}
          </motion.div>
        ))}
      </div>

      <div className="flex min-h-0 flex-1 gap-2.5">
        <Card
          className="min-w-0 flex-1"
          title={
            <>
              <NotebookPen className="h-4 w-4 text-ink-3" aria-hidden /> {t("paper.title")}
            </>
          }
          actions={
            <>
              <PopOutButton kind="paper" />
              <Button size="sm" variant="ghost" icon={<Download className="h-3 w-3" />} disabled={!data?.trades.length} onClick={exportCsv}>
                {t("paper.exportCsv")}
              </Button>
              <Button size="sm" variant="primary" icon={<Plus className="h-3 w-3" />} onClick={() => setDraft({ ...EMPTY })}>
                {t("paper.add")}
              </Button>
            </>
          }
          bodyClass="flex flex-col"
        >
          <div className="min-h-0 flex-1 overflow-auto" data-selectable>
            {!data ? (
              <div className="space-y-2 p-3">{Array.from({ length: 6 }).map((_, i) => <Skeleton key={i} className="h-7" />)}</div>
            ) : !data.trades.length ? (
              <EmptyState icon={<NotebookPen className="h-5 w-5" />} title={t("paper.emptyTitle")} body={t("paper.emptyBody")} />
            ) : (
              <table className="w-full text-xs">
                <thead className="eyebrow sticky top-0 z-10 bg-surface-2">
                  <tr>
                    {(["symbol", "direction", "status", "signal", "entry", "exit", "qty", "pnl", "ret", "slippage", "drift", "actions"] as const).map((c, i) => (
                      <th key={c} scope="col" className={clsx("px-3 py-2 font-semibold whitespace-nowrap", i >= 3 && i <= 10 ? "text-right" : "text-left")} title={c === "slippage" ? t("paper.slippageHint") : c === "drift" ? t("paper.liveDriftHint") : undefined}>
                        {t(`paper.cols.${c}`)}
                      </th>
                    ))}
                  </tr>
                </thead>
                <tbody className="divide-y divide-line/70">
                  {[...data.trades].reverse().map((tr, ri) => (
                    <tr key={tr.id} className="row-in hover:bg-surface-2" style={{ animationDelay: `${Math.min(ri, 20) * 25}ms` }}>
                      <td className="px-3 py-1.5">
                        <div className="num font-semibold text-ink">{tr.symbol}</div>
                        <div className="max-w-[180px] truncate text-[10.5px] text-ink-3" title={tr.reference || tr.notes}>
                          {tr.reference || (tr.strategy ? strategyName(tr.strategy, tr.strategy) : "")}
                        </div>
                      </td>
                      <td className="px-3 py-1.5 text-ink-2">{tx(`paper.directions.${tr.direction}`, String(tr.direction))}</td>
                      <td className="px-3 py-1.5"><Badge>{tx(`paper.status.${tr.status}`, tr.status)}</Badge></td>
                      <td className="num px-3 py-1.5 text-right text-ink-2">{tr.signal_price ? fmt.price(tr.signal_price) : "—"}</td>
                      <td className="num px-3 py-1.5 text-right text-ink">{tr.entry_price ? fmt.price(tr.entry_price) : "—"}</td>
                      <td className="num px-3 py-1.5 text-right text-ink-2">{tr.exit_price ? fmt.price(tr.exit_price) : tr.mark_price ? <span className="text-ink-3">{fmt.price(tr.mark_price)}</span> : "—"}</td>
                      <td className="num px-3 py-1.5 text-right text-ink-2">{fmt.num(tr.quantity, Number.isInteger(tr.quantity) ? 0 : 2)}</td>
                      <td className={clsx("num px-3 py-1.5 text-right font-medium", toneClass(tr.pnl ?? tr.unrealized_pnl))}>{fmt.money(tr.pnl ?? tr.unrealized_pnl)}</td>
                      <td className={clsx("num px-3 py-1.5 text-right", toneClass(tr.return_pct))}>{fmt.pct(tr.return_pct, 2)}</td>
                      <td className="num px-3 py-1.5 text-right text-ink-2">{fmt.pct(tr.slippage_drift_pct, 2)}</td>
                      <td className={clsx("num px-3 py-1.5 text-right", toneClass(tr.live_drift_pct))}>{fmt.pct(tr.live_drift_pct, 2)}</td>
                      <td className="px-3 py-1.5">
                        <div className="flex justify-end gap-0.5">
                          <IconButton label={t("paper.edit")} onClick={() => setDraft({ ...EMPTY, ...tr })}>
                            <Pencil className="h-3.5 w-3.5" />
                          </IconButton>
                          <IconButton label={t("common.delete")} onClick={() => remove(tr)}>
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
          <p className="border-t border-line px-3.5 py-1.5 text-[10.5px] text-ink-3">{t("paper.disclaimer")}</p>
        </Card>

        <Card className="hidden w-[340px] shrink-0 xl:flex 2xl:w-[440px]" title={t("paper.equity")} bodyClass="p-3">
          {curve.length > 1 ? (
            <ResponsiveContainer width="100%" height="100%">
              <LineChart data={curve} margin={{ top: 8, right: 8, bottom: 0, left: 0 }}>
                <CartesianGrid stroke="var(--chart-grid)" vertical={false} />
                <XAxis dataKey="t" type="number" domain={["dataMin", "dataMax"]} tickFormatter={(v) => fmt.date(v)} tick={{ fontSize: 10, fill: "var(--chart-text)" }} tickLine={false} axisLine={{ stroke: "var(--border)" }} minTickGap={48} />
                <YAxis tickFormatter={(v) => fmt.compact(v)} tick={{ fontSize: 10, fill: "var(--chart-text)" }} tickLine={false} axisLine={false} width={56} domain={["auto", "auto"]} />
                <Tooltip contentStyle={{ background: "var(--surface-solid)", border: "1px solid var(--border)", borderRadius: 6, fontSize: 11 }} formatter={(v) => fmt.money(Number(v))} labelFormatter={(v) => fmt.date(Number(v))} />
                <Line dataKey="v" name={t("paper.equity")} stroke="var(--accent)" dot={false} strokeWidth={1.6} type="stepAfter" animationDuration={700} />
              </LineChart>
            </ResponsiveContainer>
          ) : (
            <EmptyState icon={<NotebookPen className="h-5 w-5" />} title={t("paper.equity")} body={t("paper.subtitle")} />
          )}
        </Card>
      </div>

      <Dialog
        open={!!draft}
        onClose={() => setDraft(null)}
        width={560}
        title={draft?.id ? t("paper.edit") : t("paper.add")}
        footer={
          <>
            <Button size="sm" variant="ghost" onClick={() => setDraft(null)}>{t("common.cancel")}</Button>
            <Button size="sm" variant="primary" onClick={save} disabled={!draft?.symbol.trim()}>{t("common.save")}</Button>
          </>
        }
      >
        {draft && (
          <div className="grid grid-cols-3 gap-x-3 gap-y-2.5">
            <div>
              <Label>{t("paper.fields.symbol")}</Label>
              <TextInput value={draft.symbol} aria-label={t("paper.fields.symbol")} onChange={(e) => set({ symbol: e.target.value.toUpperCase() })} className="num w-full" autoFocus />
            </div>
            <div className="col-span-2">
              <Label>{t("paper.fields.strategy")}</Label>
              <TextInput value={draft.reference || draft.strategy} aria-label={t("paper.fields.strategy")} onChange={(e) => set({ reference: e.target.value })} className="w-full" />
            </div>
            <div>
              <Label>{t("paper.fields.direction")}</Label>
              <Segmented size="sm" value={String(draft.direction) as "1" | "-1"} onChange={(v) => set({ direction: v === "-1" ? -1 : 1 })} options={(["1", "-1"] as const).map((d) => ({ value: d, label: t(`paper.directions.${d}`) }))} />
            </div>
            <DateField label={t("paper.fields.signalTime")} value={draft.signal_time} onChange={(v) => set({ signal_time: v })} />
            <OptionalNumber label={t("paper.fields.signalPrice")} value={draft.signal_price} onChange={(v) => set({ signal_price: v })} />
            <div>
              <Label>{t("paper.fields.quantity")}</Label>
              <NumberInput value={draft.quantity} onChange={(v) => set({ quantity: v })} min={0} step={1} />
            </div>
            <DateField label={t("paper.fields.entryTime")} value={draft.entry_time} onChange={(v) => set({ entry_time: v })} />
            <OptionalNumber label={t("paper.fields.entryPrice")} value={draft.entry_price} onChange={(v) => set({ entry_price: v })} />
            <OptionalNumber label={t("paper.fields.stopLoss")} value={draft.stop_loss} onChange={(v) => set({ stop_loss: v })} />
            <OptionalNumber label={t("paper.fields.takeProfit")} value={draft.take_profit} onChange={(v) => set({ take_profit: v })} />
            <div>
              <Label>{t("paper.fields.fees")}</Label>
              <NumberInput value={draft.fees} onChange={(v) => set({ fees: v })} min={0} step={0.5} />
            </div>
            <DateField label={t("paper.fields.exitTime")} value={draft.exit_time} onChange={(v) => set({ exit_time: v })} />
            <OptionalNumber label={t("paper.fields.exitPrice")} value={draft.exit_price} onChange={(v) => set({ exit_price: v })} />
            <div className="col-span-1" title={t("paper.fields.expectedHint")}>
              <OptionalNumber label={t("paper.fields.expected")} value={draft.expected_return_pct} onChange={(v) => set({ expected_return_pct: v })} suffix="%" />
            </div>
            <div className="col-span-3">
              <Label>{t("paper.fields.notes")}</Label>
              <textarea value={draft.notes} aria-label={t("paper.fields.notes")} onChange={(e) => set({ notes: e.target.value })} rows={2}
                className="focus-ring w-full resize-none rounded-[5px] border border-line bg-surface-solid px-2 py-1.5 text-xs text-ink outline-none" />
            </div>
            <p className="col-span-3 text-[10.5px] text-ink-3">{t("paper.disclaimer")}</p>
          </div>
        )}
      </Dialog>
    </div>
  );
}
