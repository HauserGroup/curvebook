//! Sebaugh (2011) & Sebaugh & McCray (2003) 4PL bend-point plateau coverage checks and
//! relative vs. absolute EC50/IC50 definitions (`SP6.2`, `SP6.3`, `SPA24`).
//!
//! Reference: Sebaugh, J. L., & McCray, P. D. (2003). Defining the linear portion of a
//! sigmoid-shaped curve: bend points. *Pharmaceutical Statistics*, 2(3), 167–174.
//! doi:10.1002/pst.062 (Eqs. 5–7, pp. 169–170).
//!
//! Reference: Sebaugh, J. L. (2011). Guidelines for accurate EC50/IC50 estimation.
//! *Pharmaceutical Statistics*, 10(2), 128–134. doi:10.1002/pst.426 (Eq. 3, Tables I–IV, §8 p. 133).

use std::collections::{HashMap, HashSet};

use curvebook_doc::{ChecklistItem, ChecklistStatus, FitMethod, NonlinearFitSpec, OutlierHandling, ReplicateFitMode, ResultSheet};
use curvebook_fit_models::error::ParameterNote;
use curvebook_fit_models::library::{canonical_builtin_equation_id, get_builtin_model};
use curvebook_fit_models::types::{
    DatasetSeries, collapse_datasets_to_row_means, collapse_datasets_to_row_means_preserving_n, filter_datasets_by_range,
};
use curvebook_math::format_adaptive_scalar;

use super::tabs::dataset_display_names;
use crate::solver::{FittedDatasetResult, NonlinearFitResult};

/// Sebaugh & McCray (2003) / Sebaugh (2011) 4PL bend-point constant `k = 4.6805`.
///
/// Published 4-decimal rounding of the exact root `z = 4.680_498_579_882_905_6` of
/// `1 + z + ln(z) - z * ln(z) = 0` (Sebaugh & McCray 2003, Eqs. 5–7, pp. 169–170;
/// Sebaugh 2011, Eq. 3, p. 130).
pub const SEBAUGH_K: f64 = 4.6805;

/// Relative tolerance used to merge technical replicates at the same active concentration.
const CONC_REL_DEDUP_TOL: f64 = 1e-9;

/// Minimum slope magnitude `|b|` below which 4PL bend points are undefined.
const MIN_ABS_HILL_SLOPE: f64 = 1e-12;

/// Minimum number of distinct active concentrations required beyond each free bend point
/// (relative 4PL) or strictly on each side of 50% predicted response (absolute 4PL; Sebaugh 2011,
/// Tables III–IV, §8 p. 133).
const MIN_PLATEAU_CONCENTRATIONS: usize = 2;

/// Classification of a built-in equation's effective-dose (`EC50`/`IC50`/`ECF`) definition (`SP6.2`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EffectiveDoseDefinition {
    /// Relative effective dose: midpoint between the curve's fitted `Bottom` and `Top` asymptotes,
    /// distinct from an absolute IC50 defined at a fixed 50% assay-control response (Sebaugh 2011).
    Relative {
        /// Primary effective-dose parameter family (`"EC50"`, `"IC50"`, or `"ECF"`).
        label: &'static str,
    },
    /// Normalized effective dose: concentration at `Y = 50` on a fixed 0–100 normalized curve
    /// (`Bottom = 0`, `Top = 100`).
    Normalized {
        /// Primary effective-dose parameter family (`"EC50"` or `"IC50"`).
        label: &'static str,
    },
    /// Absolute IC50: concentration producing the fixed 50% control response
    /// `0.5 * (Control0 + Control100)`, rather than the midpoint between fitted `Bottom` and `Top`
    /// asymptotes (Sebaugh 2011).
    AbsoluteIc50,
}

