//! Core graph command handlers: create, initialize, formatting, kind/spec/axes/series, style, canvas presets, preflight, and images.

use curvebook_doc::{
    AdditionalTick, AnalysisKind, AxisLinkGroup, AxisSlot, AxisSpec, CartesianOrientation, DocError, ErrorCode, GraphKind, GraphSheet, GraphSpec,
    GraphicalDataObject, HistogramDisplayStyle, HistogramSpec, MAX_AXIS_LINK_GROUPS, MAX_SHEETS_PER_PROJECT, ProjectDocument, RegressionOverlaySpec,
    ResultStatus, SeriesSpec, SheetId,
};
use serde_json::{Value, json};

use super::annotation_patch::{
    is_default_frequency_y_title, parse_estimation_plot_spec, parse_graph_kind, parse_heatmap_label_spec, parse_histogram_spec, parse_volcano_spec,
};
use super::axis_series_patch::{
    apply_axis_updates, apply_parsed_series_patch, apply_single_series_patch, default_series_like, parse_multivariate_encoding, parse_series_patch,
    resolve_series_target_index,
};
use super::helpers::{
    dataset_display_title, lookup_preset_strict, mutate_graph_sheet, parse_preset_options, parse_rgba8, resolve_graph_create_source_sheet,
    resolve_source_data_sheet, validate_graph_spec_in_doc,
};
use super::params::{
    GraphCreateParams, GraphInitializeParams, GraphSetAdditionalTicksParams, GraphSetAxesParams, GraphSetKindParams, GraphSetSeriesParams,
    GraphSetSpecParams,
};
use crate::cmd::Ctx;
use crate::cmd::analysis::{json_contains_null, json_object_has_all_keys, merge_json_struct, strip_keys, strip_null_default_keys};
use crate::cmd::graph_presets::{
    GraphPreset, GraphPresetOptions, apply_graph_kind_only, apply_graph_preset, default_preset_for_source, presets as graph_preset_catalog,
    validate_graph_preset_options_with_current_arrangement,
};
use crate::cmd::helpers::{
    bad_input, bad_input_ptr, next_unique_sheet_id, next_unique_sheet_id_excluding, parse_serde_enum, parse_sheet_id, require_graph_sheet,
    require_graph_sheet_mut, sheet_id_exists, validate_point_override_in_bounds,
};
use crate::cmd::params::deserialize_strict;
use crate::{CommandOutcome, EngineError};

mod axes_advisories;
mod point_format;
mod style_images;
mod validation;
use validation::reconcile_point_overrides_on_series_change;

pub(crate) use axes_advisories::{
    exec_graph_dismiss_advisory, exec_graph_link_axes, exec_graph_restore_advisories, exec_graph_set_direct_label_offset, exec_graph_unlink_axes,
};
use axes_advisories::{next_unique_axis_link_group_id, sync_linked_axis_after_edit};
pub(crate) use point_format::exec_graph_format_selected_points;
pub(crate) use style_images::{
    GraphImageInsertArgs, exec_graph_apply_canvas_preset, exec_graph_apply_style, exec_graph_apply_style_from, exec_graph_insert_image,
    exec_graph_preflight_check, exec_graph_update_figure_style, exec_graph_update_image, insert_image_on_graph,
};

pub(in crate::cmd) fn configure_histogram_from_frequency_spec(
    spec: &mut GraphSpec,
    fd: &curvebook_doc::FrequencyDistributionSpec,
    preserve_display_style: bool,
    preserve_cumulative: bool,
) {
    let eff_cumulative = if preserve_cumulative { spec.histogram.cumulative } else { fd.output_mode.is_cumulative() };
    let eff_output_mode = fd.output_mode.with_cumulative(eff_cumulative);
    spec.x_axis.title = String::from("Bin center");
    let cur_y = spec.y_axis.title.trim();
    if !preserve_cumulative || cur_y.is_empty() || cur_y == "Y" || is_default_frequency_y_title(cur_y) {
        spec.y_axis.title = eff_output_mode.label().to_owned();
    }
    spec.histogram = HistogramSpec {
        display_style: if preserve_display_style { spec.histogram.display_style } else { HistogramDisplayStyle::Bars },
        cumulative: eff_cumulative,
        show_gaussian_overlay: fd.overlay_gaussian,
        binning_rule: fd.binning_rule,
        output_mode: eff_output_mode,
        ..HistogramSpec::default()
    };
}

