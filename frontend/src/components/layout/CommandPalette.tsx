import clsx from "clsx";
import { AppWindow, Blocks, Database, Layers2, LogOut, Download, GitCompareArrows, Grid3x3, Keyboard, LayoutDashboard, ListChecks, Maximize2, Moon, NotebookPen, PieChart, Radar, Play, RefreshCw, Search, Settings } from "lucide-react";
import { AnimatePresence, motion } from "motion/react";
import { useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { useExport } from "../../hooks/useExport";
import { prettyCombo } from "../../hooks/useHotkeys";
import { useSymbolSearch } from "../../hooks/useSymbolSearch";
import { i18n, useT } from "../../i18n";
import { api } from "../../lib/api";
import type { Watchlist } from "../../lib/types";
import { bringAllWindowsToFront, focusPanel, newWorkspaceWindow, popOut, quitBackAxis } from "../../lib/windowActions";
import { multiWindow } from "../../lib/windowing";
import { usePrefs } from "../../store/prefs";
import { useSync } from "../../store/sync";
import { useWindows } from "../../store/windows";
import { PANEL_KINDS, PANELS } from "../windows/panels";
import { useApp } from "../../store/app";
import { symbolIcon } from "./SymbolPicker";

interface Item {
  id: string;
  group: "symbols" | "watchlists" | "actions" | "windows";
  title: string;
  subtitle?: string;
  icon: ReactNode;
  hint?: string;
  run: () => void;
}

export function CommandPalette() {
  const open = useApp((s) => s.paletteOpen);
  const setOpen = useApp((s) => s.setPalette);
  const [q, setQ] = useState("");
  const [active, setActive] = useState(0);
  const inputRef = useRef<HTMLInputElement>(null);
  const listRef = useRef<HTMLDivElement>(null);
  const { hits, loading } = useSymbolSearch(q, open);
  const doExport = useExport();
  const { t, tx, symbolType } = useT();
  const [watchlists, setWatchlists] = useState<Watchlist[]>([]);
  const watchVersion = useSync((s) => s.versions.watchlists);
  const newWindowCombo = usePrefs((s) => s.hotkeys.newWindow);
  const detached = useWindows((s) => s.detached);
  useEffect(() => {
    if (open) api.watchlists().then(setWatchlists).catch(() => setWatchlists([]));
  }, [open, watchVersion]);

  useEffect(() => {
    if (open) {
      setQ("");
      setActive(0);
      setTimeout(() => inputRef.current?.focus(), 10);
    }
  }, [open]);

  const items = useMemo<Item[]>(() => {
    const st = useApp.getState();
    const close = () => setOpen(false);
    const actions: Item[] = [
      { id: "run", group: "actions", title: t("palette.run"), icon: <Play className="h-3.5 w-3.5" />, hint: "Ctrl R", run: () => (close(), st.runBacktest()) },
      { id: "export", group: "actions", title: t("palette.exportTrades"), icon: <Download className="h-3.5 w-3.5" />, hint: "Ctrl E", run: () => (close(), doExport("trades")) },
      { id: "export-eq", group: "actions", title: t("palette.exportEquity"), icon: <Download className="h-3.5 w-3.5" />, run: () => (close(), doExport("equity")) },
      { id: "v-bt", group: "actions", title: t("palette.goBacktest"), icon: <LayoutDashboard className="h-3.5 w-3.5" />, hint: "Ctrl 1", run: () => (close(), st.setView("backtest")) },
      { id: "v-cmp", group: "actions", title: t("palette.goCompare"), icon: <GitCompareArrows className="h-3.5 w-3.5" />, hint: "Ctrl 2", run: () => (close(), st.setView("compare")) },
      { id: "v-opt", group: "actions", title: t("palette.goOptimize"), icon: <Grid3x3 className="h-3.5 w-3.5" />, hint: "Ctrl 3", run: () => (close(), st.setView("optimize")) },
      { id: "v-pf", group: "actions", title: t("palettePro.portfolio"), icon: <PieChart className="h-3.5 w-3.5" />, hint: "Ctrl 4", run: () => (close(), st.setView("portfolio")) },
      { id: "v-bld", group: "actions", title: t("palettePro.builder"), icon: <Blocks className="h-3.5 w-3.5" />, hint: "Ctrl 5", run: () => (close(), st.setView("builder")) },
      { id: "v-data", group: "actions", title: t("palette.goData"), icon: <Database className="h-3.5 w-3.5" />, hint: "Ctrl 6", run: () => (close(), st.setView("data")) },
      { id: "v-set", group: "actions", title: t("palette.goSettings"), icon: <Settings className="h-3.5 w-3.5" />, hint: "Ctrl 7", run: () => (close(), st.setView("settings")) },
      { id: "v-scan", group: "actions", title: t("navDaily.scanner"), icon: <Radar className="h-3.5 w-3.5" />, hint: "Ctrl 8", run: () => (close(), st.setView("scanner")) },
      { id: "v-paper", group: "actions", title: t("navDaily.paper"), icon: <NotebookPen className="h-3.5 w-3.5" />, hint: "Ctrl 9", run: () => (close(), st.setView("paper")) },
      { id: "fs", group: "actions", title: t("palettePro.fullscreen"), icon: <Maximize2 className="h-3.5 w-3.5" />, run: () => (close(), st.setView("backtest"), st.setFullscreenChart(true)) },
      { id: "keys", group: "actions", title: t("palettePro.shortcuts"), icon: <Keyboard className="h-3.5 w-3.5" />, hint: "?", run: () => (close(), st.setShortcutsOpen(true)) },
      { id: "theme", group: "actions", title: t("palette.toggleTheme"), icon: <Moon className="h-3.5 w-3.5" />, run: () => (close(), st.setTheme(st.theme === "light" ? "dark" : "light")) },
    ];
    const ql = q.trim().toLowerCase();
    const symbolItems: Item[] = hits.slice(0, 8).map((h) => ({
      id: `sym-${h.symbol}`,
      group: "symbols",
      title: h.symbol,
      subtitle: h.type === "Cached" ? t("symbols.cachedSeries") : h.name,
      icon: symbolIcon(h),
      hint: h.cached ? t("palette.cached") : symbolType(h.type),
      run: () => {
        close();
        st.setConfig({ symbol: h.symbol });
      },
    }));
    // Tickers never contain spaces: a multi-word query is a command search.
    const commandQuery = /\s/.test(q.trim());
    if (ql && !commandQuery && !hits.some((h) => h.symbol.toLowerCase() === ql)) {
      symbolItems.unshift({
        id: "sym-raw",
        group: "symbols",
        title: q.trim().toUpperCase(),
        subtitle: t("palette.useTicker"),
        icon: <Search className="h-3.5 w-3.5" />,
        run: () => {
          close();
          st.setConfig({ symbol: q.trim().toUpperCase() });
        },
      });
    }
    const watchItems: Item[] = [];
    for (const w of watchlists) {
      for (const sym of w.symbols) {
        if (ql && !sym.toLowerCase().includes(ql) && !w.name.toLowerCase().includes(ql)) continue;
        watchItems.push({ id: `wl-${w.id}-${sym}`, group: "watchlists", title: sym, subtitle: w.name, icon: <ListChecks className="h-3.5 w-3.5" />, run: () => (close(), st.setConfig({ symbol: sym })) });
      }
      if (!ql || w.name.toLowerCase().includes(ql)) {
        watchItems.push({
          id: `wl-r-${w.id}`,
          group: "watchlists",
          title: t("palettePro.refreshWatchlist", { name: w.name }),
          icon: <RefreshCw className="h-3.5 w-3.5" />,
          run: async () => {
            close();
            const res = await api.refreshWatchlist(w.id, st.config.timeframe);
            const ok = res.results.filter((r) => r.ok).length;
            st.toast({ kind: ok === res.results.length ? "success" : "error", title: i18n().t("journal.refreshed", { ok, n: res.results.length }), body: w.name });
          },
        });
      }
    }
    const windowItems: Item[] = multiWindow
      ? [
          { id: "w-new", group: "windows", title: t("windows.newWindow"), subtitle: t("windows.newWindowHint"), icon: <AppWindow className="h-3.5 w-3.5" />, hint: prettyCombo(newWindowCombo), run: () => (close(), void newWorkspaceWindow()) },
          { id: "w-front", group: "windows", title: t("windows.bringToFront"), icon: <Layers2 className="h-3.5 w-3.5" />, run: () => (close(), void bringAllWindowsToFront()) },
          ...PANEL_KINDS.map((kind): Item => {
            const Icon = PANELS[kind].icon;
            const name = tx(`windows.panels.${kind}`, kind);
            return detached[kind]
              ? { id: `w-focus-${kind}`, group: "windows", title: `${t("windows.focus")}: ${name}`, icon: <Icon className="h-3.5 w-3.5" />, run: () => (close(), void focusPanel(kind)) }
              : { id: `w-pop-${kind}`, group: "windows", title: t("windows.popOutPanel", { panel: name }), icon: <Icon className="h-3.5 w-3.5" />, run: () => (close(), void popOut(kind)) };
          }),
          { id: "w-quit", group: "windows", title: t("windows.quit"), subtitle: t("windows.quitHint"), icon: <LogOut className="h-3.5 w-3.5" />, run: () => (close(), void quitBackAxis()) },
        ]
      : [];
    const filteredActions = actions.filter((a) => !ql || a.title.toLowerCase().includes(ql));
    // Window entries also match the keywords "window"/"ventana" (e.g. typing "vent" lists them all).
    const keyword = ql.length >= 3 && ["window", "ventana"].some((k) => k.startsWith(ql));
    const filteredWindows = ql ? windowItems.filter((a) => keyword || a.title.toLowerCase().includes(ql)) : windowItems.slice(0, 2);
    const commands = [...filteredActions, ...filteredWindows];
    return commandQuery && commands.length ? [...commands, ...symbolItems, ...watchItems.slice(0, 24)] : [...symbolItems, ...watchItems.slice(0, 24), ...commands];
  }, [hits, q, setOpen, doExport, t, tx, symbolType, watchlists, detached, newWindowCombo]);

  useEffect(() => setActive(0), [items.length]);
  useEffect(() => {
    listRef.current?.querySelector(`[data-idx="${active}"]`)?.scrollIntoView({ block: "nearest" });
  }, [active]);

  let lastGroup = "";
  return (
    <AnimatePresence>
      {open && (
        <motion.div
          key="palette"
          initial={{ opacity: 0 }}
          animate={{ opacity: 1 }}
          exit={{ opacity: 0 }}
          transition={{ duration: 0.16 }}
          className="fixed inset-0 z-[90] flex items-start justify-center bg-black/25 pt-[12vh]"
          onMouseDown={() => setOpen(false)}
        >
          <motion.div
            initial={{ opacity: 0, y: -14, scale: 0.97 }}
            animate={{ opacity: 1, y: 0, scale: 1 }}
            exit={{ opacity: 0, y: -8, scale: 0.98, transition: { duration: 0.12 } }}
            transition={{ type: "spring", stiffness: 520, damping: 34 }}
            className="glass w-[560px] overflow-hidden rounded-[8px] shadow-pop"
            onMouseDown={(e) => e.stopPropagation()}
          >
            <div className="flex items-center gap-2 border-b border-line px-3.5">
              <Search className="h-4 w-4 text-ink-3" />
              <input
                ref={inputRef}
                autoFocus
                value={q}
                onChange={(e) => setQ(e.target.value)}
                placeholder={t("palette.placeholder")}
                className="h-12 flex-1 bg-transparent text-sm text-ink outline-none placeholder:text-ink-3"
                onKeyDown={(e) => {
                  if (e.key === "ArrowDown") {
                    e.preventDefault();
                    setActive((a) => Math.min(a + 1, items.length - 1));
                  } else if (e.key === "ArrowUp") {
                    e.preventDefault();
                    setActive((a) => Math.max(a - 1, 0));
                  } else if (e.key === "Enter") {
                    e.preventDefault();
                    items[active]?.run();
                  } else if (e.key === "Escape") {
                    setOpen(false);
                  }
                }}
              />
              {loading && <span className="text-[11px] text-ink-3">{t("palette.searching")}</span>}
              <kbd>Esc</kbd>
            </div>
            <div ref={listRef} className="max-h-[52vh] overflow-y-auto p-1.5">
              {items.map((it, i) => {
                const header = it.group !== lastGroup ? it.group : null;
                lastGroup = it.group;
                return (
                  <motion.div key={it.id} initial={{ opacity: 0, y: 3 }} animate={{ opacity: 1, y: 0 }} transition={{ delay: Math.min(i, 12) * 0.015, duration: 0.18 }}>
                    {header && <div className="eyebrow px-2 pt-2 pb-1 font-semibold">{header === "watchlists" ? t("palettePro.watchlists") : header === "windows" ? t("windows.group") : t(`palette.${header}`)}</div>}
                    <button
                      data-idx={i}
                      onMouseEnter={() => setActive(i)}
                      onClick={() => it.run()}
                      className="relative flex w-full items-center gap-3 rounded-[5px] px-2.5 py-2 text-left"
                    >
                      {i === active && <motion.span layoutId="palette-active" transition={{ type: "spring", stiffness: 600, damping: 42 }} className="absolute inset-0 rounded-[5px] bg-surface-3" />}
                      <span className={clsx("relative flex h-7 w-7 items-center justify-center rounded-[4px] border border-line bg-surface-solid", i === active ? "text-ink" : "text-ink-3")}>
                        {it.icon}
                      </span>
                      <span className="relative min-w-0 flex-1">
                        <span className={clsx("block text-[13px] font-medium text-ink", it.group !== "actions" && "num")}>{it.title}</span>
                        {it.subtitle && <span className="block truncate text-[11px] text-ink-3">{it.subtitle}</span>}
                      </span>
                      {it.hint && <span className="relative text-[10.5px] text-ink-3">{it.hint}</span>}
                    </button>
                  </motion.div>
                );
              })}
              {!items.length && <div className="p-6 text-center text-xs text-ink-3">{t("palette.noResults")}</div>}
            </div>
          </motion.div>
        </motion.div>
      )}
    </AnimatePresence>
  );
}
