//! `[Constrain]` and `[Initial Values]` tabs for the `Nonlinear Curve Fitting` modal.

use curvebook_doc::{HookSource, ParameterRule, ParameterScope, ProjectDocument, RelationalConstraint, RelationalConstraintOp};
use curvebook_fit::resolve_model_from_spec;
use egui::{Context, Id, Stroke, Ui, Vec2};
use serde_json::json;

use crate::dialogs_canvas::ConstantHookPickerState;
use crate::i18n::tr;
use crate::inspect::ZLayer;
use crate::modal_predicates::ControlEnablement;

use super::super::form_ctx::{FormCtx, ModalButtonSpec, SegmentItem, StepperRowSpec};
use super::super::ui_kit::{
    ButtonSpec, ButtonWidth, LinkButtonSpec, TooltipMode, TooltipSpec, WidgetMetaSpec, link_button, record_widget, toggle_button,
};
use super::super::widgets::dropdown;
use super::super::{FrameInspectEntryInput, FrameInspectMeta, FrameInspectNodeMeta, PendingUiIntents, Tokens};
use super::InitialGuessCache;
use super::helpers::{default_param_rule_for_model, edit_fit_draft, extract_fit_data_points, format_fit_number, parse_fit_number, update_param_rule};
use super::{FitModalEguiState, FitTabCtx};

