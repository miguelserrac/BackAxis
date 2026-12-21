"""Engine configuration. Every field defaults to the classic long-only behaviour."""

from __future__ import annotations

from dataclasses import dataclass


@dataclass(frozen=True)
class EngineConfig:
    initial_capital: float = 10_000.0
    commission: float = 0.001  # taker commission, fraction of notional (0.001 = 0.1 %)
    slippage: float = 0.0005  # fraction of price per fill
    position_size: float = 1.0  # fraction of equity per entry (percent sizing)
    stop_loss: float | None = None  # fraction from entry
    take_profit: float | None = None  # fraction from entry
    # Stop and target both inside one bar's range: conservative | optimistic | sub_timeframe
    intrabar_policy: str = "conservative"

    # ------------------------------------------------------ direction & orders
    direction: str = "long"  # long | short | both
    order_type: str = "market"  # market | limit | stop
    order_offset: float = 0.0  # distance from the signal close for limit/stop orders (fraction)
    order_valid_bars: int = 1  # bars a limit/stop order stays working

    # -------------------------------------------------- costs & microstructure
    commission_maker: float | None = None  # limit fills; defaults to the taker rate
    min_commission: float = 0.0  # minimum fee per fill, in account currency
    spread: float = 0.0  # full bid/ask spread (fraction); half is paid on each fill
    slippage_mode: str = "fixed"  # fixed | atr
    slippage_atr: float = 0.0  # ATR multiple of slippage per fill in "atr" mode
    borrow_rate: float = 0.0  # annual borrow cost on short notional
    funding_rate: float = 0.0  # annual funding: longs pay, shorts receive

    # ------------------------------------------------------------------ sizing
    sizing: str = "percent"  # percent | risk | fixed | vol_target | kelly
    risk_per_trade: float = 0.01  # fraction of equity at risk to the stop
    fixed_amount: float = 0.0  # notional per entry, in account currency
    vol_target: float = 0.15  # annualized volatility target per position
    vol_lookback: int = 20
    kelly_fraction: float = 0.5  # 0.5 = half-Kelly
    kelly_cap: float = 0.25  # hard cap on the Kelly allocation
    max_leverage: float = 1.0  # gross exposure cap as a multiple of equity
    periods_per_year: float = 252.0

    # ------------------------------------------------------------------- exits
    stop_atr: float | None = None  # stop distance as an ATR multiple
    trailing_stop: float | None = None  # trailing distance (fraction from the best price)
    trailing_atr: float | None = None  # trailing distance as an ATR multiple
    breakeven_trigger: float | None = None  # move the stop to entry after +X (fraction)
    breakeven_trigger_r: float | None = None  # ... or after +X R
    breakeven_with_costs: bool = True  # break-even level covers round-trip commissions
    scale_out_trigger: float | None = None  # TP1 at +X (fraction)
    scale_out_trigger_r: float | None = None  # ... or at +X R
    scale_out_fraction: float = 0.5  # share of the position closed at TP1
    time_stop_bars: int | None = None  # exit after N bars ...
    time_stop_min_return: float = 0.0  # ... unless the trade is up at least this much
    max_entries: int = 1  # pyramiding: simultaneous entries in the same direction
    atr_period: int = 14

    # ----------------------------------------------------------------- filters
    trend_filter_ema: int | None = None  # longs above / shorts below EMA(N)
    adx_min: float | None = None
    adx_period: int = 14
    atr_pct_min: float | None = None  # ATR / close bounds (fractions)
    atr_pct_max: float | None = None
    weekdays: tuple[int, ...] | None = None  # allowed weekdays of the execution bar (0 = Monday)
    hour_start: int | None = None  # allowed UTC hours [start, end) of the execution bar
    hour_end: int | None = None
    session_tz: str | None = None  # IANA zone for the weekday/hour filters (None = UTC)
    cooldown_bars: int = 0  # bars without new entries after a stop-loss

    # -------------------------------------------------------- circuit breakers
    daily_loss_limit: float | None = None  # block entries for the day after -X
    max_dd_limit: float | None = None  # account drawdown threshold
    dd_action: str = "pause"  # pause | reduce
    dd_pause_bars: int = 20
    max_consecutive_losses: int | None = None
    loss_pause_bars: int = 10

    @property
    def taker(self) -> float:
        return float(self.commission)

    @property
    def maker(self) -> float:
        return float(self.commission if self.commission_maker is None else self.commission_maker)

    def needs_event_engine(self) -> bool:
        """True when any feature beyond the classic long-only model is enabled."""
        return any(
            (
                self.direction != "long",
                self.order_type != "market",
                self.min_commission > 0,
                self.spread > 0,
                self.slippage_mode != "fixed",
                self.borrow_rate != 0,
                self.funding_rate != 0,
                self.sizing != "percent",
                self.max_leverage != 1.0,
                self.stop_atr,
                self.trailing_stop,
                self.trailing_atr,
                self.breakeven_trigger,
                self.breakeven_trigger_r,
                self.scale_out_trigger,
                self.scale_out_trigger_r,
                self.time_stop_bars,
                self.max_entries > 1,
                self.trend_filter_ema,
                self.adx_min,
                self.atr_pct_min,
                self.atr_pct_max,
                self.weekdays,
                self.hour_start is not None,
                self.hour_end is not None,
                self.cooldown_bars > 0,
                self.daily_loss_limit,
                self.max_dd_limit,
                self.max_consecutive_losses,
            )
        )
