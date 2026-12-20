//! Spatial grid index for plotted points, hit-testing, colorbar sampling, and hover HUD cards.

use std::sync::Arc;

use curvebook_chart::{ChartScene, PathCmd, PointPt, RectPt, ScenePrimitive, TextHitKind};
use curvebook_doc::{GraphSheet, SheetId, TableArchetype};
use curvebook_math::SafeClamp;
use curvebook_palette::Rgba8;
use curvebook_tools::{AxisKind, InlineTextTarget};
use egui::{CornerRadius, FontId, Pos2, Rect, Stroke, StrokeKind, vec2};

use crate::egui_shell::{Tokens, UiIntent};

use super::CanvasViewEguiState;
use super::state::CanvasHoverReadout;

const PLOTTED_POINT_SPATIAL_INDEX_THRESHOLD: usize = 256;

#[derive(Clone)]
pub(super) struct PlottedPointSpatialIndex {
    /// `(center_pt.x, original_index)` sorted by `x` (`f64::total_cmp`), then `original_index`.
    pub(super) x_sorted: Vec<(f64, usize)>,
    /// Maximum finite `radius_pt` across all `plotted_points`.
    pub(super) max_radius_pt: f64,
}

impl PlottedPointSpatialIndex {
    pub(super) fn build(points: &[curvebook_chart::PlottedPointMeta]) -> Option<Arc<Self>> {
        if points.len() <= PLOTTED_POINT_SPATIAL_INDEX_THRESHOLD {
            return None;
        }
        let mut x_sorted = Vec::with_capacity(points.len());
        let mut max_radius_pt = 0.0_f64;
        for (idx, meta) in points.iter().enumerate() {
            if !meta.radius_pt.is_finite() {
                return None;
            }
            if meta.center_pt.x.is_finite() && meta.center_pt.y.is_finite() {
                x_sorted.push((meta.center_pt.x, idx));
                if meta.radius_pt > max_radius_pt {
                    max_radius_pt = meta.radius_pt;
                }
            }
        }
        x_sorted.sort_unstable_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
        Some(Arc::new(Self { x_sorted, max_radius_pt }))
    }
}

#[derive(Debug, Clone)]
pub(super) struct ColorbarRegion {
    pub(super) rect_pt: RectPt,
    pub(super) steps: Vec<(RectPt, Rgba8)>,
    pub(super) min_val: f64,
    pub(super) max_val: f64,
}

pub(super) fn format_canvas_point_xy(arch_opt: Option<&TableArchetype>, hit: &curvebook_chart::PlottedPointMeta, row_title: Option<&str>) -> String {
    if hit.value_summary.contains("X=") {
        return hit.value_summary.clone();
    }
    let x_cat = match arch_opt {
        Some(TableArchetype::Grouped(_)) => row_title.map(str::to_owned).unwrap_or_else(|| format!("Group {}", hit.source_cell.row + 1)),
        _ => hit.series_label.clone(),
    };
    format!("X={x_cat}, Y={}", hit.value_summary)
}

pub(super) fn update_canvas_hover_dwell(
    ui: &egui::Ui,
    state: &mut CanvasViewEguiState,
    key: Option<(SheetId, Option<usize>)>,
    dismiss: bool,
) -> bool {
    if dismiss {
        state.hover_dwell_key = None;
        state.hover_dwell_started_sec = None;
        state.hover_dwell_card_open = false;
        return false;
    }
    let delay_sec = f64::from(ui.style().interaction.tooltip_delay).clamp_or_lo(0.05, 5.0);
    let now = ui.ctx().input(|i| i.time);
    match key {
        Some(k) => {
            if state.hover_dwell_key.as_ref() == Some(&k) {
                let start = state.hover_dwell_started_sec.unwrap_or(now);
                let elapsed = (now - start).max(0.0);
                if elapsed >= delay_sec {
                    state.hover_dwell_card_open = true;
                    true
                } else {
                    state.hover_dwell_card_open = false;
                    ui.ctx().request_repaint_after(
                        std::time::Duration::try_from_secs_f64((delay_sec - elapsed).max(0.016)).unwrap_or(std::time::Duration::ZERO),
                    );
                    false
                }
            } else {
                state.hover_dwell_key = Some(k);
                state.hover_dwell_started_sec = Some(now);
                state.hover_dwell_card_open = false;
                ui.ctx().request_repaint_after(std::time::Duration::try_from_secs_f64(delay_sec).unwrap_or(std::time::Duration::ZERO));
                false
            }
        }
        None => {
            state.hover_dwell_key = None;
            state.hover_dwell_started_sec = None;
            state.hover_dwell_card_open = false;
            false
        }
    }
}

