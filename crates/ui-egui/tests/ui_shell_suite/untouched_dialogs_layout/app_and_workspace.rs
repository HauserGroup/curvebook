//! Untouched-dialog invariance guards for App, Preferences, Sheet, Table, Info, Print & Export dialogs:
//! - `Preferences` (all 4 tabs: General, Appearance, Language, Keyboard Shortcuts; OK + Cancel; non-default prefs)
//! - `ManageVariables` (non-default titles/units, locked roles, level orders, ref levels; all filters, columns & compact detail tabs; OK + Cancel)
//! - `ShellActionModal::DecimalFormat` (DataTable uniform & mixed per-column decimals; ResultSheet sig_digits & custom PValueFormat)
//! - `ShellActionModal::RenameSheet`, `ReorderSheets` (visiting all 5 sections), `RecodeLevels`
//! - `ChangeDataAnalyzed` (2 compatible tables, untouched confirm!)
//! - `ExportFigure` (saved non-default export settings round-trip + More Options disclosure, both locales)
//! - `ExportPptx`, `ExportDocx`, `CsvExportOptions`, `Print` (document & settings untouched)
//! - `InfoSheet` Metadata & Hooks inspector + `TableSelection` / `MvFormula` inspectors
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use super::{
    NUMERIC_TEST_LOCALES, assert_zero_failures, check_json_identical, check_no_intent_error, click_modal_action, make_guard_driver,
    make_guard_driver_at, set_app_locale, try_click_modal_widget,
};
use crate::prelude::*;
use curvebook_doc::{InfoConstant, LevelOrderKind, LevelOrderSpec, PValueFormat, PartsOfWholeTable, SurvivalTable, VariableSource};
use curvebook_palette::CanvasPreviewFilter;
use curvebook_render::TiffCompression;
use curvebook_ui_egui::dialogs_canvas::{ExportFigureFormat, ExportFigureState};
use curvebook_ui_egui::workspace_nav::NavigatorNestingMode;

fn prefs_snapshot_json(app: &UiApp) -> Value {
    let custom_binding = app.shortcuts.active_combo("project.save").map(str::to_owned);
    json!({
        "locale": app.locale,
        "theme_mode": format!("{:?}", app.theme.mode),
        "ui_scale": (f64::from(app.theme.ui_scale) * 10_000.0).round() / 10_000.0,
        "nesting_mode": format!("{:?}", app.nav.nesting_mode),
        "preview_filter": format!("{:?}", app.preview_filter),
        "compact_toolbar": app.compact_toolbar,
        "alt_selects_menu_bar": app.alt_selects_menu_bar,
        "save_shortcut": custom_binding,
    })
}

#[test]
fn preferences_modal_visiting_all_tabs_preserves_settings() {
    let cases = [
        (
            "dark_de_scale125_nested_deut",
            "de",
            UiThemeMode::Dark,
            1.25_f32,
            NavigatorNestingMode::NestedResultsUnderData,
            CanvasPreviewFilter::Deuteranopia,
            true,
            true,
        ),
        (
            "hc_en_scale115_sep_gray",
            "en",
            UiThemeMode::HighContrast,
            1.15_f32,
            NavigatorNestingMode::SeparateFolders,
            CanvasPreviewFilter::GrayscalePrint,
            true,
            false,
        ),
        (
            "light_fr_scale085_nested_prot",
            "fr",
            UiThemeMode::Light,
            0.85_f32,
            NavigatorNestingMode::NestedResultsUnderData,
            CanvasPreviewFilter::Protanopia,
            false,
            true,
        ),
    ];
    let tabs = [
        "edit.tab.prefs.general",
        "edit.tab.prefs.appearance",
        "edit.tab.prefs.language",
        "edit.tab.prefs.keyboard_shortcuts",
        "edit.tab.prefs.general",
    ];

    let mut failures = Vec::new();
    for (name, locale, mode, scale, nesting, filter, compact, alt_menu) in cases {
        let mut base = UiApp::new();
        base.set_locale(locale);
        base.theme.mode = mode;
        base.theme.ui_scale = scale;
        base.nav.nesting_mode = nesting;
        base.preview_filter = filter;
        base.compact_toolbar = compact;
        base.alt_selects_menu_bar = alt_menu;
        let _ = base.shortcuts.set_shortcut("project.save", "Ctrl+Shift+Y");
        base.sync_views();

        let before = prefs_snapshot_json(&base);

        for action in ["modal.ok", "modal.cancel"] {
            let mut app = base.clone();
            if let Err(e) = ui_cmd(&mut app, "app.preferences", json!({})) {
                failures.push(format!("Preferences[{name}] open: {e}"));
                continue;
            }
            app.sync_views();
            let mut driver = make_guard_driver(app);
            driver.run_settled();

            for tab_wid in tabs {
                if let Err(e) = try_click_modal_widget(&mut driver, tab_wid) {
                    failures.push(format!("Preferences[{name}] tab `{tab_wid}`: {e}"));
                }
            }

            let lbl = format!("Preferences {action} [{name}]");
            if let Err(e) = click_modal_action(&mut driver, action, &lbl) {
                failures.push(e);
            } else {
                let after = prefs_snapshot_json(&driver.state().app);
                if let Err(e) = check_json_identical(&lbl, &before, &after) {
                    failures.push(e);
                }
            }
        }
    }

    assert_zero_failures("preferences_modal_untouched", &failures);
}

#[test]
fn manage_variables_modal_visiting_all_tabs_and_columns_preserves_table() {
    let mut doc = ProjectDocument::new("Manage Variables Guard").unwrap();
    let mut mv = MultipleVariablesTable::new(5, 6).unwrap();

    mv.variables[0].title = String::from("Treatment Arm (group)");
    mv.variables[0].role = VariableRole::Categorical;
    mv.variables[0].role_inferred = false;
    mv.variables[0].level_order =
        LevelOrderSpec { order: LevelOrderKind::Explicit(vec![String::from("High"), String::from("Low"), String::from("Ctrl")]), reversed: true };

    mv.variables[1].title = String::from("Dose  (mg/kg)");
    mv.variables[1].role = VariableRole::Continuous;
    mv.variables[1].role_inferred = false;

    mv.variables[2].title = String::from("BlankUnit ()");
    mv.variables[2].role = VariableRole::Categorical;
    mv.variables[2].role_inferred = false;
    mv.variables[2].level_order = LevelOrderSpec { order: LevelOrderKind::FrequencyDescending, reversed: false };

    mv.variables[3].title = String::from("Subject ID");
    mv.variables[3].role = VariableRole::Label;
    mv.variables[3].role_inferred = false;

    mv.variables[4].title = String::from("LogDose");
    mv.variables[4].role = VariableRole::Calculated;
    mv.variables[4].role_inferred = false;
    mv.variables[4].source = VariableSource::Calculated { formula: String::from("log10(Dose)") };

    for r in 0..6 {
        mv.variables[0].cells[r] = Cell::text(match r % 3 {
            0 => "Ctrl",
            1 => "Low",
            _ => "High",
        });
        mv.variables[1].cells[r] = if r == 5 { Cell::empty() } else { Cell::number(1.25 * (r + 1) as f64) };
        mv.variables[2].cells[r] = Cell::text(if r < 4 { "BatchA" } else { "BatchB" });
        mv.variables[3].cells[r] = Cell::text(format!("Subj-{r}"));
        mv.variables[4].cells[r] = Cell::number((r + 1) as f64);
    }
    let sid = SheetId::new("mv-1");
    doc.add_data_sheet(DataSheet::new(sid.clone(), "MV Study", TableArchetype::MultipleVariables(mv)).unwrap()).unwrap();
    doc.active_sheet_id = Some(sid.clone());

    let before = serde_json::to_value(doc.data_sheet(&sid).unwrap()).unwrap();
    let mut failures = Vec::new();

    // Test both wide layout (1440x900) and compact layout (500x460, where detail tabs `levels`/`recode` appear).
    for (vp_name, w, h, locale) in [("wide_en", 1440.0, 900.0, "en"), ("compact_de", 500.0, 460.0, "de")] {
        for action in ["modal.ok", "modal.cancel"] {
            let mut app = UiApp::from_session(Session::from_document(doc.clone()));
            set_app_locale(&mut app, locale);
            let ds_snap = app.document().data_sheet(&sid).unwrap().clone();
            app.grid.variables_dialog.open_for_column(&ds_snap, 0);
            app.egui_views.manage_vars_modal.target_sheet_id = Some(sid.clone());
            app.sync_views();

            let mut driver = make_guard_driver_at(app, w, h);
            driver.run_settled();

            // Visit every filter chip, then back to All.
            for flt in ["cat", "num", "calc", "lbl", "all"] {
                let wid = format!("mv_formula.vars.filter.{flt}");
                if !matches!(try_click_modal_widget(&mut driver, &wid), Ok(true)) {
                    failures.push(format!("ManageVariables[{vp_name}] filter `{wid}` missing or disabled"));
                }
            }
            // Visit every variable column.
            for col in 0..5 {
                let wid = format!("mv_formula.vars.col.{col}");
                if !matches!(try_click_modal_widget(&mut driver, &wid), Ok(true)) {
                    failures.push(format!("ManageVariables[{vp_name}] column `{wid}` missing or disabled"));
                }
            }
            // Visit compact detail tabs when on compact viewport (`h < 500`).
            if h < 500.0 {
                for dtab in ["mv_formula.vars.detail_tab.recode", "mv_formula.vars.detail_tab.levels"] {
                    if !matches!(try_click_modal_widget(&mut driver, dtab), Ok(true)) {
                        failures.push(format!("ManageVariables[{vp_name}] compact tab `{dtab}` missing or disabled"));
                    }
                }
            }

            let lbl = format!("ManageVariables {action} [{vp_name}]");
            if let Err(e) = click_modal_action(&mut driver, action, &lbl) {
                failures.push(e);
            } else {
                let after = serde_json::to_value(driver.state().app.document().data_sheet(&sid).unwrap()).unwrap();
                if let Err(e) = check_json_identical(&lbl, &before, &after) {
                    failures.push(e);
                }
            }
        }
    }

    assert_zero_failures("manage_variables_modal_untouched", &failures);
}

