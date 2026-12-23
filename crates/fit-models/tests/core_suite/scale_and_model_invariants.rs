use std::collections::HashMap;

use curvebook_fit_models::{CompiledDslModel, DataPoint, NESTED_EQUATION_EDGES, ParametricModel, builtin_equation_formula, get_builtin_model};
use curvebook_testkit::assert_approx_eq;

fn derived_map(model: &dyn ParametricModel, params: &[f64]) -> HashMap<String, f64> {
    model.derived_transforms(params).into_iter().map(|d| (d.name, d.value)).collect()
}

fn reorder_params(dsl: &CompiledDslModel, builtin: &dyn ParametricModel, builtin_vals: &[f64]) -> Vec<f64> {
    let by_name: HashMap<&str, f64> = builtin.param_names().iter().map(String::as_str).zip(builtin_vals.iter().copied()).collect();
    dsl.param_names().iter().map(|name| *by_name.get(name.as_str()).unwrap_or_else(|| panic!("missing param {name}"))).collect()
}

#[test]
fn dsl_curve_inversion_resolves_femtomolar_roots_and_rejects_small_y_poles() {
    // oracle — analytical inverse of Langmuir binding Y = Bmax * X / (Kd + X) at Y = 0.5 * Bmax is X = Kd.
    let binding_dsl = CompiledDslModel::compile("femto_inv", "Y = Bmax * X / (Kd + X)\n[Transforms]\nHalfX = X[0.5 * Bmax]").expect("valid DSL");
    let params: Vec<f64> = binding_dsl.param_names().iter().map(|n| if n == "Bmax" { 1e-12 } else { 2.5e-15 }).collect();
    let derived = binding_dsl.derived_transforms(&params);
    let half_x = derived.iter().find(|d| d.name == "HalfX").expect("femtomolar HalfX must be solved").value;
    assert_approx_eq(half_x, 2.5e-15, 1e-26, 1e-11, "femtomolar X[0.5 * Bmax] == Kd");

    // Pole sign-flip at small |Y| <= 1e-9 must NOT be accepted as a root.
    let pole_dsl = CompiledDslModel::compile("small_pole", "Y = 1e-10 / (X - 1.5)\n[Transforms]\nBogusRoot = X[0.0]").expect("valid pole DSL");
    assert!(
        pole_dsl.derived_transforms(&[]).is_empty(),
        "pole sign flip at small |Y| must not pass residual acceptance: {:?}",
        pole_dsl.derived_transforms(&[])
    );
}

#[test]
fn ec50_shift_ratio_cloned_dsl_matches_builtin_on_control_and_shifted_datasets() {
    // oracle — Ec50ShiftRatio::eval on dataset 0 (Control) vs dataset 1 (Shifted).
    for (id, params, xs) in [
        ("ec50_shift_ratio_log", [5.0, 95.0, -7.5, 1.3, 12.0], &[-10.0, -7.5, -6.4, -4.0][..]),
        ("ec50_shift_ratio_conc", [5.0, 95.0, 3e-8, 1.3, 12.0], &[1e-10, 3e-8, 3.6e-7, 1e-4][..]),
    ] {
        let builtin = get_builtin_model(id).expect("builtin resolves");
        let formula = builtin_equation_formula(id).expect("formula exists");
        let dsl = CompiledDslModel::compile(id, &formula.dsl_body).expect("cloned DSL compiles");
        let dsl_params = reorder_params(&dsl, builtin.as_ref(), &params);

        for &x in xs {
            for ds in [0_usize, 1] {
                let y_bi = builtin.eval(&[x], &params, ds).expect("builtin eval");
                let y_dsl = dsl.eval(&[x], &dsl_params, ds).expect("dsl eval");
                assert_approx_eq(y_dsl, y_bi, 1e-12, 1e-12, &format!("{id} ds={ds} x={x}"));
            }
            // Control (ds=0) must be strictly independent of EC50Ratio.
            let mut params_alt = params;
            params_alt[4] = 50.0;
            let dsl_alt = reorder_params(&dsl, builtin.as_ref(), &params_alt);
            let y_ctrl_1 = dsl.eval(&[x], &dsl_params, 0).expect("ctrl eval 1");
            let y_ctrl_2 = dsl.eval(&[x], &dsl_alt, 0).expect("ctrl eval 2");
            assert_approx_eq(y_ctrl_1, y_ctrl_2, 1e-14, 1e-14, &format!("{id} control independence at x={x}"));
        }
    }
}

#[test]
fn beta_growth_then_decay_cloned_dsl_guards_negative_x_without_nan() {
    // oracle — BetaGrowthDecay::eval (Yin et al., 2003) returns 0 for X <= 0 and Ym for X >= te.
    let builtin = get_builtin_model("beta_growth_then_decay").expect("builtin resolves");
    let formula = builtin_equation_formula("beta_growth_then_decay").expect("formula exists");
    let dsl = CompiledDslModel::compile("beta_growth_dsl", &formula.dsl_body).expect("cloned DSL compiles");
    let params = [120.0, 10.0, 6.3]; // non-integer exponent te / (te - tm) = 10 / 3.7
    let dsl_params = reorder_params(&dsl, builtin.as_ref(), &params);

    for &x in &[-5.0, -0.1, 0.0, 2.5, 6.3, 10.0, 15.0] {
        let y_bi = builtin.eval(&[x], &params, 0).expect("builtin eval");
        let y_dsl = dsl.eval(&[x], &dsl_params, 0).expect("cloned DSL must return finite value");
        assert_approx_eq(y_dsl, y_bi, 1e-12, 1e-12, &format!("beta_growth_then_decay at x={x}"));
    }
}

