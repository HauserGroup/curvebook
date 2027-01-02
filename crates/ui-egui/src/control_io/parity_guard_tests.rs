//! Systemic parity guards for `control_io`, all 7 `inspect_bridge` GUI actions, and all
//! `UI_COMMANDS` entries: unknown-key rejection, `params_doc` alignment, newly wired dialog
//! prefill parameters, and inapplicable/conflicting-option enforcement.

use std::sync::Arc;

use curvebook_doc::{EquationDisplayMode, PowerTestFamily, SheetId};
use serde_json::{Value, json};

use crate::dialogs_canvas::{ActiveDialog, ExportFigureFormat, RandomizationSchemeKind, SimDistKind};
use crate::egui_shell::inspect_bridge::parse_pointer_gesture_params;
use crate::menus::UI_COMMANDS;
use crate::{StubPlatformClipboardAdapter, UiApp};

use super::handle_control_line;

fn build_parity_workspace() -> Result<UiApp, String> {
    let mut app = UiApp::new();
    app.set_clipboard_adapter(Arc::new(StubPlatformClipboardAdapter::new()));
    for (id, params) in [
        ("sheet.createData", json!({ "sheet_id": "ds-xy", "kind": "xy", "cols": 2, "rows": 4, "auto_graph": false })),
        ("table.setXCells", json!({ "sheet_id": "ds-xy", "values": [1.0, 2.0, 3.0, 4.0] })),
        ("table.setCells", json!({ "sheet_id": "ds-xy", "rows": [[10.0, 12.0], [20.0, 24.0], [30.0, 35.0], [40.0, 46.0]] })),
        ("sheet.createData", json!({ "sheet_id": "ds-col", "kind": "column", "cols": 2, "rows": 4, "auto_graph": false })),
        ("table.setCells", json!({ "sheet_id": "ds-col", "rows": [[1.0, 5.0], [2.0, 6.0], [3.0, 7.0], [4.0, 8.0]] })),
        ("sheet.createData", json!({ "sheet_id": "ds-mv", "kind": "multiple_variables", "cols": 2, "rows": 3, "auto_graph": false })),
        ("fit.run", json!({ "sheet_id": "rs-fit", "source_sheet_id": "ds-xy", "kind": "linear_regression" })),
        ("graph.create", json!({ "sheet_id": "gs-1", "data_sheet_id": "ds-xy", "title": "Graph 1" })),
        ("graph.create", json!({ "sheet_id": "gs-2", "data_sheet_id": "ds-col", "title": "Graph 2" })),
        ("layout.create", json!({ "sheet_id": "ly-1", "title": "Layout 1" })),
        ("layout.addPanel", json!({ "sheet_id": "ly-1", "graph_sheet_id": "gs-1", "bounds_pt": [20.0, 20.0, 180.0, 140.0] })),
        ("layout.addPanel", json!({ "sheet_id": "ly-1", "graph_sheet_id": "gs-2", "bounds_pt": [220.0, 20.0, 180.0, 140.0] })),
    ] {
        app.execute_command(id, params).map_err(|e| format!("{id}: {e}"))?;
    }
    app.sync_views();
    Ok(app)
}

fn send_ctrl(app: &mut UiApp, method: &str, params: Value) -> Value {
    let line = json!({ "id": method, "method": method, "params": params }).to_string();
    let raw = handle_control_line(app, &line);
    serde_json::from_str(&raw).unwrap_or_else(|e| panic!("invalid JSON response for `{method}`: {e}: {raw}"))
}

fn assert_bad_input_pointer(app: &mut UiApp, method: &str, params: Value, expected_pointer: &str) {
    let resp = send_ctrl(app, method, params.clone());
    assert_eq!(resp["ok"], json!(false), "expected `{method}`({params}) to fail, got: {resp}");
    assert_eq!(resp["error_detail"]["code"], json!("bad_input"), "expected bad_input for `{method}`({params}), got: {resp}");
    assert_eq!(
        resp["error_detail"]["details"]["pointer"],
        json!(expected_pointer),
        "expected pointer `{expected_pointer}` for `{method}`({params}), got: {resp}"
    );
}

