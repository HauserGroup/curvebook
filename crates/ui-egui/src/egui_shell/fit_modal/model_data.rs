//! `[Data]` and `[Model]` tabs for the `Nonlinear Curve Fitting` modal.

use curvebook_doc::{NonlinearFitSpec, ProjectDocument, TableArchetype};
use curvebook_fit::{DslEquationKind, EquationCatalogEntry, EquationCategory, format_model_equation_tex};
use curvebook_math::SafeClamp;
use egui::{Context, Id, Stroke, Ui, Vec2};
use serde_json::json;

use crate::i18n::tr;
use crate::inspect::ZLayer;
use crate::modal_predicates::ControlEnablement;

use super::super::form_ctx::{FormCtx, SegmentItem};
use super::super::stats_modals::{render_mv_role_badge, render_tex_equation_preview};
use super::super::ui_kit::{WidgetMetaSpec, record_widget};
use super::super::widgets::dropdown;
use super::super::{FrameInspectMeta, FrameInspectNodeMeta, PendingUiIntents, Tokens};
use super::helpers::{clear_fit_parameter_drafts, edit_fit_draft, resolve_fit_source_sheet, sync_summary_parameter_for_fit};
use super::{FitModalEguiState, builtin_catalog};

struct FitMvGridCtx<'a> {
    doc: &'a ProjectDocument,
    spec: &'a curvebook_doc::AnalysisSpec,
    nl: &'a NonlinearFitSpec,
    id_salt: &'a str,
}

fn edit_fit_mv_mapping(spec: &curvebook_doc::AnalysisSpec, intents: &mut PendingUiIntents, mutate: impl FnOnce(&mut NonlinearFitSpec)) {
    let mut next = spec.clone();
    if let curvebook_doc::AnalysisKind::NonlinearRegression(fit) = &mut next.kind {
        let prev_y = (fit.mv_y_column, fit.mv_y_columns.clone());
        let prev_g = fit.mv_group_columns.clone();
        mutate(fit);
        if (fit.mv_y_column, &fit.mv_y_columns) != (prev_y.0, &prev_y.1) || fit.mv_group_columns != prev_g {
            next.level_numbering.clear();
        }
    }
    intents.push(crate::egui_shell::UiIntent::SetEditParamsDraft { spec: Box::new(next) });
}

