//! Post-creation subcolumn and replicate mode editing (`table.setSubcolumnMode`).

use curvebook_doc::{
    Cell, ColumnDesignHint, DataSetColumn, DataSheet, DocError, InternalLinkKind, LayoutItem, LayoutSheet, LinkSource, ProjectDocument, SheetId,
    SubcolumnMode, TableArchetype, TableKind, validate_cell_grid,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::super::Ctx;
use super::super::helpers::{bad_input, ensure_sheet_not_frozen, parse_sheet_id, parse_subcolumn_mode, prune_out_of_bounds_point_overrides};
use super::super::project::recalculate_dirty_with_links_and_warnings;
use super::validate_project_cell_budget_after_change;
use crate::{CommandOutcome, EngineError, ErrorCode};

/// Parameters for `table.setSubcolumnMode`.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SetSubcolumnModeParams {
    /// Target data sheet identifier.
    #[schemars(length(min = 1))]
    pub sheet_id: String,
    /// Target subcolumn mode (`single`, `raw_replicates`, `mean_sd`, `mean_sem`, `mean_sd_n`, `mean_sem_n`, `mean_cv_n`, `mean_low_high`, `upper_lower_limits`, `median_iqr`, or a serde-tagged `SubcolumnMode` object).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subcolumn_mode: Option<Value>,
    /// Target replicate count when switching to raw replicates (`1..=512`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub replicates: Option<usize>,
    /// Permit guarded changes (dropped cells/exclusions, truncated subcolumn titles, semantic reinterpretation, or live linked regions; default false).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub allow_lossy: Option<bool>,
    /// Return impact preview without mutating the document (default false).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preview_only: Option<bool>,
}

/// Structured preview of an in-place subcolumn mode change.
#[derive(Debug, Clone, Serialize)]
struct SubcolumnModePreview {
    source_mode: SubcolumnMode,
    target_mode: SubcolumnMode,
    source_subcolumn_count: usize,
    target_subcolumn_count: usize,
    no_op: bool,
    lossy: bool,
    preserved_cells: usize,
    dropped_cells: usize,
    preserved_exclusions: usize,
    dropped_exclusions: usize,
    truncated_subcolumn_titles: usize,
    semantic_reinterpretation: bool,
    has_linked_regions: bool,
    detached_incoming_link_ids: Vec<String>,
    detached_outgoing_link_ids: Vec<String>,
    affected_point_overrides: usize,
    warnings: Vec<String>,
}

impl SubcolumnModePreview {
    fn requires_allow_lossy(&self) -> bool {
        self.dropped_cells > 0
            || self.dropped_exclusions > 0
            || self.truncated_subcolumn_titles > 0
            || self.semantic_reinterpretation
            || self.has_linked_regions
            || self.affected_point_overrides > 0
            || !self.detached_incoming_link_ids.is_empty()
            || !self.detached_outgoing_link_ids.is_empty()
    }

    fn guard_summary(&self) -> String {
        let mut reasons = Vec::new();
        if self.dropped_cells > 0 {
            reasons.push(format!("drops {} non-empty cell(s)", self.dropped_cells));
        }
        if self.dropped_exclusions > 0 {
            reasons.push(format!("drops {} cell exclusion(s)", self.dropped_exclusions));
        }
        if self.truncated_subcolumn_titles > 0 {
            reasons.push(format!("truncates {} subcolumn title(s)", self.truncated_subcolumn_titles));
        }
        if self.semantic_reinterpretation {
            reasons.push(String::from("reinterprets existing subcolumn semantics"));
        }
        if !self.detached_incoming_link_ids.is_empty() {
            reasons.push(format!("detaches incoming live link(s) [{}]", self.detached_incoming_link_ids.join(", ")));
        }
        if !self.detached_outgoing_link_ids.is_empty() {
            reasons.push(format!("detaches outgoing live link(s) [{}]", self.detached_outgoing_link_ids.join(", ")));
        }
        if self.has_linked_regions && self.detached_incoming_link_ids.is_empty() && self.detached_outgoing_link_ids.is_empty() {
            reasons.push(String::from("table participates in live linked region(s)"));
        }
        if self.affected_point_overrides > 0 {
            reasons.push(format!("prunes {} point style override(s)", self.affected_point_overrides));
        }
        reasons.join("; ")
    }
}

