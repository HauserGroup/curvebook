//! Axis scale mapping, guarded domain diagnostics, major/minor nice-tick computation,
//! discontinuous multi-segment axes, frame presets, thresholds, legends, and annotations.

pub(crate) mod annotations;
pub mod bubble;
pub(crate) mod colorbar;
pub(crate) mod direct_labels;
pub(crate) mod dispersion;
#[doc(hidden)]
pub mod label_layout;
#[doc(hidden)]
pub mod legend_merge;
mod mapping;
pub mod position;
mod segments;
mod shapes;
mod ticks;

use curvebook_palette::Rgba8;

pub use crate::markers::ellipse_path;
#[doc(hidden)]
pub use annotations::{
    AnnotationBudget, AutoLegendReserve, LegendPlacement, LegendReserveCanvas, auto_legend_box_width_pt, auto_legend_reserve, parse_multiline_markup,
    render_annotations_with_budget, render_legend_with_placement, right_gutter_for_guides,
};
pub use annotations::{LegendEntry, legend_entries_from_graph_spec, render_annotations, render_legend};
pub use bubble::{
    BubbleMarkKind, BubbleSizeScale, NO_SIZE_RADIUS_PT, NO_SIZE_STROKE_COLOR, ZERO_DOT_RADIUS_PT, bubble_size_guide_width_pt,
    bubble_size_guide_width_pt_with_categories, categorical_bubble_radius, draw_bubble_size_guide, draw_bubble_size_guide_with_categories,
};
#[doc(hidden)]
pub use colorbar::{
    ContinuousColorSpec, apply_diverging_center_domain, draw_colorbar, emit_non_positive_log_color_warning, evaluate_continuous_color,
    is_diverging_ramp, sanitize_color_domain,
};
pub use dispersion::{
    SeriesDispersionEntry, collect_graph_dispersion_labels, collect_series_dispersion_entries, dispersion_caption_for_graph, error_bar_metric_label,
    format_per_series_dispersion_detail, legacy_unlabelled_dispersion_preflight_issue, small_n_omission_note, whisker_method_label,
};
pub use legend_merge::merge_and_dedupe_legend_entries;
pub use mapping::{AxisMapping, ErrorBarMappedPt, ScaleDiagnostics, scale_inverse, scale_transform};
pub use position::{DodgedSlot, deterministic_beeswarm_offsets, dodge_cluster_slots, dodge_contingency_bars, dodge_span_interval, stack_intervals};
pub(crate) use segments::SampleAxisPolicy;
#[doc(hidden)]
pub use segments::sanitize_linear_range;
pub use segments::{
    AutoRangeHeadroomPolicy, AxisBreakGap, AxisOrientation, ClippedSegmentPath, DEFAULT_AUTORANGE_HEADROOM, ResolvedAxis, ResolvedSegment,
    SegmentIntervalPt, SegmentedErrorBar, SegmentedPointMatch, segment_cell_rect, segment_has_manual_limits, segment_is_auto_range,
    split_polyline_across_segments,
};
pub(crate) use segments::{clip_edge_for_area_top, clip_edge_to_segment_cell, clip_point_segment_for_area_top, clip_point_segment_to_rect};
#[cfg(test)]
pub(crate) use segments::{resolve_exact_domain_with_warnings, resolve_sample_segment_domain};
pub use shapes::{draw_arrow, summarize_warnings};
pub(crate) use ticks::{
    AdditionalTicksFormatCtx, AdditionalXTickLayout, AdditionalYTickLayout, SegmentTickLabelSpec, active_segment_scientific_multiplier_exp,
    compute_additional_ticks_for_segments, compute_segment_major_ticks_with_multiplier, emit_additional_tick_gridline_segments,
    emit_additional_x_tick_primitives, emit_additional_y_tick_primitives, resolve_template_hooks_with_info, tick_span_offsets,
};
pub use ticks::{
    AxisTick, CategoricalTick, ResolvedAdditionalTick, TickComputeConfig, TickKind, compute_additional_ticks, compute_axis_ticks,
    compute_axis_ticks_with_warnings, compute_segment_ticks, compute_segment_ticks_with_warnings, format_tick_rich, format_tick_series_rich,
    resolve_template_hooks, with_file_hook_path, with_file_hook_save_date, with_file_hook_sheet_name,
};
#[doc(hidden)]
pub use ticks::{compute_segment_tick_values, format_scalar_clean};

/// Upper bound on ticks emitted per segment to prevent unbounded allocation on adversarial specs.
pub const MAX_TICKS_PER_SEGMENT: usize = 256;

/// Fallback strictly positive lower floor used when clamping invalid log-scale bounds.
pub const LOG_POSITIVE_FLOOR_DEFAULT: f64 = 1e-12;

/// Default gridline colour used for additional-tick gridlines.
pub const DEFAULT_GRID_COLOR: Rgba8 = Rgba8::rgba(210, 210, 210, 180);

const MIN_FINITE_AXIS_SPAN: f64 = f64::MIN_POSITIVE * 4.0;

/// Truncate plain `text` with a trailing ellipsis so its measured width fits within `max_w`.
pub fn truncate_plain_to_width_pt(text: &str, max_w: f64, font_size: f64, typography: &curvebook_text::ExportTypography) -> String {
    truncate_plain_to_width_pt_with_weight(text, max_w, font_size, curvebook_text::SpanWeight::Regular, typography)
}

/// Truncate plain `text` rendered with `weight` using a trailing ellipsis so its measured width fits within `max_w`.
pub fn truncate_plain_to_width_pt_with_weight(
    text: &str,
    max_w: f64,
    font_size: f64,
    weight: curvebook_text::SpanWeight,
    typography: &curvebook_text::ExportTypography,
) -> String {
    let measure = |s: &str| {
        let mut rich = curvebook_text::RichText::plain(s);
        if weight != curvebook_text::SpanWeight::Regular {
            for sp in &mut rich.spans {
                sp.weight = weight;
            }
        }
        curvebook_text::measure_text_pt_with_typography(&rich, font_size, typography, None).width_pt
    };
    if !max_w.is_finite() || max_w <= 0.0 || measure(text) <= max_w {
        return text.to_owned();
    }
    let chars: Vec<char> = text.chars().collect();
    let mut lo = 0usize;
    let mut hi = chars.len();
    while lo < hi {
        let mid = lo + (hi - lo).div_ceil(2);
        let mut cand: String = chars.iter().take(mid).collect();
        cand.push('\u{2026}');
        if measure(&cand) <= max_w {
            lo = mid;
        } else {
            hi = mid.saturating_sub(1);
        }
    }
    if lo == 0 {
        return String::from("\u{2026}");
    }
    let mut out: String = chars.iter().take(lo).collect();
    out.push('\u{2026}');
    out
}

