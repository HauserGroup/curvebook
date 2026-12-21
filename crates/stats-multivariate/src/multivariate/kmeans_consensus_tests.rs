use super::*;

#[test]
fn gap_statistic_rejects_excessive_b_refs_before_allocating() {
    let rows = vec![vec![0.0, 0.0], vec![0.1, 0.2], vec![5.0, 5.1], vec![5.2, 4.9]];
    let err = compute_gap_statistic(&rows, 2, MAX_GAP_REFS + 1, KMeansAlgorithm::Lloyd, 7).expect_err("b_refs > MAX_GAP_REFS must be rejected");
    assert!(matches!(err, StatsError::InvalidParameter { name: "gap_b_refs", .. }));
}

#[test]
fn consensus_hartigan_uses_raw_space_wcss_for_non_euclidean_distances() {
    // Large-magnitude 4D rows with distinct profiles so Cosine, Pearson, and Manhattan all
    // have >= 5 distinct directions while unit-sphere centroids diverge sharply from raw space.
    let rows = vec![
        vec![100.0, 1.0, 10.0, 2.0],
        vec![102.0, 2.5, 11.0, 1.5],
        vec![98.0, 0.5, 9.0, 3.0],
        vec![101.0, 1.8, 12.0, 2.2],
        vec![1.0, 100.0, 2.0, 10.0],
        vec![2.5, 102.0, 1.5, 11.0],
        vec![0.5, 98.0, 3.0, 9.0],
        vec![1.8, 101.0, 2.2, 12.0],
        vec![10.0, 2.0, 100.0, 1.0],
        vec![11.0, 1.5, 102.0, 2.5],
        vec![9.0, 3.0, 98.0, 0.5],
        vec![12.0, 2.2, 101.0, 1.8],
    ];
    for distance in [ClusterDistance::Cosine, ClusterDistance::Pearson, ClusterDistance::Manhattan] {
        let (res, fits) = consensus_optimal_k_with_fits(&rows, 2, 4, distance, KMeansAlgorithm::Lloyd, 42)
            .unwrap_or_else(|e| panic!("consensus failed for {distance:?}: {e:?}"));
        let m2 = res.metrics_by_k.iter().find(|m| m.k == 2).expect("k=2 metrics");
        let m3 = res.metrics_by_k.iter().find(|m| m.k == 3).expect("k=3 metrics");
        let w2 = m2.trace_w.expect("trace_w k=2");
        let w3 = m3.trace_w.expect("trace_w k=3");
        let expected_hartigan_2 = (w2 / w3 - 1.0) * ((rows.len() - 2 - 1) as f64);
        let got_hartigan_2 = m2.hartigan.expect("hartigan k=2");
        assert!(
            (got_hartigan_2 - expected_hartigan_2).abs() <= 1e-9 * expected_hartigan_2.abs().max(1.0),
            "distance={distance:?}: got Hartigan={got_hartigan_2}, expected={expected_hartigan_2}"
        );
        assert!(fits.iter().all(|f| f.mean_silhouette.is_finite()));
    }
}

#[test]
fn consensus_optimal_k_with_fits_cancellable_honors_cancel_flag() {
    let rows = vec![vec![0.0, 0.0], vec![0.1, 0.2], vec![0.2, -0.1], vec![5.0, 5.1], vec![5.2, 4.9], vec![4.9, 5.2]];
    let flag = AtomicBool::new(true);
    let err = consensus_optimal_k_with_fits_cancellable(&rows, 2, 3, ClusterDistance::Euclidean, KMeansAlgorithm::HartiganWong, 7, Some(&flag))
        .expect_err("pre-set cancel flag must abort consensus optimal-k sweep");
    assert!(matches!(err, CancellableStatsError::Cancelled));
}

