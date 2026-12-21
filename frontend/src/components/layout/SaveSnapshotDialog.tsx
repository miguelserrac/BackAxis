import { useEffect, useState } from "react";
import { i18n, useT } from "../../i18n";
import { api } from "../../lib/api";
import { buildRequest, useApp } from "../../store/app";
import { Button } from "../ui/Button";
import { Label, TextInput } from "../ui/Field";
import { Dialog } from "../ui/Overlay";

/** Saves the current run as a journal snapshot with name, tags, notes and a compact equity curve. */
export function SaveSnapshotDialog() {
  const { t, strategyName } = useT();
  const open = useApp((s) => s.saveDialogOpen);
  const setOpen = useApp((s) => s.setSaveDialogOpen);
  const result = useApp((s) => s.result);
  const [name, setName] = useState("");
  const [tags, setTags] = useState("");
  const [notes, setNotes] = useState("");
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    if (open && result) {
      const r = result.request;
      setName(`${r.symbol} · ${strategyName(result.strategy.id, result.strategy.name)} · ${r.timeframe}`);
      setTags(result.request.direction && result.request.direction !== "long" ? result.request.direction : "");
      setNotes("");
    }
    if (open && !result) {
      setOpen(false);
      useApp.getState().toast({ kind: "info", title: i18n().t("toast.runBeforeSave") });
    }
  }, [open]); // eslint-disable-line react-hooks/exhaustive-deps

  const save = async () => {
    if (!result) return;
    setBusy(true);
    const st = useApp.getState();
    const m = result.metrics;
    const step = Math.max(1, Math.ceil(result.equity.length / 400));
    const curve: [number, number][] = [];
    for (let i = 0; i < result.equity.length; i += step) curve.push([result.candles.t[i], +(result.equity[i] / result.request.initial_capital * 100).toFixed(3)]);
    try {
      await api.saveBacktest(
        name.trim() || "Snapshot",
        { ...buildRequest(st.config, st.strategies), ...result.request },
        {
          total_return_pct: m.total_return_pct,
          cagr_pct: m.cagr_pct,
          sharpe: m.sharpe,
          sortino: m.sortino,
          max_drawdown_pct: m.max_drawdown_pct,
          total_trades: m.total_trades,
          win_rate_pct: m.win_rate_pct,
          profit_factor: m.profit_factor,
          strategy_name: result.strategy.name,
        },
        tags.split(",").map((x) => x.trim()).filter(Boolean),
        notes,
        curve,
        result.reproducibility ?? {},
      );
      st.toast({ kind: "success", title: i18n().t("toast.saved"), body: name });
      setOpen(false);
    } catch (e) {
      st.toast({ kind: "error", title: i18n().t("toast.saved"), body: (e as Error).message });
    } finally {
      setBusy(false);
    }
  };

  return (
    <Dialog
      open={open && !!result}
      onClose={() => setOpen(false)}
      title={t("snapshot.title")}
      footer={
        <>
          <Button size="sm" variant="ghost" onClick={() => setOpen(false)}>
            {t("common.cancel")}
          </Button>
          <Button size="sm" variant="primary" loading={busy} onClick={save}>
            {t("snapshot.save")}
          </Button>
        </>
      }
    >
      <div className="space-y-3">
        <div>
          <Label>{t("snapshot.name")}</Label>
          <TextInput value={name} onChange={(e) => setName(e.target.value)} className="w-full" autoFocus onKeyDown={(e) => e.key === "Enter" && save()} />
        </div>
        <div>
          <Label hint={t("snapshot.tagsHint")}>{t("snapshot.tags")}</Label>
          <TextInput value={tags} onChange={(e) => setTags(e.target.value)} className="w-full" />
        </div>
        <div>
          <Label>{t("snapshot.notes")}</Label>
          <textarea
            value={notes}
            onChange={(e) => setNotes(e.target.value)}
            rows={4}
            className="focus-ring w-full resize-none rounded-[5px] border border-line bg-surface-solid px-2 py-1.5 text-xs text-ink outline-none hover:border-line-strong"
          />
        </div>
      </div>
    </Dialog>
  );
}
