//! Core graph command handlers: create, initialize, formatting, kind/spec/axes/series, style, canvas presets, preflight, and images.

use curvebook_chart::preflight_check_scene;
use curvebook_doc::{
    AdditionalTick, AnalysisKind, AxisLinkGroup, AxisSlot, AxisSpec, DocError, ErrorCode, GraphAnnotation, GraphKind, GraphSheet, GraphSpec,
    HistogramDisplayStyle, HistogramSpec, MAX_AXIS_LINK_GROUPS, MAX_SHEETS_PER_PROJECT, PointStyleOverride, ProjectDocument, SeriesSpec, SheetId,
};
use curvebook_palette::{MarkerFillMode, MarkerShape, Rgba8};
use serde_json::{Value, json};

use super::annotation_patch::{
    is_default_frequency_y_title, parse_estimation_plot_spec, parse_graph_kind, parse_heatmap_label_spec, parse_histogram_spec,
    parse_marker_fill_mode, parse_marker_shape, parse_volcano_spec,
};
use super::axis_series_patch::{
    apply_axis_updates, apply_parsed_series_patch, apply_single_series_patch, default_series_like, parse_multivariate_encoding, parse_series_patch,
    resolve_series_target_index,
};
use super::helpers::{
    dataset_display_title, lookup_preset_strict, mutate_graph_sheet, parse_canvas_resize_mode, parse_figure_canvas_preset, parse_preset_options,
    parse_rgba8, resize_graph_spec, resolve_graph_create_source_sheet, resolve_source_data_sheet, validate_graph_spec_in_doc,
};
use super::params::{
    ApplyCanvasPresetParams, GraphApplyStyleFromParams, GraphCreateParams, GraphDismissAdvisoryParams, GraphFormatSelectedPointsParams,
    GraphInitializeParams, GraphInsertImageParams, GraphLinkAxesParams, GraphRestoreAdvisoriesParams, GraphSetAdditionalTicksParams,
    GraphSetAxesParams, GraphSetDirectLabelOffsetParams, GraphSetKindParams, GraphSetSeriesParams, GraphSetSpecParams, GraphUnlinkAxesParams,
    GraphUpdateFigureStyleParams, GraphUpdateImageParams, PreflightCheckParams,
};
use crate::cmd::Ctx;
use crate::cmd::analysis::{merge_json_struct, strip_keys};
use crate::cmd::export::compile_scene_for_sheet;
use crate::cmd::graph_presets::{
    GraphPreset, GraphPresetOptions, apply_graph_kind_only, apply_graph_preset, default_preset_for_kind, presets as graph_preset_catalog,
    validate_graph_preset_options,
};
use crate::cmd::helpers::{
    bad_input, bad_input_ptr, next_unique_sheet_id, next_unique_sheet_id_excluding, parse_serde_enum, parse_sheet_id, require_graph_sheet,
    require_graph_sheet_mut, sheet_id_exists, validate_point_override_in_bounds,
};
use crate::cmd::params::deserialize_strict;
use crate::{CommandOutcome, EngineError};

pub(crate) fn exec_graph_create(ctx: &mut Ctx<'_>, params: GraphCreateParams) -> Result<CommandOutcome, EngineError> {
    let doc = &mut ctx.session.doc;

    let data_id = parse_sheet_id(&params.data_sheet_id)?;
    let (ds, res_title_opt) = resolve_graph_create_source_sheet(doc, &data_id)?;
    let option_id = params.option_id.as_deref().map(str::trim).filter(|s| !s.is_empty());
    let preset_and_kind: Option<(&'static GraphPreset, GraphKind)> = match option_id {
        Some(opt) => {
            let preset = lookup_preset_strict(opt)?;
            let req = params.kind.as_ref().and_then(|v| parse_graph_kind(v).ok());
            Some((preset, preset.resolve_kind(req, Some(ds.kind()))))
        }
        None => params.kind.as_ref().map(parse_graph_kind).transpose()?.map(|k| (default_preset_for_kind(k), k)),
    };
    if let Some(ref y_title) = params.y_axis_title {
        curvebook_doc::validate_title(y_title)?;
    }

    if params.one_per_data_set.unwrap_or(false) {
        if let Some(ref title) = params.title {
            curvebook_doc::validate_title(title)?;
        }
        let seed_id = next_unique_sheet_id(doc, "graph")?;
        let mut proto = GraphSheet::new_uninitialized_for_data(seed_id, &ds)?;
        if let Some((preset, kind)) = preset_and_kind {
            apply_graph_preset(&mut proto.spec, preset, kind, &GraphPresetOptions::default(), true);
        }
        let n = proto.spec.series.len();
        if n == 0 {
            return Err(EngineError::with_code(
                ErrorCode::BadInput,
                format!("source sheet `{data_id}` has no plottable data sets for `one_per_data_set`"),
            ));
        }
        let next_total = doc.total_sheet_count().saturating_add(n);
        if next_total > MAX_SHEETS_PER_PROJECT {
            return Err(DocError::TooManySheets { count: next_total, max: MAX_SHEETS_PER_PROJECT }.into());
        }

        let mut reserved_ids: Vec<curvebook_doc::SheetId> = Vec::with_capacity(n);
        let mut candidates: Vec<GraphSheet> = Vec::with_capacity(n);
        for (idx, proto_series) in proto.spec.series.iter().enumerate() {
            let gid = match params.sheet_id.as_deref() {
                Some(raw_base) => {
                    let s = if n == 1 { raw_base.to_owned() } else { format!("{raw_base}_{}", idx + 1) };
                    let parsed = parse_sheet_id(&s)?;
                    if sheet_id_exists(doc, &parsed) || reserved_ids.contains(&parsed) {
                        return Err(DocError::DuplicateSheetId { sheet_id: parsed }.into());
                    }
                    parsed
                }
                None => {
                    let exclude_refs: Vec<&curvebook_doc::SheetId> = reserved_ids.iter().collect();
                    next_unique_sheet_id_excluding(doc, &format!("graph_{}", idx + 1), &exclude_refs)?
                }
            };
            reserved_ids.push(gid.clone());

            let series_title = dataset_display_title(&ds, proto_series.data_set_index)
                .map(str::to_owned)
                .or_else(|| proto_series.legend_label.clone())
                .unwrap_or_else(|| format!("Set {}", idx + 1));
            let title = match params.title.as_deref() {
                Some(t) if n == 1 => t.to_owned(),
                Some(t) => format!("{t} - {series_title}"),
                None => series_title,
            };
            curvebook_doc::validate_title(&title)?;

            let mut graph = proto.clone();
            graph.id = gid;
            graph.title = title.clone();
            graph.spec.title = title;
            graph.spec.custom_title = params.title.is_some();
            graph.spec.primary_source_sheet_id = data_id.clone();
            let mut single_series = proto_series.clone();
            single_series.source_sheet_id = data_id.clone();
            graph.spec.series = vec![single_series];
            if let Some(ref y_title) = params.y_axis_title {
                graph.spec.y_axis.title = y_title.clone();
            }
            graph.initialized =
                if preset_and_kind.is_some() { params.initialized.unwrap_or(true) } else { params.initialized.unwrap_or(proto.initialized) };
            validate_graph_spec_in_doc(doc, &graph.id, &graph.spec)?;
            candidates.push(graph);
        }

        let created_ids: Vec<String> = candidates.iter().map(|g| g.id.as_str().to_owned()).collect();
        let created_sheet_ids: Vec<SheetId> = candidates.iter().map(|g| g.id.clone()).collect();
        let first = candidates.first().ok_or_else(|| EngineError::with_code(ErrorCode::InternalError, "no graph candidates created"))?;
        let first_id = first.id.as_str().to_owned();
        let first_title = first.title.clone();
        let first_init = first.initialized;
        let first_kind = first.spec.kind;
        let link_x = n >= 2 && first.spec.axis_is_linkable(AxisSlot::X);
        let link_y = n >= 2 && first.spec.axis_is_linkable(AxisSlot::Y);
        for graph in candidates {
            doc.add_graph_sheet(graph)?;
        }
        let mut created_link_group_ids: Vec<String> = Vec::new();
        for (enabled, slot) in [(link_x, AxisSlot::X), (link_y, AxisSlot::Y)] {
            if enabled && doc.axis_link_groups.len() < MAX_AXIS_LINK_GROUPS {
                let gid = next_unique_axis_link_group_id(doc, slot);
                let name = format!("{} ({})", ds.title, slot.as_str().to_ascii_uppercase());
                doc.axis_link_groups.push(AxisLinkGroup {
                    id: gid.clone(),
                    name,
                    axis_slot: slot,
                    members: created_sheet_ids.clone(),
                    manual_limits: None,
                });
                created_link_group_ids.push(gid);
            }
        }

        return Ok(CommandOutcome::mutated(
            "graph.create",
            format!("created {} graph(s) from `{data_id}`", created_ids.len()),
            json!({
                "sheet_id": first_id,
                "sheet_ids": created_ids,
                "created_count": n,
                "data_sheet_id": data_id.as_str(),
                "title": first_title,
                "initialized": first_init,
                "kind": first_kind,
                "axis_link_group_ids": created_link_group_ids,
            }),
        ));
    }

    let id = match params.sheet_id.as_deref() {
        Some(raw_id) => parse_sheet_id(raw_id)?,
        None => next_unique_sheet_id(doc, "graph")?,
    };

    let mut graph = GraphSheet::new_uninitialized_for_data(id.clone(), &ds)?;
    if params.title.is_none()
        && let Some(ref res_title) = res_title_opt
    {
        graph.title = res_title.clone();
        graph.spec.title = res_title.clone();
    }
    graph.spec.primary_source_sheet_id = data_id.clone();
    for series in &mut graph.spec.series {
        series.source_sheet_id = data_id.clone();
    }
    if let Some(ref title) = params.title {
        curvebook_doc::validate_title(title)?;
        graph.title = title.clone();
        graph.spec.title = title.clone();
        graph.spec.custom_title = true;
    }
    let freq_source_spec = doc.result_sheet(&data_id).and_then(|res| match &res.analysis.kind {
        AnalysisKind::FrequencyDistribution(fd) => Some(fd.clone()),
        _ => None,
    });
    if let Some((preset, kind)) = preset_and_kind {
        apply_graph_preset(&mut graph.spec, preset, kind, &GraphPresetOptions::default(), true);
        if kind == GraphKind::Histogram
            && let Some(ref fd) = freq_source_spec
        {
            graph.spec.x_axis.title = String::from("Bin center");
            graph.spec.y_axis.title = fd.output_mode.label().to_owned();
            graph.spec.histogram = HistogramSpec {
                display_style: if option_id.is_some() { graph.spec.histogram.display_style } else { HistogramDisplayStyle::Bars },
                cumulative: if option_id.is_some() { graph.spec.histogram.cumulative } else { fd.output_mode.is_cumulative() },
                show_gaussian_overlay: fd.overlay_gaussian,
                binning_rule: fd.binning_rule,
                output_mode: fd.output_mode,
                ..HistogramSpec::default()
            };
        }
        graph.initialized = params.initialized.unwrap_or(true);
    } else if let Some(ref fd) = freq_source_spec {
        let hist_preset = if fd.output_mode.is_cumulative() { &graph_preset_catalog::HIST_CUMULATIVE } else { &graph_preset_catalog::HIST_BARS };
        apply_graph_preset(&mut graph.spec, hist_preset, GraphKind::Histogram, &GraphPresetOptions::default(), true);
        graph.spec.x_axis.title = String::from("Bin center");
        graph.spec.y_axis.title = fd.output_mode.label().to_owned();
        graph.spec.histogram = HistogramSpec {
            display_style: graph.spec.histogram.display_style,
            cumulative: fd.output_mode.is_cumulative(),
            show_gaussian_overlay: fd.overlay_gaussian,
            binning_rule: fd.binning_rule,
            output_mode: fd.output_mode,
            ..HistogramSpec::default()
        };
        graph.initialized = params.initialized.unwrap_or(true);
    } else if let Some(init) = params.initialized {
        graph.initialized = init;
    }
    if let Some(ref y_title) = params.y_axis_title {
        graph.spec.y_axis.title = y_title.clone();
    }
    curvebook_doc::validate_title(&graph.title)?;
    validate_graph_spec_in_doc(doc, &graph.id, &graph.spec)?;

    let title = graph.title.clone();
    let initialized = graph.initialized;
    let kind = graph.spec.kind;
    doc.add_graph_sheet(graph)?;

    Ok(CommandOutcome::mutated(
        "graph.create",
        format!("created graph `{id}`"),
        json!({ "sheet_id": id.as_str(), "data_sheet_id": data_id.as_str(), "title": title, "initialized": initialized, "kind": kind }),
    ))
}

