from __future__ import annotations

import math

import numpy as np
import pandas as pd
import pytest

from backaxis import metrics as M
from backaxis.engine import Trade


def curve(values, freq="D"):
    return pd.Series(values, index=pd.date_range("2020-01-01", periods=len(values), freq=freq, tz="UTC"), dtype=float)


def make_trade(pnl: float, days: int = 5, i: int = 1) -> Trade:
    t0 = pd.Timestamp("2021-01-01", tz="UTC")
    return Trade(i, 0, days, 0, t0, t0 + pd.Timedelta(days=days), 100, 100, 1, 0.5, 0.5, pnl, pnl / 1000, days, "Signal")


def test_max_drawdown_known_path():
    eq = curve([100, 120, 90, 130, 104, 140])
    assert M.max_drawdown(eq) == pytest.approx(90 / 120 - 1)


def test_cagr_doubling_over_two_years():
    assert M.cagr(100, 200, 2.0) == pytest.approx(math.sqrt(2) - 1)
    assert M.cagr(100, 0, 2.0) == -1.0


def test_sharpe_and_sortino_match_manual_formula():
    rng = np.random.default_rng(3)
    r = pd.Series(rng.normal(0.001, 0.01, 1000))
    ppy = 252
    expected = r.mean() / r.std(ddof=1) * math.sqrt(ppy)
    assert M.sharpe_ratio(r, ppy) == pytest.approx(expected)
    dd = math.sqrt(np.mean(np.minimum(r, 0) ** 2))
    assert M.sortino_ratio(r, ppy) == pytest.approx(r.mean() / dd * math.sqrt(ppy))
    assert M.sharpe_ratio(pd.Series([0.01, 0.01, 0.01]), ppy) is None  # zero volatility


def test_periods_per_year_infers_calendar():
    daily = curve(np.ones(366))
    assert M.periods_per_year(daily.index) == pytest.approx(365 / (365 / 365.25), rel=1e-6)
    business = pd.date_range("2020-01-01", "2021-12-31", freq="B", tz="UTC")
    assert 255 < M.periods_per_year(business) < 265


def test_compute_metrics_trade_statistics():
    eq = curve(np.linspace(10_000, 12_000, 400))
    bench = curve(np.linspace(10_000, 11_000, 400))
    trades = [make_trade(300, 4, 1), make_trade(-100, 2, 2), make_trade(200, 6, 3), make_trade(-50, 8, 4)]
    m = M.compute_metrics(eq, bench, trades, 10_000)
    assert m["total_return_pct"] == pytest.approx(20.0)
    assert m["benchmark_return_pct"] == pytest.approx(10.0)
    assert m["alpha_pct"] == pytest.approx(10.0)
    assert m["win_rate_pct"] == pytest.approx(50.0)
    assert m["profit_factor"] == pytest.approx(500 / 150)
    assert m["total_trades"] == 4
    assert m["avg_duration_days"] == pytest.approx(5.0)
    assert m["max_drawdown_pct"] == pytest.approx(0.0)
    assert m["total_commission"] == pytest.approx(4.0)
    years = (eq.index[-1] - eq.index[0]).total_seconds() / M.SECONDS_PER_YEAR
    assert m["cagr_pct"] == pytest.approx(((1.2) ** (1 / years) - 1) * 100)


def test_profit_factor_undefined_without_losses_and_json_safe():
    eq = curve([10_000, 10_100, 10_200])
    m = M.compute_metrics(eq, eq, [make_trade(100)], 10_000)
    assert m["profit_factor"] is None
    assert all(not (isinstance(v, float) and not math.isfinite(v)) for v in m.values())