#[test]
fn decimal_format_modal_preserves_uniform_and_mixed_decimals_and_results() {
    let mut doc = ProjectDocument::new("Decimal Format Guard").unwrap();

    // 1. XY table with MIXED per-column display decimals (X=1, Col0=2, Col1=5, Col2=None)
    let mut xy_mixed = XyTable::new(SubcolumnMode::Single, 3, 3).unwrap();
    xy_mixed.x_display_decimals = Some(1);
    xy_mixed.data_sets[0].display_decimals = Some(2);
    xy_mixed.data_sets[1].display_decimals = Some(5);
    xy_mixed.data_sets[2].display_decimals = None;
    for r in 0..3 {
        xy_mixed.x_cells[r][0] = Cell::number(r as f64 + 1.0);
        for (c, ds) in xy_mixed.data_sets.iter_mut().enumerate() {
            ds.cells[r][0] = Cell::number(2.75391 + (c as f64));
        }
    }
    doc.add_data_sheet(DataSheet::new("ds-xy-mixed", "XY Mixed Decimals", TableArchetype::Xy(xy_mixed)).unwrap()).unwrap();

    // 2. Column table with UNIFORM non-default display decimals (all Some(4))
    let mut col_unif = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 3).unwrap();
    col_unif.data_sets[0].display_decimals = Some(4);
    col_unif.data_sets[1].display_decimals = Some(4);
    fill_col_values(&mut col_unif.data_sets[0], "A", &[1.2345, 2.3456, 3.4567]);
    fill_col_values(&mut col_unif.data_sets[1], "B", &[4.5678, 5.6789, 6.7891]);
    doc.add_data_sheet(DataSheet::new("ds-col-unif", "Col Uniform Decimals", TableArchetype::Column(col_unif)).unwrap()).unwrap();

    // 3. Column table with MIXED per-column display decimals (Col0=Some(3), Col1=Some(6))
    let mut col_mixed = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 3).unwrap();
    col_mixed.data_sets[0].display_decimals = Some(3);
    col_mixed.data_sets[1].display_decimals = Some(6);
    fill_col_values(&mut col_mixed.data_sets[0], "Ctrl", &[1.1, 2.2, 3.3]);
    fill_col_values(&mut col_mixed.data_sets[1], "Tx", &[4.4, 5.5, 6.6]);
    doc.add_data_sheet(DataSheet::new("ds-col-mixed", "Col Mixed Decimals", TableArchetype::Column(col_mixed)).unwrap()).unwrap();

    // 3b. MultipleVariables table with MIXED per-column display decimals (Var0=Some(1), Var1=Some(4))
    let mut mv_mixed = MultipleVariablesTable::new(2, 3).unwrap();
    mv_mixed.variables[0].display_decimals = Some(1);
    mv_mixed.variables[1].display_decimals = Some(4);
    for r in 0..3 {
        mv_mixed.variables[0].cells[r] = Cell::number(1.25 + (r as f64));
        mv_mixed.variables[1].cells[r] = Cell::number(2.6185 + (r as f64));
    }
    doc.add_data_sheet(DataSheet::new("ds-mv-mixed", "MV Mixed Decimals", TableArchetype::MultipleVariables(mv_mixed)).unwrap()).unwrap();

    // 3c. Grouped, Contingency, PartsOfWhole, and Survival tables with MIXED per-column display decimals
    let mut grp_mixed = GroupedTable::new(SubcolumnMode::RawReplicates(2), 2, 2).unwrap();
    grp_mixed.data_sets[0].display_decimals = Some(2);
    grp_mixed.data_sets[1].display_decimals = Some(5);
    doc.add_data_sheet(DataSheet::new("ds-grp-mixed", "Grouped Mixed", TableArchetype::Grouped(grp_mixed)).unwrap()).unwrap();

    let mut cont_mixed = ContingencyTable::new(2, 2).unwrap();
    cont_mixed.data_sets[0].display_decimals = Some(0);
    cont_mixed.data_sets[1].display_decimals = Some(3);
    doc.add_data_sheet(DataSheet::new("ds-cont-mixed", "Contingency Mixed", TableArchetype::Contingency(cont_mixed)).unwrap()).unwrap();

    let mut parts_mixed = PartsOfWholeTable::new(2, 3).unwrap();
    parts_mixed.data_sets[0].display_decimals = Some(1);
    parts_mixed.data_sets[1].display_decimals = None;
    doc.add_data_sheet(DataSheet::new("ds-parts-mixed", "Parts Mixed", TableArchetype::PartsOfWhole(parts_mixed)).unwrap()).unwrap();

    let mut surv_mixed = SurvivalTable::new(2, 3).unwrap();
    surv_mixed.cohorts[0].display_decimals = Some(4);
    surv_mixed.cohorts[1].display_decimals = Some(1);
    doc.add_data_sheet(DataSheet::new("ds-surv-mixed", "Survival Mixed", TableArchetype::Survival(surv_mixed)).unwrap()).unwrap();

    // 4. ResultSheet (NonlinearRegression with custom sig_digits=6 and PValueFormat::Custom with threshold=Some(0.005))
    // Use real `analysis.run` via Session so sheets are genuinely computed & up-to-date before opening DecimalFormat.
    let mut xy_fit = XyTable::new(SubcolumnMode::Single, 1, 6).unwrap();
    for (r, (x, y)) in [(-9.0, 5.0), (-8.0, 14.0), (-7.0, 48.0), (-6.0, 82.0), (-5.0, 95.0), (-4.0, 99.0)].into_iter().enumerate() {
        xy_fit.x_cells[r][0] = Cell::number(x);
        xy_fit.data_sets[0].cells[r][0] = Cell::number(y);
    }
    doc.add_data_sheet(DataSheet::new("ds-xy-fit", "Dose Response", TableArchetype::Xy(xy_fit)).unwrap()).unwrap();

    let mut nl = NonlinearFitSpec::new("log_agonist_vs_response_4pl");
    nl.output_significant_digits = Some(6);
    let mut rs_nl = make_result_sheet("res-nl", "ds-xy-fit", Some("NL Fit"), AnalysisKind::NonlinearRegression(Box::new(nl))).unwrap();
    rs_nl.analysis.p_value_format = PValueFormat::new_custom(3, Some(0.005));
    doc.add_result_sheet(rs_nl).unwrap();

    // 5. ResultSheet (DescriptiveStats with sig_digits=5 and PValueFormat::Nejm)
    let desc = DescriptiveSpec { significant_digits: Some(5), ..DescriptiveSpec::default() };
    let mut rs_desc = make_result_sheet("res-desc", "ds-col-unif", Some("Desc"), AnalysisKind::DescriptiveStats(desc)).unwrap();
    rs_desc.analysis.p_value_format = PValueFormat::Nejm;
    doc.add_result_sheet(rs_desc).unwrap();

    // Precompute results once so opening & confirming DecimalFormat unchanged cannot differ merely from initial uncomputed state.
    let mut seeded_session = Session::from_document(doc);
    let _ = seeded_session.execute("project.recalculate", json!({})).expect("recalculate seeded analyses");
    let doc = seeded_session.document().clone();

    let mut failures = Vec::new();

    // Test DataTable decimal format cases (all 7 DataTable archetypes supporting DecimalFormat)
    for (sid_str, name) in [
        ("ds-xy-mixed", "xy_mixed_per_col_decimals"),
        ("ds-col-unif", "col_uniform_decimals"),
        ("ds-col-mixed", "col_mixed_per_col_decimals"),
        ("ds-mv-mixed", "mv_mixed_per_col_decimals"),
        ("ds-grp-mixed", "grouped_mixed_per_col_decimals"),
        ("ds-cont-mixed", "contingency_mixed_per_col_decimals"),
        ("ds-parts-mixed", "parts_mixed_per_col_decimals"),
        ("ds-surv-mixed", "survival_mixed_per_col_decimals"),
    ] {
        let sid = SheetId::new(sid_str);
        let before = serde_json::to_value(doc.data_sheet(&sid).unwrap()).unwrap();
        let mut app = UiApp::from_session(Session::from_document(doc.clone()));
        let _ = select_sheet_app_synced(&mut app, sid_str);
        if let Err(e) = ui_cmd(&mut app, "ui.table.decimalFormat.open", json!({ "sheet_id": sid_str })) {
            failures.push(format!("DecimalFormat[{name}] open: {e}"));
            continue;
        }
        app.sync_views();
        let mut driver = make_guard_driver(app);
        driver.run_settled();

        let lbl = format!("DecimalFormat DataTable Escape [{name}]");
        let undo_before = driver.state().app.session().undo_depth();
        if driver.state().app.active_modal_kind().is_some() {
            failures.push(format!("{lbl}: expected non-blocking popover (active_modal_kind == None)"));
        }
        driver.press_egui_key(egui::Key::Escape, egui::Modifiers::NONE);
        driver.run_settled();
        if driver.state().views.app_modals.decimal_format_popover.is_some() {
            failures.push(format!("{lbl}: popover did not close on Escape"));
        }
        let undo_after = driver.state().app.session().undo_depth();
        if undo_after != undo_before {
            failures.push(format!("{lbl}: untouched Escape grew undo_depth {undo_before} -> {undo_after}"));
        }
        let after = serde_json::to_value(driver.state().app.document().data_sheet(&sid).unwrap()).unwrap();
        if let Err(e) = check_json_identical(&lbl, &before, &after) {
            failures.push(e);
        }
    }

    // Test ResultSheet decimal format cases (both locales)
    for (rid_str, name) in [("res-nl", "nl_sig6_custom_p_threshold"), ("res-desc", "desc_sig5_nejm")] {
        let rid = SheetId::new(rid_str);
        let before = serde_json::to_value(doc.result_sheet(&rid).unwrap()).unwrap();
        for &locale in &NUMERIC_TEST_LOCALES {
            let mut app = UiApp::from_session(Session::from_document(doc.clone()));
            set_app_locale(&mut app, locale);
            let _ = select_sheet_app_synced(&mut app, rid_str);
            if let Err(e) = ui_cmd(&mut app, "ui.table.decimalFormat.open", json!({ "sheet_id": rid_str })) {
                failures.push(format!("DecimalFormat[{name}][{locale}] open: {e}"));
                continue;
            }
            app.sync_views();
            let mut driver = make_guard_driver(app);
            driver.run_settled();

            let lbl = format!("DecimalFormat ResultSheet Escape [{name}][{locale}]");
            let undo_before = driver.state().app.session().undo_depth();
            if driver.state().app.active_modal_kind().is_some() {
                failures.push(format!("{lbl}: expected non-blocking popover (active_modal_kind == None)"));
            }
            driver.press_egui_key(egui::Key::Escape, egui::Modifiers::NONE);
            driver.run_settled();
            if driver.state().views.app_modals.decimal_format_popover.is_some() {
                failures.push(format!("{lbl}: popover did not close on Escape"));
            }
            let undo_after = driver.state().app.session().undo_depth();
            if undo_after != undo_before {
                failures.push(format!("{lbl}: untouched Escape grew undo_depth {undo_before} -> {undo_after}"));
            }
            let after = serde_json::to_value(driver.state().app.document().result_sheet(&rid).unwrap()).unwrap();
            if let Err(e) = check_json_identical(&lbl, &before, &after) {
                failures.push(e);
            }
        }
    }

    assert_zero_failures("decimal_format_modal_untouched", &failures);
}

