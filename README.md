<div align="center">

<img src="src-tauri/icons/128x128@2x.png" width="104" alt="BackAxis logo" />

# BackAxis

**Visual backtesting and quantitative analysis for Windows.**
A native desktop workspace to design, test, compare and optimize trading strategies, with market data that downloads itself.

[![Build Windows installer](https://github.com/miguelserrac/BackAxis/actions/workflows/build-windows.yml/badge.svg)](https://github.com/miguelserrac/BackAxis/actions/workflows/build-windows.yml)
[![CI](https://github.com/miguelserrac/BackAxis/actions/workflows/ci.yml/badge.svg)](https://github.com/miguelserrac/BackAxis/actions/workflows/ci.yml)
[![Latest release](https://img.shields.io/github/v/release/miguelserrac/BackAxis?display_name=tag&sort=semver)](https://github.com/miguelserrac/BackAxis/releases/latest)
[![License: MIT](https://img.shields.io/badge/license-MIT-2456e8.svg)](LICENSE)
![Platform](https://img.shields.io/badge/platform-Windows%2010%20%7C%2011-0078D4?logo=windows)

![Tauri](https://img.shields.io/badge/Tauri-v2-24C8DB?logo=tauri&logoColor=white)
![Rust](https://img.shields.io/badge/Rust-stable-000000?logo=rust)
![React](https://img.shields.io/badge/React-19-61DAFB?logo=react&logoColor=black)
![TypeScript](https://img.shields.io/badge/TypeScript-5-3178C6?logo=typescript&logoColor=white)
![Python](https://img.shields.io/badge/Python-3.11%2B-3776AB?logo=python&logoColor=white)
![FastAPI](https://img.shields.io/badge/FastAPI-local%20API-009688?logo=fastapi&logoColor=white)

[**⬇ Download BackAxis-Setup.exe**](https://github.com/miguelserrac/BackAxis/releases/latest/download/BackAxis-Setup.exe)

</div>

> **Disclaimer.** BackAxis is an analytical and educational tool. It does not provide financial advice or investment recommendations. Backtests are simulations on historical data and do not guarantee future results. Use it at your own risk; see the [MIT License](LICENSE).

---

![BackAxis backtest workspace](docs/screenshots/backtest.png)

## Highlights

- **Zero CSV workflow.** Type a ticker and run. Stocks, ETFs, indices and forex come from **Yahoo Finance** (`AAPL`, `SPY`, `^GSPC`, `EURUSD=X`); crypto pairs come from **Binance via ccxt** (`BTC/USDT`, `ETH/USDT`), with automatic fallback to other major exchanges.
- **Smart local cache.** Every download is stored in `backaxis_cache.db` (SQLite). Later runs load instantly from disk, and only the candles that are missing get downloaded.
- **Institutional execution engine.** Signals computed on the close of bar *t* are filled at the **open of bar *t+1*** (no look-ahead bias). Long only, short only or long & short; market, limit and stop orders; maker/taker fees with a minimum per fill, spread, fixed or ATR-scaled slippage, and borrow/funding costs.
- **Position & risk management:** % or ATR stop-loss, take-profit, % or ATR trailing stops, break-even after +X% or +XR, scale-out at TP1, time stops, pyramiding, trend/ADX/volatility/session filters, cooldown after stops and account circuit breakers (daily loss, max drawdown pause or size reduction, losing streaks), all logged in the Execution Log.
- **Professional sizing:** % of equity, fixed fractional risk (sized from the stop distance), fixed amount, volatility targeting and capped (half-)Kelly.
- **Smart defaults:** automatic asset-class detection (equity/ETF, index, forex, crypto) sets the annualization factor (252 vs 365 days), typical costs, currency and price precision. Six one-click professional profiles (conservative swing, balanced quant, aggressive momentum, crypto spot, crypto perpetuals, intraday), plus your own.
- **Eleven built-in strategies:** SMA/EMA crossover, RSI reversion, Bollinger, MACD, Donchian, Turtle (Donchian + EMA + ATR), Keltner, SuperTrend, Stochastic RSI, anchored VWAP reversion and Dual Momentum. Also a **no-code Strategy Builder** (AND/OR rule groups, JSON import/export) and validated **Python strategy plugins**.
- **Validation suite:** in-sample/out-of-sample split, walk-forward analysis (rolling or anchored, stitched OOS curve, walk-forward efficiency), plateau-robustness heatmaps, Monte Carlo (trade bootstrap/permutation, block bootstrap of returns) with fan charts and risk-of-ruin, and an overfitting guard.
- **Tearsheet analytics:** monthly/annual returns matrix, MAE/MFE scatter, return distributions in % and R, weekday/hour/volatility-regime breakdowns, rolling Sharpe, beta and correlation against any benchmark, plus Omega, Ulcer, recovery factor, SQN, VaR/CVaR, payoff, streaks, skewness, kurtosis and Kelly %.
- **Portfolio backtester:** multi-asset baskets with manual, equal or inverse-volatility weights, calendar or drift rebalancing, correlation matrix and risk/return contribution.
- **Editorial workspace:** a compact ribbon, collapsible parameter panel, a flat metrics band, synchronized candlestick / oscillator / equity / drawdown panes, a virtualized trade log, a console and keyboard shortcuts. Monochrome by default, with light and dark themes.
- **Personalization:** switch the whole interface between **English** and **Spanish (Castilian)** at runtime (engine messages included), and pick an **accent color** (graphite, slate blue, emerald, indigo, bronze, burgundy or any custom color). Both choices apply instantly and persist.
- **Fluid motion:** staggered result choreography, count-up KPIs, shared sliding indicators on navigation, tabs and selectors, and spring-based panels, all GPU-friendly (`transform`/`opacity`) and respecting the OS "reduce motion" setting.
- **Strategy lab:** compare up to 12 strategies or assets side by side, and run multi-core **grid-search optimization** with an interactive Sharpe/return **heatmap**.
- **Workspace that adapts to you:** resizable panels, chart full-screen, layout presets, Candles/Heikin-Ashi/Line/Area, Linear/Log/% scales, on-the-fly studies and oscillator panes, trade lines with SL/TP levels, configurable trade-log columns, density, currency/date/decimal formats, rebindable shortcuts, experiment snapshots with tags and notes, watchlists, HTML/PDF tearsheet export and full backup/restore.
- **Multi-window, multi-monitor.** Open independent workspaces (<kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>N</kbd>), each with its own ticker, strategy, results and view, so you can study `BTC/USDT` on one screen and optimize `SPY` on another. Pop out the chart, trade log, metrics, tearsheet, MAE/MFE, Monte Carlo, Compare, Optimize, Portfolio or Builder into their own windows, pin them *always on top* and dock them back with one click. Pop-outs follow their workspace live (runs, parameters, loading state), and clicking a trade in a popped-out trade log zooms the chart wherever it is. Language, theme, accent, density, formats, watchlists and cache changes sync across every window, and window positions are restored only onto monitors that are still connected.
- **Daily-use tools.** A **Signal Scanner** evaluates one or more strategies on the last closed bar of every asset in a watchlist (long/short entry, exit, trend regime, cache or network source) and opens any row in Backtest or a new window. A local **Paper Trading** journal tracks simulated positions (no broker, no real money) with slippage drift, live drift against the backtest, an equity curve and CSV export. Optional **desktop notifications** and **Discord / Telegram webhooks** report long runs, circuit breakers, engine failures and new signals.
- **Reproducible results.** Every result carries a deterministic `data_hash` of the exact candles used, the app/engine version, the intrabar policy, costs and the Monte Carlo seed (fixed or random, always reported). Snapshots warn when the cached history no longer matches the data they were captured with.
- **Works offline from the first launch.** A bundled, clearly labelled **synthetic demo dataset** (`DEMO:INDEX`, `DEMO:CRYPTO`) and a three-step getting-started guide ("Load sample & run") paint charts and KPIs without any data provider.
- **MCP Server.** An optional local [Model Context Protocol](https://modelcontextprotocol.io) endpoint lets any MCP-compatible client list strategies, check cached data, run backtests, compare, optimize, and run walk-forward, Monte Carlo and portfolio tests with this engine. Loopback only, typed and validated tools, no code execution; results can appear live in the open workspace and its pop-outs.
- **Native, light and self-updating.** A Tauri v2 (Rust) shell with a small memory footprint and signed in-app updates from GitHub Releases (stable or pre-release channel). The Python engine runs as a managed background sidecar that starts with the app and is always shut down with it.

## Modules

| Module | What it does |
| --- | --- |
| **Backtest** | The main flow: KPIs, candles with buy/sell markers and indicator overlays, equity vs Buy & Hold, drawdown, oscillator pane, trade log, detailed metrics, strategy-vs-benchmark table and execution log. |
| **Compare** | Run several strategies and/or assets in parallel and overlay their growth-of-100 curves (linear or log scale), with the best value in each metric column highlighted. |
| **Optimize** | 1D or 2D grid search on all CPU cores (raw or plateau heatmap, IS/OOS ranking) and walk-forward analysis with walk-forward efficiency. Click a cell to apply its parameters and open the full backtest. |
| **Portfolio** | Multi-asset backtests with weighting schemes, rebalancing rules, correlation matrix and contribution analysis. |
| **Strategy Builder** | Visual AND/OR rule editor for long/short entries and exits, JSON import/export, and Python strategy plugins from the user strategies folder. |
| **Scanner** | Current signal of up to six strategies on the last closed bar of each asset in a watchlist or quick list: sortable, filterable, with one-click Backtest, new window or Paper Trading. |
| **Paper Trading** | Local journal of simulated trades (manual or sent from Scanner / Backtest) with slippage drift, live drift vs. the backtest, paper equity curve and CSV export. No broker connection. |
| **Data & History** | SQLite cache management, an experiment journal (snapshots with tags and notes, side-by-side Δ comparison) and watchlists. |
| **Settings** | Language (EN/ES), theme (light/dark/system), accent color, density, formats, workspace layouts, updates, professional profiles, shortcuts, backup/restore, defaults, notifications and webhooks, diagnostics export, the getting-started guide and the local MCP server. |

<table>
  <tr>
    <td><img src="docs/screenshots/optimize.png" alt="Grid search heatmap" /></td>
    <td><img src="docs/screenshots/compare.png" alt="Strategy comparison" /></td>
  </tr>
  <tr>
    <td align="center"><sub>Grid-search optimization heatmap</sub></td>
    <td align="center"><sub>Multi-strategy / multi-asset comparison</sub></td>
  </tr>
  <tr>
    <td><img src="docs/screenshots/scanner.png" alt="Signal Scanner on a watchlist" /></td>
    <td><img src="docs/screenshots/paper.png" alt="Paper Trading journal with slippage and live drift" /></td>
  </tr>
  <tr>
    <td align="center"><sub>Signal Scanner: current signals on the last closed bar</sub></td>
    <td align="center"><sub>Paper Trading: simulated trades vs. the backtest</sub></td>
  </tr>
</table>

### Keyboard shortcuts

| Shortcut | Action |
| --- | --- |
| <kbd>Ctrl</kbd>+<kbd>R</kbd> | Run backtest |
| <kbd>Ctrl</kbd>+<kbd>K</kbd> | Quick ticker search & command palette |
| <kbd>Ctrl</kbd>+<kbd>E</kbd> | Export trade log to CSV |
| <kbd>Ctrl</kbd>+<kbd>S</kbd> | Save snapshot |
| <kbd>Ctrl</kbd>+<kbd>B</kbd> / <kbd>Ctrl</kbd>+<kbd>J</kbd> | Toggle parameter panel / bottom panel |
| <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>F</kbd> | Full-screen chart |
| <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>N</kbd> | New independent workspace window |
| <kbd>?</kbd> | Shortcuts (all main shortcuts can be reassigned) |
| <kbd>Ctrl</kbd>+<kbd>1</kbd> … <kbd>9</kbd> | Switch module (8 Scanner, 9 Paper Trading) |

## MCP Server

BackAxis can act as a local **MCP server** so that any client that speaks the Model Context Protocol can use the engine. It is off by default.

1. Open **Settings → MCP Server** and turn on **Local MCP server**. It takes effect immediately and only listens on `127.0.0.1`.
2. Keep the **Port** (default `8765`): while the server is enabled the app always starts on that port, so clients never need reconfiguring. If you change it, restart BackAxis; the card shows the port actually in use.
3. Copy a ready-made snippet from the card and add it to your client:
   - **HTTP URL** (app open): `http://127.0.0.1:8765/mcp` (Streamable HTTP). For command-line clients that accept an HTTP URL:

     ```bash
     <client> mcp add --transport http backaxis http://127.0.0.1:8765/mcp
     ```

     JSON configuration:

     ```json
     { "mcpServers": { "backaxis": { "type": "http", "url": "http://127.0.0.1:8765/mcp" } } }
     ```

   - **stdio** (no window, works with the app closed): the same engine executable started with `--mcp`. The card shows the exact path of the installed `backaxis-engine.exe` and your data directory:

     ```json
     { "mcpServers": { "backaxis": { "command": "C:\\Users\\<you>\\AppData\\Local\\BackAxis\\engine\\backaxis-engine.exe", "args": ["--mcp", "--data-dir", "C:\\Users\\<you>\\AppData\\Local\\com.miguelserrac.backaxis"] } } }
     ```

4. Optional: **Require access token** adds `Authorization: Bearer <token>`; the snippets include it automatically. **Live UI sync** shows runs started by a client in the main window (or the last focused workspace) and every pop-out panel.

To check the connection from a terminal (Node.js required):

```bash
npx -y @modelcontextprotocol/inspector --cli http://127.0.0.1:8765/mcp --transport http --method tools/list
```

| Tool | What it returns |
| --- | --- |
| `list_strategies` | Built-in, Builder and plugin strategies with parameter types, defaults and ranges; risk presets; timeframes. |
| `list_cached_tickers` | Series stored in the SQLite cache (symbol, timeframe, bars, date range). |
| `get_market_data_summary` | Loads a ticker (cache first, only missing candles are downloaded) and summarizes range, last price, volatility, drawdown and asset class. |
| `run_backtest` | Full KPIs, IS/OOS metrics, validation warnings and a trade summary, with costs, direction, sizing, SL/TP/trailing and presets. |
| `get_trade_log` | Paginated trades of a run, filterable by wins, losses, long or short. |
| `compare_strategies` | Ranked table of strategies / parameter sets on one asset, or one strategy across assets (max 8 runs). |
| `optimize_parameters` | Bounded grid search (max 400 combinations) ranked in-sample with out-of-sample checks and overfitting warnings. |
| `run_walk_forward` · `run_monte_carlo` · `run_portfolio_backtest` | Walk-forward efficiency (max 10 folds), Monte Carlo risk of ruin (max 2000 paths) and multi-asset portfolios (max 10 assets). |

Answers are compact JSON (no raw candle dumps). Downloads are budgeted so a client cannot flood Yahoo Finance or Binance, heavy jobs are limited to two at a time, and arguments are validated before anything runs.

## Architecture

```mermaid
flowchart LR
    subgraph Shell["Tauri v2 shell (Rust)"]
        W[Workspace & pop-out windows<br/>WebView2]
        L[Sidecar lifecycle<br/>one engine for all windows]
        D[Native dialogs<br/>CSV export]
    end
    subgraph UI["Frontend (React + Vite + TS + Tailwind)"]
        C[lightweight-charts<br/>synced panes]
        R[Recharts<br/>compare · histograms]
        S[Zustand store<br/>persisted workspace]
        I[i18n EN/ES<br/>accent theming]
    end
    subgraph Engine["Python engine sidecar (FastAPI + uvicorn)"]
        A[REST API + MCP on 127.0.0.1]
        BT[Vectorized engine<br/>pandas · numpy]
        OPT[Grid search<br/>ProcessPoolExecutor]
        DATA[Data service]
        DB[(SQLite<br/>backaxis_cache.db)]
    end
    YF[(Yahoo Finance<br/>yfinance)]
    CX[(Crypto exchanges<br/>ccxt)]

    W --> UI
    L -- spawns / stops --> Engine
    UI -- HTTP JSON --> A
    A --> BT & OPT & DATA
    DATA <--> DB
    DATA --> YF & CX
```

- **`src-tauri/`**: the Rust shell. It picks a free localhost port (or the fixed MCP port from `mcp.json` while the MCP server is enabled), launches the engine with the per-user data directory and its own PID, exposes the engine URL (`get_backend_info`) and a native "Save as…" dialog to the UI, and kills the engine on exit. The engine also watches the parent PID, so it never outlives a crashed shell.
- **Windows (`src-tauri/src/windows.rs`)**: `main` and `workspace-*` are full workspaces; `panel-*` are pop-outs of one panel. Every window talks to the same engine, so opening windows never starts another engine or another SQLite connection pool. Closing a pop-out docks it back; closing a workspace closes its pop-outs; closing the **last** workspace (or *Quit*) closes everything and stops the engine. Geometry and *always on top* are remembered per window type in `windows.json` and validated against the connected monitors before they are restored. In the UI, windows talk over a `BroadcastChannel` (full results, in-process) with Tauri events as a fallback that only carries references; a pop-out can then fetch the run from the engine's recent-runs cache (`GET /api/runs/{ref}`).
- **`backend/`**: the quantitative engine. Indicators and signals are fully vectorized. The simulator iterates over *trades* rather than bars, resolving each trade window with numpy searches, and builds the equity curve with array operations. Grid searches ship the data to every worker once (pool initializer) and evaluate combinations across all cores.
- **`frontend/`**: the workspace UI. Charts are imperatively managed (no React re-render on crosshair moves), long trade logs are virtualized with `@tanstack/react-virtual`, state lives in selector-based Zustand stores to avoid unnecessary renders, translations live in typed dictionaries (`frontend/src/i18n/en.ts`, `es.ts`; a missing Spanish key is a compile error), and accent colors are CSS variables derived at runtime (`frontend/src/lib/appearance.ts`). Animations use `motion` (Framer Motion).

### Repository layout

```
BackAxis/
├── backend/                  Python engine (sidecar)
│   ├── backaxis/
│   │   ├── data/             providers (yfinance, ccxt, CSV), SQLite cache, incremental service
│   │   ├── indicators.py     vectorized SMA/EMA/RSI/Bollinger/MACD/Donchian
│   │   ├── strategies.py     strategy registry + parameter specs
│   │   ├── engine/           vectorized fast path + event-driven simulator (orders, exits, costs, breakers)
│   │   ├── metrics.py        performance and professional metrics
│   │   ├── analytics.py      monthly matrix, breakdowns, rolling stats, IS/OOS split
│   │   ├── validation.py     walk-forward analysis and Monte Carlo (seeded)
│   │   ├── scanner.py        signal scanner on the last closed bar
│   │   ├── paper.py          paper-trading journal (drift, equity, CSV)
│   │   ├── repro.py          data_hash and reproducibility metadata
│   │   ├── fx.py             historical FX normalization for portfolios
│   │   ├── webhooks.py       optional Discord / Telegram notifications
│   │   ├── diagnostics.py    rotating logs and the sanitized diagnostics .zip
│   │   ├── sample.py         bundled synthetic demo dataset (sample_data/)
│   │   ├── portfolio.py      multi-asset portfolio backtester
│   │   ├── builder.py        JSON rule engine for the Strategy Builder
│   │   ├── user_strategies.py validated Python strategy plugins
│   │   ├── assets.py         asset-class detection and defaults
│   │   ├── optimizer.py      parallel grid search
│   │   ├── backtest.py       orchestration + JSON serialization
│   │   ├── api.py            FastAPI app (REST, /mcp, server-sent events)
│   │   ├── mcp_service.py    validated, rate-limited MCP tools over the real engine
│   │   ├── mcp_server.py     MCP transports: Streamable HTTP (/mcp) and stdio (--mcp)
│   │   └── server.py         sidecar entry point (uvicorn, parent watchdog)
│   ├── tests/                pytest suite, incl. golden reconciliation tests (test_golden.py)
│   ├── build_sidecar.py      PyInstaller build → src-tauri/engine/
│   └── smoke_sidecar.py      MCP stdio smoke test of the built sidecar
├── frontend/                 React + Vite + TypeScript + Tailwind
├── src-tauri/                Tauri v2 configuration, Rust shell, icons
├── docs/methodology.md       execution model, costs, KPIs, validation and known limitations
├── scripts/set-version.mjs   keeps every manifest on the same version
└── .github/                  CI, Windows installer release pipeline and Dependabot
```

## Download & install

1. Go to the [latest release](https://github.com/miguelserrac/BackAxis/releases/latest) and download **`BackAxis-Setup.exe`** (an `.msi` is also published).
2. Run the installer. It installs per user and needs no administrator rights. Python and other runtimes are bundled; WebView2 is installed automatically if it is missing.
3. Open **BackAxis**, type a ticker (e.g. `SPY`) and press <kbd>Ctrl</kbd>+<kbd>R</kbd>.

> The installer is not code-signed yet, so Windows SmartScreen may show a warning: click **More info → Run anyway**.

User data (cache database, saved backtests, settings) lives in `%LOCALAPPDATA%\com.miguelserrac.backaxis\`. Engine logs are written to `%LOCALAPPDATA%\com.miguelserrac.backaxis\logs\engine.log`.

## Local development

### Prerequisites

- **Node.js 20+** and npm
- **Python 3.11+**
- **Rust** (stable) via [rustup](https://rustup.rs)
- Windows: Microsoft C++ Build Tools and WebView2 (preinstalled on Windows 10/11). Linux: `libwebkit2gtk-4.1-dev libgtk-3-dev librsvg2-dev`. See the [Tauri prerequisites](https://v2.tauri.app/start/prerequisites/).

### 1. Install dependencies

```bash
git clone https://github.com/miguelserrac/BackAxis.git
```

```bash
cd BackAxis
```

```bash
npm install
```

```bash
python -m pip install -r backend/requirements-dev.txt
```

### 2. Run the desktop app in development mode

```bash
npm run dev
```

This starts Vite and the Tauri window. In development the shell launches the engine from source (`python -m backaxis` on port 8765). Set `BACKAXIS_PYTHON` to choose a specific interpreter, or `BACKAXIS_BACKEND_URL` to attach to an engine you started yourself.

**Browser-only mode** (no Rust needed): start the engine and the web UI in two terminals, then open <http://127.0.0.1:5173>.

```bash
npm run engine
```

```bash
npm run dev:web
```

### 3. Tests

```bash
npm test
```

The pytest suite checks that the engine has no look-ahead bias (future data never changes past results, and fills always happen on the bar after the signal), that commissions, slippage, stop-loss and take-profit are applied correctly, that metrics match their reference formulas, that the incremental SQLite cache only downloads missing segments, the ccxt pagination and fallback, and the API contract.

### 4. Build the Windows installer locally

```bash
npm run build:engine
```

```bash
npm run build
```

The installers are written to `src-tauri/target/release/bundle/nsis/` and `src-tauri/target/release/bundle/msi/`.

## Releasing

Pushing a tag that starts with `v` triggers [`build-windows.yml`](.github/workflows/build-windows.yml). It runs the test suite on Windows, compiles the Python sidecar with PyInstaller, builds the Tauri app, and publishes **`BackAxis-Setup.exe`** (plus the `.msi` and `SHA256SUMS.txt`) to GitHub Releases.

```bash
node scripts/set-version.mjs 0.1.0
```

```bash
git commit -am "Release v0.1.0"
```

```bash
git tag v0.1.0
```

```bash
git push origin main --tags
```

The workflow also syncs the version from the tag, so tagging alone is enough. Pre-release tags such as `v0.2.0-beta.1` publish only the NSIS installer, because MSI requires a purely numeric version.

## Auto-updates & release signing

BackAxis checks `https://github.com/miguelserrac/BackAxis/releases/latest/download/latest.json` (stable channel) and a rolling `updater-channel/prerelease.json` (pre-release channel). Updates are verified with an Ed25519 signature before installation.

1. Generate the signing key pair once (keep the private key and its password safe):

```bash
npx tauri signer generate -w ~/.tauri/backaxis.key
```

2. Paste the **public** key it prints into `src-tauri/tauri.conf.json` → `plugins.updater.pubkey` and commit it.
3. In GitHub, open *Settings → Secrets and variables → Actions → New repository secret* and add:
   - `TAURI_SIGNING_PRIVATE_KEY`: the full contents of `~/.tauri/backaxis.key`
   - `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`: the password you chose

From then on every `v*` tag publishes a signed installer, its `.sig` and `latest.json`. Without the secrets the workflow still builds and publishes the installer, just without update metadata.

## Methodology notes

- **Execution timing:** the strategy reads bar *t* (close), and the order fills at bar *t+1* (open). A signal on the final bar is never executed. An open position at the end of the data is closed at the last close and labelled *End of data*.
- **Costs:** buys fill at `price × (1 + half spread + slippage)`, sells at `price × (1 − half spread − slippage)`. Limit fills pay the maker rate, everything else the taker rate (with an optional minimum per fill). Borrow and funding accrue per bar on open notional.
- **Engines:** the classic long-only model runs on a vectorized fast path; any advanced option switches to the event-driven simulator. Both are tested to produce identical results on the shared feature set.
- **Stops:** levels are measured from the raw entry price and checked against each bar's low/high, starting on the entry bar. A gap through a level fills at the open. Trailing and break-even levels are updated at each close and only apply from the next bar.
- **Stop and target in the same bar:** the order is an explicit assumption (`intrabar_policy`): *conservative* (default, stop first), *optimistic* (target first) or *lower timeframe* (the bars of a lower timeframe decide; where they are missing the conservative assumption applies and is logged). The policy and the number of ambiguous bars are reported with every result, in the execution log, the tearsheet and the exported summary.
- **Price adjustment:** for Yahoo Finance equities, indices and futures, *Total Return* candles are adjusted for splits and dividends and *Price Return* candles for splits only. Both are cached under separate keys (`AAPL`, `AAPL#PR`). Results on individual stocks and current index members carry a survivorship-bias note.
- **Portfolio currencies:** components quoted in another currency are converted to the base currency with historical FX (direct, inverse or cross through USD) aligned with a strict as-of join (no look-ahead, no back-fill). An asset whose FX series is missing or too short is reported by name instead of being mixed silently.
- **Data integrity:** every series can be inspected for **structural errors** (duplicate or out-of-order timestamps, missing values, non-positive prices, OHLC inconsistencies), the only findings counted as issues, and for **informational** findings: **extreme moves** (valid bars far outside the recent volatility, robust z-score ≥ 12σ by default, usually genuine market moves) and calendar gaps (24/7 calendar for crypto, sessions for other markets). Timestamps are stored in UTC; session filters can follow the exchange clock (daylight saving included).
- **Resilience:** downloads retry rate limits and timeouts with exponential backoff and jitter; crypto pairs fall back to configurable backup exchanges. Without a connection, cached series are served with a *Local data (offline)* notice.
- **Walk-forward:** each fold optimizes on its training window only; the chosen parameters run on the following unseen window, and only those out-of-sample segments are stitched into the reported curve.
- **Benchmark:** Buy & Hold is the same asset held from the first close to the last close over the same period. Alpha is the strategy's total return minus the benchmark's total return.
- **Annualization:** by default trading days per year come from the asset class (252 equities/indices, 260 forex, 365 crypto) multiplied by the observed bars per day; an "observed" mode uses the raw bar frequency. Risk-free rate is zero.
- **Long jobs:** optimization, walk-forward, Monte Carlo and watchlist refreshes report real progress and can be cancelled; worker processes are terminated on cancel.
- **Desktop robustness:** SQLite runs in WAL mode with serialized writes and a busy timeout; a consistent backup is taken before any schema migration (last three kept). The shell supervises the engine (crash and hang detection, limited automatic restarts, manual *Restart engine*), keeps rotating logs in the app log folder and can export a sanitized diagnostics `.zip` from Settings.
- **Data limits:** Yahoo Finance serves 15-minute bars for the last 60 days and hourly bars for the last 730 days. 4-hour equity bars are resampled from hourly data.

The complete, formula-level description is in [docs/methodology.md](docs/methodology.md).

Backtests are simulations on historical data and do not guarantee future results. BackAxis is a research tool, not investment advice.

## Project

- [CHANGELOG.md](CHANGELOG.md): notable changes, in *Keep a Changelog* format.
- [SECURITY.md](SECURITY.md): security scope of the local engine and how to report a vulnerability.
- [CITATION.cff](CITATION.cff): how to cite BackAxis.

## License

[MIT](LICENSE) © 2026 Miguel Serra Cortés · [@miguelserrac](https://github.com/miguelserrac)
