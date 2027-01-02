//! Session-driven methods report integration tests extracted alongside `curvebook-methods-report`.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use crate::prelude::*;
use curvebook_engine::methods_report::{ReportScope, generate_methods_report_with_scope};

#[test]
fn roc_and_brunner_munzel_methods_report_states_actual_method_and_falls_back_when_stale() -> Result<(), Box<dyn std::error::Error>> {
    use curvebook_doc::{RocCiMethod, RocSpec, TwoGroupMethod, TwoGroupSpec};

    let make_col = |id: &str, a: &[f64], b: &[f64]| -> Result<DataSheet, Box<dyn std::error::Error>> {
        let rows = a.len().max(b.len());
        let mut tbl = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, rows)?;
        tbl.data_sets[0].title = String::from("Controls");
        tbl.data_sets[1].title = String::from("Cases");
        for (r, &v) in a.iter().enumerate() {
            tbl.data_sets[0].cells[r][0] = Cell::number(v);
        }
        for (r, &v) in b.iter().enumerate() {
            tbl.data_sets[1].cells[r][0] = Cell::number(v);
        }
        Ok(DataSheet::new(id, id, TableArchetype::Column(tbl))?)
    };

    let mut doc = ProjectDocument::new("Actual Method Report")?;
    doc.add_data_sheet(make_col("ds-roc-1", &[1.0], &[2.0, 3.0, 4.0])?)?;
    doc.add_data_sheet(make_col("ds-roc-sep-sm", &[1.0, 2.0, 3.0, 4.0], &[10.0, 11.0, 12.0, 13.0])?)?;
    let ctrl_lg: Vec<f64> = (1..=130).map(f64::from).collect();
    let case_lg: Vec<f64> = (1001..=1130).map(f64::from).collect();
    doc.add_data_sheet(make_col("ds-roc-sep-lg", &ctrl_lg, &case_lg)?)?;
    doc.add_data_sheet(make_col("ds-bm-exact", &[1.0, 2.0, 3.0], &[4.0, 5.0, 6.0])?)?;
    let bm_a: Vec<f64> = (1..=12).map(f64::from).collect();
    let bm_b: Vec<f64> = (101..=112).map(f64::from).collect();
    doc.add_data_sheet(make_col("ds-bm-mc", &bm_a, &bm_b)?)?;

    let mut session = Session::from_document(doc);
    let run = |sess: &mut Session, sid: &str, src: &str, kind: AnalysisKind| -> Result<(), Box<dyn std::error::Error>> {
        let spec = AnalysisSpec::new(sid, src, kind)?;
        sess.execute("analysis.run", serde_json::json!({ "spec": spec }))?;
        Ok(())
    };

    run(
        &mut session,
        "res-roc-hm-1",
        "ds-roc-1",
        AnalysisKind::RocCurve(RocSpec { ci_method: RocCiMethod::HanleyMcNeil, prespecified_cutpoint: None, ..RocSpec::default() }),
    )?;
    run(
        &mut session,
        "res-roc-delong-sm",
        "ds-roc-sep-sm",
        AnalysisKind::RocCurve(RocSpec { ci_method: RocCiMethod::DeLong, prespecified_cutpoint: None, ..RocSpec::default() }),
    )?;
    run(
        &mut session,
        "res-roc-delong-lg",
        "ds-roc-sep-lg",
        AnalysisKind::RocCurve(RocSpec { ci_method: RocCiMethod::DeLong, prespecified_cutpoint: None, ..RocSpec::default() }),
    )?;
    run(
        &mut session,
        "res-bm-exact",
        "ds-bm-exact",
        AnalysisKind::TwoGroupComparison(TwoGroupSpec {
            method: TwoGroupMethod::BrunnerMunzel,
            permutation_p: true,
            permutation_count: Some(500),
            permutation_seed: Some(42),
            ..Default::default()
        }),
    )?;
    run(
        &mut session,
        "res-bm-mc",
        "ds-bm-mc",
        AnalysisKind::TwoGroupComparison(TwoGroupSpec {
            method: TwoGroupMethod::BrunnerMunzel,
            permutation_p: true,
            permutation_count: Some(500),
            permutation_seed: Some(42),
            ..Default::default()
        }),
    )?;

    let methods_text = |d: &ProjectDocument, id: &str| -> Result<String, Box<dyn std::error::Error>> {
        Ok(generate_methods_report_with_scope(d, &SheetId::new(id), ReportFormat::PlainText, ReportScope::Methods)?)
    };

    // 1. Single-observation Hanley-McNeil ROC -> Wilson score interval + exact Mann-Whitney rank test.
    let hm_1 = methods_text(session.document(), "res-roc-hm-1")?;
    assert!(hm_1.contains("Wilson score interval"), "missing Wilson score interval:\n{hm_1}");
    assert!(hm_1.contains("exact Mann-Whitney rank test"), "missing exact Mann-Whitney:\n{hm_1}");
    assert!(!hm_1.contains("Hanley-McNeil"), "must not claim Hanley-McNeil when fallback ran:\n{hm_1}");

    // 2. Zero-SE complete-separation DeLong ROC -> Wilson score interval + exact/asymptotic Mann-Whitney.
    let dl_sm = methods_text(session.document(), "res-roc-delong-sm")?;
    assert!(dl_sm.contains("Wilson score interval") && dl_sm.contains("exact Mann-Whitney rank test"), "small DeLong:\n{dl_sm}");
    assert!(!dl_sm.contains("DeLong"), "must not claim DeLong when fallback ran:\n{dl_sm}");

    let dl_lg = methods_text(session.document(), "res-roc-delong-lg")?;
    assert!(dl_lg.contains("Wilson score interval") && dl_lg.contains("asymptotic Mann-Whitney rank test"), "large DeLong:\n{dl_lg}");
    assert!(!dl_lg.contains("DeLong"), "must not claim DeLong when fallback ran:\n{dl_lg}");

    // 3. Brunner-Munzel exact enumeration vs. seeded Monte Carlo.
    let bm_exact = methods_text(session.document(), "res-bm-exact")?;
    assert!(bm_exact.contains("exact enumeration over all 20 group splits"), "exact BM:\n{bm_exact}");
    assert!(!bm_exact.contains("up to 500 permutations") && !bm_exact.contains("Monte Carlo"), "exact BM:\n{bm_exact}");

    let bm_mc = methods_text(session.document(), "res-bm-mc")?;
    assert!(bm_mc.contains("500 seeded Monte Carlo permutations, seed 42"), "MC BM:\n{bm_mc}");
    assert!(!bm_mc.contains("up to 500 permutations") && !bm_mc.contains("exact enumeration"), "MC BM:\n{bm_mc}");

    // 4. Dirty and Imported sheets fall back to spec-based wording.
    for status in [ResultStatus::Dirty, ResultStatus::Imported] {
        let mut stale_doc = session.document().clone();
        stale_doc.result_sheet_mut(&SheetId::new("res-roc-hm-1")).ok_or("missing res-roc-hm-1")?.status = status.clone();
        stale_doc.result_sheet_mut(&SheetId::new("res-roc-delong-sm")).ok_or("missing res-roc-delong-sm")?.status = status.clone();
        stale_doc.result_sheet_mut(&SheetId::new("res-bm-exact")).ok_or("missing res-bm-exact")?.status = status.clone();

        let stale_hm = methods_text(&stale_doc, "res-roc-hm-1")?;
        assert!(
            stale_hm.contains("Hanley-McNeil binomial standard-error approximation") && !stale_hm.contains("Wilson score"),
            "{status:?} ROC HM fallback:\n{stale_hm}"
        );
        let stale_dl = methods_text(&stale_doc, "res-roc-delong-sm")?;
        assert!(
            stale_dl.contains("DeLong nonparametric variance estimation") && !stale_dl.contains("Wilson score"),
            "{status:?} ROC DeLong fallback:\n{stale_dl}"
        );
        let stale_bm = methods_text(&stale_doc, "res-bm-exact")?;
        assert!(
            stale_bm.contains("up to 500 permutations, seed 42") && !stale_bm.contains("exact enumeration"),
            "{status:?} BM fallback:\n{stale_bm}"
        );
    }

    Ok(())
}

