use super::*;

#[test]
fn degenerate_inputs_return_typed_errors() {
    let spec = BootstrapCiSpec::default();
    // n < 2
    assert!(matches!(
        bootstrap_ci_one_sample(&[5.0], ConfidenceLevel::DEFAULT_95, spec, sample_mean_stat),
        Err(StatsError::InsufficientSampleSize { required: 2, actual: 1, .. })
    ));
    // Out-of-budget resamples (too low and too high)
    assert!(matches!(
        bootstrap_ci_one_sample(&[1.0, 2.0, 3.0], ConfidenceLevel::DEFAULT_95, BootstrapCiSpec { resamples: 10, ..spec }, sample_mean_stat,),
        Err(StatsError::InvalidParameter { name: "bootstrap_resamples", .. })
    ));
    assert!(matches!(
        bootstrap_ci_one_sample(&[1.0, 2.0, 3.0], ConfidenceLevel::DEFAULT_95, BootstrapCiSpec { resamples: 100_000, ..spec }, sample_mean_stat,),
        Err(StatsError::InvalidParameter { name: "bootstrap_resamples", .. })
    ));
    // Constant data -> BCa z0 undefined -> typed ZeroVariance error, never infinite limits
    assert!(matches!(
        bootstrap_ci_one_sample(&[4.0, 4.0, 4.0, 4.0, 4.0], ConfidenceLevel::DEFAULT_95, spec, sample_mean_stat),
        Err(StatsError::ZeroVariance { .. })
    ));
    // Non-finite resample statistic
    assert!(matches!(
        bootstrap_ci_one_sample(&[1.0, 2.0, 3.0, 4.0], ConfidenceLevel::DEFAULT_95, spec, |_| Ok(f64::NAN)),
        Err(StatsError::InvalidParameter { name: "bootstrap_estimate", .. })
    ));
    // Non-finite input
    assert!(matches!(
        bootstrap_ci_one_sample(&[1.0, f64::INFINITY, 3.0], ConfidenceLevel::DEFAULT_95, spec, sample_mean_stat),
        Err(StatsError::Math(curvebook_math::MathError::DomainError { .. }))
    ));
}

#[test]
fn exact_reproducibility_for_same_seed() {
    let data = [1.2, 1.5, 2.1, 2.8, 3.4, 5.0, 7.2, 12.5, 18.0, 31.4];
    let spec = BootstrapCiSpec { method: BootstrapCiMethod::Bca, resamples: 1_000, seed: 2026 };
    let r1 = bootstrap_ci_one_sample(&data, ConfidenceLevel::DEFAULT_95, spec, sample_mean_stat).unwrap();
    let r2 = bootstrap_ci_one_sample(&data, ConfidenceLevel::DEFAULT_95, spec, sample_mean_stat).unwrap();
    assert_eq!(r1.lower.to_bits(), r2.lower.to_bits());
    assert_eq!(r1.upper.to_bits(), r2.upper.to_bits());
    assert_eq!(r1.seed, 2026);
    assert_eq!(r1.resamples, 1_000);
}

