//! XY scatter, line, error-bar, confidence-band, and fitted regression curve scene builder,
//! plus shared multi-segment axis, tick, frame, marker, error-bar, annotation, and legend kernels.

mod chrome;
mod distribution;
mod fit_overlay;
mod label_thinning;
mod legend_format;
mod segmented_axis;
mod series;
mod series_paths;
mod summary_stats;

pub(crate) use crate::cartesian::{estimate_categorical_x_margins_pt, resolve_categorical_x_tick_layout};
#[doc(hidden)]
pub use chrome::{ChromeAxes, render_cartesian_chrome_full};
#[doc(hidden)]
pub use legend_format::{
    EmbeddedTableDrawSpec, format_labeled_xy_summary, format_point_value, format_xy_value_summary, render_styled_embedded_table_with_typography,
};
pub(crate) use legend_format::{render_legend_and_annotations, render_legend_and_annotations_with_offset};
#[doc(hidden)]
pub use segmented_axis::{
    SegmentedAxis, expand_doc_text, hidden_bar_baseline, is_log_like, primary_info_sheet_id, resolve_bar_baseline, resolve_quantity_baseline,
    sheet_declares_ratio,
};
pub(crate) use segmented_axis::{
    YTickMarginLayout, configure_plot_rect_for_y_ticks, estimate_y_preview_span, preview_y_ticks_for_axis, resolve_data_sheet, stroke_with_dash,
};
pub use series::{compile_xy_graph, compile_xy_graph_with_options};
#[doc(hidden)]
pub use series::{compile_xy_graph_with_options_and_typography, emit_area_under_line};
pub(crate) use summary_stats::summarize_subcells;
#[doc(hidden)]
pub use summary_stats::{AxisErrorTarget, compute_central_tendency, compute_raw_error_bounds, emit_directional_error_bar, warn_cut_error_bar};
use summary_stats::{should_omit_default_xy_small_n_error_bar, summarize_xy_subcells};

#[cfg(test)]
mod tests;
