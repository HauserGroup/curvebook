use super::*;
use crate::solver::layout::build_observations;
use crate::types::{DataPoint, DatasetSeries, EquationCategory, HookContext};
use curvebook_doc::WeightingScheme;

struct LinearTestModel;

impl ParametricModel for LinearTestModel {
    fn id(&self) -> &'static str {
        "test_linear_lm"
    }
    fn name(&self) -> &'static str {
        "Test Linear LM"
    }
    fn category(&self) -> EquationCategory {
        EquationCategory::UserDefined
    }
    fn param_names(&self) -> &[String] {
        static NAMES: std::sync::OnceLock<Vec<String>> = std::sync::OnceLock::new();
        NAMES.get_or_init(|| vec!["a".to_owned(), "b".to_owned()])
    }
    fn eval(&self, x: &[f64], params: &[f64], _dataset_index: usize) -> Option<f64> {
        let x0 = *x.first()?;
        if params.len() < 2 || !x0.is_finite() || !params[0].is_finite() || !params[1].is_finite() {
            return None;
        }
        Some(params[0] + params[1] * x0)
    }
    fn initial_guess(&self, _points: &[DataPoint]) -> Vec<f64> {
        vec![0.0, 1.0]
    }
}

fn make_obs(ds_local_idx: usize, x: f64, y: f64, sqrt_weight: f64) -> ObsRecord {
    ObsRecord { point: DataPoint::xy(x, y), ds_local_idx, sqrt_weight, rep_n: 1, ss_within: 0.0, raw_ss_within: 0.0 }
}

#[test]
fn compute_sweep_order_returns_none_when_sorted_and_permutation_when_unsorted() {
    let sorted = [make_obs(0, 1.0, 2.0, 1.0), make_obs(0, 2.0, 4.0, 1.0), make_obs(1, 0.5, 1.0, 1.0)];
    assert!(compute_sweep_order(&sorted).is_none());

    let unsorted = [make_obs(1, 2.0, 10.0, 1.0), make_obs(0, 3.0, 6.0, 1.0), make_obs(0, 1.0, 2.0, 1.0), make_obs(1, 0.5, 5.0, 1.0)];
    let order = compute_sweep_order(&unsorted).expect("unsorted order");
    assert_eq!(order, vec![2, 1, 3, 0]);
}

#[test]
fn eval_residuals_and_domain_check_compute_exact_weighted_residuals() {
    let model = LinearTestModel;
    let datasets = [DatasetSeries {
        data_set_index: 0,
        label: "A".to_owned(),
        points: vec![DataPoint::xy(0.0, 1.0), DataPoint::xy(1.0, 3.0), DataPoint::xy(2.0, 5.0)],
        unknowns_y: Vec::new(),
        unknowns_x: Vec::new(),
        is_pre_summarized: false,
        column_title_value: None,
    }];
    let layout = ParameterLayout::build(&model, &datasets, &HookContext::default(), &[]).expect("layout");
    let mut obs = build_observations(&datasets, WeightingScheme::None, false).expect("obs");
    obs[0].sqrt_weight = 2.0;
    obs[1].sqrt_weight = 0.5;
    obs[2].sqrt_weight = 1.0;

    // theta = [-2.0, 2.0] => y_hat = [-2.0, 0.0, 2.0] (non-positive predictions present).
    let neg_theta = [-2.0, 2.0];
    assert!(eval_residuals_with_domain(&model, &layout, &obs, &neg_theta, true).is_none());

    let (w_res, y_hat, ss) = eval_residuals_with_domain(&model, &layout, &obs, &neg_theta, false).expect("unrestricted domain");
    assert_eq!(y_hat, vec![-2.0, 0.0, 2.0]);
    // r = sqrt_w * (y - y_hat) = [2*(1 - (-2)), 0.5*(3 - 0), 1*(5 - 2)] = [6.0, 1.5, 3.0]
    assert_eq!(w_res, vec![6.0, 1.5, 3.0]);
    assert!((ss - (36.0 + 2.25 + 9.0)).abs() < 1e-12);

    // eval_residuals delegates with require_positive_mean = false.
    let (w_res2, y_hat2, ss2) = eval_residuals(&model, &layout, &obs, &neg_theta).expect("eval_residuals");
    assert_eq!(w_res2, w_res);
    assert_eq!(y_hat2, y_hat);
    assert!((ss2 - ss).abs() < 1e-12);

    // Positive predictions succeed with require_positive_mean = true.
    let pos_theta = [1.5, 1.5];
    let (pw_res, py_hat, pss) = eval_residuals_with_domain(&model, &layout, &obs, &pos_theta, true).expect("positive domain");
    assert_eq!(py_hat, vec![1.5, 3.0, 4.5]);
    assert_eq!(pw_res, vec![-1.0, 0.0, 0.5]);
    assert!((pss - 1.25).abs() < 1e-12);

    // Non-finite parameter returns None.
    assert!(eval_residuals(&model, &layout, &obs, &[f64::NAN, 1.0]).is_none());
}

