//! Smart alignment and equal-spacing guide solver for graph and publication layout canvases.
//!
//! Snaps moving or resizing bounding boxes to page edges/centers/margins, sibling edges/centers,
//! equal inter-object gaps, plot origins, and optional snap grids, emitting [`SnapGuide`] overlays.

use curvebook_chart::{PointPt, RectPt};
use curvebook_math::SafeClamp;
use serde::{Deserialize, Serialize};

use crate::bbox::BboxHandle;
use crate::canvas::PhysicalUnit;
use crate::readout::format_physical_length;

/// Default minimum width/height (in points) preserved when snapping a resize edge.
const MIN_RESIZE_SPAN_PT: f64 = 12.0;

/// Orientation of a visual alignment or spacing guide during canvas drag/resize operations.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SnapOrientation {
    Vertical,
    Horizontal,
}

/// Source that produced a [`SnapGuide`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SnapSource {
    PageEdge,
    PageCenter,
    PageMargin,
    Grid,
    SiblingEdge,
    SiblingCenter,
    PlotOrigin,
    EqualGap,
    UserGuide,
}

/// Session-only user-placed ruler guide line in document points.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct UserGuide {
    pub orientation: SnapOrientation,
    pub pos_pt: f64,
}

/// Visual guide line rendered while snapping objects on a graph or publication layout canvas.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct SnapGuide {
    pub orientation: SnapOrientation,
    pub position_pt: f64,
    pub span_start_pt: f64,
    pub span_end_pt: f64,
    pub source: SnapSource,
}

/// Input parameters for [`solve_snap_guides`].
#[derive(Debug, Clone)]
pub struct SnapSolveInput<'a> {
    /// Candidate bounding box before snapping.
    pub candidate: RectPt,
    /// Optional page or plot-area bounds for edge/center/margin snapping.
    pub page_bounds: Option<RectPt>,
    /// Optional symmetric page margin inset in points (applied when `page_bounds` is `Some`).
    pub page_margin_pt: Option<f64>,
    /// Sibling bounding boxes on the same sheet (excluding the moving/resizing object).
    pub siblings: &'a [RectPt],
    /// Optional plot-frame origins to align against.
    pub plot_origins: &'a [PointPt],
    /// Session-only user-placed ruler guides to snap against.
    pub user_guides: &'a [UserGuide],
    /// Whether to fall back to grid snapping when no alignment or equal-gap target matches.
    pub snap_to_grid: bool,
    /// Grid spacing in points (ignored if `<= 0.5` or non-finite).
    pub grid_pt: f64,
    /// Maximum pull distance in points.
    pub tolerance_pt: f64,
    /// When `Some(handle)`, snaps only the moving edge(s) of `handle`; when `None`, translates the box.
    pub resize_handle: Option<BboxHandle>,
    /// Minimum width/height preserved during resize snapping.
    pub min_span_pt: f64,
}

/// Output of [`solve_snap_guides`]: the snapped bounding box and active visual guides.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SnapSolveOutput {
    pub snapped_rect: RectPt,
    pub guides: Vec<SnapGuide>,
    pub snapped_x: bool,
    pub snapped_y: bool,
}

#[derive(Debug, Clone, Copy)]
struct SnapLine {
    coord: f64,
    span_start: f64,
    span_end: f64,
    source: SnapSource,
}

#[derive(Debug, Clone, Copy)]
struct EqualGapCandidate {
    snapped_origin: f64,
    delta: f64,
    guides: [SnapGuide; 2],
}

fn rect_is_finite(r: RectPt) -> bool {
    r.x.is_finite()
        && r.y.is_finite()
        && r.width.is_finite()
        && r.height.is_finite()
        && r.right().is_finite()
        && r.bottom().is_finite()
        && r.center().x.is_finite()
        && r.center().y.is_finite()
}

/// Solve smart edge, center, equal-gap, plot-origin, and grid snapping for `input.candidate`.
#[must_use]
pub fn solve_snap_guides(input: &SnapSolveInput<'_>) -> SnapSolveOutput {
    let cand = input.candidate;
    if !rect_is_finite(cand) || !input.tolerance_pt.is_finite() || input.tolerance_pt <= 0.0 {
        return SnapSolveOutput { snapped_rect: cand, guides: Vec::new(), snapped_x: false, snapped_y: false };
    }

    let page_bounds = input.page_bounds.filter(|p| rect_is_finite(*p));
    let mut x_lines = Vec::new();
    let mut y_lines = Vec::new();
    collect_page_lines(page_bounds, input.page_margin_pt, &mut x_lines, &mut y_lines);
    collect_sibling_lines(input.siblings, cand, page_bounds, &mut x_lines, &mut y_lines);
    collect_plot_origin_lines(input.plot_origins, page_bounds, &mut x_lines, &mut y_lines);
    collect_user_guide_lines(input.user_guides, cand, page_bounds, &mut x_lines, &mut y_lines);

    match input.resize_handle {
        Some(handle) => solve_resize_snap(input, page_bounds, handle, &x_lines, &y_lines),
        None => solve_move_snap(input, page_bounds, &x_lines, &y_lines),
    }
}

