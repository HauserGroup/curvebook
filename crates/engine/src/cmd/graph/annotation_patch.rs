//! Annotation shorthand, specialized plot-spec (estimation/volcano/heatmap/histogram), and style-enum patchers.

use curvebook_doc::{
    AdditionalTick, AnnotationShapeKind, AxisThreshold, BootstrapCiMethod, BootstrapCiSpec, CategoricalTickSource, DiagnosticPlotKind,
    EquationDisplayMode, ErrorCode, EstimationComparisonMode, EstimationEffectSize, EstimationPlotSpec, FrequencyBinningRule, FrequencyOutputMode,
    GraphAnnotation, GraphAxisScale, GraphKind, GraphicalDataObject, HeatmapLabelSpec, HistogramBinAlignment, HistogramDisplayStyle,
    HistogramMultiSeriesMode, HistogramSpec, MAX_VOLCANO_AUTO_LABELS, MAX_VOLCANO_PINNED_LABEL_BYTES, MAX_VOLCANO_PINNED_LABELS,
    PairwiseComparisonRecord, ProjectDocument, RectPt, TickLabelFormat, VolcanoLabelMode, VolcanoLabelRank, VolcanoNsRenderMode, VolcanoSpec,
};
use curvebook_math::LogitDomain;
use curvebook_palette::{LineDashStyle, MarkerFillMode, MarkerShape, Rgba8};
use serde::Deserialize;
use serde_json::{Map, Value};

use super::helpers::{parse_rect_pt, parse_rgba8};
use crate::EngineError;
use crate::cmd::analysis::de_present_opt;
use crate::cmd::helpers::{bad_input, bad_input_ptr, de_some, deserialize_patch, parse_serde_enum, parse_sheet_id, require_result_sheet};
use crate::cmd::params::deserialize_strict;

fn ensure_annotation_keys(obj: &Map<String, Value>, allowed: &[&str], kind: &str) -> Result<(), EngineError> {
    for key in obj.keys() {
        if !allowed.contains(&key.as_str()) {
            return Err(bad_input_ptr(&format!("/{key}"), format!("unknown field `{key}` for `{kind}` annotation"))
                .with_remediation(format!("Allowed fields for `{kind}` annotations: {}.", allowed.join(", "))));
        }
    }
    Ok(())
}

fn opt_ann_f64(obj: &Map<String, Value>, key: &str, default: f64) -> Result<f64, EngineError> {
    crate::cmd::params::opt_finite_f64_or(obj, key, default)
}

fn opt_ann_bool(obj: &Map<String, Value>, key: &str, default: bool) -> Result<bool, EngineError> {
    match obj.get(key) {
        None | Some(Value::Null) => Ok(default),
        Some(v) => v.as_bool().ok_or_else(|| bad_input_ptr(&format!("/{key}"), format!("`{key}` must be a boolean"))),
    }
}

fn opt_ann_str<'a>(obj: &'a Map<String, Value>, key: &str) -> Result<Option<&'a str>, EngineError> {
    match obj.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => v.as_str().map(Some).ok_or_else(|| bad_input_ptr(&format!("/{key}"), format!("`{key}` must be a string"))),
    }
}