pub(super) fn render_fit_constrain_tab(
    _ctx: &Context,
    ui: &mut Ui,
    tab_ctx: &FitTabCtx<'_>,
    state: &mut FitModalEguiState,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let FitTabCtx { result_sheet_id, doc, spec, nl, param_names, locale_preset, .. } = *tab_ctx;
    let mut form = FormCtx::modal(ui, tokens, meta);
    form.section_title_with_tooltip(
        "Parameter Constraints, Sharing & Constant Hooks",
        "Fix a parameter to a constant, bound it to a range, share it globally across datasets, or link it to an Info Sheet constant.",
    );
    if state.inline_hook_param.as_ref().is_some_and(|p| !param_names.contains(p)) {
        state.inline_hook_param = None;
    }
    let mut hook_target: Option<String> = state.inline_hook_param.clone();
    let en = ControlEnablement::enabled();

    let saved_item_y = form.ui.spacing().item_spacing.y;
    form.ui.spacing_mut().item_spacing.y = 3.0;
    for p in param_names {
        let existing_idx = nl.parameter_rules.iter().position(|r| r.name == *p);
        let rule = existing_idx.map_or_else(|| default_param_rule_for_model(nl, p), |i| nl.parameter_rules[i].clone());
        egui::Frame::group(form.ui.style()).inner_margin(egui::Margin::symmetric(8, 2)).show(form.ui, |ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            let mut grp = FormCtx::modal(ui, tokens, form.meta);
            grp.horizontal(|hdr| {
                hdr.ui.label(egui::RichText::new(p).strong().color(tokens.text_strong));
                hdr.ui.add_space(hdr.tokens.metrics.space_md);
                let hook_wid = format!("fit.con.hook.{p}");
                let hook_lbl = format!("Link Constant ({p})");
                let hook_selected = matches!(rule.scope, ParameterScope::HookedConstant(_)) || hook_target.as_deref() == Some(p.as_str());
                let (_, hook_clicked) = toggle_button(
                    hdr.ui,
                    tokens,
                    Some(hdr.meta),
                    ButtonSpec {
                        widget_id: &hook_wid,
                        selected: hook_selected,
                        enabled: en.enabled,
                        disabled_reason: en.disabled_reason.as_deref(),
                        tooltip: Some("Bind this parameter dynamically to an Info Sheet constant, upstream result, or column title."),
                        tooltip_mode: TooltipMode::ModalAlwaysOpen,
                        z_layer: ZLayer::ModalDialog,
                        width: ButtonWidth::FitText { min_w: 88.0, max_w: 220.0, pad_x: 16.0 },
                        height: tokens.metrics.min_hit_target_pt,
                        font_size: tokens.metrics.font_ui_small_pt,
                        a11y_selectable: true,
                        ..ButtonSpec::new(&hook_lbl)
                    },
                );
                if hook_clicked {
                    hook_target = if hook_target.as_deref() == Some(p.as_str()) { None } else { Some(p.clone()) };
                    state.inline_hook_param.clone_from(&hook_target);
                }
            });
            let locale = grp.tokens.locale;
            if let Some(slug) = grp.segmented_row([
                SegmentItem::new(
                    format!("fit.con.rule.{p}.local"),
                    tr(locale, "fit.constraint.scope_free"),
                    "local",
                    matches!(rule.scope, ParameterScope::Local),
                ),
                SegmentItem::new(
                    format!("fit.con.rule.{p}.shared"),
                    tr(locale, "fit.constraint.scope_shared"),
                    "shared",
                    matches!(rule.scope, ParameterScope::SharedGlobal),
                ),
                SegmentItem::new(
                    format!("fit.con.rule.{p}.fixed"),
                    tr(locale, "fit.constraint.scope_constant"),
                    "fixed",
                    matches!(rule.scope, ParameterScope::Constant(_)),
                ),
                SegmentItem::new(
                    format!("fit.con.rule.{p}.col_title"),
                    tr(locale, "fit.constraint.scope_col_title"),
                    "col_title",
                    matches!(rule.scope, ParameterScope::ColumnTitleConstant),
                ),
            ]) {
                if let ParameterScope::Constant(prev) = rule.scope {
                    state.remembered_constants.insert(p.clone(), prev);
                }
                let new_scope = match slug {
                    "shared" => ParameterScope::SharedGlobal,
                    "fixed" => {
                        let cur = match rule.scope {
                            ParameterScope::Constant(v) => v,
                            _ => state
                                .remembered_constants
                                .get(p)
                                .copied()
                                .or_else(|| state.constant_drafts.get(p).and_then(|s| parse_fit_number(s, locale_preset)))
                                .unwrap_or(1.0),
                        };
                        state.remembered_constants.insert(p.clone(), cur);
                        state.constant_drafts.insert(p.clone(), format_fit_number(cur, locale_preset));
                        ParameterScope::Constant(cur)
                    }
                    "col_title" => ParameterScope::ColumnTitleConstant,
                    _ => ParameterScope::Local,
                };
                update_param_rule(spec, p, |r| r.scope = new_scope, intents);
            }

            if let ParameterScope::Constant(val) = rule.scope {
                let mut text = state.constant_drafts.get(p).cloned().unwrap_or_else(|| format_fit_number(val, locale_preset));
                grp.horizontal(|row| {
                    row.ui.label(crate::i18n::tr(tokens.locale, "fit.constraint.constant_value"));
                    let ed = crate::egui_shell::ui_kit::input_border_scope(row.ui, row.tokens, |ui| {
                        ui.add_sized(
                            Vec2::new(90.0, row.tokens.metrics.min_hit_target_pt),
                            crate::egui_shell::ui_kit::singleline_text_edit(&mut text).id(Id::unique(("fit_con_const", p.as_str()))),
                        )
                    });
                    row.record_response(
                        &ed,
                        crate::egui_shell::FrameInspectEntryInput::new(&format!("fit.con.const.{p}"), "textbox", &format!("{p} Constant Value"))
                            .value(Some(serde_json::json!(text))),
                    );
                    if ed.changed() {
                        state.constant_drafts.insert(p.clone(), text.clone());
                        if let Some(parsed) = parse_fit_number(&text, locale_preset) {
                            state.remembered_constants.insert(p.clone(), parsed);
                            update_param_rule(spec, p, |r| r.scope = ParameterScope::Constant(parsed), intents);
                        }
                    } else if !state.constant_drafts.contains_key(p) {
                        state.constant_drafts.insert(p.clone(), text);
                    }
                });
            } else if let ParameterScope::HookedConstant(ref src) = rule.scope {
                let link_lbl = format!("Linked constant: {}", format_hook_source_short(doc, src));
                let tip_summary = format!("Open constant link browser for {p}");
                let link_wid = format!("fit.con.linked_hook.{p}");
                let link_resp = link_button(
                    grp.ui,
                    tokens,
                    grp.meta,
                    LinkButtonSpec {
                        font_size: tokens.metrics.font_ui_small_pt,
                        value: Some(serde_json::json!({ "parameter": p.as_str() })),
                        tooltip: Some(TooltipSpec::new("Change Linked Constant").with_summary(&tip_summary)),
                        tooltip_mode: TooltipMode::ModalAlwaysOpen,
                        pad_x: 2.0,
                        ..LinkButtonSpec::new(&link_wid, &link_lbl, ZLayer::ModalDialog)
                    },
                );
                if link_resp.clicked() {
                    hook_target = Some(p.clone());
                    state.inline_hook_param.clone_from(&hook_target);
                }
            }

            render_param_bound_inputs(&mut grp, tab_ctx, p, &rule, state, intents);

            if hook_target.as_deref() == Some(p.as_str()) {
                grp.ui.add_space(4.0);
                let cache_hit = state.inline_hook_options_cache.as_ref().is_some_and(|c| {
                    c.mutation_seq == tab_ctx.mutation_seq
                        && c.result_sheet_id == *result_sheet_id
                        && c.param_name == *p
                        && c.decimal_separator == locale_preset.decimal_separator
                });
                if !cache_hit {
                    let mut picker = ConstantHookPickerState::default();
                    picker.open_for_document_with_locale(result_sheet_id.clone(), Some(p.clone()), doc, locale_preset);
                    state.inline_hook_options_cache = Some(super::InlineHookOptionsCache {
                        mutation_seq: tab_ctx.mutation_seq,
                        result_sheet_id: result_sheet_id.clone(),
                        param_name: p.clone(),
                        decimal_separator: locale_preset.decimal_separator,
                        options: picker.options,
                    });
                }
                let mut close_inline_hook = false;
                egui::Frame::NONE
                    .fill(tokens.surface_recessed)
                    .stroke(Stroke::new(1.0, tokens.divider))
                    .corner_radius(egui::CornerRadius::same(tokens.metrics.radius_md))
                    .inner_margin(Vec2::new(tokens.metrics.space_md, tokens.metrics.space_xs))
                    .show(grp.ui, |ui| {
                        let mut hook_form = FormCtx::modal(ui, tokens, grp.meta);
                        hook_form.horizontal(|hdr| {
                            hdr.section_title_with_tooltip(
                                &format!("Link Constant to {p}"),
                                "Bind this fit parameter dynamically to a named Info Sheet constant so updates propagate automatically.",
                            );
                            hdr.ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                let mut btn_form = FormCtx::modal(ui, tokens, hdr.meta);
                                if btn_form.modal_seg_btn(&format!("fit.con.hook_close.{p}"), "Close", false, &en) {
                                    close_inline_hook = true;
                                }
                            });
                        });
                        let saved_scroll = crate::egui_shell::ui_kit::apply_muted_scroll_visuals(hook_form.ui, tokens);
                        egui::ScrollArea::vertical()
                            .id_salt(("fit.con.hook_opt.scroll", p.as_str()))
                            .max_height(140.0)
                            .auto_shrink([false, true])
                            .show(hook_form.ui, |ui| {
                                saved_scroll.restore(ui);
                                let mut scroll_form = FormCtx::modal(ui, tokens, hook_form.meta);
                                let options = state.inline_hook_options_cache.as_ref().map(|c| c.options.as_slice()).unwrap_or(&[]);
                                if options.is_empty() {
                                    scroll_form.ui.label(
                                        egui::RichText::new("No linkable Info constants, result scalars, or numeric column titles in this project.")
                                            .small()
                                            .color(tokens.text_muted),
                                    );
                                } else {
                                    for opt in options {
                                        if scroll_form.modal_seg_btn(
                                            &format!("fit.con.hook_opt.{p}.{}", opt.label),
                                            &format!("{} ({})", opt.label, opt.preview_value),
                                            false,
                                            &en,
                                        ) {
                                            let source = opt.source.clone();
                                            update_param_rule(spec, p, move |r| r.scope = ParameterScope::HookedConstant(source), intents);
                                            close_inline_hook = true;
                                        }
                                    }
                                }
                            });
                        saved_scroll.restore(hook_form.ui);
                    });
                if close_inline_hook {
                    state.inline_hook_param = None;
                }
            }
        });
    }

    form.ui.spacing_mut().item_spacing.y = saved_item_y;
    form.ui.add_space(tokens.metrics.space_xs);
    render_relational_constraints_section(&mut form, tab_ctx, state, intents);
    form.ui.add_space(tokens.metrics.space_md);
}

