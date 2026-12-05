//! Unified `R15.10`-token-backed widget & modal primitives for `egui_shell`.
//!
//! Centralizes repeated hand-painted elided text, styled buttons/pills/chips,
//! checkbox/radio choice rows, modal inspection recorders, and modal shells
//! while preserving exact [`FrameInspectMeta`] widget IDs and AccessKit roles.

use curvebook_math::SafeClamp;
use std::sync::Arc;

use egui::scroll_area::ScrollBarVisibility;
use egui::{Color32, Context, CornerRadius, FontId, Galley, Pos2, Rect, Response, Role, Sense, Stroke, StrokeKind, Ui, Vec2, WidgetInfo};
use serde_json::{Value, json};

use crate::egui_shell::inspect_bridge::{ModalCaptureReport, ModalCaptureSpec, finalize_egui_modal_response};
use crate::egui_shell::tokens::ElevationSpec;
use crate::egui_shell::{ActionRank, FrameInspectEntryInput, FrameInspectMeta, Tokens};
use crate::i18n::tr;
use crate::inspect::ZLayer;
use crate::modal_predicates::ControlEnablement;

mod action_menu;
mod controls;
mod gallery;
#[cfg(test)]
mod tests;
mod tooltips;

#[allow(unused_imports)]
pub(crate) use action_menu::ActionMenuOutput;
pub(crate) use action_menu::{ActionMenuAnchor, ActionMenuEntry, ActionMenuIcon, ActionMenuItem, ActionMenuSpec, action_menu_popup};
#[allow(unused_imports)]
pub(in crate::egui_shell) use controls::paint_status_badge_in_rect;
#[allow(unused_imports)]
pub(super) use controls::{
    SettingsRowSpec, SwitchRowSpec, TickSliderSpec, TickSliderStop, settings_card, settings_row, settings_row_divider, switch_row, tick_slider,
};
pub use controls::{
    StatusBadgeCue, StatusBadgeSpec, StatusBadgeTone, icon_button, icon_button_info, layout_button, orientation_button, paint_icon_button_named,
    paint_rail_toggle_button,
    paint_icon_button_state, status_badge,
};
#[allow(unused_imports)]
pub(crate) use gallery::{
    GalleryItemSpec, GalleryMoreSpec, GalleryOutput, GalleryWellSpec, PopoverGallerySpec, measure_gallery_more_width, popover_gallery,
    render_gallery_well,
};
pub use tooltips::{TooltipMode, TooltipSpec};
#[allow(unused_imports)]
pub(crate) use tooltips::{is_echo_tooltip, should_dismiss_tooltip};
pub(crate) use tooltips::{
    register_pane_header_rect, show_domain_tooltip, show_floating_tooltip, show_tooltip, show_tooltip_for_control, show_tooltip_with_mode,
};
use tooltips::{show_domain_help_tooltip, show_resolved_tooltip, show_tooltip_for_control_with_mode};

/// Single-line elided [`Galley`] builder (`max_rows: 1`, `…` overflow).
#[must_use]
pub(super) fn elided_galley(
    painter: &egui::Painter,
    text: &str,
    font: FontId,
    color: Color32,
    max_w: f32,
    break_anywhere: bool,
) -> (Arc<Galley>, bool) {
    let mut job = egui::text::LayoutJob::single_section(text.to_owned(), egui::TextFormat::simple(font, color));
    job.wrap = egui::text::TextWrapping { max_width: max_w.max(8.0), max_rows: 1, break_anywhere, overflow_character: Some('…') };
    let galley = painter.layout_job(job);
    let elided = galley.elided;
    (galley, elided)
}

/// Compute the top-left `y` coordinate to vertically centre a single-line [`Galley`]
/// inside `rect` (`R10.62b`).
///
/// Uses the galley's tight painted `mesh_bounds` when finite and positive so compact
/// pills, shortcut keycaps (`⌘K`), and small buttons (`Folders`, `«`) sit optically
/// centred on the control's height rather than drifting inside the ascender/descender box.
#[must_use]
pub(super) fn centered_singleline_text_y(rect: Rect, galley: &Galley) -> f32 {
    if galley.mesh_bounds.is_finite() && galley.mesh_bounds.height() > 0.0 {
        rect.center().y - galley.mesh_bounds.center().y
    } else {
        rect.center().y - galley.size().y * 0.5
    }
}

/// Snap a coordinate in logical points to the nearest physical pixel boundary (`V6.7`).
#[must_use]
pub fn snap_px(coord: f32, ppp: f32) -> f32 {
    let scale = if ppp.is_finite() && ppp > 0.0 { ppp } else { 1.0 };
    (coord * scale).round() / scale
}

/// Round a stroke width in logical points to a whole positive physical pixel count (`V6.7`).
#[must_use]
pub fn snap_stroke_px(stroke_pt: f32, ppp: f32) -> f32 {
    let scale = if ppp.is_finite() && ppp > 0.0 { ppp } else { 1.0 };
    if stroke_pt <= 0.0 {
        return 0.0;
    }
    (stroke_pt * scale).round().max(1.0) / scale
}

/// Snap the centerline of an axis-aligned stroke of thickness `stroke_pt` so its pixel edges
/// align to physical pixel boundaries at `ppp` (`V6.7`).
#[must_use]
pub fn snap_line_center_px(coord: f32, stroke_pt: f32, ppp: f32) -> f32 {
    let scale = if ppp.is_finite() && ppp > 0.0 { ppp } else { 1.0 };
    #[allow(clippy::cast_possible_truncation)]
    let px_w = (stroke_pt * scale).round().max(1.0) as i32;
    if px_w % 2 == 1 { ((coord * scale - 0.5).round() + 0.5) / scale } else { (coord * scale).round() / scale }
}

/// Snap all four rectangle edges to physical pixel boundaries at `ppp` (`V6.7`).
#[must_use]
pub fn snap_rect_px(rect: Rect, ppp: f32) -> Rect {
    let min_x = snap_px(rect.min.x, ppp);
    let min_y = snap_px(rect.min.y, ppp);
    let max_x = snap_px(rect.max.x, ppp).max(min_x);
    let max_y = snap_px(rect.max.y, ppp).max(min_y);
    Rect::from_min_max(Pos2::new(min_x, min_y), Pos2::new(max_x, max_y))
}

/// Snap `stroke` thickness to physical pixels when non-empty (`V6.7`).
#[must_use]
pub fn snap_stroke(stroke: Stroke, ppp: f32) -> Stroke {
    if stroke == Stroke::NONE || stroke.width <= 0.0 { Stroke::NONE } else { Stroke::new(snap_stroke_px(stroke.width, ppp), stroke.color) }
}

/// Paint a horizontal hairline snapped to physical pixels (`V6.7`).
pub fn paint_hline_snapped(painter: &egui::Painter, x_min: f32, x_max: f32, y: f32, stroke: Stroke) {
    if stroke == Stroke::NONE || stroke.width <= 0.0 {
        return;
    }
    let ppp = painter.pixels_per_point();
    let s = snap_stroke(stroke, ppp);
    let x0 = snap_px(x_min.min(x_max), ppp);
    let x1 = snap_px(x_min.max(x_max), ppp);
    let ys = snap_line_center_px(y, s.width, ppp);
    painter.line_segment([Pos2::new(x0, ys), Pos2::new(x1, ys)], s);
}

/// Paint a vertical hairline snapped to physical pixels (`V6.7`).
pub fn paint_vline_snapped(painter: &egui::Painter, x: f32, y_min: f32, y_max: f32, stroke: Stroke) {
    if stroke == Stroke::NONE || stroke.width <= 0.0 {
        return;
    }
    let ppp = painter.pixels_per_point();
    let s = snap_stroke(stroke, ppp);
    let xs = snap_line_center_px(x, s.width, ppp);
    let y0 = snap_px(y_min.min(y_max), ppp);
    let y1 = snap_px(y_min.max(y_max), ppp);
    painter.line_segment([Pos2::new(xs, y0), Pos2::new(xs, y1)], s);
}

/// Paint a filled and/or stroked rectangle whose edges and stroke width snap to physical pixels (`V6.7`).
pub fn paint_rect_snapped(painter: &egui::Painter, rect: Rect, radius: impl Into<CornerRadius>, fill: Color32, stroke: Stroke, kind: StrokeKind) {
    let ppp = painter.pixels_per_point();
    let snapped = snap_rect_px(rect, ppp);
    let s = snap_stroke(stroke, ppp);
    if fill != Color32::TRANSPARENT || s != Stroke::NONE {
        painter.rect(snapped, radius.into(), fill, s, kind);
    }
}

/// Paint a rectangle outline whose edges and stroke width snap to physical pixels (`V6.7`).
pub fn paint_rect_stroke_snapped(painter: &egui::Painter, rect: Rect, radius: impl Into<CornerRadius>, stroke: Stroke, kind: StrokeKind) {
    let ppp = painter.pixels_per_point();
    let snapped = snap_rect_px(rect, ppp);
    let s = snap_stroke(stroke, ppp);
    if s != Stroke::NONE {
        painter.rect_stroke(snapped, radius.into(), s, kind);
    }
}

/// Resolve the Tier-1 card hairline color (`card_edge`, or `border` in `HighContrast`).
#[must_use]
pub(in crate::egui_shell) const fn card_edge_color(tokens: &Tokens) -> Color32 {
    if matches!(tokens.mode, crate::theme::UiThemeMode::HighContrast) { tokens.border } else { tokens.card_edge }
}

/// Resolve the Tier-2 floating surface border (`card_edge` lighter rim in `Dark`, `border` in `Light`/`HighContrast`, `V3.3`).
#[must_use]
pub(in crate::egui_shell) const fn float_edge_color(tokens: &Tokens) -> Color32 {
    if matches!(tokens.mode, crate::theme::UiThemeMode::Dark) { tokens.card_edge } else { tokens.border }
}

#[must_use]
fn elevated_surface_shapes(
    ppp: f32,
    rect: Rect,
    radius: impl Into<CornerRadius>,
    tokens: &Tokens,
    edge_color: Color32,
    elevation: ElevationSpec,
) -> Vec<egui::Shape> {
    let snapped = snap_rect_px(rect, ppp);
    let r = radius.into();
    let edge = Stroke::new(snap_stroke_px(tokens.metrics.stroke_thin_pt, ppp), edge_color);
    let mut shapes = Vec::with_capacity(3);
    if elevation.ambient.color.a() > 0 {
        shapes.push(egui::Shape::Rect(elevation.ambient.as_shape(snapped, r)));
    }
    if elevation.key.color.a() > 0 {
        shapes.push(egui::Shape::Rect(elevation.key.as_shape(snapped, r)));
    }
    shapes.push(egui::Shape::Rect(egui::epaint::RectShape::new(snapped, r, tokens.surface_card, edge, StrokeKind::Inside)));
    shapes
}

/// Build the ordered shape list (`ambient` shadow, `key` shadow, card rect) for a card
/// surface (`V3.3`, `V6.7`).
#[must_use]
pub fn card_surface_shapes(ppp: f32, rect: Rect, radius: impl Into<CornerRadius>, tokens: &Tokens, elevation: ElevationSpec) -> Vec<egui::Shape> {
    elevated_surface_shapes(ppp, rect, radius, tokens, card_edge_color(tokens), elevation)
}

/// Paint both shadow layers (`ambient` then `key`) of an [`ElevationSpec`] (`V3.3`).
pub fn paint_elevation_shadows(painter: &egui::Painter, rect: Rect, radius: impl Into<CornerRadius>, spec: ElevationSpec) {
    let ppp = painter.pixels_per_point();
    let snapped = snap_rect_px(rect, ppp);
    let r = radius.into();
    if spec.ambient.color.a() > 0 {
        painter.add(spec.ambient.as_shape(snapped, r));
    }
    if spec.key.color.a() > 0 {
        painter.add(spec.key.as_shape(snapped, r));
    }
}

/// Paint a Tier-1/Tier-2 card surface (`surface_card` + `card_edge` hairline + two-layer elevation shadows, `V3.3`, `V6.7`).
pub fn paint_card_surface(painter: &egui::Painter, rect: Rect, radius: impl Into<CornerRadius>, tokens: &Tokens, elevation: ElevationSpec) {
    let ppp = painter.pixels_per_point();
    for shape in card_surface_shapes(ppp, rect, radius, tokens, elevation) {
        painter.add(shape);
    }
}

/// Show an [`egui::Frame`] backed by an elevated card or floating surface (`surface_card`,
/// pixel-snapped edge, `elevation`, `V3.3`, `V6.7`) painted strictly behind its contents.
pub(in crate::egui_shell) fn show_elevated_frame<R>(
    ui: &mut Ui,
    tokens: &Tokens,
    margin: egui::Margin,
    radius: impl Into<CornerRadius>,
    edge_color: Color32,
    elevation: ElevationSpec,
    add_contents: impl FnOnce(&mut Ui) -> R,
) -> egui::InnerResponse<R> {
    let bg_idx = ui.painter().add(egui::Shape::Noop);
    let resp = egui::Frame::NONE.inner_margin(margin).show(ui, add_contents);
    let ppp = ui.painter().pixels_per_point();
    let shapes = elevated_surface_shapes(ppp, resp.response.rect, radius, tokens, edge_color, elevation);
    ui.painter().set(bg_idx, egui::Shape::Vec(shapes));
    resp
}

