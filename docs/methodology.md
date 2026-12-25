# BackAxis methodology

This document describes, at formula level, how BackAxis turns candles and a
strategy into trades, equity and metrics. It is the reference for the golden
reconciliation tests in `crates/backaxis-engine/tests/execution.rs`: any change to these
rules is a change of the execution model and must update both.

BackAxis is an analytical and educational tool. Nothing here is financial
advice; backtests are simulations on historical data and do not guarantee
future results.

---

## 1. Data

### 1.1 Sources and storage

| Source | Symbols | Notes |
| --- | --- | --- |
| Yahoo Finance | stocks, ETFs, indices, forex, futures (`AAPL`, `SPY`, `^GSPC`, `EURUSD=X`, `GC=F`) | 15-minute bars for the last 60 days, hourly bars for the last 730 days; 4-hour bars are resampled from hourly data |
| Crypto exchanges | crypto pairs (`BTC/USDT`) | preferred exchange plus configurable backups (default: Kraken, Coinbase, OKX, KuCoin, Bybit) |
| CSV import | `CSV:<name>` | any file with a date column and OHLC(V) columns |
| Bundled demo dataset | `DEMO:INDEX`, `DEMO:CRYPTO` | **synthetic** daily series generated from a fixed seed (`crates/backaxis-engine/src/sample.rs`); not quotes of any real asset |

Every candle is stored in SQLite (`backaxis_cache.db`) with a **UTC** Unix
timestamp. Daily and weekly Yahoo bars keep the exchange calendar date at
00:00 UTC. Each `(symbol, timeframe)` keeps the date range already requested,
so later runs only download the missing head or tail (the last stored candle is
always refreshed because it may have been incomplete).

### 1.2 Price adjustment

For Yahoo equities, indices and futures two modes exist and are cached under
separate keys (`AAPL` and `AAPL#PR`):

* **Total Return** (default): adjusted for splits and dividends.
* **Price Return**: adjusted for splits only; dividends are not reinvested.

Crypto, forex and CSV series have a single mode.

### 1.3 Integrity inspection

`crates/backaxis-engine/src/quality.rs` classifies findings in two groups.

**Structural errors** (real defects, counted as issues; any of them makes the
severity `error`):

* duplicate timestamps, out-of-order timestamps,
* missing values (NaN / null) in open, high, low or close,
* non-positive prices or negative volume,
* OHLC inconsistencies: `high < low`, open or close outside `[low, high]`.

**Informational findings** (never counted as issues; severity at most `info`):

* **Extreme moves**: structurally valid bars whose log return deviates from the
  recent median by more than `k` robust standard deviations, where the scale is
  `1.4826 × MAD` of the previous 50 returns (causal: a bar never contributes to
  its own scale), `k = 12` by default and configurable, with an absolute floor
  of 0.2 % so pegged series stay quiet. They usually reflect genuine market
  volatility (crashes, news, crypto), not a provider fault.
* **Calendar gaps**: steps between bars larger than the calendar allows. Crypto
  is treated as a 24/7 market (gap > 1.5 bars); other markets tolerate weekends
  and holidays (up to 5 calendar days for daily bars, 4 for intraday, 15 for weekly).

The interface shows the warning state only for structural errors, failed
downloads and offline data; extreme moves are listed for context.

### 1.4 Time zones

Timestamps are stored and processed in UTC. Weekday and hour filters can use
the exchange clock instead (`session_timezone = "exchange"`): the bar time is
converted with the IANA zone of the exchange (`America/New_York`,
`Europe/Madrid`…), so daylight-saving changes are handled.

### 1.5 Provider resilience and offline mode

Downloads retry rate limits (HTTP 429), timeouts and temporary 5xx errors with
full-jitter exponential backoff: the delay before attempt `n` is uniform in
`[0, min(cap, base × 2ⁿ)]` (`base = 0.8 s`, `cap = 8 s`, 4 attempts).
Permanent errors (unknown symbol, regional restriction) are not retried; for
crypto the next backup exchange is tried. Connectivity failures mark the
process offline for 45 s: cached series are then served immediately with a
*Local data (offline)* notice.

