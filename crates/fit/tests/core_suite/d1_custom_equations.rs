//! Independent D1 numerical oracles for custom implicit and ODE equations (`R4.3`).
//!
//! Reference constants: `reference/custom_equations.py` (`mpmath` 1.3.0, 80/120 digits,
//! corroborated with R 4.5.2 `stats::uniroot` and `stats::nls`).
//! References: Brent (1973); Dormand & Prince (1980); Hairer, Nørsett & Wanner (1993); Bates & Watts (1988).

use std::collections::HashMap;
use std::time::Instant;

use curvebook_doc::{NonlinearFitSpec, ResultStatus};
use curvebook_fit::{
    CompiledDslModel, DslEquationKind, FitError, FitStatus, HookContext, ParameterNote, ParametricModel, SolverConfig, fit_nonlinear,
};
use curvebook_testkit::assert_approx_eq;

use crate::common::{
    assert_gof_num, assert_num_cell, cfg_fast_rules, dsl_compile, exec_nl, find_param_exact_ds, find_tab, fit_with, nl_fast, rule_local_init,
    rule_shared_bounds, series_xy, tab_row, xy_sheet,
};

const IMPLICIT_ROOT_REL_TOL: f64 = 1e-12;
const IMPLICIT_ROOT_ABS_TOL: f64 = 1e-15;
const IMPLICIT_RESIDUAL_REL_TOL: f64 = 1e-11;
const IMPLICIT_RESIDUAL_ABS_TOL: f64 = 1e-15;
const ODE_T0_ABS_TOL: f64 = 1e-14;
const ODE_TRAJ_ABS_TOL: f64 = 5e-7;
const ODE_TRAJ_REL_TOL: f64 = 5e-7;
const ODE_FIT_PARAM_ABS_TOL: f64 = 1e-5;
const ODE_FIT_PRED_ABS_TOL: f64 = 1e-5;
const ODE_FIT_RSS_ABS_TOL: f64 = 1e-6;

#[test]
fn implicit_monotone_cubic_matches_bracketed_oracle_across_predictors_and_scales() {
    let a = 2.5_f64;
    let predictors: [f64; 7] = [-3.0, -0.4, -1e-9, 0.0, 1e-9, 0.4, 3.0];
    let expected_roots: [f64; 7] =
        [-1.787_609_408_374_904, -0.682_327_803_828_019_4, -2.5e-9, 0.0, 2.5e-9, 0.682_327_803_828_019_4, 1.787_609_408_374_904];
    let literal_scales: [&str; 15] =
        ["1e-200", "1e-100", "1e-50", "1e-24", "1e-12", "1e-6", "0.000125", "1", "7.5", "1e6", "1e12", "1e24", "1e50", "1e100", "1e200"];

    let check_residual = |root: f64, x: f64, expected: f64, ctx: &str| {
        let res_bound = IMPLICIT_RESIDUAL_ABS_TOL.max(IMPLICIT_RESIDUAL_REL_TOL * (1.0 + 3.0 * expected * expected) * expected.abs());
        assert_approx_eq(root + root.powi(3) - a * x, 0.0, res_bound, 0.0, ctx);
    };

    let canonical = dsl_compile("Y + Y^3 = A * X");
    assert_eq!((canonical.kind(), canonical.param_names()), (DslEquationKind::Implicit, &["A".to_owned()][..]));
    let mut unscaled = [0.0_f64; 7];
    for (i, (&x, &exp)) in predictors.iter().zip(&expected_roots).enumerate() {
        let root = canonical.eval(&[x], &[a], 0).unwrap();
        assert_approx_eq(root, exp, IMPLICIT_ROOT_ABS_TOL, IMPLICIT_ROOT_REL_TOL, &format!("canonical X={x}"));
        check_residual(root, x, exp, &format!("canonical res X={x}"));
        unscaled[i] = root;
    }

    let mut roots_by_scale = Vec::with_capacity(literal_scales.len());
    for scale_str in literal_scales {
        let model = dsl_compile(&format!("{scale_str} * (Y + Y^3 - A * X) = 0"));
        assert_eq!((model.kind(), model.param_names()), (DslEquationKind::Implicit, &["A".to_owned()][..]));
        let mut scaled = [0.0_f64; 7];
        for (i, (&x, &exp)) in predictors.iter().zip(&expected_roots).enumerate() {
            let root = model.eval(&[x], &[a], 0).unwrap();
            assert_approx_eq(root, exp, IMPLICIT_ROOT_ABS_TOL, IMPLICIT_ROOT_REL_TOL, &format!("s={scale_str} X={x}"));
            assert_approx_eq(root, unscaled[i], IMPLICIT_ROOT_ABS_TOL, IMPLICIT_ROOT_REL_TOL, &format!("s={scale_str} vs unscaled"));
            check_residual(root, x, exp, &format!("s={scale_str} res X={x}"));
            scaled[i] = root;
        }
        roots_by_scale.push(scaled);
    }

    for (i, &exp) in expected_roots.iter().enumerate() {
        let min_r = roots_by_scale.iter().map(|r| r[i]).fold(f64::INFINITY, f64::min);
        let max_r = roots_by_scale.iter().map(|r| r[i]).fold(f64::NEG_INFINITY, f64::max);
        assert_approx_eq(max_r - min_r, 0.0, IMPLICIT_ROOT_ABS_TOL.max(IMPLICIT_ROOT_REL_TOL * exp.abs()), 0.0, "scale spread");
    }

    let param_scaled = dsl_compile("S * (Y + Y^3 - A * X) = 0");
    assert_eq!(param_scaled.param_names(), &["S", "A"]);
    for s_val in [1e-100_f64, 1.0, 1e100] {
        for (&x, &exp) in predictors.iter().zip(&expected_roots) {
            assert_approx_eq(
                param_scaled.eval(&[x], &[s_val, a], 0).unwrap(),
                exp,
                IMPLICIT_ROOT_ABS_TOL,
                IMPLICIT_ROOT_REL_TOL,
                &format!("S={s_val:e}"),
            );
        }
    }
}

