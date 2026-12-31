//! Graph overlay, comparison bracket, compact letter display, and annotation command handlers.

use curvebook_doc::{
    AnalysisKind, BracketLabelMode, BracketStyle, CldOrdering, CompactLetterDisplaySpec, ErrorCode, GraphAnnotation, PairwiseBracketSpec,
    PairwiseDisplayMode, RegressionOverlaySpec, ResultSheet, ResultStatus, SeriesSpec, SheetId,
};
use curvebook_math::SafeClamp;
use serde_json::{Value, json};

use super::annotation_patch::{parse_annotation_shorthand, resolve_group_index};
use super::axis_series_patch::resolve_series_target_index;
use super::helpers::{mutate_graph_sheet, parse_rgba8};
use super::params::{
    GraphAddAnnotationParams, GraphAddComparisonBracketsParams, GraphSetCompactLetterDisplayParams, GraphSetRegressionOverlayParams,
};
use crate::cmd::Ctx;
use crate::cmd::helpers::{bad_input, bad_input_ptr, parse_serde_enum, parse_serde_enum_str, parse_sheet_id, require_result_sheet};
use crate::cmd::params::deserialize_strict;
use crate::{CommandOutcome, EngineError};

pub(super) const fn is_xy_overlay_compatible_kind(kind: &AnalysisKind) -> bool {
    matches!(
        kind,
        AnalysisKind::LinearRegression(_)
            | AnalysisKind::NonlinearRegression(_)
            | AnalysisKind::FitSplineLowess(_)
            | AnalysisKind::SimpleLogisticRegression(_)
            | AnalysisKind::PassingBablok(_)
    )
}

struct OverlayEligibility {
    result_sheet_id: SheetId,
    source_sheet_id: Option<SheetId>,
    eligible_data_sets: Option<Vec<usize>>,
}

impl OverlayEligibility {
    fn from_result_sheet(res: &ResultSheet) -> Result<Self, EngineError> {
        if matches!(res.status, ResultStatus::Failed { .. }) {
            return Err(EngineError::with_code(
                ErrorCode::Conflict,
                format!("regression result sheet `{}` is in a failed state and cannot be attached as an overlay", res.id),
            ));
        }
        let fitted_ds: Vec<usize> =
            res.fitted_curves.iter().filter(|fc| !fc.equation_id.eq_ignore_ascii_case("ROC")).map(|fc| fc.data_set_index).collect();
        let is_compat_kind = is_xy_overlay_compatible_kind(&res.analysis.kind);
        let is_imported_with_curves = matches!(res.analysis.kind, AnalysisKind::ImportedSnapshot(_)) && !fitted_ds.is_empty();
        if !is_compat_kind && !is_imported_with_curves {
            return Err(EngineError::with_code(ErrorCode::Conflict, format!("result sheet `{}` does not produce an XY regression overlay", res.id)));
        }
        let eligible_data_sets = if !fitted_ds.is_empty() {
            Some(fitted_ds)
        } else if res.status == ResultStatus::Dirty {
            if res.analysis.selected_data_sets.is_empty() { None } else { Some(res.analysis.selected_data_sets.clone()) }
        } else {
            Some(Vec::new())
        };
        Ok(Self { result_sheet_id: res.id.clone(), source_sheet_id: res.analysis.source_sheet_id.clone(), eligible_data_sets })
    }

    fn matches_series(&self, series: &SeriesSpec) -> bool {
        self.source_sheet_id.as_ref().is_none_or(|src| series.source_sheet_id == *src)
            && self.eligible_data_sets.as_ref().is_none_or(|ds_list| ds_list.contains(&series.data_set_index))
    }

    fn validate_series(&self, idx: usize, series: &SeriesSpec) -> Result<(), EngineError> {
        if let Some(ref fit_src) = self.source_sheet_id
            && series.source_sheet_id != *fit_src
        {
            return Err(EngineError::with_code(
                ErrorCode::Conflict,
                format!(
                    "series {idx} targets source `{}`, but regression result `{}` targets source `{fit_src}`",
                    series.source_sheet_id, self.result_sheet_id
                ),
            ));
        }
        if let Some(ref ds_list) = self.eligible_data_sets
            && !ds_list.contains(&series.data_set_index)
        {
            return Err(EngineError::with_code(
                ErrorCode::Conflict,
                format!(
                    "series {idx} binds data_set_index {}, which has no fitted curve in regression result `{}`",
                    series.data_set_index, self.result_sheet_id
                ),
            ));
        }
        Ok(())
    }
}

