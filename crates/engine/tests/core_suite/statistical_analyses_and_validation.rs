#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! End-to-end statistical analysis execution, parameter validation, Levene/Brown-Forsythe, Cox, power, and Bland-Altman tests.

use curvebook_chart::{ChartScene, PathCmd, ScenePrimitive, compile_graph};
use curvebook_doc::{
    AnalysisKind, AnalysisSpec, BlandAltmanSpec, Cell, ClusterDistance, ClusterLinkage, ColumnDesignHint, ColumnTable, ContingencyMethod,
    ContingencySpec, CoxTieMethod, DataSheet, DemingErrorSpec, ErrorBarDirection, ErrorBarMetric, ErrorBarSpec, ErrorCode, GraphSheet,
    GraphicalDataObject, GroupedTable, InfoSheet, KappaWeighting, LeveneCenter, LeveneTestSpec, LinearRegressionSpec, MultiplicityMethod,
    MultiplicitySpec, MultivariateSpec, NonlinearFitSpec, OneWayAnovaSpec, OneWayMethod, OutlierSpec, PValueStackSpec, PowerAnalysisSpec,
    PowerEffectSpec, PowerSolveTarget, PowerTailMode, PowerTestFamily, ProjectDocument, ResultCell, ResultStatus, ResultTabKind, SheetId,
    SimulationNoise, SubcolumnMode, SummaryMeasure, SummaryPointError, SurvivalAnalysisSpec, TableArchetype, TransformAnalysisSpec, TwoGroupMethod,
    TwoGroupSpec, VariableRole,
};
use curvebook_engine::Session;
use curvebook_engine::dag::recalculate_project_with_report;
use curvebook_engine::methods_report::{ReportFormat, generate_methods_report};
use curvebook_math::ConfidenceLevel;
use curvebook_stats::column::summarize_pre_summarized_points;
use curvebook_stats::run_analysis as execute_stats_analysis;
use curvebook_testkit::assert_approx_eq;
use serde_json::{Value, json};

use crate::common::{
    TempDir, approx_eq, assert_bad_input, assert_bad_inputs, assert_err_cases, col_sheet, col_sheet_hint, contingency_sheet, err_cmd,
    grouped_rep_sheet, mv_sheet, ok_cmd, pow_sheet, rs, run_wire_as_typed, scalar, scalar_ds, session_with, xy_rep_sheet, xy_sheet,
};

const HET: [&[f64]; 4] = [
    &[10.2, 10.8, 9.9, 11.1, 10.5, 10.3],
    &[12.1, 14.8, 11.2, 15.6, 13.4, 16.2, 12.9, 14.1],
    &[18.5, 22.0, 16.4, 24.1, 19.8],
    &[25.0, 25.4, 24.8, 25.7, 25.1, 25.5, 24.9],
];

const TWO: [&[f64]; 2] = [&[23.1, 25.4, 21.8, 24.0, 26.2, 22.7], &[18.5, 20.1, 17.9, 21.3, 19.2, 18.8, 20.6]];

fn groups_sheet(id: &str, groups: &[&[f64]]) -> DataSheet {
    let names: Vec<String> = (1..=groups.len()).map(|i| format!("Group {i}")).collect();
    let cols: Vec<(&str, &[f64])> = names.iter().map(String::as_str).zip(groups.iter().copied()).collect();
    col_sheet(id, "Variance groups", &cols)
}

fn make_col_grid(id: &str, cols: usize, rows: usize, f: fn(usize, usize) -> f64) -> DataSheet {
    let data: Vec<(String, Vec<f64>)> = (0..cols).map(|c| (format!("G{c}"), (0..rows).map(|r| f(c, r)).collect())).collect();
    let refs: Vec<(&str, &[f64])> = data.iter().map(|(n, v)| (n.as_str(), v.as_slice())).collect();
    col_sheet(id, "Columns", &refs)
}

fn make_single_xy(id: &str) -> DataSheet {
    xy_sheet(id, "Single XY", "X", &[1.0, 2.0, 3.0, 4.0, 5.0], &[("Y0", &[4.0, 5.0, 6.0, 7.0, 8.0])])
}

fn make_two_xy(id: &str) -> DataSheet {
    xy_sheet(id, "Two XY", "X", &[1.0, 2.0, 3.0, 4.0, 5.0], &[("Y0", &[4.0, 5.0, 6.0, 7.0, 8.0]), ("Y1", &[201.0, 202.0, 203.0, 204.0, 205.0])])
}

fn seed_two_group_col(id: &str) -> DataSheet {
    col_sheet(id, "TwoGroup", &[("Ctrl", &[10.0, 11.2, 9.8, 10.5, 11.0]), ("Drug", &[15.2, 16.0, 14.8, 17.1, 15.9])])
}

fn assert_reports_contain(doc: &ProjectDocument, checks: &[(&str, &[&str])]) {
    for (res_id, expected_substrs) in checks {
        let md = generate_methods_report(doc, &SheetId::new(*res_id), ReportFormat::Markdown).unwrap();
        for needle in *expected_substrs {
            assert!(md.contains(needle), "expected `{needle}` in `{res_id}` report:\n{md}");
        }
        let lower = md.to_ascii_lowercase();
        for forbidden in
            ["recommend switching", "switch to", "consider switching", "use welch", "use mann-whitney", "apply log transform", "transform the data"]
        {
            assert!(!lower.contains(forbidden), "QOL-7 violation `{forbidden}` in report:\n{md}");
        }
    }
}

// ---------------------------------------------------------------------------
// Levene / Brown-Forsythe & Bland-Altman overflow guard
// ---------------------------------------------------------------------------

#[test]
fn d1_brown_forsythe_and_levene_match_scipy_and_r_through_session_execute() {
    let mut s = session_with("R19.2 Levene", vec![groups_sheet("het", &HET)]);
    let summary_text = |sess: &Session, id: &str, label: &str| {
        let tab = rs(sess, id).tabs.iter().find(|t| t.id == "levene-summary").unwrap();
        let idx = tab.row_labels.iter().position(|l| l == label).unwrap();
        match tab.rows[idx].first() {
            Some(ResultCell::Text(t)) => t.clone(),
            other => panic!("row `{label}` not text: {other:?}"),
        }
    };

    ok_cmd(&mut s, "stats.run", json!({ "sheet_id": "res-lev", "source_sheet_id": "het", "kind": "levene" }));
    assert_eq!(
        (rs(&s, "res-lev").status.clone(), &rs(&s, "res-lev").analysis.kind),
        (ResultStatus::UpToDate, &AnalysisKind::LeveneTest(LeveneTestSpec { center: LeveneCenter::Median }))
    );
    for (k, exp, atol, rtol) in [
        ("F", 6.458_547_396_160_991, 1e-10, 1e-10),
        ("DFn", 3.0, 1e-12, 0.0),
        ("DFd", 22.0, 1e-12, 0.0),
        ("P value", 2.657_922_147_045_504e-3, 1e-10, 1e-10),
        ("Total N", 26.0, 1e-12, 0.0),
    ] {
        assert_approx_eq(scalar_ds(&s, "res-lev", k, None).unwrap(), exp, atol, rtol, k);
    }
    assert_eq!(summary_text(&s, "res-lev", "Method"), LeveneCenter::Median.method_label());
    for (g, (n, med, mad)) in
        [(6.0, 10.40, 0.333_333_333_333_333_3), (8.0, 13.75, 1.3875), (5.0, 19.80, 2.240_000_000_000_000_7), (7.0, 25.10, 0.271_428_571_428_571_2)]
            .into_iter()
            .enumerate()
    {
        assert_approx_eq(scalar_ds(&s, "res-lev", "N", Some(g)).unwrap(), n, 1e-12, 0.0, "n");
        assert_approx_eq(scalar_ds(&s, "res-lev", "Center", Some(g)).unwrap(), med, 1e-12, 0.0, "median");
        assert_approx_eq(scalar_ds(&s, "res-lev", "Mean abs deviation", Some(g)).unwrap(), mad, 1e-12, 0.0, "mad_median");
    }

    ok_cmd(&mut s, "analysis.updateParams", json!({ "sheet_id": "res-lev", "center": "mean" }));
    assert_eq!(
        (rs(&s, "res-lev").status.clone(), &rs(&s, "res-lev").analysis.kind),
        (ResultStatus::UpToDate, &AnalysisKind::LeveneTest(LeveneTestSpec { center: LeveneCenter::Mean }))
    );
    assert_approx_eq(scalar_ds(&s, "res-lev", "F", None).unwrap(), 7.895_495_746_240_47, 1e-10, 1e-10, "Levene mean F");
    assert_approx_eq(scalar_ds(&s, "res-lev", "P value", None).unwrap(), 9.328_792_479_575_741e-4, 1e-10, 1e-10, "Levene mean P");
    assert_eq!(summary_text(&s, "res-lev", "Method"), LeveneCenter::Mean.method_label());
    for (g, (mean, mad)) in
        [(10.466_666_666_666_67, 0.333_333_333_333_333_3), (13.7875, 1.3875), (20.16, 2.312_000_000_000_000_3), (25.2, 0.285_714_285_714_285_2)]
            .into_iter()
            .enumerate()
    {
        assert_approx_eq(scalar_ds(&s, "res-lev", "Center", Some(g)).unwrap(), mean, 1e-12, 0.0, "mean");
        assert_approx_eq(scalar_ds(&s, "res-lev", "Mean abs deviation", Some(g)).unwrap(), mad, 1e-12, 0.0, "mad_mean");
    }
    assert!(generate_methods_report(s.document(), &SheetId::new("res-lev"), ReportFormat::Markdown).unwrap().contains("Levene's test"));
}

#[test]
fn d1_two_group_brown_forsythe_and_mean_shorthand_via_analysis_run() {
    let mut s = session_with("R19.2 Two", vec![groups_sheet("two", &TWO), groups_sheet("het", &HET)]);
    run_wire_as_typed(
        &mut s,
        &[
            ("analysis.run", json!({ "sheet_id": "res-two", "source_sheet_id": "two", "kind": "brown_forsythe_variance" })),
            ("stats.run", json!({ "sheet_id": "res-m", "source_sheet_id": "het", "kind": "levene_mean" })),
        ],
    );
    assert_approx_eq(scalar_ds(&s, "res-two", "F", None).unwrap(), 0.676_290_810_583_538_6, 1e-10, 1e-10, "two-group BF F");
    assert_approx_eq(scalar_ds(&s, "res-two", "P value", None).unwrap(), 0.428_333_491_728_102_9, 1e-10, 1e-10, "two-group BF P");
    assert_approx_eq(scalar_ds(&s, "res-two", "DFd", None).unwrap(), 11.0, 1e-12, 0.0, "two-group DFd");
    assert_approx_eq(scalar_ds(&s, "res-m", "F", None).unwrap(), 7.895_495_746_240_47, 1e-10, 1e-10, "levene_mean F");
}

#[test]
fn selected_columns_live_edit_and_text_cells() {
    let mut s = session_with("R19.2 Sel", vec![groups_sheet("het", &HET), groups_sheet("pair", &[HET[1], HET[3]])]);
    run_wire_as_typed(
        &mut s,
        &[
            ("stats.run", json!({ "sheet_id": "res-sel", "source_sheet_id": "het", "kind": "levene", "selected_data_sets": [1, 3] })),
            ("stats.run", json!({ "sheet_id": "res-ref", "source_sheet_id": "pair", "kind": "levene" })),
        ],
    );
    let f_sel = scalar_ds(&s, "res-sel", "F", None).unwrap();
    assert_approx_eq(f_sel, scalar_ds(&s, "res-ref", "F", None).unwrap(), 1e-12, 1e-12, "selected vs pair");
    assert_approx_eq(scalar_ds(&s, "res-sel", "Groups", None).unwrap(), 2.0, 1e-12, 0.0, "group count");

    ok_cmd(&mut s, "table.setCell", json!({ "sheet_id": "het", "row": 0, "col": 1, "subcol": 0, "value": 30.0 }));
    assert!(rs(&s, "res-sel").status == ResultStatus::UpToDate && (scalar_ds(&s, "res-sel", "F", None).unwrap() - f_sel).abs() > 1e-6);

    ok_cmd(&mut s, "table.setCell", json!({ "sheet_id": "het", "row": 0, "col": 3, "subcol": 0, "value": "n/a" }));
    assert_eq!(rs(&s, "res-sel").status, ResultStatus::UpToDate);
    assert_approx_eq(scalar_ds(&s, "res-sel", "N", Some(3)).unwrap(), 6.0, 1e-12, 0.0, "text cell dropped");
    assert!(rs(&s, "res-sel").checklist.iter().any(|c| c.assumption == "Numeric input validation"));
}