#[test]
fn runtime_p_value_method_populated_for_variable_tests_and_none_for_fixed_tests() -> Result<(), Box<dyn std::error::Error>> {
    use curvebook_doc::{
        ColumnTable, ContingencyMethod, ContingencySpec, ContingencyTable, CorrelationMethod, MultivariateSpec, OneWayAnovaSpec, OneWayMethod,
        RocCiMethod, RocSpec, RuntimePValueMethod, TwoGroupMethod, TwoGroupSpec,
    };

    let mut doc = ProjectDocument::new("Runtime P-value method metadata")?;

    let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 3, 8)?;
    col.data_sets[0].title = String::from("A");
    col.data_sets[1].title = String::from("B");
    col.data_sets[2].title = String::from("C");
    for (r, &(a, b, c)) in [(1.0, 4.1, 9.0), (2.0, 5.4, 8.2), (3.0, 6.8, 7.1), (2.5, 6.2, 9.7), (1.5, 7.3, 8.6), (3.5, 8.9, 10.5)].iter().enumerate()
    {
        col.data_sets[0].cells[r][0] = Cell::number(a);
        col.data_sets[1].cells[r][0] = Cell::number(b);
        col.data_sets[2].cells[r][0] = Cell::number(c);
    }
    doc.add_data_sheet(DataSheet::new("ds-col", "ds-col", TableArchetype::Column(col))?)?;

    let mut cont_2x2 = ContingencyTable::new(2, 2)?;
    cont_2x2.data_sets[0].cells[0][0] = Cell::number(8.0);
    cont_2x2.data_sets[1].cells[0][0] = Cell::number(2.0);
    cont_2x2.data_sets[0].cells[1][0] = Cell::number(1.0);
    cont_2x2.data_sets[1].cells[1][0] = Cell::number(9.0);
    doc.add_data_sheet(DataSheet::new("ds-2x2", "ds-2x2", TableArchetype::Contingency(cont_2x2))?)?;

    let mut cont_2x3 = ContingencyTable::new(3, 2)?;
    for (c, &(r0, r1)) in [(5.0, 1.0), (2.0, 6.0), (4.0, 3.0)].iter().enumerate() {
        cont_2x3.data_sets[c].cells[0][0] = Cell::number(r0);
        cont_2x3.data_sets[c].cells[1][0] = Cell::number(r1);
    }
    doc.add_data_sheet(DataSheet::new("ds-2x3", "ds-2x3", TableArchetype::Contingency(cont_2x3))?)?;

    let mut session = Session::from_document(doc);
    let run = |s: &mut Session, id: &str, src: &str, kind: AnalysisKind| -> Result<(), Box<dyn std::error::Error>> {
        s.execute("analysis.run", serde_json::json!({ "spec": AnalysisSpec::new(id, src, kind)? }))?;
        Ok(())
    };

    // Variable-method tests (all 8 families):
    run(
        &mut session,
        "res-mw",
        "ds-col",
        AnalysisKind::TwoGroupComparison(TwoGroupSpec { method: TwoGroupMethod::MannWhitneyU, ..Default::default() }),
    )?;
    run(
        &mut session,
        "res-wilc",
        "ds-col",
        AnalysisKind::TwoGroupComparison(TwoGroupSpec { method: TwoGroupMethod::WilcoxonSignedRank, ..Default::default() }),
    )?;
    run(
        &mut session,
        "res-1sw",
        "ds-col",
        AnalysisKind::TwoGroupComparison(TwoGroupSpec { method: TwoGroupMethod::OneSampleWilcoxon { hypothetical: 0.7 }, ..Default::default() }),
    )?;
    run(
        &mut session,
        "res-ks",
        "ds-col",
        AnalysisKind::TwoGroupComparison(TwoGroupSpec { method: TwoGroupMethod::KolmogorovSmirnov, ..Default::default() }),
    )?;
    run(
        &mut session,
        "res-bm",
        "ds-col",
        AnalysisKind::TwoGroupComparison(TwoGroupSpec { method: TwoGroupMethod::BrunnerMunzel, ..Default::default() }),
    )?;
    run(&mut session, "res-kw", "ds-col", AnalysisKind::OneWayAnova(OneWayAnovaSpec { method: OneWayMethod::KruskalWallis, ..Default::default() }))?;
    run(
        &mut session,
        "res-roc",
        "ds-col",
        AnalysisKind::RocCurve(RocSpec { ci_method: RocCiMethod::DeLong, prespecified_cutpoint: None, ..RocSpec::default() }),
    )?;
    run(
        &mut session,
        "res-f22",
        "ds-2x2",
        AnalysisKind::Contingency(ContingencySpec { method: ContingencyMethod::FisherExact, ..Default::default() }),
    )?;
    run(
        &mut session,
        "res-f23",
        "ds-2x3",
        AnalysisKind::Contingency(ContingencySpec { method: ContingencyMethod::FisherExact, ..Default::default() }),
    )?;
    run(
        &mut session,
        "res-sp",
        "ds-col",
        AnalysisKind::Multivariate(MultivariateSpec::CorrelationMatrix { spearman_rank: true, method: Some(CorrelationMethod::Spearman) }),
    )?;

    // Fixed-method tests must remain None (no unnecessary golden churn):
    run(&mut session, "res-t", "ds-col", AnalysisKind::TwoGroupComparison(TwoGroupSpec { method: TwoGroupMethod::UnpairedT, ..Default::default() }))?;
    run(
        &mut session,
        "res-anova",
        "ds-col",
        AnalysisKind::OneWayAnova(OneWayAnovaSpec { method: OneWayMethod::OrdinaryAnova, ..Default::default() }),
    )?;
    run(
        &mut session,
        "res-pearson",
        "ds-col",
        AnalysisKind::Multivariate(MultivariateSpec::CorrelationMatrix { spearman_rank: false, method: Some(CorrelationMethod::Pearson) }),
    )?;

    let d = session.document();
    assert_eq!(
        d.result_sheet(&SheetId::new("res-mw")).and_then(ResultSheet::runtime_p_value_method),
        Some(&RuntimePValueMethod::ExactConditionalPermutation)
    );
    assert_eq!(d.result_sheet(&SheetId::new("res-wilc")).and_then(ResultSheet::runtime_p_value_method), Some(&RuntimePValueMethod::ExactSignedRank));
    assert_eq!(d.result_sheet(&SheetId::new("res-1sw")).and_then(ResultSheet::runtime_p_value_method), Some(&RuntimePValueMethod::ExactSignedRank));
    assert_eq!(d.result_sheet(&SheetId::new("res-ks")).and_then(ResultSheet::runtime_p_value_method), Some(&RuntimePValueMethod::ExactSmirnov));
    assert_eq!(d.result_sheet(&SheetId::new("res-bm")).and_then(ResultSheet::runtime_p_value_method), Some(&RuntimePValueMethod::SatterthwaiteT));
    assert_eq!(
        d.result_sheet(&SheetId::new("res-kw")).and_then(ResultSheet::runtime_p_value_method),
        Some(&RuntimePValueMethod::ExactConditionalPermutation)
    );
    assert_eq!(
        d.result_sheet(&SheetId::new("res-roc")).and_then(ResultSheet::runtime_p_value_method),
        Some(&RuntimePValueMethod::ExactMannWhitneyRank)
    );
    assert_eq!(
        d.result_sheet(&SheetId::new("res-f22")).and_then(ResultSheet::runtime_p_value_method),
        Some(&RuntimePValueMethod::ExactHypergeometric)
    );
    assert_eq!(
        d.result_sheet(&SheetId::new("res-f23")).and_then(ResultSheet::runtime_p_value_method),
        Some(&RuntimePValueMethod::MonteCarloPermutation {
            evaluations: curvebook_stats::categorical::FISHER_RXC_MONTE_CARLO_DRAWS as u64,
            seed: Some(curvebook_stats::categorical::FISHER_RXC_MONTE_CARLO_SEED),
        })
    );
    assert_eq!(
        d.result_sheet(&SheetId::new("res-sp")).and_then(ResultSheet::runtime_p_value_method),
        Some(&RuntimePValueMethod::ExactConditionalPermutation)
    );

    assert_eq!(d.result_sheet(&SheetId::new("res-t")).and_then(ResultSheet::runtime_p_value_method), None);
    assert_eq!(d.result_sheet(&SheetId::new("res-anova")).and_then(ResultSheet::runtime_p_value_method), None);
    assert_eq!(d.result_sheet(&SheetId::new("res-pearson")).and_then(ResultSheet::runtime_p_value_method), None);

    // Verify methods_report reads typed p_value_method even if display tabs/checklist are cleared.
    let mut stripped = d.clone();
    let kw_sheet = stripped.result_sheet_mut(&SheetId::new("res-kw")).ok_or("missing res-kw")?;
    kw_sheet.tabs.clear();
    kw_sheet.checklist.clear();
    let kw_report = generate_methods_report_with_scope(&stripped, &SheetId::new("res-kw"), ReportFormat::PlainText, ReportScope::Methods)?;
    assert!(kw_report.contains("exact conditional permutation P values"), "KW must use typed metadata:\n{kw_report}");

    Ok(())
}

