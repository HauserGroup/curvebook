//! Shared table-archetype, info-sheet, and tabular import pipelines for `.pzfx`, `.prism`,
//! CSV/TSV, and `.xlsx` importers.

use std::collections::HashMap;

use curvebook_doc::{
    Cell, ColumnDesignHint, ColumnEqualsFilter, ColumnTable, ConstantValue, ContingencyTable, DataSetColumn, DataSheet, FloatingNote, GroupedTable,
    InfoConstant, InfoSheet, MultipleVariablesTable, NestedGroupColumn, NestedTable, PartsOfWholeTable, SheetId, SubcolumnMode, SurvivalTable,
    TableArchetype, TableKind, VariableRole, XColumnMode, XyTable, default_column_label, validate_data_sets, validate_rows, validate_subcolumns,
};
use curvebook_palette::Rgba8;

use crate::csv::detect_xy_x_subcolumn_header;
use crate::error::{FormatError, ImportWarning, ImportWarningKind};
use crate::preamble::{build_preamble_info_sheet, extract_preamble_info};

/// Format-agnostic normalized data-set column fed into [`build_table_archetype_from_normalized`].
#[derive(Debug, Default)]
pub struct NormalizedDatasetColumn {
    /// Column title override; `None` retains the archetype's generated default column label.
    pub title: Option<String>,
    pub display_decimals: Option<u8>,
    /// Optional explicit subcolumn titles (used by `.prism` or pre-resolved tables).
    pub subcolumn_titles: Option<Vec<String>>,
    /// Subcolumn-major cell arrays: `subcolumns[subcol_idx][row_idx]`.
    pub subcolumns: Vec<Vec<Cell>>,
    /// Optional explicit `MultipleVariables` role override.
    pub mv_role: Option<VariableRole>,
    /// When `true`, `mv_role` is applied via `VariableColumn::lock_role`; when `false`,
    /// `refresh_inferred_role()` runs first and `mv_role` sets `var.role` without locking.
    pub mv_role_locked: bool,
    /// Optional per-group subcolumn/unit count for ragged `Nested` tables (e.g. `.pzfx`).
    pub nested_units: Option<usize>,
}

/// Format-agnostic normalized table payload fed into [`build_table_archetype_from_normalized`].
#[derive(Debug)]
pub struct NormalizedTableInput {
    pub kind: TableKind,
    pub subcolumn_mode: SubcolumnMode,
    pub row_count: usize,
    pub x_mode: XColumnMode,
    /// Optional X / survival-time column title override (`None` keeps the archetype default).
    pub x_title: Option<String>,
    pub x_display_decimals: Option<u8>,
    pub x_subcolumn_titles: Vec<String>,
    /// Subcolumn-major X cells (`x_subcolumns[subcol_idx][row_idx]`). For `Survival`, subcolumn 0 holds times.
    pub x_subcolumns: Vec<Vec<Cell>>,
    pub row_titles: Vec<String>,
    pub row_titles_expanded: bool,
    pub row_factor_title: Option<String>,
    pub datasets: Vec<NormalizedDatasetColumn>,
}

