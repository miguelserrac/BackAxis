"""Backtesting engine.

Execution model (long-only, one position at a time):

* Signals are evaluated at the **close of bar t** and executed at the **open of
  bar t+1** — this structurally prevents look-ahead bias.
* Buys fill at ``open * (1 + slippage)``, sells at ``price * (1 - slippage)``.
* Commission is a percentage of traded notional, charged on entry and exit.
* Position size is a percentage of current equity (cash) at entry.
* Stop-loss / take-profit are checked intrabar from the entry bar onward using
  the bar's low/high. Gaps through a level fill at the open. When both levels
  are touched within the same bar the configured ``intrabar_policy`` decides the
  order (conservative: stop first, the default; optimistic: target first;
  sub_timeframe: lower-timeframe bars decide, conservative when unavailable).

The simulation loops over *trades* (not bars): each trade window is resolved with
vectorized numpy searches, and the equity curve is built with array operations.
"""

from __future__ import annotations

from dataclasses import dataclass, field

import numpy as np
import pandas as pd

from .config import EngineConfig
from .intrabar import STOP_FIRST, IntrabarStats, SubBarResolver, decide


@dataclass
class Trade:
    id: int
    entry_index: int
    exit_index: int
    signal_index: int
    entry_time: pd.Timestamp
    exit_time: pd.Timestamp
    entry_price: float
    exit_price: float
    shares: float
    entry_fee: float
    exit_fee: float
    pnl: float
    return_pct: float
    bars_held: int
    exit_reason: str
    direction: int = 1  # +1 long, -1 short
    mae: float = 0.0  # maximum adverse excursion (fraction of entry, <= 0)
    mfe: float = 0.0  # maximum favourable excursion (fraction of entry, >= 0)
    r_multiple: float | None = None
    financing: float = 0.0
    partial_exits: int = 0
    initial_stop: float | None = None
    initial_target: float | None = None
    equity_at_entry: float = 0.0

    @property
    def commission(self) -> float:
        return self.entry_fee + self.exit_fee

    def to_dict(self) -> dict:
        return {
            "id": self.id,
            "entry_time": int(self.entry_time.timestamp()),
            "exit_time": int(self.exit_time.timestamp()),
            "entry_price": self.entry_price,
            "exit_price": self.exit_price,
            "shares": self.shares,
            "commission": self.commission,
            "pnl": self.pnl,
            "return_pct": self.return_pct * 100.0,
            "bars_held": self.bars_held,
            "duration_s": int((self.exit_time - self.entry_time).total_seconds()),
            "exit_reason": self.exit_reason,
            "direction": self.direction,
            "mae_pct": self.mae * 100.0,
            "mfe_pct": self.mfe * 100.0,
            "r_multiple": self.r_multiple,
            "financing": self.financing,
            "partial_exits": self.partial_exits,
            "initial_stop": self.initial_stop,
            "initial_target": self.initial_target,
            "equity_at_entry": self.equity_at_entry,
        }


@dataclass
class SimulationResult:
    equity: pd.Series
    position: pd.Series  # shares held at each bar close
    trades: list[Trade] = field(default_factory=list)
    benchmark: pd.Series | None = None
    events: list[dict] = field(default_factory=list)
    intrabar: IntrabarStats = field(default_factory=IntrabarStats)


