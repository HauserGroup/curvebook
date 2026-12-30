//! Exhaustive analysis-spec column and hook remapping for `table.deleteColumns`.
//!
//! Shifts surviving column indices downward, drops/resets direct references to deleted columns
//! with actionable warnings, and leaves zero dangling indices across every [`AnalysisKind`]
//! variant (`Pitfall #18`).

use curvebook_doc::{
    AnalysisKind, AnalysisSpec, BaselineKind, CurveContrastFamily, ExtractColumnRef, FormulaTerm, GlmWeightSpec, HookSource, ModelFormulaSpec,
    MultiplicityMethod, MultiplicitySpec, MultivariateSpec, NormalizeAnchor, ParameterScope, SheetId, SimulationMode, SurvivalAnalysisSpec,
    TableKind, TransformAnalysisSpec,
};

use super::col_plan::{ColMapTarget, ConversionColPlan};
use super::remap_analysis::SourceRemapMeta;
use super::remap_rows::resolve_factorial_multiplicity_target_factor;

fn map_col_opt(plan: &ConversionColPlan, col: usize) -> Option<usize> {
    match plan.cols.get(col) {
        Some(ColMapTarget::Exact(new_c)) => Some(*new_c),
        Some(ColMapTarget::Expanded(vec)) => vec.first().copied(),
        Some(ColMapTarget::MovedToX | ColMapTarget::Unmappable) | None => None,
    }
}

fn filter_map_cols(plan: &ConversionColPlan, cols: &[usize], label: &str, sheet_title: &str, warnings: &mut Vec<String>) -> Vec<usize> {
    let mut out = Vec::with_capacity(cols.len());
    let mut dropped = Vec::new();
    for &c in cols {
        match map_col_opt(plan, c) {
            Some(nc) => {
                if !out.contains(&nc) {
                    out.push(nc);
                }
            }
            None => dropped.push(c),
        }
    }
    if !dropped.is_empty() {
        warnings.push(format!("Result sheet `{sheet_title}`: dropped deleted column(s) {dropped:?} from {label}"));
    }
    out
}

fn remap_opt_col_drop(plan: &ConversionColPlan, opt: &mut Option<usize>, label: &str, sheet_title: &str, warnings: &mut Vec<String>) {
    if let Some(old) = *opt {
        match map_col_opt(plan, old) {
            Some(nc) => *opt = Some(nc),
            None => {
                *opt = None;
                warnings.push(format!("Result sheet `{sheet_title}`: cleared deleted column {old} from {label}"));
            }
        }
    }
}

fn remap_req_col_clamp(plan: &ConversionColPlan, col: &mut usize, label: &str, sheet_title: &str, warnings: &mut Vec<String>) {
    match map_col_opt(plan, *col) {
        Some(nc) => *col = nc,
        None => {
            let old = *col;
            *col = 0;
            warnings.push(format!("Result sheet `{sheet_title}`: {label} (column {old}) was deleted; reset to column 0"));
        }
    }
}

fn remap_model_formula_delete(formula: &mut ModelFormulaSpec, plan: &ConversionColPlan, label: &str, sheet_title: &str, warnings: &mut Vec<String>) {
    let before = formula.terms.len();
    formula.terms.retain_mut(|term| match term {
        FormulaTerm::Main(c) | FormulaTerm::Sqrt(c) | FormulaTerm::Ln(c) | FormulaTerm::Log10(c) => {
            let Some(nc) = map_col_opt(plan, *c) else { return false };
            *c = nc;
            true
        }
        FormulaTerm::Interaction2(a, b) => {
            let (Some(na), Some(nb)) = (map_col_opt(plan, *a), map_col_opt(plan, *b)) else { return false };
            *a = na;
            *b = nb;
            true
        }
        FormulaTerm::Interaction3(a, b, c) => {
            let (Some(na), Some(nb), Some(nc)) = (map_col_opt(plan, *a), map_col_opt(plan, *b), map_col_opt(plan, *c)) else { return false };
            *a = na;
            *b = nb;
            *c = nc;
            true
        }
        FormulaTerm::Power { column, .. } => {
            let Some(nc) = map_col_opt(plan, *column) else { return false };
            *column = nc;
            true
        }
    });
    if formula.terms.len() < before {
        warnings
            .push(format!("Result sheet `{sheet_title}`: dropped {} {label} term(s) referencing deleted column(s)", before - formula.terms.len()));
    }
}

