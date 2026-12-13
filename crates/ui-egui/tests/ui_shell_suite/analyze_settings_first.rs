#![forbid(unsafe_code)]

//! Settings-first `Analyze` dialog staging, cancel, duplicate-create, and atomic undo tests.

use curvebook_ui_egui::dialogs_canvas::ActiveDialog;
use curvebook_ui_egui::interaction::ViewportMetrics;
use serde_json::json;

use crate::common::ShellFixture;

use super::stats_and_fit_modals::seed_rich_project_app;

type BoxRes = Result<(), Box<dyn std::error::Error>>;

#[test]
fn settings_first_analyze_cancel_and_atomic_normalize_undo() -> BoxRes {
    let (mut app, col_id, _, _) = seed_rich_project_app()?;
    let undo_initial = app.session().undo_depth();
    let rs_initial = app.document().result_sheets.len();

    // 1. One-Way ANOVA: Analyze OK stages EditAnalysisParameters (0 mutations), Cancel leaves document untouched.
    let doc0 = app.document().clone();
    assert!(app.canvas_dialogs.open_analyze_dialog(&doc0, &col_id));
    let mut driver = ShellFixture::driver_at(app, 1120.0, 760.0);
    driver.click_widget_id("analyze.entry.stats.one_way_anova")?;
    driver.click_widget_id("modal.ok")?;
    driver.run_settled();
    assert!(matches!(driver.state().app.canvas_dialogs.active_dialog, ActiveDialog::EditAnalysisParameters { .. }));
    assert!(driver.state().app.canvas_dialogs.edit_params.pending_create);
    assert_eq!(driver.state().app.document().result_sheets.len(), rs_initial);
    assert_eq!(driver.state().app.session().undo_depth(), undo_initial);

    driver.click_widget_id("modal.cancel")?;
    driver.run_settled();
    assert_eq!(driver.state().app.canvas_dialogs.active_dialog, ActiveDialog::None);
    assert_eq!(driver.state().app.document().result_sheets.len(), rs_initial);
    assert_eq!(driver.state().app.session().undo_depth(), undo_initial);

    // 2. Transform Normalize: pending_create hides `modal.apply`; committing with `create_new_graph` creates
    //    ResultSheet + GraphSheet in one atomic undo step.
    let doc1 = driver.state().app.document().clone();
    assert!(driver.state_mut().app.canvas_dialogs.open_analyze_dialog(&doc1, &col_id));
    driver.run_settled();
    driver.click_widget_id("analyze.search")?;
    driver.type_text("normalize")?;
    driver.click_widget_id("analyze.entry.transform.normalize")?;
    driver.click_widget_id("modal.ok")?;
    driver.run_settled();
    assert!(driver.state().app.canvas_dialogs.edit_params.pending_create);
    assert_eq!(driver.state().app.document().result_sheets.len(), rs_initial);
    assert!(driver.frame_meta().find_by_widget_id("modal.apply").is_none(), "Transform modal must hide Apply during pending_create");
    let graphs_before = driver.state().app.document().graph_sheets.len();
    let undo_before_norm = driver.state().app.session().undo_depth();
    driver.click_widget_id("edit.transform.normalize.create_graph")?;
    driver.click_widget_id("modal.ok")?;
    driver.run_settled();
    assert_eq!(driver.state().app.canvas_dialogs.active_dialog, ActiveDialog::None);
    assert_eq!(driver.state().app.document().result_sheets.len(), rs_initial + 1);
    assert_eq!(driver.state().app.document().graph_sheets.len(), graphs_before + 1);
    assert_eq!(driver.state().app.session().undo_depth(), undo_before_norm + 1);

    // Single Undo removes both the Normalize ResultSheet and its auto-created GraphSheet.
    let _ = driver.state_mut().app.execute_command("edit.undo", json!({}))?;
    assert_eq!(driver.state().app.document().result_sheets.len(), rs_initial);
    assert_eq!(driver.state().app.document().graph_sheets.len(), graphs_before);
    Ok(())
}

#[test]
fn settings_first_duplicate_create_new_and_control_io_autograph() -> BoxRes {
    let (mut app, col_id, _, mv_id) = seed_rich_project_app()?;
    let rs_initial = app.document().result_sheets.len();

    // 1. One-Way ANOVA commit + DuplicateAnalysisPrompt -> Create New stages pending_create again.
    let doc2 = app.document().clone();
    assert!(app.canvas_dialogs.open_analyze_dialog(&doc2, &col_id));
    let mut driver = ShellFixture::driver_at(app, 1120.0, 760.0);
    driver.click_widget_id("analyze.entry.stats.one_way_anova")?;
    driver.click_widget_id("modal.ok")?;
    driver.run_settled();
    assert!(driver.state().app.canvas_dialogs.edit_params.pending_create);
    driver.click_widget_id("modal.ok")?;
    driver.run_settled();
    assert_eq!(driver.state().app.document().result_sheets.len(), rs_initial + 1);

    let doc3 = driver.state().app.document().clone();
    assert!(driver.state_mut().app.canvas_dialogs.open_analyze_dialog(&doc3, &col_id));
    driver.run_settled();
    driver.click_widget_id("analyze.entry.stats.one_way_anova")?;
    driver.click_widget_id("modal.ok")?;
    driver.run_settled();
    assert!(matches!(driver.state().app.canvas_dialogs.active_dialog, ActiveDialog::DuplicateAnalysisPrompt { .. }));
    driver.click_widget_id("analyze_picker.dup.create_new")?;
    driver.click_widget_id("modal.ok")?;
    driver.run_settled();
    assert!(driver.state().app.canvas_dialogs.edit_params.pending_create);
    assert_eq!(driver.state().app.document().result_sheets.len(), rs_initial + 1);
    driver.click_widget_id("modal.ok")?;
    driver.run_settled();
    assert_eq!(driver.state().app.document().result_sheets.len(), rs_initial + 2);

    // 2. Control-IO (`host_routing::commit_edit_params_dialog`) commits staged Correlation Matrix + Heatmap atomically.
    let doc4 = driver.state().app.document().clone();
    assert!(driver.state_mut().app.canvas_dialogs.open_analyze_dialog(&doc4, &mv_id));
    driver.state_mut().app.canvas_dialogs.analyze.select_catalog_entry("stats.correlation");
    driver.state_mut().app.canvas_dialogs.analyze.mv_corr.correlation_all_pairs = true;
    driver.state_mut().app.canvas_dialogs.analyze.mv_corr.correlation_heatmap = true;
    driver.run_settled();
    driver.click_widget_id("modal.ok")?;
    driver.run_settled();
    assert!(driver.state().app.canvas_dialogs.edit_params.pending_create);
    assert!(driver.state().app.canvas_dialogs.edit_params.mv_corr.correlation_heatmap);
    let graphs_before_corr = driver.state().app.document().graph_sheets.len();
    let undo_before_corr = driver.state().app.session().undo_depth();
    let ctrl_out = driver
        .state_mut()
        .app
        .dispatch_ui_event(
            curvebook_ui_egui::UiInputEvent::KeyDown { key: String::from("Enter"), modifiers: Default::default() },
            ViewportMetrics::default(),
        )
        .map_err(|e| e.to_string())?;
    assert!(ctrl_out.handled);
    assert_eq!(driver.state().app.document().result_sheets.len(), rs_initial + 3);
    assert_eq!(driver.state().app.document().graph_sheets.len(), graphs_before_corr + 1);
    assert_eq!(driver.state().app.session().undo_depth(), undo_before_corr + 1);
    Ok(())
}
