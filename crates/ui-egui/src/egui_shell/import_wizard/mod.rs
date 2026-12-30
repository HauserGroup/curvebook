//! Five-stage `Import & Paste Special` wizard (`680x520 pt`), `ImportReshape` (96/384 Plate Map
//! & Tidy Long Pivot), and `Convert Table Archetype...` modal in `egui 0.37` (`R15.4`,
//! `gui-layout-spec.md` §8.5).

mod convert_modal;
mod plate_reshape;
mod wizard_stages;

use std::borrow::Cow;

use curvebook_math::SafeClamp;
use egui::{Align, Context, Key, Layout, Modifiers, RichText, Ui, Vec2};

use crate::UiApp;
pub use crate::dialogs_canvas::{ActiveDialog, ImportThousandsSeparator, ImportWizardSavedPreset, WizardBlockReshape, WizardColumnSplitMode};
use crate::grid_view::{ImportReshapeMode, ImportWizardStage};
use crate::i18n::tr;
use crate::import_state::{ImportState, canonical_encoding_id, encoding_display_label};

use super::form_ctx::FormCtx;
use super::inspect_bridge::ModalCaptureReport;
use super::ui_kit::{ModalFrameCtx, ModalShellSpec, TooltipMode, TooltipSpec, show_modal_shell, show_tooltip_with_mode};
use super::{FrameInspectEntryInput, FrameInspectMeta, PendingUiIntents, Tokens, UiIntent};

pub(crate) use plate_reshape::default_plate_roles;

/// Five pipeline steps of the `Import & Paste Special` wizard (`gui-layout-spec.md` §8.5).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum ImportWizardStep {
    #[default]
    Source,
    Preview,
    FilterAndUnstack,
    PlacementAndReshape,
    Metadata,
}

impl ImportWizardStep {
    /// Ordered stepper stages rendered across the wizard header bar.
    pub const ALL: [Self; 5] = [Self::Source, Self::Preview, Self::FilterAndUnstack, Self::PlacementAndReshape, Self::Metadata];

    pub(super) fn tab_id(self) -> &'static str {
        match self {
            Self::Source => "import_paste.tab.source",
            Self::Preview => "import_paste.tab.view",
            Self::FilterAndUnstack => "import_paste.tab.filter",
            Self::PlacementAndReshape => "import_paste.tab.placement",
            Self::Metadata => "import_paste.tab.notes",
        }
    }

    pub(super) fn label(self, locale: &str) -> &'static str {
        match self {
            Self::Source => tr(locale, "import.step.1"),
            Self::Preview => tr(locale, "import.step.2"),
            Self::FilterAndUnstack => tr(locale, "import.step.3"),
            Self::PlacementAndReshape => tr(locale, "import.step.4"),
            Self::Metadata => tr(locale, "import.step.5"),
        }
    }

    pub(super) fn sync_backend_stage(self) -> ImportWizardStage {
        match self {
            Self::Source | Self::Preview => ImportWizardStage::Source,
            Self::FilterAndUnstack => ImportWizardStage::Filter,
            Self::PlacementAndReshape => ImportWizardStage::Placement,
            Self::Metadata => ImportWizardStage::Provenance,
        }
    }

    fn from_backend_stage(stage: ImportWizardStage) -> Self {
        match stage {
            ImportWizardStage::Source => Self::Source,
            ImportWizardStage::Filter => Self::FilterAndUnstack,
            ImportWizardStage::Placement => Self::PlacementAndReshape,
            ImportWizardStage::Provenance => Self::Metadata,
        }
    }
}

/// Sub-tab inside the `ImportReshape` microplate dialog (`R17.7`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum PlateSubTab {
    #[default]
    Values,
    Layout,
    GridsIo,
}

/// Role selected in the interactive Plate Layout toolbar (`R17.7`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum PlateAssignRoleKind {
    #[default]
    Treatment,
    Blank,
    PositiveControl,
    Excluded,
}

/// Direction for **Fill Dilution Series** across a selected well rectangle (`R17.7`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum PlateDilutionAxis {
    #[default]
    AlongRows,
    AlongCols,
}

/// Progression formula for **Fill Dilution Series** (`R17.7`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum PlateDilutionScale {
    #[default]
    Linear,
    Multiplicative,
}

/// Prepared metadata carried from `import_wizard` into atomic commit (`AUD-10-21`).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PendingImportWizardCommit {
    pub extracted_kv_json: Vec<(String, String)>,
    pub info_note_text: Option<String>,
    /// Pre-serialized commit payload applied transiently during commit so a failed import never
    /// overwrites the user's interactive wizard settings (`CB-1822`).
    pub commit_state: Option<Box<ImportState>>,
}

