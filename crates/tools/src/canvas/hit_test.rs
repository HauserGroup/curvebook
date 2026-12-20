use curvebook_chart::equation_box::resolve_model_equation_hit_bounds;
use curvebook_chart::scales::{AxisOrientation, ResolvedAxis};
use curvebook_chart::{ChartScene, ChartWarning, PointPt, RectPt, ScenePrimitive};
use curvebook_doc::{
    AxisSpec, DataSheet, GraphAnnotation, GraphKind, GraphSheet, GraphSpec, GroupedArrangement, GroupedTable, LayoutItem, LayoutSpec,
    ProjectDocument, RectPt as DocRectPt, TableArchetype,
};
use curvebook_math::SafeClamp;

use super::curve_hit::{CurveHit, nearest_point_on_path};
use super::{AxisEndpointKind, AxisKind, CanvasHitTarget, ResizeHandleCorner};

/// Closest stroked curve/path hit in a compiled [`ChartScene`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SceneCurveHit {
    pub primitive_index: usize,
    pub hit: CurveHit,
}

/// Intersect two finite clip rectangles; returns `None` when non-finite or disjoint/empty.
fn intersect_clip_rects(a: RectPt, b: RectPt) -> Option<RectPt> {
    if !a.x.is_finite()
        || !a.y.is_finite()
        || !a.width.is_finite()
        || !a.height.is_finite()
        || !b.x.is_finite()
        || !b.y.is_finite()
        || !b.width.is_finite()
        || !b.height.is_finite()
    {
        return None;
    }
    let left = a.x.max(b.x);
    let top = a.y.max(b.y);
    let right = a.right().min(b.right());
    let bottom = a.bottom().min(b.bottom());
    let width = right - left;
    let height = bottom - top;
    if !width.is_finite() || !height.is_finite() || width <= 0.0 || height <= 0.0 {
        return None;
    }
    Some(RectPt::new(left, top, width, height))
}

/// Hit-test stroked curve/path primitives in `scene` within `tolerance_pt` of `pt`.
///
/// Tracks `PushClip`/`PopClip` stacks and inline clip rects, rejects hits whose nearest point
/// falls outside the effective clip rect, and returns the closest curve hit (preferring top-most
/// primitives on ties).
#[must_use]
pub fn hit_test_graph_curves(scene: &ChartScene, pt: PointPt, tolerance_pt: f64) -> Option<SceneCurveHit> {
    if !pt.x.is_finite() || !pt.y.is_finite() || !tolerance_pt.is_finite() || tolerance_pt < 0.0 {
        return None;
    }
    let mut best_dist = tolerance_pt;
    let mut best: Option<SceneCurveHit> = None;
    // Stack of cumulative clip rectangles (`None` indicates an empty/invalid clip intersection).
    let mut clip_stack: Vec<Option<RectPt>> = Vec::new();

    for (idx, prim) in scene.primitives.iter().enumerate() {
        match prim {
            ScenePrimitive::PushClip { rect } => {
                let next = match clip_stack.last() {
                    None => intersect_clip_rects(*rect, *rect),
                    Some(None) => None,
                    Some(Some(prev)) => intersect_clip_rects(*prev, *rect),
                };
                clip_stack.push(next);
            }
            ScenePrimitive::PopClip => {
                let _ = clip_stack.pop();
            }
            ScenePrimitive::Path { path, stroke: Some(stroke), clip, .. } => {
                if stroke.color.a == 0 || !stroke.width_pt.is_finite() || stroke.width_pt <= 0.0 {
                    continue;
                }
                let eff_clip: Option<RectPt> = match (clip_stack.last(), clip) {
                    (Some(None), _) => continue,
                    (Some(Some(stacked)), Some(inline)) => match intersect_clip_rects(*stacked, *inline) {
                        Some(r) => Some(r),
                        None => continue,
                    },
                    (Some(Some(stacked)), None) => Some(*stacked),
                    (None, Some(inline)) => match intersect_clip_rects(*inline, *inline) {
                        Some(r) => Some(r),
                        None => continue,
                    },
                    (None, None) => None,
                };
                if let Some(clip_rect) = eff_clip
                    && !rect_contains_with_margin(clip_rect, pt, best_dist)
                {
                    continue;
                }
                if let Some(hit) = nearest_point_on_path(path, pt, best_dist)
                    && eff_clip.is_none_or(|clip_rect| rect_contains_with_margin(clip_rect, hit.nearest_pt, 1e-6))
                    && best.is_none_or(|prev| hit.distance_pt <= prev.hit.distance_pt)
                {
                    best_dist = hit.distance_pt;
                    best = Some(SceneCurveHit { primitive_index: idx, hit });
                }
            }
            _ => {}
        }
    }
    best
}

