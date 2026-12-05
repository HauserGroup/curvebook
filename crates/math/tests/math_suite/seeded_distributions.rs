//! Seeded R 4.6.1 generated distribution & special-function sweep tests (`R28.9`).
//!
//! Oracle case file:
//! - `crates/math/tests/oracles/seeded_distributions.json` (generated deterministically by
//!   `crates/math/tests/reference/seeded_distributions.R`, seed `280901`, bundled R 4.6.1 `base`/`stats`).

use curvebook_math::dist::core::{
    chi2_cdf, chi2_isf, chi2_ln_pdf, chi2_ln_sf, chi2_pdf, chi2_ppf, chi2_sf, f_cdf, f_isf, f_ln_pdf, f_ln_sf, f_pdf, f_ppf, f_sf, norm_cdf,
    norm_isf, norm_ln_pdf, norm_ln_sf, norm_ln_two_sided_p, norm_pdf, norm_ppf, norm_sf, norm_two_sided_isf, norm_two_sided_p, student_t_cdf,
    student_t_isf, student_t_ln_pdf, student_t_ln_sf, student_t_pdf, student_t_ppf, student_t_sf, student_t_two_sided_isf, student_t_two_sided_p,
};
use curvebook_math::dist::noncentral::{ncchi2_cdf, ncchi2_sf, ncf_cdf, ncf_sf, nct_cdf, nct_sf};
use curvebook_math::dist::studentized_range::{studentized_range_cdf, studentized_range_isf, studentized_range_sf};
use curvebook_math::special::{
    bessel_i, bessel_j, bessel_k, bessel_y, digamma, erf, erfc, erfc_inv, erfcx, gamma, ln_beta, ln_choose, ln_factorial, ln_gamma, ln_reg_beta_xy,
    ln_reg_gamma_p, ln_reg_gamma_q, reg_beta_c_inv, reg_beta_inv, reg_beta_xy, reg_gamma_p, reg_gamma_p_inv, reg_gamma_q, reg_gamma_q_inv,
};
use curvebook_testkit::oracle::{ActualValue, CaseFile};

const FILE: &str = "crates/math/tests/oracles/seeded_distributions.json";

fn oracles() -> CaseFile {
    CaseFile::from_json_str(FILE, include_str!("../oracles/seeded_distributions.json")).unwrap()
}

#[test]
fn seeded_normal_sweep_and_quantiles() {
    let cf = oracles();
    {
        let case = cf.case("normal_seeded_sweep").unwrap();
        let zs = case.input_f64_vec(FILE, "z").unwrap();
        cf.assert_case(
            "normal_seeded_sweep",
            &[
                ("pdf", ActualValue::from(zs.iter().map(|&z| norm_pdf(z)).collect::<Vec<_>>())),
                ("ln_pdf", ActualValue::from(zs.iter().map(|&z| norm_ln_pdf(z)).collect::<Vec<_>>())),
                ("cdf", ActualValue::from(zs.iter().map(|&z| norm_cdf(z)).collect::<Vec<_>>())),
                ("sf", ActualValue::from(zs.iter().map(|&z| norm_sf(z)).collect::<Vec<_>>())),
                ("ln_sf", ActualValue::from(zs.iter().map(|&z| norm_ln_sf(z)).collect::<Vec<_>>())),
                ("two_sided_p", ActualValue::from(zs.iter().map(|&z| norm_two_sided_p(z)).collect::<Vec<_>>())),
                ("ln_two_sided_p", ActualValue::from(zs.iter().map(|&z| norm_ln_two_sided_p(z)).collect::<Vec<_>>())),
            ],
        );
    }
    {
        let case = cf.case("normal_quantiles_seeded").unwrap();
        let ps = case.input_f64_vec(FILE, "p").unwrap();
        let alphas = case.input_f64_vec(FILE, "alpha").unwrap();
        cf.assert_case(
            "normal_quantiles_seeded",
            &[
                ("ppf", ActualValue::from(ps.iter().map(|&p| norm_ppf(p).unwrap()).collect::<Vec<_>>())),
                ("isf", ActualValue::from(ps.iter().map(|&p| norm_isf(p).unwrap()).collect::<Vec<_>>())),
                ("two_sided_isf", ActualValue::from(alphas.iter().map(|&a| norm_two_sided_isf(a).unwrap()).collect::<Vec<_>>())),
            ],
        );
    }
}