---

## 2. Execution model

### 2.1 Timing (no look-ahead)

A strategy reads bar `t` up to its **close**. Orders generated at that close
are filled at the **open of bar `t + 1`**. A signal on the last bar is never
executed. An open position at the end of the data is closed at the last close
and labelled *End of data*. Indicators used for sizing and filters are read at
the signal bar.

### 2.2 Fills, costs and slippage

For a fill at raw price `P` (the open of `t + 1`, or a stop/target level):

```
buy fill  = P × (1 + spread/2 + slippage)
sell fill = P × (1 − spread/2 − slippage)
fee       = max(min_commission, notional × rate)
```

`rate` is the maker rate for limit fills and the taker rate otherwise.
Slippage is a fixed fraction or `k × ATR / P` in ATR mode, with the ATR of the bar
before the fill. Borrow (shorts) and
funding accrue per bar on open notional: `qty × close × annual_rate × Δt`,
with `Δt` in years.

With percent sizing the whole budget `B = equity × size` buys
`qty = B / (fill × (1 + rate))`, so the position plus its entry fee costs
exactly `B`.

### 2.3 Stops and targets

Stop-loss and take-profit levels are measured from the raw entry price and
checked against each bar's range from the entry bar onward:

* a bar that **opens beyond** a level (gap) fills at the **open**, not at the
  level (a gap through a 95 stop at 90 fills at 90),
* otherwise a touched level fills at the level.

Trailing and break-even levels are recomputed at each close and apply from the
next bar.

**MAE and MFE** are the worst and the best raw price reached while the trade was
open, relative to the raw entry price. A bar where the trade leaves at the open
(signal, time stop or gap) only counts with that price; in a bar where a stop or
a target closes it, the range counts up to those levels.

### 2.4 Stop and target in the same bar (`intrabar_policy`)

OHLC data cannot tell which level was touched first when both lie inside
`[low, high]` and neither was gapped through. The order is an explicit,
reported assumption:

| Policy | Rule |
| --- | --- |
| `conservative` (default) | stop first (unfavourable case) |
| `optimistic` | target first (favourable case); a scale-out at TP1 can still be followed by the stop for the remainder |
| `sub_timeframe` | bars of the next lower timeframe (`1wk→1d`, `1d→1h`, `4h→1h`, `1h→15m`, cached or downloaded) inside the bar decide; when they are missing or a sub-bar still spans both levels, the conservative rule applies and the bar is counted as *unresolved* |

The policy and the number of ambiguous bars (resolved / unresolved) are
reported in the result, the execution log, the tearsheet and the exported
metrics.

### 2.5 Engines

The classic long-only model runs on a vectorized fast path; any advanced option
(short selling, limit/stop orders, trailing stops, scale-out, filters, circuit
breakers, alternative sizing, financing, minimum fees) switches to the
bar-by-bar event simulator. Both produce identical results on the shared
feature set; the golden tests check this to the cent.

---

## 3. Metrics

Let `E₀ … E_N` be the equity at each bar close, `rᵢ = Eᵢ / Eᵢ₋₁ − 1` the bar
returns, `ppy` the bars per year, and `pnlⱼ` the net P&L of trade `j`.

| Metric | Formula |
| --- | --- |
| Total return | `E_N / E₀ − 1` |
| CAGR | `(E_N / E₀)^(1 / years) − 1`, `years` from the first to the last timestamp (365.25-day years) |
| Max drawdown | `min_t (E_t / max_{s≤t} E_s − 1)` |
| Volatility | `std(r, ddof = 1) × √ppy` |
| Sharpe | `mean(r) / std(r, ddof = 1) × √ppy` (risk-free rate 0) |
| Sortino | `mean(r) / √(mean(min(r, 0)²)) × √ppy` |
| Calmar | `CAGR / |max drawdown|` |
| Win rate | `#{pnl > 0} / #trades` |
| Profit factor | `Σ pnl⁺ / Σ |pnl⁻|` (undefined without losing trades) |
| Expectancy | `mean(pnl)` |
| Alpha (vs. benchmark) | strategy total return − benchmark total return |