#[test]
fn nonlinear_parameter_contrasts_engine_and_methods_report_honesty() -> Result<(), Box<dyn std::error::Error>> {
    use curvebook_doc::{SubcolumnMode, XyTable};
    use serde_json::json;

    let xs = [-9.0, -8.5, -8.0, -7.5, -7.0, -6.5, -6.0, -5.5, -5.0, -4.5];
    let y_a = [5.2, 6.8, 11.4, 23.1, 46.5, 72.8, 88.2, 95.4, 98.1, 99.3];
    let y_b = [4.9, 5.4, 7.1, 12.6, 26.4, 51.8, 76.9, 90.3, 96.2, 98.7];
    let y_c = [5.1, 6.2, 9.5, 19.2, 41.0, 68.1, 85.4, 93.8, 97.6, 99.1];

    let mut xy = XyTable::new(SubcolumnMode::Single, 3, xs.len())?;
    xy.data_sets[0].title = "Control".to_owned();
    xy.data_sets[1].title = "Drug B".to_owned();
    xy.data_sets[2].title = "Drug C".to_owned();
    for (r, &x) in xs.iter().enumerate() {
        xy.x_cells[r][0] = Cell::number(x);
        xy.data_sets[0].cells[r][0] = Cell::number(y_a[r]);
        xy.data_sets[1].cells[r][0] = Cell::number(y_b[r]);
        xy.data_sets[2].cells[r][0] = Cell::number(y_c[r]);
    }

    let mut doc = ProjectDocument::new("Curve Contrasts Methods Report")?;
    doc.add_data_sheet(DataSheet::new("ds-4pl", "Dose-Response", TableArchetype::Xy(xy))?)?;
    let mut session = Session::from_document(doc);

    // 1. AllPairs + Holm + prefer_profile_ci = true
    session.execute(
        "fit.run",
        json!({
            "source_sheet_id": "ds-4pl",
            "sheet_id": "res-prof",
            "kind": "log_agonist_vs_response_4pl",
            "parameter_rules": [
                { "name": "Bottom", "scope": "SharedGlobal" },
                { "name": "Top", "scope": "SharedGlobal" },
                { "name": "HillSlope", "scope": "SharedGlobal" }
            ],
            "parameter_contrasts": {
                "family": "AllPairs",
                "adjustment": "Holm",
                "prefer_profile_ci": true
            }
        }),
    )?;

    let full_prof =
        generate_methods_report_with_scope(session.document(), &SheetId::new("res-prof"), ReportFormat::PlainText, ReportScope::FullReport)?;
    assert!(full_prof.contains("reparameterized profile-likelihood"), "expected profile-likelihood prose:\n{full_prof}");
    assert!(full_prof.contains("family size m = 3"), "expected m = 3:\n{full_prof}");
    assert!(full_prof.contains("Holm-Bonferroni"), "expected Holm-Bonferroni:\n{full_prof}");

    let ms_prof = generate_methods_report_with_scope(session.document(), &SheetId::new("res-prof"), ReportFormat::PlainText, ReportScope::Methods)?;
    assert!(ms_prof.contains("reparameterized profile-likelihood"), "expected profile-likelihood in manuscript:\n{ms_prof}");
    assert!(ms_prof.contains("family size m = 3"), "expected m = 3 in manuscript:\n{ms_prof}");

    // 2. VsControl + BenjaminiHochbergFdr + prefer_profile_ci = false -> must report joint-covariance Wald honestly
    session.execute(
        "fit.run",
        json!({
            "source_sheet_id": "ds-4pl",
            "sheet_id": "res-wald",
            "kind": "log_agonist_vs_response_4pl",
            "parameter_rules": [
                { "name": "Bottom", "scope": "SharedGlobal" },
                { "name": "Top", "scope": "SharedGlobal" },
                { "name": "HillSlope", "scope": "SharedGlobal" }
            ],
            "parameter_contrasts": {
                "family": { "VsControl": { "control_dataset_index": 0 } },
                "adjustment": "BenjaminiHochbergFdr",
                "prefer_profile_ci": false
            }
        }),
    )?;

    let full_wald =
        generate_methods_report_with_scope(session.document(), &SheetId::new("res-wald"), ReportFormat::PlainText, ReportScope::FullReport)?;
    assert!(full_wald.contains("joint-covariance Wald"), "expected joint-covariance Wald prose:\n{full_wald}");
    assert!(!full_wald.contains("reparameterized profile-likelihood"), "must not claim profile likelihood when Wald ran:\n{full_wald}");
    assert!(full_wald.contains("family size m = 2"), "expected m = 2:\n{full_wald}");
    assert!(full_wald.contains("Benjamini-Hochberg"), "expected BH-FDR:\n{full_wald}");

    Ok(())
}