/// Word-wrap plain `text` into at most `max_lines` lines, each bounded to `max_w` points.
/// Single overlong words and overflow past `max_lines` are ellipsized to stay inside `max_w`.
pub fn wrap_plain_lines_bounded(
    text: &str,
    max_w: f64,
    max_lines: usize,
    font_size: f64,
    typography: &curvebook_text::ExportTypography,
) -> Vec<String> {
    wrap_rich_lines_bounded(&curvebook_text::RichText::plain(text), max_w, max_lines, font_size, typography)
        .into_iter()
        .map(|rt| rt.plain_text())
        .collect()
}

/// Truncate `rich` text with a trailing ellipsis so its measured width fits within `max_w`,
/// preserving span styles (scripts, italics, bold, colour, font family) on all kept characters.
pub(crate) fn truncate_rich_to_width_pt(
    rich: &curvebook_text::RichText,
    max_w: f64,
    font_size: f64,
    typography: &curvebook_text::ExportTypography,
) -> curvebook_text::RichText {
    let measure = |rt: &curvebook_text::RichText| curvebook_text::measure_text_pt_with_typography(rt, font_size, typography, None).width_pt;
    if !max_w.is_finite() || max_w <= 0.0 || measure(rich) <= max_w {
        return rich.clone();
    }
    let plain = rich.plain_text();
    let char_ends: Vec<usize> = plain.char_indices().map(|(idx, ch)| idx + ch.len_utf8()).collect();
    let mut lo = 0usize;
    let mut hi = char_ends.len();
    while lo < hi {
        let mid = lo + (hi - lo).div_ceil(2);
        let mut cand = char_ends
            .get(mid.saturating_sub(1))
            .map_or_else(|| curvebook_text::RichText::new(Vec::new()), |&end| curvebook_text::slice_spans(rich, 0, end));
        cand.spans.push(curvebook_text::RichSpan::plain("\u{2026}"));
        if measure(&cand) <= max_w {
            lo = mid;
        } else {
            hi = mid.saturating_sub(1);
        }
    }
    if lo == 0 {
        return curvebook_text::RichText::plain("\u{2026}");
    }
    let mut out = char_ends
        .get(lo.saturating_sub(1))
        .map_or_else(|| curvebook_text::RichText::new(Vec::new()), |&end| curvebook_text::slice_spans(rich, 0, end));
    out.spans.push(curvebook_text::RichSpan::plain("\u{2026}"));
    out
}

/// Word-wrap `rich` text into at most `max_lines` lines, each bounded to `max_w` points,
/// preserving span styles across every wrapped line.
pub(crate) fn wrap_rich_lines_bounded(
    rich: &curvebook_text::RichText,
    max_w: f64,
    max_lines: usize,
    font_size: f64,
    typography: &curvebook_text::ExportTypography,
) -> Vec<curvebook_text::RichText> {
    let measure = |rt: &curvebook_text::RichText| curvebook_text::measure_text_pt_with_typography(rt, font_size, typography, None).width_pt;
    if !max_w.is_finite() || max_w <= 0.0 || measure(rich) <= max_w {
        return vec![rich.clone()];
    }
    let cap = max_lines.max(1);
    let plain = rich.plain_text();
    let mut words: Vec<(usize, usize)> = Vec::new();
    let mut word_start: Option<usize> = None;
    for (idx, ch) in plain.char_indices() {
        if ch.is_whitespace() {
            if let Some(start) = word_start.take() {
                words.push((start, idx));
            }
        } else if word_start.is_none() {
            word_start = Some(idx);
        }
    }
    if let Some(start) = word_start {
        words.push((start, plain.len()));
    }
    if words.is_empty() {
        return vec![curvebook_text::RichText::plain("")];
    }
    if words.len() == 1 || cap == 1 {
        return vec![truncate_rich_to_width_pt(rich, max_w, font_size, typography)];
    }
    let last_word_end = words.last().map_or(plain.len(), |&(_, e)| e);
    let mut lines: Vec<curvebook_text::RichText> = Vec::with_capacity(cap);
    let mut cur_range: Option<(usize, usize)> = None;
    for &(ws, we) in &words {
        let on_last = lines.len() + 1 >= cap;
        let Some((cs, ce)) = cur_range else {
            let word_rt = curvebook_text::slice_spans(rich, ws, we);
            if measure(&word_rt) <= max_w {
                cur_range = Some((ws, we));
            } else {
                lines.push(truncate_rich_to_width_pt(&word_rt, max_w, font_size, typography));
                if lines.len() >= cap {
                    return lines;
                }
            }
            continue;
        };
        let cand = curvebook_text::slice_spans(rich, cs, we);
        if measure(&cand) <= max_w {
            cur_range = Some((cs, we));
        } else if on_last {
            let tail = curvebook_text::slice_spans(rich, cs, last_word_end);
            lines.push(truncate_rich_to_width_pt(&tail, max_w, font_size, typography));
            return lines;
        } else {
            lines.push(curvebook_text::slice_spans(rich, cs, ce));
            let word_rt = curvebook_text::slice_spans(rich, ws, we);
            if measure(&word_rt) <= max_w {
                cur_range = Some((ws, we));
            } else {
                lines.push(truncate_rich_to_width_pt(&word_rt, max_w, font_size, typography));
                cur_range = None;
                if lines.len() >= cap {
                    return lines;
                }
            }
        }
    }
    if let Some((cs, ce)) = cur_range {
        let rem = curvebook_text::slice_spans(rich, cs, ce);
        lines.push(if measure(&rem) <= max_w { rem } else { truncate_rich_to_width_pt(&rem, max_w, font_size, typography) });
    }
    lines
}

