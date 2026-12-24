"""Exports the reference inputs and outputs of the Python engine to tests/fixtures/.

    python tests/reference/export_fixtures.py            # everything, one process per part
    python tests/reference/export_fixtures.py engine mc  # selected parts

The files are the specification of the Rust port: the Rust tests read the inputs, run the
Rust engine and compare with these outputs. Everything is generated from fixed seeds or
from the bundled demo dataset; nothing touches the network.
"""

from __future__ import annotations

import random
import subprocess
import sys
import warnings
from dataclasses import asdict

import common
from common import FIXTURES, build_provider, build_series, encode_series, market_data, np, on, pd, provider_name, series, stable, write

warnings.filterwarnings("ignore")

from backaxis import analytics, assets, builder, chart_indicators, repro  # noqa: E402
from backaxis import indicators as ind  # noqa: E402
from backaxis import metrics as M  # noqa: E402
from backaxis.data.quality import inspect_series  # noqa: E402
from backaxis.engine import EngineConfig, SubBarResolver, simulate  # noqa: E402
from backaxis.strategies import STRATEGIES  # noqa: E402


def attempt(fn):
    """Runs ``fn``; failures are part of the reference too."""
    try:
        return {"ok": fn()}
    except Exception as exc:  # noqa: BLE001
        return {"error": str(exc), "type": type(exc).__name__}


# ----------------------------------------------------------------- part: inputs
def part_series() -> None:
    names = []
    for name, df in build_series().items():
        write(f"series/{name}", encode_series(df))
        names.append(name)
    write("series_index", names)
    entries = []
    for (sym, tf), df in build_provider().items():
        name = provider_name(sym, tf)
        write(f"series/{name}", encode_series(df))
        entries.append({"symbol": sym, "timeframe": tf, "series": name})
    write("provider", entries)


# ------------------------------------------------------------- part: indicators
def part_indicators() -> None:
    out = []
    names = ["daily", "gappy", "volatile", "penny", "session_1h", "weekly", "nan", "nan_lead", "zero_volume", "no_volume",
             "flat", "steps", "ticks", "short1", "short2", "short3", "short5", "short14", "short15", "short21"]
    for name in names:
        df = series(name)
        o, h, l, c, v = (df[k] for k in common.COLS)
        calls = {
            "sma": [((c, n), {"n": n}) for n in (1, 2, 5, 20, 50)],
            "ema": [((c, n), {"n": n}) for n in (1, 2, 5, 20, 50)],
            "wma": [((c, n), {"n": n}) for n in (1, 5, 20)],
            "rsi": [((c, n), {"n": n}) for n in (2, 7, 14)],
            "bollinger": [((c, n, k), {"n": n, "k": k}) for n, k in ((5, 1.0), (20, 2.0), (20, 2.5))],
            "macd": [((c, a, b, s), {"fast": a, "slow": b, "signal": s}) for a, b, s in ((12, 26, 9), (3, 10, 4))],
            "donchian": [((h, l, n), {"n": n}) for n in (3, 20)],
            "true_range": [((h, l, c), {})],
            "atr": [((h, l, c, n), {"n": n}) for n in (2, 14)],
            "adx": [((h, l, c, n), {"n": n}) for n in (5, 14)],
            "keltner": [((h, l, c, n, m, a), {"n": n, "mult": m, "atr_n": a}) for n, m, a in ((20, 2.0, 10), (5, 1.0, 3))],
            "supertrend": [((h, l, c, n, m), {"n": n, "mult": m}) for n, m in ((10, 3.0), (3, 1.0))],
            "stochastic": [((h, l, c, k, d, s), {"k": k, "d": d, "smooth": s}) for k, d, s in ((14, 3, 3), (5, 2, 1))],
            "stoch_rsi": [((c, r, s, k, d), {"rsi_n": r, "stoch_n": s, "k": k, "d": d}) for r, s, k, d in ((14, 14, 3, 3), (5, 5, 1, 2))],
            "vwap": [((df, a, n), {"anchor": a, "n": n}) for a, n in (("session", 20), ("week", 20), ("month", 20), ("rolling", 20), ("rolling", 5))],
            "relative_volume": [((v, n), {"n": n}) for n in (5, 20)],
            "rolling_vol": [((c, n), {"n": n}) for n in (5, 20)],
            "heikin_ashi": [((df,), {})],
        }
        for fn, variants in calls.items():
            for args, params in variants:
                def run(fn=fn, args=args):
                    res = getattr(ind, fn)(*args)
                    if isinstance(res, pd.DataFrame):
                        return [res[k] for k in res.columns]
                    return list(res) if isinstance(res, tuple) else [res]
                out.append({"series": name, "fn": fn, "params": params} | attempt(run))
        a, b = ind.sma(c, 5), ind.sma(c, 20)
        out.append({"series": name, "fn": "cross", "params": {}, "ok": [
            on(ind.cross_above(a, b)), on(ind.cross_below(a, b)), on(ind.cross_above(c, float(c.median()))),
            on(ind.cross_below(c, float(c.median())))], "level": float(c.median())})
    write("indicators", out)


# ------------------------------------------------------------- part: strategies
STRATEGY_PARAMS = {
    "ma_cross": [{}, {"fast": 5, "slow": 20}, {"fast": 5, "slow": 20, "ma_type": "EMA"}, {"fast": "7.5", "slow": 100000, "ma_type": "bogus"},
                 {"fast": 50, "slow": 20}, {"fast": 8.5, "slow": 9.5}],
    "rsi_reversion": [{}, {"period": 5, "oversold": 35, "overbought": 60}, {"oversold": 50, "overbought": 50}],
    "bollinger": [{}, {"period": 10, "std": 1.5}, {"mode": "Breakout"}, {"exit_at": "Upper", "std": 1.0}, {"mode": "Breakout", "period": 5, "std": 0.1}],
    "macd": [{}, {"fast": 5, "slow": 13, "signal": 4}, {"zero_filter": "Above zero"}, {"fast": 30, "slow": 10}],
    "donchian": [{}, {"entry_period": 5, "exit_period": 3}, {"entry_period": 10, "exit_period": 30}],
    "turtle": [{}, {"entry_period": 10, "exit_period": 5, "trend_ema": 20, "atr_period": 5, "atr_mult": 1.5}],
    "keltner": [{}, {"period": 10, "mult": 1.0, "atr_period": 5}, {"mode": "Reversion", "mult": 1.0}],
    "supertrend": [{}, {"period": 5, "mult": 1.5}],
    "stoch_rsi": [{}, {"rsi_period": 7, "stoch_period": 5, "k": 1, "d": 1, "oversold": 10, "overbought": 90}, {"oversold": 50, "overbought": 50}],
    "vwap_reversion": [{}, {"anchor": "Week"}, {"anchor": "Month", "band": 2.5}, {"anchor": "Rolling", "rolling_period": 10, "band": 0.7}],
    "dual_momentum": [{}, {"lookback": 20, "rebalance": "Weekly"}, {"lookback": 15, "rebalance": "Daily"}],
}