#[test]
fn cld_methods_report_explains_letters_test_and_alpha() -> Result<(), Box<dyn std::error::Error>> {
    use serde_json::json;

    let mut table = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 3, 4)?;
    for (c, vals) in [(0, [10.0, 11.0, 10.5, 11.5]), (1, [14.0, 15.0, 14.5, 15.5]), (2, [24.0, 25.0, 24.5, 25.5])] {
        for (r, v) in vals.into_iter().enumerate() {
            table.data_sets[c].cells[r][0] = Cell::number(v);
        }
    }
    let mut doc = ProjectDocument::new("CLD Report")?;
    doc.add_data_sheet(DataSheet::new("ds-cld", "Groups", TableArchetype::Column(table))?)?;
    let mut session = Session::from_document(doc);
    session.execute(
        "analysis.run",
        json!({
            "source_sheet_id": "ds-cld",
            "sheet_id": "res-cld",
            "kind": "one_way_anova",
            "multiplicity": "tukey_hsd"
        }),
    )?;
    session.execute("graph.create", json!({ "sheet_id": "g-cld", "data_sheet_id": "ds-cld", "kind": "column", "title": "Treatment Figure" }))?;
    session.execute(
        "graph.setCompactLetterDisplay",
        json!({ "sheet_id": "g-cld", "enabled": true, "result_sheet_id": "res-cld", "alpha_override": 0.01 }),
    )?;

    let res_id = SheetId::new("res-cld");
    for (scope, fmt, expected_alpha, expected_test) in [
        (ReportScope::Methods, ReportFormat::PlainText, "\u{03b1} = 0.01", "Games\u{2013}Howell test"),
        (ReportScope::FullReport, ReportFormat::Markdown, "\u{03b1} = 0.01", "Games\u{2013}Howell test"),
        (ReportScope::Methods, ReportFormat::Latex, "\\alpha = 0.01", "Games--Howell test"),
    ] {
        let report = generate_methods_report_with_scope(session.document(), &res_id, fmt, scope)?;
        assert!(report.contains("Compact letter display"), "missing CLD sentence in {scope:?}/{fmt:?}:\n{report}");
        assert!(report.contains("sharing at least one letter are not significantly different"), "missing Piepho rule:\n{report}");
        assert!(report.contains(expected_test), "missing executed test name:\n{report}");
        assert!(report.contains(expected_alpha), "missing alpha ({expected_alpha}):\n{report}");
        assert!(report.contains("sharing a letter does not prove equality"), "missing equality caveat:\n{report}");
    }
    Ok(())
}

