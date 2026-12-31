//! Kaplan-Meier confidence-interval ribbon and dashed-band rendering across segmented axes.

use curvebook_palette::LineDashStyle;

use super::super::shared::{alpha_fill, path_line, path_move, polygon_path, solid_stroke};
use super::{KmCurveData, transform_km_ci};
use crate::scene::{ChartScene, Path2D, PointPt, RectPt, ScenePrimitive};
use crate::xy::SegmentedAxis;

/// One contiguous `(upper, lower)` CI polyline pair lying inside a single pair of Y-axis segments.
type CiRun = (Vec<(f64, f64)>, Vec<(f64, f64)>);

/// Mapped CI band edge: `(upper_segment, y_upper, lower_segment, y_lower)`.
type CiYs = (usize, f64, usize, f64);

/// Appends `xs` at the mapped CI heights to the current run, starting a new run whenever the
/// band crosses into a different pair of Y-axis segments (a band never spans a broken-axis gap).
fn push_ci_run(runs: &mut Vec<CiRun>, cur_key: &mut Option<(usize, usize)>, xs: &[f64], ys: Option<CiYs>) {
    let Some((hi_seg, y_hi, lo_seg, y_lo)) = ys else {
        *cur_key = None;
        return;
    };
    if *cur_key != Some((hi_seg, lo_seg)) || runs.is_empty() {
        runs.push((Vec::new(), Vec::new()));
        *cur_key = Some((hi_seg, lo_seg));
    }
    if let Some((up, lo)) = runs.last_mut() {
        for &x in xs {
            up.push((x, y_hi));
            lo.push((x, y_lo));
        }
    }
}

fn collect_km_ci_runs(
    cohort: &KmCurveData,
    seg_x: &crate::scales::ResolvedSegment,
    max_cens: Option<f64>,
    map_y: impl Fn(f64, f64) -> Option<CiYs>,
) -> Vec<CiRun> {
    let seg_lo = seg_x.domain_min.min(seg_x.domain_max);
    let seg_hi = seg_x.domain_min.max(seg_x.domain_max);
    let mut runs: Vec<CiRun> = Vec::new();
    let mut cur_key: Option<(usize, usize)> = None;
    if cohort.staircase {
        for win in cohort.steps.windows(2) {
            let (Some(a), Some(b)) = (win.first(), win.get(1)) else { continue };
            if b.time < seg_lo - 1e-12 || a.time > seg_hi + 1e-12 {
                continue;
            }
            let (Some(xa), Some(xb)) = (seg_x.map_strict(a.time.max(seg_lo)), seg_x.map_strict(b.time.min(seg_hi))) else {
                continue;
            };
            push_ci_run(&mut runs, &mut cur_key, &[xa, xb], a.ci_lower.zip(a.ci_upper).and_then(|(lo, hi)| map_y(lo, hi)));
        }
    } else {
        for st in &cohort.steps {
            if st.time < seg_lo - 1e-12 || st.time > seg_hi + 1e-12 {
                continue;
            }
            let Some(xs) = seg_x.map_strict(st.time) else { continue };
            push_ci_run(&mut runs, &mut cur_key, &[xs], st.ci_lower.zip(st.ci_upper).and_then(|(lo, hi)| map_y(lo, hi)));
        }
    }
    if let Some(last_all) = cohort.steps.last() {
        let tail_hi = max_cens.map_or(last_all.time, |mc| mc.max(last_all.time));
        if tail_hi > last_all.time && tail_hi >= seg_lo - 1e-12 && last_all.time <= seg_hi + 1e-12 {
            let (t0, t1) = (last_all.time.max(seg_lo), tail_hi.min(seg_hi));
            if t1 > t0
                && let (Some(xa), Some(xb)) = (seg_x.map_strict(t0), seg_x.map_strict(t1))
                && let Some(ys) = last_all.ci_lower.zip(last_all.ci_upper).and_then(|(lo, hi)| map_y(lo, hi))
            {
                let continues_run = cur_key == Some((ys.0, ys.2)) && !runs.is_empty();
                let xs: &[f64] = if cohort.staircase || !continues_run { &[xa, xb] } else { &[xb] };
                push_ci_run(&mut runs, &mut cur_key, xs, Some(ys));
            }
        }
    }
    runs
}

