import clsx from "clsx";
import { Blocks, Copy, Download, FileCode2, FolderOpen, Play, Plus, RefreshCw, Save, Trash2, Upload, X } from "lucide-react";
import { AnimatePresence, motion } from "motion/react";
import { useCallback, useEffect, useRef, useState } from "react";
import { Button, IconButton } from "../components/ui/Button";
import { Label, NumberInput, Segmented, Select, TextInput } from "../components/ui/Field";
import { Badge, Card, EmptyState } from "../components/ui/Misc";
import { i18n, useT } from "../i18n";
import { api } from "../lib/api";
import { fmt } from "../lib/format";
import { saveTextFile } from "../lib/tauri";
import type { BuilderCatalog, BuilderSpec, Comparator, CustomStrategy, Operand, Rule, RuleGroup, UserStrategiesInfo } from "../lib/types";
import { useApp } from "../store/app";
import { PopOutButton } from "../components/windows/PopOutButton";
import { useDataVersion } from "../store/sync";

type BlockKey = "long_entry" | "long_exit" | "short_entry" | "short_exit";
const BLOCKS: BlockKey[] = ["long_entry", "long_exit", "short_entry", "short_exit"];

const ind = (name: string, params: Record<string, number | string> = {}, output?: string): Operand => ({ kind: "indicator", name, params, output: output ?? null });
const rule = (left: Operand, cmp: Comparator, right: Operand): Rule => ({ type: "rule", left, cmp, right, right2: null });
const group = (op: "and" | "or", rules: (Rule | RuleGroup)[] = []): RuleGroup => ({ type: "group", op, rules });

function newSpec(name: string): BuilderSpec {
  return {
    name,
    description: "",
    long_entry: group("and", [rule(ind("sma", { period: 20 }), "crosses_above", ind("sma", { period: 50 })), rule({ kind: "price", field: "close" }, "gt", ind("ema", { period: 200 }))]),
    long_exit: group("or", [rule(ind("sma", { period: 20 }), "crosses_below", ind("sma", { period: 50 }))]),
    short_entry: group("and"),
    short_exit: group("or"),
  };
}

async function refreshStrategies() {
  try {
    useApp.getState().setStrategies(await api.strategies());
  } catch {
    /* engine offline */
  }
}

function OperandEditor({ op, onChange, catalog }: { op: Operand; onChange: (o: Operand) => void; catalog: BuilderCatalog }) {
  const { t, tx } = useT();
  const def = op.kind === "indicator" && op.name ? catalog.indicators[op.name] : null;
  return (
    <div className="flex flex-wrap items-center gap-1">
      <Select
        value={op.kind}
        onChange={(kind) => onChange(kind === "price" ? { kind, field: "close" } : kind === "number" ? { kind, value: 0 } : ind("rsi", {}))}
        options={(["indicator", "price", "number"] as const).map((k) => ({ value: k, label: t(`builder.kinds.${k}`) }))}
        className="w-[98px]"
      />
      {op.kind === "price" && (
        <Select value={op.field ?? "close"} onChange={(field) => onChange({ ...op, field })} options={catalog.price_fields.map((f) => ({ value: f, label: tx(`builder.fields.${f}`, f) }))} className="w-[96px]" />
      )}
      {op.kind === "number" && <NumberInput value={op.value ?? 0} onChange={(value) => onChange({ ...op, value })} step={1} className="w-[76px]" />}
      {op.kind === "indicator" && (
        <>
          <Select value={op.name ?? "rsi"} onChange={(name) => onChange(ind(name))} options={Object.keys(catalog.indicators).map((k) => ({ value: k, label: tx(`builder.indicatorNames.${k}`, k) }))} className="w-[118px]" />
          {def &&
            Object.entries(def.params).map(([k, dflt]) =>
              k === "source" ? (
                <Select key={k} value={String(op.params?.[k] ?? dflt)} onChange={(v) => onChange({ ...op, params: { ...op.params, [k]: v } })}
                  options={catalog.price_fields.slice(0, 4).map((f) => ({ value: f, label: tx(`builder.fields.${f}`, f) }))} className="w-[84px]" />
              ) : (
                <span key={k} className="flex items-center gap-0.5 text-[10px] text-ink-3" title={k}>
                  {k.replace("_period", "").replace("period", "n").slice(0, 6)}
                  <NumberInput value={Number(op.params?.[k] ?? dflt)} onChange={(v) => onChange({ ...op, params: { ...op.params, [k]: v } })} step={typeof dflt === "number" && dflt % 1 !== 0 ? 0.1 : 1} className="w-[52px]" />
                </span>
              ),
            )}
          {def && def.outputs.length > 1 && (
            <Select value={op.output ?? def.outputs[0]} onChange={(output) => onChange({ ...op, output })} options={def.outputs.map((o) => ({ value: o, label: o }))} className="w-[86px]" />
          )}
        </>
      )}
    </div>
  );
}

