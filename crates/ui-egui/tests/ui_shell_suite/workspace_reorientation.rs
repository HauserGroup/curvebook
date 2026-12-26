#![forbid(unsafe_code)]

//! Behavioral integration tests for `R36.10` (`DP6`, `DPD14`):
//! - Welcome Hub recent-project summary cards (sheet counts, stale badge, embedded thumbnail, fallback)
//! - Project reopen stale/linked-source rollup banner (actions, dismissal, `#459` notice history,
//!   and `DP6` privacy boundary keeping session dismissal state out of saved projects & methods reports)
//! - Situated `Info`-sheet summary cue inside Leading Dock Family pane.

use crate::prelude::*;
use std::io::Cursor;

use curvebook_engine::methods_report::{ReportFormat, generate_methods_report};
use curvebook_format::save_project_file_with_preview;
use curvebook_math::SafeClamp;

type BoxRes = Result<(), Box<dyn std::error::Error>>;

fn sample_preview_png() -> Vec<u8> {
    let mut out = Vec::new();
    let (w, h) = (64_u32, 48_u32);
    let mut rgba = vec![248_u8; (w * h * 4) as usize];
    for y in 0..h {
        for x in 0..w {
            let idx = ((y * w + x) * 4) as usize;
            let on_axis = (x == 8 && (6..40).contains(&y)) || (y == 40 && (8..58).contains(&x));
            let t = (x.saturating_sub(10) as f32 / 46.0).clamp_or_lo(0.0, 1.0);
            let curve_y = (36.0 - 26.0 / (1.0 + (-8.0 * (t - 0.5)).exp())).round() as u32;
            let on_curve = (10..56).contains(&x) && y.abs_diff(curve_y) <= 1;
            if on_curve {
                rgba[idx] = 36;
                rgba[idx + 1] = 116;
                rgba[idx + 2] = 204;
                rgba[idx + 3] = 255;
            } else if on_axis {
                rgba[idx] = 90;
                rgba[idx + 1] = 100;
                rgba[idx + 2] = 115;
                rgba[idx + 3] = 255;
            } else {
                rgba[idx] = 248;
                rgba[idx + 1] = 250;
                rgba[idx + 2] = 252;
                rgba[idx + 3] = 255;
            }
        }
    }
    let mut encoder = png::Encoder::new(Cursor::new(&mut out), w, h);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    if let Ok(mut writer) = encoder.write_header() {
        let _ = writer.write_image_data(&rgba);
    }
    out
}

fn build_reorientation_fixture_archive(path: &Path) -> BoxRes {
    let mut session = Session::new();
    session.execute(
        "sheet.createData",
        json!({ "sheet_id": "data-1", "title": "Dose Response Assay", "kind": "xy", "cols": 2, "rows": 5, "auto_graph": true, "auto_info": true }),
    )?;
    session.execute("table.setXCells", json!({ "sheet_id": "data-1", "values": [0.1, 1.0, 10.0, 100.0, 1000.0] }))?;
    session.execute(
        "table.setCells",
        json!({
            "sheet_id": "data-1",
            "edits": [
                { "row": 0, "col": 0, "value": 8.0 },
                { "row": 1, "col": 0, "value": 24.0 },
                { "row": 2, "col": 0, "value": 52.0 },
                { "row": 3, "col": 0, "value": 81.0 },
                { "row": 4, "col": 0, "value": 94.0 }
            ]
        }),
    )?;
    session.execute(
        "sheet.createData",
        json!({ "sheet_id": "data-2", "title": "Vehicle Controls", "kind": "column", "cols": 2, "rows": 4, "auto_graph": false, "auto_info": false }),
    )?;
    session.execute("analysis.run", json!({ "source_sheet_id": "data-1", "sheet_id": "res-1", "kind": "linear_regression" }))?;

    if let Some(info_id) = session.document().info_sheets.first().map(|s| s.id.as_str().to_owned()) {
        session.execute("info.setConstant", json!({ "sheet_id": info_id, "name": "Experimenter", "value": "Dr. A. Chen" }))?;
        session.execute("info.setConstant", json!({ "sheet_id": info_id, "name": "Buffer", "value": "PBS pH 7.4" }))?;
        session.execute(
            "info.setNote",
            json!({
                "sheet_id": info_id,
                "text": "# Assay Protocol\nPlate 4B screened at 37 C with 0.1% DMSO vehicle; replicate 2 outlier flagged for review."
            }),
        )?;
    }

    session.execute("sheet.select", json!({ "sheet_id": "data-1", "mode": "navigator" }))?;

    let mut doc = session.document().clone();
    if let Some(rs) = doc.result_sheets.first_mut() {
        rs.status = ResultStatus::Dirty;
    }
    let png = sample_preview_png();
    save_project_file_with_preview(path, &doc, Some(&png))?;
    Ok(())
}