#[test]
fn sheet_rename_reorder_recode_and_change_data_analyzed_untouched() {
    let mut doc = ProjectDocument::new("Workspace Sheet Modals Guard").unwrap();
    for (id, title) in [("ds-1", "Primary Cohort"), ("ds-2", "Validation Cohort")] {
        let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 4).unwrap();
        fill_col_values(&mut col.data_sets[0], "Ctrl", &[10.0, 11.0, 12.0, 13.0]);
        fill_col_values(&mut col.data_sets[1], "Tx", &[16.0, 17.0, 18.0, 19.0]);
        doc.add_data_sheet(DataSheet::new(id, title, TableArchetype::Column(col)).unwrap()).unwrap();
    }
    let mut mv = MultipleVariablesTable::new(2, 4).unwrap();
    mv.variables[0].title = String::from("Arm");
    mv.variables[0].role = VariableRole::Categorical;
    mv.variables[1].title = String::from("Score");
    mv.variables[1].role = VariableRole::Continuous;
    for r in 0..4 {
        mv.variables[0].cells[r] = Cell::text(if r % 2 == 0 { "Placebo" } else { "Active" });
        mv.variables[1].cells[r] = Cell::number(5.0 + (r as f64));
    }
    doc.add_data_sheet(DataSheet::new("ds-mv", "MV Recode", TableArchetype::MultipleVariables(mv)).unwrap()).unwrap();

    for (id, title) in [("info-1", "Meta 1"), ("info-2", "Meta 2")] {
        doc.add_info_sheet(InfoSheet::new_preseeded(id, title).unwrap()).unwrap();
    }
    let mut rs1 = make_result_sheet("res-1", "ds-1", Some("Two-Group Primary"), AnalysisKind::TwoGroupComparison(TwoGroupSpec::default())).unwrap();
    rs1.analysis.selected_data_sets = vec![0, 1];
    doc.add_result_sheet(rs1).unwrap();
    let rs2 = make_result_sheet("res-2", "ds-2", Some("Two-Group Val"), AnalysisKind::TwoGroupComparison(TwoGroupSpec::default())).unwrap();
    doc.add_result_sheet(rs2).unwrap();

    for (gid, src) in [("g-1", "ds-1"), ("g-2", "ds-2")] {
        let mut gs = GraphSheet::new_uninitialized_for_data(gid, doc.data_sheet(&SheetId::new(src)).unwrap()).unwrap();
        gs.initialized = true;
        doc.add_graph_sheet(gs).unwrap();
    }
    for (lid, title) in [("l-1", "Layout A"), ("l-2", "Layout B")] {
        doc.add_layout_sheet(LayoutSheet::new(lid, title, LayoutSpec::default()).unwrap()).unwrap();
    }
    doc.active_sheet_id = Some(SheetId::new("ds-1"));

    let mut failures = Vec::new();

    // 1. RenameSheet: open on non-default title, confirm OK + Cancel.
    {
        let before = serde_json::to_value(doc.data_sheet(&SheetId::new("ds-1")).unwrap()).unwrap();
        for action in ["modal.ok", "modal.cancel"] {
            let mut app = UiApp::from_session(Session::from_document(doc.clone()));
            let _ = ui_cmd(&mut app, "ui.sheet.rename.open", json!({ "sheet_id": "ds-1" }));
            app.sync_views();
            let mut driver = make_guard_driver(app);
            driver.run_settled();
            let lbl = format!("RenameSheet {action}");
            if let Err(e) = click_modal_action(&mut driver, action, &lbl) {
                failures.push(e);
            } else {
                let after = serde_json::to_value(driver.state().app.document().data_sheet(&SheetId::new("ds-1")).unwrap()).unwrap();
                if let Err(e) = check_json_identical(&lbl, &before, &after) {
                    failures.push(e);
                }
            }
        }
    }

    // 2. ReorderSheets: visit all 5 section radios, confirm OK + Cancel -> sheet orders identical.
    {
        let section_orders = |d: &ProjectDocument| -> Value {
            json!({
                "data": d.data_sheets.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(),
                "info": d.info_sheets.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(),
                "analyses": d.result_sheets.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(),
                "graphs": d.graph_sheets.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(),
                "layouts": d.layout_sheets.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(),
            })
        };
        let before = section_orders(&doc);
        for action in ["modal.ok", "modal.cancel"] {
            let mut app = UiApp::from_session(Session::from_document(doc.clone()));
            let _ = ui_cmd(&mut app, "ui.sheet.reorder.open", json!({}));
            app.sync_views();
            let mut driver = make_guard_driver(app);
            driver.run_settled();
            for sec_wid in [
                "dialog.sheet.reorder.sec.info",
                "dialog.sheet.reorder.sec.analyses",
                "dialog.sheet.reorder.sec.graphs",
                "dialog.sheet.reorder.sec.layouts",
                "dialog.sheet.reorder.sec.data",
            ] {
                if !matches!(try_click_modal_widget(&mut driver, sec_wid), Ok(true)) {
                    failures.push(format!("ReorderSheets {action}: section `{sec_wid}` missing or disabled"));
                }
            }
            let lbl = format!("ReorderSheets {action}");
            if let Err(e) = click_modal_action(&mut driver, action, &lbl) {
                failures.push(e);
            } else {
                let after = section_orders(driver.state().app.document());
                if let Err(e) = check_json_identical(&lbl, &before, &after) {
                    failures.push(e);
                }
            }
        }
    }

    // 3. RecodeLevels: open on MV table, confirm Cancel leaves table identical (OK stays disabled until a label changes).
    {
        let before = serde_json::to_value(doc.data_sheet(&SheetId::new("ds-mv")).unwrap()).unwrap();
        let mut app = UiApp::from_session(Session::from_document(doc.clone()));
        let _ = ui_cmd(&mut app, "ui.table.recodeLevels.open", json!({ "sheet_id": "ds-mv" }));
        app.sync_views();
        let mut driver = make_guard_driver(app);
        driver.run_settled();
        let lbl = "RecodeLevels Cancel";
        if let Err(e) = click_modal_action(&mut driver, "modal.cancel", lbl) {
            failures.push(e);
        } else {
            let after = serde_json::to_value(driver.state().app.document().data_sheet(&SheetId::new("ds-mv")).unwrap()).unwrap();
            if let Err(e) = check_json_identical(lbl, &before, &after) {
                failures.push(e);
            }
        }
    }

    // 4. ChangeDataAnalyzed: Cancel with 2 compatible tables AND OK with 1 compatible table leave analysis identical.
    // (2-compatible-table untouched OK is verified in `change_data_analyzed_two_tables_untouched_preserves_source`.)
    {
        let before = serde_json::to_value(&doc.result_sheet(&SheetId::new("res-1")).unwrap().analysis).unwrap();
        let mut app = UiApp::from_session(Session::from_document(doc.clone()));
        let doc_snap = app.document().clone();
        assert!(app.canvas_dialogs.open_change_data_analyzed(&doc_snap, &SheetId::new("res-1")));
        app.sync_views();
        let mut driver = make_guard_driver(app);
        driver.run_settled();
        let lbl = "ChangeDataAnalyzed Cancel (2 compatible tables)";
        if let Err(e) = click_modal_action(&mut driver, "modal.cancel", lbl) {
            failures.push(e);
        } else {
            let after = serde_json::to_value(&driver.state().app.document().result_sheet(&SheetId::new("res-1")).unwrap().analysis).unwrap();
            if let Err(e) = check_json_identical(lbl, &before, &after) {
                failures.push(e);
            }
        }
    }
    {
        let mut single_doc = ProjectDocument::new("ChangeData Single Table").unwrap();
        let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 4).unwrap();
        fill_col_values(&mut col.data_sets[0], "Ctrl", &[10.0, 11.0, 12.0, 13.0]);
        fill_col_values(&mut col.data_sets[1], "Tx", &[16.0, 17.0, 18.0, 19.0]);
        single_doc.add_data_sheet(DataSheet::new("ds-only", "Only Table", TableArchetype::Column(col)).unwrap()).unwrap();
        let mut rs = make_result_sheet("res-only", "ds-only", Some("Two-Group"), AnalysisKind::TwoGroupComparison(TwoGroupSpec::default())).unwrap();
        rs.analysis.selected_data_sets = vec![0, 1];
        single_doc.add_result_sheet(rs).unwrap();
        let before = serde_json::to_value(&single_doc.result_sheet(&SheetId::new("res-only")).unwrap().analysis).unwrap();
        let mut app = UiApp::from_session(Session::from_document(single_doc));
        let doc_snap = app.document().clone();
        assert!(app.canvas_dialogs.open_change_data_analyzed(&doc_snap, &SheetId::new("res-only")));
        app.sync_views();
        let mut driver = make_guard_driver(app);
        driver.run_settled();
        let lbl = "ChangeDataAnalyzed OK (1 compatible table)";
        if let Err(e) = click_modal_action(&mut driver, "modal.ok", lbl) {
            failures.push(e);
        } else {
            let after = serde_json::to_value(&driver.state().app.document().result_sheet(&SheetId::new("res-only")).unwrap().analysis).unwrap();
            if let Err(e) = check_json_identical(lbl, &before, &after) {
                failures.push(e);
            }
        }
    }

    assert_zero_failures("sheet_and_retarget_modals_untouched", &failures);
}

