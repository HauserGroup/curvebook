//! Interactive color-coded `8×12` / `16×24` microplate editor, sheet/AUC value-source picker,
//! dilution-series filler, pasted/sheet grid loader, and `.cbplate` persistence controls (`R17.7`).

use curvebook_doc::{PlateGeometry, PlateWellRole, TableArchetype, TableKind};
use curvebook_engine::ExternalPathPolicy;
use curvebook_math::SafeClamp;
use egui::{Color32, CornerRadius, FontId, Id, Rect, RichText, Sense, Stroke, StrokeKind, Ui, pos2, vec2};
use serde_json::{Value, json};

use crate::UiApp;
use crate::grid_view::{
    ImportReshapeMode, ImportReshapeState, PlateLayoutSourceMode, PlateMatchWellsKind, PlateSourceReducerKind, PlateValuesSourceMode,
    parse_localized_number_input,
};
use crate::i18n::{LocalePreset, tr};

use super::form_ctx::FormCtx;
use super::import_wizard::{PlateAssignRoleKind, PlateDilutionAxis, PlateDilutionScale, PlateReshapeDraft, PlateSubTab};
use super::{FrameInspectMeta, OKABE_ITO_SERIES_PALETTE, PendingUiIntents, Tokens, UiIntent, ui_kit, widgets};

/// Parse a JSON role entry stored in `ImportReshapeState::plate_roles` into a typed [`PlateWellRole`].
#[must_use]
pub(crate) fn parse_role_value(val: &Value) -> PlateWellRole {
    if let Some(tag) = val.as_str() {
        return match tag.trim().to_ascii_lowercase().as_str() {
            "blank" => PlateWellRole::Blank,
            "positivecontrol" | "positive_control" | "positive-control" | "positive" => PlateWellRole::PositiveControl,
            _ => PlateWellRole::Excluded,
        };
    }
    if let Ok(role) = serde_json::from_value::<PlateWellRole>(val.clone()) {
        return role;
    }
    if let Some(obj) = val.as_object() {
        if let Some(kind) = obj.get("role").and_then(Value::as_str) {
            match kind.trim().to_ascii_lowercase().as_str() {
                "blank" => return PlateWellRole::Blank,
                "positivecontrol" | "positive_control" | "positive-control" | "positive" => return PlateWellRole::PositiveControl,
                "excluded" | "unused" => return PlateWellRole::Excluded,
                _ => {}
            }
        }
        if let Some(group_name) = obj.get("group_name").and_then(Value::as_str)
            && !group_name.trim().is_empty()
        {
            let dilution_x = obj.get("dilution_x").and_then(Value::as_f64).filter(|v| v.is_finite()).unwrap_or(0.0);
            let replicate = obj.get("replicate").and_then(Value::as_u64).and_then(|u| usize::try_from(u).ok()).unwrap_or(0);
            return PlateWellRole::Treatment { group_name: group_name.to_owned(), dilution_x, replicate };
        }
    }
    PlateWellRole::Excluded
}

/// Convert a [`PlateWellRole`] into the canonical JSON representation accepted by `table.importPlateMap`.
#[must_use]
pub(crate) fn role_to_json(role: &PlateWellRole) -> Value {
    match role {
        PlateWellRole::Blank => Value::String(String::from("Blank")),
        PlateWellRole::PositiveControl => Value::String(String::from("PositiveControl")),
        PlateWellRole::Excluded => Value::String(String::from("Excluded")),
        PlateWellRole::Treatment { group_name, dilution_x, replicate } => json!({
            "role": "treatment",
            "group_name": group_name,
            "dilution_x": dilution_x,
            "replicate": replicate,
        }),
    }
}

/// Materialize a full `geometry.well_count()` vector of [`PlateWellRole`] from `raw_roles`.
#[must_use]
pub(crate) fn materialize_plate_roles(raw_roles: &[Value], geometry: PlateGeometry) -> Vec<PlateWellRole> {
    let expected = geometry.well_count();
    if raw_roles.len() == expected {
        return raw_roles.iter().map(parse_role_value).collect();
    }
    let mut out = vec![PlateWellRole::Excluded; expected];
    for (slot, val) in out.iter_mut().zip(raw_roles.iter()) {
        *slot = parse_role_value(val);
    }
    out
}

/// Re-number treatment replicate indices zero-based per `(group_name, dilution_x)` in row-major order.
fn normalize_treatment_replicates(roles: &mut [PlateWellRole]) {
    let mut counts: std::collections::BTreeMap<(String, u64), usize> = std::collections::BTreeMap::new();
    for role in roles.iter_mut() {
        if let PlateWellRole::Treatment { group_name, dilution_x, replicate } = role {
            let norm_x = if *dilution_x == 0.0 { 0.0 } else { *dilution_x };
            let key = (group_name.trim().to_owned(), norm_x.to_bits());
            let counter = counts.entry(key).or_insert(0);
            *replicate = *counter;
            *counter += 1;
        }
    }
}

fn update_ir(ir: &ImportReshapeState, intents: &mut PendingUiIntents, mutate: impl FnOnce(&mut ImportReshapeState)) {
    let mut next = ir.clone();
    mutate(&mut next);
    intents.push(UiIntent::UpdateImportReshapeState(Box::new(next)));
}

fn patch_roles(ir: &ImportReshapeState, intents: &mut PendingUiIntents, roles: &[PlateWellRole]) {
    update_ir(ir, intents, |n| {
        n.plate_roles = roles.iter().map(role_to_json).collect();
        n.plate_layout_source = PlateLayoutSourceMode::InteractiveGrid;
    });
}

fn parse_label_csv(raw: &str) -> Vec<String> {
    raw.split([',', ';', '\n']).map(str::trim).filter(|s| !s.is_empty()).map(ToOwned::to_owned).collect()
}

fn group_color_index(name: &str) -> usize {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in name.bytes() {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x1000_0000_01b3);
    }
    let chromatic_len = OKABE_ITO_SERIES_PALETTE.len().saturating_sub(1).max(1);
    1 + usize::try_from(h % (chromatic_len as u64)).unwrap_or(0)
}

fn blend_tint(base: Color32, tint: Color32, alpha: f32) -> Color32 {
    base.lerp_to_gamma(tint, alpha.clamp_or_lo(0.0, 1.0))
}

