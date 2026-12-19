//! Shared cell, UTF-8 title, coordinate remapping, cancellation, hook context,
//! summary-tab, and `MultipleVariablesTable` helpers shared across CurveBook transform crates.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};

use curvebook_doc::error::MAX_SHEET_ID_BYTES;
use curvebook_doc::{
    AnalysisSpec, Cell, CellCoord, CellExclusionNote, ColumnDesignHint, ColumnTable, DataSetColumn, DataSheet, DocError, GroupedTable, HookSource,
    InfoSheet, MAX_TITLE_BYTES, MultipleVariablesTable, PartsOfWholeTable, PlateCellOrigin, ReplicateStacking, ResultCell, ResultScalarEntry,
    ResultSheet, ResultStatus, ResultTab, ResultTabKind, SheetId, SubcolumnMode, TableArchetype, TableKind, VariableRole, VariableSource, XyTable,
    default_column_label, parse_column_title_numeric_hook, truncate_utf8_to_bytes, validate_title,
};
use curvebook_math::normalize_zero;

use crate::error::TransformError;

/// External context (linked `InfoSheet`, upstream `ResultSheet`s, `DataSheet`s, and column slice)
/// supplied when executing a derived data transformation.
#[derive(Debug, Clone, Default)]
pub struct TransformContext<'a> {
    /// Optional primary paired [`InfoSheet`] resolving untargeted [`HookSource::InfoConstant`] hooks and `Info("Key")` formula references.
    pub info_sheet: Option<&'a InfoSheet>,
    /// Optional project [`InfoSheet`] slice resolving targeted [`HookSource::InfoConstant`] hooks across multiple info sheets.
    pub info_sheets: &'a [InfoSheet],
    /// Upstream [`ResultSheet`] slice resolving [`HookSource::ResultScalar`] hooks.
    pub result_sheets: &'a [ResultSheet],
    /// Project [`DataSheet`] slice resolving cross-sheet [`HookSource::ColumnTitleValue`] hooks.
    pub data_sheets: &'a [DataSheet],
    /// Zero-based dataset column indices to include (`empty` selects all columns on `source`).
    pub selected_data_sets: Vec<usize>,
    /// Optional explicit identifier for the derived output [`DataSheet`]; `None` appends an operation suffix to `source.id`.
    pub output_id: Option<String>,
    /// Optional explicit display title for the derived output [`DataSheet`]; `None` appends an operation suffix to `source.title`.
    pub output_title: Option<String>,
}

impl<'a> TransformContext<'a> {
    /// Construct a `TransformContext` pre-bound to `info_sheet` with default empty upstream slices.
    #[must_use]
    pub fn with_info(info_sheet: &'a InfoSheet) -> Self {
        Self { info_sheet: Some(info_sheet), ..Self::default() }
    }

