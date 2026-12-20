import { create } from "zustand";
import { persist } from "zustand/middleware";
import type { Config } from "./app";

export type Density = "compact" | "standard" | "spacious";
export type CurrencyPref = "auto" | "USD" | "EUR" | "GBP";
export type DateFormat = "iso" | "dmy" | "mdy";
export type LayoutPreset = "standard" | "chart" | "tearsheet" | "compact";
export type SeriesStyle = "candles" | "heikin" | "line" | "area";
export type ScaleMode = "linear" | "log" | "percent";
export type HotkeyAction = "run" | "palette" | "export" | "save" | "toggleSide" | "toggleBottom" | "fullscreen" | "shortcuts" | "newWindow";

export interface StudyConfig {
  type: string;
  params?: Record<string, number | string>;
}

export interface CustomPreset {
  id: string;
  name: string;
  config: Partial<Config>;
}

export const TRADE_COLUMNS = ["id", "side", "entry", "entryPrice", "exit", "exitPrice", "size", "commission", "pnl", "ret", "r", "mae", "mfe", "bars", "reason"] as const;
export type TradeColumn = (typeof TRADE_COLUMNS)[number];

export const DEFAULT_HOTKEYS: Record<HotkeyAction, string> = {
  run: "mod+r",
  palette: "mod+k",
  export: "mod+e",
  save: "mod+s",
  toggleSide: "mod+b",
  toggleBottom: "mod+j",
  fullscreen: "mod+shift+f",
  shortcuts: "shift+?",
  newWindow: "mod+shift+n",
};

interface PrefsState {
  density: Density;
  currency: CurrencyPref;
  dateFormat: DateFormat;
  decimals: number;
  sideWidth: number;
  layout: LayoutPreset;
  chartStyle: SeriesStyle;
  chartScale: ScaleMode;
  studies: StudyConfig[];
  oscillator: string | null;
  showTradeLines: boolean;
  showLevels: boolean;
  tradeColumns: TradeColumn[];
  hotkeys: Record<HotkeyAction, string>;
  customPresets: CustomPreset[];
  set: (patch: Partial<Omit<PrefsState, "set" | "toggleStudy" | "addPreset" | "removePreset" | "setHotkey" | "resetHotkeys">>) => void;
  toggleStudy: (study: StudyConfig) => void;
  addPreset: (p: CustomPreset) => void;
  removePreset: (id: string) => void;
  setHotkey: (action: HotkeyAction, combo: string) => void;
  resetHotkeys: () => void;
}

export const usePrefs = create<PrefsState>()(
  persist(
    (set, get) => ({
      density: "standard",
      currency: "auto",
      dateFormat: "iso",
      decimals: 2,
      sideWidth: 300,
      layout: "standard",
      chartStyle: "candles",
      chartScale: "linear",
      studies: [],
      oscillator: null,
      showTradeLines: true,
      showLevels: true,
      tradeColumns: ["id", "side", "entry", "entryPrice", "exit", "exitPrice", "size", "commission", "pnl", "ret", "r", "bars", "reason"],
      hotkeys: DEFAULT_HOTKEYS,
      customPresets: [],
      set: (patch) => set(patch),
      toggleStudy: (study) => {
        const exists = get().studies.some((s) => s.type === study.type);
        set({ studies: exists ? get().studies.filter((s) => s.type !== study.type) : [...get().studies, study] });
      },
      addPreset: (p) => set({ customPresets: [...get().customPresets.filter((x) => x.id !== p.id), p] }),
      removePreset: (id) => set({ customPresets: get().customPresets.filter((p) => p.id !== id) }),
      setHotkey: (action, combo) => set({ hotkeys: { ...get().hotkeys, [action]: combo } }),
      resetHotkeys: () => set({ hotkeys: DEFAULT_HOTKEYS }),
    }),
    {
      name: "backaxis-preferences",
      version: 1,
      merge: (persisted, current) => {
        const p = (persisted ?? {}) as Partial<PrefsState>;
        return { ...current, ...p, hotkeys: { ...DEFAULT_HOTKEYS, ...(p.hotkeys ?? {}) } };
      },
    },
  ),
);
