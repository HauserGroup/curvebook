use curvebook_doc::ErrorCode;
use curvebook_render::RenderTargetSpec;
use serde_json::{Value, json};

use super::*;
use crate::egui_shell::FrameInspectNodeMeta;
use crate::inspect::UiWidgetNode;

#[test]
fn dpi_logical_physical_roundtrip_across_1x_1_5x_2x() {
    for scale in [1.0_f32, 1.5, 2.0] {
        let logical = [123.5_f64, 456.25_f64];
        let phys = logical_pt_to_physical_px(logical, scale);
        let round = physical_px_to_logical_pt(phys, scale);
        assert!((round[0] - logical[0]).abs() < 1e-6);
        assert!((round[1] - logical[1]).abs() < 1e-6);
    }
}

fn build_xy_app_with_graphs() -> Result<UiApp, String> {
    let mut app = UiApp::new();
    app.execute_command("sheet.createData", json!({ "sheet_id": "ds-1", "kind": "xy", "cols": 1, "rows": 3, "auto_graph": false }))
        .map_err(|e| e.to_string())?;
    app.execute_command("table.setXCells", json!({ "sheet_id": "ds-1", "values": [1.0, 2.0, 3.0] })).map_err(|e| e.to_string())?;
    app.execute_command("table.setCells", json!({ "sheet_id": "ds-1", "rows": [[10.0], [20.0], [30.0]] })).map_err(|e| e.to_string())?;
    app.execute_command("graph.create", json!({ "sheet_id": "gs-a", "data_sheet_id": "ds-1", "title": "Graph A" })).map_err(|e| e.to_string())?;
    app.execute_command("graph.create", json!({ "sheet_id": "gs-b", "data_sheet_id": "ds-1", "title": "Graph B" })).map_err(|e| e.to_string())?;
    app.execute_command("sheet.select", json!({ "sheet_id": "gs-a" })).map_err(|e| e.to_string())?;
    app.sync_views();
    Ok(app)
}

#[test]
fn m2_inspect_canvas_points_have_bounds_immediately_and_after_sheet_switch() -> Result<(), String> {
    let mut app = build_xy_app_with_graphs()?;
    let metrics = ViewportMetrics::default();

    // First ui.inspect without any prior pointer_gesture must populate bounds on canvas.point.*.
    let snap_a = inspect_live_egui_snapshot(&app, metrics, Some("canvas"), true);
    let pts_a: Vec<&UiWidgetNode> =
        snap_a.canvas_elements.as_deref().unwrap_or_default().iter().filter(|n| n.widget_id.starts_with("canvas.point.")).collect();
    assert_eq!(pts_a.len(), 3, "expected 3 plotted points on Graph A");
    assert!(pts_a.iter().all(|n| n.bounds.is_some()), "initial inspect missing canvas.point bounds: {pts_a:?}");

    // Immediate inspect after sheet.select to Graph B must also populate bounds.
    app.execute_session_ui_cmd("sheet.select", json!({ "sheet_id": "gs-b" })).map_err(|e| e.to_string())?;
    let snap_b = inspect_live_egui_snapshot(&app, metrics, Some("canvas"), true);
    let pts_b: Vec<&UiWidgetNode> =
        snap_b.canvas_elements.as_deref().unwrap_or_default().iter().filter(|n| n.widget_id.starts_with("canvas.point.")).collect();
    assert_eq!(pts_b.len(), 3, "expected 3 plotted points on Graph B");
    assert!(pts_b.iter().all(|n| n.bounds.is_some()), "post-switch inspect missing canvas.point bounds: {pts_b:?}");
    Ok(())
}

#[test]
fn m2_inspect_scope_tabs_includes_modal_tabs() -> Result<(), String> {
    let mut app = build_xy_app_with_graphs()?;
    app.shell.egui_views.app_modals.open_preferences(&app.shell.shortcuts, None);
    let metrics = ViewportMetrics::default();

    let snap_all = inspect_live_egui_snapshot(&app, metrics, Some("all"), true);
    let snap_tabs = inspect_live_egui_snapshot(&app, metrics, Some("tabs"), true);
    let all_edit_tabs: Vec<&str> =
        snap_all.tabs.as_deref().unwrap_or_default().iter().map(|t| t.widget_id.as_str()).filter(|w| w.starts_with("edit.tab.")).collect();
    let scope_edit_tabs: Vec<&str> =
        snap_tabs.tabs.as_deref().unwrap_or_default().iter().map(|t| t.widget_id.as_str()).filter(|w| w.starts_with("edit.tab.")).collect();
    assert!(!all_edit_tabs.is_empty(), "expected edit.tab.* in scope=all");
    assert_eq!(scope_edit_tabs, all_edit_tabs, "scope=tabs must preserve modal dialog.tabs");
    Ok(())
}

