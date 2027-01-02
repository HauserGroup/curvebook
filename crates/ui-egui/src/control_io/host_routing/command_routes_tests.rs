use curvebook_doc::{Cell, CellCoord, CellValue, ColumnDesignHint, ColumnTable, DataSheet, ProjectDocument, SheetId, TableArchetype};
use curvebook_engine::Session;
use curvebook_tools::GridCellCoord;
use serde_json::json;

use super::{HostDialogOpener, no_cells_selected_reason, open_host_dialog, resolve_host_command_route};
use crate::UiApp;
use crate::control_io::host_routing::{HostCommandRoute, build_sort_rows_params, contextual_command_params};
use crate::egui_shell::UiIntent;
use crate::egui_shell::command_palette::{PaletteCommandRoute, filter_palette_commands, resolve_shell_command_route};
use crate::menus::tooltips::{command_disabled_reason_for_app, command_tooltip};

#[test]
fn native_menu_exclude_cells_honors_discontiguous_selection_cb1876() {
    let mut doc = ProjectDocument::default();
    let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, 4).expect("column table");
    for r in 0..4 {
        col.data_sets[0].cells[r][0] = Cell::number((r + 1) as f64);
    }
    doc.add_data_sheet(DataSheet::new("d1", "Data 1", TableArchetype::Column(col)).expect("sheet")).expect("add");
    doc.select_in_navigator(&SheetId::new("d1")).expect("select");
    let mut app = UiApp::from_session(Session::from_document(doc));
    app.sync_views();

    app.grid.set_selected_coords_for_sheet(&SheetId::new("d1"), vec![GridCellCoord::new(0, 0, 0), GridCellCoord::new(2, 0, 0)]);

    let route = resolve_host_command_route(&app, None, "table.excludeCells").expect("route");
    let HostCommandRoute::EngineCommand { engine_command_id, params } = route else {
        panic!("expected engine command route for table.excludeCells");
    };
    assert_eq!(engine_command_id, "table.excludeCells");
    assert!(params.get("cells").is_some(), "discontiguous selection must emit `cells`, got {params}");
    assert!(params.get("range").is_none(), "discontiguous selection must not emit bounding `range`");

    app.execute_command(&engine_command_id, params).expect("execute excludeCells");
    let ds = app.document().data_sheet(&SheetId::new("d1")).expect("d1");
    assert!(ds.cell(CellCoord::new(0, 0, 0)).is_some_and(|c| c.excluded), "row 0 must be excluded");
    assert!(!ds.cell(CellCoord::new(1, 0, 0)).is_some_and(|c| c.excluded), "unselected row 1 must NOT be excluded");
    assert!(ds.cell(CellCoord::new(2, 0, 0)).is_some_and(|c| c.excluded), "row 2 must be excluded");
}