#[test]
fn small_sample_hedges_g_and_gz_drop_degenerate_resamples_and_handle_n2() {
    let spec = BootstrapCiSpec { method: BootstrapCiMethod::Bca, resamples: 2_000, seed: 42 };
    // Paired n = 5 distinct differences: ~96% chance of >= 1 constant resample across B=2000.
    let pa = [10.0, 12.0, 15.0, 11.0, 14.0];
    let pb = [8.5, 9.2, 11.0, 10.1, 10.5];
    let paired = bootstrap_two_group_paired(&pa, &pb, ConfidenceLevel::DEFAULT_95, spec).unwrap();
    let gz = paired.hedges_g.expect("paired Hedges' gz should drop occasional zero-variance resamples");
    assert!(gz.lower < gz.upper && gz.estimate.is_finite());

    // Unpaired n = 3 per group: both-constant resamples occur regularly across B=2000.
    let ua = [10.0, 11.5, 13.0];
    let ub = [7.0, 8.2, 9.5];
    let unpaired = bootstrap_two_group_unpaired(&ua, &ub, ConfidenceLevel::DEFAULT_95, spec).unwrap();
    let g = unpaired.hedges_g.expect("unpaired n=3 Hedges' g should succeed by dropping constant resamples");
    assert!(g.lower < g.upper && g.dropped_resamples > 0);

    // Unpaired n = 2 per group with BCa: leave-one-out has group size 1, handled cleanly.
    let ua2 = [10.0, 12.0];
    let ub2 = [6.0, 8.5];
    let unpaired_n2 = bootstrap_two_group_unpaired(&ua2, &ub2, ConfidenceLevel::DEFAULT_95, spec).unwrap();
    assert!(unpaired_n2.mean_difference.is_ok());
    assert!(unpaired_n2.hedges_g.is_ok(), "unpaired n=2 Hedges' g BCa should succeed: {:?}", unpaired_n2.hedges_g);

    // Paired n = 2: Hedges' J(df = 1) is mathematically undefined (requires n >= 3),
    // while mean_difference still succeeds cleanly; paired n = 3 (df_loo = 1) falls back to a = 0.0 (BC) and succeeds.
    let pa2 = [10.0, 14.0];
    let pb2 = [7.0, 9.0];
    let paired_n2 = bootstrap_two_group_paired(&pa2, &pb2, ConfidenceLevel::DEFAULT_95, spec).unwrap();
    assert!(paired_n2.mean_difference.is_ok());
    assert!(paired_n2.hedges_g.is_err());

    let pa3 = [10.0, 12.5, 15.0];
    let pb3 = [7.0, 8.8, 10.2];
    let paired_n3 = bootstrap_two_group_paired(&pa3, &pb3, ConfidenceLevel::DEFAULT_95, spec).unwrap();
    assert!(paired_n3.hedges_g.is_ok(), "paired n=3 Hedges' gz BCa should succeed: {:?}", paired_n3.hedges_g);
}

#[test]
fn fast_closed_form_jackknifes_match_generic_leave_one_out() {
    let a = [1.2, 1.5, 2.1, 2.8, 3.4, 5.0, 7.2, 12.5, 18.0, 31.4];
    let b = [0.8, 1.9, 2.5, 3.1, 4.4, 6.2, 8.0, 10.5, 15.0];
    let spec = BootstrapCiSpec { method: BootstrapCiMethod::Bca, resamples: 600, seed: 123 };

    // One-sample median fast path vs generic path.
    let fast_med = bootstrap_one_sample_median(&a, ConfidenceLevel::DEFAULT_95, spec).unwrap();
    let gen_med = bootstrap_ci_one_sample(&a, ConfidenceLevel::DEFAULT_95, spec, sample_median_stat).unwrap();
    assert!((fast_med.lower - gen_med.lower).abs() < 1e-12);
    assert!((fast_med.upper - gen_med.upper).abs() < 1e-12);
    assert!((fast_med.acceleration_a.unwrap() - gen_med.acceleration_a.unwrap()).abs() < 1e-12);

    // Unpaired two-group fast paths vs generic paths.
    let summary = bootstrap_two_group_unpaired(&a, &b, ConfidenceLevel::DEFAULT_95, spec).unwrap();
    let gen_mean = bootstrap_ci_two_sample(&a, &b, ConfidenceLevel::DEFAULT_95, spec, two_group_mean_diff_stat).unwrap();
    let fast_mean = summary.mean_difference.unwrap();
    assert!((fast_mean.lower - gen_mean.lower).abs() < 1e-12);
    assert!((fast_mean.upper - gen_mean.upper).abs() < 1e-12);
    assert!((fast_mean.acceleration_a.unwrap() - gen_mean.acceleration_a.unwrap()).abs() < 1e-12);

    let gen_g =
        bootstrap_ci_two_sample(&a, &b, ConfidenceLevel::DEFAULT_95, BootstrapCiSpec { seed: spec.seed + 2, ..spec }, two_group_hedges_g_stat)
            .unwrap();
    let fast_g = summary.hedges_g.unwrap();
    assert!((fast_g.lower - gen_g.lower).abs() < 1e-12);
    assert!((fast_g.upper - gen_g.upper).abs() < 1e-12);
    assert!((fast_g.acceleration_a.unwrap() - gen_g.acceleration_a.unwrap()).abs() < 1e-11);

    let gen_cd =
        bootstrap_ci_two_sample(&a, &b, ConfidenceLevel::DEFAULT_95, BootstrapCiSpec { seed: spec.seed + 3, ..spec }, two_group_cliffs_delta_stat)
            .unwrap();
    let fast_cd = summary.cliffs_delta.unwrap().unwrap();
    assert!((fast_cd.lower - gen_cd.lower).abs() < 1e-12);
    assert!((fast_cd.upper - gen_cd.upper).abs() < 1e-12);
    assert!((fast_cd.acceleration_a.unwrap() - gen_cd.acceleration_a.unwrap()).abs() < 1e-12);
}