/// Return the [`EffectiveDoseDefinition`] for a built-in dose–response or competition equation ID
/// (resolving aliases), or `None` for equations without an EC50/IC50/ECF effective-dose parameter.
#[must_use]
pub fn effective_dose_definition(equation_id: &str) -> Option<EffectiveDoseDefinition> {
    let canonical = canonical_builtin_equation_id(equation_id).unwrap_or(equation_id);
    match canonical {
        "absolute_ic50_4pl" | "absolute_ic50_4pl_conc" => Some(EffectiveDoseDefinition::AbsoluteIc50),
        "log_agonist_vs_response_normalized"
        | "log_agonist_vs_response_normalized_var"
        | "agonist_vs_response_normalized"
        | "agonist_vs_response_normalized_var" => Some(EffectiveDoseDefinition::Normalized { label: "EC50" }),
        "log_inhibitor_vs_response_normalized"
        | "log_inhibitor_vs_response_normalized_var"
        | "inhibitor_vs_response_normalized"
        | "inhibitor_vs_response_normalized_var" => Some(EffectiveDoseDefinition::Normalized { label: "IC50" }),
        "log_agonist_vs_response_ecf" | "agonist_vs_response_ecf" => Some(EffectiveDoseDefinition::Relative { label: "ECF" }),
        "log_inhibitor_vs_response_3pl"
        | "log_inhibitor_vs_response_4pl"
        | "inhibitor_vs_response_3pl"
        | "inhibitor_vs_response_4pl"
        | "one_site_fit_logic50"
        | "two_sites_fit_logic50" => Some(EffectiveDoseDefinition::Relative { label: "IC50" }),
        "log_agonist_vs_response_3pl"
        | "log_agonist_vs_response_4pl"
        | "agonist_vs_response_3pl"
        | "agonist_vs_response_4pl"
        | "log_agonist_vs_response_5pl"
        | "agonist_vs_response_5pl"
        | "classic_sigmoidal_dose_response"
        | "classic_sigmoidal_dose_response_variable_slope"
        | "classic_one_site_competition"
        | "classic_two_site_competition"
        | "bell_shaped_dose_response"
        | "bell_shaped_dose_response_conc"
        | "biphasic_dose_response"
        | "biphasic_dose_response_conc"
        | "ec50_shift_gaddum_schild"
        | "ec50_shift_gaddum_schild_conc"
        | "ec50_shift_gaddum_schild_unity_log"
        | "ec50_shift_gaddum_schild_unity_conc"
        | "ec50_shift_ratio_log"
        | "ec50_shift_ratio_conc"
        | "allosteric_ec50_shift"
        | "allosteric_ec50_shift_conc"
        | "operational_model_agonist"
        | "operational_model_agonist_conc" => Some(EffectiveDoseDefinition::Relative { label: "EC50" }),
        _ => None,
    }
}

/// Compute the Sebaugh (2011) Eq. 3 lower and upper bend points `(x_lo, x_hi)` for a relative 4PL
/// curve (`SEBAUGH_K = 4.6805`, Sebaugh & McCray 2003 Eqs. 5–7; Sebaugh 2011 Eq. 3, p. 130).
///
/// - On the `log10(X)` scale (`log_x = true`): `x_lo = midpoint - log10(k) / |b|`,
///   `x_hi = midpoint + log10(k) / |b|`.
/// - On the linear concentration scale (`log_x = false`, requiring `midpoint > 0`):
///   `x_lo = midpoint * k^(-1/|b|)`, `x_hi = midpoint * k^(1/|b|)`.
///
/// Returns `None` when `midpoint` or `hill_slope` is non-finite, `|hill_slope| <= 1e-12`,
/// `midpoint <= 0` on linear-X, or either bend point overflows to a non-finite value.
#[must_use]
pub fn sebaugh_relative_4pl_bend_points(log_x: bool, midpoint: f64, hill_slope: f64) -> Option<(f64, f64)> {
    let abs_b = hill_slope.abs();
    if !midpoint.is_finite() || !abs_b.is_finite() || abs_b <= MIN_ABS_HILL_SLOPE {
        return None;
    }
    let (x_lo, x_hi) = if log_x {
        let delta = SEBAUGH_K.log10() / abs_b;
        (midpoint - delta, midpoint + delta)
    } else {
        if midpoint <= 0.0 {
            return None;
        }
        let inv_b = 1.0 / abs_b;
        (midpoint * SEBAUGH_K.powf(-inv_b), midpoint * SEBAUGH_K.powf(inv_b))
    };
    (x_lo.is_finite() && x_hi.is_finite() && x_lo <= x_hi).then_some((x_lo, x_hi))
}