pub(crate) fn exec_graph_set_regression_overlay(ctx: &mut Ctx<'_>, params: GraphSetRegressionOverlayParams) -> Result<CommandOutcome, EngineError> {
    let id = parse_sheet_id(&params.sheet_id)?;
    let clear = params.clear.unwrap_or(false);
    let all_series = params.all_series.unwrap_or(false);

    if all_series && (params.series_index.is_some() || params.data_set_index.is_some()) {
        return Err(bad_input_ptr("/all_series", "`all_series: true` cannot be combined with `series_index` or `data_set_index`"));
    }
    if clear {
        for (present, ptr, name) in [
            (params.sample_segments.is_some(), "/sample_segments", "sample_segments"),
            (params.show_confidence_band.is_some(), "/show_confidence_band", "show_confidence_band"),
            (params.show_prediction_band.is_some(), "/show_prediction_band", "show_prediction_band"),
            (params.shaded_ribbon.is_some(), "/shaded_ribbon", "shaded_ribbon"),
        ] {
            if present {
                return Err(bad_input_ptr(ptr, format!("`{name}` cannot be combined with `clear: true`")));
            }
        }
    }

    let clear_filter_res_id = if clear { params.result_sheet_id.as_deref().map(parse_sheet_id).transpose()? } else { None };

    let (overlay, eligibility) = if clear {
        (None, None)
    } else {
        let res_raw = params.result_sheet_id.as_deref().ok_or_else(|| {
            EngineError::with_code(ErrorCode::BadInput, "missing required parameter `result_sheet_id`")
                .with_remediation("Supply `result_sheet_id` of the curve fit result sheet or pass `clear: true`.")
                .with_details(json!({ "pointer": "/result_sheet_id" }))
        })?;
        let res_id = parse_sheet_id(res_raw)?;
        let res_sheet = require_result_sheet(ctx.session.document(), &res_id)?;
        let elig = OverlayEligibility::from_result_sheet(res_sheet)?;
        let sample_segments = params.sample_segments.unwrap_or(256).clamp_or_lo(256, 1024);
        (
            Some(RegressionOverlaySpec {
                result_sheet_id: res_id,
                sample_segments,
                show_confidence_band: params.show_confidence_band.unwrap_or(false),
                show_prediction_band: params.show_prediction_band.unwrap_or(false),
                shaded_ribbon: params.shaded_ribbon.unwrap_or(false),
            }),
            Some(elig),
        )
    };

    let (updated_indices, preserved_indices) = mutate_graph_sheet(&mut ctx.session.doc, &id, true, true, |_, spec| {
        if spec.kind != curvebook_doc::GraphKind::Xy {
            return Err(bad_input_ptr("/sheet_id", format!("regression overlays are supported only on XY graphs, not {:?}", spec.kind)));
        }
        if spec.series.is_empty() {
            return Err(EngineError::with_code(ErrorCode::Conflict, format!("graph `{id}` has no series to bind a regression overlay")));
        }

        if all_series {
            let mut updated = Vec::new();
            let mut preserved = Vec::new();
            for (idx, s) in spec.series.iter_mut().enumerate() {
                if clear {
                    let matches_clear_filter =
                        clear_filter_res_id.as_ref().is_none_or(|fid| s.regression_overlay.as_ref().is_some_and(|ov| ov.result_sheet_id == *fid));
                    if matches_clear_filter {
                        s.regression_overlay = None;
                        updated.push(idx);
                    } else {
                        preserved.push(idx);
                    }
                    continue;
                }
                let eligible = eligibility.as_ref().is_none_or(|e| e.matches_series(s));
                if eligible {
                    let mut next = overlay.clone();
                    if params.shaded_ribbon.is_none()
                        && let Some(ref mut ov) = next
                        && let Some(ref prev) = s.regression_overlay
                    {
                        ov.shaded_ribbon = prev.shaded_ribbon;
                    }
                    s.regression_overlay = next;
                    updated.push(idx);
                } else {
                    preserved.push(idx);
                }
            }
            if updated.is_empty()
                && let Some(ref elig) = eligibility
            {
                return Err(EngineError::with_code(
                    ErrorCode::Conflict,
                    format!("no series on graph `{id}` match regression result `{}`", elig.result_sheet_id),
                ));
            }
            return Ok((updated, preserved));
        }

        let idx = if let Some(ref elig) = eligibility {
            if let Some(explicit_idx) = params.series_index {
                if explicit_idx >= spec.series.len() {
                    return Err(EngineError::with_code(
                        ErrorCode::BadInput,
                        format!("`series_index` {explicit_idx} out of bounds ({} series)", spec.series.len()),
                    )
                    .with_details(json!({ "pointer": "/series_index" })));
                }
                if let Some(ds_idx) = params.data_set_index
                    && spec.series.get(explicit_idx).is_some_and(|s| s.data_set_index != ds_idx)
                {
                    return Err(EngineError::with_code(
                        ErrorCode::BadInput,
                        format!("series {explicit_idx} does not bind `data_set_index` {ds_idx}"),
                    )
                    .with_details(json!({ "pointer": "/data_set_index" })));
                }
                if let Some(s) = spec.series.get(explicit_idx) {
                    elig.validate_series(explicit_idx, s)?;
                }
                explicit_idx
            } else if let Some(ds_idx) = params.data_set_index {
                if let Some(found) = spec.series.iter().position(|s| s.data_set_index == ds_idx && elig.matches_series(s)) {
                    found
                } else if let Some(conflict_idx) = spec.series.iter().position(|s| s.data_set_index == ds_idx) {
                    if let Some(s) = spec.series.get(conflict_idx) {
                        elig.validate_series(conflict_idx, s)?;
                    }
                    return Err(EngineError::with_code(
                        ErrorCode::Conflict,
                        format!("no series on graph `{id}` with `data_set_index` {ds_idx} matches regression result `{}`", elig.result_sheet_id),
                    ));
                } else {
                    return Err(EngineError::with_code(ErrorCode::NotFound, format!("no series bound to `data_set_index` {ds_idx}")));
                }
            } else {
                spec.series.iter().position(|s| elig.matches_series(s)).ok_or_else(|| {
                    EngineError::with_code(
                        ErrorCode::Conflict,
                        format!("no series on graph `{id}` match regression result `{}`", elig.result_sheet_id),
                    )
                })?
            }
        } else {
            resolve_series_target_index(spec, params.series_index, params.data_set_index, None)?
        };

        let mut updated = Vec::new();
        let mut preserved: Vec<usize> = (0..spec.series.len()).filter(|&i| i != idx).collect();
        if let Some(s) = spec.series.get_mut(idx) {
            if clear {
                let matches_clear_filter =
                    clear_filter_res_id.as_ref().is_none_or(|fid| s.regression_overlay.as_ref().is_some_and(|ov| ov.result_sheet_id == *fid));
                if matches_clear_filter {
                    s.regression_overlay = None;
                    updated.push(idx);
                } else {
                    preserved = (0..spec.series.len()).collect();
                }
            } else {
                let mut next = overlay;
                if params.shaded_ribbon.is_none()
                    && let Some(ref mut ov) = next
                    && let Some(ref prev) = s.regression_overlay
                {
                    ov.shaded_ribbon = prev.shaded_ribbon;
                }
                s.regression_overlay = next;
                updated.push(idx);
            }
        }
        Ok((updated, preserved))
    })?;

    Ok(CommandOutcome::mutated(
        "graph.setRegressionOverlay",
        format!("updated regression overlay on `{id}`"),
        json!({
            "sheet_id": id.as_str(),
            "cleared": clear,
            "updated_series_indices": updated_indices,
            "updated_count": updated_indices.len(),
            "preserved_series_indices": preserved_indices,
        }),
    ))
}

