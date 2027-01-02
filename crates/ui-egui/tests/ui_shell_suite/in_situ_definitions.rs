#![forbid(unsafe_code)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

//! In-situ statistical term definitions with subtle visual scent, non-occluding instant popovers,
//! keyboard accessibility (`Tab`/`Enter`/`Space`/`Esc`), and in-app Method Reference drill-up links
//! (`DP5`, `I5.10`, `R36.7`).

use std::sync::Arc;

use crate::human_wf_common::workflow_run::{LiveEditExpectation, LiveEditTarget, ReferenceSpec, WorkflowRun};
use crate::prelude::*;

use curvebook_doc::{ContingencySpec, ContingencyTable, MultipleRowTestsSpec, OutlierSpec};
use curvebook_ui_egui::ManualTopic;
use curvebook_ui_egui::egui_shell::inspect_bridge::inspect_live_egui_snapshot;
use curvebook_ui_egui::egui_shell::rasterizer::EguiScreenshotRegions;
use curvebook_ui_egui::egui_shell::ui_kit::{
    TERM_DEF_BODY_WIDGET_ID, TERM_DEF_MANUAL_LINK_WIDGET_ID, TERM_DEF_METHOD_REF_WIDGET_ID, TERM_DEF_POPOVER_WIDGET_ID, TERM_DEF_TITLE_WIDGET_ID,
};
use curvebook_ui_egui::os_integration::StubPlatformUrlOpener;

fn seed_term_def_doc() -> ProjectDocument {
    let mut doc = ProjectDocument::new("In-Situ Term Definitions Fixtures").expect("project");

    let mut col2 = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 5).expect("col2");
    fill_col_values(&mut col2.data_sets[0], "Vehicle", &[10.2, 11.1, 9.8, 10.6, 10.9]);
    fill_col_values(&mut col2.data_sets[1], "Treated", &[15.4, 16.8, 14.9, 17.2, 16.1]);
    doc.add_data_sheet(DataSheet::new("ds-tg", "Two-Group Assay", TableArchetype::Column(col2)).unwrap()).unwrap();

    let mut col3 = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 3, 4).expect("col3");
    fill_col_values(&mut col3.data_sets[0], "Control", &[10.0, 11.0, 12.0, 13.0]);
    fill_col_values(&mut col3.data_sets[1], "Low", &[14.0, 15.0, 16.0, 17.0]);
    fill_col_values(&mut col3.data_sets[2], "High", &[20.0, 21.0, 22.0, 23.0]);
    doc.add_data_sheet(DataSheet::new("ds-anova", "ANOVA Assay", TableArchetype::Column(col3)).unwrap()).unwrap();

    let mut xy = XyTable::new(SubcolumnMode::RawReplicates(1), 1, 5).expect("xy");
    xy.x_title = String::from("Log[Drug]");
    xy.data_sets[0].title = String::from("Response");
    for (r, (x, y)) in [(-9.0, 5.0), (-8.0, 22.0), (-7.0, 52.0), (-6.0, 84.0), (-5.0, 96.0)].into_iter().enumerate() {
        xy.x_cells[r][0] = curvebook_doc::Cell::number(x);
        xy.data_sets[0].cells[r][0] = curvebook_doc::Cell::number(y);
    }
    doc.add_data_sheet(DataSheet::new("ds-xy", "Dose-Response", TableArchetype::Xy(xy)).unwrap()).unwrap();
    doc
}

/// Assert that a `*.info` visual-scent trigger exists, meets WCAG 2.5.8 (`>= 24×24 pt`),
/// exposes a non-empty localized accessible label, and carries a plain-language AccessKit description.
fn assert_trigger_scent_and_a11y(driver: &mut EguiHumanPathDriver<'_, ShellTestState>, base_widget_id: &str) {
    let trigger_id = format!("{base_widget_id}.info");
    scroll_modal_until_visible(driver, &trigger_id);
    let entry = driver.frame_meta().find_by_widget_id(&trigger_id).unwrap_or_else(|| panic!("missing visual-scent trigger `{trigger_id}`"));
    assert_eq!(entry.role, "button", "trigger `{trigger_id}` must expose button role");
    assert!(entry.enabled, "trigger `{trigger_id}` must remain enabled even if parent control is gated");
    assert!(!entry.label.trim().is_empty(), "trigger `{trigger_id}` must have a non-empty accessible label");
    assert!(
        entry.unclipped_rect.width() >= 24.0 && entry.unclipped_rect.height() >= 24.0,
        "trigger `{trigger_id}` below WCAG 2.5.8 24×24 pt hit target: {:?}",
        entry.unclipped_rect
    );
    if let Some(tree) = driver.accesskit_tree() {
        let (_, ak_node) =
            tree.nodes.iter().find(|(id, _)| *id == entry.accesskit_id).unwrap_or_else(|| panic!("AccessKit missing node for `{trigger_id}`"));
        assert!(
            ak_node.description().is_some_and(|d| !d.trim().is_empty()),
            "AccessKit node for `{trigger_id}` must expose a non-empty definition description"
        );
    }
}

/// Assert that the open popover renders title, definition body, and drill-up Method Reference link
/// without intersecting the explained control or its trigger (`I5.10`).
fn assert_popover_open_non_occluding(driver: &EguiHumanPathDriver<'_, ShellTestState>, base_widget_id: &str, expected_term_substr: &str) {
    let trigger_id = format!("{base_widget_id}.info");
    let ctrl = driver.frame_meta().find_by_widget_id(base_widget_id).unwrap_or_else(|| panic!("missing base control `{base_widget_id}`"));
    let trig = driver.frame_meta().find_by_widget_id(&trigger_id).unwrap_or_else(|| panic!("missing trigger `{trigger_id}`"));
    let pop = driver
        .frame_meta()
        .find_by_widget_id(TERM_DEF_POPOVER_WIDGET_ID)
        .unwrap_or_else(|| panic!("expected open term definition popover for `{base_widget_id}`"));
    let title = driver.frame_meta().find_by_widget_id(TERM_DEF_TITLE_WIDGET_ID).expect("popover missing term title");
    let body = driver.frame_meta().find_by_widget_id(TERM_DEF_BODY_WIDGET_ID).expect("popover missing definition body");
    let drill_up = driver.frame_meta().find_by_widget_id(TERM_DEF_METHOD_REF_WIDGET_ID).expect("popover missing Method Reference drill-up link");

    assert!(
        title.label.to_lowercase().contains(&expected_term_substr.to_lowercase()),
        "popover title `{}` did not contain `{expected_term_substr}`",
        title.label
    );
    assert!(body.label.trim().len() >= 24, "popover definition body too short: `{}`", body.label);
    assert!(!drill_up.label.trim().is_empty(), "drill-up link must have non-empty label");
    assert!(drill_up.enabled, "drill-up Method Reference link must be enabled");
    assert!(drill_up.unclipped_rect.height() >= 24.0, "drill-up link height below 24 pt target: {:?}", drill_up.unclipped_rect);

    let avoid = ctrl.unclipped_rect.union(trig.unclipped_rect);
    assert!(
        !pop.unclipped_rect.intersects(avoid),
        "I5.10 violation: definition popover {:?} occludes explained control+trigger {:?}",
        pop.unclipped_rect,
        avoid
    );
    for entry in &driver.frame_meta().entries {
        let is_selected_radio = entry.z_layer == curvebook_ui_egui::inspect::ZLayer::ModalDialog
            && entry.role == "radio"
            && (entry.value == Some(serde_json::json!(true))
                || entry.value.as_ref().and_then(|v| v.get("selected")).and_then(serde_json::Value::as_bool) == Some(true));
        if is_selected_radio {
            assert!(
                !pop.unclipped_rect.intersects(entry.unclipped_rect),
                "I5.10 violation: definition popover {:?} occludes currently selected radio `{}` ({:?})",
                pop.unclipped_rect,
                entry.widget_id,
                entry.unclipped_rect
            );
        }
    }
    assert!(
        driver.viewport_rect().contains_rect(pop.unclipped_rect),
        "definition popover {:?} overflows viewport {:?}",
        pop.unclipped_rect,
        driver.viewport_rect()
    );
    if let Some(tree) = driver.accesskit_tree() {
        let (_, ak_trig) = tree.nodes.iter().find(|(id, _)| *id == trig.accesskit_id).expect("AccessKit missing open trigger node");
        assert_eq!(ak_trig.is_expanded(), Some(true), "open trigger `{trigger_id}` must report AccessKit expanded=true");
        let (_, ak_pop) = tree.nodes.iter().find(|(id, _)| *id == pop.accesskit_id).expect("AccessKit missing popover node");
        assert!(ak_pop.description().is_some_and(|d| !d.trim().is_empty()), "popover AccessKit node must carry description");
    }
}

