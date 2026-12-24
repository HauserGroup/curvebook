//! Stages 2–5 (Preview, Filter/Unstack, Placement/Reshape, Metadata) and wizard draft sync.

use curvebook_doc::{ColumnEqualsFilter, PlacementMode};
use curvebook_math::SafeClamp;
use egui::{RichText, Ui};

use crate::egui_shell::form_ctx::FormCtx;
use crate::egui_shell::{FrameInspectEntryInput, FrameInspectMeta, widgets};
use crate::grid_view::ImportOriginKind;
use crate::i18n::tr;
use crate::import_state::{ImportState, encoding_display_label, resolve_unstack_value_col};
use crate::modal_predicates::ControlEnablement;

use super::super::{
    ImportModalCtx, ImportWizardPipelineDraft, ImportWizardSavedPreset, WizardBlockReshape, WizardColumnSplitMode, attach_modal_disabled_tooltip,
    attach_modal_tooltip, choice_pill,
};
use super::preview::{prepare_wizard_import_preview_cached, render_preview_grid_table};

pub(super) fn render_step_preview(ui: &mut Ui, cx: &mut ImportModalCtx<'_, '_>) {
    let app = cx.app;
    let tokens = cx.tokens;
    let state = &mut cx.state.wizard;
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

pub(super) fn render_step_filter_unstack(ui: &mut Ui, cx: &mut ImportModalCtx<'_, '_>) {
    let app = cx.app;
    let tokens = cx.tokens;
    let state = &mut cx.state.wizard;
    let wiz = &mut cx.wiz;
    let meta = &mut *cx.meta;
    let mut dirty = false;

    ui.horizontal_wrapped(|row| {
        let parse_ast = wiz.filter.parse_asterisk_exclusions;
        if FormCtx::modal(row, tokens, meta).modal_checkbox_with_tooltip(
            "import_paste.opt.asterisk_excl",
            "Treat * values (e.g. 45.6*) as excluded",
            parse_ast,
            &ControlEnablement::enabled(),
            tr(tokens.locale, "tooltip.import.wizard.asterisk_excl"),
        ) {
            wiz.to_mut().filter.parse_asterisk_exclusions = !parse_ast;
            dirty = true;
        }

        let unstack_on = wiz.filter.unstack_group_column.is_some();
        if FormCtx::modal(row, tokens, meta).modal_checkbox_with_tooltip(
            "import_paste.opt.unstack",
            "Unstack / Pivot by group column",
            unstack_on,
            &ControlEnablement::enabled(),
            tr(tokens.locale, "tooltip.import.wizard.unstack"),
        ) {
            wiz.to_mut().filter.unstack_group_column = if !unstack_on { Some(0) } else { None };
            dirty = true;
        }

        if let Some(gcol) = wiz.filter.unstack_group_column {
            let mut next_gcol = gcol;
            row.label("Group col:");
            let dec_g = choice_pill(row, tokens, "-", false, gcol > 0);
            if gcol == 0 {
                attach_modal_disabled_tooltip(&dec_g, tokens, "-", tr(tokens.locale, "tooltip.import.disabled.group_col_min"));
            }
            if dec_g.clicked() {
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
            let dec_v_reason = (!can_dec_v).then(|| tr(tokens.locale, "tooltip.import.disabled.val_col_min"));
            let dec_v = choice_pill(row, tokens, "-", false, can_dec_v);
            if let Some(reason) = dec_v_reason {
                attach_modal_disabled_tooltip(&dec_v, tokens, "-", reason);
            }
            FormCtx::modal(row, tokens, meta).record_modal_entry(
                &dec_v,
                FrameInspectEntryInput {
                    disabled_reason: dec_v_reason,
                    ..FrameInspectEntryInput::modal("import_paste.unstack.val_dec", "button", "-", None, can_dec_v)
                },
            );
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
    let col_range_reason = (!col_range_enabled).then(|| tr(tokens.locale, "tooltip.import.disabled.col_window_unstack"));
    ui.horizontal_wrapped(|row| {
        FormCtx::modal(row, tokens, &mut FrameInspectMeta::default())
            .label_with_tooltip(tr(tokens.locale, "import.wizard.row_window"), tr(tokens.locale, "tooltip.import.wizard.row_window"));
        let r0 = crate::egui_shell::ui_kit::input_border_scope(row, tokens, |ui| {
            ui.add(crate::egui_shell::ui_kit::singleline_text_edit(&mut state.row_start_draft).hint_text("start").desired_width(48.0))
        });
        r0.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, true, "Row Start"));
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
        r1.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, true, "Row End"));
        FormCtx::modal(row, tokens, meta).record_modal(
            &r1,
            "import_paste.input.row_end",
            "textbox",
            "Row End",
            Some(state.row_end_draft.clone()),
            true,
        );
        if r0.changed() || r1.changed() {
            if let Ok(win) = super::commit::validate_opt_window("Row range", &state.row_start_draft, &state.row_end_draft) {
                wiz.to_mut().filter.row_window = win;
            }
            dirty = true;
        }

        row.separator();
        FormCtx::modal(row, tokens, &mut FrameInspectMeta::default())
            .label_with_tooltip(tr(tokens.locale, "import.wizard.col_window"), tr(tokens.locale, "tooltip.import.wizard.col_window"));
        let c0 = crate::egui_shell::ui_kit::input_border_scope(row, tokens, |ui| {
            ui.add_enabled(
                col_range_enabled,
                crate::egui_shell::ui_kit::singleline_text_edit(&mut state.col_start_draft).hint_text("start").desired_width(48.0),
            )
        });
        let col_start_lbl = tr(tokens.locale, "import.wizard.col_start");
        let ak_c0 = col_start_lbl.to_owned();
        c0.widget_info(move || egui::WidgetInfo::labeled(egui::Role::TextInput, col_range_enabled, ak_c0.clone()));
        if let Some(reason) = col_range_reason {
            attach_modal_disabled_tooltip(&c0, tokens, col_start_lbl, reason);
        }
        FormCtx::modal(row, tokens, meta).record_modal_entry(
            &c0,
            FrameInspectEntryInput {
                disabled_reason: col_range_reason,
                ..FrameInspectEntryInput::modal(
                    "import_paste.input.col_start",
                    "textbox",
                    col_start_lbl,
                    Some(state.col_start_draft.clone()),
                    col_range_enabled,
                )
            },
        );
        let c1 = crate::egui_shell::ui_kit::input_border_scope(row, tokens, |ui| {
            ui.add_enabled(
                col_range_enabled,
                crate::egui_shell::ui_kit::singleline_text_edit(&mut state.col_end_draft).hint_text("end").desired_width(48.0),
            )
        });
        let col_end_lbl = tr(tokens.locale, "import.wizard.col_end");
        let ak_c1 = col_end_lbl.to_owned();
        c1.widget_info(move || egui::WidgetInfo::labeled(egui::Role::TextInput, col_range_enabled, ak_c1.clone()));
        if let Some(reason) = col_range_reason {
            attach_modal_disabled_tooltip(&c1, tokens, col_end_lbl, reason);
        }
        FormCtx::modal(row, tokens, meta).record_modal_entry(
            &c1,
            FrameInspectEntryInput {
                disabled_reason: col_range_reason,
                ..FrameInspectEntryInput::modal(
                    "import_paste.input.col_end",
                    "textbox",
                    col_end_lbl,
                    Some(state.col_end_draft.clone()),
                    col_range_enabled,
                )
            },
        );
        if col_range_enabled && (c0.changed() || c1.changed()) {
            if let Ok(win) = super::commit::validate_opt_window("Column range", &state.col_start_draft, &state.col_end_draft) {
                wiz.to_mut().filter.col_window = win;
            }
            dirty = true;
        }
    });

    ui.add_space(4.0);
    ui.horizontal(|row| {
        FormCtx::modal(row, tokens, &mut FrameInspectMeta::default())
            .label_with_tooltip(tr(tokens.locale, "import.wizard.decimate"), tr(tokens.locale, "tooltip.import.wizard.decimate"));
        let dr = crate::egui_shell::ui_kit::input_border_scope(row, tokens, |ui| {
            ui.add(crate::egui_shell::ui_kit::singleline_text_edit(&mut state.decimate_draft).hint_text("1").desired_width(48.0))
        });
        dr.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, true, "Decimate Every K Rows"));
        FormCtx::modal(row, tokens, meta).record_modal(
            &dr,
            "import_paste.input.decimate",
            "textbox",
            "Decimate Every K Rows",
            Some(state.decimate_draft.clone()),
            true,
        );
        if dr.changed() {
            if let Ok(k) = super::commit::validate_decimate_draft(&state.decimate_draft) {
                wiz.to_mut().filter.decimate_every_k = k;
            }
            dirty = true;
        }
        FormCtx::modal(row, tokens, &mut FrameInspectMeta::default())
            .label_with_tooltip(tr(tokens.locale, "import.wizard.text_filter"), tr(tokens.locale, "tooltip.import.wizard.text_filter"));
        let fr = crate::egui_shell::ui_kit::input_border_scope(row, tokens, |ui| {
            ui.add(crate::egui_shell::ui_kit::singleline_text_edit(&mut state.filter_predicate_draft).hint_text("substring").desired_width(140.0))
        });
        fr.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, true, "Row Filter Pattern"));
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
        FormCtx::modal(row, tokens, &mut FrameInspectMeta::default())
            .label_with_tooltip(tr(locale, "import.col_split.label"), tr(tokens.locale, "tooltip.import.wizard.col_split"));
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
            let split_col_lbl = tr(locale, "import.col_split.col");
            let ak_sc = split_col_lbl.to_owned();
            col_ed.widget_info(move || egui::WidgetInfo::labeled(egui::Role::TextInput, true, ak_sc.clone()));
            FormCtx::modal(row, tokens, meta).record_modal(
                &col_ed,
                "import_paste.input.split_col",
                "textbox",
                split_col_lbl,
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
                let eq_lbl = tr(locale, "import.col_split.equals");
                let ak_eq = eq_lbl.to_owned();
                eq_ed.widget_info(move || egui::WidgetInfo::labeled(egui::Role::TextInput, true, ak_eq.clone()));
                FormCtx::modal(row, tokens, meta).record_modal(
                    &eq_ed,
                    "import_paste.input.row_match_equals",
                    "textbox",
                    eq_lbl,
                    Some(state.row_match_equals_draft.clone()),
                    true,
                );
                if eq_ed.changed() {
                    sync_column_split_from_drafts(wiz.to_mut(), state);
                    dirty = true;
                }
                if FormCtx::modal(row, tokens, meta).modal_checkbox_with_tooltip(
                    "import_paste.opt.row_match_drop",
                    tr(locale, "import.col_split.drop"),
                    state.row_match_drop_column,
                    &ControlEnablement::enabled(),
                    tr(locale, "tooltip.import.wizard.row_match_drop"),
                ) {
                    state.row_match_drop_column = !state.row_match_drop_column;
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
    let filter_validation_err = validate_wizard_filter_drafts(&cx.wiz, state).err();
    let prepared = prepare_wizard_import_preview_cached(ui.ctx(), app, &cx.wiz, state);
    state.parse_error = filter_validation_err.or_else(|| prepared.parse_error.clone());
    state.unstack_error.clone_from(&prepared.unstack_error);
    if let Some(err) = &state.parse_error {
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

pub(super) fn render_step_placement(ui: &mut Ui, cx: &mut ImportModalCtx<'_, '_>) {
    let app = cx.app;
    let tokens = cx.tokens;
    let state = &mut cx.state.wizard;
    let wiz = &mut cx.wiz;
    let meta = &mut *cx.meta;
    let mut dirty = false;

    FormCtx::modal(ui, tokens, &mut FrameInspectMeta::default())
        .strong_label_with_tooltip(tr(tokens.locale, "import.wizard.placement_heading"), tr(tokens.locale, "tooltip.import.wizard.placement"));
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
        let row_dec_lbl = tr(tokens.locale, "import.wizard.anchor_row_dec");
        let row_dec = choice_pill(row, tokens, row_dec_lbl, false, wiz.placement.anchor.row > 0);
        if wiz.placement.anchor.row == 0 {
            attach_modal_disabled_tooltip(&row_dec, tokens, row_dec_lbl, tr(tokens.locale, "tooltip.import.disabled.anchor_row_min"));
        }
        if row_dec.clicked() {
            wiz.to_mut().placement.anchor.row -= 1;
            dirty = true;
        }
        if choice_pill(row, tokens, "Row+", false, true).clicked() {
            wiz.to_mut().placement.anchor.row += 1;
            dirty = true;
        }
        let col_dec_lbl = tr(tokens.locale, "import.wizard.anchor_col_dec");
        let col_dec = choice_pill(row, tokens, col_dec_lbl, false, wiz.placement.anchor.col > 0);
        if wiz.placement.anchor.col == 0 {
            attach_modal_disabled_tooltip(&col_dec, tokens, col_dec_lbl, tr(tokens.locale, "tooltip.import.disabled.anchor_col_min"));
        }
        if col_dec.clicked() {
            wiz.to_mut().placement.anchor.col -= 1;
            dirty = true;
        }
        if choice_pill(row, tokens, "Col+", false, true).clicked() {
            wiz.to_mut().placement.anchor.col += 1;
            dirty = true;
        }
        let transpose = wiz.placement.transpose;
        if FormCtx::modal(row, tokens, meta).modal_checkbox_with_tooltip(
            "import_paste.opt.transpose",
            "Transpose rows/cols",
            transpose,
            &ControlEnablement::enabled(),
            tr(tokens.locale, "tooltip.import.wizard.transpose"),
        ) {
            wiz.to_mut().placement.transpose = !transpose;
            dirty = true;
        }
        let skip_blanks = wiz.placement.skip_contiguous_blanks;
        if FormCtx::modal(row, tokens, meta).modal_checkbox_with_tooltip(
            "import_paste.opt.skip_blank_rows",
            "Skip blank rows",
            skip_blanks,
            &ControlEnablement::enabled(),
            tr(tokens.locale, "tooltip.import.wizard.skip_blanks"),
        ) {
            wiz.to_mut().placement.skip_contiguous_blanks = !skip_blanks;
            dirty = true;
        }
    });

    ui.add_space(6.0);
    widgets::divider(ui);
    ui.add_space(4.0);
    FormCtx::modal(ui, tokens, &mut FrameInspectMeta::default())
        .strong_label_with_tooltip(tr(tokens.locale, "import.wizard.block_reshape"), tr(tokens.locale, "tooltip.import.wizard.block_reshape"));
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

    if state.block_reshape == WizardBlockReshape::RowWrapBlock {
        ui.horizontal_wrapped(|row| {
            row.label("Values/Row:");
            let vr = crate::egui_shell::ui_kit::input_border_scope(row, tokens, |ui| {
                ui.add(crate::egui_shell::ui_kit::singleline_text_edit(&mut state.plate_values_per_row_draft).hint_text("12").desired_width(56.0))
            });
            vr.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, true, "Values Per Row"));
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
            rr.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, true, "Rows Per DataSet"));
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
    let filter_validation_err = validate_wizard_filter_drafts(&cx.wiz, state).err();
    let prepared = prepare_wizard_import_preview_cached(ui.ctx(), app, &cx.wiz, state);
    state.parse_error = filter_validation_err.or_else(|| prepared.parse_error.clone());
    state.unstack_error.clone_from(&prepared.unstack_error);
    if let Some(err) = &state.parse_error {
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

pub(super) fn render_step_metadata(ui: &mut Ui, cx: &mut ImportModalCtx<'_, '_>) {
    let tokens = cx.tokens;
    let state = &mut cx.state.wizard;
    let wiz = &mut cx.wiz;
    let meta = &mut *cx.meta;
    let mut dirty = false;

    FormCtx::modal(ui, tokens, &mut FrameInspectMeta::default()).strong_label_with_tooltip(
        tr(tokens.locale, "import.wizard.provenance_heading"),
        tr(tokens.locale, "tooltip.import.wizard.metadata_heading"),
    );
    ui.horizontal_wrapped(|row| {
        row.label("Link ID:");
        let mut link_id_draft = wiz.link_id.clone();
        let lr = crate::egui_shell::ui_kit::input_border_scope(row, tokens, |ui| {
            ui.add(crate::egui_shell::ui_kit::singleline_text_edit(&mut link_id_draft).hint_text("Optional link ID").desired_width(140.0))
        });
        lr.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, true, "Link ID"));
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
            crate::egui_shell::ui_kit::multiline_text_edit(&mut note_draft)
                .hint_text("Optional provenance note")
                .desired_rows(3)
                .desired_width((ui.available_width() - 20.0).clamp_or_lo(180.0, 480.0)),
        )
    });
    nr.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, true, "Provenance Note"));
    FormCtx::modal(ui, tokens, meta).record_modal(&nr, "import_paste.input.notes", "textbox", "Provenance Note", Some(note_draft.clone()), true);
    if nr.changed() {
        wiz.to_mut().provenance_note = note_draft;
        dirty = true;
    }

    let rec_info = wiz.record_in_info_sheet;
    if FormCtx::modal(ui, tokens, meta).modal_checkbox_with_tooltip(
        "import_paste.opt.record_info",
        "Record source lineage in project InfoSheet",
        rec_info,
        &ControlEnablement::enabled(),
        tr(tokens.locale, "tooltip.import.wizard.record_info"),
    ) {
        wiz.to_mut().record_in_info_sheet = !rec_info;
        dirty = true;
    }

    if FormCtx::modal(ui, tokens, meta).modal_checkbox_with_tooltip(
        "import_paste.opt.extract_info_metadata",
        "Extract key-value header lines into Info constants",
        state.extract_info_metadata,
        &ControlEnablement::enabled(),
        tr(tokens.locale, "tooltip.import.wizard.extract_metadata"),
    ) {
        state.extract_info_metadata = !state.extract_info_metadata;
        wiz.to_mut().extract_preamble_info = state.extract_info_metadata;
        dirty = true;
    }

    if FormCtx::modal(ui, tokens, meta).modal_checkbox_with_tooltip(
        "import_paste.opt.add_floating_note",
        "Append import summary note to InfoSheet",
        state.add_floating_note,
        &ControlEnablement::enabled(),
        tr(tokens.locale, "tooltip.import.wizard.add_note"),
    ) {
        state.add_floating_note = !state.add_floating_note;
        state.preset_saved_feedback = false;
    }

    if dirty {
        state.preset_saved_feedback = false;
        cx.wiz_dirty = true;
    }

    ui.add_space(8.0);
    ui.horizontal(|row| {
        let reset_lbl = tr(tokens.locale, "import.wizard.reset_defaults");
        let (reset_r, reset_clicked) =
            crate::egui_shell::ui_kit::secondary_button(row, tokens, None, crate::egui_shell::ui_kit::ButtonSpec::new(reset_lbl));
        if let Some(r) = reset_r.as_ref() {
            attach_modal_tooltip(r, tokens, reset_lbl, "tooltip.import.wizard.reset_defaults");
            FormCtx::modal(row, tokens, meta).record_modal(r, "import_paste.btn.reset_defaults", "button", reset_lbl, None, true);
        }
        if reset_clicked {
            reset_wizard_defaults(state, cx.wiz.to_mut());
            cx.wiz_dirty = true;
            return;
        }
        let save_lbl = tr(tokens.locale, if state.preset_saved_feedback { "import.wizard.preset_saved" } else { "import.wizard.save_preset" });
        let (save_r, save_clicked) =
            crate::egui_shell::ui_kit::secondary_button(row, tokens, None, crate::egui_shell::ui_kit::ButtonSpec::new(save_lbl));
        if let Some(r) = save_r.as_ref() {
            attach_modal_tooltip(r, tokens, save_lbl, "tooltip.import.wizard.save_preset");
            FormCtx::modal(row, tokens, meta).record_modal(r, "import_paste.btn.save_default", "button", save_lbl, None, true);
        }
        if save_clicked {
            save_wizard_preset(state, &cx.wiz);
        } else if state.saved_preset.is_some() {
            row.label(RichText::new("Preset active").size(tokens.metrics.font_ui_small_pt).color(tokens.text_muted));
        }
    });
}

