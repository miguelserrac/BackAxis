"""Professional risk profiles expressed as ``BacktestRequest`` fields.

These mirror the one-click profiles of the desktop UI (``frontend/src/lib/presets.ts``)
so MCP clients can ask for the same configurations by id. Explicit request fields
always take precedence over the profile.
"""

from __future__ import annotations

from typing import Any

_OOS = {"oos_mode": "ratio", "oos_ratio": 0.3}

PRESETS: dict[str, dict[str, Any]] = {
    "conservative": {
        "direction": "long", "order_type": "market",
        "commission_pct": 0.05, "slippage_pct": 0.02, "spread_pct": 0.02, "min_commission": 1.0,
        "sizing": "risk", "risk_per_trade_pct": 0.5, "max_leverage": 1.0,
        "stop_atr": 3.0, "trailing_atr": 4.0, "trend_filter_ema": 200,
        "max_dd_limit_pct": 15.0, "dd_action": "reduce", "max_entries": 1, **_OOS,
    },
    "balanced": {
        "direction": "long",
        "commission_pct": 0.05, "slippage_pct": 0.03, "spread_pct": 0.02,
        "sizing": "vol_target", "vol_target_pct": 12.0, "max_leverage": 1.5,
        "stop_atr": 2.5, "breakeven_trigger_r": 1.0,
        "max_dd_limit_pct": 20.0, "dd_action": "reduce", **_OOS,
    },
    "momentum": {
        "direction": "both",
        "commission_pct": 0.05, "slippage_pct": 0.05, "spread_pct": 0.02, "borrow_rate_pct": 3.0,
        "sizing": "risk", "risk_per_trade_pct": 1.5, "max_leverage": 2.0,
        "stop_atr": 2.0, "trailing_atr": 3.0,
        "scale_out_trigger_r": 2.0, "scale_out_fraction_pct": 50.0, "max_entries": 2,
        "adx_min": 20.0, "max_consecutive_losses": 5, "loss_pause_bars": 10, **_OOS,
    },
    "crypto_spot": {
        "direction": "long",
        "commission_pct": 0.1, "commission_maker_pct": 0.08, "slippage_pct": 0.05, "spread_pct": 0.02,
        "slippage_mode": "atr", "slippage_atr": 0.05,
        "sizing": "risk", "risk_per_trade_pct": 1.0, "max_leverage": 1.0,
        "stop_atr": 3.0, "trailing_atr": 3.5,
        "daily_loss_limit_pct": 5.0, "max_dd_limit_pct": 25.0, "dd_action": "pause",
        "annualization": "auto", **_OOS,
    },
    "crypto_perp": {
        "direction": "both",
        "commission_pct": 0.05, "commission_maker_pct": 0.02, "slippage_pct": 0.03, "spread_pct": 0.01,
        "slippage_mode": "atr", "slippage_atr": 0.05, "funding_rate_pct": 10.0,
        "sizing": "risk", "risk_per_trade_pct": 1.0, "max_leverage": 3.0,
        "stop_atr": 2.0, "breakeven_trigger_r": 1.0, "scale_out_trigger_r": 1.5,
        "daily_loss_limit_pct": 4.0, "max_dd_limit_pct": 20.0, "dd_action": "pause", "dd_pause_bars": 30,
        "max_consecutive_losses": 4, "loss_pause_bars": 12, **_OOS,
    },
    "intraday": {
        "direction": "both", "order_type": "limit", "order_offset_pct": 0.1, "order_valid_bars": 2,
        "commission_pct": 0.03, "commission_maker_pct": 0.01, "min_commission": 1.0,
        "slippage_pct": 0.02, "spread_pct": 0.02, "slippage_mode": "atr", "slippage_atr": 0.1,
        "sizing": "risk", "risk_per_trade_pct": 0.5, "max_leverage": 4.0,
        "stop_atr": 1.5, "take_profit_pct": 1.5, "time_stop_bars": 12, "time_stop_min_return_pct": 0.2,
        "hour_start": 14, "hour_end": 20, "weekdays": [0, 1, 2, 3, 4], "cooldown_bars": 3,
        "daily_loss_limit_pct": 2.0, "max_consecutive_losses": 3, "loss_pause_bars": 8, **_OOS,
    },
}

DESCRIPTIONS = {
    "conservative": "Long-only swing: 0.5% risk per trade, 3 ATR stop, 4 ATR trailing, EMA 200 trend filter, size cut at 15% drawdown.",
    "balanced": "Long-only, 12% volatility target, 2.5 ATR stop, break-even at +1R, size cut at 20% drawdown.",
    "momentum": "Long & short, 1.5% risk, 2 ATR stop, 3 ATR trailing, scale-out at 2R, pyramiding x2, ADX > 20.",
    "crypto_spot": "Crypto spot long-only, maker/taker fees, ATR slippage, 1% risk, daily loss and drawdown breakers.",
    "crypto_perp": "Crypto perpetuals long & short, funding cost, 3x max leverage, break-even and scale-out, breakers.",
    "intraday": "Intraday limit orders, 0.5% risk, 1.5 ATR stop, 1.5% target, time stop, session hours, tight breakers.",
}


def describe() -> list[dict]:
    return [{"id": k, "description": DESCRIPTIONS[k], "fields": v} for k, v in PRESETS.items()]
