//! Primary-literature and R 4.5.2 D1 reference oracles for special functions, diagnostics, RK45 ODE, and solver fits.
//!
//! References: Akaike (1974); Hurvich & Tsai (1989); Shapiro & Wilk (1965); Royston (1992); Motulsky & Brown (2006); Moré (1978).

use crate::common::{
    cell_num, cfg_rules, dsl_compile, exec_lin, exec_nl, exec_nl_res, find_tab, fit_default, fit_with, mean_sd_n, nl_fast, param_val, rule_const,
    rule_local, rule_local_bounds, rule_shared, series_from_pts, series_xy, tab_row, unwrap_finite_ci, xy_pts, xy_sheet_single,
};
use curvebook_doc::{
    Cell, ChecklistStatus, CiBound, DataSheet, FitMethod, LinearRegressionSpec, ModelComparisonSpec, NonlinearFitSpec, ResultCell, ResultStatus,
    ResultTab, ResultTabKind, SheetId, SourceCellId, SubcolumnMode, TableArchetype, WeightingScheme, XyTable,
};
use curvebook_fit::diagnostics::{replicates_lack_of_fit, rout_detect_outliers, shapiro_wilk_test};
use curvebook_fit::dsl::integrate_rk45;
use curvebook_fit::{
    DataPoint, DatasetSeries, DemingOptions, FitError, FitStatus, HookContext, ModelComparisonOutcome, ParametricModel, SimpleLinearOptions,
    SolverConfig, compare_models, compare_models_checked, deming_regression, get_builtin_model, lilliefors_ks_test, simple_linear_regression,
};
use curvebook_math::DeterministicRng;
use curvebook_math::quad::gauss_legendre_64;
use curvebook_math::special::{erf, erfcx, gamma};
use curvebook_testkit::oracle::{ActualValue, CaseFile};
use curvebook_testkit::{assert_approx_eq, assert_close};

fn fit_oracles_r452() -> &'static CaseFile {
    static ORACLES: std::sync::LazyLock<CaseFile> = std::sync::LazyLock::new(|| {
        CaseFile::from_json_str("crates/fit/tests/oracles/fit_oracles.json", include_str!("../oracles/fit_oracles.json"))
            .expect("valid fit_oracles.json")
    });
    &ORACLES
}

fn fit_oracles_r461() -> &'static CaseFile {
    static ORACLES: std::sync::LazyLock<CaseFile> = std::sync::LazyLock::new(|| {
        CaseFile::from_json_str("crates/fit/tests/oracles/fit_oracles_r461.json", include_str!("../oracles/fit_oracles_r461.json"))
            .expect("valid fit_oracles_r461.json")
    });
    &ORACLES
}

fn dsl_special_oracles() -> &'static CaseFile {
    static ORACLES: std::sync::LazyLock<CaseFile> = std::sync::LazyLock::new(|| {
        CaseFile::from_json_str("crates/fit/tests/oracles/dsl_special_mpmath.json", include_str!("../oracles/dsl_special_mpmath.json"))
            .expect("valid dsl_special_mpmath.json")
    });
    &ORACLES
}

fn linear_fieller_oracles() -> &'static CaseFile {
    static ORACLES: std::sync::LazyLock<CaseFile> = std::sync::LazyLock::new(|| {
        CaseFile::from_json_str("crates/fit/tests/oracles/linear_and_fieller.json", include_str!("../oracles/linear_and_fieller.json"))
            .expect("valid linear_and_fieller.json")
    });
    &ORACLES
}

#[test]
fn r1_s03_05_hypergeometric_functions_converge_or_return_none_strictly() {
    let m1 = dsl_compile("Y = hyp1f1(1, 1, X)");
    let exp300 = 300.0_f64.exp();
    assert!((m1.eval(&[300.0], &[], 0).unwrap() - exp300).abs() / exp300 < 1e-6);

    let m1_neg = dsl_compile("Y = hyp1f1(1, 2, X)");
    let exp_neg = (1.0 - (-50.0_f64).exp()) / 50.0;
    assert!((m1_neg.eval(&[-50.0], &[], 0).unwrap() - exp_neg).abs() / exp_neg < 1e-12);

    let m2 = dsl_compile("Y = hyp2f1(1, 1, 2, X)");
    let exp2 = -(1.0 - 0.999_f64).ln() / 0.999;
    assert!((m2.eval(&[0.999], &[], 0).unwrap() - exp2).abs() / exp2 < 1e-6);
    let exp2_p = 3.0_f64.ln() / 2.0;
    assert!((m2.eval(&[-2.0], &[], 0).unwrap() - exp2_p).abs() / exp2_p < 1e-12);

    // T2A2-2: DLMF §15.8.10 `1 - z` connection evaluates `z < 1` arbitrarily close to 1 while `z >= 1` stays undefined.
    // oracle: analytical 2F1(1, 1; 2; z) = -ln(1 - z) / z
    let exp2_close = -(1.0 - 0.999_999_9_f64).ln() / 0.999_999_9;
    let got2_close = m2.eval(&[0.999_999_9], &[], 0).expect("z = 0.9999999 < 1 must evaluate");
    assert!((got2_close - exp2_close).abs() / exp2_close < 1e-12, "got {got2_close}, exp {exp2_close}");
    assert!(m2.eval(&[1.0], &[], 0).is_none());
    assert!(m1.eval(&[1_000.0], &[], 0).is_none());
}

#[test]
fn r017_lilliefors_fit_diagnostics_parity_and_large_n() {
    for bad in [&[1.0, 2.0, 3.0, 4.0][..], &[2.0; 12][..], &[1.0, 2.0, f64::NAN, 3.0, 4.0][..]] {
        assert!(lilliefors_ks_test(bad).is_none());
    }

    // Independent R `stats::pnorm` (`fit_edge_and_core_oracles.R` §2) + `statsmodels.stats.diagnostic.lilliefors`
    // benchmarks covering minimum valid n = 5, moderate n = 12/15, and large n = 100 (no self-oracle via curvebook_math).
    // Also inject one trailing NaN to confirm diagnostics::lilliefors_ks_test filters non-finite entries.
    let oracles = fit_oracles_r461();
    let n5_skew = [0.1, 0.2, 0.3, 0.4, 10.0, f64::NAN];
    let res_n5 = lilliefors_ks_test(&n5_skew).unwrap();
    assert!(res_n5.p_value < 0.01 && !res_n5.passed, "n5_skew should fail normality: p={}", res_n5.p_value);

    let normal_15 = [-1.42, -1.05, -0.78, -0.45, -0.22, -0.08, 0.05, 0.19, 0.34, 0.51, 0.68, 0.92, 1.15, 1.38, 1.74, f64::NAN];
    let res_norm = lilliefors_ks_test(&normal_15).unwrap();
    assert!(res_norm.p_value > 0.20 && res_norm.passed, "normal_15 should pass normality: p={}", res_norm.p_value);

    let skewed_12 = [0.1, 0.2, 0.25, 0.3, 0.4, 0.55, 0.8, 1.2, 2.1, 3.5, 6.0, 12.5, f64::NAN];
    let res_skew = lilliefors_ks_test(&skewed_12).unwrap();
    assert!(!res_skew.passed, "skewed_12 should fail normality: p={}", res_skew.p_value);

    let exp_100: Vec<f64> = (0..100).map(|i| -(1.0 - (i as f64 + 0.5) / 100.0).ln()).collect();
    let res_100 = lilliefors_ks_test(&exp_100).unwrap();
    assert!(res_100.p_value < 0.01 && !res_100.passed, "exp_100 should fail normality: p={}", res_100.p_value);

    oracles.assert_case(
        "lilliefors_benchmarks",
        &[
            ("n5_skew_dn", ActualValue::from(res_n5.statistic)),
            ("normal_15_dn", ActualValue::from(res_norm.statistic)),
            ("skewed_12_dn", ActualValue::from(res_skew.statistic)),
            ("skewed_12_p", ActualValue::from(res_skew.p_value)),
            ("exp_100_dn", ActualValue::from(res_100.statistic)),
        ],
    );

    // Large-n stability & exponential rejection.
    let mut rng = DeterministicRng::from_seed(0xF170_1717_0000_0042);
    for &n in &[50_usize, 100, 250, 1000] {
        let xs: Vec<f64> = (0..n).map(|_| rng.standard_normal()).collect();
        let res = lilliefors_ks_test(&xs).unwrap();
        assert!(res.statistic.is_finite() && res.statistic > 0.0 && res.statistic < 0.25);
        assert!(res.p_value.is_finite() && (0.0..=1.0).contains(&res.p_value));
        assert_eq!(res.passed, res.p_value >= 0.05);
    }

    let exp_sample: Vec<f64> = (0..300).map(|_| -rng.next_open_f64().ln()).collect();
    let res_exp = lilliefors_ks_test(&exp_sample).unwrap();
    assert!(!res_exp.passed && res_exp.p_value < 1e-6, "n=300 exponential should fail: p={}", res_exp.p_value);
}

#[test]
fn r017_bessel_j0_j1_y0_y1_wronskians_zeros_and_quadrature() {
    let (mj0, mj1, my0, my1) =
        (dsl_compile("Y = besselj0(X)"), dsl_compile("Y = besselj1(X)"), dsl_compile("Y = bessely0(X)"), dsl_compile("Y = bessely1(X)"));
    let ev = |m: &curvebook_fit::CompiledDslModel, x: f64| m.eval(&[x], &[], 0).unwrap();

    // 1. Exact Wronskian J1(x) Y0(x) - J0(x) Y1(x) = 2 / (pi * x) across series (<= 20) and Hankel (> 20).
    let xs = [
        1e-6,
        1e-3,
        0.1,
        0.893_576_966_279_167_5,
        2.404_825_557_695_773,
        7.999_999,
        8.000_001,
        15.0,
        19.999_999,
        20.0,
        20.000_001,
        25.0,
        100.0,
        10_000.0,
        1e6,
    ];
    for x in xs {
        let wronskian = ev(&mj1, x) * ev(&my0, x) - ev(&mj0, x) * ev(&my1, x);
        assert_approx_eq(wronskian, core::f64::consts::FRAC_2_PI / x, 1e-20, 1e-13, &format!("Wronskian(J0, Y0) at x={x}"));
    }

    // 2. Near-f64 accuracy at zeros (old NR §6.5 polynomial had ~1e-8 error here).
    let zero_tables: &[(&curvebook_fit::CompiledDslModel, &str, &[f64])] = &[
        (&mj0, "J0", &[2.404_825_557_695_773, 5.520_078_110_286_311, 18.071_063_967_910_924, 21.211_636_629_879_26]),
        (&mj1, "J1", &[3.831_705_970_207_512_3, 19.615_858_510_468_24, 22.760_084_380_592_77]),
        (&my0, "Y0", &[0.893_576_966_279_167_5, 19.641_309_700_887_94, 22.782_028_047_291_55]),
    ];
    for &(m, lbl, zeros) in zero_tables {
        for &z in zeros {
            let val = ev(m, z);
            assert!(val.abs() < 1e-14, "{lbl} at zero {z}: got {val}");
        }
    }

    // 3. Independent Bessel integral quadrature (DLMF §10.9.2): J_0(x) = (1/pi) int_0^pi cos(x sin t) dt.
    for x in [0.5, 2.5, 10.0, 19.9, 20.1, 30.0] {
        let j0_quad = gauss_legendre_64(|t| (x * t.sin()).cos(), 0.0, core::f64::consts::PI) / core::f64::consts::PI;
        let j1_quad = gauss_legendre_64(|t| (t - x * t.sin()).cos(), 0.0, core::f64::consts::PI) / core::f64::consts::PI;
        assert_approx_eq(ev(&mj0, x), j0_quad, 1e-14, 1e-13, &format!("J0 quadrature at x={x}"));
        assert_approx_eq(ev(&mj1, x), j1_quad, 1e-14, 1e-13, &format!("J1 quadrature at x={x}"));
    }

    // 4. Parity & domain boundaries
    assert_approx_eq(ev(&mj0, 0.0), 1.0, 1e-15, 0.0, "J0(0)");
    assert_approx_eq(ev(&mj1, 0.0), 0.0, 1e-15, 0.0, "J1(0)");
    for x in [1.5, 12.0, 25.0] {
        assert_approx_eq(ev(&mj0, -x), ev(&mj0, x), 1e-15, 1e-15, "J0 even");
        assert_approx_eq(ev(&mj1, -x), -ev(&mj1, x), 1e-15, 1e-15, "J1 odd");
    }
    for m in [&my0, &my1] {
        for x in [0.0, -1.0] {
            assert!(m.eval(&[x], &[], 0).is_none());
        }
    }
}

