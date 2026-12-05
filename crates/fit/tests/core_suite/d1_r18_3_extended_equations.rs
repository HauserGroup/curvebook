//! D1 R 4.5.2 `stats::nls` / `stats::lm` verification oracles for all 34 R18.3
//! built-in equation library additions.
//!
//! D1 Provenance:
//! - Independent reference parameter estimates, asymptotic standard errors, and
//!   residual sums of squares computed by `R 4.5.2 (2025-10-31)` `stats::nls` /
//!   `stats::lm` via `crates/fit/tests/reference/r18_3_extended_equations.R`
//!   (2026-11-23).
//! - Literature sources: Hill (1910), Gaddum (1937), Hodgkin & Huxley (1952),
//!   Arunlakshana & Schild (1959), Chadwick & Leenhouts (1973), Black & Leff (1983),
//!   Ehlert (1988), Swillens (1995), Bloomfield (2000), Limpert et al. (2001),
//!   Christopoulos & Kenakin (2002), Bevington & Robinson (2003), Motulsky &
//!   Christopoulos (2004), Gottschalk & Dunn (2005), Colquhoun (2007), Brenner (2008),
//!   Liao & Liu (2009), Sebaugh (2011).

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::excessive_precision, clippy::too_many_arguments)]

use super::common;

use curvebook_doc::{CiBound, ParameterRule, ParameterScope};
use curvebook_fit::library::pharma::kb_ci_from_pkb_ci;
use curvebook_fit::{DatasetSeries, FitStatus, NonlinearFitResult, ParametricModel, SolverConfig, get_builtin_model};
use curvebook_testkit::assert_approx_eq;
use curvebook_testkit::oracle::CaseFile;

use common::{
    assert_converged, cfg_fast, cfg_fast_rules, dataset_param_val, find_derived, find_param, find_param_ds, fit_with, linspace, param_ds_val,
    rule_const, rule_local_init, rule_per_ds, rule_shared_init, series_eval, series_xy,
};

fn load_oracles() -> CaseFile {
    CaseFile::from_json_str("crates/fit/tests/oracles/extended_equations_r452.json", include_str!("../oracles/extended_equations_r452.json"))
        .expect("valid extended_equations_r452.json")
}

fn oracle_est(oracles: &CaseFile, case_id: &str, param_key: &str) -> f64 {
    oracles.case(case_id).unwrap().assertion(&oracles.file, &format!("param.{param_key}.est")).unwrap().expected.as_finite_f64().unwrap()
}

fn logspace(exp_start: f64, exp_end: f64, n: usize) -> Vec<f64> {
    linspace(exp_start, exp_end, n).into_iter().map(|e| 10.0_f64.powf(e)).collect()
}

fn eps_vec(n: usize, amp: f64) -> Vec<f64> {
    (1..=n).map(|i| amp * (2.3 * i as f64 + 0.7).sin()).collect()
}

fn local_inits(pairs: &[(&str, f64)]) -> Vec<ParameterRule> {
    pairs.iter().map(|&(n, v)| rule_local_init(n, v)).collect()
}

fn shared_inits(pairs: &[(&str, f64)]) -> Vec<ParameterRule> {
    pairs.iter().map(|&(n, v)| rule_shared_init(n, v)).collect()
}

fn assert_fit_against_oracle(oracles: &CaseFile, case_id: &str, fit: &NonlinearFitResult) {
    let case = oracles.case(case_id).unwrap();
    oracles.assert_assertion(case_id, "rss", fit.rss);
    for assertion in &case.assertions {
        let Some(rest) = assertion.name.strip_prefix("param.") else { continue };
        let (key, is_est) = if let Some(k) = rest.strip_suffix(".est") {
            (k, true)
        } else if let Some(k) = rest.strip_suffix(".se") {
            (k, false)
        } else {
            continue;
        };
        let (name, ds) = match key.rsplit_once(".ds") {
            Some((n, idx)) => (n, Some(idx.parse::<usize>().unwrap())),
            None => (key, None),
        };
        let p = fit
            .parameters
            .iter()
            .find(|p| p.name == name && (ds.is_none() || p.dataset_index == ds))
            .unwrap_or_else(|| panic!("{case_id}: missing param `{name}` (ds={ds:?})"));
        oracles.assert_assertion(case_id, &assertion.name, if is_est { p.estimate } else { p.se });
    }
}

fn verify_fit(oracles: &CaseFile, model_id: &str, series: &[DatasetSeries], rules: Vec<ParameterRule>, profile_ci: bool) -> NonlinearFitResult {
    let model = get_builtin_model(model_id).unwrap_or_else(|| panic!("missing built-in model `{model_id}`"));
    let cfg = SolverConfig {
        parameter_rules: rules,
        max_iters: 4_000,
        compute_profile_ci: profile_ci,
        compute_prediction_bands: false,
        compute_lack_of_fit: false,
        compute_normality: false,
        interpolate_unknowns: false,
        use_simplex_warm_start: true,
        ..cfg_fast()
    };
    let fit = fit_with(model.as_ref(), series, &cfg);
    assert!(matches!(fit.status, FitStatus::Converged | FitStatus::Ambiguous), "`{model_id}`: {:?}, rss={:.6e}", fit.status, fit.rss);
    assert_fit_against_oracle(oracles, model_id, &fit);
    fit
}

fn check(oracles: &CaseFile, id: &str, xs: &[f64], ys: &[f64], rules: Vec<ParameterRule>) -> NonlinearFitResult {
    verify_fit(oracles, id, &[series_xy(0, "A", xs, ys)], rules, false)
}

