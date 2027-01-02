//! Regression and visual-audit tests for the Nonlinear Curve Fitting Custom DSL editor.

use crate::prelude::*;

use super::{BoxRes, draft_kind, open_edit_driver_now, open_edit_on, scroll_to_widget};

fn open_custom_dsl_driver(theme: UiThemeMode) -> Result<(EguiHumanPathDriver<'static, ShellTestState>, SheetId), Box<dyn std::error::Error>> {
    let xs = [-9.0, -8.0, -7.0, -6.0, -5.0, -4.0];
    let ys = [12.0, 22.0, 51.0, 82.0, 96.0, 99.0];
    let (mut app, xy_id) = seed_xy_app(&xs, &ys);
    app.set_theme_mode(theme);
    let fit_id = run_sheet_cmd(
        &mut app,
        "analysis.run",
        json!({ "source_sheet_id": xy_id.as_str(), "kind": "nonlinear_regression", "equation_id": "log_agonist_vs_response_4pl" }),
    )?;
    open_edit_on(&mut app, &fit_id);
    let mut driver = ShellFixture::driver_at(app, 1280.0, 800.0);
    driver.click_widget_id("fit.eq.custom_toggle")?;
    Ok((driver, fit_id))
}

#[test]
fn fit_modal_dsl_editor_warnings_restore_picker_and_cancel_reset() -> BoxRes {
    let (mut driver, fit_id) = open_custom_dsl_driver(UiThemeMode::Light)?;

    // 1. Taller scrollable editor box & collapsed-by-default function picker
    let editor_rect = driver.frame_meta().find_by_widget_id("fit.eq.custom_dsl").ok_or("missing fit.eq.custom_dsl")?.clipped_rect;
    assert!(editor_rect.height() >= 120.0, "expected taller custom DSL editor (>=120pt), got {:.1}pt", editor_rect.height());
    assert!(!has_widget(&driver, "fit.eq.dsl.fn_search"), "function picker must start collapsed");
    assert!(!has_widget(&driver, "fit.eq.dsl.restore_draft"), "restore draft must be hidden initially");

    // 2. Non-fatal DslCompileWarning surfaced for lowercase reserved `e`
    set_textbox(&mut driver, "fit.eq.custom_dsl", "Y = e * X")?;
    assert!(!has_widget(&driver, "fit.eq.custom_dsl.error"), "`Y = e * X` must compile with warning, not error");
    assert!(has_widget(&driver, "fit.eq.custom_dsl.status"), "valid status line must be visible");
    let warn_label = widget_label(&driver, "fit.eq.custom_dsl.warning.0")?;
    assert!(warn_label.contains('e') && warn_label.contains("1"), "expected line-1 warning mentioning `e`, got `{warn_label}`");

    // 3. Reversible preset overwrite guard (DP4)
    driver.click_widget_id("fit.eq.dsl.explicit")?;
    assert!(matches!(draft_kind(&driver), AnalysisKind::NonlinearRegression(nl) if nl.custom_dsl.as_deref() == Some("Y = Top * X / (Kd + X)")));
    assert!(has_widget(&driver, "fit.eq.dsl.restore_draft"), "overwriting a non-preset custom draft must reveal Restore Previous Draft");
    driver.click_widget_id("fit.eq.dsl.restore_draft")?;
    assert_eq!(driver.state().views.fit_modal.custom_equation_draft, "Y = e * X");
    assert!(matches!(draft_kind(&driver), AnalysisKind::NonlinearRegression(nl) if nl.custom_dsl.as_deref() == Some("Y = e * X")));
    assert!(!has_widget(&driver, "fit.eq.dsl.restore_draft"), "clicking restore must clear the previous-draft guard");
    assert!(has_widget(&driver, "fit.eq.custom_dsl.warning.0"), "warning must reappear after restoring `Y = e * X`");

    // 4. Searchable DSL Function & Syntax Picker: filter, insert, compile, and sync
    let modal_center = driver.state().dialog_rect_pt.ok_or("missing modal rect")?.center();
    let _ = scroll_to_widget(&mut driver, modal_center, "fit.eq.dsl.fn_browser_toggle", -80.0, 8);
    driver.click_widget_id("fit.eq.dsl.fn_browser_toggle")?;
    let _ = scroll_to_widget(&mut driver, modal_center, "fit.eq.dsl.fn_search", -80.0, 8);
    assert!(has_widget(&driver, "fit.eq.dsl.fn_search"), "expanding picker must reveal search box");

    set_textbox(&mut driver, "fit.eq.custom_dsl", "Y = ")?;
    let _ = scroll_to_widget(&mut driver, modal_center, "fit.eq.dsl.fn_search", -80.0, 8);
    set_textbox(&mut driver, "fit.eq.dsl.fn_search", "besselj")?;
    let _ = scroll_to_widget(&mut driver, modal_center, "fit.eq.dsl.fn.besselj", -80.0, 8);
    assert!(has_widget(&driver, "fit.eq.dsl.fn.besselj"), "searching `besselj` must show its chip");
    assert!(!has_widget(&driver, "fit.eq.dsl.fn.voigt"), "searching `besselj` must filter out `voigt`");
    driver.click_widget_id("fit.eq.dsl.fn.besselj")?;
    assert!(
        driver.state().views.fit_modal.custom_equation_draft.contains("besselj("),
        "expected besselj call inserted into draft, got `{}`",
        driver.state().views.fit_modal.custom_equation_draft
    );
    assert!(
        matches!(draft_kind(&driver), AnalysisKind::NonlinearRegression(nl) if nl.custom_dsl.as_deref() == Some(driver.state().views.fit_modal.custom_equation_draft.as_str()))
    );
    let _ = scroll_to_widget(&mut driver, modal_center, "fit.eq.custom_dsl.status", 120.0, 6);
    assert!(!has_widget(&driver, "fit.eq.custom_dsl.error"), "inserted besselj template must compile cleanly");
    let status = widget_label(&driver, "fit.eq.custom_dsl.status")?;
    assert!(status.contains("nu") && status.contains('k'), "expected extracted params `nu, k` in status, got `{status}`");

    // 5. Section snippet insertion
    let _ = scroll_to_widget(&mut driver, modal_center, "fit.eq.dsl.fn_search", -80.0, 8);
    set_textbox(&mut driver, "fit.eq.dsl.fn_search", "[Constraints]")?;
    let _ = scroll_to_widget(&mut driver, modal_center, "fit.eq.dsl.fn.sec_constraints", -80.0, 8);
    driver.click_widget_id("fit.eq.dsl.fn.sec_constraints")?;
    assert!(driver.state().views.fit_modal.custom_equation_draft.contains("[Constraints]"));

    // 6. Cancel & reopen resets all ephemeral DSL editor state (Pitfall #36)
    let _ = scroll_to_widget(&mut driver, modal_center, "fit.eq.dsl.explicit", 240.0, 6);
    driver.click_widget_id("fit.eq.dsl.explicit")?;
    assert!(driver.state().views.fit_modal.previous_dsl_draft_before_preset.is_some());
    driver.click_widget_id("modal.cancel")?;

    open_edit_driver_now(&mut driver, &fit_id);
    assert!(driver.state().views.fit_modal.previous_dsl_draft_before_preset.is_none(), "cancel/reopen must clear previous_dsl_draft_before_preset");
    assert!(!driver.state().views.fit_modal.dsl_fn_browser_open, "cancel/reopen must collapse dsl_fn_browser_open");
    assert!(driver.state().views.fit_modal.dsl_fn_search.is_empty(), "cancel/reopen must clear dsl_fn_search");
    assert!(driver.state().views.fit_modal.dsl_selected_fn.is_none(), "cancel/reopen must clear dsl_selected_fn");
    driver.click_widget_id("fit.eq.custom_toggle")?;
    assert!(!has_widget(&driver, "fit.eq.dsl.fn_search"));
    assert!(!has_widget(&driver, "fit.eq.dsl.restore_draft"));
    Ok(())
}

