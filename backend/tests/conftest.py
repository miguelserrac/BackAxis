from __future__ import annotations

import numpy as np
import pandas as pd
import pytest

from backaxis.data import MarketData, Store


def make_ohlcv(n: int = 600, seed: int = 7, start: str = "2020-01-01", freq: str = "D") -> pd.DataFrame:
    rng = np.random.default_rng(seed)
    rets = rng.normal(0.0004, 0.015, n)
    close = 100 * np.exp(np.cumsum(rets))
    open_ = np.r_[close[0], close[:-1]] * (1 + rng.normal(0, 0.003, n))
    high = np.maximum(open_, close) * (1 + np.abs(rng.normal(0, 0.006, n)))
    low = np.minimum(open_, close) * (1 - np.abs(rng.normal(0, 0.006, n)))
    vol = rng.integers(1_000, 10_000, n).astype(float)
    idx = pd.date_range(start, periods=n, freq=freq, tz="UTC")
    return pd.DataFrame({"open": open_, "high": high, "low": low, "close": close, "volume": vol}, index=idx)


def frame(rows: list[tuple[float, float, float, float]], start: str = "2024-01-01") -> pd.DataFrame:
    idx = pd.date_range(start, periods=len(rows), freq="D", tz="UTC")
    o, h, l, c = zip(*rows)
    return pd.DataFrame({"open": o, "high": h, "low": l, "close": c, "volume": 1.0}, index=idx)


@pytest.fixture
def ohlcv() -> pd.DataFrame:
    return make_ohlcv()


@pytest.fixture
def store(tmp_path) -> Store:
    return Store(tmp_path / "test_cache.db")


class FakeFetcher:
    """Serves synthetic data for any range and records every request."""

    def __init__(self, data: pd.DataFrame | None = None):
        self.data = data if data is not None else make_ohlcv(3000, start="2015-01-01")
        self.calls: list[tuple[str, str, pd.Timestamp, pd.Timestamp]] = []

    def __call__(self, symbol, timeframe, start, end):
        self.calls.append((symbol, timeframe, pd.Timestamp(start), pd.Timestamp(end)))
        d = self.data
        return d[(d.index >= pd.Timestamp(start)) & (d.index <= pd.Timestamp(end))]


@pytest.fixture
def fake_fetcher() -> FakeFetcher:
    return FakeFetcher()


@pytest.fixture
def market_data(store, fake_fetcher) -> MarketData:
    return MarketData(store, fetchers={"yfinance": fake_fetcher, "ccxt": fake_fetcher})


@pytest.fixture(autouse=True)
def _network_online():
    """The offline circuit breaker is process-wide: every test starts online."""
    from backaxis.data.retry import NETWORK

    NETWORK.mark_online()
    yield
    NETWORK.mark_online()
