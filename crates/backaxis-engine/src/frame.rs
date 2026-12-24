//! OHLCV series.

/// Candles sorted by time. `ts` holds the opening time of each bar in UTC seconds.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Frame {
    pub ts: Vec<i64>,
    pub open: Vec<f64>,
    pub high: Vec<f64>,
    pub low: Vec<f64>,
    pub close: Vec<f64>,
    pub volume: Vec<f64>,
}

impl Frame {
    pub fn len(&self) -> usize {
        self.ts.len()
    }

    pub fn is_empty(&self) -> bool {
        self.ts.is_empty()
    }

    pub fn with_capacity(n: usize) -> Self {
        Frame {
            ts: Vec::with_capacity(n),
            open: Vec::with_capacity(n),
            high: Vec::with_capacity(n),
            low: Vec::with_capacity(n),
            close: Vec::with_capacity(n),
            volume: Vec::with_capacity(n),
        }
    }

    pub fn push(&mut self, ts: i64, row: [f64; 5]) {
        self.ts.push(ts);
        self.open.push(row[0]);
        self.high.push(row[1]);
        self.low.push(row[2]);
        self.close.push(row[3]);
        self.volume.push(row[4]);
    }

    pub fn row(&self, i: usize) -> [f64; 5] {
        [self.open[i], self.high[i], self.low[i], self.close[i], self.volume[i]]
    }

    /// Bars `[a, b)`.
    pub fn slice(&self, a: usize, b: usize) -> Frame {
        Frame {
            ts: self.ts[a..b].to_vec(),
            open: self.open[a..b].to_vec(),
            high: self.high[a..b].to_vec(),
            low: self.low[a..b].to_vec(),
            close: self.close[a..b].to_vec(),
            volume: self.volume[a..b].to_vec(),
        }
    }

    /// Bars whose timestamp is inside `[start, end]`.
    pub fn between(&self, start: i64, end: i64) -> Frame {
        let a = self.ts.partition_point(|t| *t < start);
        let b = self.ts.partition_point(|t| *t <= end).max(a);
        self.slice(a, b)
    }

    pub fn field(&self, name: &str) -> Option<&[f64]> {
        Some(match name {
            "open" => &self.open,
            "high" => &self.high,
            "low" => &self.low,
            "close" => &self.close,
            "volume" => &self.volume,
            _ => return None,
        })
    }
}

/// Last value of `values` at or before each timestamp of `index`, skipping missing values
/// (`reindex(union).ffill().reindex(index)`).
pub fn align(ts: &[i64], values: &[f64], index: &[i64]) -> Vec<f64> {
    let mut out = Vec::with_capacity(index.len());
    let (mut j, mut last) = (0, f64::NAN);
    for &t in index {
        while j < ts.len() && ts[j] <= t {
            if !values[j].is_nan() {
                last = values[j];
            }
            j += 1;
        }
        out.push(last);
    }
    out
}
