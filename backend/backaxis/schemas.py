"""Request models shared by the API and the services."""

from __future__ import annotations

from typing import Any, Literal

from pydantic import BaseModel, Field, field_validator

from .engine import EngineConfig

Timeframe = Literal["15m", "1h", "4h", "1d", "1wk"]


def _pct(v: float | None) -> float | None:
    return None if v is None or v == 0 else v / 100.0


class BacktestRequest(BaseModel):
    symbol: str = Field(..., min_length=1, max_length=64)
    timeframe: Timeframe = "1d"
    start: str | None = None  # ISO date
    end: str | None = None
    strategy: str = "ma_cross"
    params: dict[str, Any] = Field(default_factory=dict)
    custom_spec: dict[str, Any] | None = None  # inline Builder spec (unsaved strategy)
    initial_capital: float = Field(10_000.0, gt=0)
    refresh: bool = False
    label: str | None = None

    # costs & microstructure (percent units)
    commission_pct: float = Field(0.1, ge=0, le=10)  # taker
    commission_maker_pct: float | None = Field(None, ge=0, le=10)
    min_commission: float = Field(0.0, ge=0)
    slippage_pct: float = Field(0.05, ge=0, le=10)
    spread_pct: float = Field(0.0, ge=0, le=10)
    slippage_mode: Literal["fixed", "atr"] = "fixed"
    slippage_atr: float = Field(0.0, ge=0, le=5)
    borrow_rate_pct: float = Field(0.0, ge=0, le=100)
    funding_rate_pct: float = Field(0.0, ge=-100, le=100)

    # direction & orders
    direction: Literal["long", "short", "both"] = "long"
    order_type: Literal["market", "limit", "stop"] = "market"
    order_offset_pct: float = Field(0.0, ge=0, le=20)
    order_valid_bars: int = Field(1, ge=1, le=100)

    # sizing
    sizing: Literal["percent", "risk", "fixed", "vol_target", "kelly"] = "percent"
    position_size_pct: float = Field(100.0, gt=0, le=1000)
    risk_per_trade_pct: float = Field(1.0, gt=0, le=20)
    fixed_amount: float = Field(1000.0, ge=0)
    vol_target_pct: float = Field(15.0, gt=0, le=200)
    kelly_fraction: float = Field(0.5, gt=0, le=1)
    kelly_cap_pct: float = Field(25.0, gt=0, le=100)
    max_leverage: float = Field(1.0, gt=0, le=20)

    # exits
    stop_loss_pct: float | None = Field(None, ge=0, le=99)
    stop_atr: float | None = Field(None, ge=0, le=20)
    take_profit_pct: float | None = Field(None, ge=0, le=10_000)
    trailing_stop_pct: float | None = Field(None, ge=0, le=99)
    trailing_atr: float | None = Field(None, ge=0, le=20)
    breakeven_trigger_pct: float | None = Field(None, ge=0, le=1000)
    breakeven_trigger_r: float | None = Field(None, ge=0, le=50)
    scale_out_trigger_pct: float | None = Field(None, ge=0, le=1000)
    scale_out_trigger_r: float | None = Field(None, ge=0, le=50)
    scale_out_fraction_pct: float = Field(50.0, gt=0, le=100)
    time_stop_bars: int | None = Field(None, ge=1, le=10_000)
    time_stop_min_return_pct: float = Field(0.0, ge=-100, le=1000)
    max_entries: int = Field(1, ge=1, le=20)
    atr_period: int = Field(14, ge=2, le=200)

    # filters
    trend_filter_ema: int | None = Field(None, ge=2, le=1000)
    adx_min: float | None = Field(None, ge=0, le=100)
    atr_pct_min: float | None = Field(None, ge=0, le=100)
    atr_pct_max: float | None = Field(None, ge=0, le=100)
    weekdays: list[int] | None = None
    hour_start: int | None = Field(None, ge=0, le=23)
    hour_end: int | None = Field(None, ge=0, le=24)
    cooldown_bars: int = Field(0, ge=0, le=10_000)

    # circuit breakers
    daily_loss_limit_pct: float | None = Field(None, ge=0, le=100)
    max_dd_limit_pct: float | None = Field(None, ge=0, le=100)
    dd_action: Literal["pause", "reduce"] = "pause"
    dd_pause_bars: int = Field(20, ge=1, le=10_000)
    max_consecutive_losses: int | None = Field(None, ge=1, le=100)
    loss_pause_bars: int = Field(10, ge=1, le=10_000)

    # data & execution assumptions
    intrabar_policy: Literal["conservative", "optimistic", "sub_timeframe"] = "conservative"
    price_adjustment: Literal["total_return", "price_return"] = "total_return"
    session_timezone: Literal["utc", "exchange"] = "utc"  # clock of the weekday / hour filters

    # analytics & validation
    annualization: Literal["auto", "observed"] = "auto"
    oos_mode: Literal["none", "ratio", "date"] = "none"
    oos_ratio: float = Field(0.3, gt=0.05, lt=0.95)
    oos_date: str | None = None
    benchmark: str | None = None  # rolling beta/correlation reference (defaults to the asset)

    @field_validator("symbol")
    @classmethod
    def _strip(cls, v: str) -> str:
        return v.strip()

    @field_validator("weekdays")
    @classmethod
    def _weekdays(cls, v: list[int] | None) -> list[int] | None:
        if v is None:
            return None
        clean = sorted({int(d) for d in v if 0 <= int(d) <= 6})
        return None if len(clean) in (0, 7) else clean

    def engine_config(self, periods_per_year: float = 252.0) -> EngineConfig:
        return EngineConfig(
            initial_capital=self.initial_capital,
            commission=self.commission_pct / 100.0,
            commission_maker=None if self.commission_maker_pct is None else self.commission_maker_pct / 100.0,
            min_commission=self.min_commission,
            slippage=self.slippage_pct / 100.0,
            spread=self.spread_pct / 100.0,
            slippage_mode=self.slippage_mode,
            slippage_atr=self.slippage_atr,
            borrow_rate=self.borrow_rate_pct / 100.0,
            funding_rate=self.funding_rate_pct / 100.0,
            direction=self.direction,
            order_type=self.order_type,
            order_offset=self.order_offset_pct / 100.0,
            order_valid_bars=self.order_valid_bars,
            sizing=self.sizing,
            position_size=self.position_size_pct / 100.0,
            risk_per_trade=self.risk_per_trade_pct / 100.0,
            fixed_amount=self.fixed_amount,
            vol_target=self.vol_target_pct / 100.0,
            kelly_fraction=self.kelly_fraction,
            kelly_cap=self.kelly_cap_pct / 100.0,
            max_leverage=self.max_leverage,
            periods_per_year=periods_per_year,
            stop_loss=_pct(self.stop_loss_pct),
            stop_atr=self.stop_atr or None,
            take_profit=_pct(self.take_profit_pct),
            intrabar_policy=self.intrabar_policy,
            trailing_stop=_pct(self.trailing_stop_pct),
            trailing_atr=self.trailing_atr or None,
            breakeven_trigger=_pct(self.breakeven_trigger_pct),
            breakeven_trigger_r=self.breakeven_trigger_r or None,
            scale_out_trigger=_pct(self.scale_out_trigger_pct),
            scale_out_trigger_r=self.scale_out_trigger_r or None,
            scale_out_fraction=self.scale_out_fraction_pct / 100.0,
            time_stop_bars=self.time_stop_bars,
            time_stop_min_return=self.time_stop_min_return_pct / 100.0,
            max_entries=self.max_entries,
            atr_period=self.atr_period,
            trend_filter_ema=self.trend_filter_ema,
            adx_min=self.adx_min or None,
            atr_pct_min=None if self.atr_pct_min is None else self.atr_pct_min / 100.0,
            atr_pct_max=None if self.atr_pct_max is None else self.atr_pct_max / 100.0,
            weekdays=tuple(self.weekdays) if self.weekdays else None,
            hour_start=self.hour_start,
            hour_end=self.hour_end,
            cooldown_bars=self.cooldown_bars,
            daily_loss_limit=_pct(self.daily_loss_limit_pct),
            max_dd_limit=_pct(self.max_dd_limit_pct),
            dd_action=self.dd_action,
            dd_pause_bars=self.dd_pause_bars,
            max_consecutive_losses=self.max_consecutive_losses,
            loss_pause_bars=self.loss_pause_bars,
        )


