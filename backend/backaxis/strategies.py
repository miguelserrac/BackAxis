"""Built-in trading strategies.

Every strategy is a pure, vectorized function of the OHLCV frame that returns
boolean signal series evaluated at the *close* of each bar: long entries/exits
and, optionally, short entries/exits. The engine executes them on the *next*
bar, so strategies only need to avoid using data after bar ``t``.

Strategies that do not define short signals get mirrored ones (short entry =
long exit condition, short exit = long entry condition), which is the natural
reading for crossover systems.
"""

from __future__ import annotations

from dataclasses import asdict, dataclass, field
from typing import Any, Callable

import numpy as np
import pandas as pd

from . import indicators as ind
from .i18n import tr


@dataclass(frozen=True)
class Param:
    key: str
    label: str
    type: str  # "int" | "float" | "choice"
    default: Any
    min: float | None = None
    max: float | None = None
    step: float | None = None
    options: list[str] | None = None
    help: str = ""


@dataclass
class Signals:
    entries: pd.Series
    exits: pd.Series
    short_entries: pd.Series | None = None
    short_exits: pd.Series | None = None
    # Lines drawn on the price chart. Colors are semantic tokens resolved by the UI
    # theme: ind1, ind2, muted, pos, neg (a hex value is also accepted).
    overlays: list[dict] = field(default_factory=list)
    oscillator: dict | None = None  # optional lower pane (RSI, MACD...)


@dataclass(frozen=True)
class Strategy:
    id: str
    name: str
    category: str
    description: str
    params: list[Param]
    fn: Callable[..., Signals]
    validate: Callable[[dict], str | None] = lambda p: None
    needs_benchmark: bool = False
    source: str = "builtin"  # builtin | user | custom

    def resolve_params(self, raw: dict | None) -> dict:
        raw = raw or {}
        out: dict[str, Any] = {}
        for p in self.params:
            v = raw.get(p.key, p.default)
            if p.type == "int":
                v = int(round(float(v)))
            elif p.type == "float":
                v = float(v)
            elif p.type == "choice":
                v = str(v)
                if p.options and v not in p.options:
                    v = p.default
            if p.min is not None and p.type != "choice":
                v = max(v, type(v)(p.min))
            if p.max is not None and p.type != "choice":
                v = min(v, type(v)(p.max))
            out[p.key] = v
        return out

    def run(self, df: pd.DataFrame, raw_params: dict | None, ctx: dict | None = None) -> Signals:
        params = self.resolve_params(raw_params)
        err = self.validate(params)
        if err:
            raise ValueError(tr(err))
        sig = self.fn(df, params, ctx or {})

        def clean(s) -> pd.Series:
            if not isinstance(s, pd.Series):
                s = pd.Series(np.asarray(s, dtype=bool), index=df.index)
            return s.reindex(df.index).fillna(False).astype(bool)

        sig.entries = clean(sig.entries)
        sig.exits = clean(sig.exits)
        sig.short_entries = clean(sig.short_entries) if sig.short_entries is not None else sig.exits.copy()
        sig.short_exits = clean(sig.short_exits) if sig.short_exits is not None else sig.entries.copy()
        return sig

    def describe(self) -> dict:
        return {
            "id": self.id,
            "name": self.name,
            "category": self.category,
            "description": self.description,
            "params": [asdict(p) for p in self.params],
            "needs_benchmark": self.needs_benchmark,
            "source": self.source,
        }


def _line(name: str, s: pd.Series, color: str, style: str = "solid") -> dict:
    return {"name": name, "series": s, "color": color, "style": style}


xa, xb = ind.cross_above, ind.cross_below