### Annualization

By default `ppy = trading days × observed bars per day`, with trading days set
by the asset class: **252** for equities and indices, **260** for forex and
**365** for crypto (24/7). The *observed* mode uses the raw bar frequency
`(N − 1) / years`. Weekly or sparser data always uses the observed frequency.

---

## 4. Validation

### 4.1 In-sample / out-of-sample

An optional split (by ratio or date) reports metrics for both segments; the
optimizer ranks on in-sample data only.

### 4.2 Walk-forward analysis

The data is cut into `k` folds. Each fold optimizes on its training window only
(rolling or anchored); the chosen parameters run on the following unseen test
window, with indicators warmed up on past data only. Only the out-of-sample
segments are stitched into the reported curve. Walk-forward efficiency =
mean annualized OOS return / mean annualized IS return; it is not reported when
the IS mean is zero or negative, because the ratio would mean nothing.

### 4.3 Monte Carlo

Three resampling methods: bootstrap of per-trade returns on equity at entry,
permutation of trades, or a block bootstrap of bar returns (block length 5).
Each path compounds from the initial capital; percentiles (5/25/50/75/95),
probability of loss and of a drawdown beyond the ruin threshold are reported.

**Seed.** With a fixed seed (default 42, editable, or a new random one from the
UI) the paths are reproduced exactly for the same data. Without a fixed seed a
seed is drawn, used and returned, so any run can be repeated.

### 4.4 Reproducibility

Every result carries a `reproducibility` block: the app version, the engine
used, the intrabar policy, the costs, the seed (Monte Carlo) and a `data`
fingerprint:

```
data_hash = SHA-256( "SYMBOL|timeframe|adjustment|"
                     ‖ UTC timestamps (int64, little endian)
                     ‖ OHLCV (float64 rounded to 8 decimals, little endian) )
```

truncated to 24 hex characters, plus the bar count and range.

Yahoo recomputes the dividend adjustment for each request, so two downloads of
the same Total Return series differ by a tiny factor per bar (up to 2.2 × 10⁻⁶
measured) and have different hashes. The `tolerant` fingerprint ignores it:

```
shape = SHA-256( header ‖ timestamps ‖ per bar: ln(O/C), ln(H/C), ln(L/C) in steps of 10⁻⁶, volume )
level = mean ln(close) of up to 32 consecutive blocks of bars, equal within 10⁻⁵
```

A revision of a single price or a new dividend is still detected. Snapshots
store both; the journal flags a snapshot when the cached candles in its range
match neither (*Data updated since this capture*). Snapshots saved before 0.8.0
only have the exact hash.

### 4.5 Deflated Sharpe ratio (DSR)

The best of many combinations looks good even when none of them has any skill. The
deflated Sharpe ratio (Bailey and López de Prado, 2014) is the probability that the
true Sharpe ratio of the best combination of a grid is above the best one expected
from luck. With the Sharpe ratio per bar (`SR`, not annualized):

```
PSR(SR*) = Φ( (SR − SR*)·√(T−1) / √(1 − g3·SR + ((g4−1)/4)·SR²) )
SR0      = √V · [ (1−γ)·Φ⁻¹(1 − 1/N) + γ·Φ⁻¹(1 − 1/(N·e)) ]
DSR      = PSR(SR0)
MinTRL   = 1 + (1 − g3·SR + ((g4−1)/4)·SR²) · (Φ⁻¹(0.95) / (SR − SR0))²
```

* `T` is the number of bar returns, `g3` their skewness and `g4` their kurtosis (3 for
  a normal distribution, that is, the excess kurtosis of the metrics plus 3).
* `N` is the number of combinations tried with a defined Sharpe ratio (one that never
  trades has none), `V` the sample variance of their Sharpe ratios, and
  `γ = 0.5772156649`. Both count this search and the earlier trials (see below).
