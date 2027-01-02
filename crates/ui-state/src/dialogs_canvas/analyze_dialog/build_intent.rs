//! Analysis spec synthesis, duplicate detection, and command intent construction for [`AnalyzeDialogState`].

use curvebook_doc::{
    AnalysisKind, CorrelationMethod, MultivariateSpec, NonlinearFitSpec, OutlierSpec, ProjectDocument, SheetId, SurvivalAnalysisSpec, TableKind,
    TransformAnalysisSpec, VariableRole,
};
use curvebook_tools::ToolCommandIntent;
use serde_json::json;

use super::super::analysis_catalog::default_analysis_kind_for_table;
use super::candidates::same_analysis_family;
use super::{AnalyzeDialogState, AnalyzeDuplicateChoice};

impl AnalyzeDialogState {
    /// Resolve the effective correlation coefficient from the dialog state.
    #[must_use]
    pub const fn effective_corr_method(&self) -> CorrelationMethod {
        match self.corr_method {
            Some(method) => method,
            None if self.corr_spearman_rank => CorrelationMethod::Spearman,
            None => CorrelationMethod::Pearson,
        }
    }

    /// Synthesize the configured [`AnalysisKind`] from the currently selected catalog entry and
    /// variable/equation choices.
    #[must_use]
    pub fn build_analysis_kind(&self) -> Option<AnalysisKind> {
        let id = self.selected_entry_id.as_deref()?;
        let mut kind = default_analysis_kind_for_table(id, self.source_table_kind, self.source_is_matched)?;
        let response_col = self.variable_candidates.iter().find(|v| v.is_response).map(|v| v.col_index);
        let predictor_cols: Vec<usize> = self
            .variable_candidates
            .iter()
            .filter(|v| self.is_candidate_ticked(v) && !v.is_response && !matches!(v.role, VariableRole::Label))
            .map(|v| v.col_index)
            .collect();

        match &mut kind {
            AnalysisKind::OutlierDetection(out) => {
                *out = if self.outlier_method == "grubbs" {
                    OutlierSpec::Grubbs { alpha: self.outlier_alpha, iterative: self.outlier_iterative }
                } else {
                    OutlierSpec::Rout { fdr_q_percent: self.outlier_fdr_q_percent }
                };
            }
            AnalysisKind::DescriptiveStats(desc) => {
                desc.aggregation = self.descriptive_aggregation;
                if !desc.normality_only {
                    desc.custom_upper_percentile = self.descriptive_custom_upper_percentile;
                    desc.run_normality_battery = self.descriptive_run_normality_battery;
                    desc.visible_metrics = self.descriptive_visible_metrics;
                    desc.significant_digits = self.descriptive_significant_digits;
                }
                // Never persist `save_as_default = true` onto a newly created analysis spec (`N10-7`).
                desc.save_as_default = false;
            }
            AnalysisKind::TwoGroupComparison(tg) => {
                if let Some(ces) = self.compute_effect_sizes {
                    tg.compute_effect_sizes = ces;
                }
                if self.mv_group_column.is_some() {
                    tg.mv_group_column = self.mv_group_column;
                } else if self.source_table_kind == Some(TableKind::MultipleVariables) {
                    tg.mv_group_column = self
                        .variable_candidates
                        .iter()
                        .find(|v| self.is_candidate_ticked(v) && v.role == VariableRole::Categorical)
                        .map(|v| v.col_index);
                }
                if self.mv_response_column.is_some() {
                    tg.mv_response_column = self.mv_response_column;
                } else if self.source_table_kind == Some(TableKind::MultipleVariables) {
                    tg.mv_response_column = response_col.or_else(|| {
                        self.variable_candidates
                            .iter()
                            .rev()
                            .find(|v| self.is_candidate_ticked(v) && !matches!(v.role, VariableRole::Label | VariableRole::Categorical))
                            .map(|v| v.col_index)
                    });
                }
            }
            AnalysisKind::OneWayAnova(anova) => {
                if let Some(ces) = self.compute_effect_sizes {
                    anova.compute_effect_sizes = ces;
                }
            }
            AnalysisKind::Ancova(anc) => {
                if let Some(ces) = self.compute_effect_sizes {
                    anc.compute_effect_sizes = ces;
                }
                if self.source_table_kind == Some(TableKind::MultipleVariables) {
                    let Ok((chosen_group, chosen_resp, covs)) = self.resolve_mv_ancova_columns(response_col) else {
                        return None;
                    };
                    anc.group_column = chosen_group;
                    anc.response_column = chosen_resp;
                    anc.covariate_columns = covs;
                }
            }
            AnalysisKind::Contingency(cont) => {
                if let Some(m) = self.contingency_method {
                    cont.method = m;
                }
                if self.contingency_null_proportion.is_some() {
                    cont.null_proportion = self.contingency_null_proportion;
                }
                if self.contingency_expected_proportions.is_some() {
                    cont.expected_proportions.clone_from(&self.contingency_expected_proportions);
                }
            }
            AnalysisKind::NonlinearRegression(fit) => self.populate_nonlinear_kind(fit),
            AnalysisKind::GeneralizedLinearModel(glm) => self.populate_glm_kind(glm, response_col, &predictor_cols),
            AnalysisKind::Survival(surv) => self.populate_survival_kind(surv, response_col, &predictor_cols),
            AnalysisKind::FactorialAnova(fac) => {
                fac.set_three_way(self.factorial_three_way, true);
                fac.residual_covariance = self.factorial_residual_covariance;
                fac.ss_type = self.factorial_ss_type;
                fac.multiplicity.method = self.factorial_multiplicity;
                if let Some(ces) = self.compute_effect_sizes {
                    fac.compute_effect_sizes = ces;
                }
                if self.source_table_kind == Some(TableKind::MultipleVariables) {
                    let cat_cols: Vec<usize> = self
                        .variable_candidates
                        .iter()
                        .filter(|v| self.is_candidate_ticked(v) && v.role == VariableRole::Categorical)
                        .map(|v| v.col_index)
                        .collect();
                    let factor_limit = if fac.three_way { 3 } else { 2 };
                    if !cat_cols.is_empty() {
                        fac.multifactor_columns = cat_cols.into_iter().take(factor_limit).collect();
                    } else if !predictor_cols.is_empty() {
                        fac.multifactor_columns = predictor_cols;
                    }
                    fac.response_column = response_col;
                } else if !predictor_cols.is_empty() {
                    fac.multifactor_columns = predictor_cols;
                    fac.response_column = response_col;
                }
                fac.set_repeated_measures_design(self.factorial_repeated_measures, true);
            }
            AnalysisKind::Multivariate(MultivariateSpec::Clustering { k_means_k, distance, linkage, k_sweep_max, .. }) => {
                *k_means_k = self.cluster_k_means_k;
                *distance = self.cluster_distance;
                *linkage = self.cluster_linkage;
                *k_sweep_max = self.cluster_k_sweep_max;
            }
            AnalysisKind::Multivariate(MultivariateSpec::Pca { standardize, pcr_outcome_column, .. }) => {
                *standardize = self.pca_standardize;
                *pcr_outcome_column = if matches!(id, "stats.pcr" | "pcr") { self.mv_corr.pcr_outcome_column } else { None };
            }
            AnalysisKind::Multivariate(MultivariateSpec::CorrelationMatrix { method }) => {
                *method = self.effective_corr_method();
            }
            AnalysisKind::Multivariate(MultivariateSpec::MultipleImputation { imputations_m, response_column, predictor_columns, .. }) => {
                *imputations_m = self.imputation_m.max(1);
                *response_column = response_col;
                if !predictor_cols.is_empty() {
                    *predictor_columns = predictor_cols;
                }
            }
            AnalysisKind::Transform(TransformAnalysisSpec::Math { x_transform, y_transform, error_propagation, .. }) => {
                *x_transform = self.transform_x;
                *y_transform = self.transform_y;
                *error_propagation = self.transform_error_propagation;
            }
            AnalysisKind::Transform(TransformAnalysisSpec::RemoveBaseline { baseline_columns, operation, .. }) => {
                *baseline_columns = self.baseline_columns.clone();
                *operation = self.baseline_operation;
            }
            AnalysisKind::Transform(TransformAnalysisSpec::SelectAndTransform { filter_formula, target_archetype, .. }) => {
                *filter_formula = self.transform_formula.clone();
                *target_archetype = self.transform_target_archetype;
            }
            AnalysisKind::Transform(TransformAnalysisSpec::RandomSample { seed, sample_size, stratify_column, proportional_allocation }) => {
                if let Some(explicit_seed) = self.sample_seed {
                    *seed = explicit_seed;
                }
                *sample_size = self.sample_size.max(1);
                *stratify_column = self.sample_stratify_column;
                *proportional_allocation = self.sample_proportional;
            }
            AnalysisKind::BlandAltman(ba) => {
                if let Some((a, b)) = self.ticked_method_pair() {
                    (ba.column_a, ba.column_b) = (a, b);
                }
            }
            AnalysisKind::PassingBablok(pb) => {
                // Column 0 of an XY table is X, and Y data set `i` is column `i + 1`.
                let is_xy = self.source_table_kind == Some(TableKind::Xy);
                if let Some((x, y)) = self.ticked_method_pair() {
                    (pb.x_column, pb.y_column) = if is_xy { (x + 1, y + 1) } else { (x, y) };
                } else if let (true, &[y]) = (is_xy, self.selected_data_sets.as_slice()) {
                    (pb.x_column, pb.y_column) = (0, y + 1);
                }
            }
            AnalysisKind::PValueStack(ps) => {
                ps.method = self.pvalue_stack_method;
                ps.threshold = self.pvalue_stack_threshold;
                ps.column = self.pvalue_stack_column;
            }
            _ => {}
        }
        Some(kind)
    }