#[test]
fn bootstrap_enforces_sample_size_budget_and_exact_seed_limit() {
    let spec = BootstrapCiSpec::default();
    // Exceeds MAX_BOOTSTRAP_SAMPLE_SIZE -> immediate typed error.
    let huge = vec![1.0_f64; MAX_BOOTSTRAP_SAMPLE_SIZE + 1];
    assert!(matches!(
        bootstrap_one_sample_median(&huge, ConfidenceLevel::DEFAULT_95, spec),
        Err(StatsError::InvalidParameter { name: "bootstrap_sample_size", .. })
    ));
    // Generic BCa jackknife rejects > MAX_BCA_GENERIC_JACKKNIFE_SIZE.
    let med_large: Vec<f64> = (0..(MAX_BCA_GENERIC_JACKKNIFE_SIZE + 10)).map(|i| i as f64).collect();
    assert!(matches!(
        bootstrap_ci_one_sample(&med_large, ConfidenceLevel::DEFAULT_95, spec, sample_median_stat),
        Err(StatsError::InvalidParameter { name: "bca_jackknife_sample_size", .. })
    ));
    // Fast O(n log n) median bootstrap handles n > MAX_BCA_GENERIC_JACKKNIFE_SIZE quickly.
    let fast_large = bootstrap_one_sample_median(
        &med_large,
        ConfidenceLevel::DEFAULT_95,
        BootstrapCiSpec { method: BootstrapCiMethod::Bca, resamples: 250, seed: 42 },
    )
    .unwrap();
    assert!(fast_large.lower < fast_large.upper);

    // Seed > 2^53 - 1 rejected; seed == 2^53 - 1 accepted and exact in f64.
    assert!(matches!(
        validate_bootstrap_spec(BootstrapCiSpec { seed: BootstrapCiSpec::MAX_SEED + 1, ..spec }),
        Err(StatsError::InvalidParameter { name: "bootstrap_seed", .. })
    ));
    let max_seed_spec = BootstrapCiSpec { seed: BootstrapCiSpec::MAX_SEED, resamples: 200, ..spec };
    let res = bootstrap_one_sample_median(&[1.0, 2.0, 3.0, 4.0, 5.0, 7.0], ConfidenceLevel::DEFAULT_95, max_seed_spec).unwrap();
    assert_eq!((res.seed as f64) as u64, BootstrapCiSpec::MAX_SEED);
}

#[test]
fn jackknife_hedges_g_guards_cancellation_noise_on_constant_leave_one_out() {
    // Removing the single differing observation `1.3` leaves three identical `1.0` values;
    // naive `css - (n/(n-1)) * (x - mean)^2` yields ~1e-17 cancellation noise instead of 0,
    // producing a ~1e9 phantom Hedges' g replicate that saturates acceleration_a to ~0.577.
    let diffs = [1.0, 1.0, 1.0, 1.3];
    let a_paired_direct = jackknife_paired_hedges_gz_accel(&diffs).unwrap();
    assert!(a_paired_direct.abs() < 1e-12, "degenerate LOO replicate must be skipped in paired jackknife, got a={a_paired_direct}");

    let unpaired_a = [1.0, 1.0, 1.0, 1.3];
    let unpaired_b = [5.0, 5.0, 5.0, 5.0];
    let a_unpaired_direct = jackknife_two_group_hedges_g_accel(&unpaired_a, &unpaired_b).unwrap();
    assert!(a_unpaired_direct.abs() < 1e-12, "degenerate LOO replicate must be skipped in unpaired jackknife, got a={a_unpaired_direct}");

    let spec = BootstrapCiSpec { method: BootstrapCiMethod::Bca, resamples: 400, seed: 77 };
    let paired = bootstrap_two_group_paired(&[0.0, 0.0, 0.0, 0.0], &diffs, ConfidenceLevel::DEFAULT_95, spec).unwrap();
    let paired_g = paired.hedges_g.expect("paired Hedges' gz BCa should succeed");
    let a_paired = paired_g.acceleration_a.unwrap();
    assert!(a_paired.abs() < 1e-12, "cancellation phantom saturated paired acceleration_a: {a_paired}");
}

