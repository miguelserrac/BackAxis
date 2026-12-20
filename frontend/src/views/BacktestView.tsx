import clsx from "clsx";
import { AlertTriangle, CandlestickChart, Play } from "lucide-react";
import { AnimatePresence, motion } from "motion/react";
import { useMemo, useState } from "react";
import { BottomPanel } from "../components/backtest/BottomPanel";
import { KpiStrip } from "../components/backtest/KpiStrip";
import { BacktestChart, type ChartLabels, type ChartToggles } from "../components/charts/BacktestChart";
import { Button } from "../components/ui/Button";
import { Badge, EmptyState, Skeleton } from "../components/ui/Misc";
import { useT } from "../i18n";
import { resolveAccent, useAppearance } from "../lib/appearance";
import { useApp } from "../store/app";

function Toggle({ on, onClick, children }: { on: boolean; onClick: () => void; children: React.ReactNode }) {
  return (
    <button
      onClick={onClick}
      aria-pressed={on}
      className={clsx(
        "h-6 rounded-[4px] border px-2 text-[11px] font-medium transition-[background-color,border-color,color,transform] duration-150 active:scale-95",
        on ? "border-line-strong bg-surface-3 text-ink" : "border-transparent text-ink-3 hover:text-ink",
      )}
    >
      {children}
    </button>
  );
}

export function BacktestView() {
  const { t, lang, strategyName } = useT();
  const result = useApp((s) => s.result);
  const runId = useApp((s) => s.runId);
  const running = useApp((s) => s.running);
  const error = useApp((s) => s.error);
  const theme = useApp((s) => s.theme);
  const runBacktest = useApp((s) => s.runBacktest);
  const engine = useApp((s) => s.engine);
  const focusTrade = useApp((s) => s.focusTrade);
  const accent = useAppearance((s) => resolveAccent(s.accent, s.custom, theme));
  const [toggles, setToggles] = useState<ChartToggles>({ overlays: true, volume: true, benchmark: true, markers: true, logScale: false });
  const flip = (k: keyof ChartToggles) => setToggles((s) => ({ ...s, [k]: !s[k] }));

  const focus = useMemo(() => {
    const tr = result?.trades.find((x) => x.id === focusTrade);
    return tr ? { from: tr.entry_time, to: tr.exit_time } : null;
  }, [focusTrade, result]);

  const labels = useMemo<ChartLabels>(
    () => ({
      equityVsBH: t("chart.equityVsBH"),
      equity: t("chart.equity"),
      drawdown: t("chart.drawdown"),
      strategy: t("chart.strategy"),
      bh: t("common.bh"),
      buyMark: t("chart.buyMark"),
    }),
    [t],
  );

  return (
    <div className="flex min-h-0 min-w-0 flex-1 flex-col gap-2.5 p-2.5">
      <KpiStrip metrics={result?.metrics ?? null} loading={running} runKey={runId} />
      <div className="panel relative flex min-h-0 flex-1 flex-col overflow-hidden">
        <div className="flex h-10 shrink-0 items-center gap-2 border-b border-line px-3.5">
          <CandlestickChart className="h-4 w-4 shrink-0 text-ink-3" />
          {result ? (
            <motion.div key={runId} initial={{ opacity: 0, x: -6 }} animate={{ opacity: 1, x: 0 }} transition={{ duration: 0.3 }} className="flex min-w-0 items-center gap-2">
              <span className="num text-[13px] font-semibold text-ink">{result.request.symbol}</span>
              <Badge tone="accent">{strategyName(result.strategy.id, result.strategy.name)}</Badge>
              <span className="num truncate text-[11px] text-ink-3">
                {Object.entries(result.request.params)
                  .map(([k, v]) => `${k}=${v}`)
                  .join(" · ")}
              </span>
            </motion.div>
          ) : (
            <span className="text-[13px] font-semibold text-ink">{t("chart.title")}</span>
          )}
          <div className="ml-auto flex shrink-0 items-center gap-1">
            <Toggle on={toggles.overlays} onClick={() => flip("overlays")}>
              {t("chart.indicators")}
            </Toggle>
            <Toggle on={toggles.markers} onClick={() => flip("markers")}>
              {t("chart.signals")}
            </Toggle>
            <Toggle on={toggles.volume} onClick={() => flip("volume")}>
              {t("chart.volume")}
            </Toggle>
            <Toggle on={toggles.benchmark} onClick={() => flip("benchmark")}>
              {t("common.buyHold")}
            </Toggle>
            <Toggle on={toggles.logScale} onClick={() => flip("logScale")}>
              {t("chart.log")}
            </Toggle>
          </div>
        </div>
        <div className="relative min-h-0 flex-1">
          {result && (
            <motion.div
              key={runId}
              className="absolute inset-0"
              initial={{ opacity: 0, clipPath: "inset(0 100% 0 0)" }}
              animate={{ opacity: 1, clipPath: "inset(0 0% 0 0)" }}
              transition={{ delay: 0.12, duration: 0.7, ease: [0.65, 0, 0.35, 1], opacity: { duration: 0.25, delay: 0.12 } }}
            >
              <BacktestChart result={result} styleKey={`${theme}|${accent}|${lang}`} labels={labels} toggles={toggles} focus={focus} />
            </motion.div>
          )}
          <AnimatePresence>
            {running && (
              <motion.div
                key="loading"
                initial={{ opacity: 0 }}
                animate={{ opacity: 1 }}
                exit={{ opacity: 0 }}
                transition={{ duration: 0.2 }}
                className="absolute inset-0 z-20 flex flex-col gap-2 bg-surface-solid/75 p-4"
              >
                <Skeleton className="h-[52%] w-full" />
                <Skeleton className="h-[26%] w-full" />
                <Skeleton className="h-[14%] w-full" />
              </motion.div>
            )}
          </AnimatePresence>
          {!result && !running && (
            <EmptyState
              icon={error ? <AlertTriangle className="h-5 w-5 text-neg" /> : <CandlestickChart className="h-5 w-5" />}
              title={error ? t("chart.failedTitle") : t("chart.readyTitle")}
              body={error ?? t("chart.readyBody")}
              action={
                <Button variant="primary" icon={<Play className="h-3 w-3" fill="currentColor" />} onClick={() => runBacktest()} disabled={engine !== "online"}>
                  {t("ribbon.run")}
                </Button>
              }
            />
          )}
        </div>
      </div>
      <BottomPanel />
    </div>
  );
}