#[test]
fn log_x_gaddum_schild_and_dose_response_models_emit_derived_transforms() {
    // ec50_shift_gaddum_schild (log_x == true) emits EC50 and Span.
    let gs = get_builtin_model("ec50_shift_gaddum_schild").expect("gaddum_schild");
    let gs_d = derived_map(gs.as_ref(), &[10.0, 90.0, -7.0, 1.2, 8.0, 1.1, 1e-8]);
    assert_approx_eq(gs_d["EC50"], 1e-7, 1e-18, 1e-12, "GaddumSchild EC50");
    assert_approx_eq(gs_d["Span"], 80.0, 1e-12, 1e-12, "GaddumSchild Span");

    // (1): bell_shaped_dose_response emits EC50_1 and EC50_2.
    let bell = get_builtin_model("bell_shaped_dose_response").expect("bell_shaped");
    let bell_d = derived_map(bell.as_ref(), &[10.0, 15.0, 95.0, -8.0, -5.0, 1.0, 1.0]);
    assert_approx_eq(bell_d["EC50_1"], 1e-8, 1e-20, 1e-12, "BellShaped EC50_1");
    assert_approx_eq(bell_d["EC50_2"], 1e-5, 1e-17, 1e-12, "BellShaped EC50_2");

    // (2): biphasic_dose_response emits EC50_1, EC50_2, and Span.
    let biph = get_builtin_model("biphasic_dose_response").expect("biphasic");
    let biph_d = derived_map(biph.as_ref(), &[5.0, 105.0, 0.4, -9.0, -6.0, 1.0, 1.5]);
    assert_approx_eq(biph_d["EC50_1"], 1e-9, 1e-21, 1e-12, "Biphasic EC50_1");
    assert_approx_eq(biph_d["EC50_2"], 1e-6, 1e-18, 1e-12, "Biphasic EC50_2");
    assert_approx_eq(biph_d["Span"], 100.0, 1e-12, 1e-12, "Biphasic Span");

    // log_agonist_vs_response_ecf emits ECF, LogEC50, EC50, and Span matching eval().
    let ecf_m = get_builtin_model("log_agonist_vs_response_ecf").expect("log_agonist_ecf");
    let ecf_p = [10.0, 110.0, -6.0, 2.0, 80.0];
    let ecf_d = derived_map(ecf_m.as_ref(), &ecf_p);
    assert_approx_eq(ecf_d["ECF"], 1e-6, 1e-18, 1e-12, "EcF ECF");
    assert_approx_eq(ecf_d["Span"], 100.0, 1e-12, 1e-12, "EcF Span");
    let y_at_ec50 = ecf_m.eval(&[ecf_d["LogEC50"]], &ecf_p, 0).expect("eval at derived LogEC50");
    assert_approx_eq(y_at_ec50, 60.0, 1e-12, 1e-12, "eval(LogEC50) == midpoint");
    assert_approx_eq(ecf_d["EC50"], 10.0_f64.powf(ecf_d["LogEC50"]), 1e-18, 1e-12, "EcF EC50 == 10^LogEC50");

    // absolute_ic50_4pl emits IC50, LogRelativeIC50, RelativeIC50, and Span matching eval().
    let abs_m = get_builtin_model("absolute_ic50_4pl").expect("absolute_ic50_4pl");
    let abs_p = [10.0, 90.0, -7.0, 1.5, 0.0, 100.0];
    let abs_d = derived_map(abs_m.as_ref(), &abs_p);
    assert_approx_eq(abs_d["IC50"], 1e-7, 1e-19, 1e-12, "AbsIC50 IC50");
    assert_approx_eq(abs_d["Span"], 80.0, 1e-12, 1e-12, "AbsIC50 Span");
    let y_at_abs = abs_m.eval(&[-7.0], &abs_p, 0).expect("eval at LogIC50");
    assert_approx_eq(y_at_abs, 50.0, 1e-12, 1e-12, "eval(LogIC50) == (Control0 + Control100)/2");
    let y_at_rel = abs_m.eval(&[abs_d["LogRelativeIC50"]], &abs_p, 0).expect("eval at LogRelativeIC50");
    assert_approx_eq(y_at_rel, 50.0, 1e-12, 1e-12, "eval(LogRelativeIC50) == (Bottom + Top)/2");
    assert_approx_eq(abs_d["RelativeIC50"], 10.0_f64.powf(abs_d["LogRelativeIC50"]), 1e-19, 1e-12, "RelativeIC50 == 10^LogRelativeIC50");
}