#[test]
fn multi_quantile_harrell_davis_bootstrap_is_bit_identical_to_single_calls() {
    let values = [1.4, 2.1, 2.1, 3.8, 5.2, 7.9, 8.4, 11.3, 14.0, 19.6, 22.5, 31.2];
    let sorted = sorted_finite(&values);
    let ps = [0.5, 0.25, 0.75];
    for method in [BootstrapCiMethod::Percentile, BootstrapCiMethod::Bca] {
        let spec = BootstrapCiSpec { method, resamples: 250, seed: 1245 };
        let multi = bootstrap_one_sample_harrell_davis_quantiles_sorted(&values, &sorted, &ps, ConfidenceLevel::DEFAULT_95, spec).unwrap();
        assert_eq!(multi.len(), ps.len());
        for (&p, res) in ps.iter().zip(multi) {
            let single = bootstrap_one_sample_harrell_davis_quantile(&values, p, ConfidenceLevel::DEFAULT_95, spec).unwrap();
            let batch = res.unwrap();
            assert_eq!(batch.estimate.to_bits(), single.estimate.to_bits());
            assert_eq!(batch.lower.to_bits(), single.lower.to_bits());
            assert_eq!(batch.upper.to_bits(), single.upper.to_bits());
            assert_eq!(batch.bootstrap_se.to_bits(), single.bootstrap_se.to_bits());
        }
    }
}

#[test]
fn min_valid_bootstrap_replicates_enforces_floor_fraction_and_cap() {
    assert_eq!(min_valid_bootstrap_replicates(0), 0);
    assert_eq!(min_valid_bootstrap_replicates(1), 1);
    assert_eq!(min_valid_bootstrap_replicates(10), 10);
    assert_eq!(min_valid_bootstrap_replicates(20), 20);
    assert_eq!(min_valid_bootstrap_replicates(21), 20);
    assert_eq!(min_valid_bootstrap_replicates(80), 20);
    assert_eq!(min_valid_bootstrap_replicates(84), 21);
    assert_eq!(min_valid_bootstrap_replicates(200), 50);
    assert_eq!(min_valid_bootstrap_replicates(1_000), 250);
    assert_eq!(min_valid_bootstrap_replicates(10_000), 2_500);

    let mut prev = 0;
    for req in [0, 1, 5, 19, 20, 40, 80, 100, 500, 2_000] {
        let cur = min_valid_bootstrap_replicates(req);
        assert!(cur >= prev, "must be monotone non-decreasing: req={req}, cur={cur}, prev={prev}");
        assert!(cur <= req, "must never exceed requested: req={req}, cur={cur}");
        prev = cur;
    }
}

#[test]
fn bca_one_and_two_sample_acceleration_partial_match_closed_form_and_edge_cases() {
    // For jack = [0, 0, 0, 4]: mean = 1, d = [1, 1, 1, -3], sum(d^2) = 12, sum(d^3) = -24,
    // so a = -24 / (6 * 12^(3/2)) = -1 / (6 * sqrt(3)) (Efron & Tibshirani 1993, eq. 14.15).
    let skewed = [0.0, 0.0, 0.0, 4.0];
    let expected_one = -1.0 / (6.0 * 3.0_f64.sqrt());
    let a_one = bca_one_sample_acceleration_partial(&skewed).unwrap();
    assert!((a_one - expected_one).abs() < 1e-14, "got {a_one}, expected {expected_one}");
    assert!(a_one < -0.05, "skewed sample must yield non-zero acceleration");

    // Sign-flip antisymmetry and positive affine invariance.
    let neg_skewed: Vec<f64> = skewed.iter().map(|&v| -v).collect();
    let a_neg = bca_one_sample_acceleration_partial(&neg_skewed).unwrap();
    assert!((a_neg + a_one).abs() < 1e-14);
    let shifted_scaled: Vec<f64> = skewed.iter().map(|&v| 100.0 + 3.5 * v).collect();
    let a_affine = bca_one_sample_acceleration_partial(&shifted_scaled).unwrap();
    assert!((a_affine - a_one).abs() < 1e-13);

    // Symmetric, constant, and n < 2 inputs yield 0.0; non-finite input errors.
    assert_eq!(bca_one_sample_acceleration_partial(&[]).unwrap(), 0.0);
    assert_eq!(bca_one_sample_acceleration_partial(&[7.0]).unwrap(), 0.0);
    assert_eq!(bca_one_sample_acceleration_partial(&[3.0, 3.0, 3.0]).unwrap(), 0.0);
    assert!(bca_one_sample_acceleration_partial(&[1.0, 2.0, 3.0, 4.0]).unwrap().abs() < 1e-14);
    assert!(bca_one_sample_acceleration_partial(&[1.0, f64::NAN, 3.0]).is_err());

    // Two-sample partial acceleration: when jack_a == jack_b (equal n), s2 and s3 both double,
    // so a_two = (2 * s3) / (6 * (2 * s2)^(3/2)) = a_one / sqrt(2) = -1 / (6 * sqrt(6)).
    let expected_two = expected_one / 2.0_f64.sqrt();
    let a_two = bca_two_sample_acceleration_partial(&skewed, &skewed).unwrap();
    assert!((a_two - expected_two).abs() < 1e-14, "got {a_two}, expected {expected_two}");
    assert!(a_two < -0.05, "two-sample skewed input must yield non-zero acceleration");

    // Partial fallback branches when one or both groups have < 2 replicates.
    let a_only_a = bca_two_sample_acceleration_partial(&skewed, &[2.0]).unwrap();
    assert!((a_only_a - expected_one).abs() < 1e-14);
    let a_only_b = bca_two_sample_acceleration_partial(&[], &skewed).unwrap();
    assert!((a_only_b - expected_one).abs() < 1e-14);
    assert_eq!(bca_two_sample_acceleration_partial(&[1.0], &[2.0]).unwrap(), 0.0);
    assert!(bca_two_sample_acceleration_partial(&skewed, &[1.0, f64::INFINITY]).is_err());
}

