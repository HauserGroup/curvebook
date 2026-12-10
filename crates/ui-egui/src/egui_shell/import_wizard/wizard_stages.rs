//! Five-stage `Import & Paste Special` wizard steps, preview table, and atomic commit pipeline.

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::sync::Arc;

use curvebook_doc::{
    Cell, CellCoord, CellValue, CiBound, ColumnEqualsFilter, ConstantValue, ImportFilterSpec, LinkBorderColor, PlacementMode, ResultCell,
    SheetCellRange, SheetId, infer_number_separators,
};
use curvebook_format::{CsvOptions, collapse_merged_header_rows, extract_preamble_info, write_delimited_records};
use curvebook_math::SafeClamp;
use egui::{Context, RichText, Stroke, Ui, vec2};
use serde_json::{Value, json};

use crate::UiApp;
use crate::egui_shell::form_ctx::FormCtx;
use crate::egui_shell::{FrameInspectMeta, Tokens, UiIntent, widgets};
use crate::grid_view::{ImportOriginKind, format_cell_display};
use crate::i18n::tr;
use crate::import_state::{
    ImportState, MAX_PREVIEW_PARSE_BYTES, MAX_PREVIEW_PARSE_ROWS, SpreadsheetImportDestination, SpreadsheetRowFilterOptions, UnstackGridOptions,
    UnstackGroupOrder, canonical_encoding_id, encoding_display_label, normalize_text_for_encoding, parse_delimited_records_bounded,
    resolve_unstack_value_col, slice_delimited_preview_prefix, unstack_cell_grid,
};

use super::{
    ImportModalCtx, ImportWizardEguiState, ImportWizardSavedPreset, ImportWizardStep, PendingImportWizardCommit, WizardBlockReshape,
    WizardColumnSplitMode, choice_pill, render_paste_clipboard_button,
};

pub(super) fn render_five_stage_wizard_body(ui: &mut Ui, cx: &mut ImportModalCtx<'_>, avail_w: f32, body_h: f32) {
    // Persistent 5-stage horizontal stepper bar (uses scoped FormCtx across nested layout).
    {
        let mut fc = FormCtx::modal(ui, cx.tokens, cx.meta);
        fc.horizontal_wrapped(|bar_fc| {
            for step in ImportWizardStep::ALL {
                let active = cx.state.active_step == step;
                let step_lbl = step.label(bar_fc.tokens.locale);
                let resp = bar_fc.choice_pill(step.tab_id(), "tab", step_lbl, active, true);
                if resp.clicked() {
                    cx.state.active_step = step;
                    cx.wiz.stage = step.sync_backend_stage();
                    cx.wiz_dirty = true;
                }
            }
        });
    }
    widgets::divider(ui);

    let scroll_h = (body_h - 34.0).max(100.0);
    egui::ScrollArea::vertical().id_salt("import_wizard_body_scroll").max_height(scroll_h).auto_shrink([false, false]).show(ui, |body| {
        match cx.state.active_step {
            ImportWizardStep::Source => render_step_source(body, cx, avail_w),
            ImportWizardStep::Preview => render_step_preview(body, cx),
            ImportWizardStep::FilterAndUnstack => render_step_filter_unstack(body, cx),
            ImportWizardStep::PlacementAndReshape => render_step_placement(body, cx),
            ImportWizardStep::Metadata => render_step_metadata(body, cx),
        }
    });
}

fn render_step_source(ui: &mut Ui, cx: &mut ImportModalCtx<'_>, avail_w: f32) {
    let app = cx.app;
    let tokens = cx.tokens;
    let state = &mut *cx.state;
    let wiz = &mut cx.wiz;
    let meta = &mut *cx.meta;
    let intents = &mut *cx.intents;
    let mut dirty = false;

    ui.label(RichText::new("Data Origin & Link Policy").strong().color(tokens.text_primary));
    ui.horizontal_wrapped(|row| {
        for (kind, wid, label) in [
            (ImportOriginKind::Clipboard, "import_paste.source.clipboard", "Clipboard"),
            (ImportOriginKind::InternalDataSheet, "import_paste.source.internal_data", "Internal Data Sheet"),
            (ImportOriginKind::InternalResultSheet, "import_paste.source.internal_result", "Result Sheet"),
        ] {
            let active = wiz.origin_kind == kind;
            let r = choice_pill(row, tokens, label, active, true);
            FormCtx::modal(row, tokens, meta).record_modal(&r, wid, "radio", label, Some(active.to_string()), true);
            if r.clicked() {
                wiz.origin_kind = kind;
                if kind == ImportOriginKind::InternalDataSheet
                    && wiz.source_sheet_id.as_ref().is_none_or(|id| app.document().data_sheet(id).is_none())
                {
                    wiz.source_sheet_id = app.document().data_sheets.first().map(|d| d.id.clone());
                    wiz.source_tab_id = None;
                } else if kind == ImportOriginKind::InternalResultSheet
                    && wiz.source_sheet_id.as_ref().is_none_or(|id| app.document().result_sheet(id).is_none())
                {
                    let first_rs =
                        app.document().result_sheets.iter().find(|rs| rs.analyzable_data.is_some() || rs.tabs.iter().any(|t| !t.rows.is_empty()));
                    wiz.source_sheet_id = first_rs.map(|rs| rs.id.clone());
                    wiz.source_tab_id =
                        first_rs.and_then(|rs| if rs.analyzable_data.is_some() { None } else { rs.tabs.first().map(|t| t.id.clone()) });
                }
                dirty = true;
            }
        }
    });
    ui.label(RichText::new("To import .xlsx, .csv, .tsv, .pzfx, or .prism files, use File › Import.").small().color(tokens.text_muted));

    ui.horizontal(|row| {
        let can_link = !matches!(wiz.origin_kind, ImportOriginKind::Clipboard | ImportOriginKind::XlsxWorkbook);
        let r = row.add_enabled(can_link, egui::Checkbox::new(&mut wiz.is_live_link, "Maintain Live Link (Provenance Badge)"));
        FormCtx::modal(row, tokens, meta).record_modal(
            &r,
            "import_paste.opt.live_link",
            "checkbox",
            "Maintain Live Link",
            Some(wiz.is_live_link.to_string()),
            can_link,
        );
        if r.changed() {
            dirty = true;
        }
        if let Some(col) = wiz.preview_border_color(Some(app.document())) {
            let badge_c = match col {
                LinkBorderColor::Green => tokens.link_green,
                LinkBorderColor::Red => tokens.link_red,
                LinkBorderColor::Blue => tokens.text_primary,
                LinkBorderColor::Charcoal => tokens.text_muted,
            };
            row.label(RichText::new(format!("Link color: {col:?}")).color(badge_c).strong());
        }
    });

    ui.add_space(6.0);
    let path_policy = app.session().path_policy();
    let external_paths_allowed = !matches!(path_policy, curvebook_engine::ExternalPathPolicy::RejectExternal);
    if wiz.origin_kind == ImportOriginKind::ExternalDelimitedFile {
        ui.horizontal_wrapped(|row| {
            row.label("File Path:");
            let pr = crate::egui_shell::ui_kit::input_border_scope(row, tokens, |ui| {
                ui.add_enabled(
                    external_paths_allowed,
                    crate::egui_shell::ui_kit::singleline_text_edit(&mut wiz.file_path)
                        .hint_text("/path/to/data.csv")
                        .desired_width((avail_w - 90.0).max(160.0)),
                )
            });
            FormCtx::modal(row, tokens, meta).record_modal(
                &pr,
                "import_paste.input.path",
                "textbox",
                "External File Path",
                Some(wiz.file_path.clone()),
                external_paths_allowed,
            );
            if pr.changed() {
                dirty = true;
            }
        });
        if !external_paths_allowed {
            ui.label(RichText::new("External host file paths are disabled by the active security policy.").color(tokens.error).small());
        }
    } else if wiz.origin_kind == ImportOriginKind::XlsxWorkbook {
        if render_source_xlsx_controls(ui, wiz, state, path_policy, tokens, meta, avail_w) {
            dirty = true;
        }
    } else if wiz.origin_kind == ImportOriginKind::InternalDataSheet {
        ui.horizontal_wrapped(|row| {
            row.label("Source Sheet:");
            for ds in &app.document().data_sheets {
                let sel = wiz.source_sheet_id.as_ref() == Some(&ds.id);
                let sr = choice_pill(row, tokens, &ds.title, sel, true);
                FormCtx::modal(row, tokens, meta).record_modal(
                    &sr,
                    &format!("import_paste.source_sheet.{}", ds.id.as_str()),
                    "radio",
                    &ds.title,
                    Some(sel.to_string()),
                    true,
                );
                if sr.clicked() {
                    wiz.source_sheet_id = Some(ds.id.clone());
                    wiz.source_tab_id = None;
                    dirty = true;
                }
            }
        });
    } else if wiz.origin_kind == ImportOriginKind::InternalResultSheet {
        let result_sheets = &app.document().result_sheets;
        ui.horizontal_wrapped(|row| {
            row.label("Source Result Sheet:");
            if result_sheets.is_empty() {
                row.label(RichText::new("No Result Sheets in project.").color(tokens.text_muted));
            }
            for rs in result_sheets {
                let eligible = rs.analyzable_data.is_some() || rs.tabs.iter().any(|t| !t.rows.is_empty());
                let sel = wiz.source_sheet_id.as_ref() == Some(&rs.id);
                let sr = choice_pill(row, tokens, rs.title(), sel, eligible);
                FormCtx::modal(row, tokens, meta).record_modal(
                    &sr,
                    &format!("import_paste.source_sheet.{}", rs.id.as_str()),
                    "radio",
                    rs.title(),
                    Some(sel.to_string()),
                    eligible,
                );
                if sr.clicked() {
                    wiz.source_sheet_id = Some(rs.id.clone());
                    wiz.source_tab_id = if rs.analyzable_data.is_some() { None } else { rs.tabs.first().map(|t| t.id.clone()) };
                    dirty = true;
                }
            }
        });
        if let Some(sel_rs) = wiz.source_sheet_id.as_ref().and_then(|id| app.document().result_sheet(id))
            && sel_rs.analyzable_data.is_none()
            && sel_rs.tabs.len() > 1
        {
            ui.horizontal_wrapped(|row| {
                row.label("Result Tab:");
                for tab in &sel_rs.tabs {
                    let sel = wiz.source_tab_id.as_deref() == Some(tab.id.as_str());
                    let tr_btn = choice_pill(row, tokens, &tab.title, sel, !tab.rows.is_empty());
                    FormCtx::modal(row, tokens, meta).record_modal(
                        &tr_btn,
                        &format!("import_paste.source_tab.{}", tab.id),
                        "radio",
                        &tab.title,
                        Some(sel.to_string()),
                        !tab.rows.is_empty(),
                    );
                    if tr_btn.clicked() {
                        wiz.source_tab_id = Some(tab.id.clone());
                        dirty = true;
                    }
                }
            });
        }
    }

    if wiz.origin_kind != ImportOriginKind::XlsxWorkbook {
        ui.add_space(4.0);
        ui.horizontal(|row| {
            row.label("Delimited Source Text / Preview Feed:");
            render_paste_clipboard_button(row, meta, intents);
        });
        let tr_edit = crate::egui_shell::ui_kit::input_border_scope(ui, tokens, |ui| {
            ui.add(
                egui::TextEdit::multiline(&mut state.raw_source_draft)
                    .hint_text("Paste CSV / TSV table rows")
                    .desired_rows(5)
                    .desired_width((avail_w - 20.0).max(200.0)),
            )
        });
        FormCtx::modal(ui, tokens, meta).record_modal(
            &tr_edit,
            "import_paste.input.csv",
            "textbox",
            "Delimited Source Data",
            Some(state.raw_source_draft.clone()),
            true,
        );
        if tr_edit.changed() {
            wiz.raw_text = state.raw_source_draft.clone();
            dirty = true;
        }

        ui.add_space(6.0);
        ui.horizontal_wrapped(|row| {
            row.label("Delimiter:");
            for (delim, slug, lbl) in [('\t', "tab", "Tab"), (',', "comma", "Comma"), (';', "semi", "Semicolon"), (' ', "space", "Space")] {
                let dr = choice_pill(row, tokens, lbl, wiz.delimiter == delim, true);
                FormCtx::modal(row, tokens, meta).record_modal(
                    &dr,
                    &format!("import_paste.delim.{slug}"),
                    "radio",
                    lbl,
                    Some((wiz.delimiter == delim).to_string()),
                    true,
                );
                if dr.clicked() {
                    wiz.delimiter = delim;
                    dirty = true;
                }
            }

            row.separator();
            row.label("Decimal:");
            for (dec, slug, lbl) in [('.', "dot", "Period (.)"), (',', "comma", "Comma (,)")] {
                let r = choice_pill(row, tokens, lbl, wiz.decimal_separator == dec, true);
                FormCtx::modal(row, tokens, meta).record_modal(
                    &r,
                    &format!("import_paste.decimal.{slug}"),
                    "radio",
                    lbl,
                    Some((wiz.decimal_separator == dec).to_string()),
                    true,
                );
                if r.clicked() {
                    wiz.decimal_separator = dec;
                    dirty = true;
                }
            }
        });

        ui.add_space(4.0);
        ui.horizontal_wrapped(|row| {
            let mut hdr = wiz.placement.propagate_title_header;
            let hr = row.checkbox(&mut hdr, "First row contains column titles");
            FormCtx::modal(row, tokens, meta).record_modal(
                &hr,
                "import_paste.opt.propagate_headers",
                "checkbox",
                "Header Row",
                Some(hdr.to_string()),
                true,
            );
            if hr.changed() {
                wiz.placement.propagate_title_header = hdr;
                dirty = true;
            }
            if render_header_rows_selector(row, wiz, tokens, meta) {
                dirty = true;
            }
            row.label("Encoding:");
            for (enc_id, enc_lbl, slug) in [("utf-8", "UTF-8", "utf8"), ("utf-16", "UTF-16", "utf16"), ("latin-1", "Latin-1", "latin1")] {
                let active = canonical_encoding_id(&wiz.encoding) == enc_id;
                let er = choice_pill(row, tokens, enc_lbl, active, true);
                FormCtx::modal(row, tokens, meta).record_modal(
                    &er,
                    &format!("import_paste.encoding.{slug}"),
                    "radio",
                    enc_lbl,
                    Some(active.to_string()),
                    true,
                );
                if er.clicked() {
                    wiz.encoding = enc_id.to_owned();
                    state.encoding_name = enc_lbl.to_owned();
                    dirty = true;
                }
            }
            row.label("Missing sentinels:");
            let mr = crate::egui_shell::ui_kit::input_border_scope(row, tokens, |ui| {
                ui.add(crate::egui_shell::ui_kit::singleline_text_edit(&mut state.missing_tokens_draft).hint_text("NA, NaN, .").desired_width(110.0))
            });
            FormCtx::modal(row, tokens, meta).record_modal(
                &mr,
                "import_paste.input.missing_tokens",
                "textbox",
                "Missing Sentinels",
                Some(state.missing_tokens_draft.clone()),
                true,
            );
            if mr.changed() {
                state.preset_saved_feedback = false;
            }
        });
    }

    if dirty {
        state.preset_saved_feedback = false;
        state.parse_error = None;
        cx.wiz_dirty = true;
    }
    if let Some(err) = &state.parse_error {
        ui.add_space(4.0);
        let er = ui.label(RichText::new(err).color(tokens.error).small());
        FormCtx::modal(ui, tokens, meta).record_modal(&er, "import_paste.preview.error", "label", err, Some(err.clone()), true);
    }
}

