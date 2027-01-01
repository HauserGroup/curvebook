//! Independent D1 numerical oracles and invariant tests for Bates & Watts relative curvature
//! measures (`c^iota`, `c^theta`) and relative-offset orthogonality (`R44.1`).
//!
//! Reference generators:
//! - `crates/fit/tests/reference/bates_watts_curvature.py` (`mpmath 1.4.1`, `numpy 2.5.5`,
//!   `scipy 1.18.1`): first-principles Bates & Watts (1980, Eqs. 2.13–2.14) geometric directional
//!   spherical integral over `S^{p-1}` via `mpmath.diff(..., n=2)` at 80 and 100 digits (`< 1e-12`),
//!   without using Eq. 7.21 trace formulas.
//! - `crates/fit/tests/reference/bates_watts_curvature.R` (pinned R 4.6.1 `stats::nls` +
//!   `MASS::rms.curv`): independent tool oracle (`bates_watts_curvature_r_mass.json`).
//!
//! References:
//! - Bates, D. M. & Watts, D. G. (1980). Relative curvature measures of nonlinearity.
//!   *Journal of the Royal Statistical Society, Series B* 42(1), 1–25.
//! - Bates, D. M. & Watts, D. G. (1988). *Nonlinear Regression Analysis and Its Applications*,
//!   Ch. 2 (§2.2.3), Ch. 7 (§§7.2–7.3), and Appendices A1.3 (Puromycin) and A1.4 (BOD). Wiley.

use curvebook_doc::{
    ChecklistStatus, ConfidenceLevel, ConvergenceStrictness, FitMethod, NonlinearFitSpec, ResultSheet, ResultStatus, WeightingScheme,
};
use curvebook_fit::{
    BatesWattsCurvature, FitStatus, ParametricModel, SolverConfig, compute_bates_watts_curvature, compute_relative_offset_orthogonality,
    get_builtin_model,
};
use curvebook_math::linalg::DenseMatrix;
use curvebook_testkit::assert_approx_eq;
use curvebook_testkit::oracle::{ActualValue, CaseFile};

use crate::common::{dsl_compile, exec_nl, find_param, find_tab, fit_with, nl_fast, rule_shared, series_xy, xy_sheet_single};

fn load_oracles() -> CaseFile {
    CaseFile::from_json_str("crates/fit/tests/oracles/bates_watts_curvature.json", include_str!("../oracles/bates_watts_curvature.json"))
        .expect("valid bates_watts_curvature.json")
}

fn load_r_mass_oracles() -> CaseFile {
    CaseFile::from_json_str(
        "crates/fit/tests/oracles/bates_watts_curvature_r_mass.json",
        include_str!("../oracles/bates_watts_curvature_r_mass.json"),
    )
    .expect("valid bates_watts_curvature_r_mass.json")
}

fn curvature_cfg(weighting: WeightingScheme) -> SolverConfig {
    SolverConfig {
        method: FitMethod::LeastSquares,
        weighting,
        convergence_strictness: ConvergenceStrictness::Strict,
        compute_hougaard: true,
        compute_profile_ci: false,
        compute_bands: false,
        compute_runs_test: false,
        ..SolverConfig::default()
    }
}

fn resolve_case_model(spec: &str) -> Box<dyn ParametricModel> {
    if let Some(expr) = spec.strip_prefix("dsl:") {
        Box::new(dsl_compile(expr))
    } else {
        get_builtin_model(spec).unwrap_or_else(|| panic!("unknown model {spec}"))
    }
}

fn parse_weighting(raw: &str) -> WeightingScheme {
    match raw {
        "None" => WeightingScheme::None,
        "RelativeSquare" => WeightingScheme::RelativeSquare,
        other => panic!("unsupported oracle weighting {other}"),
    }
}

fn scalar_val(rs: &ResultSheet, key: &str) -> Option<f64> {
    rs.scalars.iter().find(|s| s.key == key).map(|s| s.value)
}

