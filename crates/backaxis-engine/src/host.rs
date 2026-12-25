//! What the engine needs from its host: candles and strategies by id.

use serde_json::Value;

use crate::builder;
use crate::context::Context;
use crate::error::Result;
use crate::frame::Frame;
use crate::logbook::RunLog;
use crate::strategies::{self, Strategy};
use crate::trials::{Scope, Trial};

/// Limit of a candle request.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum When<'a> {
    #[default]
    Default,
    /// ISO date or date-time as the user wrote it.
    Date(&'a str),
    /// UTC seconds.
    At(i64),
}

impl<'a> From<&'a Option<String>> for When<'a> {
    fn from(v: &'a Option<String>) -> Self {
        v.as_deref().filter(|s| !s.is_empty()).map_or(When::Default, When::Date)
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct Query<'a> {
    pub symbol: &'a str,
    pub timeframe: &'a str,
    pub start: When<'a>,
    pub end: When<'a>,
    /// Downloads the range again even when it is cached.
    pub refresh: bool,
    pub adjustment: Option<&'a str>,
}

pub trait Host: Send + Sync {
    /// Candles of a series; never empty.
    fn candles(&self, query: &Query<'_>, log: &RunLog) -> Result<Frame>;

    /// Strategy by id; `spec` is an unsaved Builder strategy sent with the request.
    fn strategy(&self, id: &str, spec: Option<&Value>) -> Result<Strategy> {
        if let Some(s) = strategies::find(id) {
            return Ok(s.clone());
        }
        match spec {
            Some(spec) if id.starts_with("custom:") => builder::compile(spec, id),
            _ => Err(strategies::unknown(id)),
        }
    }

    /// Combinations already tried, without repetitions.
    fn trials(&self, _scope: &Scope) -> Result<Vec<Trial>> {
        Ok(vec![])
    }

    /// Adds combinations to those tried. One that was already there keeps its last result.
    fn record_trials(&self, _scope: &Scope, _trials: &[Trial]) -> Result<()> {
        Ok(())
    }
}

/// Applies `f` to every item on up to `workers` threads that share the caller's context.
/// Results keep the order of the items.
pub fn parallel<T: Sync, R: Send>(items: &[T], workers: usize, f: impl Fn(usize, &T) -> R + Sync) -> Vec<R> {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let ctx = Context::current();
    let next = AtomicUsize::new(0);
    let work = || {
        ctx.enter(|| {
            let mut out = Vec::new();
            loop {
                let i = next.fetch_add(1, Ordering::Relaxed);
                let Some(item) = items.get(i) else { return out };
                out.push((i, f(i, item)));
            }
        })
    };
    let mut all: Vec<(usize, R)> = std::thread::scope(|s| {
        let threads: Vec<_> = (0..workers.min(items.len())).map(|_| s.spawn(work)).collect();
        let joined = threads.into_iter().map(|t| t.join().unwrap_or_else(|e| std::panic::resume_unwind(e)));
        joined.flatten().collect()
    });
    all.sort_by_key(|x| x.0);
    all.into_iter().map(|x| x.1).collect()
}