#[test]
fn seeded_student_t_sweep_and_quantiles() {
    let cf = oracles();
    {
        let case = cf.case("student_t_seeded_sweep").unwrap();
        let ts = case.input_f64_vec(FILE, "t").unwrap();
        let dfs = case.input_f64_vec(FILE, "df").unwrap();
        cf.assert_case(
            "student_t_seeded_sweep",
            &[
                ("pdf", ActualValue::from(ts.iter().zip(&dfs).map(|(&t, &df)| student_t_pdf(t, df).unwrap()).collect::<Vec<_>>())),
                ("ln_pdf", ActualValue::from(ts.iter().zip(&dfs).map(|(&t, &df)| student_t_ln_pdf(t, df).unwrap()).collect::<Vec<_>>())),
                ("cdf", ActualValue::from(ts.iter().zip(&dfs).map(|(&t, &df)| student_t_cdf(t, df).unwrap()).collect::<Vec<_>>())),
                ("sf", ActualValue::from(ts.iter().zip(&dfs).map(|(&t, &df)| student_t_sf(t, df).unwrap()).collect::<Vec<_>>())),
                ("ln_sf", ActualValue::from(ts.iter().zip(&dfs).map(|(&t, &df)| student_t_ln_sf(t, df).unwrap()).collect::<Vec<_>>())),
                ("two_sided_p", ActualValue::from(ts.iter().zip(&dfs).map(|(&t, &df)| student_t_two_sided_p(t, df).unwrap()).collect::<Vec<_>>())),
            ],
        );
    }
    {
        let case = cf.case("student_t_quantiles_seeded").unwrap();
        let ps = case.input_f64_vec(FILE, "p").unwrap();
        let alphas = case.input_f64_vec(FILE, "alpha").unwrap();
        let dfs = case.input_f64_vec(FILE, "df").unwrap();
        cf.assert_case(
            "student_t_quantiles_seeded",
            &[
                ("ppf", ActualValue::from(ps.iter().zip(&dfs).map(|(&p, &df)| student_t_ppf(p, df).unwrap()).collect::<Vec<_>>())),
                ("isf", ActualValue::from(ps.iter().zip(&dfs).map(|(&p, &df)| student_t_isf(p, df).unwrap()).collect::<Vec<_>>())),
                (
                    "two_sided_isf",
                    ActualValue::from(alphas.iter().zip(&dfs).map(|(&a, &df)| student_t_two_sided_isf(a, df).unwrap()).collect::<Vec<_>>()),
                ),
            ],
        );
    }
}