fn save_wizard_preset(state: &mut ImportWizardPipelineDraft, wiz: &ImportState) {
    state.saved_preset = Some(ImportWizardSavedPreset {
        delimiter: wiz.delimiter,
        decimal_separator: wiz.decimal_separator,
        propagate_title_header: wiz.has_header_row(),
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

fn reset_wizard_defaults(state: &mut ImportWizardPipelineDraft, wiz: &mut ImportState) {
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
    let prev_file_kind = wiz.file_kind;
    let prev_raw_text = std::mem::take(&mut wiz.raw_text);
    let prev_raw_bytes = std::sync::Arc::clone(&wiz.raw_bytes_cache);
    let prev_active_sheet = wiz.active_preview_sheet_index;
    let mut next = ImportState {
        open: true,
        stage: state.active_step.sync_backend_stage(),
        revision: wiz.revision.wrapping_add(1),
        origin_kind: wiz.origin_kind,
        file_kind: prev_file_kind,
        file_path: std::mem::take(&mut wiz.file_path),
        file_name: std::mem::take(&mut wiz.file_name),
        raw_text: prev_raw_text,
        raw_bytes_cache: prev_raw_bytes,
        xlsx_loaded_from_path: wiz.xlsx_loaded_from_path,
        path_policy: wiz.path_policy.clone(),
        source_sheet_id: wiz.source_sheet_id.take(),
        source_tab_id: wiz.source_tab_id.take(),
        source_range: wiz.source_range,
        detected_header_rows: wiz.detected_header_rows,
        header_rows: wiz.detected_header_rows,
        xlsx_sheets: std::mem::take(&mut wiz.xlsx_sheets),
        xlsx_tables: std::mem::take(&mut wiz.xlsx_tables),
        xlsx_defined_names: std::mem::take(&mut wiz.xlsx_defined_names),
        active_preview_sheet_index: prev_active_sheet,
        target_sheet_id: wiz.target_sheet_id.take(),
        project_has_content: wiz.project_has_content,
        ..ImportState::default()
    };
    // `CB-1566`: Re-run the same format detection as initial file load so resetting defaults on
    // a loaded CSV/TSV/decimal-comma source restores its detected delimiter, decimal separator,
    // and header row count instead of falling back to tab + dot.
    if next.file_kind != crate::import_state::SpreadsheetFileKind::Xlsx && !next.raw_text.is_empty() {
        let detected = if next.file_kind == crate::import_state::SpreadsheetFileKind::Tsv {
            curvebook_format::CsvOptions::detect_tsv(&next.raw_text)
        } else {
            curvebook_format::CsvOptions::detect(&next.raw_text)
        };
        next.delimiter = detected.delimiter;
        next.decimal_separator = detected.decimal_separator;
        let detected_hdr = crate::import_state::detect_delimited_header_rows(&next.raw_text, &detected);
        next.set_header_rows(detected_hdr);
        next.detected_header_rows = detected_hdr;
    } else {
        let detected_hdr = next.detected_header_rows;
        next.set_header_rows(detected_hdr);
    }
    next.filter.missing_sentinels = parse_missing_sentinels(&state.missing_tokens_draft);
    *wiz = next;
}

pub(in crate::egui_shell::import_wizard) fn sync_column_split_from_drafts(wiz: &mut ImportState, state: &ImportWizardPipelineDraft) {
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

pub(super) fn validate_wizard_filter_drafts(wiz: &ImportState, state: &ImportWizardPipelineDraft) -> Result<(), String> {
    let _ = super::commit::validate_opt_window("Row range", &state.row_start_draft, &state.row_end_draft)?;
    if wiz.filter.unstack_group_column.is_none() {
        let _ = super::commit::validate_opt_window("Column range", &state.col_start_draft, &state.col_end_draft)?;
    }
    let _ = super::commit::validate_decimate_draft(&state.decimate_draft)?;
    Ok(())
}

pub(in crate::egui_shell::import_wizard) fn parse_missing_sentinels(draft: &str) -> Vec<String> {
    draft.split(',').map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned).collect()
}

pub(super) fn sync_wizard_filter_from_drafts(wiz: &mut ImportState, state: &ImportWizardPipelineDraft) -> Result<(), String> {
    wiz.filter.row_window = super::commit::validate_opt_window("Row range", &state.row_start_draft, &state.row_end_draft)?;
    if wiz.filter.unstack_group_column.is_none() {
        wiz.filter.col_window = super::commit::validate_opt_window("Column range", &state.col_start_draft, &state.col_end_draft)?;
    }
    wiz.filter.decimate_every_k = super::commit::validate_decimate_draft(&state.decimate_draft)?;
    wiz.filter.missing_sentinels = parse_missing_sentinels(&state.missing_tokens_draft);
    wiz.skip_rows = state.xlsx_skip_rows_draft.trim().parse::<usize>().unwrap_or(0);
    wiz.extract_preamble_info = state.extract_info_metadata;
    sync_column_split_from_drafts(wiz, state);
    if !state.raw_source_draft.is_empty() {
        wiz.raw_text = state.raw_source_draft.clone();
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::borrow::Cow;
    use std::sync::Arc;

    use curvebook_doc::{SheetCellRange, SheetId};
    use curvebook_engine::ExternalPathPolicy;

    use super::*;
    use crate::UiApp;
    use crate::egui_shell::import_wizard::{ImportWizardEguiState, ImportWizardStep};
    use crate::egui_shell::{FrameInspectMeta, PendingUiIntents, Tokens};
    use crate::import_state::{SpreadsheetFileKind, XlsxSheetInfo};

    #[test]
    fn reset_wizard_defaults_preserves_source_identity_and_path_policy() {
        let mut draft = ImportWizardPipelineDraft {
            active_step: ImportWizardStep::Metadata,
            filter_predicate_draft: String::from("PASS"),
            block_reshape: WizardBlockReshape::Plate96,
            ..ImportWizardPipelineDraft::default()
        };
        let bytes: Arc<[u8]> = Arc::from([1_u8, 2, 3, 4]);
        let sheet_info = XlsxSheetInfo { index: 0, name: String::from("Assay"), rows: 10, cols: 4, hidden: false, selected: true };
        let mut wiz = ImportState {
            open: true,
            revision: 7,
            origin_kind: ImportOriginKind::XlsxWorkbook,
            file_kind: SpreadsheetFileKind::Xlsx,
            file_path: String::from("/data/assay.xlsx"),
            file_name: String::from("assay.xlsx"),
            raw_text: String::from("A,B\n1,2\n"),
            raw_bytes_cache: Arc::clone(&bytes),
            xlsx_loaded_from_path: true,
            path_policy: ExternalPathPolicy::RejectExternal,
            source_sheet_id: Some(SheetId::new("src-1")),
            source_tab_id: Some(String::from("tab-0")),
            source_range: SheetCellRange::default(),
            xlsx_sheets: vec![sheet_info.clone()],
            active_preview_sheet_index: 0,
            target_sheet_id: Some(SheetId::new("dst-1")),
            delimiter: ';',
            decimal_separator: ',',
            skip_rows: 3,
            provenance_note: String::from("custom note"),
            ..ImportState::default()
        };

        reset_wizard_defaults(&mut draft, &mut wiz);

        assert_eq!(wiz.origin_kind, ImportOriginKind::XlsxWorkbook);
        assert_eq!(wiz.file_kind, SpreadsheetFileKind::Xlsx);
        assert_eq!(wiz.file_path, "/data/assay.xlsx");
        assert_eq!(wiz.file_name, "assay.xlsx");
        assert_eq!(wiz.raw_text, "A,B\n1,2\n");
        assert_eq!(&*wiz.raw_bytes_cache, &[1_u8, 2, 3, 4]);
        assert!(wiz.xlsx_loaded_from_path);
        assert_eq!(wiz.path_policy, ExternalPathPolicy::RejectExternal);
        assert_eq!(wiz.source_sheet_id, Some(SheetId::new("src-1")));
        assert_eq!(wiz.source_tab_id.as_deref(), Some("tab-0"));
        assert_eq!(wiz.xlsx_sheets, vec![sheet_info]);
        assert_eq!(wiz.target_sheet_id, Some(SheetId::new("dst-1")));
        assert_eq!(wiz.revision, 8);
        assert_eq!(wiz.delimiter, '\t');
        assert_eq!(wiz.decimal_separator, '.');
        assert_eq!(wiz.skip_rows, 0);
        assert!(wiz.provenance_note.is_empty());
        assert_eq!(draft.block_reshape, WizardBlockReshape::None);

        // `CB-1566`: Resetting defaults on a loaded CSV or decimal-comma source must re-detect
        // delimiter, decimal separator, and header rows instead of collapsing to tab + dot.
        let mut csv_wiz = ImportState {
            open: true,
            origin_kind: ImportOriginKind::ExternalDelimitedFile,
            file_kind: SpreadsheetFileKind::Csv,
            file_name: String::from("assay.csv"),
            raw_text: String::from("A,B\n1,2\n3,4\n"),
            delimiter: '\t',
            decimal_separator: ',',
            ..ImportState::default()
        };
        reset_wizard_defaults(&mut draft, &mut csv_wiz);
        assert_eq!(csv_wiz.delimiter, ',');
        assert_eq!(csv_wiz.decimal_separator, '.');
        assert_eq!(csv_wiz.header_rows, 1);

        let mut semi_wiz = ImportState {
            open: true,
            origin_kind: ImportOriginKind::ExternalDelimitedFile,
            file_kind: SpreadsheetFileKind::Csv,
            file_name: String::from("de.csv"),
            raw_text: String::from("X;Y\n1,5;2,5\n3,0;4,25\n"),
            delimiter: '\t',
            decimal_separator: '.',
            ..ImportState::default()
        };
        reset_wizard_defaults(&mut draft, &mut semi_wiz);
        assert_eq!(semi_wiz.delimiter, ';');
        assert_eq!(semi_wiz.decimal_separator, ',');
        assert_eq!(semi_wiz.header_rows, 1);
    }

    #[test]
    fn stage4_hides_block_dimension_inputs_for_fixed_plate_presets() {
        let app = UiApp::new();
        let tokens = Tokens::default();
        let ctx = egui::Context::default();

        let viewport = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0));
        for (mode, expect_inputs) in [
            (WizardBlockReshape::None, false),
            (WizardBlockReshape::Plate96, false),
            (WizardBlockReshape::Plate384, false),
            (WizardBlockReshape::RowWrapBlock, true),
        ] {
            let mut state = ImportWizardEguiState::default();
            state.wizard.block_reshape = mode;
            let mut meta = FrameInspectMeta { viewport_rect: viewport, ..Default::default() };
            let mut intents = PendingUiIntents::default();
            let raw = egui::RawInput { screen_rect: Some(viewport), ..Default::default() };
            let mut out = ctx.run_ui(raw, |ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    let mut modal_cx = ImportModalCtx {
                        app: &app,
                        state: &mut state,
                        wiz: Cow::Borrowed(&app.grid.import),
                        wiz_dirty: false,
                        tokens: &tokens,
                        meta: &mut meta,
                        intents: &mut intents,
                    };
                    render_step_placement(ui, &mut modal_cx);
                });
            });
            out.textures_delta.clear();
            let has_vals = meta.entries.iter().any(|e| e.widget_id == "import_paste.input.plate_values_per_row");
            let has_rows = meta.entries.iter().any(|e| e.widget_id == "import_paste.input.plate_rows_per_dataset");
            assert_eq!(has_vals, expect_inputs, "mode={mode:?} plate_values_per_row visibility");
            assert_eq!(has_rows, expect_inputs, "mode={mode:?} plate_rows_per_dataset visibility");
        }
    }

    #[test]
    fn row_filters_preserve_header_and_invalid_windows_return_err_cb1821_cb1836() {
        let app = UiApp::new();
        let mut wiz = ImportState {
            open: true,
            origin_kind: ImportOriginKind::Clipboard,
            delimiter: ',',
            header_rows: 1,
            raw_text: String::from("Group,Val\nA,10\nB,20\nA,30\nB,40\n"),
            ..ImportState::default()
        };
        let mut draft = ImportWizardPipelineDraft { filter_predicate_draft: String::from("A"), ..ImportWizardPipelineDraft::default() };
        let prep_text = super::super::preview::prepare_wizard_import_data(&app, &wiz, &draft, false);
        assert_eq!(prep_text.grid.len(), 3, "header + 2 matching rows");
        assert_eq!(prep_text.grid[0][0], curvebook_doc::Cell::text("Group"), "text filter must preserve header row");

        // Row window & decimate must also preserve header row (`CB-1821`).
        draft.filter_predicate_draft.clear();
        wiz.filter.row_window = Some((1, 2));
        wiz.filter.decimate_every_k = Some(2);
        let prep_win = super::super::preview::prepare_wizard_import_data(&app, &wiz, &draft, false);
        assert_eq!(prep_win.grid.len(), 2, "header + decimated data row");
        assert_eq!(prep_win.grid[0][0], curvebook_doc::Cell::text("Group"), "row_window + decimate must preserve header row");
        assert_eq!(prep_win.grid[1][0], curvebook_doc::Cell::text("B"));

        // Invalid ranges (`20..10`, `abc`, decimate `0`) must error instead of importing everything (`CB-1836`).
        assert!(super::super::commit::validate_opt_window("Row range", "20", "10").is_err());
        assert!(super::super::commit::validate_opt_window("Row range", "abc", "").is_err());
        assert!(super::super::commit::validate_opt_window("Column range", "", "xyz").is_err());
        assert!(super::super::commit::validate_decimate_draft("0").is_err());
        assert!(super::super::commit::validate_decimate_draft("bad").is_err());
        assert_eq!(super::super::commit::validate_opt_window("Row range", "2", "5").expect("valid"), Some((2, 5)));
    }

    #[test]
    fn split_import_preserves_all_data_rows_for_1_2_and_3_header_rows_cb1923() {
        let cases = [
            (1_usize, "Dose,Resp,Grp\n1,10,a\n2,20,a\n3,30,b\n4,40,b\n"),
            (2_usize, "Dose,Resp,Grp\nLow,High,Tag\n1,10,a\n2,20,a\n3,30,b\n4,40,b\n"),
            (3_usize, "Exp,Exp,Meta\nDose,Resp,Grp\nLow,High,Tag\n1,10,a\n2,20,a\n3,30,b\n4,40,b\n"),
        ];
        for (hdr_n, csv) in cases {
            let mut app = UiApp::new();
            let mut wiz = ImportState {
                open: true,
                origin_kind: ImportOriginKind::Clipboard,
                delimiter: ',',
                raw_text: String::from(csv),
                split_by_column: Some(2),
                ..ImportState::default()
            };
            wiz.set_header_rows(hdr_n);
            let mut state = ImportWizardEguiState::default();
            state.wizard.split_filter_mode = WizardColumnSplitMode::SplitByColumn;
            state.wizard.split_filter_col_draft = String::from("2");
            let tokens = Tokens::default();
            let mut meta = FrameInspectMeta::default();
            let mut intents = PendingUiIntents::new();
            let mut cx = ImportModalCtx {
                app: &app,
                state: &mut state,
                wiz: Cow::Owned(wiz),
                wiz_dirty: false,
                tokens: &tokens,
                meta: &mut meta,
                intents: &mut intents,
            };
            super::super::commit::commit_wizard_import(&mut cx);
            let commit_state = state.wizard.pending_commit.as_ref().and_then(|p| p.commit_state.as_deref()).expect("pending commit state");
            assert_eq!(commit_state.header_rows, 1, "merged grid must clamp header_rows to 1 for hdr_n={hdr_n}");
            app.grid.import = commit_state.clone();
            crate::import_state::commit_import(&mut app, crate::import_state::ImportCommitMode::Wizard).expect("commit split import");
            let sheet_a = app
                .document()
                .data_sheets
                .iter()
                .find(|s| s.title.ends_with("— a") || s.title.contains("(a)") || s.title == "a" || s.title.contains("a"))
                .expect("split sheet a");
            assert_eq!(
                sheet_a.archetype.row_count(),
                2,
                "hdr_n={hdr_n}: group `a` must keep both data rows (got {} sheets: {:?})",
                app.document().data_sheets.len(),
                app.document().data_sheets.iter().map(|s| &s.title).collect::<Vec<_>>()
            );
            let title0 = sheet_a.archetype.column_title(0).unwrap_or("");
            assert!(!title0.contains('1'), "hdr_n={hdr_n}: first data row must not leak into column title `{title0}`");
            assert_eq!(sheet_a.x_or_time_cell(0, 0).map(|c| &c.value), Some(&curvebook_doc::CellValue::Number(1.0)));
            assert_eq!(sheet_a.x_or_time_cell(1, 0).map(|c| &c.value), Some(&curvebook_doc::CellValue::Number(2.0)));
            assert_eq!(sheet_a.cell(curvebook_doc::CellCoord::new(0, 0, 0)).map(|c| &c.value), Some(&curvebook_doc::CellValue::Number(10.0)));
            assert_eq!(sheet_a.cell(curvebook_doc::CellCoord::new(1, 0, 0)).map(|c| &c.value), Some(&curvebook_doc::CellValue::Number(20.0)));
        }
    }

    #[test]
    fn default_import_state_propagates_header_and_syncs_missing_sentinels_cb1924_cb1925() {
        let mut app = UiApp::new();
        app.execute_command("sheet.createData", serde_json::json!({ "title": "Target", "kind": "column", "cols": 2, "rows": 4 }))
            .expect("create target");
        let target_id = app.document().data_sheets[0].id.clone();

        // CB-1924: Default ImportState shows 1 header row and must paste header as column titles, not row 0 data.
        let mut wiz = ImportState {
            open: true,
            origin_kind: ImportOriginKind::Clipboard,
            delimiter: ',',
            raw_text: String::from("A,B\n1,2\n3,4\n"),
            target_existing_sheet: true,
            target_sheet_id: Some(target_id.clone()),
            ..ImportState::default()
        };
        assert!(wiz.has_header_row());
        assert!(wiz.placement.propagate_title_header);
        let intent = wiz.build_command_intent(&target_id, Some(app.document()));
        assert_eq!(intent.params["propagate_title_header"], serde_json::json!(true));
        app.grid.import = wiz.clone();
        crate::import_state::commit_import_paste_dialog(&mut app).expect("paste with default header");
        let ds = app.document().data_sheet(&target_id).expect("target");
        assert_eq!(ds.archetype.column_title(0), Some("A"));
        assert_eq!(ds.archetype.column_title(1), Some("B"));
        assert_eq!(ds.cell(curvebook_doc::CellCoord::new(0, 0, 0)).map(|c| &c.value), Some(&curvebook_doc::CellValue::Number(1.0)));

        // CB-1925: Missing sentinels typed in wizard draft must populate `filter.missing_sentinels`
        // and execute end-to-end through `table.pasteLink` via both `build_command_intent` and
        // `commit_import_paste_dialog` (live external CSV with `-99` -> `CellValue::Empty`).
        let tmp = curvebook_testkit::TempDirGuard::new("cb1925_live_link").expect("temp dir");
        let csv_path = tmp.path().join("sentinels.csv");
        std::fs::write(&csv_path, "A,B\n-99,2\n3,4\n").expect("write csv");
        let csv_path_str = csv_path.to_string_lossy().into_owned();
        app.session.set_path_policy(curvebook_engine::ExternalPathPolicy::unconstrained());

        wiz.origin_kind = ImportOriginKind::ExternalDelimitedFile;
        wiz.file_path = csv_path_str.clone();
        wiz.raw_text = String::from("A,B\n-99,2\n3,4\n");
        wiz.is_live_link = true;
        wiz.link_id = String::from("link-intent");
        let draft = ImportWizardPipelineDraft { missing_tokens_draft: String::from("-99, N/A, ."), ..ImportWizardPipelineDraft::default() };
        sync_wizard_filter_from_drafts(&mut wiz, &draft).expect("sync filter drafts");
        let spec = wiz.to_link_spec(Some(app.document()));
        assert_eq!(spec.filter.missing_sentinels, vec![String::from("-99"), String::from("N/A"), String::from(".")]);

        // Path 1: wizard `build_command_intent` -> `table.pasteLink`.
        app.execute_command("sheet.createData", serde_json::json!({ "title": "LinkIntent", "kind": "column", "cols": 2, "rows": 4 }))
            .expect("create intent target");
        let intent_target = app.document().data_sheets[1].id.clone();
        let link_intent = wiz.build_command_intent(&intent_target, Some(app.document()));
        assert_eq!(link_intent.command_id, "table.pasteLink");
        app.execute_command(&link_intent.command_id, link_intent.params).expect("execute wizard pasteLink");
        let ds_intent = app.document().data_sheet(&intent_target).expect("intent target");
        assert_eq!(ds_intent.archetype.column_title(0), Some("A"));
        assert_eq!(ds_intent.cell(curvebook_doc::CellCoord::new(0, 0, 0)).map(|c| &c.value), Some(&curvebook_doc::CellValue::Empty));
        assert_eq!(ds_intent.cell(curvebook_doc::CellCoord::new(0, 1, 0)).map(|c| &c.value), Some(&curvebook_doc::CellValue::Number(2.0)));

        // Path 2: `commit_import_paste_dialog` live-link (both populated `raw_text` and empty `raw_text` -> `commit_external_csv_live`).
        for (idx, raw_text) in [String::from("A,B\n-99,2\n3,4\n"), String::new()].into_iter().enumerate() {
            app.execute_command(
                "sheet.createData",
                serde_json::json!({ "title": format!("LinkCommit{idx}"), "kind": "column", "cols": 2, "rows": 4 }),
            )
            .expect("create commit target");
            let commit_target = app.document().data_sheets.last().expect("commit target").id.clone();
            let mut commit_wiz = wiz.clone();
            commit_wiz.raw_text = raw_text;
            commit_wiz.target_sheet_id = Some(commit_target.clone());
            commit_wiz.link_id = format!("link-commit-{idx}");
            app.grid.import = commit_wiz;
            crate::import_state::commit_import_paste_dialog(&mut app).expect("commit live link with custom missing_sentinels");
            let ds_commit = app.document().data_sheet(&commit_target).expect("commit target");
            assert_eq!(ds_commit.archetype.column_title(0), Some("A"));
            assert_eq!(ds_commit.cell(curvebook_doc::CellCoord::new(0, 0, 0)).map(|c| &c.value), Some(&curvebook_doc::CellValue::Empty));
            assert_eq!(ds_commit.cell(curvebook_doc::CellCoord::new(0, 1, 0)).map(|c| &c.value), Some(&curvebook_doc::CellValue::Number(2.0)));
        }
    }
}