#[test]
fn cell_commands_act_only_on_a_table_that_is_shown_and_selected() {
    let mut app = UiApp::new();
    for (cmd, params) in [
        ("sheet.createData", json!({ "sheet_id": "d", "kind": "column", "cols": 2, "rows": 3, "auto_graph": false })),
        ("table.setCell", json!({ "sheet_id": "d", "row": 1, "col": 0, "subcol": 0, "value": 5.0 })),
        ("graph.create", json!({ "sheet_id": "g", "data_sheet_id": "d" })),
    ] {
        app.execute_command(cmd, params).expect("setup");
    }
    let d = SheetId::new("d");
    let commands = ["table.excludeCells", "table.clearCells", "table.duplicateColumn", "table.setCell", "table.setXCells"];
    let ui_exclude = "ui.grid.excludeWithReason";
    for selected in [false, true] {
        if selected {
            app.grid.select_single_for_sheet(&d, GridCellCoord::new(1, 0, 0));
        } else {
            app.grid.clear_selection();
        }
        app.execute_command("sheet.select", json!({ "sheet_id": "g" })).expect("show graph");
        let reason = command_disabled_reason_for_app(&app, "ui.table.clear");
        for cmd in commands {
            assert_eq!(command_tooltip(&app, cmd).map(|t| t.enabled), Some(false), "{cmd}");
            assert_eq!(command_disabled_reason_for_app(&app, cmd), reason, "{cmd}");
            assert_eq!(resolve_host_command_route(&app, None, cmd), Err(reason.to_owned()), "{cmd}");
        }
        for cmd in ["table.excludeCells", "table.clearCells", ui_exclude] {
            assert!(!contextual_command_params(&app, cmd).to_string().contains("\"d\""), "{cmd}");
        }
        assert_eq!(command_tooltip(&app, ui_exclude).map(|t| t.enabled), Some(false));
        assert_eq!(command_disabled_reason_for_app(&app, ui_exclude), reason);
        let seq = app.mutation_seq();
        assert!(crate::dispatch_ui_command(&mut app, ui_exclude, &json!({ "commit": true })).is_err());
        for (cmd, is_ui) in [("table.excludeCells", false), ("table.clearCells", false), ("table.excludeCellsWithReason", false), (ui_exclude, true)]
        {
            let route = resolve_shell_command_route(&app, cmd, is_ui);
            let mut intents = crate::egui_shell::PendingUiIntents::new();
            match route {
                Some(PaletteCommandRoute::EngineCommand { command_id, params }) => {
                    intents.push(UiIntent::EngineCommand { command_id, params });
                }
                Some(PaletteCommandRoute::UiCommand { command_id, params }) => intents.push_ui(command_id, params),
                _ => {}
            }
            let _ = intents.commit_all_if_settled(&mut app, false);
        }
        assert_eq!(app.mutation_seq(), seq, "nothing may change while the table is hidden");
        assert!(!matches!(app.canvas_dialogs.active_dialog, crate::ActiveDialog::ExcludeWithReason { .. }));

        app.execute_command("sheet.select", json!({ "sheet_id": "d" })).expect("show table");
        assert_eq!(command_tooltip(&app, "table.excludeCells").map(|t| t.enabled), Some(true));
        let route = resolve_host_command_route(&app, None, "table.excludeCells");
        if selected {
            let Ok(HostCommandRoute::EngineCommand { engine_command_id, params }) = route else { panic!("{route:?}") };
            app.execute_command(&engine_command_id, params).expect("exclude");
            let ds = app.document().data_sheet(&d).expect("d");
            assert!(ds.cell(CellCoord::new(1, 0, 0)).is_some_and(|c| c.excluded));
            assert!(!ds.cell(CellCoord::new(0, 0, 0)).is_some_and(|c| c.excluded));
        } else {
            assert_eq!(route, Err(no_cells_selected_reason(&app)));
        }
    }
}

