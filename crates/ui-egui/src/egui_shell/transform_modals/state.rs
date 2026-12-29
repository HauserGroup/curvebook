//! State types and enums for transform and exclusion-with-reason modals.

use curvebook_doc::{
    ErrorPropagationMode, ExtractRoleBindings, MathTransformPreset, PharmacologyTransformPreset, SheetId, SimulationMode, TableKind,
};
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
        // Exact comparisons: a picomolar constant is a real constant, not rounding dust.
        if slope == 1.0 && intercept != 0.0 {
            Some((Self::Add, intercept))
        } else if intercept == 0.0 && slope > 0.0 && slope < 1.0 && (1.0 / slope).is_finite() {
            Some((Self::Divide, 1.0 / slope))
        } else if intercept == 0.0 {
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

/// Selected baseline source mode in the `Remove Baseline` modal.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum BaselineSourceMode {
    #[default]
    ColumnsRowWise,
    ColumnsMean,
    RowRangeMean,
    Constant,
    FirstAndLastLinear,
    OlsLinearWithX,
    PairedEveryOtherColumn,
}

/// Transient UI state for `TransformValues` (X/Y presets, constant-K, pharmacology, hook picker).
#[derive(Debug, Clone, PartialEq)]
pub struct TransformValuesDraft {
    pub constant_k_draft: String,
    pub selected_k_op: Option<ConstantKOp>,
    pub standalone_x_preset: Option<String>,
    pub standalone_y_preset: Option<String>,
    pub conc_unit_factor: f64,
    pub zero_x_substitute_draft: String,
    pub interchange_xy: bool,
    pub standalone_error_propagation: ErrorPropagationMode,
    pub pharmacology_mode: bool,
    pub pharmacology_seeded_x: bool,
    pub standalone_pharmacology_preset: Option<PharmacologyTransformPreset>,
    pub hook_picker_open: bool,
    pub y_more_open: bool,
}

impl Default for TransformValuesDraft {
    fn default() -> Self {
        Self {
            constant_k_draft: String::new(),
            selected_k_op: None,
            standalone_x_preset: None,
            standalone_y_preset: None,
            conc_unit_factor: 1e-6,
            zero_x_substitute_draft: String::new(),
            interchange_xy: false,
            standalone_error_propagation: ErrorPropagationMode::default(),
            pharmacology_mode: false,
            pharmacology_seeded_x: false,
            standalone_pharmacology_preset: None,
            hook_picker_open: false,
            y_more_open: false,
        }
    }
}

/// Transient UI state for `RemoveBaseline`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoveBaselineDraft {
    pub source_mode: BaselineSourceMode,
    pub cols: Vec<usize>,
    pub constant_draft: String,
    pub start_row_draft: String,
    pub end_row_draft: String,
    pub first_k_draft: String,
    pub last_k_draft: String,
    pub op: curvebook_doc::BaselineOperation,
    pub retain_unselected_columns: bool,
}

impl Default for RemoveBaselineDraft {
    fn default() -> Self {
        Self {
            source_mode: BaselineSourceMode::ColumnsRowWise,
            cols: vec![0],
            constant_draft: String::from("0"),
            start_row_draft: String::from("1"),
            end_row_draft: String::from("1"),
            first_k_draft: String::from("1"),
            last_k_draft: String::from("1"),
            op: curvebook_doc::BaselineOperation::Difference,
            retain_unselected_columns: false,
        }
    }
}

/// Transient UI state for `Normalize`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NormalizeDraft {
    pub zero_idx: Option<usize>,
    pub hundred_idx: Option<usize>,
    pub zero_custom_draft: String,
    pub hundred_custom_draft: String,
    pub zero_control_col: usize,
    pub hundred_control_col: usize,
    pub percent: bool,
    pub per_dataset: bool,
}

impl Default for NormalizeDraft {
    fn default() -> Self {
        Self {
            zero_idx: Some(0),
            hundred_idx: Some(0),
            zero_custom_draft: String::from("0"),
            hundred_custom_draft: String::from("100"),
            zero_control_col: 0,
            hundred_control_col: 0,
            percent: true,
            per_dataset: true,
        }
    }
}

/// Transient UI state for `ExtractAndRearrange`.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ExtractRearrangeDraft {
    pub target_kind: Option<TableKind>,
    pub roles: ExtractRoleBindings,
    pub fallback_axis: Option<curvebook_doc::ExtractColumnRef>,
    pub complete_rows_only: bool,
    pub row_title_column: Option<usize>,
    pub include_prefixes: bool,
    pub grouped_subcol_mode: GroupedSubcolRoleMode,
    pub(super) edit_sticky: bool,
    pub(super) preview_cache: Option<(u64, Result<Option<curvebook_transform::MvPivotShapePreview>, String>)>,
}

