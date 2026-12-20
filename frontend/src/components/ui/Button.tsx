import clsx from "clsx";
import { AnimatePresence, motion } from "motion/react";
import type { ButtonHTMLAttributes, ReactNode } from "react";

type Variant = "primary" | "secondary" | "ghost" | "danger";
type Size = "sm" | "md";

interface Props extends ButtonHTMLAttributes<HTMLButtonElement> {
  variant?: Variant;
  size?: Size;
  icon?: ReactNode;
  kbd?: string;
  loading?: boolean;
}

const variants: Record<Variant, string> = {
  primary: "bg-accent text-accent-fg border-transparent hover:bg-accent-hover",
  secondary: "bg-surface-solid text-ink border-line hover:bg-surface-2 hover:border-line-strong",
  ghost: "bg-transparent text-ink-2 border-transparent hover:bg-surface-3 hover:text-ink",
  danger: "bg-surface-solid text-neg border-line hover:bg-neg-soft hover:border-neg/40",
};

export function Button({ variant = "secondary", size = "md", icon, kbd, loading, className, children, disabled, ...rest }: Props) {
  return (
    <button
      {...rest}
      disabled={disabled || loading}
      aria-busy={loading || undefined}
      className={clsx(
        "focus-ring relative inline-flex items-center justify-center gap-1.5 overflow-hidden rounded-[5px] border font-medium whitespace-nowrap",
        "transition-[background-color,border-color,color,transform] duration-150 ease-out active:scale-[0.97]",
        "disabled:pointer-events-none",
        disabled && !loading && "opacity-45",
        size === "sm" ? "h-7 px-2.5 text-xs" : "h-8 px-3 text-[13px]",
        variants[variant],
        className,
      )}
    >
      {loading && (
        <span className="pointer-events-none absolute inset-x-0 bottom-0 h-[2px] overflow-hidden">
          <span className="progress-bar absolute inset-y-0 w-2/5 bg-current opacity-60" />
        </span>
      )}
      <AnimatePresence mode="popLayout" initial={false}>
        {loading ? (
          <motion.span key="spin" initial={{ opacity: 0, scale: 0.6 }} animate={{ opacity: 1, scale: 1 }} exit={{ opacity: 0, scale: 0.6 }} className="inline-flex">
            <Spinner />
          </motion.span>
        ) : icon ? (
          <motion.span key="icon" initial={{ opacity: 0, scale: 0.6 }} animate={{ opacity: 1, scale: 1 }} exit={{ opacity: 0, scale: 0.6 }} className="inline-flex">
            {icon}
          </motion.span>
        ) : null}
      </AnimatePresence>
      {children}
      {kbd && <span className="ml-1 rounded-[3px] px-1 font-mono text-[10px] opacity-60 ring-1 ring-current/30">{kbd}</span>}
    </button>
  );
}

export function IconButton({
  label,
  active,
  className,
  children,
  ...rest
}: ButtonHTMLAttributes<HTMLButtonElement> & { label: string; active?: boolean }) {
  return (
    <button
      {...rest}
      aria-label={label}
      title={label}
      className={clsx(
        "focus-ring inline-flex h-7 w-7 items-center justify-center rounded-[5px] border border-transparent transition-[background-color,color,transform] duration-150 active:scale-90",
        active ? "bg-accent-soft text-ink" : "text-ink-3 hover:bg-surface-3 hover:text-ink",
        "disabled:pointer-events-none disabled:opacity-35",
        className,
      )}
    >
      {children}
    </button>
  );
}

export function Spinner({ className }: { className?: string }) {
  return (
    <svg className={clsx("h-3.5 w-3.5 animate-spin", className)} viewBox="0 0 24 24" fill="none">
      <circle cx="12" cy="12" r="9" stroke="currentColor" strokeOpacity=".25" strokeWidth="3" />
      <path d="M21 12a9 9 0 0 0-9-9" stroke="currentColor" strokeWidth="3" strokeLinecap="round" />
    </svg>
  );
}
