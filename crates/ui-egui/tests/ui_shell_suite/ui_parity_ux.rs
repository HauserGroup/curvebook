//! Wave 3 UX parity integration tests covering Navigator drag-reorder, Portfolio Gallery,
//! `F6`/`Shift+F6` pane focus cycling, `InfoSheet` command builders & `FloatingNote` collapse,
//! locale decimal-comma parsing/formatting, and subcolumn header/bio-unit helpers.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use crate::prelude::*;
use curvebook_ui_egui::grid_view::{biological_unit_label, format_cell_display, parse_localized_number_input, subcolumn_header_labels};
use curvebook_ui_egui::workspace_nav::{WorkspaceNavState, build_set_info_constant_command, build_set_info_notes_command};

fn make_xy_sheet(id: &str, title: &str) -> DataSheet {
    DataSheet::new(id, title, TableArchetype::Xy(XyTable::new(SubcolumnMode::RawReplicates(2), 1, 4).unwrap())).unwrap()
}

#[test]
fn navigator_drag_reorder_executes_and_undoes_end_to_end() {
    let mut doc = ProjectDocument::new("Navigator Reorder").unwrap();
    for (id, t) in [("d1", "First"), ("d2", "Second"), ("d3", "Third")] {
        doc.add_data_sheet(make_xy_sheet(id, t)).unwrap();
    }
    for (id, t) in [("info-1", "Info A"), ("info-2", "Info B")] {
        doc.add_info_sheet(InfoSheet::new_preseeded(id, t).unwrap()).unwrap();
    }

    let mut session = Session::from_document(doc);
    let mut nav = WorkspaceNavState::default();
    nav.sync_from_document(session.document());

    nav.begin_sheet_drag(SheetFolderKind::Data, "d1", 0);
    nav.update_sheet_hover(2);
    let (cmd, params) = nav.commit_sheet_drop_command().unwrap();
    assert_eq!((cmd, params.clone()), ("sheet.reorder", json!({ "folder": "Data", "from_index": 0, "to_index": 2 })));
    assert!(session.execute(cmd, params).unwrap().mutated);

    fn data_ids(s: &Session) -> Vec<&str> {
        s.document().data_sheets.iter().map(|d| d.id.as_str()).collect()
    }
    assert_eq!(data_ids(&session), vec!["d2", "d3", "d1"]);
    session.execute("edit.undo", json!({})).unwrap();
    assert_eq!(data_ids(&session), vec!["d1", "d2", "d3"]);
    session.execute("edit.redo", json!({})).unwrap();
    assert_eq!(data_ids(&session), vec!["d2", "d3", "d1"]);

    nav.begin_sheet_drag(SheetFolderKind::Data, "d2", 0);
    nav.update_sheet_hover(0);
    assert!(nav.commit_sheet_drop_command().is_none());

    nav.begin_sheet_drag(SheetFolderKind::Info, "info-2", 1);
    nav.update_sheet_hover(0);
    nav.cancel_sheet_drag();
    assert!(nav.commit_sheet_drop_command().is_none());

    nav.begin_sheet_drag(SheetFolderKind::Info, "info-2", 1);
    nav.update_sheet_hover(0);
    let (icmd, iparams) = nav.commit_sheet_drop_command().unwrap();
    session.execute(icmd, iparams).unwrap();
    assert_eq!(session.document().info_sheets.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(), vec!["info-2", "info-1"]);
}

