"""Asset-class detection and professional defaults.

The class drives the annualization factor (trading days per year), typical
execution costs, the quote currency symbol and the price precision.
"""

from __future__ import annotations

from dataclasses import asdict, dataclass

import numpy as np
import pandas as pd

CRYPTO_BASES = {
    "BTC", "ETH", "SOL", "BNB", "XRP", "ADA", "DOGE", "AVAX", "DOT", "LINK", "MATIC", "LTC", "TRX", "TON", "SHIB",
    "ATOM", "XLM", "BCH", "NEAR", "APT", "ARB", "OP", "UNI", "ETC", "FIL", "SUI", "PEPE",
}

EURO_SUFFIXES = (".MC", ".DE", ".PA", ".AS", ".MI", ".BR", ".LS", ".VI", ".HE", ".IR", ".F")


@dataclass(frozen=True)
class AssetProfile:
    symbol: str
    asset_class: str  # equity | index | forex | crypto | future
    currency: str  # ISO-ish code
    currency_symbol: str
    price_decimals: int
    trading_days: int  # days per year with trading sessions
    commission_taker: float  # % of notional
    commission_maker: float
    spread: float  # %
    slippage: float  # %
    borrow_rate: float  # annual %
    funding_rate: float  # annual %
    benchmark: str
    timezone: str = "UTC"

    def to_dict(self) -> dict:
        return asdict(self)


_DEFAULTS = {
    #           taker  maker  spread  slip  borrow funding days benchmark
    "equity": (0.05, 0.05, 0.02, 0.02, 3.0, 0.0, 252, "SPY"),
    "index": (0.00, 0.00, 0.03, 0.01, 2.0, 0.0, 252, "^GSPC"),
    "forex": (0.00, 0.00, 0.01, 0.005, 0.0, 0.0, 260, "EURUSD=X"),
    "crypto": (0.10, 0.08, 0.02, 0.05, 0.0, 0.0, 365, "BTC-USD"),
    "future": (0.02, 0.02, 0.02, 0.02, 0.0, 0.0, 252, "^GSPC"),
}

_SYMBOLS = {"USD": "$", "EUR": "€", "GBP": "£", "JPY": "¥", "CHF": "CHF", "USDT": "₮", "USDC": "USDC", "BTC": "₿"}


def classify(symbol: str) -> str:
    s = symbol.strip().upper()
    if s.startswith("CSV:"):
        return "equity"
    if s.startswith("DEMO:"):  # bundled synthetic demonstration series
        return "crypto" if "CRYPTO" in s else "index"
    if "/" in s:
        return "crypto"
    if s.endswith("=X"):
        return "forex"
    if s.endswith("=F"):
        return "future"
    if s.startswith("^"):
        return "index"
    base, _, quote = s.partition("-")
    if quote in ("USD", "USDT", "EUR", "BTC") and base in CRYPTO_BASES:
        return "crypto"
    return "equity"


def _currency(symbol: str, asset_class: str) -> str:
    s = symbol.strip().upper()
    if asset_class == "crypto":
        quote = s.split("/")[-1] if "/" in s else s.split("-")[-1]
        return quote or "USD"
    if asset_class == "forex":
        pair = s.replace("=X", "")
        return pair[3:6] if len(pair) >= 6 else "USD"
    if s.endswith(EURO_SUFFIXES) or s in ("^IBEX", "^GDAXI", "^STOXX50E", "^FCHI"):
        return "EUR"
    if s.endswith(".L") or s == "^FTSE":
        return "GBP"
    if s.endswith(".T") or s == "^N225":
        return "JPY"
    return "USD"


