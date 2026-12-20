//! D1 oracles, algebraic invariants, bootstrap-*t* checks, and edge cases for R26.13
//! (Trimmed means, Winsorized variance, unpaired/paired Yuen tests, and heteroscedastic
//! one-way ANOVA on trimmed means).

use curvebook_doc::analysis::AlternativeHypothesis;
use curvebook_doc::{
    AnalysisKind, AnalysisSpec, BootstrapCiMethod, BootstrapCiSpec, Cell, ColumnDesignHint, ColumnTable, DataSheet, DescriptiveMetricVisibility,
    DescriptiveSpec, OneWayAnovaSpec, OneWayMethod, PairedTrimmedEstimand, TableArchetype, TwoGroupMethod, TwoGroupSpec,
};
use curvebook_math::ConfidenceLevel;
use curvebook_stats::anova::{trimmed_means_one_way_anova, unequal_variance_one_way_anova};
use curvebook_stats::bootstrap::{bootstrap_yuen_paired_studentized_t, bootstrap_yuen_unpaired_studentized_t};
use curvebook_stats::column::summarize_trimmed_mean;
use curvebook_stats::multiplicity::GroupComparisonInput;
use curvebook_stats::two_group::{paired_t_test_with_alternative, welch_t_test_with_alternative, yuen_paired_test, yuen_unpaired_test};
use curvebook_stats::{StatsError, run_analysis};
use curvebook_testkit::assert_approx_eq;
use curvebook_testkit::oracle::CaseFile;

fn load_oracles() -> CaseFile {
    CaseFile::from_json_str("trimmed_yuen_oracles.json", include_str!("../oracles/trimmed_yuen_oracles.json")).unwrap()
}

fn column_sheet(cols: &[(&str, &[f64])]) -> DataSheet {
    let max_rows = cols.iter().map(|(_, v)| v.len()).max().unwrap_or(1);
    let mut table = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, cols.len(), max_rows).unwrap();
    for (i, (title, vals)) in cols.iter().enumerate() {
        table.data_sets[i].title = (*title).to_owned();
        for (r, &v) in vals.iter().enumerate() {
            table.data_sets[i].cells[r][0] = Cell::number(v);
        }
    }
    DataSheet::new("d1", "Trimmed Data", TableArchetype::Column(table)).unwrap()
}