#[test]
fn portfolio_gallery_populates_filters_and_multi_selects_for_batch_export() {
    let mut doc = ProjectDocument::new("Portfolio Gallery").unwrap();
    let (d1, d2) = (make_xy_sheet("d1", "Dose Response"), make_xy_sheet("d2", "Control"));
    let (g1, g2) = (GraphSheet::new_uninitialized_for_data("g1", &d1).unwrap(), GraphSheet::new_uninitialized_for_data("g2", &d2).unwrap());
    doc.add_data_sheet(d1).unwrap();
    doc.add_data_sheet(d2).unwrap();
    doc.add_info_sheet(InfoSheet::new_preseeded("info-1", "Protocol").unwrap()).unwrap();
    doc.add_result_sheet(
        ResultSheet::new(AnalysisSpec::new("res-1", "d1", AnalysisKind::DescriptiveStats(DescriptiveSpec::default())).unwrap()).unwrap(),
    )
    .unwrap();
    doc.add_graph_sheet(g1).unwrap();
    doc.add_graph_sheet(g2).unwrap();
    doc.add_layout_sheet(LayoutSheet::new("lay-1", "Figure 1", LayoutSpec::default()).unwrap()).unwrap();
    doc.active_sheet_id = Some(SheetId::from("g1"));

    let mut nav = WorkspaceNavState::default();
    assert!(!nav.gallery.open && nav.toggle_gallery() && nav.gallery.open);
    nav.sync_gallery(&doc);
    assert_eq!(nav.gallery.cards.len(), 7);
    assert!(nav.gallery.cards.iter().any(|c| c.sheet_id.as_str() == "g1" && c.active && !c.selected));

    nav.set_gallery_filter(Some(SheetFolderKind::Graphs), &doc);
    assert!(nav.gallery.cards.len() == 2 && nav.gallery.cards.iter().all(|c| c.folder == SheetFolderKind::Graphs));

    let (g1_id, g2_id, lay_id) = (SheetId::from("g1"), SheetId::from("g2"), SheetId::from("lay-1"));
    nav.select_gallery_card(&g1_id, false);
    assert!(nav.gallery.selected_ids.len() == 1 && nav.gallery.cards[0].selected && !nav.gallery.cards[1].selected);
    nav.select_gallery_card(&g2_id, true);
    assert_eq!(nav.selected_gallery_ids(), vec![g1_id.clone(), g2_id.clone()]);

    nav.set_gallery_filter(None, &doc);
    nav.select_gallery_card(&lay_id, true);
    assert_eq!(nav.gallery.selected_ids.len(), 3);
    nav.select_gallery_card(&g1_id, true);
    assert!(!nav.gallery.selected_ids.contains(&g1_id) && nav.gallery.selected_ids.len() == 2);

    doc.graph_sheets.retain(|g| g.id != g2_id);
    nav.sync_gallery(&doc);
    assert_eq!(nav.selected_gallery_ids(), vec![lay_id]);
    nav.clear_gallery_selection();
    assert!(nav.gallery.selected_ids.is_empty() && !nav.toggle_gallery());
}

#[test]
fn f6_and_shift_f6_cycle_workspace_panes_in_order() {
    let mut nav = WorkspaceNavState::default();
    assert_eq!(nav.active_pane, ActiveWorkspacePane::MainCanvasOrGrid);
    for (rev, expected) in [
        (false, ActiveWorkspacePane::Inspector),
        (false, ActiveWorkspacePane::FloatingNotes),
        (false, ActiveWorkspacePane::Navigator),
        (false, ActiveWorkspacePane::FamilyStrip),
        (false, ActiveWorkspacePane::MainCanvasOrGrid),
        (true, ActiveWorkspacePane::FamilyStrip),
        (true, ActiveWorkspacePane::Navigator),
        (true, ActiveWorkspacePane::FloatingNotes),
        (true, ActiveWorkspacePane::Inspector),
        (true, ActiveWorkspacePane::MainCanvasOrGrid),
    ] {
        assert_eq!(nav.cycle_focus_pane(rev), expected);
    }
}

