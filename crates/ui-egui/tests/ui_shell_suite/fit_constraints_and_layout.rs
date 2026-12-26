#![forbid(unsafe_code)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

//! Regression tests for nonlinear fit constraint visibility, result disclosure,
//! identifiability/SE guidance paths, level-aware CI headers, responsive fit modal height,
//! German i18n, and disabled empty equation-search clear (`F1`, `F3`, `F7`, `F8f`).

use crate::prelude::*;

use curvebook_doc::{ParameterRule, ParameterScope};
use curvebook_ui_egui::dialogs_canvas::AssumptionDiagnosticBanner;

fn seed_4pl_dose_response_doc() -> (ProjectDocument, SheetId) {
    let mut doc = ProjectDocument::new("4PL Dose-Response").expect("project");
    let xy_id = SheetId::try_new("ds-xy-4pl").expect("sheet id");
    let mut xy = XyTable::new(SubcolumnMode::Single, 1, 9).expect("xy");
    xy.x_title = String::from("X");
    xy.data_sets[0].title = String::from("A");
    // Clean 4PL curve: unconstrained Bottom ~ 3.56, Top ~ 98.4, LogEC50 ~ -8.0, HillSlope ~ 1.03.
    let pairs = [(-11.0, 3.4), (-10.0, 4.1), (-9.0, 12.1), (-8.5, 26.8), (-8.0, 50.8), (-7.5, 75.2), (-7.0, 89.6), (-6.0, 97.1), (-5.0, 98.4)];
    for (r, (x, y)) in pairs.into_iter().enumerate() {
        xy.x_cells[r][0] = Cell::number(x);
        xy.data_sets[0].cells[r][0] = Cell::number(y);
    }
    doc.add_data_sheet(DataSheet::new(xy_id.clone(), "XY", TableArchetype::Xy(xy)).unwrap()).unwrap();
    (doc, xy_id)
}

fn assert_disabled_with_reason_and_a11y(driver: &EguiHumanPathDriver<'_, ShellTestState>, widget_id: &str) {
    let entry = driver.frame_meta().find_by_widget_id(widget_id).unwrap_or_else(|| panic!("missing widget `{widget_id}`"));
    assert!(!entry.enabled, "expected `{widget_id}` to be disabled");
    let reason = entry
        .disabled_reason
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| panic!("I5.9: disabled `{widget_id}` must expose non-empty disabled_reason"));
    let tree = driver.accesskit_tree().expect("AccessKit tree enabled");
    let (_, ak_node) =
        tree.nodes.iter().find(|(id, _)| *id == entry.accesskit_id).unwrap_or_else(|| panic!("missing AccessKit node for `{widget_id}`"));
    assert!(ak_node.is_disabled(), "AccessKit node for `{widget_id}` must report disabled");
    assert_eq!(ak_node.description(), Some(reason), "AccessKit description must match disabled_reason for `{widget_id}`");
}

