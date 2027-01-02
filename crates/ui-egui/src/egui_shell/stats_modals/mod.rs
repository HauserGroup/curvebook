//! Statistical, GLM, Cox, PCA/PCR, Clustering, Survival, and `dialogs_r9` parameter modals
//! plus `AnalyzeSheet`, `DuplicateAnalysisPrompt`, and `ChangeDataAnalyzed` in `egui 0.37`
//! (`R15.4`, `gui-layout-spec.md` §8.7–§8.8).

mod analyze_picker;
mod analyze_retarget;
mod contingency;
mod curve_ops;
mod data_generation;
mod descriptive_outlier;
mod factorial_mv;
mod factorial_question;
mod factorial_three_way;
mod helpers;
mod linear_regression;
mod model_formula;
mod mv_design;
mod nested_row_t;
mod stat_params;
mod term_glossary;
mod two_group;
mod two_group_robust;

#[cfg(test)]
mod categorical_tests;
#[cfg(test)]
mod roc_tests;
#[cfg(test)]
mod survival_tests;
#[cfg(test)]
mod tests;

use curvebook_doc::AnalysisSpec;

use super::inspect_bridge::ModalCaptureReport;

pub use analyze_picker::render_analyze_sheet_modal;
pub(crate) use analyze_picker::search_alias_entry_ids;
pub use analyze_retarget::{render_change_data_analyzed_modal, render_duplicate_analysis_modal};
pub use data_generation::render_dialogs_r9_modal;
pub(super) use helpers::{
    AnalysisModalHost, ModalActionButtonSpec, XScaleWarningBannerSpec, dispatch_analysis_param_footer, render_dataset_checklist_with_title,
    render_modal_action_button, render_mv_role_badge, render_pvalue_format_controls, render_tex_equation_preview, render_x_scale_warning_banner,
    resolve_source_data_sheet, show_analysis_modal,
};
pub use stat_params::{render_stat_params_modal, resolve_stat_params_banner};
pub(in crate::egui_shell) use term_glossary::{
    AnovaTerm, TwoGroupOptionTerm, anova_term_definition, fit_compare_definition, fit_method_definition, fit_weighting_definition,
    multiplicity_term_definition, outlier_method_definition, power_correlation_definition, power_survival_definition,
    power_two_proportions_definition, render_method_reference_panel, two_group_method_definition, two_group_option_definition,
};
pub(in crate::egui_shell) use two_group_robust::{TrimPercentFieldCtx, render_trim_percent_input};

/// Canonical sub-variant key for `saved_defaults` lookup & retention (`AUD-10-48`).
pub(crate) fn saved_default_kind_key(kind: &curvebook_doc::AnalysisKind) -> &'static str {
    use curvebook_doc::{AnalysisKind, MultivariateSpec, SurvivalAnalysisSpec, TransformAnalysisSpec};
    match kind {
        AnalysisKind::Multivariate(mv) => match mv {
            MultivariateSpec::Pca { pcr_outcome_column: Some(_), .. } => "multivariate.pcr",
            MultivariateSpec::Pca { pcr_outcome_column: None, .. } => "multivariate.pca",
            MultivariateSpec::CorrelationMatrix { .. } => "multivariate.correlation_matrix",
            MultivariateSpec::Clustering { .. } => "multivariate.clustering",
            MultivariateSpec::MultipleImputation { .. } => "multivariate.multiple_imputation",
        },
        AnalysisKind::Survival(s) => match s {
            SurvivalAnalysisSpec::KaplanMeier { .. } => "survival.kaplan_meier",
            SurvivalAnalysisSpec::CoxProportionalHazards { .. } => "survival.cox_ph",
        },
        AnalysisKind::Transform(t) => match t {
            TransformAnalysisSpec::Math { .. } => "transform.math",
            TransformAnalysisSpec::Normalize { .. } => "transform.normalize",
            TransformAnalysisSpec::RemoveBaseline { .. } => "transform.remove_baseline",
            TransformAnalysisSpec::Transpose { .. } => "transform.transpose",
            TransformAnalysisSpec::PruneRows { .. } => "transform.prune_rows",
            TransformAnalysisSpec::SelectAndTransform { .. } => "transform.select_and_transform",
            TransformAnalysisSpec::Simulate { .. } => "transform.simulate",
            TransformAnalysisSpec::RandomSample { .. } => "transform.random_sample",
        },
        AnalysisKind::DescriptiveStats(d) if d.normality_only => "stats.normality",
        other => curvebook_doc::descriptor_for_kind(other).slug,
    }
}