#[test]
fn chained_normalisation_reports_every_step_and_keeps_the_control_note() {
    let sheet = col_sheet("d", "Raw", &[("Control", &[10.0, 10.3, 10.6, 10.9, 11.2]), ("Drug", &[14.0, 14.5, 15.0, 15.5, 16.0])]);
    let mut session = session_with("Chained normalisation", vec![sheet]);
    let transform = |spec| AnalysisKind::Transform(spec);
    run_analysis(
        &mut session,
        "t1",
        "d",
        transform(TransformAnalysisSpec::RemoveBaseline {
            baseline_columns: vec![0],
            operation: BaselineOperation::Ratio,
            baseline_kind: Some(BaselineKind::ColumnsMean(vec![0])),
            retain_unselected_columns: false,
        }),
    );
    run_analysis(
        &mut session,
        "t2",
        "t1",
        transform(TransformAnalysisSpec::Normalize {
            zero_anchor: NormalizeAnchor::FixedValue(0.0),
            hundred_anchor: NormalizeAnchor::FixedValue(100.0),
            output_percent: false,
            per_data_set: false,
        }),
    );
    let one_sample =
        AnalysisKind::TwoGroupComparison(TwoGroupSpec { method: TwoGroupMethod::OneSampleT { hypothetical: 1.0 }, ..Default::default() });
    run_analysis(&mut session, "r", "t2", one_sample);
    assert!(rs(&session, "r").checklist.iter().any(|c| c.diagnostic_metric.as_deref() == Some("ControlNormalisedOneSample")));

    let report = generate_methods_report(session.document(), &SheetId::new("r"), ReportFormat::PlainText).expect("report");
    assert!(report.contains("normalised from 'Raw'"), "{report}");
    assert!(report.contains("each value was divided by") && report.contains("), then ("), "both steps must be described:\n{report}");
    assert!(report.contains("The control's own variation is not included in this one-sample test"), "{report}");
}

#[test]
fn result_generate_report_is_scene_independent_without_figure_and_reconciles_10_8_5_with_figure() {
    use curvebook_doc::{AxisScale, AxisSpec, ErrorCode, GraphSheet, LinearRegressionSpec, RegressionOverlaySpec};
    use curvebook_engine::methods_report::{
        FigureDisplayContext, ReportScope, generate_methods_report_with_figure_display, generate_methods_report_with_scope,
    };

    let mut xy = XyTable::new(SubcolumnMode::Single, 1, 10).expect("xy");
    xy.data_sets[0].title = String::from("Response");
    for (r, (x, y)) in [(1.0, 4.0), (2.0, 6.0), (3.0, -2.0), (4.0, -1.0), (5.0, 0.0), (6.0, 2.0), (7.0, 4.0), (8.0, 6.0), (9.0, 8.0), (10.0, 10.0)]
        .into_iter()
        .enumerate()
    {
        xy.x_cells[r][0] = Cell::number(x);
        xy.data_sets[0].cells[r][0] = if r < 2 { Cell::excluded_number(y) } else { Cell::number(y) };
    }
    let ds = DataSheet::new("xy-1085", "Responses", TableArchetype::Xy(xy)).expect("ds");
    let fit_spec = AnalysisSpec::new("fit-1085", "xy-1085", AnalysisKind::LinearRegression(LinearRegressionSpec::default())).expect("spec");
    let fit_res = curvebook_fit::execute_analysis(&fit_spec, &ds, &Default::default()).expect("fit");

    let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g-1085"), &ds).expect("gs");
    gs.title = String::from("Log Y Response");
    gs.spec.y_axis = AxisSpec::linear("Response");
    gs.spec.y_axis.segments[0].scale = AxisScale::Log10;
    gs.spec.hide_excluded_points = true;
    gs.spec.series[0].regression_overlay = Some(RegressionOverlaySpec {
        result_sheet_id: SheetId::new("fit-1085"),
        sample_segments: 256,
        show_confidence_band: false,
        show_prediction_band: false,
        shaded_ribbon: false,
    });
    let mut doc = ProjectDocument::default();
    doc.add_data_sheet(ds).expect("add ds");
    doc.add_result_sheet(fit_res).expect("add fit");
    doc.add_graph_sheet(gs).expect("add gs");
    let mut session = Session::from_document(doc);

    // 1. Analysis-only reports are byte-identical when display context is None.
    for fmt in [ReportFormat::PlainText, ReportFormat::Markdown, ReportFormat::Latex] {
        for scope in [ReportScope::Methods, ReportScope::FullReport] {
            let base = generate_methods_report_with_scope(session.document(), &SheetId::new("fit-1085"), fmt, scope).expect("base");
            let with_none =
                generate_methods_report_with_figure_display(session.document(), &SheetId::new("fit-1085"), fmt, scope, None).expect("none");
            assert_eq!(base, with_none);
        }
    }

    // 2. Engine command without figure_sheet_id omits figure_caption.
    let plain_out = session
        .execute("result.generateReport", json!({ "result_sheet_id": "fit-1085", "format": "plain", "scope": "methods" }))
        .expect("generateReport without figure");
    assert!(plain_out.payload.get("figure_caption").is_none());

    // 3. Engine command with figure_sheet_id reconciles 10/8/5 and both omission reasons across formats.
    for fmt_name in ["plain", "markdown", "latex"] {
        let out = session
            .execute(
                "result.generateReport",
                json!({ "result_sheet_id": "fit-1085", "format": fmt_name, "scope": "full", "figure_sheet_id": "g-1085" }),
            )
            .expect("generateReport with figure");
        let caption = out.payload["figure_caption"].as_str().expect("figure_caption string");
        let report = out.payload["report"].as_str().expect("report string");
        assert!(caption.contains("10 recorded rows; 8 analyzed (2 excluded, hidden from display); 5 visible"), "{caption}");
        assert!(caption.contains("3 non-positive on log axis (1 equal to zero)"), "{caption}");
        assert!(report.contains("10 recorded rows; 8 analyzed (2 excluded, hidden from display); 5 visible"), "{fmt_name}: {report}");
        assert!(report.contains("3 non-positive on log axis (1 equal to zero)"), "{fmt_name}: {report}");
    }

    // 4. Direct helper produces matching context, and missing figure returns NotFound.
    let gs_ref = session.document().graph_sheet(&SheetId::new("g-1085")).expect("gs");
    let scene = curvebook_chart::compile_graph(gs_ref, session.document()).expect("compile");
    let facts = curvebook_chart::FigureCaptionFacts::resolve(gs_ref, &scene, session.document());
    let ctx = FigureDisplayContext::from_caption_facts(&facts).expect("context");
    assert_eq!(ctx.graph_sheet_id, SheetId::new("g-1085"));
    let companion = curvebook_chart::FigureCompanion::build(gs_ref, &scene, session.document(), 3);
    let detached = companion.to_companion_text();
    assert!(detached.contains("Figure ID: g-1085") && detached.contains("Revision: 3"), "{detached}");
    assert!(detached.contains("10 recorded rows; 8 analyzed (2 excluded, hidden from display); 5 visible"), "{detached}");
    assert!(detached.contains("3 non-positive on log axis (1 equal to zero)"), "{detached}");

    let err = session
        .execute("result.generateReport", json!({ "result_sheet_id": "fit-1085", "figure_sheet_id": "g-missing" }))
        .expect_err("missing figure must error");
    assert_eq!(err.code, ErrorCode::NotFound);
}