pub(super) fn hit_test_point_indexed<'a>(
    scene: &'a ChartScene,
    point_index: Option<&PlottedPointSpatialIndex>,
    pt: PointPt,
    tol_pt: f64,
) -> Option<(usize, &'a curvebook_chart::PlottedPointMeta)> {
    let mut best: Option<(usize, f64, &'a curvebook_chart::PlottedPointMeta)> = None;
    if let Some(index) = point_index
        && pt.x.is_finite()
        && pt.y.is_finite()
        && tol_pt.is_finite()
    {
        let search_r = index.max_radius_pt.max(tol_pt);
        if search_r < 0.0 {
            return None;
        }
        let lo_x = pt.x - search_r;
        let hi_x = pt.x + search_r;
        let start = index.x_sorted.partition_point(|&(x, _)| x < lo_x);
        for &(x, idx) in index.x_sorted.get(start..).unwrap_or(&[]) {
            if x > hi_x {
                break;
            }
            let Some(meta) = scene.plotted_points.get(idx) else {
                continue;
            };
            let max_r = meta.radius_pt.max(tol_pt);
            let dx = (meta.center_pt.x - pt.x).abs();
            if dx > max_r {
                continue;
            }
            let dy = (meta.center_pt.y - pt.y).abs();
            if dy > max_r {
                continue;
            }
            let d2 = dx * dx + dy * dy;
            if d2 <= max_r * max_r && best.is_none_or(|(bidx, bd2, _)| d2 < bd2 || (d2 == bd2 && idx < bidx)) {
                best = Some((idx, d2, meta));
            }
        }
        return best.map(|(i, _, m)| (i, m));
    }

    for (idx, meta) in scene.plotted_points.iter().enumerate() {
        let max_r = meta.radius_pt.max(tol_pt);
        let dx = (meta.center_pt.x - pt.x).abs();
        if dx > max_r {
            continue;
        }
        let dy = (meta.center_pt.y - pt.y).abs();
        if dy > max_r {
            continue;
        }
        let d2 = dx * dx + dy * dy;
        if d2 <= max_r * max_r && best.is_none_or(|(_, bd2, _)| d2 < bd2) {
            best = Some((idx, d2, meta));
        }
    }
    best.map(|(i, _, m)| (i, m))
}

fn series_index_for_color(gs: &GraphSheet, color: Rgba8) -> usize {
    for (idx, series) in gs.spec.series.iter().enumerate() {
        let c = crate::egui_shell::trailing_studio::graph_inspector_series_color(series);
        if c.r == color.r && c.g == color.g && c.b == color.b {
            return idx;
        }
    }
    0
}

fn point_to_segment_dist_pt(p: PointPt, a: PointPt, b: PointPt) -> f64 {
    let dx = b.x - a.x;
    let dy = b.y - a.y;
    let len_sq = dx * dx + dy * dy;
    if len_sq <= 1e-12 {
        return (p.x - a.x).hypot(p.y - a.y);
    }
    let t = (((p.x - a.x) * dx + (p.y - a.y) * dy) / len_sq).clamp_or_lo(0.0, 1.0);
    let proj_x = a.x + t * dx;
    let proj_y = a.y + t * dy;
    (p.x - proj_x).hypot(p.y - proj_y)
}

fn point_in_polygon_pt(pt: PointPt, poly: &[PointPt]) -> bool {
    if poly.len() < 3 {
        return false;
    }
    let mut inside = false;
    let mut j = poly.len() - 1;
    for i in 0..poly.len() {
        let pi = poly[i];
        let pj = poly[j];
        let intersects = ((pi.y > pt.y) != (pj.y > pt.y)) && (pt.x < (pj.x - pi.x) * (pt.y - pi.y) / (pj.y - pi.y) + pi.x);
        if intersects {
            inside = !inside;
        }
        j = i;
    }
    inside
}

struct SubpathHitCtx<'a> {
    fill: Option<&'a curvebook_chart::FillPaint>,
    stroke: Option<&'a curvebook_chart::StrokePaint>,
    plot: RectPt,
    inner: RectPt,
    gs: &'a GraphSheet,
    pt: PointPt,
    tol_pt: f64,
}

