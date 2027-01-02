//! Edit-parameters session lifecycle, sub-method synchronization, and analyzed-column resolution.

use curvebook_doc::{
    AnalysisKind, AnalysisSpec, MultiplicityMethod, MultivariateSpec, OneWayMethod, OutlierSpec, ProjectDocument, RepeatedMeasuresDesign,
    ResultSheet, SheetId, SurvivalAnalysisSpec, TwoGroupMethod,
};

use crate::error::UiError;

use super::EditAnalysisParametersState;
use super::submethod_memory::{two_group_is_gaussian, two_group_is_paired};

impl EditAnalysisParametersState {
    pub(super) fn mutate_kind_remembering_submethods(&mut self, mutate: impl FnOnce(&mut Self, &mut AnalysisKind)) {
        let Some(mut spec) = self.draft.take() else {
            return;
        };
        self.remember_submethods_from_kind(&spec.kind);
        let mut updated = spec.kind.clone();
        mutate(self, &mut updated);
        spec.update_kind(updated);
        self.draft = Some(spec);
        self.sync_rule_flags_from_kind();
    }
    pub(in crate::dialogs_canvas) fn try_update_draft_kind(
        &mut self,
        mutate: impl FnOnce(&mut AnalysisKind) -> Result<bool, UiError>,
    ) -> Result<bool, UiError> {
        let Some(spec) = &mut self.draft else {
            return Ok(false);
        };
        let mut updated = spec.kind.clone();
        let changed = mutate(&mut updated)?;
        if changed {
            spec.update_kind(updated);
        }
        Ok(changed)
    }

    pub fn update_draft_kind(&mut self, mutate: impl FnOnce(&mut AnalysisKind) -> bool) {
        if let Some(spec) = &mut self.draft {
            let mut updated = spec.kind.clone();
            if mutate(&mut updated) {
                spec.update_kind(updated);
            }
        }
    }

    /// Toggle a MV predictor column for PCA/PCR while maintaining disjoint PCR outcome selection.
    pub fn toggle_pca_predictor(&mut self, col: usize) {
        self.mv_corr.toggle_pca_predictor(col);
        if let Some(spec) = &mut self.draft {
            spec.selected_data_sets.clone_from(&self.mv_corr.pca_predictors);
            if let AnalysisKind::Multivariate(MultivariateSpec::Pca { pcr_outcome_column, .. }) = &mut spec.kind {
                *pcr_outcome_column = self.mv_corr.pcr_outcome_column;
            }
        }
    }

    /// Select (or toggle off) the disjoint PCR outcome column with R10 predictor leakage guard.
    pub fn select_pcr_outcome(&mut self, col: usize) -> Result<(), UiError> {
        let next = self.mv_corr.select_pcr_outcome(col, false)?;
        self.set_draft_pcr_outcome(next);
        Ok(())
    }

    /// Reset dialog state and open Change Analysis Parameters for an existing `ResultSheet` (`RV-79`).
    pub fn open_for_result(&mut self, result: &ResultSheet) {
        self.open_from_spec(result.id.clone(), result.analysis.clone(), false, None);
    }

    /// Reset dialog state and stage an uncommitted first-run `AnalysisSpec` (`R20.20`).
    ///
    /// On `OK`, `commit_intent` emits `analysis.run` rather than `analysis.updateParams`; on `Cancel`,
    /// closing discards this draft without mutating the project document.
    pub fn open_for_pending_create(&mut self, spec: AnalysisSpec, pending_extract: Option<(SheetId, String)>) {
        let id = spec.id.clone();
        self.open_from_spec(id, spec, true, pending_extract);
    }

    /// Clear transient draft and pending-create state when dismissing the modal.
    pub fn clear_session(&mut self) {
        let seq = self.open_session_seq;
        *self = Self::default();
        self.open_session_seq = seq;
    }

