//! Independent non-NIST equation and result-sheet checks (`reference/non_nist_fits.py`,
//! `reference/d1_extended_fit_oracles.R`, `reference/builtin_models_and_weighting_oracles.R`).

use std::f64::consts::{E, FRAC_PI_2, LN_2};

use curvebook_doc::{NonlinearFitSpec, ResultCell, ResultSheet, ResultStatus, WeightingScheme};
use curvebook_fit::get_builtin_model;
use curvebook_testkit::assert_approx_eq;
use curvebook_testkit::oracle::{ActualValue, CaseFile};

use crate::common::{cell_num, exec_nl, find_tab, nl_fast, rule_const, rule_local_init, tab_row, xy_sheet_single};

const PREDICTION_ABS_TOL: f64 = 2e-13;

type PredCase<'a> = (&'a str, &'a [f64], &'a [(f64, f64)]);

fn load_mpmath_oracles() -> CaseFile {
    CaseFile::from_json_str("crates/fit/tests/oracles/non_nist_fitting_mpmath.json", include_str!("../oracles/non_nist_fitting_mpmath.json"))
        .expect("valid non_nist_fitting_mpmath.json")
}

fn load_r452_oracles() -> CaseFile {
    CaseFile::from_json_str("crates/fit/tests/oracles/non_nist_fitting.json", include_str!("../oracles/non_nist_fitting.json"))
        .expect("valid non_nist_fitting.json")
}

fn load_builtin_weighting_oracles() -> CaseFile {
    CaseFile::from_json_str(
        "crates/fit/tests/oracles/builtin_models_and_weighting_oracles.json",
        include_str!("../oracles/builtin_models_and_weighting_oracles.json"),
    )
    .expect("valid builtin_models_and_weighting_oracles.json")
}

#[test]
fn built_in_predictions_match_analytical_references() {
    let cases: &[PredCase<'_>] = &[
        (
            "log_gaussian",
            &[10.0, 8.0, 2.0],
            &[(2.0, 10.0 / (E * E)), (4.0, 10.0 / E.sqrt()), (8.0, 10.0), (16.0, 10.0 / E.sqrt()), (32.0, 10.0 / (E * E))],
        ),
        ("weibull_peak", &[12.0, 3.0, 2.0], &[(0.0, 0.0), (1.5, 4.0 / E.sqrt().sqrt()), (3.0, 8.0 / E), (6.0, 16.0 / E.powi(4))]),
        ("damped_sine_wave", &[8.0, LN_2, 4.0, FRAC_PI_2], &[(0.0, 8.0), (1.0, 0.0), (2.0, -2.0), (3.0, 0.0), (4.0, 0.5)]),
        ("hinge_smooth_hyperbolic", &[5.0, 2.0, 1.0, 3.0, 4.0], &[(-1.0, 0.0), (2.0, 5.0), (5.0, 12.0)]),
        ("one_site_specific_hill", &[40.0, 2.0, 2.0], &[(0.0, 0.0), (1.0, 8.0), (2.0, 20.0), (4.0, 32.0)]),
        ("kcat_enzyme_kinetics", &[6.0, 4.0, 3.0], &[(0.0, 0.0), (2.0, 6.0), (4.0, 9.0), (12.0, 13.5)]),
        ("substrate_inhibition", &[45.0, 2.0, 8.0], &[(0.0, 0.0), (2.0, 20.0), (4.0, 22.5), (8.0, 20.0), (16.0, 14.4)]),
        ("morrison_tight_binding_ki", &[75.0, 5.0, 1.0, 4.0, 4.0], &[(0.0, 75.0), (1.5, 60.0), (4.5, 37.5), (12.0, 15.0)]),
    ];
    for &(model_id, params, points) in cases {
        let model = get_builtin_model(model_id).unwrap();
        for &(x, expected) in points {
            assert_approx_eq(model.eval(&[x], params, 0).unwrap(), expected, PREDICTION_ABS_TOL, 0.0, &format!("{model_id} x={x}"));
        }
    }
}

