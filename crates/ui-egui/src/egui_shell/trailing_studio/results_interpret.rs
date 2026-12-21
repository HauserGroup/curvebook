//! Results Interpret & Diagnostics studio surface (`Assumptions`, `Methods`).

use curvebook_doc::{ChecklistStatus, ProjectDocument, ResultSheet, ResultStatus};
use curvebook_engine::methods_report::{ReportFormat, ReportScope, generate_methods_report_with_scope};
use egui::{Color32, Stroke};
use serde_json::json;

use crate::UiApp;
use crate::dialogs_canvas::{AssumptionDiagnosticBanner, sanitize_diagnostics_only_text_for_shortcut};
use crate::egui_shell::form_ctx::FormCtx;
use crate::egui_shell::icons::{ICON_TEXT_PT, IconId, IconWeight, paint_icon_at};
use crate::egui_shell::{FrameInspectMeta, PendingUiIntents, Tokens, UiIntent, widgets};
use crate::i18n::{tr, tr_or_fallback};

use super::helpers::{
    StudioButtonSpec, StudioChipSpec, StudioSegmentItem, effective_disabled_reason, studio_chip, studio_disclosure_button_with_tooltip,
    studio_full_button_with_shortcut, studio_segmented_bar, studio_sized_button,
};
use super::{ResultsStudioTab, TrailingStudioContext, TrailingStudioEguiState};

struct ChecklistIconSpec {
    icon: IconId,
    name: &'static str,
    tooltip: &'static str,
    color: Color32,
}

fn checklist_badge(status: ChecklistStatus, tokens: &Tokens) -> ChecklistIconSpec {
    match status {
        ChecklistStatus::Warn => {
            ChecklistIconSpec { icon: IconId::WarningTriangle, name: "Warning", tooltip: "Assumption check warning", color: tokens.warning }
        }
        ChecklistStatus::Violated => {
            ChecklistIconSpec { icon: IconId::XCircle, name: "Violated", tooltip: "Assumption check violated", color: tokens.link_red }
        }
        // Reopened legacy `Pass` items render cleanly as informational (`SP7.3`, decision 17).
        ChecklistStatus::Pass | ChecklistStatus::Info => {
            ChecklistIconSpec { icon: IconId::InfoCircle, name: "Info", tooltip: "Informational diagnostic note", color: tokens.text_muted }
        }
    }
}

fn canonical_format_slug(raw: &str) -> &'static str {
    ReportFormat::from_name(raw).unwrap_or(ReportFormat::Markdown).as_str()
}

fn canonical_scope_slug(raw: &str) -> &'static str {
    ReportScope::from_name(raw).unwrap_or(ReportScope::Methods).as_str()
}

fn sync_methods_field(
    app_val: &str,
    default_val: &str,
    current: &mut String,
    synced: &mut Option<String>,
    canonicalize: fn(&str) -> &'static str,
    last_copied: &mut bool,
) {
    match synced.as_deref() {
        None => {
            if canonicalize(current) == default_val && app_val != default_val {
                *current = String::from(app_val);
            }
            *synced = Some(String::from(app_val));
        }
        Some(prev) if prev != app_val => {
            *current = String::from(app_val);
            *synced = Some(String::from(app_val));
            *last_copied = false;
        }
        Some(_) => {}
    }
}

fn sync_methods_options_from_app(app: &UiApp, state: &mut TrailingStudioEguiState) {
    let app_fmt = canonical_format_slug(app.canvas_dialogs.result_view.effective_report_format());
    let app_scope = canonical_scope_slug(app.canvas_dialogs.result_view.effective_report_scope());
    sync_methods_field(
        app_fmt,
        "markdown",
        &mut state.results.methods_format,
        &mut state.results.methods_synced_app_format,
        canonical_format_slug,
        &mut state.results.last_copied_methods,
    );
    sync_methods_field(
        app_scope,
        "methods",
        &mut state.results.methods_scope,
        &mut state.results.methods_synced_app_scope,
        canonical_scope_slug,
        &mut state.results.last_copied_methods,
    );
}

fn resolve_methods_paragraph<'a>(doc: &ProjectDocument, app: &UiApp, rs: &ResultSheet, state: &'a mut TrailingStudioEguiState) -> &'a str {
    let fmt_str = canonical_format_slug(&state.results.methods_format);
    let scope_str = canonical_scope_slug(&state.results.methods_scope);
    let cache_hit = state
        .results
        .methods_cache_key
        .as_ref()
        .is_some_and(|(sid, seq, fmt, scope)| sid == &rs.id && *seq == app.mutation_seq() && fmt == fmt_str && scope == scope_str);
    if !cache_hit || state.results.methods_cached_text.is_empty() {
        let report_fmt = ReportFormat::from_name(fmt_str).unwrap_or(ReportFormat::Markdown);
        let report_scope = ReportScope::from_name(scope_str).unwrap_or(ReportScope::Methods);
        let generated = generate_methods_report_with_scope(doc, &rs.id, report_fmt, report_scope)
            .unwrap_or_else(|_| format!("Unable to generate methods report for `{}`.", rs.title()));
        state.results.methods_cache_key = Some((rs.id.clone(), app.mutation_seq(), String::from(fmt_str), String::from(scope_str)));
        state.results.methods_cached_text = generated;
    }
    state.results.methods_cached_text.as_str()
}