#: Exchange time zone by ticker suffix (IANA names, so daylight saving is handled by tzdata).
_SUFFIX_TZ = {
    ".MC": "Europe/Madrid", ".DE": "Europe/Berlin", ".F": "Europe/Berlin", ".PA": "Europe/Paris",
    ".AS": "Europe/Amsterdam", ".MI": "Europe/Rome", ".BR": "Europe/Brussels", ".LS": "Europe/Lisbon",
    ".VI": "Europe/Vienna", ".HE": "Europe/Helsinki", ".IR": "Europe/Dublin", ".L": "Europe/London",
    ".SW": "Europe/Zurich", ".ST": "Europe/Stockholm", ".OL": "Europe/Oslo", ".CO": "Europe/Copenhagen",
    ".T": "Asia/Tokyo", ".HK": "Asia/Hong_Kong", ".SS": "Asia/Shanghai", ".SZ": "Asia/Shanghai",
    ".AX": "Australia/Sydney", ".TO": "America/Toronto", ".V": "America/Toronto", ".SA": "America/Sao_Paulo",
    ".MX": "America/Mexico_City", ".NS": "Asia/Kolkata", ".BO": "Asia/Kolkata", ".KS": "Asia/Seoul",
}
_INDEX_TZ = {
    "^IBEX": "Europe/Madrid", "^GDAXI": "Europe/Berlin", "^STOXX50E": "Europe/Berlin", "^FCHI": "Europe/Paris",
    "^FTSE": "Europe/London", "^N225": "Asia/Tokyo", "^HSI": "Asia/Hong_Kong",
}


def market_timezone(symbol: str) -> str:
    """IANA time zone of the exchange session (``UTC`` for 24/7 crypto and for forex)."""
    s = symbol.strip().upper()
    cls = classify(s)
    if cls in ("crypto", "forex") or s.startswith(("CSV:", "DEMO:")):
        return "UTC"
    if s in _INDEX_TZ:
        return _INDEX_TZ[s]
    for suffix, tz in _SUFFIX_TZ.items():
        if s.endswith(suffix):
            return tz
    return "America/New_York"


def profile(symbol: str, last_price: float | None = None) -> AssetProfile:
    cls = classify(symbol)
    taker, maker, spread, slip, borrow, funding, days, bench = _DEFAULTS[cls]
    cur = "USD" if symbol.strip().upper().startswith("DEMO:") else _currency(symbol, cls)
    if cls == "forex":
        decimals = 3 if cur == "JPY" else 5
    elif cls == "crypto" and last_price is not None:
        decimals = 2 if last_price >= 100 else 4 if last_price >= 1 else 6
    else:
        decimals = 2
    if cls == "crypto" and "/" in symbol:
        bench = "BTC/USDT"
    if symbol.strip().upper().startswith("DEMO:"):
        bench = symbol.strip().upper()  # stays offline: the demo series is its own benchmark
    return AssetProfile(
        symbol=symbol,
        asset_class=cls,
        currency=cur,
        currency_symbol=_SYMBOLS.get(cur, cur),
        price_decimals=decimals,
        trading_days=days,
        commission_taker=taker,
        commission_maker=maker,
        spread=spread,
        slippage=slip,
        borrow_rate=borrow,
        funding_rate=funding,
        benchmark=bench,
        timezone=market_timezone(symbol),
    )


def periods_per_year(index: pd.DatetimeIndex, trading_days: int) -> float:
    """Trading days per year × observed bars per trading day (robust for intraday)."""
    if len(index) < 2:
        return float(trading_days)
    days = index.normalize()
    per_day = pd.Series(1, index=days).groupby(level=0).sum()
    bars_per_day = float(np.median(per_day.to_numpy())) if len(per_day) else 1.0
    if len(per_day) >= 3:
        span_days = (days[-1] - days[0]).days or 1
        # Weekly (or sparser) data: fall back to the observed frequency.
        if len(per_day) / span_days < 1 / 3.5:
            years = (index[-1] - index[0]).total_seconds() / (365.25 * 86400)
            return (len(index) - 1) / years if years > 0 else float(trading_days)
    return trading_days * max(bars_per_day, 1.0)
