//! Shared graph/layout parsing, source-sheet resolution, spec validation, and canvas resize helpers.

use curvebook_doc::{
    AxisSpec, CanvasResizeMode, ErrorBarMetric, ErrorBarSpec, ErrorCode, FigureCanvasPreset, GraphAnnotation, GraphSpec, GraphicalDataObject,
    GroupedArrangement, HistogramDisplayStyle, MultivariatePlotMode, ProjectDocument, RectPt, SizeChannelMapping, SizePt, SummaryMeasure,
    SurvivalDisplayMetric,
};
use curvebook_palette::{MarkerStyle, PaletteId, Rgba8};
use serde_json::{Value, json};

use super::params::GraphSetKindParams;
use crate::EngineError;
use crate::cmd::graph_presets::{GraphPreset, GraphPresetOptions, find_graph_preset};
use crate::cmd::helpers::{bad_input_ptr, parse_color_string, parse_serde_enum, require_graph_sheet, require_graph_sheet_mut};
use crate::cmd::params::deserialize_strict;

pub(super) fn mutate_graph_sheet<T>(
    doc: &mut ProjectDocument,
    graph_id: &curvebook_doc::SheetId,
    initialize: bool,
    validate_in_doc: bool,
    f: impl FnOnce(&ProjectDocument, &mut GraphSpec) -> Result<T, EngineError>,
) -> Result<T, EngineError> {
    let mut spec = require_graph_sheet(doc, graph_id)?.spec.clone();
    let out = f(doc, &mut spec)?;
    if validate_in_doc {
        validate_graph_spec_in_doc(doc, graph_id, &spec)?;
    } else {
        spec.validate()?;
    }
    let graph = require_graph_sheet_mut(doc, graph_id)?;
    graph.spec = spec;
    if initialize {
        graph.initialized = true;
    }
    Ok(out)
}

pub(crate) fn parse_rgba8(val: &Value) -> Result<Rgba8, EngineError> {
    if let Some(hex) = val.as_str() {
        return parse_color_string(hex);
    }
    if let Some(arr) = val.as_array()
        && (arr.len() == 3 || arr.len() == 4)
    {
        let r = byte_at(arr, 0)?;
        let g = byte_at(arr, 1)?;
        let b = byte_at(arr, 2)?;
        let a = if arr.len() == 4 { byte_at(arr, 3)? } else { 255 };
        return Ok(Rgba8::rgba(r, g, b, a));
    }
    deserialize_strict::<Rgba8>(val, "").map_err(|err| EngineError::with_code(ErrorCode::BadInput, format!("invalid color `{val}`: {}", err.message)))
}

fn byte_at(arr: &[Value], idx: usize) -> Result<u8, EngineError> {
    let raw = arr.get(idx).and_then(Value::as_u64).ok_or_else(|| EngineError::with_code(ErrorCode::BadInput, "color channel must be 0..=255"))?;
    u8::try_from(raw).map_err(|_| EngineError::with_code(ErrorCode::BadInput, "color channel out of u8 range"))
}

/// Parse a `[x, y, width, height]` array or [`RectPt`] object.
pub(crate) fn parse_rect_pt(val: Option<&Value>, default: RectPt) -> Result<RectPt, EngineError> {
    let Some(v) = val else {
        return Ok(default);
    };
    if let Some([x_v, y_v, w_v, h_v]) = v.as_array().map(Vec::as_slice) {
        let x = x_v.as_f64().ok_or_else(|| EngineError::with_code(ErrorCode::BadInput, "rect x must be f64"))?;
        let y = y_v.as_f64().ok_or_else(|| EngineError::with_code(ErrorCode::BadInput, "rect y must be f64"))?;
        let w = w_v.as_f64().ok_or_else(|| EngineError::with_code(ErrorCode::BadInput, "rect width must be f64"))?;
        let h = h_v.as_f64().ok_or_else(|| EngineError::with_code(ErrorCode::BadInput, "rect height must be f64"))?;
        return Ok(RectPt::new(x, y, w, h));
    }
    deserialize_strict(v, "/bounds_pt").map_err(|err| bad_input_ptr("/bounds_pt", format!("invalid `bounds_pt`: {}", err.message)))
}

/// Parse a [`FigureCanvasPreset`] from string.
pub(crate) fn parse_figure_canvas_preset(raw: &str) -> Result<FigureCanvasPreset, EngineError> {
    FigureCanvasPreset::from_name(raw).ok_or_else(|| {
        EngineError::with_code(ErrorCode::BadInput, format!("unknown canvas preset `{raw}`"))
            .with_remediation("Use one of SingleColumn88mm, ColumnAndHalf130mm, DoubleColumn180mm, FullPagePortrait, Slide16x9, or PosterPanel.")
            .with_details(json!({ "pointer": "/preset", "preset": raw }))
    })
}

