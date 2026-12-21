"""Bar-by-bar execution simulator for the full order and risk model.

Timeline of every bar ``i`` (no look-ahead anywhere):

1. **Open of i**: queued exits (signals / time stops decided at the close of
   ``i-1``) fill at the open, then queued entry orders: market orders fill at the
   open, limit and stop orders when the bar trades through their level.
2. **Intrabar**: protective levels computed with information up to ``i-1`` are
   checked against the bar's range. Gaps through a level fill at the open; when a
   stop and a target are both touched, the stop is assumed first (conservative).
   Partial take-profit (scale-out) fills at TP1.
3. **Close of i**: financing accrues, equity is marked to market, trailing and
   break-even levels are updated *for the next bar*, circuit breakers are
   evaluated, and new signals queue orders for the open of ``i+1``.

Indicator inputs (ATR, EMA trend, ADX, volatility) are read at the signal bar,
so position sizing and filters only use data available at decision time.
"""

from __future__ import annotations

import math

import numpy as np
import pandas as pd

from .. import indicators as ind
from .config import EngineConfig
from .fast import SimulationResult, Trade
from .intrabar import STOP_FIRST, TARGET_FIRST, IntrabarStats, SubBarResolver, decide

SECONDS_PER_YEAR = 365.25 * 24 * 3600


class _Lot:
    __slots__ = (
        "id", "dir", "qty", "qty0", "ref", "fill", "entry_fee", "entry_idx", "signal_idx", "sl", "tp", "tp1",
        "trail", "best", "be_done", "tp1_done", "risk_unit", "mae", "mfe", "financing", "proceeds", "exit_fees",
        "exit_qty", "partials", "time_exit", "equity_at_entry",
    )

    def __init__(self, **kw):
        for k in self.__slots__:
            setattr(self, k, kw.get(k))


def _nan_to(arr: np.ndarray, value: float) -> np.ndarray:
    out = arr.copy()
    out[np.isnan(out)] = value
    return out