#[test]
fn edge_cases_return_typed_errors_without_panicking() {
    let mut s = session_with(
        "R19.2 Edge",
        vec![
            groups_sheet("const", &[&[5.0, 5.0, 5.0], &[7.0, 7.0, 7.0, 7.0]]),
            groups_sheet("pairs", &[&[1.0, 3.0], &[2.0, 8.0], &[4.0, 4.5]]),
            groups_sheet("single", &[&[1.0, 2.0, 3.0], &[4.0]]),
            groups_sheet("onecol", &[&[1.0, 2.0, 3.0]]),
            DataSheet::new("grp", "Grouped", TableArchetype::Grouped(GroupedTable::new(SubcolumnMode::RawReplicates(3), 2, 2).unwrap())).unwrap(),
            groups_sheet("het", &HET),
        ],
    );
    let run = |sess: &mut Session, src: &str, extra: Value| {
        let mut params = json!({ "source_sheet_id": src, "kind": "levene" });
        if let (Some(p), Some(e)) = (params.as_object_mut(), extra.as_object()) {
            p.extend(e.clone());
        }
        sess.execute("stats.run", params).unwrap_err()
    };
    for (src, extra, needle) in [
        ("const", json!({}), "Levene test absolute deviations"),
        ("pairs", json!({}), "sample variance is zero"),
        ("single", json!({}), "Levene group: requires at least 2"),
        ("onecol", json!({}), "Levene test: requires at least 2"),
        ("het", json!({ "selected_data_sets": [2] }), "Levene test: requires at least 2"),
    ] {
        let msg = run(&mut s, src, extra).message().to_owned();
        assert!(msg.contains(needle), "expected `{needle}` in `{msg}`");
    }
    let _ = (run(&mut s, "het", json!({ "selected_data_sets": [0, 9] })), run(&mut s, "grp", json!({})));
    assert_eq!(
        (run(&mut s, "het", json!({ "center": "mode" })).code, run(&mut s, "het", json!({ "threshold": 0.01 })).code),
        (ErrorCode::BadInput, ErrorCode::BadInput)
    );
    assert!(s.document().result_sheets.is_empty());
}

#[test]
fn r1_x2_09_overflowing_bland_altman_fails_cleanly_and_never_blocks_save() {
    let pair = |title: &str, a: &[f64], b: &[f64]| {
        session_with(title, vec![col_sheet_hint("col-ba", title, ColumnDesignHint::PairedRepeatedMeasures, &[("Method A", a), ("Method B", b)])])
    };

    let mut s0 = pair("Scaled Extreme", &[1e300, 1.1e300, 1.2e300], &[-1e300, 1e300, 1.5e300]);
    ok_cmd(&mut s0, "analysis.add", json!({ "sheet_id": "res-ba", "source_sheet_id": "col-ba", "kind": "stats.bland_altman" }));
    assert!(rs(&s0, "res-ba").status == ResultStatus::UpToDate && curvebook_format::save_project_bytes(s0.document()).is_ok());

    let (ovf_a, ovf_b) = ([1e308, 1.1e308, 1.2e308], [-1e308, 1e308, 1.5e308]);
    let mut s1 = pair("Overflow Add", &ovf_a, &ovf_b);
    assert!(s1.execute("analysis.add", json!({ "sheet_id": "res-ba", "source_sheet_id": "col-ba", "kind": "stats.bland_altman" })).is_err());
    assert!(s1.document().result_sheet(&SheetId::new("res-ba")).is_none() && curvebook_format::save_project_bytes(s1.document()).is_ok());
    ok_cmd(&mut s1, "project.save", json!({}));

    let mut s2 = pair("Overflow Downstream", &[10.0, 20.0, 30.0], &[11.5, 21.5, 31.5]);
    ok_cmd(&mut s2, "analysis.add", json!({ "sheet_id": "res-ba", "source_sheet_id": "col-ba", "kind": "stats.bland_altman" }));
    assert_eq!(rs(&s2, "res-ba").status, ResultStatus::UpToDate);
    for (r, (&a, &b)) in ovf_a.iter().zip(ovf_b.iter()).enumerate() {
        ok_cmd(&mut s2, "table.setCell", json!({ "sheet_id": "col-ba", "row": r, "col": 0, "value": a }));
        ok_cmd(&mut s2, "table.setCell", json!({ "sheet_id": "col-ba", "row": r, "col": 1, "value": b }));
    }
    let res = rs(&s2, "res-ba");
    assert!(
        matches!(res.status, ResultStatus::Failed { .. })
            && res.fitted_curves.is_empty()
            && res.scalars.is_empty()
            && res.tabs.is_empty()
            && res.pairwise_comparisons.is_empty()
            && res.analyzable_data.is_none()
    );
    assert!(curvebook_format::save_project_bytes(s2.document()).is_ok());
    ok_cmd(&mut s2, "project.save", json!({}));
}

// ---------------------------------------------------------------------------
// Categorical, agreement, paired sign, cluster, & factorial workflows
// ---------------------------------------------------------------------------

#[test]
fn analysis_wave20_21_categorical_agreement_binomial_and_reports() {
    let mut session = session_with(
        "Wave 20-21 Categorical & Agreement",
        vec![
            pow_sheet("pow-bin", "Binomial Counts", &["Responder", "Non-responder"], &[18.0, 2.0]),
            pow_sheet("pow-gof", "Mendelian 1:2:1", &["AA", "AB", "BB"], &[25.0, 50.0, 25.0]),
            contingency_sheet(
                "ct-ck",
                "Raters Pair",
                &["Mild", "Mod", "Sev"],
                &["A", "B", "C"],
                &[&[10.0, 2.0, 0.0], &[1.0, 12.0, 2.0], &[0.0, 1.0, 9.0]],
            ),
            contingency_sheet(
                "ct-fk",
                "Multi-Rater",
                &[],
                &["A", "B", "C"],
                &[&[3.0, 0.0, 0.0], &[0.0, 3.0, 0.0], &[2.0, 1.0, 0.0], &[0.0, 0.0, 3.0], &[1.0, 1.0, 1.0]],
            ),
        ],
    );
    let sv = |s: &Session, id: &str, name: &str| rs(s, id).lookup_scalar(name, None).unwrap();

    ok_cmd(
        &mut session,
        "analysis.run",
        json!({ "sheet_id": "res-binom", "source_sheet_id": "pow-bin", "kind": "exact_binomial", "null_proportion": 0.5 }),
    );
    assert!((sv(&session, "res-binom", "proportion") - 0.9).abs() < 1e-12 && (sv(&session, "res-binom", "null_proportion") - 0.5).abs() < 1e-12);
    ok_cmd(&mut session, "analysis.updateParams", json!({ "sheet_id": "res-binom", "null_proportion": 0.8 }));
    assert!((sv(&session, "res-binom", "null_proportion") - 0.8).abs() < 1e-12);

    ok_cmd(
        &mut session,
        "analysis.run",
        json!({ "sheet_id": "res-gof", "source_sheet_id": "pow-gof", "kind": "contingency", "method": "pearson", "expected_proportions": [1.0, 2.0, 1.0] }),
    );
    assert!(sv(&session, "res-gof", "Goodness-of-fit chi-square") < 1e-9);

    ok_cmd(&mut session, "analysis.run", json!({ "sheet_id": "res-ck", "source_sheet_id": "ct-ck", "kind": "cohen_kappa", "weighting": "linear" }));
    let k_lin = sv(&session, "res-ck", "kappa");
    ok_cmd(&mut session, "analysis.updateParams", json!({ "sheet_id": "res-ck", "weighting": "quadratic" }));
    let k_quad = sv(&session, "res-ck", "kappa");
    assert!(
        k_quad > k_lin
            && k_quad < 1.0
            && matches!(
                rs(&session, "res-ck").analysis.kind,
                AnalysisKind::Contingency(ContingencySpec { method: ContingencyMethod::CohenKappa { weighting: KappaWeighting::Quadratic }, .. })
            )
    );

    ok_cmd(&mut session, "analysis.run", json!({ "sheet_id": "res-fk", "source_sheet_id": "ct-fk", "kind": "fleiss_kappa" }));
    assert!(sv(&session, "res-fk", "kappa").is_finite());

    assert_reports_contain(
        session.document(),
        &[
            ("res-binom", &["null proportion p0 = 0.8", "Clopper-Pearson", "Wilson score", "Agresti-Coull"]),
            ("res-gof", &["custom ratios (1, 2, 1"]),
            ("res-ck", &["Cohen's kappa", "quadratic Fleiss-Cohen"]),
            ("res-fk", &["Fleiss' chance-corrected kappa"]),
        ],
    );
}

#[test]
fn analysis_wave20_21_paired_sample_cluster_factorial_and_reports() {
    let col_pair = col_sheet_hint(
        "col-pair",
        "Paired Outcome",
        ColumnDesignHint::PairedRepeatedMeasures,
        &[("Post", &[12.0, 15.0, 14.0, 18.0, 11.0, 20.0]), ("Pre", &[10.0, 11.0, 11.0, 12.0, 11.0, 14.0])],
    );
    let pts = [(0.0, 0.2), (0.2, 0.1), (0.1, 0.3), (0.3, 0.0), (8.0, 8.2), (8.2, 8.1), (8.1, 8.4), (7.9, 8.0)];
    let mv_clust = mv_sheet(
        "mv-clust",
        "Cluster MV",
        &[],
        &[
            ("Group", Some(VariableRole::Categorical), &(0..8).map(|r| Cell::text(if r < 4 { "Lo" } else { "Hi" })).collect::<Vec<_>>()),
            ("F1", Some(VariableRole::Continuous), &pts.iter().map(|p| Cell::number(p.0)).collect::<Vec<_>>()),
            ("F2", Some(VariableRole::Continuous), &pts.iter().map(|p| Cell::number(p.1)).collect::<Vec<_>>()),
        ],
    );
    let grp = grouped_rep_sheet(
        "grp-2x2",
        "Factorial 2x2",
        &["Control", "Stim"],
        &[("Vehicle", &[&[10.0, 10.5, 9.8], &[20.0, 20.4, 19.6]]), ("Drug", &[&[12.0, 12.2, 11.8], &[30.0, 30.5, 29.7]])],
    );
    let mut session = session_with("Wave 20-21 Paired/Cluster/Factorial", vec![col_pair, mv_clust, grp]);
    let sv = |s: &Session, id: &str, name: &str| rs(s, id).lookup_scalar(name, None).unwrap();

    ok_cmd(&mut session, "analysis.run", json!({ "sheet_id": "res-sign", "source_sheet_id": "col-pair", "kind": "paired_sign_test" }));
    assert!(
        (sv(&session, "res-sign", "median_difference") - 3.5).abs() < 1e-12
            && (sv(&session, "res-sign", "n_positive") - 5.0).abs() < 1e-12
            && (sv(&session, "res-sign", "n_ties") - 1.0).abs() < 1e-12
    );

    ok_cmd(
        &mut session,
        "transform.run",
        json!({ "sheet_id": "res-rs", "source_sheet_id": "mv-clust", "kind": "random_sample", "seed": 11, "sample_size": 4, "stratify_column": 0, "proportional_allocation": true }),
    );
    assert_eq!(rs(&session, "res-rs").analyzable_data.as_ref().unwrap().archetype.row_count(), 4);
    ok_cmd(&mut session, "analysis.updateParams", json!({ "sheet_id": "res-rs", "sample_size": 6 }));
    assert_eq!(rs(&session, "res-rs").analyzable_data.as_ref().unwrap().archetype.row_count(), 6);
    assert!(matches!(rs(&session, "res-rs").analysis.kind, AnalysisKind::Transform(TransformAnalysisSpec::RandomSample { sample_size: 6, .. })));

    ok_cmd(
        &mut session,
        "analysis.run",
        json!({ "sheet_id": "res-cl", "source_sheet_id": "mv-clust", "kind": "clustering", "selected_data_sets": [1, 2], "distance": "manhattan", "linkage": "upgma", "k_means_k": null, "k_sweep_max": 4 }),
    );
    assert!(
        rs(&session, "res-cl").status == ResultStatus::UpToDate
            && matches!(
                rs(&session, "res-cl").analysis.kind,
                AnalysisKind::Multivariate(MultivariateSpec::Clustering {
                    k_means_k: None,
                    distance: ClusterDistance::Manhattan,
                    linkage: ClusterLinkage::Upgma,
                    k_sweep_max: Some(4),
                    ..
                })
            )
    );
    ok_cmd(
        &mut session,
        "analysis.updateParams",
        json!({ "sheet_id": "res-cl", "k_means_k": 2, "distance": "cosine", "linkage": "ward", "k_sweep_max": 3 }),
    );
    assert!(matches!(
        rs(&session, "res-cl").analysis.kind,
        AnalysisKind::Multivariate(MultivariateSpec::Clustering {
            k_means_k: Some(2),
            distance: ClusterDistance::Cosine,
            linkage: ClusterLinkage::Ward,
            k_sweep_max: Some(3),
            ..
        })
    ));

    ok_cmd(
        &mut session,
        "analysis.run",
        json!({ "sheet_id": "res-2way", "source_sheet_id": "grp-2x2", "kind": "two_way_anova", "multiplicity": "tukey" }),
    );
    let mut doc_recalc = session.document().clone();
    assert!(recalculate_project_with_report(&mut doc_recalc).unwrap().evaluated_order.contains(&SheetId::new("res-2way")));
    assert!(doc_recalc.result_sheet(&SheetId::new("res-2way")).unwrap().tabs.iter().any(|t| t.kind == ResultTabKind::MultipleComparisons));

    assert_reports_contain(
        session.document(),
        &[
            ("res-sign", &["paired sign test", "exact order-statistic confidence interval"]),
            ("res-rs", &["Fisher-Yates random sampling without replacement", "n = 6 rows"]),
            ("res-cl", &["cosine dissimilarity", "Ward.D2 minimum-variance", "cophenetic correlation", "k = 2 clusters"]),
        ],
    );
    let _ = AnalysisSpec::new(
        "typed-sign",
        "col-pair",
        AnalysisKind::TwoGroupComparison(TwoGroupSpec { method: TwoGroupMethod::PairedSignTest, ..Default::default() }),
    )
    .unwrap();
    let _ = MultiplicitySpec {
        method: MultiplicityMethod::TukeyHsd,
        threshold: 0.05,
        report_confidence_intervals: true,
        control_column: None,
        selected_pairs: None,
    };
}

