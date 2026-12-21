"""MCP (Model Context Protocol) server of the BackAxis engine.

One set of typed tools, two transports:

* **Streamable HTTP** at ``/mcp`` inside the local FastAPI engine of the desktop
  app (loopback only, enabled from Settings, optional bearer token),
* **stdio** when the engine executable is started with ``--mcp`` (no window).

Every tool delegates to :class:`backaxis.mcp_service.McpService`, which wraps the
real engine and the SQLite cache. Nothing here can execute arbitrary code.
"""

from __future__ import annotations

import json
import logging
from typing import Annotated, Any, Literal

from mcp.server.mcpserver import MCPServer
from mcp.server.mcpserver.exceptions import ToolError
from mcp.server.streamable_http_manager import StreamableHTTPASGIApp
from mcp.server.transport_security import TransportSecuritySettings
from mcp_types import ToolAnnotations
from pydantic import Field, ValidationError

from . import __version__
from .data import DataError
from .mcp_service import GridAxisInput, McpService, StrategyChoice, ToolInputError, _validation_message
from .mcp_settings import McpSettingsStore

logger = logging.getLogger("backaxis.mcp")

LOOPBACK_HOSTS = frozenset({"127.0.0.1", "::1", "localhost"})
MCP_PATH = "/mcp"

INSTRUCTIONS = (
    "BackAxis is a local backtesting engine. Typical flow: list_strategies to see strategy ids, parameters "
    "and risk presets; get_market_data_summary to check a ticker (data is cached locally and only missing "
    "candles are downloaded); run_backtest for KPIs and validation warnings; get_trade_log with the returned "
    "run_id for individual trades; compare_strategies, optimize_parameters, run_walk_forward and "
    "run_monte_carlo to validate robustness. Percent fields use percent units (0.1 means 0.1%). Signals are "
    "computed on bar close and filled on the next bar open. Results are simulations, not investment advice."
)

READ_ONLY = ToolAnnotations(read_only_hint=True, open_world_hint=False)
#: Tools that may download market data (cache first) and use CPU.
COMPUTE = ToolAnnotations(read_only_hint=True, open_world_hint=True, idempotent_hint=True)

# Shared argument types (JSON Schema is generated from these annotations).
Symbol = Annotated[str, Field(min_length=1, max_length=70, description="Ticker: AAPL, SPY, ^GSPC, EURUSD=X, BTC/USDT, or CSV:<NAME> for imported data")]
Timeframe = Annotated[Literal["15m", "1h", "4h", "1d", "1wk"], Field(description="Bar size")]
Date = Annotated[str | None, Field(None, description="ISO date YYYY-MM-DD (start defaults to 5 years ago, end to today)")]
StrategyId = Annotated[str, Field(min_length=1, max_length=80, description="Strategy id from list_strategies (built-in, user:<file> or custom:<id>)")]
Params = Annotated[dict[str, float | int | str] | None, Field(None, description="Strategy parameter overrides; unknown keys and out-of-range values are rejected")]
Direction = Annotated[Literal["long", "short", "both"] | None, Field(None, description="Trade direction (default long)")]
Preset = Annotated[
    Literal["conservative", "balanced", "momentum", "crypto_spot", "crypto_perp", "intraday"] | None,
    Field(None, description="Professional risk profile applied before the explicit fields"),
]
Pct = Annotated[float | None, Field(None, ge=0, le=100)]
Capital = Annotated[float | None, Field(None, gt=0, le=1e12, description="Initial capital (default 10000)")]
OosRatio = Annotated[float | None, Field(None, ge=0, lt=0.95, description="Out-of-sample fraction at the end of the data (0 disables)")]
RunId = Annotated[str | None, Field(None, max_length=64, description="Reuse the settings of a previous run (from run_backtest)")]
Metric = Annotated[
    Literal["total_return_pct", "cagr_pct", "sharpe", "sortino", "max_drawdown_pct", "win_rate_pct", "profit_factor",
            "total_trades", "calmar", "alpha_pct"],
    Field(description="Ranking metric (higher is better; drawdown is negative)"),
]
Advanced = Annotated[
    dict[str, Any] | None,
    Field(None, description="Other engine settings by name (e.g. order_type, breakeven_trigger_r, trend_filter_ema, "
                            "daily_loss_limit_pct, max_dd_limit_pct, atr_period); validated by the engine"),
]


