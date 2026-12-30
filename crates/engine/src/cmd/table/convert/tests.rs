//! Regression tests for `F4`–`F11` and `F14`: delete-column/delete-row poisoning, XY
//! `Multivariate` & MV `NonlinearRegression` remapping, cross-sheet/result-primary graphs,
//! `LayoutItem::LiveTable` & `EmbeddedResultTable` remapping, layout hook fields, unindexed result
//! scalar hooks, and `table.importCsv` replace/append remapping.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use curvebook_doc::{
    AnalysisKind, BracketLabelMode, BracketStyle, ColumnDesignHint, ColumnTable, DataSheet, EmbeddedTableStyle, EquationDisplayMode, GraphAnnotation,
    GraphSheet, LayoutItem, LayoutSheet, LayoutSpec, MultiplicityMethod, PairwiseBracketSpec, ParameterRule, ParameterScope, RectPt, ResultStatus,
    SheetId, TableArchetype,
};
use serde_json::{Value, json};

use crate::{ErrorCode, Session};

fn ok(s: &mut Session, cmd: &str, params: Value) -> crate::CommandOutcome {
    s.execute(cmd, params).unwrap_or_else(|e| panic!("command `{cmd}` failed: {e}"))
}

#[test]
fn f4_f5_delete_columns_poisons_deleted_refs_and_guards_curve_and_xy_ancova_indices() {
    // 1. XY Ancova with explicit selected_data_sets + Dunnett control: deleting col 0 shifts
    //    control position cleanly; deleting the control column itself poisons it OOB!
    let mut s = Session::new();
    ok(&mut s, "sheet.createData", json!({ "sheet_id": "xy", "kind": "xy", "cols": 4, "rows": 6 }));
    ok(&mut s, "table.setTitles", json!({ "sheet_id": "xy", "x_title": "Dose", "titles": ["Alfa", "Bravo", "Carla", "Delta"] }));
    ok(&mut s, "table.setXCells", json!({ "sheet_id": "xy", "start_row": 0, "values": [1, 2, 3, 4, 5, 6] }));
    for r in 0..6 {
        for c in 0..4 {
            ok(&mut s, "table.setCell", json!({ "sheet_id": "xy", "row": r, "col": c, "value": 10.0 + (r + 1) as f64 * 2.0 + (c * 5) as f64 }));
        }
    }
    ok(
        &mut s,
        "stats.run",
        json!({
            "sheet_id": "anc",
            "source_sheet_id": "xy",
            "kind": "ancova",
            "selected_data_sets": [0, 1, 2, 3],
            "multiplicity": "dunnett",
            "control_column": 2
        }),
    );
    assert_eq!(s.document().result_sheet(&SheetId::new("anc")).unwrap().status, ResultStatus::UpToDate);
    assert!(s.document().result_sheet(&SheetId::new("anc")).unwrap().pairwise_comparisons.iter().all(|c| c.label_b == "Carla"));

    // Delete col 0 ("Alfa"): selected_data_sets shrinks to [0, 1, 2] ("Bravo", "Carla", "Delta"),
    // so Dunnett control_column must move from 2 -> 1 (still "Carla")!
    ok(&mut s, "table.deleteColumns", json!({ "sheet_id": "xy", "col": 0 }));
    let anc = s.document().result_sheet(&SheetId::new("anc")).unwrap();
    assert_eq!(anc.status, ResultStatus::UpToDate);
    assert!(anc.pairwise_comparisons.iter().all(|c| c.label_b == "Carla"), "XY Ancova control must stay on Carla: {:?}", anc.pairwise_comparisons);

    // Delete col 1 ("Carla" itself): must poison control_column and FAIL instead of clamping to col 0!
    let del_ctrl = ok(&mut s, "table.deleteColumns", json!({ "sheet_id": "xy", "col": 1 }));
    assert!(del_ctrl.warnings.iter().any(|w| w.contains("Carla")), "expected warning naming Carla: {:?}", del_ctrl.warnings);
    assert!(matches!(s.document().result_sheet(&SheetId::new("anc")).unwrap().status, ResultStatus::Failed { .. }));

    // 2. Unselected wide TwoGroupComparison: deleting col 0 must FAIL instead of shifting to cols 1 & 2!
    let mut s2 = Session::new();
    ok(&mut s2, "sheet.createData", json!({ "sheet_id": "c", "kind": "column", "cols": 3, "rows": 4 }));
    ok(&mut s2, "table.setTitles", json!({ "sheet_id": "c", "titles": ["Ctrl", "DrugA", "DrugB"] }));
    for r in 0..4 {
        for c in 0..3 {
            ok(&mut s2, "table.setCell", json!({ "sheet_id": "c", "row": r, "col": c, "value": (c * 10 + r + 1) as f64 }));
        }
    }
    ok(&mut s2, "stats.run", json!({ "sheet_id": "tt", "source_sheet_id": "c", "kind": "unpaired_t" }));
    ok(
        &mut s2,
        "transform.run",
        json!({ "sheet_id": "norm", "source_sheet_id": "c", "kind": "normalize", "zero_anchor": { "ControlColumnMean": { "column": 0 } } }),
    );
    let out = ok(&mut s2, "table.deleteColumns", json!({ "sheet_id": "c", "col": 0 }));
    assert!(out.warnings.iter().any(|w| w.contains("Ctrl")), "expected warning naming Ctrl: {:?}", out.warnings);
    assert!(matches!(s2.document().result_sheet(&SheetId::new("tt")).unwrap().status, ResultStatus::Failed { .. }));
    assert!(matches!(s2.document().result_sheet(&SheetId::new("norm")).unwrap().status, ResultStatus::Failed { .. }));

    // 3. MV NonlinearRegression with mv_group_columns + curve-indexed selected_data_sets: deleting
    //    unrelated col 0 must NOT shift selected_data_sets!
    let mut s3 = Session::new();
    ok(&mut s3, "sheet.createData", json!({ "sheet_id": "mv", "kind": "multiple_variables", "cols": 4, "rows": 8 }));
    ok(&mut s3, "table.setTitles", json!({ "sheet_id": "mv", "titles": ["Extra", "X", "Y", "Group"] }));
    for r in 0..8 {
        let g = if r < 4 { "Veh" } else { "Drug" };
        let x = (r % 4) as f64;
        let y = if r < 4 { 10.0 + 2.0 * x } else { 30.0 + 4.0 * x };
        ok(&mut s3, "table.setCell", json!({ "sheet_id": "mv", "row": r, "col": 0, "value": 99.0 }));
        ok(&mut s3, "table.setCell", json!({ "sheet_id": "mv", "row": r, "col": 1, "value": x }));
        ok(&mut s3, "table.setCell", json!({ "sheet_id": "mv", "row": r, "col": 2, "value": y }));
        ok(&mut s3, "table.setCell", json!({ "sheet_id": "mv", "row": r, "col": 3, "value": g }));
    }
    ok(
        &mut s3,
        "analysis.run",
        json!({
            "sheet_id": "fit",
            "source_sheet_id": "mv",
            "kind": "straight_line",
            "mv_x_columns": [1],
            "mv_y_column": 2,
            "mv_group_columns": [3],
            "selected_data_sets": [1],
            "profile_likelihood_ci": false
        }),
    );
    ok(&mut s3, "table.deleteColumns", json!({ "sheet_id": "mv", "col": 0 }));
    let fit = s3.document().result_sheet(&SheetId::new("fit")).unwrap();
    assert_eq!(fit.analysis.selected_data_sets, vec![1], "curve-indexed selected_data_sets must not shift on unrelated col delete");
    assert_eq!(fit.status, ResultStatus::UpToDate);
}

#[test]
fn f6_delete_rows_poisons_grouped_controls_and_contingency_nnt() {
    let mut s = Session::new();
    ok(&mut s, "sheet.createData", json!({ "sheet_id": "grp", "kind": "grouped", "cols": 2, "rows": 3, "replicates": 2 }));
    ok(&mut s, "table.setRowTitles", json!({ "sheet_id": "grp", "titles": ["R0", "R1", "CtrlRow"] }));
    ok(&mut s, "table.setTitles", json!({ "sheet_id": "grp", "titles": ["A", "B"] }));
    for r in 0..3 {
        for c in 0..2 {
            for sc in 0..2 {
                ok(
                    &mut s,
                    "table.setCell",
                    json!({ "sheet_id": "grp", "row": r, "col": c, "subcol": sc, "value": (r * 10 + c * 3 + sc + 1) as f64 }),
                );
            }
        }
    }
    ok(
        &mut s,
        "stats.run",
        json!({
            "sheet_id": "fac",
            "source_sheet_id": "grp",
            "kind": "two_way_anova",
            "control_factor": 0,
            "multiplicity": "dunnett",
            "control_column": 2
        }),
    );
    assert_eq!(s.document().result_sheet(&SheetId::new("fac")).unwrap().status, ResultStatus::UpToDate);

    let out = ok(&mut s, "table.deleteRows", json!({ "sheet_id": "grp", "rows": [2] }));
    assert!(out.warnings.iter().any(|w| w.contains("CtrlRow")), "expected warning naming CtrlRow: {:?}", out.warnings);
    assert!(
        matches!(s.document().result_sheet(&SheetId::new("fac")).unwrap().status, ResultStatus::Failed { .. }),
        "deleting Dunnett control row must fail instead of clamping to row 0"
    );

    // Contingency NNT treatment row deletion must poison instead of clearing to None.
    let mut sc = Session::new();
    ok(&mut sc, "sheet.createData", json!({ "sheet_id": "ct", "kind": "contingency", "cols": 2, "rows": 2 }));
    ok(&mut sc, "table.setRowTitles", json!({ "sheet_id": "ct", "titles": ["Placebo", "High"] }));
    ok(&mut sc, "table.setTitles", json!({ "sheet_id": "ct", "titles": ["Event", "None"] }));
    for (r, (a, b)) in [(10.0, 20.0), (20.0, 10.0)].into_iter().enumerate() {
        ok(&mut sc, "table.setCell", json!({ "sheet_id": "ct", "row": r, "col": 0, "value": a }));
        ok(&mut sc, "table.setCell", json!({ "sheet_id": "ct", "row": r, "col": 1, "value": b }));
    }
    ok(
        &mut sc,
        "stats.run",
        json!({ "sheet_id": "res-ct", "source_sheet_id": "ct", "kind": "chi_square", "nnt_treatment_row": 1, "nnt_outcome_column": 0 }),
    );
    let ct_del = ok(&mut sc, "table.deleteRows", json!({ "sheet_id": "ct", "rows": [1] }));
    assert!(ct_del.warnings.iter().any(|w| w.contains("High")), "expected warning naming High: {:?}", ct_del.warnings);
    assert!(matches!(sc.document().result_sheet(&SheetId::new("res-ct")).unwrap().status, ResultStatus::Failed { .. }));
}

