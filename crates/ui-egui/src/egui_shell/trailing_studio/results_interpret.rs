//! Results Interpret & Diagnostics studio surface (`Assumptions`, `Methods`).

use curvebook_doc::{ChecklistItem, ChecklistStatus, ProjectDocument, ResultSheet, ResultStatus};
use curvebook_engine::methods_report::{ReportFormat, ReportScope, generate_methods_report_with_scope};
use egui::{Color32, Stroke};
use serde_json::json;

use crate::UiApp;
use crate::dialogs_canvas::{AssumptionDiagnosticBanner, sanitize_diagnostics_only_text_for_shortcut};
use crate::egui_shell::form_ctx::FormCtx;
use crate::egui_shell::icons::{ICON_TEXT_PT, IconId, IconWeight, paint_icon_at};
use crate::egui_shell::ui_kit::{
    self, InteractiveChromeSpec, LinkButtonSpec, TooltipSpec, UnderlineTabSpec, link_button, paint_interactive_chrome_with_focus, show_tooltip,
    underline_tab_bar_with_enabled,
};
use crate::egui_shell::{FrameInspectEntryInput, FrameInspectMeta, PendingUiIntents, Tokens, UiIntent, widgets};
use crate::i18n::{tr, tr_or_fallback};
use crate::inspect::ZLayer;

use super::helpers::{
    StudioButtonSpec, StudioSegmentItem, effective_disabled_reason, studio_full_button_with_shortcut, studio_segmented_bar, studio_sized_button,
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
            ChecklistIconSpec { icon: IconId::XCircle, name: "Violated", tooltip: "Assumption check violated", color: tokens.error }
        }
        // Reopened legacy `Pass` items render cleanly as informational (`SP7.3`, decision 17).
        ChecklistStatus::Pass | ChecklistStatus::Info => {
            ChecklistIconSpec { icon: IconId::InfoCircle, name: "Info", tooltip: "Informational diagnostic note", color: tokens.text_muted }
        }
    }
}

fn format_checklist_summary(locale: &str, info_n: usize, warn_n: usize, violated_n: usize) -> String {
    let info_word = tr(locale, "results.checklist.info_short");
    let warn_word = tr(locale, if warn_n == 1 { "results.checklist.warn_one" } else { "results.checklist.warn_short" });
    let viol_word = tr(locale, if violated_n == 1 { "results.checklist.viol_one" } else { "results.checklist.viol_short" });
    format!("{info_n} {info_word} · {warn_n} {warn_word} · {violated_n} {viol_word}")
}

fn render_inspect_details_link(
    ui: &mut egui::Ui,
    tokens: &Tokens,
    rs: &ResultSheet,
    banner: &AssumptionDiagnosticBanner,
    enabled: bool,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let locale = tokens.locale;
    let insp_lbl = tr_or_fallback(locale, "w5.banner.inspect", "Inspect Details");
    let link_text = format!("{insp_lbl} ↗");
    let insp_disabled_reason = effective_disabled_reason(enabled, None, locale);
    let insp_tip = TooltipSpec::new(insp_lbl).with_summary(tr(locale, "results.diagnostics_only"));
    let mut spec = LinkButtonSpec::new("inspector.results.inspect_diagnostics", &link_text, ZLayer::Workspace);
    spec.font_size = tokens.metrics.font_ui_small_pt;
    spec.min_height = tokens.metrics.min_hit_target_pt;
    spec.pad_x = 0.0;
    spec.command_id = Some("ui.result.inspectDiagnostics");
    spec.enabled = enabled;
    spec.disabled_reason = insp_disabled_reason;
    spec.tooltip = Some(insp_tip);
    let resp = link_button(ui, tokens, meta, spec);
    if enabled && resp.clicked() {
        let mut params = json!({ "result_sheet_id": rs.id.as_str() });
        if let Some(tab_id) = banner.detail_tab_ids.first() {
            params["tab_id"] = json!(tab_id);
        }
        intents.push_ui("ui.result.inspectDiagnostics", params);
    }
}

