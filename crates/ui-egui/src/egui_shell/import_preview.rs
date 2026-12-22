//! Unified single-screen desktop spreadsheet import preview modal (`R10.38`) for `.xlsx`, `.csv`,
//! and `.tsv` files.
//!
//! All primary choices — selected worksheet (when applicable), source range / skip rows, delimiter
//! & decimal separator, detected headers, target table type, destination (**Add to current project**
//! by default vs **Open as new project** reusing the unsaved-changes guard), inline skipped-input
//! and import warnings, and live preview of the resulting table — live on one screen with a
//! collapsible **More options** section for row filtering, plate/block reshaping, and source linking.

use curvebook_doc::TableKind;
use curvebook_math::SafeClamp;
use egui::scroll_area::ScrollBarVisibility;
use egui::{Align, Context, CornerRadius, Key, Layout, Modifiers, RichText, Stroke, Ui};

use crate::UiApp;
use crate::dialogs_canvas::ActiveDialog;
use crate::i18n::{normalize_locale, table_kind_label, tr};
use crate::import_state::{
    ImportState, SpreadsheetFileKind, SpreadsheetImportDestination, SpreadsheetImportRequest, SpreadsheetImportTrigger, SpreadsheetPreviewSnapshot,
    SpreadsheetPreviewTable, SpreadsheetReshapeKind, SpreadsheetRowFilterMode,
};
use crate::modal_predicates::ControlEnablement;

use super::form_ctx::{CheckItem, FormCtx, RadioItem};
use super::inspect_bridge::ModalCaptureReport;
use super::ui_kit::{self, ModalButtonSpec, ScrolledModalCfg, choice_pill, modal_button, record_modal_input, record_modal_text, show_scrolled_modal};
use super::{FrameInspectMeta, PendingUiIntents, Tokens, UiIntent, widgets};

/// Persistent transient draft & cached live preview state for the unified Import Data modal (`R10.38`).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ImportPreviewEguiState {
    pub initialized_for_open: bool,
    pub synced_revision: u64,
    pub path_draft: String,
    pub skip_rows_draft: String,
    pub cell_range_draft: String,
    pub filter_col_draft: String,
    pub match_equals_draft: String,
    pub row_end_draft: String,
    pub col_start_draft: String,
    pub col_end_draft: String,
    pub decimate_draft: String,
    pub values_per_row_draft: String,
    pub link_id_draft: String,
    pub cached_snapshot_revision: u64,
    pub cached_snapshot: Option<std::sync::Arc<SpreadsheetPreviewSnapshot>>,
    pub numeric_errors: std::collections::BTreeMap<&'static str, String>,
}

impl ImportPreviewEguiState {
    fn sync_drafts_from_state(&mut self, st: &ImportState) {
        self.synced_revision = st.revision;
        self.path_draft = st.file_path.clone();
        self.skip_rows_draft = st.skip_rows.to_string();
        self.cell_range_draft = st.cell_range.clone();
        self.filter_col_draft = st.row_filter.column_index.to_string();
        self.match_equals_draft = st.row_filter.match_equals.clone();
        self.row_end_draft = st.row_filter.row_end.map_or_else(String::new, |v| v.to_string());
        self.col_start_draft = st.row_filter.col_start.map_or_else(String::new, |v| v.to_string());
        self.col_end_draft = st.row_filter.col_end.map_or_else(String::new, |v| v.to_string());
        self.decimate_draft = st.row_filter.decimate_every_k.map_or_else(String::new, |v| v.to_string());
        self.values_per_row_draft = st.reshape.values_per_row.to_string();
        self.link_id_draft = st.link_id.clone();
        self.numeric_errors.clear();
    }

    fn set_required_usize(&mut self, locale: &str, key: &'static str, label: &str, raw: &str, min_val: usize) -> Option<usize> {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            self.numeric_errors.insert(key, format!("{label}: {} {min_val}", tr(locale, "import_preview.err.enter_integer_ge")));
            return None;
        }
        match trimmed.parse::<usize>() {
            Ok(v) if v >= min_val => {
                self.numeric_errors.remove(key);
                Some(v)
            }
            _ => {
                self.numeric_errors.insert(key, format!("{label}: {} {min_val}", tr(locale, "import_preview.err.must_be_integer_ge")));
                None
            }
        }
    }

    fn set_optional_usize(&mut self, locale: &str, key: &'static str, label: &str, raw: &str, min_val: usize) -> Result<Option<usize>, ()> {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            self.numeric_errors.remove(key);
            return Ok(None);
        }
        match trimmed.parse::<usize>() {
            Ok(v) if v >= min_val => {
                self.numeric_errors.remove(key);
                Ok(Some(v))
            }
            _ => {
                self.numeric_errors.insert(key, format!("{label}: {} {min_val}", tr(locale, "import_preview.err.must_be_integer_ge")));
                Err(())
            }
        }
    }

    fn preview_for(&mut self, st: &ImportState) -> std::sync::Arc<SpreadsheetPreviewSnapshot> {
        if self.cached_snapshot_revision == st.revision
            && let Some(ref snap) = self.cached_snapshot
        {
            return std::sync::Arc::clone(snap);
        }
        let snap = std::sync::Arc::new(st.compute_preview());
        self.cached_snapshot_revision = st.revision;
        self.cached_snapshot = Some(std::sync::Arc::clone(&snap));
        snap
    }
}

struct PreviewModalShared<'a> {
    app: &'a UiApp,
    ui_state: &'a mut ImportPreviewEguiState,
    st: std::borrow::Cow<'a, ImportState>,
    dirty: bool,
    snapshot: std::sync::Arc<SpreadsheetPreviewSnapshot>,
    tokens: &'a Tokens,
    locale: &'static str,
    body_w: f32,
    intents: &'a mut PendingUiIntents,
}

