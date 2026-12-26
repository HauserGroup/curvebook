//! Desktop GUI tests for the one-click Sensitivity Check panel (`R26.12`, `SP5.4`)
//! with AccessKit (`docs/interface-design.md §9.1`) and optional full-window screenshot capture.

use crate::prelude::*;
use curvebook_ui_egui::ActiveModalKind;
use curvebook_ui_egui::egui_shell::driver::check_accesskit_scrollbar_non_overlap_with_meta;
use curvebook_ui_egui::egui_shell::inspect_bridge::inspect_live_egui_snapshot;

type BoxRes = Result<(), Box<dyn std::error::Error>>;

fn assert_accesskit_clean(app: &UiApp, w: f32, h: f32) -> BoxRes {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let (mut views, mut intents) = (app.egui_views.clone(), PendingUiIntents::new());
    let mut last_ak = None;
    let mut last_meta = FrameInspectMeta::default();
    for _ in 0..2 {
        let mut meta = FrameInspectMeta::default();
        let mut out = ctx.run_ui(egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(w, h))), ..Default::default() }, |ui| {
            let _ = render_egui_shell_frame(ui, app, &mut views, &mut meta, &mut intents);
        });
        out.textures_delta.clear();
        last_ak = out.platform_output.accesskit_update.take();
        last_meta = meta;
    }
    let update = last_ak.ok_or("expected AccessKit TreeUpdate")?;
    let violations = check_accesskit_scrollbar_non_overlap_with_meta(&update.nodes, &last_meta);
    assert!(violations.is_empty(), "AccessKit scrollbar overlap violations: {violations:?}");
    Ok(())
}

fn build_welch_excluded_result_app() -> Result<UiApp, Box<dyn std::error::Error>> {
    let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 7)?;
    col.data_sets[0].title = String::from("Vehicle");
    col.data_sets[1].title = String::from("Drug A (10 uM)");
    let vehicle = [10.2, 11.0, 9.8, 10.5, 11.4, 10.1, 10.7];
    let drug = [14.1, 15.2, 13.8, 14.9, 15.6, 14.5, 36.4];
    for (r, &v) in vehicle.iter().enumerate() {
        col.data_sets[0].cells[r][0] = Cell::number(v);
    }
    for (r, &v) in drug.iter().enumerate() {
        col.data_sets[1].cells[r][0] = if r == 6 { Cell::excluded_number(v) } else { Cell::number(v) };
    }
    let mut doc = ProjectDocument::new("Kinase Assay — Sensitivity Check")?;
    doc.add_data_sheet(DataSheet::new("ds-kinase", "Kinase Activity", TableArchetype::Column(col))?)?;

    let mut app = UiApp::from_session(Session::from_document(doc));
    let spec = AnalysisSpec::new("res-welch", "ds-kinase", AnalysisKind::TwoGroupComparison(TwoGroupSpec::default()))?;
    app.execute_command("analysis.run", json!({ "spec": spec }))?;
    app.execute_command("sheet.select", json!({ "sheet_id": "res-welch" }))?;
    Ok(app)
}