/// Transient UI drafts for the 5-stage `Import & Paste Special` wizard.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ImportWizardPipelineDraft {
    pub active_step: ImportWizardStep,
    pub raw_source_draft: String,
    pub missing_tokens_draft: String,
    pub excluded_tokens_draft: String,
    pub plate_values_per_row_draft: String,
    pub plate_rows_per_dataset_draft: String,
    pub extract_info_metadata: bool,
    pub add_floating_note: bool,
    pub encoding_name: String,
    pub row_start_draft: String,
    pub row_end_draft: String,
    pub col_start_draft: String,
    pub col_end_draft: String,
    pub filter_predicate_draft: String,
    pub decimate_draft: String,
    pub block_reshape: WizardBlockReshape,
    pub xlsx_skip_rows_draft: String,
    pub split_filter_mode: WizardColumnSplitMode,
    pub split_filter_col_draft: String,
    pub row_match_equals_draft: String,
    pub row_match_drop_column: bool,
    pub saved_preset: Option<ImportWizardSavedPreset>,
    pub preset_saved_feedback: bool,
    pub initialized_for_open: bool,
    pub initialized_open_seq: Option<u64>,
    pub unstack_value_column: Option<usize>,
    pub saved_clipboard_header_rows: Option<(usize, bool)>,
    pub saved_internal_data_source: Option<curvebook_doc::SheetId>,
    pub saved_internal_result_source: Option<(Option<curvebook_doc::SheetId>, Option<String>)>,
    pub saved_nonzero_header_rows: Option<usize>,
    pub saved_unstack_group_column: Option<usize>,
    pub saved_row_wrap_drafts: Option<(String, String)>,
    pub unstack_error: Option<String>,
    pub parse_error: Option<String>,
    pub pending_commit: Option<PendingImportWizardCommit>,
}

impl ImportWizardPipelineDraft {
    pub(super) fn clear_toggle_memory(&mut self) {
        self.saved_clipboard_header_rows = None;
        self.saved_internal_data_source = None;
        self.saved_internal_result_source = None;
        self.saved_nonzero_header_rows = None;
        self.saved_unstack_group_column = None;
        self.saved_row_wrap_drafts = None;
    }
}

/// Parsed-role memo for the plate layout grid (`CB-1055`): reparses the JSON role list only when it changes.
///
/// Equality-transparent so it never affects draft comparisons.
#[derive(Debug, Clone, Default)]
pub struct PlateRolesCache {
    pub(crate) raw: Vec<serde_json::Value>,
    pub(crate) geometry: Option<curvebook_doc::PlateGeometry>,
    pub(crate) roles: Vec<curvebook_doc::PlateWellRole>,
}

impl PartialEq for PlateRolesCache {
    fn eq(&self, _other: &Self) -> bool {
        true
    }
}

impl Eq for PlateRolesCache {}

/// Transient UI drafts for the 96/384-Well Plate Map reshape editor (`plate_editor.rs`).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PlateReshapeDraft {
    pub roles_cache: PlateRolesCache,
    pub values_draft: String,
    pub subtab: PlateSubTab,
    pub sel_anchor: Option<(usize, usize)>,
    pub sel_focus: Option<(usize, usize)>,
    pub dragging: bool,
    pub assign_role: PlateAssignRoleKind,
    pub group_draft: String,
    pub const_x_draft: String,
    pub dilution_axis: PlateDilutionAxis,
    pub dilution_scale: PlateDilutionScale,
    pub dilution_start_draft: String,
    pub dilution_step_draft: String,
    pub label_grid_draft: String,
    pub x_grid_draft: String,
    pub blank_labels_draft: String,
    pub pos_ctrl_labels_draft: String,
    pub cbplate_path_draft: String,
    pub source_row_draft: String,
    pub source_xmin_draft: String,
    pub source_xmax_draft: String,
    pub source_val_col_draft: String,
    pub layout_sheet_draft: Option<String>,
    pub x_grid_sheet_draft: Option<String>,
}

/// Transient UI drafts for the `ImportReshape` header and Tidy Long Pivot editor.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TidyReshapeDraft {
    pub title_draft: String,
    pub x_title_draft: String,
    pub group_col_draft: String,
    pub value_col_draft: String,
    pub x_col_draft: String,
    pub replicate_col_draft: String,
    pub excluded_col_draft: String,
    pub tidy_csv_draft: String,
}

/// Persistent transient UI state for `render_import_or_convert_modal`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ImportWizardEguiState {
    pub wizard: ImportWizardPipelineDraft,
    pub plate: PlateReshapeDraft,
    pub tidy: TidyReshapeDraft,
    pub reshape_initialized_for_open: bool,
    pub reshape_last_frame: Option<u64>,
    pub reshape_session_seq: u64,
    pub reshape_last_app_seq: Option<u64>,
}