pub(crate) fn exec_graph_initialize(ctx: &mut Ctx<'_>, params: GraphInitializeParams) -> Result<CommandOutcome, EngineError> {
    let id = parse_sheet_id(&params.sheet_id)?;
    let option_id = params.option_id.as_deref().map(str::trim).filter(|s| !s.is_empty());
    let explicit_preset = option_id.map(lookup_preset_strict).transpose()?;
    let kind_opt = match (&explicit_preset, params.kind.as_ref()) {
        (Some(_), kind_val) => kind_val.and_then(|v| parse_graph_kind(v).ok()),
        (None, Some(kind_val)) => Some(parse_graph_kind(kind_val)?),
        (None, None) => None,
    };
    if let Some(ref title) = params.title {
        curvebook_doc::validate_title(title)?;
    }

    let graph_kind = mutate_graph_sheet(&mut ctx.session.doc, &id, true, true, |doc, updated_spec| {
        let source_table_kind = resolve_source_data_sheet(doc, &updated_spec.primary_source_sheet_id).map(curvebook_doc::DataSheet::kind);
        if let Some(preset) = explicit_preset {
            let resolved = preset.resolve_kind(kind_opt, source_table_kind);
            apply_graph_preset(updated_spec, preset, resolved, &GraphPresetOptions::default(), true);
        } else if let Some(kind) = kind_opt {
            apply_graph_preset(updated_spec, default_preset_for_kind(kind), kind, &GraphPresetOptions::default(), true);
        }
        if let Some(ref title) = params.title {
            updated_spec.title = title.clone();
            updated_spec.custom_title = true;
        }
        Ok(updated_spec.kind)
    })?;
    if let Some(title) = params.title {
        require_graph_sheet_mut(&mut ctx.session.doc, &id)?.title = title;
    }

    Ok(CommandOutcome::mutated(
        "graph.initialize",
        format!("initialized graph `{id}`"),
        json!({ "sheet_id": id.as_str(), "kind": graph_kind, "initialized": true }),
    ))
}

#[derive(Debug, Clone, Copy, Default)]
enum OptionalPatch<T> {
    #[default]
    Keep,
    Clear,
    Set(T),
}

#[derive(Debug, Clone, Default)]
struct PointStylePatch {
    color: OptionalPatch<Rgba8>,
    symbol: OptionalPatch<MarkerShape>,
    size_pt: OptionalPatch<f64>,
    border_width_pt: OptionalPatch<f64>,
    fill_color: OptionalPatch<Rgba8>,
    fill_mode: OptionalPatch<MarkerFillMode>,
    hidden: Option<bool>,
}

impl PointStylePatch {
    fn has_any_change(&self) -> bool {
        !matches!(self.color, OptionalPatch::Keep)
            || !matches!(self.symbol, OptionalPatch::Keep)
            || !matches!(self.size_pt, OptionalPatch::Keep)
            || !matches!(self.border_width_pt, OptionalPatch::Keep)
            || !matches!(self.fill_color, OptionalPatch::Keep)
            || !matches!(self.fill_mode, OptionalPatch::Keep)
            || self.hidden.is_some()
    }
}

fn parse_present_patch<T, R>(val: Option<&Option<T>>, parser: fn(&T) -> Result<R, EngineError>) -> Result<OptionalPatch<R>, EngineError> {
    match val {
        None => Ok(OptionalPatch::Keep),
        Some(None) => Ok(OptionalPatch::Clear),
        Some(Some(v)) => Ok(OptionalPatch::Set(parser(v)?)),
    }
}

fn parse_positive_f64(val: &f64) -> Result<f64, EngineError> {
    let v = *val;
    if !v.is_finite() || v <= 0.0 {
        return Err(EngineError::with_code(ErrorCode::BadInput, format!("point `size_pt` must be finite and > 0 (got {v})")));
    }
    Ok(v)
}

fn parse_non_negative_f64(val: &f64) -> Result<f64, EngineError> {
    let v = *val;
    if !v.is_finite() || v < 0.0 {
        return Err(EngineError::with_code(ErrorCode::BadInput, format!("point `border_width_pt` must be finite and >= 0 (got {v})")));
    }
    Ok(v)
}

fn parse_marker_shape_str(s: &str) -> Result<MarkerShape, EngineError> {
    parse_marker_shape(&Value::String(s.to_owned()))
}

fn parse_marker_fill_mode_str(s: &str) -> Result<MarkerFillMode, EngineError> {
    parse_marker_fill_mode(&Value::String(s.to_owned()))
}

fn parse_point_style_patch_fields(
    color: Option<&Option<Value>>,
    symbol: Option<&Option<String>>,
    size_pt: Option<&Option<f64>>,
    border_width_pt: Option<&Option<f64>>,
    fill_color: Option<&Option<Value>>,
    fill_mode: Option<&Option<String>>,
    hidden: Option<bool>,
) -> Result<PointStylePatch, EngineError> {
    Ok(PointStylePatch {
        color: parse_present_patch(color, parse_rgba8)?,
        symbol: parse_present_patch(symbol, |s| parse_marker_shape_str(s))?,
        size_pt: parse_present_patch(size_pt, parse_positive_f64)?,
        border_width_pt: parse_present_patch(border_width_pt, parse_non_negative_f64)?,
        fill_color: parse_present_patch(fill_color, parse_rgba8)?,
        fill_mode: parse_present_patch(fill_mode, |s| parse_marker_fill_mode_str(s))?,
        hidden,
    })
}

fn apply_optional_patch<T>(slot: &mut Option<T>, patch: &OptionalPatch<T>)
where
    T: Clone,
{
    match patch {
        OptionalPatch::Keep => {}
        OptionalPatch::Clear => *slot = None,
        OptionalPatch::Set(v) => *slot = Some(v.clone()),
    }
}

fn apply_point_style_patch(ov: &mut PointStyleOverride, patch: &PointStylePatch) {
    apply_optional_patch(&mut ov.color, &patch.color);
    apply_optional_patch(&mut ov.symbol, &patch.symbol);
    apply_optional_patch(&mut ov.size_pt, &patch.size_pt);
    apply_optional_patch(&mut ov.border_width_pt, &patch.border_width_pt);
    apply_optional_patch(&mut ov.fill_color, &patch.fill_color);
    apply_optional_patch(&mut ov.fill_mode, &patch.fill_mode);
    if let Some(hidden) = patch.hidden {
        ov.hidden = hidden;
    }
}

fn is_empty_point_override(ov: &PointStyleOverride) -> bool {
    ov.color.is_none()
        && ov.symbol.is_none()
        && ov.size_pt.is_none()
        && ov.border_width_pt.is_none()
        && ov.fill_color.is_none()
        && ov.fill_mode.is_none()
        && !ov.hidden
}

type ParsedOverrideEntry = (usize, usize, Option<usize>, PointStylePatch);

fn parse_override_entries(params: &GraphFormatSelectedPointsParams) -> Result<Vec<ParsedOverrideEntry>, EngineError> {
    let mut entries = Vec::new();
    if let Some(ref overrides) = params.overrides {
        for item in overrides {
            let patch = parse_point_style_patch_fields(
                item.color.as_ref(),
                item.symbol.as_ref(),
                item.size_pt.as_ref(),
                item.border_width_pt.as_ref(),
                item.fill_color.as_ref(),
                item.fill_mode.as_ref(),
                item.hidden,
            )?;
            entries.push((item.series_index, item.point_index, item.subcol, patch));
        }
    }
    if let Some(ref points) = params.points {
        let shared = parse_point_style_patch_fields(
            params.color.as_ref(),
            params.symbol.as_ref(),
            params.size_pt.as_ref(),
            params.border_width_pt.as_ref(),
            params.fill_color.as_ref(),
            params.fill_mode.as_ref(),
            params.hidden,
        )?;
        for item in points {
            entries.push((item.series_index, item.point_index, item.subcol, shared.clone()));
        }
    }
    Ok(entries)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PointFormatMode {
    Merge,
    Replace,
    Clear,
}

impl PointFormatMode {
    const fn as_str(self) -> &'static str {
        match self {
            Self::Merge => "merge",
            Self::Replace => "replace",
            Self::Clear => "clear",
        }
    }

    fn parse(raw: &str) -> Result<Self, EngineError> {
        match raw {
            "merge" => Ok(Self::Merge),
            "replace" => Ok(Self::Replace),
            "clear" => Ok(Self::Clear),
            other => Err(bad_input_ptr(
                "/mode",
                format!("invalid `mode` `{other}` for graph.formatSelectedPoints (expected `merge`, `replace`, or `clear`)"),
            )),
        }
    }
}