/// Build any [`TableArchetype`] from a [`NormalizedTableInput`].
///
/// Format-specific front ends (`.pzfx` XML and `.prism` JSON/CSV) normalize their source columns
/// into [`NormalizedTableInput`] and delegate archetype construction here.
pub fn build_table_archetype_from_normalized(input: NormalizedTableInput) -> Result<TableArchetype, FormatError> {
    let ds_count = input.datasets.len();
    let row_count = input.row_count;

    match input.kind {
        TableKind::Xy => {
            let mut xy = XyTable::new_with_x_mode(input.x_mode, input.subcolumn_mode, ds_count, row_count)?;
            if let Some(x_title) = input.x_title {
                xy.x_title = x_title;
            }
            xy.x_display_decimals = input.x_display_decimals;
            xy.x_subcolumn_titles = input.x_subcolumn_titles;
            xy.row_titles = input.row_titles;
            xy.row_titles_expanded = input.row_titles_expanded;
            let expected_x_subs = xy.x_mode.subcolumn_count();
            for (s, sub_cells) in input.x_subcolumns.into_iter().take(expected_x_subs).enumerate() {
                for (r, cell) in sub_cells.into_iter().enumerate() {
                    if let Some(slot) = xy.x_cells.get_mut(r).and_then(|row| row.get_mut(s)) {
                        *slot = cell;
                    }
                }
            }
            fill_normalized_datasets(&mut xy.data_sets, input.datasets);
            Ok(TableArchetype::Xy(xy))
        }
        TableKind::Column => {
            let hint =
                if input.subcolumn_mode.is_pre_summarized() { ColumnDesignHint::PrecomputedError } else { ColumnDesignHint::UnpairedReplicates };
            let mut col = ColumnTable::new_with_subcolumns(hint, input.subcolumn_mode, ds_count, row_count)?;
            col.row_titles = input.row_titles;
            col.row_titles_expanded = input.row_titles_expanded;
            fill_normalized_datasets(&mut col.data_sets, input.datasets);
            Ok(TableArchetype::Column(col))
        }
        TableKind::Grouped => {
            let mut grp = GroupedTable::new(input.subcolumn_mode, ds_count, row_count)?;
            if let Some(rf) = input.row_factor_title {
                grp.row_factor_title = rf;
            }
            grp.row_titles = input.row_titles;
            fill_normalized_datasets(&mut grp.data_sets, input.datasets);
            Ok(TableArchetype::Grouped(grp))
        }
        TableKind::Contingency => {
            let mut cont = ContingencyTable::new(ds_count, row_count)?;
            if let Some(rf) = input.row_factor_title {
                cont.row_factor_title = rf;
            }
            cont.row_titles = input.row_titles;
            fill_normalized_datasets(&mut cont.data_sets, input.datasets);
            Ok(TableArchetype::Contingency(cont))
        }
        TableKind::Survival => {
            let mut surv = SurvivalTable::new(ds_count, row_count)?;
            if let Some(time_title) = input.x_title {
                surv.time_title = time_title;
            }
            surv.row_titles = input.row_titles;
            surv.row_titles_expanded = input.row_titles_expanded;
            if let Some(first_x) = input.x_subcolumns.into_iter().next() {
                for (r, cell) in first_x.into_iter().enumerate() {
                    if let Some(slot) = surv.times.get_mut(r) {
                        *slot = cell;
                    }
                }
            }
            fill_normalized_datasets(&mut surv.cohorts, input.datasets);
            Ok(TableArchetype::Survival(surv))
        }
        TableKind::PartsOfWhole => {
            let mut pow = PartsOfWholeTable::new(ds_count, row_count)?;
            let mut slice_labels = input.row_titles;
            slice_labels.resize(row_count, String::new());
            pow.slice_labels = slice_labels;
            fill_normalized_datasets(&mut pow.data_sets, input.datasets);
            Ok(TableArchetype::PartsOfWhole(pow))
        }
        TableKind::MultipleVariables => {
            let mut mv = MultipleVariablesTable::new(ds_count, row_count)?;
            mv.row_titles = input.row_titles;
            mv.row_titles_expanded = input.row_titles_expanded;
            for (c_idx, col) in input.datasets.into_iter().enumerate() {
                let Some(var) = mv.variables.get_mut(c_idx) else {
                    continue;
                };
                if let Some(title) = col.title {
                    var.title = title;
                }
                var.display_decimals = col.display_decimals;
                if let Some(first_sub) = col.subcolumns.into_iter().next() {
                    for (r, cell) in first_sub.into_iter().enumerate() {
                        if let Some(slot) = var.cells.get_mut(r) {
                            *slot = cell;
                        }
                    }
                }
                if col.mv_role_locked {
                    if let Some(explicit_role) = col.mv_role {
                        var.lock_role(explicit_role);
                    } else {
                        var.refresh_inferred_role();
                    }
                } else {
                    var.refresh_inferred_role();
                    if let Some(explicit_role) = col.mv_role {
                        var.role = explicit_role;
                    }
                }
            }
            Ok(TableArchetype::MultipleVariables(mv))
        }
        TableKind::Nested => {
            let default_units = input.subcolumn_mode.subcolumn_count().max(1);
            let max_units = input.datasets.iter().map(|col| col.nested_units.unwrap_or(default_units).max(1)).max().unwrap_or(1).max(1);
            validate_subcolumns(max_units)?;
            let mut nested = NestedTable::new(ds_count, 1, 0)?;
            nested.row_titles = input.row_titles;
            nested.row_titles_expanded = input.row_titles_expanded;
            for (g_idx, col) in input.datasets.into_iter().enumerate() {
                let units = col.nested_units.unwrap_or(default_units).max(1);
                let default_title = nested.groups.get(g_idx).map(|g| g.title.clone()).unwrap_or_default();
                let title = col.title.unwrap_or(default_title);
                let mut grp = NestedGroupColumn::new(title, units, row_count)?;
                if let Some(sub_titles) = col.subcolumn_titles {
                    grp.subcolumn_titles = sub_titles;
                }
                for (s, sub_cells) in col.subcolumns.into_iter().take(units).enumerate() {
                    for (r, cell) in sub_cells.into_iter().enumerate() {
                        if let Some(slot) = grp.cells.get_mut(r).and_then(|row| row.get_mut(s)) {
                            *slot = cell;
                        }
                    }
                }
                if let Some(slot) = nested.groups.get_mut(g_idx) {
                    *slot = grp;
                }
            }
            Ok(TableArchetype::Nested(nested))
        }
    }
}