fn render_fit_mv_mapping_grid(
    ui: &mut Ui,
    grid_ctx: &FitMvGridCtx<'_>,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) -> bool {
    let FitMvGridCtx { doc, spec, nl, id_salt } = *grid_ctx;
    let Some(ds) = resolve_fit_source_sheet(doc, spec) else {
        return false;
    };
    let TableArchetype::MultipleVariables(mv) = &ds.archetype else {
        return false;
    };
    let mut form = FormCtx::modal(ui, tokens, meta);
    form.section_title_with_tooltip(
        "Multiple-Variables Curve Mapping (X predictors, Y response, Grouping)",
        "Bind X predictor, Y response, and optional grouping columns from your Multiple Variables table to the curve model.",
    );
    let en = ControlEnablement::enabled();
    egui::Grid::new(id_salt).num_columns(2).spacing([10.0, 4.0]).show(form.ui, |ui| {
        for (idx, var) in mv.variables.iter().enumerate() {
            ui.horizontal(|ui| {
                let mut row = FormCtx::modal(ui, tokens, form.meta);
                render_mv_role_badge(row.ui, tokens, var.role, var.role_inferred);
                row.ui.label(&var.title);
                let eff_y = nl.effective_mv_y_columns();
                if row.modal_seg_btn(&format!("fit.mv.y.{idx}"), "Y", nl.mv_y_column == Some(idx), &en) {
                    edit_fit_mv_mapping(spec, intents, |fit| {
                        fit.mv_y_column = Some(idx);
                        fit.mv_y_columns.clear();
                        fit.mv_x_columns.retain(|&c| c != idx);
                    });
                }
                if row.modal_seg_btn(&format!("fit.mv.y_multi.{idx}"), "+Y", eff_y.contains(&idx) && nl.mv_y_columns.contains(&idx), &en) {
                    edit_fit_mv_mapping(spec, intents, |fit| {
                        if fit.mv_y_columns.is_empty()
                            && let Some(prev) = fit.mv_y_column
                        {
                            fit.mv_y_columns.push(prev);
                        }
                        if let Some(p) = fit.mv_y_columns.iter().position(|&c| c == idx) {
                            let _ = fit.mv_y_columns.try_remove(p);
                        } else {
                            fit.mv_y_columns.push(idx);
                            fit.mv_y_columns.sort_unstable();
                            fit.mv_x_columns.retain(|&c| c != idx);
                        }
                        if fit.mv_y_columns.len() <= 1 {
                            fit.mv_y_column = fit.mv_y_columns.pop();
                        } else {
                            fit.mv_y_column = None;
                        }
                    });
                }
                if row.modal_seg_btn(&format!("fit.mv.x.{idx}"), "X", nl.mv_x_columns.contains(&idx), &en) {
                    edit_fit_mv_mapping(spec, intents, |fit| {
                        if let Some(p) = fit.mv_x_columns.iter().position(|&c| c == idx) {
                            let _ = fit.mv_x_columns.try_remove(p);
                        } else {
                            fit.mv_x_columns.push(idx);
                            fit.mv_x_columns.sort_unstable();
                            fit.mv_y_columns.retain(|&c| c != idx);
                            if fit.mv_y_column == Some(idx) {
                                fit.mv_y_column = None;
                            }
                            if fit.mv_y_columns.len() == 1 {
                                fit.mv_y_column = fit.mv_y_columns.pop();
                            }
                        }
                    });
                }
                if row.modal_seg_btn(&format!("fit.mv.group.{idx}"), "Grp", nl.mv_group_columns.contains(&idx), &en) {
                    edit_fit_mv_mapping(spec, intents, |fit| {
                        if let Some(p) = fit.mv_group_columns.iter().position(|&c| c == idx) {
                            let _ = fit.mv_group_columns.try_remove(p);
                        } else {
                            fit.mv_group_columns.push(idx);
                            fit.mv_group_columns.sort_unstable();
                        }
                    });
                }
            });
            if idx % 2 == 1 {
                ui.end_row();
            }
        }
    });
    true
}

pub(super) fn render_fit_data_tab(
    ui: &mut Ui,
    doc: &ProjectDocument,
    spec: &curvebook_doc::AnalysisSpec,
    nl: &NonlinearFitSpec,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    if !render_fit_mv_mapping_grid(ui, &FitMvGridCtx { doc, spec, nl, id_salt: "fit_mv_data_grid" }, tokens, meta, intents) {
        ui.label("All columns / datasets in the XY source table are available for fitting.");
    }
}

pub(super) struct FitModelTabCtx<'a> {
    pub(super) spec: &'a curvebook_doc::AnalysisSpec,
    pub(super) nl: &'a NonlinearFitSpec,
    pub(super) param_names: &'a [String],
    pub(super) avail_h: f32,
}

