//! Direct line-end series labelling with deterministic vertical collision nudging (`F5.8`, `FD7`).

use curvebook_doc::{FigureStyleProfile, GraphSpec, LegendMode, ProjectDocument, SheetId};
use curvebook_math::SafeClamp;
use curvebook_palette::Rgba8;
use curvebook_text::{ExportTypography, measure_text_pt_with_typography, parse_markup};

use crate::figure_style::ResolvedFigureStyle;
use crate::scales::resolve_template_hooks_with_info;
use crate::scene::{ChartScene, DirectLabelMeta, PointPt, PositionedText, RectPt, ScenePrimitive, TextAnchor};

/// Right-end anchor candidate for a single line/curve series (`F5.8`).
#[derive(Debug, Clone)]
pub(crate) struct DirectLabelCandidate {
    /// Zero-based index into [`GraphSpec::series`].
    pub(crate) series_index: usize,
    /// Raw or resolved series label text (template hooks are expanded before rendering).
    pub(crate) label: String,
    /// Rightmost plotted data/curve endpoint in scene coordinates (`pt`).
    pub(crate) end_pt: PointPt,
    /// Series stroke/curve colour used for the label ink.
    pub(crate) color: Rgba8,
    /// Optional user-dragged `(dx_pt, dy_pt)` offset relative to the automatic nudged anchor.
    pub(crate) user_offset_pt: Option<(f64, f64)>,
}

/// Minimum and maximum series count eligible for automatic direct line-end labelling (`F5.8`).
pub(crate) const DIRECT_LABEL_MIN_SERIES: usize = 2;
pub(crate) const DIRECT_LABEL_MAX_SERIES: usize = 4;

/// Returns `true` when `spec` and `style` allow automatic direct line-end series labels (`F5.8`, `F2.11`).
#[must_use]
pub(crate) fn direct_labels_eligible(spec: &GraphSpec, style: &ResolvedFigureStyle, candidate_count: usize) -> bool {
    style.profile == FigureStyleProfile::UnifiedV1
        && spec.legend.visible
        && spec.legend.mode == LegendMode::DirectIfFits
        && spec.legend.position_pt.is_none()
        && (DIRECT_LABEL_MIN_SERIES..=DIRECT_LABEL_MAX_SERIES).contains(&candidate_count)
}

/// Run the deterministic vertical collision-nudge pass (`min_gap = line_height + 2 pt`) within
/// `[y_min, y_max]`. Returns nudged vertical centres aligned with `anchors_y` in input order, or
/// `None` if the labels cannot fit without colliding or clipping.
#[must_use]
pub(crate) fn nudge_vertical_positions(anchors_y: &[f64], y_min: f64, y_max: f64, min_gap_pt: f64) -> Option<Vec<f64>> {
    let n = anchors_y.len();
    if n == 0 || !y_min.is_finite() || !y_max.is_finite() || !min_gap_pt.is_finite() || min_gap_pt <= 0.0 || y_max < y_min {
        return None;
    }
    if n > 1 && (y_max - y_min) + 1e-6 < min_gap_pt * ((n - 1) as f64) {
        return None;
    }

    let mut order: Vec<usize> = (0..n).collect();
    order.sort_by(|&a, &b| {
        let ya = anchors_y.get(a).copied().unwrap_or(0.0);
        let yb = anchors_y.get(b).copied().unwrap_or(0.0);
        ya.total_cmp(&yb).then_with(|| a.cmp(&b))
    });

    let mut ys: Vec<f64> = order.iter().map(|&idx| anchors_y.get(idx).copied().unwrap_or(y_min).clamp_or_lo(y_min, y_max)).collect();

    // Forward pass: push overlapping labels downward.
    for i in 1..n {
        let prev = ys.get(i - 1).copied().unwrap_or(y_min);
        if let Some(cur) = ys.get_mut(i)
            && *cur < prev + min_gap_pt
        {
            *cur = prev + min_gap_pt;
        }
    }

    // Backward pass: if the bottom label overflowed `y_max`, pull the stack upward.
    if let Some(last) = ys.last_mut()
        && *last > y_max
    {
        *last = y_max;
        for i in (0..n.saturating_sub(1)).rev() {
            let next = ys.get(i + 1).copied().unwrap_or(y_max);
            if let Some(cur) = ys.get_mut(i)
                && *cur > next - min_gap_pt
            {
                *cur = next - min_gap_pt;
            }
        }
    }

    // Verify all labels stay inside [y_min, y_max] and satisfy `min_gap_pt`.
    let first = ys.first().copied()?;
    let last = ys.last().copied()?;
    if first < y_min - 1e-6 || last > y_max + 1e-6 {
        return None;
    }
    for pair in ys.windows(2) {
        let (Some(&a), Some(&b)) = (pair.first(), pair.get(1)) else {
            return None;
        };
        if b - a < min_gap_pt - 1e-6 {
            return None;
        }
    }

    let mut out = vec![0.0_f64; n];
    for (sorted_pos, &orig_idx) in order.iter().enumerate() {
        if let (Some(slot), Some(&y)) = (out.get_mut(orig_idx), ys.get(sorted_pos)) {
            *slot = y;
        }
    }
    Some(out)
}

