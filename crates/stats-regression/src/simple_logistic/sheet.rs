//! `ResultSheet` extraction, formatting, and sigmoid/ROC overlay builder for standalone
//! simple logistic regression.
//!
//! # References
//!
//! - Hosmer, D. W., Lemeshow, S., & Sturdivant, R. X. (2013). *Applied Logistic Regression*
//!   (3rd ed.). Hoboken, NJ: Wiley. `doi:10.1002/9781118548387`.
//! - Albert, A., & Anderson, J. A. (1984). On the existence of maximum likelihood estimates in
//!   logistic regression models. *Biometrika*, 71(1), 1–10. `doi:10.1093/biomet/71.1.1`.
//! - Heinze, G., & Schemper, M. (2002). A solution to the problem of separation in logistic
//!   regression. *Statistics in Medicine*, 21(16), 2409–2419. `doi:10.1002/sim.1047`.

use curvebook_doc::{
    AnalysisKind, AnalysisSpec, CellValue, ChecklistStatus, CurveSamplePoint, DataSheet, FittedCurveOverlay, ObservationAccounting,
    ObservationAccountingKind, ResultCell, ResultSheet, ResultTabKind, SimpleLogisticSpec, TableArchetype,
};
use curvebook_math::ConfidenceLevel;
use curvebook_math::dist::norm_two_sided_isf;
use curvebook_stats_core::common::{
    KvTabBuilder, TabBuilder, append_ignored_text_checklist_and_footnote, append_listwise_filtered_checklist_and_footnote, checklist_item, ci_cell,
    count_cell, enforce_summary_mode_matrix, init_result_sheet, is_ignored_non_numeric_cell, num_cell, opt_num_cell, p_cell_at_alpha, push_scalar,
    record_omitted_row_reason, sanitize_result_sheet_floats, text_cell, try_resolve_selected_indices, values_equal_within_rounding,
};
use curvebook_stats_core::error::StatsError;

use super::{
    ProfileCi, SimpleLogisticResult, SimpleLogisticSeparation, StandardizedLogisticFit, predict_prob_with_ci_std, simple_logistic_regression_rows,
};

// ============================================================================
// ResultSheet Builder
// ============================================================================

struct ExtractedXyBinaryDataset {
    data_set_index: usize,
    title: String,
    observed: Vec<(usize, f64, f64)>,
    unknown_x: Vec<(usize, f64)>,
    ignored_text_cells: usize,
    accounting: ObservationAccounting,
}

struct ExtractedXyBinaryBatch {
    datasets: Vec<ExtractedXyBinaryDataset>,
    x_title: String,
    x_excluded_cells: usize,
    x_non_numeric_cells: usize,
    x_only_omitted: ObservationAccounting,
}

fn scan_xy_shared_x_audit(xy: &curvebook_doc::XyTable, is_gen_seq: bool) -> (String, usize, usize) {
    let x_title = if xy.x_title.trim().is_empty() { String::from("X") } else { xy.x_title.clone() };
    if is_gen_seq {
        let x_excluded_cells = (0..xy.row_count()).filter(|&row| xy.x_cell_audit_at(row).0).count();
        return (x_title, x_excluded_cells, 0);
    }
    let mut x_excluded_cells = 0_usize;
    let mut x_non_numeric_cells = 0_usize;
    for subs in &xy.x_cells {
        for c in subs {
            if c.excluded {
                x_excluded_cells += 1;
            } else if is_ignored_non_numeric_cell(c) {
                x_non_numeric_cells += 1;
            }
        }
    }
    (x_title, x_excluded_cells, x_non_numeric_cells)
}