fn upsert_comparison_bracket(comparisons: &mut Vec<PairwiseBracketSpec>, candidate: PairwiseBracketSpec) -> (usize, usize) {
    let key = (candidate.group_a.min(candidate.group_b), candidate.group_a.max(candidate.group_b));
    if let Some(existing) =
        comparisons.iter_mut().find(|b| b.result_sheet_id == candidate.result_sheet_id && (b.group_a.min(b.group_b), b.group_a.max(b.group_b)) == key)
    {
        *existing = candidate;
        (0, 1)
    } else {
        comparisons.push(candidate);
        (1, 0)
    }
}

pub(crate) fn exec_graph_add_comparison_brackets(ctx: &mut Ctx<'_>, params: GraphAddComparisonBracketsParams) -> Result<CommandOutcome, EngineError> {
    let id = parse_sheet_id(&params.sheet_id)?;
    if params.group_a.is_some() && params.group_b.is_some() && params.significant_only.is_some() {
        return Err(bad_input_ptr("/significant_only", "`significant_only` applies only when adding all comparisons (omit `group_a` and `group_b`)"));
    }
    let res_id = parse_sheet_id(&params.result_sheet_id)?;
    let res = require_result_sheet(ctx.session.document(), &res_id)?.clone();
    let comparisons = res.pairwise_comparisons.clone();
    let is_factorial = matches!(res.analysis.kind, AnalysisKind::FactorialAnova(_));

    let style = parse_bracket_style(params.style.as_deref())?;
    let label_mode = parse_bracket_label_mode(params.label_mode.as_ref())?;
    let hide_if_non_significant = params.hide_if_non_significant.unwrap_or(false);
    let stroke_width_pt = params.stroke_width_pt.unwrap_or(0.9);
    let font_size_pt = params.font_size_pt.unwrap_or(8.5);
    let bracket_step_pt = params.bracket_step_pt;

    let (added, updated, total, skipped_marginal) = mutate_graph_sheet(&mut ctx.session.doc, &id, true, true, |doc, spec| {
        if !matches!(spec.kind, curvebook_doc::GraphKind::Column | curvebook_doc::GraphKind::Grouped) {
            return Err(bad_input_ptr(
                "/sheet_id",
                format!("comparison brackets are supported only on Column and Grouped graphs, not {:?}", spec.kind),
            ));
        }
        if params.clear_existing.unwrap_or(false) {
            spec.comparisons.retain(|b| b.result_sheet_id != res_id);
        }
        let grouped_table_opt = doc.data_sheet(&spec.primary_source_sheet_id).and_then(|ds| match &ds.archetype {
            curvebook_doc::TableArchetype::Grouped(g) => Some(g),
            _ => None,
        });
        let mut skipped_marginal = 0_usize;
        let (added, updated) = match (params.group_a.as_ref(), params.group_b.as_ref()) {
            (Some(ga_val), Some(gb_val)) => {
                let ga = resolve_group_index(ga_val, &comparisons)?;
                let gb = resolve_group_index(gb_val, &comparisons)?;
                if ga == gb {
                    return Err(bad_input(format!("comparison bracket requires two distinct groups, got index {ga} for both")));
                }
                let matched_cmp = comparisons.iter().find(|c| (c.group_a == ga && c.group_b == gb) || (c.group_a == gb && c.group_b == ga));
                if matched_cmp.is_none() {
                    return Err(bad_input(format!("comparison pair ({ga}, {gb}) does not exist in result sheet `{res_id}`"))
                        .with_remediation("Supply a `(group_a, group_b)` pair present in the result sheet's pairwise comparisons."));
                }
                if let Some(grouped) = grouped_table_opt
                    && let Some(cmp) = matched_cmp
                    && !curvebook_chart::column_grouped::is_grouped_cell_comparison(grouped, &cmp.label_a, &cmp.label_b, is_factorial)
                {
                    return Err(bad_input(format!(
                        "comparison `{} vs {}` is a marginal main-effect contrast and cannot be attached to grouped cell bars",
                        cmp.label_a, cmp.label_b
                    ))
                    .with_remediation("Select a cell-level simple-effect comparison pair (e.g. `Row | ColA` vs `Row | ColB`)."));
                }
                spec.comparison_selection_rule = Some(String::from("author-picked pairs"));
                upsert_comparison_bracket(
                    &mut spec.comparisons,
                    PairwiseBracketSpec {
                        result_sheet_id: res_id.clone(),
                        group_a: ga,
                        group_b: gb,
                        style,
                        label_mode,
                        hide_if_non_significant,
                        stroke_width_pt,
                        font_size_pt,
                        bracket_step_pt,
                        cells: res.bracket_cells(ga, gb),
                    },
                )
            }
            (Some(_), None) | (None, Some(_)) => {
                return Err(bad_input("both `group_a` and `group_b` must be provided together to add a single comparison bracket")
                    .with_remediation("Pass both `group_a` and `group_b` for a single pair, or omit both to add all comparisons."));
            }
            (None, None) => {
                let significant_only = params.significant_only.unwrap_or(false);
                spec.comparison_selection_rule = significant_only.then(|| String::from("significant only"));
                let mut added = 0_usize;
                let mut updated = 0_usize;
                for cmp in comparisons {
                    if let Some(grouped) = grouped_table_opt
                        && !curvebook_chart::column_grouped::is_grouped_cell_comparison(grouped, &cmp.label_a, &cmp.label_b, is_factorial)
                    {
                        skipped_marginal += 1;
                        continue;
                    }
                    if significant_only && !cmp.significant {
                        continue;
                    }
                    let (da, du) = upsert_comparison_bracket(
                        &mut spec.comparisons,
                        PairwiseBracketSpec {
                            result_sheet_id: res_id.clone(),
                            group_a: cmp.group_a,
                            group_b: cmp.group_b,
                            style,
                            label_mode: label_mode.clone(),
                            hide_if_non_significant,
                            stroke_width_pt,
                            font_size_pt,
                            bracket_step_pt,
                            cells: res.bracket_cells(cmp.group_a, cmp.group_b),
                        },
                    );
                    added += da;
                    updated += du;
                }
                (added, updated)
            }
        };
        Ok((added, updated, spec.comparisons.len(), skipped_marginal))
    })?;

    let mut outcome = CommandOutcome::mutated(
        "graph.addComparisonBrackets",
        format!("added {added} and updated {updated} comparison bracket(s) on `{id}`"),
        json!({
            "sheet_id": id.as_str(),
            "added": added,
            "updated": updated,
            "total_brackets": total,
            "skipped_marginal": skipped_marginal,
        }),
    );
    if skipped_marginal > 0 {
        outcome.warnings.push(format!(
            "skipped {skipped_marginal} marginal main-effect comparison(s) from `{res_id}` that do not map to individual grouped cells on `{id}`"
        ));
    }
    Ok(outcome)
}

