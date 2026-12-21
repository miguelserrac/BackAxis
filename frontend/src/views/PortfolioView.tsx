import clsx from "clsx";
import { AlertCircle, CloudOff, PieChart, Play, Plus, Scale, Trash2 } from "lucide-react";
import { motion } from "motion/react";
import { useMemo } from "react";
import { CartesianGrid, Legend, Line, LineChart, ResponsiveContainer, Tooltip, XAxis, YAxis } from "recharts";
import { SymbolPicker } from "../components/layout/SymbolPicker";
import { Button, IconButton } from "../components/ui/Button";
import { Label, NumberInput, Select, TextInput } from "../components/ui/Field";
import { Card, EmptyState, Skeleton } from "../components/ui/Misc";
import { useT } from "../i18n";
import { fmt } from "../lib/format";
import { seriesColor } from "../lib/palette";
import { noteTexts } from "../lib/assumptions";
import { windowMode } from "../lib/windowing";
import type { FxConversion } from "../lib/types";
import { useApp } from "../store/app";
import {
  ASSET_CURRENCIES,
  BASE_CURRENCIES,
  MAX_ASSETS,
  basketProblem,
  isFullAllocation,
  portfolioTimeframe,
  runPortfolio,
  symbolKey,
  usePortfolio,
  weightTotal,
  type PortfolioAsset,
} from "../store/portfolio";
import { PopOutButton } from "../components/windows/PopOutButton";

function corrColor(v: number) {
  const a = Math.min(0.85, Math.abs(v) * 0.85);
  return v >= 0 ? `rgba(var(--accent-rgb), ${a * 0.9})` : `rgba(184, 58, 50, ${a})`;
}

/** Text on strongly tinted cells switches to the accent's contrast color so it stays legible. */
const corrText = (v: number) => (Math.abs(v) >= 0.6 ? "var(--accent-contrast)" : undefined);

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

/** Weight shown for a row: editable in manual mode, read-only otherwise. */
function WeightControl({ asset, n, effective }: { asset: PortfolioAsset; n: number; effective?: number }) {
  const { t } = useT();
  const weighting = usePortfolio((s) => s.weighting);
  const updateAsset = usePortfolio((s) => s.updateAsset);
  if (weighting === "manual") {
    return (
      <NumberInput
        value={asset.weight}
        onChange={(weight) => updateAsset(asset.id, { weight: Math.round(weight * 10) / 10 })}
        min={0}
        max={100}
        step={5}
        suffix="%"
        className="w-[92px] shrink-0"
        id={`pf-weight-${asset.id}`}
      />
    );
  }
  const value = effective ?? (weighting === "equal" && n > 0 ? 100 / n : undefined);
  const hint = effective !== undefined ? t("portfolio.weightEffective") : weighting === "equal" ? t("portfolio.weightEqualHint") : t("portfolio.weightAutoHint");
  return (
    <span
      id={`pf-weight-${asset.id}`}
      title={hint}
      className="num inline-flex h-7 w-[92px] shrink-0 items-center justify-end gap-1 rounded-[5px] bg-surface-2 px-2 text-xs text-ink-2 select-none"
    >
      {value === undefined ? (
        t("portfolio.weightAuto")
      ) : (
        <>
          {effective !== undefined && <span className="text-ink-3">≈</span>}
          {fmt.num(value, 1)}
          <span className="text-[11px] text-ink-3">%</span>
        </>
      )}
    </span>
  );
}

