//! Stage 1 (Source selection, delimited options, and spreadsheet controls) of the import wizard.

use std::borrow::Cow;

use curvebook_doc::LinkBorderColor;
use egui::{CornerRadius, FontId, Pos2, RichText, Sense, Stroke, Ui, Vec2};
use serde_json::json;

use crate::dialogs_canvas::ImportThousandsSeparator;
use crate::egui_shell::form_ctx::FormCtx;
use crate::egui_shell::ui_kit::elided_galley;
use crate::egui_shell::{FrameInspectEntryInput, FrameInspectMeta, Tokens, widgets};
use crate::grid_view::ImportOriginKind;
use crate::i18n::tr;
use crate::import_state::{ImportState, SpreadsheetImportDestination, canonical_encoding_id};
use crate::inspect::ZLayer;
use crate::modal_predicates::ControlEnablement;

use super::super::{ImportModalCtx, ImportWizardPipelineDraft, attach_modal_disabled_tooltip, choice_pill, render_paste_clipboard_button};

/// Bound the inspect metadata value for the delimited source box so large files never copy megabytes per frame (`CB-1177`).
fn bounded_inspect_source_value(text: &str) -> String {
    const MAX_INSPECT_PREFIX_BYTES: usize = 256;
    if text.len() <= MAX_INSPECT_PREFIX_BYTES {
        return text.to_owned();
    }
    let mut end = MAX_INSPECT_PREFIX_BYTES;
    while !text.is_char_boundary(end) && end > 0 {
        end -= 1;
    }
    format!("{}… ({} bytes)", text.get(..end).unwrap_or(""), text.len())
}

