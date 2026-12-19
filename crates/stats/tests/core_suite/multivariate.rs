//! Cross-crate multivariate / power / ROC / categorical tests retained in `curvebook-stats`.

use curvebook_math::ConfidenceLevel;
use curvebook_math::dist::{chi2_pdf, nct_cdf, nct_sf, student_t_isf, student_t_two_sided_isf};
use curvebook_math::linalg::DenseMatrix;
use curvebook_math::quad::gauss_legendre_32;
use curvebook_stats::power::{
    CorrelationPowerMethod, OneSidedDirection, PowerAnalysisRequest, PowerEffectSpec, PowerSolveTarget, PowerTestFamily, TailMode, solve_power,
};
use curvebook_testkit::assert_approx_eq;

#[test]
fn correlation_exact_hotelling_r_oracles_two_sided_and_one_sided() {
    let oracles =
        curvebook_testkit::oracle::CaseFile::from_json_str("multivariate_hotelling_r.json", include_str!("../oracles/multivariate_hotelling_r.json"))
            .unwrap();
    // Exact unconditional bivariate-normal distribution of sample correlation r
    // (Fisher 1915, Biometrika 10:507-521; Hotelling 1953, JRSS-B 15:193-232; Anderson 2003, Ch. 4).
    // Verified independently by both Hotelling hypergeometric PDF quadrature and chi^2_{n-1} mixture of nct(df=n-2).
    let cases = [
        (84.0, 0.3, 0.05, TailMode::TwoSided, "n84_r03_a05_two"),
        (84.0, 0.3, 0.05, TailMode::OneSided(OneSidedDirection::Greater), "n84_r03_a05_gt"),
        (84.0, -0.3, 0.05, TailMode::OneSided(OneSidedDirection::Greater), "n84_rm03_a05_gt"),
        (20.0, 0.5, 0.05, TailMode::TwoSided, "n20_r05_a05_two"),
        (50.0, 0.4, 0.01, TailMode::TwoSided, "n50_r04_a01_two"),
        (10.0, 0.6, 0.05, TailMode::TwoSided, "n10_r06_a05_two"),
    ];
    for (n, r, alpha, tail_mode, name) in cases {
        let mut req = PowerAnalysisRequest::correlation(r, alpha, 0.80).with_correlation_method(CorrelationPowerMethod::ExactTTransform);
        req.solve_target = PowerSolveTarget::Power;
        req.tail_mode = tail_mode;
        req.sample_size = Some(n);
        let res = solve_power(&req).unwrap();
        oracles.assert_assertion("hotelling_exact_r_power_and_sample_size", name, res.achieved_power);
    }

    // Solve sample size at rho=0.3, alpha=0.05, target power=0.80: continuous_n = 83.9292074693, n = 84.
    let n_res =
        solve_power(&PowerAnalysisRequest::correlation(0.3, 0.05, 0.80).with_correlation_method(CorrelationPowerMethod::ExactTTransform)).unwrap();
    assert_eq!(n_res.n_per_group, 84);
    oracles.assert_assertion("hotelling_exact_r_power_and_sample_size", "continuous_n_r03_a05_p80", n_res.continuous_n);

    // Independent cross-check against Fisher (1928) / Anderson Ch. 4 representation:
    // T = r * sqrt(n - 2) / sqrt(1 - r^2) | U ~ t_{n-2}(delta = rho / sqrt(1 - rho^2) * sqrt(U)), U ~ chi^2_{n-1}.
    let mixture_check = |n: f64, r: f64, alpha: f64, tail_mode: TailMode| -> f64 {
        let df_t = n - 2.0;
        let nu_u = n - 1.0;
        let f = r / (1.0 - r * r).sqrt();
        let lo = (nu_u - 10.0 * (2.0 * nu_u).sqrt()).max(1e-8);
        let hi = nu_u + 12.0 * (2.0 * nu_u).sqrt();
        let splits = [lo, (lo + nu_u) * 0.5, nu_u, (nu_u + hi) * 0.5, hi];
        let cond_pow = |u: f64| -> f64 {
            let delta = f * u.sqrt();
            let p_cond = match tail_mode {
                TailMode::TwoSided => {
                    let tc = student_t_two_sided_isf(alpha, df_t).unwrap();
                    nct_sf(tc, df_t, delta).unwrap() + nct_cdf(-tc, df_t, delta).unwrap()
                }
                TailMode::OneSided(OneSidedDirection::Greater) => {
                    let tc = student_t_isf(alpha, df_t).unwrap();
                    nct_sf(tc, df_t, delta).unwrap()
                }
                TailMode::OneSided(OneSidedDirection::Less) => {
                    let tc = student_t_isf(alpha, df_t).unwrap();
                    nct_cdf(-tc, df_t, delta).unwrap()
                }
            };
            p_cond * chi2_pdf(u, nu_u).unwrap()
        };
        splits.windows(2).map(|w| gauss_legendre_32(cond_pow, w[0], w[1])).sum()
    };

    for (n, r, alpha, tail) in [
        (12.0, 0.45, 0.05, TailMode::TwoSided),
        (25.0, -0.35, 0.05, TailMode::OneSided(OneSidedDirection::Less)),
        (60.0, 0.25, 0.01, TailMode::OneSided(OneSidedDirection::Greater)),
    ] {
        let mut req = PowerAnalysisRequest::correlation(r, alpha, 0.80).with_correlation_method(CorrelationPowerMethod::ExactTTransform);
        req.solve_target = PowerSolveTarget::Power;
        req.sample_size = Some(n);
        req.tail_mode = tail;
        let got = solve_power(&req).unwrap().achieved_power;
        let expected_mix = mixture_check(n, r, alpha, tail);
        assert_approx_eq(got, expected_mix, 1e-8, 1e-8, "Exact r matches chi2_{n-1} mixture of nct(n-2)");
    }

    // Null correlation r = 0 gives exact alpha across small and large n and all tail modes.
    for n in [2.5, 3.0, 10.0, 84.0] {
        for tail in [TailMode::TwoSided, TailMode::OneSided(OneSidedDirection::Greater), TailMode::OneSided(OneSidedDirection::Less)] {
            let mut req = PowerAnalysisRequest::correlation(0.0, 0.05, 0.80).with_correlation_method(CorrelationPowerMethod::ExactTTransform);
            req.solve_target = PowerSolveTarget::Power;
            req.sample_size = Some(n);
            req.tail_mode = tail;
            assert_approx_eq(solve_power(&req).unwrap().achieved_power, 0.05, 1e-12, 1e-12, "Null exact r == alpha");
        }
    }

    // Extreme-n / extreme-r stability and DetectableEffect roundtrip under ExactTTransform.
    for (n, r) in [(2.25, 0.5), (3.0, 0.99), (10_000.0, 0.03), (100_000.0, 0.9)] {
        let mut req = PowerAnalysisRequest::correlation(r, 0.05, 0.80).with_correlation_method(CorrelationPowerMethod::ExactTTransform);
        req.solve_target = PowerSolveTarget::Power;
        req.sample_size = Some(n);
        let p = solve_power(&req).unwrap().achieved_power;
        assert!(p.is_finite() && (0.0..=1.0).contains(&p) && p > 0.05, "invalid exact power {p} at n={n}, r={r}");
    }

    let mut eff_req = PowerAnalysisRequest::correlation(0.3, 0.05, 0.80).with_correlation_method(CorrelationPowerMethod::ExactTTransform);
    eff_req.solve_target = PowerSolveTarget::DetectableEffect;
    eff_req.sample_size = Some(84.0);
    let det = solve_power(&eff_req).unwrap();
    let mut check_pow =
        PowerAnalysisRequest::correlation(det.effect_size, 0.05, 0.80).with_correlation_method(CorrelationPowerMethod::ExactTTransform);
    check_pow.solve_target = PowerSolveTarget::Power;
    check_pow.sample_size = Some(84.0);
    assert_approx_eq(solve_power(&check_pow).unwrap().achieved_power, 0.80, 1e-10, 1e-10, "ExactTTransform effect_size roundtrip");
}

