//! Lazy 2D uniform-grid spatial index for [`super::ChartScene::hit_test_point`] (`R42.2`).
//!
//! Uses flat compressed-sparse-row (CSR) storage (`cell_offsets` + `point_indices`) inside a
//! [`std::sync::OnceLock`] so repeated hover queries over dense scatter plots (`>= 256` points)
//! execute in O(1) expected time with bit-exact parity against brute-force linear scanning.

use std::fmt;
use std::sync::OnceLock;

use curvebook_math::SafeClamp;

use super::{PlottedPointMeta, PointPt};

/// Minimum number of plotted points required before building the 2D uniform grid.
///
/// Below this threshold (and when `HoverMetaMode::Disabled` leaves `plotted_points` empty),
/// queries run the linear scan directly with zero allocation and zero index build overhead.
pub(crate) const SPATIAL_INDEX_MIN_POINTS: usize = 256;

const MAX_GRID_DIM: usize = 256;
const MAX_QUERY_CELLS: usize = 1024;
const TARGET_POINTS_PER_CELL: f64 = 8.0;

/// Lazy thread-safe spatial index cell stored on [`super::ChartScene`], transparent to
/// equality, serialization, and cloning.
#[derive(Default)]
pub(crate) struct PointHitIndexCell(OnceLock<PointHitIndex>);

impl PointHitIndexCell {
    #[must_use]
    pub(crate) const fn new() -> Self {
        Self(OnceLock::new())
    }

    pub(crate) fn clear(&mut self) {
        let _ = self.0.take();
    }

    pub(crate) fn get_or_init(&self, build: impl FnOnce() -> PointHitIndex) -> &PointHitIndex {
        self.0.get_or_init(build)
    }

    #[cfg(test)]
    #[must_use]
    pub(crate) fn is_initialized(&self) -> bool {
        self.0.get().is_some()
    }
}

impl fmt::Debug for PointHitIndexCell {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("..")
    }
}

impl Clone for PointHitIndexCell {
    fn clone(&self) -> Self {
        Self::new()
    }
}

