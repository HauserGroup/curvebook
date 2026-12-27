//! Pure-Rust table column-width and border-coalescing layout primitives (`curvebook-chart`).
//!
//! Provides two deterministic, panic-free primitives shared by live embedded tables and
//! fit-summary cards:
//!
//! 1. **Water-filling fair shrink ([`shrink_auto_columns`]):** When desired column widths exceed
//!    `max_width`, iteratively locks columns that already fit within the current fair share (or
//!    minimum floor) and redistributes remaining space only among overlarge columns so narrow
//!    numeric columns are never crushed next to wide text columns.
//! 2. **Priority-ordered coalesced border segments ([`coalesce_table_borders`]):** Merges
//!    contiguous collinear horizontal/vertical border runs with identical stroke and priority,
//!    resolves overlapping segments by priority (`ExplicitLine > CellStroke > GridStroke`), and
//!    emits segments in deterministic z-order (`GridStroke`, then `CellStroke`, then
//!    `ExplicitLine`) so SVG/PDF table exports never double-stroke shared borders.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use crate::scene::{Path2D, PointPt, RectPt, ScenePrimitive, StrokePaint};

/// Coordinate matching tolerance in PostScript points used for collinear grouping and endpoint
/// snapping during border coalescing.
pub const BORDER_COORD_EPS_PT: f64 = 1e-6;

/// Water-filling fair column shrink for auto-sized table columns.
///
/// Given each column's desired width in PostScript points and a target `max_width`:
///
/// - If `desired` is empty, returns an empty vector.
/// - Non-finite or negative entries in `desired` are sanitized to `0.0`.
/// - If `max_width` is non-finite or `<= 0.0`, returns all zeros.
/// - If `sum(desired) <= max_width`, returns the sanitized desired widths unchanged.
/// - Otherwise, iteratively locks columns with `desired <= fair_share` and redistributes the
///   remaining budget evenly among the remaining overlarge columns.
///
/// The returned widths are always finite, non-negative, and sum to at most `max_width` (within
/// floating-point rounding).
#[must_use]
pub fn shrink_auto_columns(desired: &[f64], max_width: f64) -> Vec<f64> {
    let n = desired.len();
    if n == 0 {
        return Vec::new();
    }
    let max_w = if max_width.is_finite() && max_width > 0.0 { max_width } else { 0.0 };
    if max_w == 0.0 {
        return vec![0.0; n];
    }

    let sanitized: Vec<f64> = desired.iter().map(|&w| if w.is_finite() && w > 0.0 { w } else { 0.0 }).collect();
    let total_desired: f64 = sanitized.iter().copied().sum();
    if total_desired <= max_w {
        return sanitized;
    }

    let mut locked = vec![false; n];
    let mut widths = vec![0.0_f64; n];
    let mut remaining = max_w;
    let mut unlocked_count = n;

    while unlocked_count > 0 {
        let fair_share = remaining / (unlocked_count as f64);
        let mut locked_any = false;
        for (&d, (is_locked, out_w)) in sanitized.iter().zip(locked.iter_mut().zip(widths.iter_mut())) {
            if !*is_locked && d <= fair_share {
                *is_locked = true;
                *out_w = d;
                remaining = (remaining - d).max(0.0);
                unlocked_count = unlocked_count.saturating_sub(1);
                locked_any = true;
            }
        }
        if !locked_any {
            break;
        }
    }

    if unlocked_count > 0 {
        let share = (remaining / (unlocked_count as f64)).max(0.0);
        for (&is_locked, out_w) in locked.iter().zip(widths.iter_mut()) {
            if !is_locked {
                *out_w = share;
            }
        }
    }

    widths
}

