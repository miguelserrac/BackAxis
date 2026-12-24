//! Rolling and exponentially weighted windows with the semantics (and the floating-point
//! operations) of pandas, so that comparisons on flat or tied series give the same answer.
//!
//! Infinite inputs count as missing, as in pandas.

const NAN: f64 = f64::NAN;
const INV_COND_TOL: f64 = f64::EPSILON * 1e3;

fn clean(x: f64) -> f64 {
    if x.is_infinite() {
        NAN
    } else {
        x
    }
}

#[derive(Default)]
struct Kahan {
    nobs: i64,
    sum: f64,
    comp_add: f64,
    comp_remove: f64,
    neg: i64,
    same: i64,
    prev: f64,
}

impl Kahan {
    fn add(&mut self, val: f64) {
        if val.is_nan() {
            return;
        }
        self.nobs += 1;
        let y = val - self.comp_add;
        let t = self.sum + y;
        self.comp_add = t - self.sum - y;
        self.sum = t;
        if val.is_sign_negative() {
            self.neg += 1;
        }
        if val == self.prev {
            self.same += 1;
        } else {
            self.same = 1;
        }
        self.prev = val;
    }

    fn remove(&mut self, val: f64) {
        if val.is_nan() {
            return;
        }
        self.nobs -= 1;
        let y = -val - self.comp_remove;
        let t = self.sum + y;
        self.comp_remove = t - self.sum - y;
        self.sum = t;
        if val.is_sign_negative() {
            self.neg -= 1;
        }
    }
}

fn kahan_roll(values: &[f64], window: usize, out: impl Fn(&Kahan) -> f64) -> Vec<f64> {
    let mut st = Kahan::default();
    let mut res = Vec::with_capacity(values.len());
    for i in 0..values.len() {
        let e = i + 1;
        let s = e.saturating_sub(window);
        if i == 0 || s >= i {
            st = Kahan { prev: values.get(s).map_or(NAN, |v| clean(*v)), ..Kahan::default() };
            for v in &values[s..e] {
                st.add(clean(*v));
            }
        } else {
            if i > window - 1 {
                st.remove(clean(values[s - 1]));
            }
            st.add(clean(values[i]));
        }
        res.push(out(&st));
    }
    res
}

/// `rolling(window, min_periods=window).sum()`.
pub fn sum(values: &[f64], window: usize) -> Vec<f64> {
    kahan_roll(values, window, |k| {
        if k.nobs >= window as i64 {
            if k.same >= k.nobs {
                k.prev * k.nobs as f64
            } else {
                k.sum
            }
        } else {
            NAN
        }
    })
}

/// `rolling(window, min_periods=window).mean()`.
pub fn mean(values: &[f64], window: usize) -> Vec<f64> {
    kahan_roll(values, window, |k| {
        if k.nobs < window as i64 || k.nobs <= 0 {
            return NAN;
        }
        let r = k.sum / k.nobs as f64;
        if k.same >= k.nobs {
            k.prev
        } else if (k.neg == 0 && r < 0.0) || (k.neg == k.nobs && r > 0.0) {
            0.0
        } else {
            r
        }
    })
}

#[derive(Default)]
struct Welford {
    nobs: f64,
    mean: f64,
    ssq: f64,
    comp_add: f64,
    comp_remove: f64,
    unstable: bool,
}

impl Welford {
    fn add(&mut self, val: f64) {
        if val.is_nan() {
            return;
        }
        let prev_m2 = self.ssq;
        self.nobs += 1.0;
        let prev_mean = self.mean - self.comp_add;
        let y = val - self.comp_add;
        let t = y - self.mean;
        self.comp_add = t + self.mean - y;
        self.mean += t / self.nobs;
        self.ssq += (val - prev_mean) * (val - self.mean);
        if prev_m2 * INV_COND_TOL > self.ssq {
            self.unstable = true;
        }
    }

    fn remove(&mut self, val: f64) {
        if val.is_nan() {
            return;
        }
        let prev_m2 = self.ssq;
        self.nobs -= 1.0;
        if self.nobs != 0.0 {
            let prev_mean = self.mean - self.comp_remove;
            let y = val - self.comp_remove;
            let t = y - self.mean;
            self.comp_remove = t + self.mean - y;
            self.mean -= t / self.nobs;
            self.ssq -= (val - prev_mean) * (val - self.mean);
            if prev_m2 * INV_COND_TOL > self.ssq {
                self.unstable = true;
            }
        } else {
            self.mean = 0.0;
            self.ssq = 0.0;
            self.unstable = false;
        }
    }
}