pub(super) fn render_results_interpret_studio(
    ui: &mut egui::Ui,
    app: &UiApp,
    rs: &ResultSheet,
    state: &mut TrailingStudioEguiState,
    ctx_in: TrailingStudioContext<'_>,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let tokens = ctx_in.tokens;
    let locale = &tokens.locale;

    // Clear stale copy confirmation whenever switching to a different ResultSheet (`AUD-09-46`).
    if state.results.methods_cache_key.as_ref().is_some_and(|(sid, _, _, _)| sid != &rs.id) {
        state.results.last_copied_methods = false;
    }
    sync_methods_options_from_app(app, state);

    let small = tokens.metrics.font_ui_small_pt;
    let body = tokens.metrics.font_ui_body_pt;
    let body_lh = tokens.metrics.line_height_ui_body_pt;
    let (status_lbl, status_clr) = match &rs.status {
        ResultStatus::UpToDate if rs.frozen => (tr(locale, "nav.frozen_badge"), tokens.text_muted),
        ResultStatus::UpToDate => (tr(locale, "results.status.up_to_date"), tokens.link_green),
        ResultStatus::Dirty => (tr(locale, "results.status.recalculating"), tokens.stale),
        ResultStatus::Imported => (tr(locale, "results.status.imported"), tokens.text_muted),
        ResultStatus::ImportedStale => (tr(locale, "results.status.imported_stale"), tokens.stale),
        ResultStatus::FrozenStale => ("Frozen (upstream changed)", tokens.stale),
        ResultStatus::Failed { message, .. } => {
            let failed_lbl = tr(locale, "results.status.failed");
            let fail_text = format!("{failed_lbl}: {message}");
            ui.add(
                egui::Label::new(egui::RichText::new(&fail_text).size(body).line_height(Some(body_lh)).color(tokens.link_red))
                    .wrap()
                    .selectable(true),
            );
            let copy_lbl = tr(locale, "results.methods_copy");
            let copy_resp = ui.add_enabled(
                ctx_in.enabled,
                crate::egui_shell::ui_kit::egui_button(
                    ui,
                    egui::RichText::new(copy_lbl).size(body),
                    crate::egui_shell::ui_kit::ButtonRole::Ghost,
                    false,
                ),
            );
            if !ctx_in.enabled {
                let _ = crate::egui_shell::ui_kit::show_tooltip(
                    &copy_resp,
                    tokens,
                    crate::egui_shell::ui_kit::TooltipSpec::new(copy_lbl).with_disabled_reason(tr(locale, "studio.disabled.modal_dialog_active")),
                );
            }
            if copy_resp.clicked() {
                ui.ctx().copy_text(fail_text);
            }
            (failed_lbl, tokens.link_red)
        }
    };
    let violated_n = rs.checklist.iter().filter(|c| c.status == ChecklistStatus::Violated).count();
    let warn_n = rs.checklist.iter().filter(|c| c.status == ChecklistStatus::Warn).count();
    let info_n = rs.checklist.iter().filter(|c| matches!(c.status, ChecklistStatus::Info | ChecklistStatus::Pass)).count();

    let cur_tab_idx = match state.results_tab {
        ResultsStudioTab::Assumptions => 0,
        ResultsStudioTab::Methods => 1,
    };
    let tab_items = [
        StudioSegmentItem {
            widget_id: "inspector.results.tab.assumptions",
            label: tr(locale, "results.assumptions"),
            tooltip: tr(locale, "tooltip.studio.results.tab_assumptions"),
            selected: cur_tab_idx == 0,
            enabled: ctx_in.enabled,
        },
        StudioSegmentItem {
            widget_id: "inspector.results.tab.methods",
            label: tr(locale, "results.methods"),
            tooltip: tr(locale, "tooltip.studio.results.tab_methods"),
            selected: cur_tab_idx == 1,
            enabled: ctx_in.enabled,
        },
    ];
    if let Some(hit) = studio_segmented_bar(ui, tokens, meta, &tab_items) {
        state.results_tab = if hit == 0 { ResultsStudioTab::Assumptions } else { ResultsStudioTab::Methods };
    }

    ui.add_space(6.0);
    match state.results_tab {
        ResultsStudioTab::Assumptions => {
            // Compact single-row status + filter bar
            ui.horizontal(|row| {
                row.spacing_mut().item_spacing.x = 5.0;
                let (dot_rect, _) = row.allocate_exact_size(egui::Vec2::splat(8.0), egui::Sense::hover());
                row.painter().circle_filled(dot_rect.center(), 3.0, status_clr);
                row.label(egui::RichText::new(status_lbl).size(small).strong().color(status_clr));
                row.with_layout(egui::Layout::right_to_left(egui::Align::Center), |r| {
                    r.spacing_mut().item_spacing.x = 4.0;
                    if studio_chip(
                        r,
                        tokens,
                        meta,
                        &StudioChipSpec::new(
                            "inspector.results.filter_flagged",
                            tr(locale, "results.filter_flagged"),
                            tr(locale, "studio.tip.assumptions_flagged"),
                            84.0,
                            ctx_in.enabled,
                        )
                        .with_selected(state.results.severity_flagged_only)
                        .with_pick_one(true),
                    ) {
                        state.results.severity_flagged_only = true;
                    }
                    if studio_chip(
                        r,
                        tokens,
                        meta,
                        &StudioChipSpec::new(
                            "inspector.results.filter_all",
                            tr(locale, "results.filter_all"),
                            tr(locale, "studio.tip.assumptions_all"),
                            64.0,
                            ctx_in.enabled,
                        )
                        .with_selected(!state.results.severity_flagged_only)
                        .with_pick_one(true),
                    ) {
                        state.results.severity_flagged_only = false;
                    }
                });
            });

            ui.add_space(4.0);
            // Compact summary + Inspect Details link strip (keeps diagnostics trigger visible without scrolling)
            ui.horizontal(|row| {
                row.label(
                    egui::RichText::new(format!(
                        "{info_n} {} · {warn_n} {} · {violated_n} {}",
                        tr(locale, "results.checklist.info_short"),
                        tr(locale, "results.checklist.warn_short"),
                        tr(locale, "results.checklist.viol_short")
                    ))
                    .size(small)
                    .color(tokens.text_muted),
                );
                if let Some(banner) = AssumptionDiagnosticBanner::from_result_localized(rs, locale) {
                    row.with_layout(egui::Layout::right_to_left(egui::Align::Center), |r| {
                        let insp_lbl = tr_or_fallback(locale, "w5.banner.inspect", "Inspect Details");
                        let link_text = format!("{insp_lbl} ↗");
                        let font = egui::FontId::proportional(small);
                        let galley = r.ctx().fonts_mut(|f| f.layout_no_wrap(link_text.clone(), font, tokens.text_primary));
                        let btn_h = tokens.metrics.min_hit_target_pt;
                        let btn_size = egui::Vec2::new((galley.size().x + tokens.metrics.space_md).max(btn_h), btn_h);
                        let (btn_rect, mut resp) =
                            r.allocate_exact_size(btn_size, if ctx_in.enabled { egui::Sense::click() } else { egui::Sense::hover() });
                        if r.is_rect_visible(btn_rect) {
                            let bg = if !ctx_in.enabled {
                                Color32::TRANSPARENT
                            } else if resp.is_pointer_button_down_on() {
                                tokens.pressed_bg
                            } else if resp.hovered() {
                                tokens.hover_bg
                            } else {
                                Color32::TRANSPARENT
                            };
                            let stroke = if resp.has_focus() { Stroke::new(tokens.metrics.stroke_focus_pt, tokens.focus_ring) } else { Stroke::NONE };
                            if bg != Color32::TRANSPARENT || stroke != Stroke::NONE {
                                crate::egui_shell::ui_kit::paint_rect_snapped(
                                    r.painter(),
                                    btn_rect,
                                    egui::CornerRadius::same(tokens.metrics.radius_sm),
                                    bg,
                                    stroke,
                                    egui::StrokeKind::Inside,
                                );
                            }
                            let fg = if !ctx_in.enabled {
                                tokens.text_disabled
                            } else if resp.hovered() {
                                tokens.text_strong
                            } else {
                                tokens.text_primary
                            };
                            r.painter().text(btn_rect.center(), egui::Align2::CENTER_CENTER, &link_text, egui::FontId::proportional(small), fg);
                        }
                        let acc_lbl = insp_lbl.to_owned();
                        let en = ctx_in.enabled;
                        resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::Button, en, acc_lbl.clone()));
                        let insp_disabled_reason = effective_disabled_reason(ctx_in.enabled, None, locale);
                        let mut insp_tip = crate::egui_shell::ui_kit::TooltipSpec::new(insp_lbl).with_summary(tr(locale, "results.diagnostics_only"));
                        if let Some(reason) = insp_disabled_reason {
                            insp_tip = insp_tip.with_disabled_reason(reason);
                        }
                        resp = crate::egui_shell::ui_kit::show_tooltip(&resp, tokens, insp_tip);
                        FormCtx::workspace(r, tokens, meta).record_visible(
                            &resp,
                            crate::egui_shell::FrameInspectEntryInput::new("inspector.results.inspect_diagnostics", "button", insp_lbl)
                                .command_id(Some("ui.result.inspectDiagnostics"))
                                .enabled(ctx_in.enabled)
                                .disabled_reason(insp_disabled_reason),
                        );
                        if ctx_in.enabled && resp.clicked() {
                            let mut params = json!({ "result_sheet_id": rs.id.as_str() });
                            if let Some(tab_id) = banner.detail_tab_ids.first() {
                                params["tab_id"] = json!(tab_id);
                            }
                            intents.push_ui("ui.result.inspectDiagnostics", params);
                        }
                    });
                }
            });
            ui.add_space(6.0);
            render_why_default_section(ui, rs, state, ctx_in, meta);

            let mut shown = 0usize;
            for (idx, item) in rs.checklist.iter().enumerate() {
                if state.results.severity_flagged_only && !matches!(item.status, ChecklistStatus::Warn | ChecklistStatus::Violated) {
                    continue;
                }
                shown += 1;
                let badge = checklist_badge(item.status, tokens);
                let safe_text = crate::egui_shell::center_stage::quiet_result_note_text(
                    &sanitize_diagnostics_only_text_for_shortcut(item, app.shortcuts.active_combo("ui.editParams.open").unwrap_or_default()),
                    &item.assumption,
                );
                let is_flagged = matches!(item.status, ChecklistStatus::Warn | ChecklistStatus::Violated);
                let card_inner_w = (ui.available_width() - 22.0).max(80.0);
                egui::Frame::NONE
                    .fill(tokens.input_bg)
                    .stroke(Stroke::new(1.0, tokens.divider))
                    .corner_radius(egui::CornerRadius::same(tokens.metrics.radius_md))
                    .inner_margin(egui::Margin::symmetric(10, 9))
                    .show(ui, |ui| {
                        ui.set_width(card_inner_w);
                        ui.set_max_width(card_inner_w);
                        ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Wrap);

                        // Card header: status icon + title on left, quiet copy icon button on right
                        ui.with_layout(egui::Layout::left_to_right(egui::Align::Min), |hdr| {
                            hdr.spacing_mut().item_spacing.x = 6.0;
                            let (icon_rect, icon_resp) = hdr.allocate_exact_size(egui::Vec2::new(ICON_TEXT_PT, body_lh), egui::Sense::hover());
                            paint_icon_at(hdr.painter(), icon_rect.center(), ICON_TEXT_PT, badge.icon, IconWeight::Regular, badge.color);
                            let acc_name = badge.name.to_owned();
                            icon_resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::Label, true, acc_name.clone()));
                            let _ = crate::egui_shell::ui_kit::show_tooltip(
                                &icon_resp,
                                tokens,
                                crate::egui_shell::ui_kit::TooltipSpec::new(badge.name).with_summary(badge.tooltip),
                            );
                            let copy_dim = tokens.metrics.min_hit_target_pt;
                            let copy_reserve = if is_flagged { copy_dim + tokens.metrics.space_xs } else { 0.0 };
                            let title_w = (card_inner_w - ICON_TEXT_PT - 6.0 - copy_reserve).max(40.0);
                            hdr.allocate_ui_with_layout(egui::Vec2::new(title_w, 0.0), egui::Layout::top_down(egui::Align::Min), |t_ui| {
                                t_ui.add(
                                    egui::Label::new(
                                        egui::RichText::new(&item.assumption)
                                            .size(body)
                                            .strong()
                                            .line_height(Some(body_lh))
                                            .color(tokens.text_strong),
                                    )
                                    .wrap()
                                    .selectable(true),
                                );
                            });
                            if is_flagged {
                                hdr.with_layout(egui::Layout::right_to_left(egui::Align::Min), |r| {
                                    let vis_clip =
                                        if meta.viewport_rect.is_positive() { r.clip_rect().intersect(meta.viewport_rect) } else { r.clip_rect() };
                                    let btn_top = r.cursor().top();
                                    let in_viewport = btn_top >= vis_clip.top() && btn_top + copy_dim <= vis_clip.bottom();
                                    if !in_viewport {
                                        r.allocate_space(egui::Vec2::splat(copy_dim));
                                        return;
                                    }
                                    let copy_wid = format!("inspector.results.assumption_copy.{idx}");
                                    let (c_rect, mut c_resp) = r.allocate_exact_size(
                                        egui::Vec2::splat(copy_dim),
                                        if ctx_in.enabled { egui::Sense::click() } else { egui::Sense::hover() },
                                    );
                                    if r.is_rect_visible(c_rect) {
                                        let bg = if !ctx_in.enabled {
                                            Color32::TRANSPARENT
                                        } else if c_resp.is_pointer_button_down_on() {
                                            tokens.pressed_bg
                                        } else if c_resp.hovered() {
                                            tokens.hover_bg
                                        } else {
                                            Color32::TRANSPARENT
                                        };
                                        let stroke = if c_resp.has_focus() {
                                            Stroke::new(tokens.metrics.stroke_focus_pt, tokens.focus_ring)
                                        } else {
                                            Stroke::NONE
                                        };
                                        if bg != Color32::TRANSPARENT || stroke != Stroke::NONE {
                                            crate::egui_shell::ui_kit::paint_rect_snapped(
                                                r.painter(),
                                                c_rect,
                                                egui::CornerRadius::same(tokens.metrics.radius_sm),
                                                bg,
                                                stroke,
                                                egui::StrokeKind::Inside,
                                            );
                                        }
                                        let fg = if !ctx_in.enabled {
                                            tokens.text_disabled
                                        } else if c_resp.hovered() {
                                            tokens.text_primary
                                        } else {
                                            tokens.text_muted
                                        };
                                        paint_icon_at(r.painter(), c_rect.center(), ICON_TEXT_PT, IconId::Copy, IconWeight::Regular, fg);
                                    }
                                    let copy_lbl = tr(locale, "results.methods_copy");
                                    let acc_lbl = format!("{copy_lbl}: {}", item.assumption);
                                    let en = ctx_in.enabled;
                                    c_resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::Button, en, acc_lbl.clone()));
                                    let copy_disabled_reason = effective_disabled_reason(ctx_in.enabled, None, locale);
                                    let mut copy_tip = crate::egui_shell::ui_kit::TooltipSpec::new(copy_lbl);
                                    if let Some(reason) = copy_disabled_reason {
                                        copy_tip = copy_tip.with_disabled_reason(reason);
                                    }
                                    c_resp = crate::egui_shell::ui_kit::show_tooltip(&c_resp, tokens, copy_tip);
                                    FormCtx::workspace(r, tokens, meta).record_visible(
                                        &c_resp,
                                        crate::egui_shell::FrameInspectEntryInput::new(&copy_wid, "button", copy_lbl)
                                            .enabled(ctx_in.enabled)
                                            .disabled_reason(copy_disabled_reason),
                                    );
                                    if ctx_in.enabled && c_resp.clicked() {
                                        let copy_payload = match &item.diagnostic_metric {
                                            Some(metric) if !metric.is_empty() => format!("{}: {metric}\n{safe_text}", item.assumption),
                                            _ => format!("{}\n{safe_text}", item.assumption),
                                        };
                                        r.ctx().copy_text(copy_payload);
                                    }
                                });
                            }
                        });

                        if let Some(metric) = &item.diagnostic_metric {
                            ui.add_space(4.0);
                            egui::Frame::NONE
                                .fill(tokens.surface_recessed)
                                .corner_radius(egui::CornerRadius::same(tokens.metrics.radius_sm))
                                .inner_margin(egui::Margin::symmetric(6, 2))
                                .show(ui, |m_ui| {
                                    m_ui.add(
                                        egui::Label::new(egui::RichText::new(metric).font(egui::FontId::monospace(small)).color(tokens.text_primary))
                                            .wrap()
                                            .selectable(true),
                                    );
                                });
                        }
                        ui.add_space(4.0);
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(&safe_text).size(small).line_height(Some((body_lh - 1.5).max(14.5))).color(tokens.text_muted),
                            )
                            .wrap()
                            .selectable(true),
                        );
                    });
                ui.add_space(6.0);
            }
            if shown == 0 {
                widgets::dim_name(ui, tr(locale, "results.no_checklist"));
            }
        }
        ResultsStudioTab::Methods => {
            ui.horizontal(|row| {
                row.spacing_mut().item_spacing.x = 5.0;
                let (dot_rect, _) = row.allocate_exact_size(egui::Vec2::splat(8.0), egui::Sense::hover());
                row.painter().circle_filled(dot_rect.center(), 3.0, status_clr);
                row.label(egui::RichText::new(status_lbl).size(small).strong().color(status_clr));
            });
            ui.add_space(4.0);
            render_methods_tab(ui, app, rs, state, ctx_in, meta, intents);
        }
    }

    // R27.2: Only show Parameters in Interpret when the toolbar cannot already edit this same result
    // (for example when Interpret is pinned to a different ResultSheet in split view).
    let toolbar_targets_this_result = crate::interaction::resolve_result_sheet_for_shortcut(app, true).as_ref() == Some(&rs.id);
    if !toolbar_targets_this_result {
        ui.add_space(6.0);
        widgets::divider(ui);
        ui.add_space(4.0);
        let edit_params_sc =
            app.shortcuts.active_combo("ui.editParams.open").filter(|s| !s.trim().is_empty()).map(crate::menus::format_shortcut_for_platform);
        let edit_enabled = ctx_in.enabled && !rs.is_imported();
        let edit_disabled_reason = if !ctx_in.enabled {
            Some(tr(locale, "studio.disabled.modal_dialog_active"))
        } else if rs.is_imported() {
            Some("imported result snapshots are read-only")
        } else {
            None
        };
        if studio_full_button_with_shortcut(
            ui,
            tokens,
            meta,
            &StudioButtonSpec::new(
                "inspector.results.edit_params",
                tr(locale, "results.parameters"),
                tr(locale, "studio.tip.edit_upstream_params"),
                edit_enabled,
            )
            .with_command_id(Some("ui.editParams.open"))
            .with_disabled_reason(edit_disabled_reason),
            edit_params_sc.as_deref(),
        ) {
            intents.push_ui("ui.editParams.open", json!({ "result_sheet_id": rs.id.as_str() }));
        }
    }
}