fn maybe_capture_qa_artifact(app: &mut UiApp, stem: &str) -> BoxRes {
    let Ok(dir_str) = std::env::var("CURVEBOOK_R36_10_CAPTURE_DIR") else {
        return Ok(());
    };
    let dir = Path::new(&dir_str);
    std::fs::create_dir_all(dir)?;
    let target = RenderTargetSpec { width_px: 2560, height_px: 1600, dpi: 192 };
    let (png, _, _) = app.render_egui_shell_screenshot_png(target, ScreenshotRegionTarget::FullWindow)?;
    std::fs::write(dir.join(format!("{stem}.png")), png)?;
    let inspect_json = serde_json::to_string_pretty(&inspect_ui_tree(app, None, true))?;
    std::fs::write(dir.join(format!("{stem}.inspect.json")), inspect_json)?;
    Ok(())
}

#[test]
fn welcome_hub_recent_project_cards_show_summary_stale_badge_and_thumbnail() -> BoxRes {
    let tmp = std::env::temp_dir().join(format!("cb_r36_10_welcome_{}", std::process::id()));
    std::fs::create_dir_all(&tmp)?;
    let archive_path = tmp.join("dose_response_assay.curvebook");
    build_reorientation_fixture_archive(&archive_path)?;
    let missing_path = tmp.join("archived_experiment.curvebook");

    for (locale, theme, suffix) in [
        ("en", UiThemeMode::Light, "welcome_en_light"),
        ("en", UiThemeMode::Dark, "welcome_en_dark"),
        ("de", UiThemeMode::Light, "welcome_de_light"),
        ("de", UiThemeMode::Dark, "welcome_de_dark"),
    ] {
        let mut app = UiApp::new();
        app.set_locale(locale);
        app.set_theme_mode(theme);
        app.record_recent_file(&missing_path.to_string_lossy());
        app.record_recent_file(&archive_path.to_string_lossy());
        app.egui_views.launcher_open = true;
        app.egui_views.welcome_hub.left_mode = WelcomeLeftMode::OpenFile;
        app.sync_views();

        maybe_capture_qa_artifact(&mut app, suffix)?;

        let mut driver = make_default_driver(app);
        driver.step_single_frame();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while curvebook_ui_egui::egui_shell::welcome_hub::recent_summary::welcome_recent_probe_busy(driver.ctx())
            && std::time::Instant::now() < deadline
        {
            std::thread::sleep(std::time::Duration::from_millis(5));
            driver.step_single_frame();
        }
        driver.step_single_frame();

        let card0 = driver.frame_meta().find_by_widget_id("welcome.open.recent_file.0").ok_or("missing welcome.open.recent_file.0 card")?;
        ensure(card0.clipped_rect.height() >= 40.0, "recent project card should have multi-line height")?;
        let val0 = card0.value.as_ref().ok_or("missing recent card metadata value")?;
        ensure(val0.get("has_thumbnail").and_then(|v| v.as_bool()) == Some(true), "expected embedded thumbnail on card 0")?;
        ensure(val0.get("stale_count").and_then(|v| v.as_u64()) == Some(1), "expected stale_count == 1 on card 0")?;
        let summary0 = val0.get("summary").and_then(|v| v.as_str()).unwrap_or_default();
        if locale == "de" {
            ensure(summary0 == "2 Daten · 1 Ergebnis · 1 Diagramm", format!("expected proper German singular/plural summary, got `{summary0}`"))?;
            ensure(card0.label.contains("1 veraltet"), format!("expected German stale badge in a11y label, got `{}`", card0.label))?;
        } else {
            ensure(summary0 == "2 data · 1 result · 1 graph", format!("expected proper English singular/plural summary, got `{summary0}`"))?;
            ensure(card0.label.contains("1 stale"), format!("expected English stale badge in a11y label, got `{}`", card0.label))?;
        }

        let card1 = driver.frame_meta().find_by_widget_id("welcome.open.recent_file.1").ok_or("missing welcome.open.recent_file.1 fallback card")?;
        if locale == "de" {
            ensure(card1.label.contains("Nicht verfügbar"), format!("expected German unavailable badge, got `{}`", card1.label))?;
        } else {
            ensure(card1.label.contains("Unavailable"), format!("expected English unavailable badge, got `{}`", card1.label))?;
        }
    }

    let _ = std::fs::remove_dir_all(&tmp);
    Ok(())
}