#[test]
fn m2_press_key_enter_commits_modals_without_breaking_multiline_or_wizards() -> Result<(), String> {
    // 1. SimulateDistributions commits on Enter via egui::Context::run.
    let mut app = build_xy_app_with_graphs()?;
    app.canvas_dialogs.open_simulate_distributions();
    let before_sheets = app.document().data_sheets.len();
    dispatch_gui_action(&mut app, "ui.press_key", json!({ "key": "Enter" })).map_err(|e| e.to_string())?;
    assert_eq!(app.canvas_dialogs.active_dialog, ActiveDialog::None, "SimulateDistributions must close on Enter");
    assert_eq!(app.document().data_sheets.len(), before_sheets + 1, "SimulateDistributions must create DataSheet on Enter");

    // 2. ChangeGraphType (graph_modals) commits and closes on Enter.
    dispatch_gui_action(&mut app, "ui.invoke_menu", json!({ "command_id": "ui.changeGraphType.open" })).map_err(|e| e.to_string())?;
    dispatch_gui_action(&mut app, "ui.press_key", json!({ "key": "Enter" })).map_err(|e| e.to_string())?;
    assert_eq!(app.canvas_dialogs.active_dialog, ActiveDialog::None, "ChangeGraphType must close on Enter");

    // 3. Preferences (app_modals) saves and closes on Enter.
    app.egui_views.app_modals.preferences_open = true;
    dispatch_gui_action(&mut app, "ui.press_key", json!({ "key": "Enter" })).map_err(|e| e.to_string())?;
    assert!(!app.egui_views.app_modals.preferences_open, "Preferences must close on Enter");

    // 4. ExcludeWithReason multiline textbox keeps Enter as newline without submitting, and Cmd+Enter submits.
    app.canvas_dialogs.open_exclude_with_reason(curvebook_doc::SheetId::from("ds-1"), vec![curvebook_tools::GridCellCoord::new(0, 0, 0)]);
    dispatch_gui_action(&mut app, "ui.pointer_gesture", json!({ "action": "click", "widget_id": "exclude.note" })).map_err(|e| e.to_string())?;
    dispatch_gui_action(&mut app, "ui.type_text", json!({ "text": "Line1" })).map_err(|e| e.to_string())?;
    dispatch_gui_action(&mut app, "ui.press_key", json!({ "key": "Enter" })).map_err(|e| e.to_string())?;
    assert!(
        matches!(app.canvas_dialogs.active_dialog, ActiveDialog::ExcludeWithReason { .. }),
        "plain Enter in multiline exclude.note must keep modal open"
    );
    dispatch_gui_action(&mut app, "ui.press_key", json!({ "key": "Enter", "modifiers": { "meta": true } })).map_err(|e| e.to_string())?;
    assert_eq!(app.canvas_dialogs.active_dialog, ActiveDialog::None, "Cmd+Enter must commit ExcludeWithReason");

    // 5. PowerWizard step-by-step wizard advances from Stage 1 -> Stage 2 on Enter instead of skipping/erroring.
    app.canvas_dialogs.open_power_wizard();
    dispatch_gui_action(&mut app, "ui.press_key", json!({ "key": "Enter" })).map_err(|e| e.to_string())?;
    assert_eq!(app.canvas_dialogs.power_wizard.stage, crate::power_wizard::PowerWizardStage::EffectSize);
    Ok(())
}

#[test]
fn m2_power_stage_1_based_switch_tab_and_disabled_hover_and_retired_answer_dialog() -> Result<(), String> {
    let mut app = build_xy_app_with_graphs()?;
    app.canvas_dialogs.open_power_wizard();

    // Disabled hover/move succeeds while click fails with Conflict.
    dispatch_gui_action(&mut app, "ui.pointer_gesture", json!({ "action": "hover", "widget_id": "dialog.button.back" }))
        .map_err(|e| e.to_string())?;
    dispatch_gui_action(&mut app, "ui.pointer_gesture", json!({ "action": "move", "widget_id": "dialog.button.back" })).map_err(|e| e.to_string())?;
    let click_err = dispatch_gui_action(&mut app, "ui.pointer_gesture", json!({ "action": "click", "widget_id": "dialog.button.back" }))
        .err()
        .ok_or_else(|| String::from("expected Conflict clicking disabled back button"))?;
    assert_eq!(click_err.code, ErrorCode::Conflict);

    // Without an effect size, switching past Stage 2 is blocked calmly (SP11.1).
    assert!(dispatch_gui_action(&mut app, "ui.switch_tab", json!({ "tab_id": "power.stage.3" })).is_err());

    // Once an expected effect size is entered, 1-based power.stage.* tabs align with ui.inspect.
    app.canvas_dialogs.power_wizard.standardized_effect = Some(0.80);
    let s3 = dispatch_gui_action(&mut app, "ui.switch_tab", json!({ "tab_id": "power.stage.3" })).map_err(|e| e.to_string())?;
    assert_eq!(s3.get("stage_index").and_then(Value::as_u64), Some(2));
    let s4 = dispatch_gui_action(&mut app, "ui.switch_tab", json!({ "tab_id": "power.stage.4" })).map_err(|e| e.to_string())?;
    assert_eq!(s4.get("stage_index").and_then(Value::as_u64), Some(3));
    let s1 = dispatch_gui_action(&mut app, "ui.switch_tab", json!({ "tab_id": "power.stage.1" })).map_err(|e| e.to_string())?;
    assert_eq!(s1.get("stage_index").and_then(Value::as_u64), Some(0));

    // Retired ui.answer_dialog returns BadInput in normal mode.
    let retired_err = dispatch_gui_action(&mut app, "ui.answer_dialog", json!({ "action": "ok" }))
        .err()
        .ok_or_else(|| String::from("expected BadInput for retired ui.answer_dialog"))?;
    assert_eq!(retired_err.code, ErrorCode::BadInput, "got {retired_err:?}");
    app.canvas_dialogs.close_dialog();
    Ok(())
}