#[test]
fn all_control_methods_gui_actions_and_ui_commands_reject_unknown_keys_with_pointer() -> Result<(), String> {
    let mut app = build_parity_workspace()?;
    let probe = json!({ "__unknown_parity_probe__": true });

    // 1. All 13 top-level control methods.
    let control_methods: &[(&str, Value)] = &[
        ("app.quit", probe.clone()),
        ("ping", probe.clone()),
        ("command.list", probe.clone()),
        ("ui.state", probe.clone()),
        ("state.snapshot", probe.clone()),
        ("doc.inspect", probe.clone()),
        ("doc.export", probe.clone()),
        ("doc.export", json!({ "format": "svg", "__unknown_parity_probe__": true })),
        ("render.svg", probe.clone()),
        ("render.pdf", probe.clone()),
        ("render.preview", probe.clone()),
        ("engine.execute", probe.clone()),
        ("command.run", probe.clone()),
        ("command.run", json!({ "command": "ping", "params": {}, "__unknown_parity_probe__": true })),
        ("command.batch", json!({ "commands": [], "__unknown_parity_probe__": true })),
    ];
    for (method, params) in control_methods {
        assert_bad_input_pointer(&mut app, method, params.clone(), "/__unknown_parity_probe__");
    }
    // Nested batch item sibling key alongside explicit `params` (wrapped in batch error `cause`).
    let batch_step_resp =
        send_ctrl(&mut app, "command.batch", json!({ "commands": [{ "command": "ping", "params": {}, "__unknown_parity_probe__": true }] }));
    assert_eq!(batch_step_resp["ok"], json!(false), "nested batch probe: {batch_step_resp}");
    assert_eq!(batch_step_resp["error_detail"]["code"], json!("bad_input"), "nested batch probe: {batch_step_resp}");
    assert_eq!(
        batch_step_resp["error_detail"]["cause"]["details"]["pointer"],
        json!("/__unknown_parity_probe__"),
        "nested batch probe cause pointer: {batch_step_resp}"
    );

    // 2. All 7 `inspect_bridge` GUI actions (top-level + nested viewport/metrics/modifiers).
    for action in ["ui.inspect", "ui.screenshot", "ui.invoke_menu", "ui.pointer_gesture", "ui.type_text", "ui.press_key", "ui.switch_tab"] {
        assert_bad_input_pointer(&mut app, action, probe.clone(), "/__unknown_parity_probe__");
    }
    assert_bad_input_pointer(
        &mut app,
        "ui.inspect",
        json!({ "viewport": { "__unknown_parity_probe__": true } }),
        "/viewport/__unknown_parity_probe__",
    );
    assert_bad_input_pointer(
        &mut app,
        "ui.press_key",
        json!({ "key": "Enter", "modifiers": { "__unknown_parity_probe__": true } }),
        "/modifiers/__unknown_parity_probe__",
    );

    // 3. Every single entry in `UI_COMMANDS` (100% coverage).
    let mut covered = 0usize;
    for spec in UI_COMMANDS {
        assert_bad_input_pointer(&mut app, spec.id, probe.clone(), "/__unknown_parity_probe__");
        covered += 1;
    }
    assert_eq!(covered, UI_COMMANDS.len(), "every UI_COMMANDS entry must be probed");
    Ok(())
}

#[test]
fn ui_commands_params_doc_keys_are_accepted_by_handlers() -> Result<(), String> {
    let mut app = build_parity_workspace()?;
    for spec in UI_COMMANDS {
        let doc_val: Value = serde_json::from_str(spec.params_doc).unwrap_or_else(|e| panic!("invalid params_doc JSON on `{}`: {e}", spec.id));
        let Some(obj) = doc_val.as_object() else {
            continue;
        };
        for key in obj.keys() {
            let resp = send_ctrl(&mut app, spec.id, json!({ key.as_str(): Value::Null }));
            let ptr = resp["error_detail"]["details"]["pointer"].as_str();
            let msg = resp["error"].as_str().unwrap_or_default();
            assert!(
                !(resp["ok"] == json!(false) && ptr == Some(format!("/{key}").as_str()) && msg.contains("unknown parameter")),
                "documented params_doc key `{key}` on `{}` was rejected as unknown: {resp}",
                spec.id
            );
        }
    }
    Ok(())
}

