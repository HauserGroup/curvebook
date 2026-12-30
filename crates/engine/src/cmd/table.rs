//! Data-table cell, title, exclusion, paste/link, CSV/project import, and archetype commands.

mod cells;
pub mod convert;
mod delete_rows_cols;
mod exclude_clear;
pub mod import;
mod multivariate;
mod reverse_fill;
mod schema;
pub mod simulate;
mod sort_rows;
mod structure;
pub mod study_design;
pub mod subcolumn_mode;
pub mod table_options;
#[cfg(test)]
mod tests;
mod titles;

use cells::ensure_mv_edit_preserves_calculated;
pub use cells::{
    CellEditItem, CsvExcludedMode, ExportCsvParams, PasteParams, PasteTransposeParams, PasteTransposePlacementFields, PlacementFields, SetCellParams,
    SetCellsParams, SetXCellsParams, XCellEditItem, XClearRangeParams,
};
pub(crate) use cells::{
    FastSetCellPrep, exec_export_csv, exec_paste, exec_paste_transpose, exec_set_cell, exec_set_cells, exec_set_x_cells, fast_set_cell_outcome,
    fast_set_cell_outcome_with_recalc, prepare_fast_set_cell_typed,
};
pub use convert::ConvertArchetypeParams;
pub use delete_rows_cols::{DeleteColumnsParams, DeleteRowsParams};
pub(crate) use delete_rows_cols::{exec_delete_columns, exec_delete_rows};
pub use exclude_clear::{
    ClearCellsParams, ExcludeCellCoordItem, ExcludeCellsParams, ExcludeCellsWithReasonParams, ExclusionAuditReportParams, FlatRangeBounds,
    TupleOrObjCoord,
};
pub(crate) use exclude_clear::{exec_clear_cells, exec_exclude_cells, exec_exclude_cells_with_reason, exec_exclusion_audit_report};
pub use import::{
    ImportCsvParams, ImportPlateMapParams, ImportPrismParams, ImportPzfxParams, ImportTidyLongParams, ImportXlsxParams, PasteLinkParams,
    PlateGeometryInput, PlateSourceInput, PlateValuesInput, RelinkSourceParams, TidyMappingInput,
};
pub use multivariate::{
    OrderParamValue, RecodeEntryInput, RecodeLevelsParams, RecodeMappingsInput, SetCalculatedVariableParams, SetCategoricalOrderParams,
    SetVariableRoleParams, UnlinkCalculatedVariableParams,
};
pub(crate) use multivariate::{
    exec_recode_levels, exec_set_calculated_variable, exec_set_categorical_order, exec_set_variable_role, exec_unlink_calculated_variable,
};
pub use reverse_fill::{FillSeriesParams, FillSeriesProgression, FillSeriesTarget, ReverseRowsParams, compute_fill_series_values};
pub(crate) use reverse_fill::{exec_fill_series, exec_reverse_rows};
pub use schema::{BaselineInput, CellPayloadFields, CellRangeInput, ColRef, ColumnEqualsFilterSchema, CoordInput, FlexibleCoordInput};
pub(super) use schema::{ImportFilterSchema, validate_project_cell_budget, validate_project_cell_budget_after_change};
use schema::{
    ensure_insert_rows_does_not_split_linked_regions, ensure_range_outside_linked_regions, parse_import_filter_val, parse_table_kind,
    parse_target_archetype_kind, resolve_baseline_adjustment, resolve_decimal_char, resolve_delimiter,
};
pub use simulate::{
    GroupSpecInput, RandomSampleRowsParams, RandomizeGroupsParams, SimParametersInput, SimulateDistributionsParams, SimulateXyParams,
};
pub use sort_rows::SortRowsParams;
pub(crate) use sort_rows::exec_sort_rows;
pub use structure::{DuplicateColumnParams, InsertColumnParams, InsertRowsParams};
pub(crate) use structure::{exec_duplicate_column, exec_insert_column, exec_insert_rows};
use structure::{remap_after_insert_rows, validate_outbound_live_links_on_insert_rows};
pub use study_design::SetStudyDesignParams;
pub(crate) use study_design::{apply_study_design_defaults_for_new_analysis, exec_set_study_design};
pub use subcolumn_mode::SetSubcolumnModeParams;
pub use table_options::{
    ColumnDesignHintInput, SetColumnDesignHintParams, SetGroupedStructureParams, SetRowTitlesExpandedParams, SetXyModeParams,
    ThreeWayColumnGroupingInput,
};
pub use titles::{SetDisplayDecimalsParams, SetRowTitlesParams, SetSubcolumnTitlesParams, SetTitlesParams};
pub(crate) use titles::{
    collect_downstream_mv_formulas, collect_downstream_mv_role_names, exec_set_display_decimals, exec_set_group_titles, exec_set_row_titles,
    exec_set_subcolumn_titles, exec_set_titles, resolve_mv_role_title_index, validate_mv_title_edits_no_formula_collision,
};

use super::CommandSpec;

/// Registered command specifications for the `table` group.
#[must_use]
pub fn specs() -> &'static [CommandSpec] {
    crate::cmd::command::TABLE_SPECS
}