/// `R0.36`: `ui.type_text` aimed at an X cell of the active sheet rebinds the selection to that
/// sheet even when the previous selection belonged to another sheet (split view).
#[test]
fn r0_36_type_text_x_cell_binds_selection_to_active_sheet() -> Result<(), String> {
    let mut app = UiApp::new();
    for sid in ["xy-a", "xy-b"] {
        app.execute_command("sheet.createData", json!({ "sheet_id": sid, "kind": "xy", "cols": 1, "rows": 4, "auto_graph": false }))
            .map_err(|e| e.to_string())?;
    }
    app.execute_command("sheet.select", json!({ "sheet_id": "xy-b" })).map_err(|e| e.to_string())?;
    let sheet_a = curvebook_doc::SheetId::from("xy-a");
    let sheet_b = curvebook_doc::SheetId::from("xy-b");
    app.grid.select_x_cell_for_sheet(&sheet_a, 0, 0);
    assert_eq!(app.grid.active_x_cell_for_sheet(&sheet_b), None);

    let (is_x, _) = super::prepare_grid_type_text_target(&mut app, Some("grid.x.2.0"), None, false, false).map_err(|e| e.to_string())?;
    assert!(is_x);
    assert_eq!(app.grid.active_x_cell_for_sheet(&sheet_b), Some((2, 0)), "X-cell selection must bind to the active sheet");
    assert_eq!(app.grid.active_x_cell_for_sheet(&sheet_a), None, "the other sheet must no longer own the selection");
    Ok(())
}

#[test]
fn m2_type_text_on_linked_data_region_returns_conflict() -> Result<(), String> {
    let mut app = UiApp::new();
    app.execute_command("sheet.createData", json!({ "sheet_id": "ds-lnk", "kind": "column", "cols": 1, "rows": 2, "auto_graph": false }))
        .map_err(|e| e.to_string())?;
    app.execute_command("table.setCells", json!({ "sheet_id": "ds-lnk", "rows": [[250.0], [350.0]] })).map_err(|e| e.to_string())?;
    let mut doc = app.document().clone();
    doc.data_sheet_mut(&curvebook_doc::SheetId::from("ds-lnk"))
        .ok_or_else(|| String::from("missing ds-lnk"))?
        .add_linked_region(curvebook_doc::LinkedDataRegion {
            id: String::from("link-1"),
            spec: curvebook_doc::ImportLinkSpec {
                source: curvebook_doc::LinkSource::Clipboard,
                filter: Default::default(),
                placement: Default::default(),
            },
            target_range: curvebook_doc::SheetCellRange::new(curvebook_doc::CellCoord::new(0, 0, 0), curvebook_doc::CellCoord::new(1, 0, 0)),
            owned_cells: None,
            provenance_summary: String::from("Linked"),
            source_digest: None,
            record_source_constants: false,
        })
        .map_err(|e| e.to_string())?;
    doc.active_sheet_id = Some(curvebook_doc::SheetId::from("ds-lnk"));
    app = UiApp::from_session(curvebook_engine::Session::from_document(doc));
    app.sync_views();

    let err = dispatch_gui_action(&mut app, "ui.type_text", json!({ "widget_id": "grid.cell.0.0.0", "text": "999", "submit": true }))
        .err()
        .ok_or_else(|| String::from("expected Conflict typing into LinkedDataRegion cell"))?;
    assert_eq!(err.code, ErrorCode::Conflict, "got {err:?}");

    // Sequential focus (click then type_text without widget_id) must also return Conflict.
    let seq_err = dispatch_gui_action(&mut app, "ui.type_text", json!({ "text": "999", "submit": true }))
        .err()
        .ok_or_else(|| String::from("expected Conflict on focused LinkedDataRegion cell"))?;
    assert_eq!(seq_err.code, ErrorCode::Conflict, "got {seq_err:?}");

    let cell_val = app
        .document()
        .data_sheet(&curvebook_doc::SheetId::from("ds-lnk"))
        .and_then(|ds| ds.cell(curvebook_doc::CellCoord::new(0, 0, 0)))
        .and_then(|c| c.active_number());
    assert_eq!(cell_val, Some(250.0), "LinkedDataRegion cell must remain unmodified");
    Ok(())
}