fn parse_requested_kind_for_preset(val: &Value, preset: &GraphPreset) -> Result<Option<GraphKind>, EngineError> {
    match val {
        Value::Null => Ok(None),
        Value::String(s) if s.trim().is_empty() => Ok(None),
        Value::String(s) if s.trim().eq_ignore_ascii_case("diagnostic") && matches!(preset.graph_kind, GraphKind::Diagnostic(_)) => {
            Ok(Some(preset.graph_kind))
        }
        v => parse_graph_kind(v).map(Some).map_err(|e| bad_input_ptr("/kind", e.message())),
    }
}

fn preset_accepts_requested_kind(preset: &GraphPreset, req_kind: GraphKind, resolved: GraphKind) -> bool {
    if req_kind == resolved {
        return true;
    }
    if matches!(resolved, GraphKind::Diagnostic(_)) {
        let compat_table = match req_kind {
            GraphKind::Xy => Some(curvebook_doc::TableKind::Xy),
            GraphKind::Column => Some(curvebook_doc::TableKind::Column),
            GraphKind::Grouped => Some(curvebook_doc::TableKind::Grouped),
            GraphKind::Contingency => Some(curvebook_doc::TableKind::Contingency),
            GraphKind::Survival => Some(curvebook_doc::TableKind::Survival),
            GraphKind::PartsOfWhole => Some(curvebook_doc::TableKind::PartsOfWhole),
            GraphKind::MultipleVariables => Some(curvebook_doc::TableKind::MultipleVariables),
            GraphKind::Histogram | GraphKind::Diagnostic(_) => None,
        };
        if let Some(tk) = compat_table
            && preset.compatible_tables.contains(&tk)
        {
            return true;
        }
    }
    false
}

fn resolved_y_error_bar_metric(spec: &GraphSpec) -> Option<curvebook_doc::ErrorBarMetric> {
    spec.series.first().and_then(|s| s.y_error_bars.map(|eb| eb.metric))
}

/// Attach the latest up-to-date compatible regression fit overlay for `data_id` onto an XY graph's
/// matching series, clearing straight point-to-point connecting lines so they do not fight the fitted curve.
fn auto_attach_xy_regression_overlay(doc: &ProjectDocument, data_id: &SheetId, spec: &mut GraphSpec) {
    if spec.kind != GraphKind::Xy {
        return;
    }
    let Some(latest_fit) = doc.result_sheets.iter().rev().find(|rs| {
        rs.status == ResultStatus::UpToDate
            && rs.analysis.source_sheet_id.as_ref() == Some(data_id)
            && super::overlays::is_xy_overlay_compatible_kind(&rs.analysis.kind)
            && rs.fitted_curves.iter().any(|fc| !fc.equation_id.eq_ignore_ascii_case("ROC"))
    }) else {
        return;
    };
    for series in &mut spec.series {
        if series.regression_overlay.is_some() || series.source_sheet_id != *data_id {
            continue;
        }
        let has_curve =
            latest_fit.fitted_curves.iter().any(|fc| !fc.equation_id.eq_ignore_ascii_case("ROC") && fc.data_set_index == series.data_set_index);
        if !has_curve {
            continue;
        }
        series.regression_overlay = Some(RegressionOverlaySpec {
            result_sheet_id: latest_fit.id.clone(),
            sample_segments: 256,
            show_confidence_band: false,
            show_prediction_band: false,
            shaded_ribbon: false,
        });
        if let GraphicalDataObject::ScatterAndLine { line, .. } = &mut series.gdo {
            *line = None;
        }
    }
}

fn resolve_graph_create_preset_and_kind(
    ds: &curvebook_doc::DataSheet,
    freq_source_spec: Option<&curvebook_doc::FrequencyDistributionSpec>,
    option_id: Option<&str>,
    kind_val: Option<&Value>,
) -> Result<Option<(&'static GraphPreset, GraphKind)>, EngineError> {
    match option_id {
        Some(opt) => {
            let preset = lookup_preset_strict(opt)?;
            let req = match kind_val {
                None => None,
                Some(v) => parse_requested_kind_for_preset(v, preset)?,
            };
            let resolved = preset.resolve_kind(req, Some(ds.kind()));
            if let Some(req_kind) = req
                && !preset_accepts_requested_kind(preset, req_kind, resolved)
            {
                return Err(bad_input_ptr(
                    "/kind",
                    format!("graph preset `{}` does not support `kind: {req_kind:?}` (preset resolves to `{resolved:?}`)", preset.id),
                )
                .with_remediation("Choose a compatible `kind` for this `option_id`, or omit `kind` to use the preset default."));
            }
            Ok(Some((preset, resolved)))
        }
        // Naming the graph kind the table opens with gives the same graph as leaving `kind` out.
        None => Ok(kind_val.map(parse_graph_kind).transpose()?.filter(|kind| *kind != GraphSpec::default_for_data_sheet(ds).kind).map(|kind| {
            let preset = if kind == GraphKind::Histogram
                && let Some(fd) = freq_source_spec
            {
                if fd.output_mode.is_cumulative() { &graph_preset_catalog::HIST_CUMULATIVE } else { &graph_preset_catalog::HIST_BARS }
            } else {
                default_preset_for_source(kind, Some(ds), &GraphPresetOptions::default(), None)
            };
            (preset, kind)
        })),
    }
}

