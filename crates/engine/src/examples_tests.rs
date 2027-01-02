use super::*;
use curvebook_doc::{BracketLabelMode, MultiplicityMethod, OneWayMethod, ResultStatus, SheetId};

#[test]
fn all_ten_examples_build_clean_in_starter_and_complete_modes() {
    assert_eq!(EXAMPLE_PROJECTS.len(), 10, "expected 10 canonical workflow examples");
    for spec in EXAMPLE_PROJECTS {
        assert_eq!(ExampleProjectId::from_slug(spec.slug), Some(spec.id), "slug round-trip for {}", spec.slug);

        let starter = build_example_session_with_mode(spec.id, ExampleOpenMode::StarterData)
            .unwrap_or_else(|e| panic!("starter build failed for {}: {e}", spec.slug));
        assert!(!starter.is_dirty(), "starter {} must start clean", spec.slug);
        assert!(starter.file_path().is_none(), "starter {} must be untitled", spec.slug);
        assert_eq!(starter.document().active_sheet_id.as_ref().map(SheetId::as_str), Some("data-1"));
        assert!(!starter.document().data_sheets.is_empty(), "starter {} must have data-1", spec.slug);
        assert!(starter.document().result_sheets.is_empty(), "starter {} must not pre-run analyses", spec.slug);

        let complete = build_example_session_with_mode(spec.id, ExampleOpenMode::CompleteProject)
            .unwrap_or_else(|e| panic!("complete build failed for {}: {e}", spec.slug));
        assert!(!complete.is_dirty(), "complete {} must start clean", spec.slug);
        assert!(complete.file_path().is_none(), "complete {} must be untitled", spec.slug);
        assert!(!complete.document().result_sheets.is_empty(), "complete {} must have result sheets", spec.slug);
        for rs in &complete.document().result_sheets {
            assert!(matches!(rs.status, ResultStatus::UpToDate), "complete {} result `{}` must be UpToDate", spec.slug, rs.title());
        }
    }
}

#[test]
fn dose_response_4pl_example_builds_clean_and_refits_on_edit() {
    let mut session = build_example_session(ExampleProjectId::DoseResponse4pl).expect("4PL example recipe should succeed");
    assert!(!session.is_dirty());
    assert_eq!(session.document().active_sheet_id.as_ref().map(SheetId::as_str), Some("graph-1"));

    let res = session.document().result_sheets.first().expect("4PL result sheet must exist");
    let res_id = res.id.clone();
    assert!(matches!(res.status, ResultStatus::UpToDate));
    assert_eq!(res.fitted_curves.len(), 2);
    assert!(res.fitted_curves.iter().all(|c| c.converged));

    let find_log_ic50 = |session: &Session, ds_idx: usize| -> f64 {
        let rs = session.document().result_sheet(&res_id).expect("4PL result sheet must exist");
        rs.scalars
            .iter()
            .find(|s| s.data_set_index == Some(ds_idx) && s.key.eq_ignore_ascii_case("LogIC50"))
            .map(|s| s.value)
            .expect("LogIC50 scalar must be present")
    };

    let ic50_a_before = find_log_ic50(&session, 0);
    let ic50_b_before = find_log_ic50(&session, 1);
    assert!((-8.5..=-7.9).contains(&ic50_a_before), "Compound A LogIC50 near -8.2, got {ic50_a_before}");
    assert!((-7.4..=-6.8).contains(&ic50_b_before), "Compound B LogIC50 near -7.1, got {ic50_b_before}");

    session
        .execute("table.setCell", json!({ "sheet_id": "data-1", "row": 4, "col": 0, "subcol": 0, "value": 92.0 }))
        .expect("live cell edit must succeed");
    let ic50_a_after = find_log_ic50(&session, 0);
    assert!((ic50_a_after - ic50_a_before).abs() > 0.05);
}

#[test]
fn kaplan_meier_survival_example_builds_clean_and_recomputes_on_edit() {
    let mut session = build_example_session(ExampleProjectId::KaplanMeierSurvival).expect("KM example recipe should succeed");
    assert!(!session.is_dirty());
    let res_id = session.document().result_sheets.first().expect("KM result sheet").id.clone();
    let find_p = |s: &Session| -> f64 {
        s.document()
            .result_sheet(&res_id)
            .expect("KM result")
            .scalars
            .iter()
            .find(|sc| sc.key == "Log-rank P value")
            .map(|sc| sc.value)
            .expect("Log-rank P value")
    };
    let p_before = find_p(&session);
    assert!(p_before > 0.0 && p_before < 0.05, "expected significant log-rank P, got {p_before}");

    session.execute("table.setCell", json!({ "sheet_id": "data-1", "row": 0, "col": 0, "subcol": 0, "value": 0 })).expect("live edit");
    let p_after = find_p(&session);
    assert!((p_after - p_before).abs() > 1e-4);
}

