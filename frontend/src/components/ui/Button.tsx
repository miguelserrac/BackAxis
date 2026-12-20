import clsx from "clsx";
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
  primary:
    "bg-accent text-white border-transparent hover:bg-accent-hover shadow-[0_1px_2px_rgba(16,24,40,.15),inset_0_1px_0_rgba(255,255,255,.18)]",
  secondary: "bg-surface-solid text-ink border-line hover:bg-surface-2 hover:border-line-strong shadow-[var(--shadow-sm)]",
  ghost: "bg-transparent text-ink-2 border-transparent hover:bg-surface-3 hover:text-ink",
  danger: "bg-surface-solid text-neg border-line hover:bg-neg-soft hover:border-neg/40",
};

export function Button({ variant = "secondary", size = "md", icon, kbd, loading, className, children, disabled, ...rest }: Props) {
  return (
    <button
      {...rest}
      disabled={disabled || loading}
      className={clsx(
        "focus-ring inline-flex items-center justify-center gap-1.5 rounded-md border font-medium whitespace-nowrap",
        "transition-[background,border-color,color,box-shadow,transform] duration-150 active:translate-y-px",
        "disabled:opacity-50 disabled:pointer-events-none",
        size === "sm" ? "h-7 px-2.5 text-xs" : "h-8 px-3 text-[13px]",
        variants[variant],
        className,
      )}
    >
      {loading ? <Spinner /> : icon}
      {children}
      {kbd && (
        <span
          className={clsx(
            "ml-1 rounded px-1 font-mono text-[10px]",
            variant === "primary" ? "bg-white/18 text-white/90" : "bg-surface-3 text-ink-3",
          )}
        >
          {kbd}
        </span>
      )}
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
        "focus-ring inline-flex h-7 w-7 items-center justify-center rounded-md border border-transparent transition-colors",
        active ? "bg-accent-soft text-accent" : "text-ink-2 hover:bg-surface-3 hover:text-ink",
        "disabled:opacity-40 disabled:pointer-events-none",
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
