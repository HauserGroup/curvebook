//! First-principles physics/ODE/equilibrium receptor-binding fit oracles and
//! `FitMethod::RobustCauchy` SciPy & KKT first-order optimality tests.
//!
//! Oracle generator: `crates/fit/tests/reference/pharma_physics_and_cauchy_oracles.py`
//! (`numpy 2.5.5`, `scipy 1.18.1`), loaded offline from
//! `crates/fit/tests/oracles/pharma_physics_and_cauchy_oracles.json`.
//!
//! # References
//! - Motulsky, H. J. & Mahan, L. C. (1984). The kinetics of competitive radioligand binding
//!   predicted by the law of mass action. *Molecular Pharmacology* 25(1), 1–9.
//! - Swillens, S. (1995). Interpretation of binding curves obtained with high receptor
//!   concentrations: practical aid for computer analysis. *Molecular Pharmacology* 47(6), 1197–1203.
//! - Wang, Z.-X. (1995). An exact mathematical expression for describing competitive binding of
//!   two different ligands to a protein molecule. *FEBS Letters* 360(2), 111–114.
//! - Ehlert, F. J. (1988). Estimation of the affinities of allosteric ligands using radioligand
//!   binding and pharmacological null methods. *Molecular Pharmacology* 33(2), 187–194.
//! - Holland, P. W. & Welsch, R. E. (1977). Robust regression using iteratively reweighted
//!   least-squares. *Communications in Statistics – Theory and Methods* 6(9), 813–827.
//! - Motulsky, H. J. & Brown, R. E. (2006). Detecting outliers when fitting data with nonlinear
//!   regression – a new method based on robust nonlinear regression and the false discovery rate.
//!   *BMC Bioinformatics* 7, 123. `doi:10.1186/1471-2105-7-123`.

use curvebook_doc::FitMethod;
use curvebook_fit::{DatasetSeries, FitStatus, HookContext, ParametricModel, SolverConfig, compute_rsdr, fit_nonlinear, get_builtin_model};
use curvebook_testkit::oracle::{ActualValue, CaseFile};

use crate::common::{
    assert_converged, cfg_fast, dataset_param_val, param_val, rule_col_title, rule_const, rule_local_bounds, rule_per_ds, rule_shared_bounds,
    series_xy,
};

fn load_oracles() -> CaseFile {
    CaseFile::from_json_str(
        "crates/fit/tests/oracles/pharma_physics_and_cauchy_oracles.json",
        include_str!("../oracles/pharma_physics_and_cauchy_oracles.json"),
    )
    .expect("valid pharma_physics_and_cauchy_oracles.json")
}

fn eval_curve(model: &dyn ParametricModel, xs: &[f64], params: &[f64], ds_idx: usize) -> Vec<f64> {
    xs.iter().map(|&x| model.eval(&[x], params, ds_idx).unwrap()).collect()
}