#[test]
fn curves_initial_guess_preserves_microsecond_x_and_picomolar_y_scales() {
    // verify scale-preserving seeds at X span = 1e-6 and Y scale = 1e-12 (no.max(1.0) collapse).
    let pts: Vec<DataPoint> = (0..=10).map(|i| DataPoint::xy(i as f64 * 1e-7, (1.0 + i as f64) * 1e-13)).collect();

    // Rate constants K must scale as ~1/span_x (~1e6), not clamped to ~2.0.
    for (id, rate_idx) in [
        ("one_phase_decay", 2),
        ("two_phase_decay", 3),
        ("three_phase_decay", 4),
        ("plateau_followed_by_one_phase_decay", 3),
        ("one_phase_association", 2),
        ("two_phase_association", 3),
        ("plateau_followed_by_one_phase_association", 3),
        ("exponential_plateau", 2),
        ("logistic_growth", 2),
        ("gompertz_growth", 2),
        ("classic_one_phase_decay", 1),
        ("classic_two_phase_decay", 1),
        ("classic_one_phase_association", 1),
        ("classic_two_phase_association", 1),
    ] {
        let model = get_builtin_model(id).unwrap_or_else(|| panic!("missing {id}"));
        let g = model.initial_guess(&pts);
        assert!(g[rate_idx] >= 1e5, "{id} rate guess[{rate_idx}]={} was clamped at microsecond X scale", g[rate_idx]);
    }

    // Amplitudes / YM / Y0 must stay on the picomolar Y scale (~1e-12), not inflated to 1.0 or 1e-3.
    for (id, amp_idx) in [
        ("logistic_growth", 0),
        ("gompertz_growth", 0),
        ("standard_sine_wave", 0),
        ("damped_sine_wave", 0),
        ("sinc_wave", 0),
        ("power_law", 0),
        ("power_series_two_term", 0),
        ("linear_quadratic_number_surviving", 0),
        ("cumulative_gaussian_counts", 0),
    ] {
        let model = get_builtin_model(id).unwrap_or_else(|| panic!("missing {id}"));
        let g = model.initial_guess(&pts);
        assert!(g[amp_idx] > 0.0 && g[amp_idx] < 1e-9, "{id} amp guess[{amp_idx}]={} was inflated on picomolar Y", g[amp_idx]);
    }
    // LogisticGrowth and GompertzGrowth Y0 must stay strictly positive and <= YM on picomolar Y.
    for id in ["logistic_growth", "gompertz_growth"] {
        let g = get_builtin_model(id).unwrap().initial_guess(&pts);
        assert!(g[1] > 0.0 && g[1] < g[0], "{id} Y0={} must stay below YM={}", g[1], g[0]);
    }

    // Width / wavelength / te / scale parameters must track span_x = 1e-6, not clamp to 1.0 or 1e-3.
    for (id, x_scale_idx) in [
        ("beta_growth_then_decay", 1),
        ("gaussian", 2),
        ("sum_of_two_gaussians", 2),
        ("log_gaussian", 1),
        ("cumulative_gaussian", 3),
        ("lorentzian", 2),
        ("sum_of_two_lorentzians", 2),
        ("weibull_peak", 1),
        ("sine_wave", 1),
        ("standard_sine_wave", 1),
        ("damped_sine_wave", 2),
        ("sinc_wave", 1),
        ("boltzmann_sigmoid", 3),
        ("gaussian_area", 2),
        ("lognormal_area", 1),
        ("cumulative_gaussian_counts", 2),
    ] {
        let model = get_builtin_model(id).unwrap_or_else(|| panic!("missing {id}"));
        let g = model.initial_guess(&pts);
        assert!(g[x_scale_idx] > 0.0 && g[x_scale_idx] <= 2e-6, "{id} x-scale guess[{x_scale_idx}]={} clamped above 1e-6", g[x_scale_idx]);
    }

    // ClassicSineWave frequency = 1 / span_x ~ 1e6.
    let csw = get_builtin_model("classic_sine_wave").unwrap().initial_guess(&pts);
    assert!(csw[1] >= 5e5, "classic_sine_wave freq={} was clamped", csw[1]);
}

#[test]
fn pharma_initial_guess_preserves_small_y_millisecond_x_picomolar_kd_and_narrow_log_x() {
    // sub-unit Y (1e-6), millisecond X (1e-3), femtomolar Kd (1e-14), and narrow log-X window.
    let small_pts: Vec<DataPoint> = (1..=8).map(|i| DataPoint::xy(i as f64 * 1e-4, i as f64 * 1e-7)).collect();

    for (id, y_idx) in [
        ("allosteric_sigmoidal_kinetics", 0),
        ("substrate_inhibition", 0),
        ("competitive_inhibition", 0),
        ("noncompetitive_inhibition", 0),
        ("uncompetitive_inhibition", 0),
        ("mixed_model_inhibition", 0),
        ("morrison_tight_binding_ki", 0),
        ("one_site_specific_binding", 0),
        ("one_site_total_and_ns", 0),
        ("association_kinetics_one_conc", 1),
        ("one_site_total_and_ns_global", 0),
        ("two_site_total_and_ns_global", 0),
        ("one_site_specific_ligand_depletion", 0),
        ("allosteric_modulator_saturation", 0),
        ("homologous_one_site_competition", 0),
        ("motulsky_mahan_kinetics", 0),
        ("one_site_total_ligand_depletion", 0),
        ("allosteric_modulator_competition", 0),
    ] {
        let g = get_builtin_model(id).unwrap().initial_guess(&small_pts);
        assert!(g[y_idx] > 0.0 && g[y_idx] < 1e-4, "{id} amplitude guess[{y_idx}]={} inflated on 1e-6 Y scale", g[y_idx]);
    }

    // DissociationOnePhase Koff scales with 1 / span_x (~1.4e3 on 7e-4 s window).
    let dissoc_g = get_builtin_model("dissociation_one_phase").unwrap().initial_guess(&small_pts);
    assert!(dissoc_g[2] >= 1e3, "dissociation_one_phase Koff={} clamped on ms window", dissoc_g[2]);

    // TwoSiteTotalAndNsGlobal KdHi/KdLo preserve sub-picomolar Kd (below 1e-12).
    let mut femto_global = Vec::new();
    for i in 1..=6 {
        let x = i as f64 * 2e-15;
        let mut p0 = DataPoint::xy(x, 1e-6 * x / (4e-15 + x));
        p0.data_set_index = 0;
        let mut p1 = DataPoint::xy(x, 0.0);
        p1.data_set_index = 1;
        femto_global.push(p0);
        femto_global.push(p1);
    }
    let two_site_g = get_builtin_model("two_site_total_and_ns_global").unwrap().initial_guess(&femto_global);
    assert!(two_site_g[1] > 0.0 && two_site_g[1] < 1e-12, "KdHi={} clamped to 1e-12", two_site_g[1]);
    assert!(two_site_g[3] > 0.0 && two_site_g[3] < 1e-12, "KdLo={} clamped to 1e-12", two_site_g[3]);

    // BellShaped & Biphasic log-X narrow window [-7.2, -6.8] (span 0.4 < 1.0): LogEC50_1 & LogEC50_2 stay inside [xmin, xmax].
    let narrow_log: Vec<DataPoint> =
        [(-7.2, 1.0), (-7.1, 3.0), (-7.0, 5.0), (-6.9, 3.0), (-6.8, 1.0)].into_iter().map(|(x, y)| DataPoint::xy(x, y)).collect();
    for id in ["bell_shaped_dose_response", "biphasic_dose_response"] {
        let g = get_builtin_model(id).unwrap().initial_guess(&narrow_log);
        assert!(g[3] > -7.2 && g[3] < -6.8, "{id} LogEC50_1={} escaped narrow log-X window", g[3]);
        assert!(g[4] > -7.2 && g[4] < -6.8, "{id} LogEC50_2={} escaped narrow log-X window", g[4]);
    }
}