fn current_mode_and_datasets(ds: &DataSheet) -> Result<(TableKind, SubcolumnMode, &[DataSetColumn], usize, usize), EngineError> {
    match &ds.archetype {
        TableArchetype::Xy(t) => {
            let x_subs = t.x_cells.first().map_or(0, Vec::len);
            let x_slots: usize = t.x_cells.iter().map(Vec::len).sum();
            Ok((TableKind::Xy, t.y_subcolumn_mode, &t.data_sets, x_subs, x_slots))
        }
        TableArchetype::Column(t) => Ok((TableKind::Column, t.subcolumn_mode, &t.data_sets, 0, 0)),
        TableArchetype::Grouped(t) => Ok((TableKind::Grouped, t.subcolumn_mode, &t.data_sets, 0, 0)),
        _ => Err(bad_input(format!("table `{}` has archetype `{:?}` which does not support `table.setSubcolumnMode`", ds.id.as_str(), ds.kind()))
            .with_remediation("`table.setSubcolumnMode` is supported on XY, Column, and Grouped data tables.")),
    }
}

fn range_affected_by_subcolumn_resize(range: curvebook_doc::SheetCellRange, anchor_subcol: Option<usize>, old_k: usize, new_k: usize) -> bool {
    if new_k == old_k {
        return false;
    }
    let min_col = range.start.col.min(range.end.col);
    let max_col = range.start.col.max(range.end.col);
    let max_subcol = range.start.subcol.max(range.end.subcol);
    if min_col < max_col {
        return true;
    }
    if new_k < old_k {
        max_subcol >= new_k || anchor_subcol.is_some_and(|s| s >= new_k)
    } else {
        // Growing `new_k > old_k`: an outgoing single-column link with an open/oversized end subcolumn
        // (e.g. `usize::MAX`) would silently absorb newly added subcolumns on refresh.
        anchor_subcol.is_none() && max_subcol >= old_k
    }
}

fn collect_affected_incoming_links(ds: &DataSheet, old_k: usize, new_k: usize) -> Vec<String> {
    if new_k == old_k {
        return Vec::new();
    }
    ds.linked_regions
        .iter()
        .filter(|r| range_affected_by_subcolumn_resize(r.target_range, Some(r.spec.placement.anchor.subcol), old_k, new_k))
        .map(|r| r.id.clone())
        .collect()
}

fn collect_affected_outgoing_links(doc: &ProjectDocument, source_id: &SheetId, old_k: usize, new_k: usize) -> Vec<(SheetId, String)> {
    if new_k == old_k {
        return Vec::new();
    }
    let mut affected = Vec::new();
    for other in &doc.data_sheets {
        if other.id == *source_id {
            continue;
        }
        for region in &other.linked_regions {
            if let LinkSource::InternalSheet { sheet_id, kind: InternalLinkKind::DataSheet, range, .. } = &region.spec.source
                && *sheet_id == *source_id
                && range_affected_by_subcolumn_resize(*range, None, old_k, new_k)
            {
                affected.push((other.id.clone(), region.id.clone()));
            }
        }
    }
    affected
}

fn has_outgoing_links_from(doc: &ProjectDocument, source_id: &SheetId) -> bool {
    doc.data_sheets.iter().any(|other| {
        other.id != *source_id
            && other.linked_regions.iter().any(|region| {
                matches!(
                    &region.spec.source,
                    LinkSource::InternalSheet { sheet_id, kind: InternalLinkKind::DataSheet, .. }
                        if *sheet_id == *source_id
                )
            })
    })
}

fn ensure_no_frozen_downstream_link(doc: &ProjectDocument, target_sheet_id: &SheetId) -> Result<(), EngineError> {
    super::convert::ensure_no_frozen_downstream_link_matching(doc, target_sheet_id, |_, region| {
        matches!(
            &region.spec.source,
            LinkSource::InternalSheet { sheet_id, kind: InternalLinkKind::DataSheet, .. }
                if *sheet_id == *target_sheet_id
        )
    })
}

fn count_affected_point_overrides(doc: &ProjectDocument, sheet_id: &SheetId, new_k: usize) -> usize {
    let mut count = 0usize;
    for gs in &doc.graph_sheets {
        for ov in &gs.spec.point_overrides {
            let targets_sheet = if !gs.spec.series.is_empty() {
                gs.spec.series.get(ov.series_index).is_some_and(|s| s.source_sheet_id == *sheet_id)
            } else {
                gs.spec.primary_source_sheet_id == *sheet_id
            };
            if targets_sheet && ov.subcol.is_some_and(|sc| sc >= new_k) {
                count = count.saturating_add(1);
            }
        }
    }
    count
}

