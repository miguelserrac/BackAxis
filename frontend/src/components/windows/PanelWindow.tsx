import clsx from "clsx";
import { Minimize2, Pin } from "lucide-react";
import { AnimatePresence, motion } from "motion/react";
import { useEffect, useState } from "react";
import { useT } from "../../i18n";
import { dockPanelFromPopout } from "../../lib/windowActions";
import { isPinned, parentLabel, setPinned } from "../../lib/windowing";
import { useApp } from "../../store/app";
import { useWindows } from "../../store/windows";
import { IconButton, Spinner } from "../ui/Button";
import { Badge, Skeleton } from "../ui/Misc";
import { ErrorBoundary } from "../ui/ErrorBoundary";
import { PanelContent } from "./PanelContent";
import { PANELS, type PanelKind } from "./panels";

/** Shell of a pop-out window: compact header (name, linked asset, pin, dock) + the panel. */
export function PanelWindow({ kind }: { kind: PanelKind }) {
  const { t, tx, strategyName } = useT();
  const linked = useWindows((s) => s.linked);
  const result = useApp((s) => s.result);
  const config = useApp((s) => s.config);
  const running = useApp((s) => s.running);
  const [pinned, setPinnedState] = useState(false);
  const Icon = PANELS[kind].icon;

  useEffect(() => {
    void isPinned().then(setPinnedState);
  }, []);

  const togglePin = async () => {
    const next = !pinned;
    setPinnedState(next);
    try {
      setPinnedState(await setPinned(next));
    } catch {
      setPinnedState(!next);
    }
  };

  const symbol = result?.request.symbol ?? config.symbol;
  const strategy = result ? strategyName(result.strategy.id, result.strategy.name) : strategyName(config.strategy);
  const parentName = parentLabel === "main" ? t("windows.mainWindow") : t("windows.workspaceWindow");

  return (
    <div className="flex h-full flex-col">
      <header className="glass relative z-30 flex h-10 shrink-0 items-center gap-2 border-x-0 border-t-0 px-3">
        <Icon className="h-4 w-4 shrink-0 text-ink-3" />
        <span className="text-[13px] font-semibold text-ink">{tx(`windows.panels.${kind}`, kind)}</span>
        {linked && (
          <motion.div initial={{ opacity: 0, x: -4 }} animate={{ opacity: 1, x: 0 }} className="flex min-w-0 items-center gap-1.5">
            <span className="num text-xs font-medium text-ink-2">{symbol}</span>
            <Badge tone="accent">{strategy}</Badge>
          </motion.div>
        )}
        <AnimatePresence>
          {running && (
            <motion.span key="run" initial={{ opacity: 0 }} animate={{ opacity: 1 }} exit={{ opacity: 0 }} className="flex items-center text-ink-3">
              <Spinner className="h-3.5 w-3.5" />
            </motion.span>
          )}
        </AnimatePresence>
        <span className="ml-auto hidden truncate text-[11px] text-ink-3 sm:inline">
          {pinned && <span className="mr-2 text-accent">{t("windows.pinned")}</span>}
          {t("windows.linkedTo", { window: parentName })}
        </span>
        <div className="flex shrink-0 items-center gap-0.5">
          <IconButton label={pinned ? t("windows.unpin") : t("windows.pin")} onClick={() => void togglePin()} active={pinned} className={clsx(pinned && "text-accent")}>
            <motion.span key={pinned ? "on" : "off"} initial={{ rotate: pinned ? -30 : 0, scale: 0.8 }} animate={{ rotate: pinned ? 0 : 35, scale: 1 }} transition={{ type: "spring", stiffness: 520, damping: 28 }} className="flex">
              <Pin className="h-3.5 w-3.5" fill={pinned ? "currentColor" : "none"} />
            </motion.span>
          </IconButton>
          <IconButton label={t("windows.dockTooltip")} onClick={() => void dockPanelFromPopout()}>
            <Minimize2 className="h-3.5 w-3.5" />
          </IconButton>
        </div>
      </header>
      <main className="relative flex min-h-0 min-w-0 flex-1">
        {linked ? (
          <motion.div
            className="flex min-h-0 min-w-0 flex-1 flex-col"
            initial={{ opacity: 0, y: 6 }}
            animate={{ opacity: 1, y: 0 }}
            transition={{ duration: 0.22, ease: [0.22, 1, 0.36, 1] }}
          >
            <ErrorBoundary scope={`panel:${kind}`}>
              <PanelContent kind={kind} />
            </ErrorBoundary>
          </motion.div>
        ) : (
          <div className="flex flex-1 flex-col gap-2 p-3">
            <div className="text-[11px] text-ink-3">{t("windows.linking")}</div>
            <Skeleton className="h-[55%] w-full" />
            <Skeleton className="h-[25%] w-full" />
          </div>
        )}
      </main>
    </div>
  );
}