#[test]
fn r017_bessel_jn_yn_wronskians_recurrences_and_jacobi_anger_identities() {
    let (mjn, myn) = (dsl_compile("Y = besseljn(n, X)"), dsl_compile("Y = besselyn(n, X)"));
    let ev = |m: &curvebook_fit::CompiledDslModel, n: i32, x: f64| m.eval(&[x], &[f64::from(n)], 0).unwrap();

    // 1. Cross-check Wronskian J_{n+1}(x) Y_n(x) - J_n(x) Y_{n+1}(x) = 2 / (pi * x)
    //    across x < n (Steed/Lentz CF1 + scaled Y_k) and x >= n (upward J_k).
    let w_cases = [
        (0, 0.5),
        (1, 0.5),
        (2, 0.5),
        (5, 2.0),
        (5, 5.0),
        (5, 10.0),
        (15, 10.0),
        (15, 19.9),
        (15, 20.1),
        (30, 15.0),
        (30, 45.0),
        (80, 60.0),
        (80, 120.0),
        (150, 140.0),
        (150, 220.0),
    ];
    for (n, x) in w_cases {
        let wronskian = ev(&mjn, n + 1, x) * ev(&myn, n, x) - ev(&mjn, n, x) * ev(&myn, n + 1, x);
        assert_approx_eq(wronskian, core::f64::consts::FRAC_2_PI / x, 1e-18, 1e-12, &format!("Wronskian(J_{n}, Y_{n}) at x={x}"));
    }

    // 2. Three-term recurrence J_{n-1}(x) + J_{n+1}(x) = (2n / x) J_n(x) and similarly for Y_n
    for x in [0.3, 4.5, 19.5, 20.5, 55.0] {
        for n in [2, 6, 18, 40] {
            let coef = 2.0 * f64::from(n) / x;
            assert_approx_eq(ev(&mjn, n - 1, x) + ev(&mjn, n + 1, x), coef * ev(&mjn, n, x), 1e-13, 1e-12, &format!("J recurrence n={n} x={x}"));
            assert_approx_eq(ev(&myn, n - 1, x) + ev(&myn, n + 1, x), coef * ev(&myn, n, x), 1e-12, 1e-12, &format!("Y recurrence n={n} x={x}"));
        }
    }

    // 3. Jacobi–Anger & Neumann identities (DLMF §10.12.1, §10.12.4, §10.23.3)
    for x in [0.7, 3.2, 12.5, 22.5] {
        let j0 = ev(&mjn, 0, x);
        let (mut neumann_even, mut neumann_sq, mut cos_sum, mut sin_sum) = (j0, j0 * j0, j0, 0.0_f64);
        for k in 1..=65 {
            let jk = ev(&mjn, k, x);
            neumann_sq += 2.0 * jk * jk;
            if k % 2 == 0 {
                neumann_even += 2.0 * jk;
                cos_sum += if (k / 2) % 2 == 0 { 2.0 * jk } else { -2.0 * jk };
            } else {
                sin_sum += if ((k - 1) / 2) % 2 == 0 { 2.0 * jk } else { -2.0 * jk };
            }
        }
        assert_approx_eq(neumann_even, 1.0, 1e-12, 1e-12, &format!("J0 + 2 sum J_{{2k}} = 1 at x={x}"));
        assert_approx_eq(neumann_sq, 1.0, 1e-12, 1e-12, &format!("J0^2 + 2 sum J_k^2 = 1 at x={x}"));
        assert_approx_eq(cos_sum, x.cos(), 1e-12, 1e-12, &format!("Jacobi-Anger cos(x) at x={x}"));
        assert_approx_eq(sin_sum, x.sin(), 1e-12, 1e-12, &format!("Jacobi-Anger sin(x) at x={x}"));
    }

    // 4. Independent Bessel integral quadrature for higher integer orders
    for (n, x) in [(2, 1.5), (5, 3.0), (12, 15.0), (25, 30.0)] {
        let nf = f64::from(n);
        let jn_quad = gauss_legendre_64(|t| (nf * t - x * t.sin()).cos(), 0.0, core::f64::consts::PI) / core::f64::consts::PI;
        assert_approx_eq(ev(&mjn, n, x), jn_quad, 1e-13, 1e-12, &format!("J_{n}({x}) quadrature"));
    }

    // 5. Negative order, negative x, and extreme order/underflow bounds
    for (n, x) in [(3, 2.5), (4, 2.5), (7, 25.0)] {
        let sign = if n % 2 == 0 { 1.0 } else { -1.0 };
        let pos = ev(&mjn, n, x);
        assert_approx_eq(ev(&mjn, -n, x), sign * pos, 1e-15, 1e-15, &format!("J_{{-{n}}}({x})"));
        assert_approx_eq(ev(&mjn, n, -x), sign * pos, 1e-15, 1e-15, &format!("J_{n}(-{x})"));
        assert_approx_eq(ev(&myn, -n, x), sign * ev(&myn, n, x), 1e-15, 1e-15, &format!("Y_{{-{n}}}({x})"));
    }
    assert_eq!(mjn.eval(&[1.0], &[1_000.0], 0), Some(0.0));
    assert_eq!(mjn.eval(&[1.0], &[100_000.0], 0), Some(0.0));
    assert_eq!(mjn.eval(&[1.0], &[100_001.0], 0), None);
    assert_eq!(myn.eval(&[1.0], &[500.0], 0), None);
}

#[test]
fn r017_hyp1f1_and_confluent_u_identities_integer_b_and_large_z() {
    let (m_1f1, m_u) = (dsl_compile("Y = hyp1f1(a, b, X)"), dsl_compile("Y = confluent_u(a, b, X)"));
    let ev = |m: &curvebook_fit::CompiledDslModel, a: f64, b: f64, z: f64| m.eval(&[z], &[a, b], 0).unwrap();

    // 1. Exponential, rational, and erf/erfcx identities (DLMF §13.6.7)
    for z in [-50.0, -2.5, 0.0, 4.0, 200.0, 500.0] {
        assert_approx_eq(ev(&m_1f1, 2.5, 2.5, z), z.exp(), 1e-15, 1e-13, &format!("1F1(a,a,{z})"));
    }
    for z in [-1_000.0_f64, -100.0, -5.0, 0.5, 20.0] {
        let exp = if z < -700.0 { -1.0 / z } else { z.exp_m1() / z };
        assert_approx_eq(ev(&m_1f1, 1.0, 2.0, z), exp, 1e-15, 1e-13, &format!("1F1(1,2,{z})"));
    }
    for z in [-1_000.0_f64, -50.0, -2.0, 3.0, 25.0] {
        let exp = if z < -700.0 { 2.0 * (-1.0 - z) / (z * z) } else { 2.0 * (z.exp_m1() - z) / (z * z) };
        assert_approx_eq(ev(&m_1f1, 1.0, 3.0, z), exp, 1e-15, 1e-12, &format!("1F1(1,3,{z})"));
    }

    let sqrt_pi = core::f64::consts::PI.sqrt();
    for x in [0.1_f64, 1.0, 3.0, 10.0, 30.0] {
        assert_approx_eq(ev(&m_1f1, 0.5, 1.5, -x * x), (0.5 * sqrt_pi / x) * erf(x), 1e-15, 1e-12, &format!("1F1 erf at x={x}"));
        assert_approx_eq(ev(&m_u, 0.5, 0.5, x * x), sqrt_pi * erfcx(x), 1e-14, 1e-12, &format!("U erfcx at x={x}"));
    }

    // 2. Half-integer / spherical Bessel closed forms in sinh/cosh and 1/x (DLMF §13.6.9-10)
    for x in [0.3_f64, 1.5, 5.0, 20.0, 80.0] {
        let sph_m = 3.0 * x.exp() * (x * x.cosh() - x.sinh()) / (x * x * x);
        assert_approx_eq(ev(&m_1f1, 2.0, 4.0, 2.0 * x), sph_m, 1e-14, 1e-12, &format!("M(2,4,2x) at x={x}"));
        assert_approx_eq(ev(&m_u, 1.0, 2.0, 2.0 * x), 1.0 / (2.0 * x), 1e-15, 1e-13, &format!("U(1,2,2x) at x={x}"));
        assert_approx_eq(ev(&m_u, 2.0, 4.0, 2.0 * x), (2.0 + 2.0 * x) / (2.0 * x).powi(3), 1e-15, 1e-13, &format!("U(2,4,2x) at x={x}"));
    }

    // 2b. Non-terminating large negative z for 1F1 (DLMF §13.7.2 + contiguous recurrence DLMF §13.3.1)
    for (a, b) in [(1.5_f64, 3.5_f64), (2.25, 4.5)] {
        for z in [-45.0_f64, -800.0, -1_500.0] {
            let lhs = b * (b - 1.0) * ev(&m_1f1, a, b - 1.0, z) + b * (1.0 - b - z) * ev(&m_1f1, a, b, z);
            let rhs = -z * (b - a) * ev(&m_1f1, a, b + 1.0, z);
            assert_approx_eq(lhs, rhs, 1e-14, 1e-12, &format!("1F1 contiguous recurrence a={a} b={b} z={z}"));
        }
    }

    // 3. Generalized Laguerre polynomials L_n^(alpha)(z) (DLMF §13.6.19)
    for alpha in [-0.5, 0.0, 1.0, 2.5] {
        let b = alpha + 1.0;
        let pochs = [1.0, b, b * (b + 1.0), b * (b + 1.0) * (b + 2.0)];
        for z in [0.25, 2.0, 12.0, 40.0] {
            let lag = [
                (0, 1.0, 1.0),
                (1, 1.0 + alpha - z, 1.0),
                (2, 0.5 * ((alpha + 1.0) * (alpha + 2.0) - 2.0 * (alpha + 2.0) * z + z * z), 2.0),
                (
                    3,
                    ((alpha + 1.0) * (alpha + 2.0) * (alpha + 3.0) - 3.0 * (alpha + 2.0) * (alpha + 3.0) * z + 3.0 * (alpha + 3.0) * z * z
                        - z * z * z)
                        / 6.0,
                    6.0,
                ),
            ];
            for (n, l_val, fact) in lag {
                let sign = if n % 2 == 0 { 1.0 } else { -1.0 };
                let nf = f64::from(n);
                assert_approx_eq(ev(&m_u, -nf, b, z), sign * fact * l_val, 1e-12, 1e-12, &format!("U(-{n},{b},{z})"));
                assert_approx_eq(ev(&m_1f1, -nf, b, z), (fact / pochs[n as usize]) * l_val, 1e-12, 1e-12, &format!("1F1(-{n},{b},{z})"));
            }
        }
    }

    // 4. Integer-b, near-integer-b continuity, b <= 0 integer, large z, and Wronskian W{M, U} (DLMF §13.2.33)
    for z in [0.2, 1.5, 4.0, 12.0, 40.0, 200.0] {
        let u_exact = ev(&m_u, 1.5, 2.0, z);
        assert_approx_eq(ev(&m_u, 1.5, 2.0 - 1e-9, z), u_exact, 1e-10, 1e-7, &format!("U continuity left of b=2 at z={z}"));
        assert_approx_eq(ev(&m_u, 1.5, 2.0 + 1e-9, z), u_exact, 1e-10, 1e-7, &format!("U continuity right of b=2 at z={z}"));
        assert_approx_eq(ev(&m_u, 1.5, 0.0, z), z * ev(&m_u, 2.5, 2.0, z), 1e-12, 1e-11, &format!("U b=0 at z={z}"));
        assert_approx_eq(ev(&m_u, 1.5, -1.0, z), z * z * ev(&m_u, 3.5, 3.0, z), 1e-12, 1e-11, &format!("U b=-1 at z={z}"));
    }
    for (a, b) in [(1.25_f64, 2.0_f64), (0.75, 1.0), (2.3, 3.4), (-0.4, 2.0)] {
        for z in [0.3, 1.8, 6.5] {
            let wronskian =
                ev(&m_1f1, a, b, z) * (-a * ev(&m_u, a + 1.0, b + 1.0, z)) - (a / b) * ev(&m_1f1, a + 1.0, b + 1.0, z) * ev(&m_u, a, b, z);
            let expected = -(gamma(b).unwrap() / gamma(a).unwrap()) * z.powf(-b) * z.exp();
            assert_approx_eq(wronskian, expected, 1e-12, 1e-11, &format!("Wronskian(M, U) a={a} b={b} z={z}"));
        }
    }

    // 5. Domain guards
    for (m, z, p) in [(&m_u, 0.0, [1.0, 2.0]), (&m_u, -1.0, [1.0, 2.0]), (&m_1f1, 1.0, [1.0, 0.0]), (&m_1f1, 1.0, [1.0, -2.0])] {
        assert!(m.eval(&[z], &p, 0).is_none());
    }
}

