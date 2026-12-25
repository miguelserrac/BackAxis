//! Long-running jobs: progress and cooperative cancellation.
//!
//! The work runs inside its request under an id chosen by the caller. Engine code calls
//! [`checkpoint`] between units of work; once cancelled, the next checkpoint returns
//! [`Error::Cancelled`].

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Instant;

use serde_json::{json, Value};

use crate::context::{self, Context};
use crate::error::{Error, Result};
use crate::num::py_round;

/// Finished jobs kept for status queries.
const KEEP_FINISHED: usize = 64;
const MAX_ID: usize = 64;

struct State {
    status: &'static str,
    done: i64,
    total: i64,
    message: String,
    error: Option<String>,
    finished: Option<Instant>,
}

pub struct Job {
    pub id: String,
    pub kind: String,
    cancel: AtomicBool,
    created: Instant,
    state: Mutex<State>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Job {
    pub fn new(id: &str, kind: &str) -> Self {
        Self::with_status(id, kind, "running")
    }

    fn with_status(id: &str, kind: &str, status: &'static str) -> Self {
        Job {
            id: id.chars().take(MAX_ID).collect(),
            kind: kind.into(),
            cancel: AtomicBool::new(false),
            created: Instant::now(),
            state: Mutex::new(State { status, done: 0, total: 0, message: String::new(), error: None, finished: None }),
        }
    }

    pub fn cancelled(&self) -> bool {
        self.cancel.load(Ordering::SeqCst)
    }

    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::SeqCst);
    }

    pub fn set_total(&self, total: usize) {
        lock(&self.state).total = total as i64;
    }

    pub fn add_total(&self, extra: usize) {
        lock(&self.state).total += extra as i64;
    }

    pub fn advance(&self, n: usize, message: Option<&str>) {
        let mut s = lock(&self.state);
        s.done += n as i64;
        if let Some(m) = message {
            s.message = m.to_string();
        }
    }

    /// Replaces the progress and returns the one it had.
    fn swap_progress(&self, done: i64, total: i64, message: String) -> (i64, i64, String) {
        let mut s = lock(&self.state);
        (
            std::mem::replace(&mut s.done, done),
            std::mem::replace(&mut s.total, total),
            std::mem::replace(&mut s.message, message),
        )
    }

    pub fn status(&self) -> &'static str {
        lock(&self.state).status
    }

    fn finish(&self, status: &'static str, error: Option<String>) {
        let mut s = lock(&self.state);
        s.status = status;
        s.error = error.map(|e| e.chars().take(500).collect());
        s.finished = Some(Instant::now());
    }

    pub fn to_json(&self) -> Value {
        let s = lock(&self.state);
        let pct = (s.total != 0).then(|| py_round((100.0 * s.done as f64 / s.total as f64).min(100.0), 1));
        let elapsed = s.finished.unwrap_or_else(Instant::now).duration_since(self.created).as_secs_f64();
        json!({
            "id": self.id,
            "kind": self.kind,
            "status": if s.status == "running" && self.cancelled() { "cancelling" } else { s.status },
            "done": s.done,
            "total": s.total,
            "progress_pct": pct,
            "message": s.message,
            "error": s.error,
            "elapsed_s": py_round(elapsed, 2),
        })
    }
}

/// Fails when the job of the current context was cancelled.
pub fn checkpoint() -> Result<()> {
    match context::job() {
        Some(job) if job.cancelled() => Err(Error::Cancelled { job_id: job.id.clone() }),
        _ => Ok(()),
    }
}

pub fn progress(n: usize, message: Option<&str>) {
    if let Some(job) = context::job() {
        job.advance(n, message);
    }
}

pub fn set_total(total: usize) {
    if let Some(job) = context::job() {
        job.set_total(total);
    }
}

pub fn add_total(extra: usize) {
    if let Some(job) = context::job() {
        job.add_total(extra);
    }
}

/// Runs `f` as a phase with its own progress. The job then shows the progress it had before.
pub fn phase<T>(total: usize, message: &str, f: impl FnOnce() -> T) -> T {
    let job = context::job();
    let before = job.as_ref().map(|j| j.swap_progress(0, total as i64, message.into()));
    let out = f();
    if let (Some(job), Some((done, total, message))) = (job, before) {
        job.swap_progress(done, total, message);
    }
    out
}

pub struct JobManager {
    jobs: Mutex<VecDeque<Arc<Job>>>,
    keep: usize,
}

impl Default for JobManager {
    fn default() -> Self {
        Self::new(KEEP_FINISHED)
    }
}

impl JobManager {
    pub fn new(keep: usize) -> Self {
        JobManager { jobs: Mutex::default(), keep }
    }

    fn prune(&self, jobs: &mut VecDeque<Arc<Job>>) {
        let finished = jobs.iter().filter(|j| j.status() != "running").count();
        let mut drop = finished.saturating_sub(self.keep);
        jobs.retain(|j| {
            if drop > 0 && j.status() != "running" {
                drop -= 1;
                return false;
            }
            true
        });
    }

    /// Registers a job. A cancellation that arrived before the request still applies.
    pub fn create(&self, kind: &str, id: &str) -> Arc<Job> {
        let job = Arc::new(Job::new(id, kind));
        let mut jobs = lock(&self.jobs);
        match jobs.iter().position(|j| j.id == job.id) {
            Some(i) => {
                if jobs[i].status() == "pending" && jobs[i].cancelled() {
                    job.cancel();
                }
                jobs[i] = job.clone();
            }
            None => jobs.push_back(job.clone()),
        }
        self.prune(&mut jobs);
        job
    }

    pub fn get(&self, id: &str) -> Option<Arc<Job>> {
        lock(&self.jobs).iter().find(|j| j.id == id).cloned()
    }

    /// Cancels a job. An unknown id is remembered, so a request that starts later stops at once.
    pub fn cancel(&self, id: &str) -> Arc<Job> {
        let mut jobs = lock(&self.jobs);
        let job = match jobs.iter().find(|j| j.id == id) {
            Some(j) => j.clone(),
            None => {
                let j = Arc::new(Job::with_status(id, "unknown", "pending"));
                j.cancel();
                jobs.push_back(j.clone());
                self.prune(&mut jobs);
                j
            }
        };
        job.cancel();
        job
    }

    /// Newest first.
    pub fn list(&self) -> Vec<Value> {
        lock(&self.jobs).iter().rev().filter(|j| j.status() != "pending").map(|j| j.to_json()).collect()
    }

    /// Runs `f` as a job: current for checkpoints, with its final status recorded.
    pub fn run<T>(&self, kind: &str, id: &str, f: impl FnOnce() -> Result<T>) -> Result<T> {
        /// Records an error if the work panics.
        struct Guard(Arc<Job>, bool);
        impl Drop for Guard {
            fn drop(&mut self) {
                if !self.1 {
                    self.0.finish("error", Some("panic".into()));
                }
            }
        }
        let job = self.create(kind, id);
        let mut guard = Guard(job.clone(), false);
        let out = Context { job: Some(job.clone()), ..Context::current() }.enter(f);
        guard.1 = true;
        match &out {
            Err(Error::Cancelled { .. }) => job.finish("cancelled", None),
            Err(e) => job.finish(if job.cancelled() { "cancelled" } else { "error" }, Some(e.to_string())),
            Ok(_) => job.finish(if job.cancelled() { "cancelled" } else { "done" }, None),
        }
        out
    }
}