/// Priority tier for table border segments.
///
/// Higher-priority strokes override lower-priority strokes on overlapping sub-intervals
/// (`ExplicitLine > CellStroke > GridStroke`), and coalesced segments are emitted in ascending
/// priority z-order (`GridStroke`, then `CellStroke`, then `ExplicitLine`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum StrokePriority {
    /// Default interior table gridlines (lowest priority and z-order).
    GridStroke,
    /// Cell-level or header-divider strokes (override `GridStroke`, overridden by `ExplicitLine`).
    CellStroke,
    /// Explicit outer frame or rule lines (highest priority and z-order).
    ExplicitLine,
}

/// Axis orientation of a [`TableBorderSegment`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum BorderOrientation {
    /// Horizontal segment at fixed `y = fixed_pt`, spanning `x ∈ [start_pt, end_pt]`.
    Horizontal,
    /// Vertical segment at fixed `x = fixed_pt`, spanning `y ∈ [start_pt, end_pt]`.
    Vertical,
}

/// Axis-aligned table border segment with stroke paint and priority tier.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct TableBorderSegment {
    /// Horizontal or vertical orientation.
    pub orientation: BorderOrientation,
    /// Fixed axis coordinate (`y` for horizontal, `x` for vertical) in PostScript points.
    pub fixed_pt: f64,
    /// Start coordinate along the varying axis in PostScript points.
    pub start_pt: f64,
    /// End coordinate along the varying axis in PostScript points.
    pub end_pt: f64,
    /// Stroke style for this border segment.
    pub stroke: StrokePaint,
    /// Overlap resolution and z-order priority tier.
    pub priority: StrokePriority,
}

impl TableBorderSegment {
    /// Construct a horizontal border segment at `y = y_pt` spanning `x ∈ [x0_pt, x1_pt]`.
    #[must_use]
    pub const fn horizontal(y_pt: f64, x0_pt: f64, x1_pt: f64, stroke: StrokePaint, priority: StrokePriority) -> Self {
        Self { orientation: BorderOrientation::Horizontal, fixed_pt: y_pt, start_pt: x0_pt, end_pt: x1_pt, stroke, priority }
    }

    /// Construct a vertical border segment at `x = x_pt` spanning `y ∈ [y0_pt, y1_pt]`.
    #[must_use]
    pub const fn vertical(x_pt: f64, y0_pt: f64, y1_pt: f64, stroke: StrokePaint, priority: StrokePriority) -> Self {
        Self { orientation: BorderOrientation::Vertical, fixed_pt: x_pt, start_pt: y0_pt, end_pt: y1_pt, stroke, priority }
    }

    /// Construct the four border segments forming the perimeter of `rect`.
    #[must_use]
    pub fn rect_frame(rect: RectPt, stroke: StrokePaint, priority: StrokePriority) -> [Self; 4] {
        [
            Self::horizontal(rect.y, rect.x, rect.right(), stroke, priority),
            Self::horizontal(rect.bottom(), rect.x, rect.right(), stroke, priority),
            Self::vertical(rect.x, rect.y, rect.bottom(), stroke, priority),
            Self::vertical(rect.right(), rect.y, rect.bottom(), stroke, priority),
        ]
    }

    /// Convert this border segment into its `(from, to)` endpoints in PostScript points.
    #[must_use]
    pub const fn to_points(self) -> (PointPt, PointPt) {
        match self.orientation {
            BorderOrientation::Horizontal => (PointPt::new(self.start_pt, self.fixed_pt), PointPt::new(self.end_pt, self.fixed_pt)),
            BorderOrientation::Vertical => (PointPt::new(self.fixed_pt, self.start_pt), PointPt::new(self.fixed_pt, self.end_pt)),
        }
    }

    /// Convert this border segment into a stroked [`ScenePrimitive::Path`].
    #[must_use]
    pub fn to_scene_primitive(self) -> ScenePrimitive {
        let (from, to) = self.to_points();
        ScenePrimitive::Path { path: Path2D::line(from, to), fill: None, stroke: Some(self.stroke), clip: None }
    }
}

#[derive(Debug, Clone, Copy)]
struct IndexedSegment {
    seg: TableBorderSegment,
    orig_idx: usize,
}

