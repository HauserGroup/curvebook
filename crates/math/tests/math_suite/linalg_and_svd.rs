//! Linear algebra, SVD, QR/Cholesky, solver, and numerical stability invariants.

use curvebook_math::dist::{ncchi2_cdf, ncchi2_sf, ncf_cdf, ncf_sf, nct_cdf, nct_sf, norm_cdf};
use curvebook_math::pvalue::{p_value_stars, p_value_stars_at_alpha};
use curvebook_math::special::gamma;
use curvebook_math::{
    DenseMatrix, DeterministicRng, MathError, PValueFormat, cholesky, noncentral_chi2_ci, noncentral_f_ci, noncentral_t_ci, qr_col_pivoted,
    solve_linear_least_squares, svd, sym_eigen,
};
use curvebook_testkit::assert_close as assert_near;

fn assert_svd_invariants(a: &DenseMatrix, expected_rank: usize, label: &str) {
    let s = svd(a).unwrap_or_else(|e| panic!("{label}: svd failed: {e}"));
    let k = a.nrows().min(a.ncols());
    assert_eq!(s.rank(), expected_rank, "{label}: unexpected rank (sigmas={:?})", s.singular_values);

    let utu = s.u.transpose().matmul(&s.u).unwrap();
    let vtv = s.v.transpose().matmul(&s.v).unwrap();
    for i in 0..k {
        for j in 0..k {
            let exp = if i == j { 1.0 } else { 0.0 };
            assert!((utu.get(i, j).unwrap() - exp).abs() < 1e-12, "{label}: U^T U [{i},{j}] = {}", utu.get(i, j).unwrap());
            assert!((vtv.get(i, j).unwrap() - exp).abs() < 1e-12, "{label}: V^T V [{i},{j}] = {}", vtv.get(i, j).unwrap());
        }
    }

    let mut u_sigma = s.u.clone();
    for r in 0..a.nrows() {
        for (j, &sj) in s.singular_values.iter().enumerate().take(k) {
            u_sigma.set(r, j, u_sigma.get(r, j).unwrap() * sj).unwrap();
        }
    }
    let recon = u_sigma.matmul(&s.v.transpose()).unwrap();
    let scale = a.frobenius_norm().max(1.0);
    for r in 0..a.nrows() {
        for c in 0..a.ncols() {
            assert!(
                (recon.get(r, c).unwrap() - a.get(r, c).unwrap()).abs() < 1e-12 * scale,
                "{label}: recon[{r},{c}]={} vs actual={}",
                recon.get(r, c).unwrap(),
                a.get(r, c).unwrap()
            );
        }
    }

    // Moore-Penrose pseudoinverse axioms:
    //   1) A A+ A = A
    //   2) A+ A A+ = A+
    //   3) (A A+)^T = A A+
    //   4) (A+ A)^T = A+ A
    let a_pinv = s.pseudoinverse(None).unwrap();
    let a_apinv = a.matmul(&a_pinv).unwrap();
    let apinv_a = a_pinv.matmul(a).unwrap();
    let a_apinv_a = a_apinv.matmul(a).unwrap();
    let apinv_a_apinv = apinv_a.matmul(&a_pinv).unwrap();
    let pinv_scale = a_pinv.frobenius_norm().max(1.0);
    let left_proj_scale = a_apinv.frobenius_norm().max(1.0);
    let right_proj_scale = apinv_a.frobenius_norm().max(1.0);

    for r in 0..a.nrows() {
        for c in 0..a.ncols() {
            assert!((a_apinv_a.get(r, c).unwrap() - a.get(r, c).unwrap()).abs() < 1e-10 * scale, "{label}: MP1 A A+ A [{r},{c}] mismatch");
        }
    }
    for r in 0..a_pinv.nrows() {
        for c in 0..a_pinv.ncols() {
            assert!(
                (apinv_a_apinv.get(r, c).unwrap() - a_pinv.get(r, c).unwrap()).abs() < 1e-10 * pinv_scale,
                "{label}: MP2 A+ A A+ [{r},{c}] mismatch"
            );
        }
    }
    for r in 0..a_apinv.nrows() {
        for c in 0..a_apinv.ncols() {
            assert!(
                (a_apinv.get(r, c).unwrap() - a_apinv.get(c, r).unwrap()).abs() < 1e-10 * left_proj_scale,
                "{label}: MP3 (A A+)^T == A A+ [{r},{c}] mismatch"
            );
        }
    }
    for r in 0..apinv_a.nrows() {
        for c in 0..apinv_a.ncols() {
            assert!(
                (apinv_a.get(r, c).unwrap() - apinv_a.get(c, r).unwrap()).abs() < 1e-10 * right_proj_scale,
                "{label}: MP4 (A+ A)^T == A+ A [{r},{c}] mismatch"
            );
        }
    }
}

