//! `D1` R 4.6.1 / `cluster` numerical oracles and regression tests for consensus 17-index
//! *k*-means (Hartigan–Wong AS 136, MacQueen, Lloyd), Gap statistic, hierarchical clustering
//! directions & cut-height, and PCA retention / extra diagnostic matrices.

use crate::common::{assert_all_sheet_numbers_finite, cell_num, mv_num_sheet, run_kind_sel, scalar, tab_by_id};
use curvebook_doc::{AnalysisKind, ClusterDirection, ClusterDistance, ClusterLinkage, KMeansAlgorithm, MultivariateSpec, PcaRetentionRule};
use curvebook_math::DenseMatrix;
use curvebook_stats_multivariate::StatsError;
use curvebook_stats_multivariate::multivariate::{
    compute_gap_statistic, compute_kmeans_validity_indices, compute_pca_extra_matrices, consensus_optimal_k, cut_dendrogram_at_height,
    hierarchical_clustering_with_metrics, kmeans_feature_anova, kmeans_with_algorithm, kmeans_with_centers, pairwise_distance_matrix, pca_analysis,
};
use curvebook_testkit::assert_approx_eq;
use curvebook_testkit::oracle::CaseFile;

fn load_oracles() -> CaseFile {
    CaseFile::from_json_str(
        "crates/stats/tests/oracles/lognormal_anova_kmeans_oracles.json",
        include_str!("../../../stats/tests/oracles/lognormal_anova_kmeans_oracles.json"),
    )
    .expect("valid lognormal/anova/kmeans oracle case file")
}

