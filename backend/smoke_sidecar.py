"""Smoke test for a built engine sidecar: MCP handshake over stdio and tool listing.

Catches packaging problems (missing hidden imports or metadata) before an installer
is published:

    python backend/smoke_sidecar.py src-tauri/engine/backaxis-engine.exe
"""

from __future__ import annotations

import json
import subprocess
import sys
import tempfile
import threading

EXPECTED = {
    "list_strategies", "list_cached_tickers", "get_market_data_summary", "run_backtest", "compare_strategies",
    "optimize_parameters", "get_trade_log", "run_monte_carlo", "run_walk_forward", "run_portfolio_backtest",
    "run_signal_scanner",
}


def main(exe: str) -> int:
    with tempfile.TemporaryDirectory() as data_dir:
        proc = subprocess.Popen([exe, "--mcp", "--data-dir", data_dir, "--log-level", "warning"],
                                stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE)
        timer = threading.Timer(90, proc.kill)
        timer.start()
        try:
            def rpc(msg: dict) -> dict | None:
                proc.stdin.write((json.dumps(msg) + "\n").encode())
                proc.stdin.flush()
                if "id" not in msg:
                    return None
                line = proc.stdout.readline()
                if not line:
                    raise RuntimeError("sidecar closed stdout: " + proc.stderr.read().decode(errors="replace")[-3000:])
                return json.loads(line)

            init = rpc({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {
                "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "smoke", "version": "1"}}})
            rpc({"jsonrpc": "2.0", "method": "notifications/initialized"})
            tools = rpc({"jsonrpc": "2.0", "id": 2, "method": "tools/list", "params": {}})
            names = {t["name"] for t in tools["result"]["tools"]}
            strategies = rpc({"jsonrpc": "2.0", "id": 3, "method": "tools/call",
                              "params": {"name": "list_strategies", "arguments": {}}})
            count = len(strategies["result"]["structuredContent"]["strategies"])
        finally:
            timer.cancel()
            proc.stdin.close()
            try:
                proc.wait(timeout=20)
            except subprocess.TimeoutExpired:
                proc.kill()
    missing = EXPECTED - names
    print(f"MCP server {init['result']['serverInfo']['name']} {init['result']['serverInfo']['version']}: "
          f"{len(names)} tools, {count} strategies")
    if missing:
        print("Missing tools: " + ", ".join(sorted(missing)))
        return 1
    return 0


if __name__ == "__main__":
    if len(sys.argv) != 2:
        raise SystemExit("usage: smoke_sidecar.py <path to backaxis-engine executable>")
    raise SystemExit(main(sys.argv[1]))