/// Audit a settled `ui.inspect(scope="dialog")` snapshot against `interface-design.md` §9.1.
fn audit_dialog_inspect_sec91(app: &UiApp, label: &str) {
    let snap = inspect_live_egui_snapshot(app, ViewportMetrics::new(1280.0, 800.0, 1.0), Some("dialog"), false);
    let dlg = snap.dialog.as_ref().unwrap_or_else(|| panic!("{label}: expected active dialog in ui.inspect snapshot"));
    let info_triggers: Vec<_> = dlg.controls.iter().chain(dlg.buttons.iter()).filter(|n| n.widget_id.ends_with(".info")).collect();
    assert!(!info_triggers.is_empty(), "{label}: expected visible `.info` visual-scent triggers in ui.inspect dialog snapshot");
    for node in dlg.tabs.iter().chain(dlg.controls.iter()).chain(dlg.buttons.iter()) {
        assert!(!node.role.trim().is_empty(), "{label}: `{}` missing role", node.widget_id);
        assert!(!node.label.trim().is_empty(), "{label}: `{}` missing accessible label", node.widget_id);
    }
}

fn open_edit_params_driver(
    doc: ProjectDocument,
    res_id_str: &str,
    src_id_str: &str,
    kind: AnalysisKind,
    active_tab: &str,
    paired: bool,
) -> EguiHumanPathDriver<'static, ShellTestState> {
    let res_id = SheetId::new(res_id_str);
    let spec = AnalysisSpec::new(res_id.clone(), SheetId::new(src_id_str), kind).expect("spec");
    let mut driver = make_doc_driver(doc, 1280.0, 800.0);
    driver.state_mut().app.canvas_dialogs.active_dialog = ActiveDialog::EditAnalysisParameters { result_sheet_id: res_id };
    driver.state_mut().app.canvas_dialogs.edit_params = EditAnalysisParametersState {
        draft: Some(spec),
        active_tab: active_tab.to_owned(),
        assume_gaussian: true,
        paired_or_matched: paired,
        pending_create: true,
        ..Default::default()
    };
    driver.run_settled();
    driver
}

#[test]
fn two_group_in_situ_definitions_hover_keyboard_and_drill_up() -> TestRes {
    let mut driver = open_edit_params_driver(
        seed_term_def_doc(),
        "res-tg-def",
        "ds-tg",
        AnalysisKind::TwoGroupComparison(TwoGroupSpec::default()),
        "experimental_design",
        false,
    );

    // 1. Primary 6 two-group test methods expose visual scent triggers.
    for id in ["edit.tg.welch_t", "edit.tg.unpaired_t", "edit.tg.paired_t", "edit.tg.mann_whitney", "edit.tg.wilcoxon", "edit.tg.one_sample_t"] {
        assert_trigger_scent_and_a11y(&mut driver, id);
    }

    // 2. Audit §9.1 on resting Two-Group modal before opening disclosures + scientific typography & unified V8.3 disclosure.
    audit_dialog_inspect_sec91(&driver.state().app, "two_group_rest");
    let two_sided = driver.frame_meta().find_by_widget_id("edit.tg.alt.two_sided").expect("two-sided alternative radio");
    assert!(
        two_sided.label.contains('\u{2260}') && !two_sided.label.contains("!="),
        "expected proper Unicode inequality sign `≠` in `{}`",
        two_sided.label
    );
    let why_welch = driver.frame_meta().find_by_widget_id("edit.tg.why_welch_toggle").expect("unified Why Welch disclosure");
    assert_eq!(why_welch.value.as_ref().and_then(|v| v.get("expanded")).and_then(serde_json::Value::as_bool), Some(false));
    driver.click_widget_id("edit.tg.why_welch_toggle")?;
    let why_welch_open = driver.frame_meta().find_by_widget_id("edit.tg.why_welch_toggle").expect("expanded Why Welch disclosure");
    assert_eq!(why_welch_open.value.as_ref().and_then(|v| v.get("expanded")).and_then(serde_json::Value::as_bool), Some(true));
    driver.click_widget_id("edit.tg.why_welch_toggle")?;

    // 3. Keyboard Tab navigation from `edit.tg.welch_t` reaches `edit.tg.welch_t.info`.
    let welch_id = driver.frame_meta().find_by_widget_id("edit.tg.welch_t").expect("welch radio").egui_id;
    let welch_info_id = driver.frame_meta().find_by_widget_id("edit.tg.welch_t.info").expect("welch info").egui_id;
    driver.ctx().memory_mut(|m| m.request_focus(welch_id));
    driver.run_settled();
    driver.press_egui_key(Key::Tab, Modifiers::NONE);
    assert_eq!(
        driver.ctx().memory(|m| m.focused()),
        Some(welch_info_id),
        "Tab from `edit.tg.welch_t` must land directly on its `.info` scent trigger"
    );

    // 4. `Enter` opens the definition popover non-occludingly WITHOUT submitting the modal.
    driver.press_egui_key(Key::Enter, Modifiers::NONE);
    assert!(
        matches!(driver.state().app.canvas_dialogs.active_dialog, ActiveDialog::EditAnalysisParameters { .. }),
        "Enter on focused `.info` trigger must open definition popover, never submit dialog"
    );
    assert_popover_open_non_occluding(&driver, "edit.tg.welch_t", "Welch");

    // 5. `Esc` dismisses the popover first, keeps modal open, and restores focus to trigger (`I3.2`).
    driver.press_egui_key(Key::Escape, Modifiers::NONE);
    assert!(driver.frame_meta().find_by_widget_id(TERM_DEF_POPOVER_WIDGET_ID).is_none(), "Esc must dismiss term definition popover");
    assert!(
        matches!(driver.state().app.canvas_dialogs.active_dialog, ActiveDialog::EditAnalysisParameters { .. }),
        "Esc dismissing popover must not close enclosing dialog"
    );
    assert_eq!(driver.ctx().memory(|m| m.focused()), Some(welch_info_id), "Esc must restore keyboard focus to opening `.info` trigger");

    // 6. `Space` also opens the popover, `Tab` reaches drill-up link, and `Enter` opens Method Reference.
    driver.press_egui_key(Key::Space, Modifiers::NONE);
    assert_popover_open_non_occluding(&driver, "edit.tg.welch_t", "Welch");
    let link_id = driver.frame_meta().find_by_widget_id(TERM_DEF_METHOD_REF_WIDGET_ID).expect("drill-up link").egui_id;
    driver.press_egui_key(Key::Tab, Modifiers::NONE);
    assert_eq!(driver.ctx().memory(|m| m.focused()), Some(link_id), "Tab from open trigger must reach Method Reference drill-up link");
    driver.press_egui_key(Key::Enter, Modifiers::NONE);
    assert!(driver.frame_meta().find_by_widget_id(TERM_DEF_POPOVER_WIDGET_ID).is_none(), "drill-up activation should close popover");
    assert!(driver.state().views.stats_modals.show_method_reference, "drill-up link must open in-app Method Reference panel");
    assert!(driver.frame_meta().find_by_widget_id("edit.method_ref.title").is_some(), "Method Reference title must be visible");
    let focus_entry = driver.frame_meta().find_by_widget_id("edit.method_ref.focus").expect("Method Reference focus entry");
    assert!(focus_entry.label.contains("Welch"), "Method Reference focus should surface Welch context, got `{}`", focus_entry.label);

    // `Esc` closes Method Reference without closing modal.
    driver.press_egui_key(Key::Escape, Modifiers::NONE);
    assert!(!driver.state().views.stats_modals.show_method_reference, "Esc should close Method Reference panel first");
    assert!(matches!(driver.state().app.canvas_dialogs.active_dialog, ActiveDialog::EditAnalysisParameters { .. }));

    // 7. Instant hover reveal (`0 ms`, no dwell delay) on Mann–Whitney trigger and dismissal on move-away.
    driver.hover_widget_id("edit.tg.mann_whitney.info")?;
    assert_popover_open_non_occluding(&driver, "edit.tg.mann_whitney", "Mann");
    driver.hover_at(Pos2::new(8.0, 8.0))?;
    assert!(driver.frame_meta().find_by_widget_id(TERM_DEF_POPOVER_WIDGET_ID).is_none(), "moving pointer away must close hover popover");

    // 8. Expand `More methods` & `Advanced` disclosures and verify remaining 8 methods + TOST/Bayes/Bootstrap triggers.
    driver.click_widget_id("edit.tg.more_methods_toggle")?;
    for id in [
        "edit.tg.lognormal_welch",
        "edit.tg.lognormal",
        "edit.tg.ratio_paired",
        "edit.tg.one_sample_ratio_t",
        "edit.tg.brunner_munzel",
        "edit.tg.one_sample_wilcoxon",
        "edit.tg.ks",
        "edit.tg.sign",
    ] {
        assert_trigger_scent_and_a11y(&mut driver, id);
    }
    scroll_modal_until_visible(&mut driver, "edit.tg.advanced_options_toggle");
    driver.click_widget_id("edit.tg.advanced_options_toggle")?;
    for id in ["edit.tg.tost_enable", "edit.two_group.bayes_factor", "edit.tg.bootstrap_ci"] {
        assert_trigger_scent_and_a11y(&mut driver, id);
    }

    Ok(())
}

