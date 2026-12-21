import clsx from "clsx";
import { ScanSearch } from "lucide-react";
import { motion } from "motion/react";
import { useCallback, useEffect, useState } from "react";
import { useT } from "../../i18n";
import { api } from "../../lib/api";
import { fmt } from "../../lib/format";
import type { CachedSeries, InfoFinding, QualityIssue, QualityReport, StructuralIssue } from "../../lib/types";
import { Button } from "../ui/Button";
import { NumberInput } from "../ui/Field";
import { Badge, Skeleton } from "../ui/Misc";
import { Dialog } from "../ui/Overlay";

const STRUCTURAL: StructuralIssue[] = ["duplicates", "unsorted", "missing", "non_positive", "ohlc_inconsistent"];
const INFORMATIONAL: InfoFinding[] = ["extreme_moves", "gaps"];

/** Integrity report of one cached series (duplicates, NaN, OHLC, bad ticks, gaps; UTC timestamps). */
export function QualityInspector({ series, onClose }: { series: CachedSeries | null; onClose: () => void }) {
  const { t, tx } = useT();
  const [report, setReport] = useState<QualityReport | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [sigma, setSigma] = useState(12);
  const [loading, setLoading] = useState(false);

  const run = useCallback(
    async (s: CachedSeries, threshold: number) => {
      setLoading(true);
      setError(null);
      try {
        setReport(await api.quality(s.key ?? s.symbol, s.timeframe, threshold));
      } catch (e) {
        setError((e as Error).message);
      } finally {
        setLoading(false);
      }
    },
    [],
  );

  useEffect(() => {
    setReport(null);
    if (series) void run(series, sigma);
  }, [series, run]);

  const intraday = !!series && series.timeframe !== "1d" && series.timeframe !== "1wk";
  return (
    <Dialog
      width={540}
      open={!!series}
      onClose={onClose}
      title={
        series ? (
          <span className="flex items-center gap-2">
            <ScanSearch className="h-4 w-4 text-ink-3" /> {t("robust.quality.title")} · <span className="num">{series.symbol}</span>
            <span className="num text-ink-3">{series.timeframe}</span>
          </span>
        ) : (
          ""
        )
      }
      footer={
        <>
          <span className="mr-auto flex items-center gap-1.5 text-[11px] text-ink-2" title={t("robust.quality.sigmaHint")}>
            {t("robust.quality.sigma")}
            <NumberInput value={sigma} onChange={setSigma} min={2} max={50} step={1} suffix="σ" className="w-[70px]" />
          </span>
          <Button size="sm" variant="ghost" onClick={() => series && run(series, sigma)} loading={loading}>
            {t("robust.quality.rerun")}
          </Button>
          <Button size="sm" variant="primary" onClick={onClose}>
            {t("robust.quality.close")}
          </Button>
        </>
      }
    >
      {error ? (
        <p className="text-xs text-neg">{error}</p>
      ) : !report ? (
        <div className="space-y-2">
          {Array.from({ length: 6 }).map((_, i) => (
            <Skeleton key={i} className="h-6" />
          ))}
        </div>
      ) : (
        <div className="space-y-3 text-xs" data-selectable>
          <div className="flex flex-wrap items-center gap-1.5">
            <Badge tone={report.severity === "error" ? "neg" : "neutral"}>{tx(`robust.quality.severity.${report.severity}`, report.severity)}</Badge>
            <Badge>{tx(`robust.quality.calendar.${report.calendar}`, report.calendar)}</Badge>
            {report.adjustment === "price_return" && <Badge>{t("robust.adjustment.modes.price_return")}</Badge>}
          </div>
          <dl className="grid grid-cols-2 gap-x-4 gap-y-1">
            <dt className="text-ink-3">{t("robust.quality.rows")}</dt>
            <dd className="num text-right text-ink">{fmt.int(report.rows)}</dd>
            <dt className="text-ink-3">{t("robust.quality.range")}</dt>
            <dd className="num text-right text-ink-2">
              {fmt.date(report.first_ts, intraday)} → {fmt.date(report.last_ts, intraday)}
            </dd>
            <dt className="text-ink-3">{t("robust.quality.timezone")}</dt>
            <dd className="num text-right text-ink-2">{report.timezone}</dd>
            <dt className="text-ink-3">{t("robust.quality.maxGap")}</dt>
            <dd className="num text-right text-ink-2">{t("robust.quality.days", { n: fmt.num(report.max_gap_days, 1) })}</dd>
          </dl>
          <FindingsTable
            title={t("robust.quality.structural")}
            kinds={STRUCTURAL}
            counts={report.issues}
            samples={report.samples}
            intraday={intraday}
            tone="neg"
          />
          <FindingsTable
            title={t("robust.quality.informational")}
            kinds={INFORMATIONAL}
            counts={report.informational}
            samples={report.samples}
            intraday={intraday}
            tone="muted"
          />
          <p className="text-[10.5px] leading-relaxed text-ink-3">{t("robust.quality.extremeHint")}</p>
          {report.total === 0 && <p className="text-ink-3">{t("robust.quality.none")}</p>}
          <p className="text-[10.5px] leading-relaxed text-ink-3">{t("robust.quality.utcNote")}</p>
        </div>
      )}
    </Dialog>
  );
}

function FindingsTable<K extends QualityIssue>({ title, kinds, counts, samples, intraday, tone }: { title: string; kinds: K[]; counts: Partial<Record<K, number>>; samples: Partial<Record<QualityIssue, number[]>>; intraday: boolean; tone: "neg" | "muted" }) {
  const { tx } = useT();
  return (
    <section>
      <h4 className="eyebrow mb-1 font-semibold">{title}</h4>
      <table className="w-full">
        <tbody className="divide-y divide-line/70">
          {kinds.map((k, i) => {
            const n = counts[k] ?? 0;
            const list = samples[k] ?? [];
            return (
              <motion.tr key={k} initial={{ opacity: 0 }} animate={{ opacity: 1 }} transition={{ delay: i * 0.03 }}>
                <td className="py-1.5 text-ink-2">{tx(`robust.quality.issues.${k}`, k)}</td>
                <td className="num py-1.5 pl-2 text-[10.5px] text-ink-3">{list.length ? list.map((ts) => fmt.date(ts, intraday)).join(", ") : ""}</td>
                <td className={clsx("num py-1.5 text-right font-medium", n === 0 ? "text-ink-3" : tone === "neg" ? "text-neg" : "text-ink-2")}>{fmt.int(n)}</td>
              </motion.tr>
            );
          })}
        </tbody>
      </table>
    </section>
  );
}