#[test]
fn f7_xy_multivariate_and_mv_multi_y_nonlinear_remap_accurately() {
    // 1. XY PCA with selected_data_sets [0 (X), 1 (Y0)] and non-overlapping pcr_outcome_column = 2 (Y1).
    let mut s = Session::new();
    ok(&mut s, "sheet.createData", json!({ "sheet_id": "xy", "kind": "xy", "cols": 3, "rows": 6 }));
    ok(&mut s, "table.setTitles", json!({ "sheet_id": "xy", "x_title": "X", "titles": ["Y0", "Y1", "Y2"] }));
    ok(&mut s, "table.setXCells", json!({ "sheet_id": "xy", "start_row": 0, "values": [1, 2, 3, 4, 5, 6] }));
    for r in 0..6 {
        ok(&mut s, "table.setCell", json!({ "sheet_id": "xy", "row": r, "col": 0, "value": (r + 1) as f64 * 2.0 + (r % 2) as f64 }));
        ok(&mut s, "table.setCell", json!({ "sheet_id": "xy", "row": r, "col": 1, "value": (r + 1) as f64 * 3.0 + (r % 3) as f64 }));
        ok(&mut s, "table.setCell", json!({ "sheet_id": "xy", "row": r, "col": 2, "value": (r + 1) as f64 * 4.0 + (r % 5) as f64 }));
    }
    ok(
        &mut s,
        "stats.run",
        json!({
            "sheet_id": "pca",
            "source_sheet_id": "xy",
            "kind": "pca",
            "selected_data_sets": [0, 1],
            "pcr_outcome_column": 2
        }),
    );
    ok(&mut s, "table.insertColumn", json!({ "sheet_id": "xy", "at_col": 0, "title": "Lead" }));
    let pca = s.document().result_sheet(&SheetId::new("pca")).unwrap();
    assert_eq!(pca.analysis.selected_data_sets, vec![0, 2], "X=0 must stay 0 while Y0 shifts 1->2");
    if let AnalysisKind::Multivariate(curvebook_doc::MultivariateSpec::Pca { pcr_outcome_column, .. }) = &pca.analysis.kind {
        assert_eq!(*pcr_outcome_column, Some(3), "pcr_outcome_column Y1 must shift 2->3");
    } else {
        panic!("expected PCA");
    }

    // 2. MV NonlinearRegression with mv_y_columns (empty mv_group_columns) keeps VsControl &
    //    PerDatasetConstant curve-indexed across leading column insert.
    let mut sm = Session::new();
    ok(&mut sm, "sheet.createData", json!({ "sheet_id": "mv", "kind": "multiple_variables", "cols": 3, "rows": 5 }));
    ok(&mut sm, "table.setTitles", json!({ "sheet_id": "mv", "titles": ["Dose", "Y_Ctrl", "Y_Drug"] }));
    for r in 0..5 {
        let x = (r + 1) as f64;
        ok(&mut sm, "table.setCell", json!({ "sheet_id": "mv", "row": r, "col": 0, "value": x }));
        ok(&mut sm, "table.setCell", json!({ "sheet_id": "mv", "row": r, "col": 1, "value": 10.0 + 2.0 * x }));
        ok(&mut sm, "table.setCell", json!({ "sheet_id": "mv", "row": r, "col": 2, "value": 10.0 + 5.0 * x }));
    }
    ok(
        &mut sm,
        "analysis.run",
        json!({
            "sheet_id": "nl",
            "source_sheet_id": "mv",
            "kind": "straight_line",
            "mv_x_columns": [0],
            "mv_y_columns": [1, 2],
            "profile_likelihood_ci": false,
            "parameter_contrasts": { "family": { "VsControl": { "control_dataset_index": 0 } }, "adjustment": "Holm" }
        }),
    );
    let mut doc = sm.document().clone();
    if let Some(rs) = doc.result_sheet_mut(&SheetId::new("nl"))
        && let AnalysisKind::NonlinearRegression(nl) = &mut rs.analysis.kind
    {
        nl.parameter_rules.push(ParameterRule {
            name: String::from("YIntercept"),
            scope: ParameterScope::PerDatasetConstant(vec![(0, 10.0)]),
            initial_override: None,
            lower_bound: None,
            upper_bound: None,
        });
    }
    sm = Session::from_document(doc);

    ok(&mut sm, "table.insertColumn", json!({ "sheet_id": "mv", "at_col": 0, "title": "Unused" }));
    let nl_res = sm.document().result_sheet(&SheetId::new("nl")).unwrap();
    let AnalysisKind::NonlinearRegression(nl) = &nl_res.analysis.kind else { panic!("expected nl") };
    assert_eq!(nl.mv_x_columns, vec![1]);
    assert_eq!(nl.mv_y_columns, vec![2, 3]);
    assert_eq!(
        nl.parameter_contrasts.as_ref().map(|c| c.family),
        Some(curvebook_doc::CurveContrastFamily::VsControl { control_dataset_index: 0 }),
        "VsControl must remain curve 0"
    );
    assert!(
        nl.parameter_rules.iter().any(|r| matches!(&r.scope, ParameterScope::PerDatasetConstant(p) if p == &vec![(0, 10.0)])),
        "PerDatasetConstant must remain curve 0"
    );
}

#[test]
fn f8_f9_f10_f11_cross_sheet_equations_layouts_embedded_tables_and_unindexed_hooks() {
    let mut s = Session::new();
    ok(&mut s, "sheet.createData", json!({ "sheet_id": "d1", "kind": "column", "cols": 2, "rows": 4 }));
    ok(&mut s, "sheet.createData", json!({ "sheet_id": "d2", "kind": "column", "cols": 2, "rows": 4 }));
    ok(&mut s, "table.setTitles", json!({ "sheet_id": "d1", "titles": ["Ctrl", "Drug"] }));
    ok(&mut s, "table.setTitles", json!({ "sheet_id": "d2", "titles": ["Ref", "Test"] }));
    for r in 0..4 {
        ok(&mut s, "table.setCell", json!({ "sheet_id": "d1", "row": r, "col": 0, "value": 10.0 + r as f64 }));
        ok(&mut s, "table.setCell", json!({ "sheet_id": "d1", "row": r, "col": 1, "value": 20.0 + r as f64 }));
        ok(&mut s, "table.setCell", json!({ "sheet_id": "d2", "row": r, "col": 0, "value": 1.0 + r as f64 }));
        ok(&mut s, "table.setCell", json!({ "sheet_id": "d2", "row": r, "col": 1, "value": 5.0 + r as f64 }));
    }
    ok(&mut s, "stats.run", json!({ "sheet_id": "desc1", "source_sheet_id": "d1", "kind": "descriptive_stats" }));
    ok(&mut s, "stats.run", json!({ "sheet_id": "anova1", "source_sheet_id": "d1", "kind": "one_way_anova", "multiplicity": "tukey" }));
    ok(&mut s, "stats.run", json!({ "sheet_id": "anova2", "source_sheet_id": "d2", "kind": "one_way_anova", "multiplicity": "tukey" }));

    // Build a multi-sheet graph whose primary source is d2, carrying brackets & ModelEquation from
    // both d1 and d2, plus an EmbeddedResultTable with selected_cols and selected_rows, and a
    // LayoutSheet with LiveTables + row/col/shared-legend hooks (both indexed and unindexed).
    let mut doc = s.document().clone();
    let d2 = doc.data_sheet(&SheetId::new("d2")).unwrap().clone();
    let mut gs = GraphSheet::new_uninitialized_for_data("g-cross", &d2).unwrap();
    gs.spec.title = String::from("Mean={{result:desc1:Mean}} P={{result:anova1:P value}}");
    gs.spec.comparisons.push(PairwiseBracketSpec {
        result_sheet_id: SheetId::new("anova1"),
        group_a: 0,
        group_b: 1,
        style: BracketStyle::Square,
        label_mode: BracketLabelMode::NumericPOrQ,
        hide_if_non_significant: false,
        stroke_width_pt: 0.75,
        font_size_pt: 8.0,
        bracket_step_pt: None,
        cells: None,
    });
    gs.spec.comparisons.push(PairwiseBracketSpec {
        result_sheet_id: SheetId::new("anova2"),
        group_a: 0,
        group_b: 1,
        style: BracketStyle::Square,
        label_mode: BracketLabelMode::NumericPOrQ,
        hide_if_non_significant: false,
        stroke_width_pt: 0.75,
        font_size_pt: 8.0,
        bracket_step_pt: None,
        cells: None,
    });
    gs.spec.annotations.push(GraphAnnotation::ModelEquation {
        result_sheet_id: SheetId::new("desc1"),
        data_set_index: 0,
        mode: EquationDisplayMode::Substituted,
        bounds_pt: RectPt::new(10.0, 10.0, 80.0, 20.0),
        font_size_pt: 9.0,
        bordered: false,
    });
    gs.spec.annotations.push(GraphAnnotation::EmbeddedResultTable {
        result_sheet_id: SheetId::new("desc1"),
        tab_id: None,
        bounds_pt: RectPt::new(0.0, 0.0, 100.0, 50.0),
        selected_rows: Some(vec![0, 1]),
        selected_cols: Some(vec![0, 1]),
        style: EmbeddedTableStyle::default(),
    });
    doc.add_graph_sheet(gs).unwrap();

    let mut lspec = LayoutSpec {
        row_labels: vec![String::from("{{result:desc1:0:Mean}}")],
        col_labels: vec![String::from("{{result:desc1:Mean}}")],
        items: vec![
            LayoutItem::LiveTable {
                id: String::from("lt-data"),
                source_sheet_id: SheetId::new("d1"),
                tab_id: None,
                bounds_pt: RectPt::new(0.0, 0.0, 100.0, 50.0),
                selected_rows: Some(vec![0, 2]),
                selected_cols: Some(vec![0, 1]),
                style: EmbeddedTableStyle::default(),
            },
            LayoutItem::LiveTable {
                id: String::from("lt-res"),
                source_sheet_id: SheetId::new("desc1"),
                tab_id: None,
                bounds_pt: RectPt::new(0.0, 60.0, 100.0, 50.0),
                selected_rows: Some(vec![0, 1]),
                selected_cols: Some(vec![0, 1]),
                style: EmbeddedTableStyle::default(),
            },
        ],
        ..LayoutSpec::default()
    };
    lspec.shared_legend.title = Some(String::from("{{result:desc1:0:Mean}}"));
    doc.add_layout_sheet(LayoutSheet::new("lay1", "Lay 1", lspec).unwrap()).unwrap();
    s = Session::from_document(doc);

    // Insert leading column at 0 on d1:
    // - F8: anova1 bracket (d1) moves (0,1)->(1,2); anova2 bracket (d2) stays (0,1); desc1 ModelEquation moves 0->1.
    // - F9: DataSheet LiveTable lt-data selected_cols [0,1]->[1,2] immediately; once Lead has data
    //       and desc1's result tab gains leading header "Lead", EmbeddedResultTable & lt-res shift [0,1]->[1,2].
    // - F10 & F11: layout row/col/shared_legend hooks and unindexed {{result:desc1:Mean}} bind to 1, while {{result:anova1:P value}} stays unindexed!
    ok(&mut s, "table.insertColumn", json!({ "sheet_id": "d1", "at_col": 0, "title": "Lead" }));
    let g = s.document().graph_sheet(&SheetId::new("g-cross")).unwrap();
    assert_eq!(g.spec.title, "Mean={{result:desc1:1:Mean}} P={{result:anova1:P value}}");
    assert_eq!((g.spec.comparisons[0].group_a, g.spec.comparisons[0].group_b), (1, 2), "d1 bracket must remap");
    assert_eq!((g.spec.comparisons[1].group_a, g.spec.comparisons[1].group_b), (0, 1), "d2 bracket must NOT be corrupted by d1 edit");
    assert!(matches!(&g.spec.annotations[0], GraphAnnotation::ModelEquation { data_set_index: 1, .. }));

    let lay = s.document().layout_sheet(&SheetId::new("lay1")).unwrap();
    assert_eq!(lay.spec.row_labels[0], "{{result:desc1:1:Mean}}");
    assert_eq!(lay.spec.col_labels[0], "{{result:desc1:1:Mean}}");
    assert_eq!(lay.spec.shared_legend.title.as_deref(), Some("{{result:desc1:1:Mean}}"));
    assert!(matches!(&lay.spec.items[0], LayoutItem::LiveTable { selected_cols: Some(cols), .. } if cols == &vec![1, 2]));

    for r in 0..4 {
        ok(&mut s, "table.setCell", json!({ "sheet_id": "d1", "row": r, "col": 0, "value": 100.0 + r as f64 }));
    }
    let g_after_fill = s.document().graph_sheet(&SheetId::new("g-cross")).unwrap();
    assert!(
        matches!(&g_after_fill.spec.annotations[1], GraphAnnotation::EmbeddedResultTable { selected_cols: Some(cols), .. } if cols == &vec![1, 2]),
        "EmbeddedResultTable selected_cols must remap on result recalc: {:?}",
        g_after_fill.spec.annotations[1]
    );
    let lay_after_fill = s.document().layout_sheet(&SheetId::new("lay1")).unwrap();
    assert!(matches!(&lay_after_fill.spec.items[1], LayoutItem::LiveTable { selected_cols: Some(cols), .. } if cols == &vec![1, 2]));

    // Insert row at 0 on d1 -> LiveTable lt-data selected_rows [0, 2] shifts to [1, 3].
    ok(&mut s, "table.insertRows", json!({ "sheet_id": "d1", "at_row": 0, "count": 1 }));
    let lay_after_row = s.document().layout_sheet(&SheetId::new("lay1")).unwrap();
    assert!(matches!(&lay_after_row.spec.items[0], LayoutItem::LiveTable { selected_rows: Some(rows), .. } if rows == &vec![1, 3]));
}