#[test]
fn mixed_series_dispersion_in_methods_report_and_legacy_preflight_notice() {
    use curvebook_doc::{ColumnDesignHint, ColumnTable, DescriptiveSpec, ErrorBarMetric, ErrorBarSpec, FigureStyle, GraphSheet, WhiskerMethod};
    use curvebook_engine::methods_report::ReportScope;

    let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 3, 5).expect("col");
    col.data_sets[0].title = String::from("Ctrl");
    col.data_sets[1].title = String::from("Drug");
    col.data_sets[2].title = String::from("Box");
    for r in 0..5 {
        col.data_sets[0].cells[r][0] = Cell::number(r as f64 + 1.0);
        col.data_sets[1].cells[r][0] = Cell::number(r as f64 + 10.0);
        col.data_sets[2].cells[r][0] = Cell::number(r as f64 + 20.0);
    }
    let ds = DataSheet::new("col-mix", "MixData", TableArchetype::Column(col)).expect("ds");
    let spec = AnalysisSpec::new("res-mix", "col-mix", AnalysisKind::DescriptiveStats(DescriptiveSpec::default())).expect("spec");
    let res = curvebook_doc::ResultSheet::new(spec).expect("res");
    let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g-mix"), &ds).expect("gs");
    gs.title = String::from("Mixed Uncertainty");
    gs.spec.series[0].y_error_bars = Some(ErrorBarSpec { metric: ErrorBarMetric::Sd, ..ErrorBarSpec::default() });
    gs.spec.series[1].y_error_bars = Some(ErrorBarSpec { metric: ErrorBarMetric::ConfidenceInterval95, ..ErrorBarSpec::default() });
    gs.spec.series[2].gdo = curvebook_doc::GraphicalDataObject::BoxAndWhisker {
        whiskers: WhiskerMethod::Tukey1_5Iqr,
        show_outliers: true,
        fill_color: curvebook_palette::Rgba8::rgba(100, 120, 160, 180),
        stroke_color: curvebook_palette::Rgba8::rgb(20, 20, 20),
        show_all_points: false,
    };

    let mut doc = ProjectDocument::default();
    doc.add_data_sheet(ds).expect("add ds");
    doc.add_result_sheet(res).expect("add res");
    doc.add_graph_sheet(gs).expect("add gs");
    let mut session = Session::from_document(doc);

    // 1. Methods report names each series' uncertainty rule (FD24).
    let report = generate_methods_report_with_scope(session.document(), &SheetId::new("res-mix"), ReportFormat::PlainText, ReportScope::Methods)
        .expect("methods report");
    assert!(report.contains("Ctrl: SD"), "{report}");
    assert!(report.contains("Drug: 95% CI"), "{report}");
    assert!(report.contains("Box: whiskers: Tukey 1.5"), "{report}");

    // 2. LegacyV1 preflight emits quiet dismissible info notice without failing export or changing scene (FD25).
    session.execute("graph.setSpec", json!({ "sheet_id": "g-mix", "spec": { "figure_style": FigureStyle::legacy_v1() } })).expect("set legacy");
    let pf = session.execute("graph.preflightCheck", json!({ "sheet_id": "g-mix" })).expect("preflight");
    assert_eq!(pf.payload["passed"], json!(true));
    let issues = pf.payload["issues"].as_array().expect("issues");
    assert!(issues.iter().any(|i| i["code"] == "legacy_missing_dispersion_label" && i["severity"] == "info"), "{issues:?}");
    session.execute("graph.dismissAdvisory", json!({ "sheet_id": "g-mix", "code": "legacy_missing_dispersion_label" })).expect("dismiss");
    let pf_after = session.execute("graph.preflightCheck", json!({ "sheet_id": "g-mix" })).expect("preflight after");
    assert!(pf_after.payload["issues"].as_array().expect("issues").iter().all(|i| i["code"] != "legacy_missing_dispersion_label"), "{pf_after:?}");
}

