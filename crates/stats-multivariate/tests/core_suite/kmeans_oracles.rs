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
    //    (Ball-Hall, Hartigan, TraceW) to vote k = 2 and select optimal_k == 2.
    //    (Per CB-1630, Frey leaves k=1 undefined rather than forcing a negative k=1 ratio.)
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
    for idx_name in ["Ball-Hall", "Hartigan", "TraceW"] {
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

#[test]
fn clustering_constant_anova_descriptive_cosine_unsquared_marriott_frey_gap_skip_and_scale_footnotes() {
    // 1. CB-1621: Constant columns (0.1 and 37.2) produce F = 0, P = 1, R^2 = 0 (never F = Inf, P = 0).
    let const_rows: Vec<Vec<f64>> = (0..10).map(|i| vec![0.1, 37.2, if i < 5 { 0.0 } else { 10.0 }]).collect();
    let assigns_5_5 = [0, 0, 0, 0, 0, 1, 1, 1, 1, 1];
    let a5 = kmeans_feature_anova(&const_rows, &["C01".into(), "C372".into(), "Sig".into()], &assigns_5_5, 2).unwrap();
    for r in &a5[..2] {
        assert_eq!(r.f_statistic, 0.0, "constant column {} F must be 0", r.variable);
        assert_eq!(r.p_value, 1.0, "constant column {} P must be 1", r.variable);
        assert_eq!(r.r_squared, 0.0, "constant column {} R^2 must be 0", r.variable);
    }
    let a3 = kmeans_feature_anova(&const_rows[..6], &["C01".into(), "C372".into(), "Sig".into()], &[0, 0, 0, 1, 1, 1], 2).unwrap();
    for r in &a3[..2] {
        assert_eq!(r.f_statistic, 0.0);
        assert_eq!(r.p_value, 1.0);
    }

    // 2. CB-1622, CB-1623, CB-1625, CB-1628: Sheet omits post-selection P values on kmeans-anova,
    //    sums unsquared cosine distance, discloses 8 restarts, unit-normalized centroids, and column standardization + shared cut height.
    let x1 = [1.0, 1.1, 0.9, 10.0, 10.2, 9.8, 1.0, 1.05, 9.9, 10.1];
    let x2 = [0.2, 0.1, 0.3, 0.1, 0.2, 0.15, 0.25, 0.18, 0.12, 0.22];
    let x3 = [5.0, 4.9, 5.1, 0.5, 0.4, 0.6, 5.2, 4.8, 0.55, 0.45];
    let mv_cos = mv_num_sheet("mv-cos-disclose", &[("A", &x1), ("B", &x2), ("C", &x3)]);
    let rs_cos = run_kind_sel(
        &mv_cos,
        AnalysisKind::Multivariate(MultivariateSpec::Clustering {
            k_means_k: Some(2),
            distance: ClusterDistance::Cosine,
            linkage: ClusterLinkage::Upgma,
            k_sweep_max: Some(3),
            consensus_optimal_k: false,
            kmeans_algorithm: KMeansAlgorithm::Lloyd,
            cluster_direction: ClusterDirection::Both,
            cut_height: Some(0.5),
            emit_anova_tab: true,
        }),
        vec![0, 1, 2],
    )
    .unwrap();
    let anova_tab = tab_by_id(&rs_cos, "kmeans-anova");
    assert!(
        !anova_tab.column_headers.iter().any(|h| h.contains("P value")),
        "kmeans-anova must omit invalid post-selection P value: {:?}",
        anova_tab.column_headers
    );
    assert!(anova_tab.footnotes.iter().any(|f| f.contains("Descriptive only")));
    assert!(rs_cos.checklist.iter().any(|c| c.assumption == "Post-selection cluster ANOVA"));

    let km_tab = tab_by_id(&rs_cos, "kmeans-clusters");
    assert!(km_tab.footnotes.iter().any(|f| f.contains("8 deterministic k-means++ restarts")));
    assert!(km_tab.footnotes.iter().any(|f| f.contains("L2 unit-normalized")));
    let sweep_tab = tab_by_id(&rs_cos, "kmeans-sweep-curve");
    assert!(sweep_tab.column_headers[1].contains("dissimilarity"), "headers={:?}", sweep_tab.column_headers);
    let assign_tab = tab_by_id(&rs_cos, "kmeans-assignments");
    // oracle: exact analytical sum of unsquared cosine point-to-centroid distances equals Total WCSS scalar.
    let unsquared_sum: f64 = assign_tab.rows.iter().map(|r| cell_num(&r[1])).sum();
    assert_approx_eq(scalar(&rs_cos, "Total WCSS"), unsquared_sum, 1e-10, 1e-10, "CB-1623 unsquared cosine dispersion");

    let col_dendro = tab_by_id(&rs_cos, "hierarchical-dendrogram-columns");
    assert!(col_dendro.footnotes.iter().any(|f| f.contains("z-standardizes each variable")));
    let col_cut = tab_by_id(&rs_cos, "hierarchical-height-cut-columns");
    assert!(col_cut.footnotes.iter().any(|f| f.contains("Shared cut height")));
    let row_cut = tab_by_id(&rs_cos, "hierarchical-height-cut");
    assert!(row_cut.footnotes.iter().any(|f| f.contains("Shared cut height")));

    // 3. CB-1626: Marriott index remains scale-invariant at 1e-10 across 20 variables (omits underflowed raw value, votes k = 3).
    let mut rows_3c: Vec<Vec<f64>> = Vec::with_capacity(90);
    let mut lcg: u64 = 0x5EED_1626_u64;
    let centers_3c = [0.0_f64, 4.0_f64, 8.0_f64];
    for &cx in &centers_3c {
        for _ in 0..30_usize {
            let v: Vec<f64> = (0..20)
                .map(|j| {
                    lcg = lcg.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
                    let u = ((lcg >> 33) as f64) / ((1_u64 << 31) as f64) - 0.5;
                    (if j == 0 { cx } else { 0.0 }) + u * 1.0
                })
                .collect();
            rows_3c.push(v);
        }
    }
    let rows_3c_tiny: Vec<Vec<f64>> = rows_3c.iter().map(|r| r.iter().map(|&v| v * 1e-10).collect()).collect();
    let cons_base = consensus_optimal_k(&rows_3c, 2, 5, ClusterDistance::Euclidean, KMeansAlgorithm::HartiganWong, 42).unwrap();
    let cons_tiny = consensus_optimal_k(&rows_3c_tiny, 2, 5, ClusterDistance::Euclidean, KMeansAlgorithm::HartiganWong, 42).unwrap();
    let m_base = cons_base.index_votes.iter().find(|v| v.index_name == "Marriot").unwrap().voted_k;
    let m_tiny = cons_tiny.index_votes.iter().find(|v| v.index_name == "Marriot").unwrap().voted_k;
    assert_eq!(m_base, Some(3), "baseline Marriott should vote k=3");
    assert_eq!(m_tiny, Some(3), "CB-1626 1e-10 scaled Marriott must still vote k=3");
    assert!(cons_tiny.metrics_by_k.iter().all(|m| m.marriot.is_none()), "underflowed raw Marriott must be omitted (None)");

    // 4. CB-1632: Cosine Hartigan k=1 threshold uses coord_floor (scale-invariant at 1e-14).
    let cos_2c: Vec<Vec<f64>> = (0..20)
        .map(|i| {
            let jitter = ((i % 5) as f64 - 2.0) * 0.03;
            if i < 10 { vec![1.0 + jitter, 0.05 + jitter * 0.5] } else { vec![0.05 + jitter * 0.5, 1.0 + jitter] }
        })
        .collect();
    let cos_2c_tiny: Vec<Vec<f64>> = cos_2c.iter().map(|r| r.iter().map(|&v| v * 1e-14).collect()).collect();
    let h_base = consensus_optimal_k(&cos_2c, 2, 4, ClusterDistance::Cosine, KMeansAlgorithm::Lloyd, 7)
        .unwrap()
        .index_votes
        .into_iter()
        .find(|v| v.index_name == "Hartigan")
        .unwrap()
        .voted_k;
    let h_tiny = consensus_optimal_k(&cos_2c_tiny, 2, 4, ClusterDistance::Cosine, KMeansAlgorithm::Lloyd, 7)
        .unwrap()
        .index_votes
        .into_iter()
        .find(|v| v.index_name == "Hartigan")
        .unwrap()
        .voted_k;
    assert_eq!(h_base, Some(2));
    assert_eq!(h_tiny, Some(2), "CB-1632 1e-14 Cosine Hartigan must match baseline vote k=2");

    // 5. CB-1631: Consensus clustering with n = 1,415 rows skips Gap cleanly instead of failing with gap_work.
    let rows_1415: Vec<Vec<f64>> = (0..1_415)
        .map(|i| {
            let c = if i < 708 { 0.0 } else { 10.0 };
            let j1 = ((i * 17) % 13) as f64 * 0.05;
            let j2 = ((i * 29) % 11) as f64 * 0.05;
            vec![c + j1, c + j2]
        })
        .collect();
    let cons_big = consensus_optimal_k(&rows_1415, 2, 3, ClusterDistance::Euclidean, KMeansAlgorithm::HartiganWong, 7)
        .expect("CB-1631 n = 1,415 consensus clustering must succeed with Gap skipped");
    let gap_v = cons_big.index_votes.iter().find(|v| v.index_name == "Gap").unwrap();
    assert_eq!(gap_v.voted_k, None);
    assert!(gap_v.skip_reason.as_deref().is_some_and(|s| s.contains("Gap skipped")));
    assert_eq!(cons_big.optimal_k, 2);
}

#[test]
fn kmeans_extreme_scales_and_zero_within_variance_feature_anova() {
    let base_rows =
        vec![vec![1.0, 2.0], vec![1.2, 2.3], vec![0.9, 1.8], vec![1.1, 2.1], vec![10.0, 20.1], vec![10.3, 19.7], vec![9.8, 20.4], vec![10.1, 19.9]];
    let labels = vec![String::from("V1"), String::from("V2")];
    let base_a = kmeans_feature_anova(&base_rows, &labels, &[0, 0, 0, 0, 1, 1, 1, 1], 2).unwrap();

    for scale in [1e-160_f64, 1e-40, 1e160] {
        let scaled: Vec<Vec<f64>> = base_rows.iter().map(|r| r.iter().map(|&v| v * scale).collect()).collect();
        for algo in [KMeansAlgorithm::Lloyd, KMeansAlgorithm::HartiganWong, KMeansAlgorithm::MacQueen] {
            let km = kmeans_with_algorithm(&scaled, 2, ClusterDistance::Euclidean, algo, 42).unwrap();
            assert!(km.mean_silhouette > 0.8, "{algo:?} at {scale:e} collapsed clusters: sil={}", km.mean_silhouette);
            let c0 = km.assignments[0];
            assert!(km.assignments[..4].iter().all(|&a| a == c0) && km.assignments[4..].iter().all(|&a| a != c0));
        }
        let sa = kmeans_feature_anova(&scaled, &labels, &[0, 0, 0, 0, 1, 1, 1, 1], 2).unwrap();
        for j in 0..2 {
            assert_approx_eq(sa[j].f_statistic, base_a[j].f_statistic, 1e-9, 1e-9, &format!("F at {scale:e} col {j}"));
            assert_approx_eq(sa[j].r_squared, base_a[j].r_squared, 1e-11, 1e-11, &format!("R2 at {scale:e} col {j}"));
        }
    }

    // Zero within-cluster variance across distinct cluster means must produce NaN F/P/R^2, never F = Inf / P = 0 / R^2 = 1,
    // including non-dyadic values like 0.3 whose mean subtraction leaves O(eps) dust.
    let zero_w = vec![vec![0.0, 0.3], vec![0.0, 0.3], vec![0.0, 0.1_f64 + 0.2_f64], vec![10.0, 1.0], vec![10.0, 1.0], vec![10.0, 1.0]];
    let zw = kmeans_feature_anova(&zero_w, &labels, &[0, 0, 0, 1, 1, 1], 2).unwrap();
    for r in &zw {
        assert_eq!(r.ss_within, 0.0, "constant cluster ss_within must be 0, got {r:?}");
        assert!(r.f_statistic.is_nan() && r.p_value.is_nan() && r.r_squared.is_nan(), "expected NaN F/P/R2 on ms_w=0, got {r:?}");
    }

    // Sheet at 1e160 marks overflowed SS/MS/WCSS cleanly instead of dropping cells to Empty.
    use curvebook_doc::ResultCell;
    let v1_hi: Vec<f64> = base_rows.iter().map(|r| r[0] * 1e160).collect();
    let v2_hi: Vec<f64> = base_rows.iter().map(|r| r[1] * 1e160).collect();
    let mv_hi = mv_num_sheet("km-1e160", &[("V1", &v1_hi), ("V2", &v2_hi)]);
    let rs = run_kind_sel(
        &mv_hi,
        AnalysisKind::Multivariate(MultivariateSpec::Clustering {
            k_means_k: Some(2),
            distance: ClusterDistance::Euclidean,
            linkage: curvebook_doc::ClusterLinkage::default(),
            k_sweep_max: None,
            consensus_optimal_k: false,
            kmeans_algorithm: KMeansAlgorithm::Lloyd,
            cluster_direction: curvebook_doc::ClusterDirection::Rows,
            cut_height: None,
            emit_anova_tab: true,
        }),
        vec![0, 1],
    )
    .unwrap();
    let anova_tab = rs.tabs.iter().find(|t| t.id == "kmeans-anova").expect("kmeans-anova");
    assert!(anova_tab.rows.iter().flatten().all(|c| !matches!(c, ResultCell::Empty)));
    assert!(anova_tab.rows.iter().flatten().any(|c| matches!(c, ResultCell::Text(s) if s == "Exceeds f64 range")));
}