/// Compute a canvas-clamped `(anchor_pt, anchor)` for an additional X-axis tick label.
pub(crate) fn clamp_additional_x_tick_pos(
    coord_pt: f64,
    spine_y: f64,
    rot: f64,
    tick_len: f64,
    font_pt: f64,
    canvas_size: (f64, f64),
) -> (crate::scene::PointPt, crate::scene::TextAnchor) {
    let rotated = rot.abs() > crate::cartesian::ROTATED_X_TICK_ANGLE_THRESHOLD_DEG;
    let anchor = if rotated { crate::scene::TextAnchor::End } else { crate::scene::TextAnchor::Middle };
    let y_off = if rotated { (tick_len + 6.0).max(10.0) } else { (tick_len + 9.0).max(13.0) };
    let (cw, ch) = canvas_size;
    let max_x = (cw - 2.0).max(2.0);
    let max_y = (ch - 2.0).max(font_pt + 1.0);
    let x = coord_pt.max(2.0).min(max_x);
    let y = (spine_y + y_off).max(font_pt + 1.0).min(max_y);
    (crate::scene::PointPt::new(x, y), anchor)
}

/// Compute a canvas-clamped `anchor_pt` for an additional Y/Y2-axis tick label.
pub(crate) fn clamp_additional_y_tick_pos(
    spine_x: f64,
    coord_pt: f64,
    is_left: bool,
    label_offset_pt: f64,
    font_pt: f64,
    canvas_size: (f64, f64),
) -> crate::scene::PointPt {
    let dir = if is_left { -1.0 } else { 1.0 };
    let (cw, ch) = canvas_size;
    let max_x = (cw - 2.0).max(2.0);
    let max_y = (ch - 2.0).max(font_pt + 1.0);
    let x = (spine_x + dir * label_offset_pt).max(2.0).min(max_x);
    let y = (coord_pt + font_pt * 0.35).max(font_pt + 1.0).min(max_y);
    crate::scene::PointPt::new(x, y)
}

#[cfg(test)]
mod tests {
    use curvebook_doc::{AxisSegment, AxisSpec, TickLabelFormat};
    use curvebook_math::AxisScale;
    use curvebook_text::{LocaleNumberPolicy, SpanScript};

    use super::segments::{nice_linear_bounds, resolve_sample_segment_domain};
    use super::ticks::compute_safe_linear_ticks;
    use super::{
        AxisMapping, AxisOrientation, ResolvedAxis, ResolvedSegment, TickComputeConfig, TickKind, compute_segment_ticks_with_warnings,
        format_tick_rich, resolve_exact_domain_with_warnings, sanitize_linear_range,
    };
    use crate::scene::RectPt;

    #[test]
    fn rv20_tiny_linear_domains_and_constant_padding_preserve_scale() {
        // 1. Explicit `[0.0, 1e-16]` maps cleanly without returning `None` or expanding to `[-0.5, 0.5]`.
        let tiny_map = AxisMapping { min: 0.0, max: 1e-16, scale: AxisScale::Linear };
        let p0 = tiny_map.map_value(0.0, 0.0, 200.0).expect("map 0.0 on [0, 1e-16]");
        let p_mid = tiny_map.map_value(0.5e-16, 0.0, 200.0).expect("map midpoint on [0, 1e-16]");
        let p1 = tiny_map.map_value(1e-16, 0.0, 200.0).expect("map 1e-16 on [0, 1e-16]");
        assert!((p0 - 0.0).abs() < 1e-12);
        assert!((p_mid - 100.0).abs() < 1e-12);
        assert!((p1 - 200.0).abs() < 1e-12);
        let roundtrip = tiny_map.unmap_coord(p_mid, 0.0, 200.0).expect("unmap midpoint on [0, 1e-16]");
        assert!((roundtrip - 0.5e-16).abs() < 1e-30);

        let mut explicit_spec = AxisSpec::linear("Tiny");
        explicit_spec.segments[0].min = Some(0.0);
        explicit_spec.segments[0].max = Some(1e-16);
        let mut warnings = Vec::new();
        let resolved_tiny =
            ResolvedAxis::resolve(&explicit_spec, AxisOrientation::Horizontal, RectPt::new(0.0, 0.0, 200.0, 100.0), None, &mut warnings);
        assert!(warnings.is_empty(), "explicit [0, 1e-16] should not warn: {warnings:?}");
        assert_eq!((resolved_tiny.segments[0].domain_min, resolved_tiny.segments[0].domain_max), (0.0, 1e-16));
        assert!((resolved_tiny.map_value(0.5e-16).expect("segment map").coord_pt - 100.0).abs() < 1e-12);

        // 2. Auto-domain on picomolar/femtomolar `[1e-13, 6e-13]` (span `5e-13`) is NOT treated as degenerate or padded by +/-1.0.
        let (n_lo, n_hi) = nice_linear_bounds(1e-13, 6e-13);
        assert!((0.0..=1e-13).contains(&n_lo), "unexpected nice_lo: {n_lo:e}");
        assert!((6e-13..=1e-12).contains(&n_hi), "unexpected nice_hi: {n_hi:e}");

        let (san_lo, san_hi) = sanitize_linear_range(1e-13, 6e-13, (0.0, 1.0));
        assert_eq!((san_lo, san_hi), (1e-13, 6e-13));

        let seg_auto = AxisSegment::default();
        let mut sample_warnings = Vec::new();
        let (s_lo, s_hi) = resolve_sample_segment_domain(&seg_auto, &[1e-13, 6e-13], false, 0.05, &mut sample_warnings);
        assert!(sample_warnings.is_empty());
        assert!(s_lo <= 1e-13 && s_hi >= 6e-13 && (s_hi - s_lo) < 1e-11, "picomolar sample auto-domain collapsed: [{s_lo:e}, {s_hi:e}]");

        // 3. Single-value `1e-12` pads proportionally by `|lo| * 0.1` (`1e-13`), and `1.0` ONLY when `lo == 0.0`.
        let (single_lo, single_hi) = nice_linear_bounds(1e-12, 1e-12);
        assert!((single_lo - 0.9e-12).abs() < 1e-24, "expected 0.9e-12, got {single_lo:e}");
        assert!((single_hi - 1.1e-12).abs() < 1e-24, "expected 1.1e-12, got {single_hi:e}");

        let (san_single_lo, san_single_hi) = sanitize_linear_range(1e-12, 1e-12, (0.0, 1.0));
        assert!((san_single_lo - 0.9e-12).abs() < 1e-24);
        assert!((san_single_hi - 1.1e-12).abs() < 1e-24);

        let (single_samp_lo, single_samp_hi) = resolve_sample_segment_domain(&seg_auto, &[1e-12], false, 0.0, &mut sample_warnings);
        assert!(single_samp_lo > 0.0 && single_samp_lo < 1e-12 && single_samp_hi > 1e-12 && single_samp_hi < 2e-12);

        let (zero_lo, zero_hi) = nice_linear_bounds(0.0, 0.0);
        assert_eq!((zero_lo, zero_hi), (-1.0, 1.0));
    }

