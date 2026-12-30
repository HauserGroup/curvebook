//! Pre-flight `project.audit` engine integration tests (`AUDIT-01`..`AUDIT-15`,
//! clean negative baselines, document-level pairwise checks, and imported snapshot coverage).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use crate::prelude::*;
use curvebook_engine::{ALL_AUDIT_RULES, AuditSeverity, audit_project};

fn set_column_values(session: &mut Session, sheet_id: &str, cols: &[&[f64]]) {
    for (col_idx, values) in cols.iter().enumerate() {
        for (row_idx, &val) in values.iter().enumerate() {
            session.execute("table.setCell", json!({ "sheet_id": sheet_id, "row": row_idx, "col": col_idx, "value": val })).expect("setCell");
        }
    }
}

fn create_three_group_column_session() -> Session {
    let mut s = Session::new();
    s.execute(
        "sheet.createData",
        json!({ "sheet_id": "col3", "title": "Three Groups", "kind": "column", "cols": 3, "rows": 6, "auto_graph": false }),
    )
    .expect("create column sheet");
    s.execute("table.setGroupTitles", json!({ "sheet_id": "col3", "titles": ["Control", "Low", "High"] })).expect("titles");
    set_column_values(
        &mut s,
        "col3",
        &[&[10.1, 11.4, 9.8, 10.6, 11.0, 10.3], &[13.2, 14.5, 12.9, 13.8, 14.1, 13.6], &[18.4, 17.6, 19.2, 18.8, 17.9, 18.5]],
    );
    s
}

#[test]
fn clean_negative_project_has_zero_findings_and_honest_summary() {
    let mut s = create_three_group_column_session();
    s.execute(
        "stats.run",
        json!({
            "sheet_id": "anova-clean",
            "source_sheet_id": "col3",
            "kind": "welch_anova",
            "multiplicity": "games_howell"
        }),
    )
    .expect("welch anova");

    let was_dirty = s.is_dirty();
    let outcome = s.execute("project.audit", json!({})).expect("project.audit");
    assert!(!outcome.mutated, "project.audit must be strictly read-only");
    assert_eq!(s.is_dirty(), was_dirty, "project.audit must not alter dirty state");

    let report = audit_project(s.document());
    assert!(report.findings.is_empty(), "expected 0 findings on clean project, got: {:?}", report.findings);
    assert_eq!(report.warning_count, 0);
    assert_eq!(report.info_count, 0);
    assert_eq!(report.audited_result_sheets, 1);
    assert!(report.partial_sheets.is_empty());
    assert_eq!(report.rules_checked.len(), ALL_AUDIT_RULES.len());
    for &rule in ALL_AUDIT_RULES {
        assert!(report.rules_checked.iter().any(|r| r == rule), "missing {rule} in rules_checked");
    }
    let summary_lc = report.summary.to_ascii_lowercase();
    assert!(
        !summary_lc.contains("is valid") && !summary_lc.contains("is correct"),
        "zero-finding summary must not claim validity: {}",
        report.summary
    );
    assert!(summary_lc.contains("does not establish"), "summary should explicitly disclaim proof of validity: {}", report.summary);

    // Command JSON payload matches pure function output.
    assert_eq!(outcome.payload["warning_count"], json!(0));
    assert_eq!(outcome.payload["rules_checked"].as_array().map(Vec::len), Some(ALL_AUDIT_RULES.len()));
}

#[test]
fn audit_01_flags_zero_variance_group() {
    let mut s = Session::new();
    s.execute(
        "sheet.createData",
        json!({ "sheet_id": "zvar", "title": "Zero Variance", "kind": "column", "cols": 2, "rows": 5, "auto_graph": false }),
    )
    .expect("create");
    s.execute("table.setGroupTitles", json!({ "sheet_id": "zvar", "titles": ["ConstantCtrl", "Treated"] })).expect("titles");
    set_column_values(&mut s, "zvar", &[&[100.0, 100.0, 100.0, 100.0, 100.0], &[112.0, 118.0, 109.0, 115.0, 121.0]]);
    s.execute("stats.run", json!({ "sheet_id": "t-zvar", "source_sheet_id": "zvar", "kind": "welch_t" })).expect("welch t");

    let report = audit_project(s.document());
    let f = report.findings.iter().find(|f| f.rule_id == "AUDIT-01").expect("expected AUDIT-01");
    assert_eq!(f.severity, AuditSeverity::Warn);
    assert_eq!(f.sheet_id, "t-zvar");
    assert!(f.evidence.contains("ConstantCtrl") || f.evidence.contains("SD = 0"));
}

