"""Long-running jobs: progress reporting and cooperative cancellation.

A job is registered under an id chosen by the caller (the UI generates one per
run and sends it as ``?job_id=`` on the long request). The work itself runs
inside the normal request, so responses keep their usual shape; meanwhile any
window can read ``GET /api/jobs/{id}`` for progress and ``POST
/api/jobs/{id}/cancel`` to stop it.

Engine code calls :func:`checkpoint` between units of work (grid cells, folds,
Monte Carlo batches, watchlist symbols). Once cancelled, the next checkpoint
raises :class:`JobCancelled`, process pools are shut down with their pending
futures cancelled and their worker processes terminated, so no orphan keeps
burning CPU.
"""

from __future__ import annotations

import contextlib
import contextvars
import threading
import time
import uuid
from collections import OrderedDict
from dataclasses import dataclass, field
from typing import Iterator

#: Finished jobs kept for status queries.
KEEP_FINISHED = 64


class JobCancelled(Exception):
    """Raised at a checkpoint once the running job has been cancelled."""


@dataclass
class Job:
    id: str
    kind: str
    status: str = "running"  # running | done | error | cancelled
    done: int = 0
    total: int = 0
    message: str = ""
    error: str | None = None
    created: float = field(default_factory=time.time)
    finished: float | None = None
    cancel_event: threading.Event = field(default_factory=threading.Event)
    _lock: threading.Lock = field(default_factory=threading.Lock, repr=False)

    @property
    def cancelled(self) -> bool:
        return self.cancel_event.is_set()

    def cancel(self) -> None:
        self.cancel_event.set()

    def set_total(self, total: int) -> None:
        with self._lock:
            self.total = max(int(total), 0)

    def add_total(self, extra: int) -> None:
        with self._lock:
            self.total += max(int(extra), 0)

    def advance(self, n: int = 1, message: str | None = None) -> None:
        with self._lock:
            self.done += int(n)
            if message is not None:
                self.message = message

    def to_dict(self) -> dict:
        with self._lock:
            pct = (100.0 * self.done / self.total) if self.total else None
            return {
                "id": self.id,
                "kind": self.kind,
                "status": "cancelling" if self.status == "running" and self.cancelled else self.status,
                "done": self.done,
                "total": self.total,
                "progress_pct": None if pct is None else round(min(pct, 100.0), 1),
                "message": self.message,
                "error": self.error,
                "elapsed_s": round((self.finished or time.time()) - self.created, 2),
            }


_current: contextvars.ContextVar[Job | None] = contextvars.ContextVar("backaxis_job", default=None)


def current() -> Job | None:
    return _current.get()


def checkpoint() -> None:
    """Raises :class:`JobCancelled` when the job of the current context was cancelled."""
    job = _current.get()
    if job is not None and job.cancelled:
        raise JobCancelled(job.id)


def progress(n: int = 1, message: str | None = None) -> None:
    job = _current.get()
    if job is not None:
        job.advance(n, message)


def add_total(extra: int) -> None:
    job = _current.get()
    if job is not None:
        job.add_total(extra)


class JobManager:
    def __init__(self, keep: int = KEEP_FINISHED) -> None:
        self._jobs: OrderedDict[str, Job] = OrderedDict()
        self._lock = threading.Lock()
        self._keep = keep

    def create(self, kind: str, job_id: str | None = None) -> Job:
        jid = (job_id or uuid.uuid4().hex)[:64]
        with self._lock:
            existing = self._jobs.get(jid)
            job = Job(id=jid, kind=kind)
            # A cancel that arrived before the request started still applies.
            if existing is not None and existing.status == "pending" and existing.cancelled:
                job.cancel()
            self._jobs[jid] = job
            self._prune()
        return job

    def get(self, job_id: str) -> Job | None:
        with self._lock:
            return self._jobs.get(job_id)

    def cancel(self, job_id: str) -> Job:
        """Cancels a running job. An unknown id is remembered so a request that starts later stops at once."""
        with self._lock:
            job = self._jobs.get(job_id)
            if job is None:
                job = Job(id=job_id[:64], kind="unknown", status="pending")
                self._jobs[job.id] = job
                self._prune()
        job.cancel()
        return job

    def list(self) -> list[dict]:
        with self._lock:
            jobs = list(self._jobs.values())
        return [j.to_dict() for j in reversed(jobs) if j.status != "pending"]

    def _prune(self) -> None:
        finished = [k for k, j in self._jobs.items() if j.status not in ("running",)]
        for k in finished[: max(0, len(finished) - self._keep)]:
            self._jobs.pop(k, None)

    @contextlib.contextmanager
    def run(self, kind: str, job_id: str | None = None) -> Iterator[Job]:
        """Registers a job for the duration of the block and makes it current for checkpoints."""
        job = self.create(kind, job_id)
        token = _current.set(job)
        try:
            yield job
        except JobCancelled:
            job.status = "cancelled"
            raise
        except BaseException as exc:
            job.status = "cancelled" if job.cancelled else "error"
            job.error = str(exc)[:500]
            raise
        else:
            job.status = "cancelled" if job.cancelled else "done"
        finally:
            job.finished = time.time()
            _current.reset(token)


def terminate_pool(pool) -> None:
    """Stops a ProcessPoolExecutor at once: cancel pending work and kill its workers."""
    # shutdown() forgets the worker handles, so take them first.
    procs = list((getattr(pool, "_processes", None) or {}).values())
    try:
        pool.shutdown(wait=False, cancel_futures=True)
    except Exception:  # noqa: BLE001 - best effort
        pass
    for p in procs:
        try:
            if p.is_alive():
                p.terminate()
        except Exception:  # noqa: BLE001
            continue
    for p in procs:
        try:
            p.join(timeout=2)
            if p.is_alive():
                p.kill()
                p.join(timeout=1)
        except Exception:  # noqa: BLE001
            continue
