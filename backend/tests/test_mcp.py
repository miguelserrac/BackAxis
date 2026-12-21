"""MCP server: tool validation, limits, HTTP exposure rules and the stdio entry point."""

from __future__ import annotations

import asyncio
import json
import os
import subprocess
import sys
from pathlib import Path

import pytest
from fastapi.testclient import TestClient

from backaxis.api import create_app
from backaxis.data import DataError
from backaxis.mcp_service import McpLimits, McpService, ToolInputError
from backaxis.mcp_settings import McpSettingsStore
from backaxis.notify import EventHub
from backaxis.runs import RunStore

BASE = {"symbol": "AAPL", "start": "2016-01-01", "end": "2020-12-31"}
H = {"Accept": "application/json, text/event-stream", "Content-Type": "application/json"}
PROTO = {"MCP-Protocol-Version": "2025-06-18"}
INIT = {
    "jsonrpc": "2.0",
    "id": 1,
    "method": "initialize",
    "params": {"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "pytest", "version": "1"}},
}
BACKEND = Path(__file__).resolve().parent.parent


class FakeHub:
    def __init__(self) -> None:
        self.events: list[tuple[str, dict]] = []
        self.subscribers = 1

    def publish(self, event: str, data: dict) -> None:
        self.events.append((event, data))


@pytest.fixture
def service(store, market_data) -> McpService:
    return McpService(lambda: market_data, lambda: store, RunStore())


def call(client: TestClient, name: str, arguments: dict, rid: int = 10) -> dict:
    body = {"jsonrpc": "2.0", "id": rid, "method": "tools/call", "params": {"name": name, "arguments": arguments}}
    r = client.post("/mcp", json=body, headers=H | PROTO)
    assert r.status_code == 200, r.text
    return r.json()["result"]


# ------------------------------------------------------------------ catalogue
def test_list_strategies_describes_params_and_presets(service):
    out = service.list_strategies()
    by_id = {s["id"]: s for s in out["strategies"]}
    assert {"ma_cross", "rsi_reversion", "bollinger", "macd", "donchian"} <= set(by_id)
    fast = next(p for p in by_id["ma_cross"]["params"] if p["key"] == "fast")
    assert fast["type"] == "int" and "min" in fast and "max" in fast and "default" in fast
    ma_type = next(p for p in by_id["ma_cross"]["params"] if p["key"] == "ma_type")
    assert ma_type["type"] == "choice" and "SMA" in ma_type["options"]
    assert {p["id"] for p in out["presets"]} == {"conservative", "balanced", "momentum", "crypto_spot", "crypto_perp", "intraday"}
    assert "1d" in out["timeframes"] and "sharpe" in out["rank_metrics"]


def test_list_cached_tickers_and_summary_use_cache_first(service, fake_fetcher):
    assert service.list_cached_tickers()["count"] == 0
    first = service.get_market_data_summary("AAPL", "1d", "2018-01-01", "2020-12-31")
    calls = len(fake_fetcher.calls)
    assert first["from_cache"] is False and first["bars"] > 500
    assert first["asset"]["asset_class"] == "equity" and first["volatility_ann_pct"] > 0
    assert "candles" not in first  # summaries never carry raw history
    again = service.get_market_data_summary("AAPL", "1d", "2018-06-01", "2020-06-30")
    assert again["from_cache"] is True and len(fake_fetcher.calls) == calls
    listed = service.list_cached_tickers()
    assert listed["count"] == 1 and listed["series"][0]["symbol"] == "AAPL"
    assert service.list_cached_tickers("msft")["count"] == 0


# ----------------------------------------------------------------- validation
@pytest.mark.parametrize(
    "args, message",
    [
        ({"symbol": "AA PL; rm"}, "Invalid symbol"),
        ({"symbol": ""}, "Invalid symbol"),
        ({"timeframe": "3m"}, "Unsupported timeframe"),
        ({"start": "01/02/2020"}, "ISO date"),
        ({"start": "2020-02-30"}, "not a valid date"),
        ({"start": "2021-01-01", "end": "2020-01-01"}, "start must be before end"),
        ({"strategy": "nope"}, "Unknown strategy"),
        ({"params": {"speed": 3}}, "Unknown parameter"),
        ({"params": {"fast": 0}}, "must be >="),
        ({"params": {"fast": 10.5}}, "must be an integer"),
        ({"params": {"fast": "ten"}}, "must be a number"),
        ({"params": {"ma_type": "WMA"}}, "must be one of"),
        ({"params": {"fast": 60, "slow": 20}}, "Fast period must be shorter"),
        ({"preset": "yolo"}, "Unknown preset"),
        ({"advanced": {"custom_spec": {}}}, "reserved"),
        ({"advanced": {"exec": "import os"}}, "Unknown or reserved"),
        ({"advanced": {"max_leverage": 500}}, "max_leverage"),
        ({"commission_pct": -1}, "commission_pct"),
    ],
)
def test_run_backtest_rejects_invalid_input(service, args, message):
    with pytest.raises(ToolInputError, match=message):
        service.run_backtest(**(BASE | {"strategy": "ma_cross"} | args))


def test_run_backtest_uses_real_engine(service):
    out = service.run_backtest(**BASE, strategy="ma_cross", params={"fast": 10, "slow": 40}, stop_loss_pct=8, oos_ratio=0.3)
    assert out["run_id"] and out["strategy"]["id"] == "ma_cross"
    assert out["params"]["fast"] == 10 and out["settings"]["stop_loss_pct"] == 8
    assert out["metrics"]["total_trades"] == out["trades_summary"]["total"] > 0
    assert out["split"]["is"] and out["split"]["oos"]
    assert all({"code", "message"} <= set(w) for w in out["validation_warnings"])
    assert "candles" not in out and len(json.dumps(out)) < 20_000  # compact answer
    assert service.runs.meta(out["run_id"])["source"] == "mcp"
    stored = service.runs.get(out["run_id"])
    assert len(stored["candles"]["t"]) == out["period"]["bars"]  # the full run stays available to the UI


def test_preset_then_explicit_fields(service):
    out = service.run_backtest(**BASE, preset="balanced", commission_pct=0.2)
    assert out["settings"]["sizing"] == "vol_target" and out["settings"]["stop_atr"] == 2.5
    assert out["settings"]["commission_pct"] == 0.2  # explicit field wins over the preset


def test_short_and_both_directions(service):
    out = service.run_backtest(**BASE, direction="both", params={"fast": 10, "slow": 40})
    s = out["trades_summary"]
    assert s["long"] > 0 and s["short"] > 0


def test_run_id_reuses_settings(service):
    first = service.run_backtest(**BASE, params={"fast": 12, "slow": 48}, trailing_stop_pct=5)
    second = service.run_backtest(run_id=first["run_id"], commission_pct=0.3)
    assert second["params"]["fast"] == 12 and second["settings"]["trailing_stop_pct"] == 5
    assert second["settings"]["commission_pct"] == 0.3
    with pytest.raises(ToolInputError, match="not found"):
        service.run_backtest(run_id="missing")


# ------------------------------------------------------------------ trade log
def test_trade_log_pagination_and_filters(service):
    with pytest.raises(ToolInputError, match="No backtest"):
        service.get_trade_log()
    run = service.run_backtest(**BASE, direction="both", params={"fast": 10, "slow": 40})
    total = run["trades_summary"]["total"]
    page = service.get_trade_log(page_size=5)
    assert page["run_id"] == run["run_id"] and page["total"] == total and len(page["trades"]) == 5
    assert page["pages"] == -(-total // 5)
    wins = service.get_trade_log(run["run_id"], filter="wins", page_size=200)
    assert wins["total"] == run["trades_summary"]["wins"] and all(t["pnl"] > 0 for t in wins["trades"])
    shorts = service.get_trade_log(run["run_id"], filter="short", page_size=200)
    assert all(t["side"] == "short" for t in shorts["trades"])
    by_pnl = service.get_trade_log(run["run_id"], sort="pnl", page_size=200)["trades"]
    assert [t["pnl"] for t in by_pnl] == sorted((t["pnl"] for t in by_pnl), reverse=True)
    assert len(service.get_trade_log(page_size=10_000)["trades"]) <= 200  # page size is capped
    with pytest.raises(ToolInputError):
        service.get_trade_log(filter="everything")
    with pytest.raises(ToolInputError, match="not found"):
        service.get_trade_log("nope")


# ------------------------------------------------------- compare / optimize
def test_compare_strategies_ranks_and_limits(service):
    out = service.compare_strategies(
        symbol="AAPL", strategies=[{"strategy": "ma_cross"}, {"strategy": "macd"}, {"strategy": "donchian"}],
        rank_by="total_return_pct", start=BASE["start"], end=BASE["end"],
    )
    values = [r["total_return_pct"] for r in out["rows"]]
    assert len(values) == 3 and values == sorted(values, reverse=True) and out["rows"][0]["rank"] == 1
    multi = service.compare_strategies(symbols=["AAPL", "MSFT"], strategies=[{"strategy": "ma_cross"}], start=BASE["start"])
    assert {r["symbol"] for r in multi["rows"]} == {"AAPL", "MSFT"}
    with pytest.raises(ToolInputError, match="Too many runs"):
        service.compare_strategies(symbols=["A", "B", "C"], strategies=[{"strategy": "ma_cross"}, {"strategy": "macd"}, {"strategy": "rsi_reversion"}])
    with pytest.raises(ToolInputError, match="rank_by"):
        service.compare_strategies(symbol="AAPL", rank_by="luck")
    with pytest.raises(ToolInputError, match="Unknown parameter"):
        service.compare_strategies(symbol="AAPL", strategies=[{"strategy": "ma_cross", "params": {"bogus": 1}}])


def test_optimize_returns_top_and_overfitting_warnings(service):
    out = service.optimize_parameters(
        **BASE, strategy="ma_cross", x={"key": "fast", "start": 5, "stop": 25, "step": 5},
        y={"key": "slow", "start": 40, "stop": 100, "step": 20}, metric="sharpe", top_n=3,
    )
    assert out["combinations"] == 5 * 4 and len(out["top"]) == 3
    assert out["ranking"] == "in-sample" and "oos" in out["top"][0]  # anti-overfitting split by default
    sharpe = [t["is"]["sharpe"] for t in out["top"]]
    assert sharpe == sorted(sharpe, reverse=True)
    assert isinstance(out["warnings"], list) and out["warnings"]


def test_optimize_limits_prevent_huge_grids(service):
    with pytest.raises(ToolInputError, match="Grid too large"):
        service.optimize_parameters(**BASE, strategy="ma_cross", x={"key": "fast", "start": 2, "stop": 100, "step": 1},
                                    y={"key": "slow", "start": 10, "stop": 300, "step": 5})
    with pytest.raises(ToolInputError, match="too many values"):
        service.optimize_parameters(**BASE, strategy="ma_cross", x={"key": "fast", "start": 2, "stop": 1e7, "step": 1})
    with pytest.raises(ToolInputError, match="not numeric"):
        service.optimize_parameters(**BASE, strategy="ma_cross", x={"key": "ma_type", "start": 1, "stop": 2, "step": 1})
    with pytest.raises(ToolInputError, match="within"):
        service.optimize_parameters(**BASE, strategy="ma_cross", x={"key": "fast", "start": -50, "stop": 10, "step": 5})
    with pytest.raises(ToolInputError, match="different"):
        service.optimize_parameters(**BASE, strategy="ma_cross", x={"key": "fast", "start": 5, "stop": 10, "step": 5},
                                    y={"key": "fast", "start": 5, "stop": 10, "step": 5})


def test_custom_limits_are_respected(store, market_data):
    tight = McpService(lambda: market_data, lambda: store, RunStore(), limits=McpLimits(max_combinations=10))
    with pytest.raises(ToolInputError, match="limit is 10"):
        tight.optimize_parameters(**BASE, strategy="ma_cross", x={"key": "fast", "start": 5, "stop": 30, "step": 5},
                                  y={"key": "slow", "start": 40, "stop": 60, "step": 10})


# ------------------------------------------------------ validation suites
def test_monte_carlo_limits_and_result(service):
    with pytest.raises(ToolInputError, match="iterations"):
        service.run_monte_carlo(**BASE, iterations=50_000)
    run = service.run_backtest(**BASE, params={"fast": 10, "slow": 40})
    out = service.run_monte_carlo(run_id=run["run_id"], iterations=200, seed=1)
    assert out["iterations"] == 200 and 0 <= out["prob_ruin_pct"] <= 100
    assert {"p5", "p50", "p95"} <= set(out["final_return_pct"]) and "hist" not in out["final_return_pct"]


def test_walk_forward_limits_and_result(service):
    x = {"key": "fast", "start": 5, "stop": 20, "step": 5}
    with pytest.raises(ToolInputError, match="folds"):
        service.run_walk_forward(**BASE, strategy="ma_cross", x=x, folds=50)
    with pytest.raises(ToolInputError, match="Walk-forward too large"):
        service.run_walk_forward(**BASE, strategy="ma_cross", folds=10, x={"key": "fast", "start": 2, "stop": 31, "step": 1},
                                 y={"key": "slow", "start": 50, "stop": 90, "step": 10})  # 150 combos x 10 folds
    out = service.run_walk_forward(**BASE, strategy="ma_cross", x=x, folds=3)
    assert out["folds"] and "wfe_pct" in out and out["folds"][0]["test"][0].startswith("20")


def test_portfolio_limits_and_result(service):
    with pytest.raises(ToolInputError, match="Too many symbols"):
        service.run_portfolio_backtest(symbols=[f"S{i}" for i in range(11)])
    with pytest.raises(ToolInputError, match="one value per symbol"):
        service.run_portfolio_backtest(symbols=["AAPL", "MSFT"], weights=[1.0])
    out = service.run_portfolio_backtest(symbols=["AAPL", "MSFT"], start=BASE["start"], end=BASE["end"], benchmark=None)
    assert len(out["components"]) == 2 and len(out["correlation"]) == 2 and "total_return_pct" in out["metrics"]
    # A repeated ticker keeps its weights (merged) and is reported instead of resetting to equal weights.
    dup = service.run_portfolio_backtest(symbols=["AAPL", "MSFT", "aapl"], weights=[10, 80, 10], rebalance="none",
                                         start=BASE["start"], end=BASE["end"], benchmark=None)
    assert dup["symbols"] == ["AAPL", "MSFT"]
    assert [round(c["avg_weight_pct"]) for c in dup["components"]] == [20, 80]
    assert any("AAPL" in w for w in dup["warnings"])


# ------------------------------------------------- downloads and concurrency
def test_download_budget_limits_network_requests(store, fake_fetcher, market_data):
    svc = McpService(lambda: market_data, lambda: store, RunStore(), limits=McpLimits(downloads_per_window=1))
    svc.get_market_data_summary("AAPL", "1d", "2019-01-01", "2020-01-01")
    with pytest.raises(DataError, match="Download limit reached"):
        svc.get_market_data_summary("MSFT", "1d", "2019-01-01", "2020-01-01")
    # Cache hits are free, and the desktop UI path has no budget at all.
    svc.get_market_data_summary("AAPL", "1d", "2019-03-01", "2019-12-01")
    market_data.get_candles("MSFT", "1d", "2019-01-01", "2020-01-01")
    assert svc.budget.remaining() == 0


def test_concurrent_heavy_jobs_are_bounded(store, market_data):
    svc = McpService(lambda: market_data, lambda: store, RunStore(), limits=McpLimits(max_concurrent_jobs=1))
    assert svc._jobs.acquire(timeout=1)
    try:
        with pytest.raises(ToolInputError, match="busy"):
            svc.run_backtest(**BASE)
    finally:
        svc._jobs.release()
    assert svc.run_backtest(**BASE)["run_id"]


def test_live_sync_announces_runs(store, market_data):
    hub = FakeHub()
    live = {"on": False}
    svc = McpService(lambda: market_data, lambda: store, RunStore(), hub=hub, live_sync=lambda: live["on"])
    out = svc.run_backtest(**BASE)
    assert out["shown_in_app"] is False and not [e for e in hub.events if e[0] == "mcp_run"]
    live["on"] = True
    out = svc.run_backtest(**BASE)
    runs = [d for e, d in hub.events if e == "mcp_run"]
    assert out["shown_in_app"] is True and runs[-1]["run_ref"] == out["run_id"] and runs[-1]["symbol"] == "AAPL"


def test_event_hub_streams_to_subscribers():
    async def scenario() -> list[str]:
        hub = EventHub()
        stream = hub.stream()
        frames = [await stream.__anext__()]
        assert hub.subscribers == 1
        hub.publish("mcp_run", {"run_ref": "abc"})
        frames.append(await asyncio.wait_for(stream.__anext__(), 2))
        await stream.aclose()
        assert hub.subscribers == 0
        return frames

    frames = asyncio.run(scenario())
    assert frames[1] == 'event: mcp_run\ndata: {"run_ref":"abc"}\n\n'


# ----------------------------------------------------------------- settings
def test_settings_store_persists_and_validates(tmp_path):
    path = tmp_path / "mcp.json"
    s = McpSettingsStore(path)
    assert s.get().enabled is False and s.get().port == 8765
    s.update({"enabled": True, "port": 9123, "require_token": True})
    reloaded = McpSettingsStore(path).get()
    assert reloaded.enabled and reloaded.port == 9123 and len(reloaded.token) >= 24
    assert s.check_token(reloaded.token) and not s.check_token("wrong") and not s.check_token(None)
    old = reloaded.token
    assert s.regenerate_token().token != old
    with pytest.raises(ValueError):
        s.update({"port": 80})
    path.write_text("{not json")
    assert McpSettingsStore(path).get().enabled is False  # corrupt file falls back to safe defaults


# --------------------------------------------------------------- HTTP rules
@pytest.fixture
def app(store, market_data, tmp_path):
    return create_app(store=store, market_data=market_data, mcp_settings_path=tmp_path / "mcp.json", port=8765)


@pytest.fixture
def client(app):
    with TestClient(app, base_url="http://127.0.0.1:8765", client=("127.0.0.1", 50123)) as c:
        yield c


def test_mcp_endpoint_hidden_while_disabled(client):
    assert client.get("/api/mcp/status").json()["enabled"] is False
    assert client.post("/mcp", json=INIT, headers=H).status_code == 404


def test_mcp_endpoint_end_to_end(client):
    status = client.put("/api/mcp/settings", json={"enabled": True}).json()
    assert status["running"] and status["url"] == "http://127.0.0.1:8765/mcp"
    r = client.post("/mcp", json=INIT, headers=H)
    assert r.status_code == 200 and r.json()["result"]["serverInfo"]["name"] == "backaxis"
    tools = client.post("/mcp", json={"jsonrpc": "2.0", "id": 2, "method": "tools/list", "params": {}}, headers=H | PROTO).json()
    names = {t["name"] for t in tools["result"]["tools"]}
    assert names == {"list_strategies", "list_cached_tickers", "get_market_data_summary", "run_backtest", "compare_strategies",
                     "optimize_parameters", "get_trade_log", "run_monte_carlo", "run_walk_forward", "run_portfolio_backtest",
                     "run_signal_scanner"}
    run = call(client, "run_backtest", BASE | {"params": {"fast": 10, "slow": 40}})
    assert not run.get("isError") and run["structuredContent"]["metrics"]["total_trades"] > 0
    run_id = run["structuredContent"]["run_id"]
    assert client.get(f"/api/runs/{run_id}").status_code == 200  # the UI can load the MCP run
    log = call(client, "get_trade_log", {"run_id": run_id, "page_size": 3})
    assert len(log["structuredContent"]["trades"]) == 3
    bad = call(client, "run_backtest", BASE | {"params": {"fast": 60, "slow": 20}})
    assert bad["isError"] and "Fast period" in bad["content"][0]["text"]
    schema_err = call(client, "run_backtest", {"symbol": "AAPL", "timeframe": "2m"})
    assert schema_err["isError"]
    huge = call(client, "run_monte_carlo", {"symbol": "AAPL", "iterations": 100_000})
    assert huge["isError"]
    assert client.get("/api/mcp/status").json()["activity"]["calls"] >= 3

    client.put("/api/mcp/settings", json={"enabled": False})
    assert client.post("/mcp", json=INIT, headers=H).status_code == 404  # disabled live, no restart


def test_mcp_endpoint_rejects_remote_clients_and_foreign_hosts(app):
    with TestClient(app, base_url="http://127.0.0.1:8765", client=("192.168.1.20", 40000)) as remote:
        remote.put("/api/mcp/settings", json={"enabled": True})
        assert remote.post("/mcp", json=INIT, headers=H).status_code == 403
    with TestClient(app, base_url="http://127.0.0.1:8765", client=("127.0.0.1", 40001)) as local:
        r = local.post("/mcp", json=INIT, headers=H | {"Host": "attacker.example:8765"})
        assert r.status_code in (403, 421)  # DNS-rebinding protection


def test_mcp_bearer_token(client):
    status = client.put("/api/mcp/settings", json={"enabled": True, "require_token": True}).json()
    token = status["token"]
    assert token
    r = client.post("/mcp", json=INIT, headers=H)
    assert r.status_code == 401 and r.headers["www-authenticate"].startswith("Bearer")
    assert client.post("/mcp", json=INIT, headers=H | {"Authorization": "Bearer nope"}).status_code == 401
    assert client.post("/mcp", json=INIT, headers=H | {"Authorization": f"Bearer {token}"}).status_code == 200
    new = client.post("/api/mcp/token").json()["token"]
    assert new != token
    assert client.post("/mcp", json=INIT, headers=H | {"Authorization": f"Bearer {token}"}).status_code == 401


def test_status_exposes_connection_snippets(client, store):
    status = client.put("/api/mcp/settings", json={"port": 9100, "live_sync": False, "sync_target": "focused"}).json()
    assert status["port"] == 8765 and status["configured_port"] == 9100 and status["port_matches"] is False
    assert status["live_sync"] is False and status["sync_target"] == "focused" and status["token"] is None
    stdio = status["stdio"]
    assert "--mcp" in stdio["args"] and stdio["args"][-1] == str(Path(store.path).parent)
    assert client.put("/api/mcp/settings", json={"port": 22}).status_code == 422
    assert client.put("/api/mcp/settings", json={"token": "chosen"}).status_code == 200  # ignored field
    assert client.get("/api/mcp/status").json()["require_token"] is False


def test_existing_api_unchanged_without_lifespan(store, market_data, tmp_path):
    plain = TestClient(create_app(store=store, market_data=market_data, mcp_settings_path=tmp_path / "m.json"))
    r = plain.post("/api/backtest", json=BASE | {"strategy": "ma_cross"})
    assert r.status_code == 200 and plain.get(f"/api/runs/{r.json()['run_ref']}").status_code == 200


# -------------------------------------------------------------- entry point
def test_engine_refuses_non_loopback_host():
    from backaxis.server import main

    with pytest.raises(SystemExit):
        main(["--host", "0.0.0.0", "--port", "9999"])


def test_stdio_mode_serves_tools(tmp_path):
    env = os.environ | {"PYTHONPATH": str(BACKEND)}
    proc = subprocess.Popen(
        [sys.executable, "-m", "backaxis", "--mcp", "--data-dir", str(tmp_path), "--log-level", "warning"],
        stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE, cwd=tmp_path, env=env,
    )
    try:
        def rpc(msg: dict) -> dict | None:
            proc.stdin.write((json.dumps(msg) + "\n").encode())
            proc.stdin.flush()
            if "id" not in msg:
                return None
            line = proc.stdout.readline()
            assert line, proc.stderr.read().decode()[-2000:]
            return json.loads(line)

        init = rpc(INIT)
        assert init["result"]["serverInfo"]["name"] == "backaxis"
        rpc({"jsonrpc": "2.0", "method": "notifications/initialized"})
        tools = rpc({"jsonrpc": "2.0", "id": 2, "method": "tools/list", "params": {}})
        assert "run_backtest" in {t["name"] for t in tools["result"]["tools"]}
        cached = rpc({"jsonrpc": "2.0", "id": 3, "method": "tools/call", "params": {"name": "list_cached_tickers", "arguments": {}}})
        assert cached["result"]["structuredContent"]["count"] == 0
        assert (tmp_path / "backaxis_cache.db").exists()  # uses the data directory it was given
    finally:
        proc.stdin.close()
        try:
            proc.wait(timeout=15)
        except subprocess.TimeoutExpired:
            proc.kill()


def test_imported_csv_outside_requested_range_is_a_clear_error(service, market_data):
    rows = "\n".join(f"2020-01-{d:02d},1,2,0.5,1.5,10" for d in range(1, 29))
    info = market_data.import_csv("tiny.csv", "Date,Open,High,Low,Close,Volume\n" + rows)
    with pytest.raises(DataError, match="No data"):
        service.get_market_data_summary(info["symbol"], "1d", "2023-01-01", "2023-06-01")
    assert service.get_market_data_summary(info["symbol"], "1d", "2020-01-01", "2020-02-01")["bars"] == 28