fn sanitize_multiplicity_for_columns(mult: &mut curvebook_doc::MultiplicitySpec, is_valid_col: &dyn Fn(usize) -> bool, fallback_col: Option<usize>) {
    use curvebook_doc::MultiplicityMethod;

    if let MultiplicityMethod::Dunnett { control_column } = &mut mult.method
        && !is_valid_col(*control_column)
    {
        if let Some(first) = fallback_col {
            *control_column = first;
        } else {
            mult.method = MultiplicityMethod::None;
        }
    }
    if let Some(ctrl) = mult.control_column
        && !is_valid_col(ctrl)
    {
        mult.control_column = None;
    }
    if let Some(pairs) = &mut mult.selected_pairs {
        pairs.retain(|&(a, b)| a != b && is_valid_col(a) && is_valid_col(b));
        if pairs.is_empty() {
            mult.selected_pairs = None;
        }
    }
}

/// Point the control at the first group and drop pairs: numbers that count levels of another table or
/// group column name other groups here.
fn reset_level_numbers(mult: &mut curvebook_doc::MultiplicitySpec) {
    if let curvebook_doc::MultiplicityMethod::Dunnett { control_column } = &mut mult.method {
        *control_column = 0;
    }
    mult.control_column = mult.control_column.map(|_| 0);
    mult.selected_pairs = None;
}

