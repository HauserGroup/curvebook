//! `Analyze...` dialog state machine, variable role filters, duplicate prompts, and candidate collection.

mod build_intent;
mod candidates;
mod selection;

use curvebook_doc::{
    BaselineOperation, ClusterDistance, ClusterLinkage, ContingencyMethod, CorrelationMethod, CoxTieMethod, ErrorPropagationMode, FitMethod,
    GlmFamily, MathTransformPreset, MultiplicityMethod, OneWayMethod, PValueStackMethod, ParameterRule, RepeatedMeasuresDesign, ResidualCovariance,
    SheetId, SubcolumnAggregation, SumOfSquaresType, TableKind, VariableRole, WeightingScheme,
};
use curvebook_palette::Rgba8;
use serde::{Deserialize, Serialize};

use crate::theme::UiThemeSpec;

use super::analysis_catalog::AnalysisCategory;
use super::edit_params::{MvCorrelationOptions, default_true_flag};

pub use candidates::{collect_variable_candidates, format_duplicate_result_labels};

/// Filter rule applied to `MultipleVariables` column pickers in analysis and bubble dialogs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum VariableRoleFilter {
    #[default]
    All,
    ContinuousOnly,
    CategoricalOnly,
    LabelOnly,
    CalculatedOnly,
    NumericForModeling,
}

impl VariableRoleFilter {
    #[must_use]
    pub const fn matches(self, role: VariableRole) -> bool {
        match self {
            Self::All => true,
            Self::ContinuousOnly => matches!(role, VariableRole::Continuous),
            Self::CategoricalOnly => matches!(role, VariableRole::Categorical),
            Self::LabelOnly => matches!(role, VariableRole::Label),
            Self::CalculatedOnly => matches!(role, VariableRole::Calculated),
            Self::NumericForModeling => matches!(role, VariableRole::Continuous | VariableRole::Calculated),
        }
    }

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::All => "All Variables",
            Self::ContinuousOnly => "Continuous",
            Self::CategoricalOnly => "Categorical",
            Self::LabelOnly => "Label",
            Self::CalculatedOnly => "Calculated",
            Self::NumericForModeling => "Numeric (Continuous + Calculated)",
        }
    }

    /// Parse a canonical role-filter slug (`all`, `continuous`, `categorical`, `label`, `calculated`, `numeric`).
    #[must_use]
    pub fn from_slug(slug: &str) -> Option<Self> {
        match slug.trim().to_ascii_lowercase().as_str() {
            "all" => Some(Self::All),
            "continuous" => Some(Self::ContinuousOnly),
            "categorical" => Some(Self::CategoricalOnly),
            "label" => Some(Self::LabelOnly),
            "calculated" => Some(Self::CalculatedOnly),
            "numeric" | "numeric_for_modeling" => Some(Self::NumericForModeling),
            _ => None,
        }
    }
}

/// Contrasting badge foreground ink (`BLACK` or `WHITE`) for a [`variable_role_color`] fill.
#[must_use]
pub const fn variable_role_badge_fg(bg: Rgba8) -> Rgba8 {
    let luma = (bg.r as u32) * 299 + (bg.g as u32) * 587 + (bg.b as u32) * 114;
    if luma >= 145_000 { Rgba8::BLACK } else { Rgba8::WHITE }
}

/// Short badge text for a typed variable role (`MultipleVariablesTable`).
#[must_use]
pub const fn variable_role_badge(role: VariableRole) -> &'static str {
    match role {
        VariableRole::Continuous => "NUM",
        VariableRole::Categorical => "CAT",
        VariableRole::Label => "LBL",
        VariableRole::Calculated => "FX=",
    }
}

/// Theme-aware badge fill colour for a typed variable role.
#[must_use]
pub const fn variable_role_color(role: VariableRole, theme: &UiThemeSpec) -> Rgba8 {
    match role {
        VariableRole::Continuous => theme.text_primary,
        VariableRole::Categorical => Rgba8::rgb(0xD5, 0x5E, 0x00),
        VariableRole::Label => Rgba8::rgb(0x88, 0x44, 0x99),
        VariableRole::Calculated => theme.link_green,
    }
}

/// Metadata row representing one variable/column selectable in role-filtered pickers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VariableCandidate {
    pub col_index: usize,
    pub title: String,
    pub role: VariableRole,
    pub role_inferred: bool,
    pub selected: bool,
    pub is_response: bool,
}

