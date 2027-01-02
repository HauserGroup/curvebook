//! Domain tests for `ResultSheet::observation_accounting` and synchronized methods-report prose
//! across paired analyses, listwise/REML ANOVA, regression (OLS linear, Deming, nonlinear,
//! Passing-Bablok, simple logistic, GLM), survival (Kaplan-Meier, Cox PH), and unpaired analyses.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use crate::prelude::*;
use curvebook_engine::methods_report::{ReportScope, generate_methods_report_with_scope};
use curvebook_testkit::paired_omission_column_sheet;

const OVERCLAIM: &str = "all finite active observations were included";
const EXPECTED_PAIRED: PairedObservationAccounting =
    PairedObservationAccounting { pairs_analyzed: 4, omitted_excluded: 1, omitted_non_numeric: 1, omitted_missing_partner: 1 };

fn run_spec(session: &mut Session, cmd: &str, id: &str, source_id: &str, kind: AnalysisKind) {
    let spec = AnalysisSpec::new(id, source_id, kind).unwrap();
    ok_cmd(session, cmd, json!({ "spec": spec }));
}

fn paired_doc() -> ProjectDocument {
    let mut doc = ProjectDocument::new("Paired accounting").unwrap();
    doc.add_data_sheet(paired_omission_column_sheet("paired").unwrap()).unwrap();
    doc
}

fn run_paired(kind: &str) -> (Session, String) {
    let mut session = Session::from_document(paired_doc());
    let id = format!("res-{kind}");
    ok_cmd(&mut session, "stats.run", json!({ "source_sheet_id": "paired", "sheet_id": id, "kind": kind }));
    (session, id)
}

fn assert_reports_contain(session: &Session, sheet_id: &str, expected_substring: &str, context: &str) {
    let sid = SheetId::new(sheet_id);
    for fmt in [ReportFormat::PlainText, ReportFormat::Markdown, ReportFormat::Latex] {
        for scope in [ReportScope::FullReport, ReportScope::Methods] {
            let report = generate_methods_report_with_scope(session.document(), &sid, fmt, scope).unwrap();
            assert!(!report.contains(OVERCLAIM), "{context} {fmt:?} {scope:?}:\n{report}");
            assert!(report.contains(expected_substring), "{context} {fmt:?} {scope:?}: expected `{expected_substring}` in:\n{report}");
        }
    }
}

fn assert_checklist_metric(session: &Session, sheet_id: &str, assumption: &str, expected: &str, context: &str) {
    let chk = rs(session, sheet_id)
        .checklist
        .iter()
        .find(|c| c.assumption == assumption)
        .unwrap_or_else(|| panic!("{context}: missing checklist row `{assumption}`"));
    assert_eq!(chk.diagnostic_metric.as_deref(), Some(expected), "{context}");
}

#[test]
fn paired_analyses_report_pairs_analyzed_and_omitted_by_reason() {
    for kind in ["paired_t", "ratio_paired_t", "wilcoxon", "paired_sign_test", "bland_altman"] {
        let (session, id) = run_paired(kind);
        let res = rs(&session, &id);
        assert_eq!((&res.status, res.paired_observation_accounting()), (&ResultStatus::UpToDate, Some(EXPECTED_PAIRED)), "{kind}");
        assert_checklist_metric(&session, &id, "Complete-case row alignment", "3 row(s) omitted; 4 retained", kind);

        let sid = SheetId::new(&id);
        for format in [ReportFormat::Markdown, ReportFormat::PlainText, ReportFormat::Latex] {
            let report = generate_methods_report(session.document(), &sid, format).unwrap();
            assert!(!report.contains(OVERCLAIM), "{kind} {format:?}:\n{report}");
            assert!(
                report.contains(
                    "4 complete pair(s) analyzed; 3 row(s) omitted by complete-case pairing (1 missing a partner value, 1 containing an excluded cell, 1 containing a non-numeric cell)."
                ),
                "{kind} {format:?}:\n{report}"
            );
        }
    }
}

#[test]
fn complete_pairs_report_no_omissions() {
    let mut doc = paired_doc();
    let Some(TableArchetype::Column(col)) = doc.data_sheet_mut(&SheetId::new("paired")).map(|ds| &mut ds.archetype) else {
        panic!("paired column table");
    };
    for r in 3..=6 {
        col.data_sets[0].cells[r][0] = Cell::empty();
        col.data_sets[1].cells[r][0] = Cell::empty();
    }
    let mut session = Session::from_document(doc);
    ok_cmd(&mut session, "stats.run", json!({ "source_sheet_id": "paired", "sheet_id": "res", "kind": "paired_t" }));
    let report = generate_methods_report(session.document(), &SheetId::new("res"), ReportFormat::PlainText).unwrap();
    assert!(
        report.contains("4 complete pair(s) analyzed; no rows omitted.")
            && report.contains("0 cells masked as excluded prior to analysis.")
            && !report.contains(OVERCLAIM),
        "{report}"
    );
}

#[test]
fn stale_result_does_not_report_pairing_counts() {
    let (session, id) = run_paired("paired_t");
    let sid = SheetId::new(id);
    let mut doc = session.document().clone();
    doc.result_sheet_mut(&sid).unwrap().status = ResultStatus::Dirty;
    let report = generate_methods_report(&doc, &sid, ReportFormat::PlainText).unwrap();
    assert!(!report.contains("Paired observations"), "{report}");
}

#[test]
fn unpaired_analysis_makes_no_inclusion_claim() {
    let mut sheet = col_sheet("unpaired", "Unpaired data", &[("", &[10.0, 11.0, 12.0, 13.0]), ("", &[14.0, 15.0, 16.0, 17.0])]);
    if let TableArchetype::Column(col) = &mut sheet.archetype {
        col.data_sets[1].cells[3][0] = Cell::text("lost");
    }
    let mut session = session_with("Unpaired", vec![sheet]);
    ok_cmd(&mut session, "stats.run", json!({ "source_sheet_id": "unpaired", "sheet_id": "res", "kind": "unpaired_t" }));
    let res = rs(&session, "res");
    assert_eq!(res.paired_observation_accounting(), None);
    assert_eq!(
        res.observation_accounting(),
        Some(&ObservationAccounting {
            ignored_non_numeric_cells: 1,
            excluded_cells: 0,
            ..ObservationAccounting::new(ObservationAccountingKind::Unpaired, 7)
        })
    );
    let report = generate_methods_report(session.document(), &SheetId::new("res"), ReportFormat::PlainText).unwrap();
    assert!(
        !report.contains(OVERCLAIM)
            && report.contains("0 cells masked as excluded prior to analysis.")
            && report.contains("7 active numeric observation(s) analyzed; 1 non-numeric cell(s) ignored."),
        "{report}"
    );
}