/// Transient UI state for `MvFilterAndTransform`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct MvFilterDraft {
    pub formula_draft: String,
    pub filter_formula_draft: String,
    pub filter_rows: Vec<MvFilterPredicateRow>,
    pub derived_title_draft: String,
    pub derived_cols: Vec<(String, String)>,
    pub(super) validation_cache: Option<(String, String, Option<String>)>,
}

/// Transient UI state for `Transpose` and `PruneRows`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TransposePruneDraft {
    pub transpose_swap_titles: bool,
    pub prune_every_k_rows: usize,
    pub prune_every_k_draft: String,
    pub prune_average_window: bool,
}

impl Default for TransposePruneDraft {
    fn default() -> Self {
        Self { transpose_swap_titles: true, prune_every_k_rows: 2, prune_every_k_draft: String::from("2"), prune_average_window: false }
    }
}

/// Transient UI state for `Simulate`.
#[derive(Debug, Clone, PartialEq)]
pub struct SimulateDraft {
    pub seed_draft: String,
    pub row_count_draft: String,
    pub replicates_draft: String,
    pub x_min_draft: String,
    pub x_max_draft: String,
    pub equation_id_draft: String,
    pub params_draft: String,
    pub noise_kind: usize,
    pub noise_param_draft: String,
    /// Preserved non-XY simulation mode (`Column` or `Contingency2x2`, `CB-1916`).
    pub simulation_mode: Option<SimulationMode>,
}

impl Default for SimulateDraft {
    fn default() -> Self {
        Self {
            seed_draft: String::from("42"),
            row_count_draft: String::from("13"),
            replicates_draft: String::from("3"),
            x_min_draft: String::from("-9"),
            x_max_draft: String::from("-3"),
            equation_id_draft: String::from("log_agonist_vs_response_4pl"),
            params_draft: String::new(),
            noise_kind: 0,
            noise_param_draft: String::from("5"),
            simulation_mode: None,
        }
    }
}

/// Transient UI state for `RandomSample`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RandomSampleDraft {
    pub sample_size_draft: String,
    pub seed_draft: String,
    pub stratify_col: Option<usize>,
    pub proportional_allocation: bool,
}

impl Default for RandomSampleDraft {
    fn default() -> Self {
        Self { sample_size_draft: String::from("10"), seed_draft: String::from("42"), stratify_col: None, proportional_allocation: true }
    }
}

/// Transient UI state for `ExcludeWithReason`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ExcludeReasonDraft {
    pub reason_draft: String,
    pub note_draft: String,
    pub synced_tag: String,
    pub session_synced: bool,
}

/// Snapshot of editable `TransformValues` fields reconciled on `OK` / `Apply`.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct TransformValuesEditSnapshot {
    pub(super) constant_k_draft: String,
    pub(super) selected_k_op: Option<ConstantKOp>,
    pub(super) zero_x_substitute_draft: String,
    pub(super) interchange_xy: bool,
}

impl TransformValuesEditSnapshot {
    pub(super) fn from_state(state: &TransformModalsEguiState) -> Self {
        Self {
            constant_k_draft: state.values.constant_k_draft.clone(),
            selected_k_op: state.values.selected_k_op,
            zero_x_substitute_draft: state.values.zero_x_substitute_draft.clone(),
            interchange_xy: state.values.interchange_xy,
        }
    }
}

/// Snapshot of editable `ExtractAndRearrange` fields reconciled on `OK` / `Apply`
/// (excluding view-only fields and lazily populated preview/fallback caches).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct ExtractEditSnapshot {
    pub(super) target_kind: Option<TableKind>,
    pub(super) roles: ExtractRoleBindings,
    pub(super) complete_rows_only: bool,
    pub(super) row_title_column: Option<usize>,
    pub(super) include_prefixes: bool,
    pub(super) grouped_subcol_mode: GroupedSubcolRoleMode,
    pub(super) standalone_selected_cols: Vec<usize>,
}

impl ExtractEditSnapshot {
    pub(super) fn from_state(state: &TransformModalsEguiState) -> Self {
        Self {
            target_kind: state.extract.target_kind,
            roles: state.extract.roles.clone(),
            complete_rows_only: state.extract.complete_rows_only,
            row_title_column: state.extract.row_title_column,
            include_prefixes: state.extract.include_prefixes,
            grouped_subcol_mode: state.extract.grouped_subcol_mode,
            standalone_selected_cols: state.standalone_selected_cols.clone(),
        }
    }
}

