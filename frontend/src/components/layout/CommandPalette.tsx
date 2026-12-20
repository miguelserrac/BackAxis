import clsx from "clsx";
import { Database, Download, GitCompareArrows, Grid3x3, LayoutDashboard, Moon, Play, Search, Settings } from "lucide-react";
import { useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { useExport } from "../../hooks/useExport";
import { useSymbolSearch } from "../../hooks/useSymbolSearch";
import { useApp } from "../../store/app";
import { symbolIcon } from "./SymbolPicker";

interface Item {
  id: string;
  group: "Symbols" | "Actions";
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
      { id: "run", group: "Actions", title: "Run backtest", icon: <Play className="h-3.5 w-3.5" />, hint: "Ctrl R", run: () => (close(), st.runBacktest()) },
      { id: "export", group: "Actions", title: "Export trade log (CSV)", icon: <Download className="h-3.5 w-3.5" />, hint: "Ctrl E", run: () => (close(), doExport("trades")) },
      { id: "export-eq", group: "Actions", title: "Export equity curve (CSV)", icon: <Download className="h-3.5 w-3.5" />, run: () => (close(), doExport("equity")) },
      { id: "v-bt", group: "Actions", title: "Go to Backtest", icon: <LayoutDashboard className="h-3.5 w-3.5" />, hint: "Ctrl 1", run: () => (close(), st.setView("backtest")) },
      { id: "v-cmp", group: "Actions", title: "Go to Compare", icon: <GitCompareArrows className="h-3.5 w-3.5" />, hint: "Ctrl 2", run: () => (close(), st.setView("compare")) },
      { id: "v-opt", group: "Actions", title: "Go to Optimize", icon: <Grid3x3 className="h-3.5 w-3.5" />, hint: "Ctrl 3", run: () => (close(), st.setView("optimize")) },
      { id: "v-data", group: "Actions", title: "Go to Data & History", icon: <Database className="h-3.5 w-3.5" />, hint: "Ctrl 4", run: () => (close(), st.setView("data")) },
      { id: "v-set", group: "Actions", title: "Open Settings", icon: <Settings className="h-3.5 w-3.5" />, hint: "Ctrl 5", run: () => (close(), st.setView("settings")) },
      { id: "theme", group: "Actions", title: "Toggle light / dark theme", icon: <Moon className="h-3.5 w-3.5" />, run: () => (close(), st.setTheme(st.theme === "light" ? "dark" : "light")) },
    ];
    const ql = q.trim().toLowerCase();
    const symbolItems: Item[] = hits.slice(0, 8).map((h) => ({
      id: `sym-${h.symbol}`,
      group: "Symbols",
      title: h.symbol,
      subtitle: h.name,
      icon: symbolIcon(h),
      hint: h.cached ? "cached" : h.type,
      run: () => {
        close();
        st.setConfig({ symbol: h.symbol });
      },
    }));
    if (ql && !hits.some((h) => h.symbol.toLowerCase() === ql)) {
      symbolItems.unshift({
        id: "sym-raw",
        group: "Symbols",
        title: q.trim().toUpperCase(),
        subtitle: "Use this ticker (Yahoo symbol or BASE/QUOTE crypto pair)",
        icon: <Search className="h-3.5 w-3.5" />,
        run: () => {
          close();
          st.setConfig({ symbol: q.trim().toUpperCase() });
        },
      });
    }
    const filteredActions = actions.filter((a) => !ql || a.title.toLowerCase().includes(ql));
    return [...symbolItems, ...filteredActions];
  }, [hits, q, setOpen, doExport]);

  useEffect(() => setActive(0), [items.length]);
  useEffect(() => {
    listRef.current?.querySelector(`[data-idx="${active}"]`)?.scrollIntoView({ block: "nearest" });
  }, [active]);

  if (!open) return null;

  let lastGroup = "";
  return (
    <div className="fixed inset-0 z-[90] flex items-start justify-center bg-black/20 pt-[12vh] backdrop-blur-[2px]" onMouseDown={() => setOpen(false)}>
      <div className="glass animate-pop w-[560px] overflow-hidden rounded-xl shadow-pop" onMouseDown={(e) => e.stopPropagation()}>
        <div className="flex items-center gap-2 border-b border-line px-3.5">
          <Search className="h-4 w-4 text-ink-3" />
          <input
            ref={inputRef}
            autoFocus
            value={q}
            onChange={(e) => setQ(e.target.value)}
            placeholder="Search tickers (AAPL, EURUSD=X, BTC/USDT…) or type a command"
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
          {loading && <span className="text-[11px] text-ink-3">searching…</span>}
          <kbd>Esc</kbd>
        </div>
        <div ref={listRef} className="max-h-[52vh] overflow-y-auto p-1.5">
          {items.map((it, i) => {
            const header = it.group !== lastGroup ? it.group : null;
            lastGroup = it.group;
            return (
              <div key={it.id}>
                {header && <div className="px-2 pt-2 pb-1 text-[10px] font-semibold tracking-wider text-ink-3 uppercase">{header}</div>}
                <button
                  data-idx={i}
                  onMouseEnter={() => setActive(i)}
                  onClick={() => it.run()}
                  className={clsx("flex w-full items-center gap-3 rounded-lg px-2.5 py-2 text-left", i === active ? "bg-accent-soft" : "")}
                >
                  <span className={clsx("flex h-7 w-7 items-center justify-center rounded-md border border-line bg-surface-solid", i === active ? "text-accent" : "text-ink-3")}>
                    {it.icon}
                  </span>
                  <span className="min-w-0 flex-1">
                    <span className={clsx("block text-[13px] font-medium text-ink", it.group === "Symbols" && "num")}>{it.title}</span>
                    {it.subtitle && <span className="block truncate text-[11px] text-ink-3">{it.subtitle}</span>}
                  </span>
                  {it.hint && <span className="text-[10.5px] text-ink-3">{it.hint}</span>}
                </button>
              </div>
            );
          })}
          {!items.length && <div className="p-6 text-center text-xs text-ink-3">No results</div>}
        </div>
      </div>
    </div>
  );
}
