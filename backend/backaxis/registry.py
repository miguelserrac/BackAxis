"""Resolves strategy ids across built-in, user (Python) and custom (Builder) strategies.

Ids: ``ma_cross`` (built-in), ``user:<file>`` (Python plugin), ``custom:<id>``
(Builder strategy stored in SQLite) or ``custom:inline`` (spec sent with the request).
Workers of the optimizer process pool receive a picklable descriptor instead of
the strategy object and rebuild it with :func:`from_descriptor`.
"""

from __future__ import annotations

from pathlib import Path

from .builder import compile_spec
from .i18n import tr
from .strategies import STRATEGIES, Strategy
from . import user_strategies


def resolve(strategy_id: str, store=None, inline_spec: dict | None = None) -> Strategy:
    if strategy_id in STRATEGIES:
        return STRATEGIES[strategy_id]
    if strategy_id.startswith("user:"):
        s = user_strategies.all_user_strategies().get(strategy_id)
        if s is None:
            raise ValueError(tr("Unknown strategy '{id}'", id=strategy_id))
        return s
    if strategy_id.startswith("custom:"):
        if inline_spec is not None:
            return compile_spec(inline_spec, strategy_id)
        if store is None:
            raise ValueError(tr("Unknown strategy '{id}'", id=strategy_id))
        try:
            row = store.get_custom_strategy(int(strategy_id.split(":", 1)[1]))
        except ValueError:
            row = None
        if row is None:
            raise ValueError(tr("Unknown strategy '{id}'", id=strategy_id))
        return compile_spec(row["spec"], strategy_id)
    raise ValueError(tr("Unknown strategy '{id}'", id=strategy_id))


def descriptor(strategy: Strategy, store=None, inline_spec: dict | None = None) -> tuple:
    """Picklable recipe to rebuild a strategy inside a worker process."""
    if strategy.source == "user":
        return ("user", str(user_strategies.strategies_dir() / (strategy.id.split(":", 1)[1] + ".py")), strategy.id)
    if strategy.source == "custom":
        spec = inline_spec
        if spec is None and store is not None:
            spec = store.get_custom_strategy(int(strategy.id.split(":", 1)[1]))["spec"]
        return ("custom", spec, strategy.id)
    return ("builtin", strategy.id, strategy.id)


def from_descriptor(desc: tuple) -> Strategy:
    kind, payload, sid = desc
    if kind == "builtin":
        return STRATEGIES[payload]
    if kind == "user":
        return user_strategies.load_file(Path(payload))
    return compile_spec(payload, sid)


def list_all(store=None) -> list[dict]:
    out = [s.describe() for s in STRATEGIES.values()]
    out += [s.describe() for s in user_strategies.all_user_strategies().values()]
    if store is not None:
        for row in store.list_custom_strategies():
            try:
                s = compile_spec(row["spec"], f"custom:{row['id']}")
                out.append(s.describe())
            except Exception:  # invalid stored spec: skip, the Builder view still lists it
                continue
    return out
