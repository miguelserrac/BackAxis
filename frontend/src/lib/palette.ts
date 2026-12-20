/** Categorical palette for multi-series charts (validated for contrast on light & dark). */
export const SERIES_COLORS = ["#2456e8", "#e8590c", "#0c9a6a", "#9333ea", "#d6336c", "#0891b2", "#ca8a04", "#4b5563", "#65a30d", "#c2410c", "#7c3aed", "#0f766e"];
export const seriesColor = (i: number) => SERIES_COLORS[i % SERIES_COLORS.length];