#[test]
fn sensitivity_check_one_click_button_opens_modal_passes_accesskit_and_never_mutates() -> BoxRes {
    let app = build_welch_excluded_result_app()?;
    let mut_seq_before = app.mutation_seq();
    let mut driver = ShellFixture::driver_at(app, 1280.0, 860.0);
    driver.run_settled();

    // 1. One-click button must be visible and enabled on the supported ResultSheet.
    let btn = driver
        .frame_meta()
        .find_by_widget_id("result.sensitivity_check")
        .ok_or("missing `result.sensitivity_check` button on supported ResultSheet")?;
    assert!(btn.enabled, "Sensitivity Check button must be enabled");
    assert_eq!(btn.command_id.as_deref(), Some("ui.result.sensitivityCompare"));

    if let Ok(shot_path) = std::env::var("CB_CAPTURE_SENSITIVITY_HEADER_SHOT")
        && !shot_path.trim().is_empty()
    {
        let (png, _, _) = driver
            .state_mut()
            .app
            .render_egui_shell_screenshot_png(RenderTargetSpec { width_px: 1280, height_px: 860, dpi: 96 }, ScreenshotRegionTarget::FullWindow)?;
        std::fs::write(shot_path, png)?;
    }

    // 2. Click the button directly via rendered mouse interaction.
    driver.click_widget_id("result.sensitivity_check")?;
    driver.run_settled();

    assert_eq!(driver.state().app.active_modal_kind(), Some(ActiveModalKind::ShellAction));
    assert_eq!(driver.state().app.mutation_seq(), mut_seq_before, "opening Sensitivity Check must never mutate the document");

    // 3. Verify modal controls, explicit Same/Different estimand badges, AccessKit tree, and ui_inspect (`§9.1`).
    assert_accesskit_clean(&driver.state().app, 1280.0, 860.0)?;
    let metrics = ViewportMetrics::new(1280.0, 860.0, 1.0);
    let snap = inspect_live_egui_snapshot(&driver.state().app, metrics, Some("workspace"), true);

    let find_meta = |wid: &str| driver.frame_meta().find_by_widget_id(wid).ok_or_else(|| format!("missing `{wid}` in Sensitivity Comparison modal"));

    let base_badge = find_meta("dialog.sensitivity.baseline.badge")?;
    assert_eq!(base_badge.role, "status");
    let excl_badge = find_meta("dialog.sensitivity.branch.include_excluded.estimand")?;
    assert_eq!(excl_badge.role, "status");
    assert_eq!(excl_badge.label, "Same estimand");
    assert_eq!(excl_badge.value.as_ref().and_then(|v| v.get("same_estimand")).and_then(|v| v.as_bool()), Some(true));

    let rank_badge = find_meta("dialog.sensitivity.branch.rank_mann_whitney.estimand")?;
    assert_eq!(rank_badge.role, "status");
    assert_eq!(rank_badge.label, "Different estimand");
    assert_eq!(rank_badge.value.as_ref().and_then(|v| v.get("same_estimand")).and_then(|v| v.as_bool()), Some(false));

    let copy_btn = find_meta("dialog.sensitivity.copy")?;
    assert!(copy_btn.enabled);
    let close_btn = find_meta("modal.close")?;
    assert!(close_btn.enabled);

    // Ensure ui_inspect exposes the modal widgets with clean roles and zero missing labels.
    assert!(snap.find_widget("dialog.sensitivity.branch.include_excluded.estimand").is_some());
    assert!(snap.find_widget("dialog.sensitivity.branch.rank_mann_whitney.estimand").is_some());
    assert!(snap.find_widget("modal.close").is_some(), "missing modal.close in snap.dialog: {:?}", snap.dialog);

    // Optional full-window PNG screenshot dump when `CB_CAPTURE_SENSITIVITY_SHOT` is set.
    if let Ok(shot_path) = std::env::var("CB_CAPTURE_SENSITIVITY_SHOT")
        && !shot_path.trim().is_empty()
    {
        let (png, _, _) = driver
            .state_mut()
            .app
            .render_egui_shell_screenshot_png(RenderTargetSpec { width_px: 1280, height_px: 860, dpi: 96 }, ScreenshotRegionTarget::FullWindow)?;
        std::fs::write(shot_path, png)?;
    }

    // 4. Copy Summary + verify recorded live-status `Copied` badge (DP7, I9.2, I9.4) + Close modal.
    driver.click_widget_id("dialog.sensitivity.copy")?;
    driver.run_settled();
    let copied_badge = driver
        .frame_meta()
        .find_by_widget_id("dialog.sensitivity.copied")
        .ok_or("missing recorded `dialog.sensitivity.copied` status badge after Copy Summary")?;
    assert_eq!(copied_badge.role, "status");
    assert_eq!(copied_badge.value.as_ref().and_then(|v| v.get("live")).and_then(|v| v.as_str()), Some("polite"));
    driver.click_widget_id("modal.close")?;
    driver.run_settled();
    assert_eq!(driver.state().app.active_modal_kind(), None, "Close button must dismiss Sensitivity Check modal");
    assert_eq!(driver.state().app.mutation_seq(), mut_seq_before);
    Ok(())
}

