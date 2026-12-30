//! Row-sorting command (`table.sortRows`) and sort-key extraction/comparison helpers.

use std::cmp::Ordering;

use curvebook_doc::{
    Cell, CellCoord, CellValue, ColorChannelMapping, DataSheet, LevelOrderKind, LevelOrderSpec, ProjectDocument, SheetId, SubcolumnMode,
    TableArchetype, VariableRole, VariableSource, XColumnMode, validate_project_cells,
};
use curvebook_transform::evaluate_data_sheet_calculated_variables_cancellable;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;

use super::cells::mutate_doc_data_sheet_and_recalc;
use super::convert::{RowMap, remap_dependents_for_row_edit};
use super::schema::{linked_region_conflict_error, normalize_range_bounds};
use crate::cmd::Ctx;
use crate::cmd::helpers::{
    bad_input, bad_input_ptr, column_subcolumn_count, ensure_sheet_not_frozen, parse_sheet_id, require_data_sheet, require_unfrozen_data_sheet_mut,
    resolve_info_sheet_for_data_sheet,
};
use crate::{CommandOutcome, EngineError};

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SortRowsParams {
    /// Target data sheet identifier.
    #[schemars(length(min = 1))]
    pub sheet_id: String,
    /// Sort key source: `column` (default), `x`, or `row_title`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by: Option<String>,
    /// Zero-based data column index when `by` is `column` (default 0).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub col: Option<usize>,
    /// Optional zero-based subcolumn index (omit on multi-replicate columns to sort by mean of finite cells; uses subcol 0 on pre-summarized modes).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subcol: Option<usize>,
    /// Sort direction: `asc` (default) or `desc`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub direction: Option<String>,
    /// Placement of empty or NaN sort keys: `last` (default) or `first`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub empty_placement: Option<String>,
    /// Optional inclusive zero-based start row of the range to sort (default 0).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub row_start: Option<usize>,
    /// Optional inclusive zero-based end row of the range to sort (default last row).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub row_end: Option<usize>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SortTarget {
    Column,
    X,
    RowTitle,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SortDirection {
    Asc,
    Desc,
}

impl SortDirection {
    const fn as_str(self) -> &'static str {
        match self {
            Self::Asc => "asc",
            Self::Desc => "desc",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum EmptyPlacement {
    Last,
    First,
}

#[derive(Debug, Clone)]
enum SortKey {
    Empty,
    Number(f64),
    Text(String),
}

fn parse_sort_target(raw: Option<&str>) -> Result<SortTarget, EngineError> {
    match raw.map(str::trim).map(str::to_ascii_lowercase).as_deref() {
        None | Some("column") => Ok(SortTarget::Column),
        Some("x") => Ok(SortTarget::X),
        Some("row_title") => Ok(SortTarget::RowTitle),
        Some(other) => Err(bad_input_ptr("/by", format!("unsupported sort `by` target `{other}` (expected `column`, `x`, or `row_title`)"))
            .with_remediation("Use `column`, `x`, or `row_title`.")),
    }
}

fn parse_sort_direction(raw: Option<&str>) -> Result<SortDirection, EngineError> {
    match raw.map(str::trim).map(str::to_ascii_lowercase).as_deref() {
        None | Some("asc" | "ascending") => Ok(SortDirection::Asc),
        Some("desc" | "descending") => Ok(SortDirection::Desc),
        Some(other) => Err(bad_input_ptr("/direction", format!("unsupported sort `direction` `{other}` (expected `asc` or `desc`)"))
            .with_remediation("Use `asc` or `desc`.")),
    }
}

fn parse_empty_placement(raw: Option<&str>) -> Result<EmptyPlacement, EngineError> {
    match raw.map(str::trim).map(str::to_ascii_lowercase).as_deref() {
        None | Some("last") => Ok(EmptyPlacement::Last),
        Some("first") => Ok(EmptyPlacement::First),
        Some(other) => Err(bad_input_ptr("/empty_placement", format!("unsupported `empty_placement` `{other}` (expected `last` or `first`)"))
            .with_remediation("Use `last` or `first`.")),
    }
}

fn validate_sort_target(
    ds: &DataSheet,
    target: SortTarget,
    col: Option<usize>,
    subcol: Option<usize>,
) -> Result<(usize, Option<usize>), EngineError> {
    match target {
        SortTarget::RowTitle => {
            if col.is_some() {
                return Err(bad_input_ptr("/col", "`col` is not applicable when sorting by `row_title`"));
            }
            if subcol.is_some() {
                return Err(bad_input_ptr("/subcol", "`subcol` is not applicable when sorting by `row_title`"));
            }
            Ok((0, None))
        }
        SortTarget::X => {
            if !matches!(ds.archetype, TableArchetype::Xy(_) | TableArchetype::Survival(_)) {
                return Err(bad_input_ptr("/by", "sorting by `x` requires an XY or Survival data sheet")
                    .with_remediation("Use `by: \"column\"` or `by: \"row_title\"` on this table archetype."));
            }
            if col.is_some_and(|c| c != 0) {
                return Err(bad_input_ptr("/col", "`col` must be omitted or 0 when sorting by `x`"));
            }
            let width = match &ds.archetype {
                TableArchetype::Xy(xy) => match &xy.x_mode {
                    XColumnMode::GeneratedSequence { .. } => 1,
                    _ => xy.x_mode.subcolumn_count().max(1),
                },
                TableArchetype::Survival(_) => 1,
                _ => 0,
            };
            if let Some(sc) = subcol
                && sc >= width
            {
                return Err(bad_input_ptr("/subcol", format!("X/time subcolumn {sc} out of range (width {width})")));
            }
            Ok((0, subcol))
        }
        SortTarget::Column => {
            let col_idx = col.unwrap_or(0);
            let cols = ds.archetype.column_count();
            if col_idx >= cols {
                return Err(bad_input_ptr("/col", format!("column {col_idx} out of range (column count {cols})")));
            }
            let width = column_subcolumn_count(&ds.archetype, col_idx);
            if let Some(sc) = subcol
                && sc >= width
            {
                return Err(bad_input_ptr("/subcol", format!("subcolumn {sc} out of range on column {col_idx} (width {width})")));
            }
            Ok((col_idx, subcol))
        }
    }
}

fn resolve_sort_row_bounds(total_rows: usize, row_start: Option<usize>, row_end: Option<usize>) -> Result<Option<(usize, usize)>, EngineError> {
    if total_rows == 0 {
        if row_start.is_some() {
            return Err(bad_input_ptr("/row_start", "row_start out of bounds for empty table"));
        }
        if row_end.is_some() {
            return Err(bad_input_ptr("/row_end", "row_end out of bounds for empty table"));
        }
        return Ok(None);
    }
    let start = row_start.unwrap_or(0);
    let end = row_end.unwrap_or(total_rows - 1);
    if start >= total_rows {
        return Err(bad_input_ptr("/row_start", format!("row_start {start} out of range (row count {total_rows})")));
    }
    if end >= total_rows {
        return Err(bad_input_ptr("/row_end", format!("row_end {end} out of range (row count {total_rows})")));
    }
    if start > end {
        return Err(bad_input_ptr("/row_start", format!("row_start ({start}) must be <= row_end ({end})")));
    }
    Ok(Some((start, end)))
}

fn ensure_rows_outside_linked_regions(ds: &DataSheet, r_start: usize, r_end: usize) -> Result<(), EngineError> {
    for region in &ds.linked_regions {
        if region.is_empty_footprint() {
            continue;
        }
        let overlaps = match &region.owned_cells {
            Some(coords) => coords.iter().any(|c| c.row >= r_start && c.row <= r_end),
            None => {
                let bounds = normalize_range_bounds(region.target_range);
                bounds.min_row <= r_end && r_start <= bounds.max_row
            }
        };
        if overlaps {
            return Err(linked_region_conflict_error(&ds.id, region, "sort rows overlapping", None));
        }
    }
    Ok(())
}

fn normalize_sort_f64(v: f64) -> SortKey {
    if v.is_finite() { SortKey::Number(if v == 0.0 { 0.0 } else { v }) } else { SortKey::Empty }
}

fn sort_key_from_cell(cell: &Cell) -> SortKey {
    // Excluded cells retain their underlying value for sorting.
    match &cell.value {
        CellValue::Empty => SortKey::Empty,
        CellValue::Number(v) => normalize_sort_f64(*v),
        CellValue::Text(s) => {
            let trimmed = s.trim();
            if trimmed.is_empty() { SortKey::Empty } else { SortKey::Text(trimmed.to_owned()) }
        }
    }
}

fn sort_key_from_replicates(cells: &[Cell]) -> SortKey {
    let nums: Vec<f64> = cells.iter().filter_map(|c| c.value.finite_f64()).collect();
    if !nums.is_empty() {
        return curvebook_math::sum::mean(&nums).ok().map_or(SortKey::Empty, normalize_sort_f64);
    }
    for cell in cells {
        if let CellValue::Text(s) = &cell.value {
            let trimmed = s.trim();
            if !trimmed.is_empty() {
                return SortKey::Text(trimmed.to_owned());
            }
        }
    }
    SortKey::Empty
}

fn extract_row_title_key(arch: &TableArchetype, row: usize) -> SortKey {
    let raw = match arch {
        TableArchetype::Xy(t) => t.row_titles.get(row),
        TableArchetype::Column(t) => t.row_titles.get(row),
        TableArchetype::Grouped(t) => t.row_titles.get(row),
        TableArchetype::Contingency(t) => t.row_titles.get(row),
        TableArchetype::Survival(t) => t.row_titles.get(row),
        TableArchetype::PartsOfWhole(t) => t.slice_labels.get(row),
        TableArchetype::MultipleVariables(t) => t.row_titles.get(row),
        TableArchetype::Nested(t) => t.row_titles.get(row),
    };
    match raw.map(|s| s.trim()) {
        Some(s) if !s.is_empty() => SortKey::Text(s.to_owned()),
        _ => SortKey::Empty,
    }
}

fn extract_x_sort_key(arch: &TableArchetype, subcol: Option<usize>, row: usize) -> SortKey {
    match arch {
        TableArchetype::Xy(xy) => match &xy.x_mode {
            XColumnMode::GeneratedSequence { .. } => xy.raw_x_value_at(row).map_or(SortKey::Empty, normalize_sort_f64),
            XColumnMode::DateOrElapsedTime { .. } => xy.x_cells.get(row).and_then(|r| r.first()).map_or(SortKey::Empty, sort_key_from_cell),
            XColumnMode::Numbers { subcolumn_mode } => {
                if let Some(sc) = subcol {
                    xy.x_cells.get(row).and_then(|r| r.get(sc)).map_or(SortKey::Empty, sort_key_from_cell)
                } else if matches!(subcolumn_mode, SubcolumnMode::RawReplicates(_)) {
                    xy.x_cells.get(row).map_or(SortKey::Empty, |r| sort_key_from_replicates(r))
                } else {
                    xy.x_cells.get(row).and_then(|r| r.first()).map_or(SortKey::Empty, sort_key_from_cell)
                }
            }
        },
        TableArchetype::Survival(sv) => sv.times.get(row).map_or(SortKey::Empty, sort_key_from_cell),
        _ => SortKey::Empty,
    }
}

fn extract_column_sort_key(arch: &TableArchetype, col: usize, subcol: Option<usize>, row: usize) -> SortKey {
    if let Some(sc) = subcol {
        return arch.data_cell(CellCoord::new(row, col, sc)).map_or(SortKey::Empty, sort_key_from_cell);
    }
    match arch {
        TableArchetype::Xy(t) if matches!(t.y_subcolumn_mode, SubcolumnMode::RawReplicates(_)) => {
            t.data_sets.get(col).and_then(|ds| ds.cells.get(row)).map_or(SortKey::Empty, |r| sort_key_from_replicates(r))
        }
        TableArchetype::Grouped(t) if matches!(t.subcolumn_mode, SubcolumnMode::RawReplicates(_)) => {
            t.data_sets.get(col).and_then(|ds| ds.cells.get(row)).map_or(SortKey::Empty, |r| sort_key_from_replicates(r))
        }
        TableArchetype::Nested(t) => t.groups.get(col).and_then(|g| g.cells.get(row)).map_or(SortKey::Empty, |r| sort_key_from_replicates(r)),
        _ => arch.data_cell(CellCoord::new(row, col, 0)).map_or(SortKey::Empty, sort_key_from_cell),
    }
}

fn take_ascii_digits(s: &str) -> (&str, &str) {
    let end = s.bytes().take_while(u8::is_ascii_digit).count();
    s.split_at_checked(end).unwrap_or((s, ""))
}

fn natural_case_insensitive_cmp_str(mut a: &str, mut b: &str) -> Ordering {
    loop {
        let mut ia = a.chars();
        let mut ib = b.chars();
        match (ia.next(), ib.next()) {
            (None, None) => return Ordering::Equal,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(ca), Some(cb)) if ca.is_ascii_digit() && cb.is_ascii_digit() => {
                let (na, rest_a) = take_ascii_digits(a);
                let (nb, rest_b) = take_ascii_digits(b);
                a = rest_a;
                b = rest_b;
                let sa = na.trim_start_matches('0');
                let sb = nb.trim_start_matches('0');
                let ord = sa.len().cmp(&sb.len()).then_with(|| sa.cmp(sb));
                if ord != Ordering::Equal {
                    return ord;
                }
            }
            (Some(ca), Some(cb)) => {
                a = ia.as_str();
                b = ib.as_str();
                let ord = ca.to_ascii_lowercase().cmp(&cb.to_ascii_lowercase());
                if ord != Ordering::Equal {
                    return ord;
                }
            }
        }
    }
}

/// Restrict calculated variables on `probe` to only `target_col` and its transitive formula
/// dependencies so sort-order validation avoids evaluating unrelated calculated columns.
fn restrict_probe_calculated_columns(probe: &mut DataSheet, target_col: usize) {
    let TableArchetype::MultipleVariables(mv) = &mut probe.archetype else {
        return;
    };
    let mut needed = std::collections::HashSet::new();
    let mut stack = vec![target_col];
    while let Some(c) = stack.pop() {
        if !needed.insert(c) {
            continue;
        }
        let Some(var) = mv.variables.get(c) else {
            continue;
        };
        let VariableSource::Calculated { ref formula } = var.source else {
            continue;
        };
        let Ok(expr) = curvebook_transform::parse_formula(formula) else {
            // Fall back to keeping all calculated columns if parsing fails so the evaluator
            // surfaces the canonical error.
            return;
        };
        for dep in curvebook_transform::extract_dependencies(&expr) {
            match dep {
                curvebook_transform::DependencyTarget::ColumnIndex(idx) => {
                    if idx < mv.variables.len() {
                        stack.push(idx);
                    }
                }
                curvebook_transform::DependencyTarget::ColumnName(name) => {
                    let name_lower = name.to_lowercase();
                    for (idx, candidate) in mv.variables.iter().enumerate() {
                        if candidate.title.to_lowercase() == name_lower || curvebook_doc::default_column_label(idx).eq_ignore_ascii_case(&name) {
                            stack.push(idx);
                        }
                    }
                }
                curvebook_transform::DependencyTarget::InfoConstant(_) => {}
            }
        }
    }
    for (idx, var) in mv.variables.iter_mut().enumerate() {
        if !needed.contains(&idx) && matches!(var.source, VariableSource::Calculated { .. }) {
            var.source = VariableSource::Entered;
        }
    }
}

fn compare_sort_keys(a: &SortKey, b: &SortKey, direction: SortDirection, empty: EmptyPlacement) -> Ordering {
    match (a, b) {
        (SortKey::Empty, SortKey::Empty) => Ordering::Equal,
        (SortKey::Empty, _) => match empty {
            EmptyPlacement::Last => Ordering::Greater,
            EmptyPlacement::First => Ordering::Less,
        },
        (_, SortKey::Empty) => match empty {
            EmptyPlacement::Last => Ordering::Less,
            EmptyPlacement::First => Ordering::Greater,
        },
        _ => {
            let asc = match (a, b) {
                (SortKey::Number(x), SortKey::Number(y)) => x.total_cmp(y),
                (SortKey::Number(_), SortKey::Text(_)) => Ordering::Less,
                (SortKey::Text(_), SortKey::Number(_)) => Ordering::Greater,
                (SortKey::Text(x), SortKey::Text(y)) => natural_case_insensitive_cmp_str(x, y),
                _ => Ordering::Equal,
            };
            match direction {
                SortDirection::Asc => asc,
                SortDirection::Desc => asc.reverse(),
            }
        }
    }
}

fn compute_sort_permutation(
    arch: &TableArchetype,
    target: SortTarget,
    col: usize,
    subcol: Option<usize>,
    direction: SortDirection,
    empty: EmptyPlacement,
    range: (usize, usize),
) -> (Vec<usize>, bool) {
    let total_rows = arch.row_count();
    let (r_start, r_end) = range;
    let keys: Vec<SortKey> = (r_start..=r_end)
        .map(|row| match target {
            SortTarget::RowTitle => extract_row_title_key(arch, row),
            SortTarget::X => extract_x_sort_key(arch, subcol, row),
            SortTarget::Column => extract_column_sort_key(arch, col, subcol, row),
        })
        .collect();
    let mut slice_perm: Vec<usize> = (r_start..=r_end).collect();
    slice_perm.sort_by(|&a, &b| {
        let ka = keys.get(a.saturating_sub(r_start)).unwrap_or(&SortKey::Empty);
        let kb = keys.get(b.saturating_sub(r_start)).unwrap_or(&SortKey::Empty);
        compare_sort_keys(ka, kb, direction, empty)
    });
    let mut perm: Vec<usize> = (0..total_rows).collect();
    for (offset, &old_row) in slice_perm.iter().enumerate() {
        if let Some(slot) = perm.get_mut(r_start.saturating_add(offset)) {
            *slot = old_row;
        }
    }
    let changed = perm.iter().enumerate().any(|(new_row, &old_row)| new_row != old_row);
    (perm, changed)
}

/// Pre-edit `EntryOrder` snapshot for a `MultipleVariables` table and any MV graphs referencing it.
pub(super) struct MvEntryOrderSnapshot {
    var_levels: Vec<(usize, String, Vec<String>)>,
    graph_levels: Vec<(SheetId, usize, Vec<String>)>,
}

pub(super) fn mv_var_uses_categorical_order(var: &curvebook_doc::VariableColumn) -> bool {
    if var.role == VariableRole::Categorical {
        return true;
    }
    let mut has_text = false;
    let mut has_num = false;
    for cell in &var.cells {
        if !cell.excluded {
            match &cell.value {
                CellValue::Text(s) if !s.trim().is_empty() => has_text = true,
                CellValue::Number(v) if v.is_finite() => has_num = true,
                _ => {}
            }
        }
    }
    has_text && !has_num
}

/// Capture pre-mutation `EntryOrder` levels for `MultipleVariables` categorical/text columns and
/// any `GraphSpec::multivariate` overrides referencing root or derived MV sheets (`F48`, `F59b`).
pub(super) fn capture_mv_entry_order_snapshot(doc: &ProjectDocument, sheet_id: &SheetId, min_levels: usize) -> MvEntryOrderSnapshot {
    let Some(TableArchetype::MultipleVariables(mv)) = doc.data_sheet(sheet_id).map(|ds| &ds.archetype) else {
        return MvEntryOrderSnapshot { var_levels: Vec::new(), graph_levels: Vec::new() };
    };
    let entry_spec = LevelOrderSpec { order: LevelOrderKind::EntryOrder, reversed: false };
    let mut var_levels = Vec::new();
    let mut graph_levels = Vec::new();
    for (col_idx, var) in mv.variables.iter().enumerate() {
        if mv_var_uses_categorical_order(var) && var.level_order.order == LevelOrderKind::EntryOrder {
            let pre_levels: Vec<String> = var.ordered_levels_with(&entry_spec).into_iter().map(|s| s.level).collect();
            if pre_levels.len() >= min_levels {
                var_levels.push((col_idx, var.title.clone(), pre_levels));
            }
        }
        for (shown_sheet_id, shown_col) in super::convert::columns_showing_variable(doc, sheet_id, col_idx) {
            let mv_opt = doc
                .data_sheet(&shown_sheet_id)
                .or_else(|| doc.result_sheet(&shown_sheet_id).and_then(|rs| rs.analyzable_data.as_ref()))
                .and_then(|ds| match &ds.archetype {
                    TableArchetype::MultipleVariables(m) => Some(m),
                    _ => None,
                });
            if let Some(m) = mv_opt
                && let Some(shown_var) = m.variables.get(shown_col)
            {
                let pre_levels: Vec<String> = shown_var.ordered_levels_with(&entry_spec).into_iter().map(|s| s.level).collect();
                if pre_levels.len() >= min_levels {
                    graph_levels.push((shown_sheet_id, shown_col, pre_levels));
                }
            }
        }
    }
    MvEntryOrderSnapshot { var_levels, graph_levels }
}

fn apply_mv_graph_entry_order_levels(doc: &mut ProjectDocument, graph_levels: &[(SheetId, usize, Vec<String>)]) {
    if graph_levels.is_empty() {
        return;
    }
    for gs in &mut doc.graph_sheets {
        let Some(enc) = gs.spec.multivariate.as_mut() else {
            continue;
        };
        let src_id = &gs.spec.primary_source_sheet_id;
        if let Some(x_ord) = enc.x_level_order_override.as_mut()
            && x_ord.order == LevelOrderKind::EntryOrder
            && let Some((_, _, levels)) = graph_levels.iter().find(|(sid, c, _)| sid == src_id && *c == enc.x_column)
        {
            x_ord.order = LevelOrderKind::Explicit(levels.clone());
        }
        if let ColorChannelMapping::Categorical { column, level_order_override: Some(c_ord), .. } = &mut enc.color
            && c_ord.order == LevelOrderKind::EntryOrder
            && let Some((_, _, levels)) = graph_levels.iter().find(|(sid, c, _)| sid == src_id && *c == *column)
        {
            c_ord.order = LevelOrderKind::Explicit(levels.clone());
        }
    }
}

/// Apply a captured `MvEntryOrderSnapshot` onto `sheet_id` and dependent MV graphs (`F59b`).
pub(super) fn apply_mv_entry_order_snapshot(doc: &mut ProjectDocument, sheet_id: &SheetId, snap: MvEntryOrderSnapshot) -> Vec<String> {
    let mut pinned = Vec::new();
    if !snap.var_levels.is_empty()
        && let Some(ds) = doc.data_sheet_mut(sheet_id)
        && let TableArchetype::MultipleVariables(mv) = &mut ds.archetype
    {
        for (col_idx, title, levels) in snap.var_levels {
            if let Some(var) = mv.variables.get_mut(col_idx)
                && var.level_order.order == LevelOrderKind::EntryOrder
            {
                var.level_order.order = LevelOrderKind::Explicit(levels);
                pinned.push(title);
            }
        }
    }
    apply_mv_graph_entry_order_levels(doc, &snap.graph_levels);
    pinned
}

/// Pin `EntryOrder` categorical/text variables and MV graph overrides before a row edit (`F59b`).
pub(super) fn pin_mv_entry_order_before_row_edit(doc: &mut ProjectDocument, sheet_id: &SheetId, min_levels: usize) -> Vec<String> {
    let snap = capture_mv_entry_order_snapshot(doc, sheet_id, min_levels);
    apply_mv_entry_order_snapshot(doc, sheet_id, snap)
}

pub(crate) fn exec_sort_rows(ctx: &mut Ctx<'_>, p: SortRowsParams) -> Result<CommandOutcome, EngineError> {
    let target = parse_sort_target(p.by.as_deref())?;
    let direction = parse_sort_direction(p.direction.as_deref())?;
    let empty_placement = parse_empty_placement(p.empty_placement.as_deref())?;
    let sheet_id = parse_sheet_id(&p.sheet_id)?;

    let (perm, rows_sorted, changed) = {
        let ds = require_data_sheet(&ctx.session.doc, &sheet_id)?;
        ensure_sheet_not_frozen(ds)?;
        let (col, subcol) = validate_sort_target(ds, target, p.col, p.subcol)?;
        let Some((r_start, r_end)) = resolve_sort_row_bounds(ds.archetype.row_count(), p.row_start, p.row_end)? else {
            return Ok(CommandOutcome::read_only(
                "table.sortRows",
                "no rows to sort",
                json!({
                    "sheet_id": sheet_id.as_str(),
                    "rows_sorted": 0_usize,
                    "changed": false,
                    "direction": direction.as_str(),
                    "recalculated_sheets": 0_usize,
                    "refreshed_links": 0_usize,
                }),
            ));
        };
        ensure_rows_outside_linked_regions(ds, r_start, r_end)?;
        let rows_sorted = r_end - r_start + 1;
        let (perm, changed) = compute_sort_permutation(&ds.archetype, target, col, subcol, direction, empty_placement, (r_start, r_end));
        if changed
            && target == SortTarget::Column
            && let TableArchetype::MultipleVariables(mv) = &ds.archetype
            && let Some(var) = mv.variables.get(col)
            && matches!(var.source, VariableSource::Calculated { .. })
        {
            let info_snapshot = resolve_info_sheet_for_data_sheet(&ctx.session.doc, ds).cloned();
            let mut probe = ds.clone();
            restrict_probe_calculated_columns(&mut probe, col);
            probe.permute_rows(&perm)?;
            evaluate_data_sheet_calculated_variables_cancellable(&mut probe, info_snapshot.as_ref(), Some(ctx.cancelled))?;
            let (_, post_changed) = compute_sort_permutation(&probe.archetype, target, col, subcol, direction, empty_placement, (r_start, r_end));
            if post_changed {
                return Err(bad_input(format!(
                    "cannot sort `{sheet_id}` by calculated column `{}` because row-dependent recalculation invalidates the requested sort order",
                    var.title
                ))
                .with_remediation("Freeze or copy values before sorting, or sort by an independent raw column instead."));
            }
        }
        (perm, rows_sorted, changed)
    };

    if !changed {
        return Ok(CommandOutcome::read_only(
            "table.sortRows",
            "rows already in sorted order",
            json!({
                "sheet_id": sheet_id.as_str(),
                "rows_sorted": rows_sorted,
                "changed": false,
                "direction": direction.as_str(),
                "recalculated_sheets": 0_usize,
                "refreshed_links": 0_usize,
            }),
        ));
    }

    let mut inv_perm = vec![0usize; perm.len()];
    for (new_row, &old_row) in perm.iter().enumerate() {
        if let Some(slot) = inv_perm.get_mut(old_row) {
            *slot = new_row;
        }
    }

    let raw_id = p.sheet_id.clone();
    let mut materialized_generated_x = false;
    let mut pinned_entry_order_cols: Vec<String> = Vec::new();
    let mut remap_warnings: Vec<String> = Vec::new();
    let (id, (), recalc) = mutate_doc_data_sheet_and_recalc(ctx, &raw_id, false, |doc, id| {
        let extra_x_cells = doc.data_sheet(id).map_or(0, |ds| match &ds.archetype {
            TableArchetype::Xy(xy) if matches!(xy.x_mode, XColumnMode::GeneratedSequence { .. }) && xy.x_cells.first().map_or(0, Vec::len) == 0 => {
                xy.row_count()
            }
            _ => 0,
        });
        if extra_x_cells > 0 {
            let total_cells = doc.total_allocated_cells()?;
            validate_project_cells(total_cells, extra_x_cells)?;
        }
        let row_map = RowMap::Permute { inv_perm: inv_perm.clone() };
        let total_rows = doc.data_sheet(id).map_or(0, |ds| ds.archetype.row_count());
        for other in &doc.data_sheets {
            for region in &other.linked_regions {
                if let curvebook_doc::LinkSource::InternalSheet { sheet_id: src_id, kind: curvebook_doc::InternalLinkKind::DataSheet, range, .. } =
                    &region.spec.source
                    && src_id == id
                {
                    let min_row = range.start.row.min(range.end.row);
                    let max_row = range.start.row.max(range.end.row);
                    if !(min_row == 0 && max_row.saturating_add(1) >= total_rows) {
                        remap_warnings.push(format!(
                            "live linked region `{}` on `{}` selects rows {}..={} of `{id}` by position; sorting changed which rows fall in that range",
                            region.id, other.id, min_row, max_row
                        ));
                    }
                }
            }
        }
        remap_dependents_for_row_edit(doc, id, &row_map, &mut remap_warnings)?;
        pinned_entry_order_cols = pin_mv_entry_order_before_row_edit(doc, id, 2);
        {
            let ds = require_unfrozen_data_sheet_mut(doc, id)?;
            materialized_generated_x = matches!(&ds.archetype, TableArchetype::Xy(xy) if matches!(xy.x_mode, XColumnMode::GeneratedSequence { .. }));
            ds.permute_rows(&perm)?;
        }
        Ok(())
    })?;

    let mut warnings = Vec::new();
    if materialized_generated_x {
        warnings.push(format!("materialized generated X sequence into explicit Numbers column on `{id}` so row order stays preserved"));
    }
    if !pinned_entry_order_cols.is_empty() {
        warnings.push(format!(
            "pinned EntryOrder categorical level order to pre-sort sequence on column(s) [{}] of `{id}`",
            pinned_entry_order_cols.join(", ")
        ));
    }
    warnings.extend(remap_warnings);
    Ok(recalc.outcome_with_warnings(
        "table.sortRows",
        "sorted table rows",
        json!({
            "sheet_id": id.as_str(),
            "rows_sorted": rows_sorted,
            "changed": true,
            "direction": direction.as_str(),
            "materialized_generated_x": materialized_generated_x,
        }),
        warnings,
    ))
}

#[cfg(test)]
mod f48_tests {
    use curvebook_doc::{
        ColorChannelMapping, LevelOrderKind, LevelOrderSpec, MultivariateGraphEncoding, MultivariatePlotMode, SheetId, SizeChannelMapping,
    };
    use serde_json::json;

    use crate::Session;

    #[test]
    fn f48_sort_and_reverse_rows_pin_mv_graph_entry_order_overrides() {
        let build = || {
            let mut s = Session::new();
            s.execute(
                "table.importCsv",
                json!({ "sheet_id": "mv", "archetype": "multiple_variables", "csv": "Grp,X,Y\nVehicle,1,100\nDrugA,2,10\nDrugB,3,50\n" }),
            )
            .unwrap();
            s.execute("graph.create", json!({ "sheet_id": "gmv", "data_sheet_id": "mv", "kind": "multiple_variables" })).unwrap();
            let mut doc = s.document().clone();
            doc.graph_sheet_mut(&SheetId::new("gmv")).unwrap().spec.multivariate = Some(MultivariateGraphEncoding {
                plot_mode: MultivariatePlotMode::BubbleScatter,
                x_column: 0,
                y_column: 2,
                color: ColorChannelMapping::Categorical {
                    column: 0,
                    level_order_override: Some(LevelOrderSpec { order: LevelOrderKind::EntryOrder, reversed: true }),
                    palette: curvebook_palette::PaletteId::OkabeIto,
                },
                size: SizeChannelMapping::Constant { radius_pt: 5.0 },
                label_column: None,
                x_level_order_override: Some(LevelOrderSpec { order: LevelOrderKind::EntryOrder, reversed: false }),
                show_convex_hulls: false,
                show_confidence_ellipses: false,
            });
            Session::from_document(doc)
        };

        let expected = LevelOrderKind::Explicit(vec![String::from("Vehicle"), String::from("DrugA"), String::from("DrugB")]);

        // 1. table.sortRows pins both x_level_order_override and categorical color level_order_override (preserving reversed flag).
        let mut s_sort = build();
        s_sort.execute("table.sortRows", json!({ "sheet_id": "mv", "col": 2, "direction": "asc" })).unwrap();
        let enc_sort = s_sort.document().graph_sheet(&SheetId::new("gmv")).unwrap().spec.multivariate.as_ref().unwrap();
        assert_eq!(enc_sort.x_level_order_override.as_ref().unwrap().order, expected);
        let ColorChannelMapping::Categorical { level_order_override: Some(c_sort), .. } = &enc_sort.color else {
            panic!("expected categorical color");
        };
        assert_eq!(c_sort.order, expected);
        assert!(c_sort.reversed, "reversed flag must be preserved without double-reversal");

        // 2. table.reverseRows pins both overrides identically.
        let mut s_rev = build();
        s_rev.execute("table.reverseRows", json!({ "sheet_id": "mv" })).unwrap();
        let enc_rev = s_rev.document().graph_sheet(&SheetId::new("gmv")).unwrap().spec.multivariate.as_ref().unwrap();
        assert_eq!(enc_rev.x_level_order_override.as_ref().unwrap().order, expected);
        let ColorChannelMapping::Categorical { level_order_override: Some(c_rev), .. } = &enc_rev.color else {
            panic!("expected categorical color");
        };
        assert_eq!(c_rev.order, expected);
        assert!(c_rev.reversed);
    }

    #[test]
    fn f59_row_edits_pin_entry_order_and_glm_cox_pin_default_reference_levels() {
        use curvebook_doc::{AnalysisKind, ResultStatus, SurvivalAnalysisSpec, TableArchetype};

        let expected = LevelOrderKind::Explicit(vec![String::from("Control"), String::from("Drug")]);

        // 1. deleteRows, insertRows, and paste(InsertRows) pin MV EntryOrder -> Explicit.
        for mode in ["delete_rows", "insert_rows", "paste_insert_rows"] {
            let mut s = Session::new();
            s.execute(
                "table.importCsv",
                json!({ "sheet_id": "mv", "archetype": "multiple_variables", "csv": "Treatment,Y\nControl,1\nDrug,10\nControl,2\nDrug,11\n" }),
            )
            .unwrap();
            match mode {
                "delete_rows" => {
                    s.execute("table.deleteRows", json!({ "sheet_id": "mv", "rows": [0] })).unwrap();
                }
                "insert_rows" => {
                    s.execute("table.insertRows", json!({ "sheet_id": "mv", "at_row": 0, "count": 1 })).unwrap();
                    s.execute(
                        "table.setCells",
                        json!({ "sheet_id": "mv", "edits": [{ "row": 0, "col": 0, "value": "Drug" }, { "row": 0, "col": 1, "value": 9.0 }] }),
                    )
                    .unwrap();
                }
                _ => {
                    s.execute("table.paste", json!({ "sheet_id": "mv", "mode": "insert_rows", "start_row": 0, "rows": [["Drug", 9.0]] })).unwrap();
                }
            }
            let TableArchetype::MultipleVariables(mv) = &s.document().data_sheet(&SheetId::new("mv")).unwrap().archetype else {
                panic!("expected MV");
            };
            assert_eq!(mv.variables[0].level_order.order, expected, "{mode} must pin EntryOrder to Explicit([Control, Drug])");
        }

        // 2. Empty MV categorical column stays EntryOrder on insertRows / deleteRows.
        let mut se = Session::new();
        se.execute(
            "sheet.createData",
            json!({ "sheet_id": "mv-e", "kind": "multiple_variables", "rows": 2, "variables": [{ "title": "Grp", "role": "categorical" }] }),
        )
        .unwrap();
        se.execute("table.insertRows", json!({ "sheet_id": "mv-e", "at_row": 0, "count": 1 })).unwrap();
        let TableArchetype::MultipleVariables(mve) = &se.document().data_sheet(&SheetId::new("mv-e")).unwrap().archetype else {
            panic!("expected MV");
        };
        assert_eq!(mve.variables[0].level_order.order, LevelOrderKind::EntryOrder);

        // 3. GLM & CoxPH pin default reference_levels on first run, survive setCategoricalOrder & deleteRows, and fail naming Control when Control is all-excluded.
        let mut sg = Session::new();
        sg.execute(
            "table.importCsv",
            json!({
                "sheet_id": "mvg",
                "archetype": "multiple_variables",
                "csv": "Treatment,Y,Time,Status\nControl,1,5,1\nDrug,10,8,1\nControl,2,6,1\nDrug,12,9,0\nControl,3,7,1\nDrug,11,10,1\n"
            }),
        )
        .unwrap();
        sg.execute("stats.run", json!({ "sheet_id": "glm1", "source_sheet_id": "mvg", "kind": "glm", "family": "linear", "response_column": 1, "predictor_columns": [0] }))
            .unwrap();
        sg.execute(
            "stats.run",
            json!({ "sheet_id": "cox1", "source_sheet_id": "mvg", "kind": "cox_ph", "time_column": 2, "status_column": 3, "predictor_columns": [0] }),
        )
        .unwrap();
        let AnalysisKind::GeneralizedLinearModel(glm_spec) = &sg.document().result_sheet(&SheetId::new("glm1")).unwrap().analysis.kind else {
            panic!("expected GLM");
        };
        assert_eq!(glm_spec.reference_levels, vec![(0, String::from("Control"))]);
        let AnalysisKind::Survival(SurvivalAnalysisSpec::CoxProportionalHazards { reference_levels, .. }) =
            &sg.document().result_sheet(&SheetId::new("cox1")).unwrap().analysis.kind
        else {
            panic!("expected CoxPH");
        };
        assert_eq!(reference_levels, &vec![(0, String::from("Control"))]);

        // Reordering levels via setCategoricalOrder keeps baseline pinned to Control.
        sg.execute("table.setCategoricalOrder", json!({ "sheet_id": "mvg", "col": 0, "levels": ["Drug", "Control"] })).unwrap();
        let glm_rs = sg.document().result_sheet(&SheetId::new("glm1")).unwrap();
        assert_eq!(glm_rs.status, ResultStatus::UpToDate);
        let AnalysisKind::GeneralizedLinearModel(glm_spec2) = &glm_rs.analysis.kind else { panic!("expected GLM") };
        assert_eq!(glm_spec2.reference_levels, vec![(0, String::from("Control"))]);

        // Excluding all Control rows fails naming Control instead of silently promoting Drug.
        sg.execute(
            "table.excludeCells",
            json!({ "sheet_id": "mvg", "cells": [{ "row": 0, "col": 0 }, { "row": 2, "col": 0 }, { "row": 4, "col": 0 }], "excluded": true }),
        )
        .unwrap();
        match &sg.document().result_sheet(&SheetId::new("glm1")).unwrap().status {
            ResultStatus::Failed { message, .. } => assert!(message.contains("Control"), "expected Control in error, got {message}"),
            other => panic!("expected Failed on all-excluded Control, got {other:?}"),
        }
        match &sg.document().result_sheet(&SheetId::new("cox1")).unwrap().status {
            ResultStatus::Failed { message, .. } => assert!(message.contains("Control"), "expected Control in error, got {message}"),
            other => panic!("expected Failed on all-excluded Control, got {other:?}"),
        }
    }
}
