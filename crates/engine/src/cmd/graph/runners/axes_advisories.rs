//! Linked-axis synchronization, advisory dismissal/restoration, and direct-label offset handlers.

use curvebook_doc::{AxisLinkGroup, AxisSlot, AxisSpec, ErrorCode, MAX_AXIS_LINK_GROUPS, ProjectDocument, SheetId};
use serde_json::json;

use super::super::helpers::mutate_graph_sheet;
use super::super::params::{
    GraphDismissAdvisoryParams, GraphLinkAxesParams, GraphRestoreAdvisoriesParams, GraphSetDirectLabelOffsetParams, GraphUnlinkAxesParams,
};
use crate::cmd::Ctx;
use crate::cmd::helpers::{bad_input, bad_input_ptr, parse_sheet_id, require_graph_sheet};
use crate::{CommandOutcome, EngineError};

pub(super) fn next_unique_axis_link_group_id(doc: &ProjectDocument, slot: AxisSlot) -> String {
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

pub(super) fn sync_linked_axis_after_edit(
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

    if new_axis.segments.len() != 1
        && let Some(group) = doc.axis_link_groups.get_mut(group_idx)
    {
        group.manual_limits = None;
    }

    if limits_changed {
        let (new_min, new_max) = new_limits.unwrap_or((None, None));
        if let Some(group) = doc.axis_link_groups.get_mut(group_idx) {
            group.manual_limits = match (new_min, new_max) {
                (Some(lo), Some(hi)) if lo.is_finite() && hi.is_finite() && lo < hi => Some((lo, hi)),
                _ => None,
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

    let mut effective_manual_limits = effective_manual_limits;
    let mut link_warnings: Vec<String> = Vec::new();
    if effective_manual_limits.is_none() && ref_axis.segments.len() == 1 && final_members.len() >= 2 {
        let member_limits: Vec<(Option<f64>, Option<f64>)> = final_members
            .iter()
            .filter_map(|sid| doc.graph_sheet(sid))
            .map(|g| g.spec.axis_for_slot(slot).segments.first().map_or((None, None), |s| (s.min, s.max)))
            .collect();
        let any_manual = member_limits.iter().any(|(lo, hi)| lo.is_some() || hi.is_some());
        let all_equal = member_limits.first().is_none_or(|first| member_limits.iter().all(|m| m == first));
        if any_manual && !all_equal {
            let all_bounded = member_limits.iter().all(|(lo, hi)| matches!((lo, hi), (Some(a), Some(b)) if a.is_finite() && b.is_finite() && a < b));
            if all_bounded {
                let min_lo = member_limits.iter().filter_map(|(lo, _)| *lo).fold(f64::INFINITY, f64::min);
                let max_hi = member_limits.iter().filter_map(|(_, hi)| *hi).fold(f64::NEG_INFINITY, f64::max);
                if min_lo.is_finite() && max_hi.is_finite() && min_lo < max_hi {
                    effective_manual_limits = Some((min_lo, max_hi));
                    if let Some(group) = doc.axis_link_groups.iter_mut().find(|g| g.id == group_id) {
                        group.manual_limits = Some((min_lo, max_hi));
                    }
                    link_warnings.push(format!(
                        "linked {} axis members had differing manual limits; aligned all members to shared range [{min_lo}, {max_hi}]",
                        slot.as_str()
                    ));
                }
            } else {
                for sid in &final_members {
                    if let Some(g) = doc.graph_sheet_mut(sid)
                        && let Some(seg) = g.spec.axis_for_slot_mut(slot).segments.first_mut()
                    {
                        seg.min = None;
                        seg.max = None;
                    }
                }
                link_warnings.push(format!(
                    "linked {} axis members had differing per-graph manual limits; cleared individual limits so all members share one auto-scaled range",
                    slot.as_str()
                ));
            }
        }
    }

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
    )
    .with_warnings(link_warnings))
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
        if slot_filter.is_some() {
            return Err(bad_input_ptr("/axis", "`axis` filter applies only when unlinking by `sheet_id`, not when dissolving a `group_id` alone"));
        }
        let before = doc.axis_link_groups.len();
        doc.axis_link_groups.retain(|g| g.id != *gid);
        if doc.axis_link_groups.len() == before {
            return Err(EngineError::with_code(ErrorCode::NotFound, format!("axis link group `{gid}` not found")));
        }
        removed_count = 1;
    }

    let msg = format!("unlinked {removed_count} axis link membership(s)");
    let payload = json!({ "unlinked_count": removed_count });
    if removed_count > 0 {
        Ok(CommandOutcome::mutated("graph.unlinkAxes", msg, payload))
    } else {
        Ok(CommandOutcome::read_only("graph.unlinkAxes", msg, payload))
    }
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