fn format_plate_dilution_compact(value: f64, preset: &crate::i18n::LocalePreset) -> String {
    if !value.is_finite() {
        return String::from("—");
    }
    let abs = value.abs();
    let raw = if abs != 0.0 && !(1e-2..1e4).contains(&abs) { format!("{value:.1e}") } else { format!("{value:.3}") };
    crate::grid_view::localize_decimal_str(raw, preset)
}

fn compact_well_tag(role: &PlateWellRole, well_label: &str, preset: &crate::i18n::LocalePreset) -> String {
    match role {
        PlateWellRole::Excluded => format!("{well_label}\n×"),
        PlateWellRole::Blank => format!("{well_label}\nBLK"),
        PlateWellRole::PositiveControl => format!("{well_label}\nPOS"),
        PlateWellRole::Treatment { group_name, dilution_x, .. } => {
            let short_g: String = group_name.chars().take(5).collect();
            if *dilution_x == 0.0 {
                format!("{well_label}\n{short_g}")
            } else {
                format!("{short_g}\n{}", format_plate_dilution_compact(*dilution_x, preset))
            }
        }
    }
}

fn role_tooltip(role: &PlateWellRole, well_label: &str, preset: &crate::i18n::LocalePreset) -> String {
    match role {
        PlateWellRole::Excluded => format!("{well_label}: Excluded"),
        PlateWellRole::Blank => format!("{well_label}: Blank"),
        PlateWellRole::PositiveControl => format!("{well_label}: Positive Control"),
        PlateWellRole::Treatment { group_name, dilution_x, replicate } => {
            let x_disp = crate::grid_view::localize_decimal_str(curvebook_math::format::format_adaptive_scalar(*dilution_x, 4), preset);
            format!("{well_label}: {group_name} (X = {x_disp}, rep {})", replicate + 1)
        }
    }
}

/// Render the interactive `96`-well / `384`-well Plate Map section inside `ImportReshape`.
pub(super) fn render_plate_map_reshape_section(
    ui: &mut Ui,
    app: &UiApp,
    state: &mut PlateReshapeDraft,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
    avail_w: f32,
) {
    let ir = &app.grid.import_reshape;
    let locale = tokens.locale;
    let is_384 = ir.mode == ImportReshapeMode::Plate384;
    let geom = if is_384 { PlateGeometry::Wells384 } else { PlateGeometry::Wells96 };
    let expected = geom.well_count();

    // Compact 3-tab switcher keeping visible non-gridcell controls well within modal control budgets.
    ui.horizontal_wrapped(|bar| {
        for (tab, wid, key) in [
            (PlateSubTab::Values, "import_plate.subtab.values", "plate.tab.values"),
            (PlateSubTab::Layout, "import_plate.subtab.layout", "plate.tab.layout"),
            (PlateSubTab::GridsIo, "import_plate.subtab.grids_io", "plate.tab.grids_io"),
        ] {
            let active = state.subtab == tab;
            let lbl = tr(locale, key);
            let r = ui_kit::choice_pill(bar, tokens, lbl, active, true);
            FormCtx::modal(bar, tokens, meta).record_modal(&r, wid, "tab", lbl, Some(active.to_string()), true);
            if r.clicked() {
                state.subtab = tab;
            }
        }
    });
    ui.add_space(4.0);
    widgets::divider(ui);
    ui.add_space(4.0);

    if let Some((kind, msg)) = &ir.plate_status_message
        && !msg.trim().is_empty()
    {
        let msg_col = match kind {
            crate::import_state::PlateStatusKind::Error => tokens.error,
            crate::import_state::PlateStatusKind::Info => tokens.text_muted,
        };
        ui.label(RichText::new(msg).small().color(msg_col));
        ui.add_space(2.0);
    }

    let mut rcx = super::ShellRenderCtx::new(app, tokens, meta, intents, crate::inspect::ZLayer::ModalDialog);
    match state.subtab {
        PlateSubTab::Values => render_plate_values_subtab(ui, &mut rcx, state, avail_w, expected),
        PlateSubTab::Layout => render_plate_layout_subtab(ui, &mut rcx, state, avail_w, geom),
        PlateSubTab::GridsIo => render_plate_grids_io_subtab(ui, rcx.app, state, rcx.tokens, rcx.meta, rcx.intents, avail_w),
    }
}

