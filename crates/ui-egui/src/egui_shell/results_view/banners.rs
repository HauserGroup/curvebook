//! Diagnostic, ambiguity, imported, frozen, failed, and empty-state banners for `ResultSheet` views.
//!
//! Every banner wraps prose cleanly capped at [`PROSE_MAX_WIDTH_PT`] (`540 pt`, `V5.9`) with
//! dynamically measured height, stacks actions onto a second row on narrow widths, and uses
//! recognizable `>= 24 pt` (`V4.6`) bordered resting inline action buttons (`ButtonRole::Secondary` +
//! `ButtonBorder::QuietHairline`, `V3.6`).

use curvebook_doc::{ResultSheet, ResultStatus};
use curvebook_math::SafeClamp;
use egui::{Color32, CornerRadius, FontId, Id, Rect, RichText, Stroke, StrokeKind, pos2, vec2};
use serde_json::json;

use crate::dialogs_canvas::AssumptionDiagnosticBanner;
use crate::egui_shell::ui_kit::{
    ButtonBorder, ButtonSpec, ButtonWidth, PROSE_MAX_WIDTH_PT, StatusBadgeCue, StatusBadgeSpec, StatusBadgeTone, TooltipSpec, paint_rect_snapped,
    secondary_button, show_tooltip, status_badge,
};
use crate::egui_shell::{FrameInspectEntryInput, FrameInspectMeta, PendingUiIntents, ShellRenderCtx, Tokens, UiIntent};
use crate::i18n::tr_or_fallback;
use crate::inspect::ZLayer;
use crate::menus::ActionRank;
use crate::tr;

use super::header_links::{render_horizontal_line_comparison_popup, trigger_horizontal_line_comparison};
use super::state::ResultsViewEguiState;

const SINGLE_ROW_MIN_TEXT_W: f32 = 220.0;

struct BannerActionButton<'a> {
    widget_id: &'a str,
    label: &'a str,
    command_id: Option<&'a str>,
    selected: bool,
    enabled: bool,
    disabled_reason: Option<&'a str>,
}

fn measure_banner_button_w(ctx: &egui::Context, tokens: &Tokens, label: &str) -> f32 {
    let m = tokens.metrics;
    let font = FontId::proportional(m.font_ui_body_pt);
    let gw = ctx.fonts_mut(|f| f.layout_no_wrap(label.to_owned(), font, tokens.text_primary).size().x);
    (gw + m.space_lg + 2.0).max(m.min_hit_target_pt)
}

fn render_banner_secondary_btn(ui: &mut egui::Ui, tokens: &Tokens, meta: &mut FrameInspectMeta, spec: BannerActionButton<'_>) -> bool {
    let m = tokens.metrics;
    let (resp, clicked) = secondary_button(
        ui,
        tokens,
        Some(meta),
        ButtonSpec {
            widget_id: spec.widget_id,
            command_id: spec.command_id,
            selected: spec.selected,
            enabled: spec.enabled,
            accent_text_when_selected: true,
            a11y_selectable: spec.selected,
            border: ButtonBorder::QuietHairline,
            radius: Some(m.radius_md),
            value: spec.selected.then(|| json!({ "selected": true })),
            width: ButtonWidth::FitText { min_w: m.min_hit_target_pt, max_w: ui.available_width().max(m.min_hit_target_pt), pad_x: m.space_lg },
            height: m.min_hit_target_pt,
            disabled_reason: spec.disabled_reason,
            z_layer: ZLayer::Workspace,
            action_rank: Some(ActionRank::Secondary),
            ..ButtonSpec::new(spec.label)
        },
    );
    if let (Some(r), Some(reason)) = (resp, spec.disabled_reason)
        && !spec.enabled
    {
        ui.ctx().accesskit_node_builder(r.id, |node| node.set_description(reason.to_owned()));
    }
    clicked
}

struct WrappedBannerSpec<'a> {
    fill: Color32,
    border: Color32,
    text_color: Color32,
    message: &'a str,
    msg_widget_id: &'a str,
    msg_role: &'a str,
    msg_command_id: Option<&'a str>,
    msg_value: Option<serde_json::Value>,
    msg_enabled: bool,
    badge: Option<StatusBadgeSpec<'a>>,
    actions: &'a [BannerActionButton<'a>],
}