fn render_header_rows_selector(row: &mut Ui, wiz: &mut ImportState, tokens: &Tokens, meta: &mut FrameInspectMeta) -> bool {
    let mut dirty = false;
    row.label("Header rows:");
    for n in [0_usize, 1, 2, 3] {
        let active = wiz.header_rows == n;
        let lbl = n.to_string();
        let hrn = choice_pill(row, tokens, &lbl, active, true);
        FormCtx::modal(row, tokens, meta).record_modal(
            &hrn,
            &format!("import_paste.header_rows.{n}"),
            "radio",
            &format!("{n} header row(s)"),
            Some(active.to_string()),
            true,
        );
        if hrn.clicked() {
            wiz.header_rows = n;
            wiz.placement.propagate_title_header = n > 0;
            dirty = true;
        }
    }
    dirty
}

const MAX_XLSX_INSPECT_BYTES: u64 = 64 * 1024 * 1024;

fn validate_and_load_xlsx_path(wiz: &mut ImportState, path_policy: &curvebook_engine::ExternalPathPolicy) {
    let trimmed = wiz.file_path.trim().to_owned();
    if trimmed.is_empty() {
        wiz.load_error = Some(String::from("Enter an `.xlsx` file path before loading worksheets."));
        return;
    }
    match path_policy {
        curvebook_engine::ExternalPathPolicy::RejectExternal => {
            wiz.xlsx_sheets.clear();
            wiz.load_error = Some(String::from("External host file access is disabled by the active security policy."));
        }
        curvebook_engine::ExternalPathPolicy::Workdir(guard) => match guard.resolve(&trimmed) {
            Ok(resolved) => {
                if let Err(msg) = validate_regular_xlsx_file(&resolved) {
                    wiz.xlsx_sheets.clear();
                    wiz.load_error = Some(msg);
                    return;
                }
                wiz.file_path = resolved.to_string_lossy().into_owned();
                let _ = wiz.load_xlsx_from_path_str();
            }
            Err(err) => {
                wiz.xlsx_sheets.clear();
                wiz.load_error = Some(format!("Workbook path blocked by workdir policy: {err}"));
            }
        },
        curvebook_engine::ExternalPathPolicy::Unconstrained => {
            if let Err(msg) = validate_regular_xlsx_file(std::path::Path::new(&trimmed)) {
                wiz.xlsx_sheets.clear();
                wiz.load_error = Some(msg);
                return;
            }
            let _ = wiz.load_xlsx_from_path_str();
        }
    }
}

fn validate_regular_xlsx_file(path: &std::path::Path) -> Result<(), String> {
    let meta = std::fs::metadata(path).map_err(|e| format!("Cannot inspect `{}`: {e}", path.display()))?;
    if !meta.is_file() {
        return Err(format!("`{}` is not a regular file.", path.display()));
    }
    if meta.len() > MAX_XLSX_INSPECT_BYTES {
        return Err(format!("Workbook `{}` ({} bytes) exceeds the 64 MiB worksheet inspection limit.", path.display(), meta.len()));
    }
    Ok(())
}

fn render_source_xlsx_controls(
    ui: &mut Ui,
    wiz: &mut ImportState,
    state: &mut ImportWizardEguiState,
    path_policy: &curvebook_engine::ExternalPathPolicy,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    avail_w: f32,
) -> bool {
    let mut dirty = false;
    let external_paths_allowed = !matches!(path_policy, curvebook_engine::ExternalPathPolicy::RejectExternal);
    let locale = tokens.locale;
    ui.horizontal_wrapped(|row| {
        row.label("Workbook Path:");
        let pr = crate::egui_shell::ui_kit::input_border_scope(row, tokens, |ui| {
            ui.add_enabled(
                external_paths_allowed,
                crate::egui_shell::ui_kit::singleline_text_edit(&mut wiz.file_path)
                    .hint_text("/path/to/workbook.xlsx")
                    .desired_width((avail_w - 200.0).max(160.0)),
            )
        });
        FormCtx::modal(row, tokens, meta).record_modal(
            &pr,
            "import_paste.input.path",
            "textbox",
            "XLSX Workbook Path",
            Some(wiz.file_path.clone()),
            external_paths_allowed,
        );
        if pr.changed() {
            wiz.load_error = None;
            dirty = true;
        }
        let load_enabled = external_paths_allowed && !wiz.file_path.trim().is_empty();
        let load_btn = row.add_enabled(
            load_enabled,
            crate::egui_shell::ui_kit::egui_button(row, "Load Sheets", crate::egui_shell::ui_kit::ButtonRole::Secondary, false),
        );
        FormCtx::modal(row, tokens, meta).record_modal(&load_btn, "import_wizard.xlsx.load_path", "button", "Load Sheets", None, load_enabled);
        if load_btn.clicked() && load_enabled {
            validate_and_load_xlsx_path(wiz, path_policy);
            dirty = true;
        }
    });
    if !external_paths_allowed {
        ui.label(RichText::new("External host file paths are disabled by the active security policy.").color(tokens.error).small());
    }

    if let Some(err) = &wiz.load_error {
        ui.label(RichText::new(err).color(tokens.error).small());
    }

    ui.horizontal_wrapped(|row| {
        if render_header_rows_selector(row, wiz, tokens, meta) {
            dirty = true;
        }
        row.separator();
        let r_titles = row.checkbox(&mut wiz.has_row_titles, "First col is row titles");
        FormCtx::modal(row, tokens, meta).record_modal(
            &r_titles,
            "import_wizard.xlsx.row_titles",
            "checkbox",
            "XLSX First Column Row Titles",
            Some(wiz.has_row_titles.to_string()),
            true,
        );
        if r_titles.changed() {
            dirty = true;
        }
        let mut merge = wiz.destination == SpreadsheetImportDestination::AddToCurrentProject;
        let r_merge = row.checkbox(&mut merge, "Merge into current project");
        FormCtx::modal(row, tokens, meta).record_modal(
            &r_merge,
            "import_wizard.xlsx.merge",
            "checkbox",
            "Merge XLSX Worksheets",
            Some(merge.to_string()),
            true,
        );
        if r_merge.changed() {
            wiz.destination = if merge { SpreadsheetImportDestination::AddToCurrentProject } else { SpreadsheetImportDestination::OpenAsNewProject };
            dirty = true;
        }
    });

    ui.horizontal_wrapped(|row| {
        row.label(tr(locale, "import.xlsx.cell_range"));
        let cr = crate::egui_shell::ui_kit::input_border_scope(row, tokens, |ui| {
            ui.add(crate::egui_shell::ui_kit::singleline_text_edit(&mut wiz.cell_range).hint_text("B4:M11").desired_width(104.0))
        });
        FormCtx::modal(row, tokens, meta).record_modal(
            &cr,
            "import_wizard.xlsx.cell_range",
            "textbox",
            tr(locale, "import.xlsx.cell_range"),
            Some(wiz.cell_range.clone()),
            true,
        );
        if cr.changed() {
            wiz.load_error = None;
            dirty = true;
        }

        row.label(tr(locale, "import.xlsx.skip_rows"));
        let sr = crate::egui_shell::ui_kit::input_border_scope(row, tokens, |ui| {
            ui.add(crate::egui_shell::ui_kit::singleline_text_edit(&mut state.xlsx_skip_rows_draft).hint_text("0").desired_width(56.0))
        });
        FormCtx::modal(row, tokens, meta).record_modal(
            &sr,
            "import_wizard.xlsx.skip_rows",
            "textbox",
            tr(locale, "import.xlsx.skip_rows"),
            Some(state.xlsx_skip_rows_draft.clone()),
            true,
        );
        if sr.changed() {
            wiz.skip_rows = state.xlsx_skip_rows_draft.trim().parse::<usize>().unwrap_or(0);
            dirty = true;
        }

        let fm = row.checkbox(&mut wiz.reshape.fill_merged_cells, tr(locale, "import.xlsx.fill_merged"));
        FormCtx::modal(row, tokens, meta).record_modal(
            &fm,
            "import_wizard.xlsx.fill_merged_cells",
            "checkbox",
            tr(locale, "import.xlsx.fill_merged"),
            Some(wiz.reshape.fill_merged_cells.to_string()),
            true,
        );
        if fm.changed() {
            dirty = true;
        }
    });

    ui.horizontal_wrapped(|row| {
        let count = wiz.xlsx_sheets.len();
        let selected_count = wiz.xlsx_sheets.iter().filter(|s| s.selected).count();
        row.label(RichText::new(format!("Worksheets ({selected_count}/{count} selected):")).strong());
        let all_btn = row.add_enabled(
            count > 0,
            crate::egui_shell::ui_kit::egui_button(row, "Select All", crate::egui_shell::ui_kit::ButtonRole::Secondary, false),
        );
        FormCtx::modal(row, tokens, meta).record_modal(&all_btn, "import_wizard.xlsx.select_all", "button", "Select All Worksheets", None, count > 0);
        if all_btn.clicked() && count > 0 {
            for s in &mut wiz.xlsx_sheets {
                s.selected = true;
            }
            dirty = true;
        }
        let none_btn = row.add_enabled(
            count > 0,
            crate::egui_shell::ui_kit::egui_button(row, "Select None", crate::egui_shell::ui_kit::ButtonRole::Secondary, false),
        );
        FormCtx::modal(row, tokens, meta).record_modal(
            &none_btn,
            "import_wizard.xlsx.select_none",
            "button",
            "Deselect All Worksheets",
            None,
            count > 0,
        );
        if none_btn.clicked() && count > 0 {
            for s in &mut wiz.xlsx_sheets {
                s.selected = false;
            }
            dirty = true;
        }
    });

    if wiz.xlsx_sheets.is_empty() {
        ui.label(
            RichText::new("Load an `.xlsx` file above (or omit sheet selection to import all visible worksheets by path).")
                .color(tokens.text_muted)
                .small(),
        );
    } else {
        egui::ScrollArea::vertical().id_salt("import_wizard_xlsx_sheets").max_height(130.0).show(ui, |list| {
            for (pos, sheet) in wiz.xlsx_sheets.iter_mut().enumerate() {
                let label =
                    if sheet.rows > 0 || sheet.cols > 0 { format!("{} ({} × {})", sheet.name, sheet.rows, sheet.cols) } else { sheet.name.clone() };
                let cb = list.checkbox(&mut sheet.selected, &label);
                FormCtx::modal(list, tokens, meta).record_modal(
                    &cb,
                    &format!("import_wizard.xlsx_sheet.{pos}"),
                    "checkbox",
                    &label,
                    Some(sheet.selected.to_string()),
                    true,
                );
                if cb.changed() {
                    dirty = true;
                }
            }
        });
    }
    dirty
}