    #[test]
    fn rv21_scientific_and_engineering_si_ticks_carry_after_rounding() {
        let policy = LocaleNumberPolicy::publication();

        // Scientific superscript: `9.9996e5` rounds to `1.000e6` -> `10^6` (never `10×10^5`).
        let pos_sup = format_tick_rich(9.9996e5, AxisScale::Log10, TickLabelFormat::PowerOfTenSuperscript, &policy);
        assert_eq!(pos_sup.spans.len(), 2, "expected 10^6 spans, got {:?}", pos_sup.spans);
        assert_eq!(pos_sup.spans[0].text, "10");
        assert_eq!(pos_sup.spans[1].script, SpanScript::Superscript);
        assert_eq!(pos_sup.spans[1].text, "6");

        let neg_sup = format_tick_rich(-9.9996e5, AxisScale::Linear, TickLabelFormat::PowerOfTenSuperscript, &policy);
        assert_eq!(neg_sup.spans.len(), 2, "expected -10^6 spans, got {:?}", neg_sup.spans);
        assert_eq!(neg_sup.spans[0].text, "\u{2212}10");
        assert_eq!(neg_sup.spans[1].script, SpanScript::Superscript);
        assert_eq!(neg_sup.spans[1].text, "6");

        // Scientific E: `9.9996e5` -> `1e6`, `-9.9996e5` -> `−1e6`.
        let pos_sci = format_tick_rich(9.9996e5, AxisScale::Linear, TickLabelFormat::ScientificE, &policy);
        assert_eq!(pos_sci.plain_text(), "1e6");
        let neg_sci = format_tick_rich(-9.9996e5, AxisScale::Linear, TickLabelFormat::ScientificE, &policy);
        assert_eq!(neg_sci.plain_text(), "\u{2212}1e6");

        // Engineering SI: `999.9996` -> `1 k` (not `1000`), `999_999.6` -> `1 M` (not `1000 k`), plus negative counterparts.
        let pos_si = format_tick_rich(999.9996, AxisScale::Linear, TickLabelFormat::EngineeringSi, &policy);
        assert_eq!(pos_si.plain_text(), "1 k");
        let neg_si = format_tick_rich(-999.9996, AxisScale::Linear, TickLabelFormat::EngineeringSi, &policy);
        assert_eq!(neg_si.plain_text(), "\u{2212}1 k");

        let pos_si_mega = format_tick_rich(999_999.6, AxisScale::Linear, TickLabelFormat::EngineeringSi, &policy);
        assert_eq!(pos_si_mega.plain_text(), "1 M");
        let neg_si_mega = format_tick_rich(-999_999.6, AxisScale::Linear, TickLabelFormat::EngineeringSi, &policy);
        assert_eq!(neg_si_mega.plain_text(), "\u{2212}1 M");
    }