function RuleEditor({ r, onChange, onRemove, catalog }: { r: Rule; onChange: (r: Rule) => void; onRemove: () => void; catalog: BuilderCatalog }) {
  const { t } = useT();
  return (
    <motion.div layout initial={{ opacity: 0, y: -4 }} animate={{ opacity: 1, y: 0 }} exit={{ opacity: 0, x: -8 }} transition={{ type: "spring", stiffness: 480, damping: 36 }}
      className="group flex flex-wrap items-center gap-1.5 rounded-[5px] border border-line bg-surface-solid px-2 py-1.5">
      <OperandEditor op={r.left} onChange={(left) => onChange({ ...r, left })} catalog={catalog} />
      <Select value={r.cmp} onChange={(cmp) => onChange({ ...r, cmp, right2: cmp === "between" ? r.right2 ?? { kind: "number", value: 100 } : null })}
        options={catalog.comparators.map((c) => ({ value: c, label: t(`builder.comparators.${c}`) }))} className="w-[132px]" />
      <OperandEditor op={r.right} onChange={(right) => onChange({ ...r, right })} catalog={catalog} />
      {r.cmp === "between" && r.right2 && (
        <>
          <span className="text-[11px] text-ink-3">{t("builder.and2")}</span>
          <OperandEditor op={r.right2} onChange={(right2) => onChange({ ...r, right2 })} catalog={catalog} />
        </>
      )}
      <button onClick={onRemove} aria-label={t("builder.remove")} className="focus-ring ml-auto rounded-[3px] text-ink-3 opacity-0 transition-opacity group-hover:opacity-100 focus-visible:opacity-100 hover:text-neg" title={t("builder.remove")}>
        <X className="h-3.5 w-3.5" />
      </button>
    </motion.div>
  );
}

function GroupEditor({ g, onChange, onRemove, catalog, depth }: { g: RuleGroup; onChange: (g: RuleGroup) => void; onRemove?: () => void; catalog: BuilderCatalog; depth: number }) {
  const { t } = useT();
  const setRule = (i: number, r: Rule | RuleGroup) => onChange({ ...g, rules: g.rules.map((x, k) => (k === i ? r : x)) });
  const remove = (i: number) => onChange({ ...g, rules: g.rules.filter((_, k) => k !== i) });
  return (
    <div className={clsx("space-y-1.5", depth > 0 && "rounded-[6px] border border-dashed border-line-strong bg-surface-2/40 p-2")}>
      <div className="flex items-center gap-1.5">
        <Segmented size="sm" value={g.op} onChange={(op) => onChange({ ...g, op })} options={[{ value: "and" as const, label: t("builder.and") }, { value: "or" as const, label: t("builder.or") }]} />
        <Button size="sm" variant="ghost" icon={<Plus className="h-3 w-3" />} onClick={() => onChange({ ...g, rules: [...g.rules, rule(ind("rsi"), "lt", { kind: "number", value: 30 })] })}>
          {t("builder.addRule")}
        </Button>
        {depth < 3 && (
          <Button size="sm" variant="ghost" icon={<Plus className="h-3 w-3" />} onClick={() => onChange({ ...g, rules: [...g.rules, group(g.op === "and" ? "or" : "and", [rule(ind("rsi"), "gt", { kind: "number", value: 50 })])] })}>
            {t("builder.addGroup")}
          </Button>
        )}
        {onRemove && (
          <IconButton label={t("builder.remove")} onClick={onRemove} className="ml-auto">
            <Trash2 className="h-3.5 w-3.5" />
          </IconButton>
        )}
      </div>
      {g.rules.length === 0 && <div className="pl-1 text-[11px] text-ink-3">{t("builder.empty")}</div>}
      <AnimatePresence initial={false}>
        {g.rules.map((r, i) => (
          <div key={i} className="relative pl-3">
            {i > 0 && <span className="absolute top-1.5 left-0 font-mono text-[9px] font-semibold text-ink-3">{g.op === "and" ? t("builder.and") : t("builder.or")}</span>}
            {r.type === "group" ? (
              <GroupEditor g={r} onChange={(ng) => setRule(i, ng)} onRemove={() => remove(i)} catalog={catalog} depth={depth + 1} />
            ) : (
              <RuleEditor r={r} onChange={(nr) => setRule(i, nr)} onRemove={() => remove(i)} catalog={catalog} />
            )}
          </div>
        ))}
      </AnimatePresence>
    </div>
  );
}

