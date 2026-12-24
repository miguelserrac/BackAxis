"""Records real provider responses together with what the Python data layer makes of them.

Unlike `export_fixtures.py` this one needs the network, and its output depends on the day it runs:
the recorded responses are the input of the Rust tests, which never touch the network.

    python tests/reference/record_providers.py

Binance and Bybit block some regions. Binance is recorded from its public market data mirror
(`data-api.binance.vision`, same format) and Bybit is built by hand from its documentation out of
the Binance candles; the fixture says so in `origin`.
"""

from __future__ import annotations

import gzip
import json
import sys
import time
from datetime import datetime, timedelta, timezone
from pathlib import Path
from urllib.parse import parse_qsl, urlsplit

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "backend"))

import ccxt  # noqa: E402
import requests  # noqa: E402

from backaxis.data import providers  # noqa: E402
from backaxis.data.providers import DataError  # noqa: E402
from backaxis.data.retry import NETWORK  # noqa: E402

OUT = ROOT / "tests" / "fixtures" / "providers"
UTC = timezone.utc
NOW = datetime.now(UTC).replace(microsecond=0)
MIRROR, BINANCE = "data-api.binance.vision", "api.binance.com"


def day(s: str) -> datetime:
    return datetime.fromisoformat(s).replace(tzinfo=UTC)


def frame(df) -> dict:
    from backaxis.data.cache import to_unix

    return {
        "t": to_unix(df.index).tolist(),
        **{k: df[c].tolist() for k, c in zip("ohlcv", ("open", "high", "low", "close", "volume"))},
        "repairs": (df.attrs or {}).get("repairs"),
    }


def outcome(fn) -> dict:
    NETWORK.mark_online()
    try:
        df, source = fn()
    except DataError as exc:
        return {"error": str(exc), "offline": exc.offline}
    return {"ok": frame(df), "source": source}


def entry(method: str, url: str, params, status: int, body: str) -> dict:
    u = urlsplit(url)
    query = dict(parse_qsl(u.query))
    query.update({k: str(v) for k, v in (params or {}).items()})
    return {"url": f"{u.scheme}://{u.netloc}{u.path}".replace(MIRROR, BINANCE), "query": query, "status": status, "body": body}


# ------------------------------------------------------------------ Yahoo
def yahoo_cases():
    d = lambda n: NOW - timedelta(days=n)  # noqa: E731
    yield "aapl_split_and_dividends", ("AAPL", "1d", day("2020-06-01"), day("2020-12-31"), "total_return")
    yield "aapl_price_return", ("AAPL", "1d", day("2020-06-01"), day("2020-12-31"), "price_return")
    yield "aapl_weekly", ("AAPL", "1wk", day("2019-01-01"), day("2021-12-31"), "total_return")
    yield "aapl_weekly_live", ("AAPL", "1wk", d(200), NOW, "total_return")
    yield "aapl_weekly_live_price", ("AAPL", "1wk", d(200), NOW, "price_return")
    yield "spy_daily_live", ("SPY", "1d", d(60), NOW, "total_return")
    yield "spy_1h", ("SPY", "1h", d(40), NOW, "total_return")
    yield "spy_4h", ("SPY", "4h", d(90), NOW, "total_return")
    yield "spy_15m", ("SPY", "15m", d(300), NOW, "total_return")
    yield "spy_1h_too_old", ("SPY", "1h", day("2015-01-01"), day("2015-06-01"), "total_return")
    yield "itx_madrid", ("ITX.MC", "1d", day("2021-01-01"), day("2022-12-31"), "total_return")
    yield "itx_madrid_1h", ("ITX.MC", "1h", d(60), NOW, "total_return")
    yield "eurusd", ("EURUSD=X", "1d", day("2019-01-01"), day("2020-12-31"), "total_return")
    yield "eurusd_1h", ("EURUSD=X", "1h", d(30), NOW, "total_return")
    yield "gold_future", ("GC=F", "1d", day("2022-01-01"), day("2022-12-31"), "total_return")
    yield "gspc", ("^GSPC", "1d", day("1987-01-01"), day("1987-12-31"), "total_return")
    yield "btc_usd", ("BTC-USD", "1d", d(120), NOW, "total_return")
    yield "btc_usd_4h", ("BTC-USD", "4h", d(30), NOW, "total_return")
    yield "petrobras_dst", ("PETR4.SA", "1d", day("2018-09-01"), day("2019-04-30"), "total_return")
    yield "mutual_fund", ("VWELX", "1d", day("2022-01-01"), day("2022-12-31"), "total_return")
    yield "nikkei", ("7203.T", "1d", day("2021-01-01"), day("2021-12-31"), "total_return")
    yield "india_1h", ("RELIANCE.NS", "1h", d(40), NOW, "total_return")
    yield "unknown", ("NOPE-NOT-A-TICKER", "1d", day("2022-01-01"), day("2022-12-31"), "total_return")
    yield "before_listing", ("ABNB", "1d", day("2015-01-01"), day("2015-12-31"), "total_return")


