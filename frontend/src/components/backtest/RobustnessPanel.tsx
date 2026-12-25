import type { BacktestResult } from "../../lib/types";
import { CostSensitivity } from "./CostSensitivity";
import { CrisisPeriods } from "./CrisisPeriods";

/** Tests that tell whether a result can be trusted. */
export function RobustnessPanel({ result }: { result: BacktestResult }) {
  return (
    <div className="grid h-full content-start gap-5 overflow-auto p-3 xl:grid-cols-2">
      <CostSensitivity result={result} />
      <CrisisPeriods result={result} />
    </div>
  );
}
