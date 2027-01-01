//! Exhaustive analysis-spec column and hook remapping for `table.deleteColumns`.
//!
//! Shifts surviving column indices downward, poisons direct references to deleted columns so
//! downstream analyses fail cleanly naming the missing column instead of silently rebinding to
//! another column (`F4`, `F5`, `Pitfall #18`), and propagates through every [`AnalysisKind`]
//! variant.

use curvebook_doc::{
    AnalysisKind, AnalysisSpec, BaselineKind, CurveContrastFamily, ExtractColumnRef, FormulaTerm, GlmWeightSpec, HookSource, ModelFormulaSpec,
    MultiplicityMethod, MultiplicitySpec, MultivariateSpec, NormalizeAnchor, ParameterScope, SheetId, SimulationMode, SurvivalAnalysisSpec,
    TableKind, TransformAnalysisSpec,
};

use super::col_plan::{ColMapTarget, ConversionColPlan};
use super::remap_analysis::{POISON_COL_SENTINEL, SourceRemapMeta, two_group_method_is_one_sample};
use super::remap_rows::resolve_factorial_multiplicity_target_factor;

fn map_col_opt(plan: &ConversionColPlan, col: usize) -> Option<usize> {
    match plan.cols.get(col) {
        Some(ColMapTarget::Exact(new_c)) => Some(*new_c),
        Some(ColMapTarget::Expanded(vec)) => vec.first().copied(),
        Some(ColMapTarget::MovedToX | ColMapTarget::Unmappable) | None => None,
    }
}

fn filter_map_cols(
    plan: &ConversionColPlan,
    source_meta: &SourceRemapMeta,
    cols: &[usize],
    label: &str,
    sheet_title: &str,
    warnings: &mut Vec<String>,
) -> Vec<usize> {
    let mut out = Vec::with_capacity(cols.len());
    let mut dropped = Vec::new();
    for &c in cols {
        match map_col_opt(plan, c) {
            Some(nc) => {
                if !out.contains(&nc) {
                    out.push(nc);
                }
            }
            None => dropped.push(source_meta.column_label(c)),
        }
    }
    if !dropped.is_empty() {
        warnings.push(format!("Result sheet `{sheet_title}`: deleted {} referenced by {label}", dropped.join(", ")));
    }
    out
}

fn map_col_list_poison(
    plan: &ConversionColPlan,
    source_meta: &SourceRemapMeta,
    cols: &[usize],
    label: &str,
    sheet_title: &str,
    warnings: &mut Vec<String>,
) -> Vec<usize> {
    let mut out = Vec::with_capacity(cols.len());
    let mut deleted = Vec::new();
    for &c in cols {
        match map_col_opt(plan, c) {
            Some(nc) => {
                if !out.contains(&nc) {
                    out.push(nc);
                }
            }
            None => {
                deleted.push(source_meta.column_label(c));
                if !out.contains(&POISON_COL_SENTINEL) {
                    out.push(POISON_COL_SENTINEL);
                }
            }
        }
    }
    if !deleted.is_empty() {
        warnings.push(format!("Result sheet `{sheet_title}`: deleted {} referenced by {label}", deleted.join(", ")));
    }
    out
}

fn remap_opt_col_poison(
    plan: &ConversionColPlan,
    source_meta: &SourceRemapMeta,
    opt: &mut Option<usize>,
    label: &str,
    sheet_title: &str,
    warnings: &mut Vec<String>,
) {
    if let Some(old) = *opt {
        match map_col_opt(plan, old) {
            Some(nc) => *opt = Some(nc),
            None => {
                *opt = Some(POISON_COL_SENTINEL);
                warnings.push(format!(
                    "Result sheet `{sheet_title}`: {} referenced by {label} was deleted; update column settings to recalculate",
                    source_meta.column_label(old)
                ));
            }
        }
    }
}

fn remap_req_col_poison(
    plan: &ConversionColPlan,
    source_meta: &SourceRemapMeta,
    col: &mut usize,
    label: &str,
    sheet_title: &str,
    warnings: &mut Vec<String>,
) {
    match map_col_opt(plan, *col) {
        Some(nc) => *col = nc,
        None => {
            let old = *col;
            *col = POISON_COL_SENTINEL;
            warnings.push(format!(
                "Result sheet `{sheet_title}`: {label} ({}) was deleted; update column settings to recalculate",
                source_meta.column_label(old)
            ));
        }
    }
}

fn remap_model_formula_delete(
    formula: &mut ModelFormulaSpec,
    plan: &ConversionColPlan,
    source_meta: &SourceRemapMeta,
    label: &str,
    sheet_title: &str,
    warnings: &mut Vec<String>,
) {
    let mut deleted = Vec::new();
    let mut map_term_col = |c: &mut usize| match map_col_opt(plan, *c) {
        Some(nc) => *c = nc,
        None => {
            deleted.push(source_meta.column_label(*c));
            *c = POISON_COL_SENTINEL;
        }
    };
    for term in &mut formula.terms {
        match term {
            FormulaTerm::Main(c) | FormulaTerm::Sqrt(c) | FormulaTerm::Ln(c) | FormulaTerm::Log10(c) => map_term_col(c),
            FormulaTerm::Interaction2(a, b) => {
                map_term_col(a);
                map_term_col(b);
            }
            FormulaTerm::Interaction3(a, b, c) => {
                map_term_col(a);
                map_term_col(b);
                map_term_col(c);
            }
            FormulaTerm::Power { column, .. } => map_term_col(column),
        }
    }
    if !deleted.is_empty() {
        warnings.push(format!("Result sheet `{sheet_title}`: deleted {} referenced by {label}", deleted.join(", ")));
    }
}