#[test]
fn seven_dialogs_wire_prefill_params() -> Result<(), String> {
    let mut app = build_parity_workspace()?;

    let pw = send_ctrl(&mut app, "ui.powerWizard.open", json!({ "family": "OneWayAnova" }));
    assert_eq!(pw["ok"], json!(true), "powerWizard: {pw}");
    assert_eq!(app.canvas_dialogs.power_wizard.family, PowerTestFamily::OneWayAnova);
    assert_bad_input_pointer(&mut app, "ui.powerWizard.open", json!({ "family": "bogus_family" }), "/family");

    let eq = send_ctrl(&mut app, "ui.layout.equalizeScaling.open", json!({ "sheet_id": "ly-1", "mode": "explicit_percent", "percent": 75.0 }));
    assert_eq!(eq["ok"], json!(true), "equalizeScaling: {eq}");
    assert_eq!(app.canvas_dialogs.equalize_scaling.mode, "explicit_percent");
    assert!((app.canvas_dialogs.equalize_scaling.explicit_percent - 75.0).abs() < 1e-9);
    assert_bad_input_pointer(
        &mut app,
        "ui.layout.equalizeScaling.open",
        json!({ "sheet_id": "ly-1", "mode": "match_smallest", "percent": 75.0 }),
        "/percent",
    );
    assert_bad_input_pointer(
        &mut app,
        "ui.layout.equalizeScaling.open",
        json!({ "sheet_id": "ly-1", "mode": "explicit_percent", "percent": 999.0 }),
        "/percent",
    );

    let rg = send_ctrl(
        &mut app,
        "ui.table.randomizeGroups",
        json!({ "groups": ["Placebo", { "label": "Drug", "weight": 2 }], "subject_count": 18, "scheme": "permuted_block", "seed": 77 }),
    );
    assert_eq!(rg["ok"], json!(true), "randomizeGroups: {rg}");
    assert_eq!(app.canvas_dialogs.randomize_groups.groups, vec![(String::from("Placebo"), 1), (String::from("Drug"), 2)]);
    assert_eq!(app.canvas_dialogs.randomize_groups.subject_count, 18);
    assert_eq!(app.canvas_dialogs.randomize_groups.scheme, RandomizationSchemeKind::PermutedBlock);
    assert_eq!(app.canvas_dialogs.randomize_groups.seed, 77);
    assert_bad_input_pointer(&mut app, "ui.table.randomizeGroups", json!({ "scheme": "invalid" }), "/scheme");
    assert_bad_input_pointer(&mut app, "ui.table.randomizeGroups", json!({ "seed": 0 }), "/seed");

    let rs =
        send_ctrl(&mut app, "ui.table.randomSampleRows", json!({ "source_sheet_id": "ds-col", "sample_size": 2, "seed": 99, "stratify_column": 1 }));
    assert_eq!(rs["ok"], json!(true), "randomSampleRows: {rs}");
    assert_eq!(app.canvas_dialogs.random_sample_rows.sample_size, 2);
    assert_eq!(app.canvas_dialogs.random_sample_rows.seed, 99);
    assert_eq!(app.canvas_dialogs.random_sample_rows.stratify_column, Some(1));
    assert_bad_input_pointer(
        &mut app,
        "ui.table.randomSampleRows",
        json!({ "source_sheet_id": "ds-col", "stratify_column": 99 }),
        "/stratify_column",
    );

    let sd = send_ctrl(
        &mut app,
        "ui.table.simulateDistributions",
        json!({ "n_rows": 25, "seed": 7, "columns": [{ "name": "Conc", "distribution": "gaussian", "mean": 10.0, "sd": 2.5 }] }),
    );
    assert_eq!(sd["ok"], json!(true), "simulateDistributions: {sd}");
    assert_eq!(app.canvas_dialogs.simulate_distributions.n_rows, 25);
    assert_eq!(app.canvas_dialogs.simulate_distributions.seed, 7);
    assert_eq!(app.canvas_dialogs.simulate_distributions.columns.len(), 1);
    assert_eq!(app.canvas_dialogs.simulate_distributions.columns[0].distribution, SimDistKind::Gaussian);
    assert_eq!(app.canvas_dialogs.simulate_distributions.columns[0].name, "Conc");
    assert_bad_input_pointer(
        &mut app,
        "ui.table.simulateDistributions",
        json!({ "columns": [{ "distribution": "gaussian", "lambda": 3.0 }] }),
        "/columns/0/lambda",
    );

    let eq_ins = send_ctrl(&mut app, "ui.graph.insertModelEquation", json!({ "sheet_id": "gs-1", "result_sheet_id": "rs-fit", "mode": "symbolic" }));
    assert_eq!(eq_ins["ok"], json!(true), "insertModelEquation: {eq_ins}");
    assert_eq!(app.canvas_dialogs.insert_model_equation.result_sheet_id, Some(SheetId::new("rs-fit")));
    assert_eq!(app.canvas_dialogs.insert_model_equation.mode, EquationDisplayMode::Symbolic);
    assert_bad_input_pointer(&mut app, "ui.graph.insertModelEquation", json!({ "sheet_id": "gs-1", "mode": "latex" }), "/mode");

    let cg = send_ctrl(
        &mut app,
        "ui.graph.create.open",
        json!({ "data_sheet_id": "ds-col", "kind": "column", "one_per_data_set": true, "y_axis_title": "Response" }),
    );
    assert_eq!(cg["ok"], json!(true), "graph.create.open: {cg}");
    assert_eq!(app.canvas_dialogs.create_graph.kind_slug, "column");
    assert!(app.canvas_dialogs.create_graph.one_per_data_set);
    assert_eq!(app.canvas_dialogs.create_graph.y_axis_title, "Response");
    assert_bad_input_pointer(&mut app, "ui.graph.create.open", json!({ "data_sheet_id": "ds-col", "kind": "pie3d" }), "/kind");
    Ok(())
}