// ---------------------------------------------------------------------------
// Patch validation, descriptive parity, & parameter guards
// ---------------------------------------------------------------------------

#[test]
fn da02_05_patch_analysis_kind_fields_handles_schema_nullable_non_option_fields() {
    let dose_xy =
        xy_sheet("xy1", "Dose", "X", &[-9.0, -8.0, -7.0, -6.0, -5.0, -4.0, -3.0, -2.0], &[("Y", &[10.0, 12.0, 22.0, 52.0, 84.0, 96.0, 99.0, 100.0])]);
    let mut session = session_with(
        "DA-02-05",
        vec![
            dose_xy,
            col_sheet("pvals", "PValues", &[("P", &[0.001, 0.015, 0.04, 0.2, 0.6])]),
            make_col_grid("col2", 2, 5, |c, r| 10.0 + (c as f64) * 3.0 + (r as f64) * 0.5),
        ],
    );
    run_wire_as_typed(
        &mut session,
        &[
            (
                "fit.run",
                json!({ "sheet_id": "fit-null", "source_sheet_id": "xy1", "kind": "4pl", "identify_unstable_parameters": null, "equation_id": null }),
            ),
            (
                "stats.pvalueStack",
                json!({ "sheet_id": "pstack-null", "source_sheet_id": "pvals", "method": "benjamini_hochberg", "threshold": null }),
            ),
            (
                "stats.run",
                json!({ "sheet_id": "desc-1", "source_sheet_id": "col2", "kind": "descriptive", "hypothetical_value": 10.0, "custom_upper_percentile": 90.0 }),
            ),
            ("analysis.updateParams", json!({ "sheet_id": "desc-1", "hypothetical_value": null, "custom_upper_percentile": null })),
        ],
    );
    assert!(matches!(rs(&session, "pstack-null").analysis.kind, AnalysisKind::PValueStack(ref ps) if (ps.threshold - 0.05).abs() < 1e-12));
    assert!(
        matches!(rs(&session, "desc-1").analysis.kind, AnalysisKind::DescriptiveStats(ref d) if d.hypothetical_value.is_none() && d.custom_upper_percentile.is_none())
    );
    assert_bad_input(&mut session, "stats.run", json!({ "source_sheet_id": "col2", "kind": "bland_altman", "column_a": null }));
}

#[test]
fn descriptive_parity_options_methods_report_and_raw_x_scale_warning() {
    let raw_molar_xy = xy_sheet(
        "xy-raw-molar",
        "Raw Molar Dose",
        "Concentration (M)",
        &[1e-9, 1e-8, 1e-7, 1e-6, 1e-5],
        &[("Response", &[5.0, 18.0, 52.0, 86.0, 96.0])],
    );
    let mut session =
        session_with("R19-1-Engine", vec![make_col_grid("col2", 2, 10, |c, r| 10.0 + (c as f64) * 3.0 + (r as f64) * 0.5), raw_molar_xy]);

    ok_cmd(
        &mut session,
        "stats.run",
        json!({ "sheet_id": "desc-parity", "source_sheet_id": "col2", "kind": "descriptive", "custom_upper_percentile": 90.0, "significant_digits": 4, "save_as_default": true, "visible_metrics": { "harmonic_mean": false, "sum": false } }),
    );
    let desc_rs = rs(&session, "desc-parity");
    assert!(
        matches!(&desc_rs.analysis.kind, AnalysisKind::DescriptiveStats(d) if d.significant_digits == Some(4) && d.save_as_default && !d.visible_metrics.harmonic_mean && !d.visible_metrics.sum && d.visible_metrics.mean_sd_sem)
    );
    let tab = desc_rs.tabs.iter().find(|t| t.id == "desc-summary").unwrap();
    assert!(
        tab.row_labels.iter().any(|l| l == "10% Percentile (Type 6)")
            && tab.row_labels.iter().any(|l| l == "90% Percentile (Type 6)")
            && !tab.row_labels.iter().any(|l| l == "Harmonic mean" || l == "Sum")
    );

    let md = ok_cmd(&mut session, "result.generateReport", json!({ "result_sheet_id": "desc-parity", "format": "markdown" })).payload["report"]
        .as_str()
        .unwrap_or("")
        .to_owned();
    assert!(md.contains("Hyndman-Fan Type 6") && md.contains("4 significant digits") && md.contains("2 metric group(s) hidden"));

    ok_cmd(&mut session, "analysis.updateParams", json!({ "sheet_id": "desc-parity", "significant_digits": null }));
    assert!(matches!(&rs(&session, "desc-parity").analysis.kind, AnalysisKind::DescriptiveStats(d) if d.significant_digits.is_none()));
    assert_bad_inputs(
        &mut session,
        &[
            ("stats.run", json!({ "source_sheet_id": "col2", "kind": "descriptive", "significant_digits": 0 })),
            ("stats.run", json!({ "source_sheet_id": "col2", "kind": "descriptive", "significant_digits": 16 })),
            ("analysis.updateParams", json!({ "sheet_id": "desc-parity", "significant_digits": 0 })),
        ],
    );

    let fit_out = ok_cmd(
        &mut session,
        "fit.run",
        json!({ "sheet_id": "fit-raw-molar", "source_sheet_id": "xy-raw-molar", "equation_id": "log_agonist_vs_response_4pl" }),
    );
    assert!(fit_out.warnings.iter().any(|w| w.contains("agonist_vs_response_4pl")));
    assert!(fit_out.payload["scale_warnings"].as_array().unwrap().iter().any(|w| w.as_str().is_some_and(|s| s.contains("agonist_vs_response_4pl"))));
}

#[test]
fn audit_4_bland_altman_xy_mode_persists_across_column_additions_updates_and_retarget() {
    let mut session = session_with(
        "Audit #4 Bland-Altman XY",
        vec![make_single_xy("xy1"), make_two_xy("xy2"), make_col_grid("col2", 2, 5, |c, r| (c * 10 + r + 1) as f64 + 0.1 * (r as f64))],
    );
    ok_cmd(&mut session, "stats.run", json!({ "sheet_id": "ba-xy1", "source_sheet_id": "xy1", "kind": "bland_altman" }));
    let bias_before = scalar(&session, "ba-xy1", "Bias");
    assert!((bias_before.abs() - 3.0).abs() < 1e-9);
    assert!(matches!(
        rs(&session, "ba-xy1").analysis.kind,
        AnalysisKind::BlandAltman(BlandAltmanSpec { xy_compare_x_vs_y: Some(true), column_a: 0, column_b: 1, .. })
    ));

    ok_cmd(&mut session, "table.paste", json!({ "sheet_id": "xy1", "start_row": 0, "start_col": 1, "text": "200\n201\n202\n203\n204" }));
    assert!((scalar(&session, "ba-xy1", "Bias") - bias_before).abs() < 1e-9);
    ok_cmd(&mut session, "analysis.updateParams", json!({ "sheet_id": "ba-xy1", "confidence_percent": 99.0 }));
    assert!(
        (scalar(&session, "ba-xy1", "Bias") - bias_before).abs() < 1e-9
            && matches!(rs(&session, "ba-xy1").analysis.kind, AnalysisKind::BlandAltman(BlandAltmanSpec { xy_compare_x_vs_y: Some(true), .. }))
    );

    run_wire_as_typed(
        &mut session,
        &[
            ("stats.run", json!({ "sheet_id": "ba-xy2", "source_sheet_id": "xy2", "kind": "bland_altman" })),
            ("analysis.run", json!({ "sheet_id": "ba-xy2-x", "source_sheet_id": "xy2", "kind": "bland_altman", "xy_compare_x_vs_y": true })),
        ],
    );
    assert!(matches!(rs(&session, "ba-xy2").analysis.kind, AnalysisKind::BlandAltman(BlandAltmanSpec { xy_compare_x_vs_y: Some(false), .. })));
    assert!(matches!(rs(&session, "ba-xy2-x").analysis.kind, AnalysisKind::BlandAltman(BlandAltmanSpec { xy_compare_x_vs_y: Some(true), .. })));
    assert!((scalar(&session, "ba-xy2-x", "Bias").abs() - 3.0).abs() < 1e-9);
    assert_bad_input(
        &mut session,
        "stats.run",
        json!({ "source_sheet_id": "xy2", "kind": "bland_altman", "xy_compare_x_vs_y": true, "column_b": 2 }),
    );

    ok_cmd(&mut session, "analysis.retargetData", json!({ "sheet_id": "ba-xy1", "source_sheet_id": "xy2" }));
    assert!(matches!(rs(&session, "ba-xy1").analysis.kind, AnalysisKind::BlandAltman(BlandAltmanSpec { xy_compare_x_vs_y: Some(false), .. })));
    ok_cmd(&mut session, "analysis.retargetData", json!({ "sheet_id": "ba-xy1", "source_sheet_id": "col2" }));
    assert!(matches!(rs(&session, "ba-xy1").analysis.kind, AnalysisKind::BlandAltman(BlandAltmanSpec { xy_compare_x_vs_y: None, .. })));
}

#[test]
fn audit_7_paired_multiple_row_tests_return_bad_input() {
    let grp3 = grouped_rep_sheet(
        "grp3",
        "Grp3",
        &["R0", "R1", "R2", "R3"],
        &[
            ("Arm0", &[&[1.1, 1.7, 0.7], &[2.1, 2.7, 1.7], &[3.1, 3.7, 2.7], &[4.1, 4.7, 3.7]]),
            ("Arm1", &[&[7.2, 8.4, 6.4], &[8.2, 9.4, 7.4], &[9.2, 10.4, 8.4], &[10.2, 11.4, 9.4]]),
            ("Arm2", &[&[13.3, 15.1, 12.1], &[14.3, 16.1, 13.1], &[15.3, 17.1, 14.1], &[16.3, 18.1, 15.1]]),
        ],
    );
    let xy3 = xy_rep_sheet(
        "xy3",
        "Xy3",
        "X",
        &[1.0, 2.0, 3.0, 4.0],
        &[
            ("A", &[&[1.0, 2.0], &[2.0, 3.0], &[3.0, 4.0], &[4.0, 5.0]]),
            ("B", &[&[6.0, 7.0], &[7.0, 8.0], &[8.0, 9.0], &[9.0, 10.0]]),
            ("C", &[&[11.0, 12.0], &[12.0, 13.0], &[13.0, 14.0], &[14.0, 15.0]]),
        ],
    );
    let mv_cols: Vec<Vec<Cell>> = (0..3).map(|c| (0..4).map(|r| Cell::number((c * 4 + r + 1) as f64)).collect()).collect();
    let mv3 = mv_sheet("mv3", "Mv3", &[], &[("V0", None, &mv_cols[0]), ("V1", None, &mv_cols[1]), ("V2", None, &mv_cols[2])]);
    let audit_col = |id, cols| make_col_grid(id, cols, 4, |c, r| (c * 10 + r + 1) as f64 + 0.1 * (r as f64));
    let mut session = session_with("Audit #7 Paired Row Tests", vec![grp3, xy3, audit_col("col3", 3), audit_col("col4", 4), mv3]);

    assert_bad_inputs(
        &mut session,
        &[
            ("stats.run", json!({ "source_sheet_id": "grp3", "kind": "multiple_row_t_tests", "paired": true })),
            ("stats.run", json!({ "source_sheet_id": "grp3", "kind": "multiple_row_t_tests", "paired": true, "selected_data_sets": [0, 1, 2] })),
            ("stats.run", json!({ "source_sheet_id": "grp3", "kind": "multiple_row_t_tests", "paired": false, "selected_data_sets": [0, 1, 2] })),
            ("stats.run", json!({ "source_sheet_id": "xy3", "kind": "multiple_row_t_tests", "paired": true })),
            ("stats.run", json!({ "source_sheet_id": "col3", "kind": "multiple_row_t_tests", "paired": true })),
            ("stats.run", json!({ "source_sheet_id": "mv3", "kind": "multiple_row_t_tests", "paired": true })),
        ],
    );

    ok_cmd(
        &mut session,
        "stats.run",
        json!({ "sheet_id": "mr-ok", "source_sheet_id": "grp3", "kind": "multiple_row_t_tests", "paired": true, "selected_data_sets": [0, 1] }),
    );
    assert_eq!(rs(&session, "mr-ok").status, ResultStatus::UpToDate);
    run_wire_as_typed(
        &mut session,
        &[
            ("stats.run", json!({ "sheet_id": "mr-col", "source_sheet_id": "col4", "kind": "multiple_row_t_tests", "paired": true })),
            ("table.paste", json!({ "sheet_id": "col4", "start_row": 0, "start_col": 4, "text": "9\n10\n11\n12" })),
        ],
    );
    assert_bad_input(&mut session, "analysis.run", json!({ "sheet_id": "mr-col" }));
}

