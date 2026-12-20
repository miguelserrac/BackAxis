import clsx from "clsx";
import { GitCompareArrows, Layers, Play, Plus, Trash2, Trophy } from "lucide-react";
import { useMemo, useState } from "react";
import { CartesianGrid, Legend, Line, LineChart, ResponsiveContainer, Tooltip, XAxis, YAxis } from "recharts";
import { create } from "zustand";
import { SymbolPicker } from "../components/layout/SymbolPicker";
import { Button, IconButton } from "../components/ui/Button";
import { Segmented, Select } from "../components/ui/Field";
import { Card, EmptyState, Skeleton } from "../components/ui/Misc";
import { api } from "../lib/api";
import { fmt } from "../lib/format";
import { seriesColor } from "../lib/palette";
import type { CompareResult, Metrics, ParamValue } from "../lib/types";
import { buildRequest, resolveParams, useApp } from "../store/app";

interface RunSpec {
  id: number;
  symbol: string;
  strategy: string;
  params: Record<string, ParamValue> | null; // null → strategy defaults
}

let rid = 0;
const useCompare = create<{
  runs: RunSpec[];
  result: CompareResult | null;
  running: boolean;
  set: (p: Partial<{ runs: RunSpec[]; result: CompareResult | null; running: boolean }>) => void;
}>((set) => ({
  runs: [
    { id: ++rid, symbol: "SPY", strategy: "ma_cross", params: null },
    { id: ++rid, symbol: "SPY", strategy: "macd", params: null },
    { id: ++rid, symbol: "SPY", strategy: "donchian", params: null },
  ],
  result: null,
  running: false,
  set,
}));

const COLUMNS: { key: keyof Metrics; label: string; f: (v: number | null) => string; better: "high" | "low" | null }[] = [
  { key: "total_return_pct", label: "Return", f: (v) => fmt.pct(v), better: "high" },
  { key: "cagr_pct", label: "CAGR", f: (v) => fmt.pct(v), better: "high" },
  { key: "alpha_pct", label: "Alpha", f: (v) => fmt.pct(v), better: "high" },
  { key: "max_drawdown_pct", label: "Max DD", f: (v) => fmt.pct(v, 2, false), better: "high" },
  { key: "sharpe", label: "Sharpe", f: (v) => fmt.num(v), better: "high" },
  { key: "sortino", label: "Sortino", f: (v) => fmt.num(v), better: "high" },
  { key: "win_rate_pct", label: "Win rate", f: (v) => fmt.pct(v, 1, false), better: "high" },
  { key: "profit_factor", label: "PF", f: (v) => fmt.num(v), better: "high" },
  { key: "total_trades", label: "Trades", f: (v) => fmt.int(v), better: null },
  { key: "exposure_pct", label: "Exposure", f: (v) => fmt.pct(v, 0, false), better: null },
];