#[test]
fn listwise_anova_and_multifactor_report_exact_observation_accounting() {
    let mut col = ColumnTable::new(ColumnDesignHint::PairedRepeatedMeasures, 3, 8).unwrap();
    for (idx, title) in ["Baseline", "Low", "High"].into_iter().enumerate() {
        col.data_sets[idx].title = String::from(title);
    }
    let rm_rows = [
        [Cell::number(10.0), Cell::number(14.0), Cell::number(20.0)],
        [Cell::number(11.0), Cell::number(15.5), Cell::number(21.0)],
        [Cell::number(9.5), Cell::number(13.5), Cell::number(19.0)],
        [Cell::number(12.0), Cell::number(16.0), Cell::number(22.0)],
        [Cell::number(10.5), Cell::number(15.0), Cell::number(20.5)],
        [Cell::number(11.0), Cell::empty(), Cell::number(19.5)],
        [Cell::number(10.0), Cell::excluded_number(50.0), Cell::number(20.0)],
        [Cell::text("bad"), Cell::number(14.5), Cell::number(21.5)],
    ];
    for (r, row) in rm_rows.into_iter().enumerate() {
        for (c, cell) in row.into_iter().enumerate() {
            col.data_sets[c].cells[r][0] = cell;
        }
    }
    let mut session = session_with("RM ANOVA accounting", vec![DataSheet::new("rm1", "RM 1-Way", TableArchetype::Column(col)).unwrap()]);

    // Friedman uses complete-case listwise filtering: 5 complete blocks, 3 omitted.
    run_spec(
        &mut session,
        "stats.run",
        "res-friedman",
        "rm1",
        AnalysisKind::OneWayAnova(OneWayAnovaSpec { method: OneWayMethod::Friedman, ..OneWayAnovaSpec::default() }),
    );
    let friedman_acc = rs(&session, "res-friedman").observation_accounting().unwrap();
    assert_eq!(friedman_acc.kind, ObservationAccountingKind::ListwiseAnova);
    assert_eq!(friedman_acc.analyzed, 5);
    assert_eq!((friedman_acc.omitted_missing, friedman_acc.omitted_excluded, friedman_acc.omitted_non_numeric), (1, 1, 1));
    assert_eq!((friedman_acc.rows_omitted(), friedman_acc.ignored_non_numeric_cells, friedman_acc.excluded_cells), (3, 1, 1));
    assert_checklist_metric(&session, "res-friedman", "Complete-case row alignment", "3 row(s) omitted; 5 retained", "res-friedman");
    assert_reports_contain(
        &session,
        "res-friedman",
        "5 complete row(s)/block(s) analyzed; 3 row(s) omitted by listwise filtering (1 missing a required value, 1 containing an excluded cell, 1 containing a non-numeric cell). 1 non-numeric cell(s) ignored.",
        "res-friedman",
    );

    // 1-way RM with missing/excluded/non-numeric cells engages mixed-effects REML and retains all 21 active measurements.
    run_spec(
        &mut session,
        "stats.run",
        "res-rm-reml",
        "rm1",
        AnalysisKind::OneWayAnova(OneWayAnovaSpec {
            mixed_effects_reml: false,
            sphericity_correction: curvebook_doc::RmSphericityCorrection::GreenhouseGeisser,
            ..OneWayAnovaSpec::for_method(OneWayMethod::RepeatedMeasures)
        }),
    );
    let reml_acc = rs(&session, "res-rm-reml").observation_accounting().unwrap();
    assert_eq!(
        (reml_acc.kind, reml_acc.analyzed, reml_acc.ignored_non_numeric_cells, reml_acc.excluded_cells),
        (ObservationAccountingKind::MixedEffectsAnova, 21, 1, 1)
    );
    assert_reports_contain(
        &session,
        "res-rm-reml",
        "21 active observation(s) analyzed by mixed-effects REML (no listwise subject deletion). 1 non-numeric cell(s) ignored.",
        "res-rm-reml",
    );

    // Complete 1-way RM ANOVA uses classical listwise accounting with 0 omitted rows.
    let complete_col = col_sheet(
        "rm1-complete",
        "RM Complete",
        &[("A", &[10.0, 11.0, 9.5, 12.0, 10.5]), ("B", &[14.0, 15.5, 13.5, 16.0, 15.0]), ("C", &[20.0, 21.0, 19.0, 22.0, 20.5])],
    );
    let mut complete_rm_session = session_with("RM Complete", vec![complete_col]);
    run_spec(
        &mut complete_rm_session,
        "stats.run",
        "res-rm-complete",
        "rm1-complete",
        AnalysisKind::OneWayAnova(OneWayAnovaSpec {
            mixed_effects_reml: false,
            sphericity_correction: curvebook_doc::RmSphericityCorrection::GreenhouseGeisser,
            ..OneWayAnovaSpec::for_method(OneWayMethod::RepeatedMeasures)
        }),
    );
    let comp_acc = rs(&complete_rm_session, "res-rm-complete").observation_accounting().unwrap();
    assert_eq!((comp_acc.kind, comp_acc.analyzed, comp_acc.rows_omitted()), (ObservationAccountingKind::ListwiseAnova, 5, 0));
    assert_reports_contain(&complete_rm_session, "res-rm-complete", "5 complete row(s)/block(s) analyzed; no rows omitted.", "res-rm-complete");

    // 2-way RM ANOVA on Grouped table engages REML when a cell is non-numeric.
    let mut grp = GroupedTable::new(SubcolumnMode::RawReplicates(3), 2, 2).unwrap();
    grp.row_titles = vec![String::from("T1"), String::from("T2")];
    grp.data_sets[0].title = String::from("Ctrl");
    grp.data_sets[1].title = String::from("Drug");
    let gvals = [[[10.0, 11.0, 12.0], [14.0, 15.0, 16.0]], [[18.0, 19.0, 20.0], [24.0, 25.0, 26.0]]];
    for (r, row_groups) in gvals.iter().enumerate() {
        for (c, reps) in row_groups.iter().enumerate() {
            for (s, &v) in reps.iter().enumerate() {
                grp.data_sets[c].cells[r][s] = Cell::number(v);
            }
        }
    }
    grp.data_sets[1].cells[1][2] = Cell::text("err");
    let mut grp_session = session_with("2-way RM", vec![DataSheet::new("grp2", "Grouped 2-Way", TableArchetype::Grouped(grp)).unwrap()]);
    run_spec(
        &mut grp_session,
        "stats.run",
        "res-rm2",
        "grp2",
        AnalysisKind::FactorialAnova(FactorialAnovaSpec {
            repeated_measures: RepeatedMeasuresDesign::RowFactorMatched,
            fit_reml_on_missing: true,
            ..FactorialAnovaSpec::default()
        }),
    );
    let rm2_acc = rs(&grp_session, "res-rm2").observation_accounting().unwrap();
    assert_eq!((rm2_acc.kind, rm2_acc.analyzed, rm2_acc.ignored_non_numeric_cells), (ObservationAccountingKind::MixedEffectsAnova, 11, 1));
    assert_reports_contain(
        &grp_session,
        "res-rm2",
        "11 active observation(s) analyzed by mixed-effects REML (no listwise subject deletion). 1 non-numeric cell(s) ignored.",
        "res-rm2",
    );
}

#[test]
fn multifactor_anova_reports_exact_listwise_observation_accounting() {
    let mut mv = MultipleVariablesTable::new(3, 15).unwrap();
    for (idx, (title, role)) in
        [("Dose", VariableRole::Categorical), ("Sex", VariableRole::Categorical), ("Outcome", VariableRole::Continuous)].into_iter().enumerate()
    {
        mv.variables[idx].title = String::from(title);
        mv.variables[idx].lock_role(role);
    }
    let complete_mv = [
        ("Low", "F", 10.0),
        ("Low", "F", 11.0),
        ("Low", "F", 12.0),
        ("Low", "M", 13.0),
        ("Low", "M", 14.0),
        ("Low", "M", 15.0),
        ("High", "F", 20.0),
        ("High", "F", 21.0),
        ("High", "F", 22.0),
        ("High", "M", 25.0),
        ("High", "M", 26.0),
        ("High", "M", 27.0),
    ];
    for (r, (d, s, y)) in complete_mv.into_iter().enumerate() {
        mv.variables[0].cells[r] = Cell::text(d);
        mv.variables[1].cells[r] = Cell::text(s);
        mv.variables[2].cells[r] = Cell::number(y);
    }
    let tail = [
        (Cell::text("Low"), Cell::empty(), Cell::number(11.5)),
        (Cell::text("High"), Cell::text("F"), Cell::excluded_number(99.0)),
        (Cell::text("High"), Cell::text("M"), Cell::text("invalid")),
    ];
    for (offset, (c0, c1, c2)) in tail.into_iter().enumerate() {
        mv.variables[0].cells[12 + offset] = c0;
        mv.variables[1].cells[12 + offset] = c1;
        mv.variables[2].cells[12 + offset] = c2;
    }

    let mut mv_session =
        session_with("Multifactor ANOVA", vec![DataSheet::new("mv-fac", "MV Factorial", TableArchetype::MultipleVariables(mv)).unwrap()]);
    run_spec(
        &mut mv_session,
        "stats.run",
        "res-mv-fac",
        "mv-fac",
        AnalysisKind::FactorialAnova(FactorialAnovaSpec {
            response_column: Some(2),
            multifactor_columns: vec![0, 1],
            ..FactorialAnovaSpec::default()
        }),
    );
    let mv_acc = rs(&mv_session, "res-mv-fac").observation_accounting().unwrap();
    assert_eq!(mv_acc.kind, ObservationAccountingKind::ListwiseAnova);
    assert_eq!(mv_acc.analyzed, 12);
    assert_eq!((mv_acc.omitted_missing, mv_acc.omitted_excluded, mv_acc.omitted_non_numeric), (1, 1, 1));
    assert_eq!((mv_acc.ignored_non_numeric_cells, mv_acc.excluded_cells), (1, 1));
    assert_checklist_metric(&mv_session, "res-mv-fac", "Complete-case row alignment", "3 row(s) omitted; 12 retained", "res-mv-fac");
    assert_checklist_metric(&mv_session, "res-mv-fac", "Numeric input validation", "1 non-numeric cell(s) ignored", "res-mv-fac");
    assert_reports_contain(
        &mv_session,
        "res-mv-fac",
        "12 complete row(s)/block(s) analyzed; 3 row(s) omitted by listwise filtering (1 missing a required value, 1 containing an excluded cell, 1 containing a non-numeric cell). 1 non-numeric cell(s) ignored.",
        "res-mv-fac",
    );
}