def part_strategies() -> None:
    names = ["daily", "business", "gappy", "volatile", "penny", "session_1h", "crypto_15m", "crypto_4h", "weekly", "nan",
             "nan_lead", "zero_volume", "no_volume", "flat", "steps", "ticks", "short1", "short2", "short5", "short21", "short45"]
    detailed = {"daily", "session_1h", "nan"}
    out = [{"describe": [s.describe() for s in STRATEGIES.values()]}]
    for name in names:
        df = series(name)
        bench = series("daily1")["close"] if name in ("daily", "nan") else None
        for sid, variants in STRATEGY_PARAMS.items():
            strat = STRATEGIES[sid]
            for params in variants:
                ctx = {}
                if strat.needs_benchmark and bench is not None:
                    from backaxis.backtest import align
                    ctx["benchmark_close"] = align(bench, df.index)

                def run():
                    s = strat.run(df, params, ctx)
                    rec = {"entries": on(s.entries), "exits": on(s.exits), "short_entries": on(s.short_entries), "short_exits": on(s.short_exits)}
                    if name in detailed:
                        rec["overlays"] = [{"name": x["name"], "color": x["color"], "style": x["style"], "values": x["series"]} for x in s.overlays]
                        if s.oscillator:
                            osc = s.oscillator
                            rec["oscillator"] = {"name": osc["name"], "levels": osc["levels"], "histogram": osc.get("histogram"),
                                                 "lines": [{"name": x["name"], "color": x["color"], "values": x["series"]} for x in osc["lines"]]}
                    return rec
                out.append({"series": name, "strategy": sid, "params": params, "benchmark": "daily1" if ctx else None,
                            "resolved": strat.resolve_params(params)} | attempt(run))
    write("strategies", out)


# ---------------------------------------------------------------- part: builder
def _ind(name, output=None, **params):
    return {"kind": "indicator", "name": name, "params": params, **({"output": output} if output else {})}


def _num(v):
    return {"kind": "number", "value": v}


def _px(f="close"):
    return {"kind": "price", "field": f}


def _rule(left, cmp, right, right2=None):
    return {"type": "rule", "left": left, "cmp": cmp, "right": right, **({"right2": right2} if right2 else {})}


def _grp(op, *rules):
    return {"type": "group", "op": op, "rules": list(rules)}


def builder_specs() -> dict[str, dict]:
    deep = _rule(_px(), "gt", _ind("sma", period=10))
    for _ in range(3):
        deep = _grp("or", deep, _rule(_ind("rsi"), "lt", _num(35)))
    too_deep = _grp("and", _grp("and", _grp("and", _grp("and", _grp("and", _rule(_px(), "gt", _num(1)))))))
    return {
        "cross": {"name": "Cross", "long_entry": _grp("and", _rule(_ind("sma", period=10), "crosses_above", _ind("sma", period=30))),
                  "long_exit": _grp("or", _rule(_ind("sma", period=10), "crosses_below", _ind("sma", period=30)),
                                    _rule(_ind("rsi"), "between", _num(90), _num(100)))},
        "all_indicators": {
            "name": "Everything", "description": "uses the whole catalog",
            "long_entry": _grp("or",
                               _grp("and", _rule(_ind("macd", "hist"), "gt", _num(0)), _rule(_ind("adx", "plus_di", period=10), "gt", _ind("adx", "minus_di", period=10)),
                                    _rule(_ind("adx"), "gte", _num(15))),
                               _grp("and", _rule(_px(), "gt", _ind("bollinger", "upper", period=15, std=1.5)), _rule(_ind("rvol", period=10), "gt", _num(1.1))),
                               _rule(_ind("stochastic", "k", k=8), "crosses_above", _ind("stochastic", "d", k=8))),
            "long_exit": _grp("or", _rule(_px("low"), "lt", _ind("donchian", "lower", period=10)), _rule(_ind("supertrend", "direction"), "lt", _num(0)),
                              _rule(_px(), "lte", _ind("keltner", "lower", period=12, mult=1.2))),
            "short_entry": _grp("and", _rule(_px(), "lt", _ind("wma", period=21, source="open")), _rule(_ind("macd"), "crosses_below", _ind("macd", "signal")),
                                _rule(_ind("atr"), "gt", _num(0.0))),
            "short_exit": _grp("or", _rule(_px(), "crosses_above", _ind("ema", period=9, source="high")), _rule(_px(), "gte", _ind("donchian", "middle")),
                               _rule(_px(), "gt", _ind("supertrend", period=7, mult=2.0)))},
        "nested": {"name": "Nested", "long_entry": _grp("and", deep, _rule(_px("volume"), "gt", _num(2000))), "long_exit": None},
        "short_only": {"name": "Short", "short_entry": _grp("and", _rule(_ind("rsi", period=5), "crosses_below", _num(70))),
                       "short_exit": _grp("and", _rule(_ind("rsi", period=5), "lt", _num(40)))},
        "constants": {"name": "Constants", "long_entry": _grp("and", _rule(_num(5), "gt", _num(3)), _rule(_num(100), "lt", _px())),
                      "long_exit": _grp("and", _rule(_num(1), "crosses_above", _px()))},
        "rounded_periods": {"name": "Half", "long_entry": _grp("and", _rule(_ind("sma", period=10.5), "gt", _ind("sma", period="11.5"))), "long_exit": _grp("or")},
        "empty_entry": {"name": "x", "long_entry": _grp("and")},
        "bad_output": {"name": "x", "long_entry": _grp("and", _rule(_ind("macd", "nope"), "gt", _num(0)))},
        "bad_indicator": {"name": "x", "long_entry": _grp("and", _rule(_ind("foo"), "gt", _num(0)))},
        "bad_param": {"name": "x", "long_entry": _grp("and", _rule(_ind("rsi", length=3), "gt", _num(0)))},
        "bad_field": {"name": "x", "long_entry": _grp("and", _rule(_px("vwap"), "gt", _num(0)))},
        "no_value": {"name": "x", "long_entry": _grp("and", _rule(_px(), "gt", {"kind": "number"}))},
        "between_without_top": {"name": "x", "long_entry": _grp("and", _rule(_px(), "between", _num(0)))},
        "too_deep": {"name": "x", "long_entry": too_deep},
        "too_many": {"name": "x", "long_entry": _grp("and", *[_rule(_px(), "gt", _num(k)) for k in range(49)])},
        "bad_cmp": {"name": "x", "long_entry": _grp("and", _rule(_px(), "equals", _num(0)))},
        "empty_name": {"name": "", "long_entry": _grp("and", _rule(_px(), "gt", _num(0)))},
    }


def part_builder() -> None:
    out = [{"catalog": builder.catalog()}]
    for key, spec in builder_specs().items():
        parsed = attempt(lambda: builder.BuilderSpec.model_validate(spec).model_dump())
        if "error" in parsed:
            exc = None
            try:
                builder.BuilderSpec.model_validate(spec)
            except Exception as e:  # noqa: BLE001
                exc = e
            parsed["errors"] = [{"type": e["type"], "loc": list(e["loc"]), "msg": e["msg"]} for e in exc.errors()]
            out.append({"key": key, "spec": spec, "parsed": parsed})
            continue
        strat = builder.compile_spec(spec)
        runs = []
        for name in ("daily", "gappy", "nan", "ticks", "flat", "short5", "short45"):
            df = series(name)

            def run():
                s = strat.run(df, {})
                rec = {"entries": on(s.entries), "exits": on(s.exits), "short_entries": on(s.short_entries), "short_exits": on(s.short_exits)}
                rec["overlays"] = [{"name": x["name"], "color": x["color"], "style": x["style"], **({"values": x["series"]} if name == "daily" else {})} for x in s.overlays]
                return rec
            runs.append({"series": name} | attempt(run))
        out.append({"key": key, "spec": spec, "parsed": parsed, "describe": strat.describe(), "runs": runs})
    write("builder", out)