#[test]
fn correlation_and_simple_linear_regression_n_convention_alignment() {
    // Cohen (1988, Ch. 9, Eq. 9.2.3, p. 414) and Chow, Shao & Wang (2008, §10.2):
    // Fixed-x slope t-test (CorrelationPowerMethod::ConditionalSlopeT) and SimpleLinearRegression
    // share df = n - 2 and lambda = n * f^2 where f^2 = r^2 / (1 - r^2) = R^2 / (1 - R^2).
    for (r, alpha, target_pow) in [(0.3_f64, 0.05, 0.80), ((0.15_f64 / 1.15_f64).sqrt(), 0.05, 0.80), (0.45, 0.01, 0.90)] {
        let r2 = r * r;
        let f2 = r2 / (1.0 - r2);

        let corr_n =
            solve_power(&PowerAnalysisRequest::correlation(r, alpha, target_pow).with_correlation_method(CorrelationPowerMethod::ConditionalSlopeT))
                .unwrap();
        let mut reg_r2_req = PowerAnalysisRequest::new(PowerTestFamily::SimpleLinearRegression).with_effect(PowerEffectSpec::RSquared(r2));
        reg_r2_req.alpha = alpha;
        reg_r2_req.target_power = Some(target_pow);
        let reg_r2_n = solve_power(&reg_r2_req).unwrap();

        let mut reg_f2_req = PowerAnalysisRequest::new(PowerTestFamily::SimpleLinearRegression).with_effect(PowerEffectSpec::Standardized(f2));
        reg_f2_req.alpha = alpha;
        reg_f2_req.target_power = Some(target_pow);
        let reg_f2_n = solve_power(&reg_f2_req).unwrap();

        assert_eq!(corr_n.n_per_group, reg_r2_n.n_per_group);
        assert_eq!(corr_n.n_per_group, reg_f2_n.n_per_group);
        assert_approx_eq(
            corr_n.continuous_n,
            reg_r2_n.continuous_n,
            1e-11,
            1e-11,
            "Correlation ConditionalSlopeT vs Regression RSquared continuous_n",
        );
        assert_approx_eq(corr_n.continuous_n, reg_f2_n.continuous_n, 1e-11, 1e-11, "Correlation ConditionalSlopeT vs Regression f2 continuous_n");
        assert_approx_eq(corr_n.achieved_power, reg_r2_n.achieved_power, 1e-12, 1e-12, "Aligned achieved_power");
    }

    // Signed RegressionSlope alignment across TwoSided and OneSided(Less) with negative correlation.
    let r_neg = -0.35_f64;
    let beta1 = -0.7_f64;
    let sigma_x = 1.5_f64;
    let sigma_eps = (beta1.abs() * sigma_x) * (1.0 - r_neg * r_neg).sqrt() / r_neg.abs();
    for tail in [TailMode::TwoSided, TailMode::OneSided(OneSidedDirection::Less)] {
        let mut c_req = PowerAnalysisRequest::correlation(r_neg, 0.05, 0.80)
            .with_correlation_method(CorrelationPowerMethod::ConditionalSlopeT)
            .with_target(PowerSolveTarget::Power)
            .with_sample_size(60.0);
        c_req.tail_mode = tail;
        let mut r_req = PowerAnalysisRequest::new(PowerTestFamily::SimpleLinearRegression)
            .with_effect(PowerEffectSpec::RegressionSlope { beta1, sigma_x, sigma_eps })
            .with_target(PowerSolveTarget::Power)
            .with_sample_size(60.0);
        r_req.tail_mode = tail;
        let c_ev = solve_power(&c_req).unwrap();
        let r_ev = solve_power(&r_req).unwrap();
        assert_approx_eq(c_ev.achieved_power, r_ev.achieved_power, 1e-12, 1e-12, "Signed slope vs negative correlation power alignment");
    }

    // Detectable effect roundtrip equivalence: r^2 == implied_r_squared == f^2 / (1 + f^2).
    let mut c_det = PowerAnalysisRequest::correlation(0.3, 0.05, 0.80)
        .with_correlation_method(CorrelationPowerMethod::ConditionalSlopeT)
        .with_target(PowerSolveTarget::DetectableEffect)
        .with_sample_size(55.0);
    c_det.alpha = 0.05;
    let mut r_det = PowerAnalysisRequest::new(PowerTestFamily::SimpleLinearRegression)
        .with_effect(PowerEffectSpec::Standardized(0.15))
        .with_target(PowerSolveTarget::DetectableEffect)
        .with_sample_size(55.0);
    r_det.alpha = 0.05;
    let c_eff = solve_power(&c_det).unwrap();
    let r_eff = solve_power(&r_det).unwrap();
    let f2_solved = r_eff.effect_size;
    assert_approx_eq(c_eff.effect_size.powi(2), f2_solved / (1.0 + f2_solved), 1e-10, 1e-10, "Detectable r^2 == f^2/(1+f^2)");

    // Exact bivariate-normal r (n=84 at rho=0.3) vs aligned fixed-x slope (n=82 at r=0.3, R^2=0.09).
    let exact_r_n =
        solve_power(&PowerAnalysisRequest::correlation(0.3, 0.05, 0.80).with_correlation_method(CorrelationPowerMethod::ExactTTransform)).unwrap();
    let fixed_x_n =
        solve_power(&PowerAnalysisRequest::correlation(0.3, 0.05, 0.80).with_correlation_method(CorrelationPowerMethod::ConditionalSlopeT)).unwrap();
    assert_eq!(exact_r_n.n_per_group, 84);
    assert_eq!(fixed_x_n.n_per_group, 82);
}