fn render_why_default_section(
    ui: &mut egui::Ui,
    rs: &ResultSheet,
    state: &mut TrailingStudioEguiState,
    ctx_in: TrailingStudioContext<'_>,
    meta: &mut FrameInspectMeta,
) {
    let rationales = curvebook_doc::default_rationales_for_kind(&rs.analysis.kind);
    if rationales.is_empty() {
        return;
    }
    let tokens = ctx_in.tokens;
    let locale = &tokens.locale;
    let small = tokens.metrics.font_ui_small_pt;
    let body = tokens.metrics.font_ui_body_pt;
    let body_lh = tokens.metrics.line_height_ui_body_pt;
    ui.add_space(tokens.metrics.space_xs);
    if studio_disclosure_button_with_tooltip(
        ui,
        tokens,
        meta,
        ("inspector.results.why_default_toggle", tr(locale, "results.why_default.title"), Some(tr(locale, "tooltip.studio.results.why_default"))),
        state.results.why_default_open,
        ctx_in.enabled,
    ) {
        state.results.why_default_open = !state.results.why_default_open;
    }
    if !state.results.why_default_open {
        return;
    }
    ui.add_space(4.0);
    let card_inner_w = (ui.available_width() - 22.0).max(80.0);
    for rat in rationales {
        egui::Frame::NONE
            .fill(tokens.input_bg)
            .stroke(Stroke::new(1.0, tokens.divider))
            .corner_radius(egui::CornerRadius::same(tokens.metrics.radius_md))
            .inner_margin(egui::Margin::symmetric(10, 8))
            .show(ui, |ui| {
                ui.set_width(card_inner_w);
                ui.set_max_width(card_inner_w);
                ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Wrap);
                ui.add(
                    egui::Label::new(egui::RichText::new(rat.title).size(body).strong().line_height(Some(body_lh)).color(tokens.text_strong))
                        .wrap()
                        .selectable(true),
                );
                ui.add_space(3.0);
                ui.add(
                    egui::Label::new(
                        egui::RichText::new(rat.brief_rationale).size(small).line_height(Some((body_lh - 1.5).max(14.5))).color(tokens.text_muted),
                    )
                    .wrap()
                    .selectable(true),
                );
                ui.add_space(3.0);
                ui.add(
                    egui::Label::new(
                        egui::RichText::new(format!("{}: {}", tr(locale, "results.why_default.when_applies"), rat.when_it_applies))
                            .size(small)
                            .line_height(Some((body_lh - 1.5).max(14.5)))
                            .color(tokens.text_muted),
                    )
                    .wrap()
                    .selectable(true),
                );
                ui.add_space(3.0);
                ui.add(
                    egui::Label::new(
                        egui::RichText::new(format!("{}: \"{}\"", tr(locale, "results.why_default.reviewer_sentence"), rat.reviewer_sentence))
                            .size(small)
                            .italics()
                            .line_height(Some((body_lh - 1.5).max(14.5)))
                            .color(tokens.text_primary),
                    )
                    .wrap()
                    .selectable(true),
                );
                ui.add_space(4.0);
                let copy_wid = format!("inspector.results.why_default_copy.{}", rat.id);
                if studio_sized_button(
                    ui,
                    tokens,
                    meta,
                    card_inner_w.min(180.0),
                    &StudioButtonSpec::new(
                        &copy_wid,
                        tr(locale, "results.why_default.copy_sentence"),
                        tr(locale, "tooltip.studio.results.copy_reviewer"),
                        ctx_in.enabled,
                    ),
                ) {
                    ui.ctx().copy_text(String::from(rat.reviewer_sentence));
                }
            });
        ui.add_space(6.0);
    }
}

