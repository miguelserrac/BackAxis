import { useVirtualizer } from "@tanstack/react-virtual";
import clsx from "clsx";
import { ArrowDown, ArrowUp, Check, Columns3 } from "lucide-react";
import { motion } from "motion/react";
import { memo, useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { useT } from "../../i18n";
import { fmt } from "../../lib/format";
import type { Trade } from "../../lib/types";
import { TRADE_COLUMNS, usePrefs, type TradeColumn } from "../../store/prefs";
import { Select } from "../ui/Field";
import { Badge } from "../ui/Misc";
import { MenuItem, Popover } from "../ui/Overlay";

type Outcome = "all" | "wins" | "losses";
type Side = "all" | "long" | "short";

interface ColDef {
  label: string;
  w: string;
  align?: "right";
  sort?: (t: Trade) => number;
  render: (t: Trade) => ReactNode;
}

const ROW_H = 28;

function TradeLogImpl({ trades, intraday, onSelect, selected }: { trades: Trade[]; intraday: boolean; onSelect: (t: Trade) => void; selected: number | null }) {
  const { t, tx, reason } = useT();
  const visible = usePrefs((s) => s.tradeColumns);
  const setPrefs = usePrefs((s) => s.set);
  const [fresh, setFresh] = useState(true);
  useEffect(() => {
    setFresh(true);
    const id = setTimeout(() => setFresh(false), 900);
    return () => clearTimeout(id);
  }, [trades]);
  const [sort, setSort] = useState<{ key: TradeColumn; dir: 1 | -1 }>({ key: "id", dir: 1 });
  const [outcome, setOutcome] = useState<Outcome>("all");
  const [side, setSide] = useState<Side>("all");
  const [why, setWhy] = useState("all");
  const parentRef = useRef<HTMLDivElement>(null);

  const reasonLabel = (r: string) => (r in { Signal: 1, "Stop-Loss": 1, "Take-Profit": 1, "End of data": 1 } ? reason(r) : tx(`tradesPro.reasons.${r}`, r));

  const COLS: Record<TradeColumn, ColDef> = {
    id: { label: t("trades.cols.id"), w: "w-11", align: "right", sort: (x) => x.id, render: (x) => <span className="text-ink-3">{x.id}</span> },
    side: {
      label: t("tradesPro.side"),
      w: "w-14",
      sort: (x) => x.direction,
      render: (x) => <span className={clsx("font-sans text-[10.5px] font-medium", x.direction === -1 ? "text-warn" : "text-ink-2")}>{x.direction === -1 ? t("tradesPro.short") : t("tradesPro.long")}</span>,
    },
    entry: { label: t("trades.cols.entry"), w: "w-[132px]", sort: (x) => x.entry_time, render: (x) => <span className="text-ink-2">{fmt.date(x.entry_time, intraday)}</span> },
    entryPrice: { label: t("trades.cols.entryPrice"), w: "w-24", align: "right", sort: (x) => x.entry_price, render: (x) => <span className="text-ink">{fmt.price(x.entry_price)}</span> },
    exit: { label: t("trades.cols.exit"), w: "w-[132px]", sort: (x) => x.exit_time, render: (x) => <span className="text-ink-2">{fmt.date(x.exit_time, intraday)}</span> },
    exitPrice: { label: t("trades.cols.exitPrice"), w: "w-24", align: "right", sort: (x) => x.exit_price, render: (x) => <span className="text-ink">{fmt.price(x.exit_price)}</span> },
    size: { label: t("trades.cols.size"), w: "w-24", align: "right", sort: (x) => x.shares, render: (x) => <span className="text-ink-2">{fmt.num(x.shares, x.shares < 10 ? 4 : 2)}</span> },
    commission: { label: t("trades.cols.commission"), w: "w-24", align: "right", sort: (x) => x.commission, render: (x) => <span className="text-ink-3">{fmt.money(x.commission)}</span> },
    pnl: { label: t("trades.cols.pnl"), w: "w-28", align: "right", sort: (x) => x.pnl, render: (x) => <span className={clsx("font-medium", x.pnl > 0 ? "text-pos" : "text-neg")}>{fmt.money(x.pnl)}</span> },
    ret: { label: t("trades.cols.ret"), w: "w-20", align: "right", sort: (x) => x.return_pct, render: (x) => <span className={x.pnl > 0 ? "text-pos" : "text-neg"}>{fmt.pct(x.return_pct)}</span> },
    r: { label: t("tradesPro.r"), w: "w-16", align: "right", sort: (x) => x.r_multiple ?? -1e9, render: (x) => <span className="text-ink-2">{x.r_multiple === null ? "—" : fmt.num(x.r_multiple, 2)}</span> },
    mae: { label: t("tradesPro.mae"), w: "w-16", align: "right", sort: (x) => x.mae_pct, render: (x) => <span className="text-ink-3">{fmt.num(x.mae_pct, 1)}%</span> },
    mfe: { label: t("tradesPro.mfe"), w: "w-16", align: "right", sort: (x) => x.mfe_pct, render: (x) => <span className="text-ink-3">{fmt.num(x.mfe_pct, 1)}%</span> },
    bars: { label: t("trades.cols.bars"), w: "w-14", align: "right", sort: (x) => x.bars_held, render: (x) => <span className="text-ink-3">{x.bars_held}</span> },
    reason: {
      label: t("trades.cols.reason"),
      w: "w-36 grow",
      render: (x) => (
        <span className="flex items-center gap-1 font-sans whitespace-nowrap">
          <Badge tone={x.exit_reason === "Stop-Loss" ? "neg" : x.exit_reason === "Take-Profit" ? "pos" : "neutral"}>{reasonLabel(x.exit_reason)}</Badge>
          {x.partial_exits > 0 && <span className="text-[10px] text-ink-3">+{x.partial_exits} {t("tradesPro.partial")}</span>}
        </span>
      ),
    },
  };

  const cols = TRADE_COLUMNS.filter((c) => visible.includes(c));
  const reasons = useMemo(() => Array.from(new Set(trades.map((x) => x.exit_reason))), [trades]);
  const hasShorts = trades.some((x) => x.direction === -1);

  const rows = useMemo(() => {
    let f = trades;
    if (outcome !== "all") f = f.filter((x) => (outcome === "wins" ? x.pnl > 0 : x.pnl <= 0));
    if (side !== "all") f = f.filter((x) => (side === "long" ? x.direction !== -1 : x.direction === -1));
    if (why !== "all") f = f.filter((x) => x.exit_reason === why);
    const key = COLS[sort.key]?.sort ?? ((x: Trade) => x.id);
    return [...f].sort((a, b) => (key(a) - key(b)) * sort.dir);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [trades, sort, outcome, side, why]);

  const v = useVirtualizer({ count: rows.length, getScrollElement: () => parentRef.current, estimateSize: () => ROW_H, overscan: 12 });
  const totals = useMemo(() => ({ pnl: rows.reduce((s, x) => s + x.pnl, 0), comm: rows.reduce((s, x) => s + x.commission, 0) }), [rows]);
  const minWidth = 120 + cols.length * 84;

  const pill = (active: boolean, onClick: () => void, label: string, id: string) => (
    <button key={id} onClick={onClick} className={clsx("relative h-6 rounded-[4px] px-2 font-medium transition-colors", active ? "text-ink" : "text-ink-3 hover:text-ink")}>
      {active && <motion.span layoutId={`tl-${id.split(":")[0]}`} transition={{ type: "spring", stiffness: 520, damping: 40 }} className="absolute inset-0 rounded-[4px] bg-surface-3" />}
      <span className="relative">{label}</span>
    </button>
  );

  return (
    <div className="flex h-full min-h-0 flex-col">
      <div className="flex h-8 shrink-0 items-center gap-1 border-b border-line px-2 text-[11px]">
        {(["all", "wins", "losses"] as Outcome[]).map((f) => pill(outcome === f, () => setOutcome(f), t(`trades.${f}`), `o:${f}`))}
        {hasShorts && (
          <>
            <span className="mx-1 h-4 w-px bg-line" />
            {(["all", "long", "short"] as Side[]).map((f) => pill(side === f, () => setSide(f), f === "all" ? t("trades.all") : t(`tradesPro.${f}`), `s:${f}`))}
          </>
        )}
        <span className="mx-1 h-4 w-px bg-line" />
        <Select value={why} onChange={setWhy} options={[{ value: "all", label: t("tradesPro.allReasons") }, ...reasons.map((r) => ({ value: r, label: reasonLabel(r) }))]} className="w-[150px]" />
        <span className="ml-auto flex items-center gap-4 pr-1 text-ink-3">
          <span>
            {t("trades.count", { n: rows.length })}
            {rows.length > 200 && ` · ${t("trades.virtualized")}`}
          </span>
          <span>
            {t("trades.commission")} <span className="num text-ink-2">{fmt.money(totals.comm)}</span>
          </span>
          <span>
            {t("trades.netPnl")} <span className={clsx("num font-semibold", totals.pnl >= 0 ? "text-pos" : "text-neg")}>{fmt.money(totals.pnl)}</span>
          </span>
          <Popover
            align="right"
            width={200}
            trigger={(_, toggle) => (
              <button onClick={toggle} className="flex h-6 items-center gap-1 rounded-[4px] px-1.5 text-ink-3 hover:bg-surface-3 hover:text-ink" title={t("tradesPro.columns")}>
                <Columns3 className="h-3.5 w-3.5" />
              </button>
            )}
          >
            <div className="eyebrow px-2 pt-1 pb-1">{t("tradesPro.columns")}</div>
            {TRADE_COLUMNS.map((c) => {
              const on = visible.includes(c);
              return (
                <MenuItem key={c} active={on} icon={on ? <Check className="h-3 w-3" /> : <span className="inline-block w-3" />}
                  onClick={() => setPrefs({ tradeColumns: on ? visible.filter((x) => x !== c) : [...visible, c] })}>
                  {COLS[c].label}
                </MenuItem>
              );
            })}
          </Popover>
        </span>
      </div>
      <div ref={parentRef} className="min-h-0 flex-1 overflow-auto" data-selectable>
        <div className="eyebrow sticky top-0 z-10 flex h-7 items-center border-b border-line bg-surface-2 px-2 font-semibold" style={{ minWidth }}>
          {cols.map((c) => {
            const def = COLS[c];
            return (
              <button
                key={c}
                disabled={!def.sort}
                onClick={() => def.sort && setSort((s) => ({ key: c, dir: s.key === c ? ((-s.dir) as 1 | -1) : -1 }))}
                className={clsx("flex shrink-0 items-center gap-0.5 px-2", def.w, def.align === "right" && "justify-end", def.sort && "hover:text-ink")}
              >
                {def.label}
                {sort.key === c && (sort.dir === 1 ? <ArrowUp className="h-3 w-3" /> : <ArrowDown className="h-3 w-3" />)}
              </button>
            );
          })}
        </div>
        {rows.length === 0 ? (
          <div className="p-6 text-center text-xs text-ink-3">{t("trades.none")}</div>
        ) : (
          <div style={{ height: v.getTotalSize(), position: "relative", minWidth }}>
            {v.getVirtualItems().map((vi) => {
              const x = rows[vi.index];
              return (
                <div
                  key={x.id}
                  onClick={() => onSelect(x)}
                  className={clsx(
                    "num absolute inset-x-0 flex cursor-pointer items-center border-b border-line/60 px-2 text-[11.5px] transition-colors",
                    selected === x.id ? "bg-accent-soft" : vi.index % 2 ? "bg-surface-2/50 hover:bg-surface-3" : "hover:bg-surface-3",
                  )}
                  style={{ height: ROW_H, transform: `translateY(${vi.start}px)` }}
                >
                  {selected === x.id && <span className="absolute inset-y-0 left-0 w-[2px] bg-accent" />}
                  <span className={clsx("flex h-full w-full items-center", fresh && vi.index < 24 && "row-in")} style={fresh ? { animationDelay: `${120 + vi.index * 22}ms` } : undefined}>
                    {cols.map((c) => (
                      <span key={c} className={clsx("shrink-0 truncate px-2", COLS[c].w, COLS[c].align === "right" && "text-right")}>
                        {COLS[c].render(x)}
                      </span>
                    ))}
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