#[test]
fn m2_iter3_pinch_short_drag_human_path_import_wizard_and_format_points() -> Result<(), String> {
    let mut app = build_xy_app_with_graphs()?;

    // 1. Pinch rejects scale_delta <= 0 / NaN with BadInput and accepts positive finite values.
    for bad_delta in [json!(0.0), json!(-1.5), json!("bad")] {
        let err = dispatch_gui_action(&mut app, "ui.pointer_gesture", json!({ "action": "pinch", "x": 400.0, "y": 300.0, "scale_delta": bad_delta }))
            .err()
            .ok_or_else(|| format!("expected BadInput for scale_delta={bad_delta}"))?;
        assert_eq!(err.code, ErrorCode::BadInput, "got {err:?}");
    }
    dispatch_gui_action(&mut app, "ui.pointer_gesture", json!({ "action": "pinch", "x": 400.0, "y": 300.0, "scale_delta": 1.25 }))
        .map_err(|e| e.to_string())?;

    // 2. human_path_only blocks to_widget_id / end_widget_id as well as widget_id.
    app.set_human_path_only(true);
    let to_wid_err =
        dispatch_gui_action(&mut app, "ui.pointer_gesture", json!({ "action": "drag", "x": 100.0, "y": 100.0, "to_widget_id": "nav.sheet.ds-1" }))
            .err()
            .ok_or_else(|| String::from("expected Conflict for to_widget_id under human_path_only"))?;
    assert_eq!(to_wid_err.code, ErrorCode::Conflict, "got {to_wid_err:?}");
    assert_eq!(to_wid_err.details, Some(json!({ "code": "human_path_only_policy" })));
    app.set_human_path_only(false);

    // 3. Short drags (7.5pt and 9.0pt) on canvas.layout_panel.0 genuinely translate bounds_pt.x.
    app.execute_command("layout.create", json!({ "sheet_id": "ly-m2", "title": "Layout M2" })).map_err(|e| e.to_string())?;
    let item = curvebook_doc::LayoutItem::LiveGraph {
        id: String::from("item-1"),
        graph_sheet_id: curvebook_doc::SheetId::from("gs-a"),
        bounds_pt: curvebook_doc::RectPt::new(40.0, 40.0, 200.0, 150.0),
        scale_percent: 100.0,
        badge_override: None,
    };
    app.execute_command("layout.setSpec", json!({ "sheet_id": "ly-m2", "spec": { "items": [item] } })).map_err(|e| e.to_string())?;
    app.execute_command("sheet.select", json!({ "sheet_id": "ly-m2" })).map_err(|e| e.to_string())?;
    app.sync_views();

    let metrics = ViewportMetrics::default();
    // Click the layout panel once to select it and expand the collapsed-by-default R29.8 Inspector.
    dispatch_gui_action(&mut app, "ui.pointer_gesture", json!({ "action": "click", "widget_id": "canvas.layout_panel.0" }))
        .map_err(|e| e.to_string())?;
    let read_x = |a: &UiApp| -> Result<f64, String> {
        a.document()
            .layout_sheet(&curvebook_doc::SheetId::from("ly-m2"))
            .and_then(|ls| ls.spec.items.first())
            .and_then(|it| match it {
                curvebook_doc::LayoutItem::LiveGraph { bounds_pt, .. } => Some(bounds_pt.x),
                _ => None,
            })
            .ok_or_else(|| String::from("missing layout item 0"))
    };
    for dist_pt in [7.5_f64, 9.0_f64] {
        let before_x = read_x(&app)?;
        let snap = inspect_live_egui_snapshot(&app, metrics, Some("canvas"), true);
        let panel = snap
            .canvas_elements
            .as_deref()
            .unwrap_or_default()
            .iter()
            .find(|n| n.widget_id == "canvas.layout_panel.0")
            .and_then(|n| n.bounds.as_ref())
            .ok_or_else(|| String::from("missing canvas.layout_panel.0 bounds"))?;
        let cx = panel[0] + panel[2] * 0.5;
        let cy = panel[1] + panel[3] * 0.5;
        dispatch_gui_action(&mut app, "ui.pointer_gesture", json!({ "action": "drag", "x": cx, "y": cy, "to_x": cx + dist_pt, "to_y": cy }))
            .map_err(|e| e.to_string())?;
        let after_x = read_x(&app)?;
        assert!(after_x > before_x, "short {dist_pt}pt drag produced zero delta_x ({before_x} -> {after_x})");
    }
    Ok(())
}