fn gof_val(result: &ResultSheet, row_label: &str) -> f64 {
    cell_num(&tab_row(result, "nonlinear_gof", row_label)[0])
}

fn assert_params_and_preds_oracle(result: &ResultSheet, oracles: &CaseFile, case_id: &str, param_names: &[&str]) {
    assert_eq!(result.status, ResultStatus::UpToDate);
    for &name in param_names {
        let row = tab_row(result, "nonlinear_parameters", name);
        oracles.assert_assertion(case_id, &format!("param.{name}.est"), cell_num(&row[0]));
        oracles.assert_assertion(case_id, &format!("param.{name}.se"), cell_num(&row[1]));
    }
    let res_tab = find_tab(result, "nonlinear_residuals");
    let fitted: Vec<f64> = res_tab.rows.iter().map(|r| cell_num(&r[0])).collect();
    oracles.assert_assertion(case_id, "fitted", ActualValue::from(fitted));
}

#[test]
fn noisy_weighted_gaussian_matches_independent_fit_and_report() {
    let oracles = load_mpmath_oracles();
    let case_id = "weighted_gaussian_inverse_x2";
    let case = oracles.case(case_id).unwrap();
    let xs = case.input_f64_vec(&oracles.file, "x").unwrap();
    let ys = case.input_f64_vec(&oracles.file, "y").unwrap();
    let sheet = xy_sheet_single("fit-oracle-data", "Fit oracle data", "Y", &xs, &ys);
    let nl = NonlinearFitSpec {
        weighting: WeightingScheme::InverseX2,
        parameter_rules: [("Baseline", 2.0), ("Amplitude", 8.0), ("Mean", 5.0), ("SD", 1.5)]
            .into_iter()
            .map(|(n, s)| rule_local_init(n, s))
            .collect(),
        ..nl_fast("gaussian_baseline")
    };
    let result = exec_nl(&sheet, nl);
    assert_params_and_preds_oracle(&result, &oracles, case_id, &["Baseline", "Amplitude", "Mean", "SD"]);
    oracles.assert_assertion(case_id, "df", gof_val(&result, "Degrees of Freedom"));
    oracles.assert_assertion(case_id, "rss", gof_val(&result, "Sum of Squares (RSS)"));
    oracles.assert_assertion(case_id, "weighted_ss", gof_val(&result, "Weighted Sum of Squares"));
    oracles.assert_assertion(case_id, "weighted_ss", result.lookup_scalar("Weighted SS", None).unwrap());
}

#[test]
fn fixed_knot_segmental_fit_matches_independent_fit_and_report() {
    let oracles = load_mpmath_oracles();
    let case_id = "fixed_knot_segmental_linear";
    let case = oracles.case(case_id).unwrap();
    let xs = case.input_f64_vec(&oracles.file, "x").unwrap();
    let ys = case.input_f64_vec(&oracles.file, "y").unwrap();
    let x0 = case.setting_f64(&oracles.file, "x0").unwrap();
    let sheet = xy_sheet_single("fit-oracle-data", "Fit oracle data", "Y", &xs, &ys);
    let result = exec_nl(&sheet, NonlinearFitSpec { parameter_rules: vec![rule_const("X0", x0)], ..nl_fast("segmental_linear") });
    assert_params_and_preds_oracle(&result, &oracles, case_id, &["Intercept1", "Slope1", "Slope2"]);
    let knot_row = tab_row(&result, "nonlinear_parameters", "X0 (Constant)");
    oracles.assert_assertion(case_id, "x0", cell_num(&knot_row[0]));
    assert_eq!((&knot_row[1], &knot_row[2]), (&ResultCell::Empty, &ResultCell::Text("Fixed".to_owned())));
    oracles.assert_assertion(case_id, "df", gof_val(&result, "Degrees of Freedom"));
    oracles.assert_assertion(case_id, "rss", gof_val(&result, "Sum of Squares (RSS)"));
}

