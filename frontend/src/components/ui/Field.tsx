import clsx from "clsx";
import { ChevronDown } from "lucide-react";
import { motion } from "motion/react";
import { useEffect, useId, useState, type ReactNode } from "react";

export function Label({ children, hint, htmlFor }: { children: ReactNode; hint?: ReactNode; htmlFor?: string }) {
  return (
    <label htmlFor={htmlFor} className="mb-1 flex items-center justify-between text-[11px] font-medium text-ink-2">
      <span>{children}</span>
      {hint && <span className="font-normal text-ink-3">{hint}</span>}
    </label>
  );
}

const inputBase =
  "focus-ring w-full rounded-[5px] border border-line bg-surface-solid text-ink outline-none transition-[border-color,box-shadow] hover:border-line-strong";

interface NumberInputProps {
  value: number;
  onChange: (v: number) => void;
  min?: number | null;
  max?: number | null;
  step?: number | null;
  suffix?: string;
  prefix?: string;
  className?: string;
  disabled?: boolean;
  id?: string;
  integer?: boolean;
}

/** Numeric input that commits on blur/Enter and supports arrow-key stepping. */
export function NumberInput({ value, onChange, min, max, step, suffix, prefix, className, disabled, id, integer }: NumberInputProps) {
  const [draft, setDraft] = useState(String(value));
  useEffect(() => setDraft(String(value)), [value]);

  const commit = (raw: string) => {
    let v = Number(raw.replace(",", "."));
    if (!Number.isFinite(v)) {
      setDraft(String(value));
      return;
    }
    if (integer) v = Math.round(v);
    if (min !== null && min !== undefined) v = Math.max(min, v);
    if (max !== null && max !== undefined) v = Math.min(max, v);
    setDraft(String(v));
    if (v !== value) onChange(v);
  };

  // Prefix and suffix are flex siblings of the input (never overlaid on it), so
  // long units such as "velas" or "bars" can't collide with 1–4 digit values.
  return (
    <div
      className={clsx(
        "focus-ring flex h-7 min-w-0 items-center gap-1 rounded-[5px] border border-line bg-surface-solid px-2 transition-[border-color,box-shadow] hover:border-line-strong",
        disabled && "pointer-events-none opacity-50",
        className,
      )}
    >
      {prefix && <span className="shrink-0 text-xs text-ink-3 select-none">{prefix}</span>}
      <input
        id={id}
        type="text"
        inputMode="decimal"
        disabled={disabled}
        value={draft}
        onChange={(e) => setDraft(e.target.value)}
        onBlur={(e) => commit(e.target.value)}
        onKeyDown={(e) => {
          if (e.key === "Enter") commit((e.target as HTMLInputElement).value);
          if (e.key === "ArrowUp" || e.key === "ArrowDown") {
            e.preventDefault();
            const s = (step ?? 1) * (e.shiftKey ? 10 : 1);
            const next = Number(draft) + (e.key === "ArrowUp" ? s : -s);
            commit(String(Math.round(next * 1e6) / 1e6));
          }
        }}
        className="num h-full w-full min-w-0 flex-1 bg-transparent text-right text-xs text-ink outline-none"
      />
      {suffix && <span className="shrink-0 text-[11px] whitespace-nowrap text-ink-3 select-none">{suffix}</span>}
    </div>
  );
}

export function Select<T extends string>({
  value,
  onChange,
  options,
  className,
  id,
}: {
  value: T;
  onChange: (v: T) => void;
  options: { value: T; label: string }[];
  className?: string;
  id?: string;
}) {
  return (
    <div className={clsx("relative", className)}>
      <select
        id={id}
        value={value}
        onChange={(e) => onChange(e.target.value as T)}
        className={clsx(inputBase, "h-7 appearance-none pr-7 pl-2 text-xs")}
      >
        {options.map((o) => (
          <option key={o.value} value={o.value}>
            {o.label}
          </option>
        ))}
      </select>
      <ChevronDown className="pointer-events-none absolute top-1/2 right-2 h-3.5 w-3.5 -translate-y-1/2 text-ink-3" />
    </div>
  );
}

export function TextInput(props: React.InputHTMLAttributes<HTMLInputElement>) {
  return <input {...props} className={clsx(inputBase, "h-7 px-2 text-xs", props.className)} />;
}

export function Slider({
  value,
  min,
  max,
  step,
  onChange,
}: {
  value: number;
  min: number;
  max: number;
  step: number;
  onChange: (v: number) => void;
}) {
  const fill = ((value - min) / (max - min || 1)) * 100;
  return (
    <input
      type="range"
      min={min}
      max={max}
      step={step}
      value={value}
      onChange={(e) => onChange(Number(e.target.value))}
      style={{ ["--fill" as string]: `${fill}%` }}
      className="w-full cursor-pointer"
    />
  );
}

export function Switch({ checked, onChange, label }: { checked: boolean; onChange: (v: boolean) => void; label?: string }) {
  return (
    <button
      type="button"
      role="switch"
      aria-checked={checked}
      aria-label={label}
      onClick={() => onChange(!checked)}
      className={clsx(
        "focus-ring relative inline-flex h-4 w-7 shrink-0 items-center rounded-full border p-px transition-colors duration-200",
        checked ? "justify-end border-accent bg-accent" : "justify-start border-line-strong bg-surface-3",
      )}
    >
      <motion.span
        layout
        transition={{ type: "spring", stiffness: 700, damping: 32 }}
        className={clsx("inline-block h-3 w-3 rounded-full shadow-sm", checked ? "bg-[var(--accent-contrast)]" : "bg-surface-solid")}
      />
    </button>
  );
}

export function Segmented<T extends string>({
  value,
  onChange,
  options,
  size = "md",
}: {
  value: T;
  onChange: (v: T) => void;
  options: { value: T; label: ReactNode; title?: string }[];
  size?: "sm" | "md";
}) {
  const id = useId();
  return (
    <div className="inline-flex rounded-[6px] border border-line bg-surface-2 p-0.5">
      {options.map((o) => {
        const active = value === o.value;
        return (
          <button
            key={o.value}
            type="button"
            title={o.title}
            onClick={() => onChange(o.value)}
            className={clsx(
              "relative rounded-[4px] font-medium transition-colors duration-150",
              size === "sm" ? "h-6 px-2 text-[11px]" : "h-[26px] px-2.5 text-xs",
              active ? "text-ink" : "text-ink-3 hover:text-ink-2",
            )}
          >
            {active && (
              <motion.span
                layoutId={`seg-${id}`}
                transition={{ type: "spring", stiffness: 520, damping: 38 }}
                className="absolute inset-0 rounded-[4px] bg-surface-solid shadow-[0_1px_2px_rgba(0,0,0,.08)] ring-1 ring-line"
              />
            )}
            <span className="relative">{o.label}</span>
          </button>
        );
      })}
    </div>
  );
}
