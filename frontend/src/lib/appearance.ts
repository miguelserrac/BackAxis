import { create } from "zustand";
import { persist } from "zustand/middleware";

export type AccentId = "mono" | "slate" | "emerald" | "indigo" | "bronze" | "burgundy" | "custom";

/** Accent presets, tuned separately for light and dark surfaces. */
export const ACCENTS: Record<Exclude<AccentId, "custom">, { light: string; dark: string }> = {
  mono: { light: "#18181b", dark: "#f4f4f5" },
  slate: { light: "#44608a", dark: "#8ea7cc" },
  emerald: { light: "#047857", dark: "#34d399" },
  indigo: { light: "#4f46e5", dark: "#8b8cf8" },
  bronze: { light: "#a16207", dark: "#e0a64a" },
  burgundy: { light: "#8b1e3f", dark: "#e07a95" },
};

export const ACCENT_ORDER: AccentId[] = ["mono", "slate", "emerald", "indigo", "bronze", "burgundy", "custom"];

export const useAppearance = create<{
  accent: AccentId;
  custom: string;
  setAccent: (a: AccentId) => void;
  setCustom: (hex: string) => void;
}>()(
  persist(
    (set) => ({
      accent: "mono",
      custom: "#2f6f62",
      setAccent: (accent) => set({ accent }),
      setCustom: (custom) => set({ custom, accent: "custom" }),
    }),
    { name: "backaxis-appearance" },
  ),
);

const hexToRgb = (hex: string): [number, number, number] => {
  const h = hex.replace("#", "");
  const full = h.length === 3 ? h.split("").map((c) => c + c).join("") : h.padEnd(6, "0").slice(0, 6);
  const n = parseInt(full, 16);
  return [(n >> 16) & 255, (n >> 8) & 255, n & 255];
};

const toHex = (rgb: number[]) => "#" + rgb.map((v) => Math.round(Math.max(0, Math.min(255, v))).toString(16).padStart(2, "0")).join("");

const mix = (a: [number, number, number], b: [number, number, number], t: number) => a.map((v, i) => v + (b[i] - v) * t);

const luminance = ([r, g, b]: number[]) => {
  const c = [r, g, b].map((v) => {
    const s = v / 255;
    return s <= 0.03928 ? s / 12.92 : ((s + 0.055) / 1.055) ** 2.4;
  });
  return 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
};

export function resolveAccent(accent: AccentId, custom: string, theme: "light" | "dark"): string {
  if (accent !== "custom") return ACCENTS[accent][theme];
  // Keep custom colors legible on dark surfaces by lifting very dark picks.
  const rgb = hexToRgb(custom);
  if (theme === "dark" && luminance(rgb) < 0.12) return toHex(mix(rgb, [255, 255, 255], 0.45));
  return custom;
}

/** Writes every accent-derived CSS variable on <html>; applies instantly app-wide. */
export function applyAccent(accent: AccentId, custom: string, theme: "light" | "dark") {
  const hex = resolveAccent(accent, custom, theme);
  const rgb = hexToRgb(hex);
  const lum = luminance(rgb);
  const hover = theme === "light" ? mix(rgb, lum < 0.05 ? [90, 90, 96] : [0, 0, 0], lum < 0.05 ? 0.22 : 0.14) : mix(rgb, [255, 255, 255], 0.16);
  const root = document.documentElement.style;
  root.setProperty("--accent", hex);
  root.setProperty("--accent-rgb", rgb.join(", "));
  root.setProperty("--accent-hover", toHex(hover));
  root.setProperty("--accent-soft", `rgba(${rgb.join(", ")}, ${theme === "light" ? 0.07 : 0.12})`);
  root.setProperty("--accent-ring", `rgba(${rgb.join(", ")}, ${theme === "light" ? 0.18 : 0.3})`);
  root.setProperty("--accent-contrast", lum > 0.45 ? "#111113" : "#ffffff");
}