pub(crate) fn exec_graph_format_selected_points(ctx: &mut Ctx<'_>, params: GraphFormatSelectedPointsParams) -> Result<CommandOutcome, EngineError> {
    let id = parse_sheet_id(&params.sheet_id)?;

    let mode = match params.mode.as_deref() {
        Some(m) => PointFormatMode::parse(m)?,
        None if params.clear == Some(true) => PointFormatMode::Clear,
        None => PointFormatMode::Merge,
    };

    let entries = parse_override_entries(&params)?;
    if mode != PointFormatMode::Clear && entries.is_empty() {
        return Err(EngineError::with_code(
            ErrorCode::BadInput,
            "graph.formatSelectedPoints requires non-empty `overrides` or `points` unless `mode` is `clear`",
        ));
    }
    if mode != PointFormatMode::Clear && entries.iter().all(|(_, _, _, p)| !p.has_any_change()) {
        return Err(EngineError::with_code(
            ErrorCode::BadInput,
            "graph.formatSelectedPoints requires at least one style attribute (`color`, `symbol`, `size_pt`, `border_width_pt`, `fill_color`, `fill_mode`, or `hidden`)",
        ));
    }
    if mode != PointFormatMode::Clear {
        let doc = ctx.session.document();
        let current_spec = &require_graph_sheet(doc, &id)?.spec;
        for (series_index, point_index, subcol, _) in &entries {
            validate_point_override_in_bounds(doc, current_spec, *series_index, *point_index, *subcol)?;
        }
    }

    let graph = require_graph_sheet_mut(&mut ctx.session.doc, &id)?;
    match mode {
        PointFormatMode::Clear => {
            if entries.is_empty() {
                graph.spec.point_overrides.clear();
            } else {
                graph.spec.point_overrides.retain(|existing| {
                    !entries
                        .iter()
                        .any(|(s, p, sc, _)| existing.series_index == *s && existing.point_index == *p && (sc.is_none() || existing.subcol == *sc))
                });
            }
        }
        PointFormatMode::Merge | PointFormatMode::Replace => {
            if mode == PointFormatMode::Replace {
                graph.spec.point_overrides.clear();
            }
            for (series_index, point_index, subcol, patch) in entries {
                if let Some(existing) = graph
                    .spec
                    .point_overrides
                    .iter_mut()
                    .find(|ov| ov.series_index == series_index && ov.point_index == point_index && ov.subcol == subcol)
                {
                    apply_point_style_patch(existing, &patch);
                } else {
                    let mut ov = PointStyleOverride { series_index, point_index, subcol, ..PointStyleOverride::default() };
                    apply_point_style_patch(&mut ov, &patch);
                    graph.spec.point_overrides.push(ov);
                }
            }
        }
    }

    graph.spec.point_overrides.retain(|ov| !is_empty_point_override(ov));
    graph.spec.point_overrides.sort_by_key(|ov| (ov.series_index, ov.point_index, ov.subcol));
    graph.spec.validate()?;
    let override_count = graph.spec.point_overrides.len();

    Ok(CommandOutcome::mutated(
        "graph.formatSelectedPoints",
        format!("updated {override_count} point override(s) on `{id}`"),
        json!({
            "sheet_id": id.as_str(),
            "mode": mode.as_str(),
            "override_count": override_count,
            "point_overrides": graph.spec.point_overrides,
        }),
    ))
}

pub(crate) fn exec_graph_set_kind(ctx: &mut Ctx<'_>, params: GraphSetKindParams) -> Result<CommandOutcome, EngineError> {
    let id = parse_sheet_id(&params.sheet_id)?;
    let option_id = params.option_id.as_deref().map(str::trim).filter(|s| !s.is_empty());
    let explicit_preset = option_id.map(lookup_preset_strict).transpose()?;
    let requested_kind = match explicit_preset {
        Some(_) => parse_graph_kind(&params.kind).ok(),
        None => Some(parse_graph_kind(&params.kind).map_err(|e| bad_input_ptr("/kind", e.message()))?),
    };
    let options = parse_preset_options(&params)?;
    let reset_series = params.reset_series_style.unwrap_or(true);

    let source_table_kind = {
        let doc = ctx.session.document();
        let graph = require_graph_sheet(doc, &id)?;
        resolve_source_data_sheet(doc, &graph.spec.primary_source_sheet_id).map(curvebook_doc::DataSheet::kind)
    };

    let (preset, kind) = match explicit_preset {
        Some(preset) => (preset, preset.resolve_kind(requested_kind, source_table_kind)),
        None => {
            let resolved = requested_kind.ok_or_else(|| bad_input_ptr("/kind", "invalid graph `kind`"))?;
            (default_preset_for_kind(resolved), resolved)
        }
    };
    validate_graph_preset_options(preset, kind, &options)?;
    if !reset_series && let Some(ptr) = options.first_series_override_pointer() {
        return Err(bad_input_ptr(ptr, format!("`{}` cannot be combined with `reset_series_style: false`", ptr.strip_prefix('/').unwrap_or(ptr)))
            .with_remediation("Set `reset_series_style: true` (or omit it) to apply series-level preset overrides, or remove the series override."));
    }

    mutate_graph_sheet(&mut ctx.session.doc, &id, true, true, |_, spec| {
        if explicit_preset.is_some() {
            apply_graph_preset(spec, preset, kind, &options, reset_series);
        } else {
            apply_graph_kind_only(spec, preset, kind, &options, reset_series);
        }
        Ok(())
    })?;

    let payload = match option_id {
        Some(opt) => json!({ "sheet_id": id.as_str(), "kind": kind, "option_id": opt }),
        None => json!({ "sheet_id": id.as_str(), "kind": kind }),
    };
    Ok(CommandOutcome::mutated("graph.setKind", format!("set graph `{id}` kind"), payload))
}

pub(crate) fn exec_graph_set_spec(ctx: &mut Ctx<'_>, params: GraphSetSpecParams) -> Result<CommandOutcome, EngineError> {
    let id = parse_sheet_id(&params.sheet_id)?;

    if params.spec.is_some() && (!params.patch_fields.is_empty() || params.multivariate.is_some() || params.survival_number_at_risk.is_some()) {
        return Err(bad_input_ptr("/spec", "cannot combine `spec` with top-level spec shorthand fields in `graph.setSpec`")
            .with_remediation("Pass fields inside `spec` OR as top-level shorthand parameters, not both."));
    }
    if let Some(ref title) = params.title {
        curvebook_doc::validate_title(title)?;
    }

    let spec_overrode_title = params.spec.as_ref().and_then(Value::as_object).is_some_and(|o| o.contains_key("title"));
    let base_ptr = if params.spec.is_some() { "/spec" } else { "" };
    let patch =
        params.spec.clone().unwrap_or_else(|| strip_keys(&Value::Object(params.patch_fields.clone()), &["sheet_id", "id", "title", "initialized"]));
    let patch_clean = strip_keys(
        &patch,
        &[
            "multivariate",
            "paper_fill",
            "orientation",
            "forest_show_pooled_diamond",
            "estimation_paired_lines",
            "estimation",
            "volcano",
            "heatmap_labels",
            "histogram",
        ],
    );

    let (kind, series_count) = mutate_graph_sheet(&mut ctx.session.doc, &id, false, true, |doc, current_spec| {
        let mut merged = merge_json_struct(current_spec, &patch_clean)?;
        if let Some(cld_val) = merged.get_mut("compact_letter_display")
            && let Some(cld_obj) = cld_val.as_object_mut()
            && let Some(enabled_val) = cld_obj.remove("enabled")
        {
            let enabled = enabled_val.as_bool().ok_or_else(|| {
                bad_input_ptr(&format!("{base_ptr}/compact_letter_display/enabled"), "`compact_letter_display.enabled` must be a boolean")
            })?;
            if !enabled {
                *cld_val = Value::Null;
            }
        }
        let mut new_spec: GraphSpec = deserialize_strict(&merged, base_ptr).map_err(|mut err| {
            if err.remediation.is_none() {
                err.remediation = Some(String::from("Supply valid GraphSpec fields or shorthand parameters matching the schema."));
            }
            err
        })?;

        if let Some(mv_val) = patch.get("multivariate").or(params.multivariate.as_ref()) {
            new_spec.multivariate =
                if mv_val.is_null() { None } else { Some(parse_multivariate_encoding(mv_val, current_spec.multivariate.as_ref())?) };
        }
        if let Some(pf_val) = patch.get("paper_fill").or_else(|| params.patch_fields.get("paper_fill")) {
            new_spec.paper_fill = if pf_val.is_null() { None } else { Some(parse_rgba8(pf_val)?) };
        }
        if let Some(or_val) = patch.get("orientation").or_else(|| params.patch_fields.get("orientation")) {
            new_spec.orientation = parse_serde_enum(or_val, "`orientation`")?;
        }
        if let Some(f_val) = patch.get("forest_show_pooled_diamond").or_else(|| params.patch_fields.get("forest_show_pooled_diamond")) {
            new_spec.forest_show_pooled_diamond = f_val.as_bool().ok_or_else(|| bad_input("`forest_show_pooled_diamond` must be a boolean"))?;
        }
        if let Some(est_val) = patch.get("estimation").or_else(|| params.patch_fields.get("estimation")) {
            new_spec.estimation = parse_estimation_plot_spec(est_val, current_spec.estimation)?;
            new_spec.estimation_paired_lines = new_spec.estimation.paired_lines;
        }
        if let Some(e_val) = patch.get("estimation_paired_lines").or_else(|| params.patch_fields.get("estimation_paired_lines")) {
            let paired = e_val.as_bool().ok_or_else(|| bad_input("`estimation_paired_lines` must be a boolean"))?;
            new_spec.estimation_paired_lines = paired;
            new_spec.estimation.paired_lines = paired;
        }
        if let Some(volc_val) = patch.get("volcano").or_else(|| params.patch_fields.get("volcano")) {
            new_spec.volcano = parse_volcano_spec(volc_val, current_spec.volcano.clone())?;
        }
        if let Some(hm_val) = patch.get("heatmap_labels").or_else(|| params.patch_fields.get("heatmap_labels")) {
            new_spec.heatmap_labels = parse_heatmap_label_spec(hm_val, current_spec.heatmap_labels)?;
        }
        if let Some(hist_val) = patch.get("histogram").or_else(|| params.patch_fields.get("histogram")) {
            new_spec.histogram = parse_histogram_spec(hist_val, current_spec.histogram.clone())?;
        }
        if new_spec.kind == GraphKind::Histogram
            && (new_spec.histogram.cumulative != current_spec.histogram.cumulative
                || new_spec.histogram.output_mode != current_spec.histogram.output_mode)
            && patch.pointer("/y_axis/title").is_none()
        {
            let trimmed = new_spec.y_axis.title.trim();
            if trimmed.is_empty() || trimmed == current_spec.histogram.output_mode.label() || is_default_frequency_y_title(trimmed) {
                new_spec.y_axis.title = new_spec.histogram.output_mode.with_cumulative(new_spec.histogram.cumulative).label().to_owned();
            }
        }
        apply_opt!(params.survival_number_at_risk => new_spec.survival_number_at_risk);
        if let Some(ref title) = params.title
            && !spec_overrode_title
        {
            new_spec.title = title.clone();
            new_spec.custom_title = true;
        } else if spec_overrode_title {
            new_spec.custom_title = true;
        }
        let explicit_point_overrides = patch.get("point_overrides").is_some();
        if explicit_point_overrides {
            for ov in &new_spec.point_overrides {
                validate_point_override_in_bounds(doc, &new_spec, ov.series_index, ov.point_index, ov.subcol)?;
            }
        } else if new_spec.series != current_spec.series {
            reconcile_point_overrides_on_series_change(doc, &current_spec.series, &mut new_spec);
        }
        *current_spec = new_spec;
        Ok((current_spec.kind, current_spec.series.len()))
    })?;

    let graph = require_graph_sheet_mut(&mut ctx.session.doc, &id)?;
    if let Some(title) = params.title {
        graph.title = title;
    }
    graph.initialized = params.initialized.unwrap_or(true);

    Ok(CommandOutcome::mutated(
        "graph.setSpec",
        format!("updated graph spec on `{id}`"),
        json!({ "sheet_id": id.as_str(), "kind": kind, "series_count": series_count }),
    ))
}