fn fill_normalized_datasets(target: &mut [DataSetColumn], datasets: Vec<NormalizedDatasetColumn>) {
    for (c_idx, col) in datasets.into_iter().enumerate() {
        let Some(ds) = target.get_mut(c_idx) else {
            continue;
        };
        if let Some(title) = col.title {
            ds.title = title;
        }
        ds.display_decimals = col.display_decimals;
        if let Some(sub_titles) = col.subcolumn_titles {
            ds.subcolumn_titles = sub_titles;
        }
        let allowed_subs = ds.subcolumn_count();
        for (s, sub_cells) in col.subcolumns.into_iter().take(allowed_subs).enumerate() {
            for (r, cell) in sub_cells.into_iter().enumerate() {
                if let Some(slot) = ds.cell_mut(r, s) {
                    *slot = cell;
                }
            }
        }
    }
}

/// Format-agnostic normalized info-sheet payload fed into [`build_info_sheet`].
#[derive(Debug)]
pub struct NormalizedInfoSheetInput {
    pub id: SheetId,
    pub title: String,
    pub color_tag: Option<Rgba8>,
    pub constants: Vec<(String, ConstantValue, Option<String>)>,
    pub notes_markdown: Option<String>,
    pub floating_notes: Vec<FloatingNote>,
}

/// Build an [`InfoSheet`] from normalized constants, notes, floating notes, and color tag.
pub fn build_info_sheet(input: NormalizedInfoSheetInput) -> Result<InfoSheet, FormatError> {
    let mut sheet = InfoSheet::new_preseeded(input.id, input.title)?;
    sheet.constants.clear();
    sheet.color_tag = input.color_tag;
    for (name, value, units) in input.constants {
        sheet.constants.push(InfoConstant::new(name, value, units)?);
    }
    if let Some(notes) = input.notes_markdown {
        sheet.notes_markdown = notes;
    }
    sheet.floating_notes = input.floating_notes;
    Ok(sheet)
}

/// Link an [`InfoSheet`] and [`DataSheet`] bidirectionally without duplicating `linked_data_sheets`
/// entries. When `overwrite_existing_data_link` is `false`, an existing `data_sheet.info_sheet_id`
/// is preserved.
pub fn link_info_to_data_sheet(info_sheet: &mut InfoSheet, data_sheet: &mut DataSheet, overwrite_existing_data_link: bool) {
    if !info_sheet.linked_data_sheets.contains(&data_sheet.id) {
        info_sheet.linked_data_sheets.push(data_sheet.id.clone());
    }
    if overwrite_existing_data_link || data_sheet.info_sheet_id.is_none() {
        data_sheet.info_sheet_id = Some(info_sheet.id.clone());
    }
}

// ---------------------------------------------------------------------------
// Shared tabular (CSV/TSV + XLSX) preamble, split/filter, and 8-archetype
// grid assembly pipeline (`CB-798`).
// ---------------------------------------------------------------------------

/// Extract key/value preamble metadata from skipped rows and build an [`InfoSheet`] when non-empty.
pub fn build_preamble_info_if_present(
    skipped_rows: &[Vec<String>],
    decimal_separator: char,
    make_id: impl FnOnce() -> SheetId,
    make_title: impl FnOnce() -> String,
) -> Result<Option<InfoSheet>, FormatError> {
    let preamble = extract_preamble_info(skipped_rows, decimal_separator);
    if preamble.is_empty() {
        return Ok(None);
    }
    build_preamble_info_sheet(make_id(), make_title(), &preamble, Vec::new())
}

/// One labeled block produced by [`split_tabular_rows_by_column`].
pub struct TabularSplitBlock<R> {
    pub label: String,
    pub rows: Vec<R>,
}

/// Column-splitting configuration for [`split_tabular_rows_by_column`].
#[derive(Debug, Clone, Copy)]
pub struct TabularSplitSpec<'a> {
    pub disc_col: usize,
    pub raw_disc_col: usize,
    pub total_cols: usize,
    pub step: usize,
    pub source_label: &'a str,
    pub context_desc: &'a str,
}