#[test]
fn info_sheet_command_builders_and_floating_note_collapse_state() {
    let info_id = SheetId::from("info-1");
    let mut doc = ProjectDocument::new("Info & Notes").unwrap();
    doc.add_info_sheet(InfoSheet::new_preseeded(info_id.clone(), "Experiment Info").unwrap()).unwrap();
    let mut session = Session::from_document(doc);

    for (name, val, units) in [
        ("TempC", ConstantValue::Number(37.5), Some("C")),
        ("AssayDate", ConstantValue::Date("2026-11-13".into()), None),
        ("Lot", ConstantValue::Text("LC-402".into()), None),
    ] {
        let cmd = build_set_info_constant_command(&info_id, name, &val, units);
        session.execute(&cmd.command_id, cmd.params).unwrap();
    }
    for (text, append) in [("# Assay Log", false), ("- Equilibrated 10 min", true)] {
        let cmd = build_set_info_notes_command(&info_id, text, append);
        session.execute(&cmd.command_id, cmd.params).unwrap();
    }

    let info = session.document().info_sheet(&info_id).unwrap();
    assert_eq!(info.notes_markdown, "# Assay Log\n- Equilibrated 10 min");
    assert_eq!(
        info.constants.iter().find(|c| c.name == "TempC").map(|c| (&c.value, c.units.as_deref())),
        Some((&ConstantValue::Number(37.5), Some("C")))
    );
    assert_eq!(info.constants.iter().find(|c| c.name == "AssayDate").map(|c| &c.value), Some(&ConstantValue::Date("2026-11-13".into())));
    assert_eq!(info.constants.iter().find(|c| c.name == "Lot").map(|c| &c.value), Some(&ConstantValue::Text("LC-402".into())));

    let mut nav = WorkspaceNavState::default();
    assert!(
        !nav.is_floating_note_collapsed("note-1")
            && nav.toggle_floating_note("note-1")
            && nav.is_floating_note_collapsed("note-1")
            && !nav.is_floating_note_collapsed("note-2")
            && !nav.toggle_floating_note("note-1")
            && !nav.is_floating_note_collapsed("note-1")
    );
}

#[test]
fn locale_decimal_comma_parsing_and_formatting_preserve_formulas() {
    for loc in ["de", "fr", "es", "pl", "ru", "da"] {
        let preset = LocalePreset::for_locale(loc);
        assert_eq!(preset.decimal_separator, ',', "{loc}");
        for (cell, expected) in [
            (Cell::number(12.345), "12,345"),
            (Cell::number(-0.5), "-0,5"),
            (Cell::excluded_number(12.5), "12,5*"),
            (Cell::text("=A1*2,5"), "=A1*2,5"),
        ] {
            assert_eq!(format_cell_display(&cell, &preset), expected);
        }
        let pub_p = LocalePreset::publication(loc);
        assert_eq!(
            (format_cell_display(&Cell::number(-3.25), &pub_p).as_str(), parse_localized_number_input("\u{2212}3,25", &pub_p)),
            ("\u{2212}3,25", Some(-3.25))
        );
        for (raw, expected) in [
            ("12,345", Some(12.345)),
            ("-0,5", Some(-0.5)),
            ("1.234,5", Some(1234.5)),
            ("1\u{00a0}234,5", Some(1234.5)),
            ("1,5e-3", Some(0.0015)),
            ("=SUM(A1;B1)", None),
            ("=1,5+2,5", None),
            (" = 3,5 ", None),
            ("1,2,3", None),
            ("NaN", None),
            ("inf", None),
        ] {
            assert_eq!(parse_localized_number_input(raw, &preset), expected, "{loc}:{raw}");
        }
    }
    for loc in ["en", "ja", "ar", "he"] {
        let preset = LocalePreset::for_locale(loc);
        assert_eq!((preset.decimal_separator, format_cell_display(&Cell::number(12.5), &preset).as_str()), ('.', "12.5"));
        for (raw, expected) in [("12.5", Some(12.5)), ("1,234.5", Some(1234.5)), ("12,5", None), ("=A1*1.5", None)] {
            assert_eq!(parse_localized_number_input(raw, &preset), expected, "{loc}:{raw}");
        }
    }
}

