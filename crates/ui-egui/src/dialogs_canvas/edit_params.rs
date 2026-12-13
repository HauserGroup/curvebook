//! `Change Analysis Parameters...` (`Cmd+Shift+P`) dialog state machine and live preview diffing.

use curvebook_doc::{
    AnalysisKind, AnalysisSpec, CellValue, ColumnTable, DataSheet, DiagnosticPlotKind, GraphKind, MixedModelDfMethod, MultiplicityMethod,
    MultivariateSpec, OneWayMethod, OutlierSpec, PValueFormat, ProjectDocument, RepeatedMeasuresDesign, ResidualCovariance, ResultSheet, SheetId,
    SurvivalAnalysisSpec, TwoGroupMethod,
};

use curvebook_tools::ToolCommandIntent;
use serde::{Deserialize, Serialize};
use serde_json::json;

use super::analyze_dialog::{VariableRoleFilter, default_one_way_param_unpaired, default_outlier_alpha, default_outlier_fdr_q};
use crate::error::UiError;

pub(super) const fn default_tg_param_unpaired() -> TwoGroupMethod {
    TwoGroupMethod::UnpairedT
}

pub(super) const fn default_tg_param_paired() -> TwoGroupMethod {
    TwoGroupMethod::PairedT
}

pub(super) const fn default_tg_nonparam_unpaired() -> TwoGroupMethod {
    TwoGroupMethod::MannWhitneyU
}

pub(super) const fn default_tg_nonparam_paired() -> TwoGroupMethod {
    TwoGroupMethod::WilcoxonSignedRank
}

const fn default_one_way_param_posthoc() -> MultiplicityMethod {
    MultiplicityMethod::TukeyHsd
}

/// Preserves each quadrant's last chosen [`TwoGroupMethod`] across Gaussian / paired toggles (`RV-76`, `RV-78`).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct TwoGroupSubmethodMemory {
    #[serde(default = "default_tg_param_unpaired")]
    pub saved_two_group_param_unpaired: TwoGroupMethod,
    #[serde(default = "default_tg_param_paired")]
    pub saved_two_group_param_paired: TwoGroupMethod,
    #[serde(default = "default_tg_nonparam_unpaired")]
    pub saved_two_group_nonparam_unpaired: TwoGroupMethod,
    #[serde(default = "default_tg_nonparam_paired")]
    pub saved_two_group_nonparam_paired: TwoGroupMethod,
    #[serde(default)]
    pub saved_one_sample_ratio: bool,
}

impl Default for TwoGroupSubmethodMemory {
    fn default() -> Self {
        Self {
            saved_two_group_param_unpaired: default_tg_param_unpaired(),
            saved_two_group_param_paired: default_tg_param_paired(),
            saved_two_group_nonparam_unpaired: default_tg_nonparam_unpaired(),
            saved_two_group_nonparam_paired: default_tg_nonparam_paired(),
            saved_one_sample_ratio: false,
        }
    }
}

impl TwoGroupSubmethodMemory {
    pub fn remember(&mut self, method: TwoGroupMethod) {
        match method {
            TwoGroupMethod::UnpairedT | TwoGroupMethod::WelchT | TwoGroupMethod::LognormalUnpairedT | TwoGroupMethod::LognormalWelchT => {
                self.saved_two_group_param_unpaired = method;
            }
            TwoGroupMethod::PairedT | TwoGroupMethod::RatioPairedT => {
                self.saved_two_group_param_paired = method;
            }
            TwoGroupMethod::MannWhitneyU | TwoGroupMethod::BrunnerMunzel | TwoGroupMethod::KolmogorovSmirnov | TwoGroupMethod::ShiftFunction => {
                self.saved_two_group_nonparam_unpaired = method;
            }
            TwoGroupMethod::WilcoxonSignedRank | TwoGroupMethod::PairedSignTest => {
                self.saved_two_group_nonparam_paired = method;
            }
            TwoGroupMethod::OneSampleT { .. } => {
                self.saved_one_sample_ratio = false;
            }
            TwoGroupMethod::OneSampleRatioT { .. } => {
                self.saved_one_sample_ratio = true;
            }
            TwoGroupMethod::OneSampleWilcoxon { .. } | TwoGroupMethod::YuenT | TwoGroupMethod::PairedYuenT => {}
        }
    }

    #[must_use]
    pub const fn resolve(&self, assume_gaussian: bool, paired: bool, current: Option<TwoGroupMethod>) -> TwoGroupMethod {
        match current {
            Some(TwoGroupMethod::OneSampleRatioT { hypothetical }) => {
                return if assume_gaussian {
                    TwoGroupMethod::OneSampleRatioT { hypothetical }
                } else {
                    TwoGroupMethod::OneSampleWilcoxon { hypothetical }
                };
            }
            Some(TwoGroupMethod::OneSampleT { hypothetical }) => {
                return if assume_gaussian {
                    TwoGroupMethod::OneSampleT { hypothetical }
                } else {
                    TwoGroupMethod::OneSampleWilcoxon { hypothetical }
                };
            }
            Some(TwoGroupMethod::OneSampleWilcoxon { hypothetical }) => {
                return if assume_gaussian {
                    if self.saved_one_sample_ratio && hypothetical > 0.0 && hypothetical < f64::INFINITY {
                        TwoGroupMethod::OneSampleRatioT { hypothetical }
                    } else {
                        TwoGroupMethod::OneSampleT { hypothetical }
                    }
                } else {
                    TwoGroupMethod::OneSampleWilcoxon { hypothetical }
                };
            }
            _ => {}
        }
        match (assume_gaussian, paired) {
            (true, false) => self.saved_two_group_param_unpaired,
            (true, true) => self.saved_two_group_param_paired,
            (false, false) => self.saved_two_group_nonparam_unpaired,
            (false, true) => self.saved_two_group_nonparam_paired,
        }
    }
}

pub(super) const fn two_group_is_paired(method: TwoGroupMethod) -> bool {
    matches!(
        method,
        TwoGroupMethod::PairedT
            | TwoGroupMethod::RatioPairedT
            | TwoGroupMethod::WilcoxonSignedRank
            | TwoGroupMethod::PairedSignTest
            | TwoGroupMethod::PairedYuenT
    )
}

pub(super) const fn two_group_is_gaussian(method: TwoGroupMethod) -> bool {
    !matches!(
        method,
        TwoGroupMethod::MannWhitneyU
            | TwoGroupMethod::BrunnerMunzel
            | TwoGroupMethod::WilcoxonSignedRank
            | TwoGroupMethod::KolmogorovSmirnov
            | TwoGroupMethod::OneSampleWilcoxon { .. }
            | TwoGroupMethod::PairedSignTest
            | TwoGroupMethod::ShiftFunction
    )
}

pub(super) fn check_pcr_target_leakage(col: usize, blocked: bool) -> Result<(), UiError> {
    if blocked {
        return Err(UiError::InvalidParam(format!(
            "Column {col} is checked as a PCA input predictor and cannot be selected as PCR outcome (target leakage guard)."
        )));
    }
    Ok(())
}

/// Toggle `col` inside a sorted `Vec<usize>`, returning `true` if inserted or `false` if removed.
pub(crate) fn toggle_sorted_col(cols: &mut Vec<usize>, col: usize) -> bool {
    if let Some(pos) = cols.iter().position(|&c| c == col) {
        cols.remove(pos);
        false
    } else {
        cols.push(col);
        cols.sort_unstable();
        true
    }
}

/// Shared multivariate, PCA/PCR, and correlation dialog options embedded via `#[serde(flatten)]`
/// into both [`super::AnalyzeDialogState`] and [`EditAnalysisParametersState`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MvCorrelationOptions {
    #[serde(default)]
    pub pca_predictors: Vec<usize>,
    #[serde(default)]
    pub pcr_outcome_column: Option<usize>,
    #[serde(default = "default_true_flag")]
    pub correlation_all_pairs: bool,
    #[serde(default)]
    pub correlation_heatmap: bool,
    #[serde(default)]
    pub pca_biplot: bool,
    #[serde(default)]
    pub clustering_dendrogram: bool,
    #[serde(default)]
    pub curve_calculus_create_graph: bool,
}

