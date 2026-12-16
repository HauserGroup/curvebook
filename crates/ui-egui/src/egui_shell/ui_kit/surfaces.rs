//! Pixel-snapped surface painting, elevation shadows, scroll styling, and elided galley helpers.

use super::{Arc, Color32, CornerRadius, ElevationSpec, FontId, Galley, Pos2, Rect, Response, SafeClamp, Stroke, StrokeKind, Tokens, Ui};

/// Single-line elided [`Galley`] builder (`max_rows: 1`, `…` overflow).
#[must_use]
pub(in crate::egui_shell) fn elided_galley(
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

/// Cached cap-height midpoint (in galley-local logical points, measured from `"H"`) for
/// `font_id`, `line_height`, `valign`, `first_row_min_height`, and `pixels_per_point` (`V5.8`).
fn cap_height_center_y(
    painter: &egui::Painter,
    font_id: &FontId,
    line_height: Option<f32>,
    valign: egui::Align,
    first_row_min_height: f32,
    round_output_to_gui: bool,
) -> Option<f32> {
    if !font_id.size.is_finite() || font_id.size <= 0.0 {
        return None;
    }
    let norm_line_h = line_height.filter(|h| h.is_finite() && *h > 0.0);
    let norm_min_h = if first_row_min_height.is_finite() && first_row_min_height > 0.0 { first_row_min_height } else { 0.0 };
    let valign_tag = match valign {
        egui::Align::Min => 0_u8,
        egui::Align::Center => 1_u8,
        egui::Align::Max => 2_u8,
    };
    let ppp = painter.pixels_per_point();
    let pass_nr = painter.ctx().cumulative_pass_nr();
    let cache_id = egui::Id::unique((
        "curvebook.ui_kit.cap_height_center_y",
        &font_id.family,
        font_id.size.to_bits(),
        norm_line_h.map(f32::to_bits),
        valign_tag,
        norm_min_h.to_bits(),
        round_output_to_gui,
        ppp.to_bits(),
    ));
    if let Some((cached_pass, cached_val)) = painter.ctx().data(|d| d.get_temp::<(u64, Option<f32>)>(cache_id))
        && cached_pass == pass_nr
    {
        return cached_val;
    }

    let fmt = egui::TextFormat { font_id: font_id.clone(), line_height: norm_line_h, valign, ..Default::default() };
    let mut job = egui::text::LayoutJob::single_section(String::from("H"), fmt);
    job.first_row_min_height = norm_min_h;
    job.round_output_to_gui = round_output_to_gui;
    let ref_galley = painter.layout_job(job);
    let bounds = ref_galley.mesh_bounds;
    let measured = (bounds.is_finite() && bounds.height() > 0.0).then(|| bounds.center().y);
    painter.ctx().data_mut(|d| d.insert_temp(cache_id, (pass_nr, measured)));
    measured
}

/// Compute the top-left `y` coordinate to vertically centre a single-line [`Galley`]
/// inside `rect` on the active font's fixed cap height (`V5.8`, `V4.11`, `V6.7`).
///
/// Measures a fixed capital reference (`"H"`) for the galley's `FontId` (cached per pass
/// and scale factor on the `egui::Context`) instead of per-string `mesh_bounds` or the full
/// line box, so sibling labels with and without descenders (`Both` / `Upper` / `Lower`,
/// `px` / `mm` / `in`) share an identical baseline and capitals sit centred on the control.
/// Falls back to `galley.size().y * 0.5` only when `"H"` has empty or non-finite bounds.
#[must_use]
pub(in crate::egui_shell) fn centered_singleline_text_y(painter: &egui::Painter, rect: Rect, galley: &Galley) -> f32 {
    let ppp = painter.pixels_per_point();
    let snapped_rect = snap_rect_px(rect, ppp);
    let center_offset = galley
        .job
        .sections
        .first()
        .and_then(|sec| {
            cap_height_center_y(
                painter,
                &sec.format.font_id,
                sec.format.line_height,
                sec.format.valign,
                galley.job.first_row_min_height,
                galley.job.round_output_to_gui,
            )
        })
        .unwrap_or_else(|| galley.size().y * 0.5);
    snap_px(snapped_rect.center().y - center_offset, ppp)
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

/// Resolve the Tier-2 floating surface border (`border` crisp neutral rim across all themes, `V3.3`).
#[must_use]
pub(in crate::egui_shell) const fn float_edge_color(tokens: &Tokens) -> Color32 {
    tokens.border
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

/// Saved `egui::Style` scrollbar/widget fill fields for [`apply_muted_scroll_visuals`].
#[derive(Clone, Copy)]
pub(in crate::egui_shell) struct SavedScrollVisuals {
    inactive_bg: Color32,
    hovered_bg: Color32,
    active_bg: Color32,
    scroll: egui::style::ScrollStyle,
}

impl SavedScrollVisuals {
    /// Restore `ui`'s resting widget fills and scroll style inside and after a `ScrollArea`.
    pub(in crate::egui_shell) fn restore(self, ui: &mut Ui) {
        let style = ui.style_mut();
        style.visuals.widgets.inactive.bg_fill = self.inactive_bg;
        style.visuals.widgets.hovered.bg_fill = self.hovered_bg;
        style.visuals.widgets.active.bg_fill = self.active_bg;
        style.spacing.scroll = self.scroll;
    }
}

/// Apply platform-native thin scrollbar styling to `ui` (`V4.9`), preserving visible resting
/// thumbs when `widgets.inactive.bg_fill` is transparent (`V3.6`).
pub(in crate::egui_shell) fn apply_platform_scroll_style(ui: &mut Ui, tokens: &Tokens) {
    let scroll = tokens.scroll_style_for_visuals(&ui.style().visuals, cfg!(target_os = "macos"));
    ui.style_mut().spacing.scroll = scroll;
}

/// Apply slim muted neutral scrollbar visuals (`V4.9`: `border` at rest -> `text_muted` on hover ->
/// `text_primary` while dragging, `foreground_color = false`, `9 pt` hover grab target) before
/// constructing a `ScrollArea`.
///
/// Call [`SavedScrollVisuals::restore`] at the top of the `ScrollArea`'s inner closure and again
/// after the `ScrollArea` returns so inner widgets retain transparent resting visuals (`V3.6`) and
/// any nested unwrapped `ScrollArea` keeps visible fallback thumbs.
#[must_use]
pub(in crate::egui_shell) fn apply_muted_scroll_visuals(ui: &mut Ui, tokens: &Tokens) -> SavedScrollVisuals {
    let saved = SavedScrollVisuals {
        inactive_bg: ui.style().visuals.widgets.inactive.bg_fill,
        hovered_bg: ui.style().visuals.widgets.hovered.bg_fill,
        active_bg: ui.style().visuals.widgets.active.bg_fill,
        scroll: ui.style().spacing.scroll,
    };
    let style = ui.style_mut();
    style.spacing.scroll = tokens.platform_scroll_style();
    style.spacing.scroll.foreground_color = false;
    style.visuals.widgets.inactive.bg_fill = tokens.border;
    style.visuals.widgets.hovered.bg_fill = tokens.text_muted;
    style.visuals.widgets.active.bg_fill = tokens.text_primary;
    saved
}

/// Paint subtle non-intrusive edge overflow cues when clipped content continues below or right of
/// `inner_rect` on platforms whose dormant overlay scrollbars hide at rest (`R10.65` #5.1, `V4.9`).
pub fn paint_scroll_overflow_cue_for_platform(
    ui: &Ui,
    tokens: &Tokens,
    inner_rect: Rect,
    content_size: egui::Vec2,
    offset: egui::Vec2,
    is_macos: bool,
) {
    if !is_macos || !inner_rect.is_positive() {
        return;
    }
    let cue_color = if matches!(tokens.mode, crate::theme::UiThemeMode::HighContrast) { tokens.border } else { tokens.divider };
    let stroke = Stroke::new(tokens.metrics.stroke_thin_pt, cue_color);
    let clipped_bottom = content_size.y > inner_rect.height() + 1.0 && offset.y < content_size.y - inner_rect.height() - 1.0;
    if clipped_bottom {
        paint_hline_snapped(ui.painter(), inner_rect.left(), inner_rect.right(), inner_rect.bottom(), stroke);
    }
    let clipped_right = content_size.x > inner_rect.width() + 1.0 && offset.x < content_size.x - inner_rect.width() - 1.0;
    if clipped_right {
        paint_vline_snapped(ui.painter(), inner_rect.right(), inner_rect.top(), inner_rect.bottom(), stroke);
    }
}

/// Paint macOS overlay overflow cues for the current host OS (`R10.65` #5.1, `V4.9`).
pub(in crate::egui_shell) fn paint_scroll_overflow_cue(ui: &Ui, tokens: &Tokens, inner_rect: Rect, content_size: egui::Vec2, offset: egui::Vec2) {
    paint_scroll_overflow_cue_for_platform(ui, tokens, inner_rect, content_size, offset, cfg!(target_os = "macos"));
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
