import { BarChart3, ChevronDown, ChevronUp, Dices, Download, Eraser, FileSpreadsheet, ListOrdered, ScatterChart, Scale, ShieldCheck, Terminal } from "lucide-react";
import { AnimatePresence, motion } from "motion/react";
import { useRef } from "react";
import { useT } from "../../i18n";
import { useExport } from "../../hooks/useExport";
import { useApp } from "../../store/app";
import { useWindows } from "../../store/windows";
import { IconButton } from "../ui/Button";
import { Tabs } from "../ui/Misc";
import { DetachedPlaceholder } from "../windows/DetachedPlaceholder";
import { PopOutButton } from "../windows/PopOutButton";
import { ResultPanel } from "./ResultPanel";

export function BottomPanel() {
  const { t } = useT();
  const result = useApp((s) => s.result);
  const running = useApp((s) => s.running);
  const open = useApp((s) => s.bottomOpen);
  const height = useApp((s) => s.bottomHeight);
  const tab = useApp((s) => s.bottomTab);
  const setTab = useApp((s) => s.setBottomTab);
  const toggle = useApp((s) => s.toggleBottom);
  const setHeight = useApp((s) => s.setBottomHeight);
  const detached = useWindows((s) => s.detached);
  const clearConsole = useApp((s) => s.clearConsole);
  const doExport = useExport();
  const drag = useRef<{ y: number; h: number } | null>(null);

  // Every tab but the console can live in its own window.
  const detachedKind = tab === "log" ? null : tab;

  const startDrag = (e: React.PointerEvent) => {
    drag.current = { y: e.clientY, h: height };
    const move = (ev: PointerEvent) => drag.current && setHeight(drag.current.h + (drag.current.y - ev.clientY));
    const up = () => {
      drag.current = null;
      window.removeEventListener("pointermove", move);
      window.removeEventListener("pointerup", up);
      document.body.style.cursor = "";
    };
    document.body.style.cursor = "row-resize";
    window.addEventListener("pointermove", move);
    window.addEventListener("pointerup", up);
  };

  return (
    <motion.div
      className="panel relative flex shrink-0 flex-col"
      initial={false}
      animate={{ height: open ? height : 37 }}
      transition={drag.current ? { duration: 0 } : { type: "spring", stiffness: 420, damping: 42 }}
    >
      {open && <div onPointerDown={startDrag} className="absolute inset-x-0 -top-1.5 z-10 h-3 cursor-row-resize" title={t("bottom.resize")} />}
      <Tabs
        value={tab}
        onChange={(t) => setTab(t)}
        tabs={[
          { value: "trades", label: t("bottom.tradeLog"), icon: <ListOrdered className="h-3.5 w-3.5" />, count: result?.trades.length },
          { value: "metrics", label: t("bottom.metrics"), icon: <BarChart3 className="h-3.5 w-3.5" /> },
          { value: "tearsheet", label: t("dock.tearsheet"), icon: <FileSpreadsheet className="h-3.5 w-3.5" /> },
          { value: "mae", label: t("dock.mae"), icon: <ScatterChart className="h-3.5 w-3.5" /> },
          { value: "montecarlo", label: t("dock.montecarlo"), icon: <Dices className="h-3.5 w-3.5" /> },
          { value: "robustness", label: t("dock.robustness"), icon: <ShieldCheck className="h-3.5 w-3.5" /> },
          { value: "comparison", label: t("bottom.vsBH"), icon: <Scale className="h-3.5 w-3.5" /> },
          { value: "log", label: t("bottom.log"), icon: <Terminal className="h-3.5 w-3.5" /> },
        ]}
        right={
          <>
            {tab === "trades" && result && (
              <IconButton label={t("bottom.exportCsv")} onClick={() => doExport("trades")}>
                <Download className="h-3.5 w-3.5" />
              </IconButton>
            )}
            {detachedKind && open && <PopOutButton kind={detachedKind} />}
            {tab === "log" && (
              <IconButton label={t("bottom.clearLog")} onClick={clearConsole}>
                <Eraser className="h-3.5 w-3.5" />
              </IconButton>
            )}
            <IconButton label={open ? t("bottom.collapse") : t("bottom.expand")} onClick={toggle}>
              {open ? <ChevronDown className="h-4 w-4" /> : <ChevronUp className="h-4 w-4" />}
            </IconButton>
          </>
        }
      />
      {open && (
        <div className="min-h-0 flex-1 overflow-hidden">
          <AnimatePresence mode="wait" initial={false}>
            <motion.div
              key={`${tab}-${running ? "run" : result ? "res" : "empty"}`}
              initial={{ opacity: 0, y: 6 }}
              animate={{ opacity: 1, y: 0 }}
              exit={{ opacity: 0, y: -4 }}
              transition={{ duration: 0.18, ease: [0.22, 1, 0.36, 1] }}
              className="h-full"
            >
              {detachedKind && detached[detachedKind] ? (
                <DetachedPlaceholder kind={detachedKind} compact className="h-full" />
              ) : (
                <ResultPanel tab={tab} />
              )}
            </motion.div>
          </AnimatePresence>
        </div>
      )}
    </motion.div>
  );
}