#[test]
fn regression_families_report_exact_observation_accounting() {
    let mut xy = XyTable::new(SubcolumnMode::Single, 1, 10).unwrap();
    xy.x_title = String::from("Conc");
    xy.data_sets[0].title = String::from("Signal");
    let xy_rows = [
        (Cell::number(1.0), Cell::number(3.1)),
        (Cell::number(2.0), Cell::number(5.0)),
        (Cell::number(3.0), Cell::number(7.2)),
        (Cell::number(4.0), Cell::number(8.9)),
        (Cell::number(5.0), Cell::number(11.1)),
        (Cell::number(6.0), Cell::number(13.0)),
        (Cell::number(20.0), Cell::number(41.0)),
        (Cell::number(7.0), Cell::empty()),
        (Cell::number(8.0), Cell::excluded_number(99.0)),
        (Cell::number(9.0), Cell::text("n/a")),
    ];
    for (r, (xc, yc)) in xy_rows.into_iter().enumerate() {
        xy.x_cells[r][0] = xc;
        xy.data_sets[0].cells[r][0] = yc;
    }
    let mut session = session_with("Regression accounting", vec![DataSheet::new("xy-reg", "XY Reg", TableArchetype::Xy(xy)).unwrap()]);

    let mut nl_spec = NonlinearFitSpec::new("straight_line");
    nl_spec.x_range_filter = Some((Some(1.0), Some(6.0)));
    for (id, kind) in [
        (
            "res-lin",
            AnalysisKind::LinearRegression(LinearRegressionSpec { x_range_filter: Some((Some(1.0), Some(6.0))), ..LinearRegressionSpec::default() }),
        ),
        (
            "res-deming",
            AnalysisKind::LinearRegression(LinearRegressionSpec {
                deming_model_ii: true,
                x_range_filter: Some((Some(1.0), Some(6.0))),
                ..LinearRegressionSpec::default()
            }),
        ),
        ("res-nl", AnalysisKind::NonlinearRegression(Box::new(nl_spec))),
    ] {
        run_spec(&mut session, "fit.run", id, "xy-reg", kind);
        let acc = rs(&session, id).observation_accounting().unwrap_or_else(|| panic!("{id}: missing observation_accounting"));
        assert_eq!((acc.kind, acc.analyzed, acc.rows_omitted()), (ObservationAccountingKind::Regression, 6, 4), "{id}");
        assert_eq!((acc.omitted_missing, acc.omitted_excluded, acc.omitted_non_numeric, acc.omitted_out_of_range), (1, 1, 1, 1), "{id}");
        assert_eq!((acc.ignored_non_numeric_cells, acc.excluded_cells), (1, 1), "{id}");
        assert_checklist_metric(&session, id, "Complete-case row alignment", "4 row(s) omitted; 6 retained", id);
        assert_checklist_metric(&session, id, "Numeric input validation", "1 non-numeric cell(s) ignored", id);
        assert_reports_contain(
            &session,
            id,
            "6 observation(s) analyzed; 4 row(s)/observation(s) omitted (1 missing a required value, 1 containing an excluded cell, 1 containing a non-numeric cell, 1 outside configured X/Y range bounds). 1 non-numeric cell(s) ignored.",
            id,
        );
    }

    // Passing-Bablok on XY table (no range filter -> 7 analyzed, 3 omitted).
    ok_cmd(&mut session, "stats.run", json!({ "source_sheet_id": "xy-reg", "sheet_id": "res-pb", "kind": "passing_bablok" }));
    let pb_acc = rs(&session, "res-pb").observation_accounting().unwrap();
    assert_eq!((pb_acc.kind, pb_acc.analyzed), (ObservationAccountingKind::Regression, 7));
    assert_eq!((pb_acc.omitted_missing, pb_acc.omitted_excluded, pb_acc.omitted_non_numeric), (1, 1, 1));
    assert_reports_contain(
        &session,
        "res-pb",
        "7 observation(s) analyzed; 3 row(s)/observation(s) omitted (1 missing a required value, 1 containing an excluded cell, 1 containing a non-numeric cell). 1 non-numeric cell(s) ignored.",
        "res-pb",
    );

    // Simple logistic regression on binary XY table.
    let mut sl_xy = XyTable::new(SubcolumnMode::Single, 1, 13).unwrap();
    sl_xy.x_title = String::from("Dose");
    sl_xy.data_sets[0].title = String::from("Response");
    for (r, (x, y)) in [(1.0, 0.0), (2.0, 0.0), (3.0, 0.0), (4.0, 0.0), (5.0, 1.0), (6.0, 0.0), (7.0, 1.0), (8.0, 1.0), (9.0, 1.0), (10.0, 1.0)]
        .into_iter()
        .enumerate()
    {
        sl_xy.x_cells[r][0] = Cell::number(x);
        sl_xy.data_sets[0].cells[r][0] = Cell::number(y);
    }
    for (offset, (xc, yc)) in
        [(Cell::empty(), Cell::number(1.0)), (Cell::number(11.0), Cell::excluded_number(1.0)), (Cell::number(12.0), Cell::text("err"))]
            .into_iter()
            .enumerate()
    {
        sl_xy.x_cells[10 + offset][0] = xc;
        sl_xy.data_sets[0].cells[10 + offset][0] = yc;
    }
    let mut sl_session = session_with("Simple Logistic", vec![DataSheet::new("xy-sl", "XY SL", TableArchetype::Xy(sl_xy)).unwrap()]);
    ok_cmd(&mut sl_session, "stats.run", json!({ "source_sheet_id": "xy-sl", "sheet_id": "res-sl", "kind": "simple_logistic" }));
    let sl_acc = rs(&sl_session, "res-sl").observation_accounting().unwrap();
    assert_eq!(
        (sl_acc.kind, sl_acc.analyzed, sl_acc.ignored_non_numeric_cells, sl_acc.excluded_cells),
        (ObservationAccountingKind::Regression, 10, 1, 1)
    );
    assert_eq!((sl_acc.omitted_missing, sl_acc.omitted_excluded, sl_acc.omitted_non_numeric), (1, 1, 1));
    assert_reports_contain(
        &sl_session,
        "res-sl",
        "10 observation(s) analyzed; 3 row(s)/observation(s) omitted (1 missing a required value, 1 containing an excluded cell, 1 containing a non-numeric cell). 1 non-numeric cell(s) ignored.",
        "res-sl",
    );

    // GLM (Linear, Logistic, Poisson) on MV table.
    let mut mv = MultipleVariablesTable::new(4, 13).unwrap();
    for (idx, title) in ["X", "Y_lin", "Y_bin", "Y_cnt"].into_iter().enumerate() {
        mv.variables[idx].title = String::from(title);
        mv.variables[idx].lock_role(VariableRole::Continuous);
    }
    for (r, (x, yl, yb, yc)) in [
        (1.0, 2.1, 0.0, 1.0),
        (2.0, 4.0, 0.0, 2.0),
        (3.0, 6.2, 0.0, 3.0),
        (4.0, 7.9, 0.0, 4.0),
        (5.0, 10.1, 1.0, 6.0),
        (6.0, 12.0, 0.0, 7.0),
        (7.0, 14.2, 1.0, 10.0),
        (8.0, 16.0, 1.0, 13.0),
        (9.0, 18.1, 1.0, 16.0),
        (10.0, 20.0, 1.0, 21.0),
    ]
    .into_iter()
    .enumerate()
    {
        mv.variables[0].cells[r] = Cell::number(x);
        mv.variables[1].cells[r] = Cell::number(yl);
        mv.variables[2].cells[r] = Cell::number(yb);
        mv.variables[3].cells[r] = Cell::number(yc);
    }
    for (offset, (c0, c1, c2, c3)) in [
        (Cell::empty(), Cell::number(5.0), Cell::number(1.0), Cell::number(5.0)),
        (Cell::excluded_number(11.0), Cell::number(22.0), Cell::number(1.0), Cell::number(25.0)),
        (Cell::text("bad_x"), Cell::number(24.0), Cell::number(1.0), Cell::number(28.0)),
    ]
    .into_iter()
    .enumerate()
    {
        mv.variables[0].cells[10 + offset] = c0;
        mv.variables[1].cells[10 + offset] = c1;
        mv.variables[2].cells[10 + offset] = c2;
        mv.variables[3].cells[10 + offset] = c3;
    }

    let mut glm_session = session_with("GLM accounting", vec![DataSheet::new("mv-glm", "MV GLM", TableArchetype::MultipleVariables(mv)).unwrap()]);
    for (id, family, y_col) in
        [("res-glm-lin", GlmFamily::Linear, 1), ("res-glm-log", GlmFamily::Logistic, 2), ("res-glm-pois", GlmFamily::Poisson, 3)]
    {
        run_spec(
            &mut glm_session,
            "stats.run",
            id,
            "mv-glm",
            AnalysisKind::GeneralizedLinearModel(GlmSpec { family, response_column: y_col, predictor_columns: vec![0], ..GlmSpec::default() }),
        );
        let acc = rs(&glm_session, id).observation_accounting().unwrap_or_else(|| panic!("{id}: missing observation_accounting"));
        assert_eq!(
            (acc.kind, acc.analyzed, acc.ignored_non_numeric_cells, acc.excluded_cells),
            (ObservationAccountingKind::Regression, 10, 1, 1),
            "{id}"
        );
        assert_eq!((acc.omitted_missing, acc.omitted_excluded, acc.omitted_non_numeric), (1, 1, 1), "{id}");
        assert_checklist_metric(&glm_session, id, "Complete-case row alignment", "3 row(s) omitted; 10 retained", id);
        assert_reports_contain(
            &glm_session,
            id,
            "10 observation(s) analyzed; 3 row(s)/observation(s) omitted (1 missing a required value, 1 containing an excluded cell, 1 containing a non-numeric cell). 1 non-numeric cell(s) ignored.",
            id,
        );
    }
}