#[test]
fn motulsky_mahan_kinetics_matches_first_principles_ode_oracle() {
    let oracles = load_oracles();
    let cid = "motulsky_mahan_kinetics_ode_fit";
    let case = oracles.case(cid).unwrap();
    assert_eq!(case.setting_str(&oracles.file, "model").unwrap(), "motulsky_mahan_kinetics");

    let ts = case.input_f64_vec(&oracles.file, "t").unwrap();
    let i_concs = case.input_f64_vec(&oracles.file, "i_concs").unwrap();
    let y_curves = case.input_f64_matrix(&oracles.file, "y_curves").unwrap();
    let kon1 = case.setting_f64(&oracles.file, "kon1").unwrap();
    let koff1 = case.setting_f64(&oracles.file, "koff1").unwrap();
    let l_conc = case.setting_f64(&oracles.file, "L").unwrap();

    let model = get_builtin_model("motulsky_mahan_kinetics").unwrap();
    let datasets: Vec<DatasetSeries> =
        y_curves.iter().enumerate().map(|(idx, ys)| series_xy(idx, &format!("I={:.1e} M", i_concs[idx]), &ts, ys)).collect();
    let cfg = SolverConfig {
        parameter_rules: vec![
            rule_shared_bounds("Bmax", Some(95.0), Some(0.0), None),
            rule_const("kon1", kon1),
            rule_const("koff1", koff1),
            rule_shared_bounds("kon2", Some(2.0e6), Some(0.0), None),
            rule_shared_bounds("koff2", Some(0.05), Some(1e-12), None),
            rule_const("L", l_conc),
            rule_per_ds("I", &[(0, i_concs[0]), (1, i_concs[1])]),
        ],
        max_iters: 2000,
        ..cfg_fast()
    };
    let fit = fit_nonlinear(model.as_ref(), &datasets, &HookContext::default(), &cfg).unwrap();
    assert_converged(&fit, cid);

    let eval_ds0 = eval_curve(model.as_ref(), &ts, &fit.datasets[0].params, 0);
    let eval_ds1 = eval_curve(model.as_ref(), &ts, &fit.datasets[1].params, 1);
    oracles.assert_case(
        cid,
        &[
            ("Bmax", ActualValue::from(dataset_param_val(&fit, 0, "Bmax"))),
            ("kon2", ActualValue::from(dataset_param_val(&fit, 0, "kon2"))),
            ("koff2", ActualValue::from(dataset_param_val(&fit, 0, "koff2"))),
            ("rss", ActualValue::from(fit.rss)),
            ("fitted_ds0", ActualValue::from(fit.datasets[0].y_hat.clone())),
            ("fitted_ds1", ActualValue::from(fit.datasets[1].y_hat.clone())),
        ],
    );
    oracles.assert_assertion(cid, "fitted_ds0", ActualValue::from(eval_ds0));
    oracles.assert_assertion(cid, "fitted_ds1", ActualValue::from(eval_ds1));
}

#[test]
fn one_site_specific_ligand_depletion_matches_equilibrium_root_oracle() {
    let oracles = load_oracles();
    let cid = "one_site_specific_ligand_depletion_eq_fit";
    let case = oracles.case(cid).unwrap();
    assert_eq!(case.setting_str(&oracles.file, "model").unwrap(), "one_site_specific_ligand_depletion");

    let xs = case.input_f64_vec(&oracles.file, "x").unwrap();
    let ys = case.input_f64_vec(&oracles.file, "y").unwrap();
    let ns = case.setting_f64(&oracles.file, "NS").unwrap();

    let model = get_builtin_model("one_site_specific_ligand_depletion").unwrap();
    let ds = series_xy(0, "DepletedSaturation", &xs, &ys);
    let cfg = SolverConfig {
        parameter_rules: vec![
            rule_local_bounds("Rt", Some(22.0), Some(0.0), None),
            rule_local_bounds("Kd", Some(4.0), Some(1e-12), None),
            rule_const("NS", ns),
        ],
        max_iters: 2000,
        ..cfg_fast()
    };
    let fit = fit_nonlinear(model.as_ref(), &[ds], &HookContext::default(), &cfg).unwrap();
    assert_converged(&fit, cid);

    let eval_preds = eval_curve(model.as_ref(), &xs, &fit.datasets[0].params, 0);
    oracles.assert_case(
        cid,
        &[
            ("Rt", ActualValue::from(param_val(&fit, "Rt"))),
            ("Kd", ActualValue::from(param_val(&fit, "Kd"))),
            ("rss", ActualValue::from(fit.rss)),
            ("fitted", ActualValue::from(fit.datasets[0].y_hat.clone())),
        ],
    );
    oracles.assert_assertion(cid, "fitted", ActualValue::from(eval_preds));
}