#[test]
fn jackknife_one_sample_medians_matches_exact_leave_one_out_odd_and_even() {
    // Odd n = 5, sorted = [1, 2, 8, 10, 20]: LOO medians are [9, 9, 6, 5, 5].
    let odd = [10.0, 2.0, 8.0, 1.0, 20.0];
    let j_odd = jackknife_one_sample_medians(&odd);
    assert_eq!(j_odd, vec![9.0, 9.0, 6.0, 5.0, 5.0]);

    // Even n = 4, sorted = [1, 2, 10, 20]: LOO medians are [10, 10, 2, 2].
    let even = [10.0, 2.0, 1.0, 20.0];
    let j_even = jackknife_one_sample_medians(&even);
    assert_eq!(j_even, vec![10.0, 10.0, 2.0, 2.0]);

    // Cross-check against direct brute-force leave-one-out sample_median_stat on sorted values.
    let sorted = sorted_finite(&odd);
    for (i, &got) in j_odd.iter().enumerate() {
        let loo: Vec<f64> = sorted.iter().enumerate().filter(|&(idx, _)| idx != i).map(|(_, &v)| v).collect();
        let exact = sample_median_stat(&loo).unwrap();
        assert!((got - exact).abs() < 1e-14, "odd idx={i}: got={got}, exact={exact}");
    }
}

#[test]
fn jackknife_one_sample_harrell_davis_sorted_matches_direct_loo_and_invariants() {
    let sorted = [1.0, 2.0, 3.5, 6.0, 11.0, 25.0];
    for p in [0.25, 0.5, 0.75] {
        let jack = jackknife_one_sample_harrell_davis_sorted(&sorted, p).unwrap();
        assert_eq!(jack.len(), sorted.len());

        let w_nm1 = harrell_davis_weights(sorted.len() - 1, p).unwrap();
        for (i, &got) in jack.iter().enumerate() {
            let loo: Vec<f64> = sorted.iter().enumerate().filter(|&(idx, _)| idx != i).map(|(_, &v)| v).collect();
            let direct: f64 = loo.iter().zip(w_nm1.iter()).map(|(&x, &w)| x * w).sum();
            assert!((got - direct).abs() < 1e-12, "p={p}, idx={i}: got={got}, direct={direct}");
            assert!(got >= sorted[0] && got <= sorted[sorted.len() - 1]);
        }
        // Omitting a larger sorted value can never increase the quantile estimate.
        for pair in jack.windows(2) {
            assert!(pair[0] >= pair[1] - 1e-12, "p={p}: expected non-increasing jackknife, got {:?}", jack);
        }
    }

    // Constant input and insufficient sample size.
    assert_eq!(jackknife_one_sample_harrell_davis_sorted(&[7.5, 7.5, 7.5, 7.5], 0.5).unwrap(), vec![7.5; 4]);
    assert!(matches!(jackknife_one_sample_harrell_davis_sorted(&[3.0], 0.5), Err(StatsError::InsufficientSampleSize { required: 2, actual: 1, .. })));
}