#[test]
fn m2_iter3_singleline_textbox_enter_does_not_dismiss_fit_stat_or_anova_modals() -> Result<(), String> {
    let mut app = build_xy_app_with_graphs()?;
    app.execute_command("sheet.createData", json!({ "sheet_id": "ds-fit", "kind": "xy", "cols": 1, "rows": 6, "auto_graph": false }))
        .map_err(|e| e.to_string())?;
    app.execute_command("table.setXCells", json!({ "sheet_id": "ds-fit", "values": [-3.0, -2.0, -1.0, 0.0, 1.0, 2.0] }))
        .map_err(|e| e.to_string())?;
    app.execute_command("table.setCells", json!({ "sheet_id": "ds-fit", "rows": [[10.0], [15.0], [35.0], [65.0], [88.0], [95.0]] }))
        .map_err(|e| e.to_string())?;

    let open_edit_for_entry = |a: &mut UiApp, sheet_id: &str, entry_id: &str| -> Result<curvebook_doc::SheetId, String> {
        let doc = a.document().clone();
        assert!(a.canvas_dialogs.open_analyze_dialog(&doc, &curvebook_doc::SheetId::from(sheet_id)));
        dispatch_gui_action(a, "ui.pointer_gesture", json!({ "action": "click", "widget_id": "analyze.search" })).map_err(|e| e.to_string())?;
        dispatch_gui_action(a, "ui.type_text", json!({ "text": entry_id })).map_err(|e| e.to_string())?;
        dispatch_gui_action(a, "ui.pointer_gesture", json!({ "action": "click", "widget_id": format!("analyze.entry.{entry_id}") }))
            .map_err(|e| e.to_string())?;
        dispatch_gui_action(a, "ui.pointer_gesture", json!({ "action": "click", "widget_id": "modal.ok" })).map_err(|e| e.to_string())?;
        if let ActiveDialog::EditAnalysisParameters { result_sheet_id } = &a.canvas_dialogs.active_dialog {
            return Ok(result_sheet_id.clone());
        }
        let rs_id = a.document().result_sheets.last().map(|r| r.id.clone()).ok_or_else(|| String::from("missing result sheet"))?;
        let doc2 = a.document().clone();
        assert!(a.canvas_dialogs.open_edit_parameters(&doc2, &rs_id), "failed to open edit parameters for {rs_id}");
        Ok(rs_id)
    };

    // 1. FitModal (`fit.eq.search`): Enter inside singleline textbox keeps modal open; unfocused Enter commits.
    let nl_rs_id = open_edit_for_entry(&mut app, "ds-fit", "fit.nonlinear")?;
    dispatch_gui_action(&mut app, "ui.pointer_gesture", json!({ "action": "click", "widget_id": "fit.eq.search" })).map_err(|e| e.to_string())?;
    dispatch_gui_action(&mut app, "ui.type_text", json!({ "text": "4pl" })).map_err(|e| e.to_string())?;
    dispatch_gui_action(&mut app, "ui.press_key", json!({ "key": "Enter" })).map_err(|e| e.to_string())?;
    assert!(
        matches!(app.canvas_dialogs.active_dialog, ActiveDialog::EditAnalysisParameters { .. }),
        "Enter inside fit.eq.search must keep FitModal open"
    );
    // After TextEdit released focus on Enter, unfocused Enter commits the FitModal.
    dispatch_gui_action(&mut app, "ui.press_key", json!({ "key": "Enter" })).map_err(|e| e.to_string())?;
    assert_eq!(app.canvas_dialogs.active_dialog, ActiveDialog::None, "unfocused Enter must commit FitModal");

    // 2. ConstantHookPicker (`hook.search_input`): Enter inside search textbox keeps modal open.
    let doc = app.document().clone();
    app.canvas_dialogs.open_hook_picker(&doc, &nl_rs_id, Some(String::from("Top")));
    if app.canvas_dialogs.hook_picker.options.is_empty() {
        app.canvas_dialogs.hook_picker.options.push(crate::dialogs_canvas::AvailableHookOption {
            label: String::from("Mock Info"),
            preview_value: String::from("1.0"),
            template_token: String::from("{{info.mock}}"),
            source: curvebook_doc::HookSource::InfoConstant {
                info_sheet_id: Some(curvebook_doc::SheetId::from("info-1")),
                constant_name: String::from("mock"),
            },
        });
    }
    app.canvas_dialogs.hook_picker.selected_index = Some(0);
    dispatch_gui_action(&mut app, "ui.pointer_gesture", json!({ "action": "click", "widget_id": "hook.search_input" })).map_err(|e| e.to_string())?;
    dispatch_gui_action(&mut app, "ui.type_text", json!({ "text": "Mock" })).map_err(|e| e.to_string())?;
    dispatch_gui_action(&mut app, "ui.press_key", json!({ "key": "Enter" })).map_err(|e| e.to_string())?;
    assert!(
        matches!(app.canvas_dialogs.active_dialog, ActiveDialog::ConstantHookPicker { .. }),
        "Enter inside hook.search_input must keep ConstantHookPicker open"
    );
    app.canvas_dialogs.close_dialog();

    // 3. stat_params (`edit.custom_title` and `edit.two_group.hypothetical`): Enter inside textbox keeps modal open; unfocused Enter commits.
    app.execute_command("sheet.createData", json!({ "sheet_id": "ds-col", "kind": "column", "cols": 3, "rows": 4, "auto_graph": false }))
        .map_err(|e| e.to_string())?;
    app.execute_command(
        "table.setCells",
        json!({ "sheet_id": "ds-col", "rows": [[1.0, 2.0, 5.0], [3.0, 4.0, 6.0], [5.0, 6.0, 7.0], [7.0, 8.0, 9.0]] }),
    )
    .map_err(|e| e.to_string())?;
    let _tg_rs_id = open_edit_for_entry(&mut app, "ds-col", "stats.two_group")?;
    if let Some(spec) = &mut app.canvas_dialogs.edit_params.draft
        && let curvebook_doc::AnalysisKind::TwoGroupComparison(mut tg) = spec.kind.clone()
    {
        tg.method = curvebook_doc::TwoGroupMethod::OneSampleT { hypothetical: 0.0 };
        spec.update_kind(curvebook_doc::AnalysisKind::TwoGroupComparison(tg));
        app.canvas_dialogs.edit_params.sync_rule_flags_from_kind();
    }

    dispatch_gui_action(&mut app, "ui.pointer_gesture", json!({ "action": "click", "widget_id": "edit.two_group.hypothetical" }))
        .map_err(|e| e.to_string())?;
    dispatch_gui_action(&mut app, "ui.type_text", json!({ "text": "42" })).map_err(|e| e.to_string())?;
    dispatch_gui_action(&mut app, "ui.press_key", json!({ "key": "Enter" })).map_err(|e| e.to_string())?;
    assert!(
        matches!(app.canvas_dialogs.active_dialog, ActiveDialog::EditAnalysisParameters { .. }),
        "Enter inside edit.two_group.hypothetical must keep stat_params open"
    );

    dispatch_gui_action(&mut app, "ui.pointer_gesture", json!({ "action": "click", "widget_id": "edit.custom_title" })).map_err(|e| e.to_string())?;
    dispatch_gui_action(&mut app, "ui.type_text", json!({ "text": "Custom" })).map_err(|e| e.to_string())?;
    dispatch_gui_action(&mut app, "ui.press_key", json!({ "key": "Enter" })).map_err(|e| e.to_string())?;
    assert!(
        matches!(app.canvas_dialogs.active_dialog, ActiveDialog::EditAnalysisParameters { .. }),
        "Enter inside edit.custom_title must keep stat_params open"
    );
    dispatch_gui_action(&mut app, "ui.press_key", json!({ "key": "Enter" })).map_err(|e| e.to_string())?;
    assert_eq!(app.canvas_dialogs.active_dialog, ActiveDialog::None, "unfocused Enter must commit stat_params");

    // 4. stat_anova_modal (`OneWayAnova`): unfocused Enter commits cleanly.
    let _av_rs_id = open_edit_for_entry(&mut app, "ds-col", "stats.one_way_anova")?;
    dispatch_gui_action(&mut app, "ui.press_key", json!({ "key": "Enter" })).map_err(|e| e.to_string())?;
    assert_eq!(app.canvas_dialogs.active_dialog, ActiveDialog::None, "unfocused Enter must commit OneWayAnova");
    Ok(())
}