#[test]
fn one_site_competition_ligand_depletion_matches_equilibrium_root_oracle() {
    let oracles = load_oracles();
    let cid = "one_site_competition_ligand_depletion_eq_fit";
    let case = oracles.case(cid).unwrap();
    assert_eq!(case.setting_str(&oracles.file, "model").unwrap(), "one_site_competition_ligand_depletion");

    let xs = case.input_f64_vec(&oracles.file, "x").unwrap();
    let hot_concs = case.input_f64_vec(&oracles.file, "hot_concs_nm").unwrap();
    let y_curves = case.input_f64_matrix(&oracles.file, "y_curves").unwrap();

    let model = get_builtin_model("one_site_competition_ligand_depletion").unwrap();
    let datasets: Vec<DatasetSeries> =
        y_curves.iter().enumerate().map(|(idx, ys)| series_xy(idx, &format!("Hot={} nM", hot_concs[idx]), &xs, ys)).collect();
    let cfg = SolverConfig {
        parameter_rules: vec![
            rule_shared_bounds("Rt", Some(10.0), Some(0.0), None),
            rule_per_ds("HotNM", &[(0, hot_concs[0]), (1, hot_concs[1])]),
            rule_shared_bounds("KdNM", Some(1.5), Some(1e-12), None),
            rule_shared_bounds("LogKi", Some(-8.0), None, None),
            rule_shared_bounds("NS", Some(0.08), Some(0.0), None),
        ],
        max_iters: 2000,
        ..cfg_fast()
    };
    let fit = fit_nonlinear(model.as_ref(), &datasets, &HookContext::default(), &cfg).unwrap();
    assert_converged(&fit, cid);

    let eval_ds0 = eval_curve(model.as_ref(), &xs, &fit.datasets[0].params, 0);
    let eval_ds1 = eval_curve(model.as_ref(), &xs, &fit.datasets[1].params, 1);
    oracles.assert_case(
        cid,
        &[
            ("Rt", ActualValue::from(dataset_param_val(&fit, 0, "Rt"))),
            ("KdNM", ActualValue::from(dataset_param_val(&fit, 0, "KdNM"))),
            ("LogKi", ActualValue::from(dataset_param_val(&fit, 0, "LogKi"))),
            ("NS", ActualValue::from(dataset_param_val(&fit, 0, "NS"))),
            ("rss", ActualValue::from(fit.rss)),
            ("fitted_ds0", ActualValue::from(fit.datasets[0].y_hat.clone())),
            ("fitted_ds1", ActualValue::from(fit.datasets[1].y_hat.clone())),
        ],
    );
    oracles.assert_assertion(cid, "fitted_ds0", ActualValue::from(eval_ds0));
    oracles.assert_assertion(cid, "fitted_ds1", ActualValue::from(eval_ds1));
}

#[test]
fn allosteric_modulator_saturation_matches_thermodynamic_box_oracle() {
    let oracles = load_oracles();
    let model = get_builtin_model("allosteric_modulator_saturation").unwrap();

    for (cid, init_alpha, init_kb) in
        [("allosteric_modulator_saturation_positive_coop", 3.0_f64, 10.0_f64), ("allosteric_modulator_saturation_negative_coop", 0.5_f64, 8.0_f64)]
    {
        let case = oracles.case(cid).unwrap();
        assert_eq!(case.setting_str(&oracles.file, "model").unwrap(), "allosteric_modulator_saturation");
        let xs = case.input_f64_vec(&oracles.file, "x").unwrap();
        let mod_concs = case.input_f64_vec(&oracles.file, "mod_concs").unwrap();
        let y_curves = case.input_f64_matrix(&oracles.file, "y_curves").unwrap();

        let datasets: Vec<DatasetSeries> =
            mod_concs.iter().zip(&y_curves).enumerate().map(|(idx, (&mc, ys))| series_xy(idx, &format!("{mc} nM"), &xs, ys)).collect();
        let cfg = SolverConfig {
            parameter_rules: vec![
                rule_shared_bounds("Bmax", Some(220.0), Some(0.0), None),
                rule_shared_bounds("Kd", Some(3.0), Some(1e-12), None),
                rule_shared_bounds("alpha", Some(init_alpha), Some(0.0), None),
                rule_shared_bounds("Kb", Some(init_kb), Some(1e-12), None),
                rule_col_title("ModConc"),
            ],
            max_iters: 2000,
            ..cfg_fast()
        };
        let fit = fit_nonlinear(model.as_ref(), &datasets, &HookContext::default(), &cfg).unwrap();
        assert_converged(&fit, cid);

        let fitted_matrix: Vec<Vec<f64>> = fit.datasets.iter().map(|d| d.y_hat.clone()).collect();
        let eval_matrix: Vec<Vec<f64>> = fit.datasets.iter().enumerate().map(|(idx, d)| eval_curve(model.as_ref(), &xs, &d.params, idx)).collect();
        oracles.assert_case(
            cid,
            &[
                ("Bmax", ActualValue::from(dataset_param_val(&fit, 0, "Bmax"))),
                ("Kd", ActualValue::from(dataset_param_val(&fit, 0, "Kd"))),
                ("alpha", ActualValue::from(dataset_param_val(&fit, 0, "alpha"))),
                ("Kb", ActualValue::from(dataset_param_val(&fit, 0, "Kb"))),
                ("rss", ActualValue::from(fit.rss)),
                ("fitted", ActualValue::from(fitted_matrix)),
            ],
        );
        oracles.assert_assertion(cid, "fitted", ActualValue::from(eval_matrix));
    }
}