fn assert_qr_invariants(a: &DenseMatrix, expected_rank: usize, label: &str) {
    let qr = qr_col_pivoted(a).unwrap_or_else(|e| panic!("{label}: qr_col_pivoted failed: {e}"));
    let r_mat = qr.r().unwrap();
    let thin_q = qr.thin_q().unwrap();
    let full_q = qr.full_q().unwrap();
    let perm = qr.permutation();

    // 1. Orthogonality: thin_Q^T thin_Q = I_k and full_Q^T full_Q = I_m.
    for (tag, q) in [("thin_Q", &thin_q), ("full_Q", &full_q)] {
        let qtq = q.transpose().matmul(q).unwrap();
        for i in 0..qtq.nrows() {
            for j in 0..qtq.ncols() {
                let exp = if i == j { 1.0 } else { 0.0 };
                assert!((qtq.get(i, j).unwrap() - exp).abs() < 1e-12, "{label}: {tag}^T {tag} [{i},{j}] = {}", qtq.get(i, j).unwrap());
            }
        }
    }

    // 2. Upper-triangularity of R and pivoted reconstruction Q R = A P.
    for r in 0..r_mat.nrows() {
        for c in 0..r.min(r_mat.ncols()) {
            assert!(r_mat.get(r, c).unwrap().abs() < 1e-12, "{label}: R[{r},{c}] not zero below diagonal");
        }
    }
    let recon = thin_q.matmul(&r_mat).unwrap();
    let scale = a.frobenius_norm().max(1.0);
    for r in 0..a.nrows() {
        for (c, &orig_c) in perm.iter().enumerate() {
            assert!(
                (recon.get(r, c).unwrap() - a.get(r, orig_c).unwrap()).abs() < 1e-12 * scale,
                "{label}: (Q R)[{r},{c}]={} vs (A P)[{r},{c}]={}",
                recon.get(r, c).unwrap(),
                a.get(r, orig_c).unwrap()
            );
        }
    }

    // 3. Expected rank and aliased-column count.
    assert_eq!(qr.aliased_columns().len(), a.ncols().saturating_sub(expected_rank), "{label}: unexpected aliased column count");
}

#[test]
fn qr_col_pivoted_orthogonality_reconstruction_and_rank_deficiency_invariance() {
    // Full-rank tall (6x3), wide rank-3 (3x5), and rank-deficient 6x6 effect-coded [A, A].
    let tall = DenseMatrix::from_row_major(
        6,
        3,
        vec![
            1.0, 2.0, -1.0, //
            2.0, -1.0, 3.0, //
            -1.5, 0.5, 2.0, //
            3.0, 1.0, 0.5, //
            0.5, -2.5, 1.5, //
            -2.0, 3.0, -0.5,
        ],
    )
    .unwrap();
    let wide = DenseMatrix::from_row_major(
        3,
        5,
        vec![
            1.0, 0.0, 2.0, 1.0, -1.0, //
            0.0, 1.0, 1.0, 2.0, 3.0, //
            1.0, 1.0, 3.0, 0.0, 2.0,
        ],
    )
    .unwrap();
    let a_rows = [[1.0_f64, 1.0, 0.0], [1.0, 1.0, 0.0], [1.0, 0.0, 1.0], [1.0, 0.0, 1.0], [1.0, -1.0, -1.0], [1.0, -1.0, -1.0]];
    let rank_def = DenseMatrix::from_row_major(6, 6, a_rows.iter().flat_map(|r| r.iter().chain(r.iter()).copied()).collect()).unwrap();

    for (name, mat, rank) in [("tall_6x3", &tall, 3_usize), ("wide_3x5", &wide, 3_usize), ("rank_def_6x6", &rank_def, 3_usize)] {
        assert_qr_invariants(mat, rank, name);

        // Scaling invariance of orthogonality, reconstruction, and detected rank.
        for scale in [1e-6_f64, -3.5, 1e6] {
            let scaled = DenseMatrix::from_row_major(mat.nrows(), mat.ncols(), mat.as_slice().iter().map(|&v| v * scale).collect()).unwrap();
            assert_qr_invariants(&scaled, rank, &format!("{name}_scale_{scale:e}"));
        }

        // Column-permutation invariance of detected rank.
        let mut perm_cols: Vec<usize> = (0..mat.ncols()).rev().collect();
        let mut permuted = DenseMatrix::zeros(mat.nrows(), mat.ncols()).unwrap();
        for r in 0..mat.nrows() {
            for (c_out, &c_in) in perm_cols.iter().enumerate() {
                permuted.set(r, c_out, mat.get(r, c_in).unwrap()).unwrap();
            }
        }
        assert_qr_invariants(&permuted, rank, &format!("{name}_col_reversed"));
        perm_cols.rotate_left(1);
        for r in 0..mat.nrows() {
            for (c_out, &c_in) in perm_cols.iter().enumerate() {
                permuted.set(r, c_out, mat.get(r, c_in).unwrap()).unwrap();
            }
        }
        assert_qr_invariants(&permuted, rank, &format!("{name}_col_rotated"));
    }
}

fn assert_aliased_zeroed(sol_coeffs: &[f64], cov: &DenseMatrix, aliased: &[usize], p: usize) {
    for &al in aliased {
        assert_eq!(sol_coeffs.get(al).copied(), Some(0.0));
        for k in 0..p {
            assert_eq!(cov.get(al, k).unwrap(), 0.0);
            assert_eq!(cov.get(k, al).unwrap(), 0.0);
        }
    }
}

