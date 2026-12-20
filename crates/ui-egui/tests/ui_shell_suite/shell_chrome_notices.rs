//! Headless UI tests for status-bar notice history tooltip, AccessKit description,
//! and opt-in performance telemetry readout (`status.banner_notice`, `status.perf_telemetry`).

use curvebook_ui_egui::UiApp;
use curvebook_ui_egui::dialogs_canvas::NoticeSeverity;
use serde_json::json;

use crate::common::{ShellFixture, TestRes, settled_widget};
use crate::helpers::has_widget;

#[test]
fn status_banner_hover_tooltip_and_accesskit_list_recent_notices() -> TestRes {
    let mut app = UiApp::new();
    app.host_draws_status_toast = false;
    app.execute_command(
        "sheet.createData",
        json!({ "sheet_id": "ds-notice", "title": "Notice Data", "kind": "xy", "cols": 1, "rows": 4, "auto_graph": false }),
    )
    .map_err(|e| e.to_string())?;

    app.canvas_dialogs.publish_notice(NoticeSeverity::Info, String::from("Imported 12 rows cleanly"), None, None);
    app.canvas_dialogs.publish_notice(NoticeSeverity::Info, String::from("Exported SVG figure"), None, None);
    app.canvas_dialogs.publish_notice(
        NoticeSeverity::Error,
        String::from("Could not save project file"),
        Some(String::from("Check write permissions.")),
        None,
    );

    let mut driver = ShellFixture::driver_for_locale(app, "en", 1.0, 1440.0, 900.0);
    driver.run_settled();

    let _ = settled_widget(&driver, "status.banner_notice")?;
    driver.hover_widget_id("status.banner_notice")?;

    let tooltips = driver.visible_tooltip_texts();
    let expected_notices =
        ["Could not save project file", "Check write permissions.", "Recent notices:", "Exported SVG figure", "Imported 12 rows cleanly"];
    assert!(
        tooltips.iter().any(|tip| expected_notices.iter().all(|needle| tip.contains(needle))),
        "expected hover tooltip to list all 3 notices + remediation, got: {tooltips:?}"
    );

    let tree = driver.accesskit_tree().ok_or("missing AccessKit tree after hovering status.banner_notice")?;
    let has_matching_desc =
        tree.nodes.iter().any(|(_, node)| node.description().is_some_and(|desc| expected_notices.iter().all(|needle| desc.contains(needle))));
    assert!(has_matching_desc, "expected status.banner_notice AccessKit description to list all 3 notices");

    Ok(())
}

#[test]
fn perf_telemetry_chip_is_hidden_by_default_and_renders_when_opted_in() -> TestRes {
    let mut app = UiApp::new();
    app.execute_command(
        "sheet.createData",
        json!({ "sheet_id": "ds-perf", "title": "Perf Data", "kind": "xy", "cols": 1, "rows": 4, "auto_graph": false }),
    )
    .map_err(|e| e.to_string())?;

    let mut driver = ShellFixture::driver_for_locale(app, "en", 1.0, 1440.0, 900.0);
    driver.run_settled();
    assert!(!has_widget(&driver, "status.perf_telemetry"), "perf telemetry chip must stay hidden by default");

    driver.state_mut().views.status_footer.show_perf_telemetry = true;
    driver.run_settled();
    let chip = settled_widget(&driver, "status.perf_telemetry")?;
    assert!(
        chip.label.starts_with("render ") && chip.label.contains("· ui ") && chip.label.contains("fps"),
        "unexpected perf telemetry chip label: {:?}",
        chip.label
    );

    Ok(())
}