fn collect_interp_actuals(tab: &ResultTab) -> Vec<(String, ActualValue)> {
    let mut out = Vec::new();
    for (idx, row) in tab.rows.iter().enumerate() {
        let (ci_lo, ci_hi) = unwrap_ci_cell(&row[2], "CI");
        let (pi_lo, pi_hi) = unwrap_ci_cell(&row[3], "PI");
        out.push((format!("r{idx}_y"), ActualValue::from(cell_num(&row[0]))));
        out.push((format!("r{idx}_xhat"), ActualValue::from(cell_num(&row[1]))));
        out.push((format!("r{idx}_ci_lo"), ActualValue::from(ci_lo)));
        out.push((format!("r{idx}_ci_hi"), ActualValue::from(ci_hi)));
        out.push((format!("r{idx}_pi_lo"), ActualValue::from(pi_lo)));
        out.push((format!("r{idx}_pi_hi"), ActualValue::from(pi_hi)));
    }
    out
}

fn make_4pl_rout_assay_xy(extra_rows: usize) -> XyTable {
    let mut xy = XyTable::new(SubcolumnMode::RawReplicates(3), 1, 8 + extra_rows).unwrap();
    let xs = [-9.0, -8.0, -7.0, -6.5, -6.0, -5.5, -5.0, -4.0];
    let noise_mat = [
        [-0.6, 0.2, 0.4],
        [0.5, -0.4, -0.1],
        [-0.3, 0.5, -0.2],
        [0.4, 120.0, -0.3], // row 3, col 0, subcol 1 is an extreme ROUT outlier (eliminated by ROUT Q=1%)
        [-0.5, 0.3, 0.2],
        [0.3, -0.5, 0.2],
        [-0.2, 0.4, -0.2],
        [0.4, -0.3, -0.1],
    ];
    for (row, &x) in xs.iter().enumerate() {
        xy.set_x_cell(row, Cell::number(x)).unwrap();
        let y0 = 10.0 + 90.0 / (1.0 + 10.0_f64.powf((-6.2 - x) * 1.1));
        for (subcol, &eps) in noise_mat[row].iter().enumerate() {
            xy.data_sets[0].cells[row][subcol] = Cell::number(y0 + eps);
        }
    }
    xy
}

fn unwrap_ci_cell(cell: &ResultCell, ctx: &str) -> (f64, f64) {
    match cell {
        ResultCell::ConfidenceInterval { lower: CiBound::Finite(l), upper: CiBound::Finite(h) } => (*l, *h),
        other => panic!("{ctx}: expected finite CI cell, got {other:?}"),
    }
}

#[test]
fn r13_1_4pl_replicate_rout_outlier_and_inverse_ci_r_oracle() {
    let sheet_id = "assay-std";
    let mut xy = make_4pl_rout_assay_xy(2);
    // Unknown row 8: 3 active replicates -> mean = 52.0 (m = 3).
    for (subcol, y) in [48.0, 52.0, 56.0].into_iter().enumerate() {
        xy.data_sets[0].cells[8][subcol] = Cell::number(y);
    }
    // Unknown row 9: subcol 1 excluded -> mean = 38.0 (m = 2), 2 active replicates in Replicates tab.
    xy.data_sets[0].cells[9] = vec![Cell::number(35.0), Cell::excluded_number(999.0), Cell::number(41.0)];

    let sheet = DataSheet::new(sheet_id, "4PL Replicate Assay", TableArchetype::Xy(xy)).unwrap();
    let mut nl = nl_fast("log_agonist_vs_response_4pl");
    nl.method = FitMethod::RoutOutlierElimination { fdr_q_percent: 1.0 };
    nl.interpolate_unknowns = true;

    let result = exec_nl(&sheet, nl);
    assert_eq!(result.status, ResultStatus::UpToDate);
    assert_eq!(result.eliminated_outliers, vec![SourceCellId { sheet_id: SheetId::new(sheet_id), row: 3, col: 0, subcol: 1 }]);

    // R 4.5.2 stats::nls oracle on the 23 clean observations (`crates/fit/tests/oracles/fit_oracles.json`).
    let oracles = fit_oracles_r452();
    let row_b = tab_row(&result, "nonlinear_parameters", "Bottom");
    let row_t = tab_row(&result, "nonlinear_parameters", "Top");
    let row_e = tab_row(&result, "nonlinear_parameters", "LogEC50");
    let row_h = tab_row(&result, "nonlinear_parameters", "HillSlope");
    oracles.assert_case(
        "4pl_rout_params_and_gof",
        &[
            ("Bottom_est", ActualValue::from(cell_num(&row_b[0]))),
            ("Bottom_se", ActualValue::from(cell_num(&row_b[1]))),
            ("Top_est", ActualValue::from(cell_num(&row_t[0]))),
            ("Top_se", ActualValue::from(cell_num(&row_t[1]))),
            ("LogEC50_est", ActualValue::from(cell_num(&row_e[0]))),
            ("LogEC50_se", ActualValue::from(cell_num(&row_e[1]))),
            ("HillSlope_est", ActualValue::from(cell_num(&row_h[0]))),
            ("HillSlope_se", ActualValue::from(cell_num(&row_h[1]))),
            ("df", ActualValue::from(cell_num(&tab_row(&result, "nonlinear_gof", "Degrees of Freedom")[0]))),
            ("rss", ActualValue::from(cell_num(&tab_row(&result, "nonlinear_gof", "Sum of Squares (RSS)")[0]))),
            ("sy_x", ActualValue::from(cell_num(&tab_row(&result, "nonlinear_gof", "Sy.x")[0]))),
            ("rout_outliers_excluded", ActualValue::from(cell_num(&tab_row(&result, "nonlinear_gof", "ROUT outliers excluded")[0]))),
        ],
    );

    // Verify dual Interpolated Mean X and Interpolated Replicates tabs against R 4.5.2 delta-method oracle.
    let mean_tab = find_tab(&result, "nonlinear_interpolated_mean_x");
    assert_eq!((mean_tab.title.as_str(), mean_tab.kind), ("Interpolated Mean X", ResultTabKind::InterpolatedUnknowns));
    assert_eq!(mean_tab.row_labels, vec!["A (row 9, mean of 3)", "A (row 10, mean of 2)"]);
    let mean_actuals = collect_interp_actuals(mean_tab);
    let mean_refs: Vec<(&str, ActualValue)> = mean_actuals.iter().map(|(k, v)| (k.as_str(), v.clone())).collect();
    oracles.assert_case("4pl_rout_interp_mean_x", &mean_refs);

    let rep_tab = find_tab(&result, "nonlinear_interpolated_replicates");
    assert_eq!((rep_tab.title.as_str(), rep_tab.kind), ("Interpolated Replicates", ResultTabKind::InterpolatedUnknowns));
    assert_eq!(
        rep_tab.row_labels,
        vec!["A (row 9, replicate 1)", "A (row 9, replicate 2)", "A (row 9, replicate 3)", "A (row 10, replicate 1)", "A (row 10, replicate 3)"]
    );
    let rep_actuals = collect_interp_actuals(rep_tab);
    let rep_refs: Vec<(&str, ActualValue)> = rep_actuals.iter().map(|(k, v)| (k.as_str(), v.clone())).collect();
    oracles.assert_case("4pl_rout_interp_replicates", &rep_refs);

    // At identical Y=52, averaging m=3 replicates strictly narrows the inverse prediction interval vs m=1.
    let (mean_lo, mean_hi) = unwrap_ci_cell(&mean_tab.rows[0][3], "mean PI");
    let (rep_lo, rep_hi) = unwrap_ci_cell(&rep_tab.rows[1][3], "rep PI");
    assert!((mean_hi - mean_lo) < (rep_hi - rep_lo), "replicate averaging (m=3) must narrow inverse PI relative to m=1");
}

#[test]
fn r13_1_4pl_inverse_interpolation_uniroot_edge_cases_r_oracle() {
    // D1 Provenance: R 4.5.2 (2025-10-31) `stats::nls` + `stats::uniroot` delta-method band crossing
    // (`crates/fit/tests/reference/d1_extended_fit_oracles.R`, 2026-11-27).
    let edge_ys = [99.20, 99.65, 99.90, 10.30, 10.05, 105.0, 5.0];
    let mut xy = make_4pl_rout_assay_xy(edge_ys.len());
    for (k, &yv) in edge_ys.iter().enumerate() {
        xy.data_sets[0].cells[8 + k][0] = Cell::number(yv);
    }
    let sheet = DataSheet::new("assay-edge", "4PL Edge Assay", TableArchetype::Xy(xy)).unwrap();
    let mut nl = nl_fast("log_agonist_vs_response_4pl");
    nl.method = FitMethod::RoutOutlierElimination { fdr_q_percent: 1.0 };
    nl.interpolate_unknowns = true;
    let res = exec_nl(&sheet, nl);
    assert_eq!(res.status, ResultStatus::UpToDate);

    let tab = find_tab(&res, "nonlinear_interpolated_replicates");
    assert_eq!(tab.rows.len(), edge_ys.len());
    let has_footnote_for = |row_1based: usize, needle: &str| {
        let prefix = format!("row {row_1based}, replicate 1");
        tab.footnotes.iter().any(|f| f.contains(&prefix) && f.contains(needle))
    };

    let oracles = fit_oracles_r452();
    let extract_opt_ci = |cell: &ResultCell, expect_lo: bool, expect_hi: bool, lbl: &str| -> (Option<f64>, Option<f64>) {
        let ResultCell::ConfidenceInterval { lower, upper } = cell else { panic!("{lbl}: expected ConfidenceInterval cell, got {cell:?}") };
        let lo = match (lower, expect_lo) {
            (CiBound::Finite(v), true) => Some(*v),
            (CiBound::Open, false) => None,
            other => panic!("{lbl} lo mismatch: {other:?}"),
        };
        let hi = match (upper, expect_hi) {
            (CiBound::Finite(v), true) => Some(*v),
            (CiBound::Open, false) => None,
            other => panic!("{lbl} hi mismatch: {other:?}"),
        };
        (lo, hi)
    };
    let (r0_cl, r0_ch) = extract_opt_ci(&tab.rows[0][2], true, true, "y=99.20 CI");
    let (r0_pl, _) = extract_opt_ci(&tab.rows[0][3], true, false, "y=99.20 PI");
    let (r1_cl, _) = extract_opt_ci(&tab.rows[1][2], true, false, "y=99.65 CI");
    let (r1_pl, _) = extract_opt_ci(&tab.rows[1][3], true, false, "y=99.65 PI");
    let (r2_cl, _) = extract_opt_ci(&tab.rows[2][2], true, false, "y=99.90 CI");
    let (r2_pl, _) = extract_opt_ci(&tab.rows[2][3], true, false, "y=99.90 PI");
    let (_, r3_ch) = extract_opt_ci(&tab.rows[3][2], false, true, "y=10.30 CI");
    let (_, r3_ph) = extract_opt_ci(&tab.rows[3][3], false, true, "y=10.30 PI");
    let (_, r4_ch) = extract_opt_ci(&tab.rows[4][2], false, true, "y=10.05 CI");
    let (_, r4_ph) = extract_opt_ci(&tab.rows[4][3], false, true, "y=10.05 PI");
    oracles.assert_case(
        "4pl_uniroot_edge_agonist",
        &[
            ("y99_20_xhat", ActualValue::from(cell_num(&tab.rows[0][1]))),
            ("y99_20_ci_lo", ActualValue::from(r0_cl.unwrap())),
            ("y99_20_ci_hi", ActualValue::from(r0_ch.unwrap())),
            ("y99_20_pi_lo", ActualValue::from(r0_pl.unwrap())),
            ("y99_65_xhat", ActualValue::from(cell_num(&tab.rows[1][1]))),
            ("y99_65_ci_lo", ActualValue::from(r1_cl.unwrap())),
            ("y99_65_pi_lo", ActualValue::from(r1_pl.unwrap())),
            ("y99_90_xhat", ActualValue::from(cell_num(&tab.rows[2][1]))),
            ("y99_90_ci_lo", ActualValue::from(r2_cl.unwrap())),
            ("y99_90_pi_lo", ActualValue::from(r2_pl.unwrap())),
            ("y10_30_xhat", ActualValue::from(cell_num(&tab.rows[3][1]))),
            ("y10_30_ci_hi", ActualValue::from(r3_ch.unwrap())),
            ("y10_30_pi_hi", ActualValue::from(r3_ph.unwrap())),
            ("y10_05_xhat", ActualValue::from(cell_num(&tab.rows[4][1]))),
            ("y10_05_ci_hi", ActualValue::from(r4_ch.unwrap())),
            ("y10_05_pi_hi", ActualValue::from(r4_ph.unwrap())),
        ],
    );
    assert!(has_footnote_for(11, "Extrapolated above"), "expected Extrapolated above footnote, got {:?}", tab.footnotes);
    assert!(has_footnote_for(13, "Extrapolated below"), "expected Extrapolated below footnote, got {:?}", tab.footnotes);

    // Row 5 & 6 (table rows 14 & 15): AboveTopPlateau (105.0) and BelowBottomPlateau (5.0)
    for (row_idx, row_1based, expected_tag) in [(5, 14, "AboveTopPlateau"), (6, 15, "BelowBottomPlateau")] {
        assert!(
            matches!(tab.rows[row_idx][1], ResultCell::Empty) || matches!(tab.rows[row_idx][1], ResultCell::Number { value, .. } if value.is_nan())
        );
        for col_idx in [2, 3] {
            assert!(matches!(
                tab.rows[row_idx][col_idx],
                ResultCell::ConfidenceInterval { lower: CiBound::Unavailable, upper: CiBound::Unavailable }
            ));
        }
        assert!(has_footnote_for(row_1based, expected_tag), "expected {expected_tag} footnote, got {:?}", tab.footnotes);
    }

    // Decreasing 4PL inhibitor (`log_inhibitor_vs_response_4pl`) interior + near-top open-lower CI/PI.
    let x_inh = [-10.0, -9.5, -9.0, -8.5, -8.0, -7.5, -7.0, -6.5, -6.0, -5.5, -5.0, -4.0];
    let e_inh = [0.4, -0.5, 0.3, -0.4, 0.5, -0.6, 0.4, -0.5, 0.6, -0.3, 0.4, -0.3];
    let mut xy_inh = XyTable::new(SubcolumnMode::Single, 1, 14).unwrap();
    for (r, (&x, &e)) in x_inh.iter().zip(e_inh.iter()).enumerate() {
        xy_inh.set_x_cell(r, Cell::number(x)).unwrap();
        xy_inh.data_sets[0].cells[r][0] = Cell::number(12.0 + 86.0 / (1.0 + 10.0_f64.powf((x - (-7.1)) * 1.25)) + e);
    }
    xy_inh.data_sets[0].cells[12][0] = Cell::number(55.0);
    xy_inh.data_sets[0].cells[13][0] = Cell::number(97.5);
    let sheet_inh = DataSheet::new("inh-edge", "4PL Inhibitor Edge", TableArchetype::Xy(xy_inh)).unwrap();
    let mut nl_inh = nl_fast("log_inhibitor_vs_response_4pl");
    nl_inh.interpolate_unknowns = true;
    let res_inh = exec_nl(&sheet_inh, nl_inh);
    let itab = find_tab(&res_inh, "nonlinear_interpolated");
    assert_eq!(itab.rows.len(), 2);
    let (i0_cl, i0_ch) = unwrap_ci_cell(&itab.rows[0][2], "inhibitor y=55 CI");
    let (i0_pl, i0_ph) = unwrap_ci_cell(&itab.rows[0][3], "inhibitor y=55 PI");
    let (_, i1_ch) = extract_opt_ci(&itab.rows[1][2], false, true, "inhibitor y=97.5 CI");
    let (_, i1_ph) = extract_opt_ci(&itab.rows[1][3], false, true, "inhibitor y=97.5 PI");
    oracles.assert_case(
        "4pl_uniroot_edge_inhibitor",
        &[
            ("y55_xhat", ActualValue::from(cell_num(&itab.rows[0][1]))),
            ("y55_ci_lo", ActualValue::from(i0_cl)),
            ("y55_ci_hi", ActualValue::from(i0_ch)),
            ("y55_pi_lo", ActualValue::from(i0_pl)),
            ("y55_pi_hi", ActualValue::from(i0_ph)),
            ("y97_5_xhat", ActualValue::from(cell_num(&itab.rows[1][1]))),
            ("y97_5_ci_hi", ActualValue::from(i1_ch.unwrap())),
            ("y97_5_pi_hi", ActualValue::from(i1_ph.unwrap())),
        ],
    );
}

