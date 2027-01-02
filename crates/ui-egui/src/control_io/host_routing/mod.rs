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
pub(crate) use command_routes::build_table_context_params;
pub use command_routes::{HostCommandRoute, HostDialogOpener, match_routed_host_shortcut, open_host_dialog, resolve_host_command_route};
pub(crate) use context_params::{
    build_brush_point_params, build_brush_point_params_for_doc, build_canvas_preset_params, build_shared_sheet_engine_params,
    build_sort_rows_params_validated, cycling_ui_command_params, default_info_create_params, shared_engine_to_ui_route, sort_rows_has_explicit_scope,
    ui_command_sheet_target,
};
pub use context_params::{build_sort_rows_params, contextual_command_params};
pub use modal_commit::commit_active_modal_dialog;
pub use sheet_targets::{
    active_data_sheet_id, active_graph_sheet_id, active_layout_sheet_id, active_mv_sheet_id, active_renderable_sheet_id, active_result_sheet_id,
    first_data_sheet_id, is_renderable_sheet, is_stage_hidden_by_overlay, resolve_any_sheet_id, resolve_data_sheet_id, resolve_graph_sheet_id,
    resolve_info_sheet_id, resolve_layout_sheet_id, resolve_mv_sheet_id, resolve_renderable_sheet_id, resolve_result_sheet_id,
    resolve_uninit_or_graph_sheet_id, sheet_id_obj_or_empty,
};
pub(crate) use sheet_targets::{has_blocking_stage_modal, is_sheet_stage_interactive, resolve_sheet_target};

#[cfg(test)]
mod tests {
    use serde_json::json;

    use crate::UiApp;

    use super::*;

    #[test]
    fn issue_cb869_mutating_ui_commands_are_not_read_only() {
        assert!(!is_read_only_ui_command("ui.canvas.applyPreset"));
        assert!(is_read_only_ui_command("ui.theme.set"));
    }