/// Show a Tier-1 [`egui::Frame`] backed by `surface_card` + `card_edge` + two-layer elevation (`V3.3`).
pub(in crate::egui_shell) fn show_card_frame<R>(
    ui: &mut Ui,
    tokens: &Tokens,
    margin: egui::Margin,
    radius: impl Into<CornerRadius>,
    elevation: ElevationSpec,
    add_contents: impl FnOnce(&mut Ui) -> R,
) -> egui::InnerResponse<R> {
    show_elevated_frame(ui, tokens, margin, radius, card_edge_color(tokens), elevation, add_contents)
}

/// Show a Tier-2 floating [`egui::Frame`] (`surface_card`, float border / Dark `card_edge`,
/// `elevation_float`, `V3.3`).
pub(in crate::egui_shell) fn show_float_frame<R>(
    ui: &mut Ui,
    tokens: &Tokens,
    margin: egui::Margin,
    radius: impl Into<CornerRadius>,
    add_contents: impl FnOnce(&mut Ui) -> R,
) -> egui::InnerResponse<R> {
    show_elevated_frame(ui, tokens, margin, radius, float_edge_color(tokens), tokens.elevation_float, add_contents)
}

/// Paint a pixel-snapped `2 pt` keyboard focus ring inside `rect` (`V6.4`, `V6.7`, `V7.3`).
pub fn paint_focus_ring_snapped(painter: &egui::Painter, rect: Rect, radius: impl Into<CornerRadius>, tokens: &Tokens) {
    let ppp = painter.pixels_per_point();
    let snapped = snap_rect_px(rect, ppp);
    let stroke = Stroke::new(snap_stroke_px(tokens.metrics.stroke_focus_pt, ppp), tokens.focus_ring);
    painter.rect_stroke(snapped, radius.into(), stroke, StrokeKind::Inside);
}

/// Paint a pane splitter gutter on `surface_backdrop` (`V4.5`, `V6.7`).
///
/// `Light` and `Dark` paint nothing at rest, a `1 pt` `divider` hairline on hover, and `accent`
/// while dragging. `HighContrast` paints `divider` at rest. Never paints `border`.
pub fn paint_splitter_gutter(
    painter: &egui::Painter,
    tokens: &Tokens,
    rect: Rect,
    horizontal_line: bool,
    enabled: bool,
    hovered: bool,
    dragged: bool,
) {
    let color = if enabled && dragged {
        Some(tokens.accent)
    } else if (enabled && hovered) || matches!(tokens.mode, crate::theme::UiThemeMode::HighContrast) {
        Some(tokens.divider)
    } else {
        None
    };
    let Some(col) = color else {
        return;
    };
    let stroke = Stroke::new(tokens.metrics.stroke_thin_pt, col);
    if horizontal_line {
        paint_hline_snapped(painter, rect.left(), rect.right(), rect.center().y, stroke);
    } else {
        paint_vline_snapped(painter, rect.center().x, rect.top(), rect.bottom(), stroke);
    }
}

/// Compute the nested corner radius (`V6.6`) from `outer_radius_pt - inset_pt`, snapped to the
/// nearest token radius (`radius_sm`, `radius_md`, `radius_lg`) or square when below `2 pt`.
#[must_use]
#[allow(clippy::cast_possible_truncation)]
pub fn nested_corner_radius(outer_radius_pt: u8, inset_pt: f32, tokens: &Tokens) -> CornerRadius {
    let target = f32::from(outer_radius_pt) - inset_pt.max(0.0);
    if target < 2.0 {
        return CornerRadius::ZERO;
    }
    let candidates = [tokens.metrics.radius_sm, tokens.metrics.radius_md, tokens.metrics.radius_lg];
    let mut best = candidates[0];
    let mut best_dist = (f32::from(best) - target).abs();
    for candidate in candidates {
        let dist = (f32::from(candidate) - target).abs();
        if dist < best_dist {
            best = candidate;
            best_dist = dist;
        }
    }
    CornerRadius::same(best)
}

/// Apply platform-native thin scrollbar styling to `ui` (`V4.9`).
pub(in crate::egui_shell) fn apply_platform_scroll_style(ui: &mut Ui, tokens: &Tokens) {
    ui.style_mut().spacing.scroll = tokens.platform_scroll_style();
}

/// Maximum readable prose wrap width in logical points (`design-language.md` §5 `V5.9`).
pub(in crate::egui_shell) const PROSE_MAX_WIDTH_PT: f32 = 540.0;

/// Render wrapped prose capped at [`PROSE_MAX_WIDTH_PT`] (`540 pt`, `V5.9`) inside dialogs and notices.
pub(in crate::egui_shell) fn wrapped_prose(ui: &mut Ui, text: impl Into<egui::WidgetText>) -> Response {
    let cap_w = ui.available_width().clamp_or_lo(80.0, PROSE_MAX_WIDTH_PT);
    let tokens = Tokens::get(ui.ctx());
    let widget_text = match text.into() {
        egui::WidgetText::Text(plain) => egui::WidgetText::from(
            egui::RichText::new(plain).size(tokens.metrics.font_ui_body_pt).line_height(Some(tokens.metrics.line_height_ui_body_pt)),
        ),
        other => other,
    };
    ui.scope(|ui| {
        ui.set_max_width(cap_w);
        ui.add(egui::Label::new(widget_text).wrap())
    })
    .inner
}

/// Configuration for [`show_why_explanation_popup`] (`center_stage` and `results_view` warning banners).
pub(in crate::egui_shell) struct WhyPopupSpec<'a> {
    pub area_id: egui::Id,
    pub close_widget_id: &'a str,
    pub pos: Pos2,
    pub width: f32,
    pub summary: &'a str,
    pub detail: &'a str,
    pub border_color: Color32,
    pub copy_label: &'a str,
    pub close_tooltip: &'a str,
    pub order: egui::Order,
}

/// Floating **Why?** explanation popup card with `×` dismiss button and `Copy` action (`V3.3`, `V3.6`).
///
/// Returns `true` when the `×` dismiss button was clicked.
pub(in crate::egui_shell) fn show_why_explanation_popup(ctx: &Context, tokens: &Tokens, meta: &mut FrameInspectMeta, spec: WhyPopupSpec<'_>) -> bool {
    let mut dismissed = false;
    let m = tokens.metrics;
    #[allow(clippy::cast_possible_truncation)]
    let pad = m.space_md as i8;
    let inner_w = (spec.width - f32::from(pad) * 2.0).max(160.0);
    egui::Area::new(spec.area_id).order(spec.order).fixed_pos(spec.pos).show(ctx, |pop_ui| {
        let edge = if matches!(tokens.mode, crate::theme::UiThemeMode::Dark) { tokens.card_edge } else { spec.border_color };
        show_elevated_frame(pop_ui, tokens, egui::Margin::same(pad), CornerRadius::same(m.radius_lg), edge, tokens.elevation_float, |ui| {
            ui.set_width(inner_w);
            ui.set_max_width(inner_w);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = m.space_xs;
                ui.horizontal(|top| {
                    let close_sz = m.min_hit_target_pt;
                    let text_w = (inner_w - close_sz - m.space_md).clamp_or_lo(80.0, PROSE_MAX_WIDTH_PT);
                    top.allocate_ui(Vec2::new(text_w, close_sz), |text_ui| {
                        text_ui.add(
                            egui::Label::new(
                                egui::RichText::new(spec.detail)
                                    .size(m.font_ui_body_pt)
                                    .line_height(Some(m.line_height_ui_body_pt))
                                    .color(tokens.text_primary),
                            )
                            .wrap()
                            .selectable(true),
                        );
                    });
                    top.with_layout(egui::Layout::right_to_left(egui::Align::Min), |btn_ui| {
                        let close_resp = controls::icon_button(btn_ui, super::icons::IconId::X, spec.close_tooltip, false, close_sz);
                        record_visible_viewport(
                            btn_ui,
                            meta,
                            &close_resp,
                            FrameInspectEntryInput {
                                widget_id: spec.close_widget_id,
                                role: "button",
                                label: spec.close_tooltip,
                                command_id: None,
                                value: None,
                                enabled: true,
                                disabled_reason: None,
                                z_layer: ZLayer::FloatingOverlay,
                                ellipsized: false,
                                full_label: None,
                            },
                        );
                        if close_resp.clicked() {
                            dismissed = true;
                        }
                    });
                });
                let (_, copy_clicked) = ghost_button(
                    ui,
                    tokens,
                    Some(meta),
                    ButtonSpec {
                        width: ButtonWidth::FitText { min_w: 56.0, max_w: inner_w, pad_x: m.space_lg },
                        height: m.min_hit_target_pt,
                        font_size: m.font_ui_body_pt,
                        z_layer: ZLayer::FloatingOverlay,
                        ..ButtonSpec::new(spec.copy_label)
                    },
                );
                if copy_clicked {
                    ui.ctx().copy_text(format!("{}\n{}", spec.summary, spec.detail));
                }
            });
        });
    });
    dismissed
}

/// Scope that temporarily restores `1 pt` `input_border` and `surface_card` fill for editable
/// [`egui::TextEdit`] / [`egui::DragValue`] controls (`V3.6`, `V6.3`).
pub(in crate::egui_shell) fn input_border_scope<R>(ui: &mut Ui, tokens: &Tokens, add: impl FnOnce(&mut Ui) -> R) -> R {
    let ppp = ui.painter().pixels_per_point();
    let thin = snap_stroke_px(tokens.metrics.stroke_thin_pt, ppp);
    let border_stroke = Stroke::new(thin, tokens.input_border);
    let hover_stroke =
        Stroke::new(thin, if matches!(tokens.mode, crate::theme::UiThemeMode::HighContrast) { tokens.hover_border } else { tokens.input_border });
    ui.scope(|ui| {
        let style = ui.style_mut();
        style.visuals.extreme_bg_color = tokens.surface_card;
        style.visuals.widgets.inactive.bg_fill = tokens.surface_card;
        style.visuals.widgets.inactive.weak_bg_fill = tokens.surface_card;
        style.visuals.widgets.inactive.bg_stroke = border_stroke;
        style.visuals.widgets.hovered.bg_stroke = hover_stroke;
        style.visuals.widgets.active.bg_stroke = border_stroke;
        add(ui)
    })
    .inner
}

/// Single-line [`egui::TextEdit`] configured with vertical centring so both text and
/// placeholder hints sit centred on the face's cap height inside the control height (`V5.8`).
pub(crate) fn singleline_text_edit<'t>(text: &'t mut dyn egui::TextBuffer) -> egui::TextEdit<'t> {
    egui::TextEdit::singleline(text).align(egui::Align2::LEFT_CENTER)
}

/// [`Sense`] for hand-painted static text: hover, plus drag-to-select when the style allows
/// selectable labels (matching `egui::Label`, which never takes keyboard focus for selection).
#[must_use]
pub(crate) fn static_text_sense(ui: &Ui) -> Sense {
    if ui.style().interaction.selectable_labels { Sense::click_and_drag() - Sense::FOCUSABLE } else { Sense::hover() }
}

/// Paint hand-laid-out static text so it can be selected and copied like an `egui::Label`.
///
/// `resp` must come from an allocation made with [`static_text_sense`].
pub(crate) fn paint_static_text(ui: &Ui, resp: &Response, pos: Pos2, galley: Arc<Galley>, color: Color32) {
    if ui.style().interaction.selectable_labels {
        egui::text_selection::LabelSelectionState::label_text_selection(ui, resp, pos, galley, color, Stroke::NONE);
    } else {
        ui.painter().galley(pos, galley, color);
    }
}

/// Check if an upcoming `size` slot intersects the visible clip rectangle.
#[must_use]
pub(super) fn slot_visible_in_clip(ui: &Ui, meta: Option<&FrameInspectMeta>, size: Vec2) -> bool {
    let clip = match meta {
        Some(m) if m.viewport_rect.is_positive() => ui.clip_rect().intersect(m.viewport_rect),
        _ => ui.clip_rect(),
    };
    let top_left = ui.cursor().min;
    let rect = Rect::from_min_size(top_left, size);
    rect.bottom() >= clip.top() && rect.top() <= clip.bottom() && rect.right() >= clip.left() && rect.left() <= clip.right()
}

