"""Event-driven engine: equivalence with the vectorized engine, order types, exits, costs, risk."""

from __future__ import annotations

import numpy as np
import pandas as pd
import pytest

from backaxis.backtest import run_core
from backaxis.engine import EngineConfig, simulate, simulate_events, simulate_fast
from backaxis.strategies import STRATEGIES

from .conftest import frame, make_ohlcv


def sig(n: int, at: list[int]) -> np.ndarray:
    s = np.zeros(n, dtype=bool)
    s[at] = True
    return s


NO_COST = dict(commission=0.0, slippage=0.0)


@pytest.mark.parametrize("seed", [1, 2, 3])
def test_event_engine_matches_vectorized_engine(seed):
    df = make_ohlcv(700, seed=seed)
    configs = [
        EngineConfig(),
        EngineConfig(stop_loss=0.04, take_profit=0.08),
        EngineConfig(commission=0.002, slippage=0.001, position_size=0.6, stop_loss=0.03),
    ]
    for sid, strat in STRATEGIES.items():
        if strat.needs_benchmark:
            continue
        s = strat.run(df, {})
        for cfg in configs:
            a = simulate_fast(df, s.entries, s.exits, cfg)
            b = simulate_events(df, s.entries.values, s.exits.values, cfg)
            assert len(a.trades) == len(b.trades), (sid, cfg)
            np.testing.assert_allclose(a.equity.values, b.equity.values, rtol=1e-9, atol=1e-6, err_msg=sid)


def test_short_trade_profits_when_price_falls_and_pays_adverse_costs():
    df = frame([(100, 100, 100, 100), (100, 101, 99, 100), (90, 91, 89, 90), (80, 81, 79, 80)])
    cfg = EngineConfig(direction="short", commission=0.001, slippage=0.0, spread=0.002)
    res = simulate(df, sig(4, []), sig(4, []), cfg, short_entries=sig(4, [0]), short_exits=sig(4, [1]))
    t = res.trades[0]
    assert t.direction == -1
    assert t.entry_price == pytest.approx(100 * (1 - 0.001))  # sell at the bid (half spread)
    assert t.exit_price == pytest.approx(90 * (1 + 0.001))  # buy back at the ask
    assert t.pnl > 0
    qty = t.shares
    expected = qty * (t.entry_price - t.exit_price) - t.entry_fee - t.exit_fee
    assert t.pnl == pytest.approx(expected)
    assert res.equity.iloc[-1] == pytest.approx(10_000 + t.pnl)


def test_borrow_cost_accrues_on_short_positions():
    rows = [(100, 100, 100, 100)] * 40
    df = frame(rows)
    cfg = EngineConfig(direction="short", borrow_rate=0.365, **NO_COST)
    res = simulate(df, sig(40, []), sig(40, []), cfg, short_entries=sig(40, [0]), short_exits=sig(40, [30]))
    t = res.trades[0]
    # ~30 daily accruals of 0.1 % of notional each.
    assert t.financing == pytest.approx(t.shares * 100 * 0.365 * 30 / 365.25, rel=0.05)
    assert t.pnl == pytest.approx(-t.financing)


def test_limit_order_fills_only_when_touched_and_pays_maker_fee():
    df = frame([(100, 100, 100, 100), (100, 101, 99.5, 100), (99, 99, 97, 98), (98, 99, 97, 98)])
    cfg = EngineConfig(order_type="limit", order_offset=0.02, order_valid_bars=3, commission=0.002, commission_maker=0.0005, slippage=0)
    res = simulate(df, sig(4, [0]), sig(4, []), cfg)
    t = res.trades[0]
    assert t.entry_index == 2  # bar 1 low 99.5 > limit 98, bar 2 low 97 touches it
    assert t.entry_price == pytest.approx(98.0)
    assert t.entry_fee == pytest.approx(t.shares * 98.0 * 0.0005)


def test_stop_entry_triggers_on_breakout_and_expires_otherwise():
    df = frame([(100, 100, 100, 100), (100, 101, 99, 100), (100, 106, 99, 105), (105, 106, 104, 105)])
    hit = simulate(df, sig(4, [0]), sig(4, []), EngineConfig(order_type="stop", order_offset=0.05, order_valid_bars=2, **NO_COST))
    assert hit.trades[0].entry_index == 2 and hit.trades[0].entry_price == pytest.approx(105.0)
    miss = simulate(df, sig(4, [0]), sig(4, []), EngineConfig(order_type="stop", order_offset=0.05, order_valid_bars=1, **NO_COST))
    assert miss.trades == []


def test_trailing_stop_uses_only_previous_bars():
    df = frame([(100, 100, 100, 100), (100, 100, 100, 100), (100, 120, 99, 118), (118, 119, 105, 106), (106, 107, 105, 106)])
    res = simulate(df, sig(5, [0]), sig(5, []), EngineConfig(trailing_stop=0.10, **NO_COST))
    t = res.trades[0]
    # High of bar 2 (120) sets the trail at 108 for bar 3; bar 2 itself cannot be stopped by its own high.
    assert t.exit_reason == "Trailing stop" and t.exit_index == 3
    assert t.exit_price == pytest.approx(108.0)


