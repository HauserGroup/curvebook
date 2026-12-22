//! Native `egui` 3-pane Project Launcher, Table Schema Composer & Clone Pipeline Hub
//! (`docs/planning/gui-layout-spec.md` §8.1, `R15.3`).

use egui::{Align, Color32, CornerRadius, FontId, Key, Layout, Modifiers, Pos2, Rect, Response, Sense, Stroke, StrokeKind, Vec2};
use serde_json::json;

use crate::UiApp;
use crate::egui_shell::{FrameInspectEntryInput, FrameInspectMeta, PendingUiIntents, Tokens, UiIntent};
use crate::inspect::ZLayer;
use crate::tr;
use curvebook_doc::{SheetId, TableKind};
use curvebook_math::SafeClamp;

mod gallery;
mod hero_recent;
pub mod recent_summary;
#[cfg(test)]
mod tests;
pub use gallery::{build_sample_creation_intent, build_sample_creation_intent_with_options};

use gallery::{
    ensure_clone_source_default, render_clone_options_submodal, render_middle_import_data, render_middle_new_table, render_middle_open_example,
    render_middle_reuse_analysis, render_middle_sample_data, render_right_pane,
};
use hero_recent::{render_card_footer, render_card_header, render_left_rail, render_middle_open_file};

/// Ordered data archetypes selectable inside the 3-pane Welcome & Workspace Hub (`§8.1`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum WelcomeArchetypeChoice {
    Xy,
    #[default]
    Column,
    Grouped,
    Contingency,
    Survival,
    PartsOfWhole,
    MultipleVariables,
    Nested,
}

impl WelcomeArchetypeChoice {
    /// Ordered list of all eight supported CurveBook table archetypes.
    pub const ALL: [Self; 8] =
        [Self::Xy, Self::Column, Self::Grouped, Self::Contingency, Self::Survival, Self::PartsOfWhole, Self::MultipleVariables, Self::Nested];

    /// Primary core table types shown first inside **New Data Table** (`R10.37`).
    pub const PRIMARY: [Self; 7] = [Self::Xy, Self::Column, Self::Grouped, Self::Contingency, Self::Survival, Self::MultipleVariables, Self::Nested];

    /// Additional table types offered under the **Additional table types** disclosure (`R10.37`).
    pub const ADDITIONAL: [Self; 1] = [Self::PartsOfWhole];

    /// Whether this archetype belongs under **Additional table types**.
    #[must_use]
    pub const fn is_additional(self) -> bool {
        matches!(self, Self::PartsOfWhole)
    }

    /// Map a [`curvebook_doc::TableKind`] to its corresponding [`WelcomeArchetypeChoice`].
    #[must_use]
    pub const fn from_table_kind(kind: TableKind) -> Self {
        match kind {
            TableKind::Xy => Self::Xy,
            TableKind::Column => Self::Column,
            TableKind::Grouped => Self::Grouped,
            TableKind::Contingency => Self::Contingency,
            TableKind::Survival => Self::Survival,
            TableKind::PartsOfWhole => Self::PartsOfWhole,
            TableKind::MultipleVariables => Self::MultipleVariables,
            TableKind::Nested => Self::Nested,
        }
    }

    /// Engine command kind string accepted by `sheet.createData`.
    #[must_use]
    pub const fn as_command_kind(self) -> &'static str {
        match self {
            Self::Xy => "xy",
            Self::Column => "column",
            Self::Grouped => "grouped",
            Self::Contingency => "contingency",
            Self::Survival => "survival",
            Self::PartsOfWhole => "parts_of_whole",
            Self::MultipleVariables => "multiple_variables",
            Self::Nested => "nested",
        }
    }

    /// Corresponding [`curvebook_doc::TableKind`] variant.
    #[must_use]
    pub const fn table_kind(self) -> TableKind {
        match self {
            Self::Xy => TableKind::Xy,
            Self::Column => TableKind::Column,
            Self::Grouped => TableKind::Grouped,
            Self::Contingency => TableKind::Contingency,
            Self::Survival => TableKind::Survival,
            Self::PartsOfWhole => TableKind::PartsOfWhole,
            Self::MultipleVariables => TableKind::MultipleVariables,
            Self::Nested => TableKind::Nested,
        }
    }

    /// Localized archetype label from the verified i18n catalog.
    #[must_use]
    pub fn label(self, locale: &str) -> &'static str {
        match self {
            Self::Xy => tr(locale, "table.xy"),
            Self::Column => tr(locale, "table.column"),
            Self::Grouped => tr(locale, "table.grouped"),
            Self::Contingency => tr(locale, "table.contingency"),
            Self::Survival => tr(locale, "table.survival"),
            Self::PartsOfWhole => tr(locale, "table.parts_of_whole"),
            Self::MultipleVariables => tr(locale, "table.multiple_variables"),
            Self::Nested => tr(locale, "table.nested"),
        }
    }

    /// Inspector widget identifier for this archetype button.
    #[must_use]
    pub const fn widget_id(self) -> &'static str {
        match self {
            Self::Xy => "welcome.arch.xy",
            Self::Column => "welcome.arch.column",
            Self::Grouped => "welcome.arch.grouped",
            Self::Contingency => "welcome.arch.contingency",
            Self::Survival => "welcome.arch.survival",
            Self::PartsOfWhole => "welcome.arch.parts_of_whole",
            Self::MultipleVariables => "welcome.arch.multiple_variables",
            Self::Nested => "welcome.arch.nested",
        }
    }
}

/// Data import route selectable inside `WelcomeLeftMode::ImportData` (`R10.37`, `R10.38`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum WelcomeImportSource {
    #[default]
    SpreadsheetData,
    Pzfx,
    ArchiveFile,
    PlateMapEditor,
}

impl WelcomeImportSource {
    /// Ordered list of import routes surfaced in the Welcome **Import** pane.
    pub const ALL: [Self; 4] = [Self::SpreadsheetData, Self::Pzfx, Self::ArchiveFile, Self::PlateMapEditor];

