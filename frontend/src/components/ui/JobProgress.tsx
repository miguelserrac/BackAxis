import clsx from "clsx";
import { Square } from "lucide-react";
import { motion } from "motion/react";
import { useT } from "../../i18n";
import { fmt } from "../../lib/format";
import type { JobState } from "../../hooks/useJob";
import { Button } from "./Button";

/** Real progress of a long engine job with a Cancel / Stop action (shown only while it runs). */
export function JobProgress({ job, onCancel, className }: { job: JobState; onCancel: () => void; className?: string }) {
  const { t } = useT();
  if (!job.running) return null;
  const pct = job.progress ?? null;
  return (
    <motion.div initial={{ opacity: 0, y: -4 }} animate={{ opacity: 1, y: 0 }} transition={{ duration: 0.2 }} className={clsx("space-y-1.5", className)}>
      <div className="relative h-[3px] overflow-hidden rounded-full bg-surface-3">
        {pct === null ? (
          <span className="progress-bar absolute inset-y-0 w-2/5 bg-accent opacity-70" />
        ) : (
          <motion.span className="absolute inset-y-0 left-0 bg-accent" animate={{ width: `${Math.max(2, pct)}%` }} transition={{ duration: 0.3, ease: "easeOut" }} />
        )}
      </div>
      <div className="flex items-center justify-between gap-2">
        <span className="num text-[11px] text-ink-3">
          {job.cancelling
            ? t("robust.jobs.cancelling")
            : job.total > 0
              ? job.message === "pbo"
                ? `${t("skill.computing")}${pct !== null ? ` · ${fmt.num(pct, 0)}%` : ""}`
                : `${t("robust.jobs.progress", { done: fmt.int(job.done), total: fmt.int(job.total) })}${pct !== null ? ` · ${fmt.num(pct, 0)}%` : ""}`
              : "…"}
        </span>
        <Button size="sm" variant="secondary" icon={<Square className="h-3 w-3" fill="currentColor" />} disabled={job.cancelling} onClick={onCancel}>
          {job.cancelling ? t("robust.jobs.cancelling") : t("robust.jobs.cancel")}
        </Button>
      </div>
    </motion.div>
  );
}