/// Partition `rows` into ordered blocks keyed by `spec.disc_col`, removing `spec.disc_col` from both
/// `headers` and each kept row, skipping all-empty rows, warning on unlabeled non-empty rows,
/// and decimating each block by `spec.step`.
pub fn split_tabular_rows_by_column<H, R>(
    mut headers: Vec<H>,
    rows: Vec<R>,
    spec: &TabularSplitSpec<'_>,
    warnings: &mut Vec<ImportWarning>,
    mut cell_label: impl FnMut(&R, usize) -> String,
    mut row_is_empty: impl FnMut(&R) -> bool,
    mut remove_col: impl FnMut(&mut R, usize),
) -> Result<(Vec<H>, Vec<TabularSplitBlock<R>>), FormatError> {
    let TabularSplitSpec { disc_col, raw_disc_col, total_cols, step, source_label, context_desc } = *spec;
    if disc_col >= total_cols {
        return Err(FormatError::InvalidPipeline {
            reason: format!("`split_by_column` index {raw_disc_col} is out of bounds for {total_cols}-column {context_desc}"),
        });
    }
    let mut block_order: Vec<String> = Vec::new();
    let mut block_map: HashMap<String, Vec<R>> = HashMap::new();
    let mut unlabeled = 0_usize;
    for mut row in rows {
        if row_is_empty(&row) {
            continue;
        }
        let key = cell_label(&row, disc_col);
        if key.is_empty() {
            unlabeled = unlabeled.saturating_add(1);
            continue;
        }
        remove_col(&mut row, disc_col);
        if !block_map.contains_key(&key) {
            block_order.push(key.clone());
        }
        block_map.entry(key).or_default().push(row);
    }
    if unlabeled > 0 {
        warnings.push(ImportWarning::new(
            ImportWarningKind::IgnoredSection,
            source_label,
            format!("skipped {unlabeled} non-empty row(s) with an empty value in `split_by_column` {raw_disc_col}"),
        ));
    }
    if block_order.is_empty() {
        return Err(FormatError::InvalidPipeline {
            reason: format!("`split_by_column` {raw_disc_col} produced no non-empty blocks in {context_desc}"),
        });
    }
    let _ = headers.try_remove(disc_col);
    let blocks = block_order
        .into_iter()
        .map(|label| {
            let block_rows = block_map.remove(&label).unwrap_or_default().into_iter().step_by(step).collect();
            TabularSplitBlock { label, rows: block_rows }
        })
        .collect();
    Ok((headers, blocks))
}

/// Row-matching configuration for [`filter_tabular_rows_by_match`].
#[derive(Debug, Clone, Copy)]
pub struct TabularMatchFilterSpec<'a> {
    pub filter: &'a ColumnEqualsFilter,
    pub rel_col: usize,
    pub total_cols: usize,
    pub step: usize,
    pub context_desc: &'a str,
}

/// Filter `rows` to those whose `spec.rel_col` label equals `spec.filter.equals.trim()`, optionally
/// dropping `spec.rel_col` from both `headers` and each kept row, and decimating the result by `spec.step`.
pub fn filter_tabular_rows_by_match<H, R>(
    mut headers: Vec<H>,
    rows: Vec<R>,
    spec: &TabularMatchFilterSpec<'_>,
    mut cell_label: impl FnMut(&R, usize) -> String,
    mut remove_col: impl FnMut(&mut R, usize),
) -> Result<(Vec<H>, Vec<R>, usize), FormatError> {
    let TabularMatchFilterSpec { filter: rm, rel_col, total_cols, step, context_desc } = *spec;
    if rel_col >= total_cols {
        return Err(FormatError::InvalidPipeline {
            reason: format!("`row_match.column` index {} is out of bounds for {total_cols}-column {context_desc}", rm.column),
        });
    }
    let needle = rm.equals.trim();
    let mut kept = Vec::new();
    for mut row in rows {
        if cell_label(&row, rel_col) != needle {
            continue;
        }
        if rm.drop_column {
            remove_col(&mut row, rel_col);
        }
        kept.push(row);
    }
    let decimated: Vec<R> = kept.into_iter().step_by(step).collect();
    let cols_out = if rm.drop_column {
        let _ = headers.try_remove(rel_col);
        total_cols.saturating_sub(1)
    } else {
        total_cols
    };
    Ok((headers, decimated, cols_out))
}

/// Format-neutral adapter over a rectangular tabular grid (CSV/TSV parsed fields or XLSX cells)
/// consumed by [`assemble_tabular_datasheet`].
pub trait TabularGridSource {
    fn row_count(&self) -> usize;
    fn raw_col_count(&self) -> usize;
    fn header_raw(&self, col: usize) -> Option<&str>;
    fn format_header_title(&self, col: usize, strip_subcol_suffix: bool) -> Result<Option<String>, FormatError>;
    fn format_title_text(&self, raw: &str) -> Result<String, FormatError>;
    fn cell_at(&self, row: usize, col: usize) -> Option<Cell>;
    /// Whether `(row, col)` originates from a multi-digit leading-zero integer token
    /// (e.g. `"00123"`, `"0007"`, `"0042"`, `"+0042"`, `"-0042"`, `"0042*"`) that should be
    /// preserved as text on untyped `MultipleVariables` columns rather than coerced to a number.
    fn has_leading_zero_integer_token(&self, _row: usize, _col: usize) -> bool {
        false
    }
    /// Whether this source retains raw delimited fields that can be re-parsed non-destructively
    /// under [`curvebook_doc::CellParseMode::LiteralText`] once a column is recognized as text/categorical.
    fn supports_literal_text_reparse(&self) -> bool {
        false
    }
    /// Optional explicit user override for zero-based `MultipleVariables` column `var_idx`;
    /// `None` uses deterministic role inference.
    fn variable_role_override(&self, _var_idx: usize) -> Option<VariableRole> {
        None
    }
    /// Parse `(row, col)` strictly as literal text without numeric, missing-sentinel, or `*` exclusion coercion.
    fn cell_at_literal_text(&self, _row: usize, _col: usize) -> Option<Cell> {
        None
    }
    fn label_at(&self, row: usize, col: usize) -> Option<String>;
    fn check_cell_budget(&self, total_cells: usize) -> Result<(), FormatError>;
    fn overflow_error(&self) -> FormatError;
    /// Record a non-fatal import warning emitted while assembling the table (optional; default no-op).
    fn record_warning(&self, _warning: ImportWarning) {}
}

