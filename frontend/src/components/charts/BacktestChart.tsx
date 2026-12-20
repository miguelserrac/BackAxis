import {
  AreaSeries,
  CandlestickSeries,
  ColorType,
  createChart,
  createSeriesMarkers,
  CrosshairMode,
  HistogramSeries,
  LineSeries,
  LineStyle,
  PriceScaleMode,
  type IChartApi,
  type ISeriesApi,
  type LineData,
  type MouseEventParams,
  type SeriesMarker,
  type Time,
  type UTCTimestamp,
} from "lightweight-charts";
import { memo, useEffect, useRef, useState } from "react";
import { currentLocale } from "../../i18n";
import { fmt } from "../../lib/format";
import type { BacktestResult } from "../../lib/types";

export interface ChartToggles {
  overlays: boolean;
  volume: boolean;
  benchmark: boolean;
  markers: boolean;
  logScale: boolean;
}

export interface ChartLabels {
  equityVsBH: string;
  equity: string;
  drawdown: string;
  strategy: string;
  bh: string;
  buyMark: string;
}

interface Props {
  result: BacktestResult;
  /** Changes whenever theme, accent or language change, forcing a rebuild with fresh colors. */
  styleKey: string;
  labels: ChartLabels;
  toggles: ChartToggles;
  focus: { from: number; to: number } | null;
}

const cssVar = (name: string) => getComputedStyle(document.documentElement).getPropertyValue(name).trim();

/** Overlay colors arrive from the engine as semantic tokens (ind1, ind2, muted, pos, neg). */
const TOKENS: Record<string, string> = { ind1: "--ind-1", ind2: "--ind-2", muted: "--ind-muted", pos: "--pos", neg: "--neg", accent: "--accent" };
export const tokenColor = (c: string) => (TOKENS[c] ? cssVar(TOKENS[c]) : c);

function withAlpha(hex: string, alpha: number) {
  const h = hex.replace("#", "");
  if (h.length !== 6) return hex;
  const n = parseInt(h, 16);
  return `rgba(${(n >> 16) & 255}, ${(n >> 8) & 255}, ${n & 255}, ${alpha})`;
}

function lineData(times: number[], values: (number | null)[]): LineData<Time>[] {
  const out: LineData<Time>[] = [];
  for (let i = 0; i < times.length; i++) {
    const v = values[i];
    if (v !== null && v !== undefined && Number.isFinite(v)) out.push({ time: times[i] as UTCTimestamp, value: v });
  }
  return out;
}

interface LegendState {
  idx: number;
}

interface PaneLabel {
  title: string;
  top: number;
}

