//! End-to-end execution of [`AnalysisSpec`] (`LinearRegression` & `NonlinearRegression`) against
//! upstream [`DataSheet`]s, assembling complete multi-tab [`ResultSheet`] artifacts with
//! `FittedCurveOverlay`s, hookable scalars, and plain-language [`curvebook_doc::ChecklistItem`] diagnostics.
//!
//! The statistical routines and their references live in [`crate::solver`],
//! [`crate::diagnostics`], and [`crate::linear`]; this module only formats their output, apart
//! from the normal Q-Q plotting positions and the trapezoidal AUC documented below.
//!
//! Reference: Blom, G. (1958). *Statistical Estimates and Transformed Beta-Variables*. Wiley.
//!
//! Reference: Ratkowsky, D. A. (1990). *Handbook of Nonlinear Regression Models*. Marcel Dekker.
//!
//! Reference: Press, W. H., Teukolsky, S. A., Vetterling, W. T. & Flannery, B. P. (2007). *Numerical Recipes: The Art of Scientific Computing*, 3rd ed. Cambridge University Press.

mod auc;
mod aux_tabs;
mod checklist;
mod linear;
mod nonlinear;
mod scale_checks;
mod tabs;
#[cfg(test)]
mod tests;

pub use linear::execute_linear_analysis;
pub use nonlinear::{
    compare_nonlinear_analysis_vs_horizontal_line, execute_nonlinear_analysis, execute_nonlinear_analysis_cancellable, resolve_model_from_spec,
};
pub use scale_checks::{
    RawXScaleWarning, detect_dose_response_x_scale_mismatch, detect_log_x_scale_mismatch, detect_log_x_scale_mismatch_datasets,
    detect_raw_non_log10_x_scale, is_log_x_equation_id, log_x_counterpart_equation_id, non_log_counterpart_equation_id,
    suggested_default_dose_response_equation,
};

use std::sync::atomic::{AtomicBool, Ordering};

use curvebook_doc::{AnalysisKind, AnalysisSpec, CiBound, DataSheet, ResultCell, ResultSheet};

use curvebook_fit_models::error::FitError;
use curvebook_fit_models::types::HookContext;

/// Reason shown wherever R squared is left blank because the response does not vary.
const UNDEFINED_R_SQUARED_NOTE: &str = "R squared is undefined and left blank when Y does not vary, because there is no variation to explain.";

pub(super) fn ci_bounds_cell(lower: CiBound, upper: CiBound) -> ResultCell {
    let sanitize = |bound: CiBound| match bound {
        CiBound::Finite(v) if v.is_finite() => CiBound::Finite(v),
        CiBound::Open => CiBound::Open,
        CiBound::Finite(_) | CiBound::Unavailable => CiBound::Unavailable,
    };
    ResultCell::ConfidenceInterval { lower: sanitize(lower), upper: sanitize(upper) }
}

pub(super) fn format_percent_label(pct: f64) -> String {
    if !pct.is_finite() {
        return pct.to_string();
    }
    if (pct - pct.round()).abs() < 1e-9 {
        format!("{:.0}", pct.round())
    } else {
        let rounded = (pct * 1e9).round() / 1e9;
        format!("{rounded}")
    }
}

/// Execute either a [`AnalysisKind::LinearRegression`] or [`AnalysisKind::NonlinearRegression`]
/// [`AnalysisSpec`] against a [`DataSheet`] and return a populated [`ResultSheet`].
pub fn execute_analysis(spec: &AnalysisSpec, sheet: &DataSheet, hooks: &HookContext) -> Result<ResultSheet, FitError> {
    execute_analysis_cancellable(spec, sheet, hooks, None)
}

/// Execute a linear or nonlinear regression [`AnalysisSpec`] with cooperative cancellation.
pub fn execute_analysis_cancellable(
    spec: &AnalysisSpec,
    sheet: &DataSheet,
    hooks: &HookContext,
    cancelled: Option<&AtomicBool>,
) -> Result<ResultSheet, FitError> {
    if cancelled.is_some_and(|flag| flag.load(Ordering::Relaxed)) {
        return Err(FitError::Cancelled);
    }
    let mut result = match &spec.kind {
        AnalysisKind::LinearRegression(lin) => execute_linear_analysis(spec, lin, sheet)?,
        AnalysisKind::NonlinearRegression(nl) => execute_nonlinear_analysis_cancellable(spec, nl, sheet, hooks, cancelled)?,
        other => {
            return Err(FitError::InvalidParameter {
                name: "analysis.kind",
                reason: format!("Unsupported analysis kind `{}` for curvebook-fit", other.derive_auto_title()),
            });
        }
    };
    result.sort_cell_details();
    Ok(result)
}

pub(super) fn bounded_suffixed_str(base: &str, suffix: &str, max_bytes: usize) -> String {
    if base.len().saturating_add(suffix.len()) <= max_bytes {
        return format!("{base}{suffix}");
    }
    let keep = max_bytes.saturating_sub(suffix.len());
    let mut end = keep.min(base.len());
    while end > 0 && !base.is_char_boundary(end) {
        end -= 1;
    }
    let mut out = String::with_capacity(end.saturating_add(suffix.len()));
    if let Some(prefix) = base.get(..end) {
        out.push_str(prefix);
    }
    if out.len().saturating_add(suffix.len()) <= max_bytes {
        out.push_str(suffix);
    }
    out
}

#[inline]
pub(super) fn canonical_zero(x: f64) -> f64 {
    if x == 0.0 { 0.0 } else { x }
}

/// Format a diagnostic *P*-value for checklist/flag prose without emitting `"p = < 0.0001"`.
pub(super) fn format_p_eq_or_lt(p: f64) -> String {
    let formatted = curvebook_math::format_checklist_p_value(p);
    if formatted.starts_with('<') { format!("p {formatted}") } else { format!("p = {formatted}") }
}
