//! Unified linked-region provenance strip and read-only guard popover for all 8 data grid archetypes.

use curvebook_doc::{LinkSource, LinkedDataRegion};
use egui::{Align, CornerRadius, FontId, Id, Key, Modifiers, Rect, Sense, Stroke, StrokeKind, Ui, UiBuilder, WidgetInfo, pos2, vec2};
use serde_json::json;

use crate::grid_view::grid_tr;
use crate::inspect::ZLayer;
use crate::tr;

use super::super::FrameInspectEntryInput;
use super::super::icons::{ICON_INLINE_PT, IconId, IconWeight, paint_icon};
use super::super::tokens::Tokens;
use super::super::ui_kit::{
    ButtonSpec, LinkButtonSpec, ModalFrameCtx, ModalShellSpec, TooltipMode, TooltipSpec, link_button, primary_button, restore_modal_opener_focus,
    restore_modal_opener_focus_on_dismiss, secondary_button, show_modal_shell,
};
use super::shared::{
    CellTextStyle, LinkedRegionIssue, MultiGridCtx, MultiGridFrameState, is_linked_region_broken, linked_region_issue, paint_broken_link_glyph,
    record_meta_if_enabled, render_ellipsized_text,
};
use super::{ColumnGridEguiState, LinkedRegionPopover};

/// Provenance foreground/border/dot token for linked-data regions (`V2.6`, closes D1).
///
/// Live regions always use `link_green` and broken regions always use `link_red`, never
/// `link_blue` (which equals `accent` / `focus_ring`).
const fn provenance_color(broken: bool, tokens: &Tokens) -> egui::Color32 {
    if broken { tokens.link_red } else { tokens.link_green }
}

/// Provenance tint fill for linked-data chips (`V2.6`, `V2.8`).
const fn provenance_fill(broken: bool, hovered: bool, tokens: &Tokens) -> egui::Color32 {
    if hovered {
        tokens.hover_bg
    } else if broken {
        tokens.error_bg
    } else {
        tokens.provenance_bg
    }
}

pub(super) fn open_link_popover(state: &mut ColumnGridEguiState, reg: &LinkedDataRegion, locale: &str) {
    let prompt = if reg.provenance_summary.starts_with("[Conflict] ") {
        "Refresh blocked by conflicting target cells or headers. Unlink to edit."
    } else if reg.provenance_summary.starts_with("[Stale] ") {
        "Cached values retained (refresh blocked or workbook has uncached formulas). Refresh, relink, or unlink to edit."
    } else if reg.provenance_summary.starts_with("[Unavailable] ") {
        "Upstream source is unavailable or failed. Relink, go to source, or unlink to edit."
    } else if reg.spec.source.is_external() {
        "Linked to an external file. Refresh, relink, or unlink to edit."
    } else {
        grid_tr(locale, "w5.grid_core.linked_read_only_prompt", "Linked region is read-only. Go to source or unlink to edit.")
    };
    let msg = if reg.provenance_summary.is_empty() { prompt.to_owned() } else { format!("{}\n{}", reg.provenance_summary, prompt) };
    state.active_link_popover =
        Some(LinkedRegionPopover { region_id: reg.id.clone(), upstream_sheet_id: reg.spec.source.upstream_sheet_id().cloned(), message: msg });
}