#[test]
fn format_points_aliases_and_export_figure_jpg_work() -> Result<(), String> {
    let mut app = build_parity_workspace()?;

    // `ui.formatPoints.open` honors `graph_id`/`graph_sheet_id` and rejects conflicting targets.
    let fp = send_ctrl(&mut app, "ui.formatPoints.open", json!({ "graph_id": "gs-2" }));
    assert_eq!(fp["ok"], json!(true), "formatPoints graph_id: {fp}");
    assert_eq!(fp["result"]["graph_sheet_id"], json!("gs-2"));
    assert_eq!(app.canvas_dialogs.active_dialog, ActiveDialog::FormatSelectedPoints { graph_sheet_id: SheetId::new("gs-2") });
    let fp2 = send_ctrl(&mut app, "ui.formatPoints.open", json!({ "graph_sheet_id": "gs-1" }));
    assert_eq!(fp2["ok"], json!(true), "formatPoints graph_sheet_id: {fp2}");
    assert_eq!(fp2["result"]["graph_sheet_id"], json!("gs-1"));
    assert_bad_input_pointer(&mut app, "ui.formatPoints.open", json!({ "sheet_id": "gs-1", "graph_id": "gs-2" }), "/graph_id");

    // 4. `ui.export.figure.open` supports `"jpg"` / `"jpeg"`.
    for fmt in ["jpg", "jpeg"] {
        let ef = send_ctrl(&mut app, "ui.export.figure.open", json!({ "sheet_id": "gs-1", "format": fmt }));
        assert_eq!(ef["ok"], json!(true), "export.figure.open {fmt}: {ef}");
        assert_eq!(app.canvas_dialogs.export_figure.format, ExportFigureFormat::Jpg);
    }
    Ok(())
}