/// Paint a single-line plain elided, selectable label without `FrameInspectMeta` registration.
pub(super) fn plain_clipped_label(ui: &mut Ui, text: &str, max_w: f32, min_h: f32, font: FontId, color: Color32, skip_offscreen: bool) {
    let (galley, elided) = elided_galley(ui.painter(), text, font, color, max_w.max(12.0), false);
    let h = galley.size().y.max(min_h);
    let w = galley.size().x.min(max_w).max(4.0);
    let size = Vec2::new(w, h);
    if skip_offscreen && !slot_visible_in_clip(ui, None, size) {
        ui.allocate_space(size);
        return;
    }
    let (rect, resp) = ui.allocate_exact_size(size, static_text_sense(ui));
    paint_static_text(ui, &resp, Pos2::new(rect.left(), rect.center().y - galley.size().y * 0.5), galley, color);
    if elided {
        let tokens = Tokens::get(ui.ctx());
        let _ = show_tooltip_for_control(&resp, &tokens, text, elided, TooltipSpec::new(text));
    }
}

/// Configuration for [`clipped_label`].
pub(super) struct ClippedLabelSpec<'a> {
    pub widget_id: &'a str,
    pub role: &'a str,
    pub text: &'a str,
    pub max_w: f32,
    pub fixed_width: bool,
    pub min_h: f32,
    pub font: FontId,
    pub color: Color32,
    pub z_layer: ZLayer,
    pub tooltip: Option<&'a str>,
    pub record_meta: bool,
    pub record_value: bool,
    pub skip_offscreen: bool,
}

/// Render a single-line elided, selectable label with AccessKit role, truncation tooltip, and optional `FrameInspectMeta`.
pub(super) fn clipped_label(ui: &mut Ui, meta: &mut FrameInspectMeta, spec: ClippedLabelSpec<'_>) -> Option<Response> {
    let max_w = spec.max_w.max(16.0);
    let (galley, ellipsized) = elided_galley(ui.painter(), spec.text, spec.font, spec.color, max_w, false);
    let h = if spec.fixed_width { spec.min_h } else { galley.size().y.max(spec.min_h) };
    let w = if spec.fixed_width { max_w } else { galley.size().x.min(max_w) };
    let size = Vec2::new(w, h);
    if spec.skip_offscreen && !slot_visible_in_clip(ui, None, size) {
        ui.allocate_space(size);
        return None;
    }
    let (rect, resp) = ui.allocate_exact_size(size, static_text_sense(ui));
    paint_static_text(ui, &resp, Pos2::new(rect.left(), rect.center().y - galley.size().y * 0.5), galley, spec.color);
    let full = spec.text.to_owned();
    let enabled = ui.is_enabled();
    resp.widget_info(move || WidgetInfo::labeled(Role::Label, enabled, full.clone()));
    let tokens = Tokens::get(ui.ctx());
    let resp = show_resolved_tooltip(ui, &tokens, resp, enabled, None, ellipsized, spec.text, spec.tooltip, TooltipMode::Standard);
    if spec.record_meta {
        let value = spec.record_value.then(|| json!(spec.text));
        record_visible_viewport(
            ui,
            meta,
            &resp,
            FrameInspectEntryInput {
                widget_id: spec.widget_id,
                role: spec.role,
                label: spec.text,
                command_id: None,
                value,
                enabled,
                disabled_reason: None,
                z_layer: spec.z_layer,
                ellipsized,
                full_label: ellipsized.then_some(spec.text),
            },
        );
    }
    Some(resp)
}

/// Interactive visual role from `docs/design-language.md` §7.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ButtonRole {
    /// Accent fill, `on_accent` text, `radius_md` (at most one per surface).
    Primary,
    /// No fill or border at rest; `hover_bg` on hover, `active_bg` when pressed/selected.
    Ghost,
    /// `button_bg` fill at rest; `1 pt` border in `HighContrast` (`control_stroke`).
    Secondary,
    /// On/off toggle: transparent at rest in `Light`/`Dark` (`button_bg` + `1 pt` border in `HighContrast`), borderless `active_bg` fill in `Light`/`Dark` (`1 pt` accent outline in `HighContrast`).
    Toggle,
    /// Swatch or card picker: `hover_bg` on hover, `active_bg` + `1 pt` accent outline when selected.
    Picker,
}

/// Width sizing strategy for `ui_kit` button builders.
#[derive(Debug, Clone, Copy)]
pub enum ButtonWidth {
    /// Allocate exact width `w` (clamped to `>= 20.0`).
    Fixed(f32),
    /// Fit text width plus horizontal padding `pad_x`, clamped to `[min_w.min(max_w), max_w]`.
    FitText { min_w: f32, max_w: f32, pad_x: f32 },
}

/// Text alignment inside `ui_kit` button builders.
#[derive(Debug, Clone, Copy)]
pub enum ButtonTextAlign {
    Center,
    Left(f32),
}

/// Resting, hover, and selection outline for a text, chip, or row control (`docs/design-language.md` V6.3, §7).
///
/// `Light` and `Dark` draw no outline on standard buttons or toggles: selected toggles signal state
/// via `active_bg` fill, `selected_accent_text()`, and filled/semibold weight (the `1 pt` accent
/// border is reserved for visual `ButtonRole::Picker` swatches/cards and `HighContrast`, and the
/// `2 pt` stroke stays reserved for keyboard focus, V6.4). `HighContrast` keeps every structural
/// boundary (V2.10).
#[must_use]
pub fn control_stroke(tokens: &Tokens, enabled: bool, selected: bool, hovered: bool) -> Stroke {
    let thin = tokens.metrics.stroke_thin_pt;
    if matches!(tokens.mode, crate::theme::UiThemeMode::HighContrast) {
        let c = if !enabled {
            tokens.divider
        } else if selected {
            tokens.accent
        } else if hovered {
            tokens.hover_border
        } else {
            tokens.button_border
        };
        Stroke::new(thin, c)
    } else {
        Stroke::NONE
    }
}

/// Parameters controlling [`paint_interactive_chrome`].
#[derive(Clone, Copy, Debug)]
pub struct InteractiveChromeSpec {
    pub radius: CornerRadius,
    pub base_bg: Color32,
    pub base_border: Option<Color32>,
    pub hovered: bool,
    pub selected: bool,
    pub pressed: bool,
    pub enabled: bool,
}

/// Single source of truth for fill and border colors across all [`ButtonRole`] variants.
#[must_use]
pub(crate) fn role_colors(
    tokens: &Tokens,
    role: ButtonRole,
    selected: bool,
    enabled: bool,
    hovered: bool,
    pressed: bool,
    border_override: Option<Color32>,
) -> (Color32, Stroke) {
    let high_contrast = matches!(tokens.mode, crate::theme::UiThemeMode::HighContrast);
    if !enabled {
        return match role {
            ButtonRole::Ghost => (Color32::TRANSPARENT, Stroke::NONE),
            ButtonRole::Toggle | ButtonRole::Picker => {
                if high_contrast {
                    (tokens.panel_bg, control_stroke(tokens, false, false, false))
                } else {
                    (Color32::TRANSPARENT, Stroke::NONE)
                }
            }
            ButtonRole::Primary | ButtonRole::Secondary => (tokens.panel_bg, control_stroke(tokens, false, false, false)),
        };
    }
    let bg = match role {
        ButtonRole::Primary => {
            if hovered || pressed {
                tokens.accent_hover
            } else {
                tokens.accent_strong
            }
        }
        ButtonRole::Ghost | ButtonRole::Toggle | ButtonRole::Picker => {
            if pressed || selected {
                tokens.active_bg
            } else if hovered {
                tokens.hover_bg
            } else if high_contrast && !matches!(role, ButtonRole::Ghost) {
                tokens.button_bg
            } else {
                Color32::TRANSPARENT
            }
        }
        ButtonRole::Secondary => {
            if pressed {
                tokens.active_bg
            } else if hovered {
                tokens.hover_bg
            } else {
                tokens.button_bg
            }
        }
    };
    let stroke = if let Some(ov) = border_override {
        Stroke::new(1.5, ov)
    } else {
        match role {
            ButtonRole::Primary => Stroke::NONE,
            ButtonRole::Ghost => {
                if (pressed || selected || hovered) && high_contrast {
                    Stroke::new(tokens.metrics.stroke_thin_pt, if selected { tokens.accent } else { tokens.hover_border })
                } else {
                    Stroke::NONE
                }
            }
            ButtonRole::Secondary => control_stroke(tokens, true, false, hovered || pressed),
            ButtonRole::Toggle => control_stroke(tokens, true, selected, hovered || pressed),
            ButtonRole::Picker => {
                if selected {
                    Stroke::new(tokens.metrics.stroke_thin_pt, tokens.accent)
                } else {
                    control_stroke(tokens, true, false, hovered || pressed)
                }
            }
        }
    };
    (bg, stroke)
}

/// Paint canonical rest / hover / active / selected / disabled background and outline chrome
/// for buttons, chips, and pickers; outlines come from [`control_stroke`]. A transparent control
/// (`base_border: None`) shows no resting outline, even in `HighContrast`.
pub fn paint_interactive_chrome(ui: &Ui, rect: Rect, tokens: &Tokens, spec: InteractiveChromeSpec) {
    paint_interactive_chrome_with_focus(ui, rect, tokens, spec, false);
}

/// Paint [`paint_interactive_chrome`] plus the `2 pt` keyboard focus ring when `has_focus` is `true` (V7.3).
pub fn paint_interactive_chrome_with_focus(ui: &Ui, rect: Rect, tokens: &Tokens, spec: InteractiveChromeSpec, has_focus: bool) {
    let bg = if !spec.enabled {
        spec.base_bg
    } else if spec.pressed || spec.selected {
        tokens.active_bg
    } else if spec.hovered {
        tokens.hover_bg
    } else {
        spec.base_bg
    };
    let at_rest = !spec.selected && !spec.hovered && !spec.pressed;
    let stroke = if spec.enabled && has_focus {
        Stroke::new(tokens.metrics.stroke_focus_pt, tokens.focus_ring)
    } else if let Some(border) = spec.base_border {
        let c = if !spec.enabled {
            tokens.divider
        } else if spec.selected {
            tokens.accent
        } else if spec.hovered || spec.pressed {
            tokens.hover_border
        } else {
            border
        };
        Stroke::new(tokens.metrics.stroke_thin_pt, c)
    } else if at_rest {
        Stroke::NONE
    } else {
        control_stroke(tokens, spec.enabled, spec.selected, spec.hovered || spec.pressed)
    };
    if bg != Color32::TRANSPARENT || stroke != Stroke::NONE {
        paint_rect_snapped(ui.painter(), rect, spec.radius, bg, stroke, StrokeKind::Inside);
    }
}

/// Configuration for [`primary_button`], [`ghost_button`], [`secondary_button`], [`toggle_button`], and [`picker_button`].
pub struct ButtonSpec<'a> {
    pub widget_id: &'a str,
    pub role: &'a str,
    pub a11y_role: Role,
    pub a11y_selectable: bool,
    pub label: &'a str,
    pub tooltip: Option<&'a str>,
    pub tooltip_title: Option<&'a str>,
    pub shortcut: Option<&'a str>,
    pub command_id: Option<&'a str>,
    pub width: ButtonWidth,
    pub height: f32,
    pub font_size: f32,
    pub radius: Option<u8>,
    pub text_align: ButtonTextAlign,
    pub break_anywhere: bool,
    pub selected: bool,
    pub enabled: bool,
    pub strong_text: bool,
    pub accent_text_when_selected: bool,
    pub border_override: Option<Color32>,
    pub value: Option<Value>,
    pub disabled_reason: Option<&'a str>,
    pub z_layer: ZLayer,
    pub action_rank: Option<ActionRank>,
    pub skip_offscreen: bool,
    pub clip_interact_to_viewport: bool,
    pub a11y_label_override: Option<&'a str>,
    pub tooltip_override: Option<TooltipSpec<'a>>,
    pub tooltip_mode: TooltipMode,
    pub domain_help: bool,
    pub draw_focus_ring: bool,
}

impl<'a> ButtonSpec<'a> {
    /// Construct a default button specification with `label` (body font, `28 pt` height, `FitText { min_w: 72.0, pad_x: 32.0 }`).
    #[must_use]
    pub const fn new(label: &'a str) -> Self {
        Self {
            widget_id: "",
            role: "button",
            a11y_role: Role::Button,
            a11y_selectable: false,
            label,
            tooltip: None,
            tooltip_title: None,
            shortcut: None,
            command_id: None,
            width: ButtonWidth::FitText { min_w: 72.0, max_w: f32::INFINITY, pad_x: 32.0 },
            height: 28.0,
            font_size: 0.0,
            radius: None,
            text_align: ButtonTextAlign::Center,
            break_anywhere: false,
            selected: false,
            enabled: true,
            strong_text: false,
            accent_text_when_selected: false,
            border_override: None,
            value: None,
            disabled_reason: None,
            z_layer: ZLayer::Workspace,
            action_rank: None,
            skip_offscreen: false,
            clip_interact_to_viewport: false,
            a11y_label_override: None,
            tooltip_override: None,
            tooltip_mode: TooltipMode::Standard,
            domain_help: false,
            draw_focus_ring: true,
        }
    }

