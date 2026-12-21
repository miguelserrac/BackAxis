"""Runtime configuration: data directory resolution and defaults."""

from __future__ import annotations

import os
import sys
from pathlib import Path

APP_NAME = "BackAxis"
CACHE_DB_NAME = "backaxis_cache.db"

_data_dir_override: Path | None = None


def set_data_dir(path: str | os.PathLike[str] | None) -> None:
    """Override the data directory (used by the desktop shell and tests)."""
    global _data_dir_override
    _data_dir_override = Path(path) if path else None


def data_dir() -> Path:
    if _data_dir_override is not None:
        base = _data_dir_override
    elif os.environ.get("BACKAXIS_DATA_DIR"):
        base = Path(os.environ["BACKAXIS_DATA_DIR"])
    elif sys.platform == "win32":
        base = Path(os.environ.get("LOCALAPPDATA", Path.home() / "AppData" / "Local")) / APP_NAME
    elif sys.platform == "darwin":
        base = Path.home() / "Library" / "Application Support" / APP_NAME
    else:
        base = Path(os.environ.get("XDG_DATA_HOME", Path.home() / ".local" / "share")) / APP_NAME
    base.mkdir(parents=True, exist_ok=True)
    return base


def cache_db_path() -> Path:
    return data_dir() / CACHE_DB_NAME


DEFAULT_SETTINGS: dict[str, object] = {
    "initial_capital": 10_000.0,
    "commission_pct": 0.10,
    "slippage_pct": 0.05,
    "position_size_pct": 100.0,
    "crypto_exchange": "binance",
    # Backup exchanges tried in order when the preferred one fails for a pair.
    "crypto_fallback_exchanges": ["kraken", "coinbase", "okx", "kucoin", "bybit"],
    "theme": "light",
    # Notifications: per-event switches (desktop notifications and webhooks) and webhook channels.
    "notify_events": {"jobs": True, "breakers": True, "engine": True, "scanner": True},
    "notify_desktop": True,
    "webhook_enabled": False,
    "webhook_discord_url": "",
    "webhook_telegram_token": "",
    "webhook_telegram_chat_id": "",
}
