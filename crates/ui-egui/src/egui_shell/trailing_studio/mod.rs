//! Native `egui` 7-context Trailing Studio Dock (`280 pt -> 36 pt`,
//! `docs/planning/gui-layout-spec.md` §6, `R15.3`).
//!
//! Deterministically resolves and renders all seven context-sensitive Studio surfaces:
//! 1. `MultipleVariablesFormula`: MV Variable & Formula Studio (with live colored operand highlights)
//! 2. `TableSelection`: Structured Table & Selection Studio (decimals, linked provenance, subset exclusion/styling)
//! 3. `MetadataHooks`: Metadata & Hooks Studio (`InfoSheet` typed constant editor + downstream `Referenced By` jump list)
//! 4. `ResultsInterpret`: Results Interpret & Diagnostics (`Assumptions`, copyable `Methods`)
//! 5. `GraphInspector`: 5-Tab Graph Inspector (`Data`, `Axes`, `Legends`, `Annotations`, `Canvas` + `More…` modal triggers)
//! 6. `DataPointDrillBack`: Data Point Drill-Back (datum coords, row/col coords, exclude toggle, `Jump to Datasheet Cell`)
//! 7. `PageLayoutComposer`: Page Layout Composer (`85 mm` / `114 mm` / `174 mm` presets, margins, DPI, snap, alignment)

use std::borrow::Cow;
use std::collections::VecDeque;

use curvebook_math::SafeClamp;
mod drill_back;
mod graph_inspector;
mod helpers;
mod metadata_hooks;
pub(in crate::egui_shell) mod mv_formula;
pub(in crate::egui_shell) mod mv_formula_confirm;
mod page_layout;
mod results_interpret;
mod study_design_panel;
mod table_options;
mod table_selection;

use curvebook_doc::{
    AxisSpec, GraphAxisScale, HeatmapLabelSpec, LayoutItem, LayoutSheet, MAX_VOLCANO_AUTO_LABELS, MultivariateGraphEncoding, ProjectDocument, RectPt,
    SheetId, SizeChannelMapping, SubcolumnMode, TableArchetype, VariableSource, VolcanoSpec, XColumnMode,
};
use egui::{Color32, Pos2, Sense, Stroke, Vec2};
use serde_json::{Map, Value, json};

use crate::UiApp;
use crate::egui_shell::column_profile::StudioCaches;
use crate::egui_shell::form_ctx::FormCtx;
use crate::egui_shell::{FrameInspectMeta, PendingUiIntents, ResponsiveShellLayout, ShellRenderCtx, Tokens, UiIntent, inspect_bridge, ui_kit};
use crate::i18n::{is_rtl_locale, tr};
use crate::inspect::ZLayer;

pub use graph_inspector::GraphInspectorEguiState;
pub(crate) use graph_inspector::series_primary_color as graph_inspector_series_color;
pub(in crate::egui_shell) use graph_inspector::{
    apply_palette_intent as apply_graph_palette_intent, common_palette_label as graph_palette_short_label,
};
pub use metadata_hooks::collect_info_downstream_references;
pub use mv_formula::{resolve_formula_operand_highlights, studio_formula_signature};
pub use mv_formula_confirm::{FormulaOverwriteConfirmState, check_formula_overwrite_target, render_formula_overwrite_confirm_modal};
pub use page_layout::arrange_layout_grid_items;
pub use study_design_panel::StudyDesignStudioState;
pub use table_selection::{build_set_display_decimals_payloads, format_data_sheet_structure_summary};

use drill_back::render_data_point_drill_back_studio;
use graph_inspector::render_graph_inspector_studio;
use helpers::{SCROLL_BAR_RESERVE_PT, STUDIO_INNER_PAD, effective_disabled_reason, render_collapsed_rail, surface_localized_title};
use metadata_hooks::render_metadata_hooks_studio;
use mv_formula::render_mv_formula_studio;
use page_layout::render_page_layout_composer_studio;
use results_interpret::render_results_interpret_studio;
use table_selection::render_table_selection_studio;

/// Seven automatic Trailing Studio surfaces defined in `docs/planning/gui-layout-spec.md` §6.1.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum StudioContextSurface {
    MultipleVariablesFormula,
    #[default]
    TableSelection,
    MetadataHooks,
    ResultsInterpret,
    GraphInspector,
    DataPointDrillBack,
    PageLayoutComposer,
}

impl StudioContextSurface {
    /// Stable slug identifying this surface in telemetry and collapsed rail buttons.
    #[must_use]
    pub const fn slug(self) -> &'static str {
        match self {
            Self::MultipleVariablesFormula => "mv_formula",
            Self::TableSelection => "table_selection",
            Self::MetadataHooks => "metadata_hooks",
            Self::ResultsInterpret => "results_interpret",
            Self::GraphInspector => "graph_inspector",
            Self::DataPointDrillBack => "data_point_drill_back",
            Self::PageLayoutComposer => "page_layout_composer",
        }
    }

    /// Canonical vector icon rendered inside the collapsed `36 pt` icon strip (`V8.2`, `V8.7`).
    #[must_use]
    pub const fn rail_icon(self) -> crate::egui_shell::icons::IconId {
        use crate::egui_shell::icons::IconId;
        match self {
            Self::MultipleVariablesFormula => IconId::Function,
            Self::TableSelection => IconId::Table,
            Self::MetadataHooks => IconId::InfoCircleDoc,
            Self::ResultsInterpret => IconId::Sigma,
            Self::GraphInspector => IconId::ScatterCurve,
            Self::DataPointDrillBack => IconId::Crosshair,
            Self::PageLayoutComposer => IconId::LayoutMosaic,
        }
    }
}

/// Active tab inside [`StudioContextSurface::ResultsInterpret`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum ResultsStudioTab {
    #[default]
    Assumptions,
    Methods,
}

/// Active tab inside [`StudioContextSurface::GraphInspector`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum GraphStudioTab {
    #[default]
    Data,
    Axes,
    Legends,
    Annotations,
    Canvas,
}

/// Live colored outline highlight descriptor associating a formula operand with its column color.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MvOperandHighlight {
    pub variable_index: usize,
    pub variable_title: String,
    pub color_rgb: [u8; 3],
    pub color_hex: String,
}

impl MvOperandHighlight {
    /// Convert stored RGB triplet into an `egui::Color32`.
    #[must_use]
    pub const fn color32(&self) -> Color32 {
        Color32::from_rgb(self.color_rgb[0], self.color_rgb[1], self.color_rgb[2]) // design-token-exempt: unpacks per-column user data RGB triplet
    }
}

/// Cached plotted-point summary used by `DataPointDrillBack` without re-compiling scenes every frame.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DrillBackPointEntry {
    pub source_sheet_id: SheetId,
    pub row: usize,
    pub col: usize,
    pub subcol: usize,
    pub series_label: String,
    pub value_summary: String,
    pub x_pt_tenths: i64,
    pub y_pt_tenths: i64,
}

/// Downstream reference item shown in `MetadataHooks`'s `Referenced By` jump list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InfoDownstreamRef {
    pub target_sheet_id: SheetId,
    pub target_title: String,
    pub section_tag: &'static str,
    pub binding_summary: String,
}

/// Pause duration (seconds) before a buffered small-edit burst auto-commits as one undo step (`R17.10`, `#125`).
pub const BUFFERED_EDIT_COMMIT_PAUSE_SECS: f64 = 0.5;

/// Flat, data-driven buffered small-edit operation (one variant per engine command, `R17.10`).
#[derive(Debug, Clone, PartialEq)]
pub enum PendingStudioEditOp {
    GraphSeries { sheet_id: SheetId, series_index: usize, apply_all: bool, field: &'static str, value: f64, anchor: f64 },
    GraphAxis { sheet_id: SheetId, axis_target: u8, segment_index: usize, field: &'static str, value: f64, anchor: f64 },
    GraphSpec { sheet_id: SheetId, field: &'static str, value: f64, anchor: f64 },
    LayoutMargin { sheet_id: SheetId, margin_mm: u16, anchor_margin_mm: u16 },
}

impl PendingStudioEditOp {
    /// Return `true` when the buffered value equals its starting anchor (net no-op, e.g. `+ + - -`).
    #[must_use]
    pub fn is_noop(&self) -> bool {
        match self {
            Self::GraphSeries { value, anchor, .. } | Self::GraphAxis { value, anchor, .. } | Self::GraphSpec { value, anchor, .. } => {
                (*value - *anchor).abs() <= 1e-9
            }
            Self::LayoutMargin { margin_mm, anchor_margin_mm, .. } => margin_mm == anchor_margin_mm,
        }
    }
}

/// Active inspector context snapshot used to detect sheet/tab/series/axis switches and auto-flush.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StudioEditContextKey {
    pub target_sheet_id: Option<SheetId>,
    pub surface: StudioContextSurface,
    pub graph_tab: GraphStudioTab,
    pub series_index: usize,
    pub apply_all_series: bool,
    pub axis_target: u8,
    pub axis_segment: usize,
}

/// Sole timer owner for buffered small-edit bursts in the Trailing Studio (`R17.10`, `#125`).
#[derive(Debug, Clone, PartialEq)]
pub struct PendingStudioEdit {
    pub control_id: &'static str,
    pub context: StudioEditContextKey,
    pub op: PendingStudioEditOp,
    pub last_input_time: f64,
    pub is_stepper: bool,
    pub flush_failed_once: bool,
    pub reset_timer_on_next_frame: bool,
}

/// Live-preview draft held while dragging or typing Panel Width/Height in Page Layout Studio (`GAP-07-06`, `R17.10`).
#[derive(Debug, Clone, PartialEq)]
pub struct LayoutPanelSizeDraft {
    pub sheet_id: SheetId,
    pub item_id: String,
    pub panel_index: usize,
    pub width_pt: f64,
    pub height_pt: f64,
    pub dragging_w: bool,
    pub dragging_h: bool,
    pub editing_w: bool,
    pub editing_h: bool,
}

/// Pending inline confirmation for a guarded `table.setSubcolumnMode` edit in the Table Inspector (`R10.53`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingSubcolumnModeConfirm {
    pub sheet_id: SheetId,
    pub source_mode: SubcolumnMode,
    pub target_mode: SubcolumnMode,
    pub dropped_cells: usize,
    pub dropped_exclusions: usize,
    pub truncated_subcolumn_titles: usize,
    pub semantic_reinterpretation: bool,
    pub has_linked_regions: bool,
    pub affected_point_overrides: usize,
    pub warnings: Vec<String>,
    pub mutation_seq: u64,
}

/// Pending inline confirmation for a lossy `table.setXyMode` edit in the Table Inspector (`R34.8`).
#[derive(Debug, Clone, PartialEq)]
pub struct PendingXyModeConfirm {
    pub sheet_id: SheetId,
    pub source_mode: XColumnMode,
    pub target_mode: XColumnMode,
    pub warnings: Vec<String>,
    pub mutation_seq: u64,
}

/// Persistent draft buffers for inline XY X-column mode controls in the Table Inspector (`R34.8`).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct XyModeStudioDraft {
    pub synced_key: Option<(SheetId, u64, char)>,
    pub start_draft: String,
    pub step_draft: String,
    pub unit_draft: String,
    pub validation_error: Option<String>,
}

