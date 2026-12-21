import clsx from "clsx";
import { Check, Copy, RotateCcw, TriangleAlert } from "lucide-react";
import { Component, useState, type ErrorInfo, type ReactNode } from "react";
import { useT } from "../../i18n";
import { windowLabel } from "../../lib/windowing";
import { Button } from "./Button";

interface Props {
  /** Where the boundary sits ("view:backtest", "panel:trades", "chart"…), included in the copied details. */
  scope: string;
  children: ReactNode;
  /** Compact card for small areas (charts, tables). */
  compact?: boolean;
  className?: string;
  /** Changing this value clears a previous error (e.g. a new run or a different view). */
  resetKey?: unknown;
}

interface State {
  error: Error | null;
  info: ErrorInfo | null;
  attempt: number;
}

/**
 * Catches a rendering error in one part of the interface and shows a sober,
 * translated card with Retry and "Copy error details", so one failing panel never
 * takes down the workspace or the other windows.
 */
export class ErrorBoundary extends Component<Props, State> {
  state: State = { error: null, info: null, attempt: 0 };

  static getDerivedStateFromError(error: Error): Partial<State> {
    return { error };
  }

  componentDidCatch(error: Error, info: ErrorInfo) {
    this.setState({ info });
    console.error(`[BackAxis] render error in ${this.props.scope}`, error, info.componentStack);
  }

  componentDidUpdate(prev: Props) {
    if (this.state.error && prev.resetKey !== this.props.resetKey) this.reset();
  }

  reset = () => this.setState((s) => ({ error: null, info: null, attempt: s.attempt + 1 }));

  render() {
    const { error, info, attempt } = this.state;
    if (!error) return <ErrorScope key={attempt}>{this.props.children}</ErrorScope>;
    const details = [
      `BackAxis render error`,
      `scope: ${this.props.scope}`,
      `window: ${windowLabel}`,
      `time: ${new Date().toISOString()}`,
      `agent: ${typeof navigator !== "undefined" ? navigator.userAgent : "-"}`,
      "",
      `${error.name}: ${error.message}`,
      error.stack ?? "",
      info?.componentStack ? `\nComponent stack:${info.componentStack}` : "",
    ].join("\n");
    return <ErrorCard compact={this.props.compact} className={this.props.className} message={error.message} details={details} onRetry={this.reset} />;
  }
}

/** Keyed wrapper so Retry remounts the subtree from scratch. */
function ErrorScope({ children }: { children: ReactNode }) {
  return <>{children}</>;
}

function ErrorCard({ compact, className, message, details, onRetry }: { compact?: boolean; className?: string; message: string; details: string; onRetry: () => void }) {
  const { t } = useT();
  const [copied, setCopied] = useState(false);
  const copy = () => {
    navigator.clipboard
      ?.writeText(details)
      .then(() => {
        setCopied(true);
        setTimeout(() => setCopied(false), 1800);
      })
      .catch(() => undefined);
  };
  return (
    <div role="alert" className={clsx("flex min-h-0 min-w-0 flex-1 items-center justify-center", compact ? "p-3" : "p-6", className)}>
      <div className={clsx("panel w-full max-w-md border-line", compact ? "px-4 py-3" : "px-5 py-4")}>
        <div className="flex items-start gap-2.5">
          <TriangleAlert className="mt-0.5 h-4 w-4 shrink-0 text-ink-3" />
          <div className="min-w-0 flex-1">
            <div className="text-[13px] font-semibold text-ink">{t("robust.errors.title")}</div>
            {!compact && <p className="mt-1 text-xs leading-relaxed text-ink-3">{t("robust.errors.body")}</p>}
            <p className="num mt-1.5 truncate text-[11px] text-ink-3" title={message} data-selectable>
              {message}
            </p>
            <div className="mt-3 flex flex-wrap gap-1.5">
              <Button size="sm" variant="primary" icon={<RotateCcw className="h-3.5 w-3.5" />} onClick={onRetry}>
                {t("robust.errors.retry")}
              </Button>
              <Button size="sm" variant="ghost" icon={copied ? <Check className="h-3.5 w-3.5" /> : <Copy className="h-3.5 w-3.5" />} onClick={copy}>
                {copied ? t("robust.errors.copied") : t("robust.errors.copy")}
              </Button>
            </div>
          </div>
        </div>
      </div>
    </div>
  );
}
