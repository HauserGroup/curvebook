//! Blank-by-default Power Wizard UX, AccessKit hygiene (`docs/interface-design.md §9.1`), and
//! screenshot verification (`SP11.1`).

use std::path::PathBuf;

use crate::helpers::assert_widget_enabled;
use crate::prelude::*;
use curvebook_ui_egui::egui_shell::driver::check_accesskit_scrollbar_non_overlap;
use curvebook_ui_egui::egui_shell::inspect_bridge::inspect_live_egui_snapshot;
use curvebook_ui_egui::power_wizard::{POWER_ENTER_EFFECT_PROMPT, PowerWizardStage};

fn assert_disabled_with_reason(drv: &EguiHumanPathDriver<'_, ShellTestState>, wid: &str, substr: &str) -> TestRes {
    let w = drv.frame_meta().find_by_widget_id(wid).ok_or_else(|| format!("missing `{wid}`"))?;
    assert!(!w.enabled, "`{wid}` must be disabled");
    assert!(w.disabled_reason.as_deref().is_some_and(|r| r.contains(substr)), "`{wid}` reason `{:?}` missing `{substr}`", w.disabled_reason);
    Ok(())
}

fn assert_accesskit_tree_clean(app: &UiApp, w: f32, h: f32) -> TestRes {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let (mut views, mut intents) = (EguiShellViewState::default(), PendingUiIntents::new());
    let mut last_ak = None;
    for _ in 0..2 {
        let mut meta = FrameInspectMeta::default();
        let mut out = ctx.run_ui(egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(w, h))), ..Default::default() }, |ui| {
            let _ = render_egui_shell_frame(ui, app, &mut views, &mut meta, &mut intents);
        });
        out.textures_delta.clear();
        last_ak = out.platform_output.accesskit_update.take();
    }
    let update = last_ak.ok_or("expected AccessKit TreeUpdate")?;
    let violations = check_accesskit_scrollbar_non_overlap(&update.nodes);
    assert!(violations.is_empty(), "AccessKit scrollbar overlap violations: {violations:?}");
    Ok(())
}

