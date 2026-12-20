//! D1 oracle and integration tests for robust spread estimators (unscaled/scaled MAD,
//! Rousseeuw–Croux `S_n` and `Q_n`), Harrell–Davis (1982) quantiles with bootstrap CIs,
//! and Doksum's (1974) decile shift function (`R26.14`).

use crate::prelude::*;
use curvebook_doc::{
    AnalysisKind, AnalysisSpec, Cell, ColumnDesignHint, ColumnTable, DataSheet, DescriptiveMetricVisibility, DescriptiveSpec, QuantileEstimator,
    SheetId, TableArchetype, TwoGroupMethod, TwoGroupSpec,
};
use curvebook_math::quantile::{quantile_harrell_davis_sorted, sorted_finite};
use curvebook_stats::bootstrap::bootstrap_one_sample_harrell_davis_quantile;
use curvebook_stats::column::{mad_scaled, mad_unscaled, qn_scale, robust_spread_summary, run_descriptive_analysis, sn_scale};
use curvebook_stats::two_group::{doksum_shift_function, run_two_group_analysis};

fn make_column_sheet(columns: &[(&str, &[f64])]) -> DataSheet {
    let max_rows = columns.iter().map(|(_, vals)| vals.len()).max().unwrap_or(1);
    let mut table = ColumnTable::new(ColumnDesignHint::default(), columns.len(), max_rows).unwrap();
    for (col_idx, (title, vals)) in columns.iter().enumerate() {
        table.data_sets[col_idx].title = (*title).to_owned();
        for (row_idx, &v) in vals.iter().enumerate() {
            table.data_sets[col_idx].cells[row_idx][0] = Cell::number(v);
        }
    }
    DataSheet::new(SheetId::new("data-1"), "Data 1", TableArchetype::Column(table)).unwrap()
}

#[test]
fn mad_unscaled_and_scaled_match_scipy_oracle() {
    let oracles = load_oracle("robust_spread_quantiles.json", include_str!("../oracles/robust_spread_quantiles.json"));
    let case = oracles.case("mad_unscaled_and_scaled_scipy").unwrap();
    let odd = case.input_f64_vec(&oracles.file, "odd_sample").unwrap();
    let even = case.input_f64_vec(&oracles.file, "even_sample").unwrap();

    oracles.assert_case(
        "mad_unscaled_and_scaled_scipy",
        &[
            ("odd_mad_unscaled", ActualValue::Float(mad_unscaled(&odd).unwrap())),
            ("odd_mad_scaled", ActualValue::Float(mad_scaled(&odd).unwrap())),
            ("even_mad_unscaled", ActualValue::Float(mad_unscaled(&even).unwrap())),
            ("even_mad_scaled", ActualValue::Float(mad_scaled(&even).unwrap())),
        ],
    );
}

#[test]
fn harrell_davis_quantiles_match_scipy_oracle() {
    let oracles = load_oracle("robust_spread_quantiles.json", include_str!("../oracles/robust_spread_quantiles.json"));
    let case = oracles.case("harrell_davis_quantiles_scipy").unwrap();
    let odd = sorted_finite(&case.input_f64_vec(&oracles.file, "odd_sample").unwrap());
    let even = sorted_finite(&case.input_f64_vec(&oracles.file, "even_sample").unwrap());
    let probs = case.input_f64_vec(&oracles.file, "probs").unwrap();

    let mut owned = Vec::new();
    for &p in &probs {
        let pct = (p * 100.0).round() as usize;
        owned.push((format!("odd_hd_p{pct}"), ActualValue::Float(quantile_harrell_davis_sorted(&odd, p).unwrap())));
    }
    for &p in &probs {
        let pct = (p * 100.0).round() as usize;
        owned.push((format!("even_hd_p{pct}"), ActualValue::Float(quantile_harrell_davis_sorted(&even, p).unwrap())));
    }
    let refs: Vec<(&str, ActualValue)> = owned.iter().map(|(k, v)| (k.as_str(), v.clone())).collect();
    oracles.assert_case("harrell_davis_quantiles_scipy", &refs);
}