    #[test]
    fn sec09_s1_log_explicit_and_extreme_domain_regressions() {
        let make_log_axis = |title: &str| {
            let mut axis = AxisSpec::linear(title);
            axis.segments[0].scale = AxisScale::Log10;
            axis
        };
        // 1. Sub-picomolar log10 domain `[1e-14, 1e-12]` is preserved without false degeneracy fallback.
        let mut log_axis = make_log_axis("Conc");
        let mut w_sub = Vec::new();
        let (lo_sub, hi_sub) = resolve_exact_domain_with_warnings(&log_axis, 1e-14, 1e-12, &mut w_sub);
        assert!(w_sub.is_empty(), "sub-picomolar log10 domain should not warn: {w_sub:?}");
        assert!((lo_sub - 1e-14).abs() < 1e-28 && (hi_sub - 1e-12).abs() < 1e-26);

        let mut w_samp_sub = Vec::new();
        let (slo_sub, shi_sub) = resolve_sample_segment_domain(&log_axis.segments[0], &[1e-14, 1e-12], false, 0.0, &mut w_samp_sub);
        assert!(w_samp_sub.is_empty(), "sub-picomolar log sample should not warn: {w_samp_sub:?}");
        assert!(slo_sub > 0.0 && slo_sub <= 1e-14 && (1e-12..=1e-11).contains(&shi_sub), "got [{slo_sub:e}, {shi_sub:e}]");

        let sub_seg = ResolvedSegment {
            segment_index: 0,
            domain_min: 1e-14,
            domain_max: 1e-12,
            scale: AxisScale::Log10,
            length_fraction: 1.0,
            span_start_pt: 0.0,
            span_end_pt: 200.0,
            major_tick_interval: None,
            minor_ticks_per_interval: 0,
            auto_log_minor_ticks: true,
            zero_dose_anchor: false,
            legacy_v1_axis_mode: false,
        };
        let policy = LocaleNumberPolicy::publication();
        let tick_cfg =
            TickComputeConfig { tick_format: TickLabelFormat::default(), policy: &policy, auto_log_minor_ticks: false, categorical_ticks: None };
        let mut w_ticks = Vec::new();
        let sub_ticks = compute_segment_ticks_with_warnings(&sub_seg, tick_cfg, &mut w_ticks);
        let major_vals: Vec<f64> = sub_ticks.iter().filter(|t| t.kind == TickKind::Major).map(|t| t.value).collect();
        assert!(major_vals.len() >= 3, "expected log10 ticks for [1e-14, 1e-12], got {major_vals:?}");
        assert!((major_vals[0] - 1e-14).abs() < 1e-26 && (major_vals[major_vals.len() - 1] - 1e-12).abs() < 1e-24);

        // 2. Non-positive lower log bound repairs relative to `hi` (never hardcoded `0.1` that inverts `[0, 0.05]` or `[0, 1e-12]`).
        let mut w_tiny_log = Vec::new();
        let (lo_t, hi_t) = resolve_exact_domain_with_warnings(&log_axis, 0.0, 1e-12, &mut w_tiny_log);
        assert!(lo_t > 0.0 && lo_t < hi_t && (hi_t - 1e-12).abs() < 1e-26, "got [{lo_t:e}, {hi_t:e}]");
        let (lo_s, hi_s) = resolve_exact_domain_with_warnings(&log_axis, 0.0, 0.05, &mut w_tiny_log);
        assert!(lo_s > 0.0 && lo_s < hi_s && (hi_s - 0.05).abs() < 1e-12, "got [{lo_s:e}, {hi_s:e}]");

        // 3. Single-sided explicit bounds extend non-degenerately, while two-sided reversed explicit bounds stay preserved.
        let mut lin_one_lo = AxisSpec::linear("X");
        lin_one_lo.segments[0].min = Some(100.0);
        let mut w_one = Vec::new();
        let (ol_lo, ol_hi) = resolve_exact_domain_with_warnings(&lin_one_lo, 1.0, 5.0, &mut w_one);
        assert!(ol_lo == 100.0 && ol_hi > ol_lo, "single-sided min=100 must extend max > 100, got [{ol_lo}, {ol_hi}]");
        let (sl_lo, sl_hi) = resolve_sample_segment_domain(&lin_one_lo.segments[0], &[1.0, 5.0], false, 0.0, &mut w_one);
        assert!(sl_lo == 100.0 && sl_hi > sl_lo, "sample single-sided min=100 must extend max > 100, got [{sl_lo}, {sl_hi}]");

        log_axis.segments[0].min = None;
        log_axis.segments[0].max = Some(1.0);
        let (lm_lo, lm_hi) = resolve_sample_segment_domain(&log_axis.segments[0], &[10.0, 100.0], false, 0.0, &mut w_one);
        assert!(lm_lo > 0.0 && lm_lo < 1.0 && (lm_hi - 1.0).abs() < 1e-12, "single-sided log max=1 must drop lo < 1, got [{lm_lo}, {lm_hi}]");

        let mut rev_lin = AxisSpec::linear("RevLin");
        rev_lin.segments[0].min = Some(100.0);
        rev_lin.segments[0].max = Some(0.0);
        assert_eq!(resolve_exact_domain_with_warnings(&rev_lin, 10.0, 50.0, &mut w_one), (100.0, 0.0));

        let mut rev_log = make_log_axis("RevLog");
        rev_log.segments[0].min = Some(100.0);
        rev_log.segments[0].max = Some(1.0);
        assert_eq!(resolve_exact_domain_with_warnings(&rev_log, 2.0, 50.0, &mut w_one), (100.0, 1.0));

        // 4. Extreme opposite-sign linear range `[-1e308, 1e308]` maps, unmaps, resolves, and ticks without `f64` overflow.
        let extreme_lin = AxisSpec::linear("Extreme");
        let mut w_ext = Vec::new();
        let (ex_lo, ex_hi) = resolve_exact_domain_with_warnings(&extreme_lin, -1e308, 1e308, &mut w_ext);
        assert!(ex_lo.is_finite() && ex_hi.is_finite() && ex_lo <= -1e308 && ex_hi >= 1e308);
        let (exs_lo, exs_hi) = resolve_sample_segment_domain(&extreme_lin.segments[0], &[-1e308, 1e308], false, 0.0, &mut w_ext);
        assert!(exs_lo.is_finite() && exs_hi.is_finite() && exs_lo <= -1e308 && exs_hi >= 1e308);

        let ex_map = AxisMapping { min: -1e308, max: 1e308, scale: AxisScale::Linear };
        let px_mid = ex_map.map_value(0.0, 0.0, 200.0).expect("map 0 on [-1e308, 1e308]");
        assert!((px_mid - 100.0).abs() < 1e-9, "px_mid={px_mid}");
        let px_lo = ex_map.map_value(-1e308, 0.0, 200.0).expect("map -1e308");
        let px_hi = ex_map.map_value(1e308, 0.0, 200.0).expect("map +1e308");
        assert!((px_lo - 0.0).abs() < 1e-9 && (px_hi - 200.0).abs() < 1e-9);
        let un_q1 = ex_map.unmap_coord(50.0, 0.0, 200.0).expect("unmap quarter coord");
        assert!((un_q1 - (-5e307)).abs() / 5e307 < 1e-9, "un_q1={un_q1:e}");

        let (ext_ticks, ext_step, _) = compute_safe_linear_ticks(-1e308, 1e308, None, 6, false, &mut w_ext);
        assert!(ext_step.is_finite() && ext_step > 0.0 && ext_ticks.len() >= 2);
        assert!(ext_ticks.iter().all(|v| v.is_finite()));
        assert!(ext_ticks.iter().any(|&v| v < 0.0) && ext_ticks.iter().any(|&v| v > 0.0));
    }

    #[test]
    fn resolved_segment_map_clamped_clamps_positive_infinity_to_upper_bound() {
        let make_seg = |scale: AxisScale, domain_min: f64, domain_max: f64| ResolvedSegment {
            segment_index: 0,
            domain_min,
            domain_max,
            scale,
            length_fraction: 1.0,
            span_start_pt: 20.0,
            span_end_pt: 220.0,
            major_tick_interval: None,
            minor_ticks_per_interval: 0,
            auto_log_minor_ticks: false,
            zero_dose_anchor: false,
            legacy_v1_axis_mode: false,
        };

        // Ascending Linear, Log10, and Reciprocal: +inf -> span_end_pt, -inf/NaN -> span_start_pt.
        for (scale, d_lo, d_hi) in [(AxisScale::Linear, 0.0, 100.0), (AxisScale::Log10, 1.0, 1_000.0), (AxisScale::Reciprocal, 1.0, 10.0)] {
            let seg = make_seg(scale, d_lo, d_hi);
            assert_eq!(seg.map_clamped(f64::INFINITY), (220.0, true), "scale={scale:?} +inf");
            assert_eq!(seg.map_clamped(f64::NEG_INFINITY), (20.0, true), "scale={scale:?} -inf");
            assert_eq!(seg.map_clamped(f64::NAN), (20.0, true), "scale={scale:?} NaN");
        }

        // Descending Linear and Reciprocal: +inf -> numeric max (span_start_pt), -inf/NaN -> numeric min (span_end_pt).
        for (scale, d_lo, d_hi) in [(AxisScale::Linear, 100.0, 0.0), (AxisScale::Reciprocal, 10.0, 1.0)] {
            let seg = make_seg(scale, d_lo, d_hi);
            assert_eq!(seg.map_clamped(f64::INFINITY), (20.0, true), "desc scale={scale:?} +inf");
            assert_eq!(seg.map_clamped(f64::NEG_INFINITY), (220.0, true), "desc scale={scale:?} -inf");
            assert_eq!(seg.map_clamped(f64::NAN), (220.0, true), "desc scale={scale:?} NaN");
        }
    }