fn remap_multiplicity_delete_poison(
    mult: &mut MultiplicitySpec,
    plan: &ConversionColPlan,
    source_meta: &SourceRemapMeta,
    label: &str,
    sheet_title: &str,
    warnings: &mut Vec<String>,
) {
    if let MultiplicityMethod::Dunnett { control_column } = &mut mult.method {
        remap_req_col_poison(plan, source_meta, control_column, &format!("{label} Dunnett control_column"), sheet_title, warnings);
    }
    remap_opt_col_poison(plan, source_meta, &mut mult.control_column, &format!("{label} control_column"), sheet_title, warnings);
    if let Some(pairs) = &mut mult.selected_pairs {
        let mut deleted = Vec::new();
        for (a, b) in pairs.iter_mut() {
            match map_col_opt(plan, *a) {
                Some(na) => *a = na,
                None => {
                    deleted.push(source_meta.column_label(*a));
                    *a = POISON_COL_SENTINEL;
                }
            }
            match map_col_opt(plan, *b) {
                Some(nb) => *b = nb,
                None => {
                    deleted.push(source_meta.column_label(*b));
                    *b = POISON_COL_SENTINEL;
                }
            }
        }
        if !deleted.is_empty() {
            warnings.push(format!("Result sheet `{sheet_title}`: deleted {} referenced by {label} selected_pairs", deleted.join(", ")));
        }
    }
}

fn remap_hook_slot_delete(
    slot: &mut Option<HookSource>,
    target_sheet_id: &SheetId,
    plan: &ConversionColPlan,
    source_meta: &SourceRemapMeta,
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
                *data_set_index = POISON_COL_SENTINEL;
                warnings.push(format!(
                    "Result sheet `{sheet_title}`: ColumnTitleValue hook on deleted {} of `{target_sheet_id}` ({label}) was invalidated",
                    source_meta.column_label(old)
                ));
            }
        }
    }
}

struct DeleteRemapCtx<'a> {
    target_sheet_id: &'a SheetId,
    plan: &'a ConversionColPlan,
    source_meta: &'a SourceRemapMeta,
    sheet_title: &'a str,
}