/// Attempt to lay out and emit direct line-end series labels onto `scene`.
///
/// Returns `true` when all candidates fit without colliding or clipping and have been emitted into
/// `scene.primitives` and `scene.direct_labels` (so the caller should suppress the redundant
/// legend). Returns `false` when the graph should fall back to the standard legend (`F5.8`).
fn relative_luminance(c: Rgba8) -> f64 {
    fn channel(u: u8) -> f64 {
        let s = f64::from(u) / 255.0;
        if s <= 0.04045 { s / 12.92 } else { ((s + 0.055) / 1.055).powf(2.4) }
    }
    0.2126 * channel(c.r) + 0.7152 * channel(c.g) + 0.0722 * channel(c.b)
}

fn contrast_ratio(a: Rgba8, b: Rgba8) -> f64 {
    let la = relative_luminance(a);
    let lb = relative_luminance(b);
    let (hi, lo) = if la >= lb { (la, lb) } else { (lb, la) };
    (hi + 0.05) / (lo + 0.05)
}

/// Darken light series colours (such as yellow-amber) when painted as direct text labels on light
/// paper so they meet WCAG AA (`>= 4.5:1`) while preserving their hue.
fn ensure_direct_label_contrast(color: Rgba8, bg: Rgba8) -> Rgba8 {
    const MIN_CONTRAST: f64 = 4.5;
    if contrast_ratio(color, bg) >= MIN_CONTRAST {
        return color;
    }
    let bg_light = relative_luminance(bg) >= 0.5;
    let target = if bg_light { 0.0_f64 } else { 255.0_f64 };
    let (mut lo, mut hi) = (0.0_f64, 1.0_f64);
    let mut best = color;
    for _ in 0..16 {
        let t = 0.5 * (lo + hi);
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let cand = Rgba8::rgba(
            (f64::from(color.r) + (target - f64::from(color.r)) * t).round().clamp_or_lo(0.0, 255.0) as u8,
            (f64::from(color.g) + (target - f64::from(color.g)) * t).round().clamp_or_lo(0.0, 255.0) as u8,
            (f64::from(color.b) + (target - f64::from(color.b)) * t).round().clamp_or_lo(0.0, 255.0) as u8,
            color.a,
        );
        if contrast_ratio(cand, bg) >= MIN_CONTRAST {
            best = cand;
            hi = t;
        } else {
            lo = t;
        }
    }
    best
}

