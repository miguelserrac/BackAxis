//! Bar-by-bar simulator of the full order and risk model.
//!
//! Timeline of every bar `i`:
//!
//! 1. **Open**: queued exits fill at the open, then queued entries: market orders at the open,
//!    limit and stop orders when the bar trades through their level.
//! 2. **Intrabar**: protective levels known at the close of `i - 1` are checked against the range.
//!    Gaps fill at the open; the intrabar policy orders a stop and a target in the same bar.
//! 3. **Close**: financing accrues, equity is marked, trailing and break-even levels move for the
//!    next bar, circuit breakers are evaluated and new signals queue orders for `i + 1`.

use serde_json::{json, Map, Value};

use super::config::SlippageMode;
use super::intrabar::{Bar, Touch};
use super::{active, benchmark, pmax, pmin};
use super::{
    DdAction, Direction, EngineConfig, IntrabarStats, OrderType, SignalSet, Simulation, Sizing, SubBarResolver, Trade,
};
use crate::calendar;
use crate::frame::Frame;
use crate::indicators as ind;
use crate::num::py_round;

const SECONDS_PER_YEAR: f64 = 365.25 * 24.0 * 3600.0;

struct Lot {
    id: usize,
    dir: f64,
    qty: f64,
    qty0: f64,
    /// Price before costs, reference of the protective levels.
    reference: f64,
    fill: f64,
    entry_fee: f64,
    entry_idx: usize,
    signal_idx: usize,
    sl: Option<f64>,
    tp: Option<f64>,
    tp1: Option<f64>,
    trail: Option<f64>,
    best: f64,
    be_done: bool,
    tp1_done: bool,
    risk_unit: Option<f64>,
    mae: f64,
    mfe: f64,
    financing: f64,
    proceeds: f64,
    exit_fees: f64,
    exit_qty: f64,
    partials: usize,
    time_exit: bool,
    equity_at_entry: f64,
}

impl Lot {
    /// Favourable move from the entry to `price`, as a fraction of the entry.
    fn excursion(&self, price: f64) -> f64 {
        (price / self.reference - 1.0) * self.dir
    }

    /// Counts a price reached while the lot was open. Missing prices are ignored.
    fn reach(&mut self, price: f64) {
        let x = self.excursion(price);
        self.mae = pmin(self.mae, x);
        self.mfe = pmax(self.mfe, x);
    }
}

struct Order {
    dir: f64,
    level: f64,
    signal: usize,
    expires: i64,
}

/// Account state and everything a closing trade can change.
struct Account<'a> {
    df: &'a Frame,
    cfg: &'a EngineConfig,
    atr: &'a [f64],
    cash: f64,
    lots: Vec<Lot>,
    trades: Vec<Trade>,
    events: Vec<Map<String, Value>>,
    cooldown_until: i64,
    pause_until: i64,
    consec_losses: i64,
    wins: (f64, i64),
    losses: (f64, i64),
    kelly_warned: bool,
    risk_warned: bool,
}

