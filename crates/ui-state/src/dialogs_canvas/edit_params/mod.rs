//! `Change Analysis Parameters...` (`Cmd+Shift+P`) dialog state machine and live preview diffing.

mod commit_intents;
mod mutations;
mod state_sync;
mod submethod_memory;

use curvebook_doc::{AnalysisSpec, MultiplicityMethod, OneWayMethod, RepeatedMeasuresDesign, RmSphericityCorrection, SheetId};
use serde::{Deserialize, Serialize};

use super::analyze_dialog::{VariableRoleFilter, default_one_way_param_unpaired, default_outlier_alpha, default_outlier_fdr_q};

pub(super) use submethod_memory::default_true_flag;
pub use submethod_memory::draft_forces_reml_mode;
pub use submethod_memory::toggle_sorted_col;
pub use submethod_memory::{MvCorrelationOptions, TwoGroupSubmethodMemory};
use submethod_memory::{default_edit_tab, default_one_way_param_posthoc};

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
    pub saved_one_way_param_control_column: Option<usize>,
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
    #[serde(default)]
    pub saved_factorial_rm_design: Option<RepeatedMeasuresDesign>,
    #[serde(default)]
    pub saved_factorial_three_way_rm_factors: Option<[bool; 3]>,
    #[serde(default)]
    pub saved_factorial_sphericity: Option<RmSphericityCorrection>,
    /// Original `TwoGroupSpec.equivalence.reason` loaded on open so untouched OK/Apply never
    /// trims or drops a saved whitespace reason.
    #[serde(skip)]
    pub synced_equivalence_reason: Option<Option<String>>,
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
    /// `true` once the user explicitly edits Kaplan–Meier pairwise multiplicity in this modal
    /// session so subsequent cohort/dataset selection changes preserve their choice.
    #[serde(default)]
    pub km_multiplicity_explicit: bool,
    /// Monotonic counter incremented on every `open_for_result` / `open_for_pending_create` so
    /// transient egui modal buffers and field errors never leak across cancel/reopen or direct
    /// sheet-to-sheet switches.
    #[serde(skip)]
    pub open_session_seq: u64,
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
            graph_differences: false,
            graph_ranks: false,
            welch_correction: false,
            role_filter: VariableRoleFilter::All,
            two_group_memory: TwoGroupSubmethodMemory::default(),
            saved_one_way_param_unpaired: default_one_way_param_unpaired(),
            saved_one_way_param_posthoc: default_one_way_param_posthoc(),
            saved_one_way_param_control_column: None,
            saved_non_selected_pairs_posthoc: None,
            saved_rm_geisser_greenhouse: true,
            saved_one_way_rm_lognormal: false,
            saved_outlier_rout_q: default_outlier_fdr_q(),
            saved_outlier_grubbs_alpha: default_outlier_alpha(),
            saved_outlier_grubbs_iterative: false,
            saved_factorial_rm_design: None,
            saved_factorial_three_way_rm_factors: None,
            saved_factorial_sphericity: None,
            synced_equivalence_reason: None,
            schematic_mode: default_schematic_mode(),
            diag_qq_plot: true,
            diag_residuals_plot: true,
            diag_homoscedasticity: true,
            diag_influence_leverage: false,
            synced_diag_qq: None,
            synced_diag_residuals: None,
            synced_diag_homoscedasticity: None,
            synced_diag_influence: None,
            pending_create: false,
            km_multiplicity_explicit: false,
            open_session_seq: 0,
            pending_extract: None,
        }
    }
}
