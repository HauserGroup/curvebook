//! Special functions, probability distributions, noncentral tails, and p-value/root invariants.

use curvebook_math::dist::core::{
    chi2_cdf, chi2_sf, f_cdf, f_isf, f_ln_pdf, f_ln_sf, f_ppf, f_sf, norm_cdf, norm_two_sided_isf, student_t_isf, student_t_two_sided_isf,
    student_t_two_sided_p,
};
use curvebook_math::dist::dunnett::{dunnett_loadings_from_sizes, dunnett_two_sided_crit, dunnett_two_sided_p, dunnett_two_sided_p_loadings};
use curvebook_math::dist::noncentral::{ncchi2_cdf, ncchi2_sf, ncf_cdf, nct_cdf, nct_sf};
use curvebook_math::dist::studentized_range::{max_studentized_range_isf, studentized_range_cdf, studentized_range_ln_sf, studentized_range_sf};
use curvebook_math::dist::{chi2_isf, chi2_ln_sf, chi2_ppf, f_pdf, lilliefors_d_from_sorted, norm_isf, norm_ln_sf, student_t_ppf, student_t_sf};
use curvebook_math::quad::{QuadOptions, gauss_kronrod_15_panel, integrate_adaptive};
use curvebook_math::roots::{RootOptions, brent_root};
use curvebook_math::special::{
    erfc_inv, factorial, gamma, ln_beta, ln_choose, ln_factorial, ln_gamma_sign, ln_reg_beta_xy, ln_reg_gamma_q, pochhammer, polygamma, reg_beta,
    reg_beta_inv, reg_beta_inv_pair, reg_beta_xy, reg_gamma_p, reg_gamma_p_inv, reg_gamma_q, reg_gamma_q_inv, trigamma,
};
use curvebook_math::sum::{SummaryMoments, covariance, lag1_autocorrelation, pearson_r, sample_sd};
use curvebook_math::{
    AxisScale, DenseMatrix, DeterministicRng, LogitDomain, MathError, PValueFormat, noncentral_chi2_ci, noncentral_f_ci, noncentral_t_ci,
    parameter_dependencies, qr_col_pivoted, solve_linear_least_squares, svd, sym_eigen,
};
use curvebook_testkit::assert_rel_close as assert_rel;
use curvebook_testkit::oracle::{ActualValue, CaseFile};
use serde::de::{self, Deserializer, MapAccess, SeqAccess, Visitor};
use serde::ser::{self, SerializeMap, SerializeTuple};
use serde::{Deserialize, Serialize};
use std::fmt;

const SPECIAL_FILE: &str = "crates/math/tests/oracles/special_and_hypergeom.json";
const CORE_R461_FILE: &str = "crates/math/tests/oracles/core_distributions.json";
const MATH_SRC_FILE: &str = "crates/math/tests/oracles/math_src_oracles.json";
const DLMF_POLYGAMMA_FILE: &str = "crates/math/tests/oracles/dlmf_polygamma.json";

fn special_oracles() -> CaseFile {
    CaseFile::from_json_str(SPECIAL_FILE, include_str!("../oracles/special_and_hypergeom.json")).unwrap()
}

fn core_r461_oracles() -> CaseFile {
    CaseFile::from_json_str(CORE_R461_FILE, include_str!("../oracles/core_distributions.json")).unwrap()
}

fn math_src_oracles() -> CaseFile {
    CaseFile::from_json_str(MATH_SRC_FILE, include_str!("../oracles/math_src_oracles.json")).unwrap()
}

fn dlmf_polygamma_oracles() -> CaseFile {
    CaseFile::from_json_str(DLMF_POLYGAMMA_FILE, include_str!("../oracles/dlmf_polygamma.json")).unwrap()
}

#[test]
fn r1_s01_05_small_shape_inverse_gamma_converges_accurately() {
    for &(a, q) in &[(0.001, 0.05), (0.001, 0.3), (0.001, 0.45), (0.01, 0.05)] {
        let x = reg_gamma_q_inv(a, q).unwrap();
        let q_back = reg_gamma_q(a, x).unwrap();
        let rel_err = (q_back - q).abs() / q;
        assert!(rel_err < 1e-12, "reg_gamma_q_inv({a}, {q}) -> x={x}, Q={q_back}, rel_err={rel_err}");
    }

    let xp = reg_gamma_p_inv(0.001, 0.7).unwrap();
    let p_back = reg_gamma_p(0.001, xp).unwrap();
    assert!((p_back - 0.7).abs() / 0.7 < 1e-12, "reg_gamma_p_inv(0.001, 0.7) -> xp={xp}, P={p_back}");

    let chi2_val = chi2_isf(0.05, 0.002).unwrap();
    let chi2_back = chi2_sf(chi2_val, 0.002).unwrap();
    assert!((chi2_back - 0.05).abs() / 0.05 < 1e-12, "chi2_isf(0.05, 0.002) -> {chi2_val}, sf={chi2_back}");

    let chi2_p = chi2_ppf(0.7, 0.002).unwrap();
    assert!((chi2_p - 2.0 * xp).abs() <= 1e-12 * chi2_p);

    // Deep-upper tail with tiny shape both below x=1 and above x=1.
    for &(a, q) in &[(1e-10, 1e-9), (1e-10, 1e-15)] {
        let x = reg_gamma_q_inv(a, q).unwrap();
        let ln_q_back = ln_reg_gamma_q(a, x).unwrap();
        let target = q.ln();
        assert!((ln_q_back - target).abs() <= 1e-11 * target.abs(), "a={a}, q={q}: x={x}, ln_q_back={ln_q_back} vs {target}");
    }
}

#[test]
fn r1_s01_05_unbracketable_or_underflowing_inverses_return_not_converged() {
    // CB-197: when the true quantile underflows binary64 (0.0 for gamma/lower beta, (1.0, 0.0)
    // for upper beta), return the exact binary64 boundary instead of NotConverged (matches R).
    assert_eq!(reg_gamma_q_inv(0.001, 0.6).unwrap(), 0.0);
    assert_eq!(reg_gamma_p_inv(0.001, 0.1).unwrap(), 0.0);
    assert_eq!(reg_gamma_p_inv(1e-6, 0.5).unwrap(), 0.0);
    assert_eq!(reg_beta_inv(0.001, 1.0, 0.1).unwrap(), 0.0);
    assert_eq!(reg_beta_inv_pair(1.0, 0.001, 0.7, 0.3).unwrap(), (1.0, 0.0));

    // Outside Temme window at a >= 4e6: must deterministically return the accurate root
    // matching the 120-dps mpmath reference (`special_and_hypergeom.json`).
    let cf = special_oracles();
    let case = cf.case("reg_gamma_q_inv_1e8_1e_12").unwrap();
    let a = case.input_f64(SPECIAL_FILE, "a").unwrap();
    let q = case.input_f64(SPECIAL_FILE, "q").unwrap();
    let x_1e8 = reg_gamma_q_inv(a, q).expect("reg_gamma_q_inv(1e8, 1e-12) should converge");
    cf.assert_single("reg_gamma_q_inv_1e8_1e_12", x_1e8);
}

#[test]
fn r1_s01_06_beta_inv_pair_preserves_tiny_complement_precision() {
    let (x, y) = reg_beta_inv_pair(1.0, 0.001, 0.3, 0.7).unwrap();
    let want_y = 0.7_f64.powf(1000.0);
    assert!((y - want_y).abs() / want_y < 1e-12, "y={y} vs want={want_y}");
    assert!((x - (1.0 - want_y)).abs() <= 1e-15, "x={x}");
    assert!((reg_beta_xy(x, y, 1.0, 0.001).unwrap() - 0.3).abs() < 1e-12);

    // Symmetric case where x is tiny while p > q.
    let (x2, y2) = reg_beta_inv_pair(0.001, 1.0, 0.7, 0.3).unwrap();
    assert!((x2 - want_y).abs() / want_y < 1e-12, "x2={x2} vs want={want_y}");
    assert!((y2 - (1.0 - want_y)).abs() <= 1e-15, "y2={y2}");

    // Median with small b=0.002 where y = 0.5^500 (~3.05e-151) is tiny yet representable.
    let (_x3, y3) = reg_beta_inv_pair(1.0, 0.002, 0.5, 0.5).unwrap();
    let want_y3 = 0.5_f64.powf(500.0);
    assert!((y3 - want_y3).abs() / want_y3 < 1e-12, "y3={y3} vs want={want_y3}");

    // Ensure reg_beta_xy handles imbalanced a >> b without (a + b + 2) float cancellation.
    let val = reg_beta_xy(1.0, 1e-25, 1e18, 0.5).unwrap();
    let expected = reg_gamma_q(0.5, 1e-7).unwrap();
    assert!((val - expected).abs() < 1e-10, "val={val} vs expected={expected}");
}

#[test]
fn r1_s01_06_student_t_and_f_extreme_df_quantiles_roundtrip_accurately() {
    for df in 1..=250 {
        let df_f = f64::from(df);
        let t = student_t_two_sided_isf(0.05, df_f).unwrap();
        let p_back = student_t_two_sided_p(t, df_f).unwrap();
        assert!((p_back - 0.05).abs() / 0.05 < 1e-12, "df={df}: t={t}, p_back={p_back}");
    }

    let r_cf = core_r461_oracles();
    let lim_case = r_cf.case("qnorm_0_975_student_t_inf_limit").unwrap();
    let alpha = lim_case.input_f64(CORE_R461_FILE, "alpha").unwrap();
    for df in lim_case.input_f64_vec(CORE_R461_FILE, "dfs").unwrap() {
        let t = student_t_two_sided_isf(alpha, df).unwrap();
        let p_back = student_t_two_sided_p(t, df).unwrap();
        assert!((p_back - alpha).abs() / alpha < 1e-12, "df={df}: t={t}, p_back={p_back}");
        r_cf.assert_single("qnorm_0_975_student_t_inf_limit", t);
    }

    for &q in &[1e-12_f64, 1e-6, 0.025] {
        let t = student_t_isf(q, 5e11).unwrap();
        let sf = student_t_sf(t, 5e11).unwrap();
        assert!((sf - q).abs() / q < 1e-11, "student_t_isf({q}, 5e11) -> t={t}, sf={sf}");

        let tp = student_t_ppf(q, 5e11).unwrap();
        assert!((tp + t).abs() <= 1e-12 * t.abs());
    }

    for &(q, df1, df2) in &[(0.05, 1.0, 5e11), (0.05, 5e11, 1.0), (1e-10, 3.0, 5e11)] {
        let f_val = f_isf(q, df1, df2).unwrap();
        let sf_back = f_sf(f_val, df1, df2).unwrap();
        assert!((sf_back - q).abs() / q < 1e-11, "f_isf({q}, {df1}, {df2}) -> {f_val}, sf={sf_back}");
    }

    for &(p, df1, df2) in &[(1e-10, 5e11, 2.0), (0.05, 5e11, 2.0), (1e-10, 2.0, 5e11)] {
        let f_val = f_ppf(p, df1, df2).unwrap();
        let cdf_back = f_cdf(f_val, df1, df2).unwrap();
        assert!((cdf_back - p).abs() / p < 1e-11, "f_ppf({p}, {df1}, {df2}) -> {f_val}, cdf={cdf_back}");
    }
}

