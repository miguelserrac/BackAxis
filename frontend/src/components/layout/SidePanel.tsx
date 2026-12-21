import clsx from "clsx";
import {
  Activity,
  ArrowLeftRight,
  ChevronDown,
  Coins,
  FlaskConical,
  Gauge,
  LogOut,
  RotateCcw,
  ShieldAlert,
  SlidersHorizontal,
  Sparkles,
  Timer,
} from "lucide-react";
import { AnimatePresence, motion } from "motion/react";
import { useRef, useState } from "react";
import { useT } from "../../i18n";
import { PRESETS } from "../../lib/presets";
import type { ParamSpec, StrategyInfo } from "../../lib/types";
import { resolveParams, useApp, type Config } from "../../store/app";
import { usePrefs } from "../../store/prefs";
import { IconButton } from "../ui/Button";
import { Accordion, Row, ToggleValue } from "../ui/Controls";
import { Label, NumberInput, Segmented, Select, Slider, Switch, TextInput } from "../ui/Field";
import { Badge, Skeleton } from "../ui/Misc";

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

function StrategyPicker({ strategies, active, onPick }: { strategies: StrategyInfo[]; active: StrategyInfo; onPick: (id: string) => void }) {
  const { t, strategyName, strategyDesc, category } = useT();
  const [open, setOpen] = useState(false);
  const groups = (["builtin", "custom", "user"] as const)
    .map((g) => ({ g, items: strategies.filter((s) => (s.source ?? "builtin") === g) }))
    .filter((x) => x.items.length);
  return (
    <div className="relative">
      <button
        onClick={() => setOpen((o) => !o)}
        className="focus-ring flex w-full items-start gap-2 rounded-[5px] border border-line bg-surface-solid p-2.5 text-left transition-colors hover:border-line-strong"
      >
        <div className="min-w-0 flex-1">
          <div className="truncate text-[13px] font-semibold text-ink">{strategyName(active.id, active.name)}</div>
          <div className="mt-1 flex gap-1">
            <Badge>{category(active.category)}</Badge>
            {active.source && active.source !== "builtin" && <Badge>{t(`builder.groups.${active.source}`)}</Badge>}
          </div>
        </div>
        <ChevronDown className={clsx("mt-0.5 h-4 w-4 text-ink-3 transition-transform duration-300", open && "rotate-180")} />
      </button>
      <AnimatePresence initial={false}>
        {open && (
          <motion.div
            initial={{ height: 0, opacity: 0 }}
            animate={{ height: "auto", opacity: 1 }}
            exit={{ height: 0, opacity: 0 }}
            transition={{ duration: 0.24, ease: [0.22, 1, 0.36, 1] }}
            className="overflow-hidden"
          >
            <div className="mt-1 max-h-[340px] overflow-y-auto rounded-[5px] border border-line bg-surface-solid">
              {groups.map(({ g, items }) => (
                <div key={g}>
                  {groups.length > 1 && <div className="eyebrow sticky top-0 bg-surface-2 px-2.5 py-1">{t(`builder.groups.${g}`)}</div>}
                  {items.map((s) => (
                    <button
                      key={s.id}
                      onClick={() => {
                        onPick(s.id);
                        setOpen(false);
                      }}
                      className={clsx(
                        "relative flex w-full flex-col items-start gap-0.5 border-b border-line px-2.5 py-2 text-left last:border-b-0",
                        s.id === active.id ? "bg-surface-3" : "hover:bg-surface-2",
                      )}
                    >
                      {s.id === active.id && <span className="absolute inset-y-0 left-0 w-[2px] bg-accent" />}
                      <span className="text-xs font-semibold text-ink">{strategyName(s.id, s.name)}</span>
                      {strategyDesc(s.id, s.description) && <span className="line-clamp-2 text-[11px] text-ink-3">{strategyDesc(s.id, s.description)}</span>}
                    </button>
                  ))}
                </div>
              ))}
            </div>
          </motion.div>
        )}
      </AnimatePresence>
    </div>
  );
}

