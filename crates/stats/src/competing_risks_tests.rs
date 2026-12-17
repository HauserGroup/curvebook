use super::*;
use curvebook_doc::{Cell, VariableColumn, VariableRole, VariableSource};

#[test]
fn cif_pointwise_ci_matches_wald_and_choudhury_log_log_and_handles_boundaries() {
    // Plain Wald interval: 0.35 +/- 1.96 * 0.05 = (0.252, 0.448).
    let (w_lo, w_hi) = cif_pointwise_ci(0.35, 0.05, 1.96, false);
    assert!((w_lo - 0.252).abs() < 1e-14, "w_lo={w_lo}");
    assert!((w_hi - 0.448).abs() < 1e-14, "w_hi={w_hi}");
    assert!(w_lo > 0.0 && w_lo < 0.35 && 0.35 < w_hi && w_hi < 1.0);

    // Complementary log-log interval (Choudhury 2002): strictly in (0, 1) and contains point estimate.
    let cif = 0.4;
    let se = 0.06;
    let z = 1.96;
    let (ll_lo, ll_hi) = cif_pointwise_ci(cif, se, z, true);
    let one_minus = 1.0 - cif;
    let se_ll = se / (one_minus * (-one_minus.ln()));
    let exp_lo = 1.0 - one_minus.powf((-z * se_ll).exp());
    let exp_hi = 1.0 - one_minus.powf((z * se_ll).exp());
    assert!((ll_lo - exp_lo).abs() < 1e-14, "ll_lo={ll_lo}, exp_lo={exp_lo}");
    assert!((ll_hi - exp_hi).abs() < 1e-14, "ll_hi={ll_hi}, exp_hi={exp_hi}");
    assert!(ll_lo > 0.0 && ll_lo < cif && cif < ll_hi && ll_hi < 1.0);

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