fn remap_multiplicity_delete(mult: &mut MultiplicitySpec, plan: &ConversionColPlan, label: &str, sheet_title: &str, warnings: &mut Vec<String>) {
    if let MultiplicityMethod::Dunnett { control_column } = &mut mult.method {
        remap_req_col_clamp(plan, control_column, &format!("{label} Dunnett control_column"), sheet_title, warnings);
    }
    remap_opt_col_drop(plan, &mut mult.control_column, &format!("{label} control_column"), sheet_title, warnings);
    if let Some(pairs) = &mut mult.selected_pairs {
        let before = pairs.len();
        pairs.retain_mut(|(a, b)| {
            let (Some(na), Some(nb)) = (map_col_opt(plan, *a), map_col_opt(plan, *b)) else { return false };
            *a = na;
            *b = nb;
            true
        });
        if pairs.len() < before {
            warnings.push(format!("Result sheet `{sheet_title}`: dropped {} {label} pair(s) referencing deleted column(s)", before - pairs.len()));
        }
        if pairs.is_empty() {
            mult.selected_pairs = None;
        }
    }
}

fn remap_hook_slot_delete(
    slot: &mut Option<HookSource>,
    target_sheet_id: &SheetId,
    plan: &ConversionColPlan,
    label: &str,
    sheet_title: &str,
    warnings: &mut Vec<String>,
) {
    if let Some(HookSource::ColumnTitleValue { data_sheet_id, data_set_index }) = slot.as_mut()
        && data_sheet_id == target_sheet_id
    {
        match map_col_opt(plan, *data_set_index) {
            Some(nc) => *data_set_index = nc,
            None => {
                let old = *data_set_index;
                *slot = None;
                warnings.push(format!(
                    "Result sheet `{sheet_title}`: dropped ColumnTitleValue hook on deleted column {old} of `{target_sheet_id}` ({label})"
                ));
            }
        }
    }
}

fn remap_normalize_anchor_delete(
    anchor: &mut NormalizeAnchor,
    fallback: NormalizeAnchor,
    target_sheet_id: &SheetId,
    plan: &ConversionColPlan,
    is_source_sheet: bool,
    sheet_title: &str,
    warnings: &mut Vec<String>,
) {
    let label = match fallback {
        NormalizeAnchor::ColumnMin => "Normalize zero_anchor",
        _ => "Normalize hundred_anchor",
    };
    match anchor {
        NormalizeAnchor::Hooked(HookSource::ColumnTitleValue { data_sheet_id, data_set_index }) if data_sheet_id == target_sheet_id => {
            match map_col_opt(plan, *data_set_index) {
                Some(nc) => *data_set_index = nc,
                None => {
                    let old = *data_set_index;
                    *anchor = fallback;
                    warnings.push(format!(
                        "Result sheet `{sheet_title}`: dropped ColumnTitleValue hook on deleted column {old} of `{target_sheet_id}` ({label})"
                    ));
                }
            }
        }
        NormalizeAnchor::ControlColumnMean { column } if is_source_sheet => match map_col_opt(plan, *column) {
            Some(nc) => *column = nc,
            None => {
                let old = *column;
                *anchor = fallback;
                warnings.push(format!("Result sheet `{sheet_title}`: reset {label} control column {old} after column deletion"));
            }
        },
        NormalizeAnchor::ColumnMin
        | NormalizeAnchor::ColumnMax
        | NormalizeAnchor::ColumnSum
        | NormalizeAnchor::FirstRow
        | NormalizeAnchor::LastRow
        | NormalizeAnchor::FixedValue(_)
        | NormalizeAnchor::ControlColumnMean { .. }
        | NormalizeAnchor::Hooked(_) => {}
    }
}

