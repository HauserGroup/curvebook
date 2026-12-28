//! Analysis specification column and hook remapping for table conversions and column insertions.

use curvebook_doc::{
    AnalysisKind, AnalysisSpec, BaselineKind, CurveContrastFamily, DataSheet, FormulaTerm, GlmWeightSpec, HookSource, ModelFormulaSpec,
    MultiplicityMethod, MultiplicitySpec, MultivariateSpec, NormalizeAnchor, ParameterScope, SheetId, SimulationMode, SurvivalAnalysisSpec,
    TableArchetype, TableKind, TransformAnalysisSpec, VariableRole,
};

use super::col_plan::{ColMapTarget, ConversionColPlan};
use super::remap_rows::resolve_factorial_multiplicity_target_factor;

/// Optional source-table metadata used when remapping analyses that resolve factor/default indices
/// against the pre-edit table shape (`CB-1641`, `CB-1644`).
#[derive(Debug, Clone, Default)]
pub(crate) struct SourceRemapMeta {
    pub(crate) row_count: Option<usize>,
    pub(crate) mv_numeric_cols: Vec<usize>,
    pub(crate) is_xy: bool,
}

impl SourceRemapMeta {
    pub(crate) fn from_data_sheet(ds: &DataSheet) -> Self {
        let mv_numeric_cols = match &ds.archetype {
            TableArchetype::MultipleVariables(mv) => mv
                .variables
                .iter()
                .enumerate()
                .filter_map(|(i, v)| (!matches!(v.role, VariableRole::Categorical | VariableRole::Label)).then_some(i))
                .collect(),
            _ => Vec::new(),
        };
        Self { row_count: Some(ds.archetype.row_count()), mv_numeric_cols, is_xy: ds.kind() == TableKind::Xy }
    }
}

fn hook_references_sheet(hook: &HookSource, target_sheet_id: &SheetId) -> bool {
    matches!(hook, HookSource::ColumnTitleValue { data_sheet_id, .. } if data_sheet_id == target_sheet_id)
}

pub(super) fn analysis_references_sheet(spec: &AnalysisSpec, target_sheet_id: &SheetId) -> bool {
    if spec.source_sheet_id.as_ref() == Some(target_sheet_id) {
        return true;
    }
    match &spec.kind {
        AnalysisKind::Transform(TransformAnalysisSpec::Normalize { zero_anchor, hundred_anchor, .. }) => {
            matches!(zero_anchor, NormalizeAnchor::Hooked(h) if hook_references_sheet(h, target_sheet_id))
                || matches!(hundred_anchor, NormalizeAnchor::Hooked(h) if hook_references_sheet(h, target_sheet_id))
        }
        AnalysisKind::Transform(TransformAnalysisSpec::Simulate { simulation_mode: Some(SimulationMode::Column(col_sim)), .. }) => {
            col_sim.hooked_means.iter().flatten().any(|h| hook_references_sheet(h, target_sheet_id))
        }
        AnalysisKind::NonlinearRegression(nl) => {
            nl.parameter_rules.iter().any(|r| matches!(&r.scope, ParameterScope::HookedConstant(h) if hook_references_sheet(h, target_sheet_id)))
                || nl
                    .plot_distribution
                    .as_ref()
                    .is_some_and(|d| d.parameter_hooks.iter().flatten().any(|h| hook_references_sheet(h, target_sheet_id)))
        }
        _ => false,
    }
}

