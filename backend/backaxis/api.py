"""Local HTTP API consumed by the BackAxis desktop UI."""

from __future__ import annotations

import contextlib
import contextvars
import json
import logging
import platform
import sys
import time
from concurrent.futures import FIRST_COMPLETED, ThreadPoolExecutor, wait
from functools import lru_cache
from pathlib import Path

from fastapi import FastAPI, HTTPException, Query, Request
from fastapi.middleware.cors import CORSMiddleware
from fastapi.middleware.gzip import GZipMiddleware
from fastapi.responses import JSONResponse, Response, StreamingResponse
from pydantic import ValidationError
from starlette.routing import Route

from . import __version__, chart_indicators, diagnostics, jobs, paper, registry, repro, sample, user_strategies, webhooks
from .assets import classify, profile
from .backtest import run_backtest, run_compare
from .builder import BuilderSpec, catalog, compile_spec
from .data import DataError, MarketData, Store
from .data.cache import split_key
from .data.providers import POPULAR_SYMBOLS, TIMEFRAMES, search_online
from .data.quality import EXTREME_SIGMA, inspect_series
from .data.retry import NETWORK
from .i18n import set_language, tr
from .logbook import RunLog
from .mcp_settings import SETTINGS_FILE, McpSettingsStore, McpSettingsUpdate
from .notify import EventHub
from .optimizer import run_optimization
from .portfolio import run_portfolio
from .scanner import run_scan
from .schemas import (
    BacktestRequest,
    CompareRequest,
    CsvImportRequest,
    CustomStrategyRequest,
    IndicatorsRequest,
    MonteCarloRequest,
    NotifyRequest,
    OptimizeRequest,
    PaperTradeRequest,
    ScanRequest,
    WebhookTestRequest,
    PortfolioRequest,
    RestoreRequest,
    SaveBacktestRequest,
    SeriesRef,
    SnapshotUpdate,
    WalkForwardRequest,
    WatchlistRequest,
)
from .runs import RUN_CACHE_SIZE, RunStore  # noqa: F401  (RUN_CACHE_SIZE re-exported)
from .validation import monte_carlo, walk_forward

logger = logging.getLogger("backaxis")

def json_safe(text: str) -> dict:
    return json.loads(text)


ALLOWED_ORIGINS_REGEX = (
    r"^(tauri://localhost|https?://tauri\.localhost|https?://(localhost|127\.0\.0\.1)(:\d+)?)$"
)


JobId = Query(None, max_length=64, pattern=r"^[A-Za-z0-9_-]+$")