/// Deduplicate finite predictor values in ascending order within relative tolerance `1e-9`.
///
/// Non-finite values (`NaN`, `±Inf`) are ignored, `-0.0` is canonicalized to `0.0`, and exact
/// `0.0` stays distinct from any strictly positive concentration (including sub-nanomolar values).
#[must_use]
pub fn deduplicate_active_x_values(xs: &[f64]) -> Vec<f64> {
    let mut finite: Vec<f64> = xs.iter().copied().filter(|v| v.is_finite()).map(|v| if v == 0.0 { 0.0 } else { v }).collect();
    finite.sort_by(f64::total_cmp);
    let mut distinct: Vec<f64> = Vec::with_capacity(finite.len());
    for x in finite {
        if let Some(&prev) = distinct.last() {
            let scale = prev.abs().max(x.abs());
            if scale == 0.0 || (x - prev).abs() <= CONC_REL_DEDUP_TOL * scale {
                continue;
            }
        }
        distinct.push(x);
    }
    distinct
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FourPlKind {
    Relative { log_x: bool, is_inhibition: bool, mid_param: &'static str },
    Absolute { log_x: bool, mid_param: &'static str },
}

fn classify_four_pl(canonical_id: &str) -> Option<FourPlKind> {
    match canonical_id {
        "log_agonist_vs_response_4pl" | "classic_sigmoidal_dose_response_variable_slope" => {
            Some(FourPlKind::Relative { log_x: true, is_inhibition: false, mid_param: "LogEC50" })
        }
        "log_inhibitor_vs_response_4pl" => Some(FourPlKind::Relative { log_x: true, is_inhibition: true, mid_param: "LogIC50" }),
        "agonist_vs_response_4pl" => Some(FourPlKind::Relative { log_x: false, is_inhibition: false, mid_param: "EC50" }),
        "inhibitor_vs_response_4pl" => Some(FourPlKind::Relative { log_x: false, is_inhibition: true, mid_param: "IC50" }),
        "absolute_ic50_4pl" => Some(FourPlKind::Absolute { log_x: true, mid_param: "LogIC50" }),
        "absolute_ic50_4pl_conc" => Some(FourPlKind::Absolute { log_x: false, mid_param: "IC50" }),
        _ => None,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AsymptoteBinding {
    Fixed,
    SharedGlobal,
    Local,
}

fn classify_asymptote_binding(fit: &NonlinearFitResult, ds_index: usize, param_name: &str) -> AsymptoteBinding {
    let matched = fit.parameters.iter().find(|p| p.name == param_name && p.dataset_index.is_none_or(|idx| idx == ds_index));
    match matched {
        None => AsymptoteBinding::Fixed,
        Some(p) if p.dataset_index.is_none() && (p.notes.contains(&ParameterNote::SharedGlobal) || fit.datasets.len() > 1) => {
            AsymptoteBinding::SharedGlobal
        }
        Some(_) => AsymptoteBinding::Local,
    }
}

fn dataset_param_value(ds: &FittedDatasetResult, name: &str) -> Option<f64> {
    ds.param_names.iter().position(|p| p == name).and_then(|idx| ds.params.get(idx).copied())
}

fn active_distinct_xs_by_dataset(
    fit: &NonlinearFitResult,
    datasets: &[DatasetSeries],
    nl_spec: &NonlinearFitSpec,
    linear_non_negative: bool,
) -> HashMap<usize, Vec<f64>> {
    let mut working: Vec<DatasetSeries> = datasets.to_vec();
    if nl_spec.replicate_fit_mode == ReplicateFitMode::RowMeansOnly {
        if nl_spec.method == FitMethod::PoissonDeviance {
            collapse_datasets_to_row_means_preserving_n(&mut working);
        } else {
            collapse_datasets_to_row_means(&mut working);
        }
    }
    filter_datasets_by_range(&mut working, nl_spec.x_range_filter, nl_spec.y_range_filter);

    let eliminated_rows: HashSet<(usize, usize)> =
        if nl_spec.effective_outlier_handling() == OutlierHandling::Eliminate && fit.n_outliers_excluded > 0 {
            fit.rout.as_ref().map(|r| r.audit.iter().filter(|a| a.is_outlier).map(|a| (a.data_set_index, a.row)).collect()).unwrap_or_default()
        } else {
            HashSet::new()
        };
    let eliminated_cells: HashSet<(usize, usize, usize)> =
        if nl_spec.effective_outlier_handling() == OutlierHandling::Eliminate && fit.n_outliers_excluded > 0 {
            fit.rout
                .as_ref()
                .map(|r| r.audit.iter().filter(|a| a.is_outlier).map(|a| (a.data_set_index, a.row, a.source_subcolumn)).collect())
                .unwrap_or_default()
        } else {
            HashSet::new()
        };

    let mut out = HashMap::with_capacity(working.len());
    for ds in &working {
        let mut xs = Vec::with_capacity(ds.points.len());
        for pt in &ds.points {
            let x0 = pt.x0();
            if !x0.is_finite() || !pt.y.is_finite() {
                continue;
            }
            if linear_non_negative && x0 < 0.0 {
                continue;
            }
            if !eliminated_cells.is_empty() {
                if nl_spec.replicate_fit_mode == ReplicateFitMode::RowMeansOnly {
                    if eliminated_rows.contains(&(pt.data_set_index, pt.row)) {
                        continue;
                    }
                } else if eliminated_cells.contains(&(pt.data_set_index, pt.row, pt.source_subcolumn)) {
                    continue;
                }
            }
            xs.push(x0);
        }
        out.insert(ds.data_set_index, deduplicate_active_x_values(&xs));
    }
    out
}

struct RelativeDatasetBends {
    data_set_index: usize,
    x_lo: f64,
    x_hi: f64,
    low_param: &'static str,
    high_param: &'static str,
}

fn format_assumption_with_dataset(base: &str, fit: &NonlinearFitResult, ds_names: &HashMap<usize, String>, ds_index: usize) -> String {
    if fit.datasets.len() > 1 {
        let ds_name = ds_names.get(&ds_index).cloned().unwrap_or_else(|| format!("DS{}", ds_index.saturating_add(1)));
        format!("{base} ({ds_name})")
    } else {
        base.to_owned()
    }
}

fn check_relative_4pl_plateaus(
    result: &mut ResultSheet,
    fit: &NonlinearFitResult,
    active_xs: &HashMap<usize, Vec<f64>>,
    log_x: bool,
    is_inhibition: bool,
    mid_param: &'static str,
) {
    let ds_names = dataset_display_names(fit);
    let mut bends: Vec<RelativeDatasetBends> = Vec::new();
    for ds in fit.datasets.iter().filter(|ds| ds.is_converged_or_ambiguous()) {
        let Some(mid) = dataset_param_value(ds, mid_param) else {
            continue;
        };
        let Some(hill) = dataset_param_value(ds, "HillSlope") else {
            continue;
        };
        let Some((x_lo, x_hi)) = sebaugh_relative_4pl_bend_points(log_x, mid, hill) else {
            continue;
        };
        let eff_slope = if is_inhibition { -hill } else { hill };
        let (low_param, high_param) = if eff_slope > 0.0 { ("Bottom", "Top") } else { ("Top", "Bottom") };
        bends.push(RelativeDatasetBends { data_set_index: ds.data_set_index, x_lo, x_hi, low_param, high_param });
    }

    for entry in &bends {
        let ds_xs = active_xs.get(&entry.data_set_index).map(Vec::as_slice).unwrap_or(&[]);
        for (is_low, param_name, bend_x) in [(true, entry.low_param, entry.x_lo), (false, entry.high_param, entry.x_hi)] {
            let binding = classify_asymptote_binding(fit, entry.data_set_index, param_name);
            if binding == AsymptoteBinding::Fixed {
                continue;
            }
            let count = match binding {
                AsymptoteBinding::Fixed => continue,
                AsymptoteBinding::Local => {
                    if is_low {
                        ds_xs.iter().filter(|&&x| x < bend_x).count()
                    } else {
                        ds_xs.iter().filter(|&&x| x > bend_x).count()
                    }
                }
                AsymptoteBinding::SharedGlobal => {
                    let mut pooled = Vec::new();
                    for other in &bends {
                        if classify_asymptote_binding(fit, other.data_set_index, param_name) != AsymptoteBinding::SharedGlobal {
                            continue;
                        }
                        let other_xs = active_xs.get(&other.data_set_index).map(Vec::as_slice).unwrap_or(&[]);
                        if other.low_param == param_name {
                            pooled.extend(other_xs.iter().copied().filter(|&x| x < other.x_lo));
                        } else if other.high_param == param_name {
                            pooled.extend(other_xs.iter().copied().filter(|&x| x > other.x_hi));
                        }
                    }
                    deduplicate_active_x_values(&pooled).len()
                }
            };
            if count >= MIN_PLATEAU_CONCENTRATIONS {
                continue;
            }
            let bend_str = format_adaptive_scalar(bend_x, 4);
            let shared_metric_tag = if binding == AsymptoteBinding::SharedGlobal { " (shared asymptote)" } else { "" };
            let (side_title, op_sym, bend_label, direction_phrase) =
                if is_low { ("low-X plateau", "<", "x_lo", "below the lower") } else { ("high-X plateau", ">", "x_hi", "above the upper") };
            let assumption =
                format_assumption_with_dataset(&format!("4PL {side_title} coverage ({param_name})"), fit, &ds_names, entry.data_set_index);
            let diagnostic_metric = format!(
                "{count} distinct concentration(s) {op_sym} {bend_label} = {bend_str}{shared_metric_tag} (Sebaugh 2011 threshold: >= {MIN_PLATEAU_CONCENTRATIONS})"
            );
            let scope_clause = if binding == AsymptoteBinding::SharedGlobal {
                format!("Across datasets sharing {param_name}, only {count}")
            } else {
                format!("Only {count}")
            };
            let asym_noun = if binding == AsymptoteBinding::SharedGlobal {
                format!("the shared {param_name} asymptote")
            } else {
                format!("the fitted {param_name} asymptote")
            };
            let explanation = format!(
                "{scope_clause} distinct active concentration(s) lie strictly {direction_phrase} Sebaugh bend point ({bend_label} = {bend_str}; Sebaugh & McCray 2003, Sebaugh 2011), fewer than the {MIN_PLATEAU_CONCENTRATIONS} needed to anchor {asym_noun}; relative {mid_param}, {param_name}, and HillSlope estimates and their confidence intervals may be poorly determined."
            );
            result.checklist.push(ChecklistItem {
                assumption,
                status: ChecklistStatus::Warn,
                diagnostic_metric: Some(diagnostic_metric),
                explanation,
                remediation: None,
            });
        }
    }
}

fn check_absolute_4pl_plateaus(
    result: &mut ResultSheet,
    fit: &NonlinearFitResult,
    canonical_id: &str,
    active_xs: &HashMap<usize, Vec<f64>>,
    mid_param: &'static str,
) {
    let Some(model) = get_builtin_model(canonical_id) else {
        return;
    };
    let ds_names = dataset_display_names(fit);
    for ds in fit.datasets.iter().filter(|ds| ds.is_converged_or_ambiguous()) {
        let Some(bottom) = dataset_param_value(ds, "Bottom") else {
            continue;
        };
        let Some(top) = dataset_param_value(ds, "Top") else {
            continue;
        };
        let Some(hill) = dataset_param_value(ds, "HillSlope") else {
            continue;
        };
        let Some(control0) = dataset_param_value(ds, "Control0") else {
            continue;
        };
        let Some(control100) = dataset_param_value(ds, "Control100") else {
            continue;
        };
        let fifty = 0.5 * control0 + 0.5 * control100;
        if !bottom.is_finite() || !top.is_finite() || !hill.is_finite() || hill.abs() <= MIN_ABS_HILL_SLOPE || !fifty.is_finite() {
            continue;
        }

        let lo_asym = bottom.min(top);
        let hi_asym = bottom.max(top);
        if !(lo_asym < fifty && fifty < hi_asym) {
            let assumption =
                format_assumption_with_dataset("Absolute IC50 response coverage around 50% control midpoint", fit, &ds_names, ds.data_set_index);
            result.checklist.push(ChecklistItem {
                assumption,
                status: ChecklistStatus::Warn,
                diagnostic_metric: Some(format!(
                    "Fitted asymptotes [{}, {}] do not span 50% control midpoint = {}",
                    format_adaptive_scalar(lo_asym, 4),
                    format_adaptive_scalar(hi_asym, 4),
                    format_adaptive_scalar(fifty, 4)
                )),
                explanation: format!(
                    "The fitted asymptotes do not span the 50% control midpoint ({}); an absolute {mid_param} cannot be defined on this curve (Sebaugh 2011, §8).",
                    format_adaptive_scalar(fifty, 4)
                ),
                remediation: None,
            });
            continue;
        }

        let ds_xs = active_xs.get(&ds.data_set_index).map(Vec::as_slice).unwrap_or(&[]);
        let mut evaluated = 0_usize;
        let mut n_below = 0_usize;
        let mut n_above = 0_usize;
        for &x_i in ds_xs {
            let Some(y_hat) = model.eval(&[x_i], &ds.params, ds.data_set_index) else {
                continue;
            };
            if !y_hat.is_finite() {
                continue;
            }
            evaluated += 1;
            if y_hat < fifty {
                n_below += 1;
            } else if y_hat > fifty {
                n_above += 1;
            }
        }
        if evaluated == 0 || (n_below >= MIN_PLATEAU_CONCENTRATIONS && n_above >= MIN_PLATEAU_CONCENTRATIONS) {
            continue;
        }
        let fifty_str = format_adaptive_scalar(fifty, 4);
        let assumption =
            format_assumption_with_dataset("Absolute IC50 response coverage around 50% control midpoint", fit, &ds_names, ds.data_set_index);
        result.checklist.push(ChecklistItem {
            assumption,
            status: ChecklistStatus::Warn,
            diagnostic_metric: Some(format!(
                "{n_below} below 50%, {n_above} above 50% (50% control midpoint = {fifty_str}; Sebaugh 2011 threshold: >= {MIN_PLATEAU_CONCENTRATIONS} each side)"
            )),
            explanation: format!(
                "At the distinct active concentrations, the fitted curve predicts {n_below} concentration(s) strictly below and {n_above} strictly above the 50% control midpoint ({fifty_str}); Sebaugh (2011, Table IV, §8) requires at least {MIN_PLATEAU_CONCENTRATIONS} distinct concentrations with predicted response on each side of 50%, so the absolute {mid_param} estimate and its confidence interval may be poorly determined."
            ),
            remediation: None,
        });
    }
}

/// Append Sebaugh (2011) / Sebaugh & McCray (2003) 4PL bend-point and absolute-IC50 coverage
/// diagnostics to `result.checklist` (`SP6.3`, `SPA24`).
pub(super) fn append_sebaugh_plateau_checks(
    result: &mut ResultSheet,
    fit: &NonlinearFitResult,
    datasets: &[DatasetSeries],
    nl_spec: &NonlinearFitSpec,
) {
    if !fit.status.is_converged_or_ambiguous() && !fit.has_partial_independent_convergence() {
        return;
    }
    let canonical_id = canonical_builtin_equation_id(&fit.equation_id).unwrap_or(fit.equation_id.as_str());
    let Some(kind) = classify_four_pl(canonical_id) else {
        return;
    };
    let linear_non_negative = matches!(kind, FourPlKind::Relative { log_x: false, .. } | FourPlKind::Absolute { log_x: false, .. });
    let active_xs = active_distinct_xs_by_dataset(fit, datasets, nl_spec, linear_non_negative);
    match kind {
        FourPlKind::Relative { log_x, is_inhibition, mid_param } => {
            check_relative_4pl_plateaus(result, fit, &active_xs, log_x, is_inhibition, mid_param);
        }
        FourPlKind::Absolute { mid_param, .. } => {
            check_absolute_4pl_plateaus(result, fit, canonical_id, &active_xs, mid_param);
        }
    }
}

/// Append a `ChecklistStatus::Info` note in the details drawer distinguishing relative EC50/IC50
/// from absolute IC50 (`SP6.2`, `SP10.1`; Sebaugh 2011).
pub(super) fn append_effective_dose_definition_check(result: &mut ResultSheet, fit: &NonlinearFitResult) {
    let Some(def) = effective_dose_definition(&fit.equation_id) else {
        return;
    };
    let (assumption, metric, explanation) = match def {
        EffectiveDoseDefinition::Relative { label: "ECF" } => (
            "Effective dose definition (relative ECF)".to_owned(),
            "Relative ECF".to_owned(),
            "Reported ECF is a relative effective dose (concentration at F% of the span between the curve's fitted Bottom and Top asymptotes), distinct from an absolute IC50 defined at a fixed 50% assay-control response (Sebaugh 2011).".to_owned(),
        ),
        EffectiveDoseDefinition::Relative { label } => (
            format!("Effective dose definition (relative {label})"),
            format!("Relative {label}"),
            format!(
                "Reported {label} is a relative {label} (the concentration at the midpoint halfway between this curve's fitted Bottom and Top asymptotes), distinct from an absolute IC50 defined at a fixed 50% assay-control response (Sebaugh 2011)."
            ),
        ),
        EffectiveDoseDefinition::AbsoluteIc50 => (
            "Effective dose definition (absolute IC50)".to_owned(),
            "Absolute IC50".to_owned(),
            "Reported IC50 is an absolute IC50 (the concentration at the fixed 50% control response halfway between Control0 and Control100), distinct from a relative IC50 defined halfway between the fitted Bottom and Top asymptotes; absolute IC50 requires accurate, stable 0% and 100% assay controls (Sebaugh 2011).".to_owned(),
        ),
        EffectiveDoseDefinition::Normalized { label } => (
            format!("Effective dose definition (normalized {label})"),
            format!("Normalized {label} (Y = 50)"),
            format!(
                "Reported {label} is the concentration at Y = 50 on a fixed 0–100 normalized response scale (Bottom = 0, Top = 100), distinct from a free-asymptote relative {label} (midpoint between fitted Bottom and Top) or an absolute IC50 defined from explicit 0% and 100% controls (Sebaugh 2011)."
            ),
        ),
    };
    result.checklist.push(ChecklistItem {
        assumption,
        status: ChecklistStatus::Info,
        diagnostic_metric: Some(metric),
        explanation,
        remediation: None,
    });
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]
mod tests {
    use super::*;
    use crate::diagnostics::CovarianceDiagnostics;
    use crate::solver::{InferenceAvailability, LikelihoodCriteriaAvailability};
    use curvebook_doc::{AnalysisKind, AnalysisSpec};
    use curvebook_fit_models::error::{FitIdentifiability, FitStatus};
    use curvebook_fit_models::types::DataPoint;

    #[test]
    fn absolute_4pl_warns_when_fitted_asymptotes_do_not_span_fifty_percent_midpoint() {
        let nl = NonlinearFitSpec::new("absolute_ic50_4pl");
        let spec = AnalysisSpec::new("res-abs-span", "ds-1", AnalysisKind::NonlinearRegression(Box::new(nl.clone()))).unwrap();
        let mut result = ResultSheet::new(spec).unwrap();
        let ds_res = FittedDatasetResult {
            data_set_index: 0,
            label: "Curve A".to_owned(),
            params: vec![60.0, 95.0, -6.0, 1.0, 0.0, 100.0],
            param_names: vec![
                "Bottom".to_owned(),
                "Top".to_owned(),
                "LogIC50".to_owned(),
                "HillSlope".to_owned(),
                "Control0".to_owned(),
                "Control100".to_owned(),
            ],
            observed_x_range: Some((-9.0, -3.0)),
            y_hat: Vec::new(),
            x_values: Vec::new(),
            observed_y: Vec::new(),
            weights: Vec::new(),
            residuals: Vec::new(),
            weighted_residuals: Vec::new(),
            studentized_residuals: Vec::new(),
            ss_residual: 0.0,
            r_squared: 1.0,
            sy_x: 0.0,
            rsdr: None,
            runs_test: None,
            status: FitStatus::Converged,
            failure_reason: None,
            identifiability: FitIdentifiability::Identifiable,
            ambiguous: false,
            exact_zero_var: false,
            iterations: 5,
            n_obs: 6,
            k_free: 4,
            df: 2,
            effective_k_free: None,
            effective_df: None,
            weighted_ss: 0.0,
            aic_c: None,
            bic: None,
            likelihood_criteria_availability: LikelihoodCriteriaAvailability::Available,
            normality: None,
            normality_anderson_darling: None,
            normality_lilliefors_ks: None,
            homoscedasticity: None,
            lack_of_fit: None,
            n_outliers: 0,
            predicted_y_neg_log_weight_sum: None,
            poisson_ll: None,
            adj_r_squared: 1.0,
            rmse: 0.0,
            weighted_r_squared: None,
            weighted_adj_r_squared: None,
            weighted_rmse: None,
            weighted_sy_x: None,
            poisson_gof: None,
            centered_poly_eval: None,
            curvature: None,
            relative_offset_orthogonality: None,
            curve_overlay: None,
        };
        let fit = NonlinearFitResult {
            equation_id: "absolute_ic50_4pl".to_owned(),
            equation_name: "Absolute IC50, four parameter".to_owned(),
            fit_method: FitMethod::LeastSquares,
            inference_availability: InferenceAvailability::Available,
            status: FitStatus::Converged,
            identifiability: FitIdentifiability::Identifiable,
            iterations: 5,
            n_obs: 6,
            n_outliers_excluded: 0,
            k_free: 4,
            df: 2,
            rss: 0.0,
            weighted_ss: 0.0,
            rsd: 0.0,
            rsdr: None,
            predicted_y_neg_log_weight_sum: None,
            r_squared: 1.0,
            adj_r_squared: 1.0,
            rmse: 0.0,
            weighted_r_squared: None,
            weighted_adj_r_squared: None,
            weighted_rmse: None,
            weighted_sy_x: None,
            poisson_gof: None,
            aic_c: None,
            bic: None,
            likelihood_criteria_availability: LikelihoodCriteriaAvailability::Available,
            parameters: Vec::new(),
            fixed_constants: Vec::new(),
            covariance: CovarianceDiagnostics {
                standard_errors: Vec::new(),
                symmetric_ci_lower: Vec::new(),
                symmetric_ci_upper: Vec::new(),
                covariance_matrix: Vec::new(),
                correlation_matrix: Vec::new(),
                dependencies: Vec::new(),
                numerical_rank: 4,
                ambiguous: false,
            },
            datasets: vec![ds_res],
            derived_scalars: Vec::new(),
            runs_test: None,
            lack_of_fit: None,
            normality: None,
            normality_anderson_darling: None,
            normality_lilliefors_ks: None,
            homoscedasticity: None,
            rout: None,
            interpolated_x: Vec::new(),
            interpolated_y: Vec::new(),
            curvature: None,
            relative_offset_orthogonality: None,
            has_shared_parameters: false,
        };
        let series = vec![DatasetSeries {
            data_set_index: 0,
            label: "Curve A".to_owned(),
            points: [-9.0, -8.0, -7.0, -5.0, -4.0, -3.0].into_iter().map(|x| DataPoint::xy(x, 75.0)).collect(),
            unknowns_y: Vec::new(),
            unknowns_x: Vec::new(),
            is_pre_summarized: false,
            column_title_value: None,
        }];
        append_sebaugh_plateau_checks(&mut result, &fit, &series, &nl);
        assert_eq!(result.checklist.len(), 1);
        assert_eq!(result.checklist[0].status, ChecklistStatus::Warn);
        assert!(result.checklist[0].explanation.contains("do not span the 50% control midpoint"));
    }
}
