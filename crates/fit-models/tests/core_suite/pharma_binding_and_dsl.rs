use std::time::{Duration, Instant};

use curvebook_fit_models::{CompiledDslModel, EquationCategory, FitError, ParametricModel, get_builtin_model, list_builtin_equations};
use curvebook_testkit::assert_approx_eq;

fn dsl_compile(src: &str) -> CompiledDslModel {
    CompiledDslModel::compile("test_dsl", src).unwrap_or_else(|e| panic!("DSL compile failed for `{src}`: {e:?}"))
}

fn assert_dsl_compile_err(src: &str) {
    let err = CompiledDslModel::compile("bad_dsl", src);
    assert!(matches!(err, Err(FitError::DslCompileError { .. })), "expected DslCompileError for:\n{src}");
}

fn assert_grad_matches_fd(model: &dyn ParametricModel, x: &[f64], params: &[f64], ds: usize, rel_tol: f64) {
    let mut analytic = vec![0.0_f64; params.len()];
    assert!(model.grad(x, params, ds, &mut analytic), "{} grad returned false at x={x:?}, p={params:?}", model.id());
    let y0 = model.eval(x, params, ds).unwrap_or_else(|| panic!("{} eval None at x={x:?}, p={params:?}", model.id()));
    for (k, &ak) in analytic.iter().enumerate() {
        let h = if params[k] == 0.0 { 1e-6_f64 } else { 1e-6_f64 * params[k].abs() };
        let mut p_plus = params.to_vec();
        p_plus[k] += h;
        let mut p_minus = params.to_vec();
        p_minus[k] -= h;
        let fd = if params[k] == 0.0 && model.eval(x, &p_minus, ds).is_none() {
            (model.eval(x, &p_plus, ds).unwrap() - y0) / h
        } else {
            match (model.eval(x, &p_plus, ds), model.eval(x, &p_minus, ds)) {
                (Some(yp), Some(ym)) => (yp - ym) / (2.0 * h),
                (Some(yp), None) => (yp - y0) / h,
                (None, Some(ym)) => (y0 - ym) / h,
                (None, None) => panic!("{} FD eval failed both sides for param[{k}] at x={x:?}", model.id()),
            }
        };
        assert!((ak - fd).abs() <= rel_tol * fd.abs().max(1.0), "{} grad[{k}] mismatch at x={x:?}, p={params:?}: analytic={ak}, fd={fd}", model.id());
    }
}

#[test]
fn dsl_200k_flat_sum_and_50k_nested_fail_fast_without_stack_overflow() {
    let handle = std::thread::Builder::new()
        .stack_size(512 * 1024)
        .spawn(|| {
            let mut flat = String::with_capacity(800_004);
            flat.push_str("Y = 1");
            for _ in 1..200_000 {
                flat.push_str("+1");
            }
            let start = Instant::now();
            let err = CompiledDslModel::compile("flat_200k", &flat).unwrap_err();
            assert!(start.elapsed() < Duration::from_secs(2));
            assert!(err.to_string().contains("AST") || err.to_string().contains("nodes"), "{err}");

            assert_dsl_compile_err(&format!("Y = {}X{}", "(".repeat(50_000), ")".repeat(50_000)));
            assert_dsl_compile_err(&format!("Y = {}X", "-".repeat(50_000)));
            assert_dsl_compile_err(&format!("Y = {}X{}", "IF(1,".repeat(50_000), ",0)".repeat(50_000)));

            let mut scoped_sum = String::from("<A> total = 1");
            for _ in 1..2_000 {
                scoped_sum.push_str("+1");
            }
            scoped_sum.push_str("\n<A> Y = total\n<~A> Y = X");
            let scoped = dsl_compile(&scoped_sum);
            assert_eq!((scoped.eval(&[5.0], &[], 0), scoped.eval(&[5.0], &[], 1)), (Some(2000.0), Some(5.0)));
        })
        .unwrap();
    handle.join().unwrap();
}

#[test]
fn builtin_catalog_registers_new_receptor_binding_models() {
    let infos = list_builtin_equations();
    for &(id, params) in &[
        ("two_site_total_and_ns_global", &["BmaxHi", "KdHi", "BmaxLo", "KdLo", "NS", "Background"][..]),
        ("one_site_competition_ligand_depletion", &["Rt", "HotNM", "KdNM", "LogKi", "NS"][..]),
    ] {
        let info = infos.iter().find(|e| e.id == id).unwrap();
        assert_eq!(
            (info.category, info.param_names.as_slice()),
            (EquationCategory::ReceptorBinding, params.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>().as_slice())
        );
        assert!(!info.name.contains(" -- ") && get_builtin_model(id).is_some());
    }
}