/// Response column choice remembered across a detour through `stats.pcr`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ResponseChoice {
    pub explicit: Option<usize>,
    pub flagged: Option<usize>,
}

/// Resolution chosen by the user when an analysis of the same family already exists on a table.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum AnalyzeDuplicateChoice {
    ModifyExisting(SheetId),
    CreateNew,
}

/// Radio choice in the re-analysis disambiguation prompt (`DuplicateAnalysisPrompt`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum DuplicateChoice {
    ModifyExisting,
    #[default]
    CreateNew,
}

/// Explicit concentration scale chosen by the user for dose–response curve fitting (`R10.39`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum DoseResponseXScale {
    /// Concentration values are entered directly on a linear/raw scale (e.g., 0.01, 1, 100).
    Raw,
    /// Concentration values are already entered as `log10(concentration)` (e.g., -9 to -4).
    #[default]
    LogTransformed,
}

/// Interactive state for the searchable `Analyze...` dialog (`docs/evidence/user-interface.md`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AnalyzeDialogState {
    pub source_sheet_id: Option<SheetId>,
    pub source_table_kind: Option<TableKind>,
    /// Whether the source is a Column table whose rows are matched subjects.
    #[serde(default)]
    pub source_is_matched: bool,
    #[serde(default)]
    pub extracted_result_tab_id: Option<String>,
    pub search_query: String,
    pub category_filter: Option<AnalysisCategory>,
    #[serde(default)]
    pub show_all_analyses: bool,
    #[serde(default)]
    pub dose_response_x_scale: DoseResponseXScale,
    #[serde(default)]
    pub dose_response_x_scale_explicit: bool,
    pub selected_entry_id: Option<String>,
    pub selected_data_sets: Vec<usize>,
    pub variable_candidates: Vec<VariableCandidate>,
    pub role_filter: VariableRoleFilter,
    pub equation_id: String,
    #[serde(flatten)]
    pub mv_corr: MvCorrelationOptions,
    #[serde(default)]
    pub transform_x: Option<MathTransformPreset>,
    #[serde(default = "default_transform_y")]
    pub transform_y: Option<MathTransformPreset>,
    #[serde(default)]
    pub transform_error_propagation: ErrorPropagationMode,
    #[serde(default)]
    pub transform_formula: Option<String>,
    #[serde(default = "default_transform_target_archetype")]
    pub transform_target_archetype: TableKind,
    #[serde(default = "default_baseline_columns")]
    pub baseline_columns: Vec<usize>,
    #[serde(default = "default_baseline_operation")]
    pub baseline_operation: BaselineOperation,
    #[serde(default)]
    pub mv_group_column: Option<usize>,
    #[serde(default)]
    pub mv_response_column: Option<usize>,
    #[serde(default)]
    pub contingency_method: Option<ContingencyMethod>,
    #[serde(default)]
    pub contingency_null_proportion: Option<f64>,
    #[serde(default)]
    pub contingency_expected_proportions: Option<Vec<f64>>,
    #[serde(default)]
    pub factorial_three_way: bool,
    #[serde(default)]
    pub factorial_repeated_measures: RepeatedMeasuresDesign,
    #[serde(default)]
    pub factorial_residual_covariance: ResidualCovariance,
    #[serde(default)]
    pub factorial_ss_type: SumOfSquaresType,
    #[serde(default)]
    pub factorial_multiplicity: MultiplicityMethod,
    #[serde(default)]
    pub cluster_distance: ClusterDistance,
    #[serde(default)]
    pub cluster_linkage: ClusterLinkage,
    #[serde(default)]
    pub cluster_k_means_k: Option<usize>,
    #[serde(default)]
    pub cluster_k_sweep_max: Option<usize>,
    #[serde(default = "default_true_flag")]
    pub pca_standardize: bool,
    #[serde(default)]
    pub corr_spearman_rank: bool,
    #[serde(default)]
    pub corr_method: Option<CorrelationMethod>,
    #[serde(default = "default_imputation_m")]
    pub imputation_m: usize,
    #[serde(default)]
    pub glm_family: GlmFamily,
    #[serde(default)]
    pub glm_reference_levels: Vec<(usize, String)>,
    #[serde(default = "default_true_flag")]
    pub glm_compute_vif: bool,
    #[serde(default)]
    pub cox_time_column: Option<usize>,
    #[serde(default)]
    pub cox_status_column: Option<usize>,
    #[serde(default)]
    pub cox_predictor_columns: Vec<usize>,
    #[serde(default)]
    pub cox_tie_method: CoxTieMethod,
    #[serde(default)]
    pub cox_reference_levels: Vec<(usize, String)>,
    #[serde(default)]
    pub km_mv_time_column: Option<usize>,
    #[serde(default)]
    pub km_mv_status_column: Option<usize>,
    #[serde(default = "default_true_flag")]
    pub km_log_rank_mantel_cox: bool,
    #[serde(default)]
    pub km_gehan_breslow_wilcoxon: bool,
    #[serde(default)]
    pub km_trend_test: bool,
    #[serde(default)]
    pub km_multiplicity_method: MultiplicityMethod,
    #[serde(default)]
    pub custom_dsl: Option<String>,
    #[serde(default)]
    pub fit_method: FitMethod,
    #[serde(default)]
    pub fit_weighting: WeightingScheme,
    #[serde(default)]
    pub parameter_rules: Vec<ParameterRule>,
    #[serde(default)]
    pub mv_x_columns: Vec<usize>,
    #[serde(default)]
    pub mv_y_column: Option<usize>,
    #[serde(default)]
    pub mv_group_columns: Vec<usize>,
    #[serde(default)]
    pub sample_seed: Option<u64>,
    #[serde(default = "default_sample_size")]
    pub sample_size: usize,
    #[serde(default)]
    pub sample_stratify_column: Option<usize>,
    #[serde(default = "default_true_flag")]
    pub sample_proportional: bool,
    #[serde(default)]
    pub descriptive_aggregation: SubcolumnAggregation,
    #[serde(default)]
    pub descriptive_custom_upper_percentile: Option<f64>,
    #[serde(default)]
    pub descriptive_run_normality_battery: bool,
    #[serde(default = "default_descriptive_visible_metrics")]
    pub descriptive_visible_metrics: curvebook_doc::DescriptiveMetricVisibility,
    #[serde(default)]
    pub descriptive_significant_digits: Option<u8>,
    #[serde(default)]
    pub descriptive_save_as_default: bool,
    #[serde(default)]
    pub pvalue_stack_method: PValueStackMethod,
    #[serde(default = "default_pvalue_stack_threshold")]
    pub pvalue_stack_threshold: f64,
    #[serde(default)]
    pub pvalue_stack_column: Option<usize>,
    #[serde(default)]
    pub compute_effect_sizes: Option<bool>,
    #[serde(default = "default_outlier_method")]
    pub outlier_method: String,
    #[serde(default = "default_outlier_alpha")]
    pub outlier_alpha: f64,
    #[serde(default = "default_outlier_fdr_q")]
    pub outlier_fdr_q_percent: f64,
    #[serde(default)]
    pub outlier_iterative: bool,
    #[serde(skip)]
    pub explicit_response_column: Option<usize>,
    /// Response choice held while `stats.pcr` is active, so leaving PCR restores the model the user had before.
    #[serde(skip)]
    pub response_before_pcr: Option<ResponseChoice>,
    #[serde(skip)]
    pub force_create_new_once: bool,
    /// Monotonic counter incremented on every open so the UI reliably re-arms initial search focus.
    #[serde(skip)]
    pub open_generation: u64,
    #[serde(default)]
    pub collapsed_categories: Vec<String>,
    #[serde(default)]
    pub duplicate_choice: DuplicateChoice,
    #[serde(default)]
    pub duplicate_target_id: Option<String>,
}

