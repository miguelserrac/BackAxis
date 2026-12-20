import { AnimatePresence, motion, MotionConfig } from "motion/react";
import { useEffect } from "react";
import { CommandPalette } from "./components/layout/CommandPalette";
import { NavRail } from "./components/layout/NavRail";
import { Ribbon } from "./components/layout/Ribbon";
import { SidePanel } from "./components/layout/SidePanel";
import { StatusBar } from "./components/layout/StatusBar";
import { Toaster } from "./components/layout/Toaster";
import { useBootstrap } from "./hooks/useBootstrap";
import { useExport } from "./hooks/useExport";
import { useHotkeys } from "./hooks/useHotkeys";
import { useI18n } from "./i18n";
import { applyAccent, useAppearance } from "./lib/appearance";
import { saveCurrent } from "./store/actions";
import { useApp, type View } from "./store/app";
import { BacktestView } from "./views/BacktestView";
import { CompareView } from "./views/CompareView";
import { DataView } from "./views/DataView";
import { OptimizeView } from "./views/OptimizeView";
import { SettingsView } from "./views/SettingsView";

const VIEWS: View[] = ["backtest", "compare", "optimize", "data", "settings"];

const VIEW_COMPONENTS: Record<View, () => React.ReactNode> = {
  backtest: BacktestView,
  compare: CompareView,
  optimize: OptimizeView,
  data: DataView,
  settings: SettingsView,
};

/** Keeps the accent CSS variables in sync with the chosen accent and theme. */
function useAccent() {
  const theme = useApp((s) => s.theme);
  const accent = useAppearance((s) => s.accent);
  const custom = useAppearance((s) => s.custom);
  useEffect(() => applyAccent(accent, custom, theme), [accent, custom, theme]);
}

export default function App() {
  useBootstrap();
  useAccent();
  const view = useApp((s) => s.view);
  const sideOpen = useApp((s) => s.sideOpen);
  const lang = useI18n((s) => s.lang);
  const doExport = useExport();

  useEffect(() => {
    document.documentElement.lang = lang;
  }, [lang]);

  useHotkeys({
    "mod+r": () => useApp.getState().runBacktest(),
    "mod+k": () => useApp.getState().setPalette(!useApp.getState().paletteOpen),
    "mod+e": () => doExport("trades"),
    "mod+s": () => saveCurrent(),
    "mod+b": () => useApp.getState().toggleSide(),
    "mod+j": () => useApp.getState().toggleBottom(),
    f5: () => useApp.getState().runBacktest(),
    ...Object.fromEntries(VIEWS.map((v, i) => [`mod+${i + 1}`, () => useApp.getState().setView(v)])),
  });

  const showSide = sideOpen && (view === "backtest" || view === "optimize");
  const ViewComponent = VIEW_COMPONENTS[view];

  return (
    <MotionConfig reducedMotion="user">
      <div className="flex h-full flex-col">
        <Ribbon />
        <div className="flex min-h-0 flex-1">
          <NavRail />
          <AnimatePresence initial={false}>{showSide && <SidePanel key="side" />}</AnimatePresence>
          <main className="relative flex min-h-0 min-w-0 flex-1">
            <AnimatePresence mode="wait" initial={false}>
              <motion.div
                key={view}
                className="flex min-h-0 min-w-0 flex-1"
                initial={{ opacity: 0, y: 8 }}
                animate={{ opacity: 1, y: 0 }}
                exit={{ opacity: 0, y: -4 }}
                transition={{ duration: 0.2, ease: [0.22, 1, 0.36, 1] }}
              >
                <ViewComponent />
              </motion.div>
            </AnimatePresence>
          </main>
        </div>
        <StatusBar />
        <CommandPalette />
        <Toaster />
      </div>
    </MotionConfig>
  );
}