fn render_methods_tab(
    ui: &mut egui::Ui,
    app: &UiApp,
    rs: &ResultSheet,
    state: &mut TrailingStudioEguiState,
    ctx_in: TrailingStudioContext<'_>,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let tokens = ctx_in.tokens;
    let locale = &tokens.locale;
    let doc = app.document();
    let small = tokens.metrics.font_ui_small_pt;
    let cur_scope = canonical_scope_slug(&state.results.methods_scope);
    let cur_fmt = canonical_format_slug(&state.results.methods_format);

    // Scope toggle (`Methods` manuscript prose vs. `Full Report` ARRIVE/ICMJE audit report).
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        let half_w = ((ui.available_width() - 4.0) / 2.0).max(56.0);
        let scopes = [
            ("methods", "inspector.methods.scope.methods", tr(locale, "results.methods_scope_methods"), tr(locale, "studio.tip.methods_scope_brief")),
            ("full", "inspector.methods.scope.full", tr(locale, "results.methods_scope_full"), tr(locale, "studio.tip.methods_scope_full")),
        ];
        for (slug, wid, lbl, tip) in scopes {
            if studio_chip(
                ui,
                tokens,
                meta,
                &StudioChipSpec::new(wid, lbl, tip, half_w, ctx_in.enabled).with_selected(cur_scope == slug).with_pick_one(true),
            ) && cur_scope != slug
            {
                state.results.methods_scope = String::from(slug);
                state.results.methods_synced_app_scope = Some(String::from(slug));
                state.results.last_copied_methods = false;
                intents.push(UiIntent::SetResultReportOptions { format: String::from(cur_fmt), scope: String::from(slug) });
            }
        }
    });

    ui.add_space(4.0);
    // Format selector (`Txt`, `MD`, `TeX`) synchronized with `result_view.report_format`.
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        for (slug, lbl) in [("plain", "Txt"), ("markdown", "MD"), ("latex", "TeX")] {
            let wid = format!("inspector.methods.fmt.{slug}");
            let sel = cur_fmt == slug;
            if studio_chip(
                ui,
                tokens,
                meta,
                &StudioChipSpec::new(&wid, lbl, tr(locale, "studio.tip.methods_format"), 48.0, ctx_in.enabled).with_selected(sel).with_pick_one(true),
            ) && cur_fmt != slug
            {
                state.results.methods_format = String::from(slug);
                state.results.methods_synced_app_format = Some(String::from(slug));
                state.results.last_copied_methods = false;
                intents.push(UiIntent::SetResultReportOptions { format: String::from(slug), scope: state.results.methods_scope.clone() });
            }
        }
    });

    ui.add_space(4.0);
    let _ = resolve_methods_paragraph(doc, app, rs, state);
    if state.results.last_copied_methods && state.results.last_copied_methods_text != state.results.methods_cached_text {
        state.results.last_copied_methods = false;
    }

    // Side-by-side dot-free `Copy` (primary), `Save`, and `Cite` actions (`R20.7`, `R20.15`, `R14.7`).
    // Fits all three on one row when natural widths fit; wraps `Cite` onto a second row for longer
    // translations (e.g., German/Russian) so none of the labels ellipsize in the 280 pt studio.
    let copy_lbl = tr(locale, "results.methods_copy");
    let save_lbl = tr(locale, "results.methods_save");
    let cite_lbl = tr(locale, "results.methods_cite");
    let font = egui::FontId::proportional(tokens.metrics.font_ui_body_pt);
    let measure = |text: &str| (ui.painter().layout_no_wrap(text.to_owned(), font.clone(), tokens.text_primary).size().x + 20.0).max(48.0);
    let (nat_copy, nat_save, nat_cite) = (measure(copy_lbl), measure(save_lbl), measure(cite_lbl));
    let avail_w = ui.available_width().max(152.0);
    let single_row = nat_copy + nat_save + nat_cite + 8.0 <= avail_w;
    let (copy_w, save_w, cite_w) = if single_row {
        let extra = ((avail_w - 8.0) - (nat_copy + nat_save + nat_cite)) / 3.0;
        (nat_copy + extra, nat_save + extra, nat_cite + extra)
    } else {
        let pair_w = (avail_w - 4.0).max(112.0);
        let pair_sum = (nat_copy + nat_save).max(1.0);
        let (cw, sw) = if pair_sum <= pair_w {
            let extra = (pair_w - pair_sum) / 2.0;
            (nat_copy + extra, nat_save + extra)
        } else {
            let scale = pair_w / pair_sum;
            ((nat_copy * scale).max(48.0), (nat_save * scale).max(48.0))
        };
        (cw, sw, avail_w)
    };
    let cite_spec =
        StudioButtonSpec::new("inspector.cite_curvebook", cite_lbl, tr(locale, "menu.help.cite"), ctx_in.enabled).with_command_id(Some("app.cite"));
    let mut cite_clicked = false;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        if studio_sized_button(
            ui,
            tokens,
            meta,
            copy_w,
            &StudioButtonSpec::new("inspector.copy_methods", copy_lbl, tr(locale, "studio.tip.copy_report"), ctx_in.enabled)
                .with_primary(true)
                .with_command_id(Some("ui.result.copyMethodsReport")),
        ) {
            state.results.last_copied_methods = true;
            state.results.last_copied_methods_text = state.results.methods_cached_text.clone();
            if !app.is_human_path_only() {
                ui.ctx().copy_text(state.results.last_copied_methods_text.clone());
            }
            intents.push_ui(
                "ui.result.copyMethodsReport",
                json!({
                    "result_sheet_id": rs.id.as_str(),
                    "format": canonical_format_slug(&state.results.methods_format),
                    "scope": canonical_scope_slug(&state.results.methods_scope),
                }),
            );
        }
        if studio_sized_button(
            ui,
            tokens,
            meta,
            save_w,
            &StudioButtonSpec::new("inspector.save_methods", save_lbl, tr(locale, "studio.tip.save_report"), ctx_in.enabled)
                .with_command_id(Some("result.generateReport")),
        ) {
            intents.push_engine(
                "result.generateReport",
                json!({
                    "result_sheet_id": rs.id.as_str(),
                    "format": canonical_format_slug(&state.results.methods_format),
                    "scope": canonical_scope_slug(&state.results.methods_scope),
                }),
            );
        }
        if single_row && studio_sized_button(ui, tokens, meta, cite_w, &cite_spec) {
            cite_clicked = true;
        }
    });
    if !single_row {
        ui.add_space(4.0);
        if studio_sized_button(ui, tokens, meta, cite_w, &cite_spec) {
            cite_clicked = true;
        }
    }
    if cite_clicked {
        intents.push_ui("app.cite", json!({}));
    }

    if state.results.last_copied_methods {
        ui.label(egui::RichText::new(tr(locale, "results.methods_copied")).size(small).color(tokens.link_green));
    }

    ui.add_space(4.0);
    // Selectable, read-only, full-height preview inside the outer studio ScrollArea (`R20.7`).
    let min_preview_h = (ui.available_height() - 52.0).max(160.0);
    egui::Frame::NONE.fill(tokens.surface_bg).stroke(Stroke::new(1.0, tokens.divider)).corner_radius(4.0).inner_margin(egui::Margin::same(6)).show(
        ui,
        |ui| {
            let preview_w = ui.available_width().max(80.0);
            let report = state.results.methods_cached_text.as_str();
            let mut preview_str = report;
            let preview_resp = ui.add(
                crate::egui_shell::ui_kit::multiline_text_edit(&mut preview_str)
                    .id_salt((
                        "inspector.methods.preview",
                        rs.id.as_str(),
                        state.results.methods_format.as_str(),
                        state.results.methods_scope.as_str(),
                    ))
                    .font(egui::FontId::proportional(tokens.metrics.font_ui_body_pt))
                    .text_color(tokens.text_primary)
                    .background_color(tokens.surface_bg)
                    .frame(egui::Frame::NONE)
                    .desired_width(preview_w)
                    .min_size(egui::Vec2::new(preview_w, min_preview_h)),
            );
            FormCtx::workspace(ui, tokens, meta).record_visible(
                &preview_resp,
                crate::egui_shell::FrameInspectEntryInput::new("inspector.methods.preview", "textbox", tr(locale, "results.methods_preview"))
                    .value(Some(json!(report)))
                    .enabled(ctx_in.enabled)
                    .disabled_reason(effective_disabled_reason(ctx_in.enabled, None, locale)),
            );
        },
    );
}

#[cfg(test)]
mod tests {
    use curvebook_doc::{AnalysisKind, AnalysisSpec, DescriptiveSpec, ResultSheet};

    use super::*;

    #[test]
    fn resolve_methods_paragraph_error_does_not_leak_last_methods_report() {
        let mut app = UiApp::new();
        app.canvas_dialogs.result_view.last_methods_report = Some(String::from("CROSS_SHEET_LEAK_SENTINEL"));
        let Ok(spec) = AnalysisSpec::new("res-missing", "ds-missing", AnalysisKind::DescriptiveStats(DescriptiveSpec::default())) else {
            return;
        };
        let Ok(detached) = ResultSheet::new(spec) else {
            return;
        };
        let mut state = TrailingStudioEguiState::default();
        let text = resolve_methods_paragraph(app.document(), &app, &detached, &mut state);
        assert!(!text.contains("CROSS_SHEET_LEAK_SENTINEL"), "Error path must never fall back to cross-sheet last_methods_report: {text}");
        assert!(text.contains(detached.title()), "Error fallback should mention the target result sheet title: {text}");
    }
}