pub(crate) fn try_place_and_render_direct_labels(
    scene: &mut ChartScene,
    spec: &GraphSpec,
    doc: &ProjectDocument,
    info_id: Option<&SheetId>,
    style: &ResolvedFigureStyle,
    candidates: &[DirectLabelCandidate],
    typography: &ExportTypography,
) -> bool {
    if !direct_labels_eligible(spec, style, candidates.len()) {
        return false;
    }
    if candidates.iter().any(|c| c.label.trim().is_empty() || !c.end_pt.x.is_finite() || !c.end_pt.y.is_finite()) {
        return false;
    }

    let font_size_pt = style.legend_pt;
    let gap_pt = style.spacing_sm_pt;
    let line_step = font_size_pt * 1.20;
    let r = scene.plot_rect_pt;
    let right_limit = scene.width_pt - 2.0;

    let mut resolved_texts = Vec::with_capacity(candidates.len());
    let mut widths_pt = Vec::with_capacity(candidates.len());
    let mut ascents_pt = Vec::with_capacity(candidates.len());
    let mut belows_pt = Vec::with_capacity(candidates.len());
    let mut raw_ys = Vec::with_capacity(candidates.len());
    let mut anchor_xs = Vec::with_capacity(candidates.len());
    let mut max_ascent = font_size_pt * 0.85;
    let mut max_below = font_size_pt * 0.30;
    let mut max_total_h = font_size_pt;

    for cand in candidates {
        let expanded = resolve_template_hooks_with_info(&cand.label, doc, info_id);
        let rich = parse_markup(&expanded);
        let plain = rich.plain_text();
        if plain.trim().is_empty() {
            return false;
        }
        let lines = curvebook_text::metrics::split_rich_text_lines(&rich);
        let line_count = lines.len().max(1);
        let mut width_pt = 0.0_f64;
        let mut first_ascent = font_size_pt * 0.85;
        let mut last_descent = font_size_pt * 0.25;
        for (li, line) in lines.iter().enumerate() {
            let m = measure_text_pt_with_typography(line, font_size_pt, typography, None);
            width_pt = width_pt.max(m.width_pt);
            if li == 0 {
                first_ascent = m.ascent_pt.max(font_size_pt * 0.75);
            }
            if li + 1 == line_count {
                last_descent = m.descent_pt.max(font_size_pt * 0.25);
            }
        }
        let below_baseline = ((line_count - 1) as f64) * line_step + last_descent;
        let total_h = first_ascent + below_baseline;
        max_ascent = max_ascent.max(first_ascent);
        max_below = max_below.max(below_baseline);
        max_total_h = max_total_h.max(total_h);

        let ax = cand.end_pt.x + gap_pt;
        if ax + width_pt > right_limit {
            return false;
        }
        resolved_texts.push((rich, plain));
        widths_pt.push(width_pt);
        ascents_pt.push(first_ascent);
        belows_pt.push(below_baseline);
        raw_ys.push(cand.end_pt.y);
        anchor_xs.push(ax);
    }

    let min_gap_pt = max_total_h + 2.0;
    let half_h_above = (max_ascent - font_size_pt * 0.35).max(font_size_pt * 0.45);
    let half_h_below = (max_below + font_size_pt * 0.35).max(font_size_pt * 0.25);
    let y_min = (r.y + half_h_above).max(2.0 + half_h_above);
    let y_max = (r.bottom() - half_h_below).min(scene.height_pt - 2.0 - half_h_below);

    let Some(nudged_ys) = nudge_vertical_positions(&raw_ys, y_min, y_max, min_gap_pt) else {
        return false;
    };

    for (idx, cand) in candidates.iter().enumerate() {
        let (Some((rich, plain)), Some(&width_pt), Some(&ascent), Some(&below_base), Some(&ax), Some(&ny)) =
            (resolved_texts.get(idx), widths_pt.get(idx), ascents_pt.get(idx), belows_pt.get(idx), anchor_xs.get(idx), nudged_ys.get(idx))
        else {
            continue;
        };
        let baseline_y = ny + font_size_pt * 0.35;
        let default_anchor_pt = PointPt::new(ax, baseline_y);
        let (dx, dy) = cand.user_offset_pt.filter(|(x, y)| x.is_finite() && y.is_finite()).unwrap_or((0.0, 0.0));
        let max_x = (scene.width_pt - 2.0 - width_pt).max(2.0);
        let min_base_y = (ascent + 2.0).min((scene.height_pt - 2.0).max(2.0));
        let max_base_y = (scene.height_pt - 2.0 - below_base).max(min_base_y);
        let anchor_pt =
            PointPt::new((default_anchor_pt.x + dx).clamp_or_lo(2.0, max_x), (default_anchor_pt.y + dy).clamp_or_lo(min_base_y, max_base_y));
        let bounds_pt = RectPt::new(anchor_pt.x, anchor_pt.y - ascent, width_pt.max(12.0), ascent + below_base);

        let label_color = ensure_direct_label_contrast(cand.color, scene.background.unwrap_or(Rgba8::WHITE));
        scene.primitives.push(ScenePrimitive::Text(PositionedText {
            rich: rich.clone(),
            anchor_pt,
            anchor: TextAnchor::Start,
            font_size_pt,
            rotation_deg: 0.0,
            color: label_color,
        }));
        scene.direct_labels.push(DirectLabelMeta {
            series_index: cand.series_index,
            label: plain.clone(),
            default_anchor_pt,
            anchor_pt,
            bounds_pt,
            color: label_color,
        });
    }

    true
}