fn render_step_preview(ui: &mut Ui, cx: &mut ImportModalCtx<'_>) {
    let app = cx.app;
    let tokens = cx.tokens;
    let state = &mut *cx.state;
    let meta = &mut *cx.meta;
    let prepared = prepare_wizard_import_preview_cached(ui.ctx(), app, &cx.wiz, state);
    state.parse_error.clone_from(&prepared.parse_error);
    state.unstack_error.clone_from(&prepared.unstack_error);
    let preview = &prepared.grid;
    let rows = preview.len();
    let cols = preview.iter().map(Vec::len).max().unwrap_or(0);
    let excluded_count: usize = preview.iter().flatten().filter(|c| c.excluded).count();

    let summary =
        format!("Parsed Preview: {rows} rows × {cols} cols · {excluded_count} excluded · Encoding: {}", encoding_display_label(&cx.wiz.encoding));
    let sr = ui.label(RichText::new(&summary).strong().color(tokens.text_primary));
    FormCtx::modal(ui, tokens, meta).record_modal(&sr, "import_paste.preview.summary", "label", &summary, Some(summary.clone()), true);
    if let Some(err) = &prepared.parse_error {
        let er = ui.label(RichText::new(err).color(tokens.error).small());
        FormCtx::modal(ui, tokens, meta).record_modal(&er, "import_paste.preview.error", "label", err, Some(err.clone()), true);
    }
    if prepared.split_blocks.len() > 1 {
        let joined = prepared.split_blocks.join(", ");
        let blk_msg = format!("Split into {} sheets: {joined}", prepared.split_blocks.len());
        let br = ui.label(RichText::new(&blk_msg).small().color(tokens.text_muted));
        FormCtx::modal(ui, tokens, meta).record_modal(&br, "import_paste.preview.split_blocks", "label", &blk_msg, Some(blk_msg.clone()), true);
    }
    ui.add_space(6.0);

    render_preview_grid_table(ui, app, preview, tokens);
}

fn render_step_filter_unstack(ui: &mut Ui, cx: &mut ImportModalCtx<'_>) {
    let app = cx.app;
    let tokens = cx.tokens;
    let state = &mut *cx.state;
    let wiz = &mut cx.wiz;
    let meta = &mut *cx.meta;
    let mut dirty = false;

    ui.horizontal_wrapped(|row| {
        let r = row.checkbox(&mut wiz.filter.parse_asterisk_exclusions, "Treat * values (e.g. 45.6*) as excluded");
        FormCtx::modal(row, tokens, meta).record_modal(
            &r,
            "import_paste.opt.asterisk_excl",
            "checkbox",
            "Parse Asterisk Exclusions",
            Some(wiz.filter.parse_asterisk_exclusions.to_string()),
            true,
        );
        if r.changed() {
            dirty = true;
        }

        let mut unstack_on = wiz.filter.unstack_group_column.is_some();
        let ur = row.checkbox(&mut unstack_on, "Unstack / Pivot by group column");
        FormCtx::modal(row, tokens, meta).record_modal(
            &ur,
            "import_paste.opt.unstack",
            "checkbox",
            "Unstack Enabled",
            Some(unstack_on.to_string()),
            true,
        );
        if ur.changed() {
            wiz.filter.unstack_group_column = if unstack_on { Some(0) } else { None };
            dirty = true;
        }

        if let Some(ref mut gcol) = wiz.filter.unstack_group_column {
            row.label("Group col:");
            if choice_pill(row, tokens, "-", false, *gcol > 0).clicked() {
                *gcol = gcol.saturating_sub(1);
                if state.unstack_value_column == Some(*gcol) {
                    state.unstack_value_column = None;
                }
                dirty = true;
            }
            row.label(format!("C{}", *gcol + 1));
            if choice_pill(row, tokens, "+", false, true).clicked() {
                *gcol += 1;
                if state.unstack_value_column == Some(*gcol) {
                    state.unstack_value_column = None;
                }
                dirty = true;
            }
            let cur_val = resolve_unstack_value_col(*gcol, state.unstack_value_column);
            row.separator();
            row.label("Value col:");
            let can_dec_v = cur_val > 0 && !(cur_val == 1 && *gcol == 0);
            let dec_v = choice_pill(row, tokens, "-", false, can_dec_v);
            FormCtx::modal(row, tokens, meta).record_modal_button(&dec_v, "import_paste.unstack.val_dec", "-", can_dec_v);
            if dec_v.clicked() && can_dec_v {
                let mut next_v = cur_val.saturating_sub(1);
                if next_v == *gcol {
                    next_v = next_v.saturating_sub(1);
                }
                state.unstack_value_column = Some(next_v);
                dirty = true;
            }
            row.label(format!("C{}", cur_val + 1));
            let inc_v = choice_pill(row, tokens, "+", false, true);
            FormCtx::modal(row, tokens, meta).record_modal_button(&inc_v, "import_paste.unstack.val_inc", "+", true);
            if inc_v.clicked() {
                let mut next_v = cur_val.saturating_add(1);
                if next_v == *gcol {
                    next_v = next_v.saturating_add(1);
                }
                state.unstack_value_column = Some(next_v);
                dirty = true;
            }
        }
    });

    ui.add_space(4.0);
    let col_range_enabled = wiz.filter.unstack_group_column.is_none();
    ui.horizontal_wrapped(|row| {
        row.label("Row window:");
        let r0 = crate::egui_shell::ui_kit::input_border_scope(row, tokens, |ui| {
            ui.add(crate::egui_shell::ui_kit::singleline_text_edit(&mut state.row_start_draft).hint_text("start").desired_width(48.0))
        });
        FormCtx::modal(row, tokens, meta).record_modal(
            &r0,
            "import_paste.input.row_start",
            "textbox",
            "Row Start",
            Some(state.row_start_draft.clone()),
            true,
        );
        let r1 = crate::egui_shell::ui_kit::input_border_scope(row, tokens, |ui| {
            ui.add(crate::egui_shell::ui_kit::singleline_text_edit(&mut state.row_end_draft).hint_text("end").desired_width(48.0))
        });
        FormCtx::modal(row, tokens, meta).record_modal(
            &r1,
            "import_paste.input.row_end",
            "textbox",
            "Row End",
            Some(state.row_end_draft.clone()),
            true,
        );
        if r0.changed() || r1.changed() {
            wiz.filter.row_window = parse_opt_window(&state.row_start_draft, &state.row_end_draft);
            dirty = true;
        }

        row.separator();
        row.label("Col window:");
        let c0 = crate::egui_shell::ui_kit::input_border_scope(row, tokens, |ui| {
            ui.add_enabled(
                col_range_enabled,
                crate::egui_shell::ui_kit::singleline_text_edit(&mut state.col_start_draft).hint_text("start").desired_width(48.0),
            )
        });
        FormCtx::modal(row, tokens, meta).record_modal(
            &c0,
            "import_paste.input.col_start",
            "textbox",
            "Column Start",
            Some(state.col_start_draft.clone()),
            col_range_enabled,
        );
        let c1 = crate::egui_shell::ui_kit::input_border_scope(row, tokens, |ui| {
            ui.add_enabled(
                col_range_enabled,
                crate::egui_shell::ui_kit::singleline_text_edit(&mut state.col_end_draft).hint_text("end").desired_width(48.0),
            )
        });
        FormCtx::modal(row, tokens, meta).record_modal(
            &c1,
            "import_paste.input.col_end",
            "textbox",
            "Column End",
            Some(state.col_end_draft.clone()),
            col_range_enabled,
        );
        if !col_range_enabled {
            c0.clone().on_disabled_hover_text("Disabled while Unstack by group column is active");
        } else if c0.changed() || c1.changed() {
            wiz.filter.col_window = parse_opt_window(&state.col_start_draft, &state.col_end_draft);
            dirty = true;
        }
    });

    ui.add_space(4.0);
    ui.horizontal(|row| {
        row.label("Keep every K rows:");
        let dr = crate::egui_shell::ui_kit::input_border_scope(row, tokens, |ui| {
            ui.add(crate::egui_shell::ui_kit::singleline_text_edit(&mut state.decimate_draft).hint_text("1").desired_width(48.0))
        });
        FormCtx::modal(row, tokens, meta).record_modal(
            &dr,
            "import_paste.input.decimate",
            "textbox",
            "Decimate Every K Rows",
            Some(state.decimate_draft.clone()),
            true,
        );
        if dr.changed() {
            wiz.filter.decimate_every_k = state.decimate_draft.trim().parse::<usize>().ok().filter(|&k| k >= 1);
            dirty = true;
        }
        row.label("Text filter:");
        let fr = crate::egui_shell::ui_kit::input_border_scope(row, tokens, |ui| {
            ui.add(crate::egui_shell::ui_kit::singleline_text_edit(&mut state.filter_predicate_draft).hint_text("substring").desired_width(140.0))
        });
        FormCtx::modal(row, tokens, meta).record_modal(
            &fr,
            "import_paste.input.filter_pattern",
            "textbox",
            "Row Filter Pattern",
            Some(state.filter_predicate_draft.clone()),
            true,
        );
        if fr.changed() {
            state.preset_saved_feedback = false;
        }
    });

    if wiz.is_live_link && wiz.origin_kind != ImportOriginKind::Clipboard && !state.filter_predicate_draft.trim().is_empty() {
        ui.label(
            RichText::new("Text substring filter applies to static paste / unlinked import.")
                .size(tokens.metrics.font_ui_small_pt)
                .color(tokens.text_muted),
        );
    }

    let locale = tokens.locale;
    ui.add_space(4.0);
    ui.horizontal_wrapped(|row| {
        row.label(tr(locale, "import.col_split.label"));
        for (mode, wid, key) in [
            (WizardColumnSplitMode::None, "import_paste.col_split.none", "import.col_split.none"),
            (WizardColumnSplitMode::SplitByColumn, "import_paste.col_split.split", "import.col_split.split"),
            (WizardColumnSplitMode::MatchColumnValue, "import_paste.col_split.match", "import.col_split.match"),
        ] {
            let active = state.split_filter_mode == mode;
            let lbl = tr(locale, key);
            let r = choice_pill(row, tokens, lbl, active, true);
            FormCtx::modal(row, tokens, meta).record_modal(&r, wid, "radio", lbl, Some(active.to_string()), true);
            if r.clicked() {
                state.split_filter_mode = mode;
                sync_column_split_from_drafts(wiz, state);
                dirty = true;
            }
        }
    });

    if state.split_filter_mode != WizardColumnSplitMode::None {
        ui.add_space(2.0);
        ui.horizontal_wrapped(|row| {
            row.label(tr(locale, "import.col_split.col"));
            let col_ed = crate::egui_shell::ui_kit::input_border_scope(row, tokens, |ui| {
                ui.add(crate::egui_shell::ui_kit::singleline_text_edit(&mut state.split_filter_col_draft).hint_text("0").desired_width(52.0))
            });
            FormCtx::modal(row, tokens, meta).record_modal(
                &col_ed,
                "import_paste.input.split_col",
                "textbox",
                tr(locale, "import.col_split.col"),
                Some(state.split_filter_col_draft.clone()),
                true,
            );
            if col_ed.changed() {
                sync_column_split_from_drafts(wiz, state);
                dirty = true;
            }
            if state.split_filter_mode == WizardColumnSplitMode::MatchColumnValue {
                row.label(tr(locale, "import.col_split.equals"));
                let eq_ed = crate::egui_shell::ui_kit::input_border_scope(row, tokens, |ui| {
                    ui.add(crate::egui_shell::ui_kit::singleline_text_edit(&mut state.row_match_equals_draft).hint_text("Value").desired_width(124.0))
                });
                FormCtx::modal(row, tokens, meta).record_modal(
                    &eq_ed,
                    "import_paste.input.row_match_equals",
                    "textbox",
                    tr(locale, "import.col_split.equals"),
                    Some(state.row_match_equals_draft.clone()),
                    true,
                );
                if eq_ed.changed() {
                    sync_column_split_from_drafts(wiz, state);
                    dirty = true;
                }
                let drp = row.checkbox(&mut state.row_match_drop_column, tr(locale, "import.col_split.drop"));
                FormCtx::modal(row, tokens, meta).record_modal(
                    &drp,
                    "import_paste.opt.row_match_drop",
                    "checkbox",
                    tr(locale, "import.col_split.drop"),
                    Some(state.row_match_drop_column.to_string()),
                    true,
                );
                if drp.changed() {
                    sync_column_split_from_drafts(wiz, state);
                    dirty = true;
                }
            }
        });
    }

    if dirty {
        state.preset_saved_feedback = false;
        cx.wiz_dirty = true;
    }
    ui.add_space(6.0);
    let prepared = prepare_wizard_import_preview_cached(ui.ctx(), app, &cx.wiz, state);
    state.parse_error.clone_from(&prepared.parse_error);
    state.unstack_error.clone_from(&prepared.unstack_error);
    if let Some(err) = &prepared.parse_error {
        let er = ui.label(RichText::new(err).color(tokens.error).small());
        FormCtx::modal(ui, tokens, meta).record_modal(&er, "import_paste.preview.error", "label", err, Some(err.clone()), true);
    }
    if let Some(err) = &prepared.unstack_error {
        ui.label(RichText::new(err).color(tokens.error).small());
    }
    if let Some(warn) = &prepared.unstack_warning {
        ui.label(RichText::new(warn).color(tokens.warning).small());
    }
    if prepared.split_blocks.len() > 1 {
        let joined = prepared.split_blocks.join(", ");
        ui.label(RichText::new(format!("Split into {} sheets: {joined}", prepared.split_blocks.len())).small().color(tokens.text_muted));
        ui.add_space(2.0);
    }
    render_preview_grid_table(ui, app, &prepared.grid, tokens);
}