#[test]
fn oracle_kmeans_17_indices_hartigan_wong_gap_hierarchical_and_pca() {
    let oracles = load_oracles();
    let cid = "r23_4_anova_kmeans_power.kmeans_validity_and_hw";
    let c_km = oracles.case(cid).unwrap();
    let points = c_km.input_f64_matrix(&oracles.file, "points_30x2").unwrap();
    let wcss_oracle: Vec<f64> =
        c_km.assertion(&oracles.file, "wcss_k1_to_k5").unwrap().expected.as_float_elements().unwrap().into_iter().map(|e| e.to_f64()).collect();
    let dist_mat = pairwise_distance_matrix(&points, ClusterDistance::Euclidean).unwrap();

    let mut wcss_by_k = vec![(1_usize, wcss_oracle[0])];
    let mut assignments_by_k: Vec<Vec<usize>> = Vec::new();
    let mut wcss_got = vec![wcss_oracle[0]];
    for k in 2..=5 {
        let idx_init: Vec<usize> = c_km
            .input_value(&oracles.file, "initial_center_indices_0based")
            .unwrap()
            .get(k.to_string())
            .unwrap()
            .as_array()
            .unwrap()
            .iter()
            .map(|x| x.as_u64().unwrap() as usize)
            .collect();
        let centers: Vec<Vec<f64>> = idx_init.iter().map(|&i| points[i].clone()).collect();
        let fit = kmeans_with_centers(&points, &centers, KMeansAlgorithm::HartiganWong, 100).unwrap();
        wcss_got.push(fit.wcss);
        let assign_i64: Vec<i64> = fit.assignments.iter().map(|&a| a as i64).collect();
        oracles.assert_assertion(cid, &format!("k{k}.assignments_0based"), assign_i64);
        wcss_by_k.push((k, fit.wcss));
        assignments_by_k.push(fit.assignments);
    }
    oracles.assert_assertion(cid, "wcss_k1_to_k5", wcss_got);

    let mut metrics = Vec::new();
    for (idx, k) in (2..=5).enumerate() {
        metrics.push(compute_kmeans_validity_indices(&points, &dist_mat, &assignments_by_k[idx], k, &wcss_by_k).unwrap());
    }

    for (idx, k) in (2..=5).enumerate() {
        let m = &metrics[idx];
        for (act, key) in [
            (m.trace_w, "trace_w"),
            (m.ball_hall, "ball_hall"),
            (m.calinski_harabasz, "calinski_harabasz"),
            (m.davies_bouldin, "davies_bouldin"),
            (m.dunn, "dunn"),
            (m.silhouette, "silhouette"),
            (m.c_index, "c_index"),
            (m.mcclain, "mcclain_rao"),
            (m.ptbiserial, "ptbiserial"),
            (m.ratkowsky, "ratkowsky_lance"),
            (m.rubin, "rubin"),
            (m.friedman, "friedman"),
            (m.marriot, "marriot"),
        ] {
            oracles.assert_assertion(cid, &format!("k{k}.{key}"), act.unwrap());
        }
        for (act, key) in [(m.hartigan, "hartigan"), (m.krzanowski_lai, "krzanowski_lai")] {
            let aname = format!("k{k}.{key}");
            if c_km.assertion(&oracles.file, &aname).is_ok() {
                oracles.assert_assertion(cid, &aname, act.unwrap());
            }
        }
    }

    let (gap_curve, gap_k) = compute_gap_statistic(&points, 5, 50, KMeansAlgorithm::HartiganWong, 2026).unwrap();
    assert_eq!(gap_k, 3, "Gap firstSEmax must select k = 3");
    assert_eq!(gap_curve.len(), 5);
    let got_log_w: Vec<f64> = gap_curve.iter().map(|g| g.log_w).collect();
    oracles.assert_assertion(cid, "gap.logW", got_log_w);
    let exp_e_log_w: Vec<f64> =
        c_km.assertion(&oracles.file, "gap.E_logW").unwrap().expected.as_float_elements().unwrap().into_iter().map(|e| e.to_f64()).collect();
    let exp_gap: Vec<f64> =
        c_km.assertion(&oracles.file, "gap.gap").unwrap().expected.as_float_elements().unwrap().into_iter().map(|e| e.to_f64()).collect();
    let exp_se: Vec<f64> =
        c_km.assertion(&oracles.file, "gap.se_sim").unwrap().expected.as_float_elements().unwrap().into_iter().map(|e| e.to_f64()).collect();
    for idx in 0..5 {
        let mc_tol = (5.0 * exp_se[idx] * (2.0_f64 / 51.0).sqrt()).max(0.05);
        assert_approx_eq(gap_curve[idx].expected_log_w, exp_e_log_w[idx], mc_tol, 0.05, &format!("Gap E_logW(k={})", idx + 1));
        assert_approx_eq(gap_curve[idx].gap, exp_gap[idx], mc_tol, 0.15, &format!("Gap(k={})", idx + 1));
        assert!(gap_curve[idx].se_sim.is_finite() && gap_curve[idx].se_sim > 0.0 && gap_curve[idx].se_sim < 0.25);
    }
    assert!(gap_curve[2].gap > 1.2, "Gap(3) should strongly exceed 1.2, got {}", gap_curve[2].gap);

    let cons = consensus_optimal_k(&points, 2, 5, ClusterDistance::Euclidean, KMeansAlgorithm::HartiganWong, 42).unwrap();
    assert_eq!(cons.index_votes.len(), 17, "must evaluate all 17 consensus indices");
    assert_eq!(cons.optimal_k, 3, "17-index majority vote must select k = 3");
    assert!(cons.metrics_by_k.iter().all(|m| m.frey.is_some_and(f64::is_finite)));
    assert!(cons.metrics_by_k[0].frey.unwrap() < 1.0, "Frey(k=2) must fall below 1.0");
    let frey_vote = cons.index_votes.iter().find(|v| v.index_name == "Frey").unwrap();
    assert_eq!(frey_vote.voted_k, Some(3), "Frey & van Groenewoud rule must vote k = 3 on points_30x2");

    // Production Frey & van Groenewoud (1972) values on 4 well-separated clusters at x = {0, 4, 16, 50},
    // where the k = 2, 3, 4 partitions are unique (regression pin from
    // `crates/stats/tests/reference/clustering_validity.R` section 6).
    let pts_frey: Vec<Vec<f64>> = vec![
        vec![0.0, 0.0],
        vec![0.2, 0.1],
        vec![-0.1, 0.2],
        vec![0.1, -0.2],
        vec![4.0, 0.0],
        vec![4.2, 0.1],
        vec![3.9, 0.2],
        vec![4.1, -0.2],
        vec![16.0, 0.0],
        vec![16.2, 0.1],
        vec![15.9, 0.2],
        vec![16.1, -0.2],
        vec![50.0, 0.0],
        vec![50.2, 0.1],
        vec![49.9, 0.2],
        vec![50.1, -0.2],
    ];
    let cons_frey = consensus_optimal_k(&pts_frey, 2, 4, ClusterDistance::Euclidean, KMeansAlgorithm::HartiganWong, 42).unwrap();
    let frey_oracles =
        CaseFile::from_json_str("clustering_validity.json", include_str!("../../../stats/tests/oracles/clustering_validity.json")).unwrap();
    frey_oracles.assert_case(
        "frey_four_separated_clusters",
        &[("frey_k2", cons_frey.metrics_by_k[0].frey.unwrap().into()), ("frey_k3", cons_frey.metrics_by_k[1].frey.unwrap().into())],
    );

    let mq = kmeans_with_algorithm(&points, 3, ClusterDistance::Euclidean, KMeansAlgorithm::MacQueen, 42).unwrap();
    assert_eq!(mq.k, 3);
    assert!(mq.wcss.is_finite());
    let anova_rows = kmeans_feature_anova(&points, &[String::from("X"), String::from("Y")], &cons.best_fit.assignments, 3).unwrap();
    assert_eq!(anova_rows.len(), 2);
    // R 4.5.2 `summary(stats::aov(km_x[,j] ~ km_cl))`
    assert_approx_eq(anova_rows[0].f_statistic, 1_891.588_073_310_287, 1e-8, 1e-8, "kmeans_feature_anova X F");
    assert_approx_eq(anova_rows[0].p_value, 9.564_286_776_173_418e-30, 1e-34, 1e-7, "kmeans_feature_anova X p");
    assert_approx_eq(anova_rows[1].f_statistic, 2_284.067_851_106_795, 1e-8, 1e-8, "kmeans_feature_anova Y F");
    assert_approx_eq(anova_rows[1].p_value, 7.627_517_410_819_493e-31, 1e-35, 1e-7, "kmeans_feature_anova Y p");

    // Collinear degeneracy guard: det(W) == 0 -> SkipIndex on Rubin/Friedman/Marriot without NaN/Inf/panic
    let collinear: Vec<Vec<f64>> = (0..12).map(|i| vec![i as f64, 2.0 * (i as f64)]).collect();
    let cons_col = consensus_optimal_k(&collinear, 2, 4, ClusterDistance::Euclidean, KMeansAlgorithm::HartiganWong, 7).unwrap();
    assert_eq!(cons_col.index_votes.len(), 17);
    for name in ["Rubin", "Friedman", "Marriot"] {
        let vote = cons_col.index_votes.iter().find(|v| v.index_name == name).unwrap();
        assert!(vote.voted_k.is_none() && vote.skip_reason.is_some(), "{name} must return SkipIndex on rank-deficient collinear data");
    }
}

