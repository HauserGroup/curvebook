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
    // HV-112: Six distinct rows lying on two proportional rays collapse to 2 equivalence classes
    // under Cosine/Pearson; consensus_optimal_k must clamp eff_max/eval_max instead of failing.
    let rows = vec![vec![1.0, 2.0, 3.0], vec![2.0, 4.0, 6.0], vec![3.0, 6.0, 9.0], vec![3.0, 2.0, 1.0], vec![6.0, 4.0, 2.0], vec![9.0, 6.0, 3.0]];
    for distance in [ClusterDistance::Cosine, ClusterDistance::Pearson] {
        let (res, fits) = consensus_optimal_k_with_fits(&rows, 2, 5, distance, KMeansAlgorithm::Lloyd, 7)
            .unwrap_or_else(|e| panic!("HV-112 {distance:?} proportional rows failed: {e:?}"));
        assert_eq!(res.k_max, 2);
        assert_eq!(res.optimal_k, 2);
        assert_eq!(fits.len(), 1);
    }
}