fn remap_hooks_delete(
    kind: &mut AnalysisKind,
    target_sheet_id: &SheetId,
    plan: &ConversionColPlan,
    is_source_sheet: bool,
    sheet_title: &str,
    warnings: &mut Vec<String>,
) {
    match kind {
        AnalysisKind::Transform(TransformAnalysisSpec::Normalize { zero_anchor, hundred_anchor, .. }) => {
            remap_normalize_anchor_delete(zero_anchor, NormalizeAnchor::ColumnMin, target_sheet_id, plan, is_source_sheet, sheet_title, warnings);
            remap_normalize_anchor_delete(hundred_anchor, NormalizeAnchor::ColumnMax, target_sheet_id, plan, is_source_sheet, sheet_title, warnings);
        }
        AnalysisKind::Transform(TransformAnalysisSpec::Simulate { simulation_mode: Some(SimulationMode::Column(col_sim)), .. }) => {
            for slot in &mut col_sim.hooked_means {
                remap_hook_slot_delete(slot, target_sheet_id, plan, "Simulate hooked_means", sheet_title, warnings);
            }
        }
        AnalysisKind::NonlinearRegression(nl) => {
            for rule in &mut nl.parameter_rules {
                if let ParameterScope::HookedConstant(HookSource::ColumnTitleValue { data_sheet_id, data_set_index }) = &mut rule.scope
                    && data_sheet_id == target_sheet_id
                {
                    match map_col_opt(plan, *data_set_index) {
                        Some(nc) => *data_set_index = nc,
                        None => {
                            let old = *data_set_index;
                            let pname = rule.name.clone();
                            rule.scope = ParameterScope::Local;
                            warnings.push(format!(
                                "Result sheet `{sheet_title}`: dropped ColumnTitleValue hook on deleted column {old} of `{target_sheet_id}` for parameter `{pname}`"
                            ));
                        }
                    }
                }
            }
            if let Some(dist) = &mut nl.plot_distribution {
                for slot in &mut dist.parameter_hooks {
                    remap_hook_slot_delete(slot, target_sheet_id, plan, "NonlinearRegression plot_distribution", sheet_title, warnings);
                }
            }
        }
        _ => {}
    }
}

fn remap_x_then_y_col_delete(
    col: &mut usize,
    plan: &ConversionColPlan,
    source_meta: &SourceRemapMeta,
    label: &str,
    sheet_title: &str,
    warnings: &mut Vec<String>,
) {
    if source_meta.is_xy {
        if let Some(ds_idx) = col.checked_sub(1) {
            match map_col_opt(plan, ds_idx) {
                Some(nc) => *col = nc.saturating_add(1),
                None => {
                    let old = *col;
                    *col = 1;
                    warnings.push(format!("Result sheet `{sheet_title}`: {label} (col {old}) was deleted; reset to first Y column"));
                }
            }
        }
    } else {
        remap_req_col_clamp(plan, col, label, sheet_title, warnings);
    }
}

fn remap_extract_role_ref(
    role_slot: &mut Option<ExtractColumnRef>,
    plan: &ConversionColPlan,
    role_name: &str,
    sheet_title: &str,
    warnings: &mut Vec<String>,
) {
    if let Some(ExtractColumnRef::Index(idx)) = role_slot.as_mut() {
        match map_col_opt(plan, *idx) {
            Some(nc) => *idx = nc,
            None => {
                let old = *idx;
                *role_slot = None;
                warnings.push(format!("Result sheet `{sheet_title}`: cleared deleted column {old} from SelectAndTransform role `{role_name}`"));
            }
        }
    }
}

