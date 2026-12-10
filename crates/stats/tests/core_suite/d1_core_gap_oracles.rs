//! Independent D1 oracle tests closing coverage gaps in `curvebook-stats`.
//!
//! Provenance:
//! - Black-box reference values were computed in base R 4.5.2 (`cov2cor`, exact Huber-White
//!   sandwich `B M B`, `survival::coxph` + `survival::survfit`, `cluster::silhouette`, `hclust`,
//!   `prcomp(..., scale.=TRUE)`, `TukeyHSD(..., conf.level=0.90|0.99)`) and Cohen (1988) /
//!   Hosmer & Lemeshow (2000) published formulas.

use curvebook_doc::{
    BootstrapCiMethod, BootstrapCiSpec, ClusterDistance, ClusterLinkage, LeveneCenter, MultiplicityMethod, MultiplicitySpec, PcaRetentionRule,
    SurvivalObservation, SurvivalStatus,
};
use curvebook_math::ConfidenceLevel;
use curvebook_math::linalg::matrix::DenseMatrix;
use curvebook_stats::bootstrap::{bca_two_sample_jackknife_acceleration, bootstrap_ci_one_sample};
use curvebook_stats::column::{one_sample_ks_normal, one_sample_ks_normal_at_alpha};
use curvebook_stats::common::{quantile_sorted, rank_with_ties, select_kth_pairwise_sum, t_crit_two_sided};
use curvebook_stats::cox_ext::{cox_aic_and_aicc_by_events, predict_cox_profile_survival};
use curvebook_stats::glm_ext::{compute_glm_sandwich_cov, compute_hosmer_lemeshow_bins, cov_to_correlation_rows, dense_cov_to_correlation_rows};
use curvebook_stats::multiplicity::{GroupComparisonInput, MultiplicityProcedure, compare_dunn_ranks, compare_groups_with_confidence};
use curvebook_stats::multivariate::{
    compute_kmeans_validity_indices, compute_mean_silhouette_from_dist, hierarchical_clustering_pairwise_complete, pairwise_distance_matrix,
    pca_analysis, select_pca_retained_components,
};
use curvebook_stats::power::{
    cohens_d_from_means, cohens_dz_from_correlation, cohens_f_from_means, cohens_f2_from_r_squared, cohens_f2_from_slope, paired_sd_from_correlation,
};
use curvebook_stats::survival::{CoxBaselinePoint, two_cohort_hazard_ratio};
use curvebook_stats::two_group::{JZS_DEFAULT_PRIOR_SCALE_R, jzs_robustness_curve_partial};
use curvebook_stats::variance_homogeneity::levene_test_groups;

use curvebook_testkit::assert_approx_eq;
use curvebook_testkit::oracle::{ActualValue, CaseFile};

fn load_oracles() -> CaseFile {
    CaseFile::from_json_str("core_gaps.json", include_str!("../oracles/core_gaps.json")).unwrap()
}