pub(crate) fn remap_analysis_spec_for_conversion(
    spec: &mut AnalysisSpec,
    target_sheet_id: &SheetId,
    plan: &ConversionColPlan,
    source_meta: &SourceRemapMeta,
    warnings: &mut Vec<String>,
) -> Result<(), String> {
    let mut err: Option<String> = None;
    remap_analysis_kind_column_hooks(&mut spec.kind, target_sheet_id, plan, warnings, &mut err);
    if spec.source_sheet_id.as_ref() != Some(target_sheet_id) {
        return match err {
            Some(reason) => Err(reason),
            None => Ok(()),
        };
    }
    if !spec.kind.is_compatible_with(plan.target_table_kind) {
        return Err(format!(
            "analysis `{}` is incompatible with converted {:?} table `{target_sheet_id}`",
            spec.effective_title(),
            plan.target_table_kind
        ));
    }
    let selected_is_empty = spec.selected_data_sets.is_empty();
    let skip_selected_remap = plan.target_table_kind == TableKind::MultipleVariables
        && matches!(&spec.kind, AnalysisKind::NonlinearRegression(nl) if curvebook_doc::nl_selected_data_sets_are_curves(nl));
    let materialized_first_columns = !skip_selected_remap && materialize_shifted_first_columns(spec, plan, source_meta);
    if !skip_selected_remap && !materialized_first_columns {
        match plan.map_selected_data_sets(&spec.selected_data_sets) {
            Ok((new_sel, sel_note)) => {
                spec.selected_data_sets = new_sel;
                if let Some(note) = sel_note {
                    warnings.push(format!("Result sheet `{}`: {note}", spec.effective_title()));
                }
            }
            Err(reason) => {
                spec.selected_data_sets = vec![plan.oob_index()];
                if err.is_none() {
                    err = Some(reason);
                }
            }
        }
    }
    remap_analysis_kind_columns(&mut spec.kind, plan, source_meta, selected_is_empty, &mut err);
    for column in spec.level_numbering.iter_mut().flat_map(|n| &mut n.columns) {
        plan.map_one_or_oob(column, "level numbering column", &mut err);
    }
    if let Some(reason) = err {
        spec.selected_data_sets = vec![plan.oob_index()];
        return Err(reason);
    }
    Ok(())
}

pub(super) const fn two_group_method_is_one_sample(method: curvebook_doc::TwoGroupMethod) -> bool {
    use curvebook_doc::TwoGroupMethod;
    match method {
        TwoGroupMethod::OneSampleT { .. } | TwoGroupMethod::OneSampleWilcoxon { .. } | TwoGroupMethod::OneSampleRatioT { .. } => true,
        TwoGroupMethod::UnpairedT
        | TwoGroupMethod::WelchT
        | TwoGroupMethod::PairedT
        | TwoGroupMethod::RatioPairedT
        | TwoGroupMethod::LognormalUnpairedT
        | TwoGroupMethod::LognormalWelchT
        | TwoGroupMethod::MannWhitneyU
        | TwoGroupMethod::BrunnerMunzel
        | TwoGroupMethod::WilcoxonSignedRank
        | TwoGroupMethod::KolmogorovSmirnov
        | TwoGroupMethod::PairedSignTest
        | TwoGroupMethod::ShiftFunction
        | TwoGroupMethod::YuenT
        | TwoGroupMethod::PairedYuenT => false,
    }
}

/// When a wide `TwoGroupComparison`, ROC curve or set of row t tests has an empty `selected_data_sets`
/// (which implicitly selects the first columns, or splits all columns into two halves) and a column edit shifts those columns, materialize the mapped
/// column indices so the analysis keeps comparing the original groups (`CB-1644`).
fn materialize_shifted_first_columns(spec: &mut AnalysisSpec, plan: &ConversionColPlan, source_meta: &SourceRemapMeta) -> bool {
    if !spec.selected_data_sets.is_empty() || plan.x_injected_at_col0 {
        return false;
    }
    let required = match &spec.kind {
        AnalysisKind::TwoGroupComparison(tg) if tg.mv_group_column.is_none() && tg.mv_response_column.is_none() => {
            if two_group_method_is_one_sample(tg.method) { 1 } else { 2 }
        }
        AnalysisKind::RocCurve(_) => 2,
        // Tables with replicates compare the first two data sets; other tables compare two halves of all columns.
        AnalysisKind::MultipleRowTTests(_) => match plan.target_table_kind {
            TableKind::Grouped | TableKind::Xy => 2,
            TableKind::MultipleVariables => source_meta.mv_numeric_cols.len(),
            _ => plan.cols.len(),
        },
        _ => return false,
    };
    let default_cols: Vec<usize> = match plan.target_table_kind {
        TableKind::Column | TableKind::Grouped | TableKind::Xy => {
            if plan.cols.len() < required {
                return false;
            }
            (0..required).collect()
        }
        TableKind::MultipleVariables => {
            if source_meta.mv_numeric_cols.len() < required {
                return false;
            }
            source_meta.mv_numeric_cols.iter().take(required).copied().collect()
        }
        _ => return false,
    };
    let Ok(mapped) = plan.map_col_list(&default_cols, "default columns") else {
        return false;
    };
    let append_changes_halves = matches!(spec.kind, AnalysisKind::MultipleRowTTests(_))
        && !matches!(plan.target_table_kind, TableKind::Grouped | TableKind::Xy)
        && plan.converted_col_count != plan.cols.len();
    if (mapped != default_cols || append_changes_halves) && mapped.len() == required {
        spec.selected_data_sets = mapped;
        return true;
    }
    false
}