    #[must_use]
    pub const fn with_enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    #[must_use]
    pub const fn with_selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    #[must_use]
    pub const fn with_widget_id(mut self, widget_id: &'a str) -> Self {
        self.widget_id = widget_id;
        self
    }
}

/// Measure fitted button width for layout solvers (e.g. specimen toolbar slots).
#[must_use]
pub fn measure_button_fit_width(ui: &Ui, tokens: &Tokens, label: &str, min_width: f32) -> f32 {
    let galley = ui.painter().layout_no_wrap(label.to_owned(), FontId::proportional(tokens.metrics.font_ui_body_pt), Color32::PLACEHOLDER);
    (galley.size().x + tokens.metrics.space_xxl).max(min_width)
}

/// Render a primary CTA button (`docs/design-language.md` §7).
pub fn primary_button(ui: &mut Ui, tokens: &Tokens, meta: Option<&mut FrameInspectMeta>, spec: ButtonSpec<'_>) -> (Option<Response>, bool) {
    button_impl(ui, tokens, meta, ButtonRole::Primary, spec)
}

/// Render a borderless ghost action button (`docs/design-language.md` §7).
pub fn ghost_button(ui: &mut Ui, tokens: &Tokens, meta: Option<&mut FrameInspectMeta>, spec: ButtonSpec<'_>) -> (Option<Response>, bool) {
    button_impl(ui, tokens, meta, ButtonRole::Ghost, spec)
}

/// Render a secondary action button (`docs/design-language.md` §7).
pub fn secondary_button(ui: &mut Ui, tokens: &Tokens, meta: Option<&mut FrameInspectMeta>, spec: ButtonSpec<'_>) -> (Option<Response>, bool) {
    button_impl(ui, tokens, meta, ButtonRole::Secondary, spec)
}

/// Render an on/off toggle button (`docs/design-language.md` §7).
pub fn toggle_button(ui: &mut Ui, tokens: &Tokens, meta: Option<&mut FrameInspectMeta>, spec: ButtonSpec<'_>) -> (Option<Response>, bool) {
    button_impl(ui, tokens, meta, ButtonRole::Toggle, spec)
}

/// Render a swatch or card picker button (`docs/design-language.md` §7).
pub fn picker_button(ui: &mut Ui, tokens: &Tokens, meta: Option<&mut FrameInspectMeta>, spec: ButtonSpec<'_>) -> (Option<Response>, bool) {
    button_impl(ui, tokens, meta, ButtonRole::Picker, spec)
}

/// Render any [`ButtonRole`] through the shared `ui_kit` button painter.
pub fn button(ui: &mut Ui, tokens: &Tokens, meta: Option<&mut FrameInspectMeta>, role: ButtonRole, spec: ButtonSpec<'_>) -> (Option<Response>, bool) {
    button_impl(ui, tokens, meta, role, spec)
}

fn button_impl(
    ui: &mut Ui,
    tokens: &Tokens,
    meta: Option<&mut FrameInspectMeta>,
    role: ButtonRole,
    spec: ButtonSpec<'_>,
) -> (Option<Response>, bool) {
    let font_size = if spec.font_size > 0.0 { spec.font_size } else { tokens.metrics.font_ui_body_pt };
    let radius = spec.radius.unwrap_or(tokens.metrics.radius_md);
    let fg = if !spec.enabled {
        tokens.text_disabled
    } else if role == ButtonRole::Primary {
        tokens.on_accent
    } else if spec.selected {
        if spec.accent_text_when_selected { tokens.selected_accent_text() } else { tokens.text_strong }
    } else if spec.strong_text {
        tokens.text_strong
    } else {
        tokens.text_primary
    };

    let (w, text_max_w) = match spec.width {
        ButtonWidth::Fixed(fw) => {
            let clamped = fw.max(20.0);
            let pad = match spec.text_align {
                ButtonTextAlign::Left(l) => (l * 2.0).max(12.0),
                ButtonTextAlign::Center => 14.0,
            };
            (clamped, (clamped - pad).max(12.0))
        }
        ButtonWidth::FitText { min_w, max_w, pad_x } => {
            let max_w = max_w.max(12.0);
            let (probe, _) =
                elided_galley(ui.painter(), spec.label, FontId::proportional(font_size), fg, (max_w - pad_x).max(12.0), spec.break_anywhere);
            let computed = (probe.size().x + pad_x).clamp_or_lo(min_w.min(max_w), max_w);
            (computed, (computed - pad_x).max(12.0))
        }
    };

    let size = Vec2::new(w, spec.height);
    if spec.skip_offscreen {
        let vis_clip = match meta.as_deref() {
            Some(m) if m.viewport_rect.is_positive() => ui.clip_rect().intersect(m.viewport_rect),
            _ => ui.clip_rect(),
        };
        let row_top = ui.cursor().top();
        let row_bot = row_top + spec.height;
        let can_skip_top = !ui.layout().main_wrap() || ui.available_width() >= w;
        if row_top > vis_clip.bottom() || (can_skip_top && row_bot < vis_clip.top()) {
            ui.allocate_space(size);
            return (None, false);
        }
    }

    let vp_rect = meta.as_deref().map_or(Rect::NOTHING, |m| m.viewport_rect);
    let (rect, visible, resp) = if spec.clip_interact_to_viewport {
        let rect = ui.allocate_space(size).1;
        let visible = if vp_rect.is_positive() { rect.intersect(ui.clip_rect()).intersect(vp_rect) } else { rect.intersect(ui.clip_rect()) };
        if !visible.is_positive() || visible.width() < 4.0 || visible.height() < 4.0 {
            return (None, false);
        }
        let resp = ui.interact(
            visible,
            ui.make_persistent_id(("egui_shell.ui_kit_btn", spec.widget_id)),
            if spec.enabled { Sense::click() } else { Sense::hover() },
        );
        (rect, visible, resp)
    } else {
        let (rect, resp) = ui.allocate_exact_size(size, if spec.enabled { Sense::click() } else { Sense::hover() });
        let resp = if spec.enabled { resp } else { resp.on_hover_cursor(egui::CursorIcon::Default) };
        (rect, rect.intersect(ui.clip_rect()), resp)
    };

    let layout_w =
        if spec.clip_interact_to_viewport && visible.width() < rect.width() - 0.5 { (visible.width() - 14.0).max(4.0) } else { text_max_w };
    let (galley, ellipsized) = elided_galley(ui.painter(), spec.label, FontId::proportional(font_size), fg, layout_w, spec.break_anywhere);

    let (bg, mut stroke) = role_colors(
        tokens,
        role,
        spec.selected,
        spec.enabled,
        spec.enabled && resp.hovered(),
        spec.enabled && resp.is_pointer_button_down_on(),
        spec.border_override,
    );
    if spec.draw_focus_ring && spec.enabled && resp.has_focus() {
        stroke = Stroke::new(tokens.metrics.stroke_focus_pt, tokens.focus_ring);
    }
    let r = CornerRadius::same(radius);
    let painter = if spec.clip_interact_to_viewport { ui.painter().with_clip_rect(visible) } else { ui.painter().clone() };
    if bg != Color32::TRANSPARENT || stroke != Stroke::NONE {
        paint_rect_snapped(&painter, rect, r, bg, stroke, StrokeKind::Inside);
    }

    let clip_inner = if spec.clip_interact_to_viewport { visible } else { rect.shrink(3.0).intersect(ui.clip_rect()) };
    let text_y = centered_singleline_text_y(rect, &galley);
    let text_pos = match spec.text_align {
        ButtonTextAlign::Center => {
            let base = if spec.clip_interact_to_viewport { visible } else { rect };
            Pos2::new(base.left() + ((base.width() - galley.size().x) * 0.5).max(3.0), text_y)
        }
        ButtonTextAlign::Left(pad_l) => {
            let base_left = if spec.clip_interact_to_viewport { visible.min.x } else { rect.left() };
            Pos2::new(base_left + pad_l, text_y)
        }
    };
    if !spec.clip_interact_to_viewport || galley.size().x <= visible.width() - 8.0 || ellipsized {
        ui.painter().with_clip_rect(clip_inner).galley(text_pos, galley, fg);
    }

    let resp = finalize_button_response(ui, tokens, meta, ButtonOutcome { rect, resp, spec: &spec, tip_control_label: spec.label, ellipsized });
    let clicked = spec.enabled && resp.clicked();
    (Some(resp), clicked)
}

/// Configuration for [`toolbar_action_button`] (`docs/design-language.md` §7 Toolbar action, `V4.8`, `V5.7`, `V8.1`).
pub struct ToolbarActionSpec<'a> {
    pub widget_id: &'a str,
    pub command_id: Option<&'a str>,
    pub icon: super::icons::IconId,
    pub label: &'a str,
    pub tooltip: Option<&'a str>,
    pub tooltip_title: Option<&'a str>,
    pub shortcut: Option<&'a str>,
    pub disabled_reason: Option<&'a str>,
    pub role: ButtonRole,
    pub selected: bool,
    pub enabled: bool,
    pub show_label: bool,
    pub width: f32,
    pub height: f32,
    pub action_rank: Option<ActionRank>,
}

fn layout_toolbar_action_galley(painter: &egui::Painter, tokens: &Tokens, text: &str, max_width: f32, color: Color32) -> Arc<Galley> {
    let font = FontId::proportional(tokens.metrics.font_ui_small_pt);
    let mut fmt = egui::TextFormat::simple(font, color);
    fmt.line_height = Some(tokens.metrics.action_strip_label_line_h);
    let mut job = egui::text::LayoutJob::single_section(text.to_owned(), fmt);
    job.halign = egui::Align::Center;
    job.wrap = egui::text::TextWrapping { max_width: max_width.max(8.0), max_rows: usize::MAX, break_anywhere: false, overflow_character: None };
    painter.layout_job(job)
}

/// Measure a compact tile width for a `20 pt` icon above a 2-line wrapping **Small** label
/// so the label wraps to at most two lines and never truncates (`V5.7`).
#[must_use]
pub fn measure_toolbar_action_width(painter: &egui::Painter, tokens: &Tokens, label: &str) -> f32 {
    let m = tokens.metrics;
    let pad_x = m.space_md + m.space_xs;
    let min_tile_w = (m.min_toolbar_target_pt + m.space_lg).max(44.0);
    let single = layout_toolbar_action_galley(painter, tokens, label, 320.0, tokens.text_primary);
    let single_w = single.rect.width().ceil();
    if single_w <= 64.0 || label.split_whitespace().count() <= 1 {
        return (single_w + pad_x).max(min_tile_w);
    }
    let min_word_w = label
        .split_whitespace()
        .map(|word| layout_toolbar_action_galley(painter, tokens, word, 320.0, tokens.text_primary).rect.width().ceil())
        .fold(0.0_f32, f32::max);
    let min_text_w = min_word_w.max(52.0);
    let max_text_w = 180.0_f32.max(min_word_w);
    let mut text_w = (single_w * 0.56).clamp_or_lo(min_text_w, max_text_w);
    for _ in 0..16 {
        let galley = layout_toolbar_action_galley(painter, tokens, label, text_w, tokens.text_primary);
        let max_line_w = galley.rect.width().ceil();
        if galley.rows.len() <= 2 && !galley.elided && max_line_w <= text_w + 0.5 {
            return (text_w.max(max_line_w) + pad_x).max(min_tile_w);
        }
        text_w = if max_line_w > text_w + 0.5 { max_line_w.max(min_text_w) } else { text_w + m.space_sm };
        if text_w >= max_text_w {
            break;
        }
    }
    // Reserve room for the original label. The strip fitter can choose icon-only
    // when the complete label does not fit the width budget.
    let full = layout_toolbar_action_galley(painter, tokens, label, f32::INFINITY, tokens.text_primary);
    (full.rect.width().ceil() + pad_x).max(min_tile_w)
}