#[test]
fn f14_import_csv_replace_remaps_rows_archetype_change_outbound_links_and_append_cols() {
    // 1. Grouped row-title reorder on replace: true keeps Dunnett row control on "Ctrl".
    let mut s = Session::new();
    ok(
        &mut s,
        "table.importCsv",
        json!({
            "sheet_id": "g",
            "archetype": "grouped",
            "replicates": 2,
            "has_row_titles": true,
            "csv": ",A,A,B,B\nCtrl,1,2,3,4\nTreated,10,12,20,22\n"
        }),
    );
    ok(
        &mut s,
        "stats.run",
        json!({
            "sheet_id": "fac",
            "source_sheet_id": "g",
            "kind": "two_way_anova",
            "control_factor": 0,
            "multiplicity": "dunnett",
            "control_column": 0
        }),
    );
    ok(
        &mut s,
        "table.importCsv",
        json!({
            "sheet_id": "g",
            "archetype": "grouped",
            "replicates": 2,
            "has_row_titles": true,
            "replace": true,
            "csv": ",A,A,B,B\nTreated,10,12,20,22\nCtrl,1,2,3,4\n"
        }),
    );
    let fac = s.document().result_sheet(&SheetId::new("fac")).unwrap();
    assert_eq!(fac.status, ResultStatus::UpToDate);
    let AnalysisKind::FactorialAnova(fspec) = &fac.analysis.kind else { panic!("expected factorial") };
    assert_eq!(fspec.multiplicity.method, MultiplicityMethod::Dunnett { control_column: 1 });

    // 2. Archetype change on replace: true poisons incompatible analyses & detaches outbound links
    //    (and rejects if an outbound linked sheet is frozen).
    let mut sa = Session::new();
    ok(&mut sa, "sheet.createData", json!({ "sheet_id": "src", "kind": "column", "cols": 2, "rows": 3 }));
    ok(&mut sa, "sheet.createData", json!({ "sheet_id": "dst", "kind": "column", "cols": 2, "rows": 3 }));
    for r in 0..3 {
        ok(&mut sa, "table.setCell", json!({ "sheet_id": "src", "row": r, "col": 0, "value": (r + 1) as f64 }));
        ok(&mut sa, "table.setCell", json!({ "sheet_id": "src", "row": r, "col": 1, "value": (r + 10) as f64 }));
    }
    ok(&mut sa, "stats.run", json!({ "sheet_id": "anova", "source_sheet_id": "src", "kind": "one_way_anova" }));
    ok(&mut sa, "table.pasteLink", json!({ "target_sheet_id": "dst", "source_sheet_id": "src", "start_row": 0, "start_col": 0 }));
    ok(&mut sa, "sheet.freeze", json!({ "sheet_id": "dst" }));
    let err = sa
        .execute("table.importCsv", json!({ "sheet_id": "src", "archetype": "xy", "replace": true, "csv": "X,Y\n1,2\n2,4\n3,6\n" }))
        .expect_err("frozen downstream linked sheet must block archetype-changing replace");
    assert_eq!(err.code, ErrorCode::FrozenSheet);

    ok(&mut sa, "sheet.unfreeze", json!({ "sheet_id": "dst" }));
    let rep_out = ok(&mut sa, "table.importCsv", json!({ "sheet_id": "src", "archetype": "xy", "replace": true, "csv": "X,Y\n1,2\n2,4\n3,6\n" }));
    assert!(matches!(sa.document().result_sheet(&SheetId::new("anova")).unwrap().status, ResultStatus::Failed { .. }));
    assert!(sa.document().data_sheet(&SheetId::new("dst")).unwrap().linked_regions.is_empty());
    assert!(rep_out.warnings.iter().any(|w| w.contains("Detached live link")));

    // 3. Non-replace AppendColumns locks unselected MultipleRowTTests so half-split doesn't drift.
    let mut sp = Session::new();
    ok(&mut sp, "sheet.createData", json!({ "sheet_id": "m", "kind": "column", "cols": 4, "rows": 3 }));
    for r in 0..3 {
        for c in 0..4 {
            ok(&mut sp, "table.setCell", json!({ "sheet_id": "m", "row": r, "col": c, "value": (c * 5 + r + 1) as f64 }));
        }
    }
    ok(&mut sp, "stats.run", json!({ "sheet_id": "mrt", "source_sheet_id": "m", "kind": "multiple_row_t_tests" }));
    ok(
        &mut sp,
        "table.importCsv",
        json!({ "sheet_id": "m", "replace": false, "mode": "append_columns", "has_header": false, "csv": "100,200\n101,201\n102,202\n" }),
    );
    let mrt = sp.document().result_sheet(&SheetId::new("mrt")).unwrap();
    assert_eq!(mrt.analysis.selected_data_sets, vec![0, 1, 2, 3], "AppendColumns must materialize original 4 columns");
}

#[test]
fn f9_embedded_result_table_partial_row_survival_and_in_place_rename() {
    use curvebook_doc::{AnalysisSpec, DescriptiveSpec, ResultSheet, ResultTab, ResultTabKind};
    let mut doc = curvebook_doc::ProjectDocument::new("Embedded Partial").unwrap();
    let rs = ResultSheet::new(AnalysisSpec::new("res-1", "d1", AnalysisKind::DescriptiveStats(DescriptiveSpec::default())).unwrap()).unwrap();
    doc.add_result_sheet(rs).unwrap();

    let ds = DataSheet::new("d1", "D1", TableArchetype::Column(ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 2).unwrap())).unwrap();
    let mut gs = GraphSheet::new_uninitialized_for_data("g1", &ds).unwrap();
    gs.spec.annotations.push(GraphAnnotation::EmbeddedResultTable {
        result_sheet_id: SheetId::new("res-1"),
        tab_id: None,
        bounds_pt: RectPt::new(0.0, 0.0, 100.0, 50.0),
        selected_rows: Some(vec![0, 2]),
        selected_cols: Some(vec![0, 1]),
        style: EmbeddedTableStyle::default(),
    });
    doc.add_graph_sheet(gs).unwrap();

    let mk_tab = |rows: &[&str], cols: &[&str]| ResultTab {
        id: String::from("t"),
        title: String::from("T"),
        kind: ResultTabKind::MainSummary,
        column_headers: cols.iter().map(|s| (*s).to_owned()).collect(),
        row_labels: rows.iter().map(|s| (*s).to_owned()).collect(),
        rows: Vec::new(),
        footnotes: Vec::new(),
    };

    // 1. Delete old row 0 ("A") while "C" moves 2 -> 1: must drop 0 and remap 2 -> 1 (not abort!).
    let old_tabs = vec![mk_tab(&["A", "B", "C"], &["Ctrl", "Drug"])];
    let after_del = vec![mk_tab(&["B", "C"], &["Lead", "Ctrl", "Drug"])];
    super::remap_embedded_result_table_rows(&mut doc, &SheetId::new("res-1"), &old_tabs, &after_del);
    assert!(
        matches!(
            &doc.graph_sheets[0].spec.annotations[0],
            GraphAnnotation::EmbeddedResultTable { selected_rows: Some(r), selected_cols: Some(c), .. }
            if r == &vec![1] && c == &vec![1, 2]
        ),
        "expected selected_rows=[1], selected_cols=[1,2], got {:?}",
        doc.graph_sheets[0].spec.annotations[0]
    );

    // 2. Rename "Ctrl" -> "Vehicle" in place (same column count): must keep selected_cols=[1, 2].
    let after_rename = vec![mk_tab(&["B", "C"], &["Lead", "Vehicle", "Drug"])];
    super::remap_embedded_result_table_rows(&mut doc, &SheetId::new("res-1"), &after_del, &after_rename);
    assert!(
        matches!(
            &doc.graph_sheets[0].spec.annotations[0],
            GraphAnnotation::EmbeddedResultTable { selected_cols: Some(c), .. } if c == &vec![1, 2]
        ),
        "in-place header rename must preserve selected_cols, got {:?}",
        doc.graph_sheets[0].spec.annotations[0]
    );
}