#[test]
fn power_wizard_blank_effect_empty_state_ui_inspect_and_metric_group_clear() -> TestRes {
    let mut app = UiApp::new();
    app.canvas_dialogs.open_power_wizard();
    assert_eq!(app.canvas_dialogs.active_dialog, ActiveDialog::PowerAndSampleSize);

    let mut driver = ShellFixture::driver_at(app, 1280.0, 800.0);
    let metrics = ViewportMetrics::new(1280.0, 800.0, 1.0);

    // Stage 1: calm next-step guidance, no error alerts, quick-calculate and stages 3–4 disabled with helpful tooltip.
    for wid in ["power.stage.1", "power.stage.2", "power.stage.3", "power.stage.4", "power.sidebar.empty_prompt"] {
        assert!(driver.frame_meta().find_by_widget_id(wid).is_some(), "Stage 1 missing `{wid}`");
    }
    let sidebar_prompt = driver.frame_meta().find_by_widget_id("power.sidebar.empty_prompt").ok_or("missing power.sidebar.empty_prompt")?;
    assert_eq!(sidebar_prompt.role, "status", "empty state must be a calm status prompt, not an error alert");
    assert!(sidebar_prompt.label.contains(POWER_ENTER_EFFECT_PROMPT));
    assert!(driver.frame_meta().find_by_widget_id("power.validation_error").is_none());
    assert!(driver.frame_meta().find_by_widget_id("power.sidebar.validation_error").is_none());
    assert_disabled_with_reason(&driver, "power.compute_defaults", POWER_ENTER_EFFECT_PROMPT)?;
    assert_disabled_with_reason(&driver, "power.stage.3", POWER_ENTER_EFFECT_PROMPT)?;
    assert_disabled_with_reason(&driver, "power.stage.4", POWER_ENTER_EFFECT_PROMPT)?;
    assert_widget_enabled(&driver, "modal.next", true)?;

    // Inspect live ui_inspect snapshot & AccessKit tree on Stage 1 empty state (`docs/interface-design.md §9.1`).
    assert_accesskit_tree_clean(&driver.state().app, 1280.0, 800.0)?;
    let snap_stage1 = inspect_live_egui_snapshot(&driver.state().app, metrics, Some("dialog"), true);
    let dlg1 = snap_stage1.dialog.as_ref().ok_or("Stage 1 dialog snapshot missing")?;
    assert!(dlg1.buttons.iter().any(|b| b.widget_id == "dialog.button.next" && b.enabled));
    assert!(
        dlg1.controls.iter().any(|w| w.widget_id == "power.compute_defaults"
            && !w.enabled
            && w.disabled_reason.as_deref().is_some_and(|r| r.contains(POWER_ENTER_EFFECT_PROMPT))),
        "ui_inspect must expose disabled_reason on power.compute_defaults; controls={:?}",
        dlg1.controls.iter().map(|w| (&w.widget_id, w.enabled, &w.disabled_reason)).collect::<Vec<_>>()
    );
    assert!(dlg1.controls.iter().all(|w| w.role != "alert"), "Stage 1 empty state must expose zero alert roles in ui_inspect");

    // Advance to Stage 2 (Effect Size): input starts genuinely blank, Next is disabled calmly.
    driver.click_widget_id("modal.next")?;
    assert_eq!(driver.state().app.canvas_dialogs.power_wizard.stage, PowerWizardStage::EffectSize);
    for wid in ["power.effect.empty_prompt", "power.pilot.std.input", "power.pilot.std.dec", "power.pilot.std.inc"] {
        assert!(driver.frame_meta().find_by_widget_id(wid).is_some(), "Stage 2 missing `{wid}`");
    }
    let stage2_prompt = driver.frame_meta().find_by_widget_id("power.effect.empty_prompt").ok_or("missing power.effect.empty_prompt")?;
    assert_eq!(stage2_prompt.role, "status", "Stage 2 guidance must use role=status, not alert");
    let std_input = driver.frame_meta().find_by_widget_id("power.pilot.std.input").ok_or("missing power.pilot.std.input")?;
    assert_eq!(std_input.value.as_ref().and_then(|v| v.as_str()), Some(""), "standardized effect textbox must start blank");
    assert_disabled_with_reason(&driver, "modal.next", POWER_ENTER_EFFECT_PROMPT)?;

    // Inspect ui_inspect & AccessKit on Stage 2 empty state (`§9.1`).
    assert_accesskit_tree_clean(&driver.state().app, 1280.0, 800.0)?;
    let snap_stage2 = inspect_live_egui_snapshot(&driver.state().app, metrics, Some("dialog"), true);
    let dlg2 = snap_stage2.dialog.as_ref().ok_or("Stage 2 dialog snapshot missing")?;
    assert!(
        dlg2.buttons.iter().any(|b| b.widget_id == "dialog.button.next"
            && !b.enabled
            && b.disabled_reason.as_deref().is_some_and(|r| r.contains(POWER_ENTER_EFFECT_PROMPT))),
        "ui_inspect must expose disabled_reason on Stage 2 Next button"
    );
    assert!(
        dlg2.controls.iter().any(|w| w.widget_id == "power.pilot.std.input" && !w.label.trim().is_empty()),
        "blank effect textbox must expose a non-empty accessible label"
    );
    assert!(
        dlg2.controls.iter().any(|w| w.widget_id == "power.pilot.std.dec" && !w.label.trim().is_empty())
            && dlg2.controls.iter().any(|w| w.widget_id == "power.pilot.std.inc" && !w.label.trim().is_empty()),
        "stepper buttons must expose non-empty accessible labels"
    );
    assert!(dlg2.controls.iter().all(|w| w.role != "alert"), "Stage 2 empty state must expose zero alert roles in ui_inspect");

    // Enter an explicit effect size via the Stage 2 blank input -> live calculation populates immediately.
    driver.click_widget_id("power.pilot.std.input")?;
    driver.type_text("0.50")?;
    assert!(driver.state().app.canvas_dialogs.power_wizard.standardized_effect.is_some_and(|v| (v - 0.50).abs() < 1e-12));
    assert!(driver.state().app.canvas_dialogs.power_wizard.result.is_some());
    assert!(driver.frame_meta().find_by_widget_id("power.effect.empty_prompt").is_none());
    assert!(driver.frame_meta().find_by_widget_id("power.sidebar.empty_prompt").is_none());
    assert_widget_enabled(&driver, "modal.next", true)?;
    assert_widget_enabled(&driver, "power.stage.3", true)?;
    assert_widget_enabled(&driver, "power.stage.4", true)?;
    assert_accesskit_tree_clean(&driver.state().app, 1280.0, 800.0)?;

    // Switch back to Stage 1 and switch across effect-measure groups -> clears effect size cleanly.
    driver.click_widget_id("power.stage.1")?;
    driver.click_widget_id("power.family.correlation")?;
    assert_eq!(driver.state().app.canvas_dialogs.power_wizard.standardized_effect, None);
    assert!(driver.state().app.canvas_dialogs.power_wizard.result.is_none());
    assert!(driver.state().app.canvas_dialogs.power_wizard.validation_error.is_none());
    assert_disabled_with_reason(&driver, "power.compute_defaults", POWER_ENTER_EFFECT_PROMPT)?;
    Ok(())
}

