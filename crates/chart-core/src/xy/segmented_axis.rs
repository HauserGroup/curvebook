//! Multi-segment axis layout, margin estimation, and preview tick helpers shared across XY and cartesian charts.

use curvebook_doc::{AxisSpec, BreakOrnament, DataSheet, GraphSheet, ProjectDocument, SheetId, TickDirection, TickLabelFormat};
use curvebook_math::AxisScale;
use curvebook_palette::{LineDashStyle, Rgba8};
use curvebook_text::{ExportTypography, LocaleNumberPolicy, RichText, parse_markup};

use crate::scales::{
    AdditionalTicksFormatCtx, AxisOrientation, ResolvedAdditionalTick, ResolvedAxis, SegmentIntervalPt, active_segment_scientific_multiplier_exp,
    compute_additional_ticks_for_segments, compute_segment_major_ticks_with_multiplier,
};
use crate::scene::{ChartScene, ChartWarning, LineCap, LineJoin, RectPt, StrokePaint};

/// Complete multi-segment horizontal or vertical axis layout backed by `scales::ResolvedAxis`.
#[doc(hidden)]
#[derive(Debug, Clone)]
pub struct SegmentedAxis {
    pub resolved: ResolvedAxis,
    pub break_ornament: BreakOrnament,
    pub tick_format: TickLabelFormat,
    pub tick_angle_deg: f64,
    pub tick_direction: TickDirection,
    pub show_tick_labels: bool,
    pub stroke_width_pt: f64,
    pub warnings: Vec<ChartWarning>,
}

impl std::ops::Deref for SegmentedAxis {
    type Target = ResolvedAxis;

    fn deref(&self) -> &Self::Target {
        &self.resolved
    }
}

impl SegmentedAxis {
    fn from_resolved(spec: &AxisSpec, resolved: ResolvedAxis, warnings: Vec<ChartWarning>) -> Self {
        Self {
            resolved,
            break_ornament: spec.break_ornament,
            tick_format: spec.tick_format,
            tick_angle_deg: spec.tick_angle_deg,
            tick_direction: spec.tick_direction,
            show_tick_labels: spec.show_tick_labels,
            stroke_width_pt: if spec.stroke_width_pt > 0.0 { spec.stroke_width_pt } else { 1.0 },
            warnings,
        }
    }

    #[doc(hidden)]
    pub fn build_with_legacy_v1_mode(
        spec: &AxisSpec,
        orientation: AxisOrientation,
        span_pt: (f64, f64),
        data_values: &[f64],
        include_zero_if_linear: bool,
        top_headroom_frac: f64,
        legacy_v1_axis_mode: bool,
    ) -> Self {
        let mut warnings = Vec::new();
        let resolved = ResolvedAxis::resolve_from_samples_with_policy(
            spec,
            orientation,
            span_pt,
            data_values,
            crate::scales::SampleAxisPolicy { include_zero_if_linear, top_headroom_frac, legacy_v1_axis_mode },
            &mut warnings,
        );
        Self::from_resolved(spec, resolved, warnings)
    }

    #[cfg(test)]
    pub(crate) fn build_exact(spec: &AxisSpec, orientation: AxisOrientation, span_start: f64, span_end: f64, exact_bounds: (f64, f64)) -> Self {
        Self::build_exact_with_legacy_v1_mode(spec, orientation, span_start, span_end, exact_bounds, false)
    }

    #[doc(hidden)]
    pub fn build_exact_with_legacy_v1_mode(
        spec: &AxisSpec,
        orientation: AxisOrientation,
        span_start: f64,
        span_end: f64,
        exact_bounds: (f64, f64),
        legacy_v1_axis_mode: bool,
    ) -> Self {
        let mut warnings = Vec::new();
        let resolved = ResolvedAxis::resolve_exact_with_legacy_v1_mode(
            spec,
            orientation,
            (span_start, span_end),
            exact_bounds,
            legacy_v1_axis_mode,
            &mut warnings,
        );
        Self::from_resolved(spec, resolved, warnings)
    }

    #[doc(hidden)]
    pub fn preview_tick_labels(&self, policy: &LocaleNumberPolicy, typography: &ExportTypography) -> Vec<String> {
        self.preview_tick_labels_with_multiplier(policy, false, typography)
    }

