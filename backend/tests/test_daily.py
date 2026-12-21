"""Daily-use tools: signal scanner, reproducibility (seed, data_hash), paper trading,
webhooks (and their redaction) and the bundled demo dataset."""

from __future__ import annotations

import io
import json
import logging
import sqlite3
import zipfile
from datetime import datetime, timezone

import numpy as np
import pandas as pd
import pytest
from fastapi.testclient import TestClient

from backaxis import jobs, paper, repro, sample, webhooks
from backaxis.api import create_app
from backaxis.backtest import run_backtest
from backaxis.data import DataError, MarketData, Store
from backaxis.registry import resolve
from backaxis.scanner import SIGNALS, classify_signal, last_closed, run_scan
from backaxis.schemas import BacktestRequest, MonteCarloRequest, ScanRequest
from backaxis.validation import monte_carlo

from .conftest import make_ohlcv


# ---------------------------------------------------------------- scanner
def test_last_closed_drops_the_forming_bar():
    df = make_ohlcv(5, start="2024-01-01")
    during = datetime(2024, 1, 5, 12, tzinfo=timezone.utc)  # inside the last daily bar
    after = datetime(2024, 1, 6, 0, 0, tzinfo=timezone.utc)
    assert len(last_closed(df, "1d", during)) == 4
    assert len(last_closed(df, "1d", after)) == 5


def _now_after(md, sym="SPY"):
    df = md.store.load_candles(sym, "1d")
    return df.index[-1].to_pydatetime() + pd.Timedelta(days=1).to_pytimedelta()


def test_scanner_matches_the_strategy_on_the_last_closed_bar(market_data, fake_fetcher):
    end = fake_fetcher.data.index[-1].to_pydatetime() + pd.Timedelta(days=1).to_pytimedelta()
    req = ScanRequest(symbols=["SPY", "QQQ"], strategies=[{"strategy": "ma_cross", "params": {"fast": 5, "slow": 20}},
                                                          {"strategy": "rsi_reversion"}], lookback_bars=300)
    res = run_scan(market_data, req, now=end)
    assert len(res["rows"]) == 4 and res["errors"] == 0
    assert {r["source"] for r in res["rows"]} == {"network"}
    for r in res["rows"]:
        assert r["ok"] and r["signal"] in SIGNALS and r["regime"] in ("bull", "bear")
        strat = resolve(r["strategy"])
        df = market_data.store.load_candles(r["symbol"], "1d")
        df = df[df.index <= pd.Timestamp(r["bar_time"], unit="s", tz="UTC")].iloc[-r["bars"]:]
        assert classify_signal(strat.run(df, r["params"]), len(df) - 1, "long") == r["signal"]
        assert r["signal"] != "short_entry"  # long-only scans never report short entries
    again = run_scan(market_data, req, now=end)
    assert {r["source"] for r in again["rows"]} == {"cache"}


def test_scanner_reports_per_asset_errors_and_cancels(market_data, fake_fetcher):
    def broken(symbol, *_):
        raise DataError("unknown ticker")

    md = MarketData(market_data.store, fetchers={"yfinance": broken})
    res = run_scan(md, ScanRequest(symbols=["NOPE"], strategies=[{"strategy": "ma_cross"}]))
    assert res["errors"] == 1 and not res["rows"][0]["ok"] and "unknown ticker" in res["rows"][0]["error"]

    manager = jobs.JobManager()
    manager.cancel("scan-1")
    with pytest.raises(jobs.JobCancelled):
        with manager.run("scanner", "scan-1"):
            run_scan(market_data, ScanRequest(symbols=["SPY", "QQQ", "IWM"], strategies=[{"strategy": "ma_cross"}]))


def test_scanner_endpoint_uses_watchlists(store, market_data):
    client = TestClient(create_app(store=store, market_data=market_data))
    wid = client.post("/api/watchlists", json={"name": "Core", "symbols": ["SPY", "QQQ"]}).json()["id"]
    body = client.post("/api/scanner", json={"watchlist_id": wid, "strategies": [{"strategy": "ma_cross"}]}).json()
    assert {r["symbol"] for r in body["rows"]} == {"SPY", "QQQ"}


# --------------------------------------------------------- reproducibility
def test_data_hash_is_deterministic_and_sensitive():
    df = make_ohlcv(200)
    h = repro.data_hash(df, "spy", "1d", "total_return")
    assert h == repro.data_hash(df.copy(), "SPY", "1d", "total_return") and h.startswith("sha256:")
    assert h != repro.data_hash(df, "SPY", "1d", "price_return")
    changed = df.copy()
    changed.iloc[100, changed.columns.get_loc("close")] += 0.01
    assert repro.data_hash(changed, "SPY", "1d", "total_return") != h


