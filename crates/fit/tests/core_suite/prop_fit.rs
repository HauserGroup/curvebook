//! Property-based tests (`proptest!`) for nonlinear parameter recovery, weighting scaling
//! invariance, AICc ranking, profile-likelihood CI bracketing, and ODE vs closed-form decay.

use curvebook_doc::CiBound;
use curvebook_fit::{DataPoint, FitStatus, ParametricModel, SolverConfig, compare_models_aicc, get_builtin_model};
use proptest::prelude::*;

use crate::common::{cfg_fast, cfg_fast_rules, dsl_compile, fit_with, param_val, rule_local_bounds, series_eval, series_from_pts, xy_pts};

proptest! {
    #![proptest_config(ProptestConfig::with_cases(32))]

    #[test]
    fn recovers_4pl_parameters_and_profile_ci_brackets_mle(
        bottom in -10.0_f64..15.0,
        span in 25.0_f64..120.0,
        log_ec50 in -8.0_f64..-4.0,
        hill in 0.6_f64..2.2,
    ) {
        let model = get_builtin_model("log_agonist_vs_response_4pl").unwrap();
        let true_p = [bottom, bottom + span, log_ec50, hill];
        let xs: Vec<f64> = (-11..=-1).map(|v| v as f64).collect();
        let cfg = SolverConfig { compute_profile_ci: true, ..cfg_fast() };
        let fit = fit_with(model.as_ref(), &[series_eval(model.as_ref(), 0, "A", &xs, &true_p)], &cfg);
        prop_assert_eq!(fit.status, FitStatus::Converged);
        for (i, &truth) in true_p.iter().enumerate() {
            let est = fit.parameters[i].estimate;
            prop_assert!((est - truth).abs() < 1e-4 * truth.abs().max(1.0));
            if let (CiBound::Finite(lo), CiBound::Finite(hi)) = (fit.parameters[i].ci_lower, fit.parameters[i].ci_upper) {
                prop_assert!(lo <= est + 1e-9 && est - 1e-9 <= hi);
            }
        }
    }

    #[test]
    fn weight_scaling_invariance_preserves_parameter_estimates(
        vmax in 20.0_f64..200.0,
        km in 1.0_f64..25.0,
        scale_c in 0.1_f64..50.0,
    ) {
        let model = get_builtin_model("michaelis_menten").unwrap();
        let xs = [0.5, 1.5, 4.0, 10.0, 25.0, 60.0, 120.0];
        let make_weighted = |w: f64| {
            let pts = xs.iter().enumerate().map(|(row, &x)| {
                let y = (model.eval(&[x], &[vmax, km], 0).unwrap() + if row % 2 == 0 { 0.3 } else { -0.3 }).max(0.5);
                DataPoint { row, explicit_weight: Some(w), ..DataPoint::xy(x, y) }
            }).collect();
            series_from_pts(0, "A", pts)
        };
        let cfg = cfg_fast();
        let fit1 = fit_with(model.as_ref(), &[make_weighted(1.0)], &cfg);
        let fit2 = fit_with(model.as_ref(), &[make_weighted(scale_c)], &cfg);
        for i in 0..2 {
            let (e1, e2) = (fit1.parameters[i].estimate, fit2.parameters[i].estimate);
            prop_assert!((e1 - e2).abs() <= 1e-5 * e1.abs().max(1.0));
        }
    }

    #[test]
    fn aicc_prefers_parsimonious_model_on_equal_rss(
        rss in 1.0_f64..100.0,
        n_obs in 12_usize..50,
    ) {
        let cmp = compare_models_aicc(rss, 2, rss, 4, n_obs).unwrap();
        prop_assert_eq!(cmp.preferred_index, 0);
        prop_assert!(cmp.weight_a > cmp.weight_b);
        prop_assert!((cmp.weight_a + cmp.weight_b - 1.0).abs() < 1e-12);
    }

    #[test]
    fn ode_linear_decay_matches_closed_form(
        y0 in 10.0_f64..250.0,
        k in 0.05_f64..1.5,
    ) {
        let ode = dsl_compile("Y0 = A0\ndY/dt = -k * Y");
        let closed = get_builtin_model("exponential_growth").unwrap();
        let ts = [0.0, 0.5, 1.0, 2.0, 3.0, 5.0];
        let ys: Vec<f64> = ts.iter().map(|&t| y0 * (-k * t).exp()).collect();
        let cfg = cfg_fast_rules(vec![
            rule_local_bounds("A0", Some(y0 * 0.9), Some(0.0), None),
            rule_local_bounds("k", Some(k * 1.1), Some(0.0), None),
        ]);
        let fit = fit_with(&ode, &[series_from_pts(0, "A", xy_pts(&ts, &ys))], &cfg);
        let theta: Vec<f64> = fit.parameters.iter().map(|p| p.estimate).collect();
        prop_assert!((param_val(&fit, "A0") - y0).abs() <= 1e-4 * y0);
        prop_assert!((param_val(&fit, "k") - k).abs() <= 1e-4 * k);
        for &t in &ts {
            prop_assert!((ode.eval(&[t], &theta, 0).unwrap() - closed.eval(&[t], &[y0, -k], 0).unwrap()).abs() <= 1e-4 * y0);
        }
    }
}

