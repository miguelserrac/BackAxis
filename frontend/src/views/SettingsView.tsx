import clsx from "clsx";
import { Check, ExternalLink, Info, Keyboard, Languages, Palette, Pipette, RotateCcw, Save, SlidersHorizontal, Trash2 } from "lucide-react";
import { motion } from "motion/react";
import { useEffect, useState, type ReactNode } from "react";
import { Button } from "../components/ui/Button";
import { Label, NumberInput, Segmented, Select } from "../components/ui/Field";
import { Logo } from "../components/ui/Logo";
import { Card, Skeleton } from "../components/ui/Misc";
import { LANGUAGES, useI18n, useT, type TKey } from "../i18n";
import { api } from "../lib/api";
import { ACCENT_ORDER, ACCENTS, resolveAccent, useAppearance, type AccentId } from "../lib/appearance";
import { openExternal } from "../lib/tauri";
import type { Settings } from "../lib/types";
import { useApp } from "../store/app";

const SHORTCUTS: [string, TKey][] = [
  ["Ctrl R", "settings.shortcutList.run"],
  ["Ctrl K", "settings.shortcutList.palette"],
  ["Ctrl E", "settings.shortcutList.export"],
  ["Ctrl S", "settings.shortcutList.save"],
  ["Ctrl B", "settings.shortcutList.side"],
  ["Ctrl J", "settings.shortcutList.bottom"],
  ["Ctrl 1 – 5", "settings.shortcutList.views"],
];

const EXCHANGES = ["binance", "okx", "kucoin", "kraken", "bybit", "coinbase", "bitstamp"].map((e) => ({ value: e, label: e }));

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
              <button className="group" onClick={() => setAccent(id)} title={t(`settings.accents.${id}`)}>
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