    fn open_from_spec(&mut self, sheet_id: SheetId, spec: AnalysisSpec, pending_create: bool, pending_extract: Option<(SheetId, String)>) {
        let next_seq = self.open_session_seq.wrapping_add(1);
        *self = Self::default();
        self.open_session_seq = next_seq;
        self.result_sheet_id = Some(sheet_id);
        self.title_was_custom = spec.custom_title.is_some();
        self.pending_create = pending_create;
        self.pending_extract = pending_extract;
        self.control_column = if uses_level_indexed_multiplicity(&spec) { 0 } else { spec.selected_data_sets.first().copied().unwrap_or(0) };
        if let AnalysisKind::Multivariate(MultivariateSpec::Pca { pcr_outcome_column, .. }) = &spec.kind {
            self.mv_corr.sync_from_pca(&spec.selected_data_sets, *pcr_outcome_column);
        }
        self.draft = Some(spec);
        self.sync_rule_flags_from_kind();
        if let Some(spec_ref) = &self.draft {
            match &spec_ref.kind {
                AnalysisKind::Contingency(cg) => {
                    self.contingency_odds_ratio_checked = cg.compute_odds_and_risk_ratios;
                    self.contingency_relative_risk_checked = cg.compute_odds_and_risk_ratios;
                }
                AnalysisKind::TwoGroupComparison(two) => {
                    self.synced_equivalence_reason = two.equivalence.as_ref().map(|eq| eq.reason.clone());
                }
                AnalysisKind::NonlinearRegression(nl) => {
                    self.diag_qq_plot = nl.normality_of_residuals;
                    self.diag_residuals_plot = nl.emit_residuals_tab;
                    self.diag_homoscedasticity = nl.homoscedasticity_test;
                    self.synced_diag_qq = Some(nl.normality_of_residuals);
                    self.synced_diag_residuals = Some(nl.emit_residuals_tab);
                    self.synced_diag_homoscedasticity = Some(nl.homoscedasticity_test);
                }
                AnalysisKind::GeneralizedLinearModel(glm) => {
                    self.diag_influence_leverage = glm.compute_vif;
                    self.synced_diag_influence = Some(glm.compute_vif);
                }
                _ => {}
            }
        }
    }

    /// Capture compatible sub-method selections before a design/Gaussian toggle (`RV-76`, `RV-78`).
    pub fn remember_submethods_from_kind(&mut self, kind: &AnalysisKind) {
        match kind {
            AnalysisKind::OneWayAnova(spec) => {
                match spec.method {
                    OneWayMethod::OrdinaryAnova
                    | OneWayMethod::WelchAnova
                    | OneWayMethod::BrownForsytheAndWelch
                    | OneWayMethod::LognormalOrdinary
                    | OneWayMethod::LognormalWelch
                    | OneWayMethod::LognormalWelchBf
                    | OneWayMethod::TrimmedMeansAnova => {
                        self.saved_one_way_param_unpaired = spec.method;
                    }
                    OneWayMethod::RepeatedMeasures => {
                        self.saved_rm_geisser_greenhouse = spec.sphericity_correction == curvebook_doc::RmSphericityCorrection::GreenhouseGeisser;
                        self.saved_one_way_rm_lognormal = false;
                    }
                    OneWayMethod::LognormalRepeatedMeasures => {
                        self.saved_rm_geisser_greenhouse = spec.sphericity_correction == curvebook_doc::RmSphericityCorrection::GreenhouseGeisser;
                        self.saved_one_way_rm_lognormal = true;
                    }
                    OneWayMethod::KruskalWallis | OneWayMethod::Friedman => {}
                }
                if spec.multiplicity.method != MultiplicityMethod::DunnRankSum && spec.multiplicity.selected_pairs.is_none() {
                    self.saved_one_way_param_posthoc = spec.multiplicity.method;
                    self.saved_one_way_param_control_column = spec.multiplicity.effective_control_column();
                }
            }
            AnalysisKind::FactorialAnova(spec) => {
                if spec.has_repeated_measures() {
                    if spec.repeated_measures != RepeatedMeasuresDesign::None {
                        self.saved_factorial_rm_design = Some(spec.repeated_measures);
                    }
                    if spec.three_way
                        && let Some(flags) = spec.three_way_rm_factors
                        && flags.iter().any(|&v| v)
                    {
                        self.saved_factorial_three_way_rm_factors = Some(flags);
                    }
                    self.saved_factorial_sphericity = Some(spec.sphericity_correction);
                }
            }
            AnalysisKind::TwoGroupComparison(spec) => self.two_group_memory.remember(spec.method),
            AnalysisKind::OutlierDetection(spec) => match spec {
                OutlierSpec::Rout { fdr_q_percent } => self.saved_outlier_rout_q = *fdr_q_percent,
                OutlierSpec::Grubbs { alpha, iterative } => {
                    self.saved_outlier_grubbs_alpha = *alpha;
                    self.saved_outlier_grubbs_iterative = *iterative;
                }
            },
            _ => {}
        }
    }