#[test]
fn control_io_and_gui_actions_reject_inapplicable_and_conflicting_options() -> Result<(), String> {
    let mut app = build_parity_workspace()?;

    // Export / render / inspect / engine.execute applicability gates.
    assert_bad_input_pointer(&mut app, "render.pdf", json!({ "all": true, "sheet_id": "gs-1" }), "/sheet_id");
    assert_bad_input_pointer(&mut app, "doc.export", json!({ "format": "svg", "grayscale": false }), "/grayscale");
    assert_bad_input_pointer(&mut app, "doc.export", json!({ "format": "png", "svg_outline_text": false }), "/svg_outline_text");
    assert_bad_input_pointer(&mut app, "doc.export", json!({ "format": "svg", "pdf_outline_text": false }), "/pdf_outline_text");
    assert_bad_input_pointer(&mut app, "doc.export", json!({ "format": "png", "all_graphs": false }), "/all_graphs");
    assert_bad_input_pointer(&mut app, "doc.export", json!({ "format": "pdf", "sheet_id": "gs-1", "transparent_bg": false }), "/transparent_bg");
    assert_bad_input_pointer(&mut app, "doc.export", json!({ "format": "jpg", "sheet_id": "gs-1", "transparent_bg": false }), "/transparent_bg");
    // DataSheet CSV export accepts omitted `tidy` (defaults to false) and refuses explicit `tidy: true`.
    assert_eq!(send_ctrl(&mut app, "doc.export", json!({ "format": "csv", "sheet_id": "ds-col" }))["ok"], json!(true));
    assert_eq!(send_ctrl(&mut app, "doc.export", json!({ "format": "csv", "sheet_id": "ds-col", "tidy": true }))["ok"], json!(false));

    assert_bad_input_pointer(&mut app, "doc.inspect", json!({ "inventory_only": true, "sheet_id": "ds-xy" }), "/sheet_id");
    assert_bad_input_pointer(&mut app, "doc.inspect", json!({ "inventory_only": true, "include_cells": true }), "/include_cells");
    assert_bad_input_pointer(&mut app, "engine.execute", json!({ "command": "edit.undo", "command_id": "edit.undo" }), "/command");

    // 7 inspect_bridge GUI actions: inapplicable / conflicting options.
    assert_bad_input_pointer(&mut app, "ui.inspect", json!({ "scope": "nonexistent_scope" }), "/scope");
    assert_bad_input_pointer(&mut app, "ui.inspect", json!({ "viewport": {}, "metrics": {} }), "/metrics");
    assert_bad_input_pointer(&mut app, "ui.screenshot", json!({ "region": "canvas", "target": "dialog" }), "/target");
    assert_bad_input_pointer(&mut app, "ui.screenshot", json!({ "dpi": 144, "scale_factor": 2.0 }), "/scale_factor");
    assert_bad_input_pointer(&mut app, "ui.screenshot", json!({ "scale_factor": 12.0 }), "/scale_factor");
    assert_bad_input_pointer(&mut app, "ui.invoke_menu", json!({ "command_id": "ui.gallery.toggle", "path": "View/Sheet Gallery" }), "/path");
    assert_bad_input_pointer(&mut app, "ui.invoke_menu", json!({ "command_id": "ui.gallery.toggle", "command": "ui.gallery.toggle" }), "/command");

    assert_bad_input_pointer(&mut app, "ui.pointer_gesture", json!({ "action": "click", "x": 10.0, "y": 10.0, "delta_y": 100.0 }), "/delta_y");
    assert_bad_input_pointer(&mut app, "ui.pointer_gesture", json!({ "action": "click", "x": 10.0, "y": 10.0, "scale_delta": 1.2 }), "/scale_delta");
    assert_bad_input_pointer(&mut app, "ui.pointer_gesture", json!({ "action": "click", "x": 10.0, "y": 10.0, "to_x": 20.0, "to_y": 20.0 }), "/to_x");
    assert_bad_input_pointer(
        &mut app,
        "ui.pointer_gesture",
        json!({ "action": "right_click", "x": 10.0, "y": 10.0, "button": "primary" }),
        "/button",
    );
    assert_bad_input_pointer(&mut app, "ui.pointer_gesture", json!({ "action": "wheel", "x": 10.0, "y": 10.0, "button": "primary" }), "/button");
    assert_bad_input_pointer(
        &mut app,
        "ui.pointer_gesture",
        json!({ "action": "hover", "widget_id": "toolbar.analyze", "hover_fraction_x": 0.5 }),
        "/hover_fraction_x",
    );
    assert_bad_input_pointer(
        &mut app,
        "ui.pointer_gesture",
        json!({ "action": "click", "widget_id": "power.curve_hover", "hover_fraction_x": 0.5 }),
        "/hover_fraction_x",
    );
    // Pinned MCP parity: hover_fraction_x + hover_n together on power.curve_hover remains valid!
    parse_pointer_gesture_params(&json!({ "action": "hover", "widget_id": "power.curve_hover", "hover_fraction_x": 0.45, "hover_n": 18.0 }), 0.0)
        .map_err(|e| format!("pinned power.curve_hover dual params must parse: {e}"))?;

    assert_bad_input_pointer(&mut app, "ui.type_text", json!({ "text": "x", "clear_first": true, "replace": false }), "/replace");
    assert_bad_input_pointer(&mut app, "ui.type_text", json!({ "text": "x", "submit": true, "commit_enter": true }), "/commit_enter");
    assert_bad_input_pointer(&mut app, "ui.press_key", json!({ "key": "Enter", "shift": true, "modifiers": { "ctrl": true } }), "/shift");
    assert_bad_input_pointer(&mut app, "ui.switch_tab", json!({ "sheet_id": "ds-xy", "tab": "0" }), "/tab");
    assert_bad_input_pointer(&mut app, "ui.switch_tab", json!({ "tab": "0", "tab_id": "1" }), "/tab");

    // UI commands: range, conflict, and applicability checks.
    assert_bad_input_pointer(&mut app, "ui.print.open", json!({ "copies": 0 }), "/copies");
    assert_bad_input_pointer(&mut app, "ui.print.open", json!({ "copies": 1000 }), "/copies");
    assert_bad_input_pointer(&mut app, "ui.print.open", json!({ "scale_percent": 5.0 }), "/scale_percent");
    assert_bad_input_pointer(&mut app, "ui.print.open", json!({ "scale_percent": 500.0 }), "/scale_percent");
    assert_bad_input_pointer(&mut app, "ui.inspector.open", json!({ "sheet_id": "gs-1", "axis": "x", "target_axis": "y" }), "/target_axis");
    assert_bad_input_pointer(&mut app, "ui.inspector.open", json!({ "sheet_id": "gs-1", "series_index": 99 }), "/series_index");
    assert_eq!(send_ctrl(&mut app, "ui.inspector.open", json!({ "sheetId": "gs-1", "tab": "axes" }))["ok"], json!(true));
    assert_bad_input_pointer(&mut app, "ui.brush.point", json!({ "clear": true, "row": 0 }), "/row");
    assert_bad_input_pointer(
        &mut app,
        "ui.result.inspectDiagnostics",
        json!({ "result_sheet_id": "rs-fit", "tab_id": "summary", "tab_index": 0 }),
        "/tab_index",
    );
    assert_bad_input_pointer(&mut app, "ui.table.deleteRows", json!({ "sheet_id": "ds-col", "rows": [0], "start_row": 0 }), "/start_row");
    assert_bad_input_pointer(&mut app, "ui.table.deleteRows", json!({ "sheet_id": "ds-col", "count": 2 }), "/count");
    assert_bad_input_pointer(&mut app, "ui.table.deleteColumns", json!({ "sheet_id": "ds-col", "cols": [0], "col": 0 }), "/col");
    assert_bad_input_pointer(
        &mut app,
        "ui.graph.compactLetterDisplay",
        json!({ "sheet_id": "gs-2", "enabled": false, "result_sheet_id": "rs-fit" }),
        "/result_sheet_id",
    );
    assert_bad_input_pointer(&mut app, "ui.text.setSize", json!({ "font_size_pt": 200.0 }), "/font_size_pt");
    assert_bad_input_pointer(&mut app, "ui.table.fillSeries.open", json!({ "sheet_id": "ds-xy", "target": "bogus" }), "/target");
    assert_bad_input_pointer(&mut app, "ui.table.fillSeries.open", json!({ "sheet_id": "ds-xy", "target": "x_column", "col": 0 }), "/col");
    assert_bad_input_pointer(&mut app, "ui.table.sortRowsAsc", json!({ "sheet_id": "ds-xy", "by": "x", "col": 0 }), "/col");
    assert_bad_input_pointer(&mut app, "ui.analyze.quick", json!({ "sheet_id": "ds-xy", "preset": "fit_linear", "kind": "fit_linear" }), "/kind");
    Ok(())
}