/// Render the unified spreadsheet import preview modal (`ActiveDialog::ImportDataPreview`).
pub fn render_import_data_preview_modal(
    ctx: &Context,
    app: &UiApp,
    ui_state: &mut ImportPreviewEguiState,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) -> ModalCaptureReport {
    if !matches!(app.canvas_dialogs.active_dialog, ActiveDialog::ImportDataPreview) {
        ui_state.initialized_for_open = false;
        ui_state.cached_snapshot = None;
        ui_state.numeric_errors.clear();
        return ModalCaptureReport::default();
    }

    let locale = normalize_locale(&app.locale);
    let title = tr(locale, "import_preview.title");
    let st = std::borrow::Cow::Borrowed(&app.grid.import);
    if !ui_state.initialized_for_open || ui_state.synced_revision != st.revision {
        ui_state.sync_drafts_from_state(&st);
        ui_state.initialized_for_open = true;
    }
    let snapshot = ui_state.preview_for(&st);

    if crate::egui_shell::ui_kit::consume_key_if_ctx(ctx, true, Modifiers::NONE, Key::Escape) {
        intents.push(UiIntent::CloseImportDataPreview);
    }

    let vp = ctx.content_rect();
    let margin = tokens.metrics.space_xl;
    let inner_w = (vp.width() - margin * 2.0).clamp_or_lo(320.0, 860.0);
    let max_h = (vp.height() - margin * 2.0).clamp_or_lo(280.0, 780.0);
    let body_w = (inner_w - tokens.metrics.space_xl).max(260.0);
    let body_max_h = (max_h - 116.0).max(120.0);

    let wants_kb_before = ctx.egui_wants_keyboard_input();
    let mut shared = PreviewModalShared { app, ui_state, st, dirty: false, snapshot, tokens, locale, body_w, intents };

    let capture = show_scrolled_modal(
        ctx,
        meta,
        ScrolledModalCfg {
            tokens,
            modal_id: egui::Id::unique("egui_shell_import_data_preview_modal"),
            scroll_id: "import_preview.scroll",
            widget_id: "dialog.import_data_preview",
            title,
            inner_w,
            max_h,
            body_w,
            body_max_h,
            footer_separator: true,
        },
        &mut shared,
        |ui, meta, sh| render_source_bar(ui, meta, sh),
        |ui, meta, sh| render_preview_body(ui, meta, sh),
        |ui, meta, sh| render_preview_footer(ui, meta, sh),
    );

    let has_loaded_source = if shared.dirty {
        let mut next_st = shared.st.into_owned();
        next_st.touch();
        shared.ui_state.cached_snapshot = None;
        shared.ui_state.synced_revision = next_st.revision;
        let has_src = next_st.has_loaded_source();
        shared.intents.push(UiIntent::UpdateImportDataPreview(Box::new(next_st)));
        has_src
    } else {
        shared.st.has_loaded_source()
    };

    let can_commit =
        has_loaded_source && shared.snapshot.error.is_none() && shared.snapshot.table.is_some() && shared.ui_state.numeric_errors.is_empty();
    if can_commit
        && !wants_kb_before
        && !ctx.egui_wants_keyboard_input()
        && crate::egui_shell::ui_kit::consume_key_if_ctx(ctx, true, Modifiers::NONE, Key::Enter)
    {
        shared.intents.push(UiIntent::CommitImportDataPreview);
    }

    capture
}

fn render_source_bar(ui: &mut Ui, meta: &mut FrameInspectMeta, sh: &mut PreviewModalShared<'_>) {
    let tokens = sh.tokens;
    let locale = sh.locale;
    let external_allowed = !matches!(sh.app.session().path_policy(), curvebook_engine::ExternalPathPolicy::RejectExternal);

    ui.horizontal_wrapped(|row| {
        row.set_max_width(sh.body_w);
        if sh.st.has_loaded_source() {
            let badge = sh.st.file_kind.badge();
            let badge_resp = row.label(RichText::new(format!("[{badge}]")).strong().color(tokens.text_strong));
            record_modal_text(row, &badge_resp, meta, "import_preview.format_badge", badge);

            let display_name = if !sh.st.file_name.trim().is_empty() { sh.st.file_name.as_str() } else { sh.st.file_path.as_str() };
            let name_resp = row.label(RichText::new(display_name).strong().color(tokens.text_primary));
            record_modal_text(row, &name_resp, meta, "import_preview.source_name", display_name);

            let choose_lbl = tr(locale, "import_preview.btn.choose_file");
            if modal_button(
                row,
                meta,
                ModalButtonSpec {
                    widget_id: "import_preview.btn.choose_file",
                    label: choose_lbl,
                    command_id: None,
                    selected: false,
                    primary: false,
                    enabled: external_allowed,
                    disabled_reason: (!external_allowed).then_some(tr(locale, "import_preview.err.external_paths_disabled")),
                    ranked: false,
                },
                tokens,
            )
            .clicked()
            {
                sh.intents.push(UiIntent::RequestSpreadsheetImport(SpreadsheetImportRequest::choose_file(SpreadsheetImportTrigger::MenuOrCommand)));
            }
        } else {
            let path_w = (sh.body_w - 180.0).max(160.0);
            let pr = crate::egui_shell::ui_kit::input_border_scope(row, tokens, |ui| {
                ui.add_enabled(
                    external_allowed,
                    crate::egui_shell::ui_kit::singleline_text_edit(&mut sh.ui_state.path_draft)
                        .hint_text("/path/to/data.xlsx, .csv, or .tsv")
                        .desired_width(path_w),
                )
            });
            record_modal_input(
                row,
                &pr,
                meta,
                "import_preview.input.path",
                tr(locale, "import_preview.file_path"),
                &sh.ui_state.path_draft,
                external_allowed,
            );
            let load_lbl = tr(locale, "import_preview.btn.load");
            let can_load = external_allowed && !sh.ui_state.path_draft.trim().is_empty();
            if modal_button(
                row,
                meta,
                ModalButtonSpec {
                    widget_id: "import_preview.btn.load_path",
                    label: load_lbl,
                    command_id: None,
                    selected: false,
                    primary: false,
                    enabled: can_load,
                    disabled_reason: (!can_load).then_some(tr(locale, "import_preview.err.enter_path_first")),
                    ranked: false,
                },
                tokens,
            )
            .clicked()
            {
                sh.intents.push(UiIntent::LoadImportDataPreviewPath { path: sh.ui_state.path_draft.trim().to_owned() });
            }
        }
    });
    ui.add_space(tokens.metrics.space_xs);
    widgets::divider(ui);
    ui.add_space(tokens.metrics.space_xs);
}

fn render_preview_body(ui: &mut Ui, meta: &mut FrameInspectMeta, sh: &mut PreviewModalShared<'_>) {
    let tokens = sh.tokens;
    let locale = sh.locale;

    if !sh.st.has_loaded_source() {
        if let Some(ref err) = sh.snapshot.error {
            render_callout_box(ui, meta, tokens, sh.body_w, "import_preview.error_banner", true, err);
            ui.add_space(tokens.metrics.space_sm);
        }
        let hint = tr(locale, "import_preview.empty_hint");
        ui.add(egui::Label::new(RichText::new(hint).color(tokens.text_muted)).wrap());
        return;
    }

    // 1. Destination selector (Add to current project default when project has content).
    if sh.st.project_has_content || sh.app.document().total_sheet_count() > 0 || sh.app.session().is_dirty() {
        render_destination_section(ui, meta, sh);
        ui.add_space(tokens.metrics.space_xs);
    }

    // 2. Worksheet selector (XLSX workbooks).
    if sh.st.file_kind == SpreadsheetFileKind::Xlsx && !sh.st.xlsx_sheets.is_empty() {
        render_worksheet_section(ui, meta, sh);
        ui.add_space(tokens.metrics.space_xs);
    }

    // 3. Source range / skip rows & delimited parsing row.
    render_source_options_row(ui, meta, sh);
    ui.add_space(tokens.metrics.space_xs);

    // 4. Detected headers row.
    render_headers_section(ui, meta, sh);
    ui.add_space(tokens.metrics.space_xs);

    // 5. Target table type row.
    render_table_type_section(ui, meta, sh);
    ui.add_space(tokens.metrics.space_xs);

    // 6. Inline error / skipped input / import warnings right above the preview table.
    render_inline_diagnostics(ui, meta, sh);

    // 7. Live resulting table preview.
    render_live_table_preview(ui, meta, sh);
    ui.add_space(tokens.metrics.space_xs);

    // 8. Collapsible "More options" (row filtering, reshaping, source linking — R10.33 plug-in seam).
    render_more_options_section(ui, meta, sh);
}