fn render_model_preview_and_guidance(form: &mut FormCtx<'_>, nl: &NonlinearFitSpec, param_names: &[String], tokens: &Tokens, locale: &str) {
    let preview_params: Vec<(String, f64)> = param_names.iter().map(|p| (p.clone(), 1.0)).collect();
    let tex = format_model_equation_tex(&nl.equation_id, nl.custom_dsl.as_deref(), &preview_params, false, 4);
    form.section_title_with_tooltip(
        tr(locale, "fit_params.eq.preview_heading"),
        "Mathematical expression and parameter definitions for the currently selected curve-fitting model.",
    );
    render_tex_equation_preview(form.ui, tokens, form.meta, "fit.eq.tex_preview", &tex, 14.5);

    form.ui.add_space(4.0);
    // Passive recessed metadata bar (visually distinct from clickable toggle buttons below).
    let is_hc = matches!(tokens.mode, crate::theme::UiThemeMode::HighContrast);
    let guidance_w = form.ui.available_width().max(160.0);
    let guidance_lbl = format!("{}:", tr(locale, "fit.eq.guidance"));
    let params_lbl = tr(locale, "fit.eq.parameters");
    egui::Frame::NONE
        .fill(tokens.surface_recessed)
        .stroke(if is_hc { Stroke::new(1.0, tokens.divider) } else { Stroke::NONE })
        .corner_radius(egui::CornerRadius::same(tokens.metrics.radius_sm))
        .inner_margin(Vec2::new(10.0, 5.0))
        .show(form.ui, |ui| {
            ui.set_width((guidance_w - 20.0).max(120.0));
            let entry_opt = builtin_catalog().iter().find(|e| e.id == nl.equation_id);
            let cat_str = entry_opt.map_or_else(|| tr(locale, "fit.eq.custom_dsl_category"), |e| eq_category_label(e.category, locale));
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                ui.label(egui::RichText::new(guidance_lbl).size(tokens.metrics.font_ui_small_pt).strong().color(tokens.text_muted));
                ui.label(
                    egui::RichText::new(format!("{cat_str}  \u{00b7}  {params_lbl} ({}): {}", param_names.len(), param_names.join(", ")))
                        .size(tokens.metrics.font_ui_small_pt)
                        .color(tokens.text_muted),
                );
            });
        });
}

