//! Predictor scale-mismatch diagnostics (`log10(X)` vs. linear concentration equations).
//!
//! Reference: Motulsky, H. J., & Christopoulos, A. (2004). *Fitting Models to Biological Data
//! Using Linear and Nonlinear Regression*. Oxford University Press.

use curvebook_doc::{ChecklistItem, ChecklistStatus, ResultSheet, format_significant_digits};

use crate::library::{ParametricModel, get_builtin_model};
use crate::types::{DataPoint, DatasetSeries};

/// Diagnostic warning emitted when a `log10(X)` dose–response or pharmacological equation is
/// applied to X values that appear to be raw (non-log10) concentrations (`EXT-01`).
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct RawXScaleWarning {
    /// Canonical built-in equation ID that expects `log10(X)` predictor values.
    pub equation_id: String,
    /// Suggested non-log counterpart built-in equation ID (e.g. `Some("agonist_vs_response_4pl")`),
    /// or `None` when the model only has a `log10(X)` formulation and `X` should be log10-transformed.
    pub suggested_equation_id: Option<String>,
    /// Minimum finite X value observed across the active datasets.
    pub min_x: f64,
    /// Maximum finite X value observed across the active datasets.
    pub max_x: f64,
    /// Plain-language explanation of why the X values look like raw concentrations.
    pub reason: String,
}

/// Return the non-log concentration counterpart for any paired built-in equation that expects
/// `X = log10(concentration)` (resolving common aliases such as `"4pl"`, `"5pl"`, `"ec50_3pl"`,
/// `"ic50_3pl"`, `"ecf"`, `"gaddum_schild"`).
#[must_use]
pub fn non_log_counterpart_equation_id(equation_id: &str) -> Option<&'static str> {
    let resolved = get_builtin_model(equation_id);
    let canonical = resolved.as_deref().map_or(equation_id, ParametricModel::id);
    match canonical {
        "log_agonist_vs_response_3pl" => Some("agonist_vs_response_3pl"),
        "log_agonist_vs_response_4pl" => Some("agonist_vs_response_4pl"),
        "log_agonist_vs_response_normalized" => Some("agonist_vs_response_normalized"),
        "log_agonist_vs_response_normalized_var" => Some("agonist_vs_response_normalized_var"),
        "log_agonist_vs_response_5pl" => Some("agonist_vs_response_5pl"),
        "log_agonist_vs_response_ecf" => Some("agonist_vs_response_ecf"),
        "log_inhibitor_vs_response_3pl" => Some("inhibitor_vs_response_3pl"),
        "log_inhibitor_vs_response_4pl" => Some("inhibitor_vs_response_4pl"),
        "log_inhibitor_vs_response_normalized" => Some("inhibitor_vs_response_normalized"),
        "log_inhibitor_vs_response_normalized_var" => Some("inhibitor_vs_response_normalized_var"),
        "absolute_ic50_4pl" => Some("absolute_ic50_4pl_conc"),
        "bell_shaped_dose_response" => Some("bell_shaped_dose_response_conc"),
        "biphasic_dose_response" => Some("biphasic_dose_response_conc"),
        "ec50_shift_gaddum_schild" => Some("ec50_shift_gaddum_schild_conc"),
        "ec50_shift_gaddum_schild_unity_log" => Some("ec50_shift_gaddum_schild_unity_conc"),
        "ec50_shift_ratio_log" => Some("ec50_shift_ratio_conc"),
        "allosteric_ec50_shift" => Some("allosteric_ec50_shift_conc"),
        "operational_model_agonist" => Some("operational_model_agonist_conc"),
        "operational_model_depletion_log" => Some("operational_model_depletion_conc"),
        _ => None,
    }
}

