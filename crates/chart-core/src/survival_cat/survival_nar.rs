//! Kaplan-Meier number-at-risk table rendering beneath the plot frame.

use curvebook_doc::{
    AnalysisKind, ResultCell, ResultSheet, ResultTab, SurvivalAnalysisSpec, SurvivalObservation, SurvivalOtherValuePolicy, SurvivalStatus,
    SurvivalTable,
};
use curvebook_math::SafeClamp;
use curvebook_palette::{LineDashStyle, Rgba8};
use curvebook_text::{RichText, measure_text_pt_with_typography, parse_markup};

use super::super::shared::{alpha_fill, path_line, path_move, polygon_path, solid_stroke};
use super::{KmCurveData, result_curve_label, transform_km_ci};
use crate::scales::{compute_segment_tick_values, truncate_plain_to_width_pt};
use crate::scene::{ChartScene, Path2D, PointPt, PositionedText, RectPt, ScenePrimitive, TextAnchor};
use crate::xy::{SegmentedAxis, format_point_value};

pub(super) fn draw_number_at_risk_table(
    scene: &mut ChartScene,
    r: RectPt,
    cohorts: &[KmCurveData],
    x_axis: &SegmentedAxis,
    style: &crate::ResolvedFigureStyle,
    typography: &curvebook_text::ExportTypography,
) {
    let legacy_v1 = matches!(style.profile, curvebook_doc::FigureStyleProfile::LegacyV1);
    let label_right_x = if legacy_v1 { r.x - 6.0 } else { r.x - 12.0 };
    let n_rows = cohorts.len();
    let avail_h = (scene.height_pt - 2.0 - r.bottom()).max(14.0);
    let default_rows_h = if n_rows > 0 { 13.0 + ((n_rows - 1) as f64) * 12.5 } else { 0.0 };
    let default_total = 40.0 + default_rows_h + (style.survival_nar_pt * 0.28).max(2.0);
    let (top_y, first_gap, row_step, font_pt) = if default_total <= avail_h {
        (r.bottom() + 40.0, 13.0, 12.5, style.survival_nar_pt)
    } else {
        let top_y = r.bottom() + 40.0_f64.min((avail_h - (n_rows as f64 + 1.0) * 6.5).max(16.0)).min((avail_h - 6.0).max(6.0));
        let rem_h = (scene.height_pt - 2.0 - top_y).max(4.0);
        let scale = (rem_h / (default_rows_h + (style.survival_nar_pt * 0.28).max(2.0)).max(1.0)).clamp_or_lo(0.35, 1.0);
        let font_pt = (style.survival_nar_pt * scale).clamp_or_lo(4.5, style.survival_nar_pt);
        let usable = (rem_h - (font_pt * 0.28).max(1.5)).max(1.0);
        let row_step = (12.5 * scale).min(usable / if n_rows > 0 { 1.04 + ((n_rows - 1) as f64) } else { 1.0 });
        (top_y, (13.0 * scale).min(row_step * 1.04), row_step, font_pt)
    };
    let max_label_w = (label_right_x - 2.0).max(8.0);
    let mut heading_rich = parse_markup("<b>Number at risk</b>");
    let mut heading_font = font_pt;
    if !legacy_v1 {
        let hw = measure_text_pt_with_typography(&heading_rich, font_pt, typography, None).width_pt;
        if hw > max_label_w && hw > 0.0 {
            heading_font = (font_pt * (max_label_w / hw)).clamp_or_lo(4.5, font_pt);
        }
        if measure_text_pt_with_typography(&heading_rich, heading_font, typography, None).width_pt > max_label_w {
            heading_rich = RichText::plain(truncate_plain_to_width_pt("Number at risk", max_label_w, heading_font, typography));
        }
    }
    scene.primitives.push(ScenePrimitive::Text(PositionedText {
        rich: heading_rich,
        anchor_pt: PointPt::new(label_right_x, top_y),
        anchor: TextAnchor::End,
        font_size_pt: heading_font,
        rotation_deg: 0.0,
        color: Rgba8::BLACK,
    }));
    let (mut dummy_warnings, mut tick_points) = (Vec::new(), Vec::new());
    for seg in &x_axis.segments {
        let (majors, _) = compute_segment_tick_values(seg, None, false, &mut dummy_warnings);
        for t_val in majors {
            if let Some(x_pt) = seg.map_strict(t_val)
                && x_pt >= r.x - 2.0
                && x_pt <= r.right() + 2.0
            {
                tick_points.push((t_val, x_pt));
            }
        }
    }
    if !legacy_v1 {
        for &(t_val, x_pt) in &tick_points {
            scene.primitives.push(ScenePrimitive::Text(PositionedText {
                rich: RichText::plain(format_point_value(t_val)),
                anchor_pt: PointPt::new(x_pt, top_y),
                anchor: TextAnchor::Middle,
                font_size_pt: font_pt,
                rotation_deg: 0.0,
                color: Rgba8::rgb(70, 76, 84),
            }));
        }
    }
    for (idx, cohort) in cohorts.iter().enumerate() {
        let row_y = top_y + first_gap + (idx as f64) * row_step;
        let fitted = truncate_plain_to_width_pt(&cohort.label, max_label_w, font_pt, typography);
        scene.primitives.push(ScenePrimitive::Text(PositionedText {
            rich: RichText::plain(fitted),
            anchor_pt: PointPt::new(label_right_x, row_y),
            anchor: TextAnchor::End,
            font_size_pt: font_pt,
            rotation_deg: 0.0,
            color: cohort.color,
        }));
        for &(t_val, x_pt) in &tick_points {
            let n_risk = if !cohort.observations.is_empty() {
                cohort.observations.iter().filter(|o| o.time >= t_val - 1e-9).count()
            } else if t_val <= 1e-9 {
                cohort.n_total
            } else {
                cohort.steps.iter().find(|s| s.time >= t_val - 1e-9).map_or(0, |s| s.n_at_risk_before)
            };
            scene.primitives.push(ScenePrimitive::Text(PositionedText {
                rich: RichText::plain(format!("{n_risk}")),
                anchor_pt: PointPt::new(x_pt, row_y),
                anchor: TextAnchor::Middle,
                font_size_pt: font_pt,
                rotation_deg: 0.0,
                color: Rgba8::rgb(25, 25, 25),
            }));
        }
    }
}

