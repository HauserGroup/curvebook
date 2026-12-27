use super::*;
use crate::solver::layout::build_observations;
use crate::types::{DataPoint, DatasetSeries, EquationCategory, HookContext};
use curvebook_doc::WeightingScheme;

struct LinearIrlsModel;

impl ParametricModel for LinearIrlsModel {
    fn id(&self) -> &'static str {
        "test_linear_irls"
    }
    fn name(&self) -> &'static str {
        "Test Linear IRLS"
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
        vec![2.0, 0.0]
    }
}

fn make_obs(ds_local_idx: usize, x: f64, y: f64, sqrt_weight: f64) -> ObsRecord {
    ObsRecord { point: DataPoint::xy(x, y), ds_local_idx, sqrt_weight, rep_n: 1, ss_within: 0.0, raw_ss_within: 0.0 }
}

#[test]
fn poisson_deviance_step_halving_backtracks_into_positive_decreasing_step() {
    let model = LinearIrlsModel;
    let datasets = [DatasetSeries {
        data_set_index: 0,
        label: "counts".to_owned(),
        points: vec![DataPoint::xy(0.0, 2.0), DataPoint::xy(1.0, 4.0), DataPoint::xy(2.0, 6.0)],
        unknowns_y: Vec::new(),
        unknowns_x: Vec::new(),
        is_pre_summarized: false,
        column_title_value: None,
    }];
    let layout = ParameterLayout::build(&model, &datasets, &HookContext::default(), &[]).expect("layout");
    let obs = build_observations(&datasets, WeightingScheme::None, false).expect("obs");
    let bounds = layout.u_bounds();

    // curr_theta = [10.0, 0.0] => y_hat = [10, 10, 10], curr_dev > 0.
    // trial_theta = [-14.0, 0.0] => alpha=0.5 gives -2.0 (invalid), alpha=0.25 gives 4.0 (strictly lower deviance).
    let curr_theta = [10.0, 0.0];
    let curr_dev = poisson_deviance(&obs, &[10.0, 10.0, 10.0]).expect("curr_dev");
    let trial_theta = [-14.0, 4.0];

    let hit_all = poisson_deviance_step_halving(&PoissonStepHalvingInput {
        model: &model,
        layout: &layout,
        work_obs: &obs,
        curr_theta: &curr_theta,
        trial_theta: &trial_theta,
        active_indices: None,
        bounds: &bounds,
        curr_dev,
        sweep_order: None,
        cancelled: None,
    })
    .expect("step halving hit");
    assert!(hit_all.deviance < curr_dev);
    assert!(hit_all.y_hat.iter().all(|&mu| mu > 0.0));
    assert!((hit_all.theta[0] - 4.0).abs() < 1e-12);
    assert!((hit_all.theta[1] - 1.0).abs() < 1e-12);

    // With active_indices = Some(&[0]), slot 1 must remain untouched at 0.0.
    let hit_sub = poisson_deviance_step_halving(&PoissonStepHalvingInput {
        model: &model,
        layout: &layout,
        work_obs: &obs,
        curr_theta: &curr_theta,
        trial_theta: &trial_theta,
        active_indices: Some(&[0]),
        bounds: &bounds,
        curr_dev,
        sweep_order: None,
        cancelled: None,
    })
    .expect("active_indices step halving hit");
    assert!(hit_sub.deviance < curr_dev);
    assert!((hit_sub.theta[0] - 4.0).abs() < 1e-12);
    assert!((hit_sub.theta[1] - 0.0).abs() < 1e-12);

    // Uphill step (moving further away from counts [2, 4, 6]) must return None.
    let uphill = poisson_deviance_step_halving(&PoissonStepHalvingInput {
        model: &model,
        layout: &layout,
        work_obs: &obs,
        curr_theta: &curr_theta,
        trial_theta: &[50.0, 0.0],
        active_indices: None,
        bounds: &bounds,
        curr_dev,
        sweep_order: None,
        cancelled: None,
    });
    assert!(uphill.is_none());

    // Cancelled returns None immediately.
    let cancelled = AtomicBool::new(true);
    let aborted = poisson_deviance_step_halving(&PoissonStepHalvingInput {
        model: &model,
        layout: &layout,
        work_obs: &obs,
        curr_theta: &curr_theta,
        trial_theta: &trial_theta,
        active_indices: None,
        bounds: &bounds,
        curr_dev,
        sweep_order: None,
        cancelled: Some(&cancelled),
    });
    assert!(aborted.is_none());
}

