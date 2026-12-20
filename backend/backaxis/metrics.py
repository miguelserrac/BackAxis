"""Performance metrics computed from an equity curve and a list of trades."""

from __future__ import annotations

import math
from typing import Iterable

import numpy as np
import pandas as pd

from .engine import Trade

SECONDS_PER_YEAR = 365.25 * 24 * 3600


def _finite(x: float | None) -> float | None:
    if x is None:
        return None
    x = float(x)
    return x if math.isfinite(x) else None


def years_between(index: pd.DatetimeIndex) -> float:
    if len(index) < 2:
        return 0.0
    return max((index[-1] - index[0]).total_seconds() / SECONDS_PER_YEAR, 1e-9)


def periods_per_year(index: pd.DatetimeIndex) -> float:
    """Observed bars per year (252-ish for equities, 365 for crypto daily...)."""
    yrs = years_between(index)
    if yrs <= 0:
        return 252.0
    return (len(index) - 1) / yrs


def drawdown(equity: pd.Series) -> pd.Series:
    peak = equity.cummax()
    return equity / peak - 1.0


def max_drawdown(equity: pd.Series) -> float:
    return float(drawdown(equity).min()) if len(equity) else 0.0


def sharpe_ratio(returns: pd.Series, ppy: float, rf: float = 0.0) -> float | None:
    r = returns.dropna() - rf / ppy
    if len(r) < 2:
        return None
    sd = r.std(ddof=1)
    if not sd or not math.isfinite(sd):
        return None
    return float(r.mean() / sd * math.sqrt(ppy))


def sortino_ratio(returns: pd.Series, ppy: float, rf: float = 0.0) -> float | None:
    r = returns.dropna() - rf / ppy
    if len(r) < 2:
        return None
    downside = np.sqrt(np.mean(np.minimum(r.to_numpy(), 0.0) ** 2))
    if downside == 0 or not math.isfinite(downside):
        return None
    return float(r.mean() / downside * math.sqrt(ppy))


def cagr(start_value: float, end_value: float, years: float) -> float | None:
    if years <= 0 or start_value <= 0:
        return None
    if end_value <= 0:
        return -1.0
    return float((end_value / start_value) ** (1.0 / years) - 1.0)


def compute_metrics(
    equity: pd.Series,
    benchmark: pd.Series,
    trades: Iterable[Trade],
    initial_capital: float,
    position: pd.Series | None = None,
) -> dict:
    trades = list(trades)
    idx = equity.index
    yrs = years_between(idx)
    ppy = periods_per_year(idx)
    rets = equity.pct_change().iloc[1:]
    bench_rets = benchmark.pct_change().iloc[1:]

    final = float(equity.iloc[-1]) if len(equity) else initial_capital
    total_ret = final / initial_capital - 1.0
    bench_ret = float(benchmark.iloc[-1] / benchmark.iloc[0] - 1.0) if len(benchmark) else 0.0

    pnls = np.array([t.pnl for t in trades], dtype=float)
    wins = pnls[pnls > 0]
    losses = pnls[pnls < 0]
    gross_profit = float(wins.sum()) if len(wins) else 0.0
    gross_loss = float(-losses.sum()) if len(losses) else 0.0
    if gross_loss > 0:
        profit_factor: float | None = gross_profit / gross_loss
    else:
        profit_factor = None  # undefined (no losing trades)

    durations_s = np.array([(t.exit_time - t.entry_time).total_seconds() for t in trades], dtype=float)
    bars_held = np.array([t.bars_held for t in trades], dtype=float)
    trade_rets = np.array([t.return_pct for t in trades], dtype=float)

    beta = None
    if len(rets) > 2 and bench_rets.var() > 0:
        beta = float(np.cov(rets.fillna(0), bench_rets.fillna(0))[0, 1] / bench_rets.var())

    mdd = max_drawdown(equity)
    strat_cagr = cagr(initial_capital, final, yrs)
    bench_cagr = cagr(float(benchmark.iloc[0]), float(benchmark.iloc[-1]), yrs) if len(benchmark) else None
    vol = float(rets.std(ddof=1) * math.sqrt(ppy)) if len(rets) > 1 else None

    exposure = None
    if position is not None and len(position):
        exposure = float((position > 0).mean())

    out = {
        "initial_capital": initial_capital,
        "final_equity": final,
        "net_profit": final - initial_capital,
        "total_return_pct": total_ret * 100.0,
        "cagr_pct": None if strat_cagr is None else strat_cagr * 100.0,
        "benchmark_return_pct": bench_ret * 100.0,
        "benchmark_cagr_pct": None if bench_cagr is None else bench_cagr * 100.0,
        "alpha_pct": (total_ret - bench_ret) * 100.0,
        "beta": beta,
        "max_drawdown_pct": mdd * 100.0,
        "benchmark_max_drawdown_pct": max_drawdown(benchmark) * 100.0,
        "volatility_pct": None if vol is None else vol * 100.0,
        "sharpe": sharpe_ratio(rets, ppy),
        "sortino": sortino_ratio(rets, ppy),
        "benchmark_sharpe": sharpe_ratio(bench_rets, ppy),
        "calmar": (strat_cagr / abs(mdd)) if (strat_cagr is not None and mdd < 0) else None,
        "win_rate_pct": (len(wins) / len(trades) * 100.0) if trades else None,
        "profit_factor": profit_factor,
        "total_trades": len(trades),
        "winning_trades": int(len(wins)),
        "losing_trades": int(len(losses)),
        "avg_trade_pct": float(trade_rets.mean() * 100.0) if len(trade_rets) else None,
        "best_trade_pct": float(trade_rets.max() * 100.0) if len(trade_rets) else None,
        "worst_trade_pct": float(trade_rets.min() * 100.0) if len(trade_rets) else None,
        "avg_win": float(wins.mean()) if len(wins) else None,
        "avg_loss": float(losses.mean()) if len(losses) else None,
        "expectancy": float(pnls.mean()) if len(pnls) else None,
        "avg_duration_days": float(durations_s.mean() / 86400.0) if len(durations_s) else None,
        "avg_bars_held": float(bars_held.mean()) if len(bars_held) else None,
        "total_commission": float(sum(t.commission for t in trades)),
        "exposure_pct": None if exposure is None else exposure * 100.0,
        "years": yrs,
        "bars": int(len(equity)),
        "periods_per_year": ppy,
    }
    return {k: (_finite(v) if isinstance(v, float) else v) for k, v in out.items()}