fn solve_move_snap(input: &SnapSolveInput<'_>, page_bounds: Option<RectPt>, x_lines: &[SnapLine], y_lines: &[SnapLine]) -> SnapSolveOutput {
    let cand = input.candidate;
    let tol = input.tolerance_pt;
    let (cross_x0, cross_x1, cross_y0, cross_y1) = default_spans(cand, page_bounds);

    let (x_origin, x_guides, snapped_x) = snap_move_axis(
        SnapOrientation::Vertical,
        cand.x,
        cand.width,
        x_lines,
        find_equal_gap_x(cand, input.siblings, tol),
        input,
        (cross_y0, cross_y1),
    );
    let (y_origin, y_guides, snapped_y) = snap_move_axis(
        SnapOrientation::Horizontal,
        cand.y,
        cand.height,
        y_lines,
        find_equal_gap_y(cand, input.siblings, tol),
        input,
        (cross_x0, cross_x1),
    );

    let mut guides = x_guides;
    guides.extend(y_guides);
    SnapSolveOutput { snapped_rect: RectPt::new(x_origin, y_origin, cand.width, cand.height), guides, snapped_x, snapped_y }
}

fn snap_move_axis(
    orientation: SnapOrientation,
    origin: f64,
    extent: f64,
    lines: &[SnapLine],
    equal_gap: Option<EqualGapCandidate>,
    input: &SnapSolveInput<'_>,
    fallback_span: (f64, f64),
) -> (f64, Vec<SnapGuide>, bool) {
    let anchors = [0.0, extent * 0.5, extent];
    let mut best_line_delta: Option<f64> = None;
    for offset in anchors {
        let c = origin + offset;
        for line in lines {
            let delta = line.coord - c;
            if delta.abs() <= input.tolerance_pt && best_line_delta.is_none_or(|prev| delta.abs() < prev.abs()) {
                best_line_delta = Some(delta);
            }
        }
    }

    // Prefer whichever of alignment line vs. equal-gap is strictly closer.
    let use_equal_gap = match (best_line_delta, equal_gap) {
        (Some(ld), Some(eg)) => eg.delta.abs() < ld.abs(),
        (None, Some(_)) => true,
        _ => false,
    };

    if use_equal_gap && let Some(eg) = equal_gap {
        return (eg.snapped_origin, eg.guides.to_vec(), true);
    }

    if let Some(delta) = best_line_delta {
        let snapped = origin + delta;
        let mut guides = Vec::new();
        for offset in anchors {
            let aligned = snapped + offset;
            for line in lines {
                if (line.coord - aligned).abs() <= 0.01 {
                    guides.push(SnapGuide {
                        orientation,
                        position_pt: line.coord,
                        span_start_pt: line.span_start,
                        span_end_pt: line.span_end,
                        source: line.source,
                    });
                }
            }
        }
        return (snapped, guides, true);
    }

    if input.snap_to_grid && input.grid_pt.is_finite() && input.grid_pt > 0.5 {
        let grid_coord = (origin / input.grid_pt).round() * input.grid_pt;
        if (grid_coord - origin).abs() <= input.tolerance_pt {
            return (
                grid_coord,
                vec![SnapGuide {
                    orientation,
                    position_pt: grid_coord,
                    span_start_pt: fallback_span.0,
                    span_end_pt: fallback_span.1,
                    source: SnapSource::Grid,
                }],
                true,
            );
        }
    }

    (origin, Vec::new(), false)
}

fn solve_resize_snap(
    input: &SnapSolveInput<'_>,
    page_bounds: Option<RectPt>,
    handle: BboxHandle,
    x_lines: &[SnapLine],
    y_lines: &[SnapLine],
) -> SnapSolveOutput {
    let cand = input.candidate;
    let min_span = if input.min_span_pt.is_finite() { input.min_span_pt.max(1e-3) } else { MIN_RESIZE_SPAN_PT };
    let (cross_x0, cross_x1, cross_y0, cross_y1) = default_spans(cand, page_bounds);

    let mut left = cand.x;
    let mut right = cand.right();
    let mut top = cand.y;
    let mut bottom = cand.bottom();
    let mut guides = Vec::new();
    let mut snapped_x = false;
    let mut snapped_y = false;

    if handle.moves_left()
        && let Some((snapped, line_guides)) = snap_single_edge(SnapOrientation::Vertical, left, x_lines, input, (cross_y0, cross_y1))
        && right - snapped >= min_span
    {
        left = snapped;
        guides.extend(line_guides);
        snapped_x = true;
    } else if handle.moves_right()
        && let Some((snapped, line_guides)) = snap_single_edge(SnapOrientation::Vertical, right, x_lines, input, (cross_y0, cross_y1))
        && snapped - left >= min_span
    {
        right = snapped;
        guides.extend(line_guides);
        snapped_x = true;
    }

    if handle.moves_top()
        && let Some((snapped, line_guides)) = snap_single_edge(SnapOrientation::Horizontal, top, y_lines, input, (cross_x0, cross_x1))
        && bottom - snapped >= min_span
    {
        top = snapped;
        guides.extend(line_guides);
        snapped_y = true;
    } else if handle.moves_bottom()
        && let Some((snapped, line_guides)) = snap_single_edge(SnapOrientation::Horizontal, bottom, y_lines, input, (cross_x0, cross_x1))
        && snapped - top >= min_span
    {
        bottom = snapped;
        guides.extend(line_guides);
        snapped_y = true;
    }

    SnapSolveOutput { snapped_rect: RectPt::new(left, top, (right - left).max(min_span), (bottom - top).max(min_span)), guides, snapped_x, snapped_y }
}

