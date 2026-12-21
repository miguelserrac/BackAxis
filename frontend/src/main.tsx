import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import App from "./App";
import { ErrorBoundary } from "./components/ui/ErrorBoundary";
import { initLiveSync } from "./lib/liveSync";
import { initWindowSync } from "./lib/windowSync";
import { initEngineWatch } from "./store/engine";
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
// Engine supervision events from the shell (restart → new port, crash, recovery).
initEngineWatch();

createRoot(document.getElementById("root")!).render(
  <StrictMode>
    <ErrorBoundary scope="root">
      <App />
    </ErrorBoundary>
  </StrictMode>,
);