const ALL_REL_OPS: [RelationalConstraintOp; 4] = [
    RelationalConstraintOp::GreaterThan,
    RelationalConstraintOp::GreaterOrEqual,
    RelationalConstraintOp::LessThan,
    RelationalConstraintOp::LessOrEqual,
];

const fn rel_op_symbol(op: RelationalConstraintOp) -> &'static str {
    match op {
        RelationalConstraintOp::GreaterThan => ">",
        RelationalConstraintOp::GreaterOrEqual => ">=",
        RelationalConstraintOp::LessThan => "<",
        RelationalConstraintOp::LessOrEqual => "<=",
    }
}

const fn rel_op_slug(op: RelationalConstraintOp) -> &'static str {
    match op {
        RelationalConstraintOp::GreaterThan => "gt",
        RelationalConstraintOp::GreaterOrEqual => "ge",
        RelationalConstraintOp::LessThan => "lt",
        RelationalConstraintOp::LessOrEqual => "le",
    }
}

fn record_dropdown_popup(row: &mut FormCtx<'_>, popup_resp: Option<&egui::Response>, popup_wid: &str, label: &str) {
    if let Some(resp) = popup_resp {
        let popup_rect = resp.rect;
        let clipped = if row.meta.viewport_rect.is_positive() { row.meta.viewport_rect.intersect(popup_rect) } else { popup_rect };
        if clipped.is_positive() {
            let owned = label.to_owned();
            resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::Menu, true, owned.clone()));
            row.meta.record(FrameInspectNodeMeta {
                egui_id: resp.id,
                accesskit_id: resp.id.accesskit_id(),
                widget_id: popup_wid.to_owned(),
                role: String::from("listbox"),
                label: label.to_owned(),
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
}

fn render_relational_constraints_section(
    form: &mut FormCtx<'_>,
    tab_ctx: &FitTabCtx<'_>,
    state: &mut FitModalEguiState,
    intents: &mut PendingUiIntents,
) {
    let FitTabCtx { spec, nl, param_names, locale_preset, .. } = *tab_ctx;
    let locale = form.tokens.locale;
    form.section_title_with_tooltip(tr(locale, "fit.con.rel.section"), tr(locale, "fit.con.rel.tooltip"));

    while state.relational_margin_drafts.len() < nl.relational_constraints.len() {
        let idx = state.relational_margin_drafts.len();
        let val = nl.relational_constraints.get(idx).map_or(0.0, |rc| rc.margin);
        state.relational_margin_drafts.push(format_fit_number(val, locale_preset));
    }
    state.relational_margin_drafts.truncate(nl.relational_constraints.len());

    if nl.relational_constraints.is_empty() {
        form.ui.label(egui::RichText::new(tr(locale, "fit.con.rel.empty")).small().color(form.tokens.text_muted));
    }

    let mut remove_idx: Option<usize> = None;
    for (idx, rc) in nl.relational_constraints.iter().enumerate() {
        let mut margin_text = state.relational_margin_drafts.get(idx).cloned().unwrap_or_else(|| format_fit_number(rc.margin, locale_preset));
        let mut next_lhs: Option<String> = None;
        let mut next_op: Option<RelationalConstraintOp> = None;
        let mut next_rhs: Option<String> = None;
        let mut next_margin: Option<f64> = None;

        form.ui.group(|ui| {
            let mut row = FormCtx::modal(ui, form.tokens, form.meta);
            row.horizontal_wrapped(|r| {
                let lhs_wid = format!("fit.con.rel.{idx}.lhs");
                let lhs_cb = dropdown(format!("fit_rel_lhs_{idx}"), &rc.lhs_param)
                    .width(120.0)
                    .emphasized_border(true)
                    .accessible_name(format!("Constraint {} LHS: {}", idx + 1, rc.lhs_param))
                    .show_ui(r.ui, |ui| {
                        for p in param_names {
                            let is_sel = rc.lhs_param == *p;
                            let resp = ui.add(egui::Button::selectable(is_sel, p));
                            let opt_wid = format!("fit.con.rel.{idx}.lhs.{p}");
                            record_widget(
                                ui,
                                r.meta,
                                &resp,
                                WidgetMetaSpec { value: Some(json!(is_sel)), ..WidgetMetaSpec::new(&opt_wid, "option", p, ZLayer::DropdownMenu) },
                            );
                            if resp.clicked() {
                                next_lhs = Some(p.clone());
                            }
                        }
                    });
                record_dropdown_popup(r, lhs_cb.popup_response.as_ref(), &format!("popup.fit_rel_lhs_{idx}"), "LHS Parameter");
                record_widget(
                    r.ui,
                    r.meta,
                    &lhs_cb.response,
                    WidgetMetaSpec {
                        value: Some(json!(rc.lhs_param)),
                        ellipsized: lhs_cb.ellipsized,
                        full_label: lhs_cb.ellipsized.then_some(rc.lhs_param.as_str()),
                        ..WidgetMetaSpec::new(&lhs_wid, "combobox", &rc.lhs_param, r.z_layer)
                    },
                );

                let op_sym = rel_op_symbol(rc.op);
                let op_wid = format!("fit.con.rel.{idx}.op");
                let op_cb = dropdown(format!("fit_rel_op_{idx}"), op_sym)
                    .width(64.0)
                    .emphasized_border(true)
                    .accessible_name(format!("Constraint {} Operator: {op_sym}", idx + 1))
                    .show_ui(r.ui, |ui| {
                        for &op in &ALL_REL_OPS {
                            let sym = rel_op_symbol(op);
                            let is_sel = rc.op == op;
                            let resp = ui.add(egui::Button::selectable(is_sel, sym));
                            let opt_wid = format!("fit.con.rel.{idx}.op.{}", rel_op_slug(op));
                            record_widget(
                                ui,
                                r.meta,
                                &resp,
                                WidgetMetaSpec { value: Some(json!(is_sel)), ..WidgetMetaSpec::new(&opt_wid, "option", sym, ZLayer::DropdownMenu) },
                            );
                            if resp.clicked() {
                                next_op = Some(op);
                            }
                        }
                    });
                record_dropdown_popup(r, op_cb.popup_response.as_ref(), &format!("popup.fit_rel_op_{idx}"), "Operator");
                record_widget(
                    r.ui,
                    r.meta,
                    &op_cb.response,
                    WidgetMetaSpec { value: Some(json!(op_sym)), ..WidgetMetaSpec::new(&op_wid, "combobox", op_sym, r.z_layer) },
                );

                let rhs_wid = format!("fit.con.rel.{idx}.rhs");
                let rhs_cb = dropdown(format!("fit_rel_rhs_{idx}"), &rc.rhs_param)
                    .width(120.0)
                    .emphasized_border(true)
                    .accessible_name(format!("Constraint {} RHS: {}", idx + 1, rc.rhs_param))
                    .show_ui(r.ui, |ui| {
                        for p in param_names {
                            let is_sel = rc.rhs_param == *p;
                            let resp = ui.add(egui::Button::selectable(is_sel, p));
                            let opt_wid = format!("fit.con.rel.{idx}.rhs.{p}");
                            record_widget(
                                ui,
                                r.meta,
                                &resp,
                                WidgetMetaSpec { value: Some(json!(is_sel)), ..WidgetMetaSpec::new(&opt_wid, "option", p, ZLayer::DropdownMenu) },
                            );
                            if resp.clicked() {
                                next_rhs = Some(p.clone());
                            }
                        }
                    });
                record_dropdown_popup(r, rhs_cb.popup_response.as_ref(), &format!("popup.fit_rel_rhs_{idx}"), "RHS Parameter");
                record_widget(
                    r.ui,
                    r.meta,
                    &rhs_cb.response,
                    WidgetMetaSpec {
                        value: Some(json!(rc.rhs_param)),
                        ellipsized: rhs_cb.ellipsized,
                        full_label: rhs_cb.ellipsized.then_some(rc.rhs_param.as_str()),
                        ..WidgetMetaSpec::new(&rhs_wid, "combobox", &rc.rhs_param, r.z_layer)
                    },
                );

                r.ui.label(tr(locale, "fit.con.rel.margin"));
                let m_resp = crate::egui_shell::ui_kit::input_border_scope(r.ui, r.tokens, |ui| {
                    ui.add_sized(
                        Vec2::new(72.0, r.tokens.metrics.min_hit_target_pt),
                        crate::egui_shell::ui_kit::singleline_text_edit(&mut margin_text).id(Id::unique(("fit_con_rel_margin", idx))).hint_text("0"),
                    )
                });
                let margin_wid = format!("fit.con.rel.{idx}.margin");
                let margin_lbl = format!("{} (#{})", tr(locale, "fit.con.rel.margin"), idx + 1);
                r.record_response(&m_resp, FrameInspectEntryInput::new(&margin_wid, "textbox", &margin_lbl).value(Some(json!(margin_text))));
                if m_resp.changed() {
                    if margin_text.trim().is_empty() {
                        next_margin = Some(0.0);
                    } else if let Some(val) = parse_fit_number(&margin_text, locale_preset)
                        && val >= 0.0
                    {
                        next_margin = Some(val);
                    }
                }

                let rm_wid = format!("fit.con.rel.{idx}.remove");
                if r.modal_button(ModalButtonSpec {
                    widget_id: &rm_wid,
                    label: tr(locale, "fit.con.rel.remove"),
                    command_id: None,
                    selected: false,
                    primary: false,
                    enabled: true,
                    disabled_reason: None,
                    ranked: false,
                })
                .clicked()
                {
                    remove_idx = Some(idx);
                }
            });
        });

        if let Some(slot) = state.relational_margin_drafts.get_mut(idx) {
            *slot = margin_text;
        }
        if next_lhs.is_some() || next_op.is_some() || next_rhs.is_some() || next_margin.is_some() {
            edit_fit_draft(spec, intents, |fit| {
                if let Some(target) = fit.relational_constraints.get_mut(idx) {
                    if let Some(lhs) = next_lhs {
                        target.lhs_param = lhs;
                    }
                    if let Some(op) = next_op {
                        target.op = op;
                    }
                    if let Some(rhs) = next_rhs {
                        target.rhs_param = rhs;
                    }
                    if let Some(m) = next_margin {
                        target.margin = m;
                    }
                }
            });
        }
    }

    if let Some(rm) = remove_idx {
        if rm < state.relational_margin_drafts.len() {
            state.relational_margin_drafts.remove(rm);
        }
        edit_fit_draft(spec, intents, |fit| {
            if rm < fit.relational_constraints.len() {
                fit.relational_constraints.remove(rm);
            }
        });
    }

    form.ui.add_space(form.tokens.metrics.space_xs);
    let add_en = if param_names.len() >= 2 {
        ControlEnablement::enabled()
    } else {
        ControlEnablement::disabled(tr(locale, "fit.con.rel.disabled_few_params"))
    };
    if form
        .modal_button(ModalButtonSpec {
            widget_id: "fit.con.rel.add",
            label: tr(locale, "fit.con.rel.add"),
            command_id: None,
            selected: false,
            primary: false,
            enabled: add_en.enabled,
            disabled_reason: add_en.disabled_reason.as_deref(),
            ranked: false,
        })
        .clicked()
        && param_names.len() >= 2
    {
        let (lhs, rhs) = pick_default_relational_pair(param_names, &nl.relational_constraints);
        state.relational_margin_drafts.push(String::from("0"));
        edit_fit_draft(spec, intents, |fit| {
            fit.relational_constraints.push(RelationalConstraint {
                lhs_param: lhs,
                op: RelationalConstraintOp::GreaterThan,
                rhs_param: rhs,
                margin: 0.0,
            });
        });
    }
}

fn pick_default_relational_pair(params: &[String], existing: &[RelationalConstraint]) -> (String, String) {
    for (i, lhs) in params.iter().enumerate() {
        for (j, rhs) in params.iter().enumerate() {
            if i != j && !existing.iter().any(|rc| rc.lhs_param == *lhs && rc.rhs_param == *rhs) {
                return (lhs.clone(), rhs.clone());
            }
        }
    }
    (params[0].clone(), params[1].clone())
}

fn render_param_bound_inputs(
    form: &mut FormCtx<'_>,
    tab_ctx: &FitTabCtx<'_>,
    param: &str,
    rule: &ParameterRule,
    state: &mut FitModalEguiState,
    intents: &mut PendingUiIntents,
) {
    let FitTabCtx { spec, locale_preset, .. } = *tab_ctx;
    let mut lo_text = state
        .lower_bound_drafts
        .entry(param.to_owned())
        .or_insert_with(|| rule.lower_bound.map(|v| format_fit_number(v, locale_preset)).unwrap_or_default())
        .clone();
    let mut hi_text = state
        .upper_bound_drafts
        .entry(param.to_owned())
        .or_insert_with(|| rule.upper_bound.map(|v| format_fit_number(v, locale_preset)).unwrap_or_default())
        .clone();

    form.horizontal_wrapped(|row| {
        let lower_label = crate::i18n::tr(row.tokens.locale, "fit.constraint.lower_bound");
        row.ui.label(lower_label);
        let lo_resp = crate::egui_shell::ui_kit::input_border_scope(row.ui, row.tokens, |ui| {
            ui.add_sized(
                Vec2::new(96.0, row.tokens.metrics.min_hit_target_pt),
                crate::egui_shell::ui_kit::singleline_text_edit(&mut lo_text).id(Id::unique(("fit_con_lower", param))).hint_text("None"),
            )
        });
        row.record_response(
            &lo_resp,
            crate::egui_shell::FrameInspectEntryInput::new(&format!("fit.con.lower.{param}"), "textbox", &format!("{lower_label} ({param})"))
                .value(Some(serde_json::json!(lo_text))),
        );
        if lo_resp.changed() {
            if lo_text.trim().is_empty() {
                update_param_rule(spec, param, |r| r.lower_bound = None, intents);
            } else if let Some(val) = parse_fit_number(&lo_text, locale_preset) {
                update_param_rule(spec, param, |r| r.lower_bound = Some(val), intents);
            }
        }

        let upper_label = crate::i18n::tr(row.tokens.locale, "fit.constraint.upper_bound");
        row.ui.label(upper_label);
        let hi_resp = crate::egui_shell::ui_kit::input_border_scope(row.ui, row.tokens, |ui| {
            ui.add_sized(
                Vec2::new(96.0, row.tokens.metrics.min_hit_target_pt),
                crate::egui_shell::ui_kit::singleline_text_edit(&mut hi_text).id(Id::unique(("fit_con_upper", param))).hint_text("None"),
            )
        });
        row.record_response(
            &hi_resp,
            crate::egui_shell::FrameInspectEntryInput::new(&format!("fit.con.upper.{param}"), "textbox", &format!("{upper_label} ({param})"))
                .value(Some(serde_json::json!(hi_text))),
        );
        if hi_resp.changed() {
            if hi_text.trim().is_empty() {
                update_param_rule(spec, param, |r| r.upper_bound = None, intents);
            } else if let Some(val) = parse_fit_number(&hi_text, locale_preset) {
                update_param_rule(spec, param, |r| r.upper_bound = Some(val), intents);
            }
        }
    });

    state.lower_bound_drafts.insert(param.to_owned(), lo_text);
    state.upper_bound_drafts.insert(param.to_owned(), hi_text);
}

pub(super) fn render_fit_initial_tab(
    ui: &mut Ui,
    tab_ctx: &FitTabCtx<'_>,
    state: &mut FitModalEguiState,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let FitTabCtx { result_sheet_id, doc, spec, nl, param_names, locale_preset, mutation_seq } = *tab_ctx;
    let mut form = FormCtx::modal(ui, tokens, meta);
    form.section_title_with_tooltip(
        "Initial Parameter Guesses",
        "Starting values for the nonlinear optimizer; override automatic guesses if a complex model converges to a local minimum.",
    );
    let fresh = state.initial_guess_cache.as_ref().is_some_and(|c| {
        c.mutation_seq == mutation_seq
            && c.result_sheet_id == *result_sheet_id
            && c.source_sheet_id == spec.source_sheet_id
            && c.selected_data_sets == spec.selected_data_sets
            && c.nl == *nl
    });
    if !fresh {
        let data_points = extract_fit_data_points(doc, spec, nl);
        let heuristic_vals = resolve_model_from_spec(nl).ok().map(|m| m.initial_guess(&data_points)).unwrap_or_default();
        state.initial_guess_cache = Some(InitialGuessCache {
            mutation_seq,
            result_sheet_id: result_sheet_id.clone(),
            source_sheet_id: spec.source_sheet_id.clone(),
            selected_data_sets: spec.selected_data_sets.clone(),
            nl: nl.clone(),
            has_data: !data_points.is_empty(),
            heuristic_vals,
        });
    }
    let (has_data, heuristic_vals) = state.initial_guess_cache.as_ref().map(|c| (c.has_data, c.heuristic_vals.clone())).unwrap_or_default();
    let en = ControlEnablement::enabled();

    for (idx, p) in param_names.iter().enumerate() {
        let rule = nl.parameter_rules.iter().find(|r| r.name == *p);
        let override_val = rule.and_then(|r| r.initial_override);
        let auto_guess = heuristic_vals.get(idx).copied().unwrap_or(1.0);
        let is_auto = override_val.is_none();
        let auto_str = format_fit_number(auto_guess, locale_preset);
        let auto_btn_lbl = if has_data { format!("Auto ({auto_str})") } else { format!("Model default ({auto_str})") };
        let mut init_text = state
            .initial_override_drafts
            .entry(p.clone())
            .or_insert_with(|| override_val.map(|v| format_fit_number(v, locale_preset)).unwrap_or_default())
            .clone();

        form.horizontal_wrapped(|row| {
            row.ui.label(egui::RichText::new(p).strong());
            if row.modal_seg_btn(&format!("fit.init.auto.{p}"), &auto_btn_lbl, is_auto, &en) {
                init_text.clear();
                update_param_rule(spec, p, |r| r.initial_override = None, intents);
            }

            let input_resp = crate::egui_shell::ui_kit::input_border_scope(row.ui, row.tokens, |ui| {
                ui.add_sized(
                    Vec2::new(108.0, row.tokens.metrics.min_hit_target_pt),
                    crate::egui_shell::ui_kit::singleline_text_edit(&mut init_text)
                        .id(Id::unique(("fit_init_input", p.as_str())))
                        .hint_text(&auto_str),
                )
            });
            row.record_response(
                &input_resp,
                crate::egui_shell::FrameInspectEntryInput::new(&format!("fit.init.input.{p}"), "textbox", &format!("{p} Initial Value"))
                    .value(Some(serde_json::json!(init_text))),
            );
            if input_resp.changed() {
                if init_text.trim().is_empty() {
                    update_param_rule(spec, p, |r| r.initial_override = None, intents);
                } else if let Some(val) = parse_fit_number(&init_text, locale_preset) {
                    update_param_rule(spec, p, |r| r.initial_override = Some(val), intents);
                }
            }

            let cur = override_val.unwrap_or(auto_guess);
            let cur_text = format_fit_number(cur, locale_preset);
            let step = row.stepper_row(StepperRowSpec::new(&format!("fit.init.val.{p}"), "Step", &cur_text));
            if step != 0 {
                let next_v = cur + f64::from(step) * 0.5;
                init_text = format_fit_number(next_v, locale_preset);
                update_param_rule(spec, p, |r| r.initial_override = Some(next_v), intents);
            }
        });
        state.initial_override_drafts.insert(p.clone(), init_text);
    }
}

fn format_hook_source_short(doc: &ProjectDocument, src: &HookSource) -> String {
    match src {
        HookSource::InfoConstant { info_sheet_id, constant_name } => {
            let sheet_name = info_sheet_id.as_ref().and_then(|id| doc.info_sheet(id).map(|s| s.title.as_str())).unwrap_or("Info Sheet");
            format!("{sheet_name}: {constant_name}")
        }
        HookSource::ResultScalar { result_sheet_id, parameter_key, .. } => {
            let sheet_name = doc.result_sheet(result_sheet_id).map_or("Result", |s| s.title());
            format!("{sheet_name}: {parameter_key}")
        }
        HookSource::ColumnTitleValue { data_sheet_id, data_set_index } => {
            let ds = doc.data_sheet(data_sheet_id);
            let sheet_name = ds.map_or("Data Table", |s| s.title.as_str());
            let col_name = ds
                .and_then(|s| s.archetype.column_title(*data_set_index))
                .filter(|t| !t.trim().is_empty())
                .map_or_else(|| format!("Column {}", data_set_index + 1), str::to_owned);
            format!("{sheet_name}: {col_name}")
        }
        HookSource::FileConstant(kind) => format!("File({})", kind.token_key()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use curvebook_doc::{AnalysisKind, AnalysisSpec, ConstantValue, InfoConstant, InfoSheet, NonlinearFitSpec, ProjectDocument, SheetId};

    #[test]
    fn inline_hook_options_cache_populates_and_invalidates_on_mutation_seq() {
        let mut doc = ProjectDocument::new("Hook Cache").unwrap();
        let mut info = InfoSheet::new_preseeded("info-1", "Info 1").unwrap();
        info.constants.push(InfoConstant::new("Baseline", ConstantValue::Number(4.5), None).unwrap());
        doc.info_sheets.push(info);

        let res_id = SheetId::try_new("res-fit").unwrap();
        let nl = NonlinearFitSpec::new("straight_line");
        let spec =
            AnalysisSpec::new(res_id.clone(), SheetId::try_new("xy-1").unwrap(), AnalysisKind::NonlinearRegression(Box::new(nl.clone()))).unwrap();
        let preset = crate::i18n::LocalePreset::for_locale("en");
        let params = vec![String::from("Slope")];
        let mut state = FitModalEguiState { inline_hook_param: Some(String::from("Slope")), ..Default::default() };

        let ctx = Context::default();
        let tokens = Tokens::default();
        let raw =
            || egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0))), ..Default::default() };
        let tab_ctx =
            FitTabCtx { result_sheet_id: &res_id, doc: &doc, spec: &spec, nl: &nl, param_names: &params, locale_preset: &preset, mutation_seq: 7 };
        let mut out = ctx.run_ui(raw(), |ui| {
            let ui_ctx = ui.ctx().clone();
            render_fit_constrain_tab(&ui_ctx, ui, &tab_ctx, &mut state, &tokens, &mut FrameInspectMeta::default(), &mut PendingUiIntents::default());
        });
        out.textures_delta.clear();

        let cached = state.inline_hook_options_cache.as_ref().expect("inline hook cache populated");
        assert_eq!(cached.mutation_seq, 7);
        assert_eq!(cached.result_sheet_id, res_id);
        assert_eq!(cached.param_name, "Slope");
        assert!(!cached.options.is_empty());

        // Advancing mutation_seq rebuilds the cache entry.
        let tab_ctx2 = FitTabCtx { mutation_seq: 8, ..tab_ctx };
        let mut out2 = ctx.run_ui(raw(), |ui| {
            let ui_ctx = ui.ctx().clone();
            render_fit_constrain_tab(&ui_ctx, ui, &tab_ctx2, &mut state, &tokens, &mut FrameInspectMeta::default(), &mut PendingUiIntents::default());
        });
        out2.textures_delta.clear();
        assert_eq!(state.inline_hook_options_cache.as_ref().map(|c| c.mutation_seq), Some(8));
    }

    #[test]
    fn hook_source_short_uses_human_sheet_and_column_titles() {
        let mut doc = ProjectDocument::new("Hook Titles").unwrap();
        let info = InfoSheet::new_preseeded("info-1", "Experiment Setup").unwrap();
        doc.info_sheets.push(info);
        let label = format_hook_source_short(
            &doc,
            &HookSource::InfoConstant { info_sheet_id: Some(SheetId::new("info-1")), constant_name: String::from("Baseline") },
        );
        assert_eq!(label, "Experiment Setup: Baseline");
        assert!(!label.contains("info-1"), "must not leak internal SheetId `info-1`");
    }

    #[test]
    fn relational_constraints_render_validate_and_parse_both_locales() {
        let doc = ProjectDocument::new("Rel Con Test").unwrap();
        let res_id = SheetId::try_new("res-fit").unwrap();
        let mut nl = NonlinearFitSpec::new("two_phase_decay");
        nl.relational_constraints.push(RelationalConstraint {
            lhs_param: String::from("KFast"),
            op: RelationalConstraintOp::GreaterThan,
            rhs_param: String::from("KSlow"),
            margin: 0.25,
        });
        let spec =
            AnalysisSpec::new(res_id.clone(), SheetId::try_new("xy-1").unwrap(), AnalysisKind::NonlinearRegression(Box::new(nl.clone()))).unwrap();
        let params = vec![String::from("Y0"), String::from("Plateau"), String::from("KFast"), String::from("KSlow")];

        // Verify both dot_comma (en) and comma_semicolon (de) locales format and validate margins cleanly.
        for (locale_code, expected_draft, valid_input, invalid_input) in [("en", "0.25", "1.5", "-0.5"), ("de", "0,25", "1,5", "-0,5")] {
            let preset = crate::i18n::LocalePreset::for_locale(locale_code);
            let mut state = FitModalEguiState { relational_margin_drafts: vec![String::from(expected_draft)], ..Default::default() };
            let ctx = Context::default();
            let tokens = Tokens::default();
            let raw =
                || egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(820.0, 640.0))), ..Default::default() };
            let tab_ctx = FitTabCtx {
                result_sheet_id: &res_id,
                doc: &doc,
                spec: &spec,
                nl: &nl,
                param_names: &params,
                locale_preset: &preset,
                mutation_seq: 1,
            };
            let mut meta = FrameInspectMeta::default();
            let mut out = ctx.run_ui(raw(), |ui| {
                let ui_ctx = ui.ctx().clone();
                render_fit_constrain_tab(&ui_ctx, ui, &tab_ctx, &mut state, &tokens, &mut meta, &mut PendingUiIntents::default());
            });
            out.textures_delta.clear();
            for wid in
                ["fit.con.rel.0.lhs", "fit.con.rel.0.op", "fit.con.rel.0.rhs", "fit.con.rel.0.margin", "fit.con.rel.0.remove", "fit.con.rel.add"]
            {
                assert!(meta.find_by_widget_id(wid).is_some(), "missing relational constraint widget `{wid}` in locale `{locale_code}`");
            }
            state.relational_margin_drafts[0] = String::from(valid_input);
            let (_, blocking_ok) = super::super::helpers::compute_fit_alerts(&nl, &params, &state, &preset);
            assert!(blocking_ok.is_none(), "valid localized margin `{valid_input}` must not block in `{locale_code}`");

            state.relational_margin_drafts[0] = String::from(invalid_input);
            let (_, blocking_neg) = super::super::helpers::compute_fit_alerts(&nl, &params, &state, &preset);
            assert!(blocking_neg.is_some(), "negative margin `{invalid_input}` must block in `{locale_code}`");
        }

        // Self-comparison must produce a blocking alert.
        let mut self_nl = nl.clone();
        self_nl.relational_constraints[0].rhs_param = String::from("KFast");
        let preset_en = crate::i18n::LocalePreset::for_locale("en");
        let (_, blocking_self) = super::super::helpers::compute_fit_alerts(&self_nl, &params, &FitModalEguiState::default(), &preset_en);
        assert!(blocking_self.is_some(), "comparing a parameter against itself must produce a blocking alert");
    }
}