function PythonPanel() {
  const { t } = useT();
  const [info, setInfo] = useState<UserStrategiesInfo | null>(null);
  const load = useCallback(async (reload = false) => {
    try {
      setInfo(reload ? await api.reloadUserStrategies() : await api.userStrategies());
      if (reload) refreshStrategies();
    } catch {
      setInfo(null);
    }
  }, []);
  useEffect(() => {
    load();
  }, [load]);
  return (
    <div className="border-t border-line p-3">
      <div className="mb-1.5 flex items-center gap-1.5 text-[12px] font-semibold text-ink">
        <FileCode2 className="h-3.5 w-3.5 text-ink-3" /> {t("builder.python")}
      </div>
      <p className="mb-2 text-[10.5px] leading-snug text-ink-3">{t("builder.pythonHint")}</p>
      {info && (
        <>
          <div className="num mb-2 flex items-start gap-1.5 rounded-[4px] bg-surface-2 px-2 py-1.5 text-[10.5px] break-all text-ink-2" data-selectable>
            <FolderOpen className="mt-px h-3 w-3 shrink-0 text-ink-3" /> {info.folder}
          </div>
          <div className="mb-2 flex gap-1.5">
            <Button size="sm" icon={<RefreshCw className="h-3 w-3" />} onClick={() => load(true)}>
              {t("builder.reload")}
            </Button>
            <Button size="sm" icon={<Copy className="h-3 w-3" />} onClick={async () => {
              await navigator.clipboard.writeText(info.template);
              useApp.getState().toast({ kind: "success", title: i18n().t("builder.copied") });
            }}>
              {t("builder.template")}
            </Button>
          </div>
          {info.loaded.length === 0 && info.errors.length === 0 && <div className="text-[11px] text-ink-3">{t("builder.noPython")}</div>}
          {info.loaded.map((s) => (
            <div key={s.id} className="flex items-center gap-2 py-0.5 text-[11px]">
              <Badge tone="pos">{t("builder.loaded")}</Badge>
              <span className="truncate text-ink">{s.name}</span>
            </div>
          ))}
          {info.python_missing && <p className="py-0.5 text-[11px] leading-snug text-neg">{info.python_missing}</p>}
          {info.errors.map((e) => (
            <div key={e.file} className="py-0.5 text-[11px]">
              <Badge tone="neg">{e.file}</Badge> {e.error !== info.python_missing && <span className="text-neg">{e.error}</span>}
            </div>
          ))}
        </>
      )}
    </div>
  );
}

