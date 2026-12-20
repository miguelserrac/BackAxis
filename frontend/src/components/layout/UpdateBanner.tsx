import { Download, X } from "lucide-react";
import { AnimatePresence, motion } from "motion/react";
import { useT } from "../../i18n";
import { fmt } from "../../lib/format";
import { summarizeNotes } from "../../lib/updater";
import { useUpdater } from "../../store/updater";
import { Button } from "../ui/Button";

/** Discreet bar shown when a new version is available, with real download progress. */
export function UpdateBanner() {
  const { t } = useT();
  const { status, update, progress, error, dismissedVersion, install, postpone } = useUpdater();
  const busy = status === "downloading" || status === "installing";
  const visible = !!update && (status === "available" || busy || (status === "error" && !!update)) && (busy || dismissedVersion !== update.version);
  const pct = progress?.total ? Math.min(100, (progress.downloaded / progress.total) * 100) : null;
  const notes = update ? summarizeNotes(update.notes, 2).join("  ·  ") : "";

  return (
    <AnimatePresence initial={false}>
      {visible && update && (
        <motion.div
          initial={{ height: 0, opacity: 0 }}
          animate={{ height: "auto", opacity: 1 }}
          exit={{ height: 0, opacity: 0 }}
          transition={{ type: "spring", stiffness: 420, damping: 40 }}
          className="relative z-20 shrink-0 overflow-hidden border-b border-line bg-surface-solid"
        >
          <div className="flex items-center gap-3 px-3 py-2 text-xs">
            <Download className="h-3.5 w-3.5 shrink-0 text-ink-2" />
            <span className="shrink-0 font-semibold text-ink">{t("updates.available", { v: update.version })}</span>
            {notes && <span className="min-w-0 flex-1 truncate text-ink-3">{notes}</span>}
            {!notes && <span className="flex-1" />}
            {status === "error" && <span className="truncate text-neg">{t("updates.error", { msg: error ?? "" })}</span>}
            {busy ? (
              <span className="num shrink-0 text-ink-2">
                {status === "installing" ? t("updates.installing") : t("updates.downloading", { pct: pct === null ? fmt.bytes(progress?.downloaded ?? 0) : `${Math.round(pct)}%` })}
              </span>
            ) : (
              <>
                <Button size="sm" variant="primary" onClick={install}>
                  {t("updates.updateNow")}
                </Button>
                <button onClick={postpone} className="flex items-center gap-1 text-ink-3 transition-colors hover:text-ink" title={t("updates.later")}>
                  {t("updates.later")} <X className="h-3.5 w-3.5" />
                </button>
              </>
            )}
          </div>
          {busy && (
            <div className="h-[2px] w-full bg-surface-3">
              {pct === null ? (
                <div className="relative h-full overflow-hidden">
                  <span className="progress-bar absolute inset-y-0 w-1/3 bg-accent" />
                </div>
              ) : (
                <motion.div className="h-full bg-accent" animate={{ width: `${pct}%` }} transition={{ ease: "easeOut", duration: 0.2 }} />
              )}
            </div>
          )}
        </motion.div>
      )}
    </AnimatePresence>
  );
}