impl Account<'_> {
    fn event(&mut self, i: usize, kind: &str, data: Value) {
        let mut ev = Map::new();
        ev.insert("index".into(), json!(i));
        ev.insert("time".into(), json!(self.df.ts[i]));
        ev.insert("kind".into(), json!(kind));
        if let Value::Object(m) = data {
            ev.extend(m);
        }
        self.events.push(ev);
    }

    fn fill_price(&self, raw: f64, side: f64, i: usize) -> f64 {
        let mut slip = self.cfg.slippage;
        // The range of the execution bar is unknown when the order fills.
        let atr = if i > 0 { self.atr[i - 1] } else { f64::NAN };
        if self.cfg.slippage_mode == SlippageMode::Atr && !atr.is_nan() && raw > 0.0 {
            slip = self.cfg.slippage_atr * atr / raw;
        }
        raw * (1.0 + side * (self.cfg.spread / 2.0 + slip))
    }

    fn fee(&self, notional: f64, maker: bool) -> f64 {
        if notional > 0.0 {
            pmax(self.cfg.min_commission, notional * if maker { self.cfg.maker() } else { self.cfg.commission })
        } else {
            0.0
        }
    }

    fn has(&self, dir: f64) -> bool {
        self.lots.iter().any(|l| l.dir == dir)
    }

    fn count(&self, dir: f64) -> usize {
        self.lots.iter().filter(|l| l.dir == dir).count()
    }

    /// Cash plus the open lots at `price`.
    fn mark(&self, price: f64) -> f64 {
        self.cash + self.lots.iter().fold(0.0, |s, l| s + l.dir * l.qty * price)
    }

    /// Closes `qty` of the lot at position `k`; the lot becomes a trade once it is empty.
    fn close(&mut self, k: usize, qty: f64, raw: f64, i: usize, reason: &'static str, partial: bool) {
        self.lots[k].reach(raw);
        let dir = self.lots[k].dir;
        let qty = pmin(qty, self.lots[k].qty);
        let px = self.fill_price(raw, -dir, i);
        let notional = qty * px;
        let f = self.fee(notional, false);
        self.cash += dir * notional - f;
        let lot = &mut self.lots[k];
        lot.qty -= qty;
        lot.proceeds += notional;
        lot.exit_fees += f;
        lot.exit_qty += qty;
        if partial {
            lot.partials += 1;
            return;
        }
        if lot.qty > 1e-12 {
            return;
        }
        let lot = self.lots.remove(k);
        let entry_cost = lot.qty0 * lot.fill;
        let gross = lot.dir * (lot.proceeds - entry_cost);
        let pnl = gross - lot.entry_fee - lot.exit_fees - lot.financing;
        let risk_total = active(lot.risk_unit).map(|r| r * lot.qty0);
        self.trades.push(Trade {
            id: lot.id,
            entry_index: lot.entry_idx,
            exit_index: i,
            signal_index: lot.signal_idx,
            entry_time: self.df.ts[lot.entry_idx],
            exit_time: self.df.ts[i],
            entry_price: lot.fill,
            exit_price: if lot.exit_qty != 0.0 { lot.proceeds / lot.exit_qty } else { px },
            shares: lot.qty0,
            entry_fee: lot.entry_fee,
            exit_fee: lot.exit_fees,
            pnl,
            return_pct: if entry_cost != 0.0 { pnl / (entry_cost + lot.entry_fee) } else { 0.0 },
            bars_held: i - lot.entry_idx,
            exit_reason: reason,
            direction: if lot.dir > 0.0 { 1 } else { -1 },
            mae: pmin(0.0, lot.mae),
            mfe: pmax(0.0, lot.mfe),
            r_multiple: active(risk_total).map(|r| pnl / r),
            financing: lot.financing,
            partial_exits: lot.partials,
            initial_stop: lot.risk_unit.map(|r| if r == 0.0 { r } else { lot.reference - lot.dir * r }),
            initial_target: lot.tp,
            equity_at_entry: lot.equity_at_entry,
        });
        if pnl > 0.0 {
            self.wins = (self.wins.0 + pnl, self.wins.1 + 1);
            self.consec_losses = 0;
        } else {
            self.losses = (self.losses.0 - pnl, self.losses.1 + 1);
            self.consec_losses += 1;
            if self.cfg.max_consecutive_losses.is_some_and(|m| m != 0 && self.consec_losses >= m) {
                let bars = self.cfg.loss_pause_bars;
                self.pause_until = self.pause_until.max(i as i64 + bars);
                self.event(i, "loss_streak", json!({"losses": self.consec_losses, "bars": bars}));
                self.consec_losses = 0;
            }
        }
        if reason == "Stop-Loss" && self.cfg.cooldown_bars > 0 {
            self.cooldown_until = i as i64 + self.cfg.cooldown_bars;
        }
    }

    fn close_all(&mut self, i: usize, raw: f64, reason: &'static str, which: impl Fn(&Lot) -> bool) {
        let mut k = 0;
        while k < self.lots.len() {
            if which(&self.lots[k]) {
                let qty = self.lots[k].qty;
                let id = self.lots[k].id;
                self.close(k, qty, raw, i, reason, false);
                if self.lots.get(k).is_some_and(|l| l.id == id) {
                    k += 1; // a missing price leaves the lot open
                }
            } else {
                k += 1;
            }
        }
    }

    fn target_notional(&mut self, eq: f64, vol: f64, reference: f64, stop_dist: Option<f64>, i: usize) -> f64 {
        let cfg = self.cfg;
        match cfg.sizing {
            Sizing::Risk => {
                if let Some(d) = stop_dist.filter(|d| *d > 0.0) {
                    return eq * cfg.risk_per_trade / d * reference;
                }
                if !self.risk_warned {
                    self.event(i, "risk_no_stop", json!({}));
                    self.risk_warned = true;
                }
                eq * cfg.position_size
            }
            Sizing::Fixed => cfg.fixed_amount,
            Sizing::VolTarget => {
                if vol.is_nan() || vol <= 0.0 {
                    0.0
                } else {
                    eq * cfg.vol_target / vol
                }
            }
            Sizing::Kelly => {
                let closed = self.wins.1 + self.losses.1;
                if closed >= 10 && self.wins.1 > 0 && self.losses.1 > 0 {
                    let w = self.wins.1 as f64 / closed as f64;
                    let payoff = (self.wins.0 / self.wins.1 as f64) / (self.losses.0 / self.losses.1 as f64);
                    let f = pmax(0.0, w - (1.0 - w) / payoff) * cfg.kelly_fraction;
                    return eq * pmin(f, cfg.kelly_cap);
                }
                if !self.kelly_warned {
                    self.event(i, "kelly_warmup", json!({}));
                    self.kelly_warned = true;
                }
                eq * pmin(cfg.position_size, cfg.kelly_cap)
            }
            Sizing::Percent => eq * cfg.position_size,
        }
    }
}