#[test]
fn jackknife_paired_hedges_gz_accel_matches_brute_force_loo_on_skewed_diffs() {
    let diffs = [0.5, 0.8, 1.1, 1.4, 2.0, 8.5];
    let fast_a = jackknife_paired_hedges_gz_accel(&diffs).unwrap();

    // Direct brute-force leave-one-out paired Hedges' gz + BCa acceleration.
    let mut loo_gz = Vec::with_capacity(diffs.len());
    for i in 0..diffs.len() {
        let sub: Vec<f64> = diffs.iter().enumerate().filter(|&(idx, _)| idx != i).map(|(_, &v)| v).collect();
        loo_gz.push(paired_hedges_gz_from_diffs(&sub).unwrap());
    }
    let brute_a = bca_jackknife_acceleration(&loo_gz).unwrap();
    assert!(fast_a.abs() > 1e-2, "skewed differences must have non-zero acceleration, got {fast_a}");
    assert!((fast_a - brute_a).abs() < 1e-12, "fast={fast_a}, brute={brute_a}");

    // n < 4 falls back to 0.0; non-finite errors.
    assert_eq!(jackknife_paired_hedges_gz_accel(&[1.0, 2.0, 4.0]).unwrap(), 0.0);
    assert!(jackknife_paired_hedges_gz_accel(&[1.0, f64::NAN, 2.0, 3.0]).is_err());
}

#[test]
fn two_group_median_diff_and_paired_hedges_gz_match_closed_form_and_reject_degenerate() {
    // two_group_median_diff_stat: median([10, 2, 6]) = 6, median([1, 3, 5, 7]) = 4 => diff = 2.0.
    let a = [10.0, 2.0, 6.0];
    let b = [1.0, 3.0, 5.0, 7.0];
    let diff = two_group_median_diff_stat(&a, &b).unwrap();
    assert!((diff - 2.0).abs() < 1e-14, "got {diff}");
    // Antisymmetry and shift equivariance.
    assert!((two_group_median_diff_stat(&b, &a).unwrap() + diff).abs() < 1e-14);
    let a_shifted = [15.5, 7.5, 11.5];
    assert!((two_group_median_diff_stat(&a_shifted, &b).unwrap() - (diff + 5.5)).abs() < 1e-14);
    assert!(matches!(two_group_median_diff_stat(&[], &b), Err(StatsError::EmptyInput)));
    assert!(matches!(two_group_median_diff_stat(&[f64::NAN, f64::INFINITY], &b), Err(StatsError::EmptyInput)));

    // paired_hedges_gz_stat: diffs = [2, 4, 6, 8], n = 4, df = 3, mean = 5, sd = sqrt(20/3),
    // J(3) = Gamma(3/2) / (sqrt(3/2) * Gamma(1)) = sqrt(pi / 6),
    // exact g_z = sqrt(pi / 6) * 5 / sqrt(20 / 3) = sqrt(5 * pi / 8).
    let pa = [12.0, 14.0, 16.0, 18.0];
    let pb = [10.0, 10.0, 10.0, 10.0];
    let expected_gz = (5.0 * std::f64::consts::PI / 8.0).sqrt();
    let gz = paired_hedges_gz_stat(&pa, &pb).unwrap();
    assert!((gz - expected_gz).abs() < 1e-13, "got {gz}, expected {expected_gz}");
    assert!((paired_hedges_gz_stat(&pb, &pa).unwrap() + gz).abs() < 1e-13);

    // Degenerate edge cases: length mismatch, n < 3, zero-variance diffs, non-finite.
    assert!(matches!(paired_hedges_gz_stat(&pa, &[10.0, 10.0, 10.0]), Err(StatsError::DimensionMismatch { expected: 4, actual: 3 })));
    assert!(matches!(paired_hedges_gz_stat(&[1.0, 2.0], &[0.0, 0.5]), Err(StatsError::InsufficientSampleSize { required: 3, actual: 2, .. })));
    assert!(matches!(paired_hedges_gz_stat(&[5.0, 6.0, 7.0], &[3.0, 4.0, 5.0]), Err(StatsError::ZeroVariance { .. })));
    assert!(paired_hedges_gz_stat(&[1.0, f64::INFINITY, 3.0], &[0.0, 1.0, 2.0]).is_err());
}

