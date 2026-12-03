//! Independent D1 oracle tests closing numerical coverage gaps in `curvebook-math`.
//!
//! Provenance:
//! - Black-box reference values were computed in base R 4.5.2 (`dnorm`, `pnorm`, `qnorm`, `dt`,
//!   `pt`, `dchisq`, `qtukey`, `ptukey`, `lgamma`, `digamma`, `pbeta`, `beta`, `pgamma`, `gamma`,
//!   `quantile(..., type=6|7)`, `shapiro.test`, `rank(..., ties.method="average")`, `chol`,
//!   `determinant`, `solve`, `eigen`, `svd`, `MASS::ginv`, `var`, and `integrate` for Dunnett's
//!   exact 1D factor-correlated multivariate-t integral) and verified analytical identities.

use curvebook_math::dist::core::{chi2_ln_pdf, chi2_pdf, norm_ln_pdf, norm_ln_two_sided_p, norm_pdf, norm_ppf, student_t_cdf, student_t_pdf};
use curvebook_math::dist::dunnett::{dunnett_one_sided_crit_loadings, dunnett_one_sided_p_loadings, dunnett_two_sided_crit_loadings};
use curvebook_math::dist::lilliefors::{lilliefors_d_from_sorted, lilliefors_p_value};
use curvebook_math::dist::studentized_range::{StudentizedRangeCache, studentized_range_ppf};
use curvebook_math::linalg::cholesky::{cholesky, sym_eigen};
use curvebook_math::linalg::matrix::DenseMatrix;
use curvebook_math::linalg::qr::qr_col_pivoted;
use curvebook_math::linalg::svd::svd;
use curvebook_math::normality::{anderson_darling, average_ranks, dagostino_pearson, shapiro_wilk};
use curvebook_math::quad::{gauss_legendre_32, gauss_legendre_64};
use curvebook_math::quantile::{quantile_type6_sorted, quantile_type7_sorted};
use curvebook_math::roots::safeguarded_halley_step;
use curvebook_math::rout::{compute_rsdr, rout_detect_outliers_core};
use curvebook_math::special::gamma::{aln1p_minus_arg, deviance_bd0, digamma, ln_gamma, stirling_err};
use curvebook_math::special::inc_beta::ibeta;
use curvebook_math::special::inc_gamma::{igamma, igammac};
use curvebook_math::sum::{SummaryMoments, centered_sum_of_squares, sample_variance};

fn assert_close(label: &str, actual: f64, expected: f64, rel_tol: f64, abs_tol: f64) {
    assert!(actual.is_finite(), "{label}: expected finite {expected:.16e}, got {actual:?}");
    let err = (actual - expected).abs();
    let limit = abs_tol.max(rel_tol * expected.abs());
    assert!(err <= limit, "{label}: actual={actual:.16e}, expected={expected:.16e}, err={err:.3e} > limit={limit:.3e}");
}

