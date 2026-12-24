"""Databases written by the Python application, to prove that the Rust store opens them unchanged.

`store/v4.db` is a complete schema 4 database and `store/v4.json` everything Python reads from it;
`store/backup_*.json` are backup files, one as exported today and one of an older release.
"""

from __future__ import annotations

import json
import shutil
import sqlite3
import tempfile
from pathlib import Path
from unittest import mock

import common

from backaxis import sample
from backaxis.data.cache import Store, to_unix

OUT = common.FIXTURES / "store"


def read_all(s: Store) -> dict:
    candles = {}
    for m in s.list_series():
        df = s.load_candles(m["key"], m["timeframe"])
        candles[f"{m['key']}|{m['timeframe']}"] = {"t": to_unix(df.index), **{c[0]: df[c] for c in common.COLS}}
    return {
        "series": s.list_series(), "candles": candles, "snapshots": s.list_backtests(with_curve=True),
        "strategies": s.list_custom_strategies(), "watchlists": s.list_watchlists(),
        "paper_trades": s.list_paper_trades(), "settings": s.get_settings(), "backup": s.export_backup(),
    }


def main() -> None:
    OUT.mkdir(parents=True, exist_ok=True)
    clock = iter(range(1_700_000_000, 1_800_000_000, 60))
    with tempfile.TemporaryDirectory() as tmp, mock.patch("backaxis.data.cache.time.time", lambda: next(clock)):
        path = Path(tmp) / "backaxis_cache.db"
        s = Store(path)
        demo = sample.load("DEMO:INDEX").iloc[:400]
        s.upsert_candles("AAPL", "1d", demo)
        s.set_meta("AAPL", "1d", "yfinance", 1_400_000_000, 1_500_000_000, "total_return")
        s.upsert_candles("AAPL#PR", "1d", demo * 0.5)
        s.set_meta("AAPL#PR", "1d", "yfinance", 1_400_000_000, 1_500_000_000, "price_return")
        s.upsert_candles("BTC/USDT", "1h", demo.iloc[:50])
        s.set_meta("BTC/USDT", "1h", "ccxt:kraken", 1_400_000_000, 1_400_500_000)
        s.set_meta("CSV:MIS DATOS Ñ", "1d", "csv", 5, 10)
        s.save_backtest("Señal «A» 📈", {"symbol": "AAPL", "params": {"fast": 10}, "capital": 10000.0},
                        {"sharpe": 1.25, "trades": 12, "kelly": float("nan"), "profit_factor": float("inf")},
                        ["swing", "año"], "nota\ncon \"comillas\" y \\", [[1, 100.0], [2, 101.5]],
                        {"data_hash": "abc", "app_version": "0.7.0"})
        s.save_backtest("vacío", {}, {})
        spec = {"name": "Cruce", "long_entry": {"op": "and", "conditions": []}}
        s.save_custom_strategy("Cruce", spec)
        s.save_custom_strategy("Otra", {"name": "Otra", "k": 1e-7})
        s.save_watchlist("Zeta", ["SPY", "QQQ", "SPY", " "])
        s.save_watchlist("Alfa", ["BTC/USDT"])
        s.save_paper_trade({"symbol": "SPY", "direction": -1, "quantity": 10, "entry_time": 1_650_000_000,
                            "entry_price": 440.5, "fees": 1, "notes": "corto"})
        s.save_paper_trade({"symbol": "BTC/USDT", "direction": 1, "signal_time": 1_600_000_000, "signal_price": 30000})
        s.update_settings({"initial_capital": 25_000, "theme": "dark", "crypto_fallback_exchanges": ["okx", "kraken"],
                           "unknown_key": 1})
        data = read_all(s)
        con = sqlite3.connect(path)
        con.execute("PRAGMA wal_checkpoint(TRUNCATE)")
        con.execute("PRAGMA journal_mode=DELETE")  # a single file, as after a clean shutdown
        con.close()
        shutil.copy(path, OUT / "v4.db")
    common.write("store/v4", data)
    # A backup of 0.5: no `repro`, no paper trades.
    old = json.loads(json.dumps(data["backup"], default=str).replace("NaN", "null").replace("Infinity", "null"))
    old["schema"] = 3
    del old["paper_trades"]
    for snap in old["snapshots"]:
        del snap["repro"]
    common.write("store/backup_v3", old)


if __name__ == "__main__":
    main()
