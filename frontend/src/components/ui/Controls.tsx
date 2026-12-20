import clsx from "clsx";
import { ChevronRight } from "lucide-react";
import { AnimatePresence, motion } from "motion/react";
import { useState, type ReactNode } from "react";
import { NumberInput, Segmented, Switch } from "./Field";

/** Collapsible side-panel section; open state persists per id in localStorage. */
export function Accordion({ id, title, icon, badge, children, defaultOpen = false }: { id: string; title: string; icon?: ReactNode; badge?: ReactNode; children: ReactNode; defaultOpen?: boolean }) {
  const key = `backaxis-acc-${id}`;
  const [open, setOpen] = useState<boolean>(() => {
    const v = localStorage.getItem(key);
    return v === null ? defaultOpen : v === "1";
  });
  const toggle = () => {
    localStorage.setItem(key, open ? "0" : "1");
    setOpen(!open);
  };
  return (
    <section className="border-b border-line">
      <button onClick={toggle} className="group flex w-full items-center gap-1.5 px-3.5 py-2.5 text-left">
        <ChevronRight className={clsx("h-3.5 w-3.5 text-ink-3 transition-transform duration-200", open && "rotate-90")} />
        <span className="flex items-center gap-1.5 text-ink-3 group-hover:text-ink-2">{icon}</span>
        <span className="eyebrow flex-1 font-semibold text-ink-2">{title}</span>
        {badge}
      </button>
      <AnimatePresence initial={false}>
        {open && (
          <motion.div
            initial={{ height: 0, opacity: 0 }}
            animate={{ height: "auto", opacity: 1 }}
            exit={{ height: 0, opacity: 0 }}
            transition={{ duration: 0.22, ease: [0.22, 1, 0.36, 1] }}
            className="overflow-hidden"
          >
            <div className="space-y-3 px-3.5 pb-3.5">{children}</div>
          </motion.div>
        )}
      </AnimatePresence>
    </section>
  );
}

/** Label on the left, control on the right. */
export function Row({ label, children, hint }: { label: ReactNode; children: ReactNode; hint?: ReactNode }) {
  return (
    <div className="flex items-center justify-between gap-2">
      <span className="min-w-0 text-[11px] font-medium text-ink-2">
        {label}
        {hint && <span className="ml-1 font-normal text-ink-3">{hint}</span>}
      </span>
      <div className="flex shrink-0 items-center gap-1.5">{children}</div>
    </div>
  );
}

/** Optional numeric rule: on/off switch, value and an optional unit-mode selector. */
export function ToggleValue<M extends string>({
  label,
  enabled,
  onEnabled,
  value,
  onValue,
  min,
  max,
  step,
  suffix,
  modes,
  mode,
  onMode,
  integer,
  inputClass = "w-[70px]",
}: {
  inputClass?: string;
  label: string;
  enabled: boolean;
  onEnabled: (v: boolean) => void;
  value: number;
  onValue: (v: number) => void;
  min?: number;
  max?: number;
  step?: number;
  suffix?: string;
  modes?: { value: M; label: string }[];
  mode?: M;
  onMode?: (m: M) => void;
  integer?: boolean;
}) {
  return (
    <div className="flex items-center justify-between gap-2">
      <label className="flex min-w-0 items-center gap-2 text-[11px] font-medium text-ink-2">
        <Switch checked={enabled} onChange={onEnabled} label={label} />
        <span className="truncate">{label}</span>
      </label>
      <div className={clsx("flex shrink-0 items-center gap-1 transition-opacity", !enabled && "opacity-45")}>
        {modes && mode && onMode && <Segmented size="sm" value={mode} onChange={onMode} options={modes} />}
        <NumberInput value={value} onChange={onValue} min={min} max={max} step={step} suffix={suffix} disabled={!enabled} integer={integer} className={inputClass} />
      </div>
    </div>
  );
}