#[test]
fn fit_modal_dsl_picker_inserts_and_compiles_voigt_and_lambertw() -> BoxRes {
    let (mut driver, _) = open_custom_dsl_driver(UiThemeMode::Light)?;
    let modal_center = driver.state().dialog_rect_pt.ok_or("missing modal rect")?.center();
    let _ = scroll_to_widget(&mut driver, modal_center, "fit.eq.dsl.fn_browser_toggle", -180.0, 4);
    driver.click_widget_id("fit.eq.dsl.fn_browser_toggle")?;

    for (query, wid, needle, expected_params) in
        [("voigt", "fit.eq.dsl.fn.voigt", "voigt(", &["x0", "sigma", "gamma"][..]), ("lambertw", "fit.eq.dsl.fn.lambertw", "lambertw(", &["a"][..])]
    {
        let _ = scroll_to_widget(&mut driver, modal_center, "fit.eq.custom_dsl", 240.0, 6);
        set_textbox(&mut driver, "fit.eq.custom_dsl", "Y = ")?;
        let _ = scroll_to_widget(&mut driver, modal_center, "fit.eq.dsl.fn_search", -180.0, 6);
        set_textbox(&mut driver, "fit.eq.dsl.fn_search", query)?;
        let _ = scroll_to_widget(&mut driver, modal_center, wid, -180.0, 4);
        driver.click_widget_id(wid)?;

        let draft = driver.state().views.fit_modal.custom_equation_draft.clone();
        assert!(draft.contains(needle), "expected `{needle}` in draft after clicking `{wid}`, got `{draft}`");
        assert!(matches!(draft_kind(&driver), AnalysisKind::NonlinearRegression(nl) if nl.custom_dsl.as_deref() == Some(draft.as_str())));
        let _ = scroll_to_widget(&mut driver, modal_center, "fit.eq.custom_dsl.status", 240.0, 6);
        assert!(
            !has_widget(&driver, "fit.eq.custom_dsl.error"),
            "inserted `{query}` template (`{draft}`) must compile without error in integrated build"
        );
        let status = widget_label(&driver, "fit.eq.custom_dsl.status")?;
        for &p in expected_params {
            assert!(status.contains(p), "expected extracted parameter `{p}` in status `{status}`");
        }
    }
    Ok(())
}