#[test]
fn f33_pivoted_grouped_row_level_reorder_remaps_preselected_pairs() {
    let mut s = Session::new();
    ok(&mut s, "sheet.createData", json!({ "sheet_id": "mv", "kind": "multiple_variables", "cols": 3, "rows": 12 }));
    ok(&mut s, "table.setTitles", json!({ "sheet_id": "mv", "titles": ["Site", "Dose", "Y"] }));
    let rows = [
        ("North", "Vehicle", 10.0),
        ("North", "Vehicle", 11.0),
        ("North", "Lower", 20.0),
        ("North", "Lower", 21.0),
        ("North", "Upper", 30.0),
        ("North", "Upper", 31.0),
        ("South", "Vehicle", 12.0),
        ("South", "Vehicle", 13.0),
        ("South", "Lower", 22.0),
        ("South", "Lower", 23.0),
        ("South", "Upper", 32.0),
        ("South", "Upper", 33.0),
    ];
    for (r, (site, dose, y)) in rows.into_iter().enumerate() {
        ok(&mut s, "table.setCell", json!({ "sheet_id": "mv", "row": r, "col": 0, "value": site }));
        ok(&mut s, "table.setCell", json!({ "sheet_id": "mv", "row": r, "col": 1, "value": dose }));
        ok(&mut s, "table.setCell", json!({ "sheet_id": "mv", "row": r, "col": 2, "value": y }));
    }
    ok(
        &mut s,
        "transform.run",
        json!({
            "sheet_id": "piv",
            "source_sheet_id": "mv",
            "kind": "select_and_transform",
            "target_archetype": "Grouped",
            "roles": {
                "row_factor": 0,
                "column_factor": 1,
                "response": 2
            }
        }),
    );
    ok(
        &mut s,
        "stats.run",
        json!({
            "sheet_id": "fac",
            "source_sheet_id": "piv",
            "kind": "two_way_anova",
            "multiplicity": "bonferroni",
            "comparison_family_mode": "preselected_pairs",
            "preselected_pairs": [[0, 4]]
        }),
    );
    let before = s.document().result_sheet(&SheetId::new("fac")).unwrap();
    assert_eq!(before.status, ResultStatus::UpToDate);
    let before_pair = (before.pairwise_comparisons[0].label_a.clone(), before.pairwise_comparisons[0].label_b.clone());

    ok(&mut s, "table.setCategoricalOrder", json!({ "sheet_id": "mv", "col": 0, "levels": ["South", "North"] }));
    let after = s.document().result_sheet(&SheetId::new("fac")).unwrap();
    assert_eq!(after.status, ResultStatus::UpToDate);
    let after_pair = (after.pairwise_comparisons[0].label_a.clone(), after.pairwise_comparisons[0].label_b.clone());
    assert_eq!(after_pair, before_pair, "reordering pivot row_factor levels must keep preselected_pairs on the exact same named cells");
}

#[test]
fn f35_apply_pipeline_rebinds_unindexed_hooks_remaps_result_graphs_layouts_and_isolates_external_info() {
    use curvebook_doc::{HookSource, InfoSheet, NormalizeAnchor, TransformAnalysisSpec};

    let mut s = Session::new();
    ok(&mut s, "sheet.createData", json!({ "sheet_id": "donor", "kind": "column", "cols": 2, "rows": 4 }));
    ok(&mut s, "table.setTitles", json!({ "sheet_id": "donor", "titles": ["Ctrl", "Drug"] }));
    for r in 0..4 {
        ok(&mut s, "table.setCell", json!({ "sheet_id": "donor", "row": r, "col": 0, "value": 10.0 + r as f64 }));
        ok(&mut s, "table.setCell", json!({ "sheet_id": "donor", "row": r, "col": 1, "value": 50.0 + r as f64 }));
    }
    ok(&mut s, "stats.run", json!({ "sheet_id": "desc", "source_sheet_id": "donor", "kind": "descriptive_stats" }));
    ok(&mut s, "transform.run", json!({ "sheet_id": "norm", "source_sheet_id": "donor", "kind": "normalize" }));

    let mut doc = s.document().clone();
    if let Some(rs) = doc.result_sheet_mut(&SheetId::new("norm"))
        && let AnalysisKind::Transform(TransformAnalysisSpec::Normalize { zero_anchor, .. }) = &mut rs.analysis.kind
    {
        *zero_anchor = NormalizeAnchor::Hooked(HookSource::ResultScalar {
            result_sheet_id: SheetId::new("desc"),
            parameter_key: String::from("Mean"),
            data_set_index: None,
        });
    }
    let donor_ds = doc.data_sheet(&SheetId::new("donor")).unwrap().clone();
    let mut gs = GraphSheet::new_uninitialized_for_data("g-res", &donor_ds).unwrap();
    gs.initialized = true;
    gs.spec.primary_source_sheet_id = SheetId::new("desc");
    gs.spec.series.clear();
    gs.spec.title = String::from("Ctrl={{result:desc:Mean}} {{info:Kd}}");
    gs.spec.annotations.push(GraphAnnotation::ModelEquation {
        result_sheet_id: SheetId::new("desc"),
        data_set_index: 0,
        mode: EquationDisplayMode::Substituted,
        bounds_pt: RectPt::new(10.0, 10.0, 80.0, 20.0),
        font_size_pt: 9.0,
        bordered: false,
    });
    doc.add_graph_sheet(gs).unwrap();
    let lspec = LayoutSpec {
        items: vec![LayoutItem::LiveTable {
            id: String::from("lt-d"),
            source_sheet_id: SheetId::new("donor"),
            tab_id: None,
            bounds_pt: RectPt::new(0.0, 0.0, 100.0, 50.0),
            selected_rows: None,
            selected_cols: Some(vec![0]),
            style: EmbeddedTableStyle::default(),
        }],
        ..LayoutSpec::default()
    };
    doc.add_layout_sheet(LayoutSheet::new("lay-d", "Lay", lspec).unwrap()).unwrap();

    // Save the 0-InfoSheet donor project to a temp workspace for external applyPipeline + merge tests.
    let temp = curvebook_testkit::harness::TempDirGuard::new("f35_ext_donor").unwrap();
    let donor_file = temp.path().join("donor.curvebook");
    let mut donor_session = Session::from_document(doc.clone()).with_path_policy(crate::ExternalPathPolicy::workdir(temp.path()).unwrap());
    ok(&mut donor_session, "project.save", json!({ "path": donor_file.to_string_lossy() }));

    s = Session::from_document(doc);

    // 1. Reordered target ["Drug", "Ctrl"]: unindexed hooks, ModelEquation, and LiveTable bind to col 1.
    ok(&mut s, "sheet.createData", json!({ "sheet_id": "target", "kind": "column", "cols": 2, "rows": 4 }));
    ok(&mut s, "table.setTitles", json!({ "sheet_id": "target", "titles": ["Drug", "Ctrl"] }));
    for r in 0..4 {
        ok(&mut s, "table.setCell", json!({ "sheet_id": "target", "row": r, "col": 0, "value": 90.0 + r as f64 }));
        ok(&mut s, "table.setCell", json!({ "sheet_id": "target", "row": r, "col": 1, "value": 20.0 + r as f64 }));
    }
    let out = ok(
        &mut s,
        "sheet.applyPipeline",
        json!({ "donor_sheet_id": "donor", "sheet_id": "target", "apply_analyses": true, "apply_graphs": true, "apply_layouts": true }),
    );
    let created_res: Vec<&str> = out.payload["result_sheet_ids"].as_array().unwrap().iter().filter_map(Value::as_str).collect();
    let created_norm = created_res
        .iter()
        .copied()
        .find(|id| matches!(s.document().result_sheet(&SheetId::new(*id)).unwrap().analysis.kind, AnalysisKind::Transform(_)))
        .unwrap();
    let created_desc = created_res
        .iter()
        .copied()
        .find(|id| matches!(s.document().result_sheet(&SheetId::new(*id)).unwrap().analysis.kind, AnalysisKind::DescriptiveStats(_)))
        .unwrap();
    if let AnalysisKind::Transform(TransformAnalysisSpec::Normalize { zero_anchor, .. }) =
        &s.document().result_sheet(&SheetId::new(created_norm)).unwrap().analysis.kind
    {
        assert_eq!(
            *zero_anchor,
            NormalizeAnchor::Hooked(HookSource::ResultScalar {
                result_sheet_id: SheetId::new(created_desc),
                parameter_key: String::from("Mean"),
                data_set_index: Some(1),
            })
        );
    } else {
        panic!("expected Normalize");
    }
    let created_g = out.payload["graph_sheet_ids"][0].as_str().unwrap();
    let g_new = s.document().graph_sheet(&SheetId::new(created_g)).unwrap();
    assert_eq!(g_new.spec.title, format!("Ctrl={{{{result:{created_desc}:1:Mean}}}} {{{{info:Kd}}}}"));
    assert!(matches!(&g_new.spec.annotations[0], GraphAnnotation::ModelEquation { data_set_index: 1, .. }));
    let created_l = out.payload["layout_sheet_ids"][0].as_str().unwrap();
    let l_new = s.document().layout_sheet(&SheetId::new(created_l)).unwrap();
    assert!(matches!(&l_new.spec.items[0], LayoutItem::LiveTable { selected_cols: Some(cols), .. } if cols == &vec![1]));

    // 2. Dropped col 0 target ["Drug", "Other"]: unindexed hook poisons instead of reading "Drug".
    ok(&mut s, "sheet.createData", json!({ "sheet_id": "drop-t", "kind": "column", "cols": 2, "rows": 4 }));
    ok(&mut s, "table.setTitles", json!({ "sheet_id": "drop-t", "titles": ["Drug", "Other"] }));
    for r in 0..4 {
        ok(&mut s, "table.setCell", json!({ "sheet_id": "drop-t", "row": r, "col": 0, "value": 90.0 + r as f64 }));
        ok(&mut s, "table.setCell", json!({ "sheet_id": "drop-t", "row": r, "col": 1, "value": 5.0 + r as f64 }));
    }
    let out_drop = ok(
        &mut s,
        "sheet.applyPipeline",
        json!({ "donor_sheet_id": "donor", "sheet_id": "drop-t", "apply_analyses": true, "apply_graphs": true, "apply_layouts": false }),
    );
    let drop_res: Vec<&str> = out_drop.payload["result_sheet_ids"].as_array().unwrap().iter().filter_map(Value::as_str).collect();
    let drop_norm = drop_res
        .iter()
        .copied()
        .find(|id| matches!(s.document().result_sheet(&SheetId::new(*id)).unwrap().analysis.kind, AnalysisKind::Transform(_)))
        .unwrap();
    assert!(matches!(s.document().result_sheet(&SheetId::new(drop_norm)).unwrap().status, ResultStatus::Failed { .. }));

    // 3. External 0-InfoSheet donor applied to a host with an InfoSheet isolates unscoped `{{info:Kd}}`.
    let mut host_doc = curvebook_doc::ProjectDocument::new("Host").unwrap();
    let mut host_info = InfoSheet::new_preseeded(SheetId::new("host-info"), "Host Info").unwrap();
    host_info.constants.push(curvebook_doc::InfoConstant {
        name: String::from("Kd"),
        value: curvebook_doc::ConstantValue::Text(String::from("999")),
        units: None,
    });
    host_doc.add_info_sheet(host_info).unwrap();
    let mut host = Session::from_document(host_doc).with_path_policy(crate::ExternalPathPolicy::workdir(temp.path()).unwrap());
    ok(&mut host, "sheet.createData", json!({ "sheet_id": "t-host", "kind": "column", "cols": 2, "rows": 4 }));
    ok(&mut host, "table.setTitles", json!({ "sheet_id": "t-host", "titles": ["Ctrl", "Drug"] }));
    for r in 0..4 {
        ok(&mut host, "table.setCell", json!({ "sheet_id": "t-host", "row": r, "col": 0, "value": 10.0 + r as f64 }));
        ok(&mut host, "table.setCell", json!({ "sheet_id": "t-host", "row": r, "col": 1, "value": 20.0 + r as f64 }));
    }
    let ext_out = ok(
        &mut host,
        "sheet.applyPipeline",
        json!({
            "donor_path": donor_file.to_string_lossy(),
            "donor_sheet_id": "donor",
            "sheet_id": "t-host",
            "apply_analyses": true,
            "apply_graphs": true,
            "apply_layouts": false
        }),
    );
    let ext_g = ext_out.payload["graph_sheet_ids"][0].as_str().unwrap();
    let ext_title = &host.document().graph_sheet(&SheetId::new(ext_g)).unwrap().spec.title;
    assert!(
        ext_title.contains("{{info:unresolved-info") && !ext_title.contains("host-info") && !ext_title.contains("{{info:Kd}}"),
        "unscoped external info hook must stay isolated: {ext_title}"
    );

    // 4. Grouped donor -> target with deleted row: warning names donor row and LiveTable selected_rows remaps.
    let mut sg = Session::new();
    ok(&mut sg, "sheet.createData", json!({ "sheet_id": "gd", "kind": "grouped", "cols": 2, "rows": 3, "replicates": 2 }));
    ok(&mut sg, "table.setRowTitles", json!({ "sheet_id": "gd", "titles": ["DonorGone", "KeepA", "KeepB"] }));
    ok(&mut sg, "table.setTitles", json!({ "sheet_id": "gd", "titles": ["X", "Y"] }));
    ok(&mut sg, "sheet.createData", json!({ "sheet_id": "gt", "kind": "grouped", "cols": 2, "rows": 2, "replicates": 2 }));
    ok(&mut sg, "table.setRowTitles", json!({ "sheet_id": "gt", "titles": ["KeepB", "KeepA"] }));
    ok(&mut sg, "table.setTitles", json!({ "sheet_id": "gt", "titles": ["X", "Y"] }));
    for (sid, nr) in [("gd", 3), ("gt", 2)] {
        for r in 0..nr {
            for c in 0..2 {
                for sc in 0..2 {
                    ok(
                        &mut sg,
                        "table.setCell",
                        json!({ "sheet_id": sid, "row": r, "col": c, "subcol": sc, "value": (r * 10 + c * 3 + sc + 1) as f64 }),
                    );
                }
            }
        }
    }
    ok(
        &mut sg,
        "stats.run",
        json!({ "sheet_id": "gf", "source_sheet_id": "gd", "kind": "two_way_anova", "control_factor": 0, "multiplicity": "dunnett", "control_column": 0 }),
    );
    let mut gdoc = sg.document().clone();
    gdoc.add_layout_sheet(
        LayoutSheet::new(
            "glay",
            "GLay",
            LayoutSpec {
                items: vec![LayoutItem::LiveTable {
                    id: String::from("lt-g"),
                    source_sheet_id: SheetId::new("gd"),
                    tab_id: None,
                    bounds_pt: RectPt::new(0.0, 0.0, 100.0, 50.0),
                    selected_rows: Some(vec![1]),
                    selected_cols: None,
                    style: EmbeddedTableStyle::default(),
                }],
                ..LayoutSpec::default()
            },
        )
        .unwrap(),
    )
    .unwrap();
    sg = Session::from_document(gdoc);
    let gout = ok(
        &mut sg,
        "sheet.applyPipeline",
        json!({ "donor_sheet_id": "gd", "sheet_id": "gt", "apply_analyses": true, "apply_graphs": false, "apply_layouts": true }),
    );
    assert!(gout.warnings.iter().any(|w| w.contains("DonorGone")), "warning must name donor row title: {:?}", gout.warnings);
    let new_glay = gout.payload["layout_sheet_ids"][0].as_str().unwrap();
    assert!(matches!(
        &sg.document().layout_sheet(&SheetId::new(new_glay)).unwrap().spec.items[0],
        LayoutItem::LiveTable { selected_rows: Some(rows), .. } if rows == &vec![1]
    ));
}