fn render_checklist_card(
    ui: &mut egui::Ui,
    app: &UiApp,
    idx: usize,
    item: &ChecklistItem,
    panel_w: f32,
    ctx_in: TrailingStudioContext<'_>,
    meta: &mut FrameInspectMeta,
) {
    let tokens = ctx_in.tokens;
    let enabled = ctx_in.enabled;
    let locale = tokens.locale;
    let m = tokens.metrics;
    let small = m.font_ui_small_pt;
    let body = m.font_ui_body_pt;
    let body_lh = m.line_height_ui_body_pt;
    let pad = m.space_md;
    let gap = m.space_xs;
    let card_inner_w = (panel_w - pad * 2.0).max(80.0);
    let badge = checklist_badge(item.status, tokens);
    let safe_text = crate::egui_shell::center_stage::quiet_result_note_text(
        &sanitize_diagnostics_only_text_for_shortcut(item, app.shortcuts.active_combo("ui.editParams.open").unwrap_or_default()),
        &item.assumption,
    );
    let is_hc = matches!(tokens.mode, crate::theme::UiThemeMode::HighContrast);
    let card_stroke = Stroke::new(m.stroke_thin_pt, if is_hc { tokens.border } else { tokens.card_edge });
    egui::Frame::NONE
        .fill(tokens.surface_card)
        .stroke(card_stroke)
        .corner_radius(egui::CornerRadius::same(m.radius_md))
        .inner_margin(egui::Margin::same(pad as i8))
        .show(ui, |card_ui| {
            card_ui.set_min_width(card_inner_w);
            card_ui.set_max_width(card_inner_w);
            card_ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Wrap);

            // Card header: status icon + title on left, styled `24×24 pt` copy icon button on right (`V4.11`, `V7.8`).
            let copy_dim = m.min_hit_target_pt;
            let title_w = (card_inner_w - ICON_TEXT_PT - gap - copy_dim - gap).max(40.0);
            card_ui.allocate_ui_with_layout(egui::Vec2::new(card_inner_w, 0.0), egui::Layout::left_to_right(egui::Align::Min), |hdr| {
                hdr.spacing_mut().item_spacing.x = 0.0;
                let (icon_rect, icon_resp) = hdr.allocate_exact_size(egui::Vec2::new(ICON_TEXT_PT, body_lh), egui::Sense::hover());
                paint_icon_at(hdr.painter(), icon_rect.center(), ICON_TEXT_PT, badge.icon, IconWeight::Regular, badge.color);
                let acc_name = badge.name.to_owned();
                icon_resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::Label, true, acc_name.clone()));
                let _ = show_tooltip(&icon_resp, tokens, TooltipSpec::new(badge.name).with_summary(badge.tooltip));

                hdr.add_space(gap);
                hdr.allocate_ui_with_layout(egui::Vec2::new(title_w, 0.0), egui::Layout::top_down(egui::Align::Min), |t_ui| {
                    t_ui.set_min_width(title_w);
                    t_ui.set_max_width(title_w);
                    t_ui.add(
                        egui::Label::new(
                            egui::RichText::new(&item.assumption).size(body).strong().line_height(Some(body_lh)).color(tokens.text_strong),
                        )
                        .wrap()
                        .selectable(true),
                    );
                });

                hdr.add_space(gap);
                let vis_clip = if meta.viewport_rect.is_positive() { hdr.clip_rect().intersect(meta.viewport_rect) } else { hdr.clip_rect() };
                let btn_top = hdr.cursor().top();
                let in_viewport = btn_top >= vis_clip.top() && btn_top + copy_dim <= vis_clip.bottom();
                if !in_viewport {
                    hdr.allocate_space(egui::Vec2::splat(copy_dim));
                    return;
                }
                let copy_wid = format!("inspector.results.assumption_copy.{idx}");
                let (c_rect, mut c_resp) =
                    hdr.allocate_exact_size(egui::Vec2::splat(copy_dim), if enabled { egui::Sense::click() } else { egui::Sense::hover() });
                c_resp = c_resp.on_hover_cursor(if enabled { egui::CursorIcon::PointingHand } else { egui::CursorIcon::Default });
                if hdr.is_rect_visible(c_rect) {
                    paint_interactive_chrome_with_focus(
                        hdr,
                        c_rect,
                        tokens,
                        InteractiveChromeSpec {
                            radius: egui::CornerRadius::same(m.radius_md),
                            base_bg: if enabled { tokens.button_bg } else { tokens.panel_bg },
                            base_border: Some(if is_hc { tokens.button_border } else { tokens.divider }),
                            hovered: enabled && c_resp.hovered(),
                            selected: false,
                            pressed: enabled && c_resp.is_pointer_button_down_on(),
                            enabled,
                        },
                        enabled && c_resp.has_focus(),
                    );
                    let fg = if !enabled {
                        tokens.text_disabled
                    } else if c_resp.hovered() {
                        tokens.text_strong
                    } else {
                        tokens.icon
                    };
                    paint_icon_at(hdr.painter(), c_rect.center(), ICON_TEXT_PT, IconId::Copy, IconWeight::Regular, fg);
                }
                let copy_lbl = tr(locale, "results.methods_copy");
                let acc_lbl = format!("{copy_lbl}: {}", item.assumption);
                c_resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::Button, enabled, acc_lbl.clone()));
                let copy_disabled_reason = effective_disabled_reason(enabled, None, locale);
                let mut copy_tip = TooltipSpec::new(copy_lbl);
                if let Some(reason) = copy_disabled_reason {
                    copy_tip = copy_tip.with_disabled_reason(reason);
                }
                c_resp = show_tooltip(&c_resp, tokens, copy_tip);
                FormCtx::workspace(hdr, tokens, meta).record_visible(
                    &c_resp,
                    crate::egui_shell::FrameInspectEntryInput::new(&copy_wid, "button", copy_lbl)
                        .enabled(enabled)
                        .disabled_reason(copy_disabled_reason),
                );
                if enabled && c_resp.clicked() {
                    let copy_payload = match &item.diagnostic_metric {
                        Some(metric) if !metric.is_empty() => format!("{}: {metric}\n{safe_text}", item.assumption),
                        _ => format!("{}\n{safe_text}", item.assumption),
                    };
                    hdr.ctx().copy_text(copy_payload);
                }
            });

            if let Some(metric) = &item.diagnostic_metric {
                card_ui.add_space(gap);
                let metric_pad_x = m.space_xs;
                let metric_max_w = (card_inner_w - metric_pad_x * 2.0).max(40.0);
                egui::Frame::NONE
                    .fill(tokens.surface_recessed)
                    .corner_radius(egui::CornerRadius::same(m.radius_sm))
                    .inner_margin(egui::Margin::symmetric(metric_pad_x as i8, m.space_xxs as i8))
                    .show(card_ui, |m_ui| {
                        m_ui.set_max_width(metric_max_w);
                        m_ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Wrap);
                        m_ui.add(
                            egui::Label::new(egui::RichText::new(metric).font(egui::FontId::monospace(small)).color(tokens.text_primary))
                                .wrap()
                                .selectable(true),
                        );
                    });
            }
            card_ui.add_space(gap);
            card_ui.add(
                egui::Label::new(egui::RichText::new(&safe_text).size(small).line_height(Some(m.line_height_ui_small_pt)).color(tokens.text_muted))
                    .wrap()
                    .selectable(true),
            );
        });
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
                egui::Label::new(egui::RichText::new(&fail_text).size(body).line_height(Some(body_lh)).color(tokens.error)).wrap().selectable(true),
            );
            let copy_lbl = tr(locale, "results.methods_copy");
            let copy_resp = ui.add_enabled(
                ctx_in.enabled,
                crate::egui_shell::ui_kit::egui_button(
                    ui,
                    egui::RichText::new(copy_lbl).size(body),
                    crate::egui_shell::ui_kit::ButtonRole::Secondary,
                    false,
                ),
            );
            if !ctx_in.enabled {
                let _ = show_tooltip(
                    &copy_resp,
                    tokens,
                    TooltipSpec::new(copy_lbl).with_disabled_reason(tr(locale, "studio.disabled.modal_dialog_active")),
                );
            }
            if copy_resp.clicked() {
                ui.ctx().copy_text(fail_text);
            }
            (failed_lbl, tokens.error)
        }
    };
    let violated_n = rs.checklist.iter().filter(|c| c.status == ChecklistStatus::Violated).count();
    let warn_n = rs.checklist.iter().filter(|c| c.status == ChecklistStatus::Warn).count();
    let info_n = rs.checklist.iter().filter(|c| matches!(c.status, ChecklistStatus::Info | ChecklistStatus::Pass)).count();
    let panel_w = ui.available_width().max(120.0);

    let cur_tab_idx = match state.results_tab {
        ResultsStudioTab::Assumptions => 0,
        ResultsStudioTab::Methods => 1,
    };
    let tab_specs = [
        UnderlineTabSpec {
            widget_id: "inspector.results.tab.assumptions",
            label: tr(locale, "results.assumptions"),
            tooltip: Some(tr(locale, "tooltip.studio.results.tab_assumptions")),
        },
        UnderlineTabSpec {
            widget_id: "inspector.results.tab.methods",
            label: tr(locale, "results.methods"),
            tooltip: Some(tr(locale, "tooltip.studio.results.tab_methods")),
        },
    ];
    let tab_bar_top = ui.cursor().min;
    if let Some(hit) = underline_tab_bar_with_enabled(ui, tokens, meta, &tab_specs, cur_tab_idx, ctx_in.enabled, ZLayer::Workspace)
        && ctx_in.enabled
    {
        state.results_tab = if hit == 0 { ResultsStudioTab::Assumptions } else { ResultsStudioTab::Methods };
    }
    let tab_hairline_y = ui.cursor().min.y - ui.spacing().item_spacing.y;
    crate::egui_shell::ui_kit::paint_hline_snapped(
        ui.painter(),
        tab_bar_top.x,
        tab_bar_top.x + panel_w,
        tab_hairline_y,
        Stroke::new(tokens.metrics.stroke_thin_pt, tokens.divider),
    );
    ui.add_space(tokens.metrics.space_xs);

    match state.results_tab {
        ResultsStudioTab::Assumptions => {
            let banner = AssumptionDiagnosticBanner::from_result_localized(rs, locale);
            let small_font = egui::FontId::proportional(small);
            let filter_items = [
                StudioSegmentItem {
                    widget_id: "inspector.results.filter_all",
                    label: tr(locale, "results.filter_all"),
                    tooltip: tr(locale, "studio.tip.assumptions_all"),
                    selected: !state.results.severity_flagged_only,
                    enabled: ctx_in.enabled,
                },
                StudioSegmentItem {
                    widget_id: "inspector.results.filter_flagged",
                    label: tr(locale, "results.filter_flagged"),
                    tooltip: tr(locale, "studio.tip.assumptions_flagged"),
                    selected: state.results.severity_flagged_only,
                    enabled: ctx_in.enabled,
                },
            ];
            let status_w = ui.painter().layout_no_wrap(status_lbl.to_owned(), small_font.clone(), status_clr).size().x + 16.0;
            let max_filter_lbl_w = filter_items
                .iter()
                .map(|it| ui.painter().layout_no_wrap(it.label.to_owned(), small_font.clone(), tokens.text_primary).size().x)
                .fold(0.0_f32, f32::max);
            let seg_w = ((max_filter_lbl_w + tokens.metrics.space_lg) * 2.0 + tokens.metrics.space_xs).max(112.0);
            let inline_filter = status_w + seg_w + tokens.metrics.space_md <= panel_w;
            let track_h = tokens.metrics.min_hit_target_pt + tokens.metrics.space_xs;

            // Compact status + `All | Flagged` segmented control row (stacks cleanly in verbose locales).
            ui.horizontal(|row| {
                row.spacing_mut().item_spacing.x = tokens.metrics.space_xs;
                let (dot_rect, _) = row.allocate_exact_size(egui::Vec2::splat(tokens.metrics.space_md), egui::Sense::hover());
                row.painter().circle_filled(dot_rect.center(), 3.0, status_clr);
                row.label(egui::RichText::new(status_lbl).size(small).strong().color(status_clr));
                if inline_filter {
                    row.with_layout(egui::Layout::right_to_left(egui::Align::Center), |r| {
                        r.allocate_ui_with_layout(egui::Vec2::new(seg_w, track_h), egui::Layout::top_down(egui::Align::Min), |seg_ui| {
                            seg_ui.set_min_width(seg_w);
                            seg_ui.set_max_width(seg_w);
                            if let Some(hit) = studio_segmented_bar(seg_ui, tokens, meta, &filter_items) {
                                state.results.severity_flagged_only = hit == 1;
                            }
                        });
                    });
                }
            });
            if !inline_filter {
                ui.add_space(tokens.metrics.space_xs);
                if let Some(hit) = studio_segmented_bar(ui, tokens, meta, &filter_items) {
                    state.results.severity_flagged_only = hit == 1;
                }
            }

            ui.add_space(tokens.metrics.space_xs);
            let summary_text = format_checklist_summary(locale, info_n, warn_n, violated_n);
            let summary_w = ui.painter().layout_no_wrap(summary_text.clone(), small_font.clone(), tokens.text_muted).size().x;
            let insp_link_w = if banner.is_some() {
                let insp_lbl = tr_or_fallback(locale, "w5.banner.inspect", "Inspect Details");
                ui.painter().layout_no_wrap(format!("{insp_lbl} ↗"), small_font, Color32::PLACEHOLDER).size().x + tokens.metrics.space_md
            } else {
                0.0
            };
            let inline_inspect = banner.is_some() && summary_w + insp_link_w + tokens.metrics.space_md <= panel_w;
            if inline_inspect && let Some(ref b) = banner {
                ui.horizontal(|row| {
                    row.label(egui::RichText::new(&summary_text).size(small).color(tokens.text_muted));
                    row.with_layout(egui::Layout::right_to_left(egui::Align::Center), |r| {
                        render_inspect_details_link(r, tokens, rs, b, ctx_in.enabled, meta, intents);
                    });
                });
            } else {
                ui.add(
                    egui::Label::new(
                        egui::RichText::new(&summary_text)
                            .size(small)
                            .line_height(Some(tokens.metrics.line_height_ui_small_pt))
                            .color(tokens.text_muted),
                    )
                    .wrap(),
                );
                if let Some(ref b) = banner {
                    ui.add_space(tokens.metrics.space_xxs);
                    render_inspect_details_link(ui, tokens, rs, b, ctx_in.enabled, meta, intents);
                }
            }

            ui.add_space(tokens.metrics.space_xs);
            render_why_default_section(ui, rs, state, panel_w, ctx_in, meta);

            let mut shown = 0usize;
            for (idx, item) in rs.checklist.iter().enumerate() {
                if state.results.severity_flagged_only && !matches!(item.status, ChecklistStatus::Warn | ChecklistStatus::Violated) {
                    continue;
                }
                shown += 1;
                render_checklist_card(ui, app, idx, item, panel_w, ctx_in, meta);
                ui.add_space(tokens.metrics.space_md);
            }
            if shown == 0 {
                widgets::dim_name(ui, tr(locale, "results.no_checklist"));
            }
        }
        ResultsStudioTab::Methods => {
            ui.horizontal(|row| {
                row.spacing_mut().item_spacing.x = tokens.metrics.space_xs;
                let (dot_rect, _) = row.allocate_exact_size(egui::Vec2::splat(tokens.metrics.space_md), egui::Sense::hover());
                row.painter().circle_filled(dot_rect.center(), 3.0, status_clr);
                row.label(egui::RichText::new(status_lbl).size(small).strong().color(status_clr));
            });
            ui.add_space(tokens.metrics.space_md);
            render_methods_tab(ui, app, rs, state, ctx_in, meta, intents);
        }
    }

    // R39.34: Calculation producer provenance, documented correction advisories (distinct from
    // F2.11 live-rendering rules), and explicit single-sheet recalculation for eligible results.
    render_producer_provenance_section(ui, rs, ctx_in, meta, intents);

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