#[test]
fn forced_ode_nonzero_t0_matches_integrating_factor_under_interleaved_queries() {
    let model = dsl_compile("Y(1.5) = Y0\n<A> dY/dX = -k * Y + q * cos(w * X)\n<B> dY/dX = -k * Y + q * exp(-r * (X - 1.5))");
    assert_eq!((model.kind(), model.param_names()), (DslEquationKind::OdeFirstOrder, &["k", "q", "w", "r", "Y0"].map(str::to_owned)[..]));

    let times: [f64; 7] = [-0.5, 0.25, 1.0, 1.5, 2.25, 3.5, 5.0];
    let param_sets: [[f64; 5]; 3] = [[0.6, 2.5, 1.8, 1.1, 3.0], [1.25, -1.5, 2.5, 0.4, -2.0], [0.35, 1.2, 0.9, 0.85, 4.5]];
    let expected: [[[f64; 7]; 2]; 3] = [
        [
            [
                8.717_184_492_821_877,
                6.936_406_218_042_491,
                4.959_577_695_638_048,
                3.0,
                0.570_532_529_790_912,
                1.293_761_217_203_519_3,
                0.483_589_450_722_761_6,
            ],
            [
                -18.564_132_115_278_227,
                -2.839_383_481_701_488_7,
                2.132_605_371_271_048_4,
                3.0,
                2.909_850_250_649_440_4,
                1.855_537_903_485_947_4,
                0.873_252_743_831_969_4,
            ],
        ],
        [
            [
                -29.726_563_241_336_383,
                -12.265_312_887_997_57,
                -4.711_957_903_946_162,
                -2.0,
                -0.864_025_965_445_447_2,
                -0.315_319_851_106_731_7,
                -0.238_745_946_743_892_02,
            ],
            [
                -6.793_894_335_152_23,
                -4.032_033_579_345_544,
                -2.595_003_916_149_058,
                -2.0,
                -1.399_468_772_185_807_7,
                -0.812_247_583_412_484_8,
                -0.438_133_028_659_878_24,
            ],
        ],
        [
            [
                6.489_382_710_137_542,
                5.764_132_422_704_625,
                5.084_127_735_837_796_5,
                4.5,
                3.359_179_679_641_423,
                1.164_355_513_040_907_3,
                -0.266_126_563_968_880_6,
            ],
            [
                0.757_419_941_401_008_9,
                3.742_298_794_563_292,
                4.548_581_887_433_162,
                4.5,
                4.038_302_383_904_743,
                2.987_998_138_434_162_5,
                1.904_414_290_622_406,
            ],
        ],
    ];

    let eval_schedule: &[(usize, usize, usize, bool)] = &[
        (0, 0, 5, false),
        (0, 0, 1, false),
        (0, 0, 3, false),
        (0, 0, 6, false),
        (0, 0, 0, false),
        (0, 1, 6, false),
        (0, 1, 0, false),
        (0, 1, 3, false),
        (0, 1, 4, false),
        (1, 0, 4, false),
        (1, 0, 2, false),
        (1, 0, 5, false),
        (1, 1, 1, false),
        (1, 1, 5, false),
        (1, 1, 2, false),
        (1, 1, 3, false),
        (0, 0, 4, false),
        (0, 0, 2, false),
        (0, 0, 5, true),
        (0, 0, 1, true),
        (0, 0, 3, true),
        (2, 0, 6, false),
        (2, 0, 0, false),
        (2, 0, 4, false),
        (2, 0, 2, false),
        (2, 0, 3, false),
        (2, 1, 0, false),
        (2, 1, 6, false),
        (2, 1, 1, false),
        (2, 1, 5, false),
        (0, 1, 1, false),
        (0, 1, 2, false),
        (0, 1, 5, false),
        (0, 1, 6, false),
        (0, 1, 0, false),
        (1, 0, 0, false),
        (1, 0, 1, false),
        (1, 0, 3, false),
        (1, 0, 6, false),
        (1, 0, 4, false),
        (1, 1, 0, false),
        (1, 1, 4, false),
        (1, 1, 6, false),
        (1, 1, 1, false),
        (2, 0, 1, false),
        (2, 0, 5, false),
        (2, 1, 2, false),
        (2, 1, 3, false),
        (2, 1, 4, false),
        (0, 0, 6, false),
        (0, 0, 0, false),
    ];

    let mut first_observed: HashMap<(usize, usize, usize), f64> = HashMap::new();
    let mut revisits = 0_usize;
    for (step, &(p_i, ds_i, t_i, warm_hit)) in eval_schedule.iter().enumerate() {
        let got = model.eval(&[times[t_i]], &param_sets[p_i], ds_i).unwrap();
        let (atol, rtol) = if t_i == 3 { (ODE_T0_ABS_TOL, 0.0) } else { (ODE_TRAJ_ABS_TOL, ODE_TRAJ_REL_TOL) };
        assert_approx_eq(got, expected[p_i][ds_i][t_i], atol, rtol, &format!("step {step} P{p_i} DS{ds_i}"));
        if let Some(&prev) = first_observed.get(&(p_i, ds_i, t_i)) {
            revisits += 1;
            if warm_hit {
                assert_eq!(got.to_bits(), prev.to_bits(), "step {step} warm-cache revisit");
            }
        } else {
            first_observed.insert((p_i, ds_i, t_i), got);
        }
    }
    assert_eq!(first_observed.len(), 3 * 2 * 7);
    assert!(revisits >= 9);
}