fn hit_test_subpath(ctx: &SubpathHitCtx<'_>, pts: &[PointPt], closed: bool) -> Option<usize> {
    if pts.len() < 2 {
        return None;
    }
    let mut min_x = f64::INFINITY;
    let mut max_x = f64::NEG_INFINITY;
    let mut min_y = f64::INFINITY;
    let mut max_y = f64::NEG_INFINITY;
    for p in pts {
        min_x = min_x.min(p.x);
        max_x = max_x.max(p.x);
        min_y = min_y.min(p.y);
        max_y = max_y.max(p.y);
    }
    let bw = max_x - min_x;
    let bh = max_y - min_y;
    // Skip background/paper/plot-frame rectangles that span almost the full plot or page.
    if bw >= ctx.plot.width * 0.94 && bh >= ctx.plot.height * 0.94 {
        return None;
    }
    if let Some(fill_paint) = ctx.fill
        && (closed || pts.len() >= 3)
        && ctx.pt.x >= min_x - 1.0
        && ctx.pt.x <= max_x + 1.0
        && ctx.pt.y >= min_y - 1.0
        && ctx.pt.y <= max_y + 1.0
        && point_in_polygon_pt(ctx.pt, pts)
    {
        return Some(series_index_for_color(ctx.gs, fill_paint.color));
    }
    if let Some(stroke_paint) = ctx.stroke {
        for win in pts.windows(2) {
            let mid = PointPt::new((win[0].x + win[1].x) * 0.5, (win[0].y + win[1].y) * 0.5);
            if rect_pt_contains(ctx.inner, mid) && point_to_segment_dist_pt(ctx.pt, win[0], win[1]) <= ctx.tol_pt {
                return Some(series_index_for_color(ctx.gs, stroke_paint.color));
            }
        }
        if closed && pts.len() >= 3 {
            let first = pts[0];
            let last = pts[pts.len() - 1];
            let mid = PointPt::new((last.x + first.x) * 0.5, (last.y + first.y) * 0.5);
            if rect_pt_contains(ctx.inner, mid) && point_to_segment_dist_pt(ctx.pt, last, first) <= ctx.tol_pt {
                return Some(series_index_for_color(ctx.gs, stroke_paint.color));
            }
        }
    }
    None
}

pub(super) fn hit_test_interior_series_primitive(scene: &ChartScene, gs: &GraphSheet, pt: PointPt, tol_pt: f64) -> Option<usize> {
    let plot = scene.plot_rect_pt;
    let inset = 4.0_f64.min(plot.width * 0.1).min(plot.height * 0.1);
    let inner = RectPt::new(plot.x + inset, plot.y + inset, (plot.width - 2.0 * inset).max(0.0), (plot.height - 2.0 * inset).max(0.0));
    if !rect_pt_contains(inner, pt) {
        return None;
    }
    let mut pts: Vec<PointPt> = Vec::new();
    for prim in scene.primitives.iter().rev() {
        let ScenePrimitive::Path { path, fill, stroke, .. } = prim else {
            continue;
        };
        let hit_ctx = SubpathHitCtx { fill: fill.as_ref(), stroke: stroke.as_ref(), plot, inner, gs, pt, tol_pt };
        pts.clear();
        let mut closed = false;
        for cmd in &path.commands {
            match *cmd {
                PathCmd::MoveTo(p) => {
                    if !pts.is_empty() {
                        if let Some(hit) = hit_test_subpath(&hit_ctx, &pts, closed) {
                            return Some(hit);
                        }
                        pts.clear();
                        closed = false;
                    }
                    pts.push(p);
                }
                PathCmd::LineTo(p) | PathCmd::QuadTo { to: p, .. } | PathCmd::CubicTo { to: p, .. } => pts.push(p),
                PathCmd::Close => closed = true,
            }
        }
        if let Some(hit) = hit_test_subpath(&hit_ctx, &pts, closed) {
            return Some(hit);
        }
    }
    None
}