pub(crate) fn exec_graph_set_axes(ctx: &mut Ctx<'_>, params: GraphSetAxesParams) -> Result<CommandOutcome, EngineError> {
    let id = parse_sheet_id(&params.sheet_id)?;
    let propagate_to_link_group = params.propagate_to_link_group.unwrap_or(false);
    let (old_x, old_y) = {
        let g = require_graph_sheet(&ctx.session.doc, &id)?;
        (g.spec.x_axis.clone(), g.spec.y_axis.clone())
    };

    let (x_segs, y_segs, new_x, new_y) = mutate_graph_sheet(&mut ctx.session.doc, &id, true, true, |doc, spec| {
        if let Some(ref fp) = params.frame_preset {
            spec.frame_preset = parse_serde_enum(fp, "`frame_preset`")?;
        }
        if let Some(ref x_val) = params.x_axis {
            apply_axis_updates(&mut spec.x_axis, x_val)?;
        }
        if let Some(ref y_val) = params.y_axis {
            apply_axis_updates(&mut spec.y_axis, y_val)?;
        }
        if let Some(y2_present) = params.y2_axis.as_ref() {
            match y2_present {
                None => spec.y2_axis = None,
                Some(y2_val) => {
                    let mut y2 = spec.y2_axis.clone().unwrap_or_else(|| AxisSpec::linear("Right Y"));
                    apply_axis_updates(&mut y2, y2_val)?;
                    spec.y2_axis = Some(y2);
                }
            }
        }

        if let Some(ref which) = params.axis {
            let top_val = Value::Object(params.axis_fields);
            match which.trim().to_ascii_lowercase().as_str() {
                "x" | "x_axis" => apply_axis_updates(&mut spec.x_axis, &top_val)?,
                "y" | "y_axis" => apply_axis_updates(&mut spec.y_axis, &top_val)?,
                "y2" | "y2_axis" | "right_y" => {
                    let mut y2 = spec.y2_axis.clone().unwrap_or_else(|| AxisSpec::linear("Right Y"));
                    apply_axis_updates(&mut y2, &top_val)?;
                    spec.y2_axis = Some(y2);
                }
                other => {
                    return Err(bad_input_ptr("/axis", format!("unknown axis target `{other}`; expected `x`, `y`, or `y2`")));
                }
            }
        } else if !params.axis_fields.is_empty() {
            return Err(bad_input_ptr("/axis", "missing `axis` (`x`, `y`, or `y2`) when supplying top-level axis properties").with_remediation(
                "Pass `axis: \"x\" | \"y\" | \"y2\"` alongside top-level axis fields, or nest them under `x_axis` / `y_axis` / `y2_axis`.",
            ));
        }

        for (slot, old_axis, new_axis) in [(AxisSlot::X, &old_x, &spec.x_axis), (AxisSlot::Y, &old_y, &spec.y_axis)] {
            if let Some(group) = doc.axis_link_group_for_graph(&id, slot)
                && group.members.len() >= 2
                && !old_axis.has_compatible_link_structure(new_axis)
                && !propagate_to_link_group
            {
                return Err(EngineError::with_code(
                    ErrorCode::BadInput,
                    format!(
                        "cannot change scale transform or axis breaks on linked {} axis (group `{}`) without `propagate_to_link_group: true` or unlinking first",
                        slot.as_str(),
                        group.id
                    ),
                )
                .with_remediation(
                    "Pass `propagate_to_link_group: true` to update all linked graphs together, or run `graph.unlinkAxes` first.",
                ));
            }
        }
        Ok((spec.x_axis.segments.len(), spec.y_axis.segments.len(), spec.x_axis.clone(), spec.y_axis.clone()))
    })?;

    for (slot, old_axis, new_axis) in [(AxisSlot::X, &old_x, &new_x), (AxisSlot::Y, &old_y, &new_y)] {
        sync_linked_axis_after_edit(&mut ctx.session.doc, &id, slot, old_axis, new_axis, propagate_to_link_group);
    }

    Ok(CommandOutcome::mutated(
        "graph.setAxes",
        format!("updated axes on graph `{id}`"),
        json!({ "sheet_id": id.as_str(), "x_segments": x_segs, "y_segments": y_segs }),
    ))
}

pub(crate) fn exec_graph_set_additional_ticks(ctx: &mut Ctx<'_>, params: GraphSetAdditionalTicksParams) -> Result<CommandOutcome, EngineError> {
    let id = parse_sheet_id(&params.sheet_id)?;

    let mut ticks = Vec::with_capacity(params.ticks.len());
    for (idx, item) in params.ticks.into_iter().enumerate() {
        if !item.value.is_finite() {
            return Err(bad_input_ptr(&format!("/ticks/{idx}/value"), "additional tick `value` must be finite"));
        }
        ticks.push(AdditionalTick { value: item.value, label: item.label, draw_gridline: item.draw_gridline.unwrap_or(false) });
    }
    let tick_count = ticks.len();

    let norm_axis = mutate_graph_sheet(&mut ctx.session.doc, &id, true, false, |_, spec| {
        let norm_axis = match params.axis.trim().to_ascii_lowercase().as_str() {
            "x" | "x_axis" => {
                spec.x_axis.additional_ticks = ticks;
                "x"
            }
            "y" | "y_axis" => {
                spec.y_axis.additional_ticks = ticks;
                "y"
            }
            "y2" | "y2_axis" | "right_y" => {
                let mut y2 = spec.y2_axis.clone().unwrap_or_else(|| AxisSpec::linear("Right Y"));
                y2.additional_ticks = ticks;
                spec.y2_axis = Some(y2);
                "y2"
            }
            other => {
                return Err(bad_input_ptr("/axis", format!("unknown axis target `{other}`; expected `x`, `y`, or `y2`")));
            }
        };
        Ok(norm_axis)
    })?;

    Ok(CommandOutcome::mutated(
        "graph.setAdditionalTicks",
        format!("updated additional ticks on `{id}` ({norm_axis})"),
        json!({ "sheet_id": id.as_str(), "axis": norm_axis, "tick_count": tick_count }),
    ))
}

fn bindings_match(a: &SeriesSpec, b: &SeriesSpec) -> bool {
    a.source_sheet_id == b.source_sheet_id && a.data_set_index == b.data_set_index
}

fn reconcile_point_overrides_on_series_change(doc: &ProjectDocument, old_series: &[SeriesSpec], spec: &mut GraphSpec) {
    if spec.point_overrides.is_empty() || old_series == spec.series.as_slice() {
        return;
    }
    let retained_series = spec.series.clone();
    let spec_snapshot = spec.clone();
    let unchanged_bindings = old_series.is_empty()
        || (old_series.len() == retained_series.len() && old_series.iter().zip(&retained_series).all(|(a, b)| bindings_match(a, b)));
    if unchanged_bindings {
        spec.point_overrides.retain(|ov| validate_point_override_in_bounds(doc, &spec_snapshot, ov.series_index, ov.point_index, ov.subcol).is_ok());
        return;
    }

    // Two-pass 1-to-1 slot mapping: preserve identical slot+binding pairs first, then match
    // remaining reordered slots by occurrence of `(source_sheet_id, data_set_index)`.
    let mut slot_map: Vec<Option<usize>> = vec![None; old_series.len()];
    let mut new_used = vec![false; retained_series.len()];
    for (old_idx, prev) in old_series.iter().enumerate() {
        if retained_series.get(old_idx).is_some_and(|cur| bindings_match(prev, cur)) {
            if let Some(slot) = slot_map.get_mut(old_idx) {
                *slot = Some(old_idx);
            }
            if let Some(used) = new_used.get_mut(old_idx) {
                *used = true;
            }
        }
    }
    for (old_idx, prev) in old_series.iter().enumerate() {
        if slot_map.get(old_idx).copied().flatten().is_some() {
            continue;
        }
        if let Some(new_idx) =
            retained_series.iter().enumerate().position(|(ni, cur)| !new_used.get(ni).copied().unwrap_or(false) && bindings_match(prev, cur))
        {
            if let Some(slot) = slot_map.get_mut(old_idx) {
                *slot = Some(new_idx);
            }
            if let Some(used) = new_used.get_mut(new_idx) {
                *used = true;
            }
        }
    }

    let mut remapped = Vec::with_capacity(spec.point_overrides.len());
    for mut ov in std::mem::take(&mut spec.point_overrides) {
        let Some(new_idx) = slot_map.get(ov.series_index).copied().flatten() else {
            continue;
        };
        ov.series_index = new_idx;
        if validate_point_override_in_bounds(doc, &spec_snapshot, ov.series_index, ov.point_index, ov.subcol).is_ok() {
            remapped.push(ov);
        }
    }
    spec.point_overrides = remapped;
}