impl Default for MvCorrelationOptions {
    fn default() -> Self {
        Self {
            pca_predictors: Vec::new(),
            pcr_outcome_column: None,
            correlation_all_pairs: true,
            correlation_heatmap: false,
            pca_biplot: false,
            clustering_dendrogram: false,
            curve_calculus_create_graph: false,
        }
    }
}

impl MvCorrelationOptions {
    /// Toggle correlation all-pairs mode (turning it off clears heatmap generation).
    pub fn set_correlation_all_pairs(&mut self, all_pairs: bool) {
        self.correlation_all_pairs = all_pairs;
        if !all_pairs {
            self.correlation_heatmap = false;
        }
    }

    /// Toggle correlation heatmap generation (requires all-pairs mode).
    pub fn set_correlation_heatmap(&mut self, enabled: bool) -> Result<(), UiError> {
        if enabled && !self.correlation_all_pairs {
            return Err(UiError::InvalidParam(String::from("Create correlation heatmap is disabled in X vs every Y mode.")));
        }
        self.correlation_heatmap = enabled;
        Ok(())
    }

    /// Toggle `col` in `pca_predictors`, clearing any overlapping `pcr_outcome_column`.
    pub fn toggle_pca_predictor(&mut self, col: usize) -> bool {
        let inserted = toggle_sorted_col(&mut self.pca_predictors, col);
        if inserted && self.pcr_outcome_column == Some(col) {
            self.pcr_outcome_column = None;
        }
        inserted
    }

    /// Clear `pcr_outcome_column` if it overlaps `pca_predictors` or `extra_selected`, returning the cleared column.
    pub fn clear_overlapping_pcr_outcome(&mut self, extra_selected: &[usize]) -> Option<usize> {
        let outcome = self.pcr_outcome_column?;
        if self.pca_predictors.contains(&outcome) || extra_selected.contains(&outcome) {
            self.pcr_outcome_column = None;
            return Some(outcome);
        }
        None
    }

    /// Select or toggle off `col` as the disjoint PCR outcome column with predictor leakage guard.
    pub fn select_pcr_outcome(&mut self, col: usize, extra_blocked: bool) -> Result<Option<usize>, UiError> {
        check_pcr_target_leakage(col, self.pca_predictors.contains(&col) || extra_blocked)?;
        self.pcr_outcome_column = if self.pcr_outcome_column == Some(col) { None } else { Some(col) };
        Ok(self.pcr_outcome_column)
    }

    /// Clear selected PCA predictors and PCR outcome column.
    pub fn clear_pca_selection(&mut self) {
        self.pca_predictors.clear();
        self.pcr_outcome_column = None;
    }

    /// Populate PCA predictors and PCR outcome from a saved `AnalysisSpec`.
    pub fn sync_from_pca(&mut self, predictors: &[usize], outcome: Option<usize>) {
        self.pca_predictors = predictors.to_vec();
        self.pcr_outcome_column = outcome;
    }

    /// Copy companion auto-graph option flags from another dialog state.
    pub fn copy_graph_flags_from(&mut self, other: &Self) {
        self.correlation_all_pairs = other.correlation_all_pairs;
        self.correlation_heatmap = other.correlation_heatmap;
        self.pca_biplot = other.pca_biplot;
        self.clustering_dendrogram = other.clustering_dendrogram;
        self.curve_calculus_create_graph = other.curve_calculus_create_graph;
    }
}

pub(super) fn draft_forces_reml_mode(spec: &AnalysisSpec) -> bool {
    match &spec.kind {
        AnalysisKind::OneWayAnova(a) => {
            matches!(a.method, OneWayMethod::RepeatedMeasures { .. } | OneWayMethod::LognormalRepeatedMeasures { .. })
                && (a.mixed_effects_reml || a.residual_covariance != ResidualCovariance::CompoundSymmetry)
        }
        AnalysisKind::FactorialAnova(f) => {
            f.repeated_measures != RepeatedMeasuresDesign::None
                && (f.mixed_effects_reml || f.residual_covariance != ResidualCovariance::CompoundSymmetry || f.three_way)
        }
        _ => false,
    }
}

pub(super) fn default_true_flag() -> bool {
    true
}

fn default_edit_tab() -> String {
    String::from("experimental_design")
}

/// `Cmd+Shift+P` parameter re-entry draft editing an existing [`AnalysisSpec`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EditAnalysisParametersState {
    pub result_sheet_id: Option<SheetId>,
    pub draft: Option<AnalysisSpec>,
    pub title_was_custom: bool,
    #[serde(default = "default_edit_tab")]
    pub active_tab: String,
    #[serde(default = "default_true_flag")]
    pub assume_gaussian: bool,
    #[serde(default)]
    pub paired_or_matched: bool,
    #[serde(default)]
    pub compare_against_control: bool,
    #[serde(default)]
    pub control_column: usize,
    #[serde(flatten)]
    pub mv_corr: MvCorrelationOptions,
    #[serde(default)]
    pub contingency_odds_ratio_checked: bool,
    #[serde(default)]
    pub contingency_relative_risk_checked: bool,
    #[serde(default)]
    pub contingency_or_ci_method: String,
    #[serde(default)]
    pub contingency_rr_ci_method: String,
    #[serde(default)]
    pub contingency_arr_ci_method: String,
    #[serde(default)]
    pub contingency_diag_ci_method: String,
    #[serde(default)]
    pub graph_differences: bool,
    #[serde(default)]
    pub graph_ranks: bool,
    #[serde(default)]
    pub welch_correction: bool,
    #[serde(default)]
    pub role_filter: VariableRoleFilter,
    #[serde(flatten)]
    pub two_group_memory: TwoGroupSubmethodMemory,
    #[serde(default = "default_one_way_param_unpaired")]
    pub saved_one_way_param_unpaired: OneWayMethod,
    #[serde(default = "default_one_way_param_posthoc")]
    pub saved_one_way_param_posthoc: MultiplicityMethod,
    #[serde(default)]
    pub saved_non_selected_pairs_posthoc: Option<MultiplicityMethod>,
    #[serde(default = "default_true_flag")]
    pub saved_rm_geisser_greenhouse: bool,
    #[serde(default)]
    pub saved_one_way_rm_lognormal: bool,
    #[serde(default = "default_outlier_fdr_q")]
    pub saved_outlier_rout_q: f64,
    #[serde(default = "default_outlier_alpha")]
    pub saved_outlier_grubbs_alpha: f64,
    #[serde(default)]
    pub saved_outlier_grubbs_iterative: bool,
    #[serde(default = "default_schematic_mode")]
    pub schematic_mode: String,
    #[serde(default = "default_true_flag")]
    pub diag_qq_plot: bool,
    #[serde(default = "default_true_flag")]
    pub diag_residuals_plot: bool,
    #[serde(default = "default_true_flag")]
    pub diag_homoscedasticity: bool,
    #[serde(default)]
    pub diag_influence_leverage: bool,
    #[serde(default = "default_true_flag")]
    pub diag_assumption_checklist: bool,
    #[serde(default)]
    pub synced_diag_qq: Option<bool>,
    #[serde(default)]
    pub synced_diag_residuals: Option<bool>,
    #[serde(default)]
    pub synced_diag_homoscedasticity: Option<bool>,
    #[serde(default)]
    pub synced_diag_influence: Option<bool>,
    /// `true` when `EditAnalysisParameters` stages an uncommitted first-run analysis (`analysis.run`).
    #[serde(default)]
    pub pending_create: bool,
    /// Optional deferred `(source_result_sheet_id, tab_id)` extraction (`sheet.extractResultTab`)
    /// executed atomically before `analysis.run` on commit.
    #[serde(default)]
    pub pending_extract: Option<(SheetId, String)>,
}

fn default_schematic_mode() -> String {
    String::from("auto")
}

