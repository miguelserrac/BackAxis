import type { BacktestResult } from "./types";

const esc = (v: unknown) => {
  const s = String(v ?? "");
  return /[",\n]/.test(s) ? `"${s.replace(/"/g, '""')}"` : s;
};

const iso = (ts: number) => new Date(ts * 1000).toISOString().replace(".000Z", "Z");

export function tradesToCsv(r: BacktestResult): string {
  const head = [
    "id",
    "entry_time",
    "exit_time",
    "entry_price",
    "exit_price",
    "shares",
    "commission",
    "pnl",
    "return_pct",
    "bars_held",
    "exit_reason",
  ];
  const rows = r.trades.map((t) =>
    [
      t.id,
      iso(t.entry_time),
      iso(t.exit_time),
      t.entry_price.toFixed(6),
      t.exit_price.toFixed(6),
      t.shares.toFixed(8),
      t.commission.toFixed(4),
      t.pnl.toFixed(4),
      t.return_pct.toFixed(4),
      t.bars_held,
      t.exit_reason,
    ]
      .map(esc)
      .join(","),
  );
  const req = r.request;
  const meta = [
    `# BackAxis trade log`,
    `# symbol=${req.symbol} timeframe=${req.timeframe} strategy=${r.strategy.name} params=${JSON.stringify(req.params)}`,
    `# commission_pct=${req.commission_pct} slippage_pct=${req.slippage_pct} initial_capital=${req.initial_capital}`,
    `# total_return_pct=${r.metrics.total_return_pct.toFixed(4)} sharpe=${r.metrics.sharpe ?? ""} max_drawdown_pct=${r.metrics.max_drawdown_pct.toFixed(4)}`,
  ];
  return [...meta, head.join(","), ...rows].join("\n") + "\n";
}

export function equityToCsv(r: BacktestResult): string {
  const lines = ["time,close,equity,benchmark,drawdown_pct"];
  r.candles.t.forEach((t, i) => {
    lines.push([iso(t), r.candles.c[i], r.equity[i], r.benchmark[i], r.drawdown[i]].join(","));
  });
  return lines.join("\n") + "\n";
}

export function metricsToCsv(r: BacktestResult): string {
  const ib = r.intrabar;
  const q = r.data_quality;
  const meta: [string, unknown][] = [
    ["intrabar_policy", ib?.policy ?? "conservative"],
    ["intrabar_ambiguous_bars", ib?.ambiguous_bars ?? 0],
    ["intrabar_stop_first", ib?.stop_first ?? 0],
    ["intrabar_target_first", ib?.target_first ?? 0],
    ...(ib?.policy === "sub_timeframe"
      ? ([["intrabar_sub_timeframe", ib.sub_timeframe ?? ""], ["intrabar_resolved", ib.resolved ?? 0], ["intrabar_unresolved", ib.unresolved ?? 0]] as [string, unknown][])
      : []),
    ["price_adjustment", r.data_status?.adjustment ?? "n/a"],
    ["data_offline", r.data_status?.offline ? "true" : "false"],
    ["data_quality", q?.severity ?? "ok"],
    ["data_structural_errors", q?.structural_errors ?? q?.total ?? 0],
    ...Object.entries(q?.issues ?? {}).map(([k, v]) => [`data_${k}`, v] as [string, unknown]),
    ["data_extreme_moves_informational", q?.extreme_moves ?? 0],
    ["data_gaps_informational", q?.gaps ?? 0],
    ...((r.notes ?? []).map((n) => ["note", n]) as [string, unknown][]),
  ];
  return ["metric,value", ...Object.entries(r.metrics).map(([k, v]) => `${k},${v ?? ""}`), ...meta.map(([k, v]) => `${k},${v ?? ""}`)].join("\n") + "\n";
}
