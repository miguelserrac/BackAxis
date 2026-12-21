import clsx from "clsx";
import { CloudOff, PieChart, Play, Plus, Trash2 } from "lucide-react";
import { motion } from "motion/react";
import { useMemo } from "react";
import { CartesianGrid, Legend, Line, LineChart, ResponsiveContainer, Tooltip, XAxis, YAxis } from "recharts";
import { create } from "zustand";
import { persist } from "zustand/middleware";
import { SymbolPicker } from "../components/layout/SymbolPicker";
import { Button, IconButton } from "../components/ui/Button";
import { Label, NumberInput, Select, TextInput } from "../components/ui/Field";
import { Card, EmptyState, Skeleton } from "../components/ui/Misc";
import { i18n, useT } from "../i18n";
import { api } from "../lib/api";
import { fmt } from "../lib/format";
import { seriesColor } from "../lib/palette";
import { noteTexts } from "../lib/assumptions";
import type { FxConversion, PortfolioRequest, PortfolioResult } from "../lib/types";
import { useApp } from "../store/app";
import { PopOutButton } from "../components/windows/PopOutButton";

interface Asset {
  id: number;
  symbol: string;
  weight: number;
  /** Native currency override ("" = detected from the ticker). */
  currency?: string;
}

const BASE_CURRENCIES = ["auto", "USD", "EUR", "GBP", "CHF", "JPY", "CAD", "AUD"] as const;

let aid = 100;

interface PortfolioData {
  assets: Asset[];
  weighting: PortfolioRequest["weighting"];
  rebalance: PortfolioRequest["rebalance"];
  threshold: number;
  volLookback: number;
  benchmark: string;
  baseCurrency: string;
  result: PortfolioResult | null;
  running: boolean;
}

const usePortfolio = create<PortfolioData & { set: (p: Partial<PortfolioData>) => void }>()(
  persist(
    (set) => ({
      assets: [
        { id: 1, symbol: "SPY", weight: 40 },
        { id: 2, symbol: "TLT", weight: 30 },
        { id: 3, symbol: "GLD", weight: 20 },
        { id: 4, symbol: "BTC-USD", weight: 10 },
      ],
      weighting: "inverse_vol",
      rebalance: "monthly",
      threshold: 5,
      volLookback: 60,
      benchmark: "SPY",
      baseCurrency: "auto",
      result: null,
      running: false,
      set,
    }),
    { name: "backaxis-portfolio", partialize: (s) => ({ assets: s.assets, weighting: s.weighting, rebalance: s.rebalance, threshold: s.threshold, volLookback: s.volLookback, benchmark: s.benchmark, baseCurrency: s.baseCurrency }) },
  ),
);

function corrColor(v: number) {
  const a = Math.min(0.85, Math.abs(v) * 0.85);
  return v >= 0 ? `rgba(var(--accent-rgb), ${a * 0.9})` : `rgba(184, 58, 50, ${a})`;
}

function FxCell({ conv }: { conv?: FxConversion }) {
  const { t, tx } = useT();
  if (!conv) return <td className="px-3 py-1.5" />;
  const label = tx(`robust.fx.status.${conv.status}`, conv.status);
  return (
    <td className="num px-3 py-1.5 text-right whitespace-nowrap" title={[conv.pairs.length ? t("robust.fx.via", { pairs: conv.pairs.join(" × ") }) : "", conv.message ?? ""].filter(Boolean).join(" · ")}>
      <span className="text-ink-2">{conv.currency}</span>
      {conv.status !== "same" && <span className={clsx("ml-1.5", conv.status === "failed" ? "text-neg" : conv.status === "partial" ? "text-warn" : "text-ink-3")}>{label}</span>}
    </td>
  );
}