fn extract_xy_binary_datasets(sheet: &DataSheet, spec: &AnalysisSpec) -> Result<ExtractedXyBinaryBatch, StatsError> {
    let TableArchetype::Xy(xy) = &sheet.archetype else {
        return Err(StatsError::IncompatibleTable { analysis: "Simple logistic regression", actual: sheet.archetype.kind() });
    };
    if xy.y_subcolumn_mode.is_pre_summarized() || xy.y_subcolumn_mode.subcolumn_count() != 1 {
        return Err(StatsError::InvalidParameter {
            name: "y_subcolumn_mode (simple logistic regression requires single-subcolumn Y)",
            value: xy.y_subcolumn_mode.subcolumn_count() as f64,
        });
    }
    let selected = try_resolve_selected_indices(&spec.selected_data_sets, xy.data_sets.len())?;
    if selected.is_empty() {
        return Err(StatsError::EmptyInput);
    }

    let n_rows = xy.row_count();
    let is_gen_seq = matches!(xy.x_mode, curvebook_doc::XColumnMode::GeneratedSequence { .. });
    let (x_title, x_excluded_cells, x_non_numeric_cells) = scan_xy_shared_x_audit(xy, is_gen_seq);
    let mut row_had_any_y_entry = vec![false; n_rows];
    let mut datasets = Vec::with_capacity(selected.len());
    for ds_idx in selected {
        let col = &xy.data_sets[ds_idx];
        let mut observed = Vec::new();
        let mut unknown_x = Vec::new();
        let mut ignored_text_cells = 0_usize;
        let mut acc = ObservationAccounting::new(ObservationAccountingKind::Regression, 0);

        for (row, had_y_entry) in row_had_any_y_entry.iter_mut().enumerate() {
            let x_val = xy.x_summary_at(row)?;
            let (x_excl, x_non_num, _) = xy.x_cell_audit_at(row);
            let y_cell = col.cells.get(row).and_then(|r| r.first());
            let y_has_entry = y_cell.is_some_and(|c| c.excluded || !c.is_empty());
            let y_excl = y_cell.is_some_and(|c| c.excluded);
            if y_has_entry {
                *had_y_entry = true;
            }
            if y_excl {
                acc.excluded_cells += 1;
            }
            if let Some(cell) = y_cell
                && !cell.excluded
            {
                match &cell.value {
                    CellValue::Text(_) if is_ignored_non_numeric_cell(cell) => {
                        ignored_text_cells += 1;
                        acc.ignored_non_numeric_cells += 1;
                        record_omitted_row_reason(&mut acc, x_excl, true, false);
                        continue;
                    }
                    CellValue::Number(yv) if !yv.is_finite() => {
                        return Err(StatsError::InvalidParameter { name: "Y (must be binary 0 or 1)", value: *yv });
                    }
                    _ => {}
                }
            }
            let Some(xv) = x_val.filter(|v| v.is_finite()) else {
                if y_has_entry {
                    record_omitted_row_reason(&mut acc, x_excl || y_excl, x_non_num, false);
                }
                continue;
            };
            match y_cell {
                None => {
                    unknown_x.push((row, xv));
                }
                Some(cell) if cell.excluded => {
                    record_omitted_row_reason(&mut acc, true, false, false);
                }
                Some(cell) => match &cell.value {
                    CellValue::Empty => {
                        unknown_x.push((row, xv));
                    }
                    CellValue::Number(yv) => {
                        if !yv.is_finite() || (*yv != 0.0 && *yv != 1.0) {
                            return Err(StatsError::InvalidParameter { name: "Y (must be binary 0 or 1)", value: *yv });
                        }
                        observed.push((row, xv, *yv));
                    }
                    CellValue::Text(_) => {
                        // Whitespace-only text cell behaves as empty unknown X when not ignored non-numeric.
                        unknown_x.push((row, xv));
                    }
                },
            }
        }
        acc.analyzed = observed.len();
        datasets.push(ExtractedXyBinaryDataset {
            data_set_index: ds_idx,
            title: col.title.clone(),
            observed,
            unknown_x,
            ignored_text_cells,
            accounting: acc,
        });
    }

    let mut x_only_omitted = ObservationAccounting::new(ObservationAccountingKind::Regression, 0);
    for (row, &had_y) in row_had_any_y_entry.iter().enumerate() {
        if had_y {
            continue;
        }
        let (x_excl, x_non_num, x_has_entry) = xy.x_cell_audit_at(row);
        if !x_has_entry {
            continue;
        }
        if xy.x_summary_at(row)?.filter(|v| v.is_finite()).is_none() {
            record_omitted_row_reason(&mut x_only_omitted, x_excl, x_non_num, false);
        }
    }

    Ok(ExtractedXyBinaryBatch { datasets, x_title, x_excluded_cells, x_non_numeric_cells, x_only_omitted })
}

