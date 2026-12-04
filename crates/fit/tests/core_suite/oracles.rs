//! Primary-literature and R 4.5.2 D1 reference oracles for special functions, diagnostics, RK45 ODE, and solver fits.
//!
//! References: Akaike (1974); Hurvich & Tsai (1989); Shapiro & Wilk (1965); Royston (1992); Motulsky & Brown (2006); Moré (1978).

use crate::common::{
    assert_ci_cell, cell_num, cfg_rules, dsl_compile, exec_lin, exec_nl, exec_nl_res, find_tab, fit_default, fit_with, mean_sd_n, nl_fast, param_val,
    rule_const, rule_local, rule_local_bounds, rule_shared, series_from_pts, series_xy, tab_row, unwrap_finite_ci, xy_pts, xy_sheet_single,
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
use curvebook_testkit::{assert_approx_eq, assert_close};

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
    let n5_skew = [0.1, 0.2, 0.3, 0.4, 10.0, f64::NAN];
    let res_n5 = lilliefors_ks_test(&n5_skew).unwrap();
    assert_approx_eq(res_n5.statistic, 0.460_078_328_775_022, 0.0, 1e-12, "n5_skew D_n");
    assert!(res_n5.p_value < 0.01 && !res_n5.passed, "n5_skew should fail normality: p={}", res_n5.p_value);

    let normal_15 = [-1.42, -1.05, -0.78, -0.45, -0.22, -0.08, 0.05, 0.19, 0.34, 0.51, 0.68, 0.92, 1.15, 1.38, 1.74, f64::NAN];
    let res_norm = lilliefors_ks_test(&normal_15).unwrap();
    assert_approx_eq(res_norm.statistic, 0.060_841_228_659_583, 0.0, 1e-12, "normal_15 D_n");
    assert!(res_norm.p_value > 0.20 && res_norm.passed, "normal_15 should pass normality: p={}", res_norm.p_value);

    let skewed_12 = [0.1, 0.2, 0.25, 0.3, 0.4, 0.55, 0.8, 1.2, 2.1, 3.5, 6.0, 12.5, f64::NAN];
    let res_skew = lilliefors_ks_test(&skewed_12).unwrap();
    assert_approx_eq(res_skew.statistic, 0.287_612_984_496_296, 0.0, 1e-12, "skewed_12 D_n");
    assert_approx_eq(res_skew.p_value, 0.007_640_443_352_833, 0.0, 0.15, "skewed_12 p_value");
    assert!(!res_skew.passed, "skewed_12 should fail normality: p={}", res_skew.p_value);

    let exp_100: Vec<f64> = (0..100).map(|i| -(1.0 - (i as f64 + 0.5) / 100.0).ln()).collect();
    let res_100 = lilliefors_ks_test(&exp_100).unwrap();
    assert_approx_eq(res_100.statistic, 0.156_972_565_028_624, 0.0, 1e-12, "exp_100 D_n");
    assert!(res_100.p_value < 0.01 && !res_100.passed, "exp_100 should fail normality: p={}", res_100.p_value);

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
        let exp = if z < -700.0 { -1.0 / z } else { (z.exp() - 1.0) / z };
        assert_approx_eq(ev(&m_1f1, 1.0, 2.0, z), exp, 1e-15, 1e-13, &format!("1F1(1,2,{z})"));
    }
    for z in [-1_000.0_f64, -50.0, -2.0, 3.0, 25.0] {
        let exp = if z < -700.0 { 2.0 * (-1.0 - z) / (z * z) } else { 2.0 * (z.exp() - 1.0 - z) / (z * z) };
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

fn assert_interp_rows(tab: &ResultTab, oracles: &[(f64, f64, f64, f64, f64, f64)]) {
    for (idx, &(y_in, xhat, ci_lo, ci_hi, pi_lo, pi_hi)) in oracles.iter().enumerate() {
        let lbl = &tab.row_labels[idx];
        assert_close(cell_num(&tab.rows[idx][0]), y_in, 1e-12, &format!("{lbl} Y"));
        assert_close(cell_num(&tab.rows[idx][1]), xhat, 1e-5, &format!("{lbl} Xhat"));
        assert_ci_cell(&tab.rows[idx][2], (ci_lo, ci_hi), 5e-5, 0.0, &format!("{lbl} CI"));
        assert_ci_cell(&tab.rows[idx][3], (pi_lo, pi_hi), 5e-5, 0.0, &format!("{lbl} PI"));
    }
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

fn assert_ci_opt_bound(cell: &ResultCell, exp_lo: Option<f64>, exp_hi: Option<f64>, tol: f64, lbl: &str) {
    let ResultCell::ConfidenceInterval { lower, upper } = cell else { panic!("{lbl}: expected ConfidenceInterval cell, got {cell:?}") };
    for (side, bound, exp) in [("lo", lower, exp_lo), ("hi", upper, exp_hi)] {
        match (bound, exp) {
            (CiBound::Finite(a), Some(e)) => assert_close(*a, e, tol, &format!("{lbl} {side}")),
            (CiBound::Open, None) => {}
            other => panic!("{lbl} {side} mismatch: {other:?}"),
        }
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

    // R 4.5.2 stats::nls oracle on the 23 clean observations (df = 19, rss = 2.867595511063387).
    for (name, est, se) in [
        ("Bottom", 9.994858702847651, 0.1657578090127751),
        ("Top", 100.00240465552876, 0.19573189791489126),
        ("LogEC50", -6.200340516786204, 0.004156538193438742),
        ("HillSlope", 1.099264683470414, 0.009996435533883631),
    ] {
        let row = tab_row(&result, "nonlinear_parameters", name);
        assert_close(cell_num(&row[0]), est, 1e-6, &format!("{name} estimate"));
        assert_close(cell_num(&row[1]), se, 1e-5, &format!("{name} SE"));
    }
    for (label, expected, tol) in [
        ("Degrees of Freedom", 19.0, 1e-12),
        ("Sum of Squares (RSS)", 2.867595511063387, 1e-6),
        ("Sy.x", 0.3884920585155531, 1e-6),
        ("ROUT outliers excluded", 1.0, 1e-12),
    ] {
        assert_close(cell_num(&tab_row(&result, "nonlinear_gof", label)[0]), expected, tol, label);
    }

    // Verify dual Interpolated Mean X and Interpolated Replicates tabs against R 4.5.2 delta-method oracle.
    let mean_tab = find_tab(&result, "nonlinear_interpolated_mean_x");
    assert_eq!((mean_tab.title.as_str(), mean_tab.kind), ("Interpolated Mean X", ResultTabKind::InterpolatedUnknowns));
    assert_eq!(mean_tab.row_labels, vec!["A (row 9, mean of 3)", "A (row 10, mean of 2)"]);
    assert_interp_rows(
        mean_tab,
        &[
            (52.0, -6.253067166353842, -6.259606340762511, -6.246558635172907, -6.26362976079739, -6.242546775035985),
            (38.0, -6.514342021766931, -6.522568014487132, -6.506200636138463, -6.528791564851771, -6.500109651616661),
        ],
    );

    let rep_tab = find_tab(&result, "nonlinear_interpolated_replicates");
    assert_eq!((rep_tab.title.as_str(), rep_tab.kind), ("Interpolated Replicates", ResultTabKind::InterpolatedUnknowns));
    assert_eq!(
        rep_tab.row_labels,
        vec!["A (row 9, replicate 1)", "A (row 9, replicate 2)", "A (row 9, replicate 3)", "A (row 10, replicate 1)", "A (row 10, replicate 3)"]
    );
    assert_interp_rows(
        rep_tab,
        &[
            (48.0, -6.324224306514777, -6.331055975277963, -6.317442590811065, -6.340430209045572, -6.308152623875469),
            (52.0, -6.253067166353842, -6.259606340751737, -6.246558635177032, -6.268856684676575, -6.237342978599185),
            (56.0, -6.182756072734561, -6.189160208141549, -6.176362469371354, -6.198409407519609, -6.167101780228206),
            (35.0, -6.577774738234313, -6.586607513935807, -6.569030262722512, -6.597843704024396, -6.558150184096406),
            (41.0, -6.454543167982867, -6.462252159023127, -6.446911428003172, -6.472252020617931, -6.437108306983839),
        ],
    );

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

    type EdgeRow<'a> = (usize, &'a str, f64, f64, (Option<f64>, Option<f64>), (Option<f64>, Option<f64>), Option<(usize, &'a str)>);
    let edge_oracles: &[EdgeRow<'_>] = &[
        (0, "y=99.20", -4.339_099_565_047, 5e-5, (Some(-4.482_046_856_425), Some(-4.084_167_824_457)), (Some(-4.634_604_462_587), None), None),
        (1, "y=99.65", -4.012_029_004_208, 1e-4, (Some(-4.294_086_736_996), None), (Some(-4.511_221_542_098), None), None),
        (
            2,
            "y=99.90",
            -3.522_673_462_472,
            5e-4,
            (Some(-4.133_825_384_196), None),
            (Some(-4.422_293_522_654), None),
            Some((11, "Extrapolated above")),
        ),
        (3, "y=10.30", -8.445_753_413_592, 1e-4, (None, Some(-8.164_160_662_917)), (None, Some(-7.910_580_359_981)), None),
        (
            4,
            "y=10.05",
            -9.122_781_169_738,
            5e-4,
            (None, Some(-8.358_646_195_336)),
            (None, Some(-8.005_515_653_211)),
            Some((13, "Extrapolated below")),
        ),
    ];
    for &(r, lbl, xhat, xtol, (c_lo, c_hi), (p_lo, p_hi), footnote) in edge_oracles {
        assert_close(cell_num(&tab.rows[r][1]), xhat, xtol, &format!("{lbl} x_hat"));
        assert_ci_opt_bound(&tab.rows[r][2], c_lo, c_hi, 5e-4, &format!("{lbl} CI"));
        assert_ci_opt_bound(&tab.rows[r][3], p_lo, p_hi, 5e-4, &format!("{lbl} PI"));
        if let Some((r1, needle)) = footnote {
            assert!(has_footnote_for(r1, needle), "expected {needle} footnote, got {:?}", tab.footnotes);
        }
    }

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
    assert_close(cell_num(&itab.rows[0][1]), -7.101_152_635_291, 5e-5, "inhibitor y=55 x_hat");
    assert_ci_cell(&itab.rows[0][2], (-7.116_464_093_482, -7.085_836_329_347), 1e-4, 0.0, "inhibitor y=55 CI");
    assert_ci_cell(&itab.rows[0][3], (-7.126_587_381_108, -7.075_712_490_529), 1e-4, 0.0, "inhibitor y=55 PI");
    assert_close(cell_num(&itab.rows[1][1]), -8.872_878_166_856, 2e-4, "inhibitor y=97.5 x_hat");
    assert_ci_opt_bound(&itab.rows[1][2], None, Some(-8.619_654_796_886), 5e-4, "inhibitor y=97.5 CI");
    assert_ci_opt_bound(&itab.rows[1][3], None, Some(-8.424_767_902_800), 5e-4, "inhibitor y=97.5 PI");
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
    assert!(rec_res.checklist.iter().any(|i| i.assumption == "Parameter identifiability" && i.status == ChecklistStatus::Pass));
    let extrap_warn = rec_res
        .checklist
        .iter()
        .find(|i| i.assumption == "LogEC50 outside observed X range (B)" && i.status == ChecklistStatus::Warn)
        .expect("expected LogEC50 outside observed X range (B) Warn checklist item");
    assert!(extrap_warn.remediation.is_none());

    // R 4.5.2 pooled stats::nls oracle (df = 5, rss = 0.4929092239189585).
    assert_close(cell_num(&tab_row(&rec_res, "nonlinear_gof", "Degrees of Freedom")[0]), 5.0, 1e-12, "pooled df");
    assert_close(cell_num(&tab_row(&rec_res, "nonlinear_gof", "Sum of Squares (RSS)")[0]), 0.4929092239189585, 1e-6, "pooled RSS");
    for (row_lbl, est, se) in [
        ("Top", 99.77111824194645, 0.26241943098077725),
        ("HillSlope", 1.009530731975136, 0.010931735463543379),
        ("LogEC50 [A]", -6.462008648887402, 0.006280679075401399),
        ("LogEC50 [B]", -6.036237822355189, 0.026404474352218665),
    ] {
        let row = tab_row(&rec_res, "nonlinear_parameters", row_lbl);
        assert_close(cell_num(&row[0]), est, 1e-5, &format!("{row_lbl} estimate"));
        assert_close(cell_num(&row[1]), se, 5e-5, &format!("{row_lbl} SE"));
    }
}

#[test]
fn r13_1_domain_restricted_ols_and_deming_r_oracle() {
    let xr = [2.0, 6.0, 10.0, 11.5, 13.0, 14.5, 16.0, 20.0, 24.0];
    let yr = [85.0, 42.0, 23.2, 26.5, 29.1, 32.8, 35.4, -12.0, -45.0];
    let points = xy_pts(&xr, &yr);

    // Direct OLS domain-restricted oracle matching R 4.5.2 stats::lm on x in [10, 16].
    let ols =
        simple_linear_regression(&points, &SimpleLinearOptions { x_range_filter: Some((Some(10.0), Some(16.0))), ..SimpleLinearOptions::default() })
            .unwrap();
    assert_eq!((ols.n, ols.n_excluded_by_range, ols.df_residual), (5, 4, 3));
    for (actual, expected, tol, lbl) in [
        (ols.slope, 2.046666666666666, 1e-12, "OLS slope"),
        (ols.se_slope, 0.06097965659560974, 1e-12, "OLS SE(slope)"),
        (ols.ci_slope.0, 1.852602183836498, 1e-10, "OLS CI(slope) lo"),
        (ols.ci_slope.1, 2.240731149496833, 1e-10, "OLS CI(slope) hi"),
        (ols.intercept, 2.793333333333345, 1e-11, "OLS intercept"),
        (ols.se_intercept, 0.803220370112062, 1e-11, "OLS SE(intercept)"),
        (ols.ci_intercept.0, 0.2371276341416011, 1e-9, "OLS CI(intercept) lo"),
        (ols.ci_intercept.1, 5.34953903252509, 1e-9, "OLS CI(intercept) hi"),
        (ols.r_squared, 0.9973439153439153, 1e-12, "OLS R2"),
        (ols.sy_x, 0.2892519086655542, 1e-12, "OLS Sy.x"),
        (ols.f_stat, 1126.482071713155, 1e-9, "OLS F"),
        (ols.p_value, 5.814309492494304e-05, 1e-10, "OLS p-value"),
        (ols.bands.first().unwrap().x, 10.0, 1e-12, "OLS band x_min"),
        (ols.bands.last().unwrap().x, 16.0, 1e-12, "OLS band x_max"),
    ] {
        assert_close(actual, expected, tol, lbl);
    }

    let in_range: Vec<DataPoint> = points.iter().filter(|p| (10.0..=16.0).contains(&p.x0())).cloned().collect();
    let dem = deming_regression(&in_range, &DemingOptions::default()).unwrap();
    assert_eq!((dem.n, dem.df), (5, 3));
    for (actual, expected, tol, lbl) in [
        (dem.slope, 2.05106863928226, 1e-12, "Deming slope"),
        (dem.se_slope, 0.05691497183347908, 1e-12, "Deming jackknife SE(slope)"),
        (dem.intercept, 2.73610768933062, 1e-11, "Deming intercept"),
        (dem.se_intercept, 0.6722665887968624, 1e-11, "Deming jackknife SE(intercept)"),
    ] {
        assert_close(actual, expected, tol, lbl);
    }

    // Verify ResultSheet OLS and orthogonal Deming (lambda = 1.0) via execute_analysis with x_range_filter.
    let sheet = xy_sheet_single("restricted", "Domain Restricted", "A", &xr, &yr);
    for (deming_model_ii, exp_slope, exp_int, lbl) in
        [(false, 2.046666666666666, 2.793333333333345, "OLS"), (true, 2.05106863928226, 2.73610768933062, "Deming")]
    {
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
    let oracles: &[(&[f64], f64, f64, &str)] = &[
        (&[1.0, 2.0, 3.0], 1.0, 1.0, "n=3 [1,2,3]"),
        (&[1.0, 1.0, 2.0], 0.75, 0.0, "n=3 [1,1,2]"),
        (&[1.0, 1.5, 10.0], 0.791_530_944_625_407_1, 0.094_436_484_202_600_3, "n=3 [1,1.5,10]"),
        (&[1.0, 2.0, 3.0, 4.0], 0.992_912_006_800_619_5, 0.971_877_057_620_898_6, "n=4 [1..4]"),
        (&[1.0, 2.0, 3.0, 10.0], 0.806_885_664_567_700_2, 0.115_152_981_754_536_6, "n=4 [1,2,3,10]"),
        (&[1.0, 1.0, 1.0, 10.0], 0.629_776_264_913_707_5, 0.001_240_725_931_977_3, "n=4 [1,1,1,10]"),
        (&[2.3, 2.9, 3.1, 3.8], 0.986_879_654_506_802_3, 0.940_991_197_620_188_6, "n=4 [2.3..3.8]"),
        (&[1.0, 2.0, 3.0, 4.0, 5.0], 0.986_762_155_447_719_4, 0.967_173_935_968_039_8, "n=5 [1..5]"),
        (&[1.0, 2.0, 3.0, 4.0, 20.0], 0.687_579_225_298_494, 0.007_068_598_540_515_0, "n=5 [1..4,20]"),
        (&[1.2, 2.5, 2.7, 3.1, 4.9], 0.951_279_243_274_782_6, 0.746_324_237_460_133_3, "n=5 [1.2..4.9]"),
        (&[1.0, 2.0, 3.0, 4.0, 5.0, 15.0], 0.758_802_835_602_816_8, 0.024_258_247_776_970_1, "n=6 [1..5,15]"),
    ];
    for &(sample, exp_w, exp_p, label) in oracles {
        let res = shapiro_wilk_test(sample).unwrap();
        assert_approx_eq(res.statistic, exp_w, 1e-11, 1e-11, &format!("{label} W"));
        assert_approx_eq(res.p_value, exp_p, 1e-9, 1e-9, &format!("{label} p"));
        assert_eq!(res.passed, res.p_value >= 0.05);

        let affine: Vec<f64> = sample.iter().rev().map(|&v| 1.0e6 + 1.0e-3 * v).collect();
        let res_aff = shapiro_wilk_test(&affine).unwrap();
        assert_approx_eq(res_aff.statistic, exp_w, 1e-6, 1e-6, &format!("{label} affine W"));
        if exp_p > 1e-6 {
            assert_approx_eq(res_aff.p_value, exp_p, 1e-4, 1e-4, &format!("{label} affine p"));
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
    const UNCLAMPED_RETRY_ORACLES: [(f64, f64); 2] = [(5.0, 0.018_452_089_523_984_222), (6.0, 0.015_317_469_879_887_394)];
    for (lam, expected_h_retry) in UNCLAMPED_RETRY_ORACLES {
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
        assert_approx_eq(h_retry, expected_h_retry, 0.0, 1e-10, &format!("RK45 retry step lam={lam}"));
    }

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

    // Independent R `stats::quantile(..., type=7)` & `stats::pt` references
    // (`crates/fit/tests/reference/fit_edge_and_core_oracles.R` §2, no self-oracle on `out20.rsdr`).
    assert_approx_eq(out20.rsdr, 0.111_111_111_111_111, 1e-12, 1e-12, "ROUT20 rsdr");
    assert_approx_eq(out20.audit[18].p_value, 1.085_563_546_206_94e-20, 1e-30, 1e-10, "p rank 1");
    assert_approx_eq(out20.audit[14].p_value, 3.170_029_801_935_842e-18, 1e-28, 1e-10, "p rank 2");
    assert_approx_eq(out20.audit[11].p_value, 0.037_195_186_351_161, 1e-12, 1e-10, "p rank 3");
    assert_approx_eq(out20.audit[14].q_value, 3.170_029_801_935_842e-17, 1e-27, 1e-10, "q rank 2");
    assert_approx_eq(out20.audit[11].q_value, 0.247_967_909_007_737, 1e-12, 1e-10, "q rank 3");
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
    // references (`crates/fit/tests/reference/fit_edge_and_core_oracles.R` §2).
    const EXP_AICC_2: f64 = 55.085_919_612_105;
    const EXP_BIC_2: f64 = 53.976_804_083_807;
    const EXP_AICC_3: f64 = 59.346_884_878_018;
    const EXP_DELTA_AICC: f64 = 4.260_965_265_913;
    assert_approx_eq(fit2.aic_c.unwrap(), EXP_AICC_2, 1e-6, 1e-7, "Poisson AICc");
    assert_approx_eq(fit2.bic.unwrap(), EXP_BIC_2, 1e-6, 1e-7, "Poisson BIC");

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
    assert_approx_eq(fit3.aic_c.unwrap(), EXP_AICC_3, 1e-5, 1e-6, "fit3 Poisson AICc");
    assert_approx_eq(a.aicc_a, EXP_AICC_2, 1e-6, 1e-7, "compare AICc A");
    assert_approx_eq(a.aicc_b, EXP_AICC_3, 1e-5, 1e-6, "compare AICc B");
    assert_approx_eq(a.delta_aicc, EXP_DELTA_AICC, 1e-5, 1e-5, "delta AICc");
    assert_eq!(a.preferred_index, 0);

    let ds_plat = [series_xy(0, "CountsPlateau", &xs, &[120.0, 94.0, 75.0, 61.0, 50.0, 42.0, 36.0, 29.0, 25.0, 23.0])];
    let fit2_p = fit_with(&exp2, &ds_plat, &pois_cfg);
    let (_fit3_p, lrt_cmp) = compare_models(&fit2_p, decay3.as_ref(), &ds_plat, &hooks, &pois_cfg, &lrt_spec).unwrap();
    let ModelComparisonOutcome::LikelihoodRatioTest(lrt) = lrt_cmp else { panic!("expected LRT") };
    assert_eq!(lrt.df_diff, 1);
    assert_approx_eq(lrt.lr_statistic, 7.782_974_827_949, 1e-5, 1e-5, "Deviance LRT");
    assert_approx_eq(lrt.p_value, 5.274_087_881_163e-3, 1e-6, 1e-5, "Deviance LRT p");
    assert!(lrt.preferred_complex_model);
}

#[test]
fn r46_3_replicates_lack_of_fit_weighted_and_presummarized_oracles() {
    let line = get_builtin_model("straight_line").unwrap();
    let rep_xs = [1.0, 1.0, 1.0, 2.0, 2.0, 2.0, 4.0, 4.0, 4.0, 8.0, 8.0, 8.0];
    let cfg_wls =
        SolverConfig { weighting: WeightingScheme::RelativeSquare, compute_lack_of_fit: true, compute_profile_ci: false, ..Default::default() };

    let fit_c = fit_with(
        line.as_ref(),
        &[series_xy(0, "WlsCurved", &rep_xs, &[126.5, 127.0, 127.5, 203.0, 204.0, 205.0, 506.0, 508.0, 510.0, 1710.0, 1716.0, 1722.0])],
        &cfg_wls,
    );
    let lof_c = fit_c.lack_of_fit.unwrap();
    assert_eq!((lof_c.df_pure_error, lof_c.df_lack_of_fit), (8, 2));
    assert_approx_eq(lof_c.ss_pure_error, 0.000_134_510_441, 1e-8, 1e-6, "curved ss_pe_w");
    assert_approx_eq(lof_c.ss_lack_of_fit, 0.610_531_757_608, 1e-8, 1e-6, "curved ss_lof_w");
    assert_approx_eq(lof_c.ss_pure_error + lof_c.ss_lack_of_fit, fit_c.weighted_ss, 1e-10, 1e-10, "curved partition");
    assert_approx_eq(lof_c.f_stat, 18_155.668_852, 1e-2, 1e-5, "curved F");
    assert!(lof_c.significant_lack_of_fit && lof_c.p_value < 1e-12);

    let fit_l = fit_with(
        line.as_ref(),
        &[series_xy(0, "WlsLinear", &rep_xs, &[14.5, 15.0, 15.5, 24.0, 25.0, 26.0, 43.0, 45.0, 47.0, 81.0, 85.0, 89.0])],
        &cfg_wls,
    );
    let lof_l = fit_l.lack_of_fit.unwrap();
    assert_approx_eq(lof_l.ss_pure_error, 0.013_810_289_595, 1e-9, 1e-6, "lin ss_pe_w");
    assert_approx_eq(lof_l.ss_lack_of_fit, 8.549_263_765_673e-9, 1e-11, 1e-4, "lin ss_lof_w");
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
    assert_eq!(lin_tab.column_headers, vec!["Input", "Interpolated", "Mean-Response CI", "Calibration / Prediction Interval"]);
    let (l_cl, l_ch) = unwrap_ci_cell(&lin_tab.rows[0][2], "lin CI");
    let (l_pl, l_ph) = unwrap_ci_cell(&lin_tab.rows[0][3], "lin PI");
    for (got, exp, lbl) in [
        (l_cl, 4.362_750_432_716_67, "lin CI lo"),
        (l_ch, 4.637_249_567_283_33, "lin CI hi"),
        (l_pl, 4.088_251_298_150_02, "lin PI lo"),
        (l_ph, 4.911_748_701_849_98, "lin PI hi"),
    ] {
        assert_approx_eq(got, exp, 1e-10, 1e-10, lbl);
    }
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
        assert!(fit.parameters.iter().all(|p| p.se.is_finite()));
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

    // Independent R oracle: `lm(y ~ poly(x, d, raw = TRUE))` + `confint(...)` at 95% confidence.
    const R_RSS_DEG2: f64 = 0.021_870_757_575_757_58;
    const R_R2_DEG2: f64 = 0.995_406_509_304_037_3;
    const R_RSS_DEG3: f64 = 0.021_409_207_459_207_46;
    const R_R2_DEG3: f64 = 0.995_503_448_158_168_5;

    for (deg, r_rss, r_r2) in [(2_usize, R_RSS_DEG2, R_R2_DEG2), (3_usize, R_RSS_DEG3, R_R2_DEG3)] {
        let model = get_builtin_model(&format!("polynomial_{deg}")).unwrap();
        let mut ref_yhat: Option<Vec<f64>> = None;
        for &offset in &offsets {
            let xs: Vec<f64> = t.iter().map(|&ti| ti + offset).collect();
            let fit = fit_default(model.as_ref(), &[series_xy(0, "Trend", &xs, &ys)]);
            assert_eq!(fit.status, FitStatus::Converged, "deg={deg} offset={offset}");
            assert!(!fit.covariance.ambiguous, "deg={deg} offset={offset} should not trigger ambiguous");
            assert_eq!(fit.covariance.numerical_rank, deg + 1);
            assert_approx_eq(fit.rss, r_rss, 1e-11, 1e-9, &format!("deg={deg} offset={offset} RSS"));
            assert_approx_eq(fit.r_squared, r_r2, 1e-11, 1e-9, &format!("deg={deg} offset={offset} R2"));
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
                // R `confint(lm(y ~ poly(1990 + t, 2, raw = TRUE)))`
                let r_exp = [
                    ("B0", -118_133.908_052_435_3, -141_016.008_719_659_5, -95_251.807_385_211_1),
                    ("B1", 118.235_610_821_138_2, 95.290_404_806_207_3, 141.180_816_836_069_0),
                    ("B2", -0.029_583_333_333_333_3, -0.035_335_459_720_234_6, -0.023_831_206_946_432_1),
                ];
                for (name, est, lo, hi) in r_exp {
                    let p = fit.parameters.iter().find(|p| p.name == name).unwrap();
                    let (g_lo, g_hi) = unwrap_finite_ci((p.ci_lower, p.ci_upper), name);
                    assert_approx_eq(p.estimate, est, 1e-4, 1e-6, &format!("1990 deg2 {name} est"));
                    assert_approx_eq(g_lo, lo, 1e-4, 1e-6, &format!("1990 deg2 {name} lo"));
                    assert_approx_eq(g_hi, hi, 1e-4, 1e-6, &format!("1990 deg2 {name} hi"));
                }
            }
            if offset == 0.0 && deg == 3 {
                let b3 = fit.parameters.iter().find(|p| p.name == "B3").unwrap();
                let (lo, hi) = unwrap_finite_ci((b3.ci_lower, b3.ci_upper), "B3");
                assert_approx_eq(b3.estimate, -0.000_386_557_886_557_887, 1e-9, 1e-8, "deg3 B3 est");
                assert_approx_eq(lo, -0.003_016_512_069_949, 1e-9, 1e-8, "deg3 B3 lo");
                assert_approx_eq(hi, 0.002_243_396_296_833, 1e-9, 1e-8, "deg3 B3 hi");
            }
        }
    }

    // Higher-order polynomial_4..6 also stay invariant on large offsets.
    for deg in 4..=6 {
        let model = get_builtin_model(&format!("polynomial_{deg}")).unwrap();
        let xs0: Vec<f64> = t.iter().copied().collect();
        let xs1: Vec<f64> = t.iter().map(|&ti| ti + 1e6).collect();
        let fit0 = fit_default(model.as_ref(), &[series_xy(0, "Base", &xs0, &ys)]);
        let fit1 = fit_default(model.as_ref(), &[series_xy(0, "Shift", &xs1, &ys)]);
        assert_eq!(fit1.status, FitStatus::Converged);
        assert_approx_eq(fit1.rss, fit0.rss, 1e-9, 1e-9, &format!("deg={deg} 1e6 RSS"));
    }

    // Degenerate rank-deficient design (only 2 distinct X points for degree 2) must still flag Ambiguous
    // and populate a centered_poly_2 remediation hint in diagnostics.
    let deg_sheet = xy_sheet_single("rank-def", "RankDef", "Y", &[1990.0, 1990.0, 1991.0, 1991.0], &[1.0, 1.1, 2.0, 2.2]);
    let deg_res = exec_nl(&deg_sheet, nl_fast("polynomial_2"));
    assert!(deg_res.checklist.iter().any(|item| item.explanation.contains("centered_poly_2")));
}
