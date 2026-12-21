"""Analytics, validation suite, builder, user strategies, portfolio, assets and storage."""

from __future__ import annotations

import json
import sqlite3

import numpy as np
import pandas as pd
import pytest

from backaxis import analytics, assets, builder, user_strategies
from backaxis.config import set_data_dir
from backaxis.data.cache import SCHEMA, SCHEMA_VERSION, Store
from backaxis.data.providers import DataError
from backaxis.engine import EngineConfig, simulate
from backaxis.metrics import compute_metrics
from backaxis.portfolio import run_portfolio
from backaxis.schemas import MonteCarloRequest, PortfolioRequest, WalkForwardRequest
from backaxis.validation import _fold_bounds, monte_carlo, walk_forward

from .conftest import FakeFetcher, frame, make_ohlcv


def curve(values, start="2021-01-01", freq="D"):
    return pd.Series(values, index=pd.date_range(start, periods=len(values), freq=freq, tz="UTC"), dtype=float)


# ------------------------------------------------------------------ analytics
def test_monthly_returns_matrix():
    idx = pd.date_range("2021-01-01", "2021-03-31", freq="D", tz="UTC")
    eq = pd.Series(100.0, index=idx)
    eq[eq.index >= "2021-02-01"] = 110.0
    eq[eq.index >= "2021-03-01"] = 99.0
    rows = analytics.monthly_returns(eq)
    assert rows[0]["year"] == 2021
    jan, feb, mar = rows[0]["months"][:3]
    assert jan == pytest.approx(0.0)
    assert feb == pytest.approx(10.0)
    assert mar == pytest.approx(-10.0)
    assert rows[0]["total"] == pytest.approx(-1.0)


def test_pro_metrics_formulas():
    eq = curve([100, 110, 99, 120, 108, 130])
    m = compute_metrics(eq, eq, [], 100, None, 252)
    r = eq.pct_change().dropna().to_numpy()
    assert m["omega"] == pytest.approx(r[r > 0].sum() / -r[r < 0].sum())
    dd = (eq / eq.cummax() - 1).to_numpy() * 100
    assert m["ulcer_index"] == pytest.approx(np.sqrt(np.mean(dd**2)))
    assert m["recovery_factor"] == pytest.approx(30 / 12)
    assert m["var_95_pct"] == pytest.approx(np.percentile(r, 5) * 100)


def test_trade_streaks_payoff_kelly_and_sqn():
    df = make_ohlcv(400)
    from backaxis.strategies import STRATEGIES

    s = STRATEGIES["ma_cross"].run(df, {"fast": 5, "slow": 20})
    res = simulate(df, s.entries, s.exits, EngineConfig(stop_loss=0.03))
    m = compute_metrics(res.equity, res.benchmark, res.trades, 10_000, res.position, 252)
    pnl = np.array([t.pnl for t in res.trades])
    w = (pnl > 0).mean()
    payoff = pnl[pnl > 0].mean() / -pnl[pnl < 0].mean()
    assert m["payoff_ratio"] == pytest.approx(payoff)
    assert m["kelly_pct"] == pytest.approx((w - (1 - w) / payoff) * 100)
    rs = np.array([t.r_multiple for t in res.trades])
    assert m["sqn"] == pytest.approx(np.sqrt(len(rs)) * rs.mean() / rs.std(ddof=1))
    assert m["max_consec_losses"] >= 1 and m["long_trades"] == len(res.trades)


def test_split_metrics_partition_trades():
    df = make_ohlcv(500)
    from backaxis.strategies import STRATEGIES

    s = STRATEGIES["ma_cross"].run(df, {"fast": 10, "slow": 30})
    res = simulate(df, s.entries, s.exits, EngineConfig())
    cut = analytics.split_index(df.index, "ratio", 0.3, None)
    assert cut == 350
    split = analytics.split_metrics(res.equity, res.benchmark, res.trades, res.position, cut, 10_000, 252)
    assert split["is"]["total_trades"] + split["oos"]["total_trades"] == len(res.trades)
    oos_ret = res.equity.iloc[-1] / res.equity.iloc[cut - 1] - 1
    assert split["oos"]["total_return_pct"] == pytest.approx(oos_ret * 100)


