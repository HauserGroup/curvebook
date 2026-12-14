//! Shared host command routing, read-only command allowlists, contextual parameter synthesis,
//! active sheet resolution, preference fingerprinting, and modal commit dispatch used by the
//! desktop (`apps/curvebook`) host.

mod classify;
mod command_routes;
mod context_params;
mod modal_commit;
mod sheet_targets;

pub use classify::{
    HostPrefFingerprint, MAX_READ_ONLY_NESTING_DEPTH, capture_pref_fingerprint, command_replaces_project, extract_batch_item_command,
    extract_control_subcommand, extract_nested_params_like_control_io, first_present_trimmed_str, has_non_null_path_param, is_command_read_only,
    is_read_only_control_method, is_read_only_ui_command, next_locale_code, next_preview_filter_name, next_supported_locale_code,
    next_theme_mode_name, normalize_control_request_params, split_variant_command,
};
pub use command_routes::{HostCommandRoute, HostDialogOpener, match_routed_host_shortcut, open_host_dialog, resolve_host_command_route};
pub(crate) use context_params::{
    build_brush_point_params, build_brush_point_params_for_doc, build_canvas_preset_params, build_shared_sheet_engine_params,
    cycling_ui_command_params, shared_engine_to_ui_route, sort_rows_has_explicit_scope, ui_command_sheet_target,
};
pub use context_params::{build_sort_rows_params, contextual_command_params};
pub use modal_commit::commit_active_modal_dialog;
pub(crate) use sheet_targets::resolve_sheet_target;
pub use sheet_targets::{
    active_data_sheet_id, first_data_sheet_id, is_renderable_sheet, resolve_any_sheet_id, resolve_data_sheet_id, resolve_graph_sheet_id,
    resolve_info_sheet_id, resolve_layout_sheet_id, resolve_mv_sheet_id, resolve_renderable_sheet_id, resolve_result_sheet_id,
    resolve_uninit_or_graph_sheet_id, resolve_xy_or_data_sheet_id, sheet_id_obj_or_empty,
};

#[cfg(test)]
mod tests {
    use serde_json::json;

    use crate::UiApp;

    use super::*;

    #[test]
    fn issue_cb869_update_figure_style_is_not_read_only() {
        assert!(!is_read_only_ui_command("ui.graph.updateFigureStyle"));
        assert!(is_read_only_ui_command("ui.theme.set"));
    }

    #[test]
    fn canvas_preset_params_are_pascal_case_across_routing_tables() -> Result<(), String> {
        let mut app = UiApp::new();
        let _ = app
            .execute_command("sheet.createData", json!({ "sheet_id": "ds-1", "kind": "xy", "cols": 1, "rows": 3, "auto_graph": false }))
            .map_err(|e| e.to_string())?;
        let _ = app
            .execute_command("graph.create", json!({ "sheet_id": "g-1", "data_sheet_id": "ds-1", "kind": "xy", "initialized": true }))
            .map_err(|e| e.to_string())?;
        let _ = app
            .execute_command("layout.create", json!({ "sheet_id": "l-1", "title": "Main Layout", "preset": "double_column" }))
            .map_err(|e| e.to_string())?;

        let ctx_graph = contextual_command_params(&app, "graph.applyCanvasPreset");
        assert_eq!(ctx_graph["preset"], json!("SingleColumn88mm"));
        assert_eq!(ctx_graph["resize_mode"], json!("KeepTypographyPt"));
        let _ = app.execute_command("graph.applyCanvasPreset", ctx_graph).map_err(|e| e.to_string())?;

        let ctx_layout = contextual_command_params(&app, "layout.applyCanvasPreset");
        assert_eq!(ctx_layout["preset"], json!("DoubleColumn180mm"));
        assert_eq!(ctx_layout["resize_mode"], json!("KeepTypographyPt"));
        let _ = app.execute_command("layout.applyCanvasPreset", ctx_layout).map_err(|e| e.to_string())?;

        let route = resolve_host_command_route(&app, None, "graph.applyCanvasPreset")?;
        assert!(matches!(
            route,
            HostCommandRoute::UiCommand { ref ui_command_id, ref params }
                if ui_command_id == "ui.canvas.applyPreset"
                    && params["preset"] == json!("SingleColumn88mm")
                    && params["resize_mode"] == json!("KeepTypographyPt")
        ));

        let palette_route = crate::egui_shell::command_palette::resolve_shell_command_route(&app, "graph.applyCanvasPreset", false)
            .ok_or("missing shell palette route for graph.applyCanvasPreset")?;
        assert!(matches!(
            palette_route,
            crate::egui_shell::command_palette::PaletteCommandRoute::UiCommand { ref command_id, ref params }
                if command_id == "ui.canvas.applyPreset"
                    && params["preset"] == json!("SingleColumn88mm")
                    && params["resize_mode"] == json!("KeepTypographyPt")
        ));
        Ok(())
    }
}