fn apply_graph_create_preset_or_frequency(
    graph: &mut GraphSheet,
    preset_and_kind: Option<(&'static GraphPreset, GraphKind)>,
    freq_source_spec: Option<&curvebook_doc::FrequencyDistributionSpec>,
    has_explicit_option_id: bool,
) {
    if let Some((preset, kind)) = preset_and_kind {
        apply_graph_preset(&mut graph.spec, preset, kind, &GraphPresetOptions::default(), true);
        if kind == GraphKind::Histogram
            && let Some(fd) = freq_source_spec
        {
            configure_histogram_from_frequency_spec(&mut graph.spec, fd, true, has_explicit_option_id);
        }
        graph.initialized = true;
    } else if let Some(fd) = freq_source_spec {
        let hist_preset = if fd.output_mode.is_cumulative() { &graph_preset_catalog::HIST_CUMULATIVE } else { &graph_preset_catalog::HIST_BARS };
        apply_graph_preset(&mut graph.spec, hist_preset, GraphKind::Histogram, &GraphPresetOptions::default(), true);
        configure_histogram_from_frequency_spec(&mut graph.spec, fd, true, false);
        graph.initialized = true;
    }
}

pub(crate) fn exec_graph_create(ctx: &mut Ctx<'_>, params: GraphCreateParams) -> Result<CommandOutcome, EngineError> {
    let doc = &mut ctx.session.doc;

    let data_id = parse_sheet_id(&params.data_sheet_id)?;
    let (ds, res_title_opt) = resolve_graph_create_source_sheet(doc, &data_id)?;
    let freq_source_spec = doc.result_sheet(&data_id).and_then(|res| match &res.analysis.kind {
        AnalysisKind::FrequencyDistribution(fd) => Some(fd.clone()),
        _ => None,
    });
    let option_id = params.option_id.as_deref().map(str::trim).filter(|s| !s.is_empty());
    let preset_and_kind = resolve_graph_create_preset_and_kind(ds, freq_source_spec.as_ref(), option_id, params.kind.as_ref())?;
    let kind_named = option_id.is_some() || params.kind.is_some();
    if let Some(ref y_title) = params.y_axis_title {
        curvebook_doc::validate_title(y_title)?;
    }

    if params.one_per_data_set.unwrap_or(false) {
        if let Some(ref title) = params.title {
            curvebook_doc::validate_title(title)?;
        }
        let seed_id = next_unique_sheet_id(doc, "graph")?;
        let mut proto = GraphSheet::new_uninitialized_for_data(seed_id, ds)?;
        apply_graph_create_preset_or_frequency(&mut proto, preset_and_kind, freq_source_spec.as_ref(), option_id.is_some());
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

            let series_title = dataset_display_title(ds, proto_series.data_set_index)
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
            graph.spec.title = if params.title.is_some() { title } else { String::new() };
            graph.spec.custom_title = params.title.is_some();
            graph.spec.primary_source_sheet_id = data_id.clone();
            let mut single_series = proto_series.clone();
            single_series.source_sheet_id = data_id.clone();
            graph.spec.series = vec![single_series];
            if option_id.is_none() {
                auto_attach_xy_regression_overlay(doc, &data_id, &mut graph.spec);
            }
            if let Some(ref y_title) = params.y_axis_title {
                graph.spec.y_axis.title = y_title.clone();
            }
            graph.initialized = if kind_named { params.initialized.unwrap_or(true) } else { params.initialized.unwrap_or(proto.initialized) };
            validate_graph_spec_in_doc(doc, &graph.id, &graph.spec)?;
            candidates.push(graph);
        }

        let ds_title = ds.title.clone();
        let created_ids: Vec<String> = candidates.iter().map(|g| g.id.as_str().to_owned()).collect();
        let created_sheet_ids: Vec<SheetId> = candidates.iter().map(|g| g.id.clone()).collect();
        let first = candidates.first().ok_or_else(|| EngineError::with_code(ErrorCode::InternalError, "no graph candidates created"))?;
        let first_id = first.id.as_str().to_owned();
        let first_title = first.title.clone();
        let first_init = first.initialized;
        let first_kind = first.spec.kind;
        let first_eb_metric = resolved_y_error_bar_metric(&first.spec);
        let link_x = n >= 2 && first.spec.axis_is_linkable(AxisSlot::X);
        let link_y = n >= 2 && first.spec.axis_is_linkable(AxisSlot::Y);
        for graph in candidates {
            doc.add_graph_sheet(graph)?;
        }
        let mut created_link_group_ids: Vec<String> = Vec::new();
        for (enabled, slot) in [(link_x, AxisSlot::X), (link_y, AxisSlot::Y)] {
            if enabled && doc.axis_link_groups.len() < MAX_AXIS_LINK_GROUPS {
                let gid = next_unique_axis_link_group_id(doc, slot);
                let name = format!("{ds_title} ({})", slot.as_str().to_ascii_uppercase());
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
                "error_bar_metric": first_eb_metric,
                "axis_link_group_ids": created_link_group_ids,
            }),
        ));
    }

    let id = match params.sheet_id.as_deref() {
        Some(raw_id) => parse_sheet_id(raw_id)?,
        None => next_unique_sheet_id(doc, "graph")?,
    };

    let mut graph = GraphSheet::new_uninitialized_for_data(id.clone(), ds)?;
    if params.title.is_none()
        && let Some(ref res_title) = res_title_opt
    {
        graph.title = res_title.clone();
        graph.spec.title.clear();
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
    let estimation_source_mode = if kind_named { None } else { super::helpers::estimation_graph_mode_for_result(doc, &data_id) };
    let effective_preset_and_kind = if estimation_source_mode.is_some() {
        Some((&graph_preset_catalog::DIAG_ESTIMATION_PLOT, GraphKind::Diagnostic(curvebook_doc::DiagnosticPlotKind::EstimationPlot)))
    } else {
        preset_and_kind
    };
    if !kind_named || effective_preset_and_kind.is_some() {
        apply_graph_create_preset_or_frequency(&mut graph, effective_preset_and_kind, freq_source_spec.as_ref(), option_id.is_some());
    }
    if graph.spec.kind == GraphKind::Diagnostic(curvebook_doc::DiagnosticPlotKind::ResidualPlot) {
        graph.spec.residual_x_axis = Some(curvebook_doc::ResidualPlotXAxis::Predictor);
        if doc.result_sheet(&data_id).is_some_and(|r| r.residual_definition.as_ref().is_some_and(|d| d.kind == curvebook_doc::ResidualKind::Weighted))
        {
            graph.spec.residual_y_kind = Some(curvebook_doc::ResidualPlotKind::Weighted);
        }
    }
    if let Some(mode) = estimation_source_mode {
        graph.spec.estimation.comparison_mode = mode;
        graph.initialized = params.initialized.unwrap_or(true);
    } else if kind_named {
        graph.initialized = params.initialized.unwrap_or(true);
    } else if let Some(init) = params.initialized {
        graph.initialized = init;
    }
    if option_id.is_none() {
        auto_attach_xy_regression_overlay(doc, &data_id, &mut graph.spec);
    }
    if let Some(ref y_title) = params.y_axis_title {
        graph.spec.y_axis.title = y_title.clone();
    }
    curvebook_doc::validate_title(&graph.title)?;
    validate_graph_spec_in_doc(doc, &graph.id, &graph.spec)?;

    let title = graph.title.clone();
    let initialized = graph.initialized;
    let kind = graph.spec.kind;
    let error_bar_metric = resolved_y_error_bar_metric(&graph.spec);
    doc.add_graph_sheet(graph)?;

    Ok(CommandOutcome::mutated(
        "graph.create",
        format!("created graph `{id}`"),
        json!({
            "sheet_id": id.as_str(),
            "data_sheet_id": data_id.as_str(),
            "title": title,
            "initialized": initialized,
            "kind": kind,
            "error_bar_metric": error_bar_metric,
        }),
    ))
}

