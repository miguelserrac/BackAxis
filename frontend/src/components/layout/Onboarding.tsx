import clsx from "clsx";
import { Play, X } from "lucide-react";
import { AnimatePresence, motion } from "motion/react";
import { useEffect, useRef } from "react";
import { create } from "zustand";
import { persist } from "zustand/middleware";
import { useT } from "../../i18n";
import { api } from "../../lib/api";
import { windowMode } from "../../lib/windowing";
import { useApp } from "../../store/app";
import { Button, IconButton } from "../ui/Button";

const STEPS = ["asset", "strategy", "explore"] as const;

/** Bundled synthetic series used by "Load sample & run" (works offline). */
export const SAMPLE_CONFIG = { symbol: "DEMO:INDEX", timeframe: "1d" as const, start: "2015-01-01", end: "2024-12-31", strategy: "ma_cross" };

const useOnboarding = create<{ dismissed: boolean; open: boolean; step: number; set: (p: Partial<{ dismissed: boolean; open: boolean; step: number }>) => void }>()(
  persist((set) => ({ dismissed: false, open: false, step: 0, set }), {
    name: "backaxis-onboarding",
    partialize: (s) => ({ dismissed: s.dismissed }),
  }),
);

/** Re-opens the guide (Settings → About). */
export const openOnboarding = () => useOnboarding.setState({ open: true, step: 0 });

export function loadSampleAndRun() {
  const st = useApp.getState();
  st.setConfig(SAMPLE_CONFIG);
  st.setView("backtest");
  void st.runBacktest();
}

/**
 * Discreet, dismissible three-step guide. Shown once in the main window when the
 * profile is empty (no cached data, no saved backtests); "Load sample & run"
 * fills the chart and KPIs from the bundled demo dataset without any network.
 */
export function Onboarding() {
  const { t } = useT();
  const { dismissed, open, step, set } = useOnboarding();
  const engine = useApp((s) => s.engine);
  const checked = useRef(false);
  const cardRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    if (windowMode !== "main" || dismissed || checked.current || engine !== "online") return;
    checked.current = true;
    Promise.all([api.cache(), api.savedBacktests()])
      .then(([cache, saved]) => {
        if (!cache.series.length && !saved.length) set({ open: true, step: 0 });
      })
      .catch(() => undefined);
  }, [engine, dismissed, set]);

  useEffect(() => {
    if (open) cardRef.current?.focus();
  }, [open]);

  // Once the sample has been loaded, leaving the Backtest module closes the guide.
  const view = useApp((s) => s.view);
  useEffect(() => {
    if (open && dismissed && view !== "backtest") set({ open: false });
  }, [view, open, dismissed, set]);

  const close = () => set({ open: false, dismissed: true });
  const key = STEPS[step];

  return (
    <AnimatePresence>
      {open && (
        <motion.div
          ref={cardRef}
          role="dialog"
          aria-modal="false"
          aria-labelledby="onboarding-title"
          tabIndex={-1}
          onKeyDown={(e) => e.key === "Escape" && close()}
          initial={{ opacity: 0, y: 12 }}
          animate={{ opacity: 1, y: 0 }}
          exit={{ opacity: 0, y: 8 }}
          transition={{ type: "spring", stiffness: 420, damping: 36 }}
          className="panel fixed right-4 bottom-10 z-40 w-[360px] p-4 shadow-pop outline-none"
        >
          <div className="mb-2 flex items-start justify-between gap-2">
            <div>
              <div className="eyebrow">{t("onboarding.step", { n: step + 1, total: STEPS.length })}</div>
              <h2 id="onboarding-title" className="mt-0.5 text-[13px] font-semibold text-ink">
                {t("onboarding.title")}
              </h2>
            </div>
            <IconButton label={t("onboarding.dismiss")} onClick={close}>
              <X className="h-3.5 w-3.5" />
            </IconButton>
          </div>
          <ol className="mb-3 flex gap-1" aria-hidden>
            {STEPS.map((s, i) => (
              <li key={s} className={clsx("h-[2px] flex-1 rounded-full transition-colors", i <= step ? "bg-accent" : "bg-surface-3")} />
            ))}
          </ol>
          <AnimatePresence mode="wait" initial={false}>
            <motion.div key={key} initial={{ opacity: 0, x: 8 }} animate={{ opacity: 1, x: 0 }} exit={{ opacity: 0, x: -8 }} transition={{ duration: 0.18 }}>
              <div className="text-xs font-semibold text-ink">{t(`onboarding.steps.${key}.title`)}</div>
              <p className="mt-1 text-xs leading-relaxed text-ink-2">{t(`onboarding.steps.${key}.body`)}</p>
            </motion.div>
          </AnimatePresence>
          <p className="mt-2 text-[10.5px] leading-relaxed text-ink-3">{t("onboarding.demoBody")}</p>
          <div className="mt-3 flex items-center gap-1.5">
            <Button size="sm" variant="primary" icon={<Play className="h-3 w-3" fill="currentColor" />} onClick={() => { loadSampleAndRun(); set({ step: STEPS.length - 1, dismissed: true }); }}>
              {t("onboarding.loadSample")}
            </Button>
            <div className="flex-1" />
            {step > 0 && (
              <Button size="sm" variant="ghost" onClick={() => set({ step: step - 1 })}>
                {t("onboarding.back")}
              </Button>
            )}
            {step < STEPS.length - 1 ? (
              <Button size="sm" onClick={() => set({ step: step + 1 })}>
                {t("onboarding.next")}
              </Button>
            ) : (
              <Button size="sm" onClick={close}>
                {t("onboarding.dismiss")}
              </Button>
            )}
          </div>
        </motion.div>
      )}
    </AnimatePresence>
  );
}
