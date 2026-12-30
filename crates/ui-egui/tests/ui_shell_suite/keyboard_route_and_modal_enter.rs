//! Regression tests for F2 (keyboard-only critical route, modal `Enter` per `I5.2`,
//! `Analyze Data` search auto-selection/refocus/arrows, Welcome/Grid focus & AccessKit labels,
//! occluded tab `disabled_reason`, palette `@XY` sheet labels) and F8a (stale `status_banner`
//! error clearing).
#![forbid(unsafe_code)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use crate::prelude::*;

use curvebook_doc::{AnalysisKind, SubcolumnMode, TableArchetype, XyTable};
use curvebook_ui_egui::dialogs_canvas::{ActiveDialog, ExportFigureFormat};
use curvebook_ui_egui::egui_shell::inspect_bridge::inspect_live_egui_snapshot;

const VP_1440: &str = "1440x900";

fn viewport_param() -> serde_json::Value {
    json!({ "width": 1440, "height": 900, "scale": 1.0 })
}

fn call_ui(app: &mut UiApp, method: &str, params: Value) -> Result<Value, String> {
    let resp = call_egui_control(app, &json!({ "id": 1, "method": method, "params": params }))?;
    if let Some(err) = resp.get("error").filter(|v| !v.is_null()) {
        return Err(format!("{method} failed: {err}"));
    }
    Ok(resp.get("result").cloned().unwrap_or(Value::Null))
}

fn press_key(app: &mut UiApp, key: &str, mods: &[&str]) -> Result<serde_json::Value, String> {
    let mut mod_map = serde_json::Map::new();
    for m in mods {
        mod_map.insert((*m).to_owned(), Value::Bool(true));
    }
    call_ui(app, "ui.press_key", json!({ "key": key, "modifiers": Value::Object(mod_map), "viewport": viewport_param() }))
}

fn tab_until_focus(app: &mut UiApp, target_wid: &str, max_tabs: usize) -> Result<(), String> {
    for _ in 0..max_tabs {
        let snap = inspect_all(app)?;
        if snap.pointer("/focus_widget_id").and_then(Value::as_str) == Some(target_wid) {
            return Ok(());
        }
        let _ = press_key(app, "Tab", &[])?;
    }
    let snap = inspect_all(app)?;
    Err(format!("did not reach focus `{target_wid}` within {max_tabs} Tabs (stuck at {:?})", snap.pointer("/focus_widget_id")))
}

fn type_text(app: &mut UiApp, text: &str, submit: bool) -> Result<serde_json::Value, String> {
    call_ui(app, "ui.type_text", json!({ "text": text, "submit": submit, "viewport": viewport_param() }))
}

fn inspect_all(app: &mut UiApp) -> Result<serde_json::Value, String> {
    call_ui(app, "ui.inspect", json!({ "scope": "all", "viewport": viewport_param() }))
}