#[test]
fn r_4_5_2_noisy_oracles_exponential_growth_hill_mixed_inhibition_and_lq_survival() {
    use curvebook_doc::{AnalysisKind, AnalysisSpec, ParameterRule, ParameterScope, SheetId};
    use curvebook_fit::{HookContext, execute_nonlinear_analysis};

    use crate::common::{rule_shared_bounds, xy_sheet};

    let oracles = load_r452_oracles();

    // 1. exponential_growth: Y = Y0 * exp(k * X)
    let c_eg = oracles.case("exponential_growth_noisy").unwrap();
    let t_eg = c_eg.input_f64_vec(&oracles.file, "x").unwrap();
    let e_eg = c_eg.input_f64_vec(&oracles.file, "eps").unwrap();
    let y_eg: Vec<f64> = t_eg.iter().zip(e_eg).map(|(&t, e)| 2.5 * (0.45 * t).exp() + e).collect();
    let res_eg = exec_nl(&xy_sheet_single("eg", "ExpGrowth", "Y", &t_eg, &y_eg), nl_fast("exponential_growth"));
    assert_eq!(res_eg.status, ResultStatus::UpToDate);
    oracles.assert_case(
        "exponential_growth_noisy",
        &[
            ("param.Y0.est", ActualValue::from(cell_num(&tab_row(&res_eg, "nonlinear_parameters", "Y0")[0]))),
            ("param.Y0.se", ActualValue::from(cell_num(&tab_row(&res_eg, "nonlinear_parameters", "Y0")[1]))),
            ("param.k.est", ActualValue::from(cell_num(&tab_row(&res_eg, "nonlinear_parameters", "k")[0]))),
            ("param.k.se", ActualValue::from(cell_num(&tab_row(&res_eg, "nonlinear_parameters", "k")[1]))),
            ("df", ActualValue::from(gof_val(&res_eg, "Degrees of Freedom"))),
            ("rss", ActualValue::from(gof_val(&res_eg, "Sum of Squares (RSS)"))),
            ("doubling_time", ActualValue::from(LN_2 / res_eg.lookup_scalar("k", Some(0)).unwrap())),
        ],
    );

    // 2. one_site_specific_hill: Y = Bmax * X^h / (Kd^h + X^h)
    let c_hill = oracles.case("one_site_specific_hill_noisy").unwrap();
    let c_vals = c_hill.input_f64_vec(&oracles.file, "x").unwrap();
    let e_hill = c_hill.input_f64_vec(&oracles.file, "eps").unwrap();
    let y_hill: Vec<f64> = c_vals.iter().zip(e_hill).map(|(&c, e)| 140.0 * c.powf(1.65) / (4.2_f64.powf(1.65) + c.powf(1.65)) + e).collect();
    let res_hill = exec_nl(&xy_sheet_single("hill", "HillBinding", "Y", &c_vals, &y_hill), nl_fast("one_site_specific_hill"));
    assert_eq!(res_hill.status, ResultStatus::UpToDate);
    oracles.assert_case(
        "one_site_specific_hill_noisy",
        &[
            ("param.Bmax.est", ActualValue::from(cell_num(&tab_row(&res_hill, "nonlinear_parameters", "Bmax")[0]))),
            ("param.Bmax.se", ActualValue::from(cell_num(&tab_row(&res_hill, "nonlinear_parameters", "Bmax")[1]))),
            ("param.Kd.est", ActualValue::from(cell_num(&tab_row(&res_hill, "nonlinear_parameters", "Kd")[0]))),
            ("param.Kd.se", ActualValue::from(cell_num(&tab_row(&res_hill, "nonlinear_parameters", "Kd")[1]))),
            ("param.h.est", ActualValue::from(cell_num(&tab_row(&res_hill, "nonlinear_parameters", "h")[0]))),
            ("param.h.se", ActualValue::from(cell_num(&tab_row(&res_hill, "nonlinear_parameters", "h")[1]))),
            ("df", ActualValue::from(gof_val(&res_hill, "Degrees of Freedom"))),
            ("rss", ActualValue::from(gof_val(&res_hill, "Sum of Squares (RSS)"))),
        ],
    );

    // 3. mixed_model_inhibition (global fit across 4 inhibitor concentrations I = 0, 2, 6, 15 via ColumnTitleValue)
    let c_mix = oracles.case("mixed_model_inhibition_global").unwrap();
    let s_mix = c_mix.input_f64_vec(&oracles.file, "s").unwrap();
    let i_concs = c_mix.input_f64_vec(&oracles.file, "i_concs").unwrap();
    let base_err = c_mix.input_f64_vec(&oracles.file, "base_err").unwrap();
    let scales = c_mix.input_f64_vec(&oracles.file, "scales").unwrap();
    let mix_cols: Vec<Vec<f64>> = i_concs
        .iter()
        .zip(scales)
        .map(|(&ic, sc)| {
            s_mix.iter().zip(&base_err).map(|(&s, &eb)| (115.0 * s) / (5.5 * (1.0 + ic / 4.0) + s * (1.0 + ic / (3.2 * 4.0))) + eb * sc).collect()
        })
        .collect();
    let mix_sheet = xy_sheet(
        "sheet-mixed",
        "Mixed Model Inhibition",
        &s_mix,
        &[("0.0 uM", &mix_cols[0]), ("2.0 uM", &mix_cols[1]), ("6.0 uM", &mix_cols[2]), ("15.0 uM", &mix_cols[3])],
    );
    let mix_nl = NonlinearFitSpec {
        parameter_rules: vec![
            rule_shared_bounds("Vmax", Some(110.0), Some(1e-6), None),
            rule_shared_bounds("Km", Some(5.0), Some(1e-6), None),
            rule_shared_bounds("Ki", Some(4.0), Some(1e-6), None),
            rule_shared_bounds("Alpha", Some(3.0), Some(1e-6), None),
            ParameterRule {
                name: "I".to_owned(),
                scope: ParameterScope::ColumnTitleConstant,
                initial_override: None,
                lower_bound: None,
                upper_bound: None,
            },
        ],
        ..nl_fast("mixed_model_inhibition")
    };
    let sheets = [mix_sheet.clone()];
    let hooks = HookContext { data_sheets: &sheets, ..HookContext::default() };
    let mix_spec =
        AnalysisSpec::new(SheetId::new("ana-mix"), mix_sheet.id.clone(), AnalysisKind::NonlinearRegression(Box::new(mix_nl.clone()))).unwrap();
    let res_mix = execute_nonlinear_analysis(&mix_spec, &mix_nl, &mix_sheet, &hooks).unwrap();
    assert_eq!(res_mix.status, ResultStatus::UpToDate);
    oracles.assert_case(
        "mixed_model_inhibition_global",
        &[
            ("param.Vmax.est", ActualValue::from(cell_num(&tab_row(&res_mix, "nonlinear_parameters", "Vmax")[0]))),
            ("param.Vmax.se", ActualValue::from(cell_num(&tab_row(&res_mix, "nonlinear_parameters", "Vmax")[1]))),
            ("param.Km.est", ActualValue::from(cell_num(&tab_row(&res_mix, "nonlinear_parameters", "Km")[0]))),
            ("param.Km.se", ActualValue::from(cell_num(&tab_row(&res_mix, "nonlinear_parameters", "Km")[1]))),
            ("param.Ki.est", ActualValue::from(cell_num(&tab_row(&res_mix, "nonlinear_parameters", "Ki")[0]))),
            ("param.Ki.se", ActualValue::from(cell_num(&tab_row(&res_mix, "nonlinear_parameters", "Ki")[1]))),
            ("param.Alpha.est", ActualValue::from(cell_num(&tab_row(&res_mix, "nonlinear_parameters", "Alpha")[0]))),
            ("param.Alpha.se", ActualValue::from(cell_num(&tab_row(&res_mix, "nonlinear_parameters", "Alpha")[1]))),
            ("df", ActualValue::from(gof_val(&res_mix, "Degrees of Freedom"))),
            ("rss", ActualValue::from(gof_val(&res_mix, "Sum of Squares (RSS)"))),
        ],
    );

    // 4. linear_quadratic_survival: S = exp(-(Alpha * D + Beta * D^2))
    let c_lq = oracles.case("linear_quadratic_survival_noisy").unwrap();
    let d_lq = c_lq.input_f64_vec(&oracles.file, "d").unwrap();
    let e_lq = c_lq.input_f64_vec(&oracles.file, "eps").unwrap();
    let y_lq: Vec<f64> = d_lq.iter().zip(e_lq).map(|(&d, e)| (-(0.28 * d + 0.035 * d * d)).exp() + e).collect();
    let res_lq = exec_nl(&xy_sheet_single("lq", "LQSurvival", "S", &d_lq, &y_lq), nl_fast("linear_quadratic_survival"));
    assert_eq!(res_lq.status, ResultStatus::UpToDate);
    oracles.assert_case(
        "linear_quadratic_survival_noisy",
        &[
            ("param.Alpha.est", ActualValue::from(cell_num(&tab_row(&res_lq, "nonlinear_parameters", "Alpha")[0]))),
            ("param.Alpha.se", ActualValue::from(cell_num(&tab_row(&res_lq, "nonlinear_parameters", "Alpha")[1]))),
            ("param.Beta.est", ActualValue::from(cell_num(&tab_row(&res_lq, "nonlinear_parameters", "Beta")[0]))),
            ("param.Beta.se", ActualValue::from(cell_num(&tab_row(&res_lq, "nonlinear_parameters", "Beta")[1]))),
            ("df", ActualValue::from(gof_val(&res_lq, "Degrees of Freedom"))),
            ("rss", ActualValue::from(gof_val(&res_lq, "Sum of Squares (RSS)"))),
            ("alpha_over_beta", ActualValue::from(res_lq.lookup_scalar("Alpha", Some(0)).unwrap() / res_lq.lookup_scalar("Beta", Some(0)).unwrap())),
        ],
    );
}

