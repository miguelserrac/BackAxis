import clsx from "clsx";
import { memo } from "react";
import { Bar, BarChart, Cell, ResponsiveContainer, Tooltip, XAxis, YAxis } from "recharts";
import { fmt, toneClass } from "../../lib/format";
import type { BacktestResult, Metrics } from "../../lib/types";

type Row = [string, string, string?];

function groups(m: Metrics): { title: string; rows: Row[] }[] {
  return [
    {
      title: "Returns",
      rows: [
        ["Initial capital", fmt.money(m.initial_capital)],
        ["Final equity", fmt.money(m.final_equity)],
        ["Net profit", fmt.money(m.net_profit), toneClass(m.net_profit)],
        ["Total return", fmt.pct(m.total_return_pct), toneClass(m.total_return_pct)],
        ["CAGR", fmt.pct(m.cagr_pct), toneClass(m.cagr_pct)],
        ["Exposure", fmt.pct(m.exposure_pct, 1, false)],
      ],
    },
    {
      title: "Risk",
      rows: [
        ["Max drawdown", fmt.pct(m.max_drawdown_pct, 2, false), "text-neg"],
        ["Volatility (ann.)", fmt.pct(m.volatility_pct, 2, false)],
        ["Sharpe ratio", fmt.num(m.sharpe)],
        ["Sortino ratio", fmt.num(m.sortino)],
        ["Calmar ratio", fmt.num(m.calmar)],
        ["Beta vs B&H", fmt.num(m.beta)],
      ],
    },
    {
      title: "Trades",
      rows: [
        ["Total trades", fmt.int(m.total_trades)],
        ["Win rate", fmt.pct(m.win_rate_pct, 1, false)],
        ["Profit factor", m.profit_factor === null ? (m.total_trades ? "∞" : "—") : fmt.num(m.profit_factor)],
        ["Avg trade", fmt.pct(m.avg_trade_pct), toneClass(m.avg_trade_pct)],
        ["Best / worst", `${fmt.pct(m.best_trade_pct, 1)} / ${fmt.pct(m.worst_trade_pct, 1)}`],
        ["Avg win / loss", `${fmt.money(m.avg_win, 0)} / ${fmt.money(m.avg_loss, 0)}`],
      ],
    },
    {
      title: "Execution",
      rows: [
        ["Avg duration", m.avg_duration_days === null ? "—" : `${fmt.num(m.avg_duration_days, 1)} days`],
        ["Avg bars held", fmt.num(m.avg_bars_held, 1)],
        ["Total commission", fmt.money(m.total_commission)],
        ["Expectancy / trade", fmt.money(m.expectancy), toneClass(m.expectancy)],
        ["Bars analysed", fmt.int(m.bars)],
        ["Bars per year", fmt.num(m.periods_per_year, 0)],
      ],
    },
  ];
}

function histogram(r: BacktestResult) {
  const rets = r.trades.map((t) => t.return_pct);
  if (!rets.length) return [];
  const lo = Math.floor(Math.min(...rets));
  const hi = Math.ceil(Math.max(...rets));
  const bins = Math.min(24, Math.max(6, Math.round(Math.sqrt(rets.length) * 2)));
  const w = Math.max((hi - lo) / bins, 0.25);
  const out = Array.from({ length: bins }, (_, i) => ({ x: lo + i * w, n: 0 }));
  rets.forEach((v) => {
    const i = Math.min(bins - 1, Math.max(0, Math.floor((v - lo) / w)));
    out[i].n++;
  });
  return out.map((b) => ({ label: `${b.x.toFixed(1)}%`, mid: b.x + w / 2, n: b.n }));
}

function MetricsPanelImpl({ result }: { result: BacktestResult }) {
  const hist = histogram(result);
  return (
    <div className="flex h-full min-h-0 gap-3 overflow-auto p-3" data-selectable>
      <div className="grid min-w-0 flex-[3] grid-cols-2 gap-x-6 gap-y-3 xl:grid-cols-4">
        {groups(result.metrics).map((g) => (
          <div key={g.title}>
            <div className="mb-1.5 text-[10.5px] font-semibold tracking-wide text-ink-3 uppercase">{g.title}</div>
            <div className="divide-y divide-line/70">
              {g.rows.map(([k, v, cls]) => (
                <div key={k} className="flex items-center justify-between py-1 text-xs">
                  <span className="text-ink-2">{k}</span>
                  <span className={clsx("num font-medium", cls ?? "text-ink")}>{v}</span>
                </div>
              ))}
            </div>
          </div>
        ))}
      </div>
      <div className="hidden min-w-[260px] flex-[1.2] flex-col lg:flex">
        <div className="mb-1.5 text-[10.5px] font-semibold tracking-wide text-ink-3 uppercase">Trade return distribution</div>
        <div className="min-h-0 flex-1">
          <ResponsiveContainer width="100%" height="100%">
            <BarChart data={hist} margin={{ top: 4, right: 4, left: -24, bottom: 0 }}>
              <XAxis dataKey="label" tick={{ fontSize: 9, fill: "var(--text-3)" }} interval="preserveStartEnd" tickLine={false} axisLine={{ stroke: "var(--border)" }} />
              <YAxis allowDecimals={false} tick={{ fontSize: 9, fill: "var(--text-3)" }} tickLine={false} axisLine={false} />
              <Tooltip
                cursor={{ fill: "var(--surface-3)" }}
                contentStyle={{ background: "var(--surface-solid)", border: "1px solid var(--border)", borderRadius: 8, fontSize: 11 }}
                formatter={(v) => [v, "trades"]}
              />
              <Bar dataKey="n" radius={[3, 3, 0, 0]}>
                {hist.map((b, i) => (
                  <Cell key={i} fill={b.mid >= 0 ? "var(--pos)" : "var(--neg)"} fillOpacity={0.75} />
                ))}
              </Bar>
            </BarChart>
          </ResponsiveContainer>
        </div>
      </div>
    </div>
  );
}

export const MetricsPanel = memo(MetricsPanelImpl);