fn remap_transform_spec_delete(
    tx: &mut TransformAnalysisSpec,
    target_sheet_id: &SheetId,
    plan: &ConversionColPlan,
    sheet_title: &str,
    warnings: &mut Vec<String>,
) {
    match tx {
        TransformAnalysisSpec::Normalize { .. } => {
            // Both hooked and ControlColumnMean anchors already remapped in `remap_hooks_delete`.
        }
        TransformAnalysisSpec::RemoveBaseline { baseline_columns, baseline_kind, .. } => {
            if let Some(kind) = baseline_kind.as_mut() {
                match kind {
                    BaselineKind::ColumnsRowWise(cols) => {
                        *cols = filter_map_cols(plan, cols, "RemoveBaseline ColumnsRowWise", sheet_title, warnings);
                    }
                    BaselineKind::ColumnsMean(cols) => {
                        *cols = filter_map_cols(plan, cols, "RemoveBaseline ColumnsMean", sheet_title, warnings);
                    }
                    BaselineKind::PairedEveryOtherColumn => {
                        warnings.push(format!(
                            "Result sheet `{sheet_title}`: deleting columns changed PairedEveryOtherColumn pairing on `{target_sheet_id}`"
                        ));
                    }
                    BaselineKind::Constant(_)
                    | BaselineKind::RowRangeMean { .. }
                    | BaselineKind::FirstAndLastLinear { .. }
                    | BaselineKind::OlsLinearWithX { .. } => {}
                }
            }
            if !baseline_columns.is_empty() {
                *baseline_columns = filter_map_cols(plan, baseline_columns, "RemoveBaseline baseline_columns", sheet_title, warnings);
            }
        }
        TransformAnalysisSpec::RandomSample { stratify_column, .. } => {
            remap_opt_col_drop(plan, stratify_column, "RandomSample stratify_column", sheet_title, warnings);
        }
        TransformAnalysisSpec::SelectAndTransform { subject_column, row_title_column, contingency_count_column, roles, .. } => {
            remap_opt_col_drop(plan, subject_column, "SelectAndTransform subject_column", sheet_title, warnings);
            remap_opt_col_drop(plan, row_title_column, "SelectAndTransform row_title_column", sheet_title, warnings);
            remap_opt_col_drop(plan, contingency_count_column, "SelectAndTransform contingency_count_column", sheet_title, warnings);
            if let Some(bindings) = roles.as_mut() {
                remap_extract_role_ref(&mut bindings.x, plan, "x", sheet_title, warnings);
                remap_extract_role_ref(&mut bindings.response, plan, "response", sheet_title, warnings);
                remap_extract_role_ref(&mut bindings.group, plan, "group", sheet_title, warnings);
                remap_extract_role_ref(&mut bindings.row_factor, plan, "row_factor", sheet_title, warnings);
                remap_extract_role_ref(&mut bindings.column_factor, plan, "column_factor", sheet_title, warnings);
                remap_extract_role_ref(&mut bindings.replicate, plan, "replicate", sheet_title, warnings);
                remap_extract_role_ref(&mut bindings.subject, plan, "subject", sheet_title, warnings);
            }
        }
        TransformAnalysisSpec::Math { .. }
        | TransformAnalysisSpec::Transpose { .. }
        | TransformAnalysisSpec::PruneRows { .. }
        | TransformAnalysisSpec::Simulate { .. } => {}
    }
}