#[test]
fn glm_cov_to_corr_sandwich_and_hosmer_lemeshow_match_r_4_5_2() {
    let oracles = load_oracles();
    let cov_rows = oracles.case("glm_cov2cor").unwrap().input_f64_matrix(&oracles.file, "cov").unwrap();
    let flat_cov: Vec<f64> = cov_rows.iter().flatten().copied().collect();
    let cov_mat = DenseMatrix::from_row_major(3, 3, flat_cov).unwrap();
    let corr_rows = cov_to_correlation_rows(&cov_rows);
    let corr_dense = dense_cov_to_correlation_rows(&cov_mat);
    oracles.assert_single("glm_cov2cor", corr_rows);
    oracles.assert_single("glm_cov2cor", corr_dense);

    // Huber-White sandwich covariance HC0 (scale=1.0) and HC1 (scale=6/4=1.5) vs statsmodels.api.OLS.
    let sm_oracles = CaseFile::from_json_str("scipy_statsmodels_oracles.json", include_str!("../oracles/scipy_statsmodels_oracles.json")).unwrap();
    let sw_case = sm_oracles.case("glm_sandwich_hc0_hc1").unwrap();
    let sw_x = sw_case.input_f64_vec(&sm_oracles.file, "x").unwrap();
    let sw_y = sw_case.input_f64_vec(&sm_oracles.file, "y").unwrap();
    let n = sw_x.len() as f64;
    let x_mean = sw_x.iter().sum::<f64>() / n;
    let y_mean = sw_y.iter().sum::<f64>() / n;
    let sxx: f64 = sw_x.iter().map(|&xi| (xi - x_mean).powi(2)).sum();
    let sxy: f64 = sw_x.iter().zip(&sw_y).map(|(&xi, &yi)| (xi - x_mean) * (yi - y_mean)).sum();
    let slope = sxy / sxx;
    let intercept = y_mean - slope * x_mean;
    let u: Vec<f64> = sw_x.iter().zip(&sw_y).map(|(&xi, &yi)| yi - (intercept + slope * xi)).collect();
    let x = DenseMatrix::from_row_major(sw_x.len(), 2, sw_x.iter().flat_map(|&xi| [1.0, xi]).collect()).unwrap();
    // Bread B = (X^T X)^-1 for x = 1..6: [[13/15, -1/5], [-1/5, 2/35]]
    let bread = DenseMatrix::from_row_major(2, 2, vec![13.0 / 15.0, -0.2, -0.2, 2.0 / 35.0]).unwrap();
    let hc0 = compute_glm_sandwich_cov(&x, &u, &bread, 1.0).unwrap();
    let hc1 = compute_glm_sandwich_cov(&x, &u, &bread, 6.0 / 4.0).unwrap();
    let to_rows = |m: &DenseMatrix| (0..2).map(|r| (0..2).map(|c| m.get(r, c).unwrap()).collect::<Vec<_>>()).collect::<Vec<_>>();
    sm_oracles.assert_case("glm_sandwich_hc0_hc1", &[("resid", u.into()), ("hc0", to_rows(&hc0).into()), ("hc1", to_rows(&hc1).into())]);

    // Hosmer-Lemeshow calibration bins: sum(count) == n, sum(observed) == sum(y), sum(expected) == sum(p).
    let hl_case = oracles.case("hosmer_lemeshow_totals").unwrap();
    let y = hl_case.input_f64_vec(&oracles.file, "y").unwrap();
    let p = hl_case.input_f64_vec(&oracles.file, "p").unwrap();
    let bins = compute_hosmer_lemeshow_bins(&y, &p, 4);
    assert_eq!(bins.len(), 4);
    let total_n: usize = bins.iter().map(|b| b.count).sum();
    let total_obs: f64 = bins.iter().map(|b| b.observed_events).sum();
    let total_exp: f64 = bins.iter().map(|b| b.expected_events).sum();
    assert_eq!(total_n, 12);
    oracles.assert_case("hosmer_lemeshow_totals", &[("total_obs", total_obs.into()), ("total_exp", total_exp.into())]);
    assert!(compute_hosmer_lemeshow_bins(&[0.0, 1.0], &[0.2, 0.8], 4).is_empty());
}