class CompareRequest(BaseModel):
    runs: list[BacktestRequest] = Field(..., min_length=1, max_length=12)


class GridAxis(BaseModel):
    key: str
    start: float
    stop: float
    step: float = Field(..., gt=0)

    def values(self) -> list[float]:
        out: list[float] = []
        v = self.start
        guard = 0
        while v <= self.stop + 1e-9 and guard < 500:
            out.append(round(v, 10))
            v += self.step
            guard += 1
        return out


class OptimizeRequest(BaseModel):
    base: BacktestRequest
    x: GridAxis
    y: GridAxis | None = None
    metric: str = "sharpe"


class WalkForwardRequest(BaseModel):
    base: BacktestRequest
    x: GridAxis
    y: GridAxis | None = None
    metric: str = "sharpe"
    folds: int = Field(5, ge=2, le=20)
    train_ratio: float = Field(0.7, gt=0.3, lt=0.95)
    mode: Literal["rolling", "anchored"] = "rolling"


class MonteCarloRequest(BaseModel):
    base: BacktestRequest
    iterations: int = Field(1000, ge=100, le=5000)
    method: Literal["trades_bootstrap", "trades_shuffle", "returns_bootstrap"] = "trades_bootstrap"
    ruin_threshold_pct: float = Field(30.0, gt=0, le=100)
    seed: int | None = Field(42, ge=0, le=2**31 - 1)  # None: a random seed is drawn and returned