fn default_outlier_method() -> String {
    String::from("rout")
}

pub(super) const fn default_outlier_alpha() -> f64 {
    0.05
}

pub(super) const fn default_outlier_fdr_q() -> f64 {
    1.0
}

pub(super) const fn default_one_way_param_unpaired() -> OneWayMethod {
    OneWayMethod::WelchAnova
}

const fn default_pvalue_stack_threshold() -> f64 {
    0.05
}

const fn default_transform_y() -> Option<MathTransformPreset> {
    Some(MathTransformPreset::Log10)
}

const fn default_transform_target_archetype() -> TableKind {
    TableKind::Column
}

fn default_baseline_columns() -> Vec<usize> {
    vec![0]
}

const fn default_baseline_operation() -> BaselineOperation {
    BaselineOperation::Difference
}

const fn default_imputation_m() -> usize {
    5
}

const fn default_descriptive_visible_metrics() -> curvebook_doc::DescriptiveMetricVisibility {
    curvebook_doc::DescriptiveMetricVisibility::default_for_new_analysis()
}

const fn default_sample_size() -> usize {
    10
}

impl Default for AnalyzeDialogState {
    fn default() -> Self {
        Self {
            source_sheet_id: None,
            source_table_kind: None,
            source_is_matched: false,
            extracted_result_tab_id: None,
            search_query: String::new(),
            category_filter: None,
            show_all_analyses: false,
            dose_response_x_scale: DoseResponseXScale::LogTransformed,
            dose_response_x_scale_explicit: false,
            selected_entry_id: None,
            selected_data_sets: Vec::new(),
            variable_candidates: Vec::new(),
            role_filter: VariableRoleFilter::All,
            equation_id: String::new(),
            mv_corr: MvCorrelationOptions::default(),
            transform_x: None,
            transform_y: default_transform_y(),
            transform_error_propagation: ErrorPropagationMode::ReplicateEndpoints,
            transform_formula: None,
            transform_target_archetype: default_transform_target_archetype(),
            baseline_columns: default_baseline_columns(),
            baseline_operation: default_baseline_operation(),
            mv_group_column: None,
            mv_response_column: None,
            contingency_method: None,
            contingency_null_proportion: None,
            contingency_expected_proportions: None,
            factorial_three_way: false,
            factorial_repeated_measures: RepeatedMeasuresDesign::None,
            factorial_residual_covariance: ResidualCovariance::CompoundSymmetry,
            factorial_ss_type: SumOfSquaresType::TypeIII,
            factorial_multiplicity: MultiplicityMethod::None,
            cluster_distance: ClusterDistance::Euclidean,
            cluster_linkage: ClusterLinkage::Ward,
            cluster_k_means_k: Some(3),
            cluster_k_sweep_max: None,
            pca_standardize: true,
            corr_spearman_rank: false,
            corr_method: None,
            imputation_m: default_imputation_m(),
            glm_family: GlmFamily::Linear,
            glm_reference_levels: Vec::new(),
            glm_compute_vif: true,
            cox_time_column: None,
            cox_status_column: None,
            cox_predictor_columns: Vec::new(),
            cox_tie_method: CoxTieMethod::Efron,
            cox_reference_levels: Vec::new(),
            km_mv_time_column: None,
            km_mv_status_column: None,
            km_log_rank_mantel_cox: true,
            km_gehan_breslow_wilcoxon: false,
            km_trend_test: false,
            km_multiplicity_method: MultiplicityMethod::None,
            custom_dsl: None,
            fit_method: FitMethod::LeastSquares,
            fit_weighting: WeightingScheme::None,
            parameter_rules: Vec::new(),
            mv_x_columns: Vec::new(),
            mv_y_column: None,
            mv_group_columns: Vec::new(),
            sample_seed: None,
            sample_size: default_sample_size(),
            sample_stratify_column: None,
            sample_proportional: true,
            descriptive_aggregation: SubcolumnAggregation::RowMeans,
            descriptive_custom_upper_percentile: None,
            descriptive_run_normality_battery: false,
            descriptive_visible_metrics: curvebook_doc::DescriptiveMetricVisibility::default_for_new_analysis(),
            descriptive_significant_digits: None,
            descriptive_save_as_default: false,
            pvalue_stack_method: PValueStackMethod::default(),
            pvalue_stack_threshold: default_pvalue_stack_threshold(),
            pvalue_stack_column: None,
            compute_effect_sizes: None,
            outlier_method: default_outlier_method(),
            outlier_alpha: default_outlier_alpha(),
            outlier_fdr_q_percent: default_outlier_fdr_q(),
            outlier_iterative: false,
            explicit_response_column: None,
            response_before_pcr: None,
            force_create_new_once: false,
            open_generation: 0,
            collapsed_categories: Vec::new(),
            duplicate_choice: DuplicateChoice::CreateNew,
            duplicate_target_id: None,
        }
    }
}
