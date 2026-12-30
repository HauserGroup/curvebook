//! Metadata & Hooks studio surface (`InfoSheet` typed constant editor + downstream `Referenced By` jump list).

use curvebook_doc::{ConstantValue, InfoSheet, ProjectDocument, SheetSection};
use egui::{CornerRadius, FontId, Pos2, Rect, Sense, Vec2, WidgetInfo};
use serde_json::json;

use crate::UiApp;
use crate::egui_shell::form_ctx::FormCtx;
use crate::egui_shell::{FrameInspectMeta, PendingUiIntents, widgets};
use crate::grid_view::parse_localized_number_input;
use crate::i18n::tr;

use super::helpers::{StudioButtonSpec, StudioChipSpec, effective_disabled_reason, studio_chip, studio_full_button};
use super::{InfoDownstreamRef, TrailingStudioContext, TrailingStudioEguiState};

/// Scan `ProjectDocument` for every downstream sheet referencing constants or notes from `info`,
/// delegating to the unified `info_view::build_info_sheet_ref_index` scanner (`CB-487`).
#[must_use]
pub fn collect_info_downstream_references(doc: &ProjectDocument, info: &InfoSheet) -> Vec<InfoDownstreamRef> {
    crate::egui_shell::info_view::build_info_sheet_ref_index(doc, info).downstream_refs
}

fn ensure_cached_info_refs<'a>(
    state: &'a mut TrailingStudioEguiState,
    doc: &ProjectDocument,
    info: &InfoSheet,
    mutation_seq: u64,
) -> &'a [InfoDownstreamRef] {
    let refs_key = (info.id.clone(), mutation_seq);
    if state.info.refs_cache_key.as_ref() != Some(&refs_key) {
        state.info.refs_cached = collect_info_downstream_references(doc, info);
        state.info.refs_cache_key = Some(refs_key);
    }
    &state.info.refs_cached
}

fn constant_kind_code(val: &ConstantValue) -> u8 {
    match val {
        ConstantValue::Number(_) | ConstantValue::Empty => 0,
        ConstantValue::Text(_) => 1,
        ConstantValue::Date(_) => 2,
    }
}

fn constant_draft_matches_existing(
    info: &InfoSheet,
    name_draft: &str,
    raw_val: &str,
    units_draft: &str,
    kind_draft: u8,
    parsed_num: Option<f64>,
    locale_preset: &crate::i18n::LocalePreset,
) -> bool {
    let trimmed_name = name_draft.trim();
    let Some(existing) = info.get_constant(trimmed_name) else {
        return false;
    };
    if existing.name != trimmed_name {
        return false;
    }
    let trimmed_units = units_draft.trim();
    let expected_units = (!trimmed_units.is_empty()).then_some(trimmed_units);
    if existing.units.as_deref().map(str::trim).filter(|u| !u.is_empty()) != expected_units {
        return false;
    }
    if raw_val.is_empty() {
        return matches!(existing.value, ConstantValue::Empty);
    }
    match (kind_draft, &existing.value) {
        (0, ConstantValue::Number(v)) => {
            parsed_num.is_some_and(|n| n == *v)
                || crate::egui_shell::info_view::format_localized_constant_value(&existing.value, locale_preset).trim() == raw_val
        }
        (1, ConstantValue::Text(s)) => s == raw_val,
        (2, ConstantValue::Date(s)) => s == raw_val,
        _ => false,
    }
}

fn build_info_constant_payload(
    sheet_id: &str,
    name_draft: &str,
    raw_val: &str,
    units_draft: &str,
    kind_draft: u8,
    parsed_num: Option<f64>,
) -> serde_json::Value {
    let kind_str = match kind_draft {
        1 => "text",
        2 => "date",
        _ => "number",
    };
    let val_json = if raw_val.is_empty() {
        serde_json::Value::Null
    } else if kind_draft == 0 {
        parsed_num.map_or_else(|| json!(raw_val), |n| json!(n))
    } else {
        json!(raw_val)
    };
    let units_val = if units_draft.trim().is_empty() { serde_json::Value::Null } else { json!(units_draft.trim()) };
    let val_is_null = val_json.is_null();
    let mut payload = serde_json::Map::new();
    payload.insert(String::from("sheet_id"), json!(sheet_id));
    payload.insert(String::from("name"), json!(name_draft.trim()));
    payload.insert(String::from("value"), val_json);
    payload.insert(String::from("units"), units_val);
    if !val_is_null {
        payload.insert(String::from("kind"), json!(kind_str));
    }
    serde_json::Value::Object(payload)
}