#[test]
fn control_io_alias_conflicts_null_first_alias_mcp_bounds_and_csv_tidy_parity() -> Result<(), String> {
    let mut app = build_parity_workspace()?;

    // 1. Conflicting duplicate aliases must be rejected with BadInput & JSON pointer where applicable.
    assert_bad_input_pointer(&mut app, "render.svg", json!({ "sheet_id": "gs-1", "sheetId": "gs-1" }), "/sheetId");
    assert_bad_input_pointer(&mut app, "render.pdf", json!({ "sheet_id": "gs-1", "sheetId": "gs-1" }), "/sheetId");
    assert_bad_input_pointer(&mut app, "render.preview", json!({ "sheet_id": "gs-1", "sheetId": "gs-1" }), "/sheetId");
    assert_bad_input_pointer(&mut app, "doc.export", json!({ "format": "svg", "sheet_id": "gs-1", "sheetId": "gs-1" }), "/sheetId");
    assert_bad_input_pointer(&mut app, "doc.export", json!({ "format": "pdf", "pdf_color_space": "cmyk", "color_space": "srgb" }), "/color_space");
    assert_bad_input_pointer(&mut app, "doc.export", json!({ "format": "pdf", "all_graphs": true, "all": false }), "/all");
    assert_bad_input_pointer(&mut app, "doc.export", json!({ "format": "csv", "tab_id": "summary", "tabId": "summary" }), "/tabId");
    assert_bad_input_pointer(&mut app, "doc.export", json!({ "format": "svg", "path": "a.svg", "output_path": "b.svg" }), "/output_path");

    let dup_inspector = send_ctrl(&mut app, "ui.inspector.open", json!({ "sheet_id": "gs-1", "sheetId": "gs-1" }));
    assert_eq!(dup_inspector["ok"], json!(false), "conflicting sheet_id + sheetId on ui.inspector.open must fail: {dup_inspector}");
    let dup_sample = send_ctrl(&mut app, "ui.table.randomSampleRows", json!({ "source_sheet_id": "ds-xy", "sheet_id": "ds-xy" }));
    assert_eq!(dup_sample["ok"], json!(false), "conflicting source_sheet_id + sheet_id must fail: {dup_sample}");

    // 2. Explicit `null` on the primary alias must NOT shadow a non-null secondary alias.
    let null_first_inspector = send_ctrl(&mut app, "ui.inspector.open", json!({ "sheet_id": null, "sheetId": "gs-1", "tab": "axes" }));
    assert_eq!(null_first_inspector["ok"], json!(true), "null primary alias must not drop sheetId: {null_first_inspector}");
    let null_first_svg = send_ctrl(&mut app, "render.svg", json!({ "sheet_id": null, "sheetId": "gs-1" }));
    assert_eq!(null_first_svg["ok"], json!(true), "null sheet_id must fall through to sheetId: {null_first_svg}");
    assert_eq!(null_first_svg["result"]["sheet_id"], json!("gs-1"));
    let null_first_pdf =
        send_ctrl(&mut app, "doc.export", json!({ "format": "pdf", "pdf_color_space": null, "color_space": "srgb", "sheet_id": "gs-1" }));
    assert_eq!(null_first_pdf["ok"], json!(true), "null pdf_color_space must fall through to color_space: {null_first_pdf}");

    // 3. Aligned MCP viewport bounds: width [160, 16384], height [120, 16384], scale_factor [0.5, 8.0].
    assert_bad_input_pointer(&mut app, "ui.inspect", json!({ "width": 159.0 }), "/width");
    assert_bad_input_pointer(&mut app, "ui.inspect", json!({ "height": 119.0 }), "/height");
    assert_bad_input_pointer(&mut app, "ui.inspect", json!({ "scale_factor": 0.49 }), "/scale_factor");
    let min_params = json!({ "width": 160.0, "height": 120.0, "scale_factor": 0.5 });
    let min_ok = crate::egui_shell::inspect_bridge::parse_inspect_params(&min_params)
        .map_err(|e| format!("minimum MCP viewport bounds must be accepted: {e}"))?;
    assert!((min_ok.metrics.logical_width - 160.0).abs() < 1e-6);
    assert!((min_ok.metrics.logical_height - 120.0).abs() < 1e-6);
    assert!((min_ok.metrics.scale_factor - 0.5).abs() < 1e-6);

    // 4. `doc.export` CSV/TSV omitted `tidy` resolves target via `resolve_csv_export_target(..., true)`.
    //    Active DataSheet -> wide DataSheet (`tidy: false`); active GraphSheet -> ResultSheet (`tidy: true`).
    let decode_export_text = |resp: &Value| -> Result<String, String> {
        let b64 = resp["result"]["data_base64"].as_str().ok_or_else(|| format!("missing data_base64: {resp}"))?;
        let bytes = curvebook_platform::base64::decode(b64).map_err(|e| format!("base64 decode failed: {e}"))?;
        String::from_utf8(bytes).map_err(|e| format!("utf8 decode failed: {e}"))
    };
    app.execute_command("sheet.select", json!({ "sheet_id": "ds-col" })).map_err(|e| e.to_string())?;
    let active_data_csv = send_ctrl(&mut app, "doc.export", json!({ "format": "csv" }));
    assert_eq!(active_data_csv["ok"], json!(true), "active data CSV export failed: {active_data_csv}");
    assert_eq!(active_data_csv["result"]["sheet_id"], json!("ds-col"));
    let data_text = decode_export_text(&active_data_csv)?;
    assert!(!data_text.starts_with("result_sheet_id,"), "DataSheet default CSV must be wide (tidy=false), got:\n{data_text}");

    app.execute_command("sheet.select", json!({ "sheet_id": "gs-1" })).map_err(|e| e.to_string())?;
    let active_graph_csv = send_ctrl(&mut app, "doc.export", json!({ "format": "csv" }));
    assert_eq!(active_graph_csv["ok"], json!(true), "active graph CSV export must resolve ResultSheet: {active_graph_csv}");
    assert_eq!(active_graph_csv["result"]["sheet_id"], json!("rs-fit"));
    let result_text = decode_export_text(&active_graph_csv)?;
    assert!(result_text.contains("tab_id") || result_text.contains("result_sheet_id"), "ResultSheet default CSV must be tidy, got:\n{result_text}");

    let active_graph_tsv = send_ctrl(&mut app, "doc.export", json!({ "format": "tsv" }));
    assert_eq!(active_graph_tsv["ok"], json!(true), "active graph TSV export must resolve ResultSheet: {active_graph_tsv}");
    assert_eq!(active_graph_tsv["result"]["sheet_id"], json!("rs-fit"));

    let explicit_data_from_graph = send_ctrl(&mut app, "doc.export", json!({ "format": "csv", "sheet_id": "ds-col" }));
    assert_eq!(explicit_data_from_graph["ok"], json!(true), "explicit DataSheet export failed: {explicit_data_from_graph}");
    assert_eq!(explicit_data_from_graph["result"]["sheet_id"], json!("ds-col"));
    Ok(())
}