#[test]
fn subcolumn_headers_and_biological_unit_badges_cover_nested_and_xy() {
    let cases: Vec<(TableArchetype, usize, Vec<&str>, Option<&str>)> = vec![
        (TableArchetype::Nested(NestedTable::new(2, 3, 4).unwrap()), 0, vec!["A:1", "A:2", "A:3"], Some("3 bio units")),
        (TableArchetype::Nested(NestedTable::new(2, 3, 4).unwrap()), 1, vec!["B:1", "B:2", "B:3"], Some("3 bio units")),
        (TableArchetype::Nested(NestedTable::new(2, 3, 4).unwrap()), 2, vec![], None),
        (TableArchetype::Nested(NestedTable::new(1, 1, 2).unwrap()), 0, vec!["A:1"], Some("1 bio unit")),
        (TableArchetype::Xy(XyTable::new(SubcolumnMode::RawReplicates(3), 2, 4).unwrap()), 0, vec!["Y1", "Y2", "Y3"], Some("3 replicates")),
        (TableArchetype::Xy(XyTable::new(SubcolumnMode::RawReplicates(3), 2, 4).unwrap()), 5, vec![], None),
        (TableArchetype::Xy(XyTable::new(SubcolumnMode::MeanSdN, 1, 4).unwrap()), 0, vec!["Mean", "SD", "N"], Some("Mean / SD / N")),
        (TableArchetype::Xy(XyTable::new(SubcolumnMode::Single, 1, 4).unwrap()), 0, vec!["Y"], None),
    ];
    for (arch, col, hdrs, badge) in cases {
        assert_eq!(subcolumn_header_labels(&arch, col), hdrs);
        assert_eq!(biological_unit_label(&arch, col).as_deref(), badge);
    }
}

