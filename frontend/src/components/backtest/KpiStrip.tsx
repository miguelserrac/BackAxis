import clsx from "clsx";
import { memo } from "react";
import { fmt } from "../../lib/format";
import type { Metrics } from "../../lib/types";
import { Skeleton } from "../ui/Misc";

interface Kpi {
  label: string;
  value: string;
  sub?: string;
  tone: "pos" | "neg" | "neutral";
  hint: string;
}

function build(m: Metrics): Kpi[] {
  const t = (v: number | null | undefined, band = 0) => (v === null || v === undefined ? "neutral" : v > band ? "pos" : v < -band ? "neg" : "neutral");
  return [
    { label: "Return", value: fmt.pct(m.total_return_pct), sub: fmt.money(m.net_profit, 0), tone: t(m.total_return_pct), hint: "Net return after commissions and slippage" },
    { label: "CAGR", value: fmt.pct(m.cagr_pct), sub: `${fmt.num(m.years, 1)} years`, tone: t(m.cagr_pct), hint: "Compound annual growth rate" },
    { label: "Buy & Hold", value: fmt.pct(m.benchmark_return_pct), sub: `CAGR ${fmt.pct(m.benchmark_cagr_pct, 1)}`, tone: t(m.benchmark_return_pct), hint: "Passive benchmark on the same asset and period" },
    { label: "Alpha", value: fmt.pct(m.alpha_pct), sub: m.beta !== null ? `β ${fmt.num(m.beta)}` : undefined, tone: t(m.alpha_pct), hint: "Strategy total return minus Buy & Hold total return" },
    { label: "Max DD", value: fmt.pct(m.max_drawdown_pct, 2, false), sub: `B&H ${fmt.pct(m.benchmark_max_drawdown_pct, 1, false)}`, tone: m.max_drawdown_pct < -20 ? "neg" : "neutral", hint: "Largest peak-to-trough equity decline" },
    { label: "Sharpe", value: fmt.num(m.sharpe), sub: `B&H ${fmt.num(m.benchmark_sharpe)}`, tone: t(m.sharpe !== null ? m.sharpe - 0.5 : null), hint: "Annualized mean return / volatility (rf = 0)" },
    { label: "Sortino", value: fmt.num(m.sortino), sub: m.calmar !== null ? `Calmar ${fmt.num(m.calmar)}` : undefined, tone: t(m.sortino !== null ? m.sortino - 0.5 : null), hint: "Annualized mean return / downside deviation" },
    { label: "Win rate", value: fmt.pct(m.win_rate_pct, 1, false), sub: `${m.winning_trades}W · ${m.losing_trades}L`, tone: m.win_rate_pct === null ? "neutral" : m.win_rate_pct >= 50 ? "pos" : "neutral", hint: "Share of trades with positive net P&L" },
    { label: "Profit factor", value: m.profit_factor === null ? (m.total_trades ? "∞" : "—") : fmt.num(m.profit_factor), sub: `Exp. ${fmt.money(m.expectancy, 0)}`, tone: m.profit_factor === null ? "neutral" : m.profit_factor >= 1 ? "pos" : "neg", hint: "Gross profit / gross loss" },
    { label: "Trades", value: fmt.int(m.total_trades), sub: m.avg_duration_days !== null ? `avg ${fmt.num(m.avg_duration_days, 1)} d` : undefined, tone: "neutral", hint: "Closed round trips and average holding time" },
  ];
}

function KpiStripImpl({ metrics, loading }: { metrics: Metrics | null; loading: boolean }) {
  if (!loading && !metrics) {
    return (
      <div className="grid grid-cols-5 gap-2 xl:grid-cols-10">
        {["Return", "CAGR", "Buy & Hold", "Alpha", "Max DD", "Sharpe", "Sortino", "Win rate", "Profit factor", "Trades"].map((l) => (
          <div key={l} className="panel px-2.5 py-2">
            <div className="truncate text-[10.5px] font-medium text-ink-3">{l}</div>
            <div className="num mt-0.5 text-[15px] leading-6 font-semibold text-ink-3/60 2xl:text-[17px]">—</div>
            <div className="text-[10.5px]">&nbsp;</div>
          </div>
        ))}
      </div>
    );
  }
  if (loading || !metrics) {
    return (
      <div className="grid grid-cols-5 gap-2 xl:grid-cols-10">
        {Array.from({ length: 10 }).map((_, i) => (
          <div key={i} className="panel p-2.5">
            <Skeleton className="mb-2 h-2.5 w-16" />
            <Skeleton className="mb-1.5 h-5 w-20" />
            <Skeleton className="h-2.5 w-12" />
          </div>
        ))}
      </div>
    );
  }
  return (
    <div className="grid grid-cols-5 gap-2 xl:grid-cols-10">
      {build(metrics).map((k) => (
        <div key={k.label} title={k.hint} className="panel animate-in group relative overflow-hidden px-2.5 py-2 transition-shadow hover:shadow-[var(--shadow-lg)]">
          <span
            className={clsx(
              "absolute inset-x-0 top-0 h-[2px] opacity-80",
              k.tone === "pos" ? "bg-pos" : k.tone === "neg" ? "bg-neg" : "bg-transparent",
            )}
          />
          <div className="truncate text-[10.5px] font-medium text-ink-3">{k.label}</div>
          <div className={clsx("num mt-0.5 truncate text-[15px] leading-6 font-semibold 2xl:text-[17px]", k.tone === "pos" ? "text-pos" : k.tone === "neg" ? "text-neg" : "text-ink")}>
            {k.value}
          </div>
          <div className="num truncate text-[10.5px] text-ink-3">{k.sub ?? "\u00a0"}</div>
        </div>
      ))}
    </div>
  );
}

export const KpiStrip = memo(KpiStripImpl);