    #[test]
    fn wrap_plain_lines_bounds_single_words_and_overflow_lines() {
        let typo = curvebook_text::ExportTypography::bundled_only();
        let max_w = 48.0;
        let single = super::wrap_plain_lines_bounded("SuperLongUnbreakableCompoundName123456", max_w, 3, 8.0, typo);
        assert_eq!(single.len(), 1);
        let single_w = curvebook_text::measure_text_pt_with_typography(&curvebook_text::RichText::plain(&single[0]), 8.0, typo, None).width_pt;
        assert!(single_w <= max_w + 0.5, "single overlong word must be ellipsized within {max_w} pt, got {single_w}");

        let many = super::wrap_plain_lines_bounded(
            "alpha beta gamma delta epsilon zeta eta theta iota kappa lambda mu nu xi omicron pi",
            max_w,
            3,
            8.0,
            typo,
        );
        assert!(many.len() <= 3, "line count capped at 3, got {}", many.len());
        for line in &many {
            let w = curvebook_text::measure_text_pt_with_typography(&curvebook_text::RichText::plain(line), 8.0, typo, None).width_pt;
            assert!(w <= max_w + 0.5, "wrapped line '{line}' ({w} pt) exceeded {max_w} pt");
        }
    }

    #[test]
    fn bubble_guide_and_repelled_labels_respect_tight_bounds() {
        let scale = super::BubbleSizeScale::from_values([Some(1.0), Some(100.0), Some(-50.0), Some(0.0), None], 3.0, 12.0);
        let mut sc = crate::scene::ChartScene::new("b", "Bubble", 140.0, 90.0, Some(super::Rgba8::WHITE));
        let rect = crate::scene::RectPt::new(80.0, 20.0, 58.0, 45.0);
        super::draw_bubble_size_guide(&mut sc, &scale, "Very Long Bubble Size Title", rect, &crate::figure_style::UNIFIED_V1_STYLE);
        assert!(sc.primitives.iter().any(|p| matches!(p, crate::scene::ScenePrimitive::PushClip { .. })));
        for p in &sc.primitives {
            if let crate::scene::ScenePrimitive::Text(t) = p {
                assert!(t.anchor_pt.y <= rect.bottom() + 1.0 && t.anchor_pt.x <= sc.width_pt, "bubble guide text escaped rect: {:?}", t.anchor_pt);
            }
        }

        let narrow_plot = crate::scene::RectPt::new(10.0, 10.0, 8.0, 8.0);
        let inputs = vec![super::label_layout::RepelLabelInput {
            anchor_pt: crate::scene::PointPt::new(14.0, 14.0),
            width_pt: 40.0,
            height_pt: 12.0,
            priority: 1.0,
        }];
        let placed = super::label_layout::place_repelled_labels(narrow_plot, &inputs, &[], super::label_layout::LabelRepelConfig::default());
        assert_eq!(placed.len(), 1);
        let pt = placed[0].text_anchor_pt;
        assert!(pt.x >= narrow_plot.x && pt.x <= narrow_plot.right() && pt.y >= narrow_plot.y && pt.y <= narrow_plot.bottom());
    }

    #[test]
    fn fit_summary_scales_on_zero_width_and_clamps_all_placements_to_canvas() {
        let mut sc = crate::scene::ChartScene::new("fs", "Fit", 180.0, 110.0, Some(super::Rgba8::WHITE));
        sc.plot_rect_pt = crate::scene::RectPt::new(40.0, 20.0, 130.0, 70.0);
        let entries = vec![crate::fit_summary::FitSummaryEntry {
            series_label: String::from("Series Alpha\nLine Two"),
            equation_label: String::from("4PL"),
            color: super::Rgba8::BLACK,
            metrics: vec![crate::fit_summary::FitSummaryMetric { label: String::from("IC50"), formatted_value: String::from("12.34 nM") }],
            converged: true,
            ambiguous: false,
            imported_label: None,
        }];
        for placement in [
            crate::fit_summary::FitSummaryPlacement::AdjacentRight,
            crate::fit_summary::FitSummaryPlacement::AutoInset,
            crate::fit_summary::FitSummaryPlacement::AdjacentPreferred,
            crate::fit_summary::FitSummaryPlacement::Explicit(crate::scene::PointPt::new(500.0, 500.0)),
        ] {
            let spec = crate::fit_summary::FitSummarySpec { enabled: true, placement, ..Default::default() };
            let eval = crate::fit_summary::evaluate_fit_summary_placement(&sc, &entries, &[], None, 20.0, &spec).expect("fit summary evaluation");
            let b = eval.chosen.bounds_pt;
            assert!(
                b.x >= 0.0 && b.y >= 0.0 && b.right() <= sc.width_pt + 1e-6 && b.bottom() <= sc.height_pt + 1e-6,
                "placement {placement:?} escaped canvas: {b:?}"
            );
        }
    }

    #[test]
    fn rect_is_finite_nonneg_rejects_nonfinite_and_negative_dims() {
        use crate::scene::RectPt;

        assert!(super::annotations::rect_is_finite_nonneg(RectPt { x: 0.0, y: 0.0, width: 0.0, height: 0.0 }));
        assert!(super::annotations::rect_is_finite_nonneg(RectPt { x: -10.0, y: 5.0, width: 20.0, height: 12.0 }));
        assert!(!super::annotations::rect_is_finite_nonneg(RectPt { x: f64::NAN, y: 0.0, width: 10.0, height: 10.0 }));
        assert!(!super::annotations::rect_is_finite_nonneg(RectPt { x: 0.0, y: f64::INFINITY, width: 10.0, height: 10.0 }));
        assert!(!super::annotations::rect_is_finite_nonneg(RectPt { x: 0.0, y: 0.0, width: f64::NEG_INFINITY, height: 10.0 }));
        assert!(!super::annotations::rect_is_finite_nonneg(RectPt { x: 0.0, y: 0.0, width: 10.0, height: f64::NAN }));
        assert!(!super::annotations::rect_is_finite_nonneg(RectPt { x: 0.0, y: 0.0, width: -1.0, height: 10.0 }));
        assert!(!super::annotations::rect_is_finite_nonneg(RectPt { x: 0.0, y: 0.0, width: 10.0, height: -0.5 }));
    }