export function SettingsView() {
  const { t } = useT();
  const lang = useI18n((s) => s.lang);
  const setLang = useI18n((s) => s.setLang);
  const settings = useApp((s) => s.settings);
  const setSettings = useApp((s) => s.setSettings);
  const theme = useApp((s) => s.theme);
  const setTheme = useApp((s) => s.setTheme);
  const setConfig = useApp((s) => s.setConfig);
  const toast = useApp((s) => s.toast);
  const version = useApp((s) => s.engineVersion);
  const [draft, setDraft] = useState<Settings | null>(settings);

  useEffect(() => setDraft(settings), [settings]);

  const save = async (applyToWorkspace: boolean) => {
    if (!draft) return;
    const s = await api.updateSettings(draft);
    setSettings(s);
    if (applyToWorkspace) {
      setConfig({ initialCapital: s.initial_capital, commissionPct: s.commission_pct, slippagePct: s.slippage_pct, positionSizePct: s.position_size_pct });
    }
    toast({ kind: "success", title: t("settings.saved"), body: applyToWorkspace ? t("settings.savedApplied") : undefined });
  };

  const reset = async () => {
    const s = await api.resetSettings();
    setSettings(s);
    toast({ kind: "info", title: t("settings.restored") });
  };

  const clear = async () => {
    if (!window.confirm(t("settings.confirmClear"))) return;
    await api.clearCache();
    toast({ kind: "info", title: t("settings.cleared") });
  };

  const set = <K extends keyof Settings>(k: K, v: Settings[K]) => setDraft((d) => (d ? { ...d, [k]: v } : d));

  const item = (i: number) => ({
    initial: { opacity: 0, y: 10 },
    animate: { opacity: 1, y: 0 },
    transition: { delay: i * 0.05, duration: 0.4, ease: [0.22, 1, 0.36, 1] as const },
  });

  return (
    <div className="min-h-0 min-w-0 flex-1 overflow-y-auto p-2.5">
      <div className="mx-auto grid max-w-5xl grid-cols-1 gap-2.5 lg:grid-cols-2">
        <motion.div {...item(0)} className="lg:col-span-2">
          <Card title={<><Palette className="h-4 w-4 text-ink-3" /> {t("settings.appearance")}</>}>
            <div className="grid grid-cols-1 gap-x-10 px-4 lg:grid-cols-2">
              <div>
                <Row title={t("settings.language")} hint={t("settings.languageHint")}>
                  <div className="flex items-center gap-2">
                    <Languages className="h-3.5 w-3.5 text-ink-3" />
                    <Segmented value={lang} onChange={setLang} options={LANGUAGES.map((l) => ({ value: l.value, label: l.label }))} />
                  </div>
                </Row>
                <Row title={t("settings.theme")} hint={t("settings.themeHint")}>
                  <Segmented value={theme} onChange={setTheme} options={[{ value: "light", label: t("settings.light") }, { value: "dark", label: t("settings.dark") }]} />
                </Row>
              </div>
              <div className="border-line py-3.5 lg:border-l lg:pl-10">
                <div className="text-xs font-medium text-ink">{t("settings.accent")}</div>
                <div className="mt-0.5 mb-3.5 text-[11px] text-ink-3">{t("settings.accentHint")}</div>
                <AccentPicker />
              </div>
            </div>
          </Card>
        </motion.div>

        <motion.div {...item(1)} className="lg:row-span-2">
          <Card title={<><SlidersHorizontal className="h-4 w-4 text-ink-3" /> {t("settings.defaults")}</>} className="h-full">
            {!draft ? (
              <div className="space-y-3 p-4">{Array.from({ length: 5 }).map((_, i) => <Skeleton key={i} className="h-8" />)}</div>
            ) : (
              <div className="space-y-4 p-4">
                <div>
                  <Label>{t("settings.initialCapital")}</Label>
                  <NumberInput value={draft.initial_capital} onChange={(v) => set("initial_capital", v)} min={1} step={1000} prefix="$" />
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
                <div className="flex flex-wrap gap-2 border-t border-line pt-4">
                  <Button variant="primary" icon={<Save className="h-3.5 w-3.5" />} onClick={() => save(true)}>
                    {t("settings.saveApply")}
                  </Button>
                  <Button onClick={() => save(false)}>{t("settings.saveOnly")}</Button>
                  <Button variant="ghost" icon={<RotateCcw className="h-3.5 w-3.5" />} onClick={reset}>
                    {t("settings.restore")}
                  </Button>
                </div>
              </div>
            )}
          </Card>
        </motion.div>

        <motion.div {...item(2)}>
          <Card title={<><Trash2 className="h-4 w-4 text-ink-3" /> {t("settings.storage")}</>}>
            <div className="px-4">
              <Row title={t("settings.cache")} hint={t("settings.cacheHint")}>
                <Button variant="danger" icon={<Trash2 className="h-3.5 w-3.5" />} onClick={clear}>
                  {t("settings.clearCache")}
                </Button>
              </Row>
            </div>
          </Card>
        </motion.div>

        <motion.div {...item(3)}>
          <Card title={<><Keyboard className="h-4 w-4 text-ink-3" /> {t("settings.shortcuts")}</>}>
            <div className="divide-y divide-line/70 px-4 py-2">
              {SHORTCUTS.map(([k, d]) => (
                <div key={k} className="flex items-center justify-between py-1.5 text-xs">
                  <span className="text-ink-2">{t(d)}</span>
                  <kbd>{k}</kbd>
                </div>
              ))}
            </div>
          </Card>
        </motion.div>

        <motion.div {...item(4)} className="lg:col-span-2">
          <Card title={<><Info className="h-4 w-4 text-ink-3" /> {t("settings.about")}</>}>
            <div className="flex items-center gap-4 p-4">
              <Logo size={40} />
              <div className="flex-1">
                <div className="text-sm font-semibold text-ink">BackAxis</div>
                <div className="text-xs text-ink-2">{t("settings.aboutLine", { v: version ?? "—" })}</div>
                <div className="mt-1 text-[11px] text-ink-3">{t("settings.license")}</div>
              </div>
              <a
                href="https://github.com/miguelserrac/BackAxis"
                target="_blank"
                rel="noreferrer"
                onClick={(e) => {
                  e.preventDefault();
                  openExternal("https://github.com/miguelserrac/BackAxis");
                }}
                className="inline-flex h-8 items-center gap-1.5 rounded-[5px] border border-line px-3 text-xs font-medium text-ink transition-colors hover:bg-surface-2"
              >
                <ExternalLink className="h-3.5 w-3.5" /> miguelserrac
              </a>
            </div>
          </Card>
        </motion.div>
      </div>
    </div>
  );
}
