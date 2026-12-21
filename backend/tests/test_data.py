"""Incremental SQLite cache, CSV import and ccxt pagination/fallback."""

from __future__ import annotations

from datetime import datetime, timezone

import pandas as pd
import pytest

from backaxis.data import DataError
from backaxis.data.providers import detect_source, fetch_ccxt, infer_timeframe, parse_csv


def test_first_request_downloads_then_serves_from_cache(market_data, fake_fetcher):
    df1 = market_data.get_candles("AAPL", "1d", "2018-01-01", "2019-12-31")
    assert len(fake_fetcher.calls) == 1
    df2 = market_data.get_candles("AAPL", "1d", "2018-01-01", "2019-12-31")
    assert len(fake_fetcher.calls) == 1  # pure cache hit
    pd.testing.assert_frame_equal(df1, df2)
    assert df1.index.tz is not None and df1.index.is_monotonic_increasing


def test_only_missing_segments_are_downloaded(market_data, fake_fetcher):
    market_data.get_candles("AAPL", "1d", "2018-01-01", "2018-12-31")
    market_data.get_candles("AAPL", "1d", "2017-06-01", "2019-06-30")
    calls = fake_fetcher.calls[1:]
    assert len(calls) == 2
    head, tail = calls
    assert head[2] == pd.Timestamp("2017-06-01", tz="UTC") and head[3] <= pd.Timestamp("2018-01-01", tz="UTC")
    # Tail re-fetch starts at the last stored candle (it may have been incomplete).
    assert pd.Timestamp("2018-12-01", tz="UTC") < tail[2] <= pd.Timestamp("2018-12-31", tz="UTC")
    assert tail[3] >= pd.Timestamp("2019-06-30", tz="UTC")
    df = market_data.get_candles("AAPL", "1d", "2017-06-01", "2019-06-30")
    assert len(fake_fetcher.calls) == 3
    assert not df.index.duplicated().any()


def test_cache_listing_and_delete(market_data, store):
    market_data.get_candles("MSFT", "1d", "2019-01-01", "2019-03-01")
    series = store.list_series()
    assert series[0]["symbol"] == "MSFT" and series[0]["rows"] > 0
    store.delete_series("MSFT", "1d")
    assert store.list_series() == []


def test_fetch_failure_falls_back_to_cache(store, fake_fetcher):
    from backaxis.data import MarketData

    md = MarketData(store, fetchers={"yfinance": fake_fetcher})
    md.get_candles("SPY", "1d", "2018-01-01", "2018-06-30")

    def broken(*_):
        raise DataError("offline")

    md2 = MarketData(store, fetchers={"yfinance": broken})
    df = md2.get_candles("SPY", "1d", "2018-01-01", "2018-09-30")
    assert len(df) > 100
    with pytest.raises(DataError):
        md2.get_candles("QQQ", "1d", "2018-01-01", "2018-09-30")


def test_source_detection():
    assert detect_source("AAPL") == "yfinance"
    assert detect_source("EURUSD=X") == "yfinance"
    assert detect_source("BTC/USDT") == "ccxt"
    assert detect_source("csv:my file") == "csv"


def test_csv_import_roundtrip(market_data):
    csv = "Date,Open,High,Low,Close,Volume\n" + "\n".join(
        f"2024-01-{d:02d},{100 + d},{101 + d},{99 + d},{100.5 + d},1000" for d in range(1, 29)
    )
    info = market_data.import_csv("my_data.csv", csv)
    assert info["symbol"] == "CSV:MY_DATA" and info["timeframe"] == "1d" and info["rows"] == 28
    df = market_data.get_candles("CSV:MY_DATA", "1d", "2024-01-01", "2024-01-31")
    assert len(df) == 28


def test_csv_parser_rejects_bad_files():
    with pytest.raises(DataError):
        parse_csv("foo,bar\n1,2\n3,4")
    df = parse_csv("timestamp;open;high;low;close\n1704067200;1;2;0.5;1.5\n1704070800;1.5;2;1;1.8\n1704074400;1.8;2;1;1.2")
    assert infer_timeframe(df) == "1h"


class FakeExchange:
    def __init__(self, name, fail=False):
        self.name, self.fail, self.calls = name, fail, 0

    def fetch_ohlcv(self, symbol, tf, since=None, limit=1000):
        if self.fail:
            raise ConnectionError("451 restricted location")
        self.calls += 1
        step = 3600_000
        end = int(datetime(2024, 3, 1, tzinfo=timezone.utc).timestamp() * 1000)
        rows = []
        t = since
        while t < end and len(rows) < limit:
            rows.append([t, 100.0, 101.0, 99.0, 100.5, 10.0])
            t += step
        return rows


def test_ccxt_paginates_and_falls_back():
    made = {}

    def factory(name):
        made[name] = FakeExchange(name, fail=(name == "binance"))
        return made[name]

    start = datetime(2024, 1, 1, tzinfo=timezone.utc)
    end = datetime(2024, 2, 29, 23, tzinfo=timezone.utc)
    df, used = fetch_ccxt("BTC/USDT", "1h", start, end, exchange="binance", exchange_factory=factory,
                          fallbacks=["okx", "kraken"], sleep=lambda _s: None)
    assert used == "okx"
    assert made["binance"].calls == 0 and "kraken" not in made  # restricted: no retries, first backup answers
    assert made["okx"].calls >= 2  # more than 1000 hourly bars → paginated
    assert len(df) == int((end - start).total_seconds() // 3600) + 1
    assert df.index.is_unique