#[test]
fn norm_pdf_ln_pdf_ln_two_sided_p_and_ppf_match_r_4_5_2() {
    struct NormCase {
        z: f64,
        pdf: f64,
        ln_pdf: f64,
        ln_two_sided_p: f64,
    }
    // oracle: R 4.5.2 dnorm(z), dnorm(z, log=TRUE), log(2) + pnorm(-abs(z), log.p=TRUE)
    let cases = [
        NormCase { z: -5.0, pdf: 1.486_719_514_734_297_7e-6, ln_pdf: -13.418_938_533_204_672, ln_two_sided_p: -14.371_851_213_428_78 },
        NormCase { z: -1.96, pdf: 0.058_440_944_333_451_47, ln_pdf: -2.839_738_533_204_672_5, ln_two_sided_p: -2.995_816_471_169_693 },
        NormCase { z: 0.0, pdf: 0.398_942_280_401_432_7, ln_pdf: -0.918_938_533_204_672_8, ln_two_sided_p: 0.0 },
        NormCase { z: 1.0, pdf: 0.241_970_724_519_143_37, ln_pdf: -1.418_938_533_204_672_7, ln_two_sided_p: -1.147_874_464_449_318_4 },
        NormCase { z: 3.5, pdf: 8.726_826_950_457_601e-4, ln_pdf: -7.043_938_533_204_673, ln_two_sided_p: -7.672_918_127_784_149 },
        NormCase { z: 10.0, pdf: 7.694_598_626_706_42e-23, ln_pdf: -50.918_938_533_204_674, ln_two_sided_p: -52.538_137_969_952_52 },
    ];
    for c in cases {
        assert_close(&format!("norm_pdf({})", c.z), norm_pdf(c.z), c.pdf, 1e-13, 1e-30);
        assert_close(&format!("norm_ln_pdf({})", c.z), norm_ln_pdf(c.z), c.ln_pdf, 1e-13, 1e-14);
        assert_close(&format!("norm_ln_two_sided_p({})", c.z), norm_ln_two_sided_p(c.z), c.ln_two_sided_p, 1e-12, 1e-14);
    }

    struct PpfCase {
        p: f64,
        expected: f64,
    }
    // oracle: R 4.5.2 qnorm(p)
    let ppf_cases = [
        PpfCase { p: 1e-12, expected: -7.034_483_825_301_132 },
        PpfCase { p: 1e-6, expected: -4.753_424_308_822_899 },
        PpfCase { p: 0.025, expected: -1.959_963_984_540_053_8 },
        PpfCase { p: 0.5, expected: 0.0 },
        PpfCase { p: 0.975, expected: 1.959_963_984_540_053_4 },
        PpfCase { p: 1.0 - 1e-6, expected: 4.753_424_308_817_086 },
    ];
    for c in ppf_cases {
        let actual = norm_ppf(c.p).unwrap();
        assert_close(&format!("norm_ppf({})", c.p), actual, c.expected, 1e-12, 1e-13);
    }

    // Degenerate inputs.
    assert!(norm_pdf(f64::NAN).is_nan());
    assert!(norm_ln_pdf(f64::NAN).is_nan());
    assert!(norm_ln_two_sided_p(f64::NAN).is_nan());
    assert!(norm_ppf(-0.01).is_err());
    assert!(norm_ppf(1.01).is_err());
    assert!(norm_ppf(f64::NAN).is_err());
}

#[test]
fn student_t_and_chi2_pdf_cdf_match_r_4_5_2() {
    struct StudentTCase {
        t: f64,
        df: f64,
        pdf: f64,
        cdf: f64,
    }
    // oracle: R 4.5.2 dt(t, df) and pt(t, df)
    let t_cases = [
        StudentTCase { t: 0.0, df: 1.0, pdf: std::f64::consts::FRAC_1_PI, cdf: 0.5 },
        StudentTCase { t: 1.5, df: 3.0, pdf: 0.120_017_174_513_587_41, cdf: 0.884_708_067_377_588_6 },
        StudentTCase { t: -2.25, df: 10.0, pdf: 0.040_891_849_988_948_95, cdf: 0.024_089_825_125_755_932 },
        StudentTCase { t: 4.0, df: 30.0, pdf: 5.247_164_401_974_084e-4, cdf: 0.999_809_077_181_958_1 },
        StudentTCase { t: -0.75, df: 100.0, pdf: 0.299_780_406_960_289_1, cdf: 0.227_507_820_202_789_8 },
    ];
    for c in t_cases {
        assert_close(&format!("student_t_pdf({}, {})", c.t, c.df), student_t_pdf(c.t, c.df).unwrap(), c.pdf, 1e-12, 1e-15);
        assert_close(&format!("student_t_cdf({}, {})", c.t, c.df), student_t_cdf(c.t, c.df).unwrap(), c.cdf, 1e-12, 1e-15);
    }

    struct Chi2Case {
        x: f64,
        df: f64,
        pdf: f64,
        ln_pdf: f64,
    }
    // oracle: R 4.5.2 dchisq(x, df) and dchisq(x, df, log=TRUE)
    let chi2_cases = [
        Chi2Case { x: 0.5, df: 1.0, pdf: 0.439_391_289_467_722_43, ln_pdf: -0.822_364_942_924_700_2 },
        Chi2Case { x: 2.0, df: 2.0, pdf: 0.183_939_720_585_721_17, ln_pdf: -1.693_147_180_559_945_4 },
        Chi2Case { x: 5.5, df: 4.0, pdf: 0.087_900_809_159_222_92, ln_pdf: -2.431_546_268_881_465_5 },
        Chi2Case { x: 18.0, df: 10.0, pdf: 0.016_868_577_596_098_014, ln_pdf: -4.082_302_701_563_013 },
        Chi2Case { x: 45.0, df: 30.0, pdf: 0.008_269_724_907_930_784, ln_pdf: -4.795_154_034_353_384 },
    ];
    for c in chi2_cases {
        assert_close(&format!("chi2_pdf({}, {})", c.x, c.df), chi2_pdf(c.x, c.df).unwrap(), c.pdf, 1e-12, 1e-15);
        assert_close(&format!("chi2_ln_pdf({}, {})", c.x, c.df), chi2_ln_pdf(c.x, c.df).unwrap(), c.ln_pdf, 1e-12, 1e-14);
    }

    // Degenerate inputs.
    assert!(student_t_pdf(0.0, 0.0).is_err());
    assert!(student_t_cdf(f64::NAN, 5.0).is_err());
    assert!(chi2_pdf(-1.0, 4.0).is_err());
    assert!(chi2_ln_pdf(1.0, 0.0).is_err());
}