#[test]
fn dsl_initial_value_rules_preserve_slopes_and_midpoints_at_1e_pm_160_and_1e308() {
    // end-to-end through CompiledDslModel::initial_guess.
    let src =
        "Y = SMin * X + SMid + SMax + XM + YM\n[InitialValues]\nSMin = SLOPEATXMIN\nSMid = SLOPEATXMID\nSMax = SLOPEATXMAX\nXM = XMID\nYM = YMID";
    let model = CompiledDslModel::compile("extreme_init_stats", src).expect("valid DSL");
    let idx_of = |name: &str| model.param_names().iter().position(|n| n == name).unwrap();

    for &scale in &[1e-160_f64, 1e160] {
        let pts: Vec<DataPoint> = (1..=35).map(|i| DataPoint::xy(i as f64 * scale, 4.0 * i as f64 * scale)).collect();
        let guess = model.initial_guess(&pts);
        for p in ["SMin", "SMid", "SMax"] {
            let v = guess[idx_of(p)];
            assert!(v.is_finite(), "{p} must be finite at scale {scale:e}, got {v}");
            assert_approx_eq(v, 4.0, 1e-11, 1e-11, &format!("{p} at scale {scale:e}"));
        }
    }

    let huge_pts = [DataPoint::xy(1.0e308, 1.0e308), DataPoint::xy(1.2e308, 1.2e308), DataPoint::xy(1.4e308, 1.4e308)];
    let huge_guess = model.initial_guess(&huge_pts);
    assert!(huge_guess[idx_of("XM")].is_finite(), "XMID must not overflow at 1e308");
    assert!(huge_guess[idx_of("YM")].is_finite(), "YMID must not overflow at 1e308");
    assert_approx_eq(huge_guess[idx_of("SMid")], 1.0, 1e-11, 1e-11, "SLOPEATXMID at 1e308");
}

#[test]
fn inhibitor_vs_response_normalized_var_formula_and_nesting_align_with_builtin() {
    // built-in `inhibitor_vs_response_normalized_var` uses `100 / (1 + (IC50 / X)^HillSlope)`
    // (negative HillSlope for descending inhibition); cloned DSL and NESTED_EQUATION_EDGES must match.
    let norm = get_builtin_model("inhibitor_vs_response_normalized").unwrap();
    let norm_var = get_builtin_model("inhibitor_vs_response_normalized_var").unwrap();
    let four_pl = get_builtin_model("inhibitor_vs_response_4pl").unwrap();
    let formula = builtin_equation_formula("inhibitor_vs_response_normalized_var").unwrap();
    let cloned = CompiledDslModel::compile("inh_norm_var_dsl", &formula.dsl_body).expect("formula compiles");

    for hill in [-1.4_f64, -1.0, 1.4] {
        let p = [3.2, hill];
        let dsl_p = reorder_params(&cloned, norm_var.as_ref(), &p);
        for &x in &[0.1_f64, 1.0, 3.2, 10.0, 100.0] {
            let y_bi = norm_var.eval(&[x], &p, 0).unwrap();
            let y_dsl = cloned.eval(&[x], &dsl_p, 0).unwrap();
            assert_approx_eq(y_dsl, y_bi, 1e-12, 1e-12, &format!("cloned DSL matches builtin hill={hill} x={x}"));
        }
    }

    // HillSlope = -1 recovers `inhibitor_vs_response_normalized`.
    for &x in &[0.0_f64, 0.25, 3.2, 50.0] {
        let y_n = norm.eval(&[x], &[3.2], 0).unwrap();
        let y_nv = norm_var.eval(&[x], &[3.2, -1.0], 0).unwrap();
        assert_approx_eq(y_nv, y_n, 1e-12, 1e-12, &format!("HillSlope=-1 nesting at x={x}"));
    }

    // `inhibitor_vs_response_4pl` recovers descending curves at (Bottom=0, Top=100, HillSlope=+h)
    // and ascending curves at (Bottom=100, Top=0, HillSlope=+h).
    for &x in &[0.1_f64, 3.2, 25.0] {
        assert_approx_eq(
            norm_var.eval(&[x], &[3.2, -1.4], 0).unwrap(),
            four_pl.eval(&[x], &[0.0, 100.0, 3.2, 1.4], 0).unwrap(),
            1e-12,
            1e-12,
            "4PL descending nesting",
        );
        assert_approx_eq(
            norm_var.eval(&[x], &[3.2, 1.4], 0).unwrap(),
            four_pl.eval(&[x], &[100.0, 0.0, 3.2, 1.4], 0).unwrap(),
            1e-12,
            1e-12,
            "4PL ascending nesting",
        );
    }

    let edge_norm = NESTED_EQUATION_EDGES
        .iter()
        .find(|e| e.simpler_id == "inhibitor_vs_response_normalized" && e.complex_id == "inhibitor_vs_response_normalized_var")
        .unwrap();
    assert_eq!(edge_norm.restriction, "HillSlope = -1");
}