# ----------------------------------------------------------------- part: engine
#: One feature at a time (or the smallest set that makes it act).
SINGLE = {
    "default": {}, "no_costs": dict(commission=0.0, slippage=0.0), "costs": dict(commission=0.003, slippage=0.002),
    "size_60": dict(position_size=0.6), "size_150": dict(position_size=1.5), "size_150_lev": dict(position_size=1.5, max_leverage=2.0),
    "sl": dict(stop_loss=0.04), "tp": dict(take_profit=0.05), "sl_tp": dict(stop_loss=0.03, take_profit=0.05),
    "sl_tp_tight": dict(stop_loss=0.01, take_profit=0.01), "sl_tp_tight_optimistic": dict(stop_loss=0.01, take_profit=0.01, intrabar_policy="optimistic"),
    "sl_tp_tight_sub": dict(stop_loss=0.01, take_profit=0.01, intrabar_policy="sub_timeframe"),
    "short": dict(direction="short"), "both": dict(direction="both"),
    "short_sl_tp": dict(direction="short", stop_loss=0.03, take_profit=0.05), "both_sl_tp": dict(direction="both", stop_loss=0.03, take_profit=0.05),
    "both_tight": dict(direction="both", stop_loss=0.01, take_profit=0.01), "both_tight_optimistic": dict(direction="both", stop_loss=0.01, take_profit=0.01, intrabar_policy="optimistic"),
    "limit": dict(order_type="limit", order_offset=0.01, order_valid_bars=3), "limit_at_close": dict(order_type="limit"),
    "limit_maker": dict(order_type="limit", order_offset=0.005, order_valid_bars=2, commission_maker=0.0002),
    "limit_short": dict(direction="short", order_type="limit", order_offset=0.01, order_valid_bars=4),
    "stop": dict(order_type="stop", order_offset=0.01, order_valid_bars=3), "stop_both": dict(direction="both", order_type="stop", order_offset=0.008, order_valid_bars=5),
    "limit_both": dict(direction="both", order_type="limit", order_offset=0.006, order_valid_bars=5),
    "min_commission": dict(min_commission=7.5), "spread": dict(spread=0.004), "slip_atr": dict(slippage_mode="atr", slippage_atr=0.1),
    "slip_atr_both": dict(direction="both", slippage_mode="atr", slippage_atr=0.05, stop_loss=0.03),
    "borrow": dict(direction="short", borrow_rate=0.12), "funding": dict(direction="both", funding_rate=0.1), "funding_negative": dict(direction="both", funding_rate=-0.08, borrow_rate=0.03),
    "risk_sl": dict(sizing="risk", risk_per_trade=0.01, stop_loss=0.04, max_leverage=3.0), "risk_atr": dict(sizing="risk", risk_per_trade=0.02, stop_atr=2.0, max_leverage=2.0),
    "risk_no_stop": dict(sizing="risk"), "fixed": dict(sizing="fixed", fixed_amount=2500.0), "fixed_over": dict(sizing="fixed", fixed_amount=50_000.0),
    "vol_target": dict(sizing="vol_target", vol_target=0.12, max_leverage=2.0), "kelly": dict(sizing="kelly", kelly_fraction=0.5, kelly_cap=0.3),
    "kelly_both": dict(direction="both", sizing="kelly", kelly_fraction=1.0, kelly_cap=0.8, position_size=0.4),
    "stop_atr": dict(stop_atr=2.0), "trail": dict(trailing_stop=0.05), "trail_atr": dict(trailing_atr=2.5), "trail_both": dict(direction="both", trailing_stop=0.03, stop_loss=0.04),
    "breakeven": dict(stop_loss=0.05, breakeven_trigger=0.03), "breakeven_r": dict(stop_atr=2.0, breakeven_trigger_r=1.0), "breakeven_no_stop": dict(breakeven_trigger=0.02),
    "breakeven_ref": dict(stop_loss=0.05, breakeven_trigger=0.03, breakeven_with_costs=False),
    "scale_out": dict(scale_out_trigger=0.03, take_profit=0.08, stop_loss=0.04), "scale_out_r": dict(stop_atr=1.5, scale_out_trigger_r=1.0, scale_out_fraction=0.3),
    "scale_out_all": dict(scale_out_trigger=0.03, scale_out_fraction=1.0), "scale_out_optimistic": dict(scale_out_trigger=0.01, stop_loss=0.01, take_profit=0.02, intrabar_policy="optimistic"),
    "scale_out_optimistic_both": dict(direction="both", scale_out_trigger=0.012, stop_loss=0.01, take_profit=0.015, scale_out_fraction=0.7, intrabar_policy="optimistic"),
    "time_stop": dict(time_stop_bars=5, time_stop_min_return=0.01), "time_stop_both": dict(direction="both", time_stop_bars=3, time_stop_min_return=0.0),
    "pyramid": dict(max_entries=3, position_size=0.3), "pyramid_both": dict(direction="both", max_entries=2, position_size=0.4, stop_loss=0.05),
    "atr_period": dict(stop_atr=1.5, atr_period=5), "trend": dict(trend_filter_ema=50), "trend_both": dict(direction="both", trend_filter_ema=30),
    "adx": dict(adx_min=20.0), "atr_pct_min": dict(atr_pct_min=0.015), "atr_pct_max": dict(atr_pct_max=0.02), "atr_pct_band": dict(atr_pct_min=0.01, atr_pct_max=0.03),
    "weekdays": dict(weekdays=(0, 2, 4)), "hours": dict(hour_start=15, hour_end=18), "hours_wrap": dict(hour_start=19, hour_end=16), "hour_start_only": dict(hour_start=17),
    "hour_end_only": dict(hour_end=16), "session_ny": dict(hour_start=10, hour_end=14, weekdays=(1, 2, 3), session_tz="America/New_York"),
    "session_tokyo": dict(weekdays=(1, 2, 3), session_tz="Asia/Tokyo"), "session_madrid": dict(hour_start=16, hour_end=20, session_tz="Europe/Madrid"),
    "cooldown": dict(stop_loss=0.02, cooldown_bars=8), "daily_loss": dict(daily_loss_limit=0.01), "daily_loss_both": dict(direction="both", daily_loss_limit=0.005, stop_loss=0.02),
    "dd_pause": dict(max_dd_limit=0.06, dd_pause_bars=15), "dd_reduce": dict(max_dd_limit=0.06, dd_action="reduce"),
    "loss_streak": dict(max_consecutive_losses=2, loss_pause_bars=12), "capital": dict(initial_capital=250.0, min_commission=1.0), "spread_neg_edge": dict(spread=0.02, slippage=0.01, stop_loss=0.01),
}
TRADE_FIELDS = ("id", "entry_index", "exit_index", "signal_index", "entry_price", "exit_price", "shares", "entry_fee", "exit_fee",
                "pnl", "return_pct", "bars_held", "exit_reason", "direction", "mae", "mfe", "r_multiple", "financing", "partial_exits",
                "initial_stop", "initial_target", "equity_at_entry")


