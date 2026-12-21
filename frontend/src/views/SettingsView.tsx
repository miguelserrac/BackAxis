import clsx from "clsx";
import { Check, Download, ExternalLink, FileArchive, Info, LifeBuoy, Keyboard, LayoutTemplate, Pipette, RefreshCw, RotateCcw, Save, SlidersHorizontal, Sparkles, Trash2, Upload } from "lucide-react";
import { motion } from "motion/react";
import { useEffect, useRef, useState, type ReactNode } from "react";
import { applyPreset } from "../components/layout/SidePanel";
import { McpCard } from "../components/settings/McpCard";
import { NotificationsCard } from "../components/settings/NotificationsCard";
import { openOnboarding } from "../components/layout/Onboarding";
import { Button } from "../components/ui/Button";
import { Label, NumberInput, Segmented, Select, Switch, TextInput } from "../components/ui/Field";
import { Logo } from "../components/ui/Logo";
import { Card, Skeleton } from "../components/ui/Misc";
import { prettyCombo } from "../hooks/useHotkeys";
import { i18n, LANGUAGES, useI18n, useT } from "../i18n";
import { api } from "../lib/api";
import { ACCENT_ORDER, ACCENTS, resolveAccent, useAppearance, type AccentId } from "../lib/appearance";
import { fmt } from "../lib/format";
import { PRESETS } from "../lib/presets";
import { engineLogDir, isTauri, openExternal, saveBinaryFile, saveTextFile } from "../lib/tauri";
import { installedVersion } from "../lib/updater";
import type { Settings } from "../lib/types";
import { useApp, type ThemeMode } from "../store/app";
import { DEFAULT_HOTKEYS, usePrefs, type LayoutPreset } from "../store/prefs";
import { useUpdater } from "../store/updater";

const EXCHANGES = ["binance", "okx", "kucoin", "kraken", "bybit", "coinbase", "bitstamp"].map((e) => ({ value: e, label: e }));

export function applyLayout(layout: LayoutPreset) {
  const prefs = usePrefs.getState();
  const app = useApp.getState();
  prefs.set({ layout });
  if (layout === "standard") {
    useApp.setState({ sideOpen: true, bottomOpen: true, bottomHeight: 260, bottomTab: "trades", fullscreenChart: false });
    prefs.set({ density: "standard", sideWidth: 300 });
  } else if (layout === "chart") {
    useApp.setState({ sideOpen: false, bottomOpen: false, fullscreenChart: false });
  } else if (layout === "tearsheet") {
    useApp.setState({ sideOpen: false, bottomOpen: true, bottomHeight: Math.round(window.innerHeight * 0.55), bottomTab: "tearsheet", fullscreenChart: false });
  } else {
    useApp.setState({ sideOpen: true, bottomOpen: true, bottomHeight: 220 });
    prefs.set({ density: "compact", sideWidth: 270 });
  }
  app.setView("backtest");
}

function Row({ title, hint, children }: { title: string; hint?: string; children: ReactNode }) {
  return (
    <div className="flex items-center justify-between gap-6 border-b border-line py-3.5 last:border-b-0">
      <div className="min-w-0">
        <div className="text-xs font-medium text-ink">{title}</div>
        {hint && <div className="mt-0.5 text-[11px] text-ink-3">{hint}</div>}
      </div>
      <div className="shrink-0">{children}</div>
    </div>
  );
}

