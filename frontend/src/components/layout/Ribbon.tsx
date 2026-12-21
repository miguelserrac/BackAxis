import { CalendarRange, Download, FileJson, FileSpreadsheet, FileText, FileUp, Moon, Play, Save, Sun } from "lucide-react";
import { useRef } from "react";
import { useExport } from "../../hooks/useExport";
import { i18n, useT } from "../../i18n";
import { api } from "../../lib/api";
import { isoDate } from "../../lib/format";
import type { Timeframe } from "../../lib/types";
import { useApp } from "../../store/app";
import { basketProblem, portfolioTimeframe, runPortfolio, usePortfolio } from "../../store/portfolio";
import { Button, IconButton } from "../ui/Button";
import { Segmented } from "../ui/Field";
import { MenuItem, Popover } from "../ui/Overlay";
import { WindowMenu } from "../windows/WindowMenu";
import { SymbolPicker } from "./SymbolPicker";

const PRESETS = [
  { key: "y1", years: 1 },
  { key: "y3", years: 3 },
  { key: "y5", years: 5 },
  { key: "y10", years: 10 },
  { key: "max", years: 40 },
] as const;

function Divider() {
  return <div className="mx-1.5 h-5 w-px shrink-0 bg-line" />;
}

const dateInput =
  "focus-ring num h-8 rounded-[5px] border border-line bg-surface-solid px-2 text-xs text-ink outline-none transition-colors hover:border-line-strong";

