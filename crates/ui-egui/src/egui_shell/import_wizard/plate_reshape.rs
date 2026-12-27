//! `ImportReshape` modal body (96/384-Well Plate Map & Tidy Long Pivot) and default plate role templates.

use curvebook_doc::TableKind;
use curvebook_math::SafeClamp;
use egui::Ui;
use serde_json::{Value, json};

use crate::egui_shell::form_ctx::FormCtx;
use crate::egui_shell::{FrameInspectMeta, PendingUiIntents, UiIntent};
use crate::grid_view::{ImportReshapeMode, ImportReshapeState};
use crate::i18n::tr;
use crate::modal_predicates::ControlEnablement;

use super::{ImportModalCtx, attach_modal_tooltip, choice_pill, render_paste_clipboard_button};

fn update_import_reshape(ir: &ImportReshapeState, intents: &mut PendingUiIntents, mutate: impl FnOnce(&mut ImportReshapeState)) {
    let mut next = ir.clone();
    mutate(&mut next);
    intents.push(UiIntent::UpdateImportReshapeState(Box::new(next)));
}

pub(super) fn render_import_reshape_body(ui: &mut Ui, cx: &mut ImportModalCtx<'_, '_>, avail_w: f32, body_h: f32) {
    let app = cx.app;
    let tokens = cx.tokens;
    let state = &mut *cx.state;
    let meta = &mut *cx.meta;
    let intents = &mut *cx.intents;
    let ir = &app.grid.import_reshape;
    egui::ScrollArea::vertical().id_salt("import_reshape_scroll").max_width(avail_w).max_height(body_h).auto_shrink([false, false]).show(
        ui,
        |body| {
            body.set_max_width((avail_w - 18.0).max(200.0));
            body.horizontal_wrapped(|row| {
                for (mode, wid, lbl_key) in [
                    (ImportReshapeMode::Plate96, "import_paste.source.plate96", "import.reshape.mode.plate96"),
                    (ImportReshapeMode::Plate384, "import_paste.source.plate384", "import.reshape.mode.plate384"),
                    (ImportReshapeMode::TidyLongPivot, "import_paste.source.tidy", "import.reshape.mode.tidy"),
                ] {
                    let lbl = tr(tokens.locale, lbl_key);
                    let r = choice_pill(row, tokens, lbl, ir.mode == mode, true);
                    attach_modal_tooltip(&r, tokens, lbl, "tooltip.import.reshape.mode");
                    FormCtx::modal(row, tokens, meta).record_modal(&r, wid, "radio", lbl, Some((ir.mode == mode).to_string()), true);
                    if r.clicked() {
                        update_import_reshape(ir, intents, |n| n.mode = mode);
                    }
                }
            });

            body.add_space(4.0);
            body.horizontal_wrapped(|row| {
                FormCtx::modal(row, tokens, &mut FrameInspectMeta::default())
                    .label_with_tooltip(tr(tokens.locale, "import.reshape.target_kind"), tr(tokens.locale, "tooltip.import.reshape.target_kind"));
                for (kind, wid, lbl) in [
                    (TableKind::Xy, "import_paste.target.xy", "XY"),
                    (TableKind::Column, "import_paste.target.column", "Column"),
                    (TableKind::Grouped, "import_paste.target.grouped", "Grouped"),
                    (TableKind::MultipleVariables, "import_paste.target.multiple_variables", "Multiple Variables"),
                ] {
                    let selected = ir.target_kind == kind;
                    let kr = choice_pill(row, tokens, lbl, selected, true);
                    FormCtx::modal(row, tokens, meta).record_modal(&kr, wid, "radio", lbl, Some(selected.to_string()), true);
                    if kr.clicked() {
                        update_import_reshape(ir, intents, |n| n.target_kind = kind);
                    }
                }
            });

            body.add_space(6.0);
            body.horizontal_wrapped(|row| {
                row.label("Table Title:");
                let title_id = egui::Id::unique("import_paste.input.title");
                if !row.ctx().memory(|m| m.has_focus(title_id)) && state.tidy.title_draft != cx.app.grid.import_reshape.title {
                    state.tidy.title_draft = cx.app.grid.import_reshape.title.clone();
                }
                let tr = crate::egui_shell::ui_kit::input_border_scope(row, tokens, |ui| {
                    ui.add(
                        crate::egui_shell::ui_kit::singleline_text_edit(&mut state.tidy.title_draft)
                            .id(title_id)
                            .hint_text("Sheet title")
                            .desired_width(140.0),
                    )
                });
                tr.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, true, "Sheet Title"));
                FormCtx::modal(row, tokens, meta).record_modal(
                    &tr,
                    "import_paste.input.title",
                    "textbox",
                    "Sheet Title",
                    Some(state.tidy.title_draft.clone()),
                    true,
                );
                if tr.changed() {
                    update_import_reshape(ir, intents, |n| n.title = state.tidy.title_draft.clone());
                }
                row.label("X Title:");
                let x_title_id = egui::Id::unique("import_paste.input.x_title");
                if !row.ctx().memory(|m| m.has_focus(x_title_id)) && state.tidy.x_title_draft != cx.app.grid.import_reshape.x_title {
                    state.tidy.x_title_draft = cx.app.grid.import_reshape.x_title.clone();
                }
                let xr = crate::egui_shell::ui_kit::input_border_scope(row, tokens, |ui| {
                    ui.add(
                        crate::egui_shell::ui_kit::singleline_text_edit(&mut state.tidy.x_title_draft)
                            .id(x_title_id)
                            .hint_text("X column title")
                            .desired_width(110.0),
                    )
                });
                xr.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, true, "X Title"));
                FormCtx::modal(row, tokens, meta).record_modal(
                    &xr,
                    "import_paste.input.x_title",
                    "textbox",
                    "X Title",
                    Some(state.tidy.x_title_draft.clone()),
                    true,
                );
                if xr.changed() {
                    update_import_reshape(ir, intents, |n| n.x_title = state.tidy.x_title_draft.clone());
                }
                render_paste_clipboard_button(row, meta, intents);
            });

            body.add_space(6.0);
            let sub_blank = ir.subtract_blank_mean;
            if FormCtx::modal(body, tokens, meta).modal_checkbox_with_tooltip(
                "import.subtract_blank_mean",
                "Subtract blank well mean automatically",
                sub_blank,
                &ControlEnablement::enabled(),
                tr(tokens.locale, "tooltip.import.reshape.subtract_blank"),
            ) {
                let next_sub_blank = !sub_blank;
                let is_384 = ir.mode == ImportReshapeMode::Plate384;
                let expected = if is_384 { 384 } else { 96 };
                update_import_reshape(ir, intents, |n| {
                    n.subtract_blank_mean = next_sub_blank;
                    if n.plate_roles.len() != expected {
                        n.plate_roles = default_plate_roles(is_384, false);
                    }
                    // Keep hand-assigned plate roles intact; warn when blank subtraction is enabled
                    // without any Blank wells marked (`CB-1833`).
                    let has_blank = n.plate_roles.iter().any(|r| r.as_str() == Some("Blank"));
                    if next_sub_blank && !has_blank {
                        n.plate_status_message = Some((
                            crate::import_state::PlateStatusKind::Error,
                            String::from("No Blank wells are assigned — mark blank wells on the Layout tab before importing."),
                        ));
                    } else if !next_sub_blank {
                        n.plate_status_message = None;
                    }
                });
            }

            if ir.mode == ImportReshapeMode::TidyLongPivot {
                body.add_space(4.0);
                body.horizontal_wrapped(|row| {
                    FormCtx::modal(row, tokens, &mut FrameInspectMeta::default())
                        .label_with_tooltip(tr(tokens.locale, "import.reshape.delimiter"), tr(tokens.locale, "tooltip.import.reshape.delimiter"));
                    for (delim, wid, lbl) in [
                        (',', "import_paste.delim.comma", "Comma"),
                        ('\t', "import_paste.delim.tab", "Tab"),
                        (';', "import_paste.delim.semi", "Semicolon"),
                    ] {
                        let sel = ir.tidy_delimiter == delim;
                        let dr = choice_pill(row, tokens, lbl, sel, true);
                        FormCtx::modal(row, tokens, meta).record_modal(&dr, wid, "radio", lbl, Some(sel.to_string()), true);
                        if dr.clicked() {
                            update_import_reshape(ir, intents, |n| n.tidy_delimiter = delim);
                        }
                    }
                });

                body.add_space(4.0);
                body.horizontal_wrapped(|row| {
                    for (field_idx, wid, lbl, hint, draft) in [
                        (0usize, "import_paste.input.x_col", "X Col", "Optional", &mut state.tidy.x_col_draft),
                        (1, "import_paste.input.group_col", "Group Col", "Group", &mut state.tidy.group_col_draft),
                        (2, "import_paste.input.replicate_col", "Replicate Col", "Optional", &mut state.tidy.replicate_col_draft),
                        (3, "import_paste.input.value_col", "Value Col", "Value", &mut state.tidy.value_col_draft),
                        (4, "import_paste.input.excluded_col", "Excluded Col", "Optional", &mut state.tidy.excluded_col_draft),
                    ] {
                        row.label(format!("{lbl}:"));
                        let ed = crate::egui_shell::ui_kit::input_border_scope(row, tokens, |ui| {
                            ui.add(
                                crate::egui_shell::ui_kit::singleline_text_edit(draft).id(egui::Id::unique(wid)).hint_text(hint).desired_width(82.0),
                            )
                        });
                        let ak_lbl = lbl.to_owned();
                        ed.widget_info(move || egui::WidgetInfo::labeled(egui::Role::TextInput, true, ak_lbl.clone()));
                        FormCtx::modal(row, tokens, meta).record_modal(&ed, wid, "textbox", lbl, Some(draft.clone()), true);
                        if ed.changed() {
                            let val = draft.clone();
                            let opt = (!val.trim().is_empty()).then(|| val.trim().to_owned());
                            update_import_reshape(ir, intents, |n| match field_idx {
                                0 => n.x_col = opt,
                                1 => n.group_col = val,
                                2 => n.replicate_col = opt,
                                3 => n.value_col = val,
                                _ => n.excluded_col = opt,
                            });
                        }
                    }
                });

                body.add_space(4.0);
                body.label("Delimited Tidy-Long CSV / TSV:");
                let csv_ed = crate::egui_shell::ui_kit::input_border_scope(body, tokens, |ui| {
                    ui.add(
                        crate::egui_shell::ui_kit::multiline_text_edit(&mut state.tidy.tidy_csv_draft)
                            .id(egui::Id::unique("import_paste.input.csv"))
                            .hint_text("Paste header + tidy-long rows (e.g. Group,Replicate,Value)")
                            .desired_rows(5)
                            .desired_width((avail_w - 28.0).clamp_or_lo(180.0, 560.0)),
                    )
                });
                csv_ed.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, true, "Delimited Tidy-Long CSV"));
                FormCtx::modal(body, tokens, meta).record_modal(
                    &csv_ed,
                    "import_paste.input.csv",
                    "textbox",
                    "Delimited Tidy-Long CSV",
                    Some(state.tidy.tidy_csv_draft.clone()),
                    true,
                );
                if csv_ed.changed() {
                    update_import_reshape(ir, intents, |n| n.tidy_csv = state.tidy.tidy_csv_draft.clone());
                }
            } else {
                crate::egui_shell::plate_editor::render_plate_map_reshape_section(body, app, &mut state.plate, tokens, meta, intents, avail_w);
            }
        },
    );
}

pub(crate) fn default_plate_roles(is_384: bool, blank_row_a: bool) -> Vec<Value> {
    let row_len = if is_384 { 24 } else { 12 };
    let total = if is_384 { 384 } else { 96 };
    (0..total)
        .map(|idx| {
            let r = idx / row_len;
            let c = idx % row_len;
            if blank_row_a && r == 0 {
                Value::String(String::from("Blank"))
            } else {
                #[allow(clippy::cast_precision_loss)]
                let x = (c + 1) as f64;
                json!({ "role": "treatment", "group_name": "Sample", "dilution_x": x, "replicate": r + 1 })
            }
        })
        .collect()
}