#[test]
fn x_range_exclude_clear_delete_and_unselected_duplicate_col_guard() {
    let mut app = UiApp::new();
    app.execute_command("sheet.createData", json!({ "sheet_id": "xy", "kind": "xy", "cols": 2, "rows": 5, "auto_graph": false })).expect("xy");
    app.execute_command("table.setXCells", json!({ "sheet_id": "xy", "start_row": 0, "values": [1.0, 2.0, 3.0, 4.0, 5.0] })).expect("setX");
    app.execute_command("sheet.createData", json!({ "sheet_id": "col", "kind": "column", "cols": 2, "rows": 3, "auto_graph": false })).expect("col");
    let xy = SheetId::new("xy");
    let col = SheetId::new("col");

    // Unselected active Table B must refuse table.duplicateColumn & ui.grid.excludeWithReason (F10).
    app.execute_command("sheet.select", json!({ "sheet_id": "col" })).expect("select col");
    app.grid.clear_selection();
    assert_eq!(resolve_host_command_route(&app, None, "table.duplicateColumn"), Err(no_cells_selected_reason(&app)));
    assert!(crate::dispatch_ui_command(&mut app, "ui.grid.excludeWithReason", &json!({})).is_err());
    assert!(!matches!(app.canvas_dialogs.active_dialog, crate::ActiveDialog::ExcludeWithReason { .. }));
    assert_eq!(app.document().data_sheet(&col).expect("col").archetype.column_count(), 2);

    // Multi-row X range on XY: exclude, clear (both table.clearCells & ui.table.clear), and deleteRows cover full range (F7).
    app.execute_command("sheet.select", json!({ "sheet_id": "xy" })).expect("select xy");
    app.grid.select_x_range_for_sheet(&xy, (0, 0), (2, 0), vec![0, 1, 2]);

    let HostCommandRoute::EngineCommand { engine_command_id, params } =
        resolve_host_command_route(&app, None, "table.excludeCells").expect("exclude X range")
    else {
        panic!("expected engine route for table.excludeCells");
    };
    app.execute_command(&engine_command_id, params).expect("apply X exclude");
    let ds = app.document().data_sheet(&xy).expect("xy");
    assert_eq!((0..4).map(|r| ds.x_or_time_cell(r, 0).is_some_and(|c| c.excluded)).collect::<Vec<_>>(), vec![true, true, true, false]);

    let HostCommandRoute::UiCommand { ui_command_id, params } = resolve_host_command_route(&app, None, "table.clearCells").expect("clear X range")
    else {
        panic!("expected ui.table.clear route for X range");
    };
    assert_eq!(ui_command_id, "ui.table.clear");
    crate::dispatch_ui_command(&mut app, &ui_command_id, &params).expect("exec clear X range");
    let ds = app.document().data_sheet(&xy).expect("xy");
    assert_eq!(
        (0..4).map(|r| ds.x_or_time_cell(r, 0).map(|c| c.value.clone())).collect::<Vec<_>>(),
        vec![Some(CellValue::Empty), Some(CellValue::Empty), Some(CellValue::Empty), Some(CellValue::Number(4.0))]
    );

    app.grid.select_x_range_for_sheet(&xy, (0, 0), (2, 0), vec![0, 1, 2]);
    crate::dispatch_ui_command(&mut app, "ui.table.deleteRows", &json!({})).expect("delete X range rows");
    let ds = app.document().data_sheet(&xy).expect("xy");
    assert_eq!(ds.archetype.row_count(), 2);
    assert_eq!(ds.x_or_time_cell(0, 0).map(|c| &c.value), Some(&CellValue::Number(4.0)));
}

