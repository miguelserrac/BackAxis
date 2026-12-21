import clsx from "clsx";
import { motion } from "motion/react";
import { useId, type ReactNode } from "react";

export function Skeleton({ className }: { className?: string }) {
  return <div className={clsx("skeleton", className)} />;
}

export function Section({
  title,
  icon,
  action,
  children,
  className,
}: {
  title: string;
  icon?: ReactNode;
  action?: ReactNode;
  children: ReactNode;
  className?: string;
}) {
  return (
    <section className={clsx("border-b border-line px-3.5 py-3 last:border-b-0", className)}>
      <header className="mb-2.5 flex items-center justify-between">
        <h3 className="eyebrow flex items-center gap-1.5 font-semibold text-ink-2">
          {icon}
          {title}
        </h3>
        {action}
      </header>
      {children}
    </section>
  );
}

export function Badge({ children, tone = "neutral" }: { children: ReactNode; tone?: "neutral" | "pos" | "neg" | "accent" | "warn" }) {
  const map = {
    neutral: "bg-surface-3 text-ink-2",
    pos: "bg-pos-soft text-pos",
    neg: "bg-neg-soft text-neg",
    accent: "bg-surface-3 text-ink ring-1 ring-line",
    warn: "bg-warn-soft text-warn",
  };
  return <span className={clsx("inline-flex items-center rounded-[3px] px-1.5 py-px text-[10.5px] font-medium whitespace-nowrap", map[tone])}>{children}</span>;
}

export function EmptyState({ icon, title, body, action }: { icon: ReactNode; title: string; body?: ReactNode; action?: ReactNode }) {
  return (
    <motion.div
      initial={{ opacity: 0, y: 8 }}
      animate={{ opacity: 1, y: 0 }}
      transition={{ duration: 0.35, ease: [0.22, 1, 0.36, 1] }}
      className="flex h-full flex-col items-center justify-center gap-2 p-8 text-center"
    >
      <div className="mb-1 flex h-10 w-10 items-center justify-center rounded-full border border-line text-ink-3">{icon}</div>
      <div className="text-[13px] font-semibold text-ink">{title}</div>
      {body && <div className="max-w-sm text-xs text-ink-3">{body}</div>}
      {action && <div className="mt-2">{action}</div>}
    </motion.div>
  );
}

export function Tabs<T extends string>({
  value,
  onChange,
  tabs,
  right,
}: {
  value: T;
  onChange: (v: T) => void;
  tabs: { value: T; label: string; icon?: ReactNode; count?: number }[];
  right?: ReactNode;
}) {
  const id = useId();
  return (
    <div className="flex h-9 shrink-0 items-stretch overflow-x-auto border-b border-line px-1.5 [scrollbar-width:none]">
      {tabs.map((t) => (
        <button
          key={t.value}
          onClick={() => onChange(t.value)}
          className={clsx(
            "relative flex shrink-0 items-center gap-1.5 px-3 text-xs font-medium whitespace-nowrap transition-colors",
            value === t.value ? "text-ink" : "text-ink-3 hover:text-ink-2",
          )}
        >
          {t.icon}
          {t.label}
          {t.count !== undefined && (
            <span className={clsx("num rounded-[3px] px-1 text-[10px] transition-colors", value === t.value ? "bg-accent text-accent-fg" : "bg-surface-3 text-ink-3")}>
              {t.count}
            </span>
          )}
          {value === t.value && (
            <motion.span layoutId={`tab-${id}`} transition={{ type: "spring", stiffness: 500, damping: 40 }} className="absolute inset-x-2 -bottom-px h-[2px] bg-accent" />
          )}
        </button>
      ))}
      <div className="sticky right-0 ml-auto flex shrink-0 items-center gap-1 bg-surface-solid pl-2">{right}</div>
    </div>
  );
}

export function Card({ title, actions, children, className, bodyClass }: { title?: ReactNode; actions?: ReactNode; children: ReactNode; className?: string; bodyClass?: string }) {
  return (
    <div className={clsx("panel flex min-h-0 flex-col overflow-hidden", className)}>
      {(title || actions) && (
        <div className="flex h-10 shrink-0 items-center justify-between gap-2 border-b border-line px-3.5">
          <div className="flex min-w-0 items-center gap-2 text-[13px] font-semibold text-ink">{title}</div>
          <div className="flex items-center gap-1">{actions}</div>
        </div>
      )}
      <div className={clsx("min-h-0 flex-1", bodyClass)}>{children}</div>
    </div>
  );
}
