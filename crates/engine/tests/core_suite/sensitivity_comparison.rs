//! Headless engine tests for `analysis.sensitivityCompare` (`R26.12`) and the `SP5.4`
//! Methods Report exclusion-sensitivity sentence (`#4.1b`).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use crate::prelude::*;
use curvebook_doc::{
    AnalysisKind, AnalysisSpec, Cell, ColumnDesignHint, ColumnTable, DataSheet, DescriptiveSpec, FitMethod, NonlinearFitSpec, OneWayAnovaSpec,
    OneWayMethod, ProjectDocument, ResultProvenance, ResultSheet, ResultStatus, SheetId, SubcolumnMode, TableArchetype, TwoGroupMethod, TwoGroupSpec,
    WeightingScheme, WeightingSource, XyTable,
};
use curvebook_engine::methods_report::{ReportFormat, ReportScope, generate_methods_report_with_scope};
use curvebook_engine::{
    SensitivityBranchStatus, SensitivityComparisonReport, SensitivityPerturbationKind, compute_sensitivity_comparison,
    format_sensitivity_report_plain_text, is_sensitivity_supported,
};
use serde_json::json;

fn make_two_group_doc(a: &[f64], b: &[f64], excluded_b_idx: Option<usize>, paired: bool) -> ProjectDocument {
    let hint = if paired { ColumnDesignHint::PairedRepeatedMeasures } else { ColumnDesignHint::UnpairedReplicates };
    let rows = a.len().max(b.len());
    let mut col = ColumnTable::new(hint, 2, rows).unwrap();
    col.data_sets[0].title = String::from("Control");
    col.data_sets[1].title = String::from("Treatment");
    for (r, &v) in a.iter().enumerate() {
        col.data_sets[0].cells[r][0] = Cell::number(v);
    }
    for (r, &v) in b.iter().enumerate() {
        col.data_sets[1].cells[r][0] = if excluded_b_idx == Some(r) { Cell::excluded_number(v) } else { Cell::number(v) };
    }
    let mut doc = ProjectDocument::new("Sensitivity Two-Group").unwrap();
    doc.add_data_sheet(DataSheet::new("ds-tg", "Two Group Data", TableArchetype::Column(col)).unwrap()).unwrap();
    doc
}

fn make_three_group_doc(groups: [&[f64]; 3], paired: bool) -> ProjectDocument {
    let hint = if paired { ColumnDesignHint::PairedRepeatedMeasures } else { ColumnDesignHint::UnpairedReplicates };
    let rows = groups.iter().map(|g| g.len()).max().unwrap_or(0);
    let mut col = ColumnTable::new(hint, 3, rows).unwrap();
    for (c, (title, vals)) in ["Vehicle", "Low Dose", "High Dose"].iter().zip(groups.iter()).enumerate() {
        col.data_sets[c].title = (*title).to_owned();
        for (r, &v) in vals.iter().enumerate() {
            col.data_sets[c].cells[r][0] = Cell::number(v);
        }
    }
    let mut doc = ProjectDocument::new("Sensitivity One-Way").unwrap();
    doc.add_data_sheet(DataSheet::new("ds-ow", "Three Group Data", TableArchetype::Column(col)).unwrap()).unwrap();
    doc
}

fn make_dose_response_doc(exclude_outlier: bool) -> ProjectDocument {
    // Realistic 4PL dose-response curve (Bottom=10, Top=100, LogEC50=-6.5, HillSlope=1.0) + 1 outlier.
    let xs = [-9.0, -8.5, -8.0, -7.5, -7.0, -6.5, -6.0, -5.5, -5.0, -4.5];
    let ys = [10.4, 11.1, 12.8, 18.2, 31.5, 54.8, 78.6, 91.2, 97.1, 99.3];
    let mut xy = XyTable::new(SubcolumnMode::Single, 1, xs.len() + 1).unwrap();
    xy.x_title = String::from("log10[Agonist] (M)");
    xy.data_sets[0].title = String::from("Response (%)");
    for (r, (&x, &y)) in xs.iter().zip(ys.iter()).enumerate() {
        xy.x_cells[r][0] = Cell::number(x);
        xy.data_sets[0].cells[r][0] = Cell::number(y);
    }
    // Add an extreme response point at -6.0 that can be excluded.
    xy.x_cells[xs.len()][0] = Cell::number(-6.0);
    xy.data_sets[0].cells[xs.len()][0] = if exclude_outlier { Cell::excluded_number(220.0) } else { Cell::number(220.0) };

    let mut doc = ProjectDocument::new("Sensitivity 4PL").unwrap();
    doc.add_data_sheet(DataSheet::new("ds-4pl", "Dose Response", TableArchetype::Xy(xy)).unwrap()).unwrap();
    doc
}