#[test]
fn f37_f38_f40_f41_f49_round2_engine_invariants() {
    // 1. F37: 2-Y XY Ancova succeeds on applyPipeline and ignores unused MV columns on deleteColumns.
    let mut s = Session::new();
    for sid in ["xy1", "xy2"] {
        let cols = if sid == "xy1" { 3 } else { 2 };
        ok(&mut s, "sheet.createData", json!({ "sheet_id": sid, "kind": "xy", "cols": cols, "rows": 5 }));
        let titles = if cols == 3 { json!(["A", "B", "Extra"]) } else { json!(["A", "B"]) };
        ok(&mut s, "table.setTitles", json!({ "sheet_id": sid, "x_title": "X", "titles": titles }));
        ok(&mut s, "table.setXCells", json!({ "sheet_id": sid, "start_row": 0, "values": [1, 2, 3, 4, 5] }));
        for r in 0..5 {
            for c in 0..cols {
                ok(&mut s, "table.setCell", json!({ "sheet_id": sid, "row": r, "col": c, "value": 5.0 + (r + 1) as f64 * 2.0 + (c * 4) as f64 }));
            }
        }
    }
    ok(&mut s, "stats.run", json!({ "sheet_id": "anc", "source_sheet_id": "xy1", "kind": "ancova", "selected_data_sets": [0, 1] }));
    let del_extra = ok(&mut s, "table.deleteColumns", json!({ "sheet_id": "xy1", "col": 2 }));
    assert!(
        !del_extra.warnings.iter().any(|w| w.contains("covariate_columns") || w.contains("group_column")),
        "XY Ancova must not warn about unused MV fields: {:?}",
        del_extra.warnings
    );
    assert_eq!(s.document().result_sheet(&SheetId::new("anc")).unwrap().status, ResultStatus::UpToDate);
    let ap = ok(
        &mut s,
        "sheet.applyPipeline",
        json!({ "donor_sheet_id": "xy1", "sheet_id": "xy2", "apply_analyses": true, "apply_graphs": false, "apply_layouts": false }),
    );
    let ap_res = ap.payload["result_sheet_ids"][0].as_str().unwrap();
    assert_eq!(s.document().result_sheet(&SheetId::new(ap_res)).unwrap().status, ResultStatus::UpToDate);

    // 2. F38: Archetype-changing replace CSV import drops stale brackets & ModelEquation.
    let mut s38 = Session::new();
    ok(&mut s38, "sheet.createData", json!({ "sheet_id": "d1", "kind": "column", "cols": 2, "rows": 4 }));
    for r in 0..4 {
        ok(&mut s38, "table.setCell", json!({ "sheet_id": "d1", "row": r, "col": 0, "value": 1.0 + r as f64 }));
        ok(&mut s38, "table.setCell", json!({ "sheet_id": "d1", "row": r, "col": 1, "value": 10.0 + r as f64 }));
    }
    ok(&mut s38, "stats.run", json!({ "sheet_id": "an", "source_sheet_id": "d1", "kind": "one_way_anova", "multiplicity": "tukey" }));
    let mut doc38 = s38.document().clone();
    let d1_snap = doc38.data_sheet(&SheetId::new("d1")).unwrap().clone();
    let mut gs38 = GraphSheet::new_uninitialized_for_data("g38", &d1_snap).unwrap();
    gs38.spec.comparisons.push(PairwiseBracketSpec {
        result_sheet_id: SheetId::new("an"),
        group_a: 0,
        group_b: 1,
        style: BracketStyle::Square,
        label_mode: BracketLabelMode::NumericPOrQ,
        hide_if_non_significant: false,
        stroke_width_pt: 0.75,
        font_size_pt: 8.0,
        bracket_step_pt: None,
        cells: None,
    });
    gs38.spec.annotations.push(GraphAnnotation::ModelEquation {
        result_sheet_id: SheetId::new("an"),
        data_set_index: 0,
        mode: EquationDisplayMode::Substituted,
        bounds_pt: RectPt::new(10.0, 10.0, 80.0, 20.0),
        font_size_pt: 9.0,
        bordered: false,
    });
    doc38.add_graph_sheet(gs38).unwrap();
    s38 = Session::from_document(doc38);
    ok(&mut s38, "table.importCsv", json!({ "sheet_id": "d1", "archetype": "xy", "replace": true, "csv": "X,Y\n1,2\n2,4\n3,6\n" }));
    let g38_after = s38.document().graph_sheet(&SheetId::new("g38")).unwrap();
    assert!(g38_after.spec.comparisons.is_empty(), "archetype-changing replace must drop stale brackets");
    assert!(g38_after.spec.annotations.is_empty(), "archetype-changing replace must drop stale ModelEquation");

    // 3. F40 & F41: MultipleRowTTests poisons explicit selected_data_sets on delete (with 1-based label)
    //    and locks unselected columns on Overwrite CSV expansion.
    let mut s40 = Session::new();
    ok(&mut s40, "sheet.createData", json!({ "sheet_id": "m", "kind": "column", "cols": 6, "rows": 3 }));
    ok(&mut s40, "table.setTitles", json!({ "sheet_id": "m", "titles": ["C1", "C2", "C3", "D1", "D2", "D3"] }));
    for r in 0..3 {
        for c in 0..6 {
            ok(&mut s40, "table.setCell", json!({ "sheet_id": "m", "row": r, "col": c, "value": (c * 5 + r + 1) as f64 }));
        }
    }
    ok(
        &mut s40,
        "stats.run",
        json!({ "sheet_id": "mrt-exp", "source_sheet_id": "m", "kind": "multiple_row_t_tests", "selected_data_sets": [0, 1, 2, 3, 4, 5] }),
    );
    let del5 = ok(&mut s40, "table.deleteColumns", json!({ "sheet_id": "m", "col": 5 }));
    assert!(del5.warnings.iter().any(|w| w.contains("`D3` (column 6)")), "expected 1-based column 6 warning: {:?}", del5.warnings);
    let mrt_exp = s40.document().result_sheet(&SheetId::new("mrt-exp")).unwrap();
    assert!(mrt_exp.analysis.selected_data_sets.contains(&super::POISON_COL_SENTINEL));
    assert!(matches!(mrt_exp.status, ResultStatus::Failed { .. }));

    let mut s41 = Session::new();
    ok(&mut s41, "sheet.createData", json!({ "sheet_id": "m4", "kind": "column", "cols": 4, "rows": 3 }));
    for r in 0..3 {
        for c in 0..4 {
            ok(&mut s41, "table.setCell", json!({ "sheet_id": "m4", "row": r, "col": c, "value": (c * 5 + r + 1) as f64 }));
        }
    }
    ok(&mut s41, "stats.run", json!({ "sheet_id": "mrt-ow", "source_sheet_id": "m4", "kind": "multiple_row_t_tests" }));
    ok(
        &mut s41,
        "table.importCsv",
        json!({ "sheet_id": "m4", "replace": false, "mode": "overwrite", "has_header": false, "csv": "1,2,3,4,5,6\n2,3,4,5,6,7\n3,4,5,6,7,8\n" }),
    );
    assert_eq!(s41.document().result_sheet(&SheetId::new("mrt-ow")).unwrap().analysis.selected_data_sets, vec![0, 1, 2, 3]);

    // 4. F49: Grouped row delete remaps cells:None brackets & BlandAltman xy_y_column stays poisoned.
    let mut s49 = Session::new();
    ok(&mut s49, "sheet.createData", json!({ "sheet_id": "g", "kind": "grouped", "cols": 2, "rows": 3, "replicates": 2 }));
    ok(&mut s49, "table.setRowTitles", json!({ "sheet_id": "g", "titles": ["Ctrl", "Mid", "High"] }));
    for r in 0..3 {
        for c in 0..2 {
            for sc in 0..2 {
                ok(
                    &mut s49,
                    "table.setCell",
                    json!({ "sheet_id": "g", "row": r, "col": c, "subcol": sc, "value": (r * 10 + c * 2 + sc + 1) as f64 }),
                );
            }
        }
    }
    ok(
        &mut s49,
        "stats.run",
        json!({ "sheet_id": "fac", "source_sheet_id": "g", "kind": "two_way_anova", "control_factor": 0, "multiplicity": "dunnett", "control_column": 0 }),
    );
    let mut doc49 = s49.document().clone();
    let g_snap = doc49.data_sheet(&SheetId::new("g")).unwrap().clone();
    let mut gs49 = GraphSheet::new_uninitialized_for_data("g49", &g_snap).unwrap();
    for (ga, gb) in [(1, 0), (2, 0)] {
        gs49.spec.comparisons.push(PairwiseBracketSpec {
            result_sheet_id: SheetId::new("fac"),
            group_a: ga,
            group_b: gb,
            style: BracketStyle::Square,
            label_mode: BracketLabelMode::NumericPOrQ,
            hide_if_non_significant: false,
            stroke_width_pt: 0.75,
            font_size_pt: 8.0,
            bracket_step_pt: None,
            cells: None,
        });
    }
    doc49.add_graph_sheet(gs49).unwrap();
    s49 = Session::from_document(doc49);
    ok(&mut s49, "table.deleteRows", json!({ "sheet_id": "g", "rows": [1] }));
    let cmps = &s49.document().graph_sheet(&SheetId::new("g49")).unwrap().spec.comparisons;
    assert_eq!(cmps.len(), 1, "deleted row bracket (1,0) must be dropped");
    assert_eq!((cmps[0].group_a, cmps[0].group_b), (1, 0), "surviving row bracket (2,0) must shift to (1,0)");

    let mut sba = Session::new();
    ok(&mut sba, "sheet.createData", json!({ "sheet_id": "xy", "kind": "xy", "cols": 2, "rows": 4 }));
    ok(&mut sba, "table.setXCells", json!({ "sheet_id": "xy", "start_row": 0, "values": [1, 2, 3, 4] }));
    for r in 0..4 {
        ok(&mut sba, "table.setCell", json!({ "sheet_id": "xy", "row": r, "col": 0, "value": 1.1 + r as f64 }));
        ok(&mut sba, "table.setCell", json!({ "sheet_id": "xy", "row": r, "col": 1, "value": 2.2 + r as f64 }));
    }
    ok(
        &mut sba,
        "stats.run",
        json!({ "sheet_id": "ba", "source_sheet_id": "xy", "kind": "bland_altman", "xy_compare_x_vs_y": true, "xy_y_column": 0 }),
    );
    ok(&mut sba, "table.deleteColumns", json!({ "sheet_id": "xy", "col": 0 }));
    ok(&mut sba, "table.insertColumn", json!({ "sheet_id": "xy", "at_col": 1, "title": "NewA" }));
    ok(&mut sba, "table.insertColumn", json!({ "sheet_id": "xy", "at_col": 2, "title": "NewB" }));
    let ba_rs = sba.document().result_sheet(&SheetId::new("ba")).unwrap();
    assert!(matches!(ba_rs.status, ResultStatus::Failed { .. }), "poisoned BlandAltman xy_y_column must not revive on later inserts");
}