#[test]
fn run_macqueen_recovers_separated_two_cluster_partition_and_centroids() {
    let rows =
        vec![vec![-0.5, 0.0], vec![0.5, 0.0], vec![0.0, -0.5], vec![0.0, 0.5], vec![9.5, 10.0], vec![10.5, 10.0], vec![10.0, 9.5], vec![10.0, 10.5]];
    let init_centers = vec![vec![1.0, 1.0], vec![9.0, 9.0]];
    let (assignments, centroids) = run_macqueen(&rows, &init_centers, 50);

    assert_eq!(assignments.len(), 8);
    assert_eq!(centroids.len(), 2);

    let c_low = assignments[0];
    let c_high = assignments[4];
    assert_ne!(c_low, c_high, "separated clusters must receive distinct labels");
    assert!(assignments[..4].iter().all(|&c| c == c_low));
    assert!(assignments[4..].iter().all(|&c| c == c_high));

    assert!((centroids[c_low][0] - 0.0).abs() < 1e-12 && (centroids[c_low][1] - 0.0).abs() < 1e-12);
    assert!((centroids[c_high][0] - 10.0).abs() < 1e-12 && (centroids[c_high][1] - 10.0).abs() < 1e-12);
}

#[test]
fn consensus_optimal_k_clamps_to_distance_equivalence_classes_for_collinear_rows() {
    // Six distinct rows lying on two proportional rays collapse to 2 equivalence classes
    // under Cosine/Pearson; consensus_optimal_k must clamp eff_max/eval_max instead of failing.
    let rows = vec![vec![1.0, 2.0, 3.0], vec![2.0, 4.0, 6.0], vec![3.0, 6.0, 9.0], vec![3.0, 2.0, 1.0], vec![6.0, 4.0, 2.0], vec![9.0, 6.0, 3.0]];
    for distance in [ClusterDistance::Cosine, ClusterDistance::Pearson] {
        let (res, fits) = consensus_optimal_k_with_fits(&rows, 2, 5, distance, KMeansAlgorithm::Lloyd, 7)
            .unwrap_or_else(|e| panic!("{distance:?} proportional rows failed: {e:?}"));
        assert_eq!(res.k_max, 2);
        assert_eq!(res.optimal_k, 2);
        assert_eq!(fits.len(), 1);
    }
}

#[test]
fn validity_indices_ignore_shifted_ulp_dust_and_preserve_tiny_signal() {
    let build_dist = |rows: &[Vec<f64>]| -> Vec<Vec<f64>> {
        let n = rows.len();
        let mut mat = vec![vec![0.0_f64; n]; n];
        for i in 0..n {
            for j in 0..n {
                let d2: f64 = rows[i].iter().zip(&rows[j]).map(|(a, b)| (a - b) * (a - b)).sum();
                mat[i][j] = d2.sqrt();
            }
        }
        mat
    };

    // Shifted near-constant data (`1e8 +/- 1e-8`): ULP dust must yield `None` rather than garbage ratios.
    let shifted = vec![
        vec![1e8, 1e8],
        vec![1e8 + 1e-8, 1e8],
        vec![1e8 - 1e-8, 1e8 + 1e-8],
        vec![1e8, 1e8 - 1e-8],
        vec![1e8 + 1e-8, 1e8 + 1e-8],
        vec![1e8 - 1e-8, 1e8 - 1e-8],
    ];
    let dist_shifted = build_dist(&shifted);
    let assignments = vec![0, 0, 0, 1, 1, 1];
    let wcss_shifted = vec![(1, 6e-16), (2, 4e-16), (3, 2e-16)];
    let idx_shifted = compute_kmeans_validity_indices(&shifted, &dist_shifted, &assignments, 2, &wcss_shifted).expect("shifted validity");
    assert_eq!(idx_shifted.dunn, None);
    assert_eq!(idx_shifted.mcclain, None);
    assert_eq!(idx_shifted.ptbiserial, None);
    assert_eq!(idx_shifted.calinski_harabasz, None);
    assert_eq!(idx_shifted.hartigan, None);

    // Genuine tiny signal (`1e-120` scale so squared WCSS stays normal `f64`): indices remain finite and well-formed.
    let tiny = vec![vec![0.0, 0.0], vec![1e-120, 0.0], vec![0.0, 1e-120], vec![10e-120, 10e-120], vec![11e-120, 10e-120], vec![10e-120, 11e-120]];
    let dist_tiny = build_dist(&tiny);
    let wcss_tiny = vec![(1, 3.0e-238), (2, 2.67e-240), (3, 1.5e-240)];
    let idx_tiny = compute_kmeans_validity_indices(&tiny, &dist_tiny, &assignments, 2, &wcss_tiny).expect("tiny validity");
    assert!(idx_tiny.dunn.is_some_and(f64::is_finite));
    assert!(idx_tiny.mcclain.is_some_and(f64::is_finite));
    assert!(idx_tiny.ptbiserial.is_some_and(f64::is_finite));
    assert!(idx_tiny.calinski_harabasz.is_some_and(f64::is_finite));
    assert!(idx_tiny.hartigan.is_some_and(f64::is_finite));
}