fn step_welcome_to_pasted_xy_table(app: &mut UiApp) -> TestRes {
    // 1. Fresh Welcome launch immediately focuses the selected archetype (`welcome.arch.column`, zero Tabs required).
    let snap0 = inspect_all(app)?;
    assert_eq!(
        snap0.pointer("/focus_widget_id").and_then(serde_json::Value::as_str),
        Some("welcome.arch.column"),
        "Welcome Hub must focus the active archetype (`welcome.arch.column`) immediately on launch"
    );

    // 2. Triggering Ctrl+Shift+A on empty Welcome returns the error AND sets status_banner (F8a setup).
    let analyze_err = press_key(app, "A", &["ctrl", "shift"]);
    assert!(analyze_err.is_err(), "Ctrl+Shift+A on empty Welcome should report missing data sheet error");
    let snap_err = inspect_all(app)?;
    let banner = snap_err.pointer("/status_banner").and_then(serde_json::Value::as_str).unwrap_or("");
    assert!(
        banner.to_ascii_lowercase().contains("no data") || banner.to_ascii_lowercase().contains("analyzable"),
        "expected empty-project Analyze error banner, got `{banner}`"
    );

    // 3. F6 keeps/returns keyboard focus to Welcome Hub.
    let _ = press_key(app, "F6", &[])?;
    let snap_f6 = inspect_all(app)?;
    assert_eq!(
        snap_f6.pointer("/focus_widget_id").and_then(serde_json::Value::as_str),
        Some("welcome.arch.column"),
        "F6 on Welcome Hub must focus the active archetype (`welcome.arch.column`)"
    );

    // 4. Shift+Tab moves 1 step to XY, Space selects XY, Enter activates Create Table -> opens new XY table with R1X1 focused & stale banner cleared.
    let _ = press_key(app, "Tab", &["shift"])?;
    let snap_xy_focus = inspect_all(app)?;
    assert_eq!(
        snap_xy_focus.pointer("/focus_widget_id").and_then(serde_json::Value::as_str),
        Some("welcome.arch.xy"),
        "one Shift+Tab from Column must focus `welcome.arch.xy`"
    );
    let _ = press_key(app, "Space", &[])?;
    let _ = press_key(app, "Enter", &[])?;
    let snap_grid = inspect_all(app)?;
    assert_eq!(app.document().data_sheets.len(), 1, "Space + Enter on Welcome XY must create one XY data sheet");
    let data_id = app.document().data_sheets[0].id.clone();
    assert!(matches!(app.document().data_sheets[0].archetype, TableArchetype::Xy(_)), "created table must be XY");
    assert_eq!(
        snap_grid.pointer("/focus_widget_id").and_then(serde_json::Value::as_str),
        Some("grid.xcell.0.0"),
        "newly created XY table must auto-focus R1X1 (`grid.xcell.0.0`)"
    );
    assert!(
        snap_grid.pointer("/status_banner").is_none_or(serde_json::Value::is_null),
        "F8a: creating a valid XY table must clear stale error status_banner, got {:?}",
        snap_grid.pointer("/status_banner")
    );

    // 5. Immediate keyboard TSV paste commits directly into the newly created XY table without any pointer click.
    let tsv = "-11\t3\n-10\t4\n-9\t10\n-8\t50\n-7\t90\n-6\t97\n-5\t99";
    let paste_res = type_text(app, tsv, false)?;
    assert_eq!(
        paste_res.pointer("/committed").and_then(serde_json::Value::as_bool),
        Some(true),
        "immediate keyboard TSV paste on newly created XY table must commit: {paste_res}"
    );
    let ds = app.document().data_sheet(&data_id).expect("xy sheet");
    let TableArchetype::Xy(xy) = &ds.archetype else { panic!("expected XY table") };
    assert_eq!(xy.x_cells[0][0].active_number(), Some(-11.0));
    assert_eq!(xy.data_sets[0].cells[0][0].active_number(), Some(3.0));
    assert_eq!(xy.x_cells[6][0].active_number(), Some(-5.0));
    assert_eq!(xy.data_sets[0].cells[6][0].active_number(), Some(99.0));
    Ok(())
}

fn step_keyboard_analyze_fit_and_reedit(app: &mut UiApp) -> TestRes {
    // 6. Ctrl+Shift+A opens Analyze Data with `analyze.search` focused; typing "Nonlinear" auto-selects Nonlinear Regression.
    let _ = press_key(app, "A", &["ctrl", "shift"])?;
    let snap_az = inspect_all(app)?;
    assert!(matches!(app.canvas_dialogs.active_dialog, ActiveDialog::AnalyzeSheet { .. }));
    assert_eq!(
        snap_az.pointer("/focus_widget_id").and_then(serde_json::Value::as_str),
        Some("analyze.search"),
        "Analyze Data must autofocus `analyze.search` on open"
    );

    let _ = type_text(app, "Nonlinear", false)?;
    assert_eq!(
        app.canvas_dialogs.analyze.selected_entry_id.as_deref(),
        Some("fit.nonlinear"),
        "typing \"Nonlinear\" in analyze.search must auto-select `fit.nonlinear`"
    );

    // Pressing Enter launches Parameters: Nonlinear Curve Fitting (NOT Linear Regression!).
    let _ = press_key(app, "Enter", &[])?;
    assert!(
        matches!(app.canvas_dialogs.active_dialog, ActiveDialog::EditAnalysisParameters { .. }),
        "Enter after searching \"Nonlinear\" must advance to EditAnalysisParameters, got {:?}",
        app.canvas_dialogs.active_dialog
    );
    assert!(
        matches!(app.canvas_dialogs.edit_params.draft.as_ref().map(|s| &s.kind), Some(AnalysisKind::NonlinearRegression(_))),
        "launched modal must be NonlinearRegression, not Linear Regression"
    );

    // 7. Pressing Enter on Parameters: Nonlinear Curve Fitting runs the 4PL fit.
    let _ = press_key(app, "Enter", &[])?;
    assert_eq!(app.canvas_dialogs.active_dialog, ActiveDialog::None, "Enter must submit Run Analysis");
    assert_eq!(app.document().result_sheets.len(), 1, "4PL nonlinear fit result sheet must be created");

    // 8. Ctrl+Shift+R reopens Edit Analysis Parameters from Results; Escape closes it cleanly.
    let _ = press_key(app, "R", &["ctrl", "shift"])?;
    assert!(
        matches!(app.canvas_dialogs.active_dialog, ActiveDialog::EditAnalysisParameters { .. }),
        "Ctrl+Shift+R on Results must reopen Edit Analysis Parameters"
    );
    let _ = press_key(app, "Escape", &[])?;
    assert_eq!(app.canvas_dialogs.active_dialog, ActiveDialog::None, "Escape must dismiss Edit Analysis Parameters");
    Ok(())
}