    /// Return the primary [`InfoSheet`], falling back to the first entry in `info_sheets`.
    #[must_use]
    pub fn primary_info_sheet(&self) -> Option<&'a InfoSheet> {
        self.info_sheet.or_else(|| self.info_sheets.first())
    }

    fn resolve_info_sheet_for_hook(&self, info_sheet_id: Option<&SheetId>, constant_name: &str) -> Result<&'a InfoSheet, TransformError> {
        if let Some(expected_id) = info_sheet_id {
            if let Some(info) =
                self.info_sheet.filter(|info| &info.id == expected_id).or_else(|| self.info_sheets.iter().find(|info| &info.id == expected_id))
            {
                return Ok(info);
            }
            if self.info_sheet.is_none() && self.info_sheets.is_empty() {
                return Err(TransformError::MissingHook { description: format!("no InfoSheet provided to resolve `{constant_name}`") });
            }
            if let Some(primary) = self.info_sheet
                && self.info_sheets.is_empty()
            {
                return Err(TransformError::MissingHook { description: format!("InfoSheet `{}` does not match hooked `{expected_id}`", primary.id) });
            }
            return Err(TransformError::MissingHook { description: format!("InfoSheet `{expected_id}` not found to resolve `{constant_name}`") });
        }
        self.primary_info_sheet()
            .ok_or_else(|| TransformError::MissingHook { description: format!("no InfoSheet provided to resolve `{constant_name}`") })
    }

    /// Resolve a [`HookSource`] into a finite scalar `f64`.
    pub fn resolve_hook(&self, hook: &HookSource, source_sheet: &DataSheet) -> Result<f64, TransformError> {
        match hook {
            HookSource::InfoConstant { info_sheet_id, constant_name } => {
                let info = self.resolve_info_sheet_for_hook(info_sheet_id.as_ref(), constant_name)?;
                let entry = info.get_constant(constant_name).ok_or_else(|| TransformError::MissingHook {
                    description: format!("constant `{constant_name}` not found in InfoSheet `{}`", info.id),
                })?;
                entry
                    .value
                    .as_finite_f64()
                    .ok_or_else(|| TransformError::MissingHook { description: format!("constant `{constant_name}` is not a finite numeric value") })
            }
            HookSource::ResultScalar { result_sheet_id, parameter_key, data_set_index } => {
                let res = self
                    .result_sheets
                    .iter()
                    .find(|r| &r.id == result_sheet_id)
                    .ok_or_else(|| TransformError::MissingHook { description: format!("ResultSheet `{result_sheet_id}` not found") })?;
                match &res.status {
                    ResultStatus::UpToDate | ResultStatus::FrozenStale => {}
                    ResultStatus::Dirty => {
                        return Err(TransformError::MissingHook {
                            description: format!("upstream ResultSheet `{result_sheet_id}` is dirty / not up to date"),
                        });
                    }
                    ResultStatus::Failed { message, .. } => {
                        return Err(TransformError::MissingHook {
                            description: format!("upstream ResultSheet `{result_sheet_id}` failed: {message}"),
                        });
                    }
                    ResultStatus::Imported | ResultStatus::ImportedStale => {
                        return Err(TransformError::MissingHook {
                            description: format!(
                                "upstream ResultSheet `{result_sheet_id}` is an imported snapshot and cannot supply computed hook scalars"
                            ),
                        });
                    }
                }
                res.lookup_scalar(parameter_key, *data_set_index).ok_or_else(|| TransformError::MissingHook {
                    description: format!("scalar `{parameter_key}` not found on ResultSheet `{result_sheet_id}`"),
                })
            }
            HookSource::ColumnTitleValue { data_sheet_id, data_set_index } => {
                let target = if &source_sheet.id == data_sheet_id {
                    source_sheet
                } else {
                    self.data_sheets
                        .iter()
                        .find(|s| &s.id == data_sheet_id)
                        .ok_or_else(|| TransformError::MissingHook { description: format!("DataSheet `{data_sheet_id}` not found") })?
                };
                let title = column_title_at(&target.archetype, *data_set_index).ok_or_else(|| TransformError::MissingHook {
                    description: format!("column {data_set_index} not found on DataSheet `{data_sheet_id}`"),
                })?;
                parse_column_title_numeric_hook(title).map_err(|err| TransformError::MissingHook { description: err.to_string() })
            }
        }
    }

    /// Derive bounded `(id, title)` strings for an output [`DataSheet`] from `source` and suffixes.
    #[must_use]
    pub fn derived_ids(&self, source: &DataSheet, suffix: &str, title_suffix: &str) -> (String, String) {
        let id = self.output_id.clone().unwrap_or_else(|| bounded_suffixed_str(source.id.as_str(), &format!("-{suffix}"), MAX_SHEET_ID_BYTES));
        let title = self.output_title.clone().unwrap_or_else(|| bounded_suffixed_str(&source.title, &format!(" ({title_suffix})"), MAX_TITLE_BYTES));
        (id, title)
    }

    /// Validate and deduplicate `selected_data_sets`, returning all columns `0..total_cols` when empty.
    pub fn active_columns(&self, total_cols: usize) -> Result<Vec<usize>, TransformError> {
        if self.selected_data_sets.is_empty() {
            return Ok((0..total_cols).collect());
        }
        let mut out = Vec::with_capacity(self.selected_data_sets.len().min(total_cols));
        for &idx in &self.selected_data_sets {
            if idx >= total_cols {
                return Err(TransformError::InvalidSpec { message: format!("selected dataset index {idx} exceeds column count {total_cols}") });
            }
            if !out.contains(&idx) {
                out.push(idx);
            }
        }
        Ok(out)
    }
}

/// Complete output produced by executing a data transformation.
#[derive(Debug, Clone, PartialEq)]
pub struct TransformOutput {
    /// Derived [`DataSheet`] suitable for [`ResultSheet::analyzable_data`], downstream analyses, curve fits, and graphs.
    pub data_sheet: DataSheet,
    /// Audit [`ResultTab`] summarizing row/column counts, anchors, or parameters applied by the transform.
    pub summary_tab: ResultTab,
    /// Hookable scalar outputs (such as computed normalization anchors or baseline means).
    pub scalars: Vec<ResultScalarEntry>,
    /// Non-fatal domain warnings (such as out-of-domain `ln(<= 0)` cells mapped to empty).
    pub warnings: Vec<String>,
}

impl TransformOutput {
    /// Wrap this transform output into an analyzable [`ResultSheet`].
    pub fn into_result_sheet(self, analysis: AnalysisSpec) -> Result<ResultSheet, TransformError> {
        let mut sheet = ResultSheet::new(analysis)?;
        sheet.status = ResultStatus::UpToDate;
        sheet.analyzable_data = Some(self.data_sheet);
        sheet.tabs.push(self.summary_tab);
        sheet.scalars = self.scalars;
        Ok(sheet)
    }
}

/// Return `Err(TransformError::Cancelled)` when the cooperative cancellation flag is set.
pub fn check_cancelled(cancelled: Option<&AtomicBool>) -> Result<(), TransformError> {
    if cancelled.is_some_and(|flag| flag.load(Ordering::Relaxed)) {
        return Err(TransformError::Cancelled);
    }
    Ok(())
}