#[test]
fn sensitivity_compare_exclusions_and_parametric_vs_rank_match_independent_oracles_and_never_mutate() {
    let doc = make_two_group_doc(&[10.2, 11.0, 9.8, 10.5, 11.4, 10.1], &[14.1, 15.2, 13.8, 14.9, 15.6, 38.0], Some(5), false);
    let mut session = Session::from_document(doc);
    let spec = AnalysisSpec::new("res-welch", "ds-tg", AnalysisKind::TwoGroupComparison(TwoGroupSpec::default())).unwrap();
    session.execute("analysis.run", json!({ "spec": spec })).unwrap();
    let mut session = Session::from_document(session.document().clone());
    assert!(!session.is_dirty());
    let undo_before = session.undo_depth();
    let doc_before = session.document().clone();

    let outcome = session.execute("analysis.sensitivityCompare", json!({ "result_sheet_id": "res-welch" })).unwrap();
    assert!(!outcome.mutated, "analysis.sensitivityCompare must be strictly read-only");
    assert_eq!(session.undo_depth(), undo_before);
    assert!(!session.is_dirty());
    assert_eq!(session.document(), &doc_before, "document must be byte-for-byte unchanged");

    let report: SensitivityComparisonReport = serde_json::from_value(outcome.payload).unwrap();
    assert_eq!(report.excluded_count, 1);
    assert_eq!(report.baseline.status, SensitivityBranchStatus::Ok);
    assert_eq!(report.branches.len(), 2, "expected exclusions + Mann-Whitney branches");

    // Branch 1: With vs. without exclusions (same_estimand == true).
    let excl_branch = report.branches.iter().find(|b| b.perturbation == SensitivityPerturbationKind::IncludeExcludedPoints).unwrap();
    assert!(excl_branch.same_estimand, "exclusion sensitivity must keep the target estimand fixed");
    assert_eq!(excl_branch.status, SensitivityBranchStatus::Ok);
    let excl_hl = excl_branch.headline.as_ref().unwrap();
    let base_hl = report.baseline.headline.as_ref().unwrap();
    assert!(
        base_hl.effect_size_label.as_deref().is_some_and(|l| l.starts_with("Hedges' g_s")),
        "SP1.3: two-group sensitivity must prefer Hedges' g_s ahead of Cohen's d_s, got {:?}",
        base_hl.effect_size_label
    );
    assert!(
        base_hl.primary_se_decimals.is_some(),
        "SP1.6: SE-paired two-group estimate must populate primary_se_decimals to match ResultSheet precision"
    );
    assert!(
        (excl_hl.primary_estimate.unwrap() - base_hl.primary_estimate.unwrap()).abs() > 1.0,
        "including the 38.0 outlier should shift the mean difference noticeably"
    );

    // Cross-check against an independent un-excluded Session oracle.
    let oracle_doc = make_two_group_doc(&[10.2, 11.0, 9.8, 10.5, 11.4, 10.1], &[14.1, 15.2, 13.8, 14.9, 15.6, 38.0], None, false);
    let mut oracle_sess = Session::from_document(oracle_doc);
    let oracle_spec = AnalysisSpec::new("res-oracle", "ds-tg", AnalysisKind::TwoGroupComparison(TwoGroupSpec::default())).unwrap();
    oracle_sess.execute("analysis.run", json!({ "spec": oracle_spec })).unwrap();
    let oracle_rs = oracle_sess.document().result_sheet(&SheetId::new("res-oracle")).unwrap();
    let oracle_p = oracle_rs.lookup_scalar("PValue", None).unwrap();
    assert!((excl_hl.p_value.unwrap() - oracle_p).abs() < 1e-12, "all-data P value must match independent oracle");

    // Branch 2: Parametric vs. rank-based (same_estimand == false, explicitly labelled).
    let rank_branch = report.branches.iter().find(|b| b.perturbation == SensitivityPerturbationKind::ParametricVsRankBased).unwrap();
    assert!(!rank_branch.same_estimand, "parametric vs. rank-based must be flagged same_estimand = false");
    assert!(
        rank_branch.estimand_label.to_ascii_lowercase().contains("rank") || rank_branch.estimand_label.to_ascii_lowercase().contains("hodges"),
        "rank branch must explicitly label its different estimand: {}",
        rank_branch.estimand_label
    );
    assert!(rank_branch.estimand_note.contains("Different target estimand"));
    assert!(
        rank_branch.label.contains("Mann\u{2013}Whitney") && rank_branch.estimand_label.contains("Hodges\u{2013}Lehmann"),
        "I6.5: eponyms must use en dashes: label={}, estimand={}",
        rank_branch.label,
        rank_branch.estimand_label
    );
    assert_eq!(rank_branch.status, SensitivityBranchStatus::Ok);
    let rank_hl = rank_branch.headline.as_ref().unwrap();
    assert!(rank_hl.p_value.is_some_and(|p| p > 0.0 && p < 0.05));
    assert!(rank_hl.primary_estimate.is_some());
}

