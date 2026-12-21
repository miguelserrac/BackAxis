"""Financial rigor and desktop robustness: intrabar policy, price adjustment, FX,
data integrity, provider resilience, SQLite concurrency/backups, job cancellation
and the sanitized diagnostics bundle."""

from __future__ import annotations

import io
import json
import logging
import multiprocessing
import sqlite3
import threading
import time
import zipfile

import numpy as np
import pandas as pd
import pytest

from backaxis import jobs
from backaxis.backtest import run_backtest
from backaxis.data import DataError, MarketData, Store
from backaxis.data.cache import SCHEMA, backup_database, list_backups
from backaxis.data.quality import inspect_series
from backaxis.data.retry import NetworkState, OfflineError, backoff_delay, with_retries
from backaxis.engine import EngineConfig, SubBarResolver, simulate
from backaxis.fx import align_asof
from backaxis.optimizer import run_optimization
from backaxis.portfolio import run_portfolio
from backaxis.schemas import BacktestRequest, GridAxis, MonteCarloRequest, OptimizeRequest, PortfolioRequest
from backaxis.validation import monte_carlo

from .conftest import FakeFetcher, frame, make_ohlcv


# ---------------------------------------------------------------- 1.1 intrabar
def _ambiguous_frame() -> pd.DataFrame:
    # bar 2 spans both the 5 % stop (95) and the 5 % target (105) without gapping through them
    return frame([(100, 101, 99, 100), (100, 101, 99.5, 100), (100, 106, 94, 100), (100, 101, 99, 100)])


def _run(df, policy, resolver=None, force_events=False):
    entries = np.array([True, False, False, False])
    exits = np.zeros(4, dtype=bool)
    cfg = EngineConfig(commission=0, slippage=0, stop_loss=0.05, take_profit=0.05, intrabar_policy=policy)
    return simulate(df, entries, exits, cfg, force_events=force_events, resolver=resolver)


@pytest.mark.parametrize("force_events", [False, True])
def test_intrabar_conservative_assumes_stop_first(force_events):
    sim = _run(_ambiguous_frame(), "conservative", force_events=force_events)
    t = sim.trades[0]
    assert t.exit_reason == "Stop-Loss" and t.exit_price == pytest.approx(95.0)
    assert sim.intrabar.ambiguous == 1 and sim.intrabar.stop_first == 1


@pytest.mark.parametrize("force_events", [False, True])
def test_intrabar_optimistic_assumes_target_first(force_events):
    sim = _run(_ambiguous_frame(), "optimistic", force_events=force_events)
    t = sim.trades[0]
    assert t.exit_reason == "Take-Profit" and t.exit_price == pytest.approx(105.0)
    assert sim.intrabar.to_dict()["target_first"] == 1


def _hourly(day: str, path: list[tuple[float, float]]) -> pd.DataFrame:
    idx = pd.date_range(day, periods=len(path), freq="h", tz="UTC")
    hi, lo = zip(*path)
    return pd.DataFrame({"open": lo, "high": hi, "low": lo, "close": lo, "volume": 1.0}, index=idx)


@pytest.mark.parametrize("force_events", [False, True])
def test_intrabar_sub_timeframe_resolves_real_order(force_events):
    df = _ambiguous_frame()
    day = df.index[2].strftime("%Y-%m-%d")
    # The hourly path reaches the target (106) hours before the stop (94).
    sub = _hourly(day, [(101, 99), (106, 100), (103, 97), (100, 94)])
    sim = _run(df, "sub_timeframe", SubBarResolver(sub, 86_400, "1h"), force_events)
    assert sim.trades[0].exit_reason == "Take-Profit"
    ib = sim.intrabar.to_dict("1h")
    assert ib["resolved"] == 1 and ib["unresolved"] == 0 and ib["sub_timeframe"] == "1h"

    # And the opposite path: stop first.
    sub2 = _hourly(day, [(101, 94), (106, 100)])
    sim2 = _run(df, "sub_timeframe", SubBarResolver(sub2, 86_400, "1h"), force_events)
    assert sim2.trades[0].exit_reason == "Stop-Loss"


