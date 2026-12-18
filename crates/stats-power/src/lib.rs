//! Statistical power, sample-size, minimum-detectable-effect, and Gelman–Carlin design
//! ("retrodesign") analysis for CurveBook (Layer L2).

#![forbid(unsafe_code)]
#![doc(test(attr(forbid(unsafe_code))))]
#![allow(clippy::indexing_slicing)]
#![deny(missing_docs)]

pub mod power;
pub mod retrodesign;

use curvebook_doc::{AnalysisKind, AnalysisSpec, DataSheet, ResultSheet};
use curvebook_stats_core::common;
pub use curvebook_stats_core::error::{CancellableStatsError, StatsError};
pub use power::{
    CorrelationPowerMethod, OneSidedDirection, PowerAnalysisRequest, PowerAnalysisResult, PowerCurvePoint, PowerEffectSpec, PowerSolveTarget,
    PowerTestFamily, SensitivityCell, SurvivalPowerMethod, TailMode, TwoProportionsMethod, compute_power_curve, compute_sensitivity_table,
    solve_power,
};
pub use retrodesign::{
    DEFAULT_RANGE_SWEEP_POINTS, DesignAnalysisOutcome, DesignAnalysisSummary, DesignCurvePoint, MAX_RANGE_SWEEP_POINTS, RetrodesignPoint,
    design_analysis_supports_family, retrodesign, retrodesign_range,
};

/// Dispatch a [`PowerAnalysis`](AnalysisKind::PowerAnalysis) [`AnalysisSpec`] handled by
/// `curvebook-stats-power` against a [`DataSheet`] and produce a finalized [`ResultSheet`].
pub fn run_power_analysis_sheet(sheet: &DataSheet, spec: &AnalysisSpec) -> Result<ResultSheet, StatsError> {
    common::enforce_summary_mode_matrix(sheet, &spec.kind)?;
    let mut out = match &spec.kind {
        AnalysisKind::PowerAnalysis(p) => power::run_power_analysis(sheet, spec, p)?,
        _ => return Err(StatsError::IncompatibleAnalysisSpec { expected: "power and sample-size analysis" }),
    };
    common::finalize_result_sheet(&mut out, &spec.kind);
    Ok(out)
}