#[test]
fn tutorial_expected_summary_scalars_match_engine_outputs() {
    // One-Way Welch ANOVA + Games-Howell
    let anova = build_example_session(ExampleProjectId::OneWayAnovaTukey).expect("ANOVA");
    let rs = anova.document().result_sheets.first().expect("ANOVA result");
    match &rs.analysis.kind {
        AnalysisKind::OneWayAnova(spec) => {
            assert_eq!(spec.method, OneWayMethod::WelchAnova, "OneWayAnova example must use WelchAnova");
            assert_eq!(spec.multiplicity.method, MultiplicityMethod::GamesHowell, "OneWayAnova example must use GamesHowell");
        }
        other => panic!("expected OneWayAnova, got {other:?}"),
    }
    let w_stat = rs.scalars.iter().find(|s| s.key == "Welch W").map(|s| s.value).expect("ANOVA Welch W");
    let p_val = rs.scalars.iter().find(|s| s.key == "Welch P value").map(|s| s.value).expect("ANOVA Welch P value");
    assert!(w_stat > 200.0 && p_val < 1e-4, "expected strong Welch ANOVA effect, got W={w_stat}, P={p_val}");
    let gs = anova.document().graph_sheets.first().expect("ANOVA graph");
    assert_eq!(gs.spec.comparisons.len(), rs.pairwise_comparisons.len(), "all pairwise comparisons should be bracketed");
    assert!(gs.spec.comparisons.iter().all(|b| b.label_mode == BracketLabelMode::NumericPOrQ), "brackets must use NumericPOrQ");

    // qPCR Tidy Calculated (Welch t-test on dCt)
    let qpcr = build_example_session(ExampleProjectId::QpcrTidyCalculated).expect("qPCR");
    let qpcr_rs = qpcr.document().result_sheets.first().expect("qPCR result");
    let qpcr_p = qpcr_rs.scalars.iter().find(|s| s.key == "PValue").map(|s| s.value).expect("qPCR Welch PValue");
    assert!(qpcr_p < 0.001, "expected significant qPCR dCt Welch t-test, got P={qpcr_p}");

    // Two-Group Welch t-test
    let tg = build_example_session(ExampleProjectId::TwoGroupComparison).expect("TwoGroup");
    let rs = tg.document().result_sheets.first().expect("TwoGroup result");
    let p_val = rs.scalars.iter().find(|s| s.key == "PValue").map(|s| s.value).expect("Welch PValue");
    assert!(p_val < 0.001, "expected significant Welch t-test, got P={p_val}");

    // Linear Regression
    let lr = build_example_session(ExampleProjectId::LinearRegressionEquation).expect("LinearReg");
    let rs = lr.document().result_sheets.first().expect("LinearReg result");
    let r2 = rs.scalars.iter().find(|s| s.key.eq_ignore_ascii_case("R squared") || s.key == "R^2").map(|s| s.value);
    assert!(r2.is_none_or(|v| v > 0.99), "expected high calibration R^2, got {r2:?}");

    // Publication Figure Layout
    let lay = build_example_session(ExampleProjectId::PublicationFigureLayout).expect("Layout");
    assert_eq!(lay.document().active_sheet_id.as_ref().map(SheetId::as_str), Some("layout-1"));
    assert_eq!(lay.document().layout_sheets.len(), 1);

    // Contingency & ROC
    let cr = build_example_session(ExampleProjectId::ContingencyAndRoc).expect("Contingency+ROC");
    assert_eq!(cr.document().result_sheets.len(), 2);
    let or_val = cr.document().result_sheets[0].scalars.iter().find(|s| s.key == "Odds ratio").map(|s| s.value).expect("OR");
    assert!((or_val - 6.1515).abs() < 0.01, "expected OR ~6.1515, got {or_val}");
    let auc_val = cr.document().result_sheets[1].scalars.iter().find(|s| s.key == "Area under ROC curve (AUC)").map(|s| s.value).expect("ROC AUC");
    assert!((auc_val - 0.96).abs() < 0.005, "expected AUC ~0.96, got {auc_val}");

    // Nested t-test
    let nt = build_example_session(ExampleProjectId::NestedTTest).expect("Nested");
    let nt_rs = nt.document().result_sheets.first().expect("Nested result");
    let nt_df = nt_rs.scalars.iter().find(|s| s.key == "Group denominator df").map(|s| s.value).expect("Nested df");
    assert!((nt_df - 4.0).abs() < 0.01, "expected Nested df=4, got {nt_df}");
    let nt_p = nt_rs.scalars.iter().find(|s| s.key == "P value (groups)").map(|s| s.value).expect("Nested P");
    assert!((nt_p - 0.0024).abs() < 0.001, "expected Nested P ~0.0024, got {nt_p}");
}