#[test]
fn audit_02_and_03_flag_control_normalised_one_sample_and_multi_group_via_dag() {
    let mut s = create_three_group_column_session();
    // Normalize against control column 0 (100% = mean of column 0).
    s.execute(
        "transform.run",
        json!({
            "sheet_id": "norm-ctrl",
            "source_sheet_id": "col3",
            "kind": {
                "Transform": {
                    "Normalize": {
                        "zero_anchor": { "FixedValue": 0.0 },
                        "hundred_anchor": { "ControlColumnMean": { "column": 0 } },
                        "output_percent": true,
                        "per_data_set": false
                    }
                }
            }
        }),
    )
    .expect("normalize to control");

    s.execute(
        "stats.run",
        json!({
            "sheet_id": "os-norm",
            "source_sheet_id": "norm-ctrl",
            "kind": "one_sample_t",
            "hypothetical": 100.0,
            "selected_data_sets": [1]
        }),
    )
    .expect("one-sample on normalised");

    s.execute(
        "stats.run",
        json!({
            "sheet_id": "anova-norm",
            "source_sheet_id": "norm-ctrl",
            "kind": "one_way_anova",
            "multiplicity": "tukey"
        }),
    )
    .expect("anova on normalised");

    let report = audit_project(s.document());
    let a02 = report.findings.iter().find(|f| f.rule_id == "AUDIT-02" && f.sheet_id == "os-norm").expect("expected AUDIT-02");
    assert_eq!(a02.severity, AuditSeverity::Warn);
    assert!(a02.evidence.contains("norm-ctrl"));
    assert!(!a02.evidence.contains("ControlNormalisedOneSample"), "must not leak internal diagnostic token: {}", a02.evidence);

    let a03 = report.findings.iter().find(|f| f.rule_id == "AUDIT-03" && f.sheet_id == "anova-norm").expect("expected AUDIT-03");
    assert_eq!(a03.severity, AuditSeverity::Warn);
    assert!(a03.evidence.contains("norm-ctrl"));
}

