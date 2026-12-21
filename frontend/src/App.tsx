import { AnimatePresence, motion, MotionConfig } from "motion/react";
import { useEffect } from "react";
import { CommandPalette } from "./components/layout/CommandPalette";
import { EngineBanner } from "./components/layout/EngineBanner";
import { Onboarding } from "./components/layout/Onboarding";
import { NavRail } from "./components/layout/NavRail";
import { Ribbon } from "./components/layout/Ribbon";
import { SaveSnapshotDialog } from "./components/layout/SaveSnapshotDialog";
import { ShortcutsDialog } from "./components/layout/ShortcutsDialog";
import { SidePanel } from "./components/layout/SidePanel";
import { StatusBar } from "./components/layout/StatusBar";
import { Toaster } from "./components/layout/Toaster";
import { UpdateBanner } from "./components/layout/UpdateBanner";
import { ErrorBoundary } from "./components/ui/ErrorBoundary";
import { DetachedPlaceholder } from "./components/windows/DetachedPlaceholder";
import { PanelWindow } from "./components/windows/PanelWindow";
import { isPanelKind, panelForView } from "./components/windows/panels";
import { useBootstrap } from "./hooks/useBootstrap";
import { useExport } from "./hooks/useExport";
import { useHotkeys } from "./hooks/useHotkeys";
import { i18n, useI18n } from "./i18n";
import { api } from "./lib/api";
import { applyAccent, useAppearance } from "./lib/appearance";
import { setFormatContext } from "./lib/format";
import { isTauri } from "./lib/tauri";
import { newWorkspaceWindow, panelTitle, workspaceTitle } from "./lib/windowActions";
import { panelParam, setWindowTitle, windowMode } from "./lib/windowing";
import { useApp, type View } from "./store/app";
import { usePrefs } from "./store/prefs";
import { useUpdater } from "./store/updater";
import { runPortfolio } from "./store/portfolio";
import { useWindows } from "./store/windows";
import { BacktestView } from "./views/BacktestView";
import { BuilderView } from "./views/BuilderView";
import { CompareView } from "./views/CompareView";
import { DataView } from "./views/DataView";
import { OptimizeView } from "./views/OptimizeView";
import { PaperView } from "./views/PaperView";
import { PortfolioView } from "./views/PortfolioView";
import { ScannerView } from "./views/ScannerView";
import { SettingsView } from "./views/SettingsView";

// Ctrl+1…9 follow this order (Scanner and Paper Trading were added as 8 and 9).
const VIEWS: View[] = ["backtest", "compare", "optimize", "portfolio", "builder", "data", "settings", "scanner", "paper"];

const VIEW_COMPONENTS: Record<View, () => React.ReactNode> = {
  backtest: BacktestView,
  compare: CompareView,
  optimize: OptimizeView,
  portfolio: PortfolioView,
  builder: BuilderView,
  data: DataView,
  settings: SettingsView,
  scanner: ScannerView,
  paper: PaperView,
};

const CURRENCY_SYMBOLS: Record<string, string> = { USD: "$", EUR: "€", GBP: "£" };

/** Keeps theme (incl. "system"), accent CSS variables, density and number formats in sync. */
function useAppearanceSync() {
  const themeMode = useApp((s) => s.themeMode);
  const theme = useApp((s) => s.theme);
  const profile = useApp((s) => s.profile);
  const accent = useAppearance((s) => s.accent);
  const custom = useAppearance((s) => s.custom);
  const density = usePrefs((s) => s.density);
  const currency = usePrefs((s) => s.currency);
  const dateFormat = usePrefs((s) => s.dateFormat);
  const decimals = usePrefs((s) => s.decimals);

  useEffect(() => {
    if (themeMode !== "system") {
      if (theme !== themeMode) useApp.getState().setTheme(themeMode);
      return;
    }
    const mq = window.matchMedia("(prefers-color-scheme: dark)");
    const apply = () => {
      const next = mq.matches ? "dark" : "light";
      document.documentElement.dataset.theme = next;
      useApp.setState({ theme: next });
    };
    apply();
    mq.addEventListener("change", apply);
    return () => mq.removeEventListener("change", apply);
  }, [themeMode, theme]);

  useEffect(() => applyAccent(accent, custom, theme), [accent, custom, theme]);

  useEffect(() => {
    const factor = density === "compact" ? 0.92 : density === "spacious" ? 1.08 : 1;
    if (isTauri()) {
      import("@tauri-apps/api/webview")
        .then(({ getCurrentWebview }) => getCurrentWebview().setZoom(factor))
        .catch(() => undefined);
    } else {
      (document.documentElement.style as CSSStyleDeclaration & { zoom: string }).zoom = String(factor);
    }
  }, [density]);

  useEffect(() => {
    setFormatContext({
      currencySymbol: currency === "auto" ? (profile?.currency_symbol ?? "$") : CURRENCY_SYMBOLS[currency],
      dateFormat,
      decimals,
    });
  }, [currency, dateFormat, decimals, profile]);
}