pub(super) fn parse_annotation_shorthand(doc: &ProjectDocument, params: &Value) -> Result<GraphAnnotation, EngineError> {
    let obj = params.as_object().ok_or_else(|| bad_input("annotation parameters must be an object"))?;
    let kind = opt_ann_str(obj, "kind")?.unwrap_or("text").trim().to_ascii_lowercase();
    match kind.as_str() {
        "text" | "text_box" | "textbox" => {
            ensure_annotation_keys(obj, &["kind", "text", "bounds_pt", "x_pt", "y_pt", "width_pt", "height_pt", "bordered"], &kind)?;
            if obj.get("bounds_pt").is_some_and(|v| !v.is_null()) {
                for key in ["x_pt", "y_pt", "width_pt", "height_pt"] {
                    if obj.get(key).is_some_and(|v| !v.is_null()) {
                        return Err(bad_input_ptr(&format!("/{key}"), format!("`{key}` cannot be combined with `bounds_pt`")));
                    }
                }
            }
            let markdown = opt_ann_str(obj, "text")?.ok_or_else(|| EngineError::with_code(ErrorCode::BadInput, "missing `text`"))?.to_owned();
            let bounds_pt = parse_rect_pt(
                obj.get("bounds_pt").filter(|v| !v.is_null()),
                RectPt::new(
                    opt_ann_f64(obj, "x_pt", 100.0)?,
                    opt_ann_f64(obj, "y_pt", 80.0)?,
                    opt_ann_f64(obj, "width_pt", 120.0)?,
                    opt_ann_f64(obj, "height_pt", 28.0)?,
                ),
            )?;
            let bordered = opt_ann_bool(obj, "bordered", false)?;
            Ok(GraphAnnotation::TextBox { bounds_pt, markdown, bordered })
        }
        "line" | "arrow" => {
            ensure_annotation_keys(obj, &["kind", "start_pt", "end_pt", "arrowhead", "dash", "color", "width_pt"], &kind)?;
            let start_pt = parse_pair_f64(obj.get("start_pt").filter(|v| !v.is_null()), (40.0, 40.0))?;
            let end_pt = parse_pair_f64(obj.get("end_pt").filter(|v| !v.is_null()), (140.0, 40.0))?;
            let arrowhead = opt_ann_bool(obj, "arrowhead", kind == "arrow")?;
            let dash = obj.get("dash").filter(|v| !v.is_null()).map(parse_line_dash_style).transpose()?.unwrap_or(LineDashStyle::Solid);
            let color = obj.get("color").filter(|v| !v.is_null()).map(parse_rgba8).transpose()?.unwrap_or(Rgba8::BLACK);
            let width_pt = if let Some(v) = obj.get("width_pt").filter(|v| !v.is_null()) {
                let w = v
                    .as_f64()
                    .filter(|x| x.is_finite() && *x > 0.0)
                    .ok_or_else(|| bad_input_ptr("/width_pt", "`width_pt` must be a finite positive number"))?;
                Some(w)
            } else {
                None
            };
            Ok(GraphAnnotation::LineOrArrow { start_pt, end_pt, arrowhead, dash, color, width_pt })
        }
        "shape" | "rect" | "ellipse" => {
            ensure_annotation_keys(obj, &["kind", "shape", "bounds_pt", "stroke_color", "fill_color", "stroke_width_pt", "dash"], &kind)?;
            let shape_raw = opt_ann_str(obj, "shape")?.unwrap_or(if kind == "ellipse" { "ellipse" } else { "rectangle" });
            let shape_kind = match shape_raw.trim().to_ascii_lowercase().as_str() {
                "rectangle" | "rect" => AnnotationShapeKind::Rectangle,
                "ellipse" | "circle" => AnnotationShapeKind::Ellipse,
                "rounded_rectangle" | "rounded" => AnnotationShapeKind::RoundedRectangle,
                other => {
                    return Err(bad_input_ptr(
                        "/shape",
                        format!("unknown annotation shape `{other}`; use `rectangle`, `rounded_rectangle`, or `ellipse`"),
                    ));
                }
            };
            let bounds_pt = parse_rect_pt(obj.get("bounds_pt").filter(|v| !v.is_null()), RectPt::new(60.0, 60.0, 80.0, 40.0))?;
            let stroke_color = obj.get("stroke_color").filter(|v| !v.is_null()).map(parse_rgba8).transpose()?.unwrap_or(Rgba8::BLACK);
            let fill_color = obj.get("fill_color").filter(|v| !v.is_null()).map(parse_rgba8).transpose()?;
            let stroke_width_pt = opt_ann_f64(obj, "stroke_width_pt", 1.0)?;
            if !stroke_width_pt.is_finite() || stroke_width_pt < 0.0 {
                return Err(bad_input_ptr("/stroke_width_pt", "`stroke_width_pt` must be a finite non-negative number"));
            }
            let dash = obj.get("dash").filter(|v| !v.is_null()).map(parse_line_dash_style).transpose()?.unwrap_or(LineDashStyle::Solid);
            Ok(GraphAnnotation::Shape { kind: shape_kind, bounds_pt, stroke_color, stroke_width_pt, dash, fill_color })
        }
        "table" | "embedded_result_table" | "result_table" => {
            ensure_annotation_keys(obj, &["kind", "result_sheet_id", "bounds_pt", "tab_id"], &kind)?;
            let raw_res =
                opt_ann_str(obj, "result_sheet_id")?.ok_or_else(|| EngineError::with_code(ErrorCode::BadInput, "missing `result_sheet_id`"))?;
            let res_id = parse_sheet_id(raw_res)?;
            let _ = require_result_sheet(doc, &res_id)?;
            let bounds_pt = parse_rect_pt(obj.get("bounds_pt").filter(|v| !v.is_null()), RectPt::new(180.0, 40.0, 180.0, 90.0))?;
            let tab_id = opt_ann_str(obj, "tab_id")?.map(str::to_owned);
            Ok(GraphAnnotation::EmbeddedResultTable {
                result_sheet_id: res_id,
                tab_id,
                bounds_pt,
                selected_rows: None,
                selected_cols: None,
                style: curvebook_doc::EmbeddedTableStyle::default(),
            })
        }
        "equation" | "model_equation" => {
            ensure_annotation_keys(obj, &["kind", "result_sheet_id", "data_set_index", "mode", "bounds_pt", "font_size_pt", "bordered"], &kind)?;
            let raw_res =
                opt_ann_str(obj, "result_sheet_id")?.ok_or_else(|| EngineError::with_code(ErrorCode::BadInput, "missing `result_sheet_id`"))?;
            let res_id = parse_sheet_id(raw_res)?;
            let _ = require_result_sheet(doc, &res_id)?;
            let data_set_index = match obj.get("data_set_index") {
                Some(v) if !v.is_null() => {
                    let raw =
                        v.as_u64().ok_or_else(|| EngineError::with_code(ErrorCode::BadInput, "`data_set_index` must be a non-negative integer"))?;
                    usize::try_from(raw).map_err(|_| EngineError::with_code(ErrorCode::BadInput, "`data_set_index` out of range"))?
                }
                _ => 0,
            };
            let mode = match opt_ann_str(obj, "mode")?.map(|s| s.trim().to_ascii_lowercase()).as_deref() {
                None | Some("substituted") => EquationDisplayMode::Substituted,
                Some("symbolic") => EquationDisplayMode::Symbolic,
                Some(other) => {
                    return Err(EngineError::with_code(
                        ErrorCode::BadInput,
                        format!("unknown model equation mode `{other}`; use `substituted` or `symbolic`"),
                    ));
                }
            };
            let bounds_pt = parse_rect_pt(obj.get("bounds_pt").filter(|v| !v.is_null()), RectPt::new(60.0, 48.0, 220.0, 44.0))?;
            let font_size_pt = opt_ann_f64(obj, "font_size_pt", 10.0)?;
            if !font_size_pt.is_finite() || font_size_pt <= 0.0 {
                return Err(EngineError::with_code(ErrorCode::BadInput, "`font_size_pt` must be positive and finite"));
            }
            let bordered = opt_ann_bool(obj, "bordered", true)?;
            Ok(GraphAnnotation::ModelEquation { result_sheet_id: res_id, data_set_index, mode, bounds_pt, font_size_pt, bordered })
        }
        other => Err(EngineError::with_code(ErrorCode::BadInput, format!("unknown annotation kind `{other}`"))),
    }
}