#[test]
fn two_site_total_and_ns_global_eval_and_grad() {
    let model = get_builtin_model("two_site_total_and_ns_global").unwrap();
    let true_p = [120.0, 0.45, 240.0, 22.0, 0.75, 14.0];

    for &x in &[0.02, 0.25, 1.5, 12.0, 60.0] {
        assert_grad_matches_fd(model.as_ref(), &[x], &true_p, 0, 1e-6);
        assert_grad_matches_fd(model.as_ref(), &[x], &true_p, 1, 1e-6);
    }
    for (x, p) in [
        (-0.1, true_p),
        (1.0, [120.0, 0.0, 240.0, 22.0, 0.75, 14.0]),
        (1.0, [120.0, 0.45, 240.0, -1.0, 0.75, 14.0]),
        (1.0, [120.0, 0.45, 240.0, 22.0, f64::NAN, 14.0]),
    ] {
        assert!(model.eval(&[x], &p, 0).is_none());
    }
}

#[test]
fn one_site_competition_ligand_depletion_mass_balance_and_grad() {
    let model = get_builtin_model("one_site_competition_ligand_depletion").unwrap();
    let sat_depl = get_builtin_model("one_site_specific_ligand_depletion").unwrap();
    let cheng_p = get_builtin_model("one_site_fit_ki").unwrap();

    for params in [[15.0, 2.0, 1.5, -8.5, 0.15], [0.5, 1.0, 2.0, -9.0, 0.05], [200.0, 50.0, 5.0, -7.2, 0.25]] {
        let [rt, hot_nm, kd_nm, _log_ki, ns] = params;
        let (kd, ki) = (kd_nm * (1.0 + ns), 10.0_f64.powf(_log_ki + 9.0));
        for &x in &[-12.0, -10.5, -9.0, -8.0, -6.5, -4.0] {
            let y_tot = model.eval(&[x], &params, 0).unwrap();
            let r = kd_nm * (y_tot * (1.0 + ns) - ns * hot_nm) / (hot_nm - y_tot);
            let res = r + r * hot_nm / (kd + r) + r * 10.0_f64.powf(x + 9.0) / (ki + r) - rt;
            assert!(res.abs() <= 1e-10 * rt.max(1.0), "mass-balance residual={res:.3e}");
            assert_grad_matches_fd(model.as_ref(), &[x], &params, 0, 1e-6);
        }
        let y_sat_spec = sat_depl.eval(&[hot_nm], &[rt, kd_nm, ns], 0).unwrap();
        let y_sat_tot = y_sat_spec + ns * (hot_nm - y_sat_spec) / (1.0 + ns);
        // oracle: analytical zero-competitor limit reduces to saturation binding
        assert_approx_eq(model.eval(&[-18.0], &params, 0).unwrap(), y_sat_tot, 1e-10, 1e-6, "zero-competitor limit");
    }

    assert_grad_matches_fd(model.as_ref(), &[-9.0], &[0.5, 1.0, 2.0, -9.0, 0.0], 0, 1e-5);

    let tiny_rt = [1e-4, 2.0, 2.0, -8.0, 0.0];
    let top_no_depl = tiny_rt[0] * tiny_rt[1] / (tiny_rt[2] + tiny_rt[1]);
    for &x in &[-11.0, -9.0, -8.0, -7.5, -6.0, -4.0] {
        let y_cp = cheng_p.eval(&[x], &[top_no_depl, 0.0, tiny_rt[3], tiny_rt[1], tiny_rt[2]], 0).unwrap();
        // oracle: Cheng & Prusoff (1973) analytical non-depleted competition limit
        assert_approx_eq(model.eval(&[x], &tiny_rt, 0).unwrap(), y_cp, 1e-12, 1e-4, "Cheng-Prusoff limit");
    }

    // oracle: analytical Rt=0 nonspecific-only plateau
    assert_approx_eq(model.eval(&[-8.0], &[0.0, 2.0, 1.0, -8.0, 0.1], 0).unwrap(), 2.0 * 0.1 / 1.1, 1e-14, 1e-14, "Rt=0 plateau");
    assert_eq!(model.eval(&[-8.0], &[10.0, 0.0, 1.0, -8.0, 0.1], 0), Some(0.0));
    for bad in [[-0.1, 2.0, 1.0, -8.0, 0.0], [10.0, -0.1, 1.0, -8.0, 0.0], [10.0, 2.0, 0.0, -8.0, 0.0], [10.0, 2.0, 1.0, -8.0, -0.1]] {
        assert!(model.eval(&[-8.0], &bad, 0).is_none());
    }
}