#[test]
fn d1_r18_3_group1_linear_normalized_dose_response() {
    let oracles = load_oracles();
    let x_c = logspace(-3.0, 3.0, 15);
    let eps = eps_vec(x_c.len(), 0.6);

    let y1: Vec<f64> = x_c.iter().zip(&eps).map(|(&x, &e)| 100.0 * x / (2.5 + x) + e).collect();
    let f1 = check(&oracles, "agonist_vs_response_normalized", &x_c, &y1, vec![]);
    assert_approx_eq(
        find_derived(&f1, 0, "LogEC50"),
        oracle_est(&oracles, "agonist_vs_response_normalized", "EC50").log10(),
        1e-12,
        1e-7,
        "ag_norm LogEC50",
    );

    let y2: Vec<f64> = x_c.iter().zip(&eps).map(|(&x, &e)| 100.0 / (1.0 + (2.5 / x).powf(1.6)) + e).collect();
    check(&oracles, "agonist_vs_response_normalized_var", &x_c, &y2, vec![]);

    let y3: Vec<f64> = x_c.iter().zip(&eps).map(|(&x, &e)| 100.0 / (1.0 + x / 3.2) + e).collect();
    let f3 = check(&oracles, "inhibitor_vs_response_normalized", &x_c, &y3, vec![]);
    assert_approx_eq(
        find_derived(&f3, 0, "LogIC50"),
        oracle_est(&oracles, "inhibitor_vs_response_normalized", "IC50").log10(),
        1e-12,
        1e-7,
        "inh_norm LogIC50",
    );

    let y4: Vec<f64> = x_c.iter().zip(&eps).map(|(&x, &e)| 100.0 / (1.0 + (3.2 / x).powf(-1.4)) + e).collect();
    check(&oracles, "inhibitor_vs_response_normalized_var", &x_c, &y4, vec![]);
}

#[test]
fn d1_r18_3_group2_linear_special_dose_response() {
    let oracles = load_oracles();
    // 5. agonist_vs_response_5pl
    let (x5, e5, f5) = (logspace(-3.0, 3.0, 19), eps_vec(19, 0.25), 2.0_f64.powf(1.0 / 1.8) - 1.0);
    let y5: Vec<f64> = x5.iter().zip(&e5).map(|(&x, &e)| 5.0 + 90.0 / (1.0 + f5 * (1.5 / x).powf(1.3)).powf(1.8) + e).collect();
    check(
        &oracles,
        "agonist_vs_response_5pl",
        &x5,
        &y5,
        local_inits(&[("Bottom", 4.0), ("Top", 96.0), ("EC50", 1.2), ("HillSlope", 1.1), ("S", 1.5)]),
    );

    // 6. biphasic_dose_response_conc & 7. bell_shaped_dose_response_conc
    let (xb, eb) = (logspace(-4.0, 4.0, 25), eps_vec(25, 0.3));
    let yb: Vec<f64> =
        xb.iter().zip(&eb).map(|(&x, &e)| 10.0 + 90.0 * (0.4 / (1.0 + (0.05 / x).powf(1.2)) + 0.6 / (1.0 + (50.0 / x).powf(1.1))) + e).collect();
    check(
        &oracles,
        "biphasic_dose_response_conc",
        &xb,
        &yb,
        local_inits(&[("Bottom", 8.0), ("Top", 102.0), ("Frac", 0.45), ("EC50_1", 0.04), ("EC50_2", 40.0), ("nH1", 1.0), ("nH2", 1.0)]),
    );

    let ybell: Vec<f64> = xb
        .iter()
        .zip(&eb)
        .map(|(&x, &e)| 90.0 + (10.0 - 90.0) / (1.0 + (x / 0.1).powf(1.3)) + (15.0 - 90.0) * (1.0 - 1.0 / (1.0 + (x / 20.0).powf(1.1))) + e)
        .collect();
    check(
        &oracles,
        "bell_shaped_dose_response_conc",
        &xb,
        &ybell,
        local_inits(&[("Plateau1", 12.0), ("Plateau2", 18.0), ("Dip", 88.0), ("EC50_1", 0.08), ("EC50_2", 18.0), ("nH1", 1.1), ("nH2", 1.0)]),
    );

    // 8. operational_model_agonist_conc (<A> full agonist + <~A> partial agonist global split, R 4.5.2 `nls` oracle)
    let (xo, eo) = (logspace(-3.0, 2.0, 16), eps_vec(16, 0.25));
    let yo_full: Vec<f64> = xo.iter().map(|&x| 5.0 + 95.0 / (1.0 + (0.2 / x).powf(1.2))).collect();
    let yo_part: Vec<f64> = xo.iter().zip(&eo).map(|(&x, &e)| 5.0 + 95.0 / (1.0 + ((2.0 + x) / (1.5 * x)).powf(1.2)) + e).collect();
    let mut r8 = local_inits(&[("EC50", 0.2), ("KA", 1.8), ("Tau", 1.4)]);
    r8.push(rule_shared_init("Basal", 4.5));
    r8.push(rule_const("EffectMax", 100.0));
    r8.push(rule_shared_init("n", 1.15));
    let m8 = get_builtin_model("operational_model_agonist_conc").unwrap();
    let res8 = fit_with(m8.as_ref(), &[series_xy(0, "Full", &xo, &yo_full), series_xy(1, "Partial", &xo, &yo_part)], &cfg_fast_rules(r8));
    assert_converged(&res8, "operational_model_agonist_conc");
    oracles.assert_assertion("operational_model_agonist_conc", "rss", res8.rss);
    for (ds_i, pname) in [(0_usize, "Basal"), (0, "EC50"), (1, "KA"), (1, "Tau"), (1, "n")] {
        let p = find_param_ds(&res8, ds_i, pname);
        oracles.assert_assertion("operational_model_agonist_conc", &format!("param.{pname}.ds{ds_i}.est"), p.estimate);
        oracles.assert_assertion("operational_model_agonist_conc", &format!("param.{pname}.ds{ds_i}.se"), p.se);
    }

    // 9. ec50_shift_gaddum_schild_conc & 10. allosteric_ec50_shift_conc (3 datasets each)
    let (x_g, eg) = (logspace(-9.0, -4.0, 12), eps_vec(12, 0.35));
    let ds_g: Vec<DatasetSeries> = [0.0, 1e-7, 1e-6]
        .iter()
        .enumerate()
        .map(|(k, &b_conc)| {
            let ec_eff = 1e-7 * if b_conc > 0.0 { 1.0 + (b_conc * 10.0_f64.powf(7.5)).powf(1.15) } else { 1.0 };
            let sign = if (k + 1) % 2 == 0 { -1.0 } else { 1.0 };
            let y: Vec<f64> = x_g.iter().zip(&eg).map(|(&x, &e)| 5.0 + 95.0 / (1.0 + (ec_eff / x).powf(1.2)) + sign * e).collect();
            series_xy(k, &format!("B={b_conc}"), &x_g, &y)
        })
        .collect();
    let mut r9 = shared_inits(&[("Bottom", 4.0), ("Top", 98.0), ("EC50", 1.2e-7), ("HillSlope", 1.1), ("pA2", 7.3), ("SchildSlope", 1.0)]);
    r9.push(rule_per_ds("AntagConc", &[(0, 0.0), (1, 1e-7), (2, 1e-6)]));
    verify_fit(&oracles, "ec50_shift_gaddum_schild_conc", &ds_g, r9, false);

    let ds_a: Vec<DatasetSeries> = [0.0, 1e-6, 1e-5]
        .iter()
        .enumerate()
        .map(|(k, &m_conc)| {
            let ec_eff = 1e-7 * (1.0 + m_conc / 2e-6) / (1.0 + 0.1 * m_conc / 2e-6);
            let sign = if (k + 1) % 2 == 0 { -1.0 } else { 1.0 };
            let y: Vec<f64> = x_g.iter().zip(&eg).map(|(&x, &e)| 4.0 + 92.0 / (1.0 + (ec_eff / x).powf(1.1)) + sign * e).collect();
            series_xy(k, &format!("M={m_conc}"), &x_g, &y)
        })
        .collect();
    let mut r10 = shared_inits(&[("Bottom", 3.0), ("Top", 95.0), ("EC50", 1.1e-7), ("HillSlope", 1.0), ("Kb", 1.8e-6), ("alpha", 0.12)]);
    r10.push(rule_per_ds("ModConc", &[(0, 0.0), (1, 1e-6), (2, 1e-5)]));
    verify_fit(&oracles, "allosteric_ec50_shift_conc", &ds_a, r10, false);

    // 11. agonist_vs_response_ecf & 12. absolute_ic50_4pl_conc
    let (x_c, ec) = (logspace(-3.0, 3.0, 15), eps_vec(15, 0.35));
    let ec50_80 = 4.0 * (20.0_f64 / 80.0).powf(1.0 / 1.4);
    let y_ecf: Vec<f64> = x_c.iter().zip(&ec).map(|(&x, &e)| 5.0 + 95.0 / (1.0 + (ec50_80 / x).powf(1.4)) + e).collect();
    let mut r11 = local_inits(&[("Bottom", 4.0), ("Top", 98.0), ("ECF", 3.5), ("HillSlope", 1.2)]);
    r11.push(rule_const("F", 80.0));
    check(&oracles, "agonist_vs_response_ecf", &x_c, &y_ecf, r11);

    let ic_rel = 5.0 * ((50.0_f64 - 15.0) / (95.0 - 50.0)).powf(1.0 / 1.3);
    let y_abs: Vec<f64> = x_c.iter().zip(&ec).map(|(&x, &e)| 15.0 + 80.0 / (1.0 + (x / ic_rel).powf(1.3)) + e).collect();
    let mut r12 = local_inits(&[("Bottom", 14.0), ("Top", 96.0), ("IC50", 4.5), ("HillSlope", 1.2)]);
    r12.extend([rule_const("Control0", 0.0), rule_const("Control100", 100.0)]);
    let f12 = check(&oracles, "absolute_ic50_4pl_conc", &x_c, &y_abs, r12);
    assert!(find_derived(&f12, 0, "RelativeIC50") > 0.0);
}