#[test]
fn has_active_bound_step_detects_outward_steps_at_bounds() {
    let bounds = [(Some(0.0), Some(10.0)), (None, Some(5.0))];
    assert!(!has_active_bound_step(&[], &[], &[]));
    // Interior point: not blocked in either direction.
    assert!(!has_active_bound_step(&[2.0, 1.0], &[-1.0, 1.0], &bounds));
    // At lower bound stepping inward (positive): not blocked.
    assert!(!has_active_bound_step(&[0.0, 1.0], &[0.5, -0.5], &bounds));
    // At lower bound stepping outward (negative): blocked.
    assert!(has_active_bound_step(&[0.0, 1.0], &[-0.5, 0.0], &bounds));
    // At upper bound stepping inward (negative): not blocked.
    assert!(!has_active_bound_step(&[2.0, 5.0], &[0.0, -0.2], &bounds));
    // At upper bound stepping outward (positive): blocked.
    assert!(has_active_bound_step(&[2.0, 5.0], &[0.0, 0.2], &bounds));
}

#[test]
fn nelder_mead_optimizes_sub_1e12_ss_and_projects_relational_feasibility() {
    use curvebook_doc::{ParameterRule, ParameterScope};
    use curvebook_fit_models::dsl::CompiledDslModel;

    // (a): nanomolar objective (SS ~ 1e-18) must optimize rather than exiting at iter 0.
    let model = LinearTestModel;
    let ds = [DatasetSeries {
        data_set_index: 0,
        label: "Nano".to_owned(),
        points: vec![DataPoint::xy(0.0, 2e-9), DataPoint::xy(1.0, 5e-9), DataPoint::xy(2.0, 8e-9)],
        unknowns_y: Vec::new(),
        unknowns_x: Vec::new(),
        is_pre_summarized: false,
        column_title_value: None,
    }];
    let layout = ParameterLayout::build(&model, &ds, &HookContext::default(), &[]).expect("layout");
    let seed = [1e-9, 1e-9];
    let best = nelder_mead_optimize(&layout, &seed, 400, 1e-9, None, |th| {
        let r0 = th[0] - 2e-9;
        let r1 = (th[0] + th[1]) - 5e-9;
        let r2 = (th[0] + 2.0 * th[1]) - 8e-9;
        r0 * r0 + r1 * r1 + r2 * r2
    })
    .expect("nelder mead nanomolar optimum");
    assert!((best[0] - 2e-9).abs() < 1e-12, "expected a ~= 2e-9, got {}", best[0]);
    assert!((best[1] - 3e-9).abs() < 1e-12, "expected b ~= 3e-9, got {}", best[1]);

    // (b): relational layout (Top > Bottom, Top <= 5.0) must keep every evaluated vertex feasible.
    let rel_model =
        CompiledDslModel::compile("rel_nm", "Y = Bottom + (Top - Bottom) * X\n[Constraints]\nTop > Bottom\nTop < 5\nBottom > 0").expect("dsl");
    let rel_rules = vec![
        ParameterRule {
            name: "Bottom".to_owned(),
            scope: ParameterScope::Local,
            initial_override: Some(1.0),
            lower_bound: Some(0.0),
            upper_bound: Some(4.0),
        },
        ParameterRule {
            name: "Top".to_owned(),
            scope: ParameterScope::Local,
            initial_override: Some(3.0),
            lower_bound: Some(0.0),
            upper_bound: Some(5.0),
        },
    ];
    let rel_layout = ParameterLayout::build(&rel_model, &ds, &HookContext::default(), &rel_rules).expect("rel layout");
    assert!(rel_layout.has_relational);
    let mut saw_infeasible = false;
    let best_u = nelder_mead_optimize(&rel_layout, &[2.0, 2.5], 200, 0.5, None, |u| {
        let orig = rel_layout.u_to_theta(u);
        // orig[0] = Bottom, orig[1] = Top (or vice versa by param_names ordering).
        for (j, slot) in rel_layout.free_slots.iter().enumerate() {
            if slot.upper.is_some_and(|hi| orig[j] > hi + 1e-9) || slot.lower.is_some_and(|lo| orig[j] < lo - 1e-9) {
                saw_infeasible = true;
            }
        }
        (orig[0] - 1.5).powi(2) + (orig[1] - 4.5).powi(2)
    })
    .expect("rel optimum");
    assert!(!saw_infeasible, "Nelder-Mead evaluated a vertex violating relational child bounds");
    let best_orig = rel_layout.u_to_theta(&best_u);
    for (j, slot) in rel_layout.free_slots.iter().enumerate() {
        assert!(slot.upper.is_none_or(|hi| best_orig[j] <= hi + 1e-9));
        assert!(slot.lower.is_none_or(|lo| best_orig[j] >= lo - 1e-9));
    }
}