fn render_plate_values_subtab(ui: &mut Ui, rcx: &mut super::ShellRenderCtx<'_>, state: &mut PlateReshapeDraft, avail_w: f32, expected: usize) {
    let app = rcx.app;
    let tokens = rcx.tokens;
    let meta = &mut *rcx.meta;
    let intents = &mut *rcx.intents;
    let ir = &app.grid.import_reshape;
    let locale = tokens.locale;

    ui.horizontal_wrapped(|row| {
        row.label(RichText::new(tr(locale, "plate.values_source.label")).strong());
        for (mode, wid, key) in [
            (PlateValuesSourceMode::PasteGrid, "import_plate.values_src.paste", "plate.values_source.paste"),
            (PlateValuesSourceMode::ExistingSheet, "import_plate.values_src.sheet", "plate.values_source.sheet"),
        ] {
            let sel = ir.plate_values_source == mode;
            let lbl = tr(locale, key);
            let r = ui_kit::choice_pill(row, tokens, lbl, sel, true);
            FormCtx::modal(row, tokens, meta).record_modal(&r, wid, "radio", lbl, Some(sel.to_string()), true);
            if r.clicked() {
                let default_src = (mode == PlateValuesSourceMode::ExistingSheet && ir.plate_source_sheet_id.is_none())
                    .then(|| first_eligible_plate_source(app))
                    .flatten();
                update_ir(ir, intents, |n| {
                    n.plate_values_source = mode;
                    if let Some((default_id, is_mv)) = default_src {
                        n.plate_source_sheet_id = Some(default_id);
                        n.plate_source_reducer = if is_mv { PlateSourceReducerKind::ValueColumn } else { PlateSourceReducerKind::Max };
                    }
                });
            }
        }
    });

    ui.add_space(4.0);
    if ir.plate_values_source == PlateValuesSourceMode::PasteGrid {
        ui.label(format!("Expected well count: {expected} (currently {} parsed values)", ir.plate_values.len()));
        let pr = ui_kit::input_border_scope(ui, tokens, |ui| {
            ui.add(
                super::ui_kit::multiline_text_edit(&mut state.values_draft)
                    .hint_text("Paste well numbers")
                    .desired_rows(4)
                    .desired_width((avail_w - 28.0).clamp_or_lo(180.0, 620.0)),
            )
        });
        FormCtx::modal(ui, tokens, meta).record_modal(
            &pr,
            "import_paste.input.plate_values",
            "textbox",
            "Plate Values",
            Some(state.values_draft.clone()),
            true,
        );
        if pr.changed() {
            intents.push(UiIntent::SetImportReshapePlateValuesText {
                text: state.values_draft.clone(),
                ensure_default_roles: ir.plate_roles.len() != expected,
            });
        }
        return;
    }

    // Existing Sheet / AUC Result source controls
    let doc = app.document();
    let candidates = collect_plate_source_candidates(app);
    let selected_label = ir
        .plate_source_sheet_id
        .as_deref()
        .and_then(|sid| candidates.iter().find(|c| c.id == sid).map(|c| c.display.clone()))
        .unwrap_or_else(|| tr(locale, "plate.source_sheet.none").to_owned());

    ui.horizontal_wrapped(|row| {
        row.label(tr(locale, "plate.source_sheet.label"));
        let cb_resp = widgets::dropdown("import_plate.source_sheet", &selected_label)
            .width(260.0)
            .emphasized_border(true)
            .show_ui(row, |menu| {
                for cand in &candidates {
                    let is_sel = ir.plate_source_sheet_id.as_deref() == Some(cand.id.as_str());
                    if menu.add(super::ui_kit::egui_button(menu, &cand.display, super::ui_kit::ButtonRole::Toggle, is_sel)).clicked() {
                        let first_val_col = cand.mv_numeric_cols.first().cloned();
                        if cand.is_mv
                            && let Some(ref vc) = first_val_col
                        {
                            state.source_val_col_draft = vc.clone();
                        }
                        update_ir(ir, intents, |n| {
                            n.plate_source_sheet_id = Some(cand.id.clone());
                            if cand.is_mv {
                                n.plate_source_reducer = PlateSourceReducerKind::ValueColumn;
                                if let Some(vc) = first_val_col {
                                    n.plate_source_value_column = vc;
                                }
                            } else {
                                n.plate_source_reducer = PlateSourceReducerKind::Max;
                            }
                        });
                    }
                }
            })
            .response;
        FormCtx::modal(row, tokens, meta).record_modal(
            &cb_resp,
            "import_plate.source_sheet",
            "combobox",
            tr(locale, "plate.source_sheet.label"),
            ir.plate_source_sheet_id.clone(),
            !candidates.is_empty(),
        );
    });

    if let Some(sid) = ir.plate_source_sheet_id.as_deref()
        && let Some(rs) = doc.result_sheet(&curvebook_doc::SheetId::new(sid))
        && !rs.is_computed_up_to_date()
    {
        ui.label(RichText::new(tr(locale, "plate.source_sheet.stale_warn")).small().color(tokens.error));
    }

    ui.add_space(4.0);
    ui.horizontal_wrapped(|row| {
        row.label(tr(locale, "plate.reducer.label"));
        for (kind, wid, key) in [
            (PlateSourceReducerKind::ValueColumn, "import_plate.reducer.value_column", "plate.reducer.value_column"),
            (PlateSourceReducerKind::RowIndex, "import_plate.reducer.row_index", "plate.reducer.row_index"),
            (PlateSourceReducerKind::XWindowMean, "import_plate.reducer.x_window_mean", "plate.reducer.x_window_mean"),
            (PlateSourceReducerKind::Min, "import_plate.reducer.min", "plate.reducer.min"),
            (PlateSourceReducerKind::Max, "import_plate.reducer.max", "plate.reducer.max"),
        ] {
            let sel = ir.plate_source_reducer == kind;
            let lbl = tr(locale, key);
            let r = ui_kit::choice_pill(row, tokens, lbl, sel, true);
            FormCtx::modal(row, tokens, meta).record_modal(&r, wid, "radio", lbl, Some(sel.to_string()), true);
            if r.clicked() {
                update_ir(ir, intents, |n| n.plate_source_reducer = kind);
            }
        }
    });

    ui.add_space(4.0);
    match ir.plate_source_reducer {
        PlateSourceReducerKind::ValueColumn => {
            ui.horizontal_wrapped(|row| {
                row.label(tr(locale, "plate.value_column.label"));
                let ed = ui_kit::input_border_scope(row, tokens, |ui| {
                    ui.add(ui_kit::singleline_text_edit(&mut state.source_val_col_draft).hint_text("Net Area").desired_width(160.0))
                });
                FormCtx::modal(row, tokens, meta).record_modal(
                    &ed,
                    "import_plate.input.source_value_col",
                    "textbox",
                    tr(locale, "plate.value_column.label"),
                    Some(state.source_val_col_draft.clone()),
                    true,
                );
                if ed.changed() {
                    update_ir(ir, intents, |n| n.plate_source_value_column = state.source_val_col_draft.clone());
                }
            });
        }
        PlateSourceReducerKind::RowIndex => {
            ui.horizontal_wrapped(|row| {
                row.label(tr(locale, "plate.row_index.label"));
                let ed = ui_kit::input_border_scope(row, tokens, |ui| {
                    ui.add(ui_kit::singleline_text_edit(&mut state.source_row_draft).hint_text("0").desired_width(72.0))
                });
                FormCtx::modal(row, tokens, meta).record_modal(
                    &ed,
                    "import_plate.input.reducer_row_index",
                    "textbox",
                    tr(locale, "plate.row_index.label"),
                    Some(state.source_row_draft.clone()),
                    true,
                );
                let trimmed = state.source_row_draft.trim();
                let parsed_row = trimmed.parse::<usize>().ok();
                if ed.changed() {
                    if let Some(n_row) = parsed_row {
                        update_ir(ir, intents, |n| n.plate_source_row_index = n_row);
                    } else if trimmed.is_empty() {
                        update_ir(ir, intents, |n| n.plate_source_row_index = 0);
                    }
                }
                if !trimmed.is_empty() && parsed_row.is_none() {
                    row.colored_label(tokens.link_red, "Expected non-negative integer");
                }
            });
        }
        PlateSourceReducerKind::XWindowMean => {
            ui.horizontal_wrapped(|row| {
                row.label(tr(locale, "auc.x_min"));
                let e0 = ui_kit::input_border_scope(row, tokens, |ui| {
                    ui.add(ui_kit::singleline_text_edit(&mut state.source_xmin_draft).hint_text("0").desired_width(76.0))
                });
                FormCtx::modal(row, tokens, meta).record_modal(
                    &e0,
                    "import_plate.input.reducer_x_min",
                    "textbox",
                    tr(locale, "auc.x_min"),
                    Some(state.source_xmin_draft.clone()),
                    true,
                );
                let xmin_trimmed = state.source_xmin_draft.trim();
                let xmin_parsed = parse_localized_number_input(xmin_trimmed, &app.locale_preset);
                if e0.changed() {
                    if xmin_trimmed.is_empty() {
                        update_ir(ir, intents, |n| n.plate_source_x_min = None);
                    } else if let Some(v) = xmin_parsed {
                        update_ir(ir, intents, |n| n.plate_source_x_min = Some(v));
                    }
                }
                row.label(tr(locale, "auc.x_max"));
                let e1 = ui_kit::input_border_scope(row, tokens, |ui| {
                    ui.add(ui_kit::singleline_text_edit(&mut state.source_xmax_draft).hint_text("60").desired_width(76.0))
                });
                FormCtx::modal(row, tokens, meta).record_modal(
                    &e1,
                    "import_plate.input.reducer_x_max",
                    "textbox",
                    tr(locale, "auc.x_max"),
                    Some(state.source_xmax_draft.clone()),
                    true,
                );
                let xmax_trimmed = state.source_xmax_draft.trim();
                let xmax_parsed = parse_localized_number_input(xmax_trimmed, &app.locale_preset);
                if e1.changed() {
                    if xmax_trimmed.is_empty() {
                        update_ir(ir, intents, |n| n.plate_source_x_max = None);
                    } else if let Some(v) = xmax_parsed {
                        update_ir(ir, intents, |n| n.plate_source_x_max = Some(v));
                    }
                }
                if (!xmin_trimmed.is_empty() && xmin_parsed.is_none()) || (!xmax_trimmed.is_empty() && xmax_parsed.is_none()) {
                    row.colored_label(tokens.link_red, "Expected finite number");
                }
            });
        }
        PlateSourceReducerKind::Min | PlateSourceReducerKind::Max => {}
    }

    ui.add_space(4.0);
    ui.horizontal_wrapped(|row| {
        row.label(tr(locale, "plate.match_wells.label"));
        for (mw, wid, key) in [
            (PlateMatchWellsKind::ByWellId, "import_plate.match.by_well_id", "plate.match_wells.by_id"),
            (PlateMatchWellsKind::Positional, "import_plate.match.positional", "plate.match_wells.positional"),
        ] {
            let sel = ir.plate_match_wells == mw;
            let lbl = tr(locale, key);
            let r = ui_kit::choice_pill(row, tokens, lbl, sel, true);
            FormCtx::modal(row, tokens, meta).record_modal(&r, wid, "radio", lbl, Some(sel.to_string()), true);
            if r.clicked() {
                update_ir(ir, intents, |n| n.plate_match_wells = mw);
            }
        }
    });
}