fn step_palette_at_xy_and_export_pdf(app: &mut UiApp) -> TestRes {
    // 9. Switch to linked Graph via Command Palette `@XY` and verify Data vs Graph accessible labels.
    let _ = press_key(app, "K", &["ctrl"])?;
    let _ = type_text(app, "@XY", false)?;
    let snap_pal = inspect_all(app)?;
    let pal_controls = snap_pal.pointer("/dialog/controls").and_then(serde_json::Value::as_array).expect("palette controls");
    let pal_labels: Vec<&str> = pal_controls
        .iter()
        .filter(|n| n.pointer("/widget_id").and_then(serde_json::Value::as_str).is_some_and(|w| w.starts_with("palette.item.")))
        .filter_map(|n| n.pointer("/label").and_then(serde_json::Value::as_str))
        .collect();
    assert!(
        pal_labels.iter().any(|l| l.contains("XY") && l.contains("Data")),
        "palette `@XY` must distinguish Data sheet in accessible label: {pal_labels:?}"
    );
    assert!(
        pal_labels.iter().any(|l| l.contains("XY") && l.contains("Graph")),
        "palette `@XY` must distinguish Graph sheet in accessible label: {pal_labels:?}"
    );
    let _ = press_key(app, "Escape", &[])?;

    // 10. Open Export Figure on the linked graph, Tab to PDF radio, Space to select it, and submit with Enter (I5.2).
    let graph_id = app.document().graph_sheets[0].id.clone();
    exec(app, "sheet.select", json!({ "sheet_id": graph_id.as_str() }))?;
    let _ = call_ui(app, "ui.export.figure.open", json!({ "sheet_id": graph_id.as_str() }))?;
    assert!(matches!(app.canvas_dialogs.active_dialog, ActiveDialog::ExportFigure { .. }));
    tab_until_focus(app, "export.fmt.pdf", 12)?;
    let _ = press_key(app, "Space", &[])?;
    assert_eq!(app.canvas_dialogs.export_figure.format, ExportFigureFormat::Pdf);
    let snap_exp = inspect_all(app)?;
    assert_eq!(
        snap_exp.pointer("/focus_widget_id").and_then(serde_json::Value::as_str),
        Some("export.fmt.pdf"),
        "PDF radio must hold focus before pressing Enter"
    );
    let _ = press_key(app, "Enter", &[])?;
    assert_eq!(
        app.canvas_dialogs.active_dialog,
        ActiveDialog::None,
        "I5.2: pressing Enter while `export.fmt.pdf` radio holds focus must submit Export Figure"
    );
    Ok(())
}

#[test]
fn keyboard_only_critical_route_welcome_xy_paste_analyze_fit_edit_and_pdf_export() -> TestRes {
    let _ = VP_1440;
    let mut app = UiApp::new();
    app.host_draws_menu_bar = false;
    step_welcome_to_pasted_xy_table(&mut app)?;
    step_keyboard_analyze_fit_and_reedit(&mut app)?;
    step_palette_at_xy_and_export_pdf(&mut app)
}