#[test]
fn cox_profile_survival_aic_aicc_and_hr_opt_match_r_4_5_2() {
    let oracles = load_oracles();
    let c = oracles.case("cox_aic_aicc_and_profile_survival").unwrap();
    let (aic, aicc) = cox_aic_and_aicc_by_events(
        c.input_f64(&oracles.file, "loglik").unwrap(),
        c.input_i64(&oracles.file, "k").unwrap() as usize,
        c.input_i64(&oracles.file, "n_events").unwrap() as usize,
    );
    // Degenerate small n_events <= k + 1 yields +Inf AICc.
    let (_, aicc_inf) = cox_aic_and_aicc_by_events(-10.0, 2, 3);
    assert!(aicc_inf.is_infinite());

    let b_times = c.input_f64_vec(&oracles.file, "baseline_times").unwrap();
    let b_surv = c.input_f64_vec(&oracles.file, "baseline_surv").unwrap();
    let baseline: Vec<CoxBaselinePoint> =
        b_times.into_iter().zip(b_surv).map(|(t, s)| CoxBaselinePoint { time: t, cum_hazard: -s.ln(), survival: s }).collect();
    let pred_x2 = predict_cox_profile_survival(
        &baseline,
        &c.input_f64_vec(&oracles.file, "mean_x").unwrap(),
        &c.input_f64_vec(&oracles.file, "beta").unwrap(),
        &c.input_f64_vec(&oracles.file, "new_x").unwrap(),
    )
    .unwrap();
    let surv_vec: Vec<f64> = pred_x2.iter().map(|pt| pt.survival).collect();
    oracles.assert_case(
        "cox_aic_aicc_and_profile_survival",
        &[("cox_aic", aic.into()), ("cox_aicc", aicc.into()), ("profile_surv_x2", ActualValue::FloatVec(surv_vec))],
    );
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
    let oracles = load_oracles();
    let c = oracles.case("clustering_silhouette_hclust_and_pca").unwrap();
    let pts = c.input_f64_matrix(&oracles.file, "pts").unwrap();
    let dmat = pairwise_distance_matrix(&pts, ClusterDistance::Euclidean).unwrap();
    let mean_sil = compute_mean_silhouette_from_dist(&dmat, &[0, 0, 0, 1, 1, 1], 2);

    // Complete-linkage hierarchical clustering with pairwise-complete rows matches R hclust(dist(pts), "complete").
    let opt_rows: Vec<Vec<Option<f64>>> = pts.iter().map(|r| r.iter().map(|&v| Some(v)).collect()).collect();
    let merges = hierarchical_clustering_pairwise_complete(&opt_rows, 2, ClusterDistance::Euclidean, ClusterLinkage::Complete).unwrap().unwrap();
    let heights: Vec<f64> = merges.iter().map(|m| m.distance).collect();

    // PCA eigenvalues & retention rules against R 4.5.2 prcomp(X, center=TRUE, scale.=TRUE).
    let pca_rows = c.input_f64_matrix(&oracles.file, "pca_rows").unwrap();
    let x_pca = DenseMatrix::from_row_major(pca_rows.len(), 3, pca_rows.into_iter().flatten().collect()).unwrap();
    let labels = vec!["X1".to_string(), "X2".to_string(), "X3".to_string()];
    let pca = pca_analysis(&x_pca, &labels, true, None).unwrap();
    oracles.assert_case(
        "clustering_silhouette_hclust_and_pca",
        &[("mean_silhouette", mean_sil.into()), ("hclust_complete_heights", heights.into()), ("pca_eigenvalues", pca.eigenvalues.clone().into())],
    );
    assert_eq!(select_pca_retained_components(&pca, PcaRetentionRule::KaiserOrParallel).unwrap(), 1);
    assert_eq!(select_pca_retained_components(&pca, PcaRetentionRule::EigenvalueCutoff(0.07)).unwrap(), 2);
    assert_eq!(select_pca_retained_components(&pca, PcaRetentionRule::CumulativeVariancePercent(96.0)).unwrap(), 2);
    assert_eq!(select_pca_retained_components(&pca, PcaRetentionRule::FixedCount(2)).unwrap(), 2);
    assert_eq!(select_pca_retained_components(&pca, PcaRetentionRule::SelectAll).unwrap(), 3);
    assert!(select_pca_retained_components(&pca, PcaRetentionRule::FixedCount(0)).is_err());
}

#[test]
fn power_effect_size_converters_and_multiplicity_confidence_match_oracles() {
    let oracles = load_oracles();
    oracles.assert_case(
        "power_effect_size_converters_cohen_1988",
        &[
            ("cohens_d_from_means", cohens_d_from_means(12.0, 10.0, 4.0).unwrap().into()),
            ("paired_sd_from_correlation", paired_sd_from_correlation(5.0, 0.5).unwrap().into()),
            ("cohens_dz_from_correlation", cohens_dz_from_correlation(2.5, 5.0, 0.5).unwrap().into()),
            ("cohens_f_from_means", cohens_f_from_means(&[10.0, 12.0, 14.0], 4.0).unwrap().into()),
            ("cohens_f2_from_r_squared", cohens_f2_from_r_squared(0.2).unwrap().into()),
            ("cohens_f2_from_slope", cohens_f2_from_slope(2.0, 3.0, 4.0).unwrap().into()),
        ],
    );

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
    let (lo90, hi90) = c90[0].ci.unwrap();
    let (lo99, hi99) = c99[0].ci.unwrap();
    oracles.assert_case(
        "tukey_hsd_90_99_ci",
        &[
            ("tukey90_lo", (-hi90).into()),
            ("tukey90_hi", (-lo90).into()),
            ("tukey99_lo", (-hi99).into()),
            ("tukey99_hi", (-lo99).into()),
            ("tukey_padj", c90[0].adjusted_p_or_q.into()),
        ],
    );
}