/// Strip a trailing `:suffix` from a column header only when `suffix` matches a known
/// CurveBook / scientific subcolumn label (e.g. `Control:Y1` -> `Control`, `Dose:Mean` -> `Dose`),
/// preserving domain titles containing colons such as `Dilution 1:10` or `Ratio 1:100` (`CB-1772`).
#[must_use]
pub fn strip_known_subcolumn_suffix(raw: &str) -> &str {
    let Some((lhs, rhs)) = raw.rsplit_once(':') else {
        return raw;
    };
    if lhs.trim().is_empty() {
        return raw;
    }
    if is_known_subcolumn_suffix(rhs.trim()) { lhs } else { raw }
}

fn is_known_subcolumn_suffix(suffix: &str) -> bool {
    if suffix.is_empty() {
        return false;
    }
    let lower = suffix.to_ascii_lowercase();
    if matches!(
        lower.as_str(),
        "y" | "x"
            | "mean"
            | "sd"
            | "sem"
            | "se"
            | "n"
            | "%cv"
            | "cv"
            | "-error"
            | "+error"
            | "lower"
            | "upper"
            | "lower limit"
            | "upper limit"
            | "lowerlimit"
            | "upperlimit"
            | "median"
            | "q1"
            | "q3"
            | "min"
            | "max"
            | "error"
            | "-sd"
            | "+sd"
            | "-sem"
            | "+sem"
    ) {
        return true;
    }
    for prefix in ["y", "x", "rep", "rep ", "r"] {
        if let Some(rest) = lower.strip_prefix(prefix)
            && !rest.is_empty()
            && rest.bytes().all(|b| b.is_ascii_digit())
        {
            return true;
        }
    }
    false
}