#[test]
fn analyze_picker_refocuses_on_second_open_and_supports_arrow_navigation_from_search() -> TestRes {
    let mut app = UiApp::new();
    app.host_draws_menu_bar = false;
    exec(&mut app, "sheet.createData", json!({ "sheet_id": "xy-1", "kind": "xy", "title": "XY", "cols": 1, "rows": 4 }))?;
    exec(&mut app, "sheet.select", json!({ "sheet_id": "xy-1" }))?;
    app.nav.welcome.open = false;
    app.egui_views.launcher_open = false;
    app.sync_views();

    // First open: search autofocused, Escape dismisses.
    let _ = press_key(&mut app, "A", &["ctrl", "shift"])?;
    let snap1 = inspect_all(&mut app)?;
    assert_eq!(snap1.pointer("/focus_widget_id").and_then(serde_json::Value::as_str), Some("analyze.search"));
    let _ = press_key(&mut app, "Escape", &[])?;
    assert_eq!(app.canvas_dialogs.active_dialog, ActiveDialog::None);

    // Second open: `analyze.search` MUST be autofocused again (not left null).
    let _ = press_key(&mut app, "A", &["ctrl", "shift"])?;
    let snap2 = inspect_all(&mut app)?;
    assert_eq!(
        snap2.pointer("/focus_widget_id").and_then(serde_json::Value::as_str),
        Some("analyze.search"),
        "reopening Analyze Data must re-arm focus on `analyze.search`"
    );

    let initial_sel = app.canvas_dialogs.analyze.selected_entry_id.clone();
    // ArrowDown from `analyze.search` moves selection to the next visible entry.
    let _ = press_key(&mut app, "ArrowDown", &[])?;
    let after_down = app.canvas_dialogs.analyze.selected_entry_id.clone();
    assert_ne!(after_down, initial_sel, "ArrowDown from analyze.search must advance selected analysis");
    // ArrowUp returns to the previous entry.
    let _ = press_key(&mut app, "ArrowUp", &[])?;
    assert_eq!(app.canvas_dialogs.analyze.selected_entry_id, initial_sel, "ArrowUp must step back to prior entry");

    // Step down once more and press Enter -> launches the selected entry (Nonlinear Regression on XY).
    let _ = press_key(&mut app, "ArrowDown", &[])?;
    let expected_sel = app.canvas_dialogs.analyze.selected_entry_id.clone();
    assert_eq!(expected_sel.as_deref(), Some("fit.nonlinear"));
    let _ = press_key(&mut app, "Enter", &[])?;
    assert!(matches!(app.canvas_dialogs.edit_params.draft.as_ref().map(|s| &s.kind), Some(AnalysisKind::NonlinearRegression(_))));
    Ok(())
}