    /// Inspector widget identifier for this import source option.
    #[must_use]
    pub const fn widget_id(self) -> &'static str {
        match self {
            Self::SpreadsheetData => "welcome.import.data",
            Self::Pzfx => "welcome.import.pzfx",
            Self::ArchiveFile => "welcome.import.archive",
            Self::PlateMapEditor => "welcome.import.reshape",
        }
    }

    /// Localized display label for this import source.
    #[must_use]
    pub fn label(self, locale: &str) -> &'static str {
        match self {
            Self::SpreadsheetData => tr(locale, "cmd.ui.import.data.open"),
            Self::Pzfx => tr(locale, "cmd.table.importPzfx"),
            Self::ArchiveFile => tr(locale, "cmd.table.importPrism"),
            Self::PlateMapEditor => tr(locale, "menu.file.import_reshape"),
        }
    }

    /// Concise localized summary shown below the import source list.
    #[must_use]
    pub fn summary(self, locale: &str) -> &'static str {
        match self {
            Self::SpreadsheetData => tr(locale, "welcome.import.data_summary"),
            Self::Pzfx => tr(locale, "welcome.import.pzfx_summary"),
            Self::ArchiveFile => tr(locale, "welcome.import.prism_summary"),
            Self::PlateMapEditor => tr(locale, "welcome.import.reshape_summary"),
        }
    }

    /// Underlying engine or UI command identifier for inspection metadata.
    #[must_use]
    pub const fn command_id(self) -> Option<&'static str> {
        match self {
            Self::SpreadsheetData => Some("ui.import.data.open"),
            Self::Pzfx => Some("table.importPzfx"),
            Self::ArchiveFile => Some("table.importPrism"),
            Self::PlateMapEditor => Some("ui.import.reshape.open"),
        }
    }

    /// Whether this route opens an external file directly and is therefore blocked under `RejectExternal`.
    #[must_use]
    pub const fn requires_external_file(self) -> bool {
        matches!(self, Self::SpreadsheetData | Self::Pzfx | Self::ArchiveFile)
    }
}

/// Active left-rail entry inside the 3-pane Welcome & Workspace Hub.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum WelcomeLeftMode {
    OpenFile,
    ImportData,
    NewTableArchetype(WelcomeArchetypeChoice),
    OpenExample,
    SampleData,
    StarterTemplates,
    ClonePipeline,
}

impl Default for WelcomeLeftMode {
    fn default() -> Self {
        Self::NewTableArchetype(WelcomeArchetypeChoice::Column)
    }
}

/// Editable table schema & clone draft maintained locally inside [`WelcomeHubEguiState`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WelcomeSchemaDraft {
    pub archetype: WelcomeArchetypeChoice,
    pub title: String,
    pub cols: usize,
    pub rows: usize,
    pub subcols: usize,
    pub paired_design: bool,
    pub auto_graph: bool,
    pub auto_info: bool,
    pub entry_mode_sample: bool,
    pub selected_example_index: usize,
    pub example_open_mode: curvebook_engine::ExampleOpenMode,
    pub selected_sample_index: usize,
    pub include_sample_notes: bool,
    pub x_mode_kind: usize,
    pub x_title: String,
    pub y_subcolumn_kind: usize,
    pub col_design_kind: usize,
    pub row_factor_title: String,
    pub column_factor_title: String,
    pub survival_time_kind: usize,
    pub survival_time_title: String,
    pub survival_event_code: i64,
    pub survival_censored_code: i64,
    pub mv_role_kinds: Vec<usize>,
    pub selected_template_index: usize,
    pub clone_source_sheet_id: Option<SheetId>,
    pub clone_include_downstream: bool,
    pub clone_graphs: bool,
    pub clone_layouts: bool,
    pub clone_clear_values: bool,
    pub clone_keep_x: bool,
    pub clone_clear_column_titles: bool,
    pub clone_clear_row_titles: bool,
    pub clone_rerun_analyses: bool,
    pub clone_override_replicates: bool,
    pub clone_override_replicates_count: usize,
}

impl Default for WelcomeSchemaDraft {
    fn default() -> Self {
        Self {
            archetype: WelcomeArchetypeChoice::Column,
            title: String::new(),
            cols: 3,
            rows: 12,
            subcols: 3,
            paired_design: false,
            auto_graph: true,
            auto_info: true,
            entry_mode_sample: false,
            selected_example_index: 0,
            example_open_mode: curvebook_engine::ExampleOpenMode::CompleteProject,
            selected_sample_index: 0,
            include_sample_notes: false,
            x_mode_kind: 0,
            x_title: String::from("X"),
            y_subcolumn_kind: 0,
            col_design_kind: 0,
            row_factor_title: String::from("Row Factor"),
            column_factor_title: String::from("Column Factor"),
            survival_time_kind: 0,
            survival_time_title: String::from("Time"),
            survival_event_code: 1,
            survival_censored_code: 0,
            mv_role_kinds: vec![0, 1, 0, 0, 2, 0],
            selected_template_index: 0,
            clone_source_sheet_id: None,
            clone_include_downstream: true,
            clone_graphs: true,
            clone_layouts: true,
            clone_clear_values: false,
            clone_keep_x: true,
            clone_clear_column_titles: false,
            clone_clear_row_titles: false,
            clone_rerun_analyses: true,
            clone_override_replicates: false,
            clone_override_replicates_count: 3,
        }
    }
}

/// Persistent `egui_shell` state for the 3-pane Welcome & Workspace Hub.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WelcomeHubEguiState {
    pub left_mode: WelcomeLeftMode,
    pub schema: WelcomeSchemaDraft,
    /// Selected import format when [`WelcomeLeftMode::ImportData`] is active (`R10.37`).
    pub import_source: WelcomeImportSource,
    /// Whether the **Additional table types** disclosure (containing **Parts of Whole**) is expanded (`R10.37`).
    pub additional_table_types_open: bool,
    /// Remembers whether **Reuse an Analysis** last showed **Clone Pipeline** (`true`) or **New from Template** (`false`).
    pub reuse_prefers_clone: bool,
    pub clone_options_open: bool,
    pub clone_options_snapshot: Option<WelcomeSchemaDraft>,
    pub open_file_path_draft: String,
    pub open_file_request_count: u64,
    pub template_error: Option<String>,
    /// Inline error from the last failed `Load Sample` attempt (cleared on any sample-mode change).
    pub sample_error: Option<String>,
    /// Inline error from the last failed or policy-rejected `Open` / `Import` attempt.
    pub open_file_error: Option<String>,
    /// Snapshot of `app.mutation_seq()` when `project.open` or an import command was dispatched; closes launcher only once it succeeds.
    pub pending_open_mutation_seq: Option<u64>,
    /// `egui` frame counter when `pending_open_mutation_seq` was armed, so a cancelled native picker disarms on the next settled frame.
    pub pending_open_frame_nr: u64,
    /// Snapshot of `app.canvas_dialogs.status_banner` before dispatch so a stale pre-existing banner is never rendered as an error.
    pub pending_open_prior_banner: Option<String>,
    /// Snapshot of `app.canvas_dialogs.active_notice().map(|n| n.event_id)` before dispatch (`R10.58`).
    pub pending_open_prior_notice_id: Option<u64>,
    /// Whether the armed open/import dispatch came from `welcome.btn.open_template_file` (routes errors to `template_error`).
    pub pending_open_is_template: bool,
}