#[test]
fn lm_subproblem_and_norms_scale_invariant_at_extreme_scales() {
    // scaled_l2_norm, LmSubproblemFactor::new, and more_r_inv_t_norm_sq at 1e160 and 1e-160.
    for scale in [1e160_f64, 1e-160_f64] {
        let diag = [3.0 * scale, 4.0 * scale];
        let v = [1.0, 1.0];
        let nrm = scaled_l2_norm(&diag, &v);
        assert!(nrm.is_finite() && (nrm / (5.0 * scale) - 1.0).abs() < 1e-12, "scale={scale:e} nrm={nrm:e}");

        let j_unit = DenseMatrix::from_row_major(4, 2, vec![1.0, 0.0, 1.0, 1.0, 1.0, 2.0, 1.0, 3.0]).expect("j_unit");
        let j_scaled = DenseMatrix::from_row_major(4, 2, vec![scale, 0.0, scale, scale, scale, 2.0 * scale, scale, 3.0 * scale]).expect("j_scaled");
        let r = [0.2, -0.1, 0.3, -0.2];
        let diag_unit = [j_unit.col_norm2(0), j_unit.col_norm2(1)];
        let diag_scaled = [j_scaled.col_norm2(0), j_scaled.col_norm2(1)];

        let f_unit = LmSubproblemFactor::new(&j_unit, &r, &diag_unit).expect("unit factor");
        let f_scaled = LmSubproblemFactor::new(&j_scaled, &r, &diag_scaled).expect("scaled factor");
        assert!(f_scaled.gnorm.is_finite() && f_scaled.gnorm > 0.0, "scale={scale:e} gnorm={}", f_scaled.gnorm);
        assert!((f_scaled.gnorm / f_unit.gnorm - 1.0).abs() < 1e-12, "scale={scale:e}");

        let mut ws_u = LmDampWorkspace::new(4, 2).expect("ws_u");
        let mut ws_s = LmDampWorkspace::new(4, 2).expect("ws_s");
        let (p_unit, _) = f_unit.solve(&diag_unit, 0.05, 0.0, &mut ws_u).expect("solve unit");
        let (p_scaled, _) = f_scaled.solve(&diag_scaled, 0.05, 0.0, &mut ws_s).expect("solve scaled");
        for (pu, ps) in p_unit.iter().zip(p_scaled.iter()) {
            assert!(ps.is_finite() && (*ps * scale - *pu).abs() < 1e-10 * pu.abs().max(1e-12), "scale={scale:e} pu={pu:e} ps={ps:e}");
        }
    }
}

#[test]
fn combine_runs_tests_uses_relative_tolerance_for_extreme_tails() {
    use crate::diagnostics::{RunsTestResult, combine_runs_tests};

    // 4 datasets each with n_above=25, n_below=25 and runs=2 (p_obs << 1e-12).
    // Additive `+ 1e-12` swept in states up to 1e-12, inflating p_two_sided by orders of magnitude.
    let ds = RunsTestResult {
        runs: 2,
        n_above: 25,
        n_below: 25,
        expected_runs: 26.0,
        p_too_few_runs: 1e-14,
        p_two_sided: 1e-14,
        deviates_significantly: true,
    };
    let combined = combine_runs_tests(&[ds.clone(), ds], 0.05).expect("combined");
    // Exact p_obs for total_runs = 4 across two identical (25, 25) strata is (2 / C(50,25))^2 ~= 2.5e-28.
    assert!(
        combined.p_two_sided < 1e-20,
        "expected extreme combined two-sided runs p << 1e-20 without +1e-12 inflation, got {:e}",
        combined.p_two_sided
    );
    assert!(combined.p_two_sided >= combined.p_too_few_runs);
}