#[test]
fn survival_analyses_report_subjects_events_censored_and_omitted_rows() {
    let mut st = SurvivalTable::new(2, 11).unwrap();
    st.time_title = String::from("Days");
    st.cohorts[0].title = String::from("Placebo");
    st.cohorts[1].title = String::from("Drug");
    let st_rows: [(Cell, Cell, Cell); 11] = [
        (Cell::number(5.0), Cell::number(1.0), Cell::empty()),
        (Cell::number(10.0), Cell::number(1.0), Cell::empty()),
        (Cell::number(12.0), Cell::number(0.0), Cell::empty()),
        (Cell::number(18.0), Cell::number(1.0), Cell::empty()),
        (Cell::number(8.0), Cell::empty(), Cell::number(1.0)),
        (Cell::number(15.0), Cell::empty(), Cell::number(0.0)),
        (Cell::number(22.0), Cell::empty(), Cell::number(1.0)),
        (Cell::number(30.0), Cell::empty(), Cell::number(0.0)),
        (Cell::number(25.0), Cell::excluded_number(1.0), Cell::empty()),
        (Cell::empty(), Cell::empty(), Cell::number(1.0)),
        (Cell::number(28.0), Cell::number(9.0), Cell::empty()),
    ];
    for (r, (t, c0, c1)) in st_rows.into_iter().enumerate() {
        st.times[r] = t;
        st.cohorts[0].cells[r][0] = c0;
        st.cohorts[1].cells[r][0] = c1;
    }
    let mut km_session = session_with("KM Survival", vec![DataSheet::new("surv-1", "Survival Table", TableArchetype::Survival(st)).unwrap()]);
    run_spec(
        &mut km_session,
        "stats.run",
        "res-km-table",
        "surv-1",
        AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier {
            log_rank_mantel_cox: true,
            gehan_breslow_wilcoxon: false,
            trend_test: false,
            asymmetrical_greenwood_ci: true,
            multiplicity: MultiplicitySpec::default(),
            mv_time_column: None,
            mv_status_column: None,
            mv_group_column: None,
            treat_other_as: SurvivalOtherValuePolicy::Exclude,
            status_codes: Some(curvebook_doc::SurvivalStatusCodes {
                event: Some(curvebook_doc::SurvivalStatusCode::Number(1.0)),
                censored: Some(curvebook_doc::SurvivalStatusCode::Number(0.0)),
            }),
            ratio_median_ci: false,
            mv_status_columns: Vec::new(),
            mv_group_columns: Vec::new(),
            compute_rmst: false,
            rmst_horizon: None,
            reference_group: None,
            display_metric: None,
        }),
    );
    let km_acc = rs(&km_session, "res-km-table").observation_accounting().unwrap();
    assert_eq!(
        (km_acc.kind, km_acc.analyzed, km_acc.events, km_acc.censored, km_acc.excluded_cells),
        (ObservationAccountingKind::Survival, 8, Some(5), Some(3), 1)
    );
    assert_eq!((km_acc.omitted_missing, km_acc.omitted_excluded, km_acc.omitted_invalid), (1, 1, 1));
    assert_checklist_metric(&km_session, "res-km-table", "Complete-case row alignment", "3 row(s) omitted; 8 retained", "res-km-table");
    assert_reports_contain(
        &km_session,
        "res-km-table",
        "8 subject(s) analyzed (5 event(s), 3 censored); 3 row(s) omitted (1 missing a required value, 1 containing an excluded cell, 1 with an excluded or invalid domain value).",
        "res-km-table",
    );

    // Kaplan-Meier & Cox PH on MultipleVariablesTable.
    let mut mv = MultipleVariablesTable::new(4, 14).unwrap();
    for (idx, (title, role)) in [
        ("Time", VariableRole::Continuous),
        ("Status", VariableRole::Continuous),
        ("Arm", VariableRole::Categorical),
        ("Age", VariableRole::Continuous),
    ]
    .into_iter()
    .enumerate()
    {
        mv.variables[idx].title = String::from(title);
        mv.variables[idx].lock_role(role);
    }
    for (r, (t, s, arm, age)) in [
        (4.0, 1.0, "Ctrl", 65.0),
        (7.0, 1.0, "Ctrl", 70.0),
        (10.0, 0.0, "Ctrl", 58.0),
        (12.0, 1.0, "Ctrl", 63.0),
        (15.0, 0.0, "Ctrl", 55.0),
        (9.0, 1.0, "Drug", 61.0),
        (14.0, 1.0, "Drug", 66.0),
        (18.0, 0.0, "Drug", 52.0),
        (22.0, 1.0, "Drug", 60.0),
        (26.0, 0.0, "Drug", 49.0),
    ]
    .into_iter()
    .enumerate()
    {
        mv.variables[0].cells[r] = Cell::number(t);
        mv.variables[1].cells[r] = Cell::number(s);
        mv.variables[2].cells[r] = Cell::text(arm);
        mv.variables[3].cells[r] = Cell::number(age);
    }
    for (offset, (c0, c1, c2, c3)) in [
        (Cell::empty(), Cell::number(1.0), Cell::text("Ctrl"), Cell::number(64.0)),
        (Cell::excluded_number(20.0), Cell::number(1.0), Cell::text("Drug"), Cell::number(62.0)),
        (Cell::number(11.0), Cell::text("lost"), Cell::text("Ctrl"), Cell::number(59.0)),
        (Cell::number(16.0), Cell::number(9.0), Cell::text("Drug"), Cell::number(57.0)),
    ]
    .into_iter()
    .enumerate()
    {
        mv.variables[0].cells[10 + offset] = c0;
        mv.variables[1].cells[10 + offset] = c1;
        mv.variables[2].cells[10 + offset] = c2;
        mv.variables[3].cells[10 + offset] = c3;
    }

    let mut mv_surv = session_with("MV Survival", vec![DataSheet::new("mv-surv", "MV Survival", TableArchetype::MultipleVariables(mv)).unwrap()]);
    run_spec(
        &mut mv_surv,
        "stats.run",
        "res-km-mv",
        "mv-surv",
        AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier {
            log_rank_mantel_cox: true,
            gehan_breslow_wilcoxon: false,
            trend_test: false,
            asymmetrical_greenwood_ci: true,
            multiplicity: MultiplicitySpec::default(),
            mv_time_column: Some(0),
            mv_status_column: Some(1),
            mv_group_column: Some(2),
            treat_other_as: SurvivalOtherValuePolicy::Exclude,
            status_codes: Some(curvebook_doc::SurvivalStatusCodes {
                event: Some(curvebook_doc::SurvivalStatusCode::Number(1.0)),
                censored: Some(curvebook_doc::SurvivalStatusCode::Number(0.0)),
            }),
            ratio_median_ci: false,
            mv_status_columns: Vec::new(),
            mv_group_columns: Vec::new(),
            compute_rmst: false,
            rmst_horizon: None,
            reference_group: None,
            display_metric: None,
        }),
    );
    run_spec(
        &mut mv_surv,
        "stats.run",
        "res-cox",
        "mv-surv",
        AnalysisKind::Survival(SurvivalAnalysisSpec::CoxProportionalHazards {
            time_column: 0,
            status_column: 1,
            predictor_columns: vec![3],
            reference_levels: Vec::new(),
            tie_method: CoxTieMethod::Efron,
            formula: None,
            covariate_profiles: Vec::new(),
            nested_comparison: None,
            emit_cox_snell_residuals: false,
            ci_method: RegressionCiMethod::default(),
            treat_other_as: SurvivalOtherValuePolicy::Exclude,
            status_codes: Some(curvebook_doc::SurvivalStatusCodes {
                event: Some(curvebook_doc::SurvivalStatusCode::Number(1.0)),
                censored: Some(curvebook_doc::SurvivalStatusCode::Number(0.0)),
            }),
        }),
    );
    for id in ["res-km-mv", "res-cox"] {
        let acc = rs(&mv_surv, id).observation_accounting().unwrap();
        assert_eq!((acc.kind, acc.analyzed, acc.events, acc.censored), (ObservationAccountingKind::Survival, 10, Some(6), Some(4)), "{id}");
        assert_eq!((acc.omitted_missing, acc.omitted_excluded, acc.omitted_non_numeric, acc.omitted_invalid), (1, 1, 1, 1), "{id}");
        assert_eq!((acc.ignored_non_numeric_cells, acc.excluded_cells), (1, 1), "{id}");
        assert_checklist_metric(&mv_surv, id, "Complete-case row alignment", "4 row(s) omitted; 10 retained", id);
        assert_reports_contain(
            &mv_surv,
            id,
            "10 subject(s) analyzed (6 event(s), 4 censored); 4 row(s) omitted (1 missing a required value, 1 containing an excluded cell, 1 containing a non-numeric cell, 1 with an excluded or invalid domain value). 1 non-numeric cell(s) ignored.",
            id,
        );
    }

    // Stale (Dirty) survival result suppresses observation accounting in report.
    let mut dirty_doc = mv_surv.document().clone();
    dirty_doc.result_sheet_mut(&SheetId::new("res-cox")).unwrap().status = ResultStatus::Dirty;
    let dirty_report = generate_methods_report(&dirty_doc, &SheetId::new("res-cox"), ReportFormat::PlainText).unwrap();
    assert!(!dirty_report.contains("Survival observation accounting"), "{dirty_report}");
}