#[test]
fn audit_64_duplicate_and_scaled_columns_match_basic_qr() {
    let xs: Vec<f64> = (0..10).map(|i| 0.1 + 0.5 * (i as f64)).collect();
    let ys: Vec<f64> = xs.iter().enumerate().map(|(i, &x)| 1.0 + 2.0 * x + 0.01 * ((7 * i) as f64).sin()).collect();

    let x_ref = DenseMatrix::from_row_major(10, 2, xs.iter().flat_map(|&x| [1.0, x]).collect()).unwrap();
    let (sol_ref, cov_ref) = solve_linear_least_squares(&x_ref, &ys).unwrap();
    assert_eq!(sol_ref.rank, 2);

    for scale_dup in [1.0_f64, 1000.0, 1e-4] {
        let x_dup = DenseMatrix::from_row_major(10, 3, xs.iter().flat_map(|&x| [1.0, x, scale_dup * x]).collect()).unwrap();
        let (sol, cov) = solve_linear_least_squares(&x_dup, &ys).unwrap();

        let mut x_scaled = DenseMatrix::zeros(10, 3).unwrap();
        let mut scales = [1.0_f64; 3];
        for (j, slot) in scales.iter_mut().enumerate() {
            let nrm = x_dup.col_norm2(j);
            *slot = nrm;
            for r in 0..10 {
                x_scaled.set(r, j, x_dup.get(r, j).unwrap() / nrm).unwrap();
            }
        }
        let basic_scaled = qr_col_pivoted(&x_scaled).unwrap().solve_basic(&ys).unwrap();

        assert_eq!(sol.rank, 2);
        assert_eq!(sol.aliased_columns, vec![2], "scale={scale_dup}: expected col 2 aliased");
        assert_eq!(sol.df_residual, 8);
        assert!((sol.rss - sol_ref.rss).abs() < 1e-12);
        assert_aliased_zeroed(&sol.coefficients, &cov, &[2], 3);
        assert!((sol.coefficients[0] - sol_ref.coefficients[0]).abs() < 1e-12);
        assert!((sol.coefficients[1] - sol_ref.coefficients[1]).abs() < 1e-12);
        for (j, &sj) in scales.iter().enumerate() {
            assert!((sol.coefficients[j] - basic_scaled[j] / sj).abs() < 1e-12);
        }
        if (scale_dup - 1.0).abs() == 0.0 {
            let basic_raw = qr_col_pivoted(&x_dup).unwrap().solve_basic(&ys).unwrap();
            for j in 0..3 {
                assert!((sol.coefficients[j] - basic_raw[j]).abs() < 1e-12);
            }
        }
        for i in 0..2 {
            for j in 0..2 {
                assert!((cov.get(i, j).unwrap() - cov_ref.get(i, j).unwrap()).abs() < 1e-12);
            }
        }
    }
}

#[test]
fn audit_64_effect_coded_six_by_six_matches_unhalved_basic() {
    let a_rows = [[1.0_f64, 1.0, 0.0], [1.0, 1.0, 0.0], [1.0, 0.0, 1.0], [1.0, 0.0, 1.0], [1.0, -1.0, -1.0], [1.0, -1.0, -1.0]];
    let y_eff = [10.0_f64, 11.0, 14.0, 15.5, 20.0, 21.5];
    let x_a = DenseMatrix::from_row_major(6, 3, a_rows.iter().flat_map(|r| r.iter().copied()).collect()).unwrap();
    let (sol_a, cov_a) = solve_linear_least_squares(&x_a, &y_eff).unwrap();

    let x_aa = DenseMatrix::from_row_major(6, 6, a_rows.iter().flat_map(|r| r.iter().chain(r.iter()).copied()).collect()).unwrap();
    let (sol_aa, cov_aa) = solve_linear_least_squares(&x_aa, &y_eff).unwrap();
    assert_eq!(sol_aa.rank, 3);
    assert_eq!(sol_aa.aliased_columns.len(), 3);
    assert_eq!(sol_aa.df_residual, 3);
    assert!((sol_aa.rss - sol_a.rss).abs() < 1e-12);
    assert_aliased_zeroed(&sol_aa.coefficients, &cov_aa, &sol_aa.aliased_columns, 6);
    assert!((sol_aa.coefficients[0] - sol_a.coefficients[0]).abs() < 1e-12);
    assert!((cov_aa.get(0, 0).unwrap() - cov_a.get(0, 0).unwrap()).abs() < 1e-12);
}

#[test]
fn audit_64_zero_and_underdetermined_zeroes_aliased_columns() {
    let zero = DenseMatrix::zeros(4, 3).unwrap();
    let (sol_z, cov_z) = solve_linear_least_squares(&zero, &[1.0, 2.0, 3.0, 4.0]).unwrap();
    assert_eq!(sol_z.rank, 0);
    assert_eq!(sol_z.aliased_columns, vec![0, 1, 2]);
    assert_eq!(sol_z.coefficients, vec![0.0, 0.0, 0.0]);
    assert_eq!(cov_z.frobenius_norm(), 0.0);

    let wide = DenseMatrix::from_row_major(
        3,
        5,
        vec![
            1.0, 0.0, 2.0, 1.0, -1.0, //
            0.0, 1.0, 1.0, 2.0, 3.0, //
            1.0, 1.0, 3.0, 0.0, 2.0,
        ],
    )
    .unwrap();
    let (sol_w, cov_w) = solve_linear_least_squares(&wide, &[5.0, 8.0, 13.0]).unwrap();
    assert_eq!(sol_w.rank, 3);
    assert_eq!(sol_w.aliased_columns.len(), 2);
    assert!(sol_w.rss < 1e-24);
    assert_aliased_zeroed(&sol_w.coefficients, &cov_w, &sol_w.aliased_columns, 5);
}

