use crate::types::DataPoint;

use super::{ReplicateRow, RunsTestResult, exact_runs_two_sided, group_pure_error_ss, replicates_lack_of_fit, stratified_runs_pmf};

fn runs_stratum(n_above: usize, n_below: usize) -> RunsTestResult {
    RunsTestResult { runs: 0, n_above, n_below, expected_runs: 0.0, p_too_few_runs: 1.0, p_two_sided: 1.0, deviates_significantly: false }
}

#[test]
fn replicates_lack_of_fit_guards_non_finite_and_extreme_n() {
    let inf_pts = vec![
        DataPoint {
            x: vec![1.0],
            y: 2.0,
            sd: Some(0.5),
            n: Some(f64::INFINITY),
            explicit_weight: None,
            source_subcolumn: 0,
            data_set_index: 0,
            row: 0,
        },
        DataPoint {
            x: vec![2.0],
            y: 3.0,
            sd: Some(0.5),
            n: Some(f64::INFINITY),
            explicit_weight: None,
            source_subcolumn: 0,
            data_set_index: 0,
            row: 1,
        },
    ];
    assert!(replicates_lack_of_fit(&inf_pts, 10.0, 4).is_none());

    let huge_pts = vec![
        DataPoint { x: vec![1.0], y: 2.0, sd: Some(0.5), n: Some(1e10), explicit_weight: None, source_subcolumn: 0, data_set_index: 0, row: 0 },
        DataPoint { x: vec![2.0], y: 3.0, sd: Some(0.5), n: Some(3.0), explicit_weight: None, source_subcolumn: 0, data_set_index: 0, row: 1 },
    ];
    assert!(replicates_lack_of_fit(&huge_pts, 10.0, 4).is_none());

    let valid_pts = vec![
        DataPoint { x: vec![1.0], y: 2.0, sd: Some(0.5), n: Some(1.0), explicit_weight: None, source_subcolumn: 0, data_set_index: 0, row: 0 },
        DataPoint { x: vec![2.0], y: 3.0, sd: Some(0.5), n: Some(3.0), explicit_weight: None, source_subcolumn: 0, data_set_index: 0, row: 1 },
    ];
    let res = replicates_lack_of_fit(&valid_pts, 5.0, 4).unwrap();
    assert_eq!(res.df_pure_error, 2);
    assert_eq!(res.df_lack_of_fit, 2);
}

#[test]
fn stratified_runs_pmf_exact_convolution_and_degenerate_strata() {
    // Empty input -> point mass at 0 runs.
    assert_eq!(stratified_runs_pmf(&[]), vec![1.0]);

    // Empty stratum (0, 0) is ignored; one-sided strata (k, 0) and (0, k) shift runs by +1.
    let shifted = stratified_runs_pmf(&[runs_stratum(0, 0), runs_stratum(3, 0), runs_stratum(0, 4)]);
    assert_eq!(shifted.len(), 3);
    assert!((shifted[0] - 0.0).abs() < 1e-15);
    assert!((shifted[1] - 0.0).abs() < 1e-15);
    assert!((shifted[2] - 1.0).abs() < 1e-15);

    // Exact Wald-Wolfowitz (1940) convolution of two non-trivial strata:
    // Stratum 1: (n1=2, n2=3) -> max_r = 5, P(2)=0.2, P(3)=0.3, P(4)=0.4, P(5)=0.1.
    // Stratum 2: (n1=2, n2=2) -> max_r = 4, P(2)=1/3, P(3)=1/3, P(4)=1/3.
    let pmf = stratified_runs_pmf(&[runs_stratum(2, 3), runs_stratum(2, 2)]);
    assert_eq!(pmf.len(), 10);
    let expected = [0.0, 0.0, 0.0, 0.0, 0.2 / 3.0, (0.2 + 0.3) / 3.0, (0.2 + 0.3 + 0.4) / 3.0, (0.3 + 0.4 + 0.1) / 3.0, (0.4 + 0.1) / 3.0, 0.1 / 3.0];
    let sum: f64 = pmf.iter().sum();
    assert!((sum - 1.0).abs() < 1e-12, "PMF sum = {sum}");
    for (r, (&got, &exp)) in pmf.iter().zip(expected.iter()).enumerate() {
        assert!((got - exp).abs() < 1e-12, "r={r}: got {got}, expected {exp}");
    }
}