#[test]
fn routine_unconstrained_4pl_has_zero_extra_badges_chips_and_disables_empty_search_clear() {
    let (doc, xy_id) = seed_4pl_dose_response_doc();
    let mut app = UiApp::from_session(Session::from_document(doc));
    let res_id = SheetId::try_new("res-routine-4pl").unwrap();
    let nl = NonlinearFitSpec::new("log_agonist_vs_response_4pl");
    exec(
        &mut app,
        "analysis.run",
        json!({ "sheet_id": res_id.as_str(), "source_sheet_id": xy_id.as_str(), "kind": AnalysisKind::NonlinearRegression(Box::new(nl)) }),
    )
    .expect("run routine 4pl");

    // Result sheet checks: 95% CI header, Output > Advanced paths, zero constraint disclosures, zero diagnostic banner.
    let rs = app.document().result_sheet(&res_id).expect("routine result");
    let ptab = rs.tabs.iter().find(|t| t.id == "nonlinear_parameters").expect("params tab");
    assert!(ptab.column_headers.iter().any(|h| h == "95% Confidence Interval"), "CI header must include 95%: {:?}", ptab.column_headers);
    assert!(ptab.footnotes.iter().any(|f| f.contains("Output \u{203a} Advanced in Parameters")));
    assert!(ptab.footnotes.iter().all(|f| !f.contains("Active constraints:")));
    assert!(AssumptionDiagnosticBanner::from_result_localized(rs, "en").is_none(), "routine 4PL must not raise a diagnostic banner");

    select_sheet_app_synced(&mut app, res_id.as_str()).expect("select res");
    app.nav.inspector_open = true;
    app.egui_views.trailing_collapsed_rail = false;

    let mut driver = make_shell_driver_with_state(ShellTestState::new(app), ViewportMetrics::new(1440.0, 900.0, 1.0), Tokens::default());
    driver.run_settled();
    assert!(
        driver.frame_meta().find_by_widget_id("result.active_constraints_indicator").is_none(),
        "routine unconstrained 4PL must not show active-constraints chip"
    );

    // Open Edit Parameters -> Model tab: zero tab badges, routine banner unchanged, empty Clear button disabled.
    ui_cmd(&mut driver.state_mut().app, "ui.editParams.open", json!({ "sheet_id": res_id.as_str(), "tab": "model" })).expect("open fit modal");
    driver.run_settled();

    for tab_wid in [
        "fit.tab.model",
        "fit.tab.compare",
        "fit.tab.constraints",
        "fit.tab.initial_values",
        "fit.tab.weights_range",
        "fit.tab.weight",
        "fit.tab.output",
    ] {
        let tab = driver.frame_meta().find_by_widget_id(tab_wid).unwrap_or_else(|| panic!("missing `{tab_wid}`"));
        assert!(!tab.label.contains('('), "routine 4PL tab `{tab_wid}` must have zero modified badge, got `{}`", tab.label);
    }
    let banner = driver.frame_meta().find_by_widget_id("edit.resolved_test_banner").expect("banner");
    assert!(!banner.label.contains("constraint"), "routine banner must not mention constraints, got `{}`", banner.label);

    // F8f-part: empty fit.eq.search.clear is disabled with disabled_reason, enables when typing, and disables again after Clear.
    assert_disabled_with_reason_and_a11y(&driver, "fit.eq.search.clear");
    set_textbox(&mut driver, "fit.eq.search", "agonist").expect("type search");
    driver.run_settled();
    let clear_en = driver.frame_meta().find_by_widget_id("fit.eq.search.clear").expect("clear btn");
    assert!(clear_en.enabled, "fit.eq.search.clear must enable when search text is non-empty");
    driver.click_widget_id("fit.eq.search.clear").expect("click clear");
    driver.run_settled();
    assert_disabled_with_reason_and_a11y(&driver, "fit.eq.search.clear");
}