/// Render a vertical action-strip tile (`20 pt` icon above a 2-line wrapped **Small** label, or
/// icon-only fallback when `show_label == false`) through the shared `ui_kit` button family (`V5.7`, `V6.6`, `V8.1`).
pub fn toolbar_action_button(
    ui: &mut Ui,
    tokens: &Tokens,
    meta: Option<&mut FrameInspectMeta>,
    spec: ToolbarActionSpec<'_>,
) -> (Option<Response>, bool) {
    let m = tokens.metrics;
    let tile_w = spec.width.max(m.min_toolbar_target_pt);
    let tile_h = spec.height.max(m.min_toolbar_target_pt);
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(tile_w, tile_h), if spec.enabled { Sense::click() } else { Sense::hover() });
    let resp = if spec.enabled { resp } else { resp.on_hover_cursor(egui::CursorIcon::Default) };

    let (bg, mut stroke) = role_colors(
        tokens,
        spec.role,
        spec.selected,
        spec.enabled,
        spec.enabled && resp.hovered(),
        spec.enabled && resp.is_pointer_button_down_on(),
        None,
    );
    if spec.enabled && resp.has_focus() {
        stroke = Stroke::new(m.stroke_focus_pt, tokens.focus_ring);
    }
    // V6.6: nested hover/active corners inside the 8 pt action card (3 pt vertical inset -> 6 pt radius_md).
    let radius = nested_corner_radius(m.radius_lg, 3.0, tokens);
    if bg != Color32::TRANSPARENT || stroke != Stroke::NONE {
        paint_rect_snapped(ui.painter(), rect, radius, bg, stroke, StrokeKind::Inside);
    }

    let icon_fg = if !spec.enabled {
        tokens.text_disabled
    } else if spec.role == ButtonRole::Primary {
        tokens.on_accent
    } else if spec.selected {
        tokens.selected_accent_text()
    } else if resp.hovered() {
        tokens.text_strong
    } else {
        tokens.icon
    };
    let text_fg = if !spec.enabled {
        tokens.text_disabled
    } else if spec.role == ButtonRole::Primary {
        tokens.on_accent
    } else if spec.selected || resp.hovered() {
        tokens.text_strong
    } else {
        tokens.text_primary
    };

    let icon_pt = super::icons::ICON_TOOLBAR_PT;
    let ellipsized = if spec.show_label {
        let icon_center = Pos2::new(rect.center().x, rect.top() + icon_pt * 0.5);
        let weight = if spec.selected { super::icons::IconWeight::Fill } else { super::icons::IconWeight::Regular };
        super::icons::paint_icon_at(ui.painter(), icon_center, icon_pt, spec.icon, weight, icon_fg);

        let pad_x = m.space_md + m.space_xs;
        let text_max_w = (rect.width() - pad_x).max(m.min_toolbar_target_pt);
        let galley = layout_toolbar_action_galley(ui.painter(), tokens, spec.label, text_max_w, text_fg);
        let label_top = rect.top() + icon_pt + m.space_xxs;
        let label_h = (rect.bottom() - label_top).max(m.action_strip_label_line_h);
        let text_x = rect.center().x - galley.rect.center().x;
        let text_y = label_top + ((label_h - galley.rect.height()) * 0.5).max(0.0) - galley.rect.min.y;
        let elided = galley.elided;
        ui.painter().with_clip_rect(rect.intersect(ui.clip_rect())).galley(Pos2::new(text_x, text_y), galley, text_fg);
        elided
    } else {
        let weight = if spec.selected { super::icons::IconWeight::Fill } else { super::icons::IconWeight::Regular };
        super::icons::paint_icon_at(ui.painter(), rect.center(), icon_pt, spec.icon, weight, icon_fg);
        false
    };

    let btn_spec = ButtonSpec {
        widget_id: spec.widget_id,
        command_id: spec.command_id,
        shortcut: spec.shortcut,
        selected: spec.selected,
        enabled: spec.enabled,
        disabled_reason: spec.disabled_reason,
        tooltip: spec.tooltip,
        tooltip_title: spec.tooltip_title,
        action_rank: spec.action_rank,
        ..ButtonSpec::new(spec.label)
    };
    let tip_control_label = if spec.show_label { spec.label } else { "" };
    let resp = finalize_button_response(ui, tokens, meta, ButtonOutcome { rect, resp, spec: &btn_spec, tip_control_label, ellipsized });
    let clicked = spec.enabled && resp.clicked();
    (Some(resp), clicked)
}

struct ButtonOutcome<'a> {
    rect: Rect,
    resp: Response,
    spec: &'a ButtonSpec<'a>,
    tip_control_label: &'a str,
    ellipsized: bool,
}

fn finalize_button_response(ui: &mut Ui, tokens: &Tokens, meta: Option<&mut FrameInspectMeta>, outcome: ButtonOutcome<'_>) -> Response {
    let ButtonOutcome { rect, mut resp, spec, tip_control_label, ellipsized } = outcome;
    let a11y_label = spec.a11y_label_override.unwrap_or(spec.label).to_owned();
    let enabled = spec.enabled;
    let selected = spec.selected;
    let a11y_role = spec.a11y_role;
    if spec.a11y_selectable {
        resp.widget_info(move || WidgetInfo::selected(a11y_role, enabled, selected, a11y_label.clone()));
    } else {
        resp.widget_info(move || WidgetInfo::labeled(a11y_role, enabled, a11y_label.clone()));
    }

    resp = if let Some(spec_override) = spec.tooltip_override {
        show_tooltip_for_control_with_mode(&resp, tokens, tip_control_label, ellipsized, spec_override, spec.tooltip_mode)
    } else if spec.shortcut.is_some() || spec.tooltip_title.is_some() {
        let tip_title = spec.tooltip_title.unwrap_or(spec.label);
        let summary = spec.tooltip.map(str::trim).filter(|t| !t.is_empty() && !t.eq_ignore_ascii_case(tip_title));
        let tip_spec = TooltipSpec {
            title: tip_title,
            shortcut: spec.shortcut,
            summary,
            disabled_reason: (!spec.enabled).then_some(spec.disabled_reason).flatten(),
        };
        show_tooltip_for_control_with_mode(&resp, tokens, tip_control_label, ellipsized, tip_spec, spec.tooltip_mode)
    } else if spec.domain_help {
        show_domain_help_tooltip(ui, tokens, resp, spec.enabled, spec.disabled_reason, ellipsized, tip_control_label, spec.tooltip, spec.tooltip_mode)
    } else {
        show_resolved_tooltip(ui, tokens, resp, spec.enabled, spec.disabled_reason, ellipsized, tip_control_label, spec.tooltip, spec.tooltip_mode)
    };

    if let Some(m) = meta
        && !spec.widget_id.is_empty()
    {
        let entry = FrameInspectEntryInput {
            widget_id: spec.widget_id,
            role: spec.role,
            label: spec.label,
            command_id: spec.command_id,
            value: spec.value.clone(),
            enabled: spec.enabled,
            disabled_reason: (!spec.enabled).then_some(spec.disabled_reason).flatten(),
            z_layer: spec.z_layer,
            ellipsized,
            full_label: ellipsized.then_some(spec.label),
        };
        if spec.clip_interact_to_viewport {
            m.record_response_with_unclipped(ui, &resp, rect, entry);
        } else if let Some(rank) = spec.action_rank {
            record_visible_viewport_ranked(ui, m, &resp, entry, rank);
        } else {
            record_visible_viewport(ui, m, &resp, entry);
        }
    }
    resp
}

/// Canonical `egui::Button` styled from [`Tokens`] and [`ButtonRole`] for inline `ui.add_enabled`
/// and `MenuBar` `.shortcut_text()` contexts (`docs/design-language.md` V6.3, §7).
pub(crate) fn egui_button<'a>(ui: &Ui, text: impl Into<egui::WidgetText>, role: ButtonRole, selected: bool) -> egui::Button<'a> {
    let t = Tokens::get(ui.ctx());
    let btn = egui::Button::new(text).selected(selected);
    match role {
        ButtonRole::Primary => {
            let (bg, stroke) = role_colors(&t, ButtonRole::Primary, false, true, false, false, None);
            btn.fill(bg).stroke(if stroke == Stroke::NONE { Stroke::new(1.0, bg) } else { stroke })
        }
        ButtonRole::Toggle | ButtonRole::Picker if selected => {
            let (bg, stroke) = role_colors(&t, role, true, true, false, false, None);
            btn.fill(bg).stroke(stroke)
        }
        ButtonRole::Ghost => btn.fill(Color32::TRANSPARENT).stroke(Stroke::NONE),
        ButtonRole::Secondary => {
            if matches!(t.mode, crate::theme::UiThemeMode::HighContrast) {
                btn.fill(t.button_bg)
            } else {
                btn.fill(t.button_bg).stroke(Stroke::NONE)
            }
        }
        ButtonRole::Toggle | ButtonRole::Picker => {
            if matches!(t.mode, crate::theme::UiThemeMode::HighContrast) {
                btn.fill(t.button_bg)
            } else {
                btn.fill(Color32::TRANSPARENT).stroke(Stroke::NONE)
            }
        }
    }
}

/// Configuration for [`choice_row`] (checkbox or radio button with elided label).
pub(super) struct ChoiceRowSpec<'a> {
    pub widget_id: &'a str,
    pub label: &'a str,
    pub checked: bool,
    pub is_radio: bool,
    pub enabled: bool,
    pub disabled_reason: Option<&'a str>,
    pub font_size: f32,
    pub row_height: f32,
    pub z_layer: ZLayer,
    pub value: Value,
    pub tooltip_mode: TooltipMode,
}

/// Render a token-styled checkbox or radio choice row with elided label, AccessKit metadata, and `FrameInspectMeta`.
pub(super) fn choice_row(ui: &mut Ui, tokens: &Tokens, meta: &mut FrameInspectMeta, spec: ChoiceRowSpec<'_>) -> bool {
    choice_row_with_tooltip(ui, tokens, meta, spec, None)
}

/// Render a token-styled checkbox or radio choice row with an optional concise hover-help tooltip.
pub(super) fn choice_row_with_tooltip(
    ui: &mut Ui,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    spec: ChoiceRowSpec<'_>,
    custom_tip: Option<&str>,
) -> bool {
    let avail_w = ui.available_width().max(48.0);
    let fg = if spec.enabled { tokens.text_primary } else { tokens.text_disabled };
    let (galley, ellipsized) = elided_galley(ui.painter(), spec.label, FontId::proportional(spec.font_size), fg, (avail_w - 24.0).max(16.0), false);
    let row_w = (24.0 + galley.size().x).min(avail_w);
    let vis_clip = if meta.viewport_rect.is_positive() { ui.clip_rect().intersect(meta.viewport_rect) } else { ui.clip_rect() };
    let row_top = ui.cursor().top();
    let row_bot = row_top + spec.row_height;
    if row_top > vis_clip.bottom() || row_bot < vis_clip.top() {
        ui.allocate_space(Vec2::new(row_w, spec.row_height));
        return false;
    }

    let (rect, resp) = ui.allocate_exact_size(Vec2::new(row_w, spec.row_height), if spec.enabled { Sense::click() } else { Sense::hover() });
    let resp = if spec.enabled { resp } else { resp.on_hover_cursor(egui::CursorIcon::Default) };
    let bx = Rect::from_min_size(Pos2::new(rect.left() + 1.0, rect.center().y - 6.5), Vec2::splat(13.0));
    let border = if !spec.enabled {
        tokens.divider
    } else if spec.checked {
        tokens.accent
    } else if resp.hovered() {
        tokens.text_primary
    } else {
        tokens.input_border
    };

    if spec.is_radio {
        let c = bx.center();
        ui.painter().circle(c, 6.0, if spec.checked && spec.enabled { tokens.accent_strong } else { tokens.input_bg }, Stroke::new(1.0, border));
        if spec.checked {
            ui.painter().circle_filled(c, 2.5, if spec.enabled { tokens.on_accent } else { tokens.text_disabled });
        }
    } else {
        let radius = CornerRadius::same(tokens.metrics.radius_sm);
        paint_rect_snapped(
            ui.painter(),
            bx,
            radius,
            if spec.checked && spec.enabled { tokens.accent_strong } else { tokens.input_bg },
            Stroke::new(tokens.metrics.stroke_thin_pt, border),
            StrokeKind::Inside,
        );
        if spec.checked {
            let ck = if spec.enabled { tokens.on_accent } else { tokens.text_disabled };
            let p0 = Pos2::new(bx.left() + 3.0, bx.center().y);
            let p1 = Pos2::new(bx.center().x - 1.0, bx.bottom() - 3.5);
            let p2 = Pos2::new(bx.right() - 3.0, bx.top() + 3.0);
            ui.painter().line_segment([p0, p1], Stroke::new(1.6, ck));
            ui.painter().line_segment([p1, p2], Stroke::new(1.6, ck));
        }
    }

    let text_rect = Rect::from_min_max(Pos2::new(bx.right() + 5.0, rect.top()), rect.max);
    ui.painter().with_clip_rect(text_rect.intersect(ui.clip_rect())).galley(
        Pos2::new(bx.right() + 5.0, rect.center().y - galley.size().y * 0.5),
        galley,
        fg,
    );

    let ak_role = if spec.is_radio { Role::RadioButton } else { Role::CheckBox };
    let ak_name = spec.label.to_owned();
    let enabled = spec.enabled;
    let checked = spec.checked;
    resp.widget_info(move || WidgetInfo::selected(ak_role, enabled, checked, ak_name.clone()));

    let resp = show_domain_help_tooltip(ui, tokens, resp, spec.enabled, spec.disabled_reason, ellipsized, spec.label, custom_tip, spec.tooltip_mode);

    record_visible_viewport(
        ui,
        meta,
        &resp,
        FrameInspectEntryInput {
            widget_id: spec.widget_id,
            role: if spec.is_radio { "radio" } else { "checkbox" },
            label: spec.label,
            command_id: None,
            value: Some(spec.value),
            enabled: spec.enabled,
            disabled_reason: spec.disabled_reason,
            z_layer: spec.z_layer,
            ellipsized,
            full_label: ellipsized.then_some(spec.label),
        },
    );
    spec.enabled && resp.clicked()
}