/** When enabled, adapts costs and annualization to the detected asset class on symbol change. */
function useAutoAsset() {
  const symbol = useApp((s) => s.config.symbol);
  const auto = useApp((s) => s.config.autoAsset);
  const engine = useApp((s) => s.engine);
  useEffect(() => {
    if (engine !== "online" || !symbol.trim()) return;
    let cancelled = false;
    api
      .assetProfile(symbol)
      .then((p) => {
        if (cancelled) return;
        const st = useApp.getState();
        const prev = st.profile;
        st.setProfile(p);
        if (!auto || (prev && prev.symbol === p.symbol)) return;
        const c = st.config;
        const patch = {
          commissionPct: p.commission_taker,
          makerEnabled: p.commission_maker !== p.commission_taker,
          commissionMakerPct: p.commission_maker,
          spreadPct: p.spread,
          slippagePct: p.slippage,
          borrowRatePct: c.direction !== "long" ? p.borrow_rate : c.borrowRatePct,
          annualization: "auto" as const,
        };
        const changed = (Object.keys(patch) as (keyof typeof patch)[]).some((k) => c[k] !== patch[k]);
        if (!changed) return;
        useApp.setState({ config: { ...c, ...patch } });
        const tr = i18n();
        const msg = tr.t("prefs.autoAdjusted", {
          cls: tr.tx(`assetClass.${p.asset_class}`, p.asset_class),
          taker: tr.locale === "es-ES" ? String(p.commission_taker).replace(".", ",") : p.commission_taker,
          spread: tr.locale === "es-ES" ? String(p.spread).replace(".", ",") : p.spread,
          slip: tr.locale === "es-ES" ? String(p.slippage).replace(".", ",") : p.slippage,
        });
        st.log("engine", msg, "info");
      })
      .catch(() => undefined);
    return () => {
      cancelled = true;
    };
  }, [symbol, auto, engine]);
}

/** Keeps the native window title in step with the workspace (or pop-out) content. */
function useWindowTitle() {
  const view = useApp((s) => s.view);
  const symbol = useApp((s) => s.result?.request.symbol ?? s.config.symbol);
  const tf = useApp((s) => s.config.timeframe);
  const lang = useI18n((s) => s.lang);
  useEffect(() => {
    void setWindowTitle(windowMode === "panel" && isPanelKind(panelParam) ? panelTitle(panelParam) : workspaceTitle());
  }, [view, symbol, tf, lang]);
}

/** A pop-out window: one panel, linked to its parent workspace. */
function PanelApp() {
  useBootstrap();
  useAppearanceSync();
  useWindowTitle();
  const lang = useI18n((s) => s.lang);
  const hotkeys = usePrefs((s) => s.hotkeys);
  useEffect(() => {
    document.documentElement.lang = lang;
  }, [lang]);
  const st = () => useApp.getState();
  const runCurrent = () => (panelParam === "portfolio" ? void runPortfolio() : void st().runBacktest());
  useHotkeys({
    [hotkeys.run]: runCurrent,
    [hotkeys.newWindow]: () => void newWorkspaceWindow(),
    f5: runCurrent,
  });
  if (!isPanelKind(panelParam)) return null;
  return (
    <MotionConfig reducedMotion="user">
      <div className="flex h-full flex-col">
        <EngineBanner />
        <div className="flex min-h-0 flex-1 flex-col *:min-h-0 *:flex-1">
          <PanelWindow kind={panelParam} />
        </div>
      </div>
      <Toaster />
    </MotionConfig>
  );
}

