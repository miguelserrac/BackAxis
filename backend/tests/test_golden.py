"""Golden reconciliation tests: hand-computed results on fixed synthetic OHLCV series.

Every expected value below is derived step by step in the comments from the
execution model documented in ``docs/methodology.md``:

* a signal is read at the **close of bar t** and fills at the **open of bar t+1**,
* buys fill at ``open × (1 + slippage)``, sells at ``price × (1 − slippage)``,
* commission is a fraction of the traded notional on each fill, with an optional
  fixed minimum per fill,
* stops are checked against each bar's range; a gap through the stop fills at
  the open, not at the stop level,
* when a stop and a target are both inside one bar, ``intrabar_policy`` decides.

Tolerance: results are compared with ``pytest.approx(rel=1e-9)`` (floating-point
rounding only); KPIs derived from them use ``rel=1e-9`` as well. Any change in
these numbers is a change of the execution model and must be deliberate.
"""

from __future__ import annotations

import math

import numpy as np
import pandas as pd
import pytest

from backaxis.engine import EngineConfig, Trade, simulate
from backaxis.metrics import compute_metrics

from .conftest import frame

TOL = 1e-9


def flags(n: int, *on: int) -> np.ndarray:
    a = np.zeros(n, dtype=bool)
    a[list(on)] = True
    return a


#   bar   open   high   low   close
ROUND_TRIP = [
    (100, 101, 99, 100),   # 0  entry signal at this close
    (102, 103, 101, 102),  # 1  ← entry fills at this open (102), never at the 100 close of bar 0
    (104, 106, 103, 105),  # 2  exit signal at this close
    (106, 107, 104, 104),  # 3  ← exit fills at this open (106)
    (103, 104, 102, 103),  # 4
]


# ------------------------------------------------------- t → t+1, no look-ahead
@pytest.mark.parametrize("force_events", [False, True])
def test_signal_at_close_fills_next_open_with_costs(force_events):
    df = frame(ROUND_TRIP)
    cfg = EngineConfig(initial_capital=10_000, commission=0.001, slippage=0.002)
    sim = simulate(df, flags(5, 0), flags(5, 2), cfg, force_events=force_events)
    (t,) = sim.trades
    assert (t.signal_index, t.entry_index, t.exit_index) == (0, 1, 3)
    # Entry: 102 × (1 + 0.002) = 102.204
    assert t.entry_price == pytest.approx(102.204, rel=TOL)
    # All-in sizing: shares × 102.204 × (1 + 0.001) = 10 000  →  shares = 97.745782846170…
    shares = 10_000 / (102.204 * 1.001)
    assert t.shares == pytest.approx(shares, rel=TOL) == pytest.approx(97.74578284617033, rel=TOL)
    # Entry fee: 10 000 / 1.001 × 0.001 = 9.990009990…
    assert t.entry_fee == pytest.approx(9.990009990009990, rel=TOL)
    # Exit: 106 × (1 − 0.002) = 105.788; proceeds = shares × 105.788 = 10 340.330875730…
    assert t.exit_price == pytest.approx(105.788, rel=TOL)
    proceeds = shares * 105.788
    assert proceeds == pytest.approx(10_340.330875730666, rel=TOL)
    # Exit fee 10.340330875…; P&L = proceeds × 0.999 − 10 000 = 329.990544854…
    assert t.exit_fee == pytest.approx(10.340330875730666, rel=TOL)
    assert t.pnl == pytest.approx(329.99054485493434, rel=TOL)
    assert t.return_pct == pytest.approx(329.99054485493434 / 10_000, rel=TOL)
    # Flat after the exit: final equity is cash.
    assert float(sim.equity.iloc[-1]) == pytest.approx(10_329.990544854934, rel=TOL)