def random_config(rng: random.Random) -> dict:
    """A random mix of features; every option appears many times over the whole set."""
    c: dict = {}

    def maybe(p, **kw):
        if rng.random() < p:
            c.update(kw)

    c["direction"] = rng.choice(["long", "short", "both"])
    c["commission"] = rng.choice([0.0, 0.0005, 0.001, 0.002])
    c["slippage"] = rng.choice([0.0, 0.0005, 0.001])
    maybe(0.3, commission_maker=rng.choice([0.0, 0.0002]))
    maybe(0.2, min_commission=rng.choice([0.5, 3.0]))
    maybe(0.3, spread=rng.choice([0.0005, 0.002]))
    maybe(0.2, slippage_mode="atr", slippage_atr=rng.choice([0.02, 0.1]))
    maybe(0.2, borrow_rate=0.05)
    maybe(0.2, funding_rate=rng.choice([0.1, -0.05]))
    maybe(0.45, order_type=rng.choice(["limit", "stop"]), order_offset=rng.choice([0.0, 0.004, 0.01]), order_valid_bars=rng.choice([1, 2, 5]))
    maybe(0.6, sizing=rng.choice(["risk", "fixed", "vol_target", "kelly"]))
    c["fixed_amount"] = 3000.0
    maybe(0.5, position_size=rng.choice([0.25, 0.5, 1.2]))
    maybe(0.5, max_leverage=rng.choice([0.5, 2.0, 4.0]))
    maybe(0.4, stop_loss=rng.choice([0.01, 0.03, 0.06]))
    maybe(0.35, stop_atr=rng.choice([1.0, 2.5]))
    maybe(0.45, take_profit=rng.choice([0.01, 0.03, 0.1]))
    maybe(0.3, trailing_stop=rng.choice([0.02, 0.06]))
    maybe(0.2, trailing_atr=rng.choice([1.5, 3.0]))
    maybe(0.25, breakeven_trigger=rng.choice([0.01, 0.03]))
    maybe(0.2, breakeven_trigger_r=rng.choice([0.5, 1.5]))
    maybe(0.3, scale_out_trigger=rng.choice([0.01, 0.04]), scale_out_fraction=rng.choice([0.25, 0.5, 1.0]))
    maybe(0.2, scale_out_trigger_r=rng.choice([0.7, 2.0]))
    maybe(0.25, time_stop_bars=rng.choice([1, 4, 12]), time_stop_min_return=rng.choice([0.0, 0.01, -0.01]))
    maybe(0.3, max_entries=rng.choice([2, 3]))
    maybe(0.2, trend_filter_ema=rng.choice([10, 40]))
    maybe(0.15, adx_min=15.0)
    maybe(0.1, atr_pct_min=0.005)
    maybe(0.1, atr_pct_max=0.06)
    maybe(0.15, weekdays=tuple(sorted(rng.sample(range(7), 4))))
    maybe(0.1, hour_start=rng.choice([0, 9, 15]), hour_end=rng.choice([0, 12, 20, 24]))
    maybe(0.1, session_tz=rng.choice(["America/New_York", "Europe/London", "Australia/Sydney"]))
    maybe(0.2, cooldown_bars=rng.choice([2, 10]))
    maybe(0.15, daily_loss_limit=rng.choice([0.01, 0.03]))
    maybe(0.25, max_dd_limit=rng.choice([0.05, 0.12]), dd_action=rng.choice(["pause", "reduce"]), dd_pause_bars=rng.choice([5, 25]))
    maybe(0.2, max_consecutive_losses=rng.choice([1, 3]), loss_pause_bars=rng.choice([3, 10]))
    c["intrabar_policy"] = rng.choice(["conservative", "optimistic", "sub_timeframe"])
    return c


def random_signals(n: int, seed: int, p: float) -> dict[str, list[int]]:
    rng = random.Random(seed)
    return {k: [i for i in range(n) if rng.random() < p] for k in ("entries", "exits", "short_entries", "short_exits")}


def flags(n: int, idx: list[int]) -> np.ndarray:
    a = np.zeros(n, dtype=bool)
    a[idx] = True
    return a


def sim_record(sim, full: bool) -> dict:
    eq, pos = sim.equity.to_numpy(), sim.position.to_numpy()
    step = 1 if full else 9
    return {
        "trades": [[getattr(t, k) for k in TRADE_FIELDS] for t in sim.trades],
        "equity": eq[::step], "position": pos[::step], "final": float(eq[-1]) if len(eq) else None,
        "events": sim.events, "intrabar": asdict(sim.intrabar),
        "metrics": M.compute_metrics(sim.equity, sim.benchmark, sim.trades, INITIAL[0], sim.position, 252.0),
    }


INITIAL = [10_000.0]


def run_case(name: str, cfg: dict, sig: dict, engines: tuple[bool, ...], full: bool, resolver: bool) -> dict:
    df = series(name)
    n = len(df)
    ec = EngineConfig(**cfg)
    INITIAL[0] = ec.initial_capital
    res = SubBarResolver(series("sub_hourly"), 86_400, "1h") if resolver else None
    arr = {k: flags(n, v) for k, v in sig.items()}
    long_ok, short_ok = ec.direction in ("long", "both"), ec.direction in ("short", "both")
    out = {}
    for force in engines:
        def run():
            return sim_record(simulate(df, arr["entries"] if long_ok else flags(n, []), arr["exits"] if long_ok else flags(n, []), ec,
                                       arr["short_entries"] if short_ok else None, arr["short_exits"] if short_ok else None,
                                       force_events=force, resolver=res), full)
        kind = "events" if force or ec.needs_event_engine() else "vectorized"
        out[kind] = attempt(run)
    return out


def part_engine() -> None:
    signals, cases = {}, []

    def sig_for(name: str, seed: int, p: float) -> str:
        key = f"{name}:{seed}"
        signals.setdefault(key, random_signals(len(series(name)), seed, p))
        return key

    for k, (label, cfg) in enumerate(SINGLE.items()):
        for name in ("daily", "gappy", "session_1h", "sub_daily"):
            key = sig_for(name, 1, 0.07)
            sub = name == "sub_daily"
            cases.append({"label": label, "series": name, "config": cfg, "signals": key, "resolver": sub, "full": name == "daily",
                          "out": run_case(name, cfg, signals[key], (False, True), name == "daily", sub)})
    edge = ["nan", "nan_lead", "flat", "steps", "ticks", "zero_volume", "volatile", "penny", "short1", "short2", "short3", "short5", "short14", "short15", "short21"]
    for label in ("default", "sl_tp", "sl_tp_tight", "both_sl_tp", "limit_both", "stop_both", "risk_atr", "vol_target", "trail_atr", "breakeven_r",
                  "scale_out_optimistic_both", "pyramid_both", "slip_atr_both", "adx", "dd_pause", "time_stop_both", "funding"):
        for name in edge:
            key = sig_for(name, 2, 0.25 if name.startswith("short") else 0.09)
            cases.append({"label": label, "series": name, "config": SINGLE[label], "signals": key, "resolver": False, "full": False,
                          "out": run_case(name, SINGLE[label], signals[key], (False, True), False, False)})
    write("engine_cases", {"trade_fields": TRADE_FIELDS, "signals": signals, "cases": cases})

    signals.clear()
    cases = []
    pool = ["daily", "daily1", "daily2", "daily3", "business", "gappy", "volatile", "uptrend", "downtrend", "session_1h", "crypto_4h", "weekly",
            "sub_daily", "sub_daily", "sub_daily", "ticks", "steps", "nan"]
    rng = random.Random(20260)
    for k in range(700):
        name = rng.choice(pool)
        cfg = random_config(rng)
        key = sig_for(name, rng.randrange(6), rng.choice([0.04, 0.1, 0.2]))
        sub = name == "sub_daily" and rng.random() < 0.8
        cases.append({"label": f"random{k}", "series": name, "config": cfg, "signals": key, "resolver": sub, "full": False,
                      "out": run_case(name, cfg, signals[key], (False,), False, sub)})
    write("engine_random", {"trade_fields": TRADE_FIELDS, "signals": signals, "cases": cases})