/// Return the `log10(concentration)` counterpart for any paired built-in non-log concentration
/// equation (the exact inverse of [`non_log_counterpart_equation_id`]).
#[must_use]
pub fn log_x_counterpart_equation_id(equation_id: &str) -> Option<&'static str> {
    let resolved = get_builtin_model(equation_id);
    let canonical = resolved.as_deref().map_or(equation_id, ParametricModel::id);
    match canonical {
        "agonist_vs_response_3pl" => Some("log_agonist_vs_response_3pl"),
        "agonist_vs_response_4pl" => Some("log_agonist_vs_response_4pl"),
        "agonist_vs_response_normalized" => Some("log_agonist_vs_response_normalized"),
        "agonist_vs_response_normalized_var" => Some("log_agonist_vs_response_normalized_var"),
        "agonist_vs_response_5pl" => Some("log_agonist_vs_response_5pl"),
        "agonist_vs_response_ecf" => Some("log_agonist_vs_response_ecf"),
        "inhibitor_vs_response_3pl" => Some("log_inhibitor_vs_response_3pl"),
        "inhibitor_vs_response_4pl" => Some("log_inhibitor_vs_response_4pl"),
        "inhibitor_vs_response_normalized" => Some("log_inhibitor_vs_response_normalized"),
        "inhibitor_vs_response_normalized_var" => Some("log_inhibitor_vs_response_normalized_var"),
        "absolute_ic50_4pl_conc" => Some("absolute_ic50_4pl"),
        "bell_shaped_dose_response_conc" => Some("bell_shaped_dose_response"),
        "biphasic_dose_response_conc" => Some("biphasic_dose_response"),
        "ec50_shift_gaddum_schild_conc" => Some("ec50_shift_gaddum_schild"),
        "ec50_shift_gaddum_schild_unity_conc" => Some("ec50_shift_gaddum_schild_unity_log"),
        "ec50_shift_ratio_conc" => Some("ec50_shift_ratio_log"),
        "allosteric_ec50_shift_conc" => Some("allosteric_ec50_shift"),
        "operational_model_agonist_conc" => Some("operational_model_agonist"),
        "operational_model_depletion_conc" => Some("operational_model_depletion_log"),
        _ => None,
    }
}

/// Return `true` when `equation_id` (or its alias) resolves to any of the built-in equations
/// expecting `X = log10(concentration)` (19 paired dose–response/shift/operational models plus
/// 11 competitive/allosteric binding models).
#[must_use]
pub fn is_log_x_equation_id(equation_id: &str) -> bool {
    if non_log_counterpart_equation_id(equation_id).is_some() {
        return true;
    }
    let resolved = get_builtin_model(equation_id);
    let canonical = resolved.as_deref().map_or(equation_id, ParametricModel::id);
    matches!(
        canonical,
        "one_site_fit_ki"
            | "one_site_fit_logic50"
            | "two_sites_fit_logic50"
            | "two_sites_fit_ki"
            | "homologous_one_site_competition"
            | "one_site_competition_ligand_depletion"
            | "allosteric_modulator_competition"
            | "classic_sigmoidal_dose_response"
            | "classic_sigmoidal_dose_response_variable_slope"
            | "classic_one_site_competition"
            | "classic_two_site_competition"
    )
}

