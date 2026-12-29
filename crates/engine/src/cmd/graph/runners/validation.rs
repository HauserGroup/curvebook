//! Validation helpers for `graph.setSpec` and `graph.setAxes` applicability and strictness.

use curvebook_doc::{
    AxisSlot, DiagnosticPlotKind, EstimationPlotSpec, GraphKind, GraphSpec, GroupedArrangement, HistogramSpec, ProjectDocument, SeriesSpec, SheetId,
    VolcanoSpec,
};
use serde_json::Value;

use super::super::params::{GraphSetAxesParams, GraphSetSpecParams};
use crate::EngineError;
use crate::cmd::helpers::{bad_input_ptr, validate_point_override_in_bounds};

fn bindings_match(a: &SeriesSpec, b: &SeriesSpec) -> bool {
    a.source_sheet_id == b.source_sheet_id && a.data_set_index == b.data_set_index
}

pub(super) fn reconcile_point_overrides_on_series_change(doc: &ProjectDocument, old_series: &[SeriesSpec], spec: &mut GraphSpec) {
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

/// Reject extra keys inside `compact_letter_display` when `enabled: false` is specified.
pub(super) fn validate_cld_disable_patch(patch_clean: &Value, base_ptr: &str) -> Result<(), EngineError> {
    let Some(cld_obj) = patch_clean.get("compact_letter_display").and_then(Value::as_object) else {
        return Ok(());
    };
    let Some(enabled_val) = cld_obj.get("enabled") else {
        return Ok(());
    };
    let enabled = enabled_val
        .as_bool()
        .ok_or_else(|| bad_input_ptr(&format!("{base_ptr}/compact_letter_display/enabled"), "`compact_letter_display.enabled` must be a boolean"))?;
    if !enabled {
        for key in cld_obj.keys() {
            if key != "enabled" {
                return Err(bad_input_ptr(
                    &format!("{base_ptr}/compact_letter_display/{key}"),
                    format!("`compact_letter_display.{key}` cannot be supplied when `compact_letter_display.enabled` is `false`"),
                ));
            }
        }
    }
    Ok(())
}

fn graph_kind_supports_y2(kind: GraphKind) -> bool {
    matches!(kind, GraphKind::Xy | GraphKind::Column | GraphKind::Grouped | GraphKind::Diagnostic(DiagnosticPlotKind::EstimationPlot))
}

/// Reject kind-inapplicable spec options on `graph.setSpec` while preserving full serialized
/// `GraphSpec` roundtrips and pinned test exceptions (`orientation`, `forest_show_pooled_diamond`,
/// `heatmap_labels`).
pub(super) fn validate_set_spec_kind_applicability(
    is_full_spec_roundtrip: bool,
    patch: &Value,
    params: &GraphSetSpecParams,
    current_spec: &GraphSpec,
    new_spec: &GraphSpec,
    base_ptr: &str,
) -> Result<(), EngineError> {
    let kind = new_spec.kind;
    let ptr = |field: &str| format!("{base_ptr}/{field}");

    let has_x_axis = if is_full_spec_roundtrip { new_spec.x_axis != current_spec.x_axis } else { patch.get("x_axis").is_some() };
    if has_x_axis && kind == GraphKind::PartsOfWhole {
        return Err(bad_input_ptr(&ptr("x_axis"), "PartsOfWhole graphs do not have Cartesian axes"));
    }

    let has_y_axis = if is_full_spec_roundtrip { new_spec.y_axis != current_spec.y_axis } else { patch.get("y_axis").is_some() };
    if has_y_axis && kind == GraphKind::PartsOfWhole {
        return Err(bad_input_ptr(&ptr("y_axis"), "PartsOfWhole graphs do not have Cartesian axes"));
    }

    let has_y2_axis = if is_full_spec_roundtrip { new_spec.y2_axis.is_some() } else { patch.get("y2_axis").is_some_and(|v| !v.is_null()) };
    if has_y2_axis && !graph_kind_supports_y2(kind) {
        return Err(bad_input_ptr(&ptr("y2_axis"), format!("secondary `y2_axis` is not supported on {kind:?} graphs")));
    }

    let has_survival = if is_full_spec_roundtrip {
        new_spec.survival_number_at_risk != current_spec.survival_number_at_risk && new_spec.survival_number_at_risk
    } else {
        params.survival_number_at_risk.is_some() || patch.get("survival_number_at_risk").is_some()
    };
    if has_survival && kind != GraphKind::Survival {
        return Err(bad_input_ptr(
            &ptr("survival_number_at_risk"),
            format!("`survival_number_at_risk` applies only to Survival graphs, not {kind:?}"),
        ));
    }

    let has_estimation = if is_full_spec_roundtrip {
        new_spec.estimation != current_spec.estimation && new_spec.estimation != EstimationPlotSpec::default()
    } else {
        patch.get("estimation").is_some() || params.patch_fields.contains_key("estimation")
    };
    if has_estimation && kind != GraphKind::Diagnostic(DiagnosticPlotKind::EstimationPlot) {
        return Err(bad_input_ptr(&ptr("estimation"), format!("`estimation` applies only to EstimationPlot graphs, not {kind:?}")));
    }
    let has_est_paired =
        !is_full_spec_roundtrip && (patch.get("estimation_paired_lines").is_some() || params.patch_fields.contains_key("estimation_paired_lines"));
    if has_est_paired && kind != GraphKind::Diagnostic(DiagnosticPlotKind::EstimationPlot) {
        return Err(bad_input_ptr(
            &ptr("estimation_paired_lines"),
            format!("`estimation_paired_lines` applies only to EstimationPlot graphs, not {kind:?}"),
        ));
    }

    let has_volcano = if is_full_spec_roundtrip {
        new_spec.volcano != current_spec.volcano && new_spec.volcano != VolcanoSpec::default()
    } else {
        patch.get("volcano").is_some() || params.patch_fields.contains_key("volcano")
    };
    if has_volcano && kind != GraphKind::Diagnostic(DiagnosticPlotKind::Volcano) {
        return Err(bad_input_ptr(&ptr("volcano"), format!("`volcano` applies only to Volcano graphs, not {kind:?}")));
    }

    let has_histogram = if is_full_spec_roundtrip {
        new_spec.histogram != current_spec.histogram && new_spec.histogram != HistogramSpec::default()
    } else {
        patch.get("histogram").is_some() || params.patch_fields.contains_key("histogram")
    };
    if has_histogram && kind != GraphKind::Histogram {
        return Err(bad_input_ptr(&ptr("histogram"), format!("`histogram` applies only to Histogram graphs, not {kind:?}")));
    }

    let has_grouped_arr = if is_full_spec_roundtrip {
        new_spec.grouped_arrangement != current_spec.grouped_arrangement && new_spec.grouped_arrangement != GroupedArrangement::default()
    } else {
        patch.get("grouped_arrangement").is_some()
    };
    if has_grouped_arr && !matches!(kind, GraphKind::Grouped | GraphKind::Contingency | GraphKind::Xy) {
        return Err(bad_input_ptr(
            &ptr("grouped_arrangement"),
            format!("`grouped_arrangement` applies only to Grouped, Contingency, and XY graphs, not {kind:?}"),
        ));
    }

    let has_multivariate = if is_full_spec_roundtrip {
        new_spec.multivariate.is_some()
    } else {
        patch.get("multivariate").is_some_and(|v| !v.is_null()) || params.multivariate.as_ref().is_some_and(|v| !v.is_null())
    };
    if has_multivariate && !matches!(kind, GraphKind::MultipleVariables | GraphKind::Diagnostic(_)) {
        return Err(bad_input_ptr(
            &ptr("multivariate"),
            format!("`multivariate` applies only to MultipleVariables and Diagnostic graphs, not {kind:?}"),
        ));
    }
    Ok(())
}

/// Reject inapplicable axis edits on `graph.setAxes` (`PartsOfWhole`, non-dual-Y `y2_axis`,
/// and `propagate_to_link_group: true` on unlinked axes).
pub(super) fn validate_set_axes_applicability(
    doc: &ProjectDocument,
    id: &SheetId,
    spec: &GraphSpec,
    params: &GraphSetAxesParams,
) -> Result<(), EngineError> {
    if spec.kind == GraphKind::PartsOfWhole {
        return Err(bad_input_ptr("/sheet_id", "PartsOfWhole graphs do not have Cartesian axes"));
    }
    let supports_y2 = graph_kind_supports_y2(spec.kind);
    if !supports_y2 {
        if matches!(params.y2_axis.as_ref(), Some(Some(_))) {
            return Err(bad_input_ptr("/y2_axis", format!("secondary `y2_axis` is not supported on {:?} graphs", spec.kind)));
        }
        if params.axis.as_deref().is_some_and(|a| matches!(a.trim().to_ascii_lowercase().as_str(), "y2" | "y2_axis" | "right_y")) {
            return Err(bad_input_ptr("/axis", format!("secondary `y2` axis is not supported on {:?} graphs", spec.kind)));
        }
    }
    if params.propagate_to_link_group == Some(true) {
        let axis_norm = params.axis.as_deref().map(|a| a.trim().to_ascii_lowercase());
        let edits_x = params.x_axis.is_some() || matches!(axis_norm.as_deref(), Some("x" | "x_axis"));
        let edits_y = params.y_axis.is_some() || matches!(axis_norm.as_deref(), Some("y" | "y_axis"));
        let edits_y2 = params.y2_axis.is_some() || matches!(axis_norm.as_deref(), Some("y2" | "y2_axis" | "right_y"));
        if edits_y2 && !edits_x && !edits_y {
            return Err(bad_input_ptr("/propagate_to_link_group", "secondary `y2` axis cannot be propagated to an axis link group"));
        }
        let x_linked = doc.axis_link_group_for_graph(id, AxisSlot::X).is_some_and(|g| g.members.len() >= 2);
        let y_linked = doc.axis_link_group_for_graph(id, AxisSlot::Y).is_some_and(|g| g.members.len() >= 2);
        let has_matching_link = if edits_x && edits_y {
            x_linked || y_linked
        } else if edits_x {
            x_linked
        } else if edits_y {
            y_linked
        } else {
            x_linked || y_linked
        };
        if !has_matching_link {
            return Err(bad_input_ptr("/propagate_to_link_group", format!("graph `{id}` is not linked to another graph on the edited axis")));
        }
    }
    Ok(())
}