pub(super) fn render_fit_model_tab(
    _ctx: &Context,
    ui: &mut Ui,
    model_ctx: FitModelTabCtx<'_>,
    state: &mut FitModalEguiState,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let FitModelTabCtx { spec, nl, param_names, avail_h } = model_ctx;
    let locale = tokens.locale;
    let tab_top = ui.cursor().top();
    let short_viewport = avail_h < 340.0;
    let mut form = FormCtx::modal(ui, tokens, meta);

    if !short_viewport {
        render_model_preview_and_guidance(&mut form, nl, param_names, tokens, locale);
        form.ui.add_space(6.0);
    }

    let builtin_count = builtin_catalog().len();
    let builtin_tab_lbl = format!("{} ({builtin_count})", tr(locale, "fit.eq.mode.builtin_library"));
    let custom_tab_lbl = format!("{} ({})", tr(locale, "fit.eq.mode.custom_library"), state.user_equations.len());
    if let Some(use_dsl) = form.segmented_row([
        SegmentItem::new("fit.eq.mode.builtin", builtin_tab_lbl.as_str(), false, !state.custom_dsl_enabled),
        SegmentItem::new("fit.eq.custom_toggle", custom_tab_lbl.as_str(), true, state.custom_dsl_enabled),
    ]) && use_dsl != state.custom_dsl_enabled
    {
        state.custom_dsl_enabled = use_dsl;
        if use_dsl {
            edit_fit_draft(spec, intents, |fit| {
                fit.custom_dsl = Some(state.custom_equation_draft.clone());
                fit.parameter_rules.clear();
                fit.relational_constraints.clear();
                super::helpers::prune_fit_stale_parameter_refs(fit, &state.dsl_compile_cache);
                sync_summary_parameter_for_fit(fit, &state.dsl_compile_cache);
            });
            clear_fit_parameter_drafts(state);
        } else if nl.custom_dsl.is_some() {
            let restore_id = if builtin_catalog().iter().any(|e| e.id == nl.equation_id) {
                None
            } else {
                Some(state.last_builtin_equation_id.clone().unwrap_or_else(|| String::from("four_pl")))
            };
            edit_fit_draft(spec, intents, |fit| {
                if let Some(bid) = restore_id {
                    fit.equation_id = bid;
                }
                fit.custom_dsl = None;
                fit.parameter_rules.clear();
                fit.relational_constraints.clear();
                super::helpers::prune_fit_stale_parameter_refs(fit, &state.dsl_compile_cache);
                sync_summary_parameter_for_fit(fit, &state.dsl_compile_cache);
            });
            clear_fit_parameter_drafts(state);
        }
    }

    form.ui.add_space(6.0);
    if state.custom_dsl_enabled {
        form.section_title_with_tooltip(
            "Custom Explicit / Implicit / ODE DSL Equation",
            "Write a custom algebraic, implicit, or differential equation (ODE) model with user-defined parameters.",
        );
        if let Some(preset_src) = form.segmented_row([
            SegmentItem::new("fit.eq.dsl.explicit", "Explicit Example", "Y = Top * X / (Kd + X)", false),
            SegmentItem::new("fit.eq.dsl.implicit", "Implicit F(X,Y)=0", "Y + Km * ln(Y / Y0) - Y0 + Vmax * X = 0", false),
            SegmentItem::new("fit.eq.dsl.ode", "ODE Decay dy/dt", "dy/dt = -k_el * Y\ny(0) = Y0", false),
        ]) {
            state.custom_equation_draft = String::from(preset_src);
            edit_fit_draft(spec, intents, |fit| {
                fit.custom_dsl = Some(state.custom_equation_draft.clone());
                fit.parameter_rules.clear();
                fit.relational_constraints.clear();
                super::helpers::prune_fit_stale_parameter_refs(fit, &state.dsl_compile_cache);
                sync_summary_parameter_for_fit(fit, &state.dsl_compile_cache);
            });
            clear_fit_parameter_drafts(state);
        }
        let edit_resp = crate::egui_shell::ui_kit::input_border_scope(form.ui, form.tokens, |ui| {
            ui.add_sized(
                Vec2::new(ui.available_width().max(180.0), 74.0),
                crate::egui_shell::ui_kit::multiline_text_edit(&mut state.custom_equation_draft).id(Id::unique("fit.eq.custom_dsl")).code_editor(),
            )
        });
        form.record_response(
            &edit_resp,
            crate::egui_shell::FrameInspectEntryInput::new("fit.eq.custom_dsl", "textbox", "Custom DSL Equation")
                .value(Some(serde_json::json!(state.custom_equation_draft))),
        );
        if edit_resp.changed() {
            let compiled_params = super::cached_dsl_compile(&state.dsl_compile_cache, &state.custom_equation_draft).ok().map(|c| c.param_names);
            edit_fit_draft(spec, intents, |fit| {
                fit.custom_dsl = Some(state.custom_equation_draft.clone());
                if compiled_params.is_some() {
                    super::helpers::prune_fit_stale_parameter_refs(fit, &state.dsl_compile_cache);
                    sync_summary_parameter_for_fit(fit, &state.dsl_compile_cache);
                }
            });
            if let Some(valid) = compiled_params {
                state.initial_override_drafts.retain(|k, _| valid.contains(k));
                state.constant_drafts.retain(|k, _| valid.contains(k));
                state.lower_bound_drafts.retain(|k, _| valid.contains(k));
                state.upper_bound_drafts.retain(|k, _| valid.contains(k));
            }
        }
        let dsl_valid = match super::cached_dsl_compile(&state.dsl_compile_cache, &state.custom_equation_draft) {
            Ok(compiled) => {
                let kind_str = match compiled.kind {
                    DslEquationKind::Explicit => "Explicit algebraic",
                    DslEquationKind::Implicit => "Implicit root-solve F(x,y)=0",
                    DslEquationKind::OdeFirstOrder => "First-order RK45 ODE",
                };
                form.ui.label(
                    egui::RichText::new(format!("Valid equation ({kind_str}): parameters {}", compiled.param_names.join(", ")))
                        .small()
                        .color(tokens.text_muted),
                );
                true
            }
            Err(err) => {
                let err_resp =
                    form.ui.add(egui::Label::new(egui::RichText::new(format!("Equation error: {err}")).small().color(tokens.error)).wrap());
                form.record_visible(&err_resp, crate::egui_shell::FrameInspectEntryInput::new("fit.eq.custom_dsl.error", "alert", &err));
                false
            }
        };
        form.ui.add_space(6.0);
        super::user_equations::render_user_equation_library_panel(&mut form, dsl_valid, state, intents);
    } else {
        let mut active_cat = state.active_category_filter;

        let search_hint = tr(locale, "fit.eq.search.placeholder").replace("{n}", &builtin_count.to_string());
        let search_label = tr(locale, "fit.eq.search.label");
        let clear_label = tr(locale, "fit.eq.search.clear");
        let clear_en = if state.model_search.trim().is_empty() {
            ControlEnablement::disabled(tr(locale, "analyze.search.clear_disabled"))
        } else {
            ControlEnablement::enabled()
        };
        form.horizontal(|row| {
            let clear_w = row.ui.ctx().fonts_mut(|f| {
                f.layout_no_wrap(clear_label.to_owned(), egui::FontId::proportional(row.tokens.metrics.font_ui_body_pt), row.tokens.text_primary)
                    .size()
                    .x
            }) + 28.0;
            let q_resp = crate::egui_shell::ui_kit::input_border_scope(row.ui, row.tokens, |ui| {
                ui.add_sized(
                    Vec2::new((ui.available_width() - clear_w).max(120.0), row.tokens.metrics.min_hit_target_pt),
                    crate::egui_shell::ui_kit::singleline_text_edit(&mut state.model_search)
                        .id(Id::unique("fit.eq.search"))
                        .hint_text(search_hint.as_str()),
                )
            });
            row.record_response(
                &q_resp,
                crate::egui_shell::FrameInspectEntryInput::new("fit.eq.search", "textbox", search_label)
                    .value(Some(serde_json::json!(state.model_search))),
            );
            if row.modal_seg_btn("fit.eq.search.clear", clear_label, false, &clear_en) {
                state.model_search.clear();
            }
        });

        form.ui.add_space(if short_viewport { form.tokens.metrics.space_xs } else { form.tokens.metrics.space_sm });
        let all_cats_label = tr(locale, "fit.eq.category.all");
        let cat_heading = format!("{}:", tr(locale, "fit.eq.category.label"));
        let cat_a11y_title = tr(locale, "fit.eq.category.accessible_name");
        let selected_cat_label = active_cat.map_or(all_cats_label, |c| eq_category_label(c, locale));
        let mut next_cat_pick: Option<Option<EquationCategory>> = None;
        form.horizontal_wrapped(|row| {
            let m = row.tokens.metrics;
            row.ui.spacing_mut().item_spacing.x = m.space_md;
            row.ui.label(egui::RichText::new(cat_heading).color(row.tokens.text_primary));
            let drop_w = (row.ui.available_width() - 4.0).clamp_or_lo(150.0, 220.0);
            let cb = dropdown("fit_eq_category_filter", selected_cat_label)
                .width(drop_w)
                .emphasized_border(true)
                .accessible_name(format!("{cat_a11y_title}: {selected_cat_label}"))
                .show_ui(row.ui, |ui| {
                    let all_resp = ui.add(egui::Button::selectable(active_cat.is_none(), all_cats_label));
                    record_widget(
                        ui,
                        row.meta,
                        &all_resp,
                        WidgetMetaSpec {
                            value: Some(json!(active_cat.is_none())),
                            ..WidgetMetaSpec::new("fit.eq.cat.all", "option", all_cats_label, ZLayer::DropdownMenu)
                        },
                    );
                    if all_resp.clicked() {
                        next_cat_pick = Some(None);
                    }
                    for &cat in &ALL_EQ_CATEGORIES {
                        let lbl = eq_category_label(cat, locale);
                        let is_sel = active_cat == Some(cat);
                        let opt_resp = ui.add(egui::Button::selectable(is_sel, lbl));
                        let wid = format!("fit.eq.cat.{cat:?}");
                        record_widget(
                            ui,
                            row.meta,
                            &opt_resp,
                            WidgetMetaSpec { value: Some(json!(is_sel)), ..WidgetMetaSpec::new(&wid, "option", lbl, ZLayer::DropdownMenu) },
                        );
                        if opt_resp.clicked() {
                            next_cat_pick = Some(Some(cat));
                        }
                    }
                });
            if let Some(popup_resp) = &cb.popup_response {
                let popup_rect = popup_resp.rect;
                let clipped = if row.meta.viewport_rect.is_positive() { row.meta.viewport_rect.intersect(popup_rect) } else { popup_rect };
                if clipped.is_positive() {
                    let ak_cat = cat_a11y_title.to_owned();
                    popup_resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::Menu, true, ak_cat.clone()));
                    row.meta.record(FrameInspectNodeMeta {
                        egui_id: popup_resp.id,
                        accesskit_id: popup_resp.id.accesskit_id(),
                        widget_id: String::from("popup.fit_eq_category_filter"),
                        role: String::from("listbox"),
                        label: cat_a11y_title.to_owned(),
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
                    value: Some(json!(selected_cat_label)),
                    ellipsized: cb.ellipsized,
                    full_label: cb.ellipsized.then_some(selected_cat_label),
                    ..WidgetMetaSpec::new("fit.eq.category_filter", "combobox", selected_cat_label, row.z_layer)
                },
            );
            let has_valid_builtin = nl.custom_dsl.is_none() && builtin_catalog().iter().any(|e| e.id == nl.equation_id);
            super::user_equations::render_clone_builtin_button(row, &nl.equation_id, has_valid_builtin, state, intents);
        });
        if let Some(picked_cat) = next_cat_pick {
            active_cat = picked_cat;
            state.active_category_filter = active_cat;
        }

        form.ui.add_space(4.0);
        let q = state.model_search.trim().to_lowercase();
        let matches: Vec<&EquationCatalogEntry> = builtin_catalog()
            .iter()
            .filter(|e| {
                active_cat.is_none_or(|c| e.category == c)
                    && (q.is_empty()
                        || e.id.to_lowercase().contains(&q)
                        || e.name.to_lowercase().contains(&q)
                        || eq_category_label(e.category, locale).to_lowercase().contains(&q)
                        || eq_category_label(e.category, "en").to_lowercase().contains(&q))
            })
            .collect();
        let showing_lbl =
            tr(locale, "fit.eq.showing_count").replace("{shown}", &matches.len().to_string()).replace("{total}", &builtin_count.to_string());
        form.ui.label(egui::RichText::new(showing_lbl).small().color(tokens.text_muted));
        form.ui.add_space(2.0);
        // Dedicated bounded radio list sized to an exact whole number of rows so the bottom row
        // is never sliced horizontally in half above the modal footer and a scrollbar stays visible.
        let used_h = (form.ui.cursor().top() - tab_top).max(0.0);
        let row_h = tokens.metrics.min_hit_target_pt;
        let row_gap = 2.0_f32;
        let row_pitch = row_h + row_gap;
        let frame_pad_y = 8.0_f32;
        let min_rows = if short_viewport { 3.0_f32 } else { 4.0_f32 };
        let rem_h = (avail_h - used_h - frame_pad_y - 4.0).max(row_pitch * min_rows);
        let visible_rows = ((rem_h + row_gap) / row_pitch).floor().clamp_or_lo(min_rows, 12.0);
        let list_viewport_h = visible_rows * row_h + (visible_rows - 1.0) * row_gap;
        let list_w = form.ui.available_width().max(160.0);
        let en = ControlEnablement::enabled();
        let meta = &mut *form.meta;
        let list_frame = egui::Frame::NONE
            .fill(tokens.surface_card)
            .stroke(Stroke::new(tokens.metrics.stroke_thin_pt, crate::egui_shell::ui_kit::card_edge_color(tokens)))
            .corner_radius(egui::CornerRadius::same(tokens.metrics.radius_sm))
            .inner_margin(egui::Margin::symmetric(6, 4));
        list_frame.show(form.ui, |ui| {
            ui.set_width((list_w - 12.0).max(140.0));
            let inner_w = (ui.available_width() - 16.0).max(120.0);
            let saved_scroll = crate::egui_shell::ui_kit::apply_muted_scroll_visuals(ui, tokens);
            egui::ScrollArea::vertical()
                .id_salt("fit.eq.list_scroll")
                .max_height(list_viewport_h)
                .min_scrolled_height(list_viewport_h)
                .auto_shrink([false, false])
                .scroll_source(egui::scroll_area::ScrollSource { mouse_wheel: true, scroll_bar: true, ..egui::scroll_area::ScrollSource::NONE })
                .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysVisible)
                .show(ui, |ui| {
                    saved_scroll.restore(ui);
                    ui.set_width(inner_w);
                    ui.set_max_width(inner_w);
                    ui.spacing_mut().item_spacing.y = row_gap;
                    let should_scroll_selected =
                        nl.custom_dsl.is_none() && state.last_scrolled_equation_id.as_deref() != Some(nl.equation_id.as_str());
                    let mut list_form = FormCtx::modal(ui, tokens, meta);
                    for entry in matches {
                        let selected = nl.custom_dsl.is_none() && nl.equation_id == entry.id;
                        let lbl = format!("{} [{}]", entry.name, entry.param_names.join(", "));
                        let row_top = list_form.ui.cursor().top();
                        let clicked = list_form.modal_radio(&format!("fit.eq.item.{}", entry.id), &lbl, selected, &en);
                        if selected && should_scroll_selected {
                            let row_rect = egui::Rect::from_min_size(egui::pos2(list_form.ui.min_rect().left(), row_top), Vec2::new(inner_w, row_h));
                            list_form.ui.scroll_to_rect(row_rect, Some(egui::Align::Center));
                            state.last_scrolled_equation_id = Some(nl.equation_id.clone());
                        }
                        if clicked && !selected {
                            state.last_builtin_equation_id = Some(entry.id.clone());
                            edit_fit_draft(spec, intents, |fit| {
                                fit.equation_id = entry.id.clone();
                                fit.custom_dsl = None;
                                fit.parameter_rules.clear();
                                fit.relational_constraints.clear();
                                super::helpers::prune_fit_stale_parameter_refs(fit, &state.dsl_compile_cache);
                                sync_summary_parameter_for_fit(fit, &state.dsl_compile_cache);
                            });
                            clear_fit_parameter_drafts(state);
                        }
                    }
                });
            saved_scroll.restore(ui);
        });
    }

    if short_viewport {
        form.ui.add_space(6.0);
        render_model_preview_and_guidance(&mut form, nl, param_names, tokens, locale);
    }
}