#[allow(clippy::cast_precision_loss)]
fn render_plate_layout_subtab(ui: &mut Ui, rcx: &mut super::ShellRenderCtx<'_>, state: &mut PlateReshapeDraft, avail_w: f32, geom: PlateGeometry) {
    let ir = &rcx.app.grid.import_reshape;
    let rows = geom.rows();
    let cols = geom.cols();
    if state.roles_cache.geometry != Some(geom) || state.roles_cache.raw != ir.plate_roles {
        state.roles_cache.roles = materialize_plate_roles(&ir.plate_roles, geom);
        state.roles_cache.raw.clone_from(&ir.plate_roles);
        state.roles_cache.geometry = Some(geom);
    }
    let mut roles = state.roles_cache.roles.clone();

    // Clamp selection to active geometry
    if let Some((r, c)) = state.sel_anchor
        && (r >= rows || c >= cols)
    {
        state.sel_anchor = Some((0, 0));
        state.sel_focus = Some((0, 0));
    }
    let sel_rect = selected_plate_rect(state, rows, cols);
    let sel_summary = format_plate_selection_summary(geom, sel_rect);

    render_plate_role_toolbar_section(ui, rcx, &sel_summary, sel_rect, geom, &mut roles, state);

    if state.assign_role == PlateAssignRoleKind::Treatment {
        render_plate_treatment_and_dilution_section(ui, rcx, sel_rect, cols, &mut roles, state);
    }

    ui.add_space(6.0);
    render_plate_interactive_grid_section(ui, rcx, geom, sel_rect, &roles, state, avail_w);
}

fn render_plate_role_toolbar_section(
    ui: &mut Ui,
    rcx: &mut super::ShellRenderCtx<'_>,
    sel_summary: &str,
    sel_rect: Option<(usize, usize, usize, usize)>,
    geom: PlateGeometry,
    roles: &mut [PlateWellRole],
    state: &mut PlateReshapeDraft,
) {
    let ir = &rcx.app.grid.import_reshape;
    let tokens = rcx.tokens;
    let meta = &mut *rcx.meta;
    let intents = &mut *rcx.intents;
    let locale = tokens.locale;
    let rows = geom.rows();
    let cols = geom.cols();

    // 1. Compact assignment & dilution toolbar
    ui.horizontal_wrapped(|row| {
        row.label(RichText::new(sel_summary).strong().color(tokens.text_primary));
        let (all_btn, all_clicked) = ui_kit::secondary_button(row, tokens, None, ui_kit::ButtonSpec::new(tr(locale, "plate.sel.all")));
        if let Some(r) = all_btn.as_ref() {
            FormCtx::modal(row, tokens, meta).record_modal(r, "import_plate.sel.all", "button", tr(locale, "plate.sel.all"), None, true);
        }
        if all_clicked {
            state.sel_anchor = Some((0, 0));
            state.sel_focus = Some((rows - 1, cols - 1));
        }

        row.separator();
        for (kind, wid, key) in [
            (PlateAssignRoleKind::Treatment, "import_plate.assign.treatment", "plate.role.treatment"),
            (PlateAssignRoleKind::Blank, "import_plate.assign.blank", "plate.role.blank"),
            (PlateAssignRoleKind::PositiveControl, "import_plate.assign.pos_ctrl", "plate.role.positive_control"),
            (PlateAssignRoleKind::Excluded, "import_plate.assign.excluded", "plate.role.excluded"),
        ] {
            let active = state.assign_role == kind;
            let lbl = tr(locale, key);
            let r = ui_kit::choice_pill(row, tokens, lbl, active, true);
            FormCtx::modal(row, tokens, meta).record_modal(&r, wid, "radio", lbl, Some(active.to_string()), true);
            if r.clicked() {
                state.assign_role = kind;
                if kind != PlateAssignRoleKind::Treatment
                    && let Some((r0, r1, c0, c1)) = sel_rect
                {
                    let assigned = match kind {
                        PlateAssignRoleKind::Blank => PlateWellRole::Blank,
                        PlateAssignRoleKind::PositiveControl => PlateWellRole::PositiveControl,
                        PlateAssignRoleKind::Excluded | PlateAssignRoleKind::Treatment => PlateWellRole::Excluded,
                    };
                    for rr in r0..=r1 {
                        for cc in c0..=c1 {
                            roles[rr * cols + cc] = assigned.clone();
                        }
                    }
                    normalize_treatment_replicates(roles);
                    patch_roles(ir, intents, roles);
                }
            }
        }
    });
}