    /// The two methods to compare: the first two ticked columns that can hold measurements.
    fn ticked_method_pair(&self) -> Option<(usize, usize)> {
        let is_words = |col: usize| {
            self.variable_candidates.iter().any(|v| v.col_index == col && matches!(v.role, VariableRole::Label | VariableRole::Categorical))
        };
        let mut cols = self.selected_data_sets.iter().copied().filter(|&c| !is_words(c));
        Some((cols.next()?, cols.next()?))
    }

    fn populate_nonlinear_kind(&self, fit: &mut NonlinearFitSpec) {
        if !self.equation_id.trim().is_empty() {
            fit.equation_id = self.equation_id.trim().to_owned();
        }
        if self.custom_dsl.is_some() {
            fit.custom_dsl.clone_from(&self.custom_dsl);
        }
        fit.method = self.fit_method;
        fit.weighting = self.fit_weighting;
        if !self.parameter_rules.is_empty() {
            fit.parameter_rules.clone_from(&self.parameter_rules);
        }
        if !self.mv_x_columns.is_empty() {
            fit.mv_x_columns.clone_from(&self.mv_x_columns);
        }
        if self.mv_y_column.is_some() {
            fit.mv_y_column = self.mv_y_column;
        }
        if !self.mv_group_columns.is_empty() {
            fit.mv_group_columns.clone_from(&self.mv_group_columns);
        }
        if self.source_table_kind == Some(TableKind::MultipleVariables) && fit.mv_x_columns.is_empty() && fit.mv_y_column.is_none() {
            let numeric_cols: Vec<usize> = self
                .variable_candidates
                .iter()
                .filter(|v| self.is_candidate_ticked(v) && !matches!(v.role, VariableRole::Label | VariableRole::Categorical))
                .map(|v| v.col_index)
                .collect();
            if let (Some(&first), Some(&last)) = (numeric_cols.first(), numeric_cols.last())
                && numeric_cols.len() >= 2
            {
                fit.mv_x_columns = vec![first];
                fit.mv_y_column = Some(last);
            }
        }
    }

