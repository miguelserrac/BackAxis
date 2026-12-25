/**
 * Self-contained HTML tearsheet (inline CSS + SVG, no external assets), designed
 * to be printed or saved as PDF from any browser. Editorial, monochrome layout
 * using the active accent color for the strategy curve.
 */
import { i18n } from "../i18n";
import { assumptionRows, noteTexts } from "./assumptions";
import { resolveAccent, useAppearance } from "./appearance";
import { crisisDates, crisisSummary } from "./crises";
import { fmt } from "./format";
import { costCase, costVerdict, robustnessTests } from "./robustness";
import type { BacktestResult, RobustResults } from "./types";

const esc = (s: unknown) => String(s ?? "").replace(/[&<>"]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" })[c]!);

function downsample(n: number, max = 700): number[] {
  const step = Math.max(1, Math.ceil(n / max));
  const idx: number[] = [];
  for (let i = 0; i < n; i += step) idx.push(i);
  if (idx[idx.length - 1] !== n - 1) idx.push(n - 1);
  return idx;
}

function lineChart(series: { values: number[]; color: string; dash?: boolean; fill?: boolean }[], times: number[], w = 760, h = 220, pct = false): string {
  const idx = downsample(times.length);
  const all = series.flatMap((s) => idx.map((i) => s.values[i])).filter((v) => Number.isFinite(v));
  if (!all.length) return "";
  let lo = Math.min(...all);
  let hi = Math.max(...all);
  if (lo === hi) [lo, hi] = [lo - 1, hi + 1];
  const pad = { l: 56, r: 8, t: 8, b: 22 };
  const x = (k: number) => pad.l + (k / (idx.length - 1 || 1)) * (w - pad.l - pad.r);
  const y = (v: number) => pad.t + (1 - (v - lo) / (hi - lo)) * (h - pad.t - pad.b);
  const ticks = Array.from({ length: 5 }, (_, i) => lo + ((hi - lo) * i) / 4);
  const years: string[] = [];
  let lastYear = "";
  idx.forEach((i, k) => {
    const yr = new Date(times[i] * 1000).getUTCFullYear().toString();
    if (yr !== lastYear && k > 0) years.push(`<text x="${x(k).toFixed(1)}" y="${h - 6}" class="ax" text-anchor="middle">${yr}</text>`);
    lastYear = yr;
  });
  const paths = series
    .map((s) => {
      const d = idx.map((i, k) => `${k ? "L" : "M"}${x(k).toFixed(1)},${y(s.values[i]).toFixed(1)}`).join("");
      const area = s.fill ? `<path d="${d}L${x(idx.length - 1).toFixed(1)},${y(Math.max(lo, Math.min(hi, 0 > lo ? 0 : lo))).toFixed(1)}L${x(0).toFixed(1)},${y(Math.max(lo, Math.min(hi, 0 > lo ? 0 : lo))).toFixed(1)}Z" fill="${s.color}" opacity="0.12"/>` : "";
      return `${area}<path d="${d}" fill="none" stroke="${s.color}" stroke-width="${s.dash ? 1 : 1.6}" ${s.dash ? 'stroke-dasharray="4 3"' : ""}/>`;
    })
    .join("");
  return `<svg viewBox="0 0 ${w} ${h}" class="chart">${ticks
    .map((v) => `<line x1="${pad.l}" x2="${w - pad.r}" y1="${y(v).toFixed(1)}" y2="${y(v).toFixed(1)}" class="grid"/><text x="${pad.l - 6}" y="${(y(v) + 3).toFixed(1)}" class="ax" text-anchor="end">${esc(pct ? fmt.pct(v, 0, false) : fmt.compact(v))}</text>`)
    .join("")}${years.join("")}${paths}</svg>`;
}

const tone = (v: number | null) => (v === null ? "mut" : v >= 0 ? "pos" : "neg");

function crisisSection(r: BacktestResult): string {
  const { t } = i18n();
  if (!r.crises?.length) return "";
  const rows = r.crises.map((c) => {
    const cells = [c.strategy, c.benchmark].map((x) => `<td class="${tone(x.return_pct)}">${esc(fmt.pct(x.return_pct, 1))}</td><td>${esc(fmt.pct(x.max_drawdown_pct, 1, false))}</td>`);
    return `<tr><td>${esc(t(`crises.names.${c.id}`))} · ${esc(crisisDates(c))}</td>${cells.join("")}</tr>`;
  });
  const head = (["period", "strategy", "strategyDd", "bh", "bhDd"] as const).map((c) => `<th>${esc(t(`crises.cols.${c}`))}</th>`);
  return `<h2>${esc(t("crises.title"))}</h2><p class="sub">${esc(crisisSummary(r, t))}</p><table><tr>${head.join("")}</tr>${rows.join("")}</table>`;
}