#[test]
fn curve_overlay_and_plateau_tag_preserve_femtomolar_and_picomolar_scales() {
    use curvebook_fit_models::library::get_builtin_model;
    use curvebook_fit_models::types::{DataPoint, DatasetSeries, HookContext};

    use crate::solver::curves::{CurveOverlayContext, build_curve_overlay, plateau_tag_for_target};
    use crate::solver::layout::ParameterLayout;
    use crate::solver::results::SolverConfig;

    // Femtomolar X range [1e-16, 2e-16] must not explode to [-1, 1].
    let model = get_builtin_model("straight_line").expect("straight_line");
    let ds = DatasetSeries {
        data_set_index: 0,
        label: "Femto".to_owned(),
        points: vec![DataPoint::xy(1e-16, 1e-16), DataPoint::xy(1.5e-16, 1.5e-16), DataPoint::xy(2e-16, 2e-16)],
        unknowns_y: Vec::new(),
        unknowns_x: Vec::new(),
        is_pre_summarized: false,
        column_title_value: None,
    };
    let layout = ParameterLayout::build(model.as_ref(), std::slice::from_ref(&ds), &HookContext::default(), &[]).expect("layout");
    let cfg = SolverConfig { curve_overlay_segments: 11, compute_bands: false, ..SolverConfig::default() };
    let overlay = build_curve_overlay(&CurveOverlayContext {
        model: model.as_ref(),
        layout: &layout,
        ds_local_idx: 0,
        ds: &ds,
        ds_params: &[1.0, 0.0],
        theta: &[1.0, 0.0],
        cov_unscaled: None,
        sigma: 0.0,
        weight_scale: 1.0,
        t_crit: f64::NAN,
        ambiguous: false,
        converged: true,
        solver: &cfg,
    });
    assert_eq!(overlay.points.len(), 11);
    assert!(overlay.points.iter().all(|p| p.x >= 1e-16 && p.x <= 2e-16), "femtomolar overlay exploded: {:?}", overlay.points);

    // Constant non-zero picomolar X pads proportionally rather than by +-1.0.
    let ds_const = DatasetSeries {
        data_set_index: 0,
        label: "ConstPico".to_owned(),
        points: vec![DataPoint::xy(1e-12, 1e-12)],
        unknowns_y: Vec::new(),
        unknowns_x: Vec::new(),
        is_pre_summarized: false,
        column_title_value: None,
    };
    let overlay_const = build_curve_overlay(&CurveOverlayContext {
        model: model.as_ref(),
        layout: &layout,
        ds_local_idx: 0,
        ds: &ds_const,
        ds_params: &[1.0, 0.0],
        theta: &[1.0, 0.0],
        cov_unscaled: None,
        sigma: 0.0,
        weight_scale: 1.0,
        t_crit: f64::NAN,
        ambiguous: false,
        converged: true,
        solver: &cfg,
    });
    assert!(overlay_const.points.iter().all(|p| p.x >= 0.89e-12 && p.x <= 1.11e-12));

    // Picomolar plateau violations (< 1e-12) must still be tagged.
    assert_eq!(plateau_tag_for_target(model.as_ref(), &[1.0, 0.0], 0, 1.5e-14, 0.0, 1e-14), Some("AboveTopPlateau"));
    assert_eq!(plateau_tag_for_target(model.as_ref(), &[1.0, 0.0], 0, -1e-15, 0.0, 1e-14), Some("BelowBottomPlateau"));
    assert_eq!(plateau_tag_for_target(model.as_ref(), &[1.0, 0.0], 0, 5e-15, 0.0, 1e-14), None);
}

#[test]
fn quadratic_pred_and_r_dot_jp_matches_matvec_in_scratch_buffer() {
    use super::quadratic_pred_and_r_dot_jp;

    // Single-pass scratch matvec yields identical predicted reduction and directional dot.
    let j = DenseMatrix::from_row_major(4, 2, vec![1.0, 2.0, -3.0, 0.5, 2.0, -1.0, 0.25, 4.0]).expect("j");
    let r = [0.5, -1.5, 2.0, -0.25];
    let p = [0.3, -0.7];
    let mut jp_buf = vec![0.0_f64; 4];
    let (pred_num, r_dot_jp) = quadratic_pred_and_r_dot_jp(&j, &r, &p, &mut jp_buf).expect("quad pred");
    let jp_ref = j.matvec(&p).expect("matvec");
    let ref_r_dot_jp: f64 = r.iter().zip(jp_ref.iter()).map(|(a, b)| a * b).sum();
    let ref_jp_ss: f64 = jp_ref.iter().map(|v| v * v).sum();
    assert!((r_dot_jp - ref_r_dot_jp).abs() <= 1e-14);
    assert!((pred_num - (2.0 * ref_r_dot_jp - ref_jp_ss)).abs() <= 1e-14);
}
