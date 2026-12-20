const nf = (min: number, max: number) =>
  new Intl.NumberFormat("en-US", { minimumFractionDigits: min, maximumFractionDigits: max });

const NF2 = nf(2, 2);
const NF0 = nf(0, 0);

export const fmt = {
  num(v: number | null | undefined, digits = 2): string {
    if (v === null || v === undefined || !Number.isFinite(v)) return "—";
    return digits === 2 ? NF2.format(v) : nf(digits, digits).format(v);
  },
  int(v: number | null | undefined): string {
    if (v === null || v === undefined || !Number.isFinite(v)) return "—";
    return NF0.format(v);
  },
  pct(v: number | null | undefined, digits = 2, signed = true): string {
    if (v === null || v === undefined || !Number.isFinite(v)) return "—";
    const s = nf(digits, digits).format(v);
    return `${signed && v > 0 ? "+" : ""}${s}%`;
  },
  money(v: number | null | undefined, digits = 2): string {
    if (v === null || v === undefined || !Number.isFinite(v)) return "—";
    const sign = v < 0 ? "-" : "";
    return `${sign}$${nf(digits, digits).format(Math.abs(v))}`;
  },
  compact(v: number): string {
    return new Intl.NumberFormat("en-US", { notation: "compact", maximumFractionDigits: 1 }).format(v);
  },
  price(v: number | null | undefined): string {
    if (v === null || v === undefined || !Number.isFinite(v)) return "—";
    const a = Math.abs(v);
    const d = a >= 1000 ? 2 : a >= 1 ? 2 : a >= 0.01 ? 4 : 6;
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
    const d = new Date(ts * 1000);
    const iso = d.toISOString();
    return withTime ? `${iso.slice(0, 10)} ${iso.slice(11, 16)}` : iso.slice(0, 10);
  },
  duration(seconds: number): string {
    const d = seconds / 86400;
    if (d >= 1) return `${d.toFixed(d >= 10 ? 0 : 1)}d`;
    const h = seconds / 3600;
    if (h >= 1) return `${h.toFixed(1)}h`;
    return `${Math.round(seconds / 60)}m`;
  },
  ago(ts: number): string {
    const s = Date.now() / 1000 - ts;
    if (s < 60) return "just now";
    if (s < 3600) return `${Math.floor(s / 60)} min ago`;
    if (s < 86400) return `${Math.floor(s / 3600)} h ago`;
    return `${Math.floor(s / 86400)} d ago`;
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