#[test]
fn audit_32_selected_data_sets_rejects_out_of_range_and_duplicates() {
    let mv_nl = mv_sheet(
        "mv-nl",
        "MV Nonlinear",
        &[],
        &[
            (
                "Arm",
                Some(VariableRole::Categorical),
                &[Cell::text("Vehicle"), Cell::text("Vehicle"), Cell::text("Vehicle"), Cell::text("Drug"), Cell::text("Drug"), Cell::text("Drug")],
            ),
            (
                "LogConc",
                None,
                &[Cell::number(-8.0), Cell::number(-7.0), Cell::number(-6.0), Cell::number(-8.0), Cell::number(-7.0), Cell::number(-6.0)],
            ),
            ("Resp", None, &[Cell::number(10.0), Cell::number(35.0), Cell::number(60.0), Cell::number(20.0), Cell::number(45.0), Cell::number(70.0)]),
        ],
    );
    let mut session =
        session_with("Audit #32", vec![make_col_grid("col2", 2, 5, |c, r| (c * 10 + r + 1) as f64 + 0.1 * (r as f64)), make_two_xy("xy2"), mv_nl]);
    for (cmd, src, kind) in [
        ("stats.run", "col2", "descriptive"),
        ("analysis.run", "col2", "one_way_anova"),
        ("fit.run", "xy2", "linear"),
        ("transform.run", "xy2", "normalize"),
    ] {
        assert_bad_inputs(
            &mut session,
            &[
                (cmd, json!({ "source_sheet_id": src, "kind": kind, "selected_data_sets": [0, 0] })),
                (cmd, json!({ "source_sheet_id": src, "kind": kind, "selected_data_sets": [0, 5] })),
            ],
        );
    }
    run_wire_as_typed(
        &mut session,
        &[
            ("stats.run", json!({ "sheet_id": "desc-1", "source_sheet_id": "col2", "kind": "descriptive" })),
            (
                "fit.run",
                json!({ "sheet_id": "nl-grp-ok", "source_sheet_id": "mv-nl", "kind": "straight_line", "mv_group_columns": [0], "mv_x_columns": [1], "mv_y_column": 2, "selected_data_sets": [1] }),
            ),
        ],
    );
    assert_bad_inputs(
        &mut session,
        &[
            ("analysis.updateParams", json!({ "sheet_id": "desc-1", "selected_data_sets": [1, 1] })),
            ("analysis.updateParams", json!({ "sheet_id": "desc-1", "selected_data_sets": [99] })),
            ("analysis.retargetData", json!({ "sheet_id": "desc-1", "source_sheet_id": "xy2", "selected_data_sets": [0, 0] })),
            ("analysis.retargetData", json!({ "sheet_id": "desc-1", "source_sheet_id": "xy2", "selected_data_sets": [4] })),
            (
                "fit.run",
                json!({ "source_sheet_id": "mv-nl", "kind": "straight_line", "mv_group_columns": [0], "mv_x_columns": [1], "mv_y_column": 2, "selected_data_sets": [2] }),
            ),
        ],
    );
}

#[test]
fn audit_58_transform_rejects_unknown_operation_and_anchors() {
    let mut session = session_with("Audit #58", vec![make_two_xy("xy2")]);
    assert_bad_inputs(
        &mut session,
        &[
            ("transform.run", json!({ "source_sheet_id": "xy2", "kind": "normalize", "hundred_anchor": "maximum" })),
            ("transform.run", json!({ "source_sheet_id": "xy2", "kind": "normalize", "zero_anchor": "bogus" })),
            ("transform.run", json!({ "source_sheet_id": "xy2", "kind": "remove_baseline", "operation": "exponentiate" })),
        ],
    );
    run_wire_as_typed(
        &mut session,
        &[
            (
                "transform.run",
                json!({ "sheet_id": "norm-ok", "source_sheet_id": "xy2", "kind": "normalize", "zero_anchor": "smallest", "hundred_anchor": "largest" }),
            ),
            (
                "transform.run",
                json!({ "sheet_id": "base-ok", "source_sheet_id": "xy2", "kind": "remove_baseline", "baseline_columns": [0], "operation": "pct_change" }),
            ),
            (
                "transform.run",
                json!({ "sheet_id": "base-ok2", "source_sheet_id": "xy2", "kind": "remove_baseline", "baseline_columns": [0], "operation": "pctchange" }),
            ),
            (
                "transform.run",
                json!({ "sheet_id": "base-add", "source_sheet_id": "xy2", "kind": "remove_baseline", "baseline_columns": [0], "operation": "add" }),
            ),
            (
                "transform.run",
                json!({ "sheet_id": "base-mul", "source_sheet_id": "xy2", "kind": "remove_baseline", "baseline_columns": [0], "operation": "multiply" }),
            ),
        ],
    );
    assert_bad_inputs(
        &mut session,
        &[
            ("analysis.updateParams", json!({ "sheet_id": "norm-ok", "zero_anchor": "minimum" })),
            ("analysis.updateParams", json!({ "sheet_id": "base-ok", "operation": "bogus_op" })),
        ],
    );
}

#[test]
fn audit_78_confidence_level_fraction_rejected_across_all_commands() {
    let mut session =
        session_with("Audit #78", vec![make_col_grid("col2", 2, 5, |c, r| (c * 10 + r + 1) as f64 + 0.1 * (r as f64)), make_single_xy("xy1")]);
    ok_cmd(&mut session, "stats.run", json!({ "sheet_id": "res-base", "source_sheet_id": "col2", "kind": "unpaired_t" }));
    for (cmd, payload) in [
        ("analysis.run", json!({ "source_sheet_id": "col2", "kind": "unpaired_t", "confidence_percent": 0.95 })),
        ("analysis.run", json!({ "source_sheet_id": "col2", "kind": "unpaired_t", "confidence_percent": 1.0 })),
        ("stats.run", json!({ "source_sheet_id": "col2", "kind": "descriptive", "confidence_percent": 0.99 })),
        ("fit.run", json!({ "source_sheet_id": "xy1", "kind": "linear", "confidence_percent": 0.95 })),
        ("transform.run", json!({ "source_sheet_id": "xy1", "kind": "math", "confidence_percent": 0.95 })),
        ("analysis.updateParams", json!({ "sheet_id": "res-base", "confidence_percent": 0.95 })),
        ("analysis.updateParams", json!({ "sheet_id": "res-base", "params": { "confidence_percent": 0.95 } })),
    ] {
        let err = assert_bad_input(&mut session, cmd, payload);
        let combined = format!("{} {}", err.message(), err.remediation.as_deref().unwrap_or_default());
        assert!(combined.contains("95") && combined.contains("percentage"), "missing remediation: {combined}");
    }
    assert_bad_input(
        &mut session,
        "analysis.run",
        json!({ "spec": { "id": "bad-conf-spec", "source_sheet_id": "col2", "selected_data_sets": [], "auto_title": "Unpaired t test", "custom_title": null, "confidence_level": 0.95, "p_value_format": "FourDecimal", "kind": { "DescriptiveStats": { "aggregation": "RowMeans", "custom_upper_percentile": null, "run_normality_battery": true, "hypothetical_value": null } } } }),
    );
}

#[test]
fn audit_79_rejects_unknown_and_inapplicable_keys_per_kind() {
    let mut session =
        session_with("Audit #79", vec![make_col_grid("col3", 3, 5, |c, r| (c * 10 + r + 1) as f64 + 0.1 * (r as f64)), make_single_xy("xy1")]);
    let bad_hook_rule = json!([{ "name": "ConstraintA", "scope": { "HookedConstant": { "InfoConstant": { "info_sheet_id": "info-1", "constant_name": "DoseRef" } } } }]);

    assert_bad_inputs(
        &mut session,
        &[
            ("stats.run", json!({ "source_sheet_id": "col3", "kind": "unpaired_t", "alpha": 0.01 })),
            ("stats.run", json!({ "source_sheet_id": "col3", "kind": "unpaired_t", "hypothetical": 5.0 })),
            ("stats.run", json!({ "source_sheet_id": "col3", "kind": "unpaired_t", "bogus_param": true })),
            ("stats.run", json!({ "source_sheet_id": "col3", "kind": "descriptive", "hypothetical_mean": 1.0 })),
            ("stats.run", json!({ "source_sheet_id": "col3", "kind": "one_way_anova", "geisser_greenhouse": true })),
            ("stats.run", json!({ "source_sheet_id": "col3", "kind": "one_way_anova", "multiplicity": "tukey", "control_column": 0 })),
            ("stats.run", json!({ "source_sheet_id": "col3", "kind": "grubbs", "q_percent": 1.0 })),
            ("stats.run", json!({ "source_sheet_id": "col3", "kind": "rout", "alpha": 0.05 })),
            ("fit.run", json!({ "source_sheet_id": "xy1", "kind": "linear", "equation_id": "4pl" })),
            ("fit.run", json!({ "source_sheet_id": "xy1", "kind": "linear", "alpha": 0.05 })),
            ("fit.run", json!({ "source_sheet_id": "xy1", "kind": "4pl", "q_percent": 2.0 })),
            ("fit.run", json!({ "source_sheet_id": "xy1", "kind": "4pl", "alternative_equation_id": "log_agonist_vs_response_3pl" })),
            ("transform.run", json!({ "source_sheet_id": "xy1", "kind": "normalize", "every_k_rows": 2 })),
            (
                "analysis.run",
                json!({ "source_sheet_id": "col3", "kind": { "DescriptiveStats": { "aggregation": "RowMeans", "custom_upper_percentile": null, "run_normality_battery": true, "hypothetical_value": null, "bogus": 1 } } }),
            ),
            ("analysis.run", json!({ "sheet_id": "nonexistent", "bogus": 1 })),
            ("fit.run", json!({ "source_sheet_id": "xy1", "kind": "linear", "parameter_rules": bad_hook_rule })),
            ("analysis.run", json!({ "source_sheet_id": "xy1", "kind": "linear", "parameter_rules": bad_hook_rule })),
        ],
    );

    run_wire_as_typed(
        &mut session,
        &[
            (
                "stats.run",
                json!({ "sheet_id": "rm-ok", "source_sheet_id": "col3", "kind": "rm_one_way_anova", "multiplicity": "tukey", "geisser_greenhouse": false }),
            ),
            (
                "stats.run",
                json!({ "sheet_id": "dun-ok", "source_sheet_id": "col3", "kind": "one_way_anova", "multiplicity": "dunnett", "control_column": 0 }),
            ),
            ("fit.run", json!({ "sheet_id": "lin-hook", "source_sheet_id": "xy1", "kind": "linear" })),
            ("analysis.updateParams", json!({ "sheet_id": "lin-hook", "parameter_rules": bad_hook_rule })),
        ],
    );
    assert_bad_inputs(
        &mut session,
        &[
            ("analysis.updateParams", json!({ "sheet_id": "rm-ok", "bogus": 1 })),
            ("analysis.updateParams", json!({ "sheet_id": "rm-ok", "params": { "bogus": 1 } })),
            ("analysis.updateParams", json!({ "sheet_id": "rm-ok", "control_column": 0 })),
            ("analysis.updateParams", json!({ "sheet_id": "lin-hook", "parameter_rules": "invalid" })),
            ("analysis.updateParams", json!({ "sheet_id": "lin-hook", "params": { "parameter_rules": bad_hook_rule } })),
        ],
    );
}

#[test]
fn audit_113_multiple_imputation_m_and_iters_bounds() {
    let v0: Vec<Cell> = (0..8).map(|r| Cell::number((r + 1) as f64)).collect();
    let v1: Vec<Cell> = (0..8).map(|r| if r == 2 { Cell::empty() } else { Cell::number((r * 2 + 1) as f64) }).collect();
    let v2: Vec<Cell> = (0..8).map(|r| Cell::number((r * 3 + 2) as f64)).collect();
    let mut session = session_with("Audit #113", vec![mv_sheet("mv-mi", "MV MI", &[], &[("A", None, &v0), ("B", None, &v1), ("C", None, &v2)])]);

    for bad_m in [0_usize, 1, 51] {
        assert_bad_input(&mut session, "stats.run", json!({ "source_sheet_id": "mv-mi", "kind": "mice", "imputations_m": bad_m }));
    }
    for bad_iters in [0_usize, 101] {
        assert_bad_input(&mut session, "stats.run", json!({ "source_sheet_id": "mv-mi", "kind": "mice", "max_iters": bad_iters }));
    }
    ok_cmd(&mut session, "stats.run", json!({ "sheet_id": "mi-ok", "source_sheet_id": "mv-mi", "kind": "mice", "imputations_m": 2, "max_iters": 1 }));
    assert_bad_inputs(
        &mut session,
        &[
            ("analysis.updateParams", json!({ "sheet_id": "mi-ok", "imputations_m": 1 })),
            ("analysis.updateParams", json!({ "sheet_id": "mi-ok", "max_iters": 101 })),
        ],
    );
    ok_cmd(&mut session, "analysis.updateParams", json!({ "sheet_id": "mi-ok", "imputations_m": 50, "max_iters": 100 }));
}