fn render_step_placement(ui: &mut Ui, cx: &mut ImportModalCtx<'_>) {
    let app = cx.app;
    let tokens = cx.tokens;
    let state = &mut *cx.state;
    let wiz = &mut cx.wiz;
    let meta = &mut *cx.meta;
    let mut dirty = false;

    ui.label(RichText::new("Target Table Placement").strong().color(tokens.text_primary));
    ui.horizontal_wrapped(|row| {
        for (mode, slug, lbl) in [
            (PlacementMode::Overwrite, "overwrite", "Overwrite at Anchor"),
            (PlacementMode::InsertRows, "insert_rows", "Insert Rows"),
            (PlacementMode::AppendRows, "append_rows", "Append Rows Below"),
            (PlacementMode::AppendColumns, "append_cols", "Append Columns Right"),
        ] {
            let active = wiz.placement.mode == mode;
            let r = choice_pill(row, tokens, lbl, active, true);
            FormCtx::modal(row, tokens, meta).record_modal(&r, &format!("import_paste.place.{slug}"), "radio", lbl, Some(active.to_string()), true);
            if r.clicked() {
                wiz.placement.mode = mode;
                dirty = true;
            }
        }
    });

    ui.add_space(4.0);
    ui.horizontal_wrapped(|row| {
        row.label(format!(
            "Anchor: Row {} · Col {} · Subcol {}",
            wiz.placement.anchor.row + 1,
            wiz.placement.anchor.col + 1,
            wiz.placement.anchor.subcol + 1
        ));
        if choice_pill(row, tokens, "Row-", false, wiz.placement.anchor.row > 0).clicked() {
            wiz.placement.anchor.row -= 1;
            dirty = true;
        }
        if choice_pill(row, tokens, "Row+", false, true).clicked() {
            wiz.placement.anchor.row += 1;
            dirty = true;
        }
        if choice_pill(row, tokens, "Col-", false, wiz.placement.anchor.col > 0).clicked() {
            wiz.placement.anchor.col -= 1;
            dirty = true;
        }
        if choice_pill(row, tokens, "Col+", false, true).clicked() {
            wiz.placement.anchor.col += 1;
            dirty = true;
        }
        if row.checkbox(&mut wiz.placement.transpose, "Transpose rows/cols").changed() {
            dirty = true;
        }
        if row.checkbox(&mut wiz.placement.skip_contiguous_blanks, "Skip blank rows").changed() {
            dirty = true;
        }
    });

    ui.add_space(6.0);
    widgets::divider(ui);
    ui.add_space(4.0);
    ui.label(RichText::new("Plate & Row-Wrap Block Reshape").strong().color(tokens.text_primary));
    ui.horizontal_wrapped(|row| {
        for (mode, slug, lbl) in [
            (WizardBlockReshape::None, "none", "Standard Grid"),
            (WizardBlockReshape::RowWrapBlock, "row_wrap", "Row-Wrap Block"),
            (WizardBlockReshape::Plate96, "plate96", "96-Well Plate (8×12)"),
            (WizardBlockReshape::Plate384, "plate384", "384-Well Plate (16×24)"),
        ] {
            let r = choice_pill(row, tokens, lbl, state.block_reshape == mode, true);
            FormCtx::modal(row, tokens, meta).record_modal(
                &r,
                &format!("import_paste.reshape.{slug}"),
                "radio",
                lbl,
                Some((state.block_reshape == mode).to_string()),
                true,
            );
            if r.clicked() {
                state.block_reshape = mode;
                state.preset_saved_feedback = false;
                if mode == WizardBlockReshape::Plate96 {
                    state.plate_values_per_row_draft = String::from("12");
                    state.plate_rows_per_dataset_draft = String::from("8");
                } else if mode == WizardBlockReshape::Plate384 {
                    state.plate_values_per_row_draft = String::from("24");
                    state.plate_rows_per_dataset_draft = String::from("16");
                }
            }
        }
    });

    if state.block_reshape != WizardBlockReshape::None {
        ui.horizontal_wrapped(|row| {
            row.label("Values/Row:");
            let vr = crate::egui_shell::ui_kit::input_border_scope(row, tokens, |ui| {
                ui.add(crate::egui_shell::ui_kit::singleline_text_edit(&mut state.plate_values_per_row_draft).hint_text("12").desired_width(56.0))
            });
            FormCtx::modal(row, tokens, meta).record_modal(
                &vr,
                "import_paste.input.plate_values_per_row",
                "textbox",
                "Values Per Row",
                Some(state.plate_values_per_row_draft.clone()),
                true,
            );
            row.label("Rows/DataSet:");
            let rr = crate::egui_shell::ui_kit::input_border_scope(row, tokens, |ui| {
                ui.add(crate::egui_shell::ui_kit::singleline_text_edit(&mut state.plate_rows_per_dataset_draft).hint_text("8").desired_width(56.0))
            });
            FormCtx::modal(row, tokens, meta).record_modal(
                &rr,
                "import_paste.input.plate_rows_per_dataset",
                "textbox",
                "Rows Per DataSet",
                Some(state.plate_rows_per_dataset_draft.clone()),
                true,
            );
            if vr.changed() || rr.changed() {
                state.preset_saved_feedback = false;
            }
        });
    }

    if wiz.is_live_link && wiz.origin_kind != ImportOriginKind::Clipboard && state.block_reshape != WizardBlockReshape::None {
        ui.label(
            RichText::new("Block reshape applies to static paste / unlinked import.").size(tokens.metrics.font_ui_small_pt).color(tokens.text_muted),
        );
    }

    if dirty {
        state.preset_saved_feedback = false;
        cx.wiz_dirty = true;
    }
    ui.add_space(6.0);
    let prepared = prepare_wizard_import_preview_cached(ui.ctx(), app, &cx.wiz, state);
    state.parse_error.clone_from(&prepared.parse_error);
    state.unstack_error.clone_from(&prepared.unstack_error);
    if let Some(err) = &prepared.parse_error {
        let er = ui.label(RichText::new(err).color(tokens.error).small());
        FormCtx::modal(ui, tokens, meta).record_modal(&er, "import_paste.preview.error", "label", err, Some(err.clone()), true);
    }
    if let Some(err) = &prepared.unstack_error {
        ui.label(RichText::new(err).color(tokens.error).small());
    }
    if let Some(warn) = &prepared.unstack_warning {
        ui.label(RichText::new(warn).color(tokens.warning).small());
    }
    render_preview_grid_table(ui, app, &prepared.grid, tokens);
}

