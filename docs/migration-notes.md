# Migration notes: Python engine to Rust

Reference: commit `8e0c2d5` (0.7.1), Python 3.13.18. Commit `ea2002e` is the last one with the Python
engine (`backend/`), its pinned dependencies and the scripts that recorded the fixtures
(`tests/reference/`); the paths of this file refer to it.
The Python code is the specification. This file lists what the migration found in it: every item
was reproduced by running the Python engine. The first Rust version reproduced them too; those marked
**Fixed** were corrected afterwards, before 0.8.0. The same corrections were applied to a copy of the
Python engine (`tests/fixtures/python-fixes.patch`), which recorded the affected fixtures again, so the
two implementations still check each other.

## Defects found in the Python engine

### D1. ATR slippage reads the range of the execution bar

`engine/events.py`, `fill_price`: with `slippage_mode="atr"` the slippage of a fill at the open of
bar `i` uses `atr[i]`, which includes the high, low and close of bar `i`. The module documentation
says that indicator inputs are read at the signal bar.

Reproduced: raising only the *high* of the execution bar by 10 % moves the fill at that bar's open
from 97.359 to 97.430. It affects costs, not signals.
**Fixed**: the slippage reads the ATR of the previous bar.

### D2. The two Python engines report different MAE / MFE

`engine/fast.py` and `engine/events.py` agree on trades, bars, prices, fees and P&L, but not on the
excursions. Over 1,940 trades simulated by both:

| Exit | Field | `fast.py` | `events.py` |
| --- | --- | --- | --- |
| Signal | MAE and MFE | includes the high/low of the exit bar, although the trade left at its open | excludes the exit bar |
| Stop-Loss | MFE | capped at the entry price (always 0) | keeps the best price reached |
| Take-Profit | MAE | capped at the entry price (always 0) | keeps the worst price reached |
| Take-Profit | MFE | capped at the target | the high of the exit bar, above the target |

**Fixed**: one definition for both. The excursions cover the prices reached while the trade was open. A
bar where it leaves at the open (signal, time stop, gap) only counts with that price; in a bar where a
stop or a target closes it, the range counts up to those levels. The exit price is always included.

### D3. A missing open breaks the vectorized engine

If the open of an execution bar is NaN, `fast.py` buys at NaN: every later trade has a NaN P&L and
the equity curve stays flat at its last valid value. `events.py` skips that entry and goes on.
Reproduced with three trades and a NaN open on the first: `fast` reports 3 trades with NaN P&L and
a final equity of 10,000.00; `events`, 2 trades and 10,288.20. The data providers and the CSV
importer drop incomplete rows, so users should not meet it. A *sale* at a missing open broke both
engines in the same way.
**Fixed**: a purchase without a price is dropped and a sale waits for the next open that has one.

### D4. Position size above 100 % depends on the engine

`fast.py` clips `position_size` to 100 %; `events.py` applies `max_leverage` only. They agree with
the default leverage of 1; with `max_leverage=2` the event engine is the one that runs, so users see
no difference. Listed for completeness; nothing to fix.

### D5. Stale last candle in price-return series

`data/service.py`, `get_candles`: the download of the missing tail starts at the last stored candle,
because it may have been saved while still forming. The lookup uses `last_ts(symbol, …)` instead of
the cache key, so for `price_return` series (`AAPL#PR`) it finds nothing (or the total-return
series) and starts at the end of the covered range. The candle that was forming is never refreshed.

Reproduced: a candle saved with a provisional close of 1.0 keeps it forever in `price_return`, and
is corrected (88.166) in `total_return`. Daily Yahoo requests are rounded to whole days, which hides
the defect; weekly and intraday price-return series are affected.
**Fixed**: the lookup uses the cache key. A wrong candle stored by an earlier release stays until the
series is refreshed in the Data view.

### D6. The scanner ignores the strategy's benchmark

`scanner.py` gives strategies that need a benchmark (Dual momentum) the default benchmark of the
asset, not the `benchmark` parameter that the backtester uses, and without the price adjustment.
Reproduced: scanning AAPL with `benchmark=QQQ` downloads SPY. The documentation says that the
scanner evaluates the strategy exactly as the backtester.
**Fixed**: same benchmark and price adjustment as the backtester.

### D7. Restoring a backup changes the date of the snapshots

`Store.import_backup` ignores the exported `created_at`, so restored snapshots are dated at the
moment of the restore. Reproduced.
**Fixed**: they keep their date.