fn snap_single_edge(
    orientation: SnapOrientation,
    edge: f64,
    lines: &[SnapLine],
    input: &SnapSolveInput<'_>,
    fallback_span: (f64, f64),
) -> Option<(f64, Vec<SnapGuide>)> {
    let mut best_delta: Option<f64> = None;
    for line in lines {
        let delta = line.coord - edge;
        if delta.abs() <= input.tolerance_pt && best_delta.is_none_or(|prev| delta.abs() < prev.abs()) {
            best_delta = Some(delta);
        }
    }
    if let Some(delta) = best_delta {
        let snapped = edge + delta;
        let guides = lines
            .iter()
            .filter(|line| (line.coord - snapped).abs() <= 0.01)
            .map(|line| SnapGuide {
                orientation,
                position_pt: line.coord,
                span_start_pt: line.span_start,
                span_end_pt: line.span_end,
                source: line.source,
            })
            .collect();
        return Some((snapped, guides));
    }
    if input.snap_to_grid && input.grid_pt.is_finite() && input.grid_pt > 0.5 {
        let grid_coord = (edge / input.grid_pt).round() * input.grid_pt;
        if (grid_coord - edge).abs() <= input.tolerance_pt {
            return Some((
                grid_coord,
                vec![SnapGuide {
                    orientation,
                    position_pt: grid_coord,
                    span_start_pt: fallback_span.0,
                    span_end_pt: fallback_span.1,
                    source: SnapSource::Grid,
                }],
            ));
        }
    }
    None
}

fn default_spans(cand: RectPt, page_bounds: Option<RectPt>) -> (f64, f64, f64, f64) {
    if let Some(page) = page_bounds { (page.x, page.right(), page.y, page.bottom()) } else { (cand.x, cand.right(), cand.y, cand.bottom()) }
}

fn collect_page_lines(page_bounds: Option<RectPt>, margin_pt: Option<f64>, x_lines: &mut Vec<SnapLine>, y_lines: &mut Vec<SnapLine>) {
    let Some(page) = page_bounds.filter(|p| rect_is_finite(*p)) else {
        return;
    };
    let (x0, x1, y0, y1) = (page.x, page.right(), page.y, page.bottom());
    x_lines.push(SnapLine { coord: x0, span_start: y0, span_end: y1, source: SnapSource::PageEdge });
    x_lines.push(SnapLine { coord: page.center().x, span_start: y0, span_end: y1, source: SnapSource::PageCenter });
    x_lines.push(SnapLine { coord: x1, span_start: y0, span_end: y1, source: SnapSource::PageEdge });
    y_lines.push(SnapLine { coord: y0, span_start: x0, span_end: x1, source: SnapSource::PageEdge });
    y_lines.push(SnapLine { coord: page.center().y, span_start: x0, span_end: x1, source: SnapSource::PageCenter });
    y_lines.push(SnapLine { coord: y1, span_start: x0, span_end: x1, source: SnapSource::PageEdge });

    if let Some(m) = margin_pt.filter(|v| v.is_finite() && *v > 0.0) {
        if page.width > m * 2.5 {
            x_lines.push(SnapLine { coord: x0 + m, span_start: y0, span_end: y1, source: SnapSource::PageMargin });
            x_lines.push(SnapLine { coord: x1 - m, span_start: y0, span_end: y1, source: SnapSource::PageMargin });
        }
        if page.height > m * 2.5 {
            y_lines.push(SnapLine { coord: y0 + m, span_start: x0, span_end: x1, source: SnapSource::PageMargin });
            y_lines.push(SnapLine { coord: y1 - m, span_start: x0, span_end: x1, source: SnapSource::PageMargin });
        }
    }
}

