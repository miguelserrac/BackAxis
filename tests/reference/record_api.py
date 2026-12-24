"""Records a session with the Python HTTP API and its MCP server: every route, every tool, and the
usual mistakes. The Rust server replays the same requests in the same order.

Each step holds the request and the answer. `save` names values of an answer that later requests use
as `{name}`: run references and tokens, which are random.
"""

from __future__ import annotations

import io
import json
import os
import tempfile
import zipfile
from pathlib import Path

TMP = Path(tempfile.mkdtemp(prefix="backaxis-api-"))
os.environ["BACKAXIS_DATA_DIR"] = str(TMP)

import common  # noqa: E402
from fastapi.testclient import TestClient  # noqa: E402

from backaxis import api  # noqa: E402
from backaxis.data import MarketData, Store  # noqa: E402

HEADERS = ("content-type", "content-disposition", "cache-control", "x-accel-buffering", "www-authenticate", "allow",
           "access-control-allow-origin", "access-control-allow-methods", "access-control-allow-headers", "vary",
           "access-control-max-age", "content-encoding")
ES = {"Accept-Language": "es-ES,es;q=0.9,en;q=0.8"}
BT = {"symbol": "AAPL", "timeframe": "1d", "start": "2017-01-01", "end": "2018-06-30", "strategy": "ma_cross",
      "params": {"fast": 10, "slow": 30}}
X = {"key": "fast", "start": 5, "stop": 20, "step": 5}
Y = {"key": "slow", "start": 30, "stop": 60, "step": 15}
RULE = {"type": "rule", "left": {"kind": "indicator", "name": "rsi"}, "cmp": "crosses_above",
        "right": {"kind": "number", "value": 30}}
SPEC = {"long_entry": {"type": "group", "op": "and", "rules": [RULE]},
        "long_exit": {"type": "group", "op": "or", "rules": [RULE | {"cmp": "gt", "right": {"kind": "number", "value": 70}}]}}
CSV = "Date,Open,High,Low,Close,Volume\n" + "\n".join(f"2020-01-{d:02d},{d},{d + 2},{d - 0.5},{d + 1},10" for d in range(1, 29))
PAPER = {"symbol": "spy ", "strategy": "ma_cross", "signal_price": 400, "entry_price": 401, "quantity": 2,
         "entry_time": 1_600_000_000, "notes": "=HYPERLINK(\"x\")", "source": "scanner"}
ONLINE = [{"symbol": "ZZZT", "name": "Zeta Tech", "type": "EQUITY"}, {"symbol": "AAPL", "name": "Apple", "type": "EQUITY"}]


class Session:
    def __init__(self, client: TestClient) -> None:
        self.client = client
        self.saved: dict[str, str] = {}
        self.steps: list[dict] = []

    def fill(self, v):
        text = json.dumps(v)
        for k, s in self.saved.items():
            text = text.replace("{" + k + "}", s)
        return json.loads(text)

    def __call__(self, method: str, path: str, body=None, *, raw: str | None = None, headers: dict | None = None,
                 save: dict | None = None) -> None:
        step = {"method": method, "path": path, "headers": headers or {}}
        kw: dict = {"headers": self.fill(headers or {})}
        if raw is not None:
            step["raw"] = raw
            kw["content"] = raw
        elif body is not None:
            step["body"] = body
            kw["json"] = self.fill(body)
        r = self.client.request(method, self.fill(path), **kw)
        out: dict = {"status": r.status_code, "headers": {k: r.headers[k] for k in HEADERS if k in r.headers}}
        kind = r.headers.get("content-type", "")
        if kind.startswith("application/json") and r.content:
            out["json"] = r.json()
        elif kind == "application/zip":
            z = zipfile.ZipFile(io.BytesIO(r.content))
            out["files"] = sorted(z.namelist())
        else:
            out["text"] = r.text
        for name, key in (save or {}).items():
            v = r.json()
            for part in key.split("."):
                v = v[part]
            self.saved[name] = v
        if save:
            step["save"] = save
        text = json.dumps(out, default=str)
        for k, s in self.saved.items():
            text = text.replace(s, "{" + k + "}")
        for path_, name in ((str(TMP), "{data}"), (str(api.__file__).rsplit("/", 2)[0], "{backend}")):
            text = text.replace(path_, name)
        self.steps.append(step | {"answer": json.loads(text)})


