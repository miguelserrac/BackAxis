import clsx from "clsx";
import { ExternalLink, Minimize2 } from "lucide-react";
import { motion } from "motion/react";
import { useT } from "../../i18n";
import { dockPanel, focusPanel } from "../../lib/windowActions";
import { Button } from "../ui/Button";
import { PANELS, type PanelKind } from "./panels";

/** Shown in the parent workspace where a popped-out panel used to be. */
export function DetachedPlaceholder({ kind, className, compact = false }: { kind: PanelKind; className?: string; compact?: boolean }) {
  const { t, tx } = useT();
  const Icon = PANELS[kind].icon;
  const name = tx(`windows.panels.${kind}`, kind);
  return (
    <motion.div
      initial={{ opacity: 0, y: 6 }}
      animate={{ opacity: 1, y: 0 }}
      transition={{ duration: 0.22, ease: [0.22, 1, 0.36, 1] }}
      className={clsx(
        "flex min-h-0 flex-col items-center justify-center gap-3 text-center",
        !compact && "panel border-dashed",
        compact ? "h-full p-4" : "p-8",
        className,
      )}
    >
      <div className="relative flex h-10 w-10 items-center justify-center rounded-[6px] border border-line bg-surface-solid text-ink-3">
        <Icon className="h-4.5 w-4.5" />
        <span className="absolute -right-1.5 -top-1.5 flex h-4.5 w-4.5 items-center justify-center rounded-full border border-line bg-surface-solid text-accent">
          <ExternalLink className="h-2.5 w-2.5" />
        </span>
      </div>
      <div className="max-w-sm space-y-1">
        <div className="text-[13px] font-semibold text-ink">{t("windows.detachedTitle", { panel: name })}</div>
        {!compact && <p className="text-xs leading-relaxed text-ink-3">{t("windows.detachedBody")}</p>}
      </div>
      <div className="flex items-center gap-1.5">
        <Button size="sm" icon={<ExternalLink className="h-3 w-3" />} onClick={() => void focusPanel(kind)}>
          {t("windows.focus")}
        </Button>
        <Button size="sm" variant="ghost" icon={<Minimize2 className="h-3 w-3" />} onClick={() => void dockPanel(kind)}>
          {t("windows.dock")}
        </Button>
      </div>
    </motion.div>
  );
}