#[test]
fn unpaired_analyses_report_ignored_non_numeric_and_excluded_cells() {
    let mut sheet = col_sheet(
        "unpaired-multi",
        "Unpaired Multi",
        &[("Ctrl", &[10.0, 11.0, 12.0, 13.0, 14.0]), ("Low", &[15.0, 16.0, 17.0, 18.0, 19.0]), ("High", &[22.0, 23.0, 24.0, 25.0, 26.0])],
    );
    if let TableArchetype::Column(col) = &mut sheet.archetype {
        col.data_sets[0].cells[4][0] = Cell::text("n/a");
        col.data_sets[1].cells[4][0] = Cell::text("missing_lab");
        col.data_sets[1].cells[3][0] = Cell::excluded_number(99.0);
    }
    let mut session = session_with("Unpaired accounting", vec![sheet]);

    struct UnpairedGroupCase {
        kinds: &'static [&'static str],
        selected: Option<&'static [usize]>,
        expected_analyzed: usize,
        expected_prose: &'static str,
    }
    let groups = [
        UnpairedGroupCase {
            kinds: &["unpaired_t", "welch_t", "mann_whitney", "kolmogorov_smirnov"],
            selected: Some(&[0, 1]),
            expected_analyzed: 7,
            expected_prose: "7 active numeric observation(s) analyzed; 2 non-numeric cell(s) ignored.",
        },
        UnpairedGroupCase {
            kinds: &["one_way_anova", "welch_anova", "kruskal_wallis", "descriptive"],
            selected: None,
            expected_analyzed: 12,
            expected_prose: "12 active numeric observation(s) analyzed; 2 non-numeric cell(s) ignored.",
        },
    ];
    for case in groups {
        for &kind in case.kinds {
            let id = format!("res-{kind}");
            let params = match case.selected {
                Some(sel) => json!({ "source_sheet_id": "unpaired-multi", "sheet_id": id, "kind": kind, "selected_data_sets": sel }),
                None => json!({ "source_sheet_id": "unpaired-multi", "sheet_id": id, "kind": kind }),
            };
            ok_cmd(&mut session, "stats.run", params);
            let res = rs(&session, &id);
            assert_eq!(res.paired_observation_accounting(), None, "{kind}");
            let acc = res.observation_accounting().unwrap();
            assert_eq!(
                (acc.kind, acc.analyzed, acc.ignored_non_numeric_cells, acc.excluded_cells),
                (ObservationAccountingKind::Unpaired, case.expected_analyzed, 2, 1),
                "{kind}"
            );
            assert_checklist_metric(&session, &id, "Numeric input validation", "2 non-numeric cell(s) ignored", kind);
            assert_reports_contain(&session, &id, case.expected_prose, kind);
        }
    }
}

#[test]
fn simple_logistic_multi_y_avoids_shared_x_double_counting_and_syncs_x_checklist() {
    let mut xy = XyTable::new(SubcolumnMode::Single, 2, 13).unwrap();
    xy.x_title = String::from("Dose");
    xy.data_sets[0].title = String::from("ArmA");
    xy.data_sets[1].title = String::from("ArmB");
    for (r, (x, ya, yb)) in [
        (1.0, 0.0, 0.0),
        (2.0, 0.0, 0.0),
        (3.0, 0.0, 0.0),
        (4.0, 0.0, 0.0),
        (5.0, 1.0, 0.0),
        (6.0, 0.0, 1.0),
        (7.0, 1.0, 1.0),
        (8.0, 1.0, 1.0),
        (9.0, 1.0, 1.0),
        (10.0, 1.0, 1.0),
    ]
    .into_iter()
    .enumerate()
    {
        xy.x_cells[r][0] = Cell::number(x);
        xy.data_sets[0].cells[r][0] = Cell::number(ya);
        xy.data_sets[1].cells[r][0] = Cell::number(yb);
    }
    for (offset, (xc, y0, y1)) in [
        (Cell::excluded_number(11.0), Cell::number(1.0), Cell::number(0.0)),
        (Cell::text("bad_x"), Cell::number(1.0), Cell::number(0.0)),
        (Cell::number(12.0), Cell::text("bad_y"), Cell::number(1.0)),
    ]
    .into_iter()
    .enumerate()
    {
        xy.x_cells[10 + offset][0] = xc;
        xy.data_sets[0].cells[10 + offset][0] = y0;
        xy.data_sets[1].cells[10 + offset][0] = y1;
    }

    let mut session = session_with("Multi-Y Simple Logistic", vec![DataSheet::new("xy-sl-multi", "XY SL Multi", TableArchetype::Xy(xy)).unwrap()]);
    ok_cmd(&mut session, "stats.run", json!({ "source_sheet_id": "xy-sl-multi", "sheet_id": "res-sl-multi", "kind": "simple_logistic" }));
    let res = rs(&session, "res-sl-multi");
    let acc = res.observation_accounting().unwrap();
    assert_eq!((acc.kind, acc.analyzed, acc.excluded_cells, acc.ignored_non_numeric_cells), (ObservationAccountingKind::Regression, 21, 1, 2));
    assert_eq!((acc.omitted_excluded, acc.omitted_non_numeric, acc.omitted_missing), (2, 3, 0));

    assert_checklist_metric(&session, "res-sl-multi", "Complete-case row alignment", "5 row(s) omitted; 21 retained", "res-sl-multi");
    let num_chk = res.checklist.iter().find(|c| c.assumption == "Numeric input validation").unwrap();
    assert_eq!(num_chk.diagnostic_metric.as_deref(), Some("2 non-numeric cell(s) ignored"));
    assert!(num_chk.explanation.contains("Dose: 1") && num_chk.explanation.contains("ArmA: 1"), "unexpected explanation: {}", num_chk.explanation);

    assert_reports_contain(
        &session,
        "res-sl-multi",
        "21 observation(s) analyzed; 5 row(s)/observation(s) omitted (2 containing an excluded cell, 3 containing a non-numeric cell). 2 non-numeric cell(s) ignored.",
        "res-sl-multi",
    );
}

#[test]
fn two_group_unpaired_ignores_non_numeric_in_unanalyzed_third_column() {
    let mut sheet = col_sheet(
        "three-col-unpaired",
        "Three Col Unpaired",
        &[("GroupA", &[10.0, 11.0, 12.0, 13.0]), ("GroupB", &[15.0, 16.0, 17.0, 18.0]), ("UnusedC", &[20.0, 21.0, 22.0, 23.0])],
    );
    if let TableArchetype::Column(col) = &mut sheet.archetype {
        col.data_sets[2].cells[3][0] = Cell::text("ignored_in_col3");
    }
    let mut session = session_with("Two-Group 3-Col Scope", vec![sheet]);

    for kind in ["unpaired_t", "welch_t", "lognormal_unpaired_t", "lognormal_welch_t", "mann_whitney", "kolmogorov_smirnov"] {
        let id = format!("res-3col-{kind}");
        ok_cmd(&mut session, "stats.run", json!({ "source_sheet_id": "three-col-unpaired", "sheet_id": id, "kind": kind }));
        let res = rs(&session, &id);
        let acc = res.observation_accounting().unwrap();
        assert_eq!((acc.kind, acc.analyzed, acc.ignored_non_numeric_cells), (ObservationAccountingKind::Unpaired, 8, 0), "{kind}");
        assert!(
            res.checklist.iter().all(|c| c.assumption != "Numeric input validation"),
            "{kind}: unanalyzed 3rd column must not trigger Numeric input validation checklist item"
        );
        assert_reports_contain(&session, &id, "8 active numeric observation(s) analyzed; 0 non-numeric cells ignored.", kind);
    }
}