/// Parse an optional [`CanvasResizeMode`] from string.
pub(crate) fn parse_canvas_resize_mode(raw: Option<&str>) -> Result<CanvasResizeMode, EngineError> {
    let Some(s) = raw else {
        return Ok(CanvasResizeMode::default());
    };
    CanvasResizeMode::from_name(s).ok_or_else(|| {
        EngineError::with_code(ErrorCode::BadInput, format!("unknown canvas resize mode `{s}`"))
            .with_remediation("Use `KeepTypographyPt` or `ProportionalScale`.")
            .with_details(json!({ "pointer": "/resize_mode", "resize_mode": s }))
    })
}

/// Compute a safe, finite, positive scale multiplier between `old_val` and `new_val`.
pub(crate) fn safe_scale_ratio(old_val: f64, new_val: f64) -> Result<f64, EngineError> {
    if !old_val.is_finite() || old_val <= 0.0 || !new_val.is_finite() || new_val <= 0.0 {
        return Err(EngineError::with_code(ErrorCode::BadInput, "canvas dimensions must be finite and positive before applying canvas preset"));
    }
    let ratio = new_val / old_val;
    if !ratio.is_finite() || ratio <= 0.0 {
        return Err(EngineError::with_code(ErrorCode::BadInput, "canvas preset resize scale factor overflowed finite floating-point range"));
    }
    Ok(ratio)
}

/// Multiply `value` by `factor`, returning `BadInput` if the product overflows to non-finite.
pub(crate) fn scale_finite(value: f64, factor: f64, field: &str) -> Result<f64, EngineError> {
    let scaled = value * factor;
    if !scaled.is_finite() {
        return Err(EngineError::with_code(ErrorCode::BadInput, format!("canvas resize caused non-finite overflow on `{field}`")));
    }
    Ok(scaled)
}

/// Scale a [`RectPt`] independently along horizontal and vertical axes, rejecting overflow.
pub(crate) fn scale_rect_pt(rect: RectPt, sx: f64, sy: f64) -> Result<RectPt, EngineError> {
    let x = scale_finite(rect.x, sx, "rect.x")?;
    let y = scale_finite(rect.y, sy, "rect.y")?;
    let width = scale_finite(rect.width, sx, "rect.width")?;
    let height = scale_finite(rect.height, sy, "rect.height")?;
    Ok(RectPt::new(x, y, width, height))
}

/// Resolve a source sheet ID (`DataSheet` or `ResultSheet`) from raw slices to its backing
/// [`curvebook_doc::DataSheet`], checking a non-failed result sheet's `analyzable_data` before
/// walking upstream sources and stopping with `None` if any traversed result sheet has
/// [`curvebook_doc::ResultStatus::Failed`].
pub(crate) fn resolve_source_data_sheet_slices<'a>(
    data_sheets: &'a [curvebook_doc::DataSheet],
    result_sheets: &'a [curvebook_doc::ResultSheet],
    source_id: &curvebook_doc::SheetId,
) -> Option<&'a curvebook_doc::DataSheet> {
    ProjectDocument::resolve_source_data_sheet_slices(data_sheets, result_sheets, source_id)
}

/// Resolve a graph or analysis source sheet ID (`DataSheet` or `ResultSheet`) to its backing
/// [`curvebook_doc::DataSheet`], checking a non-failed result sheet's `analyzable_data` before
/// walking upstream sources and stopping with `None` on [`curvebook_doc::ResultStatus::Failed`].
pub(crate) fn resolve_source_data_sheet<'a>(doc: &'a ProjectDocument, source_id: &curvebook_doc::SheetId) -> Option<&'a curvebook_doc::DataSheet> {
    doc.resolve_source_data_sheet(source_id)
}

/// Return `true` when `res` is an up-to-date, non-failed comparison result eligible to open
/// directly as a linked estimation plot (observations + contrasts) via `graph.create` (`R38.16`).
#[must_use]
pub fn result_is_estimation_graph_eligible(doc: &ProjectDocument, res: &curvebook_doc::ResultSheet) -> bool {
    if !res.is_computed_readable() || res.analyzable_data.is_some() {
        return false;
    }
    let Some(src_id) = res.analysis.source_sheet_id.as_ref() else {
        return false;
    };
    let Some(ds) = doc.resolve_source_data_sheet(src_id) else {
        return false;
    };
    if !matches!(ds.kind(), curvebook_doc::TableKind::Column | curvebook_doc::TableKind::MultipleVariables | curvebook_doc::TableKind::Grouped) {
        return false;
    }
    match &res.analysis.kind {
        curvebook_doc::AnalysisKind::TwoGroupComparison(tg) => !tg.method.is_one_sample(),
        curvebook_doc::AnalysisKind::OneWayAnova(_) => !res.pairwise_comparisons.is_empty(),
        _ => false,
    }
}

