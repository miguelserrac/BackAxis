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

---

![BackAxis backtest workspace](docs/screenshots/backtest.png)

## Highlights

- **Zero CSV workflow.** Type a ticker and run. Stocks, ETFs, indices and forex come from **Yahoo Finance** (`AAPL`, `SPY`, `^GSPC`, `EURUSD=X`); crypto pairs come from **Binance via ccxt** (`BTC/USDT`, `ETH/USDT`), with automatic fallback to other major exchanges.
- **Smart local cache.** Every download is stored in `backaxis_cache.db` (SQLite). Later runs load instantly from disk, and only the candles that are missing get downloaded.
- **Realistic execution.** Signals computed on the close of bar *t* are filled at the **open of bar *t+1*** (no look-ahead bias). Commissions and slippage are configurable, and stop-loss / take-profit levels are resolved intrabar, gap-aware and conservative.
- **Five ready-to-use strategies:** SMA/EMA crossover, RSI mean reversion, Bollinger Bands (reversion or breakout), MACD signal crossover and Donchian channel breakout.
- **Institutional metrics:** total return, CAGR, Buy & Hold benchmark, alpha vs B&H, beta, max drawdown, volatility, Sharpe, Sortino, Calmar, win rate, profit factor, expectancy, exposure, trade count and average duration.
- **Editorial workspace:** a compact ribbon, collapsible parameter panel, a flat metrics band, synchronized candlestick / oscillator / equity / drawdown panes, a virtualized trade log, a console and keyboard shortcuts. Monochrome by default, with light and dark themes.
- **Personalization:** switch the whole interface between **English** and **Spanish (Castilian)** at runtime (engine messages included), and pick an **accent color** (graphite, slate blue, emerald, indigo, bronze, burgundy or any custom color). Both choices apply instantly and persist.
- **Fluid motion:** staggered result choreography, count-up KPIs, shared sliding indicators on navigation, tabs and selectors, and spring-based panels, all GPU-friendly (`transform`/`opacity`) and respecting the OS "reduce motion" setting.
- **Strategy lab:** compare up to 12 strategies or assets side by side, and run multi-core **grid-search optimization** with an interactive Sharpe/return **heatmap**.
- **Native and light.** A Tauri v2 (Rust) shell with a small memory footprint. The Python engine runs as a managed background sidecar that starts with the app and is always shut down with it.

## Modules

| Module | What it does |
| --- | --- |
| **Backtest** | The main flow: KPIs, candles with buy/sell markers and indicator overlays, equity vs Buy & Hold, drawdown, oscillator pane, trade log, detailed metrics, strategy-vs-benchmark table and execution log. |
| **Compare** | Run several strategies and/or assets in parallel and overlay their growth-of-100 curves (linear or log scale), with the best value in each metric column highlighted. |
| **Optimize** | 1D or 2D parameter grid search on all CPU cores. The heatmap supports Sharpe, return, CAGR, alpha, Sortino, Calmar, drawdown, win rate and more. Click a cell to apply its parameters and open the full backtest. |
| **Data & History** | Inspect the SQLite cache (series, ranges, candle counts, size), refresh or delete series, and reopen saved backtests. |
| **Settings** | Language (EN/ES), theme, accent color; default capital, commission, slippage, position size and crypto exchange; cache maintenance. |

<table>
  <tr>
    <td><img src="docs/screenshots/optimize.png" alt="Grid search heatmap" /></td>
    <td><img src="docs/screenshots/compare.png" alt="Strategy comparison" /></td>
  </tr>
  <tr>
    <td align="center"><sub>Grid-search optimization heatmap</sub></td>
    <td align="center"><sub>Multi-strategy / multi-asset comparison</sub></td>
  </tr>
</table>

### Keyboard shortcuts

| Shortcut | Action |
| --- | --- |
| <kbd>Ctrl</kbd>+<kbd>R</kbd> | Run backtest |
| <kbd>Ctrl</kbd>+<kbd>K</kbd> | Quick ticker search & command palette |
| <kbd>Ctrl</kbd>+<kbd>E</kbd> | Export trade log to CSV |
| <kbd>Ctrl</kbd>+<kbd>S</kbd> | Save backtest |
| <kbd>Ctrl</kbd>+<kbd>B</kbd> / <kbd>Ctrl</kbd>+<kbd>J</kbd> | Toggle parameter panel / bottom panel |
| <kbd>Ctrl</kbd>+<kbd>1</kbd> … <kbd>5</kbd> | Switch module |

## Architecture

```mermaid
flowchart LR
    subgraph Shell["Tauri v2 shell (Rust)"]
        W[Native window<br/>WebView2]
        L[Sidecar lifecycle<br/>free port · data dir · kill on exit]
        D[Native dialogs<br/>CSV export]
    end
    subgraph UI["Frontend (React + Vite + TS + Tailwind)"]
        C[lightweight-charts<br/>synced panes]
        R[Recharts<br/>compare · histograms]
        S[Zustand store<br/>persisted workspace]
        I[i18n EN/ES<br/>accent theming]
    end
    subgraph Engine["Python engine sidecar (FastAPI + uvicorn)"]
        A[REST API on 127.0.0.1]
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

- **`src-tauri/`**: the Rust shell. It picks a free localhost port, launches the engine with the per-user data directory and its own PID, exposes the engine URL and a native "Save as…" dialog to the UI, and kills the engine on exit. The engine also watches the parent PID, so it never outlives a crashed shell.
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
│   │   ├── engine.py         execution simulator (costs, stops, next-bar fills)
│   │   ├── metrics.py        performance metrics
│   │   ├── optimizer.py      parallel grid search
│   │   ├── backtest.py       orchestration + JSON serialization
│   │   ├── api.py            FastAPI app
│   │   └── server.py         sidecar entry point (uvicorn, parent watchdog)
│   ├── tests/                pytest suite (look-ahead bias, costs, stops, metrics, cache, API)
│   └── build_sidecar.py      PyInstaller build → src-tauri/engine/
├── frontend/                 React + Vite + TypeScript + Tailwind
├── src-tauri/                Tauri v2 configuration, Rust shell, icons
├── scripts/set-version.mjs   keeps every manifest on the same version
└── .github/workflows/        CI + Windows installer release pipeline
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

## Methodology notes

- **Execution timing:** the strategy reads bar *t* (close), and the order fills at bar *t+1* (open). A signal on the final bar is never executed. An open position at the end of the data is closed at the last close and labelled *End of data*.
- **Costs:** buys fill at `open × (1 + slippage)`, sells at `price × (1 − slippage)`. Commission is charged on both sides as a percentage of traded notional.
- **Stops:** levels are measured from the raw entry price and checked against each bar's low/high, starting on the entry bar. A gap through a level fills at the open. If one bar touches both levels, the stop-loss is assumed to have been hit first.
- **Benchmark:** Buy & Hold is the same asset held from the first close to the last close over the same period. Alpha is the strategy's total return minus the benchmark's total return.
- **Annualization:** Sharpe, Sortino and volatility use the observed number of bars per year (≈252 for equities, 365 for crypto daily bars, and so on), with a zero risk-free rate.
- **Data limits:** Yahoo Finance serves 15-minute bars for the last 60 days and hourly bars for the last 730 days. 4-hour equity bars are resampled from hourly data.

Backtests are simulations on historical data and do not guarantee future results. BackAxis is a research tool, not investment advice.

## License

[MIT](LICENSE) © 2026 Miguel Serra Cortés · [@miguelserrac](https://github.com/miguelserrac)