/// Write `cell` into `mv.variables[col].cells[row]` when in bounds.
pub fn set_mv_cell(mv: &mut MultipleVariablesTable, col: usize, row: usize, cell: Cell) {
    if let Some(slot) = mv.variables.get_mut(col).and_then(|v| v.cells.get_mut(row)) {
        *slot = cell;
    }
}

/// Configuration for [`clone_analyzable_shell`], preserving table-level metadata across derived
/// analyzable sheets (`fraction_of_total`, `row_stats`).
pub struct AnalyzableShellSpec {
    /// Target dataset column count for `Xy` and `Grouped` archetypes.
    pub n_cols: usize,
    /// Target row count for the derived table.
    pub n_rows: usize,
    /// Subcolumn mode applied when cloning an [`XyTable`].
    pub xy_sub_mode: SubcolumnMode,
    /// Subcolumn mode applied when cloning a [`GroupedTable`].
    pub grouped_sub_mode: SubcolumnMode,
    /// Optional `(design_hint, sub_mode, col_count)` target configuration when cloning a [`ColumnTable`].
    pub column_target: Option<(ColumnDesignHint, SubcolumnMode, usize)>,
}

/// Clone the structural shell and metadata of an `Xy`, `Grouped`, or `Column` table archetype
/// with freshly allocated dataset columns ready for population. Returns `Ok(None)` when the
/// source archetype is not one of those targets (or `column_target` is `None` for a `Column` table).
pub fn clone_analyzable_shell(source: &TableArchetype, spec: AnalyzableShellSpec) -> Result<Option<TableArchetype>, TransformError> {
    match source {
        TableArchetype::Xy(xy) => {
            let mut out_xy = XyTable::new_with_x_mode(xy.x_mode.clone(), spec.xy_sub_mode, spec.n_cols, spec.n_rows)?;
            out_xy.x_title = xy.x_title.clone();
            out_xy.x_cells = xy.x_cells.clone();
            out_xy.row_titles = xy.row_titles.clone();
            out_xy.row_titles_expanded = xy.row_titles_expanded;
            Ok(Some(TableArchetype::Xy(out_xy)))
        }
        TableArchetype::Grouped(g) => {
            let mut out_g = GroupedTable::new(spec.grouped_sub_mode, spec.n_cols, spec.n_rows)?;
            out_g.row_factor_title = g.row_factor_title.clone();
            out_g.column_factor_title = g.column_factor_title.clone();
            out_g.row_titles = g.row_titles.clone();
            out_g.row_numeric_spacing = g.row_numeric_spacing.clone();
            out_g.replicate_stacking = ReplicateStacking::SideBySide;
            Ok(Some(TableArchetype::Grouped(out_g)))
        }
        TableArchetype::Column(c) => {
            let Some((design_hint, sub_mode, col_count)) = spec.column_target else {
                return Ok(None);
            };
            let mut out_c = ColumnTable::new_with_subcolumns(design_hint, sub_mode, col_count, spec.n_rows)?;
            out_c.row_titles = c.row_titles.clone();
            out_c.row_titles_expanded = c.row_titles_expanded;
            Ok(Some(TableArchetype::Column(out_c)))
        }
        _ => Ok(None),
    }
}

/// Abstraction over sheet metadata records keyed by [`CellCoord`]
/// ([`CellExclusionNote`] and [`PlateCellOrigin`]).
pub trait HasCellCoord: Clone {
    /// Whether coordinate collisions should be deduplicated after sorting.
    const DEDUP_BY_COORD: bool;
    /// Return the coordinate attached to this metadata record.
    fn coord(&self) -> CellCoord;
    /// Return a mutable reference to the coordinate attached to this metadata record.
    fn coord_mut(&mut self) -> &mut CellCoord;
}

impl HasCellCoord for CellExclusionNote {
    const DEDUP_BY_COORD: bool = false;
    fn coord(&self) -> CellCoord {
        self.coord
    }
    fn coord_mut(&mut self) -> &mut CellCoord {
        &mut self.coord
    }
}

impl HasCellCoord for PlateCellOrigin {
    const DEDUP_BY_COORD: bool = true;
    fn coord(&self) -> CellCoord {
        self.coord
    }
    fn coord_mut(&mut self) -> &mut CellCoord {
        &mut self.coord
    }
}

fn finalize_remapped<T: HasCellCoord>(out: &mut Vec<T>) {
    out.sort_by_key(HasCellCoord::coord);
    if T::DEDUP_BY_COORD {
        out.dedup_by_key(|item| item.coord());
    }
}

/// Remap row indices of coordinate-keyed metadata records according to `selected_rows`.
#[must_use]
pub fn remap_rows<T: HasCellCoord>(items: &[T], selected_rows: &[usize]) -> Vec<T> {
    if items.is_empty() {
        return Vec::new();
    }
    let old_to_new: HashMap<usize, usize> = selected_rows.iter().enumerate().map(|(new_r, &old_r)| (old_r, new_r)).collect();
    let mut remapped: Vec<T> = items
        .iter()
        .filter_map(|item| {
            let c = item.coord();
            old_to_new.get(&c.row).map(|&new_row| {
                let mut cloned = item.clone();
                *cloned.coord_mut() = CellCoord::new(new_row, c.col, c.subcol);
                cloned
            })
        })
        .collect();
    finalize_remapped(&mut remapped);
    remapped
}