#[test]
fn m2_iter4_render_modal_textbox_row_enter_commits_without_refocus_trap() -> Result<(), String> {
    let mut app = build_xy_app_with_graphs()?;
    app.execute_command("sheet.createData", json!({ "sheet_id": "ds-fit", "kind": "xy", "cols": 1, "rows": 6, "auto_graph": false }))
        .map_err(|e| e.to_string())?;
    app.execute_command("table.setXCells", json!({ "sheet_id": "ds-fit", "values": [-3.0, -2.0, -1.0, 0.0, 1.0, 2.0] }))
        .map_err(|e| e.to_string())?;
    app.execute_command("table.setCells", json!({ "sheet_id": "ds-fit", "rows": [[10.0], [15.0], [35.0], [65.0], [88.0], [95.0]] }))
        .map_err(|e| e.to_string())?;
    app.execute_command("sheet.createData", json!({ "sheet_id": "ds-col", "kind": "column", "cols": 3, "rows": 4, "auto_graph": false }))
        .map_err(|e| e.to_string())?;
    app.execute_command(
        "table.setCells",
        json!({ "sheet_id": "ds-col", "rows": [[1.0, 2.0, 5.0], [3.0, 4.0, 6.0], [5.0, 6.0, 7.0], [7.0, 8.0, 9.0]] }),
    )
    .map_err(|e| e.to_string())?;

    let open_edit = |a: &mut UiApp, sheet_id: &str, entry_id: &str| -> Result<curvebook_doc::SheetId, String> {
        let doc = a.document().clone();
        assert!(a.canvas_dialogs.open_analyze_dialog(&doc, &curvebook_doc::SheetId::from(sheet_id)));
        dispatch_gui_action(a, "ui.pointer_gesture", json!({ "action": "click", "widget_id": "analyze.search" })).map_err(|e| e.to_string())?;
        dispatch_gui_action(a, "ui.type_text", json!({ "text": entry_id })).map_err(|e| e.to_string())?;
        dispatch_gui_action(a, "ui.pointer_gesture", json!({ "action": "click", "widget_id": format!("analyze.entry.{entry_id}") }))
            .map_err(|e| e.to_string())?;
        dispatch_gui_action(a, "ui.pointer_gesture", json!({ "action": "click", "widget_id": "modal.ok" })).map_err(|e| e.to_string())?;
        if let ActiveDialog::EditAnalysisParameters { result_sheet_id } = &a.canvas_dialogs.active_dialog {
            return Ok(result_sheet_id.clone());
        }
        let rs_id = a.document().result_sheets.last().map(|r| r.id.clone()).ok_or_else(|| String::from("missing result sheet"))?;
        let doc2 = a.document().clone();
        assert!(a.canvas_dialogs.open_edit_parameters(&doc2, &rs_id), "open edit params {rs_id}");
        Ok(rs_id)
    };

    let verify_textbox_enter_commit = |a: &mut UiApp, tab_id: Option<&str>, widget_id: &str, text: &str| -> Result<(), String> {
        if let Some(tab) = tab_id {
            dispatch_gui_action(a, "ui.switch_tab", json!({ "tab_id": tab })).map_err(|e| e.to_string())?;
        }
        dispatch_gui_action(a, "ui.pointer_gesture", json!({ "action": "click", "widget_id": widget_id })).map_err(|e| e.to_string())?;
        dispatch_gui_action(a, "ui.type_text", json!({ "text": text })).map_err(|e| e.to_string())?;
        dispatch_gui_action(a, "ui.press_key", json!({ "key": "Enter" })).map_err(|e| e.to_string())?;
        assert!(
            matches!(a.canvas_dialogs.active_dialog, ActiveDialog::EditAnalysisParameters { .. }),
            "1st Enter inside {widget_id} must keep modal open"
        );
        let snap = inspect_live_egui_snapshot(a, ViewportMetrics::default(), Some("dialog"), false);
        assert_eq!(snap.focus_widget_id, None, "1st Enter must clear textbox focus on {widget_id}");
        dispatch_gui_action(a, "ui.press_key", json!({ "key": "Enter" })).map_err(|e| e.to_string())?;
        assert_eq!(a.canvas_dialogs.active_dialog, ActiveDialog::None, "2nd Enter must commit modal after {widget_id}");
        Ok(())
    };

    // 1. FitModal (`fit.nonlinear` -> `fit.tab.output` -> `fit.output.advanced_toggle` -> `fit.diagnostics.r2.input`)
    let pending_nl_id = open_edit(&mut app, "ds-fit", "fit.nonlinear")?;
    assert!(app.document().result_sheet(&pending_nl_id).is_none(), "R20.20 defers creation until FitModal commit");
    dispatch_gui_action(&mut app, "ui.switch_tab", json!({ "tab_id": "fit.tab.output" })).map_err(|e| e.to_string())?;
    dispatch_gui_action(&mut app, "ui.pointer_gesture", json!({ "action": "click", "widget_id": "fit.output.advanced_toggle" }))
        .map_err(|e| e.to_string())?;
    verify_textbox_enter_commit(&mut app, None, "fit.diagnostics.r2.input", "0.95")?;
    let nl_rs_id = app.document().result_sheets.last().map(|r| r.id.clone()).ok_or_else(|| String::from("missing committed fit sheet"))?;
    let committed_r2 = app.document().result_sheet(&nl_rs_id).and_then(|rs| match &rs.analysis.kind {
        curvebook_doc::AnalysisKind::NonlinearRegression(fit) => fit.flag_r_squared_below,
        _ => None,
    });
    assert!(committed_r2.is_some_and(|v| (v - 0.95).abs() < 1e-9), "expected flag_r_squared_below == 0.95, got {committed_r2:?}");

    // 2. stat_params (`stats.two_group` -> `edit.custom_title`)
    let pending_tg_id = open_edit(&mut app, "ds-col", "stats.two_group")?;
    assert!(app.document().result_sheet(&pending_tg_id).is_none(), "R10.44 defers creation until stat_params commit");
    verify_textbox_enter_commit(&mut app, None, "edit.custom_title", "Custom")?;
    let tg_rs_id = app.document().result_sheets.last().map(|r| r.id.clone()).ok_or_else(|| String::from("missing committed two-group sheet"))?;
    assert_eq!(app.document().result_sheet(&tg_rs_id).and_then(|rs| rs.analysis.custom_title.as_deref()), Some("Custom"));

    // 3. stat_params (`fit.linear` -> `edit.tab.range` -> `fit.lr.range.input.x_min`)
    let pending_lr_id = open_edit(&mut app, "ds-fit", "fit.linear")?;
    assert!(app.document().result_sheet(&pending_lr_id).is_none(), "R10.44 defers creation until stat_params commit");
    verify_textbox_enter_commit(&mut app, Some("edit.tab.range"), "fit.lr.range.input.x_min", "-1.5")?;
    let lr_rs_id = app.document().result_sheets.last().map(|r| r.id.clone()).ok_or_else(|| String::from("missing committed linear fit sheet"))?;
    let committed_range = app.document().result_sheet(&lr_rs_id).and_then(|rs| match &rs.analysis.kind {
        curvebook_doc::AnalysisKind::LinearRegression(lr) => lr.x_range_filter,
        _ => None,
    });
    assert!(
        matches!(committed_range, Some((Some(lo), None)) if (lo - (-1.5)).abs() < 1e-9),
        "expected x_range_filter == Some((Some(-1.5), None)), got {committed_range:?}"
    );

    // 4. Even when `app.focus_widget_id` is explicitly pre-seeded before typing, 1st Enter clears stale focus
    // so 2nd Enter commits without looping in `ensure_egui_focus_if_needed`.
    let doc_tg = app.document().clone();
    assert!(app.canvas_dialogs.open_edit_parameters(&doc_tg, &tg_rs_id), "reopen two-group stat_params");
    app.focus_widget_id = Some(String::from("edit.custom_title"));
    dispatch_gui_action(&mut app, "ui.type_text", json!({ "text": "Preseeded", "clear_first": true })).map_err(|e| e.to_string())?;
    dispatch_gui_action(&mut app, "ui.press_key", json!({ "key": "Enter" })).map_err(|e| e.to_string())?;
    assert!(matches!(app.canvas_dialogs.active_dialog, ActiveDialog::EditAnalysisParameters { .. }));
    assert_eq!(app.focus_widget_id, None, "pre-seeded focus_widget_id must clear when TextEdit releases focus on Enter");
    dispatch_gui_action(&mut app, "ui.press_key", json!({ "key": "Enter" })).map_err(|e| e.to_string())?;
    assert_eq!(app.canvas_dialogs.active_dialog, ActiveDialog::None);
    assert_eq!(app.document().result_sheet(&tg_rs_id).and_then(|rs| rs.analysis.custom_title.as_deref()), Some("Preseeded"));

    // 5. Parity with gui_window: passing both `widget_id` and `x`/`y` to `ui.pointer_gesture` returns BadInput.
    let ambig_err =
        dispatch_gui_action(&mut app, "ui.pointer_gesture", json!({ "action": "click", "widget_id": "toolbar.analyze", "x": 10.0, "y": 10.0 }))
            .err()
            .ok_or_else(|| String::from("expected BadInput for ambiguous widget_id + x/y"))?;
    assert_eq!(ambig_err.code, ErrorCode::BadInput, "got {ambig_err:?}");
    Ok(())
}