pub(super) fn render_step_source(ui: &mut Ui, cx: &mut ImportModalCtx<'_, '_>, avail_w: f32) {
    let app = cx.app;
    let tokens = cx.tokens;
    let state = &mut cx.state.wizard;
    let wiz = &mut cx.wiz;
    let meta = &mut *cx.meta;
    let intents = &mut *cx.intents;
    let mut dirty = false;

    FormCtx::modal(ui, tokens, &mut FrameInspectMeta::default())
        .strong_label_with_tooltip(tr(tokens.locale, "import.wizard.origin_heading"), tr(tokens.locale, "tooltip.import.wizard.origin"));
    ui.horizontal_wrapped(|row| {
        for (kind, wid, label) in [
            (ImportOriginKind::Clipboard, "import_paste.source.clipboard", "Clipboard"),
            (ImportOriginKind::InternalDataSheet, "import_paste.source.internal_data", "Internal Data Sheet"),
            (ImportOriginKind::InternalResultSheet, "import_paste.source.internal_result", "Result Sheet"),
        ] {
            let active = wiz.origin_kind == kind;
            let r = choice_pill(row, tokens, label, active, true);
            FormCtx::modal(row, tokens, meta).record_modal(&r, wid, "radio", label, Some(active.to_string()), true);
            if r.clicked() && wiz.origin_kind != kind {
                let prev_kind = wiz.origin_kind;
                match prev_kind {
                    ImportOriginKind::Clipboard | ImportOriginKind::ExternalDelimitedFile => {
                        state.saved_clipboard_header_rows = Some((wiz.header_rows, wiz.header_rows_chosen));
                    }
                    ImportOriginKind::InternalDataSheet => {
                        state.saved_internal_data_source.clone_from(&wiz.source_sheet_id);
                    }
                    ImportOriginKind::InternalResultSheet => {
                        state.saved_internal_result_source = Some((wiz.source_sheet_id.clone(), wiz.source_tab_id.clone()));
                    }
                    ImportOriginKind::XlsxWorkbook | ImportOriginKind::Reshape => {}
                }
                let w = wiz.to_mut();
                w.origin_kind = kind;
                if matches!(kind, ImportOriginKind::InternalDataSheet | ImportOriginKind::InternalResultSheet) {
                    w.set_header_rows(0);
                    w.header_rows_chosen = false;
                } else if let Some((saved_hr, saved_chosen)) = state.saved_clipboard_header_rows {
                    w.set_header_rows(saved_hr);
                    w.header_rows_chosen = saved_chosen;
                } else {
                    w.redetect_header_rows();
                }
                if kind == ImportOriginKind::InternalDataSheet {
                    if let Some(saved_id) = state.saved_internal_data_source.as_ref().filter(|id| app.document().data_sheet(id).is_some()) {
                        w.source_sheet_id = Some(saved_id.clone());
                        w.source_tab_id = None;
                    } else if w.source_sheet_id.as_ref().is_none_or(|id| app.document().data_sheet(id).is_none()) {
                        w.source_sheet_id = app.document().data_sheets.first().map(|d| d.id.clone());
                        w.source_tab_id = None;
                    }
                } else if kind == ImportOriginKind::InternalResultSheet {
                    if let Some((Some(saved_id), saved_tab)) = state.saved_internal_result_source.as_ref()
                        && app.document().result_sheet(saved_id).is_some()
                    {
                        w.source_sheet_id = Some(saved_id.clone());
                        w.source_tab_id.clone_from(saved_tab);
                    } else if w.source_sheet_id.as_ref().is_none_or(|id| app.document().result_sheet(id).is_none()) {
                        let first_rs =
                            app.document().result_sheets.iter().find(|rs| rs.analyzable_data.is_some() || rs.tabs.iter().any(|t| !t.rows.is_empty()));
                        w.source_sheet_id = first_rs.map(|rs| rs.id.clone());
                        w.source_tab_id =
                            first_rs.and_then(|rs| if rs.analyzable_data.is_some() { None } else { rs.tabs.first().map(|t| t.id.clone()) });
                    }
                }
                dirty = true;
            }
        }
    });
    ui.label(RichText::new("To import .xlsx, .csv, .tsv, .pzfx, or .prism files, use File › Import.").small().color(tokens.text_muted));

    ui.horizontal(|row| {
        let can_link = !matches!(wiz.origin_kind, ImportOriginKind::Clipboard | ImportOriginKind::XlsxWorkbook);
        let live_link = wiz.is_live_link;
        let link_en = if can_link {
            ControlEnablement::enabled()
        } else {
            ControlEnablement::disabled("Live link requires an internal data or result sheet source.")
        };
        if FormCtx::modal(row, tokens, meta).modal_checkbox_with_tooltip(
            "import_paste.opt.live_link",
            "Maintain Live Link (Provenance Badge)",
            live_link,
            &link_en,
            tr(tokens.locale, "tooltip.import.wizard.live_link"),
        ) {
            wiz.to_mut().is_live_link = !live_link;
            dirty = true;
        }
        if let Some(col) = wiz.preview_border_color(Some(app.document())) {
            let missing_internal = match wiz.origin_kind {
                ImportOriginKind::InternalDataSheet => wiz.source_sheet_id.as_ref().is_none_or(|id| app.document().data_sheet(id).is_none()),
                ImportOriginKind::InternalResultSheet => wiz.source_sheet_id.as_ref().is_none_or(|id| app.document().result_sheet(id).is_none()),
                _ => false,
            };
            let (badge_c, status_lbl) = if missing_internal {
                (tokens.link_red, "Link source: Broken link (missing sheet)")
            } else {
                match col {
                    LinkBorderColor::Green => (tokens.link_green, "Link source: Analyzable result sheet (green)"),
                    LinkBorderColor::Red => (tokens.link_red, "Link source: Terminal result sheet (red)"),
                    LinkBorderColor::Blue => (tokens.text_primary, "Link source: Data sheet (blue)"),
                    LinkBorderColor::Charcoal => (tokens.text_muted, "Link source: External file (charcoal)"),
                }
            };
            row.label(RichText::new(status_lbl).color(badge_c).strong());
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
            let path_lbl = tr(tokens.locale, "import.wizard.external_file_path");
            let ak_path = path_lbl.to_owned();
            pr.widget_info(move || egui::WidgetInfo::labeled(egui::Role::TextInput, external_paths_allowed, ak_path.clone()));
            let path_reason = (!external_paths_allowed).then(|| tr(tokens.locale, "tooltip.import.disabled.external_paths_blocked"));
            if let Some(reason) = path_reason {
                attach_modal_disabled_tooltip(&pr, tokens, path_lbl, reason);
            }
            FormCtx::modal(row, tokens, meta).record_modal_entry(
                &pr,
                FrameInspectEntryInput {
                    disabled_reason: path_reason,
                    ..FrameInspectEntryInput::modal(
                        "import_paste.input.path",
                        "textbox",
                        "External File Path",
                        Some(file_path_draft.clone()),
                        external_paths_allowed,
                    )
                },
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
                let rs_reason = (!eligible).then(|| tr(tokens.locale, "tooltip.import.disabled.empty_result_sheet"));
                let sr = choice_pill(row, tokens, rs.title(), sel, eligible);
                if let Some(reason) = rs_reason {
                    attach_modal_disabled_tooltip(&sr, tokens, rs.title(), reason);
                }
                FormCtx::modal(row, tokens, meta).record_modal_entry(
                    &sr,
                    FrameInspectEntryInput {
                        disabled_reason: rs_reason,
                        ..FrameInspectEntryInput::modal(
                            &format!("import_paste.source_sheet.{}", rs.id.as_str()),
                            "radio",
                            rs.title(),
                            Some(sel.to_string()),
                            eligible,
                        )
                    },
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
                    let has_rows = !tab.rows.is_empty();
                    let tab_reason = (!has_rows).then(|| tr(tokens.locale, "tooltip.import.disabled.empty_result_tab"));
                    let tr_btn = choice_pill(row, tokens, &tab.title, sel, has_rows);
                    if let Some(reason) = tab_reason {
                        attach_modal_disabled_tooltip(&tr_btn, tokens, &tab.title, reason);
                    }
                    FormCtx::modal(row, tokens, meta).record_modal_entry(
                        &tr_btn,
                        FrameInspectEntryInput {
                            disabled_reason: tab_reason,
                            ..FrameInspectEntryInput::modal(
                                &format!("import_paste.source_tab.{}", tab.id),
                                "radio",
                                &tab.title,
                                Some(sel.to_string()),
                                has_rows,
                            )
                        },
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
        let large_readonly = wiz.raw_text.len() > super::super::LARGE_SOURCE_EDIT_THRESHOLD_BYTES;
        if large_readonly {
            let size_kib = wiz.raw_text.len() / 1024;
            let preview_lines: Vec<&str> = wiz.raw_text.lines().take(2000).collect();
            let line_count = preview_lines.len();
            ui.label(
                RichText::new(format!("Source too large to edit inline ({size_kib} KiB) — showing read-only preview of first {line_count} lines."))
                    .small()
                    .color(tokens.text_muted),
            );
            let row_h = ui.text_style_height(&egui::TextStyle::Monospace).max(16.0);
            let frame_resp = egui::Frame::NONE
                .fill(tokens.surface_bg)
                .stroke(Stroke::new(1.0, tokens.border))
                .corner_radius(egui::CornerRadius::same(tokens.metrics.radius_sm))
                .inner_margin(egui::Margin::symmetric(6, 4))
                .show(ui, |ui| {
                    ui.set_width((avail_w - 20.0).max(200.0));
                    egui::ScrollArea::vertical()
                        .id_salt("import_wizard_large_source_preview")
                        .max_height(110.0)
                        .auto_shrink([false, false])
                        .show_rows(ui, row_h, line_count, |ui, range| {
                            for line in &preview_lines[range] {
                                let clipped = if line.len() > 256 {
                                    let mut end = 256;
                                    while !line.is_char_boundary(end) && end > 0 {
                                        end -= 1;
                                    }
                                    line.get(..end).unwrap_or("")
                                } else {
                                    *line
                                };
                                ui.add(egui::Label::new(RichText::new(clipped).monospace().small().color(tokens.text_primary)).truncate());
                            }
                        });
                })
                .response;
            FormCtx::modal(ui, tokens, meta).record_modal(
                &frame_resp,
                "import_paste.input.csv",
                "textbox",
                "Delimited Source Data",
                Some(bounded_inspect_source_value(&wiz.raw_text)),
                false,
            );
        } else {
            let tr_edit = crate::egui_shell::ui_kit::input_border_scope(ui, tokens, |ui| {
                ui.add(
                    crate::egui_shell::ui_kit::multiline_text_edit(&mut state.raw_source_draft)
                        .hint_text(tr(tokens.locale, "import.paste.rows_hint"))
                        .desired_rows(5)
                        .desired_width((avail_w - 20.0).max(200.0)),
                )
            });
            tr_edit.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, true, "Delimited Source Data"));
            FormCtx::modal(ui, tokens, meta).record_modal(
                &tr_edit,
                "import_paste.input.csv",
                "textbox",
                "Delimited Source Data",
                Some(bounded_inspect_source_value(&state.raw_source_draft)),
                true,
            );
            if tr_edit.changed() {
                let w = wiz.to_mut();
                w.raw_text = state.raw_source_draft.clone();
                w.redetect_pasted_or_typed_format();
                dirty = true;
            }
        }

        ui.add_space(6.0);
        ui.horizontal_wrapped(|row| {
            FormCtx::modal(row, tokens, &mut FrameInspectMeta::default())
                .label_with_tooltip(tr(tokens.locale, "import_preview.delimiter"), tr(tokens.locale, "tooltip.import.wizard.delimiter"));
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
                    wiz.to_mut().choose_delimiter(delim);
                    dirty = true;
                }
            }

            row.separator();
            FormCtx::modal(row, tokens, &mut FrameInspectMeta::default())
                .label_with_tooltip(tr(tokens.locale, "import.wizard.decimal"), tr(tokens.locale, "tooltip.import.wizard.decimal"));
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
                    wiz.to_mut().choose_decimal_separator(dec);
                    dirty = true;
                }
            }
        });

        ui.add_space(4.0);
        ui.horizontal_wrapped(|row| {
            if render_thousands_separator_selector(row, wiz, tokens, meta) {
                dirty = true;
            }
        });

        ui.add_space(4.0);
        ui.horizontal_wrapped(|row| {
            let hdr = wiz.has_header_row();
            if FormCtx::modal(row, tokens, meta).modal_checkbox_with_tooltip(
                "import_paste.opt.propagate_headers",
                "First row contains column titles",
                hdr,
                &ControlEnablement::enabled(),
                tr(tokens.locale, "tooltip.import.wizard.propagate_headers"),
            ) {
                if hdr {
                    state.saved_nonzero_header_rows = Some(wiz.header_rows.max(1));
                    wiz.to_mut().choose_header_rows(0);
                } else {
                    let restore = state.saved_nonzero_header_rows.filter(|&n| n >= 1).unwrap_or(1);
                    wiz.to_mut().choose_header_rows(restore);
                }
                dirty = true;
            }
            if render_header_rows_selector(row, wiz, state, tokens, meta) {
                dirty = true;
            }
            FormCtx::modal(row, tokens, &mut FrameInspectMeta::default())
                .label_with_tooltip(tr(tokens.locale, "import.wizard.encoding"), tr(tokens.locale, "tooltip.import.wizard.encoding"));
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
                    wiz.to_mut().encoding = enc_id.to_owned();
                    state.encoding_name = enc_lbl.to_owned();
                    dirty = true;
                }
            }
            FormCtx::modal(row, tokens, &mut FrameInspectMeta::default()).label_with_tooltip(
                tr(tokens.locale, "import.wizard.missing_sentinels"),
                tr(tokens.locale, "tooltip.import.wizard.missing_sentinels"),
            );
            let mr = crate::egui_shell::ui_kit::input_border_scope(row, tokens, |ui| {
                ui.add(crate::egui_shell::ui_kit::singleline_text_edit(&mut state.missing_tokens_draft).hint_text("NA, NaN, .").desired_width(110.0))
            });
            mr.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, true, "Missing Sentinels"));
            FormCtx::modal(row, tokens, meta).record_modal(
                &mr,
                "import_paste.input.missing_tokens",
                "textbox",
                "Missing Sentinels",
                Some(state.missing_tokens_draft.clone()),
                true,
            );
            if mr.changed() {
                wiz.to_mut().filter.missing_sentinels = super::steps::parse_missing_sentinels(&state.missing_tokens_draft);
                state.preset_saved_feedback = false;
                dirty = true;
            }
            FormCtx::modal(row, tokens, &mut FrameInspectMeta::default()).label_with_tooltip(
                "Excluded:",
                "Comma-separated unquoted tokens imported with excluded = true while preserving numeric values or verbatim text (must not overlap Missing Sentinels).",
            );
            let exr = crate::egui_shell::ui_kit::input_border_scope(row, tokens, |ui| {
                ui.add(
                    crate::egui_shell::ui_kit::singleline_text_edit(&mut state.excluded_tokens_draft)
                        .hint_text("BAD, QC_FAIL")
                        .desired_width(110.0),
                )
            });
            exr.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, true, "Excluded Sentinels"));
            FormCtx::modal(row, tokens, meta).record_modal(
                &exr,
                "import_paste.input.excluded_tokens",
                "textbox",
                "Excluded Sentinels",
                Some(state.excluded_tokens_draft.clone()),
                true,
            );
            if exr.changed() {
                wiz.to_mut().filter.excluded_sentinels = super::steps::parse_missing_sentinels(&state.excluded_tokens_draft);
                state.preset_saved_feedback = false;
                dirty = true;
            }
        });
    }

    let sentinel_conflicts = curvebook_doc::find_conflicting_sentinels(
        &super::steps::parse_missing_sentinels(&state.missing_tokens_draft),
        &super::steps::parse_missing_sentinels(&state.excluded_tokens_draft),
    );
    if !sentinel_conflicts.is_empty() {
        state.parse_error = Some(format!("Conflicting missing and excluded sentinel token(s): {}.", sentinel_conflicts.join(", ")));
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

fn render_thousands_separator_selector(row: &mut Ui, wiz: &mut Cow<'_, ImportState>, tokens: &Tokens, meta: &mut FrameInspectMeta) -> bool {
    let locale = tokens.locale;
    let label = tr(locale, "import.wizard.thousands");
    FormCtx::modal(row, tokens, &mut FrameInspectMeta::default()).label_with_tooltip(label, tr(locale, "tooltip.import.wizard.thousands"));
    let current = wiz.thousands_separator;
    let current_lbl = tr(locale, current.label_key());
    let dec_sep = wiz.decimal_separator;
    let conflict_reason = tr(locale, "tooltip.import.disabled.thousands_conflict");
    let min_h = tokens.metrics.min_hit_target_pt;
    let width = 124.0_f32;
    let mut picked: Option<ImportThousandsSeparator> = None;
    let dd = widgets::dropdown("import_paste.opt.thousands_sep", RichText::new(current_lbl).size(tokens.metrics.font_ui_small_pt))
        .width(width)
        .height(min_h)
        .emphasized_border(true)
        .accessible_name(format!("{label}: {current_lbl}"))
        .show_ui(row, |popup_ui| {
            let row_w = popup_ui.available_width().max(width - 8.0);
            let row_font = FontId::proportional(tokens.metrics.font_ui_small_pt);
            for opt in ImportThousandsSeparator::ALL {
                let opt_lbl = tr(locale, opt.label_key());
                let is_selected = current == opt;
                let conflicts = opt.conflicts_with_decimal(dec_sep);
                let enabled = !conflicts;
                let (row_rect, row_resp) =
                    popup_ui.allocate_exact_size(Vec2::new(row_w, min_h), if enabled { Sense::click() } else { Sense::hover() });
                if enabled {
                    widgets::paint_hover_row(
                        popup_ui,
                        row_rect,
                        CornerRadius::same(tokens.metrics.radius_md),
                        row_resp.hovered(),
                        is_selected,
                        tokens,
                    );
                }
                let fg = if !enabled {
                    tokens.text_disabled
                } else if is_selected {
                    tokens.selected_accent_text()
                } else {
                    tokens.text_primary
                };
                let pad_x = tokens.metrics.space_md;
                let text_x = row_rect.left() + pad_x;
                let lbl_max_w = (row_rect.right() - pad_x - text_x).max(20.0);
                let (lbl_galley, elided) = elided_galley(popup_ui.painter(), opt_lbl, row_font.clone(), fg, lbl_max_w, false);
                popup_ui.painter().with_clip_rect(row_rect.shrink(tokens.metrics.space_xxs)).galley(
                    Pos2::new(text_x, row_rect.center().y - lbl_galley.size().y * 0.5),
                    lbl_galley,
                    fg,
                );
                let a11y_item = opt_lbl.to_owned();
                row_resp.widget_info(move || egui::WidgetInfo::selected(egui::Role::MenuItem, enabled, is_selected, a11y_item.clone()));
                let disabled_reason = conflicts.then_some(conflict_reason);
                if let Some(reason) = disabled_reason {
                    attach_modal_disabled_tooltip(&row_resp, tokens, opt_lbl, reason);
                }
                meta.record_response(
                    popup_ui,
                    &row_resp,
                    FrameInspectEntryInput {
                        widget_id: &format!("import_paste.opt.thousands_sep.{}", opt.slug()),
                        role: "menuitem",
                        label: opt_lbl,
                        command_id: None,
                        value: Some(json!(is_selected)),
                        enabled,
                        disabled_reason,
                        z_layer: ZLayer::ModalDropdown,
                        ellipsized: elided,
                        full_label: elided.then_some(opt_lbl),
                    },
                );
                if enabled && row_resp.clicked() {
                    picked = Some(opt);
                    popup_ui.close();
                }
            }
        });
    FormCtx::modal(row, tokens, meta).record_modal(
        &dd.response,
        "import_paste.opt.thousands_sep",
        "combobox",
        label,
        Some(current_lbl.to_owned()),
        true,
    );
    if let Some(next) = picked
        && next != current
    {
        return wiz.to_mut().choose_thousands_separator(next);
    }
    false
}

fn render_header_rows_selector(
    row: &mut Ui,
    wiz: &mut Cow<'_, ImportState>,
    state: &mut ImportWizardPipelineDraft,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
) -> bool {
    let mut dirty = false;
    FormCtx::modal(row, tokens, &mut FrameInspectMeta::default())
        .label_with_tooltip(tr(tokens.locale, "import_preview.headers"), tr(tokens.locale, "tooltip.import.wizard.header_rows"));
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
            if n == 0 && wiz.header_rows >= 1 {
                state.saved_nonzero_header_rows = Some(wiz.header_rows);
            } else if n >= 1 {
                state.saved_nonzero_header_rows = Some(n);
            }
            wiz.to_mut().choose_header_rows(n);
            dirty = true;
        }
    }
    dirty
}