#[test]
fn seeded_chi2_and_f_sweeps_and_quantiles() {
    let cf = oracles();
    {
        let case = cf.case("chi2_seeded_sweep").unwrap();
        let xs = case.input_f64_vec(FILE, "x").unwrap();
        let dfs = case.input_f64_vec(FILE, "df").unwrap();
        cf.assert_case(
            "chi2_seeded_sweep",
            &[
                ("pdf", ActualValue::from(xs.iter().zip(&dfs).map(|(&x, &df)| chi2_pdf(x, df).unwrap()).collect::<Vec<_>>())),
                ("ln_pdf", ActualValue::from(xs.iter().zip(&dfs).map(|(&x, &df)| chi2_ln_pdf(x, df).unwrap()).collect::<Vec<_>>())),
                ("cdf", ActualValue::from(xs.iter().zip(&dfs).map(|(&x, &df)| chi2_cdf(x, df).unwrap()).collect::<Vec<_>>())),
                ("sf", ActualValue::from(xs.iter().zip(&dfs).map(|(&x, &df)| chi2_sf(x, df).unwrap()).collect::<Vec<_>>())),
                ("ln_sf", ActualValue::from(xs.iter().zip(&dfs).map(|(&x, &df)| chi2_ln_sf(x, df).unwrap()).collect::<Vec<_>>())),
            ],
        );
    }
    {
        let case = cf.case("chi2_quantiles_seeded").unwrap();
        let ps = case.input_f64_vec(FILE, "p").unwrap();
        let dfs = case.input_f64_vec(FILE, "df").unwrap();
        cf.assert_case(
            "chi2_quantiles_seeded",
            &[
                ("ppf", ActualValue::from(ps.iter().zip(&dfs).map(|(&p, &df)| chi2_ppf(p, df).unwrap()).collect::<Vec<_>>())),
                ("isf", ActualValue::from(ps.iter().zip(&dfs).map(|(&p, &df)| chi2_isf(p, df).unwrap()).collect::<Vec<_>>())),
            ],
        );
    }
    {
        let case = cf.case("f_seeded_sweep").unwrap();
        let xs = case.input_f64_vec(FILE, "x").unwrap();
        let df1s = case.input_f64_vec(FILE, "df1").unwrap();
        let df2s = case.input_f64_vec(FILE, "df2").unwrap();
        cf.assert_case(
            "f_seeded_sweep",
            &[
                ("pdf", ActualValue::from(xs.iter().enumerate().map(|(i, &x)| f_pdf(x, df1s[i], df2s[i]).unwrap()).collect::<Vec<_>>())),
                ("ln_pdf", ActualValue::from(xs.iter().enumerate().map(|(i, &x)| f_ln_pdf(x, df1s[i], df2s[i]).unwrap()).collect::<Vec<_>>())),
                ("cdf", ActualValue::from(xs.iter().enumerate().map(|(i, &x)| f_cdf(x, df1s[i], df2s[i]).unwrap()).collect::<Vec<_>>())),
                ("sf", ActualValue::from(xs.iter().enumerate().map(|(i, &x)| f_sf(x, df1s[i], df2s[i]).unwrap()).collect::<Vec<_>>())),
                ("ln_sf", ActualValue::from(xs.iter().enumerate().map(|(i, &x)| f_ln_sf(x, df1s[i], df2s[i]).unwrap()).collect::<Vec<_>>())),
            ],
        );
    }
    {
        let case = cf.case("f_quantiles_seeded").unwrap();
        let ps = case.input_f64_vec(FILE, "p").unwrap();
        let df1s = case.input_f64_vec(FILE, "df1").unwrap();
        let df2s = case.input_f64_vec(FILE, "df2").unwrap();
        cf.assert_case(
            "f_quantiles_seeded",
            &[
                ("ppf", ActualValue::from(ps.iter().enumerate().map(|(i, &p)| f_ppf(p, df1s[i], df2s[i]).unwrap()).collect::<Vec<_>>())),
                ("isf", ActualValue::from(ps.iter().enumerate().map(|(i, &p)| f_isf(p, df1s[i], df2s[i]).unwrap()).collect::<Vec<_>>())),
            ],
        );
    }
}

