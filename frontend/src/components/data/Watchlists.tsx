import { ListChecks, Pencil, Plus, RefreshCw, Trash2 } from "lucide-react";
import { motion } from "motion/react";
import { useCallback, useEffect, useState } from "react";
import { i18n, useT } from "../../i18n";
import { api } from "../../lib/api";
import type { Watchlist } from "../../lib/types";
import { useApp } from "../../store/app";
import { useJob } from "../../hooks/useJob";
import { Button, IconButton, Spinner } from "../ui/Button";
import { JobProgress } from "../ui/JobProgress";
import { Label, TextInput } from "../ui/Field";
import { Badge, EmptyState } from "../ui/Misc";
import { Dialog } from "../ui/Overlay";
import { useDataVersion } from "../../store/sync";

export function Watchlists() {
  const { t } = useT();
  const [items, setItems] = useState<Watchlist[]>([]);
  const [editing, setEditing] = useState<{ id?: number; name: string; symbols: string } | null>(null);
  const [busy, setBusy] = useState<number | null>(null);
  const timeframe = useApp((s) => s.config.timeframe);

  const load = useCallback(() => api.watchlists().then(setItems).catch(() => setItems([])), []);
  // Refetch when another window edits the watchlists.
  const version = useDataVersion("watchlists");
  useEffect(() => {
    load();
  }, [load, version]);

  const save = async () => {
    if (!editing) return;
    await api.saveWatchlist(editing.name.trim() || "Watchlist", editing.symbols.split(/[,\s]+/).map((s) => s.trim().toUpperCase()).filter(Boolean), editing.id);
    setEditing(null);
    load();
  };

  const job = useJob();
  const refresh = async (w: Watchlist) => {
    setBusy(w.id);
    try {
      const res = await job.run((id) => api.refreshWatchlist(w.id, timeframe, id));
      if (!res) {
        useApp.getState().toast({ kind: "info", title: i18n().t("robust.jobs.cancelled"), body: w.name });
        return;
      }
      const ok = res.results.filter((r) => r.ok).length;
      useApp.getState().toast({ kind: ok === res.results.length ? "success" : "error", title: i18n().t("journal.refreshed", { ok, n: res.results.length }), body: w.name });
    } catch (e) {
      useApp.getState().toast({ kind: "error", title: w.name, body: (e as Error).message });
    } finally {
      setBusy(null);
    }
  };

  return (
    <div className="flex h-full min-h-0 flex-col">
      <div className="flex h-9 shrink-0 items-center justify-end border-b border-line px-3">
        <Button size="sm" variant="primary" icon={<Plus className="h-3 w-3" />} onClick={() => setEditing({ name: "", symbols: "" })}>
          {t("journal.newWatchlist")}
        </Button>
      </div>
      <div className="min-h-0 flex-1 overflow-auto">
        {items.length === 0 ? (
          <EmptyState icon={<ListChecks className="h-5 w-5" />} title={t("journal.watchlists")} body={t("journal.emptyWatchlists")} />
        ) : (
          items.map((w, i) => (
            <motion.div key={w.id} initial={{ opacity: 0, y: 4 }} animate={{ opacity: 1, y: 0 }} transition={{ delay: i * 0.04 }} className="flex items-center gap-3 border-b border-line px-3 py-2.5">
              <ListChecks className="h-4 w-4 shrink-0 text-ink-3" />
              <div className="min-w-0 flex-1">
                <div className="text-xs font-semibold text-ink">{w.name}</div>
                <div className="mt-1 flex flex-wrap gap-1">
                  {w.symbols.map((s) => (
                    <button key={s} onClick={() => { useApp.getState().setConfig({ symbol: s }); useApp.getState().setView("backtest"); }}>
                      <Badge>{s}</Badge>
                    </button>
                  ))}
                </div>
              </div>
              {busy === w.id && job.running ? (
                <div className="w-[170px] shrink-0">
                  <JobProgress job={job} onCancel={job.cancel} />
                </div>
              ) : (
                <IconButton label={t("journal.refresh")} onClick={() => refresh(w)} disabled={busy !== null}>
                  {busy === w.id ? <Spinner /> : <RefreshCw className="h-3.5 w-3.5" />}
                </IconButton>
              )}
              <IconButton label={t("journal.edit")} onClick={() => setEditing({ id: w.id, name: w.name, symbols: w.symbols.join(", ") })}>
                <Pencil className="h-3.5 w-3.5" />
              </IconButton>
              <IconButton label={t("common.delete")} onClick={async () => { await api.deleteWatchlist(w.id); load(); }}>
                <Trash2 className="h-3.5 w-3.5" />
              </IconButton>
            </motion.div>
          ))
        )}
      </div>
      <Dialog open={!!editing} onClose={() => setEditing(null)} title={editing?.id ? t("journal.edit") : t("journal.newWatchlist")}
        footer={<><Button size="sm" variant="ghost" onClick={() => setEditing(null)}>{t("common.cancel")}</Button><Button size="sm" variant="primary" onClick={save}>{t("common.save")}</Button></>}>
        {editing && (
          <div className="space-y-3">
            <div><Label>{t("journal.watchlistName")}</Label><TextInput value={editing.name} onChange={(e) => setEditing({ ...editing, name: e.target.value })} className="w-full" autoFocus /></div>
            <div><Label>{t("journal.symbols")}</Label>
              <textarea value={editing.symbols} onChange={(e) => setEditing({ ...editing, symbols: e.target.value })} rows={4} placeholder="SPY, QQQ, AAPL, BTC/USDT"
                className="num focus-ring w-full resize-none rounded-[5px] border border-line bg-surface-solid px-2 py-1.5 text-xs text-ink outline-none" />
            </div>
          </div>
        )}
      </Dialog>
    </div>
  );
}