#[test]
fn linear_dose_response_handles_extreme_ratio_underflow_and_nonpositive_hill_at_zero() {
    // extreme (c, c50) where c / c50 underflows to 0.0 must not yield NaN in grad,
    // and c == 0.0 must respect hill < 0 and hill == 0 asymptotes and derivatives.
    for (id, is_inh) in [("agonist_vs_response_4pl", false), ("inhibitor_vs_response_4pl", true)] {
        let model = get_builtin_model(id).unwrap();
        let mut g = [0.0_f64; 4];

        for (c, c50) in [(1e-200_f64, 1e200), (1e200, 1e-200)] {
            let p = [10.0, 90.0, c50, 1.5];
            let y = model.eval(&[c], &p, 0).expect("extreme ratio eval must succeed");
            assert!(y.is_finite());
            assert!(model.grad(&[c], &p, 0, &mut g), "{id} grad failed at extreme ({c:e}, {c50:e})");
            assert!(g.iter().all(|v| v.is_finite()), "{id} non-finite grad {g:?}");
        }

        // Small hill with underflowing c/c50 = 0.0 still evaluates smoothly via log-space difference.
        let p_small_h = [10.0, 90.0, 1e200, 0.01];
        let eff_h = if is_inh { -0.01 } else { 0.01 };
        let expected_y = 10.0 + 80.0 / (1.0 + (eff_h * (1e200_f64.ln() - 1e-200_f64.ln())).exp());
        assert_approx_eq(model.eval(&[1e-200], &p_small_h, 0).unwrap(), expected_y, 1e-12, 1e-12, &format!("{id} small-hill log-ratio"));
        assert!(model.grad(&[1e-200], &p_small_h, 0, &mut g));
        assert!(g.iter().all(|v| v.is_finite()));

        // c == 0.0 across hill > 0, hill < 0, hill == 0.
        for (hill, expected_frac) in [(1.5_f64, if is_inh { 1.0 } else { 0.0 }), (-1.5_f64, if is_inh { 0.0 } else { 1.0 }), (0.0_f64, 0.5)] {
            let p = [10.0, 90.0, 5.0, hill];
            let expected = 10.0 + 80.0 * expected_frac;
            assert_approx_eq(model.eval(&[0.0], &p, 0).unwrap(), expected, 1e-12, 1e-12, &format!("{id} c=0 hill={hill}"));
            assert!(model.grad(&[0.0], &p, 0, &mut g));
            assert_eq!(g, [1.0 - expected_frac, expected_frac, 0.0, 0.0], "{id} grad at c=0 hill={hill}");
        }
    }
}

#[test]
fn richards_five_pl_log_x_is_smooth_across_zero_and_tiny_hill() {
    // Richards (1959) 5PL on log-X avoids `/ hill` then `* hill` singularity and cancellation.
    let model = get_builtin_model("log_agonist_vs_response_5pl").unwrap();
    let (bottom, top, mid, s) = (10.0_f64, 90.0, -6.0, 1.8);

    // At hill == 0.0, (2^(1/s) - 1) * 10^0 gives 1 / (1 + (2^(1/s) - 1))^s = 1 / 2 = 0.5.
    assert_approx_eq(model.eval(&[-4.0], &[bottom, top, mid, 0.0, s], 0).unwrap(), 50.0, 1e-12, 1e-12, "5PL hill=0");
    assert_approx_eq(model.eval(&[-4.0], &[bottom, top, mid, 1e-14, s], 0).unwrap(), 50.0, 1e-11, 1e-11, "5PL hill=1e-14");

    // At small hill = 1e-10, check accuracy against direct formula without cancellation in mid + log10_term / hill.
    let hill = 1e-10_f64;
    let x = -4.0_f64;
    let y = model.eval(&[x], &[bottom, top, mid, hill, s], 0).unwrap();
    let exact_u = (2.0_f64.powf(1.0 / s) - 1.0).ln() + (mid - x) * hill * core::f64::consts::LN_10;
    let exact_y = bottom + (top - bottom) * (-s * exact_u.exp().ln_1p()).exp();
    assert_approx_eq(y, exact_y, 1e-14, 1e-14, "5PL small hill=1e-10 precision");
}