#[test]
fn d1_r18_3_group3_mechanistic_pharmacology_and_reversed_kb_ci() {
    let oracles = load_oracles();
    // 13 & 14. operational_model_depletion_log & _conc (default_parameter_rules auto-shares!)
    let log_x = linspace(-8.0, -3.0, 14);
    let conc_x: Vec<f64> = log_x.iter().map(|&lx| 10.0_f64.powf(lx)).collect();
    let ed = eps_vec(log_x.len(), 0.3);
    let dep_ys: Vec<Vec<f64>> = [5.0, 0.8]
        .iter()
        .enumerate()
        .map(|(k, &tau)| {
            let sign = if k == 1 { -1.0 } else { 1.0 };
            conc_x.iter().zip(&ed).map(|(&a, &e)| 3.0 + 102.0 / (1.0 + ((1e-5 + a) / (tau * a)).powf(1.15)) + sign * e).collect()
        })
        .collect();

    verify_fit(
        &oracles,
        "operational_model_depletion_log",
        &[series_xy(0, "tau=5", &log_x, &dep_ys[0]), series_xy(1, "tau=0.8", &log_x, &dep_ys[1])],
        vec![],
        false,
    );
    verify_fit(
        &oracles,
        "operational_model_depletion_conc",
        &[series_xy(0, "tau=5", &conc_x, &dep_ys[0]), series_xy(1, "tau=0.8", &conc_x, &dep_ys[1])],
        vec![rule_shared_init("KA", 9e-6), rule_local_init("Tau", 2.0)],
        false,
    );

    // 15 & 16. ec50_shift_gaddum_schild_unity_log & _conc (with profile CI + reversed KB CI check)
    let (x_g, eg) = (logspace(-9.0, -4.0, 12), eps_vec(12, 0.35));
    let lx_g: Vec<f64> = x_g.iter().map(|&x| x.log10()).collect();
    let antags = [0.0, 1e-7, 1e-6];
    let su_ys: Vec<Vec<f64>> = antags
        .iter()
        .enumerate()
        .map(|(k, &b_conc)| {
            let ec_eff = 1e-7 * (1.0 + b_conc * 10.0_f64.powf(7.8));
            let sign = if (k + 1) % 2 == 0 { -1.0 } else { 1.0 };
            x_g.iter().zip(&eg).map(|(&x, &e)| 5.0 + 95.0 / (1.0 + (ec_eff / x).powf(1.2)) + sign * e).collect()
        })
        .collect();
    let ds_su_log: Vec<DatasetSeries> = (0..3).map(|k| series_xy(k, &format!("B={}", antags[k]), &lx_g, &su_ys[k])).collect();
    let ds_su_conc: Vec<DatasetSeries> = (0..3).map(|k| series_xy(k, &format!("B={}", antags[k]), &x_g, &su_ys[k])).collect();

    let fit_su_log = verify_fit(
        &oracles,
        "ec50_shift_gaddum_schild_unity_log",
        &ds_su_log,
        vec![rule_per_ds("AntagConc", &[(0, 0.0), (1, 1e-7), (2, 1e-6)])],
        true,
    );
    let kb_est = find_derived(&fit_su_log, 0, "KB");
    assert_approx_eq(
        kb_est,
        10.0_f64.powf(-oracle_est(&oracles, "ec50_shift_gaddum_schild_unity_log", "pKB")),
        1e-15,
        1e-6,
        "gs_unity_log derived KB",
    );

    let pkb_param = find_param(&fit_su_log, "pKB");
    let (kb_lo, kb_hi) = kb_ci_from_pkb_ci(pkb_param.ci_lower, pkb_param.ci_upper);
    match (pkb_param.ci_lower, pkb_param.ci_upper, kb_lo, kb_hi) {
        (CiBound::Finite(pl), CiBound::Finite(pu), CiBound::Finite(kl), CiBound::Finite(kh)) => {
            assert!(pl < pkb_param.estimate && pkb_param.estimate < pu && kl < kb_est && kb_est < kh);
            assert_approx_eq(kl, 10.0_f64.powf(-pu), 1e-20, 1e-12, "KB lower from -pKB upper");
            assert_approx_eq(kh, 10.0_f64.powf(-pl), 1e-20, 1e-12, "KB upper from -pKB lower");
        }
        other => panic!("expected finite profile CIs for pKB and KB, got {other:?}"),
    }

    verify_fit(
        &oracles,
        "ec50_shift_gaddum_schild_unity_conc",
        &ds_su_conc,
        vec![rule_shared_init("EC50", 1.1e-7), rule_per_ds("AntagConc", &[(0, 0.0), (1, 1e-7), (2, 1e-6)])],
        false,
    );

    // 17 & 18. ec50_shift_ratio_log & _conc (default_parameter_rules auto-shares!)
    let sr_ys: Vec<Vec<f64>> = [1e-7, 6.5e-7]
        .iter()
        .enumerate()
        .map(|(k, &ec_eff)| {
            let sign = if k == 1 { -1.0 } else { 1.0 };
            x_g.iter().zip(&eg).map(|(&x, &e)| 4.0 + 94.0 / (1.0 + (ec_eff / x).powf(1.25)) + sign * e).collect()
        })
        .collect();
    verify_fit(
        &oracles,
        "ec50_shift_ratio_log",
        &[series_xy(0, "Control", &lx_g, &sr_ys[0]), series_xy(1, "Shifted", &lx_g, &sr_ys[1])],
        vec![],
        false,
    );
    verify_fit(
        &oracles,
        "ec50_shift_ratio_conc",
        &[series_xy(0, "Control", &x_g, &sr_ys[0]), series_xy(1, "Shifted", &x_g, &sr_ys[1])],
        vec![],
        false,
    );
}

