//! Pixel-snapped surface painting, elevation shadows, scroll styling, and elided galley helpers.

use super::{Color32, CornerRadius, ElevationSpec, Rect, Response, SafeClamp, Stroke, StrokeKind, Tokens, Ui};

pub use crate::snap::{centered_singleline_text_y, elided_galley};
pub use crate::snap::{
    paint_hline_snapped, paint_rect_snapped, paint_rect_stroke_snapped, paint_vline_snapped, snap_line_center_px, snap_px, snap_rect_px, snap_stroke,
    snap_stroke_px,
};

/// Resolve the Tier-1 card hairline color (`card_edge`, or `border` in `HighContrast`).
#[must_use]
pub const fn card_edge_color(tokens: &Tokens) -> Color32 {
    if matches!(tokens.mode, crate::theme::UiThemeMode::HighContrast) { tokens.border } else { tokens.card_edge }
}

/// Resolve the Tier-2 floating surface border (`border` crisp neutral rim across all themes, `V3.3`).
#[must_use]
pub const fn float_edge_color(tokens: &Tokens) -> Color32 {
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
pub fn show_elevated_frame<R>(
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
pub fn show_card_frame<R>(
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
pub fn show_float_frame<R>(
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
pub struct SavedScrollVisuals {
    inactive_bg: Color32,
    hovered_bg: Color32,
    active_bg: Color32,
    scroll: egui::style::ScrollStyle,
}

impl SavedScrollVisuals {
    /// Restore `ui`'s resting widget fills and scroll style inside and after a `ScrollArea`.
    pub fn restore(self, ui: &mut Ui) {
        let style = ui.style_mut();
        style.visuals.widgets.inactive.bg_fill = self.inactive_bg;
        style.visuals.widgets.hovered.bg_fill = self.hovered_bg;
        style.visuals.widgets.active.bg_fill = self.active_bg;
        style.spacing.scroll = self.scroll;
    }
}

/// Apply platform-native thin scrollbar styling to `ui` (`V4.9`), preserving visible resting
/// thumbs when `widgets.inactive.bg_fill` is transparent (`V3.6`).
pub fn apply_platform_scroll_style(ui: &mut Ui, tokens: &Tokens) {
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
pub fn apply_muted_scroll_visuals(ui: &mut Ui, tokens: &Tokens) -> SavedScrollVisuals {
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

/// Paint a 4-step soft shadow gradient fade along the bottom or right edge of `inner_rect`
/// (`12 pt` = `tokens.metrics.space_lg`, derived from `tokens.elevation_card.key.color`, `V2.1`, `V4.9`).
fn paint_edge_overflow_fade(painter: &egui::Painter, tokens: &Tokens, inner_rect: Rect, vertical_bottom: bool) {
    if matches!(tokens.mode, crate::theme::UiThemeMode::HighContrast) {
        return;
    }
    let base = tokens.elevation_card.key.color;
    if base.a() == 0 {
        return;
    }
    let avail = if vertical_bottom { inner_rect.height() } else { inner_rect.width() };
    let fade_len = tokens.metrics.space_lg.min(avail * 0.5);
    if fade_len < 2.0 {
        return;
    }
    const STEPS: [(u8, f32); 4] = [(0, 0.22), (1, 0.45), (2, 0.72), (3, 1.0)];
    let step_len = fade_len / 4.0;
    for (idx, weight) in STEPS {
        let is_last = idx == 3;
        let band_rect = if vertical_bottom {
            let y0 = inner_rect.bottom() - fade_len + f32::from(idx) * step_len;
            let y1 = if is_last { inner_rect.bottom() } else { y0 + step_len };
            Rect::from_min_max(egui::pos2(inner_rect.left(), y0), egui::pos2(inner_rect.right(), y1))
        } else {
            let x0 = inner_rect.right() - fade_len + f32::from(idx) * step_len;
            let x1 = if is_last { inner_rect.right() } else { x0 + step_len };
            Rect::from_min_max(egui::pos2(x0, inner_rect.top()), egui::pos2(x1, inner_rect.bottom()))
        };
        painter.rect_filled(band_rect, CornerRadius::ZERO, base.linear_multiply(weight));
    }
}

/// Paint subtle non-intrusive edge overflow cues when clipped content continues along enabled
/// scroll axes (`axes = [horizontal, vertical]`) on platforms whose dormant overlay scrollbars
/// hide at rest (`R10.65` #5.1, `V4.9`).
///
/// Clamps `inner_rect` to `content_size` so auto-shrunk `ScrollArea`s (whose
/// `ScrollAreaOutput::inner_rect` retains the pre-shrink `max_height`/`max_width`) never paint
/// cues past the visible frame.
pub fn paint_scroll_overflow_cue_axes_for_platform(
    ui: &Ui,
    tokens: &Tokens,
    inner_rect: Rect,
    content_size: egui::Vec2,
    offset: egui::Vec2,
    axes: [bool; 2],
    is_macos: bool,
) {
    if !is_macos || !inner_rect.is_positive() {
        return;
    }
    let cue_rect = Rect::from_min_size(
        inner_rect.min,
        egui::vec2(content_size.x.min(inner_rect.width()).max(0.0), content_size.y.min(inner_rect.height()).max(0.0)),
    );
    if !cue_rect.is_positive() {
        return;
    }
    let cue_color = if matches!(tokens.mode, crate::theme::UiThemeMode::HighContrast) { tokens.border } else { tokens.divider };
    let stroke = Stroke::new(tokens.metrics.stroke_thin_pt, cue_color);
    let clipped_bottom = axes[1] && content_size.y > inner_rect.height() + 1.0 && offset.y < content_size.y - inner_rect.height() - 1.0;
    if clipped_bottom {
        paint_edge_overflow_fade(ui.painter(), tokens, cue_rect, true);
        paint_hline_snapped(ui.painter(), cue_rect.left(), cue_rect.right(), cue_rect.bottom(), stroke);
    }
    let clipped_right = axes[0] && content_size.x > inner_rect.width() + 1.0 && offset.x < content_size.x - inner_rect.width() - 1.0;
    if clipped_right {
        paint_edge_overflow_fade(ui.painter(), tokens, cue_rect, false);
        paint_vline_snapped(ui.painter(), cue_rect.right(), cue_rect.top(), cue_rect.bottom(), stroke);
    }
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
    paint_scroll_overflow_cue_axes_for_platform(ui, tokens, inner_rect, content_size, offset, [true, true], is_macos);
}

/// Paint macOS overlay overflow cues for the current host OS (`R10.65` #5.1, `V4.9`).
pub fn paint_scroll_overflow_cue(ui: &Ui, tokens: &Tokens, inner_rect: Rect, content_size: egui::Vec2, offset: egui::Vec2) {
    paint_scroll_overflow_cue_axes_for_platform(ui, tokens, inner_rect, content_size, offset, [true, true], cfg!(target_os = "macos"));
}

/// Paint macOS overlay overflow cues for a vertical-only `ScrollArea::vertical()` (`V4.9`).
pub fn paint_vertical_scroll_overflow_cue(ui: &Ui, tokens: &Tokens, inner_rect: Rect, content_size: egui::Vec2, offset: egui::Vec2) {
    paint_scroll_overflow_cue_axes_for_platform(ui, tokens, inner_rect, content_size, offset, [false, true], cfg!(target_os = "macos"));
}

/// Paint a right-edge horizontal overflow fade (or `border` hairline in `HighContrast`) for wide
/// data grids whose columns continue off-screen (`R10.65`, `V4.9`).
pub fn paint_grid_horizontal_overflow_fade(ui: &Ui, tokens: &Tokens, inner_rect: Rect, content_size: egui::Vec2, offset: egui::Vec2) {
    if !inner_rect.is_positive() {
        return;
    }
    let clipped_right = content_size.x > inner_rect.width() + 1.0 && offset.x < content_size.x - inner_rect.width() - 1.0;
    if !clipped_right {
        return;
    }
    if matches!(tokens.mode, crate::theme::UiThemeMode::HighContrast) {
        let stroke = Stroke::new(tokens.metrics.stroke_thin_pt, tokens.border);
        paint_vline_snapped(ui.painter(), inner_rect.right(), inner_rect.top(), inner_rect.bottom(), stroke);
    } else {
        paint_edge_overflow_fade(ui.painter(), tokens, inner_rect, false);
    }
}

/// Maximum readable prose wrap width in logical points (`design-language.md` §5 `V5.9`).
pub const PROSE_MAX_WIDTH_PT: f32 = 540.0;

/// Render wrapped prose capped at [`PROSE_MAX_WIDTH_PT`] (`540 pt`, `V5.9`) inside dialogs and notices.
pub fn wrapped_prose(ui: &mut Ui, text: impl Into<egui::WidgetText>) -> Response {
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
