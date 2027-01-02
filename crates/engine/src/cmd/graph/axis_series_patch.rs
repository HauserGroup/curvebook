//! Axis, series, marker, connecting-line, error-bar, and multivariate encoding patchers.

use curvebook_doc::{
    AxisSegment, AxisSpec, ColorChannelMapping, ConnectingLineStyle, ErrorBarSpec, ErrorCode, GraphAxisScale, GraphSpec, GraphicalDataObject,
    LevelOrderSpec, LineConnectionKind, MultivariateGraphEncoding, MultivariatePlotMode, ReplicateLineMode, SeriesSpec, SizeChannelMapping,
    SmallNErrorBars, SummaryMeasure, SurvivalDisplayMetric, default_marker_shape,
};
use curvebook_palette::{ColorRamp, ColormapId, FillPattern, LineDashStyle, MarkerShape, MarkerStyle, PaletteId, Rgba8};
use serde::Deserialize;
use serde_json::{Value, json};

use super::annotation_patch::{
    apply_alpha_to_gdo, parse_additional_ticks, parse_alpha_byte, parse_axis_scale, parse_axis_threshold, parse_line_dash_style,
    parse_marker_fill_mode, parse_marker_shape, parse_tick_format,
};
use super::helpers::{okabe_swatch, parse_rgba8};
use crate::EngineError;
use crate::cmd::analysis::de_present_opt;
use crate::cmd::graph_presets::default_gdo_for_kind;
use crate::cmd::helpers::{bad_input, bad_input_ptr, de_some, deserialize_patch, parse_serde_enum, parse_sheet_id};
use crate::cmd::params::{deserialize_strict, parse_finite_f64};

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct SegmentPatch {
    #[serde(default, deserialize_with = "de_some")]
    scale: Option<Value>,
    #[serde(default, deserialize_with = "de_present_opt")]
    min: Option<Option<f64>>,
    #[serde(default, deserialize_with = "de_present_opt")]
    max: Option<Option<f64>>,
    #[serde(default, deserialize_with = "de_some")]
    length_share: Option<f64>,
    #[serde(default, deserialize_with = "de_present_opt")]
    major_tick_interval: Option<Option<f64>>,
    #[serde(default, deserialize_with = "de_some")]
    minor_ticks_per_interval: Option<u8>,
    #[serde(default, deserialize_with = "de_some")]
    auto_log_minor_ticks: Option<bool>,
    #[serde(default, deserialize_with = "de_some")]
    zero_dose_anchor: Option<bool>,
}

impl SegmentPatch {
    const fn any_present(&self) -> bool {
        self.scale.is_some()
            || self.min.is_some()
            || self.max.is_some()
            || self.length_share.is_some()
            || self.major_tick_interval.is_some()
            || self.minor_ticks_per_interval.is_some()
            || self.auto_log_minor_ticks.is_some()
            || self.zero_dose_anchor.is_some()
    }