#[test]
fn spearman_asymmetric_ties_roc_zero_se_and_clustering_scale_invariance() {
    use curvebook_doc::{ClusterDistance, ClusterLinkage, RocCiMethod};
    use curvebook_stats::multivariate::{hierarchical_clustering_with_metrics, pairwise_distance_matrix, spearman_correlation};
    use curvebook_stats::roc::{compare_roc_unpaired, roc_curve_analysis};

    // CB-713: n=10 asymmetric ties with rho=-1.0 has exact two-sided p = 1/45 and sign invariance.
    let x = [0.0, 0.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0];
    let y = [1.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0];
    let sp_neg = spearman_correlation(&x, &y).expect("spearman neg");
    let sp_pos = spearman_correlation(&x, &x).expect("spearman pos");
    assert!((sp_neg.p_value - 1.0 / 45.0).abs() < 1e-12, "p_neg={}", sp_neg.p_value);
    assert!((sp_neg.p_value - sp_pos.p_value).abs() < 1e-12, "sign invariance broken: {} vs {}", sp_neg.p_value, sp_pos.p_value);

    // CB-714: Zero-SE ROC comparison with non-zero auc_diff returns z = +inf, p = 0.0.
    let r1 = roc_curve_analysis(&[0.0, 0.1, 0.2], &[0.8, 0.9, 1.0], RocCiMethod::DeLong, ConfidenceLevel::DEFAULT_95).expect("roc1");
    let r2 = roc_curve_analysis(&[0.8, 0.9, 1.0], &[0.0, 0.1, 0.2], RocCiMethod::DeLong, ConfidenceLevel::DEFAULT_95).expect("roc2");
    let cmp = compare_roc_unpaired(&r1, &r2);
    assert!(cmp.auc_diff > 0.5 && cmp.z_statistic.is_infinite() && cmp.z_statistic > 0.0 && cmp.p_value == 0.0);

    // CB-818: Cosine and Pearson clustering distances are scale-invariant at 1e-8 and 1e100.
    for scale in [1e-8_f64, 1e100_f64] {
        let rows = vec![vec![scale, 0.0], vec![2.0 * scale, 0.0], vec![-scale, 0.0]];
        let d_cos = pairwise_distance_matrix(&rows, ClusterDistance::Cosine).expect("cosine");
        assert!(d_cos[0][1].abs() < 1e-12, "scale={scale} parallel cosine={}", d_cos[0][1]);
        assert!((d_cos[0][2] - 2.0).abs() < 1e-12, "scale={scale} antipodal cosine={}", d_cos[0][2]);
        let rows_p = vec![vec![1.0 * scale, 2.0 * scale, 3.0 * scale], vec![2.0 * scale, 4.0 * scale, 6.0 * scale]];
        let d_pear = pairwise_distance_matrix(&rows_p, ClusterDistance::Pearson).expect("pearson");
        assert!(d_pear[0][1].abs() < 1e-12, "scale={scale} pearson={}", d_pear[0][1]);
    }

    // CB-799: Lance-Williams Ward/Centroid at 1e160 must not overflow to NaN -> 0.0.
    let big_rows = vec![vec![0.0, 0.0], vec![1e160, 0.0], vec![0.0, 2e160], vec![3e160, 4e160]];
    let merges = hierarchical_clustering_with_metrics(&big_rows, ClusterDistance::Euclidean, ClusterLinkage::Ward).expect("ward 1e160");
    assert!(merges.iter().all(|m| m.distance.is_finite() && m.distance > 1e159), "merges={merges:?}");
}