const ALL_EQ_CATEGORIES: [EquationCategory; 14] = [
    EquationCategory::DoseResponseStimulation,
    EquationCategory::DoseResponseInhibition,
    EquationCategory::ReceptorBinding,
    EquationCategory::EnzymeKinetics,
    EquationCategory::Exponential,
    EquationCategory::Polynomial,
    EquationCategory::Gaussian,
    EquationCategory::SineWave,
    EquationCategory::Growth,
    EquationCategory::Peak,
    EquationCategory::StandardCurve,
    EquationCategory::Radiobiology,
    EquationCategory::NistBenchmark,
    EquationCategory::UserDefined,
];

fn eq_category_label(cat: EquationCategory, locale: &str) -> &'static str {
    match cat {
        EquationCategory::DoseResponseStimulation => tr(locale, "fit.eq.cat.dose_response_stim"),
        EquationCategory::DoseResponseInhibition => tr(locale, "fit.eq.cat.dose_response_inhib"),
        EquationCategory::ReceptorBinding => tr(locale, "fit.eq.cat.binding"),
        EquationCategory::EnzymeKinetics => tr(locale, "fit.eq.cat.enzyme_kinetics"),
        EquationCategory::Exponential => tr(locale, "fit.eq.cat.exponential"),
        EquationCategory::Polynomial => tr(locale, "fit.eq.cat.polynomial"),
        EquationCategory::Gaussian => tr(locale, "fit.eq.cat.gaussian"),
        EquationCategory::SineWave => tr(locale, "fit.eq.cat.sine_wave"),
        EquationCategory::Growth => tr(locale, "fit.eq.cat.growth"),
        EquationCategory::Peak => tr(locale, "fit.eq.cat.peak"),
        EquationCategory::StandardCurve => tr(locale, "fit.eq.cat.standard_curve"),
        EquationCategory::Radiobiology => tr(locale, "fit.eq.cat.radiobiology"),
        EquationCategory::NistBenchmark => tr(locale, "fit.eq.cat.nist_strd"),
        EquationCategory::UserDefined => tr(locale, "fit.eq.cat.user_defined"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::egui_shell::UiIntent;
    use curvebook_doc::{AnalysisKind, AnalysisSpec, DataSheet, LevelNumbering, MultipleVariablesTable, SheetId, VariableRole};

    #[test]
    fn mv_y_column_change_clears_stale_level_numbering() {
        let mut doc = ProjectDocument::new("FitMvY").expect("doc");
        let mut mv = MultipleVariablesTable::new(4, 2).expect("mv");
        mv.variables[0].title = String::from("Dose");
        mv.variables[1].title = String::from("RespA");
        mv.variables[2].title = String::from("RespB");
        mv.variables[3].title = String::from("Group");
        mv.variables[3].role = VariableRole::Categorical;
        doc.add_data_sheet(DataSheet::new("mv-1", "Assay", TableArchetype::MultipleVariables(mv)).expect("ds")).expect("add");

        let mut nl = NonlinearFitSpec::new("straight_line");
        nl.mv_x_columns = vec![0];
        nl.mv_y_columns = vec![1, 2];
        nl.mv_group_columns = vec![3];
        let mut spec =
            AnalysisSpec::new(SheetId::new("res-fit"), SheetId::new("mv-1"), AnalysisKind::NonlinearRegression(Box::new(nl.clone()))).expect("spec");
        spec.level_numbering = vec![LevelNumbering {
            columns: vec![3],
            levels: vec![
                vec![String::from("WT"), String::from("__cb_y_0")],
                vec![String::from("KO"), String::from("__cb_y_0")],
                vec![String::from("WT"), String::from("__cb_y_1")],
                vec![String::from("KO"), String::from("__cb_y_1")],
            ],
        }];

        let ctx = egui::Context::default();
        let tokens = Tokens::default();
        let raw =
            || egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0))), ..Default::default() };
        let mut meta = FrameInspectMeta::default();
        for _ in 0..2 {
            meta = FrameInspectMeta::default();
            let mut out = ctx.run_ui(raw(), |ui| {
                render_fit_data_tab(ui, &doc, &spec, &nl, &tokens, &mut meta, &mut PendingUiIntents::default());
            });
            out.textures_delta.clear();
        }

        let pos = meta.find_by_widget_id("fit.mv.y.1").expect("fit.mv.y.1").clipped_rect.center();
        let mut click_intents = PendingUiIntents::default();
        for pressed in [true, false] {
            let mut input = raw();
            input.events.push(egui::Event::PointerMoved(pos));
            input.events.push(egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE });
            let mut out_c = ctx.run_ui(input, |ui| {
                render_fit_data_tab(ui, &doc, &spec, &nl, &tokens, &mut FrameInspectMeta::default(), &mut click_intents);
            });
            out_c.textures_delta.clear();
        }
        let updated = click_intents
            .intents()
            .iter()
            .find_map(|i| match i {
                UiIntent::SetEditParamsDraft { spec } => Some(spec.as_ref()),
                _ => None,
            })
            .expect("SetEditParamsDraft on Y change");
        let AnalysisKind::NonlinearRegression(updated_nl) = &updated.kind else {
            panic!("expected nonlinear regression");
        };
        assert_eq!(updated_nl.mv_y_column, Some(1));
        assert!(updated_nl.mv_y_columns.is_empty());
        assert!(updated.level_numbering.is_empty(), "changing mv_y_column/mv_y_columns must clear stale level_numbering");
    }
}