# ----------------------------------------------------------------- classics
def _ma_cross(df: pd.DataFrame, p: dict, ctx: dict) -> Signals:
    f = ind.ema if p["ma_type"] == "EMA" else ind.sma
    fast, slow = f(df["close"], p["fast"]), f(df["close"], p["slow"])
    return Signals(
        entries=xa(fast, slow),
        exits=xb(fast, slow),
        overlays=[_line(f"{p['ma_type']} {p['fast']}", fast, "ind1"), _line(f"{p['ma_type']} {p['slow']}", slow, "ind2")],
    )


def _rsi_reversion(df: pd.DataFrame, p: dict, ctx: dict) -> Signals:
    r = ind.rsi(df["close"], p["period"])
    lo_, hi_ = float(p["oversold"]), float(p["overbought"])
    return Signals(
        entries=xa(r, lo_),
        exits=xa(r, hi_),
        short_entries=xb(r, hi_),
        short_exits=xb(r, lo_),
        oscillator={"name": f"RSI {p['period']}", "lines": [_line("RSI", r, "ind1")], "levels": [lo_, hi_]},
    )


def _bollinger(df: pd.DataFrame, p: dict, ctx: dict) -> Signals:
    lower, mid, upper = ind.bollinger(df["close"], p["period"], p["std"])
    c = df["close"]
    if p["mode"] == "Breakout":
        sig = dict(entries=xa(c, upper), exits=xb(c, mid), short_entries=xb(c, lower), short_exits=xa(c, mid))
    else:
        far = p["exit_at"] != "Middle"
        sig = dict(
            entries=xa(c, lower),
            exits=xa(c, upper) if far else xa(c, mid),
            short_entries=xb(c, upper),
            short_exits=xb(c, lower) if far else xb(c, mid),
        )
    return Signals(
        **sig,
        overlays=[_line("Upper", upper, "muted", "dashed"), _line("Middle", mid, "ind1"), _line("Lower", lower, "muted", "dashed")],
    )


def _macd(df: pd.DataFrame, p: dict, ctx: dict) -> Signals:
    line, sig, hist = ind.macd(df["close"], p["fast"], p["slow"], p["signal"])
    entries, short_entries = xa(line, sig), xb(line, sig)
    if p["zero_filter"] == "Above zero":
        entries = entries & (line > 0)
        short_entries = short_entries & (line < 0)
    return Signals(
        entries=entries,
        exits=xb(line, sig),
        short_entries=short_entries,
        short_exits=xa(line, sig),
        oscillator={
            "name": f"MACD {p['fast']}/{p['slow']}/{p['signal']}",
            "lines": [_line("MACD", line, "ind1"), _line("Signal", sig, "ind2")],
            "histogram": hist,
            "levels": [0.0],
        },
    )


def _donchian(df: pd.DataFrame, p: dict, ctx: dict) -> Signals:
    upper, lower_e = ind.donchian(df["high"], df["low"], p["entry_period"])
    upper_x, lower = ind.donchian(df["high"], df["low"], p["exit_period"])
    c = df["close"]
    return Signals(
        entries=c > upper,
        exits=c < lower,
        short_entries=c < lower_e,
        short_exits=c > upper_x,
        overlays=[_line(f"High {p['entry_period']}", upper, "pos", "dashed"), _line(f"Low {p['exit_period']}", lower, "neg", "dashed")],
    )


# ------------------------------------------------------------- new catalog
def _turtle(df: pd.DataFrame, p: dict, ctx: dict) -> Signals:
    h, l, c = df["high"], df["low"], df["close"]
    hi_e, lo_e = ind.donchian(h, l, p["entry_period"])
    hi_x, lo_x = ind.donchian(h, l, p["exit_period"])
    trend = ind.ema(c, p["trend_ema"])
    a = ind.atr(h, l, c, p["atr_period"])
    chand_long = h.rolling(p["entry_period"], min_periods=p["entry_period"]).max() - p["atr_mult"] * a
    chand_short = l.rolling(p["entry_period"], min_periods=p["entry_period"]).min() + p["atr_mult"] * a
    return Signals(
        entries=(c > hi_e) & (c > trend),
        exits=(c < lo_x) | (c < chand_long),
        short_entries=(c < lo_e) & (c < trend),
        short_exits=(c > hi_x) | (c > chand_short),
        overlays=[
            _line(f"High {p['entry_period']}", hi_e, "pos", "dashed"),
            _line(f"Low {p['exit_period']}", lo_x, "neg", "dashed"),
            _line(f"EMA {p['trend_ema']}", trend, "ind2"),
        ],
    )