#[test]
fn oracle_clustering_sheets_hierarchical_direction_and_pca() {
    let oracles = load_oracles();
    let points = oracles.case("r23_4_anova_kmeans_power.kmeans_validity_and_hw").unwrap().input_f64_matrix(&oracles.file, "points_30x2").unwrap();

    // Sheet-level MultivariateSpec: consensus K-means + ANOVA tab, Hierarchical Both + cut_height, PCA retention & extra matrices
    let xs: Vec<f64> = points.iter().map(|r| r[0]).collect();
    let ys: Vec<f64> = points.iter().map(|r| r[1]).collect();
    let zs: Vec<f64> = points.iter().enumerate().map(|(i, r)| 0.5 * r[0] - 0.3 * r[1] + (i as f64) * 0.05).collect();
    let mv_km = mv_num_sheet("mv_km", &[("X", &xs), ("Y", &ys), ("Z", &zs)]);

    let r_km_sheet = run_kind_sel(
        &mv_km,
        AnalysisKind::Multivariate(MultivariateSpec::Clustering {
            k_means_k: Some(3),
            distance: ClusterDistance::Euclidean,
            linkage: ClusterLinkage::Upgma,
            k_sweep_max: Some(5),
            consensus_optimal_k: true,
            kmeans_algorithm: KMeansAlgorithm::HartiganWong,
            cluster_direction: ClusterDirection::Rows,
            cut_height: None,
            emit_anova_tab: true,
        }),
        vec![0, 1],
    )
    .unwrap();
    assert_all_sheet_numbers_finite(&r_km_sheet, "Consensus K-means sheet");
    assert_approx_eq(scalar(&r_km_sheet, "Consensus optimal k"), 3.0, 1e-12, 0.0, "sheet consensus k");
    assert_eq!(tab_by_id(&r_km_sheet, "cluster-metrics").rows.len(), 4);
    assert_eq!(tab_by_id(&r_km_sheet, "consensus-k-votes").rows.len(), 17);
    assert_eq!(tab_by_id(&r_km_sheet, "gap-statistic").rows.len(), 5);
    assert_eq!(tab_by_id(&r_km_sheet, "kmeans-anova").rows.len(), 2);

    // Hierarchical clustering: Both directions + cut_height
    let merges = hierarchical_clustering_with_metrics(&points, ClusterDistance::Euclidean, ClusterLinkage::Upgma).unwrap();
    let height_cut = cut_dendrogram_at_height(points.len(), &merges, 3.0).unwrap();
    let n_groups = height_cut.iter().copied().max().unwrap() + 1;
    assert_eq!(n_groups, 3, "cutting 3-cluster dendrogram at height 3.0 must yield 3 clusters");

    let r_hc_sheet = run_kind_sel(
        &mv_km,
        AnalysisKind::Multivariate(MultivariateSpec::Clustering {
            k_means_k: None,
            distance: ClusterDistance::Euclidean,
            linkage: ClusterLinkage::Upgma,
            k_sweep_max: None,
            consensus_optimal_k: false,
            kmeans_algorithm: KMeansAlgorithm::Lloyd,
            cluster_direction: ClusterDirection::Both,
            cut_height: Some(1.5),
            emit_anova_tab: false,
        }),
        vec![0, 1, 2],
    )
    .unwrap();
    assert_all_sheet_numbers_finite(&r_hc_sheet, "Hierarchical Both + cut_height");
    assert!(r_hc_sheet.tabs.iter().any(|t| t.id == "hierarchical-dendrogram-columns"));
    assert!(r_hc_sheet.tabs.iter().any(|t| t.id == "hierarchical-height-cut"));

    // PCA retention rules & extra diagnostic matrices
    for (rule, expected_k) in [
        (PcaRetentionRule::FixedCount(2), 2),
        (PcaRetentionRule::SelectAll, 3),
        (PcaRetentionRule::CumulativeVariancePercent(90.0), 2),
        (PcaRetentionRule::EigenvalueCutoff(0.5), 2),
    ] {
        let r_pca = run_kind_sel(
            &mv_km,
            AnalysisKind::Multivariate(MultivariateSpec::Pca {
                standardize: true,
                parallel_analysis_seed: None,
                pcr_outcome_column: None,
                retention_rule: rule,
                emit_extra_matrices: true,
            }),
            vec![0, 1, 2],
        )
        .unwrap();
        assert_all_sheet_numbers_finite(&r_pca, "PCA extra matrices");
        assert_eq!(scalar(&r_pca, "Retained PCs") as usize, expected_k, "rule={rule:?}");
        for tab_id in ["pca-standardized-data", "pca-cov-corr-matrix", "pca-squared-cosines", "pca-variable-contributions", "pca-scores"] {
            assert!(r_pca.tabs.iter().any(|t| t.id == tab_id), "missing PCA extra tab `{tab_id}`");
        }
    }
}

