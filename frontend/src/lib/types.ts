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
  needs_benchmark?: boolean;
  source?: "builtin" | "user" | "custom";
}

export type Direction = "long" | "short" | "both";
export type OrderType = "market" | "limit" | "stop";
export type SizingMode = "percent" | "risk" | "fixed" | "vol_target" | "kelly";

export interface BacktestRequest {
  symbol: string;
  timeframe: Timeframe;
  start: string | null;
  end: string | null;
  strategy: string;
  params: Record<string, ParamValue>;
  custom_spec?: BuilderSpec | null;
  initial_capital: number;
  refresh?: boolean;
  label?: string | null;
  commission_pct: number;
  commission_maker_pct?: number | null;
  min_commission?: number;
  slippage_pct: number;
  spread_pct?: number;
  slippage_mode?: "fixed" | "atr";
  slippage_atr?: number;
  borrow_rate_pct?: number;
  funding_rate_pct?: number;
  direction?: Direction;
  order_type?: OrderType;
  order_offset_pct?: number;
  order_valid_bars?: number;
  sizing?: SizingMode;
  position_size_pct: number;
  risk_per_trade_pct?: number;
  fixed_amount?: number;
  vol_target_pct?: number;
  kelly_fraction?: number;
  kelly_cap_pct?: number;
  max_leverage?: number;
  stop_loss_pct: number | null;
  stop_atr?: number | null;
  take_profit_pct: number | null;
  trailing_stop_pct?: number | null;
  trailing_atr?: number | null;
  breakeven_trigger_pct?: number | null;
  breakeven_trigger_r?: number | null;
  scale_out_trigger_pct?: number | null;
  scale_out_trigger_r?: number | null;
  scale_out_fraction_pct?: number;
  time_stop_bars?: number | null;
  time_stop_min_return_pct?: number;
  max_entries?: number;
  atr_period?: number;
  trend_filter_ema?: number | null;
  adx_min?: number | null;
  atr_pct_min?: number | null;
  atr_pct_max?: number | null;
  weekdays?: number[] | null;
  hour_start?: number | null;
  hour_end?: number | null;
  cooldown_bars?: number;
  daily_loss_limit_pct?: number | null;
  max_dd_limit_pct?: number | null;
  dd_action?: "pause" | "reduce";
  dd_pause_bars?: number;
  max_consecutive_losses?: number | null;
  loss_pause_bars?: number;
  annualization?: "auto" | "observed";
  oos_mode?: "none" | "ratio" | "date";
  oos_ratio?: number;
  oos_date?: string | null;
  benchmark?: string | null;
  intrabar_policy?: IntrabarPolicy;
  price_adjustment?: PriceAdjustment;
  session_timezone?: "utc" | "exchange";
}

export type IntrabarPolicy = "conservative" | "optimistic" | "sub_timeframe";
export type PriceAdjustment = "total_return" | "price_return";

/** How stop/target touches inside one bar were resolved for a run. */
export interface IntrabarInfo {
  policy: IntrabarPolicy;
  ambiguous_bars: number;
  stop_first: number;
  target_first: number;
  resolved?: number;
  unresolved?: number;
  sub_timeframe?: string | null;
}

export type StructuralIssue = "duplicates" | "unsorted" | "missing" | "non_positive" | "ohlc_inconsistent";
export type InfoFinding = "extreme_moves" | "gaps";
export type QualityIssue = StructuralIssue | InfoFinding;
export type QualitySeverity = "ok" | "info" | "error";

export interface DataQualitySummary {
  severity: QualitySeverity;
  /** Structural errors only (extreme moves and gaps are informational). */
  total: number;
  structural_errors: number;
  issues: Partial<Record<StructuralIssue, number>>;
  extreme_moves: number;
  gaps: number;
  rows: number;
  calendar: "24/7" | "sessions" | null;
  max_gap_days: number;
}

export interface QualityReport {
  symbol: string;
  key: string;
  adjustment: PriceAdjustment;
  timezone: string;
  rows: number;
  timeframe: string;
  asset_class: string;
  calendar: "24/7" | "sessions";
  extreme_sigma: number;
  first_ts: number | null;
  last_ts: number | null;
  issues: Record<StructuralIssue, number>;
  informational: Record<InfoFinding, number>;
  samples: Record<QualityIssue, number[]>;
  total: number;
  structural_errors: number;
  extreme_moves: number;
  gaps: number;
  severity: QualitySeverity;
  max_gap_days: number;
}