#[test]
fn robust_cauchy_matches_scipy_cauchy_loss_oracle_linear_and_nonlinear() {
    let oracles = load_oracles();
    let cfg_cauchy = SolverConfig { method: FitMethod::RobustCauchy, ..cfg_fast() };
    let cfg_ols = SolverConfig { method: FitMethod::LeastSquares, ..cfg_fast() };

    // 1. Linear exact-RSDR dataset (`straight_line`)
    let cid_lin = "robust_cauchy_linear_exact_rsdr";
    let case_lin = oracles.case(cid_lin).unwrap();
    let x_lin = case_lin.input_f64_vec(&oracles.file, "x").unwrap();
    let y_lin = case_lin.input_f64_vec(&oracles.file, "y").unwrap();
    let m_lin = get_builtin_model("straight_line").unwrap();
    let ds_lin = series_xy(0, "CauchyLinear", &x_lin, &y_lin);

    let fit_lin = fit_nonlinear(m_lin.as_ref(), std::slice::from_ref(&ds_lin), &HookContext::default(), &cfg_cauchy).unwrap();
    let ols_lin = fit_nonlinear(m_lin.as_ref(), std::slice::from_ref(&ds_lin), &HookContext::default(), &cfg_ols).unwrap();
    assert_converged(&fit_lin, cid_lin);
    assert_converged(&ols_lin, "ols linear");
    // Outliers severely bias OLS slope while Cauchy remains anchored near the true slope (2.5).
    assert!((param_val(&ols_lin, "Slope") - 2.5).abs() > 5.0, "OLS slope should be strongly biased by outliers");
    assert!((param_val(&fit_lin, "Slope") - 2.5).abs() < 0.02, "Cauchy slope should resist outliers");
    oracles.assert_case(
        cid_lin,
        &[
            ("YIntercept", ActualValue::from(param_val(&fit_lin, "YIntercept"))),
            ("Slope", ActualValue::from(param_val(&fit_lin, "Slope"))),
            ("rsdr", ActualValue::from(fit_lin.rsdr.expect("RobustCauchy reports rsdr"))),
            ("fitted", ActualValue::from(fit_lin.datasets[0].y_hat.clone())),
        ],
    );

    // 2. Nonlinear exact-RSDR dataset (`michaelis_menten`)
    let cid_nl = "robust_cauchy_nonlinear_exact_rsdr";
    let case_nl = oracles.case(cid_nl).unwrap();
    let x_nl = case_nl.input_f64_vec(&oracles.file, "x").unwrap();
    let y_nl = case_nl.input_f64_vec(&oracles.file, "y").unwrap();
    let m_nl = get_builtin_model("michaelis_menten").unwrap();
    let ds_nl = series_xy(0, "CauchyMM", &x_nl, &y_nl);

    let fit_nl = fit_nonlinear(m_nl.as_ref(), std::slice::from_ref(&ds_nl), &HookContext::default(), &cfg_cauchy).unwrap();
    let ols_nl = fit_nonlinear(m_nl.as_ref(), std::slice::from_ref(&ds_nl), &HookContext::default(), &cfg_ols).unwrap();
    assert_converged(&fit_nl, cid_nl);
    assert_converged(&ols_nl, "ols michaelis_menten");
    assert!((param_val(&ols_nl, "Vmax") - 120.0).abs() > 50.0, "OLS Vmax should be strongly biased by outliers");
    assert!((param_val(&fit_nl, "Vmax") - 120.0).abs() < 0.25, "Cauchy Vmax should resist outliers");
    oracles.assert_case(
        cid_nl,
        &[
            ("Vmax", ActualValue::from(param_val(&fit_nl, "Vmax"))),
            ("Km", ActualValue::from(param_val(&fit_nl, "Km"))),
            ("rsdr", ActualValue::from(fit_nl.rsdr.expect("RobustCauchy reports rsdr"))),
            ("fitted", ActualValue::from(fit_nl.datasets[0].y_hat.clone())),
        ],
    );
}