#[test]
fn fit_modal_dsl_editor_screenshot_audit() -> BoxRes {
    let out_dir = std::env::var("CB_DSL_EDITOR_SCREENSHOT_DIR").ok().filter(|s| !s.trim().is_empty()).map(std::path::PathBuf::from);
    if let Some(dir) = out_dir.as_ref() {
        std::fs::create_dir_all(dir)?;
    }

    for (theme, slug) in [(UiThemeMode::Light, "dsl_editor_light"), (UiThemeMode::Dark, "dsl_editor_dark")] {
        let (mut driver, _) = open_custom_dsl_driver(theme)?;
        let modal_center = driver.state().dialog_rect_pt.ok_or("missing modal rect")?.center();

        // Populate restore-draft guard, then enter a warning-producing draft and expand the picker.
        set_textbox(&mut driver, "fit.eq.custom_dsl", "Y = A * X + B")?;
        driver.click_widget_id("fit.eq.dsl.explicit")?;
        assert!(has_widget(&driver, "fit.eq.dsl.restore_draft"));
        set_textbox(&mut driver, "fit.eq.custom_dsl", "Y = e * X")?;
        assert!(has_widget(&driver, "fit.eq.custom_dsl.warning.0"));

        let _ = scroll_to_widget(&mut driver, modal_center, "fit.eq.dsl.fn_browser_toggle", -60.0, 8);
        driver.click_widget_id("fit.eq.dsl.fn_browser_toggle")?;
        let _ = scroll_to_widget(&mut driver, modal_center, "fit.eq.dsl.fn_search", -60.0, 8);
        set_textbox(&mut driver, "fit.eq.dsl.fn_search", "voigt")?;
        let _ = scroll_to_widget(&mut driver, modal_center, "fit.eq.dsl.fn.voigt", -60.0, 8);
        assert_present(
            &driver,
            &["fit.eq.dsl.restore_draft", "fit.eq.custom_dsl", "fit.eq.custom_dsl.warning.0", "fit.eq.dsl.fn_search", "fit.eq.dsl.fn.voigt"],
            slug,
        );
        assert_clean_parity(&driver, slug)?;

        if let Some(dir) = out_dir.as_ref() {
            let entries: Vec<Value> = driver
                .frame_meta()
                .entries
                .iter()
                .map(|n| {
                    json!({
                        "widget_id": n.widget_id,
                        "role": n.role,
                        "label": n.label,
                        "enabled": n.enabled,
                        "disabled_reason": n.disabled_reason,
                        "ellipsized": n.ellipsized,
                        "full_label": n.full_label,
                        "value": n.value,
                        "z_layer": format!("{:?}", n.z_layer),
                        "clipped_rect": [n.clipped_rect.left(), n.clipped_rect.top(), n.clipped_rect.width(), n.clipped_rect.height()],
                        "unclipped_rect": [n.unclipped_rect.left(), n.unclipped_rect.top(), n.unclipped_rect.width(), n.unclipped_rect.height()],
                    })
                })
                .collect();
            let views_snap = driver.state().views.clone();
            driver.state_mut().app.egui_views = views_snap;
            let (png, _, _) = driver
                .state_mut()
                .app
                .render_egui_shell_screenshot_png(RenderTargetSpec { width_px: 1280, height_px: 800, dpi: 96 }, ScreenshotRegionTarget::FullWindow)?;
            std::fs::write(dir.join(format!("{slug}.png")), png)?;
            std::fs::write(dir.join(format!("{slug}_inspect.json")), serde_json::to_string_pretty(&entries)?)?;
        }
    }
    Ok(())
}

/// `CB-2143`: restoring the previous equation also restores the bounds set for its parameters.
#[test]
fn restoring_an_equation_draft_brings_back_its_parameter_rules() -> BoxRes {
    let (mut driver, _) = open_custom_dsl_driver(UiThemeMode::Light)?;
    set_textbox(&mut driver, "fit.eq.custom_dsl", "Y = Slope * X + Base")?;
    let rule = curvebook_doc::ParameterRule {
        name: String::from("Slope"),
        scope: curvebook_doc::ParameterScope::Local,
        initial_override: None,
        lower_bound: Some(0.5),
        upper_bound: None,
    };
    let draft = driver.state_mut().app.canvas_dialogs.edit_params.draft.as_mut().ok_or("missing draft")?;
    if let AnalysisKind::NonlinearRegression(fit) = &mut draft.kind {
        fit.parameter_rules = vec![rule.clone()];
    }
    driver.click_widget_id("fit.eq.dsl.explicit")?;
    assert!(matches!(draft_kind(&driver), AnalysisKind::NonlinearRegression(nl) if nl.parameter_rules.is_empty()));
    driver.click_widget_id("fit.eq.dsl.restore_draft")?;
    assert!(matches!(draft_kind(&driver), AnalysisKind::NonlinearRegression(nl) if nl.parameter_rules == vec![rule]));
    Ok(())
}