#[test]
fn reopened_project_shows_dismissible_stale_rollup_situated_info_cue_and_privacy_boundary() -> BoxRes {
    let tmp = std::env::temp_dir().join(format!("cb_r36_10_reopen_{}", std::process::id()));
    std::fs::create_dir_all(&tmp)?;
    let archive_path = tmp.join("reopened_assay.curvebook");
    build_reorientation_fixture_archive(&archive_path)?;

    for (locale, theme, suffix) in [
        ("en", UiThemeMode::Light, "workspace_en_light"),
        ("en", UiThemeMode::Dark, "workspace_en_dark"),
        ("de", UiThemeMode::Light, "workspace_de_light"),
        ("de", UiThemeMode::Dark, "workspace_de_dark"),
    ] {
        let mut app = UiApp::new();
        app.set_locale(locale);
        app.set_theme_mode(theme);
        app.execute_command("project.open", json!({ "path": archive_path.to_string_lossy() }))?;
        app.egui_views.launcher_open = false;
        app.nav.welcome.open = false;
        app.family_open = true;
        app.sync_views();

        // `#459` notice history retains the reopen summary.
        ensure(app.canvas_dialogs.recent_status_notices.iter().any(|n| n.contains('1')), "expected reopen summary in #459 status notice history")?;

        maybe_capture_qa_artifact(&mut app, suffix)?;

        let mut driver = make_default_driver(app);
        driver.step_single_frame();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while curvebook_ui_egui::egui_shell::welcome_hub::recent_summary::welcome_recent_probe_busy(driver.ctx())
            && std::time::Instant::now() < deadline
        {
            std::thread::sleep(std::time::Duration::from_millis(5));
            driver.step_single_frame();
        }
        driver.step_single_frame();

        let banner = driver.frame_meta().find_by_widget_id("project.reopen_banner").ok_or("missing project.reopen_banner")?;
        if locale == "de" {
            ensure(
                banner.label == "Wiedergeöffnetes Projekt: 1 veraltetes Ergebnis",
                format!("expected proper German singular reopen banner, got `{}`", banner.label),
            )?;
        } else {
            ensure(
                banner.label == "Reopened project: 1 stale result",
                format!("expected proper English singular reopen banner, got `{}`", banner.label),
            )?;
        }
        ensure(driver.frame_meta().find_by_widget_id("project.reopen_banner.recalculate").is_some(), "missing Recalculate All Stale button")?;
        ensure(driver.frame_meta().find_by_widget_id("project.reopen_banner.jump").is_some(), "missing Jump to Stale button")?;
        ensure(driver.frame_meta().find_by_widget_id("project.reopen_banner.dismiss").is_some(), "missing Dismiss button")?;

        // Integrated Info row in Leading Dock Linked sheets pane (no separate `family.info_cue` top card).
        ensure(driver.frame_meta().find_by_widget_id("family.info_cue").is_none(), "legacy family.info_cue card must be removed")?;
        let info_sheet_id =
            driver.state().app.document().info_sheets.first().map(|i| i.id.clone()).ok_or("missing paired InfoSheet in reopened doc")?;
        let info_row_wid = format!("family.node.{}", info_sheet_id.as_str());
        let info_row = driver.frame_meta().find_by_widget_id(&info_row_wid).ok_or("missing integrated Info row in Linked sheets")?;
        ensure(
            info_row.label.contains("Assay Protocol") || info_row.label.contains("Plate 4B"),
            format!("expected Info snippet in integrated Info row accessible name, got `{}`", info_row.label),
        )?;
        ensure(info_row.clipped_rect.height() >= 35.0, format!("expected 36 pt Info row with snippet, got {:.1}", info_row.clipped_rect.height()))?;

        if locale == "en" && theme == UiThemeMode::Light {
            // Clicking integrated Info row opens the paired InfoSheet while keeping scope stable.
            let prev_scope = driver.state().app.document().family_anchor_sheet_id.clone();
            driver.click_widget_id(&info_row_wid)?;
            commit_shell_intents(&mut driver)?;
            driver.step_single_frame();
            let active_id = driver.state().app.document().active_sheet_id.clone().ok_or("missing active sheet after info row click")?;
            ensure(driver.state().app.document().info_sheet(&active_id).is_some(), "expected clicking Info row to select InfoSheet")?;
            ensure(driver.state().app.document().family_anchor_sheet_id == prev_scope, "clicking Info row must keep scope stable")?;
            ensure(driver.frame_meta().find_by_widget_id("family.info_cue").is_none(), "InfoSheet must never show legacy family.info_cue")?;

            // Clicking Jump to Stale navigates to the stale ResultSheet.
            driver.click_widget_id("project.reopen_banner.jump")?;
            commit_shell_intents(&mut driver)?;
            driver.step_single_frame();
            let jumped_id = driver.state().app.document().active_sheet_id.clone().ok_or("missing active sheet after jump")?;
            ensure(jumped_id.as_str() == "res-1", format!("expected Jump to Stale to select res-1, got {}", jumped_id.as_str()))?;

            // Clicking Dismiss hides the reopen banner strictly in session state (`DP6` privacy boundary).
            driver.click_widget_id("project.reopen_banner.dismiss")?;
            commit_shell_intents(&mut driver)?;
            driver.step_single_frame();
            ensure(driver.frame_meta().find_by_widget_id("project.reopen_banner").is_none(), "reopen banner should disappear after dismiss")?;

            // Saved `.curvebook` document JSON and methods report must NOT contain session resumption flags.
            let doc_json = serde_json::to_string(driver.state().app.document())?;
            ensure(!doc_json.contains("reopen_rollup"), "reopen_rollup state must never serialize into ProjectDocument")?;
            let methods = generate_methods_report(driver.state().app.document(), &SheetId::new("res-1"), ReportFormat::Markdown)?;
            ensure(!methods.contains("reopen_rollup"), "reopen_rollup state must never appear in methods reports")?;
        }

        if locale == "en" && theme == UiThemeMode::Dark {
            // Clicking Recalculate All Stale resolves stale results and clears the reopen banner.
            driver.click_widget_id("project.reopen_banner.recalculate")?;
            commit_shell_intents(&mut driver)?;
            driver.step_single_frame();
            ensure(
                driver.state().app.document().result_sheets.iter().all(|rs| !matches!(rs.status, ResultStatus::Dirty | ResultStatus::ImportedStale)),
                "Recalculate All Stale should bring all result sheets up to date",
            )?;
            ensure(
                driver.frame_meta().find_by_widget_id("project.reopen_banner").is_none(),
                "reopen banner should auto-clear once all stale results are recalculated",
            )?;
        }
    }

    let _ = std::fs::remove_dir_all(&tmp);
    Ok(())
}