pub(crate) fn exec_graph_add_annotation(ctx: &mut Ctx<'_>, params: GraphAddAnnotationParams) -> Result<CommandOutcome, EngineError> {
    let id = parse_sheet_id(&params.sheet_id)?;
    if params.annotation.is_some() && !params.fields.is_empty() {
        return Err(bad_input_ptr("/annotation", "cannot combine `annotation` with shorthand annotation fields in `graph.addAnnotation`")
            .with_remediation("Pass either the full `annotation` object OR top-level shorthand fields, not both."));
    }

    let total = mutate_graph_sheet(&mut ctx.session.doc, &id, true, true, |doc, spec| {
        let annotation = if let Some(ref ann_val) = params.annotation {
            let ann: GraphAnnotation = deserialize_strict(ann_val, "/annotation").map_err(|err| bad_input(format!("invalid `annotation`: {err}")))?;
            match &ann {
                GraphAnnotation::EmbeddedResultTable { result_sheet_id, .. } | GraphAnnotation::ModelEquation { result_sheet_id, .. } => {
                    let _ = require_result_sheet(doc, result_sheet_id)?;
                }
                _ => {}
            }
            ann
        } else {
            parse_annotation_shorthand(doc, &Value::Object(params.fields))?
        };
        spec.annotations.push(annotation);
        Ok(spec.annotations.len())
    })?;

    Ok(CommandOutcome::mutated(
        "graph.addAnnotation",
        format!("added annotation to `{id}`"),
        json!({ "sheet_id": id.as_str(), "total_annotations": total }),
    ))
}