#[test]
fn rousseeuw_croux_sn_and_qn_match_published_oracle() {
    let oracles = load_oracle("robust_spread_quantiles.json", include_str!("../oracles/robust_spread_quantiles.json"));
    let case = oracles.case("rousseeuw_croux_1993_sn_qn_published").unwrap();
    let odd = case.input_f64_vec(&oracles.file, "odd_sample").unwrap();
    let even = case.input_f64_vec(&oracles.file, "even_sample").unwrap();
    let n11 = case.input_f64_vec(&oracles.file, "n11_sample").unwrap();
    let n12 = case.input_f64_vec(&oracles.file, "n12_sample").unwrap();

    oracles.assert_case(
        "rousseeuw_croux_1993_sn_qn_published",
        &[
            ("odd_sn", ActualValue::Float(sn_scale(&odd).unwrap())),
            ("odd_qn", ActualValue::Float(qn_scale(&odd).unwrap())),
            ("even_sn", ActualValue::Float(sn_scale(&even).unwrap())),
            ("even_qn", ActualValue::Float(qn_scale(&even).unwrap())),
            ("n11_sn", ActualValue::Float(sn_scale(&n11).unwrap())),
            ("n11_qn", ActualValue::Float(qn_scale(&n11).unwrap())),
            ("n12_sn", ActualValue::Float(sn_scale(&n12).unwrap())),
            ("n12_qn", ActualValue::Float(qn_scale(&n12).unwrap())),
        ],
    );
}

#[test]
fn doksum_shift_function_deciles_match_scipy_oracle() {
    let oracles = load_oracle("robust_spread_quantiles.json", include_str!("../oracles/robust_spread_quantiles.json"));
    let case = oracles.case("doksum_shift_function_hd_deciles_scipy").unwrap();
    let group_a = case.input_f64_vec(&oracles.file, "group_a").unwrap();
    let group_b = case.input_f64_vec(&oracles.file, "group_b").unwrap();

    let boot = BootstrapCiSpec { method: BootstrapCiMethod::Percentile, resamples: 500, seed: 42 };
    let res = doksum_shift_function(&group_a, &group_b, ConfidenceLevel::DEFAULT_95, boot).unwrap();
    assert_eq!(res.deciles.len(), 9);
    assert!(res.simultaneous_critical_value > 1.96);

    let owned: Vec<(String, ActualValue)> =
        res.deciles.iter().enumerate().map(|(i, d)| (format!("diff_d{}", (i + 1) * 10), ActualValue::Float(d.difference))).collect();
    let refs: Vec<(&str, ActualValue)> = owned.iter().map(|(k, v)| (k.as_str(), v.clone())).collect();
    oracles.assert_case("doksum_shift_function_hd_deciles_scipy", &refs);

    // All simultaneous intervals bracket their point estimates.
    for d in &res.deciles {
        assert!(d.ci_lower <= d.difference && d.difference <= d.ci_upper);
    }
}

