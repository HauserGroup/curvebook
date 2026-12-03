//! Independent D1 oracle tests closing coverage gaps in `curvebook-stats`.
//!
//! Provenance:
//! - Black-box reference values were computed in base R 4.5.2 (`cov2cor`, exact Huber-White
//!   sandwich `B M B`, `survival::coxph` + `survival::survfit`, `cluster::silhouette`, `hclust`,
//!   `prcomp(..., scale.=TRUE)`, `TukeyHSD(..., conf.level=0.90|0.99)`) and Cohen (1988) /
//!   Hosmer & Lemeshow (2000) published formulas.

use curvebook_doc::{ClusterDistance, ClusterLinkage, PcaRetentionRule, SurvivalObservation, SurvivalStatus};
use curvebook_math::ConfidenceLevel;
use curvebook_math::linalg::matrix::DenseMatrix;
use curvebook_stats::cox_ext::{cox_aic_and_aicc_by_events, predict_cox_profile_survival};
use curvebook_stats::glm_ext::{compute_glm_sandwich_cov, compute_hosmer_lemeshow_bins, cov_to_correlation_rows, dense_cov_to_correlation_rows};
use curvebook_stats::multiplicity::{GroupComparisonInput, MultiplicityProcedure, compare_groups_with_confidence};
use curvebook_stats::multivariate::{
    compute_mean_silhouette_from_dist, hierarchical_clustering_pairwise_complete, pairwise_distance_matrix, pca_analysis,
    select_pca_retained_components,
};
use curvebook_stats::power::{
    cohens_d_from_means, cohens_dz_from_correlation, cohens_f_from_means, cohens_f2_from_r_squared, cohens_f2_from_slope, paired_sd_from_correlation,
};
use curvebook_stats::survival::{CoxBaselinePoint, two_cohort_hazard_ratio};

fn assert_close(label: &str, actual: f64, expected: f64, rel_tol: f64, abs_tol: f64) {
    assert!(actual.is_finite(), "{label}: expected finite {expected:.16e}, got {actual:?}");
    let err = (actual - expected).abs();
    let limit = abs_tol.max(rel_tol * expected.abs());
    assert!(err <= limit, "{label}: actual={actual:.16e}, expected={expected:.16e}, err={err:.3e} > limit={limit:.3e}");
}

#[test]
fn glm_cov_to_corr_sandwich_and_hosmer_lemeshow_match_r_4_5_2() {
    let cov_rows = vec![vec![4.0, 1.2, -0.8], vec![1.2, 9.0, 2.7], vec![-0.8, 2.7, 16.0]];
    let cov_mat = DenseMatrix::from_row_major(3, 3, vec![4.0, 1.2, -0.8, 1.2, 9.0, 2.7, -0.8, 2.7, 16.0]).unwrap();
    let corr_rows = cov_to_correlation_rows(&cov_rows);
    let corr_dense = dense_cov_to_correlation_rows(&cov_mat);
    // oracle: R 4.5.2 cov2cor(matrix(c(4,1.2,-0.8, 1.2,9,2.7, -0.8,2.7,16), 3, 3, byrow=TRUE))
    let expected_corr = [[1.0, 0.2, -0.1], [0.2, 1.0, 0.225], [-0.1, 0.225, 1.0]];
    for i in 0..3 {
        for j in 0..3 {
            assert_close(&format!("cov2cor[{i},{j}]"), corr_rows[i][j], expected_corr[i][j], 1e-13, 1e-14);
            assert_close(&format!("dense_cov2cor[{i},{j}]"), corr_dense[i][j], expected_corr[i][j], 1e-13, 1e-14);
        }
    }

    // Huber-White sandwich covariance HC0 (scale=1.0) and HC1 (scale=6/4=1.5).
    let x = DenseMatrix::from_row_major(6, 2, vec![1.0, 1.0, 1.0, 2.0, 1.0, 3.0, 1.0, 4.0, 1.0, 5.0, 1.0, 6.0]).unwrap();
    let u = [0.5, -0.8, 0.3, 1.2, -0.6, -0.6];
    // Bread B = (X^T X)^-1 for x = 1..6: [[13/15, -1/5], [-1/5, 2/35]]
    let bread = DenseMatrix::from_row_major(2, 2, vec![13.0 / 15.0, -0.2, -0.2, 2.0 / 35.0]).unwrap();
    let hc0 = compute_glm_sandwich_cov(&x, &u, &bread, 1.0).unwrap();
    let hc1 = compute_glm_sandwich_cov(&x, &u, &bread, 6.0 / 4.0).unwrap();
    // oracle: R 4.5.2 B %*% t(X) %*% diag(u^2) %*% X %*% B (HC0 and HC1 = 6/4 * HC0)
    let hc0_exp = [0.309_688_888_888_888_46, -0.068_609_523_809_523_75, -0.068_609_523_809_523_75, 0.021_044_897_959_183_653];
    let hc1_exp = [0.464_533_333_333_332_7, -0.102_914_285_714_285_62, -0.102_914_285_714_285_62, 0.031_567_346_938_775_48];
    for r in 0..2 {
        for c in 0..2 {
            assert_close(&format!("hc0[{r},{c}]"), hc0.get(r, c).unwrap(), hc0_exp[r * 2 + c], 1e-12, 1e-14);
            assert_close(&format!("hc1[{r},{c}]"), hc1.get(r, c).unwrap(), hc1_exp[r * 2 + c], 1e-12, 1e-14);
        }
    }

    // Hosmer-Lemeshow calibration bins: sum(count) == n, sum(observed) == sum(y), sum(expected) == sum(p).
    let y = [0.0, 0.0, 0.0, 1.0, 0.0, 1.0, 1.0, 0.0, 1.0, 1.0, 1.0, 1.0];
    let p = [0.05, 0.12, 0.18, 0.25, 0.35, 0.45, 0.55, 0.62, 0.72, 0.80, 0.88, 0.95];
    let bins = compute_hosmer_lemeshow_bins(&y, &p, 4);
    assert_eq!(bins.len(), 4);
    let total_n: usize = bins.iter().map(|b| b.count).sum();
    let total_obs: f64 = bins.iter().map(|b| b.observed_events).sum();
    let total_exp: f64 = bins.iter().map(|b| b.expected_events).sum();
    assert_eq!(total_n, 12);
    // oracle: Hosmer & Lemeshow (2000) exact bin totals sum(y) = 7, sum(p) = 5.92
    assert_close("hl_total_obs", total_obs, 7.0, 1e-13, 1e-14);
    assert_close("hl_total_exp", total_exp, 5.92, 1e-13, 1e-14);
    assert!(compute_hosmer_lemeshow_bins(&[0.0, 1.0], &[0.2, 0.8], 4).is_empty());
}

