import { useEffect, useRef } from "react";

type Handler = (e: KeyboardEvent) => void;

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
      const parts = [mod ? "mod" : "", e.shiftKey ? "shift" : "", e.altKey ? "alt" : "", e.key.toLowerCase()].filter(Boolean);
      const combo = parts.join("+");
      const handler = ref.current[combo];
      if (handler) {
        e.preventDefault();
        e.stopPropagation();
        handler(e);
      }
    };
    window.addEventListener("keydown", onKey, { capture: true });
    return () => window.removeEventListener("keydown", onKey, { capture: true });
  }, []);
}
