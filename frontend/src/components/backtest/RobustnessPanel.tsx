import type { BacktestResult } from "../../lib/types";
import { CostSensitivity } from "./CostSensitivity";

/** Tests that tell whether a result can be trusted. */
export function RobustnessPanel({ result }: { result: BacktestResult }) {
  return (
    <div className="h-full overflow-auto p-3">
      <CostSensitivity result={result} />
    </div>
  );
}