fn render_step_metadata(ui: &mut Ui, cx: &mut ImportModalCtx<'_>) {
    let tokens = cx.tokens;
    let state = &mut *cx.state;
    let wiz = &mut cx.wiz;
    let meta = &mut *cx.meta;
    let mut dirty = false;

    ui.label(RichText::new("Provenance & Reproducibility Metadata").strong().color(tokens.text_primary));
    ui.horizontal_wrapped(|row| {
        row.label("Link ID:");
        let lr = crate::egui_shell::ui_kit::input_border_scope(row, tokens, |ui| {
            ui.add(crate::egui_shell::ui_kit::singleline_text_edit(&mut wiz.link_id).hint_text("Optional link ID").desired_width(140.0))
        });
        FormCtx::modal(row, tokens, meta).record_modal(&lr, "import_paste.input.link_id", "textbox", "Link ID", Some(wiz.link_id.clone()), true);
        if lr.changed() {
            dirty = true;
        }
    });
    ui.label("Audit Note:");
    let nr = crate::egui_shell::ui_kit::input_border_scope(ui, tokens, |ui| {
        ui.add(
            egui::TextEdit::multiline(&mut wiz.provenance_note)
                .hint_text("Optional provenance note")
                .desired_rows(3)
                .desired_width((ui.available_width() - 20.0).clamp_or_lo(180.0, 480.0)),
        )
    });
    FormCtx::modal(ui, tokens, meta).record_modal(
        &nr,
        "import_paste.input.notes",
        "textbox",
        "Provenance Note",
        Some(wiz.provenance_note.clone()),
        true,
    );
    if nr.changed() {
        dirty = true;
    }

    let rec_chk = ui.checkbox(&mut wiz.record_in_info_sheet, "Record source lineage in project InfoSheet");
    FormCtx::modal(ui, tokens, meta).record_modal(
        &rec_chk,
        "import_paste.opt.record_info",
        "checkbox",
        "Record InfoSheet Lineage",
        Some(wiz.record_in_info_sheet.to_string()),
        true,
    );
    if rec_chk.changed() {
        dirty = true;
    }

    let ext_chk = ui.checkbox(&mut state.extract_info_metadata, "Extract key-value header lines into Info constants");
    FormCtx::modal(ui, tokens, meta).record_modal(
        &ext_chk,
        "import_paste.opt.extract_info_metadata",
        "checkbox",
        "Extract Header Constants",
        Some(state.extract_info_metadata.to_string()),
        true,
    );
    if ext_chk.changed() {
        wiz.extract_preamble_info = state.extract_info_metadata;
        dirty = true;
    }

    let note_chk = ui.checkbox(&mut state.add_floating_note, "Append import summary note to InfoSheet");
    FormCtx::modal(ui, tokens, meta).record_modal(
        &note_chk,
        "import_paste.opt.add_floating_note",
        "checkbox",
        "Attach Summary Note",
        Some(state.add_floating_note.to_string()),
        true,
    );
    if note_chk.changed() {
        state.preset_saved_feedback = false;
    }

    if dirty {
        state.preset_saved_feedback = false;
        cx.wiz_dirty = true;
    }

    ui.add_space(8.0);
    ui.horizontal(|row| {
        let (reset_r, reset_clicked) =
            crate::egui_shell::ui_kit::secondary_button(row, tokens, None, crate::egui_shell::ui_kit::ButtonSpec::new("Reset Defaults"));
        if let Some(r) = reset_r.as_ref() {
            FormCtx::modal(row, tokens, meta).record_modal(r, "import_paste.btn.reset_defaults", "button", "Reset Defaults", None, true);
        }
        if reset_clicked {
            reset_wizard_defaults(state, &mut cx.wiz);
            cx.wiz_dirty = true;
            return;
        }
        let save_lbl = if state.preset_saved_feedback { "Preset Saved" } else { "Save Preset" };
        let (save_r, save_clicked) =
            crate::egui_shell::ui_kit::secondary_button(row, tokens, None, crate::egui_shell::ui_kit::ButtonSpec::new(save_lbl));
        if let Some(r) = save_r.as_ref() {
            FormCtx::modal(row, tokens, meta).record_modal(r, "import_paste.btn.save_default", "button", save_lbl, None, true);
        }
        if save_clicked {
            save_wizard_preset(state, &cx.wiz);
        } else if state.saved_preset.is_some() {
            row.label(RichText::new("Preset active").size(tokens.metrics.font_ui_small_pt).color(tokens.text_muted));
        }
    });
}

fn save_wizard_preset(state: &mut ImportWizardEguiState, wiz: &ImportState) {
    state.saved_preset = Some(ImportWizardSavedPreset {
        delimiter: wiz.delimiter,
        decimal_separator: wiz.decimal_separator,
        propagate_title_header: wiz.placement.propagate_title_header,
        parse_asterisk_exclusions: wiz.filter.parse_asterisk_exclusions,
        encoding_name: encoding_display_label(&wiz.encoding).to_owned(),
        missing_tokens_draft: state.missing_tokens_draft.clone(),
        filter_predicate_draft: state.filter_predicate_draft.clone(),
        placement_mode: wiz.placement.mode,
        transpose: wiz.placement.transpose,
        skip_contiguous_blanks: wiz.placement.skip_contiguous_blanks,
        block_reshape: state.block_reshape,
        plate_values_per_row_draft: state.plate_values_per_row_draft.clone(),
        plate_rows_per_dataset_draft: state.plate_rows_per_dataset_draft.clone(),
        record_in_info_sheet: wiz.record_in_info_sheet,
        extract_info_metadata: state.extract_info_metadata,
        add_floating_note: state.add_floating_note,
        xlsx_skip_rows_draft: state.xlsx_skip_rows_draft.clone(),
        xlsx_fill_merged_cells: wiz.reshape.fill_merged_cells,
        split_filter_mode: state.split_filter_mode,
        split_filter_col_draft: state.split_filter_col_draft.clone(),
        row_match_equals_draft: state.row_match_equals_draft.clone(),
        row_match_drop_column: state.row_match_drop_column,
    });
    state.preset_saved_feedback = true;
}

fn reset_wizard_defaults(state: &mut ImportWizardEguiState, wiz: &mut ImportState) {
    state.saved_preset = None;
    state.preset_saved_feedback = false;
    state.missing_tokens_draft = String::from("NA, NaN, .");
    state.encoding_name = String::from("UTF-8");
    state.row_start_draft.clear();
    state.row_end_draft.clear();
    state.col_start_draft.clear();
    state.col_end_draft.clear();
    state.filter_predicate_draft.clear();
    state.decimate_draft.clear();
    state.block_reshape = WizardBlockReshape::None;
    state.plate_values_per_row_draft = String::from("12");
    state.plate_rows_per_dataset_draft = String::from("8");
    state.extract_info_metadata = false;
    state.add_floating_note = false;
    state.unstack_value_column = None;
    state.unstack_error = None;
    state.parse_error = None;
    state.pending_commit = None;
    state.xlsx_skip_rows_draft.clear();
    state.split_filter_mode = WizardColumnSplitMode::None;
    state.split_filter_col_draft = String::from("0");
    state.row_match_equals_draft.clear();
    state.row_match_drop_column = true;
    *wiz = ImportState {
        open: true,
        stage: state.active_step.sync_backend_stage(),
        raw_text: wiz.raw_text.clone(),
        target_sheet_id: wiz.target_sheet_id.clone(),
        ..ImportState::default()
    };
}

pub(super) fn sync_column_split_from_drafts(wiz: &mut ImportState, state: &ImportWizardEguiState) {
    let col = state.split_filter_col_draft.trim().parse::<usize>().unwrap_or(0);
    match state.split_filter_mode {
        WizardColumnSplitMode::None => {
            wiz.split_by_column = None;
            wiz.filter.row_match = None;
        }
        WizardColumnSplitMode::SplitByColumn => {
            wiz.split_by_column = Some(col);
            wiz.filter.row_match = None;
        }
        WizardColumnSplitMode::MatchColumnValue => {
            wiz.split_by_column = None;
            let eq = state.row_match_equals_draft.trim();
            wiz.filter.row_match =
                (!eq.is_empty()).then(|| ColumnEqualsFilter { column: col, equals: eq.to_owned(), drop_column: state.row_match_drop_column });
        }
    }
}

fn sync_wizard_filter_from_drafts(wiz: &mut ImportState, state: &ImportWizardEguiState) {
    wiz.filter.row_window = parse_opt_window(&state.row_start_draft, &state.row_end_draft);
    if wiz.filter.unstack_group_column.is_none() {
        wiz.filter.col_window = parse_opt_window(&state.col_start_draft, &state.col_end_draft);
    }
    wiz.filter.decimate_every_k = state.decimate_draft.trim().parse::<usize>().ok().filter(|&k| k >= 1);
    wiz.skip_rows = state.xlsx_skip_rows_draft.trim().parse::<usize>().unwrap_or(0);
    wiz.extract_preamble_info = state.extract_info_metadata;
    sync_column_split_from_drafts(wiz, state);
    if !state.raw_source_draft.is_empty() {
        wiz.raw_text = state.raw_source_draft.clone();
    }
}

pub(super) fn commit_wizard_import(cx: &mut ImportModalCtx<'_>) {
    sync_wizard_filter_from_drafts(&mut cx.wiz, cx.state);
    if cx.wiz.origin_kind == ImportOriginKind::XlsxWorkbook {
        let commit_wiz = cx.wiz.clone();
        cx.state.pending_commit = None;
        cx.intents.push(UiIntent::UpdateImportWizard(Box::new(commit_wiz)));
        cx.intents.push(UiIntent::DialogButtonAction { action: String::from("__import_wizard_commit") });
        cx.wiz_dirty = false;
        return;
    }

    let is_live_link = cx.wiz.is_live_link && cx.wiz.origin_kind != ImportOriginKind::Clipboard;
    let is_split_csv = matches!(cx.wiz.origin_kind, ImportOriginKind::Clipboard | ImportOriginKind::ExternalDelimitedFile)
        && !is_live_link
        && cx.wiz.split_by_column.is_some();
    if is_split_csv {
        let mut commit_wiz = cx.wiz.clone();
        if !commit_wiz.raw_text.is_empty() {
            commit_wiz.raw_text = normalize_text_for_encoding(&commit_wiz.raw_text, &commit_wiz.encoding);
            if commit_wiz.extract_preamble_info && commit_wiz.filter.row_window.is_none() {
                let delim = if commit_wiz.delimiter == '\0' { '\t' } else { commit_wiz.delimiter };
                match count_leading_preamble_rows(&commit_wiz.raw_text, delim, commit_wiz.decimal_separator) {
                    Ok(leading) => {
                        if leading > 0 {
                            commit_wiz.filter.row_window = Some((leading, usize::MAX / 2));
                        }
                    }
                    Err(err) => {
                        cx.state.parse_error = Some(err);
                        return;
                    }
                }
            }
        }
        cx.state.parse_error = None;
        cx.state.pending_commit = None;
        cx.intents.push(UiIntent::UpdateImportWizard(Box::new(commit_wiz)));
        cx.intents.push(UiIntent::DialogButtonAction { action: String::from("__import_wizard_commit") });
        cx.wiz_dirty = false;
        return;
    }

    let doc = cx.app.document();
    let prepared = prepare_wizard_import_data(cx.app, &cx.wiz, cx.state, false);
    if let Some(err) = prepared.parse_error {
        cx.state.parse_error = Some(err);
        return;
    }
    cx.state.parse_error = None;
    if let Some(err) = prepared.unstack_error {
        cx.state.unstack_error = Some(err);
        return;
    }
    cx.state.unstack_error = None;
    let row_count = prepared.grid.len();
    let col_count = prepared.grid.iter().map(Vec::len).max().unwrap_or(0);

    let is_empty_file_import = doc.data_sheets.is_empty()
        && cx.wiz.origin_kind == ImportOriginKind::ExternalDelimitedFile
        && !cx.wiz.is_live_link
        && cx.wiz.raw_text.trim().is_empty()
        && !cx.wiz.file_path.trim().is_empty();

    let mut commit_wiz = cx.wiz.clone();
    if !is_live_link && !is_empty_file_import {
        commit_wiz.raw_text = serialize_grid_for_import(
            &prepared.grid,
            commit_wiz.delimiter,
            commit_wiz.decimal_separator,
            commit_wiz.filter.parse_asterisk_exclusions,
        );
        // Clear transforms already baked into `raw_clipboard_text` so `table.paste` does not double-apply.
        commit_wiz.filter.row_window = None;
        commit_wiz.filter.col_window = None;
        commit_wiz.filter.decimate_every_k = None;
        commit_wiz.filter.unstack_group_column = None;
        commit_wiz.filter.row_match = None;
        commit_wiz.split_by_column = None;
        commit_wiz.placement.transpose = false;
        commit_wiz.placement.skip_contiguous_blanks = false;
    }

    let extracted_kv_json: Vec<(String, String)> =
        prepared.extracted_kv.into_iter().filter_map(|(k, v)| serde_json::to_string(&v).ok().map(|s| (k, s))).collect();
    let mut note_parts = Vec::new();
    if !prepared.extracted_notes.trim().is_empty() {
        note_parts.push(prepared.extracted_notes.trim().to_owned());
    }
    if !is_live_link && cx.wiz.record_in_info_sheet && !cx.wiz.provenance_note.trim().is_empty() {
        note_parts.push(cx.wiz.provenance_note.trim().to_owned());
    }
    if cx.state.add_floating_note {
        let mut summary = format!(
            "[Import Summary] {row_count} rows x {col_count} cols · Origin: {:?} · Encoding: {} · Reshape: {:?}",
            cx.wiz.origin_kind,
            encoding_display_label(&cx.wiz.encoding),
            cx.state.block_reshape
        );
        if !cx.wiz.provenance_note.trim().is_empty() && note_parts.is_empty() {
            summary.push_str(&format!(" · Note: {}", cx.wiz.provenance_note.trim()));
        }
        note_parts.push(summary);
    }
    let info_note_text = (!note_parts.is_empty()).then(|| note_parts.join("\n"));

    cx.state.pending_commit = Some(PendingImportWizardCommit { extracted_kv_json, info_note_text });
    cx.intents.push(UiIntent::UpdateImportWizard(Box::new(commit_wiz)));
    cx.intents.push(UiIntent::DialogButtonAction { action: String::from("__import_wizard_commit") });
    cx.wiz_dirty = false;
}

