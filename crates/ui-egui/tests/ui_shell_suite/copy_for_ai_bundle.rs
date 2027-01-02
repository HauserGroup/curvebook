//! Toolbar, trailing-studio, and control-dispatch tests for `ui.result.copyAiBundle` ("Copy for AI").
#![forbid(unsafe_code)]

use crate::prelude::*;
use curvebook_ui_egui::egui_shell::frame_meta::ToolbarGridMark;
use curvebook_ui_egui::egui_shell::icons::IconId;

#[test]
fn copy_for_ai_bundle_toolbar_studio_and_control_dispatch() -> TestRes {
    let mut app = UiApp::new();
    app.nav.welcome.open = false;
    exec(&mut app, "sheet.createData", json!({ "sheet_id": "ds-ai", "kind": "column", "cols": 3, "rows": 5, "auto_graph": false }))?;
    exec(
        &mut app,
        "table.setCells",
        json!({ "sheet_id": "ds-ai", "rows": [[1.0, 4.0, 8.0], [1.5, 4.5, 8.5], [2.0, 5.0, 9.0], [2.5, 5.5, 9.5], [3.0, 6.0, 10.0]] }),
    )?;
    exec(&mut app, "stats.run", json!({ "sheet_id": "res-ai", "source_sheet_id": "ds-ai", "kind": "one_way_anova" }))?;
    exec(&mut app, "sheet.select", json!({ "sheet_id": "res-ai" }))?;
    app.sync_views();

    // 1. Toolbar Interpret group is 2x2 and exposes Copy for AI with IconId::Robot beside Copy Methods Report.
    let mut driver = make_shell_driver_with_state(ShellTestState::new(app), ViewportMetrics::new(1440.0, 900.0, 1.0), Tokens::default());
    driver.run_settled();
    let copy_ai_mark = driver.frame_meta().toolbar_grid.iter().find_map(|m| match m {
        ToolbarGridMark::Cell { widget_id, glyph, .. } if widget_id == "toolbar.copy_for_ai" => *glyph,
        _ => None,
    });
    assert!(
        matches!(copy_ai_mark, Some((IconId::Robot, _))),
        "expected toolbar.copy_for_ai with IconId::Robot in Results Interpret group, got {copy_ai_mark:?}"
    );
    for wid in ["toolbar.interpret", "toolbar.save_methods_report", "toolbar.copy_methods_report", "toolbar.copy_for_ai"] {
        assert!(driver.frame_meta().find_by_widget_id(wid).is_some(), "missing Results Interpret toolbar button `{wid}`");
    }

    // 2. Results Interpret studio Methods tab exposes secondary Copy for AI button beside Copy, non-ellipsized across locales.
    driver.state_mut().app.canvas_dialogs.result_view.report_format = String::from("latex");
    driver.state_mut().app.canvas_dialogs.result_view.report_scope = String::from("methods");
    driver.click_widget_id("toolbar.interpret")?;
    driver.run_settled();
    driver.click_widget_id("inspector.results.tab.methods")?;
    driver.run_settled();

    let ai_btn = driver.frame_meta().find_by_widget_id("inspector.copy_ai_bundle").ok_or("missing inspector.copy_ai_bundle")?;
    assert_eq!(ai_btn.label, "Copy for AI");
    assert!(!ai_btn.ellipsized);

    for &loc in curvebook_ui_egui::i18n::BETA_ACTIVE_LOCALES {
        driver.state_mut().app.set_locale(loc);
        driver.run_settled();
        let entry =
            driver.frame_meta().find_by_widget_id("inspector.copy_ai_bundle").ok_or_else(|| format!("{loc}: missing inspector.copy_ai_bundle"))?;
        assert!(!entry.ellipsized, "{loc}: inspector.copy_ai_bundle ellipsized: `{}`", entry.label);
    }
    driver.state_mut().app.set_locale("en");
    driver.run_settled();

    // 3. Control dispatch executes result.generateReport with include_audit: true, emits notice, and preserves methods preview settings.
    let app = &mut driver.state_mut().app;
    let out = dispatch_ui_command(app, "ui.result.copyAiBundle", &json!({ "result_sheet_id": "res-ai", "skip_os_clipboard": true }))?
        .ok_or("missing ui.result.copyAiBundle payload")?;
    assert_eq!(out["sheet_id"], json!("res-ai"));
    assert_eq!(out["format"], json!("markdown"));
    assert_eq!(out["scope"], json!("full"));
    assert_eq!(out["include_audit"], json!(true));
    assert_eq!(out["clipboard_status"], serde_json::Value::Null);
    let report = out["report"].as_str().ok_or("missing report string")?;
    assert!(report.contains("# CurveBook Analysis Summary"), "missing summary header:\n{report}");
    assert!(report.contains("## Pre-flight Audit Notices"), "missing audit section:\n{report}");
    assert!(report.contains(env!("CARGO_PKG_VERSION")), "missing package version:\n{report}");
    assert_eq!(app.canvas_dialogs.status_banner.as_deref(), Some(app.tr("notice.copied_ai_bundle")));
    assert_eq!(app.canvas_dialogs.result_view.report_format, "latex");
    assert_eq!(app.canvas_dialogs.result_view.report_scope, "methods");
    Ok(())
}