#[test]
fn studentized_range_ppf_batch_and_dunnett_loadings_match_r_4_5_2() {
    struct QtukeyCase {
        p: f64,
        k: usize,
        df: f64,
        expected: f64,
    }
    // oracle: R 4.5.2 qtukey(p, k, df)
    let ppf_cases = [
        QtukeyCase { p: 0.95, k: 3, df: 12.0, expected: 3.772_928_959_408_365 },
        QtukeyCase { p: 0.99, k: 5, df: 20.0, expected: 5.293_252_511_688_261 },
        QtukeyCase { p: 0.90, k: 4, df: 8.0, expected: 3.834_155_755_336_279 },
        QtukeyCase { p: 0.95, k: 6, df: 60.0, expected: 4.163_160_815_606_313 },
    ];
    for c in ppf_cases {
        assert_close(&format!("qtukey({}, {}, {})", c.p, c.k, c.df), studentized_range_ppf(c.p, c.k, c.df).unwrap(), c.expected, 1e-6, 1e-7);
    }

    // oracle: R 4.5.2 ptukey(c(3.5, 4.2, 5.1), 4, 15, lower.tail=FALSE)
    let mut ws = StudentizedRangeCache::new();
    let qs = [3.5, 4.2, 5.1];
    let sf_expected = [0.105_110_088_481_836_12, 0.042_377_291_576_832_23, 0.012_350_171_604_650_35];
    let sf_batch = ws.sf_batch(&qs, 4, 15.0).unwrap();
    let max_sf_batch = ws.max_sf_batch(&qs, 1, 4, 15.0).unwrap();
    for i in 0..qs.len() {
        assert_close(&format!("sf_batch[{i}]"), sf_batch[i], sf_expected[i], 1e-6, 1e-7);
        assert_close(&format!("max_sf_batch[{i}]"), max_sf_batch[i], sf_expected[i], 1e-6, 1e-7);
    }
    // oracle: R 4.5.2 qtukey(0.95, 3, 12) for r=1
    assert_close("max_isf(r=1)", ws.max_isf(0.05, 1, 3, 12.0).unwrap(), 3.772_928_959_408_365, 1e-6, 1e-7);

    // Dunnett unequal-group-size factor loadings lambda = (0.5, 0.6, 0.7).
    // oracle: R 4.5.2 exact 1D Dunnett (1955) integral via integrate() and uniroot()
    let loadings = [0.5, 0.6, 0.7];
    assert_close("dunnett_1s_p(df=20)", dunnett_one_sided_p_loadings(2.1, 20.0, &loadings).unwrap(), 0.063_587_012_797_8, 1e-5, 1e-6);
    assert_close("dunnett_1s_p(df=Inf)", dunnett_one_sided_p_loadings(2.5, f64::INFINITY, &loadings).unwrap(), 0.017_607_563_123_2, 1e-6, 1e-7);
    assert_close("dunnett_1s_crit(df=20)", dunnett_one_sided_crit_loadings(0.05, 20.0, &loadings).unwrap(), 2.225_074_367_36, 1e-5, 1e-6);
    assert_close("dunnett_2s_crit(df=20)", dunnett_two_sided_crit_loadings(0.05, 20.0, &loadings).unwrap(), 2.567_268_338_36, 1e-5, 1e-6);

    // Degenerate inputs.
    assert!(studentized_range_ppf(1.5, 3, 10.0).is_err());
    assert!(dunnett_one_sided_p_loadings(2.0, 10.0, &[]).is_err());
    assert!(dunnett_two_sided_crit_loadings(0.05, 0.0, &loadings).is_err());
}

