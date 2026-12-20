"""Execution realism: next-bar fills, costs, stops and absence of look-ahead bias."""

from __future__ import annotations

import numpy as np
import pandas as pd
import pytest

from backaxis.backtest import run_core
from backaxis.engine import EngineConfig, simulate
from backaxis.strategies import STRATEGIES

from .conftest import frame, make_ohlcv


def sig(n: int, at: list[int]) -> pd.Series:
    s = np.zeros(n, dtype=bool)
    s[at] = True
    return pd.Series(s)


def test_signal_executes_on_next_bar_open_with_slippage_and_commission():
    df = frame([(100, 101, 99, 100), (110, 112, 108, 111), (120, 121, 119, 120), (130, 131, 129, 130)])
    cfg = EngineConfig(initial_capital=10_000, commission=0.001, slippage=0.01)
    res = simulate(df, sig(4, [0]), sig(4, [1]), cfg)
    assert len(res.trades) == 1
    t = res.trades[0]
    # Signal on close of bar 0 → filled at OPEN of bar 1 (110), never at the close of bar 0 (100).
    assert t.entry_time == df.index[1]
    assert t.entry_price == pytest.approx(110 * 1.01)
    # Exit signal at close of bar 1 → filled at open of bar 2 (120) minus slippage.
    assert t.exit_time == df.index[2]
    assert t.exit_price == pytest.approx(120 * 0.99)
    shares = 10_000 / (110 * 1.01 * 1.001)
    assert t.shares == pytest.approx(shares)
    assert t.entry_fee == pytest.approx(shares * 110 * 1.01 * 0.001)
    assert t.exit_fee == pytest.approx(shares * 120 * 0.99 * 0.001)
    expected_cash = shares * 120 * 0.99 * (1 - 0.001)
    assert res.equity.iloc[-1] == pytest.approx(expected_cash)
    assert t.pnl == pytest.approx(expected_cash - 10_000)


def test_signal_on_last_bar_is_never_executed():
    df = frame([(100, 101, 99, 100)] * 5)
    res = simulate(df, sig(5, [4]), sig(5, []), EngineConfig())
    assert res.trades == []
    assert (res.equity == 10_000).all()


def test_equity_marks_to_market_and_open_position_closed_at_end():
    df = frame([(100, 100, 100, 100), (100, 100, 100, 100), (100, 110, 100, 110), (110, 120, 110, 120)])
    res = simulate(df, sig(4, [0]), sig(4, []), EngineConfig(commission=0, slippage=0))
    assert res.equity.iloc[2] == pytest.approx(11_000)
    assert res.trades[-1].exit_reason == "End of data"
    assert res.equity.iloc[-1] == pytest.approx(12_000)


def test_future_data_does_not_change_past_results():
    """Perturbing bars after index k must not alter equity or trades before k."""
    df = make_ohlcv(500)
    k = 300
    tampered = df.copy()
    rng = np.random.default_rng(1)
    tampered.iloc[k:, :4] *= rng.uniform(0.5, 1.5, size=(len(df) - k, 1))
    tampered["high"] = tampered[["open", "high", "close"]].max(axis=1)
    tampered["low"] = tampered[["open", "low", "close"]].min(axis=1)
    cfg = EngineConfig(stop_loss=0.05, take_profit=0.1)
    for sid in STRATEGIES:
        _, a, _ = run_core(df, STRATEGIES[sid], {}, cfg)
        _, b, _ = run_core(tampered, STRATEGIES[sid], {}, cfg)
        # Equity up to the close of bar k-1 only depends on data up to bar k-1.
        pd.testing.assert_series_equal(a.equity.iloc[:k], b.equity.iloc[:k], check_names=False, obj=sid)
        closed_a = [t.to_dict() for t in a.trades if t.exit_index < k]
        closed_b = [t.to_dict() for t in b.trades if t.exit_index < k]
        assert closed_a == closed_b, sid