fn strokes_equal(a: StrokePaint, b: StrokePaint) -> bool {
    a.color == b.color && (a.width_pt - b.width_pt).abs() <= BORDER_COORD_EPS_PT && a.dash == b.dash && a.cap == b.cap && a.join == b.join
}

fn find_endpoint_index(endpoints: &[f64], value: f64) -> Option<usize> {
    let pos = endpoints.partition_point(|&e| e < value - BORDER_COORD_EPS_PT);
    if let Some(&e) = endpoints.get(pos)
        && (e - value).abs() <= BORDER_COORD_EPS_PT
    {
        return Some(pos);
    }
    if pos > 0
        && let Some(&prev) = endpoints.get(pos - 1)
        && (prev - value).abs() <= BORDER_COORD_EPS_PT
    {
        return Some(pos - 1);
    }
    None
}

fn coalesce_collinear_group(group: &[IndexedSegment], out: &mut Vec<TableBorderSegment>) {
    let Some(first) = group.first() else {
        return;
    };
    let orientation = first.seg.orientation;
    let fixed_pt = first.seg.fixed_pt;

    let mut raw_endpoints = Vec::with_capacity(group.len().saturating_mul(2));
    for item in group {
        raw_endpoints.push(item.seg.start_pt);
        raw_endpoints.push(item.seg.end_pt);
    }
    raw_endpoints.sort_by(f64::total_cmp);

    let mut endpoints: Vec<f64> = Vec::with_capacity(raw_endpoints.len());
    for e in raw_endpoints {
        match endpoints.last() {
            Some(&prev) if (e - prev).abs() <= BORDER_COORD_EPS_PT => {}
            _ => endpoints.push(e),
        }
    }
    if endpoints.len() < 2 {
        return;
    }

    let mut starts: Vec<Vec<usize>> = vec![Vec::new(); endpoints.len()];
    let mut ends: Vec<Vec<usize>> = vec![Vec::new(); endpoints.len()];
    for (local_idx, item) in group.iter().enumerate() {
        if let (Some(u), Some(v)) = (find_endpoint_index(&endpoints, item.seg.start_pt), find_endpoint_index(&endpoints, item.seg.end_pt))
            && u < v
        {
            if let Some(bucket) = starts.get_mut(u) {
                bucket.push(local_idx);
            }
            if let Some(bucket) = ends.get_mut(v) {
                bucket.push(local_idx);
            }
        }
    }

    let mut active: BTreeSet<(StrokePriority, usize, usize)> = BTreeSet::new();
    let mut run: Option<TableBorderSegment> = None;

    for (k, pair) in endpoints.windows(2).enumerate() {
        let Some(&e0) = pair.first() else { continue };
        let Some(&e1) = pair.get(1) else { continue };

        if let Some(ending) = ends.get(k) {
            for &local_idx in ending {
                if let Some(item) = group.get(local_idx) {
                    active.remove(&(item.seg.priority, item.orig_idx, local_idx));
                }
            }
        }
        if let Some(starting) = starts.get(k) {
            for &local_idx in starting {
                if let Some(item) = group.get(local_idx) {
                    active.insert((item.seg.priority, item.orig_idx, local_idx));
                }
            }
        }

        if (e1 - e0) <= BORDER_COORD_EPS_PT {
            continue;
        }

        let winner = active.iter().next_back().and_then(|&(_, _, local_idx)| group.get(local_idx));
        match winner {
            Some(w) => {
                if let Some(prev) = run.as_mut() {
                    if (e0 - prev.end_pt).abs() <= BORDER_COORD_EPS_PT && prev.priority == w.seg.priority && strokes_equal(prev.stroke, w.seg.stroke)
                    {
                        prev.end_pt = e1;
                    } else {
                        out.push(*prev);
                        *prev =
                            TableBorderSegment { orientation, fixed_pt, start_pt: e0, end_pt: e1, stroke: w.seg.stroke, priority: w.seg.priority };
                    }
                } else {
                    run =
                        Some(TableBorderSegment { orientation, fixed_pt, start_pt: e0, end_pt: e1, stroke: w.seg.stroke, priority: w.seg.priority });
                }
            }
            None => {
                if let Some(prev) = run.take() {
                    out.push(prev);
                }
            }
        }
    }

    if let Some(prev) = run {
        out.push(prev);
    }
}