    pub(crate) fn preview_tick_labels_with_multiplier(
        &self,
        policy: &LocaleNumberPolicy,
        allow_multiplier: bool,
        typography: &ExportTypography,
    ) -> Vec<String> {
        if !self.show_tick_labels {
            return Vec::new();
        }
        let mut dummy = Vec::new();
        let mut out = Vec::new();
        let is_horizontal = self.resolved.orientation == AxisOrientation::Horizontal;
        let allow_seg_mult = allow_multiplier && self.resolved.segments.len() == 1;
        for seg in &self.resolved.segments {
            let label_spec = crate::scales::SegmentTickLabelSpec {
                is_horizontal,
                tick_angle_deg: self.tick_angle_deg,
                tick_format: self.tick_format,
                policy,
                auto_log_minor_ticks: false,
            };
            let (majors, _, _) = compute_segment_major_ticks_with_multiplier(seg, &label_spec, allow_seg_mult, &mut dummy, typography);
            for (_, _, rich) in majors {
                out.push(rich.plain_text());
            }
        }
        out
    }

    #[doc(hidden)]
    pub fn map_value(&self, value: f64) -> Option<(usize, f64)> {
        self.resolved.map_strict_value(value)
    }

    #[doc(hidden)]
    pub fn map_clamped_to_nearest(&self, value: f64) -> (usize, f64, bool) {
        self.resolved.map_clamped_to_nearest(value)
    }
}

/// Shared bar-baseline resolver used by column/grouped, XY bar, and categorical summary renderers.
///
/// Delegates to [`resolve_quantity_baseline`] with `declared_ratio = false` for backward compatibility.
#[doc(hidden)]
#[must_use]
pub fn resolve_bar_baseline(axis: &SegmentedAxis) -> f64 {
    resolve_quantity_baseline(axis, false)
}

/// Shared quantity-baseline resolver for magnitude bars and default-anchored area fills (`R38.10`, `VPD4`).
///
/// - Amounts (`declared_ratio == false`) prefer `0.0`; explicitly declared ratios
///   (`declared_ratio == true`, from `StudyNormalizationBasis::Reference` or `Denominator`) prefer `1.0`.
/// - On linear/symlog axes containing the preferred anchor, returns that anchor.
/// - On log-like axes, returns `1.0` for declared ratios when any segment contains `1.0`, or the
///   lowest positive segment floor for amounts (preserving existing geometry).
/// - When manual bounds exclude the preferred anchor (e.g. `[10, 60]` or `[2, 10]`), returns the
///   finite segment boundary closest to that anchor without altering the author's chosen limits.
#[doc(hidden)]
#[must_use]
pub fn resolve_quantity_baseline(axis: &SegmentedAxis, declared_ratio: bool) -> f64 {
    let anchor = if declared_ratio { 1.0 } else { 0.0 };
    let Some(first) = axis.segments.first() else {
        return anchor;
    };
    let contains_anchor = axis.segments.iter().any(|s| {
        let lo = s.domain_min.min(s.domain_max);
        let hi = s.domain_min.max(s.domain_max);
        lo <= anchor && hi >= anchor
    });
    if axis.segments.iter().any(|s| crate::xy::is_log_like(s.scale)) {
        if declared_ratio && contains_anchor {
            return 1.0;
        }
        if !declared_ratio {
            return first.domain_min.min(first.domain_max);
        }
    } else if contains_anchor {
        return anchor;
    }
    let mut best = first.domain_min;
    let mut best_dist = (best - anchor).abs();
    for seg in &axis.segments {
        for cand in [seg.domain_min, seg.domain_max] {
            if cand.is_finite() {
                let dist = (cand - anchor).abs();
                if dist < best_dist {
                    best = cand;
                    best_dist = dist;
                }
            }
        }
    }
    best
}

/// Returns the expected quantity baseline (`0.0` for amounts, `1.0` for declared ratios) when
/// `axis` hides it, or `None` when the axis faithfully shows the baseline (`R38.10`, `VPD4`).
#[doc(hidden)]
#[must_use]
pub fn hidden_bar_baseline(axis: &SegmentedAxis, declared_ratio: bool) -> Option<f64> {
    if axis.segments.is_empty() {
        return None;
    }
    let anchor = if declared_ratio { 1.0 } else { 0.0 };
    let contains_anchor = axis.segments.iter().any(|s| {
        let lo = s.domain_min.min(s.domain_max);
        let hi = s.domain_min.max(s.domain_max);
        lo <= anchor && hi >= anchor
    });
    if axis.segments.iter().any(|s| crate::xy::is_log_like(s.scale)) {
        return if !declared_ratio { Some(0.0) } else { (!contains_anchor).then_some(1.0) };
    }
    (!contains_anchor).then_some(anchor)
}

