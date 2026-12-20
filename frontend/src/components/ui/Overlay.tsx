import clsx from "clsx";
import { X } from "lucide-react";
import { AnimatePresence, motion } from "motion/react";
import { useEffect, useRef, useState, type ReactNode } from "react";

/** Click-to-open popover anchored to its trigger; closes on outside click or Esc. */
export function Popover({
  trigger,
  children,
  align = "left",
  width = 260,
  className,
}: {
  trigger: (open: boolean, toggle: () => void) => ReactNode;
  children: ReactNode | ((close: () => void) => ReactNode);
  align?: "left" | "right";
  width?: number;
  className?: string;
}) {
  const [open, setOpen] = useState(false);
  const ref = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (!open) return;
    const onDown = (e: MouseEvent) => ref.current && !ref.current.contains(e.target as Node) && setOpen(false);
    const onKey = (e: KeyboardEvent) => e.key === "Escape" && setOpen(false);
    document.addEventListener("mousedown", onDown);
    document.addEventListener("keydown", onKey);
    return () => {
      document.removeEventListener("mousedown", onDown);
      document.removeEventListener("keydown", onKey);
    };
  }, [open]);
  const close = () => setOpen(false);
  return (
    <div ref={ref} className={clsx("relative", className)}>
      {trigger(open, () => setOpen((o) => !o))}
      <AnimatePresence>
        {open && (
          <motion.div
            initial={{ opacity: 0, y: -4, scale: 0.98 }}
            animate={{ opacity: 1, y: 0, scale: 1 }}
            exit={{ opacity: 0, y: -4, scale: 0.98, transition: { duration: 0.1 } }}
            transition={{ type: "spring", stiffness: 560, damping: 36 }}
            style={{ width }}
            className={clsx("glass absolute top-full z-50 mt-1 rounded-[6px] p-1 shadow-pop", align === "right" ? "right-0" : "left-0")}
          >
            {typeof children === "function" ? children(close) : children}
          </motion.div>
        )}
      </AnimatePresence>
    </div>
  );
}

export function MenuItem({ children, onClick, icon, active, hint }: { children: ReactNode; onClick: () => void; icon?: ReactNode; active?: boolean; hint?: ReactNode }) {
  return (
    <button
      onClick={onClick}
      className={clsx("flex w-full items-center gap-2 rounded-[4px] px-2 py-1.5 text-left text-xs transition-colors", active ? "bg-surface-3 text-ink" : "text-ink-2 hover:bg-surface-2 hover:text-ink")}
    >
      {icon && <span className="text-ink-3">{icon}</span>}
      <span className="min-w-0 flex-1 truncate">{children}</span>
      {hint && <span className="text-[10.5px] text-ink-3">{hint}</span>}
    </button>
  );
}

/** Modal dialog with a spring entrance and a dimmed backdrop. */
export function Dialog({ open, onClose, title, children, width = 480, footer }: { open: boolean; onClose: () => void; title: ReactNode; children: ReactNode; width?: number; footer?: ReactNode }) {
  useEffect(() => {
    if (!open) return;
    const onKey = (e: KeyboardEvent) => e.key === "Escape" && onClose();
    document.addEventListener("keydown", onKey);
    return () => document.removeEventListener("keydown", onKey);
  }, [open, onClose]);
  return (
    <AnimatePresence>
      {open && (
        <motion.div
          initial={{ opacity: 0 }}
          animate={{ opacity: 1 }}
          exit={{ opacity: 0 }}
          transition={{ duration: 0.15 }}
          className="fixed inset-0 z-[95] flex items-start justify-center bg-black/25 pt-[10vh]"
          onMouseDown={onClose}
        >
          <motion.div
            initial={{ opacity: 0, y: -12, scale: 0.97 }}
            animate={{ opacity: 1, y: 0, scale: 1 }}
            exit={{ opacity: 0, y: -8, scale: 0.98, transition: { duration: 0.12 } }}
            transition={{ type: "spring", stiffness: 520, damping: 34 }}
            style={{ width }}
            className="glass max-h-[80vh] overflow-hidden rounded-[8px] shadow-pop"
            onMouseDown={(e) => e.stopPropagation()}
          >
            <div className="flex h-11 items-center justify-between border-b border-line px-4">
              <div className="text-[13px] font-semibold text-ink">{title}</div>
              <button onClick={onClose} className="text-ink-3 transition-colors hover:text-ink">
                <X className="h-4 w-4" />
              </button>
            </div>
            <div className="max-h-[calc(80vh-6rem)] overflow-y-auto p-4">{children}</div>
            {footer && <div className="flex justify-end gap-2 border-t border-line px-4 py-3">{footer}</div>}
          </motion.div>
        </motion.div>
      )}
    </AnimatePresence>
  );
}
