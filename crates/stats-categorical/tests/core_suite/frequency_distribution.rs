//! D1 reference oracles (R 4.5.2 `hist()`, `nclass.Sturges`, `nclass.scott`, `nclass.FD`, `ecdf`,
//! `dnorm`, `pnorm`) and degenerate edge-case coverage for standalone Frequency Distribution &
//! Histogram binning (`curvebook_stats_categorical::frequency`).

use curvebook_doc::{
    AnalysisKind, AnalysisSpec, Cell, CellCoord, ColumnDesignHint, ColumnTable, DataSheet, FrequencyBinningRule, FrequencyDistributionSpec,
    FrequencyOutputMode, GroupedTable, ResultStatus, SubcolumnAggregation, SubcolumnMode, TableArchetype,
};
use curvebook_stats_categorical::frequency::{
    MAX_HISTOGRAM_BINS, compute_frequency_distribution, compute_histogram, nclass_freedman_diaconis, nclass_scott, nclass_sturges,
};
use curvebook_stats_categorical::{StatsError, run_categorical_analysis as run_analysis};
use curvebook_testkit::assert_close;
use curvebook_testkit::oracle::CaseFile;

#[test]
fn d1_r452_bin_counts_edges_densities_and_ecdf_oracles() {
    let oracles =
        CaseFile::from_json_str("frequency_distribution.json", include_str!("../../../stats/tests/oracles/frequency_distribution.json")).unwrap();
    let x1 = oracles.case("x1_freedman_diaconis_and_explicit").unwrap().input_f64_vec(&oracles.file, "x1").unwrap();
    assert_eq!(nclass_sturges(x1.len()), 6);

    let spec_fd = FrequencyDistributionSpec {
        binning_rule: FrequencyBinningRule::AutoFreedmanDiaconis,
        output_mode: FrequencyOutputMode::Counts,
        ..FrequencyDistributionSpec::default()
    };
    let res_fd = compute_histogram(&x1, &spec_fd).expect("FD histogram");
    let res_fd_direct = compute_frequency_distribution(&[(0, "X1", &x1, 0)], &spec_fd).expect("FD compute_frequency_distribution");
    assert_eq!(res_fd.edges, res_fd_direct.edges);
    assert_eq!(res_fd.series.len(), 1);
    let s1 = &res_fd.series[0];
    assert_eq!(s1.bins.len(), 3);
    assert_eq!(nclass_scott(x1.len(), s1.sd.unwrap(), 18.5 - 1.2), Some(3));
    assert_eq!(nclass_freedman_diaconis(x1.len(), s1.iqr, 18.5 - 1.2), Some(3));
    for bin in &s1.bins {
        assert_close(bin.percentage, 100.0 * bin.relative_frequency, 1e-12, "x1 FD pct");
        assert_close(bin.cumulative_percentage, 100.0 * bin.cumulative_frequency, 1e-12, "x1 FD cumpct");
    }

    // Explicit bin width = 5.0 with first_bin_center = 2.5, last_bin_center = 17.5 -> edges [0, 5, 10, 15, 20].
    let spec_exp = FrequencyDistributionSpec {
        binning_rule: FrequencyBinningRule::ExplicitWidth { width: 5.0 },
        first_bin_center: Some(2.5),
        last_bin_center: Some(17.5),
        output_mode: FrequencyOutputMode::Density,
        ..FrequencyDistributionSpec::default()
    };
    let res_exp = compute_histogram(&x1, &spec_exp).expect("explicit width histogram");
    assert_eq!(res_exp.edges, vec![0.0, 5.0, 10.0, 15.0, 20.0]);
    oracles.assert_case(
        "x1_freedman_diaconis_and_explicit",
        &[
            ("mean", s1.mean.into()),
            ("sd", s1.sd.unwrap().into()),
            ("iqr", s1.iqr.into()),
            ("fd_edges", res_fd.edges.clone().into()),
            ("fd_counts", s1.bins.iter().map(|b| b.count as i64).collect::<Vec<_>>().into()),
            ("fd_density", s1.bins.iter().map(|b| b.density).collect::<Vec<_>>().into()),
            ("fd_ecdf", s1.bins.iter().map(|b| b.cumulative_frequency).collect::<Vec<_>>().into()),
            ("exp_counts", res_exp.series[0].bins.iter().map(|b| b.count as i64).collect::<Vec<_>>().into()),
            ("exp_density", res_exp.series[0].bins.iter().map(|b| b.density).collect::<Vec<_>>().into()),
            ("exp_ecdf", res_exp.series[0].bins.iter().map(|b| b.cumulative_frequency).collect::<Vec<_>>().into()),
        ],
    );

    // Vector x2 validated against R 4.5.2 Scott, Sturges, dnorm(0), pnorm(0).
    let x2 = oracles.case("x2_scott_sturges_and_gaussian_overlay").unwrap().input_f64_vec(&oracles.file, "x2").unwrap();
    let res_scott = compute_histogram(
        &x2,
        &FrequencyDistributionSpec {
            binning_rule: FrequencyBinningRule::AutoScott,
            output_mode: FrequencyOutputMode::Density,
            overlay_gaussian: true,
            ..FrequencyDistributionSpec::default()
        },
    )
    .expect("x2 Scott histogram");
    assert_eq!(res_scott.series[0].bins.len(), 4);
    let gauss = res_scott.series[0].gaussian_overlay.as_ref().expect("Gaussian overlay present");
    assert_eq!(gauss.len(), 201);
    let eval_at_zero = curvebook_stats_categorical::frequency::evaluate_gaussian_overlay(
        res_scott.series[0].mean,
        res_scott.series[0].sd.unwrap(),
        x2.len(),
        res_scott.bin_width,
        FrequencyOutputMode::Density,
        (0.0, 1.0),
        2,
    )
    .unwrap();
    let eval_cdf_zero = curvebook_stats_categorical::frequency::evaluate_gaussian_overlay(
        res_scott.series[0].mean,
        res_scott.series[0].sd.unwrap(),
        x2.len(),
        res_scott.bin_width,
        FrequencyOutputMode::CumulativeFrequency,
        (0.0, 1.0),
        2,
    )
    .unwrap();
    let res_sturges = compute_histogram(
        &x2,
        &FrequencyDistributionSpec { binning_rule: FrequencyBinningRule::AutoSturges, ..FrequencyDistributionSpec::default() },
    )
    .expect("x2 Sturges histogram");
    oracles.assert_case(
        "x2_scott_sturges_and_gaussian_overlay",
        &[
            ("scott_counts", res_scott.series[0].bins.iter().map(|b| b.count as i64).collect::<Vec<_>>().into()),
            ("scott_density", res_scott.series[0].bins.iter().map(|b| b.density).collect::<Vec<_>>().into()),
            ("scott_ecdf", res_scott.series[0].bins.iter().map(|b| b.cumulative_frequency).collect::<Vec<_>>().into()),
            ("dnorm_zero", eval_at_zero[0].1.into()),
            ("pnorm_zero", eval_cdf_zero[0].1.into()),
            ("sturges_counts", res_sturges.series[0].bins.iter().map(|b| b.count as i64).collect::<Vec<_>>().into()),
            ("sturges_density", res_sturges.series[0].bins.iter().map(|b| b.density).collect::<Vec<_>>().into()),
        ],
    );

    // Exact boundary ties: right-closed (e_j, e_{j+1}] with leftmost [e_0, e_1] matches R hist().
    let x3 = oracles.case("x3_right_closed_boundary_ties").unwrap().input_f64_vec(&oracles.file, "x3").unwrap();
    let res_b = compute_histogram(
        &x3,
        &FrequencyDistributionSpec {
            binning_rule: FrequencyBinningRule::ExplicitWidth { width: 2.0 },
            first_bin_center: Some(1.0),
            last_bin_center: Some(9.0),
            ..FrequencyDistributionSpec::default()
        },
    )
    .expect("boundary ties histogram");
    oracles.assert_case(
        "x3_right_closed_boundary_ties",
        &[
            ("counts", res_b.series[0].bins.iter().map(|b| b.count as i64).collect::<Vec<_>>().into()),
            ("ecdf", res_b.series[0].bins.iter().map(|b| b.cumulative_frequency).collect::<Vec<_>>().into()),
        ],
    );
}