/// Persistent draft buffers for collapsible Grouped Structure controls in the Table Inspector (`R34.8`).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct GroupedStructureStudioState {
    pub section_open: bool,
    pub synced_key: Option<(SheetId, u64, char)>,
    pub spacing_enabled: bool,
    pub spacing_draft: String,
    pub spacing_error: Option<String>,
    pub three_way_enabled: bool,
    pub factor_1_name: String,
    pub factor_1_levels: [String; 2],
    pub factor_2_name: String,
    pub factor_2_levels: [String; 2],
    pub three_way_error: Option<String>,
}

/// Persistent `egui_shell` state for the MV Variable & Formula Studio surface.
#[derive(Debug, Clone, PartialEq)]
pub struct MvFormulaStudioState {
    pub formula_draft: String,
    pub selected_col: usize,
    pub sub_tab: usize,
    pub var_filter: String,
    pub fn_filter: String,
    pub selected_fn: String,
    pub title_draft: String,
    pub recode_from: String,
    pub recode_to: String,
    pub operand_highlights: Vec<MvOperandHighlight>,
    pub synced_sheet: Option<SheetId>,
    pub synced_col: Option<usize>,
    pub synced_source: Option<VariableSource>,
    pub draft_dirty: bool,
    pub prev_selected_col: usize,
    pub saved_new_calc_draft: Option<(String, String)>,
    /// Variable titles of `synced_sheet` when it was last shown; the column numbers above count these.
    pub synced_titles: Vec<String>,
    /// Title of the new calculated column that was just applied.
    pub added_title: Option<String>,
    /// Last observed caret position (char offset) inside the studio formula editor.
    pub formula_caret: Option<usize>,
    /// Pending overwrite confirmation dialog when applying a formula to nonempty entered data (`EW-A06`).
    pub overwrite_confirm: Option<FormulaOverwriteConfirmState>,
    eval_cache: Option<mv_formula::MvFormulaEvalCache>,
}

impl MvFormulaStudioState {
    /// Show another formula. The remembered caret belonged to the old text, so the next inserted
    /// function or variable goes at the end.
    fn replace_formula_draft(&mut self, formula: String) {
        self.formula_draft = formula;
        self.formula_caret = None;
    }
}

impl Default for MvFormulaStudioState {
    fn default() -> Self {
        Self {
            formula_draft: String::new(),
            selected_col: 0,
            sub_tab: 0,
            var_filter: String::new(),
            fn_filter: String::new(),
            selected_fn: String::from("ln"),
            title_draft: String::new(),
            recode_from: String::new(),
            recode_to: String::new(),
            operand_highlights: Vec::new(),
            synced_sheet: None,
            synced_col: None,
            synced_source: None,
            draft_dirty: false,
            prev_selected_col: 0,
            saved_new_calc_draft: None,
            synced_titles: Vec::new(),
            added_title: None,
            formula_caret: None,
            overwrite_confirm: None,
            eval_cache: None,
        }
    }
}

/// Persistent `egui_shell` state for the Metadata & Hooks (`InfoSheet`) Studio surface.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct InfoHooksStudioState {
    pub selected_constant: Option<String>,
    pub name_draft: String,
    pub value_draft: String,
    pub units_draft: String,
    pub kind_draft: u8,
    pub synced_key: Option<(SheetId, String, char)>,
    pub synced_mutation_seq: u64,
    pub refs_cache_key: Option<(SheetId, u64)>,
    pub refs_cached: Vec<InfoDownstreamRef>,
}

/// Persistent `egui_shell` state for the Results Interpret & Diagnostics Studio surface.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResultsInterpretStudioState {
    pub severity_flagged_only: bool,
    pub why_default_open: bool,
    pub methods_format: String,
    pub methods_scope: String,
    pub methods_synced_app_format: Option<String>,
    pub methods_synced_app_scope: Option<String>,
    pub last_copied_methods: bool,
    pub last_copied_methods_text: String,
    pub methods_cache_key: Option<(SheetId, u64, String, String)>,
    pub methods_cached_text: String,
}

impl Default for ResultsInterpretStudioState {
    fn default() -> Self {
        Self {
            severity_flagged_only: false,
            why_default_open: false,
            methods_format: String::from("markdown"),
            methods_scope: String::from("methods"),
            methods_synced_app_format: None,
            methods_synced_app_scope: None,
            last_copied_methods: false,
            last_copied_methods_text: String::new(),
            methods_cache_key: None,
            methods_cached_text: String::new(),
        }
    }
}

/// Persistent `egui_shell` state for the Data Point Drill-Back Studio surface.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct DrillBackStudioState {
    pub cache_key: Option<(SheetId, u64)>,
    pub cached_points: Vec<DrillBackPointEntry>,
}

/// Persistent `egui_shell` state for the Page Layout Composer Studio surface.
#[derive(Debug, Clone, PartialEq)]
pub struct PageLayoutStudioState {
    pub margin_mm: u16,
    pub margin_mm_by_sheet: std::collections::BTreeMap<SheetId, u16>,
    pub dpi: u16,
    pub snap_enabled: bool,
    pub section_page_open: bool,
    pub section_arrange_open: bool,
    /// `None` auto-expands Insert on empty layouts and collapses it on populated layouts to stay
    /// within the Inspector control budget; clicking the header or inserting a panel latches `Some`.
    pub section_insert_open: Option<bool>,
    pub panel_size_draft: Option<LayoutPanelSizeDraft>,
    pub preset_menu_open: Option<()>,
}

impl Default for PageLayoutStudioState {
    fn default() -> Self {
        Self {
            margin_mm: 8,
            margin_mm_by_sheet: std::collections::BTreeMap::new(),
            dpi: 300,
            snap_enabled: true,
            section_page_open: true,
            section_arrange_open: true,
            section_insert_open: None,
            panel_size_draft: None,
            preset_menu_open: None,
        }
    }
}

/// Persistent `egui_shell` state for buffered small-edit bursts in the Trailing Studio (`R17.10`).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct BufferedStudioEditsState {
    pub pending_edit: Option<PendingStudioEdit>,
    /// Ordered FIFO of superseded or failed buffered edits waiting to commit ahead of `pending_edit`.
    pub queued_pending_edits: VecDeque<PendingStudioEdit>,
    pub flushing_panel_size_draft: Option<LayoutPanelSizeDraft>,
    /// Ordered FIFO of buffered edits currently in-flight for the active flush/commit batch.
    pub flushing_pending_edits: VecDeque<PendingStudioEdit>,
    pub last_window_focused: Option<bool>,
    pub staged_this_frame: bool,
}

/// Persistent `egui_shell` UI state for the Trailing Studio Dock.
#[derive(Debug, Clone, PartialEq)]
pub struct TrailingStudioEguiState {
    pub results_tab: ResultsStudioTab,
    pub graph_tab: GraphStudioTab,
    pub graph_series_index: usize,
    pub graph_axis_target: u8,
    pub graph_inspector: GraphInspectorEguiState,
    pub selected_subset_rows_summary: String,
    pub table_decimals: Option<u8>,
    pub pending_subcolumn_confirm: Option<PendingSubcolumnModeConfirm>,
    pub pending_xy_mode_confirm: Option<PendingXyModeConfirm>,
    pub xy_mode_draft: XyModeStudioDraft,
    pub grouped_structure: GroupedStructureStudioState,
    pub study_design: StudyDesignStudioState,
    pub mv: MvFormulaStudioState,
    pub info: InfoHooksStudioState,
    pub results: ResultsInterpretStudioState,
    pub drill: DrillBackStudioState,
    pub layout: PageLayoutStudioState,
    pub buffered: BufferedStudioEditsState,
}

impl Default for TrailingStudioEguiState {
    fn default() -> Self {
        Self {
            results_tab: ResultsStudioTab::default(),
            graph_tab: GraphStudioTab::default(),
            graph_series_index: 0,
            graph_axis_target: 1,
            graph_inspector: GraphInspectorEguiState::default(),
            selected_subset_rows_summary: String::new(),
            table_decimals: None,
            pending_subcolumn_confirm: None,
            pending_xy_mode_confirm: None,
            xy_mode_draft: XyModeStudioDraft::default(),
            grouped_structure: GroupedStructureStudioState::default(),
            study_design: StudyDesignStudioState::default(),
            mv: MvFormulaStudioState::default(),
            info: InfoHooksStudioState::default(),
            results: ResultsInterpretStudioState::default(),
            drill: DrillBackStudioState::default(),
            layout: PageLayoutStudioState::default(),
            buffered: BufferedStudioEditsState::default(),
        }
    }
}

fn layout_item_bounds_ref(item: &LayoutItem) -> Option<RectPt> {
    match item {
        LayoutItem::LiveGraph { bounds_pt, .. } | LayoutItem::LiveTable { bounds_pt, .. } | LayoutItem::EmbeddedImage { bounds_pt, .. } => {
            Some(*bounds_pt)
        }
        _ => None,
    }
}