fn parse_opt_window(start_s: &str, end_s: &str) -> Option<(usize, usize)> {
    let a = start_s.trim().parse::<usize>().ok();
    let b = end_s.trim().parse::<usize>().ok();
    match (a, b) {
        (Some(s), Some(e)) => (s <= e).then_some((s, e)),
        (Some(s), None) => Some((s, usize::MAX / 2)),
        (None, Some(e)) => Some((0, e)),
        (None, None) => None,
    }
}

#[derive(Clone, Default)]
struct PreparedWizardImport {
    grid: Vec<Vec<Cell>>,
    extracted_kv: Vec<(String, Value)>,
    extracted_notes: String,
    split_blocks: Vec<String>,
    unstack_warning: Option<String>,
    unstack_error: Option<String>,
    parse_error: Option<String>,
}

const WIZARD_PREVIEW_CACHE_KEY: &str = "cb_import_wizard_prepared_preview_v1";
const WIZARD_PREVIEW_BUILD_COUNT_KEY: &str = "cb_import_wizard_preview_build_count_v1";

#[derive(Clone, PartialEq, Eq, Default)]
struct WizardPreviewCacheKey {
    mutation_seq: u64,
    locale: String,
    locale_decimal: char,
    locale_thousands: Option<char>,
    wiz_revision: u64,
    origin_kind: ImportOriginKind,
    encoding: &'static str,
    delimiter: char,
    decimal_separator: char,
    header_rows: usize,
    has_row_titles: bool,
    skip_rows: usize,
    cell_range: String,
    extract_preamble_info: bool,
    source_sheet_id: Option<SheetId>,
    source_tab_id: Option<String>,
    source_range: SheetCellRange,
    split_by_column: Option<usize>,
    filter: ImportFilterSpec,
    row_filter: SpreadsheetRowFilterOptions,
    propagate_title_header: bool,
    transpose: bool,
    skip_contiguous_blanks: bool,
    fill_merged_cells: bool,
    xlsx_sheets: Vec<(usize, String, bool)>,
    source_fingerprint: (usize, u64, u64),
    missing_tokens_draft: String,
    extract_info_metadata: bool,
    filter_predicate_draft: String,
    unstack_value_column: Option<usize>,
    block_reshape: WizardBlockReshape,
    plate_values_per_row_draft: String,
    plate_rows_per_dataset_draft: String,
}

#[derive(Clone, Default)]
struct CachedWizardPreview {
    key: WizardPreviewCacheKey,
    prepared: Arc<PreparedWizardImport>,
}

pub(super) fn clear_wizard_preview_cache(ctx: &Context) {
    ctx.data_mut(|d| d.remove_temp::<CachedWizardPreview>(egui::Id::unique(WIZARD_PREVIEW_CACHE_KEY)));
}

#[cfg(any(test, feature = "test-support"))]
pub(super) fn wizard_preview_cache_builds(ctx: &Context) -> u64 {
    ctx.data(|d| d.get_temp::<u64>(egui::Id::unique(WIZARD_PREVIEW_BUILD_COUNT_KEY))).unwrap_or(0)
}

fn hash_slice_pair(bytes: &[u8]) -> (u64, u64) {
    let mut h1 = DefaultHasher::new();
    0x517c_c1b7_2722_0a95u64.hash(&mut h1);
    bytes.hash(&mut h1);
    let mut h2 = DefaultHasher::new();
    0x9e37_79b9_7f4a_7c15u64.hash(&mut h2);
    bytes.hash(&mut h2);
    (h1.finish(), h2.finish())
}

fn fingerprint_xlsx_bytes(bytes: &[u8]) -> (usize, u64, u64) {
    const SAMPLE: usize = 1024;
    if bytes.len() <= SAMPLE * 4 {
        let (h1, h2) = hash_slice_pair(bytes);
        return (bytes.len(), h1, h2);
    }
    let mid = bytes.len() / 2;
    let mut h1 = DefaultHasher::new();
    let mut h2 = DefaultHasher::new();
    0x517c_c1b7_2722_0a95u64.hash(&mut h1);
    0x9e37_79b9_7f4a_7c15u64.hash(&mut h2);
    bytes.len().hash(&mut h1);
    bytes.len().hash(&mut h2);
    for chunk in [
        bytes.get(..SAMPLE).unwrap_or(&[]),
        bytes.get(mid..mid.saturating_add(SAMPLE).min(bytes.len())).unwrap_or(&[]),
        bytes.get(bytes.len().saturating_sub(SAMPLE)..).unwrap_or(&[]),
    ] {
        chunk.hash(&mut h1);
        chunk.hash(&mut h2);
    }
    (bytes.len(), h1.finish(), h2.finish())
}

fn preview_row_budget(wiz: &ImportState) -> usize {
    MAX_PREVIEW_PARSE_ROWS.saturating_add(wiz.header_rows.min(16)).saturating_add(64)
}

fn fingerprint_wizard_source(wiz: &ImportState, state: &ImportWizardEguiState) -> (usize, u64, u64) {
    match wiz.origin_kind {
        ImportOriginKind::XlsxWorkbook => fingerprint_xlsx_bytes(&wiz.raw_bytes_cache),
        ImportOriginKind::Clipboard | ImportOriginKind::ExternalDelimitedFile | ImportOriginKind::Reshape => {
            let src_raw = if !state.raw_source_draft.is_empty() { state.raw_source_draft.as_str() } else { wiz.raw_text.as_str() };
            let delim = if wiz.delimiter == '\0' { '\t' } else { wiz.delimiter };
            match slice_delimited_preview_prefix(src_raw, delim, '"', preview_row_budget(wiz), MAX_PREVIEW_PARSE_BYTES) {
                Ok(prefix) => {
                    let (h1, h2) = hash_slice_pair(prefix.as_bytes());
                    (src_raw.len(), h1, h2)
                }
                Err(err) => {
                    let (h1, h2) = hash_slice_pair(err.as_bytes());
                    (src_raw.len(), h1 ^ 0xdead_beef, h2 ^ 0xbeef_dead)
                }
            }
        }
        ImportOriginKind::InternalDataSheet | ImportOriginKind::InternalResultSheet => (0, 0, 0),
    }
}

fn build_wizard_preview_cache_key(app: &UiApp, wiz: &ImportState, state: &ImportWizardEguiState) -> WizardPreviewCacheKey {
    let xlsx_sheets = if wiz.origin_kind == ImportOriginKind::XlsxWorkbook {
        wiz.xlsx_sheets.iter().map(|s| (s.index, s.name.clone(), s.selected)).collect()
    } else {
        Vec::new()
    };
    WizardPreviewCacheKey {
        mutation_seq: app.mutation_seq(),
        locale: app.locale.clone(),
        locale_decimal: app.locale_preset.decimal_separator,
        locale_thousands: app.locale_preset.thousands_separator,
        wiz_revision: wiz.revision,
        origin_kind: wiz.origin_kind,
        encoding: canonical_encoding_id(&wiz.encoding),
        delimiter: wiz.delimiter,
        decimal_separator: wiz.decimal_separator,
        header_rows: wiz.header_rows,
        has_row_titles: wiz.has_row_titles,
        skip_rows: wiz.skip_rows,
        cell_range: wiz.cell_range.clone(),
        extract_preamble_info: wiz.extract_preamble_info,
        source_sheet_id: wiz.source_sheet_id.clone(),
        source_tab_id: wiz.source_tab_id.clone(),
        source_range: wiz.source_range,
        split_by_column: wiz.split_by_column,
        filter: wiz.filter.clone(),
        row_filter: wiz.row_filter.clone(),
        propagate_title_header: wiz.placement.propagate_title_header,
        transpose: wiz.placement.transpose,
        skip_contiguous_blanks: wiz.placement.skip_contiguous_blanks,
        fill_merged_cells: wiz.reshape.fill_merged_cells,
        xlsx_sheets,
        source_fingerprint: fingerprint_wizard_source(wiz, state),
        missing_tokens_draft: state.missing_tokens_draft.clone(),
        extract_info_metadata: state.extract_info_metadata,
        filter_predicate_draft: state.filter_predicate_draft.clone(),
        unstack_value_column: state.unstack_value_column,
        block_reshape: state.block_reshape,
        plate_values_per_row_draft: state.plate_values_per_row_draft.clone(),
        plate_rows_per_dataset_draft: state.plate_rows_per_dataset_draft.clone(),
    }
}

fn prepare_wizard_import_preview_cached(ctx: &Context, app: &UiApp, wiz: &ImportState, state: &ImportWizardEguiState) -> Arc<PreparedWizardImport> {
    let key = build_wizard_preview_cache_key(app, wiz, state);
    let cache_id = egui::Id::unique(WIZARD_PREVIEW_CACHE_KEY);
    if let Some(cached) = ctx.data(|d| d.get_temp::<CachedWizardPreview>(cache_id))
        && cached.key == key
    {
        return cached.prepared;
    }
    let prepared = Arc::new(prepare_wizard_import_data(app, wiz, state, true));
    let count_id = egui::Id::unique(WIZARD_PREVIEW_BUILD_COUNT_KEY);
    ctx.data_mut(|d| {
        let next = d.get_temp::<u64>(count_id).unwrap_or(0).saturating_add(1);
        d.insert_temp(count_id, next);
        d.insert_temp(cache_id, CachedWizardPreview { key, prepared: Arc::clone(&prepared) });
    });
    prepared
}