#[test]
fn two_dataset_noisy_shared_rate_ode_fit_matches_closed_form_oracle() {
    let ode_src = "Y0 = A\ndY/dX = -k * Y";
    let model = dsl_compile(ode_src);
    assert_eq!((model.kind(), model.param_names()), (DslEquationKind::OdeFirstOrder, &["k".to_owned(), "A".to_owned()][..]));

    let xs = [0.0_f64, 0.5, 1.0, 2.0, 3.5, 5.0, 7.5, 10.0];
    let ys_ds1 = [79.1_f64, 68.4, 55.6, 40.7, 22.9, 14.6, 5.4, 2.8];
    let ys_ds2 = [35.8_f64, 28.2, 25.3, 16.9, 10.8, 5.7, 2.8, 0.9];

    let (exp_k, exp_a1, exp_a2) = (0.347_168_143_071_492_74_f64, 79.841_039_078_081_56_f64, 34.974_218_331_249_666_f64);
    let (exp_se_k, exp_se_a1, exp_se_a2) = (0.005_623_589_038_429_765_5_f64, 0.588_160_712_637_133_2_f64, 0.510_697_111_133_333_6_f64);
    let exp_fitted_ds1 = [
        79.841_039_078_081_56,
        67.118_087_961_595_12,
        56.422_583_969_816_03,
        39.873_078_038_445_73,
        23.687_539_388_334_49,
        14.072_139_646_025_926,
        5.907_818_087_907_918,
        2.480_242_197_544_467_5,
    ];
    let exp_fitted_ds2 = [
        34.974_218_331_249_666,
        29.400_953_312_358_265,
        24.715_807_726_948_1,
        17.466_327_504_727_98,
        10.376_282_471_568_166,
        6.164_274_539_145_576,
        2.587_908_700_257_89,
        1.086_465_471_052_621_8,
    ];
    let (exp_rss_total, exp_rss_ds1, exp_rss_ds2) = (8.072_911_971_797_648_f64, 4.811_860_811_463_919_f64, 3.261_051_160_333_729_5_f64);

    let rules = vec![rule_shared_bounds("k", Some(0.3), Some(0.0), None), rule_local_init("A", 50.0)];
    let fit = fit_with(
        &model,
        &[series_xy(0, "Group A", &xs, &ys_ds1), series_xy(1, "Group B", &xs, &ys_ds2)],
        &SolverConfig { parameter_rules: rules.clone(), compute_profile_ci: false, ..SolverConfig::default() },
    );
    assert_eq!((fit.status, fit.n_obs, fit.k_free, fit.df), (FitStatus::Converged, 16, 3, 13));

    let (p_k, p_a1, p_a2) = (find_param_exact_ds(&fit, None, "k"), find_param_exact_ds(&fit, Some(0), "A"), find_param_exact_ds(&fit, Some(1), "A"));
    assert!(
        p_k.notes.contains(&ParameterNote::SharedGlobal)
            && !p_a1.notes.contains(&ParameterNote::SharedGlobal)
            && !p_a2.notes.contains(&ParameterNote::SharedGlobal)
    );
    for (p, exp, se, lbl) in [(p_k, exp_k, exp_se_k, "k"), (p_a1, exp_a1, exp_se_a1, "A1"), (p_a2, exp_a2, exp_se_a2, "A2")] {
        assert_approx_eq(p.estimate, exp, ODE_FIT_PARAM_ABS_TOL, 0.0, lbl);
        assert_approx_eq(p.se, se, ODE_FIT_PARAM_ABS_TOL, 0.0, &format!("SE({lbl})"));
    }
    for (ds_i, exp_y) in [&exp_fitted_ds1, &exp_fitted_ds2].into_iter().enumerate() {
        assert_eq!(fit.datasets[ds_i].y_hat.len(), 8);
        for (i, (&got, &exp)) in fit.datasets[ds_i].y_hat.iter().zip(exp_y).enumerate() {
            assert_approx_eq(got, exp, ODE_FIT_PRED_ABS_TOL, 0.0, &format!("DS{ds_i} y_hat[{i}]"));
        }
    }
    assert_approx_eq(fit.rss, exp_rss_total, ODE_FIT_RSS_ABS_TOL, 0.0, "total RSS");
    assert_approx_eq(fit.datasets[0].ss_residual, exp_rss_ds1, ODE_FIT_RSS_ABS_TOL, 0.0, "DS1 RSS");
    assert_approx_eq(fit.datasets[1].ss_residual, exp_rss_ds2, ODE_FIT_RSS_ABS_TOL, 0.0, "DS2 RSS");

    let sheet = xy_sheet("ode-fit-data", "Shared-Rate Decay", &xs, &[("Group A", &ys_ds1), ("Group B", &ys_ds2)]);
    let result = exec_nl(&sheet, NonlinearFitSpec { custom_dsl: Some(ode_src.to_owned()), parameter_rules: rules, ..nl_fast("custom_dsl") });
    assert_eq!(result.status, ResultStatus::UpToDate);
    for (lbl, est, se) in [("k", exp_k, exp_se_k), ("A [Group A]", exp_a1, exp_se_a1), ("A [Group B]", exp_a2, exp_se_a2)] {
        let row = tab_row(&result, "nonlinear_parameters", lbl);
        assert_num_cell(&row[0], est, ODE_FIT_PARAM_ABS_TOL, 0.0, lbl);
        assert_num_cell(&row[1], se, ODE_FIT_PARAM_ABS_TOL, 0.0, &format!("SE {lbl}"));
    }
    assert_gof_num(&result, "Degrees of Freedom", 13.0, 0.0, 0.0);
    assert_gof_num(&result, "Sum of Squares (RSS)", exp_rss_total, ODE_FIT_RSS_ABS_TOL, 0.0);
    assert_gof_num(&result, "Number of points analyzed", 16.0, 0.0, 0.0);
    let res_tab = find_tab(&result, "nonlinear_residuals");
    assert_eq!(res_tab.rows.len(), 16);
    for (i, &exp) in exp_fitted_ds1.iter().chain(&exp_fitted_ds2).enumerate() {
        assert_num_cell(&res_tab.rows[i][0], exp, ODE_FIT_PRED_ABS_TOL, 0.0, &format!("sheet y_hat[{i}]"));
    }
}

