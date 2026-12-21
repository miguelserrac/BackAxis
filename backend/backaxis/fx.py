"""Historical currency normalization for multi-asset portfolios.

Every component is converted to the portfolio's base currency before the
portfolio is combined:

1. The native currency of each asset is detected from its ticker (``SAN.MC`` →
   EUR, ``VOD.L`` → GBP, ``BTC/USDT`` → USDT…) or given explicitly.
2. USD stablecoins (USDT, USDC…) are treated as USD; crypto quoted in BTC/ETH is
   converted through ``BTC-USD`` / ``ETH-USD``.
3. The FX series is downloaded through the regular market-data service (so it
   is cached in SQLite like any other series): the direct pair (``EURUSD=X``),
   else the inverse pair (``USDEUR=X`` → 1 / rate), else a cross through USD.
4. Rates are aligned to the asset calendar with a strict backward as-of join:
   each asset bar uses the last FX observation stamped at or before it, never a
   later one (no look-ahead), and bars before the first FX observation stay
   unconverted and are reported instead of being back-filled.

When a pair cannot be obtained, or covers too little of the asset's history,
the asset is left in its native currency and the result carries a warning that
names it, so currencies are never mixed silently.
"""

from __future__ import annotations

from dataclasses import dataclass, field

import numpy as np
import pandas as pd

from .assets import profile
from .i18n import tr
from .logbook import RunLog

STABLECOINS = {"USDT", "USDC", "BUSD", "DAI", "TUSD", "FDUSD", "USDP", "PYUSD"}
CRYPTO_QUOTES = {"BTC", "ETH"}
#: Minimum share of an asset's bars that must have an FX rate for the conversion to be accepted.
MIN_COVERAGE = 0.9


def native_currency(symbol: str, overrides: dict[str, str] | None = None) -> str:
    s = symbol.strip().upper()
    if overrides and s in overrides:
        return overrides[s]
    return profile(s).currency.upper()


def fx_family(currency: str) -> str:
    """Currency used for FX lookups (stablecoins behave as USD)."""
    c = currency.upper()
    return "USD" if c in STABLECOINS else c


def align_asof(rate: pd.Series, index: pd.DatetimeIndex) -> pd.Series:
    """Last observation at or before each timestamp of ``index`` (strictly causal, no back-fill)."""
    rate = rate.dropna()
    rate = rate[~rate.index.duplicated(keep="last")].sort_index()
    if rate.empty:
        return pd.Series(np.nan, index=index)
    pos = rate.index.searchsorted(index, side="right") - 1
    vals = rate.to_numpy(dtype=float)
    out = np.where(pos >= 0, vals[np.clip(pos, 0, None)], np.nan)
    return pd.Series(out, index=index)


@dataclass
class Leg:
    pair: str
    invert: bool = False


@dataclass
class Conversion:
    symbol: str
    currency: str
    base: str
    status: str = "native"  # same | converted | failed | partial
    legs: list[str] = field(default_factory=list)
    coverage_pct: float | None = None
    message: str | None = None

    def to_dict(self) -> dict:
        return {
            "symbol": self.symbol,
            "currency": self.currency,
            "base": self.base,
            "status": self.status,
            "pairs": self.legs,
            "coverage_pct": None if self.coverage_pct is None else round(self.coverage_pct, 1),
            "message": self.message,
        }


def _routes(src: str, dst: str) -> list[list[Leg]]:
    """Candidate FX routes from ``src`` to ``dst`` (each a list of legs multiplied together)."""
    if src == dst:
        return [[]]
    if src in CRYPTO_QUOTES:
        first = Leg(f"{src}-USD")
        if dst == "USD":
            return [[first]]
        return [[first] + rest for rest in _routes("USD", dst)]
    routes = [[Leg(f"{src}{dst}=X")], [Leg(f"{dst}{src}=X", invert=True)]]
    if "USD" not in (src, dst):
        routes.append([Leg(f"{src}USD=X"), Leg(f"USD{dst}=X")])
        routes.append([Leg(f"USD{src}=X", invert=True), Leg(f"{dst}USD=X", invert=True)])
    return routes


