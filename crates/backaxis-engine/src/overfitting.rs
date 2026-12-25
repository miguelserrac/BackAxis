//! Skill or luck: how much of the best result of a grid is explained by having tried many.
//!
//! Deflated Sharpe ratio of Bailey and López de Prado (2014), and probability of backtest
//! overfitting by combinatorially symmetric cross-validation (Bailey, Borwein, López de Prado and
//! Zhu, 2017). Every Sharpe ratio here is per bar, not annualized, unless its name says otherwise.

use serde_json::{json, Value};

use crate::error::Result;
use crate::host::parallel;
use crate::jobs;
use crate::metrics;
use crate::num::{json_num, opt_num, var};
use crate::window::pct_change;

/// Euler-Mascheroni constant.
const EULER_GAMMA: f64 = 0.577_215_664_9;
/// Confidence of the minimum track record length.
const CONFIDENCE: f64 = 0.95;
/// Fewest returns for a deflated Sharpe ratio.
const MIN_RETURNS: usize = 30;

/// Contiguous blocks of bars that are shared out between both halves of a partition.
const BLOCKS: usize = 16;
/// Partitions of the blocks in two halves: 16 choose 8.
const PARTITIONS: usize = 12_870;
/// Units of progress of [`pbo`].
const PBO_STEPS: usize = 99;
const MIN_COMBINATIONS: usize = 10;
const MIN_PBO_RETURNS: usize = 160;
/// Share of the sum of squares under which the variation is only rounding noise.
const NO_VARIATION: f64 = 1e-12;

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

/// Count, sum and sum of squares of some returns.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Block {
    pub n: f64,
    pub sum: f64,
    pub squares: f64,
}

impl Block {
    fn of(returns: &[f64]) -> Self {
        let present = returns.iter().filter(|r| !r.is_nan());
        present.fold(Block::default(), |b, r| Block { n: b.n + 1.0, sum: b.sum + r, squares: b.squares + r * r })
    }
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
    /// Equal contiguous blocks up to the last bar; the oldest returns that do not fill them are
    /// left out.
    pub blocks: [Block; BLOCKS],
}

