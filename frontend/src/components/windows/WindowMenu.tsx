import { AppWindow, Layers2, LogOut, Plus } from "lucide-react";
import { useT } from "../../i18n";
import { prettyCombo } from "../../hooks/useHotkeys";
import { bringAllWindowsToFront, focusPanel, newWorkspaceWindow, popOut, quitBackAxis } from "../../lib/windowActions";
import { multiWindow } from "../../lib/windowing";
import { usePrefs } from "../../store/prefs";
import { useWindows } from "../../store/windows";
import { IconButton } from "../ui/Button";
import { MenuItem, Popover } from "../ui/Overlay";
import { PANEL_KINDS, PANELS } from "./panels";

/** Ribbon "Windows" menu: new workspace, bring all to front, pop-out panels, quit. */
export function WindowMenu() {
  const { t, tx } = useT();
  const combo = usePrefs((s) => s.hotkeys.newWindow);
  const detached = useWindows((s) => s.detached);
  if (!multiWindow) return null;
  return (
    <Popover
      align="right"
      width={260}
      trigger={(open, toggle) => (
        <IconButton label={t("windows.menu")} onClick={toggle} active={open}>
          <AppWindow className="h-4 w-4" />
        </IconButton>
      )}
    >
      {(close) => (
        <>
          <div className="eyebrow px-2 pt-1 pb-1">{t("windows.menu")}</div>
          <MenuItem icon={<Plus className="h-3.5 w-3.5" />} hint={prettyCombo(combo)} onClick={() => { close(); void newWorkspaceWindow(); }}>
            {t("windows.newWindow")}
          </MenuItem>
          <MenuItem icon={<Layers2 className="h-3.5 w-3.5" />} onClick={() => { close(); void bringAllWindowsToFront(); }}>
            {t("windows.bringToFront")}
          </MenuItem>
          <div className="my-1 border-t border-line" />
          <div className="eyebrow px-2 pt-1 pb-1">{t("windows.popOut")}</div>
          {PANEL_KINDS.map((kind) => {
            const Icon = PANELS[kind].icon;
            const isOpen = !!detached[kind];
            return (
              <MenuItem
                key={kind}
                active={isOpen}
                icon={<Icon className="h-3.5 w-3.5" />}
                hint={isOpen ? <span className="h-1.5 w-1.5 rounded-full bg-accent inline-block" /> : undefined}
                onClick={() => { close(); void (isOpen ? focusPanel(kind) : popOut(kind)); }}
              >
                {tx(`windows.panels.${kind}`, kind)}
              </MenuItem>
            );
          })}
          <div className="my-1 border-t border-line" />
          <MenuItem icon={<LogOut className="h-3.5 w-3.5" />} onClick={() => { close(); void quitBackAxis(); }}>
            {t("windows.quit")}
          </MenuItem>
        </>
      )}
    </Popover>
  );
}