def _keltner(df: pd.DataFrame, p: dict, ctx: dict) -> Signals:
    lower, mid, upper = ind.keltner(df["high"], df["low"], df["close"], p["period"], p["mult"], p["atr_period"])
    c = df["close"]
    if p["mode"] == "Breakout":
        sig = dict(entries=xa(c, upper), exits=xb(c, mid), short_entries=xb(c, lower), short_exits=xa(c, mid))
    else:
        sig = dict(entries=xa(c, lower), exits=xa(c, mid), short_entries=xb(c, upper), short_exits=xb(c, mid))
    return Signals(
        **sig,
        overlays=[_line("Keltner upper", upper, "muted", "dashed"), _line("Keltner mid", mid, "ind1"), _line("Keltner lower", lower, "muted", "dashed")],
    )


def _supertrend(df: pd.DataFrame, p: dict, ctx: dict) -> Signals:
    line, direction = ind.supertrend(df["high"], df["low"], df["close"], p["period"], p["mult"])
    up = (direction == 1) & (direction.shift(1) == -1)
    down = (direction == -1) & (direction.shift(1) == 1)
    return Signals(
        entries=up,
        exits=down,
        short_entries=down,
        short_exits=up,
        overlays=[_line("SuperTrend", line, "ind2")],
    )


def _stoch_rsi(df: pd.DataFrame, p: dict, ctx: dict) -> Signals:
    k, d = ind.stoch_rsi(df["close"], p["rsi_period"], p["stoch_period"], p["k"], p["d"])
    lo_, hi_ = float(p["oversold"]), float(p["overbought"])
    return Signals(
        entries=xa(k, lo_),
        exits=xa(k, hi_),
        short_entries=xb(k, hi_),
        short_exits=xb(k, lo_),
        oscillator={"name": f"StochRSI {p['rsi_period']}/{p['stoch_period']}", "lines": [_line("%K", k, "ind1"), _line("%D", d, "ind2")], "levels": [lo_, hi_]},
    )


def _vwap_reversion(df: pd.DataFrame, p: dict, ctx: dict) -> Signals:
    anchor = {"Session": "session", "Week": "week", "Month": "month", "Rolling": "rolling"}[p["anchor"]]
    v = ind.vwap(df, anchor, p["rolling_period"])
    band = p["band"] / 100.0
    lower, upper = v * (1 - band), v * (1 + band)
    c = df["close"]
    return Signals(
        entries=c < lower,
        exits=c >= v,
        short_entries=c > upper,
        short_exits=c <= v,
        overlays=[_line("VWAP", v, "ind2"), _line("VWAP -", lower, "muted", "dashed"), _line("VWAP +", upper, "muted", "dashed")],
    )


def _dual_momentum(df: pd.DataFrame, p: dict, ctx: dict) -> Signals:
    c = df["close"]
    n = int(p["lookback"])
    ret = c / c.shift(n) - 1.0
    bench = ctx.get("benchmark_close")
    bench_ret = (bench / bench.shift(n) - 1.0) if bench is not None else pd.Series(0.0, index=c.index)
    absolute = ret > 0
    relative = ret > bench_ret
    long_ok = (absolute & relative).fillna(False)
    short_ok = ((ret < 0) & (ret < bench_ret)).fillna(False)
    # Re-evaluate only on the first bar of each new period (strictly causal: it
    # never needs to know that the *next* bar starts a new month/week).
    if p["rebalance"] != "Daily":
        idx = c.index.tz_localize(None) if c.index.tz is not None else c.index
        period = pd.Series(idx.to_period("M" if p["rebalance"] == "Monthly" else "W"), index=c.index)
        last = period != period.shift(1)
    else:
        last = pd.Series(True, index=c.index)
    return Signals(
        entries=long_ok & last,
        exits=~long_ok & last,
        short_entries=short_ok & last,
        short_exits=~short_ok & last,
        oscillator={
            "name": f"Momentum {n}",
            "lines": [_line("Asset", ret * 100, "ind1"), _line("Benchmark", bench_ret * 100, "ind2")],
            "levels": [0.0],
        },
    )