fn build_sigmoid_overlay(
    ds: &ExtractedXyBinaryDataset,
    res: &SimpleLogisticResult,
    fit: Option<&StandardizedLogisticFit>,
    sl_spec: &SimpleLogisticSpec,
    confidence: ConfidenceLevel,
) -> Result<Option<FittedCurveOverlay>, StatsError> {
    let Some(std_fit) = fit.filter(|_| res.converged) else {
        return Ok(Some(FittedCurveOverlay {
            data_set_index: ds.data_set_index,
            equation_id: String::from("simple_logistic"),
            points: Vec::new(),
            converged: false,
            ambiguous: true,
        }));
    };
    let segments = sl_spec.plot_segments.unwrap_or(SimpleLogisticSpec::DEFAULT_PLOT_SEGMENTS);
    if !(1..=SimpleLogisticSpec::MAX_PLOT_SEGMENTS).contains(&segments) {
        return Err(StatsError::InvalidParameter { name: "plot_segments", value: segments as f64 });
    }
    let mut data_min = f64::INFINITY;
    let mut data_max = f64::NEG_INFINITY;
    for &(_, x, _) in &ds.observed {
        data_min = data_min.min(x);
        data_max = data_max.max(x);
    }
    let x_min = sl_spec.plot_x_min.unwrap_or(data_min);
    let x_max = sl_spec.plot_x_max.unwrap_or(data_max);
    if !x_min.is_finite() || !x_max.is_finite() || x_max <= x_min {
        return Err(StatsError::InvalidParameter { name: "plot_x_range", value: x_max - x_min });
    }
    let z_crit = norm_two_sided_isf(confidence.alpha())?;
    let n_pts = segments + 1;
    let mut points = Vec::with_capacity(n_pts);
    for i in 0..n_pts {
        let frac = (i as f64) / (segments as f64);
        let x = (1.0 - frac) * x_min + frac * x_max;
        let (p, (lo, hi)) = predict_prob_with_ci_std(x, std_fit, z_crit);
        let (ci_lower, ci_upper) = if sl_spec.confidence_bands { (Some(lo), Some(hi)) } else { (None, None) };
        points.push(CurveSamplePoint { x, y: p, ci_lower, ci_upper, pred_lower: None, pred_upper: None });
    }
    Ok(Some(FittedCurveOverlay {
        data_set_index: ds.data_set_index,
        equation_id: String::from("simple_logistic"),
        points,
        converged: true,
        ambiguous: false,
    }))
}

fn ratio_profile_ci_cell(beta_ci: ProfileCi, ratio_ci: ProfileCi) -> (ResultCell, bool) {
    if let (Some(lo), Some(hi)) = (ratio_ci.lower, ratio_ci.upper)
        && (lo >= hi || values_equal_within_rounding(lo, hi))
    {
        return (ResultCell::Empty, true);
    }
    if beta_ci.lower.is_some() && beta_ci.upper.is_some() && ratio_ci.lower.is_none() && ratio_ci.upper.is_none() {
        return (ResultCell::Empty, true);
    }
    (ratio_ci.to_result_cell(), false)
}