fn random_permuted_effect_matrix(rng: &mut DeterministicRng, b_sign: f64) -> DenseMatrix {
    let mut eff = DenseMatrix::zeros(6, 6).unwrap();
    for r in 0..6 {
        let lv = r / 2;
        let e1 = match lv {
            0 => 1.0,
            2 => -1.0,
            _ => 0.0,
        };
        let e2 = match lv {
            1 => 1.0,
            2 => -1.0,
            _ => 0.0,
        };
        let row = [1.0, e1, e2, b_sign, b_sign * e1, b_sign * e2];
        for (c, &val) in row.iter().enumerate() {
            eff.set(r, c, val).unwrap();
        }
    }
    let mut cols: Vec<usize> = (0..6).collect();
    rng.shuffle(&mut cols);
    let mut perm_eff = DenseMatrix::zeros(6, 6).unwrap();
    for r in 0..6 {
        for (c_out, &c_in) in cols.iter().enumerate() {
            perm_eff.set(r, c_out, eff.get(r, c_in).unwrap()).unwrap();
        }
    }
    perm_eff
}

fn random_tall_standardized_rank4(rng: &mut DeterministicRng, m: usize) -> DenseMatrix {
    let p = 5_usize;
    let mut raw_cols = vec![vec![0.0_f64; m]; p];
    for col in raw_cols.iter_mut().take(p - 1) {
        for cell in col.iter_mut() {
            *cell = rng.standard_normal();
        }
    }
    let weights = [0.7_f64, -1.3, 0.4, 2.1];
    for r in 0..m {
        let sum: f64 = weights.iter().zip(raw_cols.iter()).map(|(&w, col)| w * col.get(r).copied().unwrap_or(0.0)).sum();
        if let Some(last_col) = raw_cols.last_mut()
            && let Some(cell) = last_col.get_mut(r)
        {
            *cell = sum;
        }
    }
    for col in &mut raw_cols {
        let mean = col.iter().sum::<f64>() / (m as f64);
        for v in col.iter_mut() {
            *v -= mean;
        }
        let norm = col.iter().map(|v| v * v).sum::<f64>().sqrt().max(1.0);
        for v in col.iter_mut() {
            *v /= norm;
        }
    }
    let mut tall = DenseMatrix::zeros(m, p).unwrap();
    for r in 0..m {
        for (c, col) in raw_cols.iter().enumerate() {
            tall.set(r, c, col.get(r).copied().unwrap_or(0.0)).unwrap();
        }
    }
    tall
}

#[test]
fn audit_65_jacobi_svd_converges_on_effect_coded_and_scaled_duplicate_matrices() {
    // 1. Exact 6x6 effect-coded [A, A] matrix from audit #65 (singular values: sqrt(12), sqrt(12), 2, 0, 0, 0).
    let a_rows = [[1.0_f64, 1.0, 0.0], [1.0, 1.0, 0.0], [1.0, 0.0, 1.0], [1.0, 0.0, 1.0], [1.0, -1.0, -1.0], [1.0, -1.0, -1.0]];
    let x_aa = DenseMatrix::from_row_major(6, 6, a_rows.iter().flat_map(|r| r.iter().chain(r.iter()).copied()).collect()).unwrap();
    assert_svd_invariants(&x_aa, 3, "6x6 effect-coded [A, A]");
    let sv_aa = svd(&x_aa).unwrap();
    let sqrt12 = 12.0_f64.sqrt();
    assert!((sv_aa.singular_values[0] - sqrt12).abs() < 1e-13);
    assert!((sv_aa.singular_values[1] - sqrt12).abs() < 1e-13);
    assert!((sv_aa.singular_values[2] - 2.0).abs() < 1e-13);
    for s in &sv_aa.singular_values[3..] {
        assert!(*s < 1e-13, "expected zero trailing singular value, got {s}");
    }

    // 2. 7x3 scaled duplicate matrices (QR-preconditioned path: m = 7 >= 2 * 3).
    let c0 = [1.0_f64, -2.0, 0.5, 3.0, -1.5, 2.0, 0.25];
    let c1 = [0.5_f64, 1.0, -1.0, 0.25, 2.5, -0.5, 1.75];
    for scale in [1.0_f64, -3.5, 1e-6, 1e6] {
        let mut data = Vec::with_capacity(21);
        for r in 0..7 {
            data.push(c0[r]);
            data.push(c1[r]);
            data.push(scale * c0[r]);
        }
        let m7x3 = DenseMatrix::from_row_major(7, 3, data).unwrap();
        assert_svd_invariants(&m7x3, 2, &format!("7x3 scaled duplicate scale={scale}"));
    }
}

#[test]
fn audit_65_jacobi_svd_converges_on_effect_coded_and_tall_sweeps() {
    let mut rng = DeterministicRng::from_seed(0xA0D1_7650);
    for trial in 0..1200 {
        let b_sign = if (trial & 1) == 0 { 1.0 } else { -1.0 };
        let perm_eff = random_permuted_effect_matrix(&mut rng, b_sign);
        assert_svd_invariants(&perm_eff, 3, &format!("effect-coded trial {trial}"));
    }
    for trial in 0..200 {
        let tall = random_tall_standardized_rank4(&mut rng, 20);
        assert_svd_invariants(&tall, 4, &format!("tall standardized trial {trial}"));
    }
}