fn compute_preview(
    doc: &ProjectDocument,
    ds: &DataSheet,
    data_sets: &[DataSetColumn],
    current_mode: SubcolumnMode,
    target_mode: SubcolumnMode,
) -> SubcolumnModePreview {
    let old_k = current_mode.subcolumn_count();
    let new_k = target_mode.subcolumn_count();
    let no_op = current_mode == target_mode;

    let mut preserved_cells = 0usize;
    let mut dropped_cells = 0usize;
    let mut preserved_exclusions = 0usize;
    let mut dropped_exclusions = 0usize;
    let mut truncated_subcolumn_titles = 0usize;

    for col in data_sets {
        for row in &col.cells {
            for (s, cell) in row.iter().enumerate() {
                if !cell.is_empty() {
                    if s < new_k {
                        preserved_cells = preserved_cells.saturating_add(1);
                    } else {
                        dropped_cells = dropped_cells.saturating_add(1);
                    }
                }
                if cell.excluded {
                    if s < new_k {
                        preserved_exclusions = preserved_exclusions.saturating_add(1);
                    } else {
                        dropped_exclusions = dropped_exclusions.saturating_add(1);
                    }
                }
            }
        }
        if col.subcolumn_titles.len() > new_k {
            let non_empty_truncated = col.subcolumn_titles.iter().skip(new_k).filter(|t| !t.trim().is_empty()).count();
            truncated_subcolumn_titles = truncated_subcolumn_titles.saturating_add(non_empty_truncated);
        }
    }

    let semantic_reinterpretation = !no_op && current_mode.has_semantic_reinterpretation_to(target_mode);
    let has_linked_regions = !no_op && (!ds.linked_regions.is_empty() || has_outgoing_links_from(doc, &ds.id));
    let detached_incoming_link_ids = if no_op { Vec::new() } else { collect_affected_incoming_links(ds, old_k, new_k) };
    let detached_outgoing_targets = if no_op { Vec::new() } else { collect_affected_outgoing_links(doc, &ds.id, old_k, new_k) };
    let detached_outgoing_link_ids: Vec<String> = detached_outgoing_targets.iter().map(|(_, rid)| rid.clone()).collect();
    let affected_point_overrides = if no_op { 0 } else { count_affected_point_overrides(doc, &ds.id, new_k) };

    let mut warnings = Vec::new();
    if dropped_cells > 0 {
        warnings.push(format!("Shrinking subcolumns from {old_k} to {new_k} will drop {dropped_cells} non-empty cell(s)."));
    }
    if dropped_exclusions > 0 {
        warnings.push(format!("Shrinking subcolumns from {old_k} to {new_k} will drop {dropped_exclusions} cell exclusion(s)."));
    }
    if truncated_subcolumn_titles > 0 {
        warnings.push(format!("Shrinking subcolumns from {old_k} to {new_k} will truncate {truncated_subcolumn_titles} subcolumn title(s)."));
    }
    if semantic_reinterpretation {
        warnings.push(format!("Changing mode from {current_mode:?} to {target_mode:?} reinterprets existing subcolumn meanings in place."));
    }
    if !detached_incoming_link_ids.is_empty() {
        let reason = if new_k < old_k {
            format!("Shrinking subcolumns from {old_k} to {new_k} removes target subcolumn(s)")
        } else {
            format!("Growing subcolumns from {old_k} to {new_k} alters multi-column subcolumn stride")
        };
        warnings.push(format!("{reason} and will detach incoming live link(s): {}.", detached_incoming_link_ids.join(", ")));
    }
    if !detached_outgoing_link_ids.is_empty() {
        let reason = if new_k < old_k {
            format!("Shrinking subcolumns from {old_k} to {new_k} removes source subcolumn(s)")
        } else {
            format!("Growing subcolumns from {old_k} to {new_k} alters multi-column subcolumn stride")
        };
        warnings.push(format!("{reason} and will detach outgoing live link(s): {}.", detached_outgoing_link_ids.join(", ")));
    }
    if has_linked_regions && detached_incoming_link_ids.is_empty() && detached_outgoing_link_ids.is_empty() {
        warnings.push(format!("Table `{}` participates in live linked region(s) whose subcolumn layout may be affected.", ds.id.as_str()));
    }
    if affected_point_overrides > 0 {
        warnings.push(format!("{affected_point_overrides} graph point style override(s) reference removed subcolumn(s) and will be pruned."));
    }

    let lossy = dropped_cells > 0
        || dropped_exclusions > 0
        || truncated_subcolumn_titles > 0
        || semantic_reinterpretation
        || has_linked_regions
        || affected_point_overrides > 0
        || !detached_incoming_link_ids.is_empty()
        || !detached_outgoing_link_ids.is_empty();

    SubcolumnModePreview {
        source_mode: current_mode,
        target_mode,
        source_subcolumn_count: old_k,
        target_subcolumn_count: new_k,
        no_op,
        lossy,
        preserved_cells,
        dropped_cells,
        preserved_exclusions,
        dropped_exclusions,
        truncated_subcolumn_titles,
        semantic_reinterpretation,
        has_linked_regions,
        detached_incoming_link_ids,
        detached_outgoing_link_ids,
        affected_point_overrides,
        warnings,
    }
}