/// Clear transient `ImportReshape` initialization flags and advance the session sequence so
/// programmatic cancel/commit followed by a zero-idle-frame reopen re-syncs all reshape drafts.
pub(crate) fn reset_import_reshape_session(state: &mut ImportWizardEguiState) {
    state.reshape_initialized_for_open = false;
    state.reshape_last_frame = None;
    state.reshape_session_seq = state.reshape_session_seq.wrapping_add(1);
}

pub(super) struct ImportModalCtx<'a, 'm> {
    pub(super) app: &'a UiApp,
    pub(super) state: &'m mut ImportWizardEguiState,
    pub(super) wiz: Cow<'a, ImportState>,
    pub(super) wiz_dirty: bool,
    pub(super) tokens: &'a Tokens,
    pub(super) meta: &'m mut FrameInspectMeta,
    pub(super) intents: &'m mut PendingUiIntents,
}

/// Number of cache-miss preview builds recorded on `ctx` for the Import Wizard (`CB-326`).
#[cfg(any(test, feature = "test-support"))]
#[must_use]
pub fn wizard_preview_cache_builds(ctx: &Context) -> u64 {
    wizard_stages::wizard_preview_cache_builds(ctx)
}

/// Render `Import & Paste Special` (`app.grid.import.open`), `ImportReshape`, or `ConvertArchetype`.
pub fn render_import_or_convert_modal(
    ctx: &Context,
    app: &UiApp,
    state: &mut ImportWizardEguiState,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) -> ModalCaptureReport {
    let is_wizard = app.grid.import.open;
    let is_reshape = matches!(app.canvas_dialogs.active_dialog, ActiveDialog::ImportReshape);
    let is_convert = matches!(app.canvas_dialogs.active_dialog, ActiveDialog::ConvertArchetype { .. });
    if !is_wizard {
        wizard_stages::clear_wizard_preview_cache(ctx);
        state.wizard.initialized_for_open = false;
        state.wizard.initialized_open_seq = None;
        state.wizard.unstack_error = None;
        state.wizard.parse_error = None;
        state.wizard.pending_commit = None;
    }
    if !is_reshape {
        state.reshape_initialized_for_open = false;
        state.reshape_last_frame = None;
    }
    if !is_wizard && !is_reshape && !is_convert {
        return ModalCaptureReport::default();
    }
    let frame_nr = ctx.cumulative_frame_nr();
    if is_reshape {
        let app_seq = app.egui_views.import_wizard.reshape_session_seq;
        let reopened_after_gap = state.reshape_last_frame.is_some_and(|prev| frame_nr > prev.saturating_add(1));
        if !state.reshape_initialized_for_open || reopened_after_gap || state.reshape_last_app_seq != Some(app_seq) {
            sync_reshape_drafts_from_app(app, state);
            state.reshape_initialized_for_open = true;
            state.reshape_last_app_seq = Some(app_seq);
        }
        state.reshape_last_frame = Some(frame_nr);
    }
    if crate::egui_shell::ui_kit::consume_key_if_ctx(ctx, true, Modifiers::NONE, Key::Escape) {
        if is_wizard {
            intents.push(UiIntent::CloseImportWizard);
        } else {
            if is_reshape {
                state.reshape_initialized_for_open = false;
                state.reshape_last_frame = None;
            }
            intents.push(UiIntent::DialogButtonAction { action: String::from("cancel") });
        }
    }

    let needs_open_sync = !state.wizard.initialized_for_open || state.wizard.initialized_open_seq != Some(app.grid.import.open_seq);
    let (wiz, wiz_dirty) = if !is_wizard {
        (Cow::Borrowed(&app.grid.import), false)
    } else if needs_open_sync {
        let (w, d) = sync_drafts_from_app(app, state);
        // Only lock initialization on a settled (non-discarded) pass so `UpdateImportWizard`
        // (saved preset + `CB-1823` anchor) is not lost to egui's initial sizing pass.
        if !ctx.will_discard() {
            state.wizard.initialized_for_open = true;
            state.wizard.initialized_open_seq = Some(app.grid.import.open_seq);
        }
        (Cow::Owned(w), d)
    } else {
        (Cow::Borrowed(&app.grid.import), false)
    };

    let (widget_id, title) = if is_convert {
        ("dialog.convert_archetype", tr(tokens.locale, "menu.data.convert_table").trim_end_matches('…'))
    } else if is_reshape {
        let title = if app.grid.import_reshape.mode == ImportReshapeMode::TidyLongPivot {
            tr(tokens.locale, "import_reshape.tidy_long_title")
        } else {
            tr(tokens.locale, "w6.view.modal.import_reshape")
        };
        ("dialog.import_reshape", title)
    } else {
        ("dialog.import_paste_special", tr(tokens.locale, "menu.edit.paste_special"))
    };

    let vp = ctx.content_rect();
    let is_plate_reshape = is_reshape && app.grid.import_reshape.mode != ImportReshapeMode::TidyLongPivot;
    let (max_w, max_h) = if is_plate_reshape { (820.0, 620.0) } else { (680.0, 520.0) };
    let dlg_w = (vp.width() - 24.0).clamp_or_lo(320.0, max_w);
    let dlg_h = (vp.height() - 24.0).clamp_or_lo(240.0, max_h);

    let wants_kb_before = ctx.egui_wants_keyboard_input();
    let inner_w = (dlg_w - 24.0).max(280.0);
    let mut spec = ModalShellSpec::new(egui::Id::unique(("egui_shell_import_modal", widget_id)), widget_id, title);
    spec.min_size = Vec2::new(inner_w, 0.0);
    spec.max_size = Vec2::new(inner_w, dlg_h);

    let mut shared = (state, Some(wiz), wiz_dirty, intents);
    let out = show_modal_shell(
        ModalFrameCtx { ctx, tokens, meta },
        spec,
        &mut shared,
        |_, _, _| {},
        |ui, _w, _h, meta, (state, wiz_opt, wiz_dirty_ref, intents)| {
            ui.set_width(inner_w);
            let Some(wiz) = wiz_opt.take() else {
                return;
            };
            let mut modal_cx = ImportModalCtx { app, state, wiz, wiz_dirty: *wiz_dirty_ref, tokens, meta, intents };
            if is_convert {
                convert_modal::render_convert_archetype_body(ui, &mut modal_cx, dlg_h - 88.0);
            } else if is_reshape {
                plate_reshape::render_import_reshape_body(ui, &mut modal_cx, inner_w, dlg_h - 88.0);
            } else {
                wizard_stages::render_five_stage_wizard_body(ui, &mut modal_cx, inner_w, dlg_h - 88.0);
            }
            *wiz_dirty_ref = modal_cx.wiz_dirty;
            *wiz_opt = Some(modal_cx.wiz);
        },
        |ui, meta, (state, wiz_opt, wiz_dirty_ref, intents)| {
            let Some(wiz) = wiz_opt.take() else {
                return;
            };
            let mut modal_cx = ImportModalCtx { app, state, wiz, wiz_dirty: *wiz_dirty_ref, tokens, meta, intents };
            render_wizard_footer(ui, &mut modal_cx, is_wizard, is_reshape);
            if !wants_kb_before
                && !ctx.egui_wants_keyboard_input()
                && crate::egui_shell::ui_kit::consume_key_if_ctx(ctx, true, Modifiers::NONE, Key::Enter)
            {
                if is_wizard {
                    let idx = ImportWizardStep::ALL.iter().position(|s| *s == modal_cx.state.wizard.active_step).unwrap_or(0);
                    if idx + 1 < ImportWizardStep::ALL.len() {
                        modal_cx.state.wizard.active_step = ImportWizardStep::ALL[idx + 1];
                        modal_cx.wiz.to_mut().stage = modal_cx.state.wizard.active_step.sync_backend_stage();
                        modal_cx.wiz_dirty = true;
                    } else if modal_cx.state.wizard.unstack_error.is_none() && modal_cx.state.wizard.parse_error.is_none() {
                        wizard_stages::commit_wizard_import(&mut modal_cx);
                    }
                } else {
                    if is_reshape {
                        modal_cx.state.reshape_initialized_for_open = false;
                        modal_cx.state.reshape_last_frame = None;
                    }
                    modal_cx.intents.push(UiIntent::DialogButtonAction { action: String::from("ok") });
                }
            }
            *wiz_dirty_ref = modal_cx.wiz_dirty;
            if *wiz_dirty_ref && is_wizard {
                modal_cx.intents.push(UiIntent::UpdateImportWizard(Box::new(modal_cx.wiz.into_owned())));
            }
        },
    );

    if !is_wizard && super::inspect_bridge::maybe_dismiss_clean_modal_on_backdrop(ctx, app, out.backdrop_clicked, shared.3) && is_reshape {
        shared.0.reshape_initialized_for_open = false;
        shared.0.reshape_last_frame = None;
    }
    out.capture
}