def test_future_bars_never_change_past_decisions():
    """Perturbing bars after the fill leaves entry and exit untouched; changing the
    fill bar's open changes the fill price (it is the price actually traded)."""
    cfg = EngineConfig(initial_capital=10_000, commission=0.0, slippage=0.0)
    base = simulate(frame(ROUND_TRIP), flags(5, 0), flags(5, 2), cfg).trades[0]
    future = [list(r) for r in ROUND_TRIP]
    future[4] = [50, 51, 40, 45]  # crash after the exit
    t = simulate(frame([tuple(r) for r in future]), flags(5, 0), flags(5, 2), cfg).trades[0]
    assert (t.entry_price, t.exit_price, t.pnl) == (base.entry_price, base.exit_price, base.pnl)
    moved = [list(r) for r in ROUND_TRIP]
    moved[1][0] = 101  # the fill bar's open
    t2 = simulate(frame([tuple(r) for r in moved]), flags(5, 0), flags(5, 2), cfg).trades[0]
    assert t2.entry_price == 101


@pytest.mark.parametrize("force_events", [False, True])
def test_signal_on_last_bar_is_never_executed(force_events):
    cfg = EngineConfig(commission=0, slippage=0)
    sim = simulate(frame(ROUND_TRIP), flags(5, 4), flags(5), cfg, force_events=force_events)
    assert sim.trades == []
    assert float(sim.equity.iloc[-1]) == pytest.approx(10_000.0, rel=TOL)


# ------------------------------------------------------------ fixed commission
def test_minimum_commission_per_fill():
    #   entry signal bar 0 → fill at 100 (bar 1 open); exit signal bar 1 → fill at 110 (bar 2 open)
    df = frame([(100, 100, 100, 100), (100, 101, 99, 100), (110, 111, 109, 110)])
    cfg = EngineConfig(initial_capital=10_000, commission=0.001, slippage=0.0, position_size=0.1, min_commission=5.0)
    (t,) = simulate(df, flags(3, 0), flags(3, 1), cfg).trades
    # Budget 10 % × 10 000 = 1 000 → qty = 1 000 / (100 × 1.001) = 9.990009990…
    assert t.shares == pytest.approx(9.990009990009991, rel=TOL)
    # Percent fees would be 0.999 and 1.0989: the 5.00 minimum applies to both fills.
    assert t.entry_fee == pytest.approx(5.0, rel=TOL) and t.exit_fee == pytest.approx(5.0, rel=TOL)
    # P&L = qty × (110 − 100) − 5 − 5 = 99.9000999… − 10 = 89.900099900…
    assert t.pnl == pytest.approx(89.90009990009992, rel=TOL)


# --------------------------------------------------------------- gap through SL
@pytest.mark.parametrize("force_events", [False, True])
def test_gap_through_stop_fills_at_the_open(force_events):
    df = frame([
        (100, 100, 100, 100),  # 0 entry signal
        (100, 101, 99, 100),   # 1 entry at 100; stop 5 % → 95
        (90, 92, 88, 91),      # 2 opens at 90, below the stop: fills at 90, not at 95
        (91, 92, 90, 91),
    ])
    cfg = EngineConfig(initial_capital=10_000, commission=0, slippage=0, stop_loss=0.05)
    (t,) = simulate(df, flags(4, 0), flags(4), cfg, force_events=force_events).trades
    assert t.exit_reason == "Stop-Loss" and t.exit_index == 2
    assert t.exit_price == pytest.approx(90.0, rel=TOL)
    # 100 shares × (90 − 100) = −1 000 (the ideal stop would have lost only 500)
    assert t.shares == pytest.approx(100.0, rel=TOL) and t.pnl == pytest.approx(-1_000.0, rel=TOL)


# ------------------------------------------------- SL and TP in the same bar
@pytest.mark.parametrize("force_events", [False, True])
@pytest.mark.parametrize(("policy", "reason", "price", "pnl"), [
    ("conservative", "Stop-Loss", 95.0, -500.0),   # 100 × (95 − 100)
    ("optimistic", "Take-Profit", 105.0, 500.0),   # 100 × (105 − 100)
])
def test_stop_and_target_in_one_bar(force_events, policy, reason, price, pnl):
    df = frame([(100, 100, 100, 100), (100, 101, 99.5, 100), (100, 106, 94, 100), (100, 101, 99, 100)])
    cfg = EngineConfig(initial_capital=10_000, commission=0, slippage=0, stop_loss=0.05, take_profit=0.05,
                       intrabar_policy=policy)
    sim = simulate(df, flags(4, 0), flags(4), cfg, force_events=force_events)
    (t,) = sim.trades
    assert (t.exit_reason, t.exit_index) == (reason, 2)
    assert t.exit_price == pytest.approx(price, rel=TOL) and t.pnl == pytest.approx(pnl, rel=TOL)
    assert sim.intrabar.ambiguous == 1


