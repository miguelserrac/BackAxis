"""In-memory store of recent backtest results.

Pop-out panels and other windows fetch a run by reference (``GET /api/runs/{ref}``)
instead of receiving the full payload through the shell, and MCP clients read the
trade log of a previous run by its id. Both share this store, so a run started by
an MCP client can be shown in the UI and vice versa.
"""

from __future__ import annotations

import threading
import time
import uuid
from collections import OrderedDict

#: Recent results kept in memory (full payloads, so keep the number small).
RUN_CACHE_SIZE = 8


class RunStore:
    def __init__(self, size: int = RUN_CACHE_SIZE) -> None:
        self._size = size
        self._runs: OrderedDict[str, dict] = OrderedDict()
        self._meta: dict[str, dict] = {}
        self._lock = threading.Lock()

    def add(self, result: dict, source: str = "ui") -> str:
        """Stores a backtest result, tags it with ``run_ref`` and returns the reference."""
        ref = uuid.uuid4().hex
        result["run_ref"] = ref
        with self._lock:
            self._runs[ref] = result
            self._meta[ref] = {"source": source, "created_at": time.time()}
            while len(self._runs) > self._size:
                old, _ = self._runs.popitem(last=False)
                self._meta.pop(old, None)
        return ref

    def get(self, ref: str) -> dict | None:
        with self._lock:
            return self._runs.get(ref)

    def meta(self, ref: str) -> dict | None:
        with self._lock:
            return self._meta.get(ref)

    def latest(self, source: str | None = None) -> dict | None:
        with self._lock:
            for ref in reversed(self._runs):
                if source is None or self._meta[ref]["source"] == source:
                    return self._runs[ref]
        return None

    def list(self) -> list[dict]:
        """Newest first: reference, source and a one-line description of each run."""
        with self._lock:
            items = list(self._runs.items())
            meta = dict(self._meta)
        out = []
        for ref, r in reversed(items):
            req = r.get("request", {})
            out.append(
                {
                    "run_id": ref,
                    "source": meta[ref]["source"],
                    "created_at": int(meta[ref]["created_at"]),
                    "symbol": req.get("symbol"),
                    "timeframe": req.get("timeframe"),
                    "strategy": req.get("strategy"),
                    "trades": len(r.get("trades", [])),
                }
            )
        return out

    def __len__(self) -> int:
        with self._lock:
            return len(self._runs)