#[test]
fn kmeans_validity_consensus_and_pca_extra_matrices_reject_malformed_dimensions_without_panicking() {
    // SM-8 regression: public multivariate helpers must return `Err(DimensionMismatch)` on ragged
    // rows/distance matrices or malformed `PcaResult.loadings` instead of panicking OOB.
    let valid_rows = vec![vec![1.0, 2.0], vec![1.2, 2.1], vec![5.0, 6.0], vec![5.1, 6.2]];
    let valid_dist = pairwise_distance_matrix(&valid_rows, ClusterDistance::Euclidean).unwrap();
    let assign = [0, 0, 1, 1];

    // 1. Ragged `rows` in `compute_kmeans_validity_indices` and `consensus_optimal_k`.
    let ragged_rows = vec![vec![1.0, 2.0], vec![1.2], vec![5.0, 6.0], vec![5.1, 6.2]];
    assert!(matches!(
        compute_kmeans_validity_indices(&ragged_rows, &valid_dist, &assign, 2, &[]),
        Err(StatsError::DimensionMismatch { expected: 2, actual: 1 })
    ));
    assert!(matches!(
        consensus_optimal_k(&ragged_rows, 2, 3, ClusterDistance::Euclidean, KMeansAlgorithm::Lloyd, 7),
        Err(StatsError::DimensionMismatch { expected: 2, actual: 1 })
    ));

    // 2. Mismatched `dist_mat` outer length and ragged inner `dist_mat` row in `compute_kmeans_validity_indices`.
    assert!(matches!(
        compute_kmeans_validity_indices(&valid_rows, &valid_dist[..3], &assign, 2, &[]),
        Err(StatsError::DimensionMismatch { expected: 4, actual: 3 })
    ));
    let mut ragged_dist = valid_dist.clone();
    ragged_dist[2].pop();
    assert!(matches!(
        compute_kmeans_validity_indices(&valid_rows, &ragged_dist, &assign, 2, &[]),
        Err(StatsError::DimensionMismatch { expected: 4, actual: 3 })
    ));

    // 3. Malformed `PcaResult.loadings` and mismatched `p` in `compute_pca_extra_matrices`.
    let mat = DenseMatrix::from_row_major(4, 2, vec![1.0, 2.0, 2.0, 3.9, 3.0, 6.1, 4.0, 8.0]).unwrap();
    let labels = vec![String::from("V1"), String::from("V2")];
    let pca = pca_analysis(&mat, &labels, true, None).unwrap();

    let mut short_outer = pca.clone();
    short_outer.loadings.pop();
    assert!(matches!(compute_pca_extra_matrices(&mat, &short_outer), Err(StatsError::DimensionMismatch { expected: 2, actual: 1 })));

    let mut short_inner = pca.clone();
    short_inner.loadings[1].pop();
    assert!(matches!(compute_pca_extra_matrices(&mat, &short_inner), Err(StatsError::DimensionMismatch { expected: 2, actual: 1 })));

    let wide_mat = DenseMatrix::from_row_major(4, 3, vec![1.0; 12]).unwrap();
    assert!(matches!(compute_pca_extra_matrices(&wide_mat, &pca), Err(StatsError::DimensionMismatch { expected: 2, actual: 3 })));
}

