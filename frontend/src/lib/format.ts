import { currentLocale, i18n } from "../i18n";

/** Display preferences (set from the preferences store by the app shell). */
export const formatContext = {
  currencySymbol: "$",
  dateFormat: "iso" as "iso" | "dmy" | "mdy",
  decimals: 2,
};

export function setFormatContext(patch: Partial<typeof formatContext>) {
  Object.assign(formatContext, patch);
}

const cache = new Map<string, Intl.NumberFormat>();
/** Cached number formatter for the active UI language (en-US / es-ES). */
const nf = (min: number, max: number, extra?: Intl.NumberFormatOptions) => {
  const locale = currentLocale();
  const key = `${locale}|${min}|${max}|${JSON.stringify(extra ?? {})}`;
  let f = cache.get(key);
  if (!f) {
    f = new Intl.NumberFormat(locale, { minimumFractionDigits: min, maximumFractionDigits: max, ...extra });
    cache.set(key, f);
  }
  return f;
};

/** Values that round to zero at the shown precision print as "0.00", never "-0.00" or "+0.00". */
function unsignedZero(v: number, digits: number): number {
  return Math.abs(v) < 0.5 * 10 ** -digits ? 0 : v;
}

export const fmt = {
  num(v: number | null | undefined, digits = formatContext.decimals): string {
    if (v === null || v === undefined || !Number.isFinite(v)) return "—";
    return nf(digits, digits).format(unsignedZero(v, digits));
  },
  int(v: number | null | undefined): string {
    if (v === null || v === undefined || !Number.isFinite(v)) return "—";
    return nf(0, 0).format(v);
  },
  pct(v: number | null | undefined, digits = formatContext.decimals, signed = true): string {
    if (v === null || v === undefined || !Number.isFinite(v)) return "—";
    v = unsignedZero(v, digits);
    const s = nf(digits, digits).format(v);
    return `${signed && v > 0 ? "+" : ""}${s}%`;
  },
  money(v: number | null | undefined, digits = formatContext.decimals): string {
    if (v === null || v === undefined || !Number.isFinite(v)) return "—";
    const sign = v < 0 ? "-" : "";
    const body = nf(digits, digits).format(Math.abs(v));
    const cur = formatContext.currencySymbol;
    const prefix = cur.length === 1 && currentLocale() !== "es-ES";
    return prefix ? `${sign}${cur}${body}` : `${sign}${body} ${cur}`;
  },
  compact(v: number): string {
    return nf(0, 1, { notation: "compact" }).format(v);
  },
  price(v: number | null | undefined): string {
    if (v === null || v === undefined || !Number.isFinite(v)) return "—";
    const a = Math.abs(v);
    const d = a === 0 || a >= 1 ? 2 : a >= 0.01 ? 4 : 6;
    return nf(d, d).format(v);
  },
  bytes(b: number): string {
    if (b < 1024) return `${b} B`;
    if (b < 1024 ** 2) return `${(b / 1024).toFixed(1)} KB`;
    if (b < 1024 ** 3) return `${(b / 1024 ** 2).toFixed(1)} MB`;
    return `${(b / 1024 ** 3).toFixed(2)} GB`;
  },
  date(ts: number | null | undefined, withTime = false): string {
    if (ts === null || ts === undefined) return "—";
    const iso = new Date(ts * 1000).toISOString();
    const [y, m, d] = iso.slice(0, 10).split("-");
    const day = formatContext.dateFormat === "dmy" ? `${d}/${m}/${y}` : formatContext.dateFormat === "mdy" ? `${m}/${d}/${y}` : `${y}-${m}-${d}`;
    return withTime ? `${day} ${iso.slice(11, 16)}` : day;
  },
  /** ISO day (YYYY-MM-DD) regardless of display preferences, for inputs and requests. */
  isoDay(ts: number | null | undefined): string {
    return ts === null || ts === undefined ? "" : new Date(ts * 1000).toISOString().slice(0, 10);
  },
  month(ts: number): string {
    const [y, m] = new Date(ts * 1000).toISOString().slice(0, 7).split("-");
    return formatContext.dateFormat === "iso" ? `${y}-${m}` : `${m}/${y}`;
  },
  duration(seconds: number): string {
    const d = seconds / 86400;
    if (d >= 1) return `${d.toFixed(d >= 10 ? 0 : 1)}d`;
    const h = seconds / 3600;
    if (h >= 1) return `${h.toFixed(1)}h`;
    return `${Math.round(seconds / 60)}m`;
  },
  ago(ts: number): string {
    const { t } = i18n();
    const s = Date.now() / 1000 - ts;
    if (s < 60) return t("time.justNow");
    if (s < 3600) return t("time.minAgo", { n: Math.floor(s / 60) });
    if (s < 86400) return t("time.hAgo", { n: Math.floor(s / 3600) });
    return t("time.dAgo", { n: Math.floor(s / 86400) });
  },
};

export const tone = (v: number | null | undefined, neutralBand = 0): "pos" | "neg" | "neutral" => {
  if (v === null || v === undefined || !Number.isFinite(v)) return "neutral";
  if (v > neutralBand) return "pos";
  if (v < -neutralBand) return "neg";
  return "neutral";
};

export const toneClass = (v: number | null | undefined) => {
  const t = tone(v);
  return t === "pos" ? "text-pos" : t === "neg" ? "text-neg" : "text-ink";
};

export const isoDate = (d: Date) => d.toISOString().slice(0, 10);