/// Inspect a slice of predictor `X` values and return `(min_x, max_x, reason)` when they appear
/// to be on a raw (non-log10) concentration scale rather than `log10(X)` (`EXT-01`).
///
/// Triggers when at least 2 finite `X` values are present and any of the following hold:
/// - `max(X) > 20` (`10^20` exceeds realistic log10 concentrations),
/// - all `X >= 0` with strictly positive values spanning `>= 2` orders of magnitude (`max / min_pos >= 100`),
/// - all `X >= 0` with `0 < max(X) <= 1e-3` (e.g. raw molar concentrations `1e-9..1e-6`).
#[must_use]
pub fn detect_raw_non_log10_x_scale(xs: &[f64]) -> Option<(f64, f64, String)> {
    let mut count = 0_usize;
    let mut min_x = f64::INFINITY;
    let mut max_x = f64::NEG_INFINITY;
    let mut min_pos_x = f64::INFINITY;
    for &x in xs {
        if !x.is_finite() {
            continue;
        }
        count += 1;
        min_x = min_x.min(x);
        max_x = max_x.max(x);
        if x > 0.0 {
            min_pos_x = min_pos_x.min(x);
        }
    }
    if count < 2 {
        return None;
    }
    if max_x > 20.0 {
        return Some((
            min_x,
            max_x,
            format!(
                "Observed X values reach {} (> 20), which looks like raw/linear concentrations rather than log10(X).",
                format_significant_digits(max_x, 4)
            ),
        ));
    }
    if min_x >= 0.0 && max_x > 0.0 && max_x <= 1e-3 {
        return Some((
            min_x,
            max_x,
            format!(
                "Observed X values are small non-negative concentrations in [{}, {}], which look like raw molar/linear units rather than log10(X).",
                format_significant_digits(min_x, 4),
                format_significant_digits(max_x, 4)
            ),
        ));
    }
    if min_x >= 0.0 && min_pos_x.is_finite() && min_pos_x > 0.0 && max_x / min_pos_x >= 100.0 {
        return Some((
            min_x,
            max_x,
            format!(
                "Observed non-negative X values span >= 2 orders of magnitude ({} to {}), which looks like raw concentrations rather than log10(X).",
                format_significant_digits(min_pos_x, 4),
                format_significant_digits(max_x, 4)
            ),
        ));
    }
    None
}

/// Detect a mismatch when a `log10(X)` built-in equation is applied to raw/non-log10 `X` values
/// and suggest the corresponding non-log equation when one exists (`EXT-01`).
#[must_use]
pub fn detect_log_x_scale_mismatch(equation_id: &str, xs: &[f64]) -> Option<RawXScaleWarning> {
    if !is_log_x_equation_id(equation_id) {
        return None;
    }
    let (min_x, max_x, reason) = detect_raw_non_log10_x_scale(xs)?;
    let canonical = get_builtin_model(equation_id).map_or_else(|| equation_id.to_owned(), |m| m.id().to_owned());
    let suggested_equation_id = non_log_counterpart_equation_id(&canonical).map(str::to_owned);
    Some(RawXScaleWarning { equation_id: canonical, suggested_equation_id, min_x, max_x, reason })
}

/// Detect a bidirectional scale mismatch for paired dose–response equations (`EXT-01`, `R10.39`):
///
/// - For `log10(X)` equations, delegates directly to [`detect_log_x_scale_mismatch`] to warn when
///   `xs` looks like raw/linear concentrations.
/// - For non-log concentration equations paired with a `log10(X)` counterpart, warns when `xs`
///   contains negative values consistent with `log10(concentration)` rather than raw concentrations.
#[must_use]
pub fn detect_dose_response_x_scale_mismatch(equation_id: &str, xs: &[f64]) -> Option<RawXScaleWarning> {
    if is_log_x_equation_id(equation_id) {
        return detect_log_x_scale_mismatch(equation_id, xs);
    }
    let log_alt = log_x_counterpart_equation_id(equation_id)?;
    let mut count = 0_usize;
    let mut min_x = f64::INFINITY;
    let mut max_x = f64::NEG_INFINITY;
    for &x in xs {
        if !x.is_finite() {
            continue;
        }
        count += 1;
        min_x = min_x.min(x);
        max_x = max_x.max(x);
    }
    if count < 2 || min_x >= 0.0 || detect_raw_non_log10_x_scale(xs).is_some() {
        return None;
    }
    let canonical = get_builtin_model(equation_id).map_or_else(|| equation_id.to_owned(), |m| m.id().to_owned());
    Some(RawXScaleWarning {
        equation_id: canonical,
        suggested_equation_id: Some(log_alt.to_owned()),
        min_x,
        max_x,
        reason: format!(
            "Observed X values include negative numbers (min = {}), which look like log10(X) concentrations rather than raw concentrations.",
            format_significant_digits(min_x, 4)
        ),
    })
}