/// Choose the default [`curvebook_doc::EstimationComparisonMode`] when `graph.create` targets an
/// eligible comparison result without an explicit graph kind (`R38.16`).
pub(crate) fn estimation_graph_mode_for_result(
    doc: &ProjectDocument,
    data_id: &curvebook_doc::SheetId,
) -> Option<curvebook_doc::EstimationComparisonMode> {
    let res = doc.result_sheet(data_id)?;
    if !result_is_estimation_graph_eligible(doc, res) {
        return None;
    }
    match &res.analysis.kind {
        curvebook_doc::AnalysisKind::TwoGroupComparison(tg) => Some(if tg.method.is_paired() {
            curvebook_doc::EstimationComparisonMode::PairedRepeated
        } else {
            curvebook_doc::EstimationComparisonMode::Auto
        }),
        curvebook_doc::AnalysisKind::OneWayAnova(anova) => {
            let is_rm = matches!(
                anova.method,
                curvebook_doc::OneWayMethod::RepeatedMeasures { .. }
                    | curvebook_doc::OneWayMethod::LognormalRepeatedMeasures { .. }
                    | curvebook_doc::OneWayMethod::Friedman
            );
            if is_rm && res.pairwise_comparisons.len() == 1 {
                return Some(curvebook_doc::EstimationComparisonMode::PairedRepeated);
            }
            let shared = anova.multiplicity.effective_control_column().is_some()
                || res.pairwise_comparisons.first().is_some_and(|f| res.pairwise_comparisons.iter().all(|r| r.group_b == f.group_b));
            Some(if shared { curvebook_doc::EstimationComparisonMode::SharedControl } else { curvebook_doc::EstimationComparisonMode::Auto })
        }
        _ => None,
    }
}

pub(crate) fn resolve_graph_create_source_sheet<'a>(
    doc: &'a ProjectDocument,
    source_id: &curvebook_doc::SheetId,
) -> Result<(&'a curvebook_doc::DataSheet, Option<String>), EngineError> {
    if let Some(ds) = doc.data_sheet(source_id) {
        return Ok((ds, None));
    }
    let Some(initial_res) = doc.result_sheet(source_id) else {
        return Err(curvebook_doc::DocError::SheetNotFound { sheet_id: source_id.clone() }.into());
    };
    if let curvebook_doc::ResultStatus::Failed { code, ref message } = initial_res.status {
        return Err(EngineError::with_code(
            ErrorCode::Conflict,
            format!("cannot create graph from failed result sheet `{source_id}` ({code}): {message}"),
        )
        .with_remediation("Fix or recalculate the failed analysis before creating a graph from it."));
    }
    if let Some(ref analyzable) = initial_res.analyzable_data {
        return Ok((analyzable, None));
    }
    let res_title = initial_res.title().to_owned();
    let Some(mut cursor) = initial_res.analysis.source_sheet_id.clone() else {
        return Err(EngineError::with_code(ErrorCode::Conflict, format!("result sheet `{source_id}` is unlinked and has no upstream data sheet")));
    };
    let mut visited = std::collections::HashSet::new();
    visited.insert(source_id.clone());
    while visited.insert(cursor.clone()) {
        if let Some(ds) = doc.data_sheet(&cursor) {
            return Ok((ds, Some(res_title)));
        }
        if let Some(res) = doc.result_sheet(&cursor) {
            if let curvebook_doc::ResultStatus::Failed { code, ref message } = res.status {
                return Err(EngineError::with_code(
                    ErrorCode::Conflict,
                    format!("cannot create graph from `{source_id}`: upstream result sheet `{cursor}` failed ({code}): {message}"),
                )
                .with_remediation("Fix or recalculate the failed upstream analysis before creating a graph."));
            }
            if let Some(ref analyzable) = res.analyzable_data {
                return Ok((analyzable, Some(res_title)));
            }
            let Some(next_src) = res.analysis.source_sheet_id.clone() else {
                return Err(EngineError::with_code(
                    ErrorCode::Conflict,
                    format!("result sheet `{source_id}` has no upstream data sheet (upstream result `{cursor}` is unlinked)"),
                ));
            };
            cursor = next_src;
        } else {
            return Err(EngineError::with_code(
                ErrorCode::Conflict,
                format!("result sheet `{source_id}` has no upstream data sheet (source `{cursor}` is not a data or result sheet)"),
            ));
        }
    }
    Err(EngineError::with_code(ErrorCode::CycleDetected, format!("cyclic dependency detected while resolving upstream data sheet for `{source_id}`")))
}

pub(super) fn dataset_display_title(ds: &curvebook_doc::DataSheet, idx: usize) -> Option<&str> {
    ds.archetype.column_title(idx).map(str::trim).filter(|s| !s.is_empty())
}