def test_snapshot_data_check_detects_changed_history(store, market_data):
    client = TestClient(create_app(store=store, market_data=market_data))
    req = BacktestRequest(symbol="SPY", start="2018-01-01", end="2019-12-31")
    res = client.post("/api/backtest", json=req.model_dump()).json()
    rep = res["reproducibility"]
    assert rep["data"]["bars"] == len(res["candles"]["t"]) and rep["intrabar_policy"] == "conservative"
    assert rep["app_version"] and rep["costs"]["commission_pct"] == 0.1
    sid = client.post("/api/backtests", json={"name": "snap", "request": req.model_dump(), "repro": rep}).json()["id"]
    assert client.get("/api/backtests").json()[0]["repro"]["data"]["data_hash"] == rep["data"]["data_hash"]
    assert client.get("/api/backtests/data-check").json()[str(sid)]["status"] == "match"
    # A revised candle inside the snapshot's range changes the fingerprint.
    df = store.load_candles("SPY", "1d", rep["data"]["start"], rep["data"]["end"])
    df.iloc[10, df.columns.get_loc("close")] *= 1.01
    store.upsert_candles("SPY", "1d", df.iloc[[10]])
    assert client.get("/api/backtests/data-check").json()[str(sid)]["status"] == "changed"


def test_monte_carlo_seed_reproduces_paths(market_data):
    base = BacktestRequest(symbol="SPY", start="2015-01-01", end="2020-12-31", params={"fast": 5, "slow": 20})
    a = monte_carlo(market_data, MonteCarloRequest(base=base, iterations=300, seed=1234))
    b = monte_carlo(market_data, MonteCarloRequest(base=base, iterations=300, seed=1234))
    assert a["seed"] == 1234 and a["fan"] == b["fan"] and a["final_return"] == b["final_return"]
    rnd = monte_carlo(market_data, MonteCarloRequest(base=base, iterations=300, seed=None))
    assert isinstance(rnd["seed"], int)
    again = monte_carlo(market_data, MonteCarloRequest(base=base, iterations=300, seed=rnd["seed"]))
    assert again["fan"] == rnd["fan"]
    assert a["reproducibility"]["seed"] == 1234 and a["reproducibility"]["data"]["data_hash"].startswith("sha256:")


# ------------------------------------------------------------ paper trading
def test_paper_trade_drift_and_pnl_are_exact():
    t = paper.enrich({"id": 1, "direction": 1, "signal_price": 100.0, "entry_price": 100.5, "quantity": 10,
                      "exit_price": 110.0, "fees": 2.0, "expected_return_pct": 8.0})
    assert t["status"] == "closed"
    assert t["slippage_drift_pct"] == pytest.approx(0.5)  # paid 0.5 % above the signal
    assert t["pnl"] == pytest.approx((110.0 - 100.5) * 10 - 2.0)  # 93.0
    assert t["return_pct"] == pytest.approx(93.0 / 1005.0 * 100)  # 9.2537 %
    assert t["live_drift_pct"] == pytest.approx(93.0 / 1005.0 * 100 - 8.0)
    assert t["theoretical_return_pct"] == pytest.approx(10.0)
    short = paper.enrich({"id": 2, "direction": -1, "signal_price": 50.0, "entry_price": 49.5, "quantity": 4,
                          "exit_price": 45.0, "fees": 0.0})
    assert short["slippage_drift_pct"] == pytest.approx(1.0)  # sold 1 % below the signal: adverse for a short
    assert short["pnl"] == pytest.approx((49.5 - 45.0) * 4)
    opened = paper.enrich({"id": 3, "direction": 1, "entry_price": 10.0, "quantity": 5}, mark=12.0)
    assert opened["status"] == "open" and opened["unrealized_pnl"] == pytest.approx(10.0) and opened["pnl"] is None


def test_paper_summary_equity_curve_and_drawdown():
    rows = [paper.enrich(t) for t in (
        {"id": 1, "direction": 1, "entry_price": 100, "exit_price": 110, "quantity": 10, "fees": 0, "exit_time": 1},
        {"id": 2, "direction": 1, "entry_price": 100, "exit_price": 80, "quantity": 10, "fees": 0, "exit_time": 2},
        {"id": 3, "direction": 1, "entry_price": 100, "exit_price": 105, "quantity": 10, "fees": 0, "exit_time": 3},
    )]
    s = paper.summarize(rows, 1000.0)
    assert [p["equity"] for p in s["curve"]] == [1000.0, 1100.0, 900.0, 950.0]
    assert s["net_pnl"] == pytest.approx(-50.0) and s["win_rate_pct"] == pytest.approx(200 / 3)
    assert s["max_drawdown_pct"] == pytest.approx((900 / 1100 - 1) * 100)
    assert s["profit_factor"] == pytest.approx(150 / 200)


