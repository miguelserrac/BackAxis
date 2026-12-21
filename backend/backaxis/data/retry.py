"""Provider resilience: retries with exponential backoff and jitter, plus offline detection.

Transient failures (HTTP 429 rate limits, timeouts, temporary 5xx, dropped
connections) are retried with ``base * 2**attempt`` seconds of backoff capped at
``cap`` and randomized with full jitter, so several windows or symbols never
retry in lockstep. Permanent failures (unknown ticker, delisted symbol, bad
arguments) are raised immediately.

Connectivity failures (DNS resolution, unreachable network, refused
connections) mark the process offline for a short period: during that window
every download is skipped at once and callers serve their local SQLite data
instead of waiting on timeouts, so the interface never hangs without a network.
"""

from __future__ import annotations

import logging
import random
import socket
import threading
import time
from typing import Callable, TypeVar

T = TypeVar("T")

logger = logging.getLogger("backaxis.data")

#: Seconds during which downloads are skipped after a connectivity failure.
OFFLINE_HOLD_S = 45.0

_TRANSIENT_HINTS = (
    "429",
    "too many requests",
    "rate limit",
    "ratelimit",
    "rate-limit",
    "timed out",
    "timeout",
    "temporarily",
    "temporary",
    "try again",
    "service unavailable",
    "bad gateway",
    "gateway time",
    "502",
    "503",
    "504",
    "connection reset",
    "connection aborted",
    "remote end closed",
    "remotedisconnected",
    "incomplete read",
    "ddos",
)

_OFFLINE_HINTS = (
    "name or service not known",
    "nodename nor servname",
    "getaddrinfo failed",
    "failed to resolve",
    "temporary failure in name resolution",
    "no address associated",
    "network is unreachable",
    "no route to host",
    "connection refused",
    "could not resolve host",
    "failed to establish a new connection",
    "nameresolutionerror",
    "max retries exceeded",
    "offline",
)

#: Regional restrictions and unknown symbols: retrying the same source never helps.
_PERMANENT_HINTS = (
    " 451",
    "451 ",
    "restricted location",
    "not available in your",
    "unavailable for legal reasons",
    "badsymbol",
    "does not have market symbol",
    "not found",
    "delisted",
    "no data found",
    "invalid symbol",
)

_TRANSIENT_TYPES = (
    "NetworkError",
    "RequestTimeout",
    "DDoSProtection",
    "RateLimitExceeded",
    "ExchangeNotAvailable",
    "OnMaintenance",
    "YFRateLimitError",
    "Timeout",
    "ReadTimeout",
    "ConnectTimeout",
    "ConnectionError",
    "TimeoutError",
)


def _chain(exc: BaseException) -> list[BaseException]:
    out, seen = [], set()
    cur: BaseException | None = exc
    while cur is not None and id(cur) not in seen:
        out.append(cur)
        seen.add(id(cur))
        cur = cur.__cause__ or cur.__context__
    return out


def is_offline_error(exc: BaseException) -> bool:
    for e in _chain(exc):
        if isinstance(e, socket.gaierror):
            return True
        if isinstance(e, (ConnectionRefusedError,)) or (isinstance(e, OSError) and getattr(e, "errno", None) in (101, 113, 10051, 10065)):
            return True
        text = f"{type(e).__name__} {e}".lower()
        if any(h in text for h in _OFFLINE_HINTS):
            return True
    return False


def is_transient_error(exc: BaseException) -> bool:
    if is_offline_error(exc):
        return True
    chain = _chain(exc)
    if any(h in f" {type(e).__name__} {e} ".lower() for e in chain for h in _PERMANENT_HINTS):
        return False
    for e in chain:
        names = {t.__name__ for t in type(e).__mro__}
        if names.intersection(_TRANSIENT_TYPES):
            return True
        if isinstance(e, (TimeoutError, ConnectionError)):
            return True
        text = f"{type(e).__name__} {e}".lower()
        if any(h in text for h in _TRANSIENT_HINTS):
            return True
    return False


class NetworkState:
    """Process-wide offline circuit breaker shared by every provider."""

    def __init__(self, hold_s: float = OFFLINE_HOLD_S, clock: Callable[[], float] = time.monotonic) -> None:
        self._hold = hold_s
        self._clock = clock
        self._until = 0.0
        self._reason = ""
        self._lock = threading.Lock()

    def mark_offline(self, reason: str = "") -> None:
        with self._lock:
            self._until = self._clock() + self._hold
            self._reason = reason[:200]
        logger.warning("Network unavailable, serving local data for %.0f s: %s", self._hold, reason[:200])

    def mark_online(self) -> None:
        with self._lock:
            self._until = 0.0
            self._reason = ""

    def is_offline(self) -> bool:
        with self._lock:
            return self._clock() < self._until

    @property
    def reason(self) -> str:
        with self._lock:
            return self._reason


NETWORK = NetworkState()


class OfflineError(ConnectionError):
    """Raised instead of attempting a download while the network is known to be down."""


def backoff_delay(attempt: int, base: float, cap: float, rng: random.Random | None = None) -> float:
    """Full-jitter exponential backoff: uniform in [0, min(cap, base * 2**attempt)]."""
    ceiling = min(cap, base * (2 ** attempt))
    return (rng or random).uniform(0.0, ceiling) if ceiling > 0 else 0.0


def with_retries(
    fn: Callable[[], T],
    *,
    attempts: int = 4,
    base: float = 0.8,
    cap: float = 8.0,
    sleep: Callable[[float], None] = time.sleep,
    on_retry: Callable[[int, BaseException, float], None] | None = None,
    network: NetworkState | None = NETWORK,
    is_transient: Callable[[BaseException], bool] = is_transient_error,
    rng: random.Random | None = None,
) -> T:
    """Calls ``fn`` and retries transient failures. Connectivity failures retry once at most."""
    if network is not None and network.is_offline():
        raise OfflineError(network.reason or "offline")
    last: BaseException | None = None
    for attempt in range(max(1, attempts)):
        try:
            result = fn()
        except Exception as exc:  # noqa: BLE001 - classified below
            last = exc
            offline = is_offline_error(exc)
            final = attempt >= attempts - 1 or (offline and attempt >= 1)
            if not is_transient(exc) or final:
                if offline and network is not None:
                    network.mark_offline(f"{type(exc).__name__}: {exc}")
                raise
            delay = backoff_delay(attempt, base, cap, rng)
            if on_retry is not None:
                on_retry(attempt + 1, exc, delay)
            logger.info("Transient provider error (%s), retry %d in %.2f s", type(exc).__name__, attempt + 1, delay)
            sleep(delay)
            continue
        if network is not None:
            network.mark_online()
        return result
    assert last is not None  # pragma: no cover - loop always returns or raises
    raise last
