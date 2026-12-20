"""Local HTTP API consumed by the BackAxis desktop UI."""

from __future__ import annotations

import platform
import time
from functools import lru_cache

from fastapi import FastAPI, HTTPException, Query
from fastapi.middleware.cors import CORSMiddleware
from fastapi.middleware.gzip import GZipMiddleware
from fastapi.responses import JSONResponse

from . import __version__
from .backtest import run_backtest, run_compare
from .data import DataError, MarketData, Store
from .i18n import set_language, tr
from .data.providers import POPULAR_SYMBOLS, TIMEFRAMES, search_online
from .optimizer import run_optimization
from .schemas import (
    BacktestRequest,
    CompareRequest,
    CsvImportRequest,
    OptimizeRequest,
    SaveBacktestRequest,
    SeriesRef,
)
from .strategies import STRATEGIES

ALLOWED_ORIGINS_REGEX = (
    r"^(tauri://localhost|https?://tauri\.localhost|https?://(localhost|127\.0\.0\.1)(:\d+)?)$"
)


def create_app(store: Store | None = None, market_data: MarketData | None = None) -> FastAPI:
    app = FastAPI(title="BackAxis Engine", version=__version__, docs_url="/docs", redoc_url=None)
    app.add_middleware(
        CORSMiddleware,
        allow_origin_regex=ALLOWED_ORIGINS_REGEX,
        allow_methods=["*"],
        allow_headers=["*"],
    )
    app.add_middleware(GZipMiddleware, minimum_size=2048)

    state: dict = {}

    def get_store() -> Store:
        if "store" not in state:
            state["store"] = store or Store()
        return state["store"]

    def get_md() -> MarketData:
        if "md" not in state:
            state["md"] = market_data or MarketData(get_store())
        return state["md"]

    started = time.time()

    @app.middleware("http")
    async def _language(request, call_next):
        set_language(request.headers.get("accept-language"))
        return await call_next(request)

    @app.exception_handler(DataError)
    async def _data_error(_, exc: DataError):
        return JSONResponse(status_code=422, content={"detail": str(exc)})

    @app.exception_handler(ValueError)
    async def _value_error(_, exc: ValueError):
        return JSONResponse(status_code=400, content={"detail": str(exc)})

    # ------------------------------------------------------------------ meta
    @app.get("/api/health")
    def health() -> dict:
        s = get_store()
        return {
            "status": "ok",
            "version": __version__,
            "uptime_s": round(time.time() - started, 1),
            "python": platform.python_version(),
            "db_path": str(s.path),
        }

    @app.get("/api/strategies")
    def strategies() -> list[dict]:
        return [s.describe() for s in STRATEGIES.values()]

    @app.get("/api/timeframes")
    def timeframes() -> list[str]:
        return list(TIMEFRAMES)

    @lru_cache(maxsize=256)
    def _online(q: str) -> tuple:
        return tuple(tuple(sorted(d.items())) for d in search_online(q))

    @app.get("/api/symbols/search")
    def search(q: str = Query("", max_length=40), online: bool = True) -> list[dict]:
        ql = q.strip().lower()
        cached = {r["symbol"] for r in get_store().list_series()}
        results: list[dict] = []
        seen: set[str] = set()

        def push(item: dict) -> None:
            if item["symbol"] not in seen:
                seen.add(item["symbol"])
                results.append(item | {"cached": item["symbol"] in cached})

        for sym in sorted(cached):
            if not ql or ql in sym.lower():
                push({"symbol": sym, "name": "Cached series", "type": "Cached"})
        for item in POPULAR_SYMBOLS:
            if not ql or ql in item["symbol"].lower() or ql in item["name"].lower():
                push(item)
        if online and len(ql) >= 2 and len(results) < 8:
            for t in _online(ql):
                push(dict(t))
        return results[:30]

    # ------------------------------------------------------------- backtests
    @app.post("/api/backtest")
    def backtest(req: BacktestRequest) -> dict:
        return run_backtest(get_md(), req)

    @app.post("/api/compare")
    def compare(req: CompareRequest) -> dict:
        return run_compare(get_md(), req)

    @app.post("/api/optimize")
    def optimize(req: OptimizeRequest) -> dict:
        return run_optimization(get_md(), req)

    @app.get("/api/backtests")
    def list_backtests() -> list[dict]:
        return get_store().list_backtests()

    @app.post("/api/backtests")
    def save_backtest(req: SaveBacktestRequest) -> dict:
        bt_id = get_store().save_backtest(req.name, req.request.model_dump(), req.summary)
        return {"id": bt_id}

    @app.get("/api/backtests/{bt_id}")
    def get_backtest(bt_id: int) -> dict:
        bt = get_store().get_backtest(bt_id)
        if not bt:
            raise HTTPException(404, tr("Backtest not found"))
        return bt

    @app.delete("/api/backtests/{bt_id}")
    def delete_backtest(bt_id: int) -> dict:
        if not get_store().delete_backtest(bt_id):
            raise HTTPException(404, tr("Backtest not found"))
        return {"ok": True}

    # ----------------------------------------------------------------- cache
    @app.get("/api/cache")
    def cache_list() -> dict:
        s = get_store()
        return {"series": s.list_series(), "db_size_bytes": s.file_size(), "db_path": str(s.path)}

    @app.post("/api/cache/refresh")
    def cache_refresh(ref: SeriesRef) -> dict:
        from .logbook import RunLog

        log = RunLog()
        df = get_md().refresh_series(ref.symbol, ref.timeframe, log=log)
        return {"rows": len(df), "log": log.entries}

    @app.delete("/api/cache/series")
    def cache_delete(symbol: str, timeframe: str | None = None) -> dict:
        n = get_store().delete_series(symbol, timeframe)
        return {"deleted_rows": n}

    @app.delete("/api/cache")
    def cache_clear() -> dict:
        get_store().clear_cache()
        return {"ok": True}

    @app.post("/api/import/csv")
    def import_csv(req: CsvImportRequest) -> dict:
        return get_md().import_csv(req.name, req.content, req.timeframe)

    # -------------------------------------------------------------- settings
    @app.get("/api/settings")
    def get_settings() -> dict:
        return get_store().get_settings()

    @app.put("/api/settings")
    def put_settings(values: dict) -> dict:
        return get_store().update_settings(values)

    @app.post("/api/settings/reset")
    def reset_settings() -> dict:
        return get_store().reset_settings()

    return app
