import { ExternalLink } from "lucide-react";
import { useT } from "../../i18n";
import { popOut } from "../../lib/windowActions";
import { isPanelWindow, multiWindow } from "../../lib/windowing";
import { IconButton } from "../ui/Button";
import type { PanelKind } from "./panels";

/** Small "open in a separate window" button for panel headers. Hidden outside the desktop app. */
export function PopOutButton({ kind }: { kind: PanelKind }) {
  const { t, tx } = useT();
  if (!multiWindow || isPanelWindow) return null;
  return (
    <IconButton label={t("windows.popOutTooltip", { panel: tx(`windows.panels.${kind}`, kind) })} onClick={() => void popOut(kind)}>
      <ExternalLink className="h-3.5 w-3.5" />
    </IconButton>
  );
}