/// Per-frame layout report returned by [`render_welcome_hub`].
#[derive(Debug, Clone, Default, PartialEq)]
pub struct WelcomeHubFrameReport {
    pub card_rect_pt: Option<Rect>,
    pub left_rail_rect_pt: Option<Rect>,
    pub middle_pane_rect_pt: Option<Rect>,
    pub right_pane_rect_pt: Option<Rect>,
    pub schematic_rect_pt: Option<Rect>,
    pub clone_modal_rect_pt: Option<Rect>,
    pub cancel_visible: bool,
}

#[derive(Debug, Clone, Copy)]
struct LabelSpec<'a> {
    widget_id: &'a str,
    role: &'a str,
    a11y_role: egui::Role,
    label: &'a str,
    command_id: Option<&'a str>,
    selected: bool,
    enabled: bool,
    disabled_reason: Option<&'a str>,
    z_layer: ZLayer,
}

impl<'a> LabelSpec<'a> {
    const fn tab(widget_id: &'a str, label: &'a str, selected: bool, enabled: bool, z_layer: ZLayer) -> Self {
        Self { widget_id, role: "tab", a11y_role: egui::Role::Tab, label, command_id: None, selected, enabled, disabled_reason: None, z_layer }
    }

    const fn radio(widget_id: &'a str, label: &'a str, selected: bool, enabled: bool, z_layer: ZLayer) -> Self {
        Self {
            widget_id,
            role: "radio",
            a11y_role: egui::Role::RadioButton,
            label,
            command_id: None,
            selected,
            enabled,
            disabled_reason: None,
            z_layer,
        }
    }

    const fn button(widget_id: &'a str, label: &'a str, selected: bool, enabled: bool, z_layer: ZLayer) -> Self {
        Self { widget_id, role: "button", a11y_role: egui::Role::Button, label, command_id: None, selected, enabled, disabled_reason: None, z_layer }
    }

    const fn command(mut self, cmd: &'a str) -> Self {
        self.command_id = Some(cmd);
        self
    }

    const fn disabled_reason(mut self, reason: Option<&'a str>) -> Self {
        self.disabled_reason = reason;
        self
    }
}

fn render_wrapped_status_text(
    ui: &mut egui::Ui,
    widget_id: &str,
    text: &str,
    color: Color32,
    selectable: bool,
    z_layer: ZLayer,
    meta: &mut FrameInspectMeta,
) {
    let mut lbl = egui::Label::new(egui::RichText::new(text).small().color(color)).wrap();
    if selectable {
        lbl = lbl.selectable(true);
    }
    let resp = ui.add(lbl);
    let vis_clip = if meta.viewport_rect.is_positive() { ui.clip_rect().intersect(meta.viewport_rect) } else { ui.clip_rect() };
    if resp.rect.intersect(vis_clip).is_positive() {
        meta.record_response(
            ui,
            &resp,
            FrameInspectEntryInput {
                widget_id,
                role: "text",
                label: text,
                command_id: None,
                value: None,
                enabled: true,
                disabled_reason: None,
                z_layer,
                ellipsized: false,
                full_label: None,
            },
        );
    }
}

fn render_title_field(ui: &mut egui::Ui, cx: &mut WelcomeMiddleCtx<'_>, hint: &str) {
    let locale = cx.app.locale.as_str();
    let label = tr(locale, "welcome.field.title");
    render_plain_clipped_label(ui, label, crate::egui_shell::fonts::section_heading_font_id(ui.ctx(), cx.tokens), cx.tokens.text_strong);
    render_clipped_text_edit(
        ui,
        &mut cx.state.schema.title,
        cx.tokens,
        cx.meta,
        TextEditSpec {
            widget_id: "welcome.input.title",
            label,
            hint,
            width: (cx.content_w - 8.0).max(80.0),
            enabled: cx.enabled,
            z_layer: cx.z_layer,
        },
    );
}

fn render_radio_list(
    ui: &mut egui::Ui,
    width: f32,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    options: &[(usize, &str, &str)],
    current: usize,
    (enabled, z_layer, spacing): (bool, ZLayer, f32),
) -> Option<usize> {
    let mut picked = None;
    for &(idx, wid, lbl) in options {
        if render_pill_button(ui, width, tokens, meta, LabelSpec::radio(wid, lbl, current == idx, enabled, z_layer)) && enabled {
            picked = Some(idx);
        }
        ui.add_space(spacing);
    }
    picked
}

fn render_radio_grid_2col(
    ui: &mut egui::Ui,
    content_w: f32,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    options: &[(&str, &str)],
    current: usize,
    (enabled, z_layer): (bool, ZLayer),
) -> Option<usize> {
    let mut picked = None;
    let chip_w = ((content_w - 6.0) * 0.5).max(56.0);
    let row_h = tokens.metrics.min_hit_target_pt;
    for (chunk_idx, pair) in options.chunks(2).enumerate() {
        if rect_visible_in_clip(ui, Vec2::new(content_w, row_h)) {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                for (offset, &(wid, lbl)) in pair.iter().enumerate() {
                    let idx = chunk_idx * 2 + offset;
                    if render_pill_button(ui, chip_w, tokens, meta, LabelSpec::radio(wid, lbl, current == idx, enabled, z_layer)) && enabled {
                        picked = Some(idx);
                    }
                }
            });
        } else {
            ui.allocate_space(Vec2::new(content_w, row_h));
        }
    }
    picked
}

