import { useEffect, useRef } from "react";

type Handler = (e: KeyboardEvent) => void;

/** Normalized combo string for a keyboard event, e.g. "mod+shift+f" or "shift+?". */
export function comboFromEvent(e: KeyboardEvent): string {
  const mod = e.ctrlKey || e.metaKey;
  const key = e.key === " " ? "space" : e.key.toLowerCase();
  return [mod ? "mod" : "", e.shiftKey ? "shift" : "", e.altKey ? "alt" : "", key].filter(Boolean).join("+");
}

export function prettyCombo(combo: string): string {
  return combo
    .split("+")
    .map((p) => (p === "mod" ? "Ctrl" : p === "shift" ? "Shift" : p === "alt" ? "Alt" : p.length === 1 ? p.toUpperCase() : p[0].toUpperCase() + p.slice(1)))
    .join(" ");
}

/**
 * Global keyboard shortcuts. Keys use the form "mod+r" where mod = Ctrl (or ⌘ on macOS).
 * Handlers always run (even inside inputs) and prevent the WebView default (e.g. Ctrl+R reload).
 */
export function useHotkeys(map: Record<string, Handler>) {
  const ref = useRef(map);
  ref.current = map;

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      const mod = e.ctrlKey || e.metaKey;
      const combo = comboFromEvent(e);
      const handler = ref.current[combo];
      // Plain-key shortcuts (e.g. "?") must not fire while typing in a field.
      const typing = (e.target as HTMLElement)?.closest?.("input, textarea, select, [contenteditable=true]");
      if (handler && !(typing && !mod && combo !== "escape")) {
        e.preventDefault();
        e.stopPropagation();
        handler(e);
      }
    };
    window.addEventListener("keydown", onKey, { capture: true });
    return () => window.removeEventListener("keydown", onKey, { capture: true });
  }, []);
}
