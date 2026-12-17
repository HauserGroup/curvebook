use super::*;
use curvebook_math::linalg::{DenseMatrix, cholesky};

#[test]
fn max_abs_linear_predictor_computes_exact_inf_norm_and_edge_cases() {
    let subjects = vec![
        OrderedCoxSubject { time: 1.0, event: true, x: vec![1.0, -2.0], orig_idx: 0 },
        OrderedCoxSubject { time: 2.0, event: false, x: vec![-3.0, 1.0], orig_idx: 1 },
        OrderedCoxSubject { time: 3.0, event: true, x: vec![0.5, 4.0], orig_idx: 2 },
    ];
    let beta = [2.0, -1.5];
    // Linear predictors: 5.0, -7.5, -5.0 => max |eta| = 7.5.
    let norm = max_abs_linear_predictor(&subjects, &beta);
    assert!((norm - 7.5).abs() < 1e-14, "got {norm}");

    // Homogeneity: scaling beta by -3.0 triples the supremum norm.
    let scaled = [-6.0, 4.5];
    assert!((max_abs_linear_predictor(&subjects, &scaled) - 22.5).abs() < 1e-14);

    // Zero coefficient vector and empty subject slice yield 0.0.
    assert_eq!(max_abs_linear_predictor(&subjects, &[0.0, 0.0]), 0.0);
    assert_eq!(max_abs_linear_predictor(&[], &beta), 0.0);
}

#[test]
fn matrix_pivots_well_conditioned_accepts_spd_and_rejects_ill_conditioned_or_degenerate() {
    // Well-conditioned 2x2 SPD Hessian: [[4, 2], [2, 5]], Cholesky pivots are 2 and 2.
    let good_flat = [4.0, 2.0, 2.0, 5.0];
    let good_mat = DenseMatrix::from_row_major(2, 2, good_flat.to_vec()).unwrap();
    let good_chol = cholesky(&good_mat).unwrap();
    assert!(matrix_pivots_well_conditioned(&good_chol, &good_flat, 2));

    // Near-singular 2x2 SPD matrix: [[1, 1 - 1e-12], [1 - 1e-12, 1]].
    // Cholesky succeeds with piv_1^2 ≈ 2e-12 < 1e-10 * diag_1, so it must be rejected.
    let off = 1.0 - 1.0e-12;
    let ill_flat = [1.0, off, off, 1.0];
    let ill_mat = DenseMatrix::from_row_major(2, 2, ill_flat.to_vec()).unwrap();
    let ill_chol = cholesky(&ill_mat).unwrap();
    assert!(!matrix_pivots_well_conditioned(&ill_chol, &ill_flat, 2));

    // Degenerate zero or non-finite diagonal entries must be rejected.
    assert!(!matrix_pivots_well_conditioned(&good_chol, &[4.0, 2.0, 2.0, 0.0], 2));
    assert!(!matrix_pivots_well_conditioned(&good_chol, &[4.0, 2.0, 2.0, f64::NAN], 2));
}