impl ReturnStats {
    pub fn of(equity: &[f64]) -> Self {
        let all: Vec<f64> = pct_change(equity).into_iter().skip(1).collect();
        let size = all.len() / BLOCKS;
        let used = &all[all.len() - size * BLOCKS..];
        let blocks = std::array::from_fn(|b| Block::of(&used[b * size..(b + 1) * size]));
        let returns: Vec<f64> = all.iter().copied().filter(|r| !r.is_nan()).collect();
        let (skewness, excess) = metrics::shape(&returns).unwrap_or((f64::NAN, f64::NAN));
        ReturnStats {
            bars: returns.len(),
            sharpe: metrics::sharpe(&returns, 1.0),
            skewness,
            kurtosis: excess + 3.0,
            blocks,
        }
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
    /// `previous` is how many of the trials come from earlier runs.
    pub fn to_json(&self, ppy: f64, previous: usize) -> Value {
        json!({
            "probability": json_num(self.probability),
            "sharpe": json_num(self.sharpe * ppy.sqrt()),
            "expected_max_sharpe": json_num(self.expected_max * ppy.sqrt()),
            "trials": self.trials,
            "run_trials": self.trials - previous,
            "previous_trials": previous,
            "bars": self.bars,
            "min_track_record_bars": self.min_bars.map(|b| b as i64),
            "min_track_record_years": opt_num(self.min_bars.map(|b| b / ppy)),
        })
    }
}

/// Probability of backtest overfitting of a search.
#[derive(Debug, Clone, PartialEq)]
pub struct Pbo {
    /// Share of the partitions whose best combination in sample is not above the median out of
    /// sample.
    pub probability: f64,
    /// Share of the partitions whose best combination in sample loses out of sample.
    pub loss_probability: f64,
    pub combinations: usize,
    /// Bars of the blocks.
    pub bars: usize,
}

impl Pbo {
    pub fn to_json(&self) -> Value {
        json!({
            "probability": json_num(self.probability),
            "loss_probability": json_num(self.loss_probability),
            "combinations": self.combinations,
            "bars": self.bars,
            "partitions": PARTITIONS,
        })
    }
}

/// Sharpe ratio of every combination over the blocks of `mask`.
fn half_sharpes(columns: &[Vec<Block>], mask: u32, total: &mut [Block], out: &mut [f64]) {
    total.fill(Block::default());
    for column in columns.iter().enumerate().filter(|(b, _)| mask >> b & 1 == 1).map(|x| x.1) {
        for (t, x) in total.iter_mut().zip(column) {
            t.n += x.n;
            t.sum += x.sum;
            t.squares += x.squares;
        }
    }
    for (out, t) in out.iter_mut().zip(total) {
        let spread = t.squares - t.sum * t.sum / t.n;
        // Without variation the ratio counts as zero.
        *out = if spread > NO_VARIATION * t.squares { t.sum / t.n / (spread / (t.n - 1.0)).sqrt() } else { 0.0 };
    }
}

/// Whether the best combination in sample is at or under the median out of sample, and whether it
/// loses there.
fn judge(is: &[f64], oos: &[f64]) -> (bool, bool) {
    let mut best = 0;
    for (i, x) in is.iter().enumerate() {
        if *x > is[best] {
            best = i;
        }
    }
    let chosen = oos[best];
    let below = oos.iter().filter(|x| **x < chosen).count();
    let equal = oos.iter().filter(|x| **x == chosen).count();
    // Rank from 1 (worst) with ties averaged. `ln(w / (1 - w)) <= 0` with `w = rank / (n + 1)` is
    // `rank <= (n + 1) / 2`.
    let rank = below as f64 + (equal as f64 + 1.0) / 2.0;
    (2.0 * rank <= is.len() as f64 + 1.0, chosen < 0.0)
}

/// Probability of backtest overfitting on up to `workers` threads. `returns` is the number of bar
/// returns that every combination has. In a job it is a phase with its own progress.
pub fn pbo(cells: &[&ReturnStats], returns: usize, workers: usize) -> Result<Option<Pbo>> {
    if cells.len() < MIN_COMBINATIONS || returns < MIN_PBO_RETURNS {
        return Ok(None);
    }
    let columns: Vec<Vec<Block>> = (0..BLOCKS).map(|b| cells.iter().map(|c| c.blocks[b]).collect()).collect();
    let all = (1u32 << BLOCKS) - 1;
    // Each half is in sample once and out of sample once, so only those with the first block are
    // visited and both directions are judged.
    let halves: Vec<u32> = (0..=all).filter(|m| m & 1 == 1 && m.count_ones() as usize == BLOCKS / 2).collect();
    let chunks: Vec<&[u32]> = halves.chunks(halves.len().div_ceil(PBO_STEPS)).collect();
    let count = |_: usize, chunk: &&[u32]| -> Result<(usize, usize)> {
        jobs::checkpoint()?;
        let mut total = vec![Block::default(); cells.len()];
        let (mut a, mut b) = (vec![0.0; cells.len()], vec![0.0; cells.len()]);
        let (mut overfit, mut losses) = (0, 0);
        for mask in *chunk {
            half_sharpes(&columns, *mask, &mut total, &mut a);
            half_sharpes(&columns, all & !mask, &mut total, &mut b);
            for (under, loses) in [judge(&a, &b), judge(&b, &a)] {
                overfit += usize::from(under);
                losses += usize::from(loses);
            }
        }
        jobs::progress(1, None);
        Ok((overfit, losses))
    };
    let counts = jobs::phase(chunks.len(), "pbo", || parallel(&chunks, workers, count));
    let (mut overfit, mut losses) = (0, 0);
    for count in counts {
        let (o, l) = count?;
        overfit += o;
        losses += l;
    }
    Ok(Some(Pbo {
        probability: overfit as f64 / PARTITIONS as f64,
        loss_probability: losses as f64 / PARTITIONS as f64,
        combinations: cells.len(),
        bars: returns / BLOCKS * BLOCKS,
    }))
}