#[test]
fn stat_params_multiplicity_and_anova_in_situ_definitions() -> TestRes {
    // 1. Stat Params (Multiple Row t-Tests) Multiplicity tab: all 13 methods carry triggers.
    let mut sp_drv = open_edit_params_driver(
        seed_term_def_doc(),
        "res-rowt-def",
        "ds-anova",
        AnalysisKind::MultipleRowTTests(MultipleRowTestsSpec::default()),
        "multiple_comparisons",
        false,
    );
    audit_dialog_inspect_sec91(&sp_drv.state().app, "stat_params_multiplicity_rest");
    // Disabled options (Tukey HSD / Dunnett on Multiple Row t-Tests) keep enabled triggers with dimmed parent_enabled=false metadata,
    // while active BH FDR stays visibly selected and unobstructed when Holm-Sidak's popover opens.
    for disabled_id in ["edit.post_hoc.tukey.info", "edit.post_hoc.dunnett.info"] {
        let info = sp_drv.frame_meta().find_by_widget_id(disabled_id).unwrap_or_else(|| panic!("missing `{disabled_id}`"));
        assert!(info.enabled, "`{disabled_id}` trigger stays interactive");
        assert_eq!(
            info.value.as_ref().and_then(|v| v.get("parent_enabled")).and_then(serde_json::Value::as_bool),
            Some(false),
            "`{disabled_id}` should dim via parent_enabled=false"
        );
    }
    let bh_radio = sp_drv.frame_meta().find_by_widget_id("edit.post_hoc.bh").expect("BH FDR radio");
    assert_eq!(bh_radio.value, Some(serde_json::json!(true)), "BH FDR must be the active selected method");
    sp_drv.click_widget_id("edit.post_hoc.holm_sidak.info")?;
    assert_popover_open_non_occluding(&sp_drv, "edit.post_hoc.holm_sidak", "Holm");
    sp_drv.press_egui_key(Key::Escape, Modifiers::NONE);
    assert!(
        sp_drv.frame_meta().find_by_widget_id(TERM_DEF_POPOVER_WIDGET_ID).is_none(),
        "Esc must keep popover dismissed even while pointer remains over trigger"
    );
    sp_drv.click_widget_id("edit.post_hoc.more_toggle")?;
    for id in [
        "edit.post_hoc.tukey",
        "edit.post_hoc.dunnett",
        "edit.post_hoc.holm_sidak",
        "edit.post_hoc.holm_bonferroni",
        "edit.post_hoc.bh",
        "edit.post_hoc.none",
        "edit.post_hoc.bonferroni",
        "edit.post_hoc.sidak",
        "edit.post_hoc.hochberg",
        "edit.post_hoc.hommel",
        "edit.post_hoc.scheffe",
        "edit.post_hoc.duncan",
        "edit.post_hoc.bky",
    ] {
        assert_trigger_scent_and_a11y(&mut sp_drv, id);
    }
    scroll_modal_until_visible(&mut sp_drv, "edit.post_hoc.holm_sidak.info");
    sp_drv.click_widget_id("edit.post_hoc.holm_sidak.info")?;
    assert_popover_open_non_occluding(&sp_drv, "edit.post_hoc.holm_sidak", "Holm");
    sp_drv.click_widget_id(TERM_DEF_METHOD_REF_WIDGET_ID)?;
    assert!(sp_drv.state().views.stats_modals.show_method_reference, "Holm-Sidak drill-up must open Method Reference");
    assert!(sp_drv.frame_meta().find_by_widget_id("edit.method_ref.focus").is_some());

    // 2. One-Way ANOVA modal across Design, Repeated-Measures, Multiple Comparisons, and Residuals tabs.
    let mut anova_drv = open_edit_params_driver(
        seed_term_def_doc(),
        "res-anova-def",
        "ds-anova",
        AnalysisKind::OneWayAnova(OneWayAnovaSpec::default()),
        "experimental_design",
        true,
    );
    for id in ["edit.anova.welch", "edit.anova.ordinary", "edit.anova.rm", "edit.anova.kruskal", "edit.anova.friedman"] {
        assert_trigger_scent_and_a11y(&mut anova_drv, id);
    }
    audit_dialog_inspect_sec91(&anova_drv.state().app, "anova_design_rest");
    assert!(
        anova_drv.frame_meta().find_by_widget_id("edit.anova.why_welch_toggle").is_some(),
        "One-Way ANOVA Design tab should use unified V8.3 Why Welch disclosure"
    );

    // Repeated-Measures tab: Geisser-Greenhouse & Mixed-Effects REML.
    anova_drv.click_widget_id("edit.tab.repeated_measures")?;
    assert_trigger_scent_and_a11y(&mut anova_drv, "edit.sphericity.geisser_greenhouse");
    assert_trigger_scent_and_a11y(&mut anova_drv, "edit.rm.mixed_effects_reml");
    anova_drv.click_widget_id("edit.sphericity.geisser_greenhouse.info")?;
    assert_popover_open_non_occluding(&anova_drv, "edit.sphericity.geisser_greenhouse", "Geisser");
    anova_drv.click_widget_id(TERM_DEF_METHOD_REF_WIDGET_ID)?;
    assert!(anova_drv.state().views.anova_modal.show_method_reference, "Geisser-Greenhouse drill-up must open ANOVA Method Reference");
    anova_drv.press_egui_key(Key::Escape, Modifiers::NONE);

    // Multiple Comparisons tab: Games-Howell, Benjamini-Yekutieli, Holm-Sidak, etc.
    anova_drv.click_widget_id("edit.tab.multiple_comparisons")?;
    anova_drv.click_widget_id("edit.post_hoc.more_toggle")?;
    for id in [
        "edit.post_hoc.tukey",
        "edit.post_hoc.dunnett",
        "edit.post_hoc.dunn",
        "edit.post_hoc.games_howell",
        "edit.post_hoc.holm_bonferroni",
        "edit.post_hoc.holm_sidak",
        "edit.post_hoc.bh",
        "edit.post_hoc.bonferroni",
        "edit.post_hoc.sidak",
        "edit.post_hoc.hochberg",
        "edit.post_hoc.hommel",
        "edit.post_hoc.duncan",
        "edit.post_hoc.scheffe",
        "edit.post_hoc.fisher_lsd",
        "edit.post_hoc.bky",
        "edit.post_hoc.by",
        "edit.post_hoc.none",
    ] {
        assert_trigger_scent_and_a11y(&mut anova_drv, id);
    }

    // Residuals / Diagnostics tab: Brown-Forsythe homoscedasticity check.
    anova_drv.click_widget_id("edit.tab.diagnostics")?;
    assert_trigger_scent_and_a11y(&mut anova_drv, "edit.diag.homoscedasticity");
    anova_drv.hover_widget_id("edit.diag.homoscedasticity.info")?;
    assert_popover_open_non_occluding(&anova_drv, "edit.diag.homoscedasticity", "Brown");

    Ok(())
}