#[test]
fn d1_oracles_match_scipy_and_wilcox_2017() {
    let oracles = load_oracles();

    // 1. Column trimmed mean + Winsorized variance + Tukey-McLaughlin (1963) SE
    let c1 = oracles.case("column_trimmed_mean_20pct").unwrap();
    let x = c1.input_f64_vec(&oracles.file, "x").unwrap();
    let trim = c1.input_f64(&oracles.file, "trim_proportion").unwrap();
    let tm = summarize_trimmed_mean(&x, trim, ConfidenceLevel::DEFAULT_95).unwrap();
    assert_eq!(tm.trimmed_per_tail, 2);
    assert_eq!(tm.effective_n, 6);
    let (ci_lo, ci_hi) = tm.trimmed_mean_ci.unwrap();
    oracles.assert_case(
        "column_trimmed_mean_20pct",
        &[
            ("trimmed_mean", tm.trimmed_mean.into()),
            ("winsorized_variance", tm.winsorized_variance.unwrap().into()),
            ("winsorized_sd", tm.winsorized_sd.unwrap().into()),
            ("trimmed_se", tm.trimmed_se.unwrap().into()),
            ("ci_lo", ci_lo.into()),
            ("ci_hi", ci_hi.into()),
        ],
    );

    // 2. Unpaired Yuen's test (20% trim) vs scipy.stats.ttest_ind(equal_var=False, trim=0.20)
    let c2 = oracles.case("yuen_unpaired_20pct_scipy").unwrap();
    let a = c2.input_f64_vec(&oracles.file, "a").unwrap();
    let b = c2.input_f64_vec(&oracles.file, "b").unwrap();
    let trim2 = c2.input_f64(&oracles.file, "trim_proportion").unwrap();
    let y2 = yuen_unpaired_test(&a, &b, trim2, AlternativeHypothesis::TwoSided, ConfidenceLevel::DEFAULT_95).unwrap();
    let y2_gt = yuen_unpaired_test(&a, &b, trim2, AlternativeHypothesis::Greater, ConfidenceLevel::DEFAULT_95).unwrap();
    let y2_lt = yuen_unpaired_test(&a, &b, trim2, AlternativeHypothesis::Less, ConfidenceLevel::DEFAULT_95).unwrap();
    oracles.assert_case(
        "yuen_unpaired_20pct_scipy",
        &[
            ("t_statistic", y2.t_statistic.into()),
            ("df", y2.df.into()),
            ("p_two_sided", y2.p_value.into()),
            ("p_greater", y2_gt.p_value.into()),
            ("p_less", y2_lt.p_value.into()),
            ("ci_lo", y2.ci.0.into()),
            ("ci_hi", y2.ci.1.into()),
        ],
    );
    assert_approx_eq(y2_gt.p_value + y2_lt.p_value, 1.0, 1e-12, 1e-12, "p_greater + p_less == 1");

    // 3. Unpaired Yuen at 0% trim matches scipy Welch t-test
    let y0 = yuen_unpaired_test(&a, &b, 0.0, AlternativeHypothesis::TwoSided, ConfidenceLevel::DEFAULT_95).unwrap();
    oracles.assert_case(
        "yuen_unpaired_0pct_matches_welch",
        &[
            ("t_statistic", y0.t_statistic.into()),
            ("df", y0.df.into()),
            ("p_two_sided", y0.p_value.into()),
            ("ci_lo", y0.ci.0.into()),
            ("ci_hi", y0.ci.1.into()),
        ],
    );

    // 4. Paired Yuen — WithinPairDifferences
    let c4 = oracles.case("yuen_paired_within_pair_diff_20pct").unwrap();
    let px = c4.input_f64_vec(&oracles.file, "x").unwrap();
    let py = c4.input_f64_vec(&oracles.file, "y").unwrap();
    let p_diff =
        yuen_paired_test(&px, &py, 0.20, PairedTrimmedEstimand::WithinPairDifferences, AlternativeHypothesis::TwoSided, ConfidenceLevel::DEFAULT_95)
            .unwrap();
    oracles.assert_case(
        "yuen_paired_within_pair_diff_20pct",
        &[
            ("estimate", p_diff.estimate.into()),
            ("se_estimate", p_diff.se_estimate.into()),
            ("t_statistic", p_diff.t_statistic.into()),
            ("df", p_diff.df.into()),
            ("p_two_sided", p_diff.p_value.into()),
            ("ci_lo", p_diff.ci.0.into()),
            ("ci_hi", p_diff.ci.1.into()),
        ],
    );

    // 5. Paired Yuen — MarginalTrimmedMeans
    let p_marg =
        yuen_paired_test(&px, &py, 0.20, PairedTrimmedEstimand::MarginalTrimmedMeans, AlternativeHypothesis::TwoSided, ConfidenceLevel::DEFAULT_95)
            .unwrap();
    oracles.assert_case(
        "yuen_paired_marginal_trimmed_means_20pct",
        &[
            ("estimate", p_marg.estimate.into()),
            ("se_estimate", p_marg.se_estimate.into()),
            ("t_statistic", p_marg.t_statistic.into()),
            ("df", p_marg.df.into()),
            ("p_two_sided", p_marg.p_value.into()),
            ("ci_lo", p_marg.ci.0.into()),
            ("ci_hi", p_marg.ci.1.into()),
        ],
    );
    // Both estimands are genuinely distinct on non-monotone asymmetric paired data
    let asym_x = [1.0, 2.5, 3.1, 4.8, 5.2, 6.9, 7.3, 8.8, 9.1, 50.0];
    let asym_y = [50.0, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0];
    let asym_diff = yuen_paired_test(
        &asym_x,
        &asym_y,
        0.20,
        PairedTrimmedEstimand::WithinPairDifferences,
        AlternativeHypothesis::TwoSided,
        ConfidenceLevel::DEFAULT_95,
    )
    .unwrap();
    let asym_marg = yuen_paired_test(
        &asym_x,
        &asym_y,
        0.20,
        PairedTrimmedEstimand::MarginalTrimmedMeans,
        AlternativeHypothesis::TwoSided,
        ConfidenceLevel::DEFAULT_95,
    )
    .unwrap();
    assert!((asym_diff.estimate - asym_marg.estimate).abs() > 0.5);

    // 6. Heteroscedastic one-way ANOVA on trimmed means (Wilcox 2017 §7.1)
    let c6 = oracles.case("trimmed_means_one_way_anova_20pct").unwrap();
    let g1 = c6.input_f64_vec(&oracles.file, "g1").unwrap();
    let g2 = c6.input_f64_vec(&oracles.file, "g2").unwrap();
    let g3 = c6.input_f64_vec(&oracles.file, "g3").unwrap();
    let anova = trimmed_means_one_way_anova(&[&g1, &g2, &g3], 0.20).unwrap();
    oracles.assert_case(
        "trimmed_means_one_way_anova_20pct",
        &[
            ("f_statistic", anova.f_statistic.into()),
            ("df1", anova.df1.into()),
            ("df2", anova.df2.into()),
            ("p_value", anova.p_value.into()),
            ("grand_weighted_trimmed_mean", anova.grand_weighted_trimmed_mean.into()),
        ],
    );
}