/// Coalesce contiguous collinear border runs and resolve overlaps by [`StrokePriority`].
///
/// - Filters out non-finite, zero-length, zero-width, or fully transparent segments.
/// - Normalizes segment direction so `start_pt < end_pt`.
/// - Resolves collinear overlaps so higher-priority strokes (`ExplicitLine > CellStroke >
///   GridStroke`) override lower-priority strokes without double-stroking. Equal-priority
///   overlaps with differing strokes resolve in painter's order (later input wins).
/// - Merges contiguous runs with identical priority and stroke into single line segments.
/// - Returns segments in deterministic z-order: `GridStroke`, then `CellStroke`, then
///   `ExplicitLine` (tie-broken by orientation, fixed coordinate, start, and end).
#[must_use]
pub fn coalesce_table_borders(segments: &[TableBorderSegment]) -> Vec<TableBorderSegment> {
    let mut valid: Vec<IndexedSegment> = Vec::with_capacity(segments.len());
    for (orig_idx, &seg) in segments.iter().enumerate() {
        if !seg.fixed_pt.is_finite()
            || !seg.start_pt.is_finite()
            || !seg.end_pt.is_finite()
            || !seg.stroke.width_pt.is_finite()
            || seg.stroke.width_pt <= 0.0
            || seg.stroke.color.a == 0
        {
            continue;
        }
        let (start_pt, end_pt) = if seg.start_pt <= seg.end_pt { (seg.start_pt, seg.end_pt) } else { (seg.end_pt, seg.start_pt) };
        if (end_pt - start_pt) <= BORDER_COORD_EPS_PT {
            continue;
        }
        valid.push(IndexedSegment { seg: TableBorderSegment { start_pt, end_pt, ..seg }, orig_idx });
    }

    if valid.is_empty() {
        return Vec::new();
    }

    valid.sort_by(|a, b| {
        a.seg
            .orientation
            .cmp(&b.seg.orientation)
            .then_with(|| a.seg.fixed_pt.total_cmp(&b.seg.fixed_pt))
            .then_with(|| a.seg.start_pt.total_cmp(&b.seg.start_pt))
            .then_with(|| a.seg.end_pt.total_cmp(&b.seg.end_pt))
            .then_with(|| a.seg.priority.cmp(&b.seg.priority))
            .then_with(|| a.orig_idx.cmp(&b.orig_idx))
    });

    let mut coalesced: Vec<TableBorderSegment> = Vec::with_capacity(valid.len());
    let mut group_start = 0_usize;
    while group_start < valid.len() {
        let Some(anchor) = valid.get(group_start) else { break };
        let mut group_end = group_start + 1;
        while let Some(next) = valid.get(group_end) {
            if next.seg.orientation == anchor.seg.orientation && (next.seg.fixed_pt - anchor.seg.fixed_pt).abs() <= BORDER_COORD_EPS_PT {
                group_end += 1;
            } else {
                break;
            }
        }
        if let Some(group) = valid.get(group_start..group_end) {
            coalesce_collinear_group(group, &mut coalesced);
        }
        group_start = group_end;
    }

    coalesced.sort_by(|a, b| {
        a.priority
            .cmp(&b.priority)
            .then_with(|| a.orientation.cmp(&b.orientation))
            .then_with(|| a.fixed_pt.total_cmp(&b.fixed_pt))
            .then_with(|| a.start_pt.total_cmp(&b.start_pt))
            .then_with(|| a.end_pt.total_cmp(&b.end_pt))
    });

    coalesced
}