fn remap_hook_col_title(
    hook: &mut HookSource,
    target_sheet_id: &SheetId,
    plan: &ConversionColPlan,
    warnings: &mut Vec<String>,
    err: &mut Option<String>,
) {
    if let HookSource::ColumnTitleValue { data_sheet_id, data_set_index } = hook
        && data_sheet_id == target_sheet_id
    {
        if matches!(plan.cols.get(*data_set_index), Some(ColMapTarget::Expanded(_))) {
            warnings.push(format!(
                "Column-title hook on `{target_sheet_id}` col {} targets split replicate columns; verify header numeric value",
                *data_set_index
            ));
        }
        plan.map_one_or_oob(data_set_index, "ColumnTitleValue hook", err);
    }
}

fn remap_analysis_kind_column_hooks(
    kind: &mut AnalysisKind,
    target_sheet_id: &SheetId,
    plan: &ConversionColPlan,
    warnings: &mut Vec<String>,
    err: &mut Option<String>,
) {
    match kind {
        AnalysisKind::Transform(TransformAnalysisSpec::Normalize { zero_anchor, hundred_anchor, .. }) => {
            if let NormalizeAnchor::Hooked(hook) = zero_anchor {
                remap_hook_col_title(hook, target_sheet_id, plan, warnings, err);
            }
            if let NormalizeAnchor::Hooked(hook) = hundred_anchor {
                remap_hook_col_title(hook, target_sheet_id, plan, warnings, err);
            }
        }
        AnalysisKind::Transform(TransformAnalysisSpec::Simulate { simulation_mode: Some(SimulationMode::Column(col_sim)), .. }) => {
            for hook in col_sim.hooked_means.iter_mut().flatten() {
                remap_hook_col_title(hook, target_sheet_id, plan, warnings, err);
            }
        }
        AnalysisKind::NonlinearRegression(nl) => {
            for rule in &mut nl.parameter_rules {
                if let ParameterScope::HookedConstant(hook) = &mut rule.scope {
                    remap_hook_col_title(hook, target_sheet_id, plan, warnings, err);
                }
            }
            if let Some(dist) = &mut nl.plot_distribution {
                for hook in dist.parameter_hooks.iter_mut().flatten() {
                    remap_hook_col_title(hook, target_sheet_id, plan, warnings, err);
                }
            }
        }
        _ => {}
    }
}

fn remap_model_formula_columns(formula: &mut ModelFormulaSpec, label: &str, plan: &ConversionColPlan, err: &mut Option<String>) {
    for term in &mut formula.terms {
        match term {
            FormulaTerm::Main(c) | FormulaTerm::Sqrt(c) | FormulaTerm::Ln(c) | FormulaTerm::Log10(c) => {
                plan.map_one_or_oob(c, label, err);
            }
            FormulaTerm::Interaction2(a, b) => {
                plan.map_one_or_oob(a, label, err);
                plan.map_one_or_oob(b, label, err);
            }
            FormulaTerm::Interaction3(a, b, c) => {
                plan.map_one_or_oob(a, label, err);
                plan.map_one_or_oob(b, label, err);
                plan.map_one_or_oob(c, label, err);
            }
            FormulaTerm::Power { column, .. } => {
                plan.map_one_or_oob(column, label, err);
            }
        }
    }
}

