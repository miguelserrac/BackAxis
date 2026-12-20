"""No-code Strategy Builder: JSON rule trees compiled to vectorized signals.

Spec format::

    {
      "name": "My strategy", "description": "...",
      "long_entry":  Group | null,  "long_exit":  Group | null,
      "short_entry": Group | null,  "short_exit": Group | null
    }
    Group   = {"type": "group", "op": "and" | "or", "rules": [Rule | Group, ...]}
    Rule    = {"type": "rule", "left": Operand, "cmp": Comparator, "right": Operand, "right2": Operand | null}
    Operand = {"kind": "price", "field": "close"}
            | {"kind": "number", "value": 30}
            | {"kind": "indicator", "name": "rsi", "params": {"period": 14}, "output": "value"}

Comparators: crosses_above, crosses_below, gt, lt, gte, lte, between (uses right2).
Every indicator only reads data up to the evaluated bar, so rules are causal.
"""

from __future__ import annotations

from typing import Any, Literal, Union

import numpy as np
import pandas as pd
from pydantic import BaseModel, Field, field_validator, model_validator

from . import indicators as ind
from .strategies import Param, Signals, Strategy

MAX_DEPTH = 4
MAX_RULES = 48

# name -> (params with defaults, outputs, category)
CATALOG: dict[str, dict[str, Any]] = {
    "sma": {"params": {"period": 20, "source": "close"}, "outputs": ["value"]},
    "ema": {"params": {"period": 20, "source": "close"}, "outputs": ["value"]},
    "wma": {"params": {"period": 20, "source": "close"}, "outputs": ["value"]},
    "rsi": {"params": {"period": 14}, "outputs": ["value"]},
    "macd": {"params": {"fast": 12, "slow": 26, "signal": 9}, "outputs": ["macd", "signal", "hist"]},
    "bollinger": {"params": {"period": 20, "std": 2.0}, "outputs": ["upper", "middle", "lower"]},
    "donchian": {"params": {"period": 20}, "outputs": ["upper", "middle", "lower"]},
    "keltner": {"params": {"period": 20, "mult": 2.0, "atr_period": 10}, "outputs": ["upper", "middle", "lower"]},
    "atr": {"params": {"period": 14}, "outputs": ["value"]},
    "adx": {"params": {"period": 14}, "outputs": ["adx", "plus_di", "minus_di"]},
    "supertrend": {"params": {"period": 10, "mult": 3.0}, "outputs": ["line", "direction"]},
    "stochastic": {"params": {"k": 14, "d": 3, "smooth": 3}, "outputs": ["k", "d"]},
    "rvol": {"params": {"period": 20}, "outputs": ["value"]},
}
PRICE_FIELDS = ("open", "high", "low", "close", "volume")
COMPARATORS = ("crosses_above", "crosses_below", "gt", "lt", "gte", "lte", "between")


class Operand(BaseModel):
    kind: Literal["price", "number", "indicator"]
    field: str | None = None
    value: float | None = None
    name: str | None = None
    params: dict[str, Any] = Field(default_factory=dict)
    output: str | None = None

    @model_validator(mode="after")
    def _check(self) -> "Operand":
        if self.kind == "price" and (self.field or "close") not in PRICE_FIELDS:
            raise ValueError(f"Unknown price field '{self.field}'")
        if self.kind == "number" and self.value is None:
            raise ValueError("Number operand requires a value")
        if self.kind == "indicator":
            if self.name not in CATALOG:
                raise ValueError(f"Unknown indicator '{self.name}'")
            outs = CATALOG[self.name]["outputs"]
            if self.output is None:
                self.output = outs[0]
            if self.output not in outs:
                raise ValueError(f"Indicator '{self.name}' has no output '{self.output}'")
            for k in self.params:
                if k not in CATALOG[self.name]["params"]:
                    raise ValueError(f"Indicator '{self.name}' has no parameter '{k}'")
        return self


class Rule(BaseModel):
    type: Literal["rule"] = "rule"
    left: Operand
    cmp: Literal["crosses_above", "crosses_below", "gt", "lt", "gte", "lte", "between"]
    right: Operand
    right2: Operand | None = None

    @model_validator(mode="after")
    def _between(self) -> "Rule":
        if self.cmp == "between" and self.right2 is None:
            raise ValueError("'between' requires an upper bound")
        return self


class Group(BaseModel):
    type: Literal["group"] = "group"
    op: Literal["and", "or"] = "and"
    rules: list[Union[Rule, "Group"]] = Field(default_factory=list)


Group.model_rebuild()


class BuilderSpec(BaseModel):
    name: str = Field("Custom strategy", min_length=1, max_length=120)
    description: str = Field("", max_length=1000)
    long_entry: Group | None = None
    long_exit: Group | None = None
    short_entry: Group | None = None
    short_exit: Group | None = None

    @field_validator("long_entry", "long_exit", "short_entry", "short_exit")
    @classmethod
    def _limits(cls, g: Group | None) -> Group | None:
        if g is None:
            return g
        count = 0

        def walk(node: Group, depth: int) -> None:
            nonlocal count
            if depth > MAX_DEPTH:
                raise ValueError(f"Rule groups can be nested at most {MAX_DEPTH} levels")
            for r in node.rules:
                if isinstance(r, Group):
                    walk(r, depth + 1)
                else:
                    count += 1
            if count > MAX_RULES:
                raise ValueError(f"At most {MAX_RULES} rules per block")

        walk(g, 1)
        return g

    @model_validator(mode="after")
    def _has_entry(self) -> "BuilderSpec":
        def nonempty(g: Group | None) -> bool:
            return g is not None and len(g.rules) > 0

        if not (nonempty(self.long_entry) or nonempty(self.short_entry)):
            raise ValueError("Define at least one long or short entry rule")
        return self