#[test]
fn degenerate_edge_cases_never_panic_and_return_typed_results_or_errors() {
    let default_spec = FrequencyDistributionSpec::default();

    // Empty input -> EmptyInput.
    assert!(matches!(compute_histogram(&[], &default_spec), Err(StatsError::EmptyInput)));

    // NaN / +Inf / -Inf -> Math(DomainError).
    assert!(matches!(compute_histogram(&[1.0, f64::NAN, 2.0], &default_spec), Err(StatsError::Math(_))));
    assert!(matches!(compute_histogram(&[1.0, f64::INFINITY, 2.0], &default_spec), Err(StatsError::Math(_))));
    assert!(matches!(compute_histogram(&[f64::NEG_INFINITY, 1.0], &default_spec), Err(StatsError::Math(_))));

    // Single point -> single unit-width bin centered on value.
    let single = compute_histogram(&[42.0], &default_spec).expect("single point");
    assert_eq!(single.edges, vec![41.5, 42.5]);
    assert_eq!(single.series[0].bins[0].count, 1);
    assert_eq!(single.series[0].sd, None);
    assert!(single.effective_rule_note.is_some());

    // Constant data -> single unit-width bin with count = n and Gaussian overlay skipped safely.
    let constant =
        compute_histogram(&[7.0, 7.0, 7.0, 7.0, 7.0], &FrequencyDistributionSpec { overlay_gaussian: true, ..FrequencyDistributionSpec::default() })
            .expect("constant data");
    assert_eq!(constant.edges, vec![6.5, 7.5]);
    assert_eq!(constant.series[0].bins[0].count, 5);
    assert_eq!(constant.series[0].gaussian_overlay, None);

    // Zero IQR with positive range under FD -> falls back to Scott cleanly.
    let zero_iqr = [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 10.0];
    let z_res = compute_histogram(&zero_iqr, &default_spec).expect("zero IQR fallback");
    assert!(z_res.effective_rule_note.as_deref().is_some_and(|n| n.contains("Interquartile range is zero")));
    assert_eq!(z_res.series[0].bins.iter().map(|b| b.count).sum::<usize>(), zero_iqr.len());

    // Invalid explicit bin widths and bin-count ceiling (> MAX_HISTOGRAM_BINS).
    for bad_w in [0.0, -2.0, f64::NAN, f64::INFINITY, 1e-6] {
        let spec =
            FrequencyDistributionSpec { binning_rule: FrequencyBinningRule::ExplicitWidth { width: bad_w }, ..FrequencyDistributionSpec::default() };
        let err = compute_histogram(&[0.0, 100.0], &spec);
        assert!(matches!(err, Err(StatsError::InvalidParameter { .. })), "expected InvalidParameter for width={bad_w}, got {err:?}");
    }
    assert_eq!(MAX_HISTOGRAM_BINS, 10_000);

    // first_bin_center > last_bin_center -> InvalidParameter.
    let bad_bounds = FrequencyDistributionSpec {
        binning_rule: FrequencyBinningRule::ExplicitWidth { width: 1.0 },
        first_bin_center: Some(10.0),
        last_bin_center: Some(5.0),
        ..FrequencyDistributionSpec::default()
    };
    assert!(matches!(compute_histogram(&[1.0, 2.0, 3.0], &bad_bounds), Err(StatsError::InvalidParameter { .. })));

    // Underflow and overflow accounting when explicit range is narrower than data.
    let narrow = FrequencyDistributionSpec {
        binning_rule: FrequencyBinningRule::ExplicitWidth { width: 2.0 },
        first_bin_center: Some(3.0),
        last_bin_center: Some(5.0),
        ..FrequencyDistributionSpec::default()
    };
    let narrow_res = compute_histogram(&[0.0, 1.0, 2.5, 3.5, 5.5, 9.0, 10.0], &narrow).expect("narrow bins");
    // Bins are [2, 4] and (4, 6]. Below 2: [0, 1] (2); in [2,4]: [2.5, 3.5] (2); in (4,6]: [5.5] (1); above 6: [9, 10] (2).
    assert_eq!(narrow_res.series[0].underflow_count, 2);
    assert_eq!(narrow_res.series[0].overflow_count, 2);
    assert_eq!(narrow_res.series[0].bins[0].count, 2);
    assert_eq!(narrow_res.series[0].bins[1].count, 1);
    assert_eq!(narrow_res.series[0].bins[0].cumulative_count, 4);
    assert_eq!(narrow_res.series[0].bins[1].cumulative_count, 5);
}

