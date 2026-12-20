import { ChartPanel } from "../backtest/ChartPanel";
import { ResultPanel } from "../backtest/ResultPanel";
import { BuilderView } from "../../views/BuilderView";
import { CompareView } from "../../views/CompareView";
import { OptimizeView } from "../../views/OptimizeView";
import { PortfolioView } from "../../views/PortfolioView";
import { PANELS, type PanelKind } from "./panels";

/** Renders one registered panel on its own (pop-out window body). */
export function PanelContent({ kind }: { kind: PanelKind }) {
  const def = PANELS[kind];
  if (kind === "chart") return <ChartPanel variant="window" />;
  if (def.bottomTab) return <ResultPanel tab={def.bottomTab} />;
  switch (def.view) {
    case "compare":
      return <CompareView />;
    case "optimize":
      return <OptimizeView />;
    case "portfolio":
      return <PortfolioView />;
    case "builder":
      return <BuilderView />;
    default:
      return null;
  }
}
