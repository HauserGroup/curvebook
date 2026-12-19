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