def _fast_slow(err: str) -> Callable[[dict], str | None]:
    return lambda p: err if p["fast"] >= p["slow"] else None


STRATEGIES: dict[str, Strategy] = {
    s.id: s
    for s in [
        Strategy(
            id="ma_cross",
            name="Moving Average Crossover",
            category="Trend",
            description="Goes long when the fast moving average crosses above the slow one and exits on the opposite cross.",
            params=[
                Param("fast", "Fast period", "int", 20, 2, 200, 1),
                Param("slow", "Slow period", "int", 50, 5, 400, 1),
                Param("ma_type", "Average type", "choice", "SMA", options=["SMA", "EMA"]),
            ],
            fn=_ma_cross,
            validate=_fast_slow("Fast period must be shorter than slow period"),
        ),
        Strategy(
            id="rsi_reversion",
            name="RSI Mean Reversion",
            category="Mean reversion",
            description="Buys when RSI recovers from oversold territory and sells when it reaches overbought.",
            params=[
                Param("period", "RSI period", "int", 14, 2, 100, 1),
                Param("oversold", "Oversold", "float", 30, 5, 50, 1),
                Param("overbought", "Overbought", "float", 70, 50, 95, 1),
            ],
            fn=_rsi_reversion,
            validate=lambda p: "Oversold must be below overbought" if p["oversold"] >= p["overbought"] else None,
        ),
        Strategy(
            id="bollinger",
            name="Bollinger Bands",
            category="Volatility",
            description="Reversion: buy the re-entry above the lower band. Breakout: buy the close above the upper band.",
            params=[
                Param("period", "Period", "int", 20, 5, 200, 1),
                Param("std", "Std. deviations", "float", 2.0, 0.5, 4.0, 0.1),
                Param("mode", "Mode", "choice", "Reversion", options=["Reversion", "Breakout"]),
                Param("exit_at", "Reversion exit", "choice", "Middle", options=["Middle", "Upper"]),
            ],
            fn=_bollinger,
        ),
        Strategy(
            id="macd",
            name="MACD Signal Crossover",
            category="Momentum",
            description="Long when the MACD line crosses above its signal line, flat on the opposite cross.",
            params=[
                Param("fast", "Fast EMA", "int", 12, 2, 100, 1),
                Param("slow", "Slow EMA", "int", 26, 5, 200, 1),
                Param("signal", "Signal EMA", "int", 9, 2, 50, 1),
                Param("zero_filter", "Entry filter", "choice", "None", options=["None", "Above zero"]),
            ],
            fn=_macd,
            validate=_fast_slow("Fast EMA must be shorter than slow EMA"),
        ),
        Strategy(
            id="donchian",
            name="Donchian Channel Breakout",
            category="Trend",
            description="Turtle-style trend following: buy a close above the N-bar high, exit below the M-bar low.",
            params=[
                Param("entry_period", "Entry channel", "int", 20, 5, 200, 1),
                Param("exit_period", "Exit channel", "int", 10, 2, 200, 1),
            ],
            fn=_donchian,
        ),
        Strategy(
            id="turtle",
            name="Turtle Trend (Donchian + EMA + ATR)",
            category="Trend",
            description="Donchian breakout traded only in the direction of the long-term EMA, with a channel exit and an ATR chandelier exit.",
            params=[
                Param("entry_period", "Entry channel", "int", 55, 10, 250, 1),
                Param("exit_period", "Exit channel", "int", 20, 5, 120, 1),
                Param("trend_ema", "Trend EMA", "int", 200, 20, 400, 5),
                Param("atr_period", "ATR period", "int", 20, 5, 100, 1),
                Param("atr_mult", "ATR multiple", "float", 2.5, 0.5, 8.0, 0.1),
            ],
            fn=_turtle,
        ),
        Strategy(
            id="keltner",
            name="Keltner Channel",
            category="Volatility",
            description="Breakout: trade closes outside the EMA ± ATR channel. Reversion: fade moves back inside the channel.",
            params=[
                Param("period", "EMA period", "int", 20, 5, 200, 1),
                Param("mult", "ATR multiple", "float", 2.0, 0.5, 5.0, 0.1),
                Param("atr_period", "ATR period", "int", 10, 2, 100, 1),
                Param("mode", "Mode", "choice", "Breakout", options=["Breakout", "Reversion"]),
            ],
            fn=_keltner,
        ),
        Strategy(
            id="supertrend",
            name="SuperTrend",
            category="Trend",
            description="Follows the SuperTrend direction: enters when the ATR-based trend line flips and reverses on the opposite flip.",
            params=[
                Param("period", "ATR period", "int", 10, 2, 100, 1),
                Param("mult", "ATR multiple", "float", 3.0, 0.5, 10.0, 0.1),
            ],
            fn=_supertrend,
        ),
        Strategy(
            id="stoch_rsi",
            name="Stochastic RSI Reversion",
            category="Mean reversion",
            description="Buys when Stochastic RSI %K leaves the oversold zone and exits when it reaches overbought.",
            params=[
                Param("rsi_period", "RSI period", "int", 14, 2, 100, 1),
                Param("stoch_period", "Stochastic period", "int", 14, 2, 100, 1),
                Param("k", "%K smoothing", "int", 3, 1, 20, 1),
                Param("d", "%D smoothing", "int", 3, 1, 20, 1),
                Param("oversold", "Oversold", "float", 20, 1, 50, 1),
                Param("overbought", "Overbought", "float", 80, 50, 99, 1),
            ],
            fn=_stoch_rsi,
            validate=lambda p: "Oversold must be below overbought" if p["oversold"] >= p["overbought"] else None,
        ),
        Strategy(
            id="vwap_reversion",
            name="VWAP Reversion",
            category="Mean reversion",
            description="Buys stretches below the anchored VWAP band and exits on the return to VWAP (shorts mirror above).",
            params=[
                Param("anchor", "VWAP anchor", "choice", "Session", options=["Session", "Week", "Month", "Rolling"]),
                Param("band", "Band (%)", "float", 1.0, 0.1, 10.0, 0.1),
                Param("rolling_period", "Rolling bars", "int", 20, 5, 500, 1),
            ],
            fn=_vwap_reversion,
        ),
        Strategy(
            id="dual_momentum",
            name="Dual Momentum",
            category="Momentum",
            description="Holds the asset only when its trailing return is positive (absolute) and beats the benchmark (relative).",
            params=[
                Param("lookback", "Lookback (bars)", "int", 126, 10, 400, 1),
                Param("benchmark", "Benchmark", "choice", "SPY", options=["SPY", "QQQ", "^GSPC", "ACWI", "TLT", "BTC-USD"]),
                Param("rebalance", "Rebalance", "choice", "Monthly", options=["Monthly", "Weekly", "Daily"]),
            ],
            fn=_dual_momentum,
            needs_benchmark=True,
        ),
    ]
}


def get_strategy(strategy_id: str) -> Strategy:
    try:
        return STRATEGIES[strategy_id]
    except KeyError as exc:
        raise ValueError(tr("Unknown strategy '{id}'", id=strategy_id)) from exc