pub(super) fn layout_item_bounds_mut_ref(item: &mut LayoutItem) -> Option<&mut RectPt> {
    match item {
        LayoutItem::LiveGraph { bounds_pt, .. } | LayoutItem::LiveTable { bounds_pt, .. } | LayoutItem::EmbeddedImage { bounds_pt, .. } => {
            Some(bounds_pt)
        }
        _ => None,
    }
}

pub(super) fn clamp_mv_max_radius_pt(min_radius_pt: f64, max_val: f64) -> (f64, f64) {
    let lo = if min_radius_pt.is_finite() { min_radius_pt.clamp_or_lo(0.5, 144.0) } else { 2.5 };
    let hi_cap = lo.max(144.0);
    let hi = if max_val.is_finite() { max_val.clamp_or_lo(lo, hi_cap) } else { hi_cap };
    (lo, hi)
}

fn dummy_pending_edit(op: &PendingStudioEditOp) -> PendingStudioEdit {
    PendingStudioEdit {
        control_id: "",
        context: StudioEditContextKey {
            target_sheet_id: None,
            surface: StudioContextSurface::GraphInspector,
            graph_tab: GraphStudioTab::Data,
            series_index: 0,
            apply_all_series: false,
            axis_target: 1,
            axis_segment: 0,
        },
        op: op.clone(),
        last_input_time: 0.0,
        is_stepper: false,
        flush_failed_once: false,
        reset_timer_on_next_frame: false,
    }
}

fn apply_op_to_axis(axis: &mut AxisSpec, segment_index: usize, field: &str, value: f64) -> bool {
    match field {
        "gap_width_pt" => {
            axis.gap_width_pt = value;
            true
        }
        "stroke_width_pt" => {
            axis.stroke_width_pt = value;
            true
        }
        "minor_ticks" => {
            let next_v = value.round().clamp_or_lo(0.0, 10.0) as u8;
            let Some(seg) = axis.segments.get_mut(segment_index) else {
                return false;
            };
            seg.minor_ticks_per_interval = next_v;
            if seg.scale == GraphAxisScale::Log10 && next_v == 0 {
                seg.auto_log_minor_ticks = false;
            }
            true
        }
        _ => false,
    }
}

/// Overlay any matching pending axis edit onto a cloned [`AxisSpec`] so sibling controls
/// building whole-struct `graph.setAxes` payloads never overwrite a buffered edit.
#[must_use]
pub(super) fn overlay_pending_axis(gs_id: &SheetId, target: u8, axis: &AxisSpec, pending: Option<&PendingStudioEdit>) -> AxisSpec {
    let mut out = axis.clone();
    if let Some(p) = pending
        && let PendingStudioEditOp::GraphAxis { sheet_id, axis_target, segment_index, field, value, .. } = &p.op
        && sheet_id == gs_id
        && *axis_target == target
    {
        let _ = apply_op_to_axis(&mut out, *segment_index, field, *value);
    }
    out
}

/// Overlay any matching pending multivariate size edit onto a cloned [`MultivariateGraphEncoding`].
#[must_use]
pub(super) fn overlay_pending_multivariate(
    gs_id: &SheetId,
    mv: &MultivariateGraphEncoding,
    pending: Option<&PendingStudioEdit>,
) -> MultivariateGraphEncoding {
    let mut out = mv.clone();
    if let Some(p) = pending
        && let PendingStudioEditOp::GraphSpec { sheet_id, field, value, .. } = &p.op
        && sheet_id == gs_id
    {
        match (*field, out.size) {
            ("mv_constant_radius", SizeChannelMapping::Constant { .. }) => {
                let r = if value.is_finite() { value.clamp_or_lo(0.5, 144.0) } else { 5.0 };
                out.size = SizeChannelMapping::Constant { radius_pt: r };
            }
            ("mv_min_radius", SizeChannelMapping::Variable { column, max_radius_pt, .. }) => {
                let active_min = if value.is_finite() { value.clamp_or_lo(0.5, 144.0) } else { 2.5 };
                let active_max = if max_radius_pt.is_finite() { max_radius_pt.max(active_min) } else { active_min.max(14.0) };
                out.size = SizeChannelMapping::Variable { column, min_radius_pt: active_min, max_radius_pt: active_max };
            }
            ("mv_max_radius", SizeChannelMapping::Variable { column, min_radius_pt, .. }) => {
                let (lo, hi) = clamp_mv_max_radius_pt(min_radius_pt, *value);
                out.size = SizeChannelMapping::Variable { column, min_radius_pt: lo, max_radius_pt: hi };
            }
            _ => {}
        }
    }
    out
}

/// Overlay any matching pending heatmap cell-gap edit onto [`HeatmapLabelSpec`].
#[must_use]
pub(super) fn overlay_pending_heatmap_labels(gs_id: &SheetId, hm: HeatmapLabelSpec, pending: Option<&PendingStudioEdit>) -> HeatmapLabelSpec {
    let mut out = hm;
    if let Some(p) = pending
        && let PendingStudioEditOp::GraphSpec { sheet_id, field: "heatmap_cell_gap", value, .. } = &p.op
        && sheet_id == gs_id
    {
        out.cell_gap_pt = value.clamp_or_lo(0.0, 12.0);
    }
    out
}

/// Overlay any matching pending volcano threshold or display edit onto [`VolcanoSpec`].
///
/// `drawn` is the fold-change cutoff pair the figure shows. A spec may leave one or both sides
/// implicit, so stepping one side stores the other as drawn.
#[must_use]
pub(super) fn overlay_pending_volcano(
    gs_id: &SheetId,
    vol: &VolcanoSpec,
    drawn: Option<(f64, f64)>,
    pending: Option<&PendingStudioEdit>,
) -> VolcanoSpec {
    let mut out = vol.clone();
    if let Some(p) = pending
        && let PendingStudioEditOp::GraphSpec { sheet_id, field, value, .. } = &p.op
        && sheet_id == gs_id
    {
        match *field {
            "volcano_p_threshold" => {
                out.p_threshold = Some(value.clamp_or_lo(1e-6, 0.999));
            }
            "volcano_fc_lower" => {
                let lo = value.clamp_or_lo(-20.0, 0.0);
                out.fc_lower = Some(lo);
                if out.fc_upper.is_none() {
                    out.fc_upper = Some(drawn.map_or(1.0, |(_, upper)| upper));
                }
            }
            "volcano_fc_cutoff" => {
                let hi = value.clamp_or_lo(0.0, 20.0);
                out.fc_upper = Some(hi);
                if out.fc_lower.is_none() {
                    out.fc_lower = Some(if hi <= 1e-9 { 0.0 } else { drawn.map_or(-1.0, |(lower, _)| lower) });
                }
            }
            "volcano_top_n" => {
                out.top_n_labels = value.round().clamp_or_lo(0.0, f64::from(MAX_VOLCANO_AUTO_LABELS)) as u16;
            }
            "volcano_ns_alpha" => {
                out.ns_alpha = value.clamp_or_lo(0.05, 1.0) as f32;
            }
            _ => {}
        }
    }
    out
}

fn build_pending_op_command(doc: &ProjectDocument, op: &PendingStudioEditOp) -> Option<(&'static str, Value)> {
    if op.is_noop() {
        return None;
    }
    match op {
        PendingStudioEditOp::GraphSeries { sheet_id, series_index, apply_all, field, value, .. } => {
            let gs = doc.graph_sheet(sheet_id)?;
            if matches!(*field, "error_bar_stroke_pt" | "symbol_size_pt" | "line_width_pt") {
                let (key, patch, has_feature): (&str, Value, fn(&curvebook_doc::SeriesSpec) -> bool) = match *field {
                    "error_bar_stroke_pt" => ("y_error_bars", json!({ "stroke_width_pt": value }), |s| s.y_error_bars.is_some()),
                    "symbol_size_pt" => ("marker", json!({ "size_pt": value }), |s| {
                        matches!(
                            s.gdo,
                            curvebook_doc::GraphicalDataObject::ScatterAndLine { marker: Some(_), .. }
                                | curvebook_doc::GraphicalDataObject::BeforeAfterLines { marker: Some(_), .. }
                                | curvebook_doc::GraphicalDataObject::AlignedDotPlot { .. }
                        )
                    }),
                    _ => ("connecting_line", json!({ "stroke_width_pt": value }), |s| {
                        matches!(
                            s.gdo,
                            curvebook_doc::GraphicalDataObject::ScatterAndLine { line: Some(_), .. }
                                | curvebook_doc::GraphicalDataObject::BeforeAfterLines { .. }
                                | curvebook_doc::GraphicalDataObject::KaplanMeierStep { .. }
                        )
                    }),
                };
                if *apply_all {
                    if gs.spec.series.iter().all(has_feature) {
                        return Some(("graph.setSeries", json!({ "sheet_id": gs.id.as_str(), "all_series": true, key: patch })));
                    }
                    let patches: Vec<Value> = gs
                        .spec
                        .series
                        .iter()
                        .enumerate()
                        .filter(|(_, s)| has_feature(s))
                        .map(|(idx, _)| json!({ "series_index": idx, key: patch }))
                        .collect();
                    return (!patches.is_empty()).then(|| ("graph.setSeries", json!({ "sheet_id": gs.id.as_str(), "series": patches })));
                }
                return gs
                    .spec
                    .series
                    .get(*series_index)
                    .filter(|s| has_feature(s))
                    .map(|_| ("graph.setSeries", json!({ "sheet_id": gs.id.as_str(), "series_index": series_index, key: patch })));
            }
            let mut fields = Map::new();
            match *field {
                "bar_width_pt" => {
                    fields.insert(String::from("bar_width_pt"), json!(value));
                }
                "bar_border_width_pt" => {
                    fields.insert(String::from("border_width_pt"), json!(value));
                }
                "series_offset_x" => {
                    fields.insert(String::from("offset"), json!({ "x_data": value }));
                }
                _ => return None,
            }
            fields.insert(String::from("sheet_id"), json!(gs.id.as_str()));
            if *apply_all {
                fields.insert(String::from("all_series"), json!(true));
            } else {
                fields.insert(String::from("series_index"), json!(series_index));
            }
            Some(("graph.setSeries", Value::Object(fields)))
        }
        PendingStudioEditOp::GraphAxis { sheet_id, axis_target, segment_index, field, value, .. } => {
            let gs = doc.graph_sheet(sheet_id)?;
            let base_axis = match axis_target {
                0 => &gs.spec.x_axis,
                2 => gs.spec.y2_axis.as_ref()?,
                _ => &gs.spec.y_axis,
            };
            let mut next_axis = base_axis.clone();
            if !apply_op_to_axis(&mut next_axis, *segment_index, field, *value) {
                return None;
            }
            if next_axis == *base_axis {
                return None;
            }
            let axis_key = match axis_target {
                0 => "x_axis",
                2 => "y2_axis",
                _ => "y_axis",
            };
            let mut payload = Map::new();
            payload.insert(String::from("sheet_id"), json!(gs.id.as_str()));
            payload.insert(String::from(axis_key), json!(next_axis));
            Some(("graph.setAxes", Value::Object(payload)))
        }
        PendingStudioEditOp::GraphSpec { sheet_id, field, value, .. } => {
            let gs = doc.graph_sheet(sheet_id)?;
            match *field {
                "heatmap_cell_gap" => {
                    let mut next = gs.spec.heatmap_labels;
                    next.cell_gap_pt = value.clamp_or_lo(0.0, 12.0);
                    if next == gs.spec.heatmap_labels {
                        return None;
                    }
                    Some(("graph.setSpec", json!({ "sheet_id": gs.id.as_str(), "heatmap_labels": next })))
                }
                "mv_constant_radius" | "mv_min_radius" | "mv_max_radius" => {
                    let base = gs.spec.multivariate.as_ref()?;
                    let dummy = dummy_pending_edit(op);
                    let next = overlay_pending_multivariate(&gs.id, base, Some(&dummy));
                    if next == *base {
                        return None;
                    }
                    Some(("graph.setSpec", json!({ "sheet_id": gs.id.as_str(), "multivariate": next })))
                }
                "volcano_p_threshold" | "volcano_fc_lower" | "volcano_fc_cutoff" | "volcano_top_n" | "volcano_ns_alpha" => {
                    let drawn = curvebook_chart::resolve_volcano_fc_cutoffs(gs, doc);
                    let next = overlay_pending_volcano(&gs.id, &gs.spec.volcano, drawn, Some(&dummy_pending_edit(op)));
                    (next != gs.spec.volcano).then(|| ("graph.setSpec", json!({ "sheet_id": gs.id.as_str(), "volcano": next })))
                }
                "figure_tick_pt" | "figure_axis_title_pt" => graph_inspector::build_figure_style_spec_intent(gs, field, *value),
                _ => None,
            }
        }
        PendingStudioEditOp::LayoutMargin { sheet_id, margin_mm, .. } => {
            let ls = doc.layout_sheet(sheet_id)?;
            let (rows_u8, cols_u8) = ls.spec.grid_template?;
            if ls.spec.items.is_empty() {
                return None;
            }
            let next_items = page_layout::arrange_layout_grid_items_with_doc(Some(doc), &ls.spec, rows_u8, cols_u8, *margin_mm);
            (next_items != ls.spec.items).then(|| ("layout.setSpec", json!({ "sheet_id": ls.id.as_str(), "spec": { "items": next_items } })))
        }
    }
}