#[test]
fn descriptive_sheet_with_robust_spread_and_harrell_davis_bootstrap() {
    let xs = [1.0, 2.0, 4.0, 7.0, 12.0, 20.0, 35.0];
    let ds = make_column_sheet(&[("Skewed", &xs)]);
    let desc = DescriptiveSpec {
        visible_metrics: DescriptiveMetricVisibility { robust_spread: true, ..DescriptiveMetricVisibility::default() },
        quantile_estimator: QuantileEstimator::HarrellDavis,
        bootstrap_ci: Some(BootstrapCiSpec { method: BootstrapCiMethod::Bca, resamples: 400, seed: 123 }),
        run_normality_battery: false,
        ..DescriptiveSpec::default()
    };
    let spec = AnalysisSpec::new(SheetId::new("res-desc"), SheetId::new("data-1"), AnalysisKind::DescriptiveStats(desc.clone())).unwrap();
    let res = run_descriptive_analysis(&ds, &spec, &desc).unwrap();

    let tab = res.tabs.iter().find(|t| t.id == "desc-summary").expect("descriptive tab");
    let row_labels: Vec<&str> = tab.row_labels.iter().map(String::as_str).collect();
    assert!(row_labels.contains(&"MAD (unscaled, data spread)"));
    assert!(row_labels.contains(&"MAD (scaled to σ, data spread)"));
    assert!(row_labels.contains(&"Rousseeuw–Croux Sn (data spread)"));
    assert!(row_labels.contains(&"Rousseeuw–Croux Qn (data spread)"));
    assert!(tab.footnotes.iter().any(|f| f.contains("not the precision")));
    assert!(tab.footnotes.iter().any(|f| f.contains("Harrell-Davis")));

    let mad_u = res.scalars.iter().find(|s| s.key == "MadUnscaled").unwrap().value;
    let mad_s = res.scalars.iter().find(|s| s.key == "MadScaled").unwrap().value;
    let sn = res.scalars.iter().find(|s| s.key == "RobustSn").unwrap().value;
    let qn = res.scalars.iter().find(|s| s.key == "RobustQn").unwrap().value;
    let rs = robust_spread_summary(&xs).unwrap();
    assert!((mad_u - rs.mad_unscaled).abs() < 1e-14);
    assert!((mad_s - rs.mad_scaled).abs() < 1e-14);
    assert!((sn - rs.sn.unwrap()).abs() < 1e-14);
    assert!((qn - rs.qn.unwrap()).abs() < 1e-14);

    let boot_med = bootstrap_one_sample_harrell_davis_quantile(
        &xs,
        0.5,
        ConfidenceLevel::DEFAULT_95,
        BootstrapCiSpec { method: BootstrapCiMethod::Bca, resamples: 400, seed: 123 },
    )
    .unwrap();
    let lo = res.scalars.iter().find(|s| s.key == "BootstrapMedianLower").unwrap().value;
    let hi = res.scalars.iter().find(|s| s.key == "BootstrapMedianUpper").unwrap().value;
    assert!((lo - boot_med.lower).abs() < 1e-14);
    assert!((hi - boot_med.upper).abs() < 1e-14);
    assert!(res.scalars.iter().any(|s| s.key == "BootstrapQ1Lower"));
    assert!(res.scalars.iter().any(|s| s.key == "BootstrapQ3Upper"));
}

#[test]
fn two_group_shift_function_result_sheet_emits_decile_table_and_scalars() {
    let a = [12.1, 13.4, 14.0, 15.2, 16.5, 18.1, 20.4, 23.0, 28.5, 35.0];
    let b = [10.0, 10.5, 11.2, 11.8, 12.4, 13.1, 14.0, 15.2, 16.8, 19.0];
    let ds = make_column_sheet(&[("Treated", &a), ("Control", &b)]);
    let tg = TwoGroupSpec {
        method: TwoGroupMethod::ShiftFunction,
        bootstrap_ci: Some(BootstrapCiSpec { method: BootstrapCiMethod::Percentile, resamples: 400, seed: 99 }),
        ..TwoGroupSpec::default()
    };
    let spec = AnalysisSpec::new(SheetId::new("res-sf"), SheetId::new("data-1"), AnalysisKind::TwoGroupComparison(tg.clone())).unwrap();
    let res = run_two_group_analysis(&ds, &spec, &tg).unwrap();

    let tab = res.tabs.iter().find(|t| t.id == "shift-function").expect("shift-function tab");
    assert_eq!(tab.rows.len(), 9);
    assert_eq!(tab.column_headers.len(), 8);
    assert!(res.scalars.iter().any(|s| s.key == "ShiftD10"));
    assert!(res.scalars.iter().any(|s| s.key == "ShiftD50"));
    assert!(res.scalars.iter().any(|s| s.key == "ShiftD90"));
    assert!(res.scalars.iter().any(|s| s.key == "SimultaneousCriticalValue"));
}