    #[test]
    fn wrap_plain_lines_bounded_wraps_and_ellipsizes_within_width() {
        let typo = curvebook_text::ExportTypography::bundled_only();
        let short = super::wrap_plain_lines_bounded("Alpha", 200.0, 2, 10.0, typo);
        assert_eq!(short, vec![String::from("Alpha")]);

        let unclipped = super::wrap_plain_lines_bounded("Alpha Beta", 0.0, 2, 10.0, typo);
        assert_eq!(unclipped, vec![String::from("Alpha Beta")]);

        let wrapped = super::wrap_plain_lines_bounded("Alpha Beta Gamma Delta Epsilon", 55.0, 2, 10.0, typo);
        assert_eq!(wrapped.len(), 2, "expected 2 wrapped lines, got {wrapped:?}");
        assert!(wrapped[0].starts_with("Alpha"));
        assert!(wrapped[1].ends_with('\u{2026}'), "expected ellipsis on overflow line: {wrapped:?}");
        for line in &wrapped {
            let w = curvebook_text::measure_text_pt_with_typography(&curvebook_text::RichText::plain(line), 10.0, typo, None).width_pt;
            assert!(w <= 55.0 + 1e-6, "line '{line}' exceeded width 55.0: {w}");
        }

        // an overlong non-first word must never remain in `cur` to produce mid-line `…` or `……`.
        let overlong = super::wrap_plain_lines_bounded("Hi SuperLongUnbreakableIdentifierXYZ a b", 48.0, 3, 10.0, typo);
        for line in &overlong {
            assert!(!line.contains("\u{2026}\u{2026}"), "double ellipsis in line: {overlong:?}");
            if let Some(pos) = line.find('\u{2026}') {
                assert_eq!(pos + '\u{2026}'.len_utf8(), line.len(), "mid-line ellipsis in '{line}': {overlong:?}");
            }
        }

        // shared truncator guards non-finite and non-positive max_w cleanly.
        assert_eq!(super::truncate_plain_to_width_pt("Hello", f64::NAN, 10.0, typo), "Hello");
        assert_eq!(super::truncate_plain_to_width_pt("Hello", 0.0, 10.0, typo), "Hello");
        let bold_trunc = super::truncate_plain_to_width_pt_with_weight("VeryLongBoldHeaderLabel", 35.0, 10.0, curvebook_text::SpanWeight::Bold, typo);
        assert!(bold_trunc.ends_with('\u{2026}'));
    }

    #[test]
    fn symlog_explicit_interval_warns_below_half_and_honors_minor_and_decade_caps() {
        use curvebook_doc::{AxisSegment, AxisSpec};
        use curvebook_math::AxisScale;

        let mut spec = AxisSpec::linear("Y");
        spec.segments = vec![AxisSegment {
            scale: AxisScale::Symlog10 { linthresh: 1.0 },
            min: Some(-100.0),
            max: Some(100.0),
            major_tick_interval: Some(0.2),
            auto_log_minor_ticks: true,
            ..AxisSegment::default()
        }];
        let axis = super::ResolvedAxis::resolve_from_samples(
            &spec,
            super::AxisOrientation::Vertical,
            (200.0, 20.0),
            &[-100.0, 100.0],
            false,
            0.0,
            &mut Vec::new(),
        );
        let mut warnings = Vec::new();
        let (majors, _) = super::compute_segment_tick_values(&axis.segments[0], Some(6), true, &mut warnings);
        assert!(majors.len() >= 2);
        assert!(
            warnings.iter().any(|w| w.code == "major_tick_interval_ignored"),
            "fractional interval < 0.5 must emit major_tick_interval_ignored: {warnings:?}"
        );

        // explicit interval 1.0 honors seg.auto_log_minor_ticks = false, rejects Asinh log10 minors, and caps > 12 decades.
        spec.segments[0].major_tick_interval = Some(1.0);
        spec.segments[0].auto_log_minor_ticks = false;
        spec.segments[0].minor_ticks_per_interval = 0;
        let axis_no_minor = super::ResolvedAxis::resolve_from_samples(
            &spec,
            super::AxisOrientation::Vertical,
            (200.0, 20.0),
            &[-100.0, 100.0],
            false,
            0.0,
            &mut Vec::new(),
        );
        let (_, minors_disabled) = super::compute_segment_tick_values(&axis_no_minor.segments[0], Some(6), true, &mut Vec::new());
        assert!(minors_disabled.is_empty(), "seg.auto_log_minor_ticks = false must suppress explicit-interval minors: {minors_disabled:?}");

        spec.segments[0].scale = AxisScale::Asinh { scale: 1.0 };
        spec.segments[0].minor_ticks_per_interval = 4;
        let axis_asinh = super::ResolvedAxis::resolve_from_samples(
            &spec,
            super::AxisOrientation::Vertical,
            (200.0, 20.0),
            &[-100.0, 100.0],
            false,
            0.0,
            &mut Vec::new(),
        );
        let (_, minors_asinh) = super::compute_segment_tick_values(&axis_asinh.segments[0], Some(6), true, &mut Vec::new());
        assert!(minors_asinh.is_empty(), "Asinh must not emit log10 decade minors: {minors_asinh:?}");

        spec.segments[0].scale = AxisScale::Symlog10 { linthresh: 1.0 };
        spec.segments[0].min = Some(1.0);
        spec.segments[0].max = Some(1e20);
        spec.segments[0].auto_log_minor_ticks = true;
        let axis_wide = super::ResolvedAxis::resolve_from_samples(
            &spec,
            super::AxisOrientation::Vertical,
            (200.0, 20.0),
            &[1.0, 1e20],
            false,
            0.0,
            &mut Vec::new(),
        );
        let (_, minors_wide) = super::compute_segment_tick_values(&axis_wide.segments[0], Some(6), true, &mut Vec::new());
        assert!(minors_wide.is_empty(), "wide > 12 decade span must suppress minors: {minors_wide:?}");
    }