export function applyPreset(id: string) {
  const st = useApp.getState();
  const builtin = PRESETS.find((p) => p.id === id);
  const custom = usePrefs.getState().customPresets.find((p) => p.id === id);
  const cfg = builtin?.config ?? custom?.config;
  if (!cfg) return;
  st.setConfig({ ...cfg, activePreset: id });
}

export function SidePanel() {
  const tr = useT();
  const { t } = tr;
  const strategies = useApp((s) => s.strategies);
  const config = useApp((s) => s.config);
  const profile = useApp((s) => s.profile);
  const setConfig = useApp((s) => s.setConfig);
  const setParam = useApp((s) => s.setParam);
  const resetParams = useApp((s) => s.resetParams);
  const width = usePrefs((s) => s.sideWidth);
  const customPresets = usePrefs((s) => s.customPresets);
  const setPrefs = usePrefs((s) => s.set);
  const drag = useRef<{ x: number; w: number } | null>(null);

  const active = strategies.find((s) => s.id === config.strategy) ?? strategies[0];
  const params = resolveParams(config, strategies);
  const c = config;
  const set = (patch: Partial<Config>) => setConfig(patch);

  const startDrag = (e: React.PointerEvent) => {
    drag.current = { x: e.clientX, w: width };
    const move = (ev: PointerEvent) => drag.current && setPrefs({ sideWidth: Math.max(260, Math.min(480, drag.current.w + ev.clientX - drag.current.x)) });
    const up = () => {
      drag.current = null;
      window.removeEventListener("pointermove", move);
      window.removeEventListener("pointerup", up);
      document.body.style.cursor = "";
    };
    document.body.style.cursor = "col-resize";
    window.addEventListener("pointermove", move);
    window.addEventListener("pointerup", up);
  };

  const presetOptions = [
    { value: "", label: t("risk.presetNone") },
    ...PRESETS.map((p) => ({ value: p.id, label: tr.tx(`presets.${p.id}.name`, p.id) })),
    ...customPresets.map((p) => ({ value: p.id, label: p.name })),
  ];
  const presetDesc = c.activePreset ? tr.tx(`presets.${c.activePreset}.description`, "") : "";
  const pctMode = [
    { value: "pct" as const, label: t("risk.modePct") },
    { value: "atr" as const, label: t("risk.modeAtr") },
  ];
  const rMode = [
    { value: "pct" as const, label: t("risk.modePct") },
    { value: "r" as const, label: t("risk.modeR") },
  ];
  const activeCount = (flags: boolean[]) => {
    const n = flags.filter(Boolean).length;
    return n ? <span className="num rounded-[3px] bg-accent px-1 text-[9.5px] text-accent-fg">{n}</span> : null;
  };

  return (
    <motion.aside
      initial={{ width: 0, opacity: 0 }}
      animate={{ width, opacity: 1 }}
      exit={{ width: 0, opacity: 0 }}
      transition={drag.current ? { duration: 0 } : { type: "spring", stiffness: 420, damping: 42, opacity: { duration: 0.18 } }}
      className="glass relative flex shrink-0 flex-col overflow-hidden border-y-0 border-l-0"
    >
      <div onPointerDown={startDrag} className="absolute inset-y-0 -right-1 z-20 w-2 cursor-col-resize hover:bg-accent/20" title="↔" />
      <div className="flex min-h-0 flex-1 flex-col" style={{ width }}>
        <div className="flex h-10 shrink-0 items-center justify-between border-b border-line px-3.5">
          <span className="text-[13px] font-semibold text-ink">{t("side.title")}</span>
          <IconButton label={t("side.reset")} onClick={resetParams}>
            <RotateCcw className="h-3.5 w-3.5" />
          </IconButton>
        </div>
        <div className="min-h-0 flex-1 overflow-y-auto">
          <Accordion id="profile" title={t("risk.profile")} icon={<Sparkles className="h-3.5 w-3.5" />} defaultOpen>
            <div>
              <Label>{t("risk.preset")}</Label>
              <Select value={c.activePreset ?? ""} onChange={(v) => (v ? applyPreset(v) : set({ activePreset: null }))} options={presetOptions} />
              {presetDesc && <p className="mt-1.5 text-[11px] leading-relaxed text-ink-3">{presetDesc}</p>}
            </div>
            <div className="flex items-start justify-between gap-2">
              <div className="min-w-0">
                <div className="text-[11px] font-medium text-ink-2">{t("risk.autoAsset")}</div>
                <div className="text-[10.5px] leading-snug text-ink-3">{t("risk.autoAssetHint")}</div>
              </div>
              <Switch checked={c.autoAsset} onChange={(v) => set({ autoAsset: v })} label={t("risk.autoAsset")} />
            </div>
            {profile && (
              <div className="flex flex-wrap items-center gap-1.5 text-[11px] text-ink-3">
                <span>{t("risk.detected")}:</span>
                <Badge>{tr.tx(`assetClass.${profile.asset_class}`, profile.asset_class)}</Badge>
                <Badge>{profile.currency}</Badge>
                <span className="num">{profile.trading_days} d/yr</span>
              </div>
            )}
          </Accordion>

          <Accordion id="strategy" title={t("side.strategy")} icon={<Activity className="h-3.5 w-3.5" />} defaultOpen>
            {!active ? (
              <Skeleton className="h-16" />
            ) : (
              <>
                <StrategyPicker strategies={strategies} active={active} onPick={(id) => set({ strategy: id })} />
                <AnimatePresence mode="wait">
                  <motion.p key={active.id} initial={{ opacity: 0, y: 3 }} animate={{ opacity: 1, y: 0 }} exit={{ opacity: 0 }} transition={{ duration: 0.18 }} className="text-[11.5px] leading-relaxed text-ink-3">
                    {tr.strategyDesc(active.id, active.description)}
                  </motion.p>
                </AnimatePresence>
              </>
            )}
          </Accordion>

          {active && active.params.length > 0 && (
            <Accordion id="params" title={t("side.parameters")} icon={<SlidersHorizontal className="h-3.5 w-3.5" />} defaultOpen>
              <AnimatePresence mode="wait">
                <motion.div key={active.id} initial={{ opacity: 0, y: 4 }} animate={{ opacity: 1, y: 0 }} exit={{ opacity: 0 }} transition={{ duration: 0.2 }} className="space-y-3">
                  {active.params.map((p) => (
                    <ParamControl key={p.key} strategyId={active.id} spec={p} value={params[p.key]} onChange={(v) => setParam(p.key, v)} />
                  ))}
                </motion.div>
              </AnimatePresence>
            </Accordion>
          )}

          <Accordion id="direction" title={t("risk.direction")} icon={<ArrowLeftRight className="h-3.5 w-3.5" />} badge={c.direction !== "long" || c.orderType !== "market" ? activeCount([true]) : null}>
            <Select value={c.direction} onChange={(v) => set({ direction: v })} options={(["long", "short", "both"] as const).map((d) => ({ value: d, label: t(`risk.directions.${d}`) }))} />
            <Row label={t("risk.orderType")}>
              <Select value={c.orderType} onChange={(v) => set({ orderType: v })} options={(["market", "limit", "stop"] as const).map((o) => ({ value: o, label: t(`risk.orders.${o}`) }))} className="w-[150px]" />
            </Row>
            {c.orderType !== "market" && (
              <>
                <Row label={t("risk.orderOffset")}>
                  <NumberInput value={c.orderOffsetPct} onChange={(v) => set({ orderOffsetPct: v })} min={0} max={20} step={0.1} suffix="%" className="w-[74px]" />
                </Row>
                <Row label={t("risk.orderValid")}>
                  <NumberInput value={c.orderValidBars} onChange={(v) => set({ orderValidBars: v })} min={1} max={100} step={1} integer suffix={t("risk.bars")} className="w-[108px]" />
                </Row>
              </>
            )}
          </Accordion>

          <Accordion id="sizing" title={t("risk.sizing")} icon={<Gauge className="h-3.5 w-3.5" />}>
            <Select value={c.sizing} onChange={(v) => set({ sizing: v })} options={(["percent", "risk", "fixed", "vol_target", "kelly"] as const).map((m) => ({ value: m, label: t(`risk.sizingModes.${m}`) }))} />
            {(c.sizing === "percent" || c.sizing === "kelly") && (
              <div>
                <Row label={t("risk.positionSize")}>
                  <NumberInput value={c.positionSizePct} onChange={(v) => set({ positionSizePct: v })} min={1} max={1000} step={5} suffix="%" className="w-[74px]" />
                </Row>
                <div className="mt-1">
                  <Slider value={Math.min(c.positionSizePct, 100)} min={1} max={100} step={1} onChange={(v) => set({ positionSizePct: v })} />
                </div>
              </div>
            )}
            {c.sizing === "risk" && (
              <Row label={t("risk.riskPerTrade")}>
                <NumberInput value={c.riskPerTradePct} onChange={(v) => set({ riskPerTradePct: v })} min={0.05} max={20} step={0.25} suffix="%" className="w-[74px]" />
              </Row>
            )}
            {c.sizing === "fixed" && (
              <Row label={t("risk.fixedAmount")}>
                <NumberInput value={c.fixedAmount} onChange={(v) => set({ fixedAmount: v })} min={1} step={500} className="w-[96px]" />
              </Row>
            )}
            {c.sizing === "vol_target" && (
              <Row label={t("risk.volTarget")}>
                <NumberInput value={c.volTargetPct} onChange={(v) => set({ volTargetPct: v })} min={1} max={200} step={1} suffix="%" className="w-[74px]" />
              </Row>
            )}
            {c.sizing === "kelly" && (
              <>
                <Row label={t("risk.kellyFraction")}>
                  <NumberInput value={c.kellyFraction} onChange={(v) => set({ kellyFraction: v })} min={0.05} max={1} step={0.05} className="w-[74px]" />
                </Row>
                <Row label={t("risk.kellyCap")}>
                  <NumberInput value={c.kellyCapPct} onChange={(v) => set({ kellyCapPct: v })} min={1} max={100} step={1} suffix="%" className="w-[74px]" />
                </Row>
              </>
            )}
            <Row label={t("risk.maxLeverage")}>
              <NumberInput value={c.maxLeverage} onChange={(v) => set({ maxLeverage: v })} min={0.1} max={20} step={0.5} suffix="×" className="w-[74px]" />
            </Row>
          </Accordion>

          <Accordion
            id="exits"
            title={t("risk.exits")}
            icon={<LogOut className="h-3.5 w-3.5" />}
            badge={activeCount([c.stopLossEnabled, c.takeProfitEnabled, c.trailingEnabled, c.breakevenEnabled, c.scaleOutEnabled, c.timeStopEnabled, c.maxEntries > 1])}
            defaultOpen
          >
            <ToggleValue label={t("risk.stopLoss")} enabled={c.stopLossEnabled} onEnabled={(v) => set({ stopLossEnabled: v })}
              value={c.stopMode === "atr" ? c.stopAtr : c.stopLossPct} onValue={(v) => set(c.stopMode === "atr" ? { stopAtr: v } : { stopLossPct: v })}
              min={0.1} max={c.stopMode === "atr" ? 20 : 90} step={c.stopMode === "atr" ? 0.25 : 0.5} suffix={c.stopMode === "atr" ? "×" : "%"}
              modes={pctMode} mode={c.stopMode} onMode={(m) => set({ stopMode: m })} />
            <ToggleValue label={t("risk.takeProfit")} enabled={c.takeProfitEnabled} onEnabled={(v) => set({ takeProfitEnabled: v })}
              value={c.takeProfitPct} onValue={(v) => set({ takeProfitPct: v })} min={0.1} max={1000} step={0.5} suffix="%" />
            <ToggleValue label={t("risk.trailing")} enabled={c.trailingEnabled} onEnabled={(v) => set({ trailingEnabled: v })}
              value={c.trailingMode === "atr" ? c.trailingAtr : c.trailingPct} onValue={(v) => set(c.trailingMode === "atr" ? { trailingAtr: v } : { trailingPct: v })}
              min={0.1} max={c.trailingMode === "atr" ? 20 : 90} step={c.trailingMode === "atr" ? 0.25 : 0.5} suffix={c.trailingMode === "atr" ? "×" : "%"}
              modes={pctMode} mode={c.trailingMode} onMode={(m) => set({ trailingMode: m })} />
            <ToggleValue label={t("risk.breakeven")} enabled={c.breakevenEnabled} onEnabled={(v) => set({ breakevenEnabled: v })}
              value={c.breakevenValue} onValue={(v) => set({ breakevenValue: v })} min={0.1} max={100} step={c.breakevenMode === "r" ? 0.25 : 0.5}
              suffix={c.breakevenMode === "r" ? "R" : "%"} modes={rMode} mode={c.breakevenMode} onMode={(m) => set({ breakevenMode: m })} />
            <ToggleValue label={t("risk.scaleOut")} enabled={c.scaleOutEnabled} onEnabled={(v) => set({ scaleOutEnabled: v })}
              value={c.scaleOutValue} onValue={(v) => set({ scaleOutValue: v })} min={0.1} max={100} step={c.scaleOutMode === "r" ? 0.25 : 0.5}
              suffix={c.scaleOutMode === "r" ? "R" : "%"} modes={rMode} mode={c.scaleOutMode} onMode={(m) => set({ scaleOutMode: m })} />
            {c.scaleOutEnabled && (
              <Row label={<span className="pl-9">{t("risk.scaleOutFraction")}</span>}>
                <NumberInput value={c.scaleOutFractionPct} onChange={(v) => set({ scaleOutFractionPct: v })} min={5} max={95} step={5} suffix="%" className="w-[70px]" />
              </Row>
            )}
            <ToggleValue label={t("risk.timeStop")} enabled={c.timeStopEnabled} onEnabled={(v) => set({ timeStopEnabled: v })}
              value={c.timeStopBars} onValue={(v) => set({ timeStopBars: v })} min={1} max={10000} step={1} integer suffix={t("risk.bars")} inputClass="w-[96px]" />
            {c.timeStopEnabled && (
              <Row label={<span className="pl-9">{t("risk.timeStopMin")}</span>}>
                <NumberInput value={c.timeStopMinReturnPct} onChange={(v) => set({ timeStopMinReturnPct: v })} min={-100} max={1000} step={0.5} suffix="%" className="w-[70px]" />
              </Row>
            )}
            <Row label={t("risk.pyramiding")}>
              <NumberInput value={c.maxEntries} onChange={(v) => set({ maxEntries: v })} min={1} max={20} step={1} integer className="w-[70px]" />
            </Row>
            <Row label={t("risk.atrPeriod")}>
              <NumberInput value={c.atrPeriod} onChange={(v) => set({ atrPeriod: v })} min={2} max={200} step={1} integer className="w-[70px]" />
            </Row>
            <div title={t("robust.intrabar.hint")}>
              <Label hint={t(`robust.intrabar.policyHints.${c.intrabarPolicy}`)}>{t("robust.intrabar.label")}</Label>
              <Select
                value={c.intrabarPolicy}
                onChange={(v) => set({ intrabarPolicy: v })}
                options={(["conservative", "optimistic", "sub_timeframe"] as const).map((p) => ({ value: p, label: t(`robust.intrabar.policies.${p}`) }))}
              />
            </div>
          </Accordion>

          <Accordion id="costs" title={t("risk.costs")} icon={<Coins className="h-3.5 w-3.5" />}>
            <div>
              <Label>{t("risk.capital")}</Label>
              <NumberInput value={c.initialCapital} onChange={(v) => set({ initialCapital: v })} min={1} step={1000} />
            </div>
            <Row label={t("risk.taker")} hint={t("side.perSide")}>
              <NumberInput value={c.commissionPct} onChange={(v) => set({ commissionPct: v })} min={0} max={10} step={0.01} suffix="%" className="w-[74px]" />
            </Row>
            <ToggleValue label={t("risk.maker")} enabled={c.makerEnabled} onEnabled={(v) => set({ makerEnabled: v })}
              value={c.commissionMakerPct} onValue={(v) => set({ commissionMakerPct: v })} min={0} max={10} step={0.01} suffix="%" />
            <Row label={t("risk.minCommission")}>
              <NumberInput value={c.minCommission} onChange={(v) => set({ minCommission: v })} min={0} step={0.5} className="w-[74px]" />
            </Row>
            <Row label={t("risk.spread")}>
              <NumberInput value={c.spreadPct} onChange={(v) => set({ spreadPct: v })} min={0} max={10} step={0.01} suffix="%" className="w-[74px]" />
            </Row>
            <Row label={t("risk.slippage")}>
              <Segmented size="sm" value={c.slippageMode} onChange={(v) => set({ slippageMode: v })} options={(["fixed", "atr"] as const).map((m) => ({ value: m, label: t(`risk.slippageModes.${m}`) }))} />
            </Row>
            <Row label={c.slippageMode === "atr" ? t("risk.slippageAtr") : t("risk.slippage")}>
              {c.slippageMode === "atr" ? (
                <NumberInput value={c.slippageAtr} onChange={(v) => set({ slippageAtr: v })} min={0} max={5} step={0.01} suffix="×" className="w-[74px]" />
              ) : (
                <NumberInput value={c.slippagePct} onChange={(v) => set({ slippagePct: v })} min={0} max={10} step={0.01} suffix="%" className="w-[74px]" />
              )}
            </Row>
            <Row label={t("risk.borrow")}>
              <NumberInput value={c.borrowRatePct} onChange={(v) => set({ borrowRatePct: v })} min={0} max={100} step={0.25} suffix="%" className="w-[74px]" />
            </Row>
            <Row label={t("risk.funding")} hint={t("risk.perYear")}>
              <NumberInput value={c.fundingRatePct} onChange={(v) => set({ fundingRatePct: v })} min={-100} max={100} step={0.5} suffix="%" className="w-[74px]" />
            </Row>
          </Accordion>

          <Accordion id="filters" title={t("risk.filters")} icon={<Timer className="h-3.5 w-3.5" />}
            badge={activeCount([c.trendFilterEnabled, c.adxEnabled, c.atrFilterEnabled, c.weekdays.length < 7, c.hoursEnabled, c.cooldownBars > 0])}>
            <ToggleValue label={t("risk.trendFilter")} enabled={c.trendFilterEnabled} onEnabled={(v) => set({ trendFilterEnabled: v })}
              value={c.trendEma} onValue={(v) => set({ trendEma: v })} min={2} max={1000} step={10} integer />
            <ToggleValue label={t("risk.adxFilter")} enabled={c.adxEnabled} onEnabled={(v) => set({ adxEnabled: v })}
              value={c.adxMin} onValue={(v) => set({ adxMin: v })} min={1} max={100} step={1} />
            <div className="flex items-center justify-between gap-2">
              <label className="flex items-center gap-2 text-[11px] font-medium text-ink-2">
                <Switch checked={c.atrFilterEnabled} onChange={(v) => set({ atrFilterEnabled: v })} label={t("risk.atrFilter")} />
                {t("risk.atrFilter")}
              </label>
              <div className={clsx("flex items-center gap-1", !c.atrFilterEnabled && "opacity-45")}>
                <NumberInput value={c.atrPctMin} onChange={(v) => set({ atrPctMin: v })} min={0} max={100} step={0.1} disabled={!c.atrFilterEnabled} className="w-[54px]" />
                <span className="text-[10px] text-ink-3">–</span>
                <NumberInput value={c.atrPctMax} onChange={(v) => set({ atrPctMax: v })} min={0} max={100} step={0.1} suffix="%" disabled={!c.atrFilterEnabled} className="w-[64px]" />
              </div>
            </div>
            <div>
              <Label>{t("risk.weekdays")}</Label>
              <div className="flex gap-1">
                {tr.arr("risk.days").map((d, i) => {
                  const on = c.weekdays.includes(i);
                  return (
                    <button
                      key={i}
                      aria-pressed={on}
                      onClick={() => set({ weekdays: on ? c.weekdays.filter((x) => x !== i) : [...c.weekdays, i].sort() })}
                      className={clsx("h-6 flex-1 rounded-[4px] border text-[10.5px] font-medium transition-colors", on ? "border-accent bg-accent text-accent-fg" : "border-line text-ink-3 hover:text-ink")}
                    >
                      {d}
                    </button>
                  );
                })}
              </div>
            </div>
            <div className="flex items-center justify-between gap-2">
              <label className="flex items-center gap-2 text-[11px] font-medium text-ink-2">
                <Switch checked={c.hoursEnabled} onChange={(v) => set({ hoursEnabled: v })} label={t("risk.hours")} />
                {t("risk.hours")}
              </label>
              <div className={clsx("flex items-center gap-1", !c.hoursEnabled && "opacity-45")}>
                <NumberInput value={c.hourStart} onChange={(v) => set({ hourStart: v })} min={0} max={23} integer disabled={!c.hoursEnabled} className="w-[46px]" />
                <span className="text-[10px] text-ink-3">{t("risk.to")}</span>
                <NumberInput value={c.hourEnd} onChange={(v) => set({ hourEnd: v })} min={1} max={24} integer disabled={!c.hoursEnabled} className="w-[46px]" />
              </div>
            </div>
            {(c.hoursEnabled || c.weekdays.length < 7) && (
              <Row label={t("robust.session.label")} hint={profile?.timezone && c.sessionTimezone === "exchange" ? profile.timezone : undefined}>
                <Segmented size="sm" value={c.sessionTimezone} onChange={(v) => set({ sessionTimezone: v })}
                  options={(["utc", "exchange"] as const).map((m) => ({ value: m, label: t(`robust.session.modes.${m}`) }))} />
              </Row>
            )}
            <Row label={t("risk.cooldown")}>
              <NumberInput value={c.cooldownBars} onChange={(v) => set({ cooldownBars: v })} min={0} max={10000} integer suffix={t("risk.bars")} className="w-[108px]" />
            </Row>
          </Accordion>

          <Accordion id="breakers" title={t("risk.breakers")} icon={<ShieldAlert className="h-3.5 w-3.5" />} badge={activeCount([c.dailyLossEnabled, c.maxDdEnabled, c.lossStreakEnabled])}>
            <ToggleValue label={t("risk.dailyLoss")} enabled={c.dailyLossEnabled} onEnabled={(v) => set({ dailyLossEnabled: v })}
              value={c.dailyLossPct} onValue={(v) => set({ dailyLossPct: v })} min={0.1} max={100} step={0.5} suffix="%" />
            <ToggleValue label={t("risk.maxDd")} enabled={c.maxDdEnabled} onEnabled={(v) => set({ maxDdEnabled: v })}
              value={c.maxDdPct} onValue={(v) => set({ maxDdPct: v })} min={1} max={100} step={1} suffix="%" />
            {c.maxDdEnabled && (
              <Row label={<span className="pl-9" />}>
                <Segmented size="sm" value={c.ddAction} onChange={(v) => set({ ddAction: v })} options={(["pause", "reduce"] as const).map((a) => ({ value: a, label: t(`risk.ddAction.${a}`) }))} />
                {c.ddAction === "pause" && <NumberInput value={c.ddPauseBars} onChange={(v) => set({ ddPauseBars: v })} min={1} max={10000} integer suffix={t("risk.bars")} className="w-[108px]" />}
              </Row>
            )}
            <ToggleValue label={t("risk.lossStreak")} enabled={c.lossStreakEnabled} onEnabled={(v) => set({ lossStreakEnabled: v })}
              value={c.lossStreak} onValue={(v) => set({ lossStreak: v })} min={1} max={100} step={1} integer />
            {c.lossStreakEnabled && (
              <Row label={<span className="pl-9">{t("risk.lossPause")}</span>}>
                <NumberInput value={c.lossPauseBars} onChange={(v) => set({ lossPauseBars: v })} min={1} max={10000} integer suffix={t("risk.bars")} className="w-[108px]" />
              </Row>
            )}
          </Accordion>

          <Accordion id="validation" title={t("risk.validation")} icon={<FlaskConical className="h-3.5 w-3.5" />} badge={c.oosMode !== "none" ? activeCount([true]) : null}>
            <Row label={t("risk.oos")}>
              <Segmented size="sm" value={c.oosMode} onChange={(v) => set({ oosMode: v })} options={(["none", "ratio", "date"] as const).map((m) => ({ value: m, label: t(`risk.oosModes.${m}`) }))} />
            </Row>
            {c.oosMode === "ratio" && (
              <div>
                <Row label={`${100 - c.oosRatioPct}% IS / ${c.oosRatioPct}% OOS`}>
                  <NumberInput value={c.oosRatioPct} onChange={(v) => set({ oosRatioPct: v })} min={10} max={60} step={5} suffix="%" className="w-[70px]" />
                </Row>
                <div className="mt-1">
                  <Slider value={c.oosRatioPct} min={10} max={60} step={5} onChange={(v) => set({ oosRatioPct: v })} />
                </div>
              </div>
            )}
            {c.oosMode === "date" && (
              <input type="date" value={c.oosDate} onChange={(e) => set({ oosDate: e.target.value })}
                className="focus-ring num h-7 w-full rounded-[5px] border border-line bg-surface-solid px-2 text-xs text-ink outline-none" />
            )}
            <div>
              <Label hint={t("risk.benchmarkHint")}>{t("risk.benchmark")}</Label>
              <TextInput value={c.benchmark} placeholder={profile?.benchmark ?? "SPY"} onChange={(e) => set({ benchmark: e.target.value.toUpperCase() })} className="num w-full" />
            </div>
            <div title={t("robust.adjustment.hint")}>
              <Row label={t("robust.adjustment.label")}>
                <Segmented size="sm" value={c.priceAdjustment} onChange={(v) => set({ priceAdjustment: v })}
                  options={(["total_return", "price_return"] as const).map((m) => ({ value: m, label: t(`robust.adjustment.modes.${m}`) }))} />
              </Row>
            </div>
            <Row label={t("risk.annualization")}>
              <Segmented size="sm" value={c.annualization} onChange={(v) => set({ annualization: v })} options={(["auto", "observed"] as const).map((m) => ({ value: m, label: t(`risk.annualizationModes.${m}`) }))} />
            </Row>
          </Accordion>
          <p className="px-3.5 py-3 text-[10.5px] leading-relaxed text-ink-3">{t("risk.timingNote")}</p>
        </div>
      </div>
    </motion.aside>
  );
}