/// Merge a saved-default [`AnalysisSpec`] onto a newly staged create spec while preserving
/// source-sheet identity, chosen columns, equation/custom DSL, and validating retained indices
/// against the new source table (`CB-097`).
pub(crate) fn apply_saved_default_to_create_spec(doc: &curvebook_doc::ProjectDocument, spec: &AnalysisSpec, saved: &AnalysisSpec) -> AnalysisSpec {
    use curvebook_doc::{AnalysisKind, GlmWeightSpec, MultivariateSpec, NormalizeAnchor, SurvivalAnalysisSpec, TransformAnalysisSpec};

    let source_kind = spec.source_sheet_id.as_ref().and_then(|id| doc.resolve_source_data_sheet(id)).map(curvebook_doc::DataSheet::kind);
    if source_kind.is_some_and(|kind| spec.kind.is_compatible_with(kind) && !saved.kind.is_compatible_with(kind)) {
        return spec.clone();
    }
    let mut applied = saved.clone();
    applied.id = spec.id.clone();
    applied.source_sheet_id = spec.source_sheet_id.clone();
    applied.selected_data_sets.clone_from(&spec.selected_data_sets);
    applied.custom_title.clone_from(&spec.custom_title);
    applied.level_numbering.clone_from(&spec.level_numbering);

    let (_, total_cols, _) = crate::modal_predicates::source_table_shape(doc, spec.source_sheet_id.as_ref());
    let active_cols: Vec<usize> = if spec.selected_data_sets.is_empty() {
        (0..total_cols).collect()
    } else {
        spec.selected_data_sets.iter().copied().filter(|&c| total_cols == 0 || c < total_cols).collect()
    };
    let is_valid_col = |c: usize| -> bool {
        if !active_cols.is_empty() {
            active_cols.contains(&c)
        } else if total_cols > 0 {
            c < total_cols
        } else {
            false
        }
    };
    let fallback_col = active_cols.first().copied();

    match (&mut applied.kind, &spec.kind) {
        (AnalysisKind::OneWayAnova(a), AnalysisKind::OneWayAnova(_)) => {
            sanitize_multiplicity_for_columns(&mut a.multiplicity, &is_valid_col, fallback_col);
        }
        (AnalysisKind::FactorialAnova(a), AnalysisKind::FactorialAnova(f)) => {
            a.multifactor_columns.clone_from(&f.multifactor_columns);
            a.response_column = f.response_column;
            a.control_factor = f.control_factor;
            a.all_pairs_factor = f.all_pairs_factor;
            a.preselected_pairs.clone_from(&f.preselected_pairs);
            a.formula.clone_from(&f.formula);
            a.three_way_rm_factors = f.three_way_rm_factors;
            reset_level_numbers(&mut a.multiplicity);
        }
        (AnalysisKind::Ancova(a), AnalysisKind::Ancova(f)) => {
            a.response_column = f.response_column;
            a.group_column = f.group_column;
            a.covariate_columns.clone_from(&f.covariate_columns);
            reset_level_numbers(&mut a.multiplicity);
        }
        (AnalysisKind::TwoGroupComparison(a), AnalysisKind::TwoGroupComparison(f)) => {
            a.mv_group_column = f.mv_group_column;
            a.mv_response_column = f.mv_response_column;
        }
        (AnalysisKind::GeneralizedLinearModel(a), AnalysisKind::GeneralizedLinearModel(f)) => {
            a.response_column = f.response_column;
            a.predictor_columns.clone_from(&f.predictor_columns);
            a.reference_levels.clone_from(&f.reference_levels);
            a.formula.clone_from(&f.formula);
            a.nested_comparison.clone_from(&f.nested_comparison);
            if matches!(a.weights, GlmWeightSpec::Column(_)) {
                a.weights = f.weights;
            }
        }
        (AnalysisKind::NonlinearRegression(a), AnalysisKind::NonlinearRegression(f)) => {
            let same_equation = a.equation_id == f.equation_id && a.custom_dsl == f.custom_dsl;
            a.equation_id.clone_from(&f.equation_id);
            a.custom_dsl.clone_from(&f.custom_dsl);
            if !same_equation {
                a.parameter_rules.clone_from(&f.parameter_rules);
                a.relational_constraints.clone_from(&f.relational_constraints);
            }
            a.mv_group_columns.clone_from(&f.mv_group_columns);
            a.mv_x_columns.clone_from(&f.mv_x_columns);
            a.mv_y_column = f.mv_y_column;
            a.mv_y_columns.clone_from(&f.mv_y_columns);
        }
        (
            AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier {
                mv_time_column,
                mv_status_column,
                mv_group_column,
                mv_status_columns,
                mv_group_columns,
                multiplicity,
                ..
            }),
            AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier {
                mv_time_column: ft,
                mv_status_column: fs,
                mv_group_column: fg,
                mv_status_columns: fsc,
                mv_group_columns: fgc,
                ..
            }),
        ) => {
            *mv_time_column = *ft;
            *mv_status_column = *fs;
            *mv_group_column = *fg;
            mv_status_columns.clone_from(fsc);
            mv_group_columns.clone_from(fgc);
            if source_kind == Some(curvebook_doc::TableKind::MultipleVariables) {
                reset_level_numbers(multiplicity);
            } else {
                sanitize_multiplicity_for_columns(multiplicity, &is_valid_col, fallback_col);
            }
        }
        (
            AnalysisKind::Survival(SurvivalAnalysisSpec::CoxProportionalHazards {
                time_column,
                status_column,
                predictor_columns,
                reference_levels,
                formula,
                covariate_profiles,
                nested_comparison,
                ..
            }),
            AnalysisKind::Survival(SurvivalAnalysisSpec::CoxProportionalHazards {
                time_column: ft,
                status_column: fs,
                predictor_columns: fp,
                reference_levels: fr,
                formula: ff,
                covariate_profiles: fcp,
                nested_comparison: fnc,
                ..
            }),
        ) => {
            *time_column = *ft;
            *status_column = *fs;
            predictor_columns.clone_from(fp);
            reference_levels.clone_from(fr);
            formula.clone_from(ff);
            covariate_profiles.clone_from(fcp);
            nested_comparison.clone_from(fnc);
        }
        (
            AnalysisKind::Multivariate(MultivariateSpec::Pca { pcr_outcome_column, .. }),
            AnalysisKind::Multivariate(MultivariateSpec::Pca { pcr_outcome_column: fpo, .. }),
        ) => {
            *pcr_outcome_column = *fpo;
        }
        (
            AnalysisKind::Multivariate(MultivariateSpec::MultipleImputation { response_column, predictor_columns, .. }),
            AnalysisKind::Multivariate(MultivariateSpec::MultipleImputation { response_column: fr, predictor_columns: fp, .. }),
        ) => {
            *response_column = *fr;
            predictor_columns.clone_from(fp);
        }
        (AnalysisKind::PValueStack(a), AnalysisKind::PValueStack(f)) => {
            a.column = f.column;
        }
        (AnalysisKind::Manova(a), AnalysisKind::Manova(f)) => {
            a.group_column = f.group_column;
            a.response_columns.clone_from(&f.response_columns);
        }
        (AnalysisKind::CompetingRisks(a), AnalysisKind::CompetingRisks(f)) => {
            a.time_column = f.time_column;
            a.status_column = f.status_column;
            a.group_column = f.group_column;
        }
        (AnalysisKind::CochranMantelHaenszel(a), AnalysisKind::CochranMantelHaenszel(f)) => {
            a.exposure_column = f.exposure_column;
            a.outcome_column = f.outcome_column;
            a.stratum_column = f.stratum_column;
            a.count_column = f.count_column;
        }
        (AnalysisKind::BlandAltman(a), AnalysisKind::BlandAltman(f)) => {
            a.column_a = f.column_a;
            a.column_b = f.column_b;
            a.xy_compare_x_vs_y = f.xy_compare_x_vs_y;
            a.xy_y_column = f.xy_y_column;
        }
        (AnalysisKind::PassingBablok(a), AnalysisKind::PassingBablok(f)) => {
            a.x_column = f.x_column;
            a.y_column = f.y_column;
        }
        (
            AnalysisKind::Transform(TransformAnalysisSpec::Normalize { zero_anchor, hundred_anchor, .. }),
            AnalysisKind::Transform(TransformAnalysisSpec::Normalize { zero_anchor: fz, hundred_anchor: fh, .. }),
        ) => {
            if let NormalizeAnchor::ControlColumnMean { column } = zero_anchor
                && !is_valid_col(*column)
            {
                *zero_anchor = fz.clone();
            }
            if let NormalizeAnchor::ControlColumnMean { column } = hundred_anchor
                && !is_valid_col(*column)
            {
                *hundred_anchor = fh.clone();
            }
        }
        (
            AnalysisKind::Transform(TransformAnalysisSpec::RemoveBaseline { baseline_columns, baseline_kind, .. }),
            AnalysisKind::Transform(TransformAnalysisSpec::RemoveBaseline { baseline_columns: fbc, baseline_kind: fbk, .. }),
        ) => {
            baseline_columns.clone_from(fbc);
            baseline_kind.clone_from(fbk);
        }
        (
            AnalysisKind::Transform(TransformAnalysisSpec::RandomSample { seed, stratify_column, .. }),
            AnalysisKind::Transform(TransformAnalysisSpec::RandomSample { seed: fresh_seed, stratify_column: fs, .. }),
        ) => {
            *seed = *fresh_seed;
            *stratify_column = *fs;
        }
        (
            AnalysisKind::Transform(TransformAnalysisSpec::SelectAndTransform {
                subject_column,
                row_title_column,
                contingency_count_column,
                derived_columns,
                filter_formula,
                ..
            }),
            AnalysisKind::Transform(TransformAnalysisSpec::SelectAndTransform {
                subject_column: fsub,
                row_title_column: frow,
                contingency_count_column: fcnt,
                derived_columns: fder,
                filter_formula: fflt,
                ..
            }),
        ) => {
            *subject_column = *fsub;
            *row_title_column = *frow;
            *contingency_count_column = *fcnt;
            derived_columns.clone_from(fder);
            filter_formula.clone_from(fflt);
        }
        _ => {}
    }

    applied
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct IncompleteRmCacheEntry {
    mutation_seq: u64,
    source_sheet_id: Option<curvebook_doc::SheetId>,
    selected_data_sets: Vec<usize>,
    design: curvebook_doc::RepeatedMeasuresDesign,
    has_incomplete: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct FactorialCellsCacheEntry {
    mutation_seq: u64,
    source_sheet_id: Option<curvebook_doc::SheetId>,
    selected_data_sets: Vec<usize>,
    three_way: bool,
    response_column: Option<usize>,
    multifactor_columns: Vec<usize>,
    level_numbering: Vec<curvebook_doc::LevelNumbering>,
    cells: std::sync::Arc<[(usize, String)]>,
}

/// Memoized stats-modal enablement predicates keyed by `(mutation_seq, source_sheet_id, ...)` (`CB-1221`).
#[doc(hidden)]
#[derive(Debug, Clone, PartialEq, Eq, Default)]
struct SurvivalGroupsCacheEntry {
    mutation_seq: u64,
    source_sheet_id: Option<curvebook_doc::SheetId>,
    selected_data_sets: Vec<usize>,
    mv_group_col: Option<usize>,
    mv_group_cols: Vec<usize>,
    count: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct StatsModalPredicateCache {
    paired_allowed: Option<(u64, Option<curvebook_doc::SheetId>, Vec<usize>, crate::modal_predicates::ControlEnablement)>,
    incomplete_rm: Option<IncompleteRmCacheEntry>,
    survival_groups: Option<SurvivalGroupsCacheEntry>,
    factorial_cells: Option<FactorialCellsCacheEntry>,
}

impl StatsModalPredicateCache {
    /// Cells of the factorial design with data, as `(index, label)` in the numbering of `preselected_pairs`.
    pub(super) fn factorial_cells(
        &mut self,
        mutation_seq: u64,
        doc: &curvebook_doc::ProjectDocument,
        spec: &curvebook_doc::AnalysisSpec,
        fac: &curvebook_doc::FactorialAnovaSpec,
    ) -> std::sync::Arc<[(usize, String)]> {
        const MAX_CELLS: usize = 256;
        if let Some(e) = self.factorial_cells.as_ref()
            && e.mutation_seq == mutation_seq
            && e.source_sheet_id == spec.source_sheet_id
            && e.selected_data_sets == spec.selected_data_sets
            && e.three_way == fac.three_way
            && e.response_column == fac.response_column
            && e.multifactor_columns == fac.multifactor_columns
            && e.level_numbering == spec.level_numbering
        {
            return e.cells.clone();
        }
        let cells: std::sync::Arc<[(usize, String)]> = spec
            .source_sheet_id
            .as_ref()
            .and_then(|src| helpers::resolve_source_data_sheet(doc, src))
            .map(|ds| curvebook_stats::anova::factorial_design_cells(&ds.archetype, &spec.selected_data_sets, fac, &spec.level_numbering, MAX_CELLS))
            .unwrap_or_default()
            .into_iter()
            .map(|c| (c.index, c.levels.join(" / ")))
            .collect();
        self.factorial_cells = Some(FactorialCellsCacheEntry {
            mutation_seq,
            source_sheet_id: spec.source_sheet_id.clone(),
            selected_data_sets: spec.selected_data_sets.clone(),
            three_way: fac.three_way,
            response_column: fac.response_column,
            multifactor_columns: fac.multifactor_columns.clone(),
            level_numbering: spec.level_numbering.clone(),
            cells: cells.clone(),
        });
        cells
    }

    pub(super) fn paired_or_matched_allowed(
        &mut self,
        mutation_seq: u64,
        doc: &curvebook_doc::ProjectDocument,
        source_sheet_id: Option<&curvebook_doc::SheetId>,
        selected_data_sets: &[usize],
    ) -> crate::modal_predicates::ControlEnablement {
        if let Some((seq, sid, sel, en)) = self.paired_allowed.as_ref()
            && *seq == mutation_seq
            && sid.as_ref() == source_sheet_id
            && sel.as_slice() == selected_data_sets
        {
            return en.clone();
        }
        let en = crate::modal_predicates::r1_paired_or_matched_allowed_for_selection(doc, source_sheet_id, selected_data_sets);
        self.paired_allowed = Some((mutation_seq, source_sheet_id.cloned(), selected_data_sets.to_vec(), en.clone()));
        en
    }

    pub(super) fn is_reml_mixed_effects_active(
        &mut self,
        mutation_seq: u64,
        edit: &crate::dialogs_canvas::EditAnalysisParametersState,
        doc: &curvebook_doc::ProjectDocument,
    ) -> bool {
        let Some(spec) = edit.draft.as_ref() else {
            return false;
        };
        match &spec.kind {
            curvebook_doc::AnalysisKind::OneWayAnova(a) => {
                if !matches!(
                    a.method,
                    curvebook_doc::OneWayMethod::RepeatedMeasures { .. } | curvebook_doc::OneWayMethod::LognormalRepeatedMeasures { .. }
                ) {
                    return false;
                }
                if a.mixed_effects_reml || a.residual_covariance != curvebook_doc::ResidualCovariance::CompoundSymmetry {
                    return true;
                }
                self.has_incomplete_rm_blocks(
                    mutation_seq,
                    doc,
                    spec.source_sheet_id.as_ref(),
                    &spec.selected_data_sets,
                    curvebook_doc::RepeatedMeasuresDesign::BothFactorsMatched,
                )
            }
            curvebook_doc::AnalysisKind::FactorialAnova(f) => {
                let any_rm = f.repeated_measures != curvebook_doc::RepeatedMeasuresDesign::None
                    || (f.three_way && f.three_way_rm_factors.is_some_and(|flags| flags.iter().any(|&v| v)));
                if !any_rm {
                    return false;
                }
                if spec
                    .source_sheet_id
                    .as_ref()
                    .and_then(|src| helpers::resolve_source_data_sheet(doc, src))
                    .is_some_and(|ds| matches!(ds.archetype, curvebook_doc::TableArchetype::MultipleVariables(_)))
                {
                    return false;
                }
                if f.mixed_effects_reml
                    || f.residual_covariance != curvebook_doc::ResidualCovariance::CompoundSymmetry
                    || (f.three_way && f.three_way_rm_factors.is_none() && f.sphericity_correction == curvebook_doc::RmSphericityCorrection::None)
                {
                    return true;
                }
                f.fit_reml_on_missing
                    && self.has_incomplete_rm_blocks(
                        mutation_seq,
                        doc,
                        spec.source_sheet_id.as_ref(),
                        &spec.selected_data_sets,
                        if f.three_way { curvebook_doc::RepeatedMeasuresDesign::BothFactorsMatched } else { f.repeated_measures },
                    )
            }
            _ => false,
        }
    }

    fn has_incomplete_rm_blocks(
        &mut self,
        mutation_seq: u64,
        doc: &curvebook_doc::ProjectDocument,
        source_sheet_id: Option<&curvebook_doc::SheetId>,
        selected: &[usize],
        design: curvebook_doc::RepeatedMeasuresDesign,
    ) -> bool {
        if let Some(entry) = self.incomplete_rm.as_ref()
            && entry.mutation_seq == mutation_seq
            && entry.source_sheet_id.as_ref() == source_sheet_id
            && entry.selected_data_sets.as_slice() == selected
            && entry.design == design
        {
            return entry.has_incomplete;
        }
        let val = crate::modal_predicates::table_has_incomplete_rm_blocks_for_design(doc, source_sheet_id, selected, design);
        self.incomplete_rm = Some(IncompleteRmCacheEntry {
            mutation_seq,
            source_sheet_id: source_sheet_id.cloned(),
            selected_data_sets: selected.to_vec(),
            design,
            has_incomplete: val,
        });
        val
    }

    pub(super) fn survival_group_count(
        &mut self,
        mutation_seq: u64,
        doc: &curvebook_doc::ProjectDocument,
        source_sheet_id: Option<&curvebook_doc::SheetId>,
        selected_data_sets: &[usize],
        mv_group_col: Option<usize>,
        mv_group_cols: &[usize],
    ) -> usize {
        if let Some(entry) = self.survival_groups.as_ref()
            && entry.mutation_seq == mutation_seq
            && entry.source_sheet_id.as_ref() == source_sheet_id
            && entry.selected_data_sets.as_slice() == selected_data_sets
            && entry.mv_group_col == mv_group_col
            && entry.mv_group_cols.as_slice() == mv_group_cols
        {
            return entry.count;
        }
        let count = if !mv_group_cols.is_empty() {
            source_sheet_id.and_then(|sid| helpers::resolve_source_data_sheet(doc, sid)).map_or(2, |ds| {
                curvebook_doc::SurvivalAnalysisSpec::km_effective_cohort_count(ds, selected_data_sets, mv_group_col, mv_group_cols, true)
            })
        } else {
            crate::modal_predicates::survival_group_count(doc, source_sheet_id, mv_group_col)
        };
        self.survival_groups = Some(SurvivalGroupsCacheEntry {
            mutation_seq,
            source_sheet_id: source_sheet_id.cloned(),
            selected_data_sets: selected_data_sets.to_vec(),
            mv_group_col,
            mv_group_cols: mv_group_cols.to_vec(),
            count,
        });
        count
    }
}

/// Saved OLS-specific options restored when toggling `OLS -> Deming -> OLS`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SavedLinOlsOpts {
    pub force_through_origin: bool,
    pub fixed_point: Option<(f64, f64)>,
    pub standard_addition: bool,
    pub replicate_fit_mode: curvebook_doc::ReplicateFitMode,
}

/// Saved Factorial ANOVA comparison-question state restored when toggling away to `None` and back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SavedFactorialQuestion {
    pub method: curvebook_doc::MultiplicityMethod,
    pub control_column: Option<usize>,
    pub selected_pairs: Option<Vec<(usize, usize)>>,
    pub family_mode: curvebook_doc::FactorialComparisonFamilyMode,
    pub control_factor: Option<usize>,
    pub all_pairs_factor: Option<usize>,
}