def test_paper_api_crud_csv_and_formula_guard(store, market_data):
    client = TestClient(create_app(store=store, market_data=market_data))
    tid = client.post("/api/paper", json={"symbol": "spy", "strategy": "ma_cross", "direction": 1, "signal_price": 400,
                                          "entry_price": 401, "quantity": 2, "notes": "=HYPERLINK(\"x\")",
                                          "source": "scanner"}).json()["id"]
    client.put(f"/api/paper/{tid}", json={"symbol": "SPY", "direction": 1, "signal_price": 400, "entry_price": 401,
                                          "quantity": 2, "exit_price": 420, "fees": 1, "expected_return_pct": 4})
    body = client.get("/api/paper").json()
    t = body["trades"][0]
    assert t["symbol"] == "SPY" and t["status"] == "closed" and t["pnl"] == pytest.approx(37.0)
    assert body["summary"]["closed"] == 1
    csv_text = client.get("/api/paper/export.csv").text
    assert csv_text.splitlines()[0].startswith("id,symbol,strategy")
    assert "'=HYPERLINK" not in csv_text  # notes were replaced by the update (no notes field)
    client.put(f"/api/paper/{tid}", json={"symbol": "SPY", "notes": "=cmd|' /C calc'!A0"})
    assert "'=cmd" in client.get("/api/paper/export.csv").text
    assert client.delete(f"/api/paper/{tid}").json()["ok"] and client.get("/api/paper").json()["trades"] == []


def test_migration_to_v4_backs_up_and_adds_paper_trades(tmp_path):
    path = tmp_path / "v3.db"
    Store(path).save_backtest("old", {}, {})
    con = sqlite3.connect(path)  # turn it back into a schema v3 database
    con.execute("DROP TABLE paper_trades")
    con.execute("ALTER TABLE backtests DROP COLUMN repro")
    con.execute("PRAGMA user_version = 3")
    con.commit()
    con.close()
    s = Store(path)
    assert s.last_backup is not None and s.last_backup.name.startswith("v3.db.bak-v3-")
    assert s.list_backtests()[0]["repro"] == {}
    assert s.save_paper_trade({"symbol": "SPY", "direction": 1}) == 1 and s.stats()["paper_trades"] == 1


# ------------------------------------------------------------------ webhooks
def test_webhook_delivery_validation_and_dispatch_rules():
    sent = []
    senders = {"discord": lambda url, t, b, to: sent.append(("discord", t)),
               "telegram": lambda tok, chat, t, b, to: sent.append(("telegram", chat))}
    settings = {"webhook_enabled": True, "webhook_discord_url": "https://discord.com/api/webhooks/1/abc",
                "webhook_telegram_token": "123456789:" + "A" * 35, "webhook_telegram_chat_id": "-1001",
                "notify_events": {"jobs": True, "scanner": False}}
    assert webhooks.deliver(settings, "T", "B", senders=senders) == {"discord": "ok", "telegram": "ok"}
    assert sent == [("discord", "T"), ("telegram", "-1001")]
    assert webhooks.event_enabled(settings, "jobs") and not webhooks.event_enabled(settings, "scanner")
    assert not webhooks.event_enabled(settings | {"webhook_enabled": False}, "jobs")
    with pytest.raises(webhooks.WebhookError):
        webhooks.validate_discord_url("http://evil.example.com/api/webhooks/1/abc")

    def failing(url, *a):
        raise webhooks.WebhookError("HTTP 404")

    out = webhooks.deliver(settings, "T", "B", senders={"discord": failing, "telegram": senders["telegram"]})
    assert out["discord"] == "HTTP 404" and "abc" not in out["discord"]


