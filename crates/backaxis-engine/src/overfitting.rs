//! Skill or luck: how much of the best result of a grid is explained by having tried many.
//!
//! Deflated Sharpe ratio of Bailey and López de Prado (2014). Every Sharpe ratio here is per bar,
//! not annualized, unless its name says otherwise.

use serde_json::{json, Value};

use crate::metrics;
use crate::num::{json_num, opt_num, var};
use crate::window::pct_change;

/// Euler-Mascheroni constant.
const EULER_GAMMA: f64 = 0.577_215_664_9;
/// Confidence of the minimum track record length.
const CONFIDENCE: f64 = 0.95;
/// Fewest returns for a deflated Sharpe ratio.
const MIN_RETURNS: usize = 30;

/// Cumulative distribution of the standard normal (West 2005, double precision).
pub fn normal_cdf(x: f64) -> f64 {
    if x.is_nan() {
        return f64::NAN;
    }
    let z = x.abs();
    let tail = if z > 37.0 {
        0.0
    } else {
        let density = (-z * z / 2.0).exp();
        if z < 7.071_067_811_865_475 {
            let up = [
                3.526_249_659_989_11e-2,
                0.700_383_064_443_688,
                6.373_962_203_531_65,
                33.912_866_078_383,
                112.079_291_497_871,
                221.213_596_169_931,
                220.206_867_912_376,
            ];
            let down = [
                8.838_834_764_831_84e-2,
                1.755_667_163_182_64,
                16.064_177_579_207,
                86.780_732_202_946_1,
                296.564_248_779_674,
                637.333_633_378_831,
                793.826_512_519_948,
                440.413_735_824_752,
            ];
            let horner = |c: &[f64]| c.iter().fold(0.0, |acc, k| acc * z + k);
            density * horner(&up) / horner(&down)
        } else {
            let fraction = [4.0, 3.0, 2.0, 1.0].iter().fold(z + 0.65, |acc, k| z + k / acc);
            density / fraction / 2.506_628_274_631
        }
    };
    if x > 0.0 {
        1.0 - tail
    } else {
        tail
    }
}

/// Quantile of the standard normal: Acklam's approximation refined with one step of Halley.
pub fn normal_quantile(p: f64) -> f64 {
    if p.is_nan() || !(0.0..=1.0).contains(&p) {
        return f64::NAN;
    }
    if p == 0.0 || p == 1.0 {
        return if p == 0.0 { f64::NEG_INFINITY } else { f64::INFINITY };
    }
    const A: [f64; 6] = [
        -3.969_683_028_665_376e1,
        2.209_460_984_245_205e2,
        -2.759_285_104_469_687e2,
        1.383_577_518_672_69e2,
        -3.066_479_806_614_716e1,
        2.506_628_277_459_239,
    ];
    const B: [f64; 6] = [
        -5.447_609_879_822_406e1,
        1.615_858_368_580_409e2,
        -1.556_989_798_598_866e2,
        6.680_131_188_771_972e1,
        -1.328_068_155_288_572e1,
        1.0,
    ];
    const C: [f64; 6] = [
        -7.784_894_002_430_293e-3,
        -3.223_964_580_411_365e-1,
        -2.400_758_277_161_838,
        -2.549_732_539_343_734,
        4.374_664_141_464_968,
        2.938_163_982_698_783,
    ];
    const D: [f64; 5] =
        [7.784_695_709_041_462e-3, 3.224_671_290_700_398e-1, 2.445_134_137_142_996, 3.754_408_661_907_416, 1.0];
    let horner = |c: &[f64], x: f64| c.iter().fold(0.0, |acc, k| acc * x + k);
    let tail = |p: f64| {
        let q = (-2.0 * p.ln()).sqrt();
        horner(&C, q) / horner(&D, q)
    };
    let x = if p < 0.02425 {
        tail(p)
    } else if p > 1.0 - 0.02425 {
        -tail(1.0 - p)
    } else {
        let q = p - 0.5;
        horner(&A, q * q) * q / horner(&B, q * q)
    };
    let error = (normal_cdf(x) - p) * (2.0 * std::f64::consts::PI).sqrt() * (x * x / 2.0).exp();
    x - error / (1.0 + x * error / 2.0)
}