fn validate_source_sheet_ref(
    doc: &curvebook_doc::ProjectDocument,
    graph_id: &curvebook_doc::SheetId,
    source_id: &curvebook_doc::SheetId,
    role: &str,
) -> Result<(), EngineError> {
    if source_id == graph_id {
        return Err(EngineError::with_code(
            ErrorCode::CycleDetected,
            format!("self-referential {role} `{source_id}` is not allowed on graph `{graph_id}`"),
        ));
    }
    match doc.sheet_section(source_id) {
        Some(curvebook_doc::SheetSection::Data | curvebook_doc::SheetSection::Analyses) => Ok(()),
        Some(_) => Err(EngineError::with_code(
            ErrorCode::BadInput,
            format!("{role} `{source_id}` on graph `{graph_id}` must reference a data or result sheet"),
        )),
        None => Err(curvebook_doc::DocError::SheetNotFound { sheet_id: source_id.clone() }.into()),
    }
}

fn validate_result_sheet_ref(
    doc: &curvebook_doc::ProjectDocument,
    graph_id: &curvebook_doc::SheetId,
    result_id: &curvebook_doc::SheetId,
    role: &str,
) -> Result<(), EngineError> {
    if result_id == graph_id {
        return Err(EngineError::with_code(
            ErrorCode::CycleDetected,
            format!("self-referential {role} `{result_id}` is not allowed on graph `{graph_id}`"),
        ));
    }
    let _ = crate::cmd::helpers::require_result_sheet(doc, result_id)?;
    Ok(())
}

pub(crate) fn validate_graph_spec_in_doc(
    doc: &curvebook_doc::ProjectDocument,
    graph_id: &curvebook_doc::SheetId,
    spec: &GraphSpec,
) -> Result<(), EngineError> {
    spec.validate()?;
    validate_source_sheet_ref(doc, graph_id, &spec.primary_source_sheet_id, "primary_source_sheet_id")?;
    for (idx, series) in spec.series.iter().enumerate() {
        validate_source_sheet_ref(doc, graph_id, &series.source_sheet_id, &format!("series[{idx}].source_sheet_id"))?;
        if let Some(ov) = &series.regression_overlay {
            validate_result_sheet_ref(doc, graph_id, &ov.result_sheet_id, &format!("series[{idx}].regression_overlay.result_sheet_id"))?;
        }
    }
    for (idx, cmp) in spec.comparisons.iter().enumerate() {
        validate_result_sheet_ref(doc, graph_id, &cmp.result_sheet_id, &format!("comparisons[{idx}].result_sheet_id"))?;
    }
    if let Some(cld) = &spec.compact_letter_display {
        validate_result_sheet_ref(doc, graph_id, &cld.result_sheet_id, "compact_letter_display.result_sheet_id")?;
    }
    for (idx, ann) in spec.annotations.iter().enumerate() {
        match ann {
            GraphAnnotation::EmbeddedResultTable { result_sheet_id, .. } | GraphAnnotation::ModelEquation { result_sheet_id, .. } => {
                validate_result_sheet_ref(doc, graph_id, result_sheet_id, &format!("annotations[{idx}].result_sheet_id"))?;
            }
            GraphAnnotation::EmbeddedImage { asset_id, .. } if doc.image_asset(asset_id).is_none() => {
                return Err(EngineError::with_code(ErrorCode::NotFound, format!("annotations[{idx}] image asset `{asset_id}` not found in project")));
            }
            _ => {}
        }
    }
    crate::dag::validate_inline_hook_refs(doc, graph_id, &spec.inline_hooks())?;
    crate::dag::validate_graph_spec_acyclic(doc, graph_id, spec)
}

pub(super) fn lookup_preset_strict(opt: &str) -> Result<&'static GraphPreset, EngineError> {
    find_graph_preset(opt).ok_or_else(|| {
        bad_input_ptr("/option_id", format!("unsupported graph `option_id` `{opt}`"))
            .with_remediation("Supply a supported `option_id` (such as `parts.donut`, `parts.pie`, `xy.scatter`, or `col.bar_replicates`).")
    })
}

fn parse_optional_error_bar_metric(val: Option<&Value>, pointer: &str, field_desc: &str) -> Result<Option<Option<ErrorBarMetric>>, EngineError> {
    let Some(v) = val else {
        return Ok(None);
    };
    if v.is_null() {
        return Ok(None);
    }
    if v.as_str().is_some_and(|s| s.trim().eq_ignore_ascii_case("none")) {
        return Ok(Some(None));
    }
    parse_serde_enum::<ErrorBarMetric>(v, field_desc).map(|m| Some(Some(m))).map_err(|err| bad_input_ptr(pointer, err.message()))
}