fn apply_pending_op_to_staged_doc(doc: &mut ProjectDocument, op: &PendingStudioEditOp) {
    match op {
        PendingStudioEditOp::GraphSeries { .. } => {}
        PendingStudioEditOp::GraphAxis { sheet_id, axis_target, segment_index, field, value, .. } => {
            let Some(gs) = doc.graph_sheet_mut(sheet_id) else {
                return;
            };
            let target_axis = match axis_target {
                0 => &mut gs.spec.x_axis,
                2 => {
                    let Some(y2) = gs.spec.y2_axis.as_mut() else {
                        return;
                    };
                    y2
                }
                _ => &mut gs.spec.y_axis,
            };
            let _ = apply_op_to_axis(target_axis, *segment_index, field, *value);
        }
        PendingStudioEditOp::GraphSpec { sheet_id, field, .. } => {
            let Some(gs) = doc.graph_sheet_mut(sheet_id) else {
                return;
            };
            let dummy = dummy_pending_edit(op);
            if *field == "heatmap_cell_gap" {
                gs.spec.heatmap_labels = overlay_pending_heatmap_labels(sheet_id, gs.spec.heatmap_labels, Some(&dummy));
            } else if matches!(*field, "figure_tick_pt" | "figure_axis_title_pt") {
                gs.spec.figure_style = graph_inspector::overlay_pending_figure_style(sheet_id, &gs.spec.figure_style, Some(&dummy));
            } else if let Some(mv) = gs.spec.multivariate.as_ref() {
                gs.spec.multivariate = Some(overlay_pending_multivariate(sheet_id, mv, Some(&dummy)));
            }
        }
        PendingStudioEditOp::LayoutMargin { sheet_id, margin_mm, .. } => {
            let updated = doc.layout_sheet(sheet_id).and_then(|ls| {
                let (rows_u8, cols_u8) = ls.spec.grid_template?;
                (!ls.spec.items.is_empty())
                    .then(|| page_layout::arrange_layout_grid_items_with_doc(Some(doc), &ls.spec, rows_u8, cols_u8, *margin_mm))
            });
            if let Some(items) = updated
                && let Some(ls) = doc.layout_sheet_mut(sheet_id)
            {
                ls.spec.items = items;
            }
        }
    }
}

pub(super) fn build_panel_size_draft_command(doc: &ProjectDocument, draft: &LayoutPanelSizeDraft) -> Option<(&'static str, Value)> {
    let ls = doc.layout_sheet(&draft.sheet_id)?;
    let idx = ls.spec.items.iter().position(|it| it.id() == draft.item_id)?;
    let cur = layout_item_bounds_ref(ls.spec.items.get(idx)?)?;
    if (draft.width_pt - cur.width).abs() <= 1e-6 && (draft.height_pt - cur.height).abs() <= 1e-6 {
        return None;
    }
    let mut next_items = ls.spec.items.clone();
    if let Some(it) = next_items.get_mut(idx)
        && let Some(b) = layout_item_bounds_mut_ref(it)
    {
        b.width = draft.width_pt;
        b.height = draft.height_pt;
    }
    Some(("layout.setSpec", json!({ "sheet_id": ls.id.as_str(), "spec": { "items": next_items } })))
}

impl TrailingStudioEguiState {
    /// Snapshot the current inspector context key for context-change flush detection.
    #[must_use]
    pub(super) fn current_edit_context(&self, app: &UiApp, surface: StudioContextSurface) -> StudioEditContextKey {
        StudioEditContextKey {
            target_sheet_id: app.split.effective_inspector_target(app.document()).cloned(),
            surface,
            graph_tab: self.graph_tab,
            series_index: self.graph_series_index,
            apply_all_series: self.graph_inspector.apply_all_series,
            axis_target: self.graph_axis_target,
            axis_segment: self.graph_inspector.axes_selected_segment,
        }
    }

    /// Returns `true` when there is a queued or active buffered studio edit or dirty layout panel
    /// size draft that would emit a non-no-op engine mutation against `doc`.
    #[must_use]
    pub fn has_effective_pending_edit(&self, doc: &ProjectDocument) -> bool {
        if self.has_queued_pending_edits(doc) {
            return true;
        }
        if let Some(ref pending) = self.buffered.pending_edit
            && build_pending_op_command(doc, &pending.op).is_some()
        {
            return true;
        }
        if let Some(ref draft) = self.layout.panel_size_draft
            && build_panel_size_draft_command(doc, draft).is_some()
        {
            return true;
        }
        false
    }

    /// Returns `true` when older superseded/failed buffered edits are queued ahead of `pending_edit`.
    #[must_use]
    pub fn has_queued_pending_edits(&self, doc: &ProjectDocument) -> bool {
        self.buffered.queued_pending_edits.iter().any(|p| build_pending_op_command(doc, &p.op).is_some())
    }

    /// Overlay all queued and active pending axis edits onto `axis` in FIFO order.
    #[must_use]
    pub(super) fn overlay_axis(&self, gs_id: &SheetId, target: u8, axis: &AxisSpec) -> AxisSpec {
        self.buffered
            .queued_pending_edits
            .iter()
            .chain(self.buffered.pending_edit.iter())
            .fold(axis.clone(), |acc, p| overlay_pending_axis(gs_id, target, &acc, Some(p)))
    }

    /// Overlay all queued and active pending multivariate edits onto `mv` in FIFO order.
    #[must_use]
    pub(super) fn overlay_multivariate(&self, gs_id: &SheetId, mv: &MultivariateGraphEncoding) -> MultivariateGraphEncoding {
        self.buffered
            .queued_pending_edits
            .iter()
            .chain(self.buffered.pending_edit.iter())
            .fold(mv.clone(), |acc, p| overlay_pending_multivariate(gs_id, &acc, Some(p)))
    }

    /// Overlay all queued and active pending heatmap label edits onto `hm` in FIFO order.
    #[must_use]
    pub(super) fn overlay_heatmap_labels(&self, gs_id: &SheetId, hm: HeatmapLabelSpec) -> HeatmapLabelSpec {
        self.buffered
            .queued_pending_edits
            .iter()
            .chain(self.buffered.pending_edit.iter())
            .fold(hm, |acc, p| overlay_pending_heatmap_labels(gs_id, acc, Some(p)))
    }

    /// Overlay all queued and active pending volcano edits onto the volcano spec of `gs` in FIFO order.
    #[must_use]
    pub(super) fn overlay_volcano(&self, doc: &ProjectDocument, gs: &curvebook_doc::GraphSheet) -> VolcanoSpec {
        let drawn = curvebook_chart::resolve_volcano_fc_cutoffs(gs, doc);
        self.buffered
            .queued_pending_edits
            .iter()
            .chain(self.buffered.pending_edit.iter())
            .fold(gs.spec.volcano.clone(), |acc, p| overlay_pending_volcano(&gs.id, &acc, drawn, Some(p)))
    }