#[test]
fn column_title_constant_converts_mixed_concentration_units_and_rejects_incompatible_units() {
    use curvebook_doc::{
        AnalysisKind, AnalysisSpec, ChecklistStatus, FitMethod, NonlinearFitSpec, OutlierHandling, ParameterRule, ParameterScope, ResultStatus,
        SheetId,
    };
    use curvebook_fit::{FitError, HookContext, execute_nonlinear_analysis};

    use crate::common::{cell_num, exec_nl, nl_fast, rule_shared_bounds, tab_row, xy_sheet, xy_sheet_single};

    // Competitive inhibition: V = Vmax * S / (Km * (1 + I / Ki) + S), with Vmax=100, Km=10, Ki=50 (in nM).
    let s_vals = [1.0, 2.0, 5.0, 10.0, 20.0, 50.0, 100.0];
    let make_curve = |inhib_nm: f64| -> Vec<f64> { s_vals.iter().map(|&s| 100.0 * s / (10.0 * (1.0 + inhib_nm / 50.0) + s)).collect() };
    let c0 = make_curve(0.0);
    let c1 = make_curve(100.0);
    let c2 = make_curve(1000.0); // 1 uM = 1000 nM

    let mixed_sheet = xy_sheet("xy-mix-units", "Competitive Mixed Units", &s_vals, &[("0 nM", &c0), ("100 nM", &c1), ("1 uM", &c2)]);
    let nl = NonlinearFitSpec {
        parameter_rules: vec![
            rule_shared_bounds("Vmax", Some(90.0), Some(1e-6), None),
            rule_shared_bounds("Km", Some(8.0), Some(1e-6), None),
            rule_shared_bounds("Ki", Some(40.0), Some(1e-6), None),
            ParameterRule {
                name: "I".to_owned(),
                scope: ParameterScope::ColumnTitleConstant,
                initial_override: None,
                lower_bound: None,
                upper_bound: None,
            },
        ],
        ..nl_fast("competitive_inhibition")
    };
    let res = exec_nl(&mixed_sheet, nl.clone());
    assert_eq!(res.status, ResultStatus::UpToDate);
    let ki = cell_num(&tab_row(&res, "nonlinear_parameters", "Ki")[0]);
    assert!((ki - 50.0).abs() < 1e-4, "expected Ki = 50 nM after converting 1 uM -> 1000 nM, got {ki}");

    // Unitless "0" vehicle control alongside "100 nM" and "1 uM" must also convert cleanly to nM.
    let zero_veh_sheet = xy_sheet("xy-zero-veh", "Vehicle Zero", &s_vals, &[("0", &c0), ("100 nM", &c1), ("1 uM", &c2)]);
    let res_veh = exec_nl(&zero_veh_sheet, nl.clone());
    let ki_veh = cell_num(&tab_row(&res_veh, "nonlinear_parameters", "Ki")[0]);
    assert!((ki_veh - 50.0).abs() < 1e-4, "expected Ki = 50 nM with unitless 0, got {ki_veh}");

    // Words around the concentration describe the column and are not units.
    let named_sheet = xy_sheet("xy-named", "Named Inhibitors", &s_vals, &[("0 vehicle", &c0), ("100 nM DrugA", &c1), ("1 uM DrugB", &c2)]);
    let ki_named = cell_num(&tab_row(&exec_nl(&named_sheet, nl.clone()), "nonlinear_parameters", "Ki")[0]);
    assert!((ki_named - 50.0).abs() < 1e-4, "expected Ki = 50 nM with descriptive titles, got {ki_named}");

    // Incompatible units ("100 nM" vs "1 mg/mL") must fail closed with HookResolutionError.
    let bad_sheet = xy_sheet("xy-bad-units", "Incompatible Units", &s_vals, &[("0 nM", &c0), ("100 nM", &c1), ("1 mg/mL", &c2)]);
    let spec = AnalysisSpec::new(SheetId::new("ana-bad-u"), bad_sheet.id.clone(), AnalysisKind::NonlinearRegression(Box::new(nl.clone()))).unwrap();
    let err = execute_nonlinear_analysis(&spec, &nl, &bad_sheet, &HookContext::default()).unwrap_err();
    assert!(matches!(err, FitError::HookResolutionError { .. }), "expected HookResolutionError, got {err:?}");

    // CB-1732: requesting ROUT outlier elimination under RobustCauchy or PoissonDeviance must emit a Warn checklist note.
    let xs = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0];
    let ys = [2.0, 4.0, 6.0, 8.0, 10.0, 12.0];
    let lin_sheet = xy_sheet_single("xy-rout-warn", "OutlierWarn", "Y", &xs, &ys);
    for method in [FitMethod::RobustCauchy, FitMethod::PoissonDeviance] {
        let mut nl_warn = nl_fast("straight_line");
        nl_warn.method = method;
        nl_warn.outlier_handling = OutlierHandling::Eliminate;
        let rs = exec_nl(&lin_sheet, nl_warn);
        assert!(
            rs.checklist.iter().any(|c| c.assumption == "ROUT outlier handling" && c.status == ChecklistStatus::Warn),
            "expected ROUT outlier handling warning for {method:?}: {:?}",
            rs.checklist
        );
    }
}

