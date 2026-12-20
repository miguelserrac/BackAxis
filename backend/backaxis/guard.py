"""Overfitting guard: discrete, technical warnings about fragile configurations."""

from __future__ import annotations


def warnings_for(metrics: dict, req, n_params: int, has_split: bool) -> list[dict]:
    out: list[dict] = []
    trades = metrics.get("total_trades") or 0
    if trades < 30:
        out.append({"code": "few_trades", "trades": trades})
    if not has_split:
        out.append({"code": "no_oos"})
    if (req.commission_pct or 0) == 0 and (req.slippage_pct or 0) == 0 and (req.spread_pct or 0) == 0:
        out.append({"code": "zero_costs"})
    if (metrics.get("bars") or 0) < 250:
        out.append({"code": "short_history", "bars": metrics.get("bars")})
    if n_params and trades and trades < n_params * 10:
        out.append({"code": "params_vs_trades", "params": n_params, "trades": trades})
    sharpe = metrics.get("sharpe")
    if sharpe is not None and sharpe > 3 and trades < 100:
        out.append({"code": "too_good", "sharpe": round(sharpe, 2)})
    return out