    /// Synchronize predicate flags (`assume_gaussian`, `paired_or_matched`, etc.) from `draft.kind`.
    pub fn sync_rule_flags_from_kind(&mut self) {
        let Some(kind) = self.draft.as_ref().map(|s| s.kind.clone()) else {
            return;
        };
        self.remember_submethods_from_kind(&kind);
        match &kind {
            AnalysisKind::OneWayAnova(spec) => {
                self.assume_gaussian = !matches!(spec.method, OneWayMethod::KruskalWallis | OneWayMethod::Friedman);
                self.paired_or_matched =
                    matches!(spec.method, OneWayMethod::RepeatedMeasures | OneWayMethod::LognormalRepeatedMeasures | OneWayMethod::Friedman);
                self.sync_dunnett_control(&spec.multiplicity);
            }
            AnalysisKind::FactorialAnova(spec) => {
                self.assume_gaussian = true;
                self.paired_or_matched = spec.repeated_measures != RepeatedMeasuresDesign::None
                    || (spec.three_way && spec.three_way_rm_factors.is_some_and(|flags| flags.iter().any(|&v| v)));
                self.sync_dunnett_control(&spec.multiplicity);
            }
            AnalysisKind::Ancova(spec) => {
                self.assume_gaussian = true;
                self.paired_or_matched = false;
                self.sync_dunnett_control(&spec.multiplicity);
            }
            AnalysisKind::TwoGroupComparison(spec) => {
                self.assume_gaussian = two_group_is_gaussian(spec.method);
                self.paired_or_matched = two_group_is_paired(spec.method);
                self.welch_correction = matches!(spec.method, TwoGroupMethod::WelchT | TwoGroupMethod::LognormalWelchT);
                if !crate::modal_predicates::r4_two_group_graph_differences(spec.method).enabled {
                    self.graph_differences = false;
                }
                if !crate::modal_predicates::r4_two_group_nonparametric_options(spec.method).enabled {
                    self.graph_ranks = false;
                }
            }
            AnalysisKind::Contingency(cg) => {
                self.contingency_odds_ratio_checked = cg.compute_odds_and_risk_ratios;
                self.contingency_relative_risk_checked = cg.compute_odds_and_risk_ratios;
            }
            AnalysisKind::Multivariate(MultivariateSpec::Pca { pcr_outcome_column, .. }) => {
                let preds = self.draft.as_ref().map(|d| d.selected_data_sets.as_slice()).unwrap_or(&[]);
                self.mv_corr.sync_from_pca(preds, *pcr_outcome_column);
            }
            _ => {}
        }
    }

    fn sync_dunnett_control(&mut self, mult: &curvebook_doc::MultiplicitySpec) {
        if let Some(control_column) = mult.effective_control_column() {
            self.compare_against_control = true;
            self.control_column = control_column;
        } else {
            self.compare_against_control = false;
            if let Some(spec) = &self.draft
                && !uses_level_indexed_multiplicity(spec)
                && !spec.selected_data_sets.is_empty()
                && !spec.selected_data_sets.contains(&self.control_column)
                && let Some(&first) = spec.selected_data_sets.first()
            {
                self.control_column = first;
            }
        }
    }