/// Resolve a double-click directly on a graph title or X/Y/Y2 axis title into an
/// [`InlineTextTarget`] + initial markup string.
///
/// Double-clicks on the axis spine or tick labels outside the title hit box return `None` so
/// [`resolve_graph_canvas_double_click`] continues to open the Axis Inspector.
pub(super) fn resolve_graph_canvas_text_double_click(
    scene: &ChartScene,
    gs: &GraphSheet,
    scene_pt: PointPt,
    sx: f32,
) -> Option<(InlineTextTarget, String)> {
    let tol_pt = 4.0 / f64::from(sx.max(0.25));
    let hit = scene.hit_test_text_target(scene_pt, tol_pt)?;
    match hit.kind {
        TextHitKind::GraphTitle => Some((InlineTextTarget::GraphTitle { sheet_id: gs.id.clone() }, gs.spec.title.clone())),
        TextHitKind::XAxisTitle => Some((InlineTextTarget::AxisTitle { sheet_id: gs.id.clone(), axis: AxisKind::X }, gs.spec.x_axis.title.clone())),
        TextHitKind::YAxisTitle => Some((InlineTextTarget::AxisTitle { sheet_id: gs.id.clone(), axis: AxisKind::Y }, gs.spec.y_axis.title.clone())),
        TextHitKind::Y2AxisTitle => {
            gs.spec.y2_axis.as_ref().map(|y2| (InlineTextTarget::AxisTitle { sheet_id: gs.id.clone(), axis: AxisKind::Y2 }, y2.title.clone()))
        }
    }
}

pub(super) fn resolve_graph_canvas_double_click(
    scene: &ChartScene,
    point_index: Option<&PlottedPointSpatialIndex>,
    gs: &GraphSheet,
    scene_pt: PointPt,
    sx: f32,
) -> Option<UiIntent> {
    use crate::egui_shell::trailing_studio::GraphStudioTab;

    let inv_scale = 1.0 / f64::from(sx.max(0.25));
    // 1. Direct hit on a plotted data point -> open Graph Inspector to Data tab with that series selected.
    if let Some((_, hit)) = hit_test_point_indexed(scene, point_index, scene_pt, 12.0 * inv_scale) {
        let series_idx = gs
            .spec
            .series
            .iter()
            .position(|s| s.data_set_index == hit.source_cell.col)
            .unwrap_or_else(|| hit.source_cell.col.min(gs.spec.series.len().saturating_sub(1)));
        return Some(UiIntent::OpenGraphInspector {
            sheet_id: Some(gs.id.clone()),
            tab: Some(GraphStudioTab::Data),
            axis: None,
            series_index: Some(series_idx),
        });
    }

    // 2. Direct hit on an interior plotted series primitive (bar, box, violin, connecting line/curve).
    if let Some(series_idx) = hit_test_interior_series_primitive(scene, gs, scene_pt, 8.0 * inv_scale) {
        return Some(UiIntent::OpenGraphInspector {
            sheet_id: Some(gs.id.clone()),
            tab: Some(GraphStudioTab::Data),
            axis: None,
            series_index: Some(series_idx),
        });
    }

    // 3. Axis strip hit zones around `scene.plot_rect_pt` (X bottom, Y left, Y2 right when enabled).
    let plot = scene.plot_rect_pt;
    let spine_pad = 8.0 * inv_scale;
    let y2_active = gs.spec.y2_axis.is_some()
        || gs.spec.frame_preset == curvebook_doc::FramePreset::DualYSecondaryRight
        || gs.spec.series.iter().any(|s| s.bind_to_right_y2);

    let in_x = scene_pt.y >= plot.bottom() - spine_pad
        && scene_pt.y <= scene.height_pt
        && scene_pt.x >= plot.x - spine_pad
        && scene_pt.x <= plot.right() + spine_pad;
    let in_y = scene_pt.x >= 0.0 && scene_pt.x <= plot.x + spine_pad && scene_pt.y >= plot.y - spine_pad && scene_pt.y <= plot.bottom() + spine_pad;
    let in_y2 = y2_active
        && scene_pt.x >= plot.right() - spine_pad
        && scene_pt.x <= scene.width_pt
        && scene_pt.y >= plot.y - spine_pad
        && scene_pt.y <= plot.bottom() + spine_pad;

    let axis_target = match (in_x, in_y, in_y2) {
        (true, false, false) => Some(0u8),
        (false, true, false) => Some(1u8),
        (false, false, true) => Some(2u8),
        (true, true, _) => {
            if (scene_pt.y - plot.bottom()) >= (plot.x - scene_pt.x) {
                Some(0u8)
            } else {
                Some(1u8)
            }
        }
        (true, false, true) => {
            if (scene_pt.y - plot.bottom()) >= (scene_pt.x - plot.right()) {
                Some(0u8)
            } else {
                Some(2u8)
            }
        }
        _ => None,
    };

    axis_target.map(|axis| UiIntent::OpenGraphInspector {
        sheet_id: Some(gs.id.clone()),
        tab: Some(GraphStudioTab::Axes),
        axis: Some(axis),
        series_index: None,
    })
}