pub(crate) fn exec_graph_set_series(ctx: &mut Ctx<'_>, params: GraphSetSeriesParams) -> Result<CommandOutcome, EngineError> {
    let id = parse_sheet_id(&params.sheet_id)?;
    let replace_mode = parse_series_update_mode(params.mode.as_deref())?;
    let all_series = params.all_series.unwrap_or(false);

    if replace_mode && params.series.is_none() {
        return Err(bad_input_ptr("/mode", "`mode: \"replace\"` requires a `series` array parameter"));
    }
    if all_series && (params.series.is_some() || params.series_index.is_some() || params.data_set_index.is_some()) {
        return Err(bad_input_ptr("/all_series", "`all_series: true` cannot be combined with `series`, `series_index`, or `data_set_index`"));
    }

    let count = mutate_graph_sheet(&mut ctx.session.doc, &id, true, true, |doc, spec| {
        let old_series = spec.series.clone();
        if let Some(ref series_list) = params.series {
            if let Some(first_key) = params.patch_fields.keys().next() {
                return Err(bad_input(format!("unknown field `{first_key}` in graph.setSeries")));
            }
            apply_series_array_update(spec, series_list, replace_mode)?;
        } else if all_series {
            let patch_val = Value::Object(params.patch_fields);
            let parsed_patch = parse_series_patch(&patch_val, false)?;
            if spec.series.is_empty() {
                return Err(EngineError::with_code(ErrorCode::Conflict, format!("graph `{id}` has no series configured")));
            }
            for s in &mut spec.series {
                apply_parsed_series_patch(s, &parsed_patch)?;
            }
        } else {
            let has_patch = !params.patch_fields.is_empty();
            let patch_val = Value::Object(params.patch_fields);
            let parsed_patch = parse_series_patch(&patch_val, false)?;
            if params.series_index.is_some() || params.data_set_index.is_some() || has_patch {
                let target_idx = resolve_series_target_index(spec, params.series_index, params.data_set_index, None)?;
                if let Some(s) = spec.series.get_mut(target_idx) {
                    apply_parsed_series_patch(s, &parsed_patch)?;
                }
            }
        }

        if let Some(ref mv_val) = params.multivariate {
            spec.multivariate = if mv_val.is_null() { None } else { Some(parse_multivariate_encoding(mv_val, spec.multivariate.as_ref())?) };
        }

        reconcile_point_overrides_on_series_change(doc, &old_series, spec);
        Ok(spec.series.len())
    })?;

    Ok(CommandOutcome::mutated(
        "graph.setSeries",
        format!("updated series styling on `{id}`"),
        json!({ "sheet_id": id.as_str(), "series_count": count }),
    ))
}

fn parse_series_update_mode(raw: Option<&str>) -> Result<bool, EngineError> {
    let Some(raw_mode) = raw else {
        return Ok(false);
    };
    let norm = raw_mode.trim().to_ascii_lowercase();
    match norm.as_str() {
        "patch" | "merge" => Ok(false),
        "replace" => Ok(true),
        _ => Err(EngineError::with_code(ErrorCode::BadInput, format!("invalid `graph.setSeries` mode `{raw_mode}`; expected `patch` or `replace`"))
            .with_details(json!({ "pointer": "/mode" }))),
    }
}

fn parse_item_usize_index(item: &Value, key: &str, pos: usize) -> Result<Option<usize>, EngineError> {
    let Some(raw) = item.get(key) else {
        return Ok(None);
    };
    if raw.is_null() {
        return Ok(None);
    }
    let val = raw.as_u64().ok_or_else(|| {
        EngineError::with_code(ErrorCode::BadInput, format!("`series[{pos}].{key}` must be a non-negative integer"))
            .with_details(json!({ "pointer": format!("/series/{pos}/{key}") }))
    })?;
    let idx = usize::try_from(val).map_err(|_| {
        EngineError::with_code(ErrorCode::BadInput, format!("`series[{pos}].{key}` is out of range"))
            .with_details(json!({ "pointer": format!("/series/{pos}/{key}") }))
    })?;
    Ok(Some(idx))
}

fn resolve_patch_item_target(series: &[SeriesSpec], used_slots: &mut [bool], item: &Value, pos: usize) -> Result<usize, EngineError> {
    let existing_len = series.len();
    if let Some(explicit_idx) = parse_item_usize_index(item, "series_index", pos)? {
        if explicit_idx >= existing_len {
            return Err(EngineError::with_code(
                ErrorCode::BadInput,
                format!("`series[{pos}].series_index` ({explicit_idx}) out of bounds ({existing_len} series)"),
            )
            .with_details(json!({ "pointer": format!("/series/{pos}/series_index") })));
        }
        if let Some(slot_flag) = used_slots.get_mut(explicit_idx) {
            *slot_flag = true;
        }
        return Ok(explicit_idx);
    }

    let source_filter = match item.get("source_sheet_id") {
        Some(raw) if !raw.is_null() => {
            let s = raw.as_str().ok_or_else(|| {
                EngineError::with_code(ErrorCode::BadInput, format!("`series[{pos}].source_sheet_id` must be a string"))
                    .with_details(json!({ "pointer": format!("/series/{pos}/source_sheet_id") }))
            })?;
            Some(parse_sheet_id(s)?)
        }
        _ => None,
    };

    if let Some(ds_idx) = parse_item_usize_index(item, "data_set_index", pos)? {
        let matched = if let Some(ref src) = source_filter {
            series
                .iter()
                .enumerate()
                .position(|(i, s)| !used_slots.get(i).copied().unwrap_or(false) && s.source_sheet_id == *src && s.data_set_index == ds_idx)
                .or_else(|| series.iter().position(|s| s.source_sheet_id == *src && s.data_set_index == ds_idx))
                .or_else(|| {
                    let mut ds_matches = series
                        .iter()
                        .enumerate()
                        .filter(|(i, s)| !used_slots.get(*i).copied().unwrap_or(false) && s.data_set_index == ds_idx)
                        .map(|(i, _)| i);
                    let first = ds_matches.next()?;
                    if ds_matches.next().is_none() { Some(first) } else { None }
                })
        } else {
            series
                .iter()
                .enumerate()
                .position(|(i, s)| !used_slots.get(i).copied().unwrap_or(false) && s.data_set_index == ds_idx)
                .or_else(|| series.iter().position(|s| s.data_set_index == ds_idx))
        };
        let idx = matched.ok_or_else(|| {
            let msg = match source_filter {
                Some(src) => format!(
                    "`series[{pos}]` (`source_sheet_id`: `{src}`, `data_set_index`: {ds_idx}) does not match any existing series on this graph"
                ),
                None => format!("`series[{pos}].data_set_index` ({ds_idx}) does not match any existing series on this graph"),
            };
            EngineError::with_code(ErrorCode::BadInput, msg).with_details(json!({ "pointer": format!("/series/{pos}/data_set_index") }))
        })?;
        if let Some(slot_flag) = used_slots.get_mut(idx) {
            *slot_flag = true;
        }
        return Ok(idx);
    }

    if let Some(ref src) = source_filter
        && let Some(idx) = series.iter().enumerate().position(|(i, s)| !used_slots.get(i).copied().unwrap_or(false) && s.source_sheet_id == *src)
    {
        if let Some(slot_flag) = used_slots.get_mut(idx) {
            *slot_flag = true;
        }
        return Ok(idx);
    }

    if let Some(slot_flag) = used_slots.get_mut(pos) {
        *slot_flag = true;
    }
    Ok(pos)
}

fn apply_series_array_update(spec: &mut GraphSpec, series_list: &[Value], replace_mode: bool) -> Result<(), EngineError> {
    if replace_mode {
        let mut updated_vec = Vec::with_capacity(series_list.len());
        for (pos, item) in series_list.iter().enumerate() {
            if !item.is_object() {
                return Err(EngineError::with_code(ErrorCode::BadInput, format!("`series[{pos}]` must be an object"))
                    .with_details(json!({ "pointer": format!("/series/{pos}") })));
            }
            let src_idx = parse_item_usize_index(item, "series_index", pos)?.unwrap_or(pos);
            let mut base = spec.series.get(src_idx).cloned().unwrap_or_else(|| default_series_like(spec, src_idx));
            apply_single_series_patch(&mut base, item, true)?;
            updated_vec.push(base);
        }
        spec.series = updated_vec;
        return Ok(());
    }

    let existing_len = spec.series.len();
    if series_list.len() > existing_len {
        return Err(EngineError::with_code(
            ErrorCode::BadInput,
            format!(
                "`series` patch array has {} entry/entries, which exceeds the graph's {existing_len} existing series; pass `mode: \"replace\"` to replace the series list",
                series_list.len()
            ),
        )
        .with_details(json!({ "pointer": "/series", "patch_len": series_list.len(), "series_count": existing_len })));
    }

    let mut used_slots = vec![false; existing_len];
    let mut targets = Vec::with_capacity(series_list.len());
    for (pos, item) in series_list.iter().enumerate() {
        if !item.is_object() {
            return Err(EngineError::with_code(ErrorCode::BadInput, format!("`series[{pos}]` must be an object"))
                .with_details(json!({ "pointer": format!("/series/{pos}") })));
        }
        let target_idx = resolve_patch_item_target(&spec.series, &mut used_slots, item, pos)?;
        targets.push((target_idx, item));
    }

    for (target_idx, item) in targets {
        if let Some(slot) = spec.series.get_mut(target_idx) {
            apply_single_series_patch(slot, item, true)?;
        }
    }
    Ok(())
}

pub(crate) fn exec_graph_apply_style_from(ctx: &mut Ctx<'_>, params: GraphApplyStyleFromParams) -> Result<CommandOutcome, EngineError> {
    let any_legacy_flag_set = params.clone_palette.is_some() || params.clone_frame_and_axes.is_some() || params.clone_error_bars_and_legend.is_some();
    let groups = curvebook_doc::StyleCopyGroups {
        palette: params.clone_palette.unwrap_or(true),
        frame_and_axes: params.clone_frame_and_axes.unwrap_or(true),
        error_bars_and_legend: params.clone_error_bars_and_legend.unwrap_or(true),
        marks_and_annotations: params.clone_marks_and_annotations.unwrap_or(!any_legacy_flag_set),
    };
    let donor_id = parse_sheet_id(&params.donor_sheet_id)?;
    let donor_spec = require_graph_sheet(ctx.session.document(), &donor_id)?.spec.clone();

    let has_batch = params.target_sheet_ids.is_some();
    let mut raw_targets = Vec::new();
    if let Some(ref single) = params.sheet_id {
        raw_targets.push(parse_sheet_id(single)?);
    }
    if let Some(ref list) = params.target_sheet_ids {
        for raw_id in list {
            raw_targets.push(parse_sheet_id(raw_id)?);
        }
    }
    if raw_targets.is_empty() {
        return Err(
            EngineError::with_code(ErrorCode::BadInput, "provide `sheet_id` or `target_sheet_ids`").with_details(json!({ "pointer": "/sheet_id" }))
        );
    }

    let mut deduped: Vec<curvebook_doc::SheetId> = Vec::with_capacity(raw_targets.len());
    for tid in raw_targets {
        if !deduped.contains(&tid) {
            deduped.push(tid);
        }
    }

    let mut skipped_ids: Vec<String> = Vec::new();
    let mut validated_updates: Vec<(curvebook_doc::SheetId, GraphSpec)> = Vec::new();
    let mut total_preserved_overrides: usize = 0;
    for tid in deduped {
        if has_batch && tid == donor_id {
            skipped_ids.push(tid.as_str().to_owned());
            continue;
        }
        let mut updated = require_graph_sheet(ctx.session.document(), &tid)?.spec.clone();
        let outcome = updated.apply_style_from_selective(&donor_spec, groups);
        total_preserved_overrides = total_preserved_overrides.saturating_add(outcome.preserved_override_count);
        validate_graph_spec_in_doc(ctx.session.document(), &tid, &updated)?;
        validated_updates.push((tid, updated));
    }

    let first_target = validated_updates.first().map(|(id, spec)| (id.as_str().to_owned(), spec.primary_source_sheet_id.as_str().to_owned()));
    let mut applied_ids: Vec<String> = Vec::with_capacity(validated_updates.len());
    for (tid, updated) in validated_updates {
        let target = require_graph_sheet_mut(&mut ctx.session.doc, &tid)?;
        target.spec = updated;
        target.initialized = true;
        applied_ids.push(tid.as_str().to_owned());
    }

    let (primary_target_id, primary_source_sheet_id) =
        first_target.unwrap_or_else(|| (donor_id.as_str().to_owned(), donor_spec.primary_source_sheet_id.as_str().to_owned()));
    let mutated = !applied_ids.is_empty();
    let base_msg = if let [only_id] = applied_ids.as_slice() {
        format!("applied style from `{donor_id}` to `{only_id}`")
    } else {
        format!("applied style from `{donor_id}` to {} graph(s)", applied_ids.len())
    };
    let msg = if total_preserved_overrides > 0 { format!("{base_msg} (kept {total_preserved_overrides} target override(s))") } else { base_msg };
    Ok(CommandOutcome {
        command_id: String::from("graph.applyStyleFrom"),
        mutated,
        message: msg,
        payload: json!({
            "sheet_id": primary_target_id,
            "applied_sheet_ids": applied_ids,
            "skipped_sheet_ids": skipped_ids,
            "donor_sheet_id": donor_id.as_str(),
            "primary_source_sheet_id": primary_source_sheet_id,
            "clone_palette": groups.palette,
            "clone_frame_and_axes": groups.frame_and_axes,
            "clone_error_bars_and_legend": groups.error_bars_and_legend,
            "clone_marks_and_annotations": groups.marks_and_annotations,
            "preserved_override_count": total_preserved_overrides,
        }),
        warnings: Vec::new(),
    })
}

