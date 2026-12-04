//! Metadata & Hooks studio surface (`InfoSheet` typed constant editor + downstream `Referenced By` jump list).

use curvebook_doc::{
    AnalysisKind, ConstantValue, HookSource, InfoSheet, ParameterScope, ProjectDocument, SheetId, SheetSection, TableArchetype, VariableSource,
};
use curvebook_transform::{DependencyTarget, extract_dependencies, parse_formula};
use egui::{CornerRadius, FontId, Pos2, Rect, Sense, Vec2, WidgetInfo};
use serde_json::json;

use crate::UiApp;
use crate::egui_shell::form_ctx::FormCtx;
use crate::egui_shell::{FrameInspectMeta, PendingUiIntents, widgets};
use crate::grid_view::parse_localized_number_input;
use crate::i18n::{LocalePreset, tr};

use super::helpers::{StudioButtonSpec, StudioChipSpec, studio_chip, studio_full_button};
use super::{InfoDownstreamRef, TrailingStudioContext, TrailingStudioEguiState};

/// Scan `ProjectDocument` for every downstream sheet referencing constants or notes from `info`.
#[must_use]
pub fn collect_info_downstream_references(doc: &ProjectDocument, info: &InfoSheet) -> Vec<InfoDownstreamRef> {
    let mut refs = Vec::new();
    let info_matches = |hook_sheet: Option<&SheetId>, paired_source: Option<&SheetId>| -> bool {
        if let Some(explicit) = hook_sheet {
            return explicit == &info.id;
        }
        paired_source.is_some_and(|src| info.linked_data_sheets.contains(src)) || doc.info_sheets.first().is_some_and(|p| p.id == info.id)
    };

    for ds_id in &info.linked_data_sheets {
        if let Some(ds) = doc.data_sheet(ds_id) {
            refs.push(InfoDownstreamRef {
                target_sheet_id: ds.id.clone(),
                target_title: ds.title.clone(),
                section_tag: "Data",
                binding_summary: String::from("Paired info table"),
            });
        }
    }

    for ds in &doc.data_sheets {
        // Engine resolves MV `Info(...)` constants strictly from `ds.info_sheet_id` (`AUD-09-20`).
        if ds.info_sheet_id.as_ref() != Some(&info.id) {
            continue;
        }
        if let TableArchetype::MultipleVariables(mv) = &ds.archetype {
            for var in &mv.variables {
                if let VariableSource::Calculated { formula } = &var.source
                    && let Ok(expr) = parse_formula(formula)
                {
                    let info_keys: Vec<String> = extract_dependencies(&expr)
                        .into_iter()
                        .filter_map(|d| match d {
                            DependencyTarget::InfoConstant(k) if info.get_constant(&k).is_some() => Some(k),
                            _ => None,
                        })
                        .collect();
                    if !info_keys.is_empty() {
                        refs.push(InfoDownstreamRef {
                            target_sheet_id: ds.id.clone(),
                            target_title: ds.title.clone(),
                            section_tag: "Data",
                            binding_summary: format!("Formula `{}` uses Info({})", var.title, info_keys.join(", ")),
                        });
                    }
                }
            }
        }
    }

    for rs in &doc.result_sheets {
        if let AnalysisKind::NonlinearRegression(nl) = &rs.analysis.kind {
            for rule in &nl.parameter_rules {
                if let ParameterScope::HookedConstant(HookSource::InfoConstant { info_sheet_id, constant_name }) = &rule.scope
                    && info_matches(info_sheet_id.as_ref(), rs.analysis.source_sheet_id.as_ref())
                {
                    refs.push(InfoDownstreamRef {
                        target_sheet_id: rs.id.clone(),
                        target_title: rs.title().to_owned(),
                        section_tag: "Result",
                        binding_summary: format!("Constraint `{}` <- {{{{info:{constant_name}}}}}", rule.name),
                    });
                }
            }
        }
    }

    for gs in &doc.graph_sheets {
        for hook in gs.spec.inline_hooks() {
            if let HookSource::InfoConstant { info_sheet_id, constant_name } = hook
                && info_matches(info_sheet_id.as_ref(), Some(&gs.spec.primary_source_sheet_id))
            {
                refs.push(InfoDownstreamRef {
                    target_sheet_id: gs.id.clone(),
                    target_title: gs.title.clone(),
                    section_tag: "Graph",
                    binding_summary: format!("Text/title hook {{{{info:{constant_name}}}}}"),
                });
            }
        }
    }

    for ls in &doc.layout_sheets {
        for hook in ls.spec.inline_hooks() {
            if let HookSource::InfoConstant { info_sheet_id, constant_name } = hook
                && info_matches(info_sheet_id.as_ref(), None)
            {
                refs.push(InfoDownstreamRef {
                    target_sheet_id: ls.id.clone(),
                    target_title: ls.title.clone(),
                    section_tag: "Layout",
                    binding_summary: format!("Callout hook {{{{info:{constant_name}}}}}"),
                });
            }
        }
    }

    refs
}