#[test]
fn clustering_validity_oracles_match_r_cluster_aov_and_exact_symmetry() {
    let oracles = CaseFile::from_json_str("clustering_validity.json", include_str!("../oracles/clustering_validity.json")).unwrap();

    // 1. Silhouette via bundled R cluster::silhouette on 15x2 3-cluster fixture.
    let sil_pts: Vec<Vec<f64>> = vec![
        vec![0.2, 0.5],
        vec![0.8, 0.1],
        vec![1.1, 0.9],
        vec![0.4, 1.3],
        vec![1.5, 0.4],
        vec![5.2, 4.8],
        vec![5.9, 5.5],
        vec![4.6, 5.3],
        vec![6.1, 4.9],
        vec![5.4, 6.0],
        vec![1.0, 6.2],
        vec![1.6, 5.8],
        vec![0.7, 6.9],
        vec![2.0, 6.5],
        vec![1.3, 7.1],
    ];
    let sil_labels = vec![0, 0, 0, 0, 0, 1, 1, 1, 1, 1, 2, 2, 2, 2, 2];
    let sil_dist = pairwise_distance_matrix(&sil_pts, ClusterDistance::Euclidean).unwrap();
    let mean_sil = compute_mean_silhouette_from_dist(&sil_dist, &sil_labels, 3);
    oracles.assert_case("silhouette_cluster_pkg_15x2", &[("mean_silhouette", mean_sil.into())]);

    // 2. 1-D Calinski-Harabasz == exact one-way ANOVA F-statistic via bundled R stats::aov.
    let ch1d_pts: Vec<Vec<f64>> = [1.0, 1.4, 1.8, 2.2, 5.1, 5.6, 6.0, 6.5, 6.9, 10.2, 10.8, 11.4, 12.0].iter().map(|&v| vec![v]).collect();
    let ch1d_labels = vec![0, 0, 0, 0, 1, 1, 1, 1, 1, 2, 2, 2, 2];
    let ch1d_dist = pairwise_distance_matrix(&ch1d_pts, ClusterDistance::Euclidean).unwrap();
    let ch1d_val = compute_kmeans_validity_indices(&ch1d_pts, &ch1d_dist, &ch1d_labels, 3, &[]).unwrap();
    oracles.assert_case("calinski_harabasz_1d_anova_f_identity", &[("calinski_harabasz_1d", ch1d_val.calinski_harabasz.unwrap().into())]);

    // 3. Exact-symmetry 2D geometric fixtures for CH and DB (k=2 squares & k=3 equilateral squares).
    let square_at = |cx: f64, cy: f64| -> Vec<Vec<f64>> {
        vec![vec![cx - 1.0, cy - 1.0], vec![cx - 1.0, cy + 1.0], vec![cx + 1.0, cy - 1.0], vec![cx + 1.0, cy + 1.0]]
    };
    let mut k2_pts = square_at(0.0, 0.0);
    k2_pts.extend(square_at(10.0, 0.0));
    let k2_labels = vec![0, 0, 0, 0, 1, 1, 1, 1];
    let k2_dist = pairwise_distance_matrix(&k2_pts, ClusterDistance::Euclidean).unwrap();
    let k2_val = compute_kmeans_validity_indices(&k2_pts, &k2_dist, &k2_labels, 2, &[]).unwrap();

    let mut k3_pts = square_at(0.0, 0.0);
    k3_pts.extend(square_at(12.0, 0.0));
    k3_pts.extend(square_at(6.0, 6.0 * 3.0_f64.sqrt()));
    let k3_labels = vec![0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2];
    let k3_dist = pairwise_distance_matrix(&k3_pts, ClusterDistance::Euclidean).unwrap();
    let k3_val = compute_kmeans_validity_indices(&k3_pts, &k3_dist, &k3_labels, 3, &[]).unwrap();

    oracles.assert_case(
        "calinski_harabasz_davies_bouldin_exact_symmetry",
        &[
            ("k2_ch", k2_val.calinski_harabasz.unwrap().into()),
            ("k2_db", k2_val.davies_bouldin.unwrap().into()),
            ("k3_ch", k3_val.calinski_harabasz.unwrap().into()),
            ("k3_db", k3_val.davies_bouldin.unwrap().into()),
        ],
    );
}