fn curvature_warnings(rs: &ResultSheet) -> Vec<&curvebook_doc::ChecklistItem> {
    rs.checklist
        .iter()
        .filter(|item| {
            item.status == ChecklistStatus::Warn
                && (item.assumption.to_ascii_lowercase().contains("curvature")
                    || item.assumption.to_ascii_lowercase().contains("bates")
                    || item.explanation.to_ascii_lowercase().contains("curvature"))
        })
        .collect()
}

#[test]
fn bates_watts_curvature_matches_independent_mpmath_and_r_mass_oracles() {
    let oracles = load_oracles();
    let r_oracles = load_r_mass_oracles();
    let case_ids =
        ["bw_puromycin_treated", "bw_bod_association", "bw_4pl_linear_ec50", "bw_4pl_log_ec50", "bw_one_phase_decay_wls", "bw_planar_nonlinear_dsl"];
    for case_id in case_ids {
        let case = oracles.case(case_id).unwrap();
        let model_spec = case.setting_str(&oracles.file, "model").unwrap();
        let weighting = parse_weighting(case.setting_str(&oracles.file, "weighting").unwrap());
        let xs = case.input_f64_vec(&oracles.file, "x").unwrap();
        let ys = case.input_f64_vec(&oracles.file, "y").unwrap();
        let model = resolve_case_model(model_spec);
        let ds = series_xy(0, case_id, &xs, &ys);
        let cfg = curvature_cfg(weighting);

        let fit = fit_with(model.as_ref(), std::slice::from_ref(&ds), &cfg);
        assert_eq!(fit.status, FitStatus::Converged, "{case_id}: expected Converged, got {:?}", fit.status);

        let curv = fit.curvature.as_ref().unwrap_or_else(|| panic!("{case_id}: expected Some(BatesWattsCurvature)"));
        let p = model.param_names().len();
        assert_eq!(curv.df_num, p, "{case_id}: df_num");
        assert_eq!(curv.df_den, xs.len() - p, "{case_id}: df_den");

        let ds_curv = fit.datasets[0].curvature.as_ref().unwrap_or_else(|| panic!("{case_id}: expected dataset curvature"));
        assert_eq!(ds_curv, curv, "{case_id}: dataset curvature should match top-level curvature");

        let ortho = fit.relative_offset_orthogonality.unwrap_or_else(|| panic!("{case_id}: expected Some(relative_offset_orthogonality)"));
        assert!(ortho.is_finite() && ortho < 1e-6, "{case_id}: converged orthogonality should be < 1e-6, got {ortho}");

        let mut actual: Vec<(String, ActualValue)> = Vec::new();
        for name in model.param_names() {
            let param = find_param(&fit, name);
            actual.push((name.clone(), ActualValue::from(param.estimate)));
        }
        actual.push(("intrinsic_rms".to_owned(), ActualValue::from(curv.intrinsic_rms)));
        actual.push(("parameter_effects_rms".to_owned(), ActualValue::from(curv.parameter_effects_rms)));
        actual.push(("intrinsic_scaled".to_owned(), ActualValue::from(curv.intrinsic_scaled)));
        actual.push(("parameter_effects_scaled".to_owned(), ActualValue::from(curv.parameter_effects_scaled)));
        actual.push(("critical_curvature".to_owned(), ActualValue::from(curv.critical_curvature)));

        let refs: Vec<(&str, ActualValue)> = actual.iter().map(|(n, v)| (n.as_str(), v.clone())).collect();
        oracles.assert_case(case_id, &refs);
        if case_id != "bw_planar_nonlinear_dsl" {
            r_oracles.assert_case(case_id, &refs);
        }
    }
}