# ---------------------------------------------------- part: metrics and analytics
def part_analytics() -> None:
    from backaxis.backtest import run_core

    out: dict = {"metrics": [], "analytics": [], "assets": [], "quality": [], "hash": [], "studies": []}
    curves = {
        "rising": np.linspace(10_000, 12_000, 400), "flat": np.full(60, 10_000.0), "two": np.array([100.0, 101.0]), "one": np.array([100.0]),
        "three": np.array([100.0, 90.0, 110.0]), "ruin": np.r_[np.linspace(100, 1, 40), np.zeros(5)], "negative": np.linspace(100, -20, 50),
        "with_nan": np.r_[np.linspace(100, 120, 20), np.nan, np.linspace(121, 130, 20)], "zigzag": 100 + np.tile([0.0, 5.0, -5.0], 40),
    }
    for label, v in curves.items():
        idx = pd.date_range("2020-01-01", periods=len(v), freq="D", tz="UTC")
        eq = pd.Series(v, index=idx)
        bench = pd.Series(np.linspace(100, 130, len(v)), index=idx)
        for ppy in (252.0, None):
            out["metrics"].append({"label": label, "equity": v, "benchmark": bench, "ppy": ppy, "initial": float(v[0])}
                                  | attempt(lambda: M.compute_metrics(eq, bench, [], float(v[0]), None, ppy)))
    for name, sid, params in (("daily", "ma_cross", {"fast": 5, "slow": 20}), ("business", "donchian", {}), ("session_1h", "rsi_reversion", {"period": 5}),
                              ("weekly", "macd", {}), ("nan", "bollinger", {"period": 10, "std": 1.0}), ("short45", "ma_cross", {"fast": 2, "slow": 5}),
                              ("crypto_4h", "supertrend", {"mult": 1.5}), ("short1", "donchian", {}), ("short2", "donchian", {})):
        df = series(name)
        strat = STRATEGIES[sid]
        cfg = EngineConfig(direction="both", stop_loss=0.03)
        for ppy in (252.0, 365.0):
            def run():
                _, sim, m = run_core(df, strat, strat.resolve_params(params), cfg, None, ppy)
                rec = {"metrics": m, "monthly": analytics.monthly_returns(sim.equity), "breakdowns": analytics.breakdowns(sim.trades, df, True)}
                bench = series("daily1")["close"]
                rec["rolling"] = {str(w): analytics.rolling(sim.equity, df["close"], w, ppy) for w in (20, 63)}
                rec["rolling_other"] = analytics.rolling(sim.equity, bench, 20, ppy)
                splits = {}
                for mode, ratio, date in (("ratio", 0.3, None), ("ratio", 0.5, None), ("date", 0.3, "2021-01-15"), ("date", 0.3, "2019-05-05T10:00:00+02:00"), ("none", 0.3, None)):
                    cut = analytics.split_index(df.index, mode, ratio, date)
                    splits[f"{mode}|{ratio}|{date}"] = None if cut is None else analytics.split_metrics(sim.equity, sim.benchmark, sim.trades, sim.position, cut, 10_000.0, ppy)
                rec["splits"] = splits
                return rec
            out["analytics"].append({"series": name, "strategy": sid, "params": params, "ppy": ppy} | attempt(run))
    symbols = ["AAPL", " aapl ", "^GSPC", "^IBEX", "^N225", "^FTSE", "^HSI", "EURUSD=X", "USDJPY=X", "JPY=X", "BTC/USDT", "btc/usdt", "ETH/BTC", "ETH-USD", "BTC-EUR",
               "FOO-USD", "SAN.MC", "VOD.L", "7203.T", "ES=F", "CSV:my file", "DEMO:INDEX", "demo:crypto", "SAP.DE", "RY.TO", "0700.HK", "BMW.F", "RELIANCE.NS",
               "SOL/USDC", "BRK-B", "PETR4.SA", "BTC-USDT", "X.V", "A.IR", "NESN.SW", "/", "BTC/", "-USD"]
    for s in symbols:
        for price in (None, 0.5, 5.0, 500.0):
            out["assets"].append({"symbol": s, "price": price, "profile": assets.profile(s, price).to_dict()})
    ppy_rows = []
    for name in ("daily", "business", "gappy", "session_1h", "crypto_15m", "crypto_4h", "weekly", "short1", "short2", "short3", "short5", "nan"):
        idx = series(name).index
        ppy_rows.append({"series": name, "auto": {str(d): assets.periods_per_year(idx, d) for d in (252, 260, 365)}, "observed": M.periods_per_year(idx)})
    out["ppy"] = ppy_rows

    broken = series("business")
    broken.iloc[50, 3] = np.nan
    broken.iloc[60, 1] = broken.iloc[60, 2] * 0.9
    broken.iloc[70, 3] *= 4.0
    broken.iloc[70, 1] = broken.iloc[70, 3]
    broken.iloc[80, 0] = -1.0
    broken.iloc[90, 4] = -5.0
    broken = pd.concat([broken, broken.iloc[[10, 11]]]).drop(broken.index[120:130])
    frames = {"broken": broken, "dirty": common.dirty(), "empty": series("daily").iloc[:0]}
    for name in ("daily", "business", "gappy", "volatile", "session_1h", "crypto_15m", "weekly", "nan", "flat", "zero_volume", "short1", "short2", "short3"):
        frames[name] = series(name)
    for name, df in frames.items():
        rec = {"name": name, "reports": []}
        if name in ("broken", "dirty"):
            rec["frame"] = encode_series(df)
        for tf, cls, sigma in (("1d", "equity", 12.0), ("1d", "crypto", 12.0), ("1h", "equity", 4.0), (None, None, 12.0)):
            rec["reports"].append({"timeframe": tf, "asset_class": cls, "sigma": sigma, "report": inspect_series(df, tf, cls, extreme_sigma=sigma)})
        out["quality"].append(rec)

    neg = series("short5")
    neg.iloc[2, 4] = -0.0
    neg.iloc[3, 4] = 1e-10
    neg.iloc[4, 0] = 0.123456785
    neg.iloc[4, 1] = 2.5e-9 * 2
    neg.iloc[4, 2] = 1.000000005
    out["hash_frame"] = encode_series(neg)
    out["hash_frame"]["v"][2] = "-0"
    for name in ("daily", "session_1h", "penny", "volatile", "nan", "flat", "crypto_15m", "short1"):
        df = series(name)
        for sym, tf, adj in (("spy", "1d", "total_return"), (" SPY ", "1d", "price_return"), ("btc/usdt", "1h", None), ("csv: My File ", "4h", None), ("CSV:Mixed Case", "1wk", None), ("ñandú", "1d", None)):
            out["hash"].append({"series": name, "symbol": sym, "timeframe": tf, "adjustment": adj, "hash": repro.data_hash(df, sym, tf, adj)})
    out["hash"].append({"series": None, "symbol": "X", "timeframe": "1d", "adjustment": None, "hash": repro.data_hash(neg, "X", "1d", None)})
    out["hash"].append({"series": "", "symbol": "X", "timeframe": "1d", "adjustment": None, "hash": repro.data_hash(neg.iloc[:0], "X", "1d", None)})
    from backaxis import sample
    for sym in sample.DEMO_SERIES:
        out["hash"].append({"series": sym, "symbol": sym, "timeframe": "1d", "adjustment": None, "hash": repro.data_hash(sample.load(sym), sym, "1d", None)})

    items = [{"type": t, "params": {}} for t in ("sma", "ema", "bollinger", "donchian", "keltner", "vwap", "supertrend", "atr_bands", "rsi", "macd", "stochastic", "adx", "atr", "unknown")]
    items += [{"type": "bollinger", "params": {"period": 10.5, "std": 2.55}}, {"type": "keltner", "params": {"mult": 1}}, {"type": "vwap", "params": {"anchor": "rolling", "period": "7"}},
              {"type": "supertrend", "params": {"mult": 1234567.0}}, {"type": "atr_bands", "params": {"mult": 0.00001}}]
    for name in ("daily", "session_1h", "nan", "short5"):
        out["studies"].append({"series": name, "items": items, "out": chart_indicators.compute(series(name), items)})
    write("analytics", out)


