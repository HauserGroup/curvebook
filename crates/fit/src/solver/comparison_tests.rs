use super::*;
use curvebook_doc::IdentifiabilityMode;

#[test]
fn comparison_refit_config_strips_unused_extras_and_preserves_needed_diagnostics() {
    let base = SolverConfig {
        compute_profile_ci: true,
        compute_hougaard: true,
        compute_bands: true,
        compute_prediction_bands: true,
        curve_overlay_segments: 256,
        interpolate_unknowns: true,
        compute_homoscedasticity: true,
        compute_normality: true,
        compute_runs_test: true,
        compute_lack_of_fit: true,
        identifiability_mode: None,
        identify_unstable_parameters: false,
        ..SolverConfig::default()
    };

    let stripped = comparison_refit_config(&base, false, None);
    assert!(!stripped.compute_profile_ci);
    assert!(!stripped.compute_hougaard);
    assert!(!stripped.compute_bands);
    assert!(!stripped.compute_prediction_bands);
    assert_eq!(stripped.curve_overlay_segments, 0);
    assert!(!stripped.interpolate_unknowns);
    assert!(!stripped.compute_homoscedasticity);
    assert!(!stripped.compute_normality);
    assert!(!stripped.compute_runs_test);
    assert!(!stripped.compute_lack_of_fit);

    let with_ident = SolverConfig { identifiability_mode: Some(IdentifiabilityMode::IdentifyUnstableParameters), ..base.clone() };
    let kept_prof = comparison_refit_config(&with_ident, false, None);
    assert!(kept_prof.compute_profile_ci);
    assert!(!kept_prof.compute_hougaard);

    let rules = FitFlagRules { min_normality_p: Some(0.05), min_runs_or_lof_p: Some(0.05), ..FitFlagRules::default() };
    let with_rules = comparison_refit_config(&base, true, Some(&rules));
    assert!(with_rules.compute_normality);
    assert!(with_rules.compute_runs_test);
    assert!(with_rules.compute_lack_of_fit);
    assert!(!with_rules.compute_homoscedasticity);
}
