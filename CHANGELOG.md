# Changelog

All notable changes to BackAxis are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and the project follows [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [0.9.0] - 2026-12-25

Is it skill or luck? This version measures how much of a result can come from trying many combinations.

### Added
- **Deflated Sharpe Ratio** (Optimize): the probability that the Sharpe ratio of the best combination beats the best one that luck alone would give after that many trials, with the length of history it needs to be convincing.
- **Probability of Backtest Overfitting** (Optimize): how often the best combination of one half of the history falls in the worse half of the ranking in the other, over the 12,870 splits of the CSCV method, and how often it loses money there.
- **Trial counter**: every distinct combination tried by symbol, timeframe and strategy, in the optimizer or by hand, is stored and hardens the Deflated Sharpe Ratio. Repeating one does not count, and the counter can be reset. It does not know about tests made before this version.
- **Robustness** tab, which also opens in its own window:
  - **Robustness report**: seven tests (trades, out-of-sample Sharpe ratio, walk-forward efficiency, Deflated Sharpe Ratio, probability of overfitting, doubled costs and risk of ruin) with one plain sentence each. A test that did not run with the current strategy, parameters, costs and data is shown as *Not run*, and a button runs what is missing. There is no overall score.
  - **Sensitivity to costs**: the backtest with commission, spread and slippage multiplied by 0, 1, 2, 3 and 5, and the multiplier at which it stops making money.
  - **Crisis periods**: strategy and buy & hold in four market crashes, and two more for crypto, when the backtest covers them completely.
- The robustness report, the sensitivity to costs and the crisis periods are part of the HTML/PDF tearsheet.
- The MCP tool `optimize_parameters` returns `dsr` and `pbo`, with a warning when they are not convincing.
- `docs/methodology.md` describes the formulas, limits and thresholds.

### Changed
- The database moves to schema version 5, with the usual copy before the migration. Backups include the trial counter.
- Results carry a `run_key`: a fingerprint of the strategy, parameters, settings, costs and data behind them.

## [0.8.0] - 2026-12-25

### Changed
- **The engine is now written in Rust** and runs inside the application. There is no background process, PyInstaller bundle or Python in the installer. Trades, metrics, `data_hash` and Monte Carlo paths match the Python engine, and the HTTP API, the MCP tools, the database and the backup files are the same.
- Yahoo Finance and the crypto exchanges are read directly, without `yfinance` or `ccxt`. The supported exchanges are Binance, Kraken, Coinbase, OKX, KuCoin, Bybit and Bitstamp; other names accepted by `ccxt` as backup exchanges no longer work.
- **Python strategy plugins** keep working without changes, now with the Python installed on the computer (Python 3 with pandas and numpy). Without it the rest of the application works and the Builder explains what to install.
- MCP clients configured over HTTP or stdio need no changes: the console executable stays at the same path.
- The engine log is `backend.log`; `engine.log` is no longer written.

### Fixed
Defects of the previous engine. They change some results on purpose; the reference data of the affected tests was recorded again with the same corrections.
- **ATR slippage** reads the bar before the fill instead of the execution bar, whose range is not known at the open. Fill prices with this option change slightly.
- **MAE and MFE** have one definition in both simulators: the prices reached while the trade was open. Profits, metrics and trades do not change.
- **Walk-forward efficiency** is not shown when the in-sample return is zero or negative (−6 % over −2 % was shown as 300 %).
- **Walk-forward with Dual Momentum** works; it always ended without results.
- **Signal Scanner**: Dual Momentum uses the benchmark and price adjustment of the strategy, like the backtest.
- **Price Return** series: a weekly or intraday candle saved while it was forming is corrected by the next download. Refresh the series in the Data view to correct older ones.
- **CSV import** accepts rows that end with a separator and dates written as `20240102`; both were imported as candles of 1970 without a warning. Import those files again.
- **Crypto**: when an exchange has no candles for a range, the backup exchanges are tried and the range is not recorded as downloaded.
- **Crypto**: Bitstamp has no weekly candles, and bars of three days were stored as weekly. A backup exchange is used and the wrong series are downloaded again.
- **Snapshots** are no longer marked *Data updated since this capture* because Yahoo rounds the adjusted prices differently in each download: new snapshots store a second fingerprint that ignores it. `data_hash` does not change, and snapshots saved by earlier versions are still compared with it alone.
- Restoring a backup keeps the date of the snapshots.
- A bar without an opening price no longer spoils the trades that follow.

### Removed
- The generated API documentation (`/docs`, `/openapi.json`) of the local engine.

## [0.2.0 – 0.7.1] - 2026-12-20 to 2026-12-21

### Added
- **Signal Scanner** (Ctrl+8): current signal of up to six strategies on the last closed bar of every asset in a watchlist or quick list, with trend regime, cache/network source, sorting, filters, one-click Backtest / new window / Paper Trading, job cancellation and a `run_signal_scanner` MCP tool.
- **Paper Trading** journal (Ctrl+9) backed by SQLite: simulated trades with slippage drift, live drift against the backtest, paper equity curve and CSV export (with spreadsheet formula-injection guard). No broker connection.
- **Notifications**: native desktop notifications (official Tauri notification plugin, in-app fallback) and optional Discord / Telegram webhooks for long runs, circuit breakers, engine failures and new scanner signals, configurable per event with a *Send test* action.
- **Reproducibility**: deterministic `data_hash` of the candles behind every result, app/engine version, intrabar policy, costs and Monte Carlo seed in results, snapshots, the tearsheet and CSV exports; fixed or random Monte Carlo seed persisted with the workspace; snapshots flag *Data updated since this capture*.
- Bundled **synthetic demo dataset** (`DEMO:INDEX`, `DEMO:CRYPTO`) and a dismissible three-step **getting-started guide** with *Load sample & run*, available again from Settings.
- **Golden reconciliation tests** with hand-computed results (t → t+1 fills, percentage and minimum commissions, slippage, gaps through stops, stop and target in one bar, P&L, equity, drawdown, win rate, profit factor, Sharpe, Sortino).
- `docs/methodology.md`, `SECURITY.md`, `CITATION.cff`, this changelog and Dependabot configuration.
- Financial disclaimer in the README, the HTML/PDF tearsheet and Settings → About.

### Changed
- Data integrity now separates **structural errors** (duplicates, ordering, NaN, non-positive prices, OHLC inconsistencies), the only findings counted as issues, from **informational** findings: **extreme moves** (formerly reported as bad ticks) and calendar gaps.
- The result chart shows a compact monochrome **ⓘ Assumptions** chip; the warning tone is reserved for structural errors, failed downloads and offline data. The popover lists intrabar policy, price adjustment, structural integrity, extreme volatility, data source and reproducibility on separate lines.
- CI runs on pushes to `main` and on pull requests: Python 3.11–3.13 tests (golden tests first), `tsc --noEmit` and the production build, `cargo check` and `cargo clippy -D warnings`, and `CITATION.cff` validation.
- Accessibility: secondary text meets WCAG AA contrast in light and dark themes, a visible `:focus-visible` outline uses the accent color, dialogs trap focus and restore it on close, and icon-only buttons carry translated labels.
- SQLite schema v4 (automatic backup before migrating): snapshot reproducibility metadata and the paper-trading table.

### Added (earlier work since 0.1.0)
- Explicit intrabar policy (conservative, optimistic, lower timeframe) for stops and targets touched in the same bar; Total Return / Price Return selector with separate cache keys; survivorship-bias note.
- Historical FX normalization for multi-currency portfolios; data integrity inspector; exchange-clock session filters.
- Provider retries with backoff and jitter, backup crypto exchanges and offline serving of cached data.
- Cancellable long jobs with real progress; engine watchdog with automatic and manual restarts; rotating logs and a sanitized diagnostics `.zip`; error boundaries.
- Local MCP server (Streamable HTTP and stdio) with live UI sync; native multi-window workspaces and pop-out panels.
- Professional workstation interface, event-driven engine and validation suite (walk-forward, Monte Carlo, portfolio, Strategy Builder, Python plugins).
- Native auto-updater with stable and pre-release channels; editorial redesign, EN/ES localization and accent theming.
- SQLite WAL with serialized writes, busy timeout and a backup before every schema migration.

### Fixed
- The Signal Scanner follows the traded direction like the backtester: with long-only trading a bearish cross is reported as *Exit*, not as *Short entry*.
- Paper Trading view: no duplicated strategy name in the reference line, every column visible at 1440 px, quantities with two decimals and newest trades first.
- Portfolio engine: a ticker repeated in the basket (in any letter case) is merged into one component with its manual weights added and a named warning, instead of silently switching to equal weights; manual weights that do not match the assets, or add up to zero, are rejected with a clear error; the benchmark KPI is only labelled with the benchmark ticker when its curve could be loaded.
- Portfolio view: two-line asset rows (ticker and remove, then native-currency selector and weight) with no overlapping fields; read-only *Auto* / effective weights for equal weight and inverse volatility; in manual mode a live *Total* with a discreet warning and *Normalize to 100 %*, and full allocations stay at 100 % when assets are added or removed; the default basket has distinct assets (SPY, QQQ, GLD, BTC/USDT), *Add asset* proposes a ticker not yet in the basket and duplicated rows are flagged and block the run; saved baskets with repeated tickers or colliding row ids are repaired on load.
- Portfolio view: the top bar shows the daily/weekly timeframe and the date range it uses, and its main button, Ctrl+R and F5 run the portfolio (*Run portfolio*); the in-panel button remains only in the pop-out window.
- Numeric fields place their unit beside the value instead of over it (no more "60elas"); the base-currency field stacks label, selector and help text; correlation values stay legible on dark cells; component curves for tickers with a dot (SAN.MC, VOD.L) are drawn.
- Percentages and numbers that round to zero print as `0.00`, never `-0.00` (e.g. the paper-trading slippage drift).
- Robustness checks on the chart use the monochrome style of the Assumptions chip; the warning tone stays reserved for structural data errors, failed downloads and offline data.

### Documentation
- New README screenshots of the Signal Scanner and the Paper Trading journal.
- Backtest, grid-search heatmap, strategy comparison, Signal Scanner and Paper Trading screenshots regenerated with the current interface (Scanner and Paper in the navigation, Assumptions chip, current version in the status bar).

### Security
- Webhook URLs, Telegram bot tokens and chat IDs are redacted from every log line and from the diagnostics `.zip`; webhook deliveries never echo them in errors.

## [0.1.0] - 2026-12-20

### Added
- Initial release of BackAxis: Tauri v2 desktop shell, Python engine sidecar with automatic market data (Yahoo Finance, ccxt) and SQLite cache, vectorized backtesting with next-bar execution, metrics, optimization and strategy comparison.

[0.8.0]: https://github.com/miguelserrac/BackAxis/commits/main
[0.2.0 – 0.7.1]: https://github.com/miguelserrac/BackAxis/releases
[0.1.0]: https://github.com/miguelserrac/BackAxis/commit/1ed3b84