/// Assemble any of the 8 [`TableKind`] archetypes into a [`DataSheet`] from a [`TabularGridSource`].
///
/// Shared by both `csv.rs` and `xlsx/mod.rs` so header handling (`:suffix` stripping, `Group:Sub`
/// nested grouping, XY X-subcolumn detection) and archetype population never drift (`CB-798`).
pub fn assemble_tabular_datasheet<S: TabularGridSource>(
    id: SheetId,
    title: String,
    target_kind: TableKind,
    subcolumn_mode: SubcolumnMode,
    explicit_x_subcolumn_mode: Option<SubcolumnMode>,
    has_row_titles_flag: bool,
    src: &S,
) -> Result<DataSheet, FormatError> {
    let row_count = src.row_count();
    validate_rows(row_count)?;
    let raw_col_count = src.raw_col_count();
    let has_row_titles = has_row_titles_flag && raw_col_count > 0;
    let mut col_offset = usize::from(has_row_titles);

    let arch = match target_kind {
        TableKind::Xy => {
            let header_strs: Vec<&str> = (0..raw_col_count).map(|c| src.header_raw(c).unwrap_or("")).collect();
            let detected_x = detect_xy_x_subcolumn_header(&header_strs, col_offset);
            let x_sub_mode = explicit_x_subcolumn_mode.or_else(|| detected_x.as_ref().map(|(_, m)| *m)).unwrap_or(SubcolumnMode::Single);
            let x_subs = x_sub_mode.subcolumn_count();
            let x_col_idx = col_offset;
            let available_x_cols = raw_col_count.saturating_sub(col_offset).min(x_subs);
            col_offset = col_offset.saturating_add(available_x_cols);
            let subs = subcolumn_mode.subcolumn_count();
            let ds_count = raw_col_count.saturating_sub(col_offset).div_ceil(subs);
            validate_data_sets(ds_count)?;
            validate_tabular_cell_budget(src, row_count, ds_count, subs, x_subs)?;
            let mut xy = XyTable::new_with_x_mode(XColumnMode::Numbers { subcolumn_mode: x_sub_mode }, subcolumn_mode, ds_count, row_count)?;
            xy.x_title = match detected_x {
                Some((base, _)) => src.format_title_text(&base)?,
                None => src.format_header_title(x_col_idx, false)?.unwrap_or_else(|| String::from("X")),
            };
            assign_tabular_row_titles(&mut xy.row_titles, src, has_row_titles);
            xy.row_titles_expanded = has_row_titles_flag;
            for r in 0..row_count {
                for s in 0..available_x_cols {
                    if let Some(cell) = src.cell_at(r, x_col_idx + s) {
                        xy.set_x_subcell(r, s, cell)?;
                    }
                }
            }
            populate_tabular_datasets(&mut xy.data_sets, src, col_offset, subs)?;
            TableArchetype::Xy(xy)
        }
        TableKind::Column => {
            let subs = subcolumn_mode.subcolumn_count();
            let ds_count = raw_col_count.saturating_sub(col_offset).div_ceil(subs);
            validate_data_sets(ds_count)?;
            validate_tabular_cell_budget(src, row_count, ds_count, subs, 0)?;
            let hint = if subcolumn_mode.is_pre_summarized() { ColumnDesignHint::PrecomputedError } else { ColumnDesignHint::UnpairedReplicates };
            let mut col = ColumnTable::new_with_subcolumns(hint, subcolumn_mode, ds_count, row_count)?;
            assign_tabular_row_titles(&mut col.row_titles, src, has_row_titles);
            col.row_titles_expanded = has_row_titles_flag;
            populate_tabular_datasets(&mut col.data_sets, src, col_offset, subs)?;
            TableArchetype::Column(col)
        }
        TableKind::Grouped => {
            let subs = subcolumn_mode.subcolumn_count();
            let ds_count = raw_col_count.saturating_sub(col_offset).div_ceil(subs);
            validate_data_sets(ds_count)?;
            validate_tabular_cell_budget(src, row_count, ds_count, subs, 0)?;
            let mut grp = GroupedTable::new(subcolumn_mode, ds_count, row_count)?;
            assign_tabular_row_titles(&mut grp.row_titles, src, has_row_titles);
            populate_tabular_datasets(&mut grp.data_sets, src, col_offset, subs)?;
            TableArchetype::Grouped(grp)
        }
        TableKind::Contingency => {
            let ds_count = raw_col_count.saturating_sub(col_offset);
            validate_data_sets(ds_count)?;
            validate_tabular_cell_budget(src, row_count, ds_count, 1, 0)?;
            let mut cont = ContingencyTable::new(ds_count, row_count)?;
            assign_tabular_row_titles(&mut cont.row_titles, src, has_row_titles);
            populate_tabular_datasets(&mut cont.data_sets, src, col_offset, 1)?;
            TableArchetype::Contingency(cont)
        }
        TableKind::Survival => {
            let time_col = col_offset;
            if raw_col_count > col_offset {
                col_offset += 1;
            }
            let ds_count = raw_col_count.saturating_sub(col_offset);
            validate_data_sets(ds_count)?;
            validate_tabular_cell_budget(src, row_count, ds_count, 1, 1)?;
            let mut surv = SurvivalTable::new(ds_count, row_count)?;
            surv.time_title = src.format_header_title(time_col, false)?.unwrap_or_else(|| String::from("Elapsed Time"));
            assign_tabular_row_titles(&mut surv.row_titles, src, has_row_titles);
            surv.row_titles_expanded = has_row_titles_flag;
            for r in 0..row_count {
                if let Some(cell) = src.cell_at(r, time_col)
                    && let Some(slot) = surv.times.get_mut(r)
                {
                    *slot = cell;
                }
            }
            populate_tabular_datasets(&mut surv.cohorts, src, col_offset, 1)?;
            TableArchetype::Survival(surv)
        }
        TableKind::PartsOfWhole => {
            let label_col = col_offset;
            if raw_col_count > col_offset && !has_row_titles_flag {
                col_offset += 1;
            }
            let ds_count = raw_col_count.saturating_sub(col_offset);
            validate_data_sets(ds_count)?;
            validate_tabular_cell_budget(src, row_count, ds_count, 1, 0)?;
            let mut pow = PartsOfWholeTable::new(ds_count, row_count)?;
            if has_row_titles {
                assign_tabular_row_titles(&mut pow.slice_labels, src, true);
            } else if !has_row_titles_flag && raw_col_count > label_col {
                for (r, slot) in pow.slice_labels.iter_mut().enumerate() {
                    if let Some(lbl) = src.label_at(r, label_col) {
                        *slot = lbl;
                    }
                }
            }
            populate_tabular_datasets(&mut pow.data_sets, src, col_offset, 1)?;
            TableArchetype::PartsOfWhole(pow)
        }
        TableKind::MultipleVariables => {
            let var_count = raw_col_count.saturating_sub(col_offset);
            validate_data_sets(var_count)?;
            validate_tabular_cell_budget(src, row_count, var_count, 1, 0)?;
            let mut mv = MultipleVariablesTable::new(var_count, row_count)?;
            assign_tabular_row_titles(&mut mv.row_titles, src, has_row_titles);
            mv.row_titles_expanded = has_row_titles_flag;
            for (idx, var) in mv.variables.iter_mut().enumerate() {
                let c = col_offset + idx;
                if let Some(h) = src.format_header_title(c, false)? {
                    var.title = h;
                }
                let mut has_leading_zero_id = false;
                for r in 0..row_count {
                    if src.has_leading_zero_integer_token(r, c) {
                        has_leading_zero_id = true;
                    }
                    if let Some(cell) = src.cell_at(r, c)
                        && let Some(slot) = var.cells.get_mut(r)
                    {
                        *slot = cell;
                    }
                }
                if let Some(override_role) = src.variable_role_override(idx) {
                    var.role = override_role;
                    var.role_inferred = false;
                } else {
                    var.refresh_inferred_role();
                    if has_leading_zero_id && var.role_inferred && var.role == VariableRole::Continuous {
                        var.role = VariableRole::Categorical;
                    }
                }
                if src.supports_literal_text_reparse() && matches!(var.role, VariableRole::Categorical | VariableRole::Label) {
                    let mut dropped_asterisk_exclusions = 0_usize;
                    for r in 0..row_count {
                        if let Some(cell) = src.cell_at_literal_text(r, c)
                            && let Some(slot) = var.cells.get_mut(r)
                        {
                            if slot.excluded && !cell.excluded {
                                dropped_asterisk_exclusions = dropped_asterisk_exclusions.saturating_add(1);
                            }
                            *slot = cell;
                        }
                    }
                    if dropped_asterisk_exclusions > 0 {
                        src.record_warning(ImportWarning::new(
                            ImportWarningKind::CoercedValue,
                            title.as_str(),
                            format!(
                                "column `{}` was inferred as {:?}, so {dropped_asterisk_exclusions} trailing-asterisk cell(s) were imported as active literal text (use quoted `[excluded]:value` syntax to exclude text cells)",
                                var.title, var.role
                            ),
                        ));
                    }
                }
            }
            TableArchetype::MultipleVariables(mv)
        }
        TableKind::Nested => assemble_tabular_nested(src, col_offset, raw_col_count, row_count, has_row_titles, has_row_titles_flag, subcolumn_mode)?,
    };

    Ok(DataSheet::new(id, title, arch)?)
}

