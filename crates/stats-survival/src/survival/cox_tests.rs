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

#[test]
fn schoenfeld_schur_fallback_matmul_matches_exact_schur_complement() {
    // Construct two cluster terms whose summed `I_bb` is singular (rank 1, non-SPD) so
    // `cholesky(&i_bb_mat)` fails and the `DenseMatrix::matmul` fallback branch executes.
    // g = 1.0 and g = 3.0 -> g_mean = 2.0, gc = -1.0 and +1.0.
    // info_0 = [[1, 1], [1, 1]], info_1 = [[2, 2], [2, 2]] -> I_bb = [[3, 3], [3, 3]] (singular),
    // I_tb = [[1, 1], [1, 1]], I_tt = [[3, 3], [3, 3]].
    // With cov_beta = [[0.5, 0.0], [0.0, 0.25]]:
    // I_tb * cov_beta * I_tb = [[1,1],[1,1]] * [[0.5,0],[0,0.25]] * [[1,1],[1,1]] = [[0.75, 0.75], [0.75, 0.75]].
    // Thus I_score = [[2.25, 2.25], [2.25, 2.25]]; wait: make I_tt distinct along diagonals via a 3rd term?
    // Even simpler: use non-collinear I_tt with singular I_bb via negative/zero diagonal:
    // info_0 = [[2, 0], [0, 0]], info_1 = [[0, 0], [0, 0]]? No, make info_0 = [[2, 0], [0, 0]] at g=1
    // and info_1 = [[4, 0], [0, 0]] at g=3 -> I_bb = [[6, 0], [0, 0]] (singular!), I_tb = [[2, 0], [0, 0]],
    // I_tt = [[6, 0], [0, 0]]. With cov_beta = [[0.25, 0.1], [0.1, 0.5]]:
    // I_tb * cov_beta * I_tb = [[1.0, 0.0], [0.0, 0.0]] -> I_score = [[5.0, 0.0], [0.0, 0.0]].
    // u_score = -1 * [1.0, 0.0] + 1 * [3.0, 0.0] = [2.0, 0.0] -> z0^2 = 4.0 / 5.0 = 0.8, global = 0.8.
    let terms = vec![
        ClusterEventTerms { d: 1, g: 1.0, r_sum: vec![1.0, 0.0], info_k: vec![2.0, 0.0, 0.0, 0.0] },
        ClusterEventTerms { d: 1, g: 3.0, r_sum: vec![3.0, 0.0], info_k: vec![4.0, 0.0, 0.0, 0.0] },
    ];
    let cov = DenseMatrix::from_row_major(2, 2, vec![0.25, 0.1, 0.1, 0.5]).unwrap();
    let (ps, global_chi2) = schoenfeld_schur_score_tests(&terms, &cov, 2.0, 2).unwrap();
    let expected_chi2 = 0.8_f64;
    let expected_p0 = curvebook_math::dist::chi2_sf(expected_chi2, 1.0).unwrap();
    assert!((global_chi2 - expected_chi2).abs() < 1e-12, "global_chi2={global_chi2}");
    assert!((ps[0] - expected_p0).abs() < 1e-12, "ps[0]={} vs {}", ps[0], expected_p0);
    assert!(ps[1].is_nan(), "CB-1627 zero-variance covariate Schoenfeld P must be NaN, got {}", ps[1]);
}

#[test]
fn cox_score_stat_and_p_maps_failed_solve_to_nan() {
    // CB-1545: Exercise the production `cox_score_stat_and_p` helper directly with a failing solve.
    let (chi2, p) = cox_score_stat_and_p(&[f64::NAN], &[1.0], 1).expect("helper returns Ok((NaN, NaN))");
    assert!(chi2.is_nan() && p.is_nan(), "expected (NaN, NaN), got ({chi2}, {p})");
    // Valid 1x1 score test: grad = 2, info = 4 -> chi2 = 1.0, P = chi2_sf(1.0, 1.0).
    let (ok_chi2, ok_p) = cox_score_stat_and_p(&[4.0], &[2.0], 1).expect("valid 1x1 score");
    // oracle: exact analytical score statistic u^2 / I = 4 / 4 = 1.0.
    assert!((ok_chi2 - 1.0).abs() < 1e-12);
    assert!((ok_p - curvebook_math::dist::chi2_sf(1.0, 1.0).unwrap()).abs() < 1e-12);
}