#[test]
fn sensitivity_compare_covers_all_parametric_rank_pairs_bidirectionally() {
    // 1. Mann-Whitney -> Welch t
    {
        let doc = make_two_group_doc(&[1.2, 2.1, 1.8, 2.5, 1.9], &[4.2, 5.1, 4.7, 5.3, 4.9], None, false);
        let mut sess = Session::from_document(doc);
        let spec = AnalysisSpec::new(
            "res-mw",
            "ds-tg",
            AnalysisKind::TwoGroupComparison(TwoGroupSpec { method: TwoGroupMethod::MannWhitneyU, ..Default::default() }),
        )
        .unwrap();
        sess.execute("analysis.run", json!({ "spec": spec })).unwrap();
        let rep = compute_sensitivity_comparison(sess.document(), &SheetId::new("res-mw"), None).unwrap();
        assert_eq!(rep.branches.len(), 1);
        assert_eq!(rep.branches[0].id, "parametric_welch_t");
        assert!(!rep.branches[0].same_estimand);
        assert_eq!(rep.branches[0].status, SensitivityBranchStatus::Ok);
    }

    // 2. Paired t <-> Wilcoxon signed-rank
    for (method, expected_branch_id) in [(TwoGroupMethod::PairedT, "rank_wilcoxon"), (TwoGroupMethod::WilcoxonSignedRank, "parametric_paired_t")] {
        let doc = make_two_group_doc(&[10.0, 12.1, 11.4, 13.0, 9.8, 10.7], &[12.4, 14.8, 13.1, 15.5, 12.0, 13.3], None, true);
        let mut sess = Session::from_document(doc);
        let spec = AnalysisSpec::new("res-pair", "ds-tg", AnalysisKind::TwoGroupComparison(TwoGroupSpec { method, ..Default::default() })).unwrap();
        sess.execute("analysis.run", json!({ "spec": spec })).unwrap();
        let rep = compute_sensitivity_comparison(sess.document(), &SheetId::new("res-pair"), None).unwrap();
        assert_eq!(rep.branches.len(), 1);
        assert_eq!(rep.branches[0].id, expected_branch_id);
        assert!(!rep.branches[0].same_estimand);
        assert_eq!(rep.branches[0].status, SensitivityBranchStatus::Ok);
        assert!(rep.branches[0].headline.as_ref().unwrap().p_value.is_some());
    }

    // 3. One-Way Welch/Ordinary ANOVA <-> Kruskal-Wallis
    for (method, expected_branch_id) in [(OneWayMethod::WelchAnova, "rank_kruskal_wallis"), (OneWayMethod::KruskalWallis, "parametric_welch_anova")] {
        let doc = make_three_group_doc([&[5.1, 5.4, 4.9, 5.2, 5.0], &[7.2, 7.8, 6.9, 7.5, 7.1], &[10.1, 9.8, 10.5, 10.3, 9.9]], false);
        let mut sess = Session::from_document(doc);
        let spec = AnalysisSpec::new("res-ow", "ds-ow", AnalysisKind::OneWayAnova(OneWayAnovaSpec::for_method(method))).unwrap();
        sess.execute("analysis.run", json!({ "spec": spec })).unwrap();
        let rep = compute_sensitivity_comparison(sess.document(), &SheetId::new("res-ow"), None).unwrap();
        assert_eq!(rep.branches.len(), 1);
        assert_eq!(rep.branches[0].id, expected_branch_id);
        assert!(!rep.branches[0].same_estimand);
        assert_eq!(rep.branches[0].status, SensitivityBranchStatus::Ok);
        assert!(rep.branches[0].headline.as_ref().unwrap().p_value.is_some());
    }

    // 4. RM One-Way ANOVA <-> Friedman
    for (method, expected_branch_id) in
        [(OneWayMethod::RepeatedMeasures { geisser_greenhouse: true }, "rank_friedman"), (OneWayMethod::Friedman, "parametric_rm_anova")]
    {
        let doc = make_three_group_doc([&[4.0, 5.2, 4.8, 5.5, 4.3], &[6.1, 7.0, 6.8, 7.5, 6.4], &[8.9, 9.6, 9.2, 10.1, 9.0]], true);
        let mut sess = Session::from_document(doc);
        let spec = AnalysisSpec::new("res-rm", "ds-ow", AnalysisKind::OneWayAnova(OneWayAnovaSpec::for_method(method))).unwrap();
        sess.execute("analysis.run", json!({ "spec": spec })).unwrap();
        let rep = compute_sensitivity_comparison(sess.document(), &SheetId::new("res-rm"), None).unwrap();
        assert_eq!(rep.branches.len(), 1);
        assert_eq!(rep.branches[0].id, expected_branch_id);
        assert!(!rep.branches[0].same_estimand);
        assert_eq!(rep.branches[0].status, SensitivityBranchStatus::Ok);
        assert!(rep.branches[0].headline.as_ref().unwrap().p_value.is_some());
    }
}

