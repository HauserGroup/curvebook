//! Headless UI tests for status-bar notice history tooltip, AccessKit description,
//! and opt-in performance telemetry readout (`status.banner_notice`, `status.perf_telemetry`).

use crate::prelude::*;
use curvebook_ui_egui::dialogs_canvas::NoticeSeverity;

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

    // Graph sheet footer center readout stays empty while Rulers are off,
    // and displays scene dimensions & fit tag when Rulers are enabled with no cursor readout.
    let summary_off = settled_widget(&driver, "status.summary")?;
    assert!(summary_off.label.is_empty(), "expected empty status.summary when Rulers are off, got {:?}", summary_off.label);
    driver.click_widget_id("status.rulers")?;
    driver.run_settled();
    let summary = settled_widget(&driver, "status.summary")?;
    assert!(
        summary.label.contains("pt") && summary.label.contains('×'),
        "expected Graph scene-size readout in status.summary with Rulers on, got {:?}",
        summary.label
    );

    // Opening a modal clears top-chrome split popup and cancels navigator drag.
    driver.state_mut().views.top_chrome.split_menu_open = true;
    driver.state_mut().views.leading_dock.dragging_sheet_id = Some(graph_id.clone());
    driver.state_mut().app.canvas_dialogs.active_dialog = curvebook_ui_egui::dialogs_canvas::ActiveDialog::About;
    driver.run_settled();
    assert!(!driver.state().views.top_chrome.split_menu_open, "modal must close top-chrome split menu");
    assert!(driver.frame_meta().find_by_widget_id("popup.toolbar.split").is_none());
    assert!(driver.state().views.leading_dock.dragging_sheet_id.is_none(), "modal must cancel navigator drag");

    // Opening a modal clears portfolio gallery context menu and inline rename.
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
    assert!(driver.state().views.center_stage.gallery_context_menu.is_none(), "modal must clear gallery context menu");
    assert!(driver.state().views.center_stage.gallery_renaming.is_none(), "modal must clear gallery inline rename");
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

    // TransformValues hook picker updates edit_params.draft immediately in edit mode.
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
        "expected hooked constant K=5.0 synced into edit_params.draft, got {:?}",
        draft.kind
    );

    // Normalize edit modal disables create_graph checkbox when a linked graph already exists.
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
    assert!(!chk.enabled, "normalize.create_graph must be disabled when linked graph already exists");
    Ok(())
}