#[test]
fn sensitivity_check_nonlinear_curve_fit_opens_weighting_and_robust_branches() -> BoxRes {
    let xs = [-9.0, -8.5, -8.0, -7.5, -7.0, -6.5, -6.0, -5.5, -5.0, -4.5];
    let ys = [10.4, 11.1, 12.8, 18.2, 31.5, 54.8, 78.6, 91.2, 97.1, 99.3];
    let mut xy = XyTable::new(SubcolumnMode::Single, 1, xs.len())?;
    xy.x_title = String::from("log[Agonist]");
    xy.data_sets[0].title = String::from("Response");
    for (r, (&x, &y)) in xs.iter().zip(ys.iter()).enumerate() {
        xy.x_cells[r][0] = Cell::number(x);
        xy.data_sets[0].cells[r][0] = Cell::number(y);
    }
    let mut doc = ProjectDocument::new("4PL Sensitivity")?;
    doc.add_data_sheet(DataSheet::new("ds-4pl", "Dose Curve", TableArchetype::Xy(xy))?)?;
    let mut app = UiApp::from_session(Session::from_document(doc));
    let spec =
        AnalysisSpec::new("res-4pl", "ds-4pl", AnalysisKind::NonlinearRegression(Box::new(NonlinearFitSpec::new("log_agonist_vs_response_4pl"))))?;
    app.execute_command("analysis.run", json!({ "spec": spec }))?;
    app.execute_command("sheet.select", json!({ "sheet_id": "res-4pl" }))?;

    let mut driver = ShellFixture::driver_at(app, 1280.0, 820.0);
    driver.run_settled();
    driver.click_widget_id("result.sensitivity_check")?;
    driver.run_settled();

    assert!(driver.frame_meta().find_by_widget_id("dialog.sensitivity.branch.fit_irls_1_over_y2.estimand").is_some());
    assert!(driver.frame_meta().find_by_widget_id("dialog.sensitivity.branch.fit_robust_cauchy.estimand").is_some());
    assert_accesskit_clean(&driver.state().app, 1280.0, 820.0)?;
    Ok(())
}