#[test]
fn sensitivity_compare_nonlinear_weighting_and_robust_cauchy_preserve_aicc_policy() {
    let doc = make_dose_response_doc(true);
    let mut sess = Session::from_document(doc);
    let mut nl = NonlinearFitSpec::new("log_agonist_vs_response_4pl");
    nl.method = FitMethod::LeastSquares;
    nl.weighting = WeightingScheme::None;
    let spec = AnalysisSpec::new("res-4pl", "ds-4pl", AnalysisKind::NonlinearRegression(Box::new(nl))).unwrap();
    sess.execute("analysis.run", json!({ "spec": spec })).unwrap();

    let rep = compute_sensitivity_comparison(sess.document(), &SheetId::new("res-4pl"), None).unwrap();
    assert!(
        !rep.baseline.method_label.contains("log_agonist_vs_response_4pl") && !rep.baseline.estimand_label.contains("log_agonist_vs_response_4pl"),
        "I6.8: nonlinear baseline labels must resolve human equation display name, got method=`{}` estimand=`{}`",
        rep.baseline.method_label,
        rep.baseline.estimand_label
    );
    assert_eq!(rep.excluded_count, 1);
    assert_eq!(rep.baseline.status, SensitivityBranchStatus::Ok);
    let base_hl = rep.baseline.headline.as_ref().unwrap();
    assert!(base_hl.aicc.is_some(), "unweighted OLS baseline should report finite AICc");
    assert!(base_hl.fit_parameters.iter().any(|p| p.name == "LogEC50" && p.estimate.is_some()));

    // Should include: include_excluded, fit_irls_1_over_y2, fit_robust_cauchy.
    let ids: Vec<&str> = rep.branches.iter().map(|b| b.id.as_str()).collect();
    assert_eq!(ids, vec!["include_excluded", "fit_irls_1_over_y2", "fit_robust_cauchy"]);
    for branch in &rep.branches {
        assert!(branch.same_estimand, "branch `{}` keeps structural model parameters fixed", branch.id);
        assert_eq!(branch.status, SensitivityBranchStatus::Ok, "branch `{}` should converge cleanly", branch.id);
    }

    let irls_hl = rep.branches[1].headline.as_ref().unwrap();
    assert!(irls_hl.aicc.is_none(), "Predicted-Y IRLS must withhold Gaussian AICc (SP6.6)");
    assert!(irls_hl.aicc_note.as_deref().is_some_and(|n| n.contains("Predicted-Y IRLS")));
    assert!(irls_hl.fit_parameters.iter().any(|p| p.name == "LogEC50" && p.estimate.is_some()));

    let robust_hl = rep.branches[2].headline.as_ref().unwrap();
    assert!(robust_hl.aicc.is_none(), "Robust Cauchy must omit Gaussian AICc (SP6.6)");
    assert!(robust_hl.fit_parameters.iter().any(|p| p.name == "LogEC50" && p.estimate.is_some()));

    // Starting from Predicted-Y IRLS baseline must offer Unweighted OLS + Robust Cauchy.
    let mut nl_irls = NonlinearFitSpec::new("log_agonist_vs_response_4pl");
    nl_irls.weighting = WeightingScheme::RelativeSquare;
    nl_irls.weighting_source = WeightingSource::PredictedY;
    let spec_irls = AnalysisSpec::new("res-4pl-irls", "ds-4pl", AnalysisKind::NonlinearRegression(Box::new(nl_irls))).unwrap();
    sess.execute("analysis.run", json!({ "spec": spec_irls })).unwrap();
    let rep_irls = compute_sensitivity_comparison(sess.document(), &SheetId::new("res-4pl-irls"), None).unwrap();
    let irls_ids: Vec<&str> = rep_irls.branches.iter().map(|b| b.id.as_str()).collect();
    assert_eq!(irls_ids, vec!["include_excluded", "fit_unweighted_ols", "fit_robust_cauchy"]);
}