#[test]
fn exact_runs_two_sided_matches_wald_wolfowitz_table() {
    // n1=2, n2=3: P(2)=0.2, P(3)=0.3, P(4)=0.4, P(5)=0.1.
    assert!((exact_runs_two_sided(5, 2, 3) - 0.1).abs() < 1e-12);
    assert!((exact_runs_two_sided(2, 2, 3) - 0.3).abs() < 1e-12);
    assert!((exact_runs_two_sided(3, 2, 3) - 0.6).abs() < 1e-12);
    assert!((exact_runs_two_sided(4, 2, 3) - 1.0).abs() < 1e-12);

    // Symmetric case n1=3, n2=3: P(2)=P(6)=0.1, P(3)=P(5)=0.2, P(4)=0.4.
    assert!((exact_runs_two_sided(2, 3, 3) - 0.2).abs() < 1e-12);
    assert!((exact_runs_two_sided(3, 3, 3) - 0.6).abs() < 1e-12);
    assert!((exact_runs_two_sided(4, 3, 3) - 1.0).abs() < 1e-12);
}

#[test]
fn group_pure_error_ss_partitions_within_and_between_and_guards_invalid() {
    // Empty and single-row groups return within_ss clamped to >= 0.
    assert_eq!(group_pure_error_ss(&[]), Some(0.0));
    assert_eq!(group_pure_error_ss(&[ReplicateRow { y: 3.0, n_f: 2.0, ss_within: 2.5 }]), Some(2.5));
    assert_eq!(group_pure_error_ss(&[ReplicateRow { y: 3.0, n_f: 2.0, ss_within: -0.25 }]), Some(0.0));
    assert_eq!(group_pure_error_ss(&[ReplicateRow { y: 3.0, n_f: 2.0, ss_within: f64::NAN }]), None);

    // Multi-row exact Draper & Smith (1998) pure-error partition:
    // n_sum = 2 + 4 = 6, y_bar = (2*2 + 4*5)/6 = 4.0,
    // ss_between = 2*(2-4)^2 + 4*(5-4)^2 = 12.0, ss_within = 1.5 + 3.0 = 4.5, total = 16.5.
    let rows = [ReplicateRow { y: 2.0, n_f: 2.0, ss_within: 1.5 }, ReplicateRow { y: 5.0, n_f: 4.0, ss_within: 3.0 }];
    let total = group_pure_error_ss(&rows).unwrap();
    assert!((total - 16.5).abs() < 1e-12, "got {total}");

    // Degenerate guards: non-positive n_sum, non-finite n_sum, non-finite y_bar.
    assert_eq!(group_pure_error_ss(&[ReplicateRow { y: 1.0, n_f: 0.0, ss_within: 0.0 }, ReplicateRow { y: 2.0, n_f: 0.0, ss_within: 0.0 }]), None);
    assert_eq!(
        group_pure_error_ss(&[ReplicateRow { y: 1.0, n_f: f64::INFINITY, ss_within: 0.0 }, ReplicateRow { y: 2.0, n_f: 1.0, ss_within: 0.0 }]),
        None
    );
    assert_eq!(
        group_pure_error_ss(&[ReplicateRow { y: f64::INFINITY, n_f: 1.0, ss_within: 0.0 }, ReplicateRow { y: 2.0, n_f: 1.0, ss_within: 0.0 }]),
        None
    );
}

#[test]
fn profile_root_verification_and_monotonicity_hold_at_small_scale_ss() {
    use curvebook_doc::CiBound;

    use super::{ProfileBracket, ProfileRayCtx, ProfileStep, trace_profile_endpoint, verify_profile_root};

    // At nanomolar scale (ss_min = 1e-18, ss_crit = 1.5e-18), root verification must
    // reject a mis-evaluated root (objective = 2.5e-18) rather than passing via `.max(1.0)`.
    let theta_hat = [1.0_f64];
    let cov = vec![vec![1.0_f64]];
    let ctx = ProfileRayCtx {
        k: 0,
        dir: 1.0,
        theta_hat: &theta_hat,
        ss_min: 1e-18,
        ss_crit: 1.5e-18,
        base_step: 0.5,
        box_limit: None,
        cov: &cov,
        cancelled: None,
    };
    let br = ProfileBracket { x_neg: 1.0, f_neg: -0.5e-18, w_neg: vec![1.0], x_pos: 2.0, f_pos: 0.5e-18, w_pos: vec![2.0] };
    let bad = verify_profile_root(&ctx, &br, 1.5, &mut |_k, val, _w| Some(ProfileStep { theta: vec![val], objective: 2.5e-18, converged: true }));
    assert_eq!(bad, CiBound::Open);

    let good = verify_profile_root(&ctx, &br, 1.5, &mut |_k, val, _w| {
        let obj = 1e-18 + 0.5e-18 * ((val - 1.0) / 0.5).powi(2);
        Some(ProfileStep { theta: vec![val], objective: obj, converged: true })
    });
    assert_eq!(good, CiBound::Finite(1.5));

    // Monotonicity guard must reject a branch-jumping profile at ss_min = 1e-18 that drops from
    // 1.2e-18 down to 0.5e-18 on the next step.
    let mut call_idx = 0_usize;
    let jumped = trace_profile_endpoint(&ctx, &mut |_k, val, _w| {
        call_idx += 1;
        let obj = match call_idx {
            1 => 1.2e-18,
            2 => 0.5e-18,
            _ => 2.0e-18,
        };
        Some(ProfileStep { theta: vec![val], objective: obj, converged: true })
    });
    assert_eq!(jumped, CiBound::Open);
}