#[test]
fn welcome_stepper_buttons_expose_full_accessible_labels_and_occluded_tabs_expose_modal_disabled_reason() -> TestRes {
    let mut app = UiApp::new();
    app.host_draws_menu_bar = false;

    // Welcome Hub default (Column) has visible `welcome.stepper.cols` and `welcome.stepper.rows`.
    let snap_w = inspect_all(&mut app)?;
    let canvas_nodes = snap_w.pointer("/canvas_elements").and_then(serde_json::Value::as_array).expect("welcome canvas_elements");
    let find_welcome = |wid: &str| {
        canvas_nodes
            .iter()
            .find(|n| n.pointer("/widget_id").and_then(serde_json::Value::as_str) == Some(wid))
            .unwrap_or_else(|| panic!("missing `{wid}` in Welcome Hub inspect snapshot"))
    };
    let cols_dec = find_welcome("welcome.stepper.cols.dec").pointer("/label").and_then(serde_json::Value::as_str).unwrap_or("");
    let cols_inc = find_welcome("welcome.stepper.cols.inc").pointer("/label").and_then(serde_json::Value::as_str).unwrap_or("");
    let rows_dec = find_welcome("welcome.stepper.rows.dec").pointer("/label").and_then(serde_json::Value::as_str).unwrap_or("");
    let rows_inc = find_welcome("welcome.stepper.rows.inc").pointer("/label").and_then(serde_json::Value::as_str).unwrap_or("");
    assert!(cols_dec.starts_with("Decrease ") && cols_dec.len() > "Decrease ".len(), "expected full label for cols.dec, got `{cols_dec}`");
    assert!(cols_inc.starts_with("Increase ") && cols_inc.len() > "Increase ".len(), "expected full label for cols.inc, got `{cols_inc}`");
    assert!(rows_dec.starts_with("Decrease ") && rows_dec.contains("Row"), "expected full label for rows.dec, got `{rows_dec}`");
    assert!(rows_inc.starts_with("Increase ") && rows_inc.contains("Row"), "expected full label for rows.inc, got `{rows_inc}`");

    // Seed XY + 4PL result, open Interpret panel + Edit Analysis Parameters modal, and verify occluded tabs.
    let mut xy = XyTable::new(SubcolumnMode::Single, 1, 5).expect("xy");
    for (r, (x, y)) in [(-9.0, 5.0), (-8.0, 22.0), (-7.0, 52.0), (-6.0, 84.0), (-5.0, 96.0)].into_iter().enumerate() {
        xy.x_cells[r][0] = curvebook_doc::Cell::number(x);
        xy.data_sets[0].cells[r][0] = curvebook_doc::Cell::number(y);
    }
    let mut doc = ProjectDocument::new("Occluded Tabs").expect("doc");
    doc.add_data_sheet(DataSheet::new("xy-1", "XY", TableArchetype::Xy(xy)).expect("ds")).expect("add");
    let mut app2 = UiApp::from_session(Session::from_document(doc));
    app2.host_draws_menu_bar = false;
    app2.nav.welcome.open = false;
    app2.egui_views.launcher_open = false;
    app2.nav.inspector_open = true;
    app2.egui_views.trailing_collapsed_rail = false;
    exec(
        &mut app2,
        "analysis.run",
        json!({
            "source_sheet_id": "xy-1",
            "kind": "nonlinear_regression",
            "equation_id": "log_agonist_vs_response_4pl"
        }),
    )?;
    let rs_id = app2.document().result_sheets[0].id.clone();
    exec(&mut app2, "sheet.select", json!({ "sheet_id": rs_id.as_str() }))?;
    let _ = call_ui(&mut app2, "ui.editParams.open", json!({ "result_sheet_id": rs_id.as_str() }))?;
    assert!(matches!(app2.canvas_dialogs.active_dialog, ActiveDialog::EditAnalysisParameters { .. }));

    let snap_modal = inspect_live_egui_snapshot(&app2, ViewportMetrics::new(1440.0, 900.0, 1.0), None, false);
    let tabs = snap_modal.tabs.as_ref().expect("tabs in snapshot");
    let occluded_result_tabs: Vec<_> = tabs.iter().filter(|t| t.widget_id.starts_with("result.tab.")).collect();
    assert!(!occluded_result_tabs.is_empty(), "expected occluded result.tab.* nodes");
    for tab in occluded_result_tabs {
        assert!(!tab.enabled, "occluded `{}` must be disabled when modal is open", tab.widget_id);
        assert_eq!(
            tab.disabled_reason.as_deref(),
            Some("modal dialog is active"),
            "occluded `{}` must expose `modal dialog is active` disabled_reason",
            tab.widget_id
        );
    }
    let occluded_insp_tabs: Vec<_> = tabs.iter().filter(|t| t.widget_id.starts_with("inspector.results.tab.")).collect();
    assert_eq!(occluded_insp_tabs.len(), 2, "expected Assumptions & Methods inspector tabs");
    for tab in occluded_insp_tabs {
        assert!(!tab.enabled, "occluded `{}` must be disabled when modal is open", tab.widget_id);
        assert_eq!(
            tab.disabled_reason.as_deref(),
            Some("modal dialog is active"),
            "occluded `{}` must expose `modal dialog is active` disabled_reason",
            tab.widget_id
        );
    }

    Ok(())
}