fn render_destination_section(ui: &mut Ui, meta: &mut FrameInspectMeta, sh: &mut PreviewModalShared<'_>) {
    let tokens = sh.tokens;
    let locale = sh.locale;
    ui.horizontal_wrapped(|row| {
        row.set_max_width(sh.body_w);
        row.label(RichText::new(tr(locale, "import_preview.destination")).strong().color(tokens.text_primary));
        let dests = [
            (SpreadsheetImportDestination::AddToCurrentProject, "import_preview.dest.add", tr(locale, "import_preview.dest.add")),
            (SpreadsheetImportDestination::OpenAsNewProject, "import_preview.dest.new", tr(locale, "import_preview.dest.new")),
        ];
        if let Some(dest) = render_inline_radios(row, tokens, meta, sh.st.destination, &dests) {
            sh.st.to_mut().destination = dest;
            sh.dirty = true;
        }
    });
    if sh.st.destination == SpreadsheetImportDestination::OpenAsNewProject && sh.app.session().is_dirty() {
        ui.add_space(tokens.metrics.space_xs);
        let notice = tr(locale, "import_preview.unsaved_notice");
        render_callout_box(ui, meta, tokens, sh.body_w, "import_preview.unsaved_notice", false, notice);
    }
}

fn render_worksheet_section(ui: &mut Ui, meta: &mut FrameInspectMeta, sh: &mut PreviewModalShared<'_>) {
    let tokens = sh.tokens;
    let locale = sh.locale;
    let has_hidden = sh.st.xlsx_sheets.iter().any(|s| s.hidden);
    let sheet_count = sh.st.xlsx_sheets.len();
    let any_visible = sh.st.xlsx_sheets.iter().any(|s| !s.hidden);
    let eligible_count = sh.st.xlsx_sheets.iter().filter(|s| sh.st.include_hidden_sheets || !any_visible || !s.hidden).count();
    let all_selected = sh.st.all_eligible_xlsx_sheets_selected();

    ui.label(RichText::new(tr(locale, "import_preview.worksheet")).strong().color(tokens.text_primary));
    let sheets_snapshot = sh.st.xlsx_sheets.clone();
    let multi_mode = sh.st.multi_select_sheets;
    let fmt_sheet = |name: &str, hidden: bool| {
        if hidden { format!("{name} ({})", tr(locale, "import_preview.sheet_hidden")) } else { name.to_owned() }
    };
    if multi_mode {
        if sheet_count > 1 {
            let all_lbl = format!("{} ({})", tr(locale, "import_preview.sheets.all"), eligible_count);
            if FormCtx::modal(ui, tokens, meta).modal_checkbox("import_preview.sheet.all", &all_lbl, all_selected, &ControlEnablement::enabled()) {
                sh.st.to_mut().select_all_eligible_worksheets();
                sh.dirty = true;
            }
        }
        let check_items: Vec<CheckItem<'_, usize>> = sheets_snapshot
            .iter()
            .enumerate()
            .map(|(i, s)| CheckItem::new(format!("import_preview.sheet.{i}"), fmt_sheet(&s.name, s.hidden), s.selected, i))
            .collect();
        FormCtx::modal(ui, tokens, meta).check_list(check_items, |idx| {
            sh.st.to_mut().toggle_worksheet_selected(idx);
            sh.dirty = true;
        });
    } else {
        let mut radio_items: Vec<RadioItem<'_, Option<usize>>> = Vec::new();
        if sheet_count > 1 {
            radio_items.push(RadioItem::new(
                "import_preview.sheet.all",
                format!("{} ({})", tr(locale, "import_preview.sheets.all"), eligible_count),
                None,
            ));
        }
        for (i, s) in sheets_snapshot.iter().enumerate() {
            radio_items.push(RadioItem::new(format!("import_preview.sheet.{i}"), fmt_sheet(&s.name, s.hidden), Some(i)));
        }
        if let Some(choice) = FormCtx::modal(ui, tokens, meta).radio_grid(radio_items, |opt| match opt {
            None => all_selected,
            Some(idx) => sheets_snapshot.get(*idx).is_some_and(|s| s.selected && (!all_selected || sheet_count == 1)),
        }) {
            match choice {
                None => sh.st.to_mut().select_all_eligible_worksheets(),
                Some(idx) => sh.st.to_mut().select_single_worksheet(idx),
            }
            sh.dirty = true;
        }
    }
    if sheet_count > 1
        && FormCtx::modal(ui, tokens, meta).modal_checkbox(
            "import_preview.sheets.multi_toggle",
            tr(locale, "import_preview.header_multiple"),
            multi_mode,
            &ControlEnablement::enabled(),
        )
    {
        sh.st.to_mut().multi_select_sheets = !multi_mode;
        sh.dirty = true;
    }

    if has_hidden {
        let lbl = tr(locale, "import_preview.opt.include_hidden");
        if FormCtx::modal(ui, tokens, meta).modal_checkbox(
            "import_preview.opt.include_hidden",
            lbl,
            sh.st.include_hidden_sheets,
            &ControlEnablement::enabled(),
        ) {
            let next_hidden = !sh.st.include_hidden_sheets;
            sh.st.to_mut().include_hidden_sheets = next_hidden;
            if all_selected {
                sh.st.to_mut().select_all_eligible_worksheets();
            }
            sh.dirty = true;
        }
    }
}

fn render_inline_radios<T: Copy + PartialEq>(
    row: &mut Ui,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    current: T,
    opts: &[(T, &str, &str)],
) -> Option<T> {
    let mut picked = None;
    for &(val, wid, lbl) in opts {
        let active = current == val;
        let resp = choice_pill(row, tokens, lbl, active, true);
        let ak = lbl.to_owned();
        resp.widget_info(move || egui::WidgetInfo::selected(egui::Role::RadioButton, true, active, ak.clone()));
        FormCtx::modal(row, tokens, meta).record_modal(&resp, wid, "radio", lbl, Some(active.to_string()), true);
        if resp.clicked() && !active {
            picked = Some(val);
        }
    }
    picked
}