/// Configuration for [`segmented_control`] (`docs/design-language.md` §7).
pub struct SegmentedOption<'a> {
    pub widget_id: &'a str,
    pub label: &'a str,
    pub tooltip: Option<&'a str>,
    pub value: Option<Value>,
}

/// Render an equal-width segmented control on a shared `surface_recessed` track with `FrameInspectMeta` recording.
pub fn segmented_control(
    ui: &mut Ui,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    options: &[SegmentedOption<'_>],
    selected: usize,
    enabled: bool,
    z_layer: ZLayer,
) -> Option<usize> {
    if options.is_empty() {
        return None;
    }
    let m = tokens.metrics;
    let count = options.len();
    let total_w = ui.available_width().max(m.min_hit_target_pt * (count as f32) + m.space_xs);
    let track_h = m.min_hit_target_pt + m.space_xs;
    let vis_clip = if meta.viewport_rect.is_positive() { ui.clip_rect().intersect(meta.viewport_rect) } else { ui.clip_rect() };
    let row_top = ui.cursor().top();
    if row_top >= vis_clip.bottom() || row_top + track_h <= vis_clip.top() {
        ui.allocate_space(Vec2::new(total_w, track_h));
        return None;
    }
    let (track_rect, _) = ui.allocate_exact_size(Vec2::new(total_w, track_h), Sense::hover());
    let track_r = CornerRadius::same(m.radius_md);
    let track_stroke =
        if matches!(tokens.mode, crate::theme::UiThemeMode::HighContrast) { Stroke::new(m.stroke_thin_pt, tokens.border) } else { Stroke::NONE };
    paint_rect_snapped(ui.painter(), track_rect, track_r, tokens.surface_recessed, track_stroke, StrokeKind::Inside);
    let inner = track_rect.shrink(m.space_xxs);
    let seg_w = (inner.width() / (count as f32)).max(m.min_hit_target_pt);
    let seg_r = nested_corner_radius(m.radius_md, m.space_xxs, tokens);
    let mut clicked = None;
    for (idx, opt) in options.iter().enumerate() {
        let seg_rect = Rect::from_min_size(Pos2::new(inner.left() + seg_w * (idx as f32), inner.top()), Vec2::new(seg_w, inner.height()));
        let mut resp =
            ui.interact(seg_rect, ui.make_persistent_id(("egui_shell.seg", opt.widget_id)), if enabled { Sense::click() } else { Sense::hover() });
        let is_sel = idx == selected;
        if is_sel {
            let border_col = if matches!(tokens.mode, crate::theme::UiThemeMode::HighContrast) { tokens.accent } else { tokens.card_edge };
            paint_rect_snapped(ui.painter(), seg_rect, seg_r, tokens.surface_card, Stroke::new(m.stroke_thin_pt, border_col), StrokeKind::Inside);
        } else if enabled && resp.hovered() {
            paint_rect_snapped(ui.painter(), seg_rect, seg_r, tokens.hover_bg, Stroke::NONE, StrokeKind::Inside);
        }
        let fg = if !enabled {
            tokens.text_disabled
        } else if is_sel {
            tokens.text_strong
        } else {
            tokens.text_primary
        };
        let (galley, ellipsized) =
            elided_galley(ui.painter(), opt.label, FontId::proportional(m.font_ui_body_pt), fg, (seg_w - m.space_md).max(8.0), false);
        ui.painter().with_clip_rect(seg_rect.shrink(m.space_xxs)).galley(
            Pos2::new(seg_rect.center().x - galley.size().x * 0.5, seg_rect.center().y - galley.size().y * 0.5),
            galley,
            fg,
        );
        let a11y_label = opt.label.to_owned();
        resp.widget_info(move || WidgetInfo::selected(Role::RadioButton, enabled, is_sel, a11y_label.clone()));
        resp = show_resolved_tooltip(ui, tokens, resp, enabled, None, ellipsized, opt.label, opt.tooltip, TooltipMode::Standard);
        record_visible_viewport(
            ui,
            meta,
            &resp,
            FrameInspectEntryInput {
                widget_id: opt.widget_id,
                role: "radio",
                label: opt.label,
                command_id: None,
                value: opt.value.clone().or_else(|| Some(json!({ "selected": is_sel }))),
                enabled,
                disabled_reason: None,
                z_layer,
                ellipsized,
                full_label: ellipsized.then_some(opt.label),
            },
        );
        if enabled && !is_sel && resp.clicked() {
            clicked = Some(idx);
        }
    }
    clicked
}

/// Specification for one tab inside [`underline_tab_bar`].
pub struct UnderlineTabSpec<'a> {
    pub widget_id: &'a str,
    pub label: &'a str,
    pub tooltip: Option<&'a str>,
}

/// Render borderless full-word underline panel tabs with a `2 pt` bottom accent indicator (`R20.2` / `R20.4`).
pub fn underline_tab_bar(
    ui: &mut Ui,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    tabs: &[UnderlineTabSpec<'_>],
    current: usize,
    z_layer: ZLayer,
) -> Option<usize> {
    if tabs.is_empty() {
        return None;
    }
    let m = tokens.metrics;
    let mut clicked = None;
    let avail_w = ui.available_width().max(m.min_hit_target_pt);
    let tab_h = m.min_toolbar_target_pt;
    let gap = m.space_md;
    let total_gaps = gap * (tabs.len().saturating_sub(1) as f32);
    let measured: Vec<f32> = tabs
        .iter()
        .map(|tab| {
            let g = ui.painter().layout_no_wrap(tab.label.to_owned(), FontId::proportional(m.font_ui_body_pt), tokens.text_primary);
            (g.size().x + m.space_xs).max(m.min_hit_target_pt)
        })
        .collect();
    let sum_w: f32 = measured.iter().sum::<f32>() + total_gaps;
    let compact = sum_w > avail_w;
    let font_pt = if compact { m.font_ui_small_pt } else { m.font_ui_body_pt };
    let used_gap = if compact { m.space_xs } else { gap };

    // Measure actual widths at `font_pt` and partition into rows strictly bounded by `avail_w`
    // so long localized tab labels wrap cleanly without widening the parent dock (`R10.55`).
    let tab_widths: Vec<f32> = tabs
        .iter()
        .map(|tab| {
            let g = ui.painter().layout_no_wrap(tab.label.to_owned(), FontId::proportional(font_pt), tokens.text_primary);
            (g.size().x + m.space_xs).max(m.min_hit_target_pt).min(avail_w)
        })
        .collect();
    let mut rows: Vec<Vec<usize>> = Vec::new();
    let mut cur_row: Vec<usize> = Vec::new();
    let mut cur_w = 0.0_f32;
    for (idx, &w) in tab_widths.iter().enumerate() {
        let next_w = if cur_row.is_empty() { w } else { cur_w + used_gap + w };
        if !cur_row.is_empty() && next_w > avail_w {
            rows.push(std::mem::take(&mut cur_row));
            cur_w = w;
            cur_row.push(idx);
        } else {
            cur_w = next_w;
            cur_row.push(idx);
        }
    }
    if !cur_row.is_empty() {
        rows.push(cur_row);
    }

    for row in rows {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = used_gap;
            for idx in row {
                let tab = &tabs[idx];
                let sel = idx == current;
                let w = tab_widths[idx];
                let (rect, mut resp) = ui.allocate_exact_size(Vec2::new(w, tab_h), Sense::click());
                let fg = if sel || resp.hovered() { tokens.text_strong } else { tokens.text_muted };
                if !sel && resp.hovered() {
                    paint_rect_snapped(
                        ui.painter(),
                        rect.shrink(m.space_xxs),
                        CornerRadius::same(m.radius_sm),
                        tokens.hover_bg,
                        Stroke::NONE,
                        StrokeKind::Inside,
                    );
                }
                let text_budget = (w - m.space_xs).max(m.space_md);
                let (galley, ellipsized) = elided_galley(ui.painter(), tab.label, FontId::proportional(font_pt), fg, text_budget, false);
                ui.painter().with_clip_rect(rect).galley(
                    Pos2::new(rect.center().x - galley.size().x * 0.5, rect.center().y - galley.size().y * 0.5 - 1.0),
                    galley,
                    fg,
                );
                if sel {
                    let bar_rect = Rect::from_min_max(Pos2::new(rect.left(), rect.bottom() - m.stroke_focus_pt), rect.right_bottom());
                    paint_rect_snapped(ui.painter(), bar_rect, CornerRadius::ZERO, tokens.accent, Stroke::NONE, StrokeKind::Inside);
                }
                let a11y_label = tab.label.to_owned();
                resp.widget_info(move || WidgetInfo::selected(Role::Tab, true, sel, a11y_label.clone()));
                if let Some(tip) = tab.tooltip {
                    resp = show_tooltip_for_control(&resp, tokens, tab.label, ellipsized, TooltipSpec::new(tab.label).with_summary(tip));
                } else if ellipsized {
                    resp = show_tooltip_for_control(&resp, tokens, tab.label, true, TooltipSpec::new(tab.label));
                }
                record_visible_viewport(
                    ui,
                    meta,
                    &resp,
                    FrameInspectEntryInput {
                        widget_id: tab.widget_id,
                        role: "tab",
                        label: tab.label,
                        command_id: None,
                        value: Some(json!({ "selected": sel })),
                        enabled: true,
                        disabled_reason: None,
                        z_layer,
                        ellipsized,
                        full_label: ellipsized.then_some(tab.label),
                    },
                );
                if resp.clicked() {
                    clicked = Some(idx);
                }
            }
        });
    }
    clicked
}

/// Record a widget in `meta` only when its interaction rect is visible in `ui.clip_rect()` and `meta.viewport_rect`.
pub(super) fn record_visible_viewport(ui: &Ui, meta: &mut FrameInspectMeta, resp: &Response, input: FrameInspectEntryInput<'_>) {
    let clipped = if meta.viewport_rect.is_positive() {
        resp.interact_rect.intersect(ui.clip_rect()).intersect(meta.viewport_rect)
    } else {
        resp.interact_rect.intersect(ui.clip_rect())
    };
    if clipped.is_positive() {
        meta.record_response(ui, resp, input);
    }
}

fn record_visible_viewport_ranked(ui: &Ui, meta: &mut FrameInspectMeta, resp: &Response, input: FrameInspectEntryInput<'_>, rank: ActionRank) {
    let clipped = if meta.viewport_rect.is_positive() {
        resp.interact_rect.intersect(ui.clip_rect()).intersect(meta.viewport_rect)
    } else {
        resp.interact_rect.intersect(ui.clip_rect())
    };
    if clipped.is_positive() {
        meta.record_ranked_response(ui, resp, input, rank);
    }
}

/// Record a widget in `meta` only when its interaction rect intersects `ui.clip_rect()`.
pub(super) fn record_if_visible(ui: &Ui, resp: &Response, meta: &mut FrameInspectMeta, input: FrameInspectEntryInput<'_>) {
    let clipped = resp.interact_rect.intersect(ui.clip_rect());
    if clipped.width() > 0.0 && clipped.height() > 0.0 {
        meta.record_response(ui, resp, input);
    }
}

/// Shared selectable pill button used across import/transform modals.
pub(super) fn choice_pill(ui: &mut Ui, tokens: &Tokens, label: &str, selected: bool, enabled: bool) -> Response {
    let mut text = egui::RichText::new(label);
    if selected {
        text = text.color(tokens.text_strong).strong();
    }
    ui.add_enabled(enabled, egui_button(ui, text, ButtonRole::Toggle, selected))
}

/// Configuration for [`modal_button`] (shared by `app_modals` and `graph_modals`).
pub(super) struct ModalButtonSpec<'a> {
    pub widget_id: &'a str,
    pub label: &'a str,
    pub command_id: Option<&'a str>,
    pub selected: bool,
    pub primary: bool,
    pub enabled: bool,
    pub disabled_reason: Option<&'a str>,
    pub ranked: bool,
}

