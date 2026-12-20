/** Categorical palette for multi-series charts: the active accent first, then muted editorial hues. */
export const SERIES_COLORS = ["var(--accent)", "#c2410c", "#0f766e", "#6d28d9", "#be123c", "#0369a1", "#a16207", "#4d7c0f", "#78716c", "#9d174d", "#155e75", "#854d0e"];
export const seriesColor = (i: number) => SERIES_COLORS[i % SERIES_COLORS.length];