def test_webhook_secrets_never_reach_logs_or_the_bundle(store, tmp_path):
    from backaxis import config, diagnostics

    root = logging.getLogger()
    before = list(root.handlers)
    (tmp_path / "data").mkdir()
    config.set_data_dir(tmp_path / "data")
    try:
        url = "https://discord.com/api/webhooks/987654321/SuperSecretWebhookPath_xyz"
        token = "123456789:AAH" + "z" * 33
        chat = "-1009988776655"
        client = TestClient(create_app(store=store))
        r = client.put("/api/settings", json={"webhook_enabled": True, "webhook_discord_url": url,
                                              "webhook_telegram_token": token, "webhook_telegram_chat_id": chat})
        assert r.status_code == 200
        assert client.put("/api/settings", json={"webhook_discord_url": "https://example.com/x"}).status_code == 422
        log_file = diagnostics.setup_logging(tmp_path / "logs", "INFO", stream=io.StringIO())
        logging.getLogger("backaxis.test").warning("posting to %s with %s for chat %s", url, token, chat)
        for h in root.handlers:
            h.flush()
        text = log_file.read_text(encoding="utf-8")
        assert url not in text and token not in text and chat not in text and "[REDACTED]" in text
        blob = zipfile.ZipFile(io.BytesIO(diagnostics.build_bundle(store)))
        content = "\n".join(blob.read(n).decode() for n in blob.namelist())
        for secret in (url, token, chat, "SuperSecretWebhookPath_xyz"):
            assert secret not in content
    finally:
        for h in list(root.handlers):
            if h not in before:
                root.removeHandler(h)
                h.close()
        diagnostics._log_dir = None
        config.set_data_dir(None)


def test_notify_endpoints(store, monkeypatch):
    client = TestClient(create_app(store=store))
    assert client.post("/api/notify", json={"event": "jobs", "title": "Done"}).json() == {"queued": False}
    res = client.post("/api/notify/test", json={"channel": "all"}).json()
    assert res["results"] == {} and res["configured"] == {"discord": False, "telegram": False}


# ------------------------------------------------------------------- demo
def test_demo_dataset_is_bundled_deterministic_and_offline(store):
    for sym in sample.DEMO_SERIES:
        packaged = sample.load(sym)
        generated = sample.generate(sym)
        np.testing.assert_allclose(packaged.to_numpy(), generated.to_numpy(), rtol=0, atol=0.006)
    md = MarketData(store, fetchers={})  # no provider at all

    def boom(*_):
        raise AssertionError("the demo dataset must never hit the network")

    md._fetch = boom  # type: ignore[method-assign]
    df = md.get_candles("DEMO:INDEX", "1d", "2016-01-01", "2020-12-31")
    assert len(df) > 1200 and store.get_meta("DEMO:INDEX", "1d").source == "demo"
    with pytest.raises(DataError):
        md.get_candles("DEMO:INDEX", "1h", "2020-01-01", "2020-03-01")
    res = run_backtest(md, BacktestRequest(symbol="DEMO:INDEX", start="2015-01-01", end="2024-12-31"))
    assert res["notes"] == ["demo_data"] and res["metrics"]["total_trades"] > 5
    assert res["data_status"]["sources"] == {"DEMO:INDEX": "demo"}
    crypto = run_backtest(md, BacktestRequest(symbol="DEMO:CRYPTO", start="2018-01-01", end="2024-12-31"))
    assert crypto["profile"]["asset_class"] == "crypto" and crypto["annualization"]["periods_per_year"] == 365


def test_demo_symbols_are_searchable(store):
    client = TestClient(create_app(store=store))
    hits = client.get("/api/symbols/search", params={"q": "demo", "online": False}).json()
    assert {"DEMO:INDEX", "DEMO:CRYPTO"} <= {h["symbol"] for h in hits}
    json.dumps(hits)


def test_scanner_reads_static_datasets_up_to_their_last_bar(store):
    md = MarketData(store, fetchers={})
    res = run_scan(md, ScanRequest(symbols=["DEMO:INDEX", "DEMO:CRYPTO"], strategies=[{"strategy": "ma_cross"}], lookback_bars=300))
    assert res["errors"] == 0
    last = int(sample.load("DEMO:INDEX").index[-1].timestamp())
    row = next(r for r in res["rows"] if r["symbol"] == "DEMO:INDEX")
    assert row["bar_time"] == last and row["bars"] == 300 and row["source"] == "cache"


def test_scanner_signal_follows_the_traded_direction():
    """A bearish cross is an exit for long-only, a short entry when shorting is allowed."""
    from types import SimpleNamespace

    sig = SimpleNamespace(entries=[False, False], exits=[False, True], short_entries=[False, True], short_exits=[False, False])
    assert classify_signal(sig, 1, "long") == "exit"
    assert classify_signal(sig, 1, "short") == "short_entry"
    assert classify_signal(sig, 1, "both") == "short_entry"
    bull = SimpleNamespace(entries=[True], exits=[False], short_entries=[False], short_exits=[True])
    assert classify_signal(bull, 0, "long") == "long_entry"
    assert classify_signal(bull, 0, "short") == "exit"
