//! State types and enums for transform and exclusion-with-reason modals.

use curvebook_doc::{ErrorPropagationMode, ExtractRoleBindings, MathTransformPreset, PharmacologyTransformPreset, SheetId, TableKind};
use egui::Rect;
use serde_json::Value;

/// Specific data-reshaping / transformation dialog open natively in `egui`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TransformModalKind {
    TransformValues,
    Normalize,
    RemoveBaseline,
    Transpose,
    PruneRows,
    MvFilterAndTransform,
    ExtractAndRearrange,
    Simulate,
    RandomSample,
}

/// Conjunctive row filter row in `MV Filter & Transform`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct MvFilterPredicateRow {
    pub left_col: usize,
    pub op: String,
    pub right_value_or_col: String,
    pub compare_variable: bool,
}

/// Selected constant-K arithmetic mode for `TransformValues` Y transforms.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ConstantKOp {
    /// `Y + K` (`LinearScale { slope: 1.0, intercept: K }`).
    Add,
    /// `Y * K` (`LinearScale { slope: K, intercept: 0.0 }`).
    Multiply,
    /// `Y / K` (`LinearScale { slope: 1.0 / K, intercept: 0.0 }`, requires `K != 0`).
    Divide,
}

impl ConstantKOp {
    pub(super) fn from_slug(slug: &str) -> Option<Self> {
        match slug {
            "affine_k" => Some(Self::Add),
            "multiply_k" => Some(Self::Multiply),
            "divide_k" => Some(Self::Divide),
            _ => None,
        }
    }

    pub(super) fn infer_from_preset(preset: MathTransformPreset) -> Option<(Self, f64)> {
        let MathTransformPreset::LinearScale { slope, intercept } = preset else {
            return None;
        };
        if (slope - 1.0).abs() < 1e-12 && intercept.abs() >= 1e-12 {
            Some((Self::Add, intercept))
        } else if intercept.abs() < 1e-12 && slope > 0.0 && slope < 1.0 {
            Some((Self::Divide, 1.0 / slope))
        } else if intercept.abs() < 1e-12 {
            Some((Self::Multiply, slope))
        } else {
            None
        }
    }
}

/// Subcolumn role mode for `Grouped` target extraction in `ExtractAndRearrange`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum GroupedSubcolRoleMode {
    #[default]
    None,
    Replicate,
    Subject,
}

/// Persistent transient UI state for `render_transform_modal` and `render_exclude_with_reason_modal`.
#[derive(Debug, Clone, PartialEq)]
pub struct TransformModalsEguiState {
    pub open_kind: Option<TransformModalKind>,
    pub target_sheet_id: Option<SheetId>,
    pub active_tab: usize,
    pub formula_draft: String,
    pub filter_formula_draft: String,
    pub constant_k_draft: String,
    pub create_new_graph: bool,
    pub selected_k_op: Option<ConstantKOp>,
    pub synced_edit_sheet_id: Option<String>,
    pub synced_standalone_key: Option<(TransformModalKind, Option<SheetId>)>,
    pub filter_rows: Vec<MvFilterPredicateRow>,
    pub exclude_reason_draft: String,
    pub validation_error: Option<String>,
    pub standalone_x_preset: Option<String>,
    pub standalone_y_preset: Option<String>,
    pub standalone_error_propagation: ErrorPropagationMode,
    pub pharmacology_mode: bool,
    pub standalone_pharmacology_preset: Option<PharmacologyTransformPreset>,
    pub baseline_cols: Vec<usize>,
    pub baseline_op: usize,
    pub derived_title_draft: String,
    pub derived_cols: Vec<(String, String)>,
    pub extract_target_kind: Option<TableKind>,
    pub extract_roles: ExtractRoleBindings,
    pub extract_fallback_axis: Option<curvebook_doc::ExtractColumnRef>,
    pub extract_complete_rows_only: bool,
    pub extract_row_title_column: Option<usize>,
    pub extract_include_prefixes: bool,
    pub extract_grouped_subcol_mode: GroupedSubcolRoleMode,
    pub(super) edit_extract_sticky: bool,
    pub norm_zero_idx: usize,
    pub norm_hundred_idx: usize,
    pub norm_percent: bool,
    pub norm_per_dataset: bool,
    pub hook_picker_open: bool,
    pub exclude_note_draft: String,
    pub synced_exclude_tag: String,
    pub transpose_swap_titles: bool,
    pub prune_every_k_rows: usize,
    pub prune_every_k_draft: String,
    pub prune_average_window: bool,
    pub standalone_selected_cols: Vec<usize>,
    pub sim_seed_draft: String,
    pub sim_row_count_draft: String,
    pub sim_replicates_draft: String,
    pub sim_x_min_draft: String,
    pub sim_x_max_draft: String,
    pub sim_equation_id_draft: String,
    pub sim_params_draft: String,
    pub sim_noise_kind: usize,
    pub sim_noise_param_draft: String,
    pub rand_sample_size_draft: String,
    pub rand_seed_draft: String,
    pub rand_stratify_col: Option<usize>,
    pub rand_proportional_allocation: bool,
    pub exclude_session_synced: bool,
    pub pending_standalone_transform_params: Option<Value>,
    pub(super) extract_preview_cache: Option<(u64, Result<Option<curvebook_transform::MvPivotShapePreview>, String>)>,
}

