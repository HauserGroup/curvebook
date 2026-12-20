use super::*;

#[test]
fn pick_unassigned_furthest_point_selects_furthest_non_singleton_donor() {
    let rows = vec![vec![0.0, 0.0], vec![1.0, 0.0], vec![10.0, 0.0], vec![50.0, 0.0]];
    // Cluster 0 has 3 points (0, 1, 2); cluster 1 is a singleton (3) and must not be raided.
    let assignments = [0, 0, 0, 1];
    let counts = [3, 1];
    let centroids = vec![vec![0.0, 0.0], vec![0.0, 0.0]];

    let donor = pick_unassigned_furthest_point(&rows, &assignments, &counts, &centroids, ClusterDistance::Euclidean);
    assert_eq!(donor, Some(2));

    // When every cluster has <= 1 member, no donor can be taken.
    let all_singletons = [1, 1];
    let single_rows = vec![vec![0.0, 0.0], vec![10.0, 0.0]];
    let single_assign = [0, 1];
    assert_eq!(pick_unassigned_furthest_point(&single_rows, &single_assign, &all_singletons, &centroids, ClusterDistance::Euclidean), None);
}

#[test]
fn recompute_cluster_centroid_matches_mean_median_and_empty_cluster_zero() {
    let rows = vec![vec![2.0, 4.0], vec![6.0, 10.0], vec![100.0, 30.0]];
    let assignments = [0, 0, 1];

    let euclid = recompute_cluster_centroid(&rows, &assignments, 0, 2, ClusterDistance::Euclidean);
    assert_eq!(euclid.len(), 2);
    assert!((euclid[0] - 4.0).abs() < 1e-12);
    assert!((euclid[1] - 7.0).abs() < 1e-12);

    // Manhattan uses coordinate-wise median.
    let manhattan_rows = vec![vec![1.0, 10.0], vec![2.0, 20.0], vec![100.0, 30.0]];
    let all_zero = [0, 0, 0];
    let manhattan = recompute_cluster_centroid(&manhattan_rows, &all_zero, 0, 2, ClusterDistance::Manhattan);
    assert_eq!(manhattan.len(), 2);
    assert!((manhattan[0] - 2.0).abs() < 1e-12);
    assert!((manhattan[1] - 20.0).abs() < 1e-12);

    // Empty cluster returns a zero vector of dimension d.
    let empty = recompute_cluster_centroid(&rows, &assignments, 2, 3, ClusterDistance::Euclidean);
    assert_eq!(empty, vec![0.0, 0.0, 0.0]);
}

#[test]
fn repair_empty_clusters_repairs_empty_and_returns_false_when_populated() {
    let rows = vec![vec![0.0, 0.0], vec![1.0, 0.0], vec![10.0, 0.0]];
    let mut assignments = vec![0, 0, 0];
    let mut centroids = vec![vec![11.0 / 3.0, 0.0], vec![99.0, 99.0]];

    let repaired = repair_empty_clusters(&rows, &mut assignments, &mut centroids, ClusterDistance::Euclidean);
    assert!(repaired, "empty cluster 1 must be repaired");
    assert_eq!(assignments[2], 1, "furthest point (index 2) must seed the empty cluster");
    assert!((centroids[1][0] - 10.0).abs() < 1e-12 && centroids[1][1].abs() < 1e-12);
    assert!((centroids[0][0] - 0.5).abs() < 1e-12 && centroids[0][1].abs() < 1e-12);

    // Now all clusters are populated: repair must be a no-op returning false.
    let before = assignments.clone();
    assert!(!repair_empty_clusters(&rows, &mut assignments, &mut centroids, ClusterDistance::Euclidean));
    assert_eq!(assignments, before);
}

#[test]
fn pairwise_distance_value_computes_exact_metrics_and_rejects_invalid_inputs() {
    let d_euclid = pairwise_distance_value(&[0.0, 0.0], &[3.0, 4.0], ClusterDistance::Euclidean).expect("3-4-5 euclidean");
    assert!((d_euclid - 5.0).abs() < 1e-12);

    let d_manhattan = pairwise_distance_value(&[1.0, -2.0], &[4.0, 3.0], ClusterDistance::Manhattan).expect("manhattan");
    assert!((d_manhattan - 8.0).abs() < 1e-12);

    let d_zero = pairwise_distance_value(&[2.5, -1.5], &[2.5, -1.5], ClusterDistance::Euclidean).expect("zero self-distance");
    assert!(d_zero.abs() < 1e-15);

    assert!(matches!(
        pairwise_distance_value(&[1.0, 2.0], &[1.0], ClusterDistance::Euclidean),
        Err(StatsError::DimensionMismatch { expected: 2, actual: 1 })
    ));
    assert!(matches!(pairwise_distance_value(&[], &[], ClusterDistance::Euclidean), Err(StatsError::EmptyInput)));
    assert!(pairwise_distance_value(&[f64::NAN, 1.0], &[0.0, 1.0], ClusterDistance::Euclidean).is_err());
    assert!(pairwise_distance_value(&[0.0, 1.0], &[f64::INFINITY, 1.0], ClusterDistance::Euclidean).is_err());
}