#[test]
fn exclusion_reasons_listed_per_group_in_manuscript_and_full_report() {
    use curvebook_doc::CellCoord;
    use curvebook_engine::methods_report::{ReportFormat, ReportScope, generate_methods_report_with_scope};

    let clean_sheet = col_sheet("col-clean", "Clean Assay", &[("Control", &[10.0, 10.5, 11.0, 10.2]), ("Treated", &[15.0, 15.5, 16.0, 15.2])]);
    let mut excl_sheet = col_sheet(
        "col-excl",
        "Exclusion Assay",
        &[
            ("Control", &[10.0, 10.5, 11.0, 10.2, 10.8]),
            ("LowDose", &[12.0, 12.5, 99.0, 88.0, 12.4]),
            ("HighDose", &[18.0, 77.0, 66.0, 18.5, 18.2]),
            ("Washout", &[11.0, 11.2, 55.0, 11.4, 11.6]),
        ],
    );
    excl_sheet.set_excluded_with_reason(CellCoord::new(2, 1, 0), "pipetting_error", "bubble in well", "2026-12-15T00:00:00Z").unwrap();
    excl_sheet.set_excluded(CellCoord::new(3, 1, 0), true).unwrap();
    excl_sheet.set_excluded_with_reason(CellCoord::new(1, 2, 0), "instrument_fault", "", "2026-12-15T00:00:00Z").unwrap();
    excl_sheet.set_excluded_with_reason(CellCoord::new(2, 2, 0), "instrument_fault", "", "2026-12-15T00:00:00Z").unwrap();
    excl_sheet.set_excluded(CellCoord::new(2, 3, 0), true).unwrap();

    let mut session = session_with("Exclusion Reasons Study", vec![clean_sheet, excl_sheet]);
    ok_cmd(&mut session, "stats.run", json!({ "source_sheet_id": "col-clean", "sheet_id": "res-clean", "kind": "unpaired_t" }));
    ok_cmd(&mut session, "stats.run", json!({ "source_sheet_id": "col-excl", "sheet_id": "res-excl", "kind": "one_way_anova" }));

    let clean_m =
        generate_methods_report_with_scope(session.document(), &SheetId::new("res-clean"), ReportFormat::PlainText, ReportScope::Methods).unwrap();
    let clean_f =
        generate_methods_report_with_scope(session.document(), &SheetId::new("res-clean"), ReportFormat::PlainText, ReportScope::FullReport).unwrap();
    assert!(clean_m.contains("No observations were manually excluded prior to analysis.") && !clean_m.contains("Exclusion reasons by group"));
    assert!(clean_f.contains("0 cells masked as excluded prior to analysis.") && !clean_f.contains("Exclusion reasons by group"));

    for scope in [ReportScope::Methods, ReportScope::FullReport] {
        for fmt in [ReportFormat::PlainText, ReportFormat::Markdown, ReportFormat::Latex] {
            let rep = generate_methods_report_with_scope(session.document(), &SheetId::new("res-excl"), fmt, scope).unwrap();
            let (_, reasons_part) = rep
                .split_once("Exclusion reasons by group:")
                .unwrap_or_else(|| panic!("missing per-group exclusion reasons ({scope:?}/{fmt:?}):\n{rep}"));
            let reasons_sentence = reasons_part.split('.').next().unwrap_or(reasons_part);
            assert!(
                reasons_sentence.contains("LowDose (2:")
                    && reasons_sentence.contains("bubble in well")
                    && reasons_sentence.contains("1 without a recorded reason")
                    && reasons_sentence.contains("HighDose (2:")
                    && reasons_sentence.contains("(x2)")
                    && reasons_sentence.contains("Washout (1: no reason recorded)")
                    && !reasons_sentence.contains("Control"),
                "unexpected per-group exclusion report ({scope:?}/{fmt:?}):\n{rep}"
            );
        }
    }
}

#[test]
fn normalisation_records_divisor_and_emits_quiet_control_note_on_one_sample_tests() {
    use curvebook_doc::{BaselineKind, BaselineOperation, ChecklistStatus, NormalizeAnchor, TransformAnalysisSpec, TwoGroupMethod, TwoGroupSpec};
    use curvebook_engine::methods_report::{ReportFormat, ReportScope, generate_methods_report_with_scope};

    let raw =
        col_sheet("col-raw", "Assay Raw", &[("Control", &[100.0, 105.0, 95.0, 102.0, 98.0]), ("Treated", &[140.0, 152.0, 138.0, 149.0, 146.0])]);
    let mut session = session_with("Control Normalisation Study", vec![raw]);

    let norm_spec = AnalysisSpec::new(
        "res-norm",
        "col-raw",
        AnalysisKind::Transform(TransformAnalysisSpec::Normalize {
            zero_anchor: NormalizeAnchor::FixedValue(0.0),
            hundred_anchor: NormalizeAnchor::ControlColumnMean { column: 0 },
            output_percent: true,
            per_data_set: false,
        }),
    )
    .unwrap();
    let ratio_spec = AnalysisSpec::new(
        "res-ratio",
        "col-raw",
        AnalysisKind::Transform(TransformAnalysisSpec::RemoveBaseline {
            baseline_columns: vec![0],
            operation: BaselineOperation::Ratio,
            baseline_kind: Some(BaselineKind::ColumnsMean(vec![0])),
            retain_unselected_columns: false,
        }),
    )
    .unwrap();
    let mut one_sample_norm = AnalysisSpec::new(
        "res-os-norm",
        "res-norm",
        AnalysisKind::TwoGroupComparison(TwoGroupSpec { method: TwoGroupMethod::OneSampleT { hypothetical: 100.0 }, ..Default::default() }),
    )
    .unwrap();
    one_sample_norm.selected_data_sets = vec![1];

    let mut one_sample_ratio = AnalysisSpec::new(
        "res-os-ratio",
        "res-ratio",
        AnalysisKind::TwoGroupComparison(TwoGroupSpec { method: TwoGroupMethod::OneSampleWilcoxon { hypothetical: 1.0 }, ..Default::default() }),
    )
    .unwrap();
    one_sample_ratio.selected_data_sets = vec![0];

    let mut one_sample_raw = AnalysisSpec::new(
        "res-os-raw",
        "col-raw",
        AnalysisKind::TwoGroupComparison(TwoGroupSpec { method: TwoGroupMethod::OneSampleT { hypothetical: 100.0 }, ..Default::default() }),
    )
    .unwrap();
    one_sample_raw.selected_data_sets = vec![1];

    for spec in [norm_spec, ratio_spec, one_sample_norm, one_sample_ratio, one_sample_raw] {
        ok_cmd(&mut session, "analysis.run", json!({ "spec": spec }));
    }

    // 1. Transform methods reports record what was divided by what with the control column title.
    let norm_rep =
        generate_methods_report_with_scope(session.document(), &SheetId::new("res-norm"), ReportFormat::PlainText, ReportScope::FullReport).unwrap();
    assert!(
        norm_rep.contains("each value was divided by mean of control column 'Control' (column 1) and multiplied by 100%"),
        "missing divisor record in Normalize report:\n{norm_rep}"
    );
    let ratio_rep =
        generate_methods_report_with_scope(session.document(), &SheetId::new("res-ratio"), ReportFormat::PlainText, ReportScope::FullReport).unwrap();
    assert!(
        ratio_rep.contains("ratio: each value divided by grand mean of baseline column(s) 'Control'"),
        "missing divisor record in RemoveBaseline ratio report:\n{ratio_rep}"
    );

    // 2. Downstream one-sample tests on control-normalised data carry the quiet Info checklist note and provenance prose.
    for (id, expected_div) in [
        ("res-os-norm", "each value was divided by mean of control column 'Control' (column 1) and multiplied by 100%"),
        ("res-os-ratio", "each value was divided by grand mean of baseline column(s) 'Control'"),
    ] {
        let sheet = rs(&session, id);
        let note = sheet
            .checklist
            .iter()
            .find(|c| c.diagnostic_metric.as_deref() == Some("ControlNormalisedOneSample"))
            .unwrap_or_else(|| panic!("{id}: expected ControlNormalisedOneSample checklist note"));
        assert_eq!(note.status, ChecklistStatus::Info);
        assert!(note.explanation.contains("control's own variation"));

        for scope in [ReportScope::Methods, ReportScope::FullReport] {
            let rep = generate_methods_report_with_scope(session.document(), &SheetId::new(id), ReportFormat::PlainText, scope).unwrap();
            assert!(
                rep.contains("Input values were normalised from 'Assay Raw'")
                    && rep.contains(expected_div)
                    && rep.contains("The control's own variation is not included in this one-sample test"),
                "{id}/{scope:?} missing normalisation provenance or control-variation note:\n{rep}"
            );
        }
    }

    // 3. One-sample test on raw (non-normalised) data does NOT emit the control-normalised note or provenance.
    let raw_sheet = rs(&session, "res-os-raw");
    assert!(raw_sheet.checklist.iter().all(|c| c.diagnostic_metric.as_deref() != Some("ControlNormalisedOneSample")));
    let raw_rep =
        generate_methods_report_with_scope(session.document(), &SheetId::new("res-os-raw"), ReportFormat::PlainText, ReportScope::Methods).unwrap();
    assert!(!raw_rep.contains("Input values were normalised") && !raw_rep.contains("control's own variation"));
}