function AccentPicker() {
  const { t } = useT();
  const theme = useApp((s) => s.theme);
  const { accent, custom, setAccent, setCustom } = useAppearance();

  return (
    <div className="grid grid-cols-7 gap-2">
      {ACCENT_ORDER.map((id: AccentId) => {
        const color = id === "custom" ? resolveAccent("custom", custom, theme) : ACCENTS[id][theme];
        const selected = accent === id;
        const swatch = (
          <span className="relative flex h-8 w-8 items-center justify-center rounded-full ring-1 ring-black/10 transition-transform duration-200 group-hover:scale-110" style={{ background: color }}>
            {id === "custom" && !selected && <Pipette className="h-3.5 w-3.5" style={{ color: "var(--surface-solid)" }} />}
            {selected && (
              <motion.span initial={{ scale: 0.4, opacity: 0 }} animate={{ scale: 1, opacity: 1 }} transition={{ type: "spring", stiffness: 600, damping: 24 }}>
                <Check className="h-4 w-4" style={{ color: id === "mono" && theme === "dark" ? "#111113" : "#ffffff" }} strokeWidth={2.5} />
              </motion.span>
            )}
            {selected && <motion.span layoutId="accent-ring" transition={{ type: "spring", stiffness: 500, damping: 36 }} className="absolute -inset-[4px] rounded-full ring-[1.5px] ring-ink" />}
          </span>
        );
        return (
          <div key={id} className="flex flex-col items-center gap-1.5">
            {id === "custom" ? (
              <label className="group relative cursor-pointer" title={t("settings.accents.custom")}>
                {swatch}
                <input
                  type="color"
                  value={custom}
                  onChange={(e) => setCustom(e.target.value)}
                  onClick={() => setAccent("custom")}
                  className="absolute inset-0 h-full w-full cursor-pointer opacity-0"
                />
              </label>
            ) : (
              <button className="group" onClick={() => setAccent(id)} title={t(`settings.accents.${id}`)} aria-label={t(`settings.accents.${id}`)} aria-pressed={accent === id}>
                {swatch}
              </button>
            )}
            <span className={clsx("text-center text-[10.5px] leading-tight", selected ? "font-medium text-ink" : "text-ink-3")}>{t(`settings.accents.${id}`)}</span>
          </div>
        );
      })}
    </div>
  );
}

function UpdatesCard() {
  const { t } = useT();
  const u = useUpdater();
  const [version, setVersion] = useState<string | null>(null);
  const desktop = isTauri();
  useEffect(() => {
    installedVersion().then(setVersion);
  }, []);
  const status =
    u.status === "checking" ? t("updates.checking")
      : u.status === "available" && u.update ? t("updates.available", { v: u.update.version })
      : u.status === "none" ? t("updates.upToDate")
      : u.status === "error" ? t("updates.error", { msg: u.error ?? "" })
      : u.lastChecked ? t("updates.lastChecked", { when: fmt.ago(u.lastChecked / 1000) }) : "";
  return (
    <Card title={<><RefreshCw className="h-4 w-4 text-ink-3" /> {t("updates.title")}</>} className="h-full">
      <div className="px-4">
        <Row title={t("updates.installed")} hint={desktop ? status : t("updates.desktopOnly")}>
          <div className="flex items-center gap-2">
            <span className="num text-xs text-ink">{version ? `v${version}` : "—"}</span>
            <Button size="sm" icon={<RefreshCw className="h-3 w-3" />} loading={u.status === "checking"} disabled={!desktop} onClick={() => u.check()}>
              {t("updates.check")}
            </Button>
          </div>
        </Row>
        {u.status === "available" && u.update && (
          <div className="border-b border-line py-3">
            <div className="mb-1 text-[11px] font-medium text-ink">{t("updates.notes")}</div>
            <pre className="max-h-28 overflow-auto font-sans text-[11px] whitespace-pre-wrap text-ink-2">{u.update.notes}</pre>
            <Button size="sm" variant="primary" className="mt-2" onClick={() => u.install()} loading={u.status !== "available"}>
              {t("updates.updateNow")}
            </Button>
          </div>
        )}
        <Row title={t("updates.autoCheck")}>
          <Switch checked={u.autoCheck} onChange={u.setAutoCheck} label={t("updates.autoCheck")} />
        </Row>
        <Row title={t("updates.channel")}>
          <Segmented value={u.channel} onChange={u.setChannel} options={(["stable", "prerelease"] as const).map((c) => ({ value: c, label: t(`updates.channels.${c}`) }))} />
        </Row>
      </div>
    </Card>
  );
}

