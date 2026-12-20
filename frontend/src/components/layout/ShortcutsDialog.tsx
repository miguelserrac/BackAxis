import clsx from "clsx";
import { useEffect, useState } from "react";
import { comboFromEvent, prettyCombo } from "../../hooks/useHotkeys";
import { useT } from "../../i18n";
import { multiWindow } from "../../lib/windowing";
import { useApp } from "../../store/app";
import { DEFAULT_HOTKEYS, usePrefs, type HotkeyAction } from "../../store/prefs";
import { Button } from "../ui/Button";
import { Dialog } from "../ui/Overlay";

// "New window" only exists in the desktop app.
const ACTIONS = (Object.keys(DEFAULT_HOTKEYS) as HotkeyAction[]).filter((a) => multiWindow || a !== "newWindow");

/** Shortcut reference (opened with "?") where every main shortcut can be reassigned. */
export function ShortcutsDialog() {
  const { t } = useT();
  const open = useApp((s) => s.shortcutsOpen);
  const setOpen = useApp((s) => s.setShortcutsOpen);
  const hotkeys = usePrefs((s) => s.hotkeys);
  const setHotkey = usePrefs((s) => s.setHotkey);
  const reset = usePrefs((s) => s.resetHotkeys);
  const [capturing, setCapturing] = useState<HotkeyAction | null>(null);

  useEffect(() => {
    if (!capturing) return;
    const onKey = (e: KeyboardEvent) => {
      e.preventDefault();
      e.stopPropagation();
      if (e.key === "Escape") return setCapturing(null);
      if (["Control", "Shift", "Alt", "Meta"].includes(e.key)) return;
      setHotkey(capturing, comboFromEvent(e));
      setCapturing(null);
    };
    window.addEventListener("keydown", onKey, { capture: true });
    return () => window.removeEventListener("keydown", onKey, { capture: true });
  }, [capturing, setHotkey]);

  return (
    <Dialog
      open={open}
      onClose={() => {
        setCapturing(null);
        setOpen(false);
      }}
      title={t("shortcutsDialog.title")}
      width={460}
      footer={
        <Button size="sm" variant="ghost" onClick={reset}>
          {t("shortcutsDialog.reset")}
        </Button>
      }
    >
      <p className="mb-3 text-[11px] text-ink-3">{t("shortcutsDialog.rebind")}</p>
      <div className="divide-y divide-line/70">
        {ACTIONS.map((a) => (
          <div key={a} className="flex items-center justify-between py-1.5 text-xs">
            <span className="text-ink-2">{t(`shortcutsDialog.actions.${a}`)}</span>
            <button
              onClick={() => setCapturing(a)}
              className={clsx("rounded-[4px] border px-2 py-0.5 font-mono text-[10.5px] transition-colors", capturing === a ? "border-accent bg-accent-soft text-ink" : "border-line text-ink-2 hover:border-line-strong")}
            >
              {capturing === a ? t("shortcutsDialog.press") : prettyCombo(hotkeys[a])}
            </button>
          </div>
        ))}
        <div className="flex items-center justify-between py-1.5 text-xs">
          <span className="text-ink-2">{t("shortcutsDialog.views")}</span>
          <kbd>Ctrl 1 – 7</kbd>
        </div>
      </div>
    </Dialog>
  );
}