fn remap_normalize_anchor_delete(
    anchor: &mut NormalizeAnchor,
    label: &str,
    ctx: &DeleteRemapCtx<'_>,
    is_source_sheet: bool,
    warnings: &mut Vec<String>,
) {
    let DeleteRemapCtx { target_sheet_id, plan, source_meta, sheet_title } = *ctx;
    match anchor {
        NormalizeAnchor::Hooked(HookSource::ColumnTitleValue { data_sheet_id, data_set_index }) if data_sheet_id == target_sheet_id => {
            match map_col_opt(plan, *data_set_index) {
                Some(nc) => *data_set_index = nc,
                None => {
                    let old = *data_set_index;
                    *data_set_index = POISON_COL_SENTINEL;
                    warnings.push(format!(
                        "Result sheet `{sheet_title}`: ColumnTitleValue hook on deleted {} of `{target_sheet_id}` ({label}) was invalidated",
                        source_meta.column_label(old)
                    ));
                }
            }
        }
        NormalizeAnchor::ControlColumnMean { column } if is_source_sheet => match map_col_opt(plan, *column) {
            Some(nc) => *column = nc,
            None => {
                let old = *column;
                *column = POISON_COL_SENTINEL;
                warnings.push(format!(
                    "Result sheet `{sheet_title}`: {label} control {} was deleted; update normalization settings to recalculate",
                    source_meta.column_label(old)
                ));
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

fn remap_hooks_delete(kind: &mut AnalysisKind, ctx: &DeleteRemapCtx<'_>, is_source_sheet: bool, warnings: &mut Vec<String>) {
    let DeleteRemapCtx { target_sheet_id, plan, source_meta, sheet_title } = *ctx;
    match kind {
        AnalysisKind::Transform(TransformAnalysisSpec::Normalize { zero_anchor, hundred_anchor, .. }) => {
            remap_normalize_anchor_delete(zero_anchor, "Normalize zero_anchor", ctx, is_source_sheet, warnings);
            remap_normalize_anchor_delete(hundred_anchor, "Normalize hundred_anchor", ctx, is_source_sheet, warnings);
        }
        AnalysisKind::Transform(TransformAnalysisSpec::Simulate { simulation_mode: Some(SimulationMode::Column(col_sim)), .. }) => {
            for slot in &mut col_sim.hooked_means {
                remap_hook_slot_delete(slot, target_sheet_id, plan, source_meta, "Simulate hooked_means", sheet_title, warnings);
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
                            *data_set_index = POISON_COL_SENTINEL;
                            warnings.push(format!(
                                "Result sheet `{sheet_title}`: ColumnTitleValue hook on deleted {} of `{target_sheet_id}` for parameter `{}` was invalidated",
                                source_meta.column_label(old),
                                rule.name
                            ));
                        }
                    }
                }
            }
            if let Some(dist) = &mut nl.plot_distribution {
                for slot in &mut dist.parameter_hooks {
                    remap_hook_slot_delete(slot, target_sheet_id, plan, source_meta, "NonlinearRegression plot_distribution", sheet_title, warnings);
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
                    *col = POISON_COL_SENTINEL;
                    warnings.push(format!(
                        "Result sheet `{sheet_title}`: {label} ({}) was deleted; update column settings to recalculate",
                        source_meta.column_label(ds_idx)
                    ));
                }
            }
        }
    } else {
        remap_req_col_poison(plan, source_meta, col, label, sheet_title, warnings);
    }
}

fn remap_x_then_y_opt_col_delete(
    opt: &mut Option<usize>,
    plan: &ConversionColPlan,
    source_meta: &SourceRemapMeta,
    label: &str,
    sheet_title: &str,
    warnings: &mut Vec<String>,
) {
    if let Some(col) = opt.as_mut() {
        remap_x_then_y_col_delete(col, plan, source_meta, label, sheet_title, warnings);
    }
}

fn remap_x_then_y_col_list_delete(
    cols: &[usize],
    plan: &ConversionColPlan,
    source_meta: &SourceRemapMeta,
    label: &str,
    sheet_title: &str,
    warnings: &mut Vec<String>,
) -> Vec<usize> {
    let mut out = Vec::with_capacity(cols.len());
    for &c in cols {
        let mut mapped = c;
        remap_x_then_y_col_delete(&mut mapped, plan, source_meta, label, sheet_title, warnings);
        if !out.contains(&mapped) {
            out.push(mapped);
        }
    }
    out
}

fn remap_extract_role_ref(
    role_slot: &mut Option<ExtractColumnRef>,
    plan: &ConversionColPlan,
    source_meta: &SourceRemapMeta,
    role_name: &str,
    sheet_title: &str,
    warnings: &mut Vec<String>,
) {
    if let Some(ExtractColumnRef::Index(idx)) = role_slot.as_mut() {
        match map_col_opt(plan, *idx) {
            Some(nc) => *idx = nc,
            None => {
                let old = *idx;
                *idx = POISON_COL_SENTINEL;
                warnings.push(format!(
                    "Result sheet `{sheet_title}`: {} referenced by SelectAndTransform role `{role_name}` was deleted",
                    source_meta.column_label(old)
                ));
            }
        }
    }
}

fn remap_transform_spec_delete(
    tx: &mut TransformAnalysisSpec,
    selected_data_sets: &mut Vec<usize>,
    target_sheet_id: &SheetId,
    plan: &ConversionColPlan,
    source_meta: &SourceRemapMeta,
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
                        *cols = map_col_list_poison(plan, source_meta, cols, "RemoveBaseline ColumnsRowWise", sheet_title, warnings);
                    }
                    BaselineKind::ColumnsMean(cols) => {
                        *cols = map_col_list_poison(plan, source_meta, cols, "RemoveBaseline ColumnsMean", sheet_title, warnings);
                    }
                    BaselineKind::PairedEveryOtherColumn => {
                        *selected_data_sets = vec![POISON_COL_SENTINEL];
                        warnings.push(format!(
                            "Result sheet `{sheet_title}`: deleting columns broke PairedEveryOtherColumn pairing on `{target_sheet_id}`; update baseline settings to recalculate"
                        ));
                    }
                    BaselineKind::Constant(_)
                    | BaselineKind::RowRangeMean { .. }
                    | BaselineKind::FirstAndLastLinear { .. }
                    | BaselineKind::OlsLinearWithX { .. } => {}
                }
            }
            if !baseline_columns.is_empty() {
                *baseline_columns =
                    map_col_list_poison(plan, source_meta, baseline_columns, "RemoveBaseline baseline_columns", sheet_title, warnings);
            }
        }
        TransformAnalysisSpec::RandomSample { stratify_column, .. } => {
            remap_opt_col_poison(plan, source_meta, stratify_column, "RandomSample stratify_column", sheet_title, warnings);
        }
        TransformAnalysisSpec::SelectAndTransform { subject_column, row_title_column, contingency_count_column, roles, .. } => {
            remap_opt_col_poison(plan, source_meta, subject_column, "SelectAndTransform subject_column", sheet_title, warnings);
            remap_opt_col_poison(plan, source_meta, row_title_column, "SelectAndTransform row_title_column", sheet_title, warnings);
            remap_opt_col_poison(plan, source_meta, contingency_count_column, "SelectAndTransform contingency_count_column", sheet_title, warnings);
            if let Some(bindings) = roles.as_mut() {
                remap_extract_role_ref(&mut bindings.x, plan, source_meta, "x", sheet_title, warnings);
                remap_extract_role_ref(&mut bindings.response, plan, source_meta, "response", sheet_title, warnings);
                remap_extract_role_ref(&mut bindings.group, plan, source_meta, "group", sheet_title, warnings);
                remap_extract_role_ref(&mut bindings.row_factor, plan, source_meta, "row_factor", sheet_title, warnings);
                remap_extract_role_ref(&mut bindings.column_factor, plan, source_meta, "column_factor", sheet_title, warnings);
                remap_extract_role_ref(&mut bindings.replicate, plan, source_meta, "replicate", sheet_title, warnings);
                remap_extract_role_ref(&mut bindings.subject, plan, source_meta, "subject", sheet_title, warnings);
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
    s.multifactor_columns =
        map_col_list_poison(plan, source_meta, &s.multifactor_columns, "FactorialAnova multifactor_columns", sheet_title, warnings);
    remap_opt_col_poison(plan, source_meta, &mut s.response_column, "FactorialAnova response_column", sheet_title, warnings);
    if is_mv_factorial {
        if let Some(f) = s.formula.as_mut() {
            remap_model_formula_delete(f, plan, source_meta, "FactorialAnova formula", sheet_title, warnings);
        }
    } else if !s.three_way && plan.target_table_kind == TableKind::Grouped {
        let old_cols = plan.cols.len();
        let new_cols = plan.converted_col_count;
        let radices = [source_meta.row_count.unwrap_or(0), old_cols];
        let targets_col_factor = resolve_factorial_multiplicity_target_factor(&s.multiplicity, s.control_factor, &radices) == Some(1);
        if targets_col_factor {
            remap_multiplicity_delete_poison(&mut s.multiplicity, plan, source_meta, "FactorialAnova multiplicity", sheet_title, warnings);
        }
        if !s.preselected_pairs.is_empty() && old_cols > 0 {
            let mut deleted = Vec::new();
            let map_cell = |flat: usize, deleted: &mut Vec<String>| -> usize {
                let row = flat / old_cols;
                let col = flat % old_cols;
                match map_col_opt(plan, col) {
                    Some(new_col) => row.checked_mul(new_cols).and_then(|base| base.checked_add(new_col)).unwrap_or(curvebook_doc::MAX_SHEET_CELLS),
                    None => {
                        deleted.push(source_meta.column_label(col));
                        curvebook_doc::MAX_SHEET_CELLS
                    }
                }
            };
            for (a, b) in &mut s.preselected_pairs {
                *a = map_cell(*a, &mut deleted);
                *b = map_cell(*b, &mut deleted);
            }
            if !deleted.is_empty() {
                warnings.push(format!("Result sheet `{sheet_title}`: deleted {} referenced by FactorialAnova preselected_pairs", deleted.join(", ")));
            }
        }
    } else if !s.three_way && s.control_factor != Some(0) {
        remap_multiplicity_delete_poison(&mut s.multiplicity, plan, source_meta, "FactorialAnova multiplicity", sheet_title, warnings);
    }
}

/// Build a sub-plan mapping old positions `0..old_selected.len()` of XY `Ancova`'s explicit
/// `selected_data_sets` into their new positions in `new_selected` (or `Unmappable` if deleted).
fn build_selected_position_subplan(old_selected: &[usize], new_selected: &[usize], plan: &ConversionColPlan) -> (ConversionColPlan, SourceRemapMeta) {
    let cols = old_selected
        .iter()
        .map(|&old_col| {
            map_col_opt(plan, old_col)
                .and_then(|new_col| new_selected.iter().position(|&c| c == new_col))
                .map_or(ColMapTarget::Unmappable, ColMapTarget::Exact)
        })
        .collect();
    let sub_plan = ConversionColPlan {
        cols,
        x_injected_at_col0: false,
        preserves_cell_shape: true,
        transposes_row_subcol: false,
        drop_stale_annotations_on_unmappable: false,
        target_table_kind: plan.target_table_kind,
        converted_col_count: new_selected.len(),
    };
    (sub_plan, SourceRemapMeta::default())
}

/// If a wide `TwoGroupComparison`, `RocCurve`, or `MultipleRowTTests` had an empty
/// `selected_data_sets` (implicitly comparing the first columns or splitting all columns into two
/// halves), poison `selected_data_sets` when any implicit column was deleted, or materialize the
/// shifted indices so the analysis never silently rebinds to different surviving columns (`F5`).
fn handle_unselected_wide_delete(
    spec: &mut AnalysisSpec,
    plan: &ConversionColPlan,
    source_meta: &SourceRemapMeta,
    sheet_title: &str,
    warnings: &mut Vec<String>,
) {
    if !spec.selected_data_sets.is_empty() {
        return;
    }
    let source_kind = source_meta.source_kind.unwrap_or(plan.target_table_kind);
    let required = match &spec.kind {
        AnalysisKind::TwoGroupComparison(tg) if tg.mv_group_column.is_none() && tg.mv_response_column.is_none() => {
            if two_group_method_is_one_sample(tg.method) { 1 } else { 2 }
        }
        AnalysisKind::RocCurve(_) => 2,
        AnalysisKind::MultipleRowTTests(_) => match source_kind {
            TableKind::Grouped | TableKind::Xy => 2,
            TableKind::MultipleVariables => source_meta.mv_numeric_cols.len(),
            _ => plan.cols.len(),
        },
        AnalysisKind::OneWayAnova(anova)
            if source_kind == TableKind::Grouped
                && matches!(anova.method, curvebook_doc::OneWayMethod::RepeatedMeasures { .. })
                && anova.multiplicity.effective_control_column().is_none() =>
        {
            1
        }
        _ => return,
    };
    let default_cols: Vec<usize> = match source_kind {
        TableKind::Column | TableKind::Grouped | TableKind::Xy => {
            if plan.cols.len() < required {
                return;
            }
            (0..required).collect()
        }
        TableKind::MultipleVariables => {
            if source_meta.mv_numeric_cols.len() < required {
                return;
            }
            source_meta.mv_numeric_cols.iter().take(required).copied().collect()
        }
        _ => return,
    };
    let mut mapped = Vec::with_capacity(default_cols.len());
    let mut deleted = Vec::new();
    for &c in &default_cols {
        match map_col_opt(plan, c) {
            Some(nc) => mapped.push(nc),
            None => deleted.push(source_meta.column_label(c)),
        }
    }
    if !deleted.is_empty() {
        spec.selected_data_sets = vec![POISON_COL_SENTINEL];
        warnings.push(format!(
            "Result sheet `{sheet_title}`: deleted {} from default compared columns; update column selection to recalculate",
            deleted.join(", ")
        ));
    } else if mapped != default_cols {
        spec.selected_data_sets = mapped;
    }
}

fn remap_survival_delete(s: &mut SurvivalAnalysisSpec, ctx: &DeleteRemapCtx<'_>, warnings: &mut Vec<String>) {
    let DeleteRemapCtx { plan, source_meta, sheet_title, .. } = *ctx;
    match s {
        SurvivalAnalysisSpec::KaplanMeier {
            multiplicity,
            mv_time_column,
            mv_status_column,
            mv_group_column,
            mv_status_columns,
            mv_group_columns,
            reference_group,
            ..
        } => {
            let uses_cohort_columns = mv_group_column.is_none()
                && mv_group_columns.is_empty()
                && mv_time_column.is_none()
                && mv_status_column.is_none()
                && mv_status_columns.is_empty();
            remap_opt_col_poison(plan, source_meta, mv_time_column, "KaplanMeier mv_time_column", sheet_title, warnings);
            remap_opt_col_poison(plan, source_meta, mv_status_column, "KaplanMeier mv_status_column", sheet_title, warnings);
            remap_opt_col_poison(plan, source_meta, mv_group_column, "KaplanMeier mv_group_column", sheet_title, warnings);
            *mv_status_columns = map_col_list_poison(plan, source_meta, mv_status_columns, "KaplanMeier mv_status_columns", sheet_title, warnings);
            *mv_group_columns = map_col_list_poison(plan, source_meta, mv_group_columns, "KaplanMeier mv_group_columns", sheet_title, warnings);
            if uses_cohort_columns {
                remap_multiplicity_delete_poison(multiplicity, plan, source_meta, "KaplanMeier multiplicity", sheet_title, warnings);
                if let Some(curvebook_doc::StableGroupRef::Column { index }) = reference_group {
                    remap_req_col_poison(plan, source_meta, index, "KaplanMeier reference_group", sheet_title, warnings);
                }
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
            remap_req_col_poison(plan, source_meta, time_column, "Cox time_column", sheet_title, warnings);
            remap_req_col_poison(plan, source_meta, status_column, "Cox status_column", sheet_title, warnings);
            *predictor_columns = map_col_list_poison(plan, source_meta, predictor_columns, "Cox predictor_columns", sheet_title, warnings);
            for (col, _) in reference_levels.iter_mut() {
                remap_req_col_poison(plan, source_meta, col, "Cox reference_levels", sheet_title, warnings);
            }
            if let Some(f) = formula.as_mut() {
                remap_model_formula_delete(f, plan, source_meta, "Cox formula", sheet_title, warnings);
            }
            if let Some(nf) = nested_comparison.as_mut() {
                remap_model_formula_delete(nf, plan, source_meta, "Cox nested_comparison", sheet_title, warnings);
            }
            for profile in covariate_profiles.iter_mut() {
                for (col, _) in &mut profile.numeric_values {
                    remap_req_col_poison(plan, source_meta, col, "Cox covariate_profiles numeric", sheet_title, warnings);
                }
                for (col, _) in &mut profile.categorical_values {
                    remap_req_col_poison(plan, source_meta, col, "Cox covariate_profiles categorical", sheet_title, warnings);
                }
            }
        }
    }
}

fn remap_glm_delete(s: &mut curvebook_doc::GlmSpec, ctx: &DeleteRemapCtx<'_>, warnings: &mut Vec<String>) {
    let DeleteRemapCtx { plan, source_meta, sheet_title, .. } = *ctx;
    remap_req_col_poison(plan, source_meta, &mut s.response_column, "GLM response_column", sheet_title, warnings);
    s.predictor_columns = map_col_list_poison(plan, source_meta, &s.predictor_columns, "GLM predictor_columns", sheet_title, warnings);
    for (col, _) in &mut s.reference_levels {
        remap_req_col_poison(plan, source_meta, col, "GLM reference_levels", sheet_title, warnings);
    }
    if let GlmWeightSpec::Column(col) = &mut s.weights {
        remap_req_col_poison(plan, source_meta, col, "GLM weights column", sheet_title, warnings);
    }
    if let Some(f) = s.formula.as_mut() {
        remap_model_formula_delete(f, plan, source_meta, "GLM formula", sheet_title, warnings);
    }
    if let Some(nf) = s.nested_comparison.as_mut() {
        remap_model_formula_delete(nf, plan, source_meta, "GLM nested_comparison", sheet_title, warnings);
    }
}

fn remap_nonlinear_delete(nl: &mut curvebook_doc::NonlinearFitSpec, ctx: &DeleteRemapCtx<'_>, warnings: &mut Vec<String>) {
    let DeleteRemapCtx { plan, source_meta, sheet_title, .. } = *ctx;
    nl.mv_group_columns = map_col_list_poison(plan, source_meta, &nl.mv_group_columns, "NonlinearRegression mv_group_columns", sheet_title, warnings);
    nl.mv_x_columns = map_col_list_poison(plan, source_meta, &nl.mv_x_columns, "NonlinearRegression mv_x_columns", sheet_title, warnings);
    remap_opt_col_poison(plan, source_meta, &mut nl.mv_y_column, "NonlinearRegression mv_y_column", sheet_title, warnings);
    nl.mv_y_columns = map_col_list_poison(plan, source_meta, &nl.mv_y_columns, "NonlinearRegression mv_y_columns", sheet_title, warnings);
    if plan.target_table_kind == TableKind::MultipleVariables
        && (!nl.mv_group_columns.is_empty() || !nl.mv_y_columns.is_empty() || nl.mv_y_column.is_some())
    {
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
                warnings
                    .push(format!("Result sheet `{sheet_title}`: dropped PerDatasetConstant constraint on deleted column(s) for `{}`", rule.name));
            }
        }
    }
    if let Some(contrasts) = &mut nl.parameter_contrasts
        && let CurveContrastFamily::VsControl { control_dataset_index } = &mut contrasts.family
    {
        remap_req_col_poison(plan, source_meta, control_dataset_index, "NonlinearRegression control_dataset_index", sheet_title, warnings);
    }
}