#[test]
fn modal_enter_submits_with_tab_focused_and_cancels_when_cancel_focused() -> TestRes {
    let mut xy = XyTable::new(SubcolumnMode::Single, 1, 5).expect("xy");
    for (r, (x, y)) in [(-9.0, 5.0), (-8.0, 22.0), (-7.0, 52.0), (-6.0, 84.0), (-5.0, 96.0)].into_iter().enumerate() {
        xy.x_cells[r][0] = curvebook_doc::Cell::number(x);
        xy.data_sets[0].cells[r][0] = curvebook_doc::Cell::number(y);
    }
    let mut doc = ProjectDocument::new("Modal Enter Focus").expect("doc");
    doc.add_data_sheet(DataSheet::new("xy-1", "XY", TableArchetype::Xy(xy)).expect("ds")).expect("add");
    let mut app = UiApp::from_session(Session::from_document(doc));
    app.host_draws_menu_bar = false;
    app.nav.welcome.open = false;
    app.egui_views.launcher_open = false;
    exec(
        &mut app,
        "analysis.run",
        json!({
            "source_sheet_id": "xy-1",
            "kind": "nonlinear_regression",
            "equation_id": "log_agonist_vs_response_4pl"
        }),
    )?;
    let rs_id = app.document().result_sheets[0].id.clone();
    exec(&mut app, "sheet.select", json!({ "sheet_id": rs_id.as_str() }))?;

    // Open Edit Analysis Parameters, Tab to `fit.tab.output`, press Space to activate it while focused, then press Enter -> submits!
    let _ = call_ui(&mut app, "ui.editParams.open", json!({ "result_sheet_id": rs_id.as_str() }))?;
    tab_until_focus(&mut app, "fit.tab.output", 16)?;
    let _ = press_key(&mut app, "Space", &[])?;
    let snap_tab = inspect_all(&mut app)?;
    assert_eq!(snap_tab.pointer("/focus_widget_id").and_then(serde_json::Value::as_str), Some("fit.tab.output"));
    let _ = press_key(&mut app, "Enter", &[])?;
    assert_eq!(app.canvas_dialogs.active_dialog, ActiveDialog::None, "I5.2: Enter while active tab holds focus must submit fit modal");

    // Reopen Edit Analysis Parameters, Tab to `modal.cancel`, press Enter -> cancels (not submits).
    let _ = call_ui(&mut app, "ui.editParams.open", json!({ "result_sheet_id": rs_id.as_str() }))?;
    let seq_before_cancel = app.mutation_seq();
    tab_until_focus(&mut app, "modal.cancel", 40)?;
    let _ = press_key(&mut app, "Enter", &[])?;
    assert_eq!(app.canvas_dialogs.active_dialog, ActiveDialog::None, "Enter on focused Cancel must close modal");
    assert_eq!(app.mutation_seq(), seq_before_cancel, "Enter on focused Cancel must NOT submit/mutate document");
    let snap_clean = inspect_all(&mut app)?;
    assert!(snap_clean.pointer("/status_banner").is_none_or(serde_json::Value::is_null));
    Ok(())
}

#[test]
fn anova_modal_enter_submits_with_radio_focused_and_status_banner_clears_on_subsequent_success() -> TestRes {
    let mut app = UiApp::new();
    app.host_draws_menu_bar = false;

    // 1. Trigger stale error status_banner on empty Welcome via Ctrl+Shift+A, then create a Column table -> clears banner.
    let _ = press_key(&mut app, "A", &["ctrl", "shift"]);
    assert!(app.canvas_dialogs.status_banner.is_some(), "error notice should populate status_banner");
    let _ = press_key(&mut app, "Enter", &[])?;
    assert_eq!(app.document().data_sheets.len(), 1, "Enter on default selected Column archetype should create Column table");
    let snap_col = inspect_all(&mut app)?;
    assert_eq!(
        snap_col.pointer("/focus_widget_id").and_then(Value::as_str),
        Some("grid.cell.0.0.0"),
        "newly created Column table must auto-focus R1C1 (`grid.cell.0.0.0`)"
    );
    assert!(snap_col.pointer("/status_banner").is_none_or(Value::is_null), "F8a: creating a valid Column table must clear stale error status_banner");

    // 2. Paste 3-group Column data immediately via keyboard without clicking a cell.
    let paste_res = type_text(&mut app, "10\t15\t21\n11\t16\t22\n9\t14\t20\n12\t17\t23", false)?;
    assert_eq!(paste_res.pointer("/committed").and_then(Value::as_bool), Some(true), "immediate Column TSV paste must commit");

    // 3. Open Analyze Data -> search "One-Way ANOVA" -> Enter -> ANOVA modal opens -> Tab to radio -> Enter submits!
    let _ = press_key(&mut app, "A", &["ctrl", "shift"])?;
    let _ = type_text(&mut app, "One-Way ANOVA", false)?;
    assert_eq!(app.canvas_dialogs.analyze.selected_entry_id.as_deref(), Some("stats.one_way_anova"));
    let _ = press_key(&mut app, "Enter", &[])?;
    assert!(matches!(app.canvas_dialogs.active_dialog, ActiveDialog::EditAnalysisParameters { .. }));
    assert!(matches!(app.canvas_dialogs.edit_params.draft.as_ref().map(|s| &s.kind), Some(AnalysisKind::OneWayAnova(_))));
    tab_until_focus(&mut app, "edit.anova.welch", 16)?;
    let _ = press_key(&mut app, "Enter", &[])?;
    assert_eq!(app.canvas_dialogs.active_dialog, ActiveDialog::None, "I5.2: Enter while ANOVA radio holds focus must submit");
    assert_eq!(app.document().result_sheets.len(), 1, "One-Way ANOVA result sheet must be created");

    Ok(())
}