pub(super) fn hover_row_title(arch: &curvebook_doc::TableArchetype, row: usize) -> Option<&str> {
    match arch {
        curvebook_doc::TableArchetype::Xy(t) => t.row_titles.get(row).map(String::as_str),
        curvebook_doc::TableArchetype::Column(t) => t.row_titles.get(row).map(String::as_str),
        curvebook_doc::TableArchetype::Grouped(t) => t.row_titles.get(row).map(String::as_str),
        curvebook_doc::TableArchetype::Contingency(t) => t.row_titles.get(row).map(String::as_str),
        curvebook_doc::TableArchetype::Survival(t) => t.row_titles.get(row).map(String::as_str),
        curvebook_doc::TableArchetype::PartsOfWhole(t) => t.slice_labels.get(row).map(String::as_str),
        curvebook_doc::TableArchetype::MultipleVariables(t) => t.row_titles.get(row).map(String::as_str),
        curvebook_doc::TableArchetype::Nested(t) => t.row_titles.get(row).map(String::as_str),
    }
}

pub(super) fn rect_pt_contains(r: RectPt, pt: PointPt) -> bool {
    pt.x >= r.x && pt.x <= r.right() && pt.y >= r.y && pt.y <= r.bottom()
}

pub(super) fn parse_scene_tick_number(raw: &str, preset: &crate::i18n::LocalePreset) -> Option<f64> {
    let normalized = raw.trim().replace('\u{2212}', "-");
    crate::grid_view::parse_localized_number_input(&normalized, preset).filter(|v| v.is_finite())
}

pub(super) fn detect_colorbar_region(scene: &ChartScene, locale_preset: &crate::i18n::LocalePreset) -> Option<ColorbarRegion> {
    let mut bar_rects: Vec<(RectPt, Rgba8)> = Vec::new();
    for prim in &scene.primitives {
        let ScenePrimitive::Path { path, fill: Some(fill), stroke: None, .. } = prim else {
            continue;
        };
        if let Some(r) = extract_axis_aligned_rect(path)
            && r.x >= scene.plot_rect_pt.right() - 1.0
            && (6.0..=28.0).contains(&r.width)
            && r.height > 0.5
            && r.height <= 30.0
        {
            bar_rects.push((r, fill.color));
        }
    }
    if bar_rects.len() < 8 {
        return None;
    }
    let min_x = bar_rects.iter().map(|(r, _)| r.x).fold(f64::INFINITY, f64::min);
    let max_r = bar_rects.iter().map(|(r, _)| r.right()).fold(f64::NEG_INFINITY, f64::max);
    let min_y = bar_rects.iter().map(|(r, _)| r.y).fold(f64::INFINITY, f64::min);
    let max_b = bar_rects.iter().map(|(r, _)| r.bottom()).fold(f64::NEG_INFINITY, f64::max);
    let bar_rect = RectPt::new(min_x, min_y, (max_r - min_x).max(1.0), (max_b - min_y).max(1.0));

    let mut nums = Vec::new();
    for prim in &scene.primitives {
        if let ScenePrimitive::Text(t) = prim
            && t.anchor_pt.x >= bar_rect.right() - 2.0
            && t.anchor_pt.y >= bar_rect.y - 8.0
            && t.anchor_pt.y <= bar_rect.bottom() + 8.0
            && let Some(v) = parse_scene_tick_number(&t.rich.plain_text(), locale_preset)
        {
            nums.push((t.anchor_pt.y, v));
        }
    }
    let (min_val, max_val) = if nums.len() >= 2 {
        let lo = nums.iter().map(|(_, v)| *v).fold(f64::INFINITY, f64::min);
        let hi = nums.iter().map(|(_, v)| *v).fold(f64::NEG_INFINITY, f64::max);
        (lo, hi)
    } else {
        (0.0, 1.0)
    };

    Some(ColorbarRegion { rect_pt: bar_rect, steps: bar_rects, min_val, max_val })
}