/// Byte threshold above which the delimited Source stage switches to a read-only line-virtualized
/// preview instead of binding the entire text to a live `TextEdit` (`CB-1177`).
pub(super) const LARGE_SOURCE_EDIT_THRESHOLD_BYTES: usize = 64 * 1024;

fn sync_drafts_from_app(app: &UiApp, state: &mut ImportWizardEguiState) -> (ImportState, bool) {
    let mut wiz = app.grid.import.clone();
    let mut wiz_dirty = false;
    // Seed placement anchor from the active grid selection when opening fresh (`CB-1823`).
    if wiz.placement.anchor == curvebook_doc::CellCoord::new(0, 0, 0)
        && let Some(target_sid) = wiz.target_sheet_id.as_ref().or(app.document().active_sheet_id.as_ref())
        && let Some(sel_anchor) = app.grid.paste_anchor_for_sheet(target_sid)
    {
        let doc_anchor: curvebook_doc::CellCoord = sel_anchor.into();
        if doc_anchor != wiz.placement.anchor {
            wiz.placement.anchor = doc_anchor;
            wiz_dirty = true;
        }
    }
    let w = &mut state.wizard;
    w.active_step = ImportWizardStep::from_backend_stage(wiz.stage);
    w.preset_saved_feedback = false;
    w.clear_toggle_memory();
    w.unstack_error = None;
    w.parse_error = None;
    if wiz.raw_text.len() > LARGE_SOURCE_EDIT_THRESHOLD_BYTES {
        w.raw_source_draft.clear();
    } else {
        w.raw_source_draft = wiz.raw_text.clone();
    }
    w.row_start_draft = wiz.filter.row_window.map_or_else(String::new, |(a, _)| a.to_string());
    w.row_end_draft = wiz.filter.row_window.and_then(|(_, b)| (b < usize::MAX / 4).then(|| b.to_string())).unwrap_or_default();
    w.col_start_draft = wiz.filter.col_window.map_or_else(String::new, |(a, _)| a.to_string());
    w.col_end_draft = wiz.filter.col_window.and_then(|(_, b)| (b < usize::MAX / 4).then(|| b.to_string())).unwrap_or_default();
    w.decimate_draft = wiz.filter.decimate_every_k.map_or_else(String::new, |k| k.to_string());

    let active_preset = app.saved_import_wizard_preset().cloned().or_else(|| w.saved_preset.clone());
    w.saved_preset.clone_from(&active_preset);
    if let Some(preset) = active_preset {
        wiz.encoding = canonical_encoding_id(&preset.encoding_name).to_owned();
        w.encoding_name = encoding_display_label(&wiz.encoding).to_owned();
        w.missing_tokens_draft = preset.missing_tokens_draft;
        w.filter_predicate_draft = preset.filter_predicate_draft;
        w.block_reshape = preset.block_reshape;
        w.plate_values_per_row_draft = preset.plate_values_per_row_draft;
        w.plate_rows_per_dataset_draft = preset.plate_rows_per_dataset_draft;
        w.extract_info_metadata = preset.extract_info_metadata;
        w.add_floating_note = preset.add_floating_note;
        w.xlsx_skip_rows_draft = preset.xlsx_skip_rows_draft;
        w.split_filter_mode = preset.split_filter_mode;
        w.split_filter_col_draft = preset.split_filter_col_draft;
        w.row_match_equals_draft = preset.row_match_equals_draft;
        w.row_match_drop_column = preset.row_match_drop_column;
        wiz.choose_delimiter(preset.delimiter);
        wiz.choose_decimal_separator(preset.decimal_separator);
        if !wiz.choose_thousands_separator(preset.thousands_separator) {
            wiz.thousands_separator = ImportThousandsSeparator::None;
        }
        wiz.choose_header_rows(usize::from(preset.propagate_title_header));
        wiz.filter.missing_sentinels = wizard_stages::parse_missing_sentinels(&w.missing_tokens_draft);
        wiz.filter.parse_asterisk_exclusions = preset.parse_asterisk_exclusions;
        wiz.placement.mode = preset.placement_mode;
        wiz.placement.transpose = preset.transpose;
        wiz.placement.skip_contiguous_blanks = preset.skip_contiguous_blanks;
        wiz.placement.reshape = wizard_stages::wizard_block_reshape_to_import_reshape_mode(w);
        wiz.record_in_info_sheet = preset.record_in_info_sheet;
        wiz.extract_preamble_info = preset.extract_info_metadata;
        wiz.skip_rows = w.xlsx_skip_rows_draft.trim().parse::<usize>().unwrap_or(0);
        wiz.reshape.fill_merged_cells = preset.xlsx_fill_merged_cells;
        wizard_stages::sync_column_split_from_drafts(&mut wiz, w);
        wiz_dirty = true;
    } else {
        if wiz.filter.missing_sentinels.is_empty() {
            w.missing_tokens_draft = String::from("NA, NaN, .");
            wiz.filter.missing_sentinels = wizard_stages::parse_missing_sentinels(&w.missing_tokens_draft);
            wiz_dirty = true;
        } else {
            w.missing_tokens_draft = wiz.filter.missing_sentinels.join(", ");
        }
        w.excluded_tokens_draft = wiz.filter.excluded_sentinels.join(", ");
        wiz.encoding = canonical_encoding_id(&wiz.encoding).to_owned();
        w.encoding_name = encoding_display_label(&wiz.encoding).to_owned();
        w.plate_values_per_row_draft = String::from("12");
        w.plate_rows_per_dataset_draft = String::from("8");
        w.filter_predicate_draft.clear();
        w.block_reshape = WizardBlockReshape::None;
        w.extract_info_metadata = wiz.extract_preamble_info;
        w.add_floating_note = false;
        w.xlsx_skip_rows_draft = if wiz.skip_rows > 0 { wiz.skip_rows.to_string() } else { String::new() };
        if let Some(col) = wiz.split_by_column {
            w.split_filter_mode = WizardColumnSplitMode::SplitByColumn;
            w.split_filter_col_draft = col.to_string();
            w.row_match_equals_draft.clear();
            w.row_match_drop_column = true;
        } else if let Some(rm) = &wiz.filter.row_match {
            w.split_filter_mode = WizardColumnSplitMode::MatchColumnValue;
            w.split_filter_col_draft = rm.column.to_string();
            w.row_match_equals_draft = rm.equals.clone();
            w.row_match_drop_column = rm.drop_column;
        } else {
            w.split_filter_mode = WizardColumnSplitMode::None;
            w.split_filter_col_draft = String::from("0");
            w.row_match_equals_draft.clear();
            w.row_match_drop_column = true;
        }
    }

    sync_reshape_drafts_from_app(app, state);
    (wiz, wiz_dirty)
}

