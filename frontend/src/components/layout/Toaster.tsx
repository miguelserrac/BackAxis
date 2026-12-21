import { CheckCircle2, Info, X, XCircle } from "lucide-react";
import { AnimatePresence, motion } from "motion/react";
import { useT } from "../../i18n";
import { useApp } from "../../store/app";

export function Toaster() {
  const toasts = useApp((s) => s.toasts);
  const dismiss = useApp((s) => s.dismissToast);
  const { t: tr } = useT();
  return (
    <div role="status" aria-live="polite" className="pointer-events-none fixed right-4 bottom-9 z-[100] flex w-80 flex-col gap-2">
      <AnimatePresence initial={false}>
        {toasts.map((t) => (
          <motion.div
            key={t.id}
            layout
            initial={{ opacity: 0, x: 24, scale: 0.98 }}
            animate={{ opacity: 1, x: 0, scale: 1 }}
            exit={{ opacity: 0, x: 24, transition: { duration: 0.16 } }}
            transition={{ type: "spring", stiffness: 480, damping: 36 }}
            className="glass pointer-events-auto flex items-start gap-2.5 rounded-[6px] p-3 shadow-pop"
          >
            {t.kind === "success" ? (
              <CheckCircle2 className="mt-px h-4 w-4 shrink-0 text-pos" />
            ) : t.kind === "error" ? (
              <XCircle className="mt-px h-4 w-4 shrink-0 text-neg" />
            ) : (
              <Info className="mt-px h-4 w-4 shrink-0 text-ink-2" />
            )}
            <div className="min-w-0 flex-1">
              <div className="text-xs font-semibold text-ink">{t.title}</div>
              {t.body && <div className="mt-0.5 text-[11px] break-words text-ink-2">{t.body}</div>}
            </div>
            <button onClick={() => dismiss(t.id)} aria-label={tr("a11y.dismiss")} title={tr("a11y.dismiss")} className="focus-ring rounded-[4px] text-ink-3 transition-colors hover:text-ink">
              <X className="h-3.5 w-3.5" />
            </button>
          </motion.div>
        ))}
      </AnimatePresence>
    </div>
  );
}