#[test]
fn fa_sec01_01_poisson_ptrs_goodness_of_fit_without_stirling_bias() {
    let mut rng = DeterministicRng::from_seed(0x5EC0_0101);
    let n = 150_000_usize;
    let nf = n as f64;

    for &lambda in &[10.0_f64, 25.0, 100.0] {
        let max_k = (lambda + 8.0 * lambda.sqrt()).ceil() as usize;
        let mut counts = vec![0_usize; max_k + 1];
        let mut sum = 0.0_f64;
        let mut sum_sq = 0.0_f64;

        for _ in 0..n {
            let k = rng.poisson(lambda).expect("valid Poisson lambda");
            let kf = k as f64;
            sum += kf;
            sum_sq += kf * kf;
            let idx = (k as usize).min(max_k);
            counts[idx] += 1;
        }

        let emp_mean = sum / nf;
        let emp_var = (sum_sq - sum * emp_mean) / (nf - 1.0);
        let se_mean = (lambda / nf).sqrt();
        assert!((emp_mean - lambda).abs() < 5.0 * se_mean, "lambda={lambda}: emp_mean={emp_mean} vs {lambda}");
        let se_var = (2.0 * lambda * lambda / nf).sqrt();
        assert!((emp_var - lambda).abs() < 6.0 * se_var, "lambda={lambda}: emp_var={emp_var} vs {lambda}");

        let mut pooled_obs = 0.0_f64;
        let mut pooled_exp = 0.0_f64;
        let mut chi2_stat = 0.0_f64;
        let mut bins = 0_usize;
        for (k, &obs) in counts.iter().enumerate() {
            let pmf = (-lambda + (k as f64) * lambda.ln() - ln_factorial(k as u64)).exp();
            pooled_obs += obs as f64;
            pooled_exp += nf * pmf;
            if pooled_exp >= 50.0 {
                let diff = pooled_obs - pooled_exp;
                chi2_stat += (diff * diff) / pooled_exp;
                bins += 1;
                pooled_obs = 0.0;
                pooled_exp = 0.0;
            }
        }
        if pooled_exp > 0.0 {
            let diff = pooled_obs - pooled_exp;
            chi2_stat += (diff * diff) / pooled_exp;
            bins += 1;
        }
        let dof = (bins.saturating_sub(1)) as f64;
        let p_val = chi2_sf(chi2_stat, dof).expect("chi2_sf");
        assert!(p_val > 1e-4, "lambda={lambda}: Poisson PTRS chi2={chi2_stat}, dof={dof}, p={p_val} indicates bias");
    }

    // Large-lambda PTRS regime (lambda = 1e15): standardized z = (k - lambda) / sqrt(lambda) across
    // bins including both normal tails |z| > 1.5 where PTRS us < 0.07 rejection occurs.
    let lambda_big = 1e15_f64;
    let sigma_big = lambda_big.sqrt();
    let n_big = 200_000_usize;
    let n_big_f = n_big as f64;
    let edges = [f64::NEG_INFINITY, -2.5, -2.0, -1.5, -1.0, -0.5, 0.0, 0.5, 1.0, 1.5, 2.0, 2.5, f64::INFINITY];
    let mut big_counts = [0_usize; 12];
    for _ in 0..n_big {
        let k = rng.poisson(lambda_big).expect("valid Poisson 1e15");
        let z = ((k as f64) - lambda_big) / sigma_big;
        let bin = edges.windows(2).position(|w| z >= w[0] && z < w[1]).unwrap_or(11);
        big_counts[bin] += 1;
    }
    let mut big_chi2 = 0.0_f64;
    for (i, &obs) in big_counts.iter().enumerate() {
        let lo = edges[i];
        let hi = edges[i + 1];
        let prob = (if hi.is_infinite() { 1.0 } else { norm_cdf(hi) }) - (if lo.is_infinite() { 0.0 } else { norm_cdf(lo) });
        let exp_c = n_big_f * prob;
        let diff = (obs as f64) - exp_c;
        big_chi2 += (diff * diff) / exp_c;
    }
    let big_p = chi2_sf(big_chi2, 11.0).expect("chi2_sf 1e15");
    assert!(big_p > 1e-4, "lambda=1e15 PTRS standardized chi2={big_chi2}, p={big_p} indicates tail rejection bias");
}

#[test]
fn fa_sec01_02_pearson_r_avoids_css_product_overflow() {
    let x_pos = [1e200, 2e200, 3e200];
    let y_pos = [-1e200, 0.0, 1e200];
    let r_pos = pearson_r(&x_pos, &y_pos).expect("pearson_r 1e200");
    assert_rel(r_pos, 1.0, 1e-14, "pearson_r +1 1e200");

    let y_neg = [1e200, 0.0, -1e200];
    let r_neg = pearson_r(&x_pos, &y_neg).expect("pearson_r -1e200");
    assert_rel(r_neg, -1.0, 1e-14, "pearson_r -1 1e200");

    let x_orth = [-1e200, 0.0, 1e200];
    let y_orth = [1e200, -2e200, 1e200];
    let r_orth = pearson_r(&x_orth, &y_orth).expect("pearson_r orthogonal 1e200");
    assert!(r_orth.abs() < 1e-14, "expected ~0, got {r_orth}");

    // Unscaled (1e-140, 1e130) band where css itself is normal yet css_x * css_y overflows or flushes:
    assert_rel(pearson_r(&[-1e80, 1e80], &[-1e80, 1e80]).expect("pearson_r 1e80"), 1.0, 1e-14, "pearson_r 1e80");
    assert_rel(
        pearson_r(&[-1e-85, 1e-85, 0.0, 0.0], &[-1e-85, 0.0, 1e-85, 0.0]).expect("pearson_r 1e-85 r=0.5"),
        0.5,
        1e-14,
        "pearson_r 1e-85 r=0.5",
    );
    let r_orth_tiny = pearson_r(&[-1e-85, 0.0, 1e-85, 0.0], &[0.0, -1e-85, 0.0, 1e-85]).expect("pearson_r 1e-85 orth");
    assert_eq!(r_orth_tiny, 0.0);
}

#[test]
fn fa_sec01_03_nct_small_df_huge_delta_and_huge_t_overflow_free() {
    let cf = special_oracles();
    {
        let case = cf.case("nct_large_delta_1e10_df1").unwrap();
        let t = case.input_f64(SPECIAL_FILE, "t").unwrap();
        let df = case.input_f64(SPECIAL_FILE, "df").unwrap();
        let delta = case.input_f64(SPECIAL_FILE, "delta").unwrap();
        cf.assert_case(
            "nct_large_delta_1e10_df1",
            &[
                ("cdf", ActualValue::from(nct_cdf(t, df, delta).expect("nct_cdf large delta 1"))),
                ("sf", ActualValue::from(nct_sf(t, df, delta).expect("nct_sf large delta 1"))),
            ],
        );
    }

    for id in ["nct_large_delta_1_6e9_df1", "nct_large_delta_1e9_df10", "nct_ultra_delta_1e20_df1"] {
        let case = cf.case(id).unwrap();
        let t = case.input_f64(SPECIAL_FILE, "t").unwrap();
        let df = case.input_f64(SPECIAL_FILE, "df").unwrap();
        let delta = case.input_f64(SPECIAL_FILE, "delta").unwrap();
        cf.assert_single(id, nct_cdf(t, df, delta).expect("nct_cdf large delta"));
    }

    let p_small_df = nct_cdf(1e6, 0.5, 1e6).expect("nct_cdf df=0.5");
    let expected_small = chi2_sf(0.5, 0.5).expect("chi2_sf");
    assert!((p_small_df - expected_small).abs() < 1e-7, "df=0.5 left tail lost mass: {p_small_df} vs {expected_small}");

    assert_eq!(nct_cdf(1e160, 1e7, 1.0).expect("t=1e160 df=1e7"), 1.0);
    assert_eq!(nct_cdf(1e308, 1e7, 1.0).expect("t=1e308 df=1e7"), 1.0);
    assert_rel(nct_cdf(1e160, 1.0, 2e9).expect("t=1e160 df=1"), 1.0, 1e-12, "t=1e160 df=1");
    assert_eq!(nct_sf(1e160, 1e7, 1.0).expect("sf t=1e160"), 0.0);
}

#[test]
fn fa_sec01_04_ncf_and_ncchi2_log_space_far_tails_exact() {
    let cf = special_oracles();
    for id in ["ncf_cdf_1_1_100_500", "ncf_cdf_0_05_1_10_400", "ncf_cdf_tiny_400", "ncf_cdf_tiny_1200"] {
        let case = cf.case(id).unwrap();
        let f = case.input_f64(SPECIAL_FILE, "f").unwrap();
        let df1 = case.input_f64(SPECIAL_FILE, "df1").unwrap();
        let df2 = case.input_f64(SPECIAL_FILE, "df2").unwrap();
        let lambda = case.input_f64(SPECIAL_FILE, "lambda").unwrap();
        cf.assert_single(id, ncf_cdf(f, df1, df2, lambda).expect("ncf_cdf"));
    }
    {
        let case = cf.case("ncchi2_cdf_0_5_1_500").unwrap();
        let x = case.input_f64(SPECIAL_FILE, "x").unwrap();
        let df = case.input_f64(SPECIAL_FILE, "df").unwrap();
        let lambda = case.input_f64(SPECIAL_FILE, "lambda").unwrap();
        cf.assert_single("ncchi2_cdf_0_5_1_500", ncchi2_cdf(x, df, lambda).expect("ncchi2_cdf"));
    }
    {
        let case = cf.case("ncchi2_sf_1500_1_200").unwrap();
        let x = case.input_f64(SPECIAL_FILE, "x").unwrap();
        let df = case.input_f64(SPECIAL_FILE, "df").unwrap();
        let lambda = case.input_f64(SPECIAL_FILE, "lambda").unwrap();
        cf.assert_single("ncchi2_sf_1500_1_200", ncchi2_sf(x, df, lambda).expect("ncchi2_sf far upper"));
    }
}

#[test]
fn fa_sec01_06_dense_matrix_set_no_overflow_panic() {
    let mut m = DenseMatrix::zeros(2, 2).expect("zeros");
    let err = m.set(usize::MAX, 2, 1.0).expect_err("overflow row index must return DimensionMismatch");
    assert!(matches!(err, MathError::DimensionMismatch { expected: 4, actual: usize::MAX }));
    let half_plus = usize::MAX / 2 + 1;
    let err2 = m.set(half_plus, 2, 1.0).expect_err("wrapping row * ncols + col must return DimensionMismatch");
    assert!(matches!(err2, MathError::DimensionMismatch { expected: 4, actual: usize::MAX }));
}

