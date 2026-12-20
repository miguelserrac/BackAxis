import clsx from "clsx";
import { CalendarRange, Download, FileUp, Moon, Play, Save, Sun } from "lucide-react";
import { useRef } from "react";
import { useExport } from "../../hooks/useExport";
import { api } from "../../lib/api";
import { saveCurrent } from "../../store/actions";
import { isoDate } from "../../lib/format";
import type { Timeframe } from "../../lib/types";
import { useApp } from "../../store/app";
import { Button, IconButton } from "../ui/Button";
import { Segmented } from "../ui/Field";
import { SymbolPicker } from "./SymbolPicker";

const TIMEFRAMES: { value: Timeframe; label: string; title: string }[] = [
  { value: "15m", label: "15m", title: "15 minutes (Yahoo: last 60 days)" },
  { value: "1h", label: "1H", title: "1 hour (Yahoo: last 730 days)" },
  { value: "4h", label: "4H", title: "4 hours" },
  { value: "1d", label: "1D", title: "Daily" },
  { value: "1wk", label: "1W", title: "Weekly" },
];

const PRESETS = [
  { label: "1Y", years: 1 },
  { label: "3Y", years: 3 },
  { label: "5Y", years: 5 },
  { label: "10Y", years: 10 },
  { label: "Max", years: 40 },
];

export function Logo({ size = 22 }: { size?: number }) {
  return (
    <svg width={size} height={size} viewBox="0 0 64 64" aria-hidden>
      <defs>
        <linearGradient id="bxg" x1="0" y1="0" x2="1" y2="1">
          <stop offset="0" stopColor="#3b6cf6" />
          <stop offset="1" stopColor="#1a3fb8" />
        </linearGradient>
      </defs>
      <rect width="64" height="64" rx="14" fill="url(#bxg)" />
      <path d="M16 14v34h34" fill="none" stroke="#fff" strokeOpacity=".55" strokeWidth="4" strokeLinecap="round" strokeLinejoin="round" />
      <path d="M21 41l8-9 6 5 12-15" fill="none" stroke="#fff" strokeWidth="5" strokeLinecap="round" strokeLinejoin="round" />
      <circle cx="47" cy="22" r="3.5" fill="#7cf0c0" />
    </svg>
  );
}

function Divider() {
  return <div className="mx-1 h-6 w-px bg-line" />;
}

export function Ribbon() {
  const config = useApp((s) => s.config);
  const setConfig = useApp((s) => s.setConfig);
  const running = useApp((s) => s.running);
  const runBacktest = useApp((s) => s.runBacktest);
  const view = useApp((s) => s.view);
  const result = useApp((s) => s.result);
  const theme = useApp((s) => s.theme);
  const setTheme = useApp((s) => s.setTheme);
  const engine = useApp((s) => s.engine);
  const doExport = useExport();
  const fileRef = useRef<HTMLInputElement>(null);

  const preset = (years: number) => {
    const d = new Date();
    d.setFullYear(d.getFullYear() - years);
    setConfig({ start: isoDate(d), end: isoDate(new Date()) });
  };

  const onImport = async (file: File) => {
    const { toast, log } = useApp.getState();
    try {
      const text = await file.text();
      const info = await api.importCsv(file.name, text);
      setConfig({ symbol: info.symbol, timeframe: info.timeframe as Timeframe, start: info.start.slice(0, 10), end: info.end.slice(0, 10) });
      toast({ kind: "success", title: `Imported ${info.rows.toLocaleString()} rows`, body: `${info.symbol} · ${info.timeframe}` });
      log("data", `Imported CSV ${file.name} as ${info.symbol} (${info.rows} rows)`, "success");
    } catch (e) {
      toast({ kind: "error", title: "CSV import failed", body: (e as Error).message });
    }
  };

  const showRunControls = view === "backtest" || view === "optimize" || view === "compare";

  return (
    <header className="glass relative z-30 flex h-12 shrink-0 items-center gap-2 border-x-0 border-t-0 px-3">
      <div className="flex items-center gap-2 pr-1">
        <Logo />
        <div className="leading-none">
          <div className="text-[13px] font-semibold tracking-tight text-ink">BackAxis</div>
          <div className="text-[10px] text-ink-3">Quant Workspace</div>
        </div>
      </div>
      <Divider />
      {showRunControls && (
        <>
          <SymbolPicker value={config.symbol} onChange={(symbol) => setConfig({ symbol })} className="w-52" />
          <Segmented value={config.timeframe} onChange={(timeframe) => setConfig({ timeframe })} options={TIMEFRAMES} />
          <Divider />
          <div className="flex items-center gap-1.5">
            <CalendarRange className="h-3.5 w-3.5 text-ink-3" />
            <input
              type="date"
              value={config.start}
              max={config.end}
              onChange={(e) => setConfig({ start: e.target.value })}
              className="focus-ring num h-8 rounded-md border border-line bg-surface-solid px-2 text-xs text-ink outline-none hover:border-line-strong"
            />
            <span className="text-ink-3">→</span>
            <input
              type="date"
              value={config.end}
              min={config.start}
              max={isoDate(new Date())}
              onChange={(e) => setConfig({ end: e.target.value })}
              className="focus-ring num h-8 rounded-md border border-line bg-surface-solid px-2 text-xs text-ink outline-none hover:border-line-strong"
            />
            <div className="ml-1 hidden items-center gap-0.5 2xl:flex">
              {PRESETS.map((p) => (
                <button key={p.label} onClick={() => preset(p.years)} className="h-6 rounded px-1.5 text-[11px] font-medium text-ink-3 hover:bg-surface-3 hover:text-ink">
                  {p.label}
                </button>
              ))}
            </div>
          </div>
        </>
      )}
      <div className="flex-1" />
      <div className="flex items-center gap-0.5">
        <IconButton label="Import CSV (optional)" onClick={() => fileRef.current?.click()}>
          <FileUp className="h-4 w-4" />
        </IconButton>
        <input
          ref={fileRef}
          type="file"
          accept=".csv,.txt"
          hidden
          onChange={(e) => {
            const f = e.target.files?.[0];
            if (f) onImport(f);
            e.target.value = "";
          }}
        />
        <IconButton label="Save backtest (Ctrl+S)" onClick={saveCurrent} disabled={!result}>
          <Save className="h-4 w-4" />
        </IconButton>
        <IconButton label="Export trade log CSV (Ctrl+E)" onClick={() => doExport("trades")} disabled={!result}>
          <Download className="h-4 w-4" />
        </IconButton>
        <IconButton label={theme === "light" ? "Dark mode" : "Light mode"} onClick={() => setTheme(theme === "light" ? "dark" : "light")}>
          {theme === "light" ? <Moon className="h-4 w-4" /> : <Sun className="h-4 w-4" />}
        </IconButton>
      </div>
      <Divider />
      <Button
        variant="primary"
        icon={<Play className={clsx("h-3.5 w-3.5", running && "hidden")} fill="currentColor" />}
        loading={running}
        kbd="Ctrl R"
        onClick={() => runBacktest()}
        disabled={engine !== "online"}
        className="min-w-36"
      >
        {running ? "Running…" : "Run backtest"}
      </Button>
    </header>
  );
}
