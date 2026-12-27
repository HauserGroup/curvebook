use super::*;
use curvebook_doc::{Cell, VariableColumn, VariableRole, VariableSource};
use curvebook_testkit::oracle::CaseFile;

#[test]
fn cif_pointwise_ci_matches_wald_and_choudhury_log_log_and_handles_boundaries() {
    // Plain Wald interval: 0.35 +/- 1.96 * 0.05 = (0.252, 0.448).
    let (w_lo, w_hi) = cif_pointwise_ci(0.35, 0.05, 1.96, false);
    assert!((w_lo - 0.252).abs() < 1e-14, "w_lo={w_lo}");
    assert!((w_hi - 0.448).abs() < 1e-14, "w_hi={w_hi}");
    assert!(w_lo > 0.0 && w_lo < 0.35 && 0.35 < w_hi && w_hi < 1.0);

    // Complementary log-log interval (Choudhury 2002): verified against independent R 4.6.1
    // `survival::survfit(..., conf.type = "log-log")` oracles on `S = 1 - I`.
    let oracles =
        CaseFile::from_json_str("crates/stats-survival/tests/oracles/cif_loglog_ci.json", include_str!("../tests/oracles/cif_loglog_ci.json"))
            .expect("valid R 4.6.1 CIF log-log CI oracle file");
    for case_id in ["cif_loglog_pointwise_04_006", "cif_loglog_survfit_n10"] {
        let case = oracles.case(case_id).expect("expected oracle case");
        let cif = case.input_f64(&oracles.file, "cif").expect("cif");
        let se = case.input_f64(&oracles.file, "se").expect("se");
        let z = case.input_f64(&oracles.file, "z").expect("z");
        let (ll_lo, ll_hi) = cif_pointwise_ci(cif, se, z, true);
        oracles.assert_case(case_id, &[("ci_lower", ll_lo.into()), ("ci_upper", ll_hi.into())]);
        assert!(ll_lo > 0.0 && ll_lo < cif && cif < ll_hi && ll_hi < 1.0);
    }

    // Near-zero CIF: Wald clamps at 0.0 while log-log stays strictly positive.
    let (near_w_lo, _) = cif_pointwise_ci(0.02, 0.05, 1.96, false);
    let (near_ll_lo, near_ll_hi) = cif_pointwise_ci(0.02, 0.05, 1.96, true);
    assert_eq!(near_w_lo, 0.0);
    assert!(near_ll_lo > 0.0 && near_ll_lo < 0.02 && near_ll_hi < 1.0);

    // Degenerate boundaries: zero SE, boundary CIFs, and NaN.
    assert_eq!(cif_pointwise_ci(0.4, 0.0, 1.96, true), (0.4, 0.4));
    assert_eq!(cif_pointwise_ci(0.0, 0.05, 1.96, true), (0.0, 0.0));
    assert_eq!(cif_pointwise_ci(1.0, 0.05, 1.96, true), (1.0, 1.0));
    let (nan_lo, nan_hi) = cif_pointwise_ci(f64::NAN, 0.05, 1.96, true);
    assert!(nan_lo.is_nan() && nan_hi.is_nan());
}

#[test]
fn mv_column_is_numeric_candidate_rejects_categorical_and_label_columns() {
    let make_col = |role: VariableRole, cells: Vec<Cell>| VariableColumn {
        title: String::from("col"),
        role,
        role_inferred: false,
        source: VariableSource::Entered,
        level_order: Default::default(),
        cells: cells.into(),
        display_decimals: None,
    };

    // Continuous and Calculated columns are always numeric candidates.
    assert!(mv_column_is_numeric_candidate(&make_col(VariableRole::Continuous, vec![Cell::number(1.0)])));
    assert!(mv_column_is_numeric_candidate(&make_col(VariableRole::Continuous, vec![])));
    assert!(mv_column_is_numeric_candidate(&make_col(VariableRole::Calculated, vec![])));

    // Categorical and Label columns are never numeric candidates, whether text-only, empty, or numeric.
    assert!(!mv_column_is_numeric_candidate(&make_col(VariableRole::Categorical, vec![Cell::text("A")])));
    assert!(!mv_column_is_numeric_candidate(&make_col(VariableRole::Categorical, vec![])));
    assert!(!mv_column_is_numeric_candidate(&make_col(VariableRole::Categorical, vec![Cell::number(1.0)])));
    assert!(!mv_column_is_numeric_candidate(&make_col(VariableRole::Label, vec![Cell::text("ID1")])));
    assert!(!mv_column_is_numeric_candidate(&make_col(VariableRole::Label, vec![])));
}

#[test]
fn gray_k_sample_test_rejects_excessive_covariance_work() {
    let obs: Vec<CompetingRiskObservation> =
        (1..=35).map(|j| CompetingRiskObservation { time: j as f64, status: CompetingRiskStatus::PrimaryEvent }).collect();
    let groups: Vec<_> = (0..200_usize).map(|g| (format!("G{g}"), obs.clone())).collect();
    let err = gray_k_sample_test(&groups, CompetingRiskStatus::PrimaryEvent, 0.0).expect_err("oversized k^3 * m must be rejected");
    assert!(matches!(err, StatsError::InvalidParameter { name: "gray_covariance_work", .. }));
}