/// Fixture C of `crates/stats/tests/reference/clustering_validity.R` §4: k = 2 with unequal sizes
/// (a 3-4-5 right triangle and a vertical pair).
fn validity_fixture_k2_unequal_triangle() -> (Vec<Vec<f64>>, Vec<usize>) {
    (vec![vec![0.0, 0.0], vec![3.0, 0.0], vec![0.0, 4.0], vec![7.0, 0.0], vec![7.0, 2.0]], vec![0, 0, 0, 1, 1])
}

/// Fixture D of `crates/stats/tests/reference/clustering_validity.R` §4: k = 3 with sizes 2, 3, 4 on
/// an integer lattice, where one between-cluster distance ties the smallest within-cluster distance.
fn validity_fixture_k3_unequal_lattice() -> (Vec<Vec<f64>>, Vec<usize>) {
    (
        vec![
            vec![0.0, 0.0],
            vec![1.0, 0.0],
            vec![2.0, 0.0],
            vec![2.0, 1.0],
            vec![3.0, 0.0],
            vec![0.0, 5.0],
            vec![0.0, 6.0],
            vec![1.0, 5.0],
            vec![1.0, 6.0],
        ],
        vec![0, 0, 1, 1, 1, 2, 2, 2, 2],
    )
}

/// Dunn, C-index, McClain-Rao, Calinski-Harabasz, and Davies-Bouldin for a labelled point set.
fn distance_validity_indices(pts: &[Vec<f64>], labels: &[usize], k: usize) -> [f64; 5] {
    let dist = pairwise_distance_matrix(pts, ClusterDistance::Euclidean).unwrap();
    let v = compute_kmeans_validity_indices(pts, &dist, labels, k, &[]).unwrap();
    [v.dunn.unwrap(), v.c_index.unwrap(), v.mcclain.unwrap(), v.calinski_harabasz.unwrap(), v.davies_bouldin.unwrap()]
}

/// Hand-derived closed forms from the published definitions (Dunn 1974; Hubert & Levin 1976;
/// McClain & Rao 1975; Calinski & Harabasz 1974; Davies & Bouldin 1979 with q = 1, p = 2).
#[test]
fn compute_kmeans_validity_indices_matches_hand_derived_exact_fixtures() {
    let oracles = CaseFile::from_json_str("clustering_validity.json", include_str!("../oracles/clustering_validity.json")).unwrap();
    for (case_id, (pts, labels), k) in [
        ("validity_indices_exact_k2_unequal_triangle", validity_fixture_k2_unequal_triangle(), 2),
        ("validity_indices_exact_k3_unequal_lattice", validity_fixture_k3_unequal_lattice(), 3),
    ] {
        let [dunn, c_index, mcclain, ch, db] = distance_validity_indices(&pts, &labels, k);
        oracles.assert_case(
            case_id,
            &[
                ("dunn", dunn.into()),
                ("c_index", c_index.into()),
                ("mcclain", mcclain.into()),
                ("calinski_harabasz", ch.into()),
                ("davies_bouldin", db.into()),
            ],
        );
    }
}

/// Scatter-matrix and distance indices on Fisher's iris data against base R
/// (`crates/stats/tests/reference/clustering_validity.R` section 5): `stats::manova` gives the SSCP
/// matrices, Wilks' Lambda (Rubin = 1 / Lambda) and the Hotelling-Lawley trace (Friedman);
/// `stats::cor` the point-biserial correlation; `cluster::silhouette` the mean silhouette
/// (Charrad et al. 2014, J Stat Softw 61(6); Friedman & Rubin 1967; Milligan 1981).
#[test]
fn compute_kmeans_validity_indices_matches_base_r_manova_on_iris() {
    let oracles = CaseFile::from_json_str("clustering_validity.json", include_str!("../oracles/clustering_validity.json")).unwrap();
    for (case_id, k) in [("iris_species_k3_base_r", 3), ("iris_setosa_vs_rest_k2_base_r", 2)] {
        let case = oracles.case(case_id).unwrap();
        let pts = case.input_f64_matrix(&oracles.file, "x").unwrap();
        let labels = case.input_usize_vec(&oracles.file, "labels").unwrap();
        let dist = pairwise_distance_matrix(&pts, ClusterDistance::Euclidean).unwrap();
        let v = compute_kmeans_validity_indices(&pts, &dist, &labels, k, &[]).unwrap();
        oracles.assert_case(
            case_id,
            &[
                ("trace_w", v.trace_w.unwrap().into()),
                ("ball_hall", v.ball_hall.unwrap().into()),
                ("calinski_harabasz", v.calinski_harabasz.unwrap().into()),
                ("rubin", v.rubin.unwrap().into()),
                ("friedman", v.friedman.unwrap().into()),
                ("marriot", v.marriot.unwrap().into()),
                ("ratkowsky", v.ratkowsky.unwrap().into()),
                ("ptbiserial", v.ptbiserial.unwrap().into()),
                ("mean_within_dist", v.mean_within_dist.unwrap().into()),
                ("mean_between_dist", v.mean_between_dist.unwrap().into()),
                ("silhouette", v.silhouette.unwrap().into()),
            ],
        );
    }
}