@pytest.mark.parametrize("force_events", [False, True])
def test_intrabar_sub_timeframe_falls_back_to_conservative(force_events):
    df = _ambiguous_frame()
    # Sub-bars exist but not for the ambiguous day → conservative, counted as unresolved.
    sub = _hourly("2023-01-01", [(101, 99), (102, 98)])
    sim = _run(df, "sub_timeframe", SubBarResolver(sub, 86_400, "1h"), force_events)
    assert sim.trades[0].exit_reason == "Stop-Loss"
    assert sim.intrabar.unresolved == 1 and sim.intrabar.resolved == 0
    # No resolver at all behaves the same.
    sim2 = _run(df, "sub_timeframe", None, force_events)
    assert sim2.trades[0].exit_reason == "Stop-Loss" and sim2.intrabar.unresolved == 1


def test_backtest_reports_intrabar_assumption(market_data):
    req = BacktestRequest(symbol="SPY", start="2016-01-01", end="2019-12-31", stop_loss_pct=1, take_profit_pct=1,
                          intrabar_policy="optimistic")
    res = run_backtest(market_data, req)
    assert res["intrabar"]["policy"] == "optimistic"
    assert res["intrabar"]["ambiguous_bars"] >= 0
    assert any("ambiguous" in e["msg"] for e in res["log"])
    assert res["request"]["intrabar_policy"] == "optimistic"
    assert res["notes"] == ["survivorship_bias"]
    assert res["data_quality"]["severity"] in ("ok", "info", "error")
    assert res["data_status"]["offline"] is False

    sub = run_backtest(market_data, req.model_copy(update={"intrabar_policy": "sub_timeframe"}))
    assert sub["intrabar"]["policy"] == "sub_timeframe" and sub["intrabar"]["sub_timeframe"] == "1h"
    ib = sub["intrabar"]
    assert ib["resolved"] + ib["unresolved"] == ib["ambiguous_bars"]


# ------------------------------------------------------- 1.2 price adjustment
class AdjustingFetcher:
    """Total return and price return differ by a constant factor; records the mode of each call."""

    def __init__(self):
        self.data = make_ohlcv(1500, start="2015-01-01")
        self.calls: list[str] = []

    def __call__(self, symbol, timeframe, start, end, adjustment="total_return"):
        self.calls.append(adjustment)
        d = self.data[(self.data.index >= pd.Timestamp(start)) & (self.data.index <= pd.Timestamp(end))].copy()
        if adjustment == "price_return":
            d[["open", "high", "low", "close"]] *= 0.5
        return d


def test_adjusted_and_unadjusted_candles_are_cached_separately(store):
    f = AdjustingFetcher()
    md = MarketData(store, fetchers={"yfinance": f, "ccxt": f})
    tr_df = md.get_candles("AAPL", "1d", "2016-01-01", "2016-12-31", adjustment="total_return")
    pr_df = md.get_candles("AAPL", "1d", "2016-01-01", "2016-12-31", adjustment="price_return")
    assert f.calls == ["total_return", "price_return"]
    assert np.allclose(pr_df["close"].to_numpy(), tr_df["close"].to_numpy() * 0.5)
    # Both are cache hits afterwards, each from its own key.
    md.get_candles("AAPL", "1d", "2016-01-01", "2016-12-31", adjustment="price_return")
    md.get_candles("AAPL", "1d", "2016-01-01", "2016-12-31")
    assert len(f.calls) == 2
    series = {(s["symbol"], s["adjustment"]): s for s in store.list_series()}
    assert ("AAPL", "total_return") in series and ("AAPL", "price_return") in series
    assert series[("AAPL", "price_return")]["key"] == "AAPL#PR"
    # Providers without the distinction (crypto) keep a single key.
    md.get_candles("BTC/USDT", "1d", "2016-01-01", "2016-03-31", adjustment="price_return")
    assert store.get_meta("BTC/USDT", "1d") is not None and store.get_meta("BTC/USDT#PR", "1d") is None