#[test]
fn r16_24_pin_offscreen_screenshot_fixed_headroom_and_omitted_fields() {
    let target = RenderTargetSpec { width_px: 640, height_px: 480, dpi: 144 };
    let png = vec![0x89u8; 512];
    let dest = "/tmp/offscreen_shot.png";

    // Compute exact expected inline payload size + 256-byte fixed headroom.
    let expected_inline = finalize_screenshot_payload_with_limit("full_window", target, &png, None, 16 * 1024, |_, _| {
        panic!("must not write file when validated_path is None");
    })
    .expect("inline screenshot fits within generous limit");
    let exact_inline_budget = serde_json::to_string(&expected_inline).expect("serialize").len() + 256;

    // 1. At exact fixed-headroom boundary -> inline succeeds with `data_base64` and no omitted flags.
    let mut writes = 0usize;
    let at_limit = finalize_screenshot_payload_with_limit("full_window", target, &png, Some(dest), exact_inline_budget + dest.len() + 4, |p, b| {
        assert_eq!(p, dest);
        assert_eq!(b, png.as_slice());
        writes += 1;
        Ok(())
    })
    .expect("inline fit at boundary");
    assert_eq!(writes, 1);
    assert!(at_limit["data_base64"].as_str().is_some_and(|s| !s.is_empty()));
    assert!(at_limit.get("data_base64_omitted").is_none());
    assert!(at_limit.get("omitted_reason").is_none());
    assert!(at_limit.get("inline_omitted").is_none());

    // 2. Just below inline boundary WITH `path` -> falls back with `data_base64_omitted: true` + `omitted_reason` (never `inline_omitted`).
    let mut fallback_writes = 0usize;
    let fallback = finalize_screenshot_payload_with_limit("full_window", target, &png, Some(dest), exact_inline_budget - 1, |p, b| {
        assert_eq!(p, dest);
        assert_eq!(b, png.as_slice());
        fallback_writes += 1;
        Ok(())
    })
    .expect("path fallback fits within metadata budget");
    assert_eq!(fallback_writes, 1);
    assert_eq!(fallback["data_base64_omitted"], json!(true));
    assert!(fallback["omitted_reason"].as_str().is_some_and(|s| s.contains("exceeds control line limit")));
    assert!(fallback.get("data_base64").is_none());
    assert!(fallback.get("inline_omitted").is_none());
    assert_eq!(fallback["path"], json!(dest));

    // 3. Below inline boundary WITHOUT `path` -> ResourceLimit and zero disk writes.
    let err = finalize_screenshot_payload_with_limit("full_window", target, &png, None, exact_inline_budget - 1, |_, _| {
        panic!("pathless overflow must never write");
    })
    .expect_err("pathless overflow must fail");
    assert_eq!(err.code, ErrorCode::ResourceLimit);

    // 4. Metadata itself exceeds fixed-headroom budget WITH `path` -> ResourceLimit BEFORE disk write.
    let meta_err = finalize_screenshot_payload_with_limit("full_window", target, &png, Some(dest), 128, |_, _| {
        panic!("metadata overflow must fail before disk write");
    })
    .expect_err("metadata overflow must fail");
    assert_eq!(meta_err.code, ErrorCode::ResourceLimit);
}