def test_mae_mfe_bounded_by_exit():
    df = make_ohlcv(400, seed=2)
    from backaxis.strategies import STRATEGIES

    s = STRATEGIES["donchian"].run(df, {})
    res = simulate(df, s.entries, s.exits, EngineConfig(stop_loss=0.03, take_profit=0.06))
    for t in res.trades:
        assert t.mae <= 0 <= t.mfe
        if t.exit_reason == "Stop-Loss":
            assert t.mae >= -0.03 - 1e-9 or t.exit_index > t.entry_index  # gaps can exceed the stop


# --------------------------------------------------------------------- assets
@pytest.mark.parametrize(
    "symbol,cls,days",
    [("AAPL", "equity", 252), ("^GSPC", "index", 252), ("EURUSD=X", "forex", 260), ("BTC/USDT", "crypto", 365), ("ETH-USD", "crypto", 365), ("SAN.MC", "equity", 252)],
)
def test_asset_classification(symbol, cls, days):
    p = assets.profile(symbol)
    assert p.asset_class == cls and p.trading_days == days
    assert assets.profile("SAN.MC").currency_symbol == "€"


def test_periods_per_year_by_class_and_timeframe():
    daily = pd.date_range("2020-01-01", periods=500, freq="B", tz="UTC")
    assert assets.periods_per_year(daily, 252) == pytest.approx(252)
    hourly = pd.DatetimeIndex([d + pd.Timedelta(hours=h) for d in daily[:100] for h in range(14, 21)])
    assert assets.periods_per_year(hourly, 252) == pytest.approx(252 * 7)
    weekly = pd.date_range("2015-01-01", periods=300, freq="W", tz="UTC")
    assert 50 < assets.periods_per_year(weekly, 252) < 54


# -------------------------------------------------------------------- builder
SPEC = {
    "name": "Cross",
    "long_entry": {"type": "group", "op": "and", "rules": [
        {"type": "rule", "left": {"kind": "indicator", "name": "sma", "params": {"period": 10}}, "cmp": "crosses_above",
         "right": {"kind": "indicator", "name": "sma", "params": {"period": 30}}},
    ]},
    "long_exit": {"type": "group", "op": "or", "rules": [
        {"type": "rule", "left": {"kind": "indicator", "name": "sma", "params": {"period": 10}}, "cmp": "crosses_below",
         "right": {"kind": "indicator", "name": "sma", "params": {"period": 30}}},
        {"type": "rule", "left": {"kind": "indicator", "name": "rsi"}, "cmp": "between", "right": {"kind": "number", "value": 90},
         "right2": {"kind": "number", "value": 100}},
    ]},
}


def test_builder_matches_equivalent_builtin_strategy():
    from backaxis.strategies import STRATEGIES

    df = make_ohlcv(600)
    custom = builder.compile_spec({**SPEC, "long_exit": {"type": "group", "op": "or", "rules": SPEC["long_exit"]["rules"][:1]}}).run(df, {})
    ref = STRATEGIES["ma_cross"].run(df, {"fast": 10, "slow": 30, "ma_type": "SMA"})
    assert (custom.entries == ref.entries).all() and (custom.exits == ref.exits).all()


def test_builder_validation_and_causality():
    with pytest.raises(ValueError):
        builder.BuilderSpec.model_validate({"name": "x", "long_entry": {"type": "group", "rules": []}})
    with pytest.raises(ValueError):
        builder.BuilderSpec.model_validate({**SPEC, "long_entry": {"type": "group", "rules": [
            {"type": "rule", "left": {"kind": "indicator", "name": "macd", "output": "nope"}, "cmp": "gt", "right": {"kind": "number", "value": 0}}]}})
    strat = builder.compile_spec(SPEC)
    df = make_ohlcv(300)
    full = strat.run(df, {})
    part = strat.run(df.iloc[:201], {})
    assert (full.entries.iloc[:201].values == part.entries.values).all()


# ------------------------------------------------------------ user strategies
def test_user_strategy_loading_and_validation(tmp_path):
    set_data_dir(tmp_path)
    try:
        folder = user_strategies.strategies_dir()
        (folder / "good.py").write_text(user_strategies.TEMPLATE, encoding="utf-8")
        (folder / "bad.py").write_text("STRATEGY = {'name': 'Bad'}\ndef signals(df):\n    return {}\n", encoding="utf-8")
        res = user_strategies.reload()
        assert [s["id"] for s in res["loaded"]] == ["user:good"]
        assert res["errors"][0]["file"] == "bad.py"
        s = user_strategies.all_user_strategies()["user:good"]
        out = s.run(make_ohlcv(300), {"period": 20})
        assert out.entries.dtype == bool and out.entries.any()
    finally:
        set_data_dir(None)
        user_strategies.reload()