    fn populate_glm_kind(&self, glm: &mut curvebook_doc::GlmSpec, response_col: Option<usize>, predictor_cols: &[usize]) {
        glm.family = self.glm_family;
        glm.compute_vif = self.glm_compute_vif;
        if !self.glm_reference_levels.is_empty() {
            glm.reference_levels.clone_from(&self.glm_reference_levels);
        }
        let first_numeric = self
            .variable_candidates
            .iter()
            .find(|v| self.is_candidate_ticked(v) && !matches!(v.role, VariableRole::Label | VariableRole::Categorical))
            .map(|v| v.col_index);
        if let Some(resp) = self.explicit_response_column.or(response_col).or(first_numeric) {
            glm.response_column = resp;
            let preds: Vec<usize> = self
                .variable_candidates
                .iter()
                .filter(|v| self.is_candidate_ticked(v) && v.col_index != resp && !matches!(v.role, VariableRole::Label))
                .map(|v| v.col_index)
                .collect();
            if !preds.is_empty() {
                glm.predictor_columns = preds;
            }
        } else if !predictor_cols.is_empty() {
            glm.predictor_columns = predictor_cols.to_vec();
        }
    }

    fn populate_survival_kind(&self, surv: &mut SurvivalAnalysisSpec, response_col: Option<usize>, predictor_cols: &[usize]) {
        match surv {
            SurvivalAnalysisSpec::CoxProportionalHazards { time_column, status_column, predictor_columns, reference_levels, tie_method, .. } => {
                let numeric_cols: Vec<usize> = self
                    .variable_candidates
                    .iter()
                    .filter(|v| self.is_candidate_ticked(v) && !matches!(v.role, VariableRole::Label | VariableRole::Categorical))
                    .map(|v| v.col_index)
                    .collect();
                if let Some(tc) = self.cox_time_column.or_else(|| numeric_cols.first().copied()).or(response_col) {
                    *time_column = tc;
                }
                if let Some(sc) = self
                    .cox_status_column
                    .or_else(|| numeric_cols.iter().copied().find(|&c| c != *time_column))
                    .or_else(|| predictor_cols.first().copied())
                {
                    *status_column = sc;
                }
                if !self.cox_predictor_columns.is_empty() {
                    predictor_columns.clone_from(&self.cox_predictor_columns);
                } else {
                    let covs: Vec<usize> = self
                        .variable_candidates
                        .iter()
                        .filter(|v| {
                            self.is_candidate_ticked(v)
                                && !matches!(v.role, VariableRole::Label)
                                && v.col_index != *time_column
                                && v.col_index != *status_column
                        })
                        .map(|v| v.col_index)
                        .collect();
                    if !covs.is_empty() {
                        *predictor_columns = covs;
                    }
                }
                if !self.cox_reference_levels.is_empty() {
                    reference_levels.clone_from(&self.cox_reference_levels);
                }
                *tie_method = self.cox_tie_method;
            }
            SurvivalAnalysisSpec::KaplanMeier {
                log_rank_mantel_cox,
                gehan_breslow_wilcoxon,
                trend_test,
                multiplicity,
                mv_time_column,
                mv_status_column,
                mv_group_column,
                ..
            } => {
                *log_rank_mantel_cox = self.km_log_rank_mantel_cox;
                *gehan_breslow_wilcoxon = self.km_gehan_breslow_wilcoxon;
                *trend_test = self.km_trend_test;
                multiplicity.method = self.km_multiplicity_method;
                *mv_time_column = self.km_mv_time_column;
                *mv_status_column = self.km_mv_status_column;
                if self.mv_group_column.is_some() {
                    *mv_group_column = self.mv_group_column;
                }
            }
        }
    }

