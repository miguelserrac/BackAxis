"""BackAxis user strategy template.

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