fn render_source_options_row(ui: &mut Ui, meta: &mut FrameInspectMeta, sh: &mut PreviewModalShared<'_>) {
    let tokens = sh.tokens;
    let locale = sh.locale;

    ui.horizontal_wrapped(|row| {
        row.set_max_width(sh.body_w);
        let skip_lbl = tr(locale, "import_preview.skip_rows");
        row.label(RichText::new(skip_lbl).strong().color(tokens.text_primary));
        let skip_resp = crate::egui_shell::ui_kit::input_border_scope(row, tokens, |ui| {
            ui.add(crate::egui_shell::ui_kit::singleline_text_edit(&mut sh.ui_state.skip_rows_draft).hint_text("0").desired_width(56.0))
        });
        record_modal_input(row, &skip_resp, meta, "import_preview.input.skip_rows", skip_lbl, &sh.ui_state.skip_rows_draft, true);
        if skip_resp.changed()
            && let Some(parsed) = sh.ui_state.set_required_usize(locale, "skip_rows", skip_lbl, &sh.ui_state.skip_rows_draft.clone(), 0)
            && parsed != sh.st.skip_rows
        {
            sh.st.to_mut().skip_rows = parsed;
            sh.dirty = true;
        }

        if sh.st.file_kind == SpreadsheetFileKind::Xlsx {
            let range_lbl = tr(locale, "import_preview.cell_range");
            let range_enabled = sh.st.selected_xlsx_sheet_names().len() <= 1;
            row.label(RichText::new(range_lbl).strong().color(tokens.text_primary));
            let range_reason = (!range_enabled).then_some("Select a single worksheet to specify a cell range");
            let range_resp = crate::egui_shell::ui_kit::input_border_scope(row, tokens, |ui| {
                ui.add_enabled(
                    range_enabled,
                    crate::egui_shell::ui_kit::singleline_text_edit(&mut sh.ui_state.cell_range_draft).hint_text("A1:D10").desired_width(110.0),
                )
            });
            let ak_range = range_lbl.to_owned();
            range_resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::TextInput, range_enabled, ak_range.clone()));
            if let Some(reason) = range_reason {
                let _ = ui_kit::show_tooltip_with_mode(
                    &range_resp,
                    tokens,
                    ui_kit::TooltipSpec::new(range_lbl).with_disabled_reason(reason),
                    ui_kit::TooltipMode::ModalAlwaysOpen,
                );
            }
            let entry = crate::egui_shell::FrameInspectEntryInput::modal(
                "import_preview.input.cell_range",
                "textbox",
                range_lbl,
                Some(sh.ui_state.cell_range_draft.clone()),
                range_enabled,
            );
            FormCtx::modal(row, tokens, meta)
                .record_modal_entry(&range_resp, crate::egui_shell::FrameInspectEntryInput { disabled_reason: range_reason, ..entry });
            if range_resp.changed() {
                sh.st.to_mut().cell_range = sh.ui_state.cell_range_draft.clone();
                sh.dirty = true;
            }
        } else {
            row.label(RichText::new(tr(locale, "import_preview.delimiter")).strong().color(tokens.text_primary));
            let delims = [
                (',', "import_preview.delim.comma", tr(locale, "import_preview.delim.comma")),
                ('\t', "import_preview.delim.tab", tr(locale, "import_preview.delim.tab")),
                (';', "import_preview.delim.semicolon", tr(locale, "import_preview.delim.semicolon")),
            ];
            if let Some(ch) = render_inline_radios(row, tokens, meta, sh.st.delimiter, &delims) {
                sh.st.to_mut().delimiter = ch;
                sh.dirty = true;
            }
            row.label(RichText::new(tr(locale, "import_preview.decimal")).strong().color(tokens.text_primary));
            let decs = [
                ('.', "import_preview.dec.dot", tr(locale, "import_preview.dec.dot")),
                (',', "import_preview.dec.comma", tr(locale, "import_preview.dec.comma")),
            ];
            if let Some(ch) = render_inline_radios(row, tokens, meta, sh.st.decimal_separator, &decs) {
                sh.st.to_mut().decimal_separator = ch;
                sh.dirty = true;
            }
        }
    });
}

fn render_headers_section(ui: &mut Ui, meta: &mut FrameInspectMeta, sh: &mut PreviewModalShared<'_>) {
    let tokens = sh.tokens;
    let locale = sh.locale;

    ui.horizontal_wrapped(|row| {
        row.set_max_width(sh.body_w);
        row.label(RichText::new(tr(locale, "import_preview.headers")).strong().color(tokens.text_primary));
        let hdrs = [
            (0usize, "import_preview.header_rows.0", tr(locale, "import_preview.header_none")),
            (1usize, "import_preview.header_rows.1", tr(locale, "import_preview.header_1_row")),
            (2usize, "import_preview.header_rows.2", tr(locale, "import_preview.header_2_rows")),
            (3usize, "import_preview.header_rows.3", tr(locale, "import_preview.header_3_rows")),
        ];
        if let Some(n) = render_inline_radios(row, tokens, meta, sh.st.header_rows, &hdrs) {
            sh.st.to_mut().header_rows = n;
            sh.dirty = true;
        }
        let rt_lbl = tr(locale, "import_preview.opt.row_titles");
        if FormCtx::modal(row, tokens, meta).modal_checkbox(
            "import_preview.opt.row_titles",
            rt_lbl,
            sh.st.has_row_titles,
            &ControlEnablement::enabled(),
        ) {
            sh.st.to_mut().has_row_titles = !sh.st.has_row_titles;
            sh.dirty = true;
        }
    });

    if let Some(ref table) = sh.snapshot.table
        && !table.headers.is_empty()
    {
        let joined = table.headers.iter().take(8).cloned().collect::<Vec<_>>().join(" | ");
        let suffix = if table.headers.len() > 8 {
            format!(" (+{} {})", table.headers.len() - 8, tr(locale, "import_preview.more_label"))
        } else {
            String::new()
        };
        let summary = format!("{} {joined}{suffix}", tr(locale, "import_preview.detected_headers"));
        let resp = ui.add(egui::Label::new(RichText::new(&summary).small().color(tokens.text_muted)).wrap());
        record_modal_text(ui, &resp, meta, "import_preview.detected_headers", &summary);
    }
}

fn render_table_type_section(ui: &mut Ui, meta: &mut FrameInspectMeta, sh: &mut PreviewModalShared<'_>) {
    const KIND_SPECS: [(TableKind, &str); 8] = [
        (TableKind::Xy, "import_preview.kind.xy"),
        (TableKind::Column, "import_preview.kind.column"),
        (TableKind::Grouped, "import_preview.kind.grouped"),
        (TableKind::MultipleVariables, "import_preview.kind.multiple_variables"),
        (TableKind::Contingency, "import_preview.kind.contingency"),
        (TableKind::Survival, "import_preview.kind.survival"),
        (TableKind::PartsOfWhole, "import_preview.kind.parts_of_whole"),
        (TableKind::Nested, "import_preview.kind.nested"),
    ];
    let (tokens, locale) = (sh.tokens, sh.locale);
    let auto_active = sh.st.target_kind.is_none();
    let auto_lbl = match sh.snapshot.table.as_ref().and_then(|t| t.resolved_kind) {
        Some(k) if auto_active => format!("{} ({})", tr(locale, "import_preview.table_type.auto"), table_kind_label(locale, k)),
        _ => tr(locale, "import_preview.table_type.auto").to_owned(),
    };
    let mut entries: Vec<(&str, String, Option<TableKind>)> = Vec::with_capacity(9);
    entries.push(("import_preview.kind.auto", auto_lbl, None));
    for (k, wid) in KIND_SPECS {
        entries.push((wid, table_kind_label(locale, k).to_owned(), Some(k)));
    }
    let mut picked = None;
    let en = ControlEnablement::enabled();
    if sh.body_w >= 540.0 {
        ui.horizontal_top(|row| {
            row.label(RichText::new(tr(locale, "import_preview.table_type")).strong().color(tokens.text_primary));
            let grid_w = (row.available_width() - tokens.metrics.space_md).max(300.0);
            let col_w = ((grid_w - tokens.metrics.space_md * 2.0) / 3.0).max(96.0);
            egui::Grid::new("import_preview.kind.grid")
                .num_columns(3)
                .spacing([tokens.metrics.space_md, tokens.metrics.space_xxs])
                .min_col_width(col_w)
                .show(row, |g| {
                    for (i, (wid, lbl, kind)) in entries.iter().enumerate() {
                        if FormCtx::modal(g, tokens, meta).modal_radio(wid, lbl, *kind == sh.st.target_kind, &en) {
                            picked = Some(*kind);
                        }
                        if i % 3 == 2 {
                            g.end_row();
                        }
                    }
                });
        });
    } else {
        ui.label(RichText::new(tr(locale, "import_preview.table_type")).strong().color(tokens.text_primary));
        let items = entries.into_iter().map(|(wid, lbl, kind)| RadioItem::new(wid, lbl, kind));
        picked = FormCtx::modal(ui, tokens, meta).radio_grid(items, |k| *k == sh.st.target_kind);
    }
    if let Some(next_kind) = picked
        && next_kind != sh.st.target_kind
    {
        sh.st.to_mut().target_kind = next_kind;
        sh.dirty = true;
    }
}