def test_migration_adds_adjustment_label_to_existing_series(tmp_path):
    path = tmp_path / "legacy.db"
    con = sqlite3.connect(path)
    con.executescript(SCHEMA)
    con.execute("INSERT INTO series_meta VALUES ('SPY','1d','yfinance',0,100,1)")
    con.execute("PRAGMA user_version = 2")
    con.commit()
    con.close()
    s = Store(path)
    assert s.get_meta("SPY", "1d").adjustment == "total_return"
    assert s.last_backup is not None and s.last_backup.name.startswith("legacy.db.bak-v2-")


# ------------------------------------------------------------------- 1.3 FX
def test_align_asof_never_looks_ahead():
    fx_idx = pd.to_datetime(["2024-01-01", "2024-01-03", "2024-01-05"], utc=True)
    fx = pd.Series([1.0, 2.0, 3.0], index=fx_idx)
    target = pd.date_range("2023-12-31", "2024-01-06", freq="D", tz="UTC")
    out = align_asof(fx, target)
    # Before the first observation: NaN (no back-fill); afterwards the last known value only.
    assert np.isnan(out.iloc[0])
    assert out.loc["2024-01-02"].item() == 1.0 and out.loc["2024-01-04"].item() == 2.0 and out.loc["2024-01-06"].item() == 3.0


class Router:
    def __init__(self, table):
        self.table = table

    def __call__(self, symbol, tf, s, e):
        if symbol not in self.table:
            raise DataError(f"unknown {symbol}")
        d = self.table[symbol]
        return d[(d.index >= pd.Timestamp(s)) & (d.index <= pd.Timestamp(e))]


def test_portfolio_converts_foreign_assets_with_historical_fx(store):
    usd = make_ohlcv(300, seed=1, start="2020-01-01")
    eur = make_ohlcv(300, seed=2, start="2020-01-01")
    rate = pd.Series(np.linspace(1.0, 1.5, 300), index=usd.index)
    fx = pd.DataFrame({"open": rate, "high": rate, "low": rate, "close": rate, "volume": 0.0})
    md = MarketData(store, fetchers={"yfinance": Router({"AAA": usd, "SAN.MC": eur, "EURUSD=X": fx})})
    req = PortfolioRequest(symbols=["AAA", "SAN.MC"], weighting="equal", rebalance="none", start="2020-01-01",
                           end="2020-10-26", commission_pct=0, slippage_pct=0, benchmark=None, base_currency="USD")
    res = run_portfolio(md, req)
    conv = {c["symbol"]: c for c in res["fx"]["conversions"]}
    assert res["fx"]["base_currency"] == "USD"
    assert conv["AAA"]["status"] == "same" and conv["SAN.MC"]["status"] == "converted"
    assert conv["SAN.MC"]["pairs"] == ["EURUSD=X"]
    eur_usd = eur["close"] * rate
    expected = 10_000 * 0.5 * (usd["close"].iloc[-1] / usd["close"].iloc[0] + eur_usd.iloc[-1] / eur_usd.iloc[0])
    assert res["equity"][-1] == pytest.approx(expected, rel=1e-6)
    assert res["warnings"] == []


def test_portfolio_warns_when_fx_is_missing(store):
    usd = make_ohlcv(200, seed=1, start="2020-01-01")
    gbp = make_ohlcv(200, seed=3, start="2020-01-01")
    md = MarketData(store, fetchers={"yfinance": Router({"AAA": usd, "VOD.L": gbp})})
    req = PortfolioRequest(symbols=["AAA", "VOD.L"], rebalance="none", start="2020-01-01", end="2020-07-18",
                           benchmark=None, base_currency="USD")
    res = run_portfolio(md, req)
    failed = [w for w in res["warnings"] if w["code"] == "fx_failed"]
    assert failed and failed[0]["symbol"] == "VOD.L" and failed[0]["currency"] == "GBP"
    assert any("VOD.L" in e["msg"] and e["level"] == "warn" for e in res["log"])