def _call(service: McpService, tool: str, fn, **kwargs) -> dict:
    """Runs a service method, turning anticipated failures into tool errors the client can read."""
    try:
        result = fn(**kwargs)
    except ToolError as exc:
        service.record(tool, str(exc))
        raise
    except ValidationError as exc:
        msg = _validation_message(exc)
        service.record(tool, msg)
        raise ToolError(msg) from exc
    except (ToolInputError, DataError, ValueError) as exc:
        service.record(tool, str(exc))
        raise ToolError(str(exc)) from exc
    except Exception as exc:  # unexpected: log it, do not leak internals
        logger.exception("MCP tool %s failed", tool)
        service.record(tool, f"{type(exc).__name__}")
        raise
    service.record(tool)
    return result


def build_server(service: McpService) -> MCPServer:
    mcp = MCPServer(
        name="backaxis",
        title="BackAxis",
        version=__version__,
        instructions=INSTRUCTIONS,
        # The engine configures logging first (stderr in stdio mode); basicConfig is then a no-op.
        log_level="WARNING",
        website_url="https://github.com/miguelserrac/BackAxis",
    )

    @mcp.tool(annotations=READ_ONLY)
    def list_strategies() -> dict[str, Any]:
        """List built-in, Strategy Builder and Python plugin strategies with their parameters
        (type, default, valid range or options), the risk presets, timeframes and ranking metrics."""
        return _call(service, "list_strategies", service.list_strategies)

    @mcp.tool(annotations=READ_ONLY)
    def list_cached_tickers(
        query: Annotated[str | None, Field(None, max_length=40, description="Filter by symbol substring")] = None,
    ) -> dict[str, Any]:
        """List the series stored in the local SQLite cache: symbol, timeframe, source, bars and date range."""
        return _call(service, "list_cached_tickers", service.list_cached_tickers, query=query)

    @mcp.tool(annotations=COMPUTE)
    def get_market_data_summary(symbol: Symbol, timeframe: Timeframe = "1d", start: Date = None, end: Date = None) -> dict[str, Any]:
        """Load a ticker (from cache, downloading only missing candles) and summarize it: date range, bars,
        last price, change, annualized volatility, max drawdown, detected asset class and a data-integrity summary
        (duplicates, missing values, OHLC inconsistencies, bad ticks, gaps). Never returns raw candles."""
        return _call(service, "get_market_data_summary", service.get_market_data_summary,
                     symbol=symbol, timeframe=timeframe, start=start, end=end)

    @mcp.tool(annotations=COMPUTE)
    def run_backtest(
        symbol: Symbol,
        strategy: StrategyId = "ma_cross",
        timeframe: Timeframe = "1d",
        start: Date = None,
        end: Date = None,
        params: Params = None,
        preset: Preset = None,
        initial_capital: Capital = None,
        commission_pct: Annotated[float | None, Field(None, ge=0, le=10, description="Taker commission % per fill")] = None,
        slippage_pct: Annotated[float | None, Field(None, ge=0, le=10, description="Slippage % per fill")] = None,
        spread_pct: Annotated[float | None, Field(None, ge=0, le=10, description="Full bid/ask spread %")] = None,
        direction: Direction = None,
        sizing: Annotated[Literal["percent", "risk", "fixed", "vol_target", "kelly"] | None, Field(None, description="Position sizing model")] = None,
        position_size_pct: Annotated[float | None, Field(None, gt=0, le=1000, description="% of equity per position (percent sizing)")] = None,
        risk_per_trade_pct: Annotated[float | None, Field(None, gt=0, le=20, description="% of equity risked per trade (risk sizing, needs a stop)")] = None,
        stop_loss_pct: Pct = None,
        stop_atr: Annotated[float | None, Field(None, ge=0, le=20, description="Stop-loss in ATR multiples")] = None,
        take_profit_pct: Annotated[float | None, Field(None, ge=0, le=10000)] = None,
        trailing_stop_pct: Pct = None,
        trailing_atr: Annotated[float | None, Field(None, ge=0, le=20, description="Trailing stop in ATR multiples")] = None,
        max_leverage: Annotated[float | None, Field(None, gt=0, le=20)] = None,
        oos_ratio: OosRatio = None,
        benchmark: Annotated[str | None, Field(None, max_length=70, description="Benchmark ticker for beta/correlation")] = None,
        advanced: Advanced = None,
        run_id: RunId = None,
    ) -> dict[str, Any]:
        """Run a real backtest (next-bar execution, costs, risk management) and return full KPIs, in-sample /
        out-of-sample metrics when a split is set, validation warnings and a trade summary. The run is kept in
        memory (run_id) and, when Live UI sync is on, shown in the open BackAxis window."""
        args = _args(locals())
        return _call(service, "run_backtest", service.run_backtest, **args)

    @mcp.tool(annotations=COMPUTE)
    def compare_strategies(
        symbol: Annotated[str | None, Field(None, max_length=70, description="One asset for all strategies")] = None,
        strategies: Annotated[list[StrategyChoice] | None, Field(None, max_length=8, description="Strategies (or parameter sets) to compare")] = None,
        symbols: Annotated[list[str] | None, Field(None, max_length=8, description="Several assets for one strategy (or for each strategy)")] = None,
        rank_by: Metric = "sharpe",
        timeframe: Timeframe = "1d",
        start: Date = None,
        end: Date = None,
        preset: Preset = None,
        initial_capital: Capital = None,
        commission_pct: Annotated[float | None, Field(None, ge=0, le=10)] = None,
        slippage_pct: Annotated[float | None, Field(None, ge=0, le=10)] = None,
        direction: Direction = None,
        oos_ratio: OosRatio = None,
    ) -> dict[str, Any]:
        """Compare several strategies / parameter sets on one asset, or one strategy across several assets
        (max 8 runs), and return a table sorted by the chosen metric."""
        args = _args(locals())
        args["strategies"] = [s.model_dump() for s in strategies] if strategies else None
        return _call(service, "compare_strategies", service.compare_strategies, **args)

    @mcp.tool(annotations=COMPUTE)
    def optimize_parameters(
        symbol: Symbol,
        strategy: StrategyId,
        x: Annotated[GridAxisInput, Field(description="First axis: numeric parameter with start, stop and step")],
        y: Annotated[GridAxisInput | None, Field(None, description="Optional second axis")] = None,
        metric: Metric = "sharpe",
        top_n: Annotated[int, Field(10, ge=1, le=25)] = 10,
        timeframe: Timeframe = "1d",
        start: Date = None,
        end: Date = None,
        params: Params = None,
        preset: Preset = None,
        direction: Direction = None,
        commission_pct: Annotated[float | None, Field(None, ge=0, le=10)] = None,
        slippage_pct: Annotated[float | None, Field(None, ge=0, le=10)] = None,
        oos_ratio: Annotated[float | None, Field(0.3, ge=0, lt=0.95, description="Out-of-sample fraction (ranking is in-sample; 0 ranks on the full period)")] = 0.3,
        advanced: Advanced = None,
        run_id: RunId = None,
    ) -> dict[str, Any]:
        """Bounded grid search (max 400 combinations) on all CPU cores. Returns the best combinations with
        in-sample and out-of-sample metrics and warnings about few trades, isolated peaks or overfitting."""
        args = _args(locals())
        args["x"] = x.model_dump()
        args["y"] = y.model_dump() if y else None
        return _call(service, "optimize_parameters", service.optimize_parameters, **args)

    @mcp.tool(annotations=READ_ONLY)
    def get_trade_log(
        run_id: Annotated[str | None, Field(None, max_length=64, description="Run id from run_backtest (default: latest run)")] = None,
        filter: Annotated[Literal["all", "wins", "losses", "long", "short"], Field(description="Trade filter")] = "all",
        sort: Annotated[Literal["entry", "pnl", "return"], Field(description="Sort order")] = "entry",
        page: Annotated[int, Field(1, ge=1, le=100000)] = 1,
        page_size: Annotated[int, Field(50, ge=1, le=200)] = 50,
    ) -> dict[str, Any]:
        """Paginated trade log of a recent run (entry/exit, prices, size, P&L, return, R multiple, exit reason)."""
        return _call(service, "get_trade_log", service.get_trade_log,
                     run_id=run_id, filter=filter, sort=sort, page=page, page_size=page_size)

    @mcp.tool(annotations=COMPUTE)
    def run_monte_carlo(
        symbol: Annotated[str | None, Field(None, max_length=70, description="Ticker (not needed with run_id)")] = None,
        strategy: Annotated[str | None, Field(None, max_length=80)] = None,
        run_id: RunId = None,
        iterations: Annotated[int, Field(1000, ge=100, le=2000)] = 1000,
        method: Annotated[Literal["trades_bootstrap", "trades_shuffle", "returns_bootstrap"], Field(description="Resampling method")] = "trades_bootstrap",
        ruin_threshold_pct: Annotated[float, Field(30.0, gt=0, le=100, description="Drawdown counted as ruin")] = 30.0,
        seed: Annotated[int | None, Field(42, ge=0, le=2**31)] = 42,
        timeframe: Annotated[Literal["15m", "1h", "4h", "1d", "1wk"] | None, Field(None)] = None,
        start: Date = None,
        end: Date = None,
        params: Params = None,
        preset: Preset = None,
        direction: Direction = None,
    ) -> dict[str, Any]:
        """Monte Carlo robustness test (max 2000 paths): percentiles of final return and max drawdown,
        probability of loss and risk of ruin. Pass run_id to reuse a previous backtest's settings."""
        args = _args(locals())
        return _call(service, "run_monte_carlo", service.run_monte_carlo, **_without_none(args, keep=("seed",)))

    @mcp.tool(annotations=COMPUTE)
    def run_walk_forward(
        x: Annotated[GridAxisInput, Field(description="Parameter axis optimized in each training window")],
        symbol: Annotated[str | None, Field(None, max_length=70)] = None,
        strategy: Annotated[str | None, Field(None, max_length=80)] = None,
        y: Annotated[GridAxisInput | None, Field(None)] = None,
        metric: Metric = "sharpe",
        folds: Annotated[int, Field(5, ge=2, le=10)] = 5,
        train_ratio: Annotated[float, Field(0.7, gt=0.3, lt=0.95)] = 0.7,
        mode: Annotated[Literal["rolling", "anchored"], Field(description="Training window type")] = "rolling",
        run_id: RunId = None,
        timeframe: Annotated[Literal["15m", "1h", "4h", "1d", "1wk"] | None, Field(None)] = None,
        start: Date = None,
        end: Date = None,
        params: Params = None,
        preset: Preset = None,
        direction: Direction = None,
    ) -> dict[str, Any]:
        """Walk-forward analysis (max 10 folds, 1200 evaluations): optimize on each training window, test on the
        next unseen window, and report walk-forward efficiency and the stitched out-of-sample metrics."""
        args = _args(locals())
        args["x"] = x.model_dump()
        args["y"] = y.model_dump() if y else None
        return _call(service, "run_walk_forward", service.run_walk_forward, **_without_none(args, keep=("y",)))

    @mcp.tool(annotations=COMPUTE)
    def run_signal_scanner(
        symbols: Annotated[list[str], Field(min_length=1, max_length=15, description="Assets to scan (max 15)")],
        strategies: Annotated[list[StrategyChoice], Field(min_length=1, max_length=3, description="Strategies to evaluate (max 3)")],
        timeframe: Timeframe = "1d",
        only_active: Annotated[bool, Field(description="Return only rows with an entry or exit signal")] = False,
    ) -> dict[str, Any]:
        """Current signal (long entry, short entry, exit or none) of each strategy on the last closed bar of
        each asset, with the EMA(200) trend regime and whether the data came from the cache or the network."""
        return _call(service, "run_signal_scanner", service.run_signal_scanner, symbols=symbols,
                     strategies=[s.model_dump() for s in strategies], timeframe=timeframe, only_active=only_active)

    @mcp.tool(annotations=COMPUTE)
    def run_portfolio_backtest(
        symbols: Annotated[list[str], Field(min_length=1, max_length=10, description="Assets in the basket")],
        weights: Annotated[list[float] | None, Field(None, description="Manual weights, one per symbol (any scale)")] = None,
        weighting: Annotated[Literal["manual", "equal", "inverse_vol"] | None, Field(None)] = None,
        rebalance: Annotated[Literal["none", "monthly", "quarterly", "annual", "threshold"] | None, Field(None)] = None,
        threshold_pct: Annotated[float | None, Field(None, gt=0, le=50)] = None,
        timeframe: Annotated[Literal["1h", "4h", "1d", "1wk"] | None, Field(None)] = None,
        start: Date = None,
        end: Date = None,
        initial_capital: Capital = None,
        commission_pct: Annotated[float | None, Field(None, ge=0, le=10)] = None,
        slippage_pct: Annotated[float | None, Field(None, ge=0, le=10)] = None,
        benchmark: Annotated[str | None, Field(None, max_length=70)] = None,
    ) -> dict[str, Any]:
        """Multi-asset portfolio backtest (max 10 assets) with weighting and rebalancing rules: metrics,
        per-asset risk/return contribution and correlation matrix."""
        args = _args(locals())
        return _call(service, "run_portfolio_backtest", service.run_portfolio_backtest, **args)

    return mcp