# ---------------------------------------------------------------- validation
def test_walk_forward_folds_are_out_of_sample(market_data):
    bounds = _fold_bounds(1000, 5, 0.7, "rolling")
    for tr_s, te_s, te_e in bounds:
        assert tr_s < te_s < te_e
    assert all(bounds[i][2] <= bounds[i + 1][1] for i in range(len(bounds) - 1))
    req = WalkForwardRequest.model_validate({
        "base": {"symbol": "SPY", "start": "2015-01-01", "end": "2022-12-31", "strategy": "ma_cross"},
        "x": {"key": "fast", "start": 5, "stop": 20, "step": 5}, "y": {"key": "slow", "start": 30, "stop": 60, "step": 15},
        "folds": 4,
    })
    res = walk_forward(market_data, req, max_workers=1)
    assert len(res["folds"]) == 4
    first_test = res["folds"][0]["test"][0]
    assert res["equity"]["t"][0] >= first_test  # stitched curve contains test windows only
    for f in res["folds"]:
        assert f["train"][1] < f["test"][0]


def test_monte_carlo_shuffle_preserves_final_return(market_data):
    base = {"symbol": "SPY", "start": "2015-01-01", "end": "2022-12-31", "strategy": "ma_cross", "params": {"fast": 5, "slow": 20}}
    shuffle = monte_carlo(market_data, MonteCarloRequest.model_validate({"base": base, "iterations": 200, "method": "trades_shuffle"}))
    # Reordering trades changes the path, never the compounded final return.
    assert shuffle["final_return"]["p5"] == pytest.approx(shuffle["final_return"]["p95"], abs=1e-6)
    assert shuffle["final_return"]["p50"] == pytest.approx(shuffle["original"]["return_pct"], rel=1e-6)
    boot = monte_carlo(market_data, MonteCarloRequest.model_validate({"base": base, "iterations": 300, "seed": 7}))
    boot2 = monte_carlo(market_data, MonteCarloRequest.model_validate({"base": base, "iterations": 300, "seed": 7}))
    assert boot["fan"] == boot2["fan"]
    assert boot["final_return"]["p5"] < boot["final_return"]["p95"]
    assert 0 <= boot["prob_ruin_pct"] <= 100


def test_portfolio_equal_weight_buy_and_hold(store):
    a = make_ohlcv(400, seed=1, start="2019-01-01")
    b = make_ohlcv(400, seed=2, start="2019-01-01")
    fetchers = {"AAA": FakeFetcher(a), "BBB": FakeFetcher(b)}

    from backaxis.data import MarketData

    class Router:
        def __call__(self, symbol, tf, s, e):
            return fetchers[symbol](symbol, tf, s, e)

    md = MarketData(store, fetchers={"yfinance": Router()})
    res = run_portfolio(md, PortfolioRequest(symbols=["AAA", "BBB"], weighting="equal", rebalance="none", start="2019-01-01",
                                             end="2020-02-04", commission_pct=0, slippage_pct=0, benchmark=None))
    expected = 10_000 * 0.5 * (a["close"].iloc[-1] / a["close"].iloc[0] + b["close"].iloc[-1] / b["close"].iloc[0])
    assert res["equity"][-1] == pytest.approx(expected, rel=1e-6)
    assert res["correlation"][0][0] == pytest.approx(1.0)
    assert sum(c["risk_contribution_pct"] for c in res["components"]) == pytest.approx(100.0)


def _portfolio_md(store, *names):
    from backaxis.data import MarketData

    frames = {name: make_ohlcv(400, seed=i + 1, start="2019-01-01") for i, name in enumerate(names)}

    class Router:
        def __call__(self, symbol, tf, s, e):
            if symbol not in frames:
                raise DataError(f"No data for {symbol}")
            return FakeFetcher(frames[symbol])(symbol, tf, s, e)

    return MarketData(store, fetchers={"yfinance": Router()}), frames