fn parse_pairwise_display_mode(raw: &str) -> Result<PairwiseDisplayMode, EngineError> {
    parse_serde_enum_str(raw, "`pairwise_display_mode`").map_err(|err| err.with_details(json!({ "pointer": "/pairwise_display_mode" })))
}

fn parse_cld_ordering(raw: &str) -> Result<CldOrdering, EngineError> {
    parse_serde_enum_str(raw, "CLD `ordering`").map_err(|err| err.with_details(json!({ "pointer": "/ordering" })))
}

fn apply_cld_field_updates(cld: &mut CompactLetterDisplaySpec, params: &GraphSetCompactLetterDisplayParams) -> Result<(), EngineError> {
    if let Some(ref raw_ord) = params.ordering {
        cld.ordering = parse_cld_ordering(raw_ord)?;
    }
    if let Some(upper) = params.uppercase {
        cld.uppercase = upper;
    }
    if let Some(alpha_opt) = params.alpha_override {
        if let Some(a) = alpha_opt
            && (!a.is_finite() || a <= 0.0 || a >= 1.0)
        {
            return Err(EngineError::with_code(ErrorCode::BadInput, format!("CLD `alpha_override` must be finite in (0, 1), got {a}"))
                .with_details(json!({ "pointer": "/alpha_override" })));
        }
        cld.alpha_override = alpha_opt;
    }
    if let Some(fs) = params.font_size_pt {
        if !fs.is_finite() || fs <= 0.0 || fs > 144.0 {
            return Err(EngineError::with_code(ErrorCode::BadInput, format!("CLD `font_size_pt` must be in (0, 144], got {fs}"))
                .with_details(json!({ "pointer": "/font_size_pt" })));
        }
        cld.font_size_pt = fs;
    }
    if let Some(off) = params.offset_pt {
        if !off.is_finite() || !(0.0..=200.0).contains(&off) {
            return Err(EngineError::with_code(ErrorCode::BadInput, format!("CLD `offset_pt` must be in [0, 200], got {off}"))
                .with_details(json!({ "pointer": "/offset_pt" })));
        }
        cld.offset_pt = Some(off);
    }
    if let Some(ref color_val) = params.color
        && !color_val.is_null()
    {
        cld.color = parse_rgba8(color_val)?;
    }
    Ok(())
}