#[test]
fn result_sheet_pipeline_handles_multi_series_subcolumn_aggregation_and_exclusions() {
    let mut grp = GroupedTable::new(SubcolumnMode::RawReplicates(2), 2, 4).unwrap();
    grp.data_sets[0].title = String::from("Control");
    grp.data_sets[1].title = String::from("Treated");
    let mut sheet = DataSheet::new("grp-1", "Dose Assay", TableArchetype::Grouped(grp)).unwrap();
    let ctrl = [[1.0, 2.0], [3.0, 4.0], [5.0, 6.0], [7.0, 8.0]];
    let trt = [[2.0, 3.0], [4.0, 5.0], [6.0, 7.0], [8.0, 9.0]];
    for r in 0..4 {
        for sc in 0..2 {
            sheet.set_cell(CellCoord::new(r, 0, sc), Cell::number(ctrl[r][sc])).unwrap();
            sheet.set_cell(CellCoord::new(r, 1, sc), Cell::number(trt[r][sc])).unwrap();
        }
    }
    sheet.set_excluded(CellCoord::new(0, 0, 0), true).unwrap();

    // PooledGrandSample pools all active replicate cells (Control has 7, Treated has 8).
    let fd_pooled = FrequencyDistributionSpec {
        binning_rule: FrequencyBinningRule::ExplicitWidth { width: 2.0 },
        first_bin_center: Some(2.0),
        last_bin_center: Some(8.0),
        output_mode: FrequencyOutputMode::Percentages,
        overlay_gaussian: true,
        aggregation: SubcolumnAggregation::PooledGrandSample,
        create_histogram_graph: true,
    };
    let spec = AnalysisSpec::new("res-freq", "grp-1", AnalysisKind::FrequencyDistribution(fd_pooled)).unwrap();
    let res = run_analysis(&sheet, &spec).expect("run frequency distribution");
    assert_eq!(res.status, ResultStatus::UpToDate);
    assert!(res.validate().is_ok());
    assert_eq!(res.tabs.len(), 3);
    assert_eq!(res.fitted_curves.len(), 2);
    assert!(res.analyzable_data.is_some());
    let scalar_of = |r: &curvebook_doc::ResultSheet, key: &str, dsi: Option<usize>| -> Option<f64> {
        r.scalars.iter().find(|s| s.key == key && s.data_set_index == dsi).map(|s| s.value)
    };
    assert_eq!(scalar_of(&res, "Bin count", None), Some(4.0));
    assert_eq!(scalar_of(&res, "N", Some(0)), Some(7.0));
    assert_eq!(scalar_of(&res, "N", Some(1)), Some(8.0));

    // RowMeans collapses each row to 1 mean -> N = 4 per series.
    let fd_means = FrequencyDistributionSpec {
        aggregation: SubcolumnAggregation::RowMeans,
        output_mode: FrequencyOutputMode::CumulativeFrequency,
        overlay_gaussian: true,
        ..FrequencyDistributionSpec::default()
    };
    let spec_means = AnalysisSpec::new("res-freq-m", "grp-1", AnalysisKind::FrequencyDistribution(fd_means)).unwrap();
    let res_means = run_analysis(&sheet, &spec_means).expect("run row means");
    assert_eq!(scalar_of(&res_means, "N", Some(0)), Some(4.0));
    assert_eq!(scalar_of(&res_means, "N", Some(1)), Some(4.0));
    assert_eq!(res_means.fitted_curves[0].equation_id, "histogram_gaussian_cdf");

    // Pre-summarized Column table must be refused with RequiresRawReplicates.
    let sum_col = ColumnTable::new_with_subcolumns(ColumnDesignHint::PrecomputedError, SubcolumnMode::MeanSdN, 1, 2).unwrap();
    let sum_sheet = DataSheet::new("sum-1", "Summarized", TableArchetype::Column(sum_col)).unwrap();
    let spec_sum = AnalysisSpec::new("res-sum", "sum-1", AnalysisKind::FrequencyDistribution(FrequencyDistributionSpec::default())).unwrap();
    assert!(matches!(run_analysis(&sum_sheet, &spec_sum), Err(StatsError::RequiresRawReplicates)));

    // Multi-series shared edges check via compute_frequency_distribution.
    let multi =
        compute_frequency_distribution(&[(0, "A", &[1.0, 2.0, 3.0], 0), (1, "B", &[5.0, 6.0, 7.0], 0)], &FrequencyDistributionSpec::default())
            .unwrap();
    assert_eq!(multi.series.len(), 2);
    assert_eq!(multi.series[0].bins.len(), multi.series[1].bins.len());
    assert_close(multi.edges[0], 1.0, 1e-12, "multi min edge");
    assert_close(*multi.edges.last().unwrap(), 7.0, 1e-12, "multi max edge");
}

