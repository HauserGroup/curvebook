//! User Equation Library UI controls and headless engine command bridge (`R34.13`).
//!
//! All persistence and lookup runs through the existing headless engine commands
//! (`fit.listUserEquations`, `fit.getUserEquation`, `fit.saveUserEquation`,
//! `fit.deleteUserEquation`, `fit.cloneBuiltinEquation`) via deferred [`FitUserEquationIntent`]
//! actions—never via per-frame blocking disk probes (`Pitfall #20`).

use curvebook_doc::AnalysisKind;
use curvebook_engine::{EngineError, UserEquationEntry};
use curvebook_math::SafeClamp;
use egui::{Id, Stroke, Vec2};
use serde_json::{Value, json};

use crate::UiApp;
use crate::i18n::tr;
use crate::inspect::ZLayer;
use crate::modal_predicates::ControlEnablement;

use super::super::form_ctx::{FormCtx, ModalButtonSpec};
use super::super::ui_kit::{WidgetMetaSpec, record_widget};
use super::super::widgets::dropdown;
use super::super::{FitUserEquationIntent, FrameInspectEntryInput, FrameInspectNodeMeta, PendingUiIntents, UiIntent, UiIntentOutcome};
use super::FitModalEguiState;
use super::helpers::{clear_fit_parameter_drafts, sync_summary_parameter_for_fit};

/// Normalize a human-readable equation name into a canonical ASCII slug (`a-z`, `0-9`, `_`).
#[must_use]
pub(super) fn derive_user_equation_slug(raw: &str) -> String {
    let mut out = String::new();
    let mut prev_sep = false;
    for ch in raw.trim().chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
            prev_sep = false;
        } else if (ch == '_' || ch == '-' || ch.is_whitespace()) && !out.is_empty() && !prev_sep {
            out.push('_');
            prev_sep = true;
        }
    }
    while out.ends_with('_') {
        out.pop();
    }
    out
}

/// Choose a non-colliding ID when cloning a built-in equation into the User Equation Library.
#[must_use]
pub(super) fn next_available_clone_id(builtin_id: &str, existing: &[UserEquationEntry]) -> Option<String> {
    let base = format!("{builtin_id}_custom");
    if !existing.iter().any(|e| e.id == base) {
        return None;
    }
    for suffix in 2..=999usize {
        let candidate = format!("{base}_{suffix}");
        if !existing.iter().any(|e| e.id == candidate) {
            return Some(candidate);
        }
    }
    Some(format!("{base}_next"))
}

fn parse_equation_list(payload: &Value) -> Vec<UserEquationEntry> {
    payload.get("equations").and_then(|v| serde_json::from_value::<Vec<UserEquationEntry>>(v.clone()).ok()).unwrap_or_default()
}

fn parse_single_equation(payload: &Value) -> Option<UserEquationEntry> {
    payload.get("equation").and_then(|v| serde_json::from_value::<UserEquationEntry>(v.clone()).ok())
}

fn refresh_user_equations_list(app: &mut UiApp) {
    match app.execute_session_ui_cmd("fit.listUserEquations", json!({})) {
        Ok(out) => {
            app.egui_views.fit_modal.user_equations = parse_equation_list(&out.payload);
            app.egui_views.fit_modal.user_equations_loaded = true;
        }
        Err(err) => {
            app.egui_views.fit_modal.user_equations_loaded = true;
            app.egui_views.fit_modal.user_eq_error_message = Some(err.to_string());
        }
    }
}

/// Point the dialog at the entry just saved. The equation is the one already in the editor, so the
/// parameter rules, constraints and typed starting values stay.
fn adopt_saved_user_equation(app: &mut UiApp, entry: &UserEquationEntry) {
    let fm = &mut app.egui_views.fit_modal;
    fm.selected_user_equation_id = Some(entry.id.clone());
    fm.custom_dsl_enabled = true;
    fm.user_eq_id_draft = entry.id.clone();
    fm.user_eq_name_draft = entry.name.clone();
    fm.user_eq_category_draft = entry.category.clone();
    if let Some(spec) = app.canvas_dialogs.edit_params.draft.as_mut()
        && let AnalysisKind::NonlinearRegression(fit) = &mut spec.kind
    {
        fit.equation_id = entry.id.clone();
        fit.custom_dsl = Some(entry.dsl_source.clone());
    }
}