#[test]
fn seeded_beta_gamma_binomial_and_poisson_sweeps() {
    let cf = oracles();
    {
        let case = cf.case("beta_seeded_sweep").unwrap();
        let xs = case.input_f64_vec(FILE, "x").unwrap();
        let a_s = case.input_f64_vec(FILE, "a").unwrap();
        let b_s = case.input_f64_vec(FILE, "b").unwrap();
        cf.assert_case(
            "beta_seeded_sweep",
            &[
                ("cdf", ActualValue::from(xs.iter().enumerate().map(|(i, &x)| reg_beta_xy(x, 1.0 - x, a_s[i], b_s[i]).unwrap()).collect::<Vec<_>>())),
                ("sf", ActualValue::from(xs.iter().enumerate().map(|(i, &x)| reg_beta_xy(1.0 - x, x, b_s[i], a_s[i]).unwrap()).collect::<Vec<_>>())),
                (
                    "ln_cdf",
                    ActualValue::from(xs.iter().enumerate().map(|(i, &x)| ln_reg_beta_xy(x, 1.0 - x, a_s[i], b_s[i]).unwrap()).collect::<Vec<_>>()),
                ),
                (
                    "ln_sf",
                    ActualValue::from(xs.iter().enumerate().map(|(i, &x)| ln_reg_beta_xy(1.0 - x, x, b_s[i], a_s[i]).unwrap()).collect::<Vec<_>>()),
                ),
            ],
        );
    }
    {
        let case = cf.case("beta_quantiles_seeded").unwrap();
        let ps = case.input_f64_vec(FILE, "p").unwrap();
        let a_s = case.input_f64_vec(FILE, "a").unwrap();
        let b_s = case.input_f64_vec(FILE, "b").unwrap();
        cf.assert_case(
            "beta_quantiles_seeded",
            &[
                ("ppf", ActualValue::from(ps.iter().enumerate().map(|(i, &p)| reg_beta_inv(a_s[i], b_s[i], p).unwrap()).collect::<Vec<_>>())),
                ("isf", ActualValue::from(ps.iter().enumerate().map(|(i, &p)| reg_beta_c_inv(a_s[i], b_s[i], p).unwrap()).collect::<Vec<_>>())),
            ],
        );
    }
    {
        let case = cf.case("gamma_seeded_sweep").unwrap();
        let xs = case.input_f64_vec(FILE, "x").unwrap();
        let a_s = case.input_f64_vec(FILE, "a").unwrap();
        cf.assert_case(
            "gamma_seeded_sweep",
            &[
                ("cdf", ActualValue::from(xs.iter().zip(&a_s).map(|(&x, &a)| reg_gamma_p(a, x).unwrap()).collect::<Vec<_>>())),
                ("sf", ActualValue::from(xs.iter().zip(&a_s).map(|(&x, &a)| reg_gamma_q(a, x).unwrap()).collect::<Vec<_>>())),
                ("ln_cdf", ActualValue::from(xs.iter().zip(&a_s).map(|(&x, &a)| ln_reg_gamma_p(a, x).unwrap()).collect::<Vec<_>>())),
                ("ln_sf", ActualValue::from(xs.iter().zip(&a_s).map(|(&x, &a)| ln_reg_gamma_q(a, x).unwrap()).collect::<Vec<_>>())),
            ],
        );
    }
    {
        let case = cf.case("gamma_quantiles_seeded").unwrap();
        let ps = case.input_f64_vec(FILE, "p").unwrap();
        let a_s = case.input_f64_vec(FILE, "a").unwrap();
        cf.assert_case(
            "gamma_quantiles_seeded",
            &[
                ("ppf", ActualValue::from(ps.iter().zip(&a_s).map(|(&p, &a)| reg_gamma_p_inv(a, p).unwrap()).collect::<Vec<_>>())),
                ("isf", ActualValue::from(ps.iter().zip(&a_s).map(|(&p, &a)| reg_gamma_q_inv(a, p).unwrap()).collect::<Vec<_>>())),
            ],
        );
    }
    {
        let case = cf.case("binomial_seeded_sweep").unwrap();
        let ks = case.input_usize_vec(FILE, "k").unwrap();
        let ns = case.input_usize_vec(FILE, "n").unwrap();
        let ps = case.input_f64_vec(FILE, "p").unwrap();
        cf.assert_case(
            "binomial_seeded_sweep",
            &[
                (
                    "cdf",
                    ActualValue::from(
                        ks.iter()
                            .enumerate()
                            .map(|(i, &k)| reg_beta_xy(1.0 - ps[i], ps[i], (ns[i] - k) as f64, (k + 1) as f64).unwrap())
                            .collect::<Vec<_>>(),
                    ),
                ),
                (
                    "sf",
                    ActualValue::from(
                        ks.iter()
                            .enumerate()
                            .map(|(i, &k)| reg_beta_xy(ps[i], 1.0 - ps[i], (k + 1) as f64, (ns[i] - k) as f64).unwrap())
                            .collect::<Vec<_>>(),
                    ),
                ),
                (
                    "ln_pmf",
                    ActualValue::from(
                        ks.iter()
                            .enumerate()
                            .map(|(i, &k)| {
                                ln_choose(ns[i] as u64, k as u64).unwrap() + (k as f64) * ps[i].ln() + ((ns[i] - k) as f64) * (-ps[i]).ln_1p()
                            })
                            .collect::<Vec<_>>(),
                    ),
                ),
            ],
        );
    }
    {
        let case = cf.case("poisson_seeded_sweep").unwrap();
        let ks = case.input_usize_vec(FILE, "k").unwrap();
        let lambdas = case.input_f64_vec(FILE, "lambda").unwrap();
        cf.assert_case(
            "poisson_seeded_sweep",
            &[
                ("cdf", ActualValue::from(ks.iter().zip(&lambdas).map(|(&k, &lam)| reg_gamma_q((k + 1) as f64, lam).unwrap()).collect::<Vec<_>>())),
                ("sf", ActualValue::from(ks.iter().zip(&lambdas).map(|(&k, &lam)| reg_gamma_p((k + 1) as f64, lam).unwrap()).collect::<Vec<_>>())),
                (
                    "ln_pmf",
                    ActualValue::from(
                        ks.iter().zip(&lambdas).map(|(&k, &lam)| (k as f64) * lam.ln() - lam - ln_factorial(k as u64)).collect::<Vec<_>>(),
                    ),
                ),
            ],
        );
    }
}