#[test]
fn non_table_sheets_overlays_and_modals_block_table_routes_sort_and_dialogs() {
    let mut app = UiApp::new();
    for (cmd, params) in [
        ("sheet.createData", json!({ "sheet_id": "mv", "kind": "multiple_variables", "cols": 2, "rows": 3, "auto_graph": false })),
        ("sheet.createData", json!({ "sheet_id": "col", "kind": "column", "cols": 2, "rows": 3, "auto_graph": false })),
        ("graph.create", json!({ "sheet_id": "g", "data_sheet_id": "col" })),
    ] {
        app.execute_command(cmd, params).expect("setup");
    }

    // On Column sheet, MV-only dialogs & commands must never silently target hidden MV sheet (F15).
    app.execute_command("sheet.select", json!({ "sheet_id": "col" })).expect("select col");
    for cmd in ["ui.table.recodeLevels.open", "ui.table.openFormulaBar", "table.setVariableRole", "table.recodeLevels"] {
        assert_eq!(command_tooltip(&app, cmd).map(|t| t.enabled), Some(false), "on col: {cmd}");
    }
    assert!(resolve_host_command_route(&app, None, "table.setVariableRole").is_err());
    assert!(crate::dispatch_ui_command(&mut app, "ui.table.openFormulaBar", &json!({})).is_err());
    let recode_out = crate::dispatch_ui_command(&mut app, "ui.table.recodeLevels.open", &json!({})).expect("recode").expect("payload");
    assert_eq!(recode_out["applied"], json!(false));
    assert!(app.egui_views.app_modals.shell_action.is_none());

    // On Graph sheet, sort params must not inject hidden sheet_id (F8) and table dialog routes must refuse (F4/F9).
    app.execute_command("sheet.select", json!({ "sheet_id": "g" })).expect("select g");
    assert!(build_sort_rows_params(&app, "ui.table.sortRowsAsc", None).get("sheet_id").is_none());
    assert!(crate::dispatch_ui_command(&mut app, "ui.table.sortRowsAsc", &json!({})).is_err());
    for cmd in ["table.insertRows", "table.insertColumn", "table.fillSeries", "table.setDisplayDecimals", "table.paste"] {
        assert_eq!(command_tooltip(&app, cmd).map(|t| t.enabled), Some(false), "on graph: {cmd}");
        assert!(resolve_host_command_route(&app, None, cmd).is_err(), "on graph route: {cmd}");
    }
    assert_eq!(command_tooltip(&app, "table.pasteLink").map(|t| t.enabled), Some(false), "on graph tooltip: table.pasteLink");
    assert_eq!(
        resolve_host_command_route(&app, None, "table.pasteLink"),
        Ok(HostCommandRoute::UiDialogOpener { kind: HostDialogOpener::ImportWizardPasteLink, target_sheet_id: None, query: None }),
        "table.pasteLink on Graph must open with target_sheet_id == None (never targeting hidden data table)"
    );
    for ui_cmd in ["ui.table.insertColumnOrRows.open", "ui.table.fillSeries.open", "ui.table.decimalFormat.open"] {
        let out = crate::dispatch_ui_command(&mut app, ui_cmd, &json!({})).expect("ui_cmd").expect("payload");
        assert_eq!(out["applied"], json!(false), "on graph: {ui_cmd}");
        assert!(app.egui_views.app_modals.shell_action.is_none(), "on graph modal: {ui_cmd}");
        assert!(app.egui_views.app_modals.decimal_format_popover.is_none(), "on graph popover: {ui_cmd}");
        assert!(app.egui_views.app_modals.insert_col_rows_popover.is_none(), "on graph popover: {ui_cmd}");
    }

    // Welcome Hub / Launcher / Gallery overlays & blocking modals block table routes & tooltips (F5/F6).
    app.execute_command("sheet.select", json!({ "sheet_id": "col" })).expect("select col");
    app.grid.select_single_for_sheet(&SheetId::new("col"), GridCellCoord::new(0, 0, 0));
    for set_overlay in
        [|a: &mut UiApp| a.nav.welcome.open = true, |a: &mut UiApp| a.egui_views.launcher_open = true, |a: &mut UiApp| a.nav.gallery.open = true]
    {
        app.nav.welcome.open = false;
        app.egui_views.launcher_open = false;
        app.nav.gallery.open = false;
        set_overlay(&mut app);
        assert_eq!(command_tooltip(&app, "table.excludeCells").map(|t| t.enabled), Some(false));
        assert_eq!(command_tooltip(&app, "ui.table.deleteRows").map(|t| t.enabled), Some(false));
        assert!(resolve_host_command_route(&app, None, "table.excludeCells").is_err());
        assert!(build_sort_rows_params(&app, "ui.table.sortRowsAsc", None).get("sheet_id").is_none());
        assert!(crate::dispatch_ui_command(&mut app, "ui.table.deleteRows", &json!({})).is_err());
    }
    app.nav.welcome.open = false;
    app.egui_views.launcher_open = false;
    app.nav.gallery.open = false;
    app.egui_views.app_modals.preferences_open = true;
    assert!(resolve_host_command_route(&app, None, "table.excludeCells").is_err());
    assert!(crate::dispatch_ui_command(&mut app, "ui.table.deleteRows", &json!({})).is_err());
}

fn make_round2_routing_app() -> UiApp {
    let mut app = UiApp::new();
    for (cmd, params) in [
        ("sheet.createData", json!({ "sheet_id": "mv", "kind": "multiple_variables", "cols": 2, "rows": 3, "auto_graph": false })),
        ("sheet.createData", json!({ "sheet_id": "col", "kind": "column", "cols": 2, "rows": 3, "auto_graph": false })),
        ("table.setCell", json!({ "sheet_id": "col", "row": 0, "col": 0, "value": 12.0 })),
        ("graph.create", json!({ "sheet_id": "g", "data_sheet_id": "col", "kind": "column", "initialized": true })),
        ("layout.create", json!({ "sheet_id": "l", "title": "Layout 1" })),
        ("layout.addPanel", json!({ "sheet_id": "l", "graph_sheet_id": "g" })),
        ("layout.addPanel", json!({ "sheet_id": "l", "graph_sheet_id": "g" })),
        ("stats.run", json!({ "sheet_id": "r", "source_sheet_id": "col", "kind": "descriptive_stats" })),
    ] {
        app.execute_command(cmd, params).expect("setup");
    }
    app
}