fn collect_sibling_lines(siblings: &[RectPt], cand: RectPt, page_bounds: Option<RectPt>, x_lines: &mut Vec<SnapLine>, y_lines: &mut Vec<SnapLine>) {
    for &sib in siblings {
        if !rect_is_finite(sib) {
            continue;
        }
        let (y_start, y_end) = match page_bounds {
            Some(page) => (page.y, page.bottom()),
            None => (cand.y.min(sib.y), cand.bottom().max(sib.bottom())),
        };
        let (x_start, x_end) = match page_bounds {
            Some(page) => (page.x, page.right()),
            None => (cand.x.min(sib.x), cand.right().max(sib.right())),
        };
        x_lines.push(SnapLine { coord: sib.x, span_start: y_start, span_end: y_end, source: SnapSource::SiblingEdge });
        x_lines.push(SnapLine { coord: sib.center().x, span_start: y_start, span_end: y_end, source: SnapSource::SiblingCenter });
        x_lines.push(SnapLine { coord: sib.right(), span_start: y_start, span_end: y_end, source: SnapSource::SiblingEdge });
        y_lines.push(SnapLine { coord: sib.y, span_start: x_start, span_end: x_end, source: SnapSource::SiblingEdge });
        y_lines.push(SnapLine { coord: sib.center().y, span_start: x_start, span_end: x_end, source: SnapSource::SiblingCenter });
        y_lines.push(SnapLine { coord: sib.bottom(), span_start: x_start, span_end: x_end, source: SnapSource::SiblingEdge });
    }
}

fn collect_plot_origin_lines(plot_origins: &[PointPt], page_bounds: Option<RectPt>, x_lines: &mut Vec<SnapLine>, y_lines: &mut Vec<SnapLine>) {
    let (x0, x1, y0, y1) = match page_bounds {
        Some(page) => (page.x, page.right(), page.y, page.bottom()),
        None => (0.0, 0.0, 0.0, 0.0),
    };
    for &origin in plot_origins {
        if origin.x.is_finite() {
            x_lines.push(SnapLine { coord: origin.x, span_start: y0, span_end: y1, source: SnapSource::PlotOrigin });
        }
        if origin.y.is_finite() {
            y_lines.push(SnapLine { coord: origin.y, span_start: x0, span_end: x1, source: SnapSource::PlotOrigin });
        }
    }
}

fn collect_user_guide_lines(
    user_guides: &[UserGuide],
    cand: RectPt,
    page_bounds: Option<RectPt>,
    x_lines: &mut Vec<SnapLine>,
    y_lines: &mut Vec<SnapLine>,
) {
    let (x0, x1, y0, y1) = default_spans(cand, page_bounds);
    for &guide in user_guides {
        if !guide.pos_pt.is_finite() {
            continue;
        }
        match guide.orientation {
            SnapOrientation::Vertical => {
                x_lines.push(SnapLine { coord: guide.pos_pt, span_start: y0, span_end: y1, source: SnapSource::UserGuide });
            }
            SnapOrientation::Horizontal => {
                y_lines.push(SnapLine { coord: guide.pos_pt, span_start: x0, span_end: x1, source: SnapSource::UserGuide });
            }
        }
    }
}

/// Detect horizontal equal-gap snapping among siblings that share a vertical band with `cand`.
fn find_equal_gap_x(cand: RectPt, siblings: &[RectPt], tol: f64) -> Option<EqualGapCandidate> {
    let mut row: Vec<RectPt> =
        siblings.iter().copied().filter(|s| rect_is_finite(*s) && ranges_overlap(cand.y, cand.bottom(), s.y, s.bottom())).collect();
    if row.len() < 2 {
        return None;
    }
    row.sort_by(|a, b| a.x.total_cmp(&b.x));

    let mut best: Option<EqualGapCandidate> = None;
    let mid_y = cand.center().y;

    // 1. Candidate centered between two adjacent siblings A and B: gap(A, cand) == gap(cand, B).
    for pair in row.windows(2) {
        let [a, b] = *pair else { continue };
        let avail = b.x - a.right();
        if avail <= cand.width {
            continue;
        }
        let target_gap = (avail - cand.width) * 0.5;
        let target_x = a.right() + target_gap;
        let delta = target_x - cand.x;
        if delta.abs() <= tol && best.is_none_or(|prev| delta.abs() < prev.delta.abs()) {
            let guides = [
                SnapGuide {
                    orientation: SnapOrientation::Horizontal,
                    position_pt: mid_y,
                    span_start_pt: a.right(),
                    span_end_pt: target_x,
                    source: SnapSource::EqualGap,
                },
                SnapGuide {
                    orientation: SnapOrientation::Horizontal,
                    position_pt: mid_y,
                    span_start_pt: target_x + cand.width,
                    span_end_pt: b.x,
                    source: SnapSource::EqualGap,
                },
            ];
            best = Some(EqualGapCandidate { snapped_origin: target_x, delta, guides });
        }
    }

    // 2. Candidate continuing the gap of an adjacent sibling pair (A, B) to the right of B or left of A.
    for pair in row.windows(2) {
        let [a, b] = *pair else { continue };
        let gap = b.x - a.right();
        if gap <= 0.5 {
            continue;
        }
        // Right of B: cand.x == b.right() + gap
        let right_x = b.right() + gap;
        let d_right = right_x - cand.x;
        if d_right.abs() <= tol && best.is_none_or(|prev| d_right.abs() < prev.delta.abs()) {
            let guides = [
                SnapGuide {
                    orientation: SnapOrientation::Horizontal,
                    position_pt: mid_y,
                    span_start_pt: a.right(),
                    span_end_pt: b.x,
                    source: SnapSource::EqualGap,
                },
                SnapGuide {
                    orientation: SnapOrientation::Horizontal,
                    position_pt: mid_y,
                    span_start_pt: b.right(),
                    span_end_pt: right_x,
                    source: SnapSource::EqualGap,
                },
            ];
            best = Some(EqualGapCandidate { snapped_origin: right_x, delta: d_right, guides });
        }
        // Left of A: cand.right() == a.x - gap => cand.x == a.x - gap - cand.width
        let left_x = a.x - gap - cand.width;
        let d_left = left_x - cand.x;
        if d_left.abs() <= tol && best.is_none_or(|prev| d_left.abs() < prev.delta.abs()) {
            let guides = [
                SnapGuide {
                    orientation: SnapOrientation::Horizontal,
                    position_pt: mid_y,
                    span_start_pt: left_x + cand.width,
                    span_end_pt: a.x,
                    source: SnapSource::EqualGap,
                },
                SnapGuide {
                    orientation: SnapOrientation::Horizontal,
                    position_pt: mid_y,
                    span_start_pt: a.right(),
                    span_end_pt: b.x,
                    source: SnapSource::EqualGap,
                },
            ];
            best = Some(EqualGapCandidate { snapped_origin: left_x, delta: d_left, guides });
        }
    }

    best
}