fn record_prov_text(ui: &egui::Ui, meta: &mut FrameInspectMeta, resp: &egui::Response, widget_id: &str, label: &str) {
    ui.ctx().accesskit_node_builder(resp.id, |node| {
        node.set_label(label.to_owned());
    });
    if !ui.is_rect_visible(resp.rect) {
        return;
    }
    meta.record_response(
        ui,
        resp,
        crate::egui_shell::FrameInspectEntryInput {
            widget_id,
            role: "text",
            label,
            command_id: None,
            value: None,
            enabled: true,
            disabled_reason: None,
            z_layer: ZLayer::Workspace,
            ellipsized: false,
            full_label: None,
        },
    );
}

fn render_producer_provenance_section(
    ui: &mut egui::Ui,
    rs: &ResultSheet,
    ctx_in: TrailingStudioContext<'_>,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let tokens = ctx_in.tokens;
    let small = tokens.metrics.font_ui_small_pt;
    let assessment = curvebook_engine::assess_result_producer_provenance(rs);

    let active_advisories: Vec<(usize, &curvebook_engine::CalculationCorrectionAdvisory, egui::Id)> = assessment
        .advisories
        .iter()
        .enumerate()
        .filter_map(|(idx, adv)| {
            let dismiss_id = ui.make_persistent_id(("prov_adv_dismissed", rs.analysis.id.as_str(), adv.id.as_str()));
            (!ui.data(|d| d.get_temp::<bool>(dismiss_id).unwrap_or(false))).then_some((idx, adv, dismiss_id))
        })
        .collect();
    let rev_text = match &assessment.producer_revision {
        Some(rev) => rev.display_label(),
        None => String::from("Unknown build (no producer revision recorded)"),
    };
    let toggle_id = ui.make_persistent_id(("prov_details_open", rs.analysis.id.as_str()));
    let has_active_notice = !active_advisories.is_empty();
    let expanded = has_active_notice || ui.data(|d| d.get_temp::<bool>(toggle_id).unwrap_or(false));

    ui.add_space(6.0);
    widgets::divider(ui);
    ui.add_space(4.0);
    if !has_active_notice {
        if super::helpers::studio_disclosure_button_with_tooltip(
            ui,
            tokens,
            meta,
            (
                "inspector.results.provenance_details",
                tr(tokens.locale, "results.provenance_details"),
                Some(tr(tokens.locale, "tooltip.studio.results.provenance_details")),
            ),
            expanded,
            ctx_in.enabled,
        ) {
            ui.data_mut(|d| d.insert_temp(toggle_id, !expanded));
        }
        if !expanded {
            return;
        }
    } else {
        ui.label(egui::RichText::new("Calculation provenance").size(small).strong().color(tokens.text_strong));
    }

    let rev_resp = ui.add(egui::Label::new(egui::RichText::new(&rev_text).size(small).color(tokens.text_muted)).wrap());
    record_prov_text(ui, meta, &rev_resp, "inspector.results.producer_revision", &rev_text);

    if let Some(note) = &assessment.missing_provenance_note {
        let note_resp = ui.add(egui::Label::new(egui::RichText::new(note).size(small).color(tokens.text_muted)).wrap());
        record_prov_text(ui, meta, &note_resp, "inspector.results.producer_uncertainty", note);
    }

    for (idx, adv, dismiss_id) in active_advisories {
        ui.add_space(tokens.metrics.space_xxs);
        let headline = format!("{} ({})", adv.category.label(), adv.certainty.label());
        let color =
            if adv.certainty == curvebook_engine::ProvenanceCertainty::ConfirmedFromProducerRevision { tokens.warning } else { tokens.text_strong };
        ui.horizontal(|row| {
            let adv_hdr = row.add(egui::Label::new(egui::RichText::new(&headline).size(small).strong().color(color)).wrap());
            let wid = format!("inspector.results.provenance_advisory.{idx}");
            record_prov_text(row, meta, &adv_hdr, &wid, &headline);
            let dismiss_wid = format!("inspector.results.provenance_dismiss.{idx}");
            let modal_disabled_reason = effective_disabled_reason(ctx_in.enabled, None, tokens.locale);
            let dismiss_resp = row.add_enabled(ctx_in.enabled, ui_kit::egui_button(row, "Dismiss", ui_kit::ButtonRole::Secondary, false));
            if let Some(reason) = modal_disabled_reason {
                let _ = show_tooltip(&dismiss_resp, tokens, TooltipSpec::new("Dismiss").with_disabled_reason(reason));
            }
            FormCtx::workspace(row, tokens, meta).record_visible(
                &dismiss_resp,
                FrameInspectEntryInput::new(&dismiss_wid, "button", "Dismiss").enabled(ctx_in.enabled).disabled_reason(modal_disabled_reason),
            );
            if ctx_in.enabled && dismiss_resp.clicked() {
                row.data_mut(|d| d.insert_temp(dismiss_id, true));
            }
        });
        ui.add(egui::Label::new(egui::RichText::new(&adv.summary).size(small).color(tokens.text_muted)).wrap());
    }

    if has_active_notice {
        ui.add_space(tokens.metrics.space_xs);
        if studio_full_button_with_shortcut(
            ui,
            tokens,
            meta,
            &StudioButtonSpec::new(
                "inspector.results.review_settings",
                "Review settings",
                "Open analysis settings to inspect or update this method without overwriting saved values.",
                ctx_in.enabled,
            )
            .with_primary(true)
            .with_command_id(Some("ui.editParams.open")),
            None,
        ) {
            intents.push_ui("ui.editParams.open", json!({ "result_sheet_id": rs.id.as_str() }));
        }
    }

    ui.add_space(tokens.metrics.space_xxs);
    let sep_resp = ui.add(egui::Label::new(egui::RichText::new(&assessment.rendering_separation_note).size(small).color(tokens.text_muted)).wrap());
    record_prov_text(ui, meta, &sep_resp, "inspector.results.rendering_separation_note", &assessment.rendering_separation_note);

    if !rs.is_imported() {
        ui.add_space(tokens.metrics.space_xs);
        let recalc_enabled = ctx_in.enabled && assessment.recalculate_eligible;
        let disabled_reason = if !ctx_in.enabled {
            Some("modal dialog active")
        } else if rs.frozen {
            Some("frozen snapshot: unfreeze before recalculating")
        } else {
            None
        };
        if studio_full_button_with_shortcut(
            ui,
            tokens,
            meta,
            &StudioButtonSpec::new(
                "inspector.results.recalculate",
                "Recalculate result",
                "Explicitly rerun this analysis with the current CurveBook build and update its producer revision.",
                recalc_enabled,
            )
            .with_command_id(Some("project.recalculate"))
            .with_disabled_reason(disabled_reason),
            None,
        ) {
            intents.push(UiIntent::EngineCommand { command_id: String::from("project.recalculate"), params: json!({ "sheet_id": rs.id.as_str() }) });
        }
    }
}