fn validate_tabular_cell_budget<S: TabularGridSource>(
    src: &S,
    row_count: usize,
    ds_count: usize,
    subs: usize,
    extra_cols: usize,
) -> Result<(), FormatError> {
    let data_cols = ds_count.checked_mul(subs).and_then(|n| n.checked_add(extra_cols)).ok_or_else(|| src.overflow_error())?;
    let total_cells = row_count.checked_mul(data_cols).ok_or_else(|| src.overflow_error())?;
    src.check_cell_budget(total_cells)
}

fn assign_tabular_row_titles<S: TabularGridSource>(dst: &mut [String], src: &S, has_row_titles: bool) {
    if !has_row_titles {
        return;
    }
    for (r, slot) in dst.iter_mut().enumerate() {
        if let Some(lbl) = src.label_at(r, 0) {
            *slot = lbl;
        }
    }
}

fn populate_tabular_datasets<S: TabularGridSource>(
    data_sets: &mut [DataSetColumn],
    src: &S,
    col_offset: usize,
    subs: usize,
) -> Result<(), FormatError> {
    let row_count = src.row_count();
    for (ds_idx, ds) in data_sets.iter_mut().enumerate() {
        let base_col = col_offset + ds_idx * subs;
        if let Some(title) = src.format_header_title(base_col, subs > 1)? {
            ds.title = title;
        }
        for r in 0..row_count {
            for s in 0..subs {
                if let Some(cell) = src.cell_at(r, base_col + s)
                    && let Some(slot) = ds.cell_mut(r, s)
                {
                    *slot = cell;
                }
            }
        }
    }
    Ok(())
}

struct NestedColumnGroupSpec {
    group_title: String,
    col_indices: Vec<usize>,
    sub_titles: Vec<Option<String>>,
}