    /// Overlay any queued or active pending layout margin edits onto `ls` items.
    #[must_use]
    pub(super) fn overlay_layout_items(&self, doc: &ProjectDocument, ls: &LayoutSheet) -> Vec<LayoutItem> {
        let mut items = ls.spec.items.clone();
        for p in self.buffered.queued_pending_edits.iter().chain(self.buffered.pending_edit.iter()) {
            if let PendingStudioEditOp::LayoutMargin { sheet_id, margin_mm, .. } = &p.op
                && sheet_id == &ls.id
                && !items.is_empty()
                && let Some((rows_u8, cols_u8)) = ls.spec.grid_template
            {
                items = page_layout::arrange_layout_grid_items_with_doc(Some(doc), &ls.spec, rows_u8, cols_u8, *margin_mm);
            }
        }
        items
    }

    fn take_next_queued_buffered_command_staged(&mut self, staged_doc: &mut Cow<'_, ProjectDocument>) -> Option<(&'static str, Value)> {
        self.graph_inspector.clear_all_stepping();
        while let Some(queued) = self.buffered.queued_pending_edits.pop_front() {
            if let Some(cmd) = build_pending_op_command(staged_doc.as_ref(), &queued.op) {
                // Stage (deep-clone) the document only when a later edit still needs to see this one (`CB-1033`).
                if !self.buffered.queued_pending_edits.is_empty() || self.buffered.pending_edit.is_some() || self.layout.panel_size_draft.is_some() {
                    apply_pending_op_to_staged_doc(staged_doc.to_mut(), &queued.op);
                }
                self.buffered.flushing_pending_edits.push_back(queued);
                return Some(cmd);
            }
        }
        None
    }

    fn take_pending_buffered_command_staged(&mut self, staged_doc: &mut Cow<'_, ProjectDocument>) -> Option<(&'static str, Value)> {
        if let Some(cmd) = self.take_next_queued_buffered_command_staged(staged_doc) {
            return Some(cmd);
        }
        if let Some(pending) = self.buffered.pending_edit.take()
            && let Some(cmd) = build_pending_op_command(staged_doc.as_ref(), &pending.op)
        {
            if !self.buffered.queued_pending_edits.is_empty() || self.layout.panel_size_draft.is_some() {
                apply_pending_op_to_staged_doc(staged_doc.to_mut(), &pending.op);
            }
            self.buffered.flushing_pending_edits.push_back(pending);
            return Some(cmd);
        }
        self.take_panel_size_draft_for_flush(staged_doc.as_ref())
    }

    /// Take and build the next queued buffered studio edit (`queued_pending_edits`) in FIFO order,
    /// retaining its backup in `flushing_pending_edits` without disturbing the active `pending_edit`.
    pub fn take_next_queued_buffered_command(&mut self, doc: &ProjectDocument) -> Option<(&'static str, Value)> {
        let mut staged_doc = Cow::Borrowed(doc);
        self.take_next_queued_buffered_command_staged(&mut staged_doc)
    }

    /// Take and build the engine command for any buffered studio edit (or dirty layout panel
    /// size draft) against the live `doc`, draining `queued_pending_edits` in FIFO order first,
    /// clearing studio spinner `stepping` flags, and retaining in-flight backups in
    /// `flushing_pending_edits` so a failed journal write can restore every one cleanly (`R17.11`).
    pub fn take_pending_buffered_command(&mut self, doc: &ProjectDocument) -> Option<(&'static str, Value)> {
        let mut staged_doc = Cow::Borrowed(doc);
        self.take_pending_buffered_command_staged(&mut staged_doc)
    }

    pub(super) fn take_panel_size_draft_for_flush(&mut self, doc: &ProjectDocument) -> Option<(&'static str, Value)> {
        if let Some(draft) = self.layout.panel_size_draft.take()
            && let Some(cmd) = build_panel_size_draft_command(doc, &draft)
        {
            self.buffered.flushing_panel_size_draft = Some(draft);
            return Some(cmd);
        }
        None
    }

    /// Clear in-flight buffered-edit backups once their flush commit and crash-recovery journal
    /// write have succeeded (`R17.11`).
    pub fn acknowledge_flushed_edits(&mut self) {
        self.buffered.flushing_pending_edits.clear();
        self.buffered.flushing_panel_size_draft = None;
    }

    /// Restore any in-flight buffered edits whose flush commit or journal write failed in exact
    /// FIFO order alongside any newer draft so the next pause, `Enter`, focus change, or save
    /// retries every edit instead of dropping earlier ones (`R17.11`).
    pub fn restore_failed_flush(&mut self, now_secs: Option<f64>) {
        let mut restored = VecDeque::new();
        while let Some(mut pending) = self.buffered.flushing_pending_edits.pop_front() {
            if let Some(now) = now_secs {
                pending.last_input_time = now;
                pending.reset_timer_on_next_frame = false;
            } else {
                pending.reset_timer_on_next_frame = true;
            }
            pending.flush_failed_once = true;
            restored.push_back(pending);
        }
        if self.buffered.pending_edit.is_none() {
            self.buffered.pending_edit = restored.pop_back();
        }
        while let Some(earlier) = restored.pop_back() {
            self.buffered.queued_pending_edits.push_front(earlier);
        }
        if let Some(draft) = self.buffered.flushing_panel_size_draft.take()
            && self.layout.panel_size_draft.is_none()
        {
            self.layout.panel_size_draft = Some(draft);
        }
    }

    /// Take and build all pending buffered commands (`queued_pending_edits`, `pending_edit`, and
    /// `panel_size_draft`) in FIFO order incrementally so later whole-struct edits preserve earlier
    /// queued updates, clearing studio spinner `stepping` flags.
    pub fn take_all_pending_buffered_commands(&mut self, doc: &ProjectDocument) -> Vec<(&'static str, Value)> {
        let mut cmds = Vec::new();
        let mut staged_doc = Cow::Borrowed(doc);
        while let Some(cmd) = self.take_pending_buffered_command_staged(&mut staged_doc) {
            cmds.push(cmd);
        }
        cmds
    }

    /// Returns `true` if `stage_pending_edit` staged a buffered edit during the current frame.
    #[must_use]
    pub const fn is_staged_this_frame(&self) -> bool {
        self.buffered.staged_this_frame
    }

    /// Returns `true` if `stage_pending_edit` staged a buffered edit during the current frame,
    /// resetting the frame-scoped flag so callers do not prematurely flush a newly staged edit
    /// ahead of the previous control's flush command.
    pub fn take_staged_this_frame(&mut self) -> bool {
        std::mem::take(&mut self.buffered.staged_this_frame)
    }

    /// Stage or update a buffered small edit, preserving the original anchor across repeated
    /// inputs on the same `(control_id, context)`. Returning to anchor clears `pending_edit`
    /// with 0 commits.
    pub(super) fn stage_pending_edit(
        &mut self,
        ui: &egui::Ui,
        app: &UiApp,
        control_id: &'static str,
        mut op: PendingStudioEditOp,
        is_stepper: bool,
        intents: &mut PendingUiIntents,
    ) {
        let surface = resolve_studio_surface(app);
        let context = self.current_edit_context(app, surface);
        let now = ui.input(|i| i.time);
        if let Some(existing) = self.buffered.pending_edit.take() {
            if existing.control_id == control_id && existing.context == context {
                // Preserve the original starting anchor across repeated presses/clicks.
                match (&mut op, &existing.op) {
                    (PendingStudioEditOp::GraphSeries { anchor, .. }, PendingStudioEditOp::GraphSeries { anchor: old, .. })
                    | (PendingStudioEditOp::GraphAxis { anchor, .. }, PendingStudioEditOp::GraphAxis { anchor: old, .. })
                    | (PendingStudioEditOp::GraphSpec { anchor, .. }, PendingStudioEditOp::GraphSpec { anchor: old, .. }) => {
                        *anchor = *old;
                    }
                    (PendingStudioEditOp::LayoutMargin { anchor_margin_mm, .. }, PendingStudioEditOp::LayoutMargin { anchor_margin_mm: old, .. }) => {
                        *anchor_margin_mm = *old;
                    }
                    _ => {}
                }
            } else {
                let mut staged_doc = Cow::Borrowed(app.document());
                while let Some(queued) = self.buffered.queued_pending_edits.pop_front() {
                    if let Some((cmd_id, params)) = build_pending_op_command(staged_doc.as_ref(), &queued.op) {
                        apply_pending_op_to_staged_doc(staged_doc.to_mut(), &queued.op);
                        self.buffered.flushing_pending_edits.push_back(queued);
                        intents.push_engine(cmd_id, params);
                    }
                }
                if let Some((cmd_id, params)) = build_pending_op_command(staged_doc.as_ref(), &existing.op) {
                    self.buffered.flushing_pending_edits.push_back(existing);
                    intents.push_engine(cmd_id, params);
                }
            }
        }
        if op.is_noop() {
            self.buffered.pending_edit = None;
            ui.ctx().request_repaint();
            return;
        }
        self.buffered.pending_edit = Some(PendingStudioEdit {
            control_id,
            context,
            op,
            last_input_time: now,
            is_stepper,
            flush_failed_once: false,
            reset_timer_on_next_frame: false,
        });
        self.buffered.staged_this_frame = true;
        ui.ctx().request_repaint();
        ui.ctx().request_repaint_after(std::time::Duration::try_from_secs_f64(BUFFERED_EDIT_COMMIT_PAUSE_SECS).unwrap_or(std::time::Duration::ZERO));
    }

    /// Clear `pending_edit` if it belongs to `control_id` (used on Escape cancel).
    pub(super) fn clear_pending_for_control(&mut self, control_id: &str) {
        if self.buffered.pending_edit.as_ref().is_some_and(|p| p.control_id == control_id) {
            self.buffered.pending_edit = None;
        }
    }

    /// Move a matching `pending_edit` into `flushing_pending_edits` before a control pushes a
    /// direct commit intent so a failed journal write restores it instead of dropping the burst.
    pub(super) fn retain_pending_for_direct_commit(&mut self, control_id: &str) {
        if self.buffered.pending_edit.as_ref().is_some_and(|p| p.control_id == control_id)
            && let Some(pending) = self.buffered.pending_edit.take()
        {
            self.buffered.flushing_pending_edits.push_back(pending);
        }
    }
}

const STUDIO_SNAP_ENABLED_KEY: &str = "curvebook.trailing_studio.snap_enabled";
const STUDIO_TABLE_DECIMALS_KEY: &str = "curvebook.trailing_studio.table_decimals";
const STUDIO_PANEL_SIZE_PREVIEW_KEY: &str = "curvebook.trailing_studio.panel_size_preview";