#[test]
fn audit_82_alpha_aware_significance_stars_and_boundary_consistency() {
    // Audit #82 example: 99% confidence (alpha = 0.01) with P = 0.0369 is "ns".
    assert_eq!(PValueFormat::FourDecimal.stars_at_alpha(0.0369, 0.01), "ns");
    assert_eq!(PValueFormat::FourDecimal.summary_stars_at_alpha(0.0369, 0.01), "ns");
    assert_eq!(p_value_stars_at_alpha(0.0369, 0.01), "ns");

    // Existing fixed-0.05 helpers remain unchanged for downstream chart/UI callers.
    assert_eq!(PValueFormat::FourDecimal.stars(0.0369), "*");
    assert_eq!(p_value_stars(0.0369), "*");

    // Consistent inclusive boundary `p <= alpha`.
    assert_eq!(p_value_stars_at_alpha(0.01, 0.01), "*");
    assert_eq!(p_value_stars_at_alpha(0.010_000_1, 0.01), "ns");
    assert_eq!(p_value_stars_at_alpha(0.002, 0.01), "**");
    assert_eq!(p_value_stars_at_alpha(0.0002, 0.01), "***");
    assert_eq!(p_value_stars_at_alpha(0.00002, 0.01), "****");
    assert_eq!(PValueFormat::Apa.stars_at_alpha(0.00002, 0.01), "***");
    assert_eq!(PValueFormat::Nejm.stars_at_alpha(0.00002, 0.01), "***");

    // Alpha >= 0.05 uses alpha as the `*` gate and keeps standard `0.01/0.001/0.0001` higher tiers.
    assert_eq!(p_value_stars_at_alpha(0.08, 0.10), "*");
    assert_eq!(p_value_stars_at_alpha(0.10, 0.10), "*");
    assert_eq!(p_value_stars_at_alpha(0.11, 0.10), "ns");
    assert_eq!(p_value_stars_at_alpha(0.005, 0.10), "**");
    assert_eq!(p_value_stars_at_alpha(0.0005, 0.10), "***");
    assert_eq!(p_value_stars_at_alpha(0.00005, 0.10), "****");

    // Edge cases & invalid inputs never panic.
    for (p, a) in [(f64::NAN, 0.05), (0.01, f64::NAN), (-0.01, 0.05), (1.01, 0.05), (0.01, 0.0), (0.01, 1.0), (0.01, f64::INFINITY)] {
        assert_eq!(p_value_stars_at_alpha(p, a), "ns");
    }
}

#[test]
fn r1_s01_02_noncentral_f_and_chi2_above_million() {
    // Previously `lambda > 1_000_000` (`k0 > 500_000`) failed/under-converged due to the hardcoded cap.
    let c_1p5e6 = ncf_cdf(600_000.0, 1.0, 10.0, 1_500_000.0).unwrap();
    let c_1p01e6 = ncf_cdf(600_000.0, 1.0, 10.0, 1_010_000.0).unwrap();
    assert_near(c_1p5e6, 0.005_346_01, 1e-4, "ncf_cdf(6e5, 1, 10, 1.5e6)");
    assert_near(c_1p01e6, 0.078_137_22, 1e-3, "ncf_cdf(6e5, 1, 10, 1.01e6)");
    assert_near(c_1p5e6 + ncf_sf(600_000.0, 1.0, 10.0, 1_500_000.0).unwrap(), 1.0, 1e-12, "ncf cdf+sf complement");

    // Noncentral F CI whose upper bound crosses lambda > 1_000_000.
    let (f_lo, f_hi) = noncentral_f_ci(600_000.0, 1.0, 10.0, 95.0).unwrap();
    assert!(f_lo > 0.0 && f_lo < f_hi && f_hi > 1_000_000.0, "expected huge F CI crossing 1e6, got ({f_lo}, {f_hi})");
    assert!((f_hi - 1_229_002.0).abs() / 1_229_002.0 < 1e-3, "unexpected F CI upper bound: {f_hi}");
    assert_near(ncf_sf(600_000.0, 1.0, 10.0, f_lo).unwrap(), 0.025, 1e-6, "ncf CI lower roundtrip");
    assert_near(ncf_cdf(600_000.0, 1.0, 10.0, f_hi).unwrap(), 0.025, 1e-6, "ncf CI upper roundtrip");

    // Smooth handoff across `lambda_half = 1_000_000` (`lambda = 2_000_000`) quadrature switch.
    let ncf_left = ncf_cdf(1_999_999.0, 4.0, 20.0, 1_999_999.9).unwrap();
    let ncf_right = ncf_cdf(1_999_999.0, 4.0, 20.0, 2_000_000.1).unwrap();
    assert!(
        ncf_left > ncf_right && (ncf_left - ncf_right).abs() < 1e-6,
        "ncf seam continuity failed across lambda=2e6: left={ncf_left}, right={ncf_right}"
    );

    let chi_left = ncchi2_cdf(2_000_000.0, 10.0, 1_999_999.9).unwrap();
    let chi_right = ncchi2_cdf(2_000_000.0, 10.0, 2_000_000.1).unwrap();
    assert!(
        chi_left > chi_right && (chi_left - chi_right).abs() < 1e-4,
        "ncchi2 seam continuity failed across lambda=2e6: left={chi_left}, right={chi_right}"
    );
    // Normal check at lambda = 2e6+10: mean = df + lam = 2_000_020, var = 2*df + 4*lam = 8_000_060.
    let chi_2m10 = ncchi2_cdf(2_000_000.0, 10.0, 2_000_010.0).unwrap();
    assert_near(chi_2m10, norm_cdf(-20.0 / (8_000_060.0_f64).sqrt()), 1e-3, "ncchi2(2e6, 10, 2e6+10)");
    assert_near(chi_2m10 + ncchi2_sf(2_000_000.0, 10.0, 2_000_010.0).unwrap(), 1.0, 1e-12, "ncchi2 cdf+sf complement");

    // Very large noncentralities (1e8, 1e12) and CI roundtrip above 2e6.
    // Note: E[num/df1] = (df1 + ncp)/df1; for df1=2, ncp=2.5e6 -> 1.25e6 (below 2e6, above 1e6).
    assert!(ncchi2_cdf(5_000_000.0, 5.0, 4_995_000.0).unwrap() > 0.5);
    assert!(ncchi2_cdf(1e8, 5.0, 1e8 + 1e5).unwrap() < 0.01);
    assert!(ncf_cdf(1_000_000.0, 2.0, 12.0, 2.5e6).unwrap() < 0.5);
    assert!(ncf_cdf(2_000_000.0, 2.0, 12.0, 2.5e6).unwrap() > 0.5);
    assert!(ncf_sf(1_000_000.0, 2.0, 12.0, 2.5e6).unwrap() > 0.5);

    let (c_lo, c_hi) = noncentral_chi2_ci(3_000_000.0, 10.0, 95.0).unwrap();
    assert!(c_lo > 0.0 && c_lo < 3_000_000.0 && 3_000_000.0 < c_hi, "expected chi2 CI enclosing 3e6, got ({c_lo}, {c_hi})");
    assert_near(ncchi2_sf(3_000_000.0, 10.0, c_lo).unwrap(), 0.025, 1e-6, "ncchi2 CI lower roundtrip");
    assert_near(ncchi2_cdf(3_000_000.0, 10.0, c_hi).unwrap(), 0.025, 1e-6, "ncchi2 CI upper roundtrip");
}