#[test]
fn audit_04_triggers_on_distinct_pairs_and_not_on_two_methods_for_same_pair() {
    // 1. Two DIFFERENT methods on the SAME pair (0, 1) of a 3-group sheet must NOT trigger AUDIT-04.
    let mut same_pair = create_three_group_column_session();
    same_pair
        .execute("stats.run", json!({ "sheet_id": "t-welch", "source_sheet_id": "col3", "kind": "welch_t", "selected_data_sets": [0, 1] }))
        .expect("welch 0 vs 1");
    same_pair
        .execute("stats.run", json!({ "sheet_id": "t-student", "source_sheet_id": "col3", "kind": "unpaired_t", "selected_data_sets": [0, 1] }))
        .expect("student 0 vs 1");
    let same_report = audit_project(same_pair.document());
    assert!(
        !same_report.findings.iter().any(|f| f.rule_id == "AUDIT-04"),
        "two methods on the same pair must NOT trigger AUDIT-04, got: {:?}",
        same_report.findings
    );

    // 2. Two DISTINCT pairs ((0, 1) and (0, 2)) on the same 3-group sheet MUST trigger AUDIT-04.
    same_pair
        .execute("stats.run", json!({ "sheet_id": "t-high", "source_sheet_id": "col3", "kind": "welch_t", "selected_data_sets": [0, 2] }))
        .expect("welch 0 vs 2");
    let diff_report = audit_project(same_pair.document());
    let f = diff_report.findings.iter().find(|f| f.rule_id == "AUDIT-04").expect("expected AUDIT-04 on distinct pairs");
    assert_eq!(f.severity, AuditSeverity::Warn);
    assert_eq!(f.sheet_id, "col3");
    assert!(f.evidence.contains("2 distinct group pairs"));

    // 3. Survival: 3 cohorts with two distinct 2-group KM pairs triggers AUDIT-04, while same pair twice does not.
    let mut surv = Session::new();
    surv.execute(
        "sheet.createData",
        json!({ "sheet_id": "surv3", "title": "Three Cohorts", "kind": "survival", "cols": 3, "rows": 18, "auto_graph": false }),
    )
    .expect("create survival");
    for (i, (time, cohort, status)) in [
        (5.0, 0, 1.0),
        (8.0, 0, 1.0),
        (10.0, 0, 1.0),
        (12.0, 0, 1.0),
        (14.0, 0, 1.0),
        (16.0, 0, 0.0),
        (7.0, 1, 1.0),
        (11.0, 1, 1.0),
        (15.0, 1, 1.0),
        (18.0, 1, 1.0),
        (20.0, 1, 1.0),
        (22.0, 1, 0.0),
        (9.0, 2, 1.0),
        (13.0, 2, 1.0),
        (19.0, 2, 1.0),
        (24.0, 2, 1.0),
        (28.0, 2, 1.0),
        (30.0, 2, 0.0),
    ]
    .into_iter()
    .enumerate()
    {
        surv.execute("table.setXCells", json!({ "sheet_id": "surv3", "edits": [{ "row": i, "value": time }] })).expect("set time");
        surv.execute("table.setCell", json!({ "sheet_id": "surv3", "row": i, "col": cohort, "value": status })).expect("set status");
    }

    surv.execute("stats.run", json!({ "sheet_id": "km-01-a", "source_sheet_id": "surv3", "kind": "kaplan_meier", "selected_data_sets": [0, 1] }))
        .expect("km 0 vs 1 a");
    surv.execute("stats.run", json!({ "sheet_id": "km-01-b", "source_sheet_id": "surv3", "kind": "kaplan_meier", "selected_data_sets": [0, 1] }))
        .expect("km 0 vs 1 b");
    assert!(!audit_project(surv.document()).findings.iter().any(|f| f.rule_id == "AUDIT-04"), "same KM cohort pair twice must not trigger AUDIT-04");

    surv.execute("stats.run", json!({ "sheet_id": "km-02", "source_sheet_id": "surv3", "kind": "kaplan_meier", "selected_data_sets": [0, 2] }))
        .expect("km 0 vs 2");
    let km_report = audit_project(surv.document());
    let km_f = km_report.findings.iter().find(|f| f.rule_id == "AUDIT-04").expect("expected AUDIT-04 on distinct KM cohort pairs");
    assert_eq!(km_f.sheet_id, "surv3");
    assert!(km_f.evidence.contains("2 distinct cohort pairs"));
    assert!(km_f.evidence.contains("Kaplan\u{2013}Meier"), "eponym must use en dash: {}", km_f.evidence);
}

#[test]
fn audit_05_and_06_flag_unadjusted_pairwise_and_spherical_rm_anova() {
    let mut s = create_three_group_column_session();
    // Fisher LSD unadjusted pairwise family -> AUDIT-05 (Info).
    s.execute(
        "stats.run",
        json!({
            "sheet_id": "anova-lsd",
            "source_sheet_id": "col3",
            "kind": "ordinary_anova",
            "multiplicity": "fisher_lsd"
        }),
    )
    .expect("fisher lsd");

    // Classical RM ANOVA assuming sphericity (sphericity_correction = none) across 3 conditions -> AUDIT-06 (Info).
    s.execute(
        "stats.run",
        json!({
            "sheet_id": "rm-spherical",
            "source_sheet_id": "col3",
            "kind": "rm_one_way_anova",
            "sphericity_correction": "none",
            "multiplicity": "holm_sidak"
        }),
    )
    .expect("rm spherical");

    // GG-corrected RM ANOVA must NOT trigger AUDIT-06.
    s.execute(
        "stats.run",
        json!({
            "sheet_id": "rm-gg",
            "source_sheet_id": "col3",
            "kind": "rm_one_way_anova",
            "sphericity_correction": "greenhouse_geisser",
            "multiplicity": "holm_sidak"
        }),
    )
    .expect("rm gg");

    let report = audit_project(s.document());
    let a05 = report.findings.iter().find(|f| f.rule_id == "AUDIT-05" && f.sheet_id == "anova-lsd").expect("expected AUDIT-05");
    assert_eq!(a05.severity, AuditSeverity::Info);

    let a06 = report.findings.iter().find(|f| f.rule_id == "AUDIT-06" && f.sheet_id == "rm-spherical").expect("expected AUDIT-06");
    assert_eq!(a06.severity, AuditSeverity::Info);
    assert!(!a06.evidence.contains("sphericity_correction"), "must not leak internal field name: {}", a06.evidence);
    assert!(!report.findings.iter().any(|f| f.rule_id == "AUDIT-06" && f.sheet_id == "rm-gg"), "GG-corrected RM must not trigger AUDIT-06");
}