#[test]
fn d1_r18_3_group4_receptor_binding() {
    let oracles = load_oracles();
    // 19. one_site_total_ligand_depletion (Swillens 1995)
    let (x_cpm, e_cpm, kd_cpm) = (linspace(500.0, 15000.0, 16), eps_vec(16, 8.0), 0.0025 * 0.5 * 1000.0 * 2000.0);
    let y_cpm: Vec<f64> = x_cpm
        .iter()
        .zip(&e_cpm)
        .map(|(&x, &e)| {
            let (a, b, c) = (-1.04, kd_cpm * 1.04 + x * 1.08 + 3200.0, -x * (0.04 * kd_cpm + 0.04 * x + 3200.0));
            (-b + (b * b - 4.0 * a * c).sqrt()) / (2.0 * a) + e
        })
        .collect();
    let f19 = check(&oracles, "one_site_total_ligand_depletion", &x_cpm, &y_cpm, vec![rule_const("SpecAct", 2000.0), rule_const("Vol", 0.5)]);
    assert_approx_eq(
        find_derived(&f19, 0, "Kd_cpm"),
        oracle_est(&oracles, "one_site_total_ligand_depletion", "Kd") * 1e6,
        1e-6,
        1e-5,
        "swillens_total Kd_cpm",
    );

    // 20. two_sites_fit_logic50
    let (x_comp, e_comp) = (linspace(-11.0, -3.0, 21), eps_vec(21, 0.3));
    let y_comp: Vec<f64> = x_comp
        .iter()
        .zip(&e_comp)
        .map(|(&x, &e)| 5.0 + 95.0 * (0.35 / (1.0 + 10.0_f64.powf(x + 8.5)) + 0.65 / (1.0 + 10.0_f64.powf(x + 5.5))) + e)
        .collect();
    check(
        &oracles,
        "two_sites_fit_logic50",
        &x_comp,
        &y_comp,
        local_inits(&[("Bottom", 4.0), ("Top", 98.0), ("FractionHi", 0.4), ("LogIC50_Hi", -8.3), ("LogIC50_Lo", -5.7)]),
    );

    // 21. allosteric_modulator_competition
    let (x_mod, e_mod) = (linspace(-9.0, -3.0, 16), eps_vec(16, 0.35));
    let y_mod: Vec<f64> = x_mod
        .iter()
        .zip(&e_mod)
        .map(|(&x, &e)| {
            let u = 10.0_f64.powf(x + 6.2);
            100.0 * 3.0 / (1.0 + 2.0 * (1.0 + u) / (1.0 + 10.0_f64.powf(-0.8) * u)) + e
        })
        .collect();
    let f21 = check(&oracles, "allosteric_modulator_competition", &x_mod, &y_mod, vec![rule_const("RadioligandNM", 1.0), rule_const("HotKdNM", 2.0)]);
    assert_approx_eq(
        find_derived(&f21, 0, "Alpha"),
        10.0_f64.powf(oracle_est(&oracles, "allosteric_modulator_competition", "LogAlpha")),
        1e-12,
        1e-6,
        "allo_mod_comp Alpha",
    );
}