impl Default for EditAnalysisParametersState {
    fn default() -> Self {
        Self {
            result_sheet_id: None,
            draft: None,
            title_was_custom: false,
            active_tab: default_edit_tab(),
            assume_gaussian: true,
            paired_or_matched: false,
            compare_against_control: false,
            control_column: 0,
            mv_corr: MvCorrelationOptions::default(),
            contingency_odds_ratio_checked: false,
            contingency_relative_risk_checked: false,
            contingency_or_ci_method: String::from("Baptista-Pike"),
            contingency_rr_ci_method: String::from("Koopman"),
            contingency_arr_ci_method: String::from("Newcombe-Wilson"),
            contingency_diag_ci_method: String::from("Wilson-Brown"),
            graph_differences: false,
            graph_ranks: false,
            welch_correction: false,
            role_filter: VariableRoleFilter::All,
            two_group_memory: TwoGroupSubmethodMemory::default(),
            saved_one_way_param_unpaired: default_one_way_param_unpaired(),
            saved_one_way_param_posthoc: default_one_way_param_posthoc(),
            saved_non_selected_pairs_posthoc: None,
            saved_rm_geisser_greenhouse: true,
            saved_one_way_rm_lognormal: false,
            saved_outlier_rout_q: default_outlier_fdr_q(),
            saved_outlier_grubbs_alpha: default_outlier_alpha(),
            saved_outlier_grubbs_iterative: false,
            schematic_mode: default_schematic_mode(),
            diag_qq_plot: true,
            diag_residuals_plot: true,
            diag_homoscedasticity: true,
            diag_influence_leverage: false,
            diag_assumption_checklist: true,
            synced_diag_qq: None,
            synced_diag_residuals: None,
            synced_diag_homoscedasticity: None,
            synced_diag_influence: None,
            pending_create: false,
            pending_extract: None,
        }
    }
}

fn multiplicity_mut(kind: &mut AnalysisKind) -> Option<&mut curvebook_doc::MultiplicitySpec> {
    match kind {
        AnalysisKind::OneWayAnova(a) => Some(&mut a.multiplicity),
        AnalysisKind::Ancova(a) => Some(&mut a.multiplicity),
        AnalysisKind::FactorialAnova(f) => Some(&mut f.multiplicity),
        AnalysisKind::NestedComparison(n) => Some(&mut n.multiplicity),
        AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier { multiplicity, .. }) => Some(multiplicity),
        _ => None,
    }
}

fn unique_sheet_id(doc: &ProjectDocument, base_id: &str) -> Option<String> {
    let mut cand = base_id.to_owned();
    let mut suffix = 2_usize;
    while let Ok(sid) = SheetId::try_new(cand.as_str())
        && doc.sheet_section(&sid).is_some()
    {
        cand = format!("{base_id}_{suffix}");
        suffix += 1;
    }
    SheetId::try_new(cand.as_str()).is_ok().then_some(cand)
}

fn push_linked_graph_if_missing(intents: &mut Vec<ToolCommandIntent>, doc: Option<&ProjectDocument>, source_id: &SheetId, kind: GraphKind) {
    let exists = doc.is_some_and(|d| d.graph_sheets.iter().any(|g| g.spec.primary_source_sheet_id == *source_id && g.spec.kind == kind));
    if !exists {
        intents.push(ToolCommandIntent::new("graph.create", json!({ "data_sheet_id": source_id.as_str(), "kind": kind, "initialized": true })));
    }
}

fn push_ranked_column_graph(
    intents: &mut Vec<ToolCommandIntent>,
    doc: &ProjectDocument,
    source_ds: &DataSheet,
    col_table: &ColumnTable,
    spec: &AnalysisSpec,
    graph_base_id: &str,
    rank_title: String,
) {
    let Some(rank_graph_id) = unique_sheet_id(doc, graph_base_id) else {
        return;
    };
    let rank_data_base = format!("{}_ranks_data", source_ds.id.as_str());
    let Some(rank_data_id) = unique_sheet_id(doc, &rank_data_base) else {
        return;
    };
    let analyzed_cols: Vec<usize> = if spec.selected_data_sets.is_empty() {
        (0..col_table.data_sets.len()).collect()
    } else {
        spec.selected_data_sets.iter().copied().filter(|&c| c < col_table.data_sets.len()).collect()
    };
    let mut entries: Vec<(usize, usize, f64)> = Vec::new();
    let mut max_rows = 0usize;
    let mut col_titles = Vec::with_capacity(analyzed_cols.len());
    for (out_col, &src_col) in analyzed_cols.iter().enumerate() {
        let Some(col) = col_table.data_sets.get(src_col) else {
            continue;
        };
        col_titles.push(col.title.clone());
        max_rows = max_rows.max(col.cells.len());
        for (row_idx, sub) in col.cells.iter().enumerate() {
            if let Some(cell) = sub.first()
                && !cell.excluded
                && let CellValue::Number(v) = cell.value
                && v.is_finite()
            {
                entries.push((out_col, row_idx, v));
            }
        }
    }
    entries.sort_by(|a, b| a.2.total_cmp(&b.2));
    let mut edits = Vec::with_capacity(entries.len());
    let mut i = 0usize;
    while i < entries.len() {
        let mut j = i + 1;
        while j < entries.len() && entries[j].2 == entries[i].2 {
            j += 1;
        }
        let midrank = ((i + 1) + j) as f64 / 2.0;
        for &(out_col, row_idx, _) in &entries[i..j] {
            edits.push(json!({ "row": row_idx, "col": out_col, "subcol": 0, "value": midrank }));
        }
        i = j;
    }

    intents.push(ToolCommandIntent::new(
        "sheet.createData",
        json!({
            "sheet_id": rank_data_id,
            "kind": "column",
            "title": format!("{} (Ranks Data)", source_ds.title),
            "cols": col_titles.len().max(1),
            "rows": max_rows.max(1),
            "auto_graph": false,
        }),
    ));
    if !col_titles.is_empty() {
        intents.push(ToolCommandIntent::new("table.setTitles", json!({ "sheet_id": rank_data_id, "titles": col_titles })));
    }
    if !edits.is_empty() {
        intents.push(ToolCommandIntent::new("table.setCells", json!({ "sheet_id": rank_data_id, "edits": edits })));
    }
    intents.push(ToolCommandIntent::new(
        "graph.create",
        json!({
            "sheet_id": rank_graph_id,
            "data_sheet_id": rank_data_id,
            "kind": GraphKind::Column,
            "title": rank_title,
            "initialized": true,
        }),
    ));
    intents.push(ToolCommandIntent::new(
        "graph.setKind",
        json!({
            "sheet_id": rank_graph_id,
            "option_id": "col.aligned_dot",
            "kind": GraphKind::Column,
            "reset_series_style": true,
        }),
    ));
}

fn push_column_aux_graph(
    intents: &mut Vec<ToolCommandIntent>,
    doc: &ProjectDocument,
    src_id: &SheetId,
    base_id: &str,
    title: String,
    option_id: &str,
) {
    if let Some(cand) = unique_sheet_id(doc, base_id) {
        intents.push(ToolCommandIntent::new(
            "graph.create",
            json!({
                "sheet_id": cand,
                "data_sheet_id": src_id.as_str(),
                "kind": GraphKind::Column,
                "title": title,
                "initialized": true,
            }),
        ));
        intents.push(ToolCommandIntent::new(
            "graph.setKind",
            json!({
                "sheet_id": cand,
                "option_id": option_id,
                "kind": GraphKind::Column,
                "reset_series_style": true,
            }),
        ));
    }
}