    /// Find existing result sheets on `doc` that already analyze the same source table using the
    /// same high-level analysis family (for the duplicate-analysis confirmation prompt).
    #[must_use]
    pub fn matching_existing_analyses(&self, doc: &ProjectDocument) -> Vec<SheetId> {
        let Some(src) = &self.source_sheet_id else {
            return Vec::new();
        };
        let Some(pending) = self.build_analysis_kind() else {
            return Vec::new();
        };
        doc.result_sheets
            .iter()
            .filter(|rs| rs.analysis.source_sheet_id.as_ref() == Some(src) && same_analysis_family(&rs.analysis.kind, &pending))
            .map(|rs| rs.id.clone())
            .collect()
    }

    /// Either return `Err(existing_ids)` to prompt `Modify existing` vs `Create new`, return
    /// `Err(vec![])` when the current selection is incomplete/invalid, or build an `analysis.run`
    /// [`ToolCommandIntent`].
    pub fn try_build_run_intent(&self, doc: &ProjectDocument) -> Result<ToolCommandIntent, Vec<SheetId>> {
        let matches = self.matching_existing_analyses(doc);
        if !matches.is_empty() {
            return Err(matches);
        }
        self.build_create_new_intent().ok_or_else(Vec::new)
    }

    /// Resolve a duplicate-analysis confirmation prompt into `analysis.updateParams` or `analysis.run`,
    /// preserving the existing `ResultSheet`'s parameters when `doc` is supplied (`CB-098`).
    #[must_use]
    pub fn resolve_duplicate_choice_for_doc(&self, doc: Option<&ProjectDocument>, choice: &AnalyzeDuplicateChoice) -> Option<ToolCommandIntent> {
        match choice {
            AnalyzeDuplicateChoice::ModifyExisting(result_sheet_id) => {
                if let Some(rs) = doc.and_then(|d| d.result_sheet(result_sheet_id)) {
                    return Some(ToolCommandIntent::new(
                        "analysis.updateParams",
                        json!({
                            "sheet_id": result_sheet_id.as_str(),
                            "kind": rs.analysis.kind,
                            "selected_data_sets": rs.analysis.selected_data_sets,
                        }),
                    ));
                }
                let kind = self.build_analysis_kind()?;
                Some(ToolCommandIntent::new(
                    "analysis.updateParams",
                    json!({
                        "sheet_id": result_sheet_id.as_str(),
                        "kind": kind,
                        "selected_data_sets": self.selected_data_sets,
                    }),
                ))
            }
            AnalyzeDuplicateChoice::CreateNew => self.build_create_new_intent(),
        }
    }