fn sync_reshape_drafts_from_app(app: &UiApp, state: &mut ImportWizardEguiState) {
    let ir = &app.grid.import_reshape;
    let t = &mut state.tidy;
    t.title_draft = ir.title.clone();
    t.x_title_draft = ir.x_title.clone();
    t.group_col_draft = ir.group_col.clone();
    t.value_col_draft = ir.value_col.clone();
    t.x_col_draft = ir.x_col.clone().unwrap_or_default();
    t.replicate_col_draft = ir.replicate_col.clone().unwrap_or_default();
    t.excluded_col_draft = ir.excluded_col.clone().unwrap_or_default();
    t.tidy_csv_draft = ir.tidy_csv.clone();

    let p = &mut state.plate;
    p.values_draft = ir.format_plate_values_text(&app.locale_preset);
    p.subtab = PlateSubTab::Values;
    p.sel_anchor = Some((0, 0));
    p.sel_focus = Some((0, 0));
    p.dragging = false;
    p.assign_role = PlateAssignRoleKind::Treatment;
    p.group_draft = String::from("Sample");
    p.const_x_draft = String::from("0");
    p.dilution_axis = PlateDilutionAxis::default();
    p.dilution_scale = PlateDilutionScale::default();
    p.dilution_start_draft = String::from("-6");
    p.dilution_step_draft = String::from("-1");
    p.label_grid_draft.clear();
    p.x_grid_draft.clear();
    p.blank_labels_draft = ir.plate_blank_labels.join(", ");
    p.pos_ctrl_labels_draft = ir.plate_positive_control_labels.join(", ");
    p.cbplate_path_draft = ir.plate_template_path.clone();
    p.source_row_draft = ir.plate_source_row_index.to_string();
    p.source_xmin_draft = ir.plate_source_x_min.map_or_else(String::new, |v| crate::grid_view::format_localized_draft_f64(v, &app.locale_preset));
    p.source_xmax_draft = ir.plate_source_x_max.map_or_else(String::new, |v| crate::grid_view::format_localized_draft_f64(v, &app.locale_preset));
    p.source_val_col_draft = ir.plate_source_value_column.clone();
    p.layout_sheet_draft = ir.plate_layout_sheet_id.clone();
    p.x_grid_sheet_draft = ir.plate_x_grid_sheet_id.clone();
}