#[test]
fn compute_mean_silhouette_matches_closed_form_rousseeuw_formula() {
    // Cluster 0: {0.0, 2.0}, Cluster 1: {10.0, 12.0}.
    // For x = 0: a = 2, b = (10 + 12)/2 = 11 => s = 9/11.
    // For x = 2: a = 2, b = (8 + 10)/2 = 9  => s = 7/9.
    // By symmetry, cluster 1 has s = 7/9 and 9/11 => exact mean = (9/11 + 7/9)/2 = 79/99.
    let rows = vec![vec![0.0], vec![2.0], vec![10.0], vec![12.0]];
    let assignments = [0, 0, 1, 1];
    let got = compute_mean_silhouette(&rows, &assignments, 2).expect("valid silhouette");
    let expected = 79.0 / 99.0;
    assert!((got - expected).abs() < 1e-12, "got {got}, expected {expected}");

    // Degenerate k = 1 returns 0.0; non-finite input returns an error.
    let single_k = compute_mean_silhouette(&rows, &[0, 0, 0, 0], 1).expect("k=1 silhouette");
    assert!(single_k.abs() < 1e-15);
    let bad_rows = vec![vec![f64::NAN], vec![1.0], vec![2.0], vec![3.0]];
    assert!(compute_mean_silhouette(&bad_rows, &assignments, 2).is_err());
}

#[test]
fn silhouette_ragged_dist_mat_dendrogram_bounds_and_in_place_median_regressions() {
    // 1. HV-226: Ragged dist_mat returns 0.0 without out-of-bounds panic.
    let ragged = vec![vec![0.0, 1.0, 2.0, 3.0], vec![1.0, 0.0], vec![2.0, 1.0, 0.0, 1.0], vec![3.0, 2.0, 1.0, 0.0]];
    assert_eq!(compute_mean_silhouette_from_dist(&ragged, &[0, 0, 1, 1], 2), 0.0);

    // 2. HV-227: isize::MIN and out-of-range negative leaf IDs (-4 for n = 3) are rejected cleanly without overflow or aliasing.
    let bad_min = vec![
        DendrogramMerge { left: isize::MIN, right: -1, distance: 1.0, cluster_size: 2 },
        DendrogramMerge { left: 0, right: -2, distance: 2.0, cluster_size: 3 },
    ];
    assert!(matches!(cophenetic_distance_matrix(3, &bad_min), Err(StatsError::InvalidParameter { .. })));
    assert!(matches!(cut_dendrogram(3, &bad_min, 2), Err(StatsError::InvalidParameter { .. })));
    assert!(matches!(cut_dendrogram_at_height(3, &bad_min, 1.5), Err(StatsError::InvalidParameter { .. })));

    let bad_alias = vec![
        DendrogramMerge { left: -1, right: -2, distance: 1.0, cluster_size: 2 },
        DendrogramMerge { left: -4, right: -3, distance: 2.0, cluster_size: 3 },
    ];
    assert!(matches!(cophenetic_distance_matrix(3, &bad_alias), Err(StatsError::InvalidParameter { .. })));
    assert!(matches!(cut_dendrogram(3, &bad_alias, 1), Err(StatsError::InvalidParameter { .. })));
    assert!(matches!(cut_dendrogram_at_height(3, &bad_alias, 3.0), Err(StatsError::InvalidParameter { .. })));

    // 3. HV-259: In-place O(m) median matches exact odd/even medians without overflow near f64::MAX.
    let mut odd = vec![9.0, 1.0, 5.0, 3.0, 7.0];
    assert!((median_in_place(&mut odd) - 5.0).abs() < 1e-15);
    let mut even = vec![10.0, 2.0, 8.0, 4.0];
    assert!((median_in_place(&mut even) - 6.0).abs() < 1e-15);
    let mut huge = vec![1e308, 1.2e308];
    let med_huge = median_in_place(&mut huge);
    assert!(med_huge.is_finite() && (med_huge - 1.1e308).abs() <= 1e294);
    let mut opp_extreme = vec![-1e308, 1e308];
    assert_eq!(median_in_place(&mut opp_extreme), 0.0);
}