#[must_use]
pub fn hit_test_scene(scene: &ChartScene, pt: PointPt, tolerance_pt: f64) -> Option<CanvasHitTarget> {
    hit_test_plot_axes(scene.plot_rect_pt, false, pt, tolerance_pt.max(1.0))
        .or_else(|| rect_contains_with_margin(scene.plot_rect_pt, pt, 0.0).then_some(CanvasHitTarget::PlotArea))
}

/// Hit-test annotations, axis breaks, axes/endpoints, and plot interior on a graph scene + spec.
#[must_use]
pub fn hit_test_graph(scene: &ChartScene, spec: &GraphSpec, pt: PointPt, tolerance_pt: f64) -> Option<CanvasHitTarget> {
    let tol = tolerance_pt.max(1.0);
    for (idx, ann) in spec.annotations.iter().enumerate().rev() {
        if hit_test_annotation(scene, ann, pt, tol) {
            return Some(match ann {
                GraphAnnotation::EmbeddedResultTable { .. } => CanvasHitTarget::EmbeddedTable { index: idx },
                _ => CanvasHitTarget::Annotation { index: idx },
            });
        }
    }
    if let Some(hit) = hit_test_axis_breaks(scene.plot_rect_pt, &spec.x_axis, &spec.y_axis, spec.y2_axis.as_ref(), pt, tol) {
        return Some(hit);
    }
    if let Some(hit) = hit_test_plot_axes(scene.plot_rect_pt, spec.y2_axis.is_some(), pt, tol) {
        return Some(hit);
    }
    rect_contains_with_margin(scene.plot_rect_pt, pt, 0.0).then_some(CanvasHitTarget::PlotArea)
}

/// Hit-test panel boxes, resize handles, and live tables on a `LayoutSpec`.
#[must_use]
pub fn hit_test_layout(layout: &LayoutSpec, pt: PointPt, tolerance_pt: f64) -> Option<CanvasHitTarget> {
    let tol = tolerance_pt.max(1.0);
    for (idx, item) in layout.items.iter().enumerate().rev() {
        let bounds: RectPt = layout_item_bounds(item).into();
        if let Some(corner) = hit_test_resize_handles(bounds, pt, tol)
            && (!matches!(item, LayoutItem::LiveGraph { .. }) || corner.is_corner())
        {
            return Some(CanvasHitTarget::PanelResizeHandle { index: idx, corner });
        }
        if rect_contains_with_margin(bounds, pt, 0.0) {
            return Some(match item {
                LayoutItem::LiveTable { .. } => CanvasHitTarget::EmbeddedTable { index: idx },
                LayoutItem::LiveGraph { .. } | LayoutItem::TextCallout { .. } | LayoutItem::EmbeddedImage { .. } => {
                    CanvasHitTarget::LayoutPanel { index: idx }
                }
            });
        }
    }
    None
}