#[cfg(test)]
mod tests {
    use curvebook_palette::Rgba8;

    use super::{BorderOrientation, StrokePriority, TableBorderSegment, coalesce_table_borders, shrink_auto_columns};
    use crate::scene::StrokePaint;

    #[test]
    fn water_filling_preserves_narrow_numeric_columns_next_to_wide_text() {
        // Two narrow numeric columns (28 pt, 32 pt) + one wide text column (320 pt) into 180 pt.
        let desired = [28.0, 32.0, 320.0];
        let out = shrink_auto_columns(&desired, 180.0);
        assert_eq!(out.len(), 3);
        assert!((out.first().copied().unwrap_or(0.0) - 28.0).abs() < 1e-9, "narrow col 0 must be preserved: {out:?}");
        assert!((out.get(1).copied().unwrap_or(0.0) - 32.0).abs() < 1e-9, "narrow col 1 must be preserved: {out:?}");
        assert!((out.get(2).copied().unwrap_or(0.0) - 120.0).abs() < 1e-9, "wide col 2 absorbs shrink: {out:?}");
        let sum: f64 = out.iter().sum();
        assert!((sum - 180.0).abs() < 1e-9);
    }

    #[test]
    fn water_filling_iterative_lock_across_multiple_tiers() {
        // Fair share starts at 200/4 = 50 -> col 0 (20) locks -> remaining 180/3 = 60 -> col 1 (55) locks
        // -> remaining 125/2 = 62.5 -> cols 2 & 3 (100, 300) each receive 62.5.
        let out = shrink_auto_columns(&[20.0, 55.0, 100.0, 300.0], 200.0);
        assert_eq!(out.len(), 4);
        assert!((out.first().copied().unwrap_or(0.0) - 20.0).abs() < 1e-9);
        assert!((out.get(1).copied().unwrap_or(0.0) - 55.0).abs() < 1e-9);
        assert!((out.get(2).copied().unwrap_or(0.0) - 62.5).abs() < 1e-9);
        assert!((out.get(3).copied().unwrap_or(0.0) - 62.5).abs() < 1e-9);
    }

    #[test]
    fn water_filling_handles_degenerate_inputs_and_tight_budget() {
        assert!(shrink_auto_columns(&[], 100.0).is_empty());
        assert_eq!(shrink_auto_columns(&[30.0, 40.0], 0.0), vec![0.0, 0.0]);
        assert_eq!(shrink_auto_columns(&[30.0, 40.0], f64::NAN), vec![0.0, 0.0]);
        assert_eq!(shrink_auto_columns(&[30.0, 40.0], -50.0), vec![0.0, 0.0]);

        // Non-finite / negative desired widths sanitize to 0.0 without panicking.
        let san = shrink_auto_columns(&[f64::NAN, f64::INFINITY, -5.0, 80.0, 80.0], 100.0);
        assert_eq!(san.len(), 5);
        assert_eq!(san.first().copied(), Some(0.0));
        assert_eq!(san.get(1).copied(), Some(0.0));
        assert_eq!(san.get(2).copied(), Some(0.0));
        assert!((san.get(3).copied().unwrap_or(0.0) - 50.0).abs() < 1e-9);
        assert!((san.get(4).copied().unwrap_or(0.0) - 50.0).abs() < 1e-9);

        // Tight budget distributes fair shares evenly without exceeding `max_width`.
        let tight = shrink_auto_columns(&[30.0, 200.0, 150.0], 30.0);
        assert_eq!(tight.len(), 3);
        let sum: f64 = tight.iter().sum();
        assert!((sum - 30.0).abs() < 1e-9, "tight budget must sum to max_width: {tight:?}");
        assert!(tight.iter().all(|&w| (w - 10.0).abs() < 1e-9));

        // Already fits inside max_width -> unchanged.
        assert_eq!(shrink_auto_columns(&[20.0, 30.0], 100.0), vec![20.0, 30.0]);

        // Overflowing desired sum (`1e308 + 1e308 = inf`) still shrinks cleanly.
        let huge = shrink_auto_columns(&[1e308, 1e308], 100.0);
        assert_eq!(huge, vec![50.0, 50.0]);
    }