#[cfg(test)]
pub(crate) fn remap_swapped_error_coords<T: HasCellCoord>(items: &mut [T], swapped_rows: &[usize], col: usize) {
    if items.is_empty() || swapped_rows.is_empty() {
        return;
    }
    let swapped: HashSet<usize> = swapped_rows.iter().copied().collect();
    let mut changed = false;
    for item in items.iter_mut() {
        let c = item.coord_mut();
        if c.col == col && (c.subcol == 1 || c.subcol == 2) && swapped.contains(&c.row) {
            c.subcol = if c.subcol == 1 { 2 } else { 1 };
            changed = true;
        }
    }
    if changed {
        items.sort_by_key(HasCellCoord::coord);
    }
}

/// Swap error-bound subcolumns (`1` <-> `2`) in place for all `(row, col)` pairs in `swapped`.
pub fn remap_swapped_error_coords_batch<T: HasCellCoord>(items: &mut [T], swapped: &[(usize, usize)]) {
    if items.is_empty() || swapped.is_empty() {
        return;
    }
    let swapped_set: HashSet<(usize, usize)> = swapped.iter().copied().collect();
    let mut changed = false;
    for item in items.iter_mut() {
        let c = item.coord_mut();
        if (c.subcol == 1 || c.subcol == 2) && swapped_set.contains(&(c.row, c.col)) {
            c.subcol = if c.subcol == 1 { 2 } else { 1 };
            changed = true;
        }
    }
    if changed {
        items.sort_by_key(HasCellCoord::coord);
    }
}

/// Remap coordinate-keyed metadata records across a table transpose of `arch`.
#[must_use]
pub fn remap_transposed_coords<T: HasCellCoord>(items: &[T], arch: &TableArchetype) -> Vec<T> {
    if items.is_empty() {
        return Vec::new();
    }
    let src_rows = arch.row_count();
    let src_cols = arch.column_count();
    let xy_rep_stride = match arch {
        TableArchetype::Xy(t) => match t.y_subcolumn_mode {
            SubcolumnMode::RawReplicates(n) if n >= 2 => Some(n),
            _ => None,
        },
        _ => None,
    };
    let mut out: Vec<T> = items
        .iter()
        .filter_map(|item| {
            let c = item.coord();
            if c.col >= src_cols || c.row >= src_rows {
                return None;
            }
            let new_coord = if let Some(stride) = xy_rep_stride {
                if c.subcol >= stride {
                    return None;
                }
                let new_row = c.col.checked_mul(stride)?.checked_add(c.subcol)?;
                CellCoord::new(new_row, c.row, 0)
            } else {
                CellCoord::new(c.col, c.row, c.subcol)
            };
            let mut cloned = item.clone();
            *cloned.coord_mut() = new_coord;
            Some(cloned)
        })
        .collect();
    finalize_remapped(&mut out);
    out
}

/// Collect the union of coordinates referenced by `exclusion_notes` and `plate_well_origins`.
#[must_use]
pub fn collect_tracked_source_coords(exclusion_notes: &[CellExclusionNote], plate_well_origins: &[PlateCellOrigin]) -> HashSet<CellCoord> {
    let total = exclusion_notes.len() + plate_well_origins.len();
    if total == 0 {
        return HashSet::new();
    }
    let mut set = HashSet::with_capacity(total);
    for note in exclusion_notes {
        set.insert(note.coord);
    }
    for origin in plate_well_origins {
        set.insert(origin.coord);
    }
    set
}

/// Remap coordinate-keyed metadata records using an explicit old-to-new `coord_map`.
#[must_use]
pub fn remap_via_coord_map<T: HasCellCoord>(items: &[T], coord_map: &BTreeMap<CellCoord, CellCoord>) -> Vec<T> {
    if items.is_empty() {
        return Vec::new();
    }
    let mut out: Vec<T> = items
        .iter()
        .filter_map(|item| {
            coord_map.get(&item.coord()).map(|&new_coord| {
                let mut cloned = item.clone();
                *cloned.coord_mut() = new_coord;
                cloned
            })
        })
        .collect();
    finalize_remapped(&mut out);
    out
}

/// Filter and reindex coordinate-keyed metadata records to `selected_cols`.
#[must_use]
pub fn remap_selected_column_coords<T: HasCellCoord>(items: &[T], selected_cols: &[usize], primary_only: bool) -> Vec<T> {
    if items.is_empty() {
        return Vec::new();
    }
    let col_map: HashMap<usize, usize> = selected_cols.iter().enumerate().map(|(new_c, &old_c)| (old_c, new_c)).collect();
    let mut out: Vec<T> = items
        .iter()
        .filter_map(|item| {
            let c = item.coord();
            if primary_only && c.subcol != 0 {
                return None;
            }
            col_map.get(&c.col).map(|&new_col| {
                let mut cloned = item.clone();
                *cloned.coord_mut() = CellCoord::new(c.row, new_col, c.subcol);
                cloned
            })
        })
        .collect();
    finalize_remapped(&mut out);
    out
}