    fn apply(&self, seg: &mut AxisSegment, is_full_axis_roundtrip: bool) -> Result<(), EngineError> {
        if let Some(ref s) = self.scale {
            seg.scale = parse_axis_scale(s)?;
        }
        apply_opt!(
            self.min => seg.min,
            self.max => seg.max,
            self.length_share => seg.length_share,
            self.major_tick_interval => seg.major_tick_interval,
            self.minor_ticks_per_interval => seg.minor_ticks_per_interval,
            self.zero_dose_anchor => seg.zero_dose_anchor,
        );
        if let Some(auto) = self.auto_log_minor_ticks {
            if !is_full_axis_roundtrip
                && auto
                && !matches!(seg.scale, GraphAxisScale::Log10 | GraphAxisScale::Log2 | GraphAxisScale::Ln | GraphAxisScale::Symlog10 { .. })
            {
                return Err(bad_input_ptr(
                    "/auto_log_minor_ticks",
                    format!("`auto_log_minor_ticks: true` applies only to logarithmic or symlog axis scales, not {:?}", seg.scale),
                ));
            }
            seg.auto_log_minor_ticks = auto;
        } else if self.minor_ticks_per_interval == Some(0) && seg.scale == GraphAxisScale::Log10 {
            // Explicit `minor_ticks_per_interval: 0` on Log10 without `auto_log_minor_ticks` turns
            // automatic 2..9 decade minor ticks off (`R0.36`).
            seg.auto_log_minor_ticks = false;
        }
        Ok(())
    }
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct AxisPatch {
    #[serde(default, deserialize_with = "de_some")]
    title: Option<String>,
    #[serde(default, deserialize_with = "de_some")]
    gap_width_pt: Option<f64>,
    #[serde(default, deserialize_with = "de_some")]
    break_ornament: Option<Value>,
    #[serde(default, deserialize_with = "de_some")]
    stroke_width_pt: Option<f64>,
    #[serde(default, deserialize_with = "de_some")]
    tick_angle_deg: Option<f64>,
    #[serde(default, deserialize_with = "de_some")]
    tick_format: Option<Value>,
    #[serde(default, deserialize_with = "de_some")]
    tick_direction: Option<Value>,
    #[serde(default, deserialize_with = "de_some")]
    show_tick_labels: Option<bool>,
    #[serde(default, deserialize_with = "de_some")]
    segments: Option<Value>,
    #[serde(default, deserialize_with = "de_some")]
    thresholds: Option<Value>,
    #[serde(default, deserialize_with = "de_some")]
    additional_ticks: Option<Value>,
    #[serde(flatten)]
    segment: SegmentPatch,
}

pub(super) fn apply_axis_updates(axis: &mut AxisSpec, val: &Value) -> Result<(), EngineError> {
    let patch: AxisPatch = deserialize_patch(val, "axis patch")?;
    if let Some(ref orn) = patch.break_ornament {
        axis.break_ornament = parse_serde_enum(orn, "`break_ornament`")?;
    }
    if let Some(ref tf) = patch.tick_format {
        axis.tick_format = parse_tick_format(tf)?;
    }
    if let Some(ref td) = patch.tick_direction {
        axis.tick_direction = parse_serde_enum(td, "`tick_direction`")?;
    }
    apply_opt!(
        patch.title => axis.title,
        patch.gap_width_pt => axis.gap_width_pt,
        patch.stroke_width_pt => axis.stroke_width_pt,
        patch.tick_angle_deg => axis.tick_angle_deg,
        patch.show_tick_labels => axis.show_tick_labels,
    );
    let is_full_axis_roundtrip = val.as_object().is_some_and(|o| {
        ["title", "segments", "gap_width_pt", "break_ornament", "tick_format", "tick_angle_deg", "stroke_width_pt", "thresholds"]
            .iter()
            .all(|k| o.contains_key(*k))
    });
    if let Some(ref raw_segs) = patch.segments {
        if patch.segment.any_present() {
            return Err(EngineError::with_code(
                ErrorCode::BadInput,
                "cannot combine `segments` with top-level segment fields (`scale`, `min`, `max`, `length_share`, `major_tick_interval`, `minor_ticks_per_interval`, `zero_dose_anchor`)",
            )
            .with_details(json!({ "pointer": "/segments" })));
        }
        let segs_val = raw_segs.as_array().ok_or_else(|| {
            EngineError::with_code(ErrorCode::BadInput, "axis `segments` must be an array").with_details(json!({ "pointer": "/segments" }))
        })?;
        if !(1..=3).contains(&segs_val.len()) {
            return Err(EngineError::with_code(ErrorCode::BadInput, "axis `segments` must contain 1 to 3 segments")
                .with_details(json!({ "pointer": "/segments" })));
        }
        let mut parsed = Vec::with_capacity(segs_val.len());
        for (idx, s) in segs_val.iter().enumerate() {
            let seg_patch: SegmentPatch = deserialize_patch(s, "axis segment")?;
            let is_full_segment_roundtrip = is_full_axis_roundtrip
                || s.as_object().is_some_and(|o| {
                    ["scale", "min", "max", "length_share", "major_tick_interval", "minor_ticks_per_interval", "auto_log_minor_ticks"]
                        .iter()
                        .all(|k| o.contains_key(*k))
                });
            let mut seg = axis.segments.get(idx).cloned().unwrap_or_default();
            // `AxisSegment::zero_dose_anchor` uses `skip_serializing_if = "Not::not"`, so full
            // serialized `AxisSpec` payloads omit `zero_dose_anchor: false`. Clear any stale flag
            // when a replacement segment specifies `scale` or collapses below 2 segments.
            if seg_patch.zero_dose_anchor.is_none() && (segs_val.len() < 2 || seg_patch.scale.is_some()) {
                seg.zero_dose_anchor = false;
            }
            seg_patch.apply(&mut seg, is_full_segment_roundtrip)?;
            parsed.push(seg);
        }
        axis.segments = parsed;
    } else if patch.segment.zero_dose_anchor == Some(true)
        && patch.segment.scale.is_none()
        && axis.segments.len() == 1
        && axis.segments.first().is_some_and(|s| matches!(s.scale, GraphAxisScale::Log10 | GraphAxisScale::Log2 | GraphAxisScale::Ln))
    {
        // Convenient one-step shorthand: enabling `zero_dose_anchor: true` on a single-segment log
        // axis splits it into `[zero_dose_anchor (0.12), existing log segment (0.88)]`.
        if let Some(mut log_seg) = axis.segments.pop() {
            log_seg.zero_dose_anchor = false;
            log_seg.length_share = 0.88;
            let mut anchor_seg = AxisSegment { scale: GraphAxisScale::Linear, length_share: 0.12, zero_dose_anchor: true, ..AxisSegment::default() };
            patch.segment.apply(&mut anchor_seg, false)?;
            axis.segments = vec![anchor_seg, log_seg];
            if patch.break_ornament.is_none() {
                axis.break_ornament = curvebook_doc::BreakOrnament::DoubleSlash;
            }
        }
    } else if patch.segment.zero_dose_anchor == Some(false)
        && patch.segment.scale.is_none()
        && axis.segments.len() == 2
        && axis.segments.first().is_some_and(|s| s.zero_dose_anchor)
        && let Some(mut log_seg) = axis.segments.pop()
    {
        // Convenient one-step shorthand: disabling `zero_dose_anchor: false` collapses a
        // zero-dose-anchor broken axis back to its single logarithmic segment.
        log_seg.zero_dose_anchor = false;
        log_seg.length_share = 1.0;
        patch.segment.apply(&mut log_seg, false)?;
        axis.segments = vec![log_seg];
    } else if let Some(first_seg) = axis.segments.first_mut() {
        patch.segment.apply(first_seg, false)?;
    }
    if let Some(ref raw_thresh) = patch.thresholds {
        let thresh_val = raw_thresh.as_array().ok_or_else(|| {
            EngineError::with_code(ErrorCode::BadInput, "axis `thresholds` must be an array").with_details(json!({ "pointer": "/thresholds" }))
        })?;
        axis.thresholds = thresh_val.iter().map(parse_axis_threshold).collect::<Result<Vec<_>, _>>()?;
    }
    if let Some(ref add_val) = patch.additional_ticks {
        axis.additional_ticks = parse_additional_ticks(add_val)?;
    }
    axis.validate()?;
    Ok(())
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct SeriesOffsetPatch {
    #[serde(default, deserialize_with = "de_some")]
    x_data: Option<f64>,
    #[serde(default, deserialize_with = "de_some")]
    x_pt: Option<f64>,
    #[serde(default, deserialize_with = "de_some")]
    y_pt: Option<f64>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct SeriesPatch {
    #[serde(default)]
    series_index: Option<Value>,
    #[serde(default)]
    data_set_index: Option<usize>,
    #[serde(default, deserialize_with = "de_some")]
    source_sheet_id: Option<String>,
    #[serde(default, deserialize_with = "de_present_opt")]
    regression_overlay: Option<Option<Value>>,
    #[serde(default, deserialize_with = "de_present_opt")]
    legend_label: Option<Option<String>>,
    #[serde(default, deserialize_with = "de_some")]
    bind_to_right_y2: Option<bool>,
    #[serde(default, deserialize_with = "de_some")]
    gdo: Option<Value>,
    #[serde(default, deserialize_with = "de_some")]
    color: Option<Value>,
    #[serde(default, deserialize_with = "de_present_opt")]
    marker: Option<Option<Value>>,
    #[serde(default, deserialize_with = "de_present_opt")]
    connecting_line: Option<Option<Value>>,
    #[serde(default, deserialize_with = "de_present_opt")]
    y_error_bars: Option<Option<Value>>,
    #[serde(default, deserialize_with = "de_present_opt")]
    x_error_bars: Option<Option<Value>>,
    #[serde(default, deserialize_with = "de_some")]
    offset: Option<SeriesOffsetPatch>,
    #[serde(default, deserialize_with = "de_some")]
    offset_x_data: Option<f64>,
    #[serde(default, deserialize_with = "de_some")]
    offset_x_pt: Option<f64>,
    #[serde(default, deserialize_with = "de_some")]
    offset_y_pt: Option<f64>,
    // Accept `bar_width_override_pt` so serialized `curvebook_doc::SeriesSpec` objects round-trip through `graph.setSeries`.
    #[serde(default, alias = "bar_width_override_pt", deserialize_with = "de_present_opt")]
    bar_width_pt: Option<Option<f64>>,
    #[serde(default, deserialize_with = "de_some")]
    show_raw_data: Option<bool>,
    #[serde(default, deserialize_with = "de_some")]
    violin_show_all_points: Option<bool>,
    #[serde(default, deserialize_with = "de_some")]
    border_width_pt: Option<f64>,
    #[serde(default, deserialize_with = "de_some")]
    replicate_lines: Option<Value>,
    #[serde(default, deserialize_with = "de_some")]
    replicate_spread: Option<Value>,
    #[serde(default, deserialize_with = "de_some")]
    summary_measure: Option<Value>,
    #[serde(default, deserialize_with = "de_some")]
    display_metric: Option<Value>,
    #[serde(default, deserialize_with = "de_some")]
    staircase: Option<bool>,
    #[serde(default, deserialize_with = "de_present_opt")]
    error_display: Option<Option<Value>>,
    #[serde(default, deserialize_with = "de_some")]
    show_greenwood_ci: Option<bool>,
    #[serde(default, deserialize_with = "de_some")]
    show_censored_ticks: Option<bool>,
    #[serde(default, deserialize_with = "de_some")]
    ci_dashed: Option<bool>,
    #[serde(default, deserialize_with = "de_some")]
    alpha: Option<Value>,
    #[serde(default, deserialize_with = "de_present_opt")]
    palette_slot: Option<Option<usize>>,
    #[serde(default, deserialize_with = "de_some")]
    fill_pattern: Option<Value>,
    #[serde(default, deserialize_with = "de_present_opt")]
    direct_label_offset_pt: Option<Option<(f64, f64)>>,
}

impl SeriesPatch {
    pub(super) fn without_summary(&self) -> Self {
        Self { summary_measure: None, ..self.clone() }
    }
}

pub(super) fn parse_series_patch(val: &Value, allow_slot_keys: bool) -> Result<SeriesPatch, EngineError> {
    let patch: SeriesPatch = deserialize_patch(val, "series patch")?;
    if !allow_slot_keys && (patch.series_index.is_some() || patch.data_set_index.is_some()) {
        return Err(EngineError::with_code(ErrorCode::BadInput, "unknown slot index field in top-level series patch"));
    }
    Ok(patch)
}

pub(super) fn apply_single_series_patch(
    series: &mut SeriesSpec,
    position: usize,
    palette: PaletteId,
    val: &Value,
    allow_slot_keys: bool,
) -> Result<(), EngineError> {
    let patch = parse_series_patch(val, allow_slot_keys)?;
    apply_parsed_series_patch(series, position, palette, &patch, false)
}

/// Apply a parsed series patch; `palette` is the owning graph's palette, used to recolour a series
/// bound to a new `palette_slot` when the patch carries no explicit `color`. `position` is the series'
/// place in the graph, which picks the shape of a marker shown again when no palette slot is bound.
pub(super) fn apply_parsed_series_patch(
    series: &mut SeriesSpec,
    position: usize,
    palette: PaletteId,
    patch: &SeriesPatch,
    allow_skip_absent: bool,
) -> Result<(), EngineError> {
    if let Some(ref src) = patch.source_sheet_id {
        series.source_sheet_id = parse_sheet_id(src)?;
    }
    apply_opt!(
        patch.data_set_index => series.data_set_index,
        patch.bind_to_right_y2 => series.bind_to_right_y2,
    );
    if let Some(ref overlay_opt) = patch.regression_overlay {
        series.regression_overlay = match overlay_opt {
            None => None,
            Some(v) => Some(deserialize_strict(v, "/regression_overlay").map_err(|err| bad_input(format!("invalid `regression_overlay`: {err}")))?),
        };
    }
    if let Some(ref label_opt) = patch.legend_label {
        series.legend_label = label_opt.clone();
    }
    if let Some(offset_opt) = patch.direct_label_offset_pt {
        if let Some((dx, dy)) = offset_opt
            && (!dx.is_finite() || !dy.is_finite())
        {
            return Err(bad_input_ptr("/direct_label_offset_pt", "`direct_label_offset_pt` coordinates must be finite numbers"));
        }
        series.direct_label_offset_pt = offset_opt;
    }
    if let Some(ref gdo_val) = patch.gdo {
        series.gdo = deserialize_strict(gdo_val, "/gdo").map_err(|err| {
            let msg = err.to_string();
            let detail = msg.trim_prefix("invalid command parameters: ");
            EngineError::with_code(ErrorCode::BadInput, format!("invalid `gdo`: {detail}"))
        })?;
    }
    if let Some(ref color_val) = patch.color {
        series.set_custom_color(parse_rgba8(color_val)?);
    }
    if let Some(slot_opt) = patch.palette_slot {
        match slot_opt {
            // An explicit colour already painted the series; only record the semantic binding.
            Some(slot) if patch.color.is_none() => series.bind_palette_slot(palette, slot),
            _ => series.palette_slot = slot_opt,
        }
    }
    if let Some(ref pat_val) = patch.fill_pattern {
        series.fill_pattern = parse_serde_enum(pat_val, "`fill_pattern`")?;
    }
    if let Some(ref m_opt) = patch.marker {
        let default_shape = default_marker_shape(series.palette_slot.unwrap_or(position));
        apply_marker_to_gdo(&mut series.gdo, &mut series.style_overrides, default_shape, m_opt.as_ref().unwrap_or(&Value::Null), allow_skip_absent)?;
    }
    if let Some(ref l_opt) = patch.connecting_line {
        apply_line_to_gdo(&mut series.gdo, &mut series.style_overrides, l_opt.as_ref().unwrap_or(&Value::Null))?;
    }
    if let Some(ref eb_opt) = patch.y_error_bars {
        series.y_error_bars = patch_error_bars(series.y_error_bars, eb_opt.as_ref().unwrap_or(&Value::Null))?;
    }
    if let Some(ref xeb_opt) = patch.x_error_bars {
        series.x_error_bars = patch_error_bars(series.x_error_bars, xeb_opt.as_ref().unwrap_or(&Value::Null))?;
    }
    apply_extended_series_fields(series, patch)
}

fn apply_extended_series_fields(series: &mut SeriesSpec, patch: &SeriesPatch) -> Result<(), EngineError> {
    if let Some(ref off) = patch.offset {
        apply_opt!(off.x_data => series.offset.x_data, off.x_pt => series.offset.x_pt, off.y_pt => series.offset.y_pt);
    }
    apply_opt!(
        patch.offset_x_data => series.offset.x_data,
        patch.offset_x_pt => series.offset.x_pt,
        patch.offset_y_pt => series.offset.y_pt,
        patch.show_raw_data => series.show_raw_data,
        patch.violin_show_all_points => series.violin_show_all_points,
    );
    if let Some(bw_opt) = patch.bar_width_pt {
        if let Some(w) = bw_opt
            && w <= 0.0
        {
            return Err(bad_input("`bar_width_pt` must be > 0.0"));
        }
        series.bar_width_override_pt = bw_opt;
    }
    if let Some(w) = patch.border_width_pt {
        if w < 0.0 {
            return Err(bad_input("`border_width_pt` must be >= 0.0"));
        }
        if let GraphicalDataObject::BarWithReplicates { border_width_pt, .. } | GraphicalDataObject::FloatingBar { border_width_pt, .. } =
            &mut series.gdo
        {
            *border_width_pt = w;
        } else {
            return Err(bad_input_ptr("/border_width_pt", "`border_width_pt` applies only to bar and floating-bar series"));
        }
    }
    if let Some(ref rl_val) = patch.replicate_lines {
        let mode: ReplicateLineMode = parse_serde_enum(rl_val, "`replicate_lines`")?;
        if let GraphicalDataObject::ScatterAndLine { replicate_lines, .. } = &mut series.gdo {
            *replicate_lines = mode;
        } else {
            return Err(bad_input_ptr("/replicate_lines", "`replicate_lines` applies only to scatter-and-line series"));
        }
    }
    if let Some(ref rs_val) = patch.replicate_spread {
        let spread = parse_serde_enum(rs_val, "`replicate_spread`")?;
        if matches!(series.gdo, GraphicalDataObject::ScatterAndLine { .. }) {
            series.replicate_spread = spread;
        } else {
            return Err(bad_input_ptr("/replicate_spread", "`replicate_spread` applies only to scatter-and-line series"));
        }
    }
    if let Some(ref summary_val) = patch.summary_measure {
        let measure: SummaryMeasure = parse_serde_enum(summary_val, "`summary_measure`")?;
        match &mut series.gdo {
            GraphicalDataObject::BarWithReplicates { summary, .. } | GraphicalDataObject::AlignedDotPlot { summary, .. } => *summary = measure,
            _ => return Err(bad_input_ptr("/summary_measure", "`summary_measure` applies only to bars and dot plots")),
        }
    }
    let parsed_dm: Option<SurvivalDisplayMetric> = patch.display_metric.as_ref().map(|v| parse_serde_enum(v, "KM `display_metric`")).transpose()?;
    let parsed_err = patch
        .error_display
        .as_ref()
        .map(|opt| match opt {
            None => Ok(None),
            Some(v) if v.as_str().is_some_and(|s| s.trim().eq_ignore_ascii_case("none")) => Ok(None),
            Some(v) => parse_serde_enum(v, "error bar `metric`").map(Some),
        })
        .transpose()?;

    if let GraphicalDataObject::KaplanMeierStep {
        show_censored_ticks, show_greenwood_ci, ci_dashed, display_metric, staircase, error_display, ..
    } = &mut series.gdo
    {
        apply_opt!(
            parsed_dm => *display_metric,
            patch.staircase => *staircase,
            parsed_err => *error_display,
            patch.show_greenwood_ci => *show_greenwood_ci,
            patch.show_censored_ticks => *show_censored_ticks,
            patch.ci_dashed => *ci_dashed,
        );
    } else {
        for (present, ptr, name) in [
            (patch.display_metric.is_some(), "/display_metric", "display_metric"),
            (patch.staircase.is_some(), "/staircase", "staircase"),
            (patch.error_display.is_some(), "/error_display", "error_display"),
            (patch.show_greenwood_ci.is_some(), "/show_greenwood_ci", "show_greenwood_ci"),
            (patch.show_censored_ticks.is_some(), "/show_censored_ticks", "show_censored_ticks"),
            (patch.ci_dashed.is_some(), "/ci_dashed", "ci_dashed"),
        ] {
            if present {
                return Err(bad_input_ptr(ptr, format!("`{name}` applies only to Kaplan-Meier step series")));
            }
        }
    }
    if let Some(ref alpha_val) = patch.alpha {
        if matches!(series.gdo, GraphicalDataObject::PartsOfWhole { .. }) {
            return Err(bad_input_ptr("/alpha", "`alpha` is not supported for PartsOfWhole series"));
        }
        apply_alpha_to_gdo(&mut series.gdo, parse_alpha_byte(alpha_val)?);
    }
    Ok(())
}

fn apply_marker_to_gdo(
    gdo: &mut GraphicalDataObject,
    overrides: &mut curvebook_doc::SeriesStyleOverrideFlags,
    default_shape: MarkerShape,
    val: &Value,
    allow_skip_absent: bool,
) -> Result<(), EngineError> {
    if val.is_null() {
        match gdo {
            GraphicalDataObject::ScatterAndLine { marker, .. }
            | GraphicalDataObject::BeforeAfterLines { marker, .. }
            | GraphicalDataObject::Raincloud { marker, .. } => {
                *marker = None;
                overrides.marker_shape = false;
                overrides.marker_size_pt = false;
                overrides.marker_stroke_width_pt = false;
                return Ok(());
            }
            GraphicalDataObject::AlignedDotPlot { .. } => {
                return Err(bad_input("`marker` cannot be removed on an aligned dot plot series"));
            }
            _ => {
                return Err(bad_input("`marker` is not supported for this series plot type"));
            }
        }
    }
    let patch: MarkerPatch = deserialize_patch(val, "`marker`")?;
    let creates_missing_marker = patch.shape.is_some() || val.as_object().is_some_and(serde_json::Map::is_empty);
    match gdo {
        GraphicalDataObject::ScatterAndLine { marker, line, .. } => {
            if let Some(style) = marker.as_mut() {
                apply_parsed_marker_patch(style, overrides, &patch)?;
            } else if creates_missing_marker {
                let base = line.map_or(Rgba8::BLACK, |l| l.color);
                let mut style = MarkerStyle { shape: default_shape, fill_color: base, stroke_color: base, ..MarkerStyle::default() };
                apply_parsed_marker_patch(&mut style, overrides, &patch)?;
                *marker = Some(style);
            } else if allow_skip_absent {
                let mut dummy = MarkerStyle::default();
                let mut dummy_ov = curvebook_doc::SeriesStyleOverrideFlags::default();
                apply_parsed_marker_patch(&mut dummy, &mut dummy_ov, &patch)?;
            } else {
                return Err(bad_input_ptr("/marker", "series has no marker to patch; include `shape` (or `{}`) to enable markers first"));
            }
        }
        GraphicalDataObject::BeforeAfterLines { marker, line_color, .. } => {
            if let Some(style) = marker.as_mut() {
                apply_parsed_marker_patch(style, overrides, &patch)?;
            } else if creates_missing_marker {
                let mut style = MarkerStyle { shape: default_shape, fill_color: *line_color, stroke_color: *line_color, ..MarkerStyle::default() };
                apply_parsed_marker_patch(&mut style, overrides, &patch)?;
                *marker = Some(style);
            } else if allow_skip_absent {
                let mut dummy = MarkerStyle::default();
                let mut dummy_ov = curvebook_doc::SeriesStyleOverrideFlags::default();
                apply_parsed_marker_patch(&mut dummy, &mut dummy_ov, &patch)?;
            } else {
                return Err(bad_input_ptr("/marker", "series has no marker to patch; include `shape` (or `{}`) to enable markers first"));
            }
        }
        GraphicalDataObject::Raincloud { marker, fill_color, .. } => {
            if let Some(style) = marker.as_mut() {
                apply_parsed_marker_patch(style, overrides, &patch)?;
            } else if creates_missing_marker {
                let mut style = MarkerStyle { shape: default_shape, fill_color: *fill_color, stroke_color: *fill_color, ..MarkerStyle::default() };
                apply_parsed_marker_patch(&mut style, overrides, &patch)?;
                *marker = Some(style);
            } else if allow_skip_absent {
                let mut dummy = MarkerStyle::default();
                let mut dummy_ov = curvebook_doc::SeriesStyleOverrideFlags::default();
                apply_parsed_marker_patch(&mut dummy, &mut dummy_ov, &patch)?;
            } else {
                return Err(bad_input_ptr("/marker", "series has no marker to patch; include `shape` (or `{}`) to enable markers first"));
            }
        }
        GraphicalDataObject::AlignedDotPlot { marker, .. } => apply_parsed_marker_patch(marker, overrides, &patch)?,
        _ => {
            return Err(bad_input("`marker` is not supported for this series plot type").with_remediation(
                "Switch the graph or series to a plot type that displays data markers (scatter, aligned dot, before-after, or raincloud).",
            ));
        }
    }
    Ok(())
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct ConnectingLinePatch {
    #[serde(default, deserialize_with = "de_some")]
    kind: Option<Value>,
    #[serde(default, deserialize_with = "de_some")]
    dash_style: Option<Value>,
    #[serde(default, deserialize_with = "de_some")]
    stroke_width_pt: Option<f64>,
    #[serde(default, deserialize_with = "de_some")]
    color: Option<Value>,
}

fn apply_line_to_gdo(gdo: &mut GraphicalDataObject, overrides: &mut curvebook_doc::SeriesStyleOverrideFlags, val: &Value) -> Result<(), EngineError> {
    if val.is_null() {
        return match gdo {
            GraphicalDataObject::ScatterAndLine { line, .. } => {
                *line = None;
                overrides.line_stroke_width_pt = false;
                Ok(())
            }
            GraphicalDataObject::BeforeAfterLines { .. } | GraphicalDataObject::KaplanMeierStep { .. } => {
                Err(bad_input_ptr("/connecting_line", "`connecting_line` cannot be removed on Before-After or Kaplan-Meier series"))
            }
            _ => Err(bad_input_ptr("/connecting_line", "`connecting_line` is not supported for this series plot type")),
        };
    }
    let patch: ConnectingLinePatch = deserialize_patch(val, "`connecting_line`")?;
    let mut is_none_kind = false;
    let mut parsed_kind: Option<LineConnectionKind> = None;
    if let Some(ref k) = patch.kind {
        if k.as_str().is_some_and(|s| s.eq_ignore_ascii_case("none")) {
            is_none_kind = true;
        } else {
            parsed_kind = Some(parse_serde_enum(k, "connecting line `kind`")?);
        }
    }
    let parsed_dash = patch.dash_style.as_ref().map(parse_line_dash_style).transpose()?;
    let parsed_color = patch.color.as_ref().map(parse_rgba8).transpose()?;

    match gdo {
        GraphicalDataObject::ScatterAndLine { marker, line, .. } => {
            if is_none_kind {
                *line = None;
                overrides.line_stroke_width_pt = false;
                return Ok(());
            }
            let creates_missing_line = parsed_kind.is_some() || val.as_object().is_some_and(serde_json::Map::is_empty);
            if line.is_none() && !creates_missing_line {
                // Pinned by `sci_qol_workflows.rs:104` and CB-1809 (`cmd_sci.rs:722`): partial
                // connecting-line style edits do not resurrect a hidden connecting line.
                return Ok(());
            }
            let mut style = line.unwrap_or_else(|| ConnectingLineStyle {
                kind: LineConnectionKind::PointToPoint,
                dash_style: LineDashStyle::Solid,
                stroke_width_pt: 1.5,
                color: marker.map_or(Rgba8::BLACK, |m| m.fill_color),
            });
            if let Some(k) = parsed_kind {
                style.kind = k;
            }
            if let Some(d) = parsed_dash {
                style.dash_style = d;
            }
            if let Some(w) = patch.stroke_width_pt {
                style.stroke_width_pt = w;
                overrides.line_stroke_width_pt = true;
            }
            if let Some(c) = parsed_color {
                style.color = c;
            }
            *line = Some(style);
        }
        GraphicalDataObject::BeforeAfterLines { line_color, stroke_width_pt, .. }
        | GraphicalDataObject::KaplanMeierStep { line_color, stroke_width_pt, .. } => {
            if is_none_kind {
                return Err(bad_input_ptr("/connecting_line/kind", "`connecting_line` cannot be removed on Before-After or Kaplan-Meier series"));
            }
            if parsed_kind.is_some() {
                return Err(bad_input_ptr("/connecting_line/kind", "`connecting_line.kind` applies only to scatter-and-line series"));
            }
            if parsed_dash.is_some() {
                return Err(bad_input_ptr("/connecting_line/dash_style", "`connecting_line.dash_style` applies only to scatter-and-line series"));
            }
            if let Some(c) = parsed_color {
                *line_color = c;
            }
            if let Some(w) = patch.stroke_width_pt {
                *stroke_width_pt = w;
            }
        }
        _ => {
            return Err(bad_input_ptr("/connecting_line", "`connecting_line` is not supported for this series plot type"));
        }
    }
    Ok(())
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct MarkerPatch {
    #[serde(default, deserialize_with = "de_some")]
    shape: Option<Value>,
    #[serde(default, deserialize_with = "de_some")]
    fill_mode: Option<Value>,
    #[serde(default, deserialize_with = "de_some")]
    size_pt: Option<f64>,
    #[serde(default, deserialize_with = "de_some")]
    fill_color: Option<Value>,
    #[serde(default, deserialize_with = "de_some")]
    stroke_color: Option<Value>,
    #[serde(default, deserialize_with = "de_some")]
    stroke_width_pt: Option<f64>,
}

fn apply_parsed_marker_patch(
    marker: &mut MarkerStyle,
    overrides: &mut curvebook_doc::SeriesStyleOverrideFlags,
    patch: &MarkerPatch,
) -> Result<(), EngineError> {
    if let Some(ref shape) = patch.shape {
        marker.shape = parse_marker_shape(shape)?;
        overrides.marker_shape = true;
    }
    if let Some(ref fill_mode) = patch.fill_mode {
        marker.fill_mode = parse_marker_fill_mode(fill_mode)?;
    }
    if let Some(ref fc) = patch.fill_color {
        marker.fill_color = parse_rgba8(fc)?;
    }
    if let Some(ref sc) = patch.stroke_color {
        marker.stroke_color = parse_rgba8(sc)?;
    }
    if let Some(sz) = patch.size_pt {
        marker.size_pt = sz;
        overrides.marker_size_pt = true;
    }
    if let Some(sw) = patch.stroke_width_pt {
        marker.stroke_width_pt = sw;
        overrides.marker_stroke_width_pt = true;
    }
    Ok(())
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct ErrorBarPatch {
    #[serde(default, deserialize_with = "de_some")]
    metric: Option<Value>,
    #[serde(default, deserialize_with = "de_some")]
    direction: Option<Value>,
    #[serde(default, deserialize_with = "de_present_opt")]
    dash_style: Option<Option<Value>>,
    #[serde(default, deserialize_with = "de_present_opt")]
    stroke_width_pt: Option<Option<f64>>,
    #[serde(default, deserialize_with = "de_present_opt")]
    cap_width_pt: Option<Option<f64>>,
    #[serde(default, deserialize_with = "de_present_opt")]
    color: Option<Option<Value>>,
    #[serde(default, deserialize_with = "de_some")]
    small_n: Option<Value>,
}

fn patch_error_bars(current: Option<ErrorBarSpec>, val: &Value) -> Result<Option<ErrorBarSpec>, EngineError> {
    if val.is_null() {
        return Ok(None);
    }
    let patch: ErrorBarPatch = deserialize_patch(val, "`error_bars`")?;
    let mut clear_bars = false;
    let mut eb = current.unwrap_or_default();
    if let Some(ref m) = patch.metric {
        if m.as_str().is_some_and(|s| s.trim().eq_ignore_ascii_case("none")) {
            clear_bars = true;
        } else {
            eb.metric = parse_serde_enum(m, "error bar `metric`")?;
        }
    }
    if let Some(ref d) = patch.direction {
        eb.direction = parse_serde_enum(d, "error bar `direction`")?;
    }
    if let Some(ref dash_opt) = patch.dash_style {
        eb.dash_style = dash_opt.as_ref().map(parse_line_dash_style).transpose()?;
    }
    if let Some(sw_opt) = patch.stroke_width_pt {
        eb.stroke_width_pt = sw_opt;
    }
    if let Some(cw_opt) = patch.cap_width_pt {
        eb.cap_width_pt = cw_opt;
    }
    if let Some(ref c_opt) = patch.color {
        eb.color = c_opt.as_ref().map(parse_rgba8).transpose()?;
    }
    if let Some(ref small_n) = patch.small_n {
        eb.small_n = parse_serde_enum(small_n, "error bar `small_n`")?;
    } else if patch.metric.is_some() && current.and_then(|c| serde_json::to_value(c).ok()).as_ref() != Some(val) {
        // Naming an interval is a choice; sending the stored error bar back unchanged is not.
        eb.small_n = SmallNErrorBars::Show;
    }
    if clear_bars { Ok(None) } else { Ok(Some(eb)) }
}

/// Series for a data set the graph does not show yet, in the style of the graph's last series.
pub(crate) fn default_series_like(spec: &GraphSpec, data_set_index: usize) -> SeriesSpec {
    if let Some((position, last)) = spec.series.iter().enumerate().next_back() {
        let mut series = last.styled_like_for(position, spec.palette, data_set_index);
        series.source_sheet_id = spec.primary_source_sheet_id.clone();
        return series;
    }
    SeriesSpec {
        source_sheet_id: spec.primary_source_sheet_id.clone(),
        data_set_index,
        legend_label: None,
        bind_to_right_y2: false,
        gdo: default_gdo_for_kind(spec.kind, data_set_index, spec.palette.color_at(data_set_index)),
        y_error_bars: None,
        x_error_bars: None,
        regression_overlay: None,
        offset: curvebook_doc::SeriesOffsetSpec::default(),
        bar_width_override_pt: None,
        show_raw_data: true,
        direct_label_offset_pt: None,
        palette_slot: Some(data_set_index),
        fill_pattern: FillPattern::Solid,
        style_overrides: curvebook_doc::SeriesStyleOverrideFlags::default(),
        violin_show_all_points: false,
        replicate_spread: curvebook_doc::ReplicateOverlayStyle::AlignedColumn,
    }
}

pub(super) fn resolve_series_target_index(
    spec: &GraphSpec,
    series_index: Option<usize>,
    data_set_index: Option<usize>,
    source_sheet_id: Option<&curvebook_doc::SheetId>,
) -> Result<usize, EngineError> {
    if let Some(idx) = series_index {
        let Some(series) = spec.series.get(idx) else {
            return Err(EngineError::with_code(ErrorCode::BadInput, format!("`series_index` {idx} out of bounds ({} series)", spec.series.len()))
                .with_details(json!({ "pointer": "/series_index" })));
        };
        if let Some(ds_idx) = data_set_index
            && series.data_set_index != ds_idx
        {
            return Err(bad_input_ptr("/data_set_index", format!("series {idx} binds `data_set_index` {}, not {ds_idx}", series.data_set_index)));
        }
        return Ok(idx);
    }
    if let Some(ds_idx) = data_set_index {
        return spec
            .series
            .iter()
            .position(|s| s.data_set_index == ds_idx && source_sheet_id.is_none_or(|src| s.source_sheet_id == *src))
            .ok_or_else(|| match source_sheet_id {
                Some(src) => EngineError::with_code(ErrorCode::NotFound, format!("no series bound to source `{src}` and `data_set_index` {ds_idx}")),
                None => EngineError::with_code(ErrorCode::NotFound, format!("no series bound to `data_set_index` {ds_idx}")),
            });
    }
    if spec.series.is_empty() {
        return Err(EngineError::with_code(ErrorCode::Conflict, "graph has no series configured"));
    }
    if let Some(src) = source_sheet_id
        && let Some(idx) = spec.series.iter().position(|s| s.source_sheet_id == *src)
    {
        return Ok(idx);
    }
    Ok(0)
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct MultivariateEncodingPatch {
    #[serde(default, deserialize_with = "de_some")]
    plot_mode: Option<MultivariatePlotMode>,
    #[serde(default, deserialize_with = "de_some")]
    x_column: Option<usize>,
    #[serde(default, deserialize_with = "de_some")]
    y_column: Option<usize>,
    #[serde(default, deserialize_with = "de_some")]
    color: Option<Value>,
    #[serde(default, deserialize_with = "de_some")]
    size: Option<Value>,
    #[serde(default, deserialize_with = "de_present_opt")]
    label_column: Option<Option<usize>>,
    #[serde(default, deserialize_with = "de_present_opt")]
    x_level_order_override: Option<Option<LevelOrderSpec>>,
    #[serde(default, deserialize_with = "de_some")]
    show_convex_hulls: Option<bool>,
    #[serde(default, deserialize_with = "de_some")]
    show_confidence_ellipses: Option<bool>,
}

pub(super) fn parse_multivariate_encoding(
    val: &Value,
    current: Option<&MultivariateGraphEncoding>,
) -> Result<MultivariateGraphEncoding, EngineError> {
    if let Ok(full) = deserialize_strict::<MultivariateGraphEncoding>(val, "/multivariate") {
        return Ok(full);
    }
    let patch: MultivariateEncodingPatch = deserialize_patch(val, "`multivariate`")?;
    let mut base = current.cloned().unwrap_or(MultivariateGraphEncoding {
        plot_mode: MultivariatePlotMode::BubbleScatter,
        x_column: 0,
        y_column: 1,
        color: ColorChannelMapping::Constant(okabe_swatch(0)),
        size: SizeChannelMapping::Constant { radius_pt: 5.0 },
        label_column: None,
        x_level_order_override: None,
        show_convex_hulls: false,
        show_confidence_ellipses: false,
    });
    apply_opt!(
        patch.plot_mode => base.plot_mode,
        patch.x_column => base.x_column,
        patch.y_column => base.y_column,
        patch.label_column => base.label_column,
        patch.x_level_order_override => base.x_level_order_override,
        patch.show_convex_hulls => base.show_convex_hulls,
        patch.show_confidence_ellipses => base.show_confidence_ellipses,
    );
    if let Some(ref color_v) = patch.color {
        base.color = parse_color_channel(color_v)?;
    }
    if let Some(ref size_v) = patch.size {
        base.size = parse_size_channel(size_v)?;
    }
    Ok(base)
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ColorChannelShorthand {
    column: usize,
    #[serde(default)]
    categorical: bool,
}

fn parse_color_channel(val: &Value) -> Result<ColorChannelMapping, EngineError> {
    if let Ok(typed) = deserialize_strict::<ColorChannelMapping>(val, "/multivariate/color") {
        return Ok(typed);
    }
    if let Some(col) = val.as_u64() {
        let column = usize::try_from(col).map_err(|_| EngineError::with_code(ErrorCode::BadInput, "`multivariate.color` column out of range"))?;
        return Ok(ColorChannelMapping::continuous(column, ColorRamp::Named { id: ColormapId::Viridis, reversed: false }, None));
    }
    if val.as_object().is_some_and(|o| o.contains_key("column") || o.contains_key("categorical")) {
        let short: ColorChannelShorthand = deserialize_patch(val, "`multivariate.color`")?;
        if short.categorical {
            return Ok(ColorChannelMapping::Categorical { column: short.column, palette: PaletteId::default(), level_order_override: None });
        }
        return Ok(ColorChannelMapping::continuous(short.column, ColorRamp::Named { id: ColormapId::Viridis, reversed: false }, None));
    }
    Ok(ColorChannelMapping::Constant(parse_rgba8(val)?))
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct SizeChannelVariableShorthand {
    column: usize,
    #[serde(default, deserialize_with = "de_some")]
    min_radius_pt: Option<f64>,
    #[serde(default, deserialize_with = "de_some")]
    max_radius_pt: Option<f64>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct SizeChannelConstShorthand {
    radius_pt: f64,
}

fn parse_size_channel(val: &Value) -> Result<SizeChannelMapping, EngineError> {
    if let Ok(typed) = deserialize_strict::<SizeChannelMapping>(val, "/multivariate/size") {
        return Ok(typed);
    }
    if let Some(obj) = val.as_object() {
        if obj.contains_key("column") {
            let v: SizeChannelVariableShorthand = deserialize_patch(val, "`multivariate.size`")?;
            return Ok(SizeChannelMapping::Variable {
                column: v.column,
                min_radius_pt: v.min_radius_pt.unwrap_or(3.0),
                max_radius_pt: v.max_radius_pt.unwrap_or(14.0),
            });
        }
        let c: SizeChannelConstShorthand = deserialize_patch(val, "`multivariate.size`")?;
        return Ok(SizeChannelMapping::Constant { radius_pt: c.radius_pt });
    }
    if val.is_number() {
        return Ok(SizeChannelMapping::Constant { radius_pt: parse_finite_f64(val, "`multivariate.size`")? });
    }
    Err(EngineError::with_code(ErrorCode::BadInput, "invalid multivariate `size` mapping"))
}