#[test]
fn f50_f51_f52_round3_layouts_baseline_windows_and_grouped_brackets() {
    // 1. F50(a): Summary-tab Transform LiveTable is NOT corrupted by applyPipeline column/row reorder.
    let mut s = Session::new();
    ok(&mut s, "sheet.createData", json!({ "sheet_id": "d1", "kind": "column", "cols": 2, "rows": 3 }));
    ok(&mut s, "table.setTitles", json!({ "sheet_id": "d1", "titles": ["Alfa", "Bravo"] }));
    ok(&mut s, "table.setRowTitles", json!({ "sheet_id": "d1", "titles": ["R0", "R1", "R2"] }));
    for r in 0..3 {
        ok(&mut s, "table.setCell", json!({ "sheet_id": "d1", "row": r, "col": 0, "value": 10.0 + r as f64 }));
        ok(&mut s, "table.setCell", json!({ "sheet_id": "d1", "row": r, "col": 1, "value": 100.0 + r as f64 }));
    }
    ok(&mut s, "transform.run", json!({ "sheet_id": "log1", "source_sheet_id": "d1", "kind": "math", "y_transform": "log10" }));
    let mut doc = s.document().clone();
    assert!(!doc.result_sheet(&SheetId::new("log1")).unwrap().tabs.is_empty());
    doc.add_layout_sheet(
        LayoutSheet::new(
            "lay1",
            "Lay 1",
            LayoutSpec {
                items: vec![LayoutItem::LiveTable {
                    id: String::from("lt-sum"),
                    source_sheet_id: SheetId::new("log1"),
                    tab_id: None,
                    bounds_pt: RectPt::new(0.0, 0.0, 100.0, 50.0),
                    selected_rows: Some(vec![0]),
                    selected_cols: Some(vec![0]),
                    style: EmbeddedTableStyle::default(),
                }],
                ..LayoutSpec::default()
            },
        )
        .unwrap(),
    )
    .unwrap();
    s = Session::from_document(doc);
    ok(&mut s, "sheet.createData", json!({ "sheet_id": "d2", "kind": "column", "cols": 2, "rows": 3 }));
    ok(&mut s, "table.setTitles", json!({ "sheet_id": "d2", "titles": ["Bravo", "Alfa"] }));
    ok(&mut s, "table.setRowTitles", json!({ "sheet_id": "d2", "titles": ["R2", "R1", "R0"] }));
    for r in 0..3 {
        ok(&mut s, "table.setCell", json!({ "sheet_id": "d2", "row": r, "col": 0, "value": 100.0 + r as f64 }));
        ok(&mut s, "table.setCell", json!({ "sheet_id": "d2", "row": r, "col": 1, "value": 10.0 + r as f64 }));
    }
    let out50 = ok(
        &mut s,
        "sheet.applyPipeline",
        json!({ "donor_sheet_id": "d1", "sheet_id": "d2", "apply_analyses": true, "apply_graphs": false, "apply_layouts": true }),
    );
    let new_lay = out50.payload["layout_sheet_ids"][0].as_str().unwrap();
    assert!(matches!(
        &s.document().layout_sheet(&SheetId::new(new_lay)).unwrap().spec.items[0],
        LayoutItem::LiveTable { selected_rows: Some(rows), selected_cols: Some(cols), .. }
        if rows == &vec![0] && cols == &vec![0]
    ));

    // 2. F50(b): Genuinely tab-less Grouped (replicates=2) Transform preserves replicate subcol widths.
    let mut sg50 = Session::new();
    for (sid, titles) in [("g1", json!(["Alfa", "Bravo"])), ("g2", json!(["Bravo", "Alfa"]))] {
        ok(&mut sg50, "sheet.createData", json!({ "sheet_id": sid, "kind": "grouped", "cols": 2, "rows": 2, "replicates": 2 }));
        ok(&mut sg50, "table.setTitles", json!({ "sheet_id": sid, "titles": titles }));
        for r in 0..2 {
            for c in 0..2 {
                for sc in 0..2 {
                    ok(
                        &mut sg50,
                        "table.setCell",
                        json!({ "sheet_id": sid, "row": r, "col": c, "subcol": sc, "value": (r * 10 + c * 2 + sc + 1) as f64 }),
                    );
                }
            }
        }
    }
    ok(&mut sg50, "transform.run", json!({ "sheet_id": "txg", "source_sheet_id": "g1", "kind": "normalize" }));
    let mut gdoc50 = sg50.document().clone();
    if let Some(rs) = gdoc50.result_sheet_mut(&SheetId::new("txg")) {
        rs.tabs.clear();
        rs.scalars.clear();
    }
    gdoc50
        .add_layout_sheet(
            LayoutSheet::new(
                "layg",
                "LayG",
                LayoutSpec {
                    items: vec![LayoutItem::LiveTable {
                        id: String::from("lt-tabless"),
                        source_sheet_id: SheetId::new("txg"),
                        tab_id: None,
                        bounds_pt: RectPt::new(0.0, 0.0, 100.0, 50.0),
                        selected_rows: None,
                        selected_cols: Some(vec![0, 1]),
                        style: EmbeddedTableStyle::default(),
                    }],
                    ..LayoutSpec::default()
                },
            )
            .unwrap(),
        )
        .unwrap();
    sg50 = Session::from_document(gdoc50);
    let out50b = ok(
        &mut sg50,
        "sheet.applyPipeline",
        json!({ "donor_sheet_id": "g1", "sheet_id": "g2", "apply_analyses": true, "apply_graphs": false, "apply_layouts": true }),
    );
    let new_layg = out50b.payload["layout_sheet_ids"][0].as_str().unwrap();
    assert!(matches!(
        &sg50.document().layout_sheet(&SheetId::new(new_layg)).unwrap().spec.items[0],
        LayoutItem::LiveTable { selected_cols: Some(cols), .. } if cols == &vec![2, 3]
    ));

    // 3. F51: FirstAndLastLinear / OlsLinearWithX reject boundary permute/delete, allow interior delete & blank insert.
    let mut s51 = Session::new();
    ok(&mut s51, "sheet.createData", json!({ "sheet_id": "xy51", "kind": "xy", "cols": 1, "rows": 6 }));
    ok(&mut s51, "table.setXCells", json!({ "sheet_id": "xy51", "start_row": 0, "values": [1, 2, 3, 4, 5, 6] }));
    for r in 0..6 {
        ok(&mut s51, "table.setCell", json!({ "sheet_id": "xy51", "row": r, "col": 0, "value": 10.0 + r as f64 * 2.0 }));
    }
    ok(
        &mut s51,
        "transform.run",
        json!({ "sheet_id": "rb", "source_sheet_id": "xy51", "kind": "remove_baseline", "baseline_kind": { "OlsLinearWithX": { "first_k": 2, "last_k": 2 } } }),
    );
    assert_eq!(s51.execute("table.reverseRows", json!({ "sheet_id": "xy51" })).unwrap_err().code, ErrorCode::Conflict);
    assert_eq!(s51.execute("table.deleteRows", json!({ "sheet_id": "xy51", "rows": [0] })).unwrap_err().code, ErrorCode::Conflict);
    ok(&mut s51, "table.deleteRows", json!({ "sheet_id": "xy51", "rows": [2] }));
    ok(&mut s51, "table.insertRows", json!({ "sheet_id": "xy51", "at_row": 0, "count": 1 }));

    // 4. F52: Subsetted 2-way Grouped bracket uses selected_data_sets.len() & Standard simple-effects stay distinct.
    let mut s52 = Session::new();
    ok(&mut s52, "sheet.createData", json!({ "sheet_id": "g52", "kind": "grouped", "cols": 4, "rows": 3, "replicates": 2 }));
    for r in 0..3 {
        for c in 0..4 {
            for sc in 0..2 {
                ok(
                    &mut s52,
                    "table.setCell",
                    json!({ "sheet_id": "g52", "row": r, "col": c, "subcol": sc, "value": (r * 10 + c * 2 + sc + 1) as f64 }),
                );
            }
        }
    }
    ok(
        &mut s52,
        "stats.run",
        json!({ "sheet_id": "fsub", "source_sheet_id": "g52", "kind": "two_way_anova", "selected_data_sets": [0, 2], "multiplicity": "tukey", "comparison_family_mode": "two_factor_families" }),
    );
    ok(
        &mut s52,
        "stats.run",
        json!({ "sheet_id": "fstd", "source_sheet_id": "g52", "kind": "two_way_anova", "control_factor": 0, "multiplicity": "dunnett", "control_column": 0 }),
    );
    let mut doc52 = s52.document().clone();
    // Clear `comparison_cells` so `settle_brackets` leaves `cells: None` brackets exercising
    // `map_grouped_bracket_group_for_row_edit` directly (`F52`).
    for rid in ["fsub", "fstd"] {
        if let Some(rs) = doc52.result_sheet_mut(&SheetId::new(rid)) {
            rs.comparison_cells.clear();
            rs.pairwise_comparisons.clear();
            rs.frozen = true;
        }
    }
    let g52_snap = doc52.data_sheet(&SheetId::new("g52")).unwrap().clone();
    let mut gs52 = GraphSheet::new_uninitialized_for_data("gr52", &g52_snap).unwrap();
    for (rid, ga, gb) in [("fsub", 2, 4), ("fstd", 3, 4), ("fstd", 4, 5)] {
        gs52.spec.comparisons.push(PairwiseBracketSpec {
            result_sheet_id: SheetId::new(rid),
            group_a: ga,
            group_b: gb,
            style: BracketStyle::Square,
            label_mode: BracketLabelMode::NumericPOrQ,
            hide_if_non_significant: false,
            stroke_width_pt: 0.75,
            font_size_pt: 8.0,
            bracket_step_pt: None,
            cells: None,
        });
    }
    doc52.add_graph_sheet(gs52).unwrap();
    s52 = Session::from_document(doc52);
    ok(&mut s52, "table.deleteRows", json!({ "sheet_id": "g52", "rows": [0] }));
    let cmps52 = &s52.document().graph_sheet(&SheetId::new("gr52")).unwrap().spec.comparisons;
    assert_eq!(cmps52.len(), 2, "deleted simple-effect (3,4) dropped, surviving (2,4) & (4,5) kept: {cmps52:?}");
    assert_eq!((cmps52[0].group_a, cmps52[0].group_b), (0, 2));
    assert_eq!((cmps52[1].group_a, cmps52[1].group_b), (2, 3));
}