pub(super) fn parse_preset_options(params: &GraphSetKindParams) -> Result<GraphPresetOptions, EngineError> {
    let grouped_arrangement = params
        .grouped_arrangement
        .as_ref()
        .map(|v| parse_serde_enum::<GroupedArrangement>(v, "`grouped_arrangement`").map_err(|e| bad_input_ptr("/grouped_arrangement", e.message())))
        .transpose()?;
    let histogram_display_style = params
        .histogram_display_style
        .as_ref()
        .map(|v| {
            parse_serde_enum::<HistogramDisplayStyle>(v, "`histogram_display_style`")
                .map_err(|e| bad_input_ptr("/histogram_display_style", e.message()))
        })
        .transpose()?;
    let summary_measure = params
        .summary_measure
        .as_ref()
        .map(|v| parse_serde_enum::<SummaryMeasure>(v, "`summary_measure`").map_err(|e| bad_input_ptr("/summary_measure", e.message())))
        .transpose()?;
    let error_bar_metric = parse_optional_error_bar_metric(params.error_bar_metric.as_ref(), "/error_bar_metric", "`error_bar_metric`")?;
    let survival_metric = params
        .survival_metric
        .as_ref()
        .map(|v| parse_serde_enum::<SurvivalDisplayMetric>(v, "`survival_metric`").map_err(|e| bad_input_ptr("/survival_metric", e.message())))
        .transpose()?;
    let survival_error_display =
        parse_optional_error_bar_metric(params.survival_error_display.as_ref(), "/survival_error_display", "`survival_error_display`")?;
    Ok(GraphPresetOptions {
        grouped_arrangement,
        histogram_display_style,
        histogram_cumulative: params.histogram_cumulative,
        summary_measure,
        error_bar_metric,
        survival_metric,
        survival_staircase: params.survival_staircase,
        survival_error_display,
    })
}

fn clamp_positive_stroke(width_pt: f64) -> f64 {
    if width_pt > 0.0 { width_pt.max(0.25) } else { width_pt }
}

fn scale_stroke_or_clamp(width_pt: &mut f64, mode: CanvasResizeMode, scale_1d: f64, field: &str) -> Result<(), EngineError> {
    match mode {
        CanvasResizeMode::KeepTypographyPt => {
            *width_pt = clamp_positive_stroke(*width_pt);
            Ok(())
        }
        CanvasResizeMode::ProportionalScale => {
            *width_pt = scale_finite(*width_pt, scale_1d, field)?;
            Ok(())
        }
    }
}

fn resize_marker_style(marker: &mut MarkerStyle, mode: CanvasResizeMode, scale_1d: f64) -> Result<(), EngineError> {
    match mode {
        CanvasResizeMode::KeepTypographyPt => {
            marker.stroke_width_pt = clamp_positive_stroke(marker.stroke_width_pt);
            Ok(())
        }
        CanvasResizeMode::ProportionalScale => {
            marker.size_pt = scale_finite(marker.size_pt, scale_1d, "marker.size_pt")?;
            marker.stroke_width_pt = scale_finite(marker.stroke_width_pt, scale_1d, "marker.stroke_width_pt")?;
            Ok(())
        }
    }
}

fn resize_error_bar_spec(eb: &mut ErrorBarSpec, mode: CanvasResizeMode, scale_1d: f64) -> Result<(), EngineError> {
    if let Some(sw) = &mut eb.stroke_width_pt {
        scale_stroke_or_clamp(sw, mode, scale_1d, "error_bar.stroke_width_pt")?;
    }
    if mode == CanvasResizeMode::ProportionalScale
        && let Some(cw) = &mut eb.cap_width_pt
    {
        *cw = scale_finite(*cw, scale_1d, "error_bar.cap_width_pt")?;
    }
    Ok(())
}

fn resize_axis_spec(axis: &mut AxisSpec, mode: CanvasResizeMode, scale_1d: f64) -> Result<(), EngineError> {
    scale_stroke_or_clamp(&mut axis.stroke_width_pt, mode, scale_1d, "axis.stroke_width_pt")?;
    if mode == CanvasResizeMode::ProportionalScale {
        axis.gap_width_pt = scale_finite(axis.gap_width_pt, scale_1d, "axis.gap_width_pt")?;
    }
    for threshold in &mut axis.thresholds {
        scale_stroke_or_clamp(&mut threshold.stroke_width_pt, mode, scale_1d, "axis.threshold.stroke_width_pt")?;
    }
    Ok(())
}

fn resize_gdo(gdo: &mut GraphicalDataObject, mode: CanvasResizeMode, scale_1d: f64) -> Result<(), EngineError> {
    match gdo {
        GraphicalDataObject::ScatterAndLine { marker, line, .. } => {
            if let Some(m) = marker {
                resize_marker_style(m, mode, scale_1d)?;
            }
            if let Some(l) = line {
                scale_stroke_or_clamp(&mut l.stroke_width_pt, mode, scale_1d, "line.stroke_width_pt")?;
            }
        }
        GraphicalDataObject::BarWithReplicates { border_width_pt, .. } | GraphicalDataObject::FloatingBar { border_width_pt, .. } => {
            scale_stroke_or_clamp(border_width_pt, mode, scale_1d, "bar.border_width_pt")?;
        }
        GraphicalDataObject::AlignedDotPlot { marker, .. } => resize_marker_style(marker, mode, scale_1d)?,
        GraphicalDataObject::BeforeAfterLines { marker, stroke_width_pt, .. } => {
            if let Some(m) = marker {
                resize_marker_style(m, mode, scale_1d)?;
            }
            scale_stroke_or_clamp(stroke_width_pt, mode, scale_1d, "before_after.stroke_width_pt")?;
        }
        GraphicalDataObject::KaplanMeierStep { stroke_width_pt, .. } => {
            scale_stroke_or_clamp(stroke_width_pt, mode, scale_1d, "km.stroke_width_pt")?;
        }
        GraphicalDataObject::Raincloud { marker, .. } => {
            if let Some(m) = marker {
                resize_marker_style(m, mode, scale_1d)?;
            }
        }
        GraphicalDataObject::BoxAndWhisker { .. } | GraphicalDataObject::Violin { .. } | GraphicalDataObject::PartsOfWhole { .. } => {}
    }
    Ok(())
}

