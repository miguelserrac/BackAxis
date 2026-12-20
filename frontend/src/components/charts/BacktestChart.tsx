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
  type SeriesType,
  type Time,
  type UTCTimestamp,
} from "lightweight-charts";
import { memo, useEffect, useMemo, useRef, useState } from "react";
import { currentLocale } from "../../i18n";
import { fmt } from "../../lib/format";
import type { BacktestResult, IndicatorsResult, Study } from "../../lib/types";
import type { ScaleMode, SeriesStyle } from "../../store/prefs";

export interface ChartToggles {
  overlays: boolean;
  volume: boolean;
  benchmark: boolean;
  markers: boolean;
}

export interface ChartLabels {
  equityVsBH: string;
  equity: string;
  drawdown: string;
  strategy: string;
  bh: string;
  buyMark: string;
  sellMark: string;
  is: string;
  oos: string;
}

interface Props {
  result: BacktestResult;
  /** Changes whenever theme, accent or language change, forcing a rebuild with fresh colors. */
  styleKey: string;
  labels: ChartLabels;
  toggles: ChartToggles;
  style: SeriesStyle;
  scale: ScaleMode;
  studies: IndicatorsResult | null;
  showTradeLines: boolean;
  showLevels: boolean;
  focusTrade: number | null;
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

function heikinAshi(c: BacktestResult["candles"]) {
  const n = c.t.length;
  const o = new Array<number>(n);
  const cl = new Array<number>(n);
  for (let i = 0; i < n; i++) {
    cl[i] = (c.o[i] + c.h[i] + c.l[i] + c.c[i]) / 4;
    o[i] = i === 0 ? c.o[0] : (o[i - 1] + cl[i - 1]) / 2;
  }
  return c.t.map((time, i) => ({
    time: time as UTCTimestamp,
    open: o[i],
    close: cl[i],
    high: Math.max(c.h[i], o[i], cl[i]),
    low: Math.min(c.l[i], o[i], cl[i]),
  }));
}

interface PaneLabel {
  title: string;
  top: number;
}

interface Geometry {
  width: number;
  pricePaneHeight: number;
  fullHeight: number;
  version: number;
}

function BacktestChartImpl({ result, styleKey, labels, toggles, style, scale, studies, showTradeLines, showLevels, focusTrade }: Props) {
  const hostRef = useRef<HTMLDivElement>(null);
  const chartRef = useRef<IChartApi | null>(null);
  const mainRef = useRef<ISeriesApi<SeriesType> | null>(null);
  const [legend, setLegend] = useState<number | null>(null);
  const [paneLabels, setPaneLabels] = useState<PaneLabel[]>([]);
  const [geom, setGeom] = useState<Geometry>({ width: 0, pricePaneHeight: 0, fullHeight: 0, version: 0 });

  const studyOsc: Study | null = studies?.oscillators[0] ?? null;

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
      ind1: cssVar("--ind-1"),
      ind2: cssVar("--ind-2"),
      muted: cssVar("--ind-muted"),
    };
    const studyPalette = [colors.ind2, colors.ind1, colors.pos, colors.neg, colors.muted];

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
    const priceFormat = { type: "custom" as const, formatter: (v: number) => fmt.price(v), minMove: 0.0001 };

    // ---------------------------------------------------------------- pane 0: price
    let main: ISeriesApi<SeriesType>;
    if (style === "line" || style === "area") {
      const data = t.map((time, i) => ({ time: time as UTCTimestamp, value: c.c[i] }));
      main =
        style === "line"
          ? chart.addSeries(LineSeries, { color: colors.ind1, lineWidth: 2, priceLineVisible: false, priceFormat })
          : chart.addSeries(AreaSeries, { lineColor: colors.ind1, lineWidth: 2, topColor: withAlpha(colors.ind1, 0.12), bottomColor: withAlpha(colors.ind1, 0), priceLineVisible: false, priceFormat });
      main.setData(data);
    } else {
      main = chart.addSeries(CandlestickSeries, {
        upColor: colors.up,
        downColor: colors.down,
        borderUpColor: colors.up,
        borderDownColor: colors.down,
        wickUpColor: withAlpha(colors.up, 0.75),
        wickDownColor: withAlpha(colors.down, 0.75),
        priceLineVisible: false,
        priceFormat,
      });
      main.setData(style === "heikin" ? heikinAshi(c) : t.map((time, i) => ({ time: time as UTCTimestamp, open: c.o[i], high: c.h[i], low: c.l[i], close: c.c[i] })));
    }
    mainRef.current = main;
    const mode = scale === "log" ? PriceScaleMode.Logarithmic : scale === "percent" ? PriceScaleMode.Percentage : PriceScaleMode.Normal;
    chart.priceScale("right", 0).applyOptions({ mode });