#[test]
fn linear_quadratic_survival_provides_analytical_grad_and_alpha_beta_ratio() {
    // Fowler (1989) S(D) = exp(-(Alpha*D + Beta*D^2)) merged into LinearQuadraticVariant.
    let model = get_builtin_model("linear_quadratic_survival").unwrap();
    let p = [0.25_f64, 0.04];
    for &d in &[0.0_f64, 2.0, 5.0] {
        let s = (-(p[0] * d + p[1] * d * d)).exp();
        assert_approx_eq(model.eval(&[d], &p, 0).unwrap(), s, 1e-14, 1e-14, &format!("LQ eval D={d}"));
        let mut g = [0.0_f64; 2];
        assert!(model.grad(&[d], &p, 0, &mut g), "LQ grad must return true");
        assert_approx_eq(g[0], -d * s, 1e-14, 1e-14, "LQ dS/dAlpha");
        assert_approx_eq(g[1], -d * d * s, 1e-14, 1e-14, "LQ dS/dBeta");
    }
    // oracle: Fowler (1989) exact analytical Alpha/Beta ratio
    let dmap = derived_map(model.as_ref(), &p);
    assert_approx_eq(dmap["AlphaBetaRatio"], p[0] / p[1], 1e-12, 1e-12, "LQ AlphaBetaRatio");
}

#[test]
fn centered_polynomial_and_semi_log_line_grad_reject_non_finite_params() {
    // grad() must return false whenever eval() returns None on non-finite params.
    let cp2 = get_builtin_model("centered_poly_2").unwrap();
    let mut g4 = [0.0_f64; 4];
    for bad in [[f64::NAN, 1.0, 2.0, 0.5], [1.0, f64::INFINITY, 2.0, 0.5], [1.0, 2.0, f64::NEG_INFINITY, 0.5]] {
        assert!(cp2.eval(&[2.0], &bad, 0).is_none());
        assert!(!cp2.grad(&[2.0], &bad, 0, &mut g4), "centered_poly_2 grad accepted non-finite {bad:?}");
    }

    let semilog = get_builtin_model("semi_log_line").unwrap();
    let mut g2 = [0.0_f64; 2];
    for bad in [[f64::NAN, 1.0], [1.0, f64::INFINITY], [f64::NAN, f64::NAN]] {
        assert!(semilog.eval(&[10.0], &bad, 0).is_none());
        assert!(!semilog.grad(&[10.0], &bad, 0, &mut g2), "semi_log_line grad accepted non-finite {bad:?}");
    }
}

#[test]
fn domain_restricted_models_declare_default_bounds_matching_eval_guards() {
    // every domain-restricted parameter must have matching lower bounds in default_bounds().
    let cases: &[(&str, &[Option<f64>])] = &[
        ("gompertz_growth", &[Some(1e-30), Some(1e-30), None]),
        ("log_gaussian", &[None, Some(1e-30), Some(1.0 + 1e-9)]),
        ("cumulative_gaussian", &[None, None, None, Some(1e-30)]),
        ("weibull_peak", &[None, Some(1e-30), Some(1e-30)]),
        ("allosteric_sigmoidal_kinetics", &[Some(0.0), Some(1e-30), Some(1e-30)]),
        ("substrate_inhibition", &[Some(0.0), Some(1e-30), Some(1e-30)]),
        ("morrison_tight_binding_ki", &[None, Some(1e-30), Some(1e-30), Some(0.0), Some(1e-30)]),
        ("one_site_fit_ki", &[None, None, None, Some(0.0), Some(1e-30)]),
        ("two_sites_specific_binding", &[None, Some(1e-30), None, Some(1e-30)]),
        ("classic_two_site_binding", &[None, Some(1e-30), None, Some(1e-30)]),
    ];
    for &(id, expected_lowers) in cases {
        let model = get_builtin_model(id).unwrap_or_else(|| panic!("missing {id}"));
        let bounds = model.default_bounds();
        assert_eq!(bounds.len(), expected_lowers.len(), "{id} bounds len");
        for (idx, (&(lo, _hi), &exp_lo)) in bounds.iter().zip(expected_lowers.iter()).enumerate() {
            assert_eq!(lo, exp_lo, "{id} param[{idx}] ({}) lower bound mismatch", model.param_names()[idx]);
        }
    }
}

