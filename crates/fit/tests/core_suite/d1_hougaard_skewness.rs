//! D1 oracle tests for per-parameter Hougaard skewness `g1` on multi-parameter fits (R28.24).
//!
//! Reference generator: `crates/fit/tests/reference/hougaard_skewness.py` (`mpmath 1.4.1`, `SciPy 1.18.1`).
//! It computes the leading-order skewness of each least-squares estimate from its definition, by
//! refitting perturbed data at 60 digits, without Hougaard's closed form that CurveBook evaluates.
//!
//! References:
//! - Hougaard, P. (1985). The appropriateness of the asymptotic distribution in a nonlinear regression model in relation to curvature. *Journal of the Royal Statistical Society, Series B* 47(1), 103–114.
//! - Ratkowsky, D. A. (1990). *Handbook of Nonlinear Regression Models*, ch. 2. Marcel Dekker.

use curvebook_doc::{ConvergenceStrictness, FitMethod, WeightingScheme};
use curvebook_fit::{FitStatus, SolverConfig, get_builtin_model};
use curvebook_testkit::oracle::{ActualValue, CaseFile};

use crate::common::{find_param, fit_with, series_xy};

#[test]
fn hougaard_g1_matches_definition_based_oracle_for_multi_parameter_fits() {
    let oracles = CaseFile::from_json_str("crates/fit/tests/oracles/hougaard_skewness.json", include_str!("../oracles/hougaard_skewness.json"))
        .expect("valid hougaard_skewness.json");
    for case_id in ["hougaard_one_phase_decay", "hougaard_4pl_unweighted", "hougaard_4pl_relative_square"] {
        let case = oracles.case(case_id).unwrap();
        let model_id = case.setting_str(&oracles.file, "model").unwrap();
        let weighting = match case.setting_str(&oracles.file, "weighting").unwrap() {
            "None" => WeightingScheme::None,
            "RelativeSquare" => WeightingScheme::RelativeSquare,
            other => panic!("{case_id}: unsupported weighting {other}"),
        };
        let model = get_builtin_model(model_id).unwrap();
        let xs = case.input_f64_vec(&oracles.file, "x").unwrap();
        let ys = case.input_f64_vec(&oracles.file, "y").unwrap();
        let ds = series_xy(0, case_id, &xs, &ys);
        let cfg = SolverConfig {
            method: FitMethod::LeastSquares,
            weighting,
            convergence_strictness: ConvergenceStrictness::Strict,
            compute_hougaard: true,
            compute_profile_ci: false,
            compute_bands: false,
            compute_runs_test: false,
            ..SolverConfig::default()
        };
        let fit = fit_with(model.as_ref(), std::slice::from_ref(&ds), &cfg);
        assert_eq!(fit.status, FitStatus::Converged, "{case_id}");
        let names: Vec<String> = model.param_names().to_vec();
        let mut actual: Vec<(String, ActualValue)> = Vec::new();
        for name in &names {
            let p = find_param(&fit, name);
            actual.push((name.clone(), ActualValue::from(p.estimate)));
            actual.push((format!("{name}.g1"), ActualValue::from(p.hougaard_g1)));
        }
        let refs: Vec<(&str, ActualValue)> = actual.iter().map(|(n, v)| (n.as_str(), v.clone())).collect();
        oracles.assert_case(case_id, &refs);
    }
}

#[test]
fn poisson_hougaard_g1_matches_between_grouped_row_means_and_expanded_replicates() {
    use curvebook_doc::ReplicateFitMode;
    use curvebook_fit::{DataPoint, DatasetSeries};

    let model = get_builtin_model("exponential_growth").unwrap();
    let xs = [0.0, 1.0, 2.0, 3.0, 4.0, 5.0];
    let ys = [5.0, 8.0, 12.0, 21.0, 33.0, 55.0];
    let rep_n = 4_usize;

    let mut expanded_pts = Vec::new();
    for (row, (&x, &y)) in xs.iter().zip(ys.iter()).enumerate() {
        for sub in 0..rep_n {
            let mut pt = DataPoint::xy(x, y);
            pt.row = row;
            pt.source_subcolumn = sub;
            expanded_pts.push(pt);
        }
    }
    let ds = DatasetSeries {
        data_set_index: 0,
        label: "Counts".to_owned(),
        points: expanded_pts,
        unknowns_y: Vec::new(),
        unknowns_x: Vec::new(),
        is_pre_summarized: false,
        column_title_value: None,
    };

    let cfg_expanded = SolverConfig {
        method: FitMethod::PoissonDeviance,
        weighting: WeightingScheme::None,
        replicate_fit_mode: ReplicateFitMode::IndividualReplicates,
        convergence_strictness: ConvergenceStrictness::Strict,
        compute_hougaard: true,
        compute_profile_ci: false,
        compute_bands: false,
        compute_runs_test: false,
        ..SolverConfig::default()
    };
    let cfg_grouped = SolverConfig { replicate_fit_mode: ReplicateFitMode::RowMeansOnly, ..cfg_expanded.clone() };

    let fit_expanded = fit_with(model.as_ref(), std::slice::from_ref(&ds), &cfg_expanded);
    let fit_grouped = fit_with(model.as_ref(), std::slice::from_ref(&ds), &cfg_grouped);
    assert_eq!(fit_expanded.status, FitStatus::Converged);
    assert_eq!(fit_grouped.status, FitStatus::Converged);

    for name in model.param_names() {
        let pe = find_param(&fit_expanded, name);
        let pg = find_param(&fit_grouped, name);
        assert!(pe.hougaard_g1.is_finite() && pe.hougaard_g1.abs() > 1e-6, "{name}: expected nonzero Hougaard g1, got {}", pe.hougaard_g1);
        assert!(
            (pe.estimate - pg.estimate).abs() <= 1e-7 * pe.estimate.abs().max(1.0),
            "{name} estimate mismatch: expanded={} grouped={}",
            pe.estimate,
            pg.estimate
        );
        assert!(
            (pe.hougaard_g1 - pg.hougaard_g1).abs() <= 1e-6 * pe.hougaard_g1.abs().max(1.0),
            "{name} Hougaard g1 mismatch: expanded={} grouped={}",
            pe.hougaard_g1,
            pg.hougaard_g1
        );
    }
}
