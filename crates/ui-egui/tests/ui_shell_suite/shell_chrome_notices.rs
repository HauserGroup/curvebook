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