export interface DataStatus {
  offline: boolean;
  /** A download failed and cached data was used instead. */
  fetch_failed?: boolean;
  sources: Record<string, string>;
  adjustment: PriceAdjustment | null;
}

export type ResultNote = "survivorship_bias" | "demo_data";

export interface JobStatus {
  id: string;
  kind: string;
  status: "running" | "cancelling" | "done" | "error" | "cancelled";
  done: number;
  total: number;
  progress_pct: number | null;
  message: string;
  error: string | null;
  elapsed_s: number;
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
  omega: number | null;
  ulcer_index: number | null;
  recovery_factor: number | null;
  var_95_pct: number | null;
  var_99_pct: number | null;
  cvar_95_pct: number | null;
  skewness: number | null;
  kurtosis: number | null;
  sqn: number | null;
  expectancy_r: number | null;
  payoff_ratio: number | null;
  kelly_pct: number | null;
  max_consec_wins: number;
  max_consec_losses: number;
  long_trades: number;
  short_trades: number;
  total_financing: number;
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
  exit_reason: string;
  direction: 1 | -1;
  mae_pct: number;
  mfe_pct: number;
  r_multiple: number | null;
  financing: number;
  partial_exits: number;
  initial_stop: number | null;
  initial_target: number | null;
  equity_at_entry: number;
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

export interface AssetProfile {
  symbol: string;
  asset_class: "equity" | "index" | "forex" | "crypto" | "future";
  currency: string;
  currency_symbol: string;
  price_decimals: number;
  trading_days: number;
  commission_taker: number;
  commission_maker: number;
  spread: number;
  slippage: number;
  borrow_rate: number;
  funding_rate: number;
  benchmark: string;
  timezone?: string;
}

export interface GroupStat {
  trades: number;
  win_rate_pct: number;
  avg_return_pct: number;
  pnl: number;
}

export interface Analytics {
  monthly: { year: number; months: (number | null)[]; total: number | null }[];
  breakdowns: {
    weekday: Record<string, GroupStat>;
    hour: Record<string, GroupStat>;
    regime: Record<string, GroupStat>;
    direction: Record<string, GroupStat>;
    regime_thresholds_pct: (number | null)[];
  };
  rolling: { window: number; sharpe: (number | null)[]; beta: (number | null)[]; correlation: (number | null)[] };
  benchmark_symbol: string;
}

export interface SplitResult {
  index: number;
  time: number;
  is: Metrics;
  oos: Metrics;
}

export interface GuardWarning {
  code: "few_trades" | "no_oos" | "zero_costs" | "short_history" | "params_vs_trades" | "too_good";
  [k: string]: number | string;
}

export interface BacktestResult {
  /** Reference to this run in the engine's recent-runs cache (used by pop-out windows). */
  run_ref?: string;
  candles: { t: number[]; o: number[]; h: number[]; l: number[]; c: number[]; v: number[] };
  position: number[];
  profile: AssetProfile;
  annualization: { periods_per_year: number; mode: string };
  engine: "events" | "vectorized";
  analytics: Analytics;
  crises?: CrisisResult[];
  split: SplitResult | null;
  warnings: GuardWarning[];
  events: { index: number; time: number; kind: string }[];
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
  intrabar?: IntrabarInfo;
  reproducibility?: Reproducibility;
  data_quality?: DataQualitySummary;
  data_status?: DataStatus;
  notes?: ResultNote[];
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
  oos?: CellMetrics;
}

/** Deflated Sharpe ratio of the best combination; Sharpe ratios are annualized. */
export interface DeflatedSharpe {
  probability: number;
  sharpe: number;
  expected_max_sharpe: number;
  /** Combinations tried: those of this run and those of earlier ones. */
  trials: number;
  run_trials: number;
  previous_trials: number;
  bars: number;
  /** Null when the Sharpe ratio is not above the one expected from luck. */
  min_track_record_bars: number | null;
  min_track_record_years: number | null;
}

/** Strategy and buy & hold in a market crash that the backtest covers completely. */
export interface CrisisResult {
  id: "dotcom" | "financial" | "covid" | "rates" | "crypto2018" | "crypto2022";
  start: string;
  end: string;
  strategy: { return_pct: number | null; max_drawdown_pct: number | null };
  benchmark: { return_pct: number | null; max_drawdown_pct: number | null };
}

export interface CostSensitivityResult {
  zero_costs: boolean;
  rows: { multiplier: number; total_return_pct: number | null; sharpe: number | null; max_drawdown_pct: number | null; total_trades: number }[];
  /** First multiplier tested without a positive return. */
  stops_winning_at: number | null;
  reproducibility: Reproducibility;
  elapsed_ms: number;
  log: LogEntry[];
}

/** Results of the robustness tests of one run, identified by its `run_key`. */
export interface RobustResults {
  costs?: CostSensitivityResult;
  /** Sharpe ratio after `time`, the start of the reserved part. */
  oos?: { sharpe: number | null; time: number };
  walkforward?: { wfe_pct: number | null; folds: number };
  dsr?: DeflatedSharpe | null;
  pbo?: OverfittingProbability | null;
  montecarlo?: { prob_ruin_pct: number; ruin_threshold_pct: number; iterations: number };
}

/** What a counter of trials refers to. */
export type TrialScope = { symbol: string; timeframe: string; strategy: string };

/** Probability of backtest overfitting (CSCV) of a grid. */
export interface OverfittingProbability {
  probability: number;
  loss_probability: number;
  combinations: number;
  bars: number;
  partitions: number;
}

export interface OptimizeResult {
  x: { key: string; values: number[] };
  y: { key: string; values: number[] } | null;
  metric: keyof CellMetrics;
  cells: OptimizeCell[];
  best: OptimizeCell | null;
  dsr: DeflatedSharpe | null;
  pbo: OverfittingProbability | null;
  /** Of the parameters of the request, when the grid contains them. */
  dsr_base: DeflatedSharpe | null;
  base_params: Record<string, ParamValue>;
  best_run_key: string | null;
  reproducibility: Reproducibility;
  elapsed_ms: number;
  combinations: number;
  mode: string;
  split: { index: number; time: number } | null;
  log: LogEntry[];
  bars: number;
}

export interface WalkForwardResult {
  metric: string;
  mode: string;
  folds: {
    fold: number;
    train: [number, number];
    test: [number, number];
    params: Record<string, number>;
    is_metric: number | null;
    oos_metric: number | null;
    is_return_pct: number | null;
    oos_return_pct: number | null;
    oos_trades: number | null;
  }[];
  wfe_pct: number | null;
  metrics: Metrics;
  equity: { t: number[]; v: number[]; b: number[] };
  reproducibility: Reproducibility;
  elapsed_ms: number;
  log: LogEntry[];
}

export interface HistBin {
  x0: number;
  x1: number;
  n: number;
}

export interface MonteCarloResult {
  method: string;
  iterations: number;
  unit: "trades" | "bars";
  steps: number[];
  fan: { p5: number[]; p25: number[]; p50: number[]; p75: number[]; p95: number[] };
  final_return: { p5: number; p50: number; p95: number; mean: number; hist: HistBin[] };
  max_drawdown: { p5: number; p50: number; p95: number; hist: HistBin[] };
  prob_loss_pct: number;
  prob_ruin_pct: number;
  prob_final_below_pct: number;
  ruin_threshold_pct: number;
  original: { return_pct: number; max_drawdown_pct: number };
  elapsed_ms: number;
  log: LogEntry[];
  seed?: number;
  reproducibility?: Reproducibility;
}

export interface PortfolioRequest {
  symbols: string[];
  weights: number[] | null;
  weighting: "manual" | "equal" | "inverse_vol";
  rebalance: "none" | "monthly" | "quarterly" | "annual" | "threshold";
  threshold_pct: number;
  vol_lookback: number;
  timeframe: Timeframe;
  start: string | null;
  end: string | null;
  initial_capital: number;
  commission_pct: number;
  slippage_pct: number;
  benchmark: string | null;
  base_currency?: string;
  currencies?: Record<string, string> | null;
  price_adjustment?: PriceAdjustment;
}

export interface FxConversion {
  symbol: string;
  currency: string;
  base: string;
  status: "same" | "converted" | "partial" | "failed";
  pairs: string[];
  coverage_pct: number | null;
  message: string | null;
}

export interface PortfolioResult {
  symbols: string[];
  t: number[];
  equity: number[];
  growth: Record<string, number[]>;
  benchmark: number[] | null;
  benchmark_symbol: string | null;
  metrics: Metrics;
  components: {
    symbol: string;
    avg_weight_pct: number;
    risk_contribution_pct: number;
    return_contribution_pct: number;
    total_return_pct: number;
    cagr_pct: number | null;
    volatility_pct: number | null;
    max_drawdown_pct: number;
    sharpe: number | null;
  }[];
  correlation: number[][];
  weights_history: { time: number; weights: number[] }[];
  rebalances: number;
  turnover: number;
  total_costs: number;
  elapsed_ms: number;
  log: LogEntry[];
  fx?: { base_currency: string; conversions: FxConversion[] };
  warnings?: { code: "fx_failed" | "fx_partial" | "duplicate_symbol"; symbol: string; currency?: string; message: string | null }[];
  notes?: ResultNote[];
  data_status?: DataStatus;
}

export type Comparator = "crosses_above" | "crosses_below" | "gt" | "lt" | "gte" | "lte" | "between";

export interface Operand {
  kind: "price" | "number" | "indicator";
  field?: string | null;
  value?: number | null;
  name?: string | null;
  params?: Record<string, number | string>;
  output?: string | null;
}

export interface Rule {
  type: "rule";
  left: Operand;
  cmp: Comparator;
  right: Operand;
  right2?: Operand | null;
}

export interface RuleGroup {
  type: "group";
  op: "and" | "or";
  rules: (Rule | RuleGroup)[];
}

export interface BuilderSpec {
  name: string;
  description: string;
  long_entry: RuleGroup | null;
  long_exit: RuleGroup | null;
  short_entry: RuleGroup | null;
  short_exit: RuleGroup | null;
}

export interface BuilderCatalog {
  indicators: Record<string, { params: Record<string, number | string>; outputs: string[] }>;
  price_fields: string[];
  comparators: Comparator[];
}

export interface CustomStrategy {
  id: number;
  name: string;
  spec: BuilderSpec;
  created_at: number;
  updated_at: number;
}

export interface UserStrategiesInfo {
  folder: string;
  loaded: StrategyInfo[];
  errors: { file: string; error: string }[];
  template: string;
  /** What to install when there are plugins and no suitable Python; null otherwise. */
  python_missing: string | null;
}

export interface Watchlist {
  id: number;
  name: string;
  symbols: string[];
  created_at: number;
}

export interface StudyLine {
  name: string;
  values: (number | null)[];
}

export interface Study {
  id: string;
  name: string;
  band?: boolean;
  levels?: number[];
  histogram?: (number | null)[];
  lines: StudyLine[];
}

export interface IndicatorsResult {
  overlays: Study[];
  oscillators: Study[];
}

export interface CachedSeries {
  symbol: string;
  /** Cache key (``AAPL#PR`` for price-return candles). */
  key?: string;
  adjustment?: PriceAdjustment;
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

/** Reproducibility metadata stored with results and snapshots. */
export interface Reproducibility {
  app_version: string;
  engine: string;
  data: { data_hash: string; tolerant?: { shape: string; level: (number | null)[] }; symbol: string; timeframe: string; adjustment: PriceAdjustment | null; bars: number; start: number | null; end: number | null };
  intrabar_policy: IntrabarPolicy;
  price_adjustment: PriceAdjustment | null;
  costs: Record<string, number | string | null>;
  seed: number | null;
  /** Same strategy, parameters, settings, costs and data. */
  run_key?: string;
}

export type ScanSignal = "long_entry" | "short_entry" | "exit" | "none";

export interface ScanRow {
  symbol: string;
  timeframe: Timeframe;
  asset_class: string;
  strategy: string;
  strategy_name: string;
  params?: Record<string, ParamValue>;
  ok: boolean;
  error?: string;
  signal?: ScanSignal;
  bar_time?: number;
  close?: number;
  source?: "cache" | "network" | "offline";
  regime?: "bull" | "bear" | null;
  regime_aligned?: boolean | null;
  bars?: number;
}

export interface ScanResult {
  rows: ScanRow[];
  scanned_at: number;
  timeframe: Timeframe;
  strategies: { id: string; name: string }[];
  symbols: string[];
  active: number;
  errors: number;
  elapsed_ms: number;
  log: LogEntry[];
}

export interface PaperTrade {
  id: number;
  symbol: string;
  strategy: string;
  reference: string;
  direction: 1 | -1;
  signal_time: number | null;
  signal_price: number | null;
  entry_time: number | null;
  entry_price: number | null;
  quantity: number;
  stop_loss: number | null;
  take_profit: number | null;
  exit_time: number | null;
  exit_price: number | null;
  fees: number;
  expected_return_pct: number | null;
  notes: string;
  source: "manual" | "scanner" | "backtest";
  status: "pending" | "open" | "closed";
  slippage_drift_pct: number | null;
  pnl: number | null;
  return_pct: number | null;
  unrealized_pnl: number | null;
  mark_price: number | null;
  live_drift_pct: number | null;
}

export type PaperTradeInput = Omit<PaperTrade, "id" | "status" | "slippage_drift_pct" | "pnl" | "return_pct" | "unrealized_pnl" | "mark_price" | "live_drift_pct">;

export interface PaperJournal {
  trades: PaperTrade[];
  summary: {
    capital: number;
    trades: number;
    open: number;
    pending: number;
    closed: number;
    win_rate_pct: number | null;
    net_pnl: number;
    unrealized_pnl: number;
    fees: number;
    profit_factor: number | null;
    avg_return_pct: number | null;
    avg_slippage_drift_pct: number | null;
    avg_live_drift_pct: number | null;
    final_equity: number;
    return_pct: number | null;
    max_drawdown_pct: number;
    curve: { time: number; equity: number }[];
  };
}

export type NotifyEvent = "jobs" | "breakers" | "engine" | "scanner";

export interface SavedBacktest {
  id: number;
  name: string;
  created_at: number;
  request: BacktestRequest;
  summary: Partial<Metrics> & { strategy_name?: string };
  tags: string[];
  notes: string;
  curve?: [number, number][];
  repro?: Partial<Reproducibility>;
}

export interface Settings {
  initial_capital: number;
  commission_pct: number;
  slippage_pct: number;
  position_size_pct: number;
  crypto_exchange: string;
  crypto_fallback_exchanges?: string[];
  theme: "light" | "dark";
  notify_events?: Partial<Record<NotifyEvent, boolean>>;
  notify_desktop?: boolean;
  webhook_enabled?: boolean;
  webhook_discord_url?: string;
  webhook_telegram_token?: string;
  webhook_telegram_chat_id?: string;
}

export interface SymbolHit {
  symbol: string;
  name: string;
  type: string;
  exchange?: string;
  cached: boolean;
}

export type McpSyncTarget = "main" | "focused";

/** State of the local MCP server, as reported by the engine. */
export interface McpStatus {
  available: boolean;
  error: string | null;
  enabled: boolean;
  running: boolean;
  port: number;
  configured_port: number;
  port_matches: boolean;
  url: string;
  require_token: boolean;
  token: string | null;
  live_sync: boolean;
  sync_target: McpSyncTarget;
  ui_listeners: number;
  activity: { calls?: number; errors?: number; last_tool?: string | null; last_at?: number | null; last_error?: string | null };
  stdio: { command: string; args: string[]; env: Record<string, string> };
  settings_path: string;
}

export interface McpSettingsPatch {
  enabled?: boolean;
  port?: number;
  require_token?: boolean;
  live_sync?: boolean;
  sync_target?: McpSyncTarget;
}

/** Light notification sent by the engine when an MCP client finishes a backtest. */
export interface McpRunEvent {
  run_ref: string;
  symbol: string;
  timeframe: string;
  strategy: string;
  strategy_name: string;
  total_return_pct: number | null;
  total_trades: number | null;
}