#[test]
fn retained_root_domain_and_ode_budget_guards() {
    assert_eq!(dsl_compile("1 / (Y - A) = 0").eval(&[1.0], &[2.0], 0), None);
    assert_eq!(dsl_compile("Y^2 + 1 = 0").eval(&[0.0], &[], 0), None);
    assert_eq!(dsl_compile("Y + Y^3 = A * X").eval(&[f64::NAN], &[2.5], 0), None);

    let stiff = dsl_compile("Y0 = A\ndY/dX = -K * Y");
    let xs: Vec<f64> = (1..=30).map(|i| i as f64).collect();
    let cfg = cfg_fast_rules(vec![rule_shared_bounds("K", Some(100_000.0), Some(50_000.0), None)]);
    let t0 = Instant::now();
    let err = fit_nonlinear(&stiff, &[series_xy(0, "Stiff", &xs, &vec![0.0; xs.len()])], &HookContext::default(), &cfg).unwrap_err();
    assert!(t0.elapsed().as_secs_f64() < 1.0);
    assert!(matches!(err, FitError::OdeIntegrationFailed { .. }), "got {err:?}");
}

#[test]
fn dsl_constraints_strict_bounds_prose_step_budgets_and_allosteric_extreme() {
    use curvebook_doc::{RelationalConstraint, RelationalConstraintOp};
    use curvebook_fit::{CompiledDslModel, get_builtin_model};

    // FT-5: Negative-leading offset expressions in `[Constraints]` preserve leading sign.
    let m_pos_off = CompiledDslModel::compile("ft5_pos", "Y = Bottom + (Top - Bottom) * X\n[Constraints]\nTop >= Bottom - 2 + 5").unwrap();
    let rel_pos = m_pos_off.default_relational_constraints();
    assert_eq!(rel_pos.len(), 1);
    assert_approx_eq(rel_pos[0].margin, 3.0, 1e-12, 1e-12, "Bottom - 2 + 5 margin");
    let err_neg_off = CompiledDslModel::compile("ft5_neg", "Y = Bottom + (Top - Bottom) * X\n[Constraints]\nTop >= Bottom - 2 - 3");
    assert!(err_neg_off.is_err(), "Bottom - 2 - 3 has negative margin (-5) and must be rejected, not flipped to +1");

    // FT-6: Strict box bounds nudge inward strictly; strict relational constraints stay strict at large |theta|.
    let m_strict = CompiledDslModel::compile("ft6_box", "Y = K * X\n[Constraints]\nK > 0").unwrap();
    let k_rule = m_strict.default_parameter_rules(&[]).into_iter().find(|r| r.name == "K").expect("K rule");
    assert!(k_rule.lower_bound.is_some_and(|lo| lo > 0.0), "K > 0 must have strictly positive lower_bound, got {:?}", k_rule.lower_bound);

    let m_rel = CompiledDslModel::compile("ft6_rel", "Y = KSlow + KFast * X\n[Constraints]\nKFast > KSlow").unwrap();
    let xs_rel = [0.0, 1.0, 2.0, 3.0, 4.0];
    let ys_rel = [100.0, 150.0, 200.0, 250.0, 300.0]; // unconstrained KSlow=100, KFast=50 < KSlow
    let fit_rel = fit_with(
        &m_rel,
        &[series_xy(0, "Rel", &xs_rel, &ys_rel)],
        &SolverConfig { relational_constraints: m_rel.default_relational_constraints(), compute_profile_ci: false, ..SolverConfig::default() },
    );
    let kslow = fit_rel.parameters.iter().find(|p| p.name == "KSlow").unwrap().estimate;
    let kfast = fit_rel.parameters.iter().find(|p| p.name == "KFast").unwrap().estimate;
    assert!(kfast > kslow, "FT-6: KFast ({kfast}) must stay strictly > KSlow ({kslow}) even at |theta| > 16");

    // FT-9: Coupled relational + child upper box bound converges at the feasible boundary instead of diverging.
    let m_coupled = dsl_compile("Y = Bottom + (Top - Bottom) * X");
    let xs_c = [0.0, 0.25, 0.5, 0.75, 1.0];
    let ys_c = [10.0, 37.5, 65.0, 92.5, 120.0]; // unconstrained Bottom=10, Top=120
    let top_rule = crate::common::rule_local_bounds("Top", None, None, Some(100.0));
    let fit_coupled = fit_with(
        &m_coupled,
        &[series_xy(0, "Coupled", &xs_c, &ys_c)],
        &SolverConfig {
            parameter_rules: vec![top_rule],
            relational_constraints: vec![RelationalConstraint {
                lhs_param: "Top".into(),
                op: RelationalConstraintOp::GreaterOrEqual,
                rhs_param: "Bottom".into(),
                margin: 0.0,
            }],
            compute_profile_ci: false,
            ..SolverConfig::default()
        },
    );
    assert_eq!(fit_coupled.status, FitStatus::Converged, "FT-9: coupled relational + box bound must converge");
    let top_est = fit_coupled.parameters.iter().find(|p| p.name == "Top").unwrap().estimate;
    assert!((99.5..=100.0 + 1e-9).contains(&top_est), "Top must land at upper bound 100, got {top_est}");

    // FT-10: Excessive `[Constraints]` lines rejected at compile time; excessive `X[...]` curve
    // inversions in `[Transforms]` terminate fast under step/inversion budget; ODE budget exhaustion
    // in `[Transforms]` propagates `OdeIntegrationFailed`.
    let mut many_constraints = String::from("Y = A * X\n[Constraints]\n");
    for _ in 0..300 {
        many_constraints.push_str("A > 0\n");
    }
    assert!(CompiledDslModel::compile("ft10_many_c", &many_constraints).is_err(), "FT-10: >256 constraint lines must fail compile");

    let mut many_inv = String::from("Y = A * X + B\n[Transforms]\n");
    for i in 0..24 {
        many_inv.push_str(&format!("T{i} = X[{}]\n", i as f64 + 1.0));
    }
    let m_inv = CompiledDslModel::compile("ft10_inv", &many_inv).unwrap();
    let t0 = Instant::now();
    let derived = m_inv.derived_transforms_for_dataset(&[2.0, 1.0], 0);
    assert!(t0.elapsed().as_secs_f64() < 1.0);
    // Capped at 16 curve inversions per eval, so later transforms gracefully drop out.
    assert!(derived.len() <= 16, "FT-10: expected inversion budget cap <= 16, got {}", derived.len());

    // FT-11: Symbolic prose operators (`must be >`, `must be >=`, `must be <`, `must be <=`).
    let m_prose = CompiledDslModel::compile(
        "ft11_prose",
        "Y = Bottom + (Top - Bottom) * X / (K + X)\n[Constraints]\nK must be > 0\nBottom must be >= -10\nTop must be <= 200\nTop must be > Bottom",
    )
    .expect("FT-11: symbolic prose constraints must compile");
    let rules = m_prose.default_parameter_rules(&[]);
    assert!(rules.iter().any(|r| r.name == "K" && r.lower_bound.is_some_and(|v| v > 0.0)));
    assert!(rules.iter().any(|r| r.name == "Bottom" && r.lower_bound == Some(-10.0)));
    assert!(rules.iter().any(|r| r.name == "Top" && r.upper_bound == Some(200.0)));
    assert_eq!(m_prose.default_relational_constraints().len(), 1);

    // FT-22: `AllostericModulatorCompetition` handles extreme `log_u > 300` without returning `None`.
    let m_allo = get_builtin_model("allosteric_modulator_competition").unwrap();
    let y_ext = m_allo.eval(&[10.0], &[100.0, -300.0, -310.0, 1.0, 1.0], 0);
    assert_eq!(y_ext, Some(0.0), "FT-22: extreme log_u > 300 must smoothly approach 0.0, got {y_ext:?}");
}

