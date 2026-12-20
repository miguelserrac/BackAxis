"""User strategies written in Python, loaded from ``<data dir>/strategies/*.py``.

A strategy file must define::

    STRATEGY = {"name": "...", "description": "...", "category": "Custom",
                "params": [{"key": "period", "label": "Period", "type": "int",
                            "default": 20, "min": 2, "max": 200, "step": 1}]}

    def signals(df, params):            # or signals(df, params, ctx)
        ...                             # df: OHLCV DataFrame (UTC index)
        return {"entries": bool_series, "exits": bool_series,
                "short_entries": ..., "short_exits": ...}   # shorts optional

Each file is validated before registration: the ``signals`` signature is
checked and the function is executed on synthetic data, verifying that it
returns boolean series of the right length.
"""

from __future__ import annotations

import importlib.util
import inspect
import re
import threading
from pathlib import Path

import numpy as np
import pandas as pd

from .config import data_dir
from .strategies import Param, Signals, Strategy

TEMPLATE = '''"""BackAxis user strategy template.

Copy this file as <name>.py into this folder, edit it and press "Reload" in the
Strategy Builder view. Signals are evaluated at the close of each bar and
executed by the engine at the next bar, so only use data up to the current bar
(rolling windows, shift(1)...). Never use shift(-1) or centered windows.
"""

import pandas as pd

STRATEGY = {
    "name": "My SMA trend",
    "description": "Long above a rising moving average, flat below it.",
    "category": "Custom",
    "params": [
        {"key": "period", "label": "SMA period", "type": "int", "default": 50, "min": 5, "max": 400, "step": 1},
        {"key": "slope_bars", "label": "Slope bars", "type": "int", "default": 5, "min": 1, "max": 50, "step": 1},
    ],
}


def signals(df: pd.DataFrame, params: dict) -> dict:
    close = df["close"]
    sma = close.rolling(params["period"]).mean()
    rising = sma > sma.shift(params["slope_bars"])
    long_ok = (close > sma) & rising
    return {
        "entries": long_ok & ~long_ok.shift(1, fill_value=False),
        "exits": ~long_ok & long_ok.shift(1, fill_value=False),
        # Optional short side:
        # "short_entries": ..., "short_exits": ...,
    }
'''

_lock = threading.Lock()
_registry: dict[str, Strategy] = {}
_errors: list[dict] = []
_loaded = False


def strategies_dir() -> Path:
    d = data_dir() / "strategies"
    d.mkdir(parents=True, exist_ok=True)
    tpl = d / "TEMPLATE.py.txt"
    if not tpl.exists():
        tpl.write_text(TEMPLATE, encoding="utf-8")
    return d


def _synthetic(n: int = 300) -> pd.DataFrame:
    rng = np.random.default_rng(0)
    close = 100 * np.exp(np.cumsum(rng.normal(0, 0.01, n)))
    idx = pd.date_range("2020-01-01", periods=n, freq="D", tz="UTC")
    return pd.DataFrame(
        {"open": close, "high": close * 1.01, "low": close * 0.99, "close": close, "volume": 1000.0}, index=idx
    )


def _params(spec: list) -> list[Param]:
    out = []
    for p in spec or []:
        out.append(
            Param(
                key=str(p["key"]),
                label=str(p.get("label", p["key"])),
                type=str(p.get("type", "float")),
                default=p.get("default", 0),
                min=p.get("min"),
                max=p.get("max"),
                step=p.get("step"),
                options=p.get("options"),
            )
        )
    return out


def load_file(path: Path) -> Strategy:
    """Import, validate and wrap a user strategy file. Raises ValueError on problems."""
    mod_name = "backaxis_user_" + re.sub(r"\W", "_", path.stem)
    spec = importlib.util.spec_from_file_location(mod_name, path)
    if spec is None or spec.loader is None:
        raise ValueError("Cannot import file")
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    meta = getattr(module, "STRATEGY", None)
    fn = getattr(module, "signals", None)
    if not isinstance(meta, dict) or "name" not in meta:
        raise ValueError("Missing STRATEGY dict with a 'name'")
    if not callable(fn):
        raise ValueError("Missing signals(df, params) function")
    sig = inspect.signature(fn)
    positional = [p for p in sig.parameters.values() if p.kind in (p.POSITIONAL_ONLY, p.POSITIONAL_OR_KEYWORD)]
    if len(positional) not in (2, 3):
        raise ValueError("signals() must accept (df, params) or (df, params, ctx)")
    wants_ctx = len(positional) == 3
    params = _params(meta.get("params", []))

    def wrapped(df: pd.DataFrame, p: dict, ctx: dict) -> Signals:
        res = fn(df, p, ctx) if wants_ctx else fn(df, p)
        if not isinstance(res, dict) or "entries" not in res or "exits" not in res:
            raise ValueError("signals() must return a dict with 'entries' and 'exits'")
        return Signals(
            entries=res["entries"],
            exits=res["exits"],
            short_entries=res.get("short_entries"),
            short_exits=res.get("short_exits"),
            overlays=[],
        )

    strategy = Strategy(
        id=f"user:{path.stem}",
        name=str(meta["name"]),
        category=str(meta.get("category", "Custom")),
        description=str(meta.get("description", "")),
        params=params,
        fn=wrapped,
        source="user",
    )
    # Dry run on synthetic data before registering.
    test = _synthetic()
    out = strategy.run(test, {})
    for name in ("entries", "exits", "short_entries", "short_exits"):
        s = getattr(out, name)
        if s is None or len(s) != len(test):
            raise ValueError(f"'{name}' must have one value per bar")
    return strategy


def reload() -> dict:
    global _loaded
    with _lock:
        _registry.clear()
        _errors.clear()
        for path in sorted(strategies_dir().glob("*.py")):
            try:
                s = load_file(path)
                _registry[s.id] = s
            except Exception as exc:  # report and continue with the next file
                _errors.append({"file": path.name, "error": f"{type(exc).__name__}: {exc}"})
        _loaded = True
        return {"loaded": [s.describe() for s in _registry.values()], "errors": list(_errors), "folder": str(strategies_dir())}


def all_user_strategies() -> dict[str, Strategy]:
    if not _loaded:
        reload()
    return dict(_registry)


def errors() -> list[dict]:
    if not _loaded:
        reload()
    return list(_errors)
