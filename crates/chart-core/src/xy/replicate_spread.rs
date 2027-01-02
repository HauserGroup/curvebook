//! Deterministic horizontal replicate spreading (`F2.9`, `F4.2`) for XY scatter and bar overlays.
//!
//! Keeps response (*Y*) coordinates, connecting lines, fitted curves, error bars, and central
//! summary marks anchored at exact *X* while symmetrically spreading overlapping individual
//! replicate markers at shared *X* coordinates without bleeding into adjacent *X* groups.

use curvebook_doc::ReplicateOverlayStyle;
use curvebook_palette::{LineDashStyle, MarkerStyle};

use super::SegmentedAxis;
use crate::markers::{emit_marker, marker_outer_radius_pt};
use crate::scales::position::{deterministic_beeswarm_offsets, deterministic_jitter_offsets};
use crate::scene::{ChartScene, PathCmd, PointPt, RectPt, ScenePrimitive};

/// Maximum projected horizontal separation (in points) for two XY replicate markers to be treated
/// as sharing the same *X* group.
pub(super) const XY_X_CLUSTER_EPS_PT: f64 = 0.5;
/// Maximum horizontal spread half-width as a fraction of the nearest adjacent *X*-group spacing.
const XY_SPREAD_MAX_STEP_FRAC: f64 = 0.30;
/// Hard ceiling on XY replicate horizontal spread half-width in points.
const XY_SPREAD_HARD_CAP_PT: f64 = 12.0;

/// Derive a safe horizontal spread half-width (in points) from a set of projected *X* coordinates
/// so spread markers never bleed into neighboring *X* groups.
#[must_use]
pub(super) fn xy_spread_max_half_width(xs: &[f64], plot_width_pt: f64) -> f64 {
    let mut finite_xs: Vec<f64> = xs.iter().copied().filter(|x| x.is_finite()).collect();
    if finite_xs.is_empty() {
        return 0.0;
    }
    finite_xs.sort_by(f64::total_cmp);

    let mut group_centers: Vec<f64> = Vec::new();
    for x in finite_xs {
        match group_centers.last() {
            Some(&last) if (x - last).abs() <= XY_X_CLUSTER_EPS_PT => {}
            _ => group_centers.push(x),
        }
    }

    let min_x_step_pt = group_centers
        .windows(2)
        .filter_map(|w| match w {
            [a, b] => Some((b - a).abs()),
            _ => None,
        })
        .filter(|&d| d > XY_X_CLUSTER_EPS_PT)
        .fold(f64::INFINITY, f64::min);

    if min_x_step_pt.is_finite() {
        (min_x_step_pt * XY_SPREAD_MAX_STEP_FRAC).min(XY_SPREAD_HARD_CAP_PT)
    } else if plot_width_pt.is_finite() && plot_width_pt > 0.0 {
        (plot_width_pt * 0.15).min(XY_SPREAD_HARD_CAP_PT)
    } else {
        XY_SPREAD_HARD_CAP_PT
    }
}

/// Compute deterministic horizontal *X* offsets (in points) for a list of projected XY replicates
/// `(base_x_pt, exact_y_pt, outer_radius_pt)`, clustering replicates whose projected *X* lies
/// within [`XY_X_CLUSTER_EPS_PT`] and spreading each cluster symmetrically via
/// [`deterministic_beeswarm_offsets`] or [`deterministic_jitter_offsets`].
#[must_use]
pub(super) fn compute_xy_replicate_x_offsets(
    points: &[(f64, f64, f64)],
    reference_xs: &[f64],
    plot_width_pt: f64,
    spread: ReplicateOverlayStyle,
) -> Vec<f64> {
    if points.len() <= 1 || spread == ReplicateOverlayStyle::AlignedColumn {
        return vec![0.0; points.len()];
    }

    let mut all_xs: Vec<f64> = Vec::with_capacity(points.len() + reference_xs.len());
    all_xs.extend(points.iter().map(|&(x, _, _)| x));
    all_xs.extend_from_slice(reference_xs);
    let max_half_w = xy_spread_max_half_width(&all_xs, plot_width_pt);
    if !max_half_w.is_finite() || max_half_w <= 0.0 {
        return vec![0.0; points.len()];
    }

    let mut order: Vec<usize> = (0..points.len()).filter(|&i| points.get(i).is_some_and(|&(x, y, _)| x.is_finite() && y.is_finite())).collect();
    order.sort_by(|&a, &b| match (points.get(a), points.get(b)) {
        (Some(pa), Some(pb)) => pa.0.total_cmp(&pb.0).then_with(|| a.cmp(&b)),
        _ => a.cmp(&b),
    });

    let mut out = vec![0.0; points.len()];
    let mut start = 0_usize;
    while start < order.len() {
        let Some(&anchor_idx) = order.get(start) else { break };
        let Some(&(anchor_x, _, _)) = points.get(anchor_idx) else {
            start += 1;
            continue;
        };
        let mut end = start + 1;
        while let Some(&next_idx) = order.get(end) {
            let Some(&(next_x, _, _)) = points.get(next_idx) else { break };
            if (next_x - anchor_x).abs() <= XY_X_CLUSTER_EPS_PT {
                end += 1;
            } else {
                break;
            }
        }
        if end - start >= 2
            && let Some(cluster) = order.get(start..end)
        {
            let mut ys = Vec::with_capacity(cluster.len());
            let mut max_dot_r = 1.0_f64;
            for &idx in cluster {
                if let Some(&(_, y, r)) = points.get(idx) {
                    ys.push(y);
                    if r.is_finite() && r > max_dot_r {
                        max_dot_r = r;
                    }
                }
            }
            let offsets = compute_xy_row_replicate_offsets(&ys, max_half_w, max_dot_r, spread);
            for (&idx, dx) in cluster.iter().zip(offsets) {
                if let Some(slot) = out.get_mut(idx) {
                    *slot = dx;
                }
            }
        }
        start = end;
    }
    out
}

