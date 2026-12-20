from __future__ import annotations

import pytest
from fastapi.testclient import TestClient

from backaxis.api import create_app


@pytest.fixture
def client(store, market_data):
    return TestClient(create_app(store=store, market_data=market_data))


BASE = {"symbol": "AAPL", "timeframe": "1d", "start": "2016-01-01", "end": "2020-12-31", "strategy": "ma_cross"}


def test_health_and_strategies(client):
    assert client.get("/api/health").json()["status"] == "ok"
    ids = [s["id"] for s in client.get("/api/strategies").json()]
    assert {"ma_cross", "rsi_reversion", "bollinger", "macd", "donchian"} <= set(ids)


def test_backtest_payload(client):
    r = client.post("/api/backtest", json=BASE | {"params": {"fast": 10, "slow": 40}, "stop_loss_pct": 8})
    assert r.status_code == 200, r.text
    body = r.json()
    n = len(body["candles"]["t"])
    assert n > 1000
    assert len(body["equity"]) == len(body["benchmark"]) == len(body["drawdown"]) == n
    m = body["metrics"]
    for key in ("total_return_pct", "cagr_pct", "benchmark_return_pct", "alpha_pct", "max_drawdown_pct",
                "sharpe", "sortino", "win_rate_pct", "profit_factor", "total_trades", "avg_duration_days"):
        assert key in m
    assert m["total_trades"] == len(body["trades"]) > 0
    assert body["log"] and body["overlays"]


def test_backtest_errors(client):
    r = client.post("/api/backtest", json=BASE | {"params": {"fast": 60, "slow": 20}})
    assert r.status_code == 400
    r = client.post("/api/backtest", json=BASE | {"strategy": "nope"})
    assert r.status_code == 400
    r = client.post("/api/backtest", json=BASE | {"timeframe": "3m"})
    assert r.status_code == 422


def test_compare(client):
    runs = [BASE | {"strategy": s} for s in ("ma_cross", "macd", "donchian")]
    body = client.post("/api/compare", json={"runs": runs}).json()
    assert len(body["runs"]) == 3 and all(r["ok"] for r in body["runs"])
    assert {"s0", "s1", "s2"} <= set(body["series"][-1].keys())


def test_optimize_grid(client):
    req = {"base": BASE, "x": {"key": "fast", "start": 5, "stop": 30, "step": 5},
           "y": {"key": "slow", "start": 20, "stop": 80, "step": 10}, "metric": "sharpe"}
    body = client.post("/api/optimize", json=req).json()
    assert body["combinations"] == 6 * 7
    invalid = [c for c in body["cells"] if not c["valid"]]
    assert all(c["x"] >= c["y"] for c in invalid)  # fast >= slow is rejected
    assert body["best"]["valid"]


def test_settings_and_saved_backtests(client):
    s = client.put("/api/settings", json={"initial_capital": 25000, "unknown": 1}).json()
    assert s["initial_capital"] == 25000 and "unknown" not in s
    saved = client.post("/api/backtests", json={"name": "test", "request": BASE, "summary": {"x": 1}}).json()
    assert client.get(f"/api/backtests/{saved['id']}").json()["name"] == "test"
    assert len(client.get("/api/backtests").json()) == 1
    assert client.delete(f"/api/backtests/{saved['id']}").json()["ok"]


def test_cache_endpoints(client):
    client.post("/api/backtest", json=BASE)
    cache = client.get("/api/cache").json()
    assert cache["series"][0]["symbol"] == "AAPL"
    assert client.get("/api/symbols/search", params={"q": "aap", "online": False}).json()[0]["cached"]
    client.delete("/api/cache/series", params={"symbol": "AAPL", "timeframe": "1d"})
    assert client.get("/api/cache").json()["series"] == []