pub(crate) fn exec_graph_set_compact_letter_display(
    ctx: &mut Ctx<'_>,
    params: GraphSetCompactLetterDisplayParams,
) -> Result<CommandOutcome, EngineError> {
    let id = parse_sheet_id(&params.sheet_id)?;

    let updated = mutate_graph_sheet(&mut ctx.session.doc, &id, true, true, |doc, spec| {
        if params.enabled == Some(false) {
            for (present, ptr, name) in [
                (params.result_sheet_id.is_some(), "/result_sheet_id", "result_sheet_id"),
                (params.ordering.is_some(), "/ordering", "ordering"),
                (params.uppercase.is_some(), "/uppercase", "uppercase"),
                (params.alpha_override.is_some(), "/alpha_override", "alpha_override"),
                (params.font_size_pt.is_some(), "/font_size_pt", "font_size_pt"),
                (params.offset_pt.is_some(), "/offset_pt", "offset_pt"),
                (params.color.as_ref().is_some_and(|v| !v.is_null()), "/color", "color"),
            ] {
                if present {
                    return Err(bad_input_ptr(ptr, format!("`{name}` cannot be set when `enabled` is `false`")));
                }
            }
            let mode = match params.pairwise_display_mode.as_deref() {
                Some(m) => {
                    let parsed_mode = parse_pairwise_display_mode(m)?;
                    if parsed_mode != PairwiseDisplayMode::BracketsOnly {
                        return Err(bad_input_ptr(
                            "/pairwise_display_mode",
                            "`pairwise_display_mode` cannot enable compact letter display when `enabled` is `false`",
                        ));
                    }
                    parsed_mode
                }
                None => PairwiseDisplayMode::BracketsOnly,
            };
            spec.compact_letter_display = None;
            spec.pairwise_display_mode = mode;
        } else {
            let wants_cld = params.enabled == Some(true)
                || params.result_sheet_id.is_some()
                || params.ordering.is_some()
                || params.uppercase.is_some()
                || params.alpha_override.is_some()
                || params.font_size_pt.is_some()
                || params.offset_pt.is_some()
                || params.color.as_ref().is_some_and(|v| !v.is_null());

            let parsed_mode = params.pairwise_display_mode.as_deref().map(parse_pairwise_display_mode).transpose()?;
            let supports_cld = matches!(spec.kind, curvebook_doc::GraphKind::Column | curvebook_doc::GraphKind::Grouped)
                || (spec.kind == curvebook_doc::GraphKind::MultipleVariables
                    && matches!(
                        spec.multivariate.as_ref().map(|m| &m.plot_mode),
                        Some(curvebook_doc::MultivariatePlotMode::CategoricalSummary { .. })
                    ));
            if (wants_cld || parsed_mode.is_some_and(|m| m != PairwiseDisplayMode::BracketsOnly)) && !supports_cld {
                return Err(bad_input_ptr("/sheet_id", format!("compact letter display is not supported on {:?} graphs", spec.kind)));
            }

            if wants_cld {
                let mut cld = match params.result_sheet_id.as_deref() {
                    Some(raw_res) => {
                        let res_id = parse_sheet_id(raw_res)?;
                        let _ = require_result_sheet(doc, &res_id)?;
                        match spec.compact_letter_display.take() {
                            Some(mut existing) => {
                                existing.result_sheet_id = res_id;
                                existing
                            }
                            None => CompactLetterDisplaySpec::new(res_id),
                        }
                    }
                    None => spec
                        .compact_letter_display
                        .take()
                        .ok_or_else(|| bad_input_ptr("/result_sheet_id", "enabling Compact Letter Display requires `result_sheet_id`"))?,
                };
                apply_cld_field_updates(&mut cld, &params)?;
                spec.compact_letter_display = Some(cld);
            }

            if let Some(mode) = parsed_mode {
                spec.pairwise_display_mode = mode;
            } else if spec.compact_letter_display.is_some() && spec.pairwise_display_mode == PairwiseDisplayMode::BracketsOnly {
                spec.pairwise_display_mode = if spec.comparisons.is_empty() {
                    PairwiseDisplayMode::CompactLetterDisplayOnly
                } else {
                    PairwiseDisplayMode::BracketsAndCompactLetterDisplay
                };
            }
        }
        Ok((spec.compact_letter_display.is_some(), spec.pairwise_display_mode, spec.compact_letter_display.clone()))
    })?;

    let payload = json!({
        "sheet_id": id.as_str(),
        "enabled": updated.0,
        "pairwise_display_mode": updated.1,
        "compact_letter_display": updated.2,
    });
    Ok(CommandOutcome::mutated("graph.setCompactLetterDisplay", format!("updated compact letter display on `{id}`"), payload))
}

fn parse_bracket_style(raw: Option<&str>) -> Result<BracketStyle, EngineError> {
    raw.map_or(Ok(BracketStyle::Square), |s| parse_serde_enum_str(s, "bracket `style`"))
}

fn parse_bracket_label_mode(val: Option<&Value>) -> Result<BracketLabelMode, EngineError> {
    let Some(v) = val else {
        return Ok(BracketLabelMode::NumericPOrQ);
    };
    if let Ok(mode) = parse_serde_enum::<BracketLabelMode>(v, "`label_mode`") {
        return Ok(mode);
    }
    let Some(raw) = v.as_str() else {
        return Err(EngineError::with_code(ErrorCode::BadInput, "invalid `label_mode`"));
    };
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(EngineError::with_code(ErrorCode::BadInput, "`label_mode` custom label must not be empty"));
    }
    Ok(BracketLabelMode::Custom(trimmed.to_owned()))
}
