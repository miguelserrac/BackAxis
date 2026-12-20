"""Local HTTP API consumed by the BackAxis desktop UI."""

from __future__ import annotations

import contextvars
import platform
import threading
import time
import uuid
from collections import OrderedDict
from concurrent.futures import ThreadPoolExecutor
from functools import lru_cache

from fastapi import FastAPI, HTTPException, Query
from fastapi.middleware.cors import CORSMiddleware
from fastapi.middleware.gzip import GZipMiddleware
from fastapi.responses import JSONResponse
from pydantic import ValidationError

from . import __version__, chart_indicators, registry, user_strategies
from .assets import profile
from .backtest import run_backtest, run_compare
from .builder import BuilderSpec, catalog, compile_spec
from .data import DataError, MarketData, Store
from .data.providers import POPULAR_SYMBOLS, TIMEFRAMES, search_online
from .i18n import set_language, tr
from .logbook import RunLog
from .optimizer import run_optimization
from .portfolio import run_portfolio
from .schemas import (
    BacktestRequest,
    CompareRequest,
    CsvImportRequest,
    CustomStrategyRequest,
    IndicatorsRequest,
    MonteCarloRequest,
    OptimizeRequest,
    PortfolioRequest,
    RestoreRequest,
    SaveBacktestRequest,
    SeriesRef,
    SnapshotUpdate,
    WalkForwardRequest,
    WatchlistRequest,
)
from .validation import monte_carlo, walk_forward