/// Render an `egui::Button` for modal dialogs with `R15.10` token styling and `FrameInspectMeta` recording.
pub(super) fn modal_button(ui: &mut Ui, meta: &mut FrameInspectMeta, spec: ModalButtonSpec<'_>, tokens: &Tokens) -> Response {
    let btn = if spec.primary && spec.enabled {
        egui_button(ui, egui::RichText::new(spec.label).color(tokens.on_accent), ButtonRole::Primary, false)
    } else if spec.selected {
        egui_button(ui, spec.label, ButtonRole::Toggle, true)
    } else {
        egui_button(ui, spec.label, ButtonRole::Secondary, false)
    };
    let mut resp = ui.add_enabled(spec.enabled, btn);
    if let Some(reason) = spec.disabled_reason {
        resp = show_tooltip(&resp, tokens, TooltipSpec::new(spec.label).with_disabled_reason(reason));
    }
    let clipped = resp.interact_rect.intersect(ui.clip_rect());
    if clipped.width() > 0.0 && clipped.height() > 0.0 {
        let entry = FrameInspectEntryInput {
            widget_id: spec.widget_id,
            role: "button",
            label: spec.label,
            command_id: spec.command_id,
            value: Some(json!({ "selected": spec.selected })),
            enabled: spec.enabled,
            disabled_reason: spec.disabled_reason,
            z_layer: ZLayer::ModalDialog,
            ellipsized: false,
            full_label: None,
        };
        if spec.ranked {
            let rank = if spec.primary { ActionRank::Primary } else { ActionRank::Secondary };
            meta.record_ranked_response(ui, &resp, entry, rank);
        } else {
            meta.record_response(ui, &resp, entry);
        }
    }
    resp
}

/// Draw a dashed 4 pt / 3 pt rectangular outline around `rect` (used for High Contrast unfocused emphasis).
pub(super) fn paint_dashed_rect_stroke(painter: &egui::Painter, rect: egui::Rect, stroke: Stroke) {
    let r = rect.shrink(stroke.width * 0.5);
    if r.width() <= 0.0 || r.height() <= 0.0 {
        return;
    }
    let dash = 4.0_f32;
    let step = dash + 3.0_f32;
    let edges =
        [(r.left_top(), r.right_top()), (r.right_top(), r.right_bottom()), (r.right_bottom(), r.left_bottom()), (r.left_bottom(), r.left_top())];
    for (p0, p1) in edges {
        let delta = p1 - p0;
        let len = delta.length();
        if len <= f32::EPSILON {
            continue;
        }
        let dir = delta / len;
        let mut t = 0.0_f32;
        while t < len {
            let t1 = (t + dash).min(len);
            painter.line_segment([p0 + dir * t, p0 + dir * t1], stroke);
            t += step;
        }
    }
}

/// Render a borderless underline tab button of width `width_pt` with active `2.0 pt` accent underline.
#[allow(clippy::too_many_arguments)]
pub(super) fn underline_tab_button(
    ui: &mut Ui,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    widget_id: &str,
    label: &str,
    width_pt: f32,
    height_pt: f32,
    selected: bool,
    enabled: bool,
    value: Option<serde_json::Value>,
) -> (Response, bool) {
    let desired = egui::vec2(width_pt.max(tokens.metrics.min_hit_target_pt), height_pt.max(tokens.metrics.min_hit_target_pt));
    let (rect, mut resp) = ui.allocate_exact_size(desired, if enabled { egui::Sense::click() } else { egui::Sense::hover() });
    let hovered = enabled && resp.hovered();
    if ui.is_rect_visible(rect) {
        let bg = if hovered { tokens.hover_bg } else { Color32::TRANSPARENT };
        if bg != Color32::TRANSPARENT {
            paint_rect_snapped(ui.painter(), rect, CornerRadius::same(tokens.metrics.radius_sm), bg, Stroke::NONE, StrokeKind::Inside);
        }
        let text_color = if !enabled {
            tokens.text_disabled
        } else if selected {
            tokens.text_strong
        } else if hovered {
            tokens.text_primary
        } else {
            tokens.text_muted
        };
        let font_id = if selected && super::fonts::has_bold_font(ui.ctx()) {
            FontId::new(tokens.metrics.font_ui_body_pt, egui::FontFamily::Name(super::fonts::BOLD_FONT_FAMILY.into()))
        } else {
            FontId::proportional(tokens.metrics.font_ui_body_pt)
        };
        let pad_x = tokens.metrics.space_sm.max(8.0);
        let max_text_w = (rect.width() - pad_x * 2.0).max(8.0);
        let (galley, elided) = elided_galley(ui.painter(), label, font_id, text_color, max_text_w, false);
        let text_pos = egui::Pos2::new(rect.left() + pad_x, rect.center().y - galley.size().y * 0.5);
        ui.painter().galley(text_pos, galley, text_color);
        if selected {
            let line_h = tokens.metrics.stroke_focus_pt;
            let bar_rect = egui::Rect::from_min_max(
                egui::Pos2::new(rect.left() + pad_x * 0.5, rect.bottom() - line_h),
                egui::Pos2::new(rect.right() - pad_x * 0.5, rect.bottom()),
            );
            paint_rect_snapped(ui.painter(), bar_rect, CornerRadius::ZERO, tokens.accent, Stroke::NONE, StrokeKind::Inside);
        }
        if elided {
            resp = show_tooltip(&resp, tokens, TooltipSpec::new(label));
        }
        resp.widget_info(|| WidgetInfo::selected(Role::Tab, enabled, selected, label));
        record_if_visible(
            ui,
            &resp,
            meta,
            FrameInspectEntryInput {
                widget_id,
                role: "tab",
                label,
                command_id: None,
                value: Some(value.unwrap_or_else(|| json!({ "selected": selected }))),
                enabled,
                disabled_reason: (!enabled).then_some("disabled"),
                z_layer: ZLayer::Workspace,
                ellipsized: elided,
                full_label: elided.then_some(label),
            },
        );
    } else {
        resp.widget_info(|| WidgetInfo::selected(Role::Tab, enabled, selected, label));
    }
    let clicked = enabled && resp.clicked();
    (resp, clicked)
}

/// Render a modal tab button with `Role::Tab` AccessKit info and `FrameInspectMeta` recording.
pub(super) fn modal_tab(ui: &mut Ui, meta: &mut FrameInspectMeta, widget_id: &str, label: &str, selected: bool, tokens: &Tokens) -> Response {
    let resting_fill = if matches!(tokens.mode, crate::theme::UiThemeMode::HighContrast) { tokens.surface_card } else { Color32::TRANSPARENT };
    let btn =
        egui::Button::new(label).fill(if selected { tokens.active_bg } else { resting_fill }).stroke(control_stroke(tokens, true, selected, false));
    let resp = ui.add(btn);
    resp.widget_info(|| WidgetInfo::selected(Role::Tab, true, selected, label));
    record_if_visible(
        ui,
        &resp,
        meta,
        FrameInspectEntryInput {
            widget_id,
            role: "tab",
            label,
            command_id: None,
            value: Some(json!({ "selected": selected })),
            enabled: true,
            disabled_reason: None,
            z_layer: ZLayer::ModalDialog,
            ellipsized: false,
            full_label: None,
        },
    );
    resp
}

/// Record a modal checkbox response into `meta` when visible.
pub(super) fn record_modal_checkbox(ui: &Ui, resp: &Response, meta: &mut FrameInspectMeta, widget_id: &str, label: &str, checked: bool) {
    record_modal_checkbox_enabled(ui, resp, meta, widget_id, label, checked, true, None);
}

/// Record a modal checkbox response with explicit enablement metadata when visible.
#[allow(clippy::too_many_arguments)]
pub(super) fn record_modal_checkbox_enabled(
    ui: &Ui,
    resp: &Response,
    meta: &mut FrameInspectMeta,
    widget_id: &str,
    label: &str,
    checked: bool,
    enabled: bool,
    disabled_reason: Option<&str>,
) {
    record_if_visible(
        ui,
        resp,
        meta,
        FrameInspectEntryInput {
            widget_id,
            role: "checkbox",
            label,
            command_id: None,
            value: Some(Value::Bool(checked)),
            enabled,
            disabled_reason,
            z_layer: ZLayer::ModalDialog,
            ellipsized: false,
            full_label: None,
        },
    );
}

/// Record a modal text input response with `Role::TextInput` AccessKit info when visible.
pub(super) fn record_modal_input(ui: &Ui, resp: &Response, meta: &mut FrameInspectMeta, widget_id: &str, label: &str, text: &str, enabled: bool) {
    let ak_lbl = label.to_owned();
    resp.widget_info(move || WidgetInfo::labeled(Role::TextInput, enabled, ak_lbl.clone()));
    record_if_visible(
        ui,
        resp,
        meta,
        FrameInspectEntryInput {
            widget_id,
            role: "textbox",
            label,
            command_id: None,
            value: Some(Value::String(text.to_owned())),
            enabled,
            disabled_reason: None,
            z_layer: ZLayer::ModalDialog,
            ellipsized: false,
            full_label: None,
        },
    );
}

/// Record a modal static text label into `meta`.
pub(super) fn record_modal_text(ui: &Ui, resp: &Response, meta: &mut FrameInspectMeta, widget_id: &str, text: &str) {
    meta.record_modal_response(
        ui,
        resp,
        FrameInspectEntryInput {
            widget_id,
            role: "text",
            label: text,
            command_id: None,
            value: None,
            enabled: true,
            disabled_reason: None,
            z_layer: ZLayer::ModalDialog,
            ellipsized: false,
            full_label: None,
        },
    );
}

/// Record a rendered widget response into [`FrameInspectMeta`] when visible in the viewport clip.
#[allow(clippy::too_many_arguments)]
pub(super) fn record_widget(
    ui: &Ui,
    meta: &mut FrameInspectMeta,
    resp: &Response,
    widget_id: &str,
    role: &str,
    label: &str,
    command_id: Option<&str>,
    value: Option<Value>,
    enabled: bool,
    disabled_reason: Option<&str>,
    z_layer: ZLayer,
    ellipsized: bool,
    full_label: Option<&str>,
) {
    record_visible_viewport(
        ui,
        meta,
        resp,
        FrameInspectEntryInput { widget_id, role, label, command_id, value, enabled, disabled_reason, z_layer, ellipsized, full_label },
    );
}

/// Configuration for [`show_scrolled_modal`], used by `app_modals` dialogs.
pub(super) struct ScrolledModalCfg<'a> {
    pub tokens: &'a Tokens,
    pub modal_id: egui::Id,
    pub scroll_id: &'a str,
    pub widget_id: &'a str,
    pub title: &'a str,
    pub inner_w: f32,
    pub max_h: f32,
    pub body_w: f32,
    pub body_max_h: f32,
    pub footer_separator: bool,
}

/// Show a standard heading + vertical scroll body + optional separator + footer modal with `Role::Dialog` capture.
///
/// Threads `shared: &mut S` sequentially through `header_extra`, `body_fn`, and `footer_fn` so all three
/// phases can mutate dialog state and `PendingUiIntents` without closure borrow conflicts.
pub(super) fn show_scrolled_modal<S, H, B, F>(
    ctx: &Context,
    meta: &mut FrameInspectMeta,
    cfg: ScrolledModalCfg<'_>,
    shared: &mut S,
    header_extra: H,
    body_fn: B,
    footer_fn: F,
) -> ModalCaptureReport
where
    H: FnOnce(&mut Ui, &mut FrameInspectMeta, &mut S),
    B: FnOnce(&mut Ui, &mut FrameInspectMeta, &mut S),
    F: FnOnce(&mut Ui, &mut FrameInspectMeta, &mut S),
{
    let modal_resp = egui::Modal::new(cfg.modal_id).backdrop_color(cfg.tokens.scrim).show(ctx, |ui| {
        ui.set_min_width(cfg.inner_w);
        ui.set_max_width(cfg.inner_w);
        ui.set_max_height(cfg.max_h);
        apply_platform_scroll_style(ui, cfg.tokens);

        ui.heading(cfg.title);
        ui.add_space(cfg.tokens.metrics.space_md);
        header_extra(ui, meta, shared);
        ui.add_space(cfg.tokens.metrics.space_lg);

        egui::ScrollArea::vertical()
            .id_salt(cfg.scroll_id)
            .max_height(cfg.body_max_h)
            .auto_shrink([false, true])
            .scroll_bar_visibility(ScrollBarVisibility::AlwaysVisible)
            .show(ui, |ui| {
                ui.set_width(cfg.body_w);
                ui.set_max_width(cfg.body_w);
                body_fn(ui, meta, shared);
            });

        if cfg.footer_separator {
            ui.add_space(cfg.tokens.metrics.space_lg);
            ui.separator();
            ui.add_space(cfg.tokens.metrics.space_sm);
        } else {
            ui.add_space(cfg.tokens.metrics.space_lg);
        }
        footer_fn(ui, meta, shared);
    });

    modal_resp.response.widget_info(|| WidgetInfo::labeled(Role::Dialog, true, cfg.title));
    finalize_egui_modal_response(
        ctx,
        &modal_resp,
        ModalCaptureSpec { widget_id: cfg.widget_id, title: cfg.title, z_dialog: ZLayer::ModalDialog },
        meta,
    )
}

