//! Kaplan-Meier number-at-risk table rendering beneath the plot frame.

use curvebook_math::SafeClamp;
use curvebook_palette::Rgba8;
use curvebook_text::{RichText, measure_text_pt_with_typography, parse_markup};

use super::KmCurveData;
use crate::scales::compute_segment_tick_values;
use crate::scene::{ChartScene, PointPt, PositionedText, RectPt, ScenePrimitive, TextAnchor};
use crate::xy::{SegmentedAxis, format_point_value};

fn truncate_nar_label(label: &str, max_w: f64, font_pt: f64, typography: &curvebook_text::ExportTypography) -> String {
    if measure_text_pt_with_typography(&RichText::plain(label), font_pt, typography, None).width_pt <= max_w {
        return label.to_owned();
    }
    let chars: Vec<char> = label.chars().collect();
    let (mut lo, mut hi) = (0_usize, chars.len());
    while lo < hi {
        let mid = lo + (hi - lo).div_ceil(2);
        let cand: String = chars.iter().take(mid).copied().chain(std::iter::once('…')).collect();
        if measure_text_pt_with_typography(&RichText::plain(&cand), font_pt, typography, None).width_pt <= max_w {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    if lo == 0 { "…".to_owned() } else { chars.into_iter().take(lo).chain(std::iter::once('…')).collect() }
}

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
            heading_rich = RichText::plain(truncate_nar_label("Number at risk", max_label_w, heading_font, typography));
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
        let fitted = truncate_nar_label(&cohort.label, max_label_w, font_pt, typography);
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