#[test]
fn cb_1333_project_open_arms_reopen_rollup_once_without_duplicate_notice() -> TestRes {
    let tmp = crate::common::temp_dir("cb1333_reopen_once")?;
    let archive_path = tmp.path().join("reopen.curvebook");

    let mut seed = curvebook_engine::Session::new();
    seed.execute("sheet.createData", json!({ "sheet_id": "ds-1", "title": "Data", "kind": "xy", "cols": 1, "rows": 3 }))
        .map_err(|e| e.to_string())?;
    seed.execute("table.setXCells", json!({ "sheet_id": "ds-1", "values": [1.0, 2.0, 3.0] })).map_err(|e| e.to_string())?;
    seed.execute("table.setCells", json!({ "sheet_id": "ds-1", "rows": [[10.0], [20.0], [30.0]] })).map_err(|e| e.to_string())?;
    seed.execute("analysis.run", json!({ "source_sheet_id": "ds-1", "sheet_id": "res-1", "kind": "linear_regression" }))
        .map_err(|e| e.to_string())?;
    let mut doc = seed.document().clone();
    if let Some(rs) = doc.result_sheets.first_mut() {
        rs.status = curvebook_doc::ResultStatus::Dirty;
    }
    curvebook_format::save_project_file(&archive_path, &doc).map_err(|e| e.to_string())?;

    let mut app = UiApp::new();
    let mut intents = curvebook_ui_egui::egui_shell::PendingUiIntents::new();
    intents.push(curvebook_ui_egui::egui_shell::UiIntent::EngineCommand {
        command_id: String::from("project.open"),
        params: json!({ "path": archive_path.to_string_lossy() }),
    });
    let _ = intents.commit_if_settled(&mut app, false).map_err(|e| e.to_string())?;

    assert_eq!(
        app.canvas_dialogs.recent_status_notices.len(),
        1,
        "CB-1333: project.open via UiIntent must record exactly one reopen rollup notice, got {:?}",
        app.canvas_dialogs.recent_status_notices
    );
    Ok(())
}

#[test]
fn graph_footer_shows_scene_size_and_modals_dismiss_chrome_and_gallery_popups() -> TestRes {
    let mut app = UiApp::new();
    app.host_draws_status_toast = false;
    app.execute_command("sheet.createData", json!({ "sheet_id": "ds-1", "title": "Data 1", "kind": "xy", "cols": 1, "rows": 3, "auto_graph": true }))
        .map_err(|e| e.to_string())?;
    let graph_id = app.document().graph_sheets[0].id.clone();
    app.execute_command("sheet.select", json!({ "sheet_id": graph_id.as_str() })).map_err(|e| e.to_string())?;
    app.canvas_dialogs.publish_notice(NoticeSeverity::Warning, String::from("Export check"), None, None);

    let mut driver = ShellFixture::driver_for_locale(app, "en", 1.0, 1440.0, 900.0);
    driver.run_settled();

    // HV-010: Graph sheet footer center readout stays empty while Rulers are off,
    // and displays scene dimensions & fit tag when Rulers are enabled with no cursor readout.
    let summary_off = settled_widget(&driver, "status.summary")?;
    assert!(summary_off.label.is_empty(), "expected empty status.summary when Rulers are off, got {:?}", summary_off.label);
    driver.click_widget_id("status.rulers")?;
    driver.run_settled();
    let summary = settled_widget(&driver, "status.summary")?;
    assert!(
        summary.label.contains("pt") && summary.label.contains('×'),
        "HV-010: expected Graph scene-size readout in status.summary with Rulers on, got {:?}",
        summary.label
    );

    // HV-214 & HV-371: Opening a modal clears top-chrome split popup and cancels navigator drag.
    driver.state_mut().views.top_chrome.split_menu_open = true;
    driver.state_mut().views.leading_dock.dragging_sheet_id = Some(graph_id.clone());
    driver.state_mut().app.canvas_dialogs.active_dialog = curvebook_ui_egui::dialogs_canvas::ActiveDialog::About;
    driver.run_settled();
    assert!(!driver.state().views.top_chrome.split_menu_open, "HV-214: modal must close top-chrome split menu");
    assert!(driver.frame_meta().find_by_widget_id("popup.toolbar.split").is_none());
    assert!(driver.state().views.leading_dock.dragging_sheet_id.is_none(), "HV-371: modal must cancel navigator drag");

    // HV-063: Opening a modal clears portfolio gallery context menu and inline rename.
    driver.state_mut().app.canvas_dialogs.active_dialog = curvebook_ui_egui::dialogs_canvas::ActiveDialog::None;
    driver.state_mut().app.nav.gallery.open = true;
    driver.run_settled();
    driver.state_mut().views.center_stage.gallery_context_menu = Some(curvebook_ui_egui::egui_shell::center_stage::GalleryContextMenuState {
        sheet_id: graph_id.clone(),
        anchor_pos: egui::pos2(200.0, 200.0),
        folder: curvebook_doc::SheetFolderKind::Graphs,
        is_frozen: false,
    });
    driver.state_mut().views.center_stage.gallery_renaming = Some(curvebook_ui_egui::egui_shell::center_stage::GalleryInlineRenameState {
        sheet_id: graph_id,
        draft: String::from("Renamed"),
        request_focus: false,
    });
    driver.state_mut().app.canvas_dialogs.active_dialog = curvebook_ui_egui::dialogs_canvas::ActiveDialog::About;
    driver.run_settled();
    assert!(driver.state().views.center_stage.gallery_context_menu.is_none(), "HV-063: modal must clear gallery context menu");
    assert!(driver.state().views.center_stage.gallery_renaming.is_none(), "HV-063: modal must clear gallery inline rename");
    Ok(())
}