fn remap_bland_altman_delete(s: &mut curvebook_doc::BlandAltmanSpec, ctx: &DeleteRemapCtx<'_>, warnings: &mut Vec<String>) {
    let DeleteRemapCtx { plan, source_meta, sheet_title, .. } = *ctx;
    if plan.target_table_kind == TableKind::Xy && s.xy_compare_x_vs_y.unwrap_or(plan.cols.len() == 1) {
        s.xy_compare_x_vs_y = Some(true);
        let old = s.effective_xy_y_column();
        match map_col_opt(plan, old) {
            Some(nc) => {
                s.xy_y_column = if nc == 0 && s.xy_y_column.is_none() { None } else { Some(nc) };
            }
            None => {
                s.xy_y_column = Some(POISON_COL_SENTINEL);
                warnings.push(format!("Result sheet `{sheet_title}`: BlandAltman xy_y_column ({}) was deleted", source_meta.column_label(old)));
            }
        }
    } else {
        if plan.target_table_kind == TableKind::Xy && s.xy_compare_x_vs_y.is_none() && plan.cols.len() > 1 {
            s.xy_compare_x_vs_y = Some(false);
        }
        remap_req_col_poison(plan, source_meta, &mut s.column_a, "BlandAltman column_a", sheet_title, warnings);
        remap_req_col_poison(plan, source_meta, &mut s.column_b, "BlandAltman column_b", sheet_title, warnings);
    }
}