/// One parsed `NumberAtRisk` schedule row: `(time, at_risk_before, events)`.
pub(super) type NarRow = (f64, usize, usize);

fn parse_nar_row(row: &[ResultCell]) -> Option<(&str, NarRow)> {
    let Some(ResultCell::Text(lbl)) = row.first() else { return None };
    let row_t = row.get(1).and_then(ResultCell::as_f64)?;
    let risk = row.get(2).and_then(ResultCell::as_f64)?;
    let events = row.get(3).and_then(ResultCell::as_f64)?;
    if !row_t.is_finite() || !risk.is_finite() || !events.is_finite() || risk < 0.0 || events < 0.0 {
        return None;
    }
    Some((lbl.as_str(), (row_t, risk as usize, events as usize)))
}

pub(super) fn same_schedule_time(a: f64, b: f64) -> bool {
    (a - b).abs() <= 1e-9 * a.abs().max(b.abs()).max(1.0)
}

/// Rows of the `NumberAtRisk` schedule tab belonging to fitted curve `curve_idx`.
pub(super) fn cohort_nar_rows(tab: &ResultTab, res: &ResultSheet, curve_idx: usize, cohort_label: &str) -> Vec<NarRow> {
    let Some(fc) = res.fitted_curves.get(curve_idx) else { return Vec::new() };
    let offset: usize = res.fitted_curves.iter().take(curve_idx).map(|c| c.points.len().saturating_sub(1)).sum();
    let n_steps = fc.points.len().saturating_sub(1);
    if n_steps > 0
        && let Some(slice) = offset.checked_add(n_steps).and_then(|end| tab.rows.get(offset..end))
    {
        let positional: Option<Vec<NarRow>> = slice
            .iter()
            .zip(fc.points.iter().skip(1))
            .map(|(row, pt)| {
                let (lbl, parsed) = parse_nar_row(row)?;
                (lbl == cohort_label && same_schedule_time(parsed.0, pt.x)).then_some(parsed)
            })
            .collect();
        if let Some(rows) = positional {
            return rows;
        }
    }

    let mut runs: Vec<Vec<NarRow>> = Vec::new();
    let mut prev_matching = false;
    for row in &tab.rows {
        let Some((lbl, parsed)) = parse_nar_row(row) else { continue };
        if lbl != cohort_label {
            prev_matching = false;
            continue;
        }
        let continues_run = prev_matching && runs.last().and_then(|r| r.last()).is_some_and(|&(t_prev, _, _)| parsed.0 > t_prev);
        if continues_run {
            if let Some(run) = runs.last_mut() {
                run.push(parsed);
            }
        } else {
            runs.push(vec![parsed]);
        }
        prev_matching = true;
    }
    let rank = res.fitted_curves.iter().enumerate().take(curve_idx).filter(|(j, c)| result_curve_label(res, c, *j) == cohort_label).count();
    runs.into_iter().nth(rank).unwrap_or_default()
}