#[test]
fn audit_07_flags_contingency_percentages_as_counts() {
    let mut s = Session::new();
    s.execute(
        "sheet.createData",
        json!({ "sheet_id": "cont-pct", "title": "Percent Table", "kind": "contingency", "cols": 2, "rows": 2, "auto_graph": false }),
    )
    .expect("create contingency");
    // Rows summing to 100 (percentages entered as counts).
    set_column_values(&mut s, "cont-pct", &[&[40.0, 75.0], &[60.0, 25.0]]);
    s.execute("stats.run", json!({ "sheet_id": "chi-pct", "source_sheet_id": "cont-pct", "kind": "chi_square" })).expect("chi-square");

    // Clean raw count table must not trigger AUDIT-07.
    s.execute(
        "sheet.createData",
        json!({ "sheet_id": "cont-raw", "title": "Raw Counts", "kind": "contingency", "cols": 2, "rows": 2, "auto_graph": false }),
    )
    .expect("create raw contingency");
    set_column_values(&mut s, "cont-raw", &[&[18.0, 31.0], &[24.0, 19.0]]);
    s.execute("stats.run", json!({ "sheet_id": "chi-raw", "source_sheet_id": "cont-raw", "kind": "chi_square" })).expect("chi-square raw");

    let report = audit_project(s.document());
    let a07 = report.findings.iter().find(|f| f.rule_id == "AUDIT-07" && f.sheet_id == "chi-pct").expect("expected AUDIT-07");
    assert_eq!(a07.severity, AuditSeverity::Warn);
    assert!(!report.findings.iter().any(|f| f.rule_id == "AUDIT-07" && f.sheet_id == "chi-raw"), "raw counts must not trigger AUDIT-07");
}

#[test]
fn audit_09_flags_low_survival_events() {
    let mut s = Session::new();
    s.execute(
        "sheet.createData",
        json!({ "sheet_id": "surv-low", "title": "Few Events", "kind": "survival", "cols": 2, "rows": 6, "auto_graph": false }),
    )
    .expect("create survival");
    for (i, (time, cohort, status)) in
        [(2.0, 0, 1.0), (5.0, 0, 1.0), (9.0, 0, 0.0), (3.0, 1, 1.0), (7.0, 1, 0.0), (11.0, 1, 0.0)].into_iter().enumerate()
    {
        s.execute("table.setXCells", json!({ "sheet_id": "surv-low", "edits": [{ "row": i, "value": time }] })).expect("time");
        s.execute("table.setCell", json!({ "sheet_id": "surv-low", "row": i, "col": cohort, "value": status })).expect("status");
    }
    s.execute("stats.run", json!({ "sheet_id": "km-low", "source_sheet_id": "surv-low", "kind": "kaplan_meier" })).expect("km");

    let report = audit_project(s.document());
    let a09 = report.findings.iter().find(|f| f.rule_id == "AUDIT-09" && f.sheet_id == "km-low").expect("expected AUDIT-09");
    assert_eq!(a09.severity, AuditSeverity::Warn);
    assert!(a09.evidence.contains("events"));
}