pub(super) fn draw_km_ci_band(
    scene: &mut ChartScene,
    r: RectPt,
    stroke_clip: RectPt,
    cohort: &KmCurveData,
    x_axis: &SegmentedAxis,
    y_axis: &SegmentedAxis,
    scale_pct: f64,
) {
    let max_cens = cohort.censored_times.iter().map(|&(t, _, _)| t).filter(|t| t.is_finite()).max_by(f64::total_cmp);
    if !cohort.ci_dashed {
        for seg_x in &x_axis.segments {
            let x_clip_lo = seg_x.span_start_pt.min(seg_x.span_end_pt).max(r.x);
            let x_clip_hi = seg_x.span_start_pt.max(seg_x.span_end_pt).min(r.right());
            if x_clip_hi <= x_clip_lo {
                continue;
            }
            for seg_y in &y_axis.segments {
                let sy_lo = seg_y.domain_min.min(seg_y.domain_max);
                let sy_hi = seg_y.domain_min.max(seg_y.domain_max);
                let y_clip_lo = seg_y.span_start_pt.min(seg_y.span_end_pt).max(r.y);
                let y_clip_hi = seg_y.span_start_pt.max(seg_y.span_end_pt).min(r.bottom());
                if y_clip_hi <= y_clip_lo {
                    continue;
                }
                let seg_clip = RectPt::new(x_clip_lo, y_clip_lo, x_clip_hi - x_clip_lo, y_clip_hi - y_clip_lo);
                let runs = collect_km_ci_runs(cohort, seg_x, max_cens, |ci_lo, ci_hi| {
                    let (lo_v, hi_v) = transform_km_ci(ci_lo, ci_hi, cohort.display_metric, scale_pct);
                    let (lo_b, hi_b) = (lo_v.min(hi_v), lo_v.max(hi_v));
                    if !lo_b.is_finite() || !hi_b.is_finite() || hi_b <= sy_lo || lo_b >= sy_hi {
                        return None;
                    }
                    Some((seg_y.segment_index, seg_y.map_clamped(hi_b).0, seg_y.segment_index, seg_y.map_clamped(lo_b).0))
                });
                for (upper_pts, lower_pts) in runs {
                    if upper_pts.is_empty() || lower_pts.is_empty() {
                        continue;
                    }
                    let mut poly = Vec::with_capacity(upper_pts.len() + lower_pts.len());
                    poly.extend(upper_pts);
                    poly.extend(lower_pts.into_iter().rev());
                    scene.primitives.push(ScenePrimitive::Path {
                        path: polygon_path(&poly),
                        fill: Some(alpha_fill(cohort.color, 46)),
                        stroke: None,
                        clip: Some(seg_clip),
                    });
                }
            }
        }
        return;
    }

    let y_dom_lo = y_axis.segments.iter().map(|s| s.domain_min.min(s.domain_max)).fold(f64::INFINITY, f64::min);
    let y_dom_hi = y_axis.segments.iter().map(|s| s.domain_min.max(s.domain_max)).fold(f64::NEG_INFINITY, f64::max);
    let dash_stroke = solid_stroke(cohort.color, 1.0, LineDashStyle::Dashed);
    for seg_x in &x_axis.segments {
        let runs = collect_km_ci_runs(cohort, seg_x, max_cens, |ci_lo, ci_hi| {
            let (lo_v, hi_v) = transform_km_ci(ci_lo, ci_hi, cohort.display_metric, scale_pct);
            let (lo_b, hi_b) = (lo_v.min(hi_v), lo_v.max(hi_v));
            if !lo_b.is_finite() || !hi_b.is_finite() || hi_b < y_dom_lo - 1e-12 || lo_b > y_dom_hi + 1e-12 {
                return None;
            }
            let (hi_seg, y_hi, _) = y_axis.map_clamped_to_nearest(hi_b);
            let (lo_seg, y_lo, _) = y_axis.map_clamped_to_nearest(lo_b);
            Some((hi_seg, y_hi, lo_seg, y_lo))
        });
        for (upper_pts, lower_pts) in runs {
            for pts in [upper_pts, lower_pts] {
                if let Some(&(x0, y0)) = pts.first() {
                    let mut path = Path2D::new();
                    path_move(&mut path, PointPt::new(x0, y0));
                    for &(x, y) in pts.iter().skip(1) {
                        path_line(&mut path, PointPt::new(x, y));
                    }
                    scene.primitives.push(ScenePrimitive::Path { path, fill: None, stroke: Some(dash_stroke), clip: Some(stroke_clip) });
                }
            }
        }
    }
}