fn render_check_toggle_mut(
    ui: &mut egui::Ui,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    widget_id: &str,
    label: &str,
    checked: &mut bool,
    (enabled, disabled_reason, z_layer): (bool, Option<&str>, ZLayer),
) {
    if render_check_toggle(ui, tokens, meta, CheckToggleSpec { widget_id, label, checked: *checked, enabled, disabled_reason, z_layer }) && enabled {
        *checked = !*checked;
    }
}

struct WelcomeMiddleCtx<'a> {
    app: &'a UiApp,
    state: &'a mut WelcomeHubEguiState,
    tokens: &'a Tokens,
    enabled: bool,
    z_layer: ZLayer,
    meta: &'a mut FrameInspectMeta,
    intents: &'a mut PendingUiIntents,
    content_w: f32,
}

struct WelcomeFooterCtx<'a> {
    app: &'a UiApp,
    state: &'a mut WelcomeHubEguiState,
    tokens: &'a Tokens,
    enabled: bool,
    cancel_visible: bool,
    z_layer: ZLayer,
    meta: &'a mut FrameInspectMeta,
    intents: &'a mut PendingUiIntents,
}

#[derive(Debug, Clone, Copy)]
struct TextEditSpec<'a> {
    widget_id: &'a str,
    label: &'a str,
    hint: &'a str,
    width: f32,
    enabled: bool,
    z_layer: ZLayer,
}

#[derive(Debug, Clone, Copy)]
struct ArchRailButtonSpec<'a> {
    arch: WelcomeArchetypeChoice,
    width: f32,
    selected: bool,
    enabled: bool,
    locale: &'a str,
    z_layer: ZLayer,
}

#[derive(Debug, Clone, Copy)]
struct ActionButtonSpec<'a> {
    max_w: f32,
    primary: bool,
    enabled: bool,
    label: &'a str,
    widget_id: &'a str,
    command_id: Option<&'a str>,
    disabled_reason: Option<&'a str>,
    z_layer: ZLayer,
}

#[derive(Debug, Clone, Copy)]
struct CheckToggleSpec<'a> {
    widget_id: &'a str,
    label: &'a str,
    checked: bool,
    enabled: bool,
    disabled_reason: Option<&'a str>,
    z_layer: ZLayer,
}

#[derive(Debug, Clone)]
struct StepperSpec<'a, T> {
    widget_id: &'a str,
    label: &'a str,
    value: T,
    range: std::ops::RangeInclusive<T>,
    enabled: bool,
    z_layer: ZLayer,
}

fn clear_pending_open(state: &mut WelcomeHubEguiState) {
    state.pending_open_mutation_seq = None;
    state.pending_open_frame_nr = 0;
    state.pending_open_prior_banner = None;
    state.pending_open_prior_notice_id = None;
    state.pending_open_is_template = false;
}

fn begin_pending_open(app: &UiApp, state: &mut WelcomeHubEguiState, frame_nr: u64, is_template: bool) {
    state.pending_open_mutation_seq = Some(app.mutation_seq());
    state.pending_open_frame_nr = frame_nr;
    state.pending_open_prior_banner = app.canvas_dialogs.status_banner.clone();
    state.pending_open_prior_notice_id = app.canvas_dialogs.active_notice().map(|n| n.event_id);
    state.pending_open_is_template = is_template;
}