fn append_parameter_rows(tab: &mut TabBuilder, ds_label: Option<&str>, res: &SimpleLogisticResult, p_fmt: curvebook_doc::PValueFormat, alpha: f64) {
    let prefix = ds_label.map(|l| format!("{l}: ")).unwrap_or_default();
    tab.push_row(
        format!("{prefix}beta_0 (Intercept)"),
        vec![
            opt_num_cell(res.beta0.is_finite().then_some(res.beta0)),
            opt_num_cell(res.se_beta0.is_finite().then_some(res.se_beta0)),
            res.profile_ci_beta0.to_result_cell(),
            opt_num_cell(res.wald_z_beta0.is_finite().then_some(res.wald_z_beta0)),
            if res.wald_p_beta0.is_finite() { p_cell_at_alpha(res.wald_p_beta0, p_fmt, alpha) } else { ResultCell::Empty },
        ],
    );
    tab.push_row(
        format!("{prefix}beta_1 (Slope)"),
        vec![
            opt_num_cell(res.beta1.is_finite().then_some(res.beta1)),
            opt_num_cell(res.se_beta1.is_finite().then_some(res.se_beta1)),
            res.profile_ci_beta1.to_result_cell(),
            opt_num_cell(res.wald_z_beta1.is_finite().then_some(res.wald_z_beta1)),
            if res.wald_p_beta1.is_finite() { p_cell_at_alpha(res.wald_p_beta1, p_fmt, alpha) } else { ResultCell::Empty },
        ],
    );
    let (or0_cell, or0_collapsed) = ratio_profile_ci_cell(res.profile_ci_beta0, res.odds_ratio_ci_beta0);
    tab.push_row(
        format!("{prefix}Odds Ratio (beta_0)"),
        vec![
            opt_num_cell(res.odds_ratio_beta0.is_finite().then_some(res.odds_ratio_beta0)),
            ResultCell::Empty,
            or0_cell,
            ResultCell::Empty,
            ResultCell::Empty,
        ],
    );
    let (or1_cell, or1_collapsed) = ratio_profile_ci_cell(res.profile_ci_beta1, res.odds_ratio_ci_beta1);
    tab.push_row(
        format!("{prefix}Odds Ratio (beta_1)"),
        vec![
            opt_num_cell(res.odds_ratio_beta1.is_finite().then_some(res.odds_ratio_beta1)),
            ResultCell::Empty,
            or1_cell,
            ResultCell::Empty,
            ResultCell::Empty,
        ],
    );
    if or0_collapsed || or1_collapsed {
        tab.push_footnote(
            "Ratio-scale odds-ratio CI collapsed within floating-point precision (or exceeded f64 range) and was omitted; inspect the log-odds beta CI.",
        );
    }
    tab.push_row(
        format!("{prefix}X at 50%"),
        vec![opt_num_cell(res.x50), ResultCell::Empty, res.x50_profile_ci.to_result_cell(), ResultCell::Empty, ResultCell::Empty],
    );
}