/// Entry filters evaluated at the signal bar, for longs and shorts.
fn filters(df: &Frame, cfg: &EngineConfig, atr: &[f64]) -> [Vec<bool>; 2] {
    let n = df.len();
    let c = &df.close;
    let mut long = vec![true; n];
    if let Some(m) = cfg.adx_min.filter(|m| *m != 0.0) {
        let [a, _, _] = ind::adx(&df.high, &df.low, c, cfg.adx_period);
        for i in 0..n {
            long[i] &= (if a[i].is_nan() { -1.0 } else { a[i] }) >= m;
        }
    }
    if cfg.atr_pct_min.is_some() || cfg.atr_pct_max.is_some() {
        for i in 0..n {
            let p = atr[i] / c[i];
            long[i] &= !p.is_nan() && cfg.atr_pct_min.is_none_or(|m| p >= m) && cfg.atr_pct_max.is_none_or(|m| p <= m);
        }
    }
    // The session of the execution bar (i + 1) is known in advance.
    let session = |t: i64| -> bool {
        let (wd, hr) = match cfg.session_tz {
            Some(tz) => calendar::local_clock(t, tz),
            None => (calendar::weekday(t), calendar::hour(t)),
        };
        if cfg.weekdays.as_ref().is_some_and(|w| !w.contains(&wd)) {
            return false;
        }
        if cfg.hour_start.is_none() && cfg.hour_end.is_none() {
            return true;
        }
        let (hs, he) = (cfg.hour_start.unwrap_or(0), cfg.hour_end.unwrap_or(24));
        if hs <= he {
            hr >= hs && hr < he
        } else {
            hr >= hs || hr < he
        }
    };
    let filtered = cfg.weekdays.is_some() || cfg.hour_start.is_some() || cfg.hour_end.is_some();
    for (i, ok) in long.iter_mut().enumerate() {
        *ok &= i + 1 < n && (!filtered || session(df.ts[i + 1]));
    }
    let mut short = long.clone();
    if let Some(p) = cfg.trend_filter_ema.filter(|p| *p != 0) {
        let e = ind::ema(c, p);
        for i in 0..n {
            long[i] &= c[i] - e[i] > 0.0;
            short[i] &= e[i] - c[i] > 0.0;
        }
    }
    [long, short]
}