#[test]
fn audit_10_11_12_flag_xy_replicates_and_exclusions() {
    let mut s = Session::new();
    s.execute(
        "sheet.createData",
        json!({ "sheet_id": "xy-rep", "title": "XY Replicates", "kind": "xy", "cols": 1, "rows": 6, "replicates": 3, "auto_graph": false }),
    )
    .expect("create xy");
    for r in 0..6 {
        s.execute("table.setXCells", json!({ "sheet_id": "xy-rep", "edits": [{ "row": r, "value": (r + 1) as f64 }] })).expect("set x");
        for sub in 0..3 {
            let y = 2.0 * ((r + 1) as f64) + (sub as f64) * 0.2;
            s.execute("table.setCell", json!({ "sheet_id": "xy-rep", "row": r, "col": 0, "subcol": sub, "value": y })).expect("set y");
        }
    }
    // Exclude one cell WITHOUT a CellExclusionNote -> triggers AUDIT-11 (on xy-rep) and AUDIT-12 (on lin-indiv).
    s.execute("table.excludeCells", json!({ "sheet_id": "xy-rep", "cells": [{ "row": 5, "col": 0, "subcol": 2 }], "excluded": true }))
        .expect("exclude");
    s.execute("fit.run", json!({ "sheet_id": "lin-indiv", "source_sheet_id": "xy-rep", "kind": "linear_regression" })).expect("lin reg");

    let report = audit_project(s.document());
    let a10 = report.findings.iter().find(|f| f.rule_id == "AUDIT-10" && f.sheet_id == "lin-indiv").expect("expected AUDIT-10");
    assert_eq!(a10.severity, AuditSeverity::Info);
    assert!(
        !a10.evidence.contains("replicate_fit_mode") && !a10.evidence.contains("IndividualReplicates"),
        "must not leak internal field/variant: {}",
        a10.evidence
    );
    let a11 = report.findings.iter().find(|f| f.rule_id == "AUDIT-11" && f.sheet_id == "xy-rep").expect("expected AUDIT-11");
    assert_eq!(a11.severity, AuditSeverity::Warn);
    assert!(!a11.evidence.contains("CellExclusionNote"), "must not leak internal Rust type: {}", a11.evidence);
    let a12 = report.findings.iter().find(|f| f.rule_id == "AUDIT-12" && f.sheet_id == "lin-indiv").expect("expected AUDIT-12");
    assert_eq!(a12.severity, AuditSeverity::Info);

    // Adding a CellExclusionNote clears AUDIT-11 while AUDIT-12 remains (still no sensitivity check).
    s.execute(
        "table.excludeCellsWithReason",
        json!({ "sheet_id": "xy-rep", "coords": [{ "row": 5, "col": 0, "subcol": 2 }], "reason_tag": "instrument", "note": "bubble in well" }),
    )
    .expect("document exclusion");
    let report_after = audit_project(s.document());
    assert!(!report_after.findings.iter().any(|f| f.rule_id == "AUDIT-11"), "documented exclusion must clear AUDIT-11");
    assert!(report_after.findings.iter().any(|f| f.rule_id == "AUDIT-12"), "AUDIT-12 remains until sensitivity check exists");
}

#[test]
fn audit_13_14_15_flag_ambiguous_extrapolated_and_fixed_normalized_curve_fits() {
    let mut s = Session::new();
    // Curve data covering only the left tail (no upper plateau) so midpoint extrapolates beyond observed X
    // and 4PL parameters are ambiguous/unidentifiable.
    s.execute(
        "sheet.createData",
        json!({ "sheet_id": "xy-incomplete", "title": "Incomplete Dose", "kind": "xy", "cols": 1, "rows": 6, "auto_graph": false }),
    )
    .expect("create xy");
    for (r, (x, y)) in [(-9.0, 2.0), (-8.5, 2.5), (-8.0, 3.2), (-7.5, 4.8), (-7.0, 8.5), (-6.5, 16.0)].into_iter().enumerate() {
        s.execute("table.setXCells", json!({ "sheet_id": "xy-incomplete", "edits": [{ "row": r, "value": x }] })).expect("x");
        s.execute("table.setCell", json!({ "sheet_id": "xy-incomplete", "row": r, "col": 0, "value": y })).expect("y");
    }
    s.execute(
        "fit.run",
        json!({
            "sheet_id": "fit-ambig",
            "source_sheet_id": "xy-incomplete",
            "equation_id": "log_agonist_vs_response_4pl",
            "identify_unstable_parameters": true
        }),
    )
    .expect("fit ambiguous 4pl");

    // Full dose-response curve normalised to 0-100% and fitted with normalized (fixed 0-100) equation -> AUDIT-15.
    s.execute("sheet.createData", json!({ "sheet_id": "xy-full", "title": "Full Dose", "kind": "xy", "cols": 1, "rows": 7, "auto_graph": false }))
        .expect("create xy-full");
    for (r, (x, y)) in [(-9.0, 5.0), (-8.0, 12.0), (-7.0, 35.0), (-6.0, 72.0), (-5.0, 92.0), (-4.0, 98.0), (-3.0, 100.0)].into_iter().enumerate() {
        s.execute("table.setXCells", json!({ "sheet_id": "xy-full", "edits": [{ "row": r, "value": x }] })).expect("x");
        s.execute("table.setCell", json!({ "sheet_id": "xy-full", "row": r, "col": 0, "value": y })).expect("y");
    }
    s.execute("transform.run", json!({ "sheet_id": "xy-norm", "source_sheet_id": "xy-full", "kind": "normalize" })).expect("normalize xy");
    s.execute(
        "fit.run",
        json!({
            "sheet_id": "fit-norm-fixed",
            "source_sheet_id": "xy-norm",
            "equation_id": "log_agonist_vs_response_normalized"
        }),
    )
    .expect("fit normalized");

    // Also verify extrapolated midpoint explicitly via a second curve whose LogEC50 lies outside observed X.
    s.execute(
        "fit.run",
        json!({
            "sheet_id": "fit-extrap",
            "source_sheet_id": "xy-incomplete",
            "equation_id": "log_agonist_vs_response_normalized"
        }),
    )
    .expect("fit extrapolated");

    let report = audit_project(s.document());
    let a13 = report.findings.iter().find(|f| f.rule_id == "AUDIT-13" && f.sheet_id == "fit-ambig").expect("expected AUDIT-13");
    assert_eq!(a13.severity, AuditSeverity::Warn);

    let a14 = report
        .findings
        .iter()
        .find(|f| f.rule_id == "AUDIT-14" && (f.sheet_id == "fit-extrap" || f.sheet_id == "fit-ambig"))
        .expect("expected AUDIT-14");
    assert_eq!(a14.severity, AuditSeverity::Warn);

    let a15 = report.findings.iter().find(|f| f.rule_id == "AUDIT-15" && f.sheet_id == "fit-norm-fixed").expect("expected AUDIT-15");
    assert_eq!(a15.severity, AuditSeverity::Warn);
    assert!(a15.evidence.contains("xy-norm"));
    assert!(!a15.evidence.contains("log_agonist_vs_response_normalized"), "must display human equation name, not snake_case ID: {}", a15.evidence);
}

