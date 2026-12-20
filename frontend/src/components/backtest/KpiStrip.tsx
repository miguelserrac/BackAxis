import clsx from "clsx";
import { motion } from "motion/react";
import { memo } from "react";
import { useT, type I18n } from "../../i18n";
import { fmt } from "../../lib/format";
import type { Metrics } from "../../lib/types";
import { AnimatedNumber } from "../ui/AnimatedNumber";
import { Skeleton } from "../ui/Misc";

type Tone = "pos" | "neg" | "neutral";

interface Kpi {
  id: string;
  label: string;
  value: number | null;
  format: (v: number | null) => string;
  sub?: string;
  tone: Tone;
  hint: string;
}

const sign = (v: number | null | undefined): Tone => (v === null || v === undefined ? "neutral" : v > 0 ? "pos" : v < 0 ? "neg" : "neutral");

function build(m: Metrics, { t }: I18n): Kpi[] {
  return [
    { id: "return", label: t("kpi.return"), value: m.total_return_pct, format: (v) => fmt.pct(v), sub: fmt.money(m.net_profit, 0), tone: sign(m.total_return_pct), hint: t("kpi.hint.return") },
    { id: "cagr", label: t("kpi.cagr"), value: m.cagr_pct, format: (v) => fmt.pct(v), sub: t("kpi.yearsSub", { n: fmt.num(m.years, 1) }), tone: sign(m.cagr_pct), hint: t("kpi.hint.cagr") },
    { id: "bh", label: t("kpi.buyHold"), value: m.benchmark_return_pct, format: (v) => fmt.pct(v), sub: t("kpi.cagrSub", { v: fmt.pct(m.benchmark_cagr_pct, 1) }), tone: sign(m.benchmark_return_pct), hint: t("kpi.hint.buyHold") },
    { id: "alpha", label: t("kpi.alpha"), value: m.alpha_pct, format: (v) => fmt.pct(v), sub: m.beta !== null ? t("kpi.beta", { v: fmt.num(m.beta) }) : undefined, tone: sign(m.alpha_pct), hint: t("kpi.hint.alpha") },
    { id: "dd", label: t("kpi.maxDD"), value: m.max_drawdown_pct, format: (v) => fmt.pct(v, 2, false), sub: t("kpi.bhSub", { v: fmt.pct(m.benchmark_max_drawdown_pct, 1, false) }), tone: "neutral", hint: t("kpi.hint.maxDD") },
    { id: "sharpe", label: t("kpi.sharpe"), value: m.sharpe, format: (v) => fmt.num(v), sub: t("kpi.bhSub", { v: fmt.num(m.benchmark_sharpe) }), tone: "neutral", hint: t("kpi.hint.sharpe") },
    { id: "sortino", label: t("kpi.sortino"), value: m.sortino, format: (v) => fmt.num(v), sub: m.calmar !== null ? t("kpi.calmar", { v: fmt.num(m.calmar) }) : undefined, tone: "neutral", hint: t("kpi.hint.sortino") },
    { id: "win", label: t("kpi.winRate"), value: m.win_rate_pct, format: (v) => fmt.pct(v, 1, false), sub: t("kpi.wl", { w: m.winning_trades, l: m.losing_trades }), tone: "neutral", hint: t("kpi.hint.winRate") },
    {
      id: "pf",
      label: t("kpi.profitFactor"),
      value: m.profit_factor,
      format: (v) => (v === null ? (m.total_trades ? "∞" : "—") : fmt.num(v)),
      sub: t("kpi.expectancy", { v: fmt.money(m.expectancy, 0) }),
      tone: "neutral",
      hint: t("kpi.hint.profitFactor"),
    },
    {
      id: "trades",
      label: t("kpi.trades"),
      value: m.total_trades,
      format: (v) => fmt.int(v === null ? null : Math.round(v)),
      sub: m.avg_duration_days !== null ? t("kpi.avgDays", { n: fmt.num(m.avg_duration_days, 1) }) : undefined,
      tone: "neutral",
      hint: t("kpi.hint.trades"),
    },
  ];
}

const LABEL_KEYS = ["return", "cagr", "buyHold", "alpha", "maxDD", "sharpe", "sortino", "winRate", "profitFactor", "trades"] as const;

/** Flat, continuous metrics band: hairline dividers, no cards, no colored borders. */
function Band({ children }: { children: React.ReactNode }) {
  return (
    <div className="@container">
      <div className="grid grid-cols-5 gap-px overflow-hidden rounded-[6px] border border-line bg-line @4xl:grid-cols-10">{children}</div>
    </div>
  );
}

const cell = "min-w-0 bg-surface-solid px-3 py-2.5 @6xl:px-3.5";

function KpiStripImpl({ metrics, loading, runKey }: { metrics: Metrics | null; loading: boolean; runKey: number }) {
  const i18n = useT();
  const { t } = i18n;

  if (loading || !metrics) {
    return (
      <Band>
        {LABEL_KEYS.map((k, i) => (
          <div key={k} className={cell}>
            <div className="truncate text-[11px] text-ink-3">{t(`kpi.${k}`)}</div>
            {loading ? (
              <>
                <Skeleton className="mt-1.5 h-[18px] w-[70%]" />
                <Skeleton className="mt-1.5 h-2.5 w-[45%]" />
              </>
            ) : (
              <>
                <div className="num mt-0.5 text-[15px] leading-6 text-ink-3/50 @6xl:text-[18px]" style={{ transitionDelay: `${i * 20}ms` }}>
                  —
                </div>
                <div className="text-[10.5px]">&nbsp;</div>
              </>
            )}
          </div>
        ))}
      </Band>
    );
  }

  return (
    <Band>
      {build(metrics, i18n).map((k, i) => (
        <motion.div
          key={`${runKey}-${k.id}`}
          title={k.hint}
          initial={{ opacity: 0, y: 6 }}
          animate={{ opacity: 1, y: 0 }}
          transition={{ duration: 0.45, delay: i * 0.035, ease: [0.22, 1, 0.36, 1] }}
          className={cell}
        >
          <div className="truncate text-[11px] text-ink-3">{k.label}</div>
          <AnimatedNumber
            value={k.value}
            format={k.format}
            runKey={runKey}
            delay={0.05 + i * 0.035}
            className={clsx(
              "num mt-0.5 block truncate text-[15px] leading-6 font-medium @6xl:text-[18px]",
              k.tone === "pos" ? "text-pos" : k.tone === "neg" ? "text-neg" : "text-ink",
            )}
          />
          <div className="num truncate text-[10.5px] text-ink-3">{k.sub ?? "\u00a0"}</div>
        </motion.div>
      ))}
    </Band>
  );
}

export const KpiStrip = memo(KpiStripImpl);
