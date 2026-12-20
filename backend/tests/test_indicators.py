from __future__ import annotations

import numpy as np
import pandas as pd
import pytest

from backaxis import indicators as ind
from backaxis.strategies import STRATEGIES, get_strategy

from .conftest import make_ohlcv


def test_sma_ema_basic():
    s = pd.Series(np.arange(1, 11, dtype=float))
    assert ind.sma(s, 3).iloc[-1] == pytest.approx(9.0)
    assert ind.sma(s, 3).isna().sum() == 2
    assert ind.ema(s, 3).iloc[-1] > ind.sma(s, 3).iloc[-2]


def test_rsi_bounds_and_extremes():
    df = make_ohlcv(300)
    r = ind.rsi(df["close"], 14).dropna()
    assert ((r >= 0) & (r <= 100)).all()
    up = pd.Series(np.arange(1, 50, dtype=float))
    assert ind.rsi(up, 14).iloc[-1] == pytest.approx(100.0)


def test_donchian_excludes_current_bar():
    high = pd.Series([1, 2, 3, 4, 10], dtype=float)
    low = pd.Series([1, 1, 1, 1, 1], dtype=float)
    upper, _ = ind.donchian(high, low, 3)
    assert upper.iloc[-1] == 4.0  # max of bars 1..3, not including the 10


def test_crossovers():
    a = pd.Series([1, 2, 3, 2, 1], dtype=float)
    b = pd.Series([2, 2, 2, 2, 2], dtype=float)
    assert ind.cross_above(a, b).tolist() == [False, False, True, False, False]
    assert ind.cross_below(a, b).tolist() == [False, False, False, False, True]


def test_all_strategies_produce_clean_boolean_signals():
    df = make_ohlcv(500)
    assert len(STRATEGIES) >= 5
    for sid, strat in STRATEGIES.items():
        s = strat.run(df, {})
        assert s.entries.dtype == bool and s.exits.dtype == bool
        assert len(s.entries) == len(df)
        assert s.entries.any(), f"{sid} never enters on synthetic data"


def test_param_validation_and_clamping():
    strat = get_strategy("ma_cross")
    with pytest.raises(ValueError):
        strat.run(make_ohlcv(100), {"fast": 50, "slow": 20})
    p = strat.resolve_params({"fast": "7.6", "slow": 100000, "ma_type": "bogus"})
    assert p == {"fast": 8, "slow": 400, "ma_type": "SMA"}