fn upgrade_legacy_graph_spec_to_unified(spec: &mut GraphSpec) -> usize {
    const EPS: f64 = 1e-6;
    const LEGACY_CLD_FONT_PT: f64 = 9.5;
    const LEGACY_EQUATION_FONT_PT: f64 = 10.0;
    const LEGACY_EMBEDDED_TABLE_FONT_PT: f64 = 7.5;

    let legacy = curvebook_chart::legacy_figure_style_for_family(spec.kind);
    let unified = curvebook_chart::UNIFIED_V1_STYLE;
    let mut preserved_overrides: usize = 0;

    spec.figure_style.profile = curvebook_doc::FigureStyleProfile::UnifiedV1;

    for cmp in &mut spec.comparisons {
        if (cmp.font_size_pt - legacy.annotation_pt).abs() <= EPS {
            cmp.font_size_pt = unified.annotation_pt;
        } else {
            preserved_overrides = preserved_overrides.saturating_add(1);
        }
        if (cmp.stroke_width_pt - legacy.axis_pt).abs() <= EPS {
            cmp.stroke_width_pt = unified.axis_pt;
        } else {
            preserved_overrides = preserved_overrides.saturating_add(1);
        }
    }

    if let Some(cld) = spec.compact_letter_display.as_mut() {
        if (cld.font_size_pt - LEGACY_CLD_FONT_PT).abs() <= EPS {
            cld.font_size_pt = unified.annotation_pt;
        } else {
            preserved_overrides = preserved_overrides.saturating_add(1);
        }
    }

    for ann in &mut spec.annotations {
        match ann {
            GraphAnnotation::ModelEquation { font_size_pt, .. } => {
                if (*font_size_pt - LEGACY_EQUATION_FONT_PT).abs() <= EPS {
                    *font_size_pt = unified.annotation_pt;
                } else {
                    preserved_overrides = preserved_overrides.saturating_add(1);
                }
            }
            GraphAnnotation::EmbeddedResultTable { style, .. } => {
                if (style.font_size_pt - LEGACY_EMBEDDED_TABLE_FONT_PT).abs() <= EPS {
                    style.font_size_pt = unified.dense_pt;
                } else {
                    preserved_overrides = preserved_overrides.saturating_add(1);
                }
            }
            _ => {}
        }
    }

    for series in &mut spec.series {
        for eb in [series.y_error_bars.as_mut(), series.x_error_bars.as_mut()].into_iter().flatten() {
            if (eb.stroke_width_pt - legacy.error_bar_pt).abs() <= EPS {
                eb.stroke_width_pt = unified.error_bar_pt;
            } else {
                preserved_overrides = preserved_overrides.saturating_add(1);
            }
            if (eb.cap_width_pt - legacy.error_cap_width_pt).abs() <= EPS {
                eb.cap_width_pt = unified.error_cap_width_pt;
            } else {
                preserved_overrides = preserved_overrides.saturating_add(1);
            }
        }
    }

    preserved_overrides
}

pub(crate) fn exec_graph_update_figure_style(ctx: &mut Ctx<'_>, params: GraphUpdateFigureStyleParams) -> Result<CommandOutcome, EngineError> {
    let all_graphs = params.all_graphs.unwrap_or(false);
    let target_ids: Vec<curvebook_doc::SheetId> = if all_graphs {
        ctx.session.document().graph_sheets.iter().map(|g| g.id.clone()).collect()
    } else if let Some(sid) = params.sheet_id.as_deref() {
        let id = parse_sheet_id(sid)?;
        let _ = require_graph_sheet(ctx.session.document(), &id)?;
        vec![id]
    } else {
        return Err(EngineError::with_code(ErrorCode::BadInput, "graph.updateFigureStyle requires `sheet_id` or `all_graphs: true`"));
    };

    let mut validated_updates: Vec<(curvebook_doc::SheetId, GraphSpec, usize)> = Vec::new();
    let mut skipped_ids: Vec<String> = Vec::new();
    for tid in target_ids {
        let current = &require_graph_sheet(ctx.session.document(), &tid)?.spec;
        if current.figure_style.profile == curvebook_doc::FigureStyleProfile::UnifiedV1 {
            skipped_ids.push(tid.as_str().to_owned());
            continue;
        }
        let mut updated = current.clone();
        let preserved = upgrade_legacy_graph_spec_to_unified(&mut updated);
        validate_graph_spec_in_doc(ctx.session.document(), &tid, &updated)?;
        validated_updates.push((tid, updated, preserved));
    }

    let mut updated_ids: Vec<String> = Vec::with_capacity(validated_updates.len());
    let mut total_preserved: usize = 0;
    for (tid, updated, preserved) in validated_updates {
        let target = require_graph_sheet_mut(&mut ctx.session.doc, &tid)?;
        target.spec = updated;
        updated_ids.push(tid.as_str().to_owned());
        total_preserved = total_preserved.saturating_add(preserved);
    }

    let mutated = !updated_ids.is_empty();
    let msg = if updated_ids.is_empty() {
        String::from("all targeted graph(s) already use the current UnifiedV1 figure style")
    } else if let [only_id] = updated_ids.as_slice() {
        format!("updated `{only_id}` to UnifiedV1 figure style (preserved {total_preserved} explicit element override(s))")
    } else {
        format!("updated {} graph(s) to UnifiedV1 figure style (preserved {total_preserved} explicit element override(s))", updated_ids.len())
    };
    Ok(CommandOutcome {
        command_id: String::from("graph.updateFigureStyle"),
        mutated,
        message: msg,
        payload: json!({
            "updated_sheet_ids": updated_ids,
            "skipped_sheet_ids": skipped_ids,
            "preserved_override_count": total_preserved,
            "all_graphs": all_graphs,
        }),
        warnings: Vec::new(),
    })
}

pub(crate) fn exec_graph_apply_canvas_preset(ctx: &mut Ctx<'_>, params: ApplyCanvasPresetParams) -> Result<CommandOutcome, EngineError> {
    let id = parse_sheet_id(&params.sheet_id)?;
    let preset = parse_figure_canvas_preset(&params.preset)?;
    let mode = parse_canvas_resize_mode(params.resize_mode.as_deref())?;

    mutate_graph_sheet(&mut ctx.session.doc, &id, true, false, |_, updated_spec| resize_graph_spec(updated_spec, preset.dimensions_pt(), mode))?;

    let scene = compile_scene_for_sheet(ctx.session.document(), &id)?;
    let issues = preflight_check_scene(&scene);
    Ok(CommandOutcome::mutated(
        "graph.applyCanvasPreset",
        format!("applied canvas preset `{preset:?}` to `{id}`"),
        json!({
            "sheet_id": id.as_str(),
            "preset": format!("{preset:?}"),
            "resize_mode": format!("{mode:?}"),
            "width_pt": scene.width_pt,
            "height_pt": scene.height_pt,
            "issues": issues,
        }),
    ))
}

pub(crate) fn exec_graph_preflight_check(ctx: &mut Ctx<'_>, params: PreflightCheckParams) -> Result<CommandOutcome, EngineError> {
    let id = parse_sheet_id(&params.sheet_id)?;
    let scene = compile_scene_for_sheet(ctx.session.document(), &id)?;
    let issues = preflight_check_scene(&scene);
    let passed = issues.is_empty();
    Ok(CommandOutcome::read_only(
        "graph.preflightCheck",
        format!("preflight checked `{id}` ({} issues)", issues.len()),
        json!({
            "sheet_id": id.as_str(),
            "width_pt": scene.width_pt,
            "height_pt": scene.height_pt,
            "passed": passed,
            "issue_count": issues.len(),
            "issues": issues,
        }),
    ))
}

pub(crate) struct GraphImageInsertArgs<'a> {
    pub command_id: &'static str,
    pub path: Option<&'a str>,
    pub bytes_base64: Option<&'a str>,
    pub asset_id: Option<&'a str>,
    pub bounds_pt: Option<&'a Value>,
    pub rotation_deg: Option<f64>,
    pub lock_aspect_ratio: Option<bool>,
    pub crop: Option<&'a Value>,
    pub border: Option<&'a Option<Value>>,
}

