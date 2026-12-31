//! Nonlinear parameter, derived-scalar, and goodness-of-fit result tabs.
//!
//! Reference: Ratkowsky, D. A. (1990). *Handbook of Nonlinear Regression Models*. Marcel Dekker.

use std::collections::{HashMap, HashSet};

use curvebook_doc::result_builder::{TabBuilder, count_cell, num_cell, opt_num_cell, p_cell_opt_stars, text_cell};
use curvebook_doc::{
    CiBound, FitFlagRules, IdentifiabilityMode, NonlinearFitSpec, ResultCell, ResultCellDetail, ResultScalarEntry, ResultSheet, ResultTabKind,
    format_significant_digits,
};
use curvebook_math::PValueFormat;

use super::{UNDEFINED_R_SQUARED_NOTE, ci_bounds_cell, collect_boundary_hits, format_percent_label, summarize_active_constraints};
use crate::diagnostics::{HomoscedasticityResult, NormalityTestResult, RunsTestResult};
use crate::solver::{FitFlagOutcome, FittedDatasetResult, FittedParameterSummary, NonlinearFitResult, PoissonNonlinearGof};
use curvebook_fit_models::error::{FitError, FitIdentifiability, FitStatus, ParameterNote};
use curvebook_fit_models::types::per_dataset_parameter_key;

/// Display names for the fitted datasets, keyed by zero-based source column index.
///
/// Each dataset shows its column title. A blank title falls back to `DS n` (one-based column
/// number), and names shared by several datasets, compared trimmed and case-insensitively, get
/// ` (DS n)` appended so every row label stays unique. These names are display-only: scalar keys,
/// hooks, and equation annotations keep using the parameter name plus `data_set_index`.
pub(super) fn dataset_display_names(fit: &NonlinearFitResult) -> HashMap<usize, String> {
    let fallback = |idx: usize| format!("DS{}", idx.saturating_add(1));
    let base: Vec<(usize, String)> = fit
        .datasets
        .iter()
        .map(|d| {
            let title = d.label.trim();
            (d.data_set_index, if title.is_empty() { fallback(d.data_set_index) } else { title.to_owned() })
        })
        .collect();
    let mut counts: HashMap<String, usize> = HashMap::new();
    for (_, name) in &base {
        *counts.entry(name.to_lowercase()).or_insert(0) += 1;
    }
    base.into_iter()
        .map(|(idx, name)| {
            let shared = counts.get(&name.to_lowercase()).copied().unwrap_or(0) > 1;
            let shown = if shared { format!("{name} ({})", fallback(idx)) } else { name };
            (idx, shown)
        })
        .collect()
}

/// Row label for a fitted parameter: the bare name for single-dataset fits, otherwise
/// `"{name} [{dataset display name}]"` (for example `"LogEC50 [VEHICLE]"`).
pub(super) fn parameter_display_label(
    fit: &NonlinearFitResult,
    ds_names: &HashMap<usize, String>,
    name: &str,
    dataset_index: Option<usize>,
) -> String {
    match dataset_index {
        Some(d) if fit.datasets.len() > 1 => {
            let ds = ds_names.get(&d).cloned().unwrap_or_else(|| format!("DS{}", d.saturating_add(1)));
            format!("{name} [{ds}]")
        }
        _ => name.to_owned(),
    }
}

/// Row label for a fixed constant. Per-dataset constants are stored under their stable key
/// (`"AntagConc [DS1]"`), which is matched exactly against [`per_dataset_parameter_key`] and
/// shown with the dataset's display name; any other constant keeps its name.
pub(super) fn fixed_constant_display_label(fit: &NonlinearFitResult, ds_names: &HashMap<usize, String>, key: &str) -> String {
    if fit.datasets.len() > 1 {
        for ds in &fit.datasets {
            for pname in &ds.param_names {
                if per_dataset_parameter_key(pname, ds.data_set_index) == key {
                    return parameter_display_label(fit, ds_names, pname, Some(ds.data_set_index));
                }
            }
        }
    }
    key.to_owned()
}

pub(super) fn nonlinear_uses_weighted_objective(fit: &NonlinearFitResult, nl_spec: &NonlinearFitSpec) -> bool {
    if fit.is_robust_cauchy() || nl_spec.method == curvebook_doc::FitMethod::RobustCauchy {
        return false;
    }
    nl_spec.weighting != curvebook_doc::WeightingScheme::None
        || fit.fit_method == curvebook_doc::FitMethod::PoissonDeviance
        || (fit.weighted_ss - fit.rss).abs() > 1e-12 * fit.rss.abs().max(fit.weighted_ss.abs()).max(f64::MIN_POSITIVE)
}

pub(super) fn validate_fit_flag_rules(rules: &FitFlagRules) -> Result<(), FitError> {
    if rules.min_r_squared.is_some_and(|v| !(0.0..=1.0).contains(&v)) {
        return Err(FitError::InvalidParameter {
            name: "fit_flag_rules.min_r_squared",
            reason: "min_r_squared must be a finite number in [0, 1]".to_owned(),
        });
    }
    if rules.max_dependency.is_some_and(|v| !(0.0..=1.0).contains(&v)) {
        return Err(FitError::InvalidParameter {
            name: "fit_flag_rules.max_dependency",
            reason: "max_dependency must be a finite number in [0, 1]".to_owned(),
        });
    }
    if rules.min_normality_p.is_some_and(|v| !v.is_finite() || v <= 0.0 || v >= 1.0) {
        return Err(FitError::InvalidParameter {
            name: "fit_flag_rules.min_normality_p",
            reason: "min_normality_p must be a finite probability in (0, 1)".to_owned(),
        });
    }
    if rules.min_runs_or_lof_p.is_some_and(|v| !v.is_finite() || v <= 0.0 || v >= 1.0) {
        return Err(FitError::InvalidParameter {
            name: "fit_flag_rules.min_runs_or_lof_p",
            reason: "min_runs_or_lof_p must be a finite probability in (0, 1)".to_owned(),
        });
    }
    Ok(())
}

fn fmt_fit_scalar(value: f64, sig_figs: Option<u8>) -> String {
    format_significant_digits(value, sig_figs.unwrap_or(6))
}

pub(super) fn dataset_ci_unavailable(fit: &NonlinearFitResult, dataset_index: Option<usize>) -> bool {
    if let Some(ds) = dataset_index.and_then(|idx| fit.datasets.iter().find(|d| d.data_set_index == idx)) {
        return ds.df == 0 || !ds.is_converged_or_ambiguous();
    }
    fit.df == 0 || !fit.status.is_converged_or_ambiguous()
}

pub(super) fn dataset_failure_short_status(ds: &FittedDatasetResult) -> &'static str {
    match ds.status {
        FitStatus::Converged => "Converged",
        FitStatus::Ambiguous => "Ambiguous",
        FitStatus::HitMaxIters => "Not converged (max iterations)",
        FitStatus::Diverged => "Not converged (diverged)",
        FitStatus::BadInitialValues => "Failed (bad initial values)",
        FitStatus::ImpossibleWeights => "Failed (impossible weights)",
        FitStatus::InsufficientData => "Failed (insufficient data)",
        FitStatus::NotFitted => "Not fitted",
    }
}

pub(super) fn dataset_failure_cell_text(ds: &FittedDatasetResult) -> &'static str {
    match ds.status {
        FitStatus::Converged | FitStatus::Ambiguous | FitStatus::NotFitted => "",
        FitStatus::HitMaxIters | FitStatus::Diverged => "Not converged",
        FitStatus::BadInitialValues => "Failed (bad initial values)",
        FitStatus::ImpossibleWeights => "Failed (impossible weights)",
        FitStatus::InsufficientData => "Failed (insufficient data)",
    }
}