#[test]
fn r1_s01_03_sym_eigen_small_scale_matrices() {
    let base_data = vec![4.0, 1.5, -0.5, 1.5, 3.0, 0.75, -0.5, 0.75, 2.0];
    let base = DenseMatrix::from_row_major(3, 3, base_data.clone()).unwrap();
    let eig_unit = sym_eigen(&base).unwrap();

    for scale in [1e-17_f64, 1e-20, 1e-100, -1e-30] {
        let scaled_data: Vec<f64> = base_data.iter().map(|v| v * scale).collect();
        let scaled = DenseMatrix::from_row_major(3, 3, scaled_data).unwrap();
        let eig = sym_eigen(&scaled).unwrap();

        // Check V^T V = I.
        let n = scaled.nrows();
        for i in 0..n {
            for j in 0..n {
                let mut dot = 0.0_f64;
                for r in 0..n {
                    dot += eig.eigenvectors.get(r, i).unwrap() * eig.eigenvectors.get(r, j).unwrap();
                }
                let target = if i == j { 1.0 } else { 0.0 };
                assert!((dot - target).abs() < 1e-12, "scale={scale}: V^T V ({i},{j}) = {dot}");
            }
        }

        // Check reconstruction V D V^T = A relative to ||A||_F.
        let frob_a: f64 = scaled.as_slice().iter().map(|v| v * v).sum::<f64>().sqrt();
        let mut err_sq = 0.0_f64;
        for r in 0..n {
            for c in 0..n {
                let mut rec = 0.0_f64;
                for k in 0..n {
                    rec += eig.eigenvectors.get(r, k).unwrap() * eig.eigenvalues[k] * eig.eigenvectors.get(c, k).unwrap();
                }
                let d = rec - scaled.get(r, c).unwrap();
                err_sq += d * d;
            }
        }
        let rel_err = err_sq.sqrt() / frob_a;
        assert!(rel_err < 1e-12, "scale={scale}: relative reconstruction error {rel_err}");

        // Check descending eigenvalues match scaled reference eigenvalues.
        let mut expected_eigs: Vec<f64> = eig_unit.eigenvalues.iter().map(|v| v * scale).collect();
        expected_eigs.sort_by(|a, b| b.total_cmp(a));
        for (actual, exp) in eig.eigenvalues.iter().zip(&expected_eigs) {
            let rel = (actual - exp).abs() / exp.abs();
            assert!(rel < 1e-11, "scale={scale}: eigenvalue mismatch actual={actual} vs exp={exp}");
        }
    }

    // Exact zero symmetric matrix should succeed cleanly with zero eigenvalues.
    let zero = DenseMatrix::zeros(3, 3).unwrap();
    let eig_zero = sym_eigen(&zero).unwrap();
    assert_eq!(eig_zero.eigenvalues, vec![0.0, 0.0, 0.0]);
}

#[test]
fn r1_s01_04_cholesky_rejects_collinear_gram_and_singular_matrices_across_scales() {
    // Rank-2 design matrix (col 2 == col 0 + col 1) yields exact rank-deficient X^T X.
    let rows = [[1.0_f64, 1.0, 2.0], [2.0, 3.0, 5.0], [4.0, 1.0, 5.0], [3.0, 2.0, 5.0]];
    for scale in [1e-12_f64, 1e-6, 1.0, 1e6, 1e12] {
        let mut xtx = vec![0.0_f64; 9];
        for r in &rows {
            for i in 0..3 {
                for j in 0..3 {
                    xtx[i * 3 + j] += scale * r[i] * r[j];
                }
            }
        }
        let mat = DenseMatrix::from_row_major(3, 3, xtx).unwrap();
        let err = cholesky(&mat).unwrap_err();
        assert!(
            matches!(err, MathError::NotPositiveDefinite { .. }),
            "collinear X^T X at scale {scale} should fail with NotPositiveDefinite, got {err:?}"
        );
    }

    // Zero diagonal / exact semidefinite must be rejected regardless of scale.
    let zero_diag = DenseMatrix::from_row_major(2, 2, vec![1.0, 0.0, 0.0, 0.0]).unwrap();
    assert!(matches!(cholesky(&zero_diag), Err(MathError::NotPositiveDefinite { index: 1, .. })));

    // Tiny machine-roundoff negative/zero-ish pivot relative to max_diag (`1.0`).
    let near_singular = DenseMatrix::from_row_major(2, 2, vec![1.0, 1.0, 1.0, 1.0 + 1e-15]).unwrap();
    assert!(matches!(cholesky(&near_singular), Err(MathError::NotPositiveDefinite { index: 1, .. })));
}