#[test]
fn excluded_source_indicator_parity_across_result_sheet_table_inspector_and_undo_redo() {
    use curvebook_doc::{ColumnDesignHint, ColumnTable};
    use curvebook_ui_egui::UiApp;
    use curvebook_ui_egui::interaction::ViewportMetrics;

    use crate::common::make_shell_driver;

    // Build a 3-column table (A, B, C) with 4 rows each.
    let mut tbl = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 3, 4).unwrap();
    for (col_idx, (title, vals)) in
        [("Ctrl", [10.0, 11.0, 12.0, 13.0]), ("Tx", [20.0, 21.0, 22.0, 23.0]), ("Extra", [30.0, 31.0, 32.0, 33.0])].into_iter().enumerate()
    {
        tbl.data_sets[col_idx].title = String::from(title);
        for (row_idx, val) in vals.into_iter().enumerate() {
            tbl.data_sets[col_idx].cells[row_idx][0] = Cell::number(val);
        }
    }
    let ds_id = SheetId::new("col-ind");
    let mut doc = ProjectDocument::new("Excluded Indicator Parity").unwrap();
    doc.add_data_sheet(DataSheet::new(ds_id.clone(), "Groups", TableArchetype::Column(tbl)).unwrap()).unwrap();
    doc.active_sheet_id = Some(ds_id.clone());

    let mut app = UiApp::from_session(Session::from_document(doc));
    app.egui_views.trailing_collapsed_rail = false;
    // Run TwoGroupComparison (analyzes columns 0 and 1 by default; ignores column 2).
    let _ = app.execute_command("analysis.run", json!({ "source_sheet_id": ds_id.as_str(), "kind": "unpaired_t" })).unwrap();
    let res_id = app.document().result_sheets[0].id.clone();

    let mut driver = make_shell_driver(app, ViewportMetrics::new(1440.0, 900.0, 1.0));

    // 1. Absent when 0 excluded on both Result sheet and Table Inspector.
    driver.state_mut().app.execute_command("sheet.select", json!({ "sheet_id": res_id.as_str() })).unwrap();
    driver.run_settled();
    assert!(
        driver.frame_meta().find_by_widget_id("result.excluded_source_indicator").is_none(),
        "result pill must be hidden when 0 cells are excluded"
    );

    driver.state_mut().app.execute_command("sheet.select", json!({ "sheet_id": ds_id.as_str() })).unwrap();
    driver.run_settled();
    assert!(
        driver.frame_meta().find_by_widget_id("inspector.table.excluded_count_indicator").is_none(),
        "table inspector pill must be hidden when 0 cells are excluded"
    );

    // 2. Exclusion outside analyzed columns (column 2): shows on Table Inspector ONLY, hidden on Result sheet.
    driver
        .state_mut()
        .app
        .execute_command(
            "table.excludeCells",
            json!({ "sheet_id": ds_id.as_str(), "cells": [{ "row": 0, "col": 2, "subcol": 0 }], "excluded": true }),
        )
        .unwrap();
    driver.run_settled();
    let insp_pill = driver
        .frame_meta()
        .find_by_widget_id("inspector.table.excluded_count_indicator")
        .expect("table inspector pill must appear when any table cell is excluded");
    assert_eq!(insp_pill.value, Some(json!(1)));

    driver.state_mut().app.execute_command("sheet.select", json!({ "sheet_id": res_id.as_str() })).unwrap();
    driver.run_settled();
    assert!(
        driver.frame_meta().find_by_widget_id("result.excluded_source_indicator").is_none(),
        "result pill must remain hidden when exclusion is outside analyzed columns"
    );

    // 3. Exclude a cell inside analyzed column 0: Result pill appears with scoped=1, whole_source=2.
    driver
        .state_mut()
        .app
        .execute_command(
            "table.excludeCells",
            json!({ "sheet_id": ds_id.as_str(), "cells": [{ "row": 1, "col": 0, "subcol": 0 }], "excluded": true }),
        )
        .unwrap();
    driver.run_settled();
    let res_pill =
        driver.frame_meta().find_by_widget_id("result.excluded_source_indicator").expect("result pill must appear when analyzed cell is excluded");
    assert_eq!(res_pill.value, Some(json!({ "scoped": 1, "whole_source": 2 })));
    assert!(res_pill.label.contains("1"));

    // Table Inspector pill reflects whole-table total (2) via the shared cache.
    driver.state_mut().app.execute_command("sheet.select", json!({ "sheet_id": ds_id.as_str() })).unwrap();
    driver.run_settled();
    let insp_pill_2 = driver
        .frame_meta()
        .find_by_widget_id("inspector.table.excluded_count_indicator")
        .expect("table inspector pill must show whole-table count 2");
    assert_eq!(insp_pill_2.value, Some(json!(2)));
    assert_eq!(driver.state().views.excluded_cell_counts.per_sheet.get(&ds_id), Some(&2));

    // 4. Undo/Redo refreshes the shared cache cleanly.
    driver.state_mut().app.execute_command("sheet.select", json!({ "sheet_id": res_id.as_str() })).unwrap();
    driver.state_mut().app.execute_command("edit.undo", json!({})).unwrap();
    driver.run_settled();
    assert!(
        driver.frame_meta().find_by_widget_id("result.excluded_source_indicator").is_none(),
        "result pill must clear after undoing analyzed-column exclusion"
    );
    assert_eq!(driver.state().views.excluded_cell_counts.per_sheet.get(&ds_id), Some(&1));

    driver.state_mut().app.execute_command("edit.redo", json!({})).unwrap();
    driver.run_settled();
    let res_pill_redo = driver
        .frame_meta()
        .find_by_widget_id("result.excluded_source_indicator")
        .expect("result pill must reappear after redoing analyzed-column exclusion");
    assert_eq!(res_pill_redo.value, Some(json!({ "scoped": 1, "whole_source": 2 })));

    // 5. Restore all excluded cells: both pills clear.
    driver
        .state_mut()
        .app
        .execute_command(
            "table.excludeCells",
            json!({
                "sheet_id": ds_id.as_str(),
                "cells": [{ "row": 0, "col": 2, "subcol": 0 }, { "row": 1, "col": 0, "subcol": 0 }],
                "excluded": false
            }),
        )
        .unwrap();
    driver.run_settled();
    assert!(driver.frame_meta().find_by_widget_id("result.excluded_source_indicator").is_none());

    driver.state_mut().app.execute_command("sheet.select", json!({ "sheet_id": ds_id.as_str() })).unwrap();
    driver.run_settled();
    assert!(driver.frame_meta().find_by_widget_id("inspector.table.excluded_count_indicator").is_none());
}