function robustnessSection(r: BacktestResult, results: RobustResults | undefined): string {
  const tr = i18n();
  const { t } = tr;
  const color = { good: "pos", caution: "warn", bad: "neg", none: "mut2", pending: "mut2" } as const;
  const rows = robustnessTests(r, results, tr).map(
    (x) => `<tr><td>${esc(t(`robustness.tests.${x.id}.name`))}</td><td class="b ${color[x.grade]}">${esc(t(`robustness.grades.${x.grade}`))}</td><td>${esc(x.text)}</td><td>${esc(t(`robustness.tests.${x.id}.limits`))}</td></tr>`,
  );
  const head = (["test", "result", "meaning", "limits"] as const).map((c) => `<th>${esc(t(`robustness.cols.${c}`))}</th>`);
  const costs = results?.costs;
  const costRows = costs?.rows.map(
    (x) => `<tr><td>${esc(costCase(x.multiplier, tr))}</td><td class="${tone(x.total_return_pct)}">${esc(fmt.pct(x.total_return_pct, 1))}</td><td>${esc(fmt.num(x.sharpe))}</td><td>${esc(fmt.pct(x.max_drawdown_pct, 1, false))}</td><td>${esc(fmt.int(x.total_trades))}</td></tr>`,
  );
  const costHead = (["case", "ret", "sharpe", "dd", "trades"] as const).map((c) => `<th>${esc(t(`costs.cols.${c}`))}</th>`);
  return `<h2>${esc(t("robustness.title"))}</h2><table class="tests"><tr>${head.join("")}</tr>${rows.join("")}</table>
<p class="sub" style="margin-top:10px;font-size:10.5px">${esc(t("robustness.note"))}</p>
${costs ? `<h2>${esc(t("costs.title"))}</h2><p class="sub">${esc(costVerdict(costs, tr))}</p>${costRows?.length ? `<table><tr>${costHead.join("")}</tr>${costRows.join("")}</table>` : ""}` : ""}`;
}