#[test]
fn imported_snapshot_is_reported_partial_and_never_counted_as_clean() {
    let mut doc = ProjectDocument::new("Imported Snapshot Study").expect("new doc");
    let imported_spec = AnalysisSpec::new("imp-1", "raw-data", AnalysisKind::ImportedSnapshot(ImportedSnapshotSpec::default())).expect("spec");
    let imported =
        ResultSheet::new_imported(imported_spec, "external_archive", "One-way ANOVA", "preserved cached external snapshot").expect("imported result");
    doc.add_result_sheet(imported).expect("add imported");

    let report = audit_project(&doc);
    assert_eq!(report.audited_result_sheets, 0, "imported snapshots must not be counted as audited computed sheets");
    assert_eq!(report.partial_sheets.len(), 1);
    let ps = &report.partial_sheets[0];
    assert_eq!(ps.sheet_id, "imp-1");
    assert_eq!(ps.status, "partial");
    assert_eq!(ps.source_format.as_deref(), Some(".prism"));
    assert!(ps.reason.contains(".prism file") && !ps.reason.contains("external_archive"), "unexpected partial reason: {}", ps.reason);
    assert!(report.summary.contains("partial coverage"), "summary must disclose partial coverage: {}", report.summary);
}

#[test]
fn dirty_frozen_stale_and_failed_sheets_are_reported_partial_and_never_counted_as_clean() {
    let mut doc = ProjectDocument::new("Non-Current Results Study").expect("new doc");
    let ds =
        DataSheet::new("col-1", "Groups", TableArchetype::Column(ColumnTable::new(ColumnDesignHint::default(), 2, 3).expect("col"))).expect("ds");
    doc.add_data_sheet(ds).expect("add ds");

    let dirty = ResultSheet::new(AnalysisSpec::new("res-dirty", "col-1", AnalysisKind::DescriptiveStats(DescriptiveSpec::default())).expect("spec"))
        .expect("dirty result");

    let mut frozen_stale =
        ResultSheet::new(AnalysisSpec::new("res-frozen-stale", "col-1", AnalysisKind::DescriptiveStats(DescriptiveSpec::default())).expect("spec"))
            .expect("frozen result");
    frozen_stale.frozen = true;
    frozen_stale.status = ResultStatus::FrozenStale;

    let mut failed =
        ResultSheet::new(AnalysisSpec::new("res-failed", "col-1", AnalysisKind::DescriptiveStats(DescriptiveSpec::default())).expect("spec"))
            .expect("failed result");
    failed.status = ResultStatus::Failed { code: ErrorCode::InsufficientData, message: String::from("not enough active observations") };

    doc.add_result_sheet(dirty).expect("add dirty");
    doc.add_result_sheet(frozen_stale).expect("add frozen stale");
    doc.add_result_sheet(failed).expect("add failed");

    let report = audit_project(&doc);
    assert_eq!(report.audited_result_sheets, 0, "non-UpToDate sheets must never be counted as audited");
    assert_eq!(report.partial_sheets.len(), 3);
    for (id, expected_substr) in
        [("res-dirty", "pending recalculation"), ("res-frozen-stale", "frozen and out of date"), ("res-failed", "failed to compute")]
    {
        let entry = report.partial_sheets.iter().find(|p| p.sheet_id == id).unwrap_or_else(|| panic!("missing partial entry for {id}"));
        assert_eq!(entry.status, "partial");
        assert!(entry.reason.contains(expected_substr), "unexpected reason for {id}: {}", entry.reason);
    }
    assert!(report.summary.contains("3 sheet(s) had partial coverage"), "summary must disclose all 3 partial sheets: {}", report.summary);
}