* The best combination is the one with the highest value of the chosen objective.
* With an in-sample / out-of-sample split only in-sample bars are used.
* `MinTRL` is the number of returns needed for 95 % confidence, rounded up.
* The DSR is not reported with `N < 2`, `T < 30` or a result that is not finite, and
  `MinTRL` is not reported when `SR ≤ SR0`.

**Limits.** The formula takes the trials as independent. Neighbouring cells of a grid are
not: counting them all as separate trials makes the DSR stricter than it should be.
The counter does not know what was tried before version 0.9.0, in another program or on
another symbol, so the DSR can also be too generous.
It does not correct for biases of the data itself (see section 7).

**Trial counter.** Every search and every manual backtest adds its combinations to a
counter per symbol, timeframe and strategy, with their Sharpe ratio per bar (in sample
when there is a split). A combination is the set of parameters and trading rules:
direction, orders, position sizing, exits, filters and limits, and the rules of a Builder
strategy. Dates, costs and capital do not make another one. Repeating a combination does
not count again, it only updates its Sharpe ratio. Comparisons, walk-forward folds, Monte
Carlo simulations, the scanner and cancelled searches are not counted, and changes to the
code of a Python plugin are not noticed. The counter is part of the backups and can be
reset in Optimize; after a reset the DSR looks better than it is.

### 4.6 Probability of backtest overfitting (PBO)

Combinatorially symmetric cross-validation (Bailey, Borwein, López de Prado and Zhu,
2017) asks whether the best combination in one part of the history is still good in the
rest:

1. The bar returns are cut into `S = 16` equal contiguous blocks. The oldest returns that
   do not fill them are left out. With a split only in-sample bars are used.
2. For each of the 12,870 ways of choosing 8 blocks as in sample (the other 8 are out of
   sample), the combination with the best in-sample Sharpe ratio is chosen.
3. Its out-of-sample rank `r` among the `N` combinations (1 = worst, `N` = best, ties
   averaged) gives `ω = r / (N + 1)` and `λ = ln(ω / (1 − ω))`.

```
PBO  = share of the partitions with λ ≤ 0
loss = share of the partitions where the chosen combination has a negative Sharpe ratio
```

A combination without variation in a half counts as a Sharpe ratio of 0. The PBO is not
reported with fewer than 10 valid combinations or 160 returns.

**Limits.** The PBO judges the choice within this grid, not the strategy: when every
combination is equally good, or equally bad, the choice adds nothing and the PBO is near
50 %. Both halves mix periods, so it does not replace a test on later data. Trades that
cross the limit of a block are split between both sides.

---

### 4.7 Sensitivity to costs

The backtest runs again with commission (taker, maker and minimum), spread and slippage
(percentage or ATR) multiplied by 0, 1, 2, 3 and 5. Signals, parameters and data are the
same; borrow and funding rates are not multiplied. The result names the first of those
multipliers whose return is not positive; the exact limit may be anywhere after the
previous one. With position sizing or limits that depend on equity, the costs also change
the size of later trades. A backtest without costs has nothing to multiply and says so.

### 4.8 Crisis periods

The equity and buy & hold curves of the backtest are cut to well-known crashes, from the
close of the first day to the close of the last one:

| Period | From | To |
| --- | --- | --- |
| Dot-com crash | 2000-03-24 | 2002-10-09 |
| Financial crisis | 2007-10-09 | 2009-03-09 |
| COVID-19 crash | 2020-02-19 | 2020-03-23 |
| 2022 rate hikes | 2022-01-03 | 2022-10-12 |
| Crypto winter of 2018 (crypto only) | 2017-12-17 | 2018-12-15 |
| Crypto winter of 2022 (crypto only) | 2021-11-10 | 2022-11-21 |

Return and maximum drawdown are measured inside the period. Nothing is simulated again, so
the strategy keeps the position and the capital it had. Only periods that the backtest
covers completely appear, and none for the demo data, which are synthetic. When a limit has
no bar the previous one is used; with weekly bars it is the week that contains the day.