#[test]
fn r1_s01_04_cholesky_scale_invariant_spd_symmetry_and_non_finite() {
    // Truly SPD tiny matrices (below legacy 1e-14 absolute floor) must factorize accurately.
    for scale in [1e-16_f64, 1e-12, 1e160] {
        let a = DenseMatrix::from_row_major(2, 2, vec![4.0 * scale, scale, scale, 4.0 * scale]).unwrap();
        let chol = cholesky(&a).unwrap_or_else(|e| panic!("well-conditioned SPD at scale {scale} failed: {e}"));
        let b = [5.0 * scale, 5.0 * scale];
        let x = chol.solve(&b).unwrap();
        assert!((x[0] - 1.0).abs() < 1e-12 && (x[1] - 1.0).abs() < 1e-12, "solve mismatch at scale {scale}: {x:?}");
    }

    // Asymmetry above 1e-11 * ||A||_F on small scale (1e-12) must fail symmetry check.
    let asym_small = DenseMatrix::from_row_major(2, 2, vec![1e-12, 0.0, 1e-21, 1e-12]).unwrap();
    assert!(matches!(cholesky(&asym_small), Err(MathError::DomainError { name: "symmetry", .. })));

    // Mild numerical asymmetry well within 1e-11 * ||A||_F succeeds cleanly and symmetrizes.
    let tiny_asym = DenseMatrix::from_row_major(2, 2, vec![1e-12, 0.25e-12, 0.25e-12 + 1e-25, 1e-12]).unwrap();
    assert!(cholesky(&tiny_asym).is_ok());

    // Non-finite entries anywhere in A must return DomainError cleanly.
    for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        let bad_diag = DenseMatrix::from_row_major(2, 2, vec![bad, 0.0, 0.0, 1.0]).unwrap();
        assert!(matches!(cholesky(&bad_diag), Err(MathError::DomainError { .. })));

        let bad_off = DenseMatrix::from_row_major(2, 2, vec![1.0, bad, bad, 1.0]).unwrap();
        assert!(matches!(cholesky(&bad_off), Err(MathError::DomainError { .. })));
    }
}

#[test]
fn r1_s01_08_gamma_rejects_negative_infinity_and_poles_with_domain_error() {
    let err = gamma(f64::NEG_INFINITY).unwrap_err();
    assert!(matches!(err, MathError::DomainError { name: "x", value } if value == f64::NEG_INFINITY), "got {err:?}");

    let nan_err = gamma(f64::NAN).unwrap_err();
    assert!(matches!(nan_err, MathError::DomainError { name: "x", value } if value.is_nan()), "got {nan_err:?}");

    for &pole in &[0.0_f64, -0.0, -1.0, -2.0, -10.0, -1e20] {
        let pole_err = gamma(pole).unwrap_err();
        assert!(matches!(pole_err, MathError::DomainError { name: "x", .. }), "pole {pole}: {pole_err:?}");
    }

    let pos_inf = gamma(f64::INFINITY).unwrap();
    assert!(pos_inf.is_infinite() && pos_inf.is_sign_positive(), "gamma(+inf) = {pos_inf}");

    assert!((gamma(0.5).unwrap() - std::f64::consts::PI.sqrt()).abs() < 1e-15);
    assert!((gamma(-0.5).unwrap() - (-2.0 * std::f64::consts::PI.sqrt())).abs() < 1e-14);
    assert!((gamma(-1.5).unwrap() - (4.0 / 3.0 * std::f64::consts::PI.sqrt())).abs() < 1e-14);
}

