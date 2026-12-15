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
