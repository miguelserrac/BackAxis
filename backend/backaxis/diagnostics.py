"""Rotating logs and the sanitized diagnostics bundle.

Logs: the engine writes ``backend.log`` (5 MB × 3 rotated files) into the log
directory chosen by the desktop shell (Tauri's ``app_log_dir()``, e.g.
``%APPDATA%\\com.miguelserrac.backaxis\\logs`` on Windows), next to the shell's
own ``host.log`` and the captured sidecar output ``engine.log``. Without a shell
the directory defaults to ``<data dir>/logs``.

Diagnostics bundle: a ``.zip`` with the recent logs of the engine and the host
plus an environment summary (versions, OS, SQLite schema and size, number of
cached tickers). Every text file is sanitized before it is written: session and
MCP tokens, ``Authorization`` headers, API keys, secrets, passwords, e-mail
addresses and the user name inside home-directory paths are redacted.
"""

from __future__ import annotations

import getpass
import io
import json
import logging
import logging.handlers
import os
import platform
import re
import sqlite3
import sys
import threading
import time
import zipfile
from pathlib import Path
from typing import Iterable

from . import __version__
from .config import data_dir

LOG_FILE = "backend.log"
LOG_MAX_BYTES = 5 * 1024 * 1024
LOG_BACKUPS = 3
#: Bytes kept from the end of each log file in the bundle.
BUNDLE_TAIL_BYTES = 4 * 1024 * 1024
REDACTED = "[REDACTED]"
LOG_FORMAT = "%(asctime)s %(levelname)s %(name)s: %(message)s"

_log_dir: Path | None = None
#: Live secrets (webhook URLs, bot tokens, chat ids, MCP token) redacted literally everywhere.
_SECRETS: set[str] = set()
_SECRETS_LOCK = threading.Lock()


def register_secret(value: str) -> None:
    """Adds a value that must never appear in logs or in the diagnostics bundle."""
    value = str(value or "").strip()
    if len(value) >= 4:
        with _SECRETS_LOCK:
            _SECRETS.add(value)


def known_secrets() -> set[str]:
    with _SECRETS_LOCK:
        return set(_SECRETS)


def log_dir() -> Path:
    base = _log_dir or (data_dir() / "logs")
    base.mkdir(parents=True, exist_ok=True)
    return base


def setup_logging(directory: str | os.PathLike[str] | None = None, level: str = "INFO",
                  stream=None, max_bytes: int = LOG_MAX_BYTES, backups: int = LOG_BACKUPS) -> Path:
    """Root logging: rotating ``backend.log`` plus a stream handler (stderr, captured by the shell)."""
    global _log_dir
    if directory:
        _log_dir = Path(directory)
    target = log_dir() / LOG_FILE
    root = logging.getLogger()
    root.setLevel(level.upper())
    fmt = logging.Formatter(LOG_FORMAT)
    for h in list(root.handlers):
        if getattr(h, "_backaxis", False):
            root.removeHandler(h)
            h.close()
    try:
        fh = logging.handlers.RotatingFileHandler(target, maxBytes=max_bytes, backupCount=backups, encoding="utf-8", delay=True)
        fh.setFormatter(fmt)
        fh.addFilter(RedactingFilter())
        fh._backaxis = True  # type: ignore[attr-defined]
        root.addHandler(fh)
    except OSError as exc:  # read-only profile: keep the stream handler only
        print(f"BackAxis: file logging unavailable ({exc})", file=sys.stderr)
    sh = logging.StreamHandler(stream or sys.stderr)
    sh.setFormatter(fmt)
    sh.addFilter(RedactingFilter())
    sh._backaxis = True  # type: ignore[attr-defined]
    root.addHandler(sh)
    return target


# --------------------------------------------------------------------- redaction
_PATTERNS: list[tuple[re.Pattern[str], str]] = [
    # Discord webhook URLs and Telegram bot tokens (also inside api.telegram.org/bot<token>/ URLs)
    (re.compile(r"https?://(?:ptb\.|canary\.)?discord(?:app)?\.com/api/webhooks/[^\s\"'<>]+", re.I), "https://discord.com/api/webhooks/" + REDACTED),
    (re.compile(r"\b(bot)?\d{6,12}:[A-Za-z0-9_-]{30,}"), REDACTED),
    # Authorization headers (Bearer / Basic / token schemes)
    (re.compile(r"(?i)(authorization\s*[:=]\s*)(bearer|basic|token)?\s*[^\s\"',;]+"), r"\1\2 " + REDACTED),
    (re.compile(r"(?i)\b(bearer)\s+[A-Za-z0-9._~+/=-]{8,}"), r"\1 " + REDACTED),
    # key=value and "key": "value" forms of secrets
    (re.compile(r"(?i)([\"']?(?:x-)?(?:api[_-]?key|apikey|api[_-]?secret|secret(?:[_-]?key)?|access[_-]?token|refresh[_-]?token|chat[_-]?id|webhook[_-]?url|webhook_telegram_token|webhook_discord_url|"
                r"auth[_-]?token|session[_-]?token|token|password|passwd|pwd|private[_-]?key|client[_-]?secret|credentials?)[\"']?"
                r"\s*[:=]\s*[\"']?)([^\s\"',;&}]+)"), r"\1" + REDACTED),
    # e-mail addresses
    (re.compile(r"[A-Za-z0-9._%+-]+@[A-Za-z0-9.-]+\.[A-Za-z]{2,}"), "<email>"),
    # user names inside home directories (Windows, macOS, Linux)
    (re.compile(r"(?i)([A-Z]:[\\/]+(?:Users|Documents and Settings)[\\/]+)([^\\/\s\"']+)"), r"\1<user>"),
    (re.compile(r"(/Users/|/home/)([^/\s\"']+)"), r"\1<user>"),
]