#[test]
fn special_gamma_digamma_ibeta_igamma_and_lilliefors_match_oracles() {
    struct GammaCase {
        x: f64,
        lgamma: f64,
        digamma: f64,
    }
    // oracle: R 4.5.2 lgamma(x) and digamma(x)
    let gamma_cases = [
        GammaCase { x: 0.25, lgamma: 1.288_022_524_698_077_4, digamma: -4.227_453_533_376_265_5 },
        GammaCase { x: 0.5, lgamma: 0.572_364_942_924_700_1, digamma: -1.963_510_026_021_423 },
        GammaCase { x: 1.0, lgamma: 0.0, digamma: -0.577_215_664_901_532_3 },
        GammaCase { x: 2.5, lgamma: 0.284_682_870_472_919_2, digamma: 0.703_156_640_645_243_4 },
        GammaCase { x: 10.0, lgamma: 12.801_827_480_081_469, digamma: 2.251_752_589_066_721_4 },
        GammaCase { x: 50.0, lgamma: 144.565_743_946_344_87, digamma: 3.901_989_673_427_892 },
    ];
    for c in gamma_cases {
        assert_close(&format!("ln_gamma({})", c.x), ln_gamma(c.x).unwrap(), c.lgamma, 1e-13, 1e-14);
        assert_close(&format!("digamma({})", c.x), digamma(c.x).unwrap(), c.digamma, 1e-12, 1e-13);
    }

    // oracle: exact 50-digit Bernoulli asymptotic series (DLMF §5.11.1) at x=10 and x=50
    assert_close("stirling_err(10)", stirling_err(10.0), 0.008_330_563_433_362_258, 1e-12, 1e-14);
    assert_close("stirling_err(50)", stirling_err(50.0), 0.001_666_644_446_983_365_6, 1e-13, 1e-15);
    // oracle: Loader (2000) exact deviance bd0(x, np) = x*ln(x/np) + np - x at (10, 8)
    assert_close("deviance_bd0(10, 8)", deviance_bd0(10.0, 8.0), 10.0 * (10.0_f64 / 8.0).ln() - 2.0, 1e-14, 1e-15);
    // oracle: exact a * ln(1 + b / a) - b at (a=10.0, b=0.5)
    assert_close("aln1p_minus_arg(10, 0.5)", aln1p_minus_arg(10.0, 0.5), 10.0 * 0.05_f64.ln_1p() - 0.5, 1e-14, 1e-15);

    struct IbetaCase {
        x: f64,
        a: f64,
        b: f64,
        expected: f64,
    }
    // oracle: R 4.5.2 pbeta(x, a, b) (ibeta is the regularized incomplete beta I_x(a, b))
    let ibeta_cases = [
        IbetaCase { x: 0.3, a: 2.0, b: 3.0, expected: 0.348_3 },
        IbetaCase { x: 0.7, a: 0.5, b: 1.5, expected: 0.922_725_710_012_454_4 },
        IbetaCase { x: 0.5, a: 5.0, b: 2.0, expected: 0.109_375 },
    ];
    for c in ibeta_cases {
        assert_close(&format!("ibeta({}, {}, {})", c.x, c.a, c.b), ibeta(c.x, c.a, c.b).unwrap(), c.expected, 1e-12, 1e-15);
    }

    struct IgammaCase {
        a: f64,
        x: f64,
        lower: f64,
        upper: f64,
    }
    // oracle: R 4.5.2 pgamma(x, a) and pgamma(x, a, lower.tail=FALSE) (regularized P(a,x) and Q(a,x))
    let igamma_cases = [
        IgammaCase { a: 2.0, x: 1.5, lower: 0.442_174_599_628_925_4, upper: 0.557_825_400_371_074_6 },
        IgammaCase { a: 3.5, x: 4.0, lower: 0.667_406_097_400_692_1, upper: 0.332_593_902_599_307_9 },
        IgammaCase { a: 0.5, x: 0.25, lower: 0.520_499_877_813_046_5, upper: 0.479_500_122_186_953_4 },
    ];
    for c in igamma_cases {
        assert_close(&format!("igamma({}, {})", c.a, c.x), igamma(c.a, c.x).unwrap(), c.lower, 1e-12, 1e-15);
        assert_close(&format!("igammac({}, {})", c.a, c.x), igammac(c.a, c.x).unwrap(), c.upper, 1e-12, 1e-15);
    }

    // Abdi & Molin (2007) Table 1 / Dallal & Wilkinson (1986) high-precision Lilliefors critical value:
    // at n=20, alpha=0.05 -> D_crit = 0.1920.
    // oracle: Abdi & Molin (2007) Table 1, n=20, alpha=0.05 -> D = 0.1920
    let p_lil = lilliefors_p_value(0.1920, 20).unwrap();
    assert_close("lilliefors_p_value(0.1920, 20)", p_lil, 0.05, 0.05, 0.0025);
    assert!(lilliefors_p_value(-0.1, 20).is_err());
    assert!(lilliefors_d_from_sorted(&[1.0, 2.0, 3.0]).is_err());
}