#[test]
fn bates_watts_intrinsic_is_reparameterization_invariant_while_param_effects_drops_for_log_ec50() {
    let oracles = load_oracles();
    let lin_case = oracles.case("bw_4pl_linear_ec50").unwrap();
    let log_case = oracles.case("bw_4pl_log_ec50").unwrap();

    let x_conc = lin_case.input_f64_vec(&oracles.file, "x").unwrap();
    let x_log = log_case.input_f64_vec(&oracles.file, "x").unwrap();
    let ys = lin_case.input_f64_vec(&oracles.file, "y").unwrap();
    assert_eq!(ys, log_case.input_f64_vec(&oracles.file, "y").unwrap(), "paired 4PL cases must share identical Y");

    let cfg = curvature_cfg(WeightingScheme::None);
    let m_lin = get_builtin_model("agonist_vs_response_4pl").unwrap();
    let m_log = get_builtin_model("log_agonist_vs_response_4pl").unwrap();

    let fit_lin = fit_with(m_lin.as_ref(), &[series_xy(0, "LinEC50", &x_conc, &ys)], &cfg);
    let fit_log = fit_with(m_log.as_ref(), &[series_xy(0, "LogEC50", &x_log, &ys)], &cfg);
    assert_eq!(fit_lin.status, FitStatus::Converged);
    assert_eq!(fit_log.status, FitStatus::Converged);

    let c_lin = fit_lin.curvature.as_ref().expect("linear 4PL curvature");
    let c_log = fit_log.curvature.as_ref().expect("log 4PL curvature");

    // Intrinsic curvature depends only on the expectation surface, not parameter coordinates.
    assert_approx_eq(c_lin.intrinsic_rms, c_log.intrinsic_rms, 1e-6, 1e-5, "4PL intrinsic_rms invariance");
    assert_approx_eq(c_lin.intrinsic_scaled, c_log.intrinsic_scaled, 1e-6, 1e-5, "4PL intrinsic_scaled invariance");

    // Reparameterizing EC50 -> LogEC50 drops parameter-effects curvature across the 0.5 guide (SP6.1).
    assert!(
        c_lin.parameter_effects_scaled > 0.5 && c_log.parameter_effects_scaled < 0.5,
        "expected LogEC50 reparameterization to drop scaled c^theta below 0.5: linear={} log={}",
        c_lin.parameter_effects_scaled,
        c_log.parameter_effects_scaled
    );
    assert!(
        c_log.parameter_effects_rms < 0.8 * c_lin.parameter_effects_rms,
        "expected substantial parameter-effects reduction: linear={} log={}",
        c_lin.parameter_effects_rms,
        c_log.parameter_effects_rms
    );
}