// ---------------------------------------------------------------------------
// Power isolation, presummarized pooling, Cox, PartsOfWhole, & shorthand types
// ---------------------------------------------------------------------------

#[test]
fn audit_99_standalone_power_analysis_ignores_source_info_sheet() {
    let mut doc = ProjectDocument::new("Audit 99").unwrap();
    let mut info1 = InfoSheet::new_preseeded("info-1", "Study Info").unwrap();
    info1.set_constant("Alpha", curvebook_doc::ConstantValue::Number(0.01), None).unwrap();
    doc.add_info_sheet(info1).unwrap();
    let mut d = col_sheet("col-1", "Data", &[("A", &[1.0, 2.0])]);
    d.info_sheet_id = Some(SheetId::new("info-1"));
    doc.add_data_sheet(d).unwrap();

    let mut session = Session::from_document(doc);
    run_wire_as_typed(
        &mut session,
        &[
            (
                "stats.run",
                json!({ "sheet_id": "pow-standalone", "source_sheet_id": "col-1", "kind": "power_analysis", "family": "unpaired_t", "alpha": 0.05, "target_power": 0.8, "effect_size": 0.5 }),
            ),
            (
                "stats.run",
                json!({ "sheet_id": "pow-linked", "source_sheet_id": "col-1", "kind": "power_analysis", "info_sheet_id": "info-1", "family": "unpaired_t", "alpha": 0.05, "target_power": 0.8, "effect_size": 0.5 }),
            ),
            ("project.recalculate", json!({})),
        ],
    );
    assert!((rs(&session, "pow-standalone").lookup_scalar("NPerGroup", None).unwrap() - 64.0).abs() < 1.0);
    assert!((rs(&session, "pow-linked").lookup_scalar("NPerGroup", None).unwrap() - 96.0).abs() < 1.0);
}

#[test]
fn fa_x2_05_column_presummarized_pooling_and_validation_parity_across_doc_stats_chart() {
    let mut col_pre = ColumnTable::new_with_subcolumns(ColumnDesignHint::PrecomputedError, SubcolumnMode::MeanSdN, 3, 2).unwrap();
    for (c, (t, rows)) in
        [("G1", [[10.0, 0.0, 1.0], [14.0, 0.0, 1.0]]), ("G2", [[20.0, 2.0, 3.0], [26.0, 4.0, 5.0]]), ("G3", [[30.0, 1.0, 2.0], [32.0, 3.0, 2.0]])]
            .into_iter()
            .enumerate()
    {
        col_pre.data_sets[c].title = t.into();
        col_pre.data_sets[c].cells = rows.into_iter().map(|r| r.into_iter().map(Cell::number).collect()).collect();
    }
    let ds_pre = DataSheet::new("col-pre", "PrePool", TableArchetype::Column(col_pre.clone())).unwrap();
    let pool = |c: usize| {
        let pts = vec![col_pre.summarized_point(0, c).unwrap().unwrap(), col_pre.summarized_point(1, c).unwrap().unwrap()];
        summarize_pre_summarized_points(&col_pre.data_sets[c].title, &pts, ConfidenceLevel::DEFAULT_95).unwrap()
    };
    let (p0, p1, p2) = (pool(0), pool(1), pool(2));
    approx_eq(p0.total_n, 2.0, 1e-12, "N");
    approx_eq(p0.mean, 12.0, 1e-12, "mean");
    approx_eq(p0.sd.unwrap(), 8.0_f64.sqrt(), 1e-12, "sd");
    approx_eq(p0.sem.unwrap(), 2.0, 1e-12, "sem");

    let ord_spec = OneWayAnovaSpec { method: OneWayMethod::OrdinaryAnova, ..Default::default() };
    let ow_ord = execute_stats_analysis(&ds_pre, &AnalysisSpec::new("ow-ord", "col-pre", AnalysisKind::OneWayAnova(ord_spec)).unwrap()).unwrap();
    let w_spec = OneWayAnovaSpec { method: OneWayMethod::BrownForsytheAndWelch, ..Default::default() };
    let ow_welch = execute_stats_analysis(&ds_pre, &AnalysisSpec::new("ow-welch", "col-pre", AnalysisKind::OneWayAnova(w_spec)).unwrap()).unwrap();
    assert_eq!((&ow_ord.status, &ow_welch.status), (&ResultStatus::UpToDate, &ResultStatus::UpToDate));
    let ms_w =
        ((p0.total_n - 1.0) * p0.sd.unwrap().powi(2) + (p1.total_n - 1.0) * p1.sd.unwrap().powi(2) + (p2.total_n - 1.0) * p2.sd.unwrap().powi(2))
            / 11.0;
    approx_eq(ow_ord.lookup_scalar("MS residual", None).unwrap(), ms_w, 1e-9, "MS residual");
    assert!(ow_welch.lookup_scalar("Welch W", None).unwrap().is_finite());

    let mut col_pre_1 = ColumnTable::new_with_subcolumns(ColumnDesignHint::PrecomputedError, SubcolumnMode::MeanSdN, 1, 2).unwrap();
    col_pre_1.data_sets[0].title = "A".into();
    col_pre_1.data_sets[0].cells =
        vec![vec![Cell::number(10.0), Cell::number(0.0), Cell::number(1.0)], vec![Cell::number(14.0), Cell::number(0.0), Cell::number(1.0)]].into();
    let ds_p1 = DataSheet::new("c-p1", "SameTitle", TableArchetype::Column(col_pre_1)).unwrap();
    let ds_r1 = col_sheet("c-r1", "SameTitle", &[("A", &[10.0, 14.0])]);

    let bar_top_y = |scene: &ChartScene| {
        scene
            .primitives
            .iter()
            .filter_map(|p| match p {
                ScenePrimitive::Path { path, fill: Some(_), .. } => path
                    .commands
                    .iter()
                    .filter_map(|c| match c {
                        PathCmd::MoveTo(pt) | PathCmd::LineTo(pt) => Some(pt.y),
                        _ => None,
                    })
                    .reduce(f64::min),
                _ => None,
            })
            .reduce(f64::min)
            .unwrap()
    };
    let render_bar = |sheet: &DataSheet| {
        let mut doc = ProjectDocument::new("Chart").unwrap();
        doc.add_data_sheet(sheet.clone()).unwrap();
        let mut g = GraphSheet::new_uninitialized_for_data("g", sheet).unwrap();
        g.initialized = true;
        g.spec.y_axis.segments[0].min = Some(-20.0);
        g.spec.y_axis.segments[0].max = Some(50.0);
        g.spec.series[0].gdo = GraphicalDataObject::BarWithReplicates {
            summary: SummaryMeasure::Mean,
            fill_color: g.spec.palette.color_at(0),
            border_color: g.spec.palette.color_at(0),
            border_width_pt: 0.75,
            replicate_overlay: None,
        };
        g.spec.series[0].y_error_bars = Some(ErrorBarSpec {
            metric: ErrorBarMetric::ConfidenceInterval95,
            direction: ErrorBarDirection::Both,
            dash_style: curvebook_palette::LineDashStyle::Solid,
            stroke_width_pt: 1.0,
            cap_width_pt: 4.0,
            color: None,
        });
        compile_graph(&g, &doc).unwrap()
    };
    let (scene_p, scene_r) = (render_bar(&ds_p1), render_bar(&ds_r1));
    assert!(scene_p.warnings.is_empty() && scene_p.primitives == scene_r.primitives);
    approx_eq(bar_top_y(&scene_p), bar_top_y(&scene_r), 1e-6, "bar height");

    let mut col_bad = ColumnTable::new_with_subcolumns(ColumnDesignHint::PrecomputedError, SubcolumnMode::MeanCvN, 2, 1).unwrap();
    col_bad.data_sets[0].cells[0] = vec![Cell::number(0.0), Cell::number(5.0), Cell::number(3.0)];
    col_bad.data_sets[1].cells[0] = vec![Cell::number(10.0), Cell::number(5.0), Cell::number(3.0)];
    assert!(matches!(col_bad.summarized_point(0, 0), Err(SummaryPointError::MissingSpread)));
    let ds_bad = DataSheet::new("c-bad", "BadCV", TableArchetype::Column(col_bad)).unwrap();
    assert!(
        execute_stats_analysis(&ds_bad, &AnalysisSpec::new("ow-bad", "c-bad", AnalysisKind::OneWayAnova(OneWayAnovaSpec::default())).unwrap())
            .is_err()
    );
    let mut doc_bad = ProjectDocument::new("BadChart").unwrap();
    doc_bad.add_data_sheet(ds_bad.clone()).unwrap();
    let mut gs_bad = GraphSheet::new_uninitialized_for_data("g-bad", &ds_bad).unwrap();
    gs_bad.initialized = true;
    assert!(compile_graph(&gs_bad, &doc_bad).unwrap().warnings.iter().any(|w| w.code == "invalid_pre_summarized_point"));
}

#[test]
fn r2_s07_04_stats_run_and_update_params_forward_cox_ties_ref_levels_and_inner_variants() {
    let mv_cox = mv_sheet(
        "mv-cox",
        "CoxMV",
        &[],
        &[
            ("Time", None, &[Cell::number(4.0), Cell::number(6.0), Cell::number(8.0), Cell::number(5.0), Cell::number(10.0), Cell::number(12.0)]),
            ("Status", None, &[Cell::number(1.0), Cell::number(1.0), Cell::number(0.0), Cell::number(1.0), Cell::number(1.0), Cell::number(0.0)]),
            (
                "Arm",
                Some(VariableRole::Categorical),
                &[
                    Cell::text("Control"),
                    Cell::text("Control"),
                    Cell::text("Control"),
                    Cell::text("Treated"),
                    Cell::text("Treated"),
                    Cell::text("Treated"),
                ],
            ),
        ],
    );
    let mut session = session_with(
        "Cox UpdateParams",
        vec![mv_cox, xy_sheet("xy-1", "XY", "X", &[1.0, 2.0, 3.0, 4.0, 5.0], &[("Y", &[2.5, 5.0, 7.5, 10.0, 12.5])])],
    );
    ok_cmd(
        &mut session,
        "stats.run",
        json!({ "source_sheet_id": "mv-cox", "sheet_id": "res-cox", "kind": "cox_ph", "time_column": 0, "status_column": 1, "predictor_columns": [2], "reference_levels": [[2, "Control"]], "tie_method": "Breslow" }),
    );
    let check_cox = |s: &Session, exp_tie: CoxTieMethod, exp_ref: &str, foot: &str| {
        let r = rs(s, "res-cox");
        assert!(
            matches!(&r.analysis.kind, AnalysisKind::Survival(SurvivalAnalysisSpec::CoxProportionalHazards { tie_method, reference_levels, .. }) if *tie_method == exp_tie && reference_levels == &vec![(2_usize, exp_ref.to_owned())])
        );
        assert!(r.tabs.iter().any(|t| t.footnotes.iter().any(|f| f.contains(foot))));
    };
    check_cox(&session, CoxTieMethod::Breslow, "Control", "Breslow");
    ok_cmd(&mut session, "analysis.updateParams", json!({ "sheet_id": "res-cox", "tie_method": "Efron", "reference_levels": [[2, "Treated"]] }));
    check_cox(&session, CoxTieMethod::Efron, "Treated", "Efron");
    ok_cmd(&mut session, "analysis.updateParams", json!({ "sheet_id": "res-cox", "tie_method": "Exact" }));
    check_cox(&session, CoxTieMethod::Exact, "Treated", "Exact");

    ok_cmd(&mut session, "stats.run", json!({ "source_sheet_id": "xy-1", "sheet_id": "res-out", "kind": "outliers" }));
    let before_out = rs(&session, "res-out").analysis.clone();
    assert_bad_input(&mut session, "analysis.updateParams", json!({ "sheet_id": "res-out", "fdr_q_percent": "bad" }));
    assert_eq!(rs(&session, "res-out").analysis, before_out);
    ok_cmd(&mut session, "analysis.updateParams", json!({ "sheet_id": "res-out", "fdr_q_percent": 5.0 }));
    assert!(
        matches!(rs(&session, "res-out").analysis.kind, AnalysisKind::OutlierDetection(OutlierSpec::Rout { fdr_q_percent }) if (fdr_q_percent - 5.0).abs() < 1e-12)
    );
}

#[test]
fn r2_s07_07_parts_of_whole_rejects_kappa_in_runtime_execution() {
    let mut session = session_with("PowKappa", vec![pow_sheet("pow-k", "Parts", &[], &[10.0, 20.0, 30.0])]);
    assert_err_cases(
        &mut session,
        &[
            ("stats.run", json!({ "source_sheet_id": "pow-k", "sheet_id": "res-cohen_kappa", "kind": "cohen_kappa" }), ErrorCode::Conflict),
            ("stats.run", json!({ "source_sheet_id": "pow-k", "sheet_id": "res-fleiss_kappa", "kind": "fleiss_kappa" }), ErrorCode::Conflict),
        ],
    );
}