#[test]
fn cancellation_for_clustering_mice_pca_and_fisher_rxc() {
    use curvebook_stats::CancellableStatsError;
    use curvebook_stats::categorical::fisher_exact_rxc_cancellable;
    use curvebook_stats::multivariate::{MultipleImputationConfig, mice_predictive_mean_matching_cancellable, pca_analysis_cancellable};
    use std::sync::atomic::AtomicBool;

    let cancel = AtomicBool::new(true);
    let counts = vec![vec![5_u64, 3, 2], vec![2, 6, 4], vec![1, 2, 7]];
    assert!(matches!(fisher_exact_rxc_cancellable(&counts, Some(&cancel)), Err(CancellableStatsError::Cancelled)));

    let mat = DenseMatrix::from_row_major(5, 2, vec![1.0, 2.0, 2.0, 3.0, 3.0, 5.0, 4.0, 6.0, 5.0, 9.0]).unwrap();
    let labels = vec!["X1".to_owned(), "X2".to_owned()];
    assert!(matches!(pca_analysis_cancellable(&mat, &labels, true, Some(7), Some(&cancel)), Err(CancellableStatsError::Cancelled)));

    let cols = vec![vec![Some(1.0), Some(2.0), None, Some(4.0)], vec![Some(2.0), None, Some(6.0), Some(8.0)]];
    let cfg = MultipleImputationConfig {
        imputations_m: 3,
        max_iters: 2,
        seed: 7,
        response_col: None,
        predictor_cols: Vec::new(),
        confidence: ConfidenceLevel::DEFAULT_95,
    };
    assert!(matches!(mice_predictive_mean_matching_cancellable(&labels, &cols, &cfg, Some(&cancel)), Err(CancellableStatsError::Cancelled)));
}