#[test]
fn information_criteria_and_lrt_reject_zero_ss_without_1e300_fabrication() {
    use super::{compare_models_aicc, compare_models_lrt, compute_information_criteria};
    use curvebook_fit_models::error::FitError;

    assert!(matches!(compute_information_criteria(0.0, 10, 2), Err(FitError::InvalidParameter { name: "ss", .. })));
    assert!(matches!(compare_models_aicc(0.0, 2, 0.0, 3, 10), Err(FitError::InvalidParameter { name: "ss", .. })));

    let tied_lrt = compare_models_lrt(0.0, 8, 0.0, 7, 10, 0.05).unwrap();
    assert_eq!((tied_lrt.lr_statistic, tied_lrt.p_value, tied_lrt.preferred_complex_model), (0.0, 1.0, false));
    assert!(matches!(compare_models_lrt(5.0, 8, 0.0, 7, 10, 0.05), Err(FitError::InvalidParameter { name: "ss", .. })));
}

#[test]
fn replicates_lack_of_fit_homoscedasticity_and_runs_ignore_rounding_dust() {
    use super::{homoscedasticity_spearman_test, replicates_lack_of_fit_at_alpha, runs_test_with_scale_at_alpha};
    use curvebook_fit_models::types::DataPoint;

    // Constant non-dyadic replicates (Y = 0.1) have zero pure error -> lack-of-fit is undefined (None).
    let pts: Vec<DataPoint> = [1.0, 1.0, 2.0, 2.0, 3.0, 3.0, 4.0, 4.0].iter().map(|&x| DataPoint::xy(x, 0.1)).collect();
    assert!(replicates_lack_of_fit_at_alpha(&pts, 1e-34, 6, 0.05).is_none());

    // Rounding-dust predicted values or residuals must not trigger Spearman rho = +-1, P = 0.
    let yh_const = [0.3, 0.1 + 0.2, 0.3, 0.1 + 0.2, 0.3, 0.1 + 0.2];
    let res_dust = [-1.38e-17, -1.38e-17, 0.0, 1.38e-17, 1.38e-17, 1.38e-17];
    assert!(homoscedasticity_spearman_test(&yh_const, &res_dust, 0.05).is_none());
    let yh_ramp = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0];
    let abs_const_res = [0.3, -(0.1 + 0.2), 0.3, -(0.1 + 0.2), 0.3, -(0.1 + 0.2)];
    assert!(homoscedasticity_spearman_test(&yh_ramp, &abs_const_res, 0.05).is_none());

    // Scale-aware runs test drops <= 16 * EPS * y_scale rounding dust instead of fabricating runs.
    let runs = runs_test_with_scale_at_alpha(&res_dust, 0.1, 0.05);
    assert_eq!((runs.n_above, runs.n_below, runs.runs), (0, 0, 0));
    assert_eq!((runs.p_too_few_runs, runs.p_two_sided), (1.0, 1.0));
    assert!(!runs.deviates_significantly);

    // F30: n = 3 Spearman homoscedasticity cannot be significant (exact min P = 1/3) -> returns None.
    assert!(homoscedasticity_spearman_test(&[1.0, 2.0, 3.0], &[0.1, -0.2, 0.3], 0.05).is_none());
}

#[test]
fn compare_models_aicc_one_sided_zero_never_inverts_at_tiny_scale() {
    use super::compare_models_aicc;

    for tiny_ss in [1e-305_f64, 1e-310, 1e-320] {
        let cmp = compare_models_aicc(0.0, 3, tiny_ss, 2, 10).unwrap();
        assert_eq!(cmp.preferred_index, 0, "tiny_ss={tiny_ss:e}: aicc_a={} aicc_b={}", cmp.aicc_a, cmp.aicc_b);
        assert!(cmp.aicc_a < cmp.aicc_b, "tiny_ss={tiny_ss:e}: {} vs {}", cmp.aicc_a, cmp.aicc_b);
    }
}