#[test]
fn quantiles_quadrature_normality_rout_roots_and_variance_match_r_4_5_2() {
    let qx = [2.0, 4.0, 7.0, 8.0, 12.0, 15.0, 21.0, 30.0];
    struct QuantileCase {
        p: f64,
        q6: f64,
        q7: f64,
    }
    // oracle: R 4.5.2 quantile(c(2,4,7,8,12,15,21,30), p, type=6|7)
    let q_cases = [
        QuantileCase { p: 0.0, q6: 2.0, q7: 2.0 },
        QuantileCase { p: 0.1, q6: 2.0, q7: 3.4 },
        QuantileCase { p: 0.25, q6: 4.75, q7: 6.25 },
        QuantileCase { p: 0.5, q6: 10.0, q7: 10.0 },
        QuantileCase { p: 0.75, q6: 19.5, q7: 16.5 },
        QuantileCase { p: 0.9, q6: 30.0, q7: 23.7 },
        QuantileCase { p: 1.0, q6: 30.0, q7: 30.0 },
    ];
    for c in q_cases {
        assert_close(&format!("q6({})", c.p), quantile_type6_sorted(&qx, c.p).unwrap(), c.q6, 1e-13, 1e-14);
        assert_close(&format!("q7({})", c.p), quantile_type7_sorted(&qx, c.p).unwrap(), c.q7, 1e-13, 1e-14);
    }

    // Gauss-Legendre 32 and 64 exact analytical integrals.
    // oracle: analytical integral int_0^pi sin(x) dx = 2 and int_0^1 exp(x) dx = e - 1
    assert_close("gl32(sin)", gauss_legendre_32(f64::sin, 0.0, std::f64::consts::PI), 2.0, 1e-14, 1e-15);
    assert_close("gl64(exp)", gauss_legendre_64(f64::exp, 0.0, 1.0), std::f64::consts::E - 1.0, 1e-14, 1e-15);

    // Shapiro-Wilk & average_ranks against R 4.5.2.
    let sw_x = [2.3, 3.1, 2.8, 3.5, 2.9, 3.0, 3.3, 2.7, 3.2, 2.6, 3.4, 2.9];
    let sw = shapiro_wilk(&sw_x).unwrap();
    // oracle: R 4.5.2 shapiro.test(sw_x)
    assert_close("shapiro W", sw.statistic, 0.982_997_320_236_610_5, 1e-5, 1e-6);
    assert_close("shapiro p", sw.p_value, 0.992_898_825_268_117, 1e-3, 1e-3);

    // D'Agostino-Pearson & Anderson-Darling return finite non-significant p on near-normal data.
    let dp = dagostino_pearson(&sw_x).unwrap();
    let ad = anderson_darling(&sw_x).unwrap();
    assert!(dp.statistic >= 0.0 && dp.p_value > 0.5 && dp.p_value <= 1.0);
    assert!(ad.statistic >= 0.0 && ad.p_value > 0.5 && ad.p_value <= 1.0);

    // oracle: R 4.5.2 rank(c(5, 2, 5, 1, 3, 2, 5), ties.method="average")
    let ranks = average_ranks(&[5.0, 2.0, 5.0, 1.0, 3.0, 2.0, 5.0]);
    assert_eq!(ranks, vec![6.0, 2.5, 6.0, 1.0, 4.0, 2.5, 6.0]);

    // Stiff shifted variance & centered sum of squares.
    // oracle: R 4.5.2 var(1e9 + 1:5) = 2.5, pop_var = 2.0, css = 10.0
    let vx = [1e9 + 1.0, 1e9 + 2.0, 1e9 + 3.0, 1e9 + 4.0, 1e9 + 5.0];
    let sm = SummaryMoments::from_slice(&vx).unwrap();
    assert_close("sample_variance", sample_variance(&vx).unwrap(), 2.5, 1e-13, 1e-14);
    assert_close("population_variance", sm.population_variance(), 2.0, 1e-13, 1e-14);
    assert_close("centered_ss", centered_sum_of_squares(&vx).unwrap(), 10.0, 1e-13, 1e-14);

    // ROUT (Motulsky & Brown 2006): RSDR & outlier detection on clean data + gross outlier.
    let clean_and_outlier = [-0.2, -0.1, 0.0, 0.05, 0.1, 0.15, -0.05, 0.02, -0.08, 0.04, 25.0];
    let rsdr = compute_rsdr(&clean_and_outlier, 1);
    assert!(rsdr > 0.0 && rsdr < 1.0, "RSDR should stay robust to single gross outlier: {rsdr}");
    let flags = rout_detect_outliers_core(&clean_and_outlier, 1, 1.0, 0.0).unwrap();
    assert_eq!(flags.outlier_indices, vec![10]);

    // Safeguarded Halley step on f(x) = x^2 - 2 starting at x = 1.5 (d2/d1 = 2/3) -> 1.4142857142857144.
    // oracle: analytical Halley step for f(x) = x^2 - 2 at x = 1.5: 1.5 - (0.25/3) / (1 - 0.5*(0.25/3)*(2/3)) = 1.4142857142857144
    let step = safeguarded_halley_step(1.5, 1.5_f64 * 1.5 - 2.0, 3.0, 2.0 / 3.0, 1.0, 2.0);
    assert_close("halley_step(sqrt(2))", step, 1.414_285_714_285_714_4, 1e-13, 1e-14);
}