fn append_gof_rows(kv: &mut KvTabBuilder, ds_label: Option<&str>, res: &SimpleLogisticResult, p_fmt: curvebook_doc::PValueFormat, alpha: f64) {
    let pfx = |name: &str| ds_label.map_or_else(|| name.to_owned(), |l| format!("{l}: {name}"));
    kv.push_cell(pfx("N"), count_cell(res.n));
    kv.push_cell(pfx("Events (Y = 1)"), count_cell(res.n_events));
    kv.push_cell(pfx("Non-events (Y = 0)"), count_cell(res.n_non_events));
    kv.push_cell(pfx("Separation status"), text_cell(res.separation.label()));
    kv.push_cell(pfx("Null deviance (D0)"), num_cell(res.deviance_null));
    kv.push_cell(pfx("Model deviance (D1)"), opt_num_cell(res.deviance_model.is_finite().then_some(res.deviance_model)));
    kv.push_cell(pfx("Likelihood ratio G^2"), opt_num_cell(res.lr_chi2.is_finite().then_some(res.lr_chi2)));
    kv.push_cell(pfx("LR df"), num_cell(res.lr_df));
    kv.push_cell(pfx("Likelihood ratio P"), if res.lr_p.is_finite() { p_cell_at_alpha(res.lr_p, p_fmt, alpha) } else { ResultCell::Empty });
    kv.push_cell(pfx("AIC"), opt_num_cell(res.aic.is_finite().then_some(res.aic)));
    kv.push_cell(pfx("AICc"), opt_num_cell(res.aicc.is_finite().then_some(res.aicc)));
    kv.push_cell(pfx("BIC"), opt_num_cell(res.bic.is_finite().then_some(res.bic)));
    kv.push_cell(pfx("Tjur's R squared"), opt_num_cell(res.tjur_r2.is_finite().then_some(res.tjur_r2)));
    kv.push_cell(pfx("Cox-Snell R squared"), opt_num_cell(res.cox_snell_r2.is_finite().then_some(res.cox_snell_r2)));
    kv.push_cell(pfx("Nagelkerke R squared"), opt_num_cell(res.nagelkerke_r2.is_finite().then_some(res.nagelkerke_r2)));
    kv.push_cell(pfx("McFadden R squared"), opt_num_cell(res.mcfadden_r2.is_finite().then_some(res.mcfadden_r2)));
    if let Some(roc) = &res.roc {
        kv.push_cell(pfx("Apparent (in-sample) ROC AUC"), num_cell(roc.auc));
        if let Some(se) = roc.se {
            kv.push_cell(pfx("ROC AUC SE (DeLong)"), num_cell(se));
        }
        if let Some(ci) = roc.ci {
            kv.push_cell(pfx("ROC AUC CI"), ci_cell(ci.0, ci.1));
        }
        if let Some(p) = roc.p_value_vs_05 {
            kv.push_cell(pfx("ROC P (vs 0.5)"), p_cell_at_alpha(p, p_fmt, alpha));
        }
    }
    kv.push_cell(pfx("Classification cutoff"), num_cell(res.classification_cutoff));
    kv.push_cell(pfx("Accuracy"), opt_num_cell(res.accuracy.is_finite().then_some(res.accuracy)));
    kv.push_cell(pfx("Sensitivity"), opt_num_cell(res.sensitivity.is_finite().then_some(res.sensitivity)));
    kv.push_cell(pfx("Specificity"), opt_num_cell(res.specificity.is_finite().then_some(res.specificity)));
}

fn push_dataset_scalars(out: &mut ResultSheet, data_set_index: usize, res: &SimpleLogisticResult) {
    let ds = Some(data_set_index);
    push_scalar(out, "Beta0", ds, res.beta0);
    push_scalar(out, "Beta1", ds, res.beta1);
    push_scalar(out, "SE_Beta0", ds, res.se_beta0);
    push_scalar(out, "SE_Beta1", ds, res.se_beta1);
    push_scalar(out, "OR_Beta0", ds, res.odds_ratio_beta0);
    push_scalar(out, "OR_Beta1", ds, res.odds_ratio_beta1);
    if let Some(x50) = res.x50 {
        push_scalar(out, "X50", ds, x50);
    }
    push_scalar(out, "Wald_Z", ds, res.wald_z_beta1);
    push_scalar(out, "Wald_P", ds, res.wald_p_beta1);
    push_scalar(out, "LR_G2", ds, res.lr_chi2);
    push_scalar(out, "LR_P", ds, res.lr_p);
    push_scalar(out, "Deviance_Null", ds, res.deviance_null);
    push_scalar(out, "Deviance_Model", ds, res.deviance_model);
    push_scalar(out, "AIC", ds, res.aic);
    push_scalar(out, "AICc", ds, res.aicc);
    push_scalar(out, "Tjur_R2", ds, res.tjur_r2);
    push_scalar(out, "CoxSnell_R2", ds, res.cox_snell_r2);
    push_scalar(out, "Nagelkerke_R2", ds, res.nagelkerke_r2);
    if let Some(roc) = &res.roc {
        push_scalar(out, "ROC_AUC", ds, roc.auc);
        if let Some(se) = roc.se {
            push_scalar(out, "ROC_AUC_SE", ds, se);
        }
    }
    push_scalar(out, "Accuracy", ds, res.accuracy);
}

