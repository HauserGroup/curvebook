//! `D1` R 4.5.2 and exact-symmetry oracle tests for clustering validity indices,
//! silhouette, pairwise-complete hierarchical clustering, and PCA retention rules.

use curvebook_doc::{ClusterDistance, ClusterLinkage, KMeansAlgorithm, PcaRetentionRule};
use curvebook_math::linalg::matrix::DenseMatrix;
use curvebook_stats_multivariate::multivariate::{
    compute_gap_statistic, compute_kmeans_validity_indices, compute_mean_silhouette_from_dist, cophenetic_correlation, cophenetic_distance_matrix,
    hierarchical_clustering_pairwise_complete, hierarchical_clustering_with_metrics, pairwise_distance_matrix, pca_analysis,
    select_pca_retained_components,
};
use curvebook_testkit::assert_approx_eq;
use curvebook_testkit::oracle::CaseFile;

fn load_core_gaps_oracles() -> CaseFile {
    CaseFile::from_json_str("core_gaps.json", include_str!("../../../stats/tests/oracles/core_gaps.json")).unwrap()
}

fn load_clustering_validity_oracles() -> CaseFile {
    CaseFile::from_json_str("clustering_validity.json", include_str!("../../../stats/tests/oracles/clustering_validity.json")).unwrap()
}

fn load_clustering_kde_roc_oracles() -> CaseFile {
    CaseFile::from_json_str("clustering_kde_roc_oracles.json", include_str!("../../../stats/tests/oracles/clustering_kde_roc_oracles.json")).unwrap()
}