#[test]
fn dag_control_normalisation_note_for_two_group_and_anova_and_contingency_decimal_hint() {
    use curvebook_doc::{
        AnalysisKind, AnalysisSpec, BaselineKind, BaselineOperation, Cell, ChecklistStatus, ContingencySpec, ContingencyTable, DataSheet,
        FactorialAnovaSpec, GroupedTable, NormalizeAnchor, OneWayAnovaSpec, OneWayMethod, SubcolumnMode, TableArchetype, TransformAnalysisSpec,
        TwoGroupMethod, TwoGroupSpec,
    };
    use curvebook_engine::{EngineError, ErrorCode};

    // 1. Column table -> ControlColumnMean Normalize -> two-group t test and one-way ANOVA.
    let raw_col = col_sheet(
        "col-raw-assay",
        "Raw Assay",
        &[("Control", &[10.0, 11.0, 9.5, 10.5]), ("DrugA", &[15.0, 16.5, 14.5, 16.0]), ("DrugB", &[21.0, 22.5, 20.0, 21.5])],
    );
    // Grouped table (2 rows x 3 columns) -> RemoveBaseline Ratio (control col 0) -> two-way factorial ANOVA on the 2 remaining treatment columns.
    let mut gt = GroupedTable::new(SubcolumnMode::RawReplicates(3), 3, 2).unwrap();
    gt.row_titles = vec![String::from("Day 1"), String::from("Day 2")];
    gt.data_sets[0].title = String::from("Control");
    gt.data_sets[1].title = String::from("DrugA");
    gt.data_sets[2].title = String::from("DrugB");
    for r in 0..2 {
        for s in 0..3 {
            gt.data_sets[0].cells[r][s] = Cell::number(10.0 + (r as f64) + (s as f64) * 0.5);
            gt.data_sets[1].cells[r][s] = Cell::number(18.0 + (r as f64) * 2.0 + (s as f64) * 0.7);
            gt.data_sets[2].cells[r][s] = Cell::number(25.0 + (r as f64) * 3.0 + (s as f64) * 0.9);
        }
    }
    let raw_grp = DataSheet::new("grp-raw-assay", "Raw Grouped Assay", TableArchetype::Grouped(gt)).unwrap();
    // 4-column paired table for PairedEveryOtherColumn negative check (Ctrl1/Drug1, Ctrl2/Drug2).
    let raw_paired = col_sheet(
        "col-raw-paired",
        "Raw Paired Assay",
        &[
            ("CtrlA", &[10.0, 11.2, 9.4, 10.6]),
            ("DrugA", &[15.0, 17.5, 14.2, 16.4]),
            ("CtrlB", &[10.2, 9.8, 10.9, 10.1]),
            ("DrugB", &[21.0, 20.5, 22.8, 21.4]),
        ],
    );

    let mut session = session_with("Control Norm DAG", vec![raw_col, raw_grp, raw_paired]);

    let norm_col = AnalysisSpec::new(
        "res-norm-col",
        "col-raw-assay",
        AnalysisKind::Transform(TransformAnalysisSpec::Normalize {
            zero_anchor: NormalizeAnchor::FixedValue(0.0),
            hundred_anchor: NormalizeAnchor::ControlColumnMean { column: 0 },
            output_percent: true,
            per_data_set: false,
        }),
    )
    .unwrap();
    // Grand-mean baseline (ColumnsMean) collapses control variation -> MUST emit warning.
    let ratio_grp_mean = AnalysisSpec::new(
        "res-ratio-grp-mean",
        "grp-raw-assay",
        AnalysisKind::Transform(TransformAnalysisSpec::RemoveBaseline {
            baseline_columns: vec![0],
            operation: BaselineOperation::Ratio,
            baseline_kind: Some(BaselineKind::ColumnsMean(vec![0])),
            retain_unselected_columns: false,
        }),
    )
    .unwrap();
    // Row-wise and paired baselines preserve row-level control variation -> MUST NOT emit warning.
    let ratio_grp_rowwise = AnalysisSpec::new(
        "res-ratio-grp-rowwise",
        "grp-raw-assay",
        AnalysisKind::Transform(TransformAnalysisSpec::RemoveBaseline {
            baseline_columns: vec![0],
            operation: BaselineOperation::Ratio,
            baseline_kind: Some(BaselineKind::ColumnsRowWise(vec![0])),
            retain_unselected_columns: false,
        }),
    )
    .unwrap();
    let ratio_col_rowwise = AnalysisSpec::new(
        "res-ratio-col-rowwise",
        "col-raw-assay",
        AnalysisKind::Transform(TransformAnalysisSpec::RemoveBaseline {
            baseline_columns: vec![0],
            operation: BaselineOperation::Ratio,
            baseline_kind: Some(BaselineKind::ColumnsRowWise(vec![0])),
            retain_unselected_columns: false,
        }),
    )
    .unwrap();
    let ratio_col_default_rowwise = AnalysisSpec::new(
        "res-ratio-col-default",
        "col-raw-assay",
        AnalysisKind::Transform(TransformAnalysisSpec::RemoveBaseline {
            baseline_columns: vec![0],
            operation: BaselineOperation::Ratio,
            baseline_kind: None,
            retain_unselected_columns: false,
        }),
    )
    .unwrap();
    let ratio_paired = AnalysisSpec::new(
        "res-ratio-paired",
        "col-raw-paired",
        AnalysisKind::Transform(TransformAnalysisSpec::RemoveBaseline {
            baseline_columns: Vec::new(),
            operation: BaselineOperation::Ratio,
            baseline_kind: Some(BaselineKind::PairedEveryOtherColumn),
            retain_unselected_columns: false,
        }),
    )
    .unwrap();

    let mut tg_norm = AnalysisSpec::new(
        "res-tg-norm",
        "res-norm-col",
        AnalysisKind::TwoGroupComparison(TwoGroupSpec { method: TwoGroupMethod::WelchT, ..Default::default() }),
    )
    .unwrap();
    tg_norm.selected_data_sets = vec![0, 1];
    let ow_norm =
        AnalysisSpec::new("res-ow-norm", "res-norm-col", AnalysisKind::OneWayAnova(OneWayAnovaSpec::for_method(OneWayMethod::OrdinaryAnova)))
            .unwrap();
    let fac_norm_mean = AnalysisSpec::new("res-fac-norm", "res-ratio-grp-mean", AnalysisKind::FactorialAnova(FactorialAnovaSpec::default())).unwrap();
    let fac_rowwise =
        AnalysisSpec::new("res-fac-rowwise", "res-ratio-grp-rowwise", AnalysisKind::FactorialAnova(FactorialAnovaSpec::default())).unwrap();
    let mut tg_rowwise = AnalysisSpec::new(
        "res-tg-rowwise",
        "res-ratio-col-rowwise",
        AnalysisKind::TwoGroupComparison(TwoGroupSpec { method: TwoGroupMethod::WelchT, ..Default::default() }),
    )
    .unwrap();
    tg_rowwise.selected_data_sets = vec![0, 1];
    let mut tg_default_rowwise = AnalysisSpec::new(
        "res-tg-default-rowwise",
        "res-ratio-col-default",
        AnalysisKind::TwoGroupComparison(TwoGroupSpec { method: TwoGroupMethod::WelchT, ..Default::default() }),
    )
    .unwrap();
    tg_default_rowwise.selected_data_sets = vec![0, 1];
    let mut tg_paired = AnalysisSpec::new(
        "res-tg-paired",
        "res-ratio-paired",
        AnalysisKind::TwoGroupComparison(TwoGroupSpec { method: TwoGroupMethod::WelchT, ..Default::default() }),
    )
    .unwrap();
    tg_paired.selected_data_sets = vec![0, 1];

    // Negative controls: same tests directly on unnormalised raw sheets.
    let mut tg_raw = AnalysisSpec::new(
        "res-tg-raw",
        "col-raw-assay",
        AnalysisKind::TwoGroupComparison(TwoGroupSpec { method: TwoGroupMethod::WelchT, ..Default::default() }),
    )
    .unwrap();
    tg_raw.selected_data_sets = vec![0, 1];
    let ow_raw =
        AnalysisSpec::new("res-ow-raw", "col-raw-assay", AnalysisKind::OneWayAnova(OneWayAnovaSpec::for_method(OneWayMethod::OrdinaryAnova)))
            .unwrap();

    for spec in [
        norm_col,
        ratio_grp_mean,
        ratio_grp_rowwise,
        ratio_col_rowwise,
        ratio_col_default_rowwise,
        ratio_paired,
        tg_norm,
        ow_norm,
        fac_norm_mean,
        fac_rowwise,
        tg_rowwise,
        tg_default_rowwise,
        tg_paired,
        tg_raw,
        ow_raw,
    ] {
        ok_cmd(&mut session, "analysis.run", json!({ "spec": spec }));
    }

    for (id, expected_raw_title, forbidden_raw_id) in [
        ("res-tg-norm", "Raw Assay", "col-raw-assay"),
        ("res-ow-norm", "Raw Assay", "col-raw-assay"),
        ("res-fac-norm", "Raw Grouped Assay", "grp-raw-assay"),
    ] {
        let sheet = rs(&session, id);
        let note = sheet
            .checklist
            .iter()
            .find(|c| c.status == ChecklistStatus::Warn && c.explanation.contains("Control variation was removed by upstream control normalization"))
            .unwrap_or_else(|| panic!("{id}: expected control-normalization lineage warning; checklist={:?}", sheet.checklist));
        assert!(
            note.explanation.contains(expected_raw_title) && !note.explanation.contains(forbidden_raw_id),
            "{id}: expected raw sheet title ({expected_raw_title}) without leaking internal sheet ID ({forbidden_raw_id}), got: {}",
            note.explanation
        );
        assert!(note.explanation.contains("paired, blocked, or ratio"), "{id}: expected paired/blocked/ratio guidance, got: {}", note.explanation);
        assert!(
            !note.explanation.to_ascii_lowercase().contains("one-sample"),
            "{id}: must never offer one-sample test against 1 or 100: {}",
            note.explanation
        );
        assert!(
            !note.assumption.contains("normalised") && !note.explanation.contains("normalis") && !note.explanation.contains("Analysing"),
            "{id}: must use US English spelling: assumption={}, expl={}",
            note.assumption,
            note.explanation
        );
    }

    // Negative controls: raw data, ColumnsRowWise (explicit or default None), and PairedEveryOtherColumn
    // preserve row-level control variation and must NOT emit the control-variation-removed warning.
    for id in ["res-tg-raw", "res-ow-raw", "res-fac-rowwise", "res-tg-rowwise", "res-tg-default-rowwise", "res-tg-paired"] {
        let sheet = rs(&session, id);
        assert!(
            sheet
                .checklist
                .iter()
                .all(|c| !c.explanation.contains("upstream control normalization") && c.assumption != "Control-normalized source data"),
            "{id}: must not emit control-variation-removed warning; checklist={:?}",
            sheet.checklist
        );
    }

    // 2. Contingency decimal rejection carries BadInput and clear percentages/decimals remediation hint.
    let mut ct = ContingencyTable::new(2, 2).unwrap();
    ct.data_sets[0].cells[0][0] = Cell::number(34.5);
    ct.data_sets[1].cells[0][0] = Cell::number(65.5);
    ct.data_sets[0].cells[1][0] = Cell::number(50.0);
    ct.data_sets[1].cells[1][0] = Cell::number(50.0);
    let doc_err = ct.validate_counts().expect_err("decimal contingency count must fail");
    let eng_err = EngineError::from(doc_err);
    assert_eq!(eng_err.code, ErrorCode::BadInput);
    assert!(eng_err.message().contains("whole-number raw counts") && eng_err.message().contains("percentages"), "msg={}", eng_err.message());
    let hint = eng_err.remediation.as_deref().expect("contingency decimal error must carry remediation hint");
    assert!(hint.contains("whole-number raw counts") && hint.contains("percentages") && hint.contains("decimals"), "hint={hint}");
    // Also verify end-to-end session execution rejects the decimal contingency table with BadInput and clear guidance.
    let cont_ds = DataSheet::new("ct-dec", "Decimal Contingency", TableArchetype::Contingency(ct)).unwrap();
    let mut ct_session = session_with("Decimal Contingency", vec![cont_ds]);
    let ct_spec = AnalysisSpec::new("res-ct-dec", "ct-dec", AnalysisKind::Contingency(ContingencySpec::default())).unwrap();
    let run_err = ct_session.execute("analysis.run", json!({ "spec": ct_spec })).expect_err("decimal contingency table must fail");
    assert_eq!(run_err.code, ErrorCode::BadInput);
    assert!(run_err.message().contains("whole-number raw counts") && run_err.message().contains("percentages"), "msg={}", run_err.message());
}