fn remap_ancova_delete(
    s: &mut curvebook_doc::AncovaSpec,
    selected_was_empty: bool,
    old_selected: &[usize],
    new_selected: &[usize],
    ctx: &DeleteRemapCtx<'_>,
    warnings: &mut Vec<String>,
) {
    let DeleteRemapCtx { plan, source_meta, sheet_title, .. } = *ctx;
    if plan.target_table_kind == TableKind::MultipleVariables {
        remap_req_col_poison(plan, source_meta, &mut s.response_column, "Ancova response_column", sheet_title, warnings);
        remap_req_col_poison(plan, source_meta, &mut s.group_column, "Ancova group_column", sheet_title, warnings);
        s.covariate_columns = map_col_list_poison(plan, source_meta, &s.covariate_columns, "Ancova covariate_columns", sheet_title, warnings);
    }
    if plan.target_table_kind == TableKind::Xy {
        if selected_was_empty {
            remap_multiplicity_delete_poison(&mut s.multiplicity, plan, source_meta, "Ancova multiplicity", sheet_title, warnings);
        } else {
            let (sub_plan, mut sub_meta) = build_selected_position_subplan(old_selected, new_selected, plan);
            sub_meta.column_titles = old_selected.iter().map(|&c| source_meta.column_titles.get(c).cloned().unwrap_or_default()).collect();
            remap_multiplicity_delete_poison(&mut s.multiplicity, &sub_plan, &sub_meta, "Ancova multiplicity", sheet_title, warnings);
        }
    }
}