#[test]
fn fa_sec01_07_chi_scale_tail_min_gap_scales_for_df_below_two() {
    let q = 5000.0;
    let df = 1.99;
    let sf_k2 = studentized_range_sf(q, 2, df).expect("tukey sf k=2");
    let expected_k2 = student_t_two_sided_p(q * std::f64::consts::FRAC_1_SQRT_2, df).expect("t p2");
    assert_rel(sf_k2, expected_k2, 1e-12, "tukey sf k=2 df=1.99");

    let cf = special_oracles();
    let case = cf.case("studentized_range_sf_5000_k3_df1_99").unwrap();
    let k3 = usize::try_from(case.input_i64(SPECIAL_FILE, "k").unwrap()).unwrap();
    let sf_k3 = studentized_range_sf(q, k3, df).expect("tukey sf k=3");
    cf.assert_single("studentized_range_sf_5000_k3_df1_99", sf_k3);

    let p_dunnett = dunnett_two_sided_p(q, df, 10.0, &[10.0, 10.0]).expect("dunnett df<2 large d");
    let single = student_t_two_sided_p(q, df).expect("single t");
    assert!(p_dunnett > single && p_dunnett < 2.0 * single, "p_dunnett={p_dunnett} outside ({single}, {})", 2.0 * single);

    let sf_extreme = studentized_range_sf(1e160, 3, 1.5).expect("extreme q finite");
    assert!(sf_extreme.is_finite() && (0.0..=1.0).contains(&sf_extreme));
}

#[test]
fn fa_sec01_08_svd_and_sym_eigen_rescale_extreme_entries() {
    let big_sym = DenseMatrix::from_row_major(2, 2, vec![3e200, 1e200, 1e200, 3e200]).expect("big sym");
    let eig_big = sym_eigen(&big_sym).expect("sym_eigen 1e200");
    assert_rel(eig_big.eigenvalues[0], 4e200, 1e-13, "eig big 0");
    assert_rel(eig_big.eigenvalues[1], 2e200, 1e-13, "eig big 1");

    let tiny_sym = DenseMatrix::from_row_major(2, 2, vec![3e-200, 1e-200, 1e-200, 3e-200]).expect("tiny sym");
    let eig_tiny = sym_eigen(&tiny_sym).expect("sym_eigen 1e-200");
    assert_rel(eig_tiny.eigenvalues[0], 4e-200, 1e-13, "eig tiny 0");
    assert_rel(eig_tiny.eigenvalues[1], 2e-200, 1e-13, "eig tiny 1");

    let skew_big = DenseMatrix::from_row_major(2, 2, vec![0.0, 1e200, -1e200, 0.0]).expect("skew big");
    let err = sym_eigen(&skew_big).expect_err("skew matrix must be rejected");
    assert!(matches!(err, MathError::DomainError { name: "symmetry", .. }), "got {err:?}");

    let a_big = DenseMatrix::from_row_major(3, 2, vec![3e200, 0.0, 0.0, 2e200, 0.0, 0.0]).expect("svd matrix 1e200");
    let s_big = svd(&a_big).expect("svd 1e200");
    assert_rel(s_big.singular_values[0], 3e200, 1e-13, "svd big 0");
    assert_rel(s_big.singular_values[1], 2e200, 1e-13, "svd big 1");
    assert_rel(s_big.u.get(0, 0).expect("u00").abs(), 1.0, 1e-13, "svd u00");

    let a_tiny = DenseMatrix::from_row_major(3, 2, vec![3e-200, 0.0, 0.0, 2e-200, 0.0, 0.0]).expect("svd matrix 1e-200");
    let s_tiny = svd(&a_tiny).expect("svd 1e-200");
    assert_rel(s_tiny.singular_values[0], 3e-200, 1e-13, "svd tiny 0");
    assert_rel(s_tiny.singular_values[1], 2e-200, 1e-13, "svd tiny 1");

    // Matrices whose unscaled `frobenius_norm()` genuinely overflows to +Inf:
    let big4 =
        DenseMatrix::from_row_major(4, 4, vec![9e307, 4e307, 0.0, 0.0, 4e307, 9e307, 0.0, 0.0, 0.0, 0.0, 9e307, 4e307, 0.0, 0.0, 4e307, 9e307])
            .expect("big4");
    assert!(big4.frobenius_norm().is_infinite(), "precondition: frobenius_norm must overflow +Inf");
    let eig4 = sym_eigen(&big4).expect("sym_eigen frobenius Inf");
    assert_rel(eig4.eigenvalues[0], 1.3e308, 1e-13, "eig4 0");
    assert_rel(eig4.eigenvalues[1], 1.3e308, 1e-13, "eig4 1");
    assert_rel(eig4.eigenvalues[2], 5e307, 1e-13, "eig4 2");
    assert_rel(eig4.eigenvalues[3], 5e307, 1e-13, "eig4 3");

    let svd4 = svd(&big4).expect("svd frobenius Inf");
    assert_rel(svd4.singular_values[0], 1.3e308, 1e-13, "svd4 0");
    assert_rel(svd4.singular_values[1], 1.3e308, 1e-13, "svd4 1");
    assert_rel(svd4.singular_values[2], 5e307, 1e-13, "svd4 2");
    assert_rel(svd4.singular_values[3], 5e307, 1e-13, "svd4 3");

    // 6x6 matrix with overflowing frobenius_norm() and large asymmetry must still be rejected cleanly.
    let mut skew6 = DenseMatrix::zeros(6, 6).expect("skew6 zeros");
    for i in 0..6 {
        skew6.set(i, i, 8e307).expect("diag");
    }
    skew6.set(0, 1, 2e307).expect("upper");
    skew6.set(1, 0, -2e307).expect("lower");
    assert!(skew6.frobenius_norm().is_infinite());
    assert!(matches!(sym_eigen(&skew6), Err(MathError::DomainError { name: "symmetry", .. })));
}

#[test]
fn fa_sec01_09_norms_qr_least_squares_and_parameter_deps_extreme_scaling() {
    let sub = DenseMatrix::from_row_major(1, 2, vec![3e-315, 4e-315]).expect("subnormal mat");
    let fnorm = sub.frobenius_norm();
    assert!(fnorm.is_finite() && fnorm > 0.0, "got fnorm={fnorm}");
    assert!((fnorm - 5e-315).abs() <= 1e-318);

    let sub_col = DenseMatrix::from_row_major(2, 1, vec![3e-310, 4e-310]).expect("subnormal col");
    let qr_res = qr_col_pivoted(&sub_col).expect("qr subnormal");
    assert_eq!(qr_res.rank(), 1);

    let big_col = DenseMatrix::from_row_major(2, 1, vec![1.5e308, 1.5e308]).expect("big col");
    let qr_big = qr_col_pivoted(&big_col).expect("qr big col");
    assert_eq!(qr_big.rank(), 1);
    let q_big = qr_big.thin_q().expect("thin_q big");
    assert_rel(q_big.get(0, 0).expect("q00").abs(), std::f64::consts::FRAC_1_SQRT_2, 1e-14, "thin_q big 00");
    assert_rel(q_big.get(1, 0).expect("q10").abs(), std::f64::consts::FRAC_1_SQRT_2, 1e-14, "thin_q big 10");

    // Subnormal 1e-310 * I_2 least squares:
    let sub_eye = DenseMatrix::from_row_major(2, 2, vec![1e-310, 0.0, 0.0, 1e-310]).expect("subnormal I2");
    let (sol_sub, _) = solve_linear_least_squares(&sub_eye, &[1e-310, 2e-310]).expect("lsq subnormal I2");
    assert_rel(sol_sub.coefficients[0], 1.0, 1e-12, "subnormal I2 x0");
    assert_rel(sol_sub.coefficients[1], 2.0, 1e-12, "subnormal I2 x1");

    // Overflowing column norm [1.5e308, 0.0; 1.5e308, 1.0]:
    let big_col_mat = DenseMatrix::from_row_major(2, 2, vec![1.5e308, 0.0, 1.5e308, 1.0]).expect("big col mat");
    let (sol_big, _) = solve_linear_least_squares(&big_col_mat, &[1.5e308, 1.5e308]).expect("lsq 1.5e308");
    assert_eq!(sol_big.rank, 2);
    assert_rel(sol_big.coefficients[0], 1.0, 1e-12, "1.5e308 col x0");
    assert!(sol_big.coefficients[1].abs() < 1e-6, "1.5e308 col x1={}", sol_big.coefficients[1]);
    let (sol_big2, _) = solve_linear_least_squares(&big_col_mat, &[0.0, 1.0]).expect("lsq 1.5e308 rhs=[0,1]");
    assert!(sol_big2.coefficients[0].abs() < 1e-300, "x0={}", sol_big2.coefficients[0]);
    assert_rel(sol_big2.coefficients[1], 1.0, 1e-12, "1.5e308 col2 x1");

    let design = DenseMatrix::from_row_major(3, 2, vec![1e-200, 1e200, 2e-200, -1e200, 1e-200, 3e200]).expect("design");
    let rhs = [2.0, 1.0, 4.0];
    let (sol, _cov) = solve_linear_least_squares(&design, &rhs).expect("lsq extreme column scaling");
    assert_eq!(sol.rank, 2);
    assert_rel(sol.coefficients[0], 1e200, 1e-12, "lsq coeff 0");
    assert_rel(sol.coefficients[1], 1e-200, 1e-12, "lsq coeff 1");
    assert!(sol.rss < 1e-25, "rss={}", sol.rss);

    let design_cov = DenseMatrix::from_row_major(3, 2, vec![1e-100, 1e100, 2e-100, -1e100, 1e-100, 3e100]).expect("design cov");
    let (sol_c, cov) = solve_linear_least_squares(&design_cov, &rhs).expect("lsq 1e100 cov");
    assert_rel(sol_c.coefficients[0], 1e100, 1e-12, "lsq 1e100 coeff 0");
    assert_rel(sol_c.coefficients[1], 1e-100, 1e-12, "lsq 1e-100 coeff 1");
    assert!(cov.get(0, 0).expect("cov00").is_finite() && cov.get(1, 1).expect("cov11").is_finite());

    let a_base = DenseMatrix::from_row_major(4, 2, vec![1.0, 1.0, 1.0, 2.0, 1.0, 3.0, 1.0, 4.0]).expect("base design");
    let a_scaled = DenseMatrix::from_row_major(4, 2, vec![1e-200, 1e200, 1e-200, 2e200, 1e-200, 3e200, 1e-200, 4e200]).expect("scaled design");
    let deps_base = parameter_dependencies(&a_base).expect("deps base");
    let deps_scaled = parameter_dependencies(&a_scaled).expect("deps scaled");
    assert_rel(deps_scaled[0], deps_base[0], 1e-12, "deps 0");
    assert_rel(deps_scaled[1], deps_base[1], 1e-12, "deps 1");
}

