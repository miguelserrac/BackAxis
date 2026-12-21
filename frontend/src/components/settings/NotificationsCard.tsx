import { Bell, Eye, EyeOff, Send } from "lucide-react";
import { useEffect, useState } from "react";
import { i18n, useT } from "../../i18n";
import { api } from "../../lib/api";
import type { NotifyEvent, Settings } from "../../lib/types";
import { useApp } from "../../store/app";
import { Button, IconButton } from "../ui/Button";
import { Label, Switch, TextInput } from "../ui/Field";
import { Card } from "../ui/Misc";

const EVENTS: NotifyEvent[] = ["jobs", "breakers", "engine", "scanner"];

/** Secret field: masked by default, committed on blur, never echoed elsewhere. */
function SecretInput({ label, value, onCommit, placeholder }: { label: string; value: string; onCommit: (v: string) => void; placeholder?: string }) {
  const { t } = useT();
  const [text, setText] = useState(value);
  const [shown, setShown] = useState(false);
  useEffect(() => setText(value), [value]);
  return (
    <div>
      <Label>{label}</Label>
      <div className="flex items-center gap-1">
        <TextInput
          type={shown ? "text" : "password"}
          value={text}
          aria-label={label}
          autoComplete="off"
          spellCheck={false}
          placeholder={placeholder}
          onChange={(e) => setText(e.target.value)}
          onBlur={() => text !== value && onCommit(text.trim())}
          className="num w-full"
        />
        <IconButton label={shown ? t("notifications.hide") : t("notifications.reveal")} onClick={() => setShown(!shown)}>
          {shown ? <EyeOff className="h-3.5 w-3.5" /> : <Eye className="h-3.5 w-3.5" />}
        </IconButton>
      </div>
    </div>
  );
}

/** Settings → Notifications: per-event switches, desktop notifications and optional webhooks. */
export function NotificationsCard() {
  const { t } = useT();
  const settings = useApp((s) => s.settings);
  const [testing, setTesting] = useState(false);

  const save = async (patch: Partial<Settings>) => {
    try {
      const next = await api.updateSettings(patch);
      useApp.getState().setSettings(next);
    } catch (e) {
      useApp.getState().toast({ kind: "error", title: i18n().t("notifications.title"), body: (e as Error).message });
    }
  };

  const test = async () => {
    setTesting(true);
    const tr = i18n();
    try {
      const res = await api.notifyTest("all");
      const entries = Object.entries(res.results);
      if (!entries.length) useApp.getState().toast({ kind: "info", title: tr.t("notifications.testNone") });
      else if (entries.every(([, v]) => v === "ok")) useApp.getState().toast({ kind: "success", title: tr.t("notifications.testOk", { channels: entries.map(([k]) => k).join(", ") }) });
      else useApp.getState().toast({ kind: "error", title: tr.t("notifications.testFailed", { details: entries.map(([k, v]) => `${k}: ${v}`).join(" · ") }) });
    } catch (e) {
      useApp.getState().toast({ kind: "error", title: tr.t("notifications.testFailed", { details: (e as Error).message }) });
    } finally {
      setTesting(false);
    }
  };

  const events = settings?.notify_events ?? {};
  return (
    <Card className="shrink-0" title={<><Bell className="h-4 w-4 text-ink-3" aria-hidden /> {t("notifications.title")}</>}>
      <div className="space-y-3 p-4">
        <p className="text-[11px] leading-relaxed text-ink-3">{t("notifications.intro")}</p>
        <label className="flex items-center justify-between gap-3 text-xs">
          <span>
            <span className="font-medium text-ink">{t("notifications.desktop")}</span>
            <span className="block text-[11px] text-ink-3">{t("notifications.desktopHint")}</span>
          </span>
          <Switch checked={settings?.notify_desktop ?? true} onChange={(v) => save({ notify_desktop: v })} label={t("notifications.desktop")} />
        </label>
        <div className="space-y-1.5 border-t border-line pt-3">
          {EVENTS.map((ev) => (
            <label key={ev} className="flex items-center justify-between gap-3 text-xs text-ink-2">
              <span>{t(`notifications.events.${ev}`)}</span>
              <Switch checked={events[ev] ?? true} onChange={(v) => save({ notify_events: { ...events, [ev]: v } })} label={t(`notifications.events.${ev}`)} />
            </label>
          ))}
        </div>
        <div className="space-y-2.5 border-t border-line pt-3">
          <label className="flex items-center justify-between gap-3 text-xs">
            <span className="font-medium text-ink">{t("notifications.webhookEnable")}</span>
            <Switch checked={!!settings?.webhook_enabled} onChange={(v) => save({ webhook_enabled: v })} label={t("notifications.webhookEnable")} />
          </label>
          <SecretInput label={t("notifications.discordUrl")} value={settings?.webhook_discord_url ?? ""} placeholder="https://discord.com/api/webhooks/…" onCommit={(v) => save({ webhook_discord_url: v })} />
          <div className="grid grid-cols-2 gap-2">
            <SecretInput label={t("notifications.telegramToken")} value={settings?.webhook_telegram_token ?? ""} onCommit={(v) => save({ webhook_telegram_token: v })} />
            <SecretInput label={t("notifications.telegramChat")} value={settings?.webhook_telegram_chat_id ?? ""} onCommit={(v) => save({ webhook_telegram_chat_id: v })} />
          </div>
          <Button size="sm" icon={<Send className="h-3 w-3" />} loading={testing} onClick={test}>
            {t("notifications.sendTest")}
          </Button>
          <p className="text-[10.5px] leading-relaxed text-ink-3">{t("notifications.privacy")}</p>
        </div>
      </div>
    </Card>
  );
}