pub fn simulate(
    df: &Frame,
    signals: SignalSet<'_>,
    cfg: &EngineConfig,
    resolver: Option<&SubBarResolver>,
) -> Simulation {
    let n = df.len();
    let mut stats = IntrabarStats::new(cfg.intrabar_policy);
    if n == 0 {
        return Simulation { intrabar: stats, ..Simulation::default() };
    }
    let (o, h, l, c) = (&df.open, &df.high, &df.low, &df.close);
    let none = vec![false; n];
    let (le, lx) = (signals.entries, signals.exits);
    let se = signals.short_entries.unwrap_or(&none);
    let sx = signals.short_exits.unwrap_or(&none);
    let both = cfg.direction == Direction::Both;

    let needs_atr = cfg.slippage_mode == SlippageMode::Atr
        || active(cfg.stop_atr).is_some()
        || active(cfg.trailing_atr).is_some()
        || cfg.atr_pct_min.is_some()
        || cfg.atr_pct_max.is_some();
    let atr = if needs_atr { ind::atr(h, l, c, cfg.atr_period) } else { vec![f64::NAN; n] };
    let vol = if cfg.sizing == Sizing::VolTarget {
        let k = pmax(cfg.periods_per_year, 1.0).sqrt();
        ind::rolling_vol(c, cfg.vol_lookback).iter().map(|v| v * k).collect()
    } else {
        vec![f64::NAN; n]
    };
    let [filt_long, filt_short] = filters(df, cfg, &atr);

    let mut acc = Account {
        df,
        cfg,
        atr: &atr,
        cash: cfg.initial_capital,
        lots: vec![],
        trades: vec![],
        events: vec![],
        cooldown_until: -1,
        pause_until: -1,
        consec_losses: 0,
        wins: (0.0, 0),
        losses: (0.0, 0),
        kelly_warned: false,
        risk_warned: false,
    };
    let mut pending: Vec<Order> = vec![];
    let (mut exit_long, mut exit_short) = (false, false);
    let mut equity = vec![0.0; n];
    let mut position = vec![0.0; n];
    let mut next_id = 1;
    let mut blocked_day = None;
    let mut current_day = calendar::day(df.ts[0]);
    let mut day_start_equity = acc.cash;
    let mut peak = acc.cash;
    let mut size_factor = 1.0;

    for i in 0..n {
        let bar = i as i64;
        // ---------------------------------------------------------------- 1. open
        // Without a price, the exits wait for the next open that has one.
        if !o[i].is_nan() {
            if std::mem::take(&mut exit_long) {
                acc.close_all(i, o[i], "Signal", |l| l.dir > 0.0);
            }
            if std::mem::take(&mut exit_short) {
                acc.close_all(i, o[i], "Signal", |l| l.dir < 0.0);
            }
            acc.close_all(i, o[i], "Time stop", |l| l.time_exit);
        }

        let mut keep = vec![];
        for order in std::mem::take(&mut pending) {
            let (d, level) = (order.dir, order.level);
            let long = d > 0.0;
            // Better than the level at the open, or the level itself when the bar trades through it.
            let below = || if o[i] <= level { Some(o[i]) } else { (l[i] <= level).then_some(level) };
            let above = || if o[i] >= level { Some(o[i]) } else { (h[i] >= level).then_some(level) };
            let raw = match cfg.order_type {
                OrderType::Market => Some(o[i]),
                OrderType::Limit => {
                    if long {
                        below()
                    } else {
                        above()
                    }
                }
                OrderType::Stop => {
                    if long {
                        above()
                    } else {
                        below()
                    }
                }
            };
            let Some(raw) = raw else {
                if bar < order.expires {
                    keep.push(order);
                }
                continue;
            };
            if acc.has(-d) || acc.count(d) >= cfg.max_entries {
                continue;
            }
            let sig = order.signal;
            let stop_dist = match active(cfg.stop_atr) {
                Some(m) if !atr[sig].is_nan() => Some(m * atr[sig]),
                _ => active(cfg.stop_loss).map(|s| s * raw),
            };
            let eq = acc.mark(raw);
            let mut notional = acc.target_notional(eq, vol[sig], raw, stop_dist, i) * size_factor;
            let gross = acc.lots.iter().fold(0.0, |s, l| s + l.qty * raw);
            notional = pmin(notional, pmax(0.0, eq * cfg.max_leverage - gross));
            let maker = cfg.order_type == OrderType::Limit;
            let px = acc.fill_price(raw, d, i);
            let rate = if maker { cfg.maker() } else { cfg.commission };
            let qty = if px > 0.0 { notional / (px * (1.0 + rate)) } else { 0.0 };
            if qty <= 0.0 || notional <= 0.0 {
                continue;
            }
            let f = acc.fee(qty * px, maker);
            acc.cash -= d * qty * px + f;
            let tp1 = match (active(cfg.scale_out_trigger_r), active(stop_dist)) {
                (Some(r), Some(sd)) => Some(raw + d * r * sd),
                _ => active(cfg.scale_out_trigger).map(|t| raw * (1.0 + d * t)),
            };
            acc.lots.push(Lot {
                id: next_id,
                dir: d,
                qty,
                qty0: qty,
                reference: raw,
                fill: px,
                entry_fee: f,
                entry_idx: i,
                signal_idx: sig,
                sl: active(stop_dist).map(|s| raw - d * s),
                tp: active(cfg.take_profit).map(|t| raw * (1.0 + d * t)),
                tp1,
                trail: None,
                best: raw,
                be_done: false,
                tp1_done: false,
                risk_unit: stop_dist,
                mae: 0.0,
                mfe: 0.0,
                financing: 0.0,
                proceeds: 0.0,
                exit_fees: 0.0,
                exit_qty: 0.0,
                partials: 0,
                time_exit: false,
                equity_at_entry: eq,
            });
            next_id += 1;
        }
        pending = keep;

        // ------------------------------------------------------------ 2. intrabar
        let ids: Vec<usize> = acc.lots.iter().map(|l| l.id).collect();
        for id in ids {
            let Some(k) = acc.lots.iter().position(|l| l.id == id) else { continue };
            let lot = &mut acc.lots[k];
            let d = lot.dir;
            let long = d > 0.0;
            let first = lot.entry_idx == i;
            // Prices at the unfavourable and the favourable end of the bar.
            let (adverse, favourable) = if long { (l[i], h[i]) } else { (h[i], l[i]) };
            let stop = match (lot.sl, lot.trail) {
                (Some(a), Some(b)) => Some(if long { pmax(a, b) } else { pmin(a, b) }),
                (a, b) => a.or(b),
            };
            let trailing = stop.is_some() && lot.trail.is_some() && stop == lot.trail && lot.trail != lot.sl;
            let stop_reason = if trailing {
                "Trailing stop"
            } else if lot.be_done && stop == lot.sl {
                "Break-even"
            } else {
                "Stop-Loss"
            };
            let mut hit = None;
            let mut at_open = false;
            // Targets fill first in this bar, then the remainder may stop out.
            let mut stop_after = false;
            if stop.is_some_and(|s| !first && (o[i] - s) * d <= 0.0) {
                (hit, at_open) = (Some((o[i], stop_reason)), true);
            } else if lot.tp.is_some_and(|t| !first && (o[i] - t) * d >= 0.0) {
                (hit, at_open) = (Some((o[i], "Take-Profit")), true);
            } else if let Some(s) = stop.filter(|s| (adverse - s) * d <= 0.0) {
                let tp1_pending = lot.tp1.is_some() && !lot.tp1_done;
                let fav = if tp1_pending { lot.tp1 } else { lot.tp };
                match fav.filter(|f| (favourable - f) * d >= 0.0) {
                    None => hit = Some((s, stop_reason)),
                    Some(f) => {
                        // Opened beyond TP1: it filled at the open, before the stop.
                        let outcome = if tp1_pending && !first && (o[i] - f) * d >= 0.0 {
                            Touch::Target
                        } else {
                            stats.decide(resolver, Bar::at(&df.ts, i), s, f, long)
                        };
                        match outcome {
                            Touch::Stop => hit = Some((s, stop_reason)),
                            Touch::Target => stop_after = true,
                        }
                    }
                }
            }
            // The lot sees the range of the bar up to the levels that close it, and none of it when
            // it leaves at the open.
            if !at_open {
                let gapped = |level: f64| !first && (o[i] - level) * d >= 0.0;
                let closes = hit.is_some() || lot.qty0 * cfg.scale_out_fraction >= lot.qty - 1e-12;
                let tp1 = lot.tp1.filter(|_| !lot.tp1_done && closes).map(|t| if gapped(t) { o[i] } else { t });
                let nearest = |price: f64, level: Option<f64>| match level {
                    Some(level) if (price - level) * d > 0.0 => level,
                    _ => price,
                };
                let best = nearest(nearest(favourable, lot.tp), tp1);
                let worst = stop.filter(|s| (adverse - s) * d < 0.0).unwrap_or(adverse);
                lot.reach(worst);
                lot.reach(best);
            }
            if let Some((raw, reason)) = hit {
                let qty = lot.qty;
                acc.close(k, qty, raw, i, reason, false);
                continue;
            }
            if let Some(tp1) = lot.tp1.filter(|t| !lot.tp1_done && (favourable - t) * d >= 0.0) {
                let raw1 = if !first && (o[i] - tp1) * d >= 0.0 { o[i] } else { tp1 };
                let part = lot.qty0 * cfg.scale_out_fraction;
                acc.close(k, part, raw1, i, "TP1", true);
                acc.lots[k].tp1_done = true;
                if acc.lots[k].qty <= 1e-12 {
                    acc.close(k, 0.0, raw1, i, "TP1", false);
                    continue;
                }
            }
            let lot = &acc.lots[k];
            if let Some(tp) = lot.tp.filter(|t| (favourable - t) * d >= 0.0) {
                let qty = lot.qty;
                acc.close(k, qty, tp, i, "Take-Profit", false);
                continue;
            }
            if let (true, Some(s)) = (stop_after, stop) {
                let qty = lot.qty;
                acc.close(k, qty, s, i, stop_reason, false);
            }
        }

        // --------------------------------------------------------------- 3. close
        if i > 0 && !acc.lots.is_empty() && (cfg.borrow_rate != 0.0 || cfg.funding_rate != 0.0) {
            let dt = pmax(0.0, (df.ts[i] - df.ts[i - 1]) as f64 / SECONDS_PER_YEAR);
            for lot in &mut acc.lots {
                let rate = if lot.dir > 0.0 { cfg.funding_rate } else { cfg.borrow_rate - cfg.funding_rate };
                let cost = lot.qty * c[i] * rate * dt;
                acc.cash -= cost;
                lot.financing += cost;
            }
        }
        let eq_close = acc.mark(c[i]);
        equity[i] = eq_close;
        position[i] = acc.lots.iter().fold(0.0, |s, l| s + l.dir * l.qty);

        // Trailing and break-even levels for the next bar.
        for lot in &mut acc.lots {
            let d = lot.dir;
            lot.best = if d > 0.0 { pmax(lot.best, h[i]) } else { pmin(lot.best, l[i]) };
            let dist = match active(cfg.trailing_atr) {
                Some(m) if !atr[i].is_nan() => Some(m * atr[i]),
                _ => active(cfg.trailing_stop).map(|t| t * lot.best),
            };
            if let Some(dist) = dist {
                let level = lot.best - d * dist;
                if lot.trail.is_none_or(|t| (level - t) * d > 0.0) {
                    lot.trail = Some(level);
                }
            }
            if !lot.be_done {
                let gain = (lot.best - lot.reference) * d;
                let trigger = match (active(cfg.breakeven_trigger_r), active(lot.risk_unit)) {
                    (Some(r), Some(u)) => Some(r * u),
                    _ => active(cfg.breakeven_trigger).map(|t| t * lot.reference),
                };
                if trigger.is_some_and(|t| gain >= t) {
                    let be = if cfg.breakeven_with_costs {
                        lot.fill * (1.0 + d * 2.0 * cfg.commission)
                    } else {
                        lot.reference
                    };
                    if lot.sl.is_none_or(|s| (be - s) * d > 0.0) {
                        lot.sl = Some(be);
                    }
                    lot.be_done = true;
                }
            }
            if cfg.time_stop_bars.is_some_and(|b| b != 0 && (i - lot.entry_idx) as i64 >= b)
                && (c[i] / lot.reference - 1.0) * d < cfg.time_stop_min_return
            {
                lot.time_exit = true;
            }
        }

        // Circuit breakers.
        let today = calendar::day(df.ts[i]);
        if today != current_day {
            current_day = today;
            day_start_equity = if i > 0 { equity[i - 1] } else { eq_close };
        }
        if let Some(limit) = active(cfg.daily_loss_limit) {
            let loss = eq_close / day_start_equity - 1.0;
            if blocked_day != Some(current_day) && loss <= -limit {
                blocked_day = Some(current_day);
                acc.event(i, "daily_loss", json!({"loss": py_round(loss, 6)}));
            }
        }
        peak = pmax(peak, eq_close);
        let dd = eq_close / peak - 1.0;
        if let Some(limit) = active(cfg.max_dd_limit) {
            let shown = py_round(dd, 6);
            if cfg.dd_action == DdAction::Reduce {
                if size_factor == 1.0 && dd <= -limit {
                    size_factor = 0.5;
                    acc.event(i, "dd_reduce_on", json!({"drawdown": shown}));
                } else if size_factor < 1.0 && dd > -limit / 2.0 {
                    size_factor = 1.0;
                    acc.event(i, "dd_reduce_off", json!({"drawdown": shown}));
                }
            } else if dd <= -limit && bar >= acc.pause_until {
                acc.pause_until = bar + cfg.dd_pause_bars;
                peak = eq_close; // measure a fresh drawdown after the pause
                acc.event(i, "dd_pause", json!({"drawdown": shown, "bars": cfg.dd_pause_bars}));
            }
        }
        if i == n - 1 {
            break;
        }

        // ------------------------------------------------------ 4. signals (close)
        exit_long |= acc.has(1.0) && (lx[i] || (both && se[i]));
        exit_short |= acc.has(-1.0) && (sx[i] || (both && le[i]));
        if bar < acc.pause_until || blocked_day == Some(current_day) || bar < acc.cooldown_until {
            continue;
        }
        let sides = [
            (1.0, cfg.direction.long() && le[i] && filt_long[i]),
            (-1.0, cfg.direction.short() && se[i] && filt_short[i]),
        ];
        for (d, wanted) in sides {
            let queued = pending.iter().filter(|p| p.dir == d).count();
            if !wanted || acc.count(d) + queued >= cfg.max_entries {
                continue;
            }
            let (level, valid) = match cfg.order_type {
                OrderType::Market => (c[i], 1),
                OrderType::Limit => (c[i] * (1.0 - d * cfg.order_offset), cfg.order_valid_bars.max(1)),
                OrderType::Stop => (c[i] * (1.0 + d * cfg.order_offset), cfg.order_valid_bars.max(1)),
            };
            pending.push(Order { dir: d, level, signal: i, expires: bar + valid });
        }
    }

    acc.close_all(n - 1, c[n - 1], "End of data", |_| true);
    equity[n - 1] = acc.cash;
    position[n - 1] = 0.0;

    let Account { mut trades, events, .. } = acc;
    trades.sort_by_key(|t| (t.entry_index, t.id));
    for (k, t) in trades.iter_mut().enumerate() {
        t.id = k + 1;
    }
    Simulation { equity, position, trades, benchmark: benchmark(df, cfg), events, intrabar: stats }
}