pub(crate) fn studio_snap_enabled(ctx: &egui::Context) -> bool {
    ctx.data(|d| d.get_temp::<bool>(egui::Id::unique(STUDIO_SNAP_ENABLED_KEY))).unwrap_or(true)
}

pub(crate) fn set_studio_snap_enabled(ctx: &egui::Context, enabled: bool) {
    ctx.data_mut(|d| d.insert_temp(egui::Id::unique(STUDIO_SNAP_ENABLED_KEY), enabled));
}

pub(crate) fn studio_table_decimals(ctx: &egui::Context) -> Option<u8> {
    ctx.data(|d| d.get_temp::<Option<u8>>(egui::Id::unique(STUDIO_TABLE_DECIMALS_KEY))).flatten()
}

pub(crate) fn set_studio_table_decimals(ctx: &egui::Context, decimals: Option<u8>) {
    ctx.data_mut(|d| d.insert_temp(egui::Id::unique(STUDIO_TABLE_DECIMALS_KEY), decimals));
}

pub(crate) fn studio_panel_size_preview(ctx: &egui::Context) -> Option<(SheetId, usize, f64, f64)> {
    ctx.data(|d| d.get_temp::<Option<(SheetId, usize, f64, f64)>>(egui::Id::unique(STUDIO_PANEL_SIZE_PREVIEW_KEY))).flatten()
}

pub(crate) fn set_studio_panel_size_preview(ctx: &egui::Context, preview: Option<(SheetId, usize, f64, f64)>) {
    ctx.data_mut(|d| d.insert_temp(egui::Id::unique(STUDIO_PANEL_SIZE_PREVIEW_KEY), preview));
}

pub(super) fn studio_toggle_shortcut(app: &UiApp) -> Option<String> {
    app.shortcuts.active_combo("ui.inspector.toggle").filter(|combo| !combo.trim().is_empty()).map(crate::menus::format_shortcut_for_platform)
}

/// Input context bundle for [`render_trailing_studio`] (`<= 7` function arguments).
#[derive(Debug, Clone, Copy)]
pub struct TrailingStudioContext<'a> {
    pub tokens: &'a Tokens,
    pub layout: ResponsiveShellLayout,
    pub enabled: bool,
    pub focused: bool,
    pub selected_panel_index: Option<usize>,
    pub selected_graph_annotation: Option<usize>,
}

/// Per-frame geometry & active-surface report emitted by [`render_trailing_studio`].
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TrailingStudioFrameReport {
    pub dock_rect_pt: Option<egui::Rect>,
    pub surface: StudioContextSurface,
    pub collapsed_to_rail: bool,
    pub operand_highlight_count: usize,
    pub referenced_by_count: usize,
}

/// Resolve the active [`StudioContextSurface`] strictly from live document sheet & brushing state,
/// respecting Split Comparison's explicit [`crate::dialogs_canvas::SplitWorkspaceState::effective_inspector_target`] (`R20.3`).
#[must_use]
pub fn resolve_studio_surface(app: &UiApp) -> StudioContextSurface {
    let doc = app.document();
    let Some(target) = app.split.effective_inspector_target(doc) else {
        return StudioContextSurface::TableSelection;
    };
    if doc.layout_sheet(target).is_some() {
        return StudioContextSurface::PageLayoutComposer;
    }
    if doc.graph_sheet(target).is_some() {
        let valid_brushed = app.brushed_cell.as_ref().is_some_and(|b| doc.data_sheet(&b.sheet_id).is_some());
        return if valid_brushed && !(app.split.enabled && app.split.inspector_pinned) {
            StudioContextSurface::DataPointDrillBack
        } else {
            StudioContextSurface::GraphInspector
        };
    }
    if doc.result_sheet(target).is_some() {
        return StudioContextSurface::ResultsInterpret;
    }
    if doc.info_sheet(target).is_some() {
        return StudioContextSurface::MetadataHooks;
    }
    if let Some(ds) = doc.data_sheet(target)
        && matches!(ds.archetype, TableArchetype::MultipleVariables(_))
    {
        return StudioContextSurface::MultipleVariablesFormula;
    }
    StudioContextSurface::TableSelection
}

/// Render the `280 pt -> 36 pt` 7-context Trailing Studio Dock.
pub fn render_trailing_studio(
    ui: &mut egui::Ui,
    app: &UiApp,
    state: &mut TrailingStudioEguiState,
    ctx_in: TrailingStudioContext<'_>,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) -> TrailingStudioFrameReport {
    StudioCaches::with_fresh(|c| render_trailing_studio_with_cache(ui, app, state, c, ctx_in, meta, intents))
}