pub(super) fn find_by_schedule_time<T>(sorted: &[T], target_time: f64, time_of: impl Fn(&T) -> f64) -> Option<&T> {
    if !target_time.is_finite() || sorted.is_empty() {
        return None;
    }
    let idx = sorted.partition_point(|item| time_of(item) < target_time);
    if let Some(cand) = sorted.get(idx)
        && same_schedule_time(time_of(cand), target_time)
    {
        return Some(cand);
    }
    if let Some(prev_idx) = idx.checked_sub(1)
        && let Some(cand) = sorted.get(prev_idx)
        && same_schedule_time(time_of(cand), target_time)
    {
        return Some(cand);
    }
    None
}

pub(super) fn nar_at_time(rows: &[NarRow], t: f64) -> Option<usize> {
    if !t.is_finite() {
        return None;
    }
    let idx = rows.partition_point(|&(row_t, _, _)| row_t < t - 1e-9);
    rows.get(idx).map(|&(_, risk, _)| risk)
}

pub(super) fn extract_censored_from_nar_rows(rows: &[NarRow], col_idx: usize, out: &mut Vec<(f64, Option<usize>, usize)>) {
    for (i, &(t_i, n_i, d_i)) in rows.iter().enumerate() {
        let next_n = rows.get(i + 1).map_or(0, |&(_, n_next, _)| n_next);
        if n_i > d_i.saturating_add(next_n) {
            out.push((t_i, None, col_idx));
        }
    }
}

pub(super) fn greenwood_se_series_from_nar(nar_rows: &[NarRow]) -> Vec<(f64, f64)> {
    let mut surv = 1.0_f64;
    let mut greenwood_sum = 0.0_f64;
    let mut out = Vec::with_capacity(nar_rows.len());
    for &(t, n_at_risk, d_i) in nar_rows {
        if d_i > 0 && n_at_risk > 0 {
            let nf = n_at_risk as f64;
            let df = d_i as f64;
            surv *= (1.0 - df / nf).max(0.0);
            if n_at_risk > d_i {
                greenwood_sum += df / (nf * (nf - df));
            }
        }
        out.push((t, surv * greenwood_sum.sqrt()));
    }
    out
}

pub(super) fn extract_km_status_coding(km_result: Option<&ResultSheet>) -> Option<(Option<f64>, Option<f64>, SurvivalOtherValuePolicy)> {
    let res = km_result?;
    match &res.analysis.kind {
        AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier { event_code, censored_code, treat_other_as, .. })
            if event_code.is_some() || censored_code.is_some() || *treat_other_as != SurvivalOtherValuePolicy::Exclude =>
        {
            Some((*event_code, *censored_code, *treat_other_as))
        }
        _ => None,
    }
}