#[test]
fn excluded_source_indicator_traces_chained_and_multi_source_pipelines() {
    use curvebook_doc::{ColumnDesignHint, ColumnTable, HookSource, NormalizeAnchor, TransformAnalysisSpec};
    use curvebook_ui_egui::UiApp;
    use curvebook_ui_egui::interaction::ViewportMetrics;

    use crate::common::make_shell_driver;

    // 1. Chained pipeline: DataSheet (1 excluded cell) -> Transform ResultSheet -> DescriptiveStats ResultSheet.
    let mut tbl1 = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 4).unwrap();
    for c in 0..2 {
        for r in 0..4 {
            tbl1.data_sets[c].cells[r][0] = Cell::number(((c + 1) * 10 + r) as f64);
        }
    }
    tbl1.data_sets[0].cells[0][0] = Cell::excluded_number(10.0);

    // Second source DataSheet (2 excluded cells) for multi-source hooked reference.
    let mut tbl2 = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, 3).unwrap();
    tbl2.data_sets[0].cells[0][0] = Cell::excluded_number(100.0);
    tbl2.data_sets[0].cells[1][0] = Cell::excluded_number(200.0);
    tbl2.data_sets[0].cells[2][0] = Cell::number(300.0);

    let ds1_id = SheetId::new("ds-chain-1");
    let ds2_id = SheetId::new("ds-hook-2");
    let mut doc = ProjectDocument::new("Chained & Multi-Source Exclusions").unwrap();
    doc.add_data_sheet(DataSheet::new(ds1_id.clone(), "Primary", TableArchetype::Column(tbl1)).unwrap()).unwrap();
    doc.add_data_sheet(DataSheet::new(ds2_id.clone(), "Reference", TableArchetype::Column(tbl2)).unwrap()).unwrap();

    // Result 1: Transform on ds1 with a hooked anchor referencing ds2 (multi-source!).
    let rs1_spec = AnalysisSpec::new(
        "res-chain-1",
        ds1_id.clone(),
        AnalysisKind::Transform(TransformAnalysisSpec::Normalize {
            zero_anchor: NormalizeAnchor::FixedValue(0.0),
            hundred_anchor: NormalizeAnchor::Hooked(HookSource::ColumnTitleValue { data_sheet_id: ds2_id.clone(), data_set_index: 0 }),
            output_percent: true,
            per_data_set: true,
        }),
    )
    .unwrap();
    let rs1 = ResultSheet::new(rs1_spec).unwrap();
    let rs1_id = rs1.id.clone();
    doc.add_result_sheet(rs1).unwrap();

    // Result 2: Downstream analysis chained onto Result 1 (DataSheet -> ResultSheet -> ResultSheet).
    let rs2_spec = AnalysisSpec::new("res-chain-2", rs1_id.clone(), AnalysisKind::DescriptiveStats(DescriptiveSpec::default())).unwrap();
    let rs2 = ResultSheet::new(rs2_spec).unwrap();
    let rs2_id = rs2.id.clone();
    doc.add_result_sheet(rs2).unwrap();

    doc.active_sheet_id = Some(rs2_id.clone());

    let app = UiApp::from_session(Session::from_document(doc));
    let mut driver = make_shell_driver(app, ViewportMetrics::new(1440.0, 900.0, 1.0));
    driver.run_settled();

    // Chained downstream ResultSheet must trace through rs1 to both ds1 (1 excluded) and ds2 (2 excluded) => total 3.
    let pill = driver.frame_meta().find_by_widget_id("result.excluded_source_indicator").expect("chained multi-source result pill must appear");
    assert_eq!(pill.value, Some(json!({ "scoped": 3, "whole_source": 3 })));
    assert!(pill.label.contains("3"));
}

