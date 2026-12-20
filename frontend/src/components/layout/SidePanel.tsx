import clsx from "clsx";
import { Activity, ChevronDown, Coins, RotateCcw, ShieldAlert, SlidersHorizontal } from "lucide-react";
import { AnimatePresence, motion } from "motion/react";
import { useState } from "react";
import { useT } from "../../i18n";
import type { ParamSpec } from "../../lib/types";
import { resolveParams, useApp } from "../../store/app";
import { IconButton } from "../ui/Button";
import { Label, NumberInput, Select, Slider, Switch } from "../ui/Field";
import { Badge, Section, Skeleton } from "../ui/Misc";

function ParamControl({ strategyId, spec, value, onChange }: { strategyId: string; spec: ParamSpec; value: number | string; onChange: (v: number | string) => void }) {
  const { param, option } = useT();
  const label = param(strategyId, spec.key, spec.label);
  if (spec.type === "choice") {
    return (
      <div>
        <Label>{label}</Label>
        <Select value={String(value)} onChange={onChange} options={(spec.options ?? []).map((o) => ({ value: o, label: option(o) }))} />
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
        <span className="text-[11px] font-medium text-ink-2">{label}</span>
        <NumberInput value={num} onChange={onChange} min={min} max={max} step={step} integer={spec.type === "int"} className="w-[74px]" />
      </div>
      <Slider value={num} min={min} max={max} step={step} onChange={onChange} />
    </div>
  );
}

export function SidePanel() {
  const { t, strategyName, strategyDesc, category } = useT();
  const strategies = useApp((s) => s.strategies);
  const config = useApp((s) => s.config);
  const setConfig = useApp((s) => s.setConfig);
  const setParam = useApp((s) => s.setParam);
  const resetParams = useApp((s) => s.resetParams);
  const [listOpen, setListOpen] = useState(false);

  const active = strategies.find((s) => s.id === config.strategy);
  const params = resolveParams(config, strategies);

  return (
    <motion.aside
      initial={{ width: 0, opacity: 0 }}
      animate={{ width: 288, opacity: 1 }}
      exit={{ width: 0, opacity: 0 }}
      transition={{ type: "spring", stiffness: 420, damping: 42, opacity: { duration: 0.18 } }}
      className="glass flex shrink-0 flex-col overflow-hidden border-y-0 border-l-0"
    >
      <div className="flex w-[288px] min-h-0 flex-1 flex-col">
        <div className="flex h-10 shrink-0 items-center justify-between border-b border-line px-3.5">
          <span className="text-[13px] font-semibold text-ink">{t("side.title")}</span>
          <IconButton label={t("side.reset")} onClick={resetParams}>
            <RotateCcw className="h-3.5 w-3.5" />
          </IconButton>
        </div>
        <div className="min-h-0 flex-1 overflow-y-auto">
          <Section title={t("side.strategy")} icon={<Activity className="h-3.5 w-3.5" />}>
            {!active ? (
              <Skeleton className="h-16" />
            ) : (
              <div className="relative">
                <button
                  onClick={() => setListOpen((o) => !o)}
                  className="focus-ring flex w-full items-start gap-2 rounded-[5px] border border-line bg-surface-solid p-2.5 text-left transition-colors hover:border-line-strong"
                >
                  <div className="min-w-0 flex-1">
                    <div className="truncate text-[13px] font-semibold text-ink">{strategyName(active.id, active.name)}</div>
                    <div className="mt-1">
                      <Badge>{category(active.category)}</Badge>
                    </div>
                  </div>
                  <ChevronDown className={clsx("mt-0.5 h-4 w-4 text-ink-3 transition-transform duration-300", listOpen && "rotate-180")} />
                </button>
                <AnimatePresence initial={false}>
                  {listOpen && (
                    <motion.div
                      initial={{ height: 0, opacity: 0 }}
                      animate={{ height: "auto", opacity: 1 }}
                      exit={{ height: 0, opacity: 0 }}
                      transition={{ duration: 0.24, ease: [0.22, 1, 0.36, 1] }}
                      className="overflow-hidden"
                    >
                      <div className="mt-1 overflow-hidden rounded-[5px] border border-line bg-surface-solid">
                        {strategies.map((s, i) => (
                          <motion.button
                            key={s.id}
                            initial={{ opacity: 0, x: -4 }}
                            animate={{ opacity: 1, x: 0 }}
                            transition={{ delay: i * 0.03, duration: 0.2 }}
                            onClick={() => {
                              setConfig({ strategy: s.id });
                              setListOpen(false);
                            }}
                            className={clsx(
                              "relative flex w-full flex-col items-start gap-0.5 border-b border-line px-2.5 py-2 text-left last:border-b-0",
                              s.id === active.id ? "bg-surface-3" : "hover:bg-surface-2",
                            )}
                          >
                            {s.id === active.id && <span className="absolute inset-y-0 left-0 w-[2px] bg-accent" />}
                            <span className="text-xs font-semibold text-ink">{strategyName(s.id, s.name)}</span>
                            <span className="line-clamp-2 text-[11px] text-ink-3">{strategyDesc(s.id, s.description)}</span>
                          </motion.button>
                        ))}
                      </div>
                    </motion.div>
                  )}
                </AnimatePresence>
                <AnimatePresence mode="wait">
                  <motion.p
                    key={active.id}
                    initial={{ opacity: 0, y: 3 }}
                    animate={{ opacity: 1, y: 0 }}
                    exit={{ opacity: 0, y: -3 }}
                    transition={{ duration: 0.18 }}
                    className="mt-2 text-[11.5px] leading-relaxed text-ink-3"
                  >
                    {strategyDesc(active.id, active.description)}
                  </motion.p>
                </AnimatePresence>
              </div>
            )}
          </Section>

          <Section title={t("side.parameters")} icon={<SlidersHorizontal className="h-3.5 w-3.5" />}>
            <AnimatePresence mode="wait">
              <motion.div
                key={active?.id ?? "loading"}
                initial={{ opacity: 0, y: 4 }}
                animate={{ opacity: 1, y: 0 }}
                exit={{ opacity: 0 }}
                transition={{ duration: 0.2 }}
                className="space-y-3"
              >
                {active
                  ? active.params.map((p) => <ParamControl key={p.key} strategyId={active.id} spec={p} value={params[p.key]} onChange={(v) => setParam(p.key, v)} />)
                  : [0, 1, 2].map((i) => <Skeleton key={i} className="h-9" />)}
              </motion.div>
            </AnimatePresence>
          </Section>

          <Section title={t("side.risk")} icon={<ShieldAlert className="h-3.5 w-3.5" />}>
            <div className="space-y-3">
              <div>
                <div className="mb-1 flex items-center justify-between">
                  <span className="text-[11px] font-medium text-ink-2">{t("side.positionSize")}</span>
                  <NumberInput value={config.positionSizePct} onChange={(v) => setConfig({ positionSizePct: v })} min={1} max={100} step={5} suffix="%" className="w-[74px]" />
                </div>
                <Slider value={config.positionSizePct} min={1} max={100} step={1} onChange={(v) => setConfig({ positionSizePct: v })} />
              </div>
              <div className="flex items-center justify-between gap-2">
                <label className="flex items-center gap-2 text-[11px] font-medium text-ink-2">
                  <Switch checked={config.stopLossEnabled} onChange={(v) => setConfig({ stopLossEnabled: v })} label={t("side.stopLoss")} />
                  {t("side.stopLoss")}
                </label>
                <NumberInput value={config.stopLossPct} onChange={(v) => setConfig({ stopLossPct: v })} min={0.1} max={90} step={0.5} suffix="%" className="w-[74px]" disabled={!config.stopLossEnabled} />
              </div>
              <div className="flex items-center justify-between gap-2">
                <label className="flex items-center gap-2 text-[11px] font-medium text-ink-2">
                  <Switch checked={config.takeProfitEnabled} onChange={(v) => setConfig({ takeProfitEnabled: v })} label={t("side.takeProfit")} />
                  {t("side.takeProfit")}
                </label>
                <NumberInput value={config.takeProfitPct} onChange={(v) => setConfig({ takeProfitPct: v })} min={0.1} max={1000} step={0.5} suffix="%" className="w-[74px]" disabled={!config.takeProfitEnabled} />
              </div>
            </div>
          </Section>

          <Section title={t("side.capital")} icon={<Coins className="h-3.5 w-3.5" />}>
            <div className="grid grid-cols-2 gap-2.5">
              <div className="col-span-2">
                <Label>{t("side.initialCapital")}</Label>
                <NumberInput value={config.initialCapital} onChange={(v) => setConfig({ initialCapital: v })} min={1} step={1000} prefix="$" />
              </div>
              <div>
                <Label hint={t("side.perSide")}>{t("side.commission")}</Label>
                <NumberInput value={config.commissionPct} onChange={(v) => setConfig({ commissionPct: v })} min={0} max={10} step={0.01} suffix="%" />
              </div>
              <div>
                <Label>{t("side.slippage")}</Label>
                <NumberInput value={config.slippagePct} onChange={(v) => setConfig({ slippagePct: v })} min={0} max={10} step={0.01} suffix="%" />
              </div>
            </div>
            <p className="mt-2.5 text-[11px] leading-relaxed text-ink-3">{t("side.timingNote")}</p>
          </Section>
        </div>
      </div>
    </motion.aside>
  );
}
