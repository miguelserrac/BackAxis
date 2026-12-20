import clsx from "clsx";
import { AlertTriangle, CandlestickChart, Play } from "lucide-react";
import { useMemo, useState } from "react";
import { BottomPanel } from "../components/backtest/BottomPanel";
import { KpiStrip } from "../components/backtest/KpiStrip";
import { BacktestChart, type ChartToggles } from "../components/charts/BacktestChart";
import { Button } from "../components/ui/Button";
import { Badge, EmptyState, Skeleton } from "../components/ui/Misc";
import { useApp } from "../store/app";

function Toggle({ on, onClick, children }: { on: boolean; onClick: () => void; children: React.ReactNode }) {
  return (
    <button
      onClick={onClick}
      className={clsx(
        "h-6 rounded-md border px-2 text-[11px] font-medium transition-colors",
        on ? "border-accent/30 bg-accent-soft text-accent" : "border-line text-ink-3 hover:text-ink",
      )}
    >
      {children}
    </button>
  );
}

export function BacktestView() {
  const result = useApp((s) => s.result);
  const running = useApp((s) => s.running);
  const error = useApp((s) => s.error);
  const theme = useApp((s) => s.theme);
  const runBacktest = useApp((s) => s.runBacktest);
  const engine = useApp((s) => s.engine);
  const focusTrade = useApp((s) => s.focusTrade);
  const [toggles, setToggles] = useState<ChartToggles>({ overlays: true, volume: true, benchmark: true, markers: true, logScale: false });
  const flip = (k: keyof ChartToggles) => setToggles((t) => ({ ...t, [k]: !t[k] }));

  const focus = useMemo(() => {
    const t = result?.trades.find((x) => x.id === focusTrade);
    return t ? { from: t.entry_time, to: t.exit_time } : null;
  }, [focusTrade, result]);

  return (
    <div className="flex min-h-0 min-w-0 flex-1 flex-col gap-2.5 p-2.5">
      <KpiStrip metrics={result?.metrics ?? null} loading={running} />
      <div className="panel relative flex min-h-0 flex-1 flex-col overflow-hidden">
        <div className="flex h-10 shrink-0 items-center gap-2 border-b border-line px-3.5">
          <CandlestickChart className="h-4 w-4 text-ink-3" />
          {result ? (
            <>
              <span className="num text-[13px] font-semibold text-ink">{result.request.symbol}</span>
              <Badge tone="accent">{result.strategy.name}</Badge>
              <span className="num truncate text-[11px] text-ink-3">
                {Object.entries(result.request.params)
                  .map(([k, v]) => `${k}=${v}`)
                  .join(" · ")}
              </span>
            </>
          ) : (
            <span className="text-[13px] font-semibold text-ink">Chart</span>
          )}
          <div className="ml-auto flex items-center gap-1">
            <Toggle on={toggles.overlays} onClick={() => flip("overlays")}>
              Indicators
            </Toggle>
            <Toggle on={toggles.markers} onClick={() => flip("markers")}>
              Signals
            </Toggle>
            <Toggle on={toggles.volume} onClick={() => flip("volume")}>
              Volume
            </Toggle>
            <Toggle on={toggles.benchmark} onClick={() => flip("benchmark")}>
              Buy &amp; Hold
            </Toggle>
            <Toggle on={toggles.logScale} onClick={() => flip("logScale")}>
              Log
            </Toggle>
          </div>
        </div>
        <div className="relative min-h-0 flex-1">
          {result && <BacktestChart result={result} theme={theme} toggles={toggles} focus={focus} />}
          {running && (
            <div className="absolute inset-0 z-20 flex flex-col gap-2 bg-surface-solid/70 p-4 backdrop-blur-[1px]">
              <Skeleton className="h-[52%] w-full" />
              <Skeleton className="h-[26%] w-full" />
              <Skeleton className="h-[14%] w-full" />
            </div>
          )}
          {!result && !running && (
            <EmptyState
              icon={error ? <AlertTriangle className="h-5 w-5 text-neg" /> : <CandlestickChart className="h-5 w-5" />}
              title={error ? "Backtest failed" : "Ready when you are"}
              body={
                error ?? (
                  <>
                    Pick a ticker, a strategy and a date range, then press <kbd>Ctrl R</kbd>. Market data is downloaded automatically and cached
                    locally.
                  </>
                )
              }
              action={
                <Button variant="primary" icon={<Play className="h-3.5 w-3.5" fill="currentColor" />} onClick={() => runBacktest()} disabled={engine !== "online"}>
                  Run backtest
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
