//! Pure stateless pixel-snapping and single-line elided galley helpers for `egui` surfaces (`V6.7`, `R10.62b`).

use std::sync::Arc;

use egui::{Color32, CornerRadius, FontId, Galley, Pos2, Rect, Stroke, StrokeKind};

/// Single-line elided [`Galley`] builder (`max_rows: 1`, `…` overflow).
#[must_use]
pub fn elided_galley(painter: &egui::Painter, text: &str, font: FontId, color: Color32, max_w: f32, break_anywhere: bool) -> (Arc<Galley>, bool) {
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
pub fn centered_singleline_text_y(painter: &egui::Painter, rect: Rect, galley: &Galley) -> f32 {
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

#[cfg(test)]
mod tests {
    use super::{snap_line_center_px, snap_px, snap_rect_px, snap_stroke, snap_stroke_px};
    use egui::{Color32, Pos2, Rect, Stroke};

    #[test]
    fn pixel_snapping_primitives_align_to_physical_pixels() {
        assert!((snap_px(10.3, 2.0) - 10.5).abs() < 1e-6);
        assert!((snap_stroke_px(0.5, 1.0) - 1.0).abs() < 1e-6);
        assert!((snap_stroke_px(0.0, 2.0)).abs() < 1e-6);
        assert!((snap_line_center_px(10.0, 1.0, 1.0) - 10.5).abs() < 1e-6);
        assert!((snap_line_center_px(10.0, 2.0, 1.0) - 10.0).abs() < 1e-6);
        let r = snap_rect_px(Rect::from_min_max(Pos2::new(1.2, 2.7), Pos2::new(10.8, 20.1)), 1.0);
        assert_eq!(r, Rect::from_min_max(Pos2::new(1.0, 3.0), Pos2::new(11.0, 20.0)));
        assert_eq!(snap_stroke(Stroke::NONE, 2.0), Stroke::NONE);
        assert_eq!(snap_stroke(Stroke::new(1.0, Color32::WHITE), 2.0), Stroke::new(1.0, Color32::WHITE));
    }
}