/// What is kept of the bar returns of a combination.
#[derive(Debug, Clone, PartialEq)]
pub struct ReturnStats {
    /// Number of returns.
    pub bars: usize,
    /// Not annualized; `None` without variation.
    pub sharpe: Option<f64>,
    pub skewness: f64,
    /// Not in excess: 3 for a normal distribution.
    pub kurtosis: f64,
}

impl ReturnStats {
    pub fn of(equity: &[f64]) -> Self {
        let returns: Vec<f64> = pct_change(equity).into_iter().skip(1).filter(|r| !r.is_nan()).collect();
        let (skewness, excess) = metrics::shape(&returns).unwrap_or((f64::NAN, f64::NAN));
        ReturnStats { bars: returns.len(), sharpe: metrics::sharpe(&returns, 1.0), skewness, kurtosis: excess + 3.0 }
    }
}

/// Deflated Sharpe ratio of the best combination of a search.
#[derive(Debug, Clone, PartialEq)]
pub struct Deflated {
    /// Probability that the true Sharpe ratio is above the one expected from luck alone.
    pub probability: f64,
    pub sharpe: f64,
    /// Highest Sharpe ratio expected from `trials` combinations without any skill.
    pub expected_max: f64,
    pub trials: usize,
    pub bars: usize,
    /// Returns needed to reach 95 % of confidence; `None` when the Sharpe ratio is not above the
    /// expected maximum.
    pub min_bars: Option<f64>,
}

/// Highest Sharpe ratio expected from `n` trials without skill whose ratios have variance `v`.
fn expected_max(n: usize, v: f64) -> f64 {
    let n = n as f64;
    let e = std::f64::consts::E;
    v.sqrt()
        * ((1.0 - EULER_GAMMA) * normal_quantile(1.0 - 1.0 / n) + EULER_GAMMA * normal_quantile(1.0 - 1.0 / (n * e)))
}

/// `n` is the number of trials and `v` the sample variance of their Sharpe ratios.
pub fn deflated_sharpe(best: &ReturnStats, n: usize, v: f64) -> Option<Deflated> {
    let sharpe = best.sharpe?;
    if n < 2 || best.bars < MIN_RETURNS {
        return None;
    }
    let threshold = expected_max(n, v);
    let spread = 1.0 - best.skewness * sharpe + (best.kurtosis - 1.0) / 4.0 * sharpe * sharpe;
    let excess = sharpe - threshold;
    let probability = normal_cdf(excess * ((best.bars - 1) as f64).sqrt() / spread.sqrt());
    if !(probability.is_finite() && threshold.is_finite()) {
        return None;
    }
    let min_bars = (excess > 0.0).then(|| 1.0 + spread * (normal_quantile(CONFIDENCE) / excess).powi(2));
    Some(Deflated {
        probability,
        sharpe,
        expected_max: threshold,
        trials: n,
        bars: best.bars,
        min_bars: min_bars.filter(|b| b.is_finite()).map(f64::ceil),
    })
}

/// [`deflated_sharpe`] with the Sharpe ratios of all the trials.
pub fn deflate(best: &ReturnStats, trials: &[f64]) -> Option<Deflated> {
    deflated_sharpe(best, trials.len(), var(trials, 1))
}

impl Deflated {
    /// Sharpe ratios annualized with `ppy` bars per year.
    pub fn to_json(&self, ppy: f64) -> Value {
        json!({
            "probability": json_num(self.probability),
            "sharpe": json_num(self.sharpe * ppy.sqrt()),
            "expected_max_sharpe": json_num(self.expected_max * ppy.sqrt()),
            "trials": self.trials,
            "bars": self.bars,
            "min_track_record_bars": self.min_bars.map(|b| b as i64),
            "min_track_record_years": opt_num(self.min_bars.map(|b| b / ppy)),
        })
    }
}