/// Per-modal-session memory preserving custom parameters across toggle-off-and-back and mode switches.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct StatsToggleMemory {
    pub outlier_rout_q: Option<f64>,
    pub outlier_grubbs: Option<(f64, bool)>,
    pub tg_equivalence: Option<curvebook_doc::EquivalenceSpec>,
    pub tg_bayes_factor: Option<curvebook_doc::BayesFactorSpec>,
    pub tg_bootstrap_ci: Option<curvebook_doc::BootstrapCiSpec>,
    pub tg_subject_variable: Option<usize>,
    pub desc_custom_pct: Option<f64>,
    pub desc_bootstrap_ci: Option<curvebook_doc::BootstrapCiSpec>,
    pub freq_explicit_width: Option<f64>,
    pub lin_ols_opts: Option<SavedLinOlsOpts>,
    pub lin_fixed_point: Option<(f64, f64)>,
    pub lin_deming_sds: Option<(f64, f64)>,
    pub lin_deming_lambda: Option<f64>,
    pub sl_plot_x_min: Option<f64>,
    pub sl_plot_x_max: Option<f64>,
    pub cc_sg: Option<(usize, usize)>,
    pub cc_ma: Option<usize>,
    pub cc_lowess: Option<(f64, usize)>,
    pub cc_integral_baseline: Option<f64>,
    pub auc_fixed_baseline: Option<f64>,
    pub pca_parallel_seed: Option<u64>,
    pub pca_eigenvalue_cutoff: Option<f64>,
    pub pca_fixed_count: Option<usize>,
    pub pca_cum_var_pct: Option<f64>,
    pub kappa_weighting: Option<curvebook_doc::KappaWeighting>,
    pub row_t_nonparam_lognormal: Option<curvebook_doc::LognormalRowTestMode>,
    pub row_t_unpaired_lognormal: Option<curvebook_doc::LognormalRowTestMode>,
    pub row_t_paired_before_ratio: Option<bool>,
    pub fac_question_prev: Option<SavedFactorialQuestion>,
}