#[test]
fn r2_s07_10_power_analysis_runtime_dag_info_hooks_and_methods_report() {
    let mut doc = ProjectDocument::new("PowerIntegration").unwrap();
    doc.add_data_sheet(seed_two_group_col("src-p")).unwrap();
    doc.add_info_sheet(InfoSheet::new_preseeded(SheetId::new("info-p"), "Power Info").unwrap()).unwrap();
    let mut session = Session::from_document(doc);

    let p_spec = PowerAnalysisSpec {
        family: PowerTestFamily::TwoSampleUnpairedT,
        solve_target: PowerSolveTarget::SampleSize,
        tail_mode: PowerTailMode::TwoSided,
        alpha: 0.05,
        target_power: Some(0.80),
        effect: PowerEffectSpec::Standardized(0.5),
        info_sheet_id: Some(SheetId::new("info-p")),
        ..Default::default()
    };
    run_wire_as_typed(
        &mut session,
        &[
            ("info.setConstant", json!({ "sheet_id": "info-p", "name": "Alpha", "value": 0.05, "kind": "number" })),
            ("info.setConstant", json!({ "sheet_id": "info-p", "name": "Effect Size", "value": 0.5, "kind": "number" })),
            ("analysis.run", json!({ "source_sheet_id": "src-p", "sheet_id": "res-pwr", "kind": { "PowerAnalysis": p_spec } })),
        ],
    );
    assert!(rs(&session, "res-pwr").analyzable_data.as_ref().map_or(0, |d| d.archetype.row_count()) >= 41);
    let n_at_05 = scalar(&session, "res-pwr", "NPerGroup");
    assert!((n_at_05 - 64.0).abs() < 1e-9);

    ok_cmd(&mut session, "info.setConstant", json!({ "sheet_id": "info-p", "name": "Alpha", "value": 0.01, "kind": "number" }));
    assert!(scalar(&session, "res-pwr", "NPerGroup") > n_at_05);
    ok_cmd(
        &mut session,
        "analysis.run",
        json!({ "source_sheet_id": "src-p", "sheet_id": "res-pwr-short", "kind": "power_analysis", "effect_size": 0.8, "alpha": 0.05 }),
    );
    let report = generate_methods_report(session.document(), &SheetId::new("res-pwr"), ReportFormat::PlainText).unwrap();
    assert!(report.contains("Unpaired t test") && report.contains("required sample size"));

    let dir = TempDir::new("power-archive");
    let archive_path = dir.child("power.curvebook");
    curvebook_format::save_project_file(&archive_path, session.document()).unwrap();
    let rs_reloaded = curvebook_format::open_project_file(&archive_path).unwrap().result_sheet(&SheetId::new("res-pwr")).unwrap().clone();
    assert!(
        matches!(rs_reloaded.analysis.kind, AnalysisKind::PowerAnalysis(_))
            && rs_reloaded.analyzable_data.as_ref().map_or(0, |d| d.archetype.row_count()) >= 41
    );
}

#[test]
fn rv88_shorthand_analysis_params_reject_wrong_json_types() {
    let mut session = session_with(
        "RV88",
        vec![
            col_sheet("d-col", "Col", &[("A", &[10.0, 11.0, 10.5, 11.2, 10.8, 99.0])]),
            xy_sheet("d-xy", "XY", "X", &[1.0, 2.0, 3.0, 4.0, 5.0, 6.0], &[("Y", &[2.0, 4.0, 6.0, 8.0, 10.0, 50.0])]),
        ],
    );
    assert_bad_inputs(
        &mut session,
        &[
            ("stats.run", json!({ "source_sheet_id": "d-col", "kind": "grubbs", "alpha": "0.01" })),
            ("stats.run", json!({ "source_sheet_id": "d-col", "kind": "grubbs", "iterative": "true" })),
            ("stats.run", json!({ "source_sheet_id": "d-col", "kind": "rout", "q_percent": "5" })),
            ("stats.run", json!({ "source_sheet_id": "d-col", "kind": "one_sample_t", "hypothetical": "10" })),
            ("stats.run", json!({ "source_sheet_id": "d-col", "kind": "power", "alpha": "0.05", "target_power": 0.8, "effect_size": 0.5 })),
            ("transform.run", json!({ "source_sheet_id": "d-xy", "kind": "prune_rows", "every_k_rows": "2" })),
            ("transform.run", json!({ "source_sheet_id": "d-xy", "kind": "prune_rows", "average_window": "yes" })),
            ("transform.run", json!({ "source_sheet_id": "d-xy", "kind": "simulate", "x_min": "-9" })),
        ],
    );
    ok_cmd(&mut session, "stats.run", json!({ "sheet_id": "g-ok", "source_sheet_id": "d-col", "kind": "grubbs", "alpha": 0.01 }));
    assert!(
        matches!(rs(&session, "g-ok").analysis.kind, AnalysisKind::OutlierDetection(OutlierSpec::Grubbs { alpha, .. }) if (alpha - 0.01).abs() < 1e-12)
    );
    assert_bad_input(&mut session, "analysis.updateParams", json!({ "sheet_id": "g-ok", "params": { "alpha": "0.05" } }));
}

#[test]
fn raw_spec_validates_tost_bayes_factor_and_bootstrap_constraints() {
    let mut sum_tbl = curvebook_doc::ColumnTable::new(curvebook_doc::ColumnDesignHint::default(), 2, 1).unwrap();
    sum_tbl.subcolumn_mode = curvebook_doc::SubcolumnMode::MeanSdN;
    sum_tbl.data_sets[0].cells[0] = vec![curvebook_doc::Cell::number(10.0), curvebook_doc::Cell::number(1.0), curvebook_doc::Cell::number(8.0)];
    sum_tbl.data_sets[1].cells[0] = vec![curvebook_doc::Cell::number(12.0), curvebook_doc::Cell::number(1.2), curvebook_doc::Cell::number(8.0)];
    let sum_sheet = curvebook_doc::DataSheet::new("d-sum", "Summary", curvebook_doc::TableArchetype::Column(sum_tbl)).unwrap();

    let mut session = session_with(
        "RawSpecValidation",
        vec![col_sheet("d-raw", "Raw", &[("A", &[1.0, 2.0, 3.0, 4.0, 5.0]), ("B", &[2.0, 3.5, 4.5, 5.5, 6.5])]), sum_sheet],
    );

    let run_raw = |s: &mut Session, src: &str, kind: AnalysisKind| s.execute("analysis.run", json!({ "source_sheet_id": src, "kind": kind }));

    // WelchT + bayes_factor rejected on raw spec path
    assert!(
        run_raw(
            &mut session,
            "d-raw",
            AnalysisKind::TwoGroupComparison(TwoGroupSpec {
                method: TwoGroupMethod::WelchT,
                bayes_factor: Some(curvebook_doc::BayesFactorSpec::default()),
                ..Default::default()
            })
        )
        .is_err()
    );

    // Unordered equivalence bounds rejected on raw spec path
    assert!(
        run_raw(
            &mut session,
            "d-raw",
            AnalysisKind::TwoGroupComparison(TwoGroupSpec {
                method: TwoGroupMethod::UnpairedT,
                equivalence: Some(curvebook_doc::EquivalenceSpec { lower: 2.0, upper: -2.0, unit: curvebook_doc::EquivalenceBoundsUnit::Raw }),
                ..Default::default()
            })
        )
        .is_err()
    );

    // Non-positive prior scale r rejected on raw spec path
    assert!(
        run_raw(
            &mut session,
            "d-raw",
            AnalysisKind::TwoGroupComparison(TwoGroupSpec {
                method: TwoGroupMethod::UnpairedT,
                bayes_factor: Some(curvebook_doc::BayesFactorSpec { prior_scale_r: -0.5 }),
                ..Default::default()
            })
        )
        .is_err()
    );

    // One-sample bootstrap_ci rejected on raw spec path
    assert!(
        run_raw(
            &mut session,
            "d-raw",
            AnalysisKind::TwoGroupComparison(TwoGroupSpec {
                method: TwoGroupMethod::OneSampleT { hypothetical: 0.0 },
                bootstrap_ci: Some(curvebook_doc::BootstrapCiSpec::default()),
                ..Default::default()
            })
        )
        .is_err()
    );

    // Pre-summarized bootstrap_ci rejected for both TwoGroup and DescriptiveStats
    assert!(
        run_raw(
            &mut session,
            "d-sum",
            AnalysisKind::TwoGroupComparison(TwoGroupSpec {
                method: TwoGroupMethod::UnpairedT,
                bootstrap_ci: Some(curvebook_doc::BootstrapCiSpec::default()),
                ..Default::default()
            })
        )
        .is_err()
    );
    assert!(
        run_raw(
            &mut session,
            "d-sum",
            AnalysisKind::DescriptiveStats(curvebook_doc::DescriptiveSpec {
                bootstrap_ci: Some(curvebook_doc::BootstrapCiSpec::default()),
                ..Default::default()
            })
        )
        .is_err()
    );

    // Seed exceeding 2^53 - 1 rejected on raw spec path
    assert!(
        run_raw(
            &mut session,
            "d-raw",
            AnalysisKind::TwoGroupComparison(TwoGroupSpec {
                method: TwoGroupMethod::UnpairedT,
                bootstrap_ci: Some(curvebook_doc::BootstrapCiSpec { seed: curvebook_doc::BootstrapCiSpec::MAX_SEED + 1, ..Default::default() }),
                ..Default::default()
            })
        )
        .is_err()
    );
}

#[test]
fn analysis_update_params_clears_nullable_tost_bootstrap_and_bayes_factor_options() {
    let mut doc = ProjectDocument::new("Null Clear").unwrap();
    let mut raw = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 6).unwrap();
    for (r, (a, b)) in [(10.0, 11.2), (10.5, 11.5), (9.8, 10.9), (10.3, 11.8), (10.1, 11.1), (9.9, 11.4)].into_iter().enumerate() {
        raw.data_sets[0].cells[r][0] = Cell::number(a);
        raw.data_sets[1].cells[r][0] = Cell::number(b);
    }
    doc.add_data_sheet(DataSheet::new("d-raw", "Raw", TableArchetype::Column(raw)).unwrap()).unwrap();
    let mut session = Session::from_document(doc);

    // 1. TwoGroupComparison: enable TOST, Bootstrap CI, and Bayes Factor, then clear each via null / false.
    let tg_kind = serde_json::to_value(AnalysisKind::TwoGroupComparison(TwoGroupSpec {
        method: TwoGroupMethod::UnpairedT,
        equivalence: Some(curvebook_doc::EquivalenceSpec { lower: -2.0, upper: 2.0, unit: curvebook_doc::EquivalenceBoundsUnit::Raw }),
        bootstrap_ci: Some(curvebook_doc::BootstrapCiSpec::default()),
        bayes_factor: Some(curvebook_doc::BayesFactorSpec::default()),
        ..Default::default()
    }))
    .unwrap();
    session.execute("analysis.run", json!({ "source_sheet_id": "d-raw", "sheet_id": "r-tg", "kind": tg_kind })).unwrap();
    session
        .execute(
            "analysis.updateParams",
            json!({
                "sheet_id": "r-tg",
                "equivalence": null,
                "bootstrap_ci": null,
                "bayes_factor": null,
            }),
        )
        .unwrap();
    let tg_rs = session.document().result_sheet(&SheetId::new("r-tg")).unwrap();
    match &tg_rs.analysis.kind {
        AnalysisKind::TwoGroupComparison(spec) => {
            assert!(spec.equivalence.is_none(), "equivalence: null must clear TOST");
            assert!(spec.bootstrap_ci.is_none(), "bootstrap_ci: null must clear Bootstrap CI");
            assert!(spec.bayes_factor.is_none(), "bayes_factor: null must clear Bayes factor");
        }
        other => panic!("expected TwoGroupComparison, got {other:?}"),
    }

    // Re-enable Bayes factor and clear it via boolean false shorthand.
    session.execute("analysis.updateParams", json!({ "sheet_id": "r-tg", "bayes_factor": true })).unwrap();
    assert!(matches!(
        session.document().result_sheet(&SheetId::new("r-tg")).unwrap().analysis.kind,
        AnalysisKind::TwoGroupComparison(ref spec) if spec.bayes_factor.is_some()
    ));
    session.execute("analysis.updateParams", json!({ "sheet_id": "r-tg", "bayes_factor": false })).unwrap();
    assert!(matches!(
        session.document().result_sheet(&SheetId::new("r-tg")).unwrap().analysis.kind,
        AnalysisKind::TwoGroupComparison(ref spec) if spec.bayes_factor.is_none()
    ));

    // 2. DescriptiveStats: enable Bootstrap CI, then clear via bootstrap_ci: null.
    let desc_kind = serde_json::to_value(AnalysisKind::DescriptiveStats(curvebook_doc::DescriptiveSpec {
        bootstrap_ci: Some(curvebook_doc::BootstrapCiSpec::default()),
        ..Default::default()
    }))
    .unwrap();
    session.execute("analysis.run", json!({ "source_sheet_id": "d-raw", "sheet_id": "r-desc", "kind": desc_kind })).unwrap();
    session.execute("analysis.updateParams", json!({ "sheet_id": "r-desc", "bootstrap_ci": null })).unwrap();
    assert!(matches!(
        session.document().result_sheet(&SheetId::new("r-desc")).unwrap().analysis.kind,
        AnalysisKind::DescriptiveStats(ref spec) if spec.bootstrap_ci.is_none()
    ));
}