#[test]
fn fit_compare_weight_and_outlier_in_situ_definitions() -> TestRes {
    // 1. Fit Modal [Compare] tab: Extra-SS F, AICc, LRT + in-app Method Reference drill-up.
    let mut fit_drv = open_edit_params_driver(
        seed_term_def_doc(),
        "res-fit-def",
        "ds-xy",
        AnalysisKind::NonlinearRegression(Box::new(NonlinearFitSpec::new("log_agonist_vs_response_4pl"))),
        "compare",
        false,
    );
    for id in ["fit.cmp.extra_f", "fit.cmp.aicc", "fit.cmp.lrt"] {
        assert_trigger_scent_and_a11y(&mut fit_drv, id);
    }
    audit_dialog_inspect_sec91(&fit_drv.state().app, "fit_compare_rest");

    let aicc_info = fit_drv.frame_meta().find_by_widget_id("fit.cmp.aicc.info").expect("AICc trigger").egui_id;
    fit_drv.ctx().memory_mut(|m| m.request_focus(aicc_info));
    fit_drv.run_settled();
    fit_drv.press_egui_key(Key::Space, Modifiers::NONE);
    assert_popover_open_non_occluding(&fit_drv, "fit.cmp.aicc", "AICc");
    fit_drv.click_widget_id(TERM_DEF_METHOD_REF_WIDGET_ID)?;
    assert!(fit_drv.state().views.fit_modal.show_method_reference, "Fit drill-up link must open Fit Method Reference panel");
    assert!(fit_drv.frame_meta().find_by_widget_id("edit.method_ref.title").is_some());
    assert!(fit_drv.frame_meta().find_by_widget_id("edit.method_ref.focus").is_some());
    assert!(
        fit_drv.frame_meta().find_by_widget_id("dialog.button.method_ref").is_none(),
        "Fit modal footer must keep show_method_reference=false (preserving analysis_param_footers contract)"
    );
    fit_drv.press_egui_key(Key::Escape, Modifiers::NONE);
    assert!(!fit_drv.state().views.fit_modal.show_method_reference, "Esc should dismiss Fit Method Reference panel first");
    assert!(matches!(fit_drv.state().app.canvas_dialogs.active_dialog, ActiveDialog::EditAnalysisParameters { .. }));

    // 2. Fit Modal [Weight] tab: Least Squares, Poisson, Cauchy M-estimator, ROUT (Q), and weighting schemes.
    fit_drv.click_widget_id("fit.tab.weight")?;
    for id in [
        "fit.method.ls",
        "fit.method.poisson",
        "fit.method.robust",
        "fit.method.rout",
        "fit.wt.none",
        "fit.wt.rel_sq",
        "fit.wt.rel",
        "fit.wt.inv_x2",
        "fit.wt.obs_sd",
    ] {
        assert_trigger_scent_and_a11y(&mut fit_drv, id);
    }
    audit_dialog_inspect_sec91(&fit_drv.state().app, "fit_weight_rest");
    for (wid, expected_sup) in [("fit.wt.rel_sq", "1/Y\u{00b2}"), ("fit.wt.inv_x2", "1/X\u{00b2}"), ("fit.wt.obs_sd", "1/SD\u{00b2}")] {
        let entry = fit_drv.frame_meta().find_by_widget_id(wid).unwrap_or_else(|| panic!("missing `{wid}`"));
        assert!(entry.label.contains(expected_sup) && !entry.label.contains("^2"), "expected superscript `{expected_sup}` in `{}`", entry.label);
    }
    scroll_modal_until_visible(&mut fit_drv, "fit.method.rout.info");
    fit_drv.hover_widget_id("fit.method.rout.info")?;
    assert_popover_open_non_occluding(&fit_drv, "fit.method.rout", "ROUT");

    // 3. Outlier Detection modal: ROUT vs Grubbs triggers & drill-up.
    let mut out_drv = open_edit_params_driver(
        seed_term_def_doc(),
        "res-out-def",
        "ds-tg",
        AnalysisKind::OutlierDetection(OutlierSpec::Rout { fdr_q_percent: 1.0 }),
        "experimental_design",
        false,
    );
    assert_trigger_scent_and_a11y(&mut out_drv, "edit.outlier.rout");
    assert_trigger_scent_and_a11y(&mut out_drv, "edit.outlier.grubbs");
    audit_dialog_inspect_sec91(&out_drv.state().app, "outlier_rest");
    out_drv.click_widget_id("edit.outlier.rout.info")?;
    assert_popover_open_non_occluding(&out_drv, "edit.outlier.rout", "ROUT");
    out_drv.click_widget_id(TERM_DEF_METHOD_REF_WIDGET_ID)?;
    assert!(out_drv.state().views.stats_modals.show_method_reference, "Outlier ROUT drill-up must open Method Reference");

    Ok(())
}

#[test]
fn in_situ_definitions_multilocale_render_cleanly() -> TestRes {
    for locale in ["en", "de", "ja", "ru", "ar", "he"] {
        let mut drv = open_edit_params_driver(
            seed_term_def_doc(),
            "res-loc-def",
            "ds-tg",
            AnalysisKind::TwoGroupComparison(TwoGroupSpec::default()),
            "experimental_design",
            false,
        );
        drv.state_mut().app.locale = locale.to_owned();
        drv.set_tokens(Tokens::from_theme_spec(&drv.state().app.theme, locale));
        drv.run_settled();
        drv.click_widget_id("edit.tg.welch_t.info")?;
        let body = drv.frame_meta().find_by_widget_id(TERM_DEF_BODY_WIDGET_ID).unwrap_or_else(|| panic!("missing popover body in locale `{locale}`"));
        let link =
            drv.frame_meta().find_by_widget_id(TERM_DEF_METHOD_REF_WIDGET_ID).unwrap_or_else(|| panic!("missing drill-up link in locale `{locale}`"));
        assert!(!body.label.trim().is_empty(), "empty body in locale `{locale}`");
        assert!(!link.label.trim().is_empty(), "empty drill-up label in locale `{locale}`");
    }
    Ok(())
}