pub(super) fn cohort_observations_with_coding(
    surv: &SurvivalTable,
    cohort_idx: usize,
    coding: (Option<f64>, Option<f64>, SurvivalOtherValuePolicy),
) -> Result<Vec<SurvivalObservation>, String> {
    let Some(cohort) = surv.cohorts.get(cohort_idx) else {
        return Err(format!("cohort index {cohort_idx} out of bounds"));
    };
    let (event_code, censored_code, treat_other_as) = coding;
    let ev = event_code.unwrap_or(1.0);
    let cens = censored_code.unwrap_or(0.0);
    if !ev.is_finite() || !cens.is_finite() || (ev - cens).abs() <= 1e-12 {
        return Err(String::from("survival event_code and censored_code must be finite and distinct"));
    }
    let tol = 1e-12 * (1.0 + ev.abs().max(cens.abs()));
    let mut out = Vec::new();
    for (row, status_subs) in cohort.cells.iter().enumerate() {
        let Some(status_cell) = status_subs.first() else {
            continue;
        };
        if status_cell.excluded || status_cell.is_empty() {
            continue;
        }
        let Some(time_cell) = surv.times.get(row) else {
            continue;
        };
        if time_cell.excluded || time_cell.is_empty() {
            continue;
        }
        let Some(t) = time_cell.active_number() else {
            return Err(format!("row {}: elapsed survival time must be numeric", row + 1));
        };
        if !t.is_finite() || t < 0.0 {
            return Err(format!("row {}: elapsed survival time must be finite and >= 0", row + 1));
        }
        let Some(st) = status_cell.active_number() else {
            return Err(format!("row {}: survival status must be numeric", row + 1));
        };
        let status = if (st - ev).abs() <= tol {
            SurvivalStatus::Event
        } else if (st - cens).abs() <= tol {
            SurvivalStatus::Censored
        } else {
            match treat_other_as {
                SurvivalOtherValuePolicy::Exclude => continue,
                SurvivalOtherValuePolicy::Censor => SurvivalStatus::Censored,
                SurvivalOtherValuePolicy::Event => SurvivalStatus::Event,
            }
        };
        out.push(SurvivalObservation { row, time: t, status });
    }
    Ok(out)
}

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

#[cfg(test)]
mod tests {
    use super::{find_by_schedule_time, greenwood_se_series_from_nar, nar_at_time};

    #[test]
    fn ordered_schedule_lookups_match_exact_tolerance_and_missing_times() {
        let nar = vec![(1.0, 10, 2), (2.5, 8, 1), (10.0, 5, 2), (1000.0, 2, 1)];
        let se_series = greenwood_se_series_from_nar(&nar);
        assert_eq!(se_series.len(), 4);

        // Exact and relative-tolerance matches on both sides of `partition_point`.
        let hit_exact = find_by_schedule_time(&se_series, 2.5, |&(t, _)| t).map(|&(_, s)| s);
        assert_eq!(hit_exact, Some(se_series[1].1));
        let hit_below = find_by_schedule_time(&se_series, 2.5 + 1e-11, |&(t, _)| t).map(|&(_, s)| s);
        assert_eq!(hit_below, Some(se_series[1].1));
        let hit_above = find_by_schedule_time(&se_series, 2.5 - 1e-11, |&(t, _)| t).map(|&(_, s)| s);
        assert_eq!(hit_above, Some(se_series[1].1));
        let hit_large = find_by_schedule_time(&se_series, 1000.0 + 1e-7, |&(t, _)| t).map(|&(_, s)| s);
        assert_eq!(hit_large, Some(se_series[3].1));

        // Misses outside tolerance and non-finite inputs.
        assert!(find_by_schedule_time(&se_series, 0.0, |&(t, _)| t).is_none());
        assert!(find_by_schedule_time(&se_series, 5.0, |&(t, _)| t).is_none());
        assert!(find_by_schedule_time(&se_series, f64::NAN, |&(t, _)| t).is_none());

        // Binary-searched number-at-risk lookup matches linear semantics.
        assert_eq!(nar_at_time(&nar, 0.0), Some(10));
        assert_eq!(nar_at_time(&nar, 1.0), Some(10));
        assert_eq!(nar_at_time(&nar, 2.0), Some(8));
        assert_eq!(nar_at_time(&nar, 10.0 + 1e-11), Some(5));
        assert_eq!(nar_at_time(&nar, 2000.0), None);
    }