#[test]
fn round2_f20_f21_route_overlay_and_palette_guards() {
    let mut app = make_round2_routing_app();

    // F20a: Unselected active table must refuse table.excludeCellsWithReason via host route, palette, and contextual params.
    app.execute_command("sheet.select", json!({ "sheet_id": "col" })).expect("select col");
    app.grid.clear_selection();
    assert_eq!(contextual_command_params(&app, "ui.grid.excludeWithReason"), json!({}));
    let HostCommandRoute::UiCommand { ui_command_id, params } =
        resolve_host_command_route(&app, None, "table.excludeCellsWithReason").expect("route")
    else {
        panic!("expected UiCommand route");
    };
    assert_eq!(ui_command_id, "ui.grid.excludeWithReason");
    assert_eq!(params, json!({}), "must not inject explicit sheet_id that bypasses F10 unselected guard");
    assert!(crate::dispatch_ui_command(&mut app, &ui_command_id, &params).is_err());
    assert!(!matches!(app.canvas_dialogs.active_dialog, crate::ActiveDialog::ExcludeWithReason { .. }));

    // F20b: Overlays & blocking modals must refuse host routes & contextual params before injecting sheet_id.
    app.execute_command("sheet.select", json!({ "sheet_id": "mv" })).expect("select mv");
    app.grid.select_single_for_sheet(&SheetId::new("mv"), GridCellCoord::new(0, 0, 0));
    for set_block in [
        |a: &mut UiApp| a.nav.welcome.open = true,
        |a: &mut UiApp| a.egui_views.launcher_open = true,
        |a: &mut UiApp| a.nav.gallery.open = true,
        |a: &mut UiApp| a.egui_views.app_modals.preferences_open = true,
    ] {
        app.nav.welcome.open = false;
        app.egui_views.launcher_open = false;
        app.nav.gallery.open = false;
        app.egui_views.app_modals.preferences_open = false;
        set_block(&mut app);
        for cmd in [
            "table.excludeCellsWithReason",
            "table.setCalculatedVariable",
            "ui.table.openFormulaBar",
            "table.convertArchetype",
            "table.setSubcolumnMode",
            "table.randomSampleRows",
            "edit.undo",
            "edit.redo",
            "edit.copy",
            "ui.canvas.applyPreset",
            "table.pasteLink",
        ] {
            assert!(resolve_host_command_route(&app, None, cmd).is_err(), "blocked route must error for `{cmd}`");
            assert_eq!(contextual_command_params(&app, cmd), json!({}), "blocked contextual_command_params must be empty for `{cmd}`");
        }
    }
    app.nav.welcome.open = false;
    app.egui_views.launcher_open = false;
    app.nav.gallery.open = false;
    app.egui_views.app_modals.preferences_open = false;

    // F21: edit.pasteImage and edit.pasteResultTable must explicitly return None on DataSheet (never fall out of match!).
    assert!(resolve_shell_command_route(&app, "edit.pasteImage", false).is_none());
    assert!(resolve_shell_command_route(&app, "edit.pasteResultTable", false).is_none());
}