fn capture_dialog_rest_and_popover_pngs(
    app: &mut UiApp,
    mode: UiThemeMode,
    trigger_widget_id: &str,
    out_dir: &Path,
    stem: &str,
    also_capture_drill_up: bool,
) -> TestRes {
    app.theme = UiThemeSpec::for_mode(mode);
    let mode_slug = match mode {
        UiThemeMode::Light => "light",
        UiThemeMode::Dark => "dark",
        UiThemeMode::HighContrast => "hc",
    };
    let target = RenderTargetSpec { width_px: 1280, height_px: 800, dpi: 96 };
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    curvebook_ui_egui::egui_shell::fonts::install_default_egui_fonts_cached(&ctx);
    let mut rasterizer = EguiSoftwareRasterizer::new();
    let mut time_sec = 0.0_f64;

    let run_pass = |ctx: &egui::Context,
                    app: &mut UiApp,
                    events: Vec<egui::Event>,
                    time_sec: &mut f64|
     -> (egui::FullOutput, FrameInspectMeta, EguiScreenshotRegions) {
        *time_sec += 1.0 / 60.0;
        let raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 800.0))),
            events,
            time: Some(*time_sec),
            ..Default::default()
        };
        let mut meta = FrameInspectMeta::new();
        let mut intents = PendingUiIntents::new();
        let mut regions = EguiScreenshotRegions::default();
        let out = ctx.run_ui(raw, |ui| {
            let mut views = std::mem::take(&mut app.egui_views);
            let rep = render_egui_shell_frame(ui, app, &mut views, &mut meta, &mut intents);
            app.egui_views = views;
            regions = rep.regions;
        });
        let _ = intents.commit_if_settled(app, false);
        (out, meta, regions)
    };

    let clear_col = Tokens::from_theme_spec(&app.theme, &app.locale).surface_bg;

    // 1. Settle modal fade-in (12 frames = 0.20 s) so backdrop and card reach full opacity, then save `<stem>_rest_<mode>.png`.
    for _ in 0..12 {
        let (mut out_warm, _, _) = run_pass(&ctx, app, Vec::new(), &mut time_sec);
        rasterizer.consume_textures_set(&mut out_warm.textures_delta);
        rasterizer.consume_textures_free(&mut out_warm.textures_delta);
    }
    let (mut out_rest, meta_rest, regions_rest) = run_pass(&ctx, app, Vec::new(), &mut time_sec);
    let (png_rest, _, _) = rasterizer
        .render_egui_screenshot_png(&ctx, &mut out_rest, target, ScreenshotRegionTarget::FullWindow, regions_rest, clear_col)
        .map_err(|e| e.to_string())?;
    std::fs::write(out_dir.join(format!("{stem}_rest_{mode_slug}.png")), &png_rest).map_err(|e| e.to_string())?;
    let rest_snap = inspect_live_egui_snapshot(app, ViewportMetrics::new(1280.0, 800.0, 1.0), Some("dialog"), false);
    if let Ok(json_bytes) = serde_json::to_vec_pretty(&rest_snap) {
        let _ = std::fs::write(out_dir.join(format!("{stem}_rest_{mode_slug}_inspect.json")), json_bytes);
    }

    // 2. Click the visual-scent trigger to pin the non-occluding definition popover open.
    let trig_pos = meta_rest
        .find_by_widget_id(trigger_widget_id)
        .unwrap_or_else(|| panic!("screenshot fixture missing trigger `{trigger_widget_id}`"))
        .clipped_rect
        .center();
    let click_events = vec![
        egui::Event::PointerMoved(trig_pos),
        egui::Event::PointerButton { pos: trig_pos, button: egui::PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE },
        egui::Event::PointerButton { pos: trig_pos, button: egui::PointerButton::Primary, pressed: false, modifiers: Modifiers::NONE },
    ];
    let (mut out_click, _, _) = run_pass(&ctx, app, click_events, &mut time_sec);
    rasterizer.consume_textures_set(&mut out_click.textures_delta);
    rasterizer.consume_textures_free(&mut out_click.textures_delta);
    let (mut out_pop, meta_pop, regions_pop) = run_pass(&ctx, app, vec![egui::Event::PointerMoved(trig_pos)], &mut time_sec);
    let pop_entry = meta_pop
        .find_by_widget_id(TERM_DEF_POPOVER_WIDGET_ID)
        .unwrap_or_else(|| panic!("screenshot fixture expected open popover for `{trigger_widget_id}`"));
    if stem == "multiplicity" {
        let bh = meta_pop.find_by_widget_id("edit.post_hoc.bh").expect("multiplicity screenshot missing active BH FDR radio");
        assert_eq!(bh.value, Some(serde_json::json!(true)), "multiplicity screenshot must show BH FDR selected");
        assert!(
            !pop_entry.unclipped_rect.intersects(bh.unclipped_rect),
            "multiplicity popover {:?} must not cover selected BH FDR radio {:?}",
            pop_entry.unclipped_rect,
            bh.unclipped_rect
        );
    }
    let (png_pop, _, _) = rasterizer
        .render_egui_screenshot_png(&ctx, &mut out_pop, target, ScreenshotRegionTarget::FullWindow, regions_pop, clear_col)
        .map_err(|e| e.to_string())?;
    std::fs::write(out_dir.join(format!("{stem}_popover_{mode_slug}.png")), &png_pop).map_err(|e| e.to_string())?;
    let pop_entries: Vec<_> = meta_pop
        .entries
        .iter()
        .filter(|e| e.widget_id.starts_with("dialog.term_def.") || e.widget_id == trigger_widget_id)
        .map(|e| {
            serde_json::json!({
                "widget_id": e.widget_id,
                "role": e.role,
                "label": e.label,
                "enabled": e.enabled,
                "rect": [e.unclipped_rect.min.x, e.unclipped_rect.min.y, e.unclipped_rect.max.x, e.unclipped_rect.max.y],
                "value": e.value,
            })
        })
        .collect();
    if let Ok(json_bytes) = serde_json::to_vec_pretty(&pop_entries) {
        let _ = std::fs::write(out_dir.join(format!("{stem}_popover_{mode_slug}_inspect.json")), json_bytes);
    }

    // 3. Optionally click the drill-up Method Reference link and capture the resulting in-app card.
    if also_capture_drill_up {
        let link_pos = meta_pop.find_by_widget_id(TERM_DEF_METHOD_REF_WIDGET_ID).expect("missing drill-up link").clipped_rect.center();
        let link_click = vec![
            egui::Event::PointerMoved(link_pos),
            egui::Event::PointerButton { pos: link_pos, button: egui::PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE },
            egui::Event::PointerButton { pos: link_pos, button: egui::PointerButton::Primary, pressed: false, modifiers: Modifiers::NONE },
        ];
        let (mut out_d1, _, _) = run_pass(&ctx, app, link_click, &mut time_sec);
        rasterizer.consume_textures_set(&mut out_d1.textures_delta);
        rasterizer.consume_textures_free(&mut out_d1.textures_delta);
        let (mut out_d2, meta_d2, regions_d2) = run_pass(&ctx, app, Vec::new(), &mut time_sec);
        assert!(meta_d2.find_by_widget_id("edit.method_ref.focus").is_some(), "expected focused Method Reference panel");
        let (png_ref, _, _) = rasterizer
            .render_egui_screenshot_png(&ctx, &mut out_d2, target, ScreenshotRegionTarget::FullWindow, regions_d2, clear_col)
            .map_err(|e| e.to_string())?;
        std::fs::write(out_dir.join(format!("{stem}_method_ref_{mode_slug}.png")), &png_ref).map_err(|e| e.to_string())?;
    }

    Ok(())
}