#[test]
fn bates_watts_curvature_is_invariant_under_extreme_1e120_x_and_y_rescaling() {
    // Direct scale-invariance check at 1e-120 and 1e+120 on Bates & Watts Puromycin (Michaelis-Menten):
    // rescaling X by sx and Y by sy rescales Vmax -> sy*Vmax, Km -> sx*Km, sigma -> sy*sigma,
    // leaving dimensionless c^iota and c^theta strictly invariant without overflow or underflow.
    let oracles = load_oracles();
    let case = oracles.case("bw_puromycin_treated").unwrap();
    let xs = case.input_f64_vec(&oracles.file, "x").unwrap();
    let ys = case.input_f64_vec(&oracles.file, "y").unwrap();
    let vmax0 = case.assertion(&oracles.file, "Vmax").unwrap().expected.as_finite_f64().unwrap();
    let km0 = case.assertion(&oracles.file, "Km").unwrap().expected.as_finite_f64().unwrap();
    let n = xs.len();
    let p = 2_usize;
    let df = n - p;
    let rss0: f64 = xs.iter().zip(&ys).map(|(&x, &y)| (y - vmax0 * x / (km0 + x)).powi(2)).sum();
    let sigma0 = (rss0 / (df as f64)).sqrt();
    let sqrt_w = vec![1.0_f64; n];
    let conf95 = ConfidenceLevel::new(0.95).unwrap();

    let eval_scaled = |sx: f64, sy: f64| -> BatesWattsCurvature {
        let xs_s: Vec<f64> = xs.iter().map(|&x| x * sx).collect();
        let vmax = vmax0 * sy;
        let km = km0 * sx;
        let sigma = sigma0 * sy;
        let mut j_mat = DenseMatrix::zeros(n, p).unwrap();
        for (i, &x) in xs_s.iter().enumerate() {
            let d = km + x;
            let _ = j_mat.set(i, 0, x / d);
            let _ = j_mat.set(i, 1, -(vmax / d) * (x / d));
        }
        compute_bates_watts_curvature(&[vmax, km], &sqrt_w, &j_mat, sigma, df, conf95, |th| {
            let (v, k) = (th[0], th[1]);
            let mut out = Vec::with_capacity(n);
            for &x in &xs_s {
                let d = k + x;
                let val = v * (x / d);
                if !val.is_finite() {
                    return None;
                }
                out.push(val);
            }
            Some(out)
        })
        .unwrap_or_else(|| panic!("expected finite curvature at scale (sx={sx:e}, sy={sy:e})"))
    };

    let base = eval_scaled(1.0, 1.0);
    for (sx, sy) in [(1e-120, 1.0), (1e120, 1.0), (1.0, 1e-120), (1.0, 1e120), (1e-120, 1e-120), (1e120, 1e120)] {
        let scaled = eval_scaled(sx, sy);
        assert_approx_eq(scaled.intrinsic_rms, base.intrinsic_rms, 1e-7, 1e-6, &format!("c_iota scale ({sx:e},{sy:e})"));
        assert_approx_eq(scaled.parameter_effects_rms, base.parameter_effects_rms, 1e-7, 1e-6, &format!("c_theta scale ({sx:e},{sy:e})"));
        assert_approx_eq(scaled.intrinsic_scaled, base.intrinsic_scaled, 1e-7, 1e-6, &format!("c_iota_scaled ({sx:e},{sy:e})"));
        assert_approx_eq(scaled.parameter_effects_scaled, base.parameter_effects_scaled, 1e-7, 1e-6, &format!("c_theta_scaled ({sx:e},{sy:e})"));
        assert_approx_eq(scaled.critical_curvature, base.critical_curvature, 1e-12, 1e-12, &format!("crit ({sx:e},{sy:e})"));
    }

    // End-to-end solver check under nanomolar / giga-scale rescaling of X and Y.
    let model = get_builtin_model("michaelis_menten").unwrap();
    let cfg = curvature_cfg(WeightingScheme::None);
    let fit_base = fit_with(model.as_ref(), &[series_xy(0, "Unit", &xs, &ys)], &cfg);
    let c_base = fit_base.curvature.as_ref().expect("unit fit curvature");
    for (sx, sy) in [(1e-9, 1e-9), (1e9, 1e9)] {
        let xs_s: Vec<f64> = xs.iter().map(|&x| x * sx).collect();
        let ys_s: Vec<f64> = ys.iter().map(|&y| y * sy).collect();
        let fit_s = fit_with(model.as_ref(), &[series_xy(0, "Scaled", &xs_s, &ys_s)], &cfg);
        assert_eq!(fit_s.status, FitStatus::Converged);
        let c_s = fit_s.curvature.as_ref().expect("scaled fit curvature");
        assert_approx_eq(c_s.intrinsic_rms, c_base.intrinsic_rms, 1e-5, 1e-4, &format!("e2e c_iota ({sx:e},{sy:e})"));
        assert_approx_eq(c_s.parameter_effects_rms, c_base.parameter_effects_rms, 1e-5, 1e-4, &format!("e2e c_theta ({sx:e},{sy:e})"));
    }
}

#[test]
fn bates_watts_straight_line_has_zero_intrinsic_and_param_effects_curvature() {
    let model = get_builtin_model("straight_line").unwrap();
    let xs = [0.0, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0];
    let ys = [2.1, 3.8, 6.2, 7.9, 10.3, 11.7, 14.2, 15.8];
    let fit = fit_with(model.as_ref(), &[series_xy(0, "Linear", &xs, &ys)], &curvature_cfg(WeightingScheme::None));
    assert_eq!(fit.status, FitStatus::Converged);
    let curv = fit.curvature.as_ref().expect("straight_line curvature");
    assert!(curv.intrinsic_rms <= 1e-12, "linear model c^iota must be 0, got {}", curv.intrinsic_rms);
    assert!(curv.parameter_effects_rms <= 1e-12, "linear model c^theta must be 0, got {}", curv.parameter_effects_rms);
    assert!(curv.intrinsic_scaled <= 1e-12);
    assert!(curv.parameter_effects_scaled <= 1e-12);
}

