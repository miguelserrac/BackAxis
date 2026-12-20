import { useMemo } from "react";
import { create } from "zustand";
import { persist } from "zustand/middleware";
import { en, type Dictionary } from "./en";
import { es } from "./es";

export type Lang = "en" | "es";
export const LANGUAGES: { value: Lang; label: string }[] = [
  { value: "en", label: "English" },
  { value: "es", label: "Español (Castellano)" },
];

const DICTS: Record<Lang, Dictionary> = { en, es };

/** Every translation key, as a dotted path ("ribbon.run", "kpi.hint.cagr"…). */
type Paths<T, P extends string = ""> = {
  [K in keyof T & string]: T[K] extends string
    ? `${P}${K}`
    : string extends keyof T[K]
      ? `${P}${K}.${string}`
      : Paths<T[K], `${P}${K}.`>;
}[keyof T & string];
export type TKey = Paths<typeof en>;
export type Vars = Record<string, string | number>;
export type TFn = (key: TKey, vars?: Vars) => string;

const detect = (): Lang =>
  typeof navigator !== "undefined" && navigator.language?.toLowerCase().startsWith("es") ? "es" : "en";

export const useI18n = create<{ lang: Lang; setLang: (l: Lang) => void }>()(
  persist(
    (set) => ({
      lang: detect(),
      setLang: (lang) => {
        document.documentElement.lang = lang;
        set({ lang });
      },
    }),
    {
      name: "backaxis-language",
      onRehydrateStorage: () => (s) => {
        if (s) document.documentElement.lang = s.lang;
      },
    },
  ),
);

function lookup(dict: unknown, path: string): string | undefined {
  let cur: unknown = dict;
  // Keys inside record groups may contain dots (e.g. "macd.fast"): match greedily.
  const parts = path.split(".");
  for (let i = 0; i < parts.length; i++) {
    if (cur === null || typeof cur !== "object") return undefined;
    const obj = cur as Record<string, unknown>;
    if (parts[i] in obj) {
      cur = obj[parts[i]];
      continue;
    }
    const rest = parts.slice(i).join(".");
    return typeof obj[rest] === "string" ? (obj[rest] as string) : undefined;
  }
  return typeof cur === "string" ? cur : undefined;
}

const interpolate = (s: string, vars?: Vars) => (vars ? s.replace(/\{(\w+)\}/g, (_, k) => String(vars[k] ?? `{${k}}`)) : s);

export function makeT(lang: Lang) {
  const dict = DICTS[lang];
  /** Typed lookup with `{var}` interpolation; falls back to English, then to the key. */
  const t = ((key: string, vars?: Vars) => interpolate(lookup(dict, key) ?? lookup(en, key) ?? key, vars)) as TFn;
  /** Untyped lookup for keys built at runtime; returns `fallback` when missing. */
  const tx = (key: string, fallback: string, vars?: Vars) => interpolate(lookup(dict, key) ?? fallback, vars);
  /** Array values (weekday / month labels). */
  const arr = (key: string): string[] => {
    let cur: unknown = dict;
    for (const part of key.split(".")) cur = cur && typeof cur === "object" ? (cur as Record<string, unknown>)[part] : undefined;
    return Array.isArray(cur) ? (cur as string[]) : [];
  };
  const helpers = {
    strategyName: (id: string, fallback = id) => tx(`strategies.${id}.name`, fallback),
    strategyShort: (id: string, fallback = id) => tx(`strategies.${id}.short`, fallback),
    strategyDesc: (id: string, fallback = "") => tx(`strategies.${id}.description`, fallback),
    category: (c: string) => tx(`strategies.categories.${c}`, c),
    param: (strategyId: string, key: string, fallback = key) =>
      lookup(dict.params.byStrategy, `${strategyId}.${key}`) ?? tx(`params.${key}`, fallback),
    option: (v: string) => dict.params.options[v] ?? v,
    reason: (r: string) => dict.trades.reasons[r] ?? r,
    symbolType: (ty: string) => dict.symbols.types[ty] ?? ty,
  };
  return { t, tx, arr, lang, locale: lang === "es" ? "es-ES" : "en-US", ...helpers };
}

export type I18n = ReturnType<typeof makeT>;

/** Reactive translator: components re-render when the language changes. */
export function useT(): I18n {
  const lang = useI18n((s) => s.lang);
  return useMemo(() => makeT(lang), [lang]);
}

/** Non-reactive translator for stores, hooks and callbacks. */
export const i18n = (): I18n => makeT(useI18n.getState().lang);
export const currentLocale = () => (useI18n.getState().lang === "es" ? "es-ES" : "en-US");