#[test]
fn sensitivity_compare_partial_failure_and_zero_variance_resilience() {
    // Case 1: Lognormal unpaired t-test where an excluded cell is negative (-5.0).
    // Baseline (excluding -5.0) succeeds; `include_excluded` branch must fail cleanly with a typed
    // error while keeping baseline and `rank_mann_whitney` intact.
    let doc = make_two_group_doc(&[10.0, 12.0, 11.5, 13.0, 10.8], &[20.0, 22.0, 21.5, 23.0, -5.0], Some(4), false);
    let mut sess = Session::from_document(doc);
    let spec = AnalysisSpec::new(
        "res-log",
        "ds-tg",
        AnalysisKind::TwoGroupComparison(TwoGroupSpec { method: TwoGroupMethod::LognormalUnpairedT, ..Default::default() }),
    )
    .unwrap();
    sess.execute("analysis.run", json!({ "spec": spec })).unwrap();

    let rep = compute_sensitivity_comparison(sess.document(), &SheetId::new("res-log"), None).unwrap();
    assert_eq!(rep.baseline.status, SensitivityBranchStatus::Ok);
    let excl = rep.branches.iter().find(|b| b.id == "include_excluded").unwrap();
    assert!(
        matches!(&excl.status, SensitivityBranchStatus::Failed { reason, .. } if !reason.trim().is_empty()),
        "un-excluding a negative value in LognormalUnpairedT must produce a typed branch failure, got {:?}",
        excl.status
    );
    let rank = rep.branches.iter().find(|b| b.id == "rank_mann_whitney").unwrap();
    assert_eq!(rank.status, SensitivityBranchStatus::Ok, "sibling branch must remain intact despite exclusion-branch failure");

    // Plain-text clipboard summary must use humanized prose with zero internal error codes or backticks (I6.8, I7.3).
    let plain = format_sensitivity_report_plain_text(&rep);
    assert!(!plain.contains("(bad_input)"), "clipboard summary must not leak internal error code:\n{plain}");
    assert!(!plain.contains('`') && !plain.contains("lognormal_x"), "clipboard summary must not leak raw param names/backticks:\n{plain}");
    assert!(plain.contains("Requires strictly positive observations"), "clipboard summary must humanize failure reason:\n{plain}");

    // Case 2: Zero-variance constant groups (`[5, 5, 5, 5]` vs `[5, 5, 5, 5]`):
    // Mann-Whitney baseline succeeds (`Ok`, P = 1.0) while the parametric Welch-t sensitivity
    // branch fails cleanly with `InsufficientData` ("sample variance is zero") — baseline intact!
    let zv_doc = make_two_group_doc(&[5.0, 5.0, 5.0, 5.0], &[5.0, 5.0, 5.0, 5.0], Some(3), false);
    let mut zv_sess = Session::from_document(zv_doc);
    let zv_spec = AnalysisSpec::new(
        "res-zv",
        "ds-tg",
        AnalysisKind::TwoGroupComparison(TwoGroupSpec { method: TwoGroupMethod::MannWhitneyU, ..Default::default() }),
    )
    .unwrap();
    zv_sess.execute("analysis.run", json!({ "spec": zv_spec })).unwrap();
    let zv_rep = compute_sensitivity_comparison(zv_sess.document(), &SheetId::new("res-zv"), None).unwrap();
    assert_eq!(zv_rep.baseline.status, SensitivityBranchStatus::Ok);
    assert_eq!(zv_rep.branches.len(), 2);
    let zv_welch = zv_rep.branches.iter().find(|b| b.id == "parametric_welch_t").unwrap();
    assert!(
        matches!(&zv_welch.status, SensitivityBranchStatus::Failed { code: ErrorCode::InsufficientData, reason } if reason.to_ascii_lowercase().contains("variance")),
        "zero-variance Welch branch must surface typed InsufficientData failure while preserving baseline, got {:?}",
        zv_welch.status
    );
    let zv_excl = zv_rep.branches.iter().find(|b| b.id == "include_excluded").unwrap();
    assert_eq!(zv_excl.status, SensitivityBranchStatus::Ok);
    assert!(zv_excl.headline.as_ref().and_then(|h| h.p_value).is_some_and(f64::is_finite));

    // Case 3: Unsupported analysis (DescriptiveStats with 0 excluded cells) & imported snapshot.
    let desc_doc = make_two_group_doc(&[1.0, 2.0, 3.0], &[4.0, 5.0, 6.0], None, false);
    let mut desc_sess = Session::from_document(desc_doc);
    let desc_spec = AnalysisSpec::new("res-desc", "ds-tg", AnalysisKind::DescriptiveStats(DescriptiveSpec::default())).unwrap();
    desc_sess.execute("analysis.run", json!({ "spec": desc_spec })).unwrap();
    assert!(!is_sensitivity_supported(desc_sess.document(), desc_sess.document().result_sheet(&SheetId::new("res-desc")).unwrap()));
    let err = desc_sess.execute("analysis.sensitivityCompare", json!({ "result_sheet_id": "res-desc" })).unwrap_err();
    assert_eq!(err.code, ErrorCode::BadInput);

    // Imported snapshot rejection.
    let mut imp_doc = make_two_group_doc(&[1.0, 2.0, 3.0], &[4.0, 5.0, 6.0], None, false);
    let mut imp_rs =
        ResultSheet::new(AnalysisSpec::new("res-imp", "ds-tg", AnalysisKind::TwoGroupComparison(TwoGroupSpec::default())).unwrap()).unwrap();
    imp_rs.status = ResultStatus::Imported;
    imp_rs.provenance = ResultProvenance::Imported {
        source_format: String::from("pzfx"),
        original_kind_label: String::from("Unpaired t"),
        reason: String::from("snapshot"),
    };
    imp_doc.add_result_sheet(imp_rs).unwrap();
    assert!(!is_sensitivity_supported(&imp_doc, imp_doc.result_sheet(&SheetId::new("res-imp")).unwrap()));
    let imp_err = compute_sensitivity_comparison(&imp_doc, &SheetId::new("res-imp"), None).unwrap_err();
    assert_eq!(imp_err.code, ErrorCode::BadInput);
}