/// Compute deterministic horizontal *X* offsets (in points) for a single-row replicate cluster
/// sharing an *X* anchor (e.g. small-*n* XY rows or XY bar replicate overlays).
#[must_use]
pub(super) fn compute_xy_row_replicate_offsets(ys: &[f64], max_half_w: f64, max_dot_r: f64, spread: ReplicateOverlayStyle) -> Vec<f64> {
    if ys.len() <= 1 || !max_half_w.is_finite() || max_half_w <= 0.0 {
        return vec![0.0; ys.len()];
    }
    match spread {
        ReplicateOverlayStyle::DeterministicBeeswarm => deterministic_beeswarm_offsets(ys, max_half_w, max_dot_r),
        ReplicateOverlayStyle::DeterministicJitter => deterministic_jitter_offsets(ys, max_half_w),
        ReplicateOverlayStyle::AlignedColumn => vec![0.0; ys.len()],
    }
}

/// Mapped XY replicate ready for marker emission and plotted-point registration.
pub(super) struct MappedXyReplicate {
    pub(super) base_x: f64,
    pub(super) py: f64,
    pub(super) rx: f64,
    pub(super) ry: f64,
    pub(super) row: usize,
    pub(super) subcol: usize,
    pub(super) marker: MarkerStyle,
}

/// Configuration for emitting spread individual XY replicate markers.
pub(super) struct SpreadXyReplicatesCfg<'a> {
    pub(super) reference_xs: &'a [f64],
    pub(super) default_marker: &'a MarkerStyle,
    pub(super) clip: RectPt,
    pub(super) spread: ReplicateOverlayStyle,
    pub(super) dedup: bool,
}

/// Emit individual XY replicate markers for a series (`use_replicates == true`) with deterministic
/// horizontal spreading for replicates sharing a projected *X* coordinate.
pub(super) fn emit_spread_xy_replicates(
    scene: &mut ChartScene,
    mapped: &[MappedXyReplicate],
    cfg: &SpreadXyReplicatesCfg<'_>,
    mut push_meta: impl FnMut(&mut ChartScene, PointPt, f64, (usize, usize, f64, f64)),
) -> usize {
    let spread_inputs: Vec<(f64, f64, f64)> = mapped.iter().map(|m| (m.base_x, m.py, marker_outer_radius_pt(&m.marker))).collect();
    let x_offsets = compute_xy_replicate_x_offsets(&spread_inputs, cfg.reference_xs, cfg.clip.width, cfg.spread);
    let mut seen_q: std::collections::HashSet<(i64, i64)> =
        if cfg.dedup { std::collections::HashSet::with_capacity(mapped.len().min(65_536)) } else { std::collections::HashSet::new() };
    let mut emitted_count = 0_usize;
    for (item, dx) in mapped.iter().zip(x_offsets) {
        let pt = PointPt::new(item.base_x + dx, item.py);
        if cfg.dedup && item.marker == *cfg.default_marker && !seen_q.insert(((pt.x * 4.0).round() as i64, (pt.y * 4.0).round() as i64)) {
            continue;
        }
        emit_marker(&mut scene.primitives, pt, &item.marker, Some(cfg.clip));
        push_meta(scene, pt, item.marker.size_pt, (item.row, item.subcol, item.rx, item.ry));
        emitted_count += 1;
    }
    emitted_count
}

struct MappedSmallNReplicate {
    base_x: f64,
    py: f64,
    rx: f64,
    ry: f64,
    row: usize,
    subcol: usize,
    marker: MarkerStyle,
    is_default_base: bool,
}