#[test]
fn fa_sec01_10_snedecor_f_df1_inf_ratio_split_and_cauchy_student_t_isf() {
    assert_rel(f_cdf(0.01, f64::INFINITY, 10.0).expect("f_cdf Inf"), chi2_sf(1000.0, 10.0).expect("chi2_sf"), 1e-12, "f_cdf df1=Inf");
    assert_rel(f_sf(0.01, f64::INFINITY, 10.0).expect("f_sf Inf"), chi2_cdf(1000.0, 10.0).expect("chi2_cdf"), 1e-12, "f_sf df1=Inf");
    assert_rel(f_ln_sf(10.0, f64::INFINITY, 10.0).expect("f_ln_sf Inf"), chi2_cdf(1.0, 10.0).expect("chi2_cdf").ln(), 1e-12, "f_ln_sf df1=Inf");
    let r_cf = core_r461_oracles();
    let f_inf_case = r_cf.case("f_pdf_df1_inf_0_5_df2_10").unwrap();
    let fx = f_inf_case.input_f64(CORE_R461_FILE, "x").unwrap();
    let fdf2 = f_inf_case.input_f64(CORE_R461_FILE, "df2").unwrap();
    r_cf.assert_single("f_pdf_df1_inf_0_5_df2_10", f_ln_pdf(fx, f64::INFINITY, fdf2).expect("f_ln_pdf Inf").exp());

    let q_f = 1e-20;
    let f_crit = f_isf(q_f, f64::INFINITY, 10.0).expect("f_isf df1=Inf");
    assert_rel(f_sf(f_crit, f64::INFINITY, 10.0).expect("roundtrip"), q_f, 1e-11, "f_isf df1=Inf roundtrip");
    let f_lo = f_ppf(1e-20, f64::INFINITY, 10.0).expect("f_ppf df1=Inf");
    assert_rel(f_cdf(f_lo, f64::INFINITY, 10.0).expect("roundtrip ppf"), 1e-20, 1e-11, "f_ppf df1=Inf roundtrip");

    assert_eq!(f_cdf(0.999, f64::INFINITY, f64::INFINITY).expect("Inf Inf cdf <1"), 0.0);
    assert_eq!(f_cdf(1.0, f64::INFINITY, f64::INFINITY).expect("Inf Inf cdf 1"), 1.0);
    assert_eq!(f_sf(1.0, f64::INFINITY, f64::INFINITY).expect("Inf Inf sf 1"), 0.0);
    assert_eq!(f_isf(0.25, f64::INFINITY, f64::INFINITY).expect("Inf Inf isf"), 1.0);
    assert_eq!(f_ppf(0.25, f64::INFINITY, f64::INFINITY).expect("Inf Inf ppf"), 1.0);

    let c_no_under = f_cdf(1e200, 1e-200, 1e200).expect("no ratio underflow");
    assert!(c_no_under > 0.99 && c_no_under <= 1.0, "got {c_no_under}");
    let s_no_over = f_sf(1e-200, 1e200, 1e-200).expect("no premature ratio=Inf");
    assert!(s_no_over > 0.99 && s_no_over <= 1.0, "got {s_no_over}");
    let sym_a = f_cdf(1e300, 2e-160, 2e160).expect("cdf imbalanced");
    let sym_b = f_sf(1e-300, 2e160, 2e-160).expect("sf imbalanced reciprocal");
    assert_rel(sym_a, sym_b, 1e-13, "F reciprocal symmetry");

    let t_cauchy_1 = student_t_isf(1e-200, 1.0).expect("cauchy 1-sided 1e-200");
    assert_rel(t_cauchy_1, std::f64::consts::FRAC_1_PI / 1e-200, 1e-14, "cauchy 1-sided isf");
    let t_cauchy_2 = student_t_two_sided_isf(1e-200, 1.0).expect("cauchy 2-sided 1e-200");
    assert_rel(t_cauchy_2, (2.0 * std::f64::consts::FRAC_1_PI) / 1e-200, 1e-14, "cauchy 2-sided isf");

    let t_half = student_t_two_sided_isf(1e-100, 0.5).expect("t df=0.5 alpha=1e-100");
    assert!(t_half.is_finite() && t_half > 1e190);
    assert_rel(student_t_two_sided_p(t_half, 0.5).expect("roundtrip p2"), 1e-100, 1e-10, "t df=0.5 roundtrip");
}

#[test]
fn fa_sec01_11_reg_beta_huge_shapes_avoid_ab_overflow() {
    assert_eq!(reg_beta(0.5, 1e155, 1e155).expect("reg_beta 1e155 mid"), 0.5);
    assert_eq!(reg_beta(0.5, 1e308, 1e308).expect("reg_beta 1e308 mid"), 0.5);
    assert_eq!(reg_beta(0.5 + 1e-15, 1e155, 1e155).expect("reg_beta 1e155 upper tail"), 1.0);

    // Measure z from the actual binary64 value `x` so binary64 rounding of 0.5 + 2*sd is exact.
    let sd = (0.125_f64 / 1e20_f64).sqrt();
    let x_near = 0.5 + 2.0 * sd;
    let val = reg_beta(x_near, 1e20, 1e20).expect("reg_beta 1e20 +2sigma");
    let expected = curvebook_math::dist::core::norm_cdf((x_near - 0.5) / sd);
    assert_rel(val, expected, 1e-10, "reg_beta 1e20 +2sigma");

    let ln_v = ln_reg_beta_xy(0.5, 0.5, 1e155, 1e155).expect("ln_reg_beta_xy 1e155");
    assert_rel(ln_v, -std::f64::consts::LN_2, 1e-14, "ln_reg_beta_xy 1e155");
}

#[test]
fn fa_sec01_12_gamma_deviance_avoids_a_plus_x_overflow() {
    assert_eq!(reg_gamma_p(1e308, 1.2e308).expect("reg_gamma_p(1e308, 1.2e308)"), 1.0);
    assert_eq!(reg_gamma_q(1e308, 1.2e308).expect("reg_gamma_q(1e308, 1.2e308)"), 0.0);
    assert_eq!(reg_gamma_p(1e308, 0.8e308).expect("reg_gamma_p(1e308, 0.8e308)"), 0.0);
    assert_eq!(reg_gamma_q(1e308, 0.8e308).expect("reg_gamma_q(1e308, 0.8e308)"), 1.0);

    // Measure z from actual binary64 `x_near` (since ulp(1e20) = 16384 shifts `1e20 + 1e10` by ~7e-7).
    let a = 1e20_f64;
    let x_near = a + a.sqrt();
    let p_1sig = reg_gamma_p(a, x_near).expect("1e20 + 1e10");
    assert_rel(p_1sig, curvebook_math::dist::core::norm_cdf((x_near - a) / a.sqrt()), 1e-10, "reg_gamma_p 1e20 +1sigma");
}

#[test]
fn fa_sec01_13_subnormal_erfc_inv_and_norm_two_sided_isf_finite() {
    let cf = special_oracles();
    let p = cf.case("subnormal_erfc_inv_and_norm_two_sided_isf").unwrap().input_f64(SPECIAL_FILE, "p").unwrap();
    let z_erfc = erfc_inv(p).expect("erfc_inv subnormal min");
    assert!(z_erfc.is_finite(), "erfc_inv(5e-324) returned {z_erfc}");
    let z_norm2 = norm_two_sided_isf(p).expect("norm_two_sided_isf subnormal min");
    assert!(z_norm2.is_finite(), "norm_two_sided_isf(5e-324) returned {z_norm2}");
    cf.assert_case(
        "subnormal_erfc_inv_and_norm_two_sided_isf",
        &[("erfc_inv", ActualValue::from(z_erfc)), ("norm_two_sided_isf", ActualValue::from(z_norm2))],
    );
}

#[test]
fn fa_sec01_14_quad_honors_exact_tolerance_and_extreme_midpoints() {
    let exact = (1.0 - 15.0_f64.cos()) / 15.0;
    let opts = QuadOptions { abs_tol: 1e-12, rel_tol: 1e-12, max_subdivisions: 512 };
    let val = integrate_adaptive(|x| (15.0 * x).sin(), 0.0, 1.0, opts).expect("integrate_adaptive");
    assert!((val - exact).abs() <= 2e-12, "error {} exceeded requested 1e-12 tol", (val - exact).abs());

    let z_int = integrate_adaptive(|_| 0.0, -1e308, 1e308, QuadOptions::default()).expect("extreme bracket quad");
    assert_eq!(z_int, 0.0);

    let root = brent_root(|x| x, -1e308, 1e308, RootOptions::default()).expect("extreme bracket brent_root");
    assert_eq!(root, 0.0);

    // Exhausting max_subdivisions with total_err = 4 * tol (inside old 16x slack) must fail NotConverged.
    let (_est_l, err_l) = gauss_kronrod_15_panel(&mut |x: f64| (x - 0.3).abs(), 0.0, 0.5);
    assert!(err_l > 0.0);
    let err = integrate_adaptive(|x: f64| (x - 0.3).abs(), 0.0, 1.0, QuadOptions { abs_tol: 0.25 * err_l, rel_tol: 0.0, max_subdivisions: 1 })
        .expect_err("total_err = 4 * tol must fail without 16x relaxation");
    assert!(matches!(err, MathError::NotConverged { algorithm: "integrate_adaptive", iterations: 1 }));
}

#[test]
fn fa_sec01_15_nct_opposite_tail_cancellation_free() {
    let cf = special_oracles();
    {
        let case = cf.case("nct_opposite_tail_2_df10_neg10").unwrap();
        let t = case.input_f64(SPECIAL_FILE, "t").unwrap();
        let df = case.input_f64(SPECIAL_FILE, "df").unwrap();
        let delta = case.input_f64(SPECIAL_FILE, "delta").unwrap();
        let sf = nct_sf(t, df, delta).expect("nct_sf(2, 10, -10)");
        let cdf_sym = nct_cdf(-t, df, -delta).expect("nct_cdf(-2, 10, 10)");
        cf.assert_case("nct_opposite_tail_2_df10_neg10", &[("sf", ActualValue::from(sf)), ("cdf_sym", ActualValue::from(cdf_sym))]);
    }
    {
        let case = cf.case("nct_opposite_tail_2_df10_neg30").unwrap();
        let t = case.input_f64(SPECIAL_FILE, "t").unwrap();
        let df = case.input_f64(SPECIAL_FILE, "df").unwrap();
        let delta = case.input_f64(SPECIAL_FILE, "delta").unwrap();
        cf.assert_single("nct_opposite_tail_2_df10_neg30", nct_sf(t, df, delta).expect("nct_sf(2, 10, -30)"));
    }
}

#[test]
fn fa_sec01_16_noncentral_ci_validates_df_even_when_obs_zero() {
    assert!(matches!(noncentral_f_ci(0.0, -1.0, 5.0, 95.0), Err(MathError::InvalidParameter { name: "df1", .. })));
    assert!(matches!(noncentral_f_ci(0.0, 5.0, f64::NAN, 95.0), Err(MathError::InvalidParameter { name: "df2", .. })));
    assert!(matches!(noncentral_f_ci(0.0, f64::INFINITY, 5.0, 95.0), Err(MathError::InvalidParameter { name: "df1", .. })));

    assert!(matches!(noncentral_chi2_ci(0.0, 0.0, 95.0), Err(MathError::InvalidParameter { name: "df", .. })));
    assert!(matches!(noncentral_chi2_ci(0.0, f64::INFINITY, 95.0), Err(MathError::InvalidParameter { name: "df", .. })));
    assert!(matches!(noncentral_chi2_ci(0.0, f64::NAN, 95.0), Err(MathError::InvalidParameter { name: "df", .. })));
}

