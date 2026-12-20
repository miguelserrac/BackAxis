import clsx from "clsx";
import { CheckCircle2, Info, X, XCircle } from "lucide-react";
import { useApp } from "../../store/app";

export function Toaster() {
  const toasts = useApp((s) => s.toasts);
  const dismiss = useApp((s) => s.dismissToast);
  return (
    <div className="pointer-events-none fixed right-4 bottom-9 z-[100] flex w-80 flex-col gap-2">
      {toasts.map((t) => (
        <div key={t.id} className="glass animate-pop pointer-events-auto flex items-start gap-2.5 rounded-lg p-3 shadow-pop">
          {t.kind === "success" ? (
            <CheckCircle2 className="mt-px h-4 w-4 shrink-0 text-pos" />
          ) : t.kind === "error" ? (
            <XCircle className="mt-px h-4 w-4 shrink-0 text-neg" />
          ) : (
            <Info className="mt-px h-4 w-4 shrink-0 text-accent" />
          )}
          <div className="min-w-0 flex-1">
            <div className="text-xs font-semibold text-ink">{t.title}</div>
            {t.body && <div className={clsx("mt-0.5 text-[11px] break-words text-ink-2")}>{t.body}</div>}
          </div>
          <button onClick={() => dismiss(t.id)} className="text-ink-3 hover:text-ink">
            <X className="h-3.5 w-3.5" />
          </button>
        </div>
      ))}
    </div>
  );
}