    #[test]
    fn coalesce_merges_contiguous_runs_and_preserves_gaps() {
        let grid = StrokePaint::solid(Rgba8::rgb(180, 180, 180), 0.5);
        let segments = vec![
            TableBorderSegment::horizontal(10.0, 0.0, 40.0, grid, StrokePriority::GridStroke),
            TableBorderSegment::horizontal(10.0, 40.0, 90.0, grid, StrokePriority::GridStroke),
            // Gap from 90..110
            TableBorderSegment::horizontal(10.0, 110.0, 150.0, grid, StrokePriority::GridStroke),
            // Reversed vertical contiguous segments
            TableBorderSegment::vertical(20.0, 50.0, 10.0, grid, StrokePriority::GridStroke),
            TableBorderSegment::vertical(20.0, 50.0, 80.0, grid, StrokePriority::GridStroke),
        ];

        let out = coalesce_table_borders(&segments);
        assert_eq!(out.len(), 3);
        assert_eq!(out.first().map(|s| (s.orientation, s.start_pt, s.end_pt)), Some((BorderOrientation::Horizontal, 0.0, 90.0)));
        assert_eq!(out.get(1).map(|s| (s.orientation, s.start_pt, s.end_pt)), Some((BorderOrientation::Horizontal, 110.0, 150.0)));
        assert_eq!(out.get(2).map(|s| (s.orientation, s.start_pt, s.end_pt)), Some((BorderOrientation::Vertical, 10.0, 80.0)));
    }

    #[test]
    fn coalesce_resolves_priority_override_without_double_stroke_and_emits_z_order() {
        let grid = StrokePaint::solid(Rgba8::rgb(200, 200, 200), 0.5);
        let cell = StrokePaint::solid(Rgba8::rgb(120, 120, 120), 0.75);
        let explicit = StrokePaint::solid(Rgba8::BLACK, 1.0);

        // Deliberately supply in reverse priority order to verify deterministic z-order output.
        let segments = vec![
            TableBorderSegment::horizontal(20.0, 40.0, 60.0, explicit, StrokePriority::ExplicitLine),
            TableBorderSegment::horizontal(20.0, 20.0, 80.0, cell, StrokePriority::CellStroke),
            TableBorderSegment::horizontal(20.0, 0.0, 100.0, grid, StrokePriority::GridStroke),
        ];

        let out = coalesce_table_borders(&segments);
        assert_eq!(out.len(), 5, "expected split into [0..20, 80..100] grid, [20..40, 60..80] cell, [40..60] explicit: {out:?}");

        // Z-order: GridStroke first, then CellStroke, then ExplicitLine.
        let summary: Vec<(StrokePriority, f64, f64)> = out.iter().map(|s| (s.priority, s.start_pt, s.end_pt)).collect();
        assert_eq!(
            summary,
            vec![
                (StrokePriority::GridStroke, 0.0, 20.0),
                (StrokePriority::GridStroke, 80.0, 100.0),
                (StrokePriority::CellStroke, 20.0, 40.0),
                (StrokePriority::CellStroke, 60.0, 80.0),
                (StrokePriority::ExplicitLine, 40.0, 60.0),
            ]
        );
    }

    #[test]
    fn coalesce_filters_invalid_and_transparent_segments() {
        let valid = StrokePaint::solid(Rgba8::BLACK, 1.0);
        let zero_w = StrokePaint::solid(Rgba8::BLACK, 0.0);
        let transparent = StrokePaint::solid(Rgba8::TRANSPARENT, 1.0);
        let segments = vec![
            TableBorderSegment::horizontal(f64::NAN, 0.0, 10.0, valid, StrokePriority::GridStroke),
            TableBorderSegment::horizontal(10.0, 5.0, 5.0, valid, StrokePriority::GridStroke),
            TableBorderSegment::horizontal(10.0, 0.0, 10.0, zero_w, StrokePriority::GridStroke),
            TableBorderSegment::horizontal(10.0, 0.0, 10.0, transparent, StrokePriority::GridStroke),
        ];
        assert!(coalesce_table_borders(&segments).is_empty());
    }