#[test]
fn round2_f25_graph_layout_paste_link_and_undo_guards() {
    let mut app = make_round2_routing_app();
    app.execute_command("sheet.select", json!({ "sheet_id": "mv" })).expect("select mv");

    let graph_cmds = [
        "edit.pasteResultTable",
        "graph.restoreAdvisories",
        "graph.dismissAdvisory",
        "graph.setDirectLabelOffset",
        "graph.linkAxes",
        "graph.unlinkAxes",
    ];
    let layout_cmds = ["layout.alignOrigins", "layout.distribute", "layout.equalizeScaling", "layout.reorderPanel", "layout.removePanel"];
    for cmd in graph_cmds.iter().chain(layout_cmds.iter()) {
        assert!(resolve_host_command_route(&app, None, cmd).is_err(), "on DataSheet `{cmd}` must refuse");
        assert_eq!(command_tooltip(&app, cmd).map(|t| t.enabled), Some(false), "on DataSheet tooltip `{cmd}`");
    }
    app.execute_command("sheet.select", json!({ "sheet_id": "g" })).expect("select g");
    for cmd in graph_cmds {
        assert!(resolve_host_command_route(&app, None, cmd).is_ok(), "on active Graph `{cmd}` must route");
    }
    for cmd in ["table.convertArchetype", "table.setSubcolumnMode", "table.randomSampleRows"] {
        assert!(resolve_host_command_route(&app, None, cmd).is_err(), "on Graph `{cmd}` must refuse");
        assert_eq!(command_tooltip(&app, cmd).map(|t| t.enabled), Some(false), "on Graph tooltip `{cmd}`");
    }
    // table.pasteLink on Graph allows reopening ImportWizard with target_sheet_id == None even while ImportWizard is open,
    // while refusing on frozen DataSheet.
    app.grid.import.open = true;
    app.grid.import.target_sheet_id = Some(SheetId::new("col"));
    let HostCommandRoute::UiDialogOpener { kind: HostDialogOpener::ImportWizardPasteLink, target_sheet_id: None, .. } =
        resolve_host_command_route(&app, None, "table.pasteLink").expect("pasteLink on graph")
    else {
        panic!("expected ImportWizardPasteLink with target_sheet_id == None on Graph");
    };
    open_host_dialog(&mut app, HostDialogOpener::ImportWizardPasteLink, None, None).expect("open pasteLink on graph");
    assert_eq!(app.grid.import.target_sheet_id, None, "must clear stale target_sheet_id on Graph");
    app.grid.import.open = false;

    app.execute_command("sheet.select", json!({ "sheet_id": "col" })).expect("select col");
    app.execute_command("sheet.freeze", json!({ "sheet_id": "col" })).expect("freeze col");
    assert!(resolve_host_command_route(&app, None, "table.pasteLink").is_err(), "frozen DataSheet must refuse table.pasteLink");
    assert!(open_host_dialog(&mut app, HostDialogOpener::ImportWizardPasteLink, None, None).is_err());
    app.execute_command("sheet.unfreeze", json!({ "sheet_id": "col" })).expect("unfreeze col");

    app.execute_command("sheet.select", json!({ "sheet_id": "l" })).expect("select layout");
    for cmd in layout_cmds {
        assert!(resolve_host_command_route(&app, None, cmd).is_ok(), "on active Layout `{cmd}` must route");
    }
}