fn constant_value_to_json(val: &ConstantValue) -> Value {
    match val {
        ConstantValue::Empty => Value::Null,
        ConstantValue::Number(v) if v.is_finite() => json!(v),
        ConstantValue::Number(_) => Value::Null,
        ConstantValue::Text(s) | ConstantValue::Date(s) => Value::String(s.clone()),
    }
}

fn wizard_csv_options(delim: char, decimal_sep: char) -> CsvOptions {
    CsvOptions {
        delimiter: delim,
        quote_char: '"',
        decimal_separator: decimal_sep,
        thousands_separator: None,
        header_rows: 0,
        has_row_titles: false,
        parse_asterisk_exclusions: false,
        missing_sentinels: Vec::new(),
    }
}

fn count_leading_preamble_rows(src: &str, delim: char, decimal_sep: char) -> Result<usize, String> {
    let opts = wizard_csv_options(delim, decimal_sep);
    let records = parse_delimited_records_bounded(src, "utf-8", &opts, Some(MAX_PREVIEW_PARSE_ROWS))?;
    let mut count = 0usize;
    for row in &records {
        let all_empty = row.iter().all(|c| c.trim().is_empty());
        if all_empty || !extract_preamble_info(std::slice::from_ref(row), decimal_sep).constants.is_empty() {
            count += 1;
        } else {
            break;
        }
    }
    Ok(count)
}

fn extract_delimited_preamble(
    records: &mut Vec<Vec<String>>,
    row_window_start: usize,
    extract_enabled: bool,
    decimal_sep: char,
) -> (Vec<(String, Value)>, String) {
    if !extract_enabled || records.is_empty() {
        return (Vec::new(), String::new());
    }
    let preamble = if row_window_start > 0 {
        let n = row_window_start.min(records.len());
        extract_preamble_info(records.get(..n).unwrap_or(&[]), decimal_sep)
    } else {
        let mut peeled = 0usize;
        for row in records.iter() {
            let all_empty = row.iter().all(|c| c.trim().is_empty());
            if all_empty || !extract_preamble_info(std::slice::from_ref(row), decimal_sep).constants.is_empty() {
                peeled += 1;
            } else {
                break;
            }
        }
        let info = extract_preamble_info(records.get(..peeled).unwrap_or(&[]), decimal_sep);
        if peeled > 0 {
            records.drain(..peeled);
        }
        info
    };
    let kvs = preamble.constants.into_iter().map(|(k, v)| (k, constant_value_to_json(&v))).collect();
    (kvs, preamble.notes_markdown)
}

const MAX_UNSTACK_PREVIEW_CELLS: usize = 50_000;
const MAX_UNSTACK_COMMIT_CELLS: usize = 500_000;

fn prepare_wizard_import_data(app: &UiApp, wiz: &ImportState, state: &ImportWizardEguiState, preview_cap: bool) -> PreparedWizardImport {
    let missing_tokens: Vec<&str> = state.missing_tokens_draft.split(',').map(str::trim).filter(|s| !s.is_empty()).collect();
    let mut extracted_kv = Vec::new();
    let mut extracted_notes = String::new();
    let mut split_blocks = Vec::new();
    if wiz.origin_kind == ImportOriginKind::XlsxWorkbook {
        let (mut grid, titles) = match wiz.preview_xlsx_grid_and_titles() {
            Ok(res) => res,
            Err(err) => {
                return PreparedWizardImport {
                    grid: Vec::new(),
                    extracted_kv,
                    extracted_notes,
                    split_blocks,
                    unstack_warning: None,
                    unstack_error: None,
                    parse_error: Some(err),
                };
            }
        };
        if !missing_tokens.is_empty() {
            for row in &mut grid {
                for cell in row.iter_mut() {
                    if let CellValue::Text(ref s) = cell.value
                        && missing_tokens.iter().any(|m| m.eq_ignore_ascii_case(s.trim()))
                    {
                        *cell = Cell::empty();
                    }
                }
            }
        }
        if wiz.split_by_column.is_some() {
            split_blocks = titles;
        }
        return PreparedWizardImport {
            grid,
            extracted_kv,
            extracted_notes,
            split_blocks,
            unstack_warning: None,
            unstack_error: None,
            parse_error: None,
        };
    }
    let mut grid = match wiz.origin_kind {
        ImportOriginKind::Clipboard | ImportOriginKind::ExternalDelimitedFile | ImportOriginKind::Reshape => {
            let src_raw = if !state.raw_source_draft.is_empty() { state.raw_source_draft.as_str() } else { wiz.raw_text.as_str() };
            let delim = if wiz.delimiter == '\0' { '\t' } else { wiz.delimiter };
            let opts = wizard_csv_options(delim, wiz.decimal_separator);
            let mut records = match parse_delimited_records_bounded(src_raw, &wiz.encoding, &opts, preview_cap.then(|| preview_row_budget(wiz))) {
                Ok(r) => r,
                Err(err) => {
                    return PreparedWizardImport {
                        grid: Vec::new(),
                        extracted_kv,
                        extracted_notes,
                        split_blocks,
                        unstack_warning: None,
                        unstack_error: None,
                        parse_error: Some(err),
                    };
                }
            };
            let row_start = wiz.filter.row_window.map_or(0, |(s, _)| s);
            let (kvs, notes) = extract_delimited_preamble(&mut records, row_start, state.extract_info_metadata, wiz.decimal_separator);
            extracted_kv = kvs;
            extracted_notes = notes;
            build_wizard_grid_from_records(records, delim, wiz, &missing_tokens, preview_cap)
        }
        ImportOriginKind::InternalDataSheet => read_internal_data_sheet_grid(app, wiz, &missing_tokens, preview_cap),
        ImportOriginKind::InternalResultSheet => read_internal_result_sheet_grid(app, wiz, &missing_tokens, preview_cap),
        ImportOriginKind::XlsxWorkbook => Vec::new(),
    };

    let (unstack_warning, unstack_error) = apply_wizard_grid_transforms(&mut grid, &mut split_blocks, app, wiz, state, preview_cap);
    PreparedWizardImport { grid, extracted_kv, extracted_notes, split_blocks, unstack_warning, unstack_error, parse_error: None }
}

fn build_wizard_grid_from_records(
    mut records: Vec<Vec<String>>,
    delim: char,
    wiz: &ImportState,
    missing_tokens: &[&str],
    preview_cap: bool,
) -> Vec<Vec<Cell>> {
    records.retain(|row| row.iter().any(|cell| !cell.trim().is_empty()));
    let hdr_n = if wiz.header_rows > 1 && records.len() >= wiz.header_rows { wiz.header_rows } else { 0 };
    let collapsed_hdr = records.get(..hdr_n).filter(|_| hdr_n > 1).map(collapse_merged_header_rows);
    let raw_body_rows = records.get(hdr_n..).unwrap_or(&[]);
    let body_rows = if preview_cap && raw_body_rows.len() > MAX_PREVIEW_PARSE_ROWS {
        raw_body_rows.get(..MAX_PREVIEW_PARSE_ROWS).unwrap_or(raw_body_rows)
    } else {
        raw_body_rows
    };

    let (_, detected_thousands) = infer_number_separators(body_rows.iter().flatten().map(String::as_str), delim);
    let thousands_sep = crate::i18n::effective_thousands_separator(wiz.decimal_separator, detected_thousands);

    let mut out = Vec::with_capacity(body_rows.len() + usize::from(collapsed_hdr.is_some()));
    if let Some(hdr) = collapsed_hdr {
        out.push(hdr.into_iter().map(Cell::text).collect());
    }
    for row in body_rows {
        out.push(
            row.iter()
                .map(|tok| {
                    let trimmed = tok.trim();
                    if missing_tokens.iter().any(|m| m.eq_ignore_ascii_case(trimmed)) {
                        Cell::empty()
                    } else {
                        Cell::parse_import_token_with_thousands(trimmed, wiz.decimal_separator, thousands_sep, wiz.filter.parse_asterisk_exclusions)
                    }
                })
                .collect(),
        );
    }
    out
}

fn extract_full_datasheet_grid(ds: &curvebook_doc::DataSheet, missing_tokens: &[&str], preview_cap: bool) -> Vec<Vec<Cell>> {
    let row_count = ds.archetype.row_count();
    let col_count = ds.archetype.column_count();
    let max_r = if preview_cap { row_count.min(128) } else { row_count };
    let max_c = if preview_cap { col_count.min(24) } else { col_count };
    if max_r == 0 {
        return Vec::new();
    }
    let y_grid = if max_c > 0 {
        ds.extract_cell_grid(curvebook_doc::SheetCellRange { start: CellCoord::new(0, 0, 0), end: CellCoord::new(max_r - 1, max_c - 1, usize::MAX) })
    } else {
        vec![Vec::new(); max_r]
    };

    let mut rows = Vec::with_capacity(max_r);
    for (r, y_row) in y_grid.into_iter().enumerate() {
        let mut row = Vec::new();
        match &ds.archetype {
            curvebook_doc::TableArchetype::Xy(xy) => {
                let x_subs = xy.x_mode.subcolumn_count().max(1);
                for s in 0..x_subs {
                    let cell = xy
                        .x_cells
                        .get(r)
                        .and_then(|xr| xr.get(s))
                        .cloned()
                        .unwrap_or_else(|| if s == 0 { xy.x_value_at(r).map_or_else(Cell::empty, Cell::number) } else { Cell::empty() });
                    row.push(cell);
                }
            }
            curvebook_doc::TableArchetype::Survival(surv) => {
                row.push(surv.times.get(r).cloned().unwrap_or_else(Cell::empty));
            }
            _ => {}
        }
        row.extend(y_row);
        if !missing_tokens.is_empty() {
            for cell in &mut row {
                if let CellValue::Text(ref s) = cell.value
                    && missing_tokens.iter().any(|m| m.eq_ignore_ascii_case(s.trim()))
                {
                    *cell = Cell::empty();
                }
            }
        }
        rows.push(row);
    }
    rows
}

fn read_internal_data_sheet_grid(app: &UiApp, wiz: &ImportState, missing_tokens: &[&str], preview_cap: bool) -> Vec<Vec<Cell>> {
    let Some(sid) = wiz.source_sheet_id.as_ref() else {
        return Vec::new();
    };
    let Some(ds) = app.document().data_sheet(sid) else {
        return Vec::new();
    };
    extract_full_datasheet_grid(ds, missing_tokens, preview_cap)
}

fn read_internal_result_sheet_grid(app: &UiApp, wiz: &ImportState, missing_tokens: &[&str], preview_cap: bool) -> Vec<Vec<Cell>> {
    let Some(sid) = wiz.source_sheet_id.as_ref() else {
        return Vec::new();
    };
    let Some(rs) = app.document().result_sheet(sid) else {
        return Vec::new();
    };
    if let Some(ds) = rs.analyzable_data.as_ref() {
        return extract_full_datasheet_grid(ds, missing_tokens, preview_cap);
    }
    let Some(tab) = wiz.source_tab_id.as_deref().and_then(|tid| rs.tabs.iter().find(|t| t.id == tid)).or_else(|| rs.tabs.first()) else {
        return Vec::new();
    };
    let mut grid = Vec::with_capacity(tab.rows.len() + 1);
    if !tab.column_headers.is_empty() {
        grid.push(tab.column_headers.iter().map(|h| Cell::text(h.clone())).collect());
    }
    for row in &tab.rows {
        let cells = row
            .iter()
            .map(|rc| match rc {
                ResultCell::Empty => Cell::empty(),
                ResultCell::Number { value, .. } => Cell::number(*value),
                ResultCell::Integer(n) => Cell::number(*n as f64),
                ResultCell::PValue { raw, .. } => Cell::number(*raw),
                ResultCell::ConfidenceInterval { lower, upper } => {
                    if matches!(lower, CiBound::Unavailable) && matches!(upper, CiBound::Unavailable) {
                        Cell::text("Unavailable")
                    } else {
                        let lo = match lower {
                            CiBound::Finite(v) => format!("{v}"),
                            CiBound::Open => String::from("-inf"),
                            CiBound::Unavailable => String::from("Unavailable"),
                        };
                        let hi = match upper {
                            CiBound::Finite(v) => format!("{v}"),
                            CiBound::Open => String::from("+inf"),
                            CiBound::Unavailable => String::from("Unavailable"),
                        };
                        Cell::text(format!("[{lo}, {hi}]"))
                    }
                }
                ResultCell::Text(s) => Cell::text(s.clone()),
                ResultCell::Boolean(b) => Cell::text(b.to_string()),
            })
            .collect();
        grid.push(cells);
    }
    grid
}