def record_yahoo() -> list[dict]:
    from yfinance.data import YfData

    log: list[dict] = []
    original = YfData._make_request

    def spy(self, url, request_method, *, timeout, params=None, **kw):
        r = original(self, url, request_method, timeout=timeout, params=params, **kw)
        log.append(entry("GET", url, params, r.status_code, r.text))
        return r

    YfData._make_request = spy
    out = []
    for name, (symbol, tf, start, end, adj) in yahoo_cases():
        log.clear()
        YfData().cache_get.cache_clear() if hasattr(YfData().cache_get, "cache_clear") else None
        YfData.cache_get.cache_clear()
        res = outcome(lambda: (providers.fetch_yfinance(symbol, tf, start, end, adjustment=adj, sleep=lambda _s: None), "yfinance"))
        out.append({"name": name, "symbol": symbol, "timeframe": tf, "start": int(start.timestamp()),
                    "end": int(end.timestamp()), "adjustment": adj, "now": int(NOW.timestamp()),
                    "http": [dict(e) for e in log], "result": res})
        print(name, len(log), res.get("error") or len(res["ok"]["t"]), res.get("ok", {}).get("repairs"))
    for q in ("inditex", "bitcoin", "zzzzqqqq"):
        log.clear()
        hits = providers.search_online(q)
        out.append({"name": f"search_{q}", "query": q, "http": [dict(e) for e in log], "result": hits})
        print("search", q, len(hits))
    YfData._make_request = original
    return out


# ------------------------------------------------------------------- ccxt
KLINES = ("klines", "OHLC", "/candles", "history-candles", "/kline", "/ohlc/")


def crypto_cases():
    d = lambda n: NOW - timedelta(days=n)  # noqa: E731
    for ex in ("binance", "kraken", "coinbase", "okx", "kucoin", "bitstamp"):
        quote = "USD" if ex in ("kraken", "coinbase", "bitstamp") else "USDT"
        sym = f"BTC/{quote}"
        yield f"{ex}_1d", (ex, sym, "1d", day("2021-01-01"), day("2024-06-30"))
        yield f"{ex}_1h", (ex, sym, "1h", d(60), NOW)
        yield f"{ex}_15m", (ex, sym, "15m", d(5), NOW)
        yield f"{ex}_4h", (ex, sym, "4h", d(100), NOW)
        yield f"{ex}_1wk", (ex, sym, "1wk", day("2022-01-01"), NOW)
        yield f"{ex}_unknown", (ex, "NOPENOPE/USDT", "1d", day("2023-01-01"), day("2023-03-01"))
        yield f"{ex}_before_listing", (ex, f"SOL/{quote}", "1d", day("2016-01-01"), day("2021-12-31"))
    yield "kraken_doge", ("kraken", "DOGE/USD", "1d", d(90), NOW)
    yield "kraken_eth_usdt", ("kraken", "ETH/USDT", "1d", d(90), NOW)
    yield "okx_swap", ("okx", "BTC/USDT:USDT", "1d", d(200), NOW)


class Recorder:
    """Exchange factory: ccxt itself, with its session spied on."""

    def __init__(self) -> None:
        self.log: list[dict] = []
        self.cache: dict[str, object] = {}

    def __call__(self, name: str):
        if name not in self.cache:
            # ccxt ignores proxy settings unless told otherwise.
            ex = getattr(ccxt, name)({"enableRateLimit": True, "timeout": 20_000, "requests_trust_env": True})
            if name == "binance":
                ex.options["fetchMarkets"] = {"types": ["spot"]}
                ex.options["fetchCurrencies"] = False
                ex.urls["api"] = {k: v.replace(BINANCE, MIRROR) if isinstance(v, str) else v for k, v in ex.urls["api"].items()}
            request = ex.session.request

            def spy(method, url, **kw):
                r = request(method, url, **kw)
                if any(k in url for k in KLINES):
                    self.log.append(entry(method, url, None, r.status_code, r.text))
                return r

            ex.session.request = spy
            self.cache[name] = ex
        return self.cache[name]