fn remap_factorial_anova_delete(
    s: &mut curvebook_doc::FactorialAnovaSpec,
    plan: &ConversionColPlan,
    source_meta: &SourceRemapMeta,
    sheet_title: &str,
    warnings: &mut Vec<String>,
) {
    let is_mv_factorial = !s.multifactor_columns.is_empty() || s.response_column.is_some();
    s.multifactor_columns = filter_map_cols(plan, &s.multifactor_columns, "FactorialAnova multifactor_columns", sheet_title, warnings);
    remap_opt_col_drop(plan, &mut s.response_column, "FactorialAnova response_column", sheet_title, warnings);
    if is_mv_factorial {
        if let Some(f) = s.formula.as_mut() {
            remap_model_formula_delete(f, plan, "FactorialAnova formula", sheet_title, warnings);
        }
    } else if !s.three_way && plan.target_table_kind == TableKind::Grouped {
        let old_cols = plan.cols.len();
        let new_cols = plan.converted_col_count;
        let radices = [source_meta.row_count.unwrap_or(0), old_cols];
        let targets_col_factor = resolve_factorial_multiplicity_target_factor(&s.multiplicity, s.control_factor, &radices) == Some(1);
        if targets_col_factor {
            remap_multiplicity_delete(&mut s.multiplicity, plan, "FactorialAnova multiplicity", sheet_title, warnings);
        }
        if !s.preselected_pairs.is_empty() && old_cols > 0 {
            let before = s.preselected_pairs.len();
            s.preselected_pairs.retain_mut(|(a, b)| {
                let map_cell = |flat: usize| -> Option<usize> {
                    let row = flat / old_cols;
                    let col = flat % old_cols;
                    let new_col = map_col_opt(plan, col)?;
                    row.checked_mul(new_cols)?.checked_add(new_col)
                };
                let (Some(na), Some(nb)) = (map_cell(*a), map_cell(*b)) else { return false };
                *a = na;
                *b = nb;
                true
            });
            if s.preselected_pairs.len() < before {
                warnings.push(format!(
                    "Result sheet `{sheet_title}`: dropped {} FactorialAnova preselected_pairs referencing deleted column(s)",
                    before - s.preselected_pairs.len()
                ));
            }
        }
    } else if !s.three_way && s.control_factor != Some(0) {
        remap_multiplicity_delete(&mut s.multiplicity, plan, "FactorialAnova multiplicity", sheet_title, warnings);
    }
}