class _Evaluator:
    def __init__(self, df: pd.DataFrame):
        self.df = df
        self.cache: dict[tuple, pd.Series] = {}

    def indicator(self, name: str, params: dict, output: str) -> pd.Series:
        p = {**CATALOG[name]["params"], **params}
        key = (name, tuple(sorted(p.items())), output)
        if key in self.cache:
            return self.cache[key]
        df = self.df
        h, l, c = df["high"], df["low"], df["close"]
        src = df[p.get("source", "close")] if "source" in p else c
        num = lambda k: int(round(float(p[k])))  # noqa: E731
        if name == "sma":
            out = {"value": ind.sma(src, num("period"))}
        elif name == "ema":
            out = {"value": ind.ema(src, num("period"))}
        elif name == "wma":
            out = {"value": ind.wma(src, num("period"))}
        elif name == "rsi":
            out = {"value": ind.rsi(c, num("period"))}
        elif name == "macd":
            m, s, hist = ind.macd(c, num("fast"), num("slow"), num("signal"))
            out = {"macd": m, "signal": s, "hist": hist}
        elif name == "bollinger":
            lo_, mid, up = ind.bollinger(c, num("period"), float(p["std"]))
            out = {"upper": up, "middle": mid, "lower": lo_}
        elif name == "donchian":
            up, lo_ = ind.donchian(h, l, num("period"))
            out = {"upper": up, "lower": lo_, "middle": (up + lo_) / 2}
        elif name == "keltner":
            lo_, mid, up = ind.keltner(h, l, c, num("period"), float(p["mult"]), num("atr_period"))
            out = {"upper": up, "middle": mid, "lower": lo_}
        elif name == "atr":
            out = {"value": ind.atr(h, l, c, num("period"))}
        elif name == "adx":
            a, pdi, mdi = ind.adx(h, l, c, num("period"))
            out = {"adx": a, "plus_di": pdi, "minus_di": mdi}
        elif name == "supertrend":
            line, d = ind.supertrend(h, l, c, num("period"), float(p["mult"]))
            out = {"line": line, "direction": d}
        elif name == "stochastic":
            k, d = ind.stochastic(h, l, c, num("k"), num("d"), num("smooth"))
            out = {"k": k, "d": d}
        else:  # rvol
            out = {"value": ind.relative_volume(df["volume"], num("period"))}
        for o, series in out.items():
            self.cache[(name, tuple(sorted(p.items())), o)] = series
        return self.cache[key]

    def operand(self, op: Operand) -> pd.Series | float:
        if op.kind == "number":
            return float(op.value)  # type: ignore[arg-type]
        if op.kind == "price":
            return self.df[op.field or "close"]
        return self.indicator(op.name, op.params, op.output)  # type: ignore[arg-type]

    def rule(self, r: Rule) -> pd.Series:
        a, b = self.operand(r.left), self.operand(r.right)
        if not isinstance(a, pd.Series):
            a = pd.Series(a, index=self.df.index)
        if r.cmp == "crosses_above":
            out = ind.cross_above(a, b)
        elif r.cmp == "crosses_below":
            out = ind.cross_below(a, b)
        elif r.cmp == "gt":
            out = a > b
        elif r.cmp == "lt":
            out = a < b
        elif r.cmp == "gte":
            out = a >= b
        elif r.cmp == "lte":
            out = a <= b
        else:
            top = self.operand(r.right2)  # type: ignore[arg-type]
            out = (a >= b) & (a <= top)
        return out.fillna(False).astype(bool)

    def group(self, g: Group | None) -> pd.Series:
        if g is None or not g.rules:
            return pd.Series(False, index=self.df.index)
        parts = [self.group(r) if isinstance(r, Group) else self.rule(r) for r in g.rules]
        acc = parts[0]
        for p in parts[1:]:
            acc = (acc & p) if g.op == "and" else (acc | p)
        return acc


def compile_spec(spec: dict | BuilderSpec, strategy_id: str = "custom:inline") -> Strategy:
    model = spec if isinstance(spec, BuilderSpec) else BuilderSpec.model_validate(spec)
    has_short = model.short_entry is not None and len(model.short_entry.rules) > 0

    def fn(df: pd.DataFrame, _params: dict, _ctx: dict) -> Signals:
        ev = _Evaluator(df)
        le, lx = ev.group(model.long_entry), ev.group(model.long_exit)
        se = ev.group(model.short_entry) if has_short else pd.Series(False, index=df.index)
        sx = ev.group(model.short_exit) if has_short else pd.Series(False, index=df.index)
        overlays = []
        for (name, params, output), series in ev.cache.items():
            if name in ("sma", "ema", "wma", "bollinger", "donchian", "keltner", "supertrend") and output != "direction":
                if len(overlays) < 6:
                    label = f"{name.upper()} {' '.join(str(v) for k, v in params if k != 'source')}" + ("" if output in ("value", "line") else f" {output}")
                    overlays.append({"name": label, "series": series, "color": "ind1" if len(overlays) % 2 == 0 else "ind2", "style": "solid"})
        return Signals(entries=le, exits=lx, short_entries=se, short_exits=sx, overlays=overlays)

    return Strategy(
        id=strategy_id,
        name=model.name,
        category="Custom",
        description=model.description,
        params=[],
        fn=fn,
        source="custom",
    )


def catalog() -> dict:
    return {
        "indicators": {k: {"params": v["params"], "outputs": v["outputs"]} for k, v in CATALOG.items()},
        "price_fields": list(PRICE_FIELDS),
        "comparators": list(COMPARATORS),
    }


__all__ = ["BuilderSpec", "compile_spec", "catalog", "Param"]