class PortfolioRequest(BaseModel):
    symbols: list[str] = Field(..., min_length=1, max_length=25)
    weights: list[float] | None = None  # manual weights (any scale)
    weighting: Literal["manual", "equal", "inverse_vol"] = "equal"
    rebalance: Literal["none", "monthly", "quarterly", "annual", "threshold"] = "monthly"
    threshold_pct: float = Field(5.0, gt=0, le=50)
    vol_lookback: int = Field(60, ge=10, le=500)
    timeframe: Timeframe = "1d"
    start: str | None = None
    end: str | None = None
    initial_capital: float = Field(10_000.0, gt=0)
    commission_pct: float = Field(0.1, ge=0, le=10)
    slippage_pct: float = Field(0.05, ge=0, le=10)
    benchmark: str | None = "SPY"
    # Currency normalization: prices are converted to the base currency with historical FX.
    base_currency: str = Field("auto", pattern=r"^(auto|[A-Za-z]{3,5})$")
    currencies: dict[str, str] | None = None  # manual native currency per symbol (overrides detection)
    price_adjustment: Literal["total_return", "price_return"] = "total_return"

    @field_validator("currencies")
    @classmethod
    def _currencies(cls, v: dict[str, str] | None) -> dict[str, str] | None:
        if not v:
            return None
        out = {}
        for sym, cur in v.items():
            c = str(cur).strip().upper()
            if not c:
                continue
            if not (3 <= len(c) <= 5 and c.isalpha()):
                raise ValueError(f"Invalid currency code '{cur}'")
            out[str(sym).strip().upper()] = c
        return out or None


class IndicatorItem(BaseModel):
    type: str
    params: dict[str, Any] = Field(default_factory=dict)


class IndicatorsRequest(BaseModel):
    symbol: str
    timeframe: Timeframe = "1d"
    start: str | None = None
    end: str | None = None
    items: list[IndicatorItem] = Field(default_factory=list, max_length=12)


class CustomStrategyRequest(BaseModel):
    name: str = Field(..., min_length=1, max_length=120)
    spec: dict[str, Any]


class WatchlistRequest(BaseModel):
    name: str = Field(..., min_length=1, max_length=80)
    symbols: list[str] = Field(default_factory=list, max_length=200)


class SnapshotUpdate(BaseModel):
    name: str | None = Field(None, min_length=1, max_length=120)
    tags: list[str] | None = None
    notes: str | None = Field(None, max_length=5000)


class RestoreRequest(BaseModel):
    data: dict[str, Any]
    replace: bool = False


class CsvImportRequest(BaseModel):
    name: str = Field(..., min_length=1, max_length=128)
    content: str = Field(..., min_length=10)
    timeframe: Timeframe | None = None


class SaveBacktestRequest(BaseModel):
    name: str = Field(..., min_length=1, max_length=120)
    request: BacktestRequest
    summary: dict[str, Any] = Field(default_factory=dict)
    tags: list[str] = Field(default_factory=list, max_length=20)
    notes: str = Field("", max_length=5000)
    curve: list[list[float]] = Field(default_factory=list, max_length=2000)  # [[time, growth], ...]
    # data_hash, engine version, intrabar policy, costs and seed (see backaxis.repro)
    repro: dict[str, Any] = Field(default_factory=dict)


class SeriesRef(BaseModel):
    symbol: str
    timeframe: Timeframe


class ScanStrategy(BaseModel):
    strategy: str = Field(..., min_length=1, max_length=80)
    params: dict[str, Any] = Field(default_factory=dict)
    custom_spec: dict[str, Any] | None = None


class ScanRequest(BaseModel):
    symbols: list[str] = Field(default_factory=list, max_length=100)
    watchlist_id: int | None = None
    strategies: list[ScanStrategy] = Field(..., min_length=1, max_length=6)
    timeframe: Timeframe = "1d"
    lookback_bars: int = Field(400, ge=60, le=5000)
    trend_ema: int = Field(200, ge=5, le=1000)
    price_adjustment: Literal["total_return", "price_return"] = "total_return"
    # Same meaning as in a backtest: the signals the strategy would act on.
    direction: Literal["long", "short", "both"] = "long"


class PaperTradeRequest(BaseModel):
    symbol: str = Field(..., min_length=1, max_length=64)
    strategy: str = Field("", max_length=120)
    reference: str = Field("", max_length=200)
    direction: Literal[1, -1] = 1
    signal_time: int | None = None
    signal_price: float | None = Field(None, gt=0)
    entry_time: int | None = None
    entry_price: float | None = Field(None, gt=0)
    quantity: float = Field(0.0, ge=0)
    stop_loss: float | None = Field(None, gt=0)
    take_profit: float | None = Field(None, gt=0)
    exit_time: int | None = None
    exit_price: float | None = Field(None, gt=0)
    fees: float = Field(0.0, ge=0)
    expected_return_pct: float | None = Field(None, ge=-100, le=10_000)
    notes: str = Field("", max_length=2000)
    source: Literal["manual", "scanner", "backtest"] = "manual"

    @field_validator("symbol")
    @classmethod
    def _sym(cls, v: str) -> str:
        return v.strip().upper()


class NotifyRequest(BaseModel):
    event: Literal["jobs", "breakers", "engine", "scanner", "test"]
    title: str = Field(..., min_length=1, max_length=200)
    body: str = Field("", max_length=1500)


class WebhookTestRequest(BaseModel):
    channel: Literal["discord", "telegram", "all"] = "all"