# ------------------------------------------------------------------- KPIs
def _trade(i: int, pnl: float, ret: float) -> Trade:
    t0 = pd.Timestamp("2024-01-01", tz="UTC") + pd.Timedelta(days=2 * i)
    return Trade(id=i + 1, entry_index=2 * i, exit_index=2 * i + 1, signal_index=2 * i - 1, entry_time=t0,
                 exit_time=t0 + pd.Timedelta(days=1), entry_price=100.0, exit_price=100.0, shares=1.0, entry_fee=0.0,
                 exit_fee=0.0, pnl=pnl, return_pct=ret, bars_held=1, exit_reason="Signal")


def test_kpis_on_a_known_equity_curve():
    # Bar returns +10 %, −10 %, +10 %, +20 %: 100 → 110 → 99 → 108.9 → 130.68
    idx = pd.date_range("2024-01-01", periods=5, freq="D", tz="UTC")
    equity = pd.Series([100.0, 110.0, 99.0, 108.9, 130.68], index=idx)
    trades = [_trade(0, 50.0, 0.05), _trade(1, -20.0, -0.02), _trade(2, 30.0, 0.03), _trade(3, -10.0, -0.01)]
    m = compute_metrics(equity, equity, trades, 100.0, None, ppy=4.0)
    # Final equity and total return
    assert m["final_equity"] == pytest.approx(130.68, rel=TOL)
    assert m["total_return_pct"] == pytest.approx(30.68, rel=TOL)
    # Max drawdown: peak 110 → trough 99 = 99 / 110 − 1 = −10 %
    assert m["max_drawdown_pct"] == pytest.approx(-10.0, rel=TOL)
    # Win rate: 2 winners / 4 trades = 50 %; profit factor = (50 + 30) / (20 + 10) = 2.6667
    assert m["win_rate_pct"] == pytest.approx(50.0, rel=TOL)
    assert m["profit_factor"] == pytest.approx(80.0 / 30.0, rel=TOL)
    # Sharpe (rf = 0, sample std): mean 0.075; std = sqrt(0.0475 / 3) = 0.125830573…;
    # × sqrt(ppy = 4) → 0.075 / 0.125830573 × 2 = 1.192079121…
    assert m["sharpe"] == pytest.approx(0.075 / math.sqrt(0.0475 / 3) * 2, rel=TOL)
    assert m["sharpe"] == pytest.approx(1.1920791213585396, rel=1e-9)
    # Sortino: downside deviation = sqrt(mean(min(r, 0)²)) = sqrt(0.01 / 4) = 0.05 → 0.075 / 0.05 × 2 = 3
    assert m["sortino"] == pytest.approx(3.0, rel=TOL)
    # Expectancy = mean P&L = (50 − 20 + 30 − 10) / 4 = 12.5; average trade = (5 − 2 + 3 − 1) / 4 = 1.25 %
    assert m["expectancy"] == pytest.approx(12.5, rel=TOL)
    assert m["avg_trade_pct"] == pytest.approx(1.25, rel=TOL)


def test_engines_reconcile_on_the_golden_round_trip():
    """The vectorized and event-driven engines must agree to the cent on the shared model."""
    df = frame(ROUND_TRIP)
    cfg = EngineConfig(initial_capital=10_000, commission=0.001, slippage=0.002)
    fast = simulate(df, flags(5, 0), flags(5, 2), cfg)
    events = simulate(df, flags(5, 0), flags(5, 2), cfg, force_events=True)
    np.testing.assert_allclose(fast.equity.to_numpy(), events.equity.to_numpy(), rtol=1e-12)
    assert fast.trades[0].pnl == pytest.approx(events.trades[0].pnl, rel=1e-12)
