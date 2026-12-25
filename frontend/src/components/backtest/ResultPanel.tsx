import { ListOrdered } from "lucide-react";
import { useCallback } from "react";
import { useT } from "../../i18n";
import type { Trade } from "../../lib/types";
import { useApp } from "../../store/app";
import { ErrorBoundary } from "../ui/ErrorBoundary";
import { EmptyState, Skeleton } from "../ui/Misc";
import type { BottomTabKind } from "../windows/panels";
import { ComparisonTable } from "./ComparisonTable";
import { ConsolePanel } from "./ConsolePanel";
import { MaeMfe } from "./MaeMfe";
import { MetricsPanel } from "./MetricsPanel";
import { MonteCarloPanel } from "./MonteCarloPanel";
import { RobustnessPanel } from "./RobustnessPanel";
import { Tearsheet } from "./Tearsheet";
import { TradeLog } from "./TradeLog";

/** Content of one bottom-dock tab; also rendered alone in a pop-out window. A rendering
 * error stays inside the tab (Retry / copy details) and clears with the next run. */
export function ResultPanel({ tab }: { tab: BottomTabKind | "log" }) {
  const runId = useApp((s) => s.runId);
  return (
    <ErrorBoundary scope={`result:${tab}`} compact resetKey={`${tab}|${runId}`}>
      <ResultPanelBody tab={tab} />
    </ErrorBoundary>
  );
}

function ResultPanelBody({ tab }: { tab: BottomTabKind | "log" }) {
  const { t } = useT();
  const result = useApp((s) => s.result);
  const running = useApp((s) => s.running);
  const focusTrade = useApp((s) => s.focusTrade);
  const setFocusTrade = useApp((s) => s.setFocusTrade);
  const onSelect = useCallback((tr: Trade) => setFocusTrade(tr.id), [setFocusTrade]);
  const intraday = !!result && result.request.timeframe !== "1d" && result.request.timeframe !== "1wk";

  if (tab === "log") return <ConsolePanel />;
  if (tab === "montecarlo") return <MonteCarloPanel />;
  if (running)
    return (
      <div className="space-y-2 p-3">
        {Array.from({ length: 6 }).map((_, i) => (
          <Skeleton key={i} className="h-5" />
        ))}
      </div>
    );
  if (!result) return <EmptyState icon={<ListOrdered className="h-5 w-5" />} title={t("bottom.emptyTitle")} body={t("bottom.emptyBody")} />;
  switch (tab) {
    case "trades":
      return <TradeLog trades={result.trades} intraday={intraday} onSelect={onSelect} selected={focusTrade} />;
    case "metrics":
      return <MetricsPanel result={result} />;
    case "tearsheet":
      return <Tearsheet result={result} />;
    case "robustness":
      return <RobustnessPanel result={result} />;
    case "mae":
      return <MaeMfe result={result} />;
    default:
      return <ComparisonTable m={result.metrics} />;
  }
}
