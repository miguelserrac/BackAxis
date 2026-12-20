import { BacktestView } from "./views/BacktestView";
import { CommandPalette } from "./components/layout/CommandPalette";
import { CompareView } from "./views/CompareView";
import { DataView } from "./views/DataView";
import { NavRail } from "./components/layout/NavRail";
import { OptimizeView } from "./views/OptimizeView";
import { Ribbon } from "./components/layout/Ribbon";
import { SettingsView } from "./views/SettingsView";
import { SidePanel } from "./components/layout/SidePanel";
import { StatusBar } from "./components/layout/StatusBar";
import { Toaster } from "./components/layout/Toaster";
import { useBootstrap } from "./hooks/useBootstrap";
import { useExport } from "./hooks/useExport";
import { useHotkeys } from "./hooks/useHotkeys";
import { saveCurrent } from "./store/actions";
import { useApp, type View } from "./store/app";

const VIEWS: View[] = ["backtest", "compare", "optimize", "data", "settings"];

export default function App() {
  useBootstrap();
  const view = useApp((s) => s.view);
  const sideOpen = useApp((s) => s.sideOpen);
  const doExport = useExport();

  useHotkeys({
    "mod+r": () => useApp.getState().runBacktest(),
    "mod+k": () => useApp.getState().setPalette(!useApp.getState().paletteOpen),
    "mod+e": () => doExport("trades"),
    "mod+s": () => saveCurrent(),
    "mod+b": () => useApp.getState().toggleSide(),
    "mod+j": () => useApp.getState().toggleBottom(),
    "f5": () => useApp.getState().runBacktest(),
    ...Object.fromEntries(VIEWS.map((v, i) => [`mod+${i + 1}`, () => useApp.getState().setView(v)])),
  });

  const showSide = sideOpen && (view === "backtest" || view === "optimize");

  return (
    <div className="flex h-full flex-col">
      <Ribbon />
      <div className="flex min-h-0 flex-1">
        <NavRail />
        {showSide && <SidePanel />}
        <main className="flex min-h-0 min-w-0 flex-1">
          {view === "backtest" && <BacktestView />}
          {view === "compare" && <CompareView />}
          {view === "optimize" && <OptimizeView />}
          {view === "data" && <DataView />}
          {view === "settings" && <SettingsView />}
        </main>
      </div>
      <StatusBar />
      <CommandPalette />
      <Toaster />
    </div>
  );
}