/// Execute [`curvebook_doc::AnalysisKind::SimpleLogisticRegression`] against an `XY` [`DataSheet`]
/// and assemble a complete [`ResultSheet`].
pub fn run_simple_logistic_analysis(sheet: &DataSheet, spec: &AnalysisSpec, sl_spec: &SimpleLogisticSpec) -> Result<ResultSheet, StatsError> {
    enforce_summary_mode_matrix(sheet, &AnalysisKind::SimpleLogisticRegression(*sl_spec))?;
    let batch = extract_xy_binary_datasets(sheet, spec)?;
    let datasets = &batch.datasets;
    let mut out = init_result_sheet(spec)?;
    let alpha = spec.confidence_level.alpha();
    let multi = datasets.len() > 1;

    let mut params_tab = TabBuilder::new("parameter-estimates", "Parameter Estimates", ResultTabKind::ParametersAndConfidenceIntervals).headers([
        "Estimate",
        "Asymptotic SE",
        "Profile CI",
        "Wald Z",
        "Wald P",
    ]);
    let mut gof_kv = KvTabBuilder::new("goodness-of-fit", "Goodness of Fit", ResultTabKind::MainSummary, "Value");
    let mut roc_tab = TabBuilder::new("roc-curve", "Apparent (in-sample) ROC Curve", ResultTabKind::CurveCoordinates).headers([
        "Probability Cutoff",
        "Sensitivity",
        "Specificity",
        "1 - Specificity",
        "Youden's J",
    ]);
    let mut class_tab = TabBuilder::new("row-classification", "Row Classification", ResultTabKind::InterpolatedUnknowns).headers([
        "Row",
        "X",
        "Observed Y",
        "Predicted P(Y=1)",
        "CI Lower",
        "CI Upper",
        "Predicted Class",
        "Row Type",
    ]);

    let mut ignored_text_details: Vec<(String, usize)> = Vec::new();
    if batch.x_non_numeric_cells > 0 {
        ignored_text_details.push((batch.x_title.clone(), batch.x_non_numeric_cells));
    }
    let mut has_roc_rows = false;
    let mut has_class_rows = false;

    for ds in datasets {
        if ds.ignored_text_cells > 0 {
            ignored_text_details.push((ds.title.clone(), ds.ignored_text_cells));
        }
        let (res, std_fit) = simple_logistic_regression_rows(&ds.observed, &ds.unknown_x, sl_spec.classification_cutoff, spec.confidence_level)?;
        let ds_label = multi.then_some(ds.title.as_str());

        append_parameter_rows(&mut params_tab, ds_label, &res, spec.p_value_format, alpha);
        append_gof_rows(&mut gof_kv, ds_label, &res, spec.p_value_format, alpha);
        push_dataset_scalars(&mut out, ds.data_set_index, &res);

        if res.separation != SimpleLogisticSeparation::None {
            params_tab.push_footnote(format!("{}: {}", ds.title, res.separation.explanation()));
            out.checklist.push(checklist_item(
                format!("Simple logistic separation ({})", ds.title),
                ChecklistStatus::Violated,
                Some(res.separation.label().to_owned()),
                res.separation.explanation(),
            ));
        } else {
            out.checklist.push(checklist_item(
                format!("Simple logistic convergence ({})", ds.title),
                ChecklistStatus::Info,
                Some(format!(
                    "G^2 = {}, {}",
                    curvebook_math::format_adaptive_scalar(res.lr_chi2, 4),
                    crate::format_checklist_p_clause("P", res.lr_p)
                )),
                res.separation.explanation(),
            ));
            if res.n_events.min(res.n_non_events) < 10 {
                out.checklist.push(checklist_item(
                    format!("Events per variable ({})", ds.title),
                    ChecklistStatus::Warn,
                    Some(format!("min(n1, n0) = {}", res.n_events.min(res.n_non_events))),
                    format!(
                        "Minority outcome count is {} (< 10); asymptotic Wald approximations may be less accurate than profile-likelihood CIs.",
                        res.n_events.min(res.n_non_events)
                    ),
                ));
            }
        }

        if let Some(roc) = &res.roc {
            has_roc_rows = true;
            if let Some(reason) = roc.inference_omission {
                let msg = format!("{}: {}", ds.title, reason.explanation());
                gof_kv.push_footnote(msg.clone());
                roc_tab.push_footnote(msg);
                out.checklist.push(checklist_item(
                    format!("Apparent (in-sample) ROC AUC ({})", ds.title),
                    ChecklistStatus::Warn,
                    Some(format!("AUC = {:.3}", roc.auc)),
                    reason.explanation(),
                ));
            }
            for (pt_idx, pt) in roc.points.iter().enumerate() {
                let row_label = if multi { format!("{} #{}", ds.title, pt_idx + 1) } else { format!("Point {}", pt_idx + 1) };
                roc_tab.push_row(
                    row_label,
                    vec![
                        num_cell(pt.cutoff),
                        num_cell(pt.sensitivity),
                        num_cell(pt.specificity),
                        num_cell(pt.one_minus_specificity),
                        num_cell(pt.youden_j),
                    ],
                );
            }
        }

        if sl_spec.emit_row_classification && !res.row_predictions.is_empty() {
            has_class_rows = true;
            for row in &res.row_predictions {
                let row_label = if multi { format!("{} Row {}", ds.title, row.row_index + 1) } else { format!("Row {}", row.row_index + 1) };
                class_tab.push_row(
                    row_label,
                    vec![
                        count_cell(row.row_index + 1),
                        num_cell(row.x),
                        opt_num_cell(row.observed_y),
                        num_cell(row.predicted_prob),
                        num_cell(row.prob_ci.0),
                        num_cell(row.prob_ci.1),
                        num_cell(f64::from(row.predicted_class)),
                        text_cell(if row.is_unknown_row { "Predicted (blank Y)" } else { "Observed" }),
                    ],
                );
            }
        }

        if let Some(overlay) = build_sigmoid_overlay(ds, &res, std_fit.as_ref(), sl_spec, spec.confidence_level)? {
            out.fitted_curves.push(overlay);
        }
        if let Some(roc) = &res.roc {
            let curve_pts: Vec<CurveSamplePoint> = roc
                .points
                .iter()
                .map(|pt| CurveSamplePoint {
                    x: pt.one_minus_specificity,
                    y: pt.sensitivity,
                    ci_lower: None,
                    ci_upper: None,
                    pred_lower: None,
                    pred_upper: None,
                })
                .collect();
            out.fitted_curves.push(FittedCurveOverlay {
                data_set_index: ds.data_set_index,
                equation_id: String::from("ROC"),
                converged: true,
                ambiguous: false,
                points: curve_pts,
            });
        }
    }

    out.tabs.push(params_tab.build());
    out.tabs.push(gof_kv.build());
    if has_roc_rows {
        out.tabs.push(roc_tab.build());
    }
    if sl_spec.emit_row_classification && has_class_rows {
        out.tabs.push(class_tab.build());
    }
    let mut total_acc = batch.x_only_omitted;
    total_acc.excluded_cells = batch.x_excluded_cells;
    total_acc.ignored_non_numeric_cells = batch.x_non_numeric_cells;
    for ds in datasets {
        total_acc.analyzed = total_acc.analyzed.saturating_add(ds.accounting.analyzed);
        total_acc.omitted_excluded = total_acc.omitted_excluded.saturating_add(ds.accounting.omitted_excluded);
        total_acc.omitted_non_numeric = total_acc.omitted_non_numeric.saturating_add(ds.accounting.omitted_non_numeric);
        total_acc.omitted_invalid = total_acc.omitted_invalid.saturating_add(ds.accounting.omitted_invalid);
        total_acc.omitted_missing = total_acc.omitted_missing.saturating_add(ds.accounting.omitted_missing);
        total_acc.ignored_non_numeric_cells = total_acc.ignored_non_numeric_cells.saturating_add(ds.accounting.ignored_non_numeric_cells);
        total_acc.excluded_cells = total_acc.excluded_cells.saturating_add(ds.accounting.excluded_cells);
    }
    out.observation_accounting = Some(total_acc);
    append_listwise_filtered_checklist_and_footnote(&mut out, "Simple logistic regression", total_acc.rows_omitted(), total_acc.analyzed);
    append_ignored_text_checklist_and_footnote(&mut out, "Simple logistic regression", &ignored_text_details);

    sanitize_result_sheet_floats(&mut out)?;
    Ok(out)
}