#[test]
fn bates_watts_curvature_returns_none_for_degenerate_and_unsupported_fits() {
    let mm = get_builtin_model("michaelis_menten").unwrap();
    let xs_ok = [0.02, 0.06, 0.11, 0.22, 0.56, 1.10];
    let ys_ok = [61.5, 102.0, 131.0, 155.5, 196.0, 203.5];

    // 1. df == 0 (n == p = 2) -> both curvature and relative_offset_orthogonality are None.
    let fit_df0 = fit_with(mm.as_ref(), &[series_xy(0, "Df0", &[0.06, 0.56], &[102.0, 196.0])], &curvature_cfg(WeightingScheme::None));
    assert!(fit_df0.curvature.is_none(), "df==0 must yield curvature=None, got {:?}", fit_df0.curvature);
    assert!(
        fit_df0.relative_offset_orthogonality.is_none(),
        "df==0 must yield relative_offset_orthogonality=None, got {:?}",
        fit_df0.relative_offset_orthogonality
    );

    // 2. Exact zero-residual fit (noiseless data) -> curvature=None.
    let ys_exact: Vec<f64> = xs_ok.iter().map(|&x| 200.0 * x / (0.1 + x)).collect();
    let fit_zero = fit_with(mm.as_ref(), &[series_xy(0, "ZeroRes", &xs_ok, &ys_exact)], &curvature_cfg(WeightingScheme::None));
    assert_eq!(fit_zero.status, FitStatus::Converged);
    assert!(fit_zero.curvature.is_none(), "exact zero-residual fit must yield curvature=None, got {:?}", fit_zero.curvature);

    // 3. RobustCauchy -> curvature=None.
    let cfg_robust = SolverConfig { method: FitMethod::RobustCauchy, ..curvature_cfg(WeightingScheme::None) };
    let fit_robust = fit_with(mm.as_ref(), &[series_xy(0, "Robust", &xs_ok, &ys_ok)], &cfg_robust);
    assert!(fit_robust.curvature.is_none(), "RobustCauchy must yield curvature=None, got {:?}", fit_robust.curvature);

    // 4. PoissonDeviance -> curvature=None.
    let exp_growth = get_builtin_model("exponential_growth").unwrap();
    let xs_cnt = [0.0, 1.0, 2.0, 3.0, 4.0, 5.0];
    let ys_cnt = [5.0, 8.0, 12.0, 21.0, 33.0, 55.0];
    let cfg_poisson = SolverConfig { method: FitMethod::PoissonDeviance, ..curvature_cfg(WeightingScheme::None) };
    let fit_poisson = fit_with(exp_growth.as_ref(), &[series_xy(0, "Counts", &xs_cnt, &ys_cnt)], &cfg_poisson);
    assert_eq!(fit_poisson.status, FitStatus::Converged);
    assert!(fit_poisson.curvature.is_none(), "PoissonDeviance must yield curvature=None, got {:?}", fit_poisson.curvature);

    // 5. Rank-deficient / Ambiguous model (A and B perfectly collinear) -> curvature=None.
    let ambig_model = dsl_compile("Y = A + B + C * X");
    let xs_lin = [0.0, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0];
    let ys_lin = [2.1, 3.9, 6.2, 7.8, 10.1, 12.3, 13.9];
    let fit_ambig = fit_with(&ambig_model, &[series_xy(0, "Ambig", &xs_lin, &ys_lin)], &curvature_cfg(WeightingScheme::None));
    assert!(fit_ambig.curvature.is_none(), "rank-deficient/Ambiguous fit must yield curvature=None, got {:?}", fit_ambig.curvature);

    // 5b. k_free > 10 end-to-end global fit (5 datasets sharing K in one_phase_decay: k_free = 1 + 2*5 = 11) -> curvature=None.
    let decay = get_builtin_model("one_phase_decay").unwrap();
    let xs_dec = [0.0, 1.0, 2.0, 3.0, 4.0, 6.0, 8.0, 10.0];
    let noise_dec = [0.8, -0.6, 0.7, -0.5, 0.6, -0.4, 0.5, -0.3];
    let ds_many: Vec<_> = (0..5)
        .map(|d| {
            let y0 = 90.0 + 10.0 * (d as f64);
            let plat = 10.0 + 2.0 * (d as f64);
            let ys: Vec<f64> = xs_dec.iter().zip(noise_dec).map(|(&x, e)| (y0 - plat) * (-0.35_f64 * x).exp() + plat + e).collect();
            series_xy(d, &format!("Curve{d}"), &xs_dec, &ys)
        })
        .collect();
    let cfg_over = SolverConfig { parameter_rules: vec![rule_shared("K")], ..curvature_cfg(WeightingScheme::None) };
    let fit_over = fit_with(decay.as_ref(), &ds_many, &cfg_over);
    assert_eq!(fit_over.status, FitStatus::Converged);
    assert_eq!(fit_over.k_free, 11);
    assert!(fit_over.curvature.is_none(), "k_free > 10 end-to-end fit must yield curvature=None, got {:?}", fit_over.curvature);

    // 6. Direct API degenerate cases: k_free > 10, p == 0, df == 0, NaN/Inf/non-positive sigma_w,
    //    non-finite theta, non-finite J, rank-deficient J, and failing eval_fn -> None.
    let conf95 = ConfidenceLevel::new(0.95).unwrap();
    let n_big = 15_usize;
    let p_over = 11_usize;
    let mut j_big = DenseMatrix::zeros(n_big, p_over).unwrap();
    for i in 0..p_over {
        let _ = j_big.set(i, i, 1.0);
    }
    let th_big = vec![1.0_f64; p_over];
    let sw_big = vec![1.0_f64; n_big];
    assert!(
        compute_bates_watts_curvature(&th_big, &sw_big, &j_big, 1.0, n_big - p_over, conf95, |_| Some(vec![0.0; n_big])).is_none(),
        "k_free > 10 must return None"
    );

    let mut j_ok = DenseMatrix::zeros(6, 2).unwrap();
    for (i, &x) in xs_ok.iter().enumerate() {
        let _ = j_ok.set(i, 0, 1.0);
        let _ = j_ok.set(i, 1, x);
    }
    let sw6 = vec![1.0_f64; 6];
    let ok_eval = |th: &[f64]| Some(xs_ok.iter().map(|&x| th[0] + th[1] * x).collect());

    assert!(compute_bates_watts_curvature(&[], &sw6, &DenseMatrix::zeros(6, 0).unwrap(), 1.0, 6, conf95, |_| Some(vec![0.0; 6])).is_none());
    assert!(compute_bates_watts_curvature(&[1.0, 2.0], &sw6, &j_ok, 1.0, 0, conf95, ok_eval).is_none());
    for bad_sigma in [0.0, -1.0, f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        assert!(compute_bates_watts_curvature(&[1.0, 2.0], &sw6, &j_ok, bad_sigma, 4, conf95, ok_eval).is_none());
    }
    assert!(compute_bates_watts_curvature(&[f64::NAN, 2.0], &sw6, &j_ok, 1.0, 4, conf95, ok_eval).is_none());
    assert!(compute_bates_watts_curvature(&[1.0, f64::INFINITY], &sw6, &j_ok, 1.0, 4, conf95, ok_eval).is_none());

    let mut j_nan = j_ok.clone();
    let _ = j_nan.set(0, 0, f64::NAN);
    assert!(compute_bates_watts_curvature(&[1.0, 2.0], &sw6, &j_nan, 1.0, 4, conf95, ok_eval).is_none());

    let mut j_inf = j_ok.clone();
    let _ = j_inf.set(1, 1, f64::INFINITY);
    assert!(compute_bates_watts_curvature(&[1.0, 2.0], &sw6, &j_inf, 1.0, 4, conf95, ok_eval).is_none());

    // Identical columns -> rank-deficient J
    let mut j_sing = DenseMatrix::zeros(6, 2).unwrap();
    for i in 0..6 {
        let _ = j_sing.set(i, 0, 1.0);
        let _ = j_sing.set(i, 1, 1.0);
    }
    assert!(compute_bates_watts_curvature(&[1.0, 2.0], &sw6, &j_sing, 1.0, 4, conf95, ok_eval).is_none());

    // Failing / NaN eval_fn
    assert!(compute_bates_watts_curvature(&[1.0, 2.0], &sw6, &j_ok, 1.0, 4, conf95, |_| None).is_none());
    assert!(compute_bates_watts_curvature(&[1.0, 2.0], &sw6, &j_ok, 1.0, 4, conf95, |_| Some(vec![f64::NAN; 6])).is_none());
}