fn apply_wizard_grid_transforms(
    grid: &mut Vec<Vec<Cell>>,
    split_blocks: &mut Vec<String>,
    app: &UiApp,
    wiz: &ImportState,
    state: &ImportWizardEguiState,
    preview_cap: bool,
) -> (Option<String>, Option<String>) {
    let mut unstack_warning = None;
    let mut unstack_error = None;
    if !state.filter_predicate_draft.trim().is_empty() {
        let needle = state.filter_predicate_draft.trim().to_ascii_lowercase();
        grid.retain(|row| row.iter().any(|c| format_cell_display(c, &app.locale_preset).to_ascii_lowercase().contains(&needle)));
    }
    if let Some((r0, r1)) = wiz.filter.row_window {
        if r0 <= r1 && r0 < grid.len() {
            *grid = grid[r0..=r1.min(grid.len() - 1)].to_vec();
        } else {
            grid.clear();
        }
    }
    let has_hdr = wiz.header_rows > 0 || wiz.placement.propagate_title_header;
    if let Some(scol) = wiz.split_by_column {
        let body_start = usize::from(has_hdr && !grid.is_empty());
        let mut first_label: Option<String> = None;
        for row in grid.iter().skip(body_start) {
            let lbl = row.get(scol).map(|c| format_cell_display(c, &app.locale_preset)).unwrap_or_default();
            let trimmed = lbl.trim();
            if !trimmed.is_empty() && !split_blocks.iter().any(|b| b == trimmed) {
                if first_label.is_none() {
                    first_label = Some(trimmed.to_owned());
                }
                split_blocks.push(trimmed.to_owned());
            }
        }
        if let Some(target_lbl) = first_label {
            let mut next = Vec::new();
            for (idx, mut row) in std::mem::take(grid).into_iter().enumerate() {
                if idx < body_start {
                    if scol < row.len() {
                        row.remove(scol);
                    }
                    next.push(row);
                } else {
                    let lbl = row.get(scol).map(|c| format_cell_display(c, &app.locale_preset)).unwrap_or_default();
                    if lbl.trim() == target_lbl {
                        if scol < row.len() {
                            row.remove(scol);
                        }
                        next.push(row);
                    }
                }
            }
            *grid = next;
        }
    } else if let Some(rm) = &wiz.filter.row_match {
        let body_start = usize::from(has_hdr && !grid.is_empty());
        let target = rm.equals.trim();
        let mut next = Vec::new();
        for (idx, mut row) in std::mem::take(grid).into_iter().enumerate() {
            if idx < body_start {
                if rm.drop_column && rm.column < row.len() {
                    row.remove(rm.column);
                }
                next.push(row);
            } else {
                let val = row.get(rm.column).map(|c| format_cell_display(c, &app.locale_preset)).unwrap_or_default();
                if val.trim() == target {
                    if rm.drop_column && rm.column < row.len() {
                        row.remove(rm.column);
                    }
                    next.push(row);
                }
            }
        }
        *grid = next;
    }
    if let Some(gcol) = wiz.filter.unstack_group_column {
        let skip_header = wiz.header_rows >= 1 || wiz.placement.propagate_title_header;
        let max_cells = if preview_cap { MAX_UNSTACK_PREVIEW_CELLS } else { MAX_UNSTACK_COMMIT_CELLS };
        match unstack_wizard_grid(grid, gcol, state.unstack_value_column, skip_header, max_cells, &app.locale_preset) {
            Ok((pivoted, warn)) => {
                *grid = pivoted;
                unstack_warning = warn;
            }
            Err(err) => {
                grid.clear();
                unstack_error = Some(err);
                return (unstack_warning, unstack_error);
            }
        }
    } else if let Some((c0, c1)) = wiz.filter.col_window {
        for row in grid.iter_mut() {
            if c0 <= c1 && c0 < row.len() {
                *row = row[c0..=c1.min(row.len() - 1)].to_vec();
            } else {
                row.clear();
            }
        }
    }
    if let Some(k) = wiz.filter.decimate_every_k
        && k >= 1
    {
        *grid = std::mem::take(grid).into_iter().step_by(k).collect();
    }
    if wiz.placement.skip_contiguous_blanks {
        grid.retain(|row| row.iter().any(|c| !c.is_empty()));
    }
    if wiz.placement.transpose {
        *grid = curvebook_doc::transpose_cell_grid(grid);
    }
    if state.block_reshape != WizardBlockReshape::None {
        *grid = reshape_block_grid(std::mem::take(grid), state);
    }
    (unstack_warning, unstack_error)
}

fn reshape_block_grid(grid: Vec<Vec<Cell>>, state: &ImportWizardEguiState) -> Vec<Vec<Cell>> {
    let (width, rows_per_ds) = match state.block_reshape {
        WizardBlockReshape::Plate96 => (12usize, 8usize),
        WizardBlockReshape::Plate384 => (24usize, 16usize),
        WizardBlockReshape::RowWrapBlock => (
            state.plate_values_per_row_draft.trim().parse::<usize>().unwrap_or(12).clamp_or_lo(1, 64),
            state.plate_rows_per_dataset_draft.trim().parse::<usize>().unwrap_or(8).clamp_or_lo(1, 512),
        ),
        WizardBlockReshape::None => return grid,
    };
    let flat: Vec<Cell> = grid.into_iter().flatten().collect();
    if flat.is_empty() {
        return Vec::new();
    }
    let block_cap = width.saturating_mul(rows_per_ds).max(width);
    let blocks: Vec<&[Cell]> = flat.chunks(block_cap).collect();
    if blocks.len() <= 1 {
        return flat.chunks(width).map(<[Cell]>::to_vec).collect();
    }
    let out_rows = blocks.iter().map(|b| b.len().div_ceil(width)).max().unwrap_or(0);
    let mut out = vec![vec![Cell::empty(); blocks.len() * width]; out_rows];
    for (b_idx, block) in blocks.iter().enumerate() {
        for (r_idx, row_slice) in block.chunks(width).enumerate() {
            for (c_idx, cell) in row_slice.iter().enumerate() {
                if let Some(slot) = out.get_mut(r_idx).and_then(|r| r.get_mut(b_idx * width + c_idx)) {
                    *slot = cell.clone();
                }
            }
        }
    }
    out
}

fn format_cell_for_import_text(cell: &Cell, decimal_sep: char, preserve_asterisk: bool) -> String {
    let mut s = match &cell.value {
        CellValue::Empty => return String::new(),
        CellValue::Number(v) if v.is_finite() => {
            let n = if *v == 0.0 { 0.0 } else { *v };
            let raw = format!("{n}");
            if decimal_sep != '.' { raw.replace('.', &decimal_sep.to_string()) } else { raw }
        }
        CellValue::Number(_) => return String::new(),
        CellValue::Text(t) => t.clone(),
    };
    if preserve_asterisk && cell.excluded && !s.ends_with('*') {
        s.push('*');
    }
    s
}

fn serialize_grid_for_import(grid: &[Vec<Cell>], delimiter: char, decimal_sep: char, preserve_asterisk: bool) -> String {
    let delim = if delimiter == '\0' { '\t' } else { delimiter };
    let opts = CsvOptions {
        delimiter: delim,
        quote_char: '"',
        decimal_separator: decimal_sep,
        thousands_separator: None,
        header_rows: 0,
        has_row_titles: false,
        parse_asterisk_exclusions: preserve_asterisk,
        missing_sentinels: Vec::new(),
    };
    let rows: Vec<Vec<String>> =
        grid.iter().map(|row| row.iter().map(|c| format_cell_for_import_text(c, decimal_sep, preserve_asterisk)).collect()).collect();
    write_delimited_records(&rows, &opts)
}

fn unstack_wizard_grid(
    grid: &[Vec<Cell>],
    group_col: usize,
    value_col: Option<usize>,
    skip_header_row: bool,
    max_cells: usize,
    preset: &crate::i18n::LocalePreset,
) -> Result<(Vec<Vec<Cell>>, Option<String>), String> {
    let opts = UnstackGridOptions {
        group_col,
        value_col,
        skip_header_row,
        trim_and_skip_empty_keys: false,
        fill_missing_value_with_empty: false,
        group_order: UnstackGroupOrder::Lexicographic,
        max_groups: None,
        max_cells,
        include_header_row_in_cell_budget: true,
    };
    let unstacked = unstack_cell_grid(grid, opts, preset)?;
    let mut pivoted = Vec::new();
    if !unstacked.headers.is_empty() {
        pivoted.reserve(unstacked.body_rows.len() + 1);
        pivoted.push(unstacked.headers.into_iter().map(Cell::text).collect());
        pivoted.extend(unstacked.body_rows);
    }
    Ok((pivoted, unstacked.omitted_columns_warning))
}

fn render_preview_grid_table(ui: &mut Ui, app: &UiApp, grid: &[Vec<Cell>], tokens: &Tokens) {
    let max_rows = grid.len().min(30);
    let max_cols = grid.iter().map(Vec::len).max().unwrap_or(0).min(12);
    egui::Frame::new().fill(tokens.panel_bg).stroke(Stroke::new(1.0, tokens.border)).corner_radius(4.0).inner_margin(vec2(6.0, 4.0)).show(
        ui,
        |box_ui| {
            if max_rows == 0 || max_cols == 0 {
                box_ui.label(RichText::new("No preview rows parsed.").color(tokens.text_muted));
                return;
            }
            egui::ScrollArea::horizontal().id_salt("import_preview_hscroll").auto_shrink([false, true]).show(box_ui, |hscroll| {
                egui::Grid::new("import_preview_table").striped(true).spacing(vec2(10.0, 3.0)).show(hscroll, |tbl| {
                    tbl.label(RichText::new("#").strong().color(tokens.text_muted));
                    for c in 0..max_cols {
                        tbl.label(RichText::new(format!("Col {}", c + 1)).strong().color(tokens.text_muted));
                    }
                    tbl.end_row();
                    for (r, row) in grid.iter().take(max_rows).enumerate() {
                        tbl.label(RichText::new(format!("{}", r + 1)).color(tokens.text_muted));
                        for c in 0..max_cols {
                            let cell_opt = row.get(c);
                            let txt = cell_opt.map(|cell| format_cell_display(cell, &app.locale_preset)).unwrap_or_default();
                            let ex = cell_opt.is_some_and(|cell| cell.excluded);
                            let mut rt = RichText::new(if ex { format!("{txt}*") } else { txt }).color(if ex {
                                tokens.excluded_cell_text
                            } else {
                                tokens.text_primary
                            });
                            if ex {
                                rt = rt.italics().strikethrough();
                            }
                            tbl.label(rt);
                        }
                        tbl.end_row();
                    }
                });
            });
        },
    );
}