/// Compute the effective row count of a [`MultipleVariablesTable`].
#[must_use]
pub fn mv_row_count(mv: &MultipleVariablesTable) -> usize {
    mv.variables.iter().map(|v| v.cells.len()).max().unwrap_or(mv.row_titles.len()).max(mv.row_titles.len())
}

/// Return `true` when `cell` holds a value or carries an explicit exclusion flag.
#[must_use]
pub fn is_occupied(cell: &Cell) -> bool {
    !cell.is_empty() || cell.excluded
}

/// Count how many columns in `cols` have an occupied cell at `row`.
pub fn count_mv_row_occupied(mv: &MultipleVariablesTable, cols: impl IntoIterator<Item = usize>, row: usize) -> usize {
    cols.into_iter().filter(|&c| mv.variables.get(c).and_then(|v| v.cells.get(row)).is_some_and(is_occupied)).count()
}

/// Extract the categorical level token from an optional [`Cell`].
#[must_use]
pub fn mv_cell_level_token(cell: Option<&Cell>) -> Option<String> {
    cell?.categorical_token().map(std::borrow::Cow::into_owned)
}

/// Format `"{prefix}: {body}"` within `max_bytes` UTF-8 boundaries, prioritizing `body` when tight.
#[must_use]
pub fn bounded_prefixed_title(prefix: &str, body: &str, max_bytes: usize) -> String {
    let p = prefix.trim();
    if p.is_empty() {
        return truncate_utf8_to_bytes(body, max_bytes).to_owned();
    }
    let sep = ": ";
    if p.len().saturating_add(sep.len()).saturating_add(body.len()) <= max_bytes {
        return format!("{p}{sep}{body}");
    }
    let min_body_reserve = body.len().min(max_bytes / 2);
    let max_p = max_bytes.saturating_sub(sep.len()).saturating_sub(min_body_reserve);
    let p_cap = truncate_utf8_to_bytes(p, max_p);
    let rem_body = max_bytes.saturating_sub(p_cap.len()).saturating_sub(sep.len());
    let body_cap = truncate_utf8_to_bytes(body, rem_body);
    if p_cap.is_empty() { truncate_utf8_to_bytes(body, max_bytes).to_owned() } else { format!("{p_cap}{sep}{body_cap}") }
}

/// Return trimmed `text` bounded to [`MAX_TITLE_BYTES`], or `fallback` when empty.
#[must_use]
pub fn non_empty_or(text: &str, fallback: &str) -> String {
    let trimmed = text.trim();
    if trimmed.is_empty() { fallback.to_owned() } else { truncate_utf8_to_bytes(trimmed, MAX_TITLE_BYTES).to_owned() }
}

/// Validate every title in `titles` against CurveBook title constraints.
pub fn validate_title_slice(titles: &[String]) -> Result<(), TransformError> {
    for t in titles {
        validate_title(t)?;
    }
    Ok(())
}

/// Parse `levels` into finite `f64` values when every label is a valid finite number.
#[must_use]
pub fn parse_numeric_row_spacing(levels: &[String]) -> Option<Vec<Option<f64>>> {
    if levels.is_empty() {
        return None;
    }
    let mut parsed = Vec::with_capacity(levels.len());
    for lbl in levels {
        let num = lbl.trim().parse::<f64>().ok().filter(|v| v.is_finite())?;
        parsed.push(Some(normalize_zero(num)));
    }
    Some(parsed)
}

/// Write `cell` into `data_sets[col].cells[row][subcol]` when in bounds.
pub fn set_dataset_cell(data_sets: &mut [DataSetColumn], col: usize, row: usize, subcol: usize, cell: Cell) {
    if let Some(slot) = data_sets.get_mut(col).and_then(|ds| ds.cells.get_mut(row)).and_then(|r| r.get_mut(subcol)) {
        *slot = cell;
    }
}

/// Write `cell` into `xy.x_cells[row][subcol]` when in bounds.
pub fn set_x_cell(xy: &mut XyTable, row: usize, subcol: usize, cell: Cell) {
    if let Some(slot) = xy.x_cells.get_mut(row).and_then(|r| r.get_mut(subcol)) {
        *slot = cell;
    }
}