pub(super) fn render_metadata_hooks_studio(
    ui: &mut egui::Ui,
    app: &UiApp,
    info: &InfoSheet,
    state: &mut TrailingStudioEguiState,
    ctx_in: TrailingStudioContext<'_>,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) -> usize {
    let (name_id, val_id, units_id) = render_info_constants_selector_and_sync(ui, app, info, state, &ctx_in, meta);
    let mut rcx = crate::egui_shell::ShellRenderCtx::new(app, ctx_in.tokens, meta, intents, crate::inspect::ZLayer::Workspace);
    render_info_constant_editor_section(ui, &mut rcx, info, state, &ctx_in, (name_id, val_id, units_id));
    render_info_references_and_hook_browser_section(ui, app, info, state, &ctx_in, meta, intents)
}

fn render_info_constants_selector_and_sync(
    ui: &mut egui::Ui,
    app: &UiApp,
    info: &InfoSheet,
    state: &mut TrailingStudioEguiState,
    ctx_in: &TrailingStudioContext<'_>,
    meta: &mut FrameInspectMeta,
) -> (egui::Id, egui::Id, egui::Id) {
    let tokens = ctx_in.tokens;
    let locale = tokens.locale;

    widgets::subheader_name(ui, tr(locale, "inspector.info.constants_hooks"));
    if state.info.selected_constant.as_ref().is_none_or(|name| info.get_constant(name).is_none()) {
        state.info.selected_constant = info.constants.first().map(|c| c.name.clone());
    }

    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = Vec2::new(4.0, 4.0);
        let max_w = ui.available_width();
        for (idx, c) in info.constants.iter().enumerate() {
            let selected = state.info.selected_constant.as_deref().is_some_and(|sel| sel.eq_ignore_ascii_case(&c.name));
            let val_text = c.value.display_text();
            let full_lbl = if val_text.is_empty() { c.name.clone() } else { format!("{} = {val_text}", c.name) };
            let (lbl, tip) = if full_lbl.chars().count() <= 24 { (full_lbl, String::new()) } else { (c.name.clone(), full_lbl) };
            let wid = format!("inspector.info.const.{idx}");
            if studio_chip(
                ui,
                tokens,
                meta,
                &StudioChipSpec {
                    label: &lbl,
                    tooltip: &tip,
                    max_w,
                    selected,
                    pick_one: true,
                    enabled: ctx_in.enabled,
                    border: crate::egui_shell::ui_kit::ButtonBorder::None,
                    operand_highlight: None,
                    widget_id: &wid,
                    role: "button",
                    command_id: None,
                    disabled_reason: None,
                },
            ) {
                state.info.selected_constant = Some(c.name.clone());
                state.info.synced_key = None;
            }
        }
    });

    let sel_key = state.info.selected_constant.clone().unwrap_or_default();
    let name_id = egui::Id::unique(("inspector_info_name", info.id.as_str()));
    let val_id = egui::Id::unique(("inspector_info_val", info.id.as_str()));
    let units_id = egui::Id::unique(("inspector_info_units", info.id.as_str()));
    let any_info_input_focused = ui.ctx().memory(|m| m.has_focus(name_id) || m.has_focus(val_id) || m.has_focus(units_id));
    let dec_sep = app.locale_preset.decimal_separator;
    let sheet_const_or_locale_changed =
        state.info.synced_key.as_ref().is_none_or(|(sid, nm, sep)| sid != &info.id || !nm.eq_ignore_ascii_case(&sel_key) || *sep != dec_sep);
    let seq_changed = state.info.synced_mutation_seq != app.mutation_seq();
    if sheet_const_or_locale_changed || (seq_changed && !any_info_input_focused) {
        state.info.synced_key = Some((info.id.clone(), sel_key.clone(), dec_sep));
        state.info.synced_mutation_seq = app.mutation_seq();
        if let Some(c) = info.get_constant(&sel_key) {
            state.info.name_draft = c.name.clone();
            state.info.value_draft = crate::egui_shell::info_view::format_localized_constant_value(&c.value, &app.locale_preset);
            state.info.units_draft = c.units.clone().unwrap_or_default();
            state.info.kind_draft = constant_kind_code(&c.value);
        } else {
            state.info.name_draft.clear();
            state.info.value_draft.clear();
            state.info.units_draft.clear();
            state.info.kind_draft = 0;
        }
    }

    (name_id, val_id, units_id)
}