/// Render the `280 pt -> 36 pt` 7-context Trailing Studio Dock using shared per-sheet caches.
pub(crate) fn render_trailing_studio_with_cache(
    ui: &mut egui::Ui,
    app: &UiApp,
    state: &mut TrailingStudioEguiState,
    caches: &mut StudioCaches<'_>,
    ctx_in: TrailingStudioContext<'_>,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) -> TrailingStudioFrameReport {
    state.buffered.staged_this_frame = false;
    set_studio_snap_enabled(ui.ctx(), state.layout.snap_enabled);
    set_studio_table_decimals(ui.ctx(), state.table_decimals);
    let surface = resolve_studio_surface(app);
    let doc = app.document();
    let now = ui.input(|i| i.time);
    let window_focused = ui.ctx().input(|i| i.focused && !i.events.iter().any(|e| matches!(e, egui::Event::WindowFocused(false))));
    let focus_changed = state.buffered.last_window_focused.is_some_and(|prev| prev != window_focused);
    state.buffered.last_window_focused = Some(window_focused);
    let current_ctx = state.current_edit_context(app, surface);
    let panel_hidden =
        !ctx_in.enabled || !ctx_in.layout.trailing_visible || ctx_in.layout.trailing_dock_w_pt <= 0.5 || ctx_in.layout.trailing_collapsed_to_rail;

    // Flush dirty `panel_size_draft` on surface/sheet/panel switch, collapse, disable, or OS focus loss
    // instead of silently dropping it (`R17.10`).
    if let Some(ref draft) = state.layout.panel_size_draft {
        let active_sheet_matches = current_ctx.target_sheet_id.as_ref() == Some(&draft.sheet_id);
        let switched_away = surface != StudioContextSurface::PageLayoutComposer || !active_sheet_matches;
        let selected_item_changed = if surface == StudioContextSurface::PageLayoutComposer && active_sheet_matches {
            doc.layout_sheet(&draft.sheet_id)
                .and_then(|ls| {
                    let idx = ctx_in.selected_panel_index.unwrap_or(0).min(ls.spec.items.len().saturating_sub(1));
                    ls.spec.items.get(idx)
                })
                .is_none_or(|it| it.id() != draft.item_id)
        } else {
            false
        };
        if panel_hidden || !window_focused || switched_away || selected_item_changed {
            set_studio_panel_size_preview(ui.ctx(), None);
            if !ui.ctx().will_discard()
                && let Some((cmd_id, params)) = state.take_panel_size_draft_for_flush(doc)
            {
                intents.push_engine(cmd_id, params);
            }
        }
    } else if surface != StudioContextSurface::PageLayoutComposer {
        set_studio_panel_size_preview(ui.ctx(), None);
    }

    // Sole timer owner & context/visibility/OS-focus flush for buffered small edits (`R17.10`, `#125`, `R17.11`).
    let any_enter_eligible = state.buffered.queued_pending_edits.iter().any(|p| p.is_stepper || p.flush_failed_once)
        || state.buffered.pending_edit.as_ref().is_some_and(|p| p.is_stepper || p.flush_failed_once);
    let enter_pressed = ctx_in.enabled
        && any_enter_eligible
        && !ui.ctx().egui_wants_keyboard_input()
        && crate::egui_shell::ui_kit::consume_key_if(ui, true, egui::Modifiers::NONE, egui::Key::Enter);
    let eval_pending = |pending: &mut PendingStudioEdit| -> (bool, f64) {
        if pending.reset_timer_on_next_frame {
            pending.last_input_time = now;
            pending.reset_timer_on_next_frame = false;
        }
        let context_changed = pending.context != current_ctx;
        let elapsed = (now - pending.last_input_time).max(0.0);
        let pause_expired = elapsed >= BUFFERED_EDIT_COMMIT_PAUSE_SECS;
        let should_flush = if pending.flush_failed_once {
            pause_expired || enter_pressed || focus_changed || context_changed
        } else {
            panel_hidden || !window_focused || context_changed || pause_expired || enter_pressed
        };
        let remaining = (BUFFERED_EDIT_COMMIT_PAUSE_SECS - elapsed).max(0.016);
        (should_flush, remaining)
    };
    let mut min_remaining: Option<f64> = None;
    let mut active_wants_flush = false;
    if let Some(ref mut pending) = state.buffered.pending_edit {
        let (should_flush, remaining) = eval_pending(pending);
        active_wants_flush = should_flush;
        if !should_flush {
            min_remaining = Some(min_remaining.map_or(remaining, |m| m.min(remaining)));
        }
    }
    let mut staged_doc = Cow::Borrowed(doc);
    while let Some(front) = state.buffered.queued_pending_edits.front_mut() {
        let (front_ready, remaining) = eval_pending(front);
        let force_with_active = active_wants_flush && (!front.flush_failed_once || enter_pressed || focus_changed || front.context != current_ctx);
        if front_ready || force_with_active {
            if let Some((cmd_id, params)) = state.take_next_queued_buffered_command_staged(&mut staged_doc) {
                intents.push_engine(cmd_id, params);
            }
        } else {
            min_remaining = Some(min_remaining.map_or(remaining, |m| m.min(remaining)));
            break;
        }
    }
    if active_wants_flush
        && state.buffered.queued_pending_edits.is_empty()
        && let Some((cmd_id, params)) = state.take_pending_buffered_command_staged(&mut staged_doc)
    {
        intents.push_engine(cmd_id, params);
    }
    if let Some(remaining) = min_remaining {
        ui.ctx().request_repaint_after(std::time::Duration::try_from_secs_f64(remaining).unwrap_or(std::time::Duration::ZERO));
    }

    let mut report = TrailingStudioFrameReport {
        dock_rect_pt: None,
        surface,
        collapsed_to_rail: ctx_in.layout.trailing_collapsed_to_rail,
        operand_highlight_count: 0,
        referenced_by_count: 0,
    };

    if ctx_in.enabled && !ui_kit::is_text_edit_focused(ui.ctx()) && !inspect_bridge::is_inline_canvas_text_editing(&app.egui_views) {
        let on_result_sheet = crate::interaction::resolve_result_sheet_for_shortcut(app, true).is_some();
        if crate::egui_shell::inspect_bridge::consume_matching_shortcut(ui.ctx(), app, on_result_sheet, |cmd| cmd == "ui.inspector.toggle").is_some()
        {
            intents.push(UiIntent::ToggleTrailingCollapsedRail);
        }
    }

    if !ctx_in.layout.trailing_visible || ctx_in.layout.trailing_dock_w_pt <= 0.5 {
        return report;
    }

    let w = ctx_in.layout.trailing_dock_w_pt;
    let dock_frame = egui::Frame::NONE
        .fill(ctx_in.tokens.surface_backdrop)
        .stroke(if matches!(ctx_in.tokens.mode, crate::theme::UiThemeMode::HighContrast) {
            Stroke::new(ctx_in.tokens.metrics.stroke_thin_pt, ctx_in.tokens.divider)
        } else {
            Stroke::NONE
        })
        .inner_margin(if ctx_in.layout.trailing_collapsed_to_rail { egui::Margin::same(4) } else { egui::Margin::ZERO });

    let active_id = app.split.effective_inspector_target(doc);

    let panel_builder =
        if ctx_in.layout.rtl_mirrored { egui::Panel::left("egui_shell.trailing_studio") } else { egui::Panel::right("egui_shell.trailing_studio") };
    let resp = panel_builder
        .exact_size(w)
        .resizable(false)
        .frame(dock_frame)
        .show(ui, |ui| {
            if !ctx_in.enabled {
                ui.disable();
            }
            if ctx_in.layout.trailing_collapsed_to_rail {
                render_collapsed_rail(ui, app, ctx_in.tokens, surface, ctx_in.enabled, meta, intents);
                return;
            }

            // Shared 32 pt Panel Header (aligned flush with Navigator and Center Split pane headers).
            let locale = ctx_in.tokens.locale;
            let header_h = ctx_in.tokens.metrics.panel_header_h;
            let (header_rect, hdr_region) = ui.allocate_exact_size(Vec2::new(ui.available_width(), header_h), Sense::hover());
            let hdr_enabled = ctx_in.enabled;
            let hdr_label = tr(locale, "inspector.header_region");
            hdr_region.widget_info(move || egui::WidgetInfo::labeled(egui::Role::Region, hdr_enabled, hdr_label));
            ui.painter().rect_filled(header_rect, egui::CornerRadius::ZERO, ctx_in.tokens.surface_backdrop);
            crate::egui_shell::ui_kit::paint_hline_snapped(
                ui.painter(),
                header_rect.left(),
                header_rect.right(),
                header_rect.bottom(),
                Stroke::new(ctx_in.tokens.metrics.stroke_thin_pt, ctx_in.tokens.divider),
            );
            FormCtx::workspace(ui, ctx_in.tokens, meta).record_response(
                &hdr_region,
                crate::egui_shell::FrameInspectEntryInput::new("inspector.panel_header", "region", hdr_label).enabled(ctx_in.enabled),
            );
            crate::egui_shell::ui_kit::register_pane_header_rect(ui.ctx(), header_rect);

            let mut hdr_ui = ui.new_child(
                egui::UiBuilder::new()
                    .max_rect(header_rect.shrink2(Vec2::new(ctx_in.tokens.metrics.space_md, ctx_in.tokens.metrics.space_xs)))
                    .layout(egui::Layout::left_to_right(egui::Align::Center)),
            );
            hdr_ui.set_clip_rect(header_rect);

            let base_title = surface_localized_title(locale, surface);
            let split_target_title = if app.split.enabled { active_id.and_then(|id| crate::egui_shell::doc_sheet_title(doc, id)) } else { None };
            let title_owned = base_title.to_owned();
            let right_reserve = if app.split.enabled { 104.0 } else { 32.0 };
            let title_budget = (hdr_ui.available_width() - right_reserve).max(40.0);
            let mut job = egui::text::LayoutJob::simple_singleline(
                title_owned.clone(),
                crate::egui_shell::fonts::section_heading_font_id(hdr_ui.ctx(), ctx_in.tokens),
                ctx_in.tokens.text_strong,
            );
            job.wrap = egui::text::TextWrapping { max_rows: 1, break_anywhere: true, overflow_character: Some('…'), ..Default::default() };
            job.wrap.max_width = title_budget;
            let galley = hdr_ui.fonts_mut(|f| f.layout_job(job));
            let elided = galley.elided;
            let (t_rect, t_resp) = hdr_ui.allocate_exact_size(Vec2::new(title_budget, ctx_in.tokens.metrics.min_hit_target_pt), Sense::hover());
            if hdr_ui.is_rect_visible(t_rect) {
                let tp = Pos2::new(t_rect.min.x, t_rect.center().y - galley.size().y * 0.5);
                let painter = hdr_ui.painter().with_clip_rect(t_rect);
                painter.galley(tp, galley, ctx_in.tokens.text_strong);
            }
            let acc_title = title_owned.clone();
            t_resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::Heading, true, acc_title.clone()));
            let t_resp = if elided {
                crate::egui_shell::ui_kit::show_tooltip(&t_resp, ctx_in.tokens, crate::egui_shell::ui_kit::TooltipSpec::new(title_owned.as_str()))
            } else {
                t_resp
            };
            FormCtx::workspace(&mut hdr_ui, ctx_in.tokens, meta).record_visible(
                &t_resp,
                crate::egui_shell::FrameInspectEntryInput::new("inspector.surface_title", "heading", &title_owned)
                    .value(Some(json!(surface.slug())))
                    .ellipsized(elided),
            );

            hdr_ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = ctx_in.tokens.metrics.space_xs;
                let collapse_icon = if is_rtl_locale(ctx_in.tokens.locale) {
                    crate::egui_shell::icons::IconId::CaretDoubleLeft
                } else {
                    crate::egui_shell::icons::IconId::CaretDoubleRight
                };
                let collapse_title = tr(locale, "studio.tip.collapse_studio");
                let collapse_sc = studio_toggle_shortcut(app);
                let (_, col_alloc) = ui.allocate_exact_size(
                    egui::Vec2::splat(ctx_in.tokens.metrics.min_hit_target_pt),
                    if ctx_in.enabled { egui::Sense::click() } else { egui::Sense::hover() },
                );
                let col_resp = crate::egui_shell::ui_kit::paint_rail_toggle_button(ui, col_alloc, collapse_icon, collapse_title, "", ctx_in.enabled);
                let mut collapse_tip = crate::egui_shell::ui_kit::TooltipSpec::new(collapse_title);
                if let Some(sc) = collapse_sc.as_deref() {
                    collapse_tip = collapse_tip.with_shortcut(sc);
                }
                if !ctx_in.enabled {
                    collapse_tip = collapse_tip.with_disabled_reason(tr(locale, "studio.disabled.modal_dialog_active"));
                }
                let col_resp = crate::egui_shell::ui_kit::show_tooltip(&col_resp, ctx_in.tokens, collapse_tip);
                meta.record_response(
                    ui,
                    &col_resp,
                    crate::egui_shell::FrameInspectEntryInput {
                        widget_id: "inspector.collapse_rail",
                        role: "button",
                        label: collapse_title,
                        command_id: Some("ui.inspector.toggle"),
                        value: Some(json!({ "selected": false })),
                        enabled: ctx_in.enabled,
                        disabled_reason: effective_disabled_reason(ctx_in.enabled, None, locale),
                        z_layer: ZLayer::Workspace,
                        ellipsized: false,
                        full_label: None,
                    },
                );
                if col_resp.clicked() && ctx_in.enabled {
                    intents.push(UiIntent::ToggleTrailingCollapsedRail);
                }

                if app.split.enabled {
                    let pin_label = if app.split.inspector_pinned { tr(locale, "inspector.pinned") } else { tr(locale, "inspector.pin") };
                    let (_, pin_clicked) = crate::egui_shell::ui_kit::ghost_button(
                        ui,
                        ctx_in.tokens,
                        Some(meta),
                        crate::egui_shell::ui_kit::ButtonSpec {
                            widget_id: "inspector.pin_toggle",
                            selected: app.split.inspector_pinned,
                            enabled: ctx_in.enabled,
                            accent_text_when_selected: true,
                            a11y_selectable: app.split.inspector_pinned,
                            value: app.split.inspector_pinned.then(|| json!({ "selected": true })),
                            width: crate::egui_shell::ui_kit::ButtonWidth::FitText {
                                min_w: ctx_in.tokens.metrics.min_hit_target_pt,
                                max_w: ui.available_width().max(ctx_in.tokens.metrics.min_hit_target_pt),
                                pad_x: ctx_in.tokens.metrics.space_lg,
                            },
                            height: ctx_in.tokens.metrics.min_hit_target_pt,
                            action_rank: Some(crate::menus::ActionRank::Secondary),
                            ..crate::egui_shell::ui_kit::ButtonSpec::new(pin_label)
                        },
                    );
                    if pin_clicked {
                        intents.push(UiIntent::ToggleInspectorPin);
                    }
                }
            });

            if let Some(target_title) = split_target_title {
                let sub_margin = egui::Margin::symmetric(ctx_in.tokens.metrics.space_md as i8, ctx_in.tokens.metrics.space_xs as i8);
                egui::Frame::NONE.fill(ctx_in.tokens.surface_recessed).inner_margin(sub_margin).show(ui, |sub_ui| {
                    let max_w = sub_ui.available_width().max(40.0);
                    let (galley, elided) = crate::egui_shell::ui_kit::elided_galley(
                        sub_ui.painter(),
                        target_title,
                        egui::FontId::proportional(ctx_in.tokens.metrics.font_ui_small_pt),
                        ctx_in.tokens.text_muted,
                        max_w,
                        false,
                    );
                    let row_h = galley.size().y.max(ctx_in.tokens.metrics.font_ui_small_pt + 2.0);
                    let (rect, resp) = sub_ui.allocate_exact_size(Vec2::new(max_w, row_h), Sense::hover());
                    if sub_ui.is_rect_visible(rect) {
                        sub_ui.painter().with_clip_rect(rect).galley(
                            Pos2::new(rect.left(), rect.center().y - galley.size().y * 0.5),
                            galley,
                            ctx_in.tokens.text_muted,
                        );
                    }
                    if elided {
                        let _ =
                            crate::egui_shell::ui_kit::show_tooltip(&resp, ctx_in.tokens, crate::egui_shell::ui_kit::TooltipSpec::new(target_title));
                    }
                });
                crate::egui_shell::widgets::divider(ui);
            }

            // Keep the 5-tab Graph Inspector strip pinned above the vertical ScrollArea so tab switching
            // stays accessible even when scrolled deep into Advanced formatting controls (`R10.40`).
            if surface == StudioContextSurface::GraphInspector && active_id.and_then(|id| doc.graph_sheet(id)).is_some() {
                let tab_margin = egui::Margin::symmetric(ctx_in.tokens.metrics.space_md as i8, ctx_in.tokens.metrics.space_xs as i8);
                egui::Frame::NONE.inner_margin(tab_margin).show(ui, |ui| {
                    graph_inspector::render_graph_studio_tabs(ui, state, ctx_in.tokens, ctx_in.enabled, meta);
                });
                crate::egui_shell::widgets::divider(ui);
            }

            // Reserve dedicated right gutter inside ScrollArea so `Role::ScrollBar` NEVER overlaps any widget
            // and toggling collapsible sections (`Advanced`) never shifts Inspector or content width horizontally (`V4.12`).
            let body_margin = egui::Margin::symmetric(ctx_in.tokens.metrics.space_md as i8, ctx_in.tokens.metrics.space_xs as i8);
            egui::Frame::NONE.inner_margin(body_margin).show(ui, |ui| {
                let saved_scroll = crate::egui_shell::ui_kit::apply_muted_scroll_visuals(ui, ctx_in.tokens);
                let scroll_reserve = SCROLL_BAR_RESERVE_PT.max(ui.spacing().scroll.allocated_width() + STUDIO_INNER_PAD);
                let content_max_w = (ui.available_width() - scroll_reserve).max(120.0);
                let studio_scroll = egui::ScrollArea::vertical()
                    .id_salt("egui_shell.trailing_studio.scroll")
                    .auto_shrink([false, false])
                    .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::VisibleWhenNeeded)
                    .show(ui, |ui| {
                        saved_scroll.restore(ui);
                        egui::Frame::NONE.inner_margin(egui::Margin { right: STUDIO_INNER_PAD as i8, ..Default::default() }).show(ui, |ui| {
                            let capped_w = ui.available_width().min(content_max_w).max(120.0);
                            ui.set_max_width(capped_w);
                            ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Wrap);
                            match surface {
                                StudioContextSurface::MultipleVariablesFormula => {
                                    if let Some(ds) = active_id.and_then(|id| doc.data_sheet(id))
                                        && let TableArchetype::MultipleVariables(mv) = &ds.archetype
                                    {
                                        let mut rcx = ShellRenderCtx::new(app, ctx_in.tokens, meta, intents, ZLayer::Workspace);
                                        render_mv_formula_studio(ui, &mut rcx, ds, mv, state, caches, ctx_in);
                                        report.operand_highlight_count = state.mv.operand_highlights.len();
                                    }
                                }
                                StudioContextSurface::TableSelection => {
                                    let mut rcx = ShellRenderCtx::new(app, ctx_in.tokens, meta, intents, ZLayer::Workspace);
                                    render_table_selection_studio(ui, &mut rcx, active_id.and_then(|id| doc.data_sheet(id)), state, caches, ctx_in);
                                }
                                StudioContextSurface::MetadataHooks => {
                                    if let Some(info) = active_id.and_then(|id| doc.info_sheet(id)) {
                                        report.referenced_by_count = render_metadata_hooks_studio(ui, app, info, state, ctx_in, meta, intents);
                                    }
                                }
                                StudioContextSurface::ResultsInterpret => {
                                    if let Some(rs) = active_id.and_then(|id| doc.result_sheet(id)) {
                                        render_results_interpret_studio(ui, app, rs, state, ctx_in, meta, intents);
                                    }
                                }
                                StudioContextSurface::GraphInspector => {
                                    if let Some(gs) = active_id.and_then(|id| doc.graph_sheet(id)) {
                                        render_graph_inspector_studio(ui, app, gs, state, ctx_in, meta, intents);
                                    }
                                }
                                StudioContextSurface::DataPointDrillBack => {
                                    if let Some(gs) = active_id.and_then(|id| doc.graph_sheet(id)) {
                                        render_data_point_drill_back_studio(ui, app, gs, state, ctx_in, meta, intents);
                                    }
                                }
                                StudioContextSurface::PageLayoutComposer => {
                                    if let Some(ls) = active_id.and_then(|id| doc.layout_sheet(id)) {
                                        render_page_layout_composer_studio(ui, app, ls, state, ctx_in, meta, intents);
                                    }
                                }
                            }
                        });
                    });
                saved_scroll.restore(ui);
                crate::egui_shell::ui_kit::paint_vertical_scroll_overflow_cue(
                    ui,
                    ctx_in.tokens,
                    studio_scroll.inner_rect,
                    studio_scroll.content_size,
                    studio_scroll.state.clamped_offset(),
                );
            });
        })
        .response
        .rect;

    // If a tab/series/axis switch occurred inside the studio body this frame, flush any
    // buffered edit belonging to the previous context immediately on this frame.
    let post_ctx = state.current_edit_context(app, surface);
    if state.buffered.pending_edit.as_ref().is_some_and(|p| p.context != post_ctx) {
        for (cmd_id, params) in state.take_all_pending_buffered_commands(doc) {
            intents.push_engine(cmd_id, params);
        }
    }

    report.dock_rect_pt = Some(resp);
    if !ctx_in.layout.trailing_collapsed_to_rail && ctx_in.layout.trailing_visible && ctx_in.layout.trailing_splitter_w_pt > 0.5 {
        render_trailing_dock_splitter(ui, ctx_in, meta, intents);
    }
    report
}