/// All five indices depend only on the partition and on ratios of Euclidean distances, so they must
/// not change when clusters are relabelled, points are reordered, or the data are uniformly scaled
/// or translated.
#[test]
fn compute_kmeans_validity_indices_invariant_to_relabelling_order_scale_and_translation() {
    for ((pts, labels), k) in [(validity_fixture_k2_unequal_triangle(), 2), (validity_fixture_k3_unequal_lattice(), 3)] {
        let base = distance_validity_indices(&pts, &labels, k);
        let relabel: Vec<usize> = labels.iter().map(|&c| (c + 1) % k).collect();
        let order: Vec<usize> = (0..pts.len()).rev().collect();
        let (perm_pts, perm_labels): (Vec<Vec<f64>>, Vec<usize>) = order.iter().map(|&i| (pts[i].clone(), labels[i])).unzip();
        let scaled: Vec<Vec<f64>> = pts.iter().map(|p| p.iter().map(|v| 3.7 * v).collect()).collect();
        let shifted: Vec<Vec<f64>> = pts.iter().map(|p| vec![p[0] - 12.5, p[1] + 40.25]).collect();
        for (what, got) in [
            ("relabelled clusters", distance_validity_indices(&pts, &relabel, k)),
            ("reversed point order", distance_validity_indices(&perm_pts, &perm_labels, k)),
            ("scaled by 3.7", distance_validity_indices(&scaled, &labels, k)),
            ("translated", distance_validity_indices(&shifted, &labels, k)),
        ] {
            for (name, (b, g)) in ["Dunn", "C-index", "McClain-Rao", "Calinski-Harabasz", "Davies-Bouldin"].iter().zip(base.iter().zip(got.iter())) {
                assert_approx_eq(*g, *b, 1e-12, 1e-12, &format!("k={k} {name} under {what}"));
            }
        }
    }
}