fn render_inline_diagnostics(ui: &mut Ui, meta: &mut FrameInspectMeta, sh: &PreviewModalShared<'_>) {
    let tokens = sh.tokens;
    let locale = sh.locale;

    if let Some(ref err) = sh.snapshot.error {
        render_callout_box(ui, meta, tokens, sh.body_w, "import_preview.error_banner", true, err);
        ui.add_space(tokens.metrics.space_sm);
        return;
    }

    if !sh.ui_state.numeric_errors.is_empty() {
        let err_msg = sh.ui_state.numeric_errors.values().cloned().collect::<Vec<_>>().join(" · ");
        render_callout_box(ui, meta, tokens, sh.body_w, "import_preview.validation_error_banner", true, &err_msg);
        ui.add_space(tokens.metrics.space_sm);
    }

    if sh.snapshot.skipped_notices.is_empty() && sh.snapshot.warnings.is_empty() {
        return;
    }

    let heading = tr(locale, "import_preview.warnings_heading");
    let border_col = if sh.snapshot.warnings.is_empty() { tokens.border } else { tokens.warning };
    egui::Frame::NONE
        .fill(tokens.panel_bg)
        .stroke(Stroke::new(tokens.metrics.stroke_thin_pt, border_col))
        .corner_radius(CornerRadius::same(tokens.metrics.radius_sm))
        .inner_margin(egui::Margin::same(tokens.metrics.space_sm as i8))
        .show(ui, |box_ui| {
            let box_w = (sh.body_w - tokens.metrics.space_md).max(200.0);
            box_ui.set_min_width(box_w);
            box_ui.set_max_width(box_w);
            let title_col = if sh.snapshot.warnings.is_empty() { tokens.text_primary } else { tokens.warning };
            let head_resp = box_ui.label(RichText::new(heading).small().strong().color(title_col));
            record_modal_text(box_ui, &head_resp, meta, "import_preview.warnings_banner", heading);
            for (idx, note) in sh.snapshot.skipped_notices.iter().enumerate() {
                let wid = format!("import_preview.skipped.{idx}");
                let r = box_ui.add(egui::Label::new(RichText::new(note).small().color(tokens.text_muted)).wrap());
                record_modal_text(box_ui, &r, meta, &wid, note);
            }
            for (idx, warn) in sh.snapshot.warnings.iter().take(6).enumerate() {
                let wid = format!("import_preview.warning.{idx}");
                let r = box_ui.add(egui::Label::new(RichText::new(warn).small().color(tokens.text_primary)).wrap());
                record_modal_text(box_ui, &r, meta, &wid, warn);
            }
            if sh.snapshot.warnings.len() > 6 {
                let extra = format!("+{} {}", sh.snapshot.warnings.len() - 6, tr(locale, "import_preview.additional_warnings"));
                box_ui.label(RichText::new(extra).small().color(tokens.text_muted));
            }
        });
    ui.add_space(tokens.metrics.space_sm);
}

fn render_live_table_preview(ui: &mut Ui, meta: &mut FrameInspectMeta, sh: &PreviewModalShared<'_>) {
    let tokens = sh.tokens;
    let locale = sh.locale;

    let Some(ref table) = sh.snapshot.table else {
        return;
    };

    let summary_text = format_table_summary(table, locale);
    ui.horizontal_wrapped(|row| {
        row.set_max_width(sh.body_w);
        row.label(RichText::new(tr(locale, "import_preview.preview_heading")).strong().color(tokens.text_primary));
        let sum_resp = row.label(RichText::new(&summary_text).small().color(tokens.text_muted));
        record_modal_text(row, &sum_resp, meta, "import_preview.table_summary", &summary_text);
    });
    ui.add_space(tokens.metrics.space_xs);

    let preview_max_h = if sh.st.more_options_expanded { 60.0_f32 } else { 168.0_f32 };
    egui::Frame::NONE
        .fill(tokens.surface_bg)
        .stroke(Stroke::new(tokens.metrics.stroke_thin_pt, tokens.border))
        .corner_radius(CornerRadius::same(tokens.metrics.radius_sm))
        .inner_margin(egui::Margin::same(tokens.metrics.space_xs as i8))
        .show(ui, |frame_ui| {
            frame_ui.set_max_width((sh.body_w - tokens.metrics.space_sm).max(200.0));
            egui::ScrollArea::both()
                .id_salt("import_preview.table_scroll")
                .max_height(preview_max_h)
                .auto_shrink([false, true])
                .scroll_bar_visibility(ScrollBarVisibility::VisibleWhenNeeded)
                .show(frame_ui, |grid_ui| {
                    egui::Grid::new("import_preview.live_grid")
                        .striped(true)
                        .min_col_width(68.0)
                        .spacing([tokens.metrics.space_md, tokens.metrics.space_xs])
                        .show(grid_ui, |g| {
                            // Header row
                            g.label(RichText::new("#").small().strong().color(tokens.text_muted));
                            for (c_idx, hdr) in table.headers.iter().enumerate() {
                                let text = if hdr.trim().is_empty() {
                                    format!("{} {}", tr(locale, "import_preview.col_fallback"), c_idx + 1)
                                } else {
                                    hdr.clone()
                                };
                                let resp = g.label(RichText::new(&text).small().strong().color(tokens.text_strong));
                                if c_idx < 12 {
                                    let wid = format!("import_preview.header.{c_idx}");
                                    record_modal_text(g, &resp, meta, &wid, &text);
                                }
                            }
                            g.end_row();

                            // Data rows
                            for (r_idx, row_vals) in table.rows.iter().enumerate() {
                                g.label(RichText::new(format!("{}", r_idx + 1)).small().color(tokens.text_muted));
                                for (c_idx, val) in row_vals.iter().enumerate() {
                                    let resp = g.label(RichText::new(val).small().color(tokens.text_primary));
                                    if r_idx < 8 && c_idx < 8 {
                                        let wid = format!("import_preview.cell.{r_idx}.{c_idx}");
                                        record_modal_text(g, &resp, meta, &wid, val);
                                    }
                                }
                                g.end_row();
                            }
                        });
                });
        });

    if table.truncated_rows || table.truncated_cols {
        let trunc_msg = format!(
            "{} {}/{} · {}/{}",
            tr(locale, "import_preview.showing_rows_cols"),
            table.rows.len(),
            table.total_rows,
            table.headers.len(),
            table.total_cols
        );
        ui.label(RichText::new(trunc_msg).small().color(tokens.text_muted));
    }
}