def api_session(do: Session) -> None:
    get, post, put, delete = (lambda p, *a, _m=m, **k: do(_m, p, *a, **k) for m in ("GET", "POST", "PUT", "DELETE"))
    # Basics and the shape of errors.
    get("/api/ping")
    get("/api/health")
    get("/api/nothing")
    post("/api/ping")
    get("/api/timeframes")
    get("/api/strategies")
    get("/api/strategies", headers=ES)
    get("/api/ping", headers={"Origin": "tauri://localhost"})
    get("/api/ping", headers={"Origin": "http://localhost:1420"})
    get("/api/ping", headers={"Origin": "https://evil.example"})
    preflight = {"Access-Control-Request-Method": "PUT", "Access-Control-Request-Headers": "content-type,x-extra"}
    do("OPTIONS", "/api/settings", headers={"Origin": "http://tauri.localhost"} | preflight)
    do("OPTIONS", "/api/settings", headers={"Origin": "https://evil.example"} | preflight)
    get("/api/timeframes", headers={"Accept-Encoding": "gzip"})
    get("/api/builder/catalog", headers={"Accept-Encoding": "gzip"})
    post("/api/backtest", raw="{not json", headers={"Content-Type": "application/json"})
    post("/api/backtest", raw="", headers={"Content-Type": "application/json"})
    post("/api/backtest", raw="[1, 2]", headers={"Content-Type": "application/json"})
    post("/api/backtest", raw="symbol=AAPL", headers={"Content-Type": "application/x-www-form-urlencoded"})
    post("/api/backtest", {})
    post("/api/backtest", BT | {"timeframe": "3m", "commission_pct": -1, "weekdays": ["x"]})
    # Assets and search.
    for s in ("AAPL", "EURUSD=X", "btc/usdt", "SAN.MC", "DEMO:INDEX", "^GSPC"):
        get(f"/api/assets/profile?symbol={s.replace('^', '%5E')}")
    get("/api/assets/profile")
    get("/api/assets/profile?symbol=")
    get("/api/assets/profile?symbol=" + "x" * 65)
    get("/api/symbols/search")
    get("/api/symbols/search?q=gold&online=false")
    get("/api/symbols/search?q=zeta")
    get("/api/symbols/search?q=zeta&online=0")
    get("/api/symbols/search?q=zeta&online=maybe")
    get("/api/symbols/search?q=" + "x" * 41)
    # Runs.
    post("/api/backtest", BT, save={"run1": "run_ref"})
    get("/api/runs/{run1}")
    get("/api/runs/unknown")
    get("/api/runs/unknown", headers=ES)
    post("/api/backtest", BT | {"direction": "both", "stop_atr": 2, "oos_mode": "ratio"}, headers=ES, save={"run2": "run_ref"})
    post("/api/backtest", BT | {"params": {"fast": 60, "slow": 20}})
    post("/api/backtest", BT | {"params": {"fast": 60, "slow": 20}}, headers=ES)
    post("/api/backtest", BT | {"strategy": "nope"})
    post("/api/backtest", BT | {"strategy": "user:missing"})
    post("/api/backtest", BT | {"strategy": "custom:99"})
    post("/api/backtest", BT | {"strategy": "custom:abc"})
    post("/api/backtest", BT | {"symbol": "NOPE"})
    post("/api/backtest", BT | {"symbol": "NOPE"}, headers=ES)
    post("/api/backtest", BT | {"start": "2018-01-01", "end": "2017-01-01"})
    post("/api/backtest", BT | {"start": "yesterday-ish"})
    post("/api/compare", {"runs": [BT, BT | {"strategy": "macd", "params": {}}, BT | {"strategy": "nope"}]})
    post("/api/optimize", {"base": BT, "x": X, "y": Y, "metric": "sharpe"})
    post("/api/optimize?job_id=opt-1", {"base": BT, "x": X}, headers=ES)
    post("/api/optimize?job_id=bad%20id", {"base": BT, "x": X})
    post("/api/optimize", {"base": BT, "x": X | {"key": "nope"}})
    post("/api/walkforward?job_id=wf-1", {"base": BT, "x": X, "folds": 3})
    post("/api/montecarlo?job_id=mc-1", {"base": BT, "iterations": 200, "seed": 7})
    post("/api/portfolio", {"symbols": ["AAPL", "MSFT"], "start": BT["start"], "end": BT["end"], "benchmark": None})
    post("/api/portfolio", {"symbols": []})
    post("/api/indicators", {"symbol": "AAPL", "start": "2018-01-01", "end": "2018-03-01", "items": [
        {"type": t} for t in ("sma", "ema", "bollinger", "donchian", "keltner", "vwap", "supertrend", "atr_bands", "rsi",
                              "macd", "stochastic", "adx")]})
    post("/api/indicators", {"symbol": "AAPL", "start": "2018-01-01", "end": "2018-02-01", "items": [
        {"type": "atr", "params": {"period": "5"}}, {"type": "nope"}, {"type": "sma", "params": {"period": 7.6}}]})
    # Jobs.
    get("/api/jobs")
    get("/api/jobs/opt-1")
    get("/api/jobs/nope")
    post("/api/jobs/later/cancel")
    get("/api/jobs/later")
    post("/api/montecarlo?job_id=later", {"base": BT, "iterations": 200})
    post("/api/jobs/later2/cancel")
    post("/api/montecarlo?job_id=later2", {"base": BT, "iterations": 200}, headers=ES)
    get("/api/jobs/later")
    post("/api/optimize?job_id=wrong", {"base": BT | {"symbol": "NOPE"}, "x": X})
    get("/api/jobs/wrong")
    post("/api/jobs/" + "x" * 65 + "/cancel")
    # Snapshots.
    get("/api/backtests")
    post("/api/backtests", {"name": "First", "request": BT, "summary": {"sharpe": 1.5, "note": "ñ"}, "tags": ["a", "b"],
                            "notes": "hello", "curve": [[1, 100], [2, 101.5]], "repro": {"data": {
                                "data_hash": "sha256:0", "symbol": "AAPL", "timeframe": "1d", "adjustment": "total_return",
                                "bars": 3, "start": 1_500_000_000, "end": 1_510_000_000}}})
    post("/api/backtests", {"name": "Second", "request": BT})
    post("/api/backtests", {"name": "", "request": {"symbol": ""}, "curve": [["x"]]})
    get("/api/backtests")
    get("/api/backtests?with_curve=true")
    get("/api/backtests/1")
    get("/api/backtests/99")
    get("/api/backtests/abc")
    get("/api/backtests/data-check")
    do("PATCH", "/api/backtests/1", {"notes": "edited", "tags": ["c"]})
    do("PATCH", "/api/backtests/1", {})
    do("PATCH", "/api/backtests/99", {"name": "x"})
    do("PATCH", "/api/backtests/1", {"name": ""})
    get("/api/backtests/1")
    delete("/api/backtests/2")
    delete("/api/backtests/2", headers=ES)
    # Strategy Builder.
    get("/api/builder/catalog")
    post("/api/builder/validate", SPEC)
    post("/api/builder/validate", {"long_entry": {"type": "group", "rules": []}})
    post("/api/builder/validate", {"long_entry": {"type": "group", "rules": [RULE | {"cmp": "nope"}]}})
    post("/api/builder/validate", raw="[]", headers={"Content-Type": "application/json"})
    post("/api/custom-strategies", {"name": "RSI", "spec": SPEC})
    post("/api/custom-strategies", {"name": "bad", "spec": {"long_entry": {"type": "group", "rules": []}}})
    post("/api/custom-strategies", {"spec": SPEC})
    get("/api/custom-strategies")
    put("/api/custom-strategies/1", {"name": "RSI 2", "spec": SPEC | {"description": "new"}})
    put("/api/custom-strategies/9", {"name": "RSI 2", "spec": SPEC})
    get("/api/strategies")
    post("/api/backtest", BT | {"strategy": "custom:1", "params": {}, "stop_atr": 2}, save={"run3": "run_ref"})
    post("/api/backtest", BT | {"strategy": "custom:inline", "params": {}, "custom_spec": SPEC}, save={"run4": "run_ref"})
    get("/api/user-strategies")
    post("/api/user-strategies/reload")
    # Watchlists and scanner.
    get("/api/watchlists")
    post("/api/watchlists", {"name": "Core", "symbols": ["AAPL", "MSFT", "AAPL", "NOPE"]})
    post("/api/watchlists", {"name": "", "symbols": []})
    put("/api/watchlists/1", {"name": "Core 2", "symbols": ["AAPL", "MSFT", "NOPE"]})
    get("/api/watchlists")
    post("/api/watchlists/1/refresh?start=2018-01-01&job_id=wl-1")
    get("/api/jobs/wl-1")
    post("/api/watchlists/9/refresh")
    post("/api/scanner", {"watchlist_id": 9, "strategies": [{"strategy": "ma_cross"}]})
    post("/api/scanner", {"symbols": ["DEMO:INDEX", "NOPE"], "strategies": [{"strategy": "ma_cross"}, {"strategy": "custom:1"}]})
    post("/api/scanner", {"symbols": [], "strategies": []})
    delete("/api/custom-strategies/1")
    delete("/api/custom-strategies/1")
    delete("/api/watchlists/1")
    delete("/api/watchlists/1")
    # Paper trading.
    get("/api/paper")
    post("/api/paper", PAPER)
    post("/api/paper", PAPER | {"symbol": "AAPL", "direction": -1, "exit_price": 380, "exit_time": 1_610_000_000, "fees": 1.5,
                                "expected_return_pct": 3, "notes": "a, \"b\"\nc"})
    post("/api/paper", {"symbol": "MSFT", "signal_price": 12.3456789})
    post("/api/paper", {"symbol": "MSFT", "direction": 2, "entry_price": 0, "source": "x"})
    get("/api/paper")
    get("/api/paper/export.csv")
    put("/api/paper/1", PAPER | {"exit_price": 420, "exit_time": 1_620_000_000, "fees": 1})
    put("/api/paper/99", PAPER)
    get("/api/paper")
    delete("/api/paper/3")
    delete("/api/paper/3")
    # Notifications and settings.
    post("/api/notify", {"event": "jobs", "title": "Done"})
    post("/api/notify", {"event": "other", "title": ""})
    post("/api/notify/test", {"channel": "all"})
    post("/api/notify/test", {"channel": "fax"})
    get("/api/settings")
    put("/api/settings", {"initial_capital": 25000, "unknown": 1, "crypto_fallback_exchanges": ["okx"]})
    put("/api/settings", {"webhook_discord_url": "https://example.com/x"})
    put("/api/settings", raw="[]", headers={"Content-Type": "application/json"})
    get("/api/settings")
    # Cache.
    get("/api/cache")
    post("/api/cache/refresh", {"symbol": "AAPL", "timeframe": "1d"})
    post("/api/cache/refresh", {"symbol": "NOPE", "timeframe": "1d"})
    get("/api/cache/quality?symbol=AAPL")
    get("/api/cache/quality?symbol=AAPL&timeframe=3m")
    get("/api/cache/quality?symbol=AAPL&extreme_sigma=1")
    get("/api/cache/quality?symbol=NOTHING&extreme_sigma=3.5")
    post("/api/import/csv", {"name": "tiny.csv", "content": CSV})
    post("/api/import/csv", {"name": "bad.csv", "content": "a,b\n1,2\n3,4"}, headers=ES)
    post("/api/import/csv", {"name": "bad.csv", "content": "a"})
    get("/api/symbols/search?q=tiny&online=false")
    delete("/api/cache/series?symbol=CSV:TINY&timeframe=1d")
    delete("/api/cache/series")
    # Backup, last because it replaces everything.
    get("/api/backup")
    post("/api/restore", {"data": {"format": "x"}})
    post("/api/restore", {"data": {"format": "backaxis-backup", "settings": {"theme": "dark"}, "watchlists": [
        {"name": "W", "symbols": ["SPY"]}], "custom_strategies": [{"name": "S", "spec": SPEC}], "snapshots": [],
        "paper_trades": [{"symbol": "SPY", "direction": 1}]}, "replace": True})
    post("/api/restore", {"data": 1})
    get("/api/watchlists")
    get("/api/settings")
    post("/api/settings/reset")
    delete("/api/cache")
    get("/api/cache")
    # MCP settings.
    get("/api/mcp/status")
    put("/api/mcp/settings", {"port": 9100, "live_sync": False, "sync_target": "focused", "token": "chosen"})
    put("/api/mcp/settings", {"port": 22})
    put("/api/mcp/settings", {"sync_target": "none"})
    put("/api/mcp/settings", {"port": 8765, "live_sync": True, "sync_target": "main"})
    # Diagnostics.
    get("/api/diagnostics/environment")
    get("/api/diagnostics/bundle")