fn remap_multiplicity_columns(mult: &mut MultiplicitySpec, label: &str, plan: &ConversionColPlan, err: &mut Option<String>) {
    if let MultiplicityMethod::Dunnett { control_column } = &mut mult.method {
        plan.map_one_or_oob(control_column, label, err);
    }
    plan.map_opt_or_oob(&mut mult.control_column, label, err);
    if let Some(pairs) = &mut mult.selected_pairs {
        for (a, b) in pairs.iter_mut() {
            plan.map_one_or_oob(a, label, err);
            plan.map_one_or_oob(b, label, err);
        }
    }
}

fn remap_transform_kind_columns(spec: &mut TransformAnalysisSpec, plan: &ConversionColPlan, err: &mut Option<String>) {
    match spec {
        TransformAnalysisSpec::Normalize { zero_anchor, hundred_anchor, .. } => {
            if let NormalizeAnchor::ControlColumnMean { column } = zero_anchor {
                plan.map_one_or_oob(column, "Normalize zero_anchor control column", err);
            }
            if let NormalizeAnchor::ControlColumnMean { column } = hundred_anchor {
                plan.map_one_or_oob(column, "Normalize hundred_anchor control column", err);
            }
        }
        TransformAnalysisSpec::RemoveBaseline { baseline_columns, baseline_kind, .. } => {
            if let Some(kind) = baseline_kind.as_mut() {
                match kind {
                    BaselineKind::ColumnsRowWise(cols) => {
                        *cols = plan.map_col_list_or_oob(cols, "RemoveBaseline baseline_kind ColumnsRowWise", err);
                    }
                    BaselineKind::ColumnsMean(cols) => {
                        *cols = plan.map_col_list_or_oob(cols, "RemoveBaseline baseline_kind ColumnsMean", err);
                    }
                    BaselineKind::PairedEveryOtherColumn => {
                        let preserves_pairing = plan.preserves_cell_shape
                            && plan.cols.iter().enumerate().all(|(i, target)| matches!(target, ColMapTarget::Exact(new_c) if *new_c == i));
                        if !preserves_pairing && err.is_none() {
                            *err =
                                Some(String::from("RemoveBaseline PairedEveryOtherColumn positional pairing cannot be preserved after conversion"));
                        }
                    }
                    BaselineKind::Constant(_)
                    | BaselineKind::RowRangeMean { .. }
                    | BaselineKind::FirstAndLastLinear { .. }
                    | BaselineKind::OlsLinearWithX { .. } => {}
                }
                let mut scratch_err = None;
                *baseline_columns = plan.map_col_list_or_oob(baseline_columns, "RemoveBaseline baseline_columns", &mut scratch_err);
            } else {
                *baseline_columns = plan.map_col_list_or_oob(baseline_columns, "RemoveBaseline baseline_columns", err);
            }
        }
        TransformAnalysisSpec::RandomSample { stratify_column, .. } => {
            plan.map_opt_or_oob(stratify_column, "RandomSample stratify_column", err);
        }
        TransformAnalysisSpec::SelectAndTransform { subject_column, row_title_column, contingency_count_column, roles, .. } => {
            plan.map_opt_or_oob(subject_column, "SelectAndTransform subject_column", err);
            plan.map_opt_or_oob(row_title_column, "SelectAndTransform row_title_column", err);
            plan.map_opt_or_oob(contingency_count_column, "SelectAndTransform contingency_count_column", err);
            if let Some(bindings) = roles.as_mut() {
                for (role_name, col_ref) in bindings.iter_refs_mut() {
                    if let curvebook_doc::ExtractColumnRef::Index(idx) = col_ref {
                        let mut opt = Some(*idx);
                        plan.map_opt_or_oob(&mut opt, &format!("SelectAndTransform roles.{role_name}"), err);
                        if let Some(mapped) = opt {
                            *idx = mapped;
                        }
                    }
                }
            }
        }
        TransformAnalysisSpec::Math { .. }
        | TransformAnalysisSpec::Transpose { .. }
        | TransformAnalysisSpec::PruneRows { .. }
        | TransformAnalysisSpec::Simulate { .. } => {}
    }
}