/// Return `(leading_axis_cols, per_dataset_subcolumn_widths)` matching `extract_sheet_grid_with_selection`
/// for archetypes whose `LayoutItem::LiveTable::selected_cols` indexes flattened subcolumns (`F42`).
pub(crate) fn live_table_subcol_layout(arch: &TableArchetype) -> Option<(usize, Vec<usize>)> {
    match arch {
        TableArchetype::Xy(t) => Some((1, vec![t.y_subcolumn_mode.subcolumn_count().max(1); t.data_sets.len()])),
        TableArchetype::Grouped(t) => Some((0, vec![t.subcolumn_mode.subcolumn_count().max(1); t.data_sets.len()])),
        TableArchetype::Nested(t) => Some((0, t.groups.iter().map(|g| g.biological_unit_count().max(1)).collect())),
        _ => None,
    }
}

fn decode_live_subcol(grid_col: usize, leading_axis: usize, widths: &[usize]) -> Option<(usize, usize)> {
    let mut rem = grid_col.checked_sub(leading_axis)?;
    for (ds_idx, &w) in widths.iter().enumerate() {
        let w = w.max(1);
        if rem < w {
            return Some((ds_idx, rem));
        }
        rem -= w;
    }
    None
}

fn encode_live_subcol(ds_idx: usize, sub_off: usize, leading_axis: usize, widths: &[usize]) -> Option<usize> {
    let w = widths.get(ds_idx).copied()?.max(1);
    if sub_off >= w {
        return None;
    }
    let prefix: usize = widths.get(..ds_idx)?.iter().map(|&v| v.max(1)).sum();
    leading_axis.checked_add(prefix)?.checked_add(sub_off)
}

/// Remap `LayoutItem::LiveTable::selected_cols` when an `Xy`, `Grouped`, or `Nested` table's
/// subcolumn widths change (`table.setSubcolumnMode`, `sheet.clonePipeline` `override_replicates`/`override_subcolumn_mode`) (`F42`).
pub(crate) fn remap_layout_live_table_cols_for_subcolumn_resize(
    layouts: &mut [LayoutSheet],
    target_sheet_id: &SheetId,
    leading_axis: usize,
    old_widths: &[usize],
    new_widths: &[usize],
    warnings: &mut Vec<String>,
) {
    if old_widths == new_widths {
        return;
    }
    for ls in layouts {
        let lid = ls.id.clone();
        for item in &mut ls.spec.items {
            let LayoutItem::LiveTable { id: item_id, source_sheet_id, selected_cols: Some(cols), .. } = item else {
                continue;
            };
            if source_sheet_id != target_sheet_id || cols.is_empty() {
                continue;
            }
            // Detect datasets where every old subcolumn was selected so growing `k` expands them cleanly.
            let mut full_ds_selected: Vec<bool> = vec![false; old_widths.len()];
            for (ds_idx, &old_w) in old_widths.iter().enumerate() {
                let ow = old_w.max(1);
                let all_present = (0..ow).all(|sc| encode_live_subcol(ds_idx, sc, leading_axis, old_widths).is_some_and(|gc| cols.contains(&gc)));
                if let Some(slot) = full_ds_selected.get_mut(ds_idx) {
                    *slot = all_present;
                }
            }
            let mut expanded_done: Vec<bool> = vec![false; old_widths.len()];
            let mut dropped = 0_usize;
            let mut mapped: Vec<usize> = Vec::with_capacity(cols.len());
            for &gc in cols.iter() {
                if leading_axis == 1 && gc == 0 {
                    if !mapped.contains(&0) {
                        mapped.push(0);
                    }
                    continue;
                }
                let Some((ds_idx, sub_off)) = decode_live_subcol(gc, leading_axis, old_widths) else {
                    dropped = dropped.saturating_add(1);
                    continue;
                };
                let old_w = old_widths.get(ds_idx).copied().unwrap_or(1).max(1);
                let new_w = new_widths.get(ds_idx).copied().unwrap_or(0);
                if new_w > old_w && full_ds_selected.get(ds_idx).copied().unwrap_or(false) {
                    if let Some(done) = expanded_done.get_mut(ds_idx)
                        && !*done
                    {
                        *done = true;
                        for sc in 0..new_w {
                            if let Some(ngc) = encode_live_subcol(ds_idx, sc, leading_axis, new_widths)
                                && !mapped.contains(&ngc)
                            {
                                mapped.push(ngc);
                            }
                        }
                    }
                } else if let Some(ngc) = encode_live_subcol(ds_idx, sub_off, leading_axis, new_widths) {
                    if !mapped.contains(&ngc) {
                        mapped.push(ngc);
                    }
                } else {
                    dropped = dropped.saturating_add(1);
                }
            }
            if dropped > 0 {
                warnings.push(format!(
                    "Layout `{lid}` live table `{item_id}` dropped {dropped} removed subcolumn selection(s) after resizing `{target_sheet_id}`"
                ));
            }
            *cols = mapped;
        }
    }
}