ACCEPT = {"Accept": "application/json, text/event-stream"}
PROTO = ACCEPT | {"MCP-Protocol-Version": "2025-06-18"}
DATES = {"start": "2017-01-01", "end": "2018-06-30"}
AAPL = {"symbol": "AAPL"} | DATES


def mcp_session(do: Session) -> None:
    ids = iter(range(1, 1000))

    def rpc(method: str, params: dict | None = None, headers: dict = PROTO, **kw) -> None:
        body = {"jsonrpc": "2.0", "id": next(ids), "method": method}
        do("POST", "/mcp", body | ({} if params is None else {"params": params}), headers=headers, **kw)

    def call(name: str, args: dict | None = None, **kw) -> None:
        rpc("tools/call", {"name": name} | ({} if args is None else {"arguments": args}), **kw)

    init = {"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "test", "version": "1"}}
    rpc("initialize", init, ACCEPT)
    do("PUT", "/api/mcp/settings", {"enabled": True})
    # Handshake, protocol versions and transport errors.
    rpc("initialize", init, ACCEPT)
    for version in ("2024-11-05", "2025-03-26", "2025-11-25", "1999-01-01"):
        rpc("initialize", init | {"protocolVersion": version}, ACCEPT)
    do("POST", "/mcp", {"jsonrpc": "2.0", "method": "notifications/initialized"}, headers=PROTO)
    rpc("ping")
    rpc("tools/list")
    rpc("tools/list", {})
    rpc("resources/list")
    rpc("prompts/list")
    rpc("nothing/here")
    call("nope", {})
    rpc("ping", headers=ACCEPT)
    rpc("ping", headers=PROTO | {"MCP-Protocol-Version": "1999-01-01"})
    rpc("ping", headers={"Accept": "application/json"})
    rpc("ping", headers={"Accept": "text/html"})
    rpc("ping", headers=PROTO | {"Host": "evil.example:8765"})
    rpc("ping", headers=PROTO | {"Origin": "https://evil.example"})
    rpc("ping", headers=PROTO | {"Origin": "http://localhost:5173"})
    do("POST", "/mcp", raw="{not json", headers=PROTO | {"Content-Type": "application/json"})
    do("POST", "/mcp", raw="{}", headers=PROTO | {"Content-Type": "application/json"})
    do("POST", "/mcp", raw="{}", headers=PROTO | {"Content-Type": "text/plain"})
    do("DELETE", "/mcp", headers=PROTO)
    # Catalogue and data.
    call("list_strategies")
    call("list_cached_tickers", {})
    call("get_market_data_summary", {"symbol": "AAPL", "start": "2017-01-01", "end": "2018-06-30"})
    call("get_market_data_summary", {"symbol": "aapl", "start": "2017-06-01", "end": "2017-06-30"})
    call("get_market_data_summary", {"symbol": "DEMO:CRYPTO", "start": "2020-01-01", "end": "2021-12-31"})
    call("get_market_data_summary", {"symbol": "BTC/USDT", "timeframe": "1h", "start": "2021-01-05", "end": "2021-01-20"})
    call("get_market_data_summary", {"symbol": "NOPE", "start": "2020-01-01", "end": "2021-12-31"})
    call("list_cached_tickers", {"query": "btc"})
    call("list_cached_tickers", {"query": 5})
    # Backtests.
    call("get_trade_log", {})
    call("run_backtest", AAPL | {"params": {"fast": 10, "slow": 30}}, save={"m1": "result.structuredContent.run_id"})
    call("run_backtest", AAPL | {"params": {"fast": "10", "slow": 30.0}, "direction": "both", "stop_loss_pct": 8, "oos_ratio": 0.3},
         save={"m2": "result.structuredContent.run_id"})
    for i, preset in enumerate(("conservative", "balanced", "momentum", "crypto_spot", "crypto_perp", "intraday")):
        call("run_backtest", AAPL | {"preset": preset, "commission_pct": 0.2, "oos_ratio": 0}, save={f"p{i}": "result.structuredContent.run_id"})
    call("run_backtest", {"symbol": "AAPL", "run_id": "{m2}", "take_profit_pct": 5, "advanced": {"order_type": "limit", "max_entries": 2}},
         save={"m3": "result.structuredContent.run_id"})
    for bad in ({"symbol": "AA PL; rm"}, {"symbol": ""}, {"timeframe": "3m"}, {"start": "01/02/2020"}, {"start": "2020-02-30"},
                {"start": "1900-01-01"}, {"start": "2021-01-01", "end": "2020-01-01"}, {"strategy": "nope"}, {"params": {"speed": 3}},
                {"params": {"fast": 0}}, {"params": {"fast": 1000}}, {"params": {"fast": 10.5}}, {"params": {"fast": "ten"}},
                {"params": {"fast": [1]}}, {"params": {"ma_type": "WMA"}}, {"params": {"fast": 60, "slow": 20}}, {"preset": "yolo"},
                {"advanced": {"custom_spec": {}}}, {"advanced": {"exec": "import os", "aaa": 1}}, {"advanced": {"max_leverage": 500}},
                {"advanced": {"sizing": "all", "weekdays": "x"}}, {"commission_pct": -1}, {"initial_capital": 0}, {"run_id": "missing"},
                {"oos_ratio": 2, "sizing": "x"}, {"extra": 1, "strategy": "nope"}):
        call("run_backtest", AAPL | bad)
    call("run_backtest", {})
    call("run_backtest")
    # Trade log.
    call("get_trade_log", {"page_size": 3})
    call("get_trade_log", {"run_id": "{m2}", "page": 2, "page_size": 4})
    for f in ("wins", "losses", "long", "short"):
        call("get_trade_log", {"run_id": "{m2}", "filter": f, "sort": "pnl" if f in ("wins", "long") else "return"})
    call("get_trade_log", {"run_id": "nope"})
    call("get_trade_log", {"filter": "everything", "page": 0, "page_size": 201})
    # Comparisons and grids.
    call("compare_strategies", AAPL | {"strategies": [{"strategy": "ma_cross"}, {"strategy": "macd", "label": "M"}, {"strategy": "donchian"}],
                                       "rank_by": "total_return_pct"})
    call("compare_strategies", {"symbols": ["AAPL", "MSFT", "NOPE"]} | DATES)
    call("compare_strategies", {})
    call("compare_strategies", {"symbol": "AAPL", "rank_by": "luck"})
    call("compare_strategies", {"symbol": "AAPL", "strategies": [{"strategy": "ma_cross", "params": {"bogus": 1}}]})
    call("compare_strategies", {"symbols": ["A", "B", "C"], "strategies": [{"strategy": s} for s in ("ma_cross", "macd", "rsi_reversion")]})
    grid = AAPL | {"strategy": "ma_cross"}
    call("optimize_parameters", grid | {"x": X, "y": Y, "top_n": 3})
    call("optimize_parameters", grid | {"x": X, "metric": "calmar", "oos_ratio": 0})
    call("optimize_parameters", grid | {"x": {"key": "fast", "start": 90, "stop": 100, "step": 10}, "params": {"slow": 50}})
    call("optimize_parameters", grid | {"x": {"key": "fast", "start": 2, "stop": 100, "step": 1}, "y": {"key": "slow", "start": 10, "stop": 300, "step": 5}})
    call("optimize_parameters", grid | {"x": {"key": "fast", "start": 2, "stop": 1e7, "step": 1}})
    call("optimize_parameters", grid | {"x": {"key": "ma_type", "start": 1, "stop": 2, "step": 1}})
    call("optimize_parameters", grid | {"x": {"key": "nope", "start": 1, "stop": 2, "step": 1}})
    call("optimize_parameters", grid | {"x": {"key": "fast", "start": -50, "stop": 10, "step": 5}})
    call("optimize_parameters", grid | {"x": {"key": "fast", "start": 20, "stop": 10, "step": 5}})
    call("optimize_parameters", grid | {"x": X, "y": X})
    call("optimize_parameters", grid | {"x": {"key": "", "start": "a", "stop": 1, "step": 0}, "top_n": 99, "metric": "luck"})
    # Robustness.
    call("run_walk_forward", grid | {"x": X, "folds": 3})
    call("run_walk_forward", grid | {"x": X, "y": Y, "folds": 4, "mode": "anchored", "train_ratio": 0.6})
    call("run_walk_forward", grid | {"x": X, "folds": 50})
    call("run_walk_forward", grid | {"x": {"key": "fast", "start": 2, "stop": 31, "step": 1}, "y": {"key": "slow", "start": 50, "stop": 90, "step": 10}, "folds": 10})
    call("run_walk_forward", {"run_id": "{m2}", "x": X, "folds": 3})
    call("run_monte_carlo", {"run_id": "{m2}", "iterations": 200, "seed": 1})
    call("run_monte_carlo", AAPL | {"iterations": 100, "method": "returns_bootstrap", "ruin_threshold_pct": 10})
    call("run_monte_carlo", {"symbol": "AAPL", "iterations": 100_000})
    call("run_monte_carlo", {})
    # Portfolio and scanner.
    call("run_portfolio_backtest", {"symbols": ["AAPL", "MSFT"]} | DATES)
    call("run_portfolio_backtest", {"symbols": ["AAPL", "MSFT", "aapl"], "weights": [10, 80, 10], "rebalance": "none"} | DATES)
    call("run_portfolio_backtest", {"symbols": ["AAPL", "MSFT"], "weights": [1.0]})
    call("run_portfolio_backtest", {"symbols": []})
    call("run_portfolio_backtest", {"symbols": ["S"] * 11})
    call("run_portfolio_backtest", {"symbols": ["AAPL"], "benchmark": "bad symbol"})
    call("run_signal_scanner", {"symbols": ["DEMO:INDEX", "DEMO:CRYPTO", "NOPE"], "strategies": [{"strategy": "ma_cross"}]})
    call("run_signal_scanner", {"symbols": ["DEMO:INDEX"], "strategies": [{"strategy": "rsi_reversion"}], "only_active": True})
    call("run_signal_scanner", {"symbols": ["bad symbol"], "strategies": [{"strategy": "ma_cross"}]})
    call("run_signal_scanner", {"symbols": [], "strategies": []})
    # The language of the request reaches the engine.
    call("run_backtest", AAPL | {"params": {"fast": 60, "slow": 20}}, headers=PROTO | ES)
    do("GET", "/api/mcp/status")
    # Token.
    do("PUT", "/api/mcp/settings", {"require_token": True}, save={"token": "token"})
    rpc("ping")
    rpc("ping", headers=PROTO | {"Authorization": "Bearer nope"})
    rpc("ping", headers=PROTO | {"Authorization": "bearer {token}"})
    do("POST", "/api/mcp/token", save={"token2": "token"})
    rpc("ping", headers=PROTO | {"Authorization": "Bearer {token}"})
    rpc("ping", headers=PROTO | {"Authorization": "Bearer {token2}"})
    do("PUT", "/api/mcp/settings", {"enabled": False})
    rpc("ping")


def record(session, name: str) -> None:
    folder = TMP / name
    folder.mkdir()
    store = Store(folder / "backaxis_cache.db")
    md = MarketData(store, fetchers={"yfinance": common.fake_fetch, "ccxt": common.fake_fetch})
    app = api.create_app(store=store, market_data=md, port=8765)
    with TestClient(app, base_url="http://127.0.0.1:8765", client=("127.0.0.1", 50123), raise_server_exceptions=False) as client:
        do = Session(client)
        session(do)
    for s in do.steps:
        if s["answer"]["status"] >= 500:
            print("  server error:", s["method"], s["path"], json.dumps(s.get("body"))[:150])
    print(name, len(do.steps), "steps")
    common.write(f"server/{name}", do.steps)


if __name__ == "__main__":
    api.search_online = lambda q: ONLINE
    record(api_session, "api")
    record(mcp_session, "mcp")