#[test]
fn r13_1_sparse_4pl_identifiability_recovery_r_oracle() {
    let xa = [-9.0, -8.0, -7.0, -6.0, -5.0, -4.0];
    let ya = [0.6, 2.8, 22.1, 74.5, 96.2, 99.7];
    let yb = [0.4, 1.3, 6.2];
    let mut xy = XyTable::new(SubcolumnMode::Single, 2, 7).unwrap();
    for i in 0..6 {
        xy.set_x_cell(i, Cell::number(xa[i])).unwrap();
        xy.data_sets[0].cells[i][0] = Cell::number(ya[i]);
    }
    xy.set_x_cell(6, Cell::number(-7.2)).unwrap();
    for (row, y) in [(0, yb[0]), (1, yb[1]), (6, yb[2])] {
        xy.data_sets[1].cells[row][0] = Cell::number(y);
    }
    let sheet = DataSheet::new("sparse-4pl", "Sparse-Dose 4PL", TableArchetype::Xy(xy)).unwrap();

    // 1) Independent local 4PL keeps Dataset A converged while quarantining Dataset B (< 4 observations for 4 free params).
    let mut nl_4pl = nl_fast("log_agonist_vs_response_4pl");
    nl_4pl.identify_unstable_parameters = true;
    let partial_res = exec_nl_res(&sheet, nl_4pl.clone()).unwrap();
    assert_eq!(partial_res.status, curvebook_doc::ResultStatus::UpToDate);
    assert!(partial_res.fitted_curves[0].converged && !partial_res.fitted_curves[1].converged && partial_res.fitted_curves[1].points.is_empty());
    assert!(partial_res.lookup_scalar("LogEC50", Some(0)).is_some());
    assert!(partial_res.lookup_scalar("LogEC50", Some(1)).is_none());
    assert!(
        partial_res
            .checklist
            .iter()
            .any(|i| i.assumption == "Solver convergence" && i.status == ChecklistStatus::Violated && i.explanation.contains("(B)"))
    );

    // 2) Fixing only Bottom = 0 leaves 3 local params for 3 Dataset B points (df = 0) -> Ambiguous + Unstable.
    let mut nl_indep = nl_4pl.clone();
    nl_indep.parameter_rules = vec![rule_const("Bottom", 0.0)];
    let indep_res = exec_nl(&sheet, nl_indep);
    assert!(indep_res.checklist.iter().any(|i| i.assumption == "Parameter identifiability (Ambiguous)" && i.status == ChecklistStatus::Violated));
    let indep_params = find_tab(&indep_res, "nonlinear_parameters");
    for expected in ["Top [B] (Unstable)", "LogEC50 [B] (Unstable)", "HillSlope [B] (Unstable)"] {
        assert!(indep_params.row_labels.iter().any(|lbl| lbl == expected), "missing {expected} in {:?}", indep_params.row_labels);
    }
    assert!(indep_params.row_labels.iter().filter(|lbl| lbl.contains("[A]")).all(|lbl| !lbl.ends_with("(Unstable)")));

    // 3) WF-52 Recovery: Bottom = Constant(0), Top & HillSlope = SharedGlobal, LogEC50 = Local.
    let mut nl_rec = nl_4pl;
    nl_rec.parameter_rules = vec![rule_const("Bottom", 0.0), rule_shared("Top"), rule_shared("HillSlope"), rule_local("LogEC50")];
    let rec_res = exec_nl(&sheet, nl_rec);
    assert!(rec_res.checklist.iter().all(|i| i.assumption != "Parameter identifiability (Ambiguous)"));
    assert!(rec_res.checklist.iter().any(|i| i.assumption == "Parameter identifiability"
        && i.status == ChecklistStatus::Info
        && i.explanation.starts_with("No identifiability problem")));
    let extrap_warn = rec_res
        .checklist
        .iter()
        .find(|i| i.assumption == "LogEC50 outside observed X range (B)" && i.status == ChecklistStatus::Warn)
        .expect("expected LogEC50 outside observed X range (B) Warn checklist item");
    assert!(extrap_warn.remediation.is_none());

    // R 4.5.2 pooled stats::nls oracle (`crates/fit/tests/oracles/fit_oracles.json`).
    let oracles = fit_oracles_r452();
    let r_top = tab_row(&rec_res, "nonlinear_parameters", "Top");
    let r_hill = tab_row(&rec_res, "nonlinear_parameters", "HillSlope");
    let r_eca = tab_row(&rec_res, "nonlinear_parameters", "LogEC50 [A]");
    let r_ecb = tab_row(&rec_res, "nonlinear_parameters", "LogEC50 [B]");
    oracles.assert_case(
        "sparse_4pl_pooled_recovery",
        &[
            ("df", ActualValue::from(cell_num(&tab_row(&rec_res, "nonlinear_gof", "Degrees of Freedom")[0]))),
            ("rss", ActualValue::from(cell_num(&tab_row(&rec_res, "nonlinear_gof", "Sum of Squares (RSS)")[0]))),
            ("Top_est", ActualValue::from(cell_num(&r_top[0]))),
            ("Top_se", ActualValue::from(cell_num(&r_top[1]))),
            ("HillSlope_est", ActualValue::from(cell_num(&r_hill[0]))),
            ("HillSlope_se", ActualValue::from(cell_num(&r_hill[1]))),
            ("LogEC50_A_est", ActualValue::from(cell_num(&r_eca[0]))),
            ("LogEC50_A_se", ActualValue::from(cell_num(&r_eca[1]))),
            ("LogEC50_B_est", ActualValue::from(cell_num(&r_ecb[0]))),
            ("LogEC50_B_se", ActualValue::from(cell_num(&r_ecb[1]))),
        ],
    );
}

#[test]
fn r13_1_domain_restricted_ols_and_deming_r_oracle() {
    let xr = [2.0, 6.0, 10.0, 11.5, 13.0, 14.5, 16.0, 20.0, 24.0];
    let yr = [85.0, 42.0, 23.2, 26.5, 29.1, 32.8, 35.4, -12.0, -45.0];
    let points = xy_pts(&xr, &yr);

    // Direct OLS and Deming domain-restricted oracle (`crates/fit/tests/oracles/fit_oracles.json`).
    let oracles = fit_oracles_r452();
    let ols =
        simple_linear_regression(&points, &SimpleLinearOptions { x_range_filter: Some((Some(10.0), Some(16.0))), ..SimpleLinearOptions::default() })
            .unwrap();
    assert_eq!((ols.n, ols.n_excluded_by_range, ols.df_residual), (5, 4, 3));
    assert_close(ols.bands.first().unwrap().x, 10.0, 1e-12, "OLS band x_min");
    assert_close(ols.bands.last().unwrap().x, 16.0, 1e-12, "OLS band x_max");

    let in_range: Vec<DataPoint> = points.iter().filter(|p| (10.0..=16.0).contains(&p.x0())).cloned().collect();
    let dem = deming_regression(&in_range, &DemingOptions::default()).unwrap();
    assert_eq!((dem.n, dem.df), (5, 3));
    oracles.assert_case(
        "domain_restricted_ols_and_deming",
        &[
            ("ols_slope", ActualValue::from(ols.slope)),
            ("ols_se_slope", ActualValue::from(ols.se_slope)),
            ("ols_ci_slope_lo", ActualValue::from(ols.ci_slope.0)),
            ("ols_ci_slope_hi", ActualValue::from(ols.ci_slope.1)),
            ("ols_intercept", ActualValue::from(ols.intercept)),
            ("ols_se_intercept", ActualValue::from(ols.se_intercept)),
            ("ols_ci_intercept_lo", ActualValue::from(ols.ci_intercept.0)),
            ("ols_ci_intercept_hi", ActualValue::from(ols.ci_intercept.1)),
            ("ols_r2", ActualValue::from(ols.r_squared)),
            ("ols_sy_x", ActualValue::from(ols.sy_x)),
            ("ols_f_stat", ActualValue::from(ols.f_stat)),
            ("ols_p_value", ActualValue::from(ols.p_value)),
            ("dem_slope", ActualValue::from(dem.slope)),
            ("dem_se_slope", ActualValue::from(dem.se_slope)),
            ("dem_intercept", ActualValue::from(dem.intercept)),
            ("dem_se_intercept", ActualValue::from(dem.se_intercept)),
        ],
    );

    // Verify ResultSheet OLS and orthogonal Deming (lambda = 1.0) via execute_analysis with x_range_filter.
    let sheet = xy_sheet_single("restricted", "Domain Restricted", "A", &xr, &yr);
    for (deming_model_ii, exp_slope, exp_int, lbl) in [(false, ols.slope, ols.intercept, "OLS"), (true, dem.slope, dem.intercept, "Deming")] {
        let rs = exec_lin(
            &sheet,
            LinearRegressionSpec { deming_model_ii, x_range_filter: Some((Some(10.0), Some(16.0))), ..LinearRegressionSpec::default() },
        );
        assert_close(rs.lookup_scalar("Slope", Some(0)).unwrap(), exp_slope, 1e-12, &format!("ResultSheet {lbl} slope"));
        assert_close(rs.lookup_scalar("YIntercept", Some(0)).unwrap(), exp_int, 1e-11, &format!("ResultSheet {lbl} intercept"));
        assert_close(rs.fitted_curves[0].points.first().unwrap().x, 10.0, 1e-12, &format!("{lbl} overlay min X"));
        assert_close(rs.fitted_curves[0].points.last().unwrap().x, 16.0, 1e-12, &format!("{lbl} overlay max X"));
    }
}