    /// Return the zero-based group/level/column indices eligible for control and planned-pair selection (`CB-099`).
    #[must_use]
    pub fn effective_analyzed_columns(&self, doc: &ProjectDocument) -> Vec<usize> {
        let Some(spec) = self.draft.as_ref() else {
            return Vec::new();
        };
        if let Some(indices) = multiplicity_group_indices(doc, spec) {
            return indices;
        }
        let (_, total_cols, _) = crate::modal_predicates::source_table_shape(doc, spec.source_sheet_id.as_ref());
        let restrict_by_selected = matches!(
            spec.kind,
            AnalysisKind::OneWayAnova(_) | AnalysisKind::NestedComparison(_) | AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier { .. })
        );
        if restrict_by_selected && !spec.selected_data_sets.is_empty() {
            let mut cols: Vec<usize> = spec.selected_data_sets.iter().copied().filter(|&c| total_cols == 0 || c < total_cols).collect();
            cols.sort_unstable();
            cols.dedup();
            return cols;
        }
        (0..total_cols).collect()
    }

    /// Validate that any active Dunnett / control-column multiplicity setting points to an analyzed
    /// column or factor level on the source table (`CB-099`).
    #[must_use]
    pub fn dunnett_control_error(&self, doc: &ProjectDocument) -> Option<String> {
        let spec = self.draft.as_ref()?;
        let mult = match &spec.kind {
            AnalysisKind::OneWayAnova(a) => &a.multiplicity,
            AnalysisKind::FactorialAnova(f) => &f.multiplicity,
            AnalysisKind::Ancova(a) => &a.multiplicity,
            AnalysisKind::NestedComparison(n) => &n.multiplicity,
            AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier { multiplicity, .. }) => multiplicity,
            _ => return None,
        };
        let ctrl = mult.effective_control_column()?;
        if let Some(valid) = multiplicity_group_indices(doc, spec) {
            if !valid.is_empty() && !valid.contains(&ctrl) {
                return Some(match &spec.kind {
                    AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier { .. }) => {
                        format!("Control cohort {} is out of range for the source table.", ctrl + 1)
                    }
                    _ => format!("Control level {} is out of range for the analyzed factor.", ctrl + 1),
                });
            }
            return None;
        }
        if matches!(
            spec.kind,
            AnalysisKind::OneWayAnova(_) | AnalysisKind::NestedComparison(_) | AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier { .. })
        ) {
            let (_, total_cols, _) = crate::modal_predicates::source_table_shape(doc, spec.source_sheet_id.as_ref());
            if !spec.selected_data_sets.is_empty() && !spec.selected_data_sets.contains(&ctrl) {
                return Some(format!("Control column {} is not among the analyzed columns.", ctrl + 1));
            }
            if total_cols > 0 && ctrl >= total_cols {
                return Some(format!("Control column {} is out of range for the source table.", ctrl + 1));
            }
        }
        None
    }
}

/// Whether `spec`'s `multiplicity.control_column` and `selected_pairs` index factor levels or
/// selection-ordered groups rather than raw table columns in `spec.selected_data_sets`.
fn uses_level_indexed_multiplicity(spec: &AnalysisSpec) -> bool {
    match &spec.kind {
        AnalysisKind::Ancova(_) => true,
        AnalysisKind::FactorialAnova(fac) => {
            !fac.multifactor_columns.is_empty() || fac.three_way || fac.control_factor.or(fac.all_pairs_factor) == Some(0)
        }
        AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier { mv_group_column, mv_group_columns, .. }) => {
            mv_group_column.is_some() || !mv_group_columns.is_empty() || !spec.level_numbering.is_empty()
        }
        _ => false,
    }
}

fn multiplicity_group_indices(doc: &ProjectDocument, spec: &AnalysisSpec) -> Option<Vec<usize>> {
    if let Some(cohort_count) = mv_km_cohort_count(doc, spec) {
        return Some((0..cohort_count).collect());
    }
    let ds = spec.source_sheet_id.as_ref().and_then(|id| doc.resolve_source_data_sheet(id))?;
    match (&spec.kind, &ds.archetype) {
        (AnalysisKind::Ancova(anc), curvebook_doc::TableArchetype::MultipleVariables(mv)) => {
            if let Some(numbering) = spec.level_numbering.first().filter(|n| n.columns == [anc.group_column] && !n.levels.is_empty()) {
                return Some((0..numbering.levels.len()).collect());
            }
            let n = mv.variables.get(anc.group_column).map_or(0, |v| v.ordered_levels().len());
            Some((0..n).collect())
        }
        (AnalysisKind::Ancova(_), curvebook_doc::TableArchetype::Xy(xy)) => {
            let count = if spec.selected_data_sets.is_empty() {
                xy.data_sets.len()
            } else {
                spec.selected_data_sets.iter().filter(|&&c| c < xy.data_sets.len()).count()
            };
            Some((0..count).collect())
        }
        (AnalysisKind::FactorialAnova(fac), curvebook_doc::TableArchetype::MultipleVariables(mv)) if !fac.multifactor_columns.is_empty() => {
            let factor = fac.control_factor.or(fac.all_pairs_factor).filter(|&f| f < fac.multifactor_columns.len()).unwrap_or(0);
            let col = *fac.multifactor_columns.get(factor)?;
            if let Some(numbering) = spec.level_numbering.iter().find(|n| n.columns == [col] && !n.levels.is_empty()) {
                return Some((0..numbering.levels.len()).collect());
            }
            let n = mv.variables.get(col).map_or(0, |v| v.ordered_levels_with(&v.level_order).len());
            Some((0..n).collect())
        }
        (AnalysisKind::FactorialAnova(fac), curvebook_doc::TableArchetype::Grouped(g)) => {
            if fac.three_way {
                let factor = fac.control_factor.or(fac.all_pairs_factor).filter(|&f| f < 3).unwrap_or(0);
                let count = if factor == 2 { g.row_count() } else { 2 };
                Some((0..count).collect())
            } else {
                let factor = fac.control_factor.or(fac.all_pairs_factor).filter(|&f| f < 2).unwrap_or(1);
                if factor == 0 {
                    Some((0..g.row_count()).collect())
                } else if spec.selected_data_sets.is_empty() {
                    Some((0..g.data_sets.len()).collect())
                } else {
                    let mut cols: Vec<usize> = spec.selected_data_sets.iter().copied().filter(|&c| c < g.data_sets.len()).collect();
                    cols.sort_unstable();
                    cols.dedup();
                    Some(cols)
                }
            }
        }
        _ => None,
    }
}