/// F9 regression guard: opening `ChangeDataAnalyzed` with >=2 compatible tables pre-selects the
/// current `source_sheet_id` (`ds-1`), so confirming untouched OK is a no-op and preserves both
/// `source_sheet_id` and `selected_data_sets`.
#[test]
fn change_data_analyzed_two_tables_untouched_preserves_source() {
    let mut doc = ProjectDocument::new("ChangeData F9").unwrap();
    for (id, title) in [("ds-1", "Primary Cohort"), ("ds-2", "Validation Cohort")] {
        let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 4).unwrap();
        fill_col_values(&mut col.data_sets[0], "Ctrl", &[10.0, 11.0, 12.0, 13.0]);
        fill_col_values(&mut col.data_sets[1], "Tx", &[16.0, 17.0, 18.0, 19.0]);
        doc.add_data_sheet(DataSheet::new(id, title, TableArchetype::Column(col)).unwrap()).unwrap();
    }
    let mut rs1 = make_result_sheet("res-1", "ds-1", Some("Two-Group Primary"), AnalysisKind::TwoGroupComparison(TwoGroupSpec::default())).unwrap();
    rs1.analysis.selected_data_sets = vec![0, 1];
    doc.add_result_sheet(rs1).unwrap();

    let before = serde_json::to_value(&doc.result_sheet(&SheetId::new("res-1")).unwrap().analysis).unwrap();
    let mut app = UiApp::from_session(Session::from_document(doc));
    let doc_snap = app.document().clone();
    assert!(app.canvas_dialogs.open_change_data_analyzed(&doc_snap, &SheetId::new("res-1")));
    app.sync_views();
    let mut driver = make_guard_driver(app);
    driver.run_settled();
    click_modal_action(&mut driver, "modal.ok", "F9 ChangeDataAnalyzed OK").unwrap();
    let after = serde_json::to_value(&driver.state().app.document().result_sheet(&SheetId::new("res-1")).unwrap().analysis).unwrap();
    if let Err(diff) = check_json_identical("F9 ChangeDataAnalyzed OK (2 compatible tables)", &before, &after) {
        panic!("F9: {diff}");
    }
}

#[test]
fn export_print_and_info_table_inspectors_untouched() {
    let mut doc = ProjectDocument::new("Export Print & Inspectors Guard").unwrap();
    let mut xy = XyTable::new(SubcolumnMode::Single, 1, 4).unwrap();
    for r in 0..4 {
        xy.x_cells[r][0] = Cell::number((r + 1) as f64);
        xy.data_sets[0].cells[r][0] = Cell::number(2.0 * (r + 1) as f64);
    }
    doc.add_data_sheet(DataSheet::new("ds-xy", "Assay", TableArchetype::Xy(xy)).unwrap()).unwrap();
    let mut gs = GraphSheet::new_uninitialized_for_data("g-1", doc.data_sheet(&SheetId::new("ds-xy")).unwrap()).unwrap();
    gs.initialized = true;
    doc.add_graph_sheet(gs).unwrap();
    doc.add_layout_sheet(LayoutSheet::new("l-1", "Layout 1", LayoutSpec::default()).unwrap()).unwrap();

    // Rich non-default InfoSheet with Number (fractional), Text, and Date constants + units.
    let mut info = InfoSheet::new_preseeded("info-1", "Experiment Info").unwrap();
    info.constants = vec![
        InfoConstant { name: String::from("Conc_uM"), value: ConstantValue::Number(12.375), units: Some(String::from("uM")) },
        InfoConstant { name: String::from("Operator"), value: ConstantValue::Text(String::from("Dr. Ada")), units: None },
        InfoConstant { name: String::from("RunDate"), value: ConstantValue::Date(String::from("2026-06-15")), units: None },
    ];
    doc.add_info_sheet(info).unwrap();
    doc.active_sheet_id = Some(SheetId::new("g-1"));

    let mut failures = Vec::new();

    // 1. ExportFigure: non-default sticky settings round-trip (PNG 600 DPI mm transparent Grayscale; PDF CMYK-Proof; TIFF LZW).
    let export_cases = [
        (
            "png_600dpi_mm_transparent_gray",
            ExportFigureState {
                format: ExportFigureFormat::Png,
                width_px: 2008,
                height_px: 1339,
                dpi: 600,
                transparent_bg: true,
                color_space: String::from("Grayscale"),
                unit: String::from("mm"),
                lock_aspect_ratio: false,
                open_folder_after_export: true,
                dimension_clamp_note: None,
                size_chosen: true,
                requested_size_uin: None,
                ..ExportFigureState::default()
            },
        ),
        (
            "pdf_cmyk_proof",
            ExportFigureState {
                format: ExportFigureFormat::Pdf,
                width_px: 1800,
                height_px: 1200,
                dpi: 300,
                transparent_bg: false,
                color_space: String::from("CMYK-Proof"),
                unit: String::from("in"),
                lock_aspect_ratio: true,
                open_folder_after_export: true,
                dimension_clamp_note: None,
                size_chosen: false,
                requested_size_uin: None,
                ..ExportFigureState::default()
            },
        ),
        (
            "tiff_lzw_300dpi",
            ExportFigureState {
                format: ExportFigureFormat::Tiff(TiffCompression::Lzw),
                width_px: 1500,
                height_px: 1000,
                dpi: 300,
                transparent_bg: true,
                color_space: String::from("sRGB"),
                unit: String::from("px"),
                lock_aspect_ratio: true,
                open_folder_after_export: false,
                dimension_clamp_note: None,
                size_chosen: true,
                requested_size_uin: None,
                ..ExportFigureState::default()
            },
        ),
    ];

    let graph_before = serde_json::to_value(&doc.graph_sheet(&SheetId::new("g-1")).unwrap().spec).unwrap();
    for (case_name, mut saved_ef) in export_cases {
        // Seed raster pixel dims from g-1's physical canvas geometry at saved_ef.dpi (matching CB-121),
        // so reopening ExportFigure on the same sheet tests whether ANY sticky option or dimension drifts.
        saved_ef.seed_from_sheet(&doc, &SheetId::new("g-1"));
        for &locale in &NUMERIC_TEST_LOCALES {
            let mut app = UiApp::from_session(Session::from_document(doc.clone()));
            set_app_locale(&mut app, locale);
            app.canvas_dialogs.export_figure = saved_ef.clone();
            app.set_saved_export_figure_default(Some(saved_ef.clone()));

            let saved_before = serde_json::to_value(app.saved_export_figure_default().unwrap()).unwrap();
            if let Err(e) = ui_cmd(&mut app, "ui.export.figure.open", json!({ "sheet_id": "g-1" })) {
                failures.push(format!("ExportFigure[{case_name}][{locale}] open: {e}"));
                continue;
            }
            app.sync_views();
            let mut driver = make_guard_driver(app);
            driver.run_settled();
            // Visit More Options disclosure so hidden controls render cleanly.
            let _ = try_click_modal_widget(&mut driver, "export.more_options_toggle");

            let lbl = format!("ExportFigure OK [{case_name}][{locale}]");
            if let Err(e) = click_modal_action(&mut driver, "modal.ok", &lbl) {
                failures.push(e);
            } else {
                let graph_after = serde_json::to_value(&driver.state().app.document().graph_sheet(&SheetId::new("g-1")).unwrap().spec).unwrap();
                if let Err(e) = check_json_identical(&format!("{lbl} graph"), &graph_before, &graph_after) {
                    failures.push(e);
                }
                if let Some(saved_after_state) = driver.state().app.saved_export_figure_default() {
                    let saved_after = serde_json::to_value(saved_after_state).unwrap();
                    if let Err(e) = check_json_identical(&format!("{lbl} sticky_default"), &saved_before, &saved_after) {
                        failures.push(e);
                    }
                } else {
                    failures.push(format!("{lbl}: saved_export_figure_default was cleared on confirm"));
                }
            }
        }
    }

    // 2. Print, ExportPptx, ExportDocx, CsvExportOptions: opening & cancelling leaves document identical.
    for (name, open_cmd, params) in [
        ("Print", "ui.print.open", json!({ "sheet_id": "g-1" })),
        ("ExportPptx", "ui.export.pptx.open", json!({ "sheet_id": "g-1" })),
        ("ExportDocx", "ui.export.docx.open", json!({})),
        ("CsvExportOptions", "ui.export.tableCsv.open", json!({ "sheet_id": "ds-xy" })),
    ] {
        let mut app = UiApp::from_session(Session::from_document(doc.clone()));
        let doc_before = serde_json::to_value(app.document()).unwrap();
        if let Err(e) = ui_cmd(&mut app, open_cmd, params) {
            failures.push(format!("{name} open: {e}"));
            continue;
        }
        app.sync_views();
        let mut driver = make_guard_driver(app);
        driver.run_settled();
        let lbl = format!("{name} Cancel");
        if let Err(e) = click_modal_action(&mut driver, "modal.cancel", &lbl) {
            failures.push(e);
        } else {
            let doc_after = serde_json::to_value(driver.state().app.document()).unwrap();
            if let Err(e) = check_json_identical(&lbl, &doc_before, &doc_after) {
                failures.push(e);
            }
        }
    }

    // 3. InfoSheet Metadata & Hooks inspector: visit every constant and click Save untouched under both locales.
    let info_before = serde_json::to_value(doc.info_sheet(&SheetId::new("info-1")).unwrap()).unwrap();
    for &locale in &NUMERIC_TEST_LOCALES {
        let mut app = UiApp::from_session(Session::from_document(doc.clone()));
        set_app_locale(&mut app, locale);
        let _ = select_sheet_app_synced(&mut app, "info-1");
        app.nav.inspector_open = true;
        app.egui_views.trailing_collapsed_rail = false;
        app.sync_views();

        let mut driver = make_guard_driver(app);
        driver.run_settled();
        for idx in 0..3 {
            let wid = format!("inspector.info.const.{idx}");
            if scroll_inspector_to(&mut driver, &wid).is_ok() {
                let _ = driver.click_widget_id(&wid);
                driver.run_settled();
                if scroll_inspector_to(&mut driver, "inspector.info.save_const").is_ok() {
                    let _ = driver.click_widget_id("inspector.info.save_const");
                    driver.run_settled();
                }
            }
        }
        let lbl = format!("InfoSheet Inspector Save Untouched [{locale}]");
        if let Err(e) = check_no_intent_error(&driver, &lbl) {
            failures.push(e);
        }
        let info_after = serde_json::to_value(driver.state().app.document().info_sheet(&SheetId::new("info-1")).unwrap()).unwrap();
        if let Err(e) = check_json_identical(&lbl, &info_before, &info_after) {
            failures.push(e);
        }
    }

    // 4. Table & Selection inspector (on XY table): opening & rendering leaves DataSheet identical and undo_depth unchanged.
    {
        let ds_before = serde_json::to_value(doc.data_sheet(&SheetId::new("ds-xy")).unwrap()).unwrap();
        let mut app = UiApp::from_session(Session::from_document(doc.clone()));
        let _ = select_sheet_app_synced(&mut app, "ds-xy");
        app.nav.inspector_open = true;
        app.egui_views.trailing_collapsed_rail = false;
        app.sync_views();
        let undo_before = app.session().undo_depth();
        let mut driver = make_guard_driver(app);
        driver.run_settled();
        let lbl = "TableSelection Inspector Untouched";
        if let Err(e) = check_no_intent_error(&driver, lbl) {
            failures.push(e);
        }
        let ds_after = serde_json::to_value(driver.state().app.document().data_sheet(&SheetId::new("ds-xy")).unwrap()).unwrap();
        if let Err(e) = check_json_identical(lbl, &ds_before, &ds_after) {
            failures.push(e);
        }
        if driver.state().app.session().undo_depth() != undo_before {
            failures.push(format!("{lbl}: undo_depth changed without edits"));
        }
    }

    // 5. Non-edit action modals (`EqualizeScaling`, `ConvertArchetype`, `ApplyStyleFrom`, `CreateGraph`): Cancel leaves document identical.
    {
        let mut doc2 = doc.clone();
        let mut g2 = GraphSheet::new_uninitialized_for_data("g-2", doc2.data_sheet(&SheetId::new("ds-xy")).unwrap()).unwrap();
        g2.initialized = true;
        doc2.add_graph_sheet(g2).unwrap();
        let doc_before = serde_json::to_value(&doc2).unwrap();
        for (name, open_cmd, params) in [
            ("EqualizeScaling", "ui.layout.equalizeScaling.open", json!({ "sheet_id": "l-1" })),
            ("ConvertArchetype", "ui.table.convertArchetype.open", json!({ "sheet_id": "ds-xy" })),
            ("ApplyStyleFrom", "ui.applyStyleFrom.open", json!({ "sheet_id": "g-1" })),
            ("CreateGraph", "ui.graph.create.open", json!({ "source_sheet_id": "ds-xy" })),
        ] {
            let mut app = UiApp::from_session(Session::from_document(doc2.clone()));
            if let Err(e) = ui_cmd(&mut app, open_cmd, params) {
                failures.push(format!("{name} open: {e}"));
                continue;
            }
            app.sync_views();
            let mut driver = make_guard_driver(app);
            driver.run_settled();
            let lbl = format!("{name} Cancel");
            if let Err(e) = click_modal_action(&mut driver, "modal.cancel", &lbl) {
                failures.push(e);
            } else {
                let doc_after = serde_json::to_value(driver.state().app.document()).unwrap();
                if let Err(e) = check_json_identical(&lbl, &doc_before, &doc_after) {
                    failures.push(e);
                }
            }
        }
    }

    assert_zero_failures("export_print_and_info_inspectors_untouched", &failures);
}