fn render_info_constant_editor_section(
    ui: &mut egui::Ui,
    rcx: &mut crate::egui_shell::ShellRenderCtx<'_>,
    info: &InfoSheet,
    state: &mut TrailingStudioEguiState,
    ctx_in: &TrailingStudioContext<'_>,
    input_ids: (egui::Id, egui::Id, egui::Id),
) {
    let app = rcx.app;
    let meta = &mut *rcx.meta;
    let intents = &mut *rcx.intents;
    let (name_id, val_id, units_id) = input_ids;
    let tokens = ctx_in.tokens;
    let locale = tokens.locale;

    ui.add_space(4.0);
    let disabled_reason = effective_disabled_reason(ctx_in.enabled, None, locale);
    let const_name_lbl = tr(locale, "inspector.info.constant_name");
    crate::egui_shell::ui_kit::input_border_scope(ui, tokens, |ui| {
        let name_resp = ui.add_enabled(
            ctx_in.enabled,
            crate::egui_shell::ui_kit::singleline_text_edit(&mut state.info.name_draft)
                .id(name_id)
                .desired_width(ui.available_width())
                .hint_text(const_name_lbl),
        );
        FormCtx::workspace(ui, tokens, meta).record_response(
            &name_resp,
            crate::egui_shell::FrameInspectEntryInput::new("inspector.info.name_input", "textbox", const_name_lbl)
                .value(Some(json!(state.info.name_draft)))
                .enabled(ctx_in.enabled)
                .disabled_reason(disabled_reason),
        );
        let val_resp = ui.add_enabled(
            ctx_in.enabled,
            crate::egui_shell::ui_kit::singleline_text_edit(&mut state.info.value_draft)
                .id(val_id)
                .desired_width(ui.available_width())
                .hint_text(tr(locale, "inspector.info.value_hint")),
        );
        FormCtx::workspace(ui, tokens, meta).record_response(
            &val_resp,
            crate::egui_shell::FrameInspectEntryInput::new("inspector.info.value_input", "textbox", tr(locale, "inspector.info.constant_value"))
                .value(Some(json!(state.info.value_draft)))
                .enabled(ctx_in.enabled)
                .disabled_reason(disabled_reason),
        );
        let units_resp = ui.add_enabled(
            ctx_in.enabled,
            crate::egui_shell::ui_kit::singleline_text_edit(&mut state.info.units_draft)
                .id(units_id)
                .desired_width(ui.available_width())
                .hint_text(tr(locale, "inspector.info.units_hint")),
        );
        FormCtx::workspace(ui, tokens, meta).record_response(
            &units_resp,
            crate::egui_shell::FrameInspectEntryInput::new("inspector.info.units_input", "textbox", tr(locale, "inspector.info.units"))
                .value(Some(json!(state.info.units_draft)))
                .enabled(ctx_in.enabled)
                .disabled_reason(disabled_reason),
        );
    });

    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = Vec2::new(4.0, 4.0);
        for (idx, kind_lbl) in
            [(0u8, tr(locale, "inspector.info.kind_number")), (1, tr(locale, "inspector.text")), (2, tr(locale, "inspector.info.kind_date"))]
        {
            let wid = format!("inspector.info.kind.{idx}");
            if studio_chip(
                ui,
                tokens,
                meta,
                &StudioChipSpec {
                    label: kind_lbl,
                    tooltip: tr(locale, "studio.tip.const_kind"),
                    max_w: 88.0,
                    selected: state.info.kind_draft == idx,
                    pick_one: true,
                    enabled: ctx_in.enabled,
                    border: crate::egui_shell::ui_kit::ButtonBorder::None,
                    operand_highlight: None,
                    widget_id: &wid,
                    role: "button",
                    command_id: None,
                    disabled_reason: None,
                },
            ) {
                state.info.kind_draft = idx;
            }
        }
    });

    let name_ok = !state.info.name_draft.trim().is_empty();
    let raw_val = state.info.value_draft.trim();
    let parsed_num = (state.info.kind_draft == 0 && !raw_val.is_empty()).then(|| parse_localized_number_input(raw_val, &app.locale_preset)).flatten();
    let num_ok = state.info.kind_draft != 0 || raw_val.is_empty() || parsed_num.is_some();
    let date_ok = state.info.kind_draft != 2 || raw_val.is_empty() || crate::egui_shell::info_view::is_valid_iso_date(raw_val);
    let value_ok = num_ok && date_ok;
    if !value_ok {
        let err_lbl = if !date_ok { "Expected ISO date YYYY-MM-DD" } else { "Expected finite number" };
        let err_resp = ui.colored_label(tokens.link_red, err_lbl);
        FormCtx::workspace(ui, tokens, meta)
            .record_response(&err_resp, crate::egui_shell::FrameInspectEntryInput::new("inspector.info.value_error", "text", err_lbl));
    }
    let save_disabled_reason = if !name_ok {
        Some(tr(locale, "studio.disabled.const_name_empty"))
    } else if !date_ok {
        Some(tr(locale, "studio.disabled.const_date_format"))
    } else if !value_ok {
        Some(tr(locale, "studio.disabled.const_num_finite"))
    } else {
        None
    };
    ui.add_space(4.0);
    if studio_full_button(
        ui,
        tokens,
        meta,
        &StudioButtonSpec {
            label: tr(locale, "inspector.info.save_constant"),
            tooltip: tr(locale, "studio.tip.save_constant"),
            selected: false,
            pick_one: false,
            enabled: ctx_in.enabled && name_ok && value_ok,
            primary: true,
            widget_id: "inspector.info.save_const",
            command_id: Some("info.setConstant"),
            disabled_reason: save_disabled_reason,
        },
    ) && !constant_draft_matches_existing(
        info,
        &state.info.name_draft,
        raw_val,
        &state.info.units_draft,
        state.info.kind_draft,
        parsed_num,
        &app.locale_preset,
    ) {
        let payload = build_info_constant_payload(
            info.id.as_str(),
            &state.info.name_draft,
            raw_val,
            &state.info.units_draft,
            state.info.kind_draft,
            parsed_num,
        );
        intents.push_engine("info.setConstant", payload);
    }

    if let Some(existing_name) = state.info.selected_constant.clone()
        && info.get_constant(&existing_name).is_some()
        && state.info.name_draft.trim().eq_ignore_ascii_case(&existing_name)
    {
        let remove_lbl = format!("{} \"{existing_name}\"", tr(locale, "inspector.info.remove_constant"));
        if studio_full_button(
            ui,
            tokens,
            meta,
            &StudioButtonSpec {
                label: &remove_lbl,
                tooltip: tr(locale, "studio.tip.delete_constant"),
                selected: false,
                pick_one: false,
                enabled: ctx_in.enabled,
                primary: false,
                widget_id: "inspector.info.remove_const",
                command_id: Some("info.removeConstant"),
                disabled_reason: None,
            },
        ) {
            intents.push_engine("info.removeConstant", json!({ "sheet_id": info.id.as_str(), "name": existing_name }));
        }
    }
}