#[test]
fn median_bootstrap_and_jackknife_do_not_overflow_on_extreme_opposite_sign_values() {
    let bca_spec = BootstrapCiSpec { method: BootstrapCiMethod::Bca, resamples: 200, seed: 42 };
    let pct_spec = BootstrapCiSpec { method: BootstrapCiMethod::Percentile, resamples: 200, seed: 42 };
    // Odd-length sample with [-1e308, ..., 1e308]: jackknife med_mid = midpoint(-1e308, 1e308) = 0.0 (previously overflowed to +Inf).
    let odd = [-1.0e308, -1.0e308, 0.0, 1.0e308, 1.0e308];
    let jack = jackknife_one_sample_medians(&odd);
    assert!(jack.iter().all(|v| v.is_finite()), "jackknife medians overflowed: {jack:?}");
    let res_odd = bootstrap_one_sample_median(&odd, ConfidenceLevel::DEFAULT_95, bca_spec).expect("odd extreme median BCa");
    assert!(res_odd.estimate.is_finite() && res_odd.lower.is_finite() && res_odd.upper.is_finite());
    assert!(res_odd.acceleration_a.is_some_and(f64::is_finite));

    // Even-length sample with [-1e308, 1e308]: median_in_place midpoint must not overflow hi - lo to +Inf.
    let mut even = [-1.0e308, -1.0e308, 1.0e308, 1.0e308];
    assert_eq!(median_in_place(&mut even).expect("even extreme median_in_place"), 0.0);
    let res_even = bootstrap_one_sample_median(&even, ConfidenceLevel::DEFAULT_95, pct_spec).expect("even extreme median percentile");
    assert!(res_even.estimate.is_finite() && res_even.lower.is_finite() && res_even.upper.is_finite());
    assert_eq!(res_even.estimate, 0.0);
}

#[test]
fn gaussian_kde_profile_survives_subnormal_and_near_overflow_scales() {
    // Extreme tiny scale (subnormal bandwidth h ~ 1e-311) and near-overflow scale (h ~ 1e305)
    // must still produce a normalized peak-1.0 density profile instead of silently returning None.
    let base = [1.0, 2.0, 2.5, 3.0, 3.5, 4.0, 5.0, 6.0];
    let base_kde = gaussian_kde_profile_sorted(&base, 32, false, None).expect("base KDE");
    for scale in [1.0e-310_f64, 1.0e305_f64] {
        let scaled: Vec<f64> = base.iter().map(|&x| x * scale).collect();
        let kde = gaussian_kde_profile_sorted(&scaled, 32, false, None).expect("extreme-scale KDE");
        assert_eq!(kde.points.len(), base_kde.points.len());
        let peak = kde.points.iter().map(|&(_, d)| d).fold(0.0_f64, f64::max);
        assert!((peak - 1.0).abs() < 1e-12, "scale {scale:e} peak={peak}");
        for (&(_, db), &(_, ds)) in base_kde.points.iter().zip(kde.points.iter()) {
            assert!((db - ds).abs() < 1e-6, "scale {scale:e} density mismatch: base={db}, scaled={ds}");
        }
    }
}