#[test]
fn transform_hook_picker_syncs_edit_draft_and_normalize_disables_duplicate_graph_checkbox() -> TestRes {
    let mut app = UiApp::new();
    app.execute_command(
        "sheet.createData",
        json!({ "sheet_id": "ds-tr", "title": "Data", "kind": "column", "cols": 1, "rows": 3, "auto_graph": false }),
    )
    .map_err(|e| e.to_string())?;
    app.execute_command("table.setCells", json!({ "sheet_id": "ds-tr", "rows": [[1.0], [2.0], [3.0]] })).map_err(|e| e.to_string())?;
    let mut doc_with_info = app.document().clone();
    doc_with_info.add_info_sheet(curvebook_doc::InfoSheet::new_preseeded("info-1", "Info").map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    app = UiApp::from_session(curvebook_engine::Session::from_document(doc_with_info));
    app.execute_command("info.setConstant", json!({ "sheet_id": "info-1", "name": "Factor", "value": 5.0 })).map_err(|e| e.to_string())?;

    // HV-067: TransformValues hook picker updates edit_params.draft immediately in edit mode.
    let math_out = app
        .execute_command(
            "analysis.run",
            json!({
                "source_sheet_id": "ds-tr",
                "sheet_id": "res-math",
                "kind": {
                    "Transform": {
                        "Math": {
                            "x_transform": null,
                            "y_transform": { "LinearScale": { "slope": 2.0, "intercept": 0.0 } },
                            "error_propagation": "ReplicateEndpoints",
                            "pharmacology_preset": null
                        }
                    }
                }
            }),
        )
        .map_err(|e| e.to_string())?;
    let math_id = curvebook_doc::SheetId::new(math_out.payload["sheet_id"].as_str().unwrap_or("res-math"));
    let doc_snap = app.document().clone();
    assert!(app.canvas_dialogs.open_edit_parameters(&doc_snap, &math_id));
    let mut driver = ShellFixture::driver_at(app, 1280.0, 820.0);
    driver.run_settled();
    driver.click_widget_id("edit.transform.hook_k")?;
    driver.click_widget_id("edit.transform.hook_item.0")?;
    driver.run_settled();
    let draft = driver.state().app.canvas_dialogs.edit_params.draft.as_ref().ok_or("missing edit_params draft")?;
    assert!(
        matches!(
            &draft.kind,
            curvebook_doc::AnalysisKind::Transform(curvebook_doc::TransformAnalysisSpec::Math {
                y_transform: Some(curvebook_doc::MathTransformPreset::LinearScale { slope, intercept }),
                ..
            }) if (*slope - 5.0).abs() < 1e-12 && intercept.abs() < 1e-12
        ),
        "HV-067: expected hooked constant K=5.0 synced into edit_params.draft, got {:?}",
        draft.kind
    );

    // HV-065: Normalize edit modal disables create_graph checkbox when a linked graph already exists.
    driver.click_widget_id("modal.cancel")?;
    let norm_out = driver
        .state_mut()
        .app
        .execute_command(
            "analysis.run",
            json!({
                "source_sheet_id": "ds-tr",
                "sheet_id": "res-norm",
                "kind": {
                    "Transform": {
                        "Normalize": {
                            "zero_anchor": "ColumnMin",
                            "hundred_anchor": "ColumnMax",
                            "output_percent": true,
                            "per_data_set": true
                        }
                    }
                }
            }),
        )
        .map_err(|e| e.to_string())?;
    let norm_id = curvebook_doc::SheetId::new(norm_out.payload["sheet_id"].as_str().unwrap_or("res-norm"));
    driver
        .state_mut()
        .app
        .execute_command("graph.create", json!({ "data_sheet_id": norm_id.as_str(), "initialized": true }))
        .map_err(|e| e.to_string())?;
    let doc_snap2 = driver.state().app.document().clone();
    assert!(driver.state_mut().app.canvas_dialogs.open_edit_parameters(&doc_snap2, &norm_id));
    driver.run_settled();
    let chk = settled_widget(&driver, "edit.transform.normalize.create_graph")?;
    assert!(!chk.enabled, "HV-065: normalize.create_graph must be disabled when linked graph already exists");
    Ok(())
}
