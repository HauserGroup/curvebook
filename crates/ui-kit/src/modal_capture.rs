//! Shared `egui` modal backdrop/dialog inspection capture helpers.

use egui::{Rect, Vec2};

use crate::frame_meta::{FrameInspectMeta, FrameInspectNodeMeta};
use crate::z_layer::ZLayer;

/// Shared metadata descriptor passed into [`finalize_egui_modal_response`].
#[derive(Debug, Clone, Copy)]
pub struct ModalCaptureSpec<'a> {
    pub widget_id: &'a str,
    pub title: &'a str,
    pub z_dialog: ZLayer,
}

/// Shared backdrop capture and dialog bounds emitted by [`finalize_egui_modal_response`].
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ModalCaptureReport {
    pub dialog_rect_pt: Option<Rect>,
    pub outside_click_captured: bool,
    pub outside_wheel_captured: bool,
    pub resolved_test_banner: String,
}

fn modal_inspect_node(
    egui_id: egui::Id,
    widget_id: String,
    role: &str,
    label: String,
    unclipped_rect: Rect,
    clipped_rect: Rect,
    z_layer: ZLayer,
) -> FrameInspectNodeMeta {
    FrameInspectNodeMeta {
        egui_id,
        accesskit_id: egui_id.accesskit_id(),
        widget_id,
        role: role.to_owned(),
        label,
        command_id: None,
        value: None,
        enabled: true,
        disabled_reason: None,
        unclipped_rect,
        clipped_rect,
        z_layer,
        ellipsized: false,
        full_label: None,
        action_rank: None,
    }
}

/// Record `modal.backdrop` + `dialog.*` into [`FrameInspectMeta`] and absorb outside clicks/wheel.
pub fn finalize_egui_modal_response<T>(
    ctx: &egui::Context,
    modal_resp: &egui::ModalResponse<T>,
    spec: ModalCaptureSpec<'_>,
    meta: &mut FrameInspectMeta,
) -> ModalCaptureReport {
    let viewport = ctx.content_rect();
    meta.record(modal_inspect_node(
        modal_resp.backdrop_response.id,
        String::from("modal.backdrop"),
        "backdrop",
        String::from("Modal Backdrop"),
        viewport,
        viewport,
        ZLayer::ModalBackdrop,
    ));

    let pointer_pos = ctx.input(|i| i.pointer.latest_pos().or_else(|| i.pointer.interact_pos()));
    let dlg_rect = modal_resp.response.rect;
    let outside = pointer_pos.is_some_and(|p| !dlg_rect.contains(p));
    let outside_click_captured = modal_resp.backdrop_response.clicked()
        || (outside
            && (modal_resp.backdrop_response.secondary_clicked()
                || ctx.input(|i| {
                    i.pointer.primary_clicked()
                        || i.pointer.secondary_clicked()
                        || i.events.iter().any(|ev| matches!(ev, egui::Event::PointerButton { pos, pressed: false, .. } if !dlg_rect.contains(*pos)))
                })));

    let has_wheel = ctx.input(|i| i.smooth_scroll_delta.length_sq() > 0.0 || i.events.iter().any(|ev| matches!(ev, egui::Event::MouseWheel { .. })));
    let mut outside_wheel_captured = false;
    if has_wheel && (outside || !dlg_rect.is_positive()) {
        ctx.input_mut(|i| {
            i.smooth_scroll_delta = Vec2::ZERO;
            i.events.retain(|ev| !matches!(ev, egui::Event::MouseWheel { .. }));
        });
        outside_wheel_captured = true;
    }

    meta.record(modal_inspect_node(
        modal_resp.response.id,
        spec.widget_id.to_owned(),
        "dialog",
        spec.title.to_owned(),
        dlg_rect,
        meta.viewport_rect.intersect(dlg_rect),
        spec.z_dialog,
    ));

    ModalCaptureReport { dialog_rect_pt: Some(dlg_rect), outside_click_captured, outside_wheel_captured, resolved_test_banner: String::new() }
}