    #[test]
    fn commands_listed_as_read_only_leave_the_document_alone() -> Result<(), String> {
        let build = || -> Result<UiApp, String> {
            let mut app = UiApp::new();
            app.set_clipboard_adapter(std::sync::Arc::new(crate::StubPlatformClipboardAdapter::new()));
            for (id, params) in [
                ("sheet.createData", json!({ "sheet_id": "d", "kind": "column", "cols": 3, "rows": 3, "auto_graph": false })),
                ("table.setCells", json!({ "sheet_id": "d", "rows": [[1.0, 2.0, 3.0], [2.0, 4.0, 3.5], [3.0, 5.0, 1.0]] })),
                (
                    "stats.run",
                    json!({ "sheet_id": "r", "source_sheet_id": "d", "kind": "one_way_anova", "confidence_percent": 95.0, "multiplicity": "tukey", "alpha": 0.05, "report_confidence_intervals": false }),
                ),
                ("graph.create", json!({ "sheet_id": "donor", "data_sheet_id": "d" })),
                ("graph.setSpec", json!({ "sheet_id": "donor", "spec": { "palette": "PaulTolMuted" } })),
                ("graph.create", json!({ "sheet_id": "g", "data_sheet_id": "d" })),
                ("layout.create", json!({ "sheet_id": "l", "width": 500.0, "height": 300.0, "unit": "pt" })),
                ("layout.addPanel", json!({ "sheet_id": "l", "graph_sheet_id": "g", "bounds_pt": [10.0, 20.0, 60.0, 50.0] })),
                ("layout.addPanel", json!({ "sheet_id": "l", "graph_sheet_id": "g", "bounds_pt": [80.0, 20.0, 60.0, 50.0] })),
                ("layout.addPanel", json!({ "sheet_id": "l", "graph_sheet_id": "g", "bounds_pt": [250.0, 20.0, 60.0, 50.0] })),
            ] {
                app.execute_command(id, params).map_err(|e| format!("{id}: {e}"))?;
            }
            let copied = crate::control_io::dispatch_ui_command(&mut app, "edit.copyGraphStyle", &json!({ "sheet_id": "donor" }))?;
            assert!(copied.is_some());
            Ok(app)
        };
        // Going to another sheet is navigation, not an edit.
        let content = |app: &UiApp| {
            let mut doc = app.document().clone();
            doc.active_sheet_id = None;
            doc.family_anchor_sheet_id = None;
            serde_json::to_string(&doc).map_err(|e| e.to_string())
        };
        let mut changed = Vec::new();
        for spec in crate::menus::UI_COMMANDS.iter().filter(|spec| is_read_only_ui_command(spec.id)) {
            for sheet in ["d", "r", "g", "l"] {
                let mut app = build()?;
                app.execute_command("sheet.select", json!({ "sheet_id": sheet })).map_err(|e| e.to_string())?;
                let before = content(&app)?;
                let params = contextual_command_params(&app, spec.id);
                // A command that does not apply to this sheet may refuse; it must still change nothing.
                let _ = crate::control_io::dispatch_ui_command(&mut app, spec.id, &params);
                if content(&app)? != before {
                    changed.push(format!("{} on `{sheet}`", spec.id));
                }
            }
        }
        assert!(changed.is_empty(), "listed as read-only but changed the document: {changed:?}");
        Ok(())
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

        let _ = app.execute_command("sheet.select", json!({ "sheet_id": "g-1" })).map_err(|e| e.to_string())?;
        let ctx_graph = contextual_command_params(&app, "graph.applyCanvasPreset");
        assert_eq!(ctx_graph["preset"], json!("SingleColumn88mm"));
        assert_eq!(ctx_graph["resize_mode"], json!("KeepTypographyPt"));
        let _ = app.execute_command("graph.applyCanvasPreset", ctx_graph).map_err(|e| e.to_string())?;

        let route = resolve_host_command_route(&app, None, "graph.applyCanvasPreset")?;
        assert!(matches!(
            route,
            HostCommandRoute::UiCommand { ref ui_command_id, ref params }
                if ui_command_id == "ui.canvas.applyPreset"
                    && params["sheet_id"] == json!("g-1")
                    && params["preset"] == json!("SingleColumn88mm")
                    && params["resize_mode"] == json!("KeepTypographyPt")
        ));

        let palette_route = crate::egui_shell::command_palette::resolve_shell_command_route(&app, "graph.applyCanvasPreset", false)
            .ok_or("missing shell palette route for graph.applyCanvasPreset")?;
        assert!(matches!(
            palette_route,
            crate::egui_shell::command_palette::PaletteCommandRoute::UiCommand { ref command_id, ref params }
                if command_id == "ui.canvas.applyPreset"
                    && params["sheet_id"] == json!("g-1")
                    && params["preset"] == json!("SingleColumn88mm")
                    && params["resize_mode"] == json!("KeepTypographyPt")
        ));

        let _ = app.execute_command("sheet.select", json!({ "sheet_id": "l-1" })).map_err(|e| e.to_string())?;
        assert!(resolve_host_command_route(&app, None, "graph.applyCanvasPreset").is_err());
        let ctx_layout = contextual_command_params(&app, "layout.applyCanvasPreset");
        assert_eq!(ctx_layout["preset"], json!("DoubleColumn180mm"));
        assert_eq!(ctx_layout["resize_mode"], json!("KeepTypographyPt"));
        let _ = app.execute_command("layout.applyCanvasPreset", ctx_layout).map_err(|e| e.to_string())?;
        let layout_route = resolve_host_command_route(&app, None, "layout.applyCanvasPreset")?;
        assert!(matches!(
            layout_route,
            HostCommandRoute::UiCommand { ref ui_command_id, ref params }
                if ui_command_id == "ui.canvas.applyPreset"
                    && params["sheet_id"] == json!("l-1")
                    && params["preset"] == json!("DoubleColumn180mm")
                    && params["resize_mode"] == json!("KeepTypographyPt")
        ));

        let layout_palette_route = crate::egui_shell::command_palette::resolve_shell_command_route(&app, "layout.applyCanvasPreset", false)
            .ok_or("missing shell palette route for layout.applyCanvasPreset")?;
        assert!(matches!(
            layout_palette_route,
            crate::egui_shell::command_palette::PaletteCommandRoute::UiCommand { ref command_id, ref params }
                if command_id == "ui.canvas.applyPreset"
                    && params["preset"] == json!("DoubleColumn180mm")
                    && params["resize_mode"] == json!("KeepTypographyPt")
        ));
        Ok(())
    }

    #[test]
    fn clear_and_exclude_params_cover_every_block_of_a_large_ctrl_click_selection() -> Result<(), String> {
        use curvebook_tools::GridCellCoord;

        let mut app = UiApp::new();
        app.execute_command("sheet.createData", json!({ "sheet_id": "ds-1", "kind": "column", "cols": 3, "rows": 5000, "auto_graph": false }))
            .map_err(|e| e.to_string())?;
        let sid = curvebook_doc::SheetId::new("ds-1");
        let ds = app.document().data_sheet(&sid).cloned().ok_or("missing sheet")?;
        app.grid.select_single_for_sheet(&sid, GridCellCoord::new(0, 0, 0));
        app.grid.extend_shift_range(&ds, GridCellCoord::new(4999, 0, 0));
        app.grid.toggle_cmd_selection(&ds, GridCellCoord::new(2500, 0, 0));
        app.grid.toggle_cmd_selection(&ds, GridCellCoord::new(7, 2, 0));

        let count = |params: &serde_json::Value| params["cells"].as_array().map_or(0, Vec::len);
        for cmd in ["table.clearCells", "table.excludeCells"] {
            assert_eq!(count(&contextual_command_params(&app, cmd)), 5000, "contextual `{cmd}`");
            let HostCommandRoute::EngineCommand { params, .. } = resolve_host_command_route(&app, None, cmd)? else {
                return Err(format!("`{cmd}` must route to the engine"));
            };
            assert_eq!(count(&params), 5000, "host route `{cmd}`");
        }
        Ok(())
    }
}