#[test]
fn d1_r18_3_group5_curves_and_radiobiology() {
    let oracles = load_oracles();
    // 22. two_phase_association
    let (t_a, e_a) = (linspace(0.0, 12.0, 25), eps_vec(25, 0.25));
    let y_a: Vec<f64> =
        t_a.iter().zip(&e_a).map(|(&t, &e)| 10.0 + 90.0 * (0.4 * (1.0 - (-2.5 * t).exp()) + 0.6 * (1.0 - (-0.35 * t).exp())) + e).collect();
    let f22 = check(
        &oracles,
        "two_phase_association",
        &t_a,
        &y_a,
        local_inits(&[("Y0", 9.0), ("Plateau", 98.0), ("PercentFast", 45.0), ("KFast", 2.2), ("KSlow", 0.3)]),
    );
    assert_approx_eq(
        find_derived(&f22, 0, "TauFast"),
        1.0 / oracle_est(&oracles, "two_phase_association", "KFast"),
        1e-12,
        1e-5,
        "two_phase_assoc TauFast",
    );
    assert_approx_eq(
        find_derived(&f22, 0, "HalfTimeSlow"),
        std::f64::consts::LN_2 / oracle_est(&oracles, "two_phase_association", "KSlow"),
        1e-12,
        1e-5,
        "two_phase_assoc HalfTimeSlow",
    );

    // 23. two_lines_intersection
    let (x_l, e_l) = (linspace(0.0, 10.0, 11), eps_vec(11, 0.2));
    let y_l1: Vec<f64> = x_l.iter().zip(&e_l).map(|(&x, &e)| 11.5 + 1.8 * (x - 4.2) + e).collect();
    let y_l2: Vec<f64> = x_l.iter().zip(&e_l).map(|(&x, &e)| 11.5 - 0.9 * (x - 4.2) - e).collect();
    verify_fit(&oracles, "two_lines_intersection", &[series_xy(0, "L1", &x_l, &y_l1), series_xy(1, "L2", &x_l, &y_l2)], vec![], false);

    // 24. gaussian_area & 25. lognormal_area
    let sqrt_2pi = (2.0 * std::f64::consts::PI).sqrt();
    let (x_g2, e_g2) = (linspace(-4.0, 10.0, 29), eps_vec(29, 0.08));
    let y_g2: Vec<f64> = x_g2.iter().zip(&e_g2).map(|(&x, &e)| (25.0 / (1.8 * sqrt_2pi)) * (-0.5 * ((x - 3.2) / 1.8).powi(2)).exp() + e).collect();
    check(&oracles, "gaussian_area", &x_g2, &y_g2, vec![]);

    let (x_ln, e_ln) = (linspace(0.5, 16.0, 24), eps_vec(24, 0.1));
    let y_ln: Vec<f64> = x_ln.iter().zip(&e_ln).map(|(&x, &e)| (40.0 / x) * (-0.5 * ((x / 4.5).ln() / 1.85_f64.ln()).powi(2)).exp() + e).collect();
    let f25 = check(&oracles, "lognormal_area", &x_ln, &y_ln, vec![]);
    assert_approx_eq(
        find_derived(&f25, 0, "Area"),
        oracle_est(&oracles, "lognormal_area", "A") * sqrt_2pi * oracle_est(&oracles, "lognormal_area", "GeoSD").ln(),
        1e-12,
        1e-6,
        "lognormal_area derived Area",
    );

    // 26. standard_sine_wave & 27. log_exponential_growth
    let (x_sw, e_sw) = (linspace(0.0, 12.0, 25), eps_vec(25, 0.12));
    let y_sw: Vec<f64> = x_sw.iter().zip(&e_sw).map(|(&x, &e)| 4.5 * (2.0 * std::f64::consts::PI * x / 5.2 + 0.6).sin() + e).collect();
    let f26 = check(&oracles, "standard_sine_wave", &x_sw, &y_sw, local_inits(&[("Amplitude", 4.2), ("Wavelength", 5.0), ("PhaseShift", 0.5)]));
    assert_approx_eq(
        find_derived(&f26, 0, "Frequency"),
        1.0 / oracle_est(&oracles, "standard_sine_wave", "Wavelength"),
        1e-12,
        1e-7,
        "std_sine Frequency",
    );

    let (x_eg, e_eg) = (linspace(0.0, 10.0, 15), eps_vec(15, 0.08));
    let y_eg: Vec<f64> = x_eg.iter().zip(&e_eg).map(|(&x, &e)| 1.4 + 0.32 * x + e).collect();
    let f27 = check(&oracles, "log_exponential_growth", &x_eg, &y_eg, vec![]);
    assert_approx_eq(find_derived(&f27, 0, "Y0"), oracle_est(&oracles, "log_exponential_growth", "LnY0").exp(), 1e-12, 1e-7, "log_exp_growth Y0");
    assert_approx_eq(
        find_derived(&f27, 0, "DoublingTime"),
        std::f64::consts::LN_2 / oracle_est(&oracles, "log_exponential_growth", "k"),
        1e-12,
        1e-7,
        "log_exp_growth DT",
    );

    // 28–32. 5 Linear-Quadratic variants
    let d_rad = linspace(0.0, 8.0, 17);
    let s_true: Vec<f64> = d_rad.iter().map(|&d| (-(0.25 * d + 0.04 * d * d)).exp()).collect();
    let (e04, e12, e0004) = (eps_vec(17, 0.4), eps_vec(17, 1.2), eps_vec(17, 0.004));
    for (id, ys) in [
        ("linear_quadratic_percent_surviving", s_true.iter().zip(&e04).map(|(&s, &e)| 100.0 * s + e).collect::<Vec<_>>()),
        ("linear_quadratic_number_surviving", s_true.iter().zip(&e12).map(|(&s, &e)| 250.0 * s + e).collect()),
        ("linear_quadratic_fraction_dead", s_true.iter().zip(&e0004).map(|(&s, &e)| (1.0 - s) + e).collect()),
        ("linear_quadratic_percent_dead", s_true.iter().zip(&e04).map(|(&s, &e)| 100.0 * (1.0 - s) + e).collect()),
        ("linear_quadratic_number_dead", s_true.iter().zip(&e12).map(|(&s, &e)| 250.0 * (1.0 - s) + e).collect()),
    ] {
        check(&oracles, id, &d_rad, &ys, vec![]);
    }

    // 33. boltzmann_sigmoid & 34. power_series_two_term
    let (x_v, e_v) = (linspace(-80.0, 40.0, 25), eps_vec(25, 0.25));
    let y_v: Vec<f64> = x_v.iter().zip(&e_v).map(|(&x, &e)| 2.0 + 46.0 / (1.0 + ((-22.5 - x) / 8.4).exp()) + e).collect();
    check(&oracles, "boltzmann_sigmoid", &x_v, &y_v, vec![]);

    let (x_p, e_p) = (linspace(0.5, 6.0, 20), eps_vec(20, 0.08));
    let y_p: Vec<f64> = x_p.iter().zip(&e_p).map(|(&x, &e)| 2.4 * x.powf(0.7) + 0.35 * x.powf(2.2) + e).collect();
    check(&oracles, "power_series_two_term", &x_p, &y_p, local_inits(&[("A", 2.2), ("B", 0.65), ("C", 0.3), ("D", 2.1)]));
}