#[test]
fn r46_5_shapiro_wilk_n3_n4_n5_royston_as_r94_reproducer_and_oracles() {
    let oracles = fit_oracles_r452();
    let case_ids = [
        "sw_n3_1_2_3",
        "sw_n3_1_1_2",
        "sw_n3_1_1p5_10",
        "sw_n4_1_4",
        "sw_n4_1_2_3_10",
        "sw_n4_1_1_1_10",
        "sw_n4_2p3_3p8",
        "sw_n5_1_5",
        "sw_n5_1_4_20",
        "sw_n5_1p2_4p9",
        "sw_n6_1_5_15",
    ];
    for cid in case_ids {
        let case = oracles.case(cid).unwrap();
        let sample = case.input_f64_vec(&oracles.file, "sample").unwrap();
        let res = shapiro_wilk_test(&sample).unwrap();
        oracles.assert_case(cid, &[("w", ActualValue::from(res.statistic)), ("p_value", ActualValue::from(res.p_value))]);
        assert_eq!(res.passed, res.p_value >= 0.05);

        let affine: Vec<f64> = sample.iter().rev().map(|&v| 1.0e6 + 1.0e-3 * v).collect();
        let res_aff = shapiro_wilk_test(&affine).unwrap();
        assert_approx_eq(res_aff.statistic, res.statistic, 1e-6, 1e-6, &format!("{cid} affine W"));
        if res.p_value > 1e-6 {
            assert_approx_eq(res_aff.p_value, res.p_value, 1e-4, 1e-4, &format!("{cid} affine p"));
        }
    }
    for bad in [&[1.0, 2.0][..], &[5.0; 4], &[1.0, 2.0, f64::NAN, 4.0], &[1.0, 2.0, 3.0, f64::INFINITY]] {
        assert!(shapiro_wilk_test(bad).is_none());
    }

    let fit = fit_with(
        &dsl_compile("Y = a + b * X"),
        &[series_xy(0, "N5", &[0.0, 1.0, 2.0, 3.0, 4.0], &[1.0, 2.0, 3.0, 4.0, 20.0])],
        &SolverConfig { compute_normality: true, compute_profile_ci: false, ..Default::default() },
    );
    let (fit_sw, dir_sw) = (fit.normality.as_ref().unwrap(), shapiro_wilk_test(&fit.datasets[0].residuals).unwrap());
    assert_approx_eq(fit_sw.statistic, dir_sw.statistic, 1e-14, 1e-14, "n=5 SW W");
    assert_approx_eq(fit_sw.p_value, dir_sw.p_value, 1e-14, 1e-14, "n=5 SW p");
}

#[test]
fn r46_8_rk45_rejected_step_shrink_exponent_and_ode_accuracy_oracles() {
    // Verify observable adaptive step rejection against independently computed exact-rational
    // Dormand & Prince (1980) / Hairer, Nørsett & Wanner (1993) §II.4 eq. (4.13) retry step
    // sizes (`dsl_special_oracles.py`), without mirroring Butcher tableau weights in the test.
    // A mutated `-1/4` rejection exponent shifts `h_retry` by ~20-24% and fails cleanly.
    let dsl_oracles = dsl_special_oracles();
    let mut h_retries = Vec::new();
    for lam in [5.0_f64, 6.0] {
        let mut stage_ts = Vec::new();
        let y_end = integrate_rk45(0.0, 1.0, 1.0, |t, y| {
            stage_ts.push(t);
            Some(-lam * y)
        })
        .unwrap();
        assert_approx_eq(y_end, (-lam).exp(), 1e-8, 1e-7, &format!("RK45 exp(-{lam})"));
        assert!(stage_ts.len() >= 14);
        assert_approx_eq(stage_ts[0], 0.0, 1e-15, 0.0, "k1 t");
        assert_approx_eq(stage_ts[7], 0.0, 1e-15, 0.0, "retry k1 t");
        let h0 = 0.05_f64;
        assert_approx_eq(stage_ts[1], 0.2 * h0, 1e-15, 1e-15, "k2 t");
        let h_retry = 5.0 * stage_ts[8];
        let shrink_factor = h_retry / h0;
        assert!(
            (0.105..0.495).contains(&shrink_factor),
            "expected unclamped shrink factor strictly inside (0.105, 0.495) for lam={lam}, got {shrink_factor}"
        );
        h_retries.push(h_retry);
    }
    dsl_oracles.assert_case(
        "rk45_unclamped_retry_steps",
        &[("h_retry_lam5", ActualValue::from(h_retries[0])), ("h_retry_lam6", ActualValue::from(h_retries[1]))],
    );

    let mut ts_clamped = Vec::new();
    let y_stiff = integrate_rk45(0.0, 1.0, 1.0, |t, y| {
        ts_clamped.push(t);
        Some(-20.0 * y)
    })
    .unwrap();
    assert_approx_eq(y_stiff, (-20.0_f64).exp(), 1e-9, 1e-6, "exp(-20)");
    assert_approx_eq(ts_clamped[7], 0.0, 1e-15, 0.0, "stiff retry t");
    assert_approx_eq((5.0 * ts_clamped[8]) / 0.05, 0.1, 1e-12, 1e-12, "clamped shrink == 0.1");

    let logistic_exact = |t: f64| 10.0 / (1.0 + 19.0 * (-2.0 * t).exp());
    let log_rhs = |_t: f64, y: f64| Some(2.0 * y * (1.0 - y / 10.0));
    for t_end in [0.5_f64, 2.0, 5.0] {
        assert_approx_eq(integrate_rk45(0.0, t_end, 0.5, log_rhs).unwrap(), logistic_exact(t_end), 1e-7, 1e-7, "logistic fwd");
    }
    assert_approx_eq(integrate_rk45(2.0, 0.5, logistic_exact(2.0), log_rhs).unwrap(), logistic_exact(0.5), 1e-7, 1e-7, "logistic back 2->0.5");
    assert_approx_eq(integrate_rk45(5.0, 0.5, logistic_exact(5.0), log_rhs).unwrap(), logistic_exact(0.5), 1e-5, 1e-5, "logistic back 5->0.5");

    let dsl_osc = dsl_compile("Y0 = A\ndY/dX = B * Y * cos(X)");
    let p_osc: Vec<f64> = dsl_osc.param_names().iter().map(|n| if n == "B" { 6.0 } else { 1.0 }).collect();
    for x in [0.5_f64, core::f64::consts::FRAC_PI_2, core::f64::consts::PI, 2.0 * core::f64::consts::PI] {
        assert_approx_eq(dsl_osc.eval(&[x], &p_osc, 0).unwrap(), (6.0 * x.sin()).exp(), 1e-6, 1e-6, "DSL osc ODE");
    }
    assert_approx_eq(integrate_rk45(2.0 * core::f64::consts::PI, 0.0, 1.0, |t, y| Some(6.0 * y * t.cos())).unwrap(), 1.0, 1e-6, 1e-6, "osc back");
}

#[test]
fn r46_4_rout_detect_outliers_top_30_percent_motulsky_brown_2006() {
    let pts: Vec<DataPoint> = (0..100).map(|i| DataPoint { row: i, ..DataPoint::xy(i as f64, 100.0) }).collect();
    let res: Vec<f64> = (0..100)
        .map(|i| {
            if i < 69 {
                if i % 2 == 0 { 0.01 } else { -0.01 }
            } else if i == 69 {
                1.0
            } else {
                10.0
            }
        })
        .collect();
    let out = rout_detect_outliers(&pts, &res, 2, 5.0).unwrap();
    assert_eq!(out.outlier_indices.len(), 30);
    assert!(!out.audit[69].is_outlier);
    assert_approx_eq(out.audit[69].q_value, 1.0, 1e-15, 0.0, "31st point untested");
    assert!((70..100).all(|i| out.audit[i].is_outlier));

    let pts20: Vec<DataPoint> = (0..20).map(|i| DataPoint { row: i, ..DataPoint::xy(i as f64, 50.0) }).collect();
    let mut res20: Vec<f64> = (0..20).map(|i| if i % 2 == 0 { 0.1 } else { -0.1 }).collect();
    for (idx, val) in [(2, 0.14), (5, -0.17), (9, 0.20), (11, -0.25), (14, 4.0), (18, -5.5)] {
        res20[idx] = val;
    }
    let out20 = rout_detect_outliers(&pts20, &res20, 2, 1.0).unwrap();
    assert_eq!(out20.outlier_indices, vec![14, 18]);

    // Independent R `stats::quantile(..., type=7)` & `stats::pt` references (`crates/fit/tests/oracles/fit_oracles_r461.json`).
    fit_oracles_r461().assert_case(
        "rout20_rsdr_and_bh",
        &[
            ("rsdr", ActualValue::from(out20.rsdr)),
            ("p_rank_1", ActualValue::from(out20.audit[18].p_value)),
            ("p_rank_2", ActualValue::from(out20.audit[14].p_value)),
            ("p_rank_3", ActualValue::from(out20.audit[11].p_value)),
            ("q_rank_2", ActualValue::from(out20.audit[14].q_value)),
            ("q_rank_3", ActualValue::from(out20.audit[11].q_value)),
        ],
    );
    for i in [0, 1, 3, 4, 6, 7, 8, 10, 12, 13, 15, 16, 17, 19] {
        assert_approx_eq(out20.audit[i].q_value, 1.0, 1e-15, 0.0, "untested q");
        assert!(!out20.audit[i].is_outlier);
    }

    assert!(matches!(rout_detect_outliers(&pts20, &res20, 2, f64::NAN), Err(FitError::InvalidParameter { .. })));
    assert!(matches!(rout_detect_outliers(&pts20, &res20, 2, 120.0), Err(FitError::InvalidParameter { .. })));
    let mut bad = res20;
    bad[0] = f64::NAN;
    assert!(matches!(rout_detect_outliers(&pts20, &bad, 2, 1.0), Err(FitError::InvalidParameter { .. })));
}

#[test]
fn r46_3_replicates_lack_of_fit_presummarized_and_multidataset_oracles() {
    let expand_n3 = |x: f64, y_bar: f64, sd: f64, ds: usize| -> Vec<DataPoint> {
        [-1.0_f64, 0.0, 1.0].into_iter().map(|o| DataPoint { data_set_index: ds, ..DataPoint::xy(x, y_bar + o * sd) }).collect()
    };
    let sum_pt = |row: usize, x: f64, y: f64, sd: f64| DataPoint { sd: Some(sd), n: Some(3.0), row, ..DataPoint::xy(x, y) };

    let mut sum_pts = vec![sum_pt(0, 1.0, 10.0, 1.0), sum_pt(1, 1.0, 12.0, 1.0), sum_pt(2, 2.0, 15.0, 1.0)];
    assert!(simple_linear_regression(&sum_pts, &SimpleLinearOptions::default()).unwrap().lack_of_fit.is_none());

    sum_pts.push(sum_pt(3, 3.0, 25.0, 1.5));
    let mut raw_pts = Vec::new();
    for (x, yb, sd) in [(1.0, 10.0, 1.0), (1.0, 12.0, 1.0), (2.0, 15.0, 1.0), (3.0, 25.0, 1.5)] {
        raw_pts.extend(expand_n3(x, yb, sd, 0));
    }
    let (fit_sum, fit_raw) =
        (simple_linear_regression(&sum_pts, &Default::default()).unwrap(), simple_linear_regression(&raw_pts, &Default::default()).unwrap());
    let (lof_s, lof_r) = (fit_sum.lack_of_fit.as_ref().unwrap(), fit_raw.lack_of_fit.as_ref().unwrap());
    assert_eq!((lof_s.df_pure_error, lof_s.df_lack_of_fit), (9, 1));
    assert_eq!((lof_s.df_pure_error, lof_s.df_lack_of_fit), (lof_r.df_pure_error, lof_r.df_lack_of_fit));
    assert_approx_eq(lof_s.ss_pure_error, lof_r.ss_pure_error, 1e-12, 1e-12, "SS_PE");
    assert_approx_eq(lof_s.ss_lack_of_fit, lof_r.ss_lack_of_fit, 1e-12, 1e-12, "SS_LOF");
    assert_approx_eq(lof_s.f_stat, lof_r.f_stat, 1e-12, 1e-12, "F");
    assert_approx_eq(lof_s.p_value, lof_r.p_value, 1e-12, 1e-12, "p");

    let mut mixed = expand_n3(1.0, 10.0, 1.0, 0);
    mixed.push(sum_pt(3, 1.0, 12.0, 1.0));
    mixed.extend(expand_n3(2.0, 15.0, 1.0, 0));
    mixed.extend(expand_n3(3.0, 25.0, 1.5, 0));
    let lof_m = replicates_lack_of_fit(&mixed, fit_raw.rss, fit_raw.df_residual).unwrap();
    assert_eq!(lof_m.df_pure_error, lof_r.df_pure_error);
    assert_approx_eq(lof_m.ss_pure_error, lof_r.ss_pure_error, 1e-12, 1e-12, "mixed SS_PE");

    let two_curves = [
        DataPoint { data_set_index: 0, row: 0, ..DataPoint::xy(1.0, 2.0) },
        DataPoint { data_set_index: 0, row: 1, ..DataPoint::xy(2.0, 4.0) },
        DataPoint { data_set_index: 1, row: 0, ..DataPoint::xy(1.0, 20.0) },
        DataPoint { data_set_index: 1, row: 1, ..DataPoint::xy(2.0, 40.0) },
    ];
    assert!(replicates_lack_of_fit(&two_curves, 1.0, 2).is_none());
}