pub(super) fn dataset_failure_detail(ds: &FittedDatasetResult, raw_iterate: Option<f64>, sig_figs: Option<u8>) -> String {
    let mut parts = vec![format!("Fit status: {}", dataset_failure_short_status(ds))];
    if let Some(reason) = ds.failure_reason.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        parts.push(reason.to_owned());
    } else if ds.status == FitStatus::HitMaxIters && ds.iterations > 0 {
        parts.push(format!("Reached maximum iteration limit ({})", ds.iterations));
    }
    if let Some(raw) = raw_iterate.filter(|v| v.is_finite()) {
        parts.push(format!("last solver iterate = {}", fmt_fit_scalar(raw, sig_figs)));
    }
    parts.join("; ")
}

/// Relative span threshold (`(upper - lower) > VERY_WIDE_CI_SPAN_FACTOR * max(|estimate|, 1)`)
/// above which a finite confidence interval on an identifiability-flagged parameter is reported as
/// `"Very wide"` instead of printing misleading astronomically wide bounds.
const VERY_WIDE_CI_SPAN_FACTOR: f64 = 1_000.0;

pub(super) fn is_ambiguous_param_estimate(p: &FittedParameterSummary, fit: &NonlinearFitResult, mode: Option<IdentifiabilityMode>) -> bool {
    if matches!(mode, Some(IdentifiabilityMode::ReportAll)) || !p.estimate.is_finite() {
        return false;
    }
    p.notes.contains(&ParameterNote::Ambiguous)
        || (matches!(mode, Some(IdentifiabilityMode::IdentifyAmbiguousFits))
            && param_dataset_ambiguous(fit, p)
            && (!p.se.is_finite() || p.dependency > 0.9999 || p.notes.contains(&ParameterNote::UnboundedCi)))
}

pub(super) fn is_very_wide_ci(p: &FittedParameterSummary, fit: &NonlinearFitResult, mode: Option<IdentifiabilityMode>) -> bool {
    if matches!(mode, Some(IdentifiabilityMode::ReportAll)) {
        return false;
    }
    let flagged = is_ambiguous_param_estimate(p, fit, mode) || p.notes.contains(&ParameterNote::Unstable);
    if !flagged {
        return false;
    }
    match (p.ci_lower, p.ci_upper) {
        (CiBound::Finite(lo), CiBound::Finite(hi)) => {
            let span = hi - lo;
            let scale = if p.estimate.is_finite() && p.estimate.abs() > 0.0 { p.estimate.abs() } else { 1.0 };
            !span.is_finite() || span > VERY_WIDE_CI_SPAN_FACTOR * scale
        }
        (CiBound::Open, CiBound::Open) => p.se.is_finite(),
        _ => false,
    }
}

pub(super) fn format_very_wide_ci_detail(p: &FittedParameterSummary, sig_figs: Option<u8>) -> String {
    let mut parts = vec![String::from("Very wide confidence interval on identifiability-flagged parameter")];
    if let (CiBound::Finite(lo), CiBound::Finite(hi)) = (p.ci_lower, p.ci_upper) {
        parts.push(format!("raw CI = [{}, {}]", fmt_fit_scalar(lo, sig_figs), fmt_fit_scalar(hi, sig_figs)));
    } else if matches!(p.ci_lower, CiBound::Open) && matches!(p.ci_upper, CiBound::Open) {
        parts.push(String::from("profile-likelihood interval unbounded on both sides"));
    }
    if p.se.is_finite() {
        parts.push(format!("raw SE = {}", fmt_fit_scalar(p.se, sig_figs)));
    }
    if p.dependency.is_finite() {
        parts.push(format!("Dependency = {:.4}", p.dependency));
    }
    parts.join("; ")
}

pub(super) fn nonlinear_param_ci_cell(fit: &NonlinearFitResult, nl_spec: &NonlinearFitSpec, p: &FittedParameterSummary) -> ResultCell {
    if dataset_ci_unavailable(fit, p.dataset_index)
        || fit.is_robust_cauchy()
        || !p.inference_availability.is_available()
        || (!nl_spec.profile_likelihood_ci && (!p.se.is_finite() || fit.covariance.covariance_matrix.is_empty()))
        || (!p.se.is_finite() && matches!(p.ci_lower, CiBound::Open) && matches!(p.ci_upper, CiBound::Open))
        || matches!((p.ci_lower, p.ci_upper), (CiBound::Finite(lo), CiBound::Finite(hi)) if !lo.is_finite() || !hi.is_finite() || lo >= hi)
    {
        return ResultCell::ConfidenceInterval { lower: CiBound::Unavailable, upper: CiBound::Unavailable };
    }
    if is_very_wide_ci(p, fit, nl_spec.effective_identifiability_mode()) {
        return text_cell("Very wide");
    }
    ci_bounds_cell(p.ci_lower, p.ci_upper)
}

pub(super) fn dataset_convergence_summary(fit: &NonlinearFitResult) -> Option<String> {
    let total = fit.datasets.len();
    if total <= 1 {
        return None;
    }
    let mut converged = 0_usize;
    let mut ambiguous = 0_usize;
    let mut not_converged = 0_usize;
    for ds in &fit.datasets {
        if !matches!(ds.status, FitStatus::Converged | FitStatus::Ambiguous) {
            not_converged += 1;
        } else if ds.ambiguous || matches!(ds.identifiability, FitIdentifiability::Ambiguous { .. }) || ds.status == FitStatus::Ambiguous {
            ambiguous += 1;
        } else {
            converged += 1;
        }
    }
    let mut parts = vec![format!("{converged} of {total} converged")];
    if ambiguous > 0 {
        parts.push(format!("{ambiguous} ambiguous"));
    }
    if not_converged > 0 {
        parts.push(format!("{not_converged} not converged"));
    }
    Some(parts.join("; "))
}

pub(super) fn format_unstable_detail(p: &FittedParameterSummary, sig_figs: Option<u8>) -> String {
    let raw_str = if p.estimate.is_finite() { fmt_fit_scalar(p.estimate, sig_figs) } else { String::from("non-finite") };
    let mut parts = vec![format!("Unstable estimate; raw solver iterate = {raw_str}")];
    if p.se.is_finite() {
        parts.push(format!("raw SE = {}", fmt_fit_scalar(p.se, sig_figs)));
    }
    if p.dependency.is_finite() {
        parts.push(format!("Dependency = {:.4}", p.dependency));
    }
    parts.join("; ")
}

pub(super) fn param_dataset_ambiguous(fit: &NonlinearFitResult, p: &FittedParameterSummary) -> bool {
    p.dataset_index.and_then(|idx| fit.datasets.iter().find(|d| d.data_set_index == idx)).map_or(fit.covariance.ambiguous, |ds| ds.ambiguous)
}

pub(super) fn should_mask_parameter_as_unstable(p: &FittedParameterSummary, fit: &NonlinearFitResult, mode: Option<IdentifiabilityMode>) -> bool {
    match mode {
        Some(IdentifiabilityMode::ReportAll) => false,
        Some(IdentifiabilityMode::IdentifyAmbiguousFits) => p.notes.contains(&ParameterNote::Unstable) || !p.estimate.is_finite(),
        Some(IdentifiabilityMode::IdentifyUnstableParameters) | None => {
            p.notes.contains(&ParameterNote::Unstable)
                || !p.estimate.is_finite()
                || (param_dataset_ambiguous(fit, p)
                    && !p.se.is_finite()
                    && (p.notes.contains(&ParameterNote::Ambiguous)
                        || !matches!((p.ci_lower, p.ci_upper), (CiBound::Unavailable, CiBound::Unavailable))))
        }
    }
}