function ProfilesCard() {
  const { t, tx } = useT();
  const customs = usePrefs((s) => s.customPresets);
  const addPreset = usePrefs((s) => s.addPreset);
  const removePreset = usePrefs((s) => s.removePreset);
  const active = useApp((s) => s.config.activePreset);
  const [name, setName] = useState("");
  const saveCurrent = () => {
    const c = useApp.getState().config;
    const { symbol: _s, timeframe: _tf, start: _a, end: _b, strategy: _st, params: _p, activePreset: _ap, ...rest } = c;
    const id = `custom-${Date.now()}`;
    addPreset({ id, name: name.trim() || t("prefs.saveCurrent"), config: rest });
    useApp.getState().setConfig({ activePreset: id });
    setName("");
    useApp.getState().toast({ kind: "success", title: i18n().t("prefs.presetSaved") });
  };
  const apply = (id: string) => {
    applyPreset(id);
    useApp.getState().toast({ kind: "success", title: i18n().t("prefs.presetApplied") });
  };
  return (
    <Card title={<><Sparkles className="h-4 w-4 text-ink-3" /> {t("prefs.profiles")}</>} className="h-full">
      <div className="p-4">
        <p className="mb-3 text-[11px] text-ink-3">{t("prefs.profilesHint")}</p>
        <div className="divide-y divide-line/70">
          {[...PRESETS.map((p) => ({ id: p.id, name: tx(`presets.${p.id}.name`, p.id), desc: tx(`presets.${p.id}.description`, ""), custom: false })),
            ...customs.map((p) => ({ id: p.id, name: p.name, desc: "", custom: true }))].map((p, i) => (
            <motion.div key={p.id} initial={{ opacity: 0 }} animate={{ opacity: 1 }} transition={{ delay: i * 0.03 }} className="flex items-center gap-3 py-2">
              <div className="min-w-0 flex-1">
                <div className="flex items-center gap-1.5 text-xs font-medium text-ink">
                  {active === p.id && <Check className="h-3 w-3 text-ink" />}
                  {p.name}
                </div>
                {p.desc && <div className="truncate text-[10.5px] text-ink-3">{p.desc}</div>}
              </div>
              <Button size="sm" onClick={() => apply(p.id)}>{t("prefs.apply")}</Button>
              {p.custom && (
                <button className="focus-ring rounded-[3px] text-ink-3 hover:text-neg" onClick={() => removePreset(p.id)} title={t("common.delete")} aria-label={t("common.delete")}>
                  <Trash2 className="h-3.5 w-3.5" />
                </button>
              )}
            </motion.div>
          ))}
        </div>
        <div className="mt-3 flex gap-2 border-t border-line pt-3">
          <TextInput value={name} placeholder={t("prefs.presetName")} onChange={(e) => setName(e.target.value)} className="flex-1" />
          <Button size="sm" variant="primary" icon={<Save className="h-3 w-3" />} onClick={saveCurrent}>{t("prefs.saveCurrent")}</Button>
        </div>
      </div>
    </Card>
  );
}

function BackupCard() {
  const { t } = useT();
  const [replace, setReplace] = useState(false);
  const fileRef = useRef<HTMLInputElement>(null);
  const exportBackup = async () => {
    const engine = await api.backup();
    const local: Record<string, string> = {};
    for (let i = 0; i < localStorage.length; i++) {
      const k = localStorage.key(i)!;
      if (k.startsWith("backaxis-")) local[k] = localStorage.getItem(k)!;
    }
    const data = { format: "backaxis-full-backup", version: 1, created_at: new Date().toISOString(), engine, local };
    await saveTextFile(`BackAxis_backup_${new Date().toISOString().slice(0, 10)}.json`, JSON.stringify(data, null, 1), t("prefs.exportBackup"));
  };
  const importBackup = async (file: File) => {
    try {
      const data = JSON.parse(await file.text());
      if (data.format !== "backaxis-full-backup") throw new Error("Not a BackAxis backup");
      await api.restore(data.engine, replace);
      Object.entries(data.local as Record<string, string>).forEach(([k, v]) => k.startsWith("backaxis-") && localStorage.setItem(k, v));
      useApp.getState().toast({ kind: "success", title: i18n().t("prefs.restored") });
      setTimeout(() => window.location.reload(), 700);
    } catch (e) {
      useApp.getState().toast({ kind: "error", title: i18n().t("prefs.importBackup"), body: (e as Error).message });
    }
  };
  return (
    <Card title={<><Download className="h-4 w-4 text-ink-3" /> {t("prefs.backup")}</>} className="shrink-0">
      <div className="p-4">
        <p className="mb-3 text-[11px] text-ink-3">{t("prefs.backupHint")}</p>
        <div className="flex flex-wrap items-center gap-2">
          <Button size="sm" icon={<Download className="h-3 w-3" />} onClick={exportBackup}>{t("prefs.exportBackup")}</Button>
          <Button size="sm" icon={<Upload className="h-3 w-3" />} onClick={() => fileRef.current?.click()}>{t("prefs.importBackup")}</Button>
          <input ref={fileRef} type="file" accept=".json" hidden onChange={(e) => { const f = e.target.files?.[0]; if (f) importBackup(f); e.target.value = ""; }} />
          <label className="ml-auto flex items-center gap-2 text-[11px] text-ink-2">
            <Switch checked={replace} onChange={setReplace} label={t("prefs.replace")} /> {t("prefs.replace")}
          </label>
        </div>
      </div>
    </Card>
  );
}

