//! Pure statistical primitive routines shared across `curvebook-stats` and domain engines.

pub mod correlation;
pub mod mann_whitney;
pub mod normality;
pub mod summary;
pub mod variance;

pub use mann_whitney::{MannWhitneyRankP, mann_whitney_rank_p, mann_whitney_two_sided_p};