#[test]
fn issue_647_recovery_prompt_modal_accesskit_i18n_and_render() -> TestRes {
    use curvebook_ui_egui::ActiveModalKind;
    use curvebook_ui_egui::egui_shell::app_modals::{LeftBehindRecoveryItem, RecoveryPromptAction};
    use curvebook_ui_egui::theme::UiThemeMode;

    let sample_items = vec![
        LeftBehindRecoveryItem {
            id: String::from("instance-41001-win-1"),
            title: String::from("Dose-Response Assay"),
            source_file_name: Some(String::from("ic50_plate4.curvebook")),
            sheet_count: Some(3),
            unreadable: false,
            newer_version: false,
            age_days: None,
        },
        LeftBehindRecoveryItem {
            id: String::from("instance-41001-win-2"),
            title: String::from("Kinetic Binding Study"),
            source_file_name: None,
            sheet_count: Some(1),
            unreadable: false,
            newer_version: false,
            age_days: None,
        },
        LeftBehindRecoveryItem {
            id: String::from("instance-41002-win-1"),
            title: String::new(),
            source_file_name: None,
            sheet_count: None,
            unreadable: true,
            newer_version: false,
            age_days: None,
        },
    ];

    for (locale, expected_title, expected_close) in
        [("en", "Recovered Unsaved Work", "Decide Later"), ("de", "Wiederhergestellte ungespeicherte Arbeit", "Später entscheiden")]
    {
        for mode in [UiThemeMode::Light, UiThemeMode::Dark] {
            let mut app = UiApp::new();
            app.theme.mode = mode;
            app.egui_views.app_modals.open_recovery_prompt(sample_items.clone());
            assert_eq!(app.active_modal_kind(), Some(ActiveModalKind::RecoveryPrompt));

            let mut driver = ShellFixture::driver_for_locale(app, locale, 1.0, 1280.0, 800.0);
            driver.run_settled();

            let dlg = settled_widget(&driver, "dialog.recovery_prompt")?;
            assert_eq!(dlg.label, expected_title, "dialog title must be localized for `{locale}`");
            assert!(!dlg.label.contains("instance-") && !dlg.label.contains("recovery_prompt"), "dialog title must not leak internal names (I6.8)");

            // Check every item's Restore/Discard controls and disabled_reason on unreadable item.
            for idx in 0..3 {
                let restore = settled_widget(&driver, &format!("recovery_prompt.restore.{idx}"))?;
                let discard = settled_widget(&driver, &format!("recovery_prompt.discard.{idx}"))?;
                assert!(!restore.label.is_empty() && !discard.label.is_empty());
                assert!(discard.enabled, "Discard must stay enabled even for unreadable items");
                if idx == 2 {
                    assert!(!restore.enabled, "Restore must be disabled for unreadable snapshot");
                    assert!(
                        restore.disabled_reason.as_deref().is_some_and(|r| !r.is_empty()),
                        "unreadable Restore must expose disabled_reason (I5.9, §9.1)"
                    );
                } else {
                    assert!(restore.enabled, "Restore must be enabled for readable item {idx}");
                }
            }
            let close_btn = settled_widget(&driver, "recovery_prompt.close")?;
            assert_eq!(close_btn.label, expected_close);

            // Run full AccessKit + frame parity + ui_inspect checks (docs/interface-design.md §9.1).
            let parity = curvebook_ui_egui::egui_shell::driver::verify_egui_frame_parity(
                driver.accesskit_tree(),
                driver.frame_meta(),
                &[],
                driver.viewport_rect(),
                TextBleedPolicy::AllowVerticalScrollClip,
            );
            assert!(parity.is_clean(), "[{locale}/{mode:?}] frame parity failed: {parity:?}");

            let tree = driver.accesskit_tree().ok_or("missing AccessKit tree for recovery prompt")?;
            let ak_button_names: Vec<String> = tree
                .nodes
                .iter()
                .filter(|(_, node)| node.role() == egui::accesskit::Role::Button)
                .filter_map(|(_, node)| node.label().map(str::to_owned))
                .collect();
            assert!(
                ak_button_names.iter().any(|name| name == expected_close),
                "AccessKit tree must expose `{expected_close}` button, got: {ak_button_names:?}"
            );

            let snap = driver.state_mut().app.inspect_egui_shell_snapshot(ViewportMetrics::new(1280.0, 800.0, 1.0), None, true);
            assert_eq!(snap.active_dialog, "recovery_prompt");
            let snap_dlg = snap.dialog.as_ref().ok_or("missing dialog snapshot in ui_inspect")?;
            assert_eq!(snap_dlg.dialog_kind, "recovery_prompt");
            assert_eq!(snap_dlg.title, expected_title);
            let snap_unreadable = snap.find_widget("recovery_prompt.restore.2").ok_or("missing recovery_prompt.restore.2 in ui_inspect")?;
            assert!(!snap_unreadable.enabled && snap_unreadable.disabled_reason.as_deref().is_some_and(|r| !r.is_empty()));

            // Bare Return/Enter must NEVER emit Discard (I5.2).
            let _ = driver.press_key("Enter", KeyModifiers::default());
            driver.run_settled();
            assert!(
                driver.state().app.egui_views.app_modals.pending_recovery_prompt_action.is_none(),
                "bare Enter must not trigger Discard or Restore"
            );

            // Optional full-window screenshot capture for visual QA.
            if locale == "en"
                && mode == UiThemeMode::Light
                && let Ok(shot_path) = std::env::var("CB_ISSUE_647_SHOT_PATH")
            {
                let (png, w, h) = driver
                    .state_mut()
                    .app
                    .render_egui_shell_screenshot_png(
                        RenderTargetSpec { width_px: 1280, height_px: 800, dpi: 96 },
                        ScreenshotRegionTarget::FullWindow,
                    )
                    .map_err(|e| format!("screenshot render failed: {e}"))?;
                assert_eq!((w, h), (1280, 800));
                std::fs::write(&shot_path, png).map_err(|e| format!("write screenshot `{shot_path}`: {e}"))?;
            }

            // Escape closes without discarding anything.
            let _ = driver.press_key("Escape", KeyModifiers::default());
            driver.run_settled();
            assert_eq!(
                driver.state().app.egui_views.app_modals.pending_recovery_prompt_action,
                Some(RecoveryPromptAction::Close),
                "Escape must emit RecoveryPromptAction::Close"
            );
            assert!(driver.state().app.egui_views.app_modals.recovery_prompt.is_none(), "Escape must close recovery prompt modal");
        }
    }
    Ok(())
}