# -------------------------------------------------------------------- part: rng
def part_rng() -> None:
    out = []
    for seed in (0, 1, 7, 42, 1234, 2**31 - 2, 2**32 - 1, 2**32, 2**40 + 17, 2**64 + 3, 123456789012345678901234567890):
        def gen(seed=seed):
            return np.random.default_rng(seed)
        r = gen()
        rec = {"seed": str(seed), "state": str(r.bit_generator.state["state"]["state"]), "inc": str(r.bit_generator.state["state"]["inc"]),
               "raw": [str(x) for x in gen().bit_generator.random_raw(8)]}
        rec["integers"] = {str(hi): gen().integers(0, hi, size=(5, 7)).ravel() for hi in (1, 2, 3, 10, 57, 1000, 2**31, 2**32 - 1)}
        rec["integers_big"] = {str(hi): [str(x) for x in gen().integers(0, hi, size=9)] for hi in (2**32, 2**32 + 1, 2**40, 2**62)}
        r = gen()
        rec["mixed"] = [r.integers(0, 11, size=3), r.permutation(np.arange(9.0)), r.integers(0, 5, size=4), r.permutation(np.arange(4.0)), r.random(3)]
        rec["permutation"] = {str(n): gen().permutation(np.arange(float(n))) for n in (1, 2, 5, 50, 300)}
        rec["random"] = gen().random(6)
        out.append(rec)
    arrays = {}
    r = np.random.default_rng(5)
    for n in (1, 2, 5, 9, 100, 241, 1001):
        a = r.normal(0, 1, n)
        q = [0, 1, 5, 25, 33.3, 50, 66.7, 75, 95, 99, 100]
        counts, edges = np.histogram(a, bins=30)
        arrays[str(n)] = {"values": a, "q": q, "percentile": np.percentile(a, q), "sum": a.sum(), "mean": a.mean(), "std0": a.std(), "std1": a.std(ddof=1) if n > 1 else None,
                          "hist": counts, "edges": edges, "median": float(np.median(a)), "cumprod_tail": float(np.cumprod(1 + a / 50)[-1])}
    same = np.full(8, 0.25)
    counts, edges = np.histogram(same, bins=30)
    write("numeric", {"rng": out, "arrays": arrays, "constant_hist": {"values": same, "hist": counts, "edges": edges},
                      "linspace_int": {str(n): np.unique(np.linspace(0, n - 1, min(n, 240)).astype(int)) for n in (2, 6, 239, 240, 241, 500, 777, 2871)},
                      "round": [{"x": x, "d": d, "np": float(np.round(x, d)), "py": round(x, d)} for x in (0.5, 1.5, 2.5, -0.5, 1.005, 2.675, 1.2345, 0.00012345, 123456.785, 1e-7, 99999.995, -1.115)
                                for d in (0, 1, 2, 3, 4, 6, 8)]})


# -------------------------------------------------------------- service-level parts
BT = {"symbol": "AAPL", "timeframe": "1d", "start": "2016-01-01", "end": "2020-12-31", "strategy": "ma_cross", "params": {"fast": 10, "slow": 40}}


def backtest_requests() -> dict[str, dict]:
    from backaxis.presets import PRESETS

    out = {
        "plain": BT, "demo_index": {"symbol": "DEMO:INDEX", "start": "2015-01-01", "end": "2024-12-31"},
        "demo_crypto": {"symbol": "demo:crypto", "start": "2018-01-01", "end": "2024-12-31", "strategy": "supertrend", "direction": "both", "stop_atr": 2, "oos_mode": "ratio"},
        "observed_ppy": BT | {"annualization": "observed", "benchmark": "SPY"}, "missing_benchmark": BT | {"benchmark": "NOPE"},
        "oos_date": BT | {"oos_mode": "date", "oos_date": "2019-06-01"}, "oos_ignored": {"symbol": "TINY", "start": "2019-01-01", "end": "2019-02-20", "strategy": "donchian", "params": {"entry_period": 5, "exit_period": 2}, "oos_mode": "ratio"},
        "dual_momentum": {"symbol": "AAPL", "start": "2016-01-01", "end": "2020-12-31", "strategy": "dual_momentum", "params": {"benchmark": "QQQ", "lookback": 60}},
        "dual_momentum_no_benchmark": {"symbol": "AAPL", "start": "2016-01-01", "end": "2020-12-31", "strategy": "dual_momentum", "params": {"benchmark": "ACWI", "lookback": 60}},
        "events_all": BT | {"direction": "both", "stop_loss_pct": 3, "take_profit_pct": 6, "max_consecutive_losses": 2, "loss_pause_bars": 5, "max_dd_limit_pct": 10, "daily_loss_limit_pct": 1.5,
                            "sizing": "kelly", "position_size_pct": 80, "kelly_cap_pct": 60},
        "risk_without_stop": BT | {"sizing": "risk"}, "price_return": BT | {"price_adjustment": "price_return"},
        "optimistic": BT | {"stop_loss_pct": 1, "take_profit_pct": 1, "intrabar_policy": "optimistic"},
        "sub_timeframe": {"symbol": "BTC/USDT", "timeframe": "1d", "start": "2021-01-05", "end": "2022-01-20", "strategy": "bollinger", "params": {"period": 10, "std": 1.0},
                          "stop_loss_pct": 2, "take_profit_pct": 2, "intrabar_policy": "sub_timeframe"},
        "sub_timeframe_missing": BT | {"symbol": "MSFT", "stop_loss_pct": 1, "take_profit_pct": 1, "intrabar_policy": "sub_timeframe"},
        "hourly_session": {"symbol": "AAPL", "timeframe": "1h", "start": "2020-01-02", "end": "2021-12-20", "strategy": "vwap_reversion", "params": {"band": 0.4},
                           "session_timezone": "exchange", "hour_start": 10, "hour_end": 15, "weekdays": [4, 0, 1, 1]},
        "crypto_4h": {"symbol": "BTC/USDT", "timeframe": "4h", "start": "2021-02-01", "end": "2022-01-15", "strategy": "keltner", "params": {"mode": "Reversion", "mult": 1.0}, "direction": "both"},
        "weekly": {"symbol": "SPY", "timeframe": "1wk", "start": "2014-01-06", "end": "2022-06-01", "strategy": "macd", "params": {"fast": 4, "slow": 9, "signal": 3}},
        "dirty": {"symbol": "DIRTY", "start": "2016-01-04", "end": "2018-09-01", "strategy": "rsi_reversion", "params": {"period": 5}},
        "zero_costs": BT | {"commission_pct": 0, "slippage_pct": 0, "stop_loss_pct": 0, "take_profit_pct": 0, "stop_atr": 0},
        "builder": BT | {"strategy": "custom:inline", "params": {}, "custom_spec": builder_specs()["all_indicators"], "direction": "both"},
        "limit_orders": BT | {"order_type": "limit", "order_offset_pct": 0.5, "order_valid_bars": 3, "commission_maker_pct": 0.02, "spread_pct": 0.05},
        "unknown_strategy": BT | {"strategy": "nope"}, "invalid_params": BT | {"params": {"fast": 60, "slow": 20}}, "unknown_symbol": BT | {"symbol": "NOPE"},
        "no_data": BT | {"start": "2001-01-01", "end": "2002-01-01"}, "inverted_dates": BT | {"start": "2020-01-01", "end": "2019-01-01"},
        "demo_hourly": {"symbol": "DEMO:INDEX", "timeframe": "1h", "start": "2020-01-01", "end": "2020-02-01"}, "demo_unknown": {"symbol": "DEMO:FOO", "start": "2020-01-01", "end": "2020-02-01"},
    }
    for pid, fields in PRESETS.items():
        out[f"preset_{pid}"] = BT | fields
        out[f"preset_{pid}_4h"] = {"symbol": "BTC/USDT", "timeframe": "4h", "start": "2021-01-05", "end": "2022-01-20", "strategy": "donchian", "params": {}} | fields
    return out


def in_lang(lang: str, fn):
    from backaxis import i18n

    i18n.set_language(lang)
    try:
        return stable(attempt(fn))
    finally:
        i18n.set_language("en")