pub(crate) fn exec_set_subcolumn_mode(ctx: &mut Ctx<'_>, p: SetSubcolumnModeParams) -> Result<CommandOutcome, EngineError> {
    let sheet_id = parse_sheet_id(&p.sheet_id)?;
    let allow_lossy = p.allow_lossy.unwrap_or(false);
    let preview_only = p.preview_only.unwrap_or(false);

    if p.subcolumn_mode.is_none() && p.replicates.is_none() {
        return Err(bad_input("provide `subcolumn_mode` and/or `replicates`")
            .with_remediation("Specify a target `subcolumn_mode` (e.g. `raw_replicates`, `mean_sd_n`) and/or `replicates` count."));
    }

    let session = &mut *ctx.session;
    let doc = &mut session.doc;
    let idx = doc
        .data_sheets
        .iter()
        .position(|ds| ds.id == sheet_id)
        .ok_or_else(|| EngineError::with_code(ErrorCode::NotFound, format!("data sheet `{}` not found", sheet_id.as_str())))?;

    let target_ds = doc
        .data_sheets
        .get(idx)
        .ok_or_else(|| EngineError::with_code(ErrorCode::NotFound, format!("data sheet `{}` not found", sheet_id.as_str())))?;

    let (kind, current_mode, data_sets, x_subs, x_slots) = current_mode_and_datasets(target_ds)?;
    let target_mode = parse_subcolumn_mode(p.subcolumn_mode.as_ref(), p.replicates, Some(kind))?;

    target_mode.validate()?;
    if !kind.allows_subcolumn_mode(target_mode) {
        return Err(EngineError::from(DocError::IncompatibleSubcolumnMode { archetype: kind, mode: target_mode }));
    }
    if current_mode.is_pre_summarized() != target_mode.is_pre_summarized() {
        return Err(bad_input(format!(
            "cannot switch `{}` between raw ({current_mode:?}) and pre-summarized ({target_mode:?}) subcolumn modes in place",
            sheet_id.as_str()
        ))
        .with_remediation(
            "Raw and pre-summarized tables have incompatible observation semantics; create a new table or run a summary analysis instead.",
        ));
    }

    let row_count = target_ds.archetype.row_count();
    let col_count = data_sets.len();
    let new_k = target_mode.subcolumn_count();
    validate_cell_grid(row_count, col_count, new_k, x_subs)?;
    let projected_slots = row_count
        .checked_mul(col_count)
        .and_then(|v| v.checked_mul(new_k))
        .and_then(|v| v.checked_add(x_slots))
        .ok_or_else(|| EngineError::from(DocError::TooManyCells { count: usize::MAX, max: curvebook_doc::MAX_PROJECT_CELLS }))?;
    validate_project_cell_budget_after_change(doc, Some(&sheet_id), projected_slots)?;

    let preview = compute_preview(doc, target_ds, data_sets, current_mode, target_mode);
    let preview_val = serde_json::to_value(&preview).unwrap_or_else(|_| json!({}));

    if preview_only {
        return Ok(CommandOutcome::read_only(
            "table.setSubcolumnMode",
            format!("previewed subcolumn mode change for `{}` ({current_mode:?} -> {target_mode:?})", sheet_id.as_str()),
            json!({
                "sheet_id": sheet_id.as_str(),
                "preview_only": true,
                "no_op": preview.no_op,
                "preview": preview_val,
            }),
        )
        .with_warnings(preview.warnings));
    }

    ensure_sheet_not_frozen(target_ds)?;

    if preview.no_op {
        return Ok(CommandOutcome::read_only(
            "table.setSubcolumnMode",
            format!("subcolumn mode of `{}` is already `{current_mode:?}`", sheet_id.as_str()),
            json!({
                "sheet_id": sheet_id.as_str(),
                "preview_only": false,
                "no_op": true,
                "preview": preview_val,
            }),
        ));
    }

    ensure_no_frozen_downstream_link(doc, &sheet_id)?;

    if preview.requires_allow_lossy() && !allow_lossy {
        return Err(bad_input(format!(
            "changing subcolumn mode of `{}` from {current_mode:?} to {target_mode:?} requires `allow_lossy: true` ({})",
            sheet_id.as_str(),
            preview.guard_summary()
        ))
        .with_remediation("Inspect the impact with `preview_only: true` and re-run with `allow_lossy: true` to confirm."));
    }

    let outgoing_targets = collect_affected_outgoing_links(doc, &sheet_id, current_mode.subcolumn_count(), new_k);

    let old_live_layout = doc.data_sheets.get(idx).and_then(|d| live_table_subcol_layout(&d.archetype));
    let ds_mut = doc
        .data_sheets
        .get_mut(idx)
        .ok_or_else(|| EngineError::with_code(ErrorCode::NotFound, format!("data sheet `{}` not found", sheet_id.as_str())))?;

    let reshape_columns = |cols: &mut [DataSetColumn]| {
        for col in cols {
            for row in &mut col.cells {
                row.resize(new_k, Cell::empty());
            }
            if !col.subcolumn_titles.is_empty() {
                col.subcolumn_titles.resize(new_k, String::new());
            }
        }
    };

    match &mut ds_mut.archetype {
        TableArchetype::Xy(t) => {
            reshape_columns(&mut t.data_sets);
            t.y_subcolumn_mode = target_mode;
        }
        TableArchetype::Column(t) => {
            reshape_columns(&mut t.data_sets);
            t.subcolumn_mode = target_mode;
            if target_mode.is_pre_summarized() {
                t.design_hint = ColumnDesignHint::PrecomputedError;
            }
        }
        TableArchetype::Grouped(t) => {
            reshape_columns(&mut t.data_sets);
            t.subcolumn_mode = target_mode;
        }
        _ => {
            return Err(bad_input(format!(
                "table `{}` has archetype `{:?}` which does not support `table.setSubcolumnMode`",
                sheet_id.as_str(),
                ds_mut.kind()
            )));
        }
    }

    if !preview.detached_incoming_link_ids.is_empty() {
        ds_mut.linked_regions.retain(|r| !preview.detached_incoming_link_ids.iter().any(|id| id == &r.id));
    }
    ds_mut.prune_stale_exclusion_notes();
    ds_mut.prune_stale_cell_metadata();
    ds_mut.archetype.validate()?;

    if !outgoing_targets.is_empty() {
        for other in &mut doc.data_sheets {
            if other.id == sheet_id {
                continue;
            }
            other.linked_regions.retain(|r| !outgoing_targets.iter().any(|(target_id, rid)| *target_id == other.id && *rid == r.id));
        }
    }

    let mut pruned_outliers = 0_usize;
    if new_k < current_mode.subcolumn_count() {
        for rs in &mut doc.result_sheets {
            let before = rs.eliminated_outliers.len();
            rs.eliminated_outliers.retain(|o| o.sheet_id != sheet_id || o.subcol < new_k);
            pruned_outliers = pruned_outliers.saturating_add(before.saturating_sub(rs.eliminated_outliers.len()));
        }
    }

    let new_live_layout = doc.data_sheets.get(idx).and_then(|d| live_table_subcol_layout(&d.archetype));
    let mut layout_warnings: Vec<String> = Vec::new();
    if let (Some((leading, old_w)), Some((_, new_w))) = (old_live_layout, new_live_layout)
        && old_w != new_w
    {
        remap_layout_live_table_cols_for_subcolumn_resize(&mut doc.layout_sheets, &sheet_id, leading, &old_w, &new_w, &mut layout_warnings);
    }

    prune_out_of_bounds_point_overrides(doc);
    let (recalc, link_warnings) =
        recalculate_dirty_with_links_and_warnings(doc, std::slice::from_ref(&sheet_id), None, Some(ctx.cancelled), &mut session.recalc_fingerprints)?;
    let mut warnings = preview.warnings;
    warnings.extend(layout_warnings);
    if pruned_outliers > 0 {
        warnings.push(format!("Pruned {pruned_outliers} eliminated outlier reference(s) in removed subcolumn(s) of `{}`.", sheet_id.as_str()));
    }
    warnings.extend(link_warnings);

    Ok(CommandOutcome::mutated(
        "table.setSubcolumnMode",
        format!("changed subcolumn mode of `{}` from {current_mode:?} to {target_mode:?}", sheet_id.as_str()),
        json!({
            "sheet_id": sheet_id.as_str(),
            "preview_only": false,
            "no_op": false,
            "preview": preview_val,
            "recalculated_sheets": recalc.recalculated_sheets,
            "refreshed_links": recalc.refreshed_links,
            "failed_count": recalc.failed_result_sheets.len(),
            "failed_result_sheets": recalc.failed_json(),
        }),
    )
    .with_warnings(warnings))
}