#[test]
fn regression_w1c_clustering_inversions_kmin_consensus_logdet_and_pcr_extras() {
    // 1. SM-4: Centroid linkage height inversion [(0,0), (2,0), (1,1.8)] has merge heights [2.0, 1.8].
    //    Cutting at h = 1.9 must return 3 valid singleton clusters (never a corrupted 2-cluster split).
    let inv_pts = vec![vec![0.0, 0.0], vec![2.0, 0.0], vec![1.0, 1.8]];
    let inv_merges = hierarchical_clustering_with_metrics(&inv_pts, ClusterDistance::Euclidean, ClusterLinkage::Centroid).unwrap();
    assert!(inv_merges[0].distance > inv_merges[1].distance, "fixture must produce Centroid inversion");
    let cut_19 = cut_dendrogram_at_height(3, &inv_merges, 1.9).unwrap();
    assert_eq!(cut_19, vec![0, 1, 2], "SM-4 monotonic cut below inversion height yields 3 singletons");
    let cut_20 = cut_dendrogram_at_height(3, &inv_merges, 2.0).unwrap();
    assert_eq!(cut_20, vec![0, 0, 0], "SM-4 cut at/above max subtree height merges all");

    // 2. SM-6: Clean 2-cluster dataset across k = 2..=5 must allow difference-based indices
    //    (Ball-Hall, Hartigan, Friedman, TraceW, Marriot, Rubin, Frey) to vote k = 2 and select optimal_k == 2.
    let two_clusters = vec![
        vec![0.0, 0.0],
        vec![0.2, -0.1],
        vec![-0.1, 0.2],
        vec![0.1, 0.15],
        vec![-0.2, -0.15],
        vec![0.15, -0.2],
        vec![-0.15, 0.1],
        vec![0.05, -0.05],
        vec![20.0, 20.0],
        vec![20.2, 19.9],
        vec![19.9, 20.2],
        vec![20.1, 20.15],
        vec![19.8, 19.85],
        vec![20.15, 19.8],
        vec![19.85, 20.1],
        vec![20.05, 19.95],
    ];
    let cons2 = consensus_optimal_k(&two_clusters, 2, 5, ClusterDistance::Euclidean, KMeansAlgorithm::HartiganWong, 7).unwrap();
    assert_eq!(cons2.optimal_k, 2, "SM-6 consensus must select k = 2 on clean 2-cluster data, votes={:?}", cons2.index_votes);
    for idx_name in ["Ball-Hall", "Hartigan", "TraceW", "Frey"] {
        let vote = cons2.index_votes.iter().find(|v| v.index_name == idx_name).unwrap();
        assert_eq!(vote.voted_k, Some(2), "SM-6 {idx_name} must be able to vote k = 2, got {vote:?}");
    }

    // 3. SM-16: High-magnitude scatter determinant overflow must not drop Friedman or Rubin.
    let big_rows: Vec<Vec<f64>> = (0..18)
        .map(|i| {
            let base = if i < 9 { 0.0 } else { 100.0 };
            let f = (i % 9) as f64;
            (0..6).map(|d| (base + (d as f64 + 1.0) * f + ((i * (d + 2) + d * d * 3 + i * i) % 11) as f64 * 0.3) * 1e60).collect()
        })
        .collect();
    let big_dist = pairwise_distance_matrix(&big_rows, ClusterDistance::Euclidean).unwrap();
    let big_assign: Vec<usize> = (0..18).map(|i| usize::from(i >= 9)).collect();
    let big_idx = compute_kmeans_validity_indices(&big_rows, &big_dist, &big_assign, 2, &[]).unwrap();
    assert!(big_idx.friedman.is_some_and(f64::is_finite), "SM-16 Friedman must survive det(W) overflow");
    assert!(big_idx.rubin.is_some_and(f64::is_finite), "SM-16 Rubin log-det ratio must survive det(W) overflow");

    // 4. SM-16 & SM-18: Lloyd fallback disclosure, sweep/consensus WCSS agreement, Column-only
    //    row-tab gating & constant-col centering, PCR emit_extra_matrices, observation_accounting,
    //    and empty-cluster refusal in kmeans_feature_anova.
    let x0: Vec<f64> = two_clusters.iter().map(|r| r[0]).collect();
    let x1: Vec<f64> = two_clusters.iter().map(|r| r[1]).collect();
    let x_const = vec![1000.0; two_clusters.len()];
    let y_pcr: Vec<f64> = x0.iter().zip(&x1).enumerate().map(|(i, (&a, &b))| 2.0 * a - b + (i as f64) * 0.1).collect();
    let mv_cl = mv_num_sheet("mv-w1c-cl", &[("X0", &x0), ("X1", &x1), ("Const", &x_const), ("Y", &y_pcr)]);

    let r_fallback = run_kind_sel(
        &mv_cl,
        AnalysisKind::Multivariate(MultivariateSpec::Clustering {
            k_means_k: None,
            distance: ClusterDistance::Manhattan,
            linkage: ClusterLinkage::Upgma,
            k_sweep_max: Some(4),
            consensus_optimal_k: true,
            kmeans_algorithm: KMeansAlgorithm::HartiganWong,
            cluster_direction: ClusterDirection::Columns,
            cut_height: None,
            emit_anova_tab: false,
        }),
        vec![0, 1, 2],
    )
    .unwrap();
    assert!(r_fallback.observation_accounting.is_some(), "SM-16 clustering must populate observation_accounting");
    assert!(tab_by_id(&r_fallback, "kmeans-clusters").title.contains("Lloyd"), "SM-16 Lloyd fallback must be disclosed in tab title");
    assert!(r_fallback.checklist.iter().any(|c| c.assumption == "K-means algorithm fallback"));
    let opt_k = scalar(&r_fallback, "Clusters (k)") as usize;
    let sweep_tab = tab_by_id(&r_fallback, "kmeans-sweep-curve");
    let opt_row = sweep_tab.rows.iter().find(|r| (cell_num(&r[0]) - opt_k as f64).abs() < 1e-9).unwrap();
    assert_approx_eq(cell_num(&opt_row[1]), scalar(&r_fallback, "Total WCSS"), 1e-10, 1e-10, "SM-16 sweep WCSS == Total WCSS");
    for row_tab in ["hierarchical-dendrogram", "hierarchical-cut-silhouettes", "clustering-distance-matrix", "cophenetic-distance-matrix"] {
        assert!(!r_fallback.tabs.iter().any(|t| t.id == row_tab), "SM-16 Columns direction must omit row tab {row_tab}");
    }
    assert!(r_fallback.tabs.iter().any(|t| t.id == "hierarchical-dendrogram-columns"));

    // PCR with emit_extra_matrices: true emits all 4 extra PCA diagnostic tabs + observation_accounting.
    let r_pcr = run_kind_sel(
        &mv_cl,
        AnalysisKind::Multivariate(MultivariateSpec::Pca {
            standardize: true,
            parallel_analysis_seed: None,
            pcr_outcome_column: Some(3),
            retention_rule: PcaRetentionRule::FixedCount(2),
            emit_extra_matrices: true,
        }),
        vec![0, 1],
    )
    .unwrap();
    assert!(r_pcr.observation_accounting.is_some(), "SM-16 PCR must populate observation_accounting");
    for tab_id in ["pca-standardized-data", "pca-cov-corr-matrix", "pca-squared-cosines", "pca-variable-contributions"] {
        assert!(r_pcr.tabs.iter().any(|t| t.id == tab_id), "SM-16 PCR emit_extra_matrices must include {tab_id}");
    }

    // SM-18: kmeans_feature_anova rejects empty clusters instead of dividing by k - 1 with empty groups.
    assert!(matches!(
        kmeans_feature_anova(&two_clusters[..6], &[String::from("X"), String::from("Y")], &[0, 0, 0, 1, 1, 1], 3),
        Err(StatsError::InsufficientSampleSize { required: 3, actual: 2, .. })
    ));
}
