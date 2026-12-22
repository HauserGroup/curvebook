//! Accessible `ProgressModal` overlay rendered via `show_modal_shell` (`#272`).

use curvebook_math::SafeClamp;
use egui::{CornerRadius, Id, Key, Rect, RichText, Sense, pos2, vec2};

use crate::UiApp;
use crate::egui_shell::{EguiShellViewState, FrameInspectMeta, Tokens};
use crate::i18n::tr;
use crate::inspect::ZLayer;

pub(super) fn render_progress_modal_if_open(
    ui: &mut egui::Ui,
    app: &UiApp,
    views: &mut EguiShellViewState,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
) {
    let was_open_key = Id::unique("center_stage.progress_modal.was_open");
    let Some(snapshot) = views.progress_modal.clone() else {
        let was_open = ui.ctx().data_mut(|d| {
            let prev = d.get_temp::<bool>(was_open_key).unwrap_or(false);
            if prev {
                d.remove::<bool>(was_open_key);
            }
            prev
        });
        if was_open {
            let _ = crate::egui_shell::ui_kit::restore_modal_opener_focus_on_dismiss(ui.ctx());
        }
        return;
    };
    ui.ctx().data_mut(|d| d.insert_temp(was_open_key, true));
    let ctx = ui.ctx();
    if snapshot.cancellable
        && !snapshot.cancel_requested
        && crate::egui_shell::ui_kit::consume_key_if_ctx(ctx, true, egui::Modifiers::NONE, Key::Escape)
    {
        if let Some(m) = views.progress_modal.as_mut() {
            m.cancel_requested = true;
        }
        return;
    }

    let m = tokens.metrics;
    let card_w = (ctx.content_rect().width() - m.space_xl * 2.0).clamp_or_lo(240.0, 400.0);
    let mut spec = crate::egui_shell::ui_kit::ModalShellSpec::new(
        Id::unique("center_stage.progress_modal.card"),
        "modal.progress.card",
        &snapshot.operation_label,
    );
    spec.min_size = vec2(card_w, 0.0);
    spec.max_size = vec2(card_w, 0.0);
    spec.use_window_frame = true;
    spec.header_bottom_space = m.space_xs;
    spec.footer_separator = snapshot.cancellable;

    let mut cancel_clicked = false;
    let locale = app.locale.as_str();
    let _ = crate::egui_shell::ui_kit::show_modal_shell(
        crate::egui_shell::ui_kit::ModalFrameCtx { ctx, tokens, meta },
        spec,
        &mut cancel_clicked,
        |_, _, _| {},
        |body, inner_w, _h, _meta, _| {
            let detail_resp = body.add(egui::Label::new(RichText::new(&snapshot.detail).small().color(tokens.text_muted)).wrap());
            body.add_space(m.space_md);

            let (bar_rect, bar_resp) = body.allocate_exact_size(vec2(inner_w.max(120.0), m.space_md), Sense::hover());
            let bar_r = CornerRadius::same(m.radius_md);
            body.painter().rect_filled(bar_rect, bar_r, tokens.surface_bg);
            let live_text = if let Some(frac) = snapshot.progress_0_to_1 {
                let clamped = frac.clamp_or_lo(0.0, 1.0);
                let pct = (clamped * 100.0).round();
                let fill_rect = Rect::from_min_max(bar_rect.min, pos2(bar_rect.left() + bar_rect.width() * clamped, bar_rect.bottom()));
                body.painter().rect_filled(fill_rect, bar_r, tokens.accent);
                body.add_space(m.space_xs);
                let pct_text = format!("{pct:.0}%");
                body.label(
                    RichText::new(&pct_text).font(crate::egui_shell::fonts::aligned_numeral_font_id(body.ctx(), tokens)).color(tokens.text_muted),
                );
                body.ctx().accesskit_node_builder(bar_resp.id, |node| {
                    node.set_role(egui::accesskit::Role::ProgressIndicator);
                    node.set_label(snapshot.operation_label.clone());
                    node.set_min_numeric_value(0.0);
                    node.set_max_numeric_value(100.0);
                    node.set_numeric_value(f64::from(pct));
                });
                format!("{}: {pct_text}", snapshot.detail)
            } else {
                if tokens.reduced_motion {
                    body.painter().rect_filled(bar_rect, bar_r, tokens.accent.gamma_multiply(0.35));
                } else {
                    let phase = ((body.ctx().input(|i| i.time) * 0.75) % 1.0) as f32;
                    let start = (phase * 1.28 - 0.28).clamp_or_lo(0.0, 0.92);
                    let end = (start + 0.28).clamp_or_lo(start + 0.08, 1.0);
                    let pulse_rect = Rect::from_min_max(
                        pos2(bar_rect.left() + bar_rect.width() * start, bar_rect.top()),
                        pos2(bar_rect.left() + bar_rect.width() * end, bar_rect.bottom()),
                    );
                    body.painter().rect_filled(pulse_rect, bar_r, tokens.accent);
                    body.ctx().request_repaint_after(std::time::Duration::from_millis(33));
                }
                body.ctx().accesskit_node_builder(bar_resp.id, |node| {
                    node.set_role(egui::accesskit::Role::ProgressIndicator);
                    node.set_label(snapshot.operation_label.clone());
                });
                snapshot.detail.clone()
            };
            body.ctx().accesskit_node_builder(detail_resp.id, |node| {
                node.set_role(egui::accesskit::Role::Status);
                node.set_live(egui::accesskit::Live::Polite);
                node.set_label(live_text);
            });
        },
        |footer, meta, clicked| {
            if snapshot.cancellable {
                footer.with_layout(egui::Layout::right_to_left(egui::Align::Center), |row| {
                    let cancel_lbl = tr(locale, "btn.cancel");
                    let can_cancel = !snapshot.cancel_requested;
                    let mut btn_spec = crate::egui_shell::ui_kit::ButtonSpec::new(cancel_lbl).with_widget_id("modal.progress.cancel");
                    btn_spec.height = m.min_hit_target_pt;
                    btn_spec.enabled = can_cancel;
                    btn_spec.disabled_reason = (!can_cancel).then_some(tr(locale, "progress.cancelling_disabled_reason"));
                    btn_spec.z_layer = ZLayer::ModalDialog;
                    let (_, hit) = crate::egui_shell::ui_kit::secondary_button(row, tokens, Some(meta), btn_spec);
                    *clicked |= hit;
                });
            }
        },
    );
    if cancel_clicked && let Some(m) = views.progress_modal.as_mut() {
        m.cancel_requested = true;
    }
}