#[test]
fn round3_f33_f36_canvas_preset_palette_and_undo_overlay_guards() {
    let mut app = make_round2_routing_app();

    // F33: graph.applyCanvasPreset, layout.applyCanvasPreset, and ui.canvas.applyPreset disable
    // and refuse host/shell routing on DataSheet without injecting a hidden sheet_id.
    app.execute_command("sheet.select", json!({ "sheet_id": "col" })).expect("select col");
    for cmd in ["graph.applyCanvasPreset", "layout.applyCanvasPreset", "ui.canvas.applyPreset"] {
        assert_eq!(command_tooltip(&app, cmd).map(|t| t.enabled), Some(false), "on DataSheet tooltip `{cmd}`");
        assert!(resolve_host_command_route(&app, None, cmd).is_err(), "on DataSheet route `{cmd}` must refuse");
        assert!(contextual_command_params(&app, cmd).get("sheet_id").is_none(), "on DataSheet `{cmd}` must not inject hidden sheet_id");
    }
    let palette_hits = filter_palette_commands(&app, "select", 64);
    let x_col = palette_hits.iter().find(|e| e.id == "ui.select.xColumn").expect("Column table must still list disabled ui.select.xColumn");
    assert!(!x_col.enabled, "ui.select.xColumn must be listed as disabled on Column table");
    let all_palette = filter_palette_commands(&app, "", 512);
    assert!(!all_palette.iter().any(|e| e.id == "graph.applyStyle"), "unlocalized graph.applyStyle must not be listed on DataSheet");

    // F36: Undo/Redo behind Welcome/Gallery/Launcher & pending-edit Undo/Redo parity.
    assert!(command_tooltip(&app, "edit.undo").is_some_and(|t| t.enabled));
    app.nav.gallery.open = true;
    assert_eq!(command_tooltip(&app, "edit.undo").map(|t| t.enabled), Some(false), "edit.undo disabled behind Gallery");
    let edit_menu_copy_enabled = crate::menus::curated_menu_bar(&app)
        .into_iter()
        .find(|s| s.menu_key == "menu.edit")
        .and_then(|s| s.into_flat_actions().into_iter().find(|t| t.command_id == "edit.copy"))
        .map(|t| t.enabled);
    assert_eq!(edit_menu_copy_enabled, Some(false), "edit.copy disabled behind Gallery");
    app.nav.gallery.open = false;
    app.nav.welcome.open = true;
    assert_eq!(command_tooltip(&app, "edit.undo").map(|t| t.enabled), Some(false), "edit.undo disabled behind Welcome");
}

#[test]
fn round4_f35_annotation_image_and_transform_stage_guards() {
    let mut app = make_round2_routing_app();
    let assert_all = |app: &UiApp, cmds: &[&str], expect_enabled: bool, ctx: &str| {
        for &cmd in cmds {
            assert_eq!(command_tooltip(app, cmd).map(|t| t.enabled), Some(expect_enabled), "{ctx} tooltip `{cmd}`");
            assert_eq!(resolve_host_command_route(app, None, cmd).is_ok(), expect_enabled, "{ctx} route `{cmd}`");
        }
    };

    // F35a: graph.addAnnotation & layout.addPanel strictly require an active matching figure sheet;
    // transform.run, graph.insertImage, and layout.insertImage always disable behind overlays.
    app.execute_command("sheet.select", json!({ "sheet_id": "col" })).expect("select col");
    assert_all(&app, &["graph.addAnnotation", "layout.addPanel"], false, "on DataSheet");
    assert_all(&app, &["transform.run"], true, "on visible DataSheet");
    app.nav.gallery.open = true;
    assert_all(&app, &["transform.run", "graph.insertImage", "layout.insertImage"], false, "DataSheet behind Gallery");
    app.nav.gallery.open = false;

    app.execute_command("sheet.select", json!({ "sheet_id": "g" })).expect("select g");
    assert_eq!(command_tooltip(&app, "graph.applyCanvasPreset").map(|t| t.enabled), Some(true));
    assert_all(&app, &["graph.addAnnotation", "graph.insertImage"], true, "on Graph");
    assert_all(&app, &["layout.addPanel"], false, "on Graph");
    app.nav.gallery.open = true;
    assert_all(&app, &["graph.addAnnotation", "graph.insertImage"], false, "Graph behind Gallery");
    app.nav.gallery.open = false;

    app.execute_command("sheet.select", json!({ "sheet_id": "l" })).expect("select l");
    assert_eq!(command_tooltip(&app, "layout.applyCanvasPreset").map(|t| t.enabled), Some(true));
    assert_all(&app, &["layout.addPanel", "layout.insertImage"], true, "on Layout");
    assert_all(&app, &["graph.addAnnotation"], false, "on Layout");
    app.egui_views.launcher_open = true;
    assert_all(&app, &["layout.addPanel", "layout.insertImage"], false, "Layout behind Launcher");
    app.egui_views.launcher_open = false;
}