#[test]
fn decimal_format_result_sheet_noop_and_custom_p_value_retention() {
    let mut doc = ProjectDocument::new("ResultSheet DecimalFormat Guard").unwrap();
    let mut xy = XyTable::new(SubcolumnMode::Single, 1, 6).unwrap();
    for (r, (x, y)) in [(-9.0, 5.0), (-8.0, 14.0), (-7.0, 48.0), (-6.0, 82.0), (-5.0, 95.0), (-4.0, 99.0)].into_iter().enumerate() {
        xy.x_cells[r][0] = Cell::number(x);
        xy.data_sets[0].cells[r][0] = Cell::number(y);
    }
    doc.add_data_sheet(DataSheet::new("ds-xy", "Dose", TableArchetype::Xy(xy)).unwrap()).unwrap();
    let mut nl = NonlinearFitSpec::new("log_agonist_vs_response_4pl");
    nl.output_significant_digits = Some(6);
    let mut rs = make_result_sheet("res-nl", "ds-xy", Some("NL Fit"), AnalysisKind::NonlinearRegression(Box::new(nl))).unwrap();
    let saved_p = PValueFormat::new_custom(5, Some(0.0005));
    rs.analysis.p_value_format = saved_p;
    doc.add_result_sheet(rs).unwrap();
    let mut sess = Session::from_document(doc);
    let _ = sess.execute("project.recalculate", json!({})).unwrap();
    let doc = sess.document().clone();
    let rid = SheetId::new("res-nl");

    let mut failures = Vec::new();

    // 1. Untouched Escape must NOT emit AnalysisUpdateParams (undo_depth unchanged)
    {
        let mut app = UiApp::from_session(Session::from_document(doc.clone()));
        select_sheet_app_synced(&mut app, "res-nl").unwrap();
        let undo_before = app.session().undo_depth();
        ui_cmd(&mut app, "ui.table.decimalFormat.open", json!({ "sheet_id": "res-nl" })).unwrap();
        app.sync_views();
        let mut driver = make_guard_driver(app);
        driver.run_settled();
        driver.press_egui_key(egui::Key::Escape, egui::Modifiers::NONE);
        driver.run_settled();
        if driver.state().views.app_modals.decimal_format_popover.is_some() {
            failures.push(String::from("ResultSheet DecimalFormat popover did not close on Escape"));
        }
        let undo_after = driver.state().app.session().undo_depth();
        if undo_after != undo_before {
            failures.push(format!("ResultSheet DecimalFormat untouched Escape grew undo_depth {undo_before} -> {undo_after}"));
        }
    }

    // 2. Live toggle Custom (5, Some(0.0005)) -> APA (commits live) -> Custom (restores (5, Some(0.0005)))
    {
        let mut app = UiApp::from_session(Session::from_document(doc));
        select_sheet_app_synced(&mut app, "res-nl").unwrap();
        ui_cmd(&mut app, "ui.table.decimalFormat.open", json!({ "sheet_id": "res-nl" })).unwrap();
        app.sync_views();
        let mut driver = make_guard_driver(app);
        driver.run_settled();

        // Check Custom preview preserves scientific_below threshold (0.00004 < 0.0005 -> scientific notation "4.0000e-5", not "< 0.00001")
        let preview_txt = driver
            .frame_meta()
            .find_by_widget_id("dialog.table.decimal_format.p_custom.example")
            .and_then(|e| e.value.as_ref())
            .and_then(Value::as_str)
            .map(str::to_owned);
        if preview_txt.as_deref().is_none_or(|s| !s.contains("e-5")) {
            failures.push(format!("Custom P-value preview did not honor threshold 0.0005 (got `{preview_txt:?}`)"));
        }

        driver.click_widget_id("dialog.table.decimal_format.p_apa").unwrap();
        driver.run_settled();
        let mid_p = driver.state().app.document().result_sheet(&rid).unwrap().analysis.p_value_format;
        if mid_p != PValueFormat::Apa {
            failures.push(format!("Clicking APA style must update p_value_format live (got `{mid_p:?}`)"));
        }
        driver.click_widget_id("dialog.table.decimal_format.p_custom").unwrap();
        driver.run_settled();

        let after_p = driver.state().app.document().result_sheet(&rid).unwrap().analysis.p_value_format;
        if after_p != saved_p {
            failures.push(format!("Custom P-value toggle-back lost threshold/decimals: expected `{saved_p:?}`, got `{after_p:?}`"));
        }
        driver.press_egui_key(egui::Key::Escape, egui::Modifiers::NONE);
        driver.run_settled();
    }

    assert_zero_failures("decimal_format_result_sheet", &failures);
}

#[test]
fn reorder_and_rename_sheets_untouched_ok_emit_zero_undo() {
    let mut doc = ProjectDocument::new("Reorder Rename Noop Guard").unwrap();
    for (id, title) in [("ds-1", "Alpha"), ("ds-2", "Beta")] {
        let col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 2).unwrap();
        doc.add_data_sheet(DataSheet::new(id, title, TableArchetype::Column(col)).unwrap()).unwrap();
    }
    doc.active_sheet_id = Some(SheetId::new("ds-1"));
    let mut failures = Vec::new();

    // 1. ReorderSheets untouched OK -> zero undo
    {
        let mut app = UiApp::from_session(Session::from_document(doc.clone()));
        let undo_before = app.session().undo_depth();
        ui_cmd(&mut app, "ui.sheet.reorder.open", json!({})).unwrap();
        app.sync_views();
        let mut driver = make_guard_driver(app);
        driver.run_settled();
        click_modal_action(&mut driver, "modal.ok", "ReorderSheets untouched OK").unwrap();
        let undo_after = driver.state().app.session().undo_depth();
        if undo_after != undo_before {
            failures.push(format!("ReorderSheets untouched OK grew undo_depth {undo_before} -> {undo_after}"));
        }
    }

    // 2. RenameSheet untouched OK -> zero undo
    {
        let mut app = UiApp::from_session(Session::from_document(doc));
        let undo_before = app.session().undo_depth();
        ui_cmd(&mut app, "ui.sheet.rename.open", json!({ "sheet_id": "ds-1" })).unwrap();
        app.sync_views();
        let mut driver = make_guard_driver(app);
        driver.run_settled();
        click_modal_action(&mut driver, "modal.ok", "RenameSheet untouched OK").unwrap();
        let undo_after = driver.state().app.session().undo_depth();
        if undo_after != undo_before {
            failures.push(format!("RenameSheet untouched OK grew undo_depth {undo_before} -> {undo_after}"));
        }
    }

    assert_zero_failures("reorder_and_rename_noop", &failures);
}

