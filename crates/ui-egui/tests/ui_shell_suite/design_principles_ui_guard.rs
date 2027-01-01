#![forbid(unsafe_code)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! UI design-principles guard for `v0.5.0..HEAD` surfaces (`I4.1`, `I5.9`, `Pitfall #13`, `#16`, `#17`, `#34`).
//!
//! Enforces:
//! 1. **Frozen-sheet write guard (`Pitfall #34`, `#13`):** `check_formula_overwrite_target` refuses
//!    frozen `MultipleVariables` sheets.
//! 2. **Provenance advisory button hygiene (`Pitfall #16`, `#13`, `I5.9`):** The Dismiss control
//!    on result provenance advisories is registered in `FrameInspectMeta` (never a raw unregistered
//!    `small_button`) and disabled with a `disabled_reason` while a modal is active.
//! 3. **Locale-consistent numeric hints (`Pitfall #17`):** `confidence_control` formats its custom
//!    range hint using the active locale's decimal separator (`0,01–99,99` under German locale).

use crate::prelude::*;
use curvebook_doc::{Cell, ColumnDesignHint, ColumnTable, DataSheet, MultipleVariablesTable, ProjectDocument, SheetId, TableArchetype, VariableRole};
use curvebook_ui_egui::egui_shell::driver::extract_rendered_text_runs;
use curvebook_ui_egui::egui_shell::trailing_studio::check_formula_overwrite_target;

fn mv_app_with_entered_data(frozen: bool) -> UiApp {
    let mut doc = ProjectDocument::new("DP UI Guard").unwrap();
    let mut mv = MultipleVariablesTable::new(2, 4).unwrap();
    mv.variables[0].title = String::from("Group");
    mv.variables[0].role = VariableRole::Categorical;
    mv.variables[1].title = String::from("Value");
    mv.variables[1].role = VariableRole::Continuous;
    for r in 0..4 {
        mv.variables[0].cells[r] = Cell::text(if r < 2 { "A" } else { "B" });
        mv.variables[1].cells[r] = Cell::number((r + 1) as f64 * 10.0);
    }
    let mut ds = DataSheet::new(SheetId::new("mv-dp"), "MV Data", TableArchetype::MultipleVariables(mv)).unwrap();
    ds.frozen = frozen;
    doc.add_data_sheet(ds).unwrap();
    let mut app = UiApp::from_session(Session::from_document(doc));
    app.execute_command("sheet.select", json!({ "sheet_id": "mv-dp" })).unwrap();
    app.nav.welcome.open = false;
    app.nav.inspector_open = true;
    app
}

#[test]
fn dp_ui_guard_formula_overwrite_confirm_respects_frozen_sheet() {
    let app_frozen = mv_app_with_entered_data(true);
    let target = check_formula_overwrite_target(app_frozen.document(), &SheetId::new("mv-dp"), Some(1), None, "Value * 2", false);
    assert!(target.is_none(), "check_formula_overwrite_target must return None on a frozen sheet (Pitfall #34), got {target:?}");
}

#[test]
fn dp_ui_guard_results_provenance_dismiss_is_registered_and_modal_gated() {
    let mut doc = ProjectDocument::new("Prov Guard").unwrap();
    let mut col = ColumnTable::new(ColumnDesignHint::default(), 2, 4).unwrap();
    for r in 0..4 {
        col.data_sets[0].cells[r][0] = Cell::number((r + 1) as f64);
        col.data_sets[1].cells[r][0] = Cell::number((r + 5) as f64);
    }
    doc.add_data_sheet(DataSheet::new(SheetId::new("c1"), "C1", TableArchetype::Column(col)).unwrap()).unwrap();
    let mut session = Session::from_document(doc);
    session
        .execute("stats.run", json!({ "sheet_id": "t-leg", "source_sheet_id": "c1", "kind": "unpaired_t", "selected_data_sets": [0, 1] }))
        .unwrap();
    // Clear producer_revision (legacy file with unknown build) so provenance advisories render.
    let mut doc2 = session.document().clone();
    let rs_id = doc2.result_sheets[0].id.as_str().to_owned();
    doc2.result_sheets[0].producer_revision = None;
    let mut app = UiApp::from_session(Session::from_document(doc2));
    app.execute_command("sheet.select", json!({ "sheet_id": rs_id })).unwrap();
    let doc_snap = app.document().clone();
    app.canvas_dialogs.on_sheet_selected(&doc_snap, &SheetId::new(&rs_id));
    app.nav.welcome.open = false;
    app.egui_views.launcher_open = false;
    app.nav.inspector_open = true;
    app.egui_views.trailing_collapsed_rail = false;
    app.sync_views();
    // Activate a modal so Trailing Studio controls must be disabled with a disabled_reason.
    app.canvas_dialogs.active_dialog = ActiveDialog::About;

    let tokens = Tokens::from_theme_spec(&app.theme, &app.locale);
    let mut driver = make_shell_driver_with_state(
        ShellTestState::new(app).with_commit_all().with_merge_passes(),
        ViewportMetrics::new(1440.0, 2400.0, 1.0),
        tokens,
    );
    driver.run_settled();

    let has_advisory = driver.frame_meta().entries.iter().any(|e| e.widget_id.starts_with("inspector.results.provenance_advisory."));
    assert!(has_advisory, "expected at least one provenance advisory to render for v0.4.0 producer_revision");

    let dismiss_entry = driver.frame_meta().entries.iter().find(|e| e.widget_id == "inspector.results.provenance_dismiss.0");
    let Some(entry) = dismiss_entry else {
        panic!("Pitfall #16 / I5.9 violation: provenance advisory Dismiss button is not registered in FrameInspectMeta");
    };
    assert!(
        !entry.enabled && entry.disabled_reason.is_some(),
        "I5.9 violation: provenance advisory Dismiss button must be disabled with disabled_reason while a modal is active (got enabled={}, disabled_reason={:?})",
        entry.enabled,
        entry.disabled_reason
    );
}