/// Finite-difference Cauchy score gradient check:
///     g_j(theta_hat, s_hat) = sum_i (r_i / (1 + (r_i / s_hat)^2)) * J_{i,j}(theta_hat) == 0
/// where `r_i = y_i - f(x_i; theta_hat)` and `J_{i,j}` is computed via central finite differences
/// on `model.eval` (Holland & Welsch 1977; Motulsky & Brown 2006).
fn assert_cauchy_kkt_stationarity(model: &dyn ParametricModel, xs: &[f64], ys: &[f64], theta_hat: &[f64], rsdr_hat: f64, label: &str) {
    assert!(rsdr_hat.is_finite() && rsdr_hat > 0.0, "{label}: expected positive finite rsdr, got {rsdr_hat}");
    let residuals: Vec<f64> = xs.iter().zip(ys).map(|(&x, &y)| y - model.eval(&[x], theta_hat, 0).unwrap()).collect();
    let abs_res: Vec<f64> = residuals.iter().map(|r| r.abs()).collect();
    let expected_rsdr = compute_rsdr(&abs_res, theta_hat.len());
    assert!((rsdr_hat - expected_rsdr).abs() <= 1e-12 * expected_rsdr.max(1.0), "{label}: reported rsdr {rsdr_hat} != compute_rsdr {expected_rsdr}");

    for (j, &tj) in theta_hat.iter().enumerate() {
        let h = 1e-6_f64 * tj.abs().max(1.0);
        let mut p_plus = theta_hat.to_vec();
        let mut p_minus = theta_hat.to_vec();
        p_plus[j] += h;
        p_minus[j] -= h;

        let mut score = 0.0_f64;
        let mut score_scale = 0.0_f64;
        for (&x, &r) in xs.iter().zip(&residuals) {
            let fp = model.eval(&[x], &p_plus, 0).unwrap();
            let fm = model.eval(&[x], &p_minus, 0).unwrap();
            let j_ij = (fp - fm) / (2.0 * h);
            let z = r / rsdr_hat;
            let term = (r / (1.0 + z * z)) * j_ij;
            score += term;
            score_scale += term.abs();
        }
        let rel_grad = score.abs() / score_scale.max(1e-12);
        assert!(
            rel_grad < 1e-5,
            "{label} param[{j}]: Cauchy KKT score gradient not stationary: score={score:.3e}, scale={score_scale:.3e}, rel={rel_grad:.3e}"
        );
    }
}

fn inlier_rmse(model: &dyn ParametricModel, xs: &[f64], ys: &[f64], params: &[f64], inlier_count: usize) -> f64 {
    let ss: f64 = xs[..inlier_count]
        .iter()
        .zip(&ys[..inlier_count])
        .map(|(&x, &y)| {
            let r = y - model.eval(&[x], params, 0).unwrap();
            r * r
        })
        .sum();
    (ss / (inlier_count as f64)).sqrt()
}