fn mv_km_cohort_count(doc: &ProjectDocument, spec: &AnalysisSpec) -> Option<usize> {
    let AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier { mv_group_column, mv_group_columns, .. }) = &spec.kind else {
        return None;
    };
    let ds = spec.source_sheet_id.as_ref().and_then(|id| doc.resolve_source_data_sheet(id))?;
    let curvebook_doc::TableArchetype::MultipleVariables(mv) = &ds.archetype else {
        return None;
    };
    let group_cols: Vec<usize> = if !mv_group_columns.is_empty() {
        mv_group_columns.clone()
    } else if let Some(gc) = mv_group_column {
        vec![*gc]
    } else {
        return None;
    };
    if let Some(numbering) = spec.level_numbering.first()
        && numbering.columns == group_cols
        && !numbering.levels.is_empty()
    {
        return Some(numbering.levels.len());
    }
    let mut product = 1usize;
    for col in group_cols {
        let var = mv.variables.get(col)?;
        let n = var.ordered_levels().len();
        product = product.saturating_mul(n.max(1));
    }
    Some(product)
}

#[cfg(test)]
mod tests {
    use super::*;
    use curvebook_doc::{
        AncovaSpec, Cell, DataSheet, FactorialAnovaSpec, GroupedTable, MultipleVariablesTable, SubcolumnMode, TableArchetype, VariableRole, XyTable,
    };

