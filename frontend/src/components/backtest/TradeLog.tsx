import { useVirtualizer } from "@tanstack/react-virtual";
import clsx from "clsx";
import { motion } from "motion/react";
import { ArrowDown, ArrowUp } from "lucide-react";
import { memo, useEffect, useMemo, useRef, useState } from "react";
import { useT, type TKey } from "../../i18n";
import { fmt } from "../../lib/format";
import type { Trade } from "../../lib/types";
import { Badge } from "../ui/Misc";

type SortKey = "id" | "entry_time" | "exit_time" | "entry_price" | "exit_price" | "commission" | "pnl" | "return_pct" | "bars_held";
type Filter = "all" | "wins" | "losses";

const COLS: { key: SortKey | "exit_reason" | "shares"; label: TKey; w: string; align?: "right" }[] = [
  { key: "id", label: "trades.cols.id", w: "w-11", align: "right" },
  { key: "entry_time", label: "trades.cols.entry", w: "w-[132px]" },
  { key: "entry_price", label: "trades.cols.entryPrice", w: "w-24", align: "right" },
  { key: "exit_time", label: "trades.cols.exit", w: "w-[132px]" },
  { key: "exit_price", label: "trades.cols.exitPrice", w: "w-24", align: "right" },
  { key: "shares", label: "trades.cols.size", w: "w-24", align: "right" },
  { key: "commission", label: "trades.cols.commission", w: "w-24", align: "right" },
  { key: "pnl", label: "trades.cols.pnl", w: "w-28", align: "right" },
  { key: "return_pct", label: "trades.cols.ret", w: "w-20", align: "right" },
  { key: "bars_held", label: "trades.cols.bars", w: "w-14", align: "right" },
  { key: "exit_reason", label: "trades.cols.reason", w: "w-28 grow" },
];

const ROW_H = 28;