def create_app(store: Store | None = None, market_data: MarketData | None = None,
               mcp_settings_path: str | Path | None = None, port: int | None = None,
               log_dir: str | Path | None = None) -> FastAPI:
    """Builds the local API. ``port`` is the port the engine listens on (shown in the MCP settings).
    ``log_dir`` is the shell's log directory (host and sidecar logs for the diagnostics bundle)."""
    state: dict = {}
    job_manager = jobs.JobManager()

    def get_store() -> Store:
        if "store" not in state:
            state["store"] = store or Store()
        return state["store"]

    def get_md() -> MarketData:
        if "md" not in state:
            state["md"] = market_data or MarketData(get_store())
        return state["md"]

    # Webhook URLs and tokens are redacted from every log line from the start.
    try:
        webhooks.register_secrets(get_store().get_settings())
    except Exception as exc:  # noqa: BLE001 - never block start-up
        logger.warning("Could not register webhook secrets: %s", type(exc).__name__)

    # MCP settings live next to the cache database (the desktop shell reads the port from there).
    settings_path = Path(mcp_settings_path) if mcp_settings_path else Path(get_store().path).parent / SETTINGS_FILE
    mcp_settings = McpSettingsStore(settings_path)
    hub = EventHub()
    runs = RunStore()
    mcp_state: dict = {"error": None}

    try:
        from .mcp_server import McpHttpGate, build_server, http_session_manager
        from .mcp_service import McpService

        service = McpService(get_md, get_store, runs, hub, live_sync=lambda: mcp_settings.get().live_sync)
        mcp_server = build_server(service)
        gate = McpHttpGate(mcp_settings)
    except Exception as exc:  # the UI keeps working without the MCP SDK; Settings shows the reason
        logger.warning("MCP server unavailable: %s", exc)
        service = mcp_server = gate = None
        mcp_state["error"] = f"{type(exc).__name__}: {exc}"

    @contextlib.asynccontextmanager
    async def lifespan(_app: FastAPI):
        if gate is None:
            yield
            return
        # A session manager runs once; each server start (or test client) gets a fresh one.
        session_manager = http_session_manager(mcp_server)
        async with session_manager.run():
            gate.attach(session_manager)
            try:
                yield
            finally:
                gate.attach(None)

    app = FastAPI(title="BackAxis Engine", version=__version__, docs_url="/docs", redoc_url=None, lifespan=lifespan)
    app.state.mcp_service = service
    app.state.mcp_settings = mcp_settings
    app.state.events = hub
    app.state.runs = runs
    app.state.jobs = job_manager
    app.add_middleware(
        CORSMiddleware,
        allow_origin_regex=ALLOWED_ORIGINS_REGEX,
        allow_methods=["*"],
        allow_headers=["*"],
    )
    app.add_middleware(GZipMiddleware, minimum_size=2048)

    started = time.time()

    @app.middleware("http")
    async def _language(request, call_next):
        set_language(request.headers.get("accept-language"))
        return await call_next(request)

    @app.exception_handler(DataError)
    async def _data_error(_, exc: DataError):
        return JSONResponse(status_code=422, content={"detail": str(exc), "offline": bool(getattr(exc, "offline", False))})

    @app.exception_handler(webhooks.WebhookError)
    async def _webhook_error(_, exc: webhooks.WebhookError):
        return JSONResponse(status_code=422, content={"detail": str(exc)})

    @app.exception_handler(jobs.JobCancelled)
    async def _cancelled(_, exc: jobs.JobCancelled):
        return JSONResponse(status_code=409, content={"detail": tr("Operation cancelled"), "cancelled": True, "job_id": str(exc)})

    @app.exception_handler(ValueError)
    async def _value_error(_, exc: ValueError):
        if isinstance(exc, ValidationError):
            return JSONResponse(status_code=422, content={"detail": exc.errors(include_url=False, include_context=False)})
        return JSONResponse(status_code=400, content={"detail": str(exc)})

    # ------------------------------------------------------------------ meta
    @app.get("/api/ping")
    async def ping() -> dict:
        """Liveness probe of the desktop watchdog: answered on the event loop, no I/O, no worker thread."""
        return {"ok": True}

    @app.get("/api/health")
    def health() -> dict:
        s = get_store()
        return {
            "status": "ok",
            "version": __version__,
            "uptime_s": round(time.time() - started, 1),
            "python": platform.python_version(),
            "db_path": str(s.path),
            "schema_version": s.schema_version(),
            "offline": NETWORK.is_offline(),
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
        cached = {split_key(r["symbol"])[0] for r in get_store().list_series()}
        results: list[dict] = []
        seen: set[str] = set()

        def push(item: dict) -> None:
            if item["symbol"] not in seen:
                seen.add(item["symbol"])
                results.append(item | {"cached": item["symbol"] in cached})

        for sym in sorted(cached):
            if not ql or ql in sym.lower():
                push({"symbol": sym, "name": "Cached series", "type": "Cached"})
        for item in sample.catalog() + POPULAR_SYMBOLS:
            if not ql or ql in item["symbol"].lower() or ql in item["name"].lower():
                push(item)
        if online and len(ql) >= 2 and len(results) < 8:
            for t in _online(ql):
                push(dict(t))
        return results[:30]

    # ------------------------------------------------------------- backtests
    @app.post("/api/backtest")
    def backtest(req: BacktestRequest) -> dict:
        result = run_backtest(get_md(), req, get_store())
        runs.add(result, source="ui")
        return result

    @app.get("/api/runs/{ref}")
    def get_run(ref: str) -> dict:
        result = runs.get(ref)
        if result is None:
            raise HTTPException(status_code=404, detail=tr("Run not found"))
        return result

    @app.post("/api/compare")
    def compare(req: CompareRequest) -> dict:
        return run_compare(get_md(), req, get_store())

    @app.post("/api/optimize")
    def optimize(req: OptimizeRequest, job_id: str | None = JobId) -> dict:
        with job_manager.run("optimize", job_id):
            return run_optimization(get_md(), req, store=get_store())

    @app.post("/api/walkforward")
    def walkforward(req: WalkForwardRequest, job_id: str | None = JobId) -> dict:
        with job_manager.run("walkforward", job_id):
            return walk_forward(get_md(), req, get_store())

    @app.post("/api/montecarlo")
    def montecarlo(req: MonteCarloRequest, job_id: str | None = JobId) -> dict:
        with job_manager.run("montecarlo", job_id):
            return monte_carlo(get_md(), req, get_store())

    # ---------------------------------------------------------------- scanner
    @app.post("/api/scanner")
    def scanner(req: ScanRequest, job_id: str | None = JobId) -> dict:
        symbols = list(req.symbols)
        if req.watchlist_id is not None:
            wl = next((w for w in get_store().list_watchlists() if w["id"] == req.watchlist_id), None)
            if wl is None:
                raise HTTPException(404, tr("Watchlist not found"))
            symbols = list(dict.fromkeys(symbols + wl["symbols"]))
        with job_manager.run("scanner", job_id):
            return run_scan(get_md(), req, get_store(), symbols=symbols)

    # ---------------------------------------------------------- paper trading
    @app.get("/api/paper")
    def paper_list() -> dict:
        return paper.journal(get_store())

    @app.post("/api/paper")
    def paper_create(req: PaperTradeRequest) -> dict:
        return {"id": get_store().save_paper_trade(req.model_dump())}

    @app.put("/api/paper/{tid}")
    def paper_update(tid: int, req: PaperTradeRequest) -> dict:
        if get_store().get_paper_trade(tid) is None:
            raise HTTPException(404, tr("Paper trade not found"))
        return {"id": get_store().save_paper_trade(req.model_dump(), tid)}

    @app.delete("/api/paper/{tid}")
    def paper_delete(tid: int) -> dict:
        if not get_store().delete_paper_trade(tid):
            raise HTTPException(404, tr("Paper trade not found"))
        return {"ok": True}

    @app.get("/api/paper/export.csv")
    def paper_export() -> Response:
        rows = paper.journal(get_store())["trades"]
        return Response(content=paper.to_csv(rows), media_type="text/csv; charset=utf-8",
                        headers={"Content-Disposition": 'attachment; filename="backaxis_paper_trades.csv"'})

    # ---------------------------------------------------------- notifications
    @app.post("/api/notify")
    def notify(req: NotifyRequest) -> dict:
        """Forwards a UI event to the configured webhooks (background thread, never blocks)."""
        return {"queued": webhooks.dispatch(get_store().get_settings(), req.event, req.title, req.body)}

    @app.post("/api/notify/test")
    def notify_test(req: WebhookTestRequest) -> dict:
        settings = get_store().get_settings()
        webhooks.register_secrets(settings)
        results = webhooks.deliver(settings, "BackAxis", tr("Test notification from BackAxis"), only=req.channel)
        return {"results": results, "configured": webhooks.channels(settings)}

    # ------------------------------------------------------------------- jobs
    @app.get("/api/jobs")
    def list_jobs() -> list[dict]:
        return job_manager.list()

    @app.get("/api/jobs/{job_id}")
    def get_job(job_id: str) -> dict:
        job = job_manager.get(job_id)
        if job is None or job.status == "pending":
            raise HTTPException(404, tr("Job not found"))
        return job.to_dict()

    @app.post("/api/jobs/{job_id}/cancel")
    def cancel_job(job_id: str) -> dict:
        if len(job_id) > 64:
            raise HTTPException(400, tr("Job not found"))
        return job_manager.cancel(job_id).to_dict()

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
        bt_id = get_store().save_backtest(req.name, req.request.model_dump(), req.summary, req.tags, req.notes, req.curve,
                                          req.repro)
        return {"id": bt_id}

    @app.get("/api/backtests/data-check")
    def backtests_data_check() -> dict:
        """For each snapshot with a data fingerprint: does the cached history still match it? (no download)"""
        out: dict[str, dict] = {}
        for bt in get_store().list_backtests():
            fp = (bt.get("repro") or {}).get("data")
            if fp:
                out[str(bt["id"])] = repro.check(get_md(), fp)
        return out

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
        return {"series": s.list_series(), "db_size_bytes": s.file_size(), "db_path": str(s.path),
                "schema_version": s.schema_version(), "offline": NETWORK.is_offline()}

    @app.post("/api/cache/refresh")
    def cache_refresh(ref: SeriesRef) -> dict:
        log = RunLog()
        df = get_md().refresh_series(ref.symbol, ref.timeframe, log=log)
        return {"rows": len(df), "log": log.entries, "offline": bool(log.flags.get("offline"))}

    @app.get("/api/cache/quality")
    def cache_quality(symbol: str = Query(..., min_length=1, max_length=80), timeframe: str = Query("1d"),
                      extreme_sigma: float = Query(EXTREME_SIGMA, gt=1, le=100)) -> dict:
        """Integrity report of a cached series (``symbol`` is the cache key, e.g. ``AAPL#PR``)."""
        if timeframe not in TIMEFRAMES:
            raise HTTPException(422, tr("Unsupported timeframe '{timeframe}'. Use one of {options}", timeframe=timeframe, options=", ".join(TIMEFRAMES)))
        df = get_md().load_cached(symbol, timeframe)
        display, adj = split_key(symbol)
        report = inspect_series(df, timeframe, classify(display), extreme_sigma=extreme_sigma)
        return report | {"symbol": display, "key": symbol, "adjustment": adj, "timezone": profile(display).timezone}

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
    def refresh_watchlist(wid: int, timeframe: str = "1d", start: str | None = None, job_id: str | None = JobId) -> dict:
        wl = next((w for w in get_store().list_watchlists() if w["id"] == wid), None)
        if wl is None:
            raise HTTPException(404, tr("Watchlist not found"))
        with job_manager.run("watchlist", job_id) as job:
            job.set_total(len(wl["symbols"]))
            log = RunLog()
            ctx = contextvars.copy_context()

            def one(sym: str) -> dict:
                if job.cancelled:
                    return {"symbol": sym, "ok": False, "cancelled": True}
                try:
                    df = get_md().get_candles(sym, timeframe, start, None, log=log)
                    return {"symbol": sym, "ok": True, "rows": len(df), "last": float(df["close"].iloc[-1])}
                except Exception as exc:
                    return {"symbol": sym, "ok": False, "error": str(exc)}
                finally:
                    job.advance(1, sym)

            pool = ThreadPoolExecutor(max_workers=6)
            try:
                futures = [pool.submit(lambda s=s: ctx.copy().run(one, s)) for s in wl["symbols"]]
                pending = set(futures)
                while pending:
                    jobs.checkpoint()
                    _, pending = wait(pending, timeout=0.2, return_when=FIRST_COMPLETED)
                results = [f.result() for f in futures]
            finally:
                pool.shutdown(wait=False, cancel_futures=True)
            jobs.checkpoint()
        return {"results": results, "log": log.entries, "offline": bool(log.flags.get("offline"))}

    # -------------------------------------------------------------- settings
    @app.get("/api/settings")
    def get_settings() -> dict:
        return get_store().get_settings()

    @app.put("/api/settings")
    def put_settings(values: dict) -> dict:
        if values.get("webhook_discord_url"):
            webhooks.validate_discord_url(str(values["webhook_discord_url"]))
        updated = get_store().update_settings(values)
        webhooks.register_secrets(updated)
        return updated

    @app.post("/api/settings/reset")
    def reset_settings() -> dict:
        return get_store().reset_settings()

    # ------------------------------------------------------------ MCP server
    def mcp_status(request: Request) -> dict:
        cfg = mcp_settings.get()
        listen_port = port or request.url.port or cfg.port
        url = f"http://127.0.0.1:{listen_port}/mcp"
        if getattr(sys, "frozen", False):
            command, args, env = sys.executable, ["--mcp"], {}
        else:
            backend_dir = str(Path(__file__).resolve().parent.parent)
            command, args, env = sys.executable, ["-m", "backaxis", "--mcp"], {"PYTHONPATH": backend_dir}
        args += ["--data-dir", str(Path(get_store().path).parent)]
        activity = dict(service.activity) if service is not None else {}
        return {
            "available": gate is not None,
            "error": mcp_state["error"],
            "enabled": cfg.enabled,
            "running": cfg.enabled and gate is not None and gate.ready,
            "port": listen_port,
            "configured_port": cfg.port,
            "port_matches": listen_port == cfg.port,
            "url": url,
            "require_token": cfg.require_token,
            "token": cfg.token if cfg.require_token else None,
            "live_sync": cfg.live_sync,
            "sync_target": cfg.sync_target,
            "ui_listeners": hub.subscribers,
            "activity": activity,
            "stdio": {"command": command, "args": args, "env": env},
            "settings_path": str(mcp_settings.path),
        }

    @app.get("/api/mcp/status")
    def get_mcp_status(request: Request) -> dict:
        return mcp_status(request)

    @app.put("/api/mcp/settings")
    def put_mcp_settings(patch: McpSettingsUpdate, request: Request) -> dict:
        mcp_settings.update(patch)
        status = mcp_status(request)
        hub.publish("mcp_settings", {k: status[k] for k in ("enabled", "live_sync", "sync_target", "require_token")})
        return status

    @app.post("/api/mcp/token")
    def regenerate_mcp_token(request: Request) -> dict:
        mcp_settings.regenerate_token()
        hub.publish("mcp_settings", {"token_changed": True})
        return mcp_status(request)

    @app.get("/api/events")
    async def events() -> StreamingResponse:
        return StreamingResponse(
            hub.stream(),
            media_type="text/event-stream",
            headers={"Cache-Control": "no-cache", "X-Accel-Buffering": "no"},
        )

    if gate is not None:
        app.router.routes.append(Route("/mcp", endpoint=gate, methods=["GET", "POST", "DELETE"]))

    # ----------------------------------------------------------- diagnostics
    shell_logs = [Path(log_dir)] if log_dir else []

    @app.get("/api/diagnostics/environment")
    def diagnostics_environment() -> dict:
        env = diagnostics.environment(get_store())
        env["log_dir"] = str(diagnostics.log_dir())
        return json_safe(diagnostics.sanitize(json.dumps(env, default=str)))

    @app.get("/api/diagnostics/bundle")
    def diagnostics_bundle() -> Response:
        data = diagnostics.build_bundle(get_store(), shell_logs, {"offline": NETWORK.is_offline()})
        name = f"backaxis-diagnostics-{time.strftime('%Y%m%d-%H%M%S')}.zip"
        return Response(content=data, media_type="application/zip",
                        headers={"Content-Disposition": f'attachment; filename="{name}"', "Cache-Control": "no-store"})

    # ---------------------------------------------------------------- backup
    @app.get("/api/backup")
    def backup() -> dict:
        return get_store().export_backup()

    @app.post("/api/restore")
    def restore(req: RestoreRequest) -> dict:
        return get_store().import_backup(req.data, req.replace)

    return app
