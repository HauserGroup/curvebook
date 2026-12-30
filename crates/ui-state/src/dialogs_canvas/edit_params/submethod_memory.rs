//! Sub-method memory, multivariate correlation/PCA options, and REML/PCR helper predicates.

use curvebook_doc::{AnalysisKind, AnalysisSpec, MultiplicityMethod, OneWayMethod, RepeatedMeasuresDesign, ResidualCovariance, TwoGroupMethod};
use serde::{Deserialize, Serialize};

use crate::error::UiError;

pub(in crate::dialogs_canvas) const fn default_tg_param_unpaired() -> TwoGroupMethod {
    TwoGroupMethod::WelchT
}

pub(in crate::dialogs_canvas) const fn default_tg_param_paired() -> TwoGroupMethod {
    TwoGroupMethod::PairedT
}

pub(in crate::dialogs_canvas) const fn default_tg_nonparam_unpaired() -> TwoGroupMethod {
    TwoGroupMethod::MannWhitneyU
}

pub(in crate::dialogs_canvas) const fn default_tg_nonparam_paired() -> TwoGroupMethod {
    TwoGroupMethod::WilcoxonSignedRank
}

pub(super) const fn default_one_way_param_posthoc() -> MultiplicityMethod {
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
            TwoGroupMethod::UnpairedT
            | TwoGroupMethod::WelchT
            | TwoGroupMethod::LognormalUnpairedT
            | TwoGroupMethod::LognormalWelchT
            | TwoGroupMethod::YuenT => {
                self.saved_two_group_param_unpaired = method;
            }
            TwoGroupMethod::PairedT | TwoGroupMethod::RatioPairedT | TwoGroupMethod::PairedYuenT => {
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
            TwoGroupMethod::OneSampleWilcoxon { .. } => {}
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

pub(in crate::dialogs_canvas) const fn two_group_is_paired(method: TwoGroupMethod) -> bool {
    method.is_paired()
}

pub(in crate::dialogs_canvas) const fn two_group_is_gaussian(method: TwoGroupMethod) -> bool {
    method.is_gaussian()
}

pub(in crate::dialogs_canvas) fn check_pcr_target_leakage(col: usize, blocked: bool) -> Result<(), UiError> {
    if blocked {
        return Err(UiError::InvalidParam(format!(
            "Column {col} is checked as a PCA input predictor and cannot be selected as PCR outcome (target leakage guard)."
        )));
    }
    Ok(())
}

/// Toggle `col` inside a sorted `Vec<usize>`, returning `true` if inserted or `false` if removed.
pub fn toggle_sorted_col(cols: &mut Vec<usize>, col: usize) -> bool {
    if let Some(pos) = cols.iter().position(|&c| c == col) {
        let _ = cols.try_remove(pos);
        false
    } else {
        cols.push(col);
        cols.sort_unstable();
        true
    }
}

/// Shared multivariate, PCA/PCR, and correlation dialog options embedded via `#[serde(flatten)]`
/// into both [`super::super::AnalyzeDialogState`] and [`super::EditAnalysisParametersState`].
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

pub fn draft_forces_reml_mode(spec: &AnalysisSpec) -> bool {
    match &spec.kind {
        AnalysisKind::OneWayAnova(a) => {
            matches!(a.method, OneWayMethod::RepeatedMeasures { .. } | OneWayMethod::LognormalRepeatedMeasures { .. })
                && (a.mixed_effects_reml || a.residual_covariance != ResidualCovariance::CompoundSymmetry)
        }
        AnalysisKind::FactorialAnova(f) => {
            let any_rm = f.repeated_measures != RepeatedMeasuresDesign::None
                || (f.three_way && f.three_way_rm_factors.is_some_and(|flags| flags.iter().any(|&v| v)));
            any_rm
                && (f.mixed_effects_reml
                    || f.residual_covariance != ResidualCovariance::CompoundSymmetry
                    || (f.three_way && f.three_way_rm_factors.is_none() && f.sphericity_correction == curvebook_doc::RmSphericityCorrection::None))
        }
        _ => false,
    }
}

pub(in crate::dialogs_canvas) fn default_true_flag() -> bool {
    true
}

pub(super) fn default_edit_tab() -> String {
    String::from("experimental_design")
}
