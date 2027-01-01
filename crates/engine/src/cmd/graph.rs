//! Graph creation, styling, axis, series, overlay, bracket, annotation, canvas preset, and preflight commands.

macro_rules! apply_opt {
    ($($src:expr => $dst:expr),+ $(,)?) => {
        $(
            if let Some(val) = $src {
                $dst = val;
            }
        )+
    };
}

mod annotation_patch;
mod axis_series_patch;
mod caption;
mod helpers;
pub use helpers::result_is_estimation_graph_eligible;
mod overlays;
mod params;
pub(crate) mod point_overrides;
mod runners;
#[cfg(test)]
mod tests;

pub(super) use annotation_patch::{is_default_frequency_y_title, parse_line_dash_style};
pub(crate) use axis_series_patch::default_series_like;
pub(crate) use caption::{caption_preflight_issues, exec_graph_edit_caption, poison_deleted_sheet_caption_bindings};
pub(super) use helpers::resolve_source_data_sheet_slices;
pub(super) use helpers::{
    parse_canvas_resize_mode, parse_figure_canvas_preset, parse_rect_pt, parse_rgba8, resolve_graph_create_source_sheet, safe_scale_ratio,
    scale_finite, scale_locked_rect_pt, scale_rect_pt, validate_graph_spec_in_doc,
};
pub(crate) use overlays::{
    exec_graph_add_annotation, exec_graph_add_comparison_brackets, exec_graph_set_compact_letter_display, exec_graph_set_regression_overlay,
};
pub use params::{
    AdditionalTickParam, ApplyCanvasPresetParams, GraphAddAnnotationParams, GraphAddComparisonBracketsParams, GraphApplyStyleFromParams,
    GraphApplyStyleParams, GraphCreateParams, GraphDismissAdvisoryParams, GraphEditCaptionParams, GraphFormatSelectedPointsParams,
    GraphInitializeParams, GraphInsertImageParams, GraphLinkAxesParams, GraphRestoreAdvisoriesParams, GraphSetAdditionalTicksParams,
    GraphSetAxesParams, GraphSetCompactLetterDisplayParams, GraphSetDirectLabelOffsetParams, GraphSetKindParams, GraphSetRegressionOverlayParams,
    GraphSetSeriesParams, GraphSetSpecParams, GraphUnlinkAxesParams, GraphUpdateFigureStyleParams, GraphUpdateImageParams, PointCoordParam,
    PointStyleOverrideParam, PreflightCheckParams,
};
pub(super) use params::{GraphAddAnnotationSchema, GraphSetSpecSchema};
pub(super) use runners::{GraphImageInsertArgs, configure_histogram_from_frequency_spec, insert_image_on_graph};
pub(crate) use runners::{
    exec_graph_apply_canvas_preset, exec_graph_apply_style, exec_graph_apply_style_from, exec_graph_create, exec_graph_dismiss_advisory,
    exec_graph_format_selected_points, exec_graph_initialize, exec_graph_insert_image, exec_graph_link_axes, exec_graph_preflight_check,
    exec_graph_restore_advisories, exec_graph_set_additional_ticks, exec_graph_set_axes, exec_graph_set_direct_label_offset, exec_graph_set_kind,
    exec_graph_set_series, exec_graph_set_spec, exec_graph_unlink_axes, exec_graph_update_figure_style, exec_graph_update_image,
};

use super::CommandSpec;

/// Return all registered graph configuration and preflight command specifications.
#[must_use]
pub fn specs() -> &'static [CommandSpec] {
    crate::cmd::command::GRAPH_SPECS
}