#[cfg(test)]
mod f16_tests {
    use curvebook_doc::{SheetId, SourceCellId};
    use serde_json::json;

    use crate::{ErrorCode, Session};

    #[test]
    fn f16_grow_subcolumns_guards_and_detaches_multi_col_links_and_shrink_prunes_outliers() {
        let mut s = Session::new();
        s.execute("sheet.createData", json!({ "sheet_id": "src", "kind": "xy", "cols": 3, "rows": 2 })).unwrap();
        s.execute("sheet.createData", json!({ "sheet_id": "dst", "kind": "xy", "cols": 3, "rows": 2 })).unwrap();
        s.execute(
            "table.pasteLink",
            json!({
                "source_sheet_id": "src",
                "target_sheet_id": "dst",
                "source_range": { "start": { "row": 0, "col": 0 }, "end": { "row": 1, "col": 2 } },
                "start_row": 0,
                "start_col": 0,
                "link_id": "multi-link"
            }),
        )
        .unwrap();

        let prev = s
            .execute(
                "table.setSubcolumnMode",
                json!({ "sheet_id": "dst", "subcolumn_mode": "raw_replicates", "replicates": 3, "preview_only": true }),
            )
            .unwrap();
        assert_eq!(prev.payload["preview"]["detached_incoming_link_ids"], json!(["multi-link"]));
        assert_eq!(
            s.execute("table.setSubcolumnMode", json!({ "sheet_id": "dst", "subcolumn_mode": "raw_replicates", "replicates": 3 })).unwrap_err().code,
            ErrorCode::BadInput
        );
        s.execute("table.setSubcolumnMode", json!({ "sheet_id": "dst", "subcolumn_mode": "raw_replicates", "replicates": 3, "allow_lossy": true }))
            .unwrap();
        assert!(s.document().data_sheet(&SheetId::new("dst")).unwrap().linked_regions.is_empty());

        // Shrink from 3 replicates to 2 prunes ResultSheet::eliminated_outliers with subcol >= 2.
        s.execute(
            "table.setCells",
            json!({ "sheet_id": "dst", "edits": [{ "row": 0, "col": 0, "subcol": 0, "value": 1.0 }, { "row": 1, "col": 0, "subcol": 0, "value": 2.0 }] }),
        )
        .unwrap();
        s.execute("stats.run", json!({ "sheet_id": "r-desc", "source_sheet_id": "dst", "kind": "descriptive_stats" })).unwrap();
        let mut doc = s.document().clone();
        let rs = doc.result_sheet_mut(&SheetId::new("r-desc")).unwrap();
        rs.frozen = true;
        rs.eliminated_outliers.push(SourceCellId { sheet_id: SheetId::new("dst"), row: 0, col: 0, subcol: 1 });
        rs.eliminated_outliers.push(SourceCellId { sheet_id: SheetId::new("dst"), row: 0, col: 0, subcol: 2 });
        let mut s2 = Session::from_document(doc);
        let shrink_out = s2
            .execute("table.setSubcolumnMode", json!({ "sheet_id": "dst", "subcolumn_mode": "raw_replicates", "replicates": 2, "allow_lossy": true }))
            .unwrap();
        assert!(
            shrink_out.warnings.iter().any(|w| w.contains("eliminated outlier")),
            "expected outlier prune warning, got {:?}",
            shrink_out.warnings
        );
        let outliers = &s2.document().result_sheet(&SheetId::new("r-desc")).unwrap().eliminated_outliers;
        assert_eq!(outliers.len(), 1);
        assert_eq!(outliers[0].subcol, 1);
    }