fn render_wizard_footer(ui: &mut Ui, cx: &mut ImportModalCtx<'_, '_>, is_wizard: bool, is_reshape: bool) {
    let tokens = cx.tokens;
    ui.horizontal(|footer| {
        if is_reshape {
            let _ = footer.label(RichText::new("Single atomic commit").size(tokens.metrics.font_ui_small_pt).color(tokens.text_muted));
        }

        footer.with_layout(Layout::right_to_left(Align::Center), |rhs| {
            let finish_lbl = if is_wizard { tr(tokens.locale, "btn.import") } else { tr(tokens.locale, "btn.ok") };
            let can_finish = !is_wizard || (cx.state.wizard.unstack_error.is_none() && cx.state.wizard.parse_error.is_none());
            let finish_disabled_reason = (!can_finish).then(|| tr(tokens.locale, "tooltip.import.disabled.fix_parse_errors"));
            let (ok_resp, ok_clicked) = crate::egui_shell::ui_kit::primary_button(
                rhs,
                tokens,
                None,
                crate::egui_shell::ui_kit::ButtonSpec::new(finish_lbl).with_enabled(can_finish),
            );
            if let Some(r) = ok_resp.as_ref() {
                if let Some(reason) = finish_disabled_reason {
                    attach_modal_disabled_tooltip(r, tokens, finish_lbl, reason);
                }
                FormCtx::modal(rhs, cx.tokens, cx.meta).record_modal_entry(
                    r,
                    FrameInspectEntryInput {
                        disabled_reason: finish_disabled_reason,
                        ..FrameInspectEntryInput::modal("modal.ok", "button", finish_lbl, None, can_finish)
                    },
                );
            }
            if ok_clicked && can_finish {
                if is_wizard {
                    wizard_stages::commit_wizard_import(cx);
                } else {
                    if is_reshape {
                        cx.state.reshape_initialized_for_open = false;
                        cx.state.reshape_last_frame = None;
                    }
                    cx.intents.push(UiIntent::DialogButtonAction { action: String::from("ok") });
                }
            }

            if is_wizard {
                let idx = ImportWizardStep::ALL.iter().position(|s| *s == cx.state.wizard.active_step).unwrap_or(0);
                let has_next = idx + 1 < ImportWizardStep::ALL.len();
                let next_lbl = tr(tokens.locale, "import.btn.next");
                let next_disabled_reason = (!has_next).then(|| tr(tokens.locale, "tooltip.import.disabled.last_step"));
                let next_r = rhs.add_enabled(
                    has_next,
                    crate::egui_shell::ui_kit::egui_button(rhs, next_lbl, crate::egui_shell::ui_kit::ButtonRole::Secondary, false),
                );
                if let Some(reason) = next_disabled_reason {
                    attach_modal_disabled_tooltip(&next_r, tokens, next_lbl, reason);
                }
                FormCtx::modal(rhs, cx.tokens, cx.meta).record_modal_entry(
                    &next_r,
                    FrameInspectEntryInput {
                        disabled_reason: next_disabled_reason,
                        ..FrameInspectEntryInput::modal("modal.next", "button", next_lbl, None, has_next)
                    },
                );
                if next_r.clicked() && has_next {
                    cx.state.wizard.active_step = ImportWizardStep::ALL[idx + 1];
                    cx.wiz.to_mut().stage = cx.state.wizard.active_step.sync_backend_stage();
                    cx.wiz_dirty = true;
                }

                let has_back = idx > 0;
                let back_lbl = tr(tokens.locale, "import.btn.back");
                let back_disabled_reason = (!has_back).then(|| tr(tokens.locale, "tooltip.import.disabled.first_step"));
                let back_r = rhs.add_enabled(
                    has_back,
                    crate::egui_shell::ui_kit::egui_button(rhs, back_lbl, crate::egui_shell::ui_kit::ButtonRole::Secondary, false),
                );
                if let Some(reason) = back_disabled_reason {
                    attach_modal_disabled_tooltip(&back_r, tokens, back_lbl, reason);
                }
                FormCtx::modal(rhs, cx.tokens, cx.meta).record_modal_entry(
                    &back_r,
                    FrameInspectEntryInput {
                        disabled_reason: back_disabled_reason,
                        ..FrameInspectEntryInput::modal("modal.back", "button", back_lbl, None, has_back)
                    },
                );
                if back_r.clicked() && has_back {
                    cx.state.wizard.active_step = ImportWizardStep::ALL[idx - 1];
                    cx.wiz.to_mut().stage = cx.state.wizard.active_step.sync_backend_stage();
                    cx.wiz_dirty = true;
                }
            }

            let cancel_lbl = tr(tokens.locale, "btn.cancel");
            let (cancel_resp, cancel_clicked) =
                crate::egui_shell::ui_kit::secondary_button(rhs, tokens, None, crate::egui_shell::ui_kit::ButtonSpec::new(cancel_lbl));
            if let Some(r) = cancel_resp.as_ref() {
                FormCtx::modal(rhs, cx.tokens, cx.meta).record_modal(r, "modal.cancel", "button", cancel_lbl, None, true);
            }
            if cancel_clicked {
                if is_wizard {
                    cx.intents.push(UiIntent::CloseImportWizard);
                    cx.wiz_dirty = false;
                } else {
                    if is_reshape {
                        cx.state.reshape_initialized_for_open = false;
                        cx.state.reshape_last_frame = None;
                    }
                    cx.intents.push(UiIntent::DialogButtonAction { action: String::from("cancel") });
                }
            }
        });
    });
}