#[test]
fn recovery_prompt_discard_asks_in_the_row_and_enter_or_escape_never_deletes() -> TestRes {
    use curvebook_ui_egui::egui_shell::app_modals::{LeftBehindRecoveryItem, RecoveryPromptAction};

    let item = |id: &str, title: &str| LeftBehindRecoveryItem {
        id: id.to_owned(),
        title: title.to_owned(),
        source_file_name: None,
        sheet_count: Some(2),
        unreadable: false,
        newer_version: false,
        age_days: None,
    };
    for locale in ["en", "de", "ar"] {
        let mut app = UiApp::new();
        app.egui_views.app_modals.open_recovery_prompt(vec![item("primary", "Dose-Response Assay"), item("win-2", "Kinetics")]);
        let mut driver = ShellFixture::driver_for_locale(app, locale, 1.0, 1280.0, 800.0);
        driver.run_settled();
        let prompt_state = |driver: &EguiHumanPathDriver<'static, ShellTestState>| {
            let modals = &driver.state().app.egui_views.app_modals;
            (modals.recovery_prompt.as_ref().and_then(|p| p.pending_discard_id.clone()), modals.pending_recovery_prompt_action.clone())
        };

        driver.click_widget_id("recovery_prompt.discard.0")?;
        driver.run_settled();
        assert_eq!(prompt_state(&driver), (Some(String::from("primary")), None));
        assert!(settled_widget(&driver, "recovery_prompt.discard_question.0")?.label.contains("Dose-Response Assay"));
        assert!(driver.frame_meta().find_by_widget_id("recovery_prompt.discard_confirm.1").is_none());
        let parity = curvebook_ui_egui::egui_shell::driver::verify_egui_frame_parity(
            driver.accesskit_tree(),
            driver.frame_meta(),
            &[],
            driver.viewport_rect(),
            TextBleedPolicy::AllowVerticalScrollClip,
        );
        assert!(parity.is_clean(), "[{locale}] confirmation frame parity failed: {parity:?}");

        let _ = driver.press_key("Enter", KeyModifiers::default());
        driver.run_settled();
        assert_eq!(prompt_state(&driver).1, None, "Enter must not confirm the deletion");
        let _ = driver.press_key("Escape", KeyModifiers::default());
        driver.run_settled();
        assert_eq!(prompt_state(&driver), (None, None), "Escape withdraws the question first");
        assert!(driver.state().app.egui_views.app_modals.recovery_prompt.is_some());

        driver.click_widget_id("recovery_prompt.discard.1")?;
        driver.run_settled();
        driver.click_widget_id("recovery_prompt.discard_confirm.1")?;
        driver.run_settled();
        assert_eq!(prompt_state(&driver).1, Some(RecoveryPromptAction::Discard { id: String::from("win-2") }));
    }
    Ok(())
}