fn constant_kind_code(val: &ConstantValue) -> u8 {
    match val {
        ConstantValue::Number(_) | ConstantValue::Empty => 0,
        ConstantValue::Text(_) => 1,
        ConstantValue::Date(_) => 2,
    }
}

fn format_localized_studio_constant(val: &ConstantValue, preset: &LocalePreset) -> String {
    match val {
        ConstantValue::Number(v) if v.is_finite() => {
            let normalized = if *v == 0.0 { 0.0 } else { *v };
            let text = format!("{normalized}");
            if preset.decimal_separator != '.' { text.replace('.', &preset.decimal_separator.to_string()) } else { text }
        }
        _ => val.display_text(),
    }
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
    let tokens = ctx_in.tokens;
    let locale = tokens.locale;
    let doc = app.document();

    widgets::subheader_name(ui, tr(locale, "inspector.info.constants_hooks"));
    if state.info_selected_constant.as_ref().is_none_or(|name| info.get_constant(name).is_none()) {
        state.info_selected_constant = info.constants.first().map(|c| c.name.clone());
    }

    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = Vec2::new(4.0, 4.0);
        let max_w = ui.available_width();
        for (idx, c) in info.constants.iter().enumerate() {
            let selected = state.info_selected_constant.as_deref().is_some_and(|sel| sel.eq_ignore_ascii_case(&c.name));
            let lbl = format!("{} = {}", c.name, c.value.display_text());
            let wid = format!("inspector.info.const.{idx}");
            if studio_chip(
                ui,
                tokens,
                meta,
                &StudioChipSpec {
                    label: &lbl,
                    tooltip: "",
                    max_w,
                    selected,
                    pick_one: true,
                    enabled: ctx_in.enabled,
                    border_override: None,
                    widget_id: &wid,
                    role: "button",
                    command_id: None,
                    disabled_reason: None,
                },
            ) {
                state.info_selected_constant = Some(c.name.clone());
                state.info_synced_key = None;
            }
        }
    });

    let sel_key = state.info_selected_constant.clone().unwrap_or_default();
    let name_id = egui::Id::unique(("inspector_info_name", info.id.as_str()));
    let val_id = egui::Id::unique(("inspector_info_val", info.id.as_str()));
    let units_id = egui::Id::unique(("inspector_info_units", info.id.as_str()));
    let any_info_input_focused = ui.ctx().memory(|m| m.has_focus(name_id) || m.has_focus(val_id) || m.has_focus(units_id));
    let sheet_or_const_changed = state.info_synced_key.as_ref().is_none_or(|(sid, nm)| sid != &info.id || !nm.eq_ignore_ascii_case(&sel_key));
    let seq_changed = state.info_synced_mutation_seq != app.mutation_seq();
    if sheet_or_const_changed || (seq_changed && !any_info_input_focused) {
        state.info_synced_key = Some((info.id.clone(), sel_key.clone()));
        state.info_synced_mutation_seq = app.mutation_seq();
        if let Some(c) = info.get_constant(&sel_key) {
            state.info_name_draft = c.name.clone();
            state.info_value_draft = format_localized_studio_constant(&c.value, &app.locale_preset);
            state.info_units_draft = c.units.clone().unwrap_or_default();
            state.info_kind_draft = constant_kind_code(&c.value);
        } else {
            state.info_name_draft.clear();
            state.info_value_draft.clear();
            state.info_units_draft.clear();
            state.info_kind_draft = 0;
        }
    }

    ui.add_space(4.0);
    let disabled_reason = (!ctx_in.enabled).then_some(tr(locale, "studio.disabled.modal_dialog_active"));
    let const_name_lbl = tr(locale, "inspector.info.constant_name");
    crate::egui_shell::ui_kit::input_border_scope(ui, tokens, |ui| {
        let name_resp = ui.add_enabled(
            ctx_in.enabled,
            crate::egui_shell::ui_kit::singleline_text_edit(&mut state.info_name_draft)
                .id(name_id)
                .desired_width(ui.available_width())
                .hint_text(const_name_lbl),
        );
        FormCtx::workspace(ui, tokens, meta).record_response(
            &name_resp,
            "inspector.info.name_input",
            "textbox",
            const_name_lbl,
            None,
            Some(json!(state.info_name_draft)),
            ctx_in.enabled,
            disabled_reason,
        );
        let val_resp = ui.add_enabled(
            ctx_in.enabled,
            crate::egui_shell::ui_kit::singleline_text_edit(&mut state.info_value_draft)
                .id(val_id)
                .desired_width(ui.available_width())
                .hint_text(tr(locale, "inspector.info.value_hint")),
        );
        FormCtx::workspace(ui, tokens, meta).record_response(
            &val_resp,
            "inspector.info.value_input",
            "textbox",
            tr(locale, "inspector.info.constant_value"),
            None,
            Some(json!(state.info_value_draft)),
            ctx_in.enabled,
            disabled_reason,
        );
        let units_resp = ui.add_enabled(
            ctx_in.enabled,
            crate::egui_shell::ui_kit::singleline_text_edit(&mut state.info_units_draft)
                .id(units_id)
                .desired_width(ui.available_width())
                .hint_text(tr(locale, "inspector.info.units_hint")),
        );
        FormCtx::workspace(ui, tokens, meta).record_response(
            &units_resp,
            "inspector.info.units_input",
            "textbox",
            tr(locale, "inspector.info.units"),
            None,
            Some(json!(state.info_units_draft)),
            ctx_in.enabled,
            disabled_reason,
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
                    selected: state.info_kind_draft == idx,
                    pick_one: true,
                    enabled: ctx_in.enabled,
                    border_override: None,
                    widget_id: &wid,
                    role: "button",
                    command_id: None,
                    disabled_reason: None,
                },
            ) {
                state.info_kind_draft = idx;
            }
        }
    });

    let name_ok = !state.info_name_draft.trim().is_empty();
    let raw_val = state.info_value_draft.trim();
    let parsed_num = (state.info_kind_draft == 0 && !raw_val.is_empty()).then(|| parse_localized_number_input(raw_val, &app.locale_preset)).flatten();
    let num_ok = state.info_kind_draft != 0 || raw_val.is_empty() || parsed_num.is_some();
    let date_ok = state.info_kind_draft != 2 || raw_val.is_empty() || crate::egui_shell::info_view::is_valid_iso_date(raw_val);
    let value_ok = num_ok && date_ok;
    if !value_ok {
        let err_lbl = if !date_ok { "Expected ISO date YYYY-MM-DD" } else { "Expected finite number" };
        let err_resp = ui.colored_label(tokens.link_red, err_lbl);
        FormCtx::workspace(ui, tokens, meta).record_response(&err_resp, "inspector.info.value_error", "text", err_lbl, None, None, true, None);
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
    ) {
        let kind_str = match state.info_kind_draft {
            1 => "text",
            2 => "date",
            _ => "number",
        };
        let val_json = match state.info_kind_draft {
            0 | 2 if raw_val.is_empty() => serde_json::Value::Null,
            0 => parsed_num.map_or_else(|| json!(raw_val), |n| json!(n)),
            _ => json!(raw_val),
        };
        let units_val = if state.info_units_draft.trim().is_empty() { serde_json::Value::Null } else { json!(state.info_units_draft.trim()) };
        let mut payload = serde_json::Map::new();
        payload.insert(String::from("sheet_id"), json!(info.id.as_str()));
        payload.insert(String::from("name"), json!(state.info_name_draft.trim()));
        payload.insert(String::from("value"), val_json);
        payload.insert(String::from("units"), units_val);
        if !(state.info_kind_draft == 2 && raw_val.is_empty()) {
            payload.insert(String::from("kind"), json!(kind_str));
        }
        intents.push_engine("info.setConstant", serde_json::Value::Object(payload));
    }

    if let Some(existing_name) = state.info_selected_constant.clone()
        && info.get_constant(&existing_name).is_some()
        && state.info_name_draft.trim().eq_ignore_ascii_case(&existing_name)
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

    ui.add_space(tokens.metrics.space_lg);
    widgets::subheader_name(ui, tr(locale, "inspector.info.referenced_by"));
    let refs = collect_info_downstream_references(doc, info);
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
            FormCtx::workspace(ui, tokens, meta).record_visible_ellipsized(
                &resp,
                &wid,
                "button",
                &lbl,
                Some("sheet.select"),
                Some(json!(false)),
                ctx_in.enabled,
                None,
                ellipsized,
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