export function BuilderView() {
  const { t } = useT();
  const engine = useApp((s) => s.engine);
  const [catalog, setCatalog] = useState<BuilderCatalog | null>(null);
  const [list, setList] = useState<CustomStrategy[]>([]);
  const [selected, setSelected] = useState<number | null>(null);
  const [draft, setDraft] = useState<BuilderSpec | null>(null);
  const [busy, setBusy] = useState(false);
  const fileRef = useRef<HTMLInputElement>(null);

  const load = useCallback(async () => {
    try {
      const [cat, items] = await Promise.all([api.builderCatalog(), api.customStrategies()]);
      setCatalog(cat);
      setList(items);
    } catch {
      /* engine offline */
    }
  }, []);
  // Refetch when another window saves or deletes a custom strategy.
  const strategiesVersion = useDataVersion("strategies");
  useEffect(() => {
    if (engine === "online") load();
  }, [engine, load, strategiesVersion]);

  const open = (s: CustomStrategy) => {
    setSelected(s.id);
    setDraft({ ...newSpec(s.name), ...s.spec, short_entry: s.spec.short_entry ?? group("and"), short_exit: s.spec.short_exit ?? group("or") });
  };
  const create = () => {
    setSelected(null);
    setDraft(newSpec(i18n().t("builder.untitled")));
  };

  const clean = (spec: BuilderSpec): BuilderSpec => ({
    ...spec,
    short_entry: spec.short_entry && spec.short_entry.rules.length ? spec.short_entry : null,
    short_exit: spec.short_exit && spec.short_exit.rules.length ? spec.short_exit : null,
  });

  const save = async (): Promise<number | null> => {
    if (!draft) return null;
    const { toast } = useApp.getState();
    setBusy(true);
    try {
      const spec = clean(draft);
      const id = selected ? (await api.updateCustomStrategy(selected, draft.name, spec)).id : (await api.createCustomStrategy(draft.name, spec)).id;
      setSelected(id);
      await load();
      await refreshStrategies();
      toast({ kind: "success", title: i18n().t("builder.saved"), body: draft.name });
      return id;
    } catch (e) {
      toast({ kind: "error", title: i18n().t("builder.save"), body: (e as Error).message });
      return null;
    } finally {
      setBusy(false);
    }
  };

  const remove = async () => {
    if (!selected || !window.confirm(i18n().t("builder.confirmDelete"))) return;
    await api.deleteCustomStrategy(selected);
    setSelected(null);
    setDraft(null);
    await load();
    await refreshStrategies();
    useApp.getState().toast({ kind: "info", title: i18n().t("builder.deleted") });
  };

  const exportJson = async () => {
    if (!draft) return;
    await saveTextFile(`${draft.name.replace(/[^A-Za-z0-9]+/g, "_")}.backaxis-strategy.json`, JSON.stringify({ format: "backaxis-strategy", version: 1, spec: clean(draft) }, null, 2), t("builder.export"));
  };

  const importJson = async (file: File) => {
    try {
      const data = JSON.parse(await file.text());
      const spec: BuilderSpec = data.spec ?? data;
      const { id } = await api.createCustomStrategy(spec.name || file.name, spec);
      await load();
      await refreshStrategies();
      setSelected(id);
      setDraft({ ...newSpec(spec.name), ...spec, short_entry: spec.short_entry ?? group("and"), short_exit: spec.short_exit ?? group("or") });
      useApp.getState().toast({ kind: "success", title: i18n().t("builder.imported"), body: spec.name });
    } catch (e) {
      useApp.getState().toast({ kind: "error", title: i18n().t("builder.import"), body: (e as Error).message });
    }
  };

  const testIt = async () => {
    const id = await save();
    if (id) useApp.getState().runBacktest({ strategy: `custom:${id}`, params: { ...useApp.getState().config.params } });
  };

  return (
    <div className="flex min-h-0 min-w-0 flex-1 gap-2.5 p-2.5">
      <Card
        className="w-[300px] shrink-0"
        title={<><Blocks className="h-4 w-4 text-ink-3" /> {t("builder.myStrategies")}</>}
        actions={
          <>
            <PopOutButton kind="builder" />
            <IconButton label={t("builder.import")} onClick={() => fileRef.current?.click()}>
              <Upload className="h-3.5 w-3.5" />
            </IconButton>
            <input ref={fileRef} type="file" accept=".json" hidden onChange={(e) => { const f = e.target.files?.[0]; if (f) importJson(f); e.target.value = ""; }} />
            <Button size="sm" variant="primary" icon={<Plus className="h-3 w-3" />} onClick={create}>
              {t("builder.new")}
            </Button>
          </>
        }
        bodyClass="flex flex-col"
      >
        <div className="min-h-0 flex-1 overflow-y-auto">
          {list.map((s, i) => (
            <motion.button
              key={s.id}
              initial={{ opacity: 0, x: -6 }}
              animate={{ opacity: 1, x: 0 }}
              transition={{ delay: i * 0.03 }}
              onClick={() => open(s)}
              className={clsx("relative flex w-full flex-col items-start gap-0.5 border-b border-line px-3 py-2 text-left", selected === s.id ? "bg-surface-3" : "hover:bg-surface-2")}
            >
              {selected === s.id && <span className="absolute inset-y-0 left-0 w-[2px] bg-accent" />}
              <span className="text-xs font-semibold text-ink">{s.name}</span>
              <span className="num text-[10.5px] text-ink-3">custom:{s.id} · {fmt.ago(s.updated_at)}</span>
            </motion.button>
          ))}
          {list.length === 0 && <div className="p-4 text-center text-[11px] text-ink-3">{t("builder.emptyBody")}</div>}
        </div>
        <PythonPanel />
      </Card>

      <Card
        className="min-w-0 flex-1"
        title={<><Blocks className="h-4 w-4 text-ink-3" /> {draft ? draft.name : t("builder.title")}</>}
        actions={
          draft && (
            <>
              <IconButton label={t("builder.export")} onClick={exportJson}>
                <Download className="h-3.5 w-3.5" />
              </IconButton>
              <IconButton label={t("builder.duplicate")} onClick={() => { setSelected(null); setDraft({ ...draft, name: `${draft.name} (2)` }); }}>
                <Copy className="h-3.5 w-3.5" />
              </IconButton>
              {selected && (
                <IconButton label={t("builder.delete")} onClick={remove}>
                  <Trash2 className="h-3.5 w-3.5" />
                </IconButton>
              )}
              <Button size="sm" icon={<Save className="h-3 w-3" />} loading={busy} onClick={save}>
                {t("builder.save")}
              </Button>
              <Button size="sm" variant="primary" icon={<Play className="h-3 w-3" fill="currentColor" />} onClick={testIt} disabled={engine !== "online"}>
                {t("builder.test")}
              </Button>
            </>
          )
        }
        bodyClass="overflow-y-auto"
      >
        {!draft || !catalog ? (
          <EmptyState icon={<Blocks className="h-5 w-5" />} title={t("builder.emptyTitle")} body={t("builder.emptyBody")}
            action={<Button variant="primary" icon={<Plus className="h-3 w-3" />} onClick={create} disabled={!catalog}>{t("builder.new")}</Button>} />
        ) : (
          <motion.div key={selected ?? "new"} initial={{ opacity: 0, y: 6 }} animate={{ opacity: 1, y: 0 }} className="space-y-4 p-4">
            <div className="grid grid-cols-1 gap-3 lg:grid-cols-[minmax(0,1fr)_minmax(0,2fr)]">
              <div>
                <Label>{t("builder.name")}</Label>
                <TextInput value={draft.name} onChange={(e) => setDraft({ ...draft, name: e.target.value })} className="w-full" />
              </div>
              <div>
                <Label>{t("builder.description")}</Label>
                <TextInput value={draft.description} onChange={(e) => setDraft({ ...draft, description: e.target.value })} className="w-full" />
              </div>
            </div>
            <p className="text-[11px] text-ink-3">{t("builder.blockHint")}</p>
            {BLOCKS.map((b, i) => (
              <motion.section key={b} initial={{ opacity: 0, y: 6 }} animate={{ opacity: 1, y: 0 }} transition={{ delay: i * 0.05 }} className="rounded-[6px] border border-line p-3">
                <div className="eyebrow mb-2 flex items-center gap-2 font-semibold text-ink-2">
                  <span className={clsx("h-2 w-2 rounded-full", b.startsWith("long") ? "bg-pos" : "bg-warn")} />
                  {t(`builder.blocks.${b}`)}
                </div>
                <GroupEditor g={draft[b] ?? group("and")} onChange={(g) => setDraft({ ...draft, [b]: g })} catalog={catalog} depth={0} />
              </motion.section>
            ))}
          </motion.div>
        )}
      </Card>
    </div>
  );
}