    #[test]
    fn coalesce_rect_frame_eliminates_coincident_gridlines_without_double_stroke() {
        use crate::scene::RectPt;

        let grid = StrokePaint::solid(Rgba8::rgb(180, 180, 180), 0.5);
        let outer = StrokePaint::solid(Rgba8::BLACK, 1.0);
        let bounds = RectPt::new(10.0, 20.0, 100.0, 60.0);

        let mut segments = vec![
            // Coincident with outer top and left edges -> must be completely overridden by ExplicitLine.
            TableBorderSegment::horizontal(bounds.y, bounds.x, bounds.right(), grid, StrokePriority::GridStroke),
            TableBorderSegment::vertical(bounds.x, bounds.y, bounds.bottom(), grid, StrokePriority::GridStroke),
            // Interior horizontal and vertical gridlines -> preserved.
            TableBorderSegment::horizontal(50.0, bounds.x, bounds.right(), grid, StrokePriority::GridStroke),
            TableBorderSegment::vertical(60.0, bounds.y, bounds.bottom(), grid, StrokePriority::GridStroke),
        ];
        segments.extend(TableBorderSegment::rect_frame(bounds, outer, StrokePriority::ExplicitLine));

        let out = coalesce_table_borders(&segments);
        // 2 interior gridlines + 4 outer frame segments = 6 total (zero duplicate edges).
        assert_eq!(out.len(), 6, "expected 2 interior + 4 outer segments, got {out:?}");
        let grid_count = out.iter().filter(|s| s.priority == StrokePriority::GridStroke).count();
        let explicit_count = out.iter().filter(|s| s.priority == StrokePriority::ExplicitLine).count();
        assert_eq!(grid_count, 2);
        assert_eq!(explicit_count, 4);
        // All GridStroke precede ExplicitLine in z-order.
        assert!(out.iter().take(2).all(|s| s.priority == StrokePriority::GridStroke));
        assert!(out.iter().skip(2).all(|s| s.priority == StrokePriority::ExplicitLine));
    }

    #[test]
    fn coalesce_same_priority_overlapping_merges_identical_and_resolves_differing_by_painters_order() {
        let thin = StrokePaint::solid(Rgba8::rgb(100, 100, 100), 0.5);
        let thick = StrokePaint::solid(Rgba8::rgb(40, 40, 40), 1.25);

        // Identical overlapping segments merge into one.
        let merged = coalesce_table_borders(&[
            TableBorderSegment::horizontal(10.0, 0.0, 60.0, thin, StrokePriority::CellStroke),
            TableBorderSegment::horizontal(10.0, 40.0, 100.0, thin, StrokePriority::CellStroke),
        ]);
        assert_eq!(merged.len(), 1);
        assert_eq!(merged.first().map(|s| (s.start_pt, s.end_pt)), Some((0.0, 100.0)));

        // Differing strokes at equal priority: later input wins on the overlap [40..60].
        let painters = coalesce_table_borders(&[
            TableBorderSegment::horizontal(10.0, 0.0, 60.0, thin, StrokePriority::CellStroke),
            TableBorderSegment::horizontal(10.0, 40.0, 100.0, thick, StrokePriority::CellStroke),
        ]);
        assert_eq!(painters.len(), 2);
        assert_eq!(painters.first().map(|s| (s.start_pt, s.end_pt, s.stroke.width_pt)), Some((0.0, 40.0, 0.5)));
        assert_eq!(painters.get(1).map(|s| (s.start_pt, s.end_pt, s.stroke.width_pt)), Some((40.0, 100.0, 1.25)));
    }
}