#[test]
fn dp_ui_guard_confidence_control_hint_uses_locale_decimal_separator() {
    let mut doc = ProjectDocument::new("Conf Locale").unwrap();
    let mut col = ColumnTable::new(ColumnDesignHint::default(), 2, 4).unwrap();
    for r in 0..4 {
        col.data_sets[0].cells[r][0] = Cell::number((r + 1) as f64);
        col.data_sets[1].cells[r][0] = Cell::number((r + 5) as f64);
    }
    doc.add_data_sheet(DataSheet::new(SheetId::new("c1"), "C1", TableArchetype::Column(col)).unwrap()).unwrap();
    let mut session = Session::from_document(doc);
    session
        .execute("stats.run", json!({ "sheet_id": "t-leg", "source_sheet_id": "c1", "kind": "unpaired_t", "selected_data_sets": [0, 1] }))
        .unwrap();
    let rs_id = session.document().result_sheets[0].id.as_str().to_owned();

    let mut app = UiApp::from_session(session);
    app.nav.welcome.open = false;
    app.locale = String::from("de");
    app.locale_preset = LocalePreset::for_locale("de");
    app.execute_command("sheet.select", json!({ "sheet_id": rs_id })).unwrap();
    app.sync_views();
    ui_cmd(&mut app, "ui.editParams.open", json!({ "result_sheet_id": rs_id })).unwrap();

    let tokens = Tokens::from_theme_spec(&app.theme, &app.locale);
    let mut driver = make_shell_driver_with_state(
        ShellTestState::new(app).with_commit_all().with_merge_passes(),
        ViewportMetrics::new(1280.0, 900.0, 1.0),
        tokens,
    );
    driver.run_settled();
    driver.click_widget_id("edit.tab.options").unwrap();
    driver.run_settled();

    assert_eq!(driver.frame_meta().find_by_widget_id("edit.conf.input").map(|n| n.role.as_str()), Some("textbox"));
    // Clear the textbox so egui renders its hint_text.
    driver.click_widget_id("edit.conf.input").unwrap();
    driver.press_key("a", KeyModifiers { ctrl: true, ..Default::default() }).unwrap();
    driver.press_key("Backspace", KeyModifiers::default()).unwrap();
    driver.run_settled();

    let rendered_texts = extract_rendered_text_runs(driver.clipped_shapes());
    let has_dot_hint = rendered_texts.iter().any(|t| t.full_text.contains("0.01\u{2013}99.99"));
    let has_comma_hint = rendered_texts.iter().any(|t| t.full_text.contains("0,01\u{2013}99,99"));
    assert!(
        !has_dot_hint && has_comma_hint,
        "Pitfall #17 violation: ConfidenceLevelControl must render comma-decimal hint '0,01–99,99' under German locale (has_dot_hint={has_dot_hint}, has_comma_hint={has_comma_hint})"
    );
}

#[test]
fn dp_ui_guard_study_design_controls_carry_disabled_reason_under_modal() {
    let mut app = mv_app_with_entered_data(false);
    app.egui_views.launcher_open = false;
    app.egui_views.trailing_collapsed_rail = false;
    app.sync_views();

    let tokens = Tokens::from_theme_spec(&app.theme, &app.locale);
    let mut driver = make_shell_driver_with_state(
        ShellTestState::new(app).with_commit_all().with_merge_passes(),
        ViewportMetrics::new(1440.0, 2400.0, 1.0),
        tokens,
    );
    driver.run_settled();
    driver.click_widget_id("inspector.study_design.toggle").unwrap();
    driver.run_settled();

    // Activate a modal on the unfrozen sheet: all Study Design dropdowns & textboxes must carry disabled_reason (I5.9).
    driver.state_mut().app.canvas_dialogs.active_dialog = ActiveDialog::About;
    driver.run_settled();

    for wid in ["inspector.study_design.allocation", "inspector.study_design.quantity_label", "inspector.study_design.units"] {
        let entry = driver.frame_meta().find_by_widget_id(wid).unwrap_or_else(|| panic!("expected `{wid}` in FrameInspectMeta"));
        assert!(
            !entry.enabled && entry.disabled_reason.is_some(),
            "I5.9 violation: `{wid}` must be disabled with disabled_reason while a modal is active (enabled={}, disabled_reason={:?})",
            entry.enabled,
            entry.disabled_reason
        );
    }
}