/// `F35b` guard: `graph.insertImage` and `layout.insertImage` strictly require an active matching
/// unfrozen Graph/Layout sheet across tooltips, host routing, and shell/palette routing.
#[test]
fn f35b_insert_image_on_data_sheet_targets_hidden_graph_tripwire() {
    let mut app = make_round2_routing_app();
    app.execute_command("sheet.select", json!({ "sheet_id": "col" })).expect("select col");
    for cmd in ["graph.insertImage", "layout.insertImage"] {
        assert_eq!(command_tooltip(&app, cmd).map(|t| t.enabled), Some(false), "F35b: DataSheet tooltip `{cmd}`");
        assert!(resolve_host_command_route(&app, None, cmd).is_err(), "F35b: DataSheet host route `{cmd}` must refuse");
        assert!(resolve_shell_command_route(&app, cmd, false).is_none(), "F35b: DataSheet shell route `{cmd}` must refuse");
    }
    app.execute_command("sheet.select", json!({ "sheet_id": "g" })).expect("select g");
    assert_eq!(command_tooltip(&app, "layout.insertImage").map(|t| t.enabled), Some(false));
    assert!(resolve_host_command_route(&app, None, "layout.insertImage").is_err());
    assert!(resolve_shell_command_route(&app, "layout.insertImage", false).is_none());

    app.execute_command("sheet.select", json!({ "sheet_id": "l" })).expect("select l");
    assert_eq!(command_tooltip(&app, "graph.insertImage").map(|t| t.enabled), Some(false));
    assert!(resolve_host_command_route(&app, None, "graph.insertImage").is_err());
    assert!(resolve_shell_command_route(&app, "graph.insertImage", false).is_none());
}

/// `F33b` guard: host-routed and UI-dispatched `*applyCanvasPreset` commands from an active
/// `DataSheet` (or mismatched figure sheet) refuse and leave hidden Graph `g` untouched.
#[test]
fn f33b_host_routed_apply_canvas_preset_from_data_sheet_tripwire() {
    let mut app = UiApp::new();
    for (cmd, params) in [
        ("sheet.createData", json!({ "sheet_id": "col", "kind": "column", "cols": 2, "rows": 2, "auto_graph": false })),
        ("graph.create", json!({ "sheet_id": "g", "data_sheet_id": "col", "kind": "column", "initialized": true })),
        ("layout.create", json!({ "sheet_id": "l", "title": "Layout 1" })),
        ("sheet.select", json!({ "sheet_id": "col" })),
    ] {
        app.execute_command(cmd, params).expect(cmd);
    }
    let gid = SheetId::new("g");
    let before = app.document().graph_sheet(&gid).expect("g").spec.canvas_size_pt;
    assert!(resolve_host_command_route(&app, None, "graph.applyCanvasPreset:DoubleColumn180mm").is_err());
    assert!(resolve_host_command_route(&app, None, "layout.applyCanvasPreset:DoubleColumn180mm").is_err());
    assert!(resolve_host_command_route(&app, None, "ui.canvas.applyPreset:DoubleColumn180mm").is_err());
    assert!(resolve_shell_command_route(&app, "graph.applyCanvasPreset", false).is_none());
    assert!(resolve_shell_command_route(&app, "layout.applyCanvasPreset", false).is_none());
    assert!(crate::control_io::dispatch_ui_command(&mut app, "ui.canvas.applyPreset", &json!({ "preset": "DoubleColumn180mm" })).is_err());
    let after = app.document().graph_sheet(&gid).expect("g").spec.canvas_size_pt;
    assert_eq!(after, before, "F33b: applyCanvasPreset from DataSheet must not resize hidden Graph `g` ({before:?} -> {after:?})");

    // Layout active -> graph.applyCanvasPreset must refuse across tooltip, host route, and shell route.
    app.execute_command("sheet.select", json!({ "sheet_id": "l" })).expect("select l");
    assert_eq!(command_tooltip(&app, "graph.applyCanvasPreset").map(|t| t.enabled), Some(false));
    assert!(resolve_host_command_route(&app, None, "graph.applyCanvasPreset:DoubleColumn180mm").is_err());
    assert!(resolve_shell_command_route(&app, "graph.applyCanvasPreset", false).is_none());
}