fn extract_axis_aligned_rect(path: &curvebook_chart::Path2D) -> Option<RectPt> {
    if path.commands.len() < 4 {
        return None;
    }
    let mut min_x = f64::INFINITY;
    let mut min_y = f64::INFINITY;
    let mut max_x = f64::NEG_INFINITY;
    let mut max_y = f64::NEG_INFINITY;
    for cmd in &path.commands {
        match *cmd {
            PathCmd::MoveTo(p) | PathCmd::LineTo(p) => {
                min_x = min_x.min(p.x);
                min_y = min_y.min(p.y);
                max_x = max_x.max(p.x);
                max_y = max_y.max(p.y);
            }
            PathCmd::Close => {}
            _ => return None,
        }
    }
    (min_x.is_finite() && min_y.is_finite() && max_x > min_x && max_y > min_y).then(|| RectPt::new(min_x, min_y, max_x - min_x, max_y - min_y))
}

pub(super) fn sample_colorbar_readout(cb: &ColorbarRegion, scene_pt: PointPt) -> CanvasHoverReadout {
    let t = (1.0 - (scene_pt.y - cb.rect_pt.y) / cb.rect_pt.height.max(1e-6)).clamp_or_lo(0.0, 1.0);
    let val = cb.min_val + t * (cb.max_val - cb.min_val);
    let color =
        cb.steps.iter().find(|(r, _)| scene_pt.y >= r.y && scene_pt.y <= r.bottom()).or_else(|| cb.steps.first()).map_or(Rgba8::BLACK, |(_, c)| *c);
    let summary = format!("Colorbar: {val:.3} (#{:02X}{:02X}{:02X})", color.r, color.g, color.b);
    CanvasHoverReadout { source_sheet_id: None, point_index: None, row: None, col: None, label: String::from("Colorbar"), value_summary: summary }
}

pub(super) fn paint_hover_hud_card(painter: &egui::Painter, anchor: Pos2, text: &str, tokens: &Tokens) {
    let font = FontId::proportional(tokens.metrics.font_ui_small_pt);
    let galley = painter.layout_no_wrap(text.to_owned(), font, tokens.text_strong);
    let size = galley.size() + vec2(12.0, 8.0);
    let clip = painter.clip_rect();
    let pad = 4.0_f32;
    let min_x = clip.left() + pad;
    let max_x = (clip.right() - size.x - pad).max(min_x);
    let min_y = clip.top() + pad;
    let max_y = (clip.bottom() - size.y - pad).max(min_y);
    let clamped_anchor = egui::pos2(anchor.x.clamp_or_lo(min_x, max_x), anchor.y.clamp_or_lo(min_y, max_y));
    let card_rect = Rect::from_min_size(clamped_anchor, size);
    painter.rect_filled(card_rect, CornerRadius::same(4), tokens.panel_bg);
    painter.rect_stroke(card_rect, CornerRadius::same(4), Stroke::new(1.0, tokens.accent), StrokeKind::Inside);
    painter.galley(card_rect.min + vec2(6.0, 4.0), galley, tokens.text_strong);
}

#[cfg(test)]
mod tests {
    use super::*;
    use curvebook_chart::{Path2D, StrokePaint};
    use curvebook_doc::{ColumnDesignHint, ColumnTable, DataSheet, TableArchetype};

    #[test]
    fn hit_test_interior_splits_disjoint_moveto_subpaths() {
        let mut scene = ChartScene::new("g-1", "G", 200.0, 200.0, None);
        scene.plot_rect_pt = RectPt::new(10.0, 10.0, 180.0, 180.0);
        let path = Path2D {
            commands: vec![
                PathCmd::MoveTo(PointPt::new(20.0, 100.0)),
                PathCmd::LineTo(PointPt::new(60.0, 100.0)),
                PathCmd::MoveTo(PointPt::new(140.0, 100.0)),
                PathCmd::LineTo(PointPt::new(180.0, 100.0)),
            ],
        };
        let ds = DataSheet::new("d-1", "D", TableArchetype::Column(ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, 2).expect("col")))
            .expect("ds");
        let gs = GraphSheet::new_uninitialized_for_data("g-1", &ds).expect("gs");
        scene.primitives.push(ScenePrimitive::Path { path, fill: None, stroke: Some(StrokePaint::solid(Rgba8::BLACK, 1.5)), clip: None });

        assert!(hit_test_interior_series_primitive(&scene, &gs, PointPt::new(40.0, 100.0), 3.0).is_some());
        assert!(hit_test_interior_series_primitive(&scene, &gs, PointPt::new(160.0, 100.0), 3.0).is_some());
        // Empty gap between the two disjoint MoveTo subpaths must NOT hit-test.
        assert_eq!(hit_test_interior_series_primitive(&scene, &gs, PointPt::new(100.0, 100.0), 3.0), None);
    }
}