### D8. Walk-forward never works with Dual momentum

`validation.py` slices the candles of each fold but keeps the benchmark series of the whole period.
Dual momentum compares both, pandas refuses to compare series of different length ("Can only
compare identically-labeled Series objects") and every combination is marked invalid. The analysis
always ends in "Walk-forward produced no out-of-sample segments". Reproduced; the grid search of the
same strategy works.
**Fixed**: the benchmark is cut together with the candles.

### D9. A range that starts before the pair was listed has no data

Coinbase, OKX, KuCoin and Bitstamp answer a page without candles when it is older than the listing,
and Kraken only keeps the last 720. `fetch_ccxt` stops at the first empty page and reports success,
so SOL/USD from 2016 to 2021 gives "No data" and no backup exchange is tried. The range is also
recorded as covered, so asking again does not download it. Reproduced with the recorded responses
(`*_before_listing`, `kraken_1d`). Binance and Bybit start at the first candle and are not affected.
**Fixed**: the next exchange is tried when the answer is empty, and a range is only recorded as covered
when the series has candles; ranges left empty by earlier releases are asked again. An exchange that
answers with part of the range (Kraken) is still accepted as it is.

### D10. Bitstamp weekly candles last three days

ccxt 4.5.99 maps the weekly timeframe of Bitstamp to 259,200 s (3 days) because the exchange has no
weekly bars. BackAxis stores them as weekly.
**Fixed**: Bitstamp refuses the timeframe, so a backup exchange serves it. Weekly series stored from
Bitstamp by earlier releases are deleted and downloaded again when they are used.

### D11. CSV rows with a trailing comma shift the columns

If every row ends with a comma and the header does not, pandas takes the first column as an index:
the opens are read as dates, and the file is imported as candles of 1970 without any error.
**Fixed**: empty cells at the end of the rows are ignored.

### D12. CSV dates written as `20240102` are read as Unix times

A numeric date column is always a number of seconds or milliseconds, so compact dates become
candles of August 1970 without any error.
**Fixed**: a column of eight-digit numbers that start with 19 or 20 holds dates.

### D13. Two downloads of the same adjusted series have different hashes

Yahoo answers each request with slightly different adjusted closes (relative noise of up to 2.2e-6 in
long series).
Three downloads of `SPY` with total return by the Python engine gave three `data_hash` values, and so
did three by the Rust engine; with price return the six were identical. A snapshot is therefore marked
as "data updated" after its candles are downloaded again, although nothing changed.
**Fixed** for new snapshots: `data_hash` is the same, and `reproducibility.data` has a second
fingerprint, `tolerant`, that ignores this noise (see 4.4 in `docs/methodology.md`). The noise scales
whole bars, so the proportions inside each bar are hashed exactly and the level of the closes is
compared with a margin. Snapshots of earlier versions only have the exact hash and can still be marked.
The Python engine has no equivalent: the comparison with the fixtures only requires the new field.

### D14. Walk-forward efficiency of losing parameters

`validation.py` divides the mean out-of-sample growth by the mean in-sample growth whatever their sign:
−6 % over −2 % is shown as 300 %, an excellent result.
**Fixed**: there is no efficiency when the in-sample mean is zero or negative (`wfe_pct` is null and the
interface shows a dash).

## Documentation that disagrees with the code

* The README lists 10 MCP tools; the code has 11 (`run_signal_scanner` is missing from the table).

## Decisions of the migration

* Dependencies are pinned exactly in `backend/requirements*.txt`, with every transitive package in
  `backend/requirements.lock`. numpy 2.5.5 needs Python 3.12 or later, so CI runs on 3.13 only.
* The reference fixtures are described in `tests/fixtures/README.md`.
* `portfolio` loads its assets in parallel, so the order of its log lines varies between runs in
  Python; the fixtures store them sorted.
* Validation errors of the Strategy Builder keep the message and the path of the field, without the
  trailer that pydantic adds (`[type=..., input_value=..., input_type=...]` and a link to its site).
* JSON has no NaN. Where a Python result holds one (a breakdown over a trade with a missing price,
  the correlation of a constant series) its API failed with an internal error; Rust answers `null`.
* A parallel grid search reports `N threads` as its mode instead of `N processes`.
* The demo series are the same bundled CSV files. The script that generated them once with numpy
  (`sample.generate`) is not ported: the application never runs it.
* `yfinance` and `ccxt` are replaced by direct HTTP requests to the same addresses with the same
  parameters. `tests/reference/record_providers.py` records real answers together with the candles
  that those libraries obtain from them. Binance is recorded from its public mirror
  (`data-api.binance.vision`) and Bybit is built by hand: both block the region of the build machine.
* The exchanges offered in the settings are supported: Binance, Kraken, Coinbase, OKX, KuCoin, Bybit
  and Bitstamp. The field for backup exchanges is free text and ccxt accepted a hundred others;
  those names now give "Unknown exchange". Perpetuals (`BTC/USDT:USDT`) work in Binance, Bybit and
  OKX.
* An unknown pair is detected from the answer of the exchange instead of downloading its whole
  market list first. The message to the user is the same.

### HTTP API

* `tests/reference/record_api.py` records 171 requests answered by the Python application; the test
  `recorded_session` repeats them against the Rust server over a real connection and compares status,
  headers and body.
* The generated documentation (`/docs`, `/openapi.json`) is gone: it was a by-product of FastAPI and
  nothing used it.
* `python` in `/api/health` is always null. In the diagnostics, `python` describes the interpreter
  that runs the plugins (null without plugins) and `packages` no longer exists.
* The detail of a JSON syntax error is worded like Python's where there is an equivalent; the
  position can differ by a few characters.
* A webhook that cannot reach its server reports "network error" instead of the text of the Python
  exception.

### Python plugins

* They run in a helper process with the Python installed by the user. The helper only computes
  signals; candles and parameters travel through its standard input. Nothing it prints can break the
  protocol: it goes to the log.
* Each answer has a limit of 120 seconds. Cancelling a job kills the helper at once, and a helper
  without work ends after a minute.
* `/api/user-strategies` has a new field, `python_missing`: what to install, or null.
* `BACKAXIS_PYTHON` chooses the interpreter. Otherwise the usual commands are tried and the first one
  with pandas and numpy is used.

### MCP

- `crates/backaxis-server/src/mcp/tools.json` holds the schemas that the Python server published. Clients receive them
  unchanged and the arguments are validated with models built from the same file.
- The official SDK (`rmcp`) handles the protocol. A small gate in front of it answers what the two SDKs answer
  differently (status codes, foreign hosts and origins, clients that only accept JSON), as Python did.
- Checks that the schemas already make impossible to fail (ranking metric, trade filter, page size, number of folds...)
  are not repeated in the service. Clients never saw those messages.
- Requests above 4 MiB are refused with the default limit of the SDK. Python had none.
- The console executable no longer has `--parent-pid`, which belonged to the supervision of the sidecar.

### Numbers on every system

* The tests also pass when they are compiled for Windows (`x86_64-pc-windows-gnu`) and run under Wine,
  the plugins with the Python for Windows of python.org and numpy 2.1.3 (Wine lacks a function that
  numpy 2.5 needs).
* Skewness and kurtosis compute their powers with one rounding (`num::pow3`, `num::pow4`). The `powf` of
  each system differs in the last digit, which is all that is left when the sum should be zero.

### Desktop application

* The shell reserves the port before it opens the windows and opens the database in the background, so
  the interface can send requests from the first moment. They wait until the engine is ready.
* The watchdog and the automatic restarts are gone with the process they supervised. An engine that
  cannot start (for example, a database that does not open) is reported as before, with the action
  "Restart engine".
* The release profile no longer aborts on panic: a panic inside one job or request must not close the
  application. Panics are written to `backend.log`.
* The console executable is installed as `engine/backaxis-engine.exe`, the path of the Python engine,
  so MCP clients configured over stdio need no change.
* The installer deletes `engine/_internal`, the libraries of the Python engine, because an update
  installs over the previous version.
* The previous releases kept every candle, setting and snapshot in the same folder and database that
  this version opens; the schema version is still 4.
* Installing this version over the published 0.7.1 (under Wine) removes the Python files, keeps the
  database unchanged and registers the new version.

## Before and after

Linux, 4 cores, release builds, `scripts/measure-engine.mjs`; the installer sizes are for Windows.

| | 0.7.1 (Python) | 0.8.0 (Rust) |
| --- | --- | --- |
| Installer (`BackAxis-Setup.exe`) | 47.5 MB | 12.6 MB |
| Installed files | 119 MB | 36 MB |
| Engine start-up | 1.4 s | 0.01 s |
| Idle memory of the engine | 138 MB | 10 MB |
| Grid search of 441 combinations | 2.2 s | 0.08 s |

The 0.8.0 installer of the table was built by the release workflow.