/// Measure wrapped prose + button rows so nothing truncates or overlaps on any width (`V4.6`, `V5.9`).
fn compute_wrapped_banner_layout(
    ctx: &egui::Context,
    tokens: &Tokens,
    avail_w: f32,
    message: &str,
    badge_w: f32,
    btn_widths: &[f32],
) -> (f32, f32, bool, f32) {
    let m = tokens.metrics;
    let pad_x = m.space_md;
    let pad_y = m.space_xs;
    let gap = m.space_xs;
    let inner_w = (avail_w - pad_x * 2.0).max(80.0);
    let lead_w = if badge_w > 0.0 { badge_w + m.space_xs } else { 0.0 };
    let actions_w: f32 = if btn_widths.is_empty() { 0.0 } else { btn_widths.iter().sum::<f32>() + gap * (btn_widths.len().saturating_sub(1) as f32) };
    let single_row_rem = inner_w - lead_w - actions_w - if actions_w > 0.0 { m.space_md } else { 0.0 };
    let stacked = !btn_widths.is_empty() && single_row_rem < SINGLE_ROW_MIN_TEXT_W;
    let text_wrap_w =
        if stacked { (inner_w - lead_w).clamp_or_lo(80.0, PROSE_MAX_WIDTH_PT) } else { single_row_rem.clamp_or_lo(80.0, PROSE_MAX_WIDTH_PT) };
    let font = FontId::proportional(m.font_ui_body_pt);
    let mut fmt = egui::TextFormat::simple(font, tokens.text_strong);
    fmt.line_height = Some(m.line_height_ui_body_pt);
    let mut job = egui::text::LayoutJob::single_section(message.to_owned(), fmt);
    job.wrap = egui::text::TextWrapping { max_width: text_wrap_w, ..Default::default() };
    let text_h = ctx.fonts_mut(|f| f.layout_job(job).size().y).max(m.line_height_ui_body_pt);
    let btn_h = m.min_hit_target_pt;
    let total_h = if stacked {
        let mut rows = 1usize;
        let mut cursor = 0.0_f32;
        for &bw in btn_widths {
            if cursor > 0.0 && cursor + gap + bw > inner_w + 0.5 {
                rows += 1;
                cursor = bw;
            } else if cursor > 0.0 {
                cursor += gap + bw;
            } else {
                cursor = bw;
            }
        }
        let actions_h = (rows as f32) * btn_h + (rows.saturating_sub(1) as f32) * gap;
        (pad_y + text_h.max(20.0) + gap + actions_h + pad_y).ceil()
    } else {
        (pad_y + text_h.max(btn_h) + pad_y).ceil()
    };
    (total_h, text_wrap_w, stacked, text_h)
}