def simulate_events(
    df: pd.DataFrame,
    long_entries: np.ndarray,
    long_exits: np.ndarray,
    cfg: EngineConfig,
    short_entries: np.ndarray | None = None,
    short_exits: np.ndarray | None = None,
    resolver: SubBarResolver | None = None,
) -> SimulationResult:
    n = len(df)
    index = df.index
    stats = IntrabarStats(policy=cfg.intrabar_policy)
    o = df["open"].to_numpy(dtype=np.float64)
    h = df["high"].to_numpy(dtype=np.float64)
    lo = df["low"].to_numpy(dtype=np.float64)
    c = df["close"].to_numpy(dtype=np.float64)
    ts = (index.as_unit("ns").asi8 // 1_000_000_000).astype(np.int64)

    le = np.asarray(long_entries, dtype=bool)
    lx = np.asarray(long_exits, dtype=bool)
    se = np.zeros(n, dtype=bool) if short_entries is None else np.asarray(short_entries, dtype=bool)
    sx = np.zeros(n, dtype=bool) if short_exits is None else np.asarray(short_exits, dtype=bool)

    allow_long_dir = cfg.direction in ("long", "both")
    allow_short_dir = cfg.direction in ("short", "both")

    # ------------------------------------------------------ precomputed inputs
    atr = ind.atr(df["high"], df["low"], df["close"], cfg.atr_period).to_numpy()
    vol = ind.rolling_vol(df["close"], cfg.vol_lookback).to_numpy() * math.sqrt(max(cfg.periods_per_year, 1.0))

    filt_long = np.ones(n, dtype=bool)
    filt_short = np.ones(n, dtype=bool)
    if cfg.trend_filter_ema:
        e = ind.ema(df["close"], cfg.trend_filter_ema).to_numpy()
        filt_long &= _nan_to(c - e, -1.0) > 0
        filt_short &= _nan_to(e - c, -1.0) > 0
    if cfg.adx_min:
        a = ind.adx(df["high"], df["low"], df["close"], cfg.adx_period)[0].to_numpy()
        ok = _nan_to(a, -1.0) >= cfg.adx_min
        filt_long &= ok
        filt_short &= ok
    if cfg.atr_pct_min is not None or cfg.atr_pct_max is not None:
        ap = atr / c
        ok = ~np.isnan(ap)
        if cfg.atr_pct_min is not None:
            ok &= _nan_to(ap, -1.0) >= cfg.atr_pct_min
        if cfg.atr_pct_max is not None:
            ok &= _nan_to(ap, np.inf) <= cfg.atr_pct_max
        filt_long &= ok
        filt_short &= ok
    # Session filters apply to the execution bar (i+1), whose timestamp is known in advance.
    # With a session time zone the weekday/hour rules follow the exchange clock (DST-aware).
    session = np.ones(n, dtype=bool)
    clock = index
    if cfg.session_tz and isinstance(index, pd.DatetimeIndex) and n:
        clock = (index if index.tz is not None else index.tz_localize("UTC")).tz_convert(cfg.session_tz)
    if cfg.weekdays is not None:
        wd = clock.dayofweek.to_numpy()
        session &= np.isin(wd, np.asarray(cfg.weekdays, dtype=int))
    if cfg.hour_start is not None or cfg.hour_end is not None:
        hr = clock.hour.to_numpy()
        hs = 0 if cfg.hour_start is None else int(cfg.hour_start)
        he = 24 if cfg.hour_end is None else int(cfg.hour_end)
        session &= ((hr >= hs) & (hr < he)) if hs <= he else ((hr >= hs) | (hr < he))
    session_next = np.r_[session[1:], False]
    filt_long &= session_next
    filt_short &= session_next

    days = (ts // 86_400).astype(np.int64)
    taker, maker = cfg.taker, cfg.maker
    half_spread = cfg.spread / 2.0

    # -------------------------------------------------------------------- state
    cash = float(cfg.initial_capital)
    lots: list[_Lot] = []
    pending: list[dict] = []
    exit_flag = {1: False, -1: False}
    trades: list[Trade] = []
    events: list[dict] = []
    equity = np.empty(n, dtype=np.float64)
    position = np.zeros(n, dtype=np.float64)
    next_id = 1
    cooldown_until = -1
    pause_until = -1
    blocked_day = -1
    day_start_equity = cash
    current_day = days[0] if n else 0
    peak = cash
    size_factor = 1.0
    consec_losses = 0
    wins_sum = losses_sum = 0.0
    wins_n = losses_n = 0
    kelly_warned = risk_warned = False

    def event(i: int, kind: str, **data) -> None:
        events.append({"index": i, "time": int(ts[i]), "kind": kind, **{k: (round(v, 6) if isinstance(v, float) else v) for k, v in data.items()}})

    def fill_price(raw: float, side: int, i: int) -> float:
        slip = cfg.slippage
        if cfg.slippage_mode == "atr" and not math.isnan(atr[i]) and raw > 0:
            slip = cfg.slippage_atr * atr[i] / raw
        return raw * (1.0 + side * (half_spread + slip))

    def fee(notional: float, is_maker: bool) -> float:
        return max(cfg.min_commission, notional * (maker if is_maker else taker)) if notional > 0 else 0.0

    def mark(i_price: np.ndarray, i: int) -> float:
        return cash + sum(l.dir * l.qty * i_price[i] for l in lots)

    def close_lot(lot: _Lot, qty: float, raw: float, i: int, reason: str, partial: bool = False) -> None:
        nonlocal cash, cooldown_until, consec_losses, pause_until, wins_sum, losses_sum, wins_n, losses_n
        qty = min(qty, lot.qty)
        px = fill_price(raw, -lot.dir, i)
        notional = qty * px
        f = fee(notional, False)
        cash += lot.dir * notional - f
        lot.qty -= qty
        lot.proceeds += notional
        lot.exit_fees += f
        lot.exit_qty += qty
        if partial:
            lot.partials += 1
            return
        if lot.qty > 1e-12:
            return
        lots.remove(lot)
        entry_cost = lot.qty0 * lot.fill
        gross = lot.dir * (lot.proceeds - entry_cost)
        pnl = gross - lot.entry_fee - lot.exit_fees - lot.financing
        avg_exit = lot.proceeds / lot.exit_qty if lot.exit_qty else px
        risk_total = lot.risk_unit * lot.qty0 if lot.risk_unit else None
        trades.append(
            Trade(
                id=lot.id,
                entry_index=lot.entry_idx,
                exit_index=i,
                signal_index=lot.signal_idx,
                entry_time=index[lot.entry_idx],
                exit_time=index[i],
                entry_price=lot.fill,
                exit_price=avg_exit,
                shares=lot.qty0,
                entry_fee=lot.entry_fee,
                exit_fee=lot.exit_fees,
                pnl=pnl,
                return_pct=pnl / (entry_cost + lot.entry_fee) if entry_cost else 0.0,
                bars_held=i - lot.entry_idx,
                exit_reason=reason,
                direction=lot.dir,
                mae=min(0.0, lot.mae),
                mfe=max(0.0, lot.mfe),
                r_multiple=(pnl / risk_total) if risk_total else None,
                financing=lot.financing,
                partial_exits=lot.partials,
                initial_stop=lot.risk_unit and (lot.ref - lot.dir * lot.risk_unit),
                initial_target=lot.tp,
                equity_at_entry=lot.equity_at_entry,
            )
        )
        if pnl > 0:
            wins_n += 1
            wins_sum += pnl
            consec_losses = 0
        else:
            losses_n += 1
            losses_sum += -pnl
            consec_losses += 1
            if cfg.max_consecutive_losses and consec_losses >= cfg.max_consecutive_losses:
                pause_until = max(pause_until, i + int(cfg.loss_pause_bars))
                event(i, "loss_streak", losses=consec_losses, bars=int(cfg.loss_pause_bars))
                consec_losses = 0
        if reason == "Stop-Loss" and cfg.cooldown_bars > 0:
            cooldown_until = i + int(cfg.cooldown_bars)

    def target_notional(eq: float, sig: int, ref: float, stop_dist: float | None, i: int) -> float:
        nonlocal kelly_warned, risk_warned
        mode = cfg.sizing
        if mode == "risk":
            if stop_dist and stop_dist > 0:
                return eq * cfg.risk_per_trade / stop_dist * ref
            if not risk_warned:
                event(i, "risk_no_stop")
                risk_warned = True
            return eq * cfg.position_size
        if mode == "fixed":
            return cfg.fixed_amount
        if mode == "vol_target":
            v = vol[sig]
            if math.isnan(v) or v <= 0:
                return 0.0
            return eq * cfg.vol_target / v
        if mode == "kelly":
            n_closed = wins_n + losses_n
            if n_closed >= 10 and wins_n and losses_n:
                w = wins_n / n_closed
                payoff = (wins_sum / wins_n) / (losses_sum / losses_n)
                f = max(0.0, w - (1 - w) / payoff) * cfg.kelly_fraction
                return eq * min(f, cfg.kelly_cap)
            if not kelly_warned:
                event(i, "kelly_warmup")
                kelly_warned = True
            return eq * min(cfg.position_size, cfg.kelly_cap)
        return eq * cfg.position_size

    for i in range(n):
        # ------------------------------------------------------------ 1. open
        for d in (1, -1):
            if exit_flag[d]:
                for lot in [l for l in lots if l.dir == d]:
                    close_lot(lot, lot.qty, o[i], i, "Signal")
                exit_flag[d] = False
        for lot in [l for l in lots if l.time_exit]:
            close_lot(lot, lot.qty, o[i], i, "Time stop")

        keep: list[dict] = []
        for order in pending:
            d = order["dir"]
            level = order["level"]
            raw = None
            if order["kind"] == "market":
                raw = o[i]
            elif order["kind"] == "limit":
                if d == 1:
                    raw = o[i] if o[i] <= level else (level if lo[i] <= level else None)
                else:
                    raw = o[i] if o[i] >= level else (level if h[i] >= level else None)
            else:  # stop
                if d == 1:
                    raw = o[i] if o[i] >= level else (level if h[i] >= level else None)
                else:
                    raw = o[i] if o[i] <= level else (level if lo[i] <= level else None)
            if raw is None:
                if i < order["expires"]:
                    keep.append(order)
                continue
            if any(l.dir == -d for l in lots) or sum(1 for l in lots if l.dir == d) >= cfg.max_entries:
                continue
            sig = order["signal"]
            a = atr[sig]
            stop_dist = None
            if cfg.stop_atr and not math.isnan(a):
                stop_dist = cfg.stop_atr * a
            elif cfg.stop_loss:
                stop_dist = cfg.stop_loss * raw
            eq = cash + sum(l.dir * l.qty * raw for l in lots)
            notional = target_notional(eq, sig, raw, stop_dist, i) * size_factor
            gross = sum(l.qty * raw for l in lots)
            notional = min(notional, max(0.0, eq * cfg.max_leverage - gross))
            is_maker = order["kind"] == "limit"
            px = fill_price(raw, d, i)
            rate = maker if is_maker else taker
            qty = notional / (px * (1.0 + rate)) if px > 0 else 0.0
            if qty <= 0 or notional <= 0:
                continue
            f = fee(qty * px, is_maker)
            cash -= d * qty * px + f
            sl = raw - d * stop_dist if stop_dist else None
            tp = raw * (1 + d * cfg.take_profit) if cfg.take_profit else None
            tp1 = None
            if cfg.scale_out_trigger_r and stop_dist:
                tp1 = raw + d * cfg.scale_out_trigger_r * stop_dist
            elif cfg.scale_out_trigger:
                tp1 = raw * (1 + d * cfg.scale_out_trigger)
            lots.append(
                _Lot(
                    id=next_id, dir=d, qty=qty, qty0=qty, ref=raw, fill=px, entry_fee=f, entry_idx=i, signal_idx=sig,
                    sl=sl, tp=tp, tp1=tp1, trail=None, best=raw, be_done=False, tp1_done=False, risk_unit=stop_dist,
                    mae=0.0, mfe=0.0, financing=0.0, proceeds=0.0, exit_fees=0.0, exit_qty=0.0, partials=0,
                    time_exit=False, equity_at_entry=eq,
                )
            )
            next_id += 1
        pending = keep

        # ------------------------------------------------------- 2. intrabar
        for lot in list(lots):
            d = lot.dir
            first = lot.entry_idx == i
            # excursions of this bar; clamped to the fill if the trade exits here
            bar_mae = ((lo[i] if d == 1 else h[i]) / lot.ref - 1.0) * d
            bar_mfe = ((h[i] if d == 1 else lo[i]) / lot.ref - 1.0) * d
            stops = [x for x in (lot.sl, lot.trail) if x is not None]
            stop = (max(stops) if d == 1 else min(stops)) if stops else None
            trail_binding = stop is not None and lot.trail is not None and stop == lot.trail and (lot.sl is None or lot.trail != lot.sl)
            stop_reason = "Trailing stop" if trail_binding else ("Break-even" if lot.be_done and stop == lot.sl else "Stop-Loss")
            hit = None
            stop_after = False  # targets fill first in this bar, then the remainder may stop out
            if stop is not None and not first and (o[i] - stop) * d <= 0:
                hit = (o[i], stop_reason)
            elif lot.tp is not None and not first and (o[i] - lot.tp) * d >= 0:
                hit = (o[i], "Take-Profit")
            elif stop is not None and ((lo[i] if d == 1 else h[i]) - stop) * d <= 0:
                tp1_pending = lot.tp1 is not None and not lot.tp1_done
                fav = lot.tp1 if tp1_pending else lot.tp
                fav_touch = fav is not None and ((h[i] if d == 1 else lo[i]) - fav) * d >= 0
                if not fav_touch:
                    hit = (stop, stop_reason)
                else:
                    if tp1_pending and not first and (o[i] - fav) * d >= 0:
                        outcome = TARGET_FIRST  # opened beyond TP1: it filled at the open, before the stop
                    else:
                        nxt = int(ts[i + 1]) if i + 1 < n else None
                        outcome = decide(stats, resolver, int(ts[i]), nxt, stop, fav, d)
                    if outcome == STOP_FIRST:
                        hit = (stop, stop_reason)
                    else:
                        stop_after = True
            if hit is not None:
                excursion = (hit[0] / lot.ref - 1.0) * d
                if hit[1] == "Take-Profit":
                    bar_mfe = min(bar_mfe, excursion)
                else:
                    bar_mae = max(bar_mae, excursion)
                lot.mae = min(lot.mae, bar_mae)
                lot.mfe = max(lot.mfe, bar_mfe)
                close_lot(lot, lot.qty, hit[0], i, hit[1])
                continue
            lot.mae = min(lot.mae, bar_mae)
            lot.mfe = max(lot.mfe, bar_mfe)
            if lot.tp1 is not None and not lot.tp1_done and ((h[i] if d == 1 else lo[i]) - lot.tp1) * d >= 0:
                raw1 = o[i] if (not first and (o[i] - lot.tp1) * d >= 0) else lot.tp1
                close_lot(lot, lot.qty0 * cfg.scale_out_fraction, raw1, i, "TP1", partial=True)
                lot.tp1_done = True
                if lot.qty <= 1e-12:
                    close_lot(lot, 0.0, raw1, i, "TP1")
                    continue
            if lot.tp is not None and ((h[i] if d == 1 else lo[i]) - lot.tp) * d >= 0:
                close_lot(lot, lot.qty, lot.tp, i, "Take-Profit")
                continue
            if stop_after and lot in lots:
                lot.mae = min(lot.mae, (stop / lot.ref - 1.0) * d)
                close_lot(lot, lot.qty, stop, i, stop_reason)

        # ----------------------------------------------------------- 3. close
        if i > 0 and lots and (cfg.borrow_rate or cfg.funding_rate):
            dt = max(0.0, (ts[i] - ts[i - 1]) / SECONDS_PER_YEAR)
            for lot in lots:
                rate = cfg.funding_rate if lot.dir == 1 else (cfg.borrow_rate - cfg.funding_rate)
                cost = lot.qty * c[i] * rate * dt
                cash -= cost
                lot.financing += cost

        eq_close = mark(c, i)
        equity[i] = eq_close
        position[i] = sum(l.dir * l.qty for l in lots)

        # trailing / break-even levels for the next bar
        for lot in lots:
            d = lot.dir
            lot.best = max(lot.best, h[i]) if d == 1 else min(lot.best, lo[i])
            dist = None
            if cfg.trailing_atr and not math.isnan(atr[i]):
                dist = cfg.trailing_atr * atr[i]
            elif cfg.trailing_stop:
                dist = cfg.trailing_stop * lot.best
            if dist is not None:
                level = lot.best - d * dist
                if lot.trail is None or (level - lot.trail) * d > 0:
                    lot.trail = level
            if not lot.be_done and (cfg.breakeven_trigger or cfg.breakeven_trigger_r):
                gain = (lot.best - lot.ref) * d
                trigger = (cfg.breakeven_trigger_r * lot.risk_unit) if (cfg.breakeven_trigger_r and lot.risk_unit) else (
                    cfg.breakeven_trigger * lot.ref if cfg.breakeven_trigger else None
                )
                if trigger is not None and gain >= trigger:
                    be = lot.fill * (1 + d * 2 * taker) if cfg.breakeven_with_costs else lot.ref
                    if lot.sl is None or (be - lot.sl) * d > 0:
                        lot.sl = be
                    lot.be_done = True
            if cfg.time_stop_bars and i - lot.entry_idx >= cfg.time_stop_bars:
                if (c[i] / lot.ref - 1.0) * d < cfg.time_stop_min_return:
                    lot.time_exit = True

        # circuit breakers
        if days[i] != current_day:
            current_day = days[i]
            day_start_equity = equity[i - 1] if i > 0 else eq_close
        if cfg.daily_loss_limit and blocked_day != current_day and eq_close / day_start_equity - 1.0 <= -cfg.daily_loss_limit:
            blocked_day = current_day
            event(i, "daily_loss", loss=eq_close / day_start_equity - 1.0)
        peak = max(peak, eq_close)
        dd = eq_close / peak - 1.0
        if cfg.max_dd_limit:
            if cfg.dd_action == "reduce":
                if size_factor == 1.0 and dd <= -cfg.max_dd_limit:
                    size_factor = 0.5
                    event(i, "dd_reduce_on", drawdown=dd)
                elif size_factor < 1.0 and dd > -cfg.max_dd_limit / 2:
                    size_factor = 1.0
                    event(i, "dd_reduce_off", drawdown=dd)
            elif dd <= -cfg.max_dd_limit and i >= pause_until:
                pause_until = i + int(cfg.dd_pause_bars)
                peak = eq_close  # measure a fresh drawdown after the pause
                event(i, "dd_pause", drawdown=dd, bars=int(cfg.dd_pause_bars))

        if i == n - 1:
            break

        # ------------------------------------------------- 4. signals (close)
        has_long = any(l.dir == 1 for l in lots)
        has_short = any(l.dir == -1 for l in lots)
        if has_long and (lx[i] or (allow_short_dir and se[i] and cfg.direction == "both")):
            exit_flag[1] = True
        if has_short and (sx[i] or (allow_long_dir and le[i] and cfg.direction == "both")):
            exit_flag[-1] = True

        blocked = i < pause_until or blocked_day == current_day or i < cooldown_until
        for d, sig_arr, allowed, filt in ((1, le, allow_long_dir, filt_long), (-1, se, allow_short_dir, filt_short)):
            if not allowed or not sig_arr[i] or blocked or not filt[i]:
                continue
            open_same = sum(1 for l in lots if l.dir == d)
            queued = sum(1 for p in pending if p["dir"] == d)
            if open_same + queued >= cfg.max_entries:
                continue
            if cfg.order_type == "limit":
                level = c[i] * (1 - d * cfg.order_offset)
            elif cfg.order_type == "stop":
                level = c[i] * (1 + d * cfg.order_offset)
            else:
                level = c[i]
            valid = max(1, int(cfg.order_valid_bars)) if cfg.order_type != "market" else 1
            pending.append({"dir": d, "kind": cfg.order_type, "level": level, "signal": i, "expires": i + valid})

    # ------------------------------------------------------------ end of data
    if n:
        for lot in list(lots):
            close_lot(lot, lot.qty, c[n - 1], n - 1, "End of data")
        equity[n - 1] = cash
        position[n - 1] = 0.0

    trades.sort(key=lambda t: (t.entry_index, t.id))
    for k, t in enumerate(trades, start=1):
        t.id = k
    benchmark = float(cfg.initial_capital) * c / c[0] if n else np.array([])
    return SimulationResult(
        equity=pd.Series(equity, index=index, name="equity"),
        position=pd.Series(position, index=index, name="position"),
        trades=trades,
        benchmark=pd.Series(benchmark, index=index, name="benchmark"),
        events=events,
        intrabar=stats,
    )
