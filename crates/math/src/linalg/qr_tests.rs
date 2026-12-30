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

#[test]
fn qr_and_pivoted_qr_reconstruct_a_and_detect_collinearity() {
    use super::{parameter_dependencies, qr, qr_col_pivoted, solve_linear_least_squares};
    use crate::linalg::matrix::DenseMatrix;

    let a = DenseMatrix::from_row_major(
        4,
        3,
        vec![
            1.0, 2.0, 3.0, //
            4.0, 5.0, 6.0, //
            7.0, 8.0, 10.0, //
            2.0, 1.0, 0.0,
        ],
    )
    .unwrap();
    let uqr = qr(&a).unwrap();
    let q = uqr.thin_q().unwrap();
    let r = uqr.r().unwrap();
    let recon = q.matmul(&r).unwrap();
    for i in 0..4 {
        for j in 0..3 {
            assert!((recon.entry(i, j) - a.entry(i, j)).abs() < 1e-14);
        }
    }

    // Exact collinear column: col 2 == 2 * col 0 + col 1.
    let sing = DenseMatrix::from_row_major(
        5,
        3,
        vec![
            1.0, 1.0, 3.0, //
            2.0, 0.0, 4.0, //
            3.0, -1.0, 5.0, //
            4.0, 2.0, 10.0, //
            5.0, 3.0, 13.0,
        ],
    )
    .unwrap();
    let pqr = qr_col_pivoted(&sing).unwrap();
    assert_eq!(pqr.rank(), 2);
    assert!(!pqr.is_full_rank());
    assert_eq!(pqr.aliased_columns().len(), 1);

    // Fallback least-squares must succeed without dividing by zero or panicking!
    let y = [4.0, 4.0, 4.0, 12.0, 16.0];
    let (sol, _cov) = solve_linear_least_squares(&sing, &y).unwrap();
    assert_eq!(sol.rank, 2);
    assert!(sol.rss < 1e-24);

    let deps = parameter_dependencies(&a).unwrap();
    assert_eq!(deps.len(), 3);
    assert!(deps.iter().all(|&d| (0.0..1.0).contains(&d)));
}

#[test]
fn unpivoted_qr_handles_leading_zero_column_rank_and_refinement_stays_finite() {
    use super::{qr, qr_col_pivoted};
    use crate::linalg::matrix::DenseMatrix;

    let leading_zero = DenseMatrix::from_row_major(2, 2, vec![0.0, 1.0, 0.0, 2.0]).unwrap();
    let uqr = qr(&leading_zero).unwrap();
    assert_eq!(uqr.rank(), 1);
    assert!(!uqr.is_full_rank());
    assert_eq!(uqr.aliased_columns(), vec![0]);

    let q = uqr.full_q().unwrap();
    let r = uqr.r().unwrap();
    let recon = q.matmul(&r).unwrap();
    for i in 0..2 {
        for j in 0..2 {
            assert!((recon.entry(i, j) - leading_zero.entry(i, j)).abs() < 1e-14);
        }
    }
    let basic = uqr.solve_basic(&[3.0, 6.0]).unwrap();
    assert!(basic.iter().all(|v| v.is_finite()));
    assert_eq!(basic[0], 0.0);

    let pqr = qr_col_pivoted(&leading_zero).unwrap();
    assert_eq!(pqr.rank(), 1);
    assert_eq!(pqr.aliased_columns(), vec![0]);
}

#[test]
fn pivoted_qr_workspace_matches_qr_col_pivoted_across_reuses() {
    use super::qr_col_pivoted;
    use crate::linalg::matrix::DenseMatrix;

    let mut ws = super::PivotedQrWorkspace::with_capacity(8, 4);
    let mut out = Vec::new();
    let cases: &[(&[f64], usize, usize, &[f64])] = &[
        // Full-rank Vandermonde-like system
        (&[1.0, -1.0, 1.0, 1.0, -0.5, 0.25, 1.0, 0.0, 0.0, 1.0, 0.5, 0.25, 1.0, 1.0, 1.0], 5, 3, &[2.1, 1.2, 0.9, 1.4, 2.7]),
        // Rank-deficient system
        (&[1.0, 2.0, 3.0, 1.0, 4.0, 5.0, 1.0, 6.0, 7.0, 1.0, 8.0, 9.0], 4, 3, &[4.0, 6.0, 8.0, 10.0]),
        // Larger dimensions exceeding initial capacity
        (
            &[
                1.0, 0.1, 0.01, 0.001, 1.0, 0.2, 0.04, 0.008, 1.0, 0.4, 0.16, 0.064, 1.0, 0.7, 0.49, 0.343, 1.0, 0.9, 0.81, 0.729, 1.0, 1.1, 1.21,
                1.331, 1.0, 1.5, 2.25, 3.375, 1.0, 2.0, 4.0, 8.0, 1.0, 2.5, 6.25, 15.625,
            ],
            9,
            4,
            &[1.0, 1.5, 2.3, 3.1, 4.0, 5.2, 7.8, 11.4, 17.0],
        ),
    ];
    for &(data, m, n, b) in cases {
        let mat = DenseMatrix::from_row_major(m, n, data.to_vec()).unwrap();
        let pqr = qr_col_pivoted(&mat).unwrap();
        let expected = pqr.solve_basic(b).unwrap();

        super::qr_col_pivoted_into(m, n, data, &mut ws).unwrap();
        assert_eq!(ws.rank(), pqr.rank());
        assert_eq!(ws.permutation(), pqr.permutation());
        ws.solve_basic_into(b, &mut out).unwrap();
        assert_eq!(out.len(), expected.len());
        for (&got, &exp) in out.iter().zip(expected.iter()) {
            assert!((got - exp).abs() <= 1e-14, "got={got} vs exp={exp}");
        }
    }
}