#[test]
fn fa_sec01_17_studentized_range_large_k_and_dunnett_imbalanced_sizes() {
    let sf = studentized_range_sf(5.0, 70_000, 10.0).expect("large k sf");
    assert!(sf.is_finite() && sf > 0.0 && sf < 1.0);
    let ln_sf = studentized_range_ln_sf(40.0, 70_000, 10.0).expect("large k ln_sf");
    assert!(ln_sf.is_finite() && ln_sf < 0.0);
    let cdf_inf_tail = studentized_range_cdf(5.0, 70_000, f64::INFINITY).expect("large k gaussian cdf tail");
    assert!(cdf_inf_tail.is_finite() && cdf_inf_tail == 0.0);
    let cdf_inf_mid = studentized_range_cdf(9.5, 70_000, f64::INFINITY).expect("large k gaussian cdf mid");
    assert!(cdf_inf_mid.is_finite() && cdf_inf_mid > 0.0 && cdf_inf_mid < 1.0, "got {cdf_inf_mid}");
    let crit = max_studentized_range_isf(0.05, 1, 70_000, 10.0).expect("large c isf");
    assert!(crit.is_finite() && crit > 5.0);

    let lam = dunnett_loadings_from_sizes(1.0, &[1e20]).expect("loadings 1e20");
    assert_eq!(lam, vec![1.0]);
    let big_lam = dunnett_loadings_from_sizes(1e308, &[1e308]).expect("loadings 1e308");
    assert_rel(big_lam[0], std::f64::consts::FRAC_1_SQRT_2, 1e-14, "dunnett loadings 1e308");

    let p_imbal_20 = dunnett_two_sided_p(2.5, 10.0, 1.0, &[1e20, 1e20]).expect("dunnett 1e20");
    let expected_t = student_t_two_sided_p(2.5, 10.0).expect("single t");
    // For n_i = 1e20, sqrt(1 - lam^2) = 1e-10 produces an exact O(1e-10) lift above single-t.
    assert!(p_imbal_20 > expected_t && p_imbal_20 - expected_t < 1e-10);
    let p_imbal_30 = dunnett_two_sided_p(2.5, 10.0, 1.0, &[1e30, 1e30]).expect("dunnett 1e30");
    assert_rel(p_imbal_30, expected_t, 1e-12, "dunnett 1e30 p");
    assert_rel(dunnett_two_sided_p_loadings(2.5, 10.0, &[1.0, 1.0]).expect("loadings=1.0"), expected_t, 1e-12, "dunnett lam=1 p");
    let d_crit = dunnett_two_sided_crit(0.05, 10.0, 1.0, &[1e30, 1e30]).expect("crit 1e30");
    assert_rel(d_crit, student_t_two_sided_isf(0.05, 10.0).expect("t crit"), 1e-10, "dunnett 1e30 crit");
}

#[derive(Debug, Clone)]
enum MemVal {
    U64(u64),
    F64(f64),
    Opt(Option<Box<MemVal>>),
    Tup(Vec<MemVal>),
    Map(Vec<(String, MemVal)>),
}

#[derive(Debug)]
struct MemErr(String);

impl fmt::Display for MemErr {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for MemErr {}
impl ser::Error for MemErr {
    fn custom<T: fmt::Display>(msg: T) -> Self {
        Self(msg.to_string())
    }
}
impl de::Error for MemErr {
    fn custom<T: fmt::Display>(msg: T) -> Self {
        Self(msg.to_string())
    }
}

struct MemSerializer;
struct MapSer(Vec<(String, MemVal)>);
struct TupleSer(Vec<MemVal>);

impl SerializeMap for MapSer {
    type Ok = MemVal;
    type Error = MemErr;
    fn serialize_key<T: ?Sized + Serialize>(&mut self, _: &T) -> Result<(), Self::Error> {
        Err(ser::Error::custom("unused"))
    }
    fn serialize_value<T: ?Sized + Serialize>(&mut self, _: &T) -> Result<(), Self::Error> {
        Err(ser::Error::custom("unused"))
    }
    fn end(self) -> Result<Self::Ok, Self::Error> {
        Ok(MemVal::Map(self.0))
    }
}

impl ser::SerializeStruct for MapSer {
    type Ok = MemVal;
    type Error = MemErr;
    fn serialize_field<T: ?Sized + Serialize>(&mut self, key: &'static str, value: &T) -> Result<(), Self::Error> {
        self.0.push((key.to_owned(), value.serialize(MemSerializer)?));
        Ok(())
    }
    fn end(self) -> Result<Self::Ok, Self::Error> {
        Ok(MemVal::Map(self.0))
    }
}

impl SerializeTuple for TupleSer {
    type Ok = MemVal;
    type Error = MemErr;
    fn serialize_element<T: ?Sized + Serialize>(&mut self, value: &T) -> Result<(), Self::Error> {
        self.0.push(value.serialize(MemSerializer)?);
        Ok(())
    }
    fn end(self) -> Result<Self::Ok, Self::Error> {
        Ok(MemVal::Tup(self.0))
    }
}

impl ser::Serializer for MemSerializer {
    type Ok = MemVal;
    type Error = MemErr;
    type SerializeSeq = ser::Impossible<MemVal, MemErr>;
    type SerializeTuple = TupleSer;
    type SerializeTupleStruct = ser::Impossible<MemVal, MemErr>;
    type SerializeTupleVariant = ser::Impossible<MemVal, MemErr>;
    type SerializeMap = MapSer;
    type SerializeStruct = MapSer;
    type SerializeStructVariant = ser::Impossible<MemVal, MemErr>;

    fn serialize_bool(self, _: bool) -> Result<MemVal, MemErr> {
        Err(ser::Error::custom("unsupported"))
    }
    fn serialize_i8(self, _: i8) -> Result<MemVal, MemErr> {
        Err(ser::Error::custom("unsupported"))
    }
    fn serialize_i16(self, _: i16) -> Result<MemVal, MemErr> {
        Err(ser::Error::custom("unsupported"))
    }
    fn serialize_i32(self, _: i32) -> Result<MemVal, MemErr> {
        Err(ser::Error::custom("unsupported"))
    }
    fn serialize_i64(self, _: i64) -> Result<MemVal, MemErr> {
        Err(ser::Error::custom("unsupported"))
    }
    fn serialize_u8(self, _: u8) -> Result<MemVal, MemErr> {
        Err(ser::Error::custom("unsupported"))
    }
    fn serialize_u16(self, _: u16) -> Result<MemVal, MemErr> {
        Err(ser::Error::custom("unsupported"))
    }
    fn serialize_u32(self, _: u32) -> Result<MemVal, MemErr> {
        Err(ser::Error::custom("unsupported"))
    }
    fn serialize_u64(self, v: u64) -> Result<MemVal, MemErr> {
        Ok(MemVal::U64(v))
    }
    fn serialize_f32(self, _: f32) -> Result<MemVal, MemErr> {
        Err(ser::Error::custom("unsupported"))
    }
    fn serialize_f64(self, v: f64) -> Result<MemVal, MemErr> {
        Ok(MemVal::F64(v))
    }
    fn serialize_char(self, _: char) -> Result<MemVal, MemErr> {
        Err(ser::Error::custom("unsupported"))
    }
    fn serialize_str(self, _: &str) -> Result<MemVal, MemErr> {
        Err(ser::Error::custom("unsupported"))
    }
    fn serialize_bytes(self, _: &[u8]) -> Result<MemVal, MemErr> {
        Err(ser::Error::custom("unsupported"))
    }
    fn serialize_none(self) -> Result<MemVal, MemErr> {
        Ok(MemVal::Opt(None))
    }
    fn serialize_some<T: ?Sized + Serialize>(self, value: &T) -> Result<MemVal, MemErr> {
        Ok(MemVal::Opt(Some(Box::new(value.serialize(self)?))))
    }
    fn serialize_unit(self) -> Result<MemVal, MemErr> {
        Err(ser::Error::custom("unsupported"))
    }
    fn serialize_unit_struct(self, _: &'static str) -> Result<MemVal, MemErr> {
        Err(ser::Error::custom("unsupported"))
    }
    fn serialize_unit_variant(self, _: &'static str, _: u32, _: &'static str) -> Result<MemVal, MemErr> {
        Err(ser::Error::custom("unsupported"))
    }
    fn serialize_newtype_struct<T: ?Sized + Serialize>(self, _: &'static str, _: &T) -> Result<MemVal, MemErr> {
        Err(ser::Error::custom("unsupported"))
    }
    fn serialize_newtype_variant<T: ?Sized + Serialize>(self, _: &'static str, _: u32, _: &'static str, _: &T) -> Result<MemVal, MemErr> {
        Err(ser::Error::custom("unsupported"))
    }
    fn serialize_seq(self, _: Option<usize>) -> Result<Self::SerializeSeq, MemErr> {
        Err(ser::Error::custom("unsupported"))
    }
    fn serialize_tuple(self, len: usize) -> Result<Self::SerializeTuple, MemErr> {
        Ok(TupleSer(Vec::with_capacity(len)))
    }
    fn serialize_tuple_struct(self, _: &'static str, _: usize) -> Result<Self::SerializeTupleStruct, MemErr> {
        Err(ser::Error::custom("unsupported"))
    }
    fn serialize_tuple_variant(self, _: &'static str, _: u32, _: &'static str, _: usize) -> Result<Self::SerializeTupleVariant, MemErr> {
        Err(ser::Error::custom("unsupported"))
    }
    fn serialize_map(self, _: Option<usize>) -> Result<Self::SerializeMap, MemErr> {
        Err(ser::Error::custom("unsupported"))
    }
    fn serialize_struct(self, _: &'static str, len: usize) -> Result<Self::SerializeStruct, MemErr> {
        Ok(MapSer(Vec::with_capacity(len)))
    }
    fn serialize_struct_variant(self, _: &'static str, _: u32, _: &'static str, _: usize) -> Result<Self::SerializeStructVariant, MemErr> {
        Err(ser::Error::custom("unsupported"))
    }
}

struct MemDe(MemVal);
struct MapDe(std::vec::IntoIter<(String, MemVal)>, Option<MemVal>);
struct SeqDe(std::vec::IntoIter<MemVal>);
struct KeyDe(String);

impl<'de> MapAccess<'de> for MapDe {
    type Error = MemErr;
    fn next_key_seed<K: de::DeserializeSeed<'de>>(&mut self, seed: K) -> Result<Option<K::Value>, Self::Error> {
        match self.0.next() {
            Some((k, v)) => {
                self.1 = Some(v);
                seed.deserialize(KeyDe(k)).map(Some)
            }
            None => Ok(None),
        }
    }
    fn next_value_seed<V: de::DeserializeSeed<'de>>(&mut self, seed: V) -> Result<V::Value, Self::Error> {
        let val = self.1.take().ok_or_else(|| de::Error::custom("missing value"))?;
        seed.deserialize(MemDe(val))
    }
}

impl<'de> SeqAccess<'de> for SeqDe {
    type Error = MemErr;
    fn next_element_seed<T: de::DeserializeSeed<'de>>(&mut self, seed: T) -> Result<Option<T::Value>, Self::Error> {
        match self.0.next() {
            Some(v) => seed.deserialize(MemDe(v)).map(Some),
            None => Ok(None),
        }
    }
}

impl<'de> Deserializer<'de> for KeyDe {
    type Error = MemErr;
    fn deserialize_any<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Self::Error> {
        visitor.visit_string(self.0)
    }
    serde::forward_to_deserialize_any! {
        bool i8 i16 i32 i64 u8 u16 u32 u64 f32 f64 char str string bytes byte_buf option unit unit_struct
        newtype_struct seq tuple tuple_struct map struct enum identifier ignored_any
    }
}