#[test]
fn cosine_and_pearson_validity_indices_survive_large_coordinate_magnitudes() {
    // Two directional clusters at 1e12 coordinate magnitude (e.g., raw mass-spec intensities).
    let rows = vec![
        vec![1.00e12, 0.05e12, 0.10e12],
        vec![1.04e12, 0.07e12, 0.09e12],
        vec![0.97e12, 0.04e12, 0.11e12],
        vec![1.02e12, 0.06e12, 0.08e12],
        vec![0.05e12, 1.00e12, 0.10e12],
        vec![0.07e12, 1.03e12, 0.09e12],
        vec![0.04e12, 0.98e12, 0.11e12],
        vec![0.06e12, 1.01e12, 0.08e12],
    ];
    let assignments = vec![0, 0, 0, 0, 1, 1, 1, 1];
    for distance in [ClusterDistance::Cosine, ClusterDistance::Pearson] {
        let dist_mat = super::pairwise_distance_matrix(&rows, distance).expect("distance matrix");
        let idx = super::compute_kmeans_validity_indices_with_distance(&rows, &dist_mat, &assignments, 2, &[], distance)
            .unwrap_or_else(|e| panic!("{distance:?} validity failed: {e:?}"));
        assert!(idx.dunn.is_some_and(f64::is_finite), "{distance:?} Dunn must stay finite at 1e12 coordinate scale");
        assert!(idx.mcclain.is_some_and(f64::is_finite), "{distance:?} McClain must stay finite at 1e12 coordinate scale");
        assert!(idx.ptbiserial.is_some_and(f64::is_finite), "{distance:?} point-biserial must stay finite at 1e12 coordinate scale");

        let (consensus, _) = consensus_optimal_k_with_fits(&rows, 2, 4, distance, KMeansAlgorithm::Lloyd, 7)
            .unwrap_or_else(|e| panic!("{distance:?} consensus failed: {e:?}"));
        for index_name in ["Dunn", "McClain", "Ptbiserial"] {
            let vote = consensus
                .index_votes
                .iter()
                .find(|v| v.index_name == index_name)
                .unwrap_or_else(|| panic!("missing {index_name} vote for {distance:?}"));
            assert!(vote.voted_k.is_some(), "{distance:?} {index_name} must participate in consensus-k vote instead of being skipped: {vote:?}");
        }
    }

    // Degenerate collinear rows at 1e12 scale: cosine ULP dust (~1e-16) must still yield None.
    let collinear = vec![
        vec![1.0e12, 2.0e12, 3.0e12],
        vec![1.5e12, 3.0e12, 4.5e12],
        vec![2.0e12, 4.0e12, 6.0e12],
        vec![2.5e12, 5.0e12, 7.5e12],
        vec![3.0e12, 6.0e12, 9.0e12],
        vec![3.5e12, 7.0e12, 10.5e12],
    ];
    let dist_collinear = super::pairwise_distance_matrix(&collinear, ClusterDistance::Cosine).expect("collinear cosine dist");
    let idx_collinear =
        super::compute_kmeans_validity_indices_with_distance(&collinear, &dist_collinear, &[0, 0, 0, 1, 1, 1], 2, &[], ClusterDistance::Cosine)
            .expect("collinear validity");
    assert_eq!(idx_collinear.dunn, None);
    assert_eq!(idx_collinear.mcclain, None);
    assert_eq!(idx_collinear.ptbiserial, None);
}