fn render_wrapped_banner(ui: &mut egui::Ui, tokens: &Tokens, meta: &mut FrameInspectMeta, spec: WrappedBannerSpec<'_>) -> (Rect, Option<usize>) {
    let m = tokens.metrics;
    let avail_w = ui.available_width().max(1.0);
    let badge_w = spec.badge.map_or(0.0, |b| {
        let font = FontId::proportional(m.font_ui_small_pt);
        let text_w = ui.ctx().fonts_mut(|f| f.layout_no_wrap(b.label.to_owned(), font, tokens.text_primary).size().x);
        text_w + m.space_lg + 14.0
    });
    let btn_widths: Vec<f32> = spec.actions.iter().map(|a| measure_banner_button_w(ui.ctx(), tokens, a.label)).collect();
    let (banner_h, text_wrap_w, stacked, text_h) = compute_wrapped_banner_layout(ui.ctx(), tokens, avail_w, spec.message, badge_w, &btn_widths);

    let banner_rect = ui.allocate_space(vec2(avail_w, banner_h)).1;
    let stroke_color = if matches!(tokens.mode, crate::theme::UiThemeMode::HighContrast) { spec.border } else { tokens.divider };
    paint_rect_snapped(ui.painter(), banner_rect, CornerRadius::ZERO, spec.fill, Stroke::new(m.stroke_thin_pt, stroke_color), StrokeKind::Inside);
    let stripe = Rect::from_min_max(banner_rect.min, pos2((banner_rect.left() + 3.0).min(banner_rect.right()), banner_rect.bottom()));
    ui.painter().rect_filled(stripe, CornerRadius::ZERO, spec.border);

    let inner = Rect::from_min_max(
        pos2(banner_rect.left() + m.space_md + 2.0, banner_rect.top() + m.space_xs),
        pos2(banner_rect.right() - m.space_md, banner_rect.bottom() - m.space_xs),
    );
    let mut clicked_idx: Option<usize> = None;

    ui.scope_builder(egui::UiBuilder::new().max_rect(inner).layout(egui::Layout::top_down(egui::Align::LEFT)), |ui| {
        ui.set_clip_rect(banner_rect);
        ui.spacing_mut().item_spacing = vec2(m.space_xs, m.space_xs);

        if stacked {
            ui.horizontal(|row| {
                row.spacing_mut().item_spacing.x = m.space_xs;
                if let Some(badge) = spec.badge {
                    let _ = status_badge(row, tokens, badge);
                }
                let lbl_resp = row.add_sized(
                    [text_wrap_w, text_h],
                    egui::Label::new(
                        RichText::new(spec.message).size(m.font_ui_body_pt).line_height(Some(m.line_height_ui_body_pt)).color(spec.text_color),
                    )
                    .wrap()
                    .selectable(true),
                );
                let lbl_resp = show_tooltip(&lbl_resp, tokens, TooltipSpec::new(spec.message));
                meta.record_response(
                    row,
                    &lbl_resp,
                    FrameInspectEntryInput {
                        widget_id: spec.msg_widget_id,
                        role: spec.msg_role,
                        label: spec.message,
                        command_id: spec.msg_command_id,
                        value: spec.msg_value.clone(),
                        enabled: spec.msg_enabled,
                        disabled_reason: (!spec.msg_enabled).then_some("modal dialog is active"),
                        z_layer: ZLayer::Workspace,
                        ellipsized: false,
                        full_label: None,
                    },
                );
            });
            ui.horizontal_wrapped(|btns| {
                btns.spacing_mut().item_spacing = vec2(m.space_xs, m.space_xs);
                for (idx, act) in spec.actions.iter().enumerate() {
                    if render_banner_secondary_btn(btns, tokens, meta, BannerActionButton { ..*act }) {
                        clicked_idx = Some(idx);
                    }
                }
            });
        } else {
            ui.horizontal_centered(|row| {
                row.spacing_mut().item_spacing.x = m.space_xs;
                if let Some(badge) = spec.badge {
                    let _ = status_badge(row, tokens, badge);
                }
                let lbl_resp = row.add_sized(
                    [text_wrap_w, text_h],
                    egui::Label::new(
                        RichText::new(spec.message).size(m.font_ui_body_pt).line_height(Some(m.line_height_ui_body_pt)).color(spec.text_color),
                    )
                    .wrap()
                    .selectable(true),
                );
                let lbl_resp = show_tooltip(&lbl_resp, tokens, TooltipSpec::new(spec.message));
                meta.record_response(
                    row,
                    &lbl_resp,
                    FrameInspectEntryInput {
                        widget_id: spec.msg_widget_id,
                        role: spec.msg_role,
                        label: spec.message,
                        command_id: spec.msg_command_id,
                        value: spec.msg_value.clone(),
                        enabled: spec.msg_enabled,
                        disabled_reason: (!spec.msg_enabled).then_some("modal dialog is active"),
                        z_layer: ZLayer::Workspace,
                        ellipsized: false,
                        full_label: None,
                    },
                );
                row.with_layout(egui::Layout::right_to_left(egui::Align::Center), |btns| {
                    btns.spacing_mut().item_spacing.x = m.space_xs;
                    for (idx, act) in spec.actions.iter().enumerate().rev() {
                        if render_banner_secondary_btn(btns, tokens, meta, BannerActionButton { ..*act }) {
                            clicked_idx = Some(idx);
                        }
                    }
                });
            });
        }
    });

    (banner_rect, clicked_idx)
}