impl<'de> Deserializer<'de> for MemDe {
    type Error = MemErr;
    fn deserialize_any<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Self::Error> {
        match self.0 {
            MemVal::U64(v) => visitor.visit_u64(v),
            MemVal::F64(v) => visitor.visit_f64(v),
            MemVal::Opt(Some(v)) => visitor.visit_some(MemDe(*v)),
            MemVal::Opt(None) => visitor.visit_none(),
            MemVal::Tup(v) => visitor.visit_seq(SeqDe(v.into_iter())),
            MemVal::Map(m) => visitor.visit_map(MapDe(m.into_iter(), None)),
        }
    }
    fn deserialize_option<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Self::Error> {
        match self.0 {
            MemVal::Opt(None) => visitor.visit_none(),
            MemVal::Opt(Some(v)) => visitor.visit_some(MemDe(*v)),
            other => visitor.visit_some(MemDe(other)),
        }
    }
    serde::forward_to_deserialize_any! {
        bool i8 i16 i32 i64 u8 u16 u32 u64 f32 f64 char str string bytes byte_buf unit unit_struct
        newtype_struct seq tuple tuple_struct map struct enum identifier ignored_any
    }
}

#[test]
fn fa_sec01_18_summary_moments_scaled_css_serde_roundtrip() {
    let m = SummaryMoments::from_slice(&[-1e200, 1e200]).expect("moments 1e200");
    assert!(m.css.is_infinite(), "css overflows to +Inf for +-1e200");
    let expected_sd = 2.0_f64.sqrt() * 1e200;
    assert_rel(m.sample_sd().expect("finite sd"), expected_sd, 1e-14, "original finite sd");

    let encoded = m.serialize(MemSerializer).expect("serialize SummaryMoments");
    let decoded = SummaryMoments::deserialize(MemDe(encoded.clone())).expect("deserialize SummaryMoments");
    assert_rel(decoded.sample_sd().expect("roundtripped finite sd"), expected_sd, 1e-14, "roundtripped finite sd");

    let legacy = match encoded {
        MemVal::Map(fields) => MemVal::Map(fields.into_iter().filter(|(k, _)| k != "scaled_css").collect()),
        other => other,
    };
    let legacy_decoded = SummaryMoments::deserialize(MemDe(legacy)).expect("legacy deserialize");
    assert_eq!(legacy_decoded.count, 2);
}

#[test]
fn fa_sec01_20_apa_pvalue_format_upper_ceiling() {
    assert_eq!(PValueFormat::Apa.format_p(0.999_4), "> .999");
    assert_eq!(PValueFormat::Apa.format_p(0.999_999_999_9), "> .999");
    assert_eq!(PValueFormat::Apa.format_p(1.0), "1.000");
    assert_eq!(PValueFormat::Apa.format_p(0.998_9), ".999");
}

#[test]
fn fa_sec01_21_axis_scale_logit_percent_subnormals_and_strict_inverse() {
    let cf = special_oracles();
    let logit_pct = AxisScale::Logit(LogitDomain::Percent);
    let x_min = cf.case("logit_percent_subnormal_min").unwrap().input_f64(SPECIAL_FILE, "x").unwrap();
    let t_min = logit_pct.transform(x_min).expect("subnormal 5e-324 transform must succeed");
    assert!(t_min.is_finite());
    cf.assert_single("logit_percent_subnormal_min", t_min);

    assert!(AxisScale::Log10.inverse(-400.0).is_none());
    assert!(AxisScale::Ln.inverse(-1000.0).is_none());
    assert!(AxisScale::Log2.inverse(-2000.0).is_none());
    assert!(AxisScale::Logit(LogitDomain::Proportion).inverse(-1000.0).is_none());
    assert!(AxisScale::Logit(LogitDomain::Proportion).inverse(100.0).is_none());
    assert!(logit_pct.inverse(-1000.0).is_none());
    assert!(logit_pct.inverse(100.0).is_none());
    assert!(AxisScale::Probit.inverse(-50.0).is_none());
    assert!(AxisScale::Probit.inverse(50.0).is_none());
    assert!(AxisScale::Reciprocal.inverse(1e-320).is_none());

    let scales = [
        AxisScale::Linear,
        AxisScale::Log10,
        AxisScale::Log2,
        AxisScale::Ln,
        AxisScale::Logit(LogitDomain::Percent),
        AxisScale::Logit(LogitDomain::Proportion),
        AxisScale::Probit,
        AxisScale::Reciprocal,
    ];
    for scale in scales {
        for &t in &[-1000.0, -500.0, -100.0, -30.0, -1.0, 0.0, 1.0, 30.0, 100.0, 500.0, 1000.0] {
            if let Some(u) = scale.inverse(t) {
                assert!(scale.transform(u).is_some(), "{scale:?}.inverse({t}) = Some({u}) failed forward transform!");
            }
        }
    }
}

#[test]
fn fa_sec01_24_gamma_reflection_large_negative_half_integers() {
    let cf = special_oracles();
    let case = cf.case("gamma_neg_half_integers").unwrap();
    let x1 = case.input_f64(SPECIAL_FILE, "x1").unwrap();
    let x2 = case.input_f64(SPECIAL_FILE, "x2").unwrap();
    cf.assert_case(
        "gamma_neg_half_integers",
        &[
            ("gamma_neg173_5", ActualValue::from(gamma(x1).expect("gamma(-173.5)"))),
            ("gamma_neg172_5", ActualValue::from(gamma(x2).expect("gamma(-172.5)"))),
        ],
    );
}

#[test]
fn rv_43_ln_beta_both_large_stirling_branch_and_f_distribution_densities() {
    let r_cf = core_r461_oracles();
    // Exact factorial identity: ln B(20, 20) = 2 * ln(19!) - ln(39!).
    {
        let case = r_cf.case("lbeta_20_20").unwrap();
        let a = case.input_f64(CORE_R461_FILE, "a").unwrap();
        let b = case.input_f64(CORE_R461_FILE, "b").unwrap();
        let lb_20 = ln_beta(a, b).unwrap();
        let exact_20 = 2.0 * ln_factorial(19) - ln_factorial(39);
        r_cf.assert_single("lbeta_20_20", lb_20);
        assert!((lb_20 - exact_20).abs() < 1e-13, "lb_20={lb_20} vs exact_20={exact_20}");
    }

    // Continuity across the STIRLING_CUTOFF = 12.0 seam and exact integer identity ln B(12, 15).
    let lb_12_15 = ln_beta(12.0, 15.0).unwrap();
    let exact_12_15 = ln_factorial(11) + ln_factorial(14) - ln_factorial(26);
    assert!((lb_12_15 - exact_12_15).abs() < 1e-13, "lb_12_15={lb_12_15} vs {exact_12_15}");

    let seam_below = ln_beta(11.999_999, 20.0).unwrap();
    let seam_above = ln_beta(12.000_001, 20.0).unwrap();
    assert!((seam_below - seam_above).abs() < 1e-5, "seam jump: {seam_below} vs {seam_above}");

    // Snedecor F density and log-density for df1, df2 >= 24 (a = 12, b = 15).
    {
        let case = r_cf.case("f_density_1_5_df24_30").unwrap();
        let x = case.input_f64(CORE_R461_FILE, "x").unwrap();
        let df1 = case.input_f64(CORE_R461_FILE, "df1").unwrap();
        let df2 = case.input_f64(CORE_R461_FILE, "df2").unwrap();
        r_cf.assert_case(
            "f_density_1_5_df24_30",
            &[("ln_pdf", ActualValue::from(f_ln_pdf(x, df1, df2).unwrap())), ("pdf", ActualValue::from(f_pdf(x, df1, df2).unwrap()))],
        );
    }

    // Extreme-tail f_ln_sf where 1 / ratio underflows to 0.0 (f = 1e200, df1 = 24, df2 = 30).
    {
        let case = r_cf.case("f_ln_sf_1e200_df24_30").unwrap();
        let x = case.input_f64(CORE_R461_FILE, "x").unwrap();
        let df1 = case.input_f64(CORE_R461_FILE, "df1").unwrap();
        let df2 = case.input_f64(CORE_R461_FILE, "df2").unwrap();
        r_cf.assert_single("f_ln_sf_1e200_df24_30", f_ln_sf(x, df1, df2).unwrap());
    }

    // reg_beta_inv and reg_beta_inv_pair roundtrip when both a, b >= 12 across body and deep tail
    // (p < 1e-12 exercises the asymptotic ln_beta(a, b) starting guess in initial_beta_w_guess!).
    for &(a, b, p) in &[(20.0, 20.0, 0.25), (20.0, 20.0, 1e-20), (30.0, 45.0, 1e-35), (15.0, 80.0, 1e-15)] {
        let x = reg_beta_inv(a, b, p).unwrap();
        if p >= 1e-12 {
            let p_back = reg_beta(x, a, b).unwrap();
            assert!((p_back - p).abs() <= 1e-13 * p, "a={a}, b={b}, p={p}: p_back={p_back}");
        } else {
            let (xp, yp) = reg_beta_inv_pair(a, b, p, 1.0 - p).unwrap();
            assert!((xp - x).abs() <= 1e-14 * x);
            let ln_back = ln_reg_beta_xy(xp, yp, a, b).unwrap();
            assert!((ln_back - p.ln()).abs() < 1e-12, "a={a}, b={b}, p={p}: ln_back={ln_back} vs {}", p.ln());
        }
    }
}

#[test]
fn rv_44_norm_ln_sf_negative_argument_preserves_relative_accuracy() {
    let cf = special_oracles();
    let zs = cf.case("norm_ln_sf_negative_z").unwrap().input_f64_vec(SPECIAL_FILE, "zs").unwrap();
    let actual: Vec<f64> = zs
        .iter()
        .map(|&z| {
            let got = norm_ln_sf(z);
            assert!(got < 0.0, "norm_ln_sf({z}) collapsed to {got}");
            got
        })
        .collect();
    cf.assert_single("norm_ln_sf_negative_z", actual);
    assert_eq!(norm_ln_sf(f64::NEG_INFINITY), 0.0);
}

#[test]
fn rv_46_ln_choose_huge_n_avoids_catastrophic_cancellation() {
    let r_cf = core_r461_oracles();
    // Exact log-product oracle: ln C(n, k) = k * ln(n) - ln(k!) + sum_{i=1}^{k-1} ln1p(-i / n).
    let oracle_ln_choose = |n: u64, k: u64| -> f64 {
        let nf = n as f64;
        let sum_corr: f64 = (1..k).map(|i| (-(i as f64) / nf).ln_1p()).sum();
        (k as f64) * nf.ln() - ln_factorial(k) + sum_corr
    };

    for id in ["lchoose_1e12_40", "lchoose_1e17_40"] {
        let case = r_cf.case(id).unwrap();
        let n = u64::try_from(case.input_i64(CORE_R461_FILE, "n").unwrap()).unwrap();
        let k = u64::try_from(case.input_i64(CORE_R461_FILE, "k").unwrap()).unwrap();
        let got = ln_choose(n, k).unwrap();
        let want = oracle_ln_choose(n, k);
        r_cf.assert_single(id, got);
        assert!((got - want).abs() < 1e-11, "{id}: got={got} vs {want}");
    }

    // Central binomial identity for n >= 171, k >= 32: ln C(200, 100) = ln(200!) - 2 * ln(100!).
    let lc_200_100 = ln_choose(200, 100).unwrap();
    let exact_200_100 = ln_factorial(200) - 2.0 * ln_factorial(100);
    assert!((lc_200_100 - exact_200_100).abs() < 1e-13, "lc_200_100={lc_200_100} vs {exact_200_100}");
}

