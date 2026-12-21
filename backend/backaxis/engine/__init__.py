"""Backtesting engine.

``simulate`` dispatches to the vectorized fast path for the classic long-only
model and to the bar-by-bar event simulator whenever an advanced feature is
enabled (short selling, limit/stop orders, trailing stops, scale-out, filters,
circuit breakers, alternative sizing, financing...). Both produce identical
results on the shared feature set (covered by the test suite).
"""

from __future__ import annotations

import numpy as np
import pandas as pd

from .config import EngineConfig
from .events import simulate_events
from .fast import SimulationResult, Trade, simulate_fast
from .intrabar import POLICIES, SUB_TIMEFRAME, IntrabarStats, SubBarResolver

__all__ = ["EngineConfig", "SimulationResult", "Trade", "simulate", "simulate_fast", "simulate_events",
           "IntrabarStats", "SubBarResolver", "POLICIES", "SUB_TIMEFRAME"]


def simulate(
    df: pd.DataFrame,
    entries: pd.Series | np.ndarray,
    exits: pd.Series | np.ndarray,
    cfg: EngineConfig,
    short_entries: pd.Series | np.ndarray | None = None,
    short_exits: pd.Series | np.ndarray | None = None,
    force_events: bool = False,
    resolver: SubBarResolver | None = None,
) -> SimulationResult:
    """``resolver`` supplies lower-timeframe bars for ``intrabar_policy="sub_timeframe"``."""
    if force_events or cfg.needs_event_engine():
        return simulate_events(df, np.asarray(entries), np.asarray(exits), cfg,
                               None if short_entries is None else np.asarray(short_entries),
                               None if short_exits is None else np.asarray(short_exits), resolver=resolver)
    return simulate_fast(df, pd.Series(np.asarray(entries)), pd.Series(np.asarray(exits)), cfg, resolver=resolver)
