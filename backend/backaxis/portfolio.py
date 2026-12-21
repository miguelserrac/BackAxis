"""Multi-asset portfolio backtester with rebalancing.

Prices of every component are aligned on the union calendar (forward-filled,
so markets closed on a given day simply contribute a zero return). Target
weights are recomputed at each rebalance date using only data up to that date
(inverse volatility uses trailing returns), and turnover pays commission +
slippage. Between rebalances holdings drift with prices.

Components quoted in different currencies are converted to the base currency
with historical FX rates before they are combined (see :mod:`backaxis.fx`);
any asset that could not be converted is named in the result's warnings.
"""

from __future__ import annotations

import contextvars
import math
import time
from concurrent.futures import ThreadPoolExecutor

import numpy as np
import pandas as pd

from .assets import periods_per_year, profile
from .backtest import data_status, notes_for
from .data import MarketData
from .fx import FxConverter, native_currency, resolve_base
from .data.cache import to_unix
from .i18n import num, tr
from .logbook import RunLog
from .metrics import compute_metrics
from .schemas import PortfolioRequest


def _rebalance_flags(index: pd.DatetimeIndex, rule: str) -> np.ndarray:
    if rule in ("none", "threshold"):
        return np.zeros(len(index), dtype=bool)
    idx = index.tz_localize(None) if index.tz is not None else index
    freq = {"monthly": "M", "quarterly": "Q", "annual": "Y"}[rule]
    period = pd.Series(idx.to_period(freq), index=index)
    # First bar of each new period (causal: no need to know the next bar's date).
    flags = (period != period.shift(1)).to_numpy(copy=True)
    flags[0] = False
    return flags


def merge_duplicates(symbols: list[str], weights: list[float] | None) -> tuple[list[str], list[float] | None, list[str]]:
    """Collapse repeated tickers (case-insensitive) into one component.

    Manual weights of the repeated rows are added together, so a basket such as
    ``QQQ 10 / GLD 80 / QQQ 10`` keeps its intent (QQQ 20 %, GLD 80 %) instead of
    silently falling back to equal weights. Returns the unique symbols (first
    spelling kept), their weights and the tickers that were merged.
    """
    if weights is not None and len(weights) != len(symbols):
        raise ValueError(tr("Manual weighting needs one weight per asset ({weights} weights for {symbols} assets)",
                            weights=len(weights), symbols=len(symbols)))
    order: dict[str, int] = {}
    unique: list[str] = []
    merged_w: list[float] = []
    dups: list[str] = []
    for i, raw in enumerate(symbols):
        sym = raw.strip()
        if not sym:
            continue
        key = sym.upper()
        w = float(weights[i]) if weights is not None else 0.0
        if key in order:
            if key not in dups:
                dups.append(key)
            merged_w[order[key]] += max(w, 0.0)
            continue
        order[key] = len(unique)
        unique.append(sym)
        merged_w.append(max(w, 0.0))
    return unique, (merged_w if weights is not None else None), dups