#[test]
fn tamhane_t2_and_dunn_posthoc_match_scipy_and_statsmodels() {
    let oracles = CaseFile::from_json_str("stats_scipy_posthoc_and_gaps.json", include_str!("../oracles/stats_scipy_posthoc_and_gaps.json")).unwrap();

    // 1. Tamhane T2 against SciPy Welch t-test + Sidak adjustment.
    let raw_groups: [&[f64]; 4] =
        [&[10.1, 10.5, 9.8, 10.2, 10.4], &[12.0, 15.5, 11.2, 14.8, 13.1], &[18.2, 17.9, 18.5, 18.1], &[20.0, 25.0, 19.5, 24.2, 21.8, 23.5]];
    let inputs: Vec<GroupComparisonInput> = raw_groups
        .iter()
        .enumerate()
        .map(|(i, g)| {
            let n = g.len() as f64;
            let mean = g.iter().sum::<f64>() / n;
            let var = g.iter().map(|&x| (x - mean).powi(2)).sum::<f64>() / (n - 1.0);
            GroupComparisonInput { index: i, label: format!("G{i}"), n, mean, sd: var.sqrt() }
        })
        .collect();
    let t2_res =
        compare_groups_with_confidence(&inputs, 1.0, 10.0, MultiplicityProcedure::TamhaneT2, 0.05, true, ConfidenceLevel::DEFAULT_95).unwrap();
    let t2_t: Vec<f64> = t2_res.iter().map(|c| c.statistic).collect();
    let t2_p: Vec<f64> = t2_res.iter().map(|c| c.adjusted_p_or_q).collect();
    oracles.assert_case("tamhane_t2_scipy", &[("t_stats", ActualValue::FloatVec(t2_t)), ("p_adj_sidak", ActualValue::FloatVec(t2_p))]);

    // 2. Dunn's rank-sum test against SciPy rankdata + norm.sf + statsmodels multipletests.
    let dunn_groups: [&[f64]; 4] = [&[1.0, 2.0, 2.0, 4.0], &[3.0, 5.0, 5.0, 6.0, 7.0], &[8.0, 9.0, 9.0], &[10.0, 11.0, 12.0, 12.0, 14.0]];
    let pooled: Vec<f64> = dunn_groups.iter().flat_map(|g| g.iter().copied()).collect();
    let ranked = rank_with_ties(&pooled).unwrap();
    let mut offset = 0_usize;
    let mut mean_ranks = Vec::with_capacity(4);
    let mut group_n = Vec::with_capacity(4);
    for g in dunn_groups {
        let len = g.len();
        let mr = ranked.ranks[offset..offset + len].iter().sum::<f64>() / (len as f64);
        mean_ranks.push(mr);
        group_n.push(len);
        offset += len;
    }
    let labels: Vec<(usize, String)> = (0..4).map(|i| (i, format!("G{i}"))).collect();
    let spec_bonf = MultiplicitySpec {
        method: MultiplicityMethod::DunnRankSum,
        threshold: 0.05,
        report_confidence_intervals: false,
        control_column: None,
        selected_pairs: None,
    };
    let spec_sidak = MultiplicitySpec {
        method: MultiplicityMethod::Sidak,
        threshold: 0.05,
        report_confidence_intervals: false,
        control_column: None,
        selected_pairs: None,
    };
    let dunn_bonf = compare_dunn_ranks(&labels, &group_n, &mean_ranks, pooled.len(), ranked.tie_sum_t3_minus_t, &spec_bonf).unwrap();
    let dunn_sidak = compare_dunn_ranks(&labels, &group_n, &mean_ranks, pooled.len(), ranked.tie_sum_t3_minus_t, &spec_sidak).unwrap();
    let z_vec: Vec<f64> = dunn_bonf.iter().map(|c| if c.mean_diff < 0.0 { -c.statistic.abs() } else { c.statistic.abs() }).collect();
    let p_raw_vec: Vec<f64> = dunn_bonf.iter().map(|c| c.raw_p).collect();
    let p_bonf_vec: Vec<f64> = dunn_bonf.iter().map(|c| c.adjusted_p_or_q).collect();
    let p_sidak_vec: Vec<f64> = dunn_sidak.iter().map(|c| c.adjusted_p_or_q).collect();
    oracles.assert_case(
        "dunn_ranksum_scipy",
        &[
            ("z_stats", ActualValue::FloatVec(z_vec)),
            ("p_raw", ActualValue::FloatVec(p_raw_vec)),
            ("p_bonferroni", ActualValue::FloatVec(p_bonf_vec)),
            ("p_sidak", ActualValue::FloatVec(p_sidak_vec)),
        ],
    );
}