pub(crate) fn exec_graph_initialize(ctx: &mut Ctx<'_>, params: GraphInitializeParams) -> Result<CommandOutcome, EngineError> {
    let id = parse_sheet_id(&params.sheet_id)?;
    let option_id = params.option_id.as_deref().map(str::trim).filter(|s| !s.is_empty());
    let explicit_preset = option_id.map(lookup_preset_strict).transpose()?;
    let kind_opt = match (&explicit_preset, params.kind.as_ref()) {
        (Some(preset), Some(kind_val)) => parse_requested_kind_for_preset(kind_val, preset)?,
        (Some(_), None) => None,
        (None, Some(kind_val)) => Some(parse_graph_kind(kind_val)?),
        (None, None) => None,
    };
    if let Some(ref title) = params.title {
        curvebook_doc::validate_title(title)?;
    }

    let was_initialized = require_graph_sheet(ctx.session.document(), &id)?.initialized;
    let (graph_kind, error_bar_metric) = mutate_graph_sheet(&mut ctx.session.doc, &id, true, true, |doc, updated_spec| {
        let source_table_kind = resolve_source_data_sheet(doc, &updated_spec.primary_source_sheet_id).map(curvebook_doc::DataSheet::kind);
        if let Some(preset) = explicit_preset {
            let resolved = preset.resolve_kind(kind_opt, source_table_kind);
            if let Some(req_kind) = kind_opt
                && !preset_accepts_requested_kind(preset, req_kind, resolved)
            {
                return Err(bad_input_ptr(
                    "/kind",
                    format!("graph preset `{}` does not support `kind: {req_kind:?}` (preset resolves to `{resolved:?}`)", preset.id),
                )
                .with_remediation("Choose a compatible `kind` for this `option_id`, or omit `kind` to use the preset default."));
            }
            apply_graph_preset(updated_spec, preset, resolved, &GraphPresetOptions::default(), true);
        } else if let Some(kind) = kind_opt
            && (was_initialized || kind != updated_spec.kind)
        {
            let source = resolve_source_data_sheet(doc, &updated_spec.primary_source_sheet_id);
            let options = GraphPresetOptions::default();
            let preset = default_preset_for_source(kind, source, &options, Some(updated_spec.grouped_arrangement));
            apply_graph_preset(updated_spec, preset, kind, &options, true);
        }
        if let Some(ref title) = params.title {
            updated_spec.title = title.clone();
            updated_spec.custom_title = true;
        }
        Ok((updated_spec.kind, resolved_y_error_bar_metric(updated_spec)))
    })?;
    if let Some(title) = params.title {
        require_graph_sheet_mut(&mut ctx.session.doc, &id)?.title = title;
    }

    Ok(CommandOutcome::mutated(
        "graph.initialize",
        format!("initialized graph `{id}`"),
        json!({ "sheet_id": id.as_str(), "kind": graph_kind, "initialized": true, "error_bar_metric": error_bar_metric }),
    ))
}