    if (toggles.volume && c.v.some((v) => v > 0)) {
      const vol = chart.addSeries(HistogramSeries, { priceScaleId: "vol", priceFormat: { type: "volume" }, lastValueVisible: false, priceLineVisible: false });
      vol.priceScale().applyOptions({ scaleMargins: { top: 0.82, bottom: 0 } });
      vol.setData(t.map((time, i) => ({ time: time as UTCTimestamp, value: c.v[i], color: c.c[i] >= c.o[i] ? withAlpha(colors.up, 0.2) : withAlpha(colors.down, 0.2) })));
    }

    if (toggles.overlays) {
      for (const o of result.overlays) {
        const s = chart.addSeries(LineSeries, {
          priceFormat,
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
    studies?.overlays.forEach((st, k) => {
      const color = studyPalette[k % studyPalette.length];
      st.lines.forEach((ln, j) => {
        const outer = st.band && (j === 0 || j === st.lines.length - 1);
        const s = chart.addSeries(LineSeries, {
          priceFormat,
          color: outer ? withAlpha(color, 0.7) : color,
          lineWidth: 1,
          lineStyle: outer ? LineStyle.Dashed : LineStyle.Solid,
          priceLineVisible: false,
          lastValueVisible: false,
          crosshairMarkerVisible: false,
        });
        s.setData(lineData(t, ln.values));
      });
    });

    if (toggles.markers && result.trades.length) {
      const showText = result.trades.length <= 30;
      const markers: SeriesMarker<Time>[] = [];
      for (const tr of result.trades) {
        const long = tr.direction !== -1;
        markers.push({
          time: tr.entry_time as UTCTimestamp,
          position: long ? "belowBar" : "aboveBar",
          shape: long ? "arrowUp" : "arrowDown",
          color: colors.accent,
          text: showText ? (long ? labels.buyMark : labels.sellMark) : undefined,
          size: 1,
        });
        markers.push({
          time: tr.exit_time as UTCTimestamp,
          position: long ? "aboveBar" : "belowBar",
          shape: long ? "arrowDown" : "arrowUp",
          color: tr.pnl >= 0 ? colors.pos : colors.neg,
          text: showText ? fmt.pct(tr.return_pct, 1) : undefined,
          size: 1,
        });
      }
      markers.sort((a, b) => (a.time as number) - (b.time as number));
      createSeriesMarkers(main, markers);
    }

    // -------------------------------------------------------------- oscillator panes
    let pane = 1;
    const paneTitles: string[] = [`${result.request.symbol} · ${result.request.timeframe}`];
    const addOsc = (name: string, lines: { name: string; color: string; values: (number | null)[] }[], levels: number[], hist: (number | null)[] | null) => {
      if (hist) {
        const h = chart.addSeries(HistogramSeries, { priceLineVisible: false, lastValueVisible: false }, pane);
        h.setData(t.flatMap((time, i) => {
          const v = hist[i];
          return v === null || v === undefined ? [] : [{ time: time as UTCTimestamp, value: v, color: v >= 0 ? withAlpha(colors.pos, 0.45) : withAlpha(colors.neg, 0.45) }];
        }));
      }
      let first: ISeriesApi<"Line"> | null = null;
      for (const ln of lines) {
        const s = chart.addSeries(LineSeries, { color: ln.color, lineWidth: 1, priceLineVisible: false, lastValueVisible: true, priceFormat: { type: "custom", formatter: (v: number) => fmt.num(v) } }, pane);
        s.setData(lineData(t, ln.values));
        first ??= s;
      }
      levels.forEach((lvl) => first?.createPriceLine({ price: lvl, color: colors.bench, lineStyle: LineStyle.Dotted, lineWidth: 1, axisLabelVisible: false }));
      paneTitles.push(name);
      pane++;
    };
    if (result.oscillator) {
      addOsc(result.oscillator.name, result.oscillator.lines.map((l) => ({ ...l, color: tokenColor(l.color) })), result.oscillator.levels, result.oscillator.histogram);
    }
    if (studyOsc) {
      addOsc(studyOsc.name, studyOsc.lines.map((l, j) => ({ ...l, color: studyPalette[j % studyPalette.length] })), studyOsc.levels ?? [], studyOsc.histogram ?? null);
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
    if (scale === "log") chart.priceScale("right", eqPane).applyOptions({ mode: PriceScaleMode.Logarithmic });
    paneTitles.push(toggles.benchmark ? labels.equityVsBH : labels.equity);

    // ---------------------------------------------------------------- drawdown pane
    const ddPane = pane++;
    const pctFmt = { type: "custom" as const, formatter: (v: number) => fmt.pct(v, 1, false) };
    const dd = chart.addSeries(
      AreaSeries,
      { lineColor: colors.neg, lineWidth: 1, topColor: withAlpha(colors.neg, 0.02), bottomColor: withAlpha(colors.neg, 0.28), priceLineVisible: false, priceFormat: pctFmt },
      ddPane,
    );
    dd.setData(lineData(t, result.drawdown));
    if (toggles.benchmark) {
      const bdd = chart.addSeries(LineSeries, { color: colors.bench, lineWidth: 1, lineStyle: LineStyle.Dotted, priceLineVisible: false, lastValueVisible: false, crosshairMarkerVisible: false, priceFormat: pctFmt }, ddPane);
      bdd.setData(lineData(t, result.benchmark_drawdown));
    }
    paneTitles.push(labels.drawdown);

    const panes = chart.panes();
    const oscCount = panes.length - 3;
    const factors = [0.5 - oscCount * 0.06, ...Array(oscCount).fill(0.15), 0.24, 0.14];
    panes.forEach((p, i) => p.setStretchFactor(factors[i] ?? 0.15));
    chart.timeScale().fitContent();

    // Pane labels and SVG overlay geometry.
    let raf = 0;
    const update = () => {
      let top = 0;
      const ls: PaneLabel[] = [];
      const ps = chart.panes();
      ps.forEach((p, i) => {
        ls.push({ title: paneTitles[i] ?? "", top });
        top += p.getHeight() + 1;
      });
      setPaneLabels((prev) => (prev.length === ls.length && prev.every((l, i) => l.top === ls[i].top && l.title === ls[i].title) ? prev : ls));
      const width = chart.timeScale().width();
      const pricePaneHeight = ps[0]?.getHeight() ?? 0;
      setGeom((g) => ({ width, pricePaneHeight, fullHeight: top, version: g.version + 1 }));
    };
    const schedule = () => {
      cancelAnimationFrame(raf);
      raf = requestAnimationFrame(update);
    };
    const ro = new ResizeObserver(schedule);
    ro.observe(host);
    chart.timeScale().subscribeVisibleLogicalRangeChange(schedule);
    schedule();

    const onMove = (param: MouseEventParams<Time>) => {
      schedule();
      if (param.time === undefined || param.logical === undefined) {
        setLegend(null);
        return;
      }
      setLegend(Math.max(0, Math.min(t.length - 1, Math.round(param.logical as number))));
    };
    chart.subscribeCrosshairMove(onMove);

    return () => {
      cancelAnimationFrame(raf);
      ro.disconnect();
      chart.unsubscribeCrosshairMove(onMove);
      chart.timeScale().unsubscribeVisibleLogicalRangeChange(schedule);
      chart.remove();
      chartRef.current = null;
      mainRef.current = null;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [result, styleKey, toggles, style, scale, studies]);

  // Click-to-zoom from the trade log.
  useEffect(() => {
    if (focusTrade === null || !chartRef.current) return;
    const tr = result.trades.find((x) => x.id === focusTrade);
    if (!tr) return;
    const span = Math.max(tr.exit_time - tr.entry_time, 86400);
    chartRef.current.timeScale().setVisibleRange({ from: (tr.entry_time - span * 1.5) as UTCTimestamp, to: (tr.exit_time + span * 1.5) as UTCTimestamp });
  }, [focusTrade, result]);

  // SVG overlay: trade lines, SL/TP levels and the IS/OOS cut.
  const overlay = useMemo(() => {
    const chart = chartRef.current;
    const main = mainRef.current;
    if (!chart || !main || geom.width === 0) return null;
    const ts = chart.timeScale();
    const range = ts.getVisibleRange();
    const from = range ? (range.from as number) : -Infinity;
    const to = range ? (range.to as number) : Infinity;
    const visible = result.trades.filter((tr) => tr.exit_time >= from && tr.entry_time <= to);
    const x = (time: number) => ts.timeToCoordinate(time as UTCTimestamp);
    const y = (price: number) => main.priceToCoordinate(price);
    const lines: { x1: number; y1: number; x2: number; y2: number; win: boolean; focus: boolean }[] = [];
    const levels: { x1: number; x2: number; y: number; kind: "sl" | "tp" }[] = [];
    const drawAllLevels = showLevels && visible.length <= 40;
    if (showTradeLines && visible.length <= 400) {
      for (const tr of visible) {
        const x1 = x(tr.entry_time), x2 = x(tr.exit_time), y1 = y(tr.entry_price), y2 = y(tr.exit_price);
        if (x1 === null || x2 === null || y1 === null || y2 === null) continue;
        lines.push({ x1, y1, x2, y2, win: tr.pnl >= 0, focus: tr.id === focusTrade });
      }
    }
    for (const tr of visible) {
      if (!(drawAllLevels || (showLevels && tr.id === focusTrade))) continue;
      const x1 = x(tr.entry_time), x2 = x(tr.exit_time);
      if (x1 === null || x2 === null) continue;
      for (const [price, kind] of [[tr.initial_stop, "sl"], [tr.initial_target, "tp"]] as const) {
        if (price === null || price === undefined) continue;
        const yy = y(price);
        if (yy !== null) levels.push({ x1, x2: Math.max(x2, x1 + 6), y: yy, kind });
      }
    }
    let cut: number | null = null;
    if (result.split) cut = x(result.split.time);
    return { lines, levels, cut };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [geom.version, result, showTradeLines, showLevels, focusTrade]);

  const idx = legend ?? result.candles.t.length - 1;
  const c = result.candles;
  const chg = c.c[idx] - c.o[idx];

  return (
    <div className="relative h-full w-full">
      <div ref={hostRef} className="absolute inset-0" />
      {overlay && (
        <svg className="pointer-events-none absolute top-0 left-0 z-[5]" width={geom.width} height={geom.fullHeight || "100%"}>
          <defs>
            <clipPath id="price-pane">
              <rect x={0} y={0} width={geom.width} height={geom.pricePaneHeight} />
            </clipPath>
          </defs>
          {overlay.cut !== null && overlay.cut >= 0 && (
            <g>
              <rect x={overlay.cut} y={0} width={Math.max(0, geom.width - overlay.cut)} height={geom.fullHeight} fill="var(--accent)" opacity={0.035} />
              <line x1={overlay.cut} x2={overlay.cut} y1={0} y2={geom.fullHeight} stroke="var(--text-2)" strokeDasharray="4 3" strokeWidth={1} />
              <text x={overlay.cut - 6} y={geom.pricePaneHeight - 8} textAnchor="end" className="fill-[var(--text-3)] text-[10px]" style={{ fontFamily: "var(--font-sans)" }}>
                {labels.is}
              </text>
              <text x={overlay.cut + 6} y={geom.pricePaneHeight - 8} className="fill-[var(--text-2)] text-[10px] font-semibold" style={{ fontFamily: "var(--font-sans)" }}>
                {labels.oos}
              </text>
            </g>
          )}
          <g clipPath="url(#price-pane)">
            {overlay.lines.map((l, i) => (
              <line
                key={i}
                x1={l.x1}
                y1={l.y1}
                x2={l.x2}
                y2={l.y2}
                stroke={l.win ? "var(--pos)" : "var(--neg)"}
                strokeOpacity={l.focus ? 1 : 0.55}
                strokeWidth={l.focus ? 1.6 : 1}
                strokeDasharray="3 3"
              />
            ))}
            {overlay.levels.map((l, i) => (
              <line key={`lv${i}`} x1={l.x1} x2={l.x2} y1={l.y} y2={l.y} stroke={l.kind === "sl" ? "var(--neg)" : "var(--pos)"} strokeWidth={1} strokeOpacity={0.8} />
            ))}
          </g>
        </svg>
      )}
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
        {studies?.overlays.map((s) => (
          <span key={s.id} className="num text-ink-3">
            {s.name}
          </span>
        ))}
      </div>
      {paneLabels.slice(1).map((l, i) => {
        const isEq = l.title === labels.equityVsBH || l.title === labels.equity;
        const isDd = l.title === labels.drawdown;
        const osc = !isEq && !isDd ? (result.oscillator?.name === l.title ? result.oscillator : studyOsc?.name === l.title ? studyOsc : null) : null;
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
            {osc &&
              osc.lines.map((ln) => (
                <span key={ln.name} className="num text-ink-2">
                  {ln.name} {fmt.num(ln.values[idx])}
                </span>
              ))}
          </div>
        );
      })}
    </div>
  );
}

export const BacktestChart = memo(BacktestChartImpl);
