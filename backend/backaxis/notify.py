"""Light server-sent events for the desktop UI.

Engine code (often running in worker threads) publishes small JSON events, for
example "an MCP client finished a backtest, here is its ``run_id``". Every open
workspace window keeps one ``EventSource`` on ``GET /api/events``; heavy payloads
never travel here, the UI fetches the run by reference.
"""

from __future__ import annotations

import asyncio
import json
import threading
import time
from collections.abc import AsyncIterator

#: Pending events per subscriber before the oldest are dropped (slow or frozen window).
QUEUE_SIZE = 64
#: Seconds between keep-alive comments, so proxies and WebViews keep the stream open.
KEEPALIVE_S = 15.0


class EventHub:
    def __init__(self) -> None:
        self._subscribers: set[tuple[asyncio.AbstractEventLoop, asyncio.Queue]] = set()
        self._lock = threading.Lock()

    @property
    def subscribers(self) -> int:
        with self._lock:
            return len(self._subscribers)

    def publish(self, event: str, data: dict) -> None:
        """Thread-safe: may be called from request handlers or worker threads."""
        message = {"event": event, "data": data, "ts": time.time()}
        with self._lock:
            targets = list(self._subscribers)
        for loop, queue in targets:
            try:
                loop.call_soon_threadsafe(_offer, queue, message)
            except RuntimeError:  # loop already closed: the stream is going away
                continue

    async def stream(self) -> AsyncIterator[str]:
        """Yields SSE frames until the client disconnects."""
        loop = asyncio.get_running_loop()
        queue: asyncio.Queue = asyncio.Queue(maxsize=QUEUE_SIZE)
        entry = (loop, queue)
        with self._lock:
            self._subscribers.add(entry)
        try:
            yield ": connected\n\n"
            while True:
                try:
                    msg = await asyncio.wait_for(queue.get(), timeout=KEEPALIVE_S)
                except asyncio.TimeoutError:
                    yield ": keep-alive\n\n"
                    continue
                yield f"event: {msg['event']}\ndata: {json.dumps(msg['data'], separators=(',', ':'))}\n\n"
        finally:
            with self._lock:
                self._subscribers.discard(entry)


def _offer(queue: asyncio.Queue, message: dict) -> None:
    if queue.full():
        try:
            queue.get_nowait()
        except asyncio.QueueEmpty:  # pragma: no cover - race with the consumer
            pass
    queue.put_nowait(message)
