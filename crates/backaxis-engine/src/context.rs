//! Per-request context (language, running job, download guard) carried by the current thread.
//!
//! Work moved to another thread captures the context first and enters it there.

use std::cell::RefCell;
use std::sync::Arc;

use crate::jobs::Job;

/// Called before every network download with the symbol and timeframe; an error refuses it.
pub type FetchGuard = Arc<dyn Fn(&str, &str) -> crate::Result<()> + Send + Sync>;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Lang {
    #[default]
    En,
    Es,
}

impl Lang {
    /// First supported language of an `Accept-Language` header.
    pub fn from_header(header: Option<&str>) -> Lang {
        for part in header.unwrap_or("").split(',') {
            let code = part.split(';').next().unwrap_or("").trim().to_lowercase();
            match code.chars().take(2).collect::<String>().as_str() {
                "en" => return Lang::En,
                "es" => return Lang::Es,
                _ => {}
            }
        }
        Lang::En
    }

    pub fn code(self) -> &'static str {
        match self {
            Lang::En => "en",
            Lang::Es => "es",
        }
    }
}

#[derive(Clone, Default)]
pub struct Context {
    pub lang: Lang,
    pub job: Option<Arc<Job>>,
    pub fetch_guard: Option<FetchGuard>,
}

thread_local! {
    static CURRENT: RefCell<Context> = RefCell::new(Context::default());
}

impl Context {
    pub fn current() -> Context {
        CURRENT.with(|c| c.borrow().clone())
    }

    /// Runs `f` with this context active on the current thread.
    pub fn enter<T>(&self, f: impl FnOnce() -> T) -> T {
        struct Restore(Option<Context>);
        impl Drop for Restore {
            fn drop(&mut self) {
                if let Some(prev) = self.0.take() {
                    CURRENT.with(|c| *c.borrow_mut() = prev);
                }
            }
        }
        let prev = CURRENT.with(|c| c.replace(self.clone()));
        let _restore = Restore(Some(prev));
        f()
    }
}

pub fn lang() -> Lang {
    CURRENT.with(|c| c.borrow().lang)
}

pub fn job() -> Option<Arc<Job>> {
    CURRENT.with(|c| c.borrow().job.clone())
}

pub fn fetch_guard() -> Option<FetchGuard> {
    CURRENT.with(|c| c.borrow().fetch_guard.clone())
}
