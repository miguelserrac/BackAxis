import clsx from "clsx";
import { Activity, ChevronDown, Coins, RotateCcw, ShieldAlert, SlidersHorizontal } from "lucide-react";
import { useState } from "react";
import type { ParamSpec } from "../../lib/types";
import { resolveParams, useApp } from "../../store/app";
import { IconButton } from "../ui/Button";
import { Label, NumberInput, Select, Slider, Switch } from "../ui/Field";
import { Badge, Section, Skeleton } from "../ui/Misc";

const CATEGORY_TONE: Record<string, "accent" | "pos" | "warn" | "neutral"> = {
  Trend: "accent",
  "Mean reversion": "pos",
  Volatility: "warn",
  Momentum: "neutral",
};

function ParamControl({ spec, value, onChange }: { spec: ParamSpec; value: number | string; onChange: (v: number | string) => void }) {
  if (spec.type === "choice") {
    return (
      <div>
        <Label>{spec.label}</Label>
        <Select value={String(value)} onChange={onChange} options={(spec.options ?? []).map((o) => ({ value: o, label: o }))} />
      </div>
    );
  }
  const num = Number(value);
  const min = spec.min ?? 0;
  const max = spec.max ?? 100;
  const step = spec.step ?? 1;
  return (
    <div>
      <div className="mb-1 flex items-center justify-between gap-2">
        <span className="text-[11px] font-medium text-ink-2">{spec.label}</span>
        <NumberInput value={num} onChange={onChange} min={min} max={max} step={step} integer={spec.type === "int"} className="w-[74px]" />
      </div>
      <Slider value={num} min={min} max={max} step={step} onChange={onChange} />
    </div>
  );
}