#[test]
fn cb036_analysis_run_overwrite_rejects_imported_snapshot_without_mutation() {
    let mut doc = ProjectDocument::new("CB-036").unwrap();
    doc.add_data_sheet(seed_two_group_col("col2")).unwrap();

    let mut snap_spec = AnalysisSpec::new(
        "res-imp",
        "col2",
        AnalysisKind::ImportedSnapshot(curvebook_doc::ImportedSnapshotSpec { original_kind_label: String::from("Imported Fit") }),
    )
    .unwrap();
    snap_spec.custom_title = Some(String::from("Imported Label"));
    let mut snap = curvebook_doc::ResultSheet::new_imported(snap_spec, "prism", "Imported Fit", "snapshot").unwrap();
    snap.tabs.push(curvebook_doc::ResultTab {
        id: String::from("cached"),
        title: String::from("Cached"),
        kind: ResultTabKind::MainSummary,
        column_headers: vec![String::from("Metric"), String::from("Val")],
        row_labels: vec![String::from("Row 1")],
        rows: vec![vec![ResultCell::Text(String::from("EC50")), ResultCell::Number { value: 42.5, prefix: None, units: None }]],
        footnotes: Vec::new(),
    });
    doc.add_result_sheet(snap).unwrap();

    let mut session = Session::from_document(doc);
    let err = session
        .execute(
            "analysis.run",
            json!({
                "sheet_id": "res-imp",
                "source_sheet_id": "col2",
                "kind": "descriptive_stats",
                "title": "Mutated Title",
                "overwrite": true,
            }),
        )
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::Conflict);

    let preserved = rs(&session, "res-imp");
    assert!(preserved.is_imported());
    assert!(matches!(preserved.analysis.kind, AnalysisKind::ImportedSnapshot(_)));
    assert_eq!(preserved.analysis.effective_title(), "Imported Label");
    assert_eq!(preserved.tabs[0].rows[0][1], ResultCell::Number { value: 42.5, prefix: None, units: None });
}

#[test]
fn cb041_project_wide_analysis_run_honors_allow_failed() {
    let mut doc = ProjectDocument::new("CB-041").unwrap();
    doc.add_data_sheet(seed_two_group_col("col-ok")).unwrap();
    doc.add_data_sheet(col_sheet("col-empty", "Empty", &[("A", &[]), ("B", &[])])).unwrap();

    let ok_spec = AnalysisSpec::new("res-ok", "col-ok", AnalysisKind::DescriptiveStats(Default::default())).unwrap();
    let fail_spec = AnalysisSpec::new("res-fail", "col-empty", AnalysisKind::OneWayAnova(Default::default())).unwrap();
    doc.add_result_sheet(curvebook_doc::ResultSheet::new(ok_spec).unwrap()).unwrap();
    doc.add_result_sheet(curvebook_doc::ResultSheet::new(fail_spec).unwrap()).unwrap();

    let mut session = Session::from_document(doc);

    // Default allow_failed = false must return typed InsufficientData error (CB-104) with failed sheet details.
    let err = session.execute("analysis.run", json!({})).unwrap_err();
    assert_eq!(err.code, ErrorCode::InsufficientData);
    let details = err.details.expect("CB-041 error must carry failed sheet details");
    assert_eq!(details["failed_count"], json!(1));
    assert_eq!(details["failed_result_sheets"][0]["sheet_id"], json!("res-fail"));
    assert!(details["failed_result_sheets"][0]["message"].as_str().is_some_and(|m| !m.is_empty()));

    // allow_failed = true succeeds and reports failed sheet IDs and reasons in payload + warnings.
    let out = session.execute("analysis.run", json!({ "allow_failed": true })).unwrap();
    assert_eq!(out.payload["failed_count"], json!(1));
    assert_eq!(out.payload["failed_result_sheets"][0]["sheet_id"], json!("res-fail"));
    assert!(out.payload["failed_result_sheets"][0]["message"].as_str().is_some_and(|m| !m.is_empty()));
    assert!(out.warnings.iter().any(|w| w.contains("res-fail")));
    assert_eq!(rs(&session, "res-ok").status, ResultStatus::UpToDate);
    assert!(matches!(rs(&session, "res-fail").status, ResultStatus::Failed { .. }));
}

#[test]
fn cb054_result_summary_payload_preserves_multi_dataset_scalars() {
    let mut doc = ProjectDocument::new("CB-054").unwrap();
    doc.add_data_sheet(col_sheet("two", "Two", &[("Ctrl", &[9.0, 10.0, 11.0]), ("Drug", &[19.0, 20.0, 21.0])])).unwrap();
    let mut session = Session::from_document(doc);

    let out = session.execute("stats.run", json!({ "sheet_id": "res-desc2", "source_sheet_id": "two", "kind": "descriptive_stats" })).unwrap();
    let res = rs(&session, "res-desc2");

    // Backwards-compatible scalars map stays intact.
    assert!(out.payload["scalars"]["Mean"]["value"].is_number());
    assert_eq!(out.payload["scalars_count"], json!(res.scalars.len()));

    // Lossless dataset-qualified collections preserve every dataset's Mean with zero silent overwrite.
    let entries = out.payload["scalar_entries"].as_array().expect("scalar_entries array");
    assert_eq!(entries.len(), res.scalars.len());
    assert_approx_eq(out.payload["scalars_by_dataset"]["0"]["Mean"]["value"].as_f64().unwrap(), 10.0, 1e-12, 1e-12, "dataset 0 Mean");
    assert_approx_eq(out.payload["scalars_by_dataset"]["1"]["Mean"]["value"].as_f64().unwrap(), 20.0, 1e-12, 1e-12, "dataset 1 Mean");
    assert!(entries.iter().any(|e| e["key"] == "Mean" && e["data_set_index"] == 0));
    assert!(entries.iter().any(|e| e["key"] == "Mean" && e["data_set_index"] == 1));
}

#[test]
fn cb058_mv_two_group_defaults_and_explicit_count_validation() {
    let mv3 = mv_sheet(
        "mv3",
        "MV 3 Numeric",
        &[],
        &[
            (
                "A",
                Some(VariableRole::Continuous),
                &[Cell::number(10.0), Cell::number(11.0), Cell::number(9.5), Cell::number(10.5), Cell::number(10.0)],
            ),
            (
                "B",
                Some(VariableRole::Continuous),
                &[Cell::number(14.0), Cell::number(15.0), Cell::number(13.5), Cell::number(14.5), Cell::number(14.0)],
            ),
            (
                "C",
                Some(VariableRole::Continuous),
                &[Cell::number(20.0), Cell::number(21.0), Cell::number(19.5), Cell::number(20.5), Cell::number(20.0)],
            ),
        ],
    );
    let mut session = session_with("CB-058", vec![mv3]);

    // Omitted selection picks 1 column for one-sample and 2 columns for two-group.
    ok_cmd(&mut session, "stats.run", json!({ "sheet_id": "mv-1s", "source_sheet_id": "mv3", "kind": "one_sample_t", "hypothetical": 10.0 }));
    assert_eq!(rs(&session, "mv-1s").status, ResultStatus::UpToDate);
    assert_eq!(rs(&session, "mv-1s").analysis.selected_data_sets, vec![0]);

    ok_cmd(&mut session, "stats.run", json!({ "sheet_id": "mv-2g", "source_sheet_id": "mv3", "kind": "unpaired_t" }));
    assert_eq!(rs(&session, "mv-2g").status, ResultStatus::UpToDate);
    assert_eq!(rs(&session, "mv-2g").analysis.selected_data_sets, vec![0, 1]);

    // Invalid explicit counts report BadInput (InvalidInput), never SolverFailed, even with allow_failed: true.
    assert_bad_inputs(
        &mut session,
        &[
            ("stats.run", json!({ "source_sheet_id": "mv3", "kind": "one_sample_t", "selected_data_sets": [0, 1] })),
            ("stats.run", json!({ "source_sheet_id": "mv3", "kind": "one_sample_t", "selected_data_sets": [0, 1], "allow_failed": true })),
            ("stats.run", json!({ "source_sheet_id": "mv3", "kind": "unpaired_t", "selected_data_sets": [0, 1, 2] })),
            ("stats.run", json!({ "source_sheet_id": "mv3", "kind": "unpaired_t", "selected_data_sets": [0, 1, 2], "allow_failed": true })),
        ],
    );
}

#[test]
fn cb051_cb057_two_group_alternative_wiring_across_shorthand_and_update_params() {
    let mut session = session_with("CB-051 CB-057", vec![seed_two_group_col("col2")]);

    // Shorthand stats.run with brunner_munzel + alternative.
    ok_cmd(&mut session, "stats.run", json!({ "sheet_id": "bm-less", "source_sheet_id": "col2", "kind": "brunner_munzel", "alternative": "less" }));
    assert!(matches!(
        rs(&session, "bm-less").analysis.kind,
        AnalysisKind::TwoGroupComparison(ref spec)
            if spec.alternative == Some(curvebook_doc::analysis::AlternativeHypothesis::Less) && !spec.two_tailed
    ));

    // Shorthand stats.run with unpaired_t + alternative.
    ok_cmd(&mut session, "stats.run", json!({ "sheet_id": "t-greater", "source_sheet_id": "col2", "kind": "unpaired_t", "alternative": "greater" }));
    assert!(matches!(
        rs(&session, "t-greater").analysis.kind,
        AnalysisKind::TwoGroupComparison(ref spec)
            if spec.alternative == Some(curvebook_doc::analysis::AlternativeHypothesis::Greater) && !spec.two_tailed
    ));

    // analysis.updateParams top-level alternative.
    ok_cmd(&mut session, "analysis.updateParams", json!({ "sheet_id": "t-greater", "alternative": "two_sided" }));
    assert!(matches!(
        rs(&session, "t-greater").analysis.kind,
        AnalysisKind::TwoGroupComparison(ref spec)
            if spec.alternative == Some(curvebook_doc::analysis::AlternativeHypothesis::TwoSided) && spec.two_tailed
    ));

    // analysis.updateParams inside params.
    ok_cmd(&mut session, "analysis.updateParams", json!({ "sheet_id": "t-greater", "params": { "alternative": "less" } }));
    assert!(matches!(
        rs(&session, "t-greater").analysis.kind,
        AnalysisKind::TwoGroupComparison(ref spec)
            if spec.alternative == Some(curvebook_doc::analysis::AlternativeHypothesis::Less) && !spec.two_tailed
    ));

    // Updating alternative: null clears explicit override cleanly (both top-level and inside params).
    ok_cmd(&mut session, "analysis.updateParams", json!({ "sheet_id": "t-greater", "params": { "alternative": null } }));
    assert!(matches!(
        rs(&session, "t-greater").analysis.kind,
        AnalysisKind::TwoGroupComparison(ref spec) if spec.alternative.is_none()
    ));

    ok_cmd(&mut session, "analysis.updateParams", json!({ "sheet_id": "bm-less", "alternative": null }));
    assert!(matches!(
        rs(&session, "bm-less").analysis.kind,
        AnalysisKind::TwoGroupComparison(ref spec) if spec.alternative.is_none()
    ));

    // Updating two_tailed without alternative clears stale explicit alternative override.
    ok_cmd(&mut session, "analysis.updateParams", json!({ "sheet_id": "t-greater", "alternative": "less" }));
    ok_cmd(&mut session, "analysis.updateParams", json!({ "sheet_id": "t-greater", "two_tailed": true }));
    assert!(matches!(
        rs(&session, "t-greater").analysis.kind,
        AnalysisKind::TwoGroupComparison(ref spec)
            if spec.alternative.is_none() && spec.effective_alternative() == curvebook_doc::analysis::AlternativeHypothesis::TwoSided
    ));

    // Invalid alternative value is rejected as BadInput.
    assert_bad_inputs(
        &mut session,
        &[
            ("stats.run", json!({ "source_sheet_id": "col2", "kind": "unpaired_t", "alternative": "bogus" })),
            ("analysis.updateParams", json!({ "sheet_id": "t-greater", "alternative": "bogus" })),
        ],
    );
}