pub(crate) fn exec_graph_set_kind(ctx: &mut Ctx<'_>, params: GraphSetKindParams) -> Result<CommandOutcome, EngineError> {
    let id = parse_sheet_id(&params.sheet_id)?;
    let option_id = params.option_id.as_deref().map(str::trim).filter(|s| !s.is_empty());
    let explicit_preset = option_id.map(lookup_preset_strict).transpose()?;
    let requested_kind = match explicit_preset {
        Some(preset) => parse_requested_kind_for_preset(&params.kind, preset)?,
        None => Some(parse_graph_kind(&params.kind).map_err(|e| bad_input_ptr("/kind", e.message()))?),
    };
    let options = parse_preset_options(&params)?;
    let reset_series = params.reset_series_style.unwrap_or(true);

    let (source_table_kind, current_grouped_arrangement) = {
        let doc = ctx.session.document();
        let graph = require_graph_sheet(doc, &id)?;
        (resolve_source_data_sheet(doc, &graph.spec.primary_source_sheet_id).map(curvebook_doc::DataSheet::kind), graph.spec.grouped_arrangement)
    };

    let (preset, kind) = match explicit_preset {
        Some(preset) => {
            let resolved = preset.resolve_kind(requested_kind, source_table_kind);
            if let Some(req_kind) = requested_kind
                && !preset_accepts_requested_kind(preset, req_kind, resolved)
            {
                return Err(bad_input_ptr(
                    "/kind",
                    format!("graph preset `{}` does not support `kind: {req_kind:?}` (preset resolves to `{resolved:?}`)", preset.id),
                )
                .with_remediation("Choose a compatible `kind` for this `option_id`, or omit `option_id`."));
            }
            (preset, resolved)
        }
        None => {
            let resolved = requested_kind.ok_or_else(|| bad_input_ptr("/kind", "invalid graph `kind`"))?;
            let doc = ctx.session.document();
            let source = resolve_source_data_sheet(doc, &require_graph_sheet(doc, &id)?.spec.primary_source_sheet_id);
            (default_preset_for_source(resolved, source, &options, Some(current_grouped_arrangement)), resolved)
        }
    };
    let effective_arrangement_override =
        if explicit_preset.is_none() && options.grouped_arrangement.is_none() { Some(current_grouped_arrangement) } else { None };
    // Keeping both the series and the arrangement changes nothing, so there is nothing to refuse.
    let kept_arrangement = !reset_series && options.grouped_arrangement == Some(current_grouped_arrangement);
    let checked = GraphPresetOptions { grouped_arrangement: options.grouped_arrangement.filter(|_| !kept_arrangement), ..options };
    validate_graph_preset_options_with_current_arrangement(preset, kind, &checked, effective_arrangement_override)?;
    if !reset_series && let Some(ptr) = options.first_series_override_pointer() {
        return Err(bad_input_ptr(ptr, format!("`{}` cannot be combined with `reset_series_style: false`", ptr.trim_prefix('/')))
            .with_remediation("Set `reset_series_style: true` (or omit it) to apply series-level preset overrides, or remove the series override."));
    }

    let error_bar_metric = mutate_graph_sheet(&mut ctx.session.doc, &id, true, true, |_, spec| {
        if explicit_preset.is_some() {
            apply_graph_preset(spec, preset, kind, &options, reset_series);
        } else {
            apply_graph_kind_only(spec, preset, kind, &options, reset_series);
        }
        Ok(resolved_y_error_bar_metric(spec))
    })?;

    let payload = match option_id {
        Some(opt) => json!({ "sheet_id": id.as_str(), "kind": kind, "option_id": opt, "error_bar_metric": error_bar_metric }),
        None => json!({ "sheet_id": id.as_str(), "kind": kind, "error_bar_metric": error_bar_metric }),
    };
    Ok(CommandOutcome::mutated("graph.setKind", format!("set graph `{id}` kind"), payload))
}