#[test]
fn r46_2_poisson_aic_aicc_bic_and_model_comparison_reproducer_and_oracle() {
    let xs = [0.0, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 8.0, 10.0, 12.0];
    let ys = [100.0, 74.0, 55.0, 41.0, 30.0, 22.0, 16.0, 9.0, 5.0, 3.0];
    let ds = [series_xy(0, "Counts", &xs, &ys)];

    let exp2 = dsl_compile("Y = A * exp(-K * X)");
    let decay3 = get_builtin_model("one_phase_decay").unwrap();
    let pois_cfg = SolverConfig { method: FitMethod::PoissonDeviance, compute_profile_ci: false, ..Default::default() };
    let fit2 = fit_with(&exp2, &ds, &pois_cfg);
    assert_eq!(fit2.status, FitStatus::Converged);

    // Independent R `stats::glm(ys ~ xs, family = poisson(link = "log"))` / `stats::BIC` / `stats::optim`
    // references (`crates/fit/tests/oracles/fit_oracles_r461.json`).
    let oracles = fit_oracles_r461();
    let hooks = HookContext::default();
    let f_spec = ModelComparisonSpec::ExtraSumOfSquaresF { alternative_equation_id: "one_phase_decay".to_owned() };
    assert!(matches!(
        compare_models(&fit2, decay3.as_ref(), &ds, &hooks, &pois_cfg, &f_spec),
        Err(FitError::InvalidParameter { name: "comparison", .. })
    ));
    assert!(matches!(
        compare_models_checked(&fit2, decay3.as_ref(), &ds, &hooks, &pois_cfg, &f_spec),
        Err(FitError::InvalidParameter { name: "comparison", .. })
    ));

    let ls_cfg = SolverConfig { method: FitMethod::LeastSquares, compute_profile_ci: false, ..Default::default() };
    let lrt_spec = ModelComparisonSpec::LikelihoodRatioTest { alternative_equation_id: "one_phase_decay".to_owned() };
    assert!(matches!(
        compare_models(&fit2, decay3.as_ref(), &ds, &hooks, &ls_cfg, &lrt_spec),
        Err(FitError::InvalidParameter { name: "comparison", .. })
    ));

    let (fit3, aicc_cmp) = compare_models(
        &fit2,
        decay3.as_ref(),
        &ds,
        &hooks,
        &pois_cfg,
        &ModelComparisonSpec::Aicc { alternative_equation_id: "one_phase_decay".to_owned() },
    )
    .unwrap();
    let ModelComparisonOutcome::Aicc(a) = aicc_cmp else { panic!("expected Aicc") };
    assert_approx_eq(a.aicc_a, fit2.aic_c.unwrap(), 1e-12, 1e-12, "compare AICc A parity");
    assert_approx_eq(a.aicc_b, fit3.aic_c.unwrap(), 1e-12, 1e-12, "compare AICc B parity");
    assert_eq!(a.preferred_index, 0);

    let ds_plat = [series_xy(0, "CountsPlateau", &xs, &[120.0, 94.0, 75.0, 61.0, 50.0, 42.0, 36.0, 29.0, 25.0, 23.0])];
    let fit2_dsl_p = fit_with(&exp2, &ds_plat, &pois_cfg);
    // Unverified custom DSL vs built-in equation is rejected for LRT (R30.10).
    assert!(matches!(
        compare_models(&fit2_dsl_p, decay3.as_ref(), &ds_plat, &hooks, &pois_cfg, &lrt_spec),
        Err(FitError::InvalidParameter { name: "comparison", .. })
    ));
    // Express the mathematically identical 2-parameter decay-to-zero null model as `one_phase_decay`
    // with `Plateau = 0` so nesting with unconstrained `one_phase_decay` is explicitly verified.
    let mut pois_zero_plateau = pois_cfg.clone();
    pois_zero_plateau.parameter_rules.push(curvebook_doc::ParameterRule {
        name: String::from("Plateau"),
        scope: curvebook_doc::ParameterScope::Constant(0.0),
        initial_override: None,
        lower_bound: None,
        upper_bound: None,
    });
    let fit2_p = fit_with(decay3.as_ref(), &ds_plat, &pois_zero_plateau);
    let (_fit3_p, lrt_cmp) = compare_models(&fit2_p, decay3.as_ref(), &ds_plat, &hooks, &pois_cfg, &lrt_spec).unwrap();
    let ModelComparisonOutcome::LikelihoodRatioTest(lrt) = lrt_cmp else { panic!("expected LRT") };
    assert_eq!(lrt.df_diff, 1);
    assert!(lrt.preferred_complex_model);
    oracles.assert_case(
        "poisson_decay_ic_and_lrt",
        &[
            ("aicc_2", ActualValue::from(fit2.aic_c.unwrap())),
            ("bic_2", ActualValue::from(fit2.bic.unwrap())),
            ("aicc_3", ActualValue::from(fit3.aic_c.unwrap())),
            ("delta_aicc", ActualValue::from(a.delta_aicc)),
            ("lrt_stat", ActualValue::from(lrt.lr_statistic)),
            ("lrt_p", ActualValue::from(lrt.p_value)),
        ],
    );
}

#[test]
fn r46_3_replicates_lack_of_fit_weighted_and_presummarized_oracles() {
    let line = get_builtin_model("straight_line").unwrap();
    let rep_xs = [1.0, 1.0, 1.0, 2.0, 2.0, 2.0, 4.0, 4.0, 4.0, 8.0, 8.0, 8.0];
    let cfg_wls =
        SolverConfig { weighting: WeightingScheme::RelativeSquare, compute_lack_of_fit: true, compute_profile_ci: false, ..Default::default() };

    let oracles = fit_oracles_r452();
    let fit_c = fit_with(
        line.as_ref(),
        &[series_xy(0, "WlsCurved", &rep_xs, &[126.5, 127.0, 127.5, 203.0, 204.0, 205.0, 506.0, 508.0, 510.0, 1710.0, 1716.0, 1722.0])],
        &cfg_wls,
    );
    let lof_c = fit_c.lack_of_fit.unwrap();
    assert_eq!((lof_c.df_pure_error, lof_c.df_lack_of_fit), (8, 2));
    oracles.assert_case(
        "wls_lack_of_fit_curved",
        &[
            ("ss_pure_error", ActualValue::from(lof_c.ss_pure_error)),
            ("ss_lack_of_fit", ActualValue::from(lof_c.ss_lack_of_fit)),
            ("f_stat", ActualValue::from(lof_c.f_stat)),
        ],
    );
    assert_approx_eq(lof_c.ss_pure_error + lof_c.ss_lack_of_fit, fit_c.weighted_ss, 1e-10, 1e-10, "curved partition");
    assert!(lof_c.significant_lack_of_fit && lof_c.p_value < 1e-12);

    let fit_l = fit_with(
        line.as_ref(),
        &[series_xy(0, "WlsLinear", &rep_xs, &[14.5, 15.0, 15.5, 24.0, 25.0, 26.0, 43.0, 45.0, 47.0, 81.0, 85.0, 89.0])],
        &cfg_wls,
    );
    let lof_l = fit_l.lack_of_fit.unwrap();
    oracles.assert_case(
        "wls_lack_of_fit_linear",
        &[("ss_pure_error", ActualValue::from(lof_l.ss_pure_error)), ("ss_lack_of_fit", ActualValue::from(lof_l.ss_lack_of_fit))],
    );
    assert_approx_eq(lof_l.ss_pure_error + lof_l.ss_lack_of_fit, fit_l.weighted_ss, 1e-12, 1e-12, "lin partition");
    assert!(!lof_l.significant_lack_of_fit);

    let raw_groups: [(f64, &[f64]); 4] = [(1.0, &[2.0, 4.0, 6.0]), (1.0, &[3.0, 5.0]), (2.0, &[8.0, 9.0, 10.0]), (4.0, &[16.0, 18.0, 20.0])];
    let (mut raw_pts, mut sum_pts) = (Vec::new(), Vec::new());
    for (r, (x, ys)) in raw_groups.into_iter().enumerate() {
        for &y in ys {
            raw_pts.push(DataPoint { row: raw_pts.len(), ..DataPoint::xy(x, y) });
        }
        let (m, sd, n) = mean_sd_n(ys);
        sum_pts.push(DataPoint { sd: Some(sd), n: Some(n), row: r, ..DataPoint::xy(x, m) });
    }
    let mut ds_sum = series_from_pts(0, "Sum", sum_pts);
    ds_sum.is_pre_summarized = true;
    let cfg_unw = SolverConfig { compute_lack_of_fit: true, compute_profile_ci: false, ..Default::default() };
    let lof_raw = fit_with(line.as_ref(), &[series_from_pts(0, "Raw", raw_pts)], &cfg_unw).lack_of_fit.unwrap();
    let lof_sum = fit_with(line.as_ref(), &[ds_sum], &cfg_unw).lack_of_fit.unwrap();
    assert_eq!((lof_sum.df_pure_error, lof_sum.df_lack_of_fit), (lof_raw.df_pure_error, lof_raw.df_lack_of_fit));
    assert_approx_eq(lof_sum.ss_pure_error, lof_raw.ss_pure_error, 1e-10, 1e-10, "sum vs raw ss_pe");
    assert_approx_eq(lof_sum.ss_lack_of_fit, lof_raw.ss_lack_of_fit, 1e-10, 1e-10, "sum vs raw ss_lof");
    assert_approx_eq(lof_sum.f_stat, lof_raw.f_stat, 1e-10, 1e-10, "sum vs raw F");
    assert_approx_eq(lof_sum.p_value, lof_raw.p_value, 1e-10, 1e-10, "sum vs raw p");

    let sum_uniq: Vec<DataPoint> = [(1.0, 4.0, 1.5, 3.0), (2.0, 9.0, 1.0, 3.0), (3.0, 14.0, 1.2, 3.0), (4.0, 19.0, 1.8, 3.0)]
        .into_iter()
        .enumerate()
        .map(|(r, (x, y, sd, n))| DataPoint { sd: Some(sd), n: Some(n), row: r, ..DataPoint::xy(x, y) })
        .collect();
    let mut ds_obs = series_from_pts(0, "ObsSd", sum_uniq);
    ds_obs.is_pre_summarized = true;
    assert!(fit_with(line.as_ref(), &[ds_obs], &SolverConfig { weighting: WeightingScheme::ObservedSd, ..cfg_unw }).lack_of_fit.is_none());
}

