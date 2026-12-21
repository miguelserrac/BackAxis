"""Optional Discord / Telegram webhooks for BackAxis notifications.

Configuration lives in the local SQLite settings (never sent anywhere else):
``webhook_enabled``, ``webhook_discord_url``, ``webhook_telegram_token``,
``webhook_telegram_chat_id`` and the per-event switches in ``notify_events``.

* Deliveries run on a background thread with a short timeout, so a slow or
  unreachable service never blocks the engine.
* The URL, bot token and chat id are registered as secrets with the
  diagnostics module: they are redacted from every log line and from the
  diagnostics ``.zip``, and error messages never echo them.
"""

from __future__ import annotations

import json
import logging
import threading
import urllib.error
import urllib.request
from urllib.parse import urlparse

from . import diagnostics

logger = logging.getLogger("backaxis.webhooks")

TIMEOUT_S = 5.0
DISCORD_HOSTS = {"discord.com", "discordapp.com", "ptb.discord.com", "canary.discord.com"}
TELEGRAM_API = "https://api.telegram.org"
EVENTS = ("jobs", "breakers", "engine", "scanner")
SECRET_KEYS = ("webhook_discord_url", "webhook_telegram_token", "webhook_telegram_chat_id")


class WebhookError(RuntimeError):
    """Delivery failed; the message never contains the URL or the token."""


def register_secrets(settings: dict) -> None:
    for key in SECRET_KEYS:
        value = str(settings.get(key) or "").strip()
        if value:
            diagnostics.register_secret(value)


def validate_discord_url(url: str) -> str:
    u = urlparse(url.strip())
    if u.scheme != "https" or (u.hostname or "").lower() not in DISCORD_HOSTS or not u.path.startswith("/api/webhooks/"):
        raise WebhookError("Discord webhook URL must be https://discord.com/api/webhooks/…")
    return url.strip()


def _post(url: str, payload: dict, timeout: float) -> int:
    data = json.dumps(payload).encode("utf-8")
    req = urllib.request.Request(url, data=data, method="POST",
                                 headers={"Content-Type": "application/json", "User-Agent": "BackAxis"})
    try:
        with urllib.request.urlopen(req, timeout=timeout) as resp:  # noqa: S310 - fixed https hosts only
            return int(resp.status)
    except urllib.error.HTTPError as exc:
        raise WebhookError(f"HTTP {exc.code}") from None
    except urllib.error.URLError as exc:
        raise WebhookError(type(exc.reason).__name__ if not isinstance(exc.reason, str) else "network error") from None
    except TimeoutError:
        raise WebhookError("timeout") from None


def text_of(title: str, body: str) -> str:
    return f"{title}\n{body}".strip()[:1900]


def send_discord(url: str, title: str, body: str, timeout: float = TIMEOUT_S) -> None:
    _post(validate_discord_url(url), {"content": f"**{title}**\n{body}"[:1900], "username": "BackAxis"}, timeout)


def send_telegram(token: str, chat_id: str, title: str, body: str, timeout: float = TIMEOUT_S) -> None:
    token, chat_id = token.strip(), str(chat_id).strip()
    if not token or not chat_id or "/" in token:
        raise WebhookError("Telegram needs a bot token and a chat id")
    _post(f"{TELEGRAM_API}/bot{token}/sendMessage", {"chat_id": chat_id, "text": text_of(title, body),
                                                     "disable_web_page_preview": True}, timeout)


def channels(settings: dict) -> dict[str, bool]:
    return {
        "discord": bool(str(settings.get("webhook_discord_url") or "").strip()),
        "telegram": bool(str(settings.get("webhook_telegram_token") or "").strip()
                         and str(settings.get("webhook_telegram_chat_id") or "").strip()),
    }


def deliver(settings: dict, title: str, body: str, only: str = "all", timeout: float = TIMEOUT_S,
            senders: dict | None = None) -> dict[str, str]:
    """Sends to every configured channel; returns ``{channel: "ok" | error}`` (no secrets)."""
    senders = senders or {"discord": send_discord, "telegram": send_telegram}
    out: dict[str, str] = {}
    configured = channels(settings)
    for ch, ok in configured.items():
        if not ok or (only != "all" and only != ch):
            continue
        try:
            if ch == "discord":
                senders["discord"](settings["webhook_discord_url"], title, body, timeout)
            else:
                senders["telegram"](settings["webhook_telegram_token"], settings["webhook_telegram_chat_id"], title, body, timeout)
            out[ch] = "ok"
            logger.info("Webhook %s delivered", ch)
        except WebhookError as exc:
            out[ch] = str(exc)
            logger.warning("Webhook %s failed: %s", ch, exc)
        except Exception as exc:  # noqa: BLE001 - never leak details that may hold the URL
            out[ch] = type(exc).__name__
            logger.warning("Webhook %s failed: %s", ch, type(exc).__name__)
    return out


def event_enabled(settings: dict, event: str) -> bool:
    if not settings.get("webhook_enabled"):
        return False
    events = settings.get("notify_events") or {}
    return event == "test" or bool(events.get(event, True))


def dispatch(settings: dict, event: str, title: str, body: str) -> bool:
    """Fire-and-forget delivery on a daemon thread. Returns True when something was queued."""
    if not event_enabled(settings, event) or not any(channels(settings).values()):
        return False
    threading.Thread(target=deliver, args=(dict(settings), title, body), name="webhook", daemon=True).start()
    return True