#[test]
#[ignore = "manual screenshot capture helper; set CB_R36_7_SHOT_DIR and run with -- --ignored (CB-1979)"]
fn in_situ_definitions_screenshot_audit_fixture() -> TestRes {
    let dir_os = std::env::var_os("CB_R36_7_SHOT_DIR").ok_or_else(|| String::from("set CB_R36_7_SHOT_DIR when running manual screenshot capture"))?;
    let out_dir = PathBuf::from(dir_os);
    std::fs::create_dir_all(&out_dir).map_err(|e| e.to_string())?;
    let modes = [UiThemeMode::Light, UiThemeMode::Dark, UiThemeMode::HighContrast];

    // 1. Two-Group (visual scent at rest + Welch's t popover with drill-up link)
    for mode in modes {
        let mut app = UiApp::from_session(Session::from_document(seed_term_def_doc()));
        let res_id = SheetId::new("res-tg-shot");
        let spec = AnalysisSpec::new(res_id.clone(), SheetId::new("ds-tg"), AnalysisKind::TwoGroupComparison(TwoGroupSpec::default()))
            .map_err(|e| e.to_string())?;
        app.canvas_dialogs.active_dialog = ActiveDialog::EditAnalysisParameters { result_sheet_id: res_id };
        app.canvas_dialogs.edit_params = EditAnalysisParametersState {
            draft: Some(spec),
            active_tab: String::from("experimental_design"),
            assume_gaussian: true,
            paired_or_matched: false,
            pending_create: true,
            ..Default::default()
        };
        capture_dialog_rest_and_popover_pngs(&mut app, mode, "edit.tg.welch_t.info", &out_dir, "two_group", mode == UiThemeMode::Light)?;
    }

    // 2. Stat Params Multiplicity (visual scent at rest + Holm-Sidak popover with drill-up link)
    for mode in modes {
        let mut app = UiApp::from_session(Session::from_document(seed_term_def_doc()));
        let res_id = SheetId::new("res-mc-shot");
        let spec = AnalysisSpec::new(res_id.clone(), SheetId::new("ds-anova"), AnalysisKind::MultipleRowTTests(MultipleRowTestsSpec::default()))
            .map_err(|e| e.to_string())?;
        app.canvas_dialogs.active_dialog = ActiveDialog::EditAnalysisParameters { result_sheet_id: res_id };
        app.canvas_dialogs.edit_params = EditAnalysisParametersState {
            draft: Some(spec),
            active_tab: String::from("multiple_comparisons"),
            assume_gaussian: true,
            paired_or_matched: false,
            pending_create: true,
            ..Default::default()
        };
        capture_dialog_rest_and_popover_pngs(&mut app, mode, "edit.post_hoc.holm_sidak.info", &out_dir, "multiplicity", false)?;
    }

    // 3. Fit Weighting (visual scent at rest + ROUT (Q) popover with drill-up link)
    for mode in modes {
        let mut app = UiApp::from_session(Session::from_document(seed_term_def_doc()));
        let res_id = SheetId::new("res-fit-wt-shot");
        let spec = AnalysisSpec::new(
            res_id.clone(),
            SheetId::new("ds-xy"),
            AnalysisKind::NonlinearRegression(Box::new(NonlinearFitSpec::new("log_agonist_vs_response_4pl"))),
        )
        .map_err(|e| e.to_string())?;
        app.canvas_dialogs.active_dialog = ActiveDialog::EditAnalysisParameters { result_sheet_id: res_id };
        app.canvas_dialogs.edit_params =
            EditAnalysisParametersState { draft: Some(spec), active_tab: String::from("weight"), pending_create: true, ..Default::default() };
        capture_dialog_rest_and_popover_pngs(&mut app, mode, "fit.method.rout.info", &out_dir, "fit_weight", false)?;
    }

    // 4. Fit Compare (visual scent at rest + AICc popover + Method Reference drill-up across all themes)
    for mode in modes {
        let mut app = UiApp::from_session(Session::from_document(seed_term_def_doc()));
        let res_id = SheetId::new("res-fit-cmp-shot");
        let spec = AnalysisSpec::new(
            res_id.clone(),
            SheetId::new("ds-xy"),
            AnalysisKind::NonlinearRegression(Box::new(NonlinearFitSpec::new("log_agonist_vs_response_4pl"))),
        )
        .map_err(|e| e.to_string())?;
        app.canvas_dialogs.active_dialog = ActiveDialog::EditAnalysisParameters { result_sheet_id: res_id };
        app.canvas_dialogs.edit_params =
            EditAnalysisParametersState { draft: Some(spec), active_tab: String::from("compare"), pending_create: true, ..Default::default() };
        capture_dialog_rest_and_popover_pngs(&mut app, mode, "fit.cmp.aicc.info", &out_dir, "fit_compare", mode == UiThemeMode::Light)?;
    }

    Ok(())
}

#[test]
fn cb_1311_popover_avoids_selected_radio_and_card_when_inspect_meta_recording_is_false() -> TestRes {
    use curvebook_ui_egui::egui_shell::ui_kit::active_term_popover_rect;

    let mut app = UiApp::from_session(Session::from_document(seed_term_def_doc()));
    let res_id = SheetId::new("res-cb1311");
    let tg = TwoGroupSpec { method: curvebook_doc::TwoGroupMethod::PairedT, ..TwoGroupSpec::default() };
    let spec = AnalysisSpec::new(res_id.clone(), SheetId::new("ds-tg"), AnalysisKind::TwoGroupComparison(tg)).map_err(|e| e.to_string())?;
    app.canvas_dialogs.active_dialog = ActiveDialog::EditAnalysisParameters { result_sheet_id: res_id };
    app.canvas_dialogs.edit_params = EditAnalysisParametersState {
        draft: Some(spec),
        active_tab: String::from("experimental_design"),
        assume_gaussian: true,
        paired_or_matched: true,
        pending_create: true,
        ..Default::default()
    };

    // Narrow viewport (520x800) forces popover right-side overflow, so `welch_t.info` must avoid
    // the selected `paired_t` radio below it and fall back below the option group even when `meta.recording == false`.
    let vp = Vec2::new(520.0, 800.0);
    let ctx_rec = egui::Context::default();
    curvebook_ui_egui::egui_shell::fonts::install_default_egui_fonts_cached(&ctx_rec);
    let mut time_sec = 0.0_f64;

    let run_with_recording =
        |ctx: &egui::Context, app: &mut UiApp, events: Vec<egui::Event>, recording: bool, time_sec: &mut f64| -> FrameInspectMeta {
            *time_sec += 1.0 / 60.0;
            let raw = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vp)), events, time: Some(*time_sec), ..Default::default() };
            let mut meta = FrameInspectMeta::new();
            meta.set_recording(recording);
            let mut intents = PendingUiIntents::new();
            let mut out = ctx.run_ui(raw, |ui| {
                let mut views = std::mem::take(&mut app.egui_views);
                let _ = render_egui_shell_frame(ui, app, &mut views, &mut meta, &mut intents);
                app.egui_views = views;
            });
            out.textures_delta.clear();
            let _ = intents.commit_if_settled(app, false);
            meta
        };

    // Probe geometry with recording=true first to locate the selected radio and welch_t trigger.
    let mut app_rec = app.clone();
    let mut meta_probe = FrameInspectMeta::new();
    for _ in 0..4 {
        meta_probe = run_with_recording(&ctx_rec, &mut app_rec, Vec::new(), true, &mut time_sec);
    }
    let selected_paired_rect = meta_probe.find_by_widget_id("edit.tg.paired_t").ok_or("missing edit.tg.paired_t")?.unclipped_rect;
    let trigger_pos = meta_probe.find_by_widget_id("edit.tg.welch_t.info").ok_or("missing edit.tg.welch_t.info")?.clipped_rect.center();

    // Run desktop-mode frames with `meta.recording = false`, click the trigger, and verify placement.
    let ctx_desktop = egui::Context::default();
    curvebook_ui_egui::egui_shell::fonts::install_default_egui_fonts_cached(&ctx_desktop);
    let mut t_desk = 0.0_f64;
    for _ in 0..4 {
        let _ = run_with_recording(&ctx_desktop, &mut app, Vec::new(), false, &mut t_desk);
    }
    let click_evs = vec![
        egui::Event::PointerMoved(trigger_pos),
        egui::Event::PointerButton { pos: trigger_pos, button: egui::PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE },
        egui::Event::PointerButton { pos: trigger_pos, button: egui::PointerButton::Primary, pressed: false, modifiers: Modifiers::NONE },
    ];
    let _ = run_with_recording(&ctx_desktop, &mut app, click_evs, false, &mut t_desk);
    let _ = run_with_recording(&ctx_desktop, &mut app, Vec::new(), false, &mut t_desk);
    let pop_rect = active_term_popover_rect(&ctx_desktop).ok_or("expected active popover rect in desktop mode")?;

    // Compare against recording=true placement on the same click.
    let mut t_rec2 = time_sec;
    let click_evs2 = vec![
        egui::Event::PointerMoved(trigger_pos),
        egui::Event::PointerButton { pos: trigger_pos, button: egui::PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE },
        egui::Event::PointerButton { pos: trigger_pos, button: egui::PointerButton::Primary, pressed: false, modifiers: Modifiers::NONE },
    ];
    let _ = run_with_recording(&ctx_rec, &mut app_rec, click_evs2, true, &mut t_rec2);
    let _ = run_with_recording(&ctx_rec, &mut app_rec, Vec::new(), true, &mut t_rec2);
    let expected_rect = active_term_popover_rect(&ctx_rec).ok_or("expected active popover rect in recording mode")?;

    assert!(
        !pop_rect.intersects(selected_paired_rect),
        "CB-1311: popover {pop_rect:?} must not intersect selected paired_t radio {selected_paired_rect:?} when meta.recording=false"
    );
    assert!(
        (pop_rect.min.x - expected_rect.min.x).abs() <= 1.0 && (pop_rect.min.y - expected_rect.min.y).abs() <= 1.0,
        "CB-1311: desktop placement {pop_rect:?} diverged from recording=true placement {expected_rect:?}"
    );
    Ok(())
}