#[test]
fn r46_4_rout_motulsky_brown_2006_top_30_percent_bh_reproducer_and_oracle() {
    let mut is_elevated = [false; 100];
    for k in 0..15 {
        is_elevated[k] = true;
        is_elevated[99 - k] = true;
    }
    is_elevated[49] = true;
    let xs: Vec<f64> = (0..100).map(|i| (i as f64) - 49.5).collect();
    let ys: Vec<f64> = (0..100)
        .map(|i| {
            let eps = if is_elevated[i] {
                if i == 49 {
                    1.320
                } else if i < 50 {
                    if i % 2 == 0 { 1.320 } else { -1.320 }
                } else if (99 - i) % 2 == 0 {
                    -1.320
                } else {
                    1.320
                }
            } else if i % 2 == 0 {
                0.50
            } else {
                -0.50
            };
            10.0 + 2.0 * xs[i] + eps
        })
        .collect();

    let line = get_builtin_model("straight_line").unwrap();
    let cfg = SolverConfig {
        method: FitMethod::RoutOutlierElimination { fdr_q_percent: 3.6 },
        compute_profile_ci: false,
        compute_bands: false,
        ..Default::default()
    };
    let fit = fit_with(line.as_ref(), &[series_xy(0, "Rout31pct", &xs, &ys)], &cfg);
    assert_eq!(fit.n_outliers_excluded, 0);
    assert!(fit.rout.as_ref().unwrap().audit.iter().all(|a| !a.is_outlier));

    let mut ys_mixed = ys;
    ys_mixed[0] += 50.0;
    ys_mixed[1] -= 50.0;
    ys_mixed[99] += 60.0;
    let fit_m = fit_with(line.as_ref(), &[series_xy(0, "RoutMixed", &xs, &ys_mixed)], &cfg);
    let rout_m = fit_m.rout.as_ref().unwrap();
    assert_eq!((fit_m.n_outliers_excluded, &rout_m.outlier_indices), (3, &vec![0, 1, 99]));
    assert!(rout_m.audit.iter().filter(|a| (a.q_value - 1.0).abs() < 1e-12 && !a.is_outlier).count() >= 70);
}

#[test]
fn r46_6_inverse_interpolation_calibration_vs_mean_response_and_deming_note() {
    let (cal_x, cal_y) = ([1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0], [3.1, 4.8, 7.3, 8.7, 11.4, 12.6, 15.2, 16.9]);
    let mut xy = XyTable::new(SubcolumnMode::Single, 1, cal_x.len() + 2).unwrap();
    for (r, (&x, &y)) in cal_x.iter().zip(&cal_y).enumerate() {
        xy.set_x_cell(r, Cell::number(x)).unwrap();
        xy.data_sets[0].cells[r][0] = Cell::number(y);
    }
    xy.data_sets[0].cells[8][0] = Cell::number(10.0);
    xy.set_x_cell(9, Cell::number(4.5)).unwrap();
    let sheet = DataSheet::new("cal-sheet", "Calibration", TableArchetype::Xy(xy)).unwrap();

    let lin_res = exec_lin(&sheet, LinearRegressionSpec { interpolate_unknowns: true, ..Default::default() });
    let lin_tab = find_tab(&lin_res, "linear_interpolated");
    assert_eq!(lin_tab.column_headers, vec!["Input", "Interpolated", "Mean-Response CI", "Calibration / Prediction Interval", "Direction"]);
    let (l_cl, l_ch) = unwrap_ci_cell(&lin_tab.rows[0][2], "lin CI");
    let (l_pl, l_ph) = unwrap_ci_cell(&lin_tab.rows[0][3], "lin PI");
    linear_fieller_oracles().assert_case(
        "fieller_cal_y10_m1_result_sheet",
        &[
            ("ci_lo", ActualValue::from(l_cl)),
            ("ci_hi", ActualValue::from(l_ch)),
            ("pi_lo", ActualValue::from(l_pl)),
            ("pi_hi", ActualValue::from(l_ph)),
        ],
    );
    assert!(l_pl < l_cl && l_ch < l_ph);

    let nl_res = exec_nl(&sheet, NonlinearFitSpec { interpolate_unknowns: true, ..nl_fast("straight_line") });
    let nl_tab = find_tab(&nl_res, "nonlinear_interpolated");
    assert_eq!(nl_tab.column_headers, vec!["Input", "Interpolated", "Mean-Response CI", "Calibration / Prediction Interval", "Direction", "Dataset"]);
    let (n_cl, n_ch) = unwrap_ci_cell(&nl_tab.rows[0][2], "nl CI");
    let (n_pl, n_ph) = unwrap_ci_cell(&nl_tab.rows[0][3], "nl PI");
    for (got, exp, lbl) in [(n_cl, l_cl, "nl CI lo"), (n_ch, l_ch, "nl CI hi"), (n_pl, l_pl, "nl PI lo"), (n_ph, l_ph, "nl PI hi")] {
        assert_approx_eq(got, exp, 1e-8, 1e-8, lbl);
    }

    let dem_res = exec_lin(&sheet, LinearRegressionSpec { deming_model_ii: true, ..Default::default() });
    assert!(find_tab(&dem_res, "deming_summary").footnotes.iter().any(|f| f.contains("1.0") && f.contains("lambda")));

    let line_m = get_builtin_model("straight_line").unwrap();
    let mut ds_w = series_xy(0, "WlsCal", &[1.0, 2.0, 4.0, 8.0, 16.0], &[5.1, 9.8, 20.5, 39.2, 81.4]);
    ds_w.unknowns_y.push((5, 30.0).into());
    let cfg_w = SolverConfig {
        weighting: WeightingScheme::RelativeSquare,
        interpolate_unknowns: true,
        compute_profile_ci: false,
        compute_bands: true,
        compute_prediction_bands: true,
        ..Default::default()
    };
    let fit_w = fit_with(line_m.as_ref(), std::slice::from_ref(&ds_w), &cfg_w);
    let unk = &fit_w.interpolated_x[0];
    let (ci_lo, ci_hi) = unwrap_finite_ci(unk.ci_bounds_option().unwrap(), "WLS CI");
    let (pi_lo, pi_hi) = unwrap_finite_ci(unk.pred_bounds_option().unwrap(), "WLS PI");
    assert!(pi_lo < ci_lo && ci_lo < unk.output_estimate && unk.output_estimate < ci_hi && ci_hi < pi_hi);

    let ds_fwd = DatasetSeries { unknowns_y: Vec::new(), unknowns_x: vec![(0, pi_lo), (1, pi_hi)], ..ds_w };
    let fit_fwd = fit_with(line_m.as_ref(), &[ds_fwd], &cfg_w);
    let (_, fwd_hi) = unwrap_finite_ci(fit_fwd.interpolated_y[0].pred_bounds_option().unwrap(), "fwd hi");
    let (fwd_lo, _) = unwrap_finite_ci(fit_fwd.interpolated_y[1].pred_bounds_option().unwrap(), "fwd lo");
    assert_approx_eq(fwd_hi, 30.0, 1e-6, 1e-6, "WLS lower duality");
    assert_approx_eq(fwd_lo, 30.0, 1e-6, 1e-6, "WLS upper duality");
}

#[test]
fn r46_7_centered_poly_default_parameter_rules_wiring_oracle() {
    let skew_xs = [100.0, 100.5, 101.0, 101.5, 102.0, 102.6, 103.3, 104.1, 105.0, 106.0, 107.2, 108.6];
    let mean_x = skew_xs.iter().sum::<f64>() / (skew_xs.len() as f64);
    let coeffs = [12.5, -1.8, 0.25, -0.02, 0.005, -0.0005, 0.0001];

    for deg in 1..=6 {
        let id = format!("centered_poly_{deg}");
        let model = get_builtin_model(&id).unwrap();
        let ys: Vec<f64> = skew_xs.iter().map(|&x| (0..=deg).fold(0.0, |acc, k| acc + coeffs[k] * (x - mean_x).powi(k as i32))).collect();
        let fit = fit_default(model.as_ref(), &[series_xy(0, &id, &skew_xs, &ys)]);
        assert_eq!(
            (fit.status, fit.k_free, fit.covariance.numerical_rank, fit.covariance.ambiguous),
            (FitStatus::Converged, deg + 1, deg + 1, false)
        );
        assert!(fit.parameters.iter().all(|p| p.se.is_nan() && (p.ci_lower, p.ci_upper) == (CiBound::Unavailable, CiBound::Unavailable)));
        assert!(fit.fixed_constants.iter().any(|(n, v, _)| n == "XCenter" && (*v - mean_x).abs() < 1e-10));
        for (k, &exp) in coeffs.iter().enumerate().take(deg + 1) {
            assert_approx_eq(param_val(&fit, &format!("B{k}")), exp, 1e-5, 1e-5, &format!("{id} B{k}"));
        }
    }

    let poly2 = get_builtin_model("centered_poly_2").unwrap();
    let ys_custom: Vec<f64> = skew_xs.iter().map(|&x| 4.0 + 1.5 * (x - 120.0) - 0.05 * (x - 120.0).powi(2)).collect();
    let ds_c = [series_xy(0, "CustomXCenter", &skew_xs, &ys_custom)];

    let fit_c = fit_with(poly2.as_ref(), &ds_c, &cfg_rules(vec![rule_const("XCenter", 120.0)]));
    assert_eq!(fit_c.status, FitStatus::Converged);
    assert!(fit_c.fixed_constants.iter().any(|(n, v, _)| n == "XCenter" && (*v - 120.0).abs() < 1e-12));
    assert_approx_eq(param_val(&fit_c, "B0"), 4.0, 1e-6, 1e-6, "override B0");

    let fit_l = fit_with(poly2.as_ref(), &ds_c, &cfg_rules(vec![rule_local("XCenter")]));
    assert_eq!((fit_l.status, fit_l.k_free), (FitStatus::Ambiguous, 4));
    assert!(fit_l.covariance.numerical_rank < 4);
}

#[test]
fn r46_8_more_newton_trust_region_lm_convergence_oracles() {
    let model = get_builtin_model("one_site_specific_binding").unwrap();
    let xs = [1e-4, 5e-4, 1e-3, 2e-3, 4e-3, 8e-3, 2e-2, 5e-2, 0.1, 0.5];
    let (bmax, kd) = (250_000.0_f64, 0.004_f64);
    let ys: Vec<f64> = xs.iter().map(|&x| bmax * x / (kd + x)).collect();
    let cfg = SolverConfig {
        use_simplex_warm_start: false,
        parameter_rules: vec![rule_local_bounds("Bmax", Some(10_000.0), Some(0.0), None), rule_local_bounds("Kd", Some(0.2), Some(1e-9), None)],
        ..Default::default()
    };
    let fit = fit_with(model.as_ref(), &[series_xy(0, "MultiScale", &xs, &ys)], &cfg);
    assert_eq!(fit.status, FitStatus::Converged);
    assert_approx_eq(param_val(&fit, "Bmax"), bmax, 1e-4, 1e-8, "Moré Bmax");
    assert_approx_eq(param_val(&fit, "Kd"), kd, 1e-10, 1e-8, "Moré Kd");
    assert!(fit.rss < 1e-8);

    let line = get_builtin_model("straight_line").unwrap();
    let cfg_b = SolverConfig {
        use_simplex_warm_start: false,
        parameter_rules: vec![rule_local_bounds("YIntercept", Some(5.0), Some(2.0), None)],
        ..Default::default()
    };
    let fit_b = fit_with(line.as_ref(), &[series_xy(0, "Constrained", &[0.0, 1.0, 2.0, 3.0, 4.0], &[1.0, 3.0, 5.0, 7.0, 9.0])], &cfg_b);
    assert_eq!(fit_b.status, FitStatus::Converged);
    assert_approx_eq(param_val(&fit_b, "YIntercept"), 2.0, 1e-10, 1e-10, "bounded intercept");
    assert_approx_eq(param_val(&fit_b, "Slope"), 5.0 / 3.0, 1e-10, 1e-10, "constrained slope");
}