#[test]
#[ignore = "manual screenshot capture helper; set CB_CAPTURE_POWER_EMPTY_SHOTS_DIR and run with -- --ignored"]
fn capture_power_wizard_empty_and_populated_screenshots() -> TestRes {
    let dir = PathBuf::from(
        std::env::var("CB_CAPTURE_POWER_EMPTY_SHOTS_DIR")
            .map_err(|_| String::from("set CB_CAPTURE_POWER_EMPTY_SHOTS_DIR when capturing Power Wizard screenshots"))?,
    );
    std::fs::create_dir_all(&dir).map_err(|e| format!("create_dir_all: {e}"))?;
    let spec = RenderTargetSpec { width_px: 1280, height_px: 800, dpi: 96 };

    // 1. Stage 1 empty state (calm next-step guidance in sidebar, Calculate disabled).
    let mut app = UiApp::new();
    app.canvas_dialogs.open_power_wizard();
    let (stage1_png, _, _) = app.render_egui_shell_screenshot_png(spec, ScreenshotRegionTarget::FullWindow).map_err(|e| e.to_string())?;
    std::fs::write(dir.join("power_wizard_empty_stage1.png"), stage1_png).map_err(|e| format!("write stage1: {e}"))?;

    // 2. Stage 2 empty state (blank effect input + calm prompt + Next disabled).
    let mut driver = ShellFixture::driver_at(app, 1280.0, 800.0);
    driver.click_widget_id("modal.next")?;
    let (stage2_empty_png, _, _) =
        driver.state_mut().app.render_egui_shell_screenshot_png(spec, ScreenshotRegionTarget::FullWindow).map_err(|e| e.to_string())?;
    std::fs::write(dir.join("power_wizard_empty_stage2.png"), stage2_empty_png).map_err(|e| format!("write stage2 empty: {e}"))?;

    // 3. Stage 2 populated state (user typed 0.50 -> live readout calculated, Next enabled).
    driver.click_widget_id("power.pilot.std.input")?;
    driver.type_text("0.50")?;
    let (stage2_pop_png, _, _) =
        driver.state_mut().app.render_egui_shell_screenshot_png(spec, ScreenshotRegionTarget::FullWindow).map_err(|e| e.to_string())?;
    std::fs::write(dir.join("power_wizard_populated_stage2.png"), stage2_pop_png).map_err(|e| format!("write stage2 populated: {e}"))?;

    // 4. Stage 4 populated results state.
    driver.click_widget_id("power.stage.4")?;
    let (stage4_pop_png, _, _) =
        driver.state_mut().app.render_egui_shell_screenshot_png(spec, ScreenshotRegionTarget::FullWindow).map_err(|e| e.to_string())?;
    std::fs::write(dir.join("power_wizard_populated_stage4.png"), stage4_pop_png).map_err(|e| format!("write stage4 populated: {e}"))?;

    Ok(())
}