fn render_plate_treatment_and_dilution_section(
    ui: &mut Ui,
    rcx: &mut super::ShellRenderCtx<'_>,
    sel_rect: Option<(usize, usize, usize, usize)>,
    cols: usize,
    roles: &mut [PlateWellRole],
    state: &mut PlateReshapeDraft,
) {
    let app = rcx.app;
    let tokens = rcx.tokens;
    let meta = &mut *rcx.meta;
    let intents = &mut *rcx.intents;
    let ir = &app.grid.import_reshape;
    let locale = tokens.locale;

    ui.add_space(4.0);
    ui.horizontal_wrapped(|row| {
        row.label(tr(locale, "plate.group.label"));
        let g_ed = ui_kit::input_border_scope(row, tokens, |ui| {
            ui.add(ui_kit::singleline_text_edit(&mut state.group_draft).hint_text("Compound A").desired_width(104.0))
        });
        FormCtx::modal(row, tokens, meta).record_modal(
            &g_ed,
            "import_plate.input.group_name",
            "textbox",
            tr(locale, "plate.group.label"),
            Some(state.group_draft.clone()),
            true,
        );
        row.label(tr(locale, "plate.const_x.label"));
        let x_ed = ui_kit::input_border_scope(row, tokens, |ui| {
            ui.add(ui_kit::singleline_text_edit(&mut state.const_x_draft).hint_text("0").desired_width(64.0))
        });
        FormCtx::modal(row, tokens, meta).record_modal(
            &x_ed,
            "import_plate.input.const_x",
            "textbox",
            tr(locale, "plate.const_x.label"),
            Some(state.const_x_draft.clone()),
            true,
        );
        let const_x = parse_plate_f64(&state.const_x_draft, &app.locale_preset);
        if const_x.is_none() {
            row.label(RichText::new("\u{26a0}").color(tokens.error));
        }
        let apply_enabled = sel_rect.is_some() && const_x.is_some();
        let (apply_btn, apply_clicked) =
            ui_kit::secondary_button(row, tokens, None, ui_kit::ButtonSpec::new(tr(locale, "plate.btn.apply_role")).with_enabled(apply_enabled));
        if let Some(r) = apply_btn.as_ref() {
            FormCtx::modal(row, tokens, meta).record_modal(
                r,
                "import_plate.btn.apply_treatment",
                "button",
                tr(locale, "plate.btn.apply_role"),
                None,
                apply_enabled,
            );
        }
        if apply_clicked
            && let Some((r0, r1, c0, c1)) = sel_rect
            && let Some(x_val) = const_x
        {
            let group = state.group_draft.trim();
            let group_name = if group.is_empty() { String::from("Sample") } else { group.to_owned() };
            for rr in r0..=r1 {
                for cc in c0..=c1 {
                    roles[rr * cols + cc] = PlateWellRole::Treatment { group_name: group_name.clone(), dilution_x: x_val, replicate: 0 };
                }
            }
            normalize_treatment_replicates(roles);
            patch_roles(ir, intents, roles);
        }
    });

    ui.add_space(4.0);
    ui.horizontal_wrapped(|row| {
        row.label(RichText::new(tr(locale, "plate.dilution.label")).strong());
        for (axis, wid, key) in [
            (PlateDilutionAxis::AlongRows, "import_plate.dilution.dir.row", "plate.dilution.rows"),
            (PlateDilutionAxis::AlongCols, "import_plate.dilution.dir.col", "plate.dilution.cols"),
        ] {
            let lbl = tr(locale, key);
            let r = ui_kit::choice_pill(row, tokens, lbl, state.dilution_axis == axis, true);
            FormCtx::modal(row, tokens, meta).record_modal(&r, wid, "radio", lbl, Some((state.dilution_axis == axis).to_string()), true);
            if r.clicked() {
                state.dilution_axis = axis;
            }
        }
        for (scale, wid, key) in [
            (PlateDilutionScale::Linear, "import_plate.dilution.mode.linear", "plate.dilution.linear"),
            (PlateDilutionScale::Multiplicative, "import_plate.dilution.mode.mult", "plate.dilution.multiplicative"),
        ] {
            let lbl = tr(locale, key);
            let r = ui_kit::choice_pill(row, tokens, lbl, state.dilution_scale == scale, true);
            FormCtx::modal(row, tokens, meta).record_modal(&r, wid, "radio", lbl, Some((state.dilution_scale == scale).to_string()), true);
            if r.clicked() {
                state.dilution_scale = scale;
            }
        }
        row.label(tr(locale, "plate.dilution.start"));
        let s_ed = ui_kit::input_border_scope(row, tokens, |ui| {
            ui.add(ui_kit::singleline_text_edit(&mut state.dilution_start_draft).hint_text("-6").desired_width(58.0))
        });
        FormCtx::modal(row, tokens, meta).record_modal(
            &s_ed,
            "import_plate.input.dilution_start",
            "textbox",
            tr(locale, "plate.dilution.start"),
            Some(state.dilution_start_draft.clone()),
            true,
        );
        row.label(tr(locale, "plate.dilution.step"));
        let st_ed = ui_kit::input_border_scope(row, tokens, |ui| {
            ui.add(ui_kit::singleline_text_edit(&mut state.dilution_step_draft).hint_text("-1").desired_width(58.0))
        });
        FormCtx::modal(row, tokens, meta).record_modal(
            &st_ed,
            "import_plate.input.dilution_step",
            "textbox",
            tr(locale, "plate.dilution.step"),
            Some(state.dilution_step_draft.clone()),
            true,
        );
        let dilution_vals =
            (parse_plate_f64(&state.dilution_start_draft, &app.locale_preset), parse_plate_f64(&state.dilution_step_draft, &app.locale_preset));
        if dilution_vals.0.is_none() || dilution_vals.1.is_none() {
            row.label(RichText::new("\u{26a0}").color(tokens.error));
        }
        let fill_enabled = sel_rect.is_some() && dilution_vals.0.is_some() && dilution_vals.1.is_some();
        let (fill_btn, fill_clicked) =
            ui_kit::secondary_button(row, tokens, None, ui_kit::ButtonSpec::new(tr(locale, "plate.btn.fill_dilution")).with_enabled(fill_enabled));
        if let Some(r) = fill_btn.as_ref() {
            FormCtx::modal(row, tokens, meta).record_modal(
                r,
                "import_plate.btn.fill_dilution",
                "button",
                tr(locale, "plate.btn.fill_dilution"),
                None,
                fill_enabled,
            );
        }
        if fill_clicked
            && let Some((r0, r1, c0, c1)) = sel_rect
            && let (Some(start_x), Some(step_x)) = dilution_vals
        {
            let group = state.group_draft.trim();
            let group_name = if group.is_empty() { String::from("Sample") } else { group.to_owned() };
            for rr in r0..=r1 {
                for cc in c0..=c1 {
                    let k = match state.dilution_axis {
                        PlateDilutionAxis::AlongRows => cc - c0,
                        PlateDilutionAxis::AlongCols => rr - r0,
                    };
                    #[allow(clippy::cast_precision_loss)]
                    let x_val = match state.dilution_scale {
                        PlateDilutionScale::Linear => start_x + (k as f64) * step_x,
                        PlateDilutionScale::Multiplicative => {
                            let exp = i32::try_from(k).unwrap_or(i32::MAX);
                            start_x * step_x.powi(exp)
                        }
                    };
                    if x_val.is_finite() {
                        roles[rr * cols + cc] = PlateWellRole::Treatment { group_name: group_name.clone(), dilution_x: x_val, replicate: 0 };
                    }
                }
            }
            normalize_treatment_replicates(roles);
            patch_roles(ir, intents, roles);
        }
    });
}