#[test]
fn result_banners_and_notes_are_quiet_non_prescriptive_and_stay_dismissed() {
    use curvebook_doc::{
        ChecklistItem, ChecklistStatus, CiBound, ColumnDesignHint, ColumnTable, ResultCell, ResultStatus, ResultTab, ResultTabKind, TwoGroupMethod,
        TwoGroupSpec,
    };
    use curvebook_ui_egui::{UiApp, ViewportMetrics};

    use crate::common::make_shell_driver;

    // 1. Non-NL ambiguity callout is dismissible and stays dismissed across frames and sheet switches (SP10.3).
    let mut tbl = ColumnTable::new(ColumnDesignHint::default(), 2, 4).unwrap();
    tbl.data_sets[0].title = String::from("Ctrl");
    tbl.data_sets[1].title = String::from("Drug");
    for r in 0..4 {
        tbl.data_sets[0].cells[r][0] = Cell::number(10.0 + r as f64);
        tbl.data_sets[1].cells[r][0] = Cell::number(14.0 + r as f64);
    }
    let ds_id = SheetId::new("ds-quiet");
    let mut doc = ProjectDocument::new("Result Note Quietness").unwrap();
    doc.add_data_sheet(DataSheet::new(ds_id.clone(), "Assay", TableArchetype::Column(tbl)).unwrap()).unwrap();

    let mut ambig_res = ResultSheet::new(
        AnalysisSpec::new(
            "res-ambig",
            ds_id.clone(),
            AnalysisKind::TwoGroupComparison(TwoGroupSpec { method: TwoGroupMethod::WelchT, ..Default::default() }),
        )
        .unwrap(),
    )
    .unwrap();
    ambig_res.status = ResultStatus::UpToDate;
    ambig_res.tabs.push(ResultTab {
        id: String::from("summary"),
        title: String::from("Summary"),
        kind: ResultTabKind::MainSummary,
        column_headers: vec![String::from("Estimate")],
        row_labels: vec![String::from("95% CI")],
        rows: vec![vec![ResultCell::ConfidenceInterval { lower: CiBound::Open, upper: CiBound::Finite(2.0) }]],
        footnotes: vec![],
    });
    let ambig_id = ambig_res.id.clone();
    doc.add_result_sheet(ambig_res).unwrap();

    let mut warn_res = ResultSheet::new(
        AnalysisSpec::new(
            "res-warn",
            ds_id.clone(),
            AnalysisKind::TwoGroupComparison(TwoGroupSpec { method: TwoGroupMethod::UnpairedT, ..Default::default() }),
        )
        .unwrap(),
    )
    .unwrap();
    warn_res.status = ResultStatus::UpToDate;
    warn_res.checklist.push(ChecklistItem {
        assumption: String::from("Normality check!"),
        status: ChecklistStatus::Warn,
        explanation: String::from("You should be careful! Consider switching to Mann-Whitney U!"),
        diagnostic_metric: Some(String::from("W = 0.81, P = 0.02")),
        remediation: None,
    });
    let warn_id = warn_res.id.clone();
    doc.add_result_sheet(warn_res).unwrap();

    doc.active_sheet_id = Some(ambig_id.clone());
    let app = UiApp::from_session(Session::from_document(doc));
    let mut driver = make_shell_driver(app, ViewportMetrics::new(1440.0, 900.0, 1.0));
    driver.run_settled();

    assert!(driver.frame_meta().find_by_widget_id("result.ambiguity_callout").is_some(), "ambiguity callout should appear before dismiss");
    assert!(driver.frame_meta().find_by_widget_id("result.ambiguity_callout.dismiss").is_some(), "ambiguity callout must be dismissible");
    driver.click_widget_id("result.ambiguity_callout.dismiss").unwrap();
    driver.run_settled();
    assert!(driver.frame_meta().find_by_widget_id("result.ambiguity_callout").is_none(), "ambiguity callout must disappear after dismiss");

    // Switch away to warn_id and back to ambig_id: dismissed state must persist.
    driver.state_mut().app.execute_command("sheet.select", json!({ "sheet_id": warn_id.as_str() })).unwrap();
    driver.run_settled();
    let banner = driver.frame_meta().find_by_widget_id("result.diagnostic_banner").expect("warn banner should appear");
    let lower = banner.label.to_ascii_lowercase();
    assert!(
        !banner.label.contains('!') && !lower.contains("you should") && !lower.contains("be careful") && !lower.contains("mann-whitney"),
        "result banner must be quiet and non-prescriptive: {}",
        banner.label
    );
    driver.click_widget_id("result.diagnostic_banner.dismiss").unwrap();
    driver.run_settled();
    assert!(driver.frame_meta().find_by_widget_id("result.diagnostic_banner").is_none(), "warn banner must stay dismissed");

    driver.state_mut().app.execute_command("sheet.select", json!({ "sheet_id": ambig_id.as_str() })).unwrap();
    driver.run_settled();
    assert!(
        driver.frame_meta().find_by_widget_id("result.ambiguity_callout").is_none(),
        "dismissed ambiguity callout must stay dismissed after switching sheets"
    );
}