pub(super) fn render_link_provenance_strip(ui: &mut Ui, mctx: &MultiGridCtx<'_>, fstate: &mut MultiGridFrameState<'_>, strip_rect: Rect) {
    let tokens = mctx.tokens;
    let blocked = mctx.blocked;
    ui.scope_builder(UiBuilder::new().max_rect(strip_rect), |ui| {
        ui.set_clip_rect(strip_rect);
        ui.painter().rect_filled(strip_rect, CornerRadius::ZERO, tokens.panel_bg);
        ui.painter().rect_stroke(strip_rect, CornerRadius::ZERO, Stroke::new(1.0, tokens.border), StrokeKind::Inside);

        let badge_lbl = grid_tr(mctx.locale, "w5.grid_core.linked_badge", "Linked");
        let mut cursor_x = strip_rect.left() + 6.0;
        for (idx, reg) in mctx.ds.linked_regions.iter().enumerate() {
            let rem = strip_rect.right() - cursor_x;
            if rem < 72.0 {
                break;
            }
            let chip_w = 240.0_f32.min((rem - 6.0).max(0.0));
            let chip_rect = Rect::from_min_size(pos2(cursor_x, strip_rect.top() + 3.0), vec2(chip_w, (strip_rect.height() - 6.0).max(16.0)));
            let issue = linked_region_issue(mctx.app.document(), reg);
            let broken = issue.is_some();
            let external_stale = reg.spec.source.is_external()
                && (reg.provenance_summary.starts_with("[Stale] ")
                    || !crate::egui_shell::app_modals::is_external_link_authorized(mctx.app, &reg.spec.source));
            let color = if broken {
                provenance_color(true, tokens)
            } else if external_stale {
                tokens.stale
            } else {
                provenance_color(false, tokens)
            };
            let clean_summary = reg
                .provenance_summary
                .strip_prefix("[Conflict] ")
                .or_else(|| reg.provenance_summary.strip_prefix("[Unavailable] "))
                .or_else(|| reg.provenance_summary.strip_prefix("[Stale] "))
                .unwrap_or(reg.provenance_summary.as_str());
            let concise_source = match &reg.spec.source {
                LinkSource::ExternalXlsx { path, target, .. } => {
                    let fname = std::path::Path::new(path).file_name().and_then(|n| n.to_str()).unwrap_or(path);
                    format!("{fname} · {}", target.display_label())
                }
                _ => clean_summary.to_owned(),
            };
            let raw_label = if concise_source.is_empty() { format!("{badge_lbl} #{}", idx + 1) } else { format!("{badge_lbl}: {concise_source}") };
            let label = match issue {
                Some(LinkedRegionIssue::Conflict) => format!("Conflict {raw_label}"),
                Some(LinkedRegionIssue::Broken) => format!("Broken {raw_label}"),
                None => raw_label,
            };
            let wid = format!("grid.link_badge.{idx}");
            let sense = if blocked { Sense::hover() } else { Sense::click() };
            let resp = ui.interact(chip_rect, ui.make_persistent_id((&wid, mctx.ds.id.as_str())), sense);
            let fill = provenance_fill(broken, resp.hovered() && !blocked, tokens);
            ui.painter().rect_filled(chip_rect, CornerRadius::same(tokens.metrics.radius_sm), fill);
            let stroke = Stroke::new(tokens.metrics.stroke_thin_pt, color);
            let text_rect = if broken {
                crate::egui_shell::ui_kit::paint_dashed_rect_stroke(ui.painter(), chip_rect, stroke);
                let glyph_r = Rect::from_min_size(pos2(chip_rect.left() + 4.0, chip_rect.center().y - 6.0), vec2(12.0, 12.0));
                paint_broken_link_glyph(ui.painter(), glyph_r, color);
                Rect::from_min_max(pos2(chip_rect.left() + 18.0, chip_rect.top()), chip_rect.max)
            } else {
                ui.painter().rect_stroke(chip_rect, CornerRadius::same(tokens.metrics.radius_sm), stroke, StrokeKind::Inside);
                ui.painter().circle_filled(pos2(chip_rect.left() + 9.0, chip_rect.center().y), 3.0, color);
                Rect::from_min_max(pos2(chip_rect.left() + 14.0, chip_rect.top()), chip_rect.max)
            };
            let (elided, _) = render_ellipsized_text(
                ui,
                text_rect,
                &label,
                CellTextStyle::plain(FontId::proportional(tokens.metrics.font_ui_small_pt), tokens.text_primary, Align::LEFT),
            );
            let acc_label = label.clone();
            resp.widget_info(move || WidgetInfo::labeled(egui::Role::Button, !blocked, acc_label.clone()));
            if elided {
                let _ = crate::egui_shell::ui_kit::show_tooltip(&resp, tokens, crate::egui_shell::ui_kit::TooltipSpec::new(&label));
            }
            if resp.clicked() && !blocked {
                open_link_popover(fstate.state, reg, mctx.locale);
                ui.ctx().request_repaint();
            }
            record_meta_if_enabled(
                ui,
                fstate.meta,
                fstate.state.record_inspect_meta,
                &resp,
                FrameInspectEntryInput {
                    widget_id: &wid,
                    role: "button",
                    label: &label,
                    command_id: None,
                    value: Some(json!({ "region_id": reg.id })),
                    enabled: !blocked,
                    disabled_reason: blocked.then_some("modal dialog is active"),
                    z_layer: ZLayer::Workspace,
                    ellipsized: elided,
                    full_label: elided.then_some(label.as_str()),
                },
            );
            cursor_x += chip_w + 6.0;
        }
    });
}