#[test]
fn absolute_ic50_and_boltzmann_sigmoid_accept_sub_femtomolar_scales() {
    // drop hardcoded 1e-15 absolute epsilons so valid small-scale datasets evaluate cleanly.
    let abs_log = get_builtin_model("absolute_ic50_4pl").unwrap();
    let p_log = [0.0_f64, 1e-16, -9.0, 1.0, 0.0, 1e-16];
    assert_approx_eq(abs_log.eval(&[-9.0], &p_log, 0).unwrap(), 5e-17, 1e-29, 1e-12, "absolute_ic50_4pl small span");

    let abs_conc = get_builtin_model("absolute_ic50_4pl_conc").unwrap();
    let p_conc = [0.0_f64, 1e-16, 1e-9, 1.0, 0.0, 1e-16];
    assert_approx_eq(abs_conc.eval(&[1e-9], &p_conc, 0).unwrap(), 5e-17, 1e-29, 1e-12, "absolute_ic50_4pl_conc small span");

    let boltz = get_builtin_model("boltzmann_sigmoid").unwrap();
    let p_b = [0.0_f64, 1.0, 1e-16, 2e-17];
    let v = 1.2e-16_f64;
    let arg = (p_b[2] - v) / p_b[3]; // -1.0
    let sig = 1.0 / (1.0 + arg.exp());
    assert_approx_eq(boltz.eval(&[v], &p_b, 0).unwrap(), sig, 1e-14, 1e-12, "Boltzmann small slope eval");
    let mut g = [0.0_f64; 4];
    assert!(boltz.grad(&[v], &p_b, 0, &mut g), "Boltzmann small slope grad must succeed");
    let dsig = sig * (1.0 - sig);
    assert_approx_eq(g[2], -dsig / p_b[3], 1.0, 1e-12, "Boltzmann dY/dV50");
    assert_approx_eq(g[3], dsig * arg / p_b[3], 1.0, 1e-12, "Boltzmann dY/dSlope");

    // Exact zero slope is still rejected cleanly.
    assert!(boltz.eval(&[v], &[0.0, 1.0, 1e-16, 0.0], 0).is_none());
    assert!(!boltz.grad(&[v], &[0.0, 1.0, 1e-16, 0.0], 0, &mut g));
}

#[test]
fn tex_equation_ctx_prefers_exact_per_dataset_and_exact_case_before_normalized() {
    use curvebook_fit_models::{format_model_equation_tex, format_model_equation_tex_for_dataset};
    // Custom DSL with K = 100 and k = 0.5: exact case must win over case-insensitive match.
    let src = "Y = K * Y0 / ((K - Y0) * exp(-k * X) + Y0)";
    let params = vec![(String::from("K"), 100.0), (String::from("Y0"), 5.0), (String::from("k"), 0.5)];
    let tex = format_model_equation_tex("custom_dsl", Some(src), &params, true, 4);
    assert!(tex.contains("100"), "expected K=100 in {tex}");
    assert!(tex.contains("0.5"), "expected k=0.5 in {tex}");
    assert!(!tex.contains("-100"), "k must not be substituted with K=100 in {tex}");

    // Multi-dataset case: per-dataset exact key `[DS2]` must beat case-colliding `[DS2]` and global key.
    let params_ds = vec![
        (String::from("K [DS2]"), 200.0),
        (String::from("k [DS2]"), 0.25),
        (String::from("K"), 100.0),
        (String::from("k"), 0.5),
        (String::from("Y0"), 5.0),
    ];
    let tex_ds = format_model_equation_tex_for_dataset("custom_dsl", Some(src), &params_ds, Some(1), true, 4);
    assert!(tex_ds.contains("200"), "expected K [DS2]=200 in {tex_ds}");
    assert!(tex_ds.contains("0.25"), "expected k [DS2]=0.25 in {tex_ds}");
    assert!(!tex_ds.contains("-200"), "k [DS2] must not resolve to K [DS2]=200 in {tex_ds}");

    // When only `K [DS2]` and shared `k` exist, exact `k` must beat case-colliding normalized `K [DS2]`.
    let params_shared_k = vec![(String::from("K [DS2]"), 200.0), (String::from("k"), 0.5), (String::from("Y0"), 5.0)];
    let tex_shared_k = format_model_equation_tex_for_dataset("custom_dsl", Some(src), &params_shared_k, Some(1), true, 4);
    assert!(tex_shared_k.contains("200"), "expected K [DS2]=200 in {tex_shared_k}");
    assert!(tex_shared_k.contains("0.5"), "expected shared k=0.5 in {tex_shared_k}");
    assert!(!tex_shared_k.contains("-200"), "shared k must not resolve to K [DS2]=200 in {tex_shared_k}");
}

#[test]
fn every_cloned_builtin_formula_matches_builtin_at_zero_and_positive_x() {
    use curvebook_fit_models::{DataPoint, list_builtin_equations};

    // Sample points spanning X = 0 and positive concentrations.
    let sample_pts: Vec<DataPoint> = [0.0, 0.5, 1.0, 2.0, 5.0, 10.0]
        .into_iter()
        .enumerate()
        .map(|(row, x)| DataPoint { x: vec![x], y: 10.0 + 15.0 * x / (2.0 + x), sd: None, n: None, explicit_weight: None, source_subcolumn: 0, data_set_index: 0, row })
        .collect();

    for meta in list_builtin_equations() {
        let Some(model) = get_builtin_model(&meta.id) else {
            continue;
        };
        let Some(formula) = builtin_equation_formula(&meta.id) else {
            continue;
        };
        // Skip multi-X NIST models like nist_nelson which take 2D X.
        if meta.id == "nist_nelson" {
            continue;
        }
        let cloned = CompiledDslModel::compile(format!("{}_copy", meta.id), &formula.dsl_body)
            .unwrap_or_else(|e| panic!("failed to compile formula for {}: {e}", meta.id));
        let mut p = model.initial_guess(&sample_pts);
        // Ensure strictly positive values where models require >0 (e.g. mandatory constants or denominators).
        for (i, &(_, _)) in model.default_bounds().iter().enumerate() {
            if let Some(v) = p.get_mut(i)
                && !v.is_finite()
            {
                *v = 1.0;
            }
        }
        // For models that require positive rates/concentrations/constants (like Control0 != Control100).
        if meta.id.starts_with("absolute_ic50") && p.len() >= 6 {
            p[0] = 0.0;
            p[1] = 100.0;
            p[4] = 0.0;
            p[5] = 100.0;
        }
        if meta.id == "one_site_competition_ligand_depletion" {
            continue;
        }
        let dsl_p = reorder_params(&cloned, model.as_ref(), &p);
        for ds_idx in [0_usize, 1_usize] {
            if let Some(y_bi_zero) = model.eval(&[0.0], &p, ds_idx) {
                let y_dsl_zero = cloned.eval(&[0.0], &dsl_p, ds_idx).unwrap_or_else(|| {
                    panic!("cloned formula for `{}` (ds={ds_idx}) returned None at X = 0 while built-in returned {y_bi_zero}", meta.id)
                });
                assert_approx_eq(
                    y_dsl_zero,
                    y_bi_zero,
                    1e-9,
                    1e-9,
                    &format!("cloned `{}` (ds={ds_idx}) mismatch at X = 0", meta.id),
                );
            }
            if let Some(y_bi_pos) = model.eval(&[2.5], &p, ds_idx) {
                let y_dsl_pos = cloned.eval(&[2.5], &dsl_p, ds_idx).unwrap_or_else(|| {
                    panic!("cloned formula for `{}` (ds={ds_idx}) returned None at X = 2.5 while built-in returned {y_bi_pos}", meta.id)
                });
                assert_approx_eq(
                    y_dsl_pos,
                    y_bi_pos,
                    1e-8,
                    1e-8,
                    &format!("cloned `{}` (ds={ds_idx}) mismatch at X = 2.5", meta.id),
                );
            }
        }
    }
}