fn apply_loaded_user_equation_to_modal(app: &mut UiApp, entry: &UserEquationEntry) {
    {
        let fm = &mut app.egui_views.fit_modal;
        fm.selected_user_equation_id = Some(entry.id.clone());
        fm.custom_dsl_enabled = true;
        fm.custom_equation_draft = entry.dsl_source.clone();
        fm.previous_dsl_draft_before_preset = None;
        fm.user_eq_id_draft = entry.id.clone();
        fm.user_eq_name_draft = entry.name.clone();
        fm.user_eq_category_draft = entry.category.clone();
        clear_fit_parameter_drafts(fm);
    }
    let temp_cache = std::cell::RefCell::new(None);
    if let Some(spec) = app.canvas_dialogs.edit_params.draft.as_mut()
        && let AnalysisKind::NonlinearRegression(fit) = &mut spec.kind
    {
        fit.equation_id = entry.id.clone();
        fit.custom_dsl = Some(entry.dsl_source.clone());
        fit.parameter_rules.clear();
        fit.relational_constraints.clear();
        sync_summary_parameter_for_fit(fit, &temp_cache);
    }
}

/// Execute a deferred [`FitUserEquationIntent`] against `Session` via the canonical headless commands.
pub(crate) fn apply_fit_user_equation_intent(app: &mut UiApp, action: FitUserEquationIntent) -> Result<UiIntentOutcome, EngineError> {
    match action {
        FitUserEquationIntent::List => match app.execute_session_ui_cmd("fit.listUserEquations", json!({})) {
            Ok(out) => {
                let list = parse_equation_list(&out.payload);
                let fm = &mut app.egui_views.fit_modal;
                fm.user_equations = list;
                fm.user_equations_loaded = true;
                fm.user_eq_error_message = None;
            }
            Err(err) => {
                let fm = &mut app.egui_views.fit_modal;
                fm.user_equations_loaded = true;
                fm.user_eq_error_message = Some(err.to_string());
            }
        },
        FitUserEquationIntent::Get { id } => match app.execute_session_ui_cmd("fit.getUserEquation", json!({ "id": id })) {
            Ok(out) => {
                if let Some(entry) = parse_single_equation(&out.payload) {
                    apply_loaded_user_equation_to_modal(app, &entry);
                    app.egui_views.fit_modal.user_eq_status_message = Some(format!("Loaded saved equation \u{201c}{}\u{201d}.", entry.name));
                    app.egui_views.fit_modal.user_eq_error_message = None;
                }
            }
            Err(err) => {
                app.egui_views.fit_modal.user_eq_status_message = None;
                app.egui_views.fit_modal.user_eq_error_message = Some(err.to_string());
            }
        },
        FitUserEquationIntent::Save { id, name, category, dsl_source, cloned_from_builtin, overwrite } => {
            let mut params = json!({
                "id": id,
                "name": name,
                "dsl_source": dsl_source,
                "overwrite": overwrite,
            });
            if let Some(obj) = params.as_object_mut() {
                if let Some(cat) = category.filter(|c| !c.trim().is_empty()) {
                    obj.insert(String::from("category"), json!(cat));
                }
                if let Some(builtin) = cloned_from_builtin.filter(|b| !b.trim().is_empty()) {
                    obj.insert(String::from("cloned_from_builtin"), json!(builtin));
                }
            }
            match app.execute_session_ui_cmd("fit.saveUserEquation", params) {
                Ok(out) => {
                    if let Some(entry) = parse_single_equation(&out.payload) {
                        adopt_saved_user_equation(app, &entry);
                        app.egui_views.fit_modal.user_eq_status_message = Some(format!("Saved \u{201c}{}\u{201d} ({}).", entry.name, entry.id));
                        app.egui_views.fit_modal.user_eq_error_message = None;
                    }
                    refresh_user_equations_list(app);
                }
                Err(err) => {
                    app.egui_views.fit_modal.user_eq_status_message = None;
                    app.egui_views.fit_modal.user_eq_error_message = Some(err.to_string());
                }
            }
        }
        FitUserEquationIntent::RestoreDeleted => {
            let Some(entry) = app.egui_views.fit_modal.deleted_user_equation.clone() else {
                return Ok(UiIntentOutcome::ShellUpdated);
            };
            let params = json!({
                "id": entry.id,
                "name": entry.name,
                "category": entry.category,
                "description": entry.description,
                "dsl_source": entry.dsl_source,
                "cloned_from_builtin": entry.cloned_from_builtin,
                "overwrite": false,
            });
            match app.execute_session_ui_cmd("fit.saveUserEquation", params) {
                Ok(_) => {
                    let msg = tr(&app.locale, "fit.eq.user.restored").replace("{name}", &entry.name);
                    let fm = &mut app.egui_views.fit_modal;
                    fm.deleted_user_equation = None;
                    fm.user_eq_status_message = Some(msg);
                    fm.user_eq_error_message = None;
                    refresh_user_equations_list(app);
                }
                Err(err) => {
                    app.egui_views.fit_modal.user_eq_status_message = None;
                    app.egui_views.fit_modal.user_eq_error_message = Some(err.to_string());
                }
            }
        }
        FitUserEquationIntent::Delete { id } => match app.execute_session_ui_cmd("fit.deleteUserEquation", json!({ "id": id })) {
            Ok(out) => {
                let deleted = out.payload.get("deleted").and_then(Value::as_bool).unwrap_or(false);
                {
                    let fm = &mut app.egui_views.fit_modal;
                    if deleted && let Some(entry) = fm.user_equations.iter().find(|e| e.id == id) {
                        fm.deleted_user_equation = Some(entry.clone());
                    }
                    if fm.selected_user_equation_id.as_deref() == Some(id.as_str()) {
                        fm.selected_user_equation_id = None;
                    }
                    fm.user_eq_status_message =
                        Some(if deleted { format!("Deleted saved equation `{id}`.") } else { format!("Saved equation `{id}` was already removed.") });
                    fm.user_eq_error_message = None;
                }
                refresh_user_equations_list(app);
            }
            Err(err) => {
                app.egui_views.fit_modal.user_eq_status_message = None;
                app.egui_views.fit_modal.user_eq_error_message = Some(err.to_string());
            }
        },
        FitUserEquationIntent::CloneBuiltin { builtin_id, new_id, new_name, overwrite } => {
            let mut params = json!({
                "builtin_id": builtin_id,
                "save": true,
                "overwrite": overwrite,
            });
            if let Some(obj) = params.as_object_mut() {
                if let Some(nid) = new_id.filter(|s| !s.trim().is_empty()) {
                    obj.insert(String::from("new_id"), json!(nid));
                }
                if let Some(nname) = new_name.filter(|s| !s.trim().is_empty()) {
                    obj.insert(String::from("new_name"), json!(nname));
                }
            }
            match app.execute_session_ui_cmd("fit.cloneBuiltinEquation", params) {
                Ok(out) => {
                    if let Some(entry) = parse_single_equation(&out.payload) {
                        apply_loaded_user_equation_to_modal(app, &entry);
                        app.egui_views.fit_modal.user_eq_status_message =
                            Some(format!("Cloned built-in equation into \u{201c}{}\u{201d}.", entry.name));
                        app.egui_views.fit_modal.user_eq_error_message = None;
                    }
                    refresh_user_equations_list(app);
                }
                Err(err) => {
                    app.egui_views.fit_modal.user_eq_status_message = None;
                    app.egui_views.fit_modal.user_eq_error_message = Some(err.to_string());
                }
            }
        }
    }
    Ok(UiIntentOutcome::ShellUpdated)
}