class FxConverter:
    """Fetches (and caches) FX series through ``md`` and converts price series to ``base``."""

    def __init__(self, md, timeframe: str, start, end, log: RunLog | None = None) -> None:
        self.md = md
        self.timeframe = timeframe if timeframe in ("1d", "1wk") else "1d"
        # Intraday assets use daily FX: a daily bar is only known at the end of its day.
        self.delay = pd.Timedelta(days=1) if timeframe not in ("1d", "1wk") else None
        self.start, self.end = start, end
        self.log = log or RunLog()
        self._cache: dict[str, pd.Series | None] = {}

    def _series(self, pair: str) -> pd.Series | None:
        if pair not in self._cache:
            try:
                df = self.md.get_candles(pair, self.timeframe, self.start, self.end, log=self.log)
                close = df["close"].astype(float)
                if self.delay is not None:
                    close.index = close.index + self.delay
                self._cache[pair] = close
            except Exception as exc:  # noqa: BLE001 - reported by the caller
                self.log.info(tr("FX series {pair} unavailable: {error}", pair=pair, error=exc))
                self._cache[pair] = None
        return self._cache[pair]

    def rate(self, src: str, dst: str, index: pd.DatetimeIndex) -> tuple[pd.Series | None, list[str]]:
        """Rate series (``dst`` per ``src``) aligned to ``index`` and the pairs used."""
        for route in _routes(src, dst):
            total = pd.Series(1.0, index=index)
            used: list[str] = []
            ok = True
            for leg in route:
                s = self._series(leg.pair)
                if s is None or s.empty:
                    ok = False
                    break
                aligned = align_asof(s, index)
                total = total * (1.0 / aligned if leg.invert else aligned)
                used.append(f"1/{leg.pair}" if leg.invert else leg.pair)
            if ok:
                return total, used
        return None, []

    def convert(self, symbol: str, close: pd.Series, currency: str, base: str) -> tuple[pd.Series, Conversion]:
        conv = Conversion(symbol=symbol, currency=currency, base=base)
        src, dst = fx_family(currency), fx_family(base)
        if src == dst:
            conv.status = "same"
            if currency.upper() in STABLECOINS and currency.upper() != base.upper():
                conv.message = tr("{cur} treated as USD (stablecoin)", cur=currency)
            return close, conv
        rate, used = self.rate(src, dst, close.index)
        conv.legs = used
        if rate is None:
            conv.status = "failed"
            conv.message = tr("No FX series for {src}→{dst}: {symbol} left in {src}", src=src, dst=dst, symbol=symbol)
            return close, conv
        coverage = float(rate.notna().mean()) if len(rate) else 0.0
        conv.coverage_pct = coverage * 100.0
        if coverage < MIN_COVERAGE:
            conv.status = "failed"
            conv.message = tr("FX {pairs} covers only {pct}% of {symbol}: left in {src}", pairs=" × ".join(used),
                              pct=f"{coverage * 100:.0f}", symbol=symbol, src=src)
            return close, conv
        conv.status = "converted" if coverage >= 0.999 else "partial"
        if conv.status == "partial":
            conv.message = tr("FX {pairs} starts after {symbol}: {n} early bars dropped", pairs=" × ".join(used),
                              symbol=symbol, n=int(rate.isna().sum()))
        return close * rate, conv


def resolve_base(base: str, currencies: dict[str, str]) -> str:
    if base and base.lower() != "auto":
        return base.upper()
    values = [fx_family(c) for c in currencies.values()]
    if not values:
        return "USD"
    # The most common currency of the portfolio, USD on ties.
    counts = pd.Series(values).value_counts()
    top = counts[counts == counts.max()].index.tolist()
    return "USD" if "USD" in top else str(top[0])

