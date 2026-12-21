"""Intrabar resolution: which level was touched first when a bar spans both the stop and the target.

OHLC bars do not record the path between the open and the close. When a stop
and a profit target both fall inside ``[low, high]`` of the same bar (and the
open did not gap through either of them), the outcome depends on an assumption:

* ``conservative`` (default): the stop is assumed first (unfavourable case).
* ``optimistic``: the target is assumed first.
* ``sub_timeframe``: the bars of a lower timeframe covering that bar decide the
  real order. When they are missing, or a sub-bar still spans both levels, the
  conservative assumption is applied and the bar is counted as unresolved.

Both execution engines use the same :class:`IntrabarStats` counters, which are
reported with every backtest (result payload, execution log, tearsheet, exports).
"""

from __future__ import annotations

from dataclasses import dataclass

import numpy as np
import pandas as pd

POLICIES = ("conservative", "optimistic", "sub_timeframe")
STOP_FIRST = "stop"
TARGET_FIRST = "target"

#: Lower timeframe used to resolve each timeframe in ``sub_timeframe`` mode.
SUB_TIMEFRAME = {"1wk": "1d", "1d": "1h", "4h": "1h", "1h": "15m", "15m": None}


@dataclass
class IntrabarStats:
    policy: str = "conservative"
    ambiguous: int = 0  # bars where the stop and the target were both inside the range
    resolved: int = 0  # sub_timeframe: order decided by lower-timeframe bars
    unresolved: int = 0  # sub_timeframe: fell back to the conservative assumption
    stop_first: int = 0  # outcome counts over the ambiguous bars
    target_first: int = 0

    def to_dict(self, sub_timeframe: str | None = None) -> dict:
        out = {
            "policy": self.policy,
            "ambiguous_bars": self.ambiguous,
            "stop_first": self.stop_first,
            "target_first": self.target_first,
        }
        if self.policy == "sub_timeframe":
            out |= {"resolved": self.resolved, "unresolved": self.unresolved, "sub_timeframe": sub_timeframe}
        return out


class SubBarResolver:
    """Decides the touch order inside a bar from lower-timeframe candles (UTC unix seconds)."""

    def __init__(self, sub: pd.DataFrame, bar_seconds: int, timeframe: str | None = None) -> None:
        idx = sub.index
        ts = np.asarray(idx.as_unit("ns").asi8 // 1_000_000_000, dtype=np.int64) if isinstance(idx, pd.DatetimeIndex) else np.asarray(idx, dtype=np.int64)
        order = np.argsort(ts, kind="stable")
        self.ts = ts[order]
        self.high = sub["high"].to_numpy(dtype=np.float64)[order]
        self.low = sub["low"].to_numpy(dtype=np.float64)[order]
        self.bar_seconds = int(bar_seconds)
        self.timeframe = timeframe

    def __len__(self) -> int:
        return len(self.ts)

    def first_touch(self, t0: int, t1: int | None, stop: float, target: float, direction: int) -> str | None:
        """``"stop"`` / ``"target"`` for the first level crossed in ``[t0, t1)``; None when undecidable."""
        end = int(t1) if t1 is not None and t1 > t0 else int(t0) + self.bar_seconds
        lo_i = int(np.searchsorted(self.ts, int(t0), side="left"))
        hi_i = int(np.searchsorted(self.ts, end, side="left"))
        if hi_i <= lo_i:
            return None
        for k in range(lo_i, hi_i):
            h, lo = self.high[k], self.low[k]
            if direction == 1:
                hit_stop, hit_target = lo <= stop, h >= target
            else:
                hit_stop, hit_target = h >= stop, lo <= target
            if hit_stop and hit_target:
                return None  # still ambiguous at the finer resolution
            if hit_stop:
                return STOP_FIRST
            if hit_target:
                return TARGET_FIRST
        return None  # the sub-bars never reach either level (data mismatch)


def decide(stats: IntrabarStats, resolver: SubBarResolver | None, t0: int, t1: int | None, stop: float,
           target: float, direction: int) -> str:
    """Records an ambiguous bar and returns which level fills first under the active policy."""
    stats.ambiguous += 1
    outcome = STOP_FIRST
    if stats.policy == "optimistic":
        outcome = TARGET_FIRST
    elif stats.policy == "sub_timeframe":
        found = resolver.first_touch(t0, t1, stop, target, direction) if resolver is not None else None
        if found is None:
            stats.unresolved += 1
        else:
            stats.resolved += 1
            outcome = found
    if outcome == STOP_FIRST:
        stats.stop_first += 1
    else:
        stats.target_first += 1
    return outcome