/** Comma separated list, committed on blur so separators can be typed freely. */
function ListInput({ value, onChange, placeholder }: { value: string[]; onChange: (v: string[]) => void; placeholder?: string }) {
  const [text, setText] = useState(value.join(", "));
  useEffect(() => setText(value.join(", ")), [value]);
  const commit = () => onChange(text.split(/[,;\s]+/).map((x) => x.trim().toLowerCase()).filter(Boolean));
  return (
    <TextInput value={text} onChange={(e) => setText(e.target.value)} onBlur={commit} onKeyDown={(e) => e.key === "Enter" && commit()} placeholder={placeholder} className="num w-full" />
  );
}

/** Sanitized diagnostics bundle (.zip) with recent engine/app logs and an environment summary. */
function DiagnosticsCard() {
  const { t } = useT();
  const engine = useApp((s) => s.engine);
  const [busy, setBusy] = useState(false);
  const [logDir, setLogDir] = useState<string | null>(null);
  const [schema, setSchema] = useState<number | null>(null);
  useEffect(() => {
    void engineLogDir().then(setLogDir);
    if (engine === "online")
      api
        .diagnosticsEnvironment()
        .then((env) => {
          const db = env.database as { schema_version?: number } | undefined;
          setSchema(db?.schema_version ?? null);
          if (!isTauri() && typeof env.log_dir === "string") setLogDir(env.log_dir);
        })
        .catch(() => undefined);
  }, [engine]);
  const exportZip = async () => {
    setBusy(true);
    try {
      const data = await api.diagnosticsBundle();
      const stamp = new Date().toISOString().slice(0, 19).replace(/[:T]/g, "-");
      const path = await saveBinaryFile(`BackAxis_diagnostics_${stamp}.zip`, data, "application/zip", t("robust.diagnostics.export"));
      if (path) useApp.getState().toast({ kind: "success", title: i18n().t("robust.diagnostics.exported"), body: path });
    } catch (e) {
      useApp.getState().toast({ kind: "error", title: i18n().t("robust.diagnostics.failed"), body: (e as Error).message });
    } finally {
      setBusy(false);
    }
  };
  return (
    <Card className="shrink-0" title={<><FileArchive className="h-4 w-4 text-ink-3" /> {t("robust.diagnostics.title")}</>}>
      <div className="space-y-3 p-4">
        <p className="text-[11px] leading-relaxed text-ink-3">{t("robust.diagnostics.intro")}</p>
        <div className="flex flex-wrap items-center gap-2">
          <Button size="sm" icon={<FileArchive className="h-3 w-3" />} loading={busy} disabled={engine !== "online"} onClick={exportZip}>
            {t("robust.diagnostics.export")}
          </Button>
          {schema !== null && <span className="num ml-auto text-[11px] text-ink-3">{t("robust.diagnostics.schema", { v: schema })}</span>}
        </div>
        {logDir && (
          <div className="text-[11px]">
            <span className="text-ink-3">{t("robust.diagnostics.logDir")}: </span>
            <span className="num break-all text-ink-2" data-selectable>
              {logDir}
            </span>
          </div>
        )}
        <p className="text-[10.5px] leading-relaxed text-ink-3">{t("robust.diagnostics.privacy")}</p>
      </div>
    </Card>
  );
}