pub(crate) fn insert_image_on_graph(
    doc: &mut ProjectDocument,
    policy: &crate::ExternalPathPolicy,
    graph_id: &curvebook_doc::SheetId,
    args: GraphImageInsertArgs<'_>,
) -> Result<CommandOutcome, EngineError> {
    let canvas_size = require_graph_sheet(doc, graph_id)?.spec.canvas_size_pt;
    let resolved = crate::cmd::image::resolve_image_source(doc, policy, args.path, args.bytes_base64, args.asset_id)?;
    let bounds_pt = crate::cmd::image::parse_image_insert_bounds(args.bounds_pt, resolved.pixel_size, canvas_size.width, canvas_size.height)?;
    let rotation_deg = crate::cmd::image::parse_rotation_deg(args.rotation_deg, 0.0)?;
    let lock_aspect_ratio = args.lock_aspect_ratio.unwrap_or(true);
    let crop = crate::cmd::image::apply_crop_patch(args.crop, bounds_pt, curvebook_doc::CropInsetsPt::default())?;
    let border = crate::cmd::image::apply_border_patch(args.border, None)?;

    let ann_idx = mutate_graph_sheet(doc, graph_id, true, true, |_, spec| {
        spec.annotations.push(GraphAnnotation::EmbeddedImage {
            asset_id: resolved.asset_id.clone(),
            bounds_pt,
            rotation_deg,
            lock_aspect_ratio,
            crop,
            border,
        });
        Ok(spec.annotations.len() - 1)
    })?;

    Ok(CommandOutcome::mutated(
        args.command_id,
        format!("embedded {} image `{}` onto graph `{graph_id}`", resolved.media_type.mime_type(), resolved.asset_id),
        json!({
            "sheet_id": graph_id.as_str(),
            "annotation_index": ann_idx,
            "asset_id": resolved.asset_id,
            "media_type": resolved.media_type.mime_type(),
            "pixel_size": [resolved.pixel_size.0, resolved.pixel_size.1],
            "bounds_pt": bounds_pt,
        }),
    ))
}

pub(crate) fn exec_graph_insert_image(ctx: &mut Ctx<'_>, params: GraphInsertImageParams) -> Result<CommandOutcome, EngineError> {
    let graph_id = parse_sheet_id(&params.sheet_id)?;
    insert_image_on_graph(
        &mut ctx.session.doc,
        &ctx.session.path_policy,
        &graph_id,
        GraphImageInsertArgs {
            command_id: "graph.insertImage",
            path: params.path.as_deref(),
            bytes_base64: params.bytes_base64.as_deref(),
            asset_id: params.asset_id.as_deref(),
            bounds_pt: params.bounds_pt.as_ref(),
            rotation_deg: params.rotation_deg,
            lock_aspect_ratio: params.lock_aspect_ratio,
            crop: params.crop.as_ref(),
            border: params.border.as_ref(),
        },
    )
}

pub(crate) fn exec_graph_update_image(ctx: &mut Ctx<'_>, params: GraphUpdateImageParams) -> Result<CommandOutcome, EngineError> {
    let graph_id = parse_sheet_id(&params.sheet_id)?;
    let updated_summary = mutate_graph_sheet(&mut ctx.session.doc, &graph_id, false, true, |doc, spec| {
        let ann_len = spec.annotations.len();
        let Some(ann) = spec.annotations.get_mut(params.annotation_index) else {
            return Err(EngineError::with_code(
                ErrorCode::NotFound,
                format!("annotation_index {} out of bounds ({ann_len} annotations) on `{graph_id}`", params.annotation_index),
            )
            .with_details(json!({ "pointer": "/annotation_index" })));
        };
        let GraphAnnotation::EmbeddedImage { asset_id, bounds_pt, rotation_deg, lock_aspect_ratio, crop, border } = ann else {
            return Err(bad_input_ptr(
                "/annotation_index",
                format!("annotation {} on `{graph_id}` is not an embedded image", params.annotation_index),
            ));
        };
        let asset_id_str = asset_id.clone();
        let intrinsic_px = doc.image_asset(&asset_id_str).map(|a| a.pixel_size);
        apply_opt!(params.lock_aspect_ratio => *lock_aspect_ratio);
        crate::cmd::image::apply_image_bounds_update(
            bounds_pt,
            params.bounds_pt.as_ref(),
            params.width_pt,
            params.height_pt,
            *lock_aspect_ratio,
            intrinsic_px,
        )?;
        *rotation_deg = crate::cmd::image::parse_rotation_deg(params.rotation_deg, *rotation_deg)?;
        *crop = crate::cmd::image::apply_crop_patch(params.crop.as_ref(), *bounds_pt, *crop)?;
        *border = crate::cmd::image::apply_border_patch(params.border.as_ref(), *border)?;
        Ok(json!({
            "sheet_id": graph_id.as_str(),
            "annotation_index": params.annotation_index,
            "asset_id": asset_id_str,
            "bounds_pt": *bounds_pt,
            "rotation_deg": *rotation_deg,
            "lock_aspect_ratio": *lock_aspect_ratio,
            "crop": *crop,
            "border": *border,
        }))
    })?;
    Ok(CommandOutcome::mutated("graph.updateImage", format!("updated embedded image on graph `{graph_id}`"), updated_summary))
}

fn next_unique_axis_link_group_id(doc: &ProjectDocument, slot: AxisSlot) -> String {
    let prefix = match slot {
        AxisSlot::X => "link_x",
        AxisSlot::Y => "link_y",
    };
    let mut n = 1usize;
    loop {
        let candidate = format!("{prefix}_{n}");
        if doc.axis_link_group(&candidate).is_none() {
            return candidate;
        }
        n = n.saturating_add(1);
    }
}

fn sync_linked_axis_after_edit(
    doc: &mut ProjectDocument,
    edited_id: &SheetId,
    slot: AxisSlot,
    old_axis: &AxisSpec,
    new_axis: &AxisSpec,
    propagate_structure: bool,
) {
    let Some(group_idx) = doc.axis_link_groups.iter().position(|g| g.axis_slot == slot && g.members.iter().any(|m| m == edited_id)) else {
        return;
    };
    let structure_changed = !old_axis.has_compatible_link_structure(new_axis);
    let old_limits = old_axis.segments.first().map(|s| (s.min, s.max));
    let new_limits = new_axis.segments.first().map(|s| (s.min, s.max));
    let limits_changed = new_axis.segments.len() == 1 && old_limits != new_limits;

    let peer_ids: Vec<SheetId> =
        doc.axis_link_groups.get(group_idx).map(|g| g.members.iter().filter(|m| *m != edited_id).cloned().collect()).unwrap_or_default();

    if structure_changed && propagate_structure {
        for peer_id in &peer_ids {
            if let Some(peer) = doc.graph_sheet_mut(peer_id) {
                let peer_axis = peer.spec.axis_for_slot_mut(slot);
                peer_axis.segments = new_axis.segments.clone();
                peer_axis.gap_width_pt = new_axis.gap_width_pt;
                peer_axis.break_ornament = new_axis.break_ornament;
            }
        }
    }

    if limits_changed {
        let (new_min, new_max) = new_limits.unwrap_or((None, None));
        if let Some(group) = doc.axis_link_groups.get_mut(group_idx) {
            group.manual_limits = match (new_min, new_max) {
                (Some(lo), Some(hi)) if lo.is_finite() && hi.is_finite() && lo < hi => Some((lo, hi)),
                (None, None) => None,
                _ => group.manual_limits,
            };
        }
        for peer_id in &peer_ids {
            if let Some(peer) = doc.graph_sheet_mut(peer_id)
                && let Some(seg) = peer.spec.axis_for_slot_mut(slot).segments.first_mut()
            {
                seg.min = new_min;
                seg.max = new_max;
            }
        }
    }
}