#[test]
fn relative_offset_orthogonality_matches_exact_geometry_and_grows_when_perturbed() {
    // 1. Exact analytical geometry check: J = [e1, e2] in R^4 (p=2, df=2), r = [3, 4, 5, 12].
    //    ||Q1^T r||^2 = 3^2 + 4^2 = 25, ||r_perp||^2 = 5^2 + 12^2 = 169 -> sqrt((25/2)/(169/2)) = 5/13.
    let mut j_canon = DenseMatrix::zeros(4, 2).unwrap();
    let _ = j_canon.set(0, 0, 1.0);
    let _ = j_canon.set(1, 1, 1.0);
    let r = [3.0, 4.0, 5.0, 12.0];
    let got = compute_relative_offset_orthogonality(&j_canon, &r, 2).expect("exact orthogonality");
    assert_approx_eq(got, 5.0 / 13.0, 1e-14, 1e-14, "exact 5/13 relative offset");

    // Scale invariance at 1e-120 and 1e+120
    for scale in [1e-120, 1e120] {
        let r_s: Vec<f64> = r.iter().map(|&v| v * scale).collect();
        let got_s = compute_relative_offset_orthogonality(&j_canon, &r_s, 2).expect("scaled orthogonality");
        assert_approx_eq(got_s, 5.0 / 13.0, 1e-13, 1e-13, &format!("scaled orthogonality {scale:e}"));
    }

    // 2. Degenerate inputs -> None
    assert!(compute_relative_offset_orthogonality(&j_canon, &r, 0).is_none());
    assert!(compute_relative_offset_orthogonality(&j_canon, &[0.0, 0.0, 0.0, 0.0], 2).is_none());
    assert!(compute_relative_offset_orthogonality(&j_canon, &[3.0, 4.0, 0.0, 0.0], 2).is_none());
    assert!(compute_relative_offset_orthogonality(&j_canon, &[f64::NAN, 4.0, 5.0, 12.0], 2).is_none());

    // 3. Perturbation check on Bates & Watts Puromycin: < 1e-6 at optimum, strictly larger when perturbed.
    let oracles = load_oracles();
    let case = oracles.case("bw_puromycin_treated").unwrap();
    let xs = case.input_f64_vec(&oracles.file, "x").unwrap();
    let ys = case.input_f64_vec(&oracles.file, "y").unwrap();
    let vmax = case.assertion(&oracles.file, "Vmax").unwrap().expected.as_finite_f64().unwrap();
    let km = case.assertion(&oracles.file, "Km").unwrap().expected.as_finite_f64().unwrap();

    let eval_ortho = |v: f64, k: f64| -> f64 {
        let mut j = DenseMatrix::zeros(xs.len(), 2).unwrap();
        let mut res = Vec::with_capacity(xs.len());
        for (i, (&x, &y)) in xs.iter().zip(&ys).enumerate() {
            let d = k + x;
            let _ = j.set(i, 0, x / d);
            let _ = j.set(i, 1, -v * x / (d * d));
            res.push(y - v * x / d);
        }
        compute_relative_offset_orthogonality(&j, &res, xs.len() - 2).expect("finite Puromycin orthogonality")
    };

    let ortho_opt = eval_ortho(vmax, km);
    let ortho_pert = eval_ortho(vmax, km * 1.05);
    assert!(ortho_opt < 1e-6, "at optimum expected < 1e-6, got {ortho_opt}");
    assert!(ortho_pert > 1e-2 && ortho_pert > ortho_opt * 1e4, "perturbed offset must grow substantially: opt={ortho_opt}, pert={ortho_pert}");
}