pub(super) fn append_nonlinear_parameter_tab(result: &mut ResultSheet, fit: &NonlinearFitResult, nl_spec: &NonlinearFitSpec) {
    let is_robust = fit.is_robust_cauchy() || nl_spec.method == curvebook_doc::FitMethod::RobustCauchy;
    let show_se = nl_spec.should_show_standard_errors() || is_robust;
    let ident_mode = nl_spec.effective_identifiability_mode();
    let unstable_as_text = !matches!(ident_mode, Some(IdentifiabilityMode::IdentifyAmbiguousFits | IdentifiabilityMode::ReportAll));
    let sig_figs = nl_spec.output_significant_digits;
    let ci_header = format!("{}% Confidence Interval", format_percent_label(result.analysis.confidence_level.percent()));
    let mut tab =
        if show_se {
            TabBuilder::new("nonlinear_parameters", "Best-Fit Values & Confidence Intervals", ResultTabKind::ParametersAndConfidenceIntervals)
                .headers(["Best-fit value", "Std. Error", ci_header.as_str(), "Dependency", "Hougaard |g1|"])
        } else {
            TabBuilder::new("nonlinear_parameters", "Best-Fit Values & Confidence Intervals", ResultTabKind::ParametersAndConfidenceIntervals)
                .headers(["Best-fit value", ci_header.as_str(), "Dependency", "Hougaard |g1|"])
        };
    let mut emitted_scalars: HashSet<(String, Option<usize>)> = HashSet::new();
    let ds_names = dataset_display_names(fit);

    for (row_idx, p) in fit.parameters.iter().enumerate() {
        let mut label = parameter_display_label(fit, &ds_names, &p.name, p.dataset_index);
        let param_ds = p.dataset_index.and_then(|idx| fit.datasets.iter().find(|d| d.data_set_index == idx));
        let failed_ds = param_ds.filter(|ds| !ds.is_converged_or_ambiguous() && ds.status != FitStatus::NotFitted);
        if let Some(ds) = failed_ds {
            if p.notes.contains(&ParameterNote::Unstable) {
                label.push_str(" (Unstable)");
            }
            let status_cell = text_cell(dataset_failure_cell_text(ds));
            let ci_unavail = ci_bounds_cell(CiBound::Unavailable, CiBound::Unavailable);
            if show_se {
                tab.push_row(label, [status_cell, ResultCell::Empty, ci_unavail, ResultCell::Empty, ResultCell::Empty]);
            } else {
                tab.push_row(label, [status_cell, ci_unavail, ResultCell::Empty, ResultCell::Empty]);
            }
            result.cell_details.push(ResultCellDetail {
                tab_id: String::from("nonlinear_parameters"),
                row: row_idx,
                col: 0,
                raw_value: p.estimate.is_finite().then_some(p.estimate),
                detail: dataset_failure_detail(ds, p.estimate.is_finite().then_some(p.estimate), sig_figs),
            });
            emitted_scalars.insert((p.name.to_ascii_lowercase(), p.dataset_index));
            continue;
        }
        let flagged_unstable = should_mask_parameter_as_unstable(p, fit, ident_mode);
        if p.notes.contains(&ParameterNote::Unstable) || (flagged_unstable && unstable_as_text) {
            label.push_str(" (Unstable)");
        }
        let prefix = (!flagged_unstable && is_ambiguous_param_estimate(p, fit, ident_mode)).then(|| "~".to_owned());
        if is_robust || !p.inference_availability.is_available() {
            let na = text_cell("Not applicable");
            if show_se {
                tab.push_row(label, [ResultCell::Number { value: p.estimate, prefix, units: None }, na.clone(), na.clone(), na.clone(), na]);
            } else {
                tab.push_row(label, [ResultCell::Number { value: p.estimate, prefix, units: None }, na.clone(), na.clone(), na]);
            }
        } else if flagged_unstable && unstable_as_text {
            let u_cell = text_cell("Unstable");
            if show_se {
                tab.push_row(label, [u_cell.clone(), u_cell.clone(), u_cell, num_cell(p.dependency), num_cell(p.hougaard_g1.abs())]);
            } else {
                tab.push_row(label, [u_cell.clone(), u_cell, num_cell(p.dependency), num_cell(p.hougaard_g1.abs())]);
            }
            result.cell_details.push(ResultCellDetail {
                tab_id: String::from("nonlinear_parameters"),
                row: row_idx,
                col: 0,
                raw_value: p.estimate.is_finite().then_some(p.estimate),
                detail: format_unstable_detail(p, sig_figs),
            });
        } else {
            let ci_cell = nonlinear_param_ci_cell(fit, nl_spec, p);
            let ci_col = if show_se { 2 } else { 1 };
            if matches!(&ci_cell, ResultCell::Text(s) if s == "Very wide") {
                result.cell_details.push(ResultCellDetail {
                    tab_id: String::from("nonlinear_parameters"),
                    row: row_idx,
                    col: ci_col,
                    raw_value: p.se.is_finite().then_some(p.se),
                    detail: format_very_wide_ci_detail(p, sig_figs),
                });
            } else if p.notes.contains(&ParameterNote::HitLowerBound) || p.notes.contains(&ParameterNote::HitUpperBound) {
                let bound_phrase = match (p.notes.contains(&ParameterNote::HitLowerBound), p.notes.contains(&ParameterNote::HitUpperBound)) {
                    (true, true) => "configured lower and upper bounds",
                    (true, false) => "configured lower bound",
                    (false, true) => "configured upper bound",
                    (false, false) => "configured bound",
                };
                result.cell_details.push(ResultCellDetail {
                    tab_id: String::from("nonlinear_parameters"),
                    row: row_idx,
                    col: ci_col,
                    raw_value: p.estimate.is_finite().then_some(p.estimate),
                    detail: format!(
                        "{} converged onto its {bound_phrase}; an open or one-sided confidence interval reflects the active constraint.",
                        p.name
                    ),
                });
            }
            if show_se {
                tab.push_row(
                    label,
                    [
                        ResultCell::Number { value: p.estimate, prefix, units: None },
                        num_cell(p.se),
                        ci_cell,
                        num_cell(p.dependency),
                        num_cell(p.hougaard_g1.abs()),
                    ],
                );
            } else {
                tab.push_row(
                    label,
                    [ResultCell::Number { value: p.estimate, prefix, units: None }, ci_cell, num_cell(p.dependency), num_cell(p.hougaard_g1.abs())],
                );
            }
        }
        emitted_scalars.insert((p.name.to_ascii_lowercase(), p.dataset_index));
        if !(flagged_unstable && unstable_as_text) && p.estimate.is_finite() {
            result.scalars.push(ResultScalarEntry { key: p.name.clone(), data_set_index: p.dataset_index, value: p.estimate, units: None });
        }
    }

    for (name, val, _) in &fit.fixed_constants {
        let row_label = format!("{} (Constant)", fixed_constant_display_label(fit, &ds_names, name));
        if show_se {
            tab.push_row(row_label, [num_cell(*val), ResultCell::Empty, text_cell("Fixed"), ResultCell::Empty, ResultCell::Empty]);
        } else {
            tab.push_row(row_label, [num_cell(*val), text_cell("Fixed"), ResultCell::Empty, ResultCell::Empty]);
        }
        emitted_scalars.insert((name.to_ascii_lowercase(), None));
        result.scalars.push(ResultScalarEntry { key: name.clone(), data_set_index: None, value: *val, units: None });
    }

    // Emit raw per-dataset parameter names for per-dataset fixed constants (`HotNM [DS1]`,
    // `AntagConc [DS1]`) with `data_set_index: Some(ds_res.data_set_index)` so TeX substitution
    // and scalar lookups resolve each dataset's constant cleanly.
    for ds_res in &fit.datasets {
        if !ds_res.is_converged_or_ambiguous() && ds_res.status != FitStatus::NotFitted {
            continue;
        }
        for (pname, &pval) in ds_res.param_names.iter().zip(ds_res.params.iter()) {
            if !pval.is_finite() {
                continue;
            }
            let lower = pname.to_ascii_lowercase();
            if !emitted_scalars.contains(&(lower.clone(), None)) && !emitted_scalars.contains(&(lower.clone(), Some(ds_res.data_set_index))) {
                emitted_scalars.insert((lower, Some(ds_res.data_set_index)));
                result.scalars.push(ResultScalarEntry { key: pname.clone(), data_set_index: Some(ds_res.data_set_index), value: pval, units: None });
            }
        }
    }

    for note in build_nonlinear_parameter_footnotes(fit, nl_spec, is_robust, show_se, sig_figs) {
        tab.push_footnote(note);
    }
    result.tabs.push(tab.build());
    append_nonlinear_derived_tab(result, fit, &ds_names, show_se, is_robust);
}