pub(super) fn resolve_group_index(val: &Value, comparisons: &[PairwiseComparisonRecord]) -> Result<usize, EngineError> {
    if let Some(raw) = val.as_u64() {
        return usize::try_from(raw).map_err(|_| EngineError::with_code(ErrorCode::BadInput, "group index out of bounds"));
    }
    if let Some(label) = val.as_str() {
        for cmp in comparisons {
            if cmp.label_a == label {
                return Ok(cmp.group_a);
            }
            if cmp.label_b == label {
                return Ok(cmp.group_b);
            }
        }
        return Err(EngineError::with_code(ErrorCode::NotFound, format!("unknown comparison group label `{label}`")));
    }
    Err(EngineError::with_code(ErrorCode::BadInput, "group specifier must be integer index or group label"))
}

fn parse_pair_f64(val: Option<&Value>, def: (f64, f64)) -> Result<(f64, f64), EngineError> {
    let Some(v) = val else {
        return Ok(def);
    };
    if let Some([x_v, y_v]) = v.as_array().map(Vec::as_slice) {
        let x = x_v.as_f64().ok_or_else(|| EngineError::with_code(ErrorCode::BadInput, "point x must be f64"))?;
        let y = y_v.as_f64().ok_or_else(|| EngineError::with_code(ErrorCode::BadInput, "point y must be f64"))?;
        return Ok((x, y));
    }
    if let Some(obj) = v.as_object() {
        for key in obj.keys() {
            if key != "x" && key != "y" {
                return Err(bad_input(format!("unknown field `{key}` in `(x, y)` point object")));
            }
        }
        if let (Some(x), Some(y)) = (obj.get("x").and_then(Value::as_f64), obj.get("y").and_then(Value::as_f64)) {
            return Ok((x, y));
        }
    }
    Err(EngineError::with_code(ErrorCode::BadInput, "invalid `(x, y)` point"))
}