#[test]
fn explicit_width_half_open_bounds_avoid_ulp_underflow_and_overflow() {
    // 3 * 0.3 = 0.8999999999999999 < 0.9 and 0.9 - 3 * 0.3 = 1.11e-16 > 0.0 in IEEE-754 f64.
    // Every unbounded-end combination must cover [0.0, 0.9] cleanly with zero underflow/overflow.
    let values = [0.0, 0.3, 0.6, 0.9];
    for (label, first, last) in [
        ("lower bounded, upper unbounded", Some(0.15), None),
        ("lower unbounded, upper bounded", None, Some(0.75)),
        ("both ends unbounded", None, None),
        ("both ends bounded exact", Some(0.15), Some(0.75)),
    ] {
        let spec = FrequencyDistributionSpec {
            binning_rule: FrequencyBinningRule::ExplicitWidth { width: 0.3 },
            first_bin_center: first,
            last_bin_center: last,
            ..FrequencyDistributionSpec::default()
        };
        let res = compute_histogram(&values, &spec).unwrap_or_else(|e| panic!("{label}: {e}"));
        let s = &res.series[0];
        assert_eq!(s.underflow_count, 0, "{label}: unexpected underflow");
        assert_eq!(s.overflow_count, 0, "{label}: unexpected overflow");
        assert_eq!(s.bins.len(), 3, "{label}: expected 3 bins, got edges={:?}", res.edges);
        assert_eq!(res.edges[0], 0.0, "{label}: first edge must be 0.0");
        assert_eq!(res.edges[3], 0.9, "{label}: last edge must be 0.9");
        let counts: Vec<usize> = s.bins.iter().map(|b| b.count).collect();
        assert_eq!(counts, vec![2, 1, 1], "{label}: expected counts [2, 1, 1]");
    }
}