#[test]
fn doc_export_defaults_match_300_dpi_deflate_and_strict_limits_while_preview_stays_144() -> Result<(), String> {
    let mut app = build_parity_workspace()?;

    // D4 export defaults parity: `doc.export` defaults to 300 DPI, Deflate TIFF compression,
    // and StrictLimits (while `render.preview` remains at 144 DPI).
    let default_png = send_ctrl(&mut app, "doc.export", json!({ "format": "png", "sheet_id": "gs-1" }));
    assert_eq!(default_png["ok"], json!(true), "default doc.export png failed: {default_png}");
    assert_eq!(default_png["result"]["dpi"], json!(300), "doc.export png must default to 300 DPI");

    let default_tiff = send_ctrl(&mut app, "doc.export", json!({ "format": "tiff", "sheet_id": "gs-1" }));
    assert_eq!(default_tiff["ok"], json!(true), "default doc.export tiff failed: {default_tiff}");
    assert_eq!(default_tiff["result"]["dpi"], json!(300), "doc.export tiff must default to 300 DPI");
    let tiff_b64 = default_tiff["result"]["data_base64"].as_str().ok_or("missing tiff data_base64")?;
    let tiff_bytes = curvebook_platform::base64::decode(tiff_b64).map_err(|e| format!("decode tiff: {e}"))?;
    assert!(tiff_bytes.len() >= 8 && &tiff_bytes[0..2] == b"II", "expected little-endian TIFF header");
    let ifd_offset = u32::from_le_bytes([tiff_bytes[4], tiff_bytes[5], tiff_bytes[6], tiff_bytes[7]]) as usize;
    let entry_count = u16::from_le_bytes([tiff_bytes[ifd_offset], tiff_bytes[ifd_offset + 1]]) as usize;
    let mut tiff_compression_tag = None;
    for idx in 0..entry_count {
        let base = ifd_offset + 2 + idx * 12;
        let tag = u16::from_le_bytes([tiff_bytes[base], tiff_bytes[base + 1]]);
        if tag == 259 {
            tiff_compression_tag = Some(u16::from_le_bytes([tiff_bytes[base + 8], tiff_bytes[base + 9]]));
            break;
        }
    }
    assert_eq!(tiff_compression_tag, Some(8), "doc.export tiff must default to Deflate compression (tag 259 == 8)");

    let strict_over = send_ctrl(&mut app, "doc.export", json!({ "format": "png", "sheet_id": "gs-1", "width_px": 16_384, "height_px": 16_384 }));
    assert_eq!(strict_over["ok"], json!(false), "StrictLimits must reject 16384x16384 exceeding pixel budget: {strict_over}");
    assert_eq!(strict_over["error_detail"]["code"], json!("resource_limit"));

    let preview_default = send_ctrl(&mut app, "render.preview", json!({ "sheet_id": "gs-1" }));
    assert_eq!(preview_default["ok"], json!(true), "render.preview failed: {preview_default}");
    assert_eq!(preview_default["result"]["dpi"], json!(144), "render.preview must stay at 144 DPI");
    Ok(())
}

#[test]
fn width_only_raster_export_live_control_preserves_source_print_size() -> Result<(), String> {
    let mut app = build_parity_workspace()?;
    app.execute_command("graph.setSpec", json!({ "sheet_id": "gs-1", "spec": { "canvas_size_pt": { "width": 288, "height": 144 } } }))
        .map_err(|err| err.to_string())?;
    let out = send_ctrl(&mut app, "doc.export", json!({ "format": "png", "sheet_id": "gs-1", "width_px": 360 }));
    assert_eq!(out["ok"], json!(true), "live export: {out}");
    assert_eq!(
        (&out["result"]["width_px"], &out["result"]["height_px"], &out["result"]["dpi"]),
        (&json!(360), &json!(180), &json!(90)),
        "live-control output must preserve a 4-inch canvas at 360 px"
    );
    Ok(())
}