fn merge_graph_spec_patch(current_spec: &GraphSpec, patch_clean: &Value) -> Result<Value, EngineError> {
    const FULL_GRAPH_SPEC_KEYS: &[&str] = &[
        "kind",
        "primary_source_sheet_id",
        "palette",
        "canvas_size_pt",
        "title",
        "frame_preset",
        "x_axis",
        "y_axis",
        "series",
        "annotations",
        "comparisons",
        "legend",
    ];
    const FULL_LEGEND_KEYS: &[&str] = &["visible", "position_pt", "bordered", "reverse_order"];
    const FULL_AXIS_KEYS: &[&str] = &[
        "title",
        "segments",
        "gap_width_pt",
        "break_ornament",
        "tick_format",
        "tick_angle_deg",
        "stroke_width_pt",
        "thresholds",
        "additional_ticks",
        "tick_direction",
        "show_tick_labels",
    ];
    const GRAPH_NULL_RESET_KEYS: &[&str] = &["custom_title", "pairwise_display_mode", "hide_excluded_points", "dismissed_advisories", "aspect_mode"];
    const FIGURE_STYLE_SUB_KEYS: &[&str] = &["type_roles", "stroke_roles", "marker_role", "spacing"];

    if json_object_has_all_keys(patch_clean, FULL_GRAPH_SPEC_KEYS) {
        return Ok(patch_clean.clone());
    }
    let mut m = merge_json_struct(current_spec, patch_clean)?;
    if let Some(m_obj) = m.as_object_mut() {
        if let Some(leg_patch) = patch_clean.get("legend") {
            if json_object_has_all_keys(leg_patch, FULL_LEGEND_KEYS) {
                m_obj.insert(String::from("legend"), leg_patch.clone());
            } else if let Some(merged_leg) = m_obj.get_mut("legend") {
                strip_null_default_keys(merged_leg, &["mode"]);
            }
        }
        for axis_key in ["x_axis", "y_axis", "y2_axis"] {
            if let Some(axis_patch) = patch_clean.get(axis_key)
                && json_object_has_all_keys(axis_patch, FULL_AXIS_KEYS)
            {
                m_obj.insert(String::from(axis_key), axis_patch.clone());
            }
        }
        if let Some(fs_patch) = patch_clean.get("figure_style") {
            if fs_patch.is_null() || fs_patch.as_object().is_some_and(serde_json::Map::is_empty) {
                m_obj.remove("figure_style");
            } else if fs_patch.get("profile").is_some() && !json_contains_null(fs_patch) {
                m_obj.insert(String::from("figure_style"), fs_patch.clone());
            } else if let Some(merged_fs) = m_obj.get_mut("figure_style") {
                strip_null_default_keys(merged_fs, FIGURE_STYLE_SUB_KEYS);
            }
        }
    }
    strip_null_default_keys(&mut m, GRAPH_NULL_RESET_KEYS);
    Ok(m)
}