#[test]
fn d1_r18_3_analytical_gradients_and_domain_guards() {
    let grad_cases: &[(&str, f64, &[f64])] = &[
        ("agonist_vs_response_normalized", 3.5, &[2.5]),
        ("agonist_vs_response_normalized_var", 3.5, &[2.5, 1.6]),
        ("inhibitor_vs_response_normalized", 3.5, &[3.2]),
        ("inhibitor_vs_response_normalized_var", 3.5, &[3.2, -1.4]),
        ("two_phase_association", 2.5, &[10.0, 100.0, 40.0, 2.5, 0.35]),
        ("log_exponential_growth", 4.0, &[1.4, 0.32]),
        ("boltzmann_sigmoid", -15.0, &[2.0, 48.0, -22.5, 8.4]),
        ("linear_quadratic_percent_surviving", 3.0, &[0.25, 0.04]),
        ("linear_quadratic_number_surviving", 3.0, &[250.0, 0.25, 0.04]),
        ("linear_quadratic_fraction_dead", 3.0, &[0.25, 0.04]),
        ("linear_quadratic_percent_dead", 3.0, &[0.25, 0.04]),
        ("linear_quadratic_number_dead", 3.0, &[250.0, 0.25, 0.04]),
        ("gaussian_area", 4.5, &[25.0, 3.2, 1.8]),
        ("standard_sine_wave", 2.3, &[4.5, 5.2, 0.6]),
        ("two_lines_intersection", 7.0, &[4.2, 11.5, 1.8]),
    ];
    for &(id, x, params) in grad_cases {
        let m = get_builtin_model(id).unwrap();
        let mut g = vec![0.0; params.len()];
        assert!(m.grad(&[x], params, 0, &mut g), "{id} grad() returned false");
        for k in 0..params.len() {
            let h = 1e-6 * params[k].abs().max(1.0);
            let (mut p_hi, mut p_lo) = (params.to_vec(), params.to_vec());
            p_hi[k] += h;
            p_lo[k] -= h;
            let fd = (m.eval(&[x], &p_hi, 0).unwrap() - m.eval(&[x], &p_lo, 0).unwrap()) / (2.0 * h);
            assert_approx_eq(g[k], fd, 1e-7, 1e-6, &format!("{id} grad[{k}] vs FD"));
        }
    }

    let none_cases: &[(&str, f64, &[f64])] = &[
        ("power_series_two_term", 0.0, &[1.0, -0.5, 1.0, 1.0]),
        ("power_series_two_term", -2.0, &[1.0, 0.5, 1.0, 2.0]),
        ("power_series_two_term", f64::NAN, &[1.0, 1.0, 1.0, 2.0]),
        ("gaussian_area", 1.0, &[10.0, 0.0, 0.0]),
        ("gaussian_area", 1.0, &[10.0, 0.0, -1.0]),
        ("lognormal_area", 0.0, &[10.0, 2.0, 1.5]),
        ("lognormal_area", 1.0, &[10.0, 2.0, 1.0]),
        ("standard_sine_wave", 1.0, &[1.0, 0.0, 0.0]),
        ("boltzmann_sigmoid", 0.0, &[0.0, 1.0, 0.0, 0.0]),
    ];
    for &(id, x, params) in none_cases {
        assert!(get_builtin_model(id).unwrap().eval(&[x], params, 0).is_none(), "{id}({x}, {params:?}) expected None");
    }
    assert_approx_eq(
        get_builtin_model("power_series_two_term").unwrap().eval(&[-2.0], &[1.0, 3.0, 2.0, 2.0], 0).unwrap(),
        0.0,
        1e-12,
        1e-12,
        "X<0 integer exponents",
    );

    let (open_lo, open_hi) = kb_ci_from_pkb_ci(CiBound::Open, CiBound::Finite(8.0));
    assert_eq!(open_hi, CiBound::Open);
    assert!(matches!(open_lo, CiBound::Finite(v) if (v - 1e-8).abs() < 1e-18));
}

fn check_grad_vs_fd_general(model: &dyn ParametricModel, x: f64, params: &[f64], ds: usize, one_sided_pos: &[usize], rel_tol: f64) {
    let mut grad = vec![0.0; params.len()];
    assert!(model.grad(&[x], params, ds, &mut grad), "{} grad() returned false", model.id());
    for k in 0..params.len() {
        let fd = if one_sided_pos.contains(&k) {
            let h = 1e-12;
            let mut p_hi = params.to_vec();
            p_hi[k] += h;
            (model.eval(&[x], &p_hi, ds).unwrap() - model.eval(&[x], params, ds).unwrap()) / h
        } else {
            let h = 1e-6 * params[k].abs().max(1e-8);
            let (mut p_hi, mut p_lo) = (params.to_vec(), params.to_vec());
            p_hi[k] += h;
            p_lo[k] -= h;
            (model.eval(&[x], &p_hi, ds).unwrap() - model.eval(&[x], &p_lo, ds).unwrap()) / (2.0 * h)
        };
        assert_approx_eq(grad[k], fd, 1e-6, rel_tol, &format!("{} grad[{k}]", model.id()));
    }
}