#[test]
fn finalize_cauchy_weighted_residuals_recomputes_cauchy_weights_and_handles_non_finite() {
    let obs = [
        make_obs(0, 0.0, 2.0, 1.0),
        make_obs(0, 1.0, 4.1, 2.0),
        make_obs(0, 2.0, 5.9, 1.0),
        make_obs(0, 3.0, 20.0, 0.5),
        make_obs(0, 4.0, 10.0, 1.0),
    ];
    let y_hat = vec![2.0, 4.0, 6.0, 8.0, 10.0];
    let k_free = 2_usize;

    let mut out = LmRunOutput {
        theta: vec![2.0, 2.0],
        weighted_res: Vec::new(),
        y_hat: y_hat.clone(),
        j_mat: DenseMatrix::zeros(obs.len(), k_free).expect("j"),
        weighted_ss: 0.0,
        status: FitStatus::Converged,
        iterations: 1,
        final_max_g_cos: 0.0,
    };

    finalize_cauchy_weighted_residuals(&obs, &mut out, k_free);

    assert_eq!(out.status, FitStatus::Converged);
    assert_eq!(out.weighted_res.len(), obs.len());

    // Independent hand-derived oracle (Motulsky & Brown 2006 Cauchy robust weights):
    // raw weighted residuals: [0.0, 0.2, -0.1, 6.0, 0.0] => |r| sorted = [0.0, 0.0, 0.1, 0.2, 6.0].
    // Type-7 quantile at P68_NORMAL_PROB = 0.682689492 (idx = 2.730757968):
    //   q68 = 0.1730757968, RSDR = q68 * 5 / 3 = 0.2884596613333333.
    // Cauchy-weighted residuals r_i / sqrt(1 + (|r_i| / RSDR)^2):
    let expected_res = [0.0, 0.16435915904974238, -0.09448355388638488, 0.28812687099478385, 0.0];
    let expected_ss = 0.11895816890778471;
    for (i, &expected_r) in expected_res.iter().enumerate() {
        assert!((out.weighted_res[i] - expected_r).abs() < 1e-12, "idx={i}: got={} expected={expected_r}", out.weighted_res[i]);
    }
    assert!((out.weighted_ss - expected_ss).abs() < 1e-12, "got={} expected={expected_ss}", out.weighted_ss);

    // Non-finite prediction triggers ImpossibleWeights without overwriting weighted_res.
    let mut bad_out = out.clone();
    bad_out.y_hat[2] = f64::INFINITY;
    finalize_cauchy_weighted_residuals(&obs, &mut bad_out, k_free);
    assert_eq!(bad_out.status, FitStatus::ImpossibleWeights);
    assert_eq!(bad_out.weighted_res, out.weighted_res, "non-finite branch must leave weighted_res unchanged");
}

#[test]
fn canonical_obs_order_sorts_by_dataset_x_y_and_weight() {
    let already =
        [make_obs(0, 1.0, 2.0, 1.0), make_obs(0, 1.0, 2.0, 2.0), make_obs(0, 1.0, 3.0, 0.5), make_obs(0, 2.0, 1.0, 1.0), make_obs(1, 0.5, 1.0, 1.0)];
    assert!(canonical_obs_order(&already).is_none());

    let scrambled = [
        make_obs(1, 0.5, 1.0, 1.0), // rank 4
        make_obs(0, 1.0, 3.0, 0.5), // rank 2
        make_obs(0, 1.0, 2.0, 2.0), // rank 1
        make_obs(0, 2.0, 1.0, 1.0), // rank 3
        make_obs(0, 1.0, 2.0, 1.0), // rank 0
    ];
    let order = canonical_obs_order(&scrambled).expect("canonical permutation");
    assert_eq!(order, vec![4, 2, 1, 3, 0]);
}

