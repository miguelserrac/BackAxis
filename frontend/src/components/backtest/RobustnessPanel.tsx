import type { BacktestResult } from "../../lib/types";
import { CostSensitivity } from "./CostSensitivity";
import { CrisisPeriods } from "./CrisisPeriods";
import { RobustnessReport } from "./RobustnessReport";

/** Tests that tell whether a result can be trusted. */
export function RobustnessPanel({ result }: { result: BacktestResult }) {
  return (
    <div className="h-full space-y-5 overflow-auto p-3">
      <RobustnessReport result={result} />
      <div className="grid gap-5 xl:grid-cols-2">
        <CostSensitivity result={result} />
        <CrisisPeriods result={result} />
      </div>
    </div>
  );
}