pub(crate) fn scale_locked_rect_pt(rect: RectPt, sx: f64, sy: f64) -> Result<(RectPt, f64), EngineError> {
    let u = sx.min(sy);
    let slot_x = scale_finite(rect.x, sx, "rect.x")?;
    let slot_y = scale_finite(rect.y, sy, "rect.y")?;
    let slot_w = scale_finite(rect.width, sx, "rect.width")?;
    let slot_h = scale_finite(rect.height, sy, "rect.height")?;
    let new_w = scale_finite(rect.width, u, "rect.width")?;
    let new_h = scale_finite(rect.height, u, "rect.height")?;
    let centered_x = slot_x + (slot_w - new_w) * 0.5;
    let centered_y = slot_y + (slot_h - new_h) * 0.5;
    Ok((RectPt::new(centered_x, centered_y, new_w, new_h), u))
}

fn scale_opt_positive(slot: &mut Option<f64>, scale: f64, field: &str) -> Result<(), EngineError> {
    if let Some(v) = slot.as_mut() {
        *v = scale_finite(*v, scale, field)?;
    }
    Ok(())
}

fn resize_figure_style_proportional(style: &mut curvebook_doc::FigureStyle, scale_1d: f64) -> Result<(), EngineError> {
    scale_opt_positive(&mut style.type_roles.title_pt, scale_1d, "figure_style.type_roles.title_pt")?;
    scale_opt_positive(&mut style.type_roles.axis_title_pt, scale_1d, "figure_style.type_roles.axis_title_pt")?;
    scale_opt_positive(&mut style.type_roles.tick_pt, scale_1d, "figure_style.type_roles.tick_pt")?;
    scale_opt_positive(&mut style.type_roles.legend_pt, scale_1d, "figure_style.type_roles.legend_pt")?;
    scale_opt_positive(&mut style.type_roles.annotation_pt, scale_1d, "figure_style.type_roles.annotation_pt")?;
    scale_opt_positive(&mut style.type_roles.dense_pt, scale_1d, "figure_style.type_roles.dense_pt")?;
    scale_opt_positive(&mut style.type_roles.badge_pt, scale_1d, "figure_style.type_roles.badge_pt")?;
    scale_opt_positive(&mut style.stroke_roles.axis_pt, scale_1d, "figure_style.stroke_roles.axis_pt")?;
    scale_opt_positive(&mut style.stroke_roles.tick_length_pt, scale_1d, "figure_style.stroke_roles.tick_length_pt")?;
    scale_opt_positive(&mut style.stroke_roles.error_bar_pt, scale_1d, "figure_style.stroke_roles.error_bar_pt")?;
    scale_opt_positive(&mut style.stroke_roles.error_cap_width_pt, scale_1d, "figure_style.stroke_roles.error_cap_width_pt")?;
    scale_opt_positive(&mut style.stroke_roles.data_line_pt, scale_1d, "figure_style.stroke_roles.data_line_pt")?;
    scale_opt_positive(&mut style.stroke_roles.fit_curve_pt, scale_1d, "figure_style.stroke_roles.fit_curve_pt")?;
    scale_opt_positive(&mut style.stroke_roles.reference_pt, scale_1d, "figure_style.stroke_roles.reference_pt")?;
    scale_opt_positive(&mut style.stroke_roles.grid_pt, scale_1d, "figure_style.stroke_roles.grid_pt")?;
    scale_opt_positive(&mut style.stroke_roles.arrow_pt, scale_1d, "figure_style.stroke_roles.arrow_pt")?;
    scale_opt_positive(&mut style.stroke_roles.leader_pt, scale_1d, "figure_style.stroke_roles.leader_pt")?;
    scale_opt_positive(&mut style.marker_role.diameter_pt, scale_1d, "figure_style.marker_role.diameter_pt")?;
    scale_opt_positive(&mut style.marker_role.outline_pt, scale_1d, "figure_style.marker_role.outline_pt")?;
    scale_opt_positive(&mut style.spacing.xs_pt, scale_1d, "figure_style.spacing.xs_pt")?;
    scale_opt_positive(&mut style.spacing.sm_pt, scale_1d, "figure_style.spacing.sm_pt")?;
    scale_opt_positive(&mut style.spacing.md_pt, scale_1d, "figure_style.spacing.md_pt")?;
    scale_opt_positive(&mut style.spacing.lg_pt, scale_1d, "figure_style.spacing.lg_pt")?;
    scale_opt_positive(&mut style.spacing.xl_pt, scale_1d, "figure_style.spacing.xl_pt")?;
    Ok(())
}