/// Render the "Clone to User Library" action button inside the Built-in Library view.
pub(super) fn render_clone_builtin_button(
    row: &mut FormCtx<'_>,
    builtin_id: &str,
    has_valid_builtin: bool,
    state: &FitModalEguiState,
    intents: &mut PendingUiIntents,
) {
    let locale = row.tokens.locale;
    let en =
        if has_valid_builtin { ControlEnablement::enabled() } else { ControlEnablement::disabled(tr(locale, "fit.eq.user.disabled_no_builtin")) };
    let resp = row.modal_button(ModalButtonSpec {
        widget_id: "fit.eq.user.clone_builtin",
        label: tr(locale, "fit.eq.user.clone_builtin"),
        command_id: Some("fit.cloneBuiltinEquation"),
        selected: false,
        primary: false,
        enabled: en.enabled,
        disabled_reason: en.disabled_reason.as_deref(),
        ranked: false,
    });
    if resp.clicked() {
        let new_id = next_available_clone_id(builtin_id, &state.user_equations);
        intents.push(UiIntent::FitUserEquation(FitUserEquationIntent::CloneBuiltin {
            builtin_id: builtin_id.to_owned(),
            new_id,
            new_name: None,
            overwrite: false,
        }));
    }
}

/// Render the User Equation Library picker, Save, and Delete controls inside the Custom DSL view.
pub(super) fn render_user_equation_library_panel(
    form: &mut FormCtx<'_>,
    dsl_valid: bool,
    state: &mut FitModalEguiState,
    intents: &mut PendingUiIntents,
) {
    let locale = form.tokens.locale;
    let tokens = form.tokens;
    let meta = &mut *form.meta;
    let frame_w = form.ui.available_width().max(180.0);
    egui::Frame::NONE
        .fill(tokens.surface_card)
        .stroke(Stroke::new(tokens.metrics.stroke_thin_pt, crate::egui_shell::ui_kit::card_edge_color(tokens)))
        .corner_radius(egui::CornerRadius::same(tokens.metrics.radius_sm))
        .inner_margin(Vec2::new(tokens.metrics.space_md, tokens.metrics.space_sm))
        .show(form.ui, |ui| {
            ui.set_width((frame_w - 2.0 * tokens.metrics.space_md).max(160.0));
            let mut inner = FormCtx::modal(ui, tokens, meta);
            inner.section_title_with_tooltip(tr(locale, "fit.eq.user.section"), tr(locale, "fit.eq.user.tooltip"));

            // Row 1: Saved equation dropdown picker + Delete + Refresh
            let selected_entry = state.selected_user_equation_id.as_deref().and_then(|sel| state.user_equations.iter().find(|e| e.id == sel));
            let picker_text = match selected_entry {
                Some(entry) => format!("{} ({})", entry.name, entry.id),
                None if state.user_equations.is_empty() => String::from(tr(locale, "fit.eq.user.picker_empty")),
                None => String::from(tr(locale, "fit.eq.user.picker_placeholder")),
            };
            let mut picked_id: Option<String> = None;
            inner.horizontal_wrapped(|row| {
                row.ui.label(tr(locale, "fit.eq.user.picker_label"));
                let drop_w = (row.ui.available_width() - 160.0).clamp_or_lo(160.0, 290.0);
                let acc_name = format!("{} {picker_text}", tr(locale, "fit.eq.user.picker_label"));
                let cb = dropdown("fit_user_eq_picker", &picker_text).width(drop_w).emphasized_border(true).accessible_name(acc_name).show_ui(
                    row.ui,
                    |ui| {
                        if state.user_equations.is_empty() {
                            ui.label(egui::RichText::new(tr(locale, "fit.eq.user.picker_empty")).small().color(tokens.text_muted));
                        } else {
                            for entry in &state.user_equations {
                                let is_sel = state.selected_user_equation_id.as_deref() == Some(entry.id.as_str());
                                let opt_lbl = format!("{} [{}]", entry.name, entry.param_names.join(", "));
                                let opt_resp = ui.add(egui::Button::selectable(is_sel, &opt_lbl));
                                let opt_wid = format!("fit.eq.user.opt.{}", entry.id);
                                record_widget(
                                    ui,
                                    row.meta,
                                    &opt_resp,
                                    WidgetMetaSpec {
                                        value: Some(json!(is_sel)),
                                        ..WidgetMetaSpec::new(&opt_wid, "option", &opt_lbl, ZLayer::DropdownMenu)
                                    },
                                );
                                if opt_resp.clicked() {
                                    picked_id = Some(entry.id.clone());
                                }
                            }
                        }
                    },
                );
                if let Some(popup_resp) = &cb.popup_response {
                    let popup_rect = popup_resp.rect;
                    let clipped = if row.meta.viewport_rect.is_positive() { row.meta.viewport_rect.intersect(popup_rect) } else { popup_rect };
                    if clipped.is_positive() {
                        let section_lbl = tr(locale, "fit.eq.user.section");
                        popup_resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::Menu, true, section_lbl));
                        row.meta.record(FrameInspectNodeMeta {
                            egui_id: popup_resp.id,
                            accesskit_id: popup_resp.id.accesskit_id(),
                            widget_id: String::from("popup.fit_user_eq_picker"),
                            role: String::from("listbox"),
                            label: String::from(section_lbl),
                            command_id: None,
                            value: Some(json!(true)),
                            enabled: true,
                            disabled_reason: None,
                            unclipped_rect: popup_rect,
                            clipped_rect: clipped,
                            z_layer: ZLayer::DropdownMenu,
                            ellipsized: false,
                            full_label: None,
                            action_rank: None,
                        });
                    }
                }
                record_widget(
                    row.ui,
                    row.meta,
                    &cb.response,
                    WidgetMetaSpec {
                        value: Some(json!(picker_text)),
                        ellipsized: cb.ellipsized,
                        full_label: cb.ellipsized.then_some(picker_text.as_str()),
                        ..WidgetMetaSpec::new("fit.eq.user.picker", "combobox", &picker_text, row.z_layer)
                    },
                );

                let del_en = if state.selected_user_equation_id.is_some() {
                    ControlEnablement::enabled()
                } else {
                    ControlEnablement::disabled(tr(locale, "fit.eq.user.disabled_no_selection"))
                };
                let del_resp = row.modal_button(ModalButtonSpec {
                    widget_id: "fit.eq.user.delete",
                    label: tr(locale, "fit.eq.user.delete"),
                    command_id: Some("fit.deleteUserEquation"),
                    selected: false,
                    primary: false,
                    enabled: del_en.enabled,
                    disabled_reason: del_en.disabled_reason.as_deref(),
                    ranked: false,
                });
                if del_resp.clicked()
                    && let Some(del_id) = state.selected_user_equation_id.clone()
                {
                    intents.push(UiIntent::FitUserEquation(FitUserEquationIntent::Delete { id: del_id }));
                }
                if state.deleted_user_equation.is_some() {
                    let restore_resp = row.modal_button(ModalButtonSpec {
                        widget_id: "fit.eq.user.restore",
                        label: tr(locale, "fit.eq.user.restore"),
                        command_id: Some("fit.saveUserEquation"),
                        selected: false,
                        primary: false,
                        enabled: true,
                        disabled_reason: None,
                        ranked: false,
                    });
                    if restore_resp.clicked() {
                        intents.push(UiIntent::FitUserEquation(FitUserEquationIntent::RestoreDeleted));
                    }
                }
                let ref_resp = row.modal_button(ModalButtonSpec {
                    widget_id: "fit.eq.user.refresh",
                    label: tr(locale, "fit.eq.user.refresh"),
                    command_id: Some("fit.listUserEquations"),
                    selected: false,
                    primary: false,
                    enabled: true,
                    disabled_reason: None,
                    ranked: false,
                });
                if ref_resp.clicked() {
                    intents.push(UiIntent::FitUserEquation(FitUserEquationIntent::List));
                }
            });
            if let Some(load_id) = picked_id {
                intents.push(UiIntent::FitUserEquation(FitUserEquationIntent::Get { id: load_id }));
            }

            // Row 2: Save name / ID / overwrite / Save button
            inner.ui.add_space(tokens.metrics.space_xs);
            let derived_id = if state.user_eq_id_draft.trim().is_empty() {
                derive_user_equation_slug(&state.user_eq_name_draft)
            } else {
                derive_user_equation_slug(&state.user_eq_id_draft)
            };
            let can_save = dsl_valid && !state.user_eq_name_draft.trim().is_empty() && !derived_id.is_empty();
            let save_en =
                if can_save { ControlEnablement::enabled() } else { ControlEnablement::disabled(tr(locale, "fit.eq.user.disabled_invalid_save")) };
            let mut trigger_save = false;
            let vis_clip =
                if inner.meta.viewport_rect.is_positive() { inner.ui.clip_rect().intersect(inner.meta.viewport_rect) } else { inner.ui.clip_rect() };
            let name_id = Id::unique("fit.eq.user.name");
            let id_field_id = Id::unique("fit.eq.user.id");
            let row2_focused = inner.ui.ctx().memory(|m| m.has_focus(name_id) || m.has_focus(id_field_id));
            let row2_top = inner.ui.cursor().top();
            let row2_h = tokens.metrics.min_hit_target_pt;
            if !row2_focused && (row2_top >= vis_clip.bottom() || row2_top + row2_h <= vis_clip.top()) {
                inner.ui.allocate_space(Vec2::new(inner.ui.available_width().max(120.0), row2_h));
            } else {
                inner.horizontal_wrapped(|row| {
                    row.ui.label(tr(locale, "fit.eq.user.name_label"));
                    let name_resp = crate::egui_shell::ui_kit::input_border_scope(row.ui, row.tokens, |ui| {
                        ui.add_sized(
                            Vec2::new(150.0, row.tokens.metrics.min_hit_target_pt),
                            crate::egui_shell::ui_kit::singleline_text_edit(&mut state.user_eq_name_draft)
                                .id(name_id)
                                .hint_text(tr(locale, "fit.eq.user.name_hint")),
                        )
                    });
                    row.record_visible(
                        &name_resp,
                        FrameInspectEntryInput::new("fit.eq.user.name", "textbox", tr(locale, "fit.eq.user.name_label"))
                            .value(Some(json!(state.user_eq_name_draft))),
                    );

                    row.ui.label(tr(locale, "fit.eq.user.id_label"));
                    let id_resp = crate::egui_shell::ui_kit::input_border_scope(row.ui, row.tokens, |ui| {
                        ui.add_sized(
                            Vec2::new(118.0, row.tokens.metrics.min_hit_target_pt),
                            crate::egui_shell::ui_kit::singleline_text_edit(&mut state.user_eq_id_draft)
                                .id(id_field_id)
                                .hint_text(tr(locale, "fit.eq.user.id_hint")),
                        )
                    });
                    row.record_visible(
                        &id_resp,
                        FrameInspectEntryInput::new("fit.eq.user.id", "textbox", tr(locale, "fit.eq.user.id_label"))
                            .value(Some(json!(state.user_eq_id_draft))),
                    );

                    let save_resp = row.modal_button(ModalButtonSpec {
                        widget_id: "fit.eq.user.save",
                        label: tr(locale, "fit.eq.user.save"),
                        command_id: Some("fit.saveUserEquation"),
                        selected: false,
                        primary: false,
                        enabled: save_en.enabled,
                        disabled_reason: save_en.disabled_reason.as_deref(),
                        ranked: false,
                    });
                    if save_resp.clicked() {
                        trigger_save = true;
                    }
                });
            }
            let ov_top = inner.ui.cursor().top();
            if ov_top >= vis_clip.bottom() || ov_top + row2_h <= vis_clip.top() {
                inner.ui.allocate_space(Vec2::new(inner.ui.available_width().max(120.0), row2_h));
            } else if inner.modal_checkbox(
                "fit.eq.user.overwrite",
                tr(locale, "fit.eq.user.overwrite"),
                state.user_eq_overwrite,
                &ControlEnablement::enabled(),
            ) {
                state.user_eq_overwrite = !state.user_eq_overwrite;
            }
            if trigger_save {
                let category = (!state.user_eq_category_draft.trim().is_empty()).then(|| state.user_eq_category_draft.trim().to_owned());
                intents.push(UiIntent::FitUserEquation(FitUserEquationIntent::Save {
                    id: derived_id,
                    name: state.user_eq_name_draft.trim().to_owned(),
                    category,
                    dsl_source: state.custom_equation_draft.clone(),
                    cloned_from_builtin: None,
                    overwrite: state.user_eq_overwrite,
                }));
            }

            if let Some(err) = state.user_eq_error_message.as_deref() {
                inner.inline_field_error("fit.eq.user.error", err);
            } else if let Some(msg) = state.user_eq_status_message.as_deref() {
                let status_resp = inner.ui.add(egui::Label::new(egui::RichText::new(msg).small().color(tokens.text_muted)).wrap());
                inner.record_visible(&status_resp, FrameInspectEntryInput::new("fit.eq.user.status", "status", msg));
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;
    use curvebook_doc::{AnalysisKind, AnalysisSpec, NonlinearFitSpec, SheetId};
    use curvebook_engine::ExternalPathPolicy;

    #[test]
    fn derive_user_equation_slug_normalizes_titles() {
        assert_eq!(derive_user_equation_slug("Modified 4PL (IC50)"), "modified_4pl_ic50");
        assert_eq!(derive_user_equation_slug("  Hill-Binding  "), "hill_binding");
        assert_eq!(derive_user_equation_slug("   "), "");
    }

    #[test]
    fn user_equation_intents_save_list_get_clone_delete_roundtrip() {
        let dir = std::env::temp_dir().join(format!("cb_user_eq_modal_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create temp dir");

        let mut app = UiApp::new();
        app.session.set_path_policy(ExternalPathPolicy::workdir(&dir).expect("workdir policy"));
        let res_id = SheetId::try_new("res-nl").expect("sheet id");
        let spec = AnalysisSpec::new(
            res_id.clone(),
            SheetId::try_new("xy-1").expect("xy id"),
            AnalysisKind::NonlinearRegression(Box::new(NonlinearFitSpec::new("four_pl"))),
        )
        .expect("spec");
        app.canvas_dialogs.edit_params.draft = Some(spec);
        let rule = curvebook_doc::ParameterRule {
            name: String::from("Kd"),
            scope: curvebook_doc::ParameterScope::Local,
            initial_override: Some(3.0),
            lower_bound: Some(0.0),
            upper_bound: None,
        };
        if let Some(AnalysisKind::NonlinearRegression(fit)) = app.canvas_dialogs.edit_params.draft.as_mut().map(|s| &mut s.kind) {
            fit.parameter_rules.push(rule.clone());
        }
        app.egui_views.fit_modal.initial_override_drafts.insert(String::from("Kd"), String::from("3"));

        // Save custom equation
        let _ = apply_fit_user_equation_intent(
            &mut app,
            FitUserEquationIntent::Save {
                id: String::from("my_binding"),
                name: String::from("My Binding"),
                category: None,
                dsl_source: String::from("Y = Bmax * X / (Kd + X)"),
                cloned_from_builtin: None,
                overwrite: false,
            },
        )
        .expect("save intent");
        assert_eq!(app.egui_views.fit_modal.user_equations.len(), 1);
        assert_eq!(app.egui_views.fit_modal.selected_user_equation_id.as_deref(), Some("my_binding"));
        assert!(app.egui_views.fit_modal.user_eq_error_message.is_none());
        match app.canvas_dialogs.edit_params.draft.as_ref().map(|s| &s.kind) {
            Some(AnalysisKind::NonlinearRegression(fit)) => {
                assert_eq!(fit.equation_id, "my_binding");
                assert_eq!(fit.parameter_rules, vec![rule], "saving must keep the parameter settings");
            }
            other => panic!("expected nonlinear regression draft, got {other:?}"),
        }
        assert_eq!(app.egui_views.fit_modal.initial_override_drafts.get("Kd").map(String::as_str), Some("3"));

        // Clone built-in equation
        let _ = apply_fit_user_equation_intent(
            &mut app,
            FitUserEquationIntent::CloneBuiltin { builtin_id: String::from("michaelis_menten"), new_id: None, new_name: None, overwrite: false },
        )
        .expect("clone intent");
        assert_eq!(app.egui_views.fit_modal.user_equations.len(), 2);
        assert!(app.egui_views.fit_modal.custom_dsl_enabled);
        assert_eq!(app.egui_views.fit_modal.selected_user_equation_id.as_deref(), Some("michaelis_menten_custom"));

        // Get previously saved equation
        let _ = apply_fit_user_equation_intent(&mut app, FitUserEquationIntent::Get { id: String::from("my_binding") }).expect("get intent");
        assert_eq!(app.egui_views.fit_modal.custom_equation_draft, "Y = Bmax * X / (Kd + X)");
        if let Some(AnalysisKind::NonlinearRegression(fit)) = app.canvas_dialogs.edit_params.draft.as_ref().map(|s| &s.kind) {
            assert_eq!(fit.equation_id, "my_binding");
            assert_eq!(fit.custom_dsl.as_deref(), Some("Y = Bmax * X / (Kd + X)"));
        } else {
            panic!("expected nonlinear regression draft");
        }

        // Delete saved equation
        let _ = apply_fit_user_equation_intent(&mut app, FitUserEquationIntent::Delete { id: String::from("my_binding") }).expect("delete intent");
        assert_eq!(app.egui_views.fit_modal.user_equations.len(), 1);
        assert!(app.egui_views.fit_modal.selected_user_equation_id.is_none());

        // Put it back
        let before = app.egui_views.fit_modal.deleted_user_equation.clone().expect("deleted entry is kept");
        let _ = apply_fit_user_equation_intent(&mut app, FitUserEquationIntent::RestoreDeleted).expect("restore intent");
        assert_eq!(app.egui_views.fit_modal.user_eq_error_message, None);
        assert_eq!(app.egui_views.fit_modal.user_equations.iter().find(|e| e.id == "my_binding"), Some(&before));
        assert!(app.egui_views.fit_modal.deleted_user_equation.is_none());

        let _ = std::fs::remove_dir_all(&dir);
    }
}