#[test]
fn r1_s01_01_nct_large_delta_quadrature_and_ci() {
    // R reference integrals:
    // integrate(function(u) pnorm(512.6 * u - 500) * ..., 0, Inf) = 0.4840760
    // integrate(function(u) pnorm(450.0 * u - 448) * ..., 0, Inf) = 0.4483127
    let c1 = nct_cdf(512.6, 10.0, 500.0).unwrap();
    let c2 = nct_cdf(450.0, 10.0, 448.0).unwrap();
    assert_near(c1, 0.484_076_0, 1e-5, "nct_cdf(512.6, 10, 500)");
    assert_near(c2, 0.448_312_7, 1e-5, "nct_cdf(450.0, 10, 448)");

    // Symmetry check for negative t and delta.
    let s1 = nct_cdf(-512.6, 10.0, -500.0).unwrap();
    assert_near(c1 + s1, 1.0, 1e-12, "nct_cdf(-t, df, -delta) = 1 - nct_cdf(t, df, delta)");

    // Smooth continuity across the lambda_half = 1e5 seam (delta = sqrt(200_000) ~= 447.2135955).
    let left_seam = nct_cdf(460.0, 10.0, 447.21).unwrap();
    let right_seam = nct_cdf(460.0, 10.0, 447.22).unwrap();
    assert!(
        (left_seam - right_seam).abs() < 1e-4 && left_seam > right_seam,
        "continuity across lambda_half=1e5 seam failed: left={left_seam}, right={right_seam}"
    );

    // Huge df > 1e6 + large delta avoids ln_gamma / 1 - eu^2 cancellation.
    // Note: at df = 1e8, delta = 500, Var(t*U) = t^2 / (2*df) = 0.001255 contributes measurably!
    let z_1e8 = (501.0_f64 - 500.0) / (1.0_f64 + 501.0 * 501.0 / (2.0 * 1e8)).sqrt();
    assert_near(nct_cdf(500.0, 1e8, 500.0).unwrap(), 0.5, 1e-6, "nct_cdf huge df median");
    assert_near(nct_cdf(501.0, 1e8, 500.0).unwrap(), norm_cdf(z_1e8), 1e-6, "nct_cdf huge df=1e8 +1sd");
    assert_near(nct_cdf(501.0, 1e12, 500.0).unwrap(), norm_cdf(1.0), 1e-7, "nct_cdf huge df=1e12 +1sd");

    // Noncentral t CI roundtrip when upper delta crosses lambda_half > 1e5.
    let (lo, hi) = noncentral_t_ci(300.0, 10.0, 95.0).unwrap();
    assert!(lo < 300.0 && 300.0 < hi, "CI ({lo}, {hi}) must contain observed t = 300.0");
    assert_near(nct_sf(300.0, 10.0, lo).unwrap(), 0.025, 1e-6, "CI lower roundtrip");
    assert_near(nct_cdf(300.0, 10.0, hi).unwrap(), 0.025, 1e-6, "CI upper roundtrip");

    // Even larger t where BOTH CI bounds lie in lambda_half > 1e5.
    let (lo2, hi2) = noncentral_t_ci(1_000.0, 10.0, 95.0).unwrap();
    assert!(lo2 < 1_000.0 && 1_000.0 < hi2, "CI ({lo2}, {hi2}) must contain observed t = 1000.0");
    assert_near(nct_sf(1_000.0, 10.0, lo2).unwrap(), 0.025, 1e-6, "large CI lower roundtrip");
    assert_near(nct_cdf(1_000.0, 10.0, hi2).unwrap(), 0.025, 1e-6, "large CI upper roundtrip");
}

#[test]
fn svd_subnormal_column_returns_finite_singular_values() {
    // CB-705 & CB-796: subnormal column norm must not produce 0.0 * inf = NaN or +inf.
    let m1 = DenseMatrix::from_row_major(2, 2, vec![1.0, 0.0, 0.0, 1e-320]).unwrap();
    let s1 = svd(&m1).unwrap();
    assert!(s1.singular_values.iter().all(|v| v.is_finite()), "s1={:?}", s1.singular_values);
    assert!((s1.singular_values[0] - 1.0).abs() < 1e-12);
    assert!((s1.singular_values[1] - 1e-320).abs() <= 1e-321);

    let m2 = DenseMatrix::from_row_major(2, 2, vec![1.0, 1e-320, 0.0, 1e-320]).unwrap();
    let s2 = svd(&m2).unwrap();
    assert!(s2.singular_values.iter().all(|v| v.is_finite()), "s2={:?}", s2.singular_values);
    assert!((s2.singular_values[0] - 1.0).abs() < 1e-12);

    // Two subnormal columns exercising Jacobi orthogonalization with subnormal norms.
    let m3 = DenseMatrix::from_row_major(2, 2, vec![1e-320, 0.0, 1e-320, 1e-320]).unwrap();
    let s3 = svd(&m3).unwrap();
    assert!(s3.singular_values.iter().all(|v| v.is_finite()), "s3={:?}", s3.singular_values);
}

#[test]
fn pivoted_qr_default_tol_matches_lapack_scale_and_rank_cutoff() {
    // 4 x 3 full-rank matrix scaled by 10 so |R_00| is known and default_tol lies strictly in (0, 1).
    let a = DenseMatrix::from_row_major(4, 3, vec![10.0, 0.0, 0.0, 0.0, 3.0, 0.0, 0.0, 0.0, 2.0, 0.0, 0.0, 0.0]).unwrap();
    let qr = qr_col_pivoted(&a).unwrap();
    let expected_tol = f64::EPSILON * 4.0 * 10.0;
    assert!((qr.default_tol() - expected_tol).abs() <= 1e-15 * expected_tol, "default_tol={} expected={}", qr.default_tol(), expected_tol);
    assert_eq!(qr.rank(), 3);
    assert_eq!(qr.rank_with_tol(qr.default_tol()), qr.rank());

    // Rank-deficient 4 x 3 matrix whose 3rd column is collinear with column 0 up to 1e-16 noise.
    let b = DenseMatrix::from_row_major(4, 3, vec![5.0, 1.0, 10.0, 0.0, 2.0, 0.0, 0.0, 0.0, 1e-16, 0.0, 0.0, 0.0]).unwrap();
    let qr_def = qr_col_pivoted(&b).unwrap();
    assert!(qr_def.default_tol() > 1e-16 && qr_def.default_tol() < 1e-12, "default_tol={}", qr_def.default_tol());
    assert_eq!(qr_def.rank(), 2);
    assert!(!qr_def.is_full_rank());
    assert_eq!(qr_def.rank_with_tol(qr_def.default_tol()), 2);

    // Zero matrix has default_tol == 0.0 and rank 0.
    let z = DenseMatrix::zeros(3, 2).unwrap();
    let qr_z = qr_col_pivoted(&z).unwrap();
    assert_eq!(qr_z.default_tol(), 0.0);
    assert_eq!(qr_z.rank(), 0);
}