export default function App() {
  return windowMode === "panel" ? <PanelApp /> : <WorkspaceApp />;
}

function WorkspaceApp() {
  useBootstrap();
  useAppearanceSync();
  useAutoAsset();
  const view = useApp((s) => s.view);
  const sideOpen = useApp((s) => s.sideOpen);
  const lang = useI18n((s) => s.lang);
  const hotkeys = usePrefs((s) => s.hotkeys);
  const fmtKey = usePrefs((s) => `${s.currency}|${s.dateFormat}|${s.decimals}`);
  const doExport = useExport();
  const viewPanel = panelForView(view);
  const viewDetached = useWindows((s) => (viewPanel ? !!s.detached[viewPanel] : false));
  useWindowTitle();

  useEffect(() => {
    document.documentElement.lang = lang;
  }, [lang]);

  useEffect(() => {
    const { autoCheck, check } = useUpdater.getState();
    // Only the main window checks, so several workspaces never prompt twice.
    if (autoCheck && isTauri() && windowMode === "main") {
      const id = setTimeout(() => check({ silent: true }), 4000);
      return () => clearTimeout(id);
    }
  }, []);

  const st = () => useApp.getState();
  // The run shortcut follows the visible view: in Portfolio it runs the basket.
  const runCurrent = () => (st().view === "portfolio" ? void runPortfolio() : void st().runBacktest());
  useHotkeys({
    [hotkeys.run]: runCurrent,
    [hotkeys.palette]: () => st().setPalette(!st().paletteOpen),
    [hotkeys.export]: () => doExport("trades"),
    [hotkeys.save]: () => st().setSaveDialogOpen(true),
    [hotkeys.toggleSide]: () => st().toggleSide(),
    [hotkeys.toggleBottom]: () => st().toggleBottom(),
    [hotkeys.fullscreen]: () => st().setFullscreenChart(!st().fullscreenChart),
    [hotkeys.shortcuts]: () => st().setShortcutsOpen(true),
    [hotkeys.newWindow]: () => void newWorkspaceWindow(),
    escape: () => st().fullscreenChart && st().setFullscreenChart(false),
    f5: runCurrent,
    ...Object.fromEntries(VIEWS.map((v, i) => [`mod+${i + 1}`, () => st().setView(v)])),
  });

  const showSide = sideOpen && (view === "backtest" || view === "optimize");
  const ViewComponent = VIEW_COMPONENTS[view];

  return (
    <MotionConfig reducedMotion="user">
      <div className="flex h-full flex-col">
        <Ribbon />
        <EngineBanner />
        <UpdateBanner />
        <div className="flex min-h-0 flex-1">
          <NavRail />
          <AnimatePresence initial={false}>{showSide && <SidePanel key="side" />}</AnimatePresence>
          <main className="relative flex min-h-0 min-w-0 flex-1">
            <AnimatePresence mode="wait" initial={false}>
              <motion.div
                key={`${view}|${fmtKey}|${viewDetached ? "d" : "a"}`}
                className="flex min-h-0 min-w-0 flex-1"
                initial={{ opacity: 0, y: 8 }}
                animate={{ opacity: 1, y: 0 }}
                exit={{ opacity: 0, y: -4 }}
                transition={{ duration: 0.2, ease: [0.22, 1, 0.36, 1] }}
              >
                {viewDetached && viewPanel ? (
                  <DetachedPlaceholder kind={viewPanel} className="m-2.5 flex-1" />
                ) : (
                  <ErrorBoundary scope={`view:${view}`} resetKey={view}>
                    <ViewComponent />
                  </ErrorBoundary>
                )}
              </motion.div>
            </AnimatePresence>
          </main>
        </div>
        <StatusBar />
        <CommandPalette />
        <ShortcutsDialog />
        <SaveSnapshotDialog />
        <Onboarding />
        <Toaster />
      </div>
    </MotionConfig>
  );
}