/// Configuration for emitting spread small-*n* XY replicate markers plus central mean crossbar.
pub(super) struct SmallNRowReplicatesCfg<'a> {
    pub(super) override_idx: &'a crate::PointOverrideIndex<'a>,
    pub(super) series_index: usize,
    pub(super) base_marker: MarkerStyle,
    pub(super) axes: (&'a SegmentedAxis, &'a SegmentedAxis),
    pub(super) offsets: (f64, f64, f64),
    pub(super) summary_pt: PointPt,
    pub(super) max_half_w: f64,
    pub(super) clip: RectPt,
    pub(super) spread: ReplicateOverlayStyle,
    pub(super) dedup: bool,
}

/// Emit individual replicate markers plus the centered horizontal mean crossbar for a small-*n* XY
/// row whose default 95% CI error bar was omitted (`F4.1`), spreading replicates horizontally
/// around exact *X* while keeping *Y* and the mean crossbar exact.
pub(super) fn emit_small_n_row_replicates(
    scene: &mut ChartScene,
    row_reps: &[(f64, f64, usize, usize)],
    cfg: &SmallNRowReplicatesCfg<'_>,
    seen_q: &mut std::collections::HashSet<(i64, i64)>,
    mut push_meta: impl FnMut(&mut ChartScene, PointPt, f64, (usize, usize, f64, f64)),
) -> usize {
    let (x_axis, y_axis) = cfg.axes;
    let (dx_data, dx_pt, dy_pt) = cfg.offsets;
    let rep_size = (cfg.base_marker.size_pt * 0.75).max(2.5);
    let mut mapped: Vec<MappedSmallNReplicate> = Vec::with_capacity(row_reps.len());
    let mut max_dot_r = 1.0_f64;

    for &(rx, ry, rrow, subcol) in row_reps {
        let Some(rep_base) = cfg.override_idx.resolve_marker_for_cell(cfg.series_index, rrow, Some(subcol), cfg.base_marker) else {
            continue;
        };
        let Some((_, px)) = x_axis.map_value(rx + dx_data) else {
            continue;
        };
        let Some((_, py)) = y_axis.map_value(ry) else {
            continue;
        };
        let rep_fill = rep_base.fill_color.with_alpha(rep_base.fill_color.a.min(150));
        let rep_stroke = if rep_base.stroke_width_pt > 0.0 { rep_base.stroke_color } else { rep_base.fill_color };
        let rep_marker = MarkerStyle {
            size_pt: rep_size,
            fill_color: rep_fill,
            stroke_color: rep_stroke,
            stroke_width_pt: rep_base.stroke_width_pt.max(0.75),
            ..rep_base
        };
        let outer_r = marker_outer_radius_pt(&rep_marker);
        if outer_r.is_finite() && outer_r > max_dot_r {
            max_dot_r = outer_r;
        }
        mapped.push(MappedSmallNReplicate {
            base_x: px + dx_pt,
            py: py + dy_pt,
            rx,
            ry,
            row: rrow,
            subcol,
            marker: rep_marker,
            is_default_base: rep_base == cfg.base_marker,
        });
    }

    let ys: Vec<f64> = mapped.iter().map(|m| m.py).collect();
    let x_offsets = compute_xy_row_replicate_offsets(&ys, cfg.max_half_w, max_dot_r, cfg.spread);
    let mut emitted_count = 0_usize;

    for (item, dx) in mapped.into_iter().zip(x_offsets) {
        let rpt = PointPt::new(item.base_x + dx, item.py);
        if cfg.dedup && item.is_default_base && !seen_q.insert(((rpt.x * 4.0).round() as i64, (rpt.y * 4.0).round() as i64)) {
            continue;
        }
        emit_marker(&mut scene.primitives, rpt, &item.marker, Some(cfg.clip));
        let pt_idx = scene.plotted_points.len();
        push_meta(scene, rpt, item.marker.size_pt, (item.row, item.subcol, item.rx, item.ry));
        scene.overplotting_mitigated_points.insert(pt_idx);
        emitted_count += 1;
    }

    let half_bar = cfg.base_marker.size_pt * 0.7;
    let path = vec![
        PathCmd::MoveTo(PointPt::new(cfg.summary_pt.x - half_bar, cfg.summary_pt.y)),
        PathCmd::LineTo(PointPt::new(cfg.summary_pt.x + half_bar, cfg.summary_pt.y)),
    ];
    let stroke = super::stroke_with_dash(cfg.base_marker.stroke_color, 1.5, LineDashStyle::Solid);
    scene.primitives.push(ScenePrimitive::Path {
        path: crate::scene::Path2D { commands: path },
        fill: None,
        stroke: Some(stroke),
        clip: Some(cfg.clip),
    });
    emitted_count
}
