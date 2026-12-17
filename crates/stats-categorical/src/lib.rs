//! Contingency tables, exact categorical tests, Cochran–Mantel–Haenszel stratified analysis,
//! inter-rater kappa agreement, `2 × 2` effect ratios/NNT, ROC curves, and frequency distributions
//! for CurveBook (Layer L2).

#![forbid(unsafe_code)]
#![doc(test(attr(forbid(unsafe_code))))]
#![allow(clippy::indexing_slicing)]
#![deny(missing_docs)]

pub mod categorical;
pub mod frequency;
pub mod roc;

use std::sync::atomic::{AtomicBool, Ordering};

use curvebook_doc::{AnalysisKind, AnalysisSpec, DataSheet, ResultSheet};
use curvebook_stats_core::common;
pub use curvebook_stats_core::error::{CancellableStatsError, StatsError};

/// Dispatch any categorical, Cochran–Mantel–Haenszel, ROC curve, or frequency-distribution
/// [`AnalysisSpec`] handled by `curvebook-stats-categorical` against a [`DataSheet`] and produce a
/// finalized [`ResultSheet`].
pub fn run_categorical_analysis(sheet: &DataSheet, spec: &AnalysisSpec) -> Result<ResultSheet, StatsError> {
    match run_categorical_analysis_cancellable(sheet, spec, None) {
        Ok(res) => Ok(res),
        Err(CancellableStatsError::Stats(err)) => Err(err),
        Err(CancellableStatsError::Cancelled) => Err(StatsError::NotConverged { algorithm: "cancelled" }),
    }
}

/// Dispatch any categorical, Cochran–Mantel–Haenszel, ROC curve, or frequency-distribution
/// [`AnalysisSpec`] with cooperative cancellation checked via `cancelled`.
pub fn run_categorical_analysis_cancellable(
    sheet: &DataSheet,
    spec: &AnalysisSpec,
    cancelled: Option<&AtomicBool>,
) -> Result<ResultSheet, CancellableStatsError> {
    if cancelled.is_some_and(|flag| flag.load(Ordering::Relaxed)) {
        return Err(CancellableStatsError::Cancelled);
    }
    common::enforce_summary_mode_matrix(sheet, &spec.kind)?;
    let mut out = match &spec.kind {
        AnalysisKind::Contingency(c) => categorical::run_contingency_analysis_cancellable(sheet, spec, c, cancelled),
        AnalysisKind::CochranMantelHaenszel(cmh) => categorical::run_cmh_analysis(sheet, spec, cmh).map_err(CancellableStatsError::from),
        AnalysisKind::RocCurve(r) => roc::run_roc_analysis(sheet, spec, r).map_err(CancellableStatsError::from),
        AnalysisKind::FrequencyDistribution(fd) => {
            frequency::run_frequency_distribution_analysis(sheet, spec, fd).map_err(CancellableStatsError::from)
        }
        _ => {
            return Err(CancellableStatsError::Stats(StatsError::IncompatibleAnalysisSpec {
                expected: "contingency, Cochran-Mantel-Haenszel, ROC curve, or frequency distribution analysis",
            }));
        }
    }?;
    common::finalize_result_sheet(&mut out, &spec.kind);
    Ok(out)
}
