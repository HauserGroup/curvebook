//! Kaplan–Meier survival curves, log-rank / Gehan–Breslow–Wilcoxon / RMST group comparisons,
//! Cox proportional hazards regression (Breslow, Efron, Exact ties; profile-likelihood CIs;
//! covariate-profile survival curves; Cox–Snell residuals), and competing-risks Aalen–Johansen
//! cumulative incidence + Gray's *K*-sample test for CurveBook (Layer L2).

#![forbid(unsafe_code)]
#![doc(test(attr(forbid(unsafe_code))))]
#![allow(clippy::indexing_slicing)]
#![deny(missing_docs)]

pub mod competing_risks;
pub mod cox_ext;
pub mod survival;

use std::sync::atomic::{AtomicBool, Ordering};

use curvebook_doc::{AnalysisKind, AnalysisSpec, DataSheet, ResultSheet};
use curvebook_stats_core::common;
pub use curvebook_stats_core::error::{CancellableStatsError, StatsError};

/// Dispatch any survival or competing-risks [`AnalysisSpec`] handled by
/// `curvebook-stats-survival` against a [`DataSheet`] and produce a finalized [`ResultSheet`].
pub fn run_survival_and_cif_analysis(sheet: &DataSheet, spec: &AnalysisSpec) -> Result<ResultSheet, StatsError> {
    match run_survival_and_cif_analysis_cancellable(sheet, spec, None) {
        Ok(res) => Ok(res),
        Err(CancellableStatsError::Stats(err)) => Err(err),
        Err(CancellableStatsError::Cancelled) => Err(StatsError::NotConverged { algorithm: "cancelled" }),
    }
}

/// Dispatch any survival or competing-risks [`AnalysisSpec`] handled by
/// `curvebook-stats-survival` with cooperative cancellation checked via `cancelled`.
pub fn run_survival_and_cif_analysis_cancellable(
    sheet: &DataSheet,
    spec: &AnalysisSpec,
    cancelled: Option<&AtomicBool>,
) -> Result<ResultSheet, CancellableStatsError> {
    if cancelled.is_some_and(|flag| flag.load(Ordering::Relaxed)) {
        return Err(CancellableStatsError::Cancelled);
    }
    common::enforce_summary_mode_matrix(sheet, &spec.kind)?;
    let mut out = match &spec.kind {
        AnalysisKind::Survival(s) => survival::run_survival_analysis(sheet, spec, s).map_err(CancellableStatsError::from),
        AnalysisKind::CompetingRisks(cr) => competing_risks::run_competing_risks_analysis(sheet, spec, cr).map_err(CancellableStatsError::from),
        _ => {
            return Err(CancellableStatsError::Stats(StatsError::IncompatibleAnalysisSpec {
                expected: "Kaplan-Meier, Cox proportional hazards, or competing-risks analysis",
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