def test_portfolio_fx_inverse_pair_and_manual_currency(store):
    usd = make_ohlcv(200, seed=1, start="2020-01-01")
    other = make_ohlcv(200, seed=4, start="2020-01-01")
    usdjpy = pd.Series(100.0, index=usd.index)  # JPY per USD → USD per JPY = 1/100
    fx = pd.DataFrame({"open": usdjpy, "high": usdjpy, "low": usdjpy, "close": usdjpy, "volume": 0.0})
    md = MarketData(store, fetchers={"yfinance": Router({"AAA": usd, "BBB": other, "USDJPY=X": fx})})
    req = PortfolioRequest(symbols=["AAA", "BBB"], rebalance="none", start="2020-01-01", end="2020-07-18",
                           benchmark=None, base_currency="USD", currencies={"BBB": "JPY"})
    res = run_portfolio(md, req)
    conv = {c["symbol"]: c for c in res["fx"]["conversions"]}
    assert conv["BBB"]["status"] == "converted" and conv["BBB"]["pairs"] == ["1/USDJPY=X"]


# --------------------------------------------------------- 1.4 data integrity
def test_inspector_detects_every_issue_kind():
    df = make_ohlcv(200, start="2023-01-02", freq="B")
    df.iloc[50, df.columns.get_loc("close")] = np.nan
    df.iloc[60, df.columns.get_loc("high")] = df.iloc[60]["low"] * 0.9  # high < low
    df.iloc[70, df.columns.get_loc("close")] *= 4.0  # bad tick
    df.iloc[70, df.columns.get_loc("high")] = df.iloc[70]["close"]
    df.iloc[80, df.columns.get_loc("open")] = -1.0
    dup = pd.concat([df, df.iloc[[10]]])
    gappy = dup.drop(dup.index[120:130])  # two business weeks missing
    rep = inspect_series(gappy, "1d", "equity")
    issues = rep["issues"]
    assert issues["duplicates"] == 1 and issues["unsorted"] >= 1
    assert issues["missing"] == 1 and issues["non_positive"] == 1
    assert issues["ohlc_inconsistent"] >= 1
    assert "extreme_moves" not in issues and "gaps" not in issues  # informational, not errors
    assert rep["extreme_moves"] >= 1 and rep["gaps"] == 1
    assert rep["total"] == rep["structural_errors"] == sum(issues.values()) and rep["severity"] == "error"
    assert rep["samples"]["missing"] == [int(df.index[50].timestamp())]


def test_inspector_calendars_crypto_vs_sessions():
    weekdays = make_ohlcv(120, start="2023-01-02", freq="B")
    assert inspect_series(weekdays, "1d", "equity")["gaps"] == 0  # weekends are normal
    crypto = inspect_series(weekdays, "1d", "crypto")
    assert crypto["gaps"] > 0 and crypto["severity"] == "info"  # 24/7 market: weekends are holes, not errors
    clean = make_ohlcv(300, start="2023-01-01", freq="D")
    rep = inspect_series(clean, "1d", "crypto")
    assert rep["severity"] == "ok" and rep["total"] == 0


def test_cache_quality_endpoint(store, market_data):
    from fastapi.testclient import TestClient

    from backaxis.api import create_app

    market_data.get_candles("SPY", "1d", "2018-01-01", "2018-12-31")
    client = TestClient(create_app(store=store, market_data=market_data))
    r = client.get("/api/cache/quality", params={"symbol": "SPY", "timeframe": "1d"})
    assert r.status_code == 200
    body = r.json()
    assert body["rows"] > 200 and body["symbol"] == "SPY" and body["timezone"] == "America/New_York"
    assert set(body["issues"]) == {"duplicates", "unsorted", "missing", "non_positive", "ohlc_inconsistent"}
    assert set(body["informational"]) == {"extreme_moves", "gaps"}


