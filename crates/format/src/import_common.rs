//! Shared table-archetype and info-sheet builders for clean-room `.pzfx` and `.prism` importers.

use curvebook_doc::{
    Cell, ColumnDesignHint, ColumnTable, ConstantValue, ContingencyTable, DataSetColumn, DataSheet, FloatingNote, GroupedTable, InfoConstant,
    InfoSheet, MultipleVariablesTable, NestedGroupColumn, NestedTable, PartsOfWholeTable, SheetId, SubcolumnMode, SurvivalTable, TableArchetype,
    TableKind, VariableRole, XColumnMode, XyTable, validate_subcolumns,
};
use curvebook_palette::Rgba8;

use crate::error::FormatError;

/// Format-agnostic normalized data-set column fed into [`build_table_archetype_from_normalized`].
#[derive(Debug, Default)]
pub(crate) struct NormalizedDatasetColumn {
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
pub(crate) struct NormalizedTableInput {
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
pub(crate) fn build_table_archetype_from_normalized(input: NormalizedTableInput) -> Result<TableArchetype, FormatError> {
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
pub(crate) struct NormalizedInfoSheetInput {
    pub id: SheetId,
    pub title: String,
    pub color_tag: Option<Rgba8>,
    pub constants: Vec<(String, ConstantValue, Option<String>)>,
    pub notes_markdown: Option<String>,
    pub floating_notes: Vec<FloatingNote>,
}

/// Build an [`InfoSheet`] from normalized constants, notes, floating notes, and color tag.
pub(crate) fn build_info_sheet(input: NormalizedInfoSheetInput) -> Result<InfoSheet, FormatError> {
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
pub(crate) fn link_info_to_data_sheet(info_sheet: &mut InfoSheet, data_sheet: &mut DataSheet, overwrite_existing_data_link: bool) {
    if !info_sheet.linked_data_sheets.contains(&data_sheet.id) {
        info_sheet.linked_data_sheets.push(data_sheet.id.clone());
    }
    if overwrite_existing_data_link || data_sheet.info_sheet_id.is_none() {
        data_sheet.info_sheet_id = Some(info_sheet.id.clone());
    }
}
