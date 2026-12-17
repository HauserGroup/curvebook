use super::{is_borderline_singular_cov, qr, qr_col_pivoted};
use crate::linalg::matrix::DenseMatrix;

#[test]
fn pivoted_qr_dimensions_full_rank_and_rank_with_tol() {
    // 5 x 3 full-rank diagonal-padded matrix with distinct singular/diagonal scales: 10, 1e-3, 1e-8.
    let a = DenseMatrix::from_row_major(
        5,
        3,
        vec![
            10.0, 0.0, 0.0, //
            0.0, 1e-3, 0.0, //
            0.0, 0.0, 1e-8, //
            0.0, 0.0, 0.0, //
            0.0, 0.0, 0.0,
        ],
    )
    .unwrap();
    let pqr = qr_col_pivoted(&a).unwrap();
    assert_eq!(pqr.nrows(), 5);
    assert_eq!(pqr.ncols(), 3);
    assert!(pqr.is_full_rank());
    assert_eq!(pqr.rank(), 3);
    assert_eq!(pqr.rank_with_tol(1e-12), 3);
    assert_eq!(pqr.rank_with_tol(1e-5), 2);
    assert_eq!(pqr.rank_with_tol(1e-1), 1);
    assert_eq!(pqr.rank_with_tol(20.0), 0);

    // Unpivoted QR also reports exact dimensions and full rank on the same matrix.
    let uqr = qr(&a).unwrap();
    assert_eq!(uqr.nrows(), 5);
    assert_eq!(uqr.ncols(), 3);
    assert!(uqr.is_full_rank());
    assert_eq!(uqr.rank_with_tol(1e-5), 2);

    // Rank-deficient 4 x 3 matrix (col 2 = col 0 + col 1): is_full_rank must be false.
    let deficient = DenseMatrix::from_row_major(
        4,
        3,
        vec![
            1.0, 0.0, 1.0, //
            0.0, 1.0, 1.0, //
            1.0, 1.0, 2.0, //
            2.0, -1.0, 1.0,
        ],
    )
    .unwrap();
    let pqr_def = qr_col_pivoted(&deficient).unwrap();
    assert_eq!(pqr_def.nrows(), 4);
    assert_eq!(pqr_def.ncols(), 3);
    assert!(!pqr_def.is_full_rank());
    assert_eq!(pqr_def.rank(), 2);
}

#[test]
fn is_borderline_singular_cov_detects_ill_conditioned_and_nonfinite_diagonals() {
    // Well-conditioned covariance I_3 with small qr_tol -> false.
    let eye = DenseMatrix::identity(3).unwrap();
    assert!(!is_borderline_singular_cov(&eye, 1e-12, 3));

    // Huge diagonal variance triggers borderline singularity: sqrt(1e26) * 1e-12 * 3 = 30 >= 0.5 -> true.
    let mut huge = DenseMatrix::identity(3).unwrap();
    huge.set_in_bounds(1, 1, 1e26);
    assert!(is_borderline_singular_cov(&huge, 1e-12, 3));

    // Exact threshold check: p = 2, qr_tol = 0.1 => sqrt(v) * 0.2 >= 0.5 <=> v >= 6.25.
    let mut below = DenseMatrix::identity(2).unwrap();
    below.set_in_bounds(0, 0, 6.0);
    assert!(!is_borderline_singular_cov(&below, 0.1, 2));
    let mut above = DenseMatrix::identity(2).unwrap();
    above.set_in_bounds(0, 0, 6.5);
    assert!(is_borderline_singular_cov(&above, 0.1, 2));

    // Negative, NaN, and infinite diagonals must always be flagged singular.
    for bad in [-1.0, f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        let mut cov = DenseMatrix::identity(2).unwrap();
        cov.set_in_bounds(1, 1, bad);
        assert!(is_borderline_singular_cov(&cov, 1e-12, 2), "bad diag={bad} must be flagged");
    }
}

#[test]
fn pivoted_qr_workspace_with_capacity_clamps_extreme_dimensions() {
    for (rows, cols) in [(usize::MAX, 1), (1, usize::MAX), (usize::MAX, usize::MAX)] {
        let mut ws = super::PivotedQrWorkspace::with_capacity(rows, cols);
        assert_eq!(ws.nrows(), 0);
        assert_eq!(ws.ncols(), 0);
        // Workspace remains usable after clamping hostile pre-allocation hints.
        super::qr_col_pivoted_into(2, 2, &[1.0, 0.0, 0.0, 2.0], &mut ws).unwrap();
        assert_eq!(ws.rank(), 2);
        let mut out = Vec::new();
        ws.solve_basic_into(&[3.0, 8.0], &mut out).unwrap();
        assert!((out[0] - 3.0).abs() < 1e-14);
        assert!((out[1] - 4.0).abs() < 1e-14);
    }
}