/// Persistent transient UI state for `stats_modals` dialogs.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct StatsModalsEguiState {
    pub active_tab: String,
    pub analyze_query_draft: String,
    pub analyze_focus_requested: bool,
    pub mv_var_search: String,
    pub show_method_reference: bool,
    pub method_reference_focus: Option<crate::egui_shell::ui_kit::MethodReferenceDrillUp>,
    pub saved_defaults: Vec<AnalysisSpec>,
    pub last_resolved_banner: String,
    pub open_session_sheet_id: Option<String>,
    pub open_generation: u64,
    pub last_open_session_seq: u64,
    pub lin_draft_decimal_sep: Option<char>,
    pub lin_x_min_draft: String,
    pub lin_x_max_draft: String,
    pub lin_plot_min_draft: String,
    pub lin_plot_max_draft: String,
    pub lin_segments_draft: String,
    pub custom_title_draft: String,
    pub experimental_unit_draft: String,
    pub target_estimand_draft: String,
    pub desc_prev_normality_flags: Option<(bool, bool)>,
    pub numeric_field_errors: std::collections::BTreeMap<String, String>,
    pub two_group_more_methods_open: bool,
    pub two_group_advanced_open: bool,
    pub two_group_why_welch_open: bool,
    pub stat_more_post_hoc_open: bool,
    pub contingency_more_methods_open: bool,
    pub contingency_null_p0_as_percent: bool,
    pub desc_more_metrics_open: bool,
    pub cluster_advanced_open: bool,
    pub pca_advanced_open: bool,
    pub toggle_memory: StatsToggleMemory,
    pub(crate) dose_response_x_scale_cache: crate::egui_shell::fit_modal::DoseResponseXScaleCache,
    #[doc(hidden)]
    pub predicate_cache: StatsModalPredicateCache,
    /// Pending two-way grouped-table factor renames applied on OK/Apply (`I5.3`, `U11`).
    pub fac_pending_row_title: Option<(String, String)>,
    pub fac_pending_col_title: Option<(String, String)>,
    /// Persistent One-Way ANOVA transient state (pair filter, disclosures) for the delegating wrapper.
    pub anova: crate::egui_shell::stat_anova_modal::AnovaModalEguiState,
}