pub(super) fn parse_graph_kind(val: &Value) -> Result<GraphKind, EngineError> {
    parse_serde_enum::<GraphKind>(val, "graph `kind`")
        .or_else(|_| parse_serde_enum::<DiagnosticPlotKind>(val, "graph `kind`").map(GraphKind::Diagnostic))
}

pub(super) fn parse_axis_scale(val: &Value) -> Result<GraphAxisScale, EngineError> {
    if let Ok(scale) = parse_serde_enum::<GraphAxisScale>(val, "axis `scale`") {
        return Ok(scale);
    }
    match val.as_str().map(|s| s.trim().to_ascii_lowercase()).as_deref() {
        Some("log") => Ok(GraphAxisScale::Log10),
        Some("probability") => Ok(GraphAxisScale::Probit),
        Some("logit" | "logit_percent") => Ok(GraphAxisScale::Logit(LogitDomain::Percent)),
        Some("logit_proportion") => Ok(GraphAxisScale::Logit(LogitDomain::Proportion)),
        _ => Err(bad_input(format!("invalid axis `scale`: {val}"))),
    }
}

pub(super) fn parse_tick_format(val: &Value) -> Result<TickLabelFormat, EngineError> {
    parse_serde_enum::<TickLabelFormat>(val, "`tick_format`")
        .or_else(|_| parse_serde_enum::<CategoricalTickSource>(val, "`tick_format`").map(TickLabelFormat::Categorical))
}