export function SidePanel() {
  const strategies = useApp((s) => s.strategies);
  const config = useApp((s) => s.config);
  const setConfig = useApp((s) => s.setConfig);
  const setParam = useApp((s) => s.setParam);
  const resetParams = useApp((s) => s.resetParams);
  const [listOpen, setListOpen] = useState(false);

  const active = strategies.find((s) => s.id === config.strategy);
  const params = resolveParams(config, strategies);

  return (
    <aside className="glass flex w-[288px] shrink-0 flex-col overflow-hidden border-y-0 border-l-0">
      <div className="flex h-10 shrink-0 items-center justify-between border-b border-line px-3.5">
        <span className="text-[13px] font-semibold text-ink">Strategy &amp; Risk</span>
        <IconButton label="Reset parameters to defaults" onClick={resetParams}>
          <RotateCcw className="h-3.5 w-3.5" />
        </IconButton>
      </div>
      <div className="min-h-0 flex-1 overflow-y-auto">
        <Section title="Strategy" icon={<Activity className="h-3.5 w-3.5" />}>
          {!active ? (
            <Skeleton className="h-16" />
          ) : (
            <div className="relative">
              <button
                onClick={() => setListOpen((o) => !o)}
                className="focus-ring flex w-full items-start gap-2 rounded-lg border border-line bg-surface-solid p-2.5 text-left transition-colors hover:border-line-strong"
              >
                <div className="min-w-0 flex-1">
                  <div className="flex items-center gap-1.5">
                    <span className="truncate text-[13px] font-semibold text-ink">{active.name}</span>
                  </div>
                  <div className="mt-1">
                    <Badge tone={CATEGORY_TONE[active.category] ?? "neutral"}>{active.category}</Badge>
                  </div>
                </div>
                <ChevronDown className={clsx("mt-0.5 h-4 w-4 text-ink-3 transition-transform", listOpen && "rotate-180")} />
              </button>
              {listOpen && (
                <div className="animate-pop mt-1 overflow-hidden rounded-lg border border-line bg-surface-solid shadow-panel">
                  {strategies.map((s) => (
                    <button
                      key={s.id}
                      onClick={() => {
                        setConfig({ strategy: s.id });
                        setListOpen(false);
                      }}
                      className={clsx(
                        "flex w-full flex-col items-start gap-0.5 border-b border-line px-2.5 py-2 text-left last:border-b-0",
                        s.id === active.id ? "bg-accent-soft" : "hover:bg-surface-2",
                      )}
                    >
                      <span className={clsx("text-xs font-semibold", s.id === active.id ? "text-accent" : "text-ink")}>{s.name}</span>
                      <span className="line-clamp-2 text-[11px] text-ink-3">{s.description}</span>
                    </button>
                  ))}
                </div>
              )}
              <p className="mt-2 text-[11.5px] leading-relaxed text-ink-3">{active.description}</p>
            </div>
          )}
        </Section>

        <Section title="Parameters" icon={<SlidersHorizontal className="h-3.5 w-3.5" />}>
          <div className="space-y-3">
            {active
              ? active.params.map((p) => <ParamControl key={p.key} spec={p} value={params[p.key]} onChange={(v) => setParam(p.key, v)} />)
              : [0, 1, 2].map((i) => <Skeleton key={i} className="h-9" />)}
          </div>
        </Section>

        <Section title="Risk management" icon={<ShieldAlert className="h-3.5 w-3.5" />}>
          <div className="space-y-3">
            <div>
              <div className="mb-1 flex items-center justify-between">
                <span className="text-[11px] font-medium text-ink-2">Position size</span>
                <NumberInput value={config.positionSizePct} onChange={(v) => setConfig({ positionSizePct: v })} min={1} max={100} step={5} suffix="%" className="w-[74px]" />
              </div>
              <Slider value={config.positionSizePct} min={1} max={100} step={1} onChange={(v) => setConfig({ positionSizePct: v })} />
            </div>
            <div className="flex items-center justify-between gap-2">
              <label className="flex items-center gap-2 text-[11px] font-medium text-ink-2">
                <Switch checked={config.stopLossEnabled} onChange={(v) => setConfig({ stopLossEnabled: v })} label="Stop-loss" />
                Stop-loss
              </label>
              <NumberInput value={config.stopLossPct} onChange={(v) => setConfig({ stopLossPct: v })} min={0.1} max={90} step={0.5} suffix="%" className="w-[74px]" disabled={!config.stopLossEnabled} />
            </div>
            <div className="flex items-center justify-between gap-2">
              <label className="flex items-center gap-2 text-[11px] font-medium text-ink-2">
                <Switch checked={config.takeProfitEnabled} onChange={(v) => setConfig({ takeProfitEnabled: v })} label="Take-profit" />
                Take-profit
              </label>
              <NumberInput value={config.takeProfitPct} onChange={(v) => setConfig({ takeProfitPct: v })} min={0.1} max={1000} step={0.5} suffix="%" className="w-[74px]" disabled={!config.takeProfitEnabled} />
            </div>
          </div>
        </Section>

        <Section title="Capital & costs" icon={<Coins className="h-3.5 w-3.5" />}>
          <div className="grid grid-cols-2 gap-2.5">
            <div className="col-span-2">
              <Label>Initial capital</Label>
              <NumberInput value={config.initialCapital} onChange={(v) => setConfig({ initialCapital: v })} min={1} step={1000} prefix="$" />
            </div>
            <div>
              <Label hint="per side">Commission</Label>
              <NumberInput value={config.commissionPct} onChange={(v) => setConfig({ commissionPct: v })} min={0} max={10} step={0.01} suffix="%" />
            </div>
            <div>
              <Label>Slippage</Label>
              <NumberInput value={config.slippagePct} onChange={(v) => setConfig({ slippagePct: v })} min={0} max={10} step={0.01} suffix="%" />
            </div>
          </div>
          <p className="mt-2.5 text-[11px] leading-relaxed text-ink-3">
            Signals are computed on the close of bar <span className="num">t</span> and filled at the open of <span className="num">t+1</span>.
          </p>
        </Section>
      </div>
    </aside>
  );
}
