//! Anchored compact popover for **Check Before Export** (`ui.canvas.preflight`).

use curvebook_math::SafeClamp;
use egui::{CornerRadius, Id, Pos2, Rect, Stroke, Vec2};
use serde_json::json;

use crate::egui_shell::icons::{ICON_TEXT_PT, IconId, IconWeight, paint_icon_at};
use crate::egui_shell::ui_kit::{
    ButtonSpec, ButtonWidth, StatusBadgeSpec, StatusBadgeTone, apply_muted_scroll_visuals, capture_popover_opener, clear_popover_opener,
    consume_key_if_ctx, float_edge_color, paint_hline_snapped, paint_scroll_overflow_cue, restore_popover_opener, secondary_button,
    show_elevated_frame, status_badge,
};
use crate::egui_shell::{FrameInspectMeta, FrameInspectNodeMeta, PendingUiIntents};
use crate::inspect::ZLayer;
use crate::tr;

use super::{Tier1PopupsInput, TopChromeEguiState, modal_reason};

#[derive(Clone, Copy, Debug)]
struct SavedPreflightLifecycle {
    opened_pass: u64,
    last_seen_pass: u64,
}

pub(super) fn render_preflight_popover(
    ctx: &egui::Context,
    input: &Tier1PopupsInput<'_>,
    state: &mut TopChromeEguiState,
    anchor: Rect,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    const TARGET_POPUP_W: f32 = 320.0;
    const MAX_ISSUES_H: f32 = 220.0;

    let tokens = input.tokens;
    let m = tokens.metrics;
    let locale = tokens.locale;
    let area_id = Id::unique("egui_shell.toolbar.preflight_popover");
    let header_title = tr(locale, "menu.file.check_before_export");
    let issues = &input.app.canvas_dialogs.preflight_issues;
    let passed = issues.is_empty();
    let has_error = issues.iter().any(|issue| issue.severity.eq_ignore_ascii_case("error"));

    capture_popover_opener(ctx, area_id, None);
    let pass_nr = ctx.cumulative_pass_nr();
    let lifecycle_key = area_id.with("lifecycle");
    let opened_pass = ctx.data_mut(|d| {
        let prev = d.get_temp::<SavedPreflightLifecycle>(lifecycle_key).filter(|s| pass_nr.saturating_sub(s.last_seen_pass) <= 2);
        let opened_pass = prev.map_or(pass_nr, |s| s.opened_pass);
        d.insert_temp(lifecycle_key, SavedPreflightLifecycle { opened_pass, last_seen_pass: pass_nr });
        opened_pass
    });

    let screen = ctx.content_rect();
    #[allow(clippy::cast_possible_truncation)]
    let pad_i8 = m.space_lg as i8;
    let pad_f = f32::from(pad_i8);
    let popup_w = TARGET_POPUP_W.min((screen.width() - m.space_xl).max(220.0));
    let inner_w = (popup_w - pad_f * 2.0).max(180.0);
    let est_popup_h = if passed { 132.0_f32 } else { (140.0 + (issues.len() as f32) * 34.0).min(120.0 + MAX_ISSUES_H) };

    let min_x = screen.left() + m.space_xs;
    let max_x = (screen.right() - popup_w - m.space_xs).max(min_x);
    let desired_x = if anchor.center().x > screen.center().x {
        (anchor.right() - popup_w).clamp_or_lo(min_x, max_x)
    } else {
        anchor.left().clamp_or_lo(min_x, max_x)
    };
    let below_y = anchor.bottom() + m.space_xs;
    let above_y = anchor.top() - m.space_xs - est_popup_h;
    let min_y = screen.top() + m.space_xs;
    let max_y = (screen.bottom() - est_popup_h - m.space_xs).max(min_y);
    let desired_y =
        if below_y + est_popup_h <= screen.bottom() - m.space_xs || above_y < min_y { below_y.clamp_or_lo(min_y, max_y) } else { above_y };

    let mut export_clicked = false;
    let badge_text = if passed {
        String::from("Passed")
    } else if issues.len() == 1 {
        String::from("1 issue")
    } else {
        format!("{} issues", issues.len())
    };
    let badge_tone = if passed {
        StatusBadgeTone::Provenance
    } else if has_error {
        StatusBadgeTone::Error
    } else {
        StatusBadgeTone::Warning
    };

    // popup-size-exempt: fixed-width export preflight diagnostic popover with explicit set_width and ScrollArea max_height
    let area_resp = egui::Area::new(area_id)
        .fixed_pos(Pos2::new(desired_x.round(), desired_y.round()))
        .default_size(Vec2::new(popup_w, est_popup_h))
        .order(egui::Order::Foreground)
        .fade_in(false)
        .show(ctx, |area_ui| {
            show_elevated_frame(
                area_ui,
                tokens,
                egui::Margin::same(pad_i8),
                CornerRadius::same(m.radius_md),
                float_edge_color(tokens),
                tokens.elevation_float,
                |ui| {
                    ui.set_width(inner_w);
                    ui.set_max_width(inner_w);
                    ui.spacing_mut().item_spacing.y = m.space_md;

                    // Header: title on left, status badge on right.
                    ui.horizontal(|hdr| {
                        hdr.label(
                            egui::RichText::new(header_title)
                                .font(crate::egui_shell::fonts::section_heading_font_id(hdr.ctx(), tokens))
                                .color(tokens.text_strong),
                        );
                        hdr.with_layout(egui::Layout::right_to_left(egui::Align::Center), |right| {
                            let _ = status_badge(right, tokens, StatusBadgeSpec::new(&badge_text, badge_tone));
                        });
                    });

                    // Body: pass confirmation or scrollable list of issues.
                    if passed {
                        ui.horizontal(|row| {
                            row.spacing_mut().item_spacing.x = m.space_md;
                            let (icon_rect, _) = row.allocate_exact_size(Vec2::splat(ICON_TEXT_PT + 2.0), egui::Sense::hover());
                            paint_icon_at(
                                row.painter(),
                                icon_rect.center(),
                                ICON_TEXT_PT,
                                IconId::CheckCircle,
                                IconWeight::Regular,
                                tokens.link_green,
                            );
                            row.add(
                                egui::Label::new(
                                    egui::RichText::new("Ready to export — no typography, stroke, or bounds issues found.")
                                        .size(m.font_ui_body_pt)
                                        .line_height(Some(m.line_height_ui_body_pt))
                                        .color(tokens.text_primary),
                                )
                                .wrap(),
                            );
                        });
                    } else {
                        let saved_scroll = apply_muted_scroll_visuals(ui, tokens);
                        let scroll_out = egui::ScrollArea::vertical()
                            .id_salt(area_id.with("issues_scroll"))
                            .max_height(MAX_ISSUES_H)
                            .auto_shrink([false, true])
                            .show(ui, |list_ui| {
                                saved_scroll.restore(list_ui);
                                list_ui.set_width(inner_w);
                                list_ui.spacing_mut().item_spacing.y = m.space_sm;
                                for issue in issues {
                                    let is_err = issue.severity.eq_ignore_ascii_case("error");
                                    let dot_color = if is_err { tokens.error } else { tokens.warning };
                                    list_ui.horizontal(|row| {
                                        row.spacing_mut().item_spacing.x = m.space_md;
                                        let (dot_rect, _) = row.allocate_exact_size(Vec2::new(10.0, m.line_height_ui_body_pt), egui::Sense::hover());
                                        row.painter().circle_filled(dot_rect.center(), 3.5, dot_color);
                                        row.add(
                                            egui::Label::new(
                                                egui::RichText::new(issue.message.as_str())
                                                    .size(m.font_ui_body_pt)
                                                    .line_height(Some(m.line_height_ui_body_pt))
                                                    .color(tokens.text_primary),
                                            )
                                            .wrap(),
                                        );
                                    });
                                }
                            });
                        saved_scroll.restore(ui);
                        paint_scroll_overflow_cue(ui, tokens, scroll_out.inner_rect, scroll_out.content_size, scroll_out.state.clamped_offset());
                    }

                    // Footer: hairline divider + right-aligned Export Figure… action.
                    let (div_rect, _) = ui.allocate_exact_size(Vec2::new(inner_w, 1.0), egui::Sense::hover());
                    paint_hline_snapped(
                        ui.painter(),
                        div_rect.left(),
                        div_rect.right(),
                        div_rect.center().y,
                        Stroke::new(m.stroke_thin_pt, tokens.divider),
                    );

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ftr| {
                        let (_, clicked) = secondary_button(
                            ftr,
                            tokens,
                            Some(meta),
                            ButtonSpec {
                                widget_id: "toolbar.preflight.export_figure",
                                command_id: Some("ui.export.figure.open"),
                                enabled: input.enabled,
                                disabled_reason: modal_reason(input.enabled),
                                width: ButtonWidth::FitText { min_w: 112.0, max_w: inner_w, pad_x: m.space_lg },
                                height: m.min_toolbar_target_pt,
                                font_size: m.font_ui_body_pt,
                                z_layer: ZLayer::DropdownMenu,
                                ..ButtonSpec::new("Export Figure…")
                            },
                        );
                        if clicked {
                            export_clicked = true;
                        }
                    });
                },
            );
        });

    let popup_rect = area_resp.response.rect;
    let ak_lbl = header_title.to_owned();
    area_resp.response.widget_info(move || egui::WidgetInfo::labeled(egui::Role::Group, true, ak_lbl.clone()));
    let clipped_rect = if meta.viewport_rect.is_positive() { meta.viewport_rect.intersect(popup_rect) } else { popup_rect };
    meta.record(FrameInspectNodeMeta {
        egui_id: area_resp.response.id,
        accesskit_id: area_resp.response.id.accesskit_id(),
        widget_id: String::from("popup.toolbar.preflight"),
        role: String::from("group"),
        label: header_title.to_owned(),
        command_id: None,
        value: Some(json!({
            "passed": passed,
            "issue_count": issues.len(),
            "issues": issues.iter().map(|i| i.message.as_str()).collect::<Vec<_>>(),
        })),
        enabled: true,
        disabled_reason: None,
        unclipped_rect: popup_rect,
        clipped_rect,
        z_layer: ZLayer::DropdownMenu,
        ellipsized: false,
        full_label: None,
        action_rank: None,
    });

    let esc_pressed = consume_key_if_ctx(ctx, true, egui::Modifiers::NONE, egui::Key::Escape);
    let clicked_outside = pass_nr > opened_pass
        && ctx.input(|i| {
            i.pointer.any_click()
                && i.pointer.latest_pos().or_else(|| i.pointer.interact_pos()).is_some_and(|p| !popup_rect.contains(p) && !anchor.contains(p))
        });

    if export_clicked {
        ctx.data_mut(|d| d.remove::<SavedPreflightLifecycle>(lifecycle_key));
        clear_popover_opener(ctx, area_id);
        state.preflight_popover_open = false;
        state.preflight_sheet_id = None;
        intents.push_ui("ui.export.figure.open", json!({}));
    } else if !input.enabled {
        ctx.data_mut(|d| d.remove::<SavedPreflightLifecycle>(lifecycle_key));
        clear_popover_opener(ctx, area_id);
        state.preflight_popover_open = false;
        state.preflight_sheet_id = None;
    } else if esc_pressed {
        ctx.data_mut(|d| d.remove::<SavedPreflightLifecycle>(lifecycle_key));
        let _ = restore_popover_opener(ctx, area_id);
        state.preflight_popover_open = false;
        state.preflight_sheet_id = None;
    } else if clicked_outside {
        ctx.data_mut(|d| d.remove::<SavedPreflightLifecycle>(lifecycle_key));
        clear_popover_opener(ctx, area_id);
        state.preflight_popover_open = false;
        state.preflight_sheet_id = None;
    }
}