#[test]
fn qn_scale_large_sample_with_outlier_matches_exact_order_statistic() {
    // CB-697: n = 400 with an extreme outlier triggers the narrowing loop where a row has no pair < pivot.
    let mut xs: Vec<f64> = (0..399).map(|i| (i as f64) * 0.1).collect();
    xs.push(1.0e6);
    let qn = curvebook_stats::column::qn_scale(&xs).expect("qn_scale");
    // Compare against brute-force k-th pairwise difference on the same sorted data.
    let n = xs.len();
    let mut diffs = Vec::with_capacity(n * (n - 1) / 2);
    for i in 0..n {
        for j in (i + 1)..n {
            diffs.push((xs[j] - xs[i]).abs());
        }
    }
    diffs.sort_by(f64::total_cmp);
    let h = n / 2 + 1;
    let k_idx = h * (h - 1) / 2 - 1;
    let raw_expected = diffs[k_idx];
    // qn = dn * 2.219144465985076 * raw_expected, dn = n / (n + 3.8) for even n > 12 (Rousseeuw & Croux 1993)
    let expected = (n as f64 / (n as f64 + 3.8)) * 2.219_144_465_985_076 * raw_expected;
    assert!((qn - expected).abs() <= 1e-10 * expected, "qn={qn}, expected={expected}");
}

#[test]
fn extreme_scale_trimmed_mean_anova_and_subnormal_guards() {
    use curvebook_math::ConfidenceLevel;
    use curvebook_stats::anova::{trimmed_means_one_way_anova, unequal_variance_one_way_anova};
    use curvebook_stats::bootstrap::bca_jackknife_acceleration;
    use curvebook_stats::column::summarize_trimmed_mean;
    use curvebook_stats::multiplicity::GroupComparisonInput;
    use curvebook_stats::two_group::{one_sample_t_test_from_summary, unpaired_t_test_from_summary};

    // CB-698: trimmed_means_one_way_anova with 1e200 spread ratio must not overflow.
    let g1 = [0.0, 1e-100, 2e-100, 3e-100, 4e-100];
    let g2 = [0.0, 1e100, 2e100, 3e100, 4e100];
    let t_res = trimmed_means_one_way_anova(&[&g1[..], &g2[..]], 0.2).expect("trimmed anova");
    assert!(t_res.f_statistic.is_finite() && t_res.p_value.is_finite());

    // CB-699: summarize_trimmed_mean with span = hi - lo overflow.
    let wide = [-1e308, 0.0, 1e308];
    let tm = summarize_trimmed_mean(&wide, 0.0, ConfidenceLevel::DEFAULT_95).expect("wide trimmed mean");
    assert!(tm.trimmed_mean.is_finite());
    assert!(tm.trimmed_se.is_some_and(f64::is_finite));

    // CB-797: BCa jackknife acceleration on subnormal values must not produce NaN.
    let sub = [0.0, 1e-320, 2e-320, 4e-320];
    let acc = bca_jackknife_acceleration(&sub).expect("subnormal bca accel");
    assert!(acc.is_finite(), "acc={acc}");

    // CB-800: summary t-tests must reject n > 2^53 instead of silently saturating usize.
    assert!(unpaired_t_test_from_summary((1.0, 1.0, 1e30), (2.0, 1.0, 10.0), true, ConfidenceLevel::DEFAULT_95).is_err());
    assert!(one_sample_t_test_from_summary(1.0, 1.0, 1e30, 0.0, true, ConfidenceLevel::DEFAULT_95).is_err());

    // CB-820: unequal_variance_one_way_anova at sd = 1e80 and 1e160 must be scale-invariant and finite.
    let base = unequal_variance_one_way_anova(&[
        GroupComparisonInput { index: 0, label: "A".to_owned(), n: 10.0, mean: 1.0, sd: 2.0 },
        GroupComparisonInput { index: 1, label: "B".to_owned(), n: 12.0, mean: 3.0, sd: 4.0 },
        GroupComparisonInput { index: 2, label: "C".to_owned(), n: 15.0, mean: 2.0, sd: 1.5 },
    ])
    .expect("base welch/bf");
    for scale in [1e80_f64, 1e160_f64, 1e-200_f64] {
        let scaled = unequal_variance_one_way_anova(&[
            GroupComparisonInput { index: 0, label: "A".to_owned(), n: 10.0, mean: 1.0 * scale, sd: 2.0 * scale },
            GroupComparisonInput { index: 1, label: "B".to_owned(), n: 12.0, mean: 3.0 * scale, sd: 4.0 * scale },
            GroupComparisonInput { index: 2, label: "C".to_owned(), n: 15.0, mean: 2.0 * scale, sd: 1.5 * scale },
        ])
        .expect("scaled welch/bf");
        assert!((scaled.welch_w - base.welch_w).abs() <= 1e-10 * base.welch_w.max(1.0));
        assert!((scaled.brown_forsythe_f_star - base.brown_forsythe_f_star).abs() <= 1e-10 * base.brown_forsythe_f_star.max(1.0));
        assert!((scaled.brown_forsythe_df2 - base.brown_forsythe_df2).abs() <= 1e-10 * base.brown_forsythe_df2.max(1.0));
    }

    // CB-819: retrodesign at df = 1.001 uses closed-form antiderivative without truncating tail mass.
    let rd = curvebook_stats::retrodesign::retrodesign(0.5, 1.0, 0.05, 1.001).expect("retrodesign df=1.001");
    let exag = rd.exaggeration.expect("finite exaggeration");
    assert!(exag.is_finite() && exag > 100.0, "expected large untruncated exaggeration at df=1.001, got {exag}");
}