pub(super) fn render_paste_clipboard_button(ui: &mut Ui, meta: &mut FrameInspectMeta, intents: &mut PendingUiIntents) {
    let tokens = Tokens::get(ui.ctx());
    let (pb, clicked) = crate::egui_shell::ui_kit::secondary_button(ui, &tokens, None, crate::egui_shell::ui_kit::ButtonSpec::new("Paste Clipboard"));
    if let Some(r) = pb.as_ref() {
        FormCtx::modal(ui, &tokens, meta).record_modal(r, "import_paste.btn.paste_clipboard", "button", "Paste Clipboard", None, true);
    }
    if clicked {
        intents.push(UiIntent::PasteClipboardIntoImportReshape);
    }
}

pub(super) fn attach_modal_tooltip(resp: &egui::Response, tokens: &Tokens, label: &str, tooltip_key: &str) {
    let _ = show_tooltip_with_mode(resp, tokens, TooltipSpec::new(label).with_summary(tr(tokens.locale, tooltip_key)), TooltipMode::ModalAlwaysOpen);
}

pub(super) fn attach_modal_disabled_tooltip(resp: &egui::Response, tokens: &Tokens, label: &str, reason: &str) {
    show_tooltip_with_mode(resp, tokens, TooltipSpec::new(label).with_disabled_reason(reason), TooltipMode::ModalAlwaysOpen);
}