#[test]
fn cox_profile_survival_aic_aicc_and_hr_opt_match_r_4_5_2() {
    // oracle: R 4.5.2 survival::coxph(Surv(time, status) ~ x, ties="breslow") and AIC()
    let (aic, aicc) = cox_aic_and_aicc_by_events(-11.389_644_348_879_605, 1, 7);
    assert_close("cox_aic", aic, 24.779_288_697_759_21, 1e-12, 1e-13);
    assert_close("cox_aicc", aicc, 25.579_288_697_759_21, 1e-12, 1e-13);
    // Degenerate small n_events <= k + 1 yields +Inf AICc.
    let (_, aicc_inf) = cox_aic_and_aicc_by_events(-10.0, 2, 3);
    assert!(aicc_inf.is_infinite());

    // Mean-centered baseline survival from R 4.5.2 survfit(fit_cox, newdata=data.frame(x=1), stype=2, ctype=1).
    let sf_centered: [(f64, f64); 7] = [
        (1.0, 0.905_386_547_660_548),
        (2.0, 0.706_451_842_977_944),
        (3.0, 0.596_446_221_977_058_4),
        (4.0, 0.461_164_772_501_976_13),
        (5.0, 0.319_908_879_782_397_74),
        (6.0, 0.187_254_018_532_567_3),
        (7.0, 0.187_254_018_532_567_3),
    ];
    let baseline: Vec<CoxBaselinePoint> = sf_centered.iter().map(|&(t, s)| CoxBaselinePoint { time: t, cum_hazard: -s.ln(), survival: s }).collect();
    let pred_x2 = predict_cox_profile_survival(&baseline, &[1.0], &[-0.142_521_241_990_800_82], &[2.0]).unwrap();
    // oracle: R 4.5.2 survival::survfit(fit_cox, newdata=data.frame(x=2), stype=2, ctype=1)$surv
    let exp_x2 = [
        0.917_419_167_658_181_3,
        0.739_825_091_320_140_4,
        0.638_825_659_111_038_6,
        0.511_100_619_177_322_6,
        0.372_198_039_386_730_63,
        0.233_923_981_728_574_3,
        0.233_923_981_728_574_3,
    ];
    for (pt, &exp_s) in pred_x2.iter().zip(&exp_x2) {
        assert_close(&format!("cox_profile_surv(t={})", pt.time), pt.survival, exp_s, 1e-12, 1e-13);
    }
    assert!(predict_cox_profile_survival(&baseline, &[1.0], &[-0.14], &[f64::NAN]).is_err());

    // Mantel-Haenszel & Peto one-step HR opt accessors on two cohorts.
    let arm_a = [
        SurvivalObservation { row: 0, time: 2.0, status: SurvivalStatus::Event },
        SurvivalObservation { row: 1, time: 4.0, status: SurvivalStatus::Event },
        SurvivalObservation { row: 2, time: 6.0, status: SurvivalStatus::Censored },
        SurvivalObservation { row: 3, time: 8.0, status: SurvivalStatus::Event },
    ];
    let arm_b = [
        SurvivalObservation { row: 0, time: 5.0, status: SurvivalStatus::Event },
        SurvivalObservation { row: 1, time: 7.0, status: SurvivalStatus::Event },
        SurvivalObservation { row: 2, time: 9.0, status: SurvivalStatus::Censored },
        SurvivalObservation { row: 3, time: 11.0, status: SurvivalStatus::Event },
    ];
    let hr = two_cohort_hazard_ratio(&arm_a, &arm_b, ConfidenceLevel::DEFAULT_95).unwrap();
    assert!(hr.mantel_haenszel_hr_opt().is_some_and(|v| v > 1.0));
    assert!(hr.peto_one_step_hr_opt().is_some_and(|v| v > 1.0));
}