#[test]
fn table_inspector_mixed_decimals_not_shown_as_auto() {
    let mut doc = ProjectDocument::new("Table Mixed Decimals").unwrap();
    let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 3).unwrap();
    col.data_sets[0].display_decimals = Some(2);
    col.data_sets[1].display_decimals = Some(4);
    fill_col_values(&mut col.data_sets[0], "A", &[1.1, 2.2, 3.3]);
    fill_col_values(&mut col.data_sets[1], "B", &[4.4, 5.5, 6.6]);
    doc.add_data_sheet(DataSheet::new("ds-mix", "Mixed", TableArchetype::Column(col)).unwrap()).unwrap();
    doc.active_sheet_id = Some(SheetId::new("ds-mix"));

    let mut app = UiApp::from_session(Session::from_document(doc));
    select_sheet_app_synced(&mut app, "ds-mix").unwrap();
    app.nav.inspector_open = true;
    app.egui_views.trailing_collapsed_rail = false;
    app.sync_views();

    let mut driver = make_guard_driver(app);
    driver.run_settled();
    scroll_inspector_to(&mut driver, "inspector.table.decimals.auto").unwrap();
    let auto_entry = driver.frame_meta().find_by_widget_id("inspector.table.decimals.auto").expect("auto chip");
    assert_eq!(
        auto_entry.value.as_ref().and_then(|v| v.get("selected")).and_then(Value::as_bool),
        Some(false),
        "mixed per-column decimals must NOT show Auto as selected (got {:?})",
        auto_entry.value
    );
}

#[test]
fn export_figure_dims_unclamped_and_transparent_bg_and_print_bleed_retained() {
    let mut doc = ProjectDocument::new("Export Print Retention").unwrap();
    let xy = XyTable::new(SubcolumnMode::Single, 1, 3).unwrap();
    doc.add_data_sheet(DataSheet::new("ds-xy", "Assay", TableArchetype::Xy(xy)).unwrap()).unwrap();
    let mut gs = GraphSheet::new_uninitialized_for_data("g-1", doc.data_sheet(&SheetId::new("ds-xy")).unwrap()).unwrap();
    gs.initialized = true;
    doc.add_graph_sheet(gs).unwrap();
    doc.active_sheet_id = Some(SheetId::new("g-1"));
    let mut failures = Vec::new();

    // 1. ExportFigure sub-1in and >40in / >1000mm sizes must display unclamped
    for (case_name, w_px, h_px, dpi, unit, exp_w, exp_h) in [
        ("small_in", 200_u32, 150_u32, 300_u16, "in", 200.0 / 300.0, 150.0 / 300.0),
        ("large_in", 9600_u32, 4800_u32, 72_u16, "in", 9600.0 / 72.0, 4800.0 / 72.0),
        ("large_mm", 9600_u32, 4800_u32, 72_u16, "mm", (9600.0 / 72.0) * 25.4, (4800.0 / 72.0) * 25.4),
    ] {
        let mut app = UiApp::from_session(Session::from_document(doc.clone()));
        app.canvas_dialogs.open_export_figure(&SheetId::new("g-1"));
        app.canvas_dialogs.export_figure.format = ExportFigureFormat::Png;
        app.canvas_dialogs.export_figure.width_px = w_px;
        app.canvas_dialogs.export_figure.height_px = h_px;
        app.canvas_dialogs.export_figure.dpi = dpi;
        app.canvas_dialogs.export_figure.unit = String::from(unit);
        app.sync_views();
        let mut driver = make_guard_driver(app);
        driver.run_settled();
        for (wid, exp) in [("export.width", exp_w), ("export.height", exp_h)] {
            scroll_modal_until_visible(&mut driver, wid);
            let shown =
                driver.frame_meta().find_by_widget_id(wid).and_then(|e| e.value.as_ref()).and_then(|v| v.get("value")).and_then(Value::as_f64);
            if shown.is_none_or(|v| (v - exp).abs() > 1e-3) {
                failures.push(format!("{case_name}: `{wid}` displayed `{shown:?}`, expected ~`{exp:.4}`"));
            }
        }
    }

    // 2. ExportFigure transparent_bg retained across PNG -> PDF -> JPG -> PNG
    {
        let mut app = UiApp::from_session(Session::from_document(doc.clone()));
        app.canvas_dialogs.open_export_figure(&SheetId::new("g-1"));
        app.canvas_dialogs.export_figure.format = ExportFigureFormat::Png;
        app.canvas_dialogs.export_figure.transparent_bg = true;
        app.sync_views();
        let mut driver = make_guard_driver(app);
        driver.run_settled();
        for wid in ["export.fmt.pdf", "export.fmt.jpg", "export.fmt.png"] {
            scroll_modal_until_visible(&mut driver, wid);
            driver.click_widget_id(wid).unwrap();
            driver.run_settled();
        }
        if !driver.state().app.canvas_dialogs.export_figure.transparent_bg {
            failures.push(String::from("ExportFigure: transparent_bg was lost after PNG -> PDF -> JPG -> PNG"));
        }
    }

    // 3. Print crop_marks off -> on retains bleed_pt
    {
        let mut app = UiApp::from_session(Session::from_document(doc));
        let doc_snap = app.document().clone();
        app.canvas_dialogs.open_print_dialog(&doc_snap, Some(&SheetId::new("g-1")), Vec::new());
        app.canvas_dialogs.print.job.crop_marks = true;
        app.canvas_dialogs.print.job.bleed_pt = 6.5;
        app.sync_views();
        let mut driver = make_guard_driver(app);
        driver.run_settled();
        for _ in 0..2 {
            scroll_modal_until_visible(&mut driver, "print.crop_marks");
            driver.click_widget_id("print.crop_marks").unwrap();
            driver.run_settled();
        }
        let after_bleed = driver.state().app.canvas_dialogs.print.job.bleed_pt;
        if (after_bleed - 6.5).abs() > 1e-6 {
            failures.push(format!("Print crop_marks toggle-back lost bleed_pt: expected 6.5, got {after_bleed}"));
        }
    }

    assert_zero_failures("export_and_print_retention", &failures);
}

