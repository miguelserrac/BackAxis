//! BackAxis engine: indicators, strategies, simulation, metrics and validation.
//!
//! Pure logic: no network, no database and no user interface.

pub mod analytics;
pub mod assets;
pub mod backtest;
pub mod builder;
pub mod calendar;
pub mod context;
pub mod crises;
pub mod engine;
pub mod error;
pub mod frame;
pub mod fx;
pub mod host;
pub mod i18n;
pub mod indicators;
pub mod jobs;
pub mod logbook;
pub mod metrics;
pub mod montecarlo;
pub mod num;
pub mod optimizer;
pub mod overfitting;
pub mod portfolio;
pub mod quality;
pub mod repro;
pub mod rng;
pub mod sample;
pub mod scanner;
pub mod schemas;
pub mod sensitivity;
pub mod strategies;
pub mod studies;
pub mod timeframe;
pub mod trials;
pub mod validate;
pub mod walkforward;
pub mod window;

pub use error::{Error, Result};

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
