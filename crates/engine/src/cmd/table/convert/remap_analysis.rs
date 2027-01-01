//! Analysis specification column and hook remapping for table conversions and column insertions.

use curvebook_doc::{
    AnalysisKind, AnalysisSpec, BaselineKind, CurveContrastFamily, DataSheet, FormulaTerm, GlmWeightSpec, HookSource, ModelFormulaSpec,
    MultiplicityMethod, MultiplicitySpec, MultivariateSpec, NormalizeAnchor, ParameterScope, SheetId, SimulationMode, SurvivalAnalysisSpec,
    TableArchetype, TableKind, TransformAnalysisSpec, VariableRole,
};

use super::col_plan::{ColMapTarget, ConversionColPlan};
use super::remap_cross_archetype::try_remap_cross_archetype_analysis;
use super::remap_rows::resolve_factorial_multiplicity_target_factor;

/// Optional source-table metadata used when remapping analyses that resolve factor/default indices
/// against the pre-edit table shape (`CB-1641`, `CB-1644`).
#[derive(Debug, Clone, Default)]
pub(crate) struct SourceRemapMeta {
    pub(crate) row_count: Option<usize>,
    pub(crate) mv_numeric_cols: Vec<usize>,
    pub(crate) is_xy: bool,
    pub(crate) source_kind: Option<TableKind>,
    pub(crate) column_titles: Vec<String>,
    pub(crate) subcol_widths: Vec<usize>,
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
        let col_count = ds.archetype.column_count();
        let column_titles: Vec<String> = (0..col_count).map(|c| ds.archetype.column_title(c).unwrap_or("").trim().to_owned()).collect();
        let subcol_widths: Vec<usize> = match &ds.archetype {
            TableArchetype::Xy(xy) => vec![xy.y_subcolumn_mode.subcolumn_count().max(1); xy.data_sets.len()],
            TableArchetype::Grouped(grp) => vec![grp.subcolumn_mode.subcolumn_count().max(1); grp.data_sets.len()],
            TableArchetype::Nested(nes) => nes.groups.iter().map(|g| g.biological_unit_count().max(1)).collect(),
            _ => vec![1; col_count],
        };
        let kind = ds.kind();
        Self {
            row_count: Some(ds.archetype.row_count()),
            mv_numeric_cols,
            is_xy: kind == TableKind::Xy,
            source_kind: Some(kind),
            column_titles,
            subcol_widths,
        }
    }

    /// Human-readable 1-based column label for deletion/invalidation diagnostics (`F49`).
    pub(crate) fn column_label(&self, col: usize) -> String {
        let one_based = col.saturating_add(1);
        match self.column_titles.get(col).map(String::as_str).filter(|t| !t.is_empty()) {
            Some(title) => format!("`{title}` (column {one_based})"),
            None => format!("column {one_based}"),
        }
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

/// Out-of-bounds sentinel written into invalidated analysis specifications so a broken
/// cross-archetype or unmappable-transform dependent cannot silently revive on a later cell edit.
pub(crate) const POISON_COL_SENTINEL: usize = curvebook_doc::MAX_DATA_SETS + 1;

/// Poison `selected_data_sets` and kind-specific column indices with `oob` so executors that
/// ignore `selected_data_sets` (e.g. `BlandAltman`, MV `Ancova`, `PassingBablok`, `GLM`) still
/// fail deterministically on any subsequent recalculation (`F24`).
pub(super) fn poison_analysis_spec_oob(spec: &mut AnalysisSpec, oob: usize) {
    spec.selected_data_sets = vec![oob];
    match &mut spec.kind {
        AnalysisKind::BlandAltman(ba) => {
            ba.column_a = oob;
            ba.column_b = oob;
            if ba.xy_compare_x_vs_y == Some(true) {
                ba.xy_y_column = Some(oob);
            }
        }
        AnalysisKind::Ancova(a) => {
            a.response_column = oob;
            a.group_column = oob;
            a.covariate_columns = vec![oob];
        }
        AnalysisKind::PassingBablok(pb) => {
            pb.x_column = oob;
            pb.y_column = oob;
        }
        AnalysisKind::GeneralizedLinearModel(glm) => {
            glm.response_column = oob;
            glm.predictor_columns = vec![oob];
        }
        AnalysisKind::Survival(SurvivalAnalysisSpec::CoxProportionalHazards { time_column, status_column, predictor_columns, .. }) => {
            *time_column = oob;
            *status_column = oob;
            *predictor_columns = vec![oob];
        }
        AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier { mv_time_column, mv_status_column, mv_group_column, .. }) => {
            *mv_time_column = Some(oob);
            *mv_status_column = Some(oob);
            *mv_group_column = Some(oob);
        }
        AnalysisKind::Manova(m) => {
            m.group_column = Some(oob);
            m.response_columns = vec![oob];
        }
        AnalysisKind::CompetingRisks(cr) => {
            cr.time_column = Some(oob);
            cr.status_column = Some(oob);
            cr.group_column = Some(oob);
        }
        AnalysisKind::CochranMantelHaenszel(cmh) => {
            cmh.exposure_column = Some(oob);
            cmh.outcome_column = Some(oob);
            cmh.stratum_column = Some(oob);
            cmh.count_column = Some(oob);
        }
        AnalysisKind::TwoGroupComparison(tg) if tg.mv_group_column.is_some() || tg.mv_response_column.is_some() || tg.subject_variable.is_some() => {
            tg.mv_group_column = Some(oob);
            tg.mv_response_column = Some(oob);
            tg.subject_variable = Some(oob);
        }
        AnalysisKind::FactorialAnova(fac) => {
            if !fac.multifactor_columns.is_empty() || fac.response_column.is_some() {
                fac.multifactor_columns = vec![oob];
                fac.response_column = Some(oob);
            } else {
                fac.multiplicity.control_column = Some(oob);
            }
        }
        AnalysisKind::OneWayAnova(a) => a.multiplicity.control_column = Some(oob),
        AnalysisKind::MultipleRowTTests(r) => r.multiplicity.control_column = Some(oob),
        AnalysisKind::NestedComparison(n) => n.multiplicity.control_column = Some(oob),
        AnalysisKind::NonlinearRegression(nl)
            if !nl.mv_x_columns.is_empty() || nl.mv_y_column.is_some() || !nl.mv_y_columns.is_empty() || !nl.mv_group_columns.is_empty() =>
        {
            nl.mv_x_columns = vec![oob];
            nl.mv_y_column = Some(oob);
            nl.mv_y_columns = vec![oob];
        }
        AnalysisKind::PValueStack(p) => p.column = Some(oob),
        AnalysisKind::Multivariate(MultivariateSpec::MultipleImputation { response_column, predictor_columns, .. }) => {
            *response_column = Some(oob);
            *predictor_columns = vec![oob];
        }
        AnalysisKind::Multivariate(MultivariateSpec::Pca { pcr_outcome_column, .. }) => *pcr_outcome_column = Some(oob),
        AnalysisKind::Transform(TransformAnalysisSpec::Normalize { zero_anchor, .. }) => {
            *zero_anchor = NormalizeAnchor::ControlColumnMean { column: oob };
        }
        AnalysisKind::Transform(TransformAnalysisSpec::RemoveBaseline { baseline_columns, baseline_kind, .. }) => {
            *baseline_columns = vec![oob];
            *baseline_kind = None;
        }
        AnalysisKind::Transform(TransformAnalysisSpec::RandomSample { stratify_column, .. }) => *stratify_column = Some(oob),
        AnalysisKind::Transform(TransformAnalysisSpec::SelectAndTransform { row_title_column, .. }) => *row_title_column = Some(oob),
        _ => {}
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
        let from_desc = source_meta.source_kind.map_or("source", TableKind::label);
        poison_analysis_spec_oob(spec, POISON_COL_SENTINEL);
        return Err(format!(
            "analysis `{}` is incompatible with converted {} table `{target_sheet_id}` (converted from {from_desc})",
            spec.effective_title(),
            plan.target_table_kind.label()
        ));
    }
    if let Some(from_kind) = source_meta.source_kind
        && from_kind != plan.target_table_kind
        && let Some(outcome) = try_remap_cross_archetype_analysis(spec, from_kind, plan, source_meta)
    {
        return match outcome {
            Ok(()) => {
                for column in spec.level_numbering.iter_mut().flat_map(|n| &mut n.columns) {
                    plan.map_one_or_oob(column, "level numbering column", &mut err);
                }
                if let Some(reason) = err {
                    poison_analysis_spec_oob(spec, POISON_COL_SENTINEL);
                    Err(reason)
                } else {
                    Ok(())
                }
            }
            Err(reason) => {
                poison_analysis_spec_oob(spec, POISON_COL_SENTINEL);
                Err(reason)
            }
        };
    }
    let selected_is_empty = spec.selected_data_sets.is_empty();
    let skip_selected_remap = plan.target_table_kind == TableKind::MultipleVariables
        && matches!(&spec.kind, AnalysisKind::NonlinearRegression(nl) if curvebook_doc::nl_selected_data_sets_are_curves(nl));
    // `Multivariate` analyses index `XyTable` in `0 = X, 1 = Y0, ...` space
    // (`stats-multivariate/extract.rs`), including across `XY -> MultipleVariables` where X becomes
    // column 0 (`F7`, `F7b`).
    let mv_xy_selected = matches!(&spec.kind, AnalysisKind::Multivariate(_)) && (source_meta.is_xy || plan.target_table_kind == TableKind::Xy);
    let materialized_first_columns = !skip_selected_remap
        && !mv_xy_selected
        && (materialize_all_columns_past_injected_x(spec, plan, &mut err) || materialize_shifted_first_columns(spec, plan, source_meta, &mut err));
    if mv_xy_selected {
        if plan.all_unmappable() {
            spec.selected_data_sets = vec![POISON_COL_SENTINEL];
            if err.is_none() {
                err = Some(String::from("all source columns were pivoted/restructured by conversion"));
            }
        } else if !spec.selected_data_sets.is_empty() {
            spec.selected_data_sets = map_x_then_y_col_list(&spec.selected_data_sets, plan, source_meta, "Multivariate selected_data_sets", &mut err);
        }
    } else if !skip_selected_remap && !materialized_first_columns {
        match plan.map_selected_data_sets(&spec.selected_data_sets) {
            Ok((new_sel, sel_note)) => {
                spec.selected_data_sets = new_sel;
                if let Some(note) = sel_note {
                    warnings.push(format!("Result sheet `{}`: {note}", spec.effective_title()));
                }
            }
            Err(reason) => {
                spec.selected_data_sets = vec![POISON_COL_SENTINEL];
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
        poison_analysis_spec_oob(spec, POISON_COL_SENTINEL);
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

/// When a conversion or `SelectAndTransform` injects an external X column at index 0, materialize
/// `selected_data_sets` for unselected all-column analyses so the injected X column is not silently
/// pulled into the compared groups (`F24`).
fn materialize_all_columns_past_injected_x(spec: &mut AnalysisSpec, plan: &ConversionColPlan, err: &mut Option<String>) -> bool {
    if !spec.selected_data_sets.is_empty() || !plan.x_injected_at_col0 || plan.cols.is_empty() {
        return false;
    }
    let is_all_column_analysis = matches!(
        spec.kind,
        AnalysisKind::OneWayAnova(_)
            | AnalysisKind::LeveneTest(_)
            | AnalysisKind::DescriptiveStats(_)
            | AnalysisKind::OutlierDetection(_)
            | AnalysisKind::RowStatistics(_)
            | AnalysisKind::FractionOfTotal(_)
            | AnalysisKind::FrequencyDistribution(_)
    );
    if !is_all_column_analysis {
        return false;
    }
    let all_src: Vec<usize> = (0..plan.cols.len()).collect();
    match plan.map_col_list(&all_src, "columns") {
        Ok(mapped) => {
            spec.selected_data_sets = mapped;
            true
        }
        Err(reason) => {
            if err.is_none() {
                *err = Some(reason);
            }
            spec.selected_data_sets = vec![plan.oob_index()];
            true
        }
    }
}

/// When a wide `TwoGroupComparison`, ROC curve or set of row t tests has an empty `selected_data_sets`
/// (which implicitly selects the first columns, or splits all columns into two halves) and a column edit shifts those columns, materialize the mapped
/// column indices so the analysis keeps comparing the original groups (`CB-1644`, `F24`).
fn materialize_shifted_first_columns(
    spec: &mut AnalysisSpec,
    plan: &ConversionColPlan,
    source_meta: &SourceRemapMeta,
    err: &mut Option<String>,
) -> bool {
    if !spec.selected_data_sets.is_empty() {
        return false;
    }
    let source_kind = source_meta.source_kind.unwrap_or(plan.target_table_kind);
    let required = match &spec.kind {
        AnalysisKind::TwoGroupComparison(tg) if tg.mv_group_column.is_none() && tg.mv_response_column.is_none() => {
            if two_group_method_is_one_sample(tg.method) { 1 } else { 2 }
        }
        AnalysisKind::RocCurve(_) => 2,
        // Tables with replicates compare the first two data sets; other tables compare two halves of all columns.
        AnalysisKind::MultipleRowTTests(_) => match source_kind {
            TableKind::Grouped | TableKind::Xy => 2,
            TableKind::MultipleVariables => source_meta.mv_numeric_cols.len(),
            _ => plan.cols.len(),
        },
        // Grouped run-blocked RepeatedMeasures ANOVA defaults its baseline condition to column 0
        // when no explicit control_column is set (`F60b`).
        AnalysisKind::OneWayAnova(anova)
            if source_kind == TableKind::Grouped
                && matches!(anova.method, curvebook_doc::OneWayMethod::RepeatedMeasures { .. })
                && anova.multiplicity.effective_control_column().is_none() =>
        {
            plan.cols.len()
        }
        _ => return false,
    };
    let default_cols: Vec<usize> = match source_kind {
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
    let mapped = match plan.map_col_list(&default_cols, "default columns") {
        Ok(mapped) => mapped,
        Err(reason) => {
            if err.is_none() {
                *err = Some(reason);
            }
            spec.selected_data_sets = vec![plan.oob_index()];
            return true;
        }
    };
    let exact_count_needed =
        !matches!(spec.kind, AnalysisKind::MultipleRowTTests(_)) || matches!(plan.target_table_kind, TableKind::Grouped | TableKind::Xy);
    if exact_count_needed && mapped.len() != required {
        if err.is_none() {
            *err = Some(format!(
                "`{}` default columns expanded from {required} to {} column(s) and cannot be mapped 1:1 after conversion",
                spec.effective_title(),
                mapped.len()
            ));
        }
        spec.selected_data_sets = vec![plan.oob_index()];
        return true;
    }
    let append_changes_halves = matches!(spec.kind, AnalysisKind::MultipleRowTTests(_))
        && !matches!(plan.target_table_kind, TableKind::Grouped | TableKind::Xy)
        && (plan.converted_col_count != plan.cols.len() || plan.x_injected_at_col0);
    if mapped != default_cols || append_changes_halves || plan.x_injected_at_col0 {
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
        plan.map_one_exact_or_oob(control_column, label, err);
    }
    plan.map_opt_exact_or_oob(&mut mult.control_column, label, err);
    if let Some(pairs) = &mut mult.selected_pairs {
        for (a, b) in pairs.iter_mut() {
            plan.map_one_exact_or_oob(a, label, err);
            plan.map_one_exact_or_oob(b, label, err);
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
            reference_group,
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
                if let Some(curvebook_doc::StableGroupRef::Column { index }) = reference_group {
                    plan.map_one_or_oob(index, "KaplanMeier reference_group", err);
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

fn map_x_then_y_opt_column(
    opt: &mut Option<usize>,
    plan: &ConversionColPlan,
    source_meta: &SourceRemapMeta,
    role_desc: &str,
    err: &mut Option<String>,
) {
    if let Some(col) = opt.as_mut() {
        map_x_then_y_column(col, plan, source_meta, role_desc, err);
    }
}

fn map_x_then_y_col_list(
    cols: &[usize],
    plan: &ConversionColPlan,
    source_meta: &SourceRemapMeta,
    role_desc: &str,
    err: &mut Option<String>,
) -> Vec<usize> {
    let mut out = Vec::with_capacity(cols.len());
    for &c in cols {
        let mut mapped = c;
        map_x_then_y_column(&mut mapped, plan, source_meta, role_desc, err);
        if !out.contains(&mapped) {
            out.push(mapped);
        }
    }
    out
}

fn remap_multivariate_kind_columns(spec: &mut MultivariateSpec, plan: &ConversionColPlan, source_meta: &SourceRemapMeta, err: &mut Option<String>) {
    // `Multivariate` analyses use `0 = X, 1 = Y0, ...` indexing on `XyTable` (`F7`, `F7b`).
    let uses_x_then_y = source_meta.is_xy || plan.target_table_kind == TableKind::Xy;
    match spec {
        MultivariateSpec::Pca { pcr_outcome_column, .. } => {
            if uses_x_then_y {
                map_x_then_y_opt_column(pcr_outcome_column, plan, source_meta, "Pca pcr_outcome_column", err);
            } else {
                plan.map_opt_or_oob(pcr_outcome_column, "Pca pcr_outcome_column", err);
            }
        }
        MultivariateSpec::MultipleImputation { response_column, predictor_columns, .. } => {
            if uses_x_then_y {
                map_x_then_y_opt_column(response_column, plan, source_meta, "MultipleImputation response_column", err);
                *predictor_columns = map_x_then_y_col_list(predictor_columns, plan, source_meta, "MultipleImputation predictor_columns", err);
            } else {
                plan.map_opt_or_oob(response_column, "MultipleImputation response_column", err);
                *predictor_columns = plan.map_col_list_or_oob(predictor_columns, "MultipleImputation predictor_columns", err);
            }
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
        AnalysisKind::OneWayAnova(spec) => {
            remap_multiplicity_columns(&mut spec.multiplicity, "OneWayAnova multiplicity columns", plan, err);
            if let Some(curvebook_doc::StableGroupRef::Column { index }) = &mut spec.reference_group {
                plan.map_one_or_oob(index, "OneWayAnova reference_group", err);
            }
        }
        AnalysisKind::Ancova(spec) => {
            if plan.target_table_kind == TableKind::MultipleVariables {
                plan.map_one_or_oob(&mut spec.response_column, "Ancova response_column", err);
                plan.map_one_or_oob(&mut spec.group_column, "Ancova group_column", err);
                spec.covariate_columns = plan.map_col_list_or_oob(&spec.covariate_columns, "Ancova covariate_columns", err);
            }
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
            plan.map_opt_or_oob(&mut spec.subject_variable, "subject_variable", err);
        }
        AnalysisKind::BlandAltman(spec) if plan.target_table_kind == TableKind::Xy && spec.xy_compare_x_vs_y.unwrap_or(plan.cols.len() == 1) => {
            spec.xy_compare_x_vs_y = Some(true);
            let mut y_col = spec.effective_xy_y_column();
            plan.map_one_or_oob(&mut y_col, "BlandAltman xy_y_column", err);
            spec.xy_y_column = if y_col == 0 && spec.xy_y_column.is_none() && err.is_none() { None } else { Some(y_col) };
        }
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
        AnalysisKind::Multivariate(spec) => remap_multivariate_kind_columns(spec, plan, source_meta, err),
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
            // On MultipleVariables tables, `mv_group_columns`, `mv_y_columns`, and `mv_y_column`
            // number curves 0..N rather than by table column index (`F7`).
            if plan.target_table_kind == TableKind::MultipleVariables
                && (!nl.mv_group_columns.is_empty() || !nl.mv_y_columns.is_empty() || nl.mv_y_column.is_some())
            {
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
                if spec.nnt_outcome_column.is_some() {
                    plan.map_opt_or_oob(&mut spec.nnt_outcome_column, "Contingency nnt_outcome_column", err);
                } else if (spec.nnt_outcome_is_adverse.is_some() || spec.nnt_treatment_row.is_some()) && !plan.cols.is_empty() {
                    let mut col = 0_usize;
                    plan.map_one_or_oob(&mut col, "Contingency nnt_outcome_column", err);
                    if col != 0 {
                        spec.nnt_outcome_column = Some(col);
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