def test_session_filter_follows_exchange_clock_across_dst():
    idx = pd.date_range("2024-01-08", "2024-01-12 23:00", freq="h", tz="UTC").append(
        pd.date_range("2024-07-08", "2024-07-12 23:00", freq="h", tz="UTC"))
    n = len(idx)
    df = pd.DataFrame({"open": 100.0, "high": 101.0, "low": 99.0, "close": 100.0, "volume": 1.0}, index=idx)
    cfg = EngineConfig(commission=0, slippage=0, hour_start=10, hour_end=11, session_tz="America/New_York")
    sim = simulate(df, np.ones(n, dtype=bool), np.ones(n, dtype=bool), cfg)
    hours_local = {t.entry_time.tz_convert("America/New_York").hour for t in sim.trades}
    hours_utc = {t.entry_time.hour for t in sim.trades}
    assert hours_local == {10}
    assert hours_utc == {14, 15}  # 10:00 New York is 15:00 UTC in winter and 14:00 UTC in summer


# --------------------------------------------------------- 1.5 resilience
def test_retries_rate_limits_with_backoff_then_succeeds():
    calls, sleeps = [], []

    def flaky():
        calls.append(1)
        if len(calls) < 3:
            raise RuntimeError("HTTP Error 429: Too Many Requests")
        return "ok"

    net = NetworkState()
    assert with_retries(flaky, sleep=sleeps.append, network=net, base=0.5, cap=4) == "ok"
    assert len(calls) == 3 and len(sleeps) == 2
    assert 0 <= sleeps[0] <= 0.5 and 0 <= sleeps[1] <= 1.0
    assert all(0 <= backoff_delay(k, 0.5, 4) <= 4 for k in range(10))


def test_permanent_errors_are_not_retried_and_offline_trips_breaker():
    net = NetworkState()
    calls = []

    def missing():
        calls.append(1)
        raise ValueError("No data found, symbol may be delisted")

    with pytest.raises(ValueError):
        with_retries(missing, sleep=lambda _s: None, network=net)
    assert len(calls) == 1

    def no_dns():
        raise ConnectionError("Failed to resolve 'query1.finance.yahoo.com' (getaddrinfo failed)")

    with pytest.raises(ConnectionError):
        with_retries(no_dns, sleep=lambda _s: None, network=net)
    assert net.is_offline()
    with pytest.raises(OfflineError):  # later downloads are skipped at once
        with_retries(lambda: "never", network=net)


def test_offline_serves_cached_data_with_notice(store, fake_fetcher):
    from backaxis.data.retry import NETWORK
    from backaxis.logbook import RunLog

    MarketData(store, fetchers={"yfinance": fake_fetcher}).get_candles("SPY", "1d", "2018-01-01", "2018-06-30")

    def offline(*_):
        raise DataError("Failed to resolve host", offline=True)

    md = MarketData(store, fetchers={"yfinance": offline})
    log = RunLog()
    df = md.get_candles("SPY", "1d", "2018-01-01", "2018-09-30", log=log)
    assert len(df) > 100 and log.flags.get("offline") is True
    assert any("offline" in e["msg"].lower() for e in log.entries)
    with pytest.raises(DataError) as err:
        md.get_candles("QQQ", "1d", "2018-01-01", "2018-09-30")
    assert err.value.offline

    # Known-offline network: cached series are served without touching the provider.
    calls = []
    NETWORK.mark_offline("test")
    md2 = MarketData(store, fetchers={"yfinance": lambda *a: calls.append(a)})
    log2 = RunLog()
    md2.get_candles("SPY", "1d", "2018-01-01", "2018-12-31", log=log2)
    assert calls == [] and log2.flags.get("offline")