export function SettingsView() {
  const { t } = useT();
  const lang = useI18n((s) => s.lang);
  const setLang = useI18n((s) => s.setLang);
  const settings = useApp((s) => s.settings);
  const setSettings = useApp((s) => s.setSettings);
  const themeMode = useApp((s) => s.themeMode);
  const setThemeMode = useApp((s) => s.setThemeMode);
  const setConfig = useApp((s) => s.setConfig);
  const toast = useApp((s) => s.toast);
  const version = useApp((s) => s.engineVersion);
  const prefs = usePrefs();
  const [draft, setDraft] = useState<Settings | null>(settings);

  useEffect(() => setDraft(settings), [settings]);

  const save = async (applyToWorkspace: boolean) => {
    if (!draft) return;
    const s = await api.updateSettings(draft);
    setSettings(s);
    if (applyToWorkspace) setConfig({ initialCapital: s.initial_capital, commissionPct: s.commission_pct, slippagePct: s.slippage_pct, positionSizePct: s.position_size_pct });
    toast({ kind: "success", title: t("settings.saved"), body: applyToWorkspace ? t("settings.savedApplied") : undefined });
  };
  const reset = async () => {
    setSettings(await api.resetSettings());
    toast({ kind: "info", title: t("settings.restored") });
  };
  const clear = async () => {
    if (!window.confirm(t("settings.confirmClear"))) return;
    await api.clearCache();
    toast({ kind: "info", title: t("settings.cleared") });
  };
  const set = <K extends keyof Settings>(k: K, v: Settings[K]) => setDraft((d) => (d ? { ...d, [k]: v } : d));
  const item = (i: number) => ({ initial: { opacity: 0, y: 10 }, animate: { opacity: 1, y: 0 }, transition: { delay: i * 0.04, duration: 0.4, ease: [0.22, 1, 0.36, 1] as const } });

  return (
    <div className="min-h-0 min-w-0 flex-1 overflow-y-auto p-2.5">
      <div className="mx-auto grid max-w-6xl grid-cols-1 gap-2.5 lg:grid-cols-2">
        <motion.div {...item(0)} className="lg:col-span-2">
          <Card title={<><Sparkles className="h-4 w-4 text-ink-3" /> {t("settings.appearance")}</>}>
            <div className="grid grid-cols-1 gap-x-10 px-4 lg:grid-cols-2">
              <div>
                <Row title={t("settings.language")} hint={t("settings.languageHint")}>
                  <Segmented value={lang} onChange={setLang} options={LANGUAGES.map((l) => ({ value: l.value, label: l.label }))} />
                </Row>
                <Row title={t("settings.theme")} hint={t("settings.themeHint")}>
                  <Segmented value={themeMode} onChange={(m: ThemeMode) => setThemeMode(m)} options={(["light", "dark", "system"] as const).map((m) => ({ value: m, label: t(`prefs.themeModes.${m}`) }))} />
                </Row>
                <Row title={t("prefs.density")}>
                  <Segmented value={prefs.density} onChange={(density) => prefs.set({ density })} options={(["compact", "standard", "spacious"] as const).map((d) => ({ value: d, label: t(`prefs.densities.${d}`) }))} />
                </Row>
                <Row title={t("prefs.currency")}>
                  <Segmented value={prefs.currency} onChange={(currency) => prefs.set({ currency })} options={[{ value: "auto" as const, label: t("prefs.currencyAuto") }, { value: "USD" as const, label: "$" }, { value: "EUR" as const, label: "€" }, { value: "GBP" as const, label: "£" }]} />
                </Row>
                <Row title={t("prefs.dateFormat")}>
                  <Segmented value={prefs.dateFormat} onChange={(dateFormat) => prefs.set({ dateFormat })} options={(["iso", "dmy", "mdy"] as const).map((d) => ({ value: d, label: t(`prefs.dateFormats.${d}`) }))} />
                </Row>
                <Row title={t("prefs.decimals")}>
                  <NumberInput value={prefs.decimals} onChange={(decimals) => prefs.set({ decimals })} min={0} max={4} integer className="w-[64px]" />
                </Row>
              </div>
              <div className="border-line py-3.5 lg:border-l lg:pl-10">
                <div className="text-xs font-medium text-ink">{t("settings.accent")}</div>
                <div className="mt-0.5 mb-3.5 text-[11px] text-ink-3">{t("settings.accentHint")}</div>
                <AccentPicker />
                <div className="mt-5 border-t border-line pt-4">
                  <div className="mb-2 flex items-center gap-1.5 text-xs font-medium text-ink"><LayoutTemplate className="h-3.5 w-3.5 text-ink-3" /> {t("prefs.workspace")}</div>
                  <div className="grid grid-cols-2 gap-2">
                    {(["standard", "chart", "tearsheet", "compact"] as const).map((l) => (
                      <button key={l} onClick={() => applyLayout(l)}
                        className={clsx("rounded-[5px] border px-3 py-2 text-left text-xs transition-colors", prefs.layout === l ? "border-accent bg-accent-soft text-ink" : "border-line text-ink-2 hover:border-line-strong")}>
                        {t(`prefs.layouts.${l}`)}
                      </button>
                    ))}
                  </div>
                  <button className="mt-2 flex items-center gap-1 text-[11px] text-ink-3 hover:text-ink" onClick={() => {
                    ["backaxis-preferences"].forEach((k) => localStorage.removeItem(k));
                    Object.keys(localStorage).filter((k) => k.startsWith("backaxis-acc-")).forEach((k) => localStorage.removeItem(k));
                    applyLayout("standard");
                    usePrefs.getState().set({ studies: [], oscillator: null, hotkeys: DEFAULT_HOTKEYS });
                    toast({ kind: "info", title: t("prefs.resetDone") });
                  }}>
                    <RotateCcw className="h-3 w-3" /> {t("prefs.reset")}
                  </button>
                </div>
              </div>
            </div>
          </Card>
        </motion.div>

        <motion.div {...item(1)}><UpdatesCard /></motion.div>
        <motion.div {...item(2)}><ProfilesCard /></motion.div>

        <motion.div {...item(3)}>
          <Card title={<><SlidersHorizontal className="h-4 w-4 text-ink-3" /> {t("settings.defaults")}</>} className="h-full">
            {!draft ? (
              <div className="space-y-3 p-4">{Array.from({ length: 5 }).map((_, i) => <Skeleton key={i} className="h-8" />)}</div>
            ) : (
              <div className="space-y-4 p-4">
                <div>
                  <Label>{t("settings.initialCapital")}</Label>
                  <NumberInput value={draft.initial_capital} onChange={(v) => set("initial_capital", v)} min={1} step={1000} />
                </div>
                <div className="grid grid-cols-2 gap-3">
                  <div>
                    <Label hint={t("settings.commissionHint")}>{t("settings.commission")}</Label>
                    <NumberInput value={draft.commission_pct} onChange={(v) => set("commission_pct", v)} min={0} max={10} step={0.01} suffix="%" />
                  </div>
                  <div>
                    <Label hint={t("settings.slippageHint")}>{t("settings.slippage")}</Label>
                    <NumberInput value={draft.slippage_pct} onChange={(v) => set("slippage_pct", v)} min={0} max={10} step={0.01} suffix="%" />
                  </div>
                </div>
                <div>
                  <Label hint={t("settings.positionHint")}>{t("settings.positionSize")}</Label>
                  <NumberInput value={draft.position_size_pct} onChange={(v) => set("position_size_pct", v)} min={1} max={100} step={5} suffix="%" />
                </div>
                <div>
                  <Label hint={t("settings.exchangeHint")}>{t("settings.exchange")}</Label>
                  <Select value={draft.crypto_exchange} onChange={(v) => set("crypto_exchange", v)} options={EXCHANGES} />
                </div>
                <div>
                  <Label hint={t("robust.settings.fallbackHint")}>{t("robust.settings.fallbackExchanges")}</Label>
                  <ListInput value={draft.crypto_fallback_exchanges ?? []} onChange={(v) => set("crypto_fallback_exchanges", v)} placeholder="kraken, coinbase, okx" />
                </div>
                <div className="flex flex-wrap gap-2 border-t border-line pt-4">
                  <Button variant="primary" icon={<Save className="h-3.5 w-3.5" />} onClick={() => save(true)}>{t("settings.saveApply")}</Button>
                  <Button onClick={() => save(false)}>{t("settings.saveOnly")}</Button>
                  <Button variant="ghost" icon={<RotateCcw className="h-3.5 w-3.5" />} onClick={reset}>{t("settings.restore")}</Button>
                </div>
              </div>
            )}
          </Card>
        </motion.div>

        <motion.div {...item(4)} className="flex flex-col gap-2.5">
          <Card className="shrink-0" title={<><Keyboard className="h-4 w-4 text-ink-3" /> {t("settings.shortcuts")}</>}
            actions={<Button size="sm" variant="ghost" onClick={() => useApp.getState().setShortcutsOpen(true)}>{t("journal.edit")}</Button>}>
            <div className="divide-y divide-line/70 px-4 py-2">
              {(Object.keys(DEFAULT_HOTKEYS) as (keyof typeof DEFAULT_HOTKEYS)[]).map((k) => (
                <div key={k} className="flex items-center justify-between py-1.5 text-xs">
                  <span className="text-ink-2">{t(`shortcutsDialog.actions.${k}`)}</span>
                  <kbd>{prettyCombo(prefs.hotkeys[k])}</kbd>
                </div>
              ))}
              <div className="flex items-center justify-between py-1.5 text-xs">
                <span className="text-ink-2">{t("settings.shortcutList.views")}</span>
                <kbd>Ctrl 1 – 9</kbd>
              </div>
            </div>
          </Card>
          <BackupCard />
          <DiagnosticsCard />
          <NotificationsCard />
          <Card className="shrink-0" title={<><Trash2 className="h-4 w-4 text-ink-3" /> {t("settings.storage")}</>}>
            <div className="px-4">
              <Row title={t("settings.cache")} hint={t("settings.cacheHint")}>
                <Button variant="danger" icon={<Trash2 className="h-3.5 w-3.5" />} onClick={clear}>{t("settings.clearCache")}</Button>
              </Row>
            </div>
          </Card>
        </motion.div>

        <motion.div {...item(5)} className="lg:col-span-2">
          <McpCard />
        </motion.div>

        <motion.div {...item(6)} className="lg:col-span-2">
          <Card title={<><Info className="h-4 w-4 text-ink-3" /> {t("settings.about")}</>}>
            <div className="flex items-center gap-4 p-4">
              <Logo size={40} />
              <div className="flex-1">
                <div className="text-sm font-semibold text-ink">BackAxis</div>
                <div className="text-xs text-ink-2">{t("settings.aboutLine", { v: version ?? "—" })}</div>
                <div className="mt-1 text-[11px] text-ink-3">{t("settings.license")}</div>
                <p className="mt-2 max-w-2xl text-[11px] leading-relaxed text-ink-3">
                  <span className="font-medium text-ink-2">{t("legal.title")}.</span> {t("legal.disclaimer")}
                </p>
              </div>
              <Button size="sm" variant="ghost" icon={<LifeBuoy className="h-3.5 w-3.5" />} title={t("onboarding.reopenHint")} onClick={openOnboarding}>
                {t("onboarding.reopen")}
              </Button>
              <a href="https://github.com/miguelserrac/BackAxis" target="_blank" rel="noreferrer"
                onClick={(e) => { e.preventDefault(); openExternal("https://github.com/miguelserrac/BackAxis"); }}
                className="inline-flex h-8 items-center gap-1.5 rounded-[5px] border border-line px-3 text-xs font-medium text-ink transition-colors hover:bg-surface-2">
                <ExternalLink className="h-3.5 w-3.5" /> miguelserrac
              </a>
            </div>
          </Card>
        </motion.div>
      </div>
    </div>
  );
}