fn build_nonlinear_parameter_footnotes(
    fit: &NonlinearFitResult,
    nl_spec: &NonlinearFitSpec,
    is_robust: bool,
    show_se: bool,
    sig_figs: Option<u8>,
) -> Vec<String> {
    if nl_spec.plot_function_only || fit.status == FitStatus::NotFitted {
        let mut notes = vec![String::from("Status: Not fitted (curve plotted from entered parameters; no regression fit was run)")];
        let active_constraints = summarize_active_constraints(nl_spec);
        if !active_constraints.is_empty() {
            notes.push(format!("Active constraints: {}.", active_constraints.clauses.join("; ")));
        }
        return notes;
    }
    let status_part = if let Some(conv_summary) = dataset_convergence_summary(fit) {
        if fit.has_partial_independent_convergence() {
            format!("Status: Partial convergence ({conv_summary})")
        } else {
            format!("Status: {:?} ({conv_summary})", fit.status)
        }
    } else {
        format!("Status: {:?}", fit.status)
    };
    let r2_str = if fit.r_squared.is_finite() { fmt_fit_scalar(fit.r_squared, sig_figs) } else { String::from("N/A") };
    let sy_x_str = if is_robust {
        String::from("Not applicable (NotApplicableInRobustMode)")
    } else if fit.rsd.is_finite() {
        fmt_fit_scalar(fit.rsd, sig_figs)
    } else {
        String::from("N/A (DF = 0)")
    };
    let rss_str = if fit.rss.is_finite() { fmt_fit_scalar(fit.rss, sig_figs) } else { String::from("N/A") };

    let mut metrics = vec![status_part, format!("R\u{00b2} = {r2_str}"), format!("DF = {}", fit.df), format!("Sy.x = {sy_x_str}")];
    if is_robust && let Some(rsdr) = fit.rsdr.filter(|v| v.is_finite()) {
        metrics.push(format!("RSDR = {}", fmt_fit_scalar(rsdr, sig_figs)));
    }
    metrics.push(format!("RSS = {rss_str}"));
    metrics.push(format!("Iterations = {}", fit.iterations));
    if nonlinear_uses_weighted_objective(fit, nl_spec) && fit.weighted_ss.is_finite() {
        let obj_lbl = if fit.fit_method == curvebook_doc::FitMethod::PoissonDeviance { "Poisson Deviance" } else { "Weighted SS" };
        metrics.push(format!("{obj_lbl} = {}", fmt_fit_scalar(fit.weighted_ss, sig_figs)));
    }
    let mut summary_note = metrics.join(" \u{00b7} ");
    if fit.has_partial_independent_convergence() {
        summary_note.push_str(" (summary statistics pooled over converged datasets only)");
    }

    let mut notes = vec![summary_note];
    if !show_se && !is_robust {
        notes.push(String::from(
            "Asymptotic SEs omitted under profile-likelihood CIs (enable \"Show Std. Error column\" under Output \u{203a} Advanced in Parameters or switch to Wald CIs to display).",
        ));
    }
    let active_constraints = summarize_active_constraints(nl_spec);
    let boundary_hits = collect_boundary_hits(fit);
    if !active_constraints.is_empty() || !boundary_hits.is_empty() {
        let mut parts = Vec::new();
        if !active_constraints.is_empty() {
            parts.push(format!("Active constraints: {}", active_constraints.clauses.join("; ")));
        }
        if !boundary_hits.is_empty() {
            let hit_desc: Vec<String> = boundary_hits.iter().map(|h| format!("{} (at {})", h.display_label, h.bound_kind_phrase())).collect();
            parts.push(format!("Boundary reached: {}", hit_desc.join(", ")));
        }
        notes.push(format!("{}.", parts.join(". ")));
    }
    notes
}

pub(super) fn append_nonlinear_derived_tab(
    result: &mut ResultSheet,
    fit: &NonlinearFitResult,
    ds_names: &HashMap<usize, String>,
    show_se: bool,
    is_robust: bool,
) {
    // Emit a companion derived-values tab surfacing computed `DerivedScalar` SE & CI (`FT-7`).
    let has_derived = fit.derived_scalars.iter().any(|list| list.iter().any(|d| d.value.is_finite()));
    if !has_derived {
        return;
    }
    let ci_header = format!("{}% Confidence Interval", format_percent_label(result.analysis.confidence_level.percent()));
    let mut dtab = if show_se {
        TabBuilder::new("nonlinear_derived", "Derived Values & Confidence Intervals", ResultTabKind::ParametersAndConfidenceIntervals).headers([
            "Best-fit value",
            "Std. Error",
            ci_header.as_str(),
            "Units",
        ])
    } else {
        TabBuilder::new("nonlinear_derived", "Derived Values & Confidence Intervals", ResultTabKind::ParametersAndConfidenceIntervals).headers([
            "Best-fit value",
            ci_header.as_str(),
            "Units",
        ])
    };
    for (idx, ds_res) in fit.datasets.iter().enumerate() {
        let Some(derived) = fit.derived_scalars.get(idx) else {
            continue;
        };
        let ci_unavail = is_robust || dataset_ci_unavailable(fit, Some(ds_res.data_set_index));
        for d in derived {
            if !d.value.is_finite() {
                continue;
            }
            let lbl = parameter_display_label(fit, ds_names, &d.name, Some(ds_res.data_set_index));
            let units_cell = d.units.as_deref().map_or(ResultCell::Empty, text_cell);
            if is_robust {
                let na = text_cell("Not applicable");
                if show_se {
                    dtab.push_row(lbl, [num_cell(d.value), na.clone(), na, units_cell]);
                } else {
                    dtab.push_row(lbl, [num_cell(d.value), na, units_cell]);
                }
            } else {
                let se_cell = if ci_unavail { ResultCell::Empty } else { opt_num_cell(d.se.filter(|v| v.is_finite())) };
                let ci_cell = derived_scalar_ci_cell(d, ci_unavail);
                if show_se {
                    dtab.push_row(lbl, [num_cell(d.value), se_cell, ci_cell, units_cell]);
                } else {
                    dtab.push_row(lbl, [num_cell(d.value), ci_cell, units_cell]);
                }
            }
        }
    }
    result.tabs.push(dtab.build());
}