fn remap_survival_kind_columns(spec: &mut SurvivalAnalysisSpec, plan: &ConversionColPlan, err: &mut Option<String>) {
    match spec {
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
            plan.map_opt_or_oob(mv_time_column, "KaplanMeier mv_time_column", err);
            plan.map_opt_or_oob(mv_status_column, "KaplanMeier mv_status_column", err);
            plan.map_opt_or_oob(mv_group_column, "KaplanMeier mv_group_column", err);
            *mv_status_columns = plan.map_col_list_or_oob(mv_status_columns, "KaplanMeier mv_status_columns", err);
            *mv_group_columns = plan.map_col_list_or_oob(mv_group_columns, "KaplanMeier mv_group_columns", err);
            if uses_cohort_columns {
                remap_multiplicity_columns(multiplicity, "KaplanMeier multiplicity columns", plan, err);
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
            plan.map_one_or_oob(time_column, "Cox time_column", err);
            plan.map_one_or_oob(status_column, "Cox status_column", err);
            *predictor_columns = plan.map_col_list_or_oob(predictor_columns, "Cox predictor_columns", err);
            for (ref_col, _) in reference_levels.iter_mut() {
                plan.map_one_or_oob(ref_col, "Cox reference_levels column", err);
            }
            if let Some(f) = formula.as_mut() {
                remap_model_formula_columns(f, "Cox formula column", plan, err);
            }
            if let Some(nf) = nested_comparison.as_mut() {
                remap_model_formula_columns(nf, "Cox nested_comparison column", plan, err);
            }
            for profile in covariate_profiles.iter_mut() {
                for (col, _) in &mut profile.numeric_values {
                    plan.map_one_or_oob(col, "Cox covariate_profiles numeric column", err);
                }
                for (col, _) in &mut profile.categorical_values {
                    plan.map_one_or_oob(col, "Cox covariate_profiles categorical column", err);
                }
            }
        }
    }
}

fn remap_multivariate_kind_columns(spec: &mut MultivariateSpec, plan: &ConversionColPlan, err: &mut Option<String>) {
    match spec {
        MultivariateSpec::Pca { pcr_outcome_column, .. } => {
            plan.map_opt_or_oob(pcr_outcome_column, "Pca pcr_outcome_column", err);
        }
        MultivariateSpec::MultipleImputation { response_column, predictor_columns, .. } => {
            plan.map_opt_or_oob(response_column, "MultipleImputation response_column", err);
            *predictor_columns = plan.map_col_list_or_oob(predictor_columns, "MultipleImputation predictor_columns", err);
        }
        MultivariateSpec::CorrelationMatrix { .. } | MultivariateSpec::Clustering { .. } => {}
    }
}

/// Renumber a column that counts the X column of an XY table as 0 and data set `i` as `i + 1`.
/// Other tables have no such X column, so there the number is the data set itself.
fn map_x_then_y_column(column: &mut usize, plan: &ConversionColPlan, source_meta: &SourceRemapMeta, role_desc: &str, err: &mut Option<String>) {
    let to_xy = plan.target_table_kind == TableKind::Xy;
    let data_set = if source_meta.is_xy { column.checked_sub(1) } else { Some(*column) };
    match data_set {
        // X stays X, or becomes the first column of a table without X.
        None if to_xy || plan.x_injected_at_col0 => {}
        Some(i) if to_xy && matches!(plan.cols.get(i), Some(ColMapTarget::MovedToX)) => *column = 0,
        Some(mut i) => {
            plan.map_one_or_oob(&mut i, role_desc, err);
            *column = i.saturating_add(usize::from(to_xy));
        }
        None => {
            *column = plan.oob_index();
            err.get_or_insert_with(|| format!("{role_desc} (X) cannot be mapped after conversion"));
        }
    }
}