    #[test]
    fn mixed_scale_broken_axis_classifies_rejections_and_reciprocal_avoids_underflow_overflow() {
        use curvebook_doc::{AxisSegment, AxisSpec};
        use curvebook_math::AxisScale;

        // Log10 segment + Linear segment should classify -5.0 as out_of_segment_skipped, not non_positive_on_log_axis.
        let mut spec = AxisSpec::linear("Y");
        spec.segments = vec![
            AxisSegment { scale: AxisScale::Log10, min: Some(1.0), max: Some(10.0), length_share: 0.5, ..AxisSegment::default() },
            AxisSegment { scale: AxisScale::Linear, min: Some(100.0), max: Some(200.0), length_share: 0.5, ..AxisSegment::default() },
        ];
        let axis = super::ResolvedAxis::resolve_from_samples(
            &spec,
            super::AxisOrientation::Vertical,
            (200.0, 20.0),
            &[2.0, 150.0],
            false,
            0.0,
            &mut Vec::new(),
        );
        let mut diag = super::ScaleDiagnostics::default();
        assert!(axis.map_value_tracked(-5.0, &mut diag).is_none());
        assert_eq!(diag.non_positive_log_skipped, 0, "mixed Log10+Linear axis must not misclassify -5.0 as log rejection");
        assert_eq!(diag.out_of_segment_skipped, 1);

        // Reciprocal tiny same-sign values (< 1e-154) and extreme near-f64::MAX values stay valid.
        let mut rec_small = AxisSpec::linear("Y");
        rec_small.segments = vec![AxisSegment { scale: AxisScale::Reciprocal, min: Some(1e-200), max: None, ..AxisSegment::default() }];
        let ax_small = super::ResolvedAxis::resolve_from_samples(
            &rec_small,
            super::AxisOrientation::Vertical,
            (200.0, 20.0),
            &[1e-200, 2e-200],
            false,
            0.0,
            &mut Vec::new(),
        );
        assert!(ax_small.segments[0].domain_max <= 1e-190, "tiny reciprocal values must not be dropped by underflow: {:?}", ax_small.segments[0]);

        let mut rec_huge = AxisSpec::linear("Y");
        rec_huge.segments = vec![AxisSegment { scale: AxisScale::Reciprocal, min: None, max: None, ..AxisSegment::default() }];
        let ax_huge = super::ResolvedAxis::resolve_from_samples(
            &rec_huge,
            super::AxisOrientation::Vertical,
            (200.0, 20.0),
            &[1e308, 1.5e308],
            false,
            0.0,
            &mut Vec::new(),
        );
        assert!(
            ax_huge.segments[0].domain_max.is_finite() && ax_huge.segments[0].domain_max >= 1e308,
            "huge reciprocal domain overflowed: {:?}",
            ax_huge.segments[0]
        );
    }

    #[test]
    fn bottom_legend_preserves_rich_markup_and_log10_colorbar_parses_ticks_and_title() {
        use curvebook_doc::{ColorScale, LegendSpec, ProjectDocument};
        use curvebook_palette::{ColorRamp, ColormapId, Rgba8};
        use curvebook_text::{ExportTypography, SpanScript, SpanSlope};

        let typo = ExportTypography::bundled_only();
        let doc = ProjectDocument::default();
        let mut scene = crate::scene::ChartScene::new("leg-rich", "Legend", 220.0, 180.0, Some(Rgba8::WHITE));
        scene.plot_rect_pt = crate::scene::RectPt::new(35.0, 20.0, 175.0, 90.0);
        let entries = vec![
            super::LegendEntry::line(String::from("10^{-6} M compound"), Rgba8::rgb(0, 114, 178), curvebook_palette::LineDashStyle::Solid),
            super::LegendEntry::line(String::from("<i>E. coli</i> K-12 strain"), Rgba8::rgb(213, 94, 0), curvebook_palette::LineDashStyle::Solid),
        ];
        let legend = LegendSpec { visible: true, bordered: true, position_pt: None, reverse_order: false, ..LegendSpec::default() };
        let placement = super::LegendPlacement { outside_right: true, ..Default::default() };
        let rect = super::render_legend_with_placement(&legend, &entries, &doc, None, placement, &mut scene, typo);
        assert!(rect.is_some());
        let has_sup = scene
            .primitives
            .iter()
            .any(|p| matches!(p, crate::scene::ScenePrimitive::Text(t) if t.rich.spans.iter().any(|s| s.script == SpanScript::Superscript)));
        let has_italic = scene
            .primitives
            .iter()
            .any(|p| matches!(p, crate::scene::ScenePrimitive::Text(t) if t.rich.spans.iter().any(|s| s.slope == SpanSlope::Italic)));
        assert!(has_sup && has_italic, "bottom multi-column legend must preserve superscript and italic RichText spans");

        // Log10 colorbar parses TeX tick superscripts and non-HTML TeX titles.
        let mut cb_scene = crate::scene::ChartScene::new("cb-log", "CB", 240.0, 200.0, Some(Rgba8::WHITE));
        let style = crate::UNIFIED_V1_STYLE;
        let spec = super::ContinuousColorSpec {
            ramp: ColorRamp::Named { id: ColormapId::Viridis, reversed: false },
            dom_lo: 1e-6,
            dom_hi: 1e6,
            scale: ColorScale::Log10,
            color_bins: None,
            lowclip: None,
            highclip: None,
            nan_color: None,
            center: None,
        };
        super::colorbar::draw_colorbar(&mut cb_scene, &spec, "Conc (10^{-6} M)", crate::scene::RectPt::new(170.0, 25.0, 12.0, 140.0), &style);
        let cb_texts: Vec<_> =
            cb_scene.primitives.iter().filter_map(|p| if let crate::scene::ScenePrimitive::Text(t) = p { Some(t) } else { None }).collect();
        assert!(!cb_texts.iter().any(|t| t.rich.plain_text().contains("^{")), "raw TeX braces leaked into colorbar: {cb_texts:?}");
        assert!(
            cb_texts.iter().any(|t| t.rich.plain_text().contains("Conc") && t.rich.spans.iter().any(|s| s.script == SpanScript::Superscript)),
            "colorbar TeX title must parse superscripts"
        );
        assert!(
            cb_texts.iter().any(|t| !t.rich.plain_text().contains("Conc") && t.rich.spans.iter().any(|s| s.script == SpanScript::Superscript)),
            "log10 colorbar ticks must emit parsed superscript spans"
        );
    }
}