#[test]
fn f53_f54_f60b_round3_convert_brackets_bland_altman_and_run_blocked() {
    // 1. F54: Appending/inserting 2nd Y column onto 1-col XY pins default BlandAltman xy_compare_x_vs_y = Some(true).
    let mut s54 = Session::new();
    for sid in ["ba1", "ba2"] {
        ok(&mut s54, "sheet.createData", json!({ "sheet_id": sid, "kind": "xy", "cols": 1, "rows": 4 }));
        ok(&mut s54, "table.setTitles", json!({ "sheet_id": sid, "x_title": "MethodA", "titles": ["MethodB"] }));
        ok(&mut s54, "table.setXCells", json!({ "sheet_id": sid, "start_row": 0, "values": [10, 20, 30, 40] }));
        for r in 0..4 {
            ok(&mut s54, "table.setCell", json!({ "sheet_id": sid, "row": r, "col": 0, "value": 10.5 + r as f64 * 10.0 }));
        }
        ok(&mut s54, "stats.run", json!({ "sheet_id": format!("res-{sid}"), "source_sheet_id": sid, "kind": "bland_altman" }));
    }
    let mut doc54 = s54.document().clone();
    for rid in ["res-ba1", "res-ba2"] {
        if let AnalysisKind::BlandAltman(ref mut ba) = doc54.result_sheet_mut(&SheetId::new(rid)).unwrap().analysis.kind {
            ba.xy_compare_x_vs_y = None;
        }
    }
    s54 = Session::from_document(doc54);
    ok(&mut s54, "table.insertColumn", json!({ "sheet_id": "ba1", "at_col": 1, "title": "MethodC" }));
    ok(
        &mut s54,
        "table.importCsv",
        json!({ "sheet_id": "ba2", "replace": false, "mode": "append_columns", "has_header": false, "csv": "99\n98\n97\n96\n" }),
    );
    for rid in ["res-ba1", "res-ba2"] {
        assert!(matches!(
            s54.document().result_sheet(&SheetId::new(rid)).unwrap().analysis.kind,
            AnalysisKind::BlandAltman(ref ba) if ba.xy_compare_x_vs_y == Some(true)
        ));
    }

    // 6. F60b: Grouped run-blocked OneWayAnova(RepeatedMeasures) pins selected_data_sets on insertColumn(0).
    let mut s60 = Session::new();
    ok(&mut s60, "sheet.createData", json!({ "sheet_id": "rb60", "kind": "grouped", "cols": 3, "rows": 3, "replicates": 2 }));
    ok(&mut s60, "table.setTitles", json!({ "sheet_id": "rb60", "titles": ["Ctrl", "Low", "High"] }));
    for r in 0..3 {
        for c in 0..3 {
            for sc in 0..2 {
                ok(
                    &mut s60,
                    "table.setCell",
                    json!({ "sheet_id": "rb60", "row": r, "col": c, "subcol": sc, "value": (r * 5 + c * 10 + sc + 1) as f64 }),
                );
            }
        }
    }
    ok(&mut s60, "stats.run", json!({ "sheet_id": "rm60", "source_sheet_id": "rb60", "kind": "rm_one_way_anova", "multiplicity": "bonferroni" }));
    ok(&mut s60, "table.insertColumn", json!({ "sheet_id": "rb60", "at_col": 0, "title": "Vehicle" }));
    assert_eq!(s60.document().result_sheet(&SheetId::new("rm60")).unwrap().analysis.selected_data_sets, vec![1, 2, 3]);

    // 3. F53: convertArchetype XY->Column drops incompatible Ancova bracket; Column->XY drops
    //    incompatible OneWayAnova bracket; Grouped(rep=2)->Column drops Expanded ModelEquation.
    let mut s53 = Session::new();
    ok(&mut s53, "sheet.createData", json!({ "sheet_id": "xy53", "kind": "xy", "cols": 2, "rows": 5 }));
    ok(&mut s53, "table.setTitles", json!({ "sheet_id": "xy53", "x_title": "X", "titles": ["Alfa", "Bravo"] }));
    ok(&mut s53, "table.setXCells", json!({ "sheet_id": "xy53", "start_row": 0, "values": [1, 2, 3, 4, 5] }));
    for r in 0..5 {
        ok(&mut s53, "table.setCell", json!({ "sheet_id": "xy53", "row": r, "col": 0, "value": 5.0 + r as f64 * 2.0 }));
        ok(&mut s53, "table.setCell", json!({ "sheet_id": "xy53", "row": r, "col": 1, "value": 20.0 + r as f64 * 3.0 }));
    }
    ok(&mut s53, "stats.run", json!({ "sheet_id": "anc53", "source_sheet_id": "xy53", "kind": "ancova", "multiplicity": "tukey" }));
    let mut doc53 = s53.document().clone();
    let xy53_snap = doc53.data_sheet(&SheetId::new("xy53")).unwrap().clone();
    let mut gs53 = GraphSheet::new_uninitialized_for_data("gr53", &xy53_snap).unwrap();
    gs53.spec.comparisons.push(PairwiseBracketSpec {
        result_sheet_id: SheetId::new("anc53"),
        group_a: 0,
        group_b: 1,
        style: BracketStyle::Square,
        label_mode: BracketLabelMode::NumericPOrQ,
        hide_if_non_significant: false,
        stroke_width_pt: 0.75,
        font_size_pt: 8.0,
        bracket_step_pt: None,
        cells: None,
    });
    doc53.add_graph_sheet(gs53).unwrap();
    s53 = Session::from_document(doc53);
    ok(&mut s53, "table.convertArchetype", json!({ "sheet_id": "xy53", "target_kind": "Column", "allow_lossy": true }));
    assert!(
        matches!(s53.document().result_sheet(&SheetId::new("anc53")).unwrap().status, ResultStatus::Failed { .. }),
        "incompatible XY->Column Ancova must fail with zero live comparisons"
    );
    assert!(s53.document().result_sheet(&SheetId::new("anc53")).unwrap().pairwise_comparisons.is_empty());
    assert_eq!(
        s53.document().graph_sheet(&SheetId::new("gr53")).unwrap().spec.comparisons.len(),
        1,
        "incompatible bracket is preserved for lossless round-trip while result is Failed"
    );

    let mut sg53 = Session::new();
    ok(&mut sg53, "sheet.createData", json!({ "sheet_id": "grt", "kind": "grouped", "cols": 2, "rows": 4, "replicates": 2 }));
    for r in 0..4 {
        for c in 0..2 {
            for sc in 0..2 {
                ok(
                    &mut sg53,
                    "table.setCell",
                    json!({ "sheet_id": "grt", "row": r, "col": c, "subcol": sc, "value": (r * 3 + c * 10 + sc + 1) as f64 }),
                );
            }
        }
    }
    ok(&mut sg53, "stats.run", json!({ "sheet_id": "ow53", "source_sheet_id": "grt", "kind": "rm_one_way_anova", "multiplicity": "bonferroni" }));
    ok(&mut sg53, "analysis.run", json!({ "sheet_id": "fit53", "source_sheet_id": "grt", "kind": "straight_line", "profile_likelihood_ci": false }));
    let mut gdoc53 = sg53.document().clone();
    let grt_snap = gdoc53.data_sheet(&SheetId::new("grt")).unwrap().clone();
    let mut ggs53 = GraphSheet::new_uninitialized_for_data("ggrt", &grt_snap).unwrap();
    ggs53.spec.comparisons.push(PairwiseBracketSpec {
        result_sheet_id: SheetId::new("ow53"),
        group_a: 0,
        group_b: 1,
        style: BracketStyle::Square,
        label_mode: BracketLabelMode::NumericPOrQ,
        hide_if_non_significant: false,
        stroke_width_pt: 0.75,
        font_size_pt: 8.0,
        bracket_step_pt: None,
        cells: None,
    });
    ggs53.spec.annotations.push(GraphAnnotation::ModelEquation {
        result_sheet_id: SheetId::new("fit53"),
        data_set_index: 1,
        mode: EquationDisplayMode::Substituted,
        bounds_pt: RectPt::new(10.0, 10.0, 80.0, 20.0),
        font_size_pt: 9.0,
        bordered: false,
    });
    gdoc53.add_graph_sheet(ggs53).unwrap();
    sg53 = Session::from_document(gdoc53);
    ok(&mut sg53, "table.convertArchetype", json!({ "sheet_id": "grt", "target_kind": "Column", "allow_lossy": true }));
    assert!(
        sg53.document().graph_sheet(&SheetId::new("ggrt")).unwrap().spec.comparisons.is_empty(),
        "Expanded Grouped->Column must drop compatible OneWayAnova bracket"
    );
    assert!(
        sg53.document().graph_sheet(&SheetId::new("ggrt")).unwrap().spec.annotations.is_empty(),
        "Expanded Grouped->Column must drop stale ModelEquation"
    );
}

