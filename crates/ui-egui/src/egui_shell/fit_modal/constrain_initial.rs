//! `[Constrain]` and `[Initial Values]` tabs for the `Nonlinear Curve Fitting` modal.

use curvebook_doc::{HookSource, ParameterRule, ParameterScope, ProjectDocument};
use curvebook_fit::resolve_model_from_spec;
use egui::{Context, Id, Stroke, Ui, Vec2};

use crate::dialogs_canvas::ConstantHookPickerState;
use crate::inspect::ZLayer;
use crate::modal_predicates::ControlEnablement;

use super::super::form_ctx::{FormCtx, SegmentItem, StepperRowSpec};
use super::super::ui_kit::{ButtonSpec, ButtonWidth, LinkButtonSpec, TooltipMode, TooltipSpec, link_button, toggle_button};
use super::super::{FrameInspectMeta, PendingUiIntents, Tokens};
use super::InitialGuessCache;
use super::helpers::{extract_fit_data_points, format_fit_number, parse_fit_number, update_param_rule};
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

    for p in param_names {
        let existing_idx = nl.parameter_rules.iter().position(|r| r.name == *p);
        let rule = existing_idx.map_or_else(
            || ParameterRule { name: p.clone(), scope: ParameterScope::Local, initial_override: None, lower_bound: None, upper_bound: None },
            |i| nl.parameter_rules[i].clone(),
        );
        form.ui.group(|ui| {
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
            if let Some(slug) = grp.segmented_row([
                SegmentItem::new(format!("fit.con.rule.{p}.local"), "No constraint", "local", matches!(rule.scope, ParameterScope::Local)),
                SegmentItem::new(format!("fit.con.rule.{p}.shared"), "Shared global", "shared", matches!(rule.scope, ParameterScope::SharedGlobal)),
                SegmentItem::new(format!("fit.con.rule.{p}.fixed"), "Constant", "fixed", matches!(rule.scope, ParameterScope::Constant(_))),
                SegmentItem::new(
                    format!("fit.con.rule.{p}.col_title"),
                    "Col Title",
                    "col_title",
                    matches!(rule.scope, ParameterScope::ColumnTitleConstant),
                ),
            ]) {
                let new_scope = match slug {
                    "shared" => ParameterScope::SharedGlobal,
                    "fixed" => {
                        let cur = match rule.scope {
                            ParameterScope::Constant(v) => v,
                            _ => 1.0,
                        };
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
}