#[test]
fn term_definition_manual_link_dispatches_allowlisted_url_to_opener() -> TestRes {
    let url_stub = Arc::new(StubPlatformUrlOpener::new());
    let mut drv = open_edit_params_driver(
        seed_term_def_doc(),
        "res-manual-link",
        "ds-tg",
        AnalysisKind::TwoGroupComparison(TwoGroupSpec::default()),
        "experimental_design",
        false,
    );
    drv.state_mut().app.set_url_opener(Arc::clone(&url_stub) as Arc<dyn curvebook_ui_egui::PlatformUrlOpener>);
    drv.run_settled();

    // 1. Open popover -> click "Read full guide ↗" inside popover -> exact allowlisted URL dispatched.
    drv.click_widget_id("edit.tg.welch_t.info")?;
    let manual_entry =
        drv.frame_meta().find_by_widget_id(TERM_DEF_MANUAL_LINK_WIDGET_ID).ok_or("expected Read full guide link inside term popover")?;
    assert!(manual_entry.enabled, "Read full guide link must be enabled");
    assert!(manual_entry.label.contains("Read full guide"), "unexpected manual link label: {}", manual_entry.label);
    drv.click_widget_id(TERM_DEF_MANUAL_LINK_WIDGET_ID)?;
    assert!(drv.frame_meta().find_by_widget_id(TERM_DEF_POPOVER_WIDGET_ID).is_none(), "clicking Read full guide must dismiss popover");
    assert_eq!(
        url_stub.captured_urls(),
        vec![ManualTopic::TwoGroupComparison.url().to_owned()],
        "popover manual link must dispatch exact allowlisted ManualTopic URL"
    );

    // 2. Open popover -> drill up to Method Reference -> click "Read full guide ↗" inside Method Reference card.
    drv.click_widget_id("edit.tg.welch_t.info")?;
    drv.click_widget_id(TERM_DEF_METHOD_REF_WIDGET_ID)?;
    assert!(drv.state().views.stats_modals.show_method_reference, "drill-up must open Method Reference panel");
    let card_link =
        drv.frame_meta().find_by_widget_id("edit.method_ref.manual_link").ok_or("expected Read full guide link inside Method Reference")?;
    assert!(card_link.enabled, "Method Reference manual link must be enabled");
    drv.click_widget_id("edit.method_ref.manual_link")?;
    assert_eq!(
        url_stub.captured_urls(),
        vec![ManualTopic::TwoGroupComparison.url().to_owned(), ManualTopic::TwoGroupComparison.url().to_owned()],
        "Method Reference manual link must dispatch exact allowlisted ManualTopic URL"
    );

    // 3. Reopen popover and verify Esc dismisses cleanly.
    drv.click_widget_id("edit.tg.welch_t.info")?;
    assert!(drv.frame_meta().find_by_widget_id(TERM_DEF_POPOVER_WIDGET_ID).is_some(), "popover should reopen");
    drv.press_key("Escape", KeyModifiers::default())?;
    assert!(drv.frame_meta().find_by_widget_id(TERM_DEF_POPOVER_WIDGET_ID).is_none(), "Esc must dismiss popover");
    Ok(())
}