pub(super) use super::ui_kit::choice_pill;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn direct_import_reshape_open_syncs_and_resets_drafts() {
        let mut app = UiApp::new();
        app.grid.import.open = false;
        app.canvas_dialogs.active_dialog = ActiveDialog::ImportReshape;
        app.grid.import_reshape.mode = ImportReshapeMode::TidyLongPivot;
        app.grid.import_reshape.title = String::from("First Tidy");
        app.grid.import_reshape.group_col = String::from("Treatment");
        app.grid.import_reshape.value_col = String::from("Response");
        app.grid.import_reshape.tidy_csv = String::from("Treatment,Response\nCtrl,1.0\n");
        app.grid.import_reshape.plate_values = vec![Some(1.5), None, Some(3.0)];

        let ctx = Context::default();
        let tokens = Tokens::default();
        let viewport = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(960.0, 680.0));
        let mut state = ImportWizardEguiState::default();
        let mut meta = FrameInspectMeta { viewport_rect: viewport, ..Default::default() };
        let mut intents = PendingUiIntents::default();

        let mut out1 = ctx.run_ui(egui::RawInput { screen_rect: Some(viewport), ..Default::default() }, |ui| {
            let _ = render_import_or_convert_modal(ui.ctx(), &app, &mut state, &tokens, &mut meta, &mut intents);
        });
        out1.textures_delta.clear();
        assert!(state.reshape_initialized_for_open);
        assert_eq!(state.tidy.group_col_draft, "Treatment");
        assert_eq!(state.tidy.value_col_draft, "Response");
        assert_eq!(state.tidy.tidy_csv_draft, "Treatment,Response\nCtrl,1.0\n");
        assert_eq!(state.plate.values_draft, "1.5, NA, 3");

        // Close modal, mutate backing state, and reopen: drafts must refresh cleanly.
        app.canvas_dialogs.active_dialog = ActiveDialog::None;
        let mut out2 = ctx.run_ui(egui::RawInput { screen_rect: Some(viewport), ..Default::default() }, |ui| {
            let _ = render_import_or_convert_modal(ui.ctx(), &app, &mut state, &tokens, &mut meta, &mut intents);
        });
        out2.textures_delta.clear();
        assert!(!state.reshape_initialized_for_open);

        app.grid.import_reshape.group_col = String::from("Arm");
        app.grid.import_reshape.tidy_csv = String::from("Arm,Response\nDrug,4.2\n");
        app.canvas_dialogs.active_dialog = ActiveDialog::ImportReshape;
        let mut out3 = ctx.run_ui(egui::RawInput { screen_rect: Some(viewport), ..Default::default() }, |ui| {
            let _ = render_import_or_convert_modal(ui.ctx(), &app, &mut state, &tokens, &mut meta, &mut intents);
        });
        out3.textures_delta.clear();
        assert_eq!(state.tidy.group_col_draft, "Arm");
        assert_eq!(state.tidy.tidy_csv_draft, "Arm,Response\nDrug,4.2\n");
    }
}