def test_engine_messages_follow_accept_language(client):
    es = {"Accept-Language": "es"}
    body = client.post("/api/backtest", json=BASE, headers=es).json()
    assert any("velas listas" in e["msg"] for e in body["log"])
    err = client.post("/api/backtest", json=BASE | {"params": {"fast": 60, "slow": 20}}, headers=es).json()
    assert err["detail"] == "El periodo rápido debe ser menor que el lento"
    en = client.post("/api/backtest", json=BASE | {"params": {"fast": 60, "slow": 20}}).json()
    assert en["detail"] == "Fast period must be shorter than slow period"
    opt = client.post(
        "/api/optimize",
        json={"base": BASE, "x": {"key": "fast", "start": 5, "stop": 10, "step": 5}, "metric": "sharpe"},
        headers=es,
    ).json()
    assert opt["mode"] == "secuencial"


def test_pro_endpoints(client):
    spec = {
        "long_entry": {"type": "group", "op": "and", "rules": [{"type": "rule", "left": {"kind": "indicator", "name": "rsi"}, "cmp": "crosses_above", "right": {"kind": "number", "value": 30}}]},
        "long_exit": {"type": "group", "op": "or", "rules": [{"type": "rule", "left": {"kind": "indicator", "name": "rsi"}, "cmp": "gt", "right": {"kind": "number", "value": 70}}]},
    }
    sid = client.post("/api/custom-strategies", json={"name": "RSI", "spec": spec}).json()["id"]
    assert any(s["id"] == f"custom:{sid}" for s in client.get("/api/strategies").json())
    bt = client.post("/api/backtest", json=BASE | {"strategy": f"custom:{sid}", "direction": "both", "stop_atr": 2, "oos_mode": "ratio"}).json()
    assert bt["engine"] == "events" and bt["split"] and bt["analytics"]["monthly"]
    assert client.post("/api/custom-strategies", json={"name": "bad", "spec": {"long_entry": {"type": "group", "rules": []}}}).status_code == 422
    ind = client.post("/api/indicators", json={"symbol": "AAPL", "start": "2018-01-01", "end": "2019-01-01", "items": [{"type": "keltner"}, {"type": "stochastic"}]}).json()
    assert ind["overlays"][0]["band"] and ind["oscillators"][0]["levels"] == [20, 80]
    assert client.get("/api/assets/profile", params={"symbol": "EURUSD=X"}).json()["price_decimals"] == 5
    wid = client.post("/api/watchlists", json={"name": "Core", "symbols": ["AAPL", "MSFT"]}).json()["id"]
    assert all(r["ok"] for r in client.post(f"/api/watchlists/{wid}/refresh", params={"start": "2019-01-01"}).json()["results"])
    snap = client.post("/api/backtests", json={"name": "s", "request": BASE, "summary": {}, "tags": ["a"], "curve": [[1, 100]]}).json()["id"]
    assert client.patch(f"/api/backtests/{snap}", json={"notes": "n"}).json()["ok"]
    backup = client.get("/api/backup").json()
    assert client.post("/api/restore", json={"data": backup, "replace": True}).json()["watchlists"] == 1
    pf = client.post("/api/portfolio", json={"symbols": ["AAPL", "MSFT"], "start": "2016-01-01", "end": "2020-12-31", "benchmark": None}).json()
    assert len(pf["components"]) == 2


def test_run_cache_by_reference(client):
    """Pop-out windows fetch a run by reference instead of receiving the full payload."""
    from backaxis.api import RUN_CACHE_SIZE

    first = client.post("/api/backtest", json=BASE).json()
    ref = first["run_ref"]
    fetched = client.get(f"/api/runs/{ref}")
    assert fetched.status_code == 200
    assert fetched.json()["equity"] == first["equity"]
    assert fetched.json()["run_ref"] == ref

    # Only the most recent runs are kept.
    for _ in range(RUN_CACHE_SIZE):
        client.post("/api/backtest", json=BASE)
    assert client.get(f"/api/runs/{ref}").status_code == 404
    assert client.get("/api/runs/unknown", headers={"Accept-Language": "es"}).json()["detail"] == "Ejecución no encontrada"
