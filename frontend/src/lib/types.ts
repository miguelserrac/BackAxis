export type Timeframe = "15m" | "1h" | "4h" | "1d" | "1wk";
export type ParamValue = number | string;

export interface ParamSpec {
  key: string;
  label: string;
  type: "int" | "float" | "choice";
  default: ParamValue;
  min: number | null;
  max: number | null;
  step: number | null;
  options: string[] | null;
  help: string;
}

export interface StrategyInfo {
  id: string;
  name: string;
  category: string;
  description: string;
  params: ParamSpec[];
}

export interface BacktestRequest {
  symbol: string;
  timeframe: Timeframe;
  start: string | null;
  end: string | null;
  strategy: string;
  params: Record<string, ParamValue>;
  initial_capital: number;
  commission_pct: number;
  slippage_pct: number;
  position_size_pct: number;
  stop_loss_pct: number | null;
  take_profit_pct: number | null;
  refresh?: boolean;
  label?: string | null;
}

export interface Metrics {
  initial_capital: number;
  final_equity: number;
  net_profit: number;
  total_return_pct: number;
  cagr_pct: number | null;
  benchmark_return_pct: number;
  benchmark_cagr_pct: number | null;
  alpha_pct: number;
  beta: number | null;
  max_drawdown_pct: number;
  benchmark_max_drawdown_pct: number;
  volatility_pct: number | null;
  sharpe: number | null;
  sortino: number | null;
  benchmark_sharpe: number | null;
  calmar: number | null;
  win_rate_pct: number | null;
  profit_factor: number | null;
  total_trades: number;
  winning_trades: number;
  losing_trades: number;
  avg_trade_pct: number | null;
  best_trade_pct: number | null;
  worst_trade_pct: number | null;
  avg_win: number | null;
  avg_loss: number | null;
  expectancy: number | null;
  avg_duration_days: number | null;
  avg_bars_held: number | null;
  total_commission: number;
  exposure_pct: number | null;
  years: number;
  bars: number;
  periods_per_year: number;
}

export interface Trade {
  id: number;
  entry_time: number;
  exit_time: number;
  entry_price: number;
  exit_price: number;
  shares: number;
  commission: number;
  pnl: number;
  return_pct: number;
  bars_held: number;
  duration_s: number;
  exit_reason: "Signal" | "Stop-Loss" | "Take-Profit" | "End of data";
}

export interface LogEntry {
  t: number;
  level: "info" | "warn" | "error" | "success";
  msg: string;
}

export interface Overlay {
  name: string;
  color: string;
  style: "solid" | "dashed";
  values: (number | null)[];
}

export interface Oscillator {
  name: string;
  levels: number[];
  lines: { name: string; color: string; values: (number | null)[] }[];
  histogram: (number | null)[] | null;
}

export interface BacktestResult {
  candles: { t: number[]; o: number[]; h: number[]; l: number[]; c: number[]; v: number[] };
  equity: number[];
  benchmark: number[];
  drawdown: number[];
  benchmark_drawdown: number[];
  overlays: Overlay[];
  oscillator: Oscillator | null;
  trades: Trade[];
  metrics: Metrics;
  request: BacktestRequest;
  strategy: StrategyInfo;
  log: LogEntry[];
  timing_ms: { data: number; engine: number };
}

export interface CompareRun {
  key: string;
  label: string;
  ok: boolean;
  error?: string;
  metrics?: Metrics;
  symbol: string;
  strategy: string;
  params: Record<string, ParamValue>;
  bench_key?: string;
  log: LogEntry[];
}

export interface CompareResult {
  runs: CompareRun[];
  series: Record<string, number | null>[];
}

export interface GridAxis {
  key: string;
  start: number;
  stop: number;
  step: number;
}

export type CellMetrics = Pick<
  Metrics,
  | "total_return_pct"
  | "cagr_pct"
  | "sharpe"
  | "sortino"
  | "max_drawdown_pct"
  | "win_rate_pct"
  | "profit_factor"
  | "total_trades"
  | "calmar"
  | "alpha_pct"
>;

export interface OptimizeCell {
  x: number;
  y?: number;
  valid: boolean;
  metrics?: CellMetrics;
}

export interface OptimizeResult {
  x: { key: string; values: number[] };
  y: { key: string; values: number[] } | null;
  metric: keyof CellMetrics;
  cells: OptimizeCell[];
  best: OptimizeCell | null;
  base_params: Record<string, ParamValue>;
  elapsed_ms: number;
  combinations: number;
  mode: string;
  log: LogEntry[];
  bars: number;
}

export interface CachedSeries {
  symbol: string;
  timeframe: Timeframe;
  source: string;
  coverage_start: number;
  coverage_end: number;
  updated_at: number;
  rows: number;
  first_ts: number | null;
  last_ts: number | null;
  size_bytes: number;
}

export interface SavedBacktest {
  id: number;
  name: string;
  created_at: number;
  request: BacktestRequest;
  summary: Partial<Metrics> & { strategy_name?: string };
}

export interface Settings {
  initial_capital: number;
  commission_pct: number;
  slippage_pct: number;
  position_size_pct: number;
  crypto_exchange: string;
  theme: "light" | "dark";
}

export interface SymbolHit {
  symbol: string;
  name: string;
  type: string;
  exchange?: string;
  cached: boolean;
}
