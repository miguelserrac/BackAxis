import clsx from "clsx";
import { Bitcoin, Database, LineChart, Search } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { useSymbolSearch } from "../../hooks/useSymbolSearch";
import { useT } from "../../i18n";
import type { SymbolHit } from "../../lib/types";

export function symbolIcon(hit: Pick<SymbolHit, "type" | "symbol">) {
  if (hit.type === "Cached") return <Database className="h-3.5 w-3.5" />;
  if (hit.type === "Crypto" || hit.symbol.includes("/")) return <Bitcoin className="h-3.5 w-3.5" />;
  return <LineChart className="h-3.5 w-3.5" />;
}

export function SymbolPicker({ value, onChange, className, compact }: { value: string; onChange: (s: string) => void; className?: string; compact?: boolean }) {
  const { t, symbolType } = useT();
  const [open, setOpen] = useState(false);
  const [query, setQuery] = useState("");
  const [active, setActive] = useState(0);
  const { hits, loading } = useSymbolSearch(query, open);
  const ref = useRef<HTMLDivElement>(null);
  const inputRef = useRef<HTMLInputElement>(null);

  useEffect(() => {
    const onDown = (e: MouseEvent) => {
      if (ref.current && !ref.current.contains(e.target as Node)) setOpen(false);
    };
    document.addEventListener("mousedown", onDown);
    return () => document.removeEventListener("mousedown", onDown);
  }, []);
  useEffect(() => setActive(0), [hits]);

  const choose = (sym: string) => {
    const s = sym.trim();
    if (s) onChange(s.toUpperCase().startsWith("CSV:") ? s : s.toUpperCase());
    setOpen(false);
    setQuery("");
    inputRef.current?.blur();
  };

  return (
    <div ref={ref} className={clsx("relative", className)}>
      <div
        className={clsx(
          "focus-ring flex h-8 items-center gap-1.5 rounded-[5px] border border-line bg-surface-solid px-2 transition-[border-color,box-shadow] duration-200 hover:border-line-strong",
          open && "border-accent shadow-[0_0_0_3px_var(--accent-ring)]",
        )}
      >
        <Search className="h-3.5 w-3.5 shrink-0 text-ink-3" />
        <input
          ref={inputRef}
          value={open ? query : value}
          placeholder={open ? value || t("symbols.placeholder") : t("symbols.short")}
          onFocus={() => {
            setOpen(true);
            setQuery("");
          }}
          onChange={(e) => setQuery(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === "ArrowDown") {
              e.preventDefault();
              setActive((a) => Math.min(a + 1, hits.length - 1));
            } else if (e.key === "ArrowUp") {
              e.preventDefault();
              setActive((a) => Math.max(a - 1, 0));
            } else if (e.key === "Enter") {
              e.preventDefault();
              const exact = hits.find((h) => h.symbol.toLowerCase() === query.trim().toLowerCase());
              choose(exact?.symbol ?? (hits[active] && query ? hits[active].symbol : query || value));
            } else if (e.key === "Escape") {
              setOpen(false);
              inputRef.current?.blur();
            }
          }}
          className={clsx("num w-full bg-transparent text-[13px] font-semibold text-ink outline-none placeholder:font-normal placeholder:text-ink-3", compact ? "min-w-16" : "min-w-24")}
          spellCheck={false}
        />
        {!compact && <kbd className="hidden shrink-0 whitespace-nowrap xl:inline">Ctrl K</kbd>}
      </div>
      {open && (
        <div className="glass animate-pop absolute top-9 left-0 z-50 max-h-80 w-80 overflow-auto rounded-[6px] p-1 shadow-pop">
          {query && !hits.some((h) => h.symbol.toLowerCase() === query.trim().toLowerCase()) && (
            <button
              onMouseDown={(e) => e.preventDefault()}
              onClick={() => choose(query)}
              className="flex w-full items-center gap-2 rounded-md px-2 py-1.5 text-left text-xs text-ink-2 hover:bg-surface-3"
            >
              {t("symbols.use")} <span className="num font-semibold text-ink">{query.toUpperCase()}</span>
              <span className="ml-auto text-[10px] text-ink-3">{t("symbols.hint")}</span>
            </button>
          )}
          {hits.map((h, i) => (
            <button
              key={h.symbol}
              onMouseDown={(e) => e.preventDefault()}
              onMouseEnter={() => setActive(i)}
              onClick={() => choose(h.symbol)}
              className={clsx(
                "flex w-full items-center gap-2.5 rounded-md px-2 py-1.5 text-left",
                i === active ? "bg-surface-3" : "hover:bg-surface-2",
              )}
            >
              <span className={clsx("flex h-6 w-6 items-center justify-center rounded-[4px] border border-line bg-surface-solid", i === active ? "text-ink" : "text-ink-3")}>
                {symbolIcon(h)}
              </span>
              <span className="min-w-0 flex-1">
                <span className="num block text-xs font-semibold text-ink">{h.symbol}</span>
                <span className="block truncate text-[11px] text-ink-3">{h.type === "Cached" ? t("symbols.cachedSeries") : h.name}</span>
              </span>
              <span className="text-[10px] text-ink-3">{h.cached ? `● ${t("symbols.cached")}` : symbolType(h.type)}</span>
            </button>
          ))}
          {!hits.length && (
            <div className="px-2 py-3 text-center text-xs text-ink-3">{loading ? t("symbols.searching") : t("symbols.noMatches")}</div>
          )}
        </div>
      )}
    </div>
  );
}