#[test]
fn regression_frequency_decimal_fuzz_small_scale_large_mag_and_accounting() {
    // N1-1: Decimal boundary 8.3 with e0 = 0.2 and width = 0.1 (edge[81] = 8.299999999999999)
    // must bin consistently into (8.2, 8.3] (index 80), not overflow into (8.3, 8.4].
    let spec_dec = FrequencyDistributionSpec {
        binning_rule: FrequencyBinningRule::ExplicitWidth { width: 0.1 },
        first_bin_center: Some(0.25),
        last_bin_center: Some(8.45),
        ..FrequencyDistributionSpec::default()
    };
    let dec_res = compute_histogram(&[0.2, 8.3, 8.4], &spec_dec).unwrap();
    assert_eq!(dec_res.series[0].bins[80].count, 1, "N1-1 value 8.3 must fall into right-closed bin (8.2, 8.3]");
    assert_eq!(dec_res.series[0].bins[81].count, 1, "N1-1 value 8.4 must fall into right-closed bin (8.3, 8.4]");

    // SM-11: Small-scale 1e-12 explicit width must not be distorted by a hardcoded 1.0 ulp_tol floor.
    let spec_tiny = FrequencyDistributionSpec {
        binning_rule: FrequencyBinningRule::ExplicitWidth { width: 1e-12 },
        first_bin_center: Some(0.5e-12),
        ..FrequencyDistributionSpec::default()
    };
    let tiny_res = compute_histogram(&[0.5e-12, 1.5e-12, 2.5e-12], &spec_tiny).unwrap();
    assert_eq!(tiny_res.series[0].bins.len(), 3);
    assert!(tiny_res.series[0].bins.iter().all(|b| b.count == 1));

    // SM-11: Large-magnitude auto-rule edges near 1e16 must remain strictly ascending with positive widths.
    let big_vals = [1e16, 1e16 + 2.0, 1e16 + 4.0, 1e16 + 6.0];
    let big_res = compute_histogram(&big_vals, &FrequencyDistributionSpec::default()).unwrap();
    assert!(big_res.edges.windows(2).all(|w| w[0] < w[1]), "auto edges must be strictly ascending: {:?}", big_res.edges);
    assert!(big_res.series[0].bins.iter().all(|b| b.width > 0.0));
    assert_eq!(big_res.series[0].bins.iter().map(|b| b.count).sum::<usize>(), 4);

    // SM-11 / SM-15: Sheet-level frequency distribution populates observation_accounting including
    // excluded cells from all-excluded empty columns.
    let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 3).unwrap();
    col.data_sets[0].cells[0][0] = Cell::number(1.0);
    col.data_sets[0].cells[1][0] = Cell::number(2.0);
    col.data_sets[0].cells[2][0] = Cell::excluded_number(3.0);
    col.data_sets[1].cells[0][0] = Cell::excluded_number(9.0);
    let ds = DataSheet::new("freq-acc", "Freq Acc", TableArchetype::Column(col)).unwrap();
    let sp = AnalysisSpec::new("res-freq-acc", "freq-acc", AnalysisKind::FrequencyDistribution(FrequencyDistributionSpec::default())).unwrap();
    let res = run_analysis(&ds, &sp).unwrap();
    let acc = res.observation_accounting.expect("SM-11 frequency distribution must populate observation_accounting");
    assert_eq!(acc.analyzed, 2);
    assert_eq!(acc.excluded_cells, 2, "must count excluded cells in both populated and all-excluded columns");

    // CB-1589: Large-offset narrow-width values (1e13 + 0..9, width 1) must not collapse into bin 0.
    let vals_1e13: Vec<f64> = (0..10).map(|i| 1e13 + (i as f64)).collect();
    let spec_1e13 =
        FrequencyDistributionSpec { binning_rule: FrequencyBinningRule::ExplicitWidth { width: 1.0 }, ..FrequencyDistributionSpec::default() };
    let hist_1e13 = compute_histogram(&vals_1e13, &spec_1e13).unwrap();
    let non_empty_bins = hist_1e13.series[0].bins.iter().filter(|b| b.count > 0).count();
    assert!(
        non_empty_bins >= 9,
        "CB-1589 1e13 + 0..9 with width 1 must populate distinct bins, got {non_empty_bins} non-empty bins: {:?}",
        hist_1e13.series[0].bins
    );
    assert_eq!(hist_1e13.series[0].bins.iter().map(|b| b.count).sum::<usize>(), 10);

    // Small-scale bin widths must format adaptively in footnotes and checklist (never collapsing to 0.000000 / 0.0000).
    let mut small_col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, 5).unwrap();
    for (i, &v) in [1e-9, 2e-9, 3e-9, 4e-9, 5e-9].iter().enumerate() {
        small_col.data_sets[0].cells[i][0] = Cell::number(v);
    }
    let ds_small = DataSheet::new("freq-tiny", "Freq Tiny", TableArchetype::Column(small_col)).unwrap();
    let sp_small =
        AnalysisSpec::new("res-freq-tiny", "freq-tiny", AnalysisKind::FrequencyDistribution(FrequencyDistributionSpec::default())).unwrap();
    let res_small = run_analysis(&ds_small, &sp_small).unwrap();
    let main_tab = res_small.tabs.iter().find(|t| t.id == "freq-distribution").expect("freq-distribution tab");
    let width_fn = main_tab.footnotes.iter().find(|f| f.contains("uniform bins of width")).expect("bin width footnote");
    assert!(!width_fn.contains("0.000000"), "small-scale bin width footnote must not collapse to zero: {width_fn}");
    assert!(width_fn.contains("e-"), "small-scale bin width footnote must use scientific notation: {width_fn}");
    let bin_item = res_small.checklist.iter().find(|c| c.assumption == "Binning rule").expect("binning rule checklist");
    let bin_metric = bin_item.diagnostic_metric.as_deref().unwrap_or("");
    assert!(!bin_metric.contains("0.0000"), "small-scale bin width checklist must not collapse to zero: {bin_metric}");
    assert!(bin_metric.contains("e-"), "small-scale bin width checklist must use scientific notation: {bin_metric}");
}