/// Configuration for [`link_button`] (canonical borderless clickable text link, `R20.14`).
pub(crate) struct LinkButtonSpec<'a> {
    pub widget_id: &'a str,
    pub label: &'a str,
    pub font_size: f32,
    pub command_id: Option<&'a str>,
    pub value: Option<Value>,
    pub enabled: bool,
    pub disabled_reason: Option<&'a str>,
    pub tooltip: Option<TooltipSpec<'a>>,
    pub z_layer: ZLayer,
    /// Minimum allocated width (for uniform-width menu rows such as the search dropdown footer).
    pub min_width: Option<f32>,
    /// Optional maximum width before single-line ellipsis truncation.
    pub max_width: Option<f32>,
    /// Minimum allocated height (`>= 24.0 pt` per WCAG 2.5.8).
    pub min_height: f32,
    /// Horizontal text padding inside the link target (`>= 0.0`).
    pub pad_x: f32,
    /// Whether to center text inside the allocated hit target.
    pub center_text: bool,
    /// Whether to record this control in [`FrameInspectMeta`].
    pub record_in_meta: bool,
    /// Structured role label in [`FrameInspectMeta`] (defaults to `"link"`).
    pub meta_role: &'a str,
    /// Tooltip scheduling mode (`Standard` or `ModalAlwaysOpen`).
    pub tooltip_mode: TooltipMode,
}

impl<'a> LinkButtonSpec<'a> {
    /// Create a canonical clickable link button specification (`widget_id`, `label`, `z_layer`).
    #[must_use]
    pub(crate) const fn new(widget_id: &'a str, label: &'a str, z_layer: ZLayer) -> Self {
        Self {
            widget_id,
            label,
            font_size: 13.0,
            command_id: None,
            value: None,
            enabled: true,
            disabled_reason: None,
            tooltip: None,
            z_layer,
            min_width: None,
            max_width: None,
            min_height: 24.0,
            pad_x: 4.0,
            center_text: false,
            record_in_meta: true,
            meta_role: "link",
            tooltip_mode: TooltipMode::Standard,
        }
    }
}

/// Render a canonical borderless clickable text link (`R20.14`):
/// blue [`Tokens::text_link`] foreground, `PointingHand` cursor, hover/focus underline,
/// `>= 24 pt` target height, AccessKit `Role::Link`, structured tooltip, and [`FrameInspectMeta`] entry.
pub(crate) fn link_button(ui: &mut Ui, tokens: &Tokens, meta: &mut FrameInspectMeta, spec: LinkButtonSpec<'_>) -> Response {
    let fg = if spec.enabled { tokens.text_link } else { tokens.text_disabled };
    let hit_h = spec.min_height.max(tokens.metrics.min_hit_target_pt.max(24.0));
    let avail_w = spec.max_width.map_or_else(|| ui.available_width().max(24.0), |mw| mw.max(24.0));
    let pad_x = spec.pad_x.max(0.0);
    let layout_max_w = (avail_w - pad_x * 2.0).max(12.0);
    let (galley, ellipsized) = elided_galley(ui.painter(), spec.label, FontId::proportional(spec.font_size), fg, layout_max_w, false);

    let natural_w = galley.size().x + pad_x * 2.0;
    let mut alloc_w = natural_w.max(spec.min_width.unwrap_or(0.0));
    if let Some(max_w) = spec.max_width {
        alloc_w = alloc_w.min(max_w.max(spec.min_width.unwrap_or(0.0)));
    }
    let (rect, mut resp) = ui.allocate_exact_size(Vec2::new(alloc_w.max(1.0), hit_h), if spec.enabled { Sense::click() } else { Sense::hover() });
    resp = if spec.enabled { resp.on_hover_cursor(egui::CursorIcon::PointingHand) } else { resp.on_hover_cursor(egui::CursorIcon::Default) };

    let text_x = if spec.center_text { rect.left() + ((rect.width() - galley.size().x) * 0.5).max(pad_x) } else { rect.left() + pad_x };
    let text_y = rect.center().y - galley.size().y * 0.5;
    let text_pos = Pos2::new(text_x, text_y);
    let visible = rect.intersect(ui.clip_rect());
    if visible.is_positive() {
        let painter = ui.painter().with_clip_rect(visible);
        painter.galley(text_pos, galley.clone(), fg);
        if spec.enabled && (resp.hovered() || resp.has_focus()) {
            let underline_y = (text_y + galley.size().y - 0.5).min(rect.bottom() - 1.0);
            painter.line_segment([Pos2::new(text_x, underline_y), Pos2::new(text_x + galley.size().x, underline_y)], Stroke::new(1.0, fg));
        }
        if resp.has_focus() {
            paint_focus_ring_snapped(&painter, rect.shrink(1.0), CornerRadius::same(tokens.metrics.radius_sm), tokens);
        }
    }

    let a11y_label = spec.label.to_owned();
    let a11y_enabled = spec.enabled;
    resp.widget_info(move || WidgetInfo::labeled(Role::Link, a11y_enabled, a11y_label.clone()));

    resp = if let Some(tip_spec) = spec.tooltip {
        let final_tip = if !spec.enabled {
            if let Some(reason) = spec.disabled_reason.map(str::trim).filter(|s| !s.is_empty()) {
                tip_spec.with_disabled_reason(reason)
            } else {
                tip_spec
            }
        } else {
            tip_spec
        };
        show_tooltip_for_control_with_mode(&resp, tokens, spec.label, ellipsized, final_tip, spec.tooltip_mode)
    } else {
        show_resolved_tooltip(ui, tokens, resp, spec.enabled, spec.disabled_reason, ellipsized, spec.label, None, spec.tooltip_mode)
    };

    if spec.record_in_meta {
        record_visible_viewport(
            ui,
            meta,
            &resp,
            FrameInspectEntryInput {
                widget_id: spec.widget_id,
                role: spec.meta_role,
                label: spec.label,
                command_id: spec.command_id,
                value: spec.value,
                enabled: spec.enabled,
                disabled_reason: (!spec.enabled).then_some(spec.disabled_reason).flatten(),
                z_layer: spec.z_layer,
                ellipsized,
                full_label: ellipsized.then_some(spec.label),
            },
        );
    }

    resp
}

/// Configuration for [`render_analysis_param_footer`] (`R10.45`).
pub(in crate::egui_shell) struct AnalysisParamFooterSpec<'a> {
    pub locale: &'a str,
    pub is_create_mode: bool,
    pub show_save_default: bool,
    pub saved_as_default: bool,
    pub show_method_reference: bool,
    pub method_reference_open: bool,
    pub ok_enablement: ControlEnablement,
    pub apply_enablement: ControlEnablement,
}

/// Action emitted by [`render_analysis_param_footer`] (`R10.45`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::egui_shell) enum AnalysisParamFooterAction {
    None,
    Cancel,
    SaveDefault,
    ToggleMethodReference,
    Apply,
    Commit,
}

#[allow(clippy::too_many_arguments)]
fn render_analysis_footer_button(
    ui: &mut Ui,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    widget_id: &str,
    label: &str,
    tooltip: Option<&str>,
    primary: bool,
    selected: bool,
    enablement: &ControlEnablement,
) -> bool {
    let min_w: f32 = if primary { 92.0 } else { 66.0 };
    let max_w = (ui.available_width() - 4.0).max(48.0);
    let role = if primary {
        ButtonRole::Primary
    } else if selected {
        ButtonRole::Toggle
    } else {
        ButtonRole::Secondary
    };
    let (_, clicked) = button(
        ui,
        tokens,
        Some(meta),
        role,
        ButtonSpec {
            widget_id,
            label,
            tooltip,
            width: ButtonWidth::FitText { min_w, max_w, pad_x: 18.0 },
            height: 25.0,
            font_size: tokens.metrics.font_ui_body_pt,
            selected,
            enabled: enablement.enabled,
            disabled_reason: enablement.disabled_reason.as_deref(),
            z_layer: ZLayer::ModalDialog,
            skip_offscreen: true,
            ..ButtonSpec::new(label)
        },
    );
    clicked
}

/// Render the unified analysis parameter dialog footer (`R10.45`, `R10.60`, `I5.1`).
///
/// Canonical left-to-right order (`I5.1`):
/// `[Save as Default] · [Method Reference]        Cancel · [Apply] · Primary`
///
/// - Create mode (`is_create_mode == true`): Primary = **Run Analysis**, Apply omitted.
/// - Edit mode (`is_create_mode == false`): Apply (**Apply**) + Primary (**OK**).
/// - Wide (`>= 640 pt`): leading `[Save as Default] · [Method Reference]`, trailing `Cancel · [Apply] · Primary`.
/// - Compact (`< 640 pt`): `horizontal_wrapped` in the exact same order.
pub(in crate::egui_shell) fn render_analysis_param_footer(
    ui: &mut Ui,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    spec: &AnalysisParamFooterSpec<'_>,
) -> AnalysisParamFooterAction {
    let enabled = ControlEnablement::enabled();
    let cancel_lbl = tr(spec.locale, "btn.cancel");
    let save_lbl = tr(spec.locale, if spec.saved_as_default { "dialog.analysis.saved_default" } else { "dialog.analysis.save_default" });
    let save_tip = "Saves analysis method, test options, confidence level, and P-value formatting as the default for new future analyses (does not store dataset selections or custom titles).";
    let method_ref_lbl = tr(spec.locale, "dialog.analysis.method_ref");
    let apply_lbl = tr(spec.locale, "btn.apply");
    let primary_lbl = tr(spec.locale, if spec.is_create_mode { "dialog.analysis.run_analysis" } else { "btn.ok" });

    let mut action = AnalysisParamFooterAction::None;

    let gap = ui.spacing().item_spacing.x;
    let measure_btn = |lbl: &str, primary: bool| -> f32 {
        let min_w: f32 = if primary { 92.0 } else { 66.0 };
        let g = ui.ctx().fonts_mut(|f| f.layout_no_wrap(lbl.to_owned(), FontId::proportional(tokens.metrics.font_ui_body_pt), tokens.text_primary));
        (g.size().x + 18.0).max(min_w)
    };
    let mut needed_w = measure_btn(cancel_lbl, false) + gap + measure_btn(primary_lbl, true);
    if !spec.is_create_mode {
        needed_w += measure_btn(apply_lbl, false) + gap;
    }
    if spec.show_save_default {
        needed_w += measure_btn(save_lbl, false) + gap;
    }
    if spec.show_method_reference {
        needed_w += measure_btn(method_ref_lbl, false) + gap;
    }
    let avail_w = ui.available_width();
    if avail_w < 640.0 || needed_w + 16.0 > avail_w {
        ui.horizontal_wrapped(|ui| {
            if spec.show_save_default
                && render_analysis_footer_button(
                    ui,
                    tokens,
                    meta,
                    "dialog.button.save_default",
                    save_lbl,
                    Some(save_tip),
                    false,
                    spec.saved_as_default,
                    &enabled,
                )
            {
                action = AnalysisParamFooterAction::SaveDefault;
            }
            if spec.show_method_reference
                && render_analysis_footer_button(
                    ui,
                    tokens,
                    meta,
                    "dialog.button.method_ref",
                    method_ref_lbl,
                    None,
                    false,
                    spec.method_reference_open,
                    &enabled,
                )
            {
                action = AnalysisParamFooterAction::ToggleMethodReference;
            }
            if render_analysis_footer_button(ui, tokens, meta, "modal.cancel", cancel_lbl, None, false, false, &enabled) {
                action = AnalysisParamFooterAction::Cancel;
            }
            if !spec.is_create_mode
                && render_analysis_footer_button(ui, tokens, meta, "modal.apply", apply_lbl, None, false, false, &spec.apply_enablement)
            {
                action = AnalysisParamFooterAction::Apply;
            }
            if render_analysis_footer_button(ui, tokens, meta, "modal.ok", primary_lbl, None, true, false, &spec.ok_enablement) {
                action = AnalysisParamFooterAction::Commit;
            }
        });
    } else {
        ui.horizontal(|ui| {
            if spec.show_save_default
                && render_analysis_footer_button(
                    ui,
                    tokens,
                    meta,
                    "dialog.button.save_default",
                    save_lbl,
                    Some(save_tip),
                    false,
                    spec.saved_as_default,
                    &enabled,
                )
            {
                action = AnalysisParamFooterAction::SaveDefault;
            }
            if spec.show_method_reference
                && render_analysis_footer_button(
                    ui,
                    tokens,
                    meta,
                    "dialog.button.method_ref",
                    method_ref_lbl,
                    None,
                    false,
                    spec.method_reference_open,
                    &enabled,
                )
            {
                action = AnalysisParamFooterAction::ToggleMethodReference;
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if render_analysis_footer_button(ui, tokens, meta, "modal.ok", primary_lbl, None, true, false, &spec.ok_enablement) {
                    action = AnalysisParamFooterAction::Commit;
                }
                if !spec.is_create_mode
                    && render_analysis_footer_button(ui, tokens, meta, "modal.apply", apply_lbl, None, false, false, &spec.apply_enablement)
                {
                    action = AnalysisParamFooterAction::Apply;
                }
                if render_analysis_footer_button(ui, tokens, meta, "modal.cancel", cancel_lbl, None, false, false, &enabled) {
                    action = AnalysisParamFooterAction::Cancel;
                }
            });
        });
    }

    action
}