#[test]
fn two_group_bootstrap_and_shift_function_respect_cancellation() {
    use curvebook_stats::CancellableStatsError;
    use curvebook_stats::two_group::run_two_group_analysis_cancellable;
    use std::sync::atomic::AtomicBool;

    let a = [12.1, 13.4, 14.0, 15.2, 16.5, 18.1, 20.4, 23.0, 28.5, 35.0];
    let b = [10.0, 10.5, 11.2, 11.8, 12.4, 13.1, 14.0, 15.2, 16.8, 19.0];
    let ds = make_column_sheet(&[("Treated", &a), ("Control", &b)]);
    let cancel = AtomicBool::new(true);

    let tg_sf = TwoGroupSpec {
        method: TwoGroupMethod::ShiftFunction,
        bootstrap_ci: Some(BootstrapCiSpec { method: BootstrapCiMethod::Percentile, resamples: 2_000, seed: 7 }),
        ..TwoGroupSpec::default()
    };
    let spec_sf = AnalysisSpec::new(SheetId::new("res-sf-c"), SheetId::new("data-1"), AnalysisKind::TwoGroupComparison(tg_sf.clone())).unwrap();
    assert!(matches!(run_two_group_analysis_cancellable(&ds, &spec_sf, &tg_sf, Some(&cancel)), Err(CancellableStatsError::Cancelled)));

    let tg_boot = TwoGroupSpec {
        method: TwoGroupMethod::UnpairedT,
        bootstrap_ci: Some(BootstrapCiSpec { method: BootstrapCiMethod::Bca, resamples: 2_000, seed: 7 }),
        ..TwoGroupSpec::default()
    };
    let spec_b = AnalysisSpec::new(SheetId::new("res-b-c"), SheetId::new("data-1"), AnalysisKind::TwoGroupComparison(tg_boot.clone())).unwrap();
    assert!(matches!(run_two_group_analysis_cancellable(&ds, &spec_b, &tg_boot, Some(&cancel)), Err(CancellableStatsError::Cancelled)));
}