fn assemble_tabular_nested<S: TabularGridSource>(
    src: &S,
    col_offset: usize,
    raw_col_count: usize,
    row_count: usize,
    has_row_titles: bool,
    has_row_titles_flag: bool,
    subcolumn_mode: SubcolumnMode,
) -> Result<TableArchetype, FormatError> {
    let expected_value_cols = raw_col_count.saturating_sub(col_offset);
    let value_headers: Vec<String> = (0..expected_value_cols).map(|i| src.header_raw(col_offset + i).unwrap_or("").to_owned()).collect();
    let groups_spec = parse_nested_column_groups(&value_headers, col_offset, subcolumn_mode);
    let group_count = groups_spec.len();
    validate_data_sets(group_count)?;
    let mut total_units: usize = 0;
    for spec in &groups_spec {
        let units = spec.col_indices.len().max(1);
        validate_subcolumns(units)?;
        total_units = total_units.checked_add(units).ok_or_else(|| src.overflow_error())?;
    }
    let total_cells = row_count.checked_mul(total_units).ok_or_else(|| src.overflow_error())?;
    src.check_cell_budget(total_cells)?;

    let mut nested = NestedTable::new(group_count, 1, row_count)?;
    assign_tabular_row_titles(&mut nested.row_titles, src, has_row_titles);
    nested.row_titles_expanded = has_row_titles_flag;
    for (g_idx, spec) in groups_spec.iter().enumerate() {
        let title_str = if spec.group_title.trim().is_empty() {
            default_column_label(g_idx)
        } else {
            let formatted = src.format_title_text(&spec.group_title)?;
            if formatted.trim().is_empty() { default_column_label(g_idx) } else { formatted }
        };
        let units = spec.col_indices.len().max(1);
        let mut grp = NestedGroupColumn::new(title_str, units, row_count)?;
        for (u_idx, raw_sub) in spec.sub_titles.iter().enumerate() {
            if let Some(sub_raw) = raw_sub.as_deref() {
                let formatted = src.format_title_text(sub_raw)?;
                if !formatted.trim().is_empty()
                    && let Some(slot) = grp.subcolumn_titles.get_mut(u_idx)
                {
                    *slot = formatted;
                }
            }
        }
        for r in 0..row_count {
            for (u_idx, &col_idx) in spec.col_indices.iter().enumerate() {
                if let Some(cell) = src.cell_at(r, col_idx)
                    && let Some(row_cells) = grp.cells.get_mut(r)
                    && let Some(slot) = row_cells.get_mut(u_idx)
                {
                    *slot = cell;
                }
            }
        }
        if let Some(slot) = nested.groups.get_mut(g_idx) {
            *slot = grp;
        }
    }
    Ok(TableArchetype::Nested(nested))
}

fn parse_nested_column_groups(value_headers: &[String], col_offset: usize, subcolumn_mode: SubcolumnMode) -> Vec<NestedColumnGroupSpec> {
    if value_headers.is_empty() {
        return Vec::new();
    }

    let split_pairs: Vec<Option<(&str, &str)>> =
        value_headers.iter().map(|h| h.rsplit_once(':').filter(|(p, s)| !p.trim().is_empty() && !s.trim().is_empty())).collect();

    let all_colon = split_pairs.iter().all(Option::is_some);
    let any_adjacent_colon_match = split_pairs.windows(2).any(|w| matches!(*w, [Some((p1, _)), Some((p2, _))] if p1.trim() == p2.trim()));

    if all_colon || any_adjacent_colon_match {
        return group_nested_by_colon(value_headers, &split_pairs, col_offset);
    }

    let chunk = match subcolumn_mode {
        SubcolumnMode::RawReplicates(k) if k > 1 => k,
        _ => 1,
    };
    if chunk > 1 && value_headers.len() >= chunk && value_headers.len().is_multiple_of(chunk) {
        return value_headers
            .chunks(chunk)
            .enumerate()
            .map(|(chunk_idx, cols)| {
                let start = col_offset + chunk_idx * chunk;
                let group_title = cols.first().map(|s| s.trim().to_owned()).unwrap_or_default();
                let col_indices = (start..start + cols.len()).collect();
                let sub_titles = cols.iter().map(|s| (!s.trim().is_empty()).then(|| s.trim().to_owned())).collect();
                NestedColumnGroupSpec { group_title, col_indices, sub_titles }
            })
            .collect();
    }

    value_headers
        .iter()
        .enumerate()
        .map(|(i, h)| {
            let trimmed = h.trim().to_owned();
            NestedColumnGroupSpec { group_title: trimmed, col_indices: vec![col_offset + i], sub_titles: vec![None] }
        })
        .collect()
}

fn group_nested_by_colon(value_headers: &[String], split_pairs: &[Option<(&str, &str)>], col_offset: usize) -> Vec<NestedColumnGroupSpec> {
    let mut groups: Vec<NestedColumnGroupSpec> = Vec::new();
    for (i, h) in value_headers.iter().enumerate() {
        let col_idx = col_offset + i;
        if let Some((prefix, _)) = split_pairs.get(i).copied().flatten() {
            let prefix_trimmed = prefix.trim();
            if let Some(last) = groups.last_mut()
                && last.group_title == prefix_trimmed
                && !last.sub_titles.first().is_some_and(Option::is_none)
            {
                last.col_indices.push(col_idx);
                last.sub_titles.push(Some(h.trim().to_owned()));
                continue;
            }
            groups.push(NestedColumnGroupSpec {
                group_title: prefix_trimmed.to_owned(),
                col_indices: vec![col_idx],
                sub_titles: vec![Some(h.trim().to_owned())],
            });
        } else {
            groups.push(NestedColumnGroupSpec { group_title: h.trim().to_owned(), col_indices: vec![col_idx], sub_titles: vec![None] });
        }
    }
    groups
}