fn remap_analysis_kind_columns(
    kind: &mut AnalysisKind,
    plan: &ConversionColPlan,
    source_meta: &SourceRemapMeta,
    selected_is_empty: bool,
    err: &mut Option<String>,
) {
    match kind {
        AnalysisKind::Transform(spec) => remap_transform_kind_columns(spec, plan, err),
        AnalysisKind::OneWayAnova(spec) => remap_multiplicity_columns(&mut spec.multiplicity, "OneWayAnova multiplicity columns", plan, err),
        AnalysisKind::Ancova(spec) => {
            plan.map_one_or_oob(&mut spec.response_column, "Ancova response_column", err);
            plan.map_one_or_oob(&mut spec.group_column, "Ancova group_column", err);
            spec.covariate_columns = plan.map_col_list_or_oob(&spec.covariate_columns, "Ancova covariate_columns", err);
            // On an XY table the groups are the analysed data sets; without a selection their numbers are
            // table columns. On a Multiple Variables table they are levels of `group_column`.
            if plan.target_table_kind == TableKind::Xy && selected_is_empty {
                remap_multiplicity_columns(&mut spec.multiplicity, "Ancova multiplicity columns", plan, err);
            }
        }
        AnalysisKind::MultipleRowTTests(spec) => {
            remap_multiplicity_columns(&mut spec.multiplicity, "MultipleRowTTests multiplicity columns", plan, err);
        }
        AnalysisKind::NestedComparison(spec) => {
            remap_multiplicity_columns(&mut spec.multiplicity, "NestedComparison multiplicity columns", plan, err);
        }
        AnalysisKind::TwoGroupComparison(spec) => {
            plan.map_opt_or_oob(&mut spec.mv_group_column, "mv_group_column", err);
            plan.map_opt_or_oob(&mut spec.mv_response_column, "mv_response_column", err);
        }
        // X against the first Y column has the fixed numbers 0 and 1, which hold while that column stays first.
        AnalysisKind::BlandAltman(spec)
            if spec.xy_compare_x_vs_y == Some(true)
                && plan.target_table_kind == TableKind::Xy
                && matches!(plan.cols.first(), Some(ColMapTarget::Exact(0))) => {}
        AnalysisKind::BlandAltman(spec) => {
            plan.map_one_or_oob(&mut spec.column_a, "BlandAltman column_a", err);
            plan.map_one_or_oob(&mut spec.column_b, "BlandAltman column_b", err);
        }
        AnalysisKind::PassingBablok(spec) => {
            map_x_then_y_column(&mut spec.x_column, plan, source_meta, "PassingBablok x_column", err);
            map_x_then_y_column(&mut spec.y_column, plan, source_meta, "PassingBablok y_column", err);
        }
        AnalysisKind::PValueStack(spec) => plan.map_opt_or_oob(&mut spec.column, "PValueStack column", err),
        AnalysisKind::FactorialAnova(spec) => {
            let is_mv_factorial = !spec.multifactor_columns.is_empty() || spec.response_column.is_some();
            spec.multifactor_columns = plan.map_col_list_or_oob(&spec.multifactor_columns, "FactorialAnova multifactor_columns", err);
            plan.map_opt_or_oob(&mut spec.response_column, "FactorialAnova response_column", err);
            if is_mv_factorial {
                if let Some(f) = spec.formula.as_mut() {
                    remap_model_formula_columns(f, "FactorialAnova formula column", plan, err);
                }
            } else if !spec.three_way && plan.target_table_kind == TableKind::Grouped {
                let old_cols = plan.cols.len();
                let new_cols = plan.converted_col_count;
                let radices = [source_meta.row_count.unwrap_or(0), old_cols];
                let targets_col_factor = resolve_factorial_multiplicity_target_factor(&spec.multiplicity, spec.control_factor, &radices) == Some(1);
                if targets_col_factor {
                    remap_multiplicity_columns(&mut spec.multiplicity, "FactorialAnova multiplicity columns", plan, err);
                }
                if !spec.preselected_pairs.is_empty() && plan.preserves_cell_shape && old_cols > 0 {
                    let mut remapped_pairs = Vec::with_capacity(spec.preselected_pairs.len());
                    for &(a, b) in &spec.preselected_pairs {
                        let map_cell = |flat: usize| -> Result<usize, String> {
                            let row = flat / old_cols;
                            let col = flat % old_cols;
                            let new_col = plan.map_one(col, "FactorialAnova preselected_pairs")?;
                            row.checked_mul(new_cols)
                                .and_then(|base| base.checked_add(new_col))
                                .ok_or_else(|| String::from("FactorialAnova preselected_pairs index overflow"))
                        };
                        match (map_cell(a), map_cell(b)) {
                            (Ok(na), Ok(nb)) => remapped_pairs.push((na, nb)),
                            (Err(reason), _) | (_, Err(reason)) => {
                                if err.is_none() {
                                    *err = Some(reason);
                                }
                                remapped_pairs.push((plan.oob_index(), plan.oob_index()));
                            }
                        }
                    }
                    spec.preselected_pairs = remapped_pairs;
                }
            } else if !spec.three_way && spec.control_factor != Some(0) {
                remap_multiplicity_columns(&mut spec.multiplicity, "FactorialAnova multiplicity columns", plan, err);
            }
        }
        AnalysisKind::Survival(spec) => remap_survival_kind_columns(spec, plan, err),
        AnalysisKind::GeneralizedLinearModel(spec) => {
            plan.map_one_or_oob(&mut spec.response_column, "GLM response_column", err);
            spec.predictor_columns = plan.map_col_list_or_oob(&spec.predictor_columns, "GLM predictor_columns", err);
            for (ref_col, _) in &mut spec.reference_levels {
                plan.map_one_or_oob(ref_col, "GLM reference_levels column", err);
            }
            if let GlmWeightSpec::Column(col) = &mut spec.weights {
                plan.map_one_or_oob(col, "GLM weights column", err);
            }
            if let Some(f) = spec.formula.as_mut() {
                remap_model_formula_columns(f, "GLM formula column", plan, err);
            }
            if let Some(nf) = spec.nested_comparison.as_mut() {
                remap_model_formula_columns(nf, "GLM nested_comparison column", plan, err);
            }
        }
        AnalysisKind::Multivariate(spec) => remap_multivariate_kind_columns(spec, plan, err),
        AnalysisKind::Manova(spec) => {
            plan.map_opt_or_oob(&mut spec.group_column, "Manova group_column", err);
            spec.response_columns = plan.map_col_list_or_oob(&spec.response_columns, "Manova response_columns", err);
        }
        AnalysisKind::CompetingRisks(spec) => {
            plan.map_opt_or_oob(&mut spec.time_column, "CompetingRisks time_column", err);
            plan.map_opt_or_oob(&mut spec.status_column, "CompetingRisks status_column", err);
            plan.map_opt_or_oob(&mut spec.group_column, "CompetingRisks group_column", err);
        }
        AnalysisKind::CochranMantelHaenszel(spec) => {
            plan.map_opt_or_oob(&mut spec.exposure_column, "CMH exposure_column", err);
            plan.map_opt_or_oob(&mut spec.outcome_column, "CMH outcome_column", err);
            plan.map_opt_or_oob(&mut spec.stratum_column, "CMH stratum_column", err);
            plan.map_opt_or_oob(&mut spec.count_column, "CMH count_column", err);
        }
        AnalysisKind::NonlinearRegression(nl) => {
            nl.mv_group_columns = plan.map_col_list_or_oob(&nl.mv_group_columns, "NonlinearRegression mv_group_columns", err);
            nl.mv_x_columns = plan.map_col_list_or_oob(&nl.mv_x_columns, "NonlinearRegression mv_x_columns", err);
            plan.map_opt_or_oob(&mut nl.mv_y_column, "NonlinearRegression mv_y_column", err);
            nl.mv_y_columns = plan.map_col_list_or_oob(&nl.mv_y_columns, "NonlinearRegression mv_y_columns", err);
            // With group columns the curves are levels, which follow their names (see `group_refs`).
            if plan.target_table_kind == TableKind::MultipleVariables && !nl.mv_group_columns.is_empty() {
                return;
            }
            for rule in &mut nl.parameter_rules {
                if let ParameterScope::PerDatasetConstant(pairs) = &mut rule.scope {
                    for (col, _) in pairs.iter_mut() {
                        plan.map_one_or_oob(col, "PerDatasetConstant column", err);
                    }
                }
            }
            if let Some(contrasts) = &mut nl.parameter_contrasts
                && let CurveContrastFamily::VsControl { control_dataset_index } = &mut contrasts.family
            {
                plan.map_one_or_oob(control_dataset_index, "NonlinearRegression parameter_contrasts control_dataset_index", err);
            }
        }
        AnalysisKind::Contingency(spec) => {
            if selected_is_empty {
                plan.map_opt_or_oob(&mut spec.nnt_outcome_column, "Contingency nnt_outcome_column", err);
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
