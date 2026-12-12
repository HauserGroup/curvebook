//! D1 oracle and integration tests for robust spread estimators (unscaled/scaled MAD,
//! Rousseeuw–Croux `S_n` and `Q_n`), Harrell–Davis (1982) quantiles with bootstrap CIs,
//! and Doksum's (1974) decile shift function (`R26.14`).

use curvebook_doc::{
    AnalysisKind, AnalysisSpec, BootstrapCiMethod, BootstrapCiSpec, Cell, ColumnDesignHint, ColumnTable, DataSheet, DescriptiveMetricVisibility,
    DescriptiveSpec, QuantileEstimator, SheetId, TableArchetype, TwoGroupMethod, TwoGroupSpec,
};
use curvebook_math::ConfidenceLevel;
use curvebook_math::quantile::{quantile_harrell_davis_sorted, sorted_finite};
use curvebook_stats::bootstrap::bootstrap_one_sample_harrell_davis_quantile;
use curvebook_stats::column::{mad_scaled, mad_unscaled, qn_scale, robust_spread_summary, run_descriptive_analysis, sn_scale};
use curvebook_stats::two_group::{doksum_shift_function, run_two_group_analysis};
use curvebook_testkit::oracle::{ActualValue, CaseFile};

fn load_oracles() -> CaseFile {
    CaseFile::from_json_str("robust_spread_quantiles.json", include_str!("../oracles/robust_spread_quantiles.json")).unwrap()
}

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
    let oracles = load_oracles();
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
    let oracles = load_oracles();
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
    let oracles = load_oracles();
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
    let oracles = load_oracles();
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
    let spec = AnalysisSpec::new(SheetId::new("res-sf"), SheetId::new("data-1"), AnalysisKind::TwoGroupComparison(tg)).unwrap();
    let res = run_two_group_analysis(&ds, &spec, &tg).unwrap();

    let tab = res.tabs.iter().find(|t| t.id == "shift-function").expect("shift-function tab");
    assert_eq!(tab.rows.len(), 9);
    assert_eq!(tab.column_headers.len(), 8);
    assert!(res.scalars.iter().any(|s| s.key == "ShiftD10"));
    assert!(res.scalars.iter().any(|s| s.key == "ShiftD50"));
    assert!(res.scalars.iter().any(|s| s.key == "ShiftD90"));
    assert!(res.scalars.iter().any(|s| s.key == "SimultaneousCriticalValue"));
}