fn render_info_references_and_hook_browser_section(
    ui: &mut egui::Ui,
    app: &UiApp,
    info: &InfoSheet,
    state: &mut TrailingStudioEguiState,
    ctx_in: &TrailingStudioContext<'_>,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) -> usize {
    let tokens = ctx_in.tokens;
    let locale = tokens.locale;
    let doc = app.document();

    ui.add_space(tokens.metrics.space_lg);
    widgets::subheader_name(ui, tr(locale, "inspector.info.referenced_by"));
    let refs = ensure_cached_info_refs(state, doc, info, app.mutation_seq());
    let ref_count = refs.len();
    if refs.is_empty() {
        widgets::dim_name(ui, tr(locale, "inspector.info.no_references"));
    } else {
        for (idx, item) in refs.iter().enumerate() {
            let section = match item.section_tag {
                "Data" => SheetSection::Data,
                "Result" => SheetSection::Analyses,
                "Graph" => SheetSection::Graphs,
                "Layout" => SheetSection::Layouts,
                _ => SheetSection::Info,
            };
            let lbl = format!("{} — {}", item.target_title, item.binding_summary);
            let wid = format!("inspector.info.ref.{idx}");
            let row_w = ui.available_width().max(48.0);
            let row_h = tokens.metrics.min_hit_target_pt;
            let vis_clip = if meta.viewport_rect.is_positive() { ui.clip_rect().intersect(meta.viewport_rect) } else { ui.clip_rect() };
            if ui.cursor().top() >= vis_clip.bottom() || ui.cursor().top() + row_h <= vis_clip.top() {
                ui.allocate_space(Vec2::new(row_w, row_h));
                continue;
            }
            let (rect, resp) = ui.allocate_exact_size(Vec2::new(row_w, row_h), if ctx_in.enabled { Sense::click() } else { Sense::hover() });
            let hovered = ctx_in.enabled && resp.hovered();
            if hovered {
                widgets::paint_hover_row(ui, rect, CornerRadius::same(tokens.metrics.radius_md), true, false, tokens);
            }
            let icon_side = crate::egui_shell::icons::ICON_TEXT_PT;
            let icon_rect =
                Rect::from_min_size(Pos2::new(rect.left() + tokens.metrics.space_xs, rect.center().y - icon_side * 0.5), Vec2::splat(icon_side));
            let fg = if !ctx_in.enabled {
                tokens.text_disabled
            } else if hovered {
                tokens.text_strong
            } else {
                tokens.text_primary
            };
            crate::egui_shell::icons::paint_icon_at(
                ui.painter(),
                icon_rect.center(),
                icon_side,
                crate::egui_shell::icons::sheet_section_icon(section),
                crate::egui_shell::icons::IconWeight::Regular,
                if ctx_in.enabled { tokens.icon } else { tokens.text_disabled },
            );
            let text_x = icon_rect.right() + tokens.metrics.space_xs;
            let text_max_w = (rect.right() - text_x - tokens.metrics.space_xs).max(16.0);
            let (galley, ellipsized) = crate::egui_shell::ui_kit::elided_galley(
                ui.painter(),
                &lbl,
                FontId::proportional(tokens.metrics.font_ui_body_pt),
                fg,
                text_max_w,
                false,
            );
            let text_y = rect.center().y - galley.size().y * 0.5;
            ui.painter().with_clip_rect(rect.intersect(ui.clip_rect())).galley(Pos2::new(text_x, text_y), galley, fg);
            let a11y_lbl = lbl.clone();
            let row_en = ctx_in.enabled;
            resp.widget_info(move || WidgetInfo::labeled(egui::Role::Button, row_en, a11y_lbl.clone()));
            let resp = crate::egui_shell::ui_kit::show_tooltip_for_control(
                &resp,
                tokens,
                &lbl,
                ellipsized,
                crate::egui_shell::ui_kit::TooltipSpec::new(&lbl).with_summary(tr(locale, "studio.tip.hook_jump")),
            );
            FormCtx::workspace(ui, tokens, meta).record_visible(
                &resp,
                crate::egui_shell::FrameInspectEntryInput::new(&wid, "button", &lbl)
                    .command_id(Some("sheet.select"))
                    .value(Some(json!(false)))
                    .enabled(ctx_in.enabled)
                    .ellipsized(ellipsized),
            );
            if ctx_in.enabled && resp.clicked() {
                intents.push_engine("sheet.select", json!({ "sheet_id": item.target_sheet_id.as_str() }));
            }
        }
    }

    if let Some(first_graph) = doc.graph_sheets.first() {
        ui.add_space(tokens.metrics.space_lg);
        widgets::divider(ui);
        ui.add_space(tokens.metrics.space_xs);
        if studio_full_button(
            ui,
            tokens,
            meta,
            &StudioButtonSpec {
                label: tr(locale, "inspector.info.insert_model_hook"),
                tooltip: tr(locale, "studio.tip.hook_insert"),
                selected: false,
                pick_one: false,
                enabled: ctx_in.enabled,
                primary: false,
                widget_id: "inspector.info.open_hook_browser",
                command_id: Some("ui.graph.insertModelEquation"),
                disabled_reason: None,
            },
        ) {
            intents.push_ui("ui.graph.insertModelEquation", json!({ "sheet_id": first_graph.id.as_str() }));
        }
    }

    ref_count
}

#[cfg(test)]
mod tests {
    use super::build_info_constant_payload;
    use serde_json::Value;

    #[test]
    fn empty_constant_value_emits_null_across_all_kinds() {
        for kind in [0u8, 1, 2] {
            let payload = build_info_constant_payload("info-1", "Label", "", "", kind, None);
            assert_eq!(payload.get("value"), Some(&Value::Null), "kind={kind} empty value must emit Null");
            assert!(payload.get("kind").is_none(), "kind={kind} empty value must omit kind");
        }
        let text_payload = build_info_constant_payload("info-1", "Label", "Ctrl", "", 1, None);
        assert_eq!(text_payload.get("value"), Some(&Value::String(String::from("Ctrl"))));
        assert_eq!(text_payload.get("kind"), Some(&Value::String(String::from("text"))));
    }
}