#[test]
fn r16_24_pin_indexed_tab_switching_parse_and_meta_lookup() {
    let num_val = json!({ "tab": 1 });
    let num_parsed = parse_switch_tab_params(&num_val).expect("numeric tab index");
    assert!(matches!(num_parsed.target, ParsedSwitchTabTarget::Tab("1")));

    let str_val = json!({ "tab_id": "2" });
    let str_parsed = parse_switch_tab_params(&str_val).expect("string numeric tab_id");
    assert!(matches!(str_parsed.target, ParsedSwitchTabTarget::Tab("2")));

    let neg_err = match parse_switch_tab_params(&json!({ "tab": -1 })) {
        Err(err) => err,
        Ok(_) => panic!("negative index must be rejected"),
    };
    assert_eq!(neg_err.code, ErrorCode::BadInput);

    let mut meta = FrameInspectMeta::default();
    let rect = egui::Rect::from_min_size(egui::pos2(10.0, 10.0), egui::vec2(80.0, 24.0));
    for (id, label) in [("fit.tab.model", "Model"), ("fit.tab.output", "Output"), ("result.tab.0", "Summary"), ("result.tab.1", "Details")] {
        let egui_id = egui::Id::unique(id);
        meta.entries.push(FrameInspectNodeMeta {
            egui_id,
            accesskit_id: egui_id.accesskit_id(),
            widget_id: id.to_owned(),
            role: String::from("tab"),
            label: label.to_owned(),
            command_id: None,
            value: None,
            enabled: true,
            disabled_reason: None,
            unclipped_rect: rect,
            clipped_rect: rect,
            z_layer: crate::inspect::ZLayer::ModalDialog,
            ellipsized: false,
            full_label: None,
            action_rank: None,
        });
    }

    // Exact widget ID `result.tab.1` is found via `Tab("1")`, and positional lookup resolves `fit.tab.output` / `fit.tab.model`.
    let found = find_switch_tab_widget_in_meta(&meta, &ParsedSwitchTabTarget::Tab("fit.tab.output")).expect("explicit fit.tab.output");
    assert_eq!(found.widget_id, "fit.tab.output");
    let found_result = find_switch_tab_widget_in_meta(&meta, &ParsedSwitchTabTarget::Tab("1")).expect("result.tab.1");
    assert_eq!(found_result.widget_id, "result.tab.1");
    assert!(find_switch_tab_widget_in_meta(&meta, &ParsedSwitchTabTarget::Tab("99")).is_none());
}
