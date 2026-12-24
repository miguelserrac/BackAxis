import { RotateCcw, Server } from "lucide-react";
import { AnimatePresence, motion } from "motion/react";
import { useEffect, useState } from "react";
import { useT } from "../../i18n";
import { isTauri, restartEngine } from "../../lib/tauri";
import { useApp } from "../../store/app";
import { useEngine } from "../../store/engine";
import { Button, Spinner } from "../ui/Button";

/**
 * Discreet engine status bar for every window. A cold start shows a calm
 * "Starting the engine…" line (no transient red errors while its database opens);
 * a crash or hang reported by the shell's watchdog shows the state and a
 * "Restart engine" action once automatic restarts are exhausted.
 */
export function EngineBanner() {
  const { t } = useT();
  const engine = useApp((s) => s.engine);
  const shell = useEngine((s) => s.shell);
  const [slow, setSlow] = useState(false);
  const [requested, setRequested] = useState(false);

  useEffect(() => {
    if (engine !== "starting") {
      setSlow(false);
      return;
    }
    const id = setTimeout(() => setSlow(true), 6000);
    return () => clearTimeout(id);
  }, [engine]);

  useEffect(() => {
    if (engine === "online") setRequested(false);
  }, [engine]);

  const status = shell?.status;
  const canRestart = isTauri() && !!shell?.managed && (status === "failed" || (status === "crashed" && !shell.autoRestart) || (engine === "offline" && status !== "starting" && status !== "restarting"));
  const visible = engine !== "online" && (engine !== "starting" || slow || status === "restarting" || status === "crashed");

  let icon = <Spinner className="text-ink-3" />;
  let title = t("robust.engine.starting");
  let detail: string | null = slow ? t("robust.engine.startingHint") : null;
  if (requested || status === "restarting") {
    title = t("robust.engine.restarting");
    detail = null;
  } else if (status === "crashed") {
    title = shell?.message === "unresponsive" ? t("robust.engine.unresponsive") : t("robust.engine.crashed");
    detail = shell?.autoRestart ? t("robust.engine.autoRestart") : t("robust.engine.manualHint");
  } else if (status === "failed" || engine === "offline") {
    icon = <Server className="h-3.5 w-3.5 text-ink-2" />;
    title = !isTauri() ? t("errors.unreachable") : shell?.message?.startsWith("startup") ? t("robust.engine.failedStartup") : status === "failed" ? t("robust.engine.failed") : t("robust.engine.crashed");
    detail = shell?.logDir ? t("robust.engine.logs", { dir: shell.logDir }) : null;
  }

  const restart = () => {
    setRequested(true);
    void restartEngine();
  };

  return (
    <AnimatePresence initial={false}>
      {visible && (
        <motion.div
          role="status"
          initial={{ height: 0, opacity: 0 }}
          animate={{ height: "auto", opacity: 1 }}
          exit={{ height: 0, opacity: 0 }}
          transition={{ type: "spring", stiffness: 420, damping: 40 }}
          className="relative z-20 shrink-0 overflow-hidden border-b border-line bg-surface-solid"
        >
          <div className="flex items-center gap-3 px-3 py-2 text-xs">
            <span className="inline-flex shrink-0">{icon}</span>
            <span className="shrink-0 font-semibold text-ink">{title}</span>
            <span className="min-w-0 flex-1 truncate text-ink-3" data-selectable>
              {detail}
            </span>
            {canRestart && !requested && (
              <Button size="sm" variant="primary" icon={<RotateCcw className="h-3.5 w-3.5" />} onClick={restart}>
                {t("robust.engine.restart")}
              </Button>
            )}
          </div>
          {(engine === "starting" || requested) && (
            <div className="relative h-[2px] w-full overflow-hidden bg-surface-3">
              <span className="progress-bar absolute inset-y-0 w-1/3 bg-accent" />
            </div>
          )}
        </motion.div>
      )}
    </AnimatePresence>
  );
}