#[test]
fn roc_direction_scope_engine_and_apparent_logistic_report_wording() {
    let mut session = Session::new();
    let mut col = ColumnTable::new(ColumnDesignHint::default(), 2, 5).unwrap();
    for (c, (title, vals)) in [("Ctrl", [2.0, 4.0, 4.0, 6.0, 8.0]), ("Case", [1.0, 2.0, 4.0, 5.0, 7.0])].into_iter().enumerate() {
        col.data_sets[c].title = String::from(title);
        for (r, v) in vals.into_iter().enumerate() {
            col.data_sets[c].cells[r][0] = Cell::number(v);
        }
    }
    let mut doc = session.document().clone();
    doc.add_data_sheet(DataSheet::new("roc-ds", "Scores", TableArchetype::Column(col)).unwrap()).unwrap();
    let mut xy = XyTable::new(SubcolumnMode::Single, 1, 10).unwrap();
    xy.data_sets[0].title = String::from("Outcome");
    for (r, (x, y)) in [(0.0, 0.0), (1.0, 0.0), (2.0, 0.0), (3.0, 1.0), (4.0, 0.0), (5.0, 1.0), (6.0, 0.0), (7.0, 1.0), (8.0, 1.0), (9.0, 1.0)]
        .into_iter()
        .enumerate()
    {
        xy.x_cells[r][0] = Cell::number(x);
        xy.data_sets[0].cells[r][0] = Cell::number(y);
    }
    doc.add_data_sheet(DataSheet::new("log-ds", "Logistic", TableArchetype::Xy(xy)).unwrap()).unwrap();
    session = Session::from_document(doc);

    session
        .execute(
            "analysis.run",
            json!({ "sheet_id": "roc-lo", "source_sheet_id": "roc-ds", "kind": "roc", "abnormal_direction": "lower_is_positive", "evaluation_scope": "apparent_in_sample", "prespecified_cutpoint": 4.0 }),
        )
        .unwrap();
    let rs_lo = session.document().result_sheet(&SheetId::new("roc-lo")).unwrap();
    assert!(rs_lo.lookup_scalar("AUC Std. Error", None).is_none() && rs_lo.lookup_scalar("P value (vs. 0.5)", None).is_none());
    let md_roc = generate_methods_report(session.document(), &SheetId::new("roc-lo"), ReportFormat::Markdown).unwrap();
    assert!(md_roc.contains("lower score values indicate the positive/abnormal group"), "got: {md_roc}");
    assert!(md_roc.contains("apparent in-sample scores"), "got: {md_roc}");
    assert!(md_roc.contains("cutpoint <= 4"), "got: {md_roc}");
    assert!(
        session
            .execute("analysis.run", json!({ "sheet_id": "bad", "source_sheet_id": "roc-ds", "kind": "roc", "abnormal_direction": "sideways" }))
            .is_err()
    );

    session.execute("analysis.run", json!({ "sheet_id": "log-res", "source_sheet_id": "log-ds", "kind": "simple_logistic" })).unwrap();
    let md_log = generate_methods_report(session.document(), &SheetId::new("log-res"), ReportFormat::Markdown).unwrap();
    assert!(md_log.contains("apparent in-sample ROC AUC (inferential DeLong CI and P omitted)"), "got: {md_log}");
}

