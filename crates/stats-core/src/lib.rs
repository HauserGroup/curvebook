//! Core statistical types, structured errors, assumption checklist helpers, multiplicity
//! procedures, exact discrete minimum-*P* bounds, linear-predictor formula compilation, and
//! pure statistical primitives for CurveBook (Layer L2).

#![forbid(unsafe_code)]
#![doc(test(attr(forbid(unsafe_code))))]
#![allow(clippy::indexing_slicing)]
#![deny(missing_docs)]

pub mod assumptions;
pub mod common;
pub mod error;
pub mod exact_min_p;
pub mod formula_design;
pub mod multiplicity;
pub mod primitives;
pub mod residuals;
pub mod series_extract;

pub use error::{CancellableStatsError, StatsError, is_cancelled};