def test_breakeven_moves_stop_to_entry_plus_costs():
    df = frame([(100, 100, 100, 100), (100, 100, 100, 100), (100, 106, 100, 105), (105, 105, 99, 100), (100, 100, 100, 100)])
    cfg = EngineConfig(stop_loss=0.05, breakeven_trigger=0.05, commission=0.001, slippage=0)
    t = simulate(df, sig(5, [0]), sig(5, []), cfg).trades[0]
    assert t.exit_reason == "Break-even" and t.exit_index == 3
    assert t.exit_price == pytest.approx(100 * 1.002)


def test_scale_out_then_target():
    df = frame([(100, 100, 100, 100), (100, 100, 100, 100), (100, 106, 100, 105), (105, 111, 104, 110), (110, 110, 110, 110)])
    cfg = EngineConfig(scale_out_trigger=0.05, scale_out_fraction=0.5, take_profit=0.10, **NO_COST)
    t = simulate(df, sig(5, [0]), sig(5, []), cfg).trades[0]
    assert t.partial_exits == 1 and t.exit_reason == "Take-Profit"
    assert t.exit_price == pytest.approx((105 + 110) / 2)  # half at TP1, half at TP2
    assert t.pnl == pytest.approx(t.shares * 0.5 * 5 + t.shares * 0.5 * 10)


def test_time_stop_exits_stalled_trades():
    df = frame([(100, 100.5, 99.5, 100)] * 12)
    t = simulate(df, sig(12, [0]), sig(12, []), EngineConfig(time_stop_bars=5, time_stop_min_return=0.01, **NO_COST)).trades[0]
    assert t.exit_reason == "Time stop" and t.bars_held == 6


def test_pyramiding_respects_max_entries():
    df = make_ohlcv(200)
    entries = np.ones(200, dtype=bool)
    res = simulate(df, entries, sig(200, [150]), EngineConfig(max_entries=3, position_size=0.3, **NO_COST))
    concurrent = [t for t in res.trades if t.entry_index < 150]
    assert len(concurrent) == 3


def test_risk_sizing_loses_risk_fraction_at_stop():
    df = frame([(100, 100, 100, 100), (100, 100, 100, 100), (100, 100, 94, 95), (95, 95, 95, 95)])
    cfg = EngineConfig(sizing="risk", risk_per_trade=0.01, stop_loss=0.05, max_leverage=10, **NO_COST)
    t = simulate(df, sig(4, [0]), sig(4, []), cfg).trades[0]
    assert t.exit_reason == "Stop-Loss"
    assert t.pnl == pytest.approx(-100.0, rel=1e-6)  # 1 % of 10,000
    assert t.r_multiple == pytest.approx(-1.0)


def test_min_commission_and_cooldown_after_stop():
    df = frame([(100, 100, 100, 100), (100, 100, 100, 100), (100, 100, 94, 95)] + [(95, 96, 94, 95)] * 6)
    entries = np.ones(9, dtype=bool)
    res = simulate(df, entries, sig(9, []), EngineConfig(stop_loss=0.05, cooldown_bars=4, min_commission=25, commission=0, slippage=0))
    assert res.trades[0].entry_fee == pytest.approx(25.0)
    assert res.trades[1].signal_index >= res.trades[0].exit_index + 4


def test_trend_filter_blocks_counter_trend_entries():
    rng = np.arange(300, dtype=float)
    close = 200 - rng * 0.5  # steady downtrend
    df = frame([(c, c + 0.2, c - 0.2, c) for c in close])
    res = simulate(df, np.ones(300, dtype=bool), sig(300, []), EngineConfig(trend_filter_ema=50, **NO_COST))
    assert res.trades == []


def test_loss_streak_circuit_breaker_pauses_trading():
    rows = []
    for _ in range(12):
        rows += [(100, 100, 100, 100), (100, 100, 94, 95)]
    df = frame(rows)
    res = simulate(df, np.ones(len(rows), dtype=bool), sig(len(rows), []),
                   EngineConfig(stop_loss=0.05, max_consecutive_losses=3, loss_pause_bars=6, **NO_COST))
    kinds = [e["kind"] for e in res.events]
    assert "loss_streak" in kinds
    first = next(e for e in res.events if e["kind"] == "loss_streak")
    assert all(not (first["index"] < t.signal_index < first["index"] + 6) for t in res.trades)


def test_advanced_engine_has_no_lookahead():
    df = make_ohlcv(600, seed=4)
    k = 350
    tampered = df.copy()
    tampered.iloc[k:, :4] *= np.random.default_rng(9).uniform(0.6, 1.4, size=(len(df) - k, 1))
    tampered["high"] = tampered[["open", "high", "close"]].max(axis=1)
    tampered["low"] = tampered[["open", "low", "close"]].min(axis=1)
    cfg = EngineConfig(direction="both", stop_atr=2.0, trailing_atr=3.0, breakeven_trigger_r=1.0, scale_out_trigger_r=1.5,
                       sizing="risk", max_leverage=3, trend_filter_ema=50, spread=0.001, borrow_rate=0.05,
                       max_dd_limit=0.15, dd_action="reduce", max_consecutive_losses=4, time_stop_bars=40)
    for sid, strat in STRATEGIES.items():
        if strat.needs_benchmark:
            continue
        _, a, _ = run_core(df, strat, strat.resolve_params({}), cfg)
        _, b, _ = run_core(tampered, strat, strat.resolve_params({}), cfg)
        pd.testing.assert_series_equal(a.equity.iloc[:k], b.equity.iloc[:k], check_names=False, obj=sid)
        assert [t.to_dict() for t in a.trades if t.exit_index < k] == [t.to_dict() for t in b.trades if t.exit_index < k], sid