pub(super) fn render_standalone_nl_diagnostic_banner(
    ui: &mut egui::Ui,
    rcx: &mut ShellRenderCtx<'_>,
    rs: &ResultSheet,
    banner: &AssumptionDiagnosticBanner,
    state: &mut ResultsViewEguiState,
    enabled: bool,
) {
    let app = rcx.app;
    let tokens = rcx.tokens;
    let locale = app.locale.as_str();
    let is_warn = matches!(banner.severity, curvebook_doc::ChecklistStatus::Violated | curvebook_doc::ChecklistStatus::Warn);
    let fill = if is_warn { tokens.warning_bg } else { tokens.active_bg };
    let border = if is_warn { tokens.warning } else { tokens.accent };

    let constraints_lbl = tr_or_fallback(locale, "results.banner.constraints", "Constraints");
    let compare_lbl = tr_or_fallback(locale, "results.banner.compare_horizontal", "Compare vs. Horizontal Line");
    let why_lbl = tr_or_fallback(locale, "results.banner.why", "Why?");
    let dismiss_lbl = tr_or_fallback(locale, "results.banner.dismiss", "Dismiss");
    let disabled_reason = (!enabled).then_some("modal dialog is active");

    let cmp_open = state.compare_horizontal_open_sheet.as_ref() == Some(&rs.id);
    let why_open = state.standalone_banner_why_open.as_ref() == Some(&rs.id);
    let actions = [
        BannerActionButton {
            widget_id: "result.diagnostic_banner.constraints",
            label: constraints_lbl,
            command_id: Some("ui.editParams.open"),
            selected: false,
            enabled,
            disabled_reason,
        },
        BannerActionButton {
            widget_id: "result.diagnostic_banner.compare_horizontal",
            label: compare_lbl,
            command_id: None,
            selected: cmp_open,
            enabled,
            disabled_reason,
        },
        BannerActionButton {
            widget_id: "result.diagnostic_banner.why",
            label: why_lbl,
            command_id: None,
            selected: why_open,
            enabled,
            disabled_reason,
        },
        BannerActionButton {
            widget_id: "result.diagnostic_banner.dismiss",
            label: dismiss_lbl,
            command_id: None,
            selected: false,
            enabled,
            disabled_reason,
        },
    ];

    let (banner_rect, clicked) = render_wrapped_banner(
        ui,
        tokens,
        rcx.meta,
        WrappedBannerSpec {
            fill,
            border,
            text_color: tokens.text_strong,
            message: &banner.summary,
            msg_widget_id: "result.diagnostic_banner",
            msg_role: "status",
            msg_command_id: Some("ui.result.inspectDiagnostics"),
            msg_value: None,
            msg_enabled: enabled,
            badge: None,
            actions: &actions,
        },
    );

    match clicked {
        Some(0) => {
            rcx.intents.push_ui("ui.editParams.open", json!({ "sheet_id": rs.id.as_str(), "tab": "constraints" }));
        }
        Some(1) => {
            state.standalone_banner_why_open = None;
            trigger_horizontal_line_comparison(app.document(), app.mutation_seq(), &rs.id, state, locale);
        }
        Some(2) => {
            state.compare_horizontal_open_sheet = None;
            state.standalone_banner_why_open = if why_open { None } else { Some(rs.id.clone()) };
        }
        Some(3) => {
            let banner_key = crate::egui_shell::center_stage::result_diagnostic_banner_key(banner);
            state.standalone_dismissed_banners.insert((rs.id.clone(), banner_key.clone()));
            if state.standalone_banner_why_open.as_ref() == Some(&rs.id) {
                state.standalone_banner_why_open = None;
            }
            if state.compare_horizontal_open_sheet.as_ref() == Some(&rs.id) {
                state.compare_horizontal_open_sheet = None;
            }
            rcx.intents.push(UiIntent::DismissDiagnosticBanner { sheet_id: rs.id.clone(), key: banner_key });
        }
        _ => {}
    }

    if enabled && state.standalone_banner_why_open.as_ref() == Some(&rs.id) && !banner.limitation_note.is_empty() {
        let pop_w = (banner_rect.width() - 16.0).clamp_or_lo(200.0, PROSE_MAX_WIDTH_PT);
        if crate::egui_shell::ui_kit::show_why_explanation_popup(
            ui.ctx(),
            tokens,
            rcx.meta,
            crate::egui_shell::ui_kit::WhyPopupSpec {
                area_id: Id::unique(("results_standalone_why", rs.id.as_str())),
                close_widget_id: "result.diagnostic_banner.why_close",
                pos: pos2(banner_rect.left() + 8.0, banner_rect.bottom() + 2.0),
                width: pop_w,
                summary: &banner.summary,
                detail: &banner.limitation_note,
                border_color: border,
                copy_label: tr(tokens.locale, "results.methods_copy"),
                close_tooltip: tr_or_fallback(tokens.locale, "btn.close", "Close"),
                order: egui::Order::Middle,
            },
        ) {
            state.standalone_banner_why_open = None;
        }
    }
    render_horizontal_line_comparison_popup(ui, tokens, banner_rect, (false, enabled), &rs.id, state, rcx.meta);
}

