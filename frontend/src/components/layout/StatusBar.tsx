import clsx from "clsx";
import { Cpu, Database, Timer } from "lucide-react";
import { useT } from "../../i18n";
import { fmt } from "../../lib/format";
import { useApp } from "../../store/app";

export function StatusBar() {
  const { t } = useT();
  const engine = useApp((s) => s.engine);
  const version = useApp((s) => s.engineVersion);
  const result = useApp((s) => s.result);
  const running = useApp((s) => s.running);

  const dot = engine === "online" ? "bg-pos" : engine === "starting" ? "bg-warn animate-pulse" : "bg-neg";
  const label = engine === "online" ? t("status.online") : engine === "starting" ? t("status.starting") : t("status.offline");

  return (
    <footer className="glass flex h-6 shrink-0 items-center gap-4 border-x-0 border-b-0 px-3 text-[11px] text-ink-3">
      <span className="flex items-center gap-1.5">
        <span className={clsx("h-1.5 w-1.5 rounded-full", dot)} />
        {label}
        {version && engine === "online" && <span className="num">v{version}</span>}
      </span>
      {running && <span className="text-ink-2">{t("status.running")}</span>}
      {result && !running && (
        <>
          <span className="flex items-center gap-1">
            <Database className="h-3 w-3" />
            <span className="num">{t("status.bars", { n: fmt.int(result.metrics.bars) })}</span> · {result.request.symbol} {result.request.timeframe}
          </span>
          <span className="flex items-center gap-1">
            <Timer className="h-3 w-3" />
            {t("status.data")} <span className="num">{fmt.num(result.timing_ms.data, 0)} ms</span> · {t("status.engine")}{" "}
            <span className="num">{fmt.num(result.timing_ms.engine, 1)} ms</span>
          </span>
        </>
      )}
      <div className="flex-1" />
      <span className="flex items-center gap-1">
        <Cpu className="h-3 w-3" /> {result?.engine === "events" ? t("status.footerEvents") : t("status.footer")}
      </span>
      <span>BackAxis</span>
    </footer>
  );
}
