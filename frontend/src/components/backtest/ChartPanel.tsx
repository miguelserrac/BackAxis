import clsx from "clsx";
import { AlertTriangle, CandlestickChart, Check, Layers, Maximize2, Minimize2, NotebookPen, Play, ShieldAlert, ShieldCheck, Waves } from "lucide-react";
import { AnimatePresence, motion } from "motion/react";
import { useEffect, useMemo, useState } from "react";
import { BacktestChart, type ChartLabels, type ChartToggles } from "../charts/BacktestChart";
import { ErrorBoundary } from "../ui/ErrorBoundary";
import { AssumptionsChip } from "./Assumptions";
import { sendResultToPaper } from "../../lib/paperActions";
import { Button, IconButton } from "../ui/Button";
import { Segmented } from "../ui/Field";
import { Badge, EmptyState, Skeleton } from "../ui/Misc";
import { MenuItem, Popover } from "../ui/Overlay";
import { useT } from "../../i18n";
import { api } from "../../lib/api";
import { resolveAccent, useAppearance } from "../../lib/appearance";
import type { GuardWarning, IndicatorsResult } from "../../lib/types";
import { useApp } from "../../store/app";
import { usePrefs, type ScaleMode, type SeriesStyle } from "../../store/prefs";
import { create } from "zustand";
import { PopOutButton } from "../windows/PopOutButton";

const OVERLAY_STUDIES: { type: string; params?: Record<string, number | string> }[] = [
  { type: "sma", params: { period: 50 } },
  { type: "ema", params: { period: 21 } },
  { type: "bollinger", params: { period: 20, std: 2 } },
  { type: "donchian", params: { period: 20 } },
  { type: "keltner", params: { period: 20, mult: 2 } },
  { type: "vwap", params: { anchor: "session" } },
  { type: "supertrend", params: { period: 10, mult: 3 } },
  { type: "atr_bands", params: { period: 14, mult: 2 } },
];
const OSCILLATORS = ["rsi", "macd", "stochastic", "adx", "atr"];

function Toggle({ on, onClick, children }: { on: boolean; onClick: () => void; children: React.ReactNode }) {
  return (
    <button
      onClick={onClick}
      aria-pressed={on}
      className={clsx(
        "h-6 rounded-[4px] border px-2 text-[11px] font-medium whitespace-nowrap transition-[background-color,border-color,color,transform] duration-150 active:scale-95",
        on ? "border-line-strong bg-surface-3 text-ink" : "border-transparent text-ink-3 hover:text-ink",
      )}
    >
      {children}
    </button>
  );
}

function WarningsChip({ warnings }: { warnings: GuardWarning[] }) {
  const { t, tx } = useT();
  const n = warnings.length;
  return (
    <Popover
      align="right"
      width={320}
      trigger={(open, toggle) => (
        <button
          onClick={toggle}
          className={clsx(
            "flex h-6 items-center gap-1 rounded-[4px] border px-1.5 text-[11px] transition-colors",
            open ? "border-line-strong bg-surface-3" : "border-transparent hover:bg-surface-3",
            // Robustness checks are advisory: monochrome like the Assumptions chip (the warning
            // tone is reserved for structural data errors, failed downloads and offline data).
            n ? "text-ink-2" : "text-ink-3",
          )}
          title={t("warnings.title")}
          aria-label={`${t("warnings.title")}: ${n}`}
          aria-expanded={open}
        >
          {n ? <ShieldAlert className="h-3.5 w-3.5" /> : <ShieldCheck className="h-3.5 w-3.5" />}
          <span className="num">{n}</span>
        </button>
      )}
    >
      <div className="p-2">
        <div className="eyebrow mb-1.5">{t("warnings.title")}</div>
        {n === 0 ? (
          <div className="text-xs text-ink-2">{t("warnings.none")}</div>
        ) : (
          <ul className="space-y-1.5">
            {warnings.map((w, i) => (
              <li key={i} className="flex gap-2 text-[11.5px] leading-snug text-ink-2">
                <span className="mt-[5px] h-1 w-1 shrink-0 rounded-full bg-ink-3" />
                {tx(`warnings.${w.code}`, w.code, w as Record<string, string | number>)}
              </li>
            ))}
          </ul>
        )}
      </div>
    </Popover>
  );
}

/** Chart toggles survive switching between inline, full-screen and pop-out. */
const useChartToggles = create<{ toggles: ChartToggles; set: (t: ChartToggles) => void }>()((set) => ({
  toggles: { overlays: true, volume: true, benchmark: true, markers: true },
  set: (toggles) => set({ toggles }),
}));

