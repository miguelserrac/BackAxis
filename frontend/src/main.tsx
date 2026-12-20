import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import App from "./App";
import { initLiveSync } from "./lib/liveSync";
import { initWindowSync } from "./lib/windowSync";
import "./styles.css";

// Block the WebView context menu outside editable fields for a native feel.
window.addEventListener("contextmenu", (e) => {
  const el = e.target as HTMLElement;
  if (!el.closest("input, textarea, [data-selectable]")) e.preventDefault();
});

// Cross-window sync (preferences, shared data, pop-out panels) starts before the first render.
initWindowSync();
// Runs started by MCP clients appear in the designated workspace window (and its pop-outs).
initLiveSync();

createRoot(document.getElementById("root")!).render(
  <StrictMode>
    <App />
  </StrictMode>,
);