/// Detect vertical equal-gap snapping among siblings that share a horizontal band with `cand`.
fn find_equal_gap_y(cand: RectPt, siblings: &[RectPt], tol: f64) -> Option<EqualGapCandidate> {
    let mut col: Vec<RectPt> =
        siblings.iter().copied().filter(|s| rect_is_finite(*s) && ranges_overlap(cand.x, cand.right(), s.x, s.right())).collect();
    if col.len() < 2 {
        return None;
    }
    col.sort_by(|a, b| a.y.total_cmp(&b.y));

    let mut best: Option<EqualGapCandidate> = None;
    let mid_x = cand.center().x;

    // 1. Candidate centered between two vertically adjacent siblings A and B.
    for pair in col.windows(2) {
        let [a, b] = *pair else { continue };
        let avail = b.y - a.bottom();
        if avail <= cand.height {
            continue;
        }
        let target_gap = (avail - cand.height) * 0.5;
        let target_y = a.bottom() + target_gap;
        let delta = target_y - cand.y;
        if delta.abs() <= tol && best.is_none_or(|prev| delta.abs() < prev.delta.abs()) {
            let guides = [
                SnapGuide {
                    orientation: SnapOrientation::Vertical,
                    position_pt: mid_x,
                    span_start_pt: a.bottom(),
                    span_end_pt: target_y,
                    source: SnapSource::EqualGap,
                },
                SnapGuide {
                    orientation: SnapOrientation::Vertical,
                    position_pt: mid_x,
                    span_start_pt: target_y + cand.height,
                    span_end_pt: b.y,
                    source: SnapSource::EqualGap,
                },
            ];
            best = Some(EqualGapCandidate { snapped_origin: target_y, delta, guides });
        }
    }

    // 2. Candidate continuing the vertical gap of an adjacent pair (A, B) below B or above A.
    for pair in col.windows(2) {
        let [a, b] = *pair else { continue };
        let gap = b.y - a.bottom();
        if gap <= 0.5 {
            continue;
        }
        let below_y = b.bottom() + gap;
        let d_below = below_y - cand.y;
        if d_below.abs() <= tol && best.is_none_or(|prev| d_below.abs() < prev.delta.abs()) {
            let guides = [
                SnapGuide {
                    orientation: SnapOrientation::Vertical,
                    position_pt: mid_x,
                    span_start_pt: a.bottom(),
                    span_end_pt: b.y,
                    source: SnapSource::EqualGap,
                },
                SnapGuide {
                    orientation: SnapOrientation::Vertical,
                    position_pt: mid_x,
                    span_start_pt: b.bottom(),
                    span_end_pt: below_y,
                    source: SnapSource::EqualGap,
                },
            ];
            best = Some(EqualGapCandidate { snapped_origin: below_y, delta: d_below, guides });
        }
        let above_y = a.y - gap - cand.height;
        let d_above = above_y - cand.y;
        if d_above.abs() <= tol && best.is_none_or(|prev| d_above.abs() < prev.delta.abs()) {
            let guides = [
                SnapGuide {
                    orientation: SnapOrientation::Vertical,
                    position_pt: mid_x,
                    span_start_pt: above_y + cand.height,
                    span_end_pt: a.y,
                    source: SnapSource::EqualGap,
                },
                SnapGuide {
                    orientation: SnapOrientation::Vertical,
                    position_pt: mid_x,
                    span_start_pt: a.bottom(),
                    span_end_pt: b.y,
                    source: SnapSource::EqualGap,
                },
            ];
            best = Some(EqualGapCandidate { snapped_origin: above_y, delta: d_above, guides });
        }
    }

    best
}