fn resize_graph_annotation(ann: &mut GraphAnnotation, mode: CanvasResizeMode, sx: f64, sy: f64, scale_1d: f64) -> Result<(), EngineError> {
    match ann {
        GraphAnnotation::TextBox { bounds_pt, .. } => {
            *bounds_pt = scale_rect_pt(*bounds_pt, sx, sy)?;
        }
        GraphAnnotation::EmbeddedResultTable { bounds_pt, style, .. } => {
            *bounds_pt = scale_rect_pt(*bounds_pt, sx, sy)?;
            if mode == CanvasResizeMode::ProportionalScale {
                style.font_size_pt = scale_finite(style.font_size_pt, scale_1d, "annotations.table.font_size_pt")?;
            }
        }
        GraphAnnotation::ModelEquation { bounds_pt, font_size_pt, .. } => {
            *bounds_pt = scale_rect_pt(*bounds_pt, sx, sy)?;
            if mode == CanvasResizeMode::ProportionalScale {
                *font_size_pt = scale_finite(*font_size_pt, scale_1d, "annotations.model_equation.font_size_pt")?;
            }
        }
        GraphAnnotation::LineOrArrow { start_pt, end_pt, width_pt, .. } => {
            start_pt.0 = scale_finite(start_pt.0, sx, "annotations.line.start_x")?;
            start_pt.1 = scale_finite(start_pt.1, sy, "annotations.line.start_y")?;
            end_pt.0 = scale_finite(end_pt.0, sx, "annotations.line.end_x")?;
            end_pt.1 = scale_finite(end_pt.1, sy, "annotations.line.end_y")?;
            if let Some(w) = width_pt.as_mut() {
                scale_stroke_or_clamp(w, mode, scale_1d, "annotations.line.width_pt")?;
            }
        }
        GraphAnnotation::Shape { bounds_pt, stroke_width_pt, .. } => {
            *bounds_pt = scale_rect_pt(*bounds_pt, sx, sy)?;
            scale_stroke_or_clamp(stroke_width_pt, mode, scale_1d, "annotations.shape.stroke_width_pt")?;
        }
        GraphAnnotation::EmbeddedImage { bounds_pt, lock_aspect_ratio, crop, border, .. } => {
            let (cx, cy) = if *lock_aspect_ratio {
                let (scaled, u) = scale_locked_rect_pt(*bounds_pt, sx, sy)?;
                *bounds_pt = scaled;
                (u, u)
            } else {
                *bounds_pt = scale_rect_pt(*bounds_pt, sx, sy)?;
                (sx, sy)
            };
            crop.left_pt = scale_finite(crop.left_pt, cx, "annotations.image.crop.left_pt")?;
            crop.right_pt = scale_finite(crop.right_pt, cx, "annotations.image.crop.right_pt")?;
            crop.top_pt = scale_finite(crop.top_pt, cy, "annotations.image.crop.top_pt")?;
            crop.bottom_pt = scale_finite(crop.bottom_pt, cy, "annotations.image.crop.bottom_pt")?;
            if let Some(b) = border {
                scale_stroke_or_clamp(&mut b.width_pt, mode, scale_1d, "annotations.image.border.width_pt")?;
            }
        }
    }
    Ok(())
}