function AssetRow({ asset, index, n, duplicate, effective }: { asset: PortfolioAsset; index: number; n: number; duplicate: boolean; effective?: number }) {
  const { t } = useT();
  const updateAsset = usePortfolio((s) => s.updateAsset);
  const removeAsset = usePortfolio((s) => s.removeAsset);
  const currency = (asset.currency ?? "").toUpperCase();
  const known = (ASSET_CURRENCIES as readonly string[]).includes(currency);
  const currencies: string[] = known ? [...ASSET_CURRENCIES] : [...ASSET_CURRENCIES, currency];
  return (
    <motion.div
      layout
      initial={{ opacity: 0, x: -8 }}
      animate={{ opacity: 1, x: 0 }}
      transition={{ type: "spring", stiffness: 420, damping: 36 }}
      className="border-b border-line px-3 py-2.5"
    >
      <div className="flex items-center gap-2">
        <span className="h-7 w-[3px] shrink-0 rounded-full" style={{ background: seriesColor(index + 1) }} />
        <SymbolPicker
          value={asset.symbol}
          onChange={(symbol) => updateAsset(asset.id, { symbol })}
          className={clsx("min-w-0 flex-1 rounded-[5px]", duplicate && "ring-1 ring-warn")}
          compact
        />
        <IconButton label={t("portfolio.remove")} onClick={() => removeAsset(asset.id)}>
          <Trash2 className="h-3.5 w-3.5" />
        </IconButton>
      </div>
      <div className="mt-2 flex items-center gap-2 pl-[11px]">
        <label htmlFor={`pf-ccy-${asset.id}`} className="shrink-0 text-[11px] text-ink-3" title={t("portfolio.currencyHint")}>
          {t("robust.fx.currency")}
        </label>
        <Select
          id={`pf-ccy-${asset.id}`}
          value={currency}
          onChange={(c) => updateAsset(asset.id, { currency: c || undefined })}
          options={currencies.map((c) => ({ value: c, label: c || t("robust.fx.auto") }))}
          className="num w-[84px] shrink-0"
        />
        <span className="flex-1" />
        <label htmlFor={`pf-weight-${asset.id}`} className="shrink-0 text-[11px] text-ink-3">
          {t("portfolio.weight")}
        </label>
        <WeightControl asset={asset} n={n} effective={effective} />
      </div>
      {duplicate && (
        <p className="mt-1.5 flex items-center gap-1.5 pl-[11px] text-[11px] text-warn">
          <AlertCircle className="h-3 w-3 shrink-0" />
          {t("portfolio.duplicate", { symbol: symbolKey(asset.symbol) })}
        </p>
      )}
    </motion.div>
  );
}

