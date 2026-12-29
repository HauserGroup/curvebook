//! Virtualized two-tier `(Group x Subcolumn)` spreadsheet grid view state, cell formatting,
//! `MultipleVariables` role header strip & `Variables...` recoding/ordering model, `=` Calculated
//! Variable formula bar with autocomplete, and selection quick-stats footer
//! (`docs/evidence/user-interface.md`, `docs/implementation/data-tables-and-transforms.md`).

mod formatting;
mod formula_bar;
mod navigation;
mod quick_stats;
mod variables_dialog;

#[cfg(test)]
mod tests;

pub use crate::import_state::{
    ImportOriginKind, ImportReshapeMode, ImportReshapeState, ImportState, ImportWizardStage, PlateLayoutSourceMode, PlateMatchWellsKind,
    PlateSourceReducerKind, PlateValuesSourceMode,
};
use curvebook_doc::{ImportLinkSpec, LinkBorderColor, SheetId};
use curvebook_tools::{GridCellCoord, GridToolState, SelectionQuickStats};
use serde::{Deserialize, Serialize};

pub(crate) use crate::i18n::{format_localized_draft_f64, localize_decimal_str};
#[cfg(any(test, feature = "test-support"))]
pub use formatting::biological_unit_label;
pub use formatting::{
    CellVisualStyle, FormattedGridCell, GridVisibleFrame, LeadingRowData, Tier1GroupHeader, Tier2SubcolumnHeader, VisibleGridRow,
    effective_x_or_time_cell, format_cell_display, grid_tr, parse_grid_scalar_value, parse_localized_number_input, provenance_border_rgba,
    should_propagate_transposed_headers, subcolumn_header_labels,
};
pub(crate) use formatting::{
    build_grid_paste_params, build_grid_paste_params_with_transpose, parse_grid_cell_widget_id, parse_grid_scalar_value_with_mode,
    parse_x_cell_widget_id,
};
#[cfg(test)]
use formula_bar::FORMULA_BUILTINS;
pub use formula_bar::{FormulaAutocompleteItem, FormulaAutocompleteKind, FormulaBarState};
pub(crate) use formula_bar::{cancel_formula_bar, commit_formula_bar};
pub use navigation::{
    GridClipboardSelectionPlan, GridClipboardTarget, MoveDirection, SelectColumnOutcome, SelectExcludedOutcome, XPastePlan, handle_grid_key_down,
    handle_grid_text_input, linked_region_for_cell, linked_region_for_cell_subcol, plan_x_column_paste, total_flat_data_subcolumns,
};
pub(crate) use navigation::{
    data_set_subcolumn_count, flat_index_for_coord, jump_boundary_step, paste_text_into_active_x_cell, range_overlaps_linked_region,
    resolve_flat_coord, selection_cell_count,
};
pub use variables_dialog::{VariableRoleHeader, VariablesDialogState};

/// Non-modal `Format Link` inspector opened by double-clicking a linked cell.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct FormatLinkInspectorState {
    pub open: bool,
    pub region_id: String,
    pub border_color: Option<LinkBorderColor>,
    pub provenance_summary: String,
    pub spec: Option<ImportLinkSpec>,
}

/// View-layer state for the virtualized spreadsheet grid and selection status bar.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct GridViewState {
    pub tool: GridToolState,
    pub quick_stats: Option<SelectionQuickStats>,
    pub decimal_separator: char,
    pub row_titles_collapsed_override: Option<bool>,
    pub variables_dialog: VariablesDialogState,
    pub formula_bar: FormulaBarState,
    #[serde(default)]
    pub import: ImportState,
    #[serde(default)]
    pub import_reshape: ImportReshapeState,
    pub format_link_inspector: FormatLinkInspectorState,
    #[serde(default)]
    pub hover_exclusion_tooltip: Option<String>,
    #[serde(default)]
    pub(super) selected_rows: Vec<usize>,
    #[serde(default)]
    pub(super) selected_coords: Vec<GridCellCoord>,
    /// Uncapped disjoint column-aligned selection blocks retained when `Cmd/Ctrl+Click` modifies
    /// a selection larger than `MAX_MATERIALIZED_SELECTION_COORDS` (`CB-1829`).
    #[serde(default)]
    pub(super) selected_ranges: Vec<curvebook_doc::SheetCellRange>,
    /// Sorted, deduplicated `(col, subcol)` pairs present in `selected_coords` (`CB-1182`).
    #[serde(default)]
    pub(super) selected_col_subcols: Vec<(usize, usize)>,
    /// Sheet that owns `tool` / `selected_rows` / `selected_coords` / `active_x_cell` (`GAP-07-02`, `W3`).
    ///
    /// Selection queries against any sheet other than `Some(id)` (including unbound `None`) return
    /// empty so clicking cells in one sheet can never leak into another sheet.
    #[serde(default)]
    pub(in crate::grid_view) selection_sheet_id: Option<SheetId>,
    /// Currently focused/active X (or Time) column cell `(row, subcol)` for XY / Survival sheets.
    #[serde(default)]
    pub(in crate::grid_view) active_x_cell: Option<(usize, usize)>,
    /// Anchor X (or Time) column cell `(row, subcol)` for range / full-column X selections.
    #[serde(default)]
    pub(in crate::grid_view) active_x_anchor: Option<(usize, usize)>,
}