/// Editable draft baseline captured when an existing transform analysis is hydrated into
/// [`TransformModalsEguiState`], so untouched `OK` / `Apply` commits never rewrite saved specs.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum SyncedTransformEditBaseline {
    TransformValues(TransformValuesEditSnapshot),
    Normalize(NormalizeDraft),
    RemoveBaseline(RemoveBaselineDraft),
    Simulate(SimulateDraft),
    RandomSample(RandomSampleDraft),
    ExtractAndRearrange(ExtractEditSnapshot),
}

impl SyncedTransformEditBaseline {
    pub(super) fn for_kind(kind: TransformModalKind, state: &TransformModalsEguiState) -> Option<Self> {
        match kind {
            TransformModalKind::TransformValues => Some(Self::TransformValues(TransformValuesEditSnapshot::from_state(state))),
            TransformModalKind::Normalize => Some(Self::Normalize(state.normalize.clone())),
            TransformModalKind::RemoveBaseline => Some(Self::RemoveBaseline(state.baseline.clone())),
            TransformModalKind::Simulate => Some(Self::Simulate(state.simulate.clone())),
            TransformModalKind::RandomSample => Some(Self::RandomSample(state.random_sample.clone())),
            TransformModalKind::ExtractAndRearrange => Some(Self::ExtractAndRearrange(ExtractEditSnapshot::from_state(state))),
            TransformModalKind::Transpose | TransformModalKind::PruneRows | TransformModalKind::MvFilterAndTransform => None,
        }
    }

    pub(super) fn matches_state(&self, kind: TransformModalKind, state: &TransformModalsEguiState) -> bool {
        Self::for_kind(kind, state).as_ref() == Some(self)
    }

    pub(super) fn relocalize(&mut self, old_preset: &crate::i18n::LocalePreset, new_preset: &crate::i18n::LocalePreset) {
        match self {
            Self::TransformValues(snap) => {
                super::helpers::relocalize_numeric_draft(&mut snap.constant_k_draft, old_preset, new_preset);
                super::helpers::relocalize_numeric_draft(&mut snap.zero_x_substitute_draft, old_preset, new_preset);
            }
            Self::Normalize(draft) => {
                super::helpers::relocalize_numeric_draft(&mut draft.zero_custom_draft, old_preset, new_preset);
                super::helpers::relocalize_numeric_draft(&mut draft.hundred_custom_draft, old_preset, new_preset);
            }
            Self::RemoveBaseline(draft) => {
                super::helpers::relocalize_numeric_draft(&mut draft.constant_draft, old_preset, new_preset);
            }
            Self::Simulate(draft) => {
                super::helpers::relocalize_numeric_draft(&mut draft.x_min_draft, old_preset, new_preset);
                super::helpers::relocalize_numeric_draft(&mut draft.x_max_draft, old_preset, new_preset);
                super::helpers::relocalize_numeric_draft(&mut draft.noise_param_draft, old_preset, new_preset);
                super::simulate::relocalize_simulate_params_draft(&mut draft.params_draft, old_preset, new_preset);
            }
            Self::RandomSample(_) | Self::ExtractAndRearrange(_) => {}
        }
    }
}

/// Persistent transient UI state for `render_transform_modal` and `render_exclude_with_reason_modal`.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct TransformModalsEguiState {
    pub open_kind: Option<TransformModalKind>,
    pub target_sheet_id: Option<SheetId>,
    pub validation_error: Option<String>,
    pub show_method_reference: bool,
    pub create_new_graph: bool,
    pub active_tab: usize,
    pub standalone_selected_cols: Vec<usize>,
    pub synced_edit_sheet_id: Option<String>,
    pub synced_edit_session_seq: u64,
    pub synced_edit_decimal_sep: Option<char>,
    pub(super) synced_edit_baseline: Option<SyncedTransformEditBaseline>,
    pub synced_standalone_key: Option<(TransformModalKind, Option<SheetId>)>,
    pub pending_standalone_transform_params: Option<Value>,
    pub values: TransformValuesDraft,
    pub baseline: RemoveBaselineDraft,
    pub normalize: NormalizeDraft,
    pub extract: ExtractRearrangeDraft,
    pub mv_filter: MvFilterDraft,
    pub transpose_prune: TransposePruneDraft,
    pub simulate: SimulateDraft,
    pub random_sample: RandomSampleDraft,
    pub exclude: ExcludeReasonDraft,
}
