//! Shared crate-internal cell, UTF-8 title, coordinate remapping, cancellation, and
//! `MultipleVariablesTable` helpers used across `crates/transform`.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};

use curvebook_doc::{
    Cell, CellCoord, CellExclusionNote, ColumnDesignHint, ColumnTable, DataSetColumn, GroupedTable, MAX_TITLE_BYTES, MultipleVariablesTable,
    PlateCellOrigin, ReplicateStacking, SubcolumnMode, TableArchetype, XyTable, truncate_utf8_to_bytes, validate_title,
};
use curvebook_math::normalize_zero;

use crate::error::TransformError;

pub(crate) fn check_cancelled(cancelled: Option<&AtomicBool>) -> Result<(), TransformError> {
    if cancelled.is_some_and(|flag| flag.load(Ordering::Relaxed)) {
        return Err(TransformError::Cancelled);
    }
    Ok(())
}

pub(crate) fn set_mv_cell(mv: &mut MultipleVariablesTable, col: usize, row: usize, cell: Cell) {
    if let Some(slot) = mv.variables.get_mut(col).and_then(|v| v.cells.get_mut(row)) {
        *slot = cell;
    }
}

/// Configuration for [`clone_analyzable_shell`], preserving table-level metadata across derived
/// analyzable sheets (`fraction_of_total`, `row_stats`).
pub(crate) struct AnalyzableShellSpec {
    pub n_cols: usize,
    pub n_rows: usize,
    pub xy_sub_mode: SubcolumnMode,
    pub grouped_sub_mode: SubcolumnMode,
    pub column_target: Option<(ColumnDesignHint, SubcolumnMode, usize)>,
}

/// Clone the structural shell and metadata of an `Xy`, `Grouped`, or `Column` table archetype
/// with freshly allocated dataset columns ready for population. Returns `Ok(None)` when the
/// source archetype is not one of those targets (or `column_target` is `None` for a `Column` table).
pub(crate) fn clone_analyzable_shell(source: &TableArchetype, spec: AnalyzableShellSpec) -> Result<Option<TableArchetype>, TransformError> {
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

/// Crate-internal abstraction over sheet metadata records keyed by [`CellCoord`]
/// ([`CellExclusionNote`] and [`PlateCellOrigin`]).
pub(crate) trait HasCellCoord: Clone {
    const DEDUP_BY_COORD: bool;
    fn coord(&self) -> CellCoord;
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

pub(crate) fn remap_rows<T: HasCellCoord>(items: &[T], selected_rows: &[usize]) -> Vec<T> {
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

pub(crate) fn remap_swapped_error_coords_batch<T: HasCellCoord>(items: &mut [T], swapped: &[(usize, usize)]) {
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

pub(crate) fn remap_transposed_coords<T: HasCellCoord>(items: &[T], arch: &TableArchetype) -> Vec<T> {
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

pub(crate) fn collect_tracked_source_coords(exclusion_notes: &[CellExclusionNote], plate_well_origins: &[PlateCellOrigin]) -> HashSet<CellCoord> {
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

pub(crate) fn remap_via_coord_map<T: HasCellCoord>(items: &[T], coord_map: &BTreeMap<CellCoord, CellCoord>) -> Vec<T> {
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

pub(crate) fn remap_selected_column_coords<T: HasCellCoord>(items: &[T], selected_cols: &[usize], primary_only: bool) -> Vec<T> {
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

pub(crate) fn mv_row_count(mv: &MultipleVariablesTable) -> usize {
    mv.variables.iter().map(|v| v.cells.len()).max().unwrap_or(mv.row_titles.len()).max(mv.row_titles.len())
}

pub(crate) fn is_occupied(cell: &Cell) -> bool {
    !cell.is_empty() || cell.excluded
}

pub(crate) fn count_mv_row_occupied(mv: &MultipleVariablesTable, cols: impl IntoIterator<Item = usize>, row: usize) -> usize {
    cols.into_iter().filter(|&c| mv.variables.get(c).and_then(|v| v.cells.get(row)).is_some_and(is_occupied)).count()
}

pub(crate) fn mv_cell_level_token(cell: Option<&Cell>) -> Option<String> {
    cell?.categorical_token().map(std::borrow::Cow::into_owned)
}

pub(crate) fn bounded_prefixed_title(prefix: &str, body: &str, max_bytes: usize) -> String {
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

pub(crate) fn non_empty_or(text: &str, fallback: &str) -> String {
    let trimmed = text.trim();
    if trimmed.is_empty() { fallback.to_owned() } else { truncate_utf8_to_bytes(trimmed, MAX_TITLE_BYTES).to_owned() }
}

pub(crate) fn validate_title_slice(titles: &[String]) -> Result<(), TransformError> {
    for t in titles {
        validate_title(t)?;
    }
    Ok(())
}

pub(crate) fn parse_numeric_row_spacing(levels: &[String]) -> Option<Vec<Option<f64>>> {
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

pub(crate) fn set_dataset_cell(data_sets: &mut [DataSetColumn], col: usize, row: usize, subcol: usize, cell: Cell) {
    if let Some(slot) = data_sets.get_mut(col).and_then(|ds| ds.cells.get_mut(row)).and_then(|r| r.get_mut(subcol)) {
        *slot = cell;
    }
}

pub(crate) fn set_x_cell(xy: &mut XyTable, row: usize, subcol: usize, cell: Cell) {
    if let Some(slot) = xy.x_cells.get_mut(row).and_then(|r| r.get_mut(subcol)) {
        *slot = cell;
    }
}

/// Iterative three-color DFS cycle extractor over a directed adjacency list `adj`.
/// Returns the first closed cycle `[v_0, v_1, ..., v_0]` reachable from `candidates`, or `None`.
pub(crate) fn find_directed_cycle(num_nodes: usize, adj: &[Vec<usize>], candidates: &[usize]) -> Option<Vec<usize>> {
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

#[cfg(test)]
mod guard_tests {
    use curvebook_doc::MAX_TITLE_BYTES;

    use super::validate_title_slice;
    use crate::error::TransformError;

    #[test]
    fn validate_title_slice_rejects_oversized_title() {
        let ok = vec![String::from("Group A"), String::from("Group B")];
        assert!(validate_title_slice(&ok).is_ok());

        let bad = vec![String::from("Group A"), "T".repeat(MAX_TITLE_BYTES + 1)];
        assert!(matches!(validate_title_slice(&bad), Err(TransformError::Doc(_))));
    }
}