impl EditAnalysisParametersState {
    fn mutate_kind_remembering_submethods(&mut self, mutate: impl FnOnce(&mut Self, &mut AnalysisKind)) {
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
    pub(super) fn try_update_draft_kind(&mut self, mutate: impl FnOnce(&mut AnalysisKind) -> Result<bool, UiError>) -> Result<bool, UiError> {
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

    pub(super) fn update_draft_kind(&mut self, mutate: impl FnOnce(&mut AnalysisKind) -> bool) {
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
        *self = Self::default();
    }

    fn open_from_spec(&mut self, sheet_id: SheetId, spec: AnalysisSpec, pending_create: bool, pending_extract: Option<(SheetId, String)>) {
        *self = Self::default();
        self.result_sheet_id = Some(sheet_id);
        self.title_was_custom = spec.custom_title.is_some();
        self.pending_create = pending_create;
        self.pending_extract = pending_extract;
        self.control_column = spec.selected_data_sets.first().copied().unwrap_or(0);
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
                AnalysisKind::TwoGroupComparison(_) => {}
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
                    | OneWayMethod::BrownForsytheAndWelch
                    | OneWayMethod::LognormalOrdinary
                    | OneWayMethod::LognormalWelchBf => {
                        self.saved_one_way_param_unpaired = spec.method;
                    }
                    OneWayMethod::RepeatedMeasures { geisser_greenhouse } => {
                        self.saved_rm_geisser_greenhouse = geisser_greenhouse;
                        self.saved_one_way_rm_lognormal = false;
                    }
                    OneWayMethod::LognormalRepeatedMeasures { geisser_greenhouse } => {
                        self.saved_rm_geisser_greenhouse = geisser_greenhouse;
                        self.saved_one_way_rm_lognormal = true;
                    }
                    OneWayMethod::KruskalWallis | OneWayMethod::Friedman | OneWayMethod::TrimmedMeansAnova => {}
                }
                if spec.multiplicity.method != MultiplicityMethod::DunnRankSum && spec.multiplicity.selected_pairs.is_none() {
                    self.saved_one_way_param_posthoc = spec.multiplicity.method;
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
                self.paired_or_matched = matches!(
                    spec.method,
                    OneWayMethod::RepeatedMeasures { .. } | OneWayMethod::LognormalRepeatedMeasures { .. } | OneWayMethod::Friedman
                );
                self.sync_dunnett_control(spec.multiplicity.method);
            }
            AnalysisKind::FactorialAnova(spec) => {
                self.assume_gaussian = true;
                self.paired_or_matched = spec.repeated_measures != RepeatedMeasuresDesign::None;
                self.sync_dunnett_control(spec.multiplicity.method);
            }
            AnalysisKind::Ancova(spec) => {
                self.assume_gaussian = true;
                self.paired_or_matched = false;
                self.sync_dunnett_control(spec.multiplicity.method);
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

    fn sync_dunnett_control(&mut self, method: MultiplicityMethod) {
        if let MultiplicityMethod::Dunnett { control_column } = method {
            self.compare_against_control = true;
            self.control_column = control_column;
        } else {
            self.compare_against_control = false;
            if let Some(spec) = &self.draft
                && !spec.selected_data_sets.is_empty()
                && !spec.selected_data_sets.contains(&self.control_column)
                && let Some(&first) = spec.selected_data_sets.first()
            {
                self.control_column = first;
            }
        }
    }

    /// Return the zero-based column indices eligible for group-column control selection (`CB-099`).
    #[must_use]
    pub fn effective_analyzed_columns(&self, doc: &ProjectDocument) -> Vec<usize> {
        let Some(spec) = self.draft.as_ref() else {
            return Vec::new();
        };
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
    /// column on the source table (`CB-099`).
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

    /// Mutate [`AnalysisKind`] in-place, updating `auto_title` while preserving any user-pinned
    /// `custom_title`.
    pub fn set_kind(&mut self, new_kind: AnalysisKind) -> bool {
        let Some(spec) = &mut self.draft else {
            return false;
        };
        spec.update_kind(new_kind);
        self.sync_rule_flags_from_kind();
        true
    }

    /// Update confidence percentage (`0.01..=99.99`).
    pub fn set_confidence_percent(&mut self, percent: f64) -> Result<(), UiError> {
        let Some(spec) = &mut self.draft else {
            return Err(UiError::NotFound(String::from("no active analysis draft")));
        };
        spec.set_confidence_percent(percent).map_err(|e| UiError::InvalidParam(e.to_string()))
    }

    /// Set display P-value reporting format.
    pub fn set_p_value_format(&mut self, format: PValueFormat) {
        if let Some(spec) = &mut self.draft {
            spec.p_value_format = format;
        }
    }

    /// Toggle whether P-value cells display trailing significance stars (`*` / `ns`).
    pub fn set_show_significance_stars(&mut self, show: bool) {
        if let Some(spec) = &mut self.draft {
            spec.show_significance_stars = show;
        }
    }

    /// Update custom decimal precision when `PValueFormat::Custom` is active.
    pub fn set_p_value_decimals(&mut self, decimals: u8) -> Result<(), UiError> {
        if let Some(spec) = &mut self.draft {
            let PValueFormat::Custom { scientific_below, .. } = spec.p_value_format else {
                return Err(UiError::InvalidParam(String::from(
                    "Custom decimal precision spinner is disabled unless Custom P-value format is selected.",
                )));
            };
            spec.p_value_format = PValueFormat::new_custom(decimals, scientific_below);
        }
        Ok(())
    }

    /// Toggle Gaussian / parametric assumption with sub-method quadrant memory.
    pub fn set_assume_gaussian(&mut self, assume_gaussian: bool) {
        self.assume_gaussian = assume_gaussian;
        self.mutate_kind_remembering_submethods(|this, kind| {
            let matched = this.paired_or_matched;
            crate::modal_predicates::apply_r2_gaussian_toggle(kind, assume_gaussian, matched, this.control_column);
            match kind {
                AnalysisKind::OneWayAnova(a) if assume_gaussian => {
                    a.method = if matched {
                        if this.saved_one_way_rm_lognormal {
                            OneWayMethod::LognormalRepeatedMeasures { geisser_greenhouse: this.saved_rm_geisser_greenhouse }
                        } else {
                            OneWayMethod::RepeatedMeasures { geisser_greenhouse: this.saved_rm_geisser_greenhouse }
                        }
                    } else {
                        this.saved_one_way_param_unpaired
                    };
                    if a.multiplicity.selected_pairs.is_none() {
                        a.multiplicity.method = this.saved_one_way_param_posthoc;
                        if let MultiplicityMethod::Dunnett { control_column } = this.saved_one_way_param_posthoc {
                            a.multiplicity.control_column = Some(control_column);
                        } else {
                            a.multiplicity.control_column = None;
                        }
                    }
                }
                AnalysisKind::TwoGroupComparison(t) => {
                    t.method = this.two_group_memory.resolve(assume_gaussian, matched, Some(t.method));
                    crate::modal_predicates::sanitize_two_group_method_options(t);
                }
                _ => {}
            }
        });
    }

    /// Toggle paired / repeated-measures design with sub-method quadrant memory.
    pub fn set_paired_or_matched(&mut self, matched: bool) {
        self.paired_or_matched = matched;
        self.mutate_kind_remembering_submethods(|this, updated| match updated {
            AnalysisKind::OneWayAnova(a) => {
                let was_lognormal = matches!(
                    a.method,
                    OneWayMethod::LognormalOrdinary | OneWayMethod::LognormalWelchBf | OneWayMethod::LognormalRepeatedMeasures { .. }
                );
                let was_linear_rm = matches!(a.method, OneWayMethod::RepeatedMeasures { .. });
                a.method = match (this.assume_gaussian, matched) {
                    (true, true) => {
                        if was_lognormal {
                            OneWayMethod::LognormalRepeatedMeasures { geisser_greenhouse: this.saved_rm_geisser_greenhouse }
                        } else {
                            OneWayMethod::RepeatedMeasures { geisser_greenhouse: this.saved_rm_geisser_greenhouse }
                        }
                    }
                    (true, false) => match (this.saved_one_way_param_unpaired, was_lognormal, was_linear_rm) {
                        (OneWayMethod::OrdinaryAnova, true, _) => OneWayMethod::LognormalOrdinary,
                        (OneWayMethod::BrownForsytheAndWelch, true, _) => OneWayMethod::LognormalWelchBf,
                        (OneWayMethod::LognormalOrdinary, false, true) => OneWayMethod::OrdinaryAnova,
                        (OneWayMethod::LognormalWelchBf, false, true) => OneWayMethod::BrownForsytheAndWelch,
                        (saved, _, _) => saved,
                    },
                    (false, true) => OneWayMethod::Friedman,
                    (false, false) => OneWayMethod::KruskalWallis,
                };
            }
            AnalysisKind::TwoGroupComparison(t) => {
                t.method = this.two_group_memory.resolve(this.assume_gaussian, matched, Some(t.method));
                crate::modal_predicates::sanitize_two_group_method_options(t);
            }
            AnalysisKind::FactorialAnova(f) => {
                f.repeated_measures = if matched { RepeatedMeasuresDesign::RowFactorMatched } else { RepeatedMeasuresDesign::None };
            }
            _ => {}
        });
    }

    /// Enable or disable compare-against-control mode (switches post-hoc to Dunnett when enabled).
    pub fn set_compare_against_control(&mut self, enabled: bool) {
        self.compare_against_control = enabled;
        if enabled {
            self.set_anova_multiplicity(MultiplicityMethod::Dunnett { control_column: self.control_column });
        }
    }

    /// Set the control column index for Dunnett comparisons.
    pub fn set_control_column(&mut self, col: usize) {
        self.control_column = col;
        if self.compare_against_control {
            self.set_anova_multiplicity(MultiplicityMethod::Dunnett { control_column: col });
        }
    }

    /// Enable or disable planned selected-pairs comparisons on the active multiplicity-bearing draft.
    pub fn set_compare_selected_pairs(&mut self, enabled: bool, available_cols: &[usize]) {
        if enabled {
            self.compare_against_control = false;
        }
        let assume_gaussian = self.assume_gaussian;
        let default_pair = match available_cols {
            [a, b, ..] => (*a, *b),
            _ => (0, 1),
        };
        let mut prev_method_to_save = None;
        let restored_method = if enabled { None } else { self.saved_non_selected_pairs_posthoc.take() };
        self.update_draft_kind(|updated| {
            let Some(mult) = multiplicity_mut(updated) else {
                return false;
            };
            if enabled {
                if mult.selected_pairs.is_none() {
                    prev_method_to_save = Some(mult.method);
                }
                mult.control_column = None;
                if !curvebook_doc::MultiplicitySpec::supports_selected_pairs(mult.method) {
                    mult.method = if assume_gaussian { MultiplicityMethod::Sidak } else { MultiplicityMethod::DunnRankSum };
                }
                if mult.selected_pairs.as_ref().is_none_or(Vec::is_empty) {
                    mult.selected_pairs = Some(vec![default_pair]);
                }
            } else {
                mult.selected_pairs = None;
                if let Some(prev) = restored_method {
                    if assume_gaussian && prev != MultiplicityMethod::DunnRankSum {
                        mult.method = prev;
                        if let MultiplicityMethod::Dunnett { control_column } = prev {
                            mult.control_column = Some(control_column);
                        }
                    } else if !assume_gaussian {
                        mult.method = MultiplicityMethod::DunnRankSum;
                    }
                }
            }
            true
        });
        if let Some(prev) = prev_method_to_save {
            self.saved_non_selected_pairs_posthoc = Some(prev);
        }
        if self.draft.is_some() {
            self.sync_rule_flags_from_kind();
        }
    }

    /// Toggle a planned pair `(a, b)` in `multiplicity.selected_pairs` (preserving at least one
    /// pair while selected-pairs mode is active).
    pub fn toggle_selected_pair(&mut self, a: usize, b: usize) {
        if a == b {
            return;
        }
        let assume_gaussian = self.assume_gaussian;
        self.compare_against_control = false;
        self.update_draft_kind(|updated| {
            let Some(mult) = multiplicity_mut(updated) else {
                return false;
            };
            mult.control_column = None;
            if !curvebook_doc::MultiplicitySpec::supports_selected_pairs(mult.method) {
                mult.method = if assume_gaussian { MultiplicityMethod::Sidak } else { MultiplicityMethod::DunnRankSum };
            }
            let pairs = mult.selected_pairs.get_or_insert_with(Vec::new);
            if let Some(pos) = pairs.iter().position(|&(x, y)| (x == a && y == b) || (x == b && y == a)) {
                if pairs.len() > 1 {
                    pairs.remove(pos);
                }
            } else {
                pairs.push((a, b));
            }
            true
        });
        if self.draft.is_some() {
            self.sync_rule_flags_from_kind();
        }
    }

    /// Toggle correlation all-pairs mode (turning it off clears heatmap generation).
    pub fn set_correlation_all_pairs(&mut self, all_pairs: bool) {
        self.mv_corr.set_correlation_all_pairs(all_pairs);
    }

    /// Toggle correlation heatmap generation (requires all-pairs mode).
    pub fn set_correlation_heatmap(&mut self, enabled: bool) -> Result<(), UiError> {
        self.mv_corr.set_correlation_heatmap(enabled)
    }

    fn apply_multiplicity_method(&mut self, reml_active: bool, method: MultiplicityMethod) -> Result<(), UiError> {
        if matches!(self.draft.as_ref().map(|d| &d.kind), Some(AnalysisKind::MultipleRowTTests(_))) {
            if !crate::modal_predicates::r1b_is_reml_allowed_post_hoc(method) {
                return Err(UiError::InvalidParam(format!("Multiple-row t-tests only support raw-p multiplicity adjustments (not `{method:?}`).")));
            }
            self.update_draft_kind(|updated| match updated {
                AnalysisKind::MultipleRowTTests(mr) => {
                    mr.multiplicity.method = method;
                    true
                }
                _ => false,
            });
            return Ok(());
        }
        let gate = crate::modal_predicates::r1b_post_hoc_option_enabled(self.assume_gaussian, reml_active, method);
        if !gate.enabled {
            return Err(UiError::InvalidParam(gate.disabled_reason.unwrap_or_else(|| String::from("Post-hoc method is disabled."))));
        }
        self.set_anova_multiplicity(method);
        Ok(())
    }

    /// Set multiplicity method on ANOVA / Nested / Kaplan-Meier / Multiple-row t-test drafts with R1b/R2 gating.
    pub fn set_multiplicity_method(&mut self, method: MultiplicityMethod) -> Result<(), UiError> {
        let draft_reml = self.draft.as_ref().is_some_and(draft_forces_reml_mode);
        self.apply_multiplicity_method(draft_reml, method)
    }

    /// Set multiplicity method using document-aware REML detection (`is_reml_mixed_effects_active`).
    pub fn set_multiplicity_method_for_doc(&mut self, doc: &ProjectDocument, method: MultiplicityMethod) -> Result<(), UiError> {
        let reml_active = crate::modal_predicates::is_reml_mixed_effects_active(self, doc);
        self.apply_multiplicity_method(reml_active, method)
    }

    fn set_anova_multiplicity(&mut self, method: MultiplicityMethod) {
        self.update_draft_kind(|updated| {
            let Some(mult) = multiplicity_mut(updated) else {
                return false;
            };
            mult.method = method;
            if matches!(method, MultiplicityMethod::Dunnett { .. }) || !curvebook_doc::MultiplicitySpec::supports_control_column(method) {
                mult.control_column = None;
            }
            if !curvebook_doc::MultiplicitySpec::supports_selected_pairs(method) {
                mult.selected_pairs = None;
            }
            true
        });
        if self.draft.is_some() {
            self.sync_rule_flags_from_kind();
        }
    }

    /// Update one-way ANOVA method while preserving sub-method memory, syncing compatible post-hoc
    /// multiplicity (`DunnRankSum` <-> parametric post-hoc), and refreshing rule flags.
    pub fn set_one_way_method(&mut self, method: OneWayMethod) {
        let wants_nonparam = matches!(method, OneWayMethod::KruskalWallis | OneWayMethod::Friedman);
        self.mutate_kind_remembering_submethods(|this, kind| {
            if let AnalysisKind::OneWayAnova(a) = kind {
                a.method = method;
                if wants_nonparam && !matches!(a.multiplicity.method, MultiplicityMethod::None | MultiplicityMethod::DunnRankSum) {
                    this.saved_one_way_param_posthoc = a.multiplicity.method;
                    a.multiplicity.method = MultiplicityMethod::DunnRankSum;
                } else if !wants_nonparam && a.multiplicity.method == MultiplicityMethod::DunnRankSum {
                    a.multiplicity.method =
                        if a.multiplicity.selected_pairs.is_some() { MultiplicityMethod::Sidak } else { this.saved_one_way_param_posthoc };
                }
            }
        });
    }

    /// Validate source-table constraints and switch the one-way ANOVA draft by canonical method slug.
    pub fn set_one_way_method_named(&mut self, doc: &ProjectDocument, method_name: &str) -> Result<(), UiError> {
        let src = self.draft.as_ref().and_then(|d| d.source_sheet_id.as_ref());
        let norm = method_name.trim().to_ascii_lowercase();
        let wants_nonparam = matches!(norm.as_str(), "kruskal" | "kruskal_wallis" | "friedman");
        let wants_paired = matches!(norm.as_str(), "rm" | "repeated_measures" | "lognormal_rm" | "lognormal_repeated_measures" | "friedman");
        let wants_lognormal =
            matches!(norm.as_str(), "lognormal_ordinary" | "lognormal_welch" | "lognormal_welch_bf" | "lognormal_rm" | "lognormal_repeated_measures");
        if wants_nonparam {
            let g = crate::modal_predicates::r2_assume_gaussian_allowed(doc, src);
            if !g.enabled {
                return Err(UiError::InvalidParam(g.disabled_reason.unwrap_or_else(|| String::from("Nonparametric tests unavailable"))));
            }
        }
        if wants_lognormal {
            let lg = crate::modal_predicates::r2_one_way_lognormal_allowed(true, doc, src);
            if !lg.enabled {
                return Err(UiError::InvalidParam(lg.disabled_reason.unwrap_or_else(|| String::from("Lognormal ANOVA unavailable"))));
            }
        }
        if wants_paired {
            let p = crate::modal_predicates::r1_paired_or_matched_allowed(doc, src);
            if !p.enabled {
                return Err(UiError::InvalidParam(p.disabled_reason.unwrap_or_else(|| String::from("Repeated measures unavailable"))));
            }
        }
        let saved_gg = self.saved_rm_geisser_greenhouse;
        let next_method = match norm.as_str() {
            "ordinary" | "ordinary_anova" | "anova" => OneWayMethod::OrdinaryAnova,
            "welch" | "brown_forsythe" | "brown_forsythe_welch" | "brown_forsythe_and_welch" => OneWayMethod::BrownForsytheAndWelch,
            "kruskal" | "kruskal_wallis" => OneWayMethod::KruskalWallis,
            "friedman" => OneWayMethod::Friedman,
            "rm" | "repeated_measures" => OneWayMethod::RepeatedMeasures { geisser_greenhouse: saved_gg },
            "lognormal_ordinary" => OneWayMethod::LognormalOrdinary,
            "lognormal_welch" | "lognormal_welch_bf" => OneWayMethod::LognormalWelchBf,
            "lognormal_rm" | "lognormal_repeated_measures" => OneWayMethod::LognormalRepeatedMeasures { geisser_greenhouse: saved_gg },
            other => return Err(UiError::InvalidParam(format!("unknown one-way ANOVA method `{other}`"))),
        };
        self.set_one_way_method(next_method);
        Ok(())
    }

    /// Toggle Geisser-Greenhouse sphericity correction with document-aware REML gating.
    pub fn toggle_geisser_greenhouse_for_doc(&mut self, doc: &ProjectDocument) -> Result<(), UiError> {
        let reml_active = crate::modal_predicates::is_reml_mixed_effects_active(self, doc);
        let gate = crate::modal_predicates::r1b_sphericity_correction(self.paired_or_matched, reml_active);
        if !gate.enabled {
            return Err(UiError::InvalidParam(gate.disabled_reason.unwrap_or_else(|| String::from("Sphericity control is disabled."))));
        }
        let cur = self.draft.as_ref().is_none_or(|d| {
            !matches!(
                d.kind,
                AnalysisKind::OneWayAnova(ref a)
                    if matches!(
                        a.method,
                        OneWayMethod::RepeatedMeasures { geisser_greenhouse: false }
                            | OneWayMethod::LognormalRepeatedMeasures { geisser_greenhouse: false }
                    )
            )
        });
        self.set_geisser_greenhouse(!cur)
    }

    /// Set Geisser-Greenhouse sphericity correction on repeated-measures one-way ANOVA.
    pub fn set_geisser_greenhouse(&mut self, gg: bool) -> Result<(), UiError> {
        if !self.paired_or_matched {
            return Err(UiError::InvalidParam(String::from("Geisser-Greenhouse sphericity control is disabled when No matching is selected.")));
        }
        self.try_update_draft_kind(|k| match k {
            AnalysisKind::OneWayAnova(a) => {
                if a.mixed_effects_reml || a.residual_covariance != ResidualCovariance::CompoundSymmetry {
                    return Err(UiError::InvalidParam(String::from("Sphericity corrections are disabled when Mixed-Effects REML is active.")));
                }
                a.method = if matches!(a.method, OneWayMethod::LognormalRepeatedMeasures { .. }) {
                    OneWayMethod::LognormalRepeatedMeasures { geisser_greenhouse: gg }
                } else {
                    OneWayMethod::RepeatedMeasures { geisser_greenhouse: gg }
                };
                Ok(true)
            }
            _ => Ok(false),
        })?;
        self.sync_rule_flags_from_kind();
        Ok(())
    }

    /// Enable or disable mixed-effects REML on One-Way or Factorial ANOVA drafts.
    pub fn set_mixed_effects_reml(&mut self, enabled: bool) {
        self.update_draft_kind(|k| {
            let (reml, mult) = match k {
                AnalysisKind::OneWayAnova(a) => (&mut a.mixed_effects_reml, &mut a.multiplicity),
                AnalysisKind::FactorialAnova(f) => (&mut f.mixed_effects_reml, &mut f.multiplicity),
                _ => return false,
            };
            *reml = enabled;
            if enabled && !crate::modal_predicates::r1b_is_reml_allowed_post_hoc(mult.method) {
                mult.method = MultiplicityMethod::Bonferroni;
            }
            true
        });
        self.sync_rule_flags_from_kind();
    }

    /// Set denominator degrees-of-freedom approximation for REML / nested models.
    pub fn set_df_method(&mut self, method: MixedModelDfMethod) {
        self.update_draft_kind(|k| {
            let slot = match k {
                AnalysisKind::OneWayAnova(a) => &mut a.df_method,
                AnalysisKind::FactorialAnova(f) => &mut f.df_method,
                AnalysisKind::NestedComparison(n) => &mut n.df_method,
                _ => return false,
            };
            *slot = method;
            true
        });
        self.sync_rule_flags_from_kind();
    }

    /// Set residual covariance structure on One-Way or Factorial ANOVA drafts.
    pub fn set_residual_covariance(&mut self, cov: ResidualCovariance) {
        self.update_draft_kind(|k| {
            let slot = match k {
                AnalysisKind::OneWayAnova(a) => &mut a.residual_covariance,
                AnalysisKind::FactorialAnova(f) => &mut f.residual_covariance,
                _ => return false,
            };
            *slot = cov;
            true
        });
        self.sync_rule_flags_from_kind();
    }

    /// Toggle Welch's unequal-variance correction on two-group parametric drafts.
    pub fn set_welch_correction(&mut self, enabled: bool) -> Result<(), UiError> {
        let two_method = self.draft.as_ref().and_then(|s| match &s.kind {
            AnalysisKind::TwoGroupComparison(two) => Some(two.method),
            _ => None,
        });
        if let Some(method) = two_method {
            if !crate::modal_predicates::r4_two_group_welch_correction(method).enabled {
                if enabled {
                    return Err(UiError::InvalidParam(String::from("Welch's correction is disabled for paired or nonparametric tests.")));
                }
                self.welch_correction = false;
                return Ok(());
            }
            self.welch_correction = enabled;
            self.update_draft_kind(|k| match k {
                AnalysisKind::TwoGroupComparison(two) => {
                    two.method = match (two.method, enabled) {
                        (TwoGroupMethod::LognormalUnpairedT | TwoGroupMethod::LognormalWelchT, true) => TwoGroupMethod::LognormalWelchT,
                        (TwoGroupMethod::LognormalUnpairedT | TwoGroupMethod::LognormalWelchT, false) => TwoGroupMethod::LognormalUnpairedT,
                        (_, true) => TwoGroupMethod::WelchT,
                        (TwoGroupMethod::WelchT | TwoGroupMethod::UnpairedT, false) => TwoGroupMethod::UnpairedT,
                        (other, false) => other,
                    };
                    crate::modal_predicates::sanitize_two_group_method_options(two);
                    true
                }
                _ => false,
            });
            self.sync_rule_flags_from_kind();
        }
        Ok(())
    }

    /// Toggle automatic k-means cluster selection (`None` <-> `Some(3)`).
    pub fn toggle_k_means_auto(&mut self) {
        self.update_draft_kind(|k| match k {
            AnalysisKind::Multivariate(MultivariateSpec::Clustering { k_means_k, .. }) => {
                *k_means_k = if k_means_k.is_none() { Some(3) } else { None };
                true
            }
            _ => false,
        });
        self.sync_rule_flags_from_kind();
    }

    /// Update GLM VIF computation flag on the active draft.
    pub fn set_glm_compute_vif(&mut self, enabled: bool) {
        self.update_draft_kind(|k| match k {
            AnalysisKind::GeneralizedLinearModel(glm) => {
                glm.compute_vif = enabled;
                true
            }
            _ => false,
        });
    }

    /// Pin or clear custom title on the draft [`AnalysisSpec`].
    pub fn set_custom_title(&mut self, custom: Option<String>) -> Result<(), UiError> {
        let Some(spec) = &mut self.draft else {
            return Err(UiError::NotFound(String::from("no active analysis draft")));
        };
        spec.set_custom_title(custom).map_err(|e| UiError::InvalidParam(e.to_string()))?;
        self.title_was_custom = spec.custom_title.is_some();
        Ok(())
    }

    pub(super) fn set_draft_pcr_outcome(&mut self, outcome: Option<usize>) {
        self.mv_corr.pcr_outcome_column = outcome;
        if let Some(spec) = &mut self.draft {
            if let Some(col) = outcome {
                spec.selected_data_sets.retain(|&c| c != col);
            }
            if let AnalysisKind::Multivariate(MultivariateSpec::Pca { pcr_outcome_column, .. }) = &mut spec.kind {
                *pcr_outcome_column = outcome;
            }
        }
    }

    /// Effective displayed title reflecting auto-title vs custom title rules.
    #[must_use]
    pub fn preview_title(&self) -> Option<&str> {
        self.draft.as_ref().map(AnalysisSpec::effective_title)
    }

    /// Returns an explicit error when a `Contingency` draft selects a non-default CI method
    /// (`Woolf`, `Katz`, `Wald`, `Clopper-Pearson`) that `ContingencySpec` / `curvebook-stats`
    /// does not yet compute (`AUD-09-12`), preventing silent wrong-method commits.
    #[must_use]
    pub fn unsupported_contingency_ci_error(&self) -> Option<String> {
        let spec = self.draft.as_ref()?;
        if !matches!(spec.kind, AnalysisKind::Contingency(_)) {
            return None;
        }
        for (label, current, supported) in [
            ("OR", self.contingency_or_ci_method.as_str(), "Baptista-Pike"),
            ("RR", self.contingency_rr_ci_method.as_str(), "Koopman"),
            ("ARR", self.contingency_arr_ci_method.as_str(), "Newcombe-Wilson"),
            ("diagnostic", self.contingency_diag_ci_method.as_str(), "Wilson-Brown"),
        ] {
            if current != supported {
                return Some(format!("unsupported {label} CI method `{current}`; engine currently computes `{supported}` only"));
            }
        }
        None
    }

    /// Emit declarative `analysis.updateParams` (existing sheet) or `analysis.run` (pending first-run create).
    #[must_use]
    pub fn commit_intent(&self) -> Option<ToolCommandIntent> {
        if self.unsupported_contingency_ci_error().is_some() {
            return None;
        }
        let spec = self.draft.as_ref()?;
        let mut kind = spec.kind.clone();
        match &mut kind {
            AnalysisKind::NonlinearRegression(nl) => {
                if self.synced_diag_qq.is_some_and(|s| s != self.diag_qq_plot) {
                    nl.normality_of_residuals = self.diag_qq_plot;
                }
                if self.synced_diag_residuals.is_some_and(|s| s != self.diag_residuals_plot) {
                    nl.emit_residuals_tab = self.diag_residuals_plot;
                }
                if self.synced_diag_homoscedasticity.is_some_and(|s| s != self.diag_homoscedasticity) {
                    nl.homoscedasticity_test = self.diag_homoscedasticity;
                }
            }
            AnalysisKind::GeneralizedLinearModel(glm) if self.synced_diag_influence.is_some_and(|s| s != self.diag_influence_leverage) => {
                glm.compute_vif = self.diag_influence_leverage;
            }
            _ => {}
        }
        let mut payload = json!({
            "kind": kind,
            "confidence_percent": spec.confidence_level.percent(),
            "selected_data_sets": spec.selected_data_sets,
            "p_value_format": spec.p_value_format,
            "show_significance_stars": spec.show_significance_stars,
        });
        let map = payload.as_object_mut()?;
        if self.pending_create {
            map.insert(String::from("source_sheet_id"), json!(spec.source_sheet_id.as_ref()?.as_str()));
            if let Some(title) = &spec.custom_title {
                map.insert(String::from("title"), json!(title));
            }
            if matches!(spec.kind, AnalysisKind::Multivariate(MultivariateSpec::Pca { .. })) {
                map.insert(String::from("pcr_outcome_column"), json!(self.mv_corr.pcr_outcome_column));
            }
            return Some(ToolCommandIntent::new("analysis.run", payload));
        }
        map.insert(String::from("sheet_id"), json!(self.result_sheet_id.as_ref()?.as_str()));
        map.insert(String::from("title"), json!(spec.custom_title));
        if matches!(spec.kind, AnalysisKind::Multivariate(MultivariateSpec::CorrelationMatrix { .. })) {
            map.insert(String::from("correlation_all_pairs"), json!(self.mv_corr.correlation_all_pairs));
            map.insert(String::from("correlation_heatmap"), json!(self.mv_corr.correlation_heatmap));
        }
        if matches!(spec.kind, AnalysisKind::Multivariate(MultivariateSpec::Pca { .. })) {
            map.insert(String::from("pcr_outcome_column"), json!(self.mv_corr.pcr_outcome_column));
        }
        Some(ToolCommandIntent::new("analysis.updateParams", payload))
    }

    /// Emit `analysis.updateParams` (or `analysis.run` in pending create mode) and, when
    /// `correlation_heatmap` is toggled on for a correlation matrix, spawn a linked
    /// `DiagnosticPlotKind::Heatmap` `GraphSheet` if none already points to `result_sheet_id`.
    #[must_use]
    pub fn commit_intents(&self, doc: Option<&ProjectDocument>) -> Vec<ToolCommandIntent> {
        let Some(primary) = self.commit_intent() else {
            return Vec::new();
        };
        let mut intents = vec![primary];
        if !self.pending_create
            && let (Some(id), Some(spec)) = (&self.result_sheet_id, &self.draft)
        {
            let linked_kind = match &spec.kind {
                AnalysisKind::Multivariate(MultivariateSpec::CorrelationMatrix { .. })
                    if self.mv_corr.correlation_heatmap && self.mv_corr.correlation_all_pairs =>
                {
                    Some(GraphKind::Diagnostic(DiagnosticPlotKind::Heatmap))
                }
                AnalysisKind::Multivariate(MultivariateSpec::Pca { .. }) if self.mv_corr.pca_biplot => {
                    Some(GraphKind::Diagnostic(DiagnosticPlotKind::PcaBiplot))
                }
                AnalysisKind::Multivariate(MultivariateSpec::Clustering { .. }) if self.mv_corr.clustering_dendrogram => {
                    Some(GraphKind::Diagnostic(DiagnosticPlotKind::Dendrogram))
                }
                AnalysisKind::CurveCalculus(_) if self.mv_corr.curve_calculus_create_graph => Some(GraphKind::Xy),
                _ => None,
            };
            if let Some(kind) = linked_kind {
                push_linked_graph_if_missing(&mut intents, doc, id, kind);
            }
        }
        if let (Some(spec), Some(d)) = (&self.draft, doc)
            && let AnalysisKind::TwoGroupComparison(two) = &spec.kind
            && let Some(src_id) = spec.source_sheet_id.as_ref()
            && let Some(source_ds) = d.data_sheet(src_id)
            && matches!(source_ds.archetype, curvebook_doc::TableArchetype::Column(_))
        {
            if self.graph_differences
                && crate::modal_predicates::r4_two_group_graph_differences(two.method).enabled
                && !d.graph_sheets.iter().any(|g| {
                    g.spec.primary_source_sheet_id == *src_id
                        && g.spec.series.iter().any(|s| matches!(s.gdo, curvebook_doc::GraphicalDataObject::BeforeAfterLines { .. }))
                })
            {
                push_column_aux_graph(
                    &mut intents,
                    d,
                    src_id,
                    &format!("{}_diff", src_id.as_str()),
                    format!("{} (Before-After)", source_ds.title),
                    "col.before_after",
                );
            }
            if self.graph_ranks
                && crate::modal_predicates::r4_two_group_nonparametric_options(two.method).enabled
                && let curvebook_doc::TableArchetype::Column(col_table) = &source_ds.archetype
            {
                let rank_title = format!("{} (Ranks)", source_ds.title);
                let base_id = format!("{}_ranks", src_id.as_str());
                let rank_data_id = format!("{}_ranks_data", src_id.as_str());
                let exists = d.graph_sheets.iter().any(|g| {
                    g.id.as_str() == base_id
                        || ((g.spec.primary_source_sheet_id == *src_id || g.spec.primary_source_sheet_id.as_str() == rank_data_id)
                            && (g.title == rank_title || g.spec.title == rank_title))
                });
                if !exists {
                    push_ranked_column_graph(&mut intents, d, source_ds, col_table, spec, &base_id, rank_title);
                }
            }
        }
        intents
    }
}

const LINEAR_RANGE_INPUT_PREFIX: &str = "fit.lr.range.input.";
const R_SQUARED_THRESHOLD_INPUT: &str = "fit.diagnostics.r2.input";
const LINEAR_RANGE_FIELDS: [(&str, &str); 5] = [
    ("x_min", "Ignore points where X <"),
    ("x_max", "Ignore points where X >"),
    ("plot_min", "Curve start X"),
    ("plot_max", "Curve end X"),
    ("segments", "Curve segments"),
];

fn linear_range_field_text<'a>(app: &'a crate::UiApp, field: &str) -> Option<&'a str> {
    app.interaction.text_field_buffers.get(&format!("{LINEAR_RANGE_INPUT_PREFIX}{field}")).map(|buffer| buffer.text.trim())
}

fn read_linear_range_inputs(
    app: &crate::UiApp,
    mut fit: curvebook_doc::LinearRegressionSpec,
) -> Result<curvebook_doc::LinearRegressionSpec, UiError> {
    let bound = |(field, label), current| match linear_range_field_text(app, field) {
        None => Ok(current),
        Some("") => Ok(None),
        Some(text) => crate::grid_view::parse_localized_number_input(text, &app.locale_preset)
            .map(Some)
            .ok_or_else(|| UiError::InvalidParam(format!("Enter a finite number for “{label}”."))),
    };
    let (lo, hi) = fit.x_range_filter.unwrap_or_default();
    let [min_field, max_field, plot_min_field, plot_max_field, (segments_field, _)] = LINEAR_RANGE_FIELDS;
    let lo = bound(min_field, lo)?;
    let hi = bound(max_field, hi)?;
    if matches!((lo, hi), (Some(lo), Some(hi)) if lo > hi) {
        return Err(UiError::InvalidParam("The lower X filter bound must be at or below the upper bound.".to_owned()));
    }
    fit.x_range_filter = (lo.is_some() || hi.is_some()).then_some((lo, hi));
    fit.plot_x_min = bound(plot_min_field, fit.plot_x_min)?;
    fit.plot_x_max = bound(plot_max_field, fit.plot_x_max)?;
    if matches!((fit.plot_x_min.or(lo), fit.plot_x_max.or(hi)), (Some(start), Some(end)) if start >= end) {
        return Err(UiError::InvalidParam("The curve start X must be strictly less than the curve end X.".to_owned()));
    }
    if let Some(text) = linear_range_field_text(app, segments_field) {
        fit.plot_segments = if text.is_empty() {
            None
        } else {
            let max = curvebook_doc::LinearRegressionSpec::MAX_PLOT_SEGMENTS;
            let segments = text.parse::<usize>().ok().filter(|value| (1..=max).contains(value));
            Some(segments.ok_or_else(|| UiError::InvalidParam(format!("Curve segments needs a whole number from 1 to {max}.")))?)
        };
    }
    Ok(fit)
}

fn read_r_squared_threshold(app: &crate::UiApp, current: Option<f64>) -> Result<Option<f64>, UiError> {
    let Some(text) = app.interaction.text_field_buffers.get(R_SQUARED_THRESHOLD_INPUT).map(|buf| buf.text.trim()) else {
        return Ok(current);
    };
    if text.is_empty() {
        return Ok(None);
    }
    crate::grid_view::parse_localized_number_input(text, &app.locale_preset)
        .filter(|value| (0.0..=1.0).contains(value))
        .map(Some)
        .ok_or_else(|| UiError::InvalidParam("Enter an R² threshold from 0 to 1 or leave it blank.".to_owned()))
}

/// Synchronize pending linear-regression range and nonlinear R² threshold text buffers into the active `edit_params` draft.
///
/// # Errors
/// Returns [`UiError`] if any buffered numeric input is malformed or inverted.
pub(crate) fn sync_fit_parameter_inputs(app: &mut crate::UiApp) -> Result<(), UiError> {
    let Some(spec) = app.canvas_dialogs.edit_params.draft.as_ref() else {
        return Ok(());
    };
    let kind = match &spec.kind {
        AnalysisKind::LinearRegression(fit) => {
            let fit = read_linear_range_inputs(app, *fit)?;
            AnalysisKind::LinearRegression(fit)
        }
        AnalysisKind::NonlinearRegression(fit) if app.interaction.text_field_buffers.contains_key(R_SQUARED_THRESHOLD_INPUT) => {
            let mut fit = fit.clone();
            fit.flag_r_squared_below = read_r_squared_threshold(app, fit.flag_r_squared_below)?;
            AnalysisKind::NonlinearRegression(fit)
        }
        _ => return Ok(()),
    };
    if let Some(draft) = app.canvas_dialogs.edit_params.draft.as_mut() {
        draft.update_kind(kind);
    }
    Ok(())
}

/// Clear transient linear-range and R² threshold text buffers when closing `EditAnalysisParameters`.
pub(crate) fn clear_fit_parameter_inputs(app: &mut crate::UiApp) {
    app.interaction.text_field_buffers.retain(|id, _| id != R_SQUARED_THRESHOLD_INPUT && !id.starts_with(LINEAR_RANGE_INPUT_PREFIX));
}