def _secret_values(store=None) -> set[str]:
    """Live secrets known to the engine (MCP token, webhook settings), redacted literally wherever they appear."""
    values: set[str] = known_secrets()
    if store is not None:
        try:
            settings = store.get_settings()
            for key in ("webhook_discord_url", "webhook_telegram_token", "webhook_telegram_chat_id"):
                v = str(settings.get(key) or "").strip()
                if len(v) >= 4:
                    values.add(v)
        except Exception:  # noqa: BLE001 - best effort
            pass
    try:
        from .mcp_settings import SETTINGS_FILE

        for base in {data_dir(), log_dir().parent}:
            p = base / SETTINGS_FILE
            if p.is_file():
                tok = json.loads(p.read_text(encoding="utf-8")).get("token")
                if isinstance(tok, str) and len(tok) >= 8:
                    values.add(tok)
    except Exception:  # noqa: BLE001 - best effort
        pass
    return values


def _user_names() -> set[str]:
    names = set()
    for getter in (getpass.getuser, lambda: os.environ.get("USERNAME", ""), lambda: os.environ.get("USER", "")):
        try:
            n = getter()
        except Exception:  # noqa: BLE001
            n = ""
        if n and len(n) >= 3 and n.lower() not in ("root", "user", "admin", "runner"):
            names.add(n)
    return names


def sanitize(text: str, secrets: Iterable[str] = (), users: Iterable[str] = ()) -> str:
    for value in sorted({s for s in secrets if s}, key=len, reverse=True):
        text = text.replace(value, REDACTED)
    for pattern, repl in _PATTERNS:
        text = pattern.sub(repl, text)
    for name in sorted({u for u in users if u}, key=len, reverse=True):
        text = re.sub(rf"(?<![A-Za-z0-9]){re.escape(name)}(?![A-Za-z0-9])", "<user>", text)
    return text


class RedactingFilter(logging.Filter):
    """Keeps tokens and keys out of the log files in the first place."""

    def filter(self, record: logging.LogRecord) -> bool:
        try:
            msg = record.getMessage()
        except Exception:  # noqa: BLE001
            return True
        clean = sanitize(msg, known_secrets())
        if clean != msg:
            record.msg, record.args = clean, None
        return True


# ------------------------------------------------------------------------ bundle
def environment(store=None, extra: dict | None = None) -> dict:
    env = {
        "app": "BackAxis",
        "version": __version__,
        "generated_at": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()),
        "os": {"system": platform.system(), "release": platform.release(), "version": platform.version(),
               "machine": platform.machine()},
        "python": {"version": platform.python_version(), "implementation": platform.python_implementation(),
                   "frozen": bool(getattr(sys, "frozen", False))},
        "sqlite": {"library": sqlite3.sqlite_version},
        "cpu_count": os.cpu_count(),
    }
    for mod in ("pandas", "numpy", "fastapi", "yfinance", "ccxt", "mcp"):
        try:
            m = __import__(mod)
            env.setdefault("packages", {})[mod] = getattr(m, "__version__", "?")
        except Exception:  # noqa: BLE001 - optional or missing
            env.setdefault("packages", {})[mod] = None
    if store is not None:
        try:
            env["database"] = store.stats()
        except Exception as exc:  # noqa: BLE001
            env["database"] = {"error": type(exc).__name__}
    if extra:
        env |= extra
    return env


def _tail(path: Path, limit: int = BUNDLE_TAIL_BYTES) -> str:
    size = path.stat().st_size
    with path.open("rb") as fh:
        if size > limit:
            fh.seek(size - limit)
            fh.readline()  # drop the partial first line
        return fh.read().decode("utf-8", errors="replace")


def collect_logs(directories: Iterable[Path]) -> list[Path]:
    seen: dict[str, Path] = {}
    for d in directories:
        if d and Path(d).is_dir():
            for p in sorted(Path(d).iterdir()):
                if p.is_file() and (".log" in p.name) and p.name not in seen:
                    seen[p.name] = p
    return list(seen.values())


def build_bundle(store=None, extra_dirs: Iterable[Path] = (), extra_env: dict | None = None) -> bytes:
    """The diagnostics ``.zip`` (sanitized) as bytes."""
    secrets = _secret_values(store)
    users = _user_names()
    buf = io.BytesIO()
    logs = collect_logs([log_dir(), *extra_dirs])
    env = environment(store, extra_env)
    env["logs"] = [p.name for p in logs]
    with zipfile.ZipFile(buf, "w", compression=zipfile.ZIP_DEFLATED) as zf:
        zf.writestr("environment.json", sanitize(json.dumps(env, indent=2, default=str), secrets, users))
        for p in logs:
            try:
                zf.writestr(f"logs/{p.name}", sanitize(_tail(p), secrets, users))
            except OSError as exc:
                zf.writestr(f"logs/{p.name}.unavailable.txt", f"{type(exc).__name__}")
        zf.writestr("README.txt", "BackAxis diagnostics bundle. Tokens, keys, credentials, e-mail addresses and "
                                  "user names in paths have been redacted.\n")
    return buf.getvalue()
