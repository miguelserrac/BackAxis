import { motion } from "motion/react";
import { createPortal } from "react-dom";
import { BottomPanel } from "../components/backtest/BottomPanel";
import { ChartPanel } from "../components/backtest/ChartPanel";
import { KpiStrip } from "../components/backtest/KpiStrip";
import { DetachedPlaceholder } from "../components/windows/DetachedPlaceholder";
import { useApp } from "../store/app";
import { useDetached } from "../store/windows";

export function BacktestView() {
  const result = useApp((s) => s.result);
  const runId = useApp((s) => s.runId);
  const running = useApp((s) => s.running);
  const fullscreen = useApp((s) => s.fullscreenChart);
  const chartDetached = useDetached("chart");

  return (
    <div className="flex min-h-0 min-w-0 flex-1 flex-col gap-2.5 p-2.5">
      <KpiStrip metrics={result?.metrics ?? null} loading={running} runKey={runId} />
      {chartDetached ? (
        <DetachedPlaceholder kind="chart" className="flex-1" />
      ) : fullscreen ? (
        <>
          <div className="min-h-0 flex-1" />
          {createPortal(
            <motion.div initial={{ opacity: 0 }} animate={{ opacity: 1 }} className="fixed inset-0 z-[80] bg-black/20 p-3">
              <ChartPanel key="fs" variant="fullscreen" />
            </motion.div>,
            document.body,
          )}
        </>
      ) : (
        <ChartPanel key="inline" variant="inline" />
      )}
      <BottomPanel />
    </div>
  );
}