#[test]
fn aud_03_13_40_41_gaddum_schild_grad_domain_guards_and_allosteric_limits() {
    // AUD-03-13: exact analytical gradient at AntagConc == 0.0 and simplex-disabled escape.
    let (u_log, u_conc, s_conc) = (
        get_builtin_model("ec50_shift_gaddum_schild_unity_log").unwrap(),
        get_builtin_model("ec50_shift_gaddum_schild_unity_conc").unwrap(),
        get_builtin_model("ec50_shift_gaddum_schild_conc").unwrap(),
    );
    let (exp_ul, exp_sc) = (-90.0 * 0.25 * 1.2 * 10.0_f64.powf(7.8), -90.0 * 0.25 * 1.2 * 10.0_f64.powf(7.5));
    for (m, x0, p0, x1, p1, a_idx, exp_da) in [
        (u_log.as_ref(), -7.0, &[5.0, 95.0, -7.0, 1.2, 7.8, 0.0][..], -6.5, &[5.0, 95.0, -7.0, 1.2, 7.8, 1e-7][..], 5, exp_ul),
        (u_conc.as_ref(), 1e-7, &[5.0, 95.0, 1e-7, 1.2, 7.8, 0.0], 3e-7, &[5.0, 95.0, 1e-7, 1.2, 7.8, 1e-7], 5, exp_ul),
        (s_conc.as_ref(), 1e-7, &[5.0, 95.0, 1e-7, 1.2, 7.5, 1.0, 0.0], 3e-7, &[5.0, 95.0, 1e-7, 1.2, 7.5, 1.15, 1e-7], 6, exp_sc),
    ] {
        let mut g = vec![0.0; p0.len()];
        assert!(m.grad(&[x0], p0, 0, &mut g));
        assert_approx_eq(g[a_idx], exp_da, 1e-3, 1e-12, m.id());
        check_grad_vs_fd_general(m, x0, p0, 0, &[a_idx], 1e-4);
        check_grad_vs_fd_general(m, x1, p1, 0, &[], 1e-6);
    }
    let mut g_sc = vec![0.0; 7];
    assert!(!s_conc.grad(&[1e-7], &[5.0, 95.0, 1e-7, 1.2, 7.5, 0.5, 0.0], 0, &mut g_sc));
    assert!(s_conc.grad(&[1e-7], &[5.0, 95.0, 1e-7, 1.2, 7.5, 1.5, 0.0], 0, &mut g_sc) && g_sc[6] == 0.0);

    let log_xs = linspace(-9.0, -3.0, 15);
    let cfg_esc = SolverConfig {
        use_simplex_warm_start: false,
        parameter_rules: vec![
            rule_const("Bottom", 5.0),
            rule_const("Top", 95.0),
            rule_const("LogEC50", -7.0),
            rule_const("HillSlope", 1.2),
            rule_const("pKB", 7.8),
        ],
        ..cfg_fast()
    };
    let fit_esc = fit_with(u_log.as_ref(), &[series_eval(u_log.as_ref(), 0, "UnknownB", &log_xs, &[5.0, 95.0, -7.0, 1.2, 7.8, 5e-7])], &cfg_esc);
    assert_converged(&fit_esc, "GaddumSchildUnity escape from AntagConc=0");
    assert_approx_eq(param_ds_val(&fit_esc, 0, "AntagConc"), 5e-7, 1e-13, 1e-6, "recovered AntagConc");

    // AUD-03-40: LinearDoseResponse, GaddumSchild, and EnzymeInhibition domain guards & default_bounds.
    for (id, sat) in [("agonist_vs_response_4pl", 100.0), ("inhibitor_vs_response_4pl", 0.0)] {
        let m = get_builtin_model(id).unwrap();
        for (x, p) in [
            (1.0, [0.0, 100.0, f64::NAN, 1.0]),
            (1.0, [0.0, 100.0, 1.0, f64::NAN]),
            (1.0, [f64::NAN, 100.0, 1.0, 1.0]),
            (f64::NAN, [0.0, 100.0, 1.0, 1.0]),
        ] {
            assert!(m.eval(&[x], &p, 0).is_none());
        }
        assert_eq!(m.eval(&[1e200], &[0.0, 100.0, 1e-200, 10.0], 0), Some(sat));
    }
    let gs = get_builtin_model("ec50_shift_gaddum_schild").unwrap();
    for p in [[0.0, 100.0, -7.0, 1.0, 7.0, 1.0, -5.0], [0.0, 100.0, -7.0, 1.0, f64::NAN, 1.0, 0.0], [0.0, 100.0, -7.0, 1.0, 7.0, 1.0, f64::NAN]] {
        assert!(gs.eval(&[-7.0], &p, 0).is_none());
    }
    assert_eq!((gs.default_bounds()[5].0, gs.default_bounds()[6].0), (Some(1e-4), Some(0.0)));
    for (id, valid, neg_i) in [
        ("competitive_inhibition", &[100.0, 5.0, 1.0, 2.0][..], &[100.0, 5.0, 1.0, -2.0][..]),
        ("noncompetitive_inhibition", &[100.0, 5.0, 1.0, 2.0], &[100.0, 5.0, 1.0, -2.0]),
        ("uncompetitive_inhibition", &[100.0, 5.0, 1.0, 2.0], &[100.0, 5.0, 1.0, -2.0]),
        ("mixed_model_inhibition", &[100.0, 5.0, 1.0, 2.0, 2.0], &[100.0, 5.0, 1.0, 2.0, -2.0]),
    ] {
        let m = get_builtin_model(id).unwrap();
        assert!(m.eval(&[2.5], valid, 0).is_some() && m.eval(&[2.5], neg_i, 0).is_none() && m.eval(&[5.0], neg_i, 0).is_none());
        let mut with_nan = valid.to_vec();
        with_nan[0] = f64::NAN;
        assert!(m.eval(&[2.5], &with_nan, 0).is_none());
        let b = m.default_bounds();
        assert!(b[0].0 == Some(0.0) && b[1].0.is_some_and(|v| v > 0.0) && b[2].0.is_some_and(|v| v > 0.0) && b.last().unwrap().0 == Some(0.0));
    }

    // AUD-03-41: AllostericModulatorCompetition extreme LogAlpha regimes.
    let allo = get_builtin_model("allosteric_modulator_competition").unwrap();
    let (y0, hot, kd) = (1000.0_f64, 2.0, 1.0);
    for (lbl, x, log_kb, log_a, expected, atol) in [
        ("NAM log_u=10", 4.0, -6.0, -320.0, y0 * (hot + kd) / (hot + kd * (1.0 + 1e10)), 1e-18),
        ("NAM log_u=-2", -8.0, -6.0, -320.0, y0 * (hot + kd) / (hot + kd * 1.01), 1e-12),
        ("PAM log_u=10", 4.0, -6.0, 320.0, y0 * (hot + kd) / hot, 1e-10),
        ("PAM both>100", 120.0, 0.0, 350.0, y0 * (hot + kd) / hot, 1e-10),
    ] {
        assert_approx_eq(allo.eval(&[x], &[y0, log_kb, log_a, hot, kd], 0).unwrap(), expected, atol, 1e-12, lbl);
    }
}

