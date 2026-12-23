//! metricwatch: dashboard anomaly detection with robust seasonal
//! baselines, standardized residuals, and four detectors (point,
//! EWMA drift, CUSUM level shift, change point) whose raw flags are
//! deduplicated into ranked incidents. Missing intervals are reported
//! as gaps, never interpolated.

pub mod config;
pub mod detect;
pub mod eval;
pub mod ingest;
pub mod json;
pub mod model;
pub mod report;
pub mod sample;
pub mod stats;
pub mod time;

pub use config::Config;
pub use detect::{analyze, Analysis};
pub use model::{Incident, Point, Series};