/// An error bar given in a `series` replacement without `small_n` was chosen by the caller, unless it is
/// the stored one sent back.
fn mark_chosen_error_bars(current: &GraphSpec, new: &mut GraphSpec, series_patch: Option<&Value>) {
    let Some(items) = series_patch.and_then(Value::as_array) else {
        return;
    };
    for (series, item) in new.series.iter_mut().zip(items) {
        let stored = current.series.iter().find(|s| s.source_sheet_id == series.source_sheet_id && s.data_set_index == series.data_set_index);
        for (key, eb, old) in [
            ("y_error_bars", &mut series.y_error_bars, stored.and_then(|s| s.y_error_bars)),
            ("x_error_bars", &mut series.x_error_bars, stored.and_then(|s| s.x_error_bars)),
        ] {
            if let Some(eb) = eb
                && item.get(key).is_some_and(|v| v.get("small_n").is_none())
                && old != Some(*eb)
            {
                eb.small_n = curvebook_doc::SmallNErrorBars::Show;
            }
        }
    }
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
    let patch = params.spec.clone().unwrap_or_else(|| strip_keys(&Value::Object(params.patch_fields.clone()), &["sheet_id", "title", "initialized"]));
    let patch_clean = strip_keys(
        &patch,
        &[
            "multivariate",
            "paper_fill",
            "orientation",
            "forest_show_pooled_diamond",
            "forest_significant_only",
            "estimation_paired_lines",
            "estimation",
            "volcano",
            "heatmap_labels",
            "histogram",
        ],
    );

    let orientation: Option<CartesianOrientation> =
        patch.get("orientation").or_else(|| params.patch_fields.get("orientation")).map(|v| parse_serde_enum(v, "`orientation`")).transpose()?;

    let (old_x, old_y) = {
        let g = require_graph_sheet(&ctx.session.doc, &id)?;
        let mut turned = g.spec.clone();
        turned.turn_to_orientation(orientation.unwrap_or(turned.orientation));
        if turned.x_axis != g.spec.x_axis || turned.y_axis != g.spec.y_axis {
            for slot in [AxisSlot::X, AxisSlot::Y] {
                if let Some(group) = ctx.session.doc.axis_link_group_for_graph(&id, slot)
                    && group.members.len() >= 2
                {
                    return Err(bad_input_ptr(
                        &format!("{base_ptr}/orientation"),
                        format!("cannot turn a graph whose {} axis is linked to other graphs (group `{}`)", slot.as_str(), group.id),
                    )
                    .with_remediation("Run `graph.unlinkAxes` first, then change the orientation."));
                }
            }
        }
        (turned.x_axis, turned.y_axis)
    };

    let is_full_spec_roundtrip = params.spec.is_some()
        && json_object_has_all_keys(
            &patch_clean,
            &["kind", "primary_source_sheet_id", "palette", "canvas_size_pt", "title", "frame_preset", "x_axis", "y_axis", "series"],
        );
    validation::validate_cld_disable_patch(&patch_clean, base_ptr)?;

    let (kind, series_count, new_x, new_y) = mutate_graph_sheet(&mut ctx.session.doc, &id, false, true, |doc, current_spec| {
        // Turn first, so that axis fields in the same patch address the axes of the turned graph.
        current_spec.turn_to_orientation(orientation.unwrap_or(current_spec.orientation));
        let mut merged = merge_graph_spec_patch(current_spec, &patch_clean)?;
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
        new_spec.orientation = current_spec.orientation;
        mark_chosen_error_bars(current_spec, &mut new_spec, patch.get("series"));
        if let Some(f_val) = patch.get("forest_show_pooled_diamond").or_else(|| params.patch_fields.get("forest_show_pooled_diamond")) {
            new_spec.forest_show_pooled_diamond = f_val.as_bool().ok_or_else(|| bad_input("`forest_show_pooled_diamond` must be a boolean"))?;
        }
        if let Some(fs_val) = patch.get("forest_significant_only").or_else(|| params.patch_fields.get("forest_significant_only")) {
            new_spec.forest_significant_only = fs_val.as_bool().ok_or_else(|| bad_input("`forest_significant_only` must be a boolean"))?;
        }
        if let Some(est_val) = patch.get("estimation").or_else(|| params.patch_fields.get("estimation")) {
            new_spec.estimation = parse_estimation_plot_spec(est_val, current_spec.estimation)?;
        }
        if let Some(e_val) = patch.get("estimation_paired_lines").or_else(|| params.patch_fields.get("estimation_paired_lines")) {
            let paired = e_val.as_bool().ok_or_else(|| bad_input("`estimation_paired_lines` must be a boolean"))?;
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
        validation::validate_set_spec_kind_applicability(is_full_spec_roundtrip, &patch, &params, current_spec, &new_spec, base_ptr)?;
        if let Some(ref title) = params.title
            && !spec_overrode_title
        {
            new_spec.title = title.clone();
            if patch.get("custom_title").is_none() {
                new_spec.custom_title = true;
            }
        } else if spec_overrode_title && new_spec.title != current_spec.title && patch.get("custom_title").is_none() {
            new_spec.custom_title = true;
        }
        if patch.get("palette").is_some() && patch.get("series").is_none() && new_spec.palette != current_spec.palette {
            new_spec.recolor_palette_bound_series(current_spec.palette);
        }
        let explicit_point_overrides = patch.get("point_overrides").is_some();
        if explicit_point_overrides {
            for ov in &new_spec.point_overrides {
                validate_point_override_in_bounds(doc, &new_spec, ov.series_index, ov.point_index, ov.subcol)?;
            }
        } else if new_spec.series != current_spec.series {
            reconcile_point_overrides_on_series_change(doc, &current_spec.series, &mut new_spec);
        }
        for (slot, old_axis, new_axis) in [(AxisSlot::X, &old_x, &new_spec.x_axis), (AxisSlot::Y, &old_y, &new_spec.y_axis)] {
            if let Some(group) = doc.axis_link_group_for_graph(&id, slot)
                && group.members.len() >= 2
                && !old_axis.has_compatible_link_structure(new_axis)
            {
                return Err(EngineError::with_code(
                    ErrorCode::BadInput,
                    format!(
                        "cannot change scale transform or axis breaks on linked {} axis (group `{}`) via `graph.setSpec`; use `graph.setAxes` with `propagate_to_link_group: true` or unlink first",
                        slot.as_str(),
                        group.id
                    ),
                )
                .with_remediation(
                    "Use `graph.setAxes` with `propagate_to_link_group: true` to update all linked graphs together, or run `graph.unlinkAxes` first.",
                ));
            }
        }
        *current_spec = new_spec;
        Ok((current_spec.kind, current_spec.series.len(), current_spec.x_axis.clone(), current_spec.y_axis.clone()))
    })?;

    sync_linked_axis_after_edit(&mut ctx.session.doc, &id, AxisSlot::X, &old_x, &new_x, false);
    sync_linked_axis_after_edit(&mut ctx.session.doc, &id, AxisSlot::Y, &old_y, &new_y, false);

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
        validation::validate_set_axes_applicability(doc, &id, spec, &params)?;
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

pub(crate) fn exec_graph_set_series(ctx: &mut Ctx<'_>, params: GraphSetSeriesParams) -> Result<CommandOutcome, EngineError> {
    let id = parse_sheet_id(&params.sheet_id)?;
    let replace_mode = parse_series_update_mode(params.mode.as_deref())?;
    let all_series = params.all_series.unwrap_or(false);

    if params.mode.is_some() && params.series.is_none() {
        return Err(bad_input_ptr("/mode", "`mode` applies only when a `series` array parameter is provided"));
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
            let palette = spec.palette;
            // A summary belongs to bars and dot plots only; set it on those and leave the others alone.
            let has_summary =
                |s: &SeriesSpec| matches!(s.gdo, GraphicalDataObject::BarWithReplicates { .. } | GraphicalDataObject::AlignedDotPlot { .. });
            let skip_unsummarized = spec.series.iter().any(has_summary);
            let without_summary = parsed_patch.without_summary();
            for (position, s) in spec.series.iter_mut().enumerate() {
                let patch = if skip_unsummarized && !has_summary(s) { &without_summary } else { &parsed_patch };
                apply_parsed_series_patch(s, position, palette, patch, true)?;
            }
        } else {
            let has_patch = !params.patch_fields.is_empty();
            let patch_val = Value::Object(params.patch_fields);
            let parsed_patch = parse_series_patch(&patch_val, false)?;
            if params.series_index.is_some() || params.data_set_index.is_some() || has_patch {
                let target_idx = resolve_series_target_index(spec, params.series_index, params.data_set_index, None)?;
                let palette = spec.palette;
                if let Some(s) = spec.series.get_mut(target_idx) {
                    apply_parsed_series_patch(s, target_idx, palette, &parsed_patch, false)?;
                }
            }
        }

        if let Some(ref mv_val) = params.multivariate {
            if !mv_val.is_null() && !matches!(spec.kind, GraphKind::MultipleVariables | GraphKind::Diagnostic(_)) {
                return Err(bad_input_ptr(
                    "/multivariate",
                    format!("`multivariate` applies only to MultipleVariables and Diagnostic graphs, not {:?}", spec.kind),
                ));
            }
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
            apply_single_series_patch(&mut base, pos, spec.palette, item, true)?;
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

    let palette = spec.palette;
    for (target_idx, item) in targets {
        if let Some(slot) = spec.series.get_mut(target_idx) {
            apply_single_series_patch(slot, target_idx, palette, item, true)?;
        }
    }
    Ok(())
}