#[test]
fn robust_cauchy_kkt_first_order_optimality_and_outlier_resistance() {
    // oracle: analytical KKT first-order optimality condition for Cauchy M-estimator
    // (Holland & Welsch 1977; Motulsky & Brown 2006) on general noisy + outlier datasets.
    let cfg_cauchy = SolverConfig { method: FitMethod::RobustCauchy, ..cfg_fast() };
    let cfg_ols = SolverConfig { method: FitMethod::LeastSquares, ..cfg_fast() };

    // 1. General noisy linear dataset + 2 gross outliers
    let m_lin = get_builtin_model("straight_line").unwrap();
    let x_lin = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0, 10.0, 11.0, 12.0, 4.0, 11.0];
    let noise_lin = [0.21, -0.34, 0.12, -0.08, 0.45, -0.27, 0.19, -0.41, 0.05, 0.31, -0.16, 0.24];
    let true_lin = [2.2, 5.5]; // [Slope, YIntercept]
    let mut y_lin: Vec<f64> = x_lin[..12].iter().zip(noise_lin).map(|(&x, e)| m_lin.eval(&[x], &true_lin, 0).unwrap() + e).collect();
    y_lin.push(m_lin.eval(&[x_lin[12]], &true_lin, 0).unwrap() + 48.0);
    y_lin.push(m_lin.eval(&[x_lin[13]], &true_lin, 0).unwrap() - 65.0);
    let ds_lin = series_xy(0, "NoisyLinearOutliers", &x_lin, &y_lin);

    let cauchy_lin = fit_nonlinear(m_lin.as_ref(), std::slice::from_ref(&ds_lin), &HookContext::default(), &cfg_cauchy).unwrap();
    let ols_lin = fit_nonlinear(m_lin.as_ref(), std::slice::from_ref(&ds_lin), &HookContext::default(), &cfg_ols).unwrap();
    assert_eq!(cauchy_lin.status, FitStatus::Converged);
    assert_eq!(ols_lin.status, FitStatus::Converged);
    assert_cauchy_kkt_stationarity(m_lin.as_ref(), &x_lin, &y_lin, &cauchy_lin.datasets[0].params, cauchy_lin.rsdr.unwrap(), "linear KKT");
    let rmse_c_lin = inlier_rmse(m_lin.as_ref(), &x_lin, &y_lin, &cauchy_lin.datasets[0].params, 12);
    let rmse_o_lin = inlier_rmse(m_lin.as_ref(), &x_lin, &y_lin, &ols_lin.datasets[0].params, 12);
    assert!(rmse_c_lin < 0.1 * rmse_o_lin, "linear Cauchy inlier RMSE ({rmse_c_lin}) must beat OLS ({rmse_o_lin})");
    assert!((param_val(&cauchy_lin, "Slope") - true_lin[0]).abs() < (param_val(&ols_lin, "Slope") - true_lin[0]).abs() * 0.1);

    // 2. General noisy nonlinear one_phase_decay + 2 gross outliers
    let m_dec = get_builtin_model("one_phase_decay").unwrap();
    let x_dec = [0.0, 0.5, 1.0, 1.5, 2.0, 3.0, 4.0, 5.5, 7.0, 9.0, 12.0, 16.0, 2.5, 10.0];
    let noise_dec = [0.6, -0.8, 0.4, -0.5, 0.9, -0.3, 0.7, -0.6, 0.2, -0.4, 0.5, -0.3];
    let true_dec = [110.0, 15.0, 0.38]; // [Y0, Plateau, K]
    let mut y_dec: Vec<f64> = x_dec[..12].iter().zip(noise_dec).map(|(&x, e)| m_dec.eval(&[x], &true_dec, 0).unwrap() + e).collect();
    y_dec.push(m_dec.eval(&[x_dec[12]], &true_dec, 0).unwrap() + 140.0);
    y_dec.push(m_dec.eval(&[x_dec[13]], &true_dec, 0).unwrap() + 115.0);
    let ds_dec = series_xy(0, "NoisyDecayOutliers", &x_dec, &y_dec);

    let cauchy_dec = fit_nonlinear(m_dec.as_ref(), std::slice::from_ref(&ds_dec), &HookContext::default(), &cfg_cauchy).unwrap();
    let ols_dec = fit_nonlinear(m_dec.as_ref(), std::slice::from_ref(&ds_dec), &HookContext::default(), &cfg_ols).unwrap();
    assert_eq!(cauchy_dec.status, FitStatus::Converged);
    assert_eq!(ols_dec.status, FitStatus::Converged);
    assert_cauchy_kkt_stationarity(m_dec.as_ref(), &x_dec, &y_dec, &cauchy_dec.datasets[0].params, cauchy_dec.rsdr.unwrap(), "decay KKT");
    let rmse_c_dec = inlier_rmse(m_dec.as_ref(), &x_dec, &y_dec, &cauchy_dec.datasets[0].params, 12);
    let rmse_o_dec = inlier_rmse(m_dec.as_ref(), &x_dec, &y_dec, &ols_dec.datasets[0].params, 12);
    assert!(rmse_c_dec < 0.1 * rmse_o_dec, "decay Cauchy inlier RMSE ({rmse_c_dec}) must beat OLS ({rmse_o_dec})");
    assert!((param_val(&cauchy_dec, "Plateau") - true_dec[1]).abs() < (param_val(&ols_dec, "Plateau") - true_dec[1]).abs() * 0.1);

    // 3. General noisy nonlinear michaelis_menten + 2 gross outliers
    let m_mm = get_builtin_model("michaelis_menten").unwrap();
    let x_mm = [0.25, 0.5, 1.0, 1.5, 2.5, 4.0, 6.0, 9.0, 14.0, 20.0, 30.0, 45.0, 3.0, 25.0];
    let noise_mm = [-0.4, 0.7, -0.5, 0.6, -0.8, 0.5, -0.3, 0.9, -0.6, 0.4, -0.7, 0.5];
    let true_mm = [135.0, 3.2]; // [Vmax, Km]
    let mut y_mm: Vec<f64> = x_mm[..12].iter().zip(noise_mm).map(|(&x, e)| m_mm.eval(&[x], &true_mm, 0).unwrap() + e).collect();
    y_mm.push(m_mm.eval(&[x_mm[12]], &true_mm, 0).unwrap() + 180.0);
    y_mm.push(m_mm.eval(&[x_mm[13]], &true_mm, 0).unwrap() - 95.0);
    let ds_mm = series_xy(0, "NoisyMMOutliers", &x_mm, &y_mm);

    let cauchy_mm = fit_nonlinear(m_mm.as_ref(), std::slice::from_ref(&ds_mm), &HookContext::default(), &cfg_cauchy).unwrap();
    let ols_mm = fit_nonlinear(m_mm.as_ref(), std::slice::from_ref(&ds_mm), &HookContext::default(), &cfg_ols).unwrap();
    assert_eq!(cauchy_mm.status, FitStatus::Converged);
    assert_eq!(ols_mm.status, FitStatus::Converged);
    assert_cauchy_kkt_stationarity(m_mm.as_ref(), &x_mm, &y_mm, &cauchy_mm.datasets[0].params, cauchy_mm.rsdr.unwrap(), "michaelis_menten KKT");
    let rmse_c_mm = inlier_rmse(m_mm.as_ref(), &x_mm, &y_mm, &cauchy_mm.datasets[0].params, 12);
    let rmse_o_mm = inlier_rmse(m_mm.as_ref(), &x_mm, &y_mm, &ols_mm.datasets[0].params, 12);
    assert!(rmse_c_mm < 0.1 * rmse_o_mm, "MM Cauchy inlier RMSE ({rmse_c_mm}) must beat OLS ({rmse_o_mm})");
    assert!((param_val(&cauchy_mm, "Km") - true_mm[1]).abs() < (param_val(&ols_mm, "Km") - true_mm[1]).abs() * 0.25);
}