/// Iterative three-color DFS cycle extractor over a directed adjacency list `adj`.
/// Returns the first closed cycle `[v_0, v_1, ..., v_0]` reachable from `candidates`, or `None`.
#[must_use]
pub fn find_directed_cycle(num_nodes: usize, adj: &[Vec<usize>], candidates: &[usize]) -> Option<Vec<usize>> {
    let mut state = vec![0_u8; num_nodes];
    let mut path = Vec::new();
    let mut frames: Vec<(usize, usize)> = Vec::new();
    for &start in candidates {
        if state.get(start).copied() != Some(0) {
            continue;
        }
        path.clear();
        frames.clear();
        if let Some(slot) = state.get_mut(start) {
            *slot = 1;
        }
        path.push(start);
        frames.push((start, 0));

        while let Some((node, edge_idx)) = frames.last_mut() {
            let cur = *node;
            let next_idx = *edge_idx;
            if let Some(&next) = adj.get(cur).and_then(|edges| edges.get(next_idx)) {
                *edge_idx += 1;
                match state.get(next).copied() {
                    Some(1) => {
                        let pos = path.iter().position(|&x| x == next).unwrap_or(0);
                        let mut cycle = path.get(pos..).unwrap_or_default().to_vec();
                        cycle.push(next);
                        return Some(cycle);
                    }
                    Some(0) => {
                        if let Some(slot) = state.get_mut(next) {
                            *slot = 1;
                        }
                        path.push(next);
                        frames.push((next, 0));
                    }
                    _ => {}
                }
            } else {
                let _ = frames.pop();
                let _ = path.pop();
                if let Some(slot) = state.get_mut(cur) {
                    *slot = 2;
                }
            }
        }
    }
    None
}

/// Resolve active dataset column indices from `ctx_selected` (if non-empty), else `analysis_selected`,
/// defaulting to all `0..total_cols`.
pub fn resolve_selected_columns(total_cols: usize, ctx_selected: &[usize], analysis_selected: &[usize]) -> Result<Vec<usize>, TransformError> {
    let chosen = if !ctx_selected.is_empty() { ctx_selected } else { analysis_selected };
    if chosen.is_empty() {
        return Ok((0..total_cols).collect());
    }
    let mut out = Vec::with_capacity(chosen.len().min(total_cols));
    for &idx in chosen {
        if idx >= total_cols {
            return Err(TransformError::InvalidSpec { message: format!("selected dataset index {idx} exceeds column count {total_cols}") });
        }
        if !out.contains(&idx) {
            out.push(idx);
        }
    }
    Ok(out)
}

/// Build `row_count` display labels using `row_titles` where non-empty and `"Row <n>"` otherwise.
#[must_use]
pub fn fallback_row_labels(row_titles: &[String], row_count: usize) -> Vec<String> {
    (0..row_count)
        .map(|r| {
            let t = row_titles.get(r).map(String::as_str).unwrap_or("").trim();
            if t.is_empty() { format!("Row {}", r + 1) } else { t.to_owned() }
        })
        .collect()
}

/// Build a single-column summary [`ResultTab`] with bounded warning footnotes.
#[must_use]
pub fn build_summary_tab(title: &str, entries: Vec<(&str, ResultCell)>, mut footnotes: Vec<String>) -> ResultTab {
    let mut row_labels = Vec::with_capacity(entries.len());
    let mut rows = Vec::with_capacity(entries.len());
    for (label, cell) in entries {
        row_labels.push(label.to_owned());
        rows.push(vec![cell]);
    }
    cap_warning_lines(&mut footnotes);
    ResultTab {
        id: String::from("summary"),
        title: title.to_owned(),
        kind: ResultTabKind::MainSummary,
        column_headers: vec![String::from("Value")],
        row_labels,
        rows,
        footnotes,
    }
}

/// Swap upper/lower error-bound subcells (`1` <-> `2`) in a row slice when at least 3 subcolumns exist.
pub fn swap_error_bound_cells(row_cells: &mut [Cell]) -> bool {
    if row_cells.len() >= 3 {
        row_cells.swap(1, 2);
        true
    } else {
        false
    }
}

/// Concatenate `base` and `suffix` within `max_bytes` UTF-8 boundaries, keeping `suffix` intact when possible.
#[must_use]
pub fn bounded_suffixed_str(base: &str, suffix: &str, max_bytes: usize) -> String {
    if base.len().saturating_add(suffix.len()) <= max_bytes {
        return format!("{base}{suffix}");
    }
    if suffix.len() >= max_bytes {
        let mut out = String::with_capacity(max_bytes);
        for ch in suffix.chars() {
            if out.len() + ch.len_utf8() > max_bytes {
                break;
            }
            out.push(ch);
        }
        return out;
    }
    let prefix_budget = max_bytes - suffix.len();
    let mut out = String::with_capacity(max_bytes);
    for ch in base.chars() {
        if out.len() + ch.len_utf8() > prefix_budget {
            break;
        }
        out.push(ch);
    }
    out.push_str(suffix);
    out
}

/// Freeze `VariableSource::Calculated` columns into static `VariableSource::Entered` columns on derived `MultipleVariables` sheets.
pub fn snapshot_calculated_variables(arch: &mut TableArchetype) {
    if let TableArchetype::MultipleVariables(mv) = arch {
        for var in &mut mv.variables {
            if matches!(var.source, VariableSource::Calculated { .. }) || var.role == VariableRole::Calculated {
                var.source = VariableSource::Entered;
                var.role = VariableRole::Continuous;
                var.role_inferred = true;
                var.refresh_inferred_role();
            }
        }
    }
}

