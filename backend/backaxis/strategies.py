"""Built-in trading strategies.

Every strategy is a pure, vectorized function of the OHLCV frame that returns
boolean ``entries`` / ``exits`` series evaluated at the *close* of each bar.
The engine executes them on the *next* bar's open, so strategies never need to
worry about look-ahead bias as long as they only use data up to bar ``t``.
"""

from __future__ import annotations

from dataclasses import asdict, dataclass, field
from typing import Any, Callable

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
    fn: Callable[[pd.DataFrame, dict], Signals]
    validate: Callable[[dict], str | None] = lambda p: None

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

    def run(self, df: pd.DataFrame, raw_params: dict | None) -> Signals:
        params = self.resolve_params(raw_params)
        err = self.validate(params)
        if err:
            raise ValueError(tr(err))
        sig = self.fn(df, params)
        sig.entries = sig.entries.reindex(df.index).fillna(False).astype(bool)
        sig.exits = sig.exits.reindex(df.index).fillna(False).astype(bool)
        return sig

    def describe(self) -> dict:
        return {
            "id": self.id,
            "name": self.name,
            "category": self.category,
            "description": self.description,
            "params": [asdict(p) for p in self.params],
        }


def _line(name: str, s: pd.Series, color: str, style: str = "solid") -> dict:
    return {"name": name, "series": s, "color": color, "style": style}


# ----------------------------------------------------------------- strategies
def _ma_cross(df: pd.DataFrame, p: dict) -> Signals:
    f = ind.ema if p["ma_type"] == "EMA" else ind.sma
    fast, slow = f(df["close"], p["fast"]), f(df["close"], p["slow"])
    return Signals(
        entries=ind.cross_above(fast, slow),
        exits=ind.cross_below(fast, slow),
        overlays=[
            _line(f"{p['ma_type']} {p['fast']}", fast, "ind1"),
            _line(f"{p['ma_type']} {p['slow']}", slow, "ind2"),
        ],
    )


def _rsi_reversion(df: pd.DataFrame, p: dict) -> Signals:
    r = ind.rsi(df["close"], p["period"])
    return Signals(
        entries=ind.cross_above(r, float(p["oversold"])),
        exits=ind.cross_above(r, float(p["overbought"])),
        oscillator={
            "name": f"RSI {p['period']}",
            "lines": [_line("RSI", r, "ind1")],
            "levels": [float(p["oversold"]), float(p["overbought"])],
        },
    )


def _bollinger(df: pd.DataFrame, p: dict) -> Signals:
    lower, mid, upper = ind.bollinger(df["close"], p["period"], p["std"])
    c = df["close"]
    if p["mode"] == "Breakout":
        entries = ind.cross_above(c, upper)
        exits = ind.cross_below(c, mid)
    else:  # Reversion
        entries = ind.cross_above(c, lower)
        exits = ind.cross_above(c, mid) if p["exit_at"] == "Middle" else ind.cross_above(c, upper)
    return Signals(
        entries=entries,
        exits=exits,
        overlays=[
            _line("Upper", upper, "muted", "dashed"),
            _line("Middle", mid, "ind1"),
            _line("Lower", lower, "muted", "dashed"),
        ],
    )


def _macd(df: pd.DataFrame, p: dict) -> Signals:
    line, sig, hist = ind.macd(df["close"], p["fast"], p["slow"], p["signal"])
    entries = ind.cross_above(line, sig)
    if p["zero_filter"] == "Above zero":
        entries = entries & (line > 0)
    return Signals(
        entries=entries,
        exits=ind.cross_below(line, sig),
        oscillator={
            "name": f"MACD {p['fast']}/{p['slow']}/{p['signal']}",
            "lines": [_line("MACD", line, "ind1"), _line("Signal", sig, "ind2")],
            "histogram": hist,
            "levels": [0.0],
        },
    )


def _donchian(df: pd.DataFrame, p: dict) -> Signals:
    upper, _ = ind.donchian(df["high"], df["low"], p["entry_period"])
    _, lower = ind.donchian(df["high"], df["low"], p["exit_period"])
    c = df["close"]
    return Signals(
        entries=(c > upper),
        exits=(c < lower),
        overlays=[
            _line(f"High {p['entry_period']}", upper, "pos", "dashed"),
            _line(f"Low {p['exit_period']}", lower, "neg", "dashed"),
        ],
    )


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
            validate=lambda p: "Fast period must be shorter than slow period" if p["fast"] >= p["slow"] else None,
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
            validate=lambda p: "Fast EMA must be shorter than slow EMA" if p["fast"] >= p["slow"] else None,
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
    ]
}


def get_strategy(strategy_id: str) -> Strategy:
    try:
        return STRATEGIES[strategy_id]
    except KeyError as exc:
        raise ValueError(tr("Unknown strategy '{id}'", id=strategy_id)) from exc