#[test]
fn specialist_constrained_4pl_surfaces_badges_banner_result_disclosure_and_removal_round_trip() {
    let (doc, xy_id) = seed_4pl_dose_response_doc();
    let mut app = UiApp::from_session(Session::from_document(doc));
    let res_id = SheetId::try_new("res-constrained-4pl").unwrap();
    let mut nl = NonlinearFitSpec::new("log_agonist_vs_response_4pl");
    nl.parameter_rules.push(ParameterRule {
        name: String::from("Bottom"),
        scope: ParameterScope::Local,
        initial_override: None,
        lower_bound: Some(5.0),
        upper_bound: None,
    });
    exec(
        &mut app,
        "analysis.run",
        json!({ "sheet_id": res_id.as_str(), "source_sheet_id": xy_id.as_str(), "kind": AnalysisKind::NonlinearRegression(Box::new(nl)) }),
    )
    .expect("run constrained 4pl");

    select_sheet_app_synced(&mut app, res_id.as_str()).expect("select constrained res");
    app.nav.inspector_open = true;
    app.egui_views.trailing_collapsed_rail = false;

    let mut driver = make_shell_driver_with_state(ShellTestState::new(app), ViewportMetrics::new(1440.0, 900.0, 1.0), Tokens::default());
    driver.run_settled();

    // Result sheet disclosure: active-constraint chip + boundary-hit banner (not generic ambiguity).
    let chip = driver.frame_meta().find_by_widget_id("result.active_constraints_indicator").expect("active constraints chip");
    assert!(chip.label.contains("Active constraints: 1") && chip.label.contains("Bottom >= 5"), "unexpected chip label: `{}`", chip.label);
    let rs = driver.state().app.document().result_sheet(&res_id).expect("rs");
    let diag_banner = AssumptionDiagnosticBanner::from_result_localized(rs, "en").expect("boundary banner");
    assert!(
        diag_banner.summary.contains("Constraint boundary reached (Bottom)"),
        "expected boundary-hit warning banner, got `{}`",
        diag_banner.summary
    );
    assert!(!diag_banner.summary.contains("Ambiguous / unbounded fit"));

    // Open Edit Parameters on Model tab: Constraints (1) badge in both UI and AccessKit, plus banner summary.
    ui_cmd(&mut driver.state_mut().app, "ui.editParams.open", json!({ "sheet_id": res_id.as_str(), "tab": "model" })).expect("open model");
    driver.run_settled();
    let con_tab = driver.frame_meta().find_by_widget_id("fit.tab.constraints").expect("constraints tab");
    assert_eq!(con_tab.label, "Constraints (1)", "expected modified-count badge on Constraints tab");
    let ak_tree = driver.accesskit_tree().expect("AccessKit tree");
    let (_, ak_tab_node) = ak_tree.nodes.iter().find(|(id, _)| *id == con_tab.accesskit_id).expect("AccessKit node for Constraints tab");
    let ak_tab_name = accesskit_accessible_name(ak_tab_node);
    assert_eq!(ak_tab_name, Some("Constraints (1)"), "AccessKit tab label must include `(1)` badge");
    let top_banner = driver.frame_meta().find_by_widget_id("edit.resolved_test_banner").expect("top banner");
    assert!(
        top_banner.label.contains("1 constraint") && top_banner.label.contains("Bottom >= 5"),
        "banner must summarize active constraint, got `{}`",
        top_banner.label
    );

    // Switch to Constraints tab: segmented control reads "Free" (not "No constraint"), relational section is unclipped.
    driver.click_widget_id("fit.tab.constraints").expect("click Constraints tab");
    driver.run_settled();
    let free_seg = driver.frame_meta().find_by_widget_id("fit.con.rule.Bottom.local").expect("Bottom local segment");
    assert_eq!(free_seg.label, "Free", "parameter sharing segment must read `Free`, never `No constraint`");
    let rel_add = driver.frame_meta().find_by_widget_id("fit.con.rel.add").expect("Add Relational Constraint button");
    let ok_btn = driver.frame_meta().find_by_widget_id("modal.ok").expect("modal.ok");
    assert!(
        rel_add.clipped_rect.height() >= 22.0 && rel_add.clipped_rect.bottom() < ok_btn.clipped_rect.top(),
        "Relational constraints section must not clip at bottom: rel_add={:?}, ok={:?}",
        rel_add.clipped_rect,
        ok_btn.clipped_rect
    );

    // Removal round-trip: clear Lower Bound (Bottom) and commit OK -> badges, chip, footnote, and banner clear.
    set_textbox(&mut driver, "fit.con.lower.Bottom", "").expect("clear Bottom lower bound");
    driver.run_settled();
    let con_tab_cleared = driver.frame_meta().find_by_widget_id("fit.tab.constraints").expect("constraints tab after clear");
    assert_eq!(con_tab_cleared.label, "Constraints", "badge must disappear immediately after clearing bound");
    let banner_cleared = driver.frame_meta().find_by_widget_id("edit.resolved_test_banner").expect("banner after clear");
    assert!(!banner_cleared.label.contains("constraint"), "banner must return to routine text after clearing: `{}`", banner_cleared.label);

    driver.click_widget_id("modal.ok").expect("commit OK");
    driver.run_settled();
    assert!(
        driver.frame_meta().find_by_widget_id("result.active_constraints_indicator").is_none(),
        "active-constraints chip must clear after removing constraint"
    );
    let rs_after = driver.state().app.document().result_sheet(&res_id).expect("rs after");
    assert!(AssumptionDiagnosticBanner::from_result_localized(rs_after, "en").is_none(), "boundary banner must clear after removing constraint");
}