/// Validate that every active numeric slice cell in a [`PartsOfWholeTable`] is `>= 0.0`.
pub fn validate_parts_of_whole_non_negative(table: &PartsOfWholeTable) -> Result<(), TransformError> {
    for (col, ds) in table.data_sets.iter().enumerate() {
        for (row, subs) in ds.cells.iter().enumerate() {
            if let Some(val) = subs.first().and_then(Cell::active_number)
                && val < 0.0
            {
                return Err(TransformError::Doc(DocError::InvalidCellValue {
                    archetype: TableKind::PartsOfWhole,
                    row,
                    col,
                    reason: "parts-of-whole slice values must be >= 0",
                }));
            }
        }
    }
    Ok(())
}

/// Return the raw dataset/variable/cohort/group title at column `idx`, if present.
#[must_use]
pub fn column_title_at(arch: &TableArchetype, idx: usize) -> Option<&str> {
    match arch {
        TableArchetype::Xy(t) => t.data_sets.get(idx).map(|d| d.title.as_str()),
        TableArchetype::Column(t) => t.data_sets.get(idx).map(|d| d.title.as_str()),
        TableArchetype::Grouped(t) => t.data_sets.get(idx).map(|d| d.title.as_str()),
        TableArchetype::Contingency(t) => t.data_sets.get(idx).map(|d| d.title.as_str()),
        TableArchetype::Survival(t) => t.cohorts.get(idx).map(|d| d.title.as_str()),
        TableArchetype::PartsOfWhole(t) => t.data_sets.get(idx).map(|d| d.title.as_str()),
        TableArchetype::MultipleVariables(t) => t.variables.get(idx).map(|v| v.title.as_str()),
        TableArchetype::Nested(t) => t.groups.get(idx).map(|g| g.title.as_str()),
    }
}

/// Return a non-empty column title for `col`, falling back to [`default_column_label`].
#[must_use]
pub fn column_display_title(arch: &TableArchetype, col: usize) -> String {
    column_title_at(arch, col).map(str::trim).filter(|s| !s.is_empty()).map_or_else(|| default_column_label(col), str::to_owned)
}

/// Format a 1-based cell warning line for `row`, `col_title`, and `detail`.
#[must_use]
pub fn format_cell_warning(row: usize, col_title: &str, detail: &str) -> String {
    format!("row {} of \"{col_title}\": {detail}", row + 1)
}

const MAX_VERBATIM_WARNINGS_PER_GROUP: usize = 8;
const MAX_SAMPLE_ROWS_PER_GROUP: usize = 5;
/// Maximum footnote lines retained in a transform summary tab.
pub const MAX_SUMMARY_FOOTNOTES: usize = 64;

fn cap_warning_lines(lines: &mut Vec<String>) {
    if lines.len() > MAX_SUMMARY_FOOTNOTES {
        let keep = MAX_SUMMARY_FOOTNOTES.saturating_sub(1);
        let omitted = lines.len().saturating_sub(keep);
        lines.truncate(keep);
        lines.push(format!("... and {omitted} more warning(s) omitted"));
    }
}

struct CellWarningGroup {
    col_title: String,
    reason: &'static str,
    count: usize,
    first_rows: Vec<usize>,
}

/// Bounded, order-preserving accumulator for transform cell warnings (`CB-1228`).
///
/// Small warning bursts (`<= 8` per `(column, reason)` and `<= 64` total) are emitted verbatim
/// with exact per-row messages. Larger bursts collapse per `(column, reason)` into one summary
/// line listing the count and first 5 row numbers, avoiding `O(cells)` formatting and layout cost.
#[derive(Default)]
pub struct WarningAggregator {
    groups: Vec<CellWarningGroup>,
    group_index: HashMap<(String, &'static str), usize>,
    last_group: Option<usize>,
    verbatim_in_order: Vec<String>,
    total_cell_warnings: usize,
    aggregated: bool,
}

impl WarningAggregator {
    /// Record a per-cell warning under `(col_title, reason)` and format `detail_fn` while verbatim mode is active.
    pub fn push_cell(&mut self, row: usize, col_title: &str, reason: &'static str, detail_fn: impl FnOnce() -> String) {
        let group_idx = if let Some(idx) = self.last_group
            && let Some(g) = self.groups.get(idx)
            && g.reason == reason
            && g.col_title == col_title
        {
            idx
        } else if let Some(&idx) = self.group_index.get(&(col_title.to_owned(), reason)) {
            self.last_group = Some(idx);
            idx
        } else {
            let idx = self.groups.len();
            self.groups.push(CellWarningGroup {
                col_title: col_title.to_owned(),
                reason,
                count: 0,
                first_rows: Vec::with_capacity(MAX_SAMPLE_ROWS_PER_GROUP),
            });
            self.group_index.insert((col_title.to_owned(), reason), idx);
            self.last_group = Some(idx);
            idx
        };

        self.total_cell_warnings = self.total_cell_warnings.saturating_add(1);
        let mut group_count = 0_usize;
        if let Some(group) = self.groups.get_mut(group_idx) {
            group.count = group.count.saturating_add(1);
            group_count = group.count;
            let row_one_based = row.saturating_add(1);
            if group.first_rows.len() < MAX_SAMPLE_ROWS_PER_GROUP && group.first_rows.last().copied() != Some(row_one_based) {
                group.first_rows.push(row_one_based);
            }
        }

        if !self.aggregated {
            if group_count > MAX_VERBATIM_WARNINGS_PER_GROUP || self.total_cell_warnings > MAX_SUMMARY_FOOTNOTES {
                self.aggregated = true;
                self.verbatim_in_order.clear();
            } else {
                let detail = detail_fn();
                self.verbatim_in_order.push(format_cell_warning(row, col_title, &detail));
            }
        }
    }