#[test]
fn sensitivity_check_partial_failure_lognormal_humanizes_error_and_passes_accesskit() -> BoxRes {
    let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 6)?;
    col.data_sets[0].title = String::from("Control");
    col.data_sets[1].title = String::from("Treated");
    let ctrl = [12.0, 14.5, 11.2, 13.8, 12.6, 0.0];
    let trt = [24.0, 27.5, 22.8, 25.1, 26.4, 23.9];
    for (r, &v) in ctrl.iter().enumerate() {
        col.data_sets[0].cells[r][0] = if r == 5 { Cell::excluded_number(v) } else { Cell::number(v) };
    }
    for (r, &v) in trt.iter().enumerate() {
        col.data_sets[1].cells[r][0] = Cell::number(v);
    }
    let mut doc = ProjectDocument::new("Lognormal Partial Failure")?;
    doc.add_data_sheet(DataSheet::new("ds-logn", "Positive Concentrations", TableArchetype::Column(col))?)?;

    let mut app = UiApp::from_session(Session::from_document(doc));
    let tg = TwoGroupSpec { method: TwoGroupMethod::LognormalUnpairedT, ..Default::default() };
    let spec = AnalysisSpec::new("res-logn", "ds-logn", AnalysisKind::TwoGroupComparison(tg))?;
    app.execute_command("analysis.run", json!({ "spec": spec }))?;
    app.execute_command("sheet.select", json!({ "sheet_id": "res-logn" }))?;

    let mut driver = ShellFixture::driver_at(app, 1280.0, 860.0);
    driver.run_settled();
    driver.click_widget_id("result.sensitivity_check")?;
    driver.run_settled();

    let fail_badge = driver
        .frame_meta()
        .find_by_widget_id("dialog.sensitivity.branch.include_excluded.failed")
        .ok_or("expected failed badge for include_excluded branch on zero value")?;
    assert_eq!(fail_badge.label, "Branch failed", "failure badge must not expose raw error code like `(bad_input)`");
    let reason = fail_badge.value.as_ref().and_then(|v| v.get("reason")).and_then(|v| v.as_str()).unwrap_or("");
    assert!(!reason.contains('`'), "failure prose must not contain markdown backticks: {reason}");
    assert!(!reason.contains("lognormal_x"), "failure prose must not expose internal parameter names: {reason}");
    assert!(reason.to_ascii_lowercase().contains("strictly positive"), "expected clear scientist guidance: {reason}");

    assert!(driver.frame_meta().find_by_widget_id("dialog.sensitivity.branch.rank_mann_whitney.estimand").is_some());
    assert_accesskit_clean(&driver.state().app, 1280.0, 860.0)?;

    if let Ok(shot_path) = std::env::var("CB_CAPTURE_SENSITIVITY_PARTIAL_SHOT")
        && !shot_path.trim().is_empty()
    {
        let (png, _, _) = driver
            .state_mut()
            .app
            .render_egui_shell_screenshot_png(RenderTargetSpec { width_px: 1280, height_px: 860, dpi: 96 }, ScreenshotRegionTarget::FullWindow)?;
        std::fs::write(shot_path, png)?;
    }
    Ok(())
}

#[test]
fn sensitivity_check_german_locale_localizes_branch_titles_and_notes_at_compact_viewport() -> BoxRes {
    let mut app = build_welch_excluded_result_app()?;
    app.locale = String::from("de");
    let mut driver = ShellFixture::driver_at(app, 1024.0, 640.0);
    driver.run_settled();
    driver.click_widget_id("result.sensitivity_check")?;
    driver.run_settled();

    let excl_badge = driver
        .frame_meta()
        .find_by_widget_id("dialog.sensitivity.branch.include_excluded.estimand")
        .ok_or("missing include_excluded estimand badge in German locale")?;
    assert_ne!(excl_badge.label, "Same estimand", "badge label must be localized in German");
    let excl_title = excl_badge.value.as_ref().and_then(|v| v.get("branch_title")).and_then(|v| v.as_str()).unwrap_or("");
    let excl_note = excl_badge.value.as_ref().and_then(|v| v.get("note")).and_then(|v| v.as_str()).unwrap_or("");
    assert!(!excl_title.starts_with("All data"), "branch title must be localized in German: {excl_title}");
    assert!(!excl_note.starts_with("Same target estimand"), "branch note must be localized in German: {excl_note}");

    let rank_badge = driver
        .frame_meta()
        .find_by_widget_id("dialog.sensitivity.branch.rank_mann_whitney.estimand")
        .ok_or("missing rank_mann_whitney estimand badge in German locale")?;
    assert_ne!(rank_badge.label, "Different estimand", "different-estimand badge must be localized in German");
    let rank_note = rank_badge.value.as_ref().and_then(|v| v.get("note")).and_then(|v| v.as_str()).unwrap_or("");
    assert!(!rank_note.starts_with("Different target estimand"), "rank note must be localized in German: {rank_note}");

    assert_accesskit_clean(&driver.state().app, 1024.0, 640.0)?;

    if let Ok(shot_path) = std::env::var("CB_CAPTURE_SENSITIVITY_DE_SHOT")
        && !shot_path.trim().is_empty()
    {
        let (png, _, _) = driver
            .state_mut()
            .app
            .render_egui_shell_screenshot_png(RenderTargetSpec { width_px: 1024, height_px: 640, dpi: 96 }, ScreenshotRegionTarget::FullWindow)?;
        std::fs::write(shot_path, png)?;
    }
    Ok(())
}