#[test]
fn portfolio_gallery_sort_and_filter_dropdown_options_expose_accesskit_listbox_options() {
    let mut app = ShellFixture::rich_workspace_app();
    app.nav.gallery.open = true;
    app.sync_views();
    let mut driver = make_shell_driver(app, ViewportMetrics::new(1440.0, 900.0, 1.0));
    driver.run_settled();

    // Sort dropdown options must emit AccessKit Role::ListBoxOption with label and selected state.
    driver.click_widget_id("gallery.sort").expect("open gallery.sort");
    let sort_tree = driver.accesskit_tree().expect("sort AccessKit tree");
    let sort_opts: Vec<_> = driver.frame_meta().entries.iter().filter(|e| e.widget_id.starts_with("gallery.sort.")).collect();
    assert!(sort_opts.len() >= 3, "expected sort dropdown options");
    let mut sort_selected_count = 0usize;
    for opt in &sort_opts {
        let (_, ak) = sort_tree.nodes.iter().find(|(id, _)| *id == opt.accesskit_id).expect("sort option AccessKit node");
        assert_eq!(ak.role(), egui::accesskit::Role::ListBoxOption, "sort option `{}` must use Role::ListBoxOption", opt.widget_id);
        assert!(ak.label().is_some_and(|l| !l.trim().is_empty()), "sort option `{}` must have non-empty AccessKit label", opt.widget_id);
        if ak.is_selected() == Some(true) {
            sort_selected_count += 1;
        }
    }
    assert_eq!(sort_selected_count, 1, "exactly one sort option must report selected=true in AccessKit");
    driver.press_egui_key(egui::Key::Escape, egui::Modifiers::NONE);

    // Filter dropdown options must emit AccessKit Role::ListBoxOption with label and selected state.
    driver.click_widget_id("gallery.filter").expect("open gallery.filter");
    let filter_tree = driver.accesskit_tree().expect("filter AccessKit tree");
    let filter_opts: Vec<_> = driver.frame_meta().entries.iter().filter(|e| e.widget_id.starts_with("gallery.filter.")).collect();
    assert_eq!(filter_opts.len(), 6, "expected 6 gallery filter options");
    let mut filter_selected_count = 0usize;
    for opt in &filter_opts {
        let (_, ak) = filter_tree.nodes.iter().find(|(id, _)| *id == opt.accesskit_id).expect("filter option AccessKit node");
        assert_eq!(ak.role(), egui::accesskit::Role::ListBoxOption, "filter option `{}` must use Role::ListBoxOption", opt.widget_id);
        assert!(ak.label().is_some_and(|l| !l.trim().is_empty()), "filter option `{}` must have non-empty AccessKit label", opt.widget_id);
        if ak.is_selected() == Some(true) {
            filter_selected_count += 1;
        }
    }
    assert_eq!(filter_selected_count, 1, "exactly one filter option must report selected=true in AccessKit");
}