# ---------------------------------------------------------------- 2.1 SQLite
def _writer_process(path: str, symbol: str, n: int) -> None:
    s = Store(path)
    for k in range(n):
        s.upsert_candles(symbol, "1d", make_ohlcv(20, seed=k, start="2020-01-01"))
        s.set_meta(symbol, "1d", "test", 0, k)


def test_sqlite_wal_concurrent_reads_and_writes(tmp_path):
    path = tmp_path / "concurrent.db"
    a, b = Store(path), Store(path)
    con = a._connect()
    assert con.execute("PRAGMA journal_mode").fetchone()[0] == "wal"
    assert con.execute("PRAGMA busy_timeout").fetchone()[0] == 10_000
    assert con.execute("PRAGMA foreign_keys").fetchone()[0] == 1
    assert con.execute("PRAGMA synchronous").fetchone()[0] == 1  # NORMAL
    con.close()
    errors: list[BaseException] = []

    def write(store, sym):
        try:
            for k in range(25):
                store.upsert_candles(sym, "1d", make_ohlcv(30, seed=k, start="2020-01-01"))
                store.set_meta(sym, "1d", "test", 0, k)
                store.save_backtest(f"{sym}-{k}", {}, {})
        except BaseException as exc:  # noqa: BLE001
            errors.append(exc)

    def read(store):
        try:
            for _ in range(60):
                store.list_series()
                store.load_candles("W0", "1d")
        except BaseException as exc:  # noqa: BLE001
            errors.append(exc)

    proc = multiprocessing.get_context("spawn").Process(target=_writer_process, args=(str(path), "PROC", 25))
    proc.start()
    threads = [threading.Thread(target=write, args=(a if i % 2 else b, f"W{i}")) for i in range(6)]
    threads += [threading.Thread(target=read, args=(a,)) for _ in range(3)]
    for t in threads:
        t.start()
    for t in threads:
        t.join()
    proc.join(60)
    assert proc.exitcode == 0
    assert errors == []
    keys = {s["symbol"] for s in a.list_series()}
    assert keys == {f"W{i}" for i in range(6)} | {"PROC"}
    assert len(a.list_backtests()) == 6 * 25


def test_backup_before_migration_keeps_last_three(tmp_path):
    path = tmp_path / "backaxis_cache.db"
    con = sqlite3.connect(path)
    con.executescript(SCHEMA)
    con.execute("INSERT INTO backtests (name, created_at, request, summary) VALUES ('keep me', 1, '{}', '{}')")
    con.commit()
    con.close()
    store = Store(path)
    first = store.last_backup
    assert first is not None and first.name.startswith("backaxis_cache.db.bak-v0-")
    copy = sqlite3.connect(first)
    assert copy.execute("SELECT name FROM backtests").fetchone()[0] == "keep me"
    assert copy.execute("PRAGMA user_version").fetchone()[0] == 0  # the pre-migration state
    copy.close()
    for _ in range(4):
        time.sleep(0.01)
        backup_database(path, 3)
    backups = list_backups(path)
    assert len(backups) == 3 and first not in backups
    # Fresh databases are not backed up.
    assert Store(tmp_path / "fresh.db").last_backup is None


# ---------------------------------------------------------------- 2.2 jobs
def _children() -> list:
    return [p for p in multiprocessing.active_children() if p.is_alive()]