#[test]
fn specialist_modal_and_results_label_popovers_en_de_layout_and_a11y() -> TestRes {
    // Part A: Specialist Contingency setup modal (Piece 2) in en vs de.
    let mut cont_bodies = Vec::new();
    for locale in ["en", "de"] {
        let mut doc = ProjectDocument::new("Contingency Term Help").expect("project");
        let mut ct = ContingencyTable::new(2, 2).expect("2x2");
        ct.row_titles = vec![String::from("Drug"), String::from("Placebo")];
        fill_col_values(&mut ct.data_sets[0], "Improved", &[18.0, 7.0]);
        fill_col_values(&mut ct.data_sets[1], "Unchanged", &[6.0, 17.0]);
        doc.add_data_sheet(DataSheet::new("ds-cont", "2x2 Assay", TableArchetype::Contingency(ct)).unwrap()).unwrap();

        let mut drv = open_edit_params_driver(
            doc,
            "res-cont-help",
            "ds-cont",
            AnalysisKind::Contingency(ContingencySpec::default()),
            "experimental_design",
            false,
        );
        drv.state_mut().app.locale = locale.to_owned();
        drv.set_tokens(Tokens::from_theme_spec(&drv.state().app.theme, locale));
        drv.run_settled();

        assert_trigger_scent_and_a11y(&mut drv, "edit.cont.fisher");
        drv.click_widget_id("edit.cont.fisher.info")?;
        assert_popover_open_non_occluding(&drv, "edit.cont.fisher", "Fisher");
        let body = drv.frame_meta().find_by_widget_id(TERM_DEF_BODY_WIDGET_ID).ok_or("missing contingency popover body")?;
        let manual = drv.frame_meta().find_by_widget_id(TERM_DEF_MANUAL_LINK_WIDGET_ID).ok_or("missing contingency popover manual link")?;
        assert!(body.clipped_rect.is_positive() && manual.clipped_rect.is_positive(), "popover rects must be positive in `{locale}`");
        cont_bodies.push(body.label.clone());
    }
    assert_ne!(cont_bodies[0], cont_bodies[1], "specialist modal definition must localize between en and de");

    // Part B: Results-sheet specialist metric label popover (Piece 3) in en vs de + URL dispatch.
    let mut res_bodies = Vec::new();
    for locale in ["en", "de"] {
        let url_stub = Arc::new(StubPlatformUrlOpener::new());
        let mut session = Session::from_document(seed_term_def_doc());
        let _ = session
            .execute(
                "analysis.run",
                json!({
                    "source_sheet_id": "ds-tg",
                    "kind": serde_json::to_value(AnalysisKind::TwoGroupComparison(TwoGroupSpec::default())).unwrap(),
                }),
            )
            .map_err(|e| e.to_string())?;
        let rs_id = session.document().result_sheets.first().map(|r| r.id.clone()).ok_or("missing result sheet after analysis.run")?;
        let _ = session.execute("sheet.select", json!({ "sheet_id": rs_id.as_str() })).map_err(|e| e.to_string())?;
        let mut drv = make_doc_driver(session.document().clone(), 1280.0, 800.0);
        drv.state_mut().app.locale = locale.to_owned();
        drv.state_mut().app.set_url_opener(Arc::clone(&url_stub) as Arc<dyn curvebook_ui_egui::PlatformUrlOpener>);
        drv.set_tokens(Tokens::from_theme_spec(&drv.state().app.theme, locale));
        drv.run_settled();

        // Find the Hedges' g_s specialist metric row-stub header on the live Results sheet.
        let hedges_entry = drv
            .frame_meta()
            .entries
            .iter()
            .find(|e| e.widget_id.starts_with("result.header.row.") && e.label.starts_with("Hedges' g_s"))
            .cloned()
            .ok_or("expected Hedges' g_s row header on Two-Group Results sheet")?;
        assert_eq!(hedges_entry.role, "rowheader", "Results metric label must preserve rowheader role");
        assert!(drv.frame_meta().find_by_widget_id(TERM_DEF_POPOVER_WIDGET_ID).is_none(), "Results sheet must have no popover at rest");

        drv.click_widget_id(&hedges_entry.widget_id)?;
        let pop = drv.frame_meta().find_by_widget_id(TERM_DEF_POPOVER_WIDGET_ID).ok_or("clicking specialist metric label must open popover")?;
        assert_eq!(pop.z_layer, curvebook_ui_egui::inspect::ZLayer::FloatingOverlay, "workspace Results popover must use FloatingOverlay ZLayer");
        assert!(
            !pop.unclipped_rect.intersects(hedges_entry.unclipped_rect),
            "Results popover {:?} must not occlude metric label {:?}",
            pop.unclipped_rect,
            hedges_entry.unclipped_rect
        );
        let body = drv.frame_meta().find_by_widget_id(TERM_DEF_BODY_WIDGET_ID).ok_or("missing Results popover body")?;
        assert!(
            drv.frame_meta().find_by_widget_id(TERM_DEF_METHOD_REF_WIDGET_ID).is_none(),
            "workspace Results popover must omit modal-only Method Reference link"
        );
        let manual = drv.frame_meta().find_by_widget_id(TERM_DEF_MANUAL_LINK_WIDGET_ID).ok_or("missing Results popover manual link")?;
        assert!(body.clipped_rect.is_positive() && manual.clipped_rect.is_positive(), "Results popover rects must be positive in `{locale}`");
        res_bodies.push(body.label.clone());

        drv.click_widget_id(TERM_DEF_MANUAL_LINK_WIDGET_ID)?;
        assert_eq!(
            url_stub.captured_urls(),
            vec![ManualTopic::InterpretingEffectSizeAndCi.url().to_owned()],
            "Results popover Read full guide must dispatch allowlisted manual URL"
        );
    }
    assert_ne!(res_bodies[0], res_bodies[1], "Results metric definition must localize between en and de");
    Ok(())
}

#[test]
fn wf_results_specialist_metric_click_to_learn_more_five_stage() -> TestRes {
    let mut run = WorkflowRun::start("WF-RESULTS-TERM-HELP");

    // Stage 1 & 2: Create a Column table from empty UiApp and enter two-group data via grid cells.
    let ds_id = run.create_table_via_welcome("welcome.arch.column", "Two-Group Term Help", &[])?;
    let group_a = [10.2_f64, 11.1, 9.8, 10.6, 10.9];
    let group_b = [15.4_f64, 16.8, 14.9, 17.2, 16.1];
    run.enter_column_title(0, "Vehicle")?;
    run.enter_column_title(1, "Treated")?;
    for (r, &v) in group_a.iter().enumerate() {
        run.enter_grid_cell(r, 0, 0, &format!("{v}"))?;
    }
    for (r, &v) in group_b.iter().enumerate() {
        run.enter_grid_cell(r, 1, 0, &format!("{v}"))?;
    }

    // Stage 3: Configure & run Two-Group Comparison through the Analyze menu.
    let rs_id = run.run_analyze_entry("Two-Group", "analyze.entry.stats.two_group")?;

    // Stage 4: Verify against an independent headless Session oracle.
    let mut ref_col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 5).map_err(|e| e.to_string())?;
    fill_col_values(&mut ref_col.data_sets[0], "Vehicle", &group_a);
    fill_col_values(&mut ref_col.data_sets[1], "Treated", &group_b);
    let ref_sheet = DataSheet::new("ref-tg", "Two-Group Term Help", TableArchetype::Column(ref_col)).map_err(|e| e.to_string())?;
    let kind_val = serde_json::to_value(AnalysisKind::TwoGroupComparison(TwoGroupSpec::default())).map_err(|e| e.to_string())?;
    run.verify_reference(
        ReferenceSpec::for_result(rs_id.clone(), move |sess| {
            sess.execute("analysis.run", json!({ "source_sheet_id": "ref-tg", "kind": kind_val })).map(|_| ()).map_err(|e| e.to_string())
        })
        .with_reference_sheet(ref_sheet)?
        .scalar("HedgesG", None, 1e-9, 1e-9)
        .scalar("CohensD", None, 1e-9, 1e-9)
        .scalar("PValue", None, 1e-12, 1e-12),
    )?;

    // Stage 5: Live-edit a data cell and confirm Hedges' g updates reactively.
    run.live_edit(
        LiveEditTarget::sheet_grid_cell(ds_id, 0, 1, 0, "24.0"),
        LiveEditExpectation::scalar_changed(rs_id.clone(), "HedgesG", None, 0.05),
    )?;

    // Click the specialist metric label ("Hedges' g_s (pooled SD)") on the live Results sheet and verify popover + Esc dismiss.
    run.select_sheet(&rs_id)?;
    let hedges_wid = run
        .frame_meta()
        .entries
        .iter()
        .find(|e| e.widget_id.starts_with("result.header.row.") && e.label.starts_with("Hedges' g_s"))
        .map(|e| e.widget_id.clone())
        .ok_or("missing Hedges' g_s row header on live Results sheet")?;
    run.click(&hedges_wid)?;
    let pop = run.frame_meta().find_by_widget_id(TERM_DEF_POPOVER_WIDGET_ID).ok_or("expected open popover after clicking Hedges' g_s")?;
    assert_eq!(pop.z_layer, curvebook_ui_egui::inspect::ZLayer::FloatingOverlay);
    let body = run.frame_meta().find_by_widget_id(TERM_DEF_BODY_WIDGET_ID).ok_or("expected definition body inside popover")?;
    assert!(body.label.trim().len() >= 24, "definition body too short: {}", body.label);
    assert!(run.frame_meta().find_by_widget_id(TERM_DEF_MANUAL_LINK_WIDGET_ID).is_some(), "expected Read full guide link inside popover");

    run.press_egui_key(Key::Escape, Modifiers::NONE)?;
    assert!(run.frame_meta().find_by_widget_id(TERM_DEF_POPOVER_WIDGET_ID).is_none(), "Esc must dismiss Results metric popover");

    run.finish()
}