    #[test]
    fn level_indexed_multiplicity_never_seeds_or_validates_as_table_columns() {
        let mut doc = ProjectDocument::new("LevelIdx").expect("doc");
        let mut mv = MultipleVariablesTable::new(5, 4).expect("mv");
        mv.variables[0].title = String::from("Batch");
        mv.variables[1].title = String::from("Group");
        mv.variables[1].role = VariableRole::Categorical;
        mv.variables[2].title = String::from("Cov");
        mv.variables[3].title = String::from("Y");
        mv.variables[4].title = String::from("Extra");
        for (r, lvl) in ["WT", "WT", "KO", "KO"].into_iter().enumerate() {
            mv.variables[1].cells[r] = Cell::text(lvl);
            mv.variables[2].cells[r] = Cell::number((r + 1) as f64);
            mv.variables[3].cells[r] = Cell::number((r + 10) as f64);
        }
        doc.add_data_sheet(DataSheet::new("mv-1", "MV", TableArchetype::MultipleVariables(mv)).expect("ds")).expect("add");

        // 1. MV ANCOVA: selected_data_sets = [2, 3, 4], group_column = 1 (2 levels: WT, KO).
        let mut anc_spec = AnalysisSpec::new(
            "res-anc",
            "mv-1",
            AnalysisKind::Ancova(AncovaSpec { response_column: 3, group_column: 1, covariate_columns: vec![2], ..AncovaSpec::default() }),
        )
        .expect("anc spec");
        anc_spec.selected_data_sets = vec![2, 3, 4];
        let mut ep = EditAnalysisParametersState::default();
        ep.open_for_pending_create(anc_spec, None);
        assert_eq!(ep.control_column, 0, "MV ANCOVA must not seed control_column from selected_data_sets[0]");
        assert_eq!(ep.effective_analyzed_columns(&doc), vec![0, 1]);
        ep.set_compare_against_control(true);
        assert_eq!(ep.dunnett_control_error(&doc), None);
        ep.set_control_column(2);
        assert!(ep.dunnett_control_error(&doc).is_some(), "out-of-range ANCOVA level index must report error");

        // 2. MV Factorial ANOVA: 2-level factor with non-zero selected_data_sets.
        let mut fac_spec = AnalysisSpec::new(
            "res-fac",
            "mv-1",
            AnalysisKind::FactorialAnova(FactorialAnovaSpec {
                response_column: Some(3),
                multifactor_columns: vec![1],
                ..FactorialAnovaSpec::default()
            }),
        )
        .expect("fac spec");
        fac_spec.selected_data_sets = vec![2, 3];
        ep.open_for_pending_create(fac_spec, None);
        assert_eq!(ep.control_column, 0);
        assert_eq!(ep.effective_analyzed_columns(&doc), vec![0, 1]);
        ep.set_compare_against_control(true);
        assert_eq!(ep.dunnett_control_error(&doc), None);
        ep.set_control_column(2);
        assert!(ep.dunnett_control_error(&doc).is_some());

        // 3. Grouped 2-way row-factor Factorial ANOVA: 2 rows, 4 columns, selected_data_sets = [2, 3].
        let grp = GroupedTable::new(SubcolumnMode::RawReplicates(2), 4, 2).expect("grp");
        doc.add_data_sheet(DataSheet::new("g-1", "G", TableArchetype::Grouped(grp)).expect("ds")).expect("add");
        let mut grp_fac = AnalysisSpec::new(
            "res-gfac",
            "g-1",
            AnalysisKind::FactorialAnova(FactorialAnovaSpec { control_factor: Some(0), ..FactorialAnovaSpec::default() }),
        )
        .expect("gfac");
        grp_fac.selected_data_sets = vec![2, 3];
        ep.open_for_pending_create(grp_fac, None);
        assert_eq!(ep.control_column, 0);
        assert_eq!(ep.effective_analyzed_columns(&doc), vec![0, 1]);

        // 4. XY ANCOVA with subset selected_data_sets = [1, 3] -> groups are 0..2, not [1, 3].
        let xy = XyTable::new(SubcolumnMode::Single, 4, 3).expect("xy");
        doc.add_data_sheet(DataSheet::new("xy-1", "XY", TableArchetype::Xy(xy)).expect("ds")).expect("add");
        let mut xy_anc = AnalysisSpec::new("res-xyanc", "xy-1", AnalysisKind::Ancova(AncovaSpec::default())).expect("xyanc");
        xy_anc.selected_data_sets = vec![1, 3];
        ep.open_for_pending_create(xy_anc, None);
        assert_eq!(ep.control_column, 0);
        assert_eq!(ep.effective_analyzed_columns(&doc), vec![0, 1]);

        // 5. Grouped 2-way with control_factor = Some(1) and stale all_pairs_factor = Some(0) on
        // selected_data_sets = [2, 3]: control_factor takes precedence (column factor), so
        // open_from_spec must seed from selected_data_sets ([2, 3]) matching validation.
        let mut grp_col_fac = AnalysisSpec::new(
            "res-gfac-col",
            "g-1",
            AnalysisKind::FactorialAnova(FactorialAnovaSpec { control_factor: Some(1), all_pairs_factor: Some(0), ..FactorialAnovaSpec::default() }),
        )
        .expect("gfac col");
        grp_col_fac.selected_data_sets = vec![2, 3];
        ep.open_for_pending_create(grp_col_fac, None);
        assert_eq!(ep.control_column, 2, "column-factor Grouped 2-way must seed control_column from selected_data_sets[0]");
        assert_eq!(ep.effective_analyzed_columns(&doc), vec![2, 3]);
        ep.set_compare_against_control(true);
        assert_eq!(ep.dunnett_control_error(&doc), None);
        ep.set_control_column(0);
        assert!(ep.dunnett_control_error(&doc).is_some(), "unselected column 0 must fail validation");
    }
}