/// Return `true` when `sheet_id` resolves to a [`DataSheet`] declaring ratio/relative normalization.
#[doc(hidden)]
#[must_use]
pub fn sheet_declares_ratio(doc: &ProjectDocument, sheet_id: &SheetId) -> bool {
    resolve_data_sheet(doc, sheet_id).and_then(|ds| ds.study_design.as_ref()).is_some_and(curvebook_doc::StudyDeclaration::is_declared_ratio)
}

impl SegmentedAxis {
    /// Spans of a magnitude bar drawn from `base` to `tip`.
    ///
    /// Leaves out a segment that the bar only touches at its baseline: the bar has no length there,
    /// and a hairline would show a value from the other side of the baseline as a bar of height zero.
    #[doc(hidden)]
    #[must_use]
    pub fn bar_spans(&self, base: f64, tip: f64) -> Vec<SegmentIntervalPt> {
        let mut spans = self.resolved.map_interval(base, tip);
        spans.retain(|span| {
            (span.end_pt - span.start_pt).abs() > 1e-6
                || base == tip
                || self
                    .resolved
                    .segments
                    .iter()
                    .find(|s| s.segment_index == span.segment_index)
                    .is_some_and(|s| (s.domain_min.min(s.domain_max)..=s.domain_min.max(s.domain_max)).contains(&tip))
        });
        spans
    }
}

/// Resolve a `DataSheet` from either top-level `data_sheets` or an analyzable `ResultSheet`.
pub(crate) fn resolve_data_sheet<'a>(doc: &'a ProjectDocument, id: &SheetId) -> Option<&'a DataSheet> {
    crate::resolve_data_sheet(doc, id)
}

/// Resolve inline `{{info:...}}` and `{{result:...}}` template hooks and parse markup into `RichText`.
#[doc(hidden)]
pub fn expand_doc_text(raw: &str, doc: &ProjectDocument, primary_info_id: Option<&SheetId>) -> RichText {
    let expanded = crate::scales::resolve_template_hooks_with_info(raw, doc, primary_info_id);
    parse_markup(&expanded)
}

#[doc(hidden)]
pub fn primary_info_sheet_id<'a>(doc: &'a ProjectDocument, primary_data_id: &SheetId) -> Option<&'a SheetId> {
    doc.paired_info_sheet_id(primary_data_id)
}

/// Estimate `(bottom_pt, top_pt)` vertical span of the XY plot area before `plot_rect_pt` is finalized.
pub(crate) fn estimate_y_preview_span(graph: &GraphSheet, scene: &ChartScene, top_bracket_extra_pt: f64) -> (f64, f64) {
    let h = scene.height_pt;
    let top_base: f64 = if graph.spec.title.trim().is_empty() { 18.0 } else { 32.0 } + top_bracket_extra_pt.max(0.0);
    let rot_extra: f64 = if graph.spec.x_axis.tick_angle_deg.abs() > 15.0 { 16.0 } else { 0.0 };
    let bottom_base: f64 = if graph.spec.x_axis.title.trim().is_empty() { 28.0 } else { 44.0 } + rot_extra;
    let top = top_base.min(h * 0.42);
    let bottom = bottom_base.min(h * 0.30);
    let plot_h = (h - top - bottom).max(24.0);
    (top + plot_h, top)
}

/// Collect formatted preview labels (including any additional ticks) for `y_axis`.
pub(crate) fn preview_y_ticks_for_axis(
    graph: &GraphSheet,
    doc: &ProjectDocument,
    y_axis: &SegmentedAxis,
    typography: &ExportTypography,
) -> Vec<(f64, String)> {
    let policy = LocaleNumberPolicy::default();
    let legacy_v1 = matches!(graph.spec.figure_style.profile, curvebook_doc::FigureStyleProfile::LegacyV1);
    let mut labels = y_axis.preview_tick_labels_with_multiplier(&policy, !legacy_v1, typography);
    if !graph.spec.y_axis.additional_ticks.is_empty() {
        let add = resolve_segmented_additional_ticks(y_axis, &graph.spec.y_axis, &policy, doc, Some(&graph.spec.primary_source_sheet_id), !legacy_v1);
        for t in add {
            if let Some(rich) = t.label {
                labels.push(rich.plain_text());
            }
        }
    }
    labels.into_iter().enumerate().map(|(i, s)| (i as f64, s)).collect()
}

