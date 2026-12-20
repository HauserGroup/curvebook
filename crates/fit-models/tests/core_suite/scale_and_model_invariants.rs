use std::collections::HashMap;

use curvebook_fit_models::{CompiledDslModel, DataPoint, ParametricModel, builtin_equation_formula, get_builtin_model};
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
    // HV-338: oracle — analytical inverse of Langmuir binding Y = Bmax * X / (Kd + X) at Y = 0.5 * Bmax is X = Kd.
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
    // HV-434: oracle — Ec50ShiftRatio::eval on dataset 0 (Control) vs dataset 1 (Shifted).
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
    // HV-435: oracle — BetaGrowthDecay::eval (Yin et al., 2003) returns 0 for X <= 0 and Ym for X >= te.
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
    // HV-437: ec50_shift_gaddum_schild (log_x == true) emits EC50 and Span.
    let gs = get_builtin_model("ec50_shift_gaddum_schild").expect("gaddum_schild");
    let gs_d = derived_map(gs.as_ref(), &[10.0, 90.0, -7.0, 1.2, 8.0, 1.1, 1e-8]);
    assert_approx_eq(gs_d["EC50"], 1e-7, 1e-18, 1e-12, "GaddumSchild EC50");
    assert_approx_eq(gs_d["Span"], 80.0, 1e-12, 1e-12, "GaddumSchild Span");

    // HV-464(1): bell_shaped_dose_response emits EC50_1 and EC50_2.
    let bell = get_builtin_model("bell_shaped_dose_response").expect("bell_shaped");
    let bell_d = derived_map(bell.as_ref(), &[10.0, 15.0, 95.0, -8.0, -5.0, 1.0, 1.0]);
    assert_approx_eq(bell_d["EC50_1"], 1e-8, 1e-20, 1e-12, "BellShaped EC50_1");
    assert_approx_eq(bell_d["EC50_2"], 1e-5, 1e-17, 1e-12, "BellShaped EC50_2");

    // HV-464(2): biphasic_dose_response emits EC50_1, EC50_2, and Span.
    let biph = get_builtin_model("biphasic_dose_response").expect("biphasic");
    let biph_d = derived_map(biph.as_ref(), &[5.0, 105.0, 0.4, -9.0, -6.0, 1.0, 1.5]);
    assert_approx_eq(biph_d["EC50_1"], 1e-9, 1e-21, 1e-12, "Biphasic EC50_1");
    assert_approx_eq(biph_d["EC50_2"], 1e-6, 1e-18, 1e-12, "Biphasic EC50_2");
    assert_approx_eq(biph_d["Span"], 100.0, 1e-12, 1e-12, "Biphasic Span");

    // HV-464(3): log_agonist_vs_response_ecf emits ECF, LogEC50, EC50, and Span matching eval().
    let ecf_m = get_builtin_model("log_agonist_vs_response_ecf").expect("log_agonist_ecf");
    let ecf_p = [10.0, 110.0, -6.0, 2.0, 80.0];
    let ecf_d = derived_map(ecf_m.as_ref(), &ecf_p);
    assert_approx_eq(ecf_d["ECF"], 1e-6, 1e-18, 1e-12, "EcF ECF");
    assert_approx_eq(ecf_d["Span"], 100.0, 1e-12, 1e-12, "EcF Span");
    let y_at_ec50 = ecf_m.eval(&[ecf_d["LogEC50"]], &ecf_p, 0).expect("eval at derived LogEC50");
    assert_approx_eq(y_at_ec50, 60.0, 1e-12, 1e-12, "eval(LogEC50) == midpoint");
    assert_approx_eq(ecf_d["EC50"], 10.0_f64.powf(ecf_d["LogEC50"]), 1e-18, 1e-12, "EcF EC50 == 10^LogEC50");

    // HV-464(4): absolute_ic50_4pl emits IC50, LogRelativeIC50, RelativeIC50, and Span matching eval().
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
    // HV-438: verify scale-preserving seeds at X span = 1e-6 and Y scale = 1e-12 (no .max(1.0) collapse).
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
    // HV-468: sub-unit Y (1e-6), millisecond X (1e-3), femtomolar Kd (1e-14), and narrow log-X window.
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
    // HV-667 & HV-668 end-to-end through CompiledDslModel::initial_guess.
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