def part_backtest() -> None:
    from backaxis.backtest import run_backtest, run_compare
    from backaxis.schemas import BacktestRequest, CompareRequest

    out = []
    for key, req in backtest_requests().items():
        langs = ("en", "es") if key in ("plain", "events_all", "sub_timeframe", "unknown_strategy", "invalid_params", "oos_ignored", "demo_index", "hourly_session", "no_data") else ("en",)
        for lang in langs:
            rec = in_lang(lang, lambda: run_backtest(market_data(), BacktestRequest.model_validate(req)))
            if lang == "es" and "ok" in rec:
                rec = {"ok": {"log": rec["ok"]["log"]}}  # numbers are language independent
            elif "ok" in rec and key.startswith("preset_"):
                for k in ("candles", "overlays", "oscillator", "benchmark", "benchmark_drawdown"):
                    rec["ok"].pop(k)
            out.append({"key": key, "lang": lang, "request": req} | rec)
    write("backtest", out)

    runs = [BT | {"strategy": s, "params": {}} for s in ("ma_cross", "macd", "donchian")] + [BT | {"symbol": "SPY", "label": "mine"}, BT | {"strategy": "nope"},
            {"symbol": "BTC/USDT", "timeframe": "4h", "start": "2021-01-05", "end": "2022-01-20", "strategy": "supertrend"}]
    out = []
    for key, sel in (("three", runs[:3]), ("mixed", runs), ("failed", [runs[4]]), ("long", [{"symbol": "DEMO:CRYPTO", "start": "2018-01-01", "end": "2024-12-31"}, {"symbol": "DEMO:INDEX", "start": "2015-01-01", "end": "2024-12-31"}])):
        out.append({"key": key, "request": {"runs": sel}} | in_lang("en", lambda: run_compare(market_data(), CompareRequest.model_validate({"runs": sel}))))
    write("compare", out)


def part_optimize() -> None:
    from backaxis.optimizer import run_optimization
    from backaxis.schemas import OptimizeRequest

    grid = {"x": {"key": "fast", "start": 5, "stop": 30, "step": 5}, "y": {"key": "slow", "start": 20, "stop": 80, "step": 10}}
    spy = {"symbol": "SPY", "start": "2015-01-01", "end": "2022-10-20", "strategy": "rsi_reversion"}
    reqs = {
        "grid": {"base": BT, **grid, "metric": "sharpe"}, "grid_oos": {"base": BT | {"oos_mode": "ratio"}, **grid, "metric": "total_return_pct"},
        "one_axis": {"base": BT, "x": {"key": "fast", "start": 3, "stop": 60, "step": 3}, "metric": "max_drawdown_pct"},
        "unknown_metric": {"base": BT, "x": grid["x"], "metric": "nope"}, "float_axis": {"base": spy, "x": {"key": "period", "start": 5, "stop": 25, "step": 2}, "y": {"key": "oversold", "start": 20, "stop": 40, "step": 2.5}, "metric": "profit_factor"},
        "decimal_step": {"base": BT | {"strategy": "bollinger", "params": {}}, "x": {"key": "std", "start": 0.5, "stop": 2.5, "step": 0.1}, "metric": "sortino"},
        "ties": {"base": BT | {"symbol": "TINY", "start": "2019-01-01", "end": "2019-02-20"}, **grid, "metric": "total_trades"},
        "events": {"base": BT | {"direction": "both", "stop_atr": 2, "trailing_atr": 3, "sizing": "risk", "max_leverage": 3}, **grid, "metric": "calmar"},
        "duplicated_int": {"base": BT, "x": {"key": "fast", "start": 5, "stop": 8, "step": 0.5}, "metric": "sharpe"},
        "not_numeric": {"base": BT, "x": {"key": "ma_type", "start": 1, "stop": 2, "step": 1}}, "unknown_param": {"base": BT, "x": {"key": "zzz", "start": 1, "stop": 2, "step": 1}},
        "empty": {"base": BT, "x": {"key": "fast", "start": 10, "stop": 5, "step": 1}}, "too_large": {"base": BT, "x": {"key": "fast", "start": 2, "stop": 100, "step": 1}, "y": {"key": "slow", "start": 100, "stop": 200, "step": 1}},
        "all_invalid": {"base": BT, "x": {"key": "fast", "start": 100, "stop": 120, "step": 10}, "y": {"key": "slow", "start": 20, "stop": 40, "step": 10}},
    }
    out = []
    for key, req in reqs.items():
        for lang in (("en", "es") if key in ("grid", "too_large", "not_numeric") else ("en",)):
            rec = in_lang(lang, lambda: run_optimization(market_data(), OptimizeRequest.model_validate(req), max_workers=1))
            out.append({"key": key, "lang": lang, "request": req} | rec)
    write("optimize", out)


def part_walkforward() -> None:
    from backaxis.schemas import WalkForwardRequest
    from backaxis.validation import _fold_bounds, walk_forward

    grid = {"x": {"key": "fast", "start": 5, "stop": 20, "step": 5}, "y": {"key": "slow", "start": 30, "stop": 60, "step": 15}}
    reqs = {
        "rolling": {"base": BT, **grid, "folds": 4}, "anchored": {"base": BT, **grid, "folds": 5, "mode": "anchored", "metric": "total_return_pct", "train_ratio": 0.6},
        "one_axis_events": {"base": BT | {"direction": "both", "stop_loss_pct": 4}, "x": grid["x"], "folds": 3, "metric": "sortino"},
        "float_params": {"base": BT | {"strategy": "bollinger", "params": {}}, "x": {"key": "std", "start": 1, "stop": 2.5, "step": 0.5}, "folds": 3, "metric": "win_rate_pct"},
        "invalid_folds": {"base": BT, "x": {"key": "fast", "start": 90, "stop": 100, "step": 10}, "y": {"key": "slow", "start": 20, "stop": 30, "step": 10}, "folds": 2},
        "not_enough": {"base": BT | {"symbol": "TINY", "start": "2019-01-01", "end": "2019-02-20"}, **grid, "folds": 5},
        "too_large": {"base": BT, "x": {"key": "fast", "start": 2, "stop": 100, "step": 1}, "y": {"key": "slow", "start": 100, "stop": 200, "step": 1}, "folds": 3},
    }
    out = []
    for key, req in reqs.items():
        for lang in (("en", "es") if key == "rolling" else ("en",)):
            out.append({"key": key, "lang": lang, "request": req} | in_lang(lang, lambda: walk_forward(market_data(), WalkForwardRequest.model_validate(req), max_workers=1)))
    bounds = [{"n": n, "folds": f, "ratio": r, "mode": m, "bounds": _fold_bounds(n, f, r, m)} for n in (40, 200, 1000, 1301) for f in (2, 5, 20) for r in (0.35, 0.7, 0.9) for m in ("rolling", "anchored")]
    write("walkforward", {"runs": out, "bounds": bounds})


def part_mc() -> None:
    from backaxis.schemas import MonteCarloRequest
    from backaxis.validation import monte_carlo

    fast = BT | {"params": {"fast": 5, "slow": 20}}
    reqs = {f"{m}_{seed}": {"base": fast, "iterations": it, "method": m, "seed": seed} for m in ("trades_bootstrap", "trades_shuffle", "returns_bootstrap") for seed, it in ((42, 1000), (7, 250), (0, 100))}
    reqs["both_directions"] = {"base": fast | {"direction": "both", "stop_loss_pct": 3}, "iterations": 333, "seed": 2**31 - 1, "ruin_threshold_pct": 12.5}
    reqs["long_paths"] = {"base": {"symbol": "BTC/USDT", "timeframe": "1h", "start": "2021-01-05", "end": "2021-08-20", "strategy": "macd", "params": {}}, "iterations": 150, "seed": 3}
    reqs["demo"] = {"base": {"symbol": "DEMO:INDEX", "start": "2015-01-01", "end": "2024-12-31"}, "iterations": 500, "seed": 1234, "method": "returns_bootstrap"}
    reqs["few_trades"] = {"base": BT | {"params": {"fast": 100, "slow": 200}}, "iterations": 100, "seed": 1}
    out = []
    for key, req in reqs.items():
        for lang in (("en", "es") if key in ("both_directions", "few_trades") else ("en",)):
            out.append({"key": key, "lang": lang, "request": req} | in_lang(lang, lambda: monte_carlo(market_data(), MonteCarloRequest.model_validate(req))))
    write("montecarlo", out)