#[test]
fn qr_rank_and_default_tol_handle_subnormal_matrices_without_underflow() {
    use super::{qr, qr_col_pivoted};
    use crate::linalg::matrix::DenseMatrix;

    let s = 1e-315_f64;
    let rank1 = DenseMatrix::from_row_major(2, 2, vec![s, 1.5 * s, 3.0 * s, 4.5 * s]).unwrap();
    let pqr = qr_col_pivoted(&rank1).unwrap();
    assert!(pqr.default_tol() > 0.0, "pivoted QR subnormal default_tol underflowed to 0.0");
    assert_eq!(pqr.rank(), 1);

    let uqr = qr(&rank1).unwrap();
    assert!(uqr.default_tol() > 0.0, "unpivoted QR subnormal default_tol underflowed to 0.0");
    assert_eq!(uqr.rank(), 1);

    let full = DenseMatrix::from_row_major(2, 2, vec![s, 0.0, 0.0, s]).unwrap();
    assert_eq!(qr_col_pivoted(&full).unwrap().rank(), 2);

    let tiny = f64::from_bits(1);
    let one_ulp = DenseMatrix::from_row_major(2, 2, vec![tiny, 0.0, 0.0, 0.0]).unwrap();
    assert_eq!(qr_col_pivoted(&one_ulp).unwrap().rank(), 1);
}

/// Condition-number vs. observed error audit for QR, pivoted QR, SVD, and Cholesky.
/// Builds `A = U * diag(sigma) * V^T` using deterministic Householder orthogonal factors
/// with prescribed condition numbers `kappa in {1e2, 1e6, 1e10}` and verifies QR/SVD achieve
/// `O(kappa * eps)` forward error rather than `O(kappa^2 * eps)` normal-equations collapse.
#[test]
fn linalg_solvers_track_condition_number_without_kappa_squared_loss() {
    use crate::linalg::{cholesky, svd};

    let householder = |v: &[f64]| -> DenseMatrix {
        let n = v.len();
        let norm2: f64 = v.iter().map(|x| x * x).sum();
        let mut h = DenseMatrix::identity(n).unwrap();
        for i in 0..n {
            for j in 0..n {
                let val = h.get(i, j).unwrap() - 2.0 * v[i] * v[j] / norm2;
                h.set_in_bounds(i, j, val);
            }
        }
        h
    };
    let u = householder(&[1.0, -2.0, 3.0, -1.5, 2.5, -0.5]);
    let v = householder(&[2.0, 1.0, -1.5, 0.75]);
    let x_true = [1.25_f64, -0.75, 2.5, -1.0];
    let x_norm = x_true.iter().map(|x| x * x).sum::<f64>().sqrt();

    for &kappa in &[1e2_f64, 1e6, 1e10] {
        let sigmas = [1.0, kappa.powf(-1.0 / 3.0), kappa.powf(-2.0 / 3.0), 1.0 / kappa];
        let mut a = DenseMatrix::zeros(6, 4).unwrap();
        for i in 0..6 {
            for j in 0..4 {
                let mut sum = 0.0;
                for (k, &sigma) in sigmas.iter().enumerate() {
                    sum += u.get(i, k).unwrap() * sigma * v.get(j, k).unwrap();
                }
                a.set_in_bounds(i, j, sum);
            }
        }
        let b = a.matvec(&x_true).unwrap();
        let b_norm = b.iter().map(|y| y * y).sum::<f64>().sqrt();

        let check_solution = |label: &str, x_hat: &[f64]| {
            let err = x_hat.iter().zip(&x_true).map(|(a, b)| (a - b).powi(2)).sum::<f64>().sqrt() / x_norm;
            let ax = a.matvec(x_hat).unwrap();
            let res = ax.iter().zip(&b).map(|(r, y)| (r - y).powi(2)).sum::<f64>().sqrt() / (x_norm + b_norm);
            let fwd_bound = 200.0 * kappa * f64::EPSILON;
            assert!(res <= 1e-13, "{label} @ kappa={kappa:e}: residual={res:e}");
            assert!(err <= fwd_bound, "{label} @ kappa={kappa:e}: fwd_err={err:e} > bound={fwd_bound:e}");
        };

        let x_qr = qr(&a).unwrap().solve_basic(&b).unwrap();
        check_solution("qr", &x_qr);
        let x_pqr = qr_col_pivoted(&a).unwrap().solve_basic(&b).unwrap();
        check_solution("qr_col_pivoted", &x_pqr);
        let x_svd = svd(&a).unwrap().solve_least_squares(&b, Some(1e-14)).unwrap();
        check_solution("svd", &x_svd);

        // Cholesky on SPD matrix `G = V * diag(s) * V^T` with condition number `kappa`.
        if kappa <= 1e10 {
            let mut g = DenseMatrix::zeros(4, 4).unwrap();
            for i in 0..4 {
                for j in 0..4 {
                    let mut sum = 0.0;
                    for (k, &sigma) in sigmas.iter().enumerate() {
                        sum += v.get(i, k).unwrap() * sigma * v.get(j, k).unwrap();
                    }
                    g.set_in_bounds(i, j, sum);
                }
            }
            let rhs = g.matvec(&x_true).unwrap();
            let x_chol = cholesky(&g).unwrap().solve(&rhs).unwrap();
            let err = x_chol.iter().zip(&x_true).map(|(a, b)| (a - b).powi(2)).sum::<f64>().sqrt() / x_norm;
            assert!(err <= 200.0 * kappa * f64::EPSILON, "cholesky @ kappa={kappa:e}: fwd_err={err:e} > bound={:e}", 200.0 * kappa * f64::EPSILON);
        }
    }
}