def test_grid_search_cancellation_terminates_workers(store):
    data = make_ohlcv(4000, start="2010-01-01")
    md = MarketData(store, fetchers={"yfinance": FakeFetcher(data)})
    req = OptimizeRequest(base=BacktestRequest(symbol="SPY", start="2010-01-01", end="2020-12-31", strategy="ma_cross"),
                          x=GridAxis(key="fast", start=2, stop=41, step=1), y=GridAxis(key="slow", start=50, stop=109, step=1))
    manager = jobs.JobManager()
    outcome: dict = {}

    def work():
        try:
            with manager.run("optimize", "grid-1"):
                run_optimization(md, req, max_workers=2)
            outcome["result"] = "finished"
        except jobs.JobCancelled:
            outcome["result"] = "cancelled"
            outcome["at"] = time.perf_counter()

    th = threading.Thread(target=work)
    th.start()
    deadline = time.time() + 120
    while time.time() < deadline:
        job = manager.get("grid-1")
        if job is not None and job.done > 0:
            break
        time.sleep(0.05)
    cancelled_at = time.perf_counter()
    manager.cancel("grid-1")
    th.join(60)
    assert outcome.get("result") == "cancelled"
    assert outcome["at"] - cancelled_at < 10
    job = manager.get("grid-1")
    assert job.status == "cancelled" and 0 < job.done < job.total
    for _ in range(50):
        if not _children():
            break
        time.sleep(0.1)
    assert _children() == []


def test_monte_carlo_cancel_requested_before_start(market_data):
    manager = jobs.JobManager()
    manager.cancel("mc-1")  # the cancel arrives before the request starts
    req = MonteCarloRequest(base=BacktestRequest(symbol="SPY", start="2015-01-01", end="2020-12-31",
                                                 strategy="ma_cross", params={"fast": 5, "slow": 20}),
                            iterations=5000, method="trades_shuffle")
    with pytest.raises(jobs.JobCancelled):
        with manager.run("montecarlo", "mc-1"):
            monte_carlo(market_data, req)
    assert manager.get("mc-1").status == "cancelled"


def test_monte_carlo_cancel_midway(market_data, monkeypatch):
    from backaxis import validation

    manager = jobs.JobManager()
    seen = []

    def slow_batch(size):
        seen.append(size)
        if len(seen) == 3:
            manager.cancel("mc-2")
        return np.zeros((size, 10))

    original = validation._batched
    monkeypatch.setattr(validation, "_batched", lambda it, make: original(it, slow_batch))
    req = MonteCarloRequest(base=BacktestRequest(symbol="SPY", start="2015-01-01", end="2020-12-31",
                                                 strategy="ma_cross", params={"fast": 5, "slow": 20}), iterations=2000)
    with pytest.raises(jobs.JobCancelled):
        with manager.run("montecarlo", "mc-2"):
            monte_carlo(market_data, req)
    assert len(seen) == 3  # stopped at the next checkpoint, not after all 20 batches
    assert manager.get("mc-2").done < manager.get("mc-2").total


def test_cancel_endpoint_and_job_status(store, market_data):
    from fastapi.testclient import TestClient

    from backaxis.api import create_app

    client = TestClient(create_app(store=store, market_data=market_data))
    assert client.post("/api/jobs/abc123/cancel").json()["id"] == "abc123"
    base = BacktestRequest(symbol="SPY", start="2015-01-01", end="2020-12-31", strategy="ma_cross",
                           params={"fast": 5, "slow": 20}).model_dump()
    r = client.post("/api/montecarlo?job_id=abc123", json={"base": base, "iterations": 500})
    assert r.status_code == 409 and r.json()["cancelled"] is True
    assert client.get("/api/jobs/abc123").json()["status"] == "cancelled"
    ok = client.post("/api/montecarlo?job_id=def456", json={"base": base, "iterations": 500})
    assert ok.status_code == 200
    status = client.get("/api/jobs/def456").json()
    assert status["status"] == "done" and status["progress_pct"] == 100.0


# ------------------------------------------------------------ 2.4 diagnostics
@pytest.fixture
def isolated_logging(tmp_path):
    from backaxis import config, diagnostics

    root = logging.getLogger()
    before = list(root.handlers)
    level = root.level
    (tmp_path / "data").mkdir()
    config.set_data_dir(tmp_path / "data")
    yield tmp_path
    for h in list(root.handlers):
        if h not in before:
            root.removeHandler(h)
            h.close()
    root.setLevel(level)
    diagnostics._log_dir = None
    config.set_data_dir(None)