#[test]
fn zero_trim_reproduces_welch_paired_t_and_welch_anova_and_j2_matches_yuen() {
    let a = [1.2, 2.3, 2.9, 3.1, 3.5, 4.0, 4.2, 4.8, 5.1, 18.5];
    let b = [2.0, 2.5, 3.0, 3.2, 3.8, 4.1, 4.5, 5.0, 6.2, 7.0, 25.0, 30.0];

    for alt in [AlternativeHypothesis::TwoSided, AlternativeHypothesis::Greater, AlternativeHypothesis::Less] {
        let y0 = yuen_unpaired_test(&a, &b, 0.0, alt, ConfidenceLevel::DEFAULT_95).unwrap();
        let w = welch_t_test_with_alternative(&a, &b, alt, ConfidenceLevel::DEFAULT_95).unwrap();
        assert_approx_eq(y0.difference, w.difference, 1e-12, 1e-12, "0% trim diff == Welch");
        assert_approx_eq(y0.se_difference, w.se_difference, 1e-12, 1e-12, "0% trim se == Welch");
        assert_approx_eq(y0.t_statistic, w.t_statistic, 1e-12, 1e-12, "0% trim t == Welch");
        assert_approx_eq(y0.df, w.df, 1e-12, 1e-12, "0% trim df == Welch");
        assert_approx_eq(y0.p_value, w.p_value, 1e-12, 1e-12, "0% trim p == Welch");
        if w.ci.0.is_finite() {
            assert_approx_eq(y0.ci.0, w.ci.0, 1e-11, 1e-11, "0% trim ci_lo == Welch");
        }
        if w.ci.1.is_finite() {
            assert_approx_eq(y0.ci.1, w.ci.1, 1e-11, 1e-11, "0% trim ci_hi == Welch");
        }
    }

    // Paired 0% trim reproduces paired Student t-test for BOTH estimands
    let px = [10.2, 12.1, 11.5, 13.0, 14.2, 15.1, 16.0, 17.5, 18.2, 45.0];
    let py = [9.5, 11.0, 10.8, 12.2, 13.0, 14.0, 14.2, 15.5, 16.1, 17.0];
    let pt = paired_t_test_with_alternative(&px, &py, AlternativeHypothesis::TwoSided, ConfidenceLevel::DEFAULT_95).unwrap();
    for est in [PairedTrimmedEstimand::WithinPairDifferences, PairedTrimmedEstimand::MarginalTrimmedMeans] {
        let py0 = yuen_paired_test(&px, &py, 0.0, est, AlternativeHypothesis::TwoSided, ConfidenceLevel::DEFAULT_95).unwrap();
        assert_approx_eq(py0.estimate, pt.mean_of_differences, 1e-12, 1e-12, "0% trim paired est");
        assert_approx_eq(py0.se_estimate, pt.sem_of_differences, 1e-12, 1e-12, "0% trim paired se");
        assert_approx_eq(py0.t_statistic, pt.t_statistic, 1e-12, 1e-12, "0% trim paired t");
        assert_approx_eq(py0.df, pt.df, 1e-12, 1e-12, "0% trim paired df");
        assert_approx_eq(py0.p_value, pt.p_value, 1e-12, 1e-12, "0% trim paired p");
    }

    // J = 2 trimmed-means ANOVA reduces identically to two-sided unpaired Yuen (F_t = T_y^2, df2 = nu_y)
    let y20 = yuen_unpaired_test(&a, &b, 0.20, AlternativeHypothesis::TwoSided, ConfidenceLevel::DEFAULT_95).unwrap();
    let a20 = trimmed_means_one_way_anova(&[&a, &b], 0.20).unwrap();
    assert_approx_eq(a20.f_statistic, y20.t_statistic * y20.t_statistic, 1e-12, 1e-12, "J=2 F_t == T_y^2");
    assert_approx_eq(a20.df1, 1.0, 1e-12, 1e-12, "J=2 df1 == 1");
    assert_approx_eq(a20.df2, y20.df, 1e-12, 1e-12, "J=2 df2 == nu_y");
    assert_approx_eq(a20.p_value, y20.p_value, 1e-11, 1e-11, "J=2 p == Yuen p");

    // 0% trim one-way ANOVA matches Welch's unequal-variance ANOVA
    let g3 = [4.0, 5.5, 6.2, 7.1, 8.8, 9.4, 11.0, 13.5];
    let tr0 = trimmed_means_one_way_anova(&[&a, &b, &g3], 0.0).unwrap();
    let summaries: Vec<GroupComparisonInput> = [&a[..], &b[..], &g3[..]]
        .iter()
        .enumerate()
        .map(|(i, grp)| {
            let m = curvebook_math::sum::SummaryMoments::from_slice(grp).unwrap();
            GroupComparisonInput { index: i, label: format!("G{i}"), n: grp.len() as f64, mean: m.mean, sd: m.sample_sd().unwrap() }
        })
        .collect();
    let welch = unequal_variance_one_way_anova(&summaries).unwrap();
    assert_approx_eq(tr0.f_statistic, welch.welch_w, 1e-12, 1e-12, "0% trim ANOVA F == Welch W");
    assert_approx_eq(tr0.df1, welch.welch_df1, 1e-12, 1e-12, "0% trim ANOVA df1 == Welch df1");
    assert_approx_eq(tr0.df2, welch.welch_df2, 1e-12, 1e-12, "0% trim ANOVA df2 == Welch df2");
    assert_approx_eq(tr0.p_value, welch.welch_p, 1e-11, 1e-11, "0% trim ANOVA p == Welch p");
}