#[test]
fn t1b1_implicit_dsl_transforms_and_fit_enforce_actual_vm_step_budgets() {
    // Regression for T1B-1: implicit `Y[...]`/`X[...]` transforms must be metered by actual VM steps
    // across every f(y) evaluation, and whole fits must abort with `FitError::ImplicitSolveFailed`.
    let mut padding = String::new();
    for _ in 0..800 {
        padding.push_str(" + Y - Y");
    }
    let mut big_src = format!("Y - A * X{padding} = 0\n[Transforms]\n");
    for i in 0..20 {
        big_src.push_str(&format!("TY{i} = Y[{}.0]\n", i + 1));
    }
    let m_big = CompiledDslModel::compile("t1b1_big_implicit_transforms", &big_src).expect("compile big implicit");
    // Exact implicit root of `y - A*x = 0` at A=2, x=1..20 is y=2*x, yet each f(y) runs ~3,200+ VM steps,
    // so 100k transform steps cannot possibly complete all 20 (each takes >30 evals * 3200 > 100k steps -> dropped).
    let t0 = Instant::now();
    let derived = m_big.derived_transforms_for_dataset(&[2.0], 0);
    assert!(t0.elapsed().as_secs_f64() < 1.0, "metered implicit transform took {:?}", t0.elapsed());
    assert!(
        derived.len() < 20,
        "T1B-1: flat 64-step lie previously let dozens of heavy implicit transforms run; metered budget must reject, got {} entries",
        derived.len()
    );

    // Legitimate small implicit equation with `Y[...]` and `X[...]` transforms still succeeds accurately.
    let m_ok = CompiledDslModel::compile("t1b1_ok_implicit", "Y + 0.1 * Y^3 - A * X = 0\n[Transforms]\nYAt1 = Y[1.0]\nXAtY1_1 = X[1.1]\n")
        .expect("compile ok implicit");
    let ok_derived = m_ok.derived_transforms_for_dataset(&[1.1], 0);
    assert_eq!(ok_derived.len(), 2, "normal implicit transforms must fit within budget: {ok_derived:?}");
    let y_at_1 = ok_derived.iter().find(|d| d.name == "YAt1").unwrap().value;
    // oracle: y + 0.1*y^3 = 1.1*1.0 -> exact y = 1.0
    assert!((y_at_1 - 1.0).abs() < 1e-10, "YAt1={y_at_1}");
    let x_at_y = ok_derived.iter().find(|d| d.name == "XAtY1_1").unwrap().value;
    // oracle: for y = 1.1, x = (1.1 + 0.1*1.1^3) / 1.1 = 1.121
    assert!((x_at_y - 1.121).abs() < 1e-9, "XAtY1_1={x_at_y}");

    // Whole-run fit budget aborts an expensive non-convergent large implicit DSL fit with typed `ImplicitSolveFailed`.
    let mut big_pad = String::new();
    for _ in 0..200 {
        big_pad.push_str(" + X - X");
    }
    let mut no_root_big = String::from("L0 = X");
    for idx in 1..=20 {
        no_root_big.push_str(&format!("\nL{idx} = L{}{big_pad}", idx - 1));
    }
    no_root_big.push_str("\nY^2 + 1 + A * (X - L20) = 0\n[InitialValues]\nA = 1.0\n");
    let m_heavy_fit = CompiledDslModel::compile("t1b1_heavy_implicit_fit", &no_root_big).expect("compile heavy implicit");
    let xs = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0];
    let ys = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0];
    let t_fit = Instant::now();
    let res = fit_nonlinear(
        &m_heavy_fit,
        &[series_xy(0, "Heavy", &xs, &ys)],
        &HookContext::default(),
        &SolverConfig { compute_profile_ci: false, compute_bands: false, ..SolverConfig::default() },
    );
    assert!(t_fit.elapsed().as_secs_f64() < 5.0, "whole-run budget took {:?}", t_fit.elapsed());
    assert!(
        matches!(res, Err(FitError::ImplicitSolveFailed { .. })),
        "T1B-1: heavy implicit fit exhausting whole-run VM budget must return FitError::ImplicitSolveFailed, got {res:?}"
    );
}