pub(super) fn derived_scalar_ci_cell(d: &curvebook_fit_models::types::DerivedScalar, ci_unavail: bool) -> ResultCell {
    if ci_unavail {
        return ci_bounds_cell(CiBound::Unavailable, CiBound::Unavailable);
    }
    match (d.ci_lower.filter(|v| v.is_finite()), d.ci_upper.filter(|v| v.is_finite())) {
        (Some(lo), Some(hi)) if lo < hi => ci_bounds_cell(CiBound::Finite(lo), CiBound::Finite(hi)),
        _ => ci_bounds_cell(CiBound::Unavailable, CiBound::Unavailable),
    }
}

/// Fill the nonlinear result tabs and checklist. Checklist thresholds are heuristics, not
/// published cut-offs: `Dependency > 0.99` warns of near-redundant parameters (the dependency
/// measure is described by Motulsky & Christopoulos 2004), and `|g1| > 1` flags strong
/// nonlinearity on the interpretation scale for Hougaard's skewness given by Ratkowsky (1990).
fn evaluate_dataset_fit_flags(fit: &NonlinearFitResult, ds: &FittedDatasetResult, rules: &FitFlagRules) -> crate::solver::FitFlagOutcome {
    if !ds.is_converged_or_ambiguous() {
        let reason = ds.failure_reason.clone().unwrap_or_else(|| format!("Fit status: {}.", dataset_failure_short_status(ds)));
        return crate::solver::FitFlagOutcome { flagged: true, reasons: vec![reason] };
    }
    let mut reasons = Vec::new();
    if let Some(min_r2) = rules.min_r_squared
        && ds.r_squared.is_finite()
        && ds.r_squared < min_r2
    {
        reasons.push(format!("R² = {:.4} is below threshold {min_r2:.4}.", ds.r_squared));
    }
    if let Some(min_n) = rules.min_observations
        && ds.n_obs < min_n
    {
        reasons.push(format!("Observations analyzed = {} is below threshold {min_n}.", ds.n_obs));
    }
    if let Some(max_dep) = rules.max_dependency {
        let max_d = fit
            .parameters
            .iter()
            .filter(|p| p.dataset_index == Some(ds.data_set_index) || p.dataset_index.is_none())
            .map(|p| p.dependency)
            .filter(|v| v.is_finite())
            .fold(0.0_f64, f64::max);
        if max_d > max_dep {
            reasons.push(format!("Maximum dependency = {max_d:.4} exceeds threshold {max_dep:.4}."));
        }
    }
    if let Some(min_norm_p) = rules.min_normality_p {
        for norm in [&ds.normality, &ds.normality_anderson_darling, &ds.normality_lilliefors_ks].into_iter().flatten() {
            if norm.p_value.is_finite() && norm.p_value < min_norm_p {
                reasons.push(format!(
                    "{} normality {} is below threshold {}.",
                    norm.test_name,
                    super::format_p_eq_or_lt(norm.p_value),
                    curvebook_math::format_adaptive_scalar(min_norm_p, 4)
                ));
            }
        }
    }
    if let Some(min_lof_p) = rules.min_runs_or_lof_p {
        if let Some(runs) = &ds.runs_test
            && runs.p_too_few_runs.is_finite()
            && runs.p_too_few_runs < min_lof_p
        {
            reasons.push(format!(
                "Runs test {} is below threshold {}.",
                super::format_p_eq_or_lt(runs.p_too_few_runs),
                curvebook_math::format_adaptive_scalar(min_lof_p, 4)
            ));
        }
        if let Some(lof) = &ds.lack_of_fit
            && lof.p_value.is_finite()
            && lof.p_value < min_lof_p
        {
            reasons.push(format!(
                "Replicates lack-of-fit test {} is below threshold {}.",
                super::format_p_eq_or_lt(lof.p_value),
                curvebook_math::format_adaptive_scalar(min_lof_p, 4)
            ));
        }
    }
    if let Some(max_out) = rules.max_rout_outliers
        && ds.n_outliers > max_out
    {
        reasons.push(format!("ROUT outlier count = {} exceeds maximum threshold {max_out}.", ds.n_outliers));
    }
    crate::solver::FitFlagOutcome { flagged: !reasons.is_empty(), reasons }
}

/// Column view unifying single/shared-fit and independent multi-dataset Goodness of Fit tab rows.
struct GofColumnView<'a> {
    header: String,
    converged_or_ambiguous: bool,
    failure_short_status: Option<&'static str>,
    failure_detail: Option<String>,
    df: usize,
    effective_df: Option<f64>,
    r_squared: f64,
    rss: f64,
    sy_x: f64,
    rsdr: Option<f64>,
    aic_c: Option<f64>,
    bic: Option<f64>,
    withheld_pred_y_irls: bool,
    n_obs: usize,
    weighted_ss: f64,
    adj_r_squared: f64,
    rmse: f64,
    weighted_r_squared: Option<f64>,
    weighted_adj_r_squared: Option<f64>,
    weighted_rmse: Option<f64>,
    weighted_sy_x: Option<f64>,
    poisson_gof: Option<&'a PoissonNonlinearGof>,
    runs_test: Option<&'a RunsTestResult>,
    normality: [Option<&'a NormalityTestResult>; 3],
    homoscedasticity: Option<&'a HomoscedasticityResult>,
    n_outliers: usize,
    flag_outcome: Option<FitFlagOutcome>,
}

impl<'a> GofColumnView<'a> {
    fn from_global_fit(fit: &'a NonlinearFitResult, withheld_pred_y_irls: bool, flag_outcome: Option<&FitFlagOutcome>) -> Self {
        let n_outliers = if fit.n_outliers_excluded > 0 { fit.n_outliers_excluded } else { fit.rout.as_ref().map_or(0, |r| r.outlier_indices.len()) };
        Self {
            header: fit.equation_name.clone(),
            converged_or_ambiguous: true,
            failure_short_status: None,
            failure_detail: None,
            df: fit.df,
            effective_df: None,
            r_squared: fit.r_squared,
            rss: fit.rss,
            sy_x: fit.rsd,
            rsdr: fit.rsdr,
            aic_c: fit.aic_c,
            bic: fit.bic,
            withheld_pred_y_irls,
            n_obs: fit.n_obs,
            weighted_ss: fit.weighted_ss,
            adj_r_squared: fit.adj_r_squared,
            rmse: fit.rmse,
            weighted_r_squared: fit.weighted_r_squared,
            weighted_adj_r_squared: fit.weighted_adj_r_squared,
            weighted_rmse: fit.weighted_rmse,
            weighted_sy_x: fit.weighted_sy_x,
            poisson_gof: fit.poisson_gof.as_ref(),
            runs_test: fit.runs_test.as_ref(),
            normality: [fit.normality.as_ref(), fit.normality_anderson_darling.as_ref(), fit.normality_lilliefors_ks.as_ref()],
            homoscedasticity: fit.homoscedasticity.as_ref(),
            n_outliers,
            flag_outcome: flag_outcome.cloned(),
        }
    }

