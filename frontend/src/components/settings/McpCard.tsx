import clsx from "clsx";
import { Check, Copy, Eye, EyeOff, Network, RefreshCw } from "lucide-react";
import { useEffect, useMemo, useState, type ReactNode } from "react";
import { useT } from "../../i18n";
import { fmt } from "../../lib/format";
import type { McpStatus, McpSyncTarget } from "../../lib/types";
import { useApp } from "../../store/app";
import { useMcp } from "../../store/mcp";
import { Button } from "../ui/Button";
import { NumberInput, Segmented, Switch, TextInput } from "../ui/Field";
import { Card, Skeleton } from "../ui/Misc";

type CommandFormat = "cli" | "bridge" | "inspector";
const CLI_KEY = "backaxis-mcp-cli";

/** Copyable connection snippets, derived from the engine's live status. */
export function mcpSnippets(s: McpStatus, cli: string, placeholder = "client") {
  const header = s.require_token && s.token ? `Authorization: Bearer ${s.token}` : null;
  const headerArg = header ? ` --header "${header}"` : "";
  const commands: Record<CommandFormat, string> = {
    cli: `${cli.trim() || `<${placeholder}>`} mcp add --transport http backaxis ${s.url}${headerArg}`,
    bridge: `npx -y mcp-remote ${s.url} --allow-http${headerArg}`,
    inspector: `npx -y @modelcontextprotocol/inspector --cli ${s.url} --transport http --method tools/list${headerArg}`,
  };
  const http = {
    mcpServers: {
      backaxis: {
        type: "http",
        url: s.url,
        ...(header ? { headers: { Authorization: `Bearer ${s.token}` } } : {}),
      },
    },
  };
  const stdio = {
    mcpServers: {
      backaxis: {
        command: s.stdio.command,
        args: s.stdio.args,
        ...(Object.keys(s.stdio.env).length ? { env: s.stdio.env } : {}),
      },
    },
  };
  return {
    commands,
    httpJson: JSON.stringify(http, null, 2),
    stdioJson: JSON.stringify(stdio, null, 2),
  };
}

async function copyText(text: string): Promise<boolean> {
  try {
    await navigator.clipboard.writeText(text);
    return true;
  } catch {
    const area = document.createElement("textarea");
    area.value = text;
    document.body.appendChild(area);
    area.select();
    const ok = document.execCommand("copy");
    area.remove();
    return ok;
  }
}

function CodeBlock({ label, hint, code, extra }: { label: string; hint?: string; code: string; extra?: ReactNode }) {
  const { t } = useT();
  const [copied, setCopied] = useState(false);
  const copy = async () => {
    if (await copyText(code)) {
      setCopied(true);
      setTimeout(() => setCopied(false), 1400);
    } else {
      useApp.getState().toast({ kind: "error", title: t("mcp.copyFailed") });
    }
  };
  return (
    <div className="border-b border-line py-3 last:border-b-0">
      <div className="mb-1.5 flex items-center justify-between gap-3">
        <div className="min-w-0">
          <div className="text-xs font-medium text-ink">{label}</div>
          {hint && <div className="mt-0.5 text-[11px] text-ink-3">{hint}</div>}
        </div>
        <div className="flex shrink-0 items-center gap-2">
          {extra}
          <Button size="sm" variant="ghost" icon={copied ? <Check className="h-3 w-3" /> : <Copy className="h-3 w-3" />} onClick={copy}>
            {copied ? t("mcp.copied") : t("mcp.copy")}
          </Button>
        </div>
      </div>
      <pre
        data-selectable
        className="num max-h-48 overflow-auto rounded-[5px] bg-surface-2 px-3 py-2 text-[11px] leading-relaxed whitespace-pre-wrap break-all text-ink select-text"
      >
        {code}
      </pre>
    </div>
  );
}