/// Multi-scale equivariance sweep across 24 orders of magnitude (`1e-12` .. `1e12`):
/// verifies `initial_guess` + LM solver recover Y-scaled parameters proportionally and keep
/// dimensionless parameters (`LogEC50`, `HillSlope`, `K`, `R²`) invariant across biochemical scales.
#[test]
fn multi_scale_equivariance_across_24_orders_of_magnitude() {
    let scales = [1e-12_f64, 1e-6, 1.0, 1e6, 1e12];
    let cfg = SolverConfig::default();

    // 1. 4PL log-dose-response (Y-scale equivariance).
    let m_4pl = get_builtin_model("log_agonist_vs_response_4pl").unwrap();
    let xs_4pl: Vec<f64> = (-10..=-2).map(|v| v as f64).collect();
    let base_4pl = [5.0, 105.0, -6.2, 1.35];
    for &c in &scales {
        let ys: Vec<f64> = xs_4pl.iter().map(|&x| c * m_4pl.eval(&[x], &base_4pl, 0).unwrap()).collect();
        let fit = fit_with(m_4pl.as_ref(), &[series_from_pts(0, "A", xy_pts(&xs_4pl, &ys))], &cfg);
        assert_eq!(fit.status, FitStatus::Converged, "4PL failed at Y scale {c:e}: {:?}", fit.status);
        let rel = |got: f64, exp: f64, label: &str| {
            assert!((got - exp).abs() <= 1e-4 * exp.abs().max(1e-30), "4PL {label} @ scale {c:e}: got={got:e} vs exp={exp:e}");
        };
        rel(param_val(&fit, "Bottom"), base_4pl[0] * c, "Bottom");
        rel(param_val(&fit, "Top"), base_4pl[1] * c, "Top");
        rel(param_val(&fit, "LogEC50"), base_4pl[2], "LogEC50");
        rel(param_val(&fit, "HillSlope"), base_4pl[3], "HillSlope");
        assert!(fit.datasets[0].r_squared > 0.999_999, "4PL R^2 @ {c:e} = {}", fit.datasets[0].r_squared);
    }

    // 2. Michaelis-Menten: both Y-scale (Vmax scales by cy) and X-scale (Km scales by cx).
    let m_mm = get_builtin_model("michaelis_menten").unwrap();
    let xs_mm = [0.5_f64, 1.5, 4.0, 10.0, 25.0, 60.0, 120.0];
    let base_mm = [80.0, 12.0];
    for &c in &scales {
        let ys_y: Vec<f64> = xs_mm.iter().map(|&x| c * m_mm.eval(&[x], &base_mm, 0).unwrap()).collect();
        let fit_y = fit_with(m_mm.as_ref(), &[series_from_pts(0, "A", xy_pts(&xs_mm, &ys_y))], &cfg);
        assert_eq!(fit_y.status, FitStatus::Converged, "MM Y-scale {c:e} failed: {:?}", fit_y.status);
        assert!((param_val(&fit_y, "Vmax") - base_mm[0] * c).abs() <= 1e-4 * (base_mm[0] * c));
        assert!((param_val(&fit_y, "Km") - base_mm[1]).abs() <= 1e-4 * base_mm[1]);

        let xs_x: Vec<f64> = xs_mm.iter().map(|&x| x * c).collect();
        let ys_x: Vec<f64> = xs_mm.iter().map(|&x| m_mm.eval(&[x], &base_mm, 0).unwrap()).collect();
        let fit_x = fit_with(m_mm.as_ref(), &[series_from_pts(0, "A", xy_pts(&xs_x, &ys_x))], &cfg);
        assert_eq!(fit_x.status, FitStatus::Converged, "MM X-scale {c:e} failed: {:?}", fit_x.status);
        assert!((param_val(&fit_x, "Vmax") - base_mm[0]).abs() <= 1e-4 * base_mm[0]);
        assert!((param_val(&fit_x, "Km") - base_mm[1] * c).abs() <= 1e-4 * (base_mm[1] * c));
    }

    // 3. One-phase exponential decay (Y-scale equivariance).
    let m_dec = get_builtin_model("one_phase_decay").unwrap();
    let xs_dec = [0.0_f64, 0.5, 1.0, 2.0, 4.0, 8.0, 12.0];
    let base_dec = [120.0, 15.0, 0.45];
    for &c in &scales {
        let ys: Vec<f64> = xs_dec.iter().map(|&x| c * m_dec.eval(&[x], &base_dec, 0).unwrap()).collect();
        let fit = fit_with(m_dec.as_ref(), &[series_from_pts(0, "A", xy_pts(&xs_dec, &ys))], &cfg);
        assert_eq!(fit.status, FitStatus::Converged, "OnePhaseDecay Y-scale {c:e} failed: {:?}", fit.status);
        assert!((param_val(&fit, "Y0") - base_dec[0] * c).abs() <= 1e-4 * (base_dec[0] * c));
        assert!((param_val(&fit, "Plateau") - base_dec[1] * c).abs() <= 1e-4 * (base_dec[1] * c));
        assert!((param_val(&fit, "K") - base_dec[2]).abs() <= 1e-4 * base_dec[2]);
    }
}