fn validate_and_load_xlsx_path(wiz: &mut ImportState, path_policy: &curvebook_engine::ExternalPathPolicy) {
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
    wiz: &mut Cow<'_, ImportState>,
    state: &mut ImportWizardPipelineDraft,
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
        let xlsx_lbl = tr(locale, "import.wizard.xlsx_workbook_path");
        let ak_xlsx = xlsx_lbl.to_owned();
        pr.widget_info(move || egui::WidgetInfo::labeled(egui::Role::TextInput, external_paths_allowed, ak_xlsx.clone()));
        let path_reason = (!external_paths_allowed).then(|| tr(locale, "tooltip.import.disabled.external_paths_blocked"));
        if let Some(reason) = path_reason {
            attach_modal_disabled_tooltip(&pr, tokens, xlsx_lbl, reason);
        }
        FormCtx::modal(row, tokens, meta).record_modal_entry(
            &pr,
            FrameInspectEntryInput {
                disabled_reason: path_reason,
                ..FrameInspectEntryInput::modal(
                    "import_paste.input.path",
                    "textbox",
                    "XLSX Workbook Path",
                    Some(path_draft.clone()),
                    external_paths_allowed,
                )
            },
        );
        if pr.changed() {
            let w = wiz.to_mut();
            w.file_path = path_draft;
            w.load_error = None;
            dirty = true;
        }
        let load_enabled = external_paths_allowed && !wiz.file_path.trim().is_empty();
        let load_reason = (!load_enabled).then(|| {
            if !external_paths_allowed {
                tr(locale, "tooltip.import.disabled.external_paths_blocked")
            } else {
                tr(locale, "tooltip.import.disabled.load_xlsx_path")
            }
        });
        let load_label = tr(locale, "import.xlsx.load_sheets");
        let load_btn = row.add_enabled(
            load_enabled,
            crate::egui_shell::ui_kit::egui_button(row, load_label, crate::egui_shell::ui_kit::ButtonRole::Secondary, false),
        );
        if let Some(reason) = load_reason {
            attach_modal_disabled_tooltip(&load_btn, tokens, load_label, reason);
        }
        FormCtx::modal(row, tokens, meta).record_modal_entry(
            &load_btn,
            FrameInspectEntryInput {
                disabled_reason: load_reason,
                ..FrameInspectEntryInput::modal("import_wizard.xlsx.load_path", "button", load_label, None, load_enabled)
            },
        );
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
        if render_header_rows_selector(row, wiz, state, tokens, meta) {
            dirty = true;
        }
        row.separator();
        let has_row_titles = wiz.has_row_titles;
        if FormCtx::modal(row, tokens, meta).modal_checkbox_with_tooltip(
            "import_wizard.xlsx.row_titles",
            "First col is row titles",
            has_row_titles,
            &ControlEnablement::enabled(),
            tr(locale, "tooltip.import.wizard.row_titles"),
        ) {
            wiz.to_mut().has_row_titles = !has_row_titles;
            dirty = true;
        }
        let merge = wiz.destination == SpreadsheetImportDestination::AddToCurrentProject;
        if FormCtx::modal(row, tokens, meta).modal_checkbox_with_tooltip(
            "import_wizard.xlsx.merge",
            "Merge into current project",
            merge,
            &ControlEnablement::enabled(),
            tr(locale, "tooltip.import.wizard.xlsx_merge"),
        ) {
            wiz.to_mut().destination =
                if !merge { SpreadsheetImportDestination::AddToCurrentProject } else { SpreadsheetImportDestination::OpenAsNewProject };
            dirty = true;
        }
    });

    ui.horizontal_wrapped(|row| {
        FormCtx::modal(row, tokens, &mut FrameInspectMeta::default())
            .label_with_tooltip(tr(locale, "import.xlsx.cell_range"), tr(tokens.locale, "tooltip.import.wizard.xlsx_cell_range"));
        let mut cell_range_draft = wiz.cell_range.clone();
        let cr = crate::egui_shell::ui_kit::input_border_scope(row, tokens, |ui| {
            ui.add(crate::egui_shell::ui_kit::singleline_text_edit(&mut cell_range_draft).hint_text("B4:M11").desired_width(104.0))
        });
        let cr_lbl = tr(locale, "import.xlsx.cell_range");
        let ak_cr = cr_lbl.to_owned();
        cr.widget_info(move || egui::WidgetInfo::labeled(egui::Role::TextInput, true, ak_cr.clone()));
        FormCtx::modal(row, tokens, meta).record_modal(&cr, "import_wizard.xlsx.cell_range", "textbox", cr_lbl, Some(cell_range_draft.clone()), true);
        if cr.changed() {
            let w = wiz.to_mut();
            w.cell_range = cell_range_draft;
            w.load_error = None;
            dirty = true;
        }

        FormCtx::modal(row, tokens, &mut FrameInspectMeta::default())
            .label_with_tooltip(tr(locale, "import.xlsx.skip_rows"), tr(tokens.locale, "tooltip.import.wizard.xlsx_skip_rows"));
        let sr = crate::egui_shell::ui_kit::input_border_scope(row, tokens, |ui| {
            ui.add(crate::egui_shell::ui_kit::singleline_text_edit(&mut state.xlsx_skip_rows_draft).hint_text("0").desired_width(56.0))
        });
        let sr_lbl = tr(locale, "import.xlsx.skip_rows");
        let ak_sr = sr_lbl.to_owned();
        sr.widget_info(move || egui::WidgetInfo::labeled(egui::Role::TextInput, true, ak_sr.clone()));
        FormCtx::modal(row, tokens, meta).record_modal(
            &sr,
            "import_wizard.xlsx.skip_rows",
            "textbox",
            sr_lbl,
            Some(state.xlsx_skip_rows_draft.clone()),
            true,
        );
        if sr.changed() {
            wiz.to_mut().skip_rows = state.xlsx_skip_rows_draft.trim().parse::<usize>().unwrap_or(0);
            dirty = true;
        }

        let fill_merged = wiz.reshape.fill_merged_cells;
        if FormCtx::modal(row, tokens, meta).modal_checkbox_with_tooltip(
            "import_wizard.xlsx.fill_merged_cells",
            tr(locale, "import.xlsx.fill_merged"),
            fill_merged,
            &ControlEnablement::enabled(),
            tr(locale, "tooltip.import.wizard.fill_merged"),
        ) {
            wiz.to_mut().reshape.fill_merged_cells = !fill_merged;
            dirty = true;
        }
    });

    ui.horizontal_wrapped(|row| {
        let count = wiz.xlsx_sheets.len();
        let selected_count = wiz.xlsx_sheets.iter().filter(|s| s.selected).count();
        row.label(RichText::new(format!("Worksheets ({selected_count}/{count} selected):")).strong());
        let no_sheets_reason = (count == 0).then(|| tr(locale, "tooltip.import.disabled.no_xlsx_sheets"));
        let all_label = tr(locale, "gallery.select_all");
        let none_label = tr(locale, "import.xlsx.deselect_all");
        let all_btn = row
            .add_enabled(count > 0, crate::egui_shell::ui_kit::egui_button(row, all_label, crate::egui_shell::ui_kit::ButtonRole::Secondary, false));
        if let Some(reason) = no_sheets_reason {
            attach_modal_disabled_tooltip(&all_btn, tokens, all_label, reason);
        }
        FormCtx::modal(row, tokens, meta).record_modal_entry(
            &all_btn,
            FrameInspectEntryInput {
                disabled_reason: no_sheets_reason,
                ..FrameInspectEntryInput::modal("import_wizard.xlsx.select_all", "button", all_label, None, count > 0)
            },
        );
        if all_btn.clicked() && count > 0 {
            for s in &mut wiz.to_mut().xlsx_sheets {
                s.selected = true;
            }
            dirty = true;
        }
        let none_btn = row
            .add_enabled(count > 0, crate::egui_shell::ui_kit::egui_button(row, none_label, crate::egui_shell::ui_kit::ButtonRole::Secondary, false));
        if let Some(reason) = no_sheets_reason {
            attach_modal_disabled_tooltip(&none_btn, tokens, none_label, reason);
        }
        FormCtx::modal(row, tokens, meta).record_modal_entry(
            &none_btn,
            FrameInspectEntryInput {
                disabled_reason: no_sheets_reason,
                ..FrameInspectEntryInput::modal("import_wizard.xlsx.select_none", "button", none_label, None, count > 0)
            },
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
                let sel = sheet.selected;
                if FormCtx::modal(list, tokens, meta).modal_checkbox(
                    &format!("import_wizard.xlsx_sheet.{pos}"),
                    &label,
                    sel,
                    &ControlEnablement::enabled(),
                ) {
                    toggled = Some((pos, !sel));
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