#[test]
fn cb177_raw_polynomial_translation_invariance_and_r_oracles() {
    let t: Vec<f64> = (0..10).map(|i| i as f64).collect();
    let noise = [0.05, -0.04, 0.02, -0.06, 0.08, -0.03, 0.04, -0.07, 0.02, -0.01];
    let ys: Vec<f64> = t.iter().zip(noise).map(|(&ti, eps)| 2.0 + 0.5 * ti - 0.03 * ti * ti + eps).collect();
    let offsets = [0.0_f64, 1990.0, 45_000.0, 1e6, 1.7e9];

    // Independent R oracle: `lm(y ~ poly(x, d, raw = TRUE))` + `confint(...)` at 95% confidence (`fit_oracles.json`).
    let oracles = fit_oracles_r452();
    let mut poly_actuals: Vec<(&str, ActualValue)> = Vec::new();
    for deg in [2_usize, 3] {
        let model = get_builtin_model(&format!("polynomial_{deg}")).unwrap();
        let mut ref_yhat: Option<Vec<f64>> = None;
        let mut ref_rss = 0.0_f64;
        let mut ref_r2 = 0.0_f64;
        for &offset in &offsets {
            let xs: Vec<f64> = t.iter().map(|&ti| ti + offset).collect();
            let fit = fit_default(model.as_ref(), &[series_xy(0, "Trend", &xs, &ys)]);
            assert_eq!(fit.status, FitStatus::Converged, "deg={deg} offset={offset}");
            assert!(!fit.covariance.ambiguous, "deg={deg} offset={offset} should not trigger ambiguous");
            assert_eq!(fit.covariance.numerical_rank, deg + 1);
            if offset == 0.0 {
                ref_rss = fit.rss;
                ref_r2 = fit.r_squared;
            } else {
                assert_approx_eq(fit.rss, ref_rss, 1e-11, 1e-9, &format!("deg={deg} offset={offset} RSS"));
                assert_approx_eq(fit.r_squared, ref_r2, 1e-11, 1e-9, &format!("deg={deg} offset={offset} R2"));
            }
            for p in &fit.parameters {
                assert!(p.se.is_finite() && p.se > 0.0, "deg={deg} offset={offset} {} SE", p.name);
                assert!(
                    matches!((p.ci_lower, p.ci_upper), (CiBound::Finite(_), CiBound::Finite(_))),
                    "deg={deg} offset={offset} {} CI should be numeric, got ({:?}, {:?})",
                    p.name,
                    p.ci_lower,
                    p.ci_upper
                );
            }
            if let Some(base) = &ref_yhat {
                for (i, (&got, &exp)) in fit.datasets[0].y_hat.iter().zip(base).enumerate() {
                    assert_approx_eq(got, exp, 1e-9, 1e-9, &format!("deg={deg} offset={offset} yhat[{i}]"));
                }
            } else {
                ref_yhat = Some(fit.datasets[0].y_hat.clone());
            }

            if (offset - 1990.0).abs() < 1e-12 && deg == 2 {
                for (name, ek, lk, hk) in [
                    ("B0", "deg2_1990_B0_est", "deg2_1990_B0_lo", "deg2_1990_B0_hi"),
                    ("B1", "deg2_1990_B1_est", "deg2_1990_B1_lo", "deg2_1990_B1_hi"),
                    ("B2", "deg2_1990_B2_est", "deg2_1990_B2_lo", "deg2_1990_B2_hi"),
                ] {
                    let p = fit.parameters.iter().find(|p| p.name == name).unwrap();
                    let (g_lo, g_hi) = unwrap_finite_ci((p.ci_lower, p.ci_upper), name);
                    poly_actuals.push((ek, ActualValue::from(p.estimate)));
                    poly_actuals.push((lk, ActualValue::from(g_lo)));
                    poly_actuals.push((hk, ActualValue::from(g_hi)));
                }
            }
            if offset == 0.0 && deg == 3 {
                let b3 = fit.parameters.iter().find(|p| p.name == "B3").unwrap();
                let (lo, hi) = unwrap_finite_ci((b3.ci_lower, b3.ci_upper), "B3");
                poly_actuals.push(("deg3_0_B3_est", ActualValue::from(b3.estimate)));
                poly_actuals.push(("deg3_0_B3_lo", ActualValue::from(lo)));
                poly_actuals.push(("deg3_0_B3_hi", ActualValue::from(hi)));
            }
        }
        if deg == 2 {
            poly_actuals.push(("deg2_rss", ActualValue::from(ref_rss)));
            poly_actuals.push(("deg2_r2", ActualValue::from(ref_r2)));
        } else {
            poly_actuals.push(("deg3_rss", ActualValue::from(ref_rss)));
            poly_actuals.push(("deg3_r2", ActualValue::from(ref_r2)));
        }
    }
    oracles.assert_case("raw_poly_translation_oracles", &poly_actuals);

    // Higher-order polynomial_4..6 also stay invariant on large offsets.
    for deg in 4..=6 {
        let model = get_builtin_model(&format!("polynomial_{deg}")).unwrap();
        let xs0: Vec<f64> = t.clone();
        let xs1: Vec<f64> = t.iter().map(|&ti| ti + 1e6).collect();
        let fit0 = fit_default(model.as_ref(), &[series_xy(0, "Base", &xs0, &ys)]);
        let fit1 = fit_default(model.as_ref(), &[series_xy(0, "Shift", &xs1, &ys)]);
        assert_eq!(fit1.status, FitStatus::Converged);
        assert_approx_eq(fit1.rss, fit0.rss, 1e-9, 1e-9, &format!("deg={deg} 1e6 RSS"));
    }

    // Degenerate rank-deficient design (only 2 distinct X points for degree 2) must still flag Ambiguous
    // and explain raw polynomial basis collinearity/ill-conditioning without prescribing a replacement model (SP3.3).
    let deg_sheet = xy_sheet_single("rank-def", "RankDef", "Y", &[1990.0, 1990.0, 1991.0, 1991.0], &[1.0, 1.1, 2.0, 2.2]);
    let deg_res = exec_nl(&deg_sheet, nl_fast("polynomial_2"));
    assert!(deg_res.checklist.iter().any(|item| item.explanation.contains("collinear") && item.explanation.contains("ill-conditioned")));
    assert!(deg_res.checklist.iter().all(|item| !item.explanation.contains("centered_poly_2")));
}

#[test]
fn linear_and_replicate_interpolation_carry_row_titles_through_reorder_duplicates_and_failures() {
    use curvebook_doc::{ReplicateFitMode, SubcolumnMode, XColumnMode};

    // 1. Linear regression (IndividualReplicates): titled, duplicate, excluded, empty, and Y-from-X, plus reordered rows.
    let make_linear = |swap_unknowns: bool| {
        let mut xy = XyTable::new(SubcolumnMode::Single, 1, 10).unwrap();
        for (r, (x, y)) in [(0.0, 2.0), (1.0, 4.0), (2.0, 6.0), (3.0, 8.0), (4.0, 10.0)].into_iter().enumerate() {
            xy.set_x_cell(r, Cell::number(x)).unwrap();
            xy.data_sets[0].cells[r][0] = Cell::number(y);
        }
        let u5 = if swap_unknowns { ("Dup", 7.0) } else { ("First", 5.0) };
        let u7 = if swap_unknowns { ("First", 5.0) } else { ("Dup", 7.0) };
        xy.row_titles[5] = String::from(u5.0);
        xy.data_sets[0].cells[5][0] = Cell::number(u5.1);
        xy.row_titles[6] = String::from("Excluded");
        xy.data_sets[0].cells[6][0] = Cell::excluded_number(9.0);
        xy.row_titles[7] = String::from(u7.0);
        xy.data_sets[0].cells[7][0] = Cell::number(u7.1);
        xy.row_titles[8] = String::from("Dup");
        xy.data_sets[0].cells[8][0] = Cell::number(3.0);
        // Row 9: forward Y from X with explicit title.
        xy.row_titles[9] = String::from("Forward X");
        xy.set_x_cell(9, Cell::number(2.5)).unwrap();
        DataSheet::new("lin-ids", "LinearIDs", TableArchetype::Xy(xy)).unwrap()
    };

    let lin_a = exec_lin(&make_linear(false), LinearRegressionSpec { interpolate_unknowns: true, ..Default::default() });
    let tab_a = find_tab(&lin_a, "linear_interpolated");
    assert_eq!(tab_a.column_headers[0], "Sample / Row Title");
    assert_eq!(tab_a.column_headers[5], "Direction");
    assert_eq!(tab_a.rows.len(), 4);
    assert_eq!(tab_a.rows[0][0], ResultCell::Text(String::from("First")));
    assert_eq!(tab_a.rows[0][5], ResultCell::Text(String::from("X from Y")));
    assert_eq!(tab_a.rows[1][0], ResultCell::Text(String::from("Dup [row 8]")));
    assert_eq!(tab_a.rows[2][0], ResultCell::Text(String::from("Dup [row 9]")));
    assert_eq!(tab_a.rows[3][0], ResultCell::Text(String::from("Forward X")));
    assert_eq!(tab_a.rows[3][5], ResultCell::Text(String::from("Y from X")));

    let lin_b = exec_lin(&make_linear(true), LinearRegressionSpec { interpolate_unknowns: true, ..Default::default() });
    let tab_b = find_tab(&lin_b, "linear_interpolated");
    assert_eq!(tab_b.rows[0][0], ResultCell::Text(String::from("Dup [row 6]")));
    assert_eq!(tab_b.rows[1][0], ResultCell::Text(String::from("First")));
    assert_eq!(tab_b.rows[2][0], ResultCell::Text(String::from("Dup [row 9]")));
    assert!((tab_b.rows[1][2].as_f64().unwrap() - 1.5).abs() < 1e-10, "First (Y=5) must stay at X=1.5 after reorder");

    // 2. Zero-slope linear regression: inverse X-from-Y fails cleanly with Unavailable and footnote while Y-from-X succeeds.
    let mut flat = XyTable::new(SubcolumnMode::Single, 1, 6).unwrap();
    for (r, x) in [0.0, 1.0, 2.0, 3.0].into_iter().enumerate() {
        flat.set_x_cell(r, Cell::number(x)).unwrap();
        flat.data_sets[0].cells[r][0] = Cell::number(5.0);
    }
    flat.row_titles[4] = String::from("Flat Fail");
    flat.data_sets[0].cells[4][0] = Cell::number(7.0);
    flat.row_titles[5] = String::from("After Flat");
    flat.set_x_cell(5, Cell::number(2.0)).unwrap();
    let flat_ds = DataSheet::new("flat-lin", "Flat", TableArchetype::Xy(flat)).unwrap();
    let flat_res = exec_lin(&flat_ds, LinearRegressionSpec { interpolate_unknowns: true, ..Default::default() });
    let flat_tab = find_tab(&flat_res, "linear_interpolated");
    assert_eq!(flat_tab.rows[0][0], ResultCell::Text(String::from("Flat Fail")));
    assert_eq!(flat_tab.rows[0][2], ResultCell::Empty, "failed interpolation must keep Empty numeric cell with footnote");
    assert_eq!(flat_tab.rows[1][0], ResultCell::Text(String::from("After Flat")));
    assert!((flat_tab.rows[1][2].as_f64().unwrap() - 5.0).abs() < 1e-10);
    assert!(flat_tab.footnotes.iter().any(|f| f.contains("row 5") && f.contains("zero slope")));

    // 3. Replicate table (2 replicates per row): single titled row stays un-disambiguated; duplicate rows disambiguate cleanly.
    let mut rep =
        XyTable::new_with_x_mode(XColumnMode::Numbers { subcolumn_mode: SubcolumnMode::Single }, SubcolumnMode::RawReplicates(2), 1, 7).unwrap();
    for (r, (x, y0, y1)) in [(0.0, 2.0, 2.1), (1.0, 4.0, 3.9), (2.0, 6.0, 6.1), (3.0, 8.0, 7.9), (4.0, 10.0, 10.1)].into_iter().enumerate() {
        rep.set_x_cell(r, Cell::number(x)).unwrap();
        rep.data_sets[0].cells[r] = vec![Cell::number(y0), Cell::number(y1)];
    }
    rep.row_titles[5] = String::from("Unique Rep");
    rep.data_sets[0].cells[5] = vec![Cell::number(5.0), Cell::number(5.2)];
    rep.row_titles[6] = String::from("Other Rep");
    rep.data_sets[0].cells[6] = vec![Cell::number(7.0), Cell::number(7.2)];
    let rep_ds = DataSheet::new("rep-lin", "Rep", TableArchetype::Xy(rep)).unwrap();
    let rep_res = exec_lin(
        &rep_ds,
        LinearRegressionSpec { interpolate_unknowns: true, replicate_fit_mode: ReplicateFitMode::RowMeansOnly, ..Default::default() },
    );
    let rep_tab = find_tab(&rep_res, "linear_interpolated");
    assert_eq!(rep_tab.rows[0][0], ResultCell::Text(String::from("Unique Rep")));
    assert_eq!(rep_tab.rows[1][0], ResultCell::Text(String::from("Other Rep")));
    assert!(rep_tab.row_labels[0].contains("Unique Rep, mean of 2"));

    let mut nl_rep = nl_fast("straight_line");
    nl_rep.interpolate_unknowns = true;
    nl_rep.replicate_fit_mode = ReplicateFitMode::RowMeansOnly;
    let nl_res = exec_nl(&rep_ds, nl_rep);
    let nl_mean = find_tab(&nl_res, "nonlinear_interpolated_mean_x");
    assert_eq!(nl_mean.rows[0][0], ResultCell::Text(String::from("Unique Rep")));
    let nl_reps = find_tab(&nl_res, "nonlinear_interpolated_replicates");
    assert_eq!(nl_reps.rows[0][0], ResultCell::Text(String::from("Unique Rep")), "same-row replicates must not be treated as duplicate titles");
    assert_eq!(nl_reps.rows[1][0], ResultCell::Text(String::from("Unique Rep")));
    assert!(nl_reps.row_labels[0].contains("replicate 1") && nl_reps.row_labels[1].contains("replicate 2"));
    let follow_on = nl_res.analyzable_data.as_ref().expect("follow-on interpolated sheet");
    let TableArchetype::Xy(fx) = &follow_on.archetype else { panic!("expected XY follow-on") };
    assert!(fx.row_titles[0].contains("Unique Rep"), "analyzable_data must carry row title: {:?}", fx.row_titles);
}