/// Dynamic margin configuration for [`configure_plot_rect_for_y_ticks`].
#[derive(Clone, Copy, Default)]
pub(crate) struct YTickMarginLayout<'a> {
    pub has_y2: bool,
    pub top_bracket_extra_pt: f64,
    pub extra_bottom_pt: f64,
    pub min_left_pt: f64,
    pub legend_reserve: Option<crate::scales::AutoLegendReserve>,
    pub fit_summary_w_pt: Option<f64>,
    pub y_ticks: &'a [(f64, String)],
}

/// Configure `scene.plot_rect_pt` with dynamic margins for right-gutter or bottom-band legends,
/// adjacent fit summary tables, and formatted Y tick label / Y axis title widths.
pub(crate) fn configure_plot_rect_for_y_ticks(
    graph: &GraphSheet,
    doc: Option<&ProjectDocument>,
    scene: &mut ChartScene,
    layout: &YTickMarginLayout<'_>,
    typography: &ExportTypography,
) {
    let YTickMarginLayout { has_y2, top_bracket_extra_pt, extra_bottom_pt, min_left_pt, legend_reserve, fit_summary_w_pt, y_ticks } = *layout;
    let w = scene.width_pt;
    let h = scene.height_pt;
    let has_title = !graph.spec.title.trim().is_empty();
    let has_x_title = !graph.spec.x_axis.title.trim().is_empty();
    let has_y_title = !graph.spec.y_axis.title.trim().is_empty();
    let y2_title_len = graph.spec.y2_axis.as_ref().map_or(0, |a| a.title.trim().len());

    let (right_legend_w, bottom_legend_h) = match legend_reserve {
        Some(crate::scales::AutoLegendReserve::RightGutter(rw)) => (Some(rw), 0.0),
        Some(crate::scales::AutoLegendReserve::BottomBand(bh)) => (None, bh),
        None => (None, 0.0),
    };
    let right_gutter_w = match (right_legend_w, fit_summary_w_pt) {
        (Some(a), Some(b)) => Some(a.max(b)),
        (a, b) => a.or(b),
    };

    let style = crate::cartesian::resolve_style_for_spec(&graph.spec, doc);
    let expanded_y_title = doc.filter(|_| has_y_title).map(|d| {
        let info_id = primary_info_sheet_id(d, &graph.spec.primary_source_sheet_id);
        crate::scales::resolve_template_hooks_with_info(&graph.spec.y_axis.title, d, info_id)
    });
    // The preview already filters ordinary labels. Explicit ticks are painted independently.
    let (measured_left_base, _) =
        crate::cartesian::compute_y_left_margin_pt_with_style(&graph.spec, &style, y_ticks, expanded_y_title.as_deref(), true, false, typography);
    let measured_left = measured_left_base.min(w * 0.48);

    let left_base: f64 = if has_y_title { 56.0 } else { 42.0 };
    let has_right_y2 = has_y2 || y2_title_len > 0;
    let right_base: f64 = match (has_right_y2, right_legend_w, fit_summary_w_pt) {
        (true, Some(lw), Some(fw)) => 48.0 + lw.max(fw) + 12.0,
        (true, Some(lw), None) => 48.0 + lw + 12.0,
        (true, None, Some(fw)) => 48.0 + fw + 10.0,
        (true, None, None) => 56.0,
        (false, Some(lw), Some(fw)) => (lw.max(fw) + 12.0).max(86.0),
        (false, Some(lw), None) => (lw + 12.0).max(86.0),
        (false, None, Some(fw)) => fw + 10.0,
        (false, None, None) => 20.0,
    };
    let title_lines = crate::cartesian::title_line_count(&graph.spec.title);
    let top_base = if has_title { (style.title_pt + 20.0) + (title_lines.saturating_sub(1) as f64) * (style.title_pt * 1.20) } else { 18.0 }
        + top_bracket_extra_pt.max(0.0);
    let rot_extra =
        if extra_bottom_pt > 0.0 { 0.0 } else { crate::cartesian::fallback_rotated_x_tick_extra_pt(graph.spec.x_axis.tick_angle_deg, style.tick_pt) };
    let base_no_title = (19.5 + style.tick_pt).max(28.0);
    let x_title_lines = crate::cartesian::title_line_count(&graph.spec.x_axis.title);
    let title_h = if has_x_title {
        (6.0 + style.axis_title_pt).max(16.0) + (x_title_lines.saturating_sub(1) as f64) * (style.axis_title_pt * 1.20)
    } else {
        0.0
    };
    let x_axis_h = base_no_title + title_h + rot_extra + extra_bottom_pt.max(0.0);

    let layout_ov = crate::scene::active_layout_overrides();
    if let Some(override_rect) = layout_ov.plot_rect_override {
        let cw = if w.is_finite() { w.max(0.0) } else { 0.0 };
        let ch = if h.is_finite() { h.max(0.0) } else { 0.0 };
        scene.plot_rect_pt = RectPt::new(
            override_rect.x.max(0.0).min(cw),
            override_rect.y.max(0.0).min(ch),
            override_rect.width.max(0.0).min((cw - override_rect.x.max(0.0)).max(0.0)),
            override_rect.height.max(0.0).min((ch - override_rect.y.max(0.0)).max(0.0)),
        );
        return;
    }

    let suppression = crate::scene::active_axis_label_suppression();
    let suppress_left_protrusion = layout_ov.use_suppressed_protrusions && suppression.suppress_y_title && suppression.suppress_y_tick_labels;
    let suppress_bottom_protrusion = layout_ov.use_suppressed_protrusions && suppression.suppress_x_title && suppression.suppress_x_tick_labels;

    let mut left = measured_left.max(left_base.min(w * 0.28)).max(min_left_pt).min(w * 0.48);
    if suppress_left_protrusion {
        left = (style.tick_length_pt + 4.0).min(w * 0.48);
    }
    let max_right = match (has_right_y2, right_gutter_w.is_some()) {
        (true, true) => w * 0.48,
        (false, true) => w * 0.45,
        _ => w * 0.30,
    };
    let right = right_base.min(max_right);
    let top = top_base.min(h * 0.42);
    let max_x_axis_frac = if extra_bottom_pt > 0.0 || rot_extra > 0.0 { 0.52 } else { 0.30 };
    let legacy_v1 = matches!(style.profile, curvebook_doc::FigureStyleProfile::LegacyV1);
    let max_x_axis_h = if extra_bottom_pt > 0.0 && !legacy_v1 {
        // Slanted names may take all but the smallest plot area before they are cut off.
        (h * max_x_axis_frac).max(h - top - 40.0)
    } else {
        h * max_x_axis_frac
    };
    let mut bottom = if bottom_legend_h > 0.0 {
        let max_bottom = (h - top - 40.0).max(x_axis_h.min(max_x_axis_h));
        (x_axis_h + bottom_legend_h).min(max_bottom)
    } else {
        x_axis_h.min(max_x_axis_h)
    };
    if suppress_bottom_protrusion && bottom_legend_h <= 0.0 {
        bottom = (style.tick_length_pt + 4.0).min(h * max_x_axis_frac);
    }

    scene.plot_rect_pt = crate::cartesian::clamp_plot_rect(w, h, left, top, right, bottom);
}