fn render_more_options_section(ui: &mut Ui, meta: &mut FrameInspectMeta, sh: &mut PreviewModalShared<'_>) {
    let tokens = sh.tokens;
    let locale = sh.locale;
    let expanded = sh.st.more_options_expanded;
    let toggle_lbl = tr(locale, "import_preview.more_options");
    let btn_label = if expanded { format!("v {toggle_lbl}") } else { format!("> {toggle_lbl}") };

    let toggle_resp = modal_button(
        ui,
        meta,
        ModalButtonSpec {
            widget_id: "import_preview.more_options.toggle",
            label: &btn_label,
            command_id: None,
            selected: expanded,
            primary: false,
            enabled: true,
            disabled_reason: None,
            ranked: false,
        },
        tokens,
    );
    let mut just_expanded = false;
    if toggle_resp.clicked() {
        let next_expanded = !sh.st.more_options_expanded;
        sh.st.to_mut().more_options_expanded = next_expanded;
        just_expanded = next_expanded;
        sh.dirty = true;
    }

    if !sh.st.more_options_expanded {
        return;
    }

    ui.add_space(tokens.metrics.space_xs);
    let prev_filter_mode = sh.st.row_filter.mode;
    let panel_resp = egui::Frame::NONE
        .fill(tokens.panel_bg)
        .stroke(Stroke::new(tokens.metrics.stroke_thin_pt, tokens.border))
        .corner_radius(CornerRadius::same(tokens.metrics.radius_sm))
        .inner_margin(egui::Margin::same(tokens.metrics.space_sm as i8))
        .show(ui, |panel| {
            panel.set_max_width((sh.body_w - tokens.metrics.space_md).max(200.0));
            render_more_row_filtering(panel, meta, sh);
            panel.add_space(tokens.metrics.space_xs);
            widgets::divider(panel);
            panel.add_space(tokens.metrics.space_xs);
            render_more_reshaping(panel, meta, sh);
            panel.add_space(tokens.metrics.space_xs);
            widgets::divider(panel);
            panel.add_space(tokens.metrics.space_xs);
            render_more_source_linking(panel, meta, sh);
        });
    if just_expanded || sh.st.row_filter.mode != prev_filter_mode {
        ui.scroll_to_rect(panel_resp.response.rect, Some(Align::BOTTOM));
    }
}

fn render_more_row_filtering(ui: &mut Ui, meta: &mut FrameInspectMeta, sh: &mut PreviewModalShared<'_>) {
    let tokens = sh.tokens;
    let locale = sh.locale;
    ui.label(RichText::new(tr(locale, "import_preview.section.row_filtering")).strong().color(tokens.text_strong));
    ui.add_space(tokens.metrics.space_xs);

    ui.horizontal_wrapped(|row| {
        let modes = [
            (SpreadsheetRowFilterMode::None, "import_preview.filter.none", tr(locale, "import_preview.filter.none")),
            (SpreadsheetRowFilterMode::SplitByColumn, "import_preview.filter.split", tr(locale, "import_preview.filter.split")),
            (SpreadsheetRowFilterMode::MatchColumnValue, "import_preview.filter.match", tr(locale, "import_preview.filter.match")),
        ];
        if let Some(mode) = render_inline_radios(row, tokens, meta, sh.st.row_filter.mode, &modes) {
            sh.st.to_mut().row_filter.mode = mode;
            sh.dirty = true;
        }
    });

    if sh.st.row_filter.mode == SpreadsheetRowFilterMode::None {
        sh.ui_state.numeric_errors.remove("filter_col");
    } else {
        ui.add_space(tokens.metrics.space_xs);
        ui.horizontal_wrapped(|row| {
            let filter_col_lbl = tr(locale, "import_preview.filter.col_index");
            row.label(format!("{filter_col_lbl}:"));
            let col_r = crate::egui_shell::ui_kit::input_border_scope(row, tokens, |ui| {
                ui.add(crate::egui_shell::ui_kit::singleline_text_edit(&mut sh.ui_state.filter_col_draft).hint_text("0").desired_width(52.0))
            });
            record_modal_input(row, &col_r, meta, "import_preview.input.filter_col", filter_col_lbl, &sh.ui_state.filter_col_draft, true);
            if col_r.changed()
                && let Some(idx) = sh.ui_state.set_required_usize(locale, "filter_col", filter_col_lbl, &sh.ui_state.filter_col_draft.clone(), 0)
                && idx != sh.st.row_filter.column_index
            {
                sh.st.to_mut().row_filter.column_index = idx;
                sh.dirty = true;
            }

            if sh.st.row_filter.mode == SpreadsheetRowFilterMode::MatchColumnValue {
                let eq_lbl = tr(locale, "import_preview.equals");
                row.label(eq_lbl);
                let eq_r = crate::egui_shell::ui_kit::input_border_scope(row, tokens, |ui| {
                    ui.add(crate::egui_shell::ui_kit::singleline_text_edit(&mut sh.ui_state.match_equals_draft).hint_text("...").desired_width(110.0))
                });
                record_modal_input(row, &eq_r, meta, "import_preview.input.match_equals", eq_lbl, &sh.ui_state.match_equals_draft, true);
                if eq_r.changed() {
                    sh.st.to_mut().row_filter.match_equals = sh.ui_state.match_equals_draft.clone();
                    sh.dirty = true;
                }

                let drop_lbl = tr(locale, "import_preview.drop_matched_col");
                if FormCtx::modal(row, tokens, meta).modal_checkbox(
                    "import_preview.opt.drop_match_col",
                    drop_lbl,
                    sh.st.row_filter.drop_match_column,
                    &ControlEnablement::enabled(),
                ) {
                    let next_drop = !sh.st.row_filter.drop_match_column;
                    sh.st.to_mut().row_filter.drop_match_column = next_drop;
                    sh.dirty = true;
                }
            }
        });
    }

    if !sh.st.file_kind.is_delimited() {
        for k in ["row_end", "col_start", "col_end", "decimate"] {
            sh.ui_state.numeric_errors.remove(k);
        }
    } else {
        ui.add_space(tokens.metrics.space_xs);
        ui.horizontal_wrapped(|row| {
            let row_end_lbl = tr(locale, "import_preview.row_end_label");
            row.label(format!("{row_end_lbl}:"));
            let re = crate::egui_shell::ui_kit::input_border_scope(row, tokens, |ui| {
                ui.add(crate::egui_shell::ui_kit::singleline_text_edit(&mut sh.ui_state.row_end_draft).hint_text("-").desired_width(56.0))
            });
            record_modal_input(row, &re, meta, "import_preview.input.row_end", row_end_lbl, &sh.ui_state.row_end_draft, true);
            if re.changed()
                && let Ok(val) = sh.ui_state.set_optional_usize(locale, "row_end", row_end_lbl, &sh.ui_state.row_end_draft.clone(), 0)
            {
                sh.st.to_mut().row_filter.row_end = val;
                sh.dirty = true;
            }

            let col_start_lbl = tr(locale, "import_preview.col_start_label");
            row.label(tr(locale, "import_preview.cols_short"));
            let cs = crate::egui_shell::ui_kit::input_border_scope(row, tokens, |ui| {
                ui.add(crate::egui_shell::ui_kit::singleline_text_edit(&mut sh.ui_state.col_start_draft).hint_text("0").desired_width(46.0))
            });
            record_modal_input(row, &cs, meta, "import_preview.input.col_start", col_start_lbl, &sh.ui_state.col_start_draft, true);
            if cs.changed()
                && let Ok(val) = sh.ui_state.set_optional_usize(locale, "col_start", col_start_lbl, &sh.ui_state.col_start_draft.clone(), 0)
            {
                sh.st.to_mut().row_filter.col_start = val;
                sh.dirty = true;
            }
            let col_end_lbl = tr(locale, "import_preview.col_end_label");
            row.label(tr(locale, "import_preview.col_range_to"));
            let ce = crate::egui_shell::ui_kit::input_border_scope(row, tokens, |ui| {
                ui.add(crate::egui_shell::ui_kit::singleline_text_edit(&mut sh.ui_state.col_end_draft).hint_text("-").desired_width(46.0))
            });
            record_modal_input(row, &ce, meta, "import_preview.input.col_end", col_end_lbl, &sh.ui_state.col_end_draft, true);
            if ce.changed()
                && let Ok(val) = sh.ui_state.set_optional_usize(locale, "col_end", col_end_lbl, &sh.ui_state.col_end_draft.clone(), 0)
            {
                sh.st.to_mut().row_filter.col_end = val;
                sh.dirty = true;
            }

            let dec_lbl = tr(locale, "import_preview.decimate_k");
            row.label(format!("{dec_lbl}:"));
            let dec = crate::egui_shell::ui_kit::input_border_scope(row, tokens, |ui| {
                ui.add(crate::egui_shell::ui_kit::singleline_text_edit(&mut sh.ui_state.decimate_draft).hint_text("1").desired_width(46.0))
            });
            record_modal_input(row, &dec, meta, "import_preview.input.decimate", dec_lbl, &sh.ui_state.decimate_draft, true);
            if dec.changed()
                && let Ok(val) = sh.ui_state.set_optional_usize(locale, "decimate", dec_lbl, &sh.ui_state.decimate_draft.clone(), 1)
            {
                sh.st.to_mut().row_filter.decimate_every_k = val;
                sh.dirty = true;
            }
        });

        let ast_lbl = tr(locale, "import_preview.opt.parse_asterisk");
        if FormCtx::modal(ui, tokens, meta).modal_checkbox(
            "import_preview.opt.parse_asterisk",
            ast_lbl,
            sh.st.row_filter.parse_asterisk_exclusions,
            &ControlEnablement::enabled(),
        ) {
            let next_parse_excl = !sh.st.row_filter.parse_asterisk_exclusions;
            sh.st.to_mut().row_filter.parse_asterisk_exclusions = next_parse_excl;
            sh.dirty = true;
        }
    }
}