impl Default for TransformModalsEguiState {
    fn default() -> Self {
        Self {
            open_kind: None,
            target_sheet_id: None,
            active_tab: 0,
            formula_draft: String::new(),
            filter_formula_draft: String::new(),
            constant_k_draft: String::new(),
            create_new_graph: false,
            selected_k_op: None,
            synced_edit_sheet_id: None,
            synced_standalone_key: None,
            filter_rows: Vec::new(),
            exclude_reason_draft: String::new(),
            validation_error: None,
            standalone_x_preset: None,
            standalone_y_preset: None,
            standalone_error_propagation: ErrorPropagationMode::default(),
            pharmacology_mode: false,
            standalone_pharmacology_preset: None,
            baseline_cols: Vec::new(),
            baseline_op: 0,
            derived_title_draft: String::new(),
            derived_cols: Vec::new(),
            extract_target_kind: None,
            extract_roles: ExtractRoleBindings::default(),
            extract_fallback_axis: None,
            extract_complete_rows_only: false,
            extract_row_title_column: None,
            extract_include_prefixes: false,
            extract_grouped_subcol_mode: GroupedSubcolRoleMode::None,
            edit_extract_sticky: false,
            norm_zero_idx: 0,
            norm_hundred_idx: 0,
            norm_percent: true,
            norm_per_dataset: true,
            hook_picker_open: false,
            exclude_note_draft: String::new(),
            synced_exclude_tag: String::new(),
            transpose_swap_titles: true,
            prune_every_k_rows: 2,
            prune_every_k_draft: String::from("2"),
            prune_average_window: false,
            standalone_selected_cols: Vec::new(),
            sim_seed_draft: String::from("42"),
            sim_row_count_draft: String::from("13"),
            sim_replicates_draft: String::from("3"),
            sim_x_min_draft: String::from("-9"),
            sim_x_max_draft: String::from("-3"),
            sim_equation_id_draft: String::from("hill_4pl"),
            sim_params_draft: String::new(),
            sim_noise_kind: 0,
            sim_noise_param_draft: String::from("5"),
            rand_sample_size_draft: String::from("5"),
            rand_seed_draft: String::from("42"),
            rand_stratify_col: None,
            rand_proportional_allocation: true,
            exclude_session_synced: false,
            pending_standalone_transform_params: None,
            extract_preview_cache: None,
        }
    }
}

/// Frame geometry and modal capture report emitted by transform modals.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct TransformModalFrameReport {
    pub modal_open: bool,
    pub dialog_rect_pt: Option<Rect>,
    pub outside_click_captured: bool,
    pub outside_wheel_captured: bool,
}