#[test]
fn seeded_special_functions_noncentral_and_tukey() {
    let cf = oracles();
    {
        let case = cf.case("special_gamma_beta_erf_seeded").unwrap();
        let x_pos = case.input_f64_vec(FILE, "x_pos").unwrap();
        let b_a = case.input_f64_vec(FILE, "b_a").unwrap();
        let b_b = case.input_f64_vec(FILE, "b_b").unwrap();
        let x_erf = case.input_f64_vec(FILE, "x_erf").unwrap();
        let q_erfc = case.input_f64_vec(FILE, "q_erfc").unwrap();
        cf.assert_case(
            "special_gamma_beta_erf_seeded",
            &[
                ("ln_gamma", ActualValue::from(x_pos.iter().map(|&x| ln_gamma(x).unwrap()).collect::<Vec<_>>())),
                ("gamma", ActualValue::from(x_pos.iter().map(|&x| gamma(x).unwrap()).collect::<Vec<_>>())),
                ("digamma", ActualValue::from(x_pos.iter().map(|&x| digamma(x).unwrap()).collect::<Vec<_>>())),
                ("ln_beta", ActualValue::from(b_a.iter().zip(&b_b).map(|(&a, &b)| ln_beta(a, b).unwrap()).collect::<Vec<_>>())),
                ("erf", ActualValue::from(x_erf.iter().map(|&x| erf(x)).collect::<Vec<_>>())),
                ("erfc", ActualValue::from(x_erf.iter().map(|&x| erfc(x)).collect::<Vec<_>>())),
                ("erfcx", ActualValue::from(x_erf.iter().copied().filter(|&x| x >= 0.0).map(erfcx).collect::<Vec<_>>())),
                ("erfc_inv", ActualValue::from(q_erfc.iter().map(|&q| erfc_inv(q).unwrap()).collect::<Vec<_>>())),
            ],
        );
    }
    {
        let case = cf.case("special_bessel_seeded").unwrap();
        let ns = case.input_usize_vec(FILE, "n").unwrap();
        let xs = case.input_f64_vec(FILE, "x").unwrap();
        cf.assert_case(
            "special_bessel_seeded",
            &[
                ("bessel_j", ActualValue::from(ns.iter().zip(&xs).map(|(&n, &x)| bessel_j(n as i32, x).unwrap()).collect::<Vec<_>>())),
                ("bessel_y", ActualValue::from(ns.iter().zip(&xs).map(|(&n, &x)| bessel_y(n as i32, x).unwrap()).collect::<Vec<_>>())),
                ("bessel_i", ActualValue::from(ns.iter().zip(&xs).map(|(&n, &x)| bessel_i(n as i32, x).unwrap()).collect::<Vec<_>>())),
                ("bessel_k", ActualValue::from(ns.iter().zip(&xs).map(|(&n, &x)| bessel_k(n as i32, x).unwrap()).collect::<Vec<_>>())),
            ],
        );
    }
    {
        let case = cf.case("noncentral_and_tukey_seeded").unwrap();
        let nct_t = case.input_f64_vec(FILE, "nct_t").unwrap();
        let nct_df = case.input_f64_vec(FILE, "nct_df").unwrap();
        let nct_ncp = case.input_f64_vec(FILE, "nct_ncp").unwrap();
        let nc2_x = case.input_f64_vec(FILE, "nc2_x").unwrap();
        let nc2_df = case.input_f64_vec(FILE, "nc2_df").unwrap();
        let nc2_ncp = case.input_f64_vec(FILE, "nc2_ncp").unwrap();
        let ncf_x = case.input_f64_vec(FILE, "ncf_x").unwrap();
        let ncf_df1 = case.input_f64_vec(FILE, "ncf_df1").unwrap();
        let ncf_df2 = case.input_f64_vec(FILE, "ncf_df2").unwrap();
        let ncf_ncp = case.input_f64_vec(FILE, "ncf_ncp").unwrap();
        let tuk_q = case.input_f64_vec(FILE, "tuk_q").unwrap();
        let tuk_k = case.input_usize_vec(FILE, "tuk_k").unwrap();
        let tuk_df = case.input_f64_vec(FILE, "tuk_df").unwrap();
        let tuk_alpha = case.input_f64_vec(FILE, "tuk_alpha").unwrap();

        cf.assert_case(
            "noncentral_and_tukey_seeded",
            &[
                (
                    "nct_cdf",
                    ActualValue::from(nct_t.iter().enumerate().map(|(i, &t)| nct_cdf(t, nct_df[i], nct_ncp[i]).unwrap()).collect::<Vec<_>>()),
                ),
                ("nct_sf", ActualValue::from(nct_t.iter().enumerate().map(|(i, &t)| nct_sf(t, nct_df[i], nct_ncp[i]).unwrap()).collect::<Vec<_>>())),
                (
                    "ncchi2_cdf",
                    ActualValue::from(nc2_x.iter().enumerate().map(|(i, &x)| ncchi2_cdf(x, nc2_df[i], nc2_ncp[i]).unwrap()).collect::<Vec<_>>()),
                ),
                (
                    "ncchi2_sf",
                    ActualValue::from(nc2_x.iter().enumerate().map(|(i, &x)| ncchi2_sf(x, nc2_df[i], nc2_ncp[i]).unwrap()).collect::<Vec<_>>()),
                ),
                (
                    "ncf_cdf",
                    ActualValue::from(
                        ncf_x.iter().enumerate().map(|(i, &x)| ncf_cdf(x, ncf_df1[i], ncf_df2[i], ncf_ncp[i]).unwrap()).collect::<Vec<_>>(),
                    ),
                ),
                (
                    "ncf_sf",
                    ActualValue::from(
                        ncf_x.iter().enumerate().map(|(i, &x)| ncf_sf(x, ncf_df1[i], ncf_df2[i], ncf_ncp[i]).unwrap()).collect::<Vec<_>>(),
                    ),
                ),
                (
                    "tukey_cdf",
                    ActualValue::from(
                        tuk_q.iter().enumerate().map(|(i, &q)| studentized_range_cdf(q, tuk_k[i], tuk_df[i]).unwrap()).collect::<Vec<_>>(),
                    ),
                ),
                (
                    "tukey_sf",
                    ActualValue::from(
                        tuk_q.iter().enumerate().map(|(i, &q)| studentized_range_sf(q, tuk_k[i], tuk_df[i]).unwrap()).collect::<Vec<_>>(),
                    ),
                ),
                (
                    "tukey_isf",
                    ActualValue::from(
                        tuk_alpha.iter().enumerate().map(|(i, &a)| studentized_range_isf(a, tuk_k[i], tuk_df[i]).unwrap()).collect::<Vec<_>>(),
                    ),
                ),
            ],
        );
    }
}