def _args(scope: dict) -> dict:
    """Tool arguments from ``locals()`` (closure variables are not arguments)."""
    return {k: v for k, v in scope.items() if k not in ("service", "mcp")}


def _without_none(args: dict, keep: tuple[str, ...] = ()) -> dict:
    return {k: v for k, v in args.items() if v is not None or k in keep}


# ----------------------------------------------------------------- HTTP gate
def http_session_manager(mcp: MCPServer):
    """Creates the Streamable HTTP session manager (stateless, JSON responses, DNS-rebinding protection)."""
    mcp.streamable_http_app(
        streamable_http_path=MCP_PATH,
        stateless_http=True,
        json_response=True,
        host="127.0.0.1",
        transport_security=TransportSecuritySettings(
            enable_dns_rebinding_protection=True,
            allowed_hosts=["127.0.0.1:*", "localhost:*", "[::1]:*", "127.0.0.1", "localhost"],
            allowed_origins=["http://127.0.0.1:*", "http://localhost:*", "http://[::1]:*"],
        ),
    )
    return mcp.session_manager


class McpHttpGate:
    """ASGI endpoint for ``/mcp``: 404 while disabled, loopback clients only, optional bearer token."""

    def __init__(self, settings: McpSettingsStore) -> None:
        self.settings = settings
        self.app: StreamableHTTPASGIApp | None = None

    def attach(self, session_manager) -> None:
        """Connects the running session manager (``None`` while the engine is stopping)."""
        self.app = StreamableHTTPASGIApp(session_manager) if session_manager is not None else None

    @property
    def ready(self) -> bool:
        return self.app is not None

    async def __call__(self, scope, receive, send) -> None:
        if scope["type"] != "http":  # pragma: no cover - websockets are not routed here
            return
        cfg = self.settings.get()
        if not cfg.enabled:
            return await _json(send, 404, {"detail": "The MCP server is disabled. Enable it in BackAxis > Settings > MCP Server."})
        client = (scope.get("client") or ("", 0))[0]
        if client not in LOOPBACK_HOSTS:
            return await _json(send, 403, {"detail": "The MCP server only accepts connections from this computer."})
        if cfg.require_token:
            auth = dict(scope.get("headers") or []).get(b"authorization", b"").decode("latin-1")
            scheme, _, token = auth.partition(" ")
            if scheme.lower() != "bearer" or not self.settings.check_token(token.strip()):
                return await _json(send, 401, {"detail": "Missing or invalid bearer token."},
                                   extra=[(b"www-authenticate", b'Bearer realm="backaxis"')])
        app = self.app
        if app is None:
            return await _json(send, 503, {"detail": "The MCP server is starting or stopping; retry in a moment."})
        await app(scope, receive, send)


async def _json(send, status: int, body: dict, extra: list[tuple[bytes, bytes]] | None = None) -> None:
    payload = json.dumps(body).encode()
    headers = [(b"content-type", b"application/json"), (b"content-length", str(len(payload)).encode())] + (extra or [])
    await send({"type": "http.response.start", "status": status, "headers": headers})
    await send({"type": "http.response.body", "body": payload})


# --------------------------------------------------------------------- stdio
def run_stdio() -> None:
    """Serves the tools over stdin/stdout (``backaxis-engine --mcp``)."""
    from .data import MarketData, Store
    from .runs import RunStore

    store = Store()
    md = MarketData(store)
    service = McpService(lambda: md, lambda: store, RunStore())
    build_server(service).run("stdio")