pub(super) fn render_imported_result_banner(
    ui: &mut egui::Ui,
    rs: &ResultSheet,
    tokens: &Tokens,
    enabled: bool,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let is_stale = matches!(rs.status, ResultStatus::ImportedStale);
    let accent = if is_stale { tokens.stale } else { tokens.link_blue };
    let fill = if is_stale { tokens.stale_bg } else { tokens.surface_recessed };

    let prefix = tr_or_fallback(tokens.locale, "results.imported.banner_prefix", "Read-only imported result");
    let not_computed = tr_or_fallback(tokens.locale, "results.imported.not_computed", "not computed by CurveBook");
    let stale_suffix = tr_or_fallback(tokens.locale, "results.imported.stale_suffix", "stale: upstream data changed");
    let msg = match &rs.provenance {
        curvebook_doc::ResultProvenance::Imported { source_format, original_kind_label, .. } => {
            if is_stale {
                format!("{prefix} ({source_format}: {original_kind_label}) — {stale_suffix}.")
            } else {
                format!("{prefix} ({source_format}: {original_kind_label}; {not_computed}).")
            }
        }
        curvebook_doc::ResultProvenance::Computed => format!("{prefix} ({not_computed})."),
    };

    let btn_lbl = tr_or_fallback(tokens.locale, "results.imported.rerun_analysis", "Re-run as a CurveBook analysis");
    let actions = [BannerActionButton {
        widget_id: "result.imported.rerun_analysis",
        label: btn_lbl,
        command_id: Some("ui.analyze.open"),
        selected: false,
        enabled,
        disabled_reason: (!enabled).then_some("modal dialog is active"),
    }];
    let badge = is_stale.then(|| StatusBadgeSpec::new("Stale", StatusBadgeTone::Stale).with_cue(StatusBadgeCue::Dot));
    let (_, clicked) = render_wrapped_banner(
        ui,
        tokens,
        meta,
        WrappedBannerSpec {
            fill,
            border: accent,
            text_color: tokens.text_strong,
            message: &msg,
            msg_widget_id: "result.imported_banner",
            msg_role: "label",
            msg_command_id: None,
            msg_value: None,
            msg_enabled: true,
            badge,
            actions: &actions,
        },
    );
    if clicked == Some(0) {
        let params = match rs.analysis.source_sheet_id.as_ref() {
            Some(src) => json!({ "sheet_id": src.as_str() }),
            None => json!({}),
        };
        intents.push_ui("ui.analyze.open", params);
    }
}

pub(super) fn render_ambiguity_callout(
    ui: &mut egui::Ui,
    rcx: &mut ShellRenderCtx<'_>,
    rs: &ResultSheet,
    dismiss_key: &str,
    state: &mut ResultsViewEguiState,
    enabled: bool,
) {
    let locale = rcx.app.locale.as_str();
    let tokens = rcx.tokens;
    let msg = tr_or_fallback(
        locale,
        "results.banner.ambiguous_summary",
        "Ambiguous / unbounded fit: profile-likelihood bounds did not close or parameters are unstable.",
    );
    let btn_lbl = tr_or_fallback(locale, "results.banner.constraints", "Constraints");
    let dismiss_lbl = tr_or_fallback(locale, "results.banner.dismiss", "Dismiss");
    let disabled_reason = (!enabled).then_some("modal dialog is active");

    let actions = [
        BannerActionButton {
            widget_id: "result.ambiguity_callout.constraints",
            label: btn_lbl,
            command_id: Some("ui.editParams.open"),
            selected: false,
            enabled,
            disabled_reason,
        },
        BannerActionButton {
            widget_id: "result.ambiguity_callout.dismiss",
            label: dismiss_lbl,
            command_id: None,
            selected: false,
            enabled,
            disabled_reason,
        },
    ];
    let (_, clicked) = render_wrapped_banner(
        ui,
        tokens,
        rcx.meta,
        WrappedBannerSpec {
            fill: tokens.warning_bg,
            border: tokens.warning,
            text_color: tokens.text_strong,
            message: msg,
            msg_widget_id: "result.ambiguity_callout",
            msg_role: "label",
            msg_command_id: None,
            msg_value: None,
            msg_enabled: true,
            badge: None,
            actions: &actions,
        },
    );
    match clicked {
        Some(0) => {
            rcx.intents.push_ui("ui.editParams.open", json!({ "sheet_id": rs.id.as_str(), "tab": "constraints" }));
        }
        Some(1) => {
            state.standalone_dismissed_banners.insert((rs.id.clone(), dismiss_key.to_owned()));
            rcx.intents.push(UiIntent::DismissDiagnosticBanner { sheet_id: rs.id.clone(), key: dismiss_key.to_owned() });
        }
        _ => {}
    }
}