export function PortfolioView() {
  const tr = useT();
  const { t, tx } = tr;
  const s = usePortfolio();
  const config = useApp((st) => st.config);
  const engine = useApp((st) => st.engine);
  const r = s.result;
  const fxBySymbol = useMemo(() => Object.fromEntries((r?.fx?.conversions ?? []).map((c) => [symbolKey(c.symbol), c])), [r]);
  // Rows repeating a ticker that an earlier row already holds (the first occurrence stays unmarked).
  const repeated = useMemo(() => {
    const seen = new Set<string>();
    const ids = new Set<number>();
    for (const a of s.assets) {
      const k = symbolKey(a.symbol);
      if (k && seen.has(k)) ids.add(a.id);
      seen.add(k);
    }
    return ids;
  }, [s.assets]);
  const total = weightTotal(s.assets);
  const fullAllocation = isFullAllocation(total);
  const problem = basketProblem(s.assets);
  // Effective (average) weights of the last run, while it still describes this basket.
  const effective = useMemo(() => {
    if (!r) return null;
    const keys = new Set(r.symbols.map(symbolKey));
    const same = keys.size === s.assets.length && s.assets.every((a) => keys.has(symbolKey(a.symbol)));
    return same ? Object.fromEntries(r.components.map((c) => [symbolKey(c.symbol), c.avg_weight_pct])) : null;
  }, [r, s.assets]);
  const inPanelWindow = windowMode === "panel";
  const tf = portfolioTimeframe(config.timeframe);

  const series = useMemo(() => {
    if (!r) return [];
    const init = r.equity[0] || 1;
    return r.t.map((ts, i) => {
      const row: Record<string, number | null> = { t: ts, portfolio: +(r.equity[i] / init * 100).toFixed(3) };
      // Indexed keys: Recharts reads dots in a dataKey as a path, so "SAN.MC" would never plot.
      r.symbols.forEach((sym, j) => (row[`c${j}`] = r.growth[sym]?.[i] ?? null));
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
        className="w-[340px] shrink-0"
        title={
          <>
            <PieChart className="h-4 w-4 shrink-0 text-ink-3" />
            <span className="truncate">{t("portfolio.basket")}</span>
            <span className="num shrink-0 text-xs font-normal text-ink-3">{s.assets.length}</span>
          </>
        }
        actions={
          <>
            <PopOutButton kind="portfolio" />
            {/* The workspace runs the basket from the top bar (Ctrl+R); a pop-out window has no top bar. */}
            {inPanelWindow && (
              <Button size="sm" variant="primary" icon={<Play className="h-3 w-3" fill="currentColor" />} loading={s.running} disabled={engine !== "online" || !!problem} onClick={() => void runPortfolio()}>
                {t("portfolio.run")}
              </Button>
            )}
          </>
        }
        bodyClass="flex flex-col"
      >
        <div className="min-h-0 flex-1 overflow-y-auto">
          {s.assets.map((a, i) => (
            <AssetRow key={a.id} asset={a} index={i} n={s.assets.length} duplicate={repeated.has(a.id)} effective={effective?.[symbolKey(a.symbol)]} />
          ))}
          {s.weighting === "manual" && s.assets.length > 0 && (
            <div className="border-b border-line px-3 py-2">
              <div className="flex items-center justify-between gap-2">
                <span className={clsx("flex items-center gap-1.5 text-[11px]", fullAllocation ? "text-ink-2" : "text-warn")} aria-live="polite">
                  {!fullAllocation && <AlertCircle className="h-3 w-3" />}
                  {t("portfolio.total")}: <span className="num font-medium">{fmt.num(total, 1)} %</span>
                </span>
                <Button size="sm" variant="ghost" icon={<Scale className="h-3 w-3" />} disabled={fullAllocation} onClick={s.normalizeWeights}>
                  {t("portfolio.normalize")}
                </Button>
              </div>
              {!fullAllocation && <p className="mt-1 text-[10.5px] leading-snug text-ink-3">{t("portfolio.totalOff")}</p>}
            </div>
          )}
          <div className="p-3">
            <Button size="sm" icon={<Plus className="h-3 w-3" />} disabled={s.assets.length >= MAX_ASSETS} onClick={s.addAsset}>
              {t("portfolio.add")}
            </Button>
          </div>
          <div className="space-y-3.5 border-t border-line p-3">
            <div>
              <Label htmlFor="pf-weighting">{t("portfolio.weighting")}</Label>
              <Select id="pf-weighting" value={s.weighting} onChange={s.setWeighting} options={(["equal", "inverse_vol", "manual"] as const).map((w) => ({ value: w, label: t(`portfolio.weightings.${w}`) }))} />
            </div>
            {s.weighting === "inverse_vol" && (
              <div className="flex items-center justify-between gap-3">
                <label htmlFor="pf-vol" className="min-w-0 text-[11px] font-medium text-ink-2">{t("portfolio.volLookback")}</label>
                <NumberInput id="pf-vol" value={s.volLookback} onChange={(volLookback) => s.set({ volLookback })} min={10} max={500} integer suffix={t("risk.bars").toLowerCase()} className="w-[120px] shrink-0" />
              </div>
            )}
            <div>
              <Label htmlFor="pf-rebalance">{t("portfolio.rebalance")}</Label>
              <Select id="pf-rebalance" value={s.rebalance} onChange={(rebalance) => s.set({ rebalance })} options={(["none", "monthly", "quarterly", "annual", "threshold"] as const).map((w) => ({ value: w, label: t(`portfolio.rebalances.${w}`) }))} />
            </div>
            {s.rebalance === "threshold" && (
              <div className="flex items-center justify-between gap-3">
                <label htmlFor="pf-threshold" className="min-w-0 text-[11px] font-medium text-ink-2">{t("portfolio.threshold")}</label>
                <NumberInput id="pf-threshold" value={s.threshold} onChange={(threshold) => s.set({ threshold })} min={0.5} max={50} step={0.5} suffix="%" className="w-[120px] shrink-0" />
              </div>
            )}
            <div>
              <Label htmlFor="pf-bench">{t("portfolio.benchmark")}</Label>
              <TextInput id="pf-bench" value={s.benchmark} onChange={(e) => s.set({ benchmark: e.target.value.toUpperCase() })} className="num w-full" spellCheck={false} />
            </div>
            <div>
              <Label htmlFor="pf-base">{t("robust.fx.base")}</Label>
              <Select id="pf-base" value={s.baseCurrency || "auto"} onChange={(baseCurrency) => s.set({ baseCurrency })}
                options={BASE_CURRENCIES.map((c) => ({ value: c, label: c === "auto" ? t("robust.fx.auto") : c }))} />
              <p className="mt-1.5 text-[10.5px] leading-snug text-ink-3">{t("robust.fx.baseHint")}</p>
            </div>
          </div>
        </div>
        <div className="border-t border-line p-3 text-[11px] leading-relaxed text-ink-3">
          <div className="num mb-1 flex flex-wrap items-center gap-x-1.5 text-ink-2">
            <span className="font-sans text-ink-3">{t("portfolio.period")}</span>
            <span>{tf === "1wk" ? "1W" : "1D"}</span>
            <span className="text-ink-3">·</span>
            <span>{config.start || "…"}</span>
            <span className="text-ink-3">→</span>
            <span>{config.end || "…"}</span>
          </div>
          {t("portfolio.note")}
        </div>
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
                {r.fx && <span aria-hidden>·</span>}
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
                    <Line key={sym} dataKey={`c${i}`} name={sym} stroke={seriesColor(i + 1)} strokeWidth={1} strokeOpacity={0.7} dot={false} animationDuration={800} connectNulls />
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
                      <div key={j} className="cell-in num flex h-8 items-center justify-center rounded-[2px] text-[10px] text-ink" style={{ background: corrColor(v), color: corrText(v), animationDelay: `${(i + j) * 30}ms` }}>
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
                          <span className="h-2.5 w-2.5 shrink-0 rounded-sm" style={{ background: seriesColor(i + 1) }} />
                          <span className="num font-medium whitespace-nowrap text-ink">{c.symbol}</span>
                        </span>
                      </td>
                      <td className="num px-3 py-1.5 text-right text-ink">{fmt.pct(c.avg_weight_pct, 1, false)}</td>
                      <td className="num px-3 py-1.5 text-right text-ink-2">{fmt.pct(c.risk_contribution_pct, 1, false)}</td>
                      <td className={clsx("num px-3 py-1.5 text-right", c.return_contribution_pct >= 0 ? "text-pos" : "text-neg")}>{fmt.pct(c.return_contribution_pct, 2)}</td>
                      <td className={clsx("num px-3 py-1.5 text-right", c.total_return_pct >= 0 ? "text-pos" : "text-neg")}>{fmt.pct(c.total_return_pct, 1)}</td>
                      <td className="num px-3 py-1.5 text-right text-ink-2">{fmt.pct(c.volatility_pct, 1, false)}</td>
                      <td className="num px-3 py-1.5 text-right text-ink-2">{fmt.pct(c.max_drawdown_pct, 1, false)}</td>
                      <td className="num px-3 py-1.5 text-right text-ink-2">{fmt.num(c.sharpe)}</td>
                      <FxCell conv={fxBySymbol[symbolKey(c.symbol)]} />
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