function BacktestChartImpl({ result, styleKey, labels, toggles, focus }: Props) {
  const hostRef = useRef<HTMLDivElement>(null);
  const chartRef = useRef<IChartApi | null>(null);
  const [legend, setLegend] = useState<LegendState | null>(null);
  const [paneLabels, setPaneLabels] = useState<PaneLabel[]>([]);

  useEffect(() => {
    const host = hostRef.current;
    if (!host) return;

    const c = result.candles;
    const t = c.t;
    const intraday = result.request.timeframe !== "1d" && result.request.timeframe !== "1wk";
    const colors = {
      text: cssVar("--chart-text"),
      grid: cssVar("--chart-grid"),
      border: cssVar("--border"),
      accent: cssVar("--accent"),
      pos: cssVar("--pos"),
      neg: cssVar("--neg"),
      up: cssVar("--candle-up"),
      down: cssVar("--candle-down"),
      bench: cssVar("--chart-bench"),
      contrast: cssVar("--accent-contrast"),
    };

    const chart = createChart(host, {
      autoSize: true,
      layout: {
        background: { type: ColorType.Solid, color: "transparent" },
        textColor: colors.text,
        fontFamily: "'JetBrains Mono Variable', Consolas, monospace",
        fontSize: 10.5,
        attributionLogo: false,
        panes: { separatorColor: colors.border, separatorHoverColor: withAlpha(colors.accent, 0.25), enableResize: true },
      },
      grid: { vertLines: { color: colors.grid }, horzLines: { color: colors.grid } },
      localization: { locale: currentLocale() },
      rightPriceScale: { borderColor: colors.border, minimumWidth: 72 },
      timeScale: { borderColor: colors.border, timeVisible: intraday, secondsVisible: false, rightOffset: 3 },
      crosshair: {
        mode: CrosshairMode.Normal,
        vertLine: { color: withAlpha(colors.text, 0.5), labelBackgroundColor: colors.accent, style: LineStyle.Dashed },
        horzLine: { color: withAlpha(colors.text, 0.5), labelBackgroundColor: colors.accent, style: LineStyle.Dashed },
      },
    });
    chartRef.current = chart;

    // ---------------------------------------------------------------- pane 0: price
    const candles = chart.addSeries(CandlestickSeries, {
      upColor: colors.up,
      downColor: colors.down,
      borderUpColor: colors.up,
      borderDownColor: colors.down,
      wickUpColor: withAlpha(colors.up, 0.75),
      wickDownColor: withAlpha(colors.down, 0.75),
      priceLineVisible: false,
      priceFormat: { type: "custom", formatter: (v: number) => fmt.price(v), minMove: 0.0001 },
    });
    candles.setData(t.map((time, i) => ({ time: time as UTCTimestamp, open: c.o[i], high: c.h[i], low: c.l[i], close: c.c[i] })));
    if (toggles.logScale) chart.priceScale("right", 0).applyOptions({ mode: PriceScaleMode.Logarithmic });

    if (toggles.volume && c.v.some((v) => v > 0)) {
      const vol = chart.addSeries(HistogramSeries, { priceScaleId: "vol", priceFormat: { type: "volume" }, lastValueVisible: false, priceLineVisible: false });
      vol.priceScale().applyOptions({ scaleMargins: { top: 0.82, bottom: 0 } });
      vol.setData(
        t.map((time, i) => ({
          time: time as UTCTimestamp,
          value: c.v[i],
          color: c.c[i] >= c.o[i] ? withAlpha(colors.up, 0.2) : withAlpha(colors.down, 0.2),
        })),
      );
    }

    if (toggles.overlays) {
      for (const o of result.overlays) {
        const s = chart.addSeries(LineSeries, {
          priceFormat: { type: "custom", formatter: (v: number) => fmt.price(v), minMove: 0.0001 },
          color: tokenColor(o.color),
          lineWidth: 1,
          lineStyle: o.style === "dashed" ? LineStyle.Dashed : LineStyle.Solid,
          priceLineVisible: false,
          lastValueVisible: false,
          crosshairMarkerVisible: false,
        });
        s.setData(lineData(t, o.values));
      }
    }

    if (toggles.markers && result.trades.length) {
      const showText = result.trades.length <= 30;
      const markers: SeriesMarker<Time>[] = [];
      for (const tr of result.trades) {
        markers.push({ time: tr.entry_time as UTCTimestamp, position: "belowBar", shape: "arrowUp", color: colors.accent, text: showText ? labels.buyMark : undefined, size: 1 });
        markers.push({
          time: tr.exit_time as UTCTimestamp,
          position: "aboveBar",
          shape: "arrowDown",
          color: tr.pnl >= 0 ? colors.pos : colors.neg,
          text: showText ? fmt.pct(tr.return_pct, 1) : undefined,
          size: 1,
        });
      }
      markers.sort((a, b) => (a.time as number) - (b.time as number));
      createSeriesMarkers(candles, markers);
    }

    // -------------------------------------------------------------- oscillator pane
    let pane = 1;
    const paneTitles: string[] = [`${result.request.symbol} · ${result.request.timeframe}`];
    if (result.oscillator) {
      const osc = result.oscillator;
      if (osc.histogram) {
        const h = chart.addSeries(HistogramSeries, { priceLineVisible: false, lastValueVisible: false }, pane);
        h.setData(
          t.flatMap((time, i) => {
            const v = osc.histogram![i];
            return v === null ? [] : [{ time: time as UTCTimestamp, value: v, color: v >= 0 ? withAlpha(colors.pos, 0.45) : withAlpha(colors.neg, 0.45) }];
          }),
        );
      }
      let first: ISeriesApi<"Line"> | null = null;
      for (const ln of osc.lines) {
        const s = chart.addSeries(
          LineSeries,
          { color: tokenColor(ln.color), lineWidth: 1, priceLineVisible: false, lastValueVisible: true, priceFormat: { type: "custom", formatter: (v: number) => fmt.num(v) } },
          pane,
        );
        s.setData(lineData(t, ln.values));
        first ??= s;
      }
      osc.levels.forEach((lvl) => first?.createPriceLine({ price: lvl, color: colors.bench, lineStyle: LineStyle.Dotted, lineWidth: 1, axisLabelVisible: false }));
      paneTitles.push(osc.name);
      pane++;
    }

    // ------------------------------------------------------------------ equity pane
    const eqPane = pane++;
    const eq = chart.addSeries(
      AreaSeries,
      {
        lineColor: colors.accent,
        lineWidth: 2,
        topColor: withAlpha(colors.accent, 0.12),
        bottomColor: withAlpha(colors.accent, 0.0),
        priceLineVisible: false,
        priceFormat: { type: "custom", formatter: (v: number) => fmt.compact(v) },
      },
      eqPane,
    );
    eq.setData(lineData(t, result.equity));
    eq.createPriceLine({ price: result.request.initial_capital, color: colors.bench, lineStyle: LineStyle.Dotted, lineWidth: 1, axisLabelVisible: false });
    if (toggles.benchmark) {
      const bh = chart.addSeries(
        LineSeries,
        { color: colors.bench, lineWidth: 1, lineStyle: LineStyle.Dashed, priceLineVisible: false, lastValueVisible: true, crosshairMarkerVisible: false, priceFormat: { type: "custom", formatter: (v: number) => fmt.compact(v) } },
        eqPane,
      );
      bh.setData(lineData(t, result.benchmark));
    }
    if (toggles.logScale) chart.priceScale("right", eqPane).applyOptions({ mode: PriceScaleMode.Logarithmic });
    paneTitles.push(toggles.benchmark ? labels.equityVsBH : labels.equity);

    // ---------------------------------------------------------------- drawdown pane
    const ddPane = pane++;
    const dd = chart.addSeries(
      AreaSeries,
      {
        lineColor: colors.neg,
        lineWidth: 1,
        topColor: withAlpha(colors.neg, 0.02),
        bottomColor: withAlpha(colors.neg, 0.28),
        invertFilledArea: false,
        priceLineVisible: false,
        priceFormat: { type: "custom", formatter: (v: number) => fmt.pct(v, 1, false) },
      },
      ddPane,
    );
    dd.setData(lineData(t, result.drawdown));
    if (toggles.benchmark) {
      const bdd = chart.addSeries(LineSeries, { color: colors.bench, lineWidth: 1, lineStyle: LineStyle.Dotted, priceLineVisible: false, lastValueVisible: false, crosshairMarkerVisible: false, priceFormat: { type: "custom", formatter: (v: number) => fmt.pct(v, 1, false) } }, ddPane);
      bdd.setData(lineData(t, result.benchmark_drawdown));
    }
    paneTitles.push(labels.drawdown);

    // Pane proportions
    const panes = chart.panes();
    const factors = result.oscillator ? [0.46, 0.16, 0.24, 0.14] : [0.56, 0.28, 0.16];
    panes.forEach((p, i) => p.setStretchFactor(factors[i] ?? 0.15));

    chart.timeScale().fitContent();

    // Pane label positions (top offset of each pane)
    const updateLabels = () => {
      let top = 0;
      const ls: PaneLabel[] = [];
      chart.panes().forEach((p, i) => {
        ls.push({ title: paneTitles[i] ?? "", top });
        top += p.getHeight() + 1;
      });
      setPaneLabels((prev) => (prev.length === ls.length && prev.every((l, i) => l.top === ls[i].top && l.title === ls[i].title) ? prev : ls));
    };
    const ro = new ResizeObserver(() => requestAnimationFrame(updateLabels));
    ro.observe(host);
    requestAnimationFrame(updateLabels);

    let raf = 0;
    const onMove = (param: MouseEventParams<Time>) => {
      cancelAnimationFrame(raf);
      raf = requestAnimationFrame(() => {
        updateLabels();
        if (param.time === undefined || param.logical === undefined) {
          setLegend(null);
          return;
        }
        const idx = Math.max(0, Math.min(t.length - 1, Math.round(param.logical as number)));
        setLegend({ idx });
      });
    };
    chart.subscribeCrosshairMove(onMove);

    return () => {
      cancelAnimationFrame(raf);
      ro.disconnect();
      chart.unsubscribeCrosshairMove(onMove);
      chart.remove();
      chartRef.current = null;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [result, styleKey, toggles]);

  useEffect(() => {
    if (!focus || !chartRef.current) return;
    const ts = chartRef.current.timeScale();
    const span = Math.max(focus.to - focus.from, 86400);
    ts.setVisibleRange({ from: (focus.from - span * 1.5) as UTCTimestamp, to: (focus.to + span * 1.5) as UTCTimestamp });
  }, [focus]);

  const idx = legend?.idx ?? result.candles.t.length - 1;
  const c = result.candles;
  const chg = c.c[idx] - c.o[idx];

  return (
    <div className="relative h-full w-full">
      <div ref={hostRef} className="absolute inset-0" />
      {/* Floating legend (price pane) */}
      <div className="pointer-events-none absolute top-1.5 left-2.5 z-10 flex flex-wrap items-center gap-x-3 gap-y-0.5 text-[10.5px]">
        <span className="font-sans text-[11px] font-semibold text-ink">{paneLabels[0]?.title}</span>
        <span className="num text-ink-3">{fmt.date(c.t[idx], result.request.timeframe !== "1d" && result.request.timeframe !== "1wk")}</span>
        {(["o", "h", "l", "c"] as const).map((k) => (
          <span key={k} className="num text-ink-3">
            {k.toUpperCase()} <span className={chg >= 0 ? "text-pos" : "text-neg"}>{fmt.price(c[k][idx])}</span>
          </span>
        ))}
        {toggles.overlays &&
          result.overlays.map((o) => (
            <span key={o.name} className="num flex items-center gap-1 text-ink-3">
              <span className="inline-block h-0.5 w-2.5 rounded" style={{ background: tokenColor(o.color) }} />
              {o.name} <span className="text-ink-2">{fmt.price(o.values[idx])}</span>
            </span>
          ))}
      </div>
      {paneLabels.slice(1).map((l, i) => {
        const isEq = l.title === labels.equityVsBH || l.title === labels.equity;
        const isDd = l.title === labels.drawdown;
        return (
          <div key={l.title + i} className="pointer-events-none absolute left-1.5 z-10 flex items-center gap-3 text-[10.5px]" style={{ top: l.top + 5 }}>
            <span className="rounded-[3px] bg-surface-solid/85 px-1 font-sans text-[11px] font-semibold text-ink-2">{l.title}</span>
            {isEq && (
              <>
                <span className="num font-medium text-ink">
                  {labels.strategy} {fmt.money(result.equity[idx], 0)}
                </span>
                {toggles.benchmark && (
                  <span className="num text-ink-3">
                    {labels.bh} {fmt.money(result.benchmark[idx], 0)}
                  </span>
                )}
              </>
            )}
            {isDd && (
              <>
                <span className="num text-neg">{fmt.pct(result.drawdown[idx], 2, false)}</span>
                {toggles.benchmark && (
                  <span className="num text-ink-3">
                    {labels.bh} {fmt.pct(result.benchmark_drawdown[idx], 2, false)}
                  </span>
                )}
              </>
            )}
            {!isEq && !isDd && result.oscillator && (
              <>
                {result.oscillator.lines.map((ln) => (
                  <span key={ln.name} className="num" style={{ color: tokenColor(ln.color) }}>
                    {ln.name} {fmt.num(ln.values[idx])}
                  </span>
                ))}
              </>
            )}
          </div>
        );
      })}
    </div>
  );
}

export const BacktestChart = memo(BacktestChartImpl);
