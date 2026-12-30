//! Grids & `.cbplate` I/O subtab and source-sheet discovery helpers for [`super::render_plate_map_reshape_section`].

use curvebook_doc::TableArchetype;
use curvebook_engine::ExternalPathPolicy;
use curvebook_math::SafeClamp;
use egui::{RichText, Ui};
use serde_json::Value;

use crate::UiApp;
use crate::i18n::tr;

use super::super::form_ctx::FormCtx;
use super::super::import_wizard::PlateReshapeDraft;
use super::super::{UiIntent, ui_kit, widgets};
use super::update_ir;

pub(super) fn parse_label_csv(raw: &str) -> Vec<String> {
    raw.split([',', ';', '\n']).map(str::trim).filter(|s| !s.is_empty()).map(ToOwned::to_owned).collect()
}

pub(super) struct PlateSourceCandidate {
    pub(super) id: String,
    pub(super) display: String,
    pub(super) is_mv: bool,
    pub(super) mv_numeric_cols: Vec<String>,
}

pub(super) fn collect_plate_source_candidates(app: &UiApp) -> Vec<PlateSourceCandidate> {
    let doc = app.document();
    let mut out = Vec::new();
    for rs in &doc.result_sheets {
        if let Some(ds) = rs.analyzable_data.as_ref() {
            let (is_mv, mv_cols) = mv_numeric_column_titles(ds);
            let tag = if rs.is_computed_up_to_date() { "Result" } else { "Stale Result" };
            out.push(PlateSourceCandidate {
                id: rs.id.as_str().to_owned(),
                display: format!("[{tag}] {}", rs.title()),
                is_mv,
                mv_numeric_cols: mv_cols,
            });
        }
    }
    for ds in &doc.data_sheets {
        let (is_mv, mv_cols) = mv_numeric_column_titles(ds);
        out.push(PlateSourceCandidate { id: ds.id.as_str().to_owned(), display: format!("[Data] {}", ds.title), is_mv, mv_numeric_cols: mv_cols });
    }
    out
}

pub(super) fn first_eligible_plate_source(app: &UiApp) -> Option<(String, bool)> {
    collect_plate_source_candidates(app).into_iter().next().map(|c| (c.id, c.is_mv))
}

fn mv_numeric_column_titles(ds: &curvebook_doc::DataSheet) -> (bool, Vec<String>) {
    if let TableArchetype::MultipleVariables(mv) = &ds.archetype {
        let preferred = ["Net Area", "Positive Area", "Total Area", "Negative Area"];
        let mut cols: Vec<String> = mv
            .variables
            .iter()
            .filter(|v| !v.title.trim().eq_ignore_ascii_case("Series") && !v.title.trim().eq_ignore_ascii_case("Status"))
            .map(|v| v.title.clone())
            .collect();
        if let Some(pos) = cols.iter().position(|c| preferred.iter().any(|p| p.eq_ignore_ascii_case(c.trim())))
            && let Some(chosen) = cols.try_remove(pos)
        {
            cols.insert(0, chosen);
        }
        (true, cols)
    } else {
        (false, Vec::new())
    }
}