    fn from_dataset(
        fit: &'a NonlinearFitResult,
        ds: &'a FittedDatasetResult,
        header: String,
        nl_spec: &NonlinearFitSpec,
        withheld_pred_y_irls: bool,
        flag_rules: Option<&FitFlagRules>,
    ) -> Self {
        let converged_or_ambiguous = ds.is_converged_or_ambiguous();
        let failure_short_status = (!converged_or_ambiguous).then(|| dataset_failure_short_status(ds));
        let failure_detail = (!converged_or_ambiguous).then(|| dataset_failure_detail(ds, None, nl_spec.output_significant_digits));
        Self {
            header,
            converged_or_ambiguous,
            failure_short_status,
            failure_detail,
            df: ds.df,
            effective_df: Some(ds.effective_df_or()),
            r_squared: ds.r_squared,
            rss: ds.ss_residual,
            sy_x: ds.sy_x,
            rsdr: ds.rsdr,
            aic_c: ds.aic_c,
            bic: ds.bic,
            withheld_pred_y_irls: withheld_pred_y_irls || ds.likelihood_criteria_availability.is_withheld_in_predicted_y_irls(),
            n_obs: ds.n_obs,
            weighted_ss: ds.weighted_ss,
            adj_r_squared: ds.adj_r_squared,
            rmse: ds.rmse,
            weighted_r_squared: ds.weighted_r_squared,
            weighted_adj_r_squared: ds.weighted_adj_r_squared,
            weighted_rmse: ds.weighted_rmse,
            weighted_sy_x: ds.weighted_sy_x,
            poisson_gof: ds.poisson_gof.as_ref(),
            runs_test: ds.runs_test.as_ref(),
            normality: [ds.normality.as_ref(), ds.normality_anderson_darling.as_ref(), ds.normality_lilliefors_ks.as_ref()],
            homoscedasticity: ds.homoscedasticity.as_ref(),
            n_outliers: ds.n_outliers,
            flag_outcome: flag_rules.map(|rules| evaluate_dataset_fit_flags(fit, ds, rules)),
        }
    }

    fn converged_cell(&self, f: impl FnOnce(&Self) -> ResultCell) -> ResultCell {
        if self.converged_or_ambiguous { f(self) } else { ResultCell::Empty }
    }

    /// The fit succeeded but Y has no variation for the curve to explain.
    const fn has_undefined_r_squared(&self) -> bool {
        self.converged_or_ambiguous && self.n_obs > 1 && self.rss.is_finite() && self.r_squared.is_nan()
    }
}