#[test]
fn aud_03_27_default_parameter_rules_global_and_ecf() {
    let m1 = get_builtin_model("one_site_total_and_ns_global").unwrap();
    let (xs1, p1) = ([0.25, 0.5, 1.0, 2.0, 4.0, 8.0, 16.0, 32.0], [1800.0, 3.5, 42.0, 85.0]);
    let fit1 = fit_with(m1.as_ref(), &[series_eval(m1.as_ref(), 0, "Total", &xs1, &p1), series_eval(m1.as_ref(), 1, "NS", &xs1, &p1)], &cfg_fast());
    assert_converged(&fit1, "one_site_total_and_ns_global default rules");
    assert_eq!(fit1.k_free, 4);
    for (ds, name, exp, atol) in [(0, "Bmax", p1[0], 1e-4), (0, "Kd", p1[1], 1e-5), (1, "NS", p1[2], 1e-5), (1, "Background", p1[3], 1e-4)] {
        assert_approx_eq(dataset_param_val(&fit1, ds, name), exp, atol, 1e-5, name);
    }

    let m2 = get_builtin_model("two_site_total_and_ns_global").unwrap();
    let (xs2, p2) = ([0.05, 0.15, 0.4, 1.0, 2.5, 6.0, 15.0, 35.0, 80.0, 160.0], [120.0, 0.45, 240.0, 22.0, 0.75, 14.0]);
    let fit2 = fit_with(m2.as_ref(), &[series_eval(m2.as_ref(), 0, "Total", &xs2, &p2), series_eval(m2.as_ref(), 1, "NS", &xs2, &p2)], &cfg_fast());
    assert_converged(&fit2, "two_site_total_and_ns_global default rules");
    assert_eq!(fit2.k_free, 6);
    assert_approx_eq(dataset_param_val(&fit2, 1, "NS"), p2[4], 1e-5, 1e-5, "global2 NS");
    assert_approx_eq(dataset_param_val(&fit2, 1, "Background"), p2[5], 1e-4, 1e-5, "global2 Background");

    let lx = linspace(-9.0, -3.5, 12);
    let cx: Vec<f64> = lx.iter().map(|&v| 10.0_f64.powf(v)).collect();
    let (true_log_kb, true_log_alpha) = (2e-6_f64.log10(), 0.1_f64.log10());
    let allo_log_checks = [("LogKB", true_log_kb, 1e-5, 1e-5), ("Logalpha", true_log_alpha, 1e-5, 1e-5)];
    for (id, xs, p_base, rule_name, concs, checks) in [
        (
            "ec50_shift_gaddum_schild",
            lx.as_slice(),
            [5.0, 95.0, -7.0, 1.1, 7.5, 1.15],
            "AntagConc",
            &[0.0, 1e-7, 1e-6][..],
            &[("pA2", 7.5, 1e-4, 1e-4)][..],
        ),
        (
            "ec50_shift_gaddum_schild_conc",
            cx.as_slice(),
            [5.0, 95.0, 1e-7, 1.1, 7.5, 1.15],
            "AntagConc",
            &[0.0, 1e-7, 1e-6],
            &[("pA2", 7.5, 1e-4, 1e-4)],
        ),
        (
            "allosteric_ec50_shift",
            lx.as_slice(),
            [4.0, 96.0, -7.0, 1.1, true_log_kb, true_log_alpha],
            "ModConc",
            &[0.0, 1e-6, 1e-5, 1e-4],
            &allo_log_checks[..],
        ),
        (
            "allosteric_ec50_shift_conc",
            cx.as_slice(),
            [4.0, 96.0, 1e-7, 1.1, 2e-6, 0.1],
            "ModConc",
            &[0.0, 1e-6, 1e-5, 1e-4],
            &[("Kb", 2e-6, 1e-10, 1e-4), ("alpha", 0.1, 1e-4, 1e-4)],
        ),
    ] {
        let m = get_builtin_model(id).unwrap();
        let ds: Vec<_> = concs
            .iter()
            .enumerate()
            .map(|(k, &c)| series_eval(m.as_ref(), k, &format!("C={c}"), xs, &[p_base[0], p_base[1], p_base[2], p_base[3], p_base[4], p_base[5], c]))
            .collect();
        let per_ds: Vec<(usize, f64)> = concs.iter().copied().enumerate().collect();
        let fit = fit_with(m.as_ref(), &ds, &cfg_fast_rules(vec![rule_per_ds(rule_name, &per_ds)]));
        assert_converged(&fit, id);
        assert_eq!(fit.k_free, 6, "{id} k_free");
        for &(pname, exp, atol, rtol) in checks {
            assert_approx_eq(param_ds_val(&fit, 0, pname), exp, atol, rtol, &format!("{id} {pname}"));
        }
    }

    for (id, xs, true_mid, pname) in
        [("log_agonist_vs_response_ecf", lx.as_slice(), -7.0, "LogECF"), ("agonist_vs_response_ecf", cx.as_slice(), 1e-7, "ECF")]
    {
        let m = get_builtin_model(id).unwrap();
        assert!(
            m.default_parameter_rules(&[])
                .iter()
                .any(|r| r.name == "F" && matches!(r.scope, ParameterScope::Constant(v) if (v - 50.0).abs() < 1e-12))
        );
        let fit = fit_with(m.as_ref(), &[series_eval(m.as_ref(), 0, id, xs, &[5.0, 95.0, true_mid, 1.3, 50.0])], &cfg_fast());
        assert_converged(&fit, id);
        assert_eq!(fit.k_free, 4);
        assert_approx_eq(param_ds_val(&fit, 0, pname), true_mid, 1e-12, 1e-5, &format!("{id} {pname}"));
    }
}