export function CompareView() {
  const { runs, result, running, set } = useCompare();
  const strategies = useApp((s) => s.strategies);
  const config = useApp((s) => s.config);
  const engine = useApp((s) => s.engine);
  const [hidden, setHidden] = useState<Set<string>>(new Set());
  const [logScale, setLogScale] = useState(true);
  const [showBench, setShowBench] = useState(true);

  const stratOptions = strategies.map((s) => ({ value: s.id, label: s.name }));
  const update = (id: number, patch: Partial<RunSpec>) => set({ runs: runs.map((r) => (r.id === id ? { ...r, ...patch } : r)) });

  const addCurrent = () =>
    set({ runs: [...runs, { id: ++rid, symbol: config.symbol, strategy: config.strategy, params: resolveParams(config, strategies) }].slice(0, 12) });
  const allStrategies = () => set({ runs: strategies.map((s) => ({ id: ++rid, symbol: config.symbol, strategy: s.id, params: null })) });
  const acrossAssets = () =>
    set({
      runs: ["SPY", "QQQ", "AAPL", "GLD", "BTC-USD"].map((symbol) => ({ id: ++rid, symbol, strategy: config.strategy, params: resolveParams(config, strategies) })),
    });

  const run = async () => {
    const { toast, log } = useApp.getState();
    set({ running: true });
    try {
      const reqs = runs.map((r) => {
        const s = strategies.find((x) => x.id === r.strategy);
        return buildRequest(config, strategies, {
          symbol: r.symbol,
          strategy: r.strategy,
          params: r.params ?? resolveParams({ ...config, params: {} }, strategies, r.strategy),
          label: `${r.symbol} · ${s?.name ?? r.strategy}`,
        });
      });
      const res = await api.compare(reqs);
      set({ result: res, running: false });
      res.runs.forEach((r) => {
        log("compare", r.log);
        if (!r.ok) log("compare", `${r.label}: ${r.error}`, "error");
      });
      const failed = res.runs.filter((r) => !r.ok).length;
      if (failed) toast({ kind: "error", title: `${failed} run(s) failed`, body: "See the execution log for details." });
    } catch (e) {
      set({ running: false });
      toast({ kind: "error", title: "Comparison failed", body: (e as Error).message });
    }
  };

  const okRuns = result?.runs.filter((r) => r.ok) ?? [];
  const best = useMemo(() => {
    const out: Partial<Record<keyof Metrics, number>> = {};
    COLUMNS.forEach((c) => {
      if (!c.better) return;
      const vals = okRuns.map((r) => r.metrics![c.key] as number | null).filter((v): v is number => v !== null);
      if (vals.length) out[c.key] = c.better === "high" ? Math.max(...vals) : Math.min(...vals);
    });
    return out;
  }, [okRuns]);

  const intraday = config.timeframe !== "1d" && config.timeframe !== "1wk";
  const colorOf = (key: string) => seriesColor(Number(key.replace(/\D/g, "")) || 0);

  return (
    <div className="flex min-h-0 min-w-0 flex-1 gap-2.5 p-2.5">
      <Card
        className="w-[380px] shrink-0"
        title={
          <>
            <Layers className="h-4 w-4 text-ink-3" /> Runs <span className="num text-xs font-normal text-ink-3">{runs.length}/12</span>
          </>
        }
        actions={
          <Button variant="primary" size="sm" icon={<Play className="h-3 w-3" fill="currentColor" />} loading={running} disabled={!runs.length || engine !== "online"} onClick={run}>
            Compare
          </Button>
        }
        bodyClass="flex flex-col"
      >
        <div className="flex flex-wrap gap-1.5 border-b border-line p-2.5">
          <Button size="sm" icon={<Plus className="h-3 w-3" />} onClick={addCurrent}>
            Current setup
          </Button>
          <Button size="sm" onClick={allStrategies}>
            All strategies · {config.symbol}
          </Button>
          <Button size="sm" onClick={acrossAssets}>
            Strategy across assets
          </Button>
        </div>
        <div className="min-h-0 flex-1 overflow-y-auto">
          {runs.map((r, i) => (
            <div key={r.id} className="flex items-center gap-2 border-b border-line px-2.5 py-2">
              <span className="h-6 w-1 shrink-0 rounded-full" style={{ background: seriesColor(i) }} />
              <SymbolPicker value={r.symbol} onChange={(symbol) => update(r.id, { symbol })} className="w-[118px] shrink-0" compact />
              <Select value={r.strategy} onChange={(strategy) => update(r.id, { strategy, params: null })} options={stratOptions} className="min-w-0 flex-1" />
              <IconButton label="Remove run" onClick={() => set({ runs: runs.filter((x) => x.id !== r.id) })}>
                <Trash2 className="h-3.5 w-3.5" />
              </IconButton>
            </div>
          ))}
          {!runs.length && <div className="p-6 text-center text-xs text-ink-3">Add runs to compare equity curves.</div>}
        </div>
        <div className="border-t border-line p-2.5 text-[11px] leading-relaxed text-ink-3">
          Uses the ribbon timeframe &amp; date range and the capital, costs and risk settings from the Backtest panel. Runs execute in parallel.
        </div>
      </Card>

      <div className="flex min-h-0 min-w-0 flex-1 flex-col gap-2.5">
        <Card
          className="min-h-0 flex-[3]"
          title={<><GitCompareArrows className="h-4 w-4 text-ink-3" /> Growth of 100</>}
          actions={
            <>
              <Segmented size="sm" value={logScale ? "log" : "lin"} onChange={(v) => setLogScale(v === "log")} options={[{ value: "lin", label: "Linear" }, { value: "log", label: "Log" }]} />
              <Segmented size="sm" value={showBench ? "on" : "off"} onChange={(v) => setShowBench(v === "on")} options={[{ value: "on", label: "B&H on" }, { value: "off", label: "B&H off" }]} />
            </>
          }
        >
          {running ? (
            <div className="h-full p-4">
              <Skeleton className="h-full w-full" />
            </div>
          ) : !result ? (
            <EmptyState icon={<GitCompareArrows className="h-5 w-5" />} title="Compare strategies and assets" body="Configure the runs on the left and press Compare to overlay normalized equity curves." />
          ) : (
            <div className="h-full p-2 pr-4">
              <ResponsiveContainer width="100%" height="100%">
                <LineChart data={result.series} margin={{ top: 8, right: 8, left: 0, bottom: 0 }}>
                  <CartesianGrid stroke="var(--chart-grid)" vertical={false} />
                  <XAxis
                    dataKey="time"
                    type="number"
                    domain={["dataMin", "dataMax"]}
                    scale="time"
                    tickFormatter={(t) => fmt.date(t).slice(0, intraday ? 10 : 7)}
                    tick={{ fontSize: 10, fill: "var(--chart-text)", fontFamily: "var(--font-mono)" }}
                    tickLine={false}
                    axisLine={{ stroke: "var(--border)" }}
                    minTickGap={48}
                  />
                  <YAxis tick={{ fontSize: 10, fill: "var(--chart-text)", fontFamily: "var(--font-mono)" }} tickLine={false} axisLine={false} width={52} domain={["auto", "auto"]} scale={logScale ? "log" : "auto"} allowDataOverflow />
                  <Tooltip
                    contentStyle={{ background: "var(--surface-solid)", border: "1px solid var(--border)", borderRadius: 8, fontSize: 11, boxShadow: "var(--shadow-lg)" }}
                    labelFormatter={(t) => fmt.date(Number(t), intraday)}
                    formatter={(v, name) => [fmt.num(Number(v)), name]}
                    itemSorter={(item) => -Number(item.value)}
                  />
                  <Legend
                    wrapperStyle={{ fontSize: 11, cursor: "pointer" }}
                    onClick={(e) => {
                      const k = String(e.dataKey);
                      setHidden((h) => {
                        const n = new Set(h);
                        if (n.has(k)) n.delete(k);
                        else n.add(k);
                        return n;
                      });
                    }}
                  />
                  {okRuns.map((r) => (
                    <Line key={r.key} type="monotone" dataKey={r.key} name={r.label} stroke={colorOf(r.key)} dot={false} strokeWidth={1.8} hide={hidden.has(r.key)} isAnimationActive={false} connectNulls />
                  ))}
                  {okRuns
                    .filter((r) => r.bench_key)
                    .map((r) => (
                      <Line key={r.bench_key} type="monotone" dataKey={r.bench_key!} name={`B&H ${r.symbol}`} stroke="var(--chart-bench)" strokeDasharray="4 3" dot={false} strokeWidth={1.2} hide={!showBench || hidden.has(r.bench_key!)} isAnimationActive={false} connectNulls />
                    ))}
                </LineChart>
              </ResponsiveContainer>
            </div>
          )}
        </Card>
        <Card className="min-h-0 flex-[2]" title={<><Trophy className="h-4 w-4 text-ink-3" /> Metrics</>} bodyClass="overflow-auto">
          {result ? (
            <table className="w-full text-xs" data-selectable>
              <thead className="sticky top-0 bg-surface-2 text-[10.5px] tracking-wide text-ink-3 uppercase">
                <tr>
                  <th className="px-3 py-2 text-left font-semibold">Run</th>
                  {COLUMNS.map((c) => (
                    <th key={c.key} className="px-3 py-2 text-right font-semibold whitespace-nowrap">
                      {c.label}
                    </th>
                  ))}
                </tr>
              </thead>
              <tbody className="divide-y divide-line/70">
                {result.runs.map((r) => (
                  <tr key={r.key} className="hover:bg-surface-2">
                    <td className="px-3 py-1.5">
                      <div className="flex items-center gap-2">
                        <span className="h-2.5 w-2.5 rounded-sm" style={{ background: colorOf(r.key) }} />
                        <span className="font-medium text-ink">{r.label}</span>
                      </div>
                    </td>
                    {r.ok
                      ? COLUMNS.map((c) => {
                          const v = r.metrics![c.key] as number | null;
                          const isBest = c.better && v !== null && best[c.key] === v && okRuns.length > 1;
                          return (
                            <td key={c.key} className={clsx("num px-3 py-1.5 text-right whitespace-nowrap", isBest ? "font-semibold text-accent" : "text-ink")}>
                              {c.f(v)}
                              {isBest && " ★"}
                            </td>
                          );
                        })
                      : (
                        <td colSpan={COLUMNS.length} className="px-3 py-1.5 text-neg">
                          {r.error}
                        </td>
                      )}
                  </tr>
                ))}
              </tbody>
            </table>
          ) : (
            <div className="p-6 text-center text-xs text-ink-3">Metrics for each run appear here, with the best value per column highlighted.</div>
          )}
        </Card>
      </div>
    </div>
  );
}
