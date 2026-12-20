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


def _streaks(flags: list[bool]) -> tuple[int, int]:
    best_w = best_l = cur_w = cur_l = 0
    for f in flags:
        if f:
            cur_w, cur_l = cur_w + 1, 0
        else:
            cur_w, cur_l = 0, cur_l + 1
        best_w, best_l = max(best_w, cur_w), max(best_l, cur_l)
    return best_w, best_l


def compute_metrics(
    equity: pd.Series,
    benchmark: pd.Series,
    trades: Iterable[Trade],
    initial_capital: float,
    position: pd.Series | None = None,
    ppy: float | None = None,
) -> dict:
    trades = list(trades)
    idx = equity.index
    yrs = years_between(idx)
    ppy = float(ppy) if ppy else periods_per_year(idx)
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
        exposure = float((position != 0).mean())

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
    out.update(_pro_metrics(equity, rets, trades, final, initial_capital, len(wins), len(trades), gross_profit, gross_loss))
    return {k: (_finite(v) if isinstance(v, float) else v) for k, v in out.items()}


def _pro_metrics(equity: pd.Series, rets: pd.Series, trades: list[Trade], final: float, initial: float,
                 n_wins: int, n_trades: int, gross_profit: float, gross_loss: float) -> dict:
    r = rets.dropna().to_numpy()
    out: dict = {}
    pos, neg = r[r > 0].sum(), -r[r < 0].sum()
    out["omega"] = float(pos / neg) if neg > 0 else None
    dd_pct = (equity / equity.cummax() - 1.0).to_numpy() * 100.0
    out["ulcer_index"] = float(np.sqrt(np.mean(dd_pct**2))) if len(dd_pct) else None
    max_dd_cash = float((equity.cummax() - equity).max()) if len(equity) else 0.0
    out["recovery_factor"] = float((final - initial) / max_dd_cash) if max_dd_cash > 0 else None
    if len(r) > 2:
        out["var_95_pct"] = float(np.percentile(r, 5) * 100.0)
        out["var_99_pct"] = float(np.percentile(r, 1) * 100.0)
        tail = r[r <= np.percentile(r, 5)]
        out["cvar_95_pct"] = float(tail.mean() * 100.0) if len(tail) else None
        sd = r.std(ddof=0)
        out["skewness"] = float(((r - r.mean()) ** 3).mean() / sd**3) if sd > 0 else None
        out["kurtosis"] = float(((r - r.mean()) ** 4).mean() / sd**4 - 3.0) if sd > 0 else None
    else:
        out.update(var_95_pct=None, var_99_pct=None, cvar_95_pct=None, skewness=None, kurtosis=None)
    rs = np.array([t.r_multiple for t in trades if t.r_multiple is not None], dtype=float)
    basis = rs if len(rs) >= 2 else np.array([t.return_pct for t in trades], dtype=float)
    out["sqn"] = float(np.sqrt(len(basis)) * basis.mean() / basis.std(ddof=1)) if len(basis) >= 2 and basis.std(ddof=1) > 0 else None
    out["expectancy_r"] = float(rs.mean()) if len(rs) else None
    n_losses = n_trades - n_wins
    avg_win = gross_profit / n_wins if n_wins else None
    avg_loss = gross_loss / n_losses if n_losses else None
    out["payoff_ratio"] = float(avg_win / avg_loss) if avg_win and avg_loss else None
    if n_trades and out["payoff_ratio"]:
        w = n_wins / n_trades
        out["kelly_pct"] = float((w - (1 - w) / out["payoff_ratio"]) * 100.0)
    else:
        out["kelly_pct"] = None
    out["max_consec_wins"], out["max_consec_losses"] = _streaks([t.pnl > 0 for t in trades])
    out["long_trades"] = sum(1 for t in trades if t.direction == 1)
    out["short_trades"] = sum(1 for t in trades if t.direction == -1)
    out["total_financing"] = float(sum(t.financing for t in trades))
    return out