use crate::cmd::params::parse_finite_f64;

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct EstimationBootstrapPatch {
    #[serde(default, deserialize_with = "de_some")]
    method: Option<Value>,
    #[serde(default, deserialize_with = "de_some")]
    resamples: Option<u32>,
    #[serde(default, deserialize_with = "de_some")]
    seed: Option<u64>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct EstimationPlotPatch {
    #[serde(default, deserialize_with = "de_some")]
    effect_size: Option<Value>,
    #[serde(default, deserialize_with = "de_some")]
    comparison_mode: Option<Value>,
    #[serde(default, deserialize_with = "de_some")]
    show_bootstrap_curve: Option<bool>,
    #[serde(default, deserialize_with = "de_some")]
    paired_lines: Option<bool>,
    #[serde(default, deserialize_with = "de_some")]
    bootstrap: Option<Value>,
}

pub(super) fn parse_estimation_plot_spec(val: &Value, mut out: EstimationPlotSpec) -> Result<EstimationPlotSpec, EngineError> {
    let patch: EstimationPlotPatch = deserialize_patch(val, "`estimation`")?;
    if let Some(ref v) = patch.effect_size {
        out.effect_size = parse_serde_enum::<EstimationEffectSize>(v, "estimation `effect_size`")?;
    }
    if let Some(ref v) = patch.comparison_mode {
        out.comparison_mode = parse_serde_enum::<EstimationComparisonMode>(v, "estimation `comparison_mode`")?;
    }
    apply_opt!(
        patch.show_bootstrap_curve => out.show_bootstrap_curve,
        patch.paired_lines => out.paired_lines,
    );
    if let Some(ref bv) = patch.bootstrap {
        let bp: EstimationBootstrapPatch = deserialize_patch(bv, "`estimation.bootstrap`")?;
        if let Some(ref mv) = bp.method {
            out.bootstrap.method = parse_serde_enum::<BootstrapCiMethod>(mv, "estimation.bootstrap `method`")?;
        }
        if let Some(r) = bp.resamples {
            if !(BootstrapCiSpec::MIN_RESAMPLES..=BootstrapCiSpec::MAX_RESAMPLES).contains(&r) {
                return Err(bad_input("estimation.bootstrap `resamples` must lie in [200, 50000]"));
            }
            out.bootstrap.resamples = r;
        }
        if let Some(s) = bp.seed {
            if s > BootstrapCiSpec::MAX_SEED {
                return Err(bad_input("estimation.bootstrap `seed` exceeds MAX_SEED"));
            }
            out.bootstrap.seed = s;
        }
    }
    Ok(out)
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct VolcanoPatch {
    #[serde(default, deserialize_with = "de_present_opt")]
    p_threshold: Option<Option<f64>>,
    #[serde(default, deserialize_with = "de_present_opt")]
    fc_lower: Option<Option<f64>>,
    #[serde(default, deserialize_with = "de_present_opt")]
    fc_upper: Option<Option<f64>>,
    #[serde(default, deserialize_with = "de_some")]
    label_mode: Option<Value>,
    #[serde(default, deserialize_with = "de_some")]
    label_rank_by: Option<Value>,
    #[serde(default, deserialize_with = "de_some")]
    top_n_labels: Option<u16>,
    #[serde(default, deserialize_with = "de_some")]
    pinned_labels: Option<Vec<String>>,
    #[serde(default, deserialize_with = "de_present_opt")]
    up_color: Option<Option<Value>>,
    #[serde(default, deserialize_with = "de_present_opt")]
    down_color: Option<Option<Value>>,
    #[serde(default, deserialize_with = "de_present_opt")]
    ns_color: Option<Option<Value>>,
    #[serde(default, deserialize_with = "de_some")]
    ns_alpha: Option<f64>,
    #[serde(default, deserialize_with = "de_some")]
    show_hit_counts: Option<bool>,
    #[serde(default, deserialize_with = "de_some")]
    ns_render_mode: Option<Value>,
}

pub(super) fn parse_volcano_spec(val: &Value, mut out: VolcanoSpec) -> Result<VolcanoSpec, EngineError> {
    let patch: VolcanoPatch = deserialize_patch(val, "`volcano`")?;
    if let Some(p_opt) = patch.p_threshold {
        if let Some(p) = p_opt
            && (!p.is_finite() || p <= 0.0 || p >= 1.0)
        {
            return Err(bad_input("volcano `p_threshold` must be finite and strictly in (0, 1)"));
        }
        out.p_threshold = p_opt;
    }
    if let Some(lo_opt) = patch.fc_lower {
        if let Some(lo) = lo_opt
            && !lo.is_finite()
        {
            return Err(bad_input("volcano `fc_lower` must be finite"));
        }
        out.fc_lower = lo_opt;
    }
    if let Some(hi_opt) = patch.fc_upper {
        if let Some(hi) = hi_opt
            && !hi.is_finite()
        {
            return Err(bad_input("volcano `fc_upper` must be finite"));
        }
        out.fc_upper = hi_opt;
    }
    if let (Some(lo), Some(hi)) = (out.fc_lower, out.fc_upper)
        && lo > hi
    {
        return Err(bad_input("volcano `fc_lower` must not exceed `fc_upper`"));
    }
    if let Some(ref v) = patch.label_mode {
        out.label_mode = parse_serde_enum::<VolcanoLabelMode>(v, "volcano `label_mode`")?;
    }
    if let Some(ref v) = patch.label_rank_by {
        out.label_rank_by = parse_serde_enum::<VolcanoLabelRank>(v, "volcano `label_rank_by`")?;
    }
    if let Some(top_n) = patch.top_n_labels {
        if top_n > MAX_VOLCANO_AUTO_LABELS {
            return Err(bad_input("volcano `top_n_labels` must not exceed 50"));
        }
        out.top_n_labels = top_n;
    }
    if let Some(pinned) = patch.pinned_labels {
        if pinned.len() > MAX_VOLCANO_PINNED_LABELS {
            return Err(bad_input("volcano `pinned_labels` exceeds maximum 64 entries"));
        }
        let mut clean = Vec::with_capacity(pinned.len());
        for lbl in pinned {
            let trimmed = lbl.trim();
            if trimmed.is_empty() || trimmed.len() > MAX_VOLCANO_PINNED_LABEL_BYTES {
                return Err(bad_input("volcano `pinned_labels` entries must be non-empty and <= 128 bytes"));
            }
            clean.push(trimmed.to_owned());
        }
        out.pinned_labels = clean;
    }
    if let Some(c_opt) = patch.up_color {
        out.up_color = c_opt.as_ref().map(parse_rgba8).transpose()?;
    }
    if let Some(c_opt) = patch.down_color {
        out.down_color = c_opt.as_ref().map(parse_rgba8).transpose()?;
    }
    if let Some(c_opt) = patch.ns_color {
        out.ns_color = c_opt.as_ref().map(parse_rgba8).transpose()?;
    }
    if let Some(alpha) = patch.ns_alpha {
        if !alpha.is_finite() || !(0.05..=1.0).contains(&alpha) {
            return Err(bad_input("volcano `ns_alpha` must be finite and in [0.05, 1.0]"));
        }
        out.ns_alpha = alpha as f32;
    }
    apply_opt!(patch.show_hit_counts => out.show_hit_counts);
    if let Some(ref v) = patch.ns_render_mode {
        out.ns_render_mode = parse_serde_enum::<VolcanoNsRenderMode>(v, "volcano `ns_render_mode`")?;
    }
    Ok(out)
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct HeatmapLabelPatch {
    #[serde(default, deserialize_with = "de_some")]
    annotate_cells: Option<bool>,
    #[serde(default, deserialize_with = "de_some")]
    cell_gap_pt: Option<f64>,
    #[serde(default, alias = "row_mode", deserialize_with = "de_some")]
    row_labels: Option<Value>,
    #[serde(default, alias = "column_mode", deserialize_with = "de_some")]
    column_labels: Option<Value>,
    #[serde(default, deserialize_with = "de_some")]
    column_angle: Option<Value>,
}

pub(super) fn parse_heatmap_label_spec(val: &Value, mut out: HeatmapLabelSpec) -> Result<HeatmapLabelSpec, EngineError> {
    let patch: HeatmapLabelPatch = deserialize_patch(val, "`heatmap_labels`")?;
    apply_opt!(patch.annotate_cells => out.annotate_cells);
    if let Some(gap) = patch.cell_gap_pt {
        if !gap.is_finite() || !(0.0..=12.0).contains(&gap) {
            return Err(bad_input_ptr("/heatmap_labels/cell_gap_pt", "heatmap `cell_gap_pt` must be finite and in [0.0, 12.0]"));
        }
        out.cell_gap_pt = gap;
    }
    if let Some(ref rv) = patch.row_labels {
        out.row_labels = parse_serde_enum(rv, "heatmap `row_labels`")?;
    }
    if let Some(ref cv) = patch.column_labels {
        out.column_labels = parse_serde_enum(cv, "heatmap `column_labels`")?;
    }
    if let Some(ref av) = patch.column_angle {
        out.column_angle = parse_serde_enum(av, "heatmap `column_angle`")?;
    }
    Ok(out)
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct HistogramSpecPatch {
    #[serde(default, deserialize_with = "de_some")]
    display_style: Option<Value>,
    #[serde(default, deserialize_with = "de_some")]
    bin_alignment: Option<Value>,
    #[serde(default, deserialize_with = "de_some")]
    cumulative: Option<bool>,
    #[serde(default, deserialize_with = "de_some")]
    show_gaussian_overlay: Option<bool>,
    #[serde(default, deserialize_with = "de_some")]
    multi_series_mode: Option<Value>,
    #[serde(default, deserialize_with = "de_some")]
    bar_alpha: Option<f64>,
    #[serde(default, deserialize_with = "de_some")]
    binning_rule: Option<Value>,
    #[serde(default, deserialize_with = "de_some")]
    output_mode: Option<Value>,
}

pub(super) fn parse_histogram_spec(val: &Value, mut out: HistogramSpec) -> Result<HistogramSpec, EngineError> {
    let patch: HistogramSpecPatch = deserialize_patch(val, "`histogram`")?;
    if let Some(ref v) = patch.display_style {
        out.display_style = parse_serde_enum::<HistogramDisplayStyle>(v, "histogram `display_style`")?;
    }
    if let Some(ref v) = patch.bin_alignment {
        out.bin_alignment = parse_serde_enum::<HistogramBinAlignment>(v, "histogram `bin_alignment`")?;
    }
    apply_opt!(
        patch.cumulative => out.cumulative,
        patch.show_gaussian_overlay => out.show_gaussian_overlay,
    );
    if let Some(ref v) = patch.multi_series_mode {
        out.multi_series_mode = parse_serde_enum::<HistogramMultiSeriesMode>(v, "histogram `multi_series_mode`")?;
    }
    if let Some(alpha) = patch.bar_alpha {
        if !alpha.is_finite() || !(0.05..=1.0).contains(&alpha) {
            return Err(bad_input("histogram `bar_alpha` must be finite and in [0.05, 1.0]"));
        }
        out.bar_alpha = alpha as f32;
    }
    if let Some(ref v) = patch.binning_rule {
        out.binning_rule = if v.is_object() {
            deserialize_strict(v, "/histogram/binning_rule")?
        } else {
            parse_serde_enum::<FrequencyBinningRule>(v, "histogram `binning_rule`")?
        };
    }
    if let Some(ref v) = patch.output_mode {
        out.output_mode = parse_serde_enum::<FrequencyOutputMode>(v, "histogram `output_mode`")?;
    }
    match (patch.cumulative, patch.output_mode.is_some()) {
        (Some(cum), false) => {
            out.output_mode = out.output_mode.with_cumulative(cum);
        }
        (None, true) => {
            out.cumulative = out.output_mode.is_cumulative();
        }
        (Some(cum), true) => {
            if cum != out.output_mode.is_cumulative() {
                return Err(bad_input_ptr(
                    "/histogram/cumulative",
                    format!("conflicting histogram `cumulative: {cum}` and `output_mode: {:?}`", out.output_mode),
                ));
            }
            out.cumulative = cum;
        }
        (None, false) => {}
    }
    Ok(out)
}

pub(in crate::cmd) fn is_default_frequency_y_title(title: &str) -> bool {
    matches!(
        title.trim(),
        "Number of values"
            | "Relative frequency"
            | "Percentage (%)"
            | "Density"
            | "Cumulative count"
            | "Cumulative frequency"
            | "Cumulative percentage (%)"
    )
}

pub(super) fn parse_alpha_byte(val: &Value) -> Result<u8, EngineError> {
    if let Some(u) = val.as_u64() {
        if u <= 1 {
            return Ok(if u == 1 { 255 } else { 0 });
        }
        return u8::try_from(u).map_err(|_| EngineError::with_code(ErrorCode::BadInput, "`alpha` integer must be in 0..=255"));
    }
    let f = parse_finite_f64(val, "`alpha`")?;
    if !(0.0..=1.0).contains(&f) {
        return Err(EngineError::with_code(ErrorCode::BadInput, "`alpha` float must be in 0.0..=1.0"));
    }
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    Ok((f * 255.0).round() as u8)
}

pub(super) fn apply_alpha_to_gdo(gdo: &mut GraphicalDataObject, alpha: u8) {
    match gdo {
        GraphicalDataObject::ScatterAndLine { marker, line, area_fill, .. } => {
            if let Some(m) = marker {
                m.fill_color = m.fill_color.with_alpha(alpha);
            }
            if let Some(l) = line {
                l.color = l.color.with_alpha(alpha);
            }
            if let Some(af) = area_fill {
                af.fill_color = af.fill_color.with_alpha(alpha);
            }
        }
        GraphicalDataObject::BarWithReplicates { fill_color, .. }
        | GraphicalDataObject::BoxAndWhisker { fill_color, .. }
        | GraphicalDataObject::Violin { fill_color, .. }
        | GraphicalDataObject::FloatingBar { fill_color, .. } => *fill_color = fill_color.with_alpha(alpha),
        GraphicalDataObject::Raincloud { fill_color, marker, .. } => {
            *fill_color = fill_color.with_alpha(alpha);
            if let Some(m) = marker {
                m.fill_color = m.fill_color.with_alpha(alpha);
            }
        }
        GraphicalDataObject::AlignedDotPlot { marker, .. } => marker.fill_color = marker.fill_color.with_alpha(alpha),
        GraphicalDataObject::BeforeAfterLines { line_color, .. } | GraphicalDataObject::KaplanMeierStep { line_color, .. } => {
            *line_color = line_color.with_alpha(alpha);
        }
        GraphicalDataObject::PartsOfWhole { .. } => {}
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct AxisThresholdPatch {
    value: f64,
    #[serde(default)]
    shade_to: Option<f64>,
    #[serde(default)]
    label: Option<String>,
    #[serde(default, deserialize_with = "de_some")]
    color: Option<Value>,
    #[serde(default, deserialize_with = "de_some")]
    dash_style: Option<Value>,
    #[serde(default, deserialize_with = "de_some")]
    stroke_width_pt: Option<f64>,
}

pub(super) fn parse_axis_threshold(val: &Value) -> Result<AxisThreshold, EngineError> {
    let patch: AxisThresholdPatch = deserialize_patch(val, "threshold")?;
    if !patch.value.is_finite() {
        return Err(bad_input_ptr("/value", "threshold `value` must be finite"));
    }
    if patch.shade_to.is_some_and(|v| !v.is_finite()) {
        return Err(bad_input_ptr("/shade_to", "threshold `shade_to` must be finite"));
    }
    let stroke_width_pt = patch.stroke_width_pt.unwrap_or(1.0);
    if !stroke_width_pt.is_finite() || stroke_width_pt < 0.0 {
        return Err(bad_input_ptr("/stroke_width_pt", "`stroke_width_pt` must be a finite non-negative number"));
    }
    Ok(AxisThreshold {
        value: patch.value,
        shade_to: patch.shade_to,
        color: patch.color.as_ref().map(parse_rgba8).transpose()?.unwrap_or_else(|| Rgba8::rgb(120, 120, 120)),
        dash_style: patch.dash_style.as_ref().map(parse_line_dash_style).transpose()?.unwrap_or(LineDashStyle::Dashed),
        stroke_width_pt,
        label: patch.label,
    })
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct AdditionalTickPatch {
    value: f64,
    #[serde(default)]
    label: Option<String>,
    #[serde(default)]
    draw_gridline: bool,
}

pub(super) fn parse_additional_ticks(val: &Value) -> Result<Vec<AdditionalTick>, EngineError> {
    let arr = val.as_array().ok_or_else(|| EngineError::with_code(ErrorCode::BadInput, "`ticks` must be an array"))?;
    arr.iter()
        .map(|item| {
            let patch: AdditionalTickPatch = deserialize_patch(item, "additional tick")?;
            Ok(AdditionalTick { value: patch.value, label: patch.label, draw_gridline: patch.draw_gridline })
        })
        .collect()
}

pub(super) fn parse_marker_shape(val: &Value) -> Result<MarkerShape, EngineError> {
    if let Ok(s) = parse_serde_enum::<MarkerShape>(val, "marker `shape`") {
        return Ok(s);
    }
    match val.as_str().map(|s| s.trim().to_ascii_lowercase()).as_deref() {
        Some("triangle") => Ok(MarkerShape::TriangleUp),
        Some("x") => Ok(MarkerShape::Cross),
        _ => Err(bad_input(format!("invalid marker `shape`: {val}"))),
    }
}

pub(super) fn parse_marker_fill_mode(val: &Value) -> Result<MarkerFillMode, EngineError> {
    if let Ok(f) = parse_serde_enum::<MarkerFillMode>(val, "marker `fill_mode`") {
        return Ok(f);
    }
    match val.as_str().map(|s| s.trim().to_ascii_lowercase()).as_deref() {
        Some("solid") => Ok(MarkerFillMode::Filled),
        Some("hollow") => Ok(MarkerFillMode::Open),
        Some("semi_top") => Ok(MarkerFillMode::SemiFilledTop),
        Some("semi_bottom") => Ok(MarkerFillMode::SemiFilledBottom),
        Some("semi_left") => Ok(MarkerFillMode::SemiFilledLeft),
        Some("semi_right") => Ok(MarkerFillMode::SemiFilledRight),
        _ => Err(bad_input(format!("invalid marker `fill_mode`: {val}"))),
    }
}

pub(crate) fn parse_line_dash_style(val: &Value) -> Result<LineDashStyle, EngineError> {
    if let Ok(d) = parse_serde_enum::<LineDashStyle>(val, "`dash_style`") {
        return Ok(d);
    }
    match val.as_str().map(|s| s.trim().to_ascii_lowercase()).as_deref() {
        Some("dash") => Ok(LineDashStyle::Dashed),
        Some("dot") => Ok(LineDashStyle::Dotted),
        _ => Err(bad_input(format!("invalid `dash_style`: {val}"))),
    }
}