/// Render the centered 3-pane Welcome & Workspace Hub inside `CenterStage` (`§8.1`).
pub fn render_welcome_hub(
    ui: &mut egui::Ui,
    app: &UiApp,
    state: &mut WelcomeHubEguiState,
    tokens: &Tokens,
    enabled: bool,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) -> WelcomeHubFrameReport {
    let mut report = WelcomeHubFrameReport::default();
    let doc = app.document();
    let empty_project = doc.total_sheet_count() == 0;
    let cancel_visible = !empty_project;
    report.cancel_visible = cancel_visible;
    ensure_clone_source_default(app, state);

    if let Some(prev_seq) = state.pending_open_mutation_seq {
        if app.mutation_seq() != prev_seq {
            clear_pending_open(state);
            state.open_file_error = None;
            state.template_error = None;
            intents.push(UiIntent::SetLauncherOpen { open: false });
        } else if !ui.ctx().will_discard() && ui.ctx().cumulative_frame_nr() > state.pending_open_frame_nr {
            let new_banner = app
                .canvas_dialogs
                .active_notice()
                .filter(|n| state.pending_open_prior_notice_id != Some(n.event_id))
                .map(|n| n.message.clone())
                .or_else(|| app.canvas_dialogs.status_banner.as_ref().filter(|b| state.pending_open_prior_banner.as_ref() != Some(*b)).cloned());
            if let Some(banner) = new_banner {
                if state.pending_open_is_template {
                    state.template_error = Some(banner);
                } else {
                    state.open_file_error = Some(banner);
                }
                clear_pending_open(state);
            } else if matches!(app.canvas_dialogs.active_dialog, crate::dialogs_canvas::ActiveDialog::None) {
                clear_pending_open(state);
            }
        }
    }

    let stage_rect = ui.max_rect();
    if !stage_rect.is_positive() {
        return report;
    }

    if !empty_project {
        ui.painter().rect_filled(stage_rect, CornerRadius::ZERO, tokens.scrim);
        if enabled && !state.clone_options_open && crate::egui_shell::ui_kit::consume_key_if(ui, true, Modifiers::NONE, Key::Escape) {
            clear_pending_open(state);
            intents.push(UiIntent::SetLauncherOpen { open: false });
        }
    }

    let pad_x = if stage_rect.width() < 640.0 { 6.0 } else { 16.0 };
    let pad_y = if stage_rect.height() < 360.0 { 6.0 } else { 14.0 };
    let card_w = (stage_rect.width() - pad_x * 2.0).clamp_or_lo(240.0_f32.min(stage_rect.width()), 880.0);
    let card_h = (stage_rect.height() - pad_y * 2.0).clamp_or_lo(220.0_f32.min(stage_rect.height()), 540.0);
    let card_rect = Rect::from_center_size(stage_rect.center(), Vec2::new(card_w, card_h));
    report.card_rect_pt = Some(card_rect);

    let card_z = if empty_project { ZLayer::FloatingOverlay } else { ZLayer::ModalDialog };
    let card_enabled = enabled && !state.clone_options_open;

    let mut card_ui = ui.new_child(egui::UiBuilder::new().max_rect(card_rect).layout(Layout::top_down(Align::Min)));
    card_ui.set_clip_rect(card_rect);
    if !card_enabled {
        card_ui.disable();
    }
    card_ui.painter().rect_filled(card_rect, CornerRadius::same(tokens.metrics.radius_lg), tokens.surface_bg);
    card_ui.painter().rect_stroke(card_rect, CornerRadius::same(tokens.metrics.radius_lg), Stroke::new(1.0, tokens.border), StrokeKind::Inside);

    let inner_rect = card_rect.shrink2(Vec2::new(12.0, 10.0));
    let header_h = 36.0;
    let footer_h = 30.0;
    let header_rect = Rect::from_min_size(inner_rect.min, Vec2::new(inner_rect.width(), header_h));
    let footer_rect = Rect::from_min_size(Pos2::new(inner_rect.left(), inner_rect.bottom() - footer_h), Vec2::new(inner_rect.width(), footer_h));
    let body_rect =
        Rect::from_min_max(Pos2::new(inner_rect.left(), header_rect.bottom() + 6.0), Pos2::new(inner_rect.right(), footer_rect.top() - 8.0));

    let mut header_ui = card_ui.new_child(egui::UiBuilder::new().max_rect(header_rect).layout(Layout::top_down(Align::Min)));
    header_ui.set_clip_rect(header_rect);
    render_card_header(&mut header_ui, app, tokens, card_z, meta);

    let body_w = body_rect.width().max(200.0);
    let body_h = body_rect.height().max(80.0);
    let left_w = (body_w * 0.27).clamp_or_lo(124.0_f32.min(body_w * 0.34), 206.0);
    let mid_w = (body_w * 0.38).clamp_or_lo(148.0_f32.min(body_w * 0.42), 340.0);
    let right_w = (body_w - left_w - mid_w - 16.0).max(90.0);

    let left_rect = Rect::from_min_size(body_rect.min, Vec2::new(left_w, body_h));
    let mid_rect = Rect::from_min_size(Pos2::new(left_rect.right() + 8.0, body_rect.top()), Vec2::new(mid_w, body_h));
    let right_rect = Rect::from_min_size(Pos2::new(mid_rect.right() + 8.0, body_rect.top()), Vec2::new(right_w, body_h));
    report.left_rail_rect_pt = Some(left_rect);
    report.middle_pane_rect_pt = Some(mid_rect);
    report.right_pane_rect_pt = Some(right_rect);

    let mut left_ui = card_ui.new_child(egui::UiBuilder::new().max_rect(left_rect).layout(Layout::top_down(Align::Min)));
    left_ui.set_clip_rect(left_rect);
    super::ui_kit::apply_platform_scroll_style(&mut left_ui, tokens);
    render_left_rail(&mut left_ui, app, state, tokens, card_enabled, card_z, meta);

    super::ui_kit::paint_vline_snapped(
        card_ui.painter(),
        left_rect.right() + 4.0,
        body_rect.top(),
        body_rect.bottom(),
        Stroke::new(tokens.metrics.stroke_thin_pt, tokens.divider),
    );

    let mut mid_ui = card_ui.new_child(egui::UiBuilder::new().max_rect(mid_rect).layout(Layout::top_down(Align::Min)));
    mid_ui.set_clip_rect(mid_rect);
    super::ui_kit::apply_platform_scroll_style(&mut mid_ui, tokens);
    let mut mid_rcx = super::ShellRenderCtx::new(app, tokens, meta, intents, card_z);
    render_middle_pane(&mut mid_ui, &mut mid_rcx, state, card_enabled);

    super::ui_kit::paint_vline_snapped(
        card_ui.painter(),
        mid_rect.right() + 4.0,
        body_rect.top(),
        body_rect.bottom(),
        Stroke::new(tokens.metrics.stroke_thin_pt, tokens.divider),
    );

    let mut right_ui = card_ui.new_child(egui::UiBuilder::new().max_rect(right_rect).layout(Layout::top_down(Align::Min)));
    right_ui.set_clip_rect(right_rect);
    super::ui_kit::apply_platform_scroll_style(&mut right_ui, tokens);
    report.schematic_rect_pt = render_right_pane(&mut right_ui, app, state, tokens, card_enabled, card_z, meta);

    super::ui_kit::paint_hline_snapped(
        card_ui.painter(),
        inner_rect.left(),
        inner_rect.right(),
        footer_rect.top() - 4.0,
        Stroke::new(tokens.metrics.stroke_thin_pt, tokens.divider),
    );

    let mut footer_ui = card_ui.new_child(egui::UiBuilder::new().max_rect(footer_rect).layout(Layout::top_down(Align::Min)));
    footer_ui.set_clip_rect(footer_rect);
    let mut footer_cx = WelcomeFooterCtx { app, state, tokens, enabled: card_enabled, cancel_visible, z_layer: card_z, meta, intents };
    render_card_footer(&mut footer_ui, &mut footer_cx);

    if state.clone_options_open {
        report.clone_modal_rect_pt = render_clone_options_submodal(ui, app, state, tokens, enabled, meta);
    }

    report
}

pub(super) fn show_welcome_scroll<R>(ui: &mut egui::Ui, id_salt: &str, tokens: &Tokens, add_contents: impl FnOnce(&mut egui::Ui) -> R) -> Option<R> {
    let saved = super::ui_kit::apply_muted_scroll_visuals(ui, tokens);
    let out = egui::ScrollArea::vertical().id_salt(id_salt).auto_shrink([false, false]).show(ui, |ui| {
        saved.restore(ui);
        add_contents(ui)
    });
    saved.restore(ui);
    Some(out.inner)
}

