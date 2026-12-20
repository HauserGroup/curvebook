//! Multiple regression (linear, logistic, Poisson, negative binomial), simple binary logistic
//! regression, Passing–Bablok method-comparison regression, and GLM diagnostics / profile-likelihood
//! confidence intervals for CurveBook (Layer L2).

#![forbid(unsafe_code)]
#![doc(test(attr(forbid(unsafe_code))))]
#![allow(clippy::indexing_slicing)]
#![deny(missing_docs)]

pub mod glm_ext;
pub mod regression;
pub mod simple_logistic;

use std::sync::atomic::{AtomicBool, Ordering};

use curvebook_doc::{AnalysisKind, AnalysisSpec, DataSheet, ResultSheet};
use curvebook_stats_core::common;
pub use curvebook_stats_core::error::{CancellableStatsError, StatsError};

/// Dispatch any regression [`AnalysisSpec`] handled by `curvebook-stats-regression` against a
/// [`DataSheet`] and produce a finalized [`ResultSheet`].
pub fn run_regression_analysis(sheet: &DataSheet, spec: &AnalysisSpec) -> Result<ResultSheet, StatsError> {
    match run_regression_analysis_cancellable(sheet, spec, None) {
        Ok(res) => Ok(res),
        Err(CancellableStatsError::Stats(err)) => Err(err),
        Err(CancellableStatsError::Cancelled) => Err(StatsError::NotConverged { algorithm: "cancelled" }),
    }
}

/// Dispatch any regression [`AnalysisSpec`] handled by `curvebook-stats-regression` with
/// cooperative cancellation checked via `cancelled`.
pub fn run_regression_analysis_cancellable(
    sheet: &DataSheet,
    spec: &AnalysisSpec,
    cancelled: Option<&AtomicBool>,
) -> Result<ResultSheet, CancellableStatsError> {
    if cancelled.is_some_and(|flag| flag.load(Ordering::Relaxed)) {
        return Err(CancellableStatsError::Cancelled);
    }
    common::enforce_summary_mode_matrix(sheet, &spec.kind)?;
    let mut out = match &spec.kind {
        AnalysisKind::PassingBablok(pb) => regression::run_passing_bablok_analysis_cancellable(sheet, spec, pb, cancelled),
        AnalysisKind::GeneralizedLinearModel(g) => regression::run_glm_analysis_cancellable(sheet, spec, g, cancelled),
        AnalysisKind::SimpleLogisticRegression(sl) => {
            simple_logistic::run_simple_logistic_analysis(sheet, spec, sl).map_err(CancellableStatsError::from)
        }
        _ => {
            return Err(CancellableStatsError::Stats(StatsError::IncompatibleAnalysisSpec {
                expected: "Passing-Bablok, generalized linear model, or simple logistic regression analysis",
            }));
        }
    }?;
    common::finalize_result_sheet(&mut out, &spec.kind);
    Ok(out)
}

/// Format a checklist *P*-value clause (`"P = 0.0423"`, `"P < 0.0001"`, or `"P = unavailable"`),
/// omitting `=` whenever [`curvebook_math::format_checklist_p_value`] returns a `< ...` bound.
pub(crate) fn format_checklist_p_clause(label: &str, p: f64) -> String {
    let val = curvebook_math::format_checklist_p_value(p);
    if val.starts_with('<') || val.starts_with('>') { format!("{label} {val}") } else { format!("{label} = {val}") }
}