/// `rolling(window, min_periods=window).var(ddof)`.
pub fn var(values: &[f64], window: usize, ddof: usize) -> Vec<f64> {
    let mut w = Welford::default();
    let minp = window.max(1) as f64;
    let mut out = Vec::with_capacity(values.len());
    for i in 0..values.len() {
        let e = i + 1;
        let s = e.saturating_sub(window);
        let recompute = i == 0 || s >= i;
        if !recompute {
            if s > 0 {
                w.remove(clean(values[s - 1]));
            }
            w.add(clean(values[i]));
        }
        if recompute || w.unstable {
            w = Welford::default();
            for v in &values[s..e] {
                w.add(clean(*v));
            }
            w.unstable = false;
        }
        out.push(if w.nobs >= minp && w.nobs > ddof as f64 { w.ssq / (w.nobs - ddof as f64) } else { NAN });
    }
    out
}

/// `rolling(window, min_periods=window).std(ddof)`.
pub fn std(values: &[f64], window: usize, ddof: usize) -> Vec<f64> {
    var(values, window, ddof).into_iter().map(|v| if v < 0.0 { 0.0 } else { v.sqrt() }).collect()
}

fn extreme(values: &[f64], window: usize, max: bool) -> Vec<f64> {
    let mut q: std::collections::VecDeque<usize> = Default::default();
    let mut valid = 0usize;
    let mut out = Vec::with_capacity(values.len());
    for i in 0..values.len() {
        let v = clean(values[i]);
        if !v.is_nan() {
            valid += 1;
            while q.back().is_some_and(|&b| if max { v >= values[b] } else { v <= values[b] }) {
                q.pop_back();
            }
            q.push_back(i);
        }
        if i >= window && !clean(values[i - window]).is_nan() {
            valid -= 1;
        }
        while q.front().is_some_and(|&f| f + window <= i) {
            q.pop_front();
        }
        out.push(match q.front() {
            Some(&f) if valid >= window => values[f],
            _ => NAN,
        });
    }
    out
}

/// `rolling(window, min_periods=window).max()`.
pub fn max(values: &[f64], window: usize) -> Vec<f64> {
    extreme(values, window, true)
}

/// `rolling(window, min_periods=window).min()`.
pub fn min(values: &[f64], window: usize) -> Vec<f64> {
    extreme(values, window, false)
}

/// `rolling(window, min_periods).median()`.
pub fn median(values: &[f64], window: usize, min_periods: usize) -> Vec<f64> {
    let mut sorted: Vec<f64> = Vec::with_capacity(window + 1);
    let mut out = Vec::with_capacity(values.len());
    for i in 0..values.len() {
        let v = clean(values[i]);
        if !v.is_nan() {
            let p = sorted.partition_point(|x| *x < v);
            sorted.insert(p, v);
        }
        if i >= window {
            let old = clean(values[i - window]);
            if !old.is_nan() {
                let p = sorted.partition_point(|x| *x < old);
                sorted.remove(p);
            }
        }
        let n = sorted.len();
        out.push(if n < min_periods.max(1) {
            NAN
        } else if n % 2 == 1 {
            sorted[n / 2]
        } else {
            (sorted[n / 2 - 1] + sorted[n / 2]) / 2.0
        });
    }
    out
}

/// Weighted mean with weights 1..n over full windows.
pub fn weighted(values: &[f64], window: usize) -> Vec<f64> {
    let w: Vec<f64> = (1..=window).map(|k| k as f64).collect();
    let total: f64 = w.iter().sum();
    (0..values.len())
        .map(|i| {
            if i + 1 < window || window == 0 {
                return NAN;
            }
            let win = &values[i + 1 - window..=i];
            if win.iter().any(|v| !v.is_finite()) {
                return NAN;
            }
            win.iter().zip(&w).map(|(x, k)| x * k).sum::<f64>() / total
        })
        .collect()
}

#[derive(Default)]
struct Co {
    nobs: f64,
    mx: f64,
    my: f64,
    ox: f64,
    oy: f64,
    sxy: f64,
    sx: f64,
    sy: f64,
    px: f64,
    py: f64,
    unstable: bool,
}

impl Co {
    fn track(&mut self, x: f64, y: f64) {
        let (dx, dy) = ((x - self.mx).abs(), (y - self.my).abs());
        if dx > self.px {
            self.px = dx;
        }
        if dy > self.py {
            self.py = dy;
        }
        let suspect = self.sxy.is_nan()
            || self.sx.is_nan()
            || self.sy.is_nan()
            || self.px * self.py * INV_COND_TOL > self.sxy.abs()
            || self.px * self.px * INV_COND_TOL > self.sx
            || self.py * self.py * INV_COND_TOL > self.sy;
        if suspect {
            self.unstable = true;
        }
    }

    fn add(&mut self, x: f64, y: f64) {
        if x.is_nan() || y.is_nan() {
            return;
        }
        self.nobs += 1.0;
        if self.nobs == 1.0 {
            let limit = f64::MAX.sqrt();
            self.ox = if x.abs() < limit { x } else { 0.0 };
            self.oy = if y.abs() < limit { y } else { 0.0 };
        }
        let (x, y) = (x - self.ox, y - self.oy);
        let (dx, dy) = (x - self.mx, y - self.my);
        self.mx += dx / self.nobs;
        self.my += dy / self.nobs;
        self.sxy += (x - self.mx) * dy;
        self.sx += (x - self.mx) * dx;
        self.sy += (y - self.my) * dy;
        self.track(x, y);
    }