/// Dataset-slice convenience wrapper around [`detect_dose_response_x_scale_mismatch`] (`EXT-01`, `DELTA-sci-1`).
#[must_use]
pub fn detect_log_x_scale_mismatch_datasets(equation_id: &str, datasets: &[DatasetSeries]) -> Option<RawXScaleWarning> {
    let xs: Vec<f64> = datasets.iter().flat_map(|ds| ds.points.iter().map(DataPoint::x0)).collect();
    detect_dose_response_x_scale_mismatch(equation_id, &xs)
}

/// Choose a default 4PL dose–response equation appropriate for the observed `X` scale:
/// `"agonist_vs_response_4pl"` when `xs` looks like raw/non-log10 concentrations, otherwise
/// `"log_agonist_vs_response_4pl"` (`EXT-01`).
#[must_use]
pub fn suggested_default_dose_response_equation(xs: &[f64]) -> &'static str {
    if detect_raw_non_log10_x_scale(xs).is_some() { "agonist_vs_response_4pl" } else { "log_agonist_vs_response_4pl" }
}

pub(super) fn append_log_x_scale_warning_check(
    result: &mut ResultSheet,
    equation_id: &str,
    datasets: &[DatasetSeries],
    x_range_filter: Option<(Option<f64>, Option<f64>)>,
    y_range_filter: Option<(Option<f64>, Option<f64>)>,
) {
    let xs: Vec<f64> = datasets
        .iter()
        .flat_map(|ds| ds.points.iter())
        .filter(|pt| {
            let x0 = pt.x0();
            let x_ok =
                x_range_filter.is_none_or(|(lo, hi)| lo.is_none_or(|v| !v.is_finite() || x0 >= v) && hi.is_none_or(|v| !v.is_finite() || x0 <= v));
            let y_ok = y_range_filter
                .is_none_or(|(lo, hi)| lo.is_none_or(|v| !v.is_finite() || pt.y >= v) && hi.is_none_or(|v| !v.is_finite() || pt.y <= v));
            x_ok && y_ok
        })
        .map(DataPoint::x0)
        .collect();
    if let Some(warn) = detect_dose_response_x_scale_mismatch(equation_id, &xs) {
        let is_log_eq = is_log_x_equation_id(equation_id);
        let (assumption, metric, explanation) = if is_log_eq {
            let (metric, explanation) = match &warn.suggested_equation_id {
                Some(alt) => (
                    format!("X in [{}, {}]; suggested: {alt}", format_significant_digits(warn.min_x, 4), format_significant_digits(warn.max_x, 4)),
                    format!(
                        "{} Switch to the non-log counterpart `{alt}` for raw concentration X values, or transform X to log10(X) before fitting `{}`.",
                        warn.reason, warn.equation_id
                    ),
                ),
                None => (
                    format!(
                        "X in [{}, {}]; transform X to log10(X)",
                        format_significant_digits(warn.min_x, 4),
                        format_significant_digits(warn.max_x, 4)
                    ),
                    format!("{} Transform X to log10(X) before fitting `{}`.", warn.reason, warn.equation_id),
                ),
            };
            ("X-axis scale matches log10(X) equation".to_owned(), metric, explanation)
        } else {
            let (metric, explanation) = match &warn.suggested_equation_id {
                Some(alt) => (
                    format!("X in [{}, {}]; suggested: {alt}", format_significant_digits(warn.min_x, 4), format_significant_digits(warn.max_x, 4)),
                    format!(
                        "{} Switch to the log10(X) counterpart `{alt}` for log-transformed X values, or transform X to raw concentrations (10^X) before fitting `{}`.",
                        warn.reason, warn.equation_id
                    ),
                ),
                None => (
                    format!(
                        "X in [{}, {}]; transform X to raw concentrations",
                        format_significant_digits(warn.min_x, 4),
                        format_significant_digits(warn.max_x, 4)
                    ),
                    format!("{} Transform X to raw concentrations before fitting `{}`.", warn.reason, warn.equation_id),
                ),
            };
            ("X-axis scale matches concentration equation".to_owned(), metric, explanation)
        };
        result.checklist.push(ChecklistItem {
            assumption,
            status: ChecklistStatus::Warn,
            diagnostic_metric: Some(metric),
            explanation,
            remediation: None,
        });
    }
}