def test_truncated_history_gives_identical_signals():
    """Signals at bar t computed on df[:t+1] equal those computed on the full history."""
    df = make_ohlcv(400)
    for sid, strat in STRATEGIES.items():
        full = strat.run(df, {})
        for cut in (120, 250, 399):
            part = strat.run(df.iloc[: cut + 1], {})
            assert (full.entries.iloc[: cut + 1].values == part.entries.values).all(), sid
            assert (full.exits.iloc[: cut + 1].values == part.exits.values).all(), sid


def test_entries_always_follow_their_signal_bar():
    df = make_ohlcv(800)
    for sid in STRATEGIES:
        signals, res, _ = run_core(df, STRATEGIES[sid], {}, EngineConfig())
        for t in res.trades:
            assert t.entry_index == t.signal_index + 1
            assert signals.entries.iloc[t.signal_index]
            assert t.entry_price == pytest.approx(df["open"].iloc[t.entry_index] * (1 + 0.0005))


def test_stop_loss_intrabar_and_gap():
    # Entry at open 100 on bar 1; bar 2 trades down to 94 → stop at 95.
    df = frame([(100, 100, 100, 100), (100, 101, 99, 100), (99, 99, 94, 96), (96, 97, 95, 96)])
    res = simulate(df, sig(4, [0]), sig(4, []), EngineConfig(commission=0, slippage=0, stop_loss=0.05))
    t = res.trades[0]
    assert t.exit_reason == "Stop-Loss" and t.exit_index == 2
    assert t.exit_price == pytest.approx(95.0)
    # Gap: bar 2 opens at 90, below the stop → filled at the open (worse than the stop).
    df2 = frame([(100, 100, 100, 100), (100, 101, 99, 100), (90, 92, 88, 91), (91, 92, 90, 91)])
    t2 = simulate(df2, sig(4, [0]), sig(4, []), EngineConfig(commission=0, slippage=0, stop_loss=0.05)).trades[0]
    assert t2.exit_price == pytest.approx(90.0)


def test_take_profit_and_conservative_same_bar_resolution():
    df = frame([(100, 100, 100, 100), (100, 101, 99, 100), (101, 111, 100, 105), (105, 106, 104, 105)])
    t = simulate(df, sig(4, [0]), sig(4, []), EngineConfig(commission=0, slippage=0, take_profit=0.10)).trades[0]
    assert t.exit_reason == "Take-Profit" and t.exit_price == pytest.approx(110.0)
    # Same bar touches both levels → stop-loss is assumed to happen first.
    df2 = frame([(100, 100, 100, 100), (100, 101, 99, 100), (100, 115, 90, 100), (100, 100, 100, 100)])
    t2 = simulate(df2, sig(4, [0]), sig(4, []), EngineConfig(commission=0, slippage=0, stop_loss=0.05, take_profit=0.10)).trades[0]
    assert t2.exit_reason == "Stop-Loss"


def test_position_size_keeps_cash_aside():
    df = frame([(100, 100, 100, 100), (100, 100, 100, 100), (200, 200, 200, 200), (200, 200, 200, 200)])
    res = simulate(df, sig(4, [0]), sig(4, [2]), EngineConfig(commission=0, slippage=0, position_size=0.5))
    # Half the capital doubles → +50 % on equity.
    assert res.equity.iloc[-1] == pytest.approx(15_000)


def test_no_reentry_until_new_signal_after_stop():
    df = frame([(100, 100, 100, 100), (100, 100, 100, 100), (100, 100, 80, 85)] + [(85, 86, 84, 85)] * 3)
    entries = sig(6, [0, 1])  # stale state-style signal on bar 1 must not re-open after the stop
    res = simulate(df, entries, sig(6, []), EngineConfig(commission=0, slippage=0, stop_loss=0.1))
    assert len(res.trades) == 1


def test_commission_and_slippage_reduce_returns():
    df = make_ohlcv(600)
    _, _, m0 = run_core(df, STRATEGIES["ma_cross"], {"fast": 10, "slow": 30}, EngineConfig(commission=0, slippage=0))
    _, _, m1 = run_core(df, STRATEGIES["ma_cross"], {"fast": 10, "slow": 30}, EngineConfig(commission=0.002, slippage=0.002))
    assert m1["total_trades"] == m0["total_trades"] > 0
    assert m1["total_return_pct"] < m0["total_return_pct"]