#[test]
fn audit_12_is_not_suppressed_by_roc_sensitivity_tab_or_companion_roc_sheet() {
    let mut s = Session::new();
    s.execute(
        "sheet.createData",
        json!({ "sheet_id": "col-roc", "title": "Biomarker", "kind": "column", "cols": 2, "rows": 8, "auto_graph": false }),
    )
    .expect("create column sheet");
    s.execute("table.setGroupTitles", json!({ "sheet_id": "col-roc", "titles": ["Control", "Disease"] })).expect("titles");
    set_column_values(&mut s, "col-roc", &[&[1.2, 1.5, 1.8, 2.0, 2.1, 2.3, 1.7, 9.9], &[4.5, 5.1, 4.9, 5.6, 6.0, 5.3, 4.8, 0.2]]);
    // Exclude 2 cells with documented reasons so AUDIT-11 is clear while AUDIT-12 must still fire.
    s.execute(
        "table.excludeCellsWithReason",
        json!({
            "sheet_id": "col-roc",
            "coords": [{ "row": 7, "col": 0 }, { "row": 7, "col": 1 }],
            "reason_tag": "qc",
            "note": "assay failure"
        }),
    )
    .expect("exclude 2 cells");

    // Run BOTH a t test AND a ROC curve analysis (whose result tabs contain "Sensitivity") on the same table.
    s.execute("stats.run", json!({ "sheet_id": "t-main", "source_sheet_id": "col-roc", "kind": "welch_t" })).expect("welch t");
    s.execute("stats.run", json!({ "sheet_id": "roc-main", "source_sheet_id": "col-roc", "kind": "roc" })).expect("roc");

    let report = audit_project(s.document());
    assert!(
        report.findings.iter().any(|f| f.rule_id == "AUDIT-12" && f.sheet_id == "t-main"),
        "ROC Sensitivity tab on companion sheet must not suppress AUDIT-12 on t-main: {:?}",
        report.findings
    );
    assert!(
        report.findings.iter().any(|f| f.rule_id == "AUDIT-12" && f.sheet_id == "roc-main"),
        "ROC Sensitivity tab must not suppress AUDIT-12 on roc-main itself: {:?}",
        report.findings
    );

    // An explicit typed exclusion-sensitivity tab on `t-main` DOES clear AUDIT-12 for `t-main` (and only `t-main`).
    let mut doc = s.document().clone();
    let t_sheet = doc.result_sheet_mut(&SheetId::new("t-main")).expect("t-main");
    t_sheet.tabs.push(ResultTab {
        id: String::from("exclusion-sensitivity"),
        title: String::from("Exclusion sensitivity comparison"),
        kind: ResultTabKind::Diagnostics,
        column_headers: vec![String::from("Estimate")],
        row_labels: vec![String::from("All data")],
        rows: vec![vec![ResultCell::Text(String::from("recorded"))]],
        footnotes: Vec::new(),
    });
    let report_with_sens = audit_project(&doc);
    assert!(
        !report_with_sens.findings.iter().any(|f| f.rule_id == "AUDIT-12" && f.sheet_id == "t-main"),
        "explicit exclusion-sensitivity tab should clear AUDIT-12 on t-main"
    );
    assert!(
        report_with_sens.findings.iter().any(|f| f.rule_id == "AUDIT-12" && f.sheet_id == "roc-main"),
        "exclusion-sensitivity tab on t-main must not suppress AUDIT-12 on unrelated roc-main"
    );
}