def part_portfolio() -> None:
    from backaxis.portfolio import run_portfolio
    from backaxis.schemas import PortfolioRequest

    rng = {"start": "2016-01-01", "end": "2020-12-31"}
    reqs = {f"{w}_{r}": {"symbols": ["AAPL", "MSFT", "GLD"], "weighting": w, "rebalance": r, **({"weights": [50, 30, 40]} if w == "manual" else {}), **rng}
            for w in ("equal", "manual", "inverse_vol") for r in ("none", "monthly", "quarterly", "annual", "threshold")}
    reqs |= {
        "threshold_tight": {"symbols": ["AAPL", "GLD"], "rebalance": "threshold", "threshold_pct": 1.0, **rng}, "single": {"symbols": ["AAPL"], "benchmark": None, **rng},
        "duplicates": {"symbols": ["AAPL", "GLD", " aapl "], "weighting": "manual", "weights": [10, 80, 10], **rng},
        "fx_auto": {"symbols": ["AAPL", "SAN.MC", "VOD.L", "7203.T"], **rng}, "fx_eur": {"symbols": ["AAPL", "SAN.MC"], "base_currency": "eur", **rng},
        "fx_gbp_cross": {"symbols": ["SAN.MC", "VOD.L"], "base_currency": "GBP", **rng}, "fx_partial": {"symbols": ["AAPL", "7203.T"], "start": "2014-01-02", "end": "2020-12-31"},
        "fx_low_coverage": {"symbols": ["AAPL", "VOD.L"], "start": "2014-01-02", "end": "2018-12-31"}, "fx_missing": {"symbols": ["AAPL", "MSFT"], "currencies": {"msft": "chf"}, **rng},
        "mixed_calendars": {"symbols": ["BTC-USD", "AAPL"], "weighting": "inverse_vol", "vol_lookback": 20, **rng}, "crypto_quote": {"symbols": ["BTC/USDT", "BTC-USD"], "start": "2021-01-05", "end": "2022-01-20", "benchmark": None},
        "intraday": {"symbols": ["BTC/USDT"], "timeframe": "1h", "start": "2021-01-05", "end": "2021-04-20", "base_currency": "EUR", "benchmark": None},
        "missing_benchmark": {"symbols": ["AAPL", "MSFT"], "benchmark": "ZZZ", **rng}, "foreign_benchmark": {"symbols": ["AAPL", "MSFT"], "benchmark": "SAN.MC", **rng},
        "weights_mismatch": {"symbols": ["AAPL", "MSFT"], "weighting": "manual", "weights": [100], **rng}, "weights_missing": {"symbols": ["AAPL", "MSFT"], "weighting": "manual", **rng},
        "weights_zero": {"symbols": ["AAPL", "MSFT"], "weighting": "manual", "weights": [0, 0], **rng}, "blank": {"symbols": ["  "], **rng}, "unknown": {"symbols": ["NOPE"], **rng},
        "no_overlap": {"symbols": ["TINY", "BTC/USDT"], "start": "2019-01-01", "end": "2022-01-20"}, "price_return": {"symbols": ["AAPL"], "price_adjustment": "price_return", **rng},
        "tie_currency": {"symbols": ["SAN.MC", "VOD.L", "7203.T"], **rng},
    }
    out = []
    for key, req in reqs.items():
        for lang in (("en", "es") if key in ("duplicates", "fx_low_coverage", "fx_partial", "weights_mismatch") else ("en",)):
            rec = in_lang(lang, lambda: run_portfolio(market_data(), PortfolioRequest.model_validate(req)))
            if "ok" in rec:  # assets load in parallel, so the order of the log lines is not part of the reference
                rec["ok"]["log"].sort(key=lambda e: (e["msg"], e["level"]))
                status = rec["ok"]["data_status"]
                status["sources"] = dict(sorted(status["sources"].items()))
            out.append({"key": key, "lang": lang, "request": req} | rec)
    write("portfolio", out)


def part_scanner() -> None:
    from backaxis.scanner import run_scan
    from backaxis.schemas import ScanRequest

    every = [{"strategy": s} for s in STRATEGIES]
    reqs, now = [], []
    for k in range(14):  # consecutive days, so every kind of signal shows up
        for direction in ("long", "short", "both"):
            reqs.append({"symbols": ["SPY", "AAPL", "aapl", "BTC-USD", "NOPE"], "strategies": every[k % 6 : k % 6 + 6], "lookback_bars": 300, "direction": direction})
            now.append(f"2021-0{3 + k % 5}-{10 + k}T{(k * 5) % 24:02d}:00:00+00:00")
    reqs += [{"symbols": ["DEMO:INDEX", "DEMO:CRYPTO"], "strategies": every[:2] + every[-1:], "lookback_bars": 300}, {"symbols": ["BTC/USDT", "AAPL"], "timeframe": "1h", "strategies": every[:3], "lookback_bars": 200, "trend_ema": 50},
             {"symbols": [" "], "strategies": every[:1]}, {"symbols": ["SPY"], "strategies": [{"strategy": "ma_cross", "params": {"fast": 60, "slow": 20}}]}, {"symbols": ["SPY"], "strategies": [{"strategy": "nope"}]},
             {"symbols": ["TINY"], "strategies": every[:1]}, {"symbols": ["SPY"], "strategies": [{"strategy": "custom:inline", "custom_spec": builder_specs()["cross"]}], "trend_ema": 1000}]
    now += ["2025-06-01T00:00:00+00:00", "2021-12-01T10:20:00+00:00"] + ["2021-12-01T10:20:00+00:00"] * 5
    out = []
    for req, ts in zip(reqs, now):
        out.append({"request": req, "now": ts} | in_lang("en", lambda: run_scan(market_data(), ScanRequest.model_validate(req), now=pd.Timestamp(ts).to_pydatetime())))
    write("scanner", out)


PARTS = {"series": part_series, "indicators": part_indicators, "strategies": part_strategies, "builder": part_builder, "engine": part_engine,
         "analytics": part_analytics, "rng": part_rng, "backtest": part_backtest, "optimize": part_optimize, "walkforward": part_walkforward,
         "mc": part_mc, "portfolio": part_portfolio, "scanner": part_scanner}


def main() -> int:
    names = sys.argv[1:]
    unknown = [n for n in names if n not in PARTS]
    if unknown:
        print(f"Unknown parts: {unknown}. Available: {list(PARTS)}")
        return 2
    if len(names) == 1:
        PARTS[names[0]]()
        return 0
    names = names or list(PARTS)
    if "series" in names:  # inputs first: every other part reads them back from disk
        FIXTURES.mkdir(parents=True, exist_ok=True)
        part_series()
        names.remove("series")
    procs, failed = {}, []
    while names or procs:
        while names and len(procs) < 4:
            n = names.pop(0)
            procs[n] = subprocess.Popen([sys.executable, __file__, n])
        for n, p in list(procs.items()):
            try:
                p.wait(timeout=0.2)
            except subprocess.TimeoutExpired:
                continue
            if p.returncode:
                failed.append(n)
            del procs[n]
    if failed:
        print(f"FAILED: {failed}")
    return 1 if failed else 0


if __name__ == "__main__":
    raise SystemExit(main())