#[test]
fn prose_constraints_preserve_second_parameter_case() {
    let src = "\
Y = K * Y0 / ((K - Y0) * exp(-k * X) + Y0)
[Constraints]
Y0 must be less than K
k must be less than K
";
    let model = CompiledDslModel::compile("prose_case", src).expect("k < K and Y0 < K must compile");
    let rels = model.default_relational_constraints();
    assert_eq!(rels.len(), 2);
    assert!(rels.iter().any(|r| r.lhs_param == "K" && r.rhs_param == "Y0"), "expected K > Y0, got {rels:?}");
    assert!(rels.iter().any(|r| r.lhs_param == "K" && r.rhs_param == "k"), "expected K > k, got {rels:?}");
}

#[test]
fn bare_expression_branch_works_alongside_implicit_branch() {
    let src = "\
<A> Y = Bmax * (X - Y) / (Kd + X - Y)
<B> A0 * exp(-k * X)
";
    let model = CompiledDslModel::compile("mixed_imp_bare", src).expect("mixed implicit + bare branch compiles");
    let names = model.param_names();
    let idx = |n: &str| names.iter().position(|p| p == n).unwrap();
    let mut p = vec![0.0; names.len()];
    p[idx("Bmax")] = 10.0;
    p[idx("Kd")] = 2.0;
    p[idx("A0")] = 1.0;
    p[idx("k")] = 0.5;
    // Branch B (dataset_index = 1): Y = 1.0 * exp(-0.5 * 2.6137) ~ 0.2707
    let x = 2.613_705_638_88_f64;
    let y_b = model.eval(&[x], &p, 1).expect("bare branch B must evaluate");
    assert_approx_eq(y_b, (-0.5 * x).exp(), 1e-9, 1e-9, "bare branch alongside implicit branch");
    // Branch A (dataset_index = 0): implicit equation still solves cleanly.
    let y_a = model.eval(&[5.0], &p, 0).expect("implicit branch A must evaluate");
    let rhs_a = 10.0 * (5.0 - y_a) / (2.0 + 5.0 - y_a);
    assert_approx_eq(y_a, rhs_a, 1e-8, 1e-8, "implicit branch A satisfies equation");
}

#[test]
fn builtin_derived_transforms_match_formula_table_entries_and_beta_growth_name() {
    use curvebook_fit_models::list_builtin_equations;

    for meta in list_builtin_equations() {
        let Some(model) = get_builtin_model(&meta.id) else {
            continue;
        };
        let Some(formula) = builtin_equation_formula(&meta.id) else {
            continue;
        };
        let Some(transforms_text) = formula.dsl_transforms else {
            continue;
        };
        let expected_names: Vec<&str> = transforms_text
            .lines()
            .filter_map(|line| line.split_once('=').map(|(lhs, _)| lhs.trim()))
            .filter(|n| !n.is_empty())
            .collect();
        // Provide positive finite parameters so all positive-domain transforms (HalfLife, DoublingTime, EC50) emit.
        let params: Vec<f64> = (0..model.param_names().len()).map(|i| 1.0 + 0.5 * (i as f64)).collect();
        let actual: Vec<String> = model.derived_transforms(&params).into_iter().map(|d| d.name).collect();
        for exp in expected_names {
            assert!(
                actual.iter().any(|a| a == exp),
                "built-in `{}` is missing derived scalar `{exp}` listed in formulas.rs (actual: {actual:?})",
                meta.id
            );
        }
    }

    // CB-1603: beta_growth_then_decay keeps its canonical ID while its display name states it plateaus.
    let beta = get_builtin_model("beta_growth_then_decay").expect("beta_growth_then_decay");
    assert_eq!(beta.id(), "beta_growth_then_decay");
    assert!(!beta.name().to_ascii_lowercase().contains("decay"), "display name must not claim decay: {}", beta.name());
    assert!(beta.name().to_ascii_lowercase().contains("plateau"), "display name should indicate plateau: {}", beta.name());
}