def simulate_fast(df: pd.DataFrame, entries: pd.Series, exits: pd.Series, cfg: EngineConfig,
                  resolver: SubBarResolver | None = None) -> SimulationResult:
    n = len(df)
    index = df.index
    stats = IntrabarStats(policy=cfg.intrabar_policy)
    if n == 0:
        empty = pd.Series(dtype=float)
        return SimulationResult(equity=empty, position=empty, benchmark=empty, intrabar=stats)
    ts = (index.as_unit("ns").asi8 // 1_000_000_000).astype(np.int64)

    o = df["open"].to_numpy(dtype=np.float64)
    h = df["high"].to_numpy(dtype=np.float64)
    lo = df["low"].to_numpy(dtype=np.float64)
    c = df["close"].to_numpy(dtype=np.float64)

    entry_sig = np.asarray(entries, dtype=bool).copy()
    exit_sig = np.asarray(exits, dtype=bool).copy()
    entry_sig[-1] = False  # a signal on the last close has no next bar to execute on

    entry_bars = np.flatnonzero(entry_sig)
    exit_bars = np.flatnonzero(exit_sig)

    comm = float(cfg.commission)
    slip = float(cfg.slippage)
    size = float(np.clip(cfg.position_size, 0.0, 1.0))
    sl = cfg.stop_loss if cfg.stop_loss and cfg.stop_loss > 0 else None
    tp = cfg.take_profit if cfg.take_profit and cfg.take_profit > 0 else None

    cash = float(cfg.initial_capital)
    shares_at_close = np.zeros(n, dtype=np.float64)
    cash_events = np.full(n, np.nan, dtype=np.float64)
    trades: list[Trade] = []

    next_signal_bar = 0
    while True:
        k = np.searchsorted(entry_bars, next_signal_bar)
        if k >= len(entry_bars):
            break
        sig_bar = int(entry_bars[k])
        ei = sig_bar + 1  # execute on the next bar's open
        if ei >= n:
            break

        raw_entry = o[ei]
        fill_entry = raw_entry * (1.0 + slip)
        budget = cash * size
        if budget <= 0 or fill_entry <= 0:
            break
        shares = budget / (fill_entry * (1.0 + comm))
        entry_fee = shares * fill_entry * comm
        cost = shares * fill_entry + entry_fee
        cash -= cost
        cash_after_entry = cash

        # First exit signal evaluated at a close on/after the entry bar.
        m = np.searchsorted(exit_bars, ei)
        signal_exit_bar = int(exit_bars[m]) + 1 if m < len(exit_bars) else n
        if signal_exit_bar >= n:
            signal_exit_bar = n  # no executable exit signal → hold to the end
        last_check = min(signal_exit_bar, n) - 1  # bars where stops can trigger (inclusive)

        exit_bar, exit_raw, reason = None, None, None
        if (sl or tp) and last_check >= ei:
            seg_lo = lo[ei : last_check + 1]
            seg_hi = h[ei : last_check + 1]
            sl_px = raw_entry * (1.0 - sl) if sl else -np.inf
            tp_px = raw_entry * (1.0 + tp) if tp else np.inf
            hit = (seg_lo <= sl_px) | (seg_hi >= tp_px)
            if hit.any():
                j = int(np.argmax(hit))
                b = ei + j
                bar_open = o[b]
                if b > ei and bar_open <= sl_px:
                    exit_raw, reason = bar_open, "Stop-Loss"
                elif b > ei and bar_open >= tp_px:
                    exit_raw, reason = bar_open, "Take-Profit"
                elif seg_lo[j] <= sl_px and seg_hi[j] >= tp_px:
                    nxt = int(ts[b + 1]) if b + 1 < n else None
                    if decide(stats, resolver, int(ts[b]), nxt, sl_px, tp_px, 1) == STOP_FIRST:
                        exit_raw, reason = sl_px, "Stop-Loss"
                    else:
                        exit_raw, reason = tp_px, "Take-Profit"
                elif seg_lo[j] <= sl_px:
                    exit_raw, reason = sl_px, "Stop-Loss"
                else:
                    exit_raw, reason = tp_px, "Take-Profit"
                exit_bar = b

        if exit_bar is None:
            if signal_exit_bar < n:
                exit_bar, exit_raw, reason = signal_exit_bar, o[signal_exit_bar], "Signal"
            else:
                exit_bar, exit_raw, reason = n - 1, c[n - 1], "End of data"

        fill_exit = exit_raw * (1.0 - slip)
        proceeds = shares * fill_exit
        exit_fee = proceeds * comm
        cash += proceeds - exit_fee
        pnl = (proceeds - exit_fee) - cost

        win_lo = float(lo[ei : exit_bar + 1].min())
        win_hi = float(h[ei : exit_bar + 1].max())
        if reason in ("Stop-Loss", "Take-Profit"):
            win_lo, win_hi = max(win_lo, min(exit_raw, raw_entry)), min(win_hi, max(exit_raw, raw_entry))
        risk_unit = raw_entry * sl if sl else None
        shares_at_close[ei:exit_bar] = shares
        cash_events[ei] = cash_after_entry
        cash_events[exit_bar] = cash

        trades.append(
            Trade(
                id=len(trades) + 1,
                entry_index=ei,
                exit_index=exit_bar,
                signal_index=sig_bar,
                entry_time=index[ei],
                exit_time=index[exit_bar],
                entry_price=fill_entry,
                exit_price=fill_exit,
                shares=shares,
                entry_fee=entry_fee,
                exit_fee=exit_fee,
                pnl=pnl,
                return_pct=pnl / cost if cost else 0.0,
                bars_held=exit_bar - ei,
                exit_reason=reason,
                mae=min(0.0, win_lo / raw_entry - 1.0),
                mfe=max(0.0, win_hi / raw_entry - 1.0),
                r_multiple=(pnl / (risk_unit * shares)) if risk_unit else None,
                initial_stop=raw_entry * (1.0 - sl) if sl else None,
                initial_target=raw_entry * (1.0 + tp) if tp else None,
                equity_at_entry=cash_after_entry + shares * fill_entry + entry_fee,
            )
        )
        if reason == "End of data":
            break
        next_signal_bar = exit_bar

    cash_events[0] = cash_events[0] if not np.isnan(cash_events[0]) else float(cfg.initial_capital)
    cash_series = pd.Series(cash_events).ffill().to_numpy()
    equity = cash_series + shares_at_close * c
    benchmark = float(cfg.initial_capital) * c / c[0]
    return SimulationResult(
        equity=pd.Series(equity, index=index, name="equity"),
        position=pd.Series(shares_at_close, index=index, name="position"),
        trades=trades,
        benchmark=pd.Series(benchmark, index=index, name="benchmark"),
        intrabar=stats,
    )