impl StatsModalsEguiState {
    /// Reset all progressive-disclosure flags to collapsed prior to applying active-specialist auto-open rules.
    pub(super) fn reset_disclosures(&mut self) {
        self.two_group_more_methods_open = false;
        self.two_group_why_welch_open = false;
        self.two_group_advanced_open = false;
        self.stat_more_post_hoc_open = false;
        self.contingency_more_methods_open = false;
        self.desc_more_metrics_open = false;
        self.cluster_advanced_open = false;
        self.pca_advanced_open = false;
    }

    /// Reset transient per-open-session disclosure and validation state when the dialog closes.
    pub(super) fn reset_closed_session(&mut self) {
        self.open_session_sheet_id = None;
        self.open_generation = self.open_generation.wrapping_add(1);
        self.lin_draft_decimal_sep = None;
        self.toggle_memory = StatsToggleMemory::default();
        self.method_reference_focus = None;
        self.numeric_field_errors.clear();
        self.fac_pending_row_title = None;
        self.fac_pending_col_title = None;
        self.contingency_null_p0_as_percent = false;
        self.reset_disclosures();
        self.anova.open_session_sheet_id = None;
        self.anova.numeric_field_errors.clear();
        self.anova.selected_pairs_filter.clear();
        self.anova.selected_pairs_cache = None;
        self.anova.more_post_hoc_open = false;
        self.anova.why_welch_open = false;
        self.anova.method_reference_focus = None;
    }

