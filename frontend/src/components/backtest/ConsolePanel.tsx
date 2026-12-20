import clsx from "clsx";
import { useEffect, useRef } from "react";
import { useT } from "../../i18n";
import { useApp } from "../../store/app";

const LEVEL = {
  info: "text-ink-3",
  success: "text-pos",
  warn: "text-warn",
  error: "text-neg",
};

export function ConsolePanel() {
  const { t, tx } = useT();
  const lines = useApp((s) => s.console);
  const ref = useRef<HTMLDivElement>(null);
  useEffect(() => {
    ref.current?.scrollTo({ top: ref.current.scrollHeight });
  }, [lines.length]);
  return (
    <div ref={ref} className="num h-full overflow-auto bg-surface-2/40 px-3 py-2 text-[11.5px] leading-[1.7]" data-selectable>
      {lines.length === 0 && <div className="text-ink-3">{t("console.empty")}</div>}
      {lines.map((l, i) => (
        <div key={i} className="row-in flex gap-3">
          <span className="shrink-0 text-ink-3/70">{new Date(l.at).toLocaleTimeString([], { hour12: false })}</span>
          <span className={clsx("w-14 shrink-0 uppercase", LEVEL[l.level])}>{t(`console.levels.${l.level}`)}</span>
          <span className="w-20 shrink-0 text-ink-3">{tx(`console.scopes.${l.scope}`, l.scope)}</span>
          <span className={clsx("min-w-0 break-words", l.level === "error" ? "text-neg" : "text-ink-2")}>{l.msg}</span>
          {l.t > 0 && <span className="ml-auto shrink-0 pl-2 text-ink-3/70">+{l.t.toFixed(0)}ms</span>}
        </div>
      ))}
    </div>
  );
}