#[test]
fn linalg_cholesky_eigen_qr_and_svd_match_r_4_5_2() {
    // 3x3 SPD matrix A = [[4,2,1],[2,5,3],[1,3,6]]
    let a = DenseMatrix::from_row_major(3, 3, vec![4.0, 2.0, 1.0, 2.0, 5.0, 3.0, 1.0, 3.0, 6.0]).unwrap();
    let chol = cholesky(&a).unwrap();

    // oracle: R 4.5.2 determinant(A, logarithm=TRUE)$modulus
    assert_close("chol.ln_det()", chol.ln_det(), 4.204_692_619_390_966, 1e-13, 1e-14);

    // oracle: R 4.5.2 t(chol(A)) lower-triangular factor
    let l_exp = [2.0, 0.0, 0.0, 1.0, 2.0, 0.0, 0.5, 1.25, 2.046_338_192_968_112_6];
    for r in 0..3 {
        for c in 0..3 {
            assert_close(&format!("L[{r},{c}]"), chol.l().get(r, c).unwrap(), l_exp[r * 3 + c], 1e-12, 1e-14);
        }
    }

    // oracle: R 4.5.2 solve(A)
    let inv = chol.inverse().unwrap();
    let inv_exp = [
        0.313_432_835_820_895_54,
        -0.134_328_358_208_955_22,
        0.014_925_373_134_328_358,
        -0.134_328_358_208_955_22,
        0.343_283_582_089_552_23,
        -0.149_253_731_343_283_57,
        0.014_925_373_134_328_358,
        -0.149_253_731_343_283_57,
        0.238_805_970_149_253_73,
    ];
    for r in 0..3 {
        for c in 0..3 {
            assert_close(&format!("inv[{r},{c}]"), inv.get(r, c).unwrap(), inv_exp[r * 3 + c], 1e-12, 1e-14);
        }
    }

    // oracle: R 4.5.2 eigen(A, symmetric=TRUE)$values (sorted descending)
    let eig = sym_eigen(&a).unwrap();
    let mut vals = eig.eigenvalues.clone();
    vals.sort_by(|x, y| y.total_cmp(x));
    let eig_exp = [9.348_493_934_350_046, 3.730_159_123_688_256_5, 1.921_346_941_961_689_5];
    for i in 0..3 {
        assert_close(&format!("eig[{i}]"), vals[i], eig_exp[i], 1e-12, 1e-14);
    }

    // 5x2 design matrix X = [1, 1..5]
    let x = DenseMatrix::from_row_major(5, 2, vec![1.0, 1.0, 1.0, 2.0, 1.0, 3.0, 1.0, 4.0, 1.0, 5.0]).unwrap();
    let qr_x = qr_col_pivoted(&x).unwrap();
    let xtx_inv = qr_x.xtx_inverse().unwrap();
    // oracle: R 4.5.2 solve(t(X) %*% X)
    let xtx_exp = [1.1, -0.3, -0.3, 0.1];
    for r in 0..2 {
        for c in 0..2 {
            assert_close(&format!("xtx_inv[{r},{c}]"), xtx_inv.get(r, c).unwrap(), xtx_exp[r * 2 + c], 1e-12, 1e-14);
        }
    }
    let full_q = qr_x.full_q().unwrap();
    let qtb = qr_x.apply_qt(&[1.0, 2.0, 3.0, 4.0, 5.0]).unwrap();
    assert_eq!(full_q.nrows(), 5);
    assert_eq!(full_q.ncols(), 5);
    assert_eq!(qtb.len(), 5);
    let beta = qr_x.solve_basic(&[3.0, 5.0, 7.0, 9.0, 11.0]).unwrap();
    assert_close("solve_basic[0]", beta[0], 1.0, 1e-12, 1e-14);
    assert_close("solve_basic[1]", beta[1], 2.0, 1e-12, 1e-14);

    // SVD condition number & (A^T A)^+ against R 4.5.2.
    let sv = svd(&x).unwrap();
    // oracle: R 4.5.2 max(svd(X)$d) / min(svd(X)$d)
    assert_close("svd.condition_number()", sv.condition_number(), 8.365_746_312_736_945, 1e-12, 1e-14);
    let ata_pinv = sv.ata_pseudoinverse(None).unwrap();
    for r in 0..2 {
        for c in 0..2 {
            assert_close(&format!("ata_pinv[{r},{c}]"), ata_pinv.get(r, c).unwrap(), xtx_exp[r * 2 + c], 1e-12, 1e-14);
        }
    }
}