#[test]
fn cb104_validation_and_dag_preserve_bad_input_and_insufficient_data() {
    let mut sum_grp = GroupedTable::new(SubcolumnMode::MeanSdN, 2, 2).unwrap();
    for r in 0..2 {
        for c in 0..2 {
            sum_grp.data_sets[c].cells[r][0] = Cell::number(10.0 + (r + c) as f64);
            sum_grp.data_sets[c].cells[r][1] = Cell::number(1.0);
            sum_grp.data_sets[c].cells[r][2] = Cell::number(3.0);
        }
    }
    let grp_ds = DataSheet::new("grp-sum", "Summary Grouped", TableArchetype::Grouped(sum_grp)).unwrap();
    let col3 = groups_sheet("col3", &[&[10.0, 11.0, 12.0], &[13.0, 14.0, 15.0], &[16.0, 17.0, 18.0]]);
    let mv_text = mv_sheet(
        "mv-txt",
        "Text Covariate",
        &[],
        &[
            ("Group", Some(VariableRole::Categorical), &[Cell::text("A"), Cell::text("A"), Cell::text("B"), Cell::text("B")]),
            ("Cov", Some(VariableRole::Continuous), &[Cell::text("hi"), Cell::text("lo"), Cell::text("mid"), Cell::text("hi")]),
            ("Resp", Some(VariableRole::Continuous), &[Cell::number(1.0), Cell::number(2.0), Cell::number(3.0), Cell::number(4.0)]),
        ],
    );
    let mut session = session_with("CB-104", vec![grp_ds, col3, mv_text]);

    // Case 1: Pre-summarized Mean/SD/N with multiple_row_t_tests -> BadInput even with allow_failed: true.
    let e1 = err_cmd(
        &mut session,
        "stats.run",
        json!({ "sheet_id": "r-mrt", "source_sheet_id": "grp-sum", "kind": "multiple_row_t_tests", "allow_failed": true }),
    );
    assert_eq!(e1.code, ErrorCode::BadInput, "got {e1:?}");

    // Case 2: Out-of-range Dunnett control_column -> BadInput even with allow_failed: true.
    let e2 = err_cmd(
        &mut session,
        "stats.run",
        json!({
            "sheet_id": "r-dun",
            "source_sheet_id": "col3",
            "kind": "one_way_anova",
            "multiplicity": "dunnett",
            "control_column": 9,
            "allow_failed": true
        }),
    );
    assert_eq!(e2.code, ErrorCode::BadInput, "got {e2:?}");

    // Case 3: ANCOVA with text covariate -> InsufficientData (never SolverFailed).
    let out = ok_cmd(
        &mut session,
        "stats.run",
        json!({
            "sheet_id": "r-anc",
            "source_sheet_id": "mv-txt",
            "kind": "ancova",
            "response_column": 2,
            "group_column": 0,
            "covariate_columns": [1],
            "allow_failed": true
        }),
    );
    assert_eq!(out.payload["analysis_failed"], json!(true));
    assert!(
        matches!(rs(&session, "r-anc").status, ResultStatus::Failed { code: ErrorCode::InsufficientData, .. }),
        "expected InsufficientData on text covariate ANCOVA, got {:?}",
        rs(&session, "r-anc").status
    );
}

#[test]
fn cb176_all_xy_analyses_explain_non_numeric_x_on_kinetic_csv() {
    let mut session = Session::new();
    let kinetic = "Time,WellA,WellB\n0:00:00,10,0\n0:05:00,20,1\n0:10:00,35,0\n0:15:00,50,1\n0:20:00,70,1\n";
    ok_cmd(&mut session, "table.importCsv", json!({ "sheet_id": "kin", "csv": kinetic, "archetype": "xy", "has_header": true }));

    let analyses = [
        ("transform.run", json!({ "sheet_id": "r-auc", "source_sheet_id": "kin", "kind": "auc", "allow_failed": true })),
        ("fit.run", json!({ "sheet_id": "r-lin", "source_sheet_id": "kin", "kind": "linear", "allow_failed": true })),
        ("fit.run", json!({ "sheet_id": "r-nlin", "source_sheet_id": "kin", "kind": "one_phase_decay", "allow_failed": true })),
        (
            "transform.run",
            json!({ "sheet_id": "r-lowess", "source_sheet_id": "kin", "kind": "spline_lowess", "method": "lowess", "allow_failed": true }),
        ),
        (
            "stats.run",
            json!({ "sheet_id": "r-log", "source_sheet_id": "kin", "kind": "simple_logistic", "selected_data_sets": [1], "allow_failed": true }),
        ),
        ("transform.run", json!({ "sheet_id": "r-calc", "source_sheet_id": "kin", "kind": "curve_calculus", "allow_failed": true })),
    ];
    for (cmd, params) in analyses {
        let sid = params["sheet_id"].as_str().unwrap().to_owned();
        let message = match session.execute(cmd, params) {
            Ok(out) => {
                assert_eq!(out.payload["analysis_failed"], json!(true), "{sid}");
                let ResultStatus::Failed { ref message, .. } = rs(&session, &sid).status else {
                    panic!("expected Failed for {sid}");
                };
                message.clone()
            }
            Err(err) => err.message().to_owned(),
        };
        assert!(
            message.contains("non-numeric X") && (message.contains("X must be numeric") || message.contains("requires numeric X")),
            "{sid} failed message missing explanation: {message}"
        );
    }
}

#[test]
fn cb073_cb146_cb147_contingency_nnt_pvalue_stack_and_row_tests() {
    let cont = contingency_sheet("ct2x2", "2x2 Trial", &["Treated", "Control"], &["Adverse", "Safe"], &[&[5.0, 95.0], &[20.0, 80.0]]);
    let p_col = col_sheet("pvals", "P Values", &[("Screen", &[0.10, 0.20, 0.30, 0.40]), ("Confirmatory", &[0.0001, 0.0002, 0.04, 0.50])]);
    let grp =
        grouped_rep_sheet("grp", "Row Tests", &["R1", "R2"], &[("Arm1", &[&[10.0, 11.0], &[30.0, 32.0]]), ("Arm2", &[&[20.0, 21.0], &[40.0, 42.0]])]);
    let mut session = session_with("CB-073 CB-146 CB-147", vec![cont, p_col, grp]);

    // CB-073: valid 2x2 NNT parameters succeed; out-of-range row/column fail with BadInput.
    ok_cmd(
        &mut session,
        "stats.run",
        json!({
            "sheet_id": "r-ct",
            "source_sheet_id": "ct2x2",
            "kind": "fisher_exact",
            "compute_odds_and_risk_ratios": true,
            "nnt_treatment_row": 0,
            "nnt_outcome_column": 0,
            "nnt_outcome_is_adverse": true
        }),
    );
    assert_eq!(rs(&session, "r-ct").status, ResultStatus::UpToDate);
    assert_bad_inputs(
        &mut session,
        &[
            ("stats.run", json!({ "source_sheet_id": "ct2x2", "kind": "fisher_exact", "nnt_treatment_row": 2 })),
            ("analysis.updateParams", json!({ "sheet_id": "r-ct", "params": { "nnt_outcome_column": 2 } })),
        ],
    );

    // CB-146: conflicting explicit `column` + `selected_data_sets` is rejected; updating `selected_data_sets` switches families cleanly.
    assert_bad_inputs(
        &mut session,
        &[
            ("stats.pvalueStack", json!({ "sheet_id": "p-bad", "source_sheet_id": "pvals", "column": 0, "selected_data_sets": [1] })),
            (
                "stats.run",
                json!({ "sheet_id": "p-bad2", "source_sheet_id": "pvals", "kind": "pvalue_stack", "column": 0, "selected_data_sets": [1] }),
            ),
        ],
    );
    ok_cmd(
        &mut session,
        "stats.pvalueStack",
        json!({ "sheet_id": "p-ok", "source_sheet_id": "pvals", "method": "holm", "threshold": 0.05, "column": 0 }),
    );
    assert_eq!(scalar(&session, "p-ok", "TotalDiscoveries"), 0.0);
    assert_bad_input(&mut session, "analysis.updateParams", json!({ "sheet_id": "p-ok", "selected_data_sets": [1], "params": { "column": 0 } }));
    ok_cmd(&mut session, "analysis.updateParams", json!({ "sheet_id": "p-ok", "selected_data_sets": [1] }));
    assert_eq!(scalar(&session, "p-ok", "TotalDiscoveries"), 2.0);

    // CB-147: nonparametric row tests combined with lognormal/ratio_paired are rejected on creation & updateParams.
    assert_bad_input(
        &mut session,
        "stats.run",
        json!({ "source_sheet_id": "grp", "kind": "multiple_row_t_tests", "nonparametric": true, "lognormal_mode": "lognormal" }),
    );
    ok_cmd(
        &mut session,
        "stats.run",
        json!({ "sheet_id": "r-mrt-ok", "source_sheet_id": "grp", "kind": "multiple_row_t_tests", "nonparametric": true }),
    );
    assert_bad_input(&mut session, "analysis.updateParams", json!({ "sheet_id": "r-mrt-ok", "params": { "lognormal_mode": "ratio_paired" } }));
}

#[test]
fn raw_analysis_spec_enforces_all_semantic_validation_rules() {
    let xy = xy_sheet("d-xy", "XY", "X", &[1.0, 2.0, 3.0, 4.0], &[("Y", &[2.0, 4.0, 6.0, 8.0])]);
    let p_col = col_sheet("d-p", "P", &[("P1", &[0.01, 0.05, 0.2])]);
    let mut session = session_with("CB-989 Raw Spec Validation", vec![xy, p_col]);

    // Every case is a typed spec serialized whole and then given one out-of-range field, so deserialization
    // always succeeds and the BadInput must come from that field's semantic rule (`CB-1110`).
    let spec_json = |id: &str, source: &str, kind: AnalysisKind, pointer: &str, bad: Value| -> Value {
        let spec = AnalysisSpec::new(id, source, kind).unwrap_or_else(|e| panic!("AnalysisSpec::new({id}): {e}"));
        let mut value = serde_json::to_value(&spec).unwrap_or_else(|e| panic!("serialize {id}: {e}"));
        match value.pointer_mut(pointer) {
            Some(slot) => *slot = bad,
            None => panic!("{id}: no field at {pointer} in {value}"),
        }
        json!({ "spec": value })
    };
    let simulate = TransformAnalysisSpec::Simulate {
        seed: 7,
        row_count: 5,
        replicates: 1,
        x_min: 0.0,
        x_max: 1.0,
        equation_id: "straight_line".to_owned(),
        parameters: Vec::new(),
        noise: SimulationNoise::None,
        simulation_mode: None,
    };
    let prune = TransformAnalysisSpec::PruneRows { every_k_rows: 2, average_window: false };
    let sample = TransformAnalysisSpec::RandomSample { seed: 7, sample_size: 2, stratify_column: None, proportional_allocation: true };
    let cases: Vec<(&str, Value, &str)> = vec![
        (
            "stats.run",
            spec_json("r-pv-bad", "d-p", AnalysisKind::PValueStack(PValueStackSpec::default()), "/kind/PValueStack/threshold", json!(2.0)),
            "threshold",
        ),
        (
            "stats.run",
            spec_json(
                "r-pow-bad-range",
                "d-p",
                AnalysisKind::PowerAnalysis(PowerAnalysisSpec { assumed_true_effect_range: Some([1.0, 2.0]), ..PowerAnalysisSpec::default() }),
                "/kind/PowerAnalysis/assumed_true_effect_range",
                json!([2.0, 1.0]),
            ),
            "assumed_true_effect_range",
        ),
        (
            "stats.run",
            spec_json(
                "r-pow-bad-source",
                "d-p",
                AnalysisKind::PowerAnalysis(PowerAnalysisSpec { assumed_effect_source: Some("ok".to_owned()), ..PowerAnalysisSpec::default() }),
                "/kind/PowerAnalysis/assumed_effect_source",
                json!("x".repeat(513)),
            ),
            "assumed_effect_source",
        ),
        (
            "fit.run",
            spec_json(
                "r-lr-bad-lambda",
                "d-xy",
                AnalysisKind::LinearRegression(LinearRegressionSpec {
                    deming_error: DemingErrorSpec::VarianceRatio { lambda: 2.0 },
                    ..LinearRegressionSpec::default()
                }),
                "/kind/LinearRegression/deming_error/VarianceRatio/lambda",
                json!(-1.0),
            ),
            "deming_error",
        ),
        (
            "transform.run",
            spec_json("r-prune-bad", "d-xy", AnalysisKind::Transform(prune), "/kind/Transform/PruneRows/every_k_rows", json!(0)),
            "every_k_rows",
        ),
        (
            "transform.run",
            spec_json("r-sample-bad", "d-xy", AnalysisKind::Transform(sample), "/kind/Transform/RandomSample/sample_size", json!(0)),
            "sample_size",
        ),
        (
            "transform.run",
            spec_json("r-sim-bad", "d-xy", AnalysisKind::Transform(simulate), "/kind/Transform/Simulate/row_count", json!(0)),
            "row_count",
        ),
        (
            "fit.run",
            spec_json(
                "r-nl-bad",
                "d-xy",
                AnalysisKind::NonlinearRegression(Box::new(NonlinearFitSpec::new("one_phase_decay"))),
                "/kind/NonlinearRegression/max_iters",
                json!(0),
            ),
            "max_iters",
        ),
    ];
    for (cmd, params, field) in cases {
        let err = assert_bad_input(&mut session, cmd, params.clone());
        assert!(err.message().contains(field), "{cmd} {params}: expected the `{field}` rule, got {:?}", err.message());
    }
    assert!(session.document().result_sheets.is_empty(), "no rejected spec may create a result sheet");
}