/// Compute screen-space axis break boundary X or Y coordinates inside `plot_rect`.
#[must_use]
pub fn axis_break_positions_pt(plot_rect: RectPt, kind: AxisKind, axis: &AxisSpec) -> Vec<f64> {
    let seg_count = axis.segments.len().min(3);
    if seg_count <= 1 {
        return Vec::new();
    }
    let span = match kind {
        AxisKind::X => plot_rect.width,
        AxisKind::Y | AxisKind::Y2 => plot_rect.height,
    };
    let origin = match kind {
        AxisKind::X => plot_rect.x,
        AxisKind::Y | AxisKind::Y2 => plot_rect.bottom(),
    };
    if !span.is_finite() || !origin.is_finite() {
        return Vec::new();
    }
    let dir = match kind {
        AxisKind::X => 1.0,
        AxisKind::Y | AxisKind::Y2 => -1.0,
    };

    let gap = if axis.gap_width_pt.is_finite() { axis.gap_width_pt.max(0.0) } else { 0.0 };
    let break_count = seg_count.saturating_sub(1);
    let total_gap = gap * (break_count as f64);
    let usable_span = (span - total_gap).max(0.0);
    let total_share: f64 =
        axis.segments.iter().take(seg_count).map(|seg| if seg.length_share.is_finite() { seg.length_share.max(0.0) } else { 0.0 }).sum();
    if !total_share.is_finite() || total_share <= 0.0 {
        return Vec::new();
    }

    let mut boundaries = Vec::with_capacity(break_count);
    let mut cursor = 0.0;
    for (idx, seg) in axis.segments.iter().take(seg_count).enumerate() {
        if idx > 0 {
            boundaries.push(origin + dir * (cursor + gap * 0.5));
            cursor += gap;
        }
        let share = if seg.length_share.is_finite() { seg.length_share.max(0.0) } else { 0.0 };
        cursor += usable_span * (share / total_share);
    }
    boundaries
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CategorySlotBound {
    pub group_index: usize,
    pub x_min_pt: f64,
    pub x_max_pt: f64,
    pub center_pt: f64,
}

/// Resolve compiled horizontal category slot bounds for `graph` within `scene`.
#[must_use]
pub fn resolve_category_slots(scene: &ChartScene, graph: &GraphSheet, doc: &ProjectDocument) -> Vec<CategorySlotBound> {
    if scene.plot_rect_pt.width <= 0.0 || scene.plot_rect_pt.height <= 0.0 {
        return Vec::new();
    }
    let Some(data_sheet) = curvebook_chart::resolve_data_sheet_or_upstream(doc, &graph.spec.primary_source_sheet_id) else {
        return Vec::new();
    };
    let Some(CategoryDataSlots { domain_bounds, slots: data_slots }) = category_data_slots(&graph.spec, data_sheet) else {
        return Vec::new();
    };
    let mut warnings: Vec<ChartWarning> = Vec::new();
    let x_axis = ResolvedAxis::resolve(&graph.spec.x_axis, AxisOrientation::Horizontal, scene.plot_rect_pt, Some(domain_bounds), &mut warnings);
    let mut out = Vec::with_capacity(data_slots.len());
    for (group_index, left_val, right_val) in data_slots {
        let Some(left_m) = x_axis.map_value(left_val) else {
            continue;
        };
        let Some(right_m) = x_axis.map_value(right_val) else {
            continue;
        };
        if left_m.segment_index != right_m.segment_index {
            let mid_val = 0.5 * (left_val + right_val);
            if let Some(mid_m) = x_axis.map_value(mid_val) {
                out.push(CategorySlotBound { group_index, x_min_pt: mid_m.coord_pt, x_max_pt: mid_m.coord_pt, center_pt: mid_m.coord_pt });
            }
            continue;
        }
        let x_min_pt = left_m.coord_pt.min(right_m.coord_pt);
        let x_max_pt = left_m.coord_pt.max(right_m.coord_pt);
        out.push(CategorySlotBound { group_index, x_min_pt, x_max_pt, center_pt: 0.5 * (x_min_pt + x_max_pt) });
    }
    out
}

/// Hit-test a scene point `pt` against resolved category slots (`resolve_category_slots`).
#[must_use]
pub fn hit_test_category_slot(slots: &[CategorySlotBound], scene: &ChartScene, pt: PointPt) -> Option<usize> {
    if slots.is_empty() || !pt.x.is_finite() || !pt.y.is_finite() {
        return None;
    }
    if pt.y < scene.plot_rect_pt.y || pt.y > scene.plot_rect_pt.bottom() + 24.0 {
        return None;
    }
    if pt.x < scene.plot_rect_pt.x || pt.x > scene.plot_rect_pt.right() {
        return None;
    }
    slots
        .iter()
        .filter(|slot| pt.x >= slot.x_min_pt - 1e-6 && pt.x <= slot.x_max_pt + 1e-6)
        .min_by(|a, b| (pt.x - a.center_pt).abs().total_cmp(&(pt.x - b.center_pt).abs()))
        .map(|slot| slot.group_index)
}

pub(super) struct CategoryDataSlots {
    domain_bounds: (f64, f64),
    pub(super) slots: Vec<(usize, f64, f64)>,
}

/// Safe upper bound on materialized category hit-test slots so large grouped/column tables
/// cannot trigger integer overflow or multi-gigabyte allocations during canvas hit-testing.
#[cfg(test)]
pub(super) const MAX_CATEGORY_HIT_TEST_SLOTS: usize = 65_536;
#[cfg(not(test))]
const MAX_CATEGORY_HIT_TEST_SLOTS: usize = 65_536;

pub(super) fn checked_slot_count(nrows: usize, ncols: usize) -> Option<usize> {
    let total = nrows.checked_mul(ncols)?;
    (total <= MAX_CATEGORY_HIT_TEST_SLOTS).then_some(total)
}

fn category_data_slots(spec: &GraphSpec, sheet: &DataSheet) -> Option<CategoryDataSlots> {
    match (spec.kind, &sheet.archetype) {
        (GraphKind::Column, TableArchetype::Column(col)) => {
            let slots = linear_column_slots(spec, col.data_sets.len())?;
            let count = slots.len().max(1) as f64;
            Some(CategoryDataSlots { domain_bounds: (0.0, count), slots })
        }
        (GraphKind::Column, TableArchetype::Nested(nested)) => {
            let slots = linear_column_slots(spec, nested.groups.len())?;
            let count = slots.len().max(1) as f64;
            Some(CategoryDataSlots { domain_bounds: (0.0, count), slots })
        }
        (GraphKind::Grouped, TableArchetype::Grouped(grouped)) => grouped_category_slots(spec.grouped_arrangement, grouped),
        _ => None,
    }
}

fn linear_column_slots(spec: &GraphSpec, fallback_count: usize) -> Option<Vec<(usize, f64, f64)>> {
    if spec.series.is_empty() {
        if fallback_count > MAX_CATEGORY_HIT_TEST_SLOTS {
            return None;
        }
        Some((0..fallback_count).map(|idx| (idx, idx as f64, idx as f64 + 1.0)).collect())
    } else {
        if spec.series.len() > MAX_CATEGORY_HIT_TEST_SLOTS {
            return None;
        }
        Some(spec.series.iter().enumerate().map(|(pos, s)| (s.data_set_index, pos as f64, pos as f64 + 1.0)).collect())
    }
}

pub(super) fn grouped_category_slots(arrangement: GroupedArrangement, grouped: &GroupedTable) -> Option<CategoryDataSlots> {
    let nrows = grouped.row_count();
    let ncols = grouped.data_sets.len();
    if nrows == 0 || ncols == 0 {
        return None;
    }
    if arrangement == GroupedArrangement::Separated {
        let cap = checked_slot_count(nrows, ncols)?;
        let total_span = (ncols as f64) * (nrows as f64) + (ncols.saturating_sub(1) as f64) * 0.9;
        let mut slots = Vec::with_capacity(cap);
        for c in 0..ncols {
            for r in 0..nrows {
                let cx = (c as f64) * (nrows as f64 + 0.9) + (r as f64) + 0.5;
                let idx = c.checked_mul(nrows)?.checked_add(r)?;
                slots.push((idx, cx - 0.5, cx + 0.5));
            }
        }
        return Some(CategoryDataSlots { domain_bounds: (0.0, total_span.max(1.0)), slots });
    }

    let (centers, step, dmin, dmax) = match arrangement {
        GroupedArrangement::Interleaved => {
            let _ = checked_slot_count(nrows, ncols)?;
            grouped_row_centers(grouped, nrows)
        }
        GroupedArrangement::Stacked | GroupedArrangement::Superimposed => {
            if nrows > MAX_CATEGORY_HIT_TEST_SLOTS {
                return None;
            }
            grouped_row_centers(grouped, nrows)
        }
        GroupedArrangement::Separated => return None,
    };
    let mut slots = Vec::new();
    match arrangement {
        GroupedArrangement::Interleaved => {
            let cap = checked_slot_count(nrows, ncols)?;
            let cluster_w = step * 0.76;
            let slot_w = cluster_w / ncols as f64;
            slots.reserve(cap);
            for (r, &cx) in centers.iter().enumerate() {
                for c in 0..ncols {
                    let slot_cx = cx - 0.5 * cluster_w + (c as f64 + 0.5) * slot_w;
                    let idx = r.checked_mul(ncols)?.checked_add(c)?;
                    slots.push((idx, slot_cx - 0.5 * slot_w, slot_cx + 0.5 * slot_w));
                }
            }
        }
        GroupedArrangement::Stacked | GroupedArrangement::Superimposed => {
            slots.reserve(nrows);
            for (r, &cx) in centers.iter().enumerate() {
                slots.push((r, cx - 0.5 * step, cx + 0.5 * step));
            }
        }
        GroupedArrangement::Separated => {}
    }
    Some(CategoryDataSlots { domain_bounds: (dmin, dmax), slots })
}

fn grouped_row_centers(grouped: &GroupedTable, nrows: usize) -> (Vec<f64>, f64, f64, f64) {
    if let Some(spacing) = &grouped.row_numeric_spacing
        && let Some(prefix) = spacing.get(..nrows)
        && let Some(vals) = prefix.iter().map(|opt| opt.filter(|v| v.is_finite())).collect::<Option<Vec<f64>>>()
    {
        let mut min_step = f64::INFINITY;
        for pair in vals.windows(2) {
            if let [a, b] = pair {
                let diff = (b - a).abs();
                if diff > 1e-9 && diff < min_step {
                    min_step = diff;
                }
            }
        }
        let step = if min_step.is_finite() { min_step } else { 1.0 };
        let min_v = vals.iter().copied().fold(f64::INFINITY, f64::min);
        let max_v = vals.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        return (vals, step, min_v - 0.5 * step, max_v + 0.5 * step);
    }
    let centers: Vec<f64> = (0..nrows).map(|r| r as f64 + 0.5).collect();
    (centers, 1.0, 0.0, nrows as f64)
}

fn hit_test_axis_breaks(
    plot_rect: RectPt,
    x_axis: &AxisSpec,
    y_axis: &AxisSpec,
    y2_axis: Option<&AxisSpec>,
    pt: PointPt,
    tol: f64,
) -> Option<CanvasHitTarget> {
    for (idx, pos_x) in axis_break_positions_pt(plot_rect, AxisKind::X, x_axis).into_iter().enumerate() {
        if (pt.x - pos_x).abs() <= tol && (pt.y - plot_rect.bottom()).abs() <= tol * 1.5 {
            return Some(CanvasHitTarget::AxisBreak { kind: AxisKind::X, segment_index: idx + 1 });
        }
    }
    for (idx, pos_y) in axis_break_positions_pt(plot_rect, AxisKind::Y, y_axis).into_iter().enumerate() {
        if (pt.y - pos_y).abs() <= tol && (pt.x - plot_rect.x).abs() <= tol * 1.5 {
            return Some(CanvasHitTarget::AxisBreak { kind: AxisKind::Y, segment_index: idx + 1 });
        }
    }
    if let Some(y2) = y2_axis {
        for (idx, pos_y) in axis_break_positions_pt(plot_rect, AxisKind::Y2, y2).into_iter().enumerate() {
            if (pt.y - pos_y).abs() <= tol && (pt.x - plot_rect.right()).abs() <= tol * 1.5 {
                return Some(CanvasHitTarget::AxisBreak { kind: AxisKind::Y2, segment_index: idx + 1 });
            }
        }
    }
    None
}

fn hit_test_plot_axes(plot_rect: RectPt, has_y2: bool, pt: PointPt, tol: f64) -> Option<CanvasHitTarget> {
    let endpoints = [
        (PointPt::new(plot_rect.x, plot_rect.bottom()), AxisKind::X, AxisEndpointKind::Min),
        (PointPt::new(plot_rect.x, plot_rect.y), AxisKind::Y, AxisEndpointKind::Max),
    ];
    for (anchor, kind, end) in endpoints {
        if distance(pt, anchor) <= tol * 1.5 {
            return Some(CanvasHitTarget::AxisEndpoint { kind, end });
        }
    }
    let bottom_right = PointPt::new(plot_rect.right(), plot_rect.bottom());
    if distance(pt, bottom_right) <= tol * 1.5 {
        if has_y2 && (plot_rect.bottom() - pt.y) > (plot_rect.right() - pt.x).max(0.0) {
            return Some(CanvasHitTarget::AxisEndpoint { kind: AxisKind::Y2, end: AxisEndpointKind::Min });
        }
        return Some(CanvasHitTarget::AxisEndpoint { kind: AxisKind::X, end: AxisEndpointKind::Max });
    }
    if has_y2 && distance(pt, PointPt::new(plot_rect.right(), plot_rect.y)) <= tol * 1.5 {
        return Some(CanvasHitTarget::AxisEndpoint { kind: AxisKind::Y2, end: AxisEndpointKind::Max });
    }

    if point_to_segment_distance(pt, PointPt::new(plot_rect.x, plot_rect.bottom()), PointPt::new(plot_rect.right(), plot_rect.bottom())) <= tol {
        return Some(CanvasHitTarget::Axis { kind: AxisKind::X });
    }
    if point_to_segment_distance(pt, PointPt::new(plot_rect.x, plot_rect.y), PointPt::new(plot_rect.x, plot_rect.bottom())) <= tol {
        return Some(CanvasHitTarget::Axis { kind: AxisKind::Y });
    }
    if has_y2
        && point_to_segment_distance(pt, PointPt::new(plot_rect.right(), plot_rect.y), PointPt::new(plot_rect.right(), plot_rect.bottom())) <= tol
    {
        return Some(CanvasHitTarget::Axis { kind: AxisKind::Y2 });
    }
    None
}

fn hit_test_annotation(scene: &ChartScene, annotation: &GraphAnnotation, pt: PointPt, tol: f64) -> bool {
    match annotation {
        GraphAnnotation::TextBox { bounds_pt, .. }
        | GraphAnnotation::EmbeddedResultTable { bounds_pt, .. }
        | GraphAnnotation::Shape { bounds_pt, .. }
        | GraphAnnotation::EmbeddedImage { bounds_pt, .. } => rect_contains_with_margin((*bounds_pt).into(), pt, tol),
        GraphAnnotation::ModelEquation { bounds_pt, font_size_pt, bordered, .. } => {
            resolve_model_equation_hit_bounds(scene, *bounds_pt, *font_size_pt, *bordered)
                .is_some_and(|rect| rect_contains_with_margin(rect, pt, tol))
        }
        GraphAnnotation::LineOrArrow { start_pt, end_pt, .. } => {
            point_to_segment_distance(pt, PointPt::new(start_pt.0, start_pt.1), PointPt::new(end_pt.0, end_pt.1)) <= tol
        }
    }
}

fn hit_test_resize_handles(bounds: RectPt, pt: PointPt, tol: f64) -> Option<ResizeHandleCorner> {
    crate::bbox::hit_handle(bounds, pt, tol)
}

pub(super) fn layout_item_bounds(item: &LayoutItem) -> DocRectPt {
    match item {
        LayoutItem::LiveGraph { bounds_pt, .. }
        | LayoutItem::LiveTable { bounds_pt, .. }
        | LayoutItem::TextCallout { bounds_pt, .. }
        | LayoutItem::EmbeddedImage { bounds_pt, .. } => *bounds_pt,
    }
}

pub(super) fn set_layout_item_bounds(item: &mut LayoutItem, next: DocRectPt) {
    match item {
        LayoutItem::LiveGraph { bounds_pt, .. }
        | LayoutItem::LiveTable { bounds_pt, .. }
        | LayoutItem::TextCallout { bounds_pt, .. }
        | LayoutItem::EmbeddedImage { bounds_pt, .. } => *bounds_pt = next,
    }
}

fn rect_contains_with_margin(rect: RectPt, pt: PointPt, margin: f64) -> bool {
    pt.x >= rect.x - margin && pt.x <= rect.right() + margin && pt.y >= rect.y - margin && pt.y <= rect.bottom() + margin
}

fn distance(a: PointPt, b: PointPt) -> f64 {
    (a.x - b.x).hypot(a.y - b.y)
}

fn point_to_segment_distance(pt: PointPt, a: PointPt, b: PointPt) -> f64 {
    let abx = b.x - a.x;
    let aby = b.y - a.y;
    let len_sq = abx * abx + aby * aby;
    if len_sq <= f64::EPSILON {
        return distance(pt, a);
    }
    let t = (((pt.x - a.x) * abx + (pt.y - a.y) * aby) / len_sq).clamp_or_lo(0.0, 1.0);
    let proj = PointPt::new(a.x + t * abx, a.y + t * aby);
    distance(pt, proj)
}

#[cfg(test)]
mod tests {
    use curvebook_chart::{ChartScene, Path2D, PointPt, RectPt, ScenePrimitive, StrokePaint};
    use curvebook_doc::{AxisSegment, AxisSpec};
    use curvebook_palette::Rgba8;

    use super::{AxisKind, axis_break_positions_pt, hit_test_graph_curves};

    #[test]
    fn hit_test_graph_curves_tracks_push_clip_stack_and_rejects_clipped_nearest_pt() {
        let mut scene = ChartScene::new("ht-clip", "ClipHit", 200.0, 100.0, Some(Rgba8::WHITE));
        scene.primitives.push(ScenePrimitive::PushClip { rect: RectPt::new(10.0, 10.0, 40.0, 40.0) });
        scene.primitives.push(ScenePrimitive::Path {
            path: Path2D::line(PointPt::new(0.0, 25.0), PointPt::new(100.0, 25.0)),
            fill: None,
            stroke: Some(StrokePaint::solid(Rgba8::BLACK, 1.5)),
            clip: None,
        });
        scene.primitives.push(ScenePrimitive::PopClip);

        // Inside PushClip -> hit succeeds.
        assert!(hit_test_graph_curves(&scene, PointPt::new(30.0, 25.0), 4.0).is_some());
        // Outside PushClip (even within tolerance of clip edge, nearest_pt at x=53 is outside [10, 50]) -> rejected.
        assert!(hit_test_graph_curves(&scene, PointPt::new(53.0, 25.0), 5.0).is_none());
        assert!(hit_test_graph_curves(&scene, PointPt::new(80.0, 25.0), 4.0).is_none());
    }

    #[test]
    fn axis_break_positions_guards_non_finite_and_caps_at_three_segments() {
        let plot = RectPt::new(20.0, 10.0, 200.0, 100.0);

        let mut nan_axis = AxisSpec::linear("X");
        nan_axis.gap_width_pt = f64::NAN;
        nan_axis.segments =
            vec![AxisSegment { length_share: f64::NAN, ..AxisSegment::default() }, AxisSegment { length_share: 1.0, ..AxisSegment::default() }];
        let pos = axis_break_positions_pt(plot, AxisKind::X, &nan_axis);
        assert_eq!(pos.len(), 1);
        assert!(pos.iter().all(|v| v.is_finite()));

        let mut all_nan = AxisSpec::linear("X");
        all_nan.segments = vec![
            AxisSegment { length_share: f64::NAN, ..AxisSegment::default() },
            AxisSegment { length_share: f64::INFINITY, ..AxisSegment::default() },
        ];
        assert!(axis_break_positions_pt(plot, AxisKind::X, &all_nan).is_empty());

        let mut five_segs = AxisSpec::linear("X");
        five_segs.segments = vec![AxisSegment::default(); 5];
        let capped = axis_break_positions_pt(plot, AxisKind::X, &five_segs);
        assert_eq!(capped.len(), 2, "must cap at 3 segments (2 breaks) matching ResolvedAxis");
    }
}