fn render_middle_pane(ui: &mut egui::Ui, rcx: &mut super::ShellRenderCtx<'_>, state: &mut WelcomeHubEguiState, enabled: bool) {
    let app = rcx.app;
    let tokens = rcx.tokens;
    let z_layer = rcx.z_layer;
    let meta = &mut *rcx.meta;
    let intents = &mut *rcx.intents;
    let _ = show_welcome_scroll(ui, "welcome_mid_pane_scroll", tokens, |ui| {
        let content_w = (ui.available_width() - 12.0).max(120.0);
        ui.set_max_width(content_w);

        let left_mode = state.left_mode;
        let mut cx = WelcomeMiddleCtx { app, state, tokens, enabled, z_layer, meta, intents, content_w };
        match left_mode {
            WelcomeLeftMode::OpenFile => {
                render_middle_open_file(ui, &mut cx);
            }
            WelcomeLeftMode::ImportData => {
                render_middle_import_data(ui, &mut cx);
            }
            WelcomeLeftMode::NewTableArchetype(arch) => {
                render_middle_new_table(ui, &mut cx, arch);
            }
            WelcomeLeftMode::OpenExample => {
                render_middle_open_example(ui, &mut cx);
            }
            WelcomeLeftMode::SampleData => {
                render_middle_sample_data(ui, &mut cx);
            }
            WelcomeLeftMode::StarterTemplates | WelcomeLeftMode::ClonePipeline => {
                render_middle_reuse_analysis(ui, &mut cx);
            }
        }
    });
}

fn rect_visible_in_clip(ui: &egui::Ui, size: Vec2) -> bool {
    let predicted = Rect::from_min_size(ui.cursor().min, size);
    let visible = predicted.intersect(ui.clip_rect());
    visible.height() >= 4.0 && visible.width() >= 4.0
}

fn allocate_visible_slot(ui: &mut egui::Ui, size: Vec2, sense: Sense) -> Option<(Rect, Response)> {
    if !rect_visible_in_clip(ui, size) {
        ui.allocate_space(size);
        return None;
    }
    Some(ui.allocate_exact_size(size, sense))
}

fn render_clipped_text_edit(ui: &mut egui::Ui, text: &mut String, tokens: &Tokens, meta: &mut FrameInspectMeta, spec: TextEditSpec<'_>) {
    let TextEditSpec { widget_id, label, hint, width, enabled, z_layer } = spec;
    let min_h = tokens.metrics.min_hit_target_pt;
    if !rect_visible_in_clip(ui, Vec2::new(width, min_h)) {
        ui.allocate_space(Vec2::new(width, min_h));
        return;
    }
    let resp = super::ui_kit::input_border_scope(ui, tokens, |ui| {
        ui.add_enabled(enabled, super::ui_kit::singleline_text_edit(text).hint_text(hint).desired_width(width).min_size(Vec2::new(width, min_h)))
    });
    let ak_label = if label.is_empty() { hint.to_owned() } else { label.to_owned() };
    resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::TextInput, enabled, ak_label.clone()));
    if resp.rect.intersect(ui.clip_rect()).height() >= 4.0 {
        meta.record_response(
            ui,
            &resp,
            FrameInspectEntryInput {
                widget_id,
                role: "textbox",
                label,
                command_id: None,
                value: Some(json!(text)),
                enabled,
                disabled_reason: None,
                z_layer,
                ellipsized: false,
                full_label: None,
            },
        );
    }
}

fn render_plain_clipped_label(ui: &mut egui::Ui, text: &str, font: FontId, color: Color32) {
    let max_w = ui.available_width().max(24.0);
    render_plain_clipped_label_w(ui, text, max_w, font, color);
}

fn render_plain_clipped_label_w(ui: &mut egui::Ui, text: &str, max_w: f32, font: FontId, color: Color32) {
    super::ui_kit::plain_clipped_label(ui, text, max_w, 15.0, font, color, true);
}

fn render_glyph_row_button(
    ui: &mut egui::Ui,
    width: f32,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    spec: LabelSpec<'_>,
    bordered_idle: bool,
    paint_glyph: impl FnOnce(&egui::Painter, Rect, Color32),
) -> bool {
    let row_h = tokens.metrics.min_hit_target_pt;
    let Some((rect, mut resp)) = allocate_visible_slot(ui, Vec2::new(width, row_h), if spec.enabled { Sense::click() } else { Sense::hover() })
    else {
        return false;
    };
    resp = if spec.enabled { resp.on_hover_cursor(egui::CursorIcon::PointingHand) } else { resp.on_hover_cursor(egui::CursorIcon::Default) };
    let fg = if !spec.enabled {
        tokens.text_disabled
    } else if spec.selected {
        tokens.selected_accent_text()
    } else {
        tokens.text_primary
    };
    let text_max_w = (width - 28.0).max(16.0);
    let (galley, ellipsized) =
        super::ui_kit::elided_galley(ui.painter(), spec.label, FontId::proportional(tokens.metrics.font_ui_body_pt), fg, text_max_w, false);

    let radius = CornerRadius::same(tokens.metrics.radius_md);
    if bordered_idle {
        let (bg, mut stroke) = super::ui_kit::role_colors(
            tokens,
            super::ui_kit::ButtonRole::Toggle,
            spec.selected,
            spec.enabled,
            spec.enabled && resp.hovered(),
            spec.enabled && resp.is_pointer_button_down_on(),
            None,
        );
        if spec.enabled && resp.has_focus() {
            stroke = Stroke::new(tokens.metrics.stroke_focus_pt, tokens.focus_ring);
        }
        if bg != Color32::TRANSPARENT || stroke != Stroke::NONE {
            super::ui_kit::paint_rect_snapped(ui.painter(), rect, radius, bg, stroke, StrokeKind::Inside);
        }
    } else {
        // Mode list rows share the canonical list-row selection (`active_bg` + leading accent bar,
        // `docs/design-language.md` "List row") with the Navigator and Family pane.
        crate::egui_shell::widgets::paint_hover_row(ui, rect, radius, resp.hovered() && spec.enabled, spec.selected, tokens);
    }

    let glyph_rect = Rect::from_min_size(Pos2::new(rect.left() + 6.0, rect.center().y - 5.0), Vec2::new(12.0, 10.0));
    paint_glyph(ui.painter(), glyph_rect, fg);

    let text_rect = Rect::from_min_max(Pos2::new(rect.left() + 22.0, rect.top() + 2.0), Pos2::new(rect.right() - 4.0, rect.bottom() - 2.0));
    ui.painter().with_clip_rect(text_rect.intersect(ui.clip_rect())).galley(
        Pos2::new(text_rect.left(), super::ui_kit::centered_singleline_text_y(ui.painter(), rect, &galley)),
        galley,
        fg,
    );

    if ellipsized {
        resp = super::ui_kit::show_tooltip(&resp, tokens, super::ui_kit::TooltipSpec::new(spec.label));
    }
    let a11y_label = spec.label.to_owned();
    let (enabled, selected, a11y_role) = (spec.enabled, spec.selected, spec.a11y_role);
    resp.widget_info(move || egui::WidgetInfo::selected(a11y_role, enabled, selected, a11y_label.clone()));
    meta.record_response(
        ui,
        &resp,
        FrameInspectEntryInput {
            widget_id: spec.widget_id,
            role: spec.role,
            label: spec.label,
            command_id: spec.command_id,
            value: Some(json!({ "selected": selected })),
            enabled,
            disabled_reason: (!enabled).then_some(spec.disabled_reason).flatten(),
            z_layer: spec.z_layer,
            ellipsized,
            full_label: ellipsized.then_some(spec.label),
        },
    );
    enabled && resp.clicked()
}