export function Ribbon() {
  const { t } = useT();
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

  const timeframes: { value: Timeframe; label: string; title: string }[] = [
    { value: "15m", label: "15m", title: t("ribbon.tf15m") },
    { value: "1h", label: "1H", title: t("ribbon.tf1h") },
    { value: "4h", label: "4H", title: t("ribbon.tf4h") },
    { value: "1d", label: "1D", title: t("ribbon.tf1d") },
    { value: "1wk", label: "1W", title: t("ribbon.tf1wk") },
  ];

  const preset = (years: number) => {
    const d = new Date();
    d.setFullYear(d.getFullYear() - years);
    setConfig({ start: isoDate(d), end: isoDate(new Date()) });
  };

  const onImport = async (file: File) => {
    const { toast, log } = useApp.getState();
    const tr = i18n();
    try {
      const text = await file.text();
      const info = await api.importCsv(file.name, text);
      setConfig({ symbol: info.symbol, timeframe: info.timeframe as Timeframe, start: info.start.slice(0, 10), end: info.end.slice(0, 10) });
      toast({ kind: "success", title: tr.t("ribbon.importedRows", { n: info.rows.toLocaleString(tr.locale) }), body: `${info.symbol} · ${info.timeframe}` });
      log("data", tr.t("console.imported", { file: file.name, symbol: info.symbol, n: info.rows }), "success");
    } catch (e) {
      toast({ kind: "error", title: tr.t("ribbon.importFailed"), body: (e as Error).message });
    }
  };

  const showRunControls = view === "backtest" || view === "optimize" || view === "compare";
  // Portfolio: no single symbol, daily or weekly bars only, and the main action runs the basket.
  const isPortfolio = view === "portfolio";
  const pfRunning = usePortfolio((s) => s.running);
  const pfProblem = usePortfolio((s) => basketProblem(s.assets));
  const pfTimeframes = timeframes.filter((tf) => tf.value === "1d" || tf.value === "1wk");

  return (
    <header className="glass relative z-30 flex h-12 shrink-0 items-center gap-2 border-x-0 border-t-0 px-3">
      {(showRunControls || isPortfolio) && (
        <>
          {isPortfolio ? (
            <Segmented value={portfolioTimeframe(config.timeframe)} onChange={(timeframe) => setConfig({ timeframe })} options={pfTimeframes} />
          ) : (
            <>
              <SymbolPicker value={config.symbol} onChange={(symbol) => setConfig({ symbol })} className="w-56" />
              <Segmented value={config.timeframe} onChange={(timeframe) => setConfig({ timeframe })} options={timeframes} />
            </>
          )}
          <Divider />
          <div className="flex min-w-0 items-center gap-1.5">
            <CalendarRange className="h-3.5 w-3.5 shrink-0 text-ink-3" />
            <input type="date" value={config.start} max={config.end} onChange={(e) => setConfig({ start: e.target.value })} className={dateInput} />
            <span className="text-ink-3">→</span>
            <input
              type="date"
              value={config.end}
              min={config.start}
              max={isoDate(new Date())}
              onChange={(e) => setConfig({ end: e.target.value })}
              className={dateInput}
            />
            <div className="ml-1 hidden items-center gap-0.5 xl:flex">
              {PRESETS.map((p) => (
                <button
                  key={p.key}
                  onClick={() => preset(p.years)}
                  className="h-6 rounded-[4px] px-1.5 text-[11px] font-medium text-ink-3 transition-colors hover:bg-surface-3 hover:text-ink"
                >
                  {t(`ribbon.presets.${p.key}`)}
                </button>
              ))}
            </div>
          </div>
        </>
      )}
      <div className="flex-1" />
      <div className="flex items-center gap-0.5">
        <IconButton label={t("ribbon.importCsv")} onClick={() => fileRef.current?.click()}>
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
        <IconButton label={t("ribbon.save")} onClick={() => useApp.getState().setSaveDialogOpen(true)} disabled={!result}>
          <Save className="h-4 w-4" />
        </IconButton>
        <Popover
          align="right"
          width={240}
          trigger={(open, toggle) => (
            <IconButton label={t("exportMenu.title")} onClick={toggle} active={open}>
              <Download className="h-4 w-4" />
            </IconButton>
          )}
        >
          {(close) => (
            <>
              <div className="eyebrow px-2 pt-1 pb-1">{t("exportMenu.title")}</div>
              {(
                [
                  ["tearsheet", <FileText key="i" className="h-3.5 w-3.5" />],
                  ["trades", <FileSpreadsheet key="i" className="h-3.5 w-3.5" />],
                  ["equity", <FileSpreadsheet key="i" className="h-3.5 w-3.5" />],
                  ["metrics", <FileSpreadsheet key="i" className="h-3.5 w-3.5" />],
                  ["config", <FileJson key="i" className="h-3.5 w-3.5" />],
                  ["result", <FileJson key="i" className="h-3.5 w-3.5" />],
                ] as const
              ).map(([k, icon]) => (
                <MenuItem key={k} icon={icon} hint={k === "trades" ? "Ctrl E" : undefined} onClick={() => { close(); doExport(k); }}>
                  {t(`exportMenu.${k}`)}
                </MenuItem>
              ))}
            </>
          )}
        </Popover>
        <WindowMenu />
        <IconButton label={theme === "light" ? t("ribbon.darkMode") : t("ribbon.lightMode")} onClick={() => setTheme(theme === "light" ? "dark" : "light")}>
          {theme === "light" ? <Moon className="h-4 w-4" /> : <Sun className="h-4 w-4" />}
        </IconButton>
      </div>
      <Divider />
      {isPortfolio ? (
        <Button
          variant="primary"
          icon={<Play className="h-3 w-3" fill="currentColor" />}
          loading={pfRunning}
          kbd="Ctrl R"
          onClick={() => void runPortfolio()}
          disabled={engine !== "online" || !!pfProblem}
          title={pfProblem ? t(`portfolio.problems.${pfProblem}`) : undefined}
          className="min-w-40"
        >
          {pfRunning ? t("ribbon.running") : t("portfolio.run")}
        </Button>
      ) : (
        <Button
          variant="primary"
          icon={<Play className="h-3 w-3" fill="currentColor" />}
          loading={running}
          kbd="Ctrl R"
          onClick={() => runBacktest()}
          disabled={engine !== "online"}
          className="min-w-40"
        >
          {running ? t("ribbon.running") : t("ribbon.run")}
        </Button>
      )}
    </header>
  );
}