#[test]
fn shared_poisson_fit_stores_deviance_in_per_dataset_weighted_ss() {
    use crate::solver::fit::fit_nonlinear;
    use crate::solver::results::SolverConfig;
    use curvebook_doc::{FitMethod, ParameterRule, ParameterScope};
    use curvebook_fit_models::library::get_builtin_model;

    // shared-parameter PoissonDeviance fit must store Poisson deviance (not Pearson chi^2)
    // in each FittedDatasetResult::weighted_ss, matching poisson_gof.deviance and summing to fit.weighted_ss.
    let model = get_builtin_model("straight_line").expect("straight_line");
    let ds0 = DatasetSeries {
        data_set_index: 0,
        label: "A".to_owned(),
        points: vec![DataPoint::xy(0.0, 1.0), DataPoint::xy(1.0, 9.0), DataPoint::xy(2.0, 4.0), DataPoint::xy(3.0, 20.0), DataPoint::xy(4.0, 11.0)],
        unknowns_y: Vec::new(),
        unknowns_x: Vec::new(),
        is_pre_summarized: false,
        column_title_value: None,
    };
    let ds1 = DatasetSeries {
        data_set_index: 1,
        label: "B".to_owned(),
        points: vec![DataPoint::xy(0.0, 3.0), DataPoint::xy(1.0, 2.0), DataPoint::xy(2.0, 15.0), DataPoint::xy(3.0, 8.0), DataPoint::xy(4.0, 25.0)],
        unknowns_y: Vec::new(),
        unknowns_x: Vec::new(),
        is_pre_summarized: false,
        column_title_value: None,
    };
    let cfg = SolverConfig {
        method: FitMethod::PoissonDeviance,
        compute_profile_ci: false,
        compute_bands: false,
        parameter_rules: vec![ParameterRule {
            name: "Slope".to_owned(),
            scope: ParameterScope::SharedGlobal,
            initial_override: Some(3.0),
            lower_bound: Some(0.0),
            upper_bound: None,
        }],
        ..SolverConfig::default()
    };
    let fit = fit_nonlinear(model.as_ref(), &[ds0, ds1], &HookContext::default(), &cfg).expect("shared poisson fit");
    assert_eq!(fit.status, FitStatus::Converged);
    let mut sum_ds_wss = 0.0_f64;
    for ds in &fit.datasets {
        let gof = ds.poisson_gof.as_ref().expect("per-dataset poisson_gof");
        assert!(
            (ds.weighted_ss - gof.deviance).abs() < 1e-10 * gof.deviance.abs().max(1.0),
            "ds {} weighted_ss={} != poisson_gof.deviance={} (pearson={})",
            ds.label,
            ds.weighted_ss,
            gof.deviance,
            gof.pearson_chi2
        );
        sum_ds_wss += ds.weighted_ss;
    }
    assert!(
        (sum_ds_wss - fit.weighted_ss).abs() < 1e-10 * fit.weighted_ss.abs().max(1.0),
        "sum(ds.weighted_ss)={sum_ds_wss} != fit.weighted_ss={}",
        fit.weighted_ss
    );
}

#[test]
fn weighted_gof_and_pure_error_scale_invariant_at_extreme_y() {
    use crate::solver::inference::{compute_weighted_gof, group_pure_error_ss_ls, obs_y_centered_ss, obs_y_ss};

    // under InvY2 (sqrt_weight = 1/|y|), extreme |y| = 1e-160 and 1e160 must match unit scale
    // without overflowing or underflowing sqrt_weight^2.
    let base_ys = [1.0_f64, 2.0, 4.0, 8.0];
    let mk_obs = |scale: f64| -> Vec<ObsRecord> {
        base_ys
            .iter()
            .enumerate()
            .map(|(i, &y)| {
                let ys = y * scale;
                make_obs(0, i as f64, ys, 1.0 / ys.abs())
            })
            .collect()
    };
    let obs_unit = mk_obs(1.0);
    let ss_unit = obs_y_ss(&obs_unit);
    let css_unit = obs_y_centered_ss(&obs_unit);
    let gof_unit = compute_weighted_gof(&obs_unit, 0.1, 4, 2);
    let pe_unit = group_pure_error_ss_ls(&obs_unit, &[0, 1, 2, 3]).expect("unit pure error");

    for scale in [1e-160_f64, 1e160_f64] {
        let obs_s = mk_obs(scale);
        let ss_s = obs_y_ss(&obs_s);
        let css_s = obs_y_centered_ss(&obs_s);
        let gof_s = compute_weighted_gof(&obs_s, 0.1, 4, 2);
        let pe_s = group_pure_error_ss_ls(&obs_s, &[0, 1, 2, 3]).expect("scaled pure error");

        assert!((ss_s - ss_unit).abs() < 1e-12 * ss_unit, "scale={scale:e} obs_y_ss={ss_s} vs {ss_unit}");
        assert!((css_s - css_unit).abs() < 1e-12 * css_unit, "scale={scale:e} obs_y_centered_ss={css_s} vs {css_unit}");
        assert!(
            (gof_s.weighted_r_squared.expect("wr2") - gof_unit.weighted_r_squared.expect("unit wr2")).abs() < 1e-12,
            "scale={scale:e} wr2={:?} vs {:?}",
            gof_s.weighted_r_squared,
            gof_unit.weighted_r_squared
        );
        assert!((pe_s - pe_unit).abs() < 1e-12 * pe_unit, "scale={scale:e} pe={pe_s} vs {pe_unit}");
    }
}