#[test]
fn clustering_silhouette_pairwise_hclust_and_pca_retention_match_r_4_5_2() {
    let oracles = load_core_gaps_oracles();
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
fn clustering_validity_oracles_match_r_cluster_aov_and_exact_symmetry() {
    let oracles = load_clustering_validity_oracles();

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
    let oracles = load_clustering_validity_oracles();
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
    let oracles = load_clustering_validity_oracles();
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
fn kmeans_hartigan_wong_macqueen_consensus_and_wcss_checklist_preserve_sub_1e7_scale_invariance() {
    use super::common::{mv_num_sheet, run_kind};
    use curvebook_doc::{AnalysisKind, ClusterDistance, ClusterLinkage, KMeansAlgorithm, MultivariateSpec};
    use curvebook_stats_multivariate::multivariate::{consensus_optimal_k, kmeans_with_algorithm};

    // Three cleanly separated 2D clusters at unit scale vs nanomolar (1e-9) and picomolar (1e-12).
    let base_pts: Vec<Vec<f64>> = vec![
        vec![0.0, 0.0],
        vec![0.1, -0.1],
        vec![-0.1, 0.1],
        vec![0.05, 0.05],
        vec![10.0, 0.0],
        vec![10.1, 0.1],
        vec![9.9, -0.1],
        vec![10.05, -0.05],
        vec![0.0, 10.0],
        vec![0.1, 10.1],
        vec![-0.1, 9.9],
        vec![-0.05, 10.05],
    ];
    for alg in [KMeansAlgorithm::HartiganWong, KMeansAlgorithm::MacQueen] {
        let base_fit = kmeans_with_algorithm(&base_pts, 3, ClusterDistance::Euclidean, alg, 7).unwrap();
        let base_cons = consensus_optimal_k(&base_pts, 2, 5, ClusterDistance::Euclidean, alg, 7).unwrap();
        assert_eq!(base_cons.optimal_k, 3);
        for scale in [1e-9_f64, 1e-12_f64] {
            let scaled: Vec<Vec<f64>> = base_pts.iter().map(|r| r.iter().map(|&v| v * scale).collect()).collect();
            let fit = kmeans_with_algorithm(&scaled, 3, ClusterDistance::Euclidean, alg, 7).unwrap();
            assert_approx_eq(fit.mean_silhouette, base_fit.mean_silhouette, 1e-9, 1e-9, &format!("{alg:?} scale={scale:e} silhouette"));
            let cons = consensus_optimal_k(&scaled, 2, 5, ClusterDistance::Euclidean, alg, 7).unwrap();
            assert_eq!(cons.optimal_k, 3, "{alg:?} scale={scale:e} consensus_optimal_k collapsed to {}", cons.optimal_k);
        }
    }

    // Clustering checklist formats small-scale WCSS adaptively instead of collapsing to "0.00".
    let x_col: Vec<f64> = base_pts.iter().map(|r| r[0] * 1e-9).collect();
    let y_col: Vec<f64> = base_pts.iter().map(|r| r[1] * 1e-9).collect();
    let sheet = mv_num_sheet("clust-nm", &[("X", &x_col), ("Y", &y_col)]);
    let res = run_kind(
        &sheet,
        AnalysisKind::Multivariate(MultivariateSpec::Clustering {
            k_means_k: Some(3),
            linkage: ClusterLinkage::Ward,
            distance: ClusterDistance::Euclidean,
            kmeans_algorithm: KMeansAlgorithm::HartiganWong,
            k_sweep_max: None,
            consensus_optimal_k: false,
            cluster_direction: Default::default(),
            cut_height: None,
            emit_anova_tab: false,
        }),
    )
    .unwrap();
    let item = res.checklist.iter().find(|c| c.assumption == "Cluster separation quality & cophenetic fit").expect("cluster checklist");
    let metric = item.diagnostic_metric.as_deref().expect("metric");
    assert!(!metric.contains("WCSS = 0.00,"), "small-scale WCSS must not collapse to 0.00: {metric}");
}

#[test]
fn pairwise_complete_column_dendrogram_ratkowsky_and_femtomolar_consensus_indices() {
    use super::common::{mv_num_sheet, run_kind};
    use curvebook_doc::{AnalysisKind, ClusterDirection, ClusterDistance, ClusterLinkage, KMeansAlgorithm, MultivariateSpec};
    use curvebook_stats_multivariate::multivariate::consensus_optimal_k;

    // 1.(a): Pairwise-complete Cosine/Pearson/Euclidean/Manhattan handle extreme scales without Inf/Inf -> 2.0 or overflow -> 1.0.
    let big_cos_rows =
        vec![vec![Some(1e200), Some(1e200), None], vec![Some(1e200), Some(1e200), Some(1e200)], vec![Some(-1e200), Some(1e200), Some(1e200)]];
    let cos_merges = hierarchical_clustering_pairwise_complete(&big_cos_rows, 3, ClusterDistance::Cosine, ClusterLinkage::Single).unwrap().unwrap();
    assert_approx_eq(cos_merges[0].distance, 0.0, 1e-12, 1e-12, "identical [1e200, 1e200] Cosine distance must be 0.0 (not 2.0)");

    let big_pear_rows =
        vec![vec![Some(1e80), Some(2e80), Some(3e80)], vec![Some(2e80), Some(4e80), Some(6e80)], vec![Some(3e80), Some(2e80), Some(1e80)]];
    let pear_merges =
        hierarchical_clustering_pairwise_complete(&big_pear_rows, 3, ClusterDistance::Pearson, ClusterLinkage::Single).unwrap().unwrap();
    assert_approx_eq(pear_merges[0].distance, 0.0, 1e-12, 1e-12, "proportional 1e80 Pearson distance must be 0.0");

    // 2.(b): Column hierarchical clustering on picomolar (1e-16) data does not collapse to flat zero dendrogram.
    let col_a = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0];
    let col_b = [1.1, 2.2, 2.9, 4.1, 5.0, 5.9];
    let col_c = [6.0, 5.0, 4.0, 3.0, 2.0, 1.0];
    let run_col_dendro = |scale: f64| -> Vec<f64> {
        let a: Vec<f64> = col_a.iter().map(|&v| v * scale).collect();
        let b: Vec<f64> = col_b.iter().map(|&v| v * scale).collect();
        let c: Vec<f64> = col_c.iter().map(|&v| v * scale).collect();
        let sh = mv_num_sheet("col-dendro", &[("A", &a), ("B", &b), ("C", &c)]);
        let res = run_kind(
            &sh,
            AnalysisKind::Multivariate(MultivariateSpec::Clustering {
                k_means_k: None,
                linkage: ClusterLinkage::Complete,
                distance: ClusterDistance::Euclidean,
                kmeans_algorithm: KMeansAlgorithm::Lloyd,
                k_sweep_max: None,
                consensus_optimal_k: false,
                cluster_direction: ClusterDirection::Columns,
                cut_height: None,
                emit_anova_tab: false,
            }),
        )
        .unwrap();
        let tab = res.tabs.iter().find(|t| t.id == "hierarchical-dendrogram-columns").unwrap();
        tab.rows.iter().map(|r| r[2].as_f64().unwrap()).collect()
    };
    let h_unit = run_col_dendro(1.0);
    let h_pico = run_col_dendro(1e-16);
    assert!(h_pico.iter().any(|&h| h > 1.0), "picomolar column dendrogram must not collapse to 0: {h_pico:?}");
    for (u, p) in h_unit.iter().zip(h_pico.iter()) {
        assert_approx_eq(*p, *u, 1e-10, 1e-10, "picomolar column dendrogram height");
    }

    // 3. Ratkowsky index stays scale-invariant at 1e160 and 1e-160 (never masks Inf/Inf to 0.0).
    let (pts, labels) = validity_fixture_k3_unequal_lattice();
    let dm_base = pairwise_distance_matrix(&pts, ClusterDistance::Euclidean).unwrap();
    let base_idx = compute_kmeans_validity_indices(&pts, &dm_base, &labels, 3, &[]).unwrap();
    let base_rat = base_idx.ratkowsky.expect("base Ratkowsky");
    assert!(base_rat > 0.1);
    for scale in [1e160_f64, 1e-160_f64] {
        let pts_sc: Vec<Vec<f64>> = pts.iter().map(|r| r.iter().map(|&v| v * scale).collect()).collect();
        let dm_sc = pairwise_distance_matrix(&pts_sc, ClusterDistance::Euclidean).unwrap();
        let idx_sc = compute_kmeans_validity_indices(&pts_sc, &dm_sc, &labels, 3, &[]).unwrap();
        let rat_sc = idx_sc.ratkowsky.unwrap_or_else(|| panic!("Ratkowsky at scale={scale:e}"));
        assert_approx_eq(rat_sc, base_rat, 1e-10, 1e-10, &format!("Ratkowsky scale={scale:e}"));
    }

    // 4. All 9 scale-invariant validity indices stay populated and scale-invariant on femtomolar (1e-16) and 1e-31 data.
    let base_pts: Vec<Vec<f64>> = vec![
        vec![0.0, 0.0],
        vec![0.2, -0.1],
        vec![-0.1, 0.2],
        vec![0.1, 0.1],
        vec![10.0, 0.0],
        vec![10.2, 0.1],
        vec![9.8, -0.2],
        vec![10.1, -0.1],
        vec![0.0, 10.0],
        vec![0.1, 10.2],
        vec![-0.2, 9.8],
        vec![-0.1, 10.1],
    ];
    let base_cons = consensus_optimal_k(&base_pts, 2, 4, ClusterDistance::Euclidean, KMeansAlgorithm::Lloyd, 17).unwrap();
    let base_m3 = base_cons.metrics_by_k.iter().find(|m| m.k == 3).unwrap();
    for scale in [1e-16_f64, 1e-31_f64] {
        let scaled: Vec<Vec<f64>> = base_pts.iter().map(|r| r.iter().map(|&v| v * scale).collect()).collect();
        let cons = consensus_optimal_k(&scaled, 2, 4, ClusterDistance::Euclidean, KMeansAlgorithm::Lloyd, 17).unwrap();
        assert_eq!(cons.optimal_k, 3, "scale={scale:e} optimal_k must remain 3");
        let m3 = cons.metrics_by_k.iter().find(|m| m.k == 3).unwrap();
        for (name, got, exp) in [
            ("Calinski-Harabasz", m3.calinski_harabasz, base_m3.calinski_harabasz),
            ("Hartigan", m3.hartigan, base_m3.hartigan),
            ("Krzanowski-Lai", m3.krzanowski_lai, base_m3.krzanowski_lai),
            ("Davies-Bouldin", m3.davies_bouldin, base_m3.davies_bouldin),
            ("Dunn", m3.dunn, base_m3.dunn),
            ("C-index", m3.c_index, base_m3.c_index),
            ("McClain-Rao", m3.mcclain, base_m3.mcclain),
            ("Point-Biserial", m3.ptbiserial, base_m3.ptbiserial),
            ("Ratkowsky", m3.ratkowsky, base_m3.ratkowsky),
        ] {
            let g = got.unwrap_or_else(|| panic!("{name} collapsed to None at scale={scale:e}"));
            let e = exp.unwrap_or_else(|| panic!("base {name} missing"));
            assert_approx_eq(g, e, 1e-8, 1e-8, &format!("{name} scale={scale:e}"));
        }
        let base_m2 = base_cons.metrics_by_k.iter().find(|m| m.k == 2).unwrap();
        let m2 = cons.metrics_by_k.iter().find(|m| m.k == 2).unwrap();
        assert_approx_eq(m2.frey.expect("Frey must remain Some"), base_m2.frey.expect("base Frey"), 1e-8, 1e-8, &format!("Frey scale={scale:e}"));
    }
}

#[test]
fn consensus_kmeans_and_gap_statistic_extreme_scales_1e_minus_305_and_1e200() {
    use curvebook_doc::KMeansAlgorithm;
    use curvebook_stats_multivariate::multivariate::{compute_gap_statistic, consensus_optimal_k};

    let base_pts: Vec<Vec<f64>> = vec![
        vec![0.0, 0.0],
        vec![0.2, -0.1],
        vec![-0.1, 0.2],
        vec![0.1, 0.1],
        vec![10.0, 0.0],
        vec![10.2, 0.1],
        vec![9.8, -0.2],
        vec![10.1, -0.1],
        vec![0.0, 10.0],
        vec![0.1, 10.2],
        vec![-0.2, 9.8],
        vec![-0.1, 10.1],
    ];
    let base_cons = consensus_optimal_k(&base_pts, 2, 4, ClusterDistance::Euclidean, KMeansAlgorithm::HartiganWong, 17).unwrap();
    assert_eq!(base_cons.optimal_k, 3);
    let base_m3 = base_cons.metrics_by_k.iter().find(|m| m.k == 3).unwrap();
    let (base_gap_curve, base_gap_k) = compute_gap_statistic(&base_pts, 4, 25, KMeansAlgorithm::HartiganWong, 17).unwrap();
    assert_eq!(base_gap_k, 3);
    let base_gap_vote = base_cons.index_votes.iter().find(|v| v.index_name == "Gap").unwrap().voted_k;

    for scale in [1e-305_f64, 1e-200_f64, 1e200_f64] {
        let scaled: Vec<Vec<f64>> = base_pts.iter().map(|r| r.iter().map(|&v| v * scale).collect()).collect();
        let cons = consensus_optimal_k(&scaled, 2, 4, ClusterDistance::Euclidean, KMeansAlgorithm::HartiganWong, 17).unwrap();
        assert_eq!(cons.optimal_k, base_cons.optimal_k, "scale={scale:e}: optimal_k must match 1.0 baseline");
        let gap_vote = cons.index_votes.iter().find(|v| v.index_name == "Gap").unwrap().voted_k;
        assert_eq!(gap_vote, base_gap_vote, "scale={scale:e}: consensus Gap vote must match baseline");

        let m3 = cons.metrics_by_k.iter().find(|m| m.k == 3).unwrap();
        for (name, got, exp) in [
            ("Calinski-Harabasz", m3.calinski_harabasz, base_m3.calinski_harabasz),
            ("C-index", m3.c_index, base_m3.c_index),
            ("Davies-Bouldin", m3.davies_bouldin, base_m3.davies_bouldin),
            ("Dunn", m3.dunn, base_m3.dunn),
            ("Friedman", m3.friedman, base_m3.friedman),
            ("Hartigan", m3.hartigan, base_m3.hartigan),
            ("Krzanowski-Lai", m3.krzanowski_lai, base_m3.krzanowski_lai),
            ("McClain-Rao", m3.mcclain, base_m3.mcclain),
            ("Point-Biserial", m3.ptbiserial, base_m3.ptbiserial),
            ("Ratkowsky", m3.ratkowsky, base_m3.ratkowsky),
            ("Rubin", m3.rubin, base_m3.rubin),
            ("Silhouette", m3.silhouette, base_m3.silhouette),
        ] {
            let g = got.unwrap_or_else(|| panic!("{name} collapsed to None at scale={scale:e}"));
            let e = exp.unwrap_or_else(|| panic!("base {name} missing"));
            assert_approx_eq(g, e, 1e-8, 1e-8, &format!("{name} scale={scale:e}"));
        }

        let (gap_curve, gap_k) = compute_gap_statistic(&scaled, 4, 25, KMeansAlgorithm::HartiganWong, 17).unwrap();
        assert_eq!(gap_k, base_gap_k, "scale={scale:e}: direct compute_gap_statistic k* must match baseline (not 1)");
        for (pt, bpt) in gap_curve.iter().zip(base_gap_curve.iter()) {
            assert!(pt.se_sim > 0.0 && pt.se_sim.is_finite(), "scale={scale:e} k={}: se_sim collapsed to {}", pt.k, pt.se_sim);
            assert!(pt.log_w.is_finite() && pt.expected_log_w.is_finite(), "scale={scale:e} k={}: log_w non-finite", pt.k);
            assert_approx_eq(pt.gap, bpt.gap, 1e-8, 1e-8, &format!("gap scale={scale:e} k={}", pt.k));
            assert_approx_eq(pt.se_sim, bpt.se_sim, 1e-8, 1e-8, &format!("se_sim scale={scale:e} k={}", pt.k));
        }

        let dm_sc = pairwise_distance_matrix(&scaled, ClusterDistance::Euclidean).unwrap();
        let direct_m3 = compute_kmeans_validity_indices(&scaled, &dm_sc, &base_cons.best_fit.assignments, 3, &[]).unwrap();
        for (name, got, exp) in [
            ("direct CH", direct_m3.calinski_harabasz, base_m3.calinski_harabasz),
            ("direct DB", direct_m3.davies_bouldin, base_m3.davies_bouldin),
            ("direct Dunn", direct_m3.dunn, base_m3.dunn),
            ("direct Rubin", direct_m3.rubin, base_m3.rubin),
            ("direct Friedman", direct_m3.friedman, base_m3.friedman),
            ("direct Ratkowsky", direct_m3.ratkowsky, base_m3.ratkowsky),
            ("direct Silhouette", direct_m3.silhouette, base_m3.silhouette),
        ] {
            let g = got.unwrap_or_else(|| panic!("{name} collapsed to None at scale={scale:e}"));
            let e = exp.unwrap_or_else(|| panic!("base {name} missing"));
            assert_approx_eq(g, e, 1e-8, 1e-8, &format!("{name} scale={scale:e}"));
        }
    }
}

#[test]
fn hclust_remaining_linkages_and_distances_match_scipy() {
    let oracles = load_clustering_kde_roc_oracles();
    let case = oracles.case("hclust_remaining_linkages_and_distances_scipy").unwrap();
    let rows = case.input_f64_matrix(&oracles.file, "rows").unwrap();
    let n = rows.len();

    let condensed = |dmat: &[Vec<f64>]| -> Vec<f64> {
        let mut out = Vec::with_capacity(n * (n - 1) / 2);
        for (i, row) in dmat.iter().enumerate() {
            for &v in row.iter().skip(i + 1) {
                out.push(v);
            }
        }
        out
    };

    let d_euc = pairwise_distance_matrix(&rows, ClusterDistance::Euclidean).unwrap();
    let d_man = pairwise_distance_matrix(&rows, ClusterDistance::Manhattan).unwrap();
    let d_cor = pairwise_distance_matrix(&rows, ClusterDistance::Pearson).unwrap();
    let d_cos = pairwise_distance_matrix(&rows, ClusterDistance::Cosine).unwrap();

    let run_linkage = |dist: ClusterDistance, dmat: &[Vec<f64>], linkage: ClusterLinkage| -> (Vec<f64>, f64) {
        let merges = hierarchical_clustering_with_metrics(&rows, dist, linkage).unwrap();
        let heights: Vec<f64> = merges.iter().map(|m| m.distance).collect();
        let coph_mat = cophenetic_distance_matrix(n, &merges).unwrap();
        let coph = cophenetic_correlation(dmat, &coph_mat).unwrap();
        (heights, coph)
    };

    let (euc_wpgma_h, euc_wpgma_c) = run_linkage(ClusterDistance::Euclidean, &d_euc, ClusterLinkage::Wpgma);
    let (euc_cent_h, euc_cent_c) = run_linkage(ClusterDistance::Euclidean, &d_euc, ClusterLinkage::Centroid);
    let (euc_med_h, euc_med_c) = run_linkage(ClusterDistance::Euclidean, &d_euc, ClusterLinkage::Median);
    let (man_avg_h, man_avg_c) = run_linkage(ClusterDistance::Manhattan, &d_man, ClusterLinkage::Upgma);
    let (cor_comp_h, cor_comp_c) = run_linkage(ClusterDistance::Pearson, &d_cor, ClusterLinkage::Complete);
    let (cos_sing_h, cos_sing_c) = run_linkage(ClusterDistance::Cosine, &d_cos, ClusterLinkage::Single);

    oracles.assert_case(
        "hclust_remaining_linkages_and_distances_scipy",
        &[
            ("pdist_cityblock", condensed(&d_man).into()),
            ("pdist_correlation", condensed(&d_cor).into()),
            ("pdist_cosine", condensed(&d_cos).into()),
            ("euc_wpgma_heights", euc_wpgma_h.into()),
            ("euc_wpgma_coph", euc_wpgma_c.into()),
            ("euc_centroid_heights", euc_cent_h.into()),
            ("euc_centroid_coph", euc_cent_c.into()),
            ("euc_median_heights", euc_med_h.into()),
            ("euc_median_coph", euc_med_c.into()),
            ("cityblock_average_heights", man_avg_h.into()),
            ("cityblock_average_coph", man_avg_c.into()),
            ("correlation_complete_heights", cor_comp_h.into()),
            ("correlation_complete_coph", cor_comp_c.into()),
            ("cosine_single_heights", cos_sing_h.into()),
            ("cosine_single_coph", cos_sing_c.into()),
        ],
    );
}

#[test]
fn gap_statistic_matches_r_cluster_clusgap() {
    let oracles = load_clustering_validity_oracles();
    let case = oracles.case("gap_statistic_cluster_clusgap").unwrap();
    let rows = case.input_f64_matrix(&oracles.file, "rows").unwrap();
    let k_max = usize::try_from(case.setting_value(&oracles.file, "k_max").unwrap().as_u64().unwrap()).unwrap();
    let b_refs = usize::try_from(case.setting_value(&oracles.file, "b_refs").unwrap().as_u64().unwrap()).unwrap();

    let (curve, optimal_k) = compute_gap_statistic(&rows, k_max, b_refs, KMeansAlgorithm::HartiganWong, 2026_0401).unwrap();
    assert_eq!(curve.len(), k_max);
    let log_w: Vec<f64> = curve.iter().map(|pt| pt.log_w).collect();
    let expected_log_w: Vec<f64> = curve.iter().map(|pt| pt.expected_log_w).collect();
    let gap: Vec<f64> = curve.iter().map(|pt| pt.gap).collect();

    oracles.assert_case(
        "gap_statistic_cluster_clusgap",
        &[("optimal_k", (optimal_k as i64).into()), ("log_w", log_w.into()), ("expected_log_w", expected_log_w.into()), ("gap", gap.into())],
    );
}

#[test]
fn validity_indices_exact_hartigan_kl_frey_match_closed_form_lattice() {
    use curvebook_stats_multivariate::multivariate::consensus_optimal_k;

    let oracles = load_clustering_validity_oracles();
    let case = oracles.case("validity_indices_exact_hartigan_kl_frey").unwrap();
    let rows = case.input_f64_matrix(&oracles.file, "rows").unwrap();

    let cons = consensus_optimal_k(&rows, 2, 3, ClusterDistance::Euclidean, KMeansAlgorithm::HartiganWong, 42).unwrap();
    let m2 = cons.metrics_by_k.iter().find(|m| m.k == 2).expect("k=2 metrics");
    let m3 = cons.metrics_by_k.iter().find(|m| m.k == 3).expect("k=3 metrics");

    oracles.assert_case(
        "validity_indices_exact_hartigan_kl_frey",
        &[
            ("hartigan_k2", m2.hartigan.expect("Hartigan k=2").into()),
            ("hartigan_k3", m3.hartigan.expect("Hartigan k=3").into()),
            ("kl_k2", m2.krzanowski_lai.expect("KL k=2").into()),
            ("kl_k3", m3.krzanowski_lai.expect("KL k=3").into()),
            ("frey_k2", m2.frey.expect("Frey k=2").into()),
            ("frey_k3", m3.frey.expect("Frey k=3").into()),
        ],
    );
}

#[test]
fn charrad_2014_iris_complete_matches_published_benchmarks() {
    let oracles =
        CaseFile::from_json_str("charrad_2014_iris_published.json", include_str!("../../../stats/tests/oracles/charrad_2014_iris_published.json"))
            .unwrap();
    let c = oracles.case("charrad_2014_sec4_2_iris_complete").unwrap();
    let f = &oracles.file;
    let pts = c.input_f64_matrix(f, "x").unwrap();
    let dist = pairwise_distance_matrix(&pts, ClusterDistance::Euclidean).unwrap();

    // Compute raw Euclidean WCSS for k = 1..=11 from the static cutree partitions.
    let mut parts: Vec<Vec<usize>> = Vec::with_capacity(11);
    let mut wcss_by_k: Vec<(usize, f64)> = Vec::with_capacity(11);
    let p = pts[0].len();
    for k in 1..=11 {
        let labels = c.input_usize_vec(f, &format!("k{k}")).unwrap();
        let mut sums = vec![vec![0.0_f64; p]; k];
        let mut counts = vec![0_usize; k];
        for (row, &cl) in pts.iter().zip(&labels) {
            counts[cl] += 1;
            for (s, &v) in sums[cl].iter_mut().zip(row) {
                *s += v;
            }
        }
        let mut w = 0.0_f64;
        for (row, &cl) in pts.iter().zip(&labels) {
            let cnt = counts[cl] as f64;
            for (j, &v) in row.iter().enumerate() {
                let d = v - sums[cl][j] / cnt;
                w += d * d;
            }
        }
        wcss_by_k.push((k, w));
        parts.push(labels);
    }

    // Evaluate validity indices for k = 2..=11 (k = 11 supplies Frey(10)'s neighbor distances).
    let mut idx_by_k = Vec::with_capacity(10);
    for k in 2..=11 {
        idx_by_k.push(compute_kmeans_validity_indices(&pts, &dist, &parts[k - 1], k, &wcss_by_k).unwrap());
    }

    let kl: Vec<f64> = idx_by_k[..9].iter().map(|v| v.krzanowski_lai.expect("KL")).collect();
    let frey: Vec<f64> = idx_by_k
        .windows(2)
        .map(|w| {
            let (cb, cw) = (w[0].mean_between_dist.unwrap(), w[0].mean_within_dist.unwrap());
            let (nb, nw) = (w[1].mean_between_dist.unwrap(), w[1].mean_within_dist.unwrap());
            (nb - cb) / (nw - cw)
        })
        .collect();
    let trace_w: Vec<f64> = idx_by_k[..9].iter().map(|v| v.trace_w.expect("TraceW")).collect();
    let ch: Vec<f64> = idx_by_k[..9].iter().map(|v| v.calinski_harabasz.expect("CH")).collect();
    let bh: Vec<f64> = idx_by_k[..9].iter().map(|v| v.ball_hall.expect("Ball-Hall")).collect();
    let marriot: Vec<f64> = idx_by_k[..9].iter().map(|v| v.marriot.expect("Marriot")).collect();
    let dunn: Vec<f64> = idx_by_k[..9].iter().map(|v| v.dunn.expect("Dunn")).collect();
    let sil_k2_to_k8: Vec<f64> = idx_by_k[..7].iter().map(|v| v.silhouette.expect("Silhouette")).collect();

    oracles.assert_case(
        "charrad_2014_sec4_2_iris_complete",
        &[
            ("kl", kl.into()),
            ("frey", frey.into()),
            ("trace_w", trace_w.into()),
            ("calinski_harabasz", ch.into()),
            ("ball_hall", bh.into()),
            ("marriot", marriot.into()),
            ("dunn", dunn.into()),
            ("silhouette_k2_to_k8", sil_k2_to_k8.into()),
        ],
    );

    // Confirm Rousseeuw (1987) / cluster::silhouette singleton convention s(i)=0 at k=9,10
    // differs from NbClust 2.0.3's singleton s(i)=1 printed values (0.3258, 0.3095) by exact -1/150.
    let sil_k9 = idx_by_k[7].silhouette.expect("Silhouette k=9");
    let sil_k10 = idx_by_k[8].silhouette.expect("Silhouette k=10");
    assert_approx_eq(sil_k9 + 1.0 / 150.0, 0.3258, 1e-4, 0.0, "k=9 singleton +1/150 NbClust offset");
    assert_approx_eq(sil_k10 + 1.0 / 150.0, 0.3095, 1e-4, 0.0, "k=10 singleton +1/150 NbClust offset");
}