function Row({ title, hint, children }: { title: string; hint?: ReactNode; children: ReactNode }) {
  return (
    <div className="flex items-center justify-between gap-6 border-b border-line py-3 last:border-b-0">
      <div className="min-w-0">
        <div className="text-xs font-medium text-ink">{title}</div>
        {hint && <div className="mt-0.5 text-[11px] text-ink-3">{hint}</div>}
      </div>
      <div className="flex shrink-0 items-center gap-2">{children}</div>
    </div>
  );
}

export function McpCard() {
  const { t } = useT();
  const status = useMcp((s) => s.status);
  const load = useMcp((s) => s.load);
  const update = useMcp((s) => s.update);
  const regenerate = useMcp((s) => s.regenerateToken);
  const engine = useApp((s) => s.engine);
  const toast = useApp((s) => s.toast);
  const [port, setPort] = useState<number | null>(null);
  const [showToken, setShowToken] = useState(false);
  const [format, setFormat] = useState<CommandFormat>("cli");
  const [cli, setCli] = useState(() => localStorage.getItem(CLI_KEY) ?? "");

  useEffect(() => {
    void load();
    const timer = setInterval(() => void load(), 5000);
    return () => clearInterval(timer);
  }, [load, engine]);

  useEffect(() => {
    if (status && port === null) setPort(status.configured_port);
  }, [status, port]);

  const snippets = useMemo(() => (status ? mcpSnippets(status, cli, t("mcp.cliPlaceholder")) : null), [status, cli, t]);

  const apply = async (patch: Parameters<typeof update>[0]) => {
    try {
      await update(patch);
    } catch (e) {
      toast({
        kind: "error",
        title: t("mcp.failed"),
        body: (e as Error).message,
      });
    }
  };

  const state = !status ? (engine === "online" ? "starting" : "offline") : !status.available ? "unavailable" : status.running ? "on" : "off";
  const activity = status?.activity ?? {};

  return (
    <Card
      title={
        <>
          <Network className="h-4 w-4 text-ink-3" /> {t("mcp.title")}
        </>
      }
    >
      {!status ? (
        <div className="space-y-3 p-4">
          {Array.from({ length: 4 }).map((_, i) => (
            <Skeleton key={i} className="h-8" />
          ))}
        </div>
      ) : (
        <div className="grid grid-cols-1 gap-x-10 px-4 lg:grid-cols-2">
          <div>
            <p className="border-b border-line py-3 text-[11px] leading-relaxed text-ink-3">{t("mcp.intro")}</p>
            {status.error && <p className="border-b border-line py-3 text-[11px] text-ink-2">{t("mcp.unavailable", { msg: status.error })}</p>}
            <Row title={t("mcp.enable")} hint={t("mcp.enableHint")}>
              <Switch checked={status.enabled} onChange={(enabled) => apply({ enabled })} label={t("mcp.enable")} />
            </Row>
            <Row
              title={t("mcp.status")}
              hint={
                status.enabled ? (
                  <span data-selectable className="num select-text">
                    {status.url}
                  </span>
                ) : (
                  t("mcp.disabledNote")
                )
              }
            >
              <span className="flex items-center gap-1.5 text-xs text-ink">
                <span className={clsx("h-1.5 w-1.5 rounded-full", state === "on" ? "bg-ink" : "border border-ink-3")} />
                {t(`mcp.states.${state}`)}
              </span>
            </Row>
            <Row
              title={t("mcp.port")}
              hint={
                !status.port_matches
                  ? t("mcp.restartNeeded", {
                      port: status.configured_port,
                      current: status.port,
                    })
                  : t("mcp.portHint")
              }
            >
              <NumberInput value={port ?? status.configured_port} onChange={setPort} min={1024} max={65535} integer className="w-[84px]" />
              <Button size="sm" disabled={!port || port === status.configured_port} onClick={() => port && apply({ port })}>
                {t("mcp.savePort")}
              </Button>
            </Row>
            <Row title={t("mcp.token")} hint={t("mcp.tokenHint")}>
              <Switch checked={status.require_token} onChange={(require_token) => apply({ require_token })} label={t("mcp.token")} />
            </Row>
            {status.require_token && status.token && (
              <div className="flex items-center gap-2 border-b border-line py-2.5">
                <code data-selectable className="num min-w-0 flex-1 truncate text-[11px] text-ink-2 select-text">
                  {showToken ? status.token : `${"•".repeat(16)}${status.token.slice(-4)}`}
                </code>
                <Button
                  size="sm"
                  variant="ghost"
                  icon={showToken ? <EyeOff className="h-3 w-3" /> : <Eye className="h-3 w-3" />}
                  onClick={() => setShowToken((v) => !v)}
                >
                  {showToken ? t("mcp.hideToken") : t("mcp.showToken")}
                </Button>
                <Button
                  size="sm"
                  icon={<RefreshCw className="h-3 w-3" />}
                  onClick={async () => {
                    try {
                      await regenerate();
                      toast({ kind: "success", title: t("mcp.newTokenDone") });
                    } catch (e) {
                      toast({
                        kind: "error",
                        title: t("mcp.failed"),
                        body: (e as Error).message,
                      });
                    }
                  }}
                >
                  {t("mcp.newToken")}
                </Button>
              </div>
            )}
            <Row title={t("mcp.liveSync")} hint={t("mcp.liveSyncHint")}>
              <Switch checked={status.live_sync} onChange={(live_sync) => apply({ live_sync })} label={t("mcp.liveSync")} />
            </Row>
            <Row title={t("mcp.target")}>
              <Segmented
                value={status.sync_target}
                onChange={(sync_target: McpSyncTarget) => apply({ sync_target })}
                options={(["main", "focused"] as const).map((v) => ({
                  value: v,
                  label: t(`mcp.targets.${v}`),
                }))}
              />
            </Row>
            <Row
              title={t("mcp.activity")}
              hint={
                activity.calls
                  ? `${t("mcp.activityLine", { calls: activity.calls, tool: activity.last_tool ?? "—", when: activity.last_at ? fmt.ago(activity.last_at) : "—" })}${activity.errors ? ` · ${t("mcp.activityErrors", { n: activity.errors })}` : ""}`
                  : t("mcp.activityNone")
              }
            >
              <span className="text-[11px] text-ink-3">{t("mcp.listeners", { n: status.ui_listeners })}</span>
            </Row>
          </div>

          <div className="border-line pb-1 lg:border-l lg:pl-10">
            <div className="pt-3 text-xs font-semibold text-ink">{t("mcp.connect")}</div>
            {snippets && (
              <>
                <div className="flex flex-wrap items-center gap-2 pt-2.5">
                  <Segmented
                    value={format}
                    onChange={setFormat}
                    options={(["cli", "bridge", "inspector"] as const).map((f) => ({ value: f, label: t(`mcp.formats.${f}`) }))}
                  />
                  {format === "cli" && (
                    <div className="w-[150px]">
                      <TextInput
                        value={cli}
                        placeholder={t("mcp.cliPlaceholder")}
                        aria-label={t("mcp.cliName")}
                        title={t("mcp.cliName")}
                        spellCheck={false}
                        onChange={(e) => {
                          const v = e.target.value.replace(/[^\w.\-/\\: ]/g, "").slice(0, 40);
                          setCli(v);
                          localStorage.setItem(CLI_KEY, v);
                        }}
                      />
                    </div>
                  )}
                </div>
                <CodeBlock
                  label={t(`mcp.formats.${format}`)}
                  hint={t(format === "cli" ? "mcp.cliHint" : format === "bridge" ? "mcp.bridgeHint" : "mcp.inspectorHint")}
                  code={snippets.commands[format]}
                />
                <CodeBlock label={t("mcp.httpJson")} code={snippets.httpJson} />
                <CodeBlock label={t("mcp.stdioJson")} hint={t("mcp.stdioHint")} code={snippets.stdioJson} />
              </>
            )}
          </div>
        </div>
      )}
    </Card>
  );
}