    #[test]
    fn f42_subcolumn_resize_and_clone_pipeline_remap_layout_live_table_selected_cols() {
        use curvebook_doc::{EmbeddedTableStyle, LayoutItem, RectPt};

        let read_cols = |s: &Session, layout_id: &str| -> Vec<usize> {
            let ls = s.document().layout_sheet(&SheetId::new(layout_id)).unwrap();
            let LayoutItem::LiveTable { selected_cols: Some(cols), .. } = &ls.spec.items[0] else {
                panic!("expected LiveTable with selected_cols");
            };
            cols.clone()
        };

        // 1. Grouped RawReplicates(2) -> RawReplicates(3) -> RawReplicates(1): B's subcols stay on B.
        let mut s = Session::new();
        s.execute("sheet.createData", json!({ "sheet_id": "g1", "kind": "grouped", "cols": 2, "rows": 2, "replicates": 2 })).unwrap();
        s.execute("layout.create", json!({ "sheet_id": "l1", "title": "L1" })).unwrap();
        let mut doc = s.document().clone();
        doc.layout_sheet_mut(&SheetId::new("l1")).unwrap().spec.items.push(LayoutItem::LiveTable {
            id: String::from("lt-1"),
            source_sheet_id: SheetId::new("g1"),
            tab_id: None,
            bounds_pt: RectPt::new(10.0, 10.0, 200.0, 100.0),
            selected_rows: None,
            selected_cols: Some(vec![2, 3]),
            style: EmbeddedTableStyle::default(),
        });
        let mut s = Session::from_document(doc);

        s.execute("table.setSubcolumnMode", json!({ "sheet_id": "g1", "subcolumn_mode": "raw_replicates", "replicates": 3, "allow_lossy": true }))
            .unwrap();
        assert_eq!(read_cols(&s, "l1"), vec![3, 4, 5], "all subcols of B must expand to [3, 4, 5]");

        let shrink = s
            .execute("table.setSubcolumnMode", json!({ "sheet_id": "g1", "subcolumn_mode": "raw_replicates", "replicates": 1, "allow_lossy": true }))
            .unwrap();
        assert_eq!(read_cols(&s, "l1"), vec![1], "shrinking B must keep B at index 1");
        assert!(shrink.warnings.iter().any(|w| w.contains("dropped 2 removed subcolumn")));

        // 2. XY keeps X at index 0 while remapping dataset B, and clonePipeline with override_replicates remaps cloned layout only.
        let mut sx = Session::new();
        sx.execute("sheet.createData", json!({ "sheet_id": "xy1", "kind": "xy", "cols": 2, "rows": 2, "replicates": 2 })).unwrap();
        sx.execute("layout.create", json!({ "sheet_id": "lx", "title": "LX" })).unwrap();
        let mut docx = sx.document().clone();
        docx.layout_sheet_mut(&SheetId::new("lx")).unwrap().spec.items.push(LayoutItem::LiveTable {
            id: String::from("lt-xy"),
            source_sheet_id: SheetId::new("xy1"),
            tab_id: None,
            bounds_pt: RectPt::new(10.0, 10.0, 200.0, 100.0),
            selected_rows: None,
            selected_cols: Some(vec![0, 3, 4]),
            style: EmbeddedTableStyle::default(),
        });
        let mut sx = Session::from_document(docx);
        let cloned = sx.execute("sheet.clonePipeline", json!({ "sheet_id": "xy1", "override_replicates": 3, "clone_layouts": true })).unwrap();
        let cloned_lid = cloned.payload["layout_sheet_ids"][0].as_str().unwrap();
        assert_eq!(read_cols(&sx, "lx"), vec![0, 3, 4], "donor layout must remain untouched");
        assert_eq!(read_cols(&sx, cloned_lid), vec![0, 4, 5, 6], "cloned layout must preserve X=0 and expand B to [4, 5, 6]");
    }
}