#[test]
fn import_wizard_toggle_retention_and_plate_reshape_cancel_reset() {
    let mut doc = ProjectDocument::new("Import Retention & Reset").unwrap();
    for (id, title) in [("ds-1", "Table 1"), ("ds-2", "Table 2")] {
        let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 3).unwrap();
        fill_col_values(&mut col.data_sets[0], "A", &[1.0, 2.0, 3.0]);
        fill_col_values(&mut col.data_sets[1], "B", &[4.0, 5.0, 6.0]);
        doc.add_data_sheet(DataSheet::new(id, title, TableArchetype::Column(col)).unwrap()).unwrap();
    }
    let rs = make_result_sheet("res-1", "ds-1", Some("Res 1"), AnalysisKind::DescriptiveStats(DescriptiveSpec::default())).unwrap();
    doc.add_result_sheet(rs).unwrap();
    let mut sess = Session::from_document(doc);
    let _ = sess.execute("project.recalculate", json!({})).unwrap();
    let doc = sess.document().clone();
    let mut failures = Vec::new();

    // 1. ImportWizard toggle-back retention: origin_kind, propagate_headers, unstack, RowWrapBlock <-> Plate96
    {
        let mut app = UiApp::from_session(Session::from_document(doc.clone()));
        app.grid.import.open = true;
        app.grid.import.open_seq = 1;
        app.grid.import.raw_text = String::from("H1\tH2\nSub1\tSub2\n1\t2\n3\t4");
        app.grid.import.choose_header_rows(2);
        app.sync_views();
        let mut driver = make_guard_driver(app);
        driver.run_settled();

        // 1a. propagate_headers uncheck -> re-check preserves header_rows = 2
        for _ in 0..2 {
            scroll_modal_until_visible(&mut driver, "import_paste.opt.propagate_headers");
            driver.click_widget_id("import_paste.opt.propagate_headers").unwrap();
            driver.run_settled();
        }
        if driver.state().app.grid.import.header_rows != 2 {
            failures.push(format!("propagate_headers toggle-back lost header_rows=2, got {}", driver.state().app.grid.import.header_rows));
        }

        // 1b. origin_kind Clipboard (header_rows=2) -> Internal Data -> Clipboard preserves header_rows=2
        scroll_modal_until_visible(&mut driver, "import_paste.source.internal_data");
        driver.click_widget_id("import_paste.source.internal_data").unwrap();
        driver.run_settled();
        // Pick ds-2 on Internal Data, switch to Result, switch back to Internal Data -> restores ds-2
        scroll_modal_until_visible(&mut driver, "import_paste.source_sheet.ds-2");
        driver.click_widget_id("import_paste.source_sheet.ds-2").unwrap();
        driver.run_settled();
        scroll_modal_until_visible(&mut driver, "import_paste.source.internal_result");
        driver.click_widget_id("import_paste.source.internal_result").unwrap();
        driver.run_settled();
        scroll_modal_until_visible(&mut driver, "import_paste.source.internal_data");
        driver.click_widget_id("import_paste.source.internal_data").unwrap();
        driver.run_settled();
        if driver.state().app.grid.import.source_sheet_id.as_ref().map(SheetId::as_str) != Some("ds-2") {
            failures.push(format!("origin_kind toggle-back lost internal data sheet ds-2, got {:?}", driver.state().app.grid.import.source_sheet_id));
        }
        scroll_modal_until_visible(&mut driver, "import_paste.source.clipboard");
        driver.click_widget_id("import_paste.source.clipboard").unwrap();
        driver.run_settled();
        if driver.state().app.grid.import.header_rows != 2 {
            failures.push(format!(
                "origin_kind Clipboard -> Internal -> Clipboard lost header_rows=2, got {}",
                driver.state().app.grid.import.header_rows
            ));
        }

        // 1c. Filter tab: unstack_group_column = Some(2) -> uncheck -> re-check preserves Some(2)
        driver.click_widget_id("import_paste.tab.filter").unwrap();
        driver.run_settled();
        driver.state_mut().app.grid.import.filter.unstack_group_column = Some(2);
        driver.run_settled();
        for _ in 0..2 {
            scroll_modal_until_visible(&mut driver, "import_paste.opt.unstack");
            driver.click_widget_id("import_paste.opt.unstack").unwrap();
            driver.run_settled();
        }
        if driver.state().app.grid.import.filter.unstack_group_column != Some(2) {
            failures
                .push(format!("unstack toggle-back lost group_col=Some(2), got {:?}", driver.state().app.grid.import.filter.unstack_group_column));
        }

        // 1d. Placement tab: RowWrapBlock (6, 4) -> Plate96 -> RowWrapBlock restores (6, 4)
        driver.click_widget_id("import_paste.tab.placement").unwrap();
        driver.run_settled();
        scroll_modal_until_visible(&mut driver, "import_paste.reshape.row_wrap");
        driver.click_widget_id("import_paste.reshape.row_wrap").unwrap();
        driver.run_settled();
        driver.state_mut().views.import_wizard.wizard.plate_values_per_row_draft = String::from("6");
        driver.state_mut().views.import_wizard.wizard.plate_rows_per_dataset_draft = String::from("4");
        driver.run_settled();
        scroll_modal_until_visible(&mut driver, "import_paste.reshape.plate96");
        driver.click_widget_id("import_paste.reshape.plate96").unwrap();
        driver.run_settled();
        scroll_modal_until_visible(&mut driver, "import_paste.reshape.row_wrap");
        driver.click_widget_id("import_paste.reshape.row_wrap").unwrap();
        driver.run_settled();
        let wiz_d = &driver.state().views.import_wizard.wizard;
        if (wiz_d.plate_values_per_row_draft.as_str(), wiz_d.plate_rows_per_dataset_draft.as_str()) != ("6", "4") {
            failures.push(format!(
                "RowWrapBlock -> Plate96 -> RowWrapBlock lost (6, 4), got ({}, {})",
                wiz_d.plate_values_per_row_draft, wiz_d.plate_rows_per_dataset_draft
            ));
        }
    }

    // 2. ImportReshape plate editor cancel/reopen resets all transient plate drafts
    {
        let mut app = UiApp::from_session(Session::from_document(doc));
        app.canvas_dialogs.active_dialog = ActiveDialog::ImportReshape;
        app.sync_views();
        let mut driver = make_guard_driver(app);
        driver.run_settled();

        {
            let p = &mut driver.state_mut().views.import_wizard.plate;
            p.group_draft = String::from("DirtyGroup");
            p.const_x_draft = String::from("99");
            p.dilution_start_draft = String::from("-12");
            p.dilution_step_draft = String::from("-3");
            p.label_grid_draft = String::from("A,B");
            p.x_grid_draft = String::from("1,2");
        }
        driver.run_settled();
        click_modal_action(&mut driver, "modal.cancel", "ImportReshape Cancel").unwrap();
        driver.state_mut().app.canvas_dialogs.active_dialog = ActiveDialog::ImportReshape;
        driver.state_mut().app.sync_views();
        driver.run_settled();

        let p = &driver.state().views.import_wizard.plate;
        if (
            p.group_draft.as_str(),
            p.const_x_draft.as_str(),
            p.dilution_start_draft.as_str(),
            p.dilution_step_draft.as_str(),
            p.label_grid_draft.as_str(),
            p.x_grid_draft.as_str(),
        ) != ("Sample", "0", "-6", "-1", "", "")
        {
            failures.push(format!(
                "ImportReshape cancel/reopen leaked plate drafts: group={:?}, const_x={:?}, start={:?}, step={:?}, label_grid={:?}, x_grid={:?}",
                p.group_draft, p.const_x_draft, p.dilution_start_draft, p.dilution_step_draft, p.label_grid_draft, p.x_grid_draft
            ));
        }
    }

    assert_zero_failures("import_wizard_and_reshape", &failures);
}

#[test]
fn decimal_format_datatable_already_selected_and_toggle_back_noop() {
    let mut doc = ProjectDocument::new("DecimalFormat DataTable Noop").unwrap();
    let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 2).unwrap();
    col.data_sets[0].display_decimals = Some(3);
    col.data_sets[1].display_decimals = Some(3);
    doc.add_data_sheet(DataSheet::new("ds-u3", "Uniform 3", TableArchetype::Column(col)).unwrap()).unwrap();
    doc.active_sheet_id = Some(SheetId::new("ds-u3"));
    let mut failures = Vec::new();

    // Re-clicking an already-selected radio option in the live popover must emit zero undo steps.
    {
        let mut app = UiApp::from_session(Session::from_document(doc.clone()));
        let undo_before = app.session().undo_depth();
        ui_cmd(&mut app, "ui.table.decimalFormat.open", json!({ "sheet_id": "ds-u3" })).unwrap();
        app.sync_views();
        let mut driver = make_guard_driver(app);
        driver.run_settled();
        driver.click_widget_id("dialog.table.decimal_format.fixed").unwrap();
        driver.run_settled();
        driver.press_egui_key(egui::Key::Escape, egui::Modifiers::NONE);
        driver.run_settled();
        let undo_after = driver.state().app.session().undo_depth();
        if undo_after != undo_before {
            failures.push(format!("reclick_fixed: DataTable DecimalFormat noop grew undo_depth {undo_before} -> {undo_after}"));
        }
    }

    // Live stepper immediately commits display_decimals without OK.
    {
        let mut app = UiApp::from_session(Session::from_document(doc));
        ui_cmd(&mut app, "ui.table.decimalFormat.open", json!({ "sheet_id": "ds-u3" })).unwrap();
        app.sync_views();
        let mut driver = make_guard_driver(app);
        driver.run_settled();
        driver.click_widget_id("dialog.table.decimal_format.decimals.inc").unwrap();
        driver.run_settled();
        let dec_after_inc = match &driver.state().app.document().data_sheet(&SheetId::new("ds-u3")).unwrap().archetype {
            TableArchetype::Column(c) => c.data_sets[0].display_decimals,
            _ => None,
        };
        if dec_after_inc != Some(4) {
            failures.push(format!("step_inc: expected live display_decimals Some(4), got {dec_after_inc:?}"));
        }
        driver.click_widget_id("dialog.table.decimal_format.decimals.dec").unwrap();
        driver.run_settled();
        let dec_after_dec = match &driver.state().app.document().data_sheet(&SheetId::new("ds-u3")).unwrap().archetype {
            TableArchetype::Column(c) => c.data_sets[0].display_decimals,
            _ => None,
        };
        if dec_after_dec != Some(3) {
            failures.push(format!("step_dec: expected live display_decimals Some(3), got {dec_after_dec:?}"));
        }
        driver.press_egui_key(egui::Key::Escape, egui::Modifiers::NONE);
        driver.run_settled();
    }

    assert_zero_failures("decimal_format_datatable_noop", &failures);
}