pub(crate) fn exec_graph_link_axes(ctx: &mut Ctx<'_>, params: GraphLinkAxesParams) -> Result<CommandOutcome, EngineError> {
    let doc = &mut ctx.session.doc;
    if let Some(raw_axis) = params.axis.as_deref()
        && AxisSlot::from_name(raw_axis).is_none()
    {
        return Err(bad_input_ptr("/axis", format!("unknown axis `{raw_axis}`; expected `x` or `y`")));
    }
    if params.sheet_ids.is_empty() {
        return Err(bad_input_ptr("/sheet_ids", "`sheet_ids` must contain at least one graph sheet ID"));
    }

    let mut member_ids: Vec<SheetId> = Vec::with_capacity(params.sheet_ids.len());
    for (idx, raw) in params.sheet_ids.iter().enumerate() {
        let sid = parse_sheet_id(raw)?;
        if doc.graph_sheet(&sid).is_none() {
            return Err(EngineError::with_code(ErrorCode::NotFound, format!("graph sheet `{sid}` not found"))
                .with_details(json!({ "pointer": format!("/sheet_ids/{idx}"), "sheet_id": sid.as_str() })));
        }
        if !member_ids.contains(&sid) {
            member_ids.push(sid);
        }
    }

    let existing_group_idx = params.group_id.as_deref().and_then(|gid| doc.axis_link_groups.iter().position(|g| g.id == gid));
    let slot = match (existing_group_idx, params.axis.as_deref()) {
        (Some(idx), Some(raw_axis)) => {
            let parsed =
                AxisSlot::from_name(raw_axis).ok_or_else(|| bad_input_ptr("/axis", format!("unknown axis `{raw_axis}`; expected `x` or `y`")))?;
            let existing_slot = doc.axis_link_groups.get(idx).map(|g| g.axis_slot);
            if existing_slot != Some(parsed) {
                return Err(bad_input_ptr("/axis", format!("group `{}` links a different axis slot", params.group_id.as_deref().unwrap_or(""))));
            }
            parsed
        }
        (Some(idx), None) => doc
            .axis_link_groups
            .get(idx)
            .map(|g| g.axis_slot)
            .ok_or_else(|| EngineError::with_code(ErrorCode::InternalError, "axis link group disappeared"))?,
        (None, Some(raw_axis)) => {
            AxisSlot::from_name(raw_axis).ok_or_else(|| bad_input_ptr("/axis", format!("unknown axis `{raw_axis}`; expected `x` or `y`")))?
        }
        (None, None) => {
            return Err(bad_input_ptr("/axis", "missing `axis` (`x` or `y`) when creating a new axis link group"));
        }
    };

    let manual_limits = match params.manual_limits {
        Some([lo, hi]) => {
            if !lo.is_finite() || !hi.is_finite() || lo >= hi {
                return Err(bad_input_ptr("/manual_limits", "`manual_limits` must be finite `[min, max]` with `min < max`"));
            }
            Some((lo, hi))
        }
        None => None,
    };

    // Reference axis for transform & break compatibility check: first existing member, else first requested member.
    let ref_graph_id: SheetId = existing_group_idx
        .and_then(|idx| doc.axis_link_groups.get(idx).and_then(|g| g.members.first().cloned()))
        .or_else(|| member_ids.first().cloned())
        .ok_or_else(|| bad_input_ptr("/sheet_ids", "`sheet_ids` must be non-empty"))?;
    let ref_axis = require_graph_sheet(doc, &ref_graph_id)?.spec.axis_for_slot(slot).clone();

    let will_apply_manual_limits =
        manual_limits.is_some() || existing_group_idx.and_then(|idx| doc.axis_link_groups.get(idx)).is_some_and(|g| g.manual_limits.is_some());
    if will_apply_manual_limits && ref_axis.segments.len() != 1 {
        return Err(bad_input_ptr("/manual_limits", "`manual_limits` cannot be applied to a broken axis (`segments.len() != 1`)"));
    }

    let target_group_id_opt = existing_group_idx.and_then(|idx| doc.axis_link_groups.get(idx).map(|g| g.id.clone()));
    for sid in &member_ids {
        let g = require_graph_sheet(doc, sid)?;
        if !g.spec.axis_is_linkable(slot) {
            return Err(EngineError::with_code(
                ErrorCode::BadInput,
                format!("graph `{sid}` does not have a continuous linkable {} axis (categorical axes cannot link)", slot.as_str()),
            ));
        }
        let axis = g.spec.axis_for_slot(slot);
        if !ref_axis.has_compatible_link_structure(axis) {
            return Err(EngineError::with_code(
                ErrorCode::BadInput,
                format!("graph `{sid}` {} axis has a mismatched scale transform or axis breaks compared to `{ref_graph_id}`", slot.as_str()),
            ));
        }
        if let Some(existing) = doc.axis_link_group_for_graph(sid, slot)
            && target_group_id_opt.as_deref() != Some(existing.id.as_str())
        {
            return Err(EngineError::with_code(
                ErrorCode::BadInput,
                format!("graph `{sid}` {} axis is already linked in group `{}`; unlink it first", slot.as_str(), existing.id),
            ));
        }
    }

    let (group_id, effective_manual_limits, final_members) = if let Some(idx) = existing_group_idx {
        let Some(group) = doc.axis_link_groups.get_mut(idx) else {
            return Err(EngineError::with_code(ErrorCode::InternalError, "axis link group index out of bounds"));
        };
        if let Some(ref new_name) = params.name {
            curvebook_doc::validate_title(new_name)?;
            group.name = new_name.clone();
        }
        for sid in &member_ids {
            if !group.members.contains(sid) {
                group.members.push(sid.clone());
            }
        }
        if let Some(lims) = manual_limits {
            group.manual_limits = Some(lims);
        }
        (group.id.clone(), group.manual_limits, group.members.clone())
    } else {
        if doc.axis_link_groups.len() >= MAX_AXIS_LINK_GROUPS {
            return Err(EngineError::with_code(ErrorCode::ResourceLimit, format!("axis link group count exceeds maximum {MAX_AXIS_LINK_GROUPS}")));
        }
        let gid = match params.group_id {
            Some(explicit) => {
                if explicit.trim().is_empty() {
                    return Err(bad_input_ptr("/group_id", "`group_id` must be non-empty"));
                }
                curvebook_doc::validate_title(&explicit)?;
                explicit
            }
            None => next_unique_axis_link_group_id(doc, slot),
        };
        let name = match params.name {
            Some(n) => {
                curvebook_doc::validate_title(&n)?;
                n
            }
            None => format!("Linked {} {}", slot.as_str().to_ascii_uppercase(), doc.axis_link_groups.len() + 1),
        };
        let group = AxisLinkGroup { id: gid.clone(), name, axis_slot: slot, members: member_ids.clone(), manual_limits };
        group.validate()?;
        doc.axis_link_groups.push(group);
        (gid, manual_limits, member_ids)
    };

    if let Some((lo, hi)) = effective_manual_limits {
        for sid in &final_members {
            if let Some(g) = doc.graph_sheet_mut(sid) {
                let axis = g.spec.axis_for_slot_mut(slot);
                if axis.segments.len() != 1 {
                    return Err(bad_input_ptr("/manual_limits", "`manual_limits` cannot be applied to a broken axis (`segments.len() != 1`)"));
                }
                if let Some(seg) = axis.segments.first_mut() {
                    seg.min = Some(lo);
                    seg.max = Some(hi);
                }
                g.spec.validate()?;
            }
        }
    }

    let member_strs: Vec<&str> = final_members.iter().map(SheetId::as_str).collect();
    Ok(CommandOutcome::mutated(
        "graph.linkAxes",
        format!("linked {} graph(s) on {} axis in group `{group_id}`", member_strs.len(), slot.as_str()),
        json!({
            "group_id": group_id,
            "axis": slot.as_str(),
            "members": member_strs,
            "manual_limits": effective_manual_limits,
        }),
    ))
}

pub(crate) fn exec_graph_unlink_axes(ctx: &mut Ctx<'_>, params: GraphUnlinkAxesParams) -> Result<CommandOutcome, EngineError> {
    let doc = &mut ctx.session.doc;
    if params.sheet_id.is_none() && params.group_id.is_none() {
        return Err(bad_input("provide `sheet_id`, `group_id`, or both to unlink axes"));
    }
    let slot_filter = params
        .axis
        .as_deref()
        .map(|raw| AxisSlot::from_name(raw).ok_or_else(|| bad_input_ptr("/axis", format!("unknown axis `{raw}`; expected `x` or `y`"))))
        .transpose()?;

    let mut removed_count = 0usize;
    if let Some(ref raw_sheet) = params.sheet_id {
        let sid = parse_sheet_id(raw_sheet)?;
        let _ = require_graph_sheet(doc, &sid)?;
        if let Some(ref gid) = params.group_id
            && doc.axis_link_group(gid).is_none()
        {
            return Err(EngineError::with_code(ErrorCode::NotFound, format!("axis link group `{gid}` not found")));
        }
        for group in &mut doc.axis_link_groups {
            if let Some(ref gid) = params.group_id
                && group.id != *gid
            {
                continue;
            }
            if let Some(slot) = slot_filter
                && group.axis_slot != slot
            {
                continue;
            }
            let before = group.members.len();
            group.members.retain(|m| m != &sid);
            if group.members.len() < before {
                removed_count += 1;
            }
        }
        doc.axis_link_groups.retain(|g| !g.members.is_empty());
    } else if let Some(ref gid) = params.group_id {
        let before = doc.axis_link_groups.len();
        doc.axis_link_groups.retain(|g| g.id != *gid);
        if doc.axis_link_groups.len() == before {
            return Err(EngineError::with_code(ErrorCode::NotFound, format!("axis link group `{gid}` not found")));
        }
        removed_count = 1;
    }

    Ok(CommandOutcome::mutated(
        "graph.unlinkAxes",
        format!("unlinked {removed_count} axis link membership(s)"),
        json!({ "unlinked_count": removed_count }),
    ))
}

pub(crate) fn exec_graph_dismiss_advisory(ctx: &mut Ctx<'_>, params: GraphDismissAdvisoryParams) -> Result<CommandOutcome, EngineError> {
    let graph_id = parse_sheet_id(&params.sheet_id)?;
    let code = params.code.trim().to_owned();
    if code.is_empty() || code.len() > 128 {
        return Err(bad_input_ptr("/code", "advisory `code` must be non-empty and <= 128 bytes"));
    }
    let (mutated, dismissed) = mutate_graph_sheet(&mut ctx.session.doc, &graph_id, false, true, |_doc, spec| {
        if spec.dismissed_advisories.iter().any(|c| c == &code) {
            return Ok((false, spec.dismissed_advisories.clone()));
        }
        if spec.dismissed_advisories.len() >= 64 {
            return Err(EngineError::with_code(
                ErrorCode::ResourceLimit,
                format!("graph `{graph_id}` already has the maximum of 64 dismissed advisories"),
            ));
        }
        spec.dismissed_advisories.push(code.clone());
        Ok((true, spec.dismissed_advisories.clone()))
    })?;
    Ok(CommandOutcome {
        command_id: String::from("graph.dismissAdvisory"),
        mutated,
        message: if mutated {
            format!("dismissed advisory `{code}` on graph `{graph_id}`")
        } else {
            format!("advisory `{code}` was already dismissed on graph `{graph_id}`")
        },
        payload: json!({
            "sheet_id": graph_id.as_str(),
            "code": code,
            "dismissed_advisories": dismissed,
        }),
        warnings: Vec::new(),
    })
}

pub(crate) fn exec_graph_restore_advisories(ctx: &mut Ctx<'_>, params: GraphRestoreAdvisoriesParams) -> Result<CommandOutcome, EngineError> {
    let graph_id = parse_sheet_id(&params.sheet_id)?;
    let filter_code = match params.code {
        Some(raw) => {
            let trimmed = raw.trim().to_owned();
            if trimmed.is_empty() || trimmed.len() > 128 {
                return Err(bad_input_ptr("/code", "advisory `code` must be non-empty and <= 128 bytes"));
            }
            Some(trimmed)
        }
        None => None,
    };
    let (restored_count, dismissed) = mutate_graph_sheet(&mut ctx.session.doc, &graph_id, false, true, |_doc, spec| {
        let before = spec.dismissed_advisories.len();
        if let Some(target) = &filter_code {
            spec.dismissed_advisories.retain(|c| c != target);
        } else {
            spec.dismissed_advisories.clear();
        }
        let removed = before.saturating_sub(spec.dismissed_advisories.len());
        Ok((removed, spec.dismissed_advisories.clone()))
    })?;
    Ok(CommandOutcome {
        command_id: String::from("graph.restoreAdvisories"),
        mutated: restored_count > 0,
        message: format!("restored {restored_count} advisory warning(s) on graph `{graph_id}`"),
        payload: json!({
            "sheet_id": graph_id.as_str(),
            "restored_count": restored_count,
            "dismissed_advisories": dismissed,
        }),
        warnings: Vec::new(),
    })
}

pub(crate) fn exec_graph_set_direct_label_offset(ctx: &mut Ctx<'_>, params: GraphSetDirectLabelOffsetParams) -> Result<CommandOutcome, EngineError> {
    let graph_id = parse_sheet_id(&params.sheet_id)?;
    if let Some([dx, dy]) = params.offset_pt
        && (!dx.is_finite() || !dy.is_finite())
    {
        return Err(bad_input_ptr("/offset_pt", "`offset_pt` coordinates must be finite"));
    }
    let next_offset = params.offset_pt.map(|[dx, dy]| (dx, dy));
    let mutated = mutate_graph_sheet(&mut ctx.session.doc, &graph_id, false, true, |_doc, spec| {
        let series_len = spec.series.len();
        let Some(series) = spec.series.get_mut(params.series_index) else {
            return Err(bad_input_ptr(
                "/series_index",
                format!("`series_index` {} out of bounds ({series_len} series) on `{graph_id}`", params.series_index),
            ));
        };
        let changed = series.direct_label_offset_pt != next_offset;
        series.direct_label_offset_pt = next_offset;
        Ok(changed)
    })?;
    Ok(CommandOutcome {
        command_id: String::from("graph.setDirectLabelOffset"),
        mutated,
        message: format!("updated direct label offset for series {} on graph `{graph_id}`", params.series_index),
        payload: json!({
            "sheet_id": graph_id.as_str(),
            "series_index": params.series_index,
            "offset_pt": params.offset_pt,
        }),
        warnings: Vec::new(),
    })
}
