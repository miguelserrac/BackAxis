"""Paper trading journal: simulated positions tracked against the backtest's expectations.

No broker, no keys, no real money: each record is a simulated trade entered by
hand or sent from the Scanner / Backtest. For every trade:

* ``slippage_drift_pct``: how much worse (positive) or better (negative) the
  simulated entry was than the theoretical signal price,
  ``direction × (entry − signal) / signal × 100``.
* ``return_pct``: realized return net of fees,
  ``(direction × (exit − entry) × qty − fees) / (entry × qty) × 100``.
* ``live_drift_pct``: realized return minus the return the backtest expected
  for this kind of trade (``expected_return_pct``, e.g. its average trade).

Open trades are marked to the last cached close when one exists (never
downloaded here). The equity curve compounds closed trades' P&L in exit order
from the configured starting capital.
"""

from __future__ import annotations

import csv
import io
import math

from .data.cache import split_key


def _num(v) -> float | None:
    try:
        f = float(v)
    except (TypeError, ValueError):
        return None
    return f if math.isfinite(f) else None


def enrich(t: dict, mark: float | None = None) -> dict:
    d = int(t.get("direction") or 1)
    entry, exit_, signal = _num(t.get("entry_price")), _num(t.get("exit_price")), _num(t.get("signal_price"))
    qty = _num(t.get("quantity")) or 0.0
    fees = _num(t.get("fees")) or 0.0
    status = "pending" if entry is None else ("closed" if exit_ is not None else "open")
    out = dict(t)
    out["status"] = status
    out["slippage_drift_pct"] = (d * (entry - signal) / signal * 100.0) if entry and signal else None
    pnl = ret = None
    price = exit_ if status == "closed" else mark
    if entry and price is not None and qty > 0:
        pnl = d * (price - entry) * qty - (fees if status == "closed" else 0.0)
        ret = pnl / (entry * qty) * 100.0
    out["pnl"] = pnl if status == "closed" else None
    out["return_pct"] = ret if status == "closed" else None
    out["unrealized_pnl"] = pnl if status == "open" else None
    out["mark_price"] = mark if status == "open" else None
    exp = _num(t.get("expected_return_pct"))
    out["live_drift_pct"] = (ret - exp) if (status == "closed" and ret is not None and exp is not None) else None
    # Return the theoretical signal would have made over the same exit (what the backtest models).
    out["theoretical_return_pct"] = (d * (exit_ - signal) / signal * 100.0) if (status == "closed" and signal) else None
    return out


def summarize(trades: list[dict], capital: float) -> dict:
    closed = sorted((t for t in trades if t["status"] == "closed" and t["pnl"] is not None),
                    key=lambda t: (t.get("exit_time") or 0, t["id"]))
    equity = capital
    peak = capital
    max_dd = 0.0
    curve = []
    if closed:
        first = closed[0].get("entry_time") or closed[0].get("exit_time") or 0
        curve.append({"time": int(first), "equity": round(capital, 2)})
    for t in closed:
        equity += t["pnl"]
        peak = max(peak, equity)
        max_dd = min(max_dd, equity / peak - 1.0) if peak > 0 else max_dd
        curve.append({"time": int(t.get("exit_time") or 0), "equity": round(equity, 2)})
    wins = [t for t in closed if t["pnl"] > 0]
    losses = [t for t in closed if t["pnl"] <= 0]
    gross_loss = -sum(t["pnl"] for t in losses)

    def avg(key: str, rows: list[dict]) -> float | None:
        vals = [t[key] for t in rows if t.get(key) is not None]
        return sum(vals) / len(vals) if vals else None

    return {
        "capital": capital,
        "trades": len(trades),
        "open": sum(1 for t in trades if t["status"] == "open"),
        "pending": sum(1 for t in trades if t["status"] == "pending"),
        "closed": len(closed),
        "win_rate_pct": (len(wins) / len(closed) * 100.0) if closed else None,
        "net_pnl": sum(t["pnl"] for t in closed),
        "unrealized_pnl": sum(t["unrealized_pnl"] or 0.0 for t in trades if t["status"] == "open"),
        "fees": sum(_num(t.get("fees")) or 0.0 for t in trades),
        "profit_factor": (sum(t["pnl"] for t in wins) / gross_loss) if gross_loss > 0 else None,
        "avg_return_pct": avg("return_pct", closed),
        "avg_slippage_drift_pct": avg("slippage_drift_pct", trades),
        "avg_live_drift_pct": avg("live_drift_pct", closed),
        "final_equity": equity,
        "return_pct": (equity / capital - 1.0) * 100.0 if capital else None,
        "max_drawdown_pct": max_dd * 100.0,
        "curve": curve,
    }


def journal(store, capital: float | None = None) -> dict:
    trades = store.list_paper_trades()
    settings = store.get_settings()
    cap = float(capital if capital is not None else settings.get("initial_capital", 10_000.0))
    marks: dict[str, float | None] = {}
    rows = []
    for t in trades:
        mark = None
        if t.get("entry_price") is not None and t.get("exit_price") is None:
            if t["symbol"] not in marks:
                df = store.load_candles(split_key(t["symbol"])[0], "1d")
                marks[t["symbol"]] = float(df["close"].iloc[-1]) if len(df) else None
            mark = marks[t["symbol"]]
        rows.append(enrich(t, mark))
    return {"trades": rows, "summary": summarize(rows, cap)}


CSV_COLUMNS = (
    "id", "symbol", "strategy", "reference", "direction", "status", "signal_time", "signal_price", "entry_time",
    "entry_price", "quantity", "stop_loss", "take_profit", "exit_time", "exit_price", "fees", "pnl", "return_pct",
    "expected_return_pct", "slippage_drift_pct", "live_drift_pct", "source", "notes",
)


def to_csv(rows: list[dict]) -> str:
    buf = io.StringIO()
    w = csv.writer(buf, lineterminator="\n")
    w.writerow(CSV_COLUMNS)
    for r in rows:
        out = []
        for c in CSV_COLUMNS:
            v = r.get(c)
            if c == "direction":
                v = "long" if v == 1 else "short"
            elif isinstance(v, float):
                v = round(v, 6)
            elif isinstance(v, str) and v[:1] in ("=", "+", "-", "@", "\t", "\r"):
                v = "'" + v  # spreadsheet formula injection guard
            out.append("" if v is None else v)
        w.writerow(out)
    return buf.getvalue()