export function buildTearsheet(r: BacktestResult, results?: RobustResults): string {
  const tr = i18n();
  const { t, tx, arr, strategyName, param, option, lang } = tr;
  const assumptions = assumptionRows(r, tr);
  const notes = noteTexts(r.notes, tr);
  const ap = useAppearance.getState();
  const accent = resolveAccent(ap.accent, ap.custom, "light"); // reports are always printed on white
  const m = r.metrics;
  const req = r.request;
  const name = strategyName(r.strategy.id, r.strategy.name);
  const kpis: [string, string][] = [
    [t("kpi.return"), fmt.pct(m.total_return_pct)],
    [t("kpi.cagr"), fmt.pct(m.cagr_pct)],
    [t("kpi.buyHold"), fmt.pct(m.benchmark_return_pct)],
    [t("kpi.alpha"), fmt.pct(m.alpha_pct)],
    [t("kpi.maxDD"), fmt.pct(m.max_drawdown_pct, 2, false)],
    [t("kpi.sharpe"), fmt.num(m.sharpe)],
    [t("kpi.sortino"), fmt.num(m.sortino)],
    [t("metrics.calmar"), fmt.num(m.calmar)],
    [t("kpi.winRate"), fmt.pct(m.win_rate_pct, 1, false)],
    [t("kpi.profitFactor"), fmt.num(m.profit_factor)],
    [t("metricsPro.sqn"), fmt.num(m.sqn)],
    [t("kpi.trades"), fmt.int(m.total_trades)],
  ];
  const params = Object.entries(req.params).map(([k, v]) => [param(r.strategy.id, k, k), typeof v === "string" ? option(v) : String(v)]);
  const rules: [string, string][] = [
    [t("risk.direction"), tx(`risk.directions.${req.direction ?? "long"}`, "")],
    [t("risk.orderType"), tx(`risk.orders.${req.order_type ?? "market"}`, "")],
    [t("risk.sizing"), tx(`risk.sizingModes.${req.sizing ?? "percent"}`, "")],
    [t("risk.taker"), `${fmt.num(req.commission_pct, 3)}%`],
    [t("risk.spread"), `${fmt.num(req.spread_pct ?? 0, 3)}%`],
    [t("risk.slippage"), req.slippage_mode === "atr" ? `${fmt.num(req.slippage_atr ?? 0, 2)} × ATR` : `${fmt.num(req.slippage_pct, 3)}%`],
    [t("risk.stopLoss"), req.stop_atr ? `${req.stop_atr} × ATR` : req.stop_loss_pct ? `${req.stop_loss_pct}%` : "—"],
    [t("risk.takeProfit"), req.take_profit_pct ? `${req.take_profit_pct}%` : "—"],
    [t("risk.trailing"), req.trailing_atr ? `${req.trailing_atr} × ATR` : req.trailing_stop_pct ? `${req.trailing_stop_pct}%` : "—"],
    [t("risk.breakeven"), req.breakeven_trigger_r ? `${req.breakeven_trigger_r} R` : req.breakeven_trigger_pct ? `${req.breakeven_trigger_pct}%` : "—"],
    [t("risk.maxDd"), req.max_dd_limit_pct ? `${req.max_dd_limit_pct}%` : "—"],
    [t("metricsPro.annualization"), fmt.num(r.annualization.periods_per_year, 0)],
  ];
  const months = arr("tearsheet.months");
  const monthly = r.analytics.monthly
    .map((row) => `<tr><td class="b">${row.year}</td>${row.months.map((v) => `<td class="${v === null ? "mut" : v >= 0 ? "pos" : "neg"}">${v === null ? "·" : fmt.num(v, 1)}</td>`).join("")}<td class="b ${(row.total ?? 0) >= 0 ? "pos" : "neg"}">${fmt.pct(row.total, 1)}</td></tr>`)
    .join("");
  const intraday = req.timeframe !== "1d" && req.timeframe !== "1wk";
  const trades = r.trades
    .slice(0, 1000)
    .map(
      (x) =>
        `<tr><td>${x.id}</td><td>${x.direction === -1 ? t("tradesPro.short") : t("tradesPro.long")}</td><td>${fmt.date(x.entry_time, intraday)}</td><td>${fmt.price(x.entry_price)}</td><td>${fmt.date(x.exit_time, intraday)}</td><td>${fmt.price(x.exit_price)}</td><td class="${x.pnl >= 0 ? "pos" : "neg"}">${fmt.money(x.pnl)}</td><td class="${x.pnl >= 0 ? "pos" : "neg"}">${fmt.pct(x.return_pct)}</td><td>${x.r_multiple === null ? "—" : fmt.num(x.r_multiple)}</td><td>${esc(tx(`tradesPro.reasons.${x.exit_reason}`, tx(`trades.reasons.${x.exit_reason}`, x.exit_reason)))}</td></tr>`,
    )
    .join("");
  const span = `${fmt.date(r.candles.t[0])} → ${fmt.date(r.candles.t[r.candles.t.length - 1])}`;

  return `<!doctype html><html lang="${lang}"><head><meta charset="utf-8"><title>${esc(req.symbol)} · ${esc(name)} · BackAxis</title>
<meta name="author" content="BackAxis">
<meta name="backaxis:intrabar-policy" content="${esc(r.intrabar?.policy ?? "conservative")}">
<meta name="backaxis:ambiguous-bars" content="${esc(r.intrabar?.ambiguous_bars ?? 0)}">
<meta name="backaxis:price-adjustment" content="${esc(r.data_status?.adjustment ?? "n/a")}">
<style>
*{box-sizing:border-box}body{margin:0;background:#f4f4f5;color:#111113;font:12px/1.45 "Inter","Segoe UI",system-ui,sans-serif}
.page{max-width:900px;margin:24px auto;background:#fff;border:1px solid #e4e4e7;padding:40px 44px}
h1{font-size:22px;margin:0 0 2px;letter-spacing:-.01em}h2{font-size:11px;letter-spacing:.06em;text-transform:uppercase;color:#71717a;margin:28px 0 8px;font-weight:600}
.sub{color:#71717a}.num,td{font-variant-numeric:tabular-nums}
.kpis{display:grid;grid-template-columns:repeat(6,1fr);gap:1px;background:#e4e4e7;border:1px solid #e4e4e7;margin-top:18px}
.kpi{background:#fff;padding:9px 10px}.kpi .l{color:#71717a;font-size:10.5px}.kpi .v{font:600 15px/1.4 "JetBrains Mono",Consolas,monospace}
table{width:100%;border-collapse:collapse}td,th{padding:4px 6px;border-bottom:1px solid #f1f1f3;text-align:right;font-family:"JetBrains Mono",Consolas,monospace;font-size:10.5px}
th{color:#71717a;font:600 10px "Inter",system-ui,sans-serif;text-transform:uppercase;letter-spacing:.04em;border-bottom:1px solid #e4e4e7}
td:first-child,th:first-child{text-align:left}.two{display:grid;grid-template-columns:1fr 1fr;gap:28px}.kv td{font-family:inherit}.kv td:last-child{font-family:"JetBrains Mono",Consolas,monospace}
.pos{color:#12784f}.neg{color:#b83a32}.mut{color:#c4c4c8}.b{font-weight:600}
.chart{width:100%;height:auto}.grid{stroke:#f1f1f3}.ax{fill:#6b6b74;font:9.5px "JetBrains Mono",Consolas,monospace}
.warn{color:#9a5b00}.mut2{color:#6b6b74}.tests td{font-family:inherit;text-align:left;font-size:11px;vertical-align:top}.tests th{text-align:left}.tests td:nth-child(2),.tests td:nth-child(4){white-space:nowrap}.tests td:nth-child(4){color:#6b6b74;font-size:10px}
.foot{margin-top:28px;padding-top:12px;border-top:1px solid #e4e4e7;color:#6b6b74;font-size:10.5px}
.print{position:fixed;top:16px;right:16px;background:${accent};color:#fff;border:0;border-radius:5px;padding:8px 14px;font:600 12px system-ui;cursor:pointer}
@media print{body{background:#fff}.page{border:0;margin:0;max-width:none;padding:0}.print{display:none}h2{break-after:avoid}tr{break-inside:avoid}}
</style></head><body>
<button class="print" onclick="window.print()">${esc(t("report.print"))}</button>
<div class="page">
<div class="sub">${esc(t("report.title"))}</div>
<h1>${esc(req.symbol)} · ${esc(name)}</h1>
<div class="sub num">${esc(req.timeframe)} · ${esc(span)} · ${esc(t("risk.capital"))} ${esc(fmt.money(req.initial_capital, 0))}</div>
<div class="kpis">${kpis.map(([l, v]) => `<div class="kpi"><div class="l">${esc(l)}</div><div class="v">${esc(v)}</div></div>`).join("")}</div>
<h2>${esc(t("report.equity"))}</h2>
${lineChart([{ values: r.benchmark, color: "#a1a1aa", dash: true }, { values: r.equity, color: accent }], r.candles.t)}
<h2>${esc(t("report.drawdown"))}</h2>
${lineChart([{ values: r.drawdown, color: "#b83a32", fill: true }], r.candles.t, 760, 120, true)}
<div class="two">
<div><h2>${esc(t("report.parameters"))}</h2><table class="kv"><tr><td>${esc(t("common.strategy"))}</td><td>${esc(name)}</td></tr>${params.map(([k, v]) => `<tr><td>${esc(k)}</td><td>${esc(v)}</td></tr>`).join("")}</table></div>
<div><h2>${esc(t("report.risk"))}</h2><table class="kv">${rules.map(([k, v]) => `<tr><td>${esc(k)}</td><td>${esc(v)}</td></tr>`).join("")}</table></div>
</div>
<h2>${esc(t("robust.assumptions"))} · ${esc(t("robust.quality.title"))}</h2>
<table class="kv">${assumptions.map(([k, v]) => `<tr><td>${esc(k)}</td><td style="font-family:inherit">${esc(v)}</td></tr>`).join("")}</table>
${(r.data_quality?.extreme_moves ?? 0) > 0 ? `<p class="sub" style="margin-top:10px;font-size:10.5px">${esc(t("robust.quality.extremeHint"))}</p>` : ""}
${notes.map((n) => `<p class="sub" style="margin-top:10px;font-size:10.5px"><b>${esc(n.title)}.</b> ${esc(n.body)}</p>`).join("")}
<h2>${esc(t("report.monthly"))}</h2>
<table><tr><th>${esc(t("tearsheet.year"))}</th>${months.map((mm) => `<th>${esc(mm)}</th>`).join("")}<th>${esc(t("tearsheet.total"))}</th></tr>${monthly}</table>
${robustnessSection(r, results)}
${crisisSection(r)}
<h2>${esc(t("report.trades"))} (${r.trades.length})</h2>
<table><tr><th>#</th><th>${esc(t("tradesPro.side"))}</th><th>${esc(t("trades.cols.entry"))}</th><th>${esc(t("trades.cols.entryPrice"))}</th><th>${esc(t("trades.cols.exit"))}</th><th>${esc(t("trades.cols.exitPrice"))}</th><th>${esc(t("trades.cols.pnl"))}</th><th>${esc(t("trades.cols.ret"))}</th><th>R</th><th>${esc(t("trades.cols.reason"))}</th></tr>${trades}</table>
<div class="foot">${esc(t("report.generated", { date: fmt.date(Date.now() / 1000, true) }))} · ${esc(t("report.disclaimer"))}<br>${esc(t("legal.disclaimer"))}</div>
</div></body></html>`;
}