#[test]
fn bates_watts_result_sheet_diagnostics_scalars_and_sp33_checklist_gating() {
    let oracles = load_oracles();

    // Cases below 0.5 guide (no SP3.3 warning) vs above 0.5 guide (SP3.3 warning emitted).
    let checks = [
        ("bw_puromycin_treated", "michaelis_menten", false),
        ("bw_bod_association", "nist_boxbod", true),
        ("bw_4pl_linear_ec50", "agonist_vs_response_4pl", true),
        ("bw_4pl_log_ec50", "log_agonist_vs_response_4pl", false),
    ];

    for (case_id, eq_id, expect_warning) in checks {
        let case = oracles.case(case_id).unwrap();
        let xs = case.input_f64_vec(&oracles.file, "x").unwrap();
        let ys = case.input_f64_vec(&oracles.file, "y").unwrap();
        let exp_ci = case.assertion(&oracles.file, "intrinsic_rms").unwrap().expected.as_finite_f64().unwrap();
        let exp_ct = case.assertion(&oracles.file, "parameter_effects_rms").unwrap().expected.as_finite_f64().unwrap();

        let sheet = xy_sheet_single(case_id, case_id, "Y", &xs, &ys);
        let mut nl: NonlinearFitSpec = nl_fast(eq_id);
        nl.convergence_strictness = ConvergenceStrictness::Strict;
        let rs = exec_nl(&sheet, nl);
        assert_eq!(rs.status, ResultStatus::UpToDate, "{case_id}: expected UpToDate");

        // 1. Scalar keys present and match oracle values
        let sc_ci = scalar_val(&rs, "bates_watts_c_intrinsic").unwrap_or_else(|| panic!("{case_id}: missing scalar bates_watts_c_intrinsic"));
        let sc_ct = scalar_val(&rs, "bates_watts_c_param_effects").unwrap_or_else(|| panic!("{case_id}: missing scalar bates_watts_c_param_effects"));
        let sc_ortho =
            scalar_val(&rs, "relative_offset_orthogonality").unwrap_or_else(|| panic!("{case_id}: missing scalar relative_offset_orthogonality"));
        assert_approx_eq(sc_ci, exp_ci, 1e-6, 1e-5, &format!("{case_id} scalar c_intrinsic"));
        assert_approx_eq(sc_ct, exp_ct, 1e-6, 1e-5, &format!("{case_id} scalar c_param_effects"));
        assert!(sc_ortho.is_finite() && sc_ortho < 1e-6, "{case_id}: expected scalar relative_offset_orthogonality < 1e-6, got {sc_ortho}");

        // 2. GOF / Diagnostics tab emits intrinsic & parameter-effects curvature rows
        let gof = find_tab(&rs, "nonlinear_gof");
        let has_intrinsic_row = gof.row_labels.iter().any(|l| l.contains("Intrinsic curvature"));
        let has_param_row = gof.row_labels.iter().any(|l| l.contains("Parameter-effects curvature"));
        assert!(has_intrinsic_row, "{case_id}: missing intrinsic curvature row in nonlinear_gof: {:?}", gof.row_labels);
        assert!(has_param_row, "{case_id}: missing parameter-effects curvature row in nonlinear_gof: {:?}", gof.row_labels);

        // 3. SP3.3 checklist warning gating: emitted iff scaled curvature > 0.5, factual & non-prescriptive
        let warns = curvature_warnings(&rs);
        if expect_warning {
            assert_eq!(warns.len(), 1, "{case_id}: expected exactly 1 SP3.3 curvature warning, got {warns:?}");
            let w = warns[0];
            assert!(w.remediation.is_none(), "{case_id}: SP3.3 warning must have remediation: None, got {:?}", w.remediation);
            let combined = format!("{} {}", w.assumption, w.explanation).to_ascii_lowercase();
            assert!(!combined.contains("switch to"), "{case_id}: SP3.3 warning must not prescribe switching models/methods: {combined}");
        } else {
            assert!(warns.is_empty(), "{case_id}: expected no curvature warning when scaled curvatures <= 0.5, got {warns:?}");
        }
    }
}