/** Main chart panel: price, signals, equity, drawdown and studies. */
export function ChartPanel({ variant = "inline" }: { variant?: "inline" | "fullscreen" | "window" }) {
  const { t, tx, lang, strategyName } = useT();
  const result = useApp((s) => s.result);
  const runId = useApp((s) => s.runId);
  const running = useApp((s) => s.running);
  const error = useApp((s) => s.error);
  const theme = useApp((s) => s.theme);
  const runBacktest = useApp((s) => s.runBacktest);
  const engine = useApp((s) => s.engine);
  const focusTrade = useApp((s) => s.focusTrade);
  const setFullscreen = useApp((s) => s.setFullscreenChart);
  const fullscreen = variant === "fullscreen";
  const accent = useAppearance((s) => resolveAccent(s.accent, s.custom, theme));
  const prefs = usePrefs();
  const toggles = useChartToggles((s) => s.toggles);
  const setToggles = useChartToggles((s) => s.set);
  const [studies, setStudies] = useState<IndicatorsResult | null>(null);
  const flip = (k: keyof ChartToggles) => setToggles({ ...toggles, [k]: !toggles[k] });

  const studyKey = JSON.stringify([prefs.studies.map((s) => s.type), prefs.oscillator, result?.request.symbol, result?.request.timeframe, result?.request.start, result?.request.end, runId]);
  useEffect(() => {
    if (!result || (!prefs.studies.length && !prefs.oscillator)) {
      setStudies(null);
      return;
    }
    let cancelled = false;
    const items = [...prefs.studies, ...(prefs.oscillator ? [{ type: prefs.oscillator }] : [])];
    const r = result.request;
    api
      .indicators(r.symbol, r.timeframe, r.start, r.end, items)
      .then((res) => !cancelled && setStudies(res))
      .catch(() => !cancelled && setStudies(null));
    return () => {
      cancelled = true;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [studyKey]);

  const labels = useMemo<ChartLabels>(
    () => ({
      equityVsBH: t("chart.equityVsBH"),
      equity: t("chart.equity"),
      drawdown: t("chart.drawdown"),
      strategy: t("chart.strategy"),
      bh: t("common.bh"),
      buyMark: t("chart.buyMark"),
      sellMark: lang === "es" ? "V" : "S",
      is: t("chartPro.is"),
      oos: t("chartPro.oos"),
    }),
    [t, lang],
  );

  return (
    <motion.div
      key={fullscreen ? "fs" : "inline"}
      initial={fullscreen ? { opacity: 0, scale: 0.985 } : false}
      animate={{ opacity: 1, scale: 1 }}
      transition={{ type: "spring", stiffness: 420, damping: 36 }}
      className={clsx("panel relative flex min-h-0 flex-col overflow-hidden", fullscreen ? "h-full w-full shadow-pop" : "flex-1", variant === "window" && "rounded-none border-0")}
    >
      <div className="flex h-10 shrink-0 items-center gap-2 border-b border-line px-3.5">
        {/* In a pop-out the window header already names the panel, asset and strategy. */}
        {variant !== "window" && <CandlestickChart className="h-4 w-4 shrink-0 text-ink-3" />}
        {result ? (
          <motion.div key={runId} initial={{ opacity: 0, x: -6 }} animate={{ opacity: 1, x: 0 }} transition={{ duration: 0.3 }} className="flex min-w-0 items-center gap-2">
            {variant !== "window" && (
              <>
                <span className="num text-[13px] font-semibold text-ink">{result.request.symbol}</span>
                <Badge tone="accent">{strategyName(result.strategy.id, result.strategy.name)}</Badge>
                {result.notes?.includes("demo_data") && (
                  <span title={t("onboarding.demoBody")}>
                    <Badge>{t("onboarding.demoBadge")}</Badge>
                  </span>
                )}
              </>
            )}
            {result.request.direction && result.request.direction !== "long" && <Badge>{tx(`risk.directions.${result.request.direction}`, "")}</Badge>}
            <span className={clsx("num hidden truncate text-[11px] text-ink-3", variant === "window" ? "lg:inline" : "2xl:inline")}>
              {Object.entries(result.request.params)
                .map(([k, v]) => `${k}=${v}`)
                .join(" · ")}
            </span>
          </motion.div>
        ) : (
          <span className="text-[13px] font-semibold text-ink">{t("chart.title")}</span>
        )}
        <div className="ml-auto flex shrink-0 items-center gap-1">
          {result && <AssumptionsChip result={result} />}
          {result && (
            <IconButton label={t("scanner.sendPaper")} onClick={() => void sendResultToPaper(result)}>
              <NotebookPen className="h-3.5 w-3.5" />
            </IconButton>
          )}
          {result && <WarningsChip warnings={result.warnings} />}
          <Segmented size="sm" value={prefs.chartStyle} onChange={(v: SeriesStyle) => prefs.set({ chartStyle: v })}
            options={(["candles", "heikin", "line", "area"] as const).map((s) => ({ value: s, label: tx(`chartPro.styles.${s}`, s) }))} />
          <Segmented size="sm" value={prefs.chartScale} onChange={(v: ScaleMode) => prefs.set({ chartScale: v })}
            options={(["linear", "log", "percent"] as const).map((s) => ({ value: s, label: tx(`chartPro.scales.${s}`, s) }))} />
          <Popover
            align="right"
            width={230}
            trigger={(open, toggle) => (
              <Toggle on={open || prefs.studies.length > 0} onClick={toggle}>
                <span className="flex items-center gap-1">
                  <Layers className="h-3 w-3" /> {t("chartPro.studies")}
                  {prefs.studies.length > 0 && <span className="num">{prefs.studies.length}</span>}
                </span>
              </Toggle>
            )}
          >
            <div className="eyebrow px-2 pt-1 pb-1">{t("chartPro.studies")}</div>
            {OVERLAY_STUDIES.map((s) => (
              <MenuItem key={s.type} onClick={() => prefs.toggleStudy(s)} active={prefs.studies.some((x) => x.type === s.type)}
                icon={prefs.studies.some((x) => x.type === s.type) ? <Check className="h-3 w-3" /> : <span className="inline-block w-3" />}>
                {tx(`chartPro.studyNames.${s.type}`, s.type)}
              </MenuItem>
            ))}
            <div className="my-1 border-t border-line" />
            <div className="eyebrow px-2 pt-1 pb-1">{t("chartPro.oscillator")}</div>
            {[null, ...OSCILLATORS].map((o) => (
              <MenuItem key={o ?? "none"} onClick={() => prefs.set({ oscillator: o })} active={prefs.oscillator === o}
                icon={prefs.oscillator === o ? <Check className="h-3 w-3" /> : <span className="inline-block w-3" />}>
                {o ? tx(`chartPro.studyNames.${o}`, o) : t("chartPro.none")}
              </MenuItem>
            ))}
          </Popover>
          <Popover
            align="right"
            width={210}
            trigger={(open, toggle) => (
              <Toggle on={open} onClick={toggle}>
                <span className="flex items-center gap-1">
                  <Waves className="h-3 w-3" /> {t("chart.signals")}
                </span>
              </Toggle>
            )}
          >
            {(
              [
                ["overlays", t("chart.indicators")],
                ["markers", t("chart.signals")],
                ["volume", t("chart.volume")],
                ["benchmark", t("common.buyHold")],
              ] as const
            ).map(([k, label]) => (
              <MenuItem key={k} onClick={() => flip(k)} active={toggles[k]} icon={toggles[k] ? <Check className="h-3 w-3" /> : <span className="inline-block w-3" />}>
                {label}
              </MenuItem>
            ))}
            <MenuItem onClick={() => prefs.set({ showTradeLines: !prefs.showTradeLines })} active={prefs.showTradeLines}
              icon={prefs.showTradeLines ? <Check className="h-3 w-3" /> : <span className="inline-block w-3" />}>
              {t("chartPro.tradeLines")}
            </MenuItem>
            <MenuItem onClick={() => prefs.set({ showLevels: !prefs.showLevels })} active={prefs.showLevels}
              icon={prefs.showLevels ? <Check className="h-3 w-3" /> : <span className="inline-block w-3" />}>
              {t("chartPro.levels")}
            </MenuItem>
          </Popover>
          {variant !== "window" && (
            <IconButton label={fullscreen ? t("chartPro.exitFullscreen") : t("chartPro.fullscreen")} onClick={() => setFullscreen(!fullscreen)}>
              {fullscreen ? <Minimize2 className="h-3.5 w-3.5" /> : <Maximize2 className="h-3.5 w-3.5" />}
            </IconButton>
          )}
          {variant === "inline" && <PopOutButton kind="chart" />}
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
            <ErrorBoundary scope="chart" compact resetKey={runId}>
            <BacktestChart
              result={result}
              styleKey={`${theme}|${accent}|${lang}`}
              labels={labels}
              toggles={toggles}
              style={prefs.chartStyle}
              scale={prefs.chartScale}
              studies={studies}
              showTradeLines={prefs.showTradeLines}
              showLevels={prefs.showLevels}
              focusTrade={focusTrade}
            />
            </ErrorBoundary>
          </motion.div>
        )}
        <AnimatePresence>
          {running && (
            <motion.div key="loading" initial={{ opacity: 0 }} animate={{ opacity: 1 }} exit={{ opacity: 0 }} transition={{ duration: 0.2 }}
              className="absolute inset-0 z-20 flex flex-col gap-2 bg-surface-solid/75 p-4">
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
    </motion.div>
  );
}