def test_rotating_log_and_sanitized_bundle(isolated_logging, store):
    from backaxis import diagnostics

    tmp = isolated_logging
    token = "Zk3uQ9vYlR2mTt8wX1aBc4De"
    (tmp / "data" / "mcp.json").write_text(json.dumps({"enabled": True, "token": token}), encoding="utf-8")
    log_file = diagnostics.setup_logging(tmp / "logs", "INFO", stream=io.StringIO(), max_bytes=4096, backups=3)
    shell = tmp / "shell"
    shell.mkdir()
    (shell / "host.log").write_text(
        f"engine restarted, url http://127.0.0.1:9000/mcp?token={token}\n"
        "Authorization: Bearer abcdefghijklmnop1234\n"
        r"data dir C:\Users\miguel.serra\AppData\Local\BackAxis" "\n"
        "contact someone@example.com, api_key=sk-live-999999, password: hunter2secret\n",
        encoding="utf-8",
    )
    logger = logging.getLogger("backaxis.test")
    for k in range(200):
        logger.info("line %d /home/jdoe/projects secret_key=abc%d", k, k)
    logger.warning("MCP token %s leaked", token)
    assert log_file.exists()
    rotated = sorted(p.name for p in log_file.parent.glob("backend.log*"))
    assert "backend.log.1" in rotated and len(rotated) <= 4  # 5 MB × 3 in production, 4 KB here

    data = diagnostics.build_bundle(store, [shell])
    zf = zipfile.ZipFile(io.BytesIO(data))
    names = zf.namelist()
    assert "environment.json" in names and "logs/host.log" in names and "logs/backend.log" in names
    blob = "\n".join(zf.read(n).decode("utf-8") for n in names)
    for secret in (token, "abcdefghijklmnop1234", "miguel.serra", "someone@example.com", "sk-live-999999",
                   "hunter2secret", "jdoe", "abc199"):
        assert secret not in blob, secret
    assert "[REDACTED]" in blob and r"C:\Users\<user>" in blob
    env = json.loads(zf.read("environment.json"))
    assert env["version"] and env["python"]["version"] and env["database"]["schema_version"] >= 3
    assert "cached_tickers" in env["database"]


def test_diagnostics_endpoint_returns_zip(isolated_logging, store, market_data):
    from fastapi.testclient import TestClient

    from backaxis.api import create_app

    client = TestClient(create_app(store=store, market_data=market_data))
    r = client.get("/api/diagnostics/bundle")
    assert r.status_code == 200 and r.headers["content-type"] == "application/zip"
    assert "environment.json" in zipfile.ZipFile(io.BytesIO(r.content)).namelist()
    env = client.get("/api/diagnostics/environment").json()
    assert env["database"]["schema_version"] >= 3


def test_extreme_moves_are_informational_not_errors():
    """A crash-like but structurally valid bar is an extreme move; only broken bars are errors."""
    df = make_ohlcv(300, start="2023-01-01", freq="D")
    k = 200
    df.iloc[k, df.columns.get_loc("close")] = df.iloc[k - 1]["close"] * 0.55  # -45 % in one bar
    df.iloc[k, df.columns.get_loc("low")] = df.iloc[k]["close"] * 0.99
    rep = inspect_series(df, "1d", "crypto")
    # The crash bar (and the rebound to the original level right after it) are extreme moves.
    assert rep["extreme_moves"] >= 1 and int(df.index[k].timestamp()) in rep["samples"]["extreme_moves"]
    assert rep["structural_errors"] == 0 and rep["total"] == 0 and rep["severity"] == "info"
    # The same bar made structurally broken is an error, not an extreme move.
    df.iloc[k, df.columns.get_loc("high")] = df.iloc[k]["low"] * 0.5
    rep2 = inspect_series(df, "1d", "crypto")
    assert rep2["issues"]["ohlc_inconsistent"] == 1 and rep2["severity"] == "error"
    assert int(df.index[k].timestamp()) not in rep2["samples"]["extreme_moves"]