pub(crate) fn stroke_with_dash(color: Rgba8, width_pt: f64, dash: LineDashStyle) -> StrokePaint {
    StrokePaint { color, width_pt: if width_pt > 0.0 { width_pt } else { 1.0 }, dash, cap: LineCap::Butt, join: LineJoin::Miter }
}

#[doc(hidden)]
pub fn is_log_like(scale: AxisScale) -> bool {
    matches!(scale, AxisScale::Log10 | AxisScale::Log2 | AxisScale::Ln)
}

pub(super) fn resolve_segmented_additional_ticks(
    axis: &SegmentedAxis,
    spec: &AxisSpec,
    policy: &LocaleNumberPolicy,
    doc: &ProjectDocument,
    primary_id: Option<&SheetId>,
    allow_multiplier: bool,
) -> Vec<ResolvedAdditionalTick> {
    if spec.additional_ticks.is_empty() {
        return Vec::new();
    }
    let multiplier_exp = if allow_multiplier && axis.segments.len() == 1 && axis.show_tick_labels {
        axis.segments.first().and_then(|seg| active_segment_scientific_multiplier_exp(seg, axis.tick_format, true))
    } else {
        None
    };
    let segs: Vec<(usize, crate::scales::AxisMapping, f64, f64)> =
        axis.segments.iter().map(|s| (s.segment_index, s.mapping(), s.span_start_pt, s.span_end_pt)).collect();
    let fmt_ctx = AdditionalTicksFormatCtx { tick_format: axis.tick_format, policy, doc: Some(doc), primary_id, multiplier_exp };
    compute_additional_ticks_for_segments(&segs, &spec.additional_ticks, &fmt_ctx)
}