    /// Resolve a duplicate-analysis confirmation prompt into `analysis.updateParams` or `analysis.run`.
    #[must_use]
    pub fn resolve_duplicate_choice(&self, choice: &AnalyzeDuplicateChoice) -> Option<ToolCommandIntent> {
        self.resolve_duplicate_choice_for_doc(None, choice)
    }

    /// Build an unconditional `analysis.run` intent for creating a new result sheet.
    #[must_use]
    pub fn build_create_new_intent(&self) -> Option<ToolCommandIntent> {
        let src = self.source_sheet_id.as_ref()?;
        let mut kind = self.build_analysis_kind()?;
        if let AnalysisKind::Transform(TransformAnalysisSpec::RandomSample { ref mut seed, .. }) = kind
            && self.sample_seed.is_none()
        {
            *seed = curvebook_platform::random_js_safe_seed().ok()?;
        }
        Some(ToolCommandIntent::new(
            "analysis.run",
            json!({
                "source_sheet_id": src.as_str(),
                "selected_data_sets": self.selected_data_sets,
                "kind": kind,
            }),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use curvebook_doc::{DataSheet, MultipleVariablesTable, TableArchetype};

    #[test]
    fn cb_1935_switching_from_pcr_to_pca_clears_pcr_outcome_column() {
        let mv = MultipleVariablesTable::new(4, 5).expect("mv");
        let ds = DataSheet::new("mv-1", "MV", TableArchetype::MultipleVariables(mv)).expect("ds");
        let mut dlg = AnalyzeDialogState::default();
        dlg.open_for_data_sheet(&ds);
        dlg.select_catalog_entry("stats.pcr");
        dlg.toggle_pca_predictor(0);
        dlg.toggle_pca_predictor(1);
        dlg.select_pcr_outcome(3).expect("select outcome");
        assert_eq!(dlg.mv_corr.pcr_outcome_column, Some(3));

        // Switch to plain PCA: stale PCR outcome must be cleared and not emitted in AnalysisKind.
        dlg.select_catalog_entry("stats.pca");
        assert_eq!(dlg.mv_corr.pcr_outcome_column, None);
        let kind = dlg.build_analysis_kind().expect("pca kind");
        assert!(matches!(kind, AnalysisKind::Multivariate(MultivariateSpec::Pca { pcr_outcome_column: None, .. })));
    }

    #[test]
    fn method_comparisons_use_the_ticked_columns() {
        let mut mv = MultipleVariablesTable::new(4, 5).expect("mv");
        mv.variables[1].lock_role(VariableRole::Categorical);
        let ds = DataSheet::new("mv-1", "MV", TableArchetype::MultipleVariables(mv)).expect("ds");
        let mut dlg = AnalyzeDialogState::default();
        dlg.open_for_data_sheet(&ds);
        dlg.toggle_variable(0);
        dlg.select_catalog_entry("stats.bland_altman");
        let pair = |dlg: &AnalyzeDialogState| match dlg.build_analysis_kind() {
            Some(AnalysisKind::BlandAltman(ba)) => (ba.column_a, ba.column_b),
            Some(AnalysisKind::PassingBablok(pb)) => (pb.x_column, pb.y_column),
            other => panic!("unexpected {other:?}"),
        };
        assert_eq!(pair(&dlg), (2, 3), "column 0 is not ticked and column 1 holds words");
        dlg.select_catalog_entry("stats.passing_bablok");
        assert_eq!(pair(&dlg), (2, 3));

        // On an XY table Passing-Bablok counts X as column 0.
        let mut xy = AnalyzeDialogState { source_table_kind: Some(TableKind::Xy), selected_data_sets: vec![1, 2], ..Default::default() };
        xy.select_catalog_entry("stats.passing_bablok");
        assert_eq!(pair(&xy), (2, 3));
        xy.selected_data_sets = vec![1];
        assert_eq!(pair(&xy), (0, 2));
        xy.selected_data_sets = Vec::new();
        assert_eq!(pair(&xy), (0, 1));
    }

    #[test]
    fn leaving_pcr_restores_the_response_column_the_model_had_before() {
        let mv = MultipleVariablesTable::new(8, 4).expect("mv");
        let ds = DataSheet::new("mv-1", "MV", TableArchetype::MultipleVariables(mv)).expect("ds");
        let open = || {
            let mut dlg = AnalyzeDialogState::default();
            dlg.open_for_data_sheet(&ds);
            dlg
        };

        // The untouched default response is the same with and without a detour through PCR.
        for model in ["stats.multiple_regression", "stats.ancova"] {
            let mut direct = open();
            direct.select_catalog_entry(model);
            let mut detour = open();
            detour.select_catalog_entry("stats.pcr");
            detour.select_pcr_outcome(1).expect("pcr outcome");
            detour.select_catalog_entry(model);
            assert_eq!(detour.build_analysis_kind(), direct.build_analysis_kind(), "{model} after PCR");
        }

        // A response picked by the user survives the detour too.
        let mut dlg = open();
        dlg.select_catalog_entry("stats.multiple_regression");
        dlg.set_response_column(2);
        let before = dlg.build_analysis_kind();
        dlg.select_catalog_entry("stats.pcr");
        dlg.select_pcr_outcome(1).expect("pcr outcome");
        dlg.select_catalog_entry("stats.multiple_regression");
        assert_eq!(dlg.build_analysis_kind(), before);
    }

    #[test]
    fn grouped_table_lists_one_way_anova_and_opens_it_as_repeated_measures() {
        use curvebook_doc::{OneWayMethod, TableKind};

        let mut az = AnalyzeDialogState { source_table_kind: Some(TableKind::Grouped), ..Default::default() };
        assert!(az.compatible_entries().iter().any(|item| item.id == "stats.one_way_anova"));
        az.selected_entry_id = Some(String::from("stats.one_way_anova"));
        let kind = az.build_analysis_kind().expect("one-way kind");
        assert!(kind.is_compatible_with(TableKind::Grouped));
        assert!(matches!(&kind, AnalysisKind::OneWayAnova(s) if matches!(s.method, OneWayMethod::RepeatedMeasures)), "{kind:?}");

        az.source_table_kind = Some(TableKind::Column);
        let kind = az.build_analysis_kind().expect("one-way kind");
        assert!(matches!(&kind, AnalysisKind::OneWayAnova(s) if s.method == OneWayMethod::WelchAnova), "{kind:?}");
    }

    #[test]
    fn matched_column_table_opens_matched_tests_by_default() {
        use curvebook_doc::{ColumnDesignHint, ColumnTable, DataSheet, OneWayMethod, TableArchetype, TwoGroupMethod};

        for (hint, matched) in [(ColumnDesignHint::PairedRepeatedMeasures, true), (ColumnDesignHint::UnpairedReplicates, false)] {
            let sheet = DataSheet::new("d", "D", TableArchetype::Column(ColumnTable::new(hint, 3, 6).expect("table"))).expect("sheet");
            let mut az = AnalyzeDialogState::default();
            az.open_for_data_sheet(&sheet);
            az.select_catalog_entry("stats.one_way_anova");
            let Some(AnalysisKind::OneWayAnova(one_way)) = az.build_analysis_kind() else { panic!("one-way kind") };
            let expected = if matched { OneWayMethod::RepeatedMeasures } else { OneWayMethod::WelchAnova };
            assert_eq!(one_way.method, expected);
            az.select_catalog_entry("stats.two_group");
            let Some(AnalysisKind::TwoGroupComparison(two_group)) = az.build_analysis_kind() else { panic!("two-group kind") };
            assert_eq!(two_group.method, if matched { TwoGroupMethod::PairedT } else { TwoGroupMethod::WelchT });
        }
    }

    #[test]
    fn three_way_anova_is_offered_only_for_three_ticked_factors_or_four_columns() {
        use crate::modal_predicates::r_factorial_three_way_analyze_allowed;
        use curvebook_doc::{DataSheet, GroupedTable, MultipleVariablesTable, SubcolumnMode, TableArchetype, ThreeWayColumnGrouping};

        let mut doc = ProjectDocument::new("three-way").expect("doc");
        let mut mv = MultipleVariablesTable::new(5, 4).expect("table");
        let roles =
            [VariableRole::Categorical, VariableRole::Categorical, VariableRole::Categorical, VariableRole::Continuous, VariableRole::Continuous];
        for (variable, role) in mv.variables.iter_mut().zip(roles) {
            variable.role = role;
        }
        doc.add_data_sheet(DataSheet::new("mv", "MV", TableArchetype::MultipleVariables(mv)).expect("sheet")).expect("added");
        let mv_id = SheetId::new("mv");
        let offered = |ticked: &[usize]| r_factorial_three_way_analyze_allowed(&doc, Some(&mv_id), ticked).enabled;
        assert!(offered(&[]) && offered(&[0, 1, 2, 3]));
        assert!(!offered(&[0, 1, 3]) && !offered(&[0, 1, 3, 4]), "the response and other numbers are not factors");

        for (columns, ticked) in [(4, true), (3, false)] {
            let mut grouped = GroupedTable::new(SubcolumnMode::RawReplicates(2), columns, 2).expect("table");
            grouped.three_way_grouping = Some(ThreeWayColumnGrouping {
                factor_1_name: String::from("Drug"),
                factor_1_levels: [String::from("a"), String::from("b")],
                factor_2_name: String::from("Dose"),
                factor_2_levels: [String::from("c"), String::from("d")],
            });
            let mut az = AnalyzeDialogState::default();
            az.open_for_data_sheet(&DataSheet::new("g", "G", TableArchetype::Grouped(grouped)).expect("sheet"));
            assert_eq!(az.factorial_three_way, ticked, "{columns} columns");
        }
    }

    #[test]
    fn xy_multivariate_entries_use_x_zero_and_translate_selections() {
        use curvebook_doc::{SubcolumnMode, XyTable};

        let mut xy = XyTable::new(SubcolumnMode::Single, 2, 4).expect("xy");
        xy.x_title = String::from("Dose");
        xy.data_sets[0].title = String::from("WT");
        xy.data_sets[1].title = String::from("KO");
        let ds = DataSheet::new("xy-mv", "XY", TableArchetype::Xy(xy)).expect("ds");

        let mut az = AnalyzeDialogState::default();
        az.open_for_data_sheet(&ds);
        assert!(!az.selected_entry_uses_xy_x_zero());
        // Select Y0 ("WT") while on a Y=0 entry, then switch to Correlation Matrix (X=0).
        az.selected_data_sets = vec![0];
        az.select_catalog_entry("stats.corr_matrix");
        assert!(az.selected_entry_uses_xy_x_zero());
        assert_eq!(az.selected_data_sets, vec![1], "WT must shift from Y=0 index 0 to X=0 index 1");

        // Switching between X=0 Multivariate entries preserves indices verbatim (including X = 0).
        az.selected_data_sets = vec![0, 1];
        az.select_catalog_entry("stats.pca");
        assert!(az.selected_entry_uses_xy_x_zero());
        assert_eq!(az.selected_data_sets, vec![0, 1]);
        let intent = az.build_create_new_intent().expect("pca run intent");
        assert_eq!(intent.params["selected_data_sets"], json!([0, 1]));

        // Switching back to a Y=0 entry drops X (0) and shifts Y indices back down by 1.
        az.select_catalog_entry("fit.nonlinear");
        assert!(!az.selected_entry_uses_xy_x_zero());
        assert_eq!(az.selected_data_sets, vec![0]);
    }
}