impl PartialEq for PointHitIndexCell {
    fn eq(&self, _other: &Self) -> bool {
        true
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct PointsFingerprint {
    len: usize,
    first: (u64, u64, u64),
    mid: (u64, u64, u64),
    last: (u64, u64, u64),
}

#[inline]
fn point_bits(meta: &PlottedPointMeta) -> (u64, u64, u64) {
    (meta.center_pt.x.to_bits(), meta.center_pt.y.to_bits(), meta.radius_pt.to_bits())
}

fn compute_fingerprint(points: &[PlottedPointMeta]) -> Option<PointsFingerprint> {
    let first = points.first()?;
    let mid = points.get(points.len() / 2)?;
    let last = points.last()?;
    Some(PointsFingerprint { len: points.len(), first: point_bits(first), mid: point_bits(mid), last: point_bits(last) })
}

pub(crate) struct PointHitIndex {
    fingerprint: Option<PointsFingerprint>,
    fallback_linear: bool,
    min_x: f64,
    max_x: f64,
    min_y: f64,
    max_y: f64,
    max_radius_pt: f64,
    cell_w: f64,
    cell_h: f64,
    nx: usize,
    ny: usize,
    cell_offsets: Vec<u32>,
    point_indices: Vec<u32>,
}

impl PointHitIndex {
    fn fallback(fingerprint: Option<PointsFingerprint>) -> Self {
        Self {
            fingerprint,
            fallback_linear: true,
            min_x: 0.0,
            max_x: 0.0,
            min_y: 0.0,
            max_y: 0.0,
            max_radius_pt: 0.0,
            cell_w: 1.0,
            cell_h: 1.0,
            nx: 0,
            ny: 0,
            cell_offsets: Vec::new(),
            point_indices: Vec::new(),
        }
    }

    fn empty_finite(fingerprint: Option<PointsFingerprint>) -> Self {
        Self {
            fingerprint,
            fallback_linear: false,
            min_x: 0.0,
            max_x: 0.0,
            min_y: 0.0,
            max_y: 0.0,
            max_radius_pt: 0.0,
            cell_w: 1.0,
            cell_h: 1.0,
            nx: 0,
            ny: 0,
            cell_offsets: Vec::new(),
            point_indices: Vec::new(),
        }
    }

    fn build(points: &[PlottedPointMeta]) -> Self {
        let fingerprint = compute_fingerprint(points);
        if points.len() > u32::MAX as usize {
            return Self::fallback(fingerprint);
        }

        let mut min_x = f64::INFINITY;
        let mut max_x = f64::NEG_INFINITY;
        let mut min_y = f64::INFINITY;
        let mut max_y = f64::NEG_INFINITY;
        let mut max_radius_pt = 0.0_f64;
        let mut finite_count = 0_usize;

        for meta in points {
            if meta.radius_pt.is_infinite() && meta.radius_pt.is_sign_positive() {
                return Self::fallback(fingerprint);
            }
            if meta.radius_pt.is_finite() && meta.radius_pt > max_radius_pt {
                max_radius_pt = meta.radius_pt;
            }
            if meta.center_pt.x.is_finite() && meta.center_pt.y.is_finite() {
                min_x = min_x.min(meta.center_pt.x);
                max_x = max_x.max(meta.center_pt.x);
                min_y = min_y.min(meta.center_pt.y);
                max_y = max_y.max(meta.center_pt.y);
                finite_count = finite_count.saturating_add(1);
            }
        }

        if finite_count == 0 {
            return Self::empty_finite(fingerprint);
        }

        let span_x = max_x - min_x;
        let span_y = max_y - min_y;
        if !span_x.is_finite() || !span_y.is_finite() {
            return Self::fallback(fingerprint);
        }

        let (mut nx, mut ny) = choose_grid_dims(finite_count, span_x, span_y);
        let mut cell_w = if nx > 1 { span_x / (nx as f64) } else { 1.0 };
        let mut cell_h = if ny > 1 { span_y / (ny as f64) } else { 1.0 };
        if !cell_w.is_normal() || cell_w <= 0.0 {
            nx = 1;
            cell_w = 1.0;
        }
        if !cell_h.is_normal() || cell_h <= 0.0 {
            ny = 1;
            cell_h = 1.0;
        }

        let total_cells = nx.saturating_mul(ny);
        let mut cell_offsets = vec![0_u32; total_cells.saturating_add(1)];

        for meta in points {
            if !meta.center_pt.x.is_finite() || !meta.center_pt.y.is_finite() {
                continue;
            }
            let cx = cell_coord(meta.center_pt.x, min_x, cell_w, nx);
            let cy = cell_coord(meta.center_pt.y, min_y, cell_h, ny);
            let cell_idx = cy.saturating_mul(nx).saturating_add(cx);
            if let Some(slot) = cell_offsets.get_mut(cell_idx.saturating_add(1)) {
                *slot = slot.saturating_add(1);
            }
        }

        let mut running = 0_u32;
        for off in &mut cell_offsets {
            running = running.saturating_add(*off);
            *off = running;
        }

        let mut write_cursor = cell_offsets.get(..total_cells).map_or_else(Vec::new, |s| s.to_vec());
        let mut point_indices = vec![0_u32; finite_count];

        for (idx, meta) in points.iter().enumerate() {
            if !meta.center_pt.x.is_finite() || !meta.center_pt.y.is_finite() {
                continue;
            }
            let cx = cell_coord(meta.center_pt.x, min_x, cell_w, nx);
            let cy = cell_coord(meta.center_pt.y, min_y, cell_h, ny);
            let cell_idx = cy.saturating_mul(nx).saturating_add(cx);
            if let Some(cursor) = write_cursor.get_mut(cell_idx) {
                let pos = *cursor as usize;
                if let Some(dst) = point_indices.get_mut(pos)
                    && let Ok(idx_u32) = u32::try_from(idx)
                {
                    *dst = idx_u32;
                }
                *cursor = cursor.saturating_add(1);
            }
        }

        Self { fingerprint, fallback_linear: false, min_x, max_x, min_y, max_y, max_radius_pt, cell_w, cell_h, nx, ny, cell_offsets, point_indices }
    }
}

fn choose_grid_dims(finite_count: usize, span_x: f64, span_y: f64) -> (usize, usize) {
    let x_normal = span_x > 0.0 && span_x.is_normal();
    let y_normal = span_y > 0.0 && span_y.is_normal();
    let max_dim_f = MAX_GRID_DIM as f64;
    let target_cells = (finite_count as f64 / TARGET_POINTS_PER_CELL).clamp_or_lo(1.0, max_dim_f * max_dim_f);

    match (x_normal, y_normal) {
        (false, false) => (1, 1),
        (false, true) => (1, (target_cells.round().clamp_or_lo(1.0, max_dim_f) as usize).clamp_or_lo(1, MAX_GRID_DIM)),
        (true, false) => ((target_cells.round().clamp_or_lo(1.0, max_dim_f) as usize).clamp_or_lo(1, MAX_GRID_DIM), 1),
        (true, true) => {
            let raw_aspect = span_x / span_y;
            let aspect = if raw_aspect.is_finite() && raw_aspect > 0.0 { raw_aspect.clamp_or_lo(1.0 / max_dim_f, max_dim_f) } else { 1.0 };
            if aspect >= 1.0 {
                let nx = ((target_cells * aspect).sqrt().round().clamp_or_lo(1.0, max_dim_f) as usize).clamp_or_lo(1, MAX_GRID_DIM);
                let ny = ((target_cells / (nx as f64)).round().clamp_or_lo(1.0, max_dim_f) as usize).clamp_or_lo(1, MAX_GRID_DIM);
                (nx, ny)
            } else {
                let ny = ((target_cells / aspect).sqrt().round().clamp_or_lo(1.0, max_dim_f) as usize).clamp_or_lo(1, MAX_GRID_DIM);
                let nx = ((target_cells / (ny as f64)).round().clamp_or_lo(1.0, max_dim_f) as usize).clamp_or_lo(1, MAX_GRID_DIM);
                (nx, ny)
            }
        }
    }
}

#[inline]
fn cell_coord(val: f64, min_v: f64, cell_size: f64, dim: usize) -> usize {
    if dim <= 1 || val <= min_v {
        return 0;
    }
    let t = (val - min_v) / cell_size;
    if !t.is_finite() {
        return if t.is_sign_positive() { dim.saturating_sub(1) } else { 0 };
    }
    let max_idx = dim.saturating_sub(1);
    (t.floor().clamp_or_lo(0.0, max_idx as f64) as usize).min(max_idx)
}

#[inline]
pub(crate) fn hit_test_point_linear(points: &[PlottedPointMeta], pt: PointPt, tol: f64) -> Option<(usize, &PlottedPointMeta)> {
    let mut best: Option<(f64, usize, &PlottedPointMeta)> = None;
    for (idx, meta) in points.iter().enumerate() {
        let dist = (meta.center_pt.x - pt.x).hypot(meta.center_pt.y - pt.y);
        let max_r = meta.radius_pt.max(tol);
        if dist <= max_r && best.is_none_or(|(best_d, _, _)| dist < best_d) {
            best = Some((dist, idx, meta));
        }
    }
    best.map(|(_, idx, meta)| (idx, meta))
}

/// Hit-test `points` at `pt` with radius tolerance `tolerance_pt`, lazily indexing via `cell`
/// when `points.len() >= SPATIAL_INDEX_MIN_POINTS`.
#[must_use]
pub(crate) fn hit_test_point_indexed<'a>(
    points: &'a [PlottedPointMeta],
    cell: &PointHitIndexCell,
    pt: PointPt,
    tolerance_pt: f64,
) -> Option<(usize, &'a PlottedPointMeta)> {
    if !pt.x.is_finite() || !pt.y.is_finite() {
        return None;
    }
    let tol = if tolerance_pt.is_finite() { tolerance_pt.max(0.0) } else { 0.0 };
    if points.len() < SPATIAL_INDEX_MIN_POINTS {
        return hit_test_point_linear(points, pt, tol);
    }

    let index = cell.get_or_init(|| PointHitIndex::build(points));
    if index.fallback_linear || compute_fingerprint(points) != index.fingerprint {
        return hit_test_point_linear(points, pt, tol);
    }
    if index.point_indices.is_empty() {
        return None;
    }

    let search_r = tol.max(index.max_radius_pt);
    let x_lo = (pt.x - search_r).next_down().next_down();
    let x_hi = (pt.x + search_r).next_up().next_up();
    let y_lo = (pt.y - search_r).next_down().next_down();
    let y_hi = (pt.y + search_r).next_up().next_up();
    if x_hi < index.min_x || x_lo > index.max_x || y_hi < index.min_y || y_lo > index.max_y {
        return None;
    }

    let cx0 = cell_coord(x_lo, index.min_x, index.cell_w, index.nx);
    let cx1 = cell_coord(x_hi, index.min_x, index.cell_w, index.nx);
    let cy0 = cell_coord(y_lo, index.min_y, index.cell_h, index.ny);
    let cy1 = cell_coord(y_hi, index.min_y, index.cell_h, index.ny);
    let covered_cells = cx1.saturating_sub(cx0).saturating_add(1).saturating_mul(cy1.saturating_sub(cy0).saturating_add(1));
    if covered_cells > MAX_QUERY_CELLS {
        return hit_test_point_linear(points, pt, tol);
    }

    let mut best: Option<(f64, usize, &'a PlottedPointMeta)> = None;
    for cy in cy0..=cy1 {
        let row_base = cy.saturating_mul(index.nx);
        let start = index.cell_offsets.get(row_base.saturating_add(cx0)).copied().unwrap_or(0) as usize;
        let end = index.cell_offsets.get(row_base.saturating_add(cx1).saturating_add(1)).copied().unwrap_or(0) as usize;
        let Some(candidates) = index.point_indices.get(start..end) else {
            continue;
        };
        for &raw_idx in candidates {
            let idx = raw_idx as usize;
            let Some(meta) = points.get(idx) else {
                continue;
            };
            let dist = (meta.center_pt.x - pt.x).hypot(meta.center_pt.y - pt.y);
            let max_r = meta.radius_pt.max(tol);
            if dist <= max_r && best.is_none_or(|(best_d, best_idx, _)| dist < best_d || (dist == best_d && idx < best_idx)) {
                best = Some((dist, idx, meta));
            }
        }
    }
    best.map(|(_, idx, meta)| (idx, meta))
}