fn ranges_overlap(a0: f64, a1: f64, b0: f64, b1: f64) -> bool {
    a0 < b1 && b0 < a1
}

/// Read-only redline distance measurement between a selected object and a hovered sibling or page
/// boundary, produced by [`solve_distance_guides`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DistanceGuide {
    /// Measured segment start on the selected object's edge (in document points).
    pub start_pt: PointPt,
    /// Measured segment end on the target object or page edge (in document points).
    pub end_pt: PointPt,
    /// Absolute distance in document points (`> 1e-9`).
    pub length_pt: f64,
    /// Formatted distance label in the active physical unit (`mm`, `in`, or `pt`).
    pub label: String,
    /// Axis along which this distance segment runs (`Horizontal` = X gap, `Vertical` = Y gap).
    pub orientation: SnapOrientation,
    /// Optional dashed extension line from the target's edge out to the measured segment when the
    /// two rectangles do not overlap on the perpendicular axis.
    pub extension: Option<[PointPt; 2]>,
}

fn rect_is_valid_non_neg(r: RectPt) -> bool {
    rect_is_finite(r) && r.width >= 0.0 && r.height >= 0.0
}

/// Solve read-only redline distance guides from `selected` to either a hovered sibling (`Some`)
/// or the containing `page_rect` (`None`), labelling lengths in `unit`.
///
/// - Against a sibling (`target = Some(sib)`): along an axis where the two boxes are disjoint,
///   emits one gap segment between their facing edges; along an axis where they overlap (or one
///   contains the other), emits edge-to-edge segments between left/left (top/top) and right/right
///   (bottom/bottom) edges.
/// - Against the page (`target = None`): always emits edge-to-edge margin segments from `selected`
///   to the left, right, top, and bottom edges of `page_rect`.
/// - Each segment runs across the midpoint of the perpendicular overlap (or `selected`'s midpoint
///   when disjoint on the perpendicular axis, adding a dashed `extension` from the target edge).
/// - Non-finite/negative-dimension inputs return empty, and zero-length (`<= 1e-9 pt`) segments
///   are omitted.
#[must_use]
pub fn solve_distance_guides(selected: RectPt, target: Option<RectPt>, page_rect: RectPt, unit: PhysicalUnit) -> Vec<DistanceGuide> {
    let (to, is_page) = match target {
        Some(sib) => (sib, false),
        None => (page_rect, true),
    };
    if !rect_is_valid_non_neg(selected) || !rect_is_valid_non_neg(to) {
        return Vec::new();
    }

    let mut out = Vec::new();
    for horizontal in [true, false] {
        let ((f0, f1), (t0, t1)) =
            if horizontal { ((selected.x, selected.right()), (to.x, to.right())) } else { ((selected.y, selected.bottom()), (to.y, to.bottom())) };
        let ((g0, g1), (u0, u1)) =
            if horizontal { ((selected.y, selected.bottom()), (to.y, to.bottom())) } else { ((selected.x, selected.right()), (to.x, to.right())) };
        let lo = g0.max(u0);
        let hi = g1.min(u1);
        let across = if lo <= hi { (lo + hi) * 0.5 } else { (g0 + g1) * 0.5 };
        let pt = |u: f64, c: f64| if horizontal { PointPt::new(u, c) } else { PointPt::new(c, u) };
        let orientation = if horizontal { SnapOrientation::Horizontal } else { SnapOrientation::Vertical };

        let pairs: [(f64, f64); 2];
        let count: usize;
        if !is_page && f1 <= t0 {
            pairs = [(f1, t0), (0.0, 0.0)];
            count = 1;
        } else if !is_page && t1 <= f0 {
            pairs = [(f0, t1), (0.0, 0.0)];
            count = 1;
        } else {
            pairs = [(f0, t0), (f1, t1)];
            count = 2;
        }

        for &(fu, tu) in pairs.iter().take(count) {
            let length_pt = (tu - fu).abs();
            if !length_pt.is_finite() || length_pt <= 1e-9 {
                continue;
            }
            let on_edge = across.clamp_or_lo(u0, u1);
            let extension = ((on_edge - across).abs() > 1e-9).then(|| [pt(tu, on_edge), pt(tu, across)]);
            out.push(DistanceGuide {
                start_pt: pt(fu, across),
                end_pt: pt(tu, across),
                length_pt,
                label: format_physical_length(length_pt, unit),
                orientation,
                extension,
            });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snaps_equal_horizontal_gap() {
        let siblings = [RectPt::new(20.0, 40.0, 60.0, 50.0), RectPt::new(100.0, 40.0, 60.0, 50.0)];
        // Gap between siblings is 20 pt. Place candidate near 160 + 20 = 180.
        let cand = RectPt::new(182.0, 40.0, 60.0, 50.0);
        let out = solve_snap_guides(&SnapSolveInput {
            candidate: cand,
            page_bounds: Some(RectPt::new(0.0, 0.0, 400.0, 300.0)),
            page_margin_pt: None,
            siblings: &siblings,
            plot_origins: &[],
            user_guides: &[],
            snap_to_grid: false,
            grid_pt: 6.0,
            tolerance_pt: 5.0,
            resize_handle: None,
            min_span_pt: 12.0,
        });
        assert!((out.snapped_rect.x - 180.0).abs() < 1e-9);
        assert!(out.guides.iter().any(|g| g.source == SnapSource::EqualGap));
    }

    #[test]
    fn solve_snap_guides_ignores_non_finite_page_bounds_and_siblings() {
        // 1. Non-finite page_bounds must not inject NaN/Inf guides or break grid/sibling snapping.
        let finite_sib = [RectPt::new(100.0, 40.0, 60.0, 50.0)];
        for bad_page in [RectPt { x: f64::NAN, y: 0.0, width: 400.0, height: 300.0 }, RectPt { x: 0.0, y: 0.0, width: f64::INFINITY, height: 300.0 }]
        {
            let out = solve_snap_guides(&SnapSolveInput {
                candidate: RectPt::new(101.0, 40.0, 60.0, 50.0),
                page_bounds: Some(bad_page),
                page_margin_pt: Some(12.0),
                siblings: &finite_sib,
                plot_origins: &[],
                user_guides: &[],
                snap_to_grid: true,
                grid_pt: 10.0,
                tolerance_pt: 5.0,
                resize_handle: None,
                min_span_pt: 12.0,
            });
            assert!((out.snapped_rect.x - 100.0).abs() < 1e-9);
            assert!(
                out.guides.iter().all(|g| g.position_pt.is_finite() && g.span_start_pt.is_finite() && g.span_end_pt.is_finite()),
                "all emitted guides must be finite, got {:?}",
                out.guides
            );
        }

        // 2. Sibling with finite Y/height and NaN X must not poison horizontal equal-gap snapping.
        let row_sibs =
            [RectPt::new(20.0, 40.0, 60.0, 50.0), RectPt { x: f64::NAN, y: 40.0, width: 60.0, height: 50.0 }, RectPt::new(100.0, 40.0, 60.0, 50.0)];
        let out_x = solve_snap_guides(&SnapSolveInput {
            candidate: RectPt::new(182.0, 40.0, 60.0, 50.0),
            page_bounds: None,
            page_margin_pt: None,
            siblings: &row_sibs,
            plot_origins: &[],
            user_guides: &[],
            snap_to_grid: false,
            grid_pt: 6.0,
            tolerance_pt: 5.0,
            resize_handle: None,
            min_span_pt: 12.0,
        });
        assert!((out_x.snapped_rect.x - 180.0).abs() < 1e-9, "got {}", out_x.snapped_rect.x);
        assert!(out_x.guides.iter().any(|g| g.source == SnapSource::EqualGap));

        // 3. Sibling with finite X/width and Inf Y must not poison vertical equal-gap snapping.
        let col_sibs = [
            RectPt::new(40.0, 20.0, 50.0, 60.0),
            RectPt { x: 40.0, y: f64::INFINITY, width: 50.0, height: 60.0 },
            RectPt::new(40.0, 100.0, 50.0, 60.0),
        ];
        let out_y = solve_snap_guides(&SnapSolveInput {
            candidate: RectPt::new(40.0, 182.0, 50.0, 60.0),
            page_bounds: None,
            page_margin_pt: None,
            siblings: &col_sibs,
            plot_origins: &[],
            user_guides: &[],
            snap_to_grid: false,
            grid_pt: 6.0,
            tolerance_pt: 5.0,
            resize_handle: None,
            min_span_pt: 12.0,
        });
        assert!((out_y.snapped_rect.y - 180.0).abs() < 1e-9, "got {}", out_y.snapped_rect.y);
        assert!(out_y.guides.iter().any(|g| g.source == SnapSource::EqualGap));
    }

    #[test]
    fn snaps_resize_edge_without_moving_opposite_anchor() {
        let siblings = [RectPt::new(200.0, 100.0, 50.0, 50.0)];
        let cand = RectPt::new(40.0, 40.0, 158.0, 50.0); // right = 198, within 5pt of 200
        let out = solve_snap_guides(&SnapSolveInput {
            candidate: cand,
            page_bounds: Some(RectPt::new(0.0, 0.0, 400.0, 300.0)),
            page_margin_pt: None,
            siblings: &siblings,
            plot_origins: &[],
            user_guides: &[],
            snap_to_grid: false,
            grid_pt: 6.0,
            tolerance_pt: 5.0,
            resize_handle: Some(BboxHandle::Right),
            min_span_pt: 12.0,
        });
        assert!((out.snapped_rect.x - 40.0).abs() < 1e-9);
        assert!((out.snapped_rect.right() - 200.0).abs() < 1e-9);
        assert!(out.snapped_x);
        assert!(!out.snapped_y);
    }

    #[test]
    fn solve_distance_guides_disjoint_siblings_emits_gap_and_diagonal_extension() {
        let page = RectPt::new(0.0, 0.0, 400.0, 300.0);
        // Horizontally disjoint, vertically overlapping -> 1 X gap (no extension), 2 Y edge-to-edge lines.
        let sel = RectPt::new(20.0, 40.0, 60.0, 50.0);
        let sib = RectPt::new(110.0, 50.0, 60.0, 60.0);
        let guides = solve_distance_guides(sel, Some(sib), page, PhysicalUnit::Points);
        let horiz: Vec<&DistanceGuide> = guides.iter().filter(|g| g.orientation == SnapOrientation::Horizontal).collect();
        assert_eq!(horiz.len(), 1);
        assert!((horiz[0].length_pt - 30.0).abs() < 1e-9);
        assert_eq!(horiz[0].label, "30.0 pt");
        assert!(horiz[0].extension.is_none());
        // Midpoint of vertical overlap [50, 90] is 70.
        assert!((horiz[0].start_pt.y - 70.0).abs() < 1e-9);

        // Diagonally disjoint -> 1 X gap + 1 Y gap, both with dashed extension lines.
        let diag_sib = RectPt::new(120.0, 140.0, 50.0, 40.0);
        let diag = solve_distance_guides(sel, Some(diag_sib), page, PhysicalUnit::Inches);
        assert_eq!(diag.len(), 2);
        assert!(diag.iter().all(|g| g.extension.is_some()));
        let hx = diag.iter().find(|g| g.orientation == SnapOrientation::Horizontal).expect("horizontal guide");
        assert!((hx.length_pt - 40.0).abs() < 1e-9);
        assert_eq!(hx.label, "0.56 in");
        let hy = diag.iter().find(|g| g.orientation == SnapOrientation::Vertical).expect("vertical guide");
        assert!((hy.length_pt - 50.0).abs() < 1e-9);
    }

    #[test]
    fn solve_distance_guides_overlapping_and_page_margins_omit_zero_length() {
        let page = RectPt::new(0.0, 0.0, 400.0, 300.0);
        // Overlapping on both axes, flush on left edge (x == 50) -> left-to-left omitted.
        let sel = RectPt::new(50.0, 40.0, 80.0, 60.0);
        let sib = RectPt::new(50.0, 60.0, 120.0, 80.0);
        let overlap = solve_distance_guides(sel, Some(sib), page, PhysicalUnit::Points);
        let hx: Vec<&DistanceGuide> = overlap.iter().filter(|g| g.orientation == SnapOrientation::Horizontal).collect();
        let hy: Vec<&DistanceGuide> = overlap.iter().filter(|g| g.orientation == SnapOrientation::Vertical).collect();
        assert_eq!(hx.len(), 1, "flush left edge must be omitted");
        assert!((hx[0].length_pt - 40.0).abs() < 1e-9);
        assert_eq!(hy.len(), 2);

        // Page margins (target = None): flush with top edge (y == 0) -> 3 margins (left, right, bottom).
        let flush_top = RectPt::new(36.0, 0.0, 100.0, 80.0);
        let margins = solve_distance_guides(flush_top, None, page, PhysicalUnit::Millimeters);
        assert_eq!(margins.len(), 3, "expected left, right, bottom margins; got {margins:?}");
        assert!(margins.iter().all(|g| g.label.ends_with(" mm")));
        assert!(margins.iter().all(|g| g.extension.is_none()));
    }

    #[test]
    fn solve_distance_guides_guards_nan_inf_and_negative_dims() {
        let valid = RectPt::new(20.0, 20.0, 60.0, 40.0);
        let page = RectPt::new(0.0, 0.0, 400.0, 300.0);
        assert!(solve_distance_guides(RectPt { x: f64::NAN, y: 0.0, width: 50.0, height: 50.0 }, None, page, PhysicalUnit::Points).is_empty());
        assert!(
            solve_distance_guides(valid, Some(RectPt { x: 100.0, y: f64::INFINITY, width: 50.0, height: 50.0 }), page, PhysicalUnit::Points)
                .is_empty()
        );
        assert!(solve_distance_guides(valid, None, RectPt { x: 0.0, y: 0.0, width: -10.0, height: 300.0 }, PhysicalUnit::Points).is_empty());
        // Touching edge-to-edge on X and aligned on Y -> 0 guides.
        let touching = RectPt::new(80.0, 20.0, 60.0, 40.0);
        assert!(solve_distance_guides(valid, Some(touching), page, PhysicalUnit::Points).is_empty());
    }
}