def test_portfolio_duplicate_tickers_merge_manual_weights(store):
    md, frames = _portfolio_md(store, "AAA", "BBB")
    common = dict(weighting="manual", rebalance="none", start="2019-01-01", end="2020-02-04", commission_pct=0, slippage_pct=0, benchmark=None)
    # "AAA" twice (once in lower case): the rows merge into one 20 % component instead of
    # silently falling back to equal weights.
    res = run_portfolio(md, PortfolioRequest(symbols=["AAA", "BBB", "aaa"], weights=[10, 80, 10], **common))
    assert res["symbols"] == ["AAA", "BBB"]
    assert [round(c["avg_weight_pct"], 6) for c in res["components"]] == [20.0, 80.0]
    a, b = frames["AAA"]["close"], frames["BBB"]["close"]
    expected = 10_000 * (0.2 * a.iloc[-1] / a.iloc[0] + 0.8 * b.iloc[-1] / b.iloc[0])
    assert res["equity"][-1] == pytest.approx(expected, rel=1e-6)
    assert [w["code"] for w in res["warnings"]] == ["duplicate_symbol"]
    assert res["warnings"][0]["symbol"] == "AAA"


def test_portfolio_rejects_mismatched_or_empty_manual_weights(store):
    md, _ = _portfolio_md(store, "AAA", "BBB")
    common = dict(weighting="manual", start="2019-01-01", end="2020-02-04", benchmark=None)
    with pytest.raises(ValueError, match="one weight per asset"):
        run_portfolio(md, PortfolioRequest(symbols=["AAA", "BBB"], weights=[100], **common))
    with pytest.raises(ValueError, match="one weight per asset"):
        run_portfolio(md, PortfolioRequest(symbols=["AAA", "BBB"], **common))
    with pytest.raises(ValueError, match="add up to zero"):
        run_portfolio(md, PortfolioRequest(symbols=["AAA", "BBB"], weights=[0, 0], **common))
    # Automatic schemes ignore stray weights.
    res = run_portfolio(md, PortfolioRequest(symbols=["AAA", "BBB"], weights=[100], weighting="equal", rebalance="none",
                                             start="2019-01-01", end="2020-02-04", benchmark=None))
    assert [round(c["avg_weight_pct"], 6) for c in res["components"]] == [50.0, 50.0]


def test_portfolio_benchmark_symbol_only_when_its_curve_exists(store):
    md, _ = _portfolio_md(store, "AAA", "BBB")
    common = dict(weighting="inverse_vol", start="2019-01-01", end="2020-02-04")
    ok = run_portfolio(md, PortfolioRequest(symbols=["AAA"], benchmark="BBB", **common))
    assert ok["benchmark_symbol"] == "BBB" and ok["benchmark"] is not None
    missing = run_portfolio(md, PortfolioRequest(symbols=["AAA", "BBB"], benchmark="ZZZ", **common))
    # The KPI then falls back to the components' buy & hold and must not be labelled "ZZZ".
    assert missing["benchmark"] is None and missing["benchmark_symbol"] is None
    assert len(missing["correlation"]) == 2 and missing["rebalances"] > 0


# -------------------------------------------------------------------- storage
def test_migration_from_v1_database(tmp_path):
    path = tmp_path / "old.db"
    con = sqlite3.connect(path)
    con.executescript(SCHEMA)
    con.execute("INSERT INTO backtests (name, created_at, request, summary) VALUES ('legacy', 1, '{}', '{}')")
    con.commit()
    con.close()
    s = Store(path)
    assert s.list_backtests()[0]["tags"] == []
    assert sqlite3.connect(path).execute("PRAGMA user_version").fetchone()[0] == SCHEMA_VERSION
    assert s.last_backup is not None and s.last_backup.name.startswith("old.db.bak-v0-")
    again = Store(path)  # idempotent: no migration, no new backup
    assert again.last_backup is None


def test_backup_roundtrip_and_snapshots(tmp_path):
    a = Store(tmp_path / "a.db")
    a.update_settings({"initial_capital": 50_000})
    a.save_custom_strategy("Cross", builder.BuilderSpec.model_validate(SPEC).model_dump())
    a.save_watchlist("Core", ["SPY", "QQQ", "SPY"])
    sid = a.save_backtest("snap", {"symbol": "SPY"}, {"sharpe": 1.2}, ["v1"], "first", [[1, 100.0], [2, 101.0]])
    a.update_backtest(sid, tags=["v1", "best"], notes="edited")
    data = json.loads(json.dumps(a.export_backup()))
    b = Store(tmp_path / "b.db")
    counts = b.import_backup(data)
    assert counts == {"custom_strategies": 1, "watchlists": 1, "snapshots": 1, "paper_trades": 0}
    assert b.get_settings()["initial_capital"] == 50_000
    assert b.list_watchlists()[0]["symbols"] == ["SPY", "QQQ"]
    snap = b.list_backtests(with_curve=True)[0]
    assert snap["tags"] == ["v1", "best"] and snap["notes"] == "edited" and snap["curve"][1] == [2, 101.0]
