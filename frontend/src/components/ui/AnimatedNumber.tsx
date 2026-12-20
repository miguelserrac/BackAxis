import { animate } from "motion/react";
import { useLayoutEffect, useRef } from "react";

/**
 * Count-up number. Text is written straight to the DOM node on every frame,
 * so the interpolation never triggers React re-renders.
 */
export function AnimatedNumber({
  value,
  format,
  runKey,
  duration = 0.9,
  delay = 0,
  className,
}: {
  value: number | null;
  format: (v: number | null) => string;
  runKey: unknown;
  duration?: number;
  delay?: number;
  className?: string;
}) {
  const ref = useRef<HTMLSpanElement>(null);
  const formatRef = useRef(format);
  formatRef.current = format;
  const lastRun = useRef<unknown>(undefined);

  useLayoutEffect(() => {
    const el = ref.current;
    if (!el) return;
    const fmt = formatRef.current;
    const fresh = lastRun.current !== runKey;
    lastRun.current = runKey;
    const reduce = window.matchMedia?.("(prefers-reduced-motion: reduce)").matches;
    if (value === null || !Number.isFinite(value) || !fresh || reduce) {
      el.textContent = fmt(value);
      return;
    }
    el.textContent = fmt(0);
    const controls = animate(0, value, {
      duration,
      delay,
      ease: [0.16, 1, 0.3, 1],
      onUpdate: (v) => {
        el.textContent = formatRef.current(v);
      },
      onComplete: () => {
        el.textContent = formatRef.current(value);
      },
    });
    return () => controls.stop();
  }, [value, runKey, duration, delay]);

  // Re-render with a new formatter (e.g. language switch) without replaying.
  useLayoutEffect(() => {
    if (ref.current && lastRun.current === runKey) ref.current.textContent = format(value);
  });

  return <span ref={ref} className={className} />;
}