/// Remap one [`AnalysisSpec`] after deleting columns described by `plan` on `target_sheet_id`.
///
/// Leaves zero dangling column indices and records warnings for every dropped or reset reference.
pub(super) fn remap_analysis_spec_for_delete_columns(
    spec: &mut AnalysisSpec,
    target_sheet_id: &SheetId,
    plan: &ConversionColPlan,
    source_meta: &SourceRemapMeta,
    warnings: &mut Vec<String>,
) {
    let sheet_title = spec.effective_title().to_owned();
    let is_source_sheet = spec.source_sheet_id.as_ref() == Some(target_sheet_id);
    remap_hooks_delete(&mut spec.kind, target_sheet_id, plan, is_source_sheet, &sheet_title, warnings);
    if !is_source_sheet {
        return;
    }

    let selected_was_empty = spec.selected_data_sets.is_empty();
    if !selected_was_empty {
        spec.selected_data_sets = filter_map_cols(plan, &spec.selected_data_sets, "selected_data_sets", &sheet_title, warnings);
        if spec.selected_data_sets.is_empty() {
            warnings.push(format!(
                "Result sheet `{sheet_title}`: all explicitly selected columns were deleted; selection reverted to all remaining columns"
            ));
        }
    }

    for numbering in &mut spec.level_numbering {
        numbering.columns = filter_map_cols(plan, &numbering.columns, "level_numbering", &sheet_title, warnings);
    }

    match &mut spec.kind {
        AnalysisKind::Transform(tx) => remap_transform_spec_delete(tx, target_sheet_id, plan, &sheet_title, warnings),
        AnalysisKind::OneWayAnova(s) => remap_multiplicity_delete(&mut s.multiplicity, plan, "OneWayAnova multiplicity", &sheet_title, warnings),
        AnalysisKind::Ancova(s) => {
            remap_req_col_clamp(plan, &mut s.response_column, "Ancova response_column", &sheet_title, warnings);
            remap_req_col_clamp(plan, &mut s.group_column, "Ancova group_column", &sheet_title, warnings);
            s.covariate_columns = filter_map_cols(plan, &s.covariate_columns, "Ancova covariate_columns", &sheet_title, warnings);
            if plan.target_table_kind == TableKind::Xy && selected_was_empty {
                remap_multiplicity_delete(&mut s.multiplicity, plan, "Ancova multiplicity", &sheet_title, warnings);
            }
        }
        AnalysisKind::MultipleRowTTests(s) => {
            remap_multiplicity_delete(&mut s.multiplicity, plan, "MultipleRowTTests multiplicity", &sheet_title, warnings);
        }
        AnalysisKind::NestedComparison(s) => {
            remap_multiplicity_delete(&mut s.multiplicity, plan, "NestedComparison multiplicity", &sheet_title, warnings);
        }
        AnalysisKind::TwoGroupComparison(s) => {
            remap_opt_col_drop(plan, &mut s.mv_group_column, "TwoGroupComparison mv_group_column", &sheet_title, warnings);
            remap_opt_col_drop(plan, &mut s.mv_response_column, "TwoGroupComparison mv_response_column", &sheet_title, warnings);
        }
        AnalysisKind::BlandAltman(s) => {
            if plan.target_table_kind == TableKind::Xy && s.xy_compare_x_vs_y.unwrap_or(plan.cols.len() == 1) {
                s.xy_compare_x_vs_y = Some(true);
                let old = s.effective_xy_y_column();
                match map_col_opt(plan, old) {
                    Some(nc) => {
                        s.xy_y_column = if nc == 0 && s.xy_y_column.is_none() { None } else { Some(nc) };
                    }
                    None => {
                        s.xy_y_column = Some(plan.oob_index());
                        warnings.push(format!("Result sheet `{sheet_title}`: BlandAltman xy_y_column (column {old}) was deleted"));
                    }
                }
            } else {
                if plan.target_table_kind == TableKind::Xy && s.xy_compare_x_vs_y.is_none() && plan.cols.len() > 1 {
                    s.xy_compare_x_vs_y = Some(false);
                }
                remap_req_col_clamp(plan, &mut s.column_a, "BlandAltman column_a", &sheet_title, warnings);
                remap_req_col_clamp(plan, &mut s.column_b, "BlandAltman column_b", &sheet_title, warnings);
            }
        }
        AnalysisKind::PassingBablok(s) => {
            remap_x_then_y_col_delete(&mut s.x_column, plan, source_meta, "PassingBablok x_column", &sheet_title, warnings);
            remap_x_then_y_col_delete(&mut s.y_column, plan, source_meta, "PassingBablok y_column", &sheet_title, warnings);
        }
        AnalysisKind::PValueStack(s) => remap_opt_col_drop(plan, &mut s.column, "PValueStack column", &sheet_title, warnings),
        AnalysisKind::FactorialAnova(s) => remap_factorial_anova_delete(s, plan, source_meta, &sheet_title, warnings),
        AnalysisKind::Survival(s) => match s {
            SurvivalAnalysisSpec::KaplanMeier {
                multiplicity,
                mv_time_column,
                mv_status_column,
                mv_group_column,
                mv_status_columns,
                mv_group_columns,
                ..
            } => {
                let uses_cohort_columns = mv_group_column.is_none()
                    && mv_group_columns.is_empty()
                    && mv_time_column.is_none()
                    && mv_status_column.is_none()
                    && mv_status_columns.is_empty();
                remap_opt_col_drop(plan, mv_time_column, "KaplanMeier mv_time_column", &sheet_title, warnings);
                remap_opt_col_drop(plan, mv_status_column, "KaplanMeier mv_status_column", &sheet_title, warnings);
                remap_opt_col_drop(plan, mv_group_column, "KaplanMeier mv_group_column", &sheet_title, warnings);
                *mv_status_columns = filter_map_cols(plan, mv_status_columns, "KaplanMeier mv_status_columns", &sheet_title, warnings);
                *mv_group_columns = filter_map_cols(plan, mv_group_columns, "KaplanMeier mv_group_columns", &sheet_title, warnings);
                if uses_cohort_columns {
                    remap_multiplicity_delete(multiplicity, plan, "KaplanMeier multiplicity", &sheet_title, warnings);
                }
            }
            SurvivalAnalysisSpec::CoxProportionalHazards {
                time_column,
                status_column,
                predictor_columns,
                reference_levels,
                formula,
                covariate_profiles,
                nested_comparison,
                ..
            } => {
                remap_req_col_clamp(plan, time_column, "Cox time_column", &sheet_title, warnings);
                remap_req_col_clamp(plan, status_column, "Cox status_column", &sheet_title, warnings);
                *predictor_columns = filter_map_cols(plan, predictor_columns, "Cox predictor_columns", &sheet_title, warnings);
                let ref_before = reference_levels.len();
                reference_levels.retain_mut(|(col, _)| {
                    let Some(nc) = map_col_opt(plan, *col) else { return false };
                    *col = nc;
                    true
                });
                if reference_levels.len() < ref_before {
                    warnings.push(format!("Result sheet `{sheet_title}`: dropped Cox reference_levels entry referencing deleted column(s)"));
                }
                if let Some(f) = formula.as_mut() {
                    remap_model_formula_delete(f, plan, "Cox formula", &sheet_title, warnings);
                }
                if let Some(nf) = nested_comparison.as_mut() {
                    remap_model_formula_delete(nf, plan, "Cox nested_comparison", &sheet_title, warnings);
                }
                for profile in covariate_profiles.iter_mut() {
                    profile.numeric_values.retain_mut(|(col, _)| {
                        let Some(nc) = map_col_opt(plan, *col) else { return false };
                        *col = nc;
                        true
                    });
                    profile.categorical_values.retain_mut(|(col, _)| {
                        let Some(nc) = map_col_opt(plan, *col) else { return false };
                        *col = nc;
                        true
                    });
                }
            }
        },
        AnalysisKind::GeneralizedLinearModel(s) => {
            remap_req_col_clamp(plan, &mut s.response_column, "GLM response_column", &sheet_title, warnings);
            s.predictor_columns = filter_map_cols(plan, &s.predictor_columns, "GLM predictor_columns", &sheet_title, warnings);
            let ref_before = s.reference_levels.len();
            s.reference_levels.retain_mut(|(col, _)| {
                let Some(nc) = map_col_opt(plan, *col) else { return false };
                *col = nc;
                true
            });
            if s.reference_levels.len() < ref_before {
                warnings.push(format!("Result sheet `{sheet_title}`: dropped GLM reference_levels entry referencing deleted column(s)"));
            }
            if let GlmWeightSpec::Column(col) = &mut s.weights {
                match map_col_opt(plan, *col) {
                    Some(nc) => *col = nc,
                    None => {
                        let old = *col;
                        s.weights = GlmWeightSpec::None;
                        warnings.push(format!("Result sheet `{sheet_title}`: cleared GLM weights column {old} after column deletion"));
                    }
                }
            }
            if let Some(f) = s.formula.as_mut() {
                remap_model_formula_delete(f, plan, "GLM formula", &sheet_title, warnings);
            }
            if let Some(nf) = s.nested_comparison.as_mut() {
                remap_model_formula_delete(nf, plan, "GLM nested_comparison", &sheet_title, warnings);
            }
        }
        AnalysisKind::Multivariate(s) => match s {
            MultivariateSpec::Pca { pcr_outcome_column, .. } => {
                remap_opt_col_drop(plan, pcr_outcome_column, "PCA pcr_outcome_column", &sheet_title, warnings);
            }
            MultivariateSpec::MultipleImputation { response_column, predictor_columns, .. } => {
                remap_opt_col_drop(plan, response_column, "MultipleImputation response_column", &sheet_title, warnings);
                *predictor_columns = filter_map_cols(plan, predictor_columns, "MultipleImputation predictor_columns", &sheet_title, warnings);
            }
            MultivariateSpec::CorrelationMatrix { .. } | MultivariateSpec::Clustering { .. } => {}
        },
        AnalysisKind::Manova(s) => {
            remap_opt_col_drop(plan, &mut s.group_column, "MANOVA group_column", &sheet_title, warnings);
            s.response_columns = filter_map_cols(plan, &s.response_columns, "MANOVA response_columns", &sheet_title, warnings);
        }
        AnalysisKind::CompetingRisks(s) => {
            remap_opt_col_drop(plan, &mut s.time_column, "CompetingRisks time_column", &sheet_title, warnings);
            remap_opt_col_drop(plan, &mut s.status_column, "CompetingRisks status_column", &sheet_title, warnings);
            remap_opt_col_drop(plan, &mut s.group_column, "CompetingRisks group_column", &sheet_title, warnings);
        }
        AnalysisKind::CochranMantelHaenszel(s) => {
            remap_opt_col_drop(plan, &mut s.exposure_column, "CMH exposure_column", &sheet_title, warnings);
            remap_opt_col_drop(plan, &mut s.outcome_column, "CMH outcome_column", &sheet_title, warnings);
            remap_opt_col_drop(plan, &mut s.stratum_column, "CMH stratum_column", &sheet_title, warnings);
            remap_opt_col_drop(plan, &mut s.count_column, "CMH count_column", &sheet_title, warnings);
        }
        AnalysisKind::NonlinearRegression(nl) => {
            nl.mv_group_columns = filter_map_cols(plan, &nl.mv_group_columns, "NonlinearRegression mv_group_columns", &sheet_title, warnings);
            nl.mv_x_columns = filter_map_cols(plan, &nl.mv_x_columns, "NonlinearRegression mv_x_columns", &sheet_title, warnings);
            remap_opt_col_drop(plan, &mut nl.mv_y_column, "NonlinearRegression mv_y_column", &sheet_title, warnings);
            nl.mv_y_columns = filter_map_cols(plan, &nl.mv_y_columns, "NonlinearRegression mv_y_columns", &sheet_title, warnings);
            if plan.target_table_kind == TableKind::MultipleVariables && !nl.mv_group_columns.is_empty() {
                return;
            }
            for rule in &mut nl.parameter_rules {
                if let ParameterScope::PerDatasetConstant(pairs) = &mut rule.scope {
                    let before = pairs.len();
                    pairs.retain_mut(|(col, _)| {
                        let Some(nc) = map_col_opt(plan, *col) else { return false };
                        *col = nc;
                        true
                    });
                    if pairs.len() < before {
                        warnings.push(format!(
                            "Result sheet `{sheet_title}`: dropped PerDatasetConstant constraint on deleted column(s) for `{}`",
                            rule.name
                        ));
                    }
                }
            }
            if let Some(contrasts) = &mut nl.parameter_contrasts
                && let CurveContrastFamily::VsControl { control_dataset_index } = &mut contrasts.family
            {
                remap_req_col_clamp(plan, control_dataset_index, "NonlinearRegression control_dataset_index", &sheet_title, warnings);
            }
        }
        AnalysisKind::Contingency(s) => {
            if selected_was_empty {
                remap_opt_col_drop(plan, &mut s.nnt_outcome_column, "Contingency nnt_outcome_column", &sheet_title, warnings);
            }
        }
        AnalysisKind::DescriptiveStats(_)
        | AnalysisKind::OutlierDetection(_)
        | AnalysisKind::RocCurve(_)
        | AnalysisKind::LinearRegression(_)
        | AnalysisKind::FitSplineLowess(_)
        | AnalysisKind::PowerAnalysis(_)
        | AnalysisKind::SimpleLogisticRegression(_)
        | AnalysisKind::LeveneTest(_)
        | AnalysisKind::AreaUnderCurve(_)
        | AnalysisKind::ImportedSnapshot(_)
        | AnalysisKind::RowStatistics(_)
        | AnalysisKind::FractionOfTotal(_)
        | AnalysisKind::CurveCalculus(_)
        | AnalysisKind::MonteCarloSimulation(_)
        | AnalysisKind::FrequencyDistribution(_) => {}
    }
}