    /// Consume this accumulator and return the bounded warning lines.
    #[must_use]
    pub fn into_warnings(self) -> Vec<String> {
        let mut out = if !self.aggregated {
            self.verbatim_in_order
        } else {
            let mut lines = Vec::with_capacity(self.groups.len().min(MAX_SUMMARY_FOOTNOTES));
            for group in self.groups {
                if group.count == 1
                    && let Some(&r) = group.first_rows.first()
                {
                    lines.push(format!("row {r} of \"{}\": {}", group.col_title, group.reason));
                } else {
                    let rows_str = group.first_rows.iter().map(usize::to_string).collect::<Vec<_>>().join(", ");
                    let ellipsis = if group.count > group.first_rows.len() { ", ..." } else { "" };
                    lines.push(format!("\"{}\": {} cells {} (rows {rows_str}{ellipsis})", group.col_title, group.count, group.reason));
                }
            }
            lines
        };
        cap_warning_lines(&mut out);
        out
    }
}

#[cfg(test)]
mod guard_tests {
    use curvebook_doc::error::MAX_SHEET_ID_BYTES;
    use curvebook_doc::{CellCoord, CellExclusionNote, ColumnDesignHint, ColumnTable, DataSheet, MAX_TITLE_BYTES, TableArchetype};

    use super::{TransformContext, bounded_suffixed_str, remap_swapped_error_coords, remap_swapped_error_coords_batch, validate_title_slice};
    use crate::error::TransformError;

    fn excl_note(row: usize, col: usize, sub: usize, tag: &str, note: &str) -> CellExclusionNote {
        CellExclusionNote { coord: CellCoord::new(row, col, sub), reason_tag: tag.to_owned(), note: note.to_owned(), timestamp_utc: String::new() }
    }

    #[test]
    fn validate_title_slice_rejects_oversized_title() {
        let ok = vec![String::from("Group A"), String::from("Group B")];
        assert!(validate_title_slice(&ok).is_ok());

        let bad = vec![String::from("Group A"), "T".repeat(MAX_TITLE_BYTES + 1)];
        assert!(matches!(validate_title_slice(&bad), Err(TransformError::Doc(_))));
    }

    #[test]
    fn aud04_38_batched_remap_swapped_error_notes_handles_large_tables() {
        let n = 10_000_usize;
        let mut notes: Vec<_> = (0..n).map(|r| excl_note(r, r % 2, if r % 3 == 0 { 1 } else { 2 }, "qc", "note")).collect();
        let swapped: Vec<(usize, usize)> = (0..n).step_by(2).map(|r| (r, r % 2)).collect();
        remap_swapped_error_coords_batch(&mut notes, &swapped);
        assert!(notes.len() == n && notes.windows(2).all(|w| w[0].coord <= w[1].coord));
        for note in &notes {
            let orig_sub = if note.coord.row % 3 == 0 { 1 } else { 2 };
            assert_eq!(note.coord.subcol, if note.coord.row % 2 == 0 { 3 - orig_sub } else { orig_sub });
        }
        let mut single = vec![excl_note(4, 0, 1, "qc", "n")];
        remap_swapped_error_coords(&mut single, &[4], 0);
        assert_eq!(single[0].coord, CellCoord::new(4, 0, 2));
    }

    #[test]
    fn aud04_45_derived_ids_bounds_auto_suffixes_preserving_utf8() {
        let long_title = "µ".repeat(MAX_TITLE_BYTES / 2);
        assert_eq!(long_title.len(), MAX_TITLE_BYTES);
        let sheet = DataSheet::new(
            "s".repeat(MAX_SHEET_ID_BYTES),
            long_title,
            TableArchetype::Column(ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, 1).unwrap()),
        )
        .unwrap();
        let (id, title) = TransformContext::default().derived_ids(&sheet, "normalize", "Normalized");
        assert!(id.len() <= MAX_SHEET_ID_BYTES && id.ends_with("-normalize"));
        assert!(title.len() <= MAX_TITLE_BYTES && title.ends_with(" (Normalized)"));
        let tiny = bounded_suffixed_str("abc", "µµµ", 3);
        assert!(tiny.len() <= 3 && tiny == "µ");
    }
}