struct DisclosureButtonSpec<'a> {
    width: f32,
    widget_id: &'a str,
    label: &'a str,
    open: bool,
    enabled: bool,
    z_layer: ZLayer,
}

fn render_disclosure_button(ui: &mut egui::Ui, tokens: &Tokens, meta: &mut FrameInspectMeta, spec: DisclosureButtonSpec<'_>) -> bool {
    let DisclosureButtonSpec { width, widget_id, label, open, enabled, z_layer } = spec;
    let row_h = tokens.metrics.min_hit_target_pt;
    let Some((rect, mut resp)) = allocate_visible_slot(ui, Vec2::new(width, row_h), if enabled { Sense::click() } else { Sense::hover() }) else {
        return false;
    };
    let fg = if !enabled {
        tokens.text_disabled
    } else if resp.hovered() || open {
        tokens.text_strong
    } else {
        tokens.text_muted
    };
    let radius = CornerRadius::same(tokens.metrics.radius_md);
    if resp.hovered() && enabled {
        ui.painter().rect_filled(rect, radius, tokens.hover_bg);
    }

    // Crisp 1.5 pt vector disclosure chevron (pointing right when collapsed, downward when expanded)
    let cx = rect.left() + 10.0;
    let cy = rect.center().y;
    let r = 3.2_f32;
    let chevron_stroke = Stroke::new(1.5, fg);
    if open {
        ui.painter().line_segment([Pos2::new(cx - r, cy - r * 0.4), Pos2::new(cx, cy + r * 0.55)], chevron_stroke);
        ui.painter().line_segment([Pos2::new(cx, cy + r * 0.55), Pos2::new(cx + r, cy - r * 0.4)], chevron_stroke);
    } else {
        ui.painter().line_segment([Pos2::new(cx - r * 0.4, cy - r), Pos2::new(cx + r * 0.55, cy)], chevron_stroke);
        ui.painter().line_segment([Pos2::new(cx + r * 0.55, cy), Pos2::new(cx - r * 0.4, cy + r)], chevron_stroke);
    }

    let text_max_w = (width - 24.0).max(16.0);
    let (galley, ellipsized) =
        super::ui_kit::elided_galley(ui.painter(), label, FontId::proportional(tokens.metrics.font_ui_body_pt), fg, text_max_w, false);
    let text_rect = Rect::from_min_max(Pos2::new(rect.left() + 20.0, rect.top() + 2.0), Pos2::new(rect.right() - 4.0, rect.bottom() - 2.0));
    ui.painter().with_clip_rect(text_rect.intersect(ui.clip_rect())).galley(
        Pos2::new(text_rect.left(), super::ui_kit::centered_singleline_text_y(ui.painter(), rect, &galley)),
        galley,
        fg,
    );

    if ellipsized {
        resp = super::ui_kit::show_tooltip(&resp, tokens, super::ui_kit::TooltipSpec::new(label));
    }
    let a11y_label = label.to_owned();
    resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::DisclosureTriangle, enabled, a11y_label.clone()));
    ui.ctx().accesskit_node_builder(resp.id, |node| node.set_expanded(open));
    meta.record_response(
        ui,
        &resp,
        FrameInspectEntryInput {
            widget_id,
            role: "button",
            label,
            command_id: None,
            value: Some(json!({ "expanded": open })),
            enabled,
            disabled_reason: None,
            z_layer,
            ellipsized,
            full_label: ellipsized.then_some(label),
        },
    );
    enabled && resp.clicked()
}

fn render_pill_button_inner(
    ui: &mut egui::Ui,
    max_w: f32,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    spec: LabelSpec<'_>,
    recent_meta: Option<(&str, &str)>,
) -> bool {
    let value = match recent_meta {
        Some((full_path, _)) => json!({ "selected": spec.selected, "path": full_path }),
        None => json!({ "selected": spec.selected }),
    };
    let (_, clicked) = super::ui_kit::toggle_button(
        ui,
        tokens,
        Some(meta),
        super::ui_kit::ButtonSpec {
            widget_id: spec.widget_id,
            role: spec.role,
            a11y_role: spec.a11y_role,
            a11y_selectable: true,
            tooltip: recent_meta.map(|(path, _)| path),
            command_id: spec.command_id,
            width: super::ui_kit::ButtonWidth::Fixed(max_w.max(28.0)),
            height: tokens.metrics.min_hit_target_pt,
            font_size: tokens.metrics.font_ui_body_pt,
            text_align: super::ui_kit::ButtonTextAlign::Left(6.0),
            selected: spec.selected,
            enabled: spec.enabled,
            accent_text_when_selected: true,
            value: Some(value),
            disabled_reason: spec.disabled_reason,
            z_layer: spec.z_layer,
            skip_offscreen: true,
            a11y_label_override: recent_meta.map(|(_, a11y)| a11y),
            ..super::ui_kit::ButtonSpec::new(spec.label)
        },
    );
    clicked
}