fn push_r_squared_row(gof: &mut TabBuilder, cols: &[GofColumnView<'_>]) {
    gof.push_row("R squared", cols.iter().map(|c| c.converged_cell(|c| num_cell(c.r_squared))));
    if cols.iter().any(|c| c.has_undefined_r_squared()) {
        gof.push_footnote(UNDEFINED_R_SQUARED_NOTE);
    }
}

pub(super) fn append_nonlinear_gof_tab(
    result: &mut ResultSheet,
    fit: &NonlinearFitResult,
    nl_spec: &NonlinearFitSpec,
    p_fmt: PValueFormat,
    flag_outcome: Option<&FitFlagOutcome>,
) {
    let is_robust = fit.is_robust_cauchy() || nl_spec.method == curvebook_doc::FitMethod::RobustCauchy;
    let weighted_obj = nonlinear_uses_weighted_objective(fit, nl_spec);
    let is_poisson = fit.fit_method == curvebook_doc::FitMethod::PoissonDeviance;
    let withheld_pred_y_irls = !is_robust && fit.is_predicted_y_irls_withheld();
    let na_cell = || text_cell("Not applicable");
    let withheld_ic_cell = || text_cell("Withheld (Predicted-Y IRLS)");
    let weighted_footnote = if withheld_pred_y_irls {
        "R squared, Sum of Squares (RSS), and Sy.x are computed from unweighted residuals in original Y units; parameter estimates and GLS standard errors/confidence intervals use fixed-weight Predicted-Y IRLS (Carroll & Ruppert 1988), and residual normality/homoscedasticity checks use weighted-standardized residuals. Gaussian AICc, BIC, and F/AICc/LRT model comparisons are withheld (WithheldInPredictedYIrls) because fixed-weight IRLS does not maximize the prediction-dependent Gaussian log-likelihood."
    } else {
        "R squared, Sum of Squares (RSS), and Sy.x are computed from unweighted residuals in original Y units; parameter SEs, confidence intervals, AICc/BIC, and model comparisons use the weighted / deviance objective; residual normality and homoscedasticity checks use weighted / deviance-standardized residuals."
    };

    let is_independent = fit.is_independent_multi_dataset();
    let cols: Vec<GofColumnView<'_>> = if is_independent {
        let ds_names = dataset_display_names(fit);
        let flag_rules = nl_spec.fit_flag_rules.as_ref().filter(|r| !nl_spec.plot_function_only && r.has_any_rule());
        fit.datasets
            .iter()
            .map(|ds| {
                let header = ds_names.get(&ds.data_set_index).cloned().unwrap_or_else(|| ds.label.clone());
                GofColumnView::from_dataset(fit, ds, header, nl_spec, withheld_pred_y_irls, flag_rules)
            })
            .collect()
    } else {
        vec![GofColumnView::from_global_fit(fit, withheld_pred_y_irls, flag_outcome)]
    };

    let headers: Vec<String> = cols.iter().map(|c| c.header.clone()).collect();
    let mut gof = TabBuilder::new("nonlinear_gof", "Goodness of Fit", ResultTabKind::MainSummary).headers(headers);

    if cols.iter().any(|c| !c.converged_or_ambiguous) {
        gof.push_row("Fit status", cols.iter().map(|c| text_cell(c.failure_short_status.unwrap_or("Converged"))));
        for (col_idx, c) in cols.iter().enumerate() {
            if let Some(detail) = &c.failure_detail {
                result.cell_details.push(ResultCellDetail {
                    tab_id: String::from("nonlinear_gof"),
                    row: 0,
                    col: col_idx,
                    raw_value: None,
                    detail: detail.clone(),
                });
            }
        }
    }

    gof.push_row(
        "Degrees of Freedom",
        cols.iter().map(|c| {
            c.converged_cell(|c| match c.effective_df {
                Some(eff) if (eff - c.df as f64).abs() > 1e-9 => num_cell(eff),
                _ => count_cell(c.df),
            })
        }),
    );
    push_r_squared_row(&mut gof, &cols);
    gof.push_row("Sum of Squares (RSS)", cols.iter().map(|c| c.converged_cell(|c| num_cell(c.rss))));
    gof.push_row("Sy.x", cols.iter().map(|c| c.converged_cell(|c| if is_robust { na_cell() } else { num_cell(c.sy_x) })));
    if is_robust && cols.iter().any(|c| c.converged_or_ambiguous && c.rsdr.is_some_and(f64::is_finite)) {
        gof.push_row("RSDR (Robust SD of residuals)", cols.iter().map(|c| c.converged_cell(|c| opt_num_cell(c.rsdr.filter(|v| v.is_finite())))));
    }
    gof.push_row(
        "AICc",
        cols.iter().map(|c| {
            c.converged_cell(|c| {
                if is_robust {
                    na_cell()
                } else if c.withheld_pred_y_irls {
                    withheld_ic_cell()
                } else {
                    opt_num_cell(c.aic_c)
                }
            })
        }),
    );
    gof.push_row(
        "BIC",
        cols.iter().map(|c| {
            c.converged_cell(|c| {
                if is_robust {
                    na_cell()
                } else if c.withheld_pred_y_irls {
                    withheld_ic_cell()
                } else {
                    opt_num_cell(c.bic)
                }
            })
        }),
    );
    gof.push_row("Number of points analyzed", cols.iter().map(|c| count_cell(c.n_obs)));

    if weighted_obj {
        let is_poisson_presum = is_poisson && cols.iter().any(|c| c.converged_or_ambiguous && c.poisson_gof.is_none());
        let label = if is_poisson_presum {
            "Poisson Deviance (grouped means)"
        } else if is_poisson {
            "Poisson Deviance"
        } else {
            "Weighted Sum of Squares"
        };
        gof.push_row(label, cols.iter().map(|c| c.converged_cell(|c| num_cell(c.weighted_ss))));
        gof.push_footnote(weighted_footnote);
        if is_poisson_presum {
            gof.push_footnote(
                "Pre-summarized Poisson input uses the grouped-count likelihood for parameter estimates and grouped deviance; individual-observation NLL, AICc, BIC, Pearson chi-squared, and dispersion are unavailable because within-row counts are not observed.",
            );
        }
        if nl_spec.weighting == curvebook_doc::WeightingScheme::ObservedSd {
            gof.push_footnote(
                "1/SD^2 weighting treats each row mean as a single observation (w_i = 1 / SD_i^2; n equals the row count rather than sum(N)).",
            );
        }
    }

    if nl_spec.emit_extra_gof {
        gof.push_row("Adjusted R squared", cols.iter().map(|c| c.converged_cell(|c| num_cell(c.adj_r_squared))));
        gof.push_row("RMSE", cols.iter().map(|c| c.converged_cell(|c| num_cell(c.rmse))));
        if weighted_obj && !is_poisson {
            gof.push_row("Weighted R squared", cols.iter().map(|c| c.converged_cell(|c| opt_num_cell(c.weighted_r_squared))));
            gof.push_row("Weighted Adjusted R squared", cols.iter().map(|c| c.converged_cell(|c| opt_num_cell(c.weighted_adj_r_squared))));
            gof.push_row("Weighted RMSE", cols.iter().map(|c| c.converged_cell(|c| opt_num_cell(c.weighted_rmse))));
            gof.push_row("Weighted Sy.x", cols.iter().map(|c| c.converged_cell(|c| opt_num_cell(c.weighted_sy_x))));
        }
    }

    if is_poisson && cols.iter().any(|c| c.converged_or_ambiguous && c.poisson_gof.is_some()) {
        type PoissonGofRow = (&'static str, fn(&PoissonNonlinearGof) -> f64);
        let poisson_rows: [PoissonGofRow; 5] = [
            ("Poisson NLL", |pg| pg.nll),
            ("Poisson Null Deviance", |pg| pg.null_deviance),
            ("Poisson Deviance Pseudo-R squared", |pg| pg.pseudo_r2_deviance),
            ("Poisson Pearson Chi-square", |pg| pg.pearson_chi2),
            ("Poisson Dispersion (phi)", |pg| pg.dispersion),
        ];
        for (label, extract) in poisson_rows {
            gof.push_row(label, cols.iter().map(|c| c.converged_cell(|c| c.poisson_gof.map_or(ResultCell::Empty, |pg| num_cell(extract(pg))))));
        }
    }

    let alpha = result.analysis.confidence_level.alpha();
    let show_stars = result.analysis.show_significance_stars;
    if cols.iter().any(|c| c.converged_or_ambiguous && c.runs_test.is_some()) {
        gof.push_row(
            "Runs test P value",
            cols.iter().map(|c| {
                c.converged_cell(|c| c.runs_test.map_or(ResultCell::Empty, |r| p_cell_opt_stars(r.p_too_few_runs, p_fmt, alpha, show_stars)))
            }),
        );
    }
    if !is_independent && fit.datasets.len() > 1 {
        let ds_names = dataset_display_names(fit);
        for ds in &fit.datasets {
            if let Some(ds_runs) = &ds.runs_test {
                let ds_name = ds_names.get(&ds.data_set_index).cloned().unwrap_or_else(|| format!("DS{}", ds.data_set_index + 1));
                gof.push_row(format!("Runs test ({ds_name}) P value"), [p_cell_opt_stars(ds_runs.p_too_few_runs, p_fmt, alpha, show_stars)]);
            }
        }
    }

    let mut norm_test_names: Vec<String> = Vec::new();
    for c in cols.iter().filter(|c| c.converged_or_ambiguous) {
        for norm in c.normality.into_iter().flatten() {
            if !norm_test_names.contains(&norm.test_name) {
                norm_test_names.push(norm.test_name.clone());
            }
        }
    }
    for test_name in norm_test_names {
        gof.push_row(
            format!("Normality ({test_name}) P value"),
            cols.iter().map(|c| {
                c.converged_cell(|c| {
                    c.normality
                        .into_iter()
                        .flatten()
                        .find(|norm| norm.test_name == test_name)
                        .map_or(ResultCell::Empty, |norm| p_cell_opt_stars(norm.p_value, p_fmt, alpha, show_stars))
                })
            }),
        );
    }

    if cols.iter().any(|c| c.converged_or_ambiguous && c.homoscedasticity.is_some()) {
        gof.push_row(
            "Homoscedasticity (Spearman rho)",
            cols.iter().map(|c| c.converged_cell(|c| c.homoscedasticity.map_or(ResultCell::Empty, |h| num_cell(h.spearman_rho)))),
        );
        gof.push_row(
            "Homoscedasticity P value",
            cols.iter().map(|c| {
                c.converged_cell(|c| c.homoscedasticity.map_or(ResultCell::Empty, |h| p_cell_opt_stars(h.p_value, p_fmt, alpha, show_stars)))
            }),
        );
    }

    if fit.n_outliers_excluded > 0 {
        gof.push_row("ROUT outliers excluded", cols.iter().map(|c| count_cell(c.n_outliers)));
    } else if fit.rout.is_some() {
        gof.push_row("ROUT outliers identified", cols.iter().map(|c| count_cell(c.n_outliers)));
    }

    if cols.iter().any(|c| c.flag_outcome.is_some()) {
        gof.push_row(
            "Fit quality flag",
            cols.iter().map(|c| c.flag_outcome.as_ref().map_or(ResultCell::Empty, |f| text_cell(if f.flagged { "Flagged" } else { "Pass" }))),
        );
        if cols.iter().any(|c| c.flag_outcome.as_ref().is_some_and(|f| f.flagged)) {
            gof.push_row(
                "Flag reasons",
                cols.iter().map(|c| match &c.flag_outcome {
                    Some(f) if f.flagged => text_cell(f.reasons.join("; ")),
                    _ => ResultCell::Empty,
                }),
            );
        }
    }

    result.tabs.push(gof.build());

    if !is_independent && fit.has_shared_parameters && fit.datasets.len() > 1 {
        let ds_names = dataset_display_names(fit);
        let ds_headers: Vec<String> =
            fit.datasets.iter().map(|ds| ds_names.get(&ds.data_set_index).cloned().unwrap_or_else(|| ds.label.clone())).collect();
        let mut ds_gof =
            TabBuilder::new("nonlinear_gof_per_dataset", "Goodness of Fit (Per-Dataset)", ResultTabKind::MainSummary).headers(ds_headers);
        ds_gof.push_row(
            "Effective parameters (k)",
            fit.datasets.iter().map(|ds| if ds.is_converged_or_ambiguous() { num_cell(ds.effective_k()) } else { ResultCell::Empty }),
        );
        ds_gof.push_row(
            "Degrees of Freedom",
            fit.datasets.iter().map(|ds| {
                if !ds.is_converged_or_ambiguous() {
                    ResultCell::Empty
                } else if (ds.effective_df_or() - ds.df as f64).abs() > 1e-9 {
                    num_cell(ds.effective_df_or())
                } else {
                    count_cell(ds.df)
                }
            }),
        );
        ds_gof.push_row(
            "R squared",
            fit.datasets.iter().map(|ds| if ds.is_converged_or_ambiguous() { num_cell(ds.r_squared) } else { ResultCell::Empty }),
        );
        ds_gof.push_row(
            "Adjusted R squared",
            fit.datasets.iter().map(|ds| if ds.is_converged_or_ambiguous() { num_cell(ds.adj_r_squared) } else { ResultCell::Empty }),
        );
        ds_gof.push_row(
            "Sum of Squares (RSS)",
            fit.datasets.iter().map(|ds| if ds.is_converged_or_ambiguous() { num_cell(ds.ss_residual) } else { ResultCell::Empty }),
        );
        ds_gof.push_row(
            "Sy.x",
            fit.datasets.iter().map(|ds| {
                if !ds.is_converged_or_ambiguous() {
                    ResultCell::Empty
                } else if is_robust {
                    na_cell()
                } else {
                    num_cell(ds.sy_x)
                }
            }),
        );
        ds_gof.push_row("Number of points analyzed", fit.datasets.iter().map(|ds| count_cell(ds.n_obs)));
        ds_gof.push_footnote(
            "Shared parameters are apportioned equally (1 / m) across their m contributing datasets so effective k sums to global k and matches per-dataset Sy.x and Adjusted R squared.",
        );
        result.tabs.push(ds_gof.build());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::diagnostics::LackOfFitResult;
    use crate::dsl::CompiledDslModel;
    use crate::solver::{SolverConfig, fit_nonlinear};
    use crate::types::{DataPoint, DatasetSeries, HookContext};

    fn sample_linear_fit() -> NonlinearFitResult {
        let model = CompiledDslModel::compile("lin_tab_test", "Y = A * X + B").expect("valid linear model");
        let pts = vec![DataPoint::xy(0.0, 1.0), DataPoint::xy(1.0, 3.1), DataPoint::xy(2.0, 4.9), DataPoint::xy(3.0, 7.1), DataPoint::xy(4.0, 8.9)];
        let series = vec![DatasetSeries {
            data_set_index: 0,
            label: "DS1".to_owned(),
            points: pts,
            unknowns_y: Vec::new(),
            unknowns_x: Vec::new(),
            is_pre_summarized: false,
            column_title_value: None,
        }];
        fit_nonlinear(&model, &series, &HookContext::default(), &SolverConfig::default()).expect("linear fit succeeds")
    }

    #[test]
    fn validate_fit_flag_rules_accepts_valid_and_rejects_out_of_range() {
        let valid = FitFlagRules {
            min_r_squared: Some(0.9),
            min_observations: Some(5),
            max_dependency: Some(0.95),
            min_normality_p: Some(0.05),
            min_runs_or_lof_p: Some(0.05),
            max_rout_outliers: Some(1),
            ..Default::default()
        };
        assert!(validate_fit_flag_rules(&FitFlagRules::default()).is_ok());
        assert!(validate_fit_flag_rules(&valid).is_ok());

        for bad in [
            FitFlagRules { min_r_squared: Some(-0.01), ..Default::default() },
            FitFlagRules { min_r_squared: Some(1.01), ..Default::default() },
            FitFlagRules { min_r_squared: Some(f64::NAN), ..Default::default() },
            FitFlagRules { max_dependency: Some(-0.1), ..Default::default() },
            FitFlagRules { max_dependency: Some(1.5), ..Default::default() },
            FitFlagRules { min_normality_p: Some(0.0), ..Default::default() },
            FitFlagRules { min_normality_p: Some(1.0), ..Default::default() },
            FitFlagRules { min_normality_p: Some(f64::NAN), ..Default::default() },
            FitFlagRules { min_runs_or_lof_p: Some(0.0), ..Default::default() },
            FitFlagRules { min_runs_or_lof_p: Some(1.0), ..Default::default() },
            FitFlagRules { min_runs_or_lof_p: Some(f64::INFINITY), ..Default::default() },
        ] {
            let err = validate_fit_flag_rules(&bad).unwrap_err();
            assert!(matches!(err, FitError::InvalidParameter { .. }), "expected InvalidParameter for {bad:?}, got {err:?}");
        }
    }

    #[test]
    fn dataset_ci_unavailable_checks_df_and_convergence_per_dataset_and_globally() {
        let mut fit = sample_linear_fit();
        assert!(!dataset_ci_unavailable(&fit, Some(0)));
        assert!(!dataset_ci_unavailable(&fit, None));

        fit.datasets[0].df = 0;
        assert!(dataset_ci_unavailable(&fit, Some(0)));
        assert!(!dataset_ci_unavailable(&fit, None));

        fit.datasets[0].df = 3;
        fit.datasets[0].status = FitStatus::Diverged;
        assert!(dataset_ci_unavailable(&fit, Some(0)));

        fit.df = 0;
        assert!(dataset_ci_unavailable(&fit, None));

        fit.df = 3;
        fit.status = FitStatus::HitMaxIters;
        assert!(dataset_ci_unavailable(&fit, None));
    }

    #[test]
    fn evaluate_dataset_fit_flags_reports_failures_and_all_threshold_breaches() {
        let mut fit = sample_linear_fit();
        let rules = FitFlagRules {
            min_r_squared: Some(0.99),
            min_observations: Some(10),
            max_dependency: Some(0.5),
            min_normality_p: Some(0.05),
            min_runs_or_lof_p: Some(0.05),
            max_rout_outliers: Some(0),
            ..Default::default()
        };

        // Non-converged dataset is immediately flagged.
        let mut failed_ds = fit.datasets[0].clone();
        failed_ds.status = FitStatus::Diverged;
        failed_ds.failure_reason = Some("step diverged".to_owned());
        let failed_out = evaluate_dataset_fit_flags(&fit, &failed_ds, &rules);
        assert!(failed_out.flagged);
        assert_eq!(failed_out.reasons, vec!["step diverged".to_owned()]);

        // Converged dataset passing lenient rules is not flagged.
        let pass_rules = FitFlagRules { min_r_squared: Some(0.5), min_observations: Some(3), ..Default::default() };
        let pass_out = evaluate_dataset_fit_flags(&fit, &fit.datasets[0], &pass_rules);
        assert!(!pass_out.flagged);
        assert!(pass_out.reasons.is_empty());

        // Trigger all 6 threshold checks on a converged dataset.
        fit.parameters[0].dependency = 0.85;
        let mut ds = fit.datasets[0].clone();
        ds.r_squared = 0.80;
        ds.n_obs = 5;
        ds.n_outliers = 2;
        ds.normality = Some(NormalityTestResult { test_name: "Shapiro-Wilk".to_owned(), statistic: 0.7, p_value: 0.01, passed: false });
        ds.runs_test = Some(RunsTestResult {
            runs: 2,
            n_above: 3,
            n_below: 2,
            expected_runs: 3.4,
            p_too_few_runs: 0.02,
            p_two_sided: 0.04,
            deviates_significantly: true,
        });
        ds.lack_of_fit = Some(LackOfFitResult {
            ss_pure_error: 0.1,
            df_pure_error: 2,
            ss_lack_of_fit: 5.0,
            df_lack_of_fit: 2,
            f_stat: 50.0,
            p_value: 0.01,
            significant_lack_of_fit: true,
        });
        let breached = evaluate_dataset_fit_flags(&fit, &ds, &rules);
        assert!(breached.flagged);
        assert_eq!(breached.reasons.len(), 7, "expected all 7 breach reasons, got {:?}", breached.reasons);
    }
}