fn render_trailing_dock_splitter(ui: &mut egui::Ui, ctx_in: TrailingStudioContext<'_>, meta: &mut FrameInspectMeta, intents: &mut PendingUiIntents) {
    let tokens = ctx_in.tokens;
    let metrics = tokens.metrics;
    let splitter_w = ctx_in.layout.trailing_splitter_w_pt;
    let splitter_panel = if ctx_in.layout.rtl_mirrored {
        egui::Panel::left("egui_shell.trailing_dock_splitter")
    } else {
        egui::Panel::right("egui_shell.trailing_dock_splitter")
    };
    splitter_panel.exact_size(splitter_w).resizable(false).frame(egui::Frame::NONE.fill(tokens.surface_backdrop)).show(ui, |ui| {
        let split_rect = ui.available_rect_before_wrap();
        let _ = ui.allocate_rect(split_rect, Sense::hover());
        let slop = ((metrics.splitter_hit_slop_w - split_rect.width()) * 0.5).max(0.0);
        let hit_rect = split_rect.expand2(Vec2::new(slop, 0.0)).intersect(meta.viewport_rect);
        ui.set_clip_rect(hit_rect);
        let enabled = ctx_in.enabled;
        let splitter_label = tr(tokens.locale, "inspector.dock_splitter");
        let sense = if enabled { Sense::click_and_drag() } else { Sense::hover() };
        let resp = ui.interact(hit_rect, ui.scope_id().with("inspector_dock_splitter"), sense);
        resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::Splitter, enabled, splitter_label));
        if enabled && (resp.hovered() || resp.dragged()) {
            ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
            crate::egui_shell::ui_kit::paint_splitter_gutter(ui.painter(), tokens, split_rect, false, enabled, resp.hovered(), resp.dragged());
        } else {
            crate::egui_shell::leading_dock::paint_dock_workspace_seam(ui.painter(), tokens, split_rect, ctx_in.layout.rtl_mirrored);
        }

        if enabled {
            if resp.double_clicked() {
                intents.push(UiIntent::SyncTrailingWidth { width_pt: metrics.inspector_default_w });
            } else if resp.dragged() {
                let delta_w = if ctx_in.layout.rtl_mirrored { resp.drag_delta().x } else { -resp.drag_delta().x };
                if delta_w.abs() > 0.01 {
                    let vw = ui.ctx().content_rect().width().max(1.0);
                    let target_center_min = if !ctx_in.layout.leading_collapsed_to_rail
                        && !ctx_in.layout.trailing_collapsed_to_rail
                        && vw >= metrics.inspector_collapse_breakpoint_w
                    {
                        480.0
                    } else {
                        metrics.center_stage_min_w
                    };
                    let max_for_center = vw
                        - ctx_in.layout.leading_dock_w_pt
                        - ctx_in.layout.leading_splitter_w_pt
                        - ctx_in.layout.trailing_splitter_w_pt
                        - target_center_min;
                    let new_w = crate::egui_shell::layout::pane_spec(crate::egui_shell::layout::SidePaneId::Inspector)
                        .clamp_width_with_cap(ctx_in.layout.trailing_dock_w_pt + delta_w, max_for_center);
                    intents.push(UiIntent::SyncTrailingWidth { width_pt: new_w });
                }
            }
        }

        FormCtx::new(ui, ctx_in.tokens, meta, ZLayer::SplitHandle).record_response(
            &resp,
            crate::egui_shell::FrameInspectEntryInput::new("inspector.dock_splitter", "splitter", splitter_label)
                .value(Some(json!({ "width_pt": ctx_in.layout.trailing_dock_w_pt })))
                .enabled(enabled)
                .disabled_reason(effective_disabled_reason(enabled, None, ctx_in.tokens.locale)),
        );
    });
}

#[cfg(test)]
mod tests;