fn render_more_reshaping(ui: &mut Ui, meta: &mut FrameInspectMeta, sh: &mut PreviewModalShared<'_>) {
    let tokens = sh.tokens;
    let locale = sh.locale;
    ui.label(RichText::new(tr(locale, "import_preview.section.reshaping")).strong().color(tokens.text_strong));
    ui.add_space(tokens.metrics.space_xs);

    if sh.st.file_kind == SpreadsheetFileKind::Xlsx {
        sh.ui_state.numeric_errors.remove("values_per_row");
        let lbl = tr(locale, "import_preview.opt.fill_merged");
        if FormCtx::modal(ui, tokens, meta).modal_checkbox(
            "import_preview.opt.fill_merged_cells",
            lbl,
            sh.st.reshape.fill_merged_cells,
            &ControlEnablement::enabled(),
        ) {
            let next_fill = !sh.st.reshape.fill_merged_cells;
            sh.st.to_mut().reshape.fill_merged_cells = next_fill;
            sh.dirty = true;
        }
    } else {
        ui.horizontal_wrapped(|row| {
            let shapes = [
                (SpreadsheetReshapeKind::StandardGrid, "import_preview.reshape.standard", tr(locale, "import_preview.reshape.standard")),
                (SpreadsheetReshapeKind::Transpose, "import_preview.reshape.transpose", tr(locale, "import_preview.reshape.transpose")),
                (SpreadsheetReshapeKind::RowWrapBlock, "import_preview.reshape.row_wrap", tr(locale, "import_preview.reshape.row_wrap")),
            ];
            if let Some(kind) = render_inline_radios(row, tokens, meta, sh.st.reshape.kind, &shapes) {
                sh.st.to_mut().reshape.kind = kind;
                sh.dirty = true;
            }
        });

        if sh.st.reshape.kind != SpreadsheetReshapeKind::RowWrapBlock {
            sh.ui_state.numeric_errors.remove("values_per_row");
        } else {
            ui.add_space(tokens.metrics.space_xs);
            ui.horizontal(|row| {
                let vpr_lbl = tr(locale, "import_preview.values_per_row");
                row.label(format!("{vpr_lbl}:"));
                let vr = crate::egui_shell::ui_kit::input_border_scope(row, tokens, |ui| {
                    ui.add(crate::egui_shell::ui_kit::singleline_text_edit(&mut sh.ui_state.values_per_row_draft).hint_text("12").desired_width(56.0))
                });
                record_modal_input(row, &vr, meta, "import_preview.input.values_per_row", vpr_lbl, &sh.ui_state.values_per_row_draft, true);
                if vr.changed()
                    && let Some(val) = sh.ui_state.set_required_usize(locale, "values_per_row", vpr_lbl, &sh.ui_state.values_per_row_draft.clone(), 1)
                {
                    sh.st.to_mut().reshape.values_per_row = val;
                    sh.dirty = true;
                }
            });
        }

        let sb_lbl = tr(locale, "import_preview.opt.skip_blanks");
        if FormCtx::modal(ui, tokens, meta).modal_checkbox(
            "import_preview.opt.skip_blank_rows",
            sb_lbl,
            sh.st.reshape.skip_blank_rows,
            &ControlEnablement::enabled(),
        ) {
            let next_skip = !sh.st.reshape.skip_blank_rows;
            sh.st.to_mut().reshape.skip_blank_rows = next_skip;
            sh.dirty = true;
        }
    }

    ui.add_space(tokens.metrics.space_xs);
    let plate_lbl = tr(locale, "import_preview.btn.open_plate_editor");
    if modal_button(
        ui,
        meta,
        ModalButtonSpec {
            widget_id: "import_preview.btn.open_plate_editor",
            label: plate_lbl,
            command_id: Some("ui.import.reshape.open"),
            selected: false,
            primary: false,
            enabled: true,
            disabled_reason: None,
            ranked: false,
        },
        tokens,
    )
    .clicked()
    {
        sh.intents.push(UiIntent::OpenPlateMapFromImportPreview);
    }
}

