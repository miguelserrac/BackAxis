import { ExternalLink, Info, Keyboard, Palette, RotateCcw, Save, SlidersHorizontal, Trash2 } from "lucide-react";
import { useEffect, useState } from "react";
import { Logo } from "../components/layout/Ribbon";
import { Button } from "../components/ui/Button";
import { Label, NumberInput, Segmented, Select } from "../components/ui/Field";
import { Card, Skeleton } from "../components/ui/Misc";
import { api } from "../lib/api";
import { openExternal } from "../lib/tauri";
import type { Settings } from "../lib/types";
import { useApp } from "../store/app";

const SHORTCUTS: [string, string][] = [
  ["Ctrl R", "Run backtest"],
  ["Ctrl K", "Quick ticker search & command palette"],
  ["Ctrl E", "Export trade log to CSV"],
  ["Ctrl S", "Save backtest"],
  ["Ctrl B", "Toggle parameters panel"],
  ["Ctrl J", "Toggle bottom panel"],
  ["Ctrl 1 – 5", "Switch module"],
];

const EXCHANGES = ["binance", "okx", "kucoin", "kraken", "bybit", "coinbase", "bitstamp"].map((e) => ({ value: e, label: e }));

export function SettingsView() {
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
    toast({ kind: "success", title: "Settings saved", body: applyToWorkspace ? "Defaults applied to the current workspace." : undefined });
  };

  const reset = async () => {
    const s = await api.resetSettings();
    setSettings(s);
    toast({ kind: "info", title: "Settings restored to defaults" });
  };

  const clear = async () => {
    if (!window.confirm("Delete all cached market data?")) return;
    await api.clearCache();
    toast({ kind: "info", title: "Cache cleared" });
  };

  const set = <K extends keyof Settings>(k: K, v: Settings[K]) => setDraft((d) => (d ? { ...d, [k]: v } : d));

  return (
    <div className="min-h-0 min-w-0 flex-1 overflow-y-auto p-2.5">
      <div className="mx-auto grid max-w-5xl grid-cols-1 gap-2.5 lg:grid-cols-2">
        <Card title={<><SlidersHorizontal className="h-4 w-4 text-ink-3" /> Backtest defaults</>} className="lg:row-span-2">
          {!draft ? (
            <div className="space-y-3 p-4">{Array.from({ length: 5 }).map((_, i) => <Skeleton key={i} className="h-8" />)}</div>
          ) : (
            <div className="space-y-4 p-4">
              <div>
                <Label>Initial capital</Label>
                <NumberInput value={draft.initial_capital} onChange={(v) => set("initial_capital", v)} min={1} step={1000} prefix="$" />
              </div>
              <div className="grid grid-cols-2 gap-3">
                <div>
                  <Label hint="% of notional, per side">Commission</Label>
                  <NumberInput value={draft.commission_pct} onChange={(v) => set("commission_pct", v)} min={0} max={10} step={0.01} suffix="%" />
                </div>
                <div>
                  <Label hint="% of price">Slippage</Label>
                  <NumberInput value={draft.slippage_pct} onChange={(v) => set("slippage_pct", v)} min={0} max={10} step={0.01} suffix="%" />
                </div>
              </div>
              <div>
                <Label hint="% of equity per trade">Position size</Label>
                <NumberInput value={draft.position_size_pct} onChange={(v) => set("position_size_pct", v)} min={1} max={100} step={5} suffix="%" />
              </div>
              <div>
                <Label hint="falls back automatically if unavailable">Crypto exchange (ccxt)</Label>
                <Select value={draft.crypto_exchange} onChange={(v) => set("crypto_exchange", v)} options={EXCHANGES} />
              </div>
              <div className="flex flex-wrap gap-2 border-t border-line pt-4">
                <Button variant="primary" icon={<Save className="h-3.5 w-3.5" />} onClick={() => save(true)}>
                  Save &amp; apply to workspace
                </Button>
                <Button onClick={() => save(false)}>Save only</Button>
                <Button variant="ghost" icon={<RotateCcw className="h-3.5 w-3.5" />} onClick={reset}>
                  Restore defaults
                </Button>
              </div>
            </div>
          )}
        </Card>

        <Card title={<><Palette className="h-4 w-4 text-ink-3" /> Appearance &amp; storage</>}>
          <div className="space-y-4 p-4">
            <div className="flex items-center justify-between">
              <div>
                <div className="text-xs font-medium text-ink">Theme</div>
                <div className="text-[11px] text-ink-3">Light is the default workspace theme.</div>
              </div>
              <Segmented value={theme} onChange={setTheme} options={[{ value: "light", label: "Light" }, { value: "dark", label: "Dark" }]} />
            </div>
            <div className="flex items-center justify-between border-t border-line pt-4">
              <div>
                <div className="text-xs font-medium text-ink">Market data cache</div>
                <div className="text-[11px] text-ink-3">Remove every downloaded candle from backaxis_cache.db.</div>
              </div>
              <Button variant="danger" icon={<Trash2 className="h-3.5 w-3.5" />} onClick={clear}>
                Clear cache
              </Button>
            </div>
          </div>
        </Card>

        <Card title={<><Keyboard className="h-4 w-4 text-ink-3" /> Keyboard shortcuts</>}>
          <div className="divide-y divide-line/70 px-4 py-2">
            {SHORTCUTS.map(([k, d]) => (
              <div key={k} className="flex items-center justify-between py-1.5 text-xs">
                <span className="text-ink-2">{d}</span>
                <kbd>{k}</kbd>
              </div>
            ))}
          </div>
        </Card>

        <Card title={<><Info className="h-4 w-4 text-ink-3" /> About</>} className="lg:col-span-2">
          <div className="flex items-center gap-4 p-4">
            <Logo size={44} />
            <div className="flex-1">
              <div className="text-sm font-semibold text-ink">BackAxis</div>
              <div className="text-xs text-ink-2">Visual backtesting and quantitative analysis workspace · engine v{version ?? "—"}</div>
              <div className="mt-1 text-[11px] text-ink-3">© 2026 Miguel Serra Cortés · Released under the MIT License</div>
            </div>
            <a
              href="https://github.com/miguelserrac/BackAxis"
              target="_blank"
              rel="noreferrer"
              onClick={(e) => {
                e.preventDefault();
                openExternal("https://github.com/miguelserrac/BackAxis");
              }}
              className="inline-flex h-8 items-center gap-1.5 rounded-md border border-line px-3 text-xs font-medium text-ink hover:bg-surface-2"
            >
              <ExternalLink className="h-3.5 w-3.5" /> miguelserrac
            </a>
          </div>
        </Card>
      </div>
    </div>
  );
}