### 4.9 Robustness report

The Robustness tab gathers seven tests with one sentence each:

| Test | Good | Caution | Bad |
| --- | --- | --- | --- |
| Trades | ≥ 100 | 30–99 | < 30 |
| Out-of-sample Sharpe ratio | ≥ 0.5 | 0–0.5 | < 0 |
| Walk-forward efficiency | ≥ 50 % | 25–50 % | < 25 % |
| Deflated Sharpe ratio | ≥ 95 % | 80–95 % | < 80 % |
| Probability of backtest overfitting | ≤ 20 % | 20–50 % | > 50 % |
| Doubled costs | still wins | wins less than half | loses |
| Monte Carlo, risk of ruin | < 5 % | 5–20 % | > 20 % |

* A test that did not run is "Not run", never passed. One that ran without a defined
  result (no costs, no Sharpe ratio, an efficiency that means nothing) is "No result".
* A result belongs to the strategy (and its rules), the parameters, the settings, the costs
  and the data (`data_hash`) it was computed with. If any of them changes, the test is not
  run again until it is asked for. Results are kept in memory while the window is open.
* The button runs only what is missing: a backtest that reserves the last 30 % (when the
  current one has no split), a rolling walk-forward of 5 folds with 70 % to train, a grid
  around the current parameters, the costs and 1,000 bootstrapped Monte Carlo paths with a
  ruin threshold of 30 %. Tests already done in Optimize or Monte Carlo keep their settings.
* The grid takes up to 5 × 5 values of the first two numeric parameters (or up to 11 of the
  only one), in steps of about 15 % of the current value. Its combinations count as trials.
  The DSR is that of the current parameters, or of the best cell once it is applied.
* With a split, the DSR and the PBO use in-sample data only.

**Limits.** The thresholds are indicative conventions, not statistical guarantees, and
there is no overall score: a single bad test can be enough to discard a strategy, and
passing all of them does not promise future results.

## 5. Portfolio currency conversion

Each component's native currency is detected from its ticker (or set by
hand); USD stablecoins count as USD and crypto quoted in BTC/ETH converts
through `BTC-USD` / `ETH-USD`. Prices are converted to the base currency with
historical FX from the same data service (direct pair, inverse pair, or a cross
through USD). Rates are aligned with a strict backward as-of join: each asset
bar uses the last FX observation stamped at or before it, never a later one;
bars before the first FX observation are dropped, not back-filled. Intraday
assets use daily FX shifted to the end of its day. An asset whose FX covers
less than 90 % of its bars stays in its native currency and is named in the
result's warnings.

---

## 6. Signal scanner and paper trading

The scanner loads a recent window per asset (cache first), keeps the **last
closed bar** (`open time + bar length ≤ now`) and evaluates each strategy on
it exactly as the backtester does at that close, with the same benchmark: *long entry*, *short entry*,
*exit* or *no signal*, with the trend regime `close ≥ EMA(200)`.

Paper trades are simulated records only (no broker). For a trade with
direction `d` (+1 long, −1 short):

```
slippage drift = d × (entry − signal) / signal              (positive = worse)
return         = (d × (exit − entry) × qty − fees) / (entry × qty)
live drift     = return − expected return (the backtest's average trade)
```

---

## 7. Known limitations

* **Survivorship bias.** Individual stocks and today's index constituents only
  include companies that survived; delisted or bankrupt names are missing,
  which tends to overstate historical results. Results on equities and indices
  carry a note.
* **OHLC resolution.** Intrabar paths are unknown unless a lower timeframe is
  available (see `intrabar_policy`).
* **Liquidity.** Fills assume the order size does not move the price; there is
  no order-book or volume-participation model.
* **Corporate actions and data revisions** depend on the provider. The
  `data_hash` makes revisions visible but cannot prevent them.
* **Free data limits.** Intraday history on Yahoo Finance is short (60 days at
  15 minutes, 730 days hourly).