class BybitByHand:
    """ccxt's bybit client answered with candles in the documented format of Bybit's v5 API."""

    def __init__(self, recorder: "Recorder", source: list[list]) -> None:
        self.recorder, self.source = recorder, source

    def __call__(self, name: str):
        ex = ccxt.bybit({"enableRateLimit": False})
        market = {"id": "BTCUSDT", "symbol": "BTC/USDT", "base": "BTC", "quote": "USDT", "baseId": "BTC", "quoteId": "USDT",
                  "type": "spot", "spot": True, "contract": False, "linear": False, "inverse": False, "active": True}
        ex.set_markets([market])

        def request(method, url, **kw):
            q = dict(parse_qsl(urlsplit(url).query))
            if q["symbol"] != "BTCUSDT":
                body = {"retCode": 10001, "retMsg": "Not supported symbols", "result": {}, "retExtInfo": {}, "time": 0}
            else:
                rows = [r for r in self.source if int(r[0]) >= int(q["start"])][: int(q["limit"])]
                rows = [[str(r[0]), *r[1:6], r[7]] for r in reversed(rows)]
                body = {"retCode": 0, "retMsg": "OK", "result": {"category": "spot", "symbol": "BTCUSDT", "list": rows},
                        "retExtInfo": {}, "time": 0}
            r = requests.Response()
            r.status_code, r.reason, r._content, r.encoding = 200, "OK", json.dumps(body).encode(), "utf-8"
            r.headers["Content-Type"] = "application/json"
            self.recorder.log.append(entry(method, url, None, 200, r.text))
            return r

        ex.session.request = request
        return ex


def record_crypto() -> list[dict]:
    rec = Recorder()
    out = []

    def run(name, ex, symbol, tf, start, end, factory, origin):
        rec.log.clear()
        res = outcome(lambda: providers.fetch_ccxt(symbol, tf, start, end, exchange=ex, exchange_factory=factory, fallbacks=[],
                                                   sleep=lambda _s: None))
        if name.endswith("_unknown"):
            # ccxt rejects the symbol from its market list; the Rust client learns it from the answer
            # of the exchange, so that answer is recorded too.
            client = factory(ex)
            known = next(m for m in client.markets.values() if m["spot"] and m["symbol"] in ("BTC/USDT", "BTC/USD"))
            fake = {"binance": "NOPENOPEUSDT", "kraken": "NOPENOPEUSDT", "bitstamp": "nopenopeusdt"}.get(ex, "NOPENOPE-USDT")
            client.markets[symbol] = {**known, "symbol": symbol, "id": fake}
            outcome(lambda: providers.fetch_ccxt(symbol, tf, start, end, exchange=ex, exchange_factory=factory, fallbacks=[],
                                                 sleep=lambda _s: None))
            del client.markets[symbol]
            del rec.log[1:]
        out.append({"name": name, "exchange": ex, "origin": origin, "symbol": symbol, "timeframe": tf,
                    "start": int(start.timestamp()), "end": int(end.timestamp()), "now": int(NOW.timestamp()),
                    "http": [dict(e) for e in rec.log], "result": res})
        print(name, len(rec.log), (res.get("error") or len(res["ok"]["t"])), res.get("ok", {}).get("repairs"))

    for name, (ex, symbol, tf, start, end) in crypto_cases():
        run(name, ex, symbol, tf, start, end, rec, "mirror" if ex == "binance" else "real")
    daily = [row for e in next(c for c in out if c["name"] == "binance_1d")["http"] for row in json.loads(e["body"])]
    run("bybit_1d", "bybit", "BTC/USDT", "1d", day("2021-01-01"), day("2024-06-30"), BybitByHand(rec, daily), "by hand")
    return out


def main() -> None:
    OUT.mkdir(parents=True, exist_ok=True)
    only = sys.argv[1:] or ["yahoo", "crypto"]
    for name, fn in (("yahoo", record_yahoo), ("crypto", record_crypto)):
        if name in only:
            t0 = time.time()
            text = json.dumps(fn(), separators=(",", ":"), ensure_ascii=False)
            (OUT / f"{name}.json.gz").write_bytes(gzip.compress(text.encode(), 9, mtime=0))
            print(name, f"{time.time() - t0:.0f} s", (OUT / f"{name}.json.gz").stat().st_size)


if __name__ == "__main__":
    main()
