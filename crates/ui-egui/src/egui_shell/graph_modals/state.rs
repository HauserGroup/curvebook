//! Public state and schema types for graph & page-layout configuration modals.

use curvebook_chart::ChartScene;
use curvebook_doc::{
    ColorChannelMapping, ErrorBarMetric, GraphKind, GraphSpec, MultivariatePlotMode, SheetId, SizeChannelMapping, SummaryMeasure,
    SurvivalDisplayMetric,
};

use crate::dialogs_canvas::{ActiveDialog, GraphTypeOption};

use super::super::unit_spinners::{ScrubUnitFieldState, ScrubUnitKind};

/// Family filter pill inside `Change Graph Type`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum GraphTypeFamily {
    #[default]
    Recommended,
    All,
    Xy,
    ColumnAndGrouped,
    SurvivalAndParts,
    MultivariateAndDiag,
}

impl GraphTypeFamily {
    pub const ALL: [Self; 6] = [Self::Recommended, Self::All, Self::Xy, Self::ColumnAndGrouped, Self::SurvivalAndParts, Self::MultivariateAndDiag];

    #[must_use]
    pub(super) const fn slug(self) -> &'static str {
        match self {
            Self::Recommended => "recommended",
            Self::All => "all",
            Self::Xy => "xy",
            Self::ColumnAndGrouped => "column_grouped",
            Self::SurvivalAndParts => "survival_parts",
            Self::MultivariateAndDiag => "mv_diag",
        }
    }

    #[must_use]
    pub(super) const fn label(self) -> &'static str {
        match self {
            Self::Recommended => "Recommended",
            Self::All => "All",
            Self::Xy => "XY",
            Self::ColumnAndGrouped => "Column / Grouped",
            Self::SurvivalAndParts => "Survival / Parts",
            Self::MultivariateAndDiag => "MV / Diagnostic",
        }
    }

    #[must_use]
    pub(super) const fn matches(self, opt: &GraphTypeOption) -> bool {
        match self {
            Self::Recommended | Self::All => true,
            Self::Xy => matches!(opt.graph_kind, GraphKind::Xy),
            Self::ColumnAndGrouped => {
                matches!(opt.graph_kind, GraphKind::Column | GraphKind::Grouped | GraphKind::Contingency | GraphKind::Histogram)
            }
            Self::SurvivalAndParts => matches!(opt.graph_kind, GraphKind::Survival | GraphKind::PartsOfWhole),
            Self::MultivariateAndDiag => matches!(opt.graph_kind, GraphKind::MultipleVariables | GraphKind::Diagnostic(_)),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub(super) struct CachedPreviewPrimitive {
    pub(super) local_fill_mesh: Option<egui::Mesh>,
    pub(super) local_stroke: Option<(Vec<egui::Pos2>, bool, egui::Stroke)>,
}

#[derive(Debug, Clone, PartialEq)]
pub(super) struct CachedPreviewScenePolys {
    pub(super) paper_w_q: i32,
    pub(super) paper_h_q: i32,
    pub(super) primitives: Vec<CachedPreviewPrimitive>,
}

/// Memoized live preview `ChartScene` inside `Change Graph Type` (`AUD-10-54`).
#[derive(Debug, Clone, PartialEq)]
pub(super) struct GraphTypePreviewCache {
    pub(super) graph_sheet_id: SheetId,
    pub(super) selected_option_id: String,
    pub(super) summary_measure: SummaryMeasure,
    pub(super) error_bar_metric: ErrorBarMetric,
    /// `(enabled, picked by the user)`; both change what the preview draws.
    pub(super) error_bar_choice: (bool, bool),
    pub(super) survival_metric: SurvivalDisplayMetric,
    pub(super) survival_staircase: bool,
    pub(super) survival_error_display: Option<ErrorBarMetric>,
    pub(super) source_spec: GraphSpec,
    pub(super) undo_depth: usize,
    pub(super) redo_depth: usize,
    pub(super) sheet_counts: (usize, usize, usize),
    pub(super) compiled: Result<ChartScene, String>,
    pub(super) mesh_cache: Option<CachedPreviewScenePolys>,
}

/// Persistent transient UI state for `graph_modals`.
#[derive(Debug, Clone, PartialEq)]
pub struct GraphModalEguiState {
    pub graph_type_family: GraphTypeFamily,
    pub graph_type_show_all: bool,
    pub(super) change_graph_type_last_sheet_id: Option<String>,
    pub(super) graph_type_preview_cache: Option<GraphTypePreviewCache>,
    pub(super) mesh_rebuild_count: usize,
    pub mv_min_radius_spinner: ScrubUnitFieldState,
    pub mv_max_radius_spinner: ScrubUnitFieldState,
    pub cld_font_spinner: ScrubUnitFieldState,
    pub cld_offset_spinner: ScrubUnitFieldState,
    pub eq_font_spinner: ScrubUnitFieldState,
    pub pts_size_spinner: ScrubUnitFieldState,
    pub pts_border_spinner: ScrubUnitFieldState,
    pub page_callout_draft: String,
    pub(super) page_layout_last_sheet_id: Option<String>,
    pub(super) last_modal_session_key: Option<(ActiveDialog, u64)>,
    pub(super) bubble_saved_cat_summary: Option<MultivariatePlotMode>,
    pub(super) bubble_saved_color_uniform: Option<ColorChannelMapping>,
    pub(super) bubble_saved_color_cat: Option<ColorChannelMapping>,
    pub(super) bubble_saved_color_cont: Option<ColorChannelMapping>,
    pub(super) bubble_saved_size_const: Option<SizeChannelMapping>,
    pub(super) bubble_saved_size_var: Option<SizeChannelMapping>,
}

impl Default for GraphModalEguiState {
    fn default() -> Self {
        Self {
            graph_type_family: GraphTypeFamily::Recommended,
            graph_type_show_all: false,
            change_graph_type_last_sheet_id: None,
            graph_type_preview_cache: None,
            mesh_rebuild_count: 0,
            mv_min_radius_spinner: ScrubUnitFieldState::new(ScrubUnitKind::Points),
            mv_max_radius_spinner: ScrubUnitFieldState::new(ScrubUnitKind::Points),
            cld_font_spinner: ScrubUnitFieldState::new(ScrubUnitKind::Points),
            cld_offset_spinner: ScrubUnitFieldState::new(ScrubUnitKind::Points),
            eq_font_spinner: ScrubUnitFieldState::new(ScrubUnitKind::Points),
            pts_size_spinner: ScrubUnitFieldState::new(ScrubUnitKind::Points),
            pts_border_spinner: ScrubUnitFieldState::new(ScrubUnitKind::Points),
            page_callout_draft: String::new(),
            page_layout_last_sheet_id: None,
            last_modal_session_key: None,
            bubble_saved_cat_summary: None,
            bubble_saved_color_uniform: None,
            bubble_saved_color_cat: None,
            bubble_saved_color_cont: None,
            bubble_saved_size_const: None,
            bubble_saved_size_var: None,
        }
    }
}

fn reset_scrub_spinner(spinner: &mut ScrubUnitFieldState) {
    spinner.editing = false;
    spinner.dragging = false;
    spinner.stepping = false;
    spinner.draft_text.clear();
    spinner.opened_draft_text.clear();
    spinner.last_committed_value = None;
}

impl GraphModalEguiState {
    #[must_use]
    pub(super) const fn any_spinner_editing(&self) -> bool {
        self.mv_min_radius_spinner.editing
            || self.mv_max_radius_spinner.editing
            || self.cld_font_spinner.editing
            || self.cld_offset_spinner.editing
            || self.eq_font_spinner.editing
            || self.pts_size_spinner.editing
            || self.pts_border_spinner.editing
    }

    pub(super) fn clear_bubble_toggle_memory(&mut self) {
        self.bubble_saved_cat_summary = None;
        self.bubble_saved_color_uniform = None;
        self.bubble_saved_color_cat = None;
        self.bubble_saved_color_cont = None;
        self.bubble_saved_size_const = None;
        self.bubble_saved_size_var = None;
    }

    pub(super) fn reset_all_spinners(&mut self) {
        for spinner in [
            &mut self.mv_min_radius_spinner,
            &mut self.mv_max_radius_spinner,
            &mut self.cld_font_spinner,
            &mut self.cld_offset_spinner,
            &mut self.eq_font_spinner,
            &mut self.pts_size_spinner,
            &mut self.pts_border_spinner,
        ] {
            reset_scrub_spinner(spinner);
        }
    }
}

/// Return `true` when `app.canvas_dialogs.active_dialog` belongs to `graph_modals`.
#[must_use]
pub const fn is_graph_modal_active(dialog: &ActiveDialog) -> bool {
    matches!(
        dialog,
        ActiveDialog::ChangeGraphType { .. }
            | ActiveDialog::PairwiseComparisons { .. }
            | ActiveDialog::BubblePlotInspector { .. }
            | ActiveDialog::ApplyStyleFrom { .. }
            | ActiveDialog::ApplyPipeline { .. }
            | ActiveDialog::FormatSelectedPoints { .. }
            | ActiveDialog::InsertModelEquation { .. }
            | ActiveDialog::PageLayoutComposer { .. }
            | ActiveDialog::CreateGraph { .. }
            | ActiveDialog::EqualizeScaling { .. }
            | ActiveDialog::FormatEmbeddedTable { .. }
            | ActiveDialog::FormatImage { .. }
    )
}