#[test]
fn fit_modal_clamps_height_at_1440x600_and_640x420_with_german_i18n_and_trailing_footer() {
    let make_de_app = || {
        let (doc, xy_id) = seed_4pl_dose_response_doc();
        let mut app = UiApp::from_session(Session::from_document(doc));
        let res_id = SheetId::try_new("res-de-4pl").unwrap();
        let mut nl = NonlinearFitSpec::new("log_agonist_vs_response_4pl");
        nl.parameter_rules.push(ParameterRule {
            name: String::from("Bottom"),
            scope: ParameterScope::Local,
            initial_override: None,
            lower_bound: Some(5.0),
            upper_bound: None,
        });
        exec(
            &mut app,
            "analysis.run",
            json!({ "sheet_id": res_id.as_str(), "source_sheet_id": xy_id.as_str(), "kind": AnalysisKind::NonlinearRegression(Box::new(nl)) }),
        )
        .expect("run constrained 4pl");
        select_sheet_app_synced(&mut app, res_id.as_str()).expect("select");
        ui_cmd(&mut app, "ui.locale.set", json!({ "locale": "de" })).expect("set de");
        ui_cmd(&mut app, "ui.editParams.open", json!({ "sheet_id": res_id.as_str(), "tab": "model" })).expect("open fit modal");
        app
    };
    let de_tokens = Tokens { locale: "de", ..Tokens::default() };

    // 1. 1440x600 German: modal stays strictly inside viewport (no top-edge clipping) and uses localized strings.
    let mut drv_600 = make_shell_driver_with_state(ShellTestState::new(make_de_app()), ViewportMetrics::new(1440.0, 600.0, 1.0), de_tokens);
    drv_600.run_settled();
    let dlg_600 = drv_600.frame_meta().find_by_widget_id("dialog.nonlinear_fit").expect("fit modal 1440x600");
    assert!(dlg_600.unclipped_rect.top() >= 4.0, "1440x600 modal clipped at top edge: {:?}", dlg_600.unclipped_rect);
    assert!(dlg_600.unclipped_rect.bottom() <= 596.0, "1440x600 modal clipped at bottom edge: {:?}", dlg_600.unclipped_rect);
    assert!(dlg_600.unclipped_rect.height() <= 576.0, "1440x600 modal height exceeded clamped cap: {}", dlg_600.unclipped_rect.height());

    // German i18n checks on Model tab:
    let builtin_de = drv_600.frame_meta().find_by_widget_id("fit.eq.mode.builtin").expect("builtin toggle");
    assert!(builtin_de.label.starts_with("Integrierte Bibliothek ("), "expected German Built-in Library, got `{}`", builtin_de.label);
    let clear_de = drv_600.frame_meta().find_by_widget_id("fit.eq.search.clear").expect("clear btn de");
    assert_eq!(clear_de.label, "Leeren");
    assert_disabled_with_reason_and_a11y(&drv_600, "fit.eq.search.clear");
    let cat_de = drv_600.frame_meta().find_by_widget_id("fit.eq.category_filter").expect("category filter de");
    assert_eq!(cat_de.label, "Alle Kategorien");
    let con_tab_de = drv_600.frame_meta().find_by_widget_id("fit.tab.constraints").expect("constraints tab de");
    assert_eq!(con_tab_de.label, "Parameterbeschränkungen (1)");

    // 2. 640x420 German: search input & equation list visible and usable, footer buttons trailing-aligned (I5.1).
    let mut drv_420 = make_shell_driver_with_state(ShellTestState::new(make_de_app()), ViewportMetrics::new(640.0, 420.0, 1.0), de_tokens);
    drv_420.run_settled();
    let dlg_420 = drv_420.frame_meta().find_by_widget_id("dialog.nonlinear_fit").expect("fit modal 640x420");
    assert!(dlg_420.unclipped_rect.top() >= 4.0, "640x420 modal clipped at top edge: {:?}", dlg_420.unclipped_rect);
    assert!(dlg_420.unclipped_rect.bottom() <= 416.0, "640x420 modal clipped at bottom edge: {:?}", dlg_420.unclipped_rect);

    let search_420 = drv_420.frame_meta().find_by_widget_id("fit.eq.search").expect("search box visible at 640x420");
    let cancel_420 = drv_420.frame_meta().find_by_widget_id("modal.cancel").expect("cancel button 640x420");
    let apply_420 = drv_420.frame_meta().find_by_widget_id("modal.apply").expect("apply button 640x420");
    let ok_420 = drv_420.frame_meta().find_by_widget_id("modal.ok").expect("ok button 640x420");
    assert!(
        search_420.clipped_rect.height() >= 22.0 && search_420.clipped_rect.bottom() < ok_420.clipped_rect.top(),
        "640x420 search input must be unclipped above footer: search={:?}, ok={:?}",
        search_420.clipped_rect,
        ok_420.clipped_rect
    );
    let visible_eq_items = drv_420
        .frame_meta()
        .entries
        .iter()
        .filter(|e| e.widget_id.starts_with("fit.eq.item.") && e.clipped_rect.height() >= 16.0 && e.clipped_rect.bottom() < ok_420.clipped_rect.top())
        .count();
    assert!(visible_eq_items >= 2, "640x420 must keep at least 2 equation list items visible above footer, got {visible_eq_items}");

    // I5.1 trailing-aligned footer order: Cancel < Apply < OK, and OK aligned near trailing edge of modal.
    assert!(cancel_420.clipped_rect.right() <= apply_420.clipped_rect.left() + 1.0, "I5.1 order Cancel -> Apply violated");
    assert!(apply_420.clipped_rect.right() <= ok_420.clipped_rect.left() + 1.0, "I5.1 order Apply -> OK violated");
    assert!(
        (dlg_420.unclipped_rect.right() - ok_420.clipped_rect.right()).abs() <= 32.0,
        "I5.1: OK button must be trailing-aligned at 640x420 (modal_right={}, ok_right={})",
        dlg_420.unclipped_rect.right(),
        ok_420.clipped_rect.right()
    );
}