#[test]
fn aud_03_16_ligand_depletion_overflow_huge_ns_and_tight_binding() {
    let total_dep = get_builtin_model("one_site_total_ligand_depletion").unwrap();
    let spec_dep = get_builtin_model("one_site_specific_ligand_depletion").unwrap();

    // oracle: Swillens (1995) quadratic mass-balance exact identity
    let expected_ovf = 8e153 * 0.5 * (3.0 - 5.0_f64.sqrt());
    let y_ovf = total_dep.eval(&[8e153], &[8e153, 8e147, 0.0, 2000.0, 0.5], 0).unwrap();
    assert!(y_ovf <= 8e153);
    assert_approx_eq(y_ovf, expected_ovf, 1e140, 1e-13, "Swillens total 8e153 overflow");

    for huge_ns in [1e150_f64, 1e300] {
        let y_ns = total_dep.eval(&[1e5], &[3200.0, 2.5e-3, huge_ns, 2000.0, 0.5], 0).unwrap();
        assert!(y_ns.is_finite() && y_ns > 0.0 && y_ns <= 1e5, "NS={huge_ns}: Y={y_ns}");
        // oracle: analytical infinite-NS saturation limit
        assert_approx_eq(y_ns, 1e5, 1e-6, 1e-12, &format!("Swillens total NS={huge_ns}"));
    }

    // oracle: Swillens (1995) tight-binding closed-form solution
    let y_tb_exact = 1e5 - 2e-6 / (1e-11 + 1e-11_f64.hypot(2e-3));
    let y_tb = total_dep.eval(&[1e5], &[1e5, 1e-17, 0.0, 2000.0, 0.5], 0).unwrap();
    assert!(y_tb < 1e5, "tight-binding must not collapse free ligand to 0");
    assert_approx_eq(y_tb, y_tb_exact, 1e-10, 1e-12, "Swillens tight-binding Kd_cpm=1e-11");

    for &(bmax, kd, ns, x) in &[(3200.0, 0.0025, 0.04, 5000.0), (500.0, 0.001, 0.0, 200.0), (1e5, 1e-17, 1.0, 1e5), (1e5, 0.01, 50.0, 2e4)] {
        let y = total_dep.eval(&[x], &[bmax, kd, ns, 2000.0, 0.5], 0).unwrap();
        let (kd_cpm, l_free) = (kd * 0.5 * 1000.0 * 2000.0, x - y);
        assert!((0.0..=x).contains(&y));
        assert_approx_eq(y, bmax * l_free / (kd_cpm + l_free) + ns * l_free, 1e-9, 1e-11, &format!("mass balance {bmax}/{kd}/{ns}/{x}"));
    }

    // oracle: Swillens (1995) specific-binding closed-form solutions
    assert_approx_eq(spec_dep.eval(&[8e153], &[8e153, 8e153, 0.0], 0).unwrap(), expected_ovf, 1e140, 1e-13, "Swillens specific overflow");
    assert_approx_eq(spec_dep.eval(&[1e5], &[1e5, 1e-11, 0.0], 0).unwrap(), y_tb_exact, 1e-10, 1e-12, "Swillens specific tight-binding");
    assert_approx_eq(spec_dep.eval(&[1e5], &[3200.0, 2500.0, 1e150], 0).unwrap(), 1.28e-145, 1e-156, 1e-12, "Swillens specific huge NS");
}

#[test]
fn allosteric_modulator_competition_handles_extreme_negative_log_alpha_and_hill_neg_slope_inf() {
    // HV-004: Ehlert (1988) allosteric competition smooth limit y -> 0.0 when log_u > 100, log_au > 100, log_alpha < -300.
    let allo_comp = get_builtin_model("allosteric_modulator_competition").unwrap();
    assert_eq!(allo_comp.eval(&[500.0], &[100.0, 0.0, -350.0, 1.0, 1.0], 0), Some(0.0));
    // When HotKdNM is tiny enough that log10(HotKdNM) - log_alpha <= 300, evaluate finite K_app accurately.
    let y_mid = allo_comp.eval(&[500.0], &[100.0, 0.0, -350.0, 1e50, 1e-300], 0).unwrap();
    // K_app = 1e-300 * 10^350 = 1e50 == HotNM, so Y = 100 * (1e50 + 1e-300) / (2e50) = 50.
    assert_approx_eq(y_mid, 50.0, 1e-12, 1e-12, "allosteric competition finite K_app at log_alpha=-350");

    // HV-252: eval_hill_binding returns Some(scale) when (c / kd)^h overflows to +Inf for h < 0.
    for id in ["allosteric_sigmoidal_kinetics", "one_site_specific_hill"] {
        let model = get_builtin_model(id).unwrap();
        assert_eq!(model.eval(&[1e-200], &[42.0, 1.0, -2.0], 0), Some(42.0), "{id} negative Hill slope +Inf ratio");
        assert_eq!(model.eval(&[1e200], &[42.0, 1.0, 2.0], 0), Some(42.0), "{id} positive Hill slope +Inf ratio");
    }
}