function TradeLogImpl({ trades, intraday, onSelect, selected }: { trades: Trade[]; intraday: boolean; onSelect: (t: Trade) => void; selected: number | null }) {
  const { t: tr, reason } = useT();
  // Rows cascade in only right after a new result arrives (not while scrolling).
  const [fresh, setFresh] = useState(true);
  useEffect(() => {
    setFresh(true);
    const id = setTimeout(() => setFresh(false), 900);
    return () => clearTimeout(id);
  }, [trades]);
  const [sort, setSort] = useState<{ key: SortKey; dir: 1 | -1 }>({ key: "id", dir: 1 });
  const [filter, setFilter] = useState<Filter>("all");
  const parentRef = useRef<HTMLDivElement>(null);

  const rows = useMemo(() => {
    const f = filter === "wins" ? trades.filter((t) => t.pnl > 0) : filter === "losses" ? trades.filter((t) => t.pnl <= 0) : trades;
    return [...f].sort((a, b) => (a[sort.key] - b[sort.key]) * sort.dir);
  }, [trades, sort, filter]);

  const v = useVirtualizer({ count: rows.length, getScrollElement: () => parentRef.current, estimateSize: () => ROW_H, overscan: 12 });

  const totals = useMemo(() => {
    const pnl = rows.reduce((s, t) => s + t.pnl, 0);
    const comm = rows.reduce((s, t) => s + t.commission, 0);
    return { pnl, comm };
  }, [rows]);

  return (
    <div className="flex h-full min-h-0 flex-col">
      <div className="flex h-8 shrink-0 items-center gap-1 border-b border-line px-2 text-[11px]">
        {(["all", "wins", "losses"] as Filter[]).map((f) => (
          <button
            key={f}
            onClick={() => setFilter(f)}
            className={clsx("relative h-6 rounded-[4px] px-2 font-medium transition-colors", filter === f ? "text-ink" : "text-ink-3 hover:text-ink")}
          >
            {filter === f && <motion.span layoutId="trade-filter" transition={{ type: "spring", stiffness: 520, damping: 40 }} className="absolute inset-0 rounded-[4px] bg-surface-3" />}
            <span className="relative">{tr(`trades.${f}`)}</span>
          </button>
        ))}
        <span className="ml-auto flex items-center gap-4 pr-2 text-ink-3">
          <span>
            {tr("trades.count", { n: rows.length })}
            {rows.length > 200 && ` · ${tr("trades.virtualized")}`}
          </span>
          <span>
            {tr("trades.commission")} <span className="num text-ink-2">{fmt.money(totals.comm)}</span>
          </span>
          <span>
            {tr("trades.netPnl")} <span className={clsx("num font-semibold", totals.pnl >= 0 ? "text-pos" : "text-neg")}>{fmt.money(totals.pnl)}</span>
          </span>
        </span>
      </div>
      <div ref={parentRef} className="min-h-0 flex-1 overflow-auto" data-selectable>
        <div className="sticky top-0 z-10 flex h-7 min-w-[1000px] items-center border-b border-line bg-surface-2 px-2 text-[10.5px] font-semibold tracking-wide text-ink-3 uppercase">
          {COLS.map((c) => {
            const sortable = c.key !== "exit_reason" && c.key !== "shares";
            return (
              <button
                key={c.key}
                disabled={!sortable}
                onClick={() => sortable && setSort((s) => ({ key: c.key as SortKey, dir: s.key === c.key ? ((-s.dir) as 1 | -1) : -1 }))}
                className={clsx("flex shrink-0 items-center gap-0.5 px-2", c.w, c.align === "right" && "justify-end", sortable && "hover:text-ink")}
              >
                {tr(c.label)}
                {sort.key === c.key && (sort.dir === 1 ? <ArrowUp className="h-3 w-3" /> : <ArrowDown className="h-3 w-3" />)}
              </button>
            );
          })}
        </div>
        {rows.length === 0 ? (
          <div className="p-6 text-center text-xs text-ink-3">{tr("trades.none")}</div>
        ) : (
          <div className="min-w-[1000px]" style={{ height: v.getTotalSize(), position: "relative" }}>
            {v.getVirtualItems().map((vi) => {
              const t = rows[vi.index];
              const win = t.pnl > 0;
              return (
                <div
                  key={t.id}
                  onClick={() => onSelect(t)}
                  className={clsx(
                    "num absolute inset-x-0 flex cursor-pointer items-center border-b border-line/60 px-2 text-[11.5px] transition-colors",
                    selected === t.id ? "bg-accent-soft" : vi.index % 2 ? "bg-surface-2/50 hover:bg-surface-3" : "hover:bg-surface-3",
                  )}
                  style={{ height: ROW_H, transform: `translateY(${vi.start}px)` }}
                >
                  {selected === t.id && <span className="absolute inset-y-0 left-0 w-[2px] bg-accent" />}
                  <span className={clsx("flex h-full w-full items-center", fresh && vi.index < 24 && "row-in")} style={fresh ? { animationDelay: `${120 + vi.index * 22}ms` } : undefined}>
                  <span className="w-11 shrink-0 px-2 text-right text-ink-3">{t.id}</span>
                  <span className="w-[132px] shrink-0 px-2 text-ink-2">{fmt.date(t.entry_time, intraday)}</span>
                  <span className="w-24 shrink-0 px-2 text-right text-ink">{fmt.price(t.entry_price)}</span>
                  <span className="w-[132px] shrink-0 px-2 text-ink-2">{fmt.date(t.exit_time, intraday)}</span>
                  <span className="w-24 shrink-0 px-2 text-right text-ink">{fmt.price(t.exit_price)}</span>
                  <span className="w-24 shrink-0 px-2 text-right text-ink-2">{fmt.num(t.shares, t.shares < 10 ? 4 : 2)}</span>
                  <span className="w-24 shrink-0 px-2 text-right text-ink-3">{fmt.money(t.commission)}</span>
                  <span className={clsx("w-28 shrink-0 px-2 text-right font-medium", win ? "text-pos" : "text-neg")}>{fmt.money(t.pnl)}</span>
                  <span className={clsx("w-20 shrink-0 px-2 text-right", win ? "text-pos" : "text-neg")}>{fmt.pct(t.return_pct)}</span>
                  <span className="w-14 shrink-0 px-2 text-right text-ink-3">{t.bars_held}</span>
                  <span className="w-28 grow px-2 font-sans whitespace-nowrap">
                    <Badge tone={t.exit_reason === "Stop-Loss" ? "neg" : t.exit_reason === "Take-Profit" ? "pos" : "neutral"}>
                      {reason(t.exit_reason)}
                    </Badge>
                  </span>
                  </span>
                </div>
              );
            })}
          </div>
        )}
      </div>
    </div>
  );
}

export const TradeLog = memo(TradeLogImpl);