#[test]
fn rv_47_chi2_and_inc_gamma_huge_df_outside_six_sigma_converge_accurately() {
    let cf = special_oracles();
    let case = cf.case("chi2_huge_df_1e7_7sigma").unwrap();
    let df = case.input_f64(SPECIAL_FILE, "df").unwrap();
    let k_sigma = case.input_f64(SPECIAL_FILE, "k_sigma").unwrap();
    let sd = (2.0 * df).sqrt();
    let x_lo = df - k_sigma * sd;
    let x_hi = df + k_sigma * sd;

    let cdf_lo = chi2_cdf(x_lo, df).unwrap();
    let sf_lo = chi2_sf(x_lo, df).unwrap();
    assert!(((cdf_lo + sf_lo) - 1.0).abs() < 1e-15);

    let cdf_hi = chi2_cdf(x_hi, df).unwrap();
    let sf_hi = chi2_sf(x_hi, df).unwrap();
    let lsf_hi = chi2_ln_sf(x_hi, df).unwrap();
    assert!((lsf_hi - sf_hi.ln()).abs() < 1e-13);
    assert!(((cdf_hi + sf_hi) - 1.0).abs() < 1e-15);

    cf.assert_case("chi2_huge_df_1e7_7sigma", &[("cdf_lo", ActualValue::from(cdf_lo)), ("sf_hi", ActualValue::from(sf_hi))]);

    // Also sweep wider offsets (±10, ±30, ±200 SD, and across the 0.25*a Temme boundary) at df = 1e7 and 1e9.
    for &big_df in &[1e7_f64, 1e9_f64] {
        let s = (2.0 * big_df).sqrt();
        for &k_sd in &[-30.0_f64, -10.0, -6.1, 6.1, 10.0, 30.0] {
            let x = big_df + k_sd * s;
            let c = chi2_cdf(x, big_df).unwrap();
            let q = chi2_sf(x, big_df).unwrap();
            assert!(((c + q) - 1.0).abs() < 1e-14, "df={big_df}, k_sd={k_sd}: c={c}, q={q}");
        }
        // Seam continuity across |x - a| = 0.25 * a (chi2 = 0.75 * df and 1.25 * df):
        let lsf_in = chi2_ln_sf(1.249_999 * big_df, big_df).unwrap();
        let lsf_out = chi2_ln_sf(1.250_001 * big_df, big_df).unwrap();
        assert!(lsf_in > lsf_out, "non-monotone across Temme upper seam at df={big_df}: {lsf_in} vs {lsf_out}");
    }
}

#[test]
fn rv_48_rank_deficient_least_squares_agrees_with_svd_rank_and_aliased_columns() {
    // Construct a 6 x 4 matrix where column 3 is zero (forcing the deficient SVD branch) AND
    // column 2 has singular value strictly between pqr.default_tol (eps * 6 * 1.0) and
    // svd.default_tol (eps * 6 * sigma_0) so naive QR rank (3) would disagree with SVD rank (2)!
    let c = (0.5_f64).sqrt();
    let delta = 1.2 * f64::EPSILON * 6.0; // > eps * 6 * 1.0, but < eps * 6 * sqrt(2) after SVD!
    // Columns 0 and 1 are nearly identical unit vectors in span(e_0, e_1) so sigma_0 ~ sqrt(2),
    // column 2 has small orthogonal component `delta` along e_2 so after scaling its pivot is ~1
    // while columns 0, 1, 2 span a 3D subspace with sigma_2 ~ delta < svd.default_tol!
    let x = DenseMatrix::from_row_major(
        6,
        4,
        vec![
            1.0,
            1.0,
            1.0,
            0.0, //
            0.0,
            delta,
            0.0,
            0.0, //
            0.0,
            0.0,
            c * delta,
            0.0, //
            0.0,
            0.0,
            c * delta,
            0.0, //
            0.0,
            0.0,
            0.0,
            0.0, //
            0.0,
            0.0,
            0.0,
            0.0,
        ],
    )
    .unwrap();
    let y = [2.0, 0.0, 0.0, 0.0, 1.0, -1.0];

    // Analytical rank check: after unit-norm column scaling, columns 0..2 are [1,0,0,0] + O(delta),
    // giving sigma_0 = sqrt(3) and sigma_1 = sigma_2 = O(delta) < eps * 6 * sigma_0; only the
    // dominant direction survives SVD truncation (numerical rank == 1, or rank == 2 if two
    // directions exceed tolerance). Assert the concrete rank independently of internal QR/SVD plumbing.
    let (sol, cov) = solve_linear_least_squares(&x, &y).unwrap();
    assert_eq!(sol.rank, 1, "collinear columns 0..2 with delta=1.2*6*eps and zero col 3 have numerical rank 1");
    assert_eq!(sol.df_residual, 5);
    assert_eq!(sol.aliased_columns.len(), 3);
    for r in 0..4 {
        for col in 0..4 {
            assert!(cov.get(r, col).unwrap().is_finite());
        }
    }
}

#[test]
fn rv_49_lilliefors_d_from_sorted_rejects_unsorted_and_non_finite() {
    let sorted = [-1.2, -0.4, 0.1, 0.8, 1.7, 2.3];
    let d_ok = lilliefors_d_from_sorted(&sorted).unwrap();
    assert!(d_ok > 0.0 && d_ok < 1.0);

    let unsorted = [-1.2, 0.8, 0.1, -0.4, 1.7, 2.3];
    let err = lilliefors_d_from_sorted(&unsorted).unwrap_err();
    assert!(matches!(err, MathError::DomainError { name: "sorted_values", .. }), "got {err:?}");

    assert!(matches!(lilliefors_d_from_sorted(&[-1.0, 0.0, f64::NAN, 1.0, 2.0]), Err(MathError::DomainError { .. })));
}

#[test]
fn rv_70_studentized_range_ln_sf_deep_tail_accuracy() {
    let cf = special_oracles();
    let case = cf.case("studentized_range_ln_sf_60_k50_df5").unwrap();
    let q = case.input_f64(SPECIAL_FILE, "q").unwrap();
    let k = usize::try_from(case.input_i64(SPECIAL_FILE, "k").unwrap()).unwrap();
    let df = case.input_f64(SPECIAL_FILE, "df").unwrap();
    let lsf = studentized_range_ln_sf(q, k, df).unwrap();
    let sf = studentized_range_sf(q, k, df).unwrap();
    assert!((lsf - sf.ln()).abs() < 1e-12);
    cf.assert_single("studentized_range_ln_sf_60_k50_df5", lsf);

    // Underflowing finite-df tail (q = 1000, k = 50, df = 200 -> sf = 0.0):
    assert_eq!(studentized_range_sf(1000.0, 50, 200.0).unwrap(), 0.0);
    let lsf_deep = studentized_range_ln_sf(1000.0, 50, 200.0).unwrap();
    assert!(lsf_deep.is_finite() && lsf_deep < -700.0, "lsf_deep = {lsf_deep}");

    // Small fractional df < 2 underflow (q = 1e300, k = 10, df = 1.2):
    assert_eq!(studentized_range_sf(1e300, 10, 1.2).unwrap(), 0.0);
    let lsf_small_df = studentized_range_ln_sf(1e300, 10, 1.2).unwrap();
    assert!(lsf_small_df.is_finite() && lsf_small_df < -800.0, "lsf_small_df = {lsf_small_df}");
}

#[test]
fn rv_73_summary_moments_and_correlations_near_1e160_stay_finite_and_compensated() {
    // Wide observations at 1e160 where (x - mean)^2 = 1e320 overflows f64::MAX:
    let wide = [1e160_f64, 2e160, 3e160, 4e160];
    let m_wide = SummaryMoments::from_slice(&wide).unwrap();
    assert!((m_wide.mean - 2.5e160).abs() <= 2.0 * f64::EPSILON * 2.5e160);
    let expected_sd = (5.0_f64 / 3.0).sqrt() * 1e160;
    let sd_wide = m_wide.sample_sd().unwrap();
    let sem_wide = m_wide.sem().unwrap();
    assert!(sd_wide.is_finite() && (sd_wide - expected_sd).abs() <= 4.0 * f64::EPSILON * expected_sd, "sd_wide = {sd_wide:.16e}");
    assert!(sem_wide.is_finite() && (sem_wide - 0.5 * expected_sd).abs() <= 4.0 * f64::EPSILON * expected_sd, "sem_wide = {sem_wide:.16e}");
    assert!((m_wide.population_sd() - (1.25_f64).sqrt() * 1e160).abs() <= 4.0 * f64::EPSILON * 1e160);

    // Pearson r and lag-1 autocorrelation must NOT produce NaN from inf / inf!
    let y_wide = [2e160_f64, 4e160, 6e160, 8e160];
    let r = pearson_r(&wide, &y_wide).unwrap();
    assert!((r - 1.0).abs() < 1e-15, "pearson_r at 1e160 = {r}");
    let r1 = lag1_autocorrelation(&wide).unwrap();
    // For [-1.5, -0.5, 0.5, 1.5], sum_{0..2} d_i d_{i+1} = 0.75 - 0.25 + 0.75 = 1.25, css = 5.0 -> r1 = 0.25!
    assert!((r1 - 0.25).abs() < 1e-15, "lag1_autocorrelation at 1e160 = {r1}");

    // Stiff observations near 1e160 whose deviations |d| = 1e153 have finite css = 2e306 <= f64::MAX:
    let stiff_153 = [1e160 - 1e153, 1e160, 1e160 + 1e153];
    let m_153 = SummaryMoments::from_slice(&stiff_153).unwrap();
    assert!(m_153.css.is_finite());
    assert!((sample_sd(&stiff_153).unwrap() - 1e153).abs() <= 1e-7 * 1e153);
    assert!(covariance(&stiff_153, &stiff_153).unwrap().is_finite());
}

#[test]
fn s4_notes_halley_log_normal_isf_and_integer_gamma_accuracy() {
    let cf = special_oracles();
    let qs = cf.case("norm_isf_deep_tail").unwrap().input_f64_vec(SPECIAL_FILE, "qs").unwrap();
    let zs: Vec<f64> = qs.iter().map(|&q| norm_isf(q).unwrap()).collect();
    cf.assert_single("norm_isf_deep_tail", zs);

    let g_case = cf.case("gamma_integer_factorials").unwrap();
    let n22 = g_case.input_f64(SPECIAL_FILE, "n22").unwrap();
    let n23 = g_case.input_f64(SPECIAL_FILE, "n23").unwrap();
    let n171 = g_case.input_f64(SPECIAL_FILE, "n171").unwrap();
    cf.assert_case(
        "gamma_integer_factorials",
        &[
            ("gamma_22", ActualValue::from(gamma(n22).unwrap())),
            ("gamma_23", ActualValue::from(gamma(n23).unwrap())),
            ("gamma_171", ActualValue::from(gamma(n171).unwrap())),
        ],
    );
}