#[allow(clippy::cast_precision_loss)]
fn render_plate_interactive_grid_section(
    ui: &mut Ui,
    rcx: &mut super::ShellRenderCtx<'_>,
    geom: PlateGeometry,
    sel_rect: Option<(usize, usize, usize, usize)>,
    roles: &[PlateWellRole],
    state: &mut PlateReshapeDraft,
    avail_w: f32,
) {
    let tokens = rcx.tokens;
    let locale_preset = &rcx.app.locale_preset;
    let meta = &mut *rcx.meta;
    let rows = geom.rows();
    let cols = geom.cols();
    // 2. Interactive color-coded 8x12 / 16x24 plate grid inside a bounded scroll area.
    let cell_w: f32 = if geom == PlateGeometry::Wells384 { 38.0 } else { 54.0 };
    let cell_h: f32 = if geom == PlateGeometry::Wells384 { 24.0 } else { 26.0 };
    let hdr_w: f32 = 24.0;
    let hdr_h: f32 = 24.0;
    let gap: f32 = 2.0;

    let pointer_down = ui.input(|i| i.pointer.primary_down());
    let shift_down = ui.input(|i| i.modifiers.shift);
    let ptr_pos = ui.input(|i| i.pointer.interact_pos().or_else(|| i.pointer.latest_pos()));
    if !pointer_down {
        state.dragging = false;
    }

    egui::ScrollArea::both()
        .id_salt(("plate_map_grid_scroll", rows, cols))
        .max_width((avail_w - 16.0).max(200.0))
        .max_height(260.0)
        .auto_shrink([false, false])
        .show(ui, |grid_ui| {
            let total_w = hdr_w + (cols as f32) * (cell_w + gap);
            let total_h = hdr_h + (rows as f32) * (cell_h + gap);
            let (origin_rect, _) = grid_ui.allocate_exact_size(vec2(total_w, total_h), Sense::hover());
            let ox = origin_rect.min.x;
            let oy = origin_rect.min.y;

            // Column headers (1..=12 / 1..=24) — click selects whole column
            for c in 0..cols {
                let x = ox + hdr_w + (c as f32) * (cell_w + gap);
                let rect = Rect::from_min_size(pos2(x, oy), vec2(cell_w, hdr_h));
                let resp = grid_ui.interact(rect, Id::unique(("plate_col_hdr", c)), Sense::click());
                if grid_ui.is_rect_visible(rect) {
                    let bg = if resp.hovered() { tokens.hover_bg } else { tokens.header_bg };
                    grid_ui.painter().rect_filled(rect, CornerRadius::same(2), bg);
                    grid_ui.painter().text(
                        rect.center(),
                        egui::Align2::CENTER_CENTER,
                        format!("{:02}", c + 1),
                        FontId::proportional(tokens.metrics.font_ui_small_pt),
                        tokens.text_muted,
                    );
                }
                if resp.clicked() {
                    state.sel_anchor = Some((0, c));
                    state.sel_focus = Some((rows - 1, c));
                }
            }

            // Row headers (A..H / A..P) — click selects whole row
            for r in 0..rows {
                let y = oy + hdr_h + (r as f32) * (cell_h + gap);
                let rect = Rect::from_min_size(pos2(ox, y), vec2(hdr_w, cell_h));
                let resp = grid_ui.interact(rect, Id::unique(("plate_row_hdr", r)), Sense::click());
                let row_ch = char::from(b'A'.saturating_add(u8::try_from(r).unwrap_or(0)));
                if grid_ui.is_rect_visible(rect) {
                    let bg = if resp.hovered() { tokens.hover_bg } else { tokens.header_bg };
                    grid_ui.painter().rect_filled(rect, CornerRadius::same(2), bg);
                    grid_ui.painter().text(
                        rect.center(),
                        egui::Align2::CENTER_CENTER,
                        row_ch.to_string(),
                        FontId::proportional(tokens.metrics.font_ui_small_pt),
                        tokens.text_muted,
                    );
                }
                if resp.clicked() {
                    state.sel_anchor = Some((r, 0));
                    state.sel_focus = Some((r, cols - 1));
                }
            }

            // Interactive color-coded wells (`role: "gridcell"` for WCAG/budget compliance)
            for r in 0..rows {
                let y = oy + hdr_h + (r as f32) * (cell_h + gap);
                for c in 0..cols {
                    let x = ox + hdr_w + (c as f32) * (cell_w + gap);
                    let rect = Rect::from_min_size(pos2(x, y), vec2(cell_w, cell_h));
                    let resp = grid_ui.interact(rect, Id::unique(("plate_well", r, c)), Sense::click_and_drag());
                    let visible = grid_ui.is_rect_visible(rect);
                    let well_label = if visible { geom.well_label(r, c).unwrap_or_else(|_| format!("R{r}C{c}")) } else { String::new() };
                    let role = &roles[r * cols + c];
                    let is_sel = sel_rect.is_some_and(|(r0, r1, c0, c1)| (r0..=r1).contains(&r) && (c0..=c1).contains(&c));

                    if visible {
                        let fill = match role {
                            PlateWellRole::Excluded => tokens.panel_bg,
                            PlateWellRole::Blank => blend_tint(tokens.surface_bg, tokens.text_muted, 0.20),
                            PlateWellRole::PositiveControl => blend_tint(tokens.surface_bg, tokens.link_green, 0.28),
                            PlateWellRole::Treatment { group_name, .. } => {
                                let base_hue = OKABE_ITO_SERIES_PALETTE[group_color_index(group_name)];
                                blend_tint(tokens.surface_bg, base_hue, 0.28)
                            }
                        };
                        let border = if is_sel {
                            Stroke::new(2.0, tokens.accent)
                        } else if resp.hovered() {
                            Stroke::new(1.5, tokens.text_primary)
                        } else {
                            Stroke::new(1.0, tokens.border)
                        };
                        grid_ui.painter().rect_filled(rect, CornerRadius::same(3), fill);
                        grid_ui.painter().rect_stroke(rect, CornerRadius::same(3), border, StrokeKind::Inside);
                        let tag = compact_well_tag(role, &well_label, locale_preset);
                        grid_ui.painter().with_clip_rect(rect.shrink(1.0)).text(
                            rect.center(),
                            egui::Align2::CENTER_CENTER,
                            tag,
                            FontId::proportional(tokens.metrics.font_ui_small_pt),
                            if matches!(role, PlateWellRole::Excluded) { tokens.text_muted } else { tokens.text_primary },
                        );
                    }

                    if visible && resp.hovered() {
                        let _ = ui_kit::show_tooltip(&resp, tokens, ui_kit::TooltipSpec::new(&role_tooltip(role, &well_label, locale_preset)));
                    }
                    if resp.is_pointer_button_down_on() && grid_ui.input(|i| i.pointer.primary_pressed()) {
                        if shift_down && state.sel_anchor.is_some() {
                            state.sel_focus = Some((r, c));
                        } else {
                            state.sel_anchor = Some((r, c));
                            state.sel_focus = Some((r, c));
                            state.dragging = true;
                        }
                    } else if state.dragging
                        && pointer_down
                        && let Some(p) = ptr_pos
                        && rect.contains(p)
                    {
                        state.sel_focus = Some((r, c));
                    } else if resp.clicked() {
                        if shift_down && state.sel_anchor.is_some() {
                            state.sel_focus = Some((r, c));
                        } else {
                            state.sel_anchor = Some((r, c));
                            state.sel_focus = Some((r, c));
                        }
                    }

                    if visible {
                        let wid = format!("import_plate.well.{well_label}");
                        let tip_val = role_tooltip(role, &well_label, locale_preset);
                        FormCtx::modal(grid_ui, tokens, meta).record_modal(&resp, &wid, "gridcell", &well_label, Some(tip_val), true);
                    }
                }
            }
        });
}

