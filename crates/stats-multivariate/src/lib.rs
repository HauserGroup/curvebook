//! Multivariate statistics (correlations, PCA / Principal Component Regression, hierarchical and
//! *k*-means++ consensus clustering, MICE multiple imputation with Rubin pooling) and one-way
//! Multivariate Analysis of Variance (MANOVA) for CurveBook (Layer L2).

#![forbid(unsafe_code)]
#![doc(test(attr(forbid(unsafe_code))))]
#![allow(clippy::indexing_slicing)]
#![deny(missing_docs)]

pub mod manova;
pub mod multivariate;

use std::sync::atomic::{AtomicBool, Ordering};

use curvebook_doc::{AnalysisKind, AnalysisSpec, DataSheet, ResultSheet};
use curvebook_stats_core::common;
pub use curvebook_stats_core::error::{CancellableStatsError, StatsError};

/// Dispatch any multivariate or MANOVA [`AnalysisSpec`] handled by
/// `curvebook-stats-multivariate` against a [`DataSheet`] and produce a finalized [`ResultSheet`].
pub fn run_multivariate_and_manova_analysis(sheet: &DataSheet, spec: &AnalysisSpec) -> Result<ResultSheet, StatsError> {
    match run_multivariate_and_manova_analysis_cancellable(sheet, spec, None) {
        Ok(res) => Ok(res),
        Err(CancellableStatsError::Stats(err)) => Err(err),
        Err(CancellableStatsError::Cancelled) => Err(StatsError::NotConverged { algorithm: "cancelled" }),
    }
}

/// Dispatch any multivariate or MANOVA [`AnalysisSpec`] handled by
/// `curvebook-stats-multivariate` with cooperative cancellation checked via `cancelled`.
pub fn run_multivariate_and_manova_analysis_cancellable(
    sheet: &DataSheet,
    spec: &AnalysisSpec,
    cancelled: Option<&AtomicBool>,
) -> Result<ResultSheet, CancellableStatsError> {
    if cancelled.is_some_and(|flag| flag.load(Ordering::Relaxed)) {
        return Err(CancellableStatsError::Cancelled);
    }
    common::enforce_summary_mode_matrix(sheet, &spec.kind)?;
    let mut out = match &spec.kind {
        AnalysisKind::Multivariate(m) => multivariate::run_multivariate_analysis_cancellable(sheet, spec, m, cancelled),
        AnalysisKind::Manova(m) => manova::run_manova_analysis(sheet, spec, m).map_err(CancellableStatsError::from),
        _ => {
            return Err(CancellableStatsError::Stats(StatsError::IncompatibleAnalysisSpec { expected: "multivariate or MANOVA analysis" }));
        }
    }?;
    common::finalize_result_sheet(&mut out, &spec.kind);
    Ok(out)
}