#[test]
fn f64_f65_round4_mv_equation_b_within_a_and_rm_delete() {
    // F64: MV(Dose, Alfa, Bravo) -> XY preserves curve-indexed ModelEquation(0) & (1) intact.
    let mut s64 = Session::new();
    ok(
        &mut s64,
        "table.importCsv",
        json!({ "sheet_id": "mv64", "archetype": "multiple_variables", "csv": "Dose,Alfa,Bravo\n1,3,12\n2,5,22\n3,7,32\n4,9,42\n5,11,52\n" }),
    );
    ok(
        &mut s64,
        "fit.run",
        json!({ "sheet_id": "fit64", "source_sheet_id": "mv64", "kind": "straight_line", "mv_x_columns": [0], "mv_y_columns": [1, 2], "profile_likelihood_ci": false }),
    );
    let mut doc64 = s64.document().clone();
    let mv64_snap = doc64.data_sheet(&SheetId::new("mv64")).unwrap().clone();
    let mut gs64 = GraphSheet::new_uninitialized_for_data("gr64", &mv64_snap).unwrap();
    for idx in [0_usize, 1] {
        gs64.spec.annotations.push(GraphAnnotation::ModelEquation {
            result_sheet_id: SheetId::new("fit64"),
            data_set_index: idx,
            mode: EquationDisplayMode::Substituted,
            bounds_pt: RectPt::new(10.0, 10.0 + idx as f64 * 25.0, 80.0, 20.0),
            font_size_pt: 9.0,
            bordered: false,
        });
    }
    doc64.add_graph_sheet(gs64).unwrap();
    s64 = Session::from_document(doc64);
    ok(&mut s64, "table.convertArchetype", json!({ "sheet_id": "mv64", "target_kind": "XY", "allow_lossy": true }));
    let eq_indices: Vec<usize> = s64
        .document()
        .graph_sheet(&SheetId::new("gr64"))
        .unwrap()
        .spec
        .annotations
        .iter()
        .filter_map(|a| match a {
            GraphAnnotation::ModelEquation { data_set_index, .. } => Some(*data_set_index),
            _ => None,
        })
        .collect();
    assert_eq!(eq_indices, vec![0, 1], "MV -> XY must keep curve 0 (Alfa) and curve 1 (Bravo) equations intact");

    // F65(a): 2-way Standard B-within-A brackets remap on reverseRows and deleteRows for both target_f=None & Some(1).
    let mut s65a = Session::new();
    ok(&mut s65a, "sheet.createData", json!({ "sheet_id": "g65", "kind": "grouped", "cols": 2, "rows": 3, "replicates": 2 }));
    for r in 0..3 {
        for c in 0..2 {
            for sc in 0..2 {
                ok(
                    &mut s65a,
                    "table.setCell",
                    json!({ "sheet_id": "g65", "row": r, "col": c, "subcol": sc, "value": (r * 7 + c * 13 + sc + 1) as f64 }),
                );
            }
        }
    }
    ok(&mut s65a, "stats.run", json!({ "sheet_id": "fa_all", "source_sheet_id": "g65", "kind": "two_way_anova", "multiplicity": "tukey" }));
    ok(
        &mut s65a,
        "stats.run",
        json!({ "sheet_id": "fa_b", "source_sheet_id": "g65", "kind": "two_way_anova", "multiplicity": "dunnett", "control_factor": 1, "control_column": 0 }),
    );
    let mut doc65a = s65a.document().clone();
    let g65_snap = doc65a.data_sheet(&SheetId::new("g65")).unwrap().clone();
    let mut gs65a = GraphSheet::new_uninitialized_for_data("gr65", &g65_snap).unwrap();
    for (rid, a, b) in [("fa_all", 11, 12), ("fa_all", 13, 14), ("fa_b", 2, 3), ("fa_b", 4, 5)] {
        gs65a.spec.comparisons.push(PairwiseBracketSpec {
            result_sheet_id: SheetId::new(rid),
            group_a: a,
            group_b: b,
            style: BracketStyle::Square,
            label_mode: BracketLabelMode::NumericPOrQ,
            hide_if_non_significant: false,
            stroke_width_pt: 0.75,
            font_size_pt: 8.0,
            bracket_step_pt: None,
            cells: None,
        });
    }
    doc65a.add_graph_sheet(gs65a).unwrap();
    s65a = Session::from_document(doc65a);
    ok(&mut s65a, "table.reverseRows", json!({ "sheet_id": "g65" }));
    let rev_pairs: Vec<(usize, usize)> =
        s65a.document().graph_sheet(&SheetId::new("gr65")).unwrap().spec.comparisons.iter().map(|c| (c.group_a, c.group_b)).collect();
    assert_eq!(rev_pairs, vec![(15, 16), (13, 14), (6, 7), (4, 5)], "reverseRows must remap B-within-A brackets");
    ok(&mut s65a, "table.reverseRows", json!({ "sheet_id": "g65" }));
    ok(&mut s65a, "table.deleteRows", json!({ "sheet_id": "g65", "rows": [0] }));
    let del_pairs: Vec<(usize, usize)> =
        s65a.document().graph_sheet(&SheetId::new("gr65")).unwrap().spec.comparisons.iter().map(|c| (c.group_a, c.group_b)).collect();
    assert_eq!(del_pairs, vec![(8, 9), (2, 3)], "deleteRows([0]) must drop row-0 B-within-A brackets and remap row-1");

    // F65(b): Deleting col 0 of Grouped run-blocked OneWayAnova(RepeatedMeasures) poisons naming Ctrl.
    let mut s65b = Session::new();
    ok(&mut s65b, "sheet.createData", json!({ "sheet_id": "rb65", "kind": "grouped", "cols": 3, "rows": 3, "replicates": 2 }));
    ok(&mut s65b, "table.setTitles", json!({ "sheet_id": "rb65", "titles": ["Ctrl", "Low", "High"] }));
    for r in 0..3 {
        for c in 0..3 {
            for sc in 0..2 {
                ok(
                    &mut s65b,
                    "table.setCell",
                    json!({ "sheet_id": "rb65", "row": r, "col": c, "subcol": sc, "value": (r * 5 + c * 10 + sc + 1) as f64 }),
                );
            }
        }
    }
    ok(&mut s65b, "stats.run", json!({ "sheet_id": "rm65", "source_sheet_id": "rb65", "kind": "rm_one_way_anova", "multiplicity": "bonferroni" }));
    let out = ok(&mut s65b, "table.deleteColumns", json!({ "sheet_id": "rb65", "cols": [0] }));
    assert!(out.warnings.iter().any(|w| w.contains("Ctrl")), "deleting baseline col 0 must warn naming Ctrl: {:?}", out.warnings);
    assert!(matches!(s65b.document().result_sheet(&SheetId::new("rm65")).unwrap().status, ResultStatus::Failed { .. }));
}

#[test]
fn f62_f63_f66_round4_nnt_defaults_boundary_windows_and_csv_mv_pin() {
    // F62: Oriented NNT with implicit default 0 remaps on reverseRows/insertColumn and poisons on delete.
    let mut s62 = Session::new();
    ok(&mut s62, "sheet.createData", json!({ "sheet_id": "ct62", "kind": "contingency", "cols": 2, "rows": 2 }));
    ok(&mut s62, "table.setTitles", json!({ "sheet_id": "ct62", "titles": ["Event", "NoEvent"], "row_titles": ["Treated", "Control"] }));
    for (r, row) in [[10.0, 40.0], [25.0, 25.0]].iter().enumerate() {
        for (c, &v) in row.iter().enumerate() {
            ok(&mut s62, "table.setCell", json!({ "sheet_id": "ct62", "row": r, "col": c, "value": v }));
        }
    }
    ok(&mut s62, "stats.run", json!({ "sheet_id": "res62", "source_sheet_id": "ct62", "kind": "contingency", "nnt_outcome_is_adverse": true }));
    ok(&mut s62, "table.reverseRows", json!({ "sheet_id": "ct62" }));
    ok(&mut s62, "table.insertColumn", json!({ "sheet_id": "ct62", "at_col": 0, "title": "Extra" }));
    assert!(matches!(
        s62.document().result_sheet(&SheetId::new("res62")).unwrap().analysis.kind,
        AnalysisKind::Contingency(ref c) if c.nnt_treatment_row == Some(1) && c.nnt_outcome_column == Some(1)
    ));
    let del_r = ok(&mut s62, "table.deleteRows", json!({ "sheet_id": "ct62", "rows": [1] }));
    assert!(del_r.warnings.iter().any(|w| w.contains("Treated")), "deleting NNT treatment row must warn: {:?}", del_r.warnings);
    assert!(matches!(
        s62.document().result_sheet(&SheetId::new("res62")).unwrap().analysis.kind,
        AnalysisKind::Contingency(ref c) if c.nnt_treatment_row == Some(super::remap_analysis::POISON_COL_SENTINEL)
    ));

    // F63: Normalize(FirstRow, LastRow) & overlapping OlsLinearWithX reject reverseRows & non-blank insert paste, while allowing blank insertRows.
    let mut s63 = Session::new();
    ok(&mut s63, "sheet.createData", json!({ "sheet_id": "xy63", "kind": "xy", "cols": 1, "rows": 3 }));
    ok(&mut s63, "table.setXCells", json!({ "sheet_id": "xy63", "start_row": 0, "values": [1, 2, 3] }));
    for (r, v) in [10.0, 20.0, 30.0].iter().enumerate() {
        ok(&mut s63, "table.setCell", json!({ "sheet_id": "xy63", "row": r, "col": 0, "value": v }));
    }
    ok(
        &mut s63,
        "transform.run",
        json!({ "sheet_id": "norm63", "source_sheet_id": "xy63", "kind": "normalize", "zero_anchor": "FirstRow", "hundred_anchor": "LastRow" }),
    );
    ok(
        &mut s63,
        "transform.run",
        json!({ "sheet_id": "rb63", "source_sheet_id": "xy63", "kind": "remove_baseline", "baseline_kind": { "OlsLinearWithX": { "first_k": 2, "last_k": 2 } } }),
    );
    let rev_err = s63.execute("table.reverseRows", json!({ "sheet_id": "xy63" })).unwrap_err();
    assert_eq!(rev_err.code, ErrorCode::Conflict);
    let paste_err = s63.execute("table.paste", json!({ "sheet_id": "xy63", "mode": "insert_rows", "start_row": 0, "text": "0\t99\n" })).unwrap_err();
    assert_eq!(paste_err.code, ErrorCode::Conflict);
    let csv_app_err = s63
        .execute("table.importCsv", json!({ "sheet_id": "xy63", "replace": false, "mode": "append_rows", "has_header": false, "csv": "4,99\n" }))
        .unwrap_err();
    assert_eq!(csv_app_err.code, ErrorCode::Conflict);
    ok(&mut s63, "table.insertRows", json!({ "sheet_id": "xy63", "at_row": 0, "count": 1 }));

    // F66: table.importCsv mode="insert_rows" pins MV EntryOrder categorical levels before prepending a new level.
    let mut s66 = Session::new();
    ok(&mut s66, "table.importCsv", json!({ "sheet_id": "mv66", "archetype": "multiple_variables", "csv": "Group,Y\nBeta,10\nAlpha,20\n" }));
    ok(
        &mut s66,
        "table.importCsv",
        json!({ "sheet_id": "mv66", "replace": false, "mode": "insert_rows", "start_row": 0, "has_header": false, "csv": "Zeta,99\n" }),
    );
    let TableArchetype::MultipleVariables(mv66) = &s66.document().data_sheet(&SheetId::new("mv66")).unwrap().archetype else {
        panic!("expected MV table");
    };
    assert_eq!(
        mv66.variables[0].level_order.order,
        curvebook_doc::LevelOrderKind::Explicit(vec![String::from("Beta"), String::from("Alpha")]),
        "importCsv insert_rows must pin MV EntryOrder levels before inserting row 0"
    );
}