#[test]
fn bootstrap_jzs_ks_levene_and_common_gaps_match_scipy_and_mpmath() {
    let oracles = CaseFile::from_json_str("stats_scipy_posthoc_and_gaps.json", include_str!("../oracles/stats_scipy_posthoc_and_gaps.json")).unwrap();

    // 1. bca_two_sample_jackknife_acceleration against mpmath 50-digit exact value.
    let accel = bca_two_sample_jackknife_acceleration(&[1.2, 1.5, 2.1, 3.4, 5.8], &[0.8, 1.0, 1.3, 2.7]).unwrap();
    oracles.assert_case("bootstrap_two_sample_jackknife_exact", &[("acceleration", accel.into())]);

    // 2. bootstrap_ci_one_sample BCa against scipy.stats.bootstrap.
    let boot_x = [2.1, 2.5, 3.0, 3.8, 4.9, 6.2, 8.5, 12.1, 16.0, 22.4];
    let boot_spec = BootstrapCiSpec { method: BootstrapCiMethod::Bca, resamples: 10_000, seed: 42 };
    let boot_res =
        bootstrap_ci_one_sample(&boot_x, ConfidenceLevel::DEFAULT_95, boot_spec, |xs| Ok(xs.iter().sum::<f64>() / (xs.len() as f64))).unwrap();
    oracles.assert_case("bootstrap_one_sample_mean_scipy", &[("ci_lower", boot_res.lower.into()), ("ci_upper", boot_res.upper.into())]);

    // 3. jzs_robustness_curve_partial against mpmath 40-digit quadrature across all 12 grid scales.
    let curve = jzs_robustness_curve_partial(2.0, 20.0, 19.0, JZS_DEFAULT_PRIOR_SCALE_R, None).unwrap();
    let bf10_grid: Vec<f64> = curve.iter().map(|pt| pt.result.as_ref().unwrap().bf10).collect();
    let log10_grid: Vec<f64> = curve.iter().map(|pt| pt.result.as_ref().unwrap().log10_bf10).collect();
    oracles.assert_case(
        "jzs_robustness_curve_partial_mpmath",
        &[("bf10_grid", ActualValue::FloatVec(bf10_grid)), ("log10_bf10_grid", ActualValue::FloatVec(log10_grid))],
    );

    // 4. one_sample_ks_normal & one_sample_ks_normal_at_alpha against scipy.stats.kstest(..., method='asymp').
    let ks_x = [8.2, 9.1, 9.8, 10.3, 10.7, 11.4, 12.1, 12.9];
    let ks_default = one_sample_ks_normal(&ks_x, 10.0, 2.0).unwrap();
    let ks_alpha = one_sample_ks_normal_at_alpha(&ks_x, 10.0, 2.0, 0.01).unwrap();
    assert!(ks_default.passed);
    assert!(ks_alpha.passed);
    oracles.assert_case("one_sample_ks_normal_scipy", &[("statistic", ks_default.statistic.into()), ("p_value", ks_default.p_value.into())]);

    // 5. levene_test_groups against scipy.stats.levene(..., center='median'|'mean').
    let lev_g0 = [10.0, 10.5, 11.0, 11.2, 11.8];
    let lev_g1 = [9.0, 12.0, 14.5, 16.0, 19.5];
    let lev_g2 = [13.0, 13.1, 13.2, 13.4, 13.5, 13.8];
    let lev_groups: Vec<(usize, &str, &[f64])> = vec![(0, "G0", &lev_g0), (1, "G1", &lev_g1), (2, "G2", &lev_g2)];
    let bf_res = levene_test_groups(&lev_groups, LeveneCenter::Median).unwrap();
    let lev_res = levene_test_groups(&lev_groups, LeveneCenter::Mean).unwrap();
    oracles.assert_case(
        "levene_test_groups_scipy",
        &[
            ("bf_f", bf_res.test.f_statistic.into()),
            ("bf_p", bf_res.test.p_value.into()),
            ("levene_f", lev_res.test.f_statistic.into()),
            ("levene_p", lev_res.test.p_value.into()),
        ],
    );

    // 6. common.rs helpers against numpy/scipy and exact sorted Cartesian sums.
    let q_sorted = [1.5, 2.0, 3.5, 5.0, 8.0, 13.0, 21.0];
    let q_vals: Vec<f64> = [0.0, 0.25, 0.5, 0.75, 0.9, 1.0].iter().map(|&p| quantile_sorted(&q_sorted, p).unwrap()).collect();
    let ranks = rank_with_ties(&[4.0, 1.0, 2.5, 2.5, 7.0, 2.5, 4.0]).unwrap().ranks;
    let t_crits: Vec<f64> = [1.0, 5.0, 12.5, 30.0, 120.0].iter().map(|&df| t_crit_two_sided(ConfidenceLevel::DEFAULT_95, df).unwrap()).collect();
    oracles.assert_case(
        "common_helpers_scipy",
        &[("quantiles", ActualValue::FloatVec(q_vals)), ("ranks", ActualValue::FloatVec(ranks)), ("t_crit_95", ActualValue::FloatVec(t_crits))],
    );

    let xs = [-3.5, -1.0, 0.25, 2.0];
    let ys = [-2.0, 0.5, 1.5, 4.0, 6.25];
    let kth: Vec<f64> = [0_u64, 5, 9, 10, 19].iter().map(|&k| select_kth_pairwise_sum(&xs, &ys, k).unwrap()).collect();
    oracles.assert_case("common_select_kth_pairwise_sum_exact", &[("kth_sums", ActualValue::FloatVec(kth))]);
}
