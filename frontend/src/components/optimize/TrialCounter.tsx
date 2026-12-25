import { RotateCcw } from "lucide-react";
import { useEffect, useState } from "react";
import { i18n, useT } from "../../i18n";
import { api } from "../../lib/api";
import { fmt } from "../../lib/format";
import { useApp } from "../../store/app";
import { useDataVersion } from "../../store/sync";

/** Combinations already tried with the current symbol, timeframe and strategy. */
export function TrialCounter() {
  const { t, strategyName } = useT();
  const { symbol, timeframe, strategy } = useApp((s) => s.config);
  const info = useApp((s) => s.strategies.find((x) => x.id === strategy));
  const engine = useApp((s) => s.engine);
  const version = useDataVersion("trials");
  const [trials, setTrials] = useState<number | null>(null);

  useEffect(() => {
    if (engine !== "online" || !symbol) return setTrials(null);
    let current = true;
    api
      .trials({ symbol, timeframe, strategy })
      .then((r) => current && setTrials(r.trials))
      .catch(() => current && setTrials(null));
    return () => {
      current = false;
    };
  }, [symbol, timeframe, strategy, engine, version]);

  const reset = async () => {
    const name = info ? strategyName(info.id, info.name) : strategy;
    if (!window.confirm(t("skill.confirmReset", { strategy: name, symbol, timeframe, n: fmt.int(trials) }))) return;
    const { toast } = useApp.getState();
    try {
      await api.resetTrials({ symbol, timeframe, strategy });
      toast({ kind: "success", title: i18n().t("skill.resetDone"), body: i18n().t("skill.resetDoneBody") });
    } catch (e) {
      toast({ kind: "error", title: i18n().t("skill.resetFailed"), body: (e as Error).message });
    }
  };

  return (
    <div title={t("skill.counterHint")} className="flex items-center justify-between rounded-[5px] border border-line bg-surface-2/50 px-2.5 py-2 text-xs">
      <span className="text-ink-2">{t("skill.counter")}</span>
      <span className="flex items-center gap-2">
        <span className="num font-semibold text-ink">{fmt.int(trials)}</span>
        <button
          type="button"
          onClick={reset}
          disabled={!trials}
          title={t("skill.reset")}
          aria-label={t("skill.reset")}
          className="text-ink-3 transition-colors hover:text-ink disabled:opacity-40 disabled:hover:text-ink-3"
        >
          <RotateCcw className="h-3 w-3" />
        </button>
      </span>
    </div>
  );
}