#[test]
fn d1_edge_cases_and_studentized_bootstrap_t() {
    let a = [1.2, 2.3, 2.9, 3.1, 3.5, 4.0, 4.2, 4.8, 5.1, 18.5];
    let b = [2.0, 2.5, 3.0, 3.2, 3.8, 4.1, 4.5, 5.0, 6.2, 7.0];

    // Invalid trim proportions
    for bad_trim in [-0.01, 0.5, 0.75, f64::NAN, f64::INFINITY] {
        assert!(matches!(
            summarize_trimmed_mean(&a, bad_trim, ConfidenceLevel::DEFAULT_95),
            Err(StatsError::InvalidParameter { name: "trim_proportion", .. })
        ));
        assert!(matches!(
            yuen_unpaired_test(&a, &b, bad_trim, AlternativeHypothesis::TwoSided, ConfidenceLevel::DEFAULT_95),
            Err(StatsError::InvalidParameter { name: "trim_proportion", .. })
        ));
        assert!(matches!(trimmed_means_one_way_anova(&[&a, &b], bad_trim), Err(StatsError::InvalidParameter { name: "trim_proportion", .. })));
    }

    // Empty, NaN, +/-Inf
    assert!(matches!(summarize_trimmed_mean(&[], 0.2, ConfidenceLevel::DEFAULT_95), Err(StatsError::EmptyInput)));
    assert!(summarize_trimmed_mean(&[1.0, f64::NAN, 3.0, 4.0, 5.0], 0.2, ConfidenceLevel::DEFAULT_95).is_err());
    assert!(summarize_trimmed_mean(&[1.0, f64::INFINITY, 3.0, 4.0, 5.0], 0.2, ConfidenceLevel::DEFAULT_95).is_err());
    assert!(summarize_trimmed_mean(&[1.0, f64::NEG_INFINITY, 3.0, 4.0, 5.0], 0.2, ConfidenceLevel::DEFAULT_95).is_err());

    // Too few values left after trimming (n=3, trim=0.40 => g=1, h=1 < 2)
    assert!(matches!(
        yuen_unpaired_test(&[1.0, 2.0, 3.0], &b, 0.40, AlternativeHypothesis::TwoSided, ConfidenceLevel::DEFAULT_95),
        Err(StatsError::InsufficientSampleSize { required: 2, actual: 1, .. })
    ));
    assert!(matches!(
        yuen_paired_test(
            &[1.0, 2.0, 3.0],
            &[1.5, 2.5, 3.5],
            0.40,
            PairedTrimmedEstimand::WithinPairDifferences,
            AlternativeHypothesis::TwoSided,
            ConfidenceLevel::DEFAULT_95
        ),
        Err(StatsError::InsufficientSampleSize { required: 2, actual: 1, .. })
    ));
    assert!(matches!(
        trimmed_means_one_way_anova(&[&[1.0, 2.0, 3.0], &b], 0.40),
        Err(StatsError::InsufficientSampleSize { required: 2, actual: 1, .. })
    ));

    // Zero Winsorized variance (all inner values tied after trimming)
    let flat_inner = [0.0, 5.0, 5.0, 5.0, 5.0, 5.0, 5.0, 100.0];
    assert!(matches!(
        yuen_unpaired_test(&flat_inner, &flat_inner, 0.20, AlternativeHypothesis::TwoSided, ConfidenceLevel::DEFAULT_95),
        Err(StatsError::ZeroVariance { .. })
    ));
    assert!(matches!(trimmed_means_one_way_anova(&[&flat_inner, &b], 0.20), Err(StatsError::ZeroVariance { .. })));

    // Heavy ties with non-zero Winsorized spread work cleanly
    let ties_a = [1.0, 2.0, 2.0, 2.0, 3.0, 3.0, 4.0, 4.0, 5.0, 50.0];
    let ties_b = [2.0, 3.0, 3.0, 3.0, 4.0, 4.0, 5.0, 5.0, 6.0, 60.0];
    let ties_res = yuen_unpaired_test(&ties_a, &ties_b, 0.20, AlternativeHypothesis::TwoSided, ConfidenceLevel::DEFAULT_95).unwrap();
    assert!(ties_res.p_value.is_finite() && (0.0..=1.0).contains(&ties_res.p_value));

    // Studentized bootstrap-t determinism & validity (unpaired + both paired estimands)
    let boot_spec = BootstrapCiSpec { method: BootstrapCiMethod::Bca, resamples: 2_000, seed: 42 };
    let b1 = bootstrap_yuen_unpaired_studentized_t(&a, &b, 0.20, ConfidenceLevel::DEFAULT_95, boot_spec).unwrap();
    let b2 = bootstrap_yuen_unpaired_studentized_t(&a, &b, 0.20, ConfidenceLevel::DEFAULT_95, boot_spec).unwrap();
    assert_eq!(b1, b2);
    assert!(b1.lower < b1.estimate && b1.estimate < b1.upper);

    let asym_x = [1.0, 2.5, 3.1, 4.8, 5.2, 6.9, 7.3, 8.8, 9.1, 50.0];
    let asym_y = [50.0, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0];
    let bp_diff = bootstrap_yuen_paired_studentized_t(
        &asym_x,
        &asym_y,
        0.20,
        PairedTrimmedEstimand::WithinPairDifferences,
        ConfidenceLevel::DEFAULT_95,
        boot_spec,
    )
    .unwrap();
    let bp_marg = bootstrap_yuen_paired_studentized_t(
        &asym_x,
        &asym_y,
        0.20,
        PairedTrimmedEstimand::MarginalTrimmedMeans,
        ConfidenceLevel::DEFAULT_95,
        boot_spec,
    )
    .unwrap();
    assert!(bp_diff.lower < bp_diff.estimate && bp_diff.estimate < bp_diff.upper);
    assert!(bp_marg.lower < bp_marg.estimate && bp_marg.estimate < bp_marg.upper);
    assert!((bp_diff.estimate - bp_marg.estimate).abs() > 0.5);
}

