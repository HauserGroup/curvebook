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
