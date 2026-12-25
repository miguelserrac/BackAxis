import clsx from "clsx";
import { Play, ShieldCheck } from "lucide-react";
import { create } from "zustand";
import { useJob } from "../../hooks/useJob";
import { i18n, useT } from "../../i18n";
import { api } from "../../lib/api";
import { gridAround, robustnessTests, STEPS, type Grade, type TestId } from "../../lib/robustness";
import type { BacktestResult } from "../../lib/types";
import { useApp } from "../../store/app";
import { Button } from "../ui/Button";
import { JobProgress } from "../ui/JobProgress";

const TONES: Record<Grade, string> = { good: "text-pos", caution: "text-warn", bad: "text-neg", none: "text-ink-2", pending: "text-ink-3" };

interface Pending {
  /** Test in progress. */
  step: { i: number; n: number; test: TestId } | null;
  jobId: string | null;
  stop: boolean;
  /** Why some tests of the run `key` could not be done. */
  errors: { key: string; of: Partial<Record<TestId, string>> };
}

/** Outside the component: the tests go on when another tab is shown. */
const usePending = create<Pending>(() => ({ step: null, jobId: null, stop: false, errors: { key: "", of: {} } }));

/** One sentence per test, and a button for those that did not run with this strategy and data. */
export function RobustnessReport({ result }: { result: BacktestResult }) {
  const tr = useT();
  const { t } = tr;
  const key = result.reproducibility?.run_key ?? "";
  const tests = robustnessTests(result, useApp((s) => s.robust[key]), tr);
  const { step, stop, errors } = usePending();
  const job = useJob();

  const pending = STEPS.filter((s) => s.tests.some((id) => tests.find((x) => x.id === id)?.grade === "pending"));
  const pendingTests = tests.filter((x) => x.grade === "pending").length;

  const run = async () => {
    const failed: Partial<Record<TestId, string>> = {};
    const fail = (ids: TestId[], message: string) => ids.forEach((id) => (failed[id] = message));
    const follow = <T,>(fn: (id: string) => Promise<T>) =>
      job.run((jobId) => {
        usePending.setState({ jobId });
        return fn(jobId);
      });
    usePending.setState({ stop: false, errors: { key, of: {} } });
    for (const [i, s] of pending.entries()) {
      usePending.setState({ step: { i: i + 1, n: pending.length, test: s.tests[0] } });
      if (s.needsGrid && !gridAround(result)) {
        fail(s.tests, i18n().t("robustness.noParams"));
        continue;
      }
      try {
        const finished = await s.run(result, follow);
        if (!finished || usePending.getState().stop) {
          useApp.getState().log("backtest", i18n().t("robust.jobs.cancelled"), "warn");
          break;
        }
      } catch (e) {
        fail(s.tests, i18n().t("robustness.failed", { error: (e as Error).message }));
      }
    }
    usePending.setState({ step: null, jobId: null, errors: { key, of: failed } });
  };

  const cancel = () => {
    const { jobId } = usePending.getState();
    usePending.setState({ stop: true });
    if (job.running) job.cancel();
    else if (jobId) api.cancelJob(jobId).catch(() => undefined);
  };

  return (
    <section>
      <div className="mb-1.5 flex items-center gap-2">
        <h3 className="eyebrow flex items-center gap-1.5 font-semibold text-ink-2">
          <ShieldCheck className="h-3 w-3" /> {t("robustness.title")}
        </h3>
        {(pendingTests > 0 || step) && (
          <Button size="sm" variant="primary" className="ml-auto" icon={<Play className="h-3 w-3" fill="currentColor" />} loading={!!step} onClick={run}>
            {step ? t("robustness.running", { i: step.i, n: step.n, test: t(`robustness.tests.${step.test}.name`) }) : t("robustness.run", { n: pendingTests })}
          </Button>
        )}
      </div>
      {/* One bar for the whole series, so the cancel button stays in place between tests. */}
      <JobProgress job={{ ...job, running: !!step, cancelling: stop }} onCancel={cancel} className="mb-2" />
      <table className="w-full text-xs" data-selectable>
        <thead>
          <tr className="eyebrow border-b border-line text-left">
            {(["test", "result", "meaning"] as const).map((c, i) => (
              <th key={c} className={clsx("py-1 font-semibold", i && "pl-3")}>{t(`robustness.cols.${c}`)}</th>
            ))}
            <th className="hidden py-1 pl-3 text-right font-semibold lg:table-cell">{t("robustness.cols.limits")}</th>
          </tr>
        </thead>
        <tbody className="divide-y divide-line/60">
          {tests.map((x) => (
            <tr key={x.id} className="align-top">
              <td className="py-1.5 whitespace-nowrap text-ink">{t(`robustness.tests.${x.id}.name`)}</td>
              <td className={clsx("py-1.5 pl-3 font-semibold whitespace-nowrap", TONES[x.grade])}>{t(`robustness.grades.${x.grade}`)}</td>
              <td className={clsx("py-1.5 pl-3 leading-relaxed", x.grade === "pending" ? "text-ink-3" : "text-ink-2")}>
                {(x.grade === "pending" && errors.key === key && errors.of[x.id]) || x.text}
              </td>
              <td className="num hidden py-1.5 pl-3 text-right text-[10.5px] whitespace-nowrap text-ink-3 lg:table-cell">{t(`robustness.tests.${x.id}.limits`)}</td>
            </tr>
          ))}
        </tbody>
      </table>
      <p className="mt-2 text-[11px] leading-relaxed text-ink-3">
        {t("robustness.note")} {tests.some((x) => x.grade === "pending" && (x.id === "dsr" || x.id === "pbo")) && t("robustness.trialsNote")}
      </p>
    </section>
  );
}