#[test]
fn result_generate_report_include_audit_bundles_welch_anova_and_preserves_default() -> Result<(), Box<dyn std::error::Error>> {
    let mut session = Session::new();

    // 1. Primary 3-group table with a documented exclusion (triggers AUDIT-12: exclusion without sensitivity check).
    session.execute(
        "sheet.createData",
        json!({ "sheet_id": "welch-ds", "title": "Cytokine Response", "kind": "column", "cols": 3, "rows": 6, "auto_graph": false }),
    )?;
    session.execute("table.setGroupTitles", json!({ "sheet_id": "welch-ds", "titles": ["Vehicle", "Low Dose", "High Dose"] }))?;
    for (col_idx, vals) in
        [[10.1, 11.4, 9.8, 10.6, 11.0, 10.3], [14.2, 15.5, 13.9, 14.8, 15.1, 42.0], [21.4, 22.6, 20.9, 21.8, 22.1, 21.5]].iter().enumerate()
    {
        for (row_idx, &v) in vals.iter().enumerate() {
            session.execute("table.setCell", json!({ "sheet_id": "welch-ds", "row": row_idx, "col": col_idx, "value": v }))?;
        }
    }
    session.execute(
        "table.excludeCellsWithReason",
        json!({
            "sheet_id": "welch-ds",
            "coords": [{ "row": 5, "col": 1, "subcol": 0 }],
            "reason_tag": "sample_quality",
            "note": "Hemolyzed sample"
        }),
    )?;
    session.execute(
        "stats.run",
        json!({
            "sheet_id": "res-welch-audit",
            "source_sheet_id": "welch-ds",
            "kind": "welch_anova",
            "multiplicity": "games_howell"
        }),
    )?;

    // 2. Unrelated clean 3-group table + Welch ANOVA in the same project to verify sheet-scoped audit filtering.
    session.execute(
        "sheet.createData",
        json!({ "sheet_id": "clean-ds", "title": "Clean Control Cohort", "kind": "column", "cols": 3, "rows": 6, "auto_graph": false }),
    )?;
    session.execute("table.setGroupTitles", json!({ "sheet_id": "clean-ds", "titles": ["Ctrl", "Mid", "Max"] }))?;
    for (col_idx, vals) in
        [[10.1, 11.4, 9.8, 10.6, 11.0, 10.3], [13.2, 14.5, 12.9, 13.8, 14.1, 13.6], [18.4, 17.6, 19.2, 18.8, 17.9, 18.5]].iter().enumerate()
    {
        for (row_idx, &v) in vals.iter().enumerate() {
            session.execute("table.setCell", json!({ "sheet_id": "clean-ds", "row": row_idx, "col": col_idx, "value": v }))?;
        }
    }
    session.execute(
        "stats.run",
        json!({
            "sheet_id": "res-welch-clean",
            "source_sheet_id": "clean-ds",
            "kind": "welch_anova",
            "multiplicity": "games_howell"
        }),
    )?;

    let (undo_before, redo_before, dirty_before) = (session.undo_depth(), session.redo_depth(), session.is_dirty());

    // 3. `include_audit: true` on the sheet with an exclusion + audit trigger.
    let audit_out = session.execute(
        "result.generateReport",
        json!({
            "result_sheet_id": "res-welch-audit",
            "format": "markdown",
            "scope": "full",
            "include_audit": true
        }),
    )?;
    assert!(!audit_out.mutated, "result.generateReport must remain read-only");
    assert_eq!((session.undo_depth(), session.redo_depth(), session.is_dirty()), (undo_before, redo_before, dirty_before));
    assert_eq!(audit_out.payload["include_audit"], json!(true));

    let audit_out_repeat = session.execute(
        "result.generateReport",
        json!({
            "result_sheet_id": "res-welch-audit",
            "format": "markdown",
            "scope": "full",
            "include_audit": true
        }),
    )?;
    assert_eq!(audit_out.payload["report"], audit_out_repeat.payload["report"], "report output must be deterministic");

    let md = audit_out.payload["report"].as_str().ok_or("missing report text")?;
    assert!(md.starts_with("# CurveBook Analysis Summary \u{2014} "), "missing summary header:\n{md}");
    assert!(md.contains("Welch") && md.contains("Games"), "missing executed Welch/Games-Howell method:\n{md}");
    assert!(md.contains("95%"), "missing 95% confidence settings/CIs:\n{md}");
    assert!(md.contains("Vehicle") && md.contains("Low Dose") && md.contains("High Dose"), "missing group accounting:\n{md}");
    assert!(md.contains("n = 6") || md.contains("| 6 |"), "missing group n accounting:\n{md}");
    assert!(md.contains("n = 5") || md.contains("| 5 |"), "missing excluded group n=5 accounting:\n{md}");
    assert!(md.contains("Hemolyzed sample"), "missing exclusion reason:\n{md}");
    assert!(md.contains("95% CI") || md.contains("CI"), "missing 95% CI table column:\n{md}");
    assert!(md.contains("P value") || md.contains("Adj. P") || md.contains("p ="), "missing numeric P values:\n{md}");
    assert!(md.contains("## Assumption and Quality Diagnostics"), "missing assumption checklist:\n{md}");
    assert!(md.contains("## Pre-flight Audit Notices"), "missing audit notices section:\n{md}");
    assert!(md.contains("AUDIT-12"), "expected sheet-scoped AUDIT-12 finding:\n{md}");
    assert!(md.contains(env!("CARGO_PKG_VERSION")), "missing CARGO_PKG_VERSION:\n{md}");

    // 4. Clean sheet in the same project gets the clean notice and does NOT leak AUDIT-12 from the other sheet.
    let clean_out = session.execute(
        "result.generateReport",
        json!({
            "result_sheet_id": "res-welch-clean",
            "format": "markdown",
            "scope": "full",
            "include_audit": true
        }),
    )?;
    let clean_md = clean_out.payload["report"].as_str().ok_or("missing clean report text")?;
    assert!(clean_md.contains("## Pre-flight Audit Notices"), "missing audit section on clean sheet:\n{clean_md}");
    assert!(clean_md.contains("No pre-flight audit notices for this result."), "expected clean notice:\n{clean_md}");
    assert!(!clean_md.contains("AUDIT-12"), "unrelated AUDIT-12 must not leak into clean sheet:\n{clean_md}");

    // 5. `include_audit: false` and omitted `include_audit` preserve prior behavior identically.
    let omitted_out =
        session.execute("result.generateReport", json!({ "result_sheet_id": "res-welch-audit", "format": "markdown", "scope": "full" }))?;
    let false_out = session.execute(
        "result.generateReport",
        json!({ "result_sheet_id": "res-welch-audit", "format": "markdown", "scope": "full", "include_audit": false }),
    )?;
    assert_eq!(omitted_out.payload["report"], false_out.payload["report"], "explicit default must match omitted");
    let baseline =
        generate_methods_report_with_scope(session.document(), &SheetId::new("res-welch-audit"), ReportFormat::Markdown, ReportScope::FullReport)?;
    assert_eq!(omitted_out.payload["report"].as_str(), Some(baseline.as_str()));
    assert!(!baseline.contains("## Pre-flight Audit Notices"));
    assert!(!baseline.starts_with("# CurveBook Analysis Summary"));

    // 6. Plain and LaTeX formats also honor `include_audit: true` cleanly (Pitfall #37).
    let plain_out =
        session.execute("result.generateReport", json!({ "result_sheet_id": "res-welch-audit", "format": "plain", "include_audit": true }))?;
    let plain_txt = plain_out.payload["report"].as_str().ok_or("missing plain report")?;
    assert!(plain_txt.contains("Pre-flight Audit Notices") && plain_txt.contains("AUDIT-12"), "plain audit:\n{plain_txt}");

    let latex_out =
        session.execute("result.generateReport", json!({ "result_sheet_id": "res-welch-audit", "format": "latex", "include_audit": true }))?;
    let latex_txt = latex_out.payload["report"].as_str().ok_or("missing latex report")?;
    assert!(latex_txt.contains("\\subsection*{Pre-flight Audit Notices}") && latex_txt.contains("AUDIT-12"), "latex audit:\n{latex_txt}");

    // 7. Unknown keys are rejected with BadInput (Pitfall #37).
    let err = session
        .execute("result.generateReport", json!({ "result_sheet_id": "res-welch-audit", "include_audits": true }))
        .expect_err("unknown key must fail");
    assert_eq!(err.code, ErrorCode::BadInput);

    Ok(())
}