def run_portfolio(md: MarketData, req: PortfolioRequest) -> dict:
    log = RunLog()
    t0 = time.perf_counter()
    manual_weights = req.weights if req.weighting == "manual" else None
    if req.weighting == "manual" and not req.weights:
        raise ValueError(tr("Manual weighting needs one weight per asset ({weights} weights for {symbols} assets)",
                            weights=0, symbols=len(req.symbols)))
    symbols, manual_weights, duplicates = merge_duplicates(req.symbols, manual_weights)
    if not symbols:
        raise ValueError(tr("Add at least one asset to the portfolio"))
    if manual_weights is not None and sum(manual_weights) <= 0:
        raise ValueError(tr("Manual weights add up to zero"))
    ctx = contextvars.copy_context()

    def load(sym: str):
        return sym, md.get_candles(sym, req.timeframe, req.start, req.end, log=log, adjustment=req.price_adjustment)

    frames: dict[str, pd.Series] = {}
    with ThreadPoolExecutor(max_workers=min(6, len(symbols))) as pool:
        for sym, df in pool.map(lambda s: ctx.copy().run(load, s), symbols):
            frames[sym] = df["close"]

    # ------------------------------------------------- currency normalization
    currencies = {sym: native_currency(sym, req.currencies) for sym in symbols}
    base_ccy = resolve_base(req.base_currency, currencies)
    fx = FxConverter(md, req.timeframe, req.start, req.end, log)
    conversions = []
    warnings: list[dict] = []
    for key in duplicates:
        msg = tr("{symbol} appears more than once; its rows were merged into one component", symbol=key)
        log.warn(msg)
        warnings.append({"code": "duplicate_symbol", "symbol": key, "message": msg})
    for sym in symbols:
        converted, conv = fx.convert(sym, frames[sym], currencies[sym], base_ccy)
        frames[sym] = converted.dropna()
        conversions.append(conv.to_dict())
        if conv.status == "converted":
            log.info(tr("FX: {symbol} {src} → {dst} via {pairs}", symbol=sym, src=conv.currency, dst=base_ccy,
                        pairs=" × ".join(conv.legs)))
        elif conv.status == "partial":
            log.warn(conv.message or "")
            warnings.append({"code": "fx_partial", "symbol": sym, "message": conv.message})
        elif conv.status == "failed":
            log.warn(conv.message or "")
            warnings.append({"code": "fx_failed", "symbol": sym, "currency": conv.currency, "message": conv.message})
        elif conv.message:
            log.info(conv.message)
    native_left = sorted({c["currency"] for c in conversions if c["status"] == "failed"})
    if native_left:
        log.warn(tr("Mixed currencies: {symbols} not converted to {base}",
                    symbols=", ".join(c["symbol"] for c in conversions if c["status"] == "failed"), base=base_ccy))

    prices = pd.concat(frames, axis=1).sort_index().ffill().dropna()
    if len(prices) < 30:
        raise ValueError(tr("Not enough overlapping history between the selected assets"))
    index = prices.index
    n, k = prices.shape
    px = prices.to_numpy()
    rets = prices.pct_change().fillna(0.0)

    if manual_weights is not None:
        manual = np.asarray(manual_weights, dtype=float)
        manual = manual / manual.sum()
    else:
        manual = np.full(k, 1 / k)

    def target(i: int) -> np.ndarray:
        if req.weighting != "inverse_vol":
            return manual
        window = rets.iloc[max(1, i - req.vol_lookback + 1) : i + 1]
        vol = window.std().to_numpy()
        if len(window) < 5 or not np.all(np.isfinite(vol)) or np.any(vol <= 0):
            return np.full(k, 1 / k)
        inv = 1.0 / vol
        return inv / inv.sum()

    cost_rate = (req.commission_pct + req.slippage_pct) / 100.0
    flags = _rebalance_flags(index, req.rebalance)
    equity = np.empty(n)
    weights_hist: list[dict] = []
    # Initial allocation on the first bar.
    w0 = target(0)
    capital = req.initial_capital
    units = (capital * (1 - cost_rate) * w0) / px[0]
    total_costs = capital * cost_rate
    turnover = 1.0
    equity[0] = float(units @ px[0])
    weights_hist.append({"time": int(index[0].timestamp()), "weights": np.round(w0, 4).tolist()})
    for i in range(1, n):
        value = float(units @ px[i])
        current_w = units * px[i] / value if value > 0 else np.zeros(k)
        do = flags[i]
        tgt = target(i) if (do or req.rebalance == "threshold") else None
        if req.rebalance == "threshold" and tgt is not None:
            do = bool(np.max(np.abs(current_w - tgt)) * 100 >= req.threshold_pct)
        if do and value > 0:
            trade = np.abs(tgt - current_w).sum() / 2
            cost = value * trade * 2 * cost_rate
            value -= cost
            total_costs += cost
            turnover += trade
            units = value * tgt / px[i]
            weights_hist.append({"time": int(index[i].timestamp()), "weights": np.round(tgt, 4).tolist()})
        equity[i] = float(units @ px[i])

    eq = pd.Series(equity, index=index)
    prof = profile(symbols[0])
    ppy = periods_per_year(index, 365 if any(profile(s).asset_class == "crypto" for s in symbols) else prof.trading_days)

    bench_curve = None
    if req.benchmark:
        try:
            b = md.get_candles(req.benchmark, req.timeframe, req.start, req.end, log=log,
                               adjustment=req.price_adjustment)["close"]
            b_ccy = native_currency(req.benchmark, req.currencies)
            b, b_conv = fx.convert(req.benchmark, b, b_ccy, base_ccy)
            if b_conv.status == "failed":
                warnings.append({"code": "fx_failed", "symbol": req.benchmark, "currency": b_ccy, "message": b_conv.message})
            b = b.dropna()
            b = b.reindex(b.index.union(index)).ffill().reindex(index)
            bench_curve = (b / b.dropna().iloc[0] * req.initial_capital).bfill()
        except Exception as exc:
            log.warn(tr("Benchmark {symbol} unavailable: {error}", symbol=req.benchmark, error=exc))
    bench_for_metrics = bench_curve if bench_curve is not None else pd.Series(
        (prices / prices.iloc[0]).mean(axis=1).to_numpy() * req.initial_capital, index=index
    )
    metrics = compute_metrics(eq, bench_for_metrics, [], req.initial_capital, None, ppy)

    # Risk and return contributions (using average weights over the period).
    cov = rets.cov().to_numpy() * ppy
    avg_w = np.mean([w["weights"] for w in weights_hist], axis=0) if req.rebalance != "none" else w0
    port_var = float(avg_w @ cov @ avg_w)
    risk_contrib = (avg_w * (cov @ avg_w)) / port_var if port_var > 0 else np.zeros(k)
    ann_ret = rets.mean().to_numpy() * ppy
    ret_contrib = avg_w * ann_ret
    components = []
    for j, sym in enumerate(symbols):
        comp_eq = prices.iloc[:, j] / prices.iloc[0, j] * req.initial_capital
        m = compute_metrics(comp_eq, comp_eq, [], req.initial_capital, None, ppy)
        components.append(
            {
                "symbol": sym,
                "avg_weight_pct": float(avg_w[j] * 100),
                "risk_contribution_pct": float(risk_contrib[j] * 100),
                "return_contribution_pct": float(ret_contrib[j] * 100),
                "total_return_pct": m["total_return_pct"],
                "cagr_pct": m["cagr_pct"],
                "volatility_pct": m["volatility_pct"],
                "max_drawdown_pct": m["max_drawdown_pct"],
                "sharpe": m["sharpe"],
            }
        )
    corr = rets.iloc[1:].corr().round(4).to_numpy()

    step = max(1, math.ceil(n / 1500))
    keep = np.r_[np.arange(0, n - 1, step), n - 1]
    growth = (prices.iloc[keep] / prices.iloc[0] * 100).round(3)
    elapsed = time.perf_counter() - t0
    log.success(tr("Portfolio: {k} assets · {n} bars · return {ret}% · costs {costs}", k=k, n=n, ret=num(metrics["total_return_pct"], 2), costs=num(total_costs, 2)))
    return {
        "symbols": symbols,
        "t": to_unix(index[keep]).tolist(),
        "equity": np.round(equity[keep], 2).tolist(),
        "growth": {sym: growth[sym].tolist() for sym in symbols},
        "benchmark": None if bench_curve is None else np.round(bench_curve.to_numpy()[keep], 2).tolist(),
        # Only named when its curve exists; otherwise the KPI is the components' equal-weight buy & hold.
        "benchmark_symbol": req.benchmark if bench_curve is not None else None,
        "metrics": metrics,
        "components": components,
        "correlation": corr.tolist(),
        "weights_history": weights_hist[-120:],
        "rebalances": len(weights_hist) - 1,
        "turnover": float(turnover),
        "total_costs": float(total_costs),
        "elapsed_ms": elapsed * 1000,
        "fx": {"base_currency": base_ccy, "conversions": conversions},
        "warnings": warnings,
        "notes": notes_for(*(profile(s).asset_class for s in symbols)),
        "data_status": data_status(log, symbols[0], req.price_adjustment),
        "log": log.entries,
    }