pub(super) fn render_linked_region_guard_popover(ui: &mut Ui, mctx: &MultiGridCtx<'_>, fstate: &mut MultiGridFrameState<'_>) -> bool {
    if mctx.modal_blocked {
        return false;
    }
    let Some(pop) = fstate.state.active_link_popover.clone() else {
        return false;
    };
    let ctx = ui.ctx();
    let tokens = mctx.tokens;
    let m = tokens.metrics;

    if crate::egui_shell::ui_kit::consume_key_if_ctx(ctx, true, Modifiers::NONE, Key::Escape) {
        fstate.state.active_link_popover = None;
        let _ = restore_modal_opener_focus_on_dismiss(ctx);
        ctx.request_repaint();
        return false;
    }

    let card_w = 400.0_f32.min((mctx.geom.available_rect.width() - m.space_xl).max(260.0));
    let title = grid_tr(mctx.locale, "w5.grid_core.linked_region_title", "Linked Data Region");
    let pop_region = mctx.ds.linked_regions.iter().find(|r| r.id == pop.region_id);
    let pop_broken = pop_region.is_some_and(|r| is_linked_region_broken(mctx.app.document(), r));
    let pop_is_external = pop_region.is_some_and(|r| r.spec.source.is_external());
    let pop_is_authorized = pop_region.is_some_and(|r| crate::egui_shell::app_modals::is_external_link_authorized(mctx.app, &r.spec.source));
    let pop_border = provenance_color(pop_broken, tokens);
    let card_w = (if pop_is_external { 480.0_f32 } else { card_w }).min((mctx.geom.available_rect.width() - m.space_xl).max(260.0));

    let mut spec = ModalShellSpec::new(Id::unique(("grid_link_guard_card", mctx.ds.id.as_str())), "grid.link_popover.panel", title);
    spec.min_size = vec2(card_w, 0.0);
    spec.max_size = vec2(card_w, 0.0);
    spec.use_window_frame = true;
    spec.border_override = Some(Stroke::new(m.stroke_thin_pt, pop_border));
    spec.header_bottom_space = m.space_md;
    spec.footer_separator = true;

    let mut action = (false, false, false, false, false);
    let out = show_modal_shell(
        ModalFrameCtx { ctx, tokens, meta: fstate.meta },
        spec,
        &mut action,
        |_, _, _| {},
        |body, inner_w, _h, _meta, _| {
            body.horizontal_top(|row| {
                row.spacing_mut().item_spacing.x = m.space_md;
                let (icon_rect, _) = row.allocate_exact_size(vec2(ICON_INLINE_PT, ICON_INLINE_PT), Sense::hover());
                let (icon_id, icon_tint) = if pop_broken { (IconId::LinkBreak, tokens.error) } else { (IconId::InfoCircle, tokens.warning) };
                paint_icon(row.painter(), icon_rect, icon_id, IconWeight::Regular, icon_tint);
                row.scope(|col| {
                    col.set_max_width((inner_w - ICON_INLINE_PT - m.space_md).max(120.0));
                    let text_col = if pop_broken { tokens.error } else { tokens.text_primary };
                    col.add(egui::Label::new(egui::RichText::new(&pop.message).color(text_col)).wrap());
                });
            });
        },
        |footer, meta, (goto_hit, unlink_hit, close_hit, refresh_hit, relink_hit)| {
            let wrap_footer = footer.ctx().content_rect().width() < 640.0;
            footer.with_layout(egui::Layout::right_to_left(Align::Center).with_main_wrap(wrap_footer), |row| {
                row.spacing_mut().item_spacing.x = m.space_md;
                let close_lbl = grid_tr(mctx.locale, "w5.grid_core.close", "Close");
                let mut close_spec = ButtonSpec::new(close_lbl).with_widget_id("grid.link_popover.close");
                close_spec.height = m.min_hit_target_pt;
                close_spec.z_layer = ZLayer::ModalDialog;
                let (_, c_hit) = primary_button(row, tokens, fstate.state.record_inspect_meta.then_some(&mut *meta), close_spec);
                *close_hit |= c_hit;

                let unlink_lbl = grid_tr(mctx.locale, "w5.grid_core.unlink", "Unlink");
                let mut unlink_spec = ButtonSpec::new(unlink_lbl).with_widget_id("grid.link_popover.unlink");
                unlink_spec.height = m.min_hit_target_pt;
                unlink_spec.command_id = Some("table.clearCells");
                unlink_spec.enabled = !mctx.ds.frozen;
                unlink_spec.disabled_reason = mctx.ds.frozen.then_some(tr(mctx.locale, "tooltip.disabled.sheet_frozen"));
                unlink_spec.z_layer = ZLayer::ModalDialog;
                let (_, u_hit) = secondary_button(row, tokens, fstate.state.record_inspect_meta.then_some(&mut *meta), unlink_spec);
                *unlink_hit |= u_hit;

                if pop_is_external {
                    let relink_lbl = grid_tr(mctx.locale, "w5.grid_core.relink_file", "Relink File\u{2026}");
                    let mut relink_spec = ButtonSpec::new(relink_lbl).with_widget_id("grid.link_popover.relink");
                    relink_spec.height = m.min_hit_target_pt;
                    relink_spec.command_id = Some("ui.links.relinkExternal");
                    relink_spec.enabled = !mctx.ds.frozen;
                    relink_spec.disabled_reason = mctx.ds.frozen.then_some(tr(mctx.locale, "tooltip.disabled.sheet_frozen"));
                    relink_spec.z_layer = ZLayer::ModalDialog;
                    let (_, rl_hit) = secondary_button(row, tokens, fstate.state.record_inspect_meta.then_some(&mut *meta), relink_spec);
                    *relink_hit |= rl_hit;

                    let (act_wid, act_lbl, act_cmd) = if pop_is_authorized {
                        ("grid.link_popover.refresh", grid_tr(mctx.locale, "w5.grid_core.refresh", "Refresh"), "ui.links.refreshExternal")
                    } else {
                        (
                            "grid.link_popover.authorize",
                            grid_tr(mctx.locale, "dialog.external_links.btn_authorize_refresh", "Authorize & Refresh"),
                            "ui.links.authorizeExternal",
                        )
                    };
                    let mut act_spec = ButtonSpec::new(act_lbl).with_widget_id(act_wid);
                    act_spec.height = m.min_hit_target_pt;
                    act_spec.command_id = Some(act_cmd);
                    act_spec.enabled = !mctx.ds.frozen;
                    act_spec.disabled_reason = mctx.ds.frozen.then_some(tr(mctx.locale, "tooltip.disabled.sheet_frozen"));
                    act_spec.z_layer = ZLayer::ModalDialog;
                    let (_, rf_hit) = secondary_button(row, tokens, fstate.state.record_inspect_meta.then_some(&mut *meta), act_spec);
                    *refresh_hit |= rf_hit;
                } else {
                    let goto_lbl = grid_tr(mctx.locale, "w5.grid_core.go_to_source", "Go To Source");
                    let has_upstream = pop.upstream_sheet_id.is_some();
                    let goto_resp = link_button(
                        row,
                        tokens,
                        meta,
                        LinkButtonSpec {
                            font_size: m.font_ui_body_pt,
                            command_id: Some("sheet.select"),
                            enabled: has_upstream,
                            disabled_reason: (!has_upstream).then_some(tr(mctx.locale, "w5.grid_core.external_source_disabled")),
                            tooltip: has_upstream.then(|| TooltipSpec::new(goto_lbl).with_summary(tr(mctx.locale, "w5.grid_core.go_to_source_tip"))),
                            record_in_meta: fstate.state.record_inspect_meta,
                            tooltip_mode: TooltipMode::ModalAlwaysOpen,
                            pad_x: m.space_xs,
                            ..LinkButtonSpec::new("grid.link_popover.goto", goto_lbl, ZLayer::ModalDialog)
                        },
                    );
                    *goto_hit |= goto_resp.clicked() && has_upstream;
                }
            });
        },
    );

    if let Some(backdrop_entry) = fstate.meta.find_by_widget_id("modal.backdrop") {
        let backdrop_id = backdrop_entry.egui_id;
        ctx.accesskit_node_builder(backdrop_id, |node| {
            node.set_role(egui::accesskit::Role::Region);
            node.set_label("Linked Region Guard Backdrop");
        });
    }

    let (goto_hit, unlink_hit, close_hit, refresh_hit, relink_hit) = action;
    if goto_hit && let Some(target_sid) = &pop.upstream_sheet_id {
        fstate.intents.push_engine("sheet.select", json!({ "sheet_id": target_sid.as_str(), "mode": "navigator" }));
        fstate.state.active_link_popover = None;
        let _ = restore_modal_opener_focus(ctx, None, true);
        ctx.request_repaint();
    } else if refresh_hit && !mctx.ds.frozen {
        let cmd = if pop_is_authorized { "ui.links.refreshExternal" } else { "ui.links.authorizeExternal" };
        fstate.intents.push_ui(cmd, json!({}));
        fstate.state.active_link_popover = None;
        let _ = restore_modal_opener_focus_on_dismiss(ctx);
        ctx.request_repaint();
    } else if relink_hit && !mctx.ds.frozen {
        fstate.intents.push_ui("ui.links.relinkExternal", json!({ "sheet_id": mctx.ds.id.as_str(), "region_id": pop.region_id }));
        fstate.state.active_link_popover = None;
        let _ = restore_modal_opener_focus_on_dismiss(ctx);
        ctx.request_repaint();
    } else if unlink_hit && !mctx.ds.frozen {
        fstate
            .intents
            .push_engine("table.clearCells", json!({ "sheet_id": mctx.ds.id.as_str(), "cells": [], "unlink": true, "region_id": pop.region_id }));
        fstate.state.active_link_popover = None;
        let _ = restore_modal_opener_focus_on_dismiss(ctx);
        ctx.request_repaint();
    } else if close_hit {
        fstate.state.active_link_popover = None;
        let _ = restore_modal_opener_focus_on_dismiss(ctx);
        ctx.request_repaint();
    }

    out.backdrop_clicked || out.capture.outside_click_captured
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::UiThemeMode;

    #[test]
    fn v2_6_provenance_tokens_never_collide_with_focus_ring() {
        for mode in UiThemeMode::ALL {
            let tokens = Tokens::for_mode(mode);
            let live = provenance_color(false, &tokens);
            let broken = provenance_color(true, &tokens);
            assert_eq!(live, tokens.link_green, "{mode:?}: live linked region must use link_green");
            assert_eq!(broken, tokens.link_red, "{mode:?}: broken linked region must use link_red");
            assert_ne!(live, tokens.focus_ring, "{mode:?}: live provenance color must not match focus_ring");
            assert_ne!(broken, tokens.focus_ring, "{mode:?}: broken provenance color must not match focus_ring");
            assert_ne!(live, tokens.link_blue, "{mode:?}: live provenance color must not reuse link_blue");
            assert!(
                tokens.metrics.stroke_thin_pt < tokens.metrics.stroke_focus_pt,
                "{mode:?}: provenance stroke must be thinner than the 2 pt focus ring"
            );
            assert_eq!(provenance_fill(false, false, &tokens), tokens.provenance_bg);
            assert_eq!(provenance_fill(true, false, &tokens), tokens.error_bg);
            assert_eq!(provenance_fill(false, true, &tokens), tokens.hover_bg);
        }
    }
}