#[test]
fn sp5_4_methods_report_emits_factual_exclusion_sensitivity_sentence_without_judgment() {
    // 1. With 1 excluded outlier cell -> emits both estimates and both 95% CIs across all formats & scopes.
    let doc = make_two_group_doc(&[10.0, 10.5, 11.0, 10.2, 10.8, 10.4], &[14.0, 14.5, 15.0, 14.2, 14.8, 35.0], Some(5), false);
    let mut sess = Session::from_document(doc);
    let spec = AnalysisSpec::new("res-excl", "ds-tg", AnalysisKind::TwoGroupComparison(TwoGroupSpec::default())).unwrap();
    sess.execute("analysis.run", json!({ "spec": spec })).unwrap();

    for fmt in [ReportFormat::PlainText, ReportFormat::Markdown, ReportFormat::Latex] {
        for scope in [ReportScope::Methods, ReportScope::FullReport] {
            let text = generate_methods_report_with_scope(sess.document(), &SheetId::new("res-excl"), fmt, scope).unwrap();
            assert!(text.contains("Sensitivity to exclusions"), "missing SP5.4 sentence ({fmt:?}, {scope:?}):\n{text}");
            assert!(
                text.contains("with 1 observation(s) excluded versus") && text.contains("with all observations included."),
                "must report both arms factually ({fmt:?}, {scope:?}):\n{text}"
            );
            let ci_marker = if fmt == ReportFormat::Latex { "95\\% CI" } else { "95% CI" };
            let ci_count = text.matches(ci_marker).count();
            assert!(ci_count >= 2, "must include BOTH 95% CIs in exclusion sensitivity sentence ({fmt:?}, {scope:?}):\n{text}");
            let lower = text.to_ascii_lowercase();
            for forbidden in ["unchanged", "conclusion holds", "remained significant", "not significantly different"] {
                assert!(!lower.contains(forbidden), "SP5.4/SP7.2 forbids judgmental wording `{forbidden}`:\n{text}");
            }
        }
    }

    // 2. Partial failure when un-excluding a negative value in LognormalUnpairedT.
    let fail_doc = make_two_group_doc(&[10.0, 12.0, 11.5, 13.0, 10.8], &[20.0, 22.0, 21.5, 23.0, -5.0], Some(4), false);
    let mut fail_sess = Session::from_document(fail_doc);
    let fail_spec = AnalysisSpec::new(
        "res-log-fail",
        "ds-tg",
        AnalysisKind::TwoGroupComparison(TwoGroupSpec { method: TwoGroupMethod::LognormalUnpairedT, ..Default::default() }),
    )
    .unwrap();
    fail_sess.execute("analysis.run", json!({ "spec": fail_spec })).unwrap();
    let fail_text =
        generate_methods_report_with_scope(fail_sess.document(), &SheetId::new("res-log-fail"), ReportFormat::PlainText, ReportScope::Methods)
            .unwrap();
    assert!(
        fail_text.contains("Sensitivity to exclusions") && fail_text.contains("did not yield a comparable estimate"),
        "partial-failure exclusion sentence must disclose why all-data run failed:\n{fail_text}"
    );

    // 3. Zero exclusions -> no exclusion sensitivity sentence emitted.
    let clean_doc = make_two_group_doc(&[10.0, 10.5, 11.0, 10.2], &[14.0, 14.5, 15.0, 14.2], None, false);
    let mut clean_sess = Session::from_document(clean_doc);
    let clean_spec = AnalysisSpec::new("res-clean", "ds-tg", AnalysisKind::TwoGroupComparison(TwoGroupSpec::default())).unwrap();
    clean_sess.execute("analysis.run", json!({ "spec": clean_spec })).unwrap();
    let clean_text =
        generate_methods_report_with_scope(clean_sess.document(), &SheetId::new("res-clean"), ReportFormat::PlainText, ReportScope::Methods).unwrap();
    assert!(!clean_text.contains("Sensitivity to exclusions"), "clean table must not emit exclusion sensitivity sentence:\n{clean_text}");
}