#[test]
fn survival_engine_commands_accept_typed_codes_and_reject_collisions_and_blanks() {
    let mut mv = MultipleVariablesTable::new(3, 6).unwrap();
    mv.variables[0].title = String::from("Time");
    mv.variables[1].title = String::from("Status");
    mv.variables[1].lock_role(VariableRole::Categorical);
    mv.variables[2].title = String::from("Dose");
    for (r, (t, s, x)) in [(1.0, "dead", 0.0), (2.0, "alive", 1.0), (3.0, "dead", 2.0), (4.0, "alive", 3.0), (5.0, "lost", 4.0), (-1.0, "dead", 5.0)]
        .into_iter()
        .enumerate()
    {
        mv.variables[0].cells[r] = Cell::number(t);
        mv.variables[1].cells[r] = Cell::text(s);
        mv.variables[2].cells[r] = Cell::number(x);
    }
    let ds = DataSheet::new("mv-surv-codes", "MvSurvCodes", TableArchetype::MultipleVariables(mv)).unwrap();
    let mut session = session_with("SurvCodes", vec![ds]);

    // 1. Typed string event_code / censored_code work directly in analysis.run for KM and Cox PH.
    let km_ok = session
        .execute(
            "analysis.run",
            json!({
                "sheet_id": "res-km-typed",
                "source_sheet_id": "mv-surv-codes",
                "kind": "kaplan_meier",
                "mv_time_column": 0,
                "mv_status_column": 1,
                "event_code": "dead",
                "censored_code": "alive"
            }),
        )
        .expect("KM text status codes via engine command");
    let km_id = km_ok.payload["sheet_id"].as_str().unwrap_or("res-km-typed");
    let km_acc = rs(&session, km_id).observation_accounting().expect("km accounting");
    assert_eq!((km_acc.analyzed, km_acc.events, km_acc.censored, km_acc.omitted_invalid), (4, Some(2), Some(2), 2));

    let cox_ok = session
        .execute(
            "analysis.run",
            json!({
                "sheet_id": "res-cox-typed",
                "source_sheet_id": "mv-surv-codes",
                "kind": "cox_ph",
                "time_column": 0,
                "status_column": 1,
                "predictor_columns": [2],
                "event_code": "dead",
                "censored_code": "alive"
            }),
        )
        .expect("Cox text status codes via engine command");
    let cox_id = cox_ok.payload["sheet_id"].as_str().unwrap_or("res-cox-typed");
    let cox_acc = rs(&session, cox_id).observation_accounting().expect("cox accounting");
    assert_eq!((cox_acc.analyzed, cox_acc.events, cox_acc.censored, cox_acc.omitted_invalid), (4, Some(2), Some(2), 2));

    // 2. Reject empty/whitespace text and collisions (text, numeric, and cross-type `1.0` vs `"1"`).
    for (ev, cen) in [(json!("   "), json!("alive")), (json!("event"), json!("Event")), (json!(1.0), json!(1.0)), (json!(1.0), json!("1"))] {
        let err = session
            .execute(
                "analysis.run",
                json!({
                    "source_sheet_id": "mv-surv-codes",
                    "kind": "kaplan_meier",
                    "mv_time_column": 0,
                    "mv_status_column": 1,
                    "event_code": ev,
                    "censored_code": cen
                }),
            )
            .expect_err("invalid or colliding status codes must fail");
        assert_eq!(err.code, ErrorCode::BadInput, "{err:?}");
    }
}

#[test]
fn survival_methods_report_and_csv_export_preserve_boundary_unavailable_cis() {
    let mut st = SurvivalTable::new(1, 11).unwrap();
    st.cohorts[0].title = String::from("Cohort");
    // Exact sequence from crates/stats-survival/tests/oracles/km_boundary_and_interior.json (R 4.6.1 survfit oracle).
    let rows: [(f64, f64); 11] =
        [(1.0, 0.0), (2.0, 1.0), (4.0, 1.0), (6.0, 1.0), (6.0, 0.0), (8.0, 1.0), (10.0, 0.0), (12.0, 1.0), (15.0, 1.0), (18.0, 0.0), (20.0, 1.0)];
    for (r, (t, ev)) in rows.into_iter().enumerate() {
        st.times[r] = Cell::number(t);
        st.cohorts[0].cells[r][0] = Cell::number(ev);
    }
    let ds = DataSheet::new("km-boundary-e2e", "KmBoundary", TableArchetype::Survival(st)).unwrap();
    let mut session = session_with("KmBoundary", vec![ds]);

    for (sheet_id, metric, expected_hdr, expected_boundary_val) in [
        ("res-km-frac-ev", "FractionCumulativeEvent", "Cumulative event", "0"),
        ("res-km-pct-ev", "PercentCumulativeEvent", "Cumulative event (%)", "100"),
    ] {
        session
            .execute(
                "analysis.run",
                json!({
                    "sheet_id": sheet_id,
                    "source_sheet_id": "km-boundary-e2e",
                    "kind": "kaplan_meier",
                    "display_metric": metric
                }),
            )
            .expect("KM run with display_metric");
        let res = rs(&session, sheet_id);
        let nar = res.tabs.iter().find(|t| t.kind == ResultTabKind::NumberAtRisk).expect("number-at-risk tab");
        assert!(nar.column_headers.iter().any(|h| h == expected_hdr), "missing `{expected_hdr}` in {:?}", nar.column_headers);
        assert!(nar.column_headers.iter().any(|h| h == "Censored"), "missing Censored column");
        assert!(nar.column_headers.iter().any(|h| h.starts_with("Greenwood SE")), "missing Greenwood SE column");

        // CSV export MUST keep boundary CIs as "Unavailable", never `[0, 0]`, `[1, 1]`, or `[100, 100]`.
        let csv = curvebook_format::export_result_tab_csv(nar, &curvebook_format::CsvOptions::default());
        let csv_lines: Vec<&str> = csv.lines().collect();
        assert_eq!(csv_lines.len(), 11, "header + 10 KM schedule rows: {csv}");
        assert!(csv_lines[1].contains("Unavailable"), "leading S=1 boundary CSV row must mark CI Unavailable: {}", csv_lines[1]);
        assert!(csv_lines[10].contains("Unavailable"), "final S=0 boundary CSV row must mark CI Unavailable: {}", csv_lines[10]);
        assert!(csv_lines[10].contains(expected_boundary_val), "final boundary value expected {expected_boundary_val}: {}", csv_lines[10]);
        assert!(!csv_lines[1].contains("[0, 0]") && !csv_lines[1].contains("[1, 1]") && !csv_lines[10].contains("[100, 100]"));

        // Methods report MUST explain omitted boundary CIs, mention display metric, and preserve Unavailable.
        let report = curvebook_methods_report::generate_methods_report(
            session.document(),
            &SheetId::new(sheet_id),
            curvebook_methods_report::ReportFormat::Markdown,
        )
        .expect("methods report");
        assert!(report.contains("S(t) = 0 and S(t) = 1"), "report must explain S in {{0,1}} omission: {report}");
        assert!(report.contains(expected_hdr), "report must name display metric `{expected_hdr}`: {report}");
        assert!(report.contains("Unavailable"), "report must render boundary CI as Unavailable: {report}");
    }
}
