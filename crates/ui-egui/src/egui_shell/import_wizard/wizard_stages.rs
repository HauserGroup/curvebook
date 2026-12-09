//! Five-stage `Import & Paste Special` wizard steps, preview table, and atomic commit pipeline.

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};

use curvebook_doc::{
    Cell, CellValue, ColumnEqualsFilter, ConstantValue, LinkBorderColor, PlacementMode, infer_number_separators,
};
use curvebook_format::{CsvOptions, collapse_merged_header_rows, extract_preamble_info, parse_delimited_records, write_delimited_records};
use curvebook_math::SafeClamp;
use egui::{RichText, Stroke, Ui, vec2};
use serde_json::{Value, json};

use crate::UiApp;
use crate::egui_shell::form_ctx::FormCtx;
use crate::egui_shell::{FrameInspectMeta, Tokens, UiIntent, widgets};
use crate::grid_view::{ImportOriginKind, ImportPasteWizardState, format_cell_display};
use crate::i18n::tr;
use crate::import_state::SpreadsheetImportDestination;
use crate::import_state::commit::{extract_datasheet_grid, extract_resultsheet_grid};

use super::{
    CachedWizardPreview, ImportModalCtx, ImportWizardEguiState, ImportWizardSavedPreset, ImportWizardStep, PendingImportWizardCommit,
    WizardBlockReshape, WizardColumnSplitMode, choice_pill, render_paste_clipboard_button,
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
                    cx.wiz.to_mut().stage = step.sync_backend_stage();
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
            ImportWizardStep::Preview => render_step_preview(body, cx.app, &cx.wiz, cx.state, cx.tokens, cx.meta),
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
                let w = wiz.to_mut();
                w.origin_kind = kind;
                if kind == ImportOriginKind::InternalDataSheet
                    && w.source_sheet_id.as_ref().is_none_or(|id| app.document().data_sheet(id).is_none())
                {
                    w.source_sheet_id = app.document().data_sheets.first().map(|d| d.id.clone());
                    w.source_tab_id = None;
                } else if kind == ImportOriginKind::InternalResultSheet
                    && w.source_sheet_id.as_ref().is_none_or(|id| app.document().result_sheet(id).is_none())
                {
                    let first_rs =
                        app.document().result_sheets.iter().find(|rs| rs.analyzable_data.is_some() || rs.tabs.iter().any(|t| !t.rows.is_empty()));
                    w.source_sheet_id = first_rs.map(|rs| rs.id.clone());
                    w.source_tab_id =
                        first_rs.and_then(|rs| if rs.analyzable_data.is_some() { None } else { rs.tabs.first().map(|t| t.id.clone()) });
                }
                dirty = true;
            }
        }
    });
    ui.label(RichText::new("To import .xlsx, .csv, .tsv, .pzfx, or .prism files, use File › Import.").small().color(tokens.text_muted));

    ui.horizontal(|row| {
        let can_link = !matches!(wiz.origin_kind, ImportOriginKind::Clipboard | ImportOriginKind::XlsxWorkbook);
        let mut live_link = wiz.is_live_link;
        let r = row.add_enabled(can_link, egui::Checkbox::new(&mut live_link, "Maintain Live Link (Provenance Badge)"));
        FormCtx::modal(row, tokens, meta).record_modal(
            &r,
            "import_paste.opt.live_link",
            "checkbox",
            "Maintain Live Link",
            Some(live_link.to_string()),
            can_link,
        );
        if r.changed() {
            wiz.to_mut().is_live_link = live_link;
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
            let mut file_path_draft = wiz.file_path.clone();
            let pr = crate::egui_shell::ui_kit::input_border_scope(row, tokens, |ui| {
                ui.add_enabled(
                    external_paths_allowed,
                    crate::egui_shell::ui_kit::singleline_text_edit(&mut file_path_draft)
                        .hint_text("/path/to/data.csv")
                        .desired_width((avail_w - 90.0).max(160.0)),
                )
            });
            FormCtx::modal(row, tokens, meta).record_modal(
                &pr,
                "import_paste.input.path",
                "textbox",
                "External File Path",
                Some(file_path_draft.clone()),
                external_paths_allowed,
            );
            if pr.changed() {
                wiz.to_mut().file_path = file_path_draft;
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
                    let w = wiz.to_mut();
                    w.source_sheet_id = Some(ds.id.clone());
                    w.source_tab_id = None;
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
                    let w = wiz.to_mut();
                    w.source_sheet_id = Some(rs.id.clone());
                    w.source_tab_id = if rs.analyzable_data.is_some() { None } else { rs.tabs.first().map(|t| t.id.clone()) };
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
                        wiz.to_mut().source_tab_id = Some(tab.id.clone());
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
            wiz.to_mut().raw_text = state.raw_source_draft.clone();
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
                    wiz.to_mut().delimiter = delim;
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
                    wiz.to_mut().decimal_separator = dec;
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
                wiz.to_mut().placement.propagate_title_header = hdr;
                dirty = true;
            }
            if render_header_rows_selector(row, wiz, tokens, meta) {
                dirty = true;
            }
            row.label("Encoding:");
            for (enc, slug) in [("UTF-8", "utf8"), ("UTF-16", "utf16"), ("Latin-1", "latin1")] {
                let active = state.encoding_name == enc;
                let er = choice_pill(row, tokens, enc, active, true);
                FormCtx::modal(row, tokens, meta).record_modal(
                    &er,
                    &format!("import_paste.encoding.{slug}"),
                    "radio",
                    enc,
                    Some(active.to_string()),
                    true,
                );
                if er.clicked() {
                    state.encoding_name = enc.to_owned();
                    state.preset_saved_feedback = false;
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
        cx.wiz_dirty = true;
    }
}

fn render_header_rows_selector(row: &mut Ui, wiz: &mut Cow<'_, ImportPasteWizardState>, tokens: &Tokens, meta: &mut FrameInspectMeta) -> bool {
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
            let w = wiz.to_mut();
            w.header_rows = n;
            w.placement.propagate_title_header = n > 0;
            dirty = true;
        }
    }
    dirty
}

fn validate_and_load_xlsx_path(wiz: &mut ImportPasteWizardState, path_policy: &curvebook_engine::ExternalPathPolicy) {
    let trimmed = wiz.file_path.trim().to_owned();
    if trimmed.is_empty() {
        wiz.load_error = Some(String::from("Enter an `.xlsx` file path before loading worksheets."));
        return;
    }
    wiz.file_path = trimmed;
    if wiz.load_xlsx_from_path_str_with_policy(path_policy).is_err() {
        wiz.xlsx_sheets.clear();
    }
}

fn render_source_xlsx_controls(
    ui: &mut Ui,
    wiz: &mut Cow<'_, ImportPasteWizardState>,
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
        let mut path_draft = wiz.file_path.clone();
        let pr = crate::egui_shell::ui_kit::input_border_scope(row, tokens, |ui| {
            ui.add_enabled(
                external_paths_allowed,
                crate::egui_shell::ui_kit::singleline_text_edit(&mut path_draft)
                    .hint_text("/path/to/workbook.xlsx")
                    .desired_width((avail_w - 200.0).max(160.0)),
            )
        });
        FormCtx::modal(row, tokens, meta).record_modal(
            &pr,
            "import_paste.input.path",
            "textbox",
            "XLSX Workbook Path",
            Some(path_draft.clone()),
            external_paths_allowed,
        );
        if pr.changed() {
            let w = wiz.to_mut();
            w.file_path = path_draft;
            w.load_error = None;
            dirty = true;
        }
        let load_enabled = external_paths_allowed && !wiz.file_path.trim().is_empty();
        let load_btn = row.add_enabled(
            load_enabled,
            crate::egui_shell::ui_kit::egui_button(row, "Load Sheets", crate::egui_shell::ui_kit::ButtonRole::Secondary, false),
        );
        FormCtx::modal(row, tokens, meta).record_modal(&load_btn, "import_wizard.xlsx.load_path", "button", "Load Sheets", None, load_enabled);
        if load_btn.clicked() && load_enabled {
            validate_and_load_xlsx_path(wiz.to_mut(), path_policy);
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
        let mut has_row_titles = wiz.has_row_titles;
        let r_titles = row.checkbox(&mut has_row_titles, "First col is row titles");
        FormCtx::modal(row, tokens, meta).record_modal(
            &r_titles,
            "import_wizard.xlsx.row_titles",
            "checkbox",
            "XLSX First Column Row Titles",
            Some(has_row_titles.to_string()),
            true,
        );
        if r_titles.changed() {
            wiz.to_mut().has_row_titles = has_row_titles;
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
            wiz.to_mut().destination =
                if merge { SpreadsheetImportDestination::AddToCurrentProject } else { SpreadsheetImportDestination::OpenAsNewProject };
            dirty = true;
        }
    });

    ui.horizontal_wrapped(|row| {
        row.label(tr(locale, "import.xlsx.cell_range"));
        let mut cell_range_draft = wiz.cell_range.clone();
        let cr = crate::egui_shell::ui_kit::input_border_scope(row, tokens, |ui| {
            ui.add(crate::egui_shell::ui_kit::singleline_text_edit(&mut cell_range_draft).hint_text("B4:M11").desired_width(104.0))
        });
        FormCtx::modal(row, tokens, meta).record_modal(
            &cr,
            "import_wizard.xlsx.cell_range",
            "textbox",
            tr(locale, "import.xlsx.cell_range"),
            Some(cell_range_draft.clone()),
            true,
        );
        if cr.changed() {
            let w = wiz.to_mut();
            w.cell_range = cell_range_draft;
            w.load_error = None;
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
            wiz.to_mut().skip_rows = state.xlsx_skip_rows_draft.trim().parse::<usize>().unwrap_or(0);
            dirty = true;
        }

        let mut fill_merged = wiz.reshape.fill_merged_cells;
        let fm = row.checkbox(&mut fill_merged, tr(locale, "import.xlsx.fill_merged"));
        FormCtx::modal(row, tokens, meta).record_modal(
            &fm,
            "import_wizard.xlsx.fill_merged_cells",
            "checkbox",
            tr(locale, "import.xlsx.fill_merged"),
            Some(fill_merged.to_string()),
            true,
        );
        if fm.changed() {
            wiz.to_mut().reshape.fill_merged_cells = fill_merged;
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
            for s in &mut wiz.to_mut().xlsx_sheets {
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
            for s in &mut wiz.to_mut().xlsx_sheets {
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
        let mut toggled: Option<(usize, bool)> = None;
        egui::ScrollArea::vertical().id_salt("import_wizard_xlsx_sheets").max_height(130.0).show(ui, |list| {
            for (pos, sheet) in wiz.xlsx_sheets.iter().enumerate() {
                let label =
                    if sheet.rows > 0 || sheet.cols > 0 { format!("{} ({} × {})", sheet.name, sheet.rows, sheet.cols) } else { sheet.name.clone() };
                let mut sel = sheet.selected;
                let cb = list.checkbox(&mut sel, &label);
                FormCtx::modal(list, tokens, meta).record_modal(
                    &cb,
                    &format!("import_wizard.xlsx_sheet.{pos}"),
                    "checkbox",
                    &label,
                    Some(sel.to_string()),
                    true,
                );
                if cb.changed() {
                    toggled = Some((pos, sel));
                }
            }
        });
        if let Some((pos, sel)) = toggled
            && let Some(sheet) = wiz.to_mut().xlsx_sheets.get_mut(pos)
        {
            sheet.selected = sel;
            dirty = true;
        }
    }
    dirty
}

fn render_step_preview(
    ui: &mut Ui,
    app: &UiApp,
    wiz: &ImportPasteWizardState,
    state: &mut ImportWizardEguiState,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
) {
    let encoding_name = state.encoding_name.clone();
    let prepared = prepare_wizard_import_preview_cached(app, wiz, state);
    let preview = &prepared.grid;
    let rows = preview.len();
    let cols = preview.iter().map(Vec::len).max().unwrap_or(0);
    let excluded_count: usize = preview.iter().flatten().filter(|c| c.excluded).count();

    let summary = format!("Parsed Preview: {rows} rows × {cols} cols · {excluded_count} excluded · Encoding: {encoding_name}");
    let sr = ui.label(RichText::new(&summary).strong().color(tokens.text_primary));
    FormCtx::modal(ui, tokens, meta).record_modal(&sr, "import_paste.preview.summary", "label", &summary, Some(summary.clone()), true);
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
        let mut parse_ast = wiz.filter.parse_asterisk_exclusions;
        let r = row.checkbox(&mut parse_ast, "Treat * values (e.g. 45.6*) as excluded");
        FormCtx::modal(row, tokens, meta).record_modal(
            &r,
            "import_paste.opt.asterisk_excl",
            "checkbox",
            "Parse Asterisk Exclusions",
            Some(parse_ast.to_string()),
            true,
        );
        if r.changed() {
            wiz.to_mut().filter.parse_asterisk_exclusions = parse_ast;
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
            wiz.to_mut().filter.unstack_group_column = if unstack_on { Some(0) } else { None };
            dirty = true;
        }

        if let Some(gcol) = wiz.filter.unstack_group_column {
            let mut next_gcol = gcol;
            row.label("Group col:");
            if choice_pill(row, tokens, "-", false, gcol > 0).clicked() {
                next_gcol = gcol.saturating_sub(1);
                if state.unstack_value_column == Some(next_gcol) {
                    state.unstack_value_column = None;
                }
                dirty = true;
            }
            row.label(format!("C{}", next_gcol + 1));
            if choice_pill(row, tokens, "+", false, true).clicked() {
                next_gcol = next_gcol.saturating_add(1);
                if state.unstack_value_column == Some(next_gcol) {
                    state.unstack_value_column = None;
                }
                dirty = true;
            }
            if next_gcol != gcol {
                wiz.to_mut().filter.unstack_group_column = Some(next_gcol);
            }
            let cur_val = resolve_unstack_value_col(next_gcol, state.unstack_value_column);
            row.separator();
            row.label("Value col:");
            let can_dec_v = cur_val > 0 && !(cur_val == 1 && next_gcol == 0);
            let dec_v = choice_pill(row, tokens, "-", false, can_dec_v);
            FormCtx::modal(row, tokens, meta).record_modal_button(&dec_v, "import_paste.unstack.val_dec", "-", can_dec_v);
            if dec_v.clicked() && can_dec_v {
                let mut next_v = cur_val.saturating_sub(1);
                if next_v == next_gcol {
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
                if next_v == next_gcol {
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
            wiz.to_mut().filter.row_window = parse_opt_window(&state.row_start_draft, &state.row_end_draft);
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
            wiz.to_mut().filter.col_window = parse_opt_window(&state.col_start_draft, &state.col_end_draft);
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
            wiz.to_mut().filter.decimate_every_k = state.decimate_draft.trim().parse::<usize>().ok().filter(|&k| k >= 1);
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
                sync_column_split_from_drafts(wiz.to_mut(), state);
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
                sync_column_split_from_drafts(wiz.to_mut(), state);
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
                    sync_column_split_from_drafts(wiz.to_mut(), state);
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
                    sync_column_split_from_drafts(wiz.to_mut(), state);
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
    let prepared = prepare_wizard_import_preview_cached(app, &cx.wiz, state);
    let unstack_err = prepared.unstack_error.clone();
    let unstack_warn = prepared.unstack_warning.clone();
    let split_blocks = prepared.split_blocks.clone();
    let grid_preview = prepared.grid.clone();
    state.unstack_error = unstack_err.clone();
    if let Some(err) = &unstack_err {
        ui.label(RichText::new(err).color(tokens.error).small());
    }
    if let Some(warn) = &unstack_warn {
        ui.label(RichText::new(warn).color(tokens.warning).small());
    }
    if split_blocks.len() > 1 {
        let joined = split_blocks.join(", ");
        ui.label(RichText::new(format!("Split into {} sheets: {joined}", split_blocks.len())).small().color(tokens.text_muted));
        ui.add_space(2.0);
    }
    render_preview_grid_table(ui, app, &grid_preview, tokens);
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
                wiz.to_mut().placement.mode = mode;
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
            wiz.to_mut().placement.anchor.row -= 1;
            dirty = true;
        }
        if choice_pill(row, tokens, "Row+", false, true).clicked() {
            wiz.to_mut().placement.anchor.row += 1;
            dirty = true;
        }
        if choice_pill(row, tokens, "Col-", false, wiz.placement.anchor.col > 0).clicked() {
            wiz.to_mut().placement.anchor.col -= 1;
            dirty = true;
        }
        if choice_pill(row, tokens, "Col+", false, true).clicked() {
            wiz.to_mut().placement.anchor.col += 1;
            dirty = true;
        }
        let mut transpose = wiz.placement.transpose;
        if row.checkbox(&mut transpose, "Transpose rows/cols").changed() {
            wiz.to_mut().placement.transpose = transpose;
            dirty = true;
        }
        let mut skip_blanks = wiz.placement.skip_contiguous_blanks;
        if row.checkbox(&mut skip_blanks, "Skip blank rows").changed() {
            wiz.to_mut().placement.skip_contiguous_blanks = skip_blanks;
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
    let prepared = prepare_wizard_import_preview_cached(app, &cx.wiz, state);
    let unstack_err = prepared.unstack_error.clone();
    let unstack_warn = prepared.unstack_warning.clone();
    let grid_preview = prepared.grid.clone();
    state.unstack_error = unstack_err.clone();
    if let Some(err) = &unstack_err {
        ui.label(RichText::new(err).color(tokens.error).small());
    }
    if let Some(warn) = &unstack_warn {
        ui.label(RichText::new(warn).color(tokens.warning).small());
    }
    render_preview_grid_table(ui, app, &grid_preview, tokens);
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
        let mut link_id_draft = wiz.link_id.clone();
        let lr = crate::egui_shell::ui_kit::input_border_scope(row, tokens, |ui| {
            ui.add(crate::egui_shell::ui_kit::singleline_text_edit(&mut link_id_draft).hint_text("Optional link ID").desired_width(140.0))
        });
        FormCtx::modal(row, tokens, meta).record_modal(&lr, "import_paste.input.link_id", "textbox", "Link ID", Some(link_id_draft.clone()), true);
        if lr.changed() {
            wiz.to_mut().link_id = link_id_draft;
            dirty = true;
        }
    });
    ui.label("Audit Note:");
    let mut note_draft = wiz.provenance_note.clone();
    let nr = crate::egui_shell::ui_kit::input_border_scope(ui, tokens, |ui| {
        ui.add(
            egui::TextEdit::multiline(&mut note_draft)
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
        Some(note_draft.clone()),
        true,
    );
    if nr.changed() {
        wiz.to_mut().provenance_note = note_draft;
        dirty = true;
    }

    let mut rec_info = wiz.record_in_info_sheet;
    let rec_chk = ui.checkbox(&mut rec_info, "Record source lineage in project InfoSheet");
    FormCtx::modal(ui, tokens, meta).record_modal(
        &rec_chk,
        "import_paste.opt.record_info",
        "checkbox",
        "Record InfoSheet Lineage",
        Some(rec_info.to_string()),
        true,
    );
    if rec_chk.changed() {
        wiz.to_mut().record_in_info_sheet = rec_info;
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
        wiz.to_mut().extract_preamble_info = state.extract_info_metadata;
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
            reset_wizard_defaults(state, cx.wiz.to_mut());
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

fn save_wizard_preset(state: &mut ImportWizardEguiState, wiz: &ImportPasteWizardState) {
    state.saved_preset = Some(ImportWizardSavedPreset {
        delimiter: wiz.delimiter,
        decimal_separator: wiz.decimal_separator,
        propagate_title_header: wiz.placement.propagate_title_header,
        parse_asterisk_exclusions: wiz.filter.parse_asterisk_exclusions,
        encoding_name: state.encoding_name.clone(),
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

fn reset_wizard_defaults(state: &mut ImportWizardEguiState, wiz: &mut ImportPasteWizardState) {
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
    state.pending_commit = None;
    state.xlsx_skip_rows_draft.clear();
    state.split_filter_mode = WizardColumnSplitMode::None;
    state.split_filter_col_draft = String::from("0");
    state.row_match_equals_draft.clear();
    state.row_match_drop_column = true;
    *wiz = ImportPasteWizardState {
        open: true,
        stage: state.active_step.sync_backend_stage(),
        raw_text: wiz.raw_text.clone(),
        target_sheet_id: wiz.target_sheet_id.clone(),
        ..ImportPasteWizardState::default()
    };
}

pub(super) fn sync_column_split_from_drafts(wiz: &mut ImportPasteWizardState, state: &ImportWizardEguiState) {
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

fn sync_wizard_filter_from_drafts(wiz: &mut ImportPasteWizardState, state: &ImportWizardEguiState) {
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
    sync_wizard_filter_from_drafts(cx.wiz.to_mut(), cx.state);
    if cx.wiz.origin_kind == ImportOriginKind::XlsxWorkbook {
        let commit_wiz = cx.wiz.as_ref().clone();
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

    let doc = cx.app.document();
    let prepared = if is_split_csv {
        // CB-398: Run full Stage 3/4/5 transforms and preamble metadata extraction while keeping
        // all split groups intact so `table.importCsv` splits the transformed grid into sheets.
        let mut prep_wiz = cx.wiz.as_ref().clone();
        prep_wiz.split_by_column = None;
        prepare_wizard_import_data(cx.app, &prep_wiz, cx.state, false)
    } else {
        prepare_wizard_import_data(cx.app, &cx.wiz, cx.state, false)
    };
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

    let mut commit_wiz = cx.wiz.as_ref().clone();
    if !is_live_link && !is_empty_file_import {
        let split_col_after_window = if is_split_csv {
            commit_wiz.split_by_column.map(|scol| match commit_wiz.filter.col_window {
                Some((c0, _)) if commit_wiz.filter.unstack_group_column.is_none() => scol.saturating_sub(c0),
                _ => scol,
            })
        } else {
            None
        };
        commit_wiz.raw_text = serialize_grid_for_import(
            &prepared.grid,
            commit_wiz.delimiter,
            commit_wiz.decimal_separator,
            commit_wiz.filter.parse_asterisk_exclusions,
        );
        // Clear transforms already baked into `raw_clipboard_text` so `table.paste` / `table.importCsv`
        // does not double-apply them.
        commit_wiz.filter.row_window = None;
        commit_wiz.filter.col_window = None;
        commit_wiz.filter.decimate_every_k = None;
        commit_wiz.filter.unstack_group_column = None;
        commit_wiz.filter.row_match = None;
        commit_wiz.split_by_column = split_col_after_window;
        commit_wiz.placement.transpose = false;
        commit_wiz.placement.skip_contiguous_blanks = false;
        commit_wiz.extract_preamble_info = false;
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
            cx.wiz.origin_kind, cx.state.encoding_name, cx.state.block_reshape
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

struct PreparedWizardImport {
    grid: Vec<Vec<Cell>>,
    extracted_kv: Vec<(String, Value)>,
    extracted_notes: String,
    split_blocks: Vec<String>,
    unstack_warning: Option<String>,
    unstack_error: Option<String>,
}

fn normalize_source_text(raw: &str, encoding_name: &str) -> String {
    let mut text = raw.replace("\r\n", "\n").replace('\r', "\n");
    if let Some(stripped) = text.strip_prefix('\u{FEFF}') {
        text = stripped.to_owned();
    }
    match encoding_name {
        "UTF-16" => {
            text.retain(|c| c != '\0' && c != '\u{FFFD}' && c != '\u{FEFF}');
        }
        "Latin-1" => {
            text = text
                .replace('\u{00A0}', " ")
                .replace(['\u{2018}', '\u{2019}'], "'")
                .replace(['\u{201C}', '\u{201D}'], "\"")
                .replace(['\u{2013}', '\u{2014}'], "-");
        }
        _ => {}
    }
    text
}

fn constant_value_to_json(val: &ConstantValue) -> Value {
    match val {
        ConstantValue::Empty => Value::Null,
        ConstantValue::Number(v) if v.is_finite() => json!(v),
        ConstantValue::Number(_) => Value::Null,
        ConstantValue::Text(s) | ConstantValue::Date(s) => Value::String(s.clone()),
    }
}

fn parse_raw_delimited_records(src: &str, delim: char, decimal_sep: char) -> Vec<Vec<String>> {
    let opts = CsvOptions {
        delimiter: delim,
        quote_char: '"',
        decimal_separator: decimal_sep,
        thousands_separator: None,
        header_rows: 0,
        has_row_titles: false,
        parse_asterisk_exclusions: false,
        missing_sentinels: Vec::new(),
    };
    parse_delimited_records(src, &opts).unwrap_or_else(|_| src.split('\n').map(|line| line.split(delim).map(str::to_owned).collect()).collect())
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

const MAX_PREVIEW_PARSE_ROWS: usize = 512;
const MAX_UNSTACK_PREVIEW_CELLS: usize = 50_000;
const MAX_UNSTACK_COMMIT_CELLS: usize = 500_000;

fn resolve_unstack_value_col(group_col: usize, explicit: Option<usize>) -> usize {
    explicit.filter(|&c| c != group_col).unwrap_or(if group_col == 0 { 1 } else { 0 })
}

fn wizard_preview_cache_key(app: &UiApp, wiz: &ImportPasteWizardState, state: &ImportWizardEguiState) -> u64 {
    let mut h = DefaultHasher::new();
    app.mutation_seq().hash(&mut h);
    app.locale_preset.decimal_separator.hash(&mut h);
    app.locale_preset.thousands_separator.hash(&mut h);
    (wiz.origin_kind as u8).hash(&mut h);
    wiz.source_sheet_id.as_ref().map(curvebook_doc::SheetId::as_str).hash(&mut h);
    wiz.source_tab_id.hash(&mut h);
    wiz.delimiter.hash(&mut h);
    wiz.decimal_separator.hash(&mut h);
    wiz.header_rows.hash(&mut h);
    wiz.skip_rows.hash(&mut h);
    wiz.has_row_titles.hash(&mut h);
    wiz.cell_range.hash(&mut h);
    wiz.reshape.fill_merged_cells.hash(&mut h);
    wiz.split_by_column.hash(&mut h);
    wiz.extract_preamble_info.hash(&mut h);
    wiz.filter.row_window.hash(&mut h);
    wiz.filter.col_window.hash(&mut h);
    wiz.filter.decimate_every_k.hash(&mut h);
    wiz.filter.unstack_group_column.hash(&mut h);
    wiz.filter.parse_asterisk_exclusions.hash(&mut h);
    if let Some(rm) = &wiz.filter.row_match {
        rm.column.hash(&mut h);
        rm.equals.hash(&mut h);
        rm.drop_column.hash(&mut h);
    }
    wiz.placement.transpose.hash(&mut h);
    wiz.placement.skip_contiguous_blanks.hash(&mut h);
    wiz.placement.propagate_title_header.hash(&mut h);
    wiz.xlsx_sheets.len().hash(&mut h);
    for s in &wiz.xlsx_sheets {
        s.name.hash(&mut h);
        s.selected.hash(&mut h);
    }
    wiz.raw_bytes_cache.len().hash(&mut h);
    if !state.raw_source_draft.is_empty() {
        state.raw_source_draft.hash(&mut h);
    } else {
        wiz.raw_text.hash(&mut h);
    }
    state.encoding_name.hash(&mut h);
    state.missing_tokens_draft.hash(&mut h);
    state.extract_info_metadata.hash(&mut h);
    state.filter_predicate_draft.hash(&mut h);
    state.unstack_value_column.hash(&mut h);
    (state.block_reshape as u8).hash(&mut h);
    state.plate_values_per_row_draft.hash(&mut h);
    state.plate_rows_per_dataset_draft.hash(&mut h);
    h.finish()
}

fn prepare_wizard_import_preview_cached<'a>(
    app: &UiApp,
    wiz: &ImportPasteWizardState,
    state: &'a mut ImportWizardEguiState,
) -> &'a CachedWizardPreview {
    let key = wizard_preview_cache_key(app, wiz, state);
    if state.preview_cache.0.as_ref().is_none_or(|c| c.key != key) {
        let prepared = prepare_wizard_import_data(app, wiz, state, true);
        state.preview_cache.0 = Some(CachedWizardPreview {
            key,
            grid: prepared.grid,
            split_blocks: prepared.split_blocks,
            unstack_warning: prepared.unstack_warning,
            unstack_error: prepared.unstack_error,
        });
    }
    state.preview_cache.0.as_ref().unwrap_or_else(|| unreachable_preview_fallback())
}

fn unreachable_preview_fallback() -> &'static CachedWizardPreview {
    static EMPTY: std::sync::LazyLock<CachedWizardPreview> = std::sync::LazyLock::new(|| CachedWizardPreview {
        key: 0,
        grid: Vec::new(),
        split_blocks: Vec::new(),
        unstack_warning: None,
        unstack_error: None,
    });
    &EMPTY
}

fn prepare_wizard_import_data(app: &UiApp, wiz: &ImportPasteWizardState, state: &ImportWizardEguiState, preview_cap: bool) -> PreparedWizardImport {
    let missing_tokens: Vec<&str> = state.missing_tokens_draft.split(',').map(str::trim).filter(|s| !s.is_empty()).collect();
    let mut extracted_kv = Vec::new();
    let mut extracted_notes = String::new();
    let mut split_blocks = Vec::new();
    if wiz.origin_kind == ImportOriginKind::XlsxWorkbook {
        let mut grid = wiz.preview_grid(Some(app.document()));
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
            split_blocks = wiz.preview_xlsx_sheet_titles().unwrap_or_default();
        }
        return PreparedWizardImport { grid, extracted_kv, extracted_notes, split_blocks, unstack_warning: None, unstack_error: None };
    }
    let mut extract_error: Option<String> = None;
    let mut grid = match wiz.origin_kind {
        ImportOriginKind::Clipboard | ImportOriginKind::ExternalDelimitedFile | ImportOriginKind::Reshape => {
            let src_raw = if !state.raw_source_draft.is_empty() { state.raw_source_draft.as_str() } else { wiz.raw_text.as_str() };
            let normalized = normalize_source_text(src_raw, &state.encoding_name);
            let delim = if wiz.delimiter == '\0' { '\t' } else { wiz.delimiter };
            let mut records = parse_raw_delimited_records(&normalized, delim, wiz.decimal_separator);
            let row_start = wiz.filter.row_window.map_or(0, |(s, _)| s);
            let (kvs, notes) = extract_delimited_preamble(&mut records, row_start, state.extract_info_metadata, wiz.decimal_separator);
            extracted_kv = kvs;
            extracted_notes = notes;
            build_wizard_grid_from_records(records, delim, wiz, &missing_tokens, preview_cap)
        }
        ImportOriginKind::InternalDataSheet => match read_internal_data_sheet_grid(app, wiz, &missing_tokens, preview_cap) {
            Ok(g) => g,
            Err(err) => {
                extract_error = Some(err);
                Vec::new()
            }
        },
        ImportOriginKind::InternalResultSheet => match read_internal_result_sheet_grid(app, wiz, &missing_tokens, preview_cap) {
            Ok(g) => g,
            Err(err) => {
                extract_error = Some(err);
                Vec::new()
            }
        },
        ImportOriginKind::XlsxWorkbook => Vec::new(),
    };

    if extract_error.is_some() {
        return PreparedWizardImport { grid, extracted_kv, extracted_notes, split_blocks, unstack_warning: None, unstack_error: extract_error };
    }
    let (unstack_warning, unstack_error) = apply_wizard_grid_transforms(&mut grid, &mut split_blocks, app, wiz, state, preview_cap);
    PreparedWizardImport { grid, extracted_kv, extracted_notes, split_blocks, unstack_warning, unstack_error }
}

fn build_wizard_grid_from_records(
    mut records: Vec<Vec<String>>,
    delim: char,
    wiz: &ImportPasteWizardState,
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

fn read_internal_data_sheet_grid(
    app: &UiApp,
    wiz: &ImportPasteWizardState,
    missing_tokens: &[&str],
    preview_cap: bool,
) -> Result<Vec<Vec<Cell>>, String> {
    let Some(sid) = wiz.source_sheet_id.as_ref() else {
        return Ok(Vec::new());
    };
    let Some(ds) = app.document().data_sheet(sid) else {
        return Ok(Vec::new());
    };
    let row_cap = preview_cap.then_some(128);
    let col_cap = preview_cap.then_some(24);
    let (_, _, grid) = extract_datasheet_grid(ds, row_cap, col_cap, missing_tokens)?;
    Ok(grid)
}

fn read_internal_result_sheet_grid(
    app: &UiApp,
    wiz: &ImportPasteWizardState,
    missing_tokens: &[&str],
    preview_cap: bool,
) -> Result<Vec<Vec<Cell>>, String> {
    let Some(sid) = wiz.source_sheet_id.as_ref() else {
        return Ok(Vec::new());
    };
    let Some(rs) = app.document().result_sheet(sid) else {
        return Ok(Vec::new());
    };
    let row_cap = preview_cap.then_some(128);
    let col_cap = preview_cap.then_some(24);
    let (headers, _, mut rows) = extract_resultsheet_grid(rs, wiz.source_tab_id.as_deref(), None, row_cap, col_cap, missing_tokens)?;
    if rs.analyzable_data.is_none() && !headers.is_empty() {
        let mut out = Vec::with_capacity(rows.len() + 1);
        out.push(headers.into_iter().map(Cell::text).collect());
        out.append(&mut rows);
        return Ok(out);
    }
    Ok(rows)
}

fn apply_wizard_grid_transforms(
    grid: &mut Vec<Vec<Cell>>,
    split_blocks: &mut Vec<String>,
    app: &UiApp,
    wiz: &ImportPasteWizardState,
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
        match unstack_preview(grid, gcol, state.unstack_value_column, skip_header, max_cells, &app.locale_preset) {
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
        match reshape_block_grid(std::mem::take(grid), state) {
            Ok(reshaped) => *grid = reshaped,
            Err(err) => {
                grid.clear();
                unstack_error = Some(err);
                return (unstack_warning, unstack_error);
            }
        }
    }
    (unstack_warning, unstack_error)
}

fn reshape_block_grid(grid: Vec<Vec<Cell>>, state: &ImportWizardEguiState) -> Result<Vec<Vec<Cell>>, String> {
    let (width, rows_per_ds) = match state.block_reshape {
        WizardBlockReshape::Plate96 => (12usize, 8usize),
        WizardBlockReshape::Plate384 => (24usize, 16usize),
        WizardBlockReshape::RowWrapBlock => (
            state.plate_values_per_row_draft.trim().parse::<usize>().unwrap_or(12).clamp_or_lo(1, 64),
            state.plate_rows_per_dataset_draft.trim().parse::<usize>().unwrap_or(8).clamp_or_lo(1, 512),
        ),
        WizardBlockReshape::None => return Ok(grid),
    };
    let flat_len: usize = grid.iter().map(Vec::len).sum();
    if flat_len == 0 {
        return Ok(Vec::new());
    }
    if flat_len > curvebook_doc::MAX_SHEET_CELLS {
        return Err(format!(
            "Block reshape input ({flat_len} cells) exceeds the maximum of {} cells.",
            curvebook_doc::MAX_SHEET_CELLS
        ));
    }
    let flat: Vec<Cell> = grid.into_iter().flatten().collect();
    let block_cap = width.saturating_mul(rows_per_ds).max(width);
    let blocks: Vec<&[Cell]> = flat.chunks(block_cap).collect();
    if blocks.len() <= 1 {
        return Ok(flat.chunks(width).map(<[Cell]>::to_vec).collect());
    }
    let out_cols = blocks
        .len()
        .checked_mul(width)
        .ok_or_else(|| String::from("Block reshape column count overflowed safe bounds."))?;
    if out_cols > curvebook_doc::MAX_DATA_SETS {
        return Err(format!(
            "Block reshape would create {out_cols} columns ({} blocks × {width}), exceeding the maximum of {} columns; increase Values/Row or Rows/DataSet.",
            blocks.len(),
            curvebook_doc::MAX_DATA_SETS
        ));
    }
    let out_rows = blocks.iter().map(|b| b.len().div_ceil(width)).max().unwrap_or(0);
    let total_cells = out_rows
        .checked_mul(out_cols)
        .ok_or_else(|| String::from("Block reshape cell count overflowed safe bounds."))?;
    if total_cells > curvebook_doc::MAX_SHEET_CELLS {
        return Err(format!(
            "Block reshape output ({out_rows} × {out_cols} = {total_cells} cells) exceeds the maximum of {} cells.",
            curvebook_doc::MAX_SHEET_CELLS
        ));
    }
    let mut out = vec![vec![Cell::empty(); out_cols]; out_rows];
    for (b_idx, block) in blocks.iter().enumerate() {
        for (r_idx, row_slice) in block.chunks(width).enumerate() {
            for (c_idx, cell) in row_slice.iter().enumerate() {
                if let Some(slot) = out.get_mut(r_idx).and_then(|r| r.get_mut(b_idx * width + c_idx)) {
                    *slot = cell.clone();
                }
            }
        }
    }
    Ok(out)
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

fn unstack_preview(
    grid: &[Vec<Cell>],
    group_col: usize,
    value_col_opt: Option<usize>,
    skip_header_row: bool,
    max_cells: usize,
    preset: &crate::i18n::LocalePreset,
) -> Result<(Vec<Vec<Cell>>, Option<String>), String> {
    if grid.is_empty() {
        return Ok((Vec::new(), None));
    }
    let max_cols = grid.iter().map(Vec::len).max().unwrap_or(0);
    let val_col = resolve_unstack_value_col(group_col, value_col_opt);
    let data_rows = if skip_header_row { grid.get(1..).unwrap_or(&[]) } else { grid };
    let mut grouped: BTreeMap<String, Vec<Cell>> = BTreeMap::new();
    for row in data_rows {
        let key = row.get(group_col).map(|c| format_cell_display(c, preset)).unwrap_or_default();
        if let Some(val) = row.get(val_col) {
            grouped.entry(key).or_default().push(val.clone());
        }
    }
    let warning = if max_cols > 2 {
        Some(format!(
            "Unstack pivots Group C{} and Value C{}; {} other column(s) are omitted from the output.",
            group_col + 1,
            val_col + 1,
            max_cols - 2
        ))
    } else {
        None
    };
    if grouped.is_empty() {
        return Ok((Vec::new(), warning));
    }
    let max_rows = grouped.values().map(Vec::len).max().unwrap_or(0);
    let total_cells = max_rows.saturating_add(1).checked_mul(grouped.len());
    if total_cells.is_none_or(|c| c > max_cells) {
        return Err(format!(
            "Unstack output ({} groups x {} rows) exceeds the safe limit of {max_cells} cells; narrow Row Window or pick a categorical group column.",
            grouped.len(),
            max_rows.saturating_add(1)
        ));
    }
    let headers: Vec<Cell> = grouped.keys().map(|k| Cell { value: CellValue::Text(k.clone()), excluded: false }).collect();
    let mut out = Vec::with_capacity(max_rows + 1);
    out.push(headers);
    for r in 0..max_rows {
        let mut row_cells = Vec::with_capacity(grouped.len());
        for col_vec in grouped.values() {
            row_cells.push(col_vec.get(r).cloned().unwrap_or_else(Cell::empty));
        }
        out.push(row_cells);
    }
    Ok((out, warning))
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