#[test]
fn bca_median_is_sign_symmetric_and_handles_boundary_ties_while_rejecting_constant() {
    let spec = BootstrapCiSpec { method: BootstrapCiMethod::Bca, resamples: 2000, seed: 42 };
    let conf = ConfidenceLevel::DEFAULT_95;

    // CB-1604: Symmetric data 1..=9 and its negation must produce mirror-image BCa CIs.
    let pos: Vec<f64> = (1..=9).map(|i| i as f64).collect();
    let neg: Vec<f64> = pos.iter().map(|&v| -v).collect();
    let ci_pos = bootstrap_one_sample_median(&pos, conf, spec).expect("BCa median on 1..=9");
    let ci_neg = bootstrap_one_sample_median(&neg, conf, spec).expect("BCa median on -(1..=9)");
    assert!((ci_pos.lower + ci_neg.upper).abs() < 1e-12, "sign-flip asymmetry: pos={ci_pos:?}, neg={ci_neg:?}");
    assert!((ci_pos.upper + ci_neg.lower).abs() < 1e-12, "sign-flip asymmetry: pos={ci_pos:?}, neg={ci_neg:?}");
    // For symmetric 1..=9 around median 5, the interval must also be centered near 5.
    assert!(((ci_pos.lower + ci_pos.upper) * 0.5 - 5.0).abs() <= 0.5, "lopsided median CI on symmetric 1..=9: [{}, {}]", ci_pos.lower, ci_pos.upper);

    // CB-1604: Median equal to minimum (1,1,1,1,5,6,7) has non-constant bootstrap distribution and must succeed.
    let boundary = [1.0, 1.0, 1.0, 1.0, 5.0, 6.0, 7.0];
    let neg_boundary: Vec<f64> = boundary.iter().map(|&v| -v).collect();
    let ci_b = bootstrap_one_sample_median(&boundary, conf, spec).expect("BCa median when median equals min");
    let ci_nb = bootstrap_one_sample_median(&neg_boundary, conf, spec).expect("BCa median on negated boundary");
    assert!(ci_b.lower >= 1.0 && ci_b.upper <= 7.0 && ci_b.lower <= ci_b.upper);
    assert!((ci_b.lower + ci_nb.upper).abs() < 1e-12 && (ci_b.upper + ci_nb.lower).abs() < 1e-12);

    // Truly constant data still returns ZeroVariance.
    let constant = [3.0, 3.0, 3.0, 3.0, 3.0];
    let err = bootstrap_one_sample_median(&constant, conf, spec).expect_err("constant data must return ZeroVariance");
    assert!(matches!(err, StatsError::ZeroVariance { .. }));
}

#[test]
fn paired_bootstrap_entry_points_and_hedges_gz_reject_one_ulp_constant_diffs() {
    use curvebook_doc::EstimationEffectSize;

    let a = [1.1, 2.1, 3.1, 4.1, 5.1];
    let b = [1.0, 2.0, 3.0, 4.0, 5.0];
    let conf = ConfidenceLevel::DEFAULT_95;

    // 1-ULP rounding dust in [1.1..5.1] - [1.0..5.0] must NOT inflate paired Hedges' g_z to ~4e14.
    assert!(matches!(paired_hedges_gz_stat(&a, &b), Err(StatsError::ZeroVariance { .. })));

    // All paired bootstrap entry points (both Percentile and BCa) reject 1-ULP constant diffs.
    for method in [BootstrapCiMethod::Percentile, BootstrapCiMethod::Bca] {
        let spec = BootstrapCiSpec { method, resamples: 200, seed: 42 };
        for effect in [EstimationEffectSize::MeanDifference, EstimationEffectSize::MedianDifference, EstimationEffectSize::HedgesG] {
            let err = bootstrap_two_group_effect_distribution(&a, &b, true, effect, conf, spec).expect_err("1-ULP paired effect distribution");
            assert!(matches!(err, StatsError::ZeroVariance { .. }), "method={method:?} effect={effect:?} err={err:?}");
        }
        let dists = bootstrap_two_group_paired_with_distributions(&a, &b, conf, spec).unwrap();
        assert!(matches!(dists.mean_difference, Err(StatsError::ZeroVariance { .. })));
        assert!(matches!(dists.median_difference, Err(StatsError::ZeroVariance { .. })));
        assert!(matches!(dists.hedges_g, Err(StatsError::ZeroVariance { .. })));

        let summary = bootstrap_two_group_paired(&a, &b, conf, spec).unwrap();
        assert!(matches!(summary.mean_difference, Err(StatsError::ZeroVariance { .. })));
        assert!(matches!(summary.median_difference, Err(StatsError::ZeroVariance { .. })));
        assert!(matches!(summary.hedges_g, Err(StatsError::ZeroVariance { .. })));
    }

    // Genuine paired variation on a large 1e14 offset must still succeed cleanly.
    let a_off = [1.0e14 + 1.0, 1.0e14 + 2.0, 1.0e14 + 4.0, 1.0e14 + 8.0];
    let b_off = [1.0e14; 4];
    let gz_off = paired_hedges_gz_stat(&a_off, &b_off).expect("genuine 1e14-offset paired g_z");
    assert!(gz_off.is_finite() && gz_off > 0.0 && gz_off < 10.0, "gz_off={gz_off}");
    let spec = BootstrapCiSpec { method: BootstrapCiMethod::Bca, resamples: 200, seed: 42 };
    let dist_off = bootstrap_two_group_effect_distribution(&a_off, &b_off, true, EstimationEffectSize::MeanDifference, conf, spec)
        .expect("genuine 1e14-offset paired distribution");
    assert!(dist_off.ci.lower < dist_off.ci.upper);
}