#[test]
fn result_sheets_emit_trimmed_rows_and_preserve_default_descriptive_output() {
    let a = [1.2, 2.3, 2.9, 3.1, 3.5, 4.0, 4.2, 4.8, 5.1, 18.5];
    let b = [2.0, 2.5, 3.0, 3.2, 3.8, 4.1, 4.5, 5.0, 6.2, 7.0];
    let c = [5.0, 5.5, 6.0, 6.8, 7.2, 7.9, 8.5, 9.0, 9.8, 40.0];
    let ds = column_sheet(&[("Control", &a), ("Treated", &b), ("HighDose", &c)]);

    // Default DescriptiveSpec does NOT emit trimmed mean rows
    let default_spec = AnalysisSpec::new("r0", "d1", AnalysisKind::DescriptiveStats(DescriptiveSpec::default())).unwrap();
    let default_desc = run_analysis(&ds, &default_spec).unwrap();
    let default_tab = default_desc.tabs.iter().find(|t| t.id == "desc-summary").unwrap();
    assert!(!default_tab.row_labels.iter().any(|l| l.contains("Trimmed mean")));

    // Opt-in DescriptiveSpec emits trimmed mean + Winsorized SD + count trimmed per tail
    let opt_in = DescriptiveSpec {
        visible_metrics: DescriptiveMetricVisibility { trimmed_mean: true, ..DescriptiveMetricVisibility::default() },
        trim_proportion: 0.20,
        ..DescriptiveSpec::default()
    };
    let trimmed_spec = AnalysisSpec::new("r1", "d1", AnalysisKind::DescriptiveStats(opt_in)).unwrap();
    let trimmed_desc = run_analysis(&ds, &trimmed_spec).unwrap();
    let trimmed_tab = trimmed_desc.tabs.iter().find(|t| t.id == "desc-summary").unwrap();
    assert!(trimmed_tab.row_labels.iter().any(|l| l.contains("Trimmed mean")));
    assert!(trimmed_tab.row_labels.iter().any(|l| l == "Winsorized variance"));
    assert!(trimmed_tab.row_labels.iter().any(|l| l == "Std. Error of Trimmed mean"));
    assert!(trimmed_tab.row_labels.iter().any(|l| l == "Values trimmed per tail"));

    // Unpaired Yuen + studentized bootstrap-t
    let yuen_spec = TwoGroupSpec {
        method: TwoGroupMethod::YuenT,
        trim_proportion: 0.20,
        bootstrap_ci: Some(BootstrapCiSpec { method: BootstrapCiMethod::Bca, resamples: 1_000, seed: 7 }),
        ..TwoGroupSpec::default()
    };
    let yuen_analysis = AnalysisSpec::new("r2", "d1", AnalysisKind::TwoGroupComparison(yuen_spec)).unwrap();
    let yuen_res = run_analysis(&ds, &yuen_analysis).unwrap();
    assert!(yuen_res.tabs.iter().any(|t| t.id == "yuen-t"));
    assert!(yuen_res.tabs.iter().any(|t| t.id == "bootstrap-ci"));
    assert!(yuen_res.scalars.iter().any(|s| s.key == "BootstrapTrimmedDiffLower"));

    // Trimmed-means one-way ANOVA
    let anova_spec = OneWayAnovaSpec { method: OneWayMethod::TrimmedMeansAnova, trim_proportion: 0.20, ..OneWayAnovaSpec::default() };
    let anova_analysis = AnalysisSpec::new("r3", "d1", AnalysisKind::OneWayAnova(anova_spec)).unwrap();
    let anova_res = run_analysis(&ds, &anova_analysis).unwrap();
    assert!(anova_res.tabs.iter().any(|t| t.id == "trimmed-means-anova"));
    assert!(anova_res.tabs.iter().any(|t| t.id == "trimmed-group-summaries"));

    // HV-119: One-sided unpaired and paired Yuen t test sheets label CIs as one-sided and append directional-CI footnote.
    for (method, tab_id) in [(TwoGroupMethod::YuenT, "yuen-t"), (TwoGroupMethod::PairedYuenT, "paired-yuen-t")] {
        for alt in [AlternativeHypothesis::Greater, AlternativeHypothesis::Less] {
            let spec = AnalysisSpec::new(
                "r-yuen-1s",
                "d1",
                AnalysisKind::TwoGroupComparison(TwoGroupSpec { method, alternative: Some(alt), trim_proportion: 0.20, ..TwoGroupSpec::default() }),
            )
            .unwrap();
            let res = run_analysis(&ds, &spec).unwrap();
            let tab = res.tabs.iter().find(|t| t.id == tab_id).expect("yuen tab");
            assert!(
                tab.row_labels.iter().any(|l| l.starts_with("One-sided 95% CI")),
                "{method:?} {alt:?} missing One-sided CI label: {:?}",
                tab.row_labels
            );
            assert!(
                tab.footnotes
                    .iter()
                    .any(|f| f.contains("Evaluated for the pre-specified directional alternative") && f.contains("excludes 0 iff P < alpha")),
                "{method:?} {alt:?} missing directional-CI footnote: {:?}",
                tab.footnotes
            );
        }
    }
}