    #[test]
    fn cb_1733_and_cb_1738_km_shortened_broken_axes_and_custom_event_codes() {
        use curvebook_doc::{
            AnalysisKind, AnalysisSpec, AxisScale, AxisSegment, AxisSpec, Cell, DataSheet, GraphKind, GraphSheet, MultiplicitySpec, ProjectDocument,
            SheetId, SurvivalAnalysisSpec, SurvivalOtherValuePolicy, SurvivalTable, TableArchetype,
        };
        use curvebook_stats::survival::run_survival_analysis;

        // 1. CB-1733: Shortened X axis (0..15) and broken X axis (0..12, 14..18) with steps at 10 and 20.
        let mut surv = SurvivalTable::new(1, 3).expect("surv");
        surv.cohorts[0].title = String::from("Arm A");
        for (r, (t, st)) in [(10.0, 1.0), (20.0, 1.0), (20.0, 1.0)].into_iter().enumerate() {
            surv.times[r] = Cell::number(t);
            surv.cohorts[0].cells[r][0] = Cell::number(st);
        }
        let ds = DataSheet::new(SheetId::new("surv-1733"), "Surv1733", TableArchetype::Survival(surv)).expect("ds");
        let mut doc = ProjectDocument::default();
        doc.add_data_sheet(ds.clone()).expect("add ds");

        // Shortened axis 0..15 must extend horizontally past x(10) all the way to x(15) (plot right edge).
        let mut gs_short = GraphSheet::new_uninitialized_for_data(SheetId::new("g-short"), &ds).expect("gs");
        gs_short.spec.kind = GraphKind::Survival;
        gs_short.spec.x_axis = AxisSpec::linear("Time");
        gs_short.spec.x_axis.segments = vec![AxisSegment { min: Some(0.0), max: Some(15.0), scale: AxisScale::Linear, ..AxisSegment::default() }];
        let sc_short = crate::compile_graph(&gs_short, &doc).expect("compile short");
        let max_curve_x = sc_short
            .primitives
            .iter()
            .filter_map(|p| match p {
                crate::ScenePrimitive::Path { path, fill: None, stroke: Some(_), clip: Some(_) } => path.tight_bounds_pt().map(|b| b.right()),
                _ => None,
            })
            .fold(f64::NEG_INFINITY, f64::max);
        assert!(
            (max_curve_x - sc_short.plot_rect_pt.right()).abs() < 1.5,
            "shortened survival curve stopped early: max_curve_x={max_curve_x}, plot_right={}",
            sc_short.plot_rect_pt.right()
        );

        // Broken axis (0..12 and 14..18) must draw flat plateau across the entire 14..18 segment too.
        let mut gs_brk = GraphSheet::new_uninitialized_for_data(SheetId::new("g-brk"), &ds).expect("gs");
        gs_brk.spec.kind = GraphKind::Survival;
        gs_brk.spec.x_axis = AxisSpec::linear("Time");
        gs_brk.spec.x_axis.segments = vec![
            AxisSegment { min: Some(0.0), max: Some(12.0), scale: AxisScale::Linear, length_share: 0.5, ..AxisSegment::default() },
            AxisSegment { min: Some(14.0), max: Some(18.0), scale: AxisScale::Linear, length_share: 0.5, ..AxisSegment::default() },
        ];
        let sc_brk = crate::compile_graph(&gs_brk, &doc).expect("compile broken");
        let max_brk_x = sc_brk
            .primitives
            .iter()
            .filter_map(|p| match p {
                crate::ScenePrimitive::Path { path, fill: None, stroke: Some(_), clip: Some(_) } => path.tight_bounds_pt().map(|b| b.right()),
                _ => None,
            })
            .fold(f64::NEG_INFINITY, f64::max);
        assert!(
            (max_brk_x - sc_brk.plot_rect_pt.right()).abs() < 1.5,
            "broken-axis survival curve missing 14..18 plateau: max_brk_x={max_brk_x}, plot_right={}",
            sc_brk.plot_rect_pt.right()
        );

        // 2. CB-1738: Survival table coded with 1 = censored, 2 = event using linked analysis spec.
        let mut surv12 = SurvivalTable::new(1, 4).expect("surv12");
        surv12.cohorts[0].title = String::from("Arm 12");
        for (r, (t, st)) in [(5.0, 2.0), (10.0, 1.0), (15.0, 2.0), (20.0, 1.0)].into_iter().enumerate() {
            surv12.times[r] = Cell::number(t);
            surv12.cohorts[0].cells[r][0] = Cell::number(st);
        }
        let ds12 = DataSheet::new(SheetId::new("surv-1738"), "Surv1738", TableArchetype::Survival(surv12)).expect("ds12");
        let km_spec = SurvivalAnalysisSpec::KaplanMeier {
            log_rank_mantel_cox: true,
            gehan_breslow_wilcoxon: false,
            trend_test: false,
            asymmetrical_greenwood_ci: true,
            multiplicity: MultiplicitySpec::default(),
            mv_time_column: None,
            mv_status_column: None,
            mv_group_column: None,
            event_code: Some(2.0),
            censored_code: Some(1.0),
            treat_other_as: SurvivalOtherValuePolicy::Exclude,
            ratio_median_ci: false,
            mv_status_columns: Vec::new(),
            mv_group_columns: Vec::new(),
            compute_rmst: false,
            rmst_horizon: None,
        };
        let an_spec = AnalysisSpec::new(SheetId::new("res-1738"), ds12.id.clone(), AnalysisKind::Survival(km_spec.clone())).expect("an_spec");
        let res12 = run_survival_analysis(&ds12, &an_spec, &km_spec).expect("km 1/2 coding");
        let mut doc12 = ProjectDocument::default();
        doc12.add_data_sheet(ds12.clone()).expect("add ds12");
        doc12.add_result_sheet(res12).expect("add res12");
        let mut gs12 = GraphSheet::new_uninitialized_for_data(SheetId::new("g-1738"), &ds12).expect("gs12");
        gs12.spec.kind = GraphKind::Survival;
        let sc12 = crate::compile_graph(&gs12, &doc12).expect("compile 1/2 coded survival");
        assert!(
            !sc12.warnings.iter().any(|w| w.code == "invalid_survival_cohort"),
            "1/2 coded survival graph must honor analysis event_code/censored_code without invalid_survival_cohort warning: {:?}",
            sc12.warnings
        );
        assert!(sc12.plotted_points.len() >= 4, "must plot both events and censored points for 1/2 coded cohort");

        // 3. VP8.1/VP4.6: Excluded negative time rows emit figure warning with exact omitted invalid-row count.
        let mut surv_neg = SurvivalTable::new(1, 3).expect("surv_neg");
        surv_neg.cohorts[0].title = String::from("Arm Neg");
        surv_neg.times[0] = Cell::number(5.0);
        surv_neg.cohorts[0].cells[0][0] = Cell::number(1.0);
        surv_neg.times[1] = Cell::number(-2.0);
        surv_neg.times[1].excluded = true;
        surv_neg.cohorts[0].cells[1][0] = Cell::number(1.0);
        surv_neg.times[2] = Cell::number(-5.0);
        surv_neg.times[2].excluded = true;
        surv_neg.cohorts[0].cells[2][0] = Cell::number(0.0);
        let ds_neg = DataSheet::new(SheetId::new("surv-neg-excl"), "SurvNegExcl", TableArchetype::Survival(surv_neg)).expect("ds_neg");
        let mut doc_neg = ProjectDocument::default();
        doc_neg.add_data_sheet(ds_neg.clone()).expect("add ds_neg");
        let mut gs_neg = GraphSheet::new_uninitialized_for_data(SheetId::new("g-neg"), &ds_neg).expect("gs_neg");
        gs_neg.spec.kind = GraphKind::Survival;
        let sc_neg = crate::compile_graph(&gs_neg, &doc_neg).expect("compile neg");
        assert!(
            sc_neg.warnings.iter().any(|w| w.code == "invalid_survival_observations_omitted" && w.message.contains("2 excluded row(s)")),
            "expected omitted invalid-row count warning, got {:?}",
            sc_neg.warnings
        );
    }
}