#[test]
fn clustering_silhouette_pairwise_hclust_and_pca_retention_match_r_4_5_2() {
    let pts = vec![vec![0.0, 0.0], vec![0.0, 1.0], vec![1.0, 0.0], vec![10.0, 10.0], vec![10.0, 11.0], vec![11.0, 10.0]];
    let dmat = pairwise_distance_matrix(&pts, ClusterDistance::Euclidean).unwrap();
    let mean_sil = compute_mean_silhouette_from_dist(&dmat, &[0, 0, 0, 1, 1, 1], 2);
    // oracle: R 4.5.2 mean(cluster::silhouette(c(1,1,1,2,2,2), dist(pts))[, 3])
    assert_close("mean_silhouette", mean_sil, 0.919_622_228_115_485_1, 1e-12, 1e-13);

    // Complete-linkage hierarchical clustering with pairwise-complete rows matches R hclust(dist(pts), "complete").
    let opt_rows: Vec<Vec<Option<f64>>> = pts.iter().map(|r| r.iter().map(|&v| Some(v)).collect()).collect();
    let merges = hierarchical_clustering_pairwise_complete(&opt_rows, 2, ClusterDistance::Euclidean, ClusterLinkage::Complete).unwrap().unwrap();
    // oracle: R 4.5.2 hclust(dist(pts), method="complete")$height
    let exp_heights = [1.0, 1.0, std::f64::consts::SQRT_2, std::f64::consts::SQRT_2, 14.866_068_747_318_506];
    assert_eq!(merges.len(), exp_heights.len());
    for (m, &eh) in merges.iter().zip(&exp_heights) {
        assert_close("hclust_distance", m.distance, eh, 1e-12, 1e-13);
    }

    // PCA eigenvalues & retention rules against R 4.5.2 prcomp(X, center=TRUE, scale.=TRUE).
    let x_pca = DenseMatrix::from_row_major(
        10,
        3,
        vec![
            2.5, 2.4, 1.0, 0.5, 0.7, 3.0, 2.2, 2.9, 1.5, 1.9, 2.2, 2.0, 3.1, 3.0, 0.5, 2.3, 2.7, 1.2, 2.0, 1.6, 2.5, 1.0, 1.1, 3.2, 1.5, 1.6, 2.8,
            1.1, 0.9, 3.1,
        ],
    )
    .unwrap();
    let labels = vec!["X1".to_string(), "X2".to_string(), "X3".to_string()];
    let pca = pca_analysis(&x_pca, &labels, true, None).unwrap();
    // oracle: R 4.5.2 prcomp(X_pca, center=TRUE, scale.=TRUE)$sdev^2
    let exp_eigs = [2.858_447_233_386_132, 0.074_361_916_924_946_98, 0.067_190_849_688_920_8];
    for (i, &ev) in exp_eigs.iter().enumerate() {
        assert_close(&format!("pca_eig[{i}]"), pca.eigenvalues[i], ev, 1e-11, 1e-12);
    }
    assert_eq!(select_pca_retained_components(&pca, PcaRetentionRule::KaiserOrParallel).unwrap(), 1);
    assert_eq!(select_pca_retained_components(&pca, PcaRetentionRule::EigenvalueCutoff(0.07)).unwrap(), 2);
    assert_eq!(select_pca_retained_components(&pca, PcaRetentionRule::CumulativeVariancePercent(96.0)).unwrap(), 2);
    assert_eq!(select_pca_retained_components(&pca, PcaRetentionRule::FixedCount(2)).unwrap(), 2);
    assert_eq!(select_pca_retained_components(&pca, PcaRetentionRule::SelectAll).unwrap(), 3);
    assert!(select_pca_retained_components(&pca, PcaRetentionRule::FixedCount(0)).is_err());
}