fn render_plate_grids_io_subtab(
    ui: &mut Ui,
    app: &UiApp,
    state: &mut PlateReshapeDraft,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
    avail_w: f32,
) {
    let locale = tokens.locale;
    let doc = app.document();
    let ir = &app.grid.import_reshape;

    let external_allowed = !matches!(app.session().path_policy(), ExternalPathPolicy::RejectExternal);
    let external_disabled_reason = (!external_allowed).then_some(tr(locale, "import_preview.err.external_paths_disabled"));

    // Section A: Save / Load .cbplate
    ui.label(RichText::new(tr(locale, "plate.cbplate.section")).strong().color(tokens.text_primary));
    ui.horizontal_wrapped(|row| {
        row.label(tr(locale, "plate.cbplate.path"));
        let path_ed = ui_kit::input_border_scope(row, tokens, |ui| {
            ui.add_enabled(
                external_allowed,
                ui_kit::singleline_text_edit(&mut state.cbplate_path_draft)
                    .hint_text("layout.cbplate")
                    .desired_width((avail_w - 280.0).clamp_or_lo(140.0, 340.0)),
            )
        });
        FormCtx::modal(row, tokens, meta).record_modal_entry(
            &path_ed,
            crate::egui_shell::FrameInspectEntryInput::new("import_plate.input.cbplate_path", "textbox", tr(locale, "plate.cbplate.path"))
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
        row.label(tr(locale, "plate.blank_labels.label"));
        let b_ed = ui_kit::input_border_scope(row, tokens, |ui| {
            ui.add(ui_kit::singleline_text_edit(&mut state.blank_labels_draft).hint_text("Buffer, Blank").desired_width(140.0))
        });
        FormCtx::modal(row, tokens, meta).record_modal(
            &b_ed,
            "import_plate.input.blank_labels",
            "textbox",
            tr(locale, "plate.blank_labels.label"),
            Some(state.blank_labels_draft.clone()),
            true,
        );
        if b_ed.changed() {
            update_ir(ir, intents, |n| n.plate_blank_labels = parse_label_csv(&state.blank_labels_draft));
        }
        row.label(tr(locale, "plate.pos_ctrl_labels.label"));
        let p_ed = ui_kit::input_border_scope(row, tokens, |ui| {
            ui.add(ui_kit::singleline_text_edit(&mut state.pos_ctrl_labels_draft).hint_text("PosCtrl").desired_width(140.0))
        });
        FormCtx::modal(row, tokens, meta).record_modal(
            &p_ed,
            "import_plate.input.pos_ctrl_labels",
            "textbox",
            tr(locale, "plate.pos_ctrl_labels.label"),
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
                    if menu.add(super::ui_kit::egui_button(menu, &ds.title, super::ui_kit::ButtonRole::Toggle, sel)).clicked() {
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
                    .add(super::ui_kit::egui_button(
                        menu,
                        tr(locale, "plate.x_sheet.none"),
                        super::ui_kit::ButtonRole::Toggle,
                        state.x_grid_sheet_draft.is_none(),
                    ))
                    .clicked()
                {
                    state.x_grid_sheet_draft = None;
                    update_ir(ir, intents, |n| n.plate_x_grid_sheet_id = None);
                }
                for ds in &doc.data_sheets {
                    let sel = state.x_grid_sheet_draft.as_deref() == Some(ds.id.as_str());
                    if menu.add(super::ui_kit::egui_button(menu, &ds.title, super::ui_kit::ButtonRole::Toggle, sel)).clicked() {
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

        let (load_sh_btn, load_sh_clicked) = ui_kit::secondary_button(
            row,
            tokens,
            None,
            ui_kit::ButtonSpec::new(tr(locale, "plate.btn.load_sheet")).with_enabled(state.layout_sheet_draft.is_some()),
        );
        let has_layout = state.layout_sheet_draft.is_some();
        if let Some(r) = load_sh_btn.as_ref() {
            FormCtx::modal(row, tokens, meta).record_modal(
                r,
                "import_plate.btn.load_layout_sheet",
                "button",
                tr(locale, "plate.btn.load_sheet"),
                None,
                has_layout,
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
            v.label(tr(locale, "plate.label_grid.label"));
            let lg = ui_kit::input_border_scope(v, tokens, |ui| {
                ui.add(
                    super::ui_kit::multiline_text_edit(&mut state.label_grid_draft)
                        .hint_text("8×12 or 16×24 labels")
                        .desired_rows(3)
                        .desired_width(half_w),
                )
            });
            FormCtx::modal(v, tokens, meta).record_modal(
                &lg,
                "import_plate.input.label_grid",
                "textbox",
                tr(locale, "plate.label_grid.label"),
                Some(state.label_grid_draft.clone()),
                true,
            );
        });
        cols_ui.vertical(|v| {
            v.label(tr(locale, "plate.x_grid.label"));
            let xg = ui_kit::input_border_scope(v, tokens, |ui| {
                ui.add(
                    super::ui_kit::multiline_text_edit(&mut state.x_grid_draft)
                        .hint_text("Optional 8×12 / 16×24 X values")
                        .desired_rows(3)
                        .desired_width(half_w),
                )
            });
            FormCtx::modal(v, tokens, meta).record_modal(
                &xg,
                "import_plate.input.x_grid",
                "textbox",
                tr(locale, "plate.x_grid.label"),
                Some(state.x_grid_draft.clone()),
                true,
            );
        });
    });

    ui.add_space(4.0);
    let (apply_grids_btn, apply_grids_clicked) = ui_kit::secondary_button(
        ui,
        tokens,
        None,
        ui_kit::ButtonSpec::new(tr(locale, "plate.btn.apply_grids")).with_enabled(!state.label_grid_draft.trim().is_empty()),
    );
    if let Some(r) = apply_grids_btn.as_ref() {
        FormCtx::modal(ui, tokens, meta).record_modal(
            r,
            "import_plate.btn.apply_grids",
            "button",
            tr(locale, "plate.btn.apply_grids"),
            None,
            !state.label_grid_draft.trim().is_empty(),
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

struct PlateSourceCandidate {
    id: String,
    display: String,
    is_mv: bool,
    mv_numeric_cols: Vec<String>,
}

fn collect_plate_source_candidates(app: &UiApp) -> Vec<PlateSourceCandidate> {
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

fn first_eligible_plate_source(app: &UiApp) -> Option<(String, bool)> {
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
        if let Some(pos) = cols.iter().position(|c| preferred.iter().any(|p| p.eq_ignore_ascii_case(c.trim()))) {
            let chosen = cols.remove(pos);
            cols.insert(0, chosen);
        }
        (true, cols)
    } else {
        (false, Vec::new())
    }
}

fn selected_plate_rect(state: &PlateReshapeDraft, rows: usize, cols: usize) -> Option<(usize, usize, usize, usize)> {
    let a = state.sel_anchor?;
    let f = state.sel_focus.unwrap_or(a);
    let r0 = a.0.min(f.0).min(rows.saturating_sub(1));
    let r1 = a.0.max(f.0).min(rows.saturating_sub(1));
    let c0 = a.1.min(f.1).min(cols.saturating_sub(1));
    let c1 = a.1.max(f.1).min(cols.saturating_sub(1));
    Some((r0, r1, c0, c1))
}

fn format_plate_selection_summary(geom: PlateGeometry, rect: Option<(usize, usize, usize, usize)>) -> String {
    let Some((r0, r1, c0, c1)) = rect else {
        return String::from("No wells selected");
    };
    let start = geom.well_label(r0, c0).unwrap_or_default();
    let end = geom.well_label(r1, c1).unwrap_or_default();
    let count = (r1 - r0 + 1) * (c1 - c0 + 1);
    if start == end { format!("Selected: {start} (1 well)") } else { format!("Selected: {start}:{end} ({count} wells)") }
}

fn parse_plate_f64(raw: &str, preset: &LocalePreset) -> Option<f64> {
    parse_localized_number_input(raw.trim(), preset).filter(|v| v.is_finite())
}

/// Convert a [`TableKind`] into the transform crate's [`curvebook_transform::TargetArchetypeKind`].
#[must_use]
pub(crate) const fn to_target_archetype_kind(kind: TableKind) -> curvebook_transform::TargetArchetypeKind {
    match kind {
        TableKind::Xy => curvebook_transform::TargetArchetypeKind::Xy,
        TableKind::Column => curvebook_transform::TargetArchetypeKind::Column,
        TableKind::MultipleVariables => curvebook_transform::TargetArchetypeKind::MultipleVariables,
        TableKind::Contingency => curvebook_transform::TargetArchetypeKind::Contingency,
        _ => curvebook_transform::TargetArchetypeKind::Grouped,
    }
}