pub(super) fn resize_graph_spec(spec: &mut GraphSpec, new_size: SizePt, mode: CanvasResizeMode) -> Result<(), EngineError> {
    let sx = safe_scale_ratio(spec.canvas_size_pt.width, new_size.width)?;
    let sy = safe_scale_ratio(spec.canvas_size_pt.height, new_size.height)?;
    let scale_1d = sx.min(sy);
    spec.canvas_size_pt = new_size;

    resize_axis_spec(&mut spec.x_axis, mode, scale_1d)?;
    resize_axis_spec(&mut spec.y_axis, mode, scale_1d)?;
    if let Some(y2) = &mut spec.y2_axis {
        resize_axis_spec(y2, mode, scale_1d)?;
    }

    for series in &mut spec.series {
        resize_gdo(&mut series.gdo, mode, scale_1d)?;
        if let Some(eb) = &mut series.y_error_bars {
            resize_error_bar_spec(eb, mode, scale_1d)?;
        }
        if let Some(eb) = &mut series.x_error_bars {
            resize_error_bar_spec(eb, mode, scale_1d)?;
        }
        if let Some((dx, dy)) = &mut series.direct_label_offset_pt {
            *dx = scale_finite(*dx, sx, "series.direct_label_offset_pt.x")?;
            *dy = scale_finite(*dy, sy, "series.direct_label_offset_pt.y")?;
        }
    }

    if let Some(mv) = &mut spec.multivariate {
        if let MultivariatePlotMode::CategoricalSummary { gdo, y_error_bars } = &mut mv.plot_mode {
            resize_gdo(gdo, mode, scale_1d)?;
            if let Some(eb) = y_error_bars {
                resize_error_bar_spec(eb, mode, scale_1d)?;
            }
        }
        if mode == CanvasResizeMode::ProportionalScale {
            match &mut mv.size {
                SizeChannelMapping::Constant { radius_pt } => {
                    *radius_pt = scale_finite(*radius_pt, scale_1d, "multivariate.size.radius_pt")?;
                }
                SizeChannelMapping::Variable { min_radius_pt, max_radius_pt, .. } => {
                    *min_radius_pt = scale_finite(*min_radius_pt, scale_1d, "multivariate.size.min_radius_pt")?;
                    *max_radius_pt = scale_finite(*max_radius_pt, scale_1d, "multivariate.size.max_radius_pt")?;
                }
            }
        }
    }

    for bracket in &mut spec.comparisons {
        scale_stroke_or_clamp(&mut bracket.stroke_width_pt, mode, scale_1d, "comparisons.stroke_width_pt")?;
        if mode == CanvasResizeMode::ProportionalScale {
            bracket.font_size_pt = scale_finite(bracket.font_size_pt, scale_1d, "comparisons.font_size_pt")?;
            if let Some(step) = &mut bracket.bracket_step_pt {
                *step = scale_finite(*step, scale_1d, "comparisons.bracket_step_pt")?;
            }
        }
    }
    if let Some(cld) = &mut spec.compact_letter_display
        && mode == CanvasResizeMode::ProportionalScale
    {
        cld.font_size_pt = scale_finite(cld.font_size_pt, scale_1d, "compact_letter_display.font_size_pt")?;
        if let Some(off) = &mut cld.offset_pt {
            *off = scale_finite(*off, scale_1d, "compact_letter_display.offset_pt")?;
        }
    }

    for ann in &mut spec.annotations {
        resize_graph_annotation(ann, mode, sx, sy, scale_1d)?;
    }

    for ov in &mut spec.point_overrides {
        if let Some(size) = &mut ov.size_pt
            && mode == CanvasResizeMode::ProportionalScale
        {
            *size = scale_finite(*size, scale_1d, "point_overrides.size_pt")?;
        }
        if let Some(bw) = &mut ov.border_width_pt {
            scale_stroke_or_clamp(bw, mode, scale_1d, "point_overrides.border_width_pt")?;
        }
    }

    if let Some((lx, ly)) = &mut spec.legend.position_pt {
        *lx = scale_finite(*lx, sx, "legend.position_pt.x")?;
        *ly = scale_finite(*ly, sy, "legend.position_pt.y")?;
    }
    if mode == CanvasResizeMode::ProportionalScale {
        resize_figure_style_proportional(&mut spec.figure_style, scale_1d)?;
    }
    Ok(())
}

pub(super) fn okabe_swatch(idx: usize) -> Rgba8 {
    PaletteId::OkabeIto.color_at(idx)
}

#[cfg(test)]
mod tests {
    use super::*;
    use curvebook_doc::{DataSheet, SubcolumnMode, TableArchetype, XyTable};

    #[test]
    fn resize_graph_spec_scales_direct_label_offset_pt() {
        let xy = XyTable::new(SubcolumnMode::Single, 2, 3).expect("xy table");
        let ds = DataSheet::new("d1", "D1", TableArchetype::Xy(xy)).expect("data sheet");
        let mut spec = GraphSpec::default_for_data_sheet(&ds);
        spec.canvas_size_pt = SizePt::new(360.0, 260.0);
        spec.legend.position_pt = Some((180.0, 130.0));
        spec.series[0].direct_label_offset_pt = Some((12.0, -8.0));
        spec.series[1].direct_label_offset_pt = None;

        resize_graph_spec(&mut spec, SizePt::new(720.0, 130.0), CanvasResizeMode::KeepTypographyPt).expect("keep typography resize");
        assert_eq!(spec.series[0].direct_label_offset_pt, Some((24.0, -4.0)));
        assert_eq!(spec.series[1].direct_label_offset_pt, None);
        assert_eq!(spec.legend.position_pt, Some((360.0, 65.0)));

        resize_graph_spec(&mut spec, SizePt::new(360.0, 260.0), CanvasResizeMode::ProportionalScale).expect("proportional resize");
        assert_eq!(spec.series[0].direct_label_offset_pt, Some((12.0, -8.0)));
        assert_eq!(spec.legend.position_pt, Some((180.0, 130.0)));
    }
}