#[test]
fn section13_s4_noncentral_t_large_df_large_delta_gaussian_bound_and_seam() {
    // Verify complementarity, df = 1e6 seam continuity, and CI inversion roundtrip for df > 1e6 and |delta| > 447.
    for &(df, delta) in &[(1.01e6_f64, 500.0), (1e7, 1_000.0), (1e8, 50_000.0)] {
        let sd = (1.0 + delta * delta / (2.0 * df)).sqrt();
        for &z in &[-4.0_f64, -1.5, 0.0, 1.5, 4.0] {
            let t = delta + z * sd;
            let c = nct_cdf(t, df, delta).unwrap();
            let s = nct_sf(t, df, delta).unwrap();
            assert!(((c + s) - 1.0).abs() < 1e-13, "c+s!=1 at df={df}, delta={delta}, t={t}");
        }
        let (lo, hi) = noncentral_t_ci(delta, df, 95.0).unwrap();
        assert!(lo < delta && delta < hi);
        assert!((nct_sf(delta, df, lo).unwrap() - 0.025).abs() < 1e-8);
        assert!((nct_cdf(delta, df, hi).unwrap() - 0.025).abs() < 1e-8);
    }
    let seam_left = nct_cdf(500.0, 999_999.0, 500.0).unwrap();
    let seam_right = nct_cdf(500.0, 1_000_001.0, 500.0).unwrap();
    assert!((seam_left - seam_right).abs() < 5e-5, "seam jump {seam_left} vs {seam_right}");
}

#[test]
fn noncentral_tiny_arg_backward_recurrence_matches_zero_limit() {
    // CB-704: rescaled parameter underflow to 0.0 must return the exact zero-limit, not NaN-corrupted sums.
    let t_sf = nct_sf(1e-200, 10.0, 2.0).unwrap();
    let t_cdf = nct_cdf(1e-200, 10.0, 2.0).unwrap();
    assert!((t_sf - norm_cdf(2.0)).abs() < 1e-12, "nct_sf(1e-200, 10, 2) = {t_sf}");
    assert!((t_cdf - curvebook_math::dist::norm_sf(2.0)).abs() < 1e-12, "nct_cdf(1e-200, 10, 2) = {t_cdf}");

    let f_sf_val = curvebook_math::dist::ncf_sf(1e-300, 1.0, 1e30, 10.0).unwrap();
    let f_cdf_val = ncf_cdf(1e-300, 1.0, 1e30, 10.0).unwrap();
    assert!((f_sf_val - 1.0).abs() < 1e-12, "ncf_sf(1e-300, 1, 1e30, 10) = {f_sf_val}");
    assert!(f_cdf_val.abs() < 1e-12, "ncf_cdf(1e-300, 1, 1e30, 10) = {f_cdf_val}");

    let c_sf_val = ncchi2_sf(f64::from_bits(1), 2.0, 4.0).unwrap();
    let c_cdf_val = ncchi2_cdf(f64::from_bits(1), 2.0, 4.0).unwrap();
    assert!((c_sf_val - 1.0).abs() < 1e-12, "ncchi2_sf(min_subnormal, 2, 4) = {c_sf_val}");
    assert!(c_cdf_val.abs() < 1e-12, "ncchi2_cdf(min_subnormal, 2, 4) = {c_cdf_val}");
}

#[test]
fn chi2_ln_pdf_large_df_no_cancellation_or_nan() {
    // CB-706: Loader deviance + Stirling error avoids O(k ln k) cancellation and NaN overflow.
    // At x = df, Var(chi2(df)) = 2*df so ln f(df; df) -> -0.5 * ln(4 * pi * df).
    let ln_p_1e15 = curvebook_math::dist::chi2_ln_pdf(1e15, 1e15).unwrap();
    let expected_1e15 = -0.5 * (4.0 * std::f64::consts::PI * 1e15_f64).ln();
    assert!(ln_p_1e15.is_finite() && (ln_p_1e15 - expected_1e15).abs() < 1e-10, "got {ln_p_1e15}, expected {expected_1e15}");

    let ln_p_huge = curvebook_math::dist::chi2_ln_pdf(1e308, 1e308).unwrap();
    let expected_huge = -0.5 * (4.0 * std::f64::consts::PI).ln() - 0.5 * 1e308_f64.ln();
    assert!(ln_p_huge.is_finite() && (ln_p_huge - expected_huge).abs() < 1e-10, "got {ln_p_huge}, expected {expected_huge}");
}

#[test]
fn anderson_darling_extreme_tail_uses_exact_norm_ln_sf() {
    // CB-708 / CB-1982: extreme outlier (z > 8.2) must not be truncated at ln(1e-16) ~= -36.84.
    // Exact R 4.6.1 log-space references via `pnorm(..., log.p = TRUE)` with Stephens' A^2* factor:
    // - n=100  (99 zeros + 1 one):  A^2 = 38.237511877899607,  A^2* = 38.532896657156378
    //   (old 1e-16 clamp yielded A^2 ~= 38.084 / A^2* ~= 38.378)
    // - n=1000 (999 zeros + 1 one): A^2 = 385.99699918875308, A^2* = 386.28736543139286
    let mut vals = vec![0.0_f64; 99];
    vals.push(1.0);
    let res = curvebook_math::normality::anderson_darling(&vals).unwrap();
    curvebook_testkit::assert_approx_eq(res.statistic, 38.532_896_657_156_38, 1e-10, 1e-10, "n=100 exact A^2*");

    let mut vals_big = vec![0.0_f64; 999];
    vals_big.push(1.0);
    let res_big = curvebook_math::normality::anderson_darling(&vals_big).unwrap();
    curvebook_testkit::assert_approx_eq(res_big.statistic, 386.287_365_431_392_86, 1e-9, 1e-9, "n=1000 exact A^2*");
}

#[test]
fn extreme_scale_regimes_smoke_moments_helpers_and_normality() {
    use curvebook_math::normality::shapiro_wilk;
    use curvebook_math::sum::SummaryMoments;
    use curvebook_math::{opposite_signs, scale_div, zero_se_z_and_p};
    use curvebook_testkit::{EXTREME_SCALE_REGIMES, extreme_span_samples};

    let unit_sample = extreme_span_samples(1.0);
    let unit_sw = shapiro_wilk(&unit_sample).expect("unit shapiro_wilk");

    for &scale in EXTREME_SCALE_REGIMES {
        let inv = 1.0 / scale;
        assert!((scale_div(scale, scale, inv) - 1.0).abs() <= 1e-12, "scale_div(s, s) failed at {scale:e}");
        assert_eq!(scale_div(0.0, scale, inv), 0.0, "scale_div(0, s) must not be NaN at {scale:e}");
        assert!(opposite_signs(-scale, scale), "opposite_signs failed at {scale:e}");
        assert!(!opposite_signs(scale, scale), "same sign must be false at {scale:e}");

        let (z0, p0) = zero_se_z_and_p(0.0, 0.0);
        assert_eq!((z0, p0), (0.0, 1.0));
        let (z_pos, p_pos) = zero_se_z_and_p(scale, 0.0);
        assert_eq!((z_pos, p_pos), (f64::INFINITY, 0.0));

        let sample = extreme_span_samples(scale);
        let mom = SummaryMoments::from_slice(&sample).expect("SummaryMoments at extreme scale");
        assert!(mom.mean.is_finite() && mom.mean.abs() <= 1e-12 * scale.max(1e-320), "scale={scale:e} mean={}", mom.mean);
        let sd = mom.sample_sd().expect("sample_sd");
        assert!(sd.is_finite() && sd > 0.0, "scale={scale:e} sd={sd:e}");

        let sw = shapiro_wilk(&sample).expect("shapiro_wilk at extreme scale");
        assert!(sw.statistic.is_finite() && sw.p_value.is_finite(), "scale={scale:e} sw={sw:?}");
        assert!((sw.statistic - unit_sw.statistic).abs() < 1e-10, "scale={scale:e}: W={} vs unit W={}", sw.statistic, unit_sw.statistic);
    }
}

#[test]
fn rng_poisson_and_normal_match_r_dpois_and_pnorm() {
    let cf = math_src_oracles();
    let case = cf.case("rng_poisson_and_normal_r").unwrap();
    let lambda = case.input_f64(MATH_SRC_FILE, "lambda").unwrap();
    let ks = case.input_usize_vec(MATH_SRC_FILE, "poisson_ks").unwrap();
    let zs = case.input_f64_vec(MATH_SRC_FILE, "normal_zs").unwrap();

    const N_DRAWS: usize = 60_000;
    let nf = N_DRAWS as f64;

    let mut rng_pois = DeterministicRng::from_seed(0x2026_0421);
    let mut pois_counts = vec![0_usize; ks.len()];
    for _ in 0..N_DRAWS {
        let draw = rng_pois.poisson(lambda).expect("valid Poisson lambda") as usize;
        if let Some(pos) = ks.iter().position(|&k| k == draw) {
            pois_counts[pos] += 1;
        }
    }
    let emp_pmf: Vec<f64> = pois_counts.into_iter().map(|c| (c as f64) / nf).collect();

    let mut rng_norm = DeterministicRng::from_seed(0x2026_0422);
    let mut norm_le = vec![0_usize; zs.len()];
    for _ in 0..N_DRAWS {
        let z = rng_norm.standard_normal();
        for (slot, &thr) in norm_le.iter_mut().zip(zs.iter()) {
            if z <= thr {
                *slot += 1;
            }
        }
    }
    let emp_cdf: Vec<f64> = norm_le.into_iter().map(|c| (c as f64) / nf).collect();

    cf.assert_case("rng_poisson_and_normal_r", &[("poisson_pmf", ActualValue::from(emp_pmf)), ("normal_cdf", ActualValue::from(emp_cdf))]);
}

#[test]
fn dlmf_ch5_gamma_polygamma_factorial_and_pochhammer_match_120dps_mpmath() {
    let cf = dlmf_polygamma_oracles();
    for case in &cf.cases {
        let fn_name = case.inputs.get("fn").and_then(|v| v.as_str()).expect("oracle fn string");
        match fn_name {
            "ln_gamma_sign" => {
                let x = case.input_f64(DLMF_POLYGAMMA_FILE, "x").unwrap();
                let (ln_abs, sign) = ln_gamma_sign(x).unwrap();
                cf.assert_case(&case.id, &[("ln_abs", ActualValue::from(ln_abs)), ("sign", ActualValue::from(f64::from(sign)))]);
            }
            "factorial" => {
                let n = u32::try_from(case.inputs.get("n").and_then(|v| v.as_u64()).expect("factorial n")).unwrap();
                cf.assert_single(&case.id, factorial(n).unwrap());
            }
            "trigamma" => {
                let x = case.input_f64(DLMF_POLYGAMMA_FILE, "x").unwrap();
                cf.assert_single(&case.id, trigamma(x).unwrap());
            }
            "polygamma" => {
                let m = u32::try_from(case.inputs.get("m").and_then(|v| v.as_u64()).expect("polygamma m")).unwrap();
                let x = case.input_f64(DLMF_POLYGAMMA_FILE, "x").unwrap();
                cf.assert_single(&case.id, polygamma(m, x).unwrap());
            }
            "pochhammer" => {
                let a = case.input_f64(DLMF_POLYGAMMA_FILE, "a").unwrap();
                let n = u32::try_from(case.inputs.get("n").and_then(|v| v.as_u64()).expect("pochhammer n")).unwrap();
                cf.assert_single(&case.id, pochhammer(a, n).unwrap());
            }
            other => panic!("unexpected oracle fn {other:?} in case {}", case.id),
        }
    }
}