    fn remove(&mut self, x: f64, y: f64) {
        if x.is_nan() || y.is_nan() {
            return;
        }
        let (x, y) = (x - self.ox, y - self.oy);
        let (dx, dy) = (x - self.mx, y - self.my);
        self.nobs -= 1.0;
        if self.nobs != 0.0 {
            self.mx -= dx / self.nobs;
            self.my -= dy / self.nobs;
            self.sxy -= (x - self.mx) * dy;
            self.sx -= (x - self.mx) * dx;
            self.sy -= (y - self.my) * dy;
            self.track(x, y);
        } else {
            *self = Co::default();
        }
    }
}

fn co_roll(x: &[f64], y: &[f64], window: usize, f: impl Fn(&Co) -> f64) -> Vec<f64> {
    let mut st = Co::default();
    let minp = window.max(1) as f64;
    let mut out = Vec::with_capacity(x.len());
    for i in 0..x.len() {
        let e = i + 1;
        let s = e.saturating_sub(window);
        let recompute = i == 0 || s >= i;
        if !recompute {
            if s > 0 {
                st.remove(clean(x[s - 1]), clean(y[s - 1]));
            }
            st.add(clean(x[i]), clean(y[i]));
        }
        if recompute || st.unstable {
            st = Co::default();
            for j in s..e {
                st.add(clean(x[j]), clean(y[j]));
            }
            st.unstable = false;
        }
        out.push(if st.nobs < minp { NAN } else { f(&st) });
    }
    out
}

/// Rolling sample covariance (`ddof=1`) over full windows.
pub fn cov(x: &[f64], y: &[f64], window: usize) -> Vec<f64> {
    co_roll(x, y, window, |c| if c.nobs <= 1.0 { NAN } else { c.sxy / (c.nobs - 1.0) })
}

/// Rolling Pearson correlation over full windows.
pub fn corr(x: &[f64], y: &[f64], window: usize) -> Vec<f64> {
    co_roll(x, y, window, |c| {
        if c.nobs <= 0.0 || c.sx == 0.0 || c.sy == 0.0 {
            NAN
        } else {
            (c.sxy / (c.sx * c.sy).sqrt()).clamp(-1.0, 1.0)
        }
    })
}

fn ewm(values: &[f64], com: f64, min_periods: usize) -> Vec<f64> {
    let alpha = 1.0 / (1.0 + com);
    let old_factor = 1.0 - alpha;
    let mut out = Vec::with_capacity(values.len());
    let Some(&first) = values.first() else { return out };
    let mut weighted = clean(first);
    let mut nobs = usize::from(!weighted.is_nan());
    out.push(if nobs >= min_periods { weighted } else { NAN });
    let mut old_wt = 1.0;
    for &v in &values[1..] {
        let cur = clean(v);
        let seen = !cur.is_nan();
        nobs += usize::from(seen);
        if !weighted.is_nan() {
            old_wt *= old_factor;
            if seen {
                if weighted != cur {
                    weighted = old_wt * weighted + alpha * cur;
                    weighted /= old_wt + alpha;
                }
                old_wt = 1.0;
            }
        } else if seen {
            weighted = cur;
        }
        out.push(if nobs >= min_periods { weighted } else { NAN });
    }
    out
}

/// `ewm(span=n, adjust=False, min_periods=n).mean()`.
pub fn ewm_span(values: &[f64], n: usize) -> Vec<f64> {
    ewm(values, (n as f64 - 1.0) / 2.0, n)
}

/// `ewm(alpha=1/n, adjust=False, min_periods=n).mean()` (Wilder smoothing).
pub fn ewm_wilder(values: &[f64], n: usize) -> Vec<f64> {
    let alpha = 1.0 / n as f64;
    ewm(values, (1.0 - alpha) / alpha, n)
}

/// `shift(k)`.
pub fn shift(values: &[f64], k: usize) -> Vec<f64> {
    let n = values.len();
    let k = k.min(n);
    let mut out = vec![NAN; k];
    out.extend_from_slice(&values[..n - k]);
    out
}

/// `pct_change()`.
pub fn pct_change(values: &[f64]) -> Vec<f64> {
    let mut out = Vec::with_capacity(values.len());
    for i in 0..values.len() {
        out.push(if i == 0 { NAN } else { values[i] / values[i - 1] - 1.0 });
    }
    out
}

/// `ffill()` in place.
pub fn ffill(values: &mut [f64]) {
    let mut last = NAN;
    for v in values {
        if v.is_nan() {
            *v = last;
        } else {
            last = *v;
        }
    }
}