#[test]
fn power_effect_size_converters_and_multiplicity_confidence_match_oracles() {
    // Cohen (1988) exact effect-size conversion formulas.
    // oracle: Cohen (1988) ch. 2, 8, 9 exact algebraic definitions
    assert_close("cohens_d_from_means", cohens_d_from_means(12.0, 10.0, 4.0).unwrap(), 0.5, 1e-14, 1e-15);
    assert_close("paired_sd_from_correlation", paired_sd_from_correlation(5.0, 0.5).unwrap(), 5.0, 1e-14, 1e-15);
    assert_close("cohens_dz_from_correlation", cohens_dz_from_correlation(2.5, 5.0, 0.5).unwrap(), 0.5, 1e-14, 1e-15);
    assert_close("cohens_f_from_means", cohens_f_from_means(&[10.0, 12.0, 14.0], 4.0).unwrap(), (8.0_f64 / 3.0).sqrt() / 4.0, 1e-14, 1e-15);
    assert_close("cohens_f2_from_r_squared", cohens_f2_from_r_squared(0.2).unwrap(), 0.25, 1e-14, 1e-15);
    assert_close("cohens_f2_from_slope", cohens_f2_from_slope(2.0, 3.0, 4.0).unwrap(), 2.25, 1e-14, 1e-15);

    // Degenerate parameter guards.
    assert!(cohens_d_from_means(1.0, 0.0, 0.0).is_err());
    assert!(paired_sd_from_correlation(1.0, 1.0).is_err());
    assert!(cohens_f_from_means(&[1.0], 1.0).is_err());
    assert!(cohens_f2_from_r_squared(1.0).is_err());
    assert!(cohens_f2_from_slope(1.0, 1.0, 0.0).is_err());

    // compare_groups_with_confidence at 90% and 99% CI against R 4.5.2 TukeyHSD.
    let groups = [
        GroupComparisonInput { index: 0, label: "A".into(), n: 4.0, mean: 11.5, sd: (5.0_f64 / 3.0).sqrt() },
        GroupComparisonInput { index: 1, label: "B".into(), n: 4.0, mean: 16.5, sd: (5.0_f64 / 3.0).sqrt() },
        GroupComparisonInput { index: 2, label: "C".into(), n: 4.0, mean: 21.5, sd: (5.0_f64 / 3.0).sqrt() },
    ];
    let mse = 5.0 / 3.0;
    let df_err = 9.0;
    let c90 = compare_groups_with_confidence(
        &groups,
        mse,
        df_err,
        MultiplicityProcedure::TukeyKramer,
        0.05,
        true,
        ConfidenceLevel::from_percent(90.0).unwrap(),
    )
    .unwrap();
    let c99 =
        compare_groups_with_confidence(&groups, mse, df_err, MultiplicityProcedure::TukeyKramer, 0.05, true, ConfidenceLevel::PERCENT_99).unwrap();
    // Pair A vs B has mean_diff = -5.0 (A - B); R TukeyHSD reports B - A = +5.0.
    // oracle: R 4.5.2 TukeyHSD(aov(y_g ~ g), conf.level = 0.90 | 0.99)$g["B-A", ]
    let (lo90, hi90) = c90[0].ci.unwrap();
    let (lo99, hi99) = c99[0].ci.unwrap();
    assert_close("tukey90_lo", -hi90, 2.859_687_403_969_709_3, 1e-6, 1e-6);
    assert_close("tukey90_hi", -lo90, 7.140_312_596_030_287, 1e-6, 1e-6);
    assert_close("tukey99_lo", -hi99, 1.496_213_436_101_311_5, 1e-6, 1e-6);
    assert_close("tukey99_hi", -lo99, 8.503_786_563_898_686, 1e-6, 1e-6);
    assert_close("tukey_padj", c90[0].adjusted_p_or_q, 0.001_020_199_822_795_109_2, 1e-5, 1e-6);
}
