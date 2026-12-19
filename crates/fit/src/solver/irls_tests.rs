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

    let w_y_scale = obs.iter().map(|o| (o.point.y * o.sqrt_weight).abs()).fold(0.0_f64, f64::max).max(f64::MIN_POSITIVE);
    let abs_res: Vec<f64> = obs.iter().zip(y_hat.iter()).map(|(o, yh)| ((o.point.y - yh) * o.sqrt_weight).abs()).collect();
    let rsdr = compute_rsdr(&abs_res, k_free).max(1e-12 * w_y_scale);
    let mut expected_ss = 0.0_f64;
    for (i, (rec, &yh)) in obs.iter().zip(y_hat.iter()).enumerate() {
        let z = abs_res[i] / rsdr;
        let expected_r = (rec.point.y - yh) * rec.sqrt_weight / (1.0 + z * z).sqrt();
        assert!((out.weighted_res[i] - expected_r).abs() < 1e-12, "idx={i}: got={} expected={expected_r}", out.weighted_res[i]);
        expected_ss += expected_r * expected_r;
    }
    assert!((out.weighted_ss - expected_ss).abs() < 1e-12);

    // Non-finite prediction triggers ImpossibleWeights without overwriting weighted_res.
    let mut bad_out = out.clone();
    bad_out.y_hat[2] = f64::INFINITY;
    finalize_cauchy_weighted_residuals(&obs, &mut bad_out, k_free);
    assert_eq!(bad_out.status, FitStatus::ImpossibleWeights);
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