#[test]
fn info_view_relink_and_convert_archetype_round2_guards() {
    use curvebook_doc::{ImportFilterSpec, ImportLinkSpec, ImportPlacementSpec, LinkSource, LinkedDataRegion, SheetCellRange, XlsxLinkTarget};
    let mut doc = ProjectDocument::new("Round2 Info Relink Convert").unwrap();
    let col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 3).unwrap();
    let mut ds = DataSheet::new("ds-1", "Linked Data", TableArchetype::Column(col)).unwrap();
    ds.linked_regions.push(LinkedDataRegion::new(
        "reg-xlsx",
        ImportLinkSpec {
            source: LinkSource::ExternalXlsx {
                path: String::from("/tmp/example.xlsx"),
                relative_path: None,
                target: XlsxLinkTarget::Table { table_name: String::from("ResultsTbl"), include_totals_row: true },
                skip_rows: 0,
                header_rows: 1,
                has_row_titles: false,
                fill_merged_cells: false,
            },
            filter: ImportFilterSpec::default(),
            placement: ImportPlacementSpec::default(),
        },
        SheetCellRange::new(CellCoord::new(0, 0, 0), CellCoord::new(2, 1, 0)),
        "example.xlsx · ResultsTbl",
        None,
    ));
    doc.add_data_sheet(ds).unwrap();
    let mut info = InfoSheet::new_preseeded("info-1", "Experiment Info").unwrap();
    info.constants = vec![InfoConstant { name: String::from("Conc_uM"), value: ConstantValue::Number(12.375), units: Some(String::from("uM")) }];
    doc.add_info_sheet(info).unwrap();
    let mut failures = Vec::new();

    // 1. InfoView inline constant Save & Enter untouched must NOT emit info.setConstant
    for use_enter in [false, true] {
        let mut app = UiApp::from_session(Session::from_document(doc.clone()));
        select_sheet_app_synced(&mut app, "info-1").unwrap();
        let undo_before = app.session().undo_depth();
        let mut driver = make_guard_driver(app);
        driver.run_settled();
        // First click selects row 0; second click opens the inline constant editor.
        driver.click_widget_id("info.const.0").unwrap();
        driver.run_settled();
        driver.click_widget_id("info.const.0").unwrap();
        driver.run_settled();
        if use_enter {
            driver.press_egui_key(egui::Key::Enter, egui::Modifiers::NONE);
            driver.run_settled();
        } else {
            driver.click_widget_id("info.const.editor_save").unwrap();
            driver.run_settled();
        }
        let undo_after = driver.state().app.session().undo_depth();
        if undo_after != undo_before {
            failures.push(format!(
                "InfoView constant {} untouched grew undo_depth {undo_before} -> {undo_after}",
                if use_enter { "Enter" } else { "Save" }
            ));
        }
    }

    // 2. Trailing Studio MetadataHooks Save Constant untouched must NOT emit info.setConstant
    {
        let mut app = UiApp::from_session(Session::from_document(doc.clone()));
        select_sheet_app_synced(&mut app, "info-1").unwrap();
        app.nav.inspector_open = true;
        app.egui_views.trailing_collapsed_rail = false;
        app.sync_views();
        let undo_before = app.session().undo_depth();
        let mut driver = make_guard_driver(app);
        driver.run_settled();
        scroll_inspector_to(&mut driver, "inspector.info.save_const").unwrap();
        driver.click_widget_id("inspector.info.save_const").unwrap();
        driver.run_settled();
        let undo_after = driver.state().app.session().undo_depth();
        if undo_after != undo_before {
            failures.push(format!("MetadataHooks Save Constant untouched grew undo_depth {undo_before} -> {undo_after}"));
        }
    }

    // 3. RelinkExternalSource untouched OK must NOT emit table.relinkSource
    {
        let mut app = UiApp::from_session(Session::from_document(doc.clone()));
        let modal =
            curvebook_ui_egui::egui_shell::app_modals::build_relink_external_source_modal(app.document(), &SheetId::new("ds-1"), Some("reg-xlsx"))
                .expect("relink modal");
        app.egui_views.app_modals.shell_action = Some(modal);
        app.sync_views();
        let undo_before = app.session().undo_depth();
        let mut driver = make_guard_driver(app);
        driver.run_settled();
        if let Err(err) = click_modal_action(&mut driver, "modal.ok", "RelinkExternalSource untouched OK") {
            failures.push(err);
        }
        let undo_after = driver.state().app.session().undo_depth();
        if undo_after != undo_before {
            failures.push(format!("RelinkExternalSource untouched OK grew undo_depth {undo_before} -> {undo_after}"));
        }
    }

    // 4. ConvertArchetype must disable unsupported Survival, PartsOfWhole, and Nested target radios
    {
        let mut app = UiApp::from_session(Session::from_document(doc));
        let doc_snap = app.document().clone();
        assert!(app.canvas_dialogs.open_convert_archetype(&doc_snap, &SheetId::new("ds-1")));
        app.sync_views();
        let mut driver = make_guard_driver(app);
        driver.run_settled();
        for wid in ["convert.target.survival", "convert.target.parts_of_whole", "convert.target.nested"] {
            scroll_modal_until_visible(&mut driver, wid);
            let entry = driver.frame_meta().find_by_widget_id(wid).cloned();
            if entry.as_ref().is_none_or(|e| e.enabled || e.disabled_reason.as_deref().is_none_or(str::is_empty)) {
                failures.push(format!("ConvertArchetype `{wid}` must be disabled with reason, got {entry:?}"));
            }
        }
        for wid in [
            "convert.target.xy",
            "convert.target.column",
            "convert.target.grouped",
            "convert.target.contingency",
            "convert.target.multiple_variables",
        ] {
            scroll_modal_until_visible(&mut driver, wid);
            if !driver.frame_meta().find_by_widget_id(wid).is_some_and(|e| e.enabled) {
                failures.push(format!("ConvertArchetype supported target `{wid}` must stay enabled"));
            }
        }
    }

    assert_zero_failures("info_relink_convert_round2", &failures);
}

#[test]
fn csv_export_dialog_excluded_mode_header_toggle_and_notice() {
    use curvebook_doc::{Cell, ColumnDesignHint, ColumnTable, DataSetColumn, DataSheet, SubcolumnMode, TableArchetype};
    use curvebook_ui_egui::dialogs_canvas::CsvExcludedExportMode;

    let mut doc = ProjectDocument::new("CSV Export R39.3").unwrap();
    let mut ds_a = DataSetColumn::new("Response", 2, 1).unwrap();
    ds_a.cells = vec![vec![Cell::number(1.0)], vec![Cell::excluded_number(2.5)]].into();
    let mut ds_b = DataSetColumn::new("Notes", 2, 1).unwrap();
    ds_b.cells = vec![vec![Cell::text("ok")], vec![Cell::excluded_text("QC")]].into();
    doc.data_sheets.push(
        DataSheet::new(
            SheetId::new("ds-mix"),
            "Mix",
            TableArchetype::Column(ColumnTable {
                subcolumn_mode: SubcolumnMode::Single,
                data_sets: vec![ds_a, ds_b],
                row_titles: Vec::new(),
                row_titles_expanded: false,
                design_hint: ColumnDesignHint::default(),
            }),
        )
        .unwrap(),
    );
    doc.active_sheet_id = Some(SheetId::new("ds-mix"));

    let mut app = UiApp::from_session(Session::from_document(doc));
    ui_cmd(&mut app, "ui.export.tableCsv.open", json!({ "sheet_id": "ds-mix" })).expect("open csv export dialog");
    app.sync_views();
    let mut driver = make_guard_driver(app);
    driver.run_settled();

    // Default: Marked selected, column titles included, no lossy notice.
    assert_eq!(driver.state().app.canvas_dialogs.csv_export.excluded_mode, CsvExcludedExportMode::Marked);
    assert!(driver.state().app.canvas_dialogs.csv_export.include_column_titles);
    assert!(driver.frame_meta().find_by_widget_id("csv_export.excluded_notice").is_none());
    assert!(driver.frame_meta().find_by_widget_id("csv_export.excluded_mode.marked").is_some_and(|e| e.role == "radio"));
    assert!(driver.frame_meta().find_by_widget_id("csv_export.include_column_titles").is_some_and(|e| e.role == "checkbox"));

    // Select Blank -> non-blocking notice reports 2 excluded cells and Export button remains enabled.
    scroll_modal_until_visible(&mut driver, "csv_export.excluded_mode.blank");
    assert!(driver.click_widget_id("csv_export.excluded_mode.blank").is_ok());
    driver.run_settled();
    let blank_notice = driver.frame_meta().find_by_widget_id("csv_export.excluded_notice").cloned().expect("blank notice");
    assert!(blank_notice.label.contains("2 excluded cells") && blank_notice.label.contains("blank fields"), "got {}", blank_notice.label);
    assert!(driver.frame_meta().find_by_widget_id("modal.ok").is_some_and(|e| e.enabled));

    // Select Plain value -> notice updates to plain values.
    scroll_modal_until_visible(&mut driver, "csv_export.excluded_mode.plain_value");
    assert!(driver.click_widget_id("csv_export.excluded_mode.plain_value").is_ok());
    driver.run_settled();
    let plain_notice = driver.frame_meta().find_by_widget_id("csv_export.excluded_notice").cloned().expect("plain notice");
    assert!(plain_notice.label.contains("2 excluded cells") && plain_notice.label.contains("plain values"), "got {}", plain_notice.label);

    // Toggle off column header titles and confirm state updates.
    scroll_modal_until_visible(&mut driver, "csv_export.include_column_titles");
    assert!(driver.click_widget_id("csv_export.include_column_titles").is_ok());
    driver.run_settled();
    assert_eq!(driver.state().app.canvas_dialogs.csv_export.excluded_mode, CsvExcludedExportMode::PlainValue);
    assert!(!driver.state().app.canvas_dialogs.csv_export.include_column_titles);
}

#[test]
fn insert_col_rows_popover_dismiss_and_submit_without_blocking_modal() {
    let mut app = UiApp::new();
    exec(&mut app, "sheet.createData", json!({ "sheet_id": "ins-pop", "kind": "column", "cols": 2, "rows": 3, "auto_graph": false })).unwrap();
    app.sync_views();
    let base_undo = app.session().undo_depth();
    let mut driver = make_guard_driver(app);
    driver.run_settled();

    // 1. Open via control_io: no blocking modal scrim (`ActiveModalKind::None`), anchored below ribbon.
    ui_cmd(&mut driver.state_mut().app, "ui.table.insertColumnOrRows.open", json!({})).unwrap();
    driver.state_mut().views = driver.state().app.egui_views.clone();
    driver.run_settled();
    assert_eq!(driver.state().app.active_modal_kind(), None);
    assert!(driver.state().views.app_modals.insert_col_rows_popover.is_some());
    assert!(driver.frame_meta().find_by_widget_id("popover.table.insert_col_rows").is_some());
    assert!(driver.frame_meta().find_by_widget_id("dialog.table.insert.mode.rows").is_some());
    assert!(driver.frame_meta().find_by_widget_id("dialog.table.insert.mode.column").is_some());

    // Dismiss via Escape -> closes with zero engine commands.
    let _ = driver.press_key("Escape", KeyModifiers::default());
    driver.run_settled();
    assert!(driver.state().views.app_modals.insert_col_rows_popover.is_none());
    assert_eq!(driver.state().app.session().undo_depth(), base_undo);
    assert_eq!(data_sheet(&driver.state().app, "ins-pop").unwrap().archetype.row_count(), 3);

    // 2. Reopen and dismiss via outside click -> closes with zero engine commands.
    ui_cmd(&mut driver.state_mut().app, "ui.table.insertColumnOrRows.open", json!({})).unwrap();
    driver.state_mut().views = driver.state().app.egui_views.clone();
    driver.run_settled();
    let pop_rect = driver.frame_meta().find_by_widget_id("popover.table.insert_col_rows").unwrap().clipped_rect;
    let _ = driver.click_at(egui::pos2(pop_rect.left() - 24.0, pop_rect.bottom() + 40.0));
    driver.run_settled();
    assert!(driver.state().views.app_modals.insert_col_rows_popover.is_none());
    assert_eq!(driver.state().app.session().undo_depth(), base_undo);

    // 3. Reopen, step row count to 2, submit -> inserts 2 rows and closes.
    ui_cmd(&mut driver.state_mut().app, "ui.table.insertColumnOrRows.open", json!({})).unwrap();
    driver.state_mut().views = driver.state().app.egui_views.clone();
    driver.run_settled();
    driver.click_widget_id("dialog.table.insert.row_count.inc").unwrap();
    driver.run_settled();
    driver.click_widget_id("dialog.table.insert.submit").unwrap();
    driver.run_settled();
    assert!(driver.state().views.app_modals.insert_col_rows_popover.is_none());
    assert_eq!(data_sheet(&driver.state().app, "ins-pop").unwrap().archetype.row_count(), 5);
}