export function PortfolioView() {
  const tr = useT();
  const { t, tx } = tr;
  const s = usePortfolio();
  const config = useApp((st) => st.config);
  const engine = useApp((st) => st.engine);
  const r = s.result;
  const fxBySymbol = useMemo(() => Object.fromEntries((r?.fx?.conversions ?? []).map((c) => [c.symbol, c])), [r]);

  const run = async () => {
    const { toast, log } = useApp.getState();
    s.set({ running: true });
    try {
      const res = await api.portfolio({
        symbols: s.assets.map((a) => a.symbol),
        weights: s.weighting === "manual" ? s.assets.map((a) => a.weight) : null,
        weighting: s.weighting,
        rebalance: s.rebalance,
        threshold_pct: s.threshold,
        vol_lookback: s.volLookback,
        timeframe: config.timeframe === "1wk" ? "1wk" : "1d",
        start: config.start || null,
        end: config.end || null,
        initial_capital: config.initialCapital,
        commission_pct: config.commissionPct,
        slippage_pct: config.slippagePct,
        benchmark: s.benchmark.trim() || null,
        base_currency: s.baseCurrency || "auto",
        currencies: Object.fromEntries(s.assets.filter((a) => a.currency?.trim()).map((a) => [a.symbol, a.currency!.trim().toUpperCase()])),
        price_adjustment: config.priceAdjustment,
      });
      s.set({ result: res, running: false });
      log("data", res.log);
      const fxFailed = (res.warnings ?? []).filter((w) => w.code === "fx_failed");
      if (fxFailed.length) toast({ kind: "error", title: i18n().t("robust.fx.warningTitle"), body: fxFailed.map((w) => w.message ?? w.symbol).join(" · ") });
    } catch (e) {
      s.set({ running: false });
      toast({ kind: "error", title: i18n().t("portfolio.failed"), body: (e as Error).message });
    }
  };

  const series = useMemo(() => {
    if (!r) return [];
    const init = r.equity[0] || 1;
    return r.t.map((ts, i) => {
      const row: Record<string, number | null> = { t: ts, portfolio: +(r.equity[i] / init * 100).toFixed(3) };
      r.symbols.forEach((sym) => (row[sym] = r.growth[sym][i]));
      if (r.benchmark) row.bench = +(r.benchmark[i] / (r.benchmark[0] || 1) * 100).toFixed(3);
      return row;
    });
  }, [r]);

  const m = r?.metrics;
  const kpis = m
    ? [
        { l: t("kpi.return"), v: fmt.pct(m.total_return_pct), tone: m.total_return_pct },
        { l: t("kpi.cagr"), v: fmt.pct(m.cagr_pct), tone: m.cagr_pct ?? 0 },
        { l: r!.benchmark_symbol ?? t("kpi.buyHold"), v: fmt.pct(m.benchmark_return_pct), tone: m.benchmark_return_pct },
        { l: t("metrics.volatility"), v: fmt.pct(m.volatility_pct, 2, false), tone: 0 },
        { l: t("kpi.maxDD"), v: fmt.pct(m.max_drawdown_pct, 2, false), tone: 0 },
        { l: t("kpi.sharpe"), v: fmt.num(m.sharpe), tone: 0 },
        { l: t("kpi.sortino"), v: fmt.num(m.sortino), tone: 0 },
        { l: t("metrics.calmar"), v: fmt.num(m.calmar), tone: 0 },
      ]
    : [];

  return (
    <div className="flex min-h-0 min-w-0 flex-1 gap-2.5 p-2.5">
      <Card
        className="w-[330px] shrink-0"
        title={
          <>
            <PieChart className="h-4 w-4 text-ink-3" /> {t("portfolio.basket")} <span className="num text-xs font-normal text-ink-3">{s.assets.length}</span>
          </>
        }
        actions={
          <>
            <PopOutButton kind="portfolio" />
            <Button size="sm" variant="primary" icon={<Play className="h-3 w-3" fill="currentColor" />} loading={s.running} disabled={engine !== "online" || s.assets.length === 0} onClick={run}>
              {t("portfolio.run")}
            </Button>
          </>
        }
        bodyClass="flex flex-col"
      >
        <div className="min-h-0 flex-1 overflow-y-auto">
          {s.assets.map((a, i) => (
            <motion.div key={a.id} layout initial={{ opacity: 0, x: -8 }} animate={{ opacity: 1, x: 0 }} transition={{ type: "spring", stiffness: 420, damping: 36 }} className="flex items-center gap-2 border-b border-line px-2.5 py-2">
              <span className="h-6 w-[3px] shrink-0 rounded-full" style={{ background: seriesColor(i + 1) }} />
              <SymbolPicker value={a.symbol} onChange={(symbol) => s.set({ assets: s.assets.map((x) => (x.id === a.id ? { ...x, symbol } : x)) })} className="min-w-0 flex-1" compact />
              <TextInput
                value={a.currency ?? ""}
                placeholder={t("robust.fx.auto")}
                title={t("robust.fx.currency")}
                maxLength={5}
                onChange={(e) => s.set({ assets: s.assets.map((x) => (x.id === a.id ? { ...x, currency: e.target.value.replace(/[^a-z]/gi, "").toUpperCase() } : x)) })}
                className="num w-[50px] text-center"
              />
              <NumberInput value={a.weight} onChange={(weight) => s.set({ assets: s.assets.map((x) => (x.id === a.id ? { ...x, weight } : x)) })} min={0} max={100} step={5} suffix="%" disabled={s.weighting !== "manual"} className="w-[70px]" />
              <IconButton label={t("compare.removeRun")} onClick={() => s.set({ assets: s.assets.filter((x) => x.id !== a.id) })}>
                <Trash2 className="h-3.5 w-3.5" />
              </IconButton>
            </motion.div>
          ))}
          <div className="p-2.5">
            <Button size="sm" icon={<Plus className="h-3 w-3" />} onClick={() => s.set({ assets: [...s.assets, { id: ++aid, symbol: "QQQ", weight: 10 }].slice(0, 25) })}>
              {t("portfolio.add")}
            </Button>
          </div>
          <div className="space-y-3 border-t border-line p-3">
            <div>
              <Label>{t("portfolio.weighting")}</Label>
              <Select value={s.weighting} onChange={(weighting) => s.set({ weighting })} options={(["equal", "inverse_vol", "manual"] as const).map((w) => ({ value: w, label: t(`portfolio.weightings.${w}`) }))} />
            </div>
            <div>
              <Label>{t("portfolio.rebalance")}</Label>
              <Select value={s.rebalance} onChange={(rebalance) => s.set({ rebalance })} options={(["none", "monthly", "quarterly", "annual", "threshold"] as const).map((w) => ({ value: w, label: t(`portfolio.rebalances.${w}`) }))} />
            </div>
            {s.rebalance === "threshold" && (
              <div className="flex items-center justify-between text-[11px] text-ink-2">
                {t("portfolio.threshold")}
                <NumberInput value={s.threshold} onChange={(threshold) => s.set({ threshold })} min={0.5} max={50} step={0.5} suffix="%" className="w-[74px]" />
              </div>
            )}
            {s.weighting === "inverse_vol" && (
              <div className="flex items-center justify-between text-[11px] text-ink-2">
                {t("portfolio.volLookback")}
                <NumberInput value={s.volLookback} onChange={(volLookback) => s.set({ volLookback })} min={10} max={500} integer suffix={t("risk.bars")} className="w-[108px]" />
              </div>
            )}
            <div>
              <Label>{t("portfolio.benchmark")}</Label>
              <TextInput value={s.benchmark} onChange={(e) => s.set({ benchmark: e.target.value.toUpperCase() })} className="num w-full" />
            </div>
            <div title={t("robust.fx.baseHint")}>
              <Label hint={t("robust.fx.baseHint")}>{t("robust.fx.base")}</Label>
              <Select value={s.baseCurrency || "auto"} onChange={(baseCurrency) => s.set({ baseCurrency })}
                options={BASE_CURRENCIES.map((c) => ({ value: c, label: c === "auto" ? t("robust.fx.auto") : c }))} />
            </div>
          </div>
        </div>
        <p className="border-t border-line p-2.5 text-[11px] leading-relaxed text-ink-3">{t("portfolio.note")}</p>
      </Card>

      <div className="flex min-h-0 min-w-0 flex-1 flex-col gap-2.5">
        {r && (
          <div className="@container">
            <div className="grid grid-cols-4 gap-px overflow-hidden rounded-[6px] border border-line bg-line @4xl:grid-cols-8">
              {kpis.map((k, i) => (
                <motion.div key={`${r.elapsed_ms}-${i}`} initial={{ opacity: 0, y: 6 }} animate={{ opacity: 1, y: 0 }} transition={{ delay: i * 0.035 }} className="min-w-0 bg-surface-solid px-3 py-2.5">
                  <div className="truncate text-[11px] text-ink-3">{k.l}</div>
                  <div className={clsx("num truncate text-[15px] font-medium", k.tone > 0 ? "text-pos" : k.tone < 0 ? "text-neg" : "text-ink")}>{k.v}</div>
                </motion.div>
              ))}
            </div>
          </div>
        )}
        <Card
          className="min-h-0 flex-[3]"
          title={<><PieChart className="h-4 w-4 text-ink-3" /> {t("portfolio.combined")}</>}
          actions={
            r && (
              <span className="flex items-center gap-2 text-[11px] text-ink-3">
                {r.data_status?.offline && (
                  <span className="flex items-center gap-1 text-ink-2" title={t("robust.offline.hint")}>
                    <CloudOff className="h-3 w-3" /> {t("robust.offline.badge")}
                  </span>
                )}
                {r.fx && <span className="num">{t("robust.fx.summary", { base: r.fx.base_currency })}</span>}
                <span className="num">{t("portfolio.stats", { n: r.rebalances, turnover: fmt.num(r.turnover, 1), costs: fmt.money(r.total_costs, 0) })}</span>
              </span>
            )
          }
        >
          {s.running ? (
            <div className="h-full p-4"><Skeleton className="h-full w-full" /></div>
          ) : !r ? (
            <EmptyState icon={<PieChart className="h-5 w-5" />} title={t("portfolio.emptyTitle")} body={t("portfolio.emptyBody")} />
          ) : (
            <div className="h-full p-2 pr-4">
              <ResponsiveContainer width="100%" height="100%">
                <LineChart data={series} margin={{ top: 8, right: 8, left: 0, bottom: 0 }}>
                  <CartesianGrid stroke="var(--chart-grid)" vertical={false} />
                  <XAxis dataKey="t" type="number" domain={["dataMin", "dataMax"]} tickFormatter={(v) => fmt.month(v)} tick={{ fontSize: 10, fill: "var(--chart-text)" }} tickLine={false} axisLine={{ stroke: "var(--border)" }} minTickGap={48} />
                  <YAxis tick={{ fontSize: 10, fill: "var(--chart-text)" }} tickLine={false} axisLine={false} width={48} scale="log" domain={["auto", "auto"]} allowDataOverflow />
                  <Tooltip contentStyle={{ background: "var(--surface-solid)", border: "1px solid var(--border)", borderRadius: 6, fontSize: 11 }} labelFormatter={(v) => fmt.date(Number(v))} formatter={(v, n) => [fmt.num(Number(v)), n]} itemSorter={(it) => -Number(it.value)} />
                  <Legend wrapperStyle={{ fontSize: 11 }} />
                  {r.symbols.map((sym, i) => (
                    <Line key={sym} dataKey={sym} stroke={seriesColor(i + 1)} strokeWidth={1} strokeOpacity={0.7} dot={false} animationDuration={800} connectNulls />
                  ))}
                  {r.benchmark && <Line dataKey="bench" name={`${t("common.bh")} ${r.benchmark_symbol}`} stroke="var(--chart-bench)" strokeDasharray="4 3" dot={false} strokeWidth={1.1} animationDuration={800} />}
                  <Line dataKey="portfolio" name={t("portfolio.portfolio")} stroke="var(--accent)" strokeWidth={2.2} dot={false} animationDuration={1000} />
                </LineChart>
              </ResponsiveContainer>
            </div>
          )}
        </Card>
        {r && (
          <div className="grid min-h-0 flex-[2] grid-cols-1 gap-2.5 xl:grid-cols-[minmax(0,1fr)_minmax(0,1.6fr)]">
            <Card title={t("portfolio.correlation")} bodyClass="overflow-auto p-3">
              <div className="grid gap-[2px]" style={{ gridTemplateColumns: `64px repeat(${r.symbols.length}, minmax(34px, 1fr))` }}>
                <div />
                {r.symbols.map((sym) => (
                  <div key={sym} className="num truncate text-center text-[10px] text-ink-3">{sym}</div>
                ))}
                {r.correlation.map((row, i) => (
                  <div key={i} className="contents">
                    <div className="num truncate pr-1 text-right text-[10px] text-ink-3">{r.symbols[i]}</div>
                    {row.map((v, j) => (
                      <div key={j} className="cell-in num flex h-8 items-center justify-center rounded-[2px] text-[10px] text-ink" style={{ background: corrColor(v), animationDelay: `${(i + j) * 30}ms` }}>
                        {fmt.num(v, 2)}
                      </div>
                    ))}
                  </div>
                ))}
              </div>
            </Card>
            <Card title={t("portfolio.contribution")} bodyClass="overflow-auto">
              <table className="w-full text-xs" data-selectable>
                <thead className="eyebrow sticky top-0 bg-surface-2">
                  <tr>
                    {(["asset", "weight", "risk", "ret", "total", "vol", "dd", "sharpe"] as const).map((c, i) => (
                      <th key={c} className={clsx("px-3 py-1.5 font-semibold whitespace-nowrap", i ? "text-right" : "text-left")}>{t(`portfolio.cols.${c}`)}</th>
                    ))}
                    <th className="px-3 py-1.5 text-right font-semibold whitespace-nowrap">{t("robust.fx.currency")}</th>
                  </tr>
                </thead>
                <tbody className="divide-y divide-line/70">
                  {r.components.map((c, i) => (
                    <motion.tr key={c.symbol} initial={{ opacity: 0 }} animate={{ opacity: 1 }} transition={{ delay: 0.1 + i * 0.04 }}>
                      <td className="px-3 py-1.5">
                        <span className="flex items-center gap-2">
                          <span className="h-2.5 w-2.5 rounded-sm" style={{ background: seriesColor(i + 1) }} />
                          <span className="num font-medium text-ink">{c.symbol}</span>
                        </span>
                      </td>
                      <td className="num px-3 py-1.5 text-right text-ink">{fmt.pct(c.avg_weight_pct, 1, false)}</td>
                      <td className="num px-3 py-1.5 text-right text-ink-2">{fmt.pct(c.risk_contribution_pct, 1, false)}</td>
                      <td className={clsx("num px-3 py-1.5 text-right", c.return_contribution_pct >= 0 ? "text-pos" : "text-neg")}>{fmt.pct(c.return_contribution_pct, 2)}</td>
                      <td className={clsx("num px-3 py-1.5 text-right", c.total_return_pct >= 0 ? "text-pos" : "text-neg")}>{fmt.pct(c.total_return_pct, 1)}</td>
                      <td className="num px-3 py-1.5 text-right text-ink-2">{fmt.pct(c.volatility_pct, 1, false)}</td>
                      <td className="num px-3 py-1.5 text-right text-ink-2">{fmt.pct(c.max_drawdown_pct, 1, false)}</td>
                      <td className="num px-3 py-1.5 text-right text-ink-2">{fmt.num(c.sharpe)}</td>
                      <FxCell conv={fxBySymbol[c.symbol]} />
                    </motion.tr>
                  ))}
                </tbody>
              </table>
              <div className="px-3 py-2 text-[10.5px] text-ink-3">{tx(`portfolio.weightings.${s.weighting}`, "")} · {tx(`portfolio.rebalances.${s.rebalance}`, "")}</div>
              {(r.warnings ?? []).length > 0 && (
                <ul className="space-y-1 border-t border-line px-3 py-2">
                  {r.warnings!.map((w, i) => (
                    <li key={i} className="flex gap-2 text-[10.5px] leading-snug text-ink-2">
                      <span className="mt-[5px] h-1 w-1 shrink-0 rounded-full bg-warn" />
                      {w.message ?? w.symbol}
                    </li>
                  ))}
                </ul>
              )}
              {noteTexts(r.notes, tr).map((n) => (
                <p key={n.title} className="border-t border-line px-3 py-2 text-[10.5px] leading-relaxed text-ink-3">
                  <span className="font-medium text-ink-2">{n.title}.</span> {n.body}
                </p>
              ))}
            </Card>
          </div>
        )}
      </div>
    </div>
  );
}