/// Remap one [`AnalysisSpec`] after deleting columns described by `plan` on `target_sheet_id`.
///
/// Shifts surviving indices downward, poisons direct references to deleted columns so dependent
/// analyses fail cleanly instead of silently rebinding, and records warnings naming deleted
/// columns across every [`AnalysisKind`] variant (`F4`, `F5`, `Pitfall #18`).
pub(super) fn remap_analysis_spec_for_delete_columns(
    spec: &mut AnalysisSpec,
    target_sheet_id: &SheetId,
    plan: &ConversionColPlan,
    source_meta: &SourceRemapMeta,
    warnings: &mut Vec<String>,
) {
    let sheet_title = spec.effective_title().to_owned();
    let ctx = DeleteRemapCtx { target_sheet_id, plan, source_meta, sheet_title: &sheet_title };
    let is_source_sheet = spec.source_sheet_id.as_ref() == Some(target_sheet_id);
    remap_hooks_delete(&mut spec.kind, &ctx, is_source_sheet, warnings);
    if !is_source_sheet {
        return;
    }

    let selected_was_empty = spec.selected_data_sets.is_empty();
    let old_selected = spec.selected_data_sets.clone();
    let skip_selected_remap = plan.target_table_kind == TableKind::MultipleVariables
        && matches!(&spec.kind, AnalysisKind::NonlinearRegression(nl) if curvebook_doc::nl_selected_data_sets_are_curves(nl));
    let mv_xy_selected = source_meta.is_xy && matches!(&spec.kind, AnalysisKind::Multivariate(_));

    if selected_was_empty {
        if !skip_selected_remap {
            handle_unselected_wide_delete(spec, plan, source_meta, &sheet_title, warnings);
        }
    } else if mv_xy_selected {
        spec.selected_data_sets =
            remap_x_then_y_col_list_delete(&spec.selected_data_sets, plan, source_meta, "selected_data_sets", &sheet_title, warnings);
    } else if !skip_selected_remap {
        // Wide `MultipleRowTTests` splits `selected_data_sets` at `mid = len / 2` across Group A /
        // Group B (`F40`), and explicit `OneWayAnova` `selected_data_sets` must poison instead of
        // silently shrinking when a selected group column is deleted (`F4b`).
        let wide_split_poison =
            !matches!(plan.target_table_kind, TableKind::Grouped | TableKind::Xy) && matches!(spec.kind, AnalysisKind::MultipleRowTTests(_));
        if wide_split_poison || matches!(spec.kind, AnalysisKind::OneWayAnova(_)) {
            spec.selected_data_sets = map_col_list_poison(plan, source_meta, &spec.selected_data_sets, "selected_data_sets", &sheet_title, warnings);
        } else {
            spec.selected_data_sets = filter_map_cols(plan, source_meta, &spec.selected_data_sets, "selected_data_sets", &sheet_title, warnings);
            if spec.selected_data_sets.is_empty() {
                spec.selected_data_sets = vec![POISON_COL_SENTINEL];
                warnings.push(format!(
                    "Result sheet `{sheet_title}`: all explicitly selected columns were deleted; update column selection to recalculate"
                ));
            }
        }
    }

    for numbering in &mut spec.level_numbering {
        numbering.columns = filter_map_cols(plan, source_meta, &numbering.columns, "level_numbering", &sheet_title, warnings);
    }
    spec.level_numbering.retain(|n| !n.columns.is_empty());

    match &mut spec.kind {
        AnalysisKind::Transform(tx) => {
            remap_transform_spec_delete(tx, &mut spec.selected_data_sets, target_sheet_id, plan, source_meta, &sheet_title, warnings);
        }
        AnalysisKind::OneWayAnova(s) => {
            remap_multiplicity_delete_poison(&mut s.multiplicity, plan, source_meta, "OneWayAnova multiplicity", &sheet_title, warnings);
            if let Some(curvebook_doc::StableGroupRef::Column { index }) = &mut s.reference_group {
                remap_req_col_poison(plan, source_meta, index, "OneWayAnova reference_group", &sheet_title, warnings);
            }
        }
        AnalysisKind::Ancova(s) => remap_ancova_delete(s, selected_was_empty, &old_selected, &spec.selected_data_sets, &ctx, warnings),
        AnalysisKind::MultipleRowTTests(s) => {
            remap_multiplicity_delete_poison(&mut s.multiplicity, plan, source_meta, "MultipleRowTTests multiplicity", &sheet_title, warnings);
        }
        AnalysisKind::NestedComparison(s) => {
            remap_multiplicity_delete_poison(&mut s.multiplicity, plan, source_meta, "NestedComparison multiplicity", &sheet_title, warnings);
        }
        AnalysisKind::TwoGroupComparison(s) => {
            remap_opt_col_poison(plan, source_meta, &mut s.mv_group_column, "TwoGroupComparison mv_group_column", &sheet_title, warnings);
            remap_opt_col_poison(plan, source_meta, &mut s.mv_response_column, "TwoGroupComparison mv_response_column", &sheet_title, warnings);
            remap_opt_col_poison(plan, source_meta, &mut s.subject_variable, "TwoGroupComparison subject_variable", &sheet_title, warnings);
        }
        AnalysisKind::BlandAltman(s) => remap_bland_altman_delete(s, &ctx, warnings),
        AnalysisKind::PassingBablok(s) => {
            remap_x_then_y_col_delete(&mut s.x_column, plan, source_meta, "PassingBablok x_column", &sheet_title, warnings);
            remap_x_then_y_col_delete(&mut s.y_column, plan, source_meta, "PassingBablok y_column", &sheet_title, warnings);
        }
        AnalysisKind::PValueStack(s) => {
            remap_opt_col_poison(plan, source_meta, &mut s.column, "PValueStack column", &sheet_title, warnings);
        }
        AnalysisKind::FactorialAnova(s) => remap_factorial_anova_delete(s, plan, source_meta, &sheet_title, warnings),
        AnalysisKind::Survival(s) => remap_survival_delete(s, &ctx, warnings),
        AnalysisKind::GeneralizedLinearModel(s) => remap_glm_delete(s, &ctx, warnings),
        AnalysisKind::Multivariate(s) => match s {
            MultivariateSpec::Pca { pcr_outcome_column, .. } => {
                remap_x_then_y_opt_col_delete(pcr_outcome_column, plan, source_meta, "PCA pcr_outcome_column", &sheet_title, warnings);
            }
            MultivariateSpec::MultipleImputation { response_column, predictor_columns, .. } => {
                remap_x_then_y_opt_col_delete(response_column, plan, source_meta, "MultipleImputation response_column", &sheet_title, warnings);
                *predictor_columns = remap_x_then_y_col_list_delete(
                    predictor_columns,
                    plan,
                    source_meta,
                    "MultipleImputation predictor_columns",
                    &sheet_title,
                    warnings,
                );
            }
            MultivariateSpec::CorrelationMatrix { .. } | MultivariateSpec::Clustering { .. } => {}
        },
        AnalysisKind::Manova(s) => {
            remap_opt_col_poison(plan, source_meta, &mut s.group_column, "MANOVA group_column", &sheet_title, warnings);
            s.response_columns = map_col_list_poison(plan, source_meta, &s.response_columns, "MANOVA response_columns", &sheet_title, warnings);
        }
        AnalysisKind::CompetingRisks(s) => {
            remap_opt_col_poison(plan, source_meta, &mut s.time_column, "CompetingRisks time_column", &sheet_title, warnings);
            remap_opt_col_poison(plan, source_meta, &mut s.status_column, "CompetingRisks status_column", &sheet_title, warnings);
            remap_opt_col_poison(plan, source_meta, &mut s.group_column, "CompetingRisks group_column", &sheet_title, warnings);
        }
        AnalysisKind::CochranMantelHaenszel(s) => {
            remap_opt_col_poison(plan, source_meta, &mut s.exposure_column, "CMH exposure_column", &sheet_title, warnings);
            remap_opt_col_poison(plan, source_meta, &mut s.outcome_column, "CMH outcome_column", &sheet_title, warnings);
            remap_opt_col_poison(plan, source_meta, &mut s.stratum_column, "CMH stratum_column", &sheet_title, warnings);
            remap_opt_col_poison(plan, source_meta, &mut s.count_column, "CMH count_column", &sheet_title, warnings);
        }
        AnalysisKind::NonlinearRegression(nl) => remap_nonlinear_delete(nl, &ctx, warnings),
        AnalysisKind::Contingency(s) => {
            let nnt_active = s.nnt_outcome_column.is_some() || s.nnt_outcome_is_adverse.is_some() || s.nnt_treatment_row.is_some();
            if selected_was_empty {
                if s.nnt_outcome_column.is_some() {
                    remap_opt_col_poison(plan, source_meta, &mut s.nnt_outcome_column, "Contingency nnt_outcome_column", &sheet_title, warnings);
                } else if nnt_active && !plan.cols.is_empty() {
                    match map_col_opt(plan, 0) {
                        Some(nc) if nc != 0 => s.nnt_outcome_column = Some(nc),
                        Some(_) => {}
                        None => {
                            s.nnt_outcome_column = Some(POISON_COL_SENTINEL);
                            warnings.push(format!(
                                "Result sheet `{sheet_title}`: Contingency nnt_outcome_column {} was deleted; update NNT settings to recalculate",
                                source_meta.column_label(0)
                            ));
                        }
                    }
                }
            } else if nnt_active && let Some(&old_col) = old_selected.get(s.nnt_outcome_column.unwrap_or(0)) {
                match map_col_opt(plan, old_col).and_then(|nc| spec.selected_data_sets.iter().position(|&c| c == nc)) {
                    Some(new_idx) => {
                        if s.nnt_outcome_column.is_some() || new_idx != 0 {
                            s.nnt_outcome_column = Some(new_idx);
                        }
                    }
                    None => {
                        s.nnt_outcome_column = Some(POISON_COL_SENTINEL);
                        warnings.push(format!(
                            "Result sheet `{sheet_title}`: Contingency nnt_outcome_column {} was deleted; update NNT settings to recalculate",
                            source_meta.column_label(old_col)
                        ));
                    }
                }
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