pub(super) fn render_plate_grids_io_subtab(ui: &mut Ui, rcx: &mut super::super::ShellRenderCtx<'_>, state: &mut PlateReshapeDraft, avail_w: f32) {
    let app = rcx.app;
    let tokens = rcx.tokens;
    let meta = &mut *rcx.meta;
    let intents = &mut *rcx.intents;
    let locale = tokens.locale;
    let doc = app.document();
    let ir = &app.grid.import_reshape;

    let external_allowed = !matches!(app.session().path_policy(), ExternalPathPolicy::RejectExternal);
    let external_disabled_reason = (!external_allowed).then_some(tr(locale, "import_preview.err.external_paths_disabled"));

    // Section A: Save / Load .cbplate
    ui.label(RichText::new(tr(locale, "plate.cbplate.section")).strong().color(tokens.text_primary));
    ui.horizontal_wrapped(|row| {
        let path_lbl = tr(locale, "plate.cbplate.path");
        row.label(path_lbl);
        let path_ed = ui_kit::input_border_scope(row, tokens, |ui| {
            ui.add_enabled(
                external_allowed,
                ui_kit::singleline_text_edit(&mut state.cbplate_path_draft)
                    .hint_text("layout.cbplate")
                    .desired_width((avail_w - 280.0).clamp_or_lo(140.0, 340.0)),
            )
        });
        let ak_path = path_lbl.to_owned();
        path_ed.widget_info(move || egui::WidgetInfo::labeled(egui::Role::TextInput, external_allowed, ak_path.clone()));
        if let Some(reason) = external_disabled_reason {
            let _ = ui_kit::show_tooltip_with_mode(
                &path_ed,
                tokens,
                ui_kit::TooltipSpec::new(path_lbl).with_disabled_reason(reason),
                ui_kit::TooltipMode::ModalAlwaysOpen,
            );
        }
        FormCtx::modal(row, tokens, meta).record_modal_entry(
            &path_ed,
            crate::egui_shell::FrameInspectEntryInput::new("import_plate.input.cbplate_path", "textbox", path_lbl)
                .value(Some(Value::String(state.cbplate_path_draft.clone())))
                .enabled(external_allowed)
                .disabled_reason(external_disabled_reason),
        );
        if external_allowed && path_ed.changed() {
            update_ir(ir, intents, |n| n.plate_template_path = state.cbplate_path_draft.clone());
        }
        let mut save_spec = ui_kit::ButtonSpec::new(tr(locale, "plate.btn.save_cbplate")).with_enabled(external_allowed);
        save_spec.disabled_reason = external_disabled_reason;
        let (save_btn, save_clicked) = ui_kit::secondary_button(row, tokens, None, save_spec);
        if let Some(r) = save_btn.as_ref() {
            FormCtx::modal(row, tokens, meta).record_modal_entry(
                r,
                crate::egui_shell::FrameInspectEntryInput::new("import_plate.btn.save_cbplate", "button", tr(locale, "plate.btn.save_cbplate"))
                    .enabled(external_allowed)
                    .disabled_reason(external_disabled_reason),
            );
        }
        if save_clicked && external_allowed {
            intents.push(UiIntent::SavePlateMapFile { path: state.cbplate_path_draft.clone() });
        }
        let mut load_spec = ui_kit::ButtonSpec::new(tr(locale, "plate.btn.load_cbplate")).with_enabled(external_allowed);
        load_spec.disabled_reason = external_disabled_reason;
        let (load_btn, load_clicked) = ui_kit::secondary_button(row, tokens, None, load_spec);
        if let Some(r) = load_btn.as_ref() {
            FormCtx::modal(row, tokens, meta).record_modal_entry(
                r,
                crate::egui_shell::FrameInspectEntryInput::new("import_plate.btn.load_cbplate", "button", tr(locale, "plate.btn.load_cbplate"))
                    .enabled(external_allowed)
                    .disabled_reason(external_disabled_reason),
            );
        }
        if load_clicked && external_allowed {
            intents.push(UiIntent::LoadPlateMapFile { path: state.cbplate_path_draft.clone() });
        }
    });

    ui.add_space(6.0);
    widgets::divider(ui);
    ui.add_space(4.0);

    // Section B: Control label rules (shared by Load Sheet and Paste Grid)
    ui.horizontal_wrapped(|row| {
        let blank_lbl = tr(locale, "plate.blank_labels.label");
        row.label(blank_lbl);
        let b_ed = ui_kit::input_border_scope(row, tokens, |ui| {
            ui.add(ui_kit::singleline_text_edit(&mut state.blank_labels_draft).hint_text("Buffer, Blank").desired_width(140.0))
        });
        let ak_b = blank_lbl.to_owned();
        b_ed.widget_info(move || egui::WidgetInfo::labeled(egui::Role::TextInput, true, ak_b.clone()));
        FormCtx::modal(row, tokens, meta).record_modal(
            &b_ed,
            "import_plate.input.blank_labels",
            "textbox",
            blank_lbl,
            Some(state.blank_labels_draft.clone()),
            true,
        );
        if b_ed.changed() {
            update_ir(ir, intents, |n| n.plate_blank_labels = parse_label_csv(&state.blank_labels_draft));
        }
        let pos_lbl = tr(locale, "plate.pos_ctrl_labels.label");
        row.label(pos_lbl);
        let p_ed = ui_kit::input_border_scope(row, tokens, |ui| {
            ui.add(ui_kit::singleline_text_edit(&mut state.pos_ctrl_labels_draft).hint_text("PosCtrl").desired_width(140.0))
        });
        let ak_p = pos_lbl.to_owned();
        p_ed.widget_info(move || egui::WidgetInfo::labeled(egui::Role::TextInput, true, ak_p.clone()));
        FormCtx::modal(row, tokens, meta).record_modal(
            &p_ed,
            "import_plate.input.pos_ctrl_labels",
            "textbox",
            pos_lbl,
            Some(state.pos_ctrl_labels_draft.clone()),
            true,
        );
        if p_ed.changed() {
            update_ir(ir, intents, |n| n.plate_positive_control_labels = parse_label_csv(&state.pos_ctrl_labels_draft));
        }
    });

    ui.add_space(6.0);
    // Section C: Load Layout / X Sheet into interactive grid
    ui.label(RichText::new(tr(locale, "plate.load_sheet.section")).strong().color(tokens.text_primary));
    let layout_sel_title = state
        .layout_sheet_draft
        .as_deref()
        .and_then(|sid| doc.data_sheet(&curvebook_doc::SheetId::new(sid)).map(|d| d.title.clone()))
        .unwrap_or_else(|| tr(locale, "plate.source_sheet.none").to_owned());
    let xgrid_sel_title = state
        .x_grid_sheet_draft
        .as_deref()
        .and_then(|sid| doc.data_sheet(&curvebook_doc::SheetId::new(sid)).map(|d| d.title.clone()))
        .unwrap_or_else(|| tr(locale, "plate.x_sheet.none").to_owned());

    ui.horizontal_wrapped(|row| {
        row.label(tr(locale, "plate.layout_sheet.label"));
        let l_cb = widgets::dropdown("import_plate.layout_sheet", &layout_sel_title)
            .width(150.0)
            .emphasized_border(true)
            .show_ui(row, |menu| {
                for ds in &doc.data_sheets {
                    let sel = state.layout_sheet_draft.as_deref() == Some(ds.id.as_str());
                    if menu.add(ui_kit::egui_button(menu, &ds.title, ui_kit::ButtonRole::Toggle, sel)).clicked() {
                        state.layout_sheet_draft = Some(ds.id.as_str().to_owned());
                        update_ir(ir, intents, |n| n.plate_layout_sheet_id = Some(ds.id.as_str().to_owned()));
                    }
                }
            })
            .response;
        FormCtx::modal(row, tokens, meta).record_modal(
            &l_cb,
            "import_plate.layout_sheet",
            "combobox",
            tr(locale, "plate.layout_sheet.label"),
            state.layout_sheet_draft.clone(),
            !doc.data_sheets.is_empty(),
        );

        row.label(tr(locale, "plate.x_sheet.label"));
        let x_cb = widgets::dropdown("import_plate.x_grid_sheet", &xgrid_sel_title)
            .width(140.0)
            .emphasized_border(true)
            .show_ui(row, |menu| {
                if menu
                    .add(ui_kit::egui_button(menu, tr(locale, "plate.x_sheet.none"), ui_kit::ButtonRole::Toggle, state.x_grid_sheet_draft.is_none()))
                    .clicked()
                {
                    state.x_grid_sheet_draft = None;
                    update_ir(ir, intents, |n| n.plate_x_grid_sheet_id = None);
                }
                for ds in &doc.data_sheets {
                    let sel = state.x_grid_sheet_draft.as_deref() == Some(ds.id.as_str());
                    if menu.add(ui_kit::egui_button(menu, &ds.title, ui_kit::ButtonRole::Toggle, sel)).clicked() {
                        state.x_grid_sheet_draft = Some(ds.id.as_str().to_owned());
                        update_ir(ir, intents, |n| n.plate_x_grid_sheet_id = Some(ds.id.as_str().to_owned()));
                    }
                }
            })
            .response;
        FormCtx::modal(row, tokens, meta).record_modal(
            &x_cb,
            "import_plate.x_grid_sheet",
            "combobox",
            tr(locale, "plate.x_sheet.label"),
            state.x_grid_sheet_draft.clone(),
            !doc.data_sheets.is_empty(),
        );

        let has_layout = state.layout_sheet_draft.is_some();
        let load_sh_reason = (!has_layout).then_some("Select a layout sheet first");
        let mut load_sh_spec = ui_kit::ButtonSpec::new(tr(locale, "plate.btn.load_sheet")).with_enabled(has_layout);
        load_sh_spec.disabled_reason = load_sh_reason;
        load_sh_spec.z_layer = crate::inspect::ZLayer::ModalDialog;
        load_sh_spec.tooltip_mode = ui_kit::TooltipMode::ModalAlwaysOpen;
        let (load_sh_btn, load_sh_clicked) = ui_kit::secondary_button(row, tokens, None, load_sh_spec);
        if let Some(r) = load_sh_btn.as_ref() {
            FormCtx::modal(row, tokens, meta).record_modal_entry(
                r,
                crate::egui_shell::FrameInspectEntryInput::new("import_plate.btn.load_layout_sheet", "button", tr(locale, "plate.btn.load_sheet"))
                    .enabled(has_layout)
                    .disabled_reason(load_sh_reason),
            );
        }
        if load_sh_clicked && let Some(lsid) = &state.layout_sheet_draft {
            intents.push(UiIntent::LoadPlateLayoutFromSheet {
                layout_sheet_id: curvebook_doc::SheetId::new(lsid.as_str()),
                x_grid_sheet_id: state.x_grid_sheet_draft.as_deref().map(curvebook_doc::SheetId::new),
                blank_labels: parse_label_csv(&state.blank_labels_draft),
                positive_control_labels: parse_label_csv(&state.pos_ctrl_labels_draft),
            });
        }
    });

    ui.add_space(6.0);
    widgets::divider(ui);
    ui.add_space(4.0);

    // Section D: Paste 8x12 / 16x24 Label Grid & optional X Grid
    ui.label(RichText::new(tr(locale, "plate.paste_grids.section")).strong().color(tokens.text_primary));
    let half_w = ((avail_w - 40.0) * 0.5).clamp_or_lo(140.0, 340.0);
    ui.horizontal_top(|cols_ui| {
        cols_ui.vertical(|v| {
            let lg_lbl = tr(locale, "plate.label_grid.label");
            v.label(lg_lbl);
            let lg = ui_kit::input_border_scope(v, tokens, |ui| {
                ui.add(
                    ui_kit::multiline_text_edit(&mut state.label_grid_draft).hint_text("8×12 or 16×24 labels").desired_rows(3).desired_width(half_w),
                )
            });
            let ak_lg = lg_lbl.to_owned();
            lg.widget_info(move || egui::WidgetInfo::labeled(egui::Role::TextInput, true, ak_lg.clone()));
            FormCtx::modal(v, tokens, meta).record_modal(
                &lg,
                "import_plate.input.label_grid",
                "textbox",
                lg_lbl,
                Some(state.label_grid_draft.clone()),
                true,
            );
        });
        cols_ui.vertical(|v| {
            let xg_lbl = tr(locale, "plate.x_grid.label");
            v.label(xg_lbl);
            let xg = ui_kit::input_border_scope(v, tokens, |ui| {
                ui.add(
                    ui_kit::multiline_text_edit(&mut state.x_grid_draft)
                        .hint_text("Optional 8×12 / 16×24 X values")
                        .desired_rows(3)
                        .desired_width(half_w),
                )
            });
            let ak_xg = xg_lbl.to_owned();
            xg.widget_info(move || egui::WidgetInfo::labeled(egui::Role::TextInput, true, ak_xg.clone()));
            FormCtx::modal(v, tokens, meta).record_modal(&xg, "import_plate.input.x_grid", "textbox", xg_lbl, Some(state.x_grid_draft.clone()), true);
        });
    });

    ui.add_space(4.0);
    let can_apply_grids = !state.label_grid_draft.trim().is_empty();
    let apply_grids_reason = (!can_apply_grids).then_some("Paste a well label grid first");
    let mut apply_grids_spec = ui_kit::ButtonSpec::new(tr(locale, "plate.btn.apply_grids")).with_enabled(can_apply_grids);
    apply_grids_spec.disabled_reason = apply_grids_reason;
    apply_grids_spec.z_layer = crate::inspect::ZLayer::ModalDialog;
    apply_grids_spec.tooltip_mode = ui_kit::TooltipMode::ModalAlwaysOpen;
    let (apply_grids_btn, apply_grids_clicked) = ui_kit::secondary_button(ui, tokens, None, apply_grids_spec);
    if let Some(r) = apply_grids_btn.as_ref() {
        FormCtx::modal(ui, tokens, meta).record_modal_entry(
            r,
            crate::egui_shell::FrameInspectEntryInput::new("import_plate.btn.apply_grids", "button", tr(locale, "plate.btn.apply_grids"))
                .enabled(can_apply_grids)
                .disabled_reason(apply_grids_reason),
        );
    }
    if apply_grids_clicked && !state.label_grid_draft.trim().is_empty() {
        intents.push(UiIntent::ApplyPlateGridsText {
            label_grid_text: state.label_grid_draft.clone(),
            x_grid_text: state.x_grid_draft.clone(),
            blank_labels: parse_label_csv(&state.blank_labels_draft),
            positive_control_labels: parse_label_csv(&state.pos_ctrl_labels_draft),
        });
    }
}