pub(super) fn render_frozen_result_banner(
    ui: &mut egui::Ui,
    rs: &ResultSheet,
    tokens: &Tokens,
    enabled: bool,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    if !rs.frozen || rs.is_imported() {
        return;
    }
    let is_stale = matches!(rs.status, ResultStatus::FrozenStale);
    let accent = if is_stale { tokens.stale } else { tokens.border };
    let fill = if is_stale { tokens.stale_bg } else { tokens.surface_recessed };
    let msg = if is_stale {
        "Frozen snapshot — upstream data changed. Unfreeze to recalculate."
    } else {
        "Frozen snapshot — automatic recalculation is paused."
    };
    let badge = if is_stale {
        StatusBadgeSpec::new("Stale", StatusBadgeTone::Stale).with_cue(StatusBadgeCue::Dot)
    } else {
        StatusBadgeSpec::new(tr(tokens.locale, "nav.frozen_badge"), StatusBadgeTone::Neutral).with_cue(StatusBadgeCue::Dot)
    };
    let unfreeze_lbl = tr(tokens.locale, "toolbar.unfreeze");
    let actions = [BannerActionButton {
        widget_id: "result.frozen.unfreeze",
        label: unfreeze_lbl,
        command_id: Some("sheet.unfreeze"),
        selected: false,
        enabled,
        disabled_reason: (!enabled).then_some("modal dialog is active"),
    }];
    let (_, clicked) = render_wrapped_banner(
        ui,
        tokens,
        meta,
        WrappedBannerSpec {
            fill,
            border: accent,
            text_color: tokens.text_strong,
            message: msg,
            msg_widget_id: "result.frozen_banner",
            msg_role: "status",
            msg_command_id: None,
            msg_value: Some(json!({ "frozen": true, "stale": is_stale })),
            msg_enabled: true,
            badge: Some(badge),
            actions: &actions,
        },
    );
    if clicked == Some(0) {
        intents.push_engine("sheet.unfreeze", json!({ "sheet_id": rs.id.as_str() }));
    }
}

pub(super) fn render_failed_result_banner(
    ui: &mut egui::Ui,
    rs: &ResultSheet,
    tokens: &Tokens,
    enabled: bool,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let ResultStatus::Failed { code, message } = &rs.status else {
        return;
    };
    let failed_prefix = tr(tokens.locale, "results.analysis_failed");
    let fail_msg = format!("{failed_prefix} ({}): {message}", code.as_str());
    let edit_lbl = tr(tokens.locale, "results.edit_params");
    let copy_lbl = tr(tokens.locale, "results.methods_copy");
    let is_imported = rs.is_imported();
    let edit_enabled = enabled && !is_imported;
    let edit_disabled = if !enabled {
        Some("modal dialog is active")
    } else if is_imported {
        Some("Imported result snapshots cannot be edited.")
    } else {
        None
    };
    let actions = [
        BannerActionButton {
            widget_id: "result.failed.copy",
            label: copy_lbl,
            command_id: None,
            selected: false,
            enabled,
            disabled_reason: (!enabled).then_some("modal dialog is active"),
        },
        BannerActionButton {
            widget_id: "result.failed.edit_params",
            label: edit_lbl,
            command_id: Some("ui.editParams.open"),
            selected: false,
            enabled: edit_enabled,
            disabled_reason: edit_disabled,
        },
    ];
    let badge = StatusBadgeSpec::new("Error", StatusBadgeTone::Error).with_cue(StatusBadgeCue::Icon(crate::egui_shell::icons::IconId::XCircle));
    let (_, clicked) = render_wrapped_banner(
        ui,
        tokens,
        meta,
        WrappedBannerSpec {
            fill: tokens.error_bg,
            border: tokens.error,
            text_color: tokens.error,
            message: &fail_msg,
            msg_widget_id: "result.failed_banner",
            msg_role: "status",
            msg_command_id: None,
            msg_value: Some(json!(&fail_msg)),
            msg_enabled: true,
            badge: Some(badge),
            actions: &actions,
        },
    );
    match clicked {
        Some(0) => ui.ctx().copy_text(fail_msg),
        Some(1) => intents.push_ui("ui.editParams.open", json!({ "sheet_id": rs.id.as_str() })),
        _ => {}
    }
}

