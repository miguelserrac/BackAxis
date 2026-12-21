"""Lightweight execution log collected per request and shown in the UI console."""

from __future__ import annotations

import logging
import time
from dataclasses import dataclass, field

logger = logging.getLogger("backaxis")


@dataclass
class RunLog:
    entries: list[dict] = field(default_factory=list)
    _t0: float = field(default_factory=time.perf_counter)
    #: Structured facts about the run collected along the way (offline data, sources...).
    flags: dict = field(default_factory=dict)

    def flag(self, key: str, value=True) -> None:
        self.flags[key] = value

    def add_source(self, symbol: str, source: str) -> None:
        self.flags.setdefault("sources", {})[symbol] = source

    def _add(self, level: str, msg: str) -> None:
        self.entries.append(
            {
                "t": round((time.perf_counter() - self._t0) * 1000.0, 1),
                "level": level,
                "msg": msg,
            }
        )
        getattr(logger, "warning" if level == "warn" else level, logger.info)(msg)

    def info(self, msg: str) -> None:
        self._add("info", msg)

    def warn(self, msg: str) -> None:
        self._add("warn", msg)

    def error(self, msg: str) -> None:
        self._add("error", msg)

    def success(self, msg: str) -> None:
        self.entries.append(
            {"t": round((time.perf_counter() - self._t0) * 1000.0, 1), "level": "success", "msg": msg}
        )
        logger.info(msg)
