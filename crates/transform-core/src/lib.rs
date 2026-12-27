//! Core error types, hook/context resolution, coordinate-remapping, and `DataSheet` plumbing
//! shared across CurveBook data-transformation crates (Layer L2).

#![forbid(unsafe_code)]
#![doc(test(attr(forbid(unsafe_code))))]
#![deny(clippy::indexing_slicing)]
#![deny(missing_docs)]

pub mod error;
pub mod sheet_helpers;

pub use error::TransformError;
pub use sheet_helpers::{
    AnalyzableShellSpec, HasCellCoord, MAX_SUMMARY_FOOTNOTES, TransformContext, TransformOutput, WarningAggregator, bounded_prefixed_title,
    bounded_suffixed_str, build_summary_tab, check_cancelled, clone_analyzable_shell, collect_tracked_source_coords, column_display_title,
    column_title_at, count_mv_row_occupied, fallback_row_labels, find_directed_cycle, format_cell_warning, is_occupied, mv_cell_level_token,
    mv_row_count, non_empty_or, parse_numeric_row_spacing, remap_rows, remap_selected_column_coords, remap_swapped_error_coords_batch,
    remap_transposed_coords, remap_via_coord_map, resolve_selected_columns, set_dataset_cell, set_mv_cell, set_x_cell, snapshot_calculated_variables,
    swap_error_bound_cells, validate_parts_of_whole_non_negative, validate_title_slice,
};