fn render_why_default_section(
    ui: &mut egui::Ui,
    rs: &ResultSheet,
    state: &mut TrailingStudioEguiState,
    panel_w: f32,
    ctx_in: TrailingStudioContext<'_>,
    meta: &mut FrameInspectMeta,
) {
    let rationales = curvebook_doc::default_rationales_for_result(rs);
    super::helpers::studio_why_default_disclosure(
        ui,
        &rationales,
        &mut state.results.why_default_open,
        super::helpers::WhyDefaultDisclosureSpec {
            toggle_widget_id: "inspector.results.why_default_toggle",
            copy_widget_prefix: "inspector.results.why_default_copy",
            tooltip_key: "tooltip.studio.results.why_default",
            panel_w,
        },
        ctx_in,
        meta,
    );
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

    // Scope segmented control (`Methods` manuscript prose vs. `Full Report` ARRIVE/ICMJE audit report).
    let scope_items = [
        StudioSegmentItem {
            widget_id: "inspector.methods.scope.methods",
            label: tr(locale, "results.methods_scope_methods"),
            tooltip: tr(locale, "studio.tip.methods_scope_brief"),
            selected: cur_scope == "methods",
            enabled: ctx_in.enabled,
        },
        StudioSegmentItem {
            widget_id: "inspector.methods.scope.full",
            label: tr(locale, "results.methods_scope_full"),
            tooltip: tr(locale, "studio.tip.methods_scope_full"),
            selected: cur_scope == "full",
            enabled: ctx_in.enabled,
        },
    ];
    if let Some(hit) = studio_segmented_bar(ui, tokens, meta, &scope_items) {
        let slug = if hit == 0 { "methods" } else { "full" };
        if cur_scope != slug {
            state.results.methods_scope = String::from(slug);
            state.results.methods_synced_app_scope = Some(String::from(slug));
            state.results.last_copied_methods = false;
            intents.push(UiIntent::SetResultReportOptions { format: String::from(cur_fmt), scope: String::from(slug) });
        }
    }

    ui.add_space(tokens.metrics.space_xs);
    // Format segmented control (`Txt`, `MD`, `TeX`) synchronized with `result_view.report_format`.
    let fmt_tip = tr(locale, "studio.tip.methods_format");
    let fmt_items = [
        StudioSegmentItem {
            widget_id: "inspector.methods.fmt.plain",
            label: "Txt",
            tooltip: fmt_tip,
            selected: cur_fmt == "plain",
            enabled: ctx_in.enabled,
        },
        StudioSegmentItem {
            widget_id: "inspector.methods.fmt.markdown",
            label: "MD",
            tooltip: fmt_tip,
            selected: cur_fmt == "markdown",
            enabled: ctx_in.enabled,
        },
        StudioSegmentItem {
            widget_id: "inspector.methods.fmt.latex",
            label: "TeX",
            tooltip: fmt_tip,
            selected: cur_fmt == "latex",
            enabled: ctx_in.enabled,
        },
    ];
    if let Some(hit) = studio_segmented_bar(ui, tokens, meta, &fmt_items) {
        let slug = match hit {
            0 => "plain",
            1 => "markdown",
            _ => "latex",
        };
        if cur_fmt != slug {
            state.results.methods_format = String::from(slug);
            state.results.methods_synced_app_format = Some(String::from(slug));
            state.results.last_copied_methods = false;
            intents.push(UiIntent::SetResultReportOptions { format: String::from(slug), scope: state.results.methods_scope.clone() });
        }
    }

    ui.add_space(4.0);
    let _ = resolve_methods_paragraph(doc, app, rs, state);
    if state.results.last_copied_methods && state.results.last_copied_methods_text != state.results.methods_cached_text {
        state.results.last_copied_methods = false;
    }

    // Side-by-side dot-free `Copy` (primary) + `Copy for AI` (secondary) on row 1, and `Save` + `Cite`
    // on row 2 (`R20.7`, `R20.15`, `R14.7`). Widths adapt to natural label measurements so none of the
    // labels ellipsize in the 280 pt studio across all active locales.
    let copy_lbl = tr(locale, "results.methods_copy");
    let copy_ai_lbl = tr(locale, "toolbar.copy_for_ai");
    let save_lbl = tr(locale, "results.methods_save");
    let cite_lbl = tr(locale, "results.methods_cite");
    let font = egui::FontId::proportional(tokens.metrics.font_ui_body_pt);
    let measure = |text: &str| (ui.painter().layout_no_wrap(text.to_owned(), font.clone(), tokens.text_primary).size().x + 20.0).max(48.0);
    let (nat_copy, nat_ai, nat_save, nat_cite) = (measure(copy_lbl), measure(copy_ai_lbl), measure(save_lbl), measure(cite_lbl));
    let avail_w = ui.available_width().max(152.0);
    let pair_widths = |a: f32, b: f32| -> (bool, f32, f32) {
        let pair_w = (avail_w - 4.0).max(112.0);
        if a + b <= pair_w {
            let extra = (pair_w - (a + b)) / 2.0;
            (true, a + extra, b + extra)
        } else {
            (false, avail_w, avail_w)
        }
    };
    let (row1_side_by_side, copy_w, ai_w) = pair_widths(nat_copy, nat_ai);
    let (row2_side_by_side, save_w, cite_w) = pair_widths(nat_save, nat_cite);

    let copy_ai_spec = StudioButtonSpec::new("inspector.copy_ai_bundle", copy_ai_lbl, tr(locale, "studio.tip.copy_ai_bundle"), ctx_in.enabled)
        .with_command_id(Some("ui.result.copyAiBundle"));
    let cite_spec =
        StudioButtonSpec::new("inspector.cite_curvebook", cite_lbl, tr(locale, "menu.help.cite"), ctx_in.enabled).with_command_id(Some("app.cite"));

    let mut copy_ai_clicked = false;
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
        if row1_side_by_side && studio_sized_button(ui, tokens, meta, ai_w, &copy_ai_spec) {
            copy_ai_clicked = true;
        }
    });
    if !row1_side_by_side {
        ui.add_space(4.0);
        if studio_sized_button(ui, tokens, meta, ai_w, &copy_ai_spec) {
            copy_ai_clicked = true;
        }
    }
    if copy_ai_clicked {
        intents.push_ui(
            "ui.result.copyAiBundle",
            json!({
                "result_sheet_id": rs.id.as_str(),
            }),
        );
    }

    ui.add_space(4.0);
    let mut cite_clicked = false;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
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
        if row2_side_by_side && studio_sized_button(ui, tokens, meta, cite_w, &cite_spec) {
            cite_clicked = true;
        }
    });
    if !row2_side_by_side {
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

    #[test]
    fn checklist_summary_spells_out_counts_and_violation_uses_error_token() {
        let s0 = format_checklist_summary("en", 4, 0, 0);
        assert_eq!(s0, "4 info · 0 warnings · 0 violations");
        assert!(!s0.contains("warn ") && !s0.contains("viol "), "abbreviated summary leaked: {s0}");

        let s1 = format_checklist_summary("en", 2, 1, 1);
        assert_eq!(s1, "2 info · 1 warning · 1 violation");

        let s_de = format_checklist_summary("de", 3, 2, 1);
        assert_eq!(s_de, "3 Info · 2 Warnungen · 1 Verstoß");

        for mode in [crate::theme::UiThemeMode::Light, crate::theme::UiThemeMode::Dark, crate::theme::UiThemeMode::HighContrast] {
            let tokens = Tokens::for_mode(mode);
            let viol = checklist_badge(ChecklistStatus::Violated, &tokens);
            assert_eq!(viol.color, tokens.error, "V2.5/V2.6: violation icon must use tokens.error, not tokens.link_red");
            assert_eq!(checklist_badge(ChecklistStatus::Warn, &tokens).color, tokens.warning);
            assert_eq!(checklist_badge(ChecklistStatus::Info, &tokens).color, tokens.text_muted);
        }
    }

    #[test]
    fn cb_1723_rationales_follow_executed_method_not_analysis_family() {
        use curvebook_doc::{MultiplicityMethod, MultiplicitySpec, OneWayAnovaSpec, OneWayMethod};

        // Classical RM ANOVA + unadjusted Fisher LSD must NOT include REML+KR or FWER rationales.
        let mut rm_spec = OneWayAnovaSpec::for_method(OneWayMethod::RepeatedMeasures { geisser_greenhouse: true });
        rm_spec.mixed_effects_reml = false;
        rm_spec.multiplicity = MultiplicitySpec { method: MultiplicityMethod::FisherLsd, ..MultiplicitySpec::default() };
        let spec = AnalysisSpec::new("res-rm", "ds-1", AnalysisKind::OneWayAnova(rm_spec)).expect("spec");
        let rs_classical = ResultSheet::new(spec).expect("rs");
        let ids: Vec<&str> = curvebook_doc::default_rationales_for_result(&rs_classical).into_iter().map(|r| r.id).collect();
        assert!(!ids.contains(&"reml_kenward_roger"), "classical RM ANOVA must not cite REML+KR: {ids:?}");
        assert!(!ids.contains(&"fwer_follow_ups"), "unadjusted Fisher LSD must not cite FWER control: {ids:?}");
        assert!(ids.contains(&"numeric_p_values"));
        assert!(ids.contains(&"confidence_95"));

        // Executed mixed-effects REML + Tukey HSD (with REML & Adjusted P tabs) DOES include both REML+KR and FWER rationales.
        let mut reml_spec = OneWayAnovaSpec::for_method(OneWayMethod::RepeatedMeasures { geisser_greenhouse: true });
        reml_spec.mixed_effects_reml = true;
        reml_spec.multiplicity = MultiplicitySpec { method: MultiplicityMethod::TukeyHsd, ..MultiplicitySpec::default() };
        let spec2 = AnalysisSpec::new("res-reml", "ds-1", AnalysisKind::OneWayAnova(reml_spec)).expect("spec");
        let mut rs_reml = ResultSheet::new(spec2).expect("rs");
        rs_reml.tabs.push(curvebook_doc::ResultTab {
            id: String::from("mixed-reml"),
            title: String::from("Mixed-effects (REML) variance components"),
            kind: curvebook_doc::ResultTabKind::ParametersAndConfidenceIntervals,
            column_headers: vec![String::from("Estimate")],
            row_labels: vec![String::from("Subject variance")],
            rows: vec![vec![curvebook_doc::ResultCell::Number { value: 1.0, prefix: None, units: None }]],
            footnotes: Vec::new(),
        });
        rs_reml.tabs.push(curvebook_doc::ResultTab {
            id: String::from("mc"),
            title: String::from("Multiple comparisons"),
            kind: curvebook_doc::ResultTabKind::MultipleComparisons,
            column_headers: vec![String::from("Comparison"), String::from("Adjusted P")],
            row_labels: vec![String::from("A vs B")],
            rows: vec![vec![
                curvebook_doc::ResultCell::Text(String::from("A vs B")),
                curvebook_doc::ResultCell::PValue { raw: 0.02, formatted: String::from("0.0200"), stars: String::from("*") },
            ]],
            footnotes: Vec::new(),
        });
        let ids2: Vec<&str> = curvebook_doc::default_rationales_for_result(&rs_reml).into_iter().map(|r| r.id).collect();
        assert!(ids2.contains(&"reml_kenward_roger"), "REML+KR should be included: {ids2:?}");
        assert!(ids2.contains(&"fwer_follow_ups"), "Tukey HSD should include FWER rationale: {ids2:?}");

        // 99% confidence level must omit the 95% confidence rationale.
        let mut spec99 =
            AnalysisSpec::new("res-99", "ds-1", AnalysisKind::OneWayAnova(OneWayAnovaSpec::for_method(OneWayMethod::OrdinaryAnova))).expect("spec");
        spec99.confidence_level = curvebook_doc::ConfidenceLevel::PERCENT_99;
        let rs99 = ResultSheet::new(spec99).expect("rs");
        let ids99: Vec<&str> = curvebook_doc::default_rationales_for_result(&rs99).into_iter().map(|r| r.id).collect();
        assert!(!ids99.contains(&"confidence_95"), "99% CI analysis must not cite 95% CI rationale: {ids99:?}");
    }
}