pub(super) fn render_empty_or_failed_result_body(
    ui: &mut egui::Ui,
    rs: &ResultSheet,
    tokens: &Tokens,
    enabled: bool,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    ui.add_space(tokens.metrics.space_lg);
    ui.horizontal_wrapped(|ui| {
        ui.add_space(tokens.metrics.space_lg);
        match &rs.status {
            ResultStatus::Failed { code, message } => {
                let failed_prefix = tr(tokens.locale, "results.analysis_failed");
                let fail_msg = format!("{failed_prefix} ({}): {message}", code.as_str());
                let lbl = ui.add(egui::Label::new(RichText::new(&fail_msg).color(tokens.link_red)).wrap().selectable(true));
                meta.record_response(
                    ui,
                    &lbl,
                    FrameInspectEntryInput {
                        widget_id: "result.failed.message",
                        role: "status",
                        label: &fail_msg,
                        command_id: None,
                        value: Some(json!(&fail_msg)),
                        enabled: true,
                        disabled_reason: None,
                        z_layer: ZLayer::Workspace,
                        ellipsized: false,
                        full_label: None,
                    },
                );
                let copy_lbl = tr(tokens.locale, "results.methods_copy");
                if render_banner_secondary_btn(
                    ui,
                    tokens,
                    meta,
                    BannerActionButton {
                        widget_id: "result.failed.copy",
                        label: copy_lbl,
                        command_id: None,
                        selected: false,
                        enabled,
                        disabled_reason: (!enabled).then_some("modal dialog is active"),
                    },
                ) {
                    ui.ctx().copy_text(fail_msg.clone());
                }
                let edit_lbl = tr(tokens.locale, "results.edit_params");
                let is_imported = rs.is_imported();
                let edit_enabled = enabled && !is_imported;
                let edit_disabled = if !enabled {
                    Some("modal dialog is active")
                } else if is_imported {
                    Some("Imported result snapshots cannot be edited.")
                } else {
                    None
                };
                if render_banner_secondary_btn(
                    ui,
                    tokens,
                    meta,
                    BannerActionButton {
                        widget_id: "result.failed.edit_params",
                        label: edit_lbl,
                        command_id: Some("ui.editParams.open"),
                        selected: false,
                        enabled: edit_enabled,
                        disabled_reason: edit_disabled,
                    },
                ) {
                    intents.push_ui("ui.editParams.open", json!({ "sheet_id": rs.id.as_str() }));
                }
            }
            ResultStatus::Dirty => {
                ui.colored_label(tokens.text_muted, tr_or_fallback(tokens.locale, "w6.view.results.status_pending", "Status: Recalculation pending"));
            }
            ResultStatus::UpToDate => {
                ui.colored_label(tokens.text_muted, tr(tokens.locale, "results.no_tabular_output"));
            }
            ResultStatus::Imported => {
                ui.colored_label(
                    tokens.text_muted,
                    tr_or_fallback(tokens.locale, "results.imported.empty_body", "Imported result snapshot (no tabular output stored)."),
                );
            }
            ResultStatus::ImportedStale => {
                ui.horizontal_wrapped(|ui| {
                    let _ = status_badge(ui, tokens, StatusBadgeSpec::new("Stale", StatusBadgeTone::Stale).with_cue(StatusBadgeCue::Dot));
                    ui.colored_label(
                        tokens.stale,
                        tr_or_fallback(
                            tokens.locale,
                            "results.imported.empty_stale_body",
                            "Imported result snapshot is stale (upstream data changed; no tabular output stored).",
                        ),
                    );
                });
            }
            ResultStatus::FrozenStale => {
                ui.horizontal_wrapped(|ui| {
                    let _ = status_badge(ui, tokens, StatusBadgeSpec::new("Stale", StatusBadgeTone::Stale).with_cue(StatusBadgeCue::Dot));
                    ui.colored_label(tokens.stale, "Frozen result snapshot is stale (upstream data changed; unfreeze to recalculate).");
                });
            }
        }
    });
}