#[test]
fn r_4_6_1_builtin_models_and_inverse_x_weighting_oracles() {
    use curvebook_doc::FitMethod;

    use crate::common::{rule_per_ds, rule_shared_init, xy_sheet};

    let oracles = load_builtin_weighting_oracles();
    assert_eq!(oracles.cases.len(), 35, "expected 10 lm + 9 SS*/pnorm + 1 InverseX + 15 rescued Base R/MASS cases");

    for case in &oracles.cases {
        let model_id = case.setting_str(&oracles.file, "model").unwrap();
        let xs = case.input_f64_vec(&oracles.file, "x").unwrap();
        let param_names: Vec<String> =
            case.setting_value(&oracles.file, "param_names").unwrap().as_array().unwrap().iter().map(|v| v.as_str().unwrap().to_owned()).collect();

        let is_global_two_conc = case.settings.get("global_two_conc").and_then(|v| v.as_bool()) == Some(true);
        let is_robust_cauchy = case.settings.get("fit_method").and_then(|v| v.as_str()) == Some("robust_cauchy");
        let is_inverse_x = case.settings.get("weighting").and_then(|v| v.as_str()) == Some("inverse_x");

        let mut nl = nl_fast(model_id);
        if is_inverse_x {
            nl.weighting = WeightingScheme::InverseX;
        }
        if is_robust_cauchy {
            nl.method = FitMethod::RobustCauchy;
        }
        if case.settings.get("x_center").is_some() {
            let xc = case.setting_f64(&oracles.file, "x_center").unwrap();
            nl.parameter_rules.push(rule_const("XCenter", xc));
        }
        if let Some(consts) = case.settings.get("constants").and_then(|v| v.as_object()) {
            for (k, v) in consts {
                nl.parameter_rules.push(rule_const(k, v.as_f64().unwrap()));
            }
        }
        if let Some(inits) = case.settings.get("init_override").and_then(|v| v.as_object()) {
            for (k, v) in inits {
                let init_val = v.as_f64().unwrap();
                if is_global_two_conc {
                    nl.parameter_rules.push(rule_shared_init(k, init_val));
                } else {
                    nl.parameter_rules.push(rule_local_init(k, init_val));
                }
            }
        }

        let sheet = if is_global_two_conc {
            let y0 = case.input_f64_vec(&oracles.file, "y_ds0").unwrap();
            let y1 = case.input_f64_vec(&oracles.file, "y_ds1").unwrap();
            let concs = case.input_f64_vec(&oracles.file, "ligand_concs").unwrap();
            nl.parameter_rules.push(rule_per_ds("LigandConc", &[(0, concs[0]), (1, concs[1])]));
            xy_sheet(&case.id, &case.id, &xs, &[("L1", &y0), ("L2", &y1)])
        } else {
            let ys = case.input_f64_vec(&oracles.file, "y").unwrap();
            xy_sheet_single(&case.id, &case.id, "Y", &xs, &ys)
        };

        let result = exec_nl(&sheet, nl);
        assert_eq!(result.status, ResultStatus::UpToDate, "case {} did not converge", case.id);

        let mut owned_actuals: Vec<(String, ActualValue)> = Vec::new();
        for pname in &param_names {
            let row = tab_row(&result, "nonlinear_parameters", pname);
            owned_actuals.push((format!("param.{pname}.est"), ActualValue::from(cell_num(&row[0]))));
            if !is_robust_cauchy {
                owned_actuals.push((format!("param.{pname}.se"), ActualValue::from(cell_num(&row[1]))));
            }
        }
        if !is_robust_cauchy {
            owned_actuals.push((String::from("df"), ActualValue::from(gof_val(&result, "Degrees of Freedom"))));
            owned_actuals.push((String::from("rss"), ActualValue::from(gof_val(&result, "Sum of Squares (RSS)"))));
        }
        if is_inverse_x {
            owned_actuals.push((String::from("weighted_ss"), ActualValue::from(gof_val(&result, "Weighted Sum of Squares"))));
            oracles.assert_assertion(&case.id, "weighted_ss", result.lookup_scalar("Weighted SS", None).unwrap());
        }
        if case.id == "horizontal_line_cauchy_outlier_mass" {
            let ys = case.input_f64_vec(&oracles.file, "y").unwrap();
            let ols_mean = ys.iter().sum::<f64>() / (ys.len() as f64);
            let cauchy_est = cell_num(&tab_row(&result, "nonlinear_parameters", "Mean")[0]);
            assert!((cauchy_est - 25.15).abs() < 0.5 && (ols_mean - 25.15).abs() > 6.0);
        }

        let refs: Vec<(&str, ActualValue)> = owned_actuals.iter().map(|(k, v)| (k.as_str(), v.clone())).collect();
        oracles.assert_case(&case.id, &refs);
    }
}
