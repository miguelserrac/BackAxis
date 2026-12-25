import { BarChart3, Blocks, CandlestickChart, Dices, FileSpreadsheet, GitCompareArrows, Grid3x3, ListOrdered, NotebookPen, PieChart, Radar, Scale, ScatterChart, ShieldCheck, type LucideIcon } from "lucide-react";
import type { View } from "../../store/app";

/**
 * Registry of panels that can live in their own pop-out window. Adding an entry
 * here (plus its renderer in PanelContent and its name in i18n `windows.panels`)
 * is all a new module needs to support pop-out.
 */
export const PANEL_KINDS = ["chart", "trades", "metrics", "tearsheet", "mae", "montecarlo", "robustness", "comparison", "compare", "optimize", "portfolio", "builder", "scanner", "paper"] as const;
export type PanelKind = (typeof PANEL_KINDS)[number];

export type BottomTabKind = "trades" | "metrics" | "tearsheet" | "mae" | "montecarlo" | "robustness" | "comparison";

export interface PanelDef {
  icon: LucideIcon;
  /** Default logical size of the pop-out window. */
  size: [number, number];
  /** The bottom-dock tab it replaces, if any. */
  bottomTab?: BottomTabKind;
  /** The module view it replaces, if any. */
  view?: View;
}

export const PANELS: Record<PanelKind, PanelDef> = {
  chart: { icon: CandlestickChart, size: [1200, 720] },
  trades: { icon: ListOrdered, size: [1100, 460], bottomTab: "trades" },
  metrics: { icon: BarChart3, size: [760, 640], bottomTab: "metrics" },
  tearsheet: { icon: FileSpreadsheet, size: [1100, 760], bottomTab: "tearsheet" },
  mae: { icon: ScatterChart, size: [900, 560], bottomTab: "mae" },
  montecarlo: { icon: Dices, size: [980, 620], bottomTab: "montecarlo" },
  robustness: { icon: ShieldCheck, size: [980, 720], bottomTab: "robustness" },
  comparison: { icon: Scale, size: [640, 520], bottomTab: "comparison" },
  compare: { icon: GitCompareArrows, size: [1280, 780], view: "compare" },
  optimize: { icon: Grid3x3, size: [1280, 800], view: "optimize" },
  portfolio: { icon: PieChart, size: [1280, 800], view: "portfolio" },
  builder: { icon: Blocks, size: [1280, 800], view: "builder" },
  scanner: { icon: Radar, size: [1240, 760], view: "scanner" },
  paper: { icon: NotebookPen, size: [1240, 780], view: "paper" },
};

export const isPanelKind = (k: string | null | undefined): k is PanelKind => !!k && (PANEL_KINDS as readonly string[]).includes(k);

export const panelForView = (view: View): PanelKind | null => (PANEL_KINDS.find((k) => PANELS[k].view === view) as PanelKind | undefined) ?? null;
