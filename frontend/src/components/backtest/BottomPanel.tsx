import { BarChart3, ChevronDown, ChevronUp, Download, Eraser, ListOrdered, Scale, Terminal } from "lucide-react";
import { useCallback, useRef } from "react";
import { useExport } from "../../hooks/useExport";
import type { Trade } from "../../lib/types";
import { useApp } from "../../store/app";
import { IconButton } from "../ui/Button";
import { EmptyState, Skeleton, Tabs } from "../ui/Misc";
import { ComparisonTable } from "./ComparisonTable";
import { ConsolePanel } from "./ConsolePanel";
import { MetricsPanel } from "./MetricsPanel";
import { TradeLog } from "./TradeLog";

export function BottomPanel() {
  const result = useApp((s) => s.result);
  const running = useApp((s) => s.running);
  const open = useApp((s) => s.bottomOpen);
  const height = useApp((s) => s.bottomHeight);
  const tab = useApp((s) => s.bottomTab);
  const setTab = useApp((s) => s.setBottomTab);
  const toggle = useApp((s) => s.toggleBottom);
  const setHeight = useApp((s) => s.setBottomHeight);
  const focusTrade = useApp((s) => s.focusTrade);
  const setFocusTrade = useApp((s) => s.setFocusTrade);
  const clearConsole = useApp((s) => s.clearConsole);
  const doExport = useExport();
  const drag = useRef<{ y: number; h: number } | null>(null);

  const onSelect = useCallback((t: Trade) => setFocusTrade(t.id), [setFocusTrade]);

  const startDrag = (e: React.PointerEvent) => {
    drag.current = { y: e.clientY, h: height };
    const move = (ev: PointerEvent) => drag.current && setHeight(drag.current.h + (drag.current.y - ev.clientY));
    const up = () => {
      drag.current = null;
      window.removeEventListener("pointermove", move);
      window.removeEventListener("pointerup", up);
      document.body.style.cursor = "";
    };
    document.body.style.cursor = "row-resize";
    window.addEventListener("pointermove", move);
    window.addEventListener("pointerup", up);
  };

  const intraday = !!result && result.request.timeframe !== "1d" && result.request.timeframe !== "1wk";

  return (
    <div className="panel relative flex shrink-0 flex-col" style={{ height: open ? height : 37 }}>
      {open && <div onPointerDown={startDrag} className="absolute inset-x-0 -top-1.5 z-10 h-3 cursor-row-resize" title="Drag to resize" />}
      <Tabs
        value={tab}
        onChange={(t) => setTab(t)}
        tabs={[
          { value: "trades", label: "Trade Log", icon: <ListOrdered className="h-3.5 w-3.5" />, count: result?.trades.length },
          { value: "metrics", label: "Metrics", icon: <BarChart3 className="h-3.5 w-3.5" /> },
          { value: "comparison", label: "vs Buy & Hold", icon: <Scale className="h-3.5 w-3.5" /> },
          { value: "log", label: "Execution Log", icon: <Terminal className="h-3.5 w-3.5" /> },
        ]}
        right={
          <>
            {tab === "trades" && result && (
              <IconButton label="Export trade log CSV (Ctrl+E)" onClick={() => doExport("trades")}>
                <Download className="h-3.5 w-3.5" />
              </IconButton>
            )}
            {tab === "log" && (
              <IconButton label="Clear log" onClick={clearConsole}>
                <Eraser className="h-3.5 w-3.5" />
              </IconButton>
            )}
            <IconButton label={open ? "Collapse panel (Ctrl+J)" : "Expand panel (Ctrl+J)"} onClick={toggle}>
              {open ? <ChevronDown className="h-4 w-4" /> : <ChevronUp className="h-4 w-4" />}
            </IconButton>
          </>
        }
      />
      {open && (
        <div className="min-h-0 flex-1">
          {tab === "log" ? (
            <ConsolePanel />
          ) : running ? (
            <div className="space-y-2 p-3">
              {Array.from({ length: 6 }).map((_, i) => (
                <Skeleton key={i} className="h-5" />
              ))}
            </div>
          ) : !result ? (
            <EmptyState icon={<ListOrdered className="h-5 w-5" />} title="No results yet" body="Run a backtest to populate the trade log and metrics." />
          ) : tab === "trades" ? (
            <TradeLog trades={result.trades} intraday={intraday} onSelect={onSelect} selected={focusTrade} />
          ) : tab === "metrics" ? (
            <MetricsPanel result={result} />
          ) : (
            <ComparisonTable m={result.metrics} />
          )}
        </div>
      )}
    </div>
  );
}