    /// Initialize disclosure open states for `kind` on modal open so active specialist selections
    /// are immediately visible while default new analyses open collapsed (`I5.6`).
    pub(super) fn init_disclosures_for_kind(&mut self, kind: &curvebook_doc::AnalysisKind, pcr_outcome_column: Option<usize>) {
        use curvebook_doc::{AnalysisKind, SurvivalAnalysisSpec};

        self.reset_disclosures();
        match kind {
            AnalysisKind::TwoGroupComparison(tg) => {
                self.two_group_more_methods_open = two_group::is_specialist_two_group_method(tg.method);
                self.two_group_advanced_open = two_group::count_two_group_advanced_modifications(tg) > 0;
                self.stat_more_post_hoc_open =
                    tg.method.is_one_sample() && two_group_robust::is_secondary_one_sample_multiplicity_method(tg.multiplicity.method);
            }
            AnalysisKind::Contingency(cg) => {
                self.contingency_more_methods_open = contingency::is_specialist_contingency_method(cg.method);
            }
            AnalysisKind::DescriptiveStats(d) => {
                self.desc_more_metrics_open = !d.normality_only && descriptive_outlier::count_descriptive_more_metrics_modifications(d) > 0;
            }
            AnalysisKind::Ancova(a) => self.stat_more_post_hoc_open = stat_params::is_secondary_stat_post_hoc_method(a.multiplicity.method),
            AnalysisKind::FactorialAnova(f) => self.stat_more_post_hoc_open = stat_params::is_secondary_stat_post_hoc_method(f.multiplicity.method),
            AnalysisKind::NestedComparison(n) => self.stat_more_post_hoc_open = stat_params::is_secondary_stat_post_hoc_method(n.multiplicity.method),
            AnalysisKind::MultipleRowTTests(m) => {
                self.stat_more_post_hoc_open = stat_params::is_secondary_stat_post_hoc_method(m.multiplicity.method)
            }
            AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier { multiplicity, .. }) => {
                self.stat_more_post_hoc_open = stat_params::is_secondary_stat_post_hoc_method(multiplicity.method);
            }
            AnalysisKind::Multivariate(mv) => {
                self.cluster_advanced_open = mv_design::count_clustering_advanced_modifications(mv) > 0;
                self.pca_advanced_open = mv_design::count_pca_advanced_modifications(mv, pcr_outcome_column) > 0;
            }
            _ => {}
        }
    }
}

/// Compatibility alias retained for untouched sibling modules.
pub type StatsModalFrameReport = ModalCaptureReport;