fn render_more_source_linking(ui: &mut Ui, meta: &mut FrameInspectMeta, sh: &mut PreviewModalShared<'_>) {
    let tokens = sh.tokens;
    let locale = sh.locale;
    ui.label(RichText::new(tr(locale, "import_preview.section.source_linking")).strong().color(tokens.text_strong));
    ui.add_space(tokens.metrics.space_xs);

    if sh.st.file_kind.is_delimited() {
        let link_supported = sh.st.supports_live_link();
        let mut link_on = sh.st.is_live_link && link_supported;
        let link_lbl = tr(locale, "import_preview.opt.link_source");
        let link_en = if link_supported {
            ControlEnablement::enabled()
        } else {
            ControlEnablement::disabled(tr(locale, "import_preview.link_source_disabled"))
        };
        if FormCtx::modal(ui, tokens, meta).modal_checkbox("import_preview.opt.link_source", link_lbl, link_on, &link_en) {
            link_on = !link_on;
            sh.st.to_mut().is_live_link = link_on;
            sh.dirty = true;
        }
        if link_on {
            ui.horizontal(|row| {
                let link_id_lbl = tr(locale, "import_preview.link_id");
                row.label(format!("{link_id_lbl}:"));
                let lr = crate::egui_shell::ui_kit::input_border_scope(row, tokens, |ui| {
                    ui.add(
                        crate::egui_shell::ui_kit::singleline_text_edit(&mut sh.ui_state.link_id_draft)
                            .hint_text(tr(locale, "import_preview.hint.optional"))
                            .desired_width(140.0),
                    )
                });
                record_modal_input(row, &lr, meta, "import_preview.input.link_id", link_id_lbl, &sh.ui_state.link_id_draft, true);
                if lr.changed() {
                    sh.st.to_mut().link_id = sh.ui_state.link_id_draft.clone();
                    sh.dirty = true;
                }
            });
        }
    }

    let ext_lbl = tr(locale, "import_preview.opt.extract_preamble");
    if FormCtx::modal(ui, tokens, meta).modal_checkbox(
        "import_preview.opt.extract_preamble",
        ext_lbl,
        sh.st.extract_preamble_info,
        &ControlEnablement::enabled(),
    ) {
        let next_extract = !sh.st.extract_preamble_info;
        sh.st.to_mut().extract_preamble_info = next_extract;
        sh.dirty = true;
    }
}

fn render_preview_footer(ui: &mut Ui, meta: &mut FrameInspectMeta, sh: &mut PreviewModalShared<'_>) {
    let tokens = sh.tokens;
    let locale = sh.locale;
    let cancel_lbl = tr(locale, "btn.cancel");
    let import_lbl = tr(locale, "import_preview.btn.import");
    let can_import = sh.st.has_loaded_source() && sh.snapshot.error.is_none() && sh.snapshot.table.is_some() && sh.ui_state.numeric_errors.is_empty();
    let disabled_reason = if !sh.st.has_loaded_source() {
        Some(tr(locale, "import_preview.err.choose_file"))
    } else if sh.snapshot.error.is_some() {
        Some(tr(locale, "import_preview.err.resolve_preview"))
    } else if !sh.ui_state.numeric_errors.is_empty() {
        Some(tr(locale, "import_preview.err.fix_numeric"))
    } else if sh.snapshot.table.is_none() {
        Some(tr(locale, "import_preview.err.no_table"))
    } else {
        None
    };

    ui.horizontal(|outer| {
        outer.set_width(sh.body_w);
        outer.with_layout(Layout::right_to_left(Align::Center), |row| {
            let ok_spec = ModalButtonSpec {
                widget_id: "modal.ok",
                label: import_lbl,
                command_id: None,
                selected: false,
                primary: true,
                enabled: can_import,
                disabled_reason,
                ranked: true,
            };
            if modal_button(row, meta, ok_spec, tokens).clicked() {
                sh.intents.push(UiIntent::CommitImportDataPreview);
            }
            let cancel_spec = ModalButtonSpec {
                widget_id: "modal.cancel",
                label: cancel_lbl,
                command_id: None,
                selected: false,
                primary: false,
                enabled: true,
                disabled_reason: None,
                ranked: true,
            };
            if modal_button(row, meta, cancel_spec, tokens).clicked() {
                sh.intents.push(UiIntent::CloseImportDataPreview);
            }
        });
    });
}

fn render_callout_box(ui: &mut Ui, meta: &mut FrameInspectMeta, tokens: &Tokens, body_w: f32, widget_id: &str, is_error: bool, message: &str) {
    let col = if is_error { tokens.error } else { tokens.warning };
    egui::Frame::NONE
        .fill(tokens.panel_bg)
        .stroke(Stroke::new(tokens.metrics.stroke_thin_pt, col))
        .corner_radius(CornerRadius::same(tokens.metrics.radius_sm))
        .inner_margin(egui::Margin::same(tokens.metrics.space_sm as i8))
        .show(ui, |box_ui| {
            box_ui.set_max_width((body_w - tokens.metrics.space_md).max(200.0));
            let resp = box_ui.add(egui::Label::new(RichText::new(message).small().color(col)).wrap().selectable(true));
            ui_kit::record_modal_text(box_ui, &resp, meta, widget_id, message);
            if is_error {
                box_ui.add_space(tokens.metrics.space_xxs);
                let copy_tip = tr(tokens.locale, "status.copy_message");
                let copy_resp = ui_kit::icon_button(box_ui, super::icons::IconId::Copy, copy_tip, false, tokens.metrics.min_hit_target_pt);
                let copy_wid = format!("{widget_id}.copy");
                meta.record_response(box_ui, &copy_resp, crate::egui_shell::FrameInspectEntryInput::modal(&copy_wid, "button", copy_tip, None, true));
                if copy_resp.clicked() {
                    box_ui.ctx().copy_text(message.to_owned());
                }
            }
        });
}

fn format_table_summary(table: &SpreadsheetPreviewTable, locale: &str) -> String {
    let kind_lbl = table.resolved_kind.map_or_else(|| tr(locale, "import_preview.table_generic"), |k| table_kind_label(locale, k));
    let dims = format!(
        "{} {} × {} {}",
        table.total_rows,
        tr(locale, "import_preview.unit.rows"),
        table.total_cols,
        tr(locale, "import_preview.unit.columns")
    );
    let mut parts = vec![table.sheet_title.clone(), kind_lbl.to_owned(), dims];
    if table.emitted_sheet_count > 1 {
        parts.push(format!("{} {}", table.emitted_sheet_count, tr(locale, "import_preview.unit.sheets_total")));
    }
    if table.preamble_entry_count > 0 {
        parts.push(format!("{} {}", tr(locale, "import_preview.info_sheet_items"), table.preamble_entry_count));
    }
    parts.join(" · ")
}