fn render_pill_button(ui: &mut egui::Ui, max_w: f32, tokens: &Tokens, meta: &mut FrameInspectMeta, spec: LabelSpec<'_>) -> bool {
    render_pill_button_inner(ui, max_w, tokens, meta, spec, None)
}

fn render_recent_pill_button(
    ui: &mut egui::Ui,
    max_w: f32,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    spec: LabelSpec<'_>,
    full_path: &str,
    a11y_label: &str,
) -> bool {
    render_pill_button_inner(ui, max_w, tokens, meta, spec, Some((full_path, a11y_label)))
}

fn render_action_button(ui: &mut egui::Ui, tokens: &Tokens, meta: &mut FrameInspectMeta, spec: ActionButtonSpec<'_>) -> bool {
    let role = if spec.primary { super::ui_kit::ButtonRole::Primary } else { super::ui_kit::ButtonRole::Secondary };
    let tooltip_mode =
        if spec.z_layer == ZLayer::ModalDialog { super::ui_kit::TooltipMode::ModalAlwaysOpen } else { super::ui_kit::TooltipMode::Standard };
    let (_, clicked) = super::ui_kit::button(
        ui,
        tokens,
        Some(meta),
        role,
        super::ui_kit::ButtonSpec {
            widget_id: spec.widget_id,
            command_id: spec.command_id,
            width: super::ui_kit::ButtonWidth::Fixed(spec.max_w.max(24.0)),
            height: 26.0,
            font_size: tokens.metrics.font_ui_body_pt,
            enabled: spec.enabled,
            disabled_reason: (!spec.enabled).then(|| spec.disabled_reason.unwrap_or("unavailable")),
            z_layer: spec.z_layer,
            tooltip_mode,
            skip_offscreen: true,
            ..super::ui_kit::ButtonSpec::new(spec.label)
        },
    );
    clicked
}

fn render_check_toggle(ui: &mut egui::Ui, tokens: &Tokens, meta: &mut FrameInspectMeta, spec: CheckToggleSpec<'_>) -> bool {
    super::ui_kit::choice_row(
        ui,
        tokens,
        meta,
        super::ui_kit::ChoiceRowSpec {
            widget_id: spec.widget_id,
            label: spec.label,
            checked: spec.checked,
            is_radio: false,
            enabled: spec.enabled,
            disabled_reason: (!spec.enabled).then_some(spec.disabled_reason).flatten(),
            font_size: tokens.metrics.font_ui_body_pt,
            row_height: tokens.metrics.min_hit_target_pt,
            z_layer: spec.z_layer,
            value: json!({ "checked": spec.checked }),
            tooltip_mode: if spec.z_layer == ZLayer::ModalDialog {
                super::ui_kit::TooltipMode::ModalAlwaysOpen
            } else {
                super::ui_kit::TooltipMode::Standard
            },
        },
    )
}

fn render_int_stepper(ui: &mut egui::Ui, tokens: &Tokens, meta: &mut FrameInspectMeta, spec: StepperSpec<'_, i64>) -> i64 {
    let StepperSpec { widget_id, label, value, range, enabled, z_layer } = spec;
    let mut out = value.clamp_or_lo(*range.start(), *range.end());
    let slot = Vec2::new(ui.available_width().max(40.0), 26.0);
    if !rect_visible_in_clip(ui, slot) {
        ui.allocate_space(slot);
        return out;
    }
    let (dec_id, inc_id) = (format!("{widget_id}.dec"), format!("{widget_id}.inc"));
    let off = (!enabled).then_some("Enable the option above to edit");
    let dec_reason = off.or_else(|| (out <= *range.start()).then_some("Already at minimum value"));
    let inc_reason = off.or_else(|| (out >= *range.end()).then_some("Already at maximum value"));
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        let lbl_w = (ui.available_width() - 96.0).max(40.0);
        super::ui_kit::plain_clipped_label(ui, label, lbl_w, 22.0, FontId::proportional(tokens.metrics.font_ui_body_pt), tokens.text_primary, false);
        let can_dec = enabled && out > *range.start();
        let dec_spec = ActionButtonSpec {
            max_w: 24.0,
            primary: false,
            enabled: can_dec,
            label: "-",
            widget_id: &dec_id,
            command_id: None,
            disabled_reason: dec_reason,
            z_layer,
        };
        if render_action_button(ui, tokens, meta, dec_spec) && can_dec {
            out -= 1;
        }
        render_plain_clipped_label_w(ui, &out.to_string(), 32.0, FontId::proportional(tokens.metrics.font_ui_body_pt), tokens.text_strong);
        let can_inc = enabled && out < *range.end();
        let inc_spec = ActionButtonSpec {
            max_w: 24.0,
            primary: false,
            enabled: can_inc,
            label: "+",
            widget_id: &inc_id,
            command_id: None,
            disabled_reason: inc_reason,
            z_layer,
        };
        if render_action_button(ui, tokens, meta, inc_spec) && can_inc {
            out += 1;
        }
    });
    out
}

fn render_usize_stepper(ui: &mut egui::Ui, tokens: &Tokens, meta: &mut FrameInspectMeta, spec: StepperSpec<'_, usize>) -> usize {
    let start = i64::try_from(*spec.range.start()).unwrap_or(0);
    let end = i64::try_from(*spec.range.end()).unwrap_or(i64::MAX);
    let val = i64::try_from(spec.value).unwrap_or(start);
    let out = render_int_stepper(
        ui,
        tokens,
        meta,
        StepperSpec { widget_id: spec.widget_id, label: spec.label, value: val, range: start..=end, enabled: spec.enabled, z_layer: spec.z_layer },
    );
    usize::try_from(out).unwrap_or(*spec.range.start())
}

fn render_clipped_text_label(
    ui: &mut egui::Ui,
    widget_id: &str,
    label: &str,
    font: FontId,
    color: Color32,
    z_layer: ZLayer,
    meta: &mut FrameInspectMeta,
) {
    let _ = super::ui_kit::clipped_label(
        ui,
        meta,
        super::ui_kit::ClippedLabelSpec {
            widget_id,
            role: "label",
            text: label,
            max_w: ui.available_width().max(24.0),
            fixed_width: false,
            min_h: 16.0,
            font,
            color,
            z_layer,
            tooltip: None,
            record_meta: true,
            record_value: false,
            skip_offscreen: true,
        },
    );
}