#: Recent backtest results kept in memory so other windows (pop-out panels) can fetch
#: a run by reference instead of receiving the full payload through the shell.
RUN_CACHE_SIZE = 8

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
        if isinstance(exc, ValidationError):
            return JSONResponse(status_code=422, content={"detail": exc.errors(include_url=False, include_context=False)})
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
        return registry.list_all(get_store())

    @app.get("/api/timeframes")
    def timeframes() -> list[str]:
        return list(TIMEFRAMES)

    @app.get("/api/assets/profile")
    def asset_profile(symbol: str = Query(..., min_length=1, max_length=64)) -> dict:
        return profile(symbol).to_dict()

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
    runs: OrderedDict[str, dict] = OrderedDict()
    runs_lock = threading.Lock()

    @app.post("/api/backtest")
    def backtest(req: BacktestRequest) -> dict:
        result = run_backtest(get_md(), req, get_store())
        ref = uuid.uuid4().hex
        result["run_ref"] = ref
        with runs_lock:
            runs[ref] = result
            while len(runs) > RUN_CACHE_SIZE:
                runs.popitem(last=False)
        return result

    @app.get("/api/runs/{ref}")
    def get_run(ref: str) -> dict:
        with runs_lock:
            result = runs.get(ref)
        if result is None:
            raise HTTPException(status_code=404, detail=tr("Run not found"))
        return result

    @app.post("/api/compare")
    def compare(req: CompareRequest) -> dict:
        return run_compare(get_md(), req, get_store())

    @app.post("/api/optimize")
    def optimize(req: OptimizeRequest) -> dict:
        return run_optimization(get_md(), req, store=get_store())

    @app.post("/api/walkforward")
    def walkforward(req: WalkForwardRequest) -> dict:
        return walk_forward(get_md(), req, get_store())

    @app.post("/api/montecarlo")
    def montecarlo(req: MonteCarloRequest) -> dict:
        return monte_carlo(get_md(), req, get_store())

    @app.post("/api/portfolio")
    def portfolio(req: PortfolioRequest) -> dict:
        return run_portfolio(get_md(), req)

    @app.post("/api/indicators")
    def indicators(req: IndicatorsRequest) -> dict:
        df = get_md().get_candles(req.symbol, req.timeframe, req.start, req.end)
        return chart_indicators.compute(df, [i.model_dump() for i in req.items])

    # ----------------------------------------------------- snapshots / journal
    @app.get("/api/backtests")
    def list_backtests(with_curve: bool = False) -> list[dict]:
        return get_store().list_backtests(with_curve=with_curve)

    @app.post("/api/backtests")
    def save_backtest(req: SaveBacktestRequest) -> dict:
        bt_id = get_store().save_backtest(req.name, req.request.model_dump(), req.summary, req.tags, req.notes, req.curve)
        return {"id": bt_id}

    @app.get("/api/backtests/{bt_id}")
    def get_backtest(bt_id: int) -> dict:
        bt = get_store().get_backtest(bt_id)
        if not bt:
            raise HTTPException(404, tr("Backtest not found"))
        return bt

    @app.patch("/api/backtests/{bt_id}")
    def update_backtest(bt_id: int, req: SnapshotUpdate) -> dict:
        if not get_store().update_backtest(bt_id, req.name, req.tags, req.notes):
            raise HTTPException(404, tr("Backtest not found"))
        return {"ok": True}

    @app.delete("/api/backtests/{bt_id}")
    def delete_backtest(bt_id: int) -> dict:
        if not get_store().delete_backtest(bt_id):
            raise HTTPException(404, tr("Backtest not found"))
        return {"ok": True}

    # -------------------------------------------------- strategy builder (JSON)
    @app.get("/api/builder/catalog")
    def builder_catalog() -> dict:
        return catalog()

    @app.post("/api/builder/validate")
    def builder_validate(spec: dict) -> dict:
        model = BuilderSpec.model_validate(spec)
        compile_spec(model)
        return {"ok": True, "spec": model.model_dump()}

    @app.get("/api/custom-strategies")
    def list_custom() -> list[dict]:
        return get_store().list_custom_strategies()

    @app.post("/api/custom-strategies")
    def create_custom(req: CustomStrategyRequest) -> dict:
        spec = BuilderSpec.model_validate({**req.spec, "name": req.name}).model_dump()
        return {"id": get_store().save_custom_strategy(req.name, spec)}

    @app.put("/api/custom-strategies/{sid}")
    def update_custom(sid: int, req: CustomStrategyRequest) -> dict:
        if get_store().get_custom_strategy(sid) is None:
            raise HTTPException(404, tr("Strategy not found"))
        spec = BuilderSpec.model_validate({**req.spec, "name": req.name}).model_dump()
        return {"id": get_store().save_custom_strategy(req.name, spec, sid)}

    @app.delete("/api/custom-strategies/{sid}")
    def delete_custom(sid: int) -> dict:
        if not get_store().delete_custom_strategy(sid):
            raise HTTPException(404, tr("Strategy not found"))
        return {"ok": True}

    # ---------------------------------------------------- user python plugins
    @app.get("/api/user-strategies")
    def user_list() -> dict:
        loaded = user_strategies.all_user_strategies()
        return {
            "folder": str(user_strategies.strategies_dir()),
            "loaded": [s.describe() for s in loaded.values()],
            "errors": user_strategies.errors(),
            "template": user_strategies.TEMPLATE,
        }

    @app.post("/api/user-strategies/reload")
    def user_reload() -> dict:
        res = user_strategies.reload()
        res["template"] = user_strategies.TEMPLATE
        return res

    # ----------------------------------------------------------------- cache
    @app.get("/api/cache")
    def cache_list() -> dict:
        s = get_store()
        return {"series": s.list_series(), "db_size_bytes": s.file_size(), "db_path": str(s.path)}

    @app.post("/api/cache/refresh")
    def cache_refresh(ref: SeriesRef) -> dict:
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

    # ------------------------------------------------------------ watchlists
    @app.get("/api/watchlists")
    def watchlists() -> list[dict]:
        return get_store().list_watchlists()

    @app.post("/api/watchlists")
    def create_watchlist(req: WatchlistRequest) -> dict:
        return {"id": get_store().save_watchlist(req.name, req.symbols)}

    @app.put("/api/watchlists/{wid}")
    def update_watchlist(wid: int, req: WatchlistRequest) -> dict:
        return {"id": get_store().save_watchlist(req.name, req.symbols, wid)}

    @app.delete("/api/watchlists/{wid}")
    def delete_watchlist(wid: int) -> dict:
        if not get_store().delete_watchlist(wid):
            raise HTTPException(404, tr("Watchlist not found"))
        return {"ok": True}

    @app.post("/api/watchlists/{wid}/refresh")
    def refresh_watchlist(wid: int, timeframe: str = "1d", start: str | None = None) -> dict:
        wl = next((w for w in get_store().list_watchlists() if w["id"] == wid), None)
        if wl is None:
            raise HTTPException(404, tr("Watchlist not found"))
        log = RunLog()
        ctx = contextvars.copy_context()

        def one(sym: str) -> dict:
            try:
                df = get_md().get_candles(sym, timeframe, start, None, log=log)
                return {"symbol": sym, "ok": True, "rows": len(df), "last": float(df["close"].iloc[-1])}
            except Exception as exc:
                return {"symbol": sym, "ok": False, "error": str(exc)}

        with ThreadPoolExecutor(max_workers=6) as pool:
            results = list(pool.map(lambda s: ctx.copy().run(one, s), wl["symbols"]))
        return {"results": results, "log": log.entries}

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

    # ---------------------------------------------------------------- backup
    @app.get("/api/backup")
    def backup() -> dict:
        return get_store().export_backup()

    @app.post("/api/restore")
    def restore(req: RestoreRequest) -> dict:
        return get_store().import_backup(req.data, req.replace)

    return app
