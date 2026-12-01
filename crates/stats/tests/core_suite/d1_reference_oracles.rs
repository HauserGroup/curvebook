#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Decision D1 Numerical Verification Oracle Suite for `curvebook-stats`.
//!
//! Reference provenance (zero competitor suite fixtures or proprietary text):
//! - **NIST StRD (`corpus/nist-strd` & `curvebook-testkit`):** Univariate (`univ`, 9 files +
//!   5 offline stiff benchmarks), One-Way ANOVA (`anova`, 11 files + offline stiff benchmarks),
//!   and Linear Least-Squares (`lls`, 11 files + offline stiff benchmarks).
//! - **Published analytical literature:** Royston (1992, 1995) AS R94 Shapiro-Wilk algorithm
//!   (verified below against R 4.5.2 skewed `n = 25` `W = 0.81195` and `n = 3..5` benchmarks),
//!   Zar *Biostatistical Analysis* ANOVA/Dunn/Friedman,
//!   Dunnett (1955/1964), Benjamini, Krieger & Yekutieli (2006) two-stage adaptive FDR,
//!   Motulsky & Brown (2006) ROUT, Baptista & Pike (1977), Koopman (1984), Newcombe (1998),
//!   DeLong et al. (1988), Hanley & McNeil (1982), Brookmeyer & Crowley (1982).
//! - **Open-source black-box statistical reference (`D1`):** Generated on `2026-11-13` using
//!   `R version 4.5.2 (2025-10-31)` with base `stats 4.5.2`, `survival 3.8.3`, and `nlme 3.1.168`.

use curvebook_doc::{
    AnalysisKind, AnalysisSpec, Cell, ColumnDesignHint, ColumnTable, ConfidenceLevel, ContingencyMethod, ContingencySpec, ContingencyTable,
    CoxTieMethod, DataSheet, DescriptiveSpec, FactorialAnovaSpec, FactorialComparisonFamilyMode, GlmFamily, GlmSpec, GroupedTable,
    LinearRegressionSpec, MultipleVariablesTable, MultiplicityMethod, MultiplicitySpec, MultivariateSpec, NestedAnalysisSpec, NestedTable,
    OneWayAnovaSpec, OneWayMethod, RepeatedMeasuresDesign, ResultCell, ResultTabKind, RocCiMethod, RocSpec, SubcolumnMode, SumOfSquaresType,
    SummarizedPoint, SurvivalAnalysisSpec, SurvivalObservation, SurvivalStatus, SurvivalTable, TableArchetype, TwoGroupSpec,
};
use curvebook_math::DenseMatrix;
use curvebook_math::dist::{
    dunnett_two_sided_crit_loadings, dunnett_two_sided_p_loadings, max_studentized_range_sf, norm_two_sided_p, student_t_two_sided_isf,
    student_t_two_sided_p,
};
use curvebook_stats::anova::{
    FactorialObservations, KruskalWallisPMethod, compute_anova_effect_sizes, fit_factorial_anova, fit_random_intercept_reml, fit_rm_two_way_anova,
    friedman_test, kruskal_wallis_test, kruskal_wallis_test_with_method, nested_one_way_anova, ordinary_one_way_anova, ordinary_one_way_from_summary,
    rm_one_way_anova, unequal_variance_one_way_anova, variance_homogeneity_tests,
};
use curvebook_stats::categorical::{
    KappaWeighting, analyze_2x2_ratios, analyze_contingency, baptista_pike_or_ci, clopper_pearson_ci, cochran_armitage_trend, cohens_kappa,
    fisher_exact_2x2, fisher_exact_rxc, fleiss_kappa, koopman_rr_ci, mcnemar_test, wilson_score_ci,
};
use curvebook_stats::column::{
    anderson_darling, dagostino_pearson_k2, exact_binomial_median_ci, grubbs_outliers, lilliefors_ks, normality_battery, one_sample_t_test,
    one_sample_wilcoxon, rout_outliers, shapiro_wilk, summarize_column, summarize_pre_summarized_points,
};
use curvebook_stats::multiplicity::{
    GroupComparisonInput, MultiplicityProcedure, adjust_benjamini_hochberg, adjust_benjamini_yekutieli, adjust_bonferroni, adjust_holm_bonferroni,
    adjust_holm_sidak, adjust_sidak, adjust_two_stage_bky, compare_dunn_ranks, compare_groups_with_procedure, linear_trend_test,
};
use curvebook_stats::multivariate::{
    LinkageMethod, correlation_matrix, hierarchical_clustering, kendall_tau_b, kmeans_pp, pca_analysis, pearson_correlation, spearman_correlation,
};
use curvebook_stats::regression::{multiple_linear_regression, multiple_logistic_regression, multiple_poisson_regression};
use curvebook_stats::roc::{compare_roc_delong_paired, compare_roc_unpaired, roc_curve_analysis};
use curvebook_stats::survival::{
    CoxSubject, compare_survival_curves, cox_ph_regression, kaplan_meier_curve, log_rank_trend_test, two_cohort_hazard_ratio,
};
use curvebook_stats::two_group::{
    MannWhitneyPMethod, bland_altman, f_test_variances, ks_two_sample, levene_variance_test, lognormal_unpaired_t_test, mann_whitney_u,
    mann_whitney_u_with_method, multiple_row_t_tests, paired_t_test, ratio_paired_t_test, unpaired_t_test, welch_t_test, wilcoxon_matched_pairs,
};
use curvebook_stats::{StatsError, run_analysis};
use curvebook_testkit::nist_strd::{
    all_offline_anova_benchmarks, all_offline_linear_regression_benchmarks, all_offline_univariate_benchmarks, corpus_available,
    default_nist_strd_dir, load_corpus_anova_all, load_corpus_linear_all, load_corpus_univariate_all,
};
use curvebook_testkit::{assert_approx_eq, assert_lre_at_least, oracle_univariate_f64};

/// The cached NIST StRD corpus (`corpus/nist-strd`, gitignored, `cargo xtask corpus --fetch`), or
/// `None` when it is absent so offline runs and CI still exercise the generated benchmarks.
/// `CURVEBOOK_REQUIRE_CORPUS=1` turns a missing corpus into a failure.
fn require_corpus_dir() -> Option<std::path::PathBuf> {
    let dir = default_nist_strd_dir();
    if corpus_available(&dir) {
        return Some(dir);
    }
    assert!(
        std::env::var_os("CURVEBOOK_REQUIRE_CORPUS").is_none_or(|v| v != "1"),
        "CURVEBOOK_REQUIRE_CORPUS=1 set, but NIST StRD corpus is missing or incomplete at {}",
        dir.display()
    );
    None
}

fn conf_95() -> ConfidenceLevel {
    ConfidenceLevel::DEFAULT_95
}

fn scalar_val(sheet: &curvebook_doc::ResultSheet, key: &str) -> f64 {
    sheet.scalars.iter().find(|s| s.key == key).map(|s| s.value).unwrap_or_else(|| panic!("missing scalar `{key}`"))
}

// ============================================================================
// 1. NIST StRD Univariate + Descriptive Moments + Median CI + Exclusions
// ============================================================================

#[test]
fn oracle_nist_strd_univariate_all_and_offline_stiff() {
    for ds in all_offline_univariate_benchmarks() {
        let summary = summarize_column(&ds.name, &ds.values, 0, conf_95(), None).unwrap();
        let (o_mean, o_sd, _) = oracle_univariate_f64(&ds.values);
        let min_sd_lre = match ds.name.as_str() {
            "NumAcc4" => 8.0,
            "NumAcc3" => 9.2,
            _ => 10.0,
        };
        assert_lre_at_least(summary.mean, ds.certified_mean, 12.0, &format!("offline {} mean", ds.name));
        assert_lre_at_least(summary.sd.unwrap(), ds.certified_sd, min_sd_lre, &format!("offline {} sd", ds.name));
        assert_lre_at_least(summary.mean, o_mean, 12.0, &format!("dd {} mean", ds.name));
        assert_lre_at_least(summary.sd.unwrap(), o_sd, 14.0, &format!("dd {} sd", ds.name));
    }

    let Some(dir) = require_corpus_dir() else {
        return;
    };
    let univ = load_corpus_univariate_all(&dir).unwrap();
    assert_eq!(univ.len(), 9);
    for ds in univ {
        let summary = summarize_column(&ds.name, &ds.values, 0, conf_95(), None).unwrap();
        let min_lre = match ds.name.as_str() {
            "NumAcc4" => 8.0,
            "NumAcc3" => 9.2,
            _ => 13.0,
        };
        assert_lre_at_least(summary.mean, ds.certified_mean, 13.0, &format!("corpus {} mean", ds.name));
        let sd = summary.sd.unwrap();
        assert_lre_at_least(sd, ds.certified_sd, min_lre, &format!("corpus {} sd", ds.name));
        let n_f = ds.values.len() as f64;
        assert_approx_eq(summary.sem.unwrap(), sd / n_f.sqrt(), 1e-14, 1e-12, "sem");
    }
}

#[test]
fn oracle_descriptive_quantiles_ratios_median_ci_and_exclusions() {
    // Values: [2, 4, 4, 8, 16, 32] -> n=6, sum=66, mean=11
    let vals = [2.0, 4.0, 4.0, 8.0, 16.0, 32.0];
    let s = summarize_column("Sample", &vals, 2, conf_95(), Some(90.0)).unwrap();
    assert_eq!(s.n, 6);
    assert_eq!(s.excluded_count, 2);
    assert_approx_eq(s.min, 2.0, 1e-15, 0.0, "min");
    assert_approx_eq(s.max, 32.0, 1e-15, 0.0, "max");
    assert_approx_eq(s.sum, 66.0, 1e-14, 0.0, "sum");
    assert_approx_eq(s.mean, 11.0, 1e-14, 0.0, "mean");
    assert_approx_eq(s.median, 6.0, 1e-14, 0.0, "median");
    // Type-6 quartiles on sorted [2, 4, 4, 8, 16, 32]:
    // Q1 position h = 0.25 * 7 = 1.75 -> 2 + 0.75*(4 - 2) = 3.5
    // Q3 position h = 0.75 * 7 = 5.25 -> 16 + 0.25*(32 - 16) = 20.0
    assert_approx_eq(s.q1, 3.5, 1e-14, 0.0, "q1 type6");
    assert_approx_eq(s.q3, 20.0, 1e-14, 0.0, "q3 type6");
    assert_approx_eq(s.iqr, 16.5, 1e-14, 0.0, "iqr");
    // Type-6 custom 90th/10th percentiles on n=6 (R 4.5.2 `quantile(c(2,4,4,8,16,32), c(0.1, 0.9), type = 6)`):
    // h_lo = 0.1 * 7 = 0.7 <= 1 -> 2.0; h_hi = 0.9 * 7 = 6.3 >= 6 -> 32.0.
    assert_approx_eq(s.custom_upper_percentile.unwrap().1, 32.0, 1e-13, 0.0, "P90 type6");
    assert_approx_eq(s.custom_lower_percentile.unwrap().1, 2.0, 1e-13, 0.0, "P10 type6");
    // Interior Type-6 custom percentiles on n=10 (R 4.5.2 `quantile(seq(2, 20, by=2), c(0.1, 0.9), type = 6)`):
    // h_lo = 0.1 * 11 = 1.1 -> 2 + 0.1*(4 - 2) = 2.2; h_hi = 0.9 * 11 = 9.9 -> 18 + 0.9*(20 - 18) = 19.8.
    let vals10 = [2.0, 4.0, 6.0, 8.0, 10.0, 12.0, 14.0, 16.0, 18.0, 20.0];
    let s10 = summarize_column("Sample10", &vals10, 0, conf_95(), Some(90.0)).unwrap();
    assert_approx_eq(s10.custom_lower_percentile.unwrap().1, 2.2, 1e-13, 0.0, "P10 type6 n=10");
    assert_approx_eq(s10.custom_upper_percentile.unwrap().1, 19.8, 1e-13, 0.0, "P90 type6 n=10");
    // Geometric mean = (2*4*4*8*16*32)^(1/6) = 2^(1+2+2+3+4+5)/6 = 2^(17/6) = 7.127189745122714
    assert_approx_eq(s.geometric_mean.unwrap(), 2.0_f64.powf(17.0 / 6.0), 1e-12, 1e-12, "geom mean");
    // Harmonic mean = 6 / (1/2 + 1/4 + 1/4 + 1/8 + 1/16 + 1/32) = 6 / (39/32) = 192/39 = 64/13
    assert_approx_eq(s.harmonic_mean.unwrap(), 64.0 / 13.0, 1e-12, 1e-12, "harm mean");
    assert_approx_eq(s.quadratic_mean, ((4.0 + 16.0 + 16.0 + 64.0 + 256.0 + 1024.0) / 6.0_f64).sqrt(), 1e-12, 1e-12, "rms");

    // Exact binomial median CI on n = 10 distinct integers 1..=10:
    // P(1 <= X_bin <= 8) = 1 - 2*(1 + 10)/1024 = 1 - 22/1024 = 0.978515625 (97.8515625% >= 95%)
    let seq: Vec<f64> = (1..=10).map(|v| v as f64).collect();
    let mci = exact_binomial_median_ci(&seq, conf_95()).unwrap();
    assert_eq!((mci.lower_rank_1based, mci.upper_rank_1based), (2, 9));
    assert_approx_eq(mci.lower, 2.0, 1e-15, 0.0, "median ci lower");
    assert_approx_eq(mci.upper, 9.0, 1e-15, 0.0, "median ci upper");
    assert_approx_eq(mci.actual_confidence_percent, 97.851_562_5, 1e-9, 0.0, "actual conf%");

    // Pre-summarized pooled Mean/SD/N pooling (exact ANOVA between+within identity)
    let pts = [
        SummarizedPoint { mean: 10.0, sd: 2.0, n: 5.0, ss_within: 16.0, df_within: 4.0 },
        SummarizedPoint { mean: 14.0, sd: 3.0, n: 5.0, ss_within: 36.0, df_within: 4.0 },
    ];
    let pooled = summarize_pre_summarized_points("Pooled", &pts, conf_95()).unwrap();
    assert_approx_eq(pooled.total_n, 10.0, 1e-15, 0.0, "pooled N");
    assert_approx_eq(pooled.mean, 12.0, 1e-14, 0.0, "pooled mean");
    // SS_within = 4*4 + 4*9 = 52; SS_between = 5*4 + 5*4 = 40; total SS = 92; pooled var = 92/9
    assert_approx_eq(pooled.sd.unwrap(), (92.0_f64 / 9.0).sqrt(), 1e-12, 1e-12, "pooled sd");

    // Non-destructive `*` exclusion via run_analysis
    let mut table = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, 5).unwrap();
    table.data_sets[0].title = String::from("Group");
    *table.data_sets[0].cell_mut(0, 0).unwrap() = Cell::number(10.0);
    *table.data_sets[0].cell_mut(1, 0).unwrap() = Cell::number(12.0);
    *table.data_sets[0].cell_mut(2, 0).unwrap() = Cell::parse_import_token("*9999.0", '.', true);
    *table.data_sets[0].cell_mut(3, 0).unwrap() = Cell::number(14.0);
    *table.data_sets[0].cell_mut(4, 0).unwrap() = Cell::excluded_number(5000.0);
    let sheet = DataSheet::new("d1", "Excl", TableArchetype::Column(table)).unwrap();
    let mut spec = AnalysisSpec::new("r1", "d1", AnalysisKind::DescriptiveStats(DescriptiveSpec::default())).unwrap();
    spec.selected_data_sets = vec![0];
    let res = run_analysis(&sheet, &spec).unwrap();
    assert_approx_eq(scalar_val(&res, "Mean"), 12.0, 1e-12, 0.0, "excluded points omitted from mean");
    assert_approx_eq(scalar_val(&res, "N"), 3.0, 1e-12, 0.0, "excluded points omitted from N");
}

#[test]
fn oracle_descriptive_type6_percentiles_visibility_and_precision_validation() {
    use curvebook_doc::DescriptiveMetricVisibility;

    // D1 Provenance: R 4.5.2 `quantile(x, probs, type = 6)` (Hyndman & Fan 1996 Definition 6).
    let x7 = [1.5, 2.2, 3.7, 5.1, 8.9, 13.4, 21.0];
    let s7_80 = summarize_column("X7", &x7, 0, conf_95(), Some(80.0)).unwrap();
    assert_approx_eq(s7_80.custom_lower_percentile.unwrap().1, 1.92, 1e-13, 0.0, "n=7 Type 6 P20");
    assert_approx_eq(s7_80.custom_upper_percentile.unwrap().1, 16.44, 1e-13, 0.0, "n=7 Type 6 P80");
    let s7_75 = summarize_column("X7", &x7, 0, conf_95(), Some(75.0)).unwrap();
    assert_approx_eq(s7_75.custom_lower_percentile.unwrap().1, s7_75.q1, 1e-13, 0.0, "n=7 Type 6 P25 == Q1");
    assert_approx_eq(s7_75.custom_upper_percentile.unwrap().1, s7_75.q3, 1e-13, 0.0, "n=7 Type 6 P75 == Q3");

    let x10 = [2.0, 4.0, 6.0, 8.0, 10.0, 12.0, 14.0, 16.0, 18.0, 20.0];
    let s10_75 = summarize_column("X10", &x10, 0, conf_95(), Some(75.0)).unwrap();
    assert_approx_eq(s10_75.custom_lower_percentile.unwrap().1, 5.5, 1e-13, 0.0, "n=10 Type 6 P25");
    assert_approx_eq(s10_75.custom_upper_percentile.unwrap().1, 16.5, 1e-13, 0.0, "n=10 Type 6 P75");
    let s10_95 = summarize_column("X10", &x10, 0, conf_95(), Some(95.0)).unwrap();
    assert_approx_eq(s10_95.custom_lower_percentile.unwrap().1, 2.0, 1e-13, 0.0, "n=10 Type 6 P5 clamped");
    assert_approx_eq(s10_95.custom_upper_percentile.unwrap().1, 20.0, 1e-13, 0.0, "n=10 Type 6 P95 clamped");

    // Degenerate / invalid input guards.
    assert!(matches!(summarize_column("Empty", &[], 0, conf_95(), None), Err(StatsError::EmptyInput)));
    assert!(matches!(
        summarize_column("NaN", &[1.0, f64::NAN, 3.0], 0, conf_95(), None),
        Err(StatsError::Math(curvebook_math::MathError::DomainError { .. }))
    ));
    assert!(matches!(
        summarize_column("Inf", &[1.0, f64::INFINITY, 3.0], 0, conf_95(), None),
        Err(StatsError::Math(curvebook_math::MathError::DomainError { .. }))
    ));
    let s10_50 = summarize_column("X10", &x10, 0, conf_95(), Some(50.0)).unwrap();
    assert_approx_eq(s10_50.custom_lower_percentile.unwrap().1, s10_50.median, 1e-13, 0.0, "n=10 P50 == median");
    assert_approx_eq(s10_50.custom_upper_percentile.unwrap().1, s10_50.median, 1e-13, 0.0, "n=10 P50 upper == median");
    for bad_p in [49.9, 100.0, 0.0, -5.0, f64::NAN, f64::INFINITY] {
        assert!(
            matches!(summarize_column("BadP", &x10, 0, conf_95(), Some(bad_p)), Err(StatsError::InvalidParameter { .. })),
            "expected InvalidParameter for P={bad_p}"
        );
    }

    // Per-metric visibility toggles and significant_digits bounds via run_analysis.
    let mut table = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, x10.len()).unwrap();
    table.data_sets[0].title = String::from("Assay");
    for (r, &v) in x10.iter().enumerate() {
        *table.data_sets[0].cell_mut(r, 0).unwrap() = Cell::number(v);
    }
    let sheet = DataSheet::new("d-vis", "Visibility", TableArchetype::Column(table)).unwrap();

    // Baseline run with all 12 metric groups enabled proves every hidden-row assertion below is non-vacuous.
    let target_hidden_rows = [
        "Harmonic mean",
        "95% CI of Harmonic mean",
        "Quadratic mean (RMS)",
        "95% CI of Quadratic mean (RMS)",
        "CI of SD",
        "Skewness",
        "Excess kurtosis",
    ];
    let sd_ci_footnote = "CI of SD uses exact chi-square variance bounds";
    let base_spec = AnalysisSpec::new(
        "r-vis-all",
        "d-vis",
        AnalysisKind::DescriptiveStats(DescriptiveSpec { custom_upper_percentile: Some(90.0), ..DescriptiveSpec::default() }),
    )
    .unwrap();
    let base_res = run_analysis(&sheet, &base_spec).unwrap();
    let base_tab = base_res.tabs.iter().find(|t| t.id == "desc-summary").expect("baseline desc-summary tab");
    for lbl in target_hidden_rows {
        assert!(base_tab.row_labels.iter().any(|l| l == lbl), "baseline desc-summary must include `{lbl}`");
    }
    assert!(base_tab.footnotes.iter().any(|f| f.contains(sd_ci_footnote)), "baseline desc-summary must include SD CI footnote (`{sd_ci_footnote}`)");

    let mut vis = DescriptiveMetricVisibility::all();
    vis.harmonic_mean = false;
    vis.quadratic_mean = false;
    vis.ci_of_sd = false;
    vis.skewness_kurtosis = false;
    let desc_spec = DescriptiveSpec {
        visible_metrics: vis,
        significant_digits: Some(4),
        custom_upper_percentile: Some(90.0),
        save_as_default: true,
        ..DescriptiveSpec::default()
    };
    let spec = AnalysisSpec::new("r-vis", "d-vis", AnalysisKind::DescriptiveStats(desc_spec)).unwrap();
    let res = run_analysis(&sheet, &spec).unwrap();
    let tab = res.tabs.iter().find(|t| t.id == "desc-summary").expect("desc-summary tab");
    for present in ["Number of values", "Excluded values", "Mean", "10% Percentile (Type 6)", "90% Percentile (Type 6)", "Geometric mean"] {
        assert!(tab.row_labels.iter().any(|l| l == present), "expected row `{present}`");
    }
    for hidden in target_hidden_rows {
        assert!(!tab.row_labels.iter().any(|l| l == hidden), "row `{hidden}` should be hidden");
    }
    assert!(tab.footnotes.iter().any(|f| f.contains("Hyndman & Fan (1996) Type 6")));
    assert!(!tab.footnotes.iter().any(|f| f.contains(sd_ci_footnote)));

    // Hiding all 12 toggleable groups still leaves sample counts intact without panicking.
    let none_vis = DescriptiveMetricVisibility {
        min_max_range: false,
        quartiles: false,
        mean_sd_sem: false,
        ci_of_mean: false,
        ci_of_sd: false,
        ci_of_median: false,
        cv_percent: false,
        geometric_mean: false,
        harmonic_mean: false,
        quadratic_mean: false,
        skewness_kurtosis: false,
        sum: false,
    };
    assert_eq!(none_vis.hidden_count(), 12);
    let spec_min = AnalysisSpec::new(
        "r-min",
        "d-vis",
        AnalysisKind::DescriptiveStats(DescriptiveSpec { visible_metrics: none_vis, ..DescriptiveSpec::default() }),
    )
    .unwrap();
    let res_min = run_analysis(&sheet, &spec_min).unwrap();
    let tab_min = res_min.tabs.iter().find(|t| t.id == "desc-summary").expect("desc-summary tab");
    assert_eq!(tab_min.row_labels, vec!["Number of values", "Excluded values"]);

    // significant_digits validation rejects out-of-range values cleanly.
    for bad_digits in [0_u8, 16_u8] {
        let bad_spec = AnalysisSpec::new(
            "r-bad-sig",
            "d-vis",
            AnalysisKind::DescriptiveStats(DescriptiveSpec { significant_digits: Some(bad_digits), ..DescriptiveSpec::default() }),
        )
        .unwrap();
        assert!(matches!(run_analysis(&sheet, &bad_spec), Err(StatsError::InvalidParameter { name: "significant_digits", .. })));
    }
}

#[test]
fn descriptive_integer_counts_emit_exact_result_cell_integer() {
    let mut col_123 = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, 125).unwrap();
    for r in 0..123 {
        col_123.data_sets[0].cells[r][0] = Cell::number(12.0);
    }
    col_123.data_sets[0].cells[123][0] = Cell::excluded_number(99.0);
    col_123.data_sets[0].cells[124][0] = Cell::excluded_number(100.0);
    let ds_123 = DataSheet::new("d-123", "Samples123", TableArchetype::Column(col_123)).unwrap();
    let spec_123 = AnalysisSpec::new(
        "r-123",
        "d-123",
        AnalysisKind::DescriptiveStats(DescriptiveSpec { significant_digits: Some(2), ..DescriptiveSpec::default() }),
    )
    .unwrap();
    let res_123 = run_analysis(&ds_123, &spec_123).unwrap();
    let tab_123 = res_123.tabs.iter().find(|t| t.id == "desc-summary").expect("desc-summary tab");
    let n_idx = tab_123.row_labels.iter().position(|l| l == "Number of values").unwrap();
    let ex_idx = tab_123.row_labels.iter().position(|l| l == "Excluded values").unwrap();
    let mean_idx = tab_123.row_labels.iter().position(|l| l == "Mean").unwrap();
    assert_eq!(tab_123.rows[n_idx][0], ResultCell::Integer(123));
    assert_eq!(tab_123.rows[ex_idx][0], ResultCell::Integer(2));
    assert!(matches!(tab_123.rows[mean_idx][0], ResultCell::Number { value, .. } if (value - 12.0).abs() < 1e-12));
}

// ============================================================================
// 2. Normality Battery (Royston 1995 & R 4.5.2) + Outliers (Grubbs & ROUT)
// ============================================================================

#[test]
fn oracle_normality_shapiro_wilk_lognormality_and_outliers() {
    // D1 Provenance: R 4.5.2 (2025-10-31), stats::shapiro.test on right-skewed n = 25 lognormal-like sample,
    // verified 2026-11-27 (`crates/stats/tests/reference/stats_extended_oracles.R`).
    let skewed_25 = [0.1, 0.1, 0.1, 0.2, 0.2, 0.2, 0.3, 0.4, 0.5, 0.5, 0.6, 0.7, 0.8, 1.0, 1.1, 1.3, 1.5, 1.8, 2.1, 2.5, 3.0, 3.5, 4.0, 5.0, 6.0];
    let sw_r = shapiro_wilk(&skewed_25, 0.05).unwrap();
    assert_approx_eq(sw_r.statistic, 0.811_948_922_926_847_3, 1e-11, 1e-11, "R shapiro skewed_25 W");
    assert_approx_eq(sw_r.p_value, 3.621_695_111_690_284_6e-4, 1e-10, 1e-8, "R shapiro skewed_25 p");
    assert!(!sw_r.passed);

    // D1 Provenance: R 4.5.2 (2025-10-31), stats::shapiro.test(x_norm), verified 2026-11-27
    let x_norm = [10.2, 9.8, 10.5, 11.1, 9.4, 10.0, 10.7, 9.9, 10.3, 10.1, 9.6, 10.8];
    let sw_n = shapiro_wilk(&x_norm, 0.05).unwrap();
    assert_approx_eq(sw_n.statistic, 0.985_296_635_279_895_1, 1e-11, 1e-11, "R shapiro W");
    assert_approx_eq(sw_n.p_value, 0.996_882_906_945_392_4, 1e-9, 1e-9, "R shapiro p");
    assert!(sw_n.passed);

    // D1 Provenance: Shapiro & Wilk (1965) / Royston (1995 AS R94); R 4.5.2 stats::shapiro.test
    // small-sample n = 3..5 oracles (before R4.6 fix, n = 3 returned 1 - p via acos instead of asin - pi/3).
    for &(sample, exp_w, exp_p, label) in &[
        (&[1.0_f64, 2.0, 3.0][..], 1.0, 1.0, "n=3 symmetric [1,2,3]"),
        (&[1.0, 1.0, 2.0][..], 0.75, 0.0, "n=3 degenerate [1,1,2]"),
        (&[1.0, 1.5, 10.0][..], 0.791_530_944_625_407_1, 0.094_436_484_202_600_3, "n=3 skewed [1,1.5,10]"),
        (&[1.0, 2.0, 3.0, 10.0][..], 0.806_885_664_567_700_2, 0.115_152_981_754_536_6, "n=4 skewed [1,2,3,10]"),
        (&[1.0, 2.0, 3.0, 4.0, 20.0][..], 0.687_579_225_298_494, 0.007_068_598_540_515_0, "n=5 skewed [1,2,3,4,20]"),
    ] {
        let sw = shapiro_wilk(sample, 0.05).unwrap();
        assert_approx_eq(sw.statistic, exp_w, 1e-11, 1e-11, &format!("{label} W"));
        assert_approx_eq(sw.p_value, exp_p, 1e-9, 1e-9, &format!("{label} p"));
    }

    // All four normality tests + lognormal comparison on strictly positive skewed data
    let skewed = [1.1, 1.3, 1.5, 1.7, 2.0, 2.4, 2.9, 3.6, 4.5, 5.8, 8.2, 14.5];
    let bat = normality_battery(&skewed, 0.05).unwrap();
    assert!(bat.dagostino_pearson.is_some());
    assert!(bat.anderson_darling.is_some());
    assert!(bat.kolmogorov_smirnov.is_some());
    assert!(bat.normal_vs_lognormal_log_lr.unwrap() < 0.0, "lognormal model should have higher likelihood");
    assert!(bat.lognormal_shapiro_wilk.as_ref().unwrap().passed, "log-transformed skewed data passes normality");
    assert!(dagostino_pearson_k2(&x_norm, 0.05).unwrap().passed);
    assert!(anderson_darling(&x_norm, 0.05).unwrap().passed);
    assert!(lilliefors_ks(&x_norm, 0.05).unwrap().passed);

    // Grubbs single and iterative ESD outlier detection (textbook contaminated Gaussian)
    let mut with_two_outliers = x_norm.to_vec();
    with_two_outliers.push(35.0);
    with_two_outliers.push(42.0);
    let g_single = grubbs_outliers(&with_two_outliers, 0.05, false).unwrap();
    assert_eq!(g_single.outliers.len(), 1);
    assert_approx_eq(g_single.outliers[0].value, 42.0, 1e-12, 0.0, "single Grubbs flags max outlier");

    let g_iter = grubbs_outliers(&with_two_outliers, 0.05, true).unwrap();
    assert_eq!(g_iter.outliers.len(), 2);
    assert_eq!(g_iter.cleaned_values.len(), x_norm.len());

    // ROUT Q=1% catches multiple masked outliers without false positives on core
    // D1 Provenance: R 4.5.2 (2025-10-31) Cauchy IRLS + Type-7 P_68.27 RSDR + `2 * pt(-t, df=13)`, 2026-11-27
    let r_res = rout_outliers(&with_two_outliers, 1.0).unwrap();
    assert_eq!(r_res.outliers.len(), 2);
    assert_approx_eq(r_res.robust_center, 10.174_278_356_590, 1e-10, 1e-10, "ROUT robust_center");
    assert_approx_eq(r_res.rsdr, 0.666_926_991_799, 1e-10, 1e-10, "ROUT RSDR");
    assert_approx_eq(r_res.outliers[0].score, 37.224_046_932_708, 1e-9, 1e-9, "ROUT outlier 35.0 t");
    assert_approx_eq(r_res.outliers[0].threshold_or_p, 1.355_018_595_292e-14, 1e-16, 1e-8, "ROUT outlier 35.0 raw p");
    assert_approx_eq(r_res.outliers[1].score, 47.719_948_412_297, 1e-9, 1e-9, "ROUT outlier 42.0 t");
    assert_approx_eq(r_res.outliers[1].threshold_or_p, 5.484_769_502_126e-16, 1e-18, 1e-8, "ROUT outlier 42.0 raw p");
}

// ============================================================================
// 3. One-Sample & Two-Group Parametric Tests, Effect Sizes & Bland-Altman
// ============================================================================

#[test]
fn oracle_one_sample_and_two_group_parametric_r_reference() {
    // D1 Provenance: R 4.5.2 (2025-10-31), stats::t.test(x_norm, mu=9.75), 2026-11-13
    let x_norm = [10.2, 9.8, 10.5, 11.1, 9.4, 10.0, 10.7, 9.9, 10.3, 10.1, 9.6, 10.8];
    let t1 = one_sample_t_test(&x_norm, 9.75, true, conf_95()).unwrap();
    assert_approx_eq(t1.t_statistic, 3.078_753_547_177_055, 1e-11, 1e-11, "1-sample t");
    assert_approx_eq(t1.df, 11.0, 1e-15, 0.0, "1-sample df");
    assert_approx_eq(t1.p_value, 0.010_494_629_346_663, 1e-10, 1e-10, "1-sample p");
    // `one_sample_t_test` reports the 95% CI of the discrepancy `mean - mu`: (9.878297302182766 - 9.75, 10.521702697817233 - 9.75)
    assert_approx_eq(t1.discrepancy, 0.45, 1e-12, 0.0, "1-sample discrepancy");
    assert_approx_eq(t1.ci.0, 9.878_297_302_182_766 - 9.75, 1e-11, 1e-11, "1-sample discrepancy ci lo");
    assert_approx_eq(t1.ci.1, 10.521_702_697_817_233 - 9.75, 1e-11, 1e-11, "1-sample discrepancy ci hi");
    let t1_one = one_sample_t_test(&x_norm, 9.75, false, conf_95()).unwrap();
    assert_approx_eq(t1_one.p_value, 0.5 * t1.p_value, 1e-12, 1e-12, "1-tailed p");

    // One-sample Wilcoxon on x_norm - 9.75 (exact small-sample / ties vs R wilcox.test)
    let w1 = one_sample_wilcoxon(&x_norm, 9.75, true, conf_95()).unwrap();
    assert_approx_eq(w1.w_plus, 70.0, 1e-12, 0.0, "R 1-sample wilcoxon V");
    assert_approx_eq(w1.p_value, 0.016_644_883_860_113, 2e-3, 0.05, "R 1-sample wilcoxon p");

    // D1 Provenance: R 4.5.2 (2025-10-31), stats::t.test(g_a, g_b, var.equal=T/F), var.test, 2026-11-13
    let g_a = [23.1, 25.4, 21.8, 24.0, 26.2, 22.7];
    let g_b = [18.5, 20.1, 17.9, 21.3, 19.2, 18.8, 20.6];

    let ut = unpaired_t_test(&g_a, &g_b, true, conf_95()).unwrap();
    assert_approx_eq(ut.difference, 4.380_952_380_952_38, 1e-12, 1e-12, "unpaired diff");
    assert_approx_eq(ut.t_statistic, 5.447_846_144_605_422, 1e-11, 1e-11, "unpaired t");
    assert_approx_eq(ut.df, 11.0, 1e-15, 0.0, "unpaired df");
    assert_approx_eq(ut.p_value, 0.000_201_493_168_147, 1e-10, 1e-10, "unpaired p");
    assert_approx_eq(ut.ci.0, 2.611_003_134_663_101, 1e-11, 1e-11, "unpaired ci lo");
    assert_approx_eq(ut.ci.1, 6.150_901_627_241_659, 1e-11, 1e-11, "unpaired ci hi");
    // Exact Cohen's d, Hedges' g with exact Gamma J(df), and noncentral-t CI (R 4.5.2 uniroot on stats::pt)
    assert_approx_eq(ut.effect_sizes.cohens_d, 3.030_901_794_919_719, 1e-11, 1e-11, "Cohen d");
    assert_approx_eq(ut.effect_sizes.hedges_g, 2.818_616_857_258_788, 1e-11, 1e-11, "Hedges g (exact J)");
    let d_ci = ut.effect_sizes.cohens_d_ci.unwrap();
    assert_approx_eq(d_ci.0, 1.343_137_646_552_742, 1e-5, 1e-5, "noncentral-t Cohen d CI lo");
    assert_approx_eq(d_ci.1, 4.660_639_297_992_52, 1e-5, 1e-5, "noncentral-t Cohen d CI hi");

    let wt = welch_t_test(&g_a, &g_b, true, conf_95()).unwrap();
    assert_approx_eq(wt.t_statistic, 5.309_410_682_787_802, 1e-11, 1e-11, "welch t");
    assert_approx_eq(wt.df, 9.030_786_266_629_29, 1e-11, 1e-11, "welch df");
    assert_approx_eq(wt.p_value, 0.000_482_239_066_274, 1e-10, 1e-10, "welch p");
    assert_approx_eq(wt.ci.0, 2.515_348_876_111_283, 1e-11, 1e-11, "welch ci lo");
    assert_approx_eq(wt.ci.1, 6.246_555_885_793_476, 1e-11, 1e-11, "welch ci hi");

    let ft = f_test_variances(&g_a, &g_b).unwrap();
    assert_approx_eq(ft.f_statistic, 1.881_864_623_243_93, 1e-11, 1e-11, "var.test F");
    assert_approx_eq(ft.p_value, 0.463_492_555_478_103, 1e-10, 1e-10, "var.test p");
    let lev_bf = levene_variance_test(&[&g_a, &g_b], true).unwrap();
    assert_approx_eq(lev_bf.f_statistic, 0.676_290_810_583_538_6, 1e-11, 1e-11, "Levene (median) F");
    assert_approx_eq(lev_bf.p_value, 0.428_333_491_728_102_9, 1e-10, 1e-10, "Levene (median) p");

    // Paired t-test, Ratio paired t-test, Lognormal unpaired t, Bland-Altman, Multiple Row t
    let pre = [120.0, 132.0, 118.0, 140.0, 125.0, 135.0, 128.0, 144.0];
    let post = [112.0, 124.0, 115.0, 129.0, 121.0, 126.0, 120.0, 133.0];
    let pt = paired_t_test(&pre, &post, true, conf_95()).unwrap();
    assert_approx_eq(pt.mean_of_differences, 7.75, 1e-12, 0.0, "paired mean diff");
    assert_approx_eq(pt.t_statistic, 7.518_604_376_126_322, 1e-11, 1e-11, "paired t");
    assert_approx_eq(pt.p_value, 0.000_135_173_622_682, 1e-10, 1e-10, "paired p");
    assert_approx_eq(pt.ci.0, 5.312_601_111_446_46, 1e-11, 1e-11, "paired ci lo");
    assert_approx_eq(pt.ci.1, 10.187_398_888_553_54, 1e-11, 1e-11, "paired ci hi");

    let rp = ratio_paired_t_test(&pre, &post, true, conf_95()).unwrap();
    assert_approx_eq(rp.t_statistic, 8.319_040_144_768_511, 1e-11, 1e-11, "ratio paired t");
    assert_approx_eq(rp.p_value, 0.000_070_949_571_748, 1e-10, 1e-10, "ratio paired p");
    assert_approx_eq(rp.geometric_mean_ratio.unwrap(), 1.062_449_203_616_707, 1e-11, 1e-11, "ratio paired geom");
    let rci = rp.geometric_mean_ratio_ci.unwrap();
    assert_approx_eq(rci.0, 1.044_312_016_827_679, 1e-11, 1e-11, "ratio ci lo");
    assert_approx_eq(rci.1, 1.080_901_389_696_483, 1e-11, 1e-11, "ratio ci hi");

    let lnu = lognormal_unpaired_t_test(&g_a, &g_b, true, conf_95()).unwrap();
    assert!(lnu.geometric_mean_ratio.unwrap() > 1.0);

    let ba = bland_altman(&pre, &post, false, conf_95()).unwrap();
    assert_approx_eq(ba.bias, pt.mean_of_differences, 1e-12, 0.0, "BA bias == paired mean diff");
    assert_approx_eq(ba.sd_bias, pt.sd_of_differences, 1e-12, 0.0, "BA sd");
    assert_approx_eq(ba.bias_ci.0, pt.ci.0, 1e-12, 0.0, "BA bias ci lo");
    assert_approx_eq(ba.bias_ci.1, pt.ci.1, 1e-12, 0.0, "BA bias ci hi");
    let expected_z_loa = 1.959_963_984_540_054;
    assert_approx_eq(ba.loa_upper, ba.bias + expected_z_loa * ba.sd_bias, 1e-9, 1e-9, "BA LoA upper");
    assert_approx_eq(ba.loa_lower, ba.bias - expected_z_loa * ba.sd_bias, 1e-9, 1e-9, "BA LoA lower");

    let row_a = vec![vec![10.0, 10.5, 11.0, 10.2], vec![5.0, 5.2, 4.9, 5.1], vec![20.0, 20.1, 19.9, 20.0]];
    let row_b = vec![vec![10.1, 10.6, 10.9, 10.3], vec![8.1, 8.3, 8.0, 8.2], vec![19.8, 20.2, 20.0, 20.1]];
    let labels = vec![String::from("Null1"), String::from("Signal"), String::from("Null2")];
    let mr = multiple_row_t_tests(&labels, &row_a, &row_b, false, MultiplicityProcedure::TwoStageBkyFdr, 0.05).unwrap();
    assert!(!mr[0].significant && mr[1].significant && !mr[2].significant);
}

// ============================================================================
// 4. Mann-Whitney U (Exact & Asymptotic), Wilcoxon Signed-Rank & 2-Sample KS
// ============================================================================

#[test]
fn oracle_nonparametric_mann_whitney_wilcoxon_and_ks() {
    // D1 Provenance: R 4.5.2 (2025-10-31), stats::wilcox.test(..., exact=T/F, conf.int=T), 2026-11-13
    let g_a = [23.1, 25.4, 21.8, 24.0, 26.2, 22.7];
    let g_b = [18.5, 20.1, 17.9, 21.3, 19.2, 18.8, 20.6];
    let mw_ex = mann_whitney_u(&g_a, &g_b, true, conf_95()).unwrap();
    assert!(mw_ex.exact_p_used, "n=13 untied should use exact DP");
    assert_approx_eq(mw_ex.u_min, 0.0, 1e-12, 0.0, "exact MW U_min");
    assert_approx_eq(mw_ex.u_a, 42.0, 1e-12, 0.0, "exact MW U_a == R W");
    assert_approx_eq(mw_ex.p_value, 2.0 / 1716.0, 1e-12, 1e-12, "exact MW 2/C(13,6)");
    assert_approx_eq(mw_ex.hodges_lehmann_diff, 4.25, 1e-12, 0.0, "HL median diff");
    let hl_ci = mw_ex.hodges_lehmann_ci.unwrap();
    assert_approx_eq(hl_ci.0, 2.5, 1e-11, 0.0, "HL CI lower");
    assert_approx_eq(hl_ci.1, 6.6, 1e-11, 0.0, "HL CI upper");
    assert_approx_eq(mw_ex.cliffs_delta, 1.0, 1e-12, 0.0, "Cliff's delta");

    // Tied samples: explicit asymptotic continuity-corrected normal approximation (R wilcox.test
    // exact=FALSE, correct=TRUE) AND exact Streitberg & Rohmel (1986) conditional permutation DP.
    let t_a = [4.0, 5.0, 5.0, 7.0, 8.0, 9.0, 10.0, 10.0, 12.0, 14.0];
    let t_b = [2.0, 3.0, 5.0, 5.0, 6.0, 7.0, 7.0, 8.0, 11.0];
    let mw_tie_asymp = mann_whitney_u_with_method(&t_a, &t_b, true, conf_95(), MannWhitneyPMethod::Asymptotic).unwrap();
    assert!(!mw_tie_asymp.exact_p_used, "explicit Asymptotic mode uses tie-/continuity-corrected normal");
    assert_approx_eq(mw_tie_asymp.u_a, 63.5, 1e-12, 0.0, "tied MW W");
    assert_approx_eq(mw_tie_asymp.p_value, 0.138_841_935_618_501, 1e-10, 1e-10, "tied MW asymptotic cc p");
    assert_approx_eq(mw_tie_asymp.hodges_lehmann_diff, 2.0, 1e-11, 0.0, "tied MW HL");
    let mw_tie_exact = mann_whitney_u(&t_a, &t_b, true, conf_95()).unwrap();
    assert!(mw_tie_exact.exact_p_used, "default Auto uses exact Streitberg-Rohmel DP at N = 19");
    assert_approx_eq(mw_tie_exact.p_value, 6260.0 / 46189.0, 1e-12, 1e-12, "tied MW exact Streitberg-Rohmel p");

    // Wilcoxon matched-pairs exact (no ties, small n) + tied asymptotic + Pratt zero handling
    let xa = [10.1, 11.3, 12.5, 14.2, 15.8, 17.1, 18.9, 20.6];
    let xb = [9.0, 10.1, 11.1, 12.6, 14.0, 15.1, 16.7, 18.2];
    // Strict monotone increasing diffs: [1.1, 1.2, 1.4, 1.6, 1.8, 2.0, 2.2, 2.4] -> all positive, n=8, exact 2-sided p = 2 / 2^8 = 1/128
    let wm_ex = wilcoxon_matched_pairs(&xa, &xb, true, conf_95(), false).unwrap();
    assert!(wm_ex.exact_p_used);
    assert_approx_eq(wm_ex.w_plus, 36.0, 1e-12, 0.0, "exact W+");
    assert_approx_eq(wm_ex.w_minus, 0.0, 1e-12, 0.0, "exact W-");
    assert_approx_eq(wm_ex.p_value, 1.0 / 128.0, 1e-12, 0.0, "exact Wilcoxon p = 2/2^8");

    // Tied + zero pairs (R wilcox.test(p1, p2, paired=TRUE, exact=FALSE, correct=TRUE))
    let p1 = [10.0, 12.0, 15.0, 14.0, 18.0, 20.0, 22.0, 19.0, 16.0, 15.0, 25.0, 28.0];
    let p2 = [8.0, 12.0, 11.0, 12.0, 14.0, 16.0, 22.0, 15.0, 13.0, 12.0, 19.0, 21.0];
    let wm_tie = wilcoxon_matched_pairs(&p1, &p2, true, conf_95(), false).unwrap();
    assert!(!wm_tie.exact_p_used);
    assert_eq!(wm_tie.n_pairs, 12);
    assert_eq!(wm_tie.n_effective, 10);
    assert_approx_eq(wm_tie.w_plus, 55.0, 1e-12, 0.0, "tied wilcoxon V");
    assert_approx_eq(wm_tie.p_value, 0.005_540_680_462_066, 1e-10, 1e-10, "tied wilcoxon R p");

    // Pratt zero mode retains zero-diff pairs with effective n=12 and assigns zero ranks 1..2 (sum 3) dropped from signed sums
    let wm_pratt = wilcoxon_matched_pairs(&p1, &p2, true, conf_95(), true).unwrap();
    assert_eq!(wm_pratt.n_effective, 12);
    // Zeros take ranks 1, 2 (mean 1.5); nonzeros (2,2,3,3,4,4,4,4,6,7) occupy ranks 3..12 -> sum = 78 - 3 = 75
    assert_approx_eq(wm_pratt.w_plus, 75.0, 1e-12, 0.0, "Pratt W+");

    // Exact 2-sample KS (R ks.test(g_a, g_b): D = 1.0, p = 1 / C(13,6) * 2 = 0.001165501165501)
    let ks = ks_two_sample(&g_a, &g_b).unwrap();
    assert!(ks.exact_p_used);
    assert_approx_eq(ks.d_statistic, 1.0, 1e-15, 0.0, "KS D");
    assert_approx_eq(ks.p_value, 2.0 / 1716.0, 1e-12, 1e-12, "exact KS Smirnov p");
}

#[test]
fn issue_71_mann_whitney_exact_dp_untied_and_tied_oracles() {
    // D1 Provenance:
    // - Untied exact p-values for N > 40: R 4.5.2 (2025-10-31) `stats::wilcox.test(..., exact = TRUE)`
    //   / `stats::pwilcox` (Mann & Whitney 1947).
    // - Tied conditional permutation p-values: exact integer Streitberg & Röhmel (1986) shift DP
    //   (`P(|S - E[S]| >= |S_obs - E[S]|)` two-sided, `min(P(S <= S_obs), P(S >= S_obs))` one-sided).
    // - Above-budget asymptotic fallback (`N = 260 > 250`): R 4.5.2 `stats::wilcox.test(..., exact = FALSE, correct = TRUE)`
    //   (Hollander, Wolfe & Chicken 2014, ch. 4).

    // 1. Untied N = 45 (23 vs 22) and N = 108 (46 vs 62): exact DP above old N = 40 cutoff.
    let a45: Vec<f64> = (0..23).map(|i| (2 * i + 1) as f64).collect();
    let b45: Vec<f64> = (1..=8).map(|i| (2 * i) as f64).chain((23..=36).map(|i| (2 * i) as f64)).collect();
    let mw45_2 = mann_whitney_u(&a45, &b45, true, conf_95()).unwrap();
    let mw45_1 = mann_whitney_u(&a45, &b45, false, conf_95()).unwrap();
    assert!(mw45_2.exact_p_used && mw45_1.exact_p_used);
    assert_approx_eq(mw45_2.u_a, 148.0, 1e-12, 0.0, "N=45 untied U_a");
    assert_approx_eq(mw45_2.p_value, 0.016_601_200_621_972_425, 1e-12, 1e-12, "N=45 untied R exact 2-tail");
    assert_approx_eq(mw45_1.p_value, 0.008_300_600_310_986_213, 1e-12, 1e-12, "N=45 untied R exact 1-tail");
    assert_approx_eq(mann_whitney_u(&b45, &a45, true, conf_95()).unwrap().p_value, mw45_2.p_value, 1e-13, 1e-13, "N=45 swap");

    let a108: Vec<f64> = (0..46).map(|i| (2 * i + 1) as f64).collect();
    let b108: Vec<f64> = (1..=25).map(|i| (2 * i) as f64).chain((46..=82).map(|i| (2 * i) as f64)).collect();
    let mw108 = mann_whitney_u(&a108, &b108, true, conf_95()).unwrap();
    assert!(mw108.exact_p_used);
    assert_approx_eq(mw108.u_a, 825.0, 1e-12, 0.0, "N=108 untied U_a");
    assert_approx_eq(mw108.p_value, 0.000_148_080_809_947_160_62, 1e-12, 1e-12, "N=108 untied R exact 2-tail");

    // 2. Tied N = 19..60: exact Streitberg-Röhmel conditional permutation DP (including asymmetric
    //    tied distributions where `P(|S - E| >= |S_obs - E|) != 2 * min(lo, hi)` and empty opposite tail).
    let t_a = [4.0, 5.0, 5.0, 7.0, 8.0, 9.0, 10.0, 10.0, 12.0, 14.0];
    let t_b = [2.0, 3.0, 5.0, 5.0, 6.0, 7.0, 7.0, 8.0, 11.0];
    let mw19_2 = mann_whitney_u(&t_a, &t_b, true, conf_95()).unwrap();
    let mw19_1 = mann_whitney_u(&t_a, &t_b, false, conf_95()).unwrap();
    assert!(mw19_2.exact_p_used && mw19_1.exact_p_used);
    assert_approx_eq(mw19_2.p_value, 6260.0 / 46189.0, 1e-12, 1e-12, "N=19 tied exact 2-tail");
    assert_approx_eq(mw19_1.p_value, 284.0 / 4199.0, 1e-12, 1e-12, "N=19 tied exact 1-tail");
    assert_approx_eq(mann_whitney_u(&t_b, &t_a, true, conf_95()).unwrap().p_value, mw19_2.p_value, 1e-13, 1e-13, "N=19 swap 2-tail");
    assert_approx_eq(mann_whitney_u(&t_b, &t_a, false, conf_95()).unwrap().p_value, mw19_1.p_value, 1e-13, 1e-13, "N=19 swap 1-tail");

    // Heavy-tie N = 20 where exact p = 1.0 (normal approximation deviates substantially).
    let a20 = [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 5.0];
    let b20 = [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 2.0, 3.0];
    let mw20_2 = mann_whitney_u(&a20, &b20, true, conf_95()).unwrap();
    let mw20_1 = mann_whitney_u(&a20, &b20, false, conf_95()).unwrap();
    assert!(mw20_2.exact_p_used && mw20_1.exact_p_used);
    assert_approx_eq(mw20_2.p_value, 1.0, 1e-12, 1e-12, "N=20 heavy-tie exact 2-tail");
    assert_approx_eq(mw20_1.p_value, 0.5, 1e-12, 1e-12, "N=20 heavy-tie exact 1-tail");

    // Skewed-tie N = 20 where opposite tail `exp - obs_dev < k * min_r` is strictly empty (`p2 == p1 == 1/114`).
    let a_sk = [0.0, 0.0, 10.0, 20.0, 30.0];
    let b_sk = [0.0; 15];
    let mw_sk_2 = mann_whitney_u(&a_sk, &b_sk, true, conf_95()).unwrap();
    let mw_sk_1 = mann_whitney_u(&a_sk, &b_sk, false, conf_95()).unwrap();
    assert!(mw_sk_2.exact_p_used && mw_sk_1.exact_p_used);
    assert_approx_eq(mw_sk_2.p_value, 1.0 / 114.0, 1e-12, 1e-12, "N=20 skewed empty-tail 2-tail");
    assert_approx_eq(mw_sk_1.p_value, 1.0 / 114.0, 1e-12, 1e-12, "N=20 skewed empty-tail 1-tail");
    assert_approx_eq(mann_whitney_u(&b_sk, &a_sk, true, conf_95()).unwrap().p_value, 1.0 / 114.0, 1e-12, 1e-12, "skewed empty-tail swap");

    // Asymmetric tied N = 24 cases where both tails are non-empty and unequal.
    let a24 = [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 2.0, 3.0, 4.0];
    let b24 = [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.5];
    let mw24_2 = mann_whitney_u(&a24, &b24, true, conf_95()).unwrap();
    let mw24_1 = mann_whitney_u(&a24, &b24, false, conf_95()).unwrap();
    assert!(mw24_2.exact_p_used && mw24_1.exact_p_used);
    assert_approx_eq(mw24_2.p_value, 173.0 / 966.0, 1e-12, 1e-12, "N=24 skewed exact 2-tail");
    assert_approx_eq(mw24_1.p_value, 65.0 / 966.0, 1e-12, 1e-12, "N=24 skewed exact 1-tail");

    let a24b = [1.0, 1.0, 1.0, 2.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0, 10.0];
    let b24b = [1.0, 1.0, 1.0, 1.0, 1.0, 2.0, 2.0, 2.0, 3.0, 4.0, 5.0];
    let mw24b_2 = mann_whitney_u(&a24b, &b24b, true, conf_95()).unwrap();
    let mw24b_1 = mann_whitney_u(&a24b, &b24b, false, conf_95()).unwrap();
    assert!(mw24b_2.exact_p_used && mw24b_1.exact_p_used);
    assert_approx_eq(mw24b_2.p_value, 45_891.0 / 832_048.0, 1e-12, 1e-12, "N=24 asym exact 2-tail");
    assert_approx_eq(mw24b_1.p_value, 35_279.0 / 1_248_072.0, 1e-12, 1e-12, "N=24 asym exact 1-tail");

    // Larger tied N = 60 discrete ordinal scores.
    let a60: Vec<f64> = (0..25).map(|i| (i % 6) as f64).collect();
    let b60: Vec<f64> = (0..35).map(|i| ((i % 6) + usize::from(i % 3 == 0)) as f64).collect();
    let mw60_2 = mann_whitney_u(&a60, &b60, true, conf_95()).unwrap();
    let mw60_1 = mann_whitney_u(&a60, &b60, false, conf_95()).unwrap();
    assert!(mw60_2.exact_p_used && mw60_1.exact_p_used);
    assert_approx_eq(mw60_2.p_value, 0.399_625_726_545_443_15, 1e-12, 1e-12, "N=60 discrete ordinal exact 2-tail");
    assert_approx_eq(mw60_1.p_value, 0.199_550_214_718_174_1, 1e-12, 1e-12, "N=60 discrete ordinal exact 1-tail");

    // Near-budget untied exact MW N = 200 (95 vs 105) -> R 4.5.2 `stats::wilcox.test(..., exact = TRUE)`.
    let a200: Vec<f64> = (0..95).map(|i| (2 * i + 1) as f64).collect();
    let b200: Vec<f64> = (1..=40).map(|i| (2 * i) as f64).chain((95..=159).map(|i| (2 * i) as f64)).collect();
    let mw200_2 = mann_whitney_u(&a200, &b200, true, conf_95()).unwrap();
    let mw200_1 = mann_whitney_u(&a200, &b200, false, conf_95()).unwrap();
    assert!(mw200_2.exact_p_used && mw200_1.exact_p_used, "N=200 untied must stay within exact DP budget");
    assert_approx_eq(mw200_2.u_a, 2_980.0, 1e-12, 0.0, "N=200 untied U_a");
    assert_approx_eq(mw200_2.p_value, 5.914_269_068_716_662e-7, 1e-14, 1e-11, "N=200 untied R exact 2-tail");
    assert_approx_eq(mw200_1.p_value, 2.957_134_534_358_331e-7, 1e-14, 1e-11, "N=200 untied R exact 1-tail");

    // Near-budget tied exact MW N = 120 (50 vs 70 discrete 8-level scores) -> exact Streitberg-Röhmel DP.
    let a120: Vec<f64> = (0..50).map(|i| (i % 8) as f64).collect();
    let b120: Vec<f64> = (0..70).map(|i| ((i % 8) + usize::from(i % 4 == 0)) as f64).collect();
    let mw120_2 = mann_whitney_u(&a120, &b120, true, conf_95()).unwrap();
    let mw120_1 = mann_whitney_u(&a120, &b120, false, conf_95()).unwrap();
    assert!(mw120_2.exact_p_used && mw120_1.exact_p_used, "N=120 tied must stay within exact DP budget");
    assert_approx_eq(mw120_2.p_value, 0.475_745_260_746_708_03, 1e-11, 1e-11, "N=120 tied exact 2-tail");
    assert_approx_eq(mw120_1.p_value, 0.237_858_150_566_633_04, 1e-11, 1e-11, "N=120 tied exact 1-tail");

    // 3. Above budget (N = 260 > 250): automatically falls back to tie-/continuity-corrected normal
    //    matching R 4.5.2 `wilcox.test(..., exact = FALSE, correct = TRUE)`.
    let a260: Vec<f64> = (0..130).map(|i| i as f64).collect();
    let b260: Vec<f64> = (0..130).map(|i| i as f64 + 15.0).collect();
    let mw260 = mann_whitney_u(&a260, &b260, true, conf_95()).unwrap();
    assert!(!mw260.exact_p_used, "N=260 > 250 must fall back to asymptotic normal");
    assert_approx_eq(mw260.u_a, 6612.5, 1e-12, 0.0, "N=260 U_a");
    assert_approx_eq(mw260.p_value, 0.002_445_420_453_906_451_3, 1e-10, 1e-10, "N=260 R asymp cc 2-tail");
}

// ============================================================================
// 5. NIST StRD One-Way ANOVA + Welch/BF One-Way + RM One-Way Sphericity
// ============================================================================

#[test]
fn oracle_nist_strd_one_way_anova_and_summary_roundtrip() {
    let mut sets = all_offline_anova_benchmarks();
    if let Some(dir) = require_corpus_dir() {
        sets.extend(load_corpus_anova_all(&dir).unwrap());
        assert!(sets.len() >= 12);
    }

    for ds in sets {
        let mut by_grp = std::collections::BTreeMap::<usize, Vec<f64>>::new();
        for &(g, y) in &ds.observations {
            by_grp.entry(g).or_default().push(y);
        }
        let owned: Vec<(String, Vec<f64>)> = by_grp.into_iter().map(|(g, v)| (format!("G{g}"), v)).collect();
        let refs: Vec<(&str, &[f64])> = owned.iter().map(|(l, v)| (l.as_str(), v.as_slice())).collect();

        let res = ordinary_one_way_anova(&refs, conf_95()).unwrap();
        let min_lre = match ds.name.as_str() {
            "SmLs07" | "SmLs08" | "SmLs09" => 3.0,
            "AtmWtAg" => 8.5,
            _ => 9.0,
        };
        assert_approx_eq(res.df_between, ds.certified_df_between as f64, 1e-12, 0.0, &ds.name);
        assert_approx_eq(res.df_within, ds.certified_df_within as f64, 1e-12, 0.0, &ds.name);
        assert_lre_at_least(res.ss_between, ds.certified_ss_between, min_lre, &format!("{} SSb", ds.name));
        assert_lre_at_least(res.ss_within, ds.certified_ss_within, min_lre, &format!("{} SSw", ds.name));
        assert_lre_at_least(res.f_statistic, ds.certified_f, min_lre, &format!("{} F", ds.name));
        assert_lre_at_least(res.r_squared, ds.certified_r_squared, min_lre, &format!("{} R2", ds.name));
        assert_lre_at_least(res.ms_within.sqrt(), ds.certified_residual_sd, min_lre, &format!("{} resid_sd", ds.name));

        // Summary-input ANOVA agrees on moderate-condition datasets
        if !ds.name.starts_with("SmLs0") {
            let g_inputs: Vec<GroupComparisonInput> = res
                .group_labels
                .iter()
                .enumerate()
                .map(|(i, lbl)| GroupComparisonInput {
                    index: i,
                    label: lbl.clone(),
                    n: res.group_n[i] as f64,
                    mean: res.group_means[i],
                    sd: res.group_sds[i],
                })
                .collect();
            let from_sum = ordinary_one_way_from_summary(&g_inputs, conf_95()).unwrap();
            assert_lre_at_least(from_sum.f_statistic, ds.certified_f, 8.0, &format!("{} summary F", ds.name));
        }
    }
}

#[test]
fn oracle_unbalanced_one_way_welch_bf_effect_sizes_and_rm_sphericity() {
    // D1 Provenance: R 4.5.2 (2025-10-31), aov, oneway.test(var.equal=F), bartlett.test, 2026-11-13
    let ctrl = [6.2, 6.5, 6.8, 7.1, 6.4];
    let low = [7.9, 8.3, 8.0, 8.6, 8.2, 8.5];
    let high = [9.4, 9.8, 9.1, 9.6];
    let mid = [7.0, 7.3, 6.9, 7.4, 7.2];

    let ow = ordinary_one_way_anova(&[("Ctrl", &ctrl), ("Low", &low), ("High", &high), ("Mid", &mid)], conf_95()).unwrap();
    assert_approx_eq(ow.ss_between, 21.683_5, 1e-11, 1e-11, "SSb");
    assert_approx_eq(ow.ss_within, 1.314_5, 1e-11, 1e-11, "SSw");
    assert_approx_eq(ow.f_statistic, 87.976_670_470_394_3, 1e-10, 1e-10, "F");
    assert_approx_eq(ow.p_value, 3.704_99e-10, 1e-13, 1e-5, "p");
    assert_approx_eq(ow.variance_tests.bartlett_chi2, 1.011_805_142_725_196, 1e-9, 1e-9, "Bartlett K2");
    assert_approx_eq(ow.variance_tests.bartlett_p, 0.798_395_490_941_963, 1e-9, 1e-9, "Bartlett p");

    let g_inputs: Vec<GroupComparisonInput> = ow
        .group_labels
        .iter()
        .enumerate()
        .map(|(i, l)| GroupComparisonInput { index: i, label: l.clone(), n: ow.group_n[i] as f64, mean: ow.group_means[i], sd: ow.group_sds[i] })
        .collect();
    let uv = unequal_variance_one_way_anova(&g_inputs).unwrap();
    assert_approx_eq(uv.welch_w, 70.804_286_056_555_14, 1e-9, 1e-9, "Welch W");
    assert_approx_eq(uv.welch_df2, 8.227_697_311_021_101, 1e-9, 1e-9, "Welch df2");
    assert_approx_eq(uv.welch_p, 3.261_098_737e-6, 1e-10, 1e-6, "Welch p");
    assert_approx_eq(uv.brown_forsythe_f_star, 86.791_861_240_827_25, 1e-9, 1e-9, "BF F*");
    assert_approx_eq(uv.brown_forsythe_df2, 13.266_938_969_106_556, 1e-9, 1e-9, "BF df2");
    assert_approx_eq(uv.brown_forsythe_p, 5.731_166e-9, 1e-12, 1e-5, "BF p");

    // D1 Provenance: R 4.5.2 (2025-10-31) `stats::aov` + `stats::pf(..., ncp=...)` + `uniroot`
    // (Olejnik & Algina 2003; Steiger 2004 Eq. 16 population variance explained omega^2/eta^2 CI), 2026-11-27
    let eff = compute_anova_effect_sizes(ow.ss_between, ow.ss_within, ow.ss_total, 3.0, 16.0, conf_95());
    assert_approx_eq(eff.omega_squared, 0.928_807_890_978, 1e-10, 1e-10, "omega^2");
    assert_approx_eq(eff.eta_squared, 0.942_842_855_901, 1e-10, 1e-10, "eta^2 == R^2");
    assert_approx_eq(eff.cohens_f, 4.061_480_729_143, 1e-10, 1e-10, "Cohen's f");
    let e_ci = eff.eta_squared_ci.unwrap();
    assert_approx_eq(e_ci.0, 0.839_156_816_295, 1e-6, 1e-6, "Steiger noncentral-F pop variance CI lo");
    assert_approx_eq(e_ci.1, 0.960_584_375_757, 1e-6, 1e-6, "Steiger noncentral-F pop variance CI hi");
    let f_ci = eff.cohens_f_ci.unwrap();
    assert_approx_eq(f_ci.0, 2.284_126_923_035, 1e-5, 1e-5, "Steiger Cohen's f CI lo");
    assert_approx_eq(f_ci.1, 4.936_663_834_718, 1e-5, 1e-5, "Steiger Cohen's f CI hi");
    assert!(variance_homogeneity_tests(&[&ctrl, &low, &high, &mid]).unwrap().brown_forsythe_p > 0.1);

    // RM One-Way ANOVA & Sphericity (R aov + exact covariance contrast eigenvalues)
    let blocks = vec![
        vec![10.2, 12.1, 14.5, 13.8],
        vec![11.0, 12.8, 15.1, 14.2],
        vec![9.5, 11.4, 13.9, 12.7],
        vec![12.1, 13.5, 16.0, 15.4],
        vec![10.8, 12.0, 14.2, 13.6],
        vec![11.4, 13.1, 15.6, 14.9],
    ];
    let rm = rm_one_way_anova(&blocks).unwrap();
    assert_approx_eq(rm.ss_treatment, 58.175, 1e-10, 0.0, "RM SS_cond");
    assert_approx_eq(rm.ss_subjects, 14.71, 1e-10, 0.0, "RM SS_subj");
    assert_approx_eq(rm.ss_residual, 0.520, 1e-10, 0.0, "RM SS_res");
    assert_approx_eq(rm.f_treatment, 559.375, 1e-9, 1e-9, "RM F");
    assert_approx_eq(rm.p_uncorrected, 1.3019e-15, 1e-16, 1e-4, "RM p");
    assert_approx_eq(rm.sphericity.mauchly_w, 0.188_054_733_727_821, 1e-7, 1e-6, "Mauchly W");
    assert_approx_eq(rm.sphericity.mauchly_chi2, 6.219_916_047_342_806, 1e-6, 1e-6, "Mauchly chi2");
    assert_approx_eq(rm.sphericity.mauchly_p, 0.285_404_511_048_548, 1e-6, 1e-5, "Mauchly p");
    assert_approx_eq(rm.sphericity.greenhouse_geisser_eps, 0.604_380_867_232_905, 1e-8, 1e-8, "GG eps");
    assert_approx_eq(rm.sphericity.huynh_feldt_eps, 0.928_695_001_636_518, 1e-7, 1e-7, "HF eps");
}

// ============================================================================
// 6. Kruskal-Wallis + Dunn + Friedman (with Ties & Exact Kendall's W)
// ============================================================================

#[test]
fn oracle_kruskal_wallis_dunn_and_friedman_with_ties() {
    // D1 Provenance: R 4.5.2 (2025-10-31), stats::kruskal.test, stats::friedman.test, 2026-11-13
    let g1 = [12.1, 14.3, 14.3, 15.0, 16.2];
    let g2 = [18.5, 19.0, 19.0, 21.4, 22.0];
    let g3 = [15.0, 16.8, 17.2, 18.5, 20.1];
    // Asymptotic chi^2(2) oracle (R stats::kruskal.test) AND exact conditional permutation DP
    // (Kruskal & Wallis 1952; Baglivo, Olivier & Pagano 1992; Meyer & Seaman 2013).
    let kw_asymp = kruskal_wallis_test_with_method(&[&g1, &g2, &g3], KruskalWallisPMethod::Asymptotic).unwrap();
    assert!(!kw_asymp.exact_p_used, "Asymptotic mode must use chi-square approximation");
    assert_approx_eq(kw_asymp.h_statistic, 10.258_273_381_294_973, 1e-10, 1e-10, "KW H with ties");
    assert_approx_eq(kw_asymp.df, 2.0, 1e-15, 0.0, "KW df");
    assert_approx_eq(kw_asymp.p_value, 0.005_921_670_501_123, 1e-10, 1e-10, "KW asymptotic chi2 p");
    let kw = kruskal_wallis_test(&[&g1, &g2, &g3]).unwrap();
    assert!(kw.exact_p_used, "default Auto uses exact conditional permutation DP at (5,5,5)");
    assert_approx_eq(kw.h_statistic, 10.258_273_381_294_973, 1e-10, 1e-10, "KW exact H with ties");
    assert_approx_eq(kw.p_value, 37.0 / 63_063.0, 1e-12, 1e-12, "KW exact conditional permutation p");

    // Dunn pairwise comparisons with ties (D1 Provenance: R 4.5.2 `rank` + `2*pnorm(-abs(z))` + `p.adjust`, 2026-11-27)
    // Ties: 14.3 (x2), 15.0 (x2), 18.5 (x2), 19.0 (x2) -> 4 pairs -> sum(t^3-t) = 4*(8-2) = 24
    let tie_sum = 24.0;
    let labels = [(0, String::from("G1")), (1, String::from("G2")), (2, String::from("G3"))];
    let dunn_bonf = compare_dunn_ranks(
        &labels,
        &[5, 5, 5],
        &kw.group_mean_ranks,
        kw.total_n,
        tie_sum,
        &MultiplicitySpec {
            method: MultiplicityMethod::Bonferroni,
            threshold: 0.05,
            report_confidence_intervals: false,
            control_column: None,
            selected_pairs: None,
        },
    )
    .unwrap();
    assert_eq!(dunn_bonf.len(), 3);
    // R 4.5.2 per-pair Dunn oracles (se = 2.818307496150 for all equal-n pairs):
    assert_approx_eq(dunn_bonf[0].se_diff, 2.818_307_496_150, 1e-10, 1e-10, "Dunn G1-G2 se");
    assert_approx_eq(dunn_bonf[0].statistic, -3.193_405_975_854, 1e-10, 1e-10, "Dunn G1-G2 z");
    assert_approx_eq(dunn_bonf[0].raw_p, 1.406_051_181_546e-3, 1e-10, 1e-10, "Dunn G1-G2 raw_p");
    assert_approx_eq(dunn_bonf[0].adjusted_p_or_q, 4.218_153_544_639e-3, 1e-10, 1e-10, "Dunn G1-G2 Bonf");
    assert_approx_eq(dunn_bonf[1].statistic, -1.809_596_719_650, 1e-10, 1e-10, "Dunn G1-G3 z");
    assert_approx_eq(dunn_bonf[1].raw_p, 7.035_834_901_309e-2, 1e-10, 1e-10, "Dunn G1-G3 raw_p");
    assert_approx_eq(dunn_bonf[1].adjusted_p_or_q, 2.110_750_470_393e-1, 1e-10, 1e-10, "Dunn G1-G3 Bonf");
    assert_approx_eq(dunn_bonf[2].statistic, 1.383_809_256_203, 1e-10, 1e-10, "Dunn G2-G3 z");
    assert_approx_eq(dunn_bonf[2].raw_p, 1.664_168_680_497e-1, 1e-10, 1e-10, "Dunn G2-G3 raw_p");
    assert_approx_eq(dunn_bonf[2].adjusted_p_or_q, 4.992_506_041_490e-1, 1e-10, 1e-10, "Dunn G2-G3 Bonf");

    let dunn_sidak = compare_dunn_ranks(
        &labels,
        &[5, 5, 5],
        &kw.group_mean_ranks,
        kw.total_n,
        tie_sum,
        &MultiplicitySpec {
            method: MultiplicityMethod::Sidak,
            threshold: 0.05,
            report_confidence_intervals: false,
            control_column: None,
            selected_pairs: None,
        },
    )
    .unwrap();
    assert_approx_eq(dunn_sidak[0].adjusted_p_or_q, 0.004_212_225_384_598, 1e-10, 1e-10, "Dunn G1-G2 Sidak");
    assert_approx_eq(dunn_sidak[1].adjusted_p_or_q, 0.196_572_449_955_169, 1e-10, 1e-10, "Dunn G1-G3 Sidak");

    // Friedman with within-block ties (R stats::friedman.test)
    let fr_blocks = vec![
        vec![5.1, 6.2, 7.4, 8.0],
        vec![4.8, 5.5, 6.9, 7.1],
        vec![6.0, 6.0, 7.8, 8.5],
        vec![5.3, 6.1, 6.1, 7.9],
        vec![4.5, 5.8, 7.0, 7.6],
        vec![5.9, 6.4, 7.2, 8.1],
    ];
    let fr = friedman_test(&fr_blocks).unwrap();
    assert_approx_eq(fr.q_statistic, 17.431_034_482_758_62, 1e-10, 1e-10, "Friedman Q ties");
    assert_approx_eq(fr.df, 3.0, 1e-15, 0.0, "Friedman df");
    assert_approx_eq(fr.p_value, 0.000_576_179_488_694, 1e-10, 1e-10, "Friedman p ties");
    assert_approx_eq(fr.kendalls_w, fr.q_statistic / (6.0 * 3.0), 1e-12, 0.0, "Kendall W");
}

#[test]
fn issue_72_kruskal_wallis_exact_permutation_and_dunn_oracles() {
    // D1 Provenance:
    // - Small-sample exact permutation probabilities: Kruskal & Wallis (1952) Table 6.1, Iman,
    //   Quade & Alexander (1975), Baglivo, Olivier & Pagano (1992), and Meyer & Seaman (2013),
    //   independently cross-checked by exact integer enumeration / DP.
    // - k = 2 exact equivalence & above-budget chi^2(k - 1) fallback: R 4.5.2 (2025-10-31)
    //   `stats::wilcox.test(..., exact = TRUE)` and `stats::kruskal.test`.
    // - Dunn (1964) tie-corrected pairwise rank-sum z and Bonferroni adjustment (Zar 2010, ch. 10).

    // 1. k = 2 untied (matches R wilcox.test exact = TRUE) and tied (matches mann_whitney_u exact).
    let a2 = [1.0, 3.0, 5.0, 7.0, 9.0, 11.0];
    let b2 = [2.0, 4.0, 6.0, 8.0, 10.0, 12.0, 14.0, 16.0];
    let kw2 = kruskal_wallis_test(&[&a2, &b2]).unwrap();
    assert!(kw2.exact_p_used, "k=2 N=14 must use exact permutation DP");
    assert_approx_eq(kw2.p_value, 0.282_384_282_384_282_4, 1e-12, 1e-12, "k=2 exact R wilcox.test p");
    let at2 = [1.0, 2.0, 2.0, 5.0, 7.0];
    let bt2 = [2.0, 4.0, 5.0, 8.0, 9.0, 10.0];
    let kw2_t = kruskal_wallis_test(&[&at2, &bt2]).unwrap();
    let mw2_t = mann_whitney_u(&at2, &bt2, true, conf_95()).unwrap();
    assert!(kw2_t.exact_p_used);
    assert_approx_eq(kw2_t.p_value, mw2_t.p_value, 1e-12, 1e-12, "k=2 tied KW equals two-sided exact MW");

    // 2. k = 3 classic Kruskal & Wallis (1952) Table 6.1 (3,3,3): H = 7.2 -> 1/280, H = 5.9556 -> 1/40.
    let kw3_max = kruskal_wallis_test(&[&[1.0, 2.0, 3.0], &[4.0, 5.0, 6.0], &[7.0, 8.0, 9.0]]).unwrap();
    assert!(kw3_max.exact_p_used);
    assert_approx_eq(kw3_max.h_statistic, 7.2, 1e-12, 0.0, "KW1952 (3,3,3) H=7.2");
    assert_approx_eq(kw3_max.p_value, 1.0 / 280.0, 1e-12, 1e-12, "KW1952 (3,3,3) exact p=1/280");

    let kw3_mid = kruskal_wallis_test(&[&[1.0, 2.0, 5.0], &[3.0, 4.0, 6.0], &[7.0, 8.0, 9.0]]).unwrap();
    assert!(kw3_mid.exact_p_used);
    assert_approx_eq(kw3_mid.h_statistic, 268.0 / 45.0, 1e-12, 0.0, "KW1952 (3,3,3) H=268/45");
    assert_approx_eq(kw3_mid.p_value, 0.025, 1e-12, 1e-12, "KW1952 (3,3,3) exact p=1/40");

    // k = 3 heavy ties (5,5,5) and unbalanced (3,9,9) N = 21 + group-order permutation invariance.
    let h1 = [0.0, 0.0, 0.0, 1.0, 2.0];
    let h2 = [0.0, 0.0, 1.0, 2.0, 3.0];
    let h3 = [0.0, 1.0, 2.0, 3.0, 4.0];
    let kw3_tie = kruskal_wallis_test(&[&h1, &h2, &h3]).unwrap();
    let kw3_tie_perm = kruskal_wallis_test(&[&h3, &h1, &h2]).unwrap();
    assert!(kw3_tie.exact_p_used);
    assert_approx_eq(kw3_tie.p_value, 6631.0 / 21_021.0, 1e-12, 1e-12, "k=3 (5,5,5) heavy-tie exact p");
    assert_approx_eq(kw3_tie.p_value, kw3_tie_perm.p_value, 1e-13, 1e-13, "k=3 group-order invariance");

    let u1 = [1.0, 2.0, 5.0];
    let u2 = [3.0, 4.0, 6.0, 8.0, 10.0, 12.0, 14.0, 16.0, 18.0];
    let u3 = [7.0, 9.0, 11.0, 13.0, 15.0, 17.0, 19.0, 20.0, 21.0];
    let kw3_21 = kruskal_wallis_test(&[&u1, &u2, &u3]).unwrap();
    let kw3_21_perm = kruskal_wallis_test(&[&u2, &u3, &u1]).unwrap();
    assert!(kw3_21.exact_p_used);
    assert_approx_eq(kw3_21.p_value, 182_103.0 / 32_332_300.0, 1e-12, 1e-12, "k=3 (3,9,9) N=21 exact p");
    assert_approx_eq(kw3_21.p_value, kw3_21_perm.p_value, 1e-13, 1e-13, "k=3 (3,9,9) group-order invariance");

    // 3. k = 4 meet-in-the-middle exact: (3,4,4,4) untied + group-order invariance.
    let q1 = [1.0, 2.0, 4.0];
    let q2 = [3.0, 5.0, 7.0, 8.0];
    let q3 = [6.0, 9.0, 10.0, 12.0];
    let q4 = [11.0, 13.0, 14.0, 15.0];
    let kw4 = kruskal_wallis_test(&[&q1, &q2, &q3, &q4]).unwrap();
    let kw4_perm = kruskal_wallis_test(&[&q3, &q1, &q4, &q2]).unwrap();
    assert!(kw4.exact_p_used, "k=4 (3,4,4,4) must use exact meet-in-the-middle");
    assert_approx_eq(kw4.p_value, 487.0 / 2_627_625.0, 1e-12, 1e-12, "k=4 (3,4,4,4) exact p");
    assert_approx_eq(kw4.p_value, kw4_perm.p_value, 1e-13, 1e-13, "k=4 group-order invariance");

    // k = 4 tied exact permutation DP: (4,4,4,4) with ties across boundary groups -> exact Fraction 2 / 18375.
    let kt1 = [1.0, 2.0, 2.0, 4.0];
    let kt2 = [2.0, 3.0, 5.0, 6.0];
    let kt3 = [5.0, 7.0, 8.0, 8.0];
    let kt4 = [8.0, 9.0, 10.0, 11.0];
    let kw4_tied = kruskal_wallis_test(&[&kt1, &kt2, &kt3, &kt4]).unwrap();
    assert!(kw4_tied.exact_p_used, "k=4 (4,4,4,4) tied must use exact DP");
    assert_approx_eq(kw4_tied.p_value, 2.0 / 18_375.0, 1e-12, 1e-12, "k=4 (4,4,4,4) tied exact p=2/18375");

    // 4. k = 5 symmetry-canonicalized branch-and-bound + MITM: (3,3,3,3,3) max-sep & non-trivial.
    let kw5_max = kruskal_wallis_test(&[&[1.0, 2.0, 3.0], &[4.0, 5.0, 6.0], &[7.0, 8.0, 9.0], &[10.0, 11.0, 12.0], &[13.0, 14.0, 15.0]]).unwrap();
    assert!(kw5_max.exact_p_used, "k=5 (3,3,3,3,3) must use exact permutation");
    assert_approx_eq(kw5_max.h_statistic, 13.5, 1e-12, 0.0, "k=5 (3,3,3,3,3) max H");
    assert_approx_eq(kw5_max.p_value, 1.0 / 1_401_400.0, 1e-12, 1e-12, "k=5 (3,3,3,3,3) exact max-sep p");

    let kw5_mid = kruskal_wallis_test(&[&[1.0, 2.0, 5.0], &[3.0, 4.0, 8.0], &[6.0, 7.0, 11.0], &[9.0, 10.0, 13.0], &[12.0, 14.0, 15.0]]).unwrap();
    assert!(kw5_mid.exact_p_used);
    assert_approx_eq(kw5_mid.h_statistic, 11.5, 1e-12, 0.0, "k=5 (3,3,3,3,3) H=11.5");
    assert_approx_eq(kw5_mid.p_value, 71.0 / 53_900.0, 1e-12, 1e-12, "k=5 (3,3,3,3,3) exact p=71/53900");

    // 5. Above budget (k = 3, N = 30 > 25): automatically falls back to chi^2(2) matching R 4.5.2.
    let big1: Vec<f64> = (1..=10).map(f64::from).collect();
    let big2: Vec<f64> = (0..10).map(|i| (3 + 2 * i) as f64).collect();
    let big3: Vec<f64> = (0..10).map(|i| (6 + 2 * i) as f64).collect();
    let kw_big = kruskal_wallis_test(&[&big1, &big2, &big3]).unwrap();
    assert!(!kw_big.exact_p_used, "k=3 N=30 > 25 must fall back to chi^2(2)");
    assert_approx_eq(kw_big.h_statistic, 11.716_956_327_985_745, 1e-10, 1e-10, "N=30 R KW H");
    assert_approx_eq(kw_big.p_value, 0.002_855_586_111_375_120_3, 1e-10, 1e-10, "N=30 R KW chi2 p");

    // 6. Dunn (1964) tie-corrected pairwise rank-sum z & Bonferroni adjustment on unequal (3, 5, 4).
    let d0 = [1.0, 2.0, 2.0];
    let d1 = [2.0, 4.0, 5.0, 6.0, 7.0];
    let d2 = [7.0, 8.0, 9.0, 10.0];
    let kw_d = kruskal_wallis_test(&[&d0, &d1, &d2]).unwrap();
    // Ranks: 1->1, 2(x3)->3, 4->5, 5->6, 6->7, 7(x2)->8.5, 8->10, 9->11, 10->12; sum(t^3-t) = 24 + 6 = 30.
    let d_labels = [(0, String::from("A")), (1, String::from("B")), (2, String::from("C"))];
    let dunn = compare_dunn_ranks(
        &d_labels,
        &[3, 5, 4],
        &kw_d.group_mean_ranks,
        kw_d.total_n,
        30.0,
        &MultiplicitySpec {
            method: MultiplicityMethod::DunnRankSum,
            threshold: 0.05,
            report_confidence_intervals: false,
            ..MultiplicitySpec::default()
        },
    )
    .unwrap();
    assert_eq!(dunn.len(), 3);
    let expected_se_02 = ((281.0_f64 / 22.0) * (7.0 / 12.0)).sqrt();
    let expected_z_02 = (7.0 / 3.0 - 83.0 / 8.0) / expected_se_02;
    assert_approx_eq(dunn[1].se_diff, expected_se_02, 1e-12, 1e-12, "Dunn unequal-n tied SE(A,C)");
    assert_approx_eq(dunn[1].statistic, expected_z_02, 1e-12, 1e-12, "Dunn unequal-n tied z(A,C)");
    assert_approx_eq(dunn[1].raw_p, 3.218_198_705_606_881e-3, 1e-13, 1e-11, "Dunn unequal-n tied R 2*pnorm(-|z|)");
    assert_approx_eq(dunn[1].adjusted_p_or_q, 9.654_596_116_820_643e-3, 1e-13, 1e-11, "Dunn Bonferroni adj p(A,C)");
}

// ============================================================================
// 7. Two-Way & Three-Way ANOVA (Type I & III), RM Two-Way, REML & Nested
// ============================================================================

#[test]
fn oracle_two_way_and_three_way_anova_type_i_and_iii() {
    // D1 Provenance: R 4.5.2 (2025-10-31), aov (Type I) & contr.sum drop1 (Type III), 2026-11-13
    let tw_rows = vec![
        (vec![0, 0], 12.1),
        (vec![0, 0], 13.0),
        (vec![0, 0], 11.8),
        (vec![0, 0], 12.5),
        (vec![0, 1], 15.2),
        (vec![0, 1], 16.0),
        (vec![0, 1], 14.9),
        (vec![0, 2], 10.4),
        (vec![0, 2], 11.1),
        (vec![1, 0], 18.5),
        (vec![1, 0], 19.2),
        (vec![1, 0], 18.8),
        (vec![1, 0], 19.7),
        (vec![1, 0], 18.1),
        (vec![1, 1], 14.1),
        (vec![1, 1], 13.8),
        (vec![1, 1], 14.5),
        (vec![1, 2], 17.2),
        (vec![1, 2], 16.9),
        (vec![1, 2], 17.5),
        (vec![1, 2], 17.0),
    ];
    let tw_obs = FactorialObservations {
        factor_names: vec![String::from("A"), String::from("B")],
        factor_levels: vec![vec![String::from("A1"), String::from("A2")], vec![String::from("B1"), String::from("B2"), String::from("B3")]],
        rows: tw_rows,
    };

    let res1 = fit_factorial_anova(&tw_obs, 2, SumOfSquaresType::TypeI).unwrap();
    assert!(res1.unbalanced);
    assert_approx_eq(res1.ss_residual, 3.690_333_333_333_3, 1e-9, 1e-9, "2way resid SS");
    assert_approx_eq(res1.terms[0].ss, 86.803_214_285_714_3, 1e-9, 1e-9, "2way Type I A");
    assert_approx_eq(res1.terms[1].ss, 7.927_206_959_707_0, 1e-9, 1e-9, "2way Type I B");
    assert_approx_eq(res1.terms[2].ss, 62.591_626_373_626_4, 1e-9, 1e-9, "2way Type I A:B");

    let res3 = fit_factorial_anova(&tw_obs, 2, SumOfSquaresType::TypeIII).unwrap();
    assert_approx_eq(res3.terms[0].ss, 73.041_720_238_095_2, 1e-9, 1e-9, "2way Type III A");
    assert_approx_eq(res3.terms[0].f_statistic.unwrap(), 296.890_74, 1e-5, 1e-5, "2way Type III F_A");
    assert_approx_eq(res3.terms[1].ss, 9.361_882_783_882_8, 1e-9, 1e-9, "2way Type III B");
    assert_approx_eq(res3.terms[1].f_statistic.unwrap(), 19.026_50, 1e-5, 1e-5, "2way Type III F_B");
    assert_approx_eq(res3.terms[2].ss, 62.591_626_373_626_4, 1e-9, 1e-9, "2way Type III A:B");

    // Three-way 2 x 2 x 3 unbalanced (all 7 terms: A, B, C, A×B, A×C, B×C, A×B×C)
    let th_data = vec![
        (0, 0, 0, vec![5.1, 5.4, 4.9]),
        (0, 0, 1, vec![6.2, 6.5]),
        (0, 0, 2, vec![7.8, 8.1]),
        (0, 1, 0, vec![6.0, 6.3]),
        (0, 1, 1, vec![8.2, 8.5, 8.0]),
        (0, 1, 2, vec![9.1, 9.4]),
        (1, 0, 0, vec![7.2, 7.5]),
        (1, 0, 1, vec![8.8, 9.0]),
        (1, 0, 2, vec![10.5, 10.9]),
        (1, 1, 0, vec![9.5, 9.8]),
        (1, 1, 1, vec![12.1, 12.4]),
        (1, 1, 2, vec![14.0, 14.3, 13.8]),
    ];
    let mut th_rows = Vec::new();
    for (a, b, c, ys) in th_data {
        for y in ys {
            th_rows.push((vec![a, b, c], y));
        }
    }
    let th_obs = FactorialObservations {
        factor_names: vec![String::from("A"), String::from("B"), String::from("C")],
        factor_levels: vec![
            vec![String::from("A1"), String::from("A2")],
            vec![String::from("B1"), String::from("B2")],
            vec![String::from("C1"), String::from("C2"), String::from("C3")],
        ],
        rows: th_rows,
    };
    let th3 = fit_factorial_anova(&th_obs, 3, SumOfSquaresType::TypeIII).unwrap();
    assert_eq!(th3.terms.len(), 7);
    assert_approx_eq(th3.df_residual, 15.0, 1e-12, 0.0, "3way resid df");
    assert_approx_eq(th3.ss_residual, 0.795, 1e-10, 1e-10, "3way resid SS");
    let exp_ss = [
        71.400_050_505_050_5,
        31.600_050_505_050_508,
        50.957_272_727_272_73,
        4.160_050_505_050_51,
        0.901_313_131_313_131,
        1.048_585_858_585_857,
        0.166_767_676_767_676,
    ];
    for (i, &ess) in exp_ss.iter().enumerate() {
        assert_approx_eq(th3.terms[i].ss, ess, 1e-9, 1e-9, &format!("3way Type III term {i} SS"));
    }
    let th1 = fit_factorial_anova(&th_obs, 3, SumOfSquaresType::TypeI).unwrap();
    assert_approx_eq(th1.terms[0].ss, 89.641_369_556_369_6, 1e-9, 1e-9, "3way Type I A");
    assert_approx_eq(th1.terms[6].ss, 0.166_767_676_767_7, 1e-9, 1e-9, "3way Type I A:B:C");
}

#[test]
fn oracle_rm_two_way_reml_mixed_and_nested_anova() {
    // D1 Provenance: R 4.5.2 (2025-10-31), aov(Error), nlme::lme(REML), 2026-11-13
    let rm2_data = vec![
        vec![vec![10.1, 11.2, 13.0, 12.5], vec![12.0, 13.4, 15.2, 14.8], vec![14.1, 15.0, 16.8, 16.2]],
        vec![vec![11.0, 12.0, 13.9, 13.1], vec![12.9, 14.1, 16.0, 15.5], vec![15.0, 15.9, 17.7, 17.0]],
        vec![vec![9.4, 10.6, 12.2, 11.8], vec![11.3, 12.6, 14.5, 14.0], vec![13.2, 14.3, 16.1, 15.4]],
        vec![vec![10.6, 11.7, 13.4, 12.9], vec![12.4, 13.8, 15.7, 15.1], vec![14.5, 15.5, 17.2, 16.7]],
        vec![vec![11.5, 12.6, 14.2, 13.8], vec![13.5, 14.7, 16.6, 16.0], vec![15.4, 16.4, 18.1, 17.5]],
    ];

    let (both, _) = fit_rm_two_way_anova(&rm2_data, "Dose", "Time", RepeatedMeasuresDesign::BothFactorsMatched).unwrap();
    assert_approx_eq(both.terms[0].f_statistic.unwrap(), 16_176.550_46, 1e-4, 1e-5, "RM2 Both F_A");
    assert_approx_eq(both.terms[1].f_statistic.unwrap(), 4_401.769_23, 1e-4, 1e-5, "RM2 Both F_B");
    assert_approx_eq(both.terms[2].f_statistic.unwrap(), 21.498_01, 1e-4, 1e-5, "RM2 Both F_AB");

    let (col_rm, _) = fit_rm_two_way_anova(&rm2_data, "Dose", "Time", RepeatedMeasuresDesign::ColumnFactorMatched).unwrap();
    assert_approx_eq(col_rm.terms[0].f_statistic.unwrap(), 29.302_42, 1e-4, 1e-5, "RM2 Col F_A");
    assert_approx_eq(col_rm.terms[1].f_statistic.unwrap(), 5_984.104_58, 1e-4, 1e-5, "RM2 Col F_B");
    assert_approx_eq(col_rm.terms[2].f_statistic.unwrap(), 17.633_99, 1e-4, 1e-5, "RM2 Col F_AB");

    let (row_rm, _) = fit_rm_two_way_anova(&rm2_data, "Dose", "Time", RepeatedMeasuresDesign::RowFactorMatched).unwrap();
    assert_approx_eq(row_rm.terms[0].f_statistic.unwrap(), 19_591.600_00, 1e-4, 1e-5, "RM2 Row F_A");
    assert_approx_eq(row_rm.terms[1].f_statistic.unwrap(), 13.509_93, 1e-4, 1e-5, "RM2 Row F_B");
    assert_approx_eq(row_rm.terms[2].f_statistic.unwrap(), 19.985_19, 1e-4, 1e-5, "RM2 Row F_AB");

    // REML Mixed-Effects (unbalanced cluster sizes) vs nlme::lme
    let y_reml = vec![10.1, 10.4, 9.9, 12.2, 12.5, 11.9, 12.1, 8.8, 9.1, 14.2, 14.5, 14.0, 16.1, 15.8, 16.4, 13.0, 13.3, 12.7, 13.1];
    let c_reml = vec![0, 0, 0, 1, 1, 1, 1, 2, 2, 3, 3, 3, 4, 4, 4, 5, 5, 5, 5];
    let mut x_raw = vec![0.0_f64; y_reml.len() * 2];
    for i in 0..y_reml.len() {
        x_raw[i * 2] = 1.0;
        x_raw[i * 2 + 1] = if i < 9 { 1.0 } else { -1.0 };
    }
    let x_mat = DenseMatrix::from_row_major(y_reml.len(), 2, x_raw).unwrap();
    let reml = fit_random_intercept_reml(&x_mat, &y_reml, &c_reml, &[("Group", 1, 1)]).unwrap();
    assert_approx_eq(reml.sigma2_random, 2.509_787_435_551_319, 5e-4, 5e-4, "REML sigma2_random");
    assert_approx_eq(reml.sigma2_error, 0.065_637_517_942_556, 5e-4, 5e-4, "REML sigma2_error");
    assert_approx_eq(reml.fixed_terms[0].f_statistic.unwrap(), 9.617_568_216_146_067, 1e-3, 1e-3, "REML Wald F");

    // Balanced Nested t-test (2 groups x 4 clusters x 3 replicates) vs R aov + nlme::lme
    let mut nest_b = NestedTable::new(2, 4, 3).unwrap();
    nest_b.groups[0].title = String::from("Ctrl");
    nest_b.groups[1].title = String::from("Drug");
    let ctrl_b = [[10.1, 10.3, 9.9], [11.4, 11.6, 11.2], [9.5, 9.7, 9.4], [10.8, 11.0, 10.6]];
    let drug_b = [[14.2, 14.4, 14.0], [15.6, 15.8, 15.4], [13.7, 13.9, 13.5], [14.9, 15.1, 14.7]];
    for u in 0..4 {
        for r in 0..3 {
            nest_b.groups[0].cells[r][u] = Cell::number(ctrl_b[u][r]);
            nest_b.groups[1].cells[r][u] = Cell::number(drug_b[u][r]);
        }
    }
    let nb = nested_one_way_anova(&nest_b, true).unwrap();
    assert_approx_eq(nb.ss_groups, 102.920_416_666_67, 1e-9, 1e-9, "Nested balanced SS_grp");
    assert_approx_eq(nb.ss_subclusters, 12.142_5, 1e-9, 1e-9, "Nested balanced SS_sub");
    assert_approx_eq(nb.ss_error, 0.606_666_666_666_67, 1e-9, 1e-9, "Nested balanced SS_err");
    assert_approx_eq(nb.f_among_groups, 50.856_290_988_689_66, 1e-3, 1e-3, "Nested balanced F");
    assert!(nb.t_nested.is_some());
    assert_approx_eq(nb.t_nested.unwrap().powi(2), nb.f_among_groups, 1e-12, 1e-12, "nested t^2 == F");
    assert_approx_eq(nb.variance_subclusters, 0.661_944_429_780_225, 1e-3, 1e-3, "Nested balanced var_sub");
    assert_approx_eq(nb.variance_error, 0.037_916_666_973_600, 1e-3, 1e-3, "Nested balanced var_err");

    // Unbalanced Nested one-way ANOVA (3 groups, unequal cluster sizes) vs nlme::lme
    let mut nest_u = NestedTable::new(3, 3, 4).unwrap();
    let u_vals: Vec<Vec<Vec<f64>>> = vec![
        vec![vec![5.1, 5.3], vec![6.2, 6.4, 6.1, 6.3], vec![5.7, 5.9, 5.8]],
        vec![vec![8.2, 8.4, 8.0], vec![9.1, 9.3], vec![8.6, 8.8, 8.5, 8.7]],
        vec![vec![11.0, 11.2], vec![12.1, 12.3, 11.9], vec![11.5, 11.7]],
    ];
    for (g, cl) in u_vals.iter().enumerate() {
        for (u, reps) in cl.iter().enumerate() {
            for (r, &v) in reps.iter().enumerate() {
                nest_u.groups[g].cells[r][u] = Cell::number(v);
            }
        }
    }
    let nu = nested_one_way_anova(&nest_u, false).unwrap();
    assert_approx_eq(nu.variance_subclusters, 0.249_851_631_611_599, 1e-3, 1e-3, "Nested unbalanced var_sub");
    assert_approx_eq(nu.variance_error, 0.022_513_754_738_744, 1e-3, 1e-3, "Nested unbalanced var_err");
    assert_approx_eq(nu.f_among_groups, 99.088_580_157_724_38, 1e-2, 1e-2, "Nested unbalanced REML F");
}

// ============================================================================
// 8. Multiplicity: Tukey, Dunnett (Exact Multivariate-t), Sidak, Holm, BKY FDR
// ============================================================================

#[test]
fn oracle_multiplicity_tukey_dunnett_sidak_holm_bky_fdr() {
    // D1 Provenance: R 4.5.2 (2025-10-31), stats::TukeyHSD & exact MVN-t Dunnett integration, 2026-11-13
    let ctrl = [6.2, 6.5, 6.8, 7.1, 6.4];
    let low = [7.9, 8.3, 8.0, 8.6, 8.2, 8.5];
    let high = [9.4, 9.8, 9.1, 9.6];
    let mid = [7.0, 7.3, 6.9, 7.4, 7.2];
    let ow = ordinary_one_way_anova(&[("Ctrl", &ctrl), ("Low", &low), ("High", &high), ("Mid", &mid)], conf_95()).unwrap();
    let inputs: Vec<GroupComparisonInput> = ow
        .group_labels
        .iter()
        .enumerate()
        .map(|(i, l)| GroupComparisonInput { index: i, label: l.clone(), n: ow.group_n[i] as f64, mean: ow.group_means[i], sd: ow.group_sds[i] })
        .collect();

    // Tukey-Kramer all 6 pairwise checks against R TukeyHSD (note diff sign = mu_b - mu_a or mu_a - mu_b)
    let tukey = compare_groups_with_procedure(&inputs, ow.ms_within, ow.df_within, MultiplicityProcedure::TukeyKramer, 0.05, true).unwrap();
    assert_eq!(tukey.len(), 6);
    assert_approx_eq(tukey[0].mean_diff.abs(), 1.65, 1e-12, 0.0, "Ctrl-Low diff");
    assert_approx_eq(tukey[0].adjusted_p_or_q, 3.063_763_495_125_83e-7, 1e-9, 1e-4, "Tukey Ctrl-Low p");
    assert_approx_eq(tukey[1].adjusted_p_or_q, 4.485_630_755_723_95e-10, 1e-11, 1e-3, "Tukey Ctrl-High p");
    assert_approx_eq(tukey[2].adjusted_p_or_q, 0.032_100_977_880_392, 1e-6, 1e-5, "Tukey Ctrl-Mid p");
    let mid_ctrl_ci = tukey[2].ci.unwrap();
    let (lo, hi) = if mid_ctrl_ci.0.abs() > mid_ctrl_ci.1.abs() { (-mid_ctrl_ci.1, -mid_ctrl_ci.0) } else { mid_ctrl_ci };
    assert_approx_eq(lo, 0.041_353_840_277_990, 1e-5, 1e-5, "Tukey CI lo");
    assert_approx_eq(hi, 1.078_646_159_722_011, 1e-5, 1e-5, "Tukey CI hi");
    assert_approx_eq(tukey[3].adjusted_p_or_q, 3.179_509_748_796_33e-5, 1e-8, 1e-5, "Tukey Low-High p");
    assert_approx_eq(tukey[4].adjusted_p_or_q, 5.896_792_267_368_06e-5, 1e-8, 1e-5, "Tukey Low-Mid p");
    assert_approx_eq(tukey[5].adjusted_p_or_q, 1.097_935_420_357_74e-8, 1e-10, 1e-4, "Tukey High-Mid p");

    // Dunnett exact multivariate-t (control = Ctrl)
    let dunnett =
        compare_groups_with_procedure(&inputs, ow.ms_within, ow.df_within, MultiplicityProcedure::Dunnett { control_column: 0 }, 0.05, true).unwrap();
    assert_eq!(dunnett.len(), 3);
    assert_approx_eq(dunnett[0].statistic.abs(), 9.506_659_194_357_235, 1e-10, 1e-10, "Dunnett Low |t|");
    assert_approx_eq(dunnett[0].adjusted_p_or_q, 1.596_063_62e-7, 1e-8, 1e-3, "Dunnett Low p");
    assert_approx_eq(dunnett[1].statistic.abs(), 14.952_413_140_396_514, 1e-10, 1e-10, "Dunnett High |t|");
    assert!(dunnett[1].adjusted_p_or_q < 1e-8);
    assert_approx_eq(dunnett[2].statistic.abs(), 3.089_140_970_576_998, 1e-10, 1e-10, "Dunnett Mid |t|");
    assert_approx_eq(dunnett[2].adjusted_p_or_q, 0.018_578_145_938_395, 1e-4, 5e-3, "Dunnett Mid exact MVN-t p");

    // Šídák, Holm-Bonferroni, Holm-Šídák, Fisher LSD, Newman-Keuls, Games-Howell, Tamhane T2, Dunnett T3
    for proc in [
        MultiplicityProcedure::Sidak,
        MultiplicityProcedure::Bonferroni,
        MultiplicityProcedure::HolmSidak,
        MultiplicityProcedure::HolmBonferroni,
        MultiplicityProcedure::FisherLsd,
        MultiplicityProcedure::NewmanKeuls,
        MultiplicityProcedure::GamesHowell,
        MultiplicityProcedure::TamhaneT2,
        MultiplicityProcedure::DunnettT3,
        MultiplicityProcedure::BenjaminiHochbergFdr,
        MultiplicityProcedure::BenjaminiYekutieliFdr,
        MultiplicityProcedure::TwoStageBkyFdr,
    ] {
        let cmp = compare_groups_with_procedure(&inputs, ow.ms_within, ow.df_within, proc, 0.05, true).unwrap();
        assert_eq!(cmp.len(), 6);
        assert!(cmp.iter().all(|c| c.adjusted_p_or_q.is_finite() && (0.0..=1.0).contains(&c.adjusted_p_or_q)));
    }

    // Post-hoc linear trend test on ordered dose groups [Ctrl, Low, High]
    let tr = linear_trend_test(&[inputs[0].clone(), inputs[1].clone(), inputs[2].clone()], ow.ms_within, ow.df_within).unwrap();
    assert!(tr.slope_estimate > 1.0 && tr.f_statistic > 100.0 && tr.p_value < 1e-8);

    // Exact analytical p-value adjustment verification (Bonferroni, Sidak, Holm, Holm-Sidak, BH, BY, BKY 2006)
    let raw = [0.001, 0.008, 0.039, 0.041, 0.25];
    assert_approx_eq(adjust_bonferroni(&raw)[1], 0.04, 1e-15, 0.0, "Bonf");
    assert_approx_eq(adjust_sidak(&raw)[1], 1.0 - (1.0 - 0.008_f64).powi(5), 1e-13, 0.0, "Sidak");
    assert_approx_eq(adjust_holm_bonferroni(&raw)[1], 0.032, 1e-15, 0.0, "Holm");
    assert_approx_eq(adjust_holm_sidak(&raw)[1], 1.0 - (1.0 - 0.008_f64).powi(4), 1e-13, 0.0, "Holm-Sidak");
    // Step-up monotonicity min_{j >= i}(p_{(j)} * m / j): rank 4 has 0.041 * 5 / 4 = 0.05125 < 0.039 * 5 / 3 = 0.065
    assert_approx_eq(adjust_benjamini_hochberg(&raw)[2], 0.041 * 5.0 / 4.0, 1e-14, 0.0, "BH step-up min");
    let h5: f64 = 1.0 + 0.5 + 1.0 / 3.0 + 0.25 + 0.2;
    assert_approx_eq(adjust_benjamini_yekutieli(&raw)[0], (0.001_f64 * 5.0 * h5).min(1.0), 1e-13, 0.0, "BY");
    // BKY (2006) two-stage adaptive FDR check at Q=0.05
    let bky_q = adjust_two_stage_bky(&raw, 0.05);
    assert!(bky_q[0] <= 0.05 && bky_q[1] <= 0.05 && bky_q[4] > 0.05);
    assert!(bky_q.iter().all(|&v| v.is_finite() && (0.0..=1.0).contains(&v)));
}

#[test]
fn d1_oracle_standard_seven_procedures_match_r_4_5_2_and_papers() {
    use curvebook_doc::{
        AnalysisKind, AnalysisSpec, Cell, ColumnDesignHint, ColumnTable, DataSheet, PValueStackMethod, PValueStackSpec, TableArchetype,
    };
    use curvebook_stats::multiplicity::{adjust_hochberg, adjust_hommel, adjust_p_values};
    use curvebook_stats::pvalue_stack::analyze_pvalue_stack;
    use curvebook_stats::run_analysis;

    // D1 Provenance: black-box R 4.5.2 (2025-10-31) `stats::p.adjust(p, method = ...)` across all
    // seven standard names (`holm`, `hochberg`, `hommel`, `bonferroni`, `BH`, `fdr`, `BY`), plus
    // hand-computed Hochberg (1988), Hommel (1988), and Wright (1992) cases.
    struct OracleCase {
        name: &'static str,
        raw: &'static [f64],
        holm: &'static [f64],
        hochberg: &'static [f64],
        hommel: &'static [f64],
        bonferroni: &'static [f64],
        bh: &'static [f64],
        by: &'static [f64],
    }

    let cases = [
        OracleCase {
            name: "hochberg_1988_step_up",
            raw: &[0.01, 0.02, 0.04, 0.05],
            holm: &[0.04, 0.06, 0.08, 0.08],
            hochberg: &[0.04, 0.05, 0.05, 0.05],
            hommel: &[0.04, 0.05, 0.05, 0.05],
            bonferroni: &[0.04, 0.08, 0.16, 0.20],
            bh: &[0.04, 0.04, 0.05, 0.05],
            by: &[0.08333333333333333, 0.08333333333333333, 0.10416666666666666, 0.10416666666666666],
        },
        OracleCase {
            name: "hommel_1988_strict_improvement_over_hochberg",
            raw: &[0.01, 0.015, 0.05],
            holm: &[0.03, 0.03, 0.05],
            hochberg: &[0.03, 0.03, 0.05],
            hommel: &[0.0225, 0.03, 0.05],
            bonferroni: &[0.03, 0.045, 0.15],
            bh: &[0.0225, 0.0225, 0.05],
            by: &[0.04125, 0.04125, 0.09166666666666667],
        },
        OracleCase {
            name: "wright_1992_seven_hypotheses",
            raw: &[0.005, 0.011, 0.025, 0.030, 0.045, 0.20, 0.50],
            holm: &[0.035, 0.066, 0.125, 0.125, 0.135, 0.40, 0.50],
            hochberg: &[0.035, 0.066, 0.12, 0.12, 0.135, 0.40, 0.50],
            hommel: &[0.035, 0.06, 0.09, 0.09, 0.135, 0.40, 0.50],
            bonferroni: &[0.035, 0.077, 0.175, 0.21, 0.315, 1.0, 1.0],
            bh: &[0.035, 0.0385, 0.0525, 0.0525, 0.063, 0.23333333333333336, 0.50],
            by: &[0.09075, 0.099825, 0.136125, 0.136125, 0.16335, 0.605, 1.0],
        },
        OracleCase {
            name: "tied_values",
            raw: &[0.01, 0.01, 0.04, 0.04, 0.04, 0.25],
            holm: &[0.06, 0.06, 0.16, 0.16, 0.16, 0.25],
            hochberg: &[0.05, 0.05, 0.08, 0.08, 0.08, 0.25],
            hommel: &[0.05, 0.05, 0.08, 0.08, 0.08, 0.25],
            bonferroni: &[0.06, 0.06, 0.24, 0.24, 0.24, 1.0],
            bh: &[0.03, 0.03, 0.048, 0.048, 0.048, 0.25],
            by: &[0.0735, 0.0735, 0.1176, 0.1176, 0.1176, 0.6125],
        },
        OracleCase {
            name: "boundary_zeros_and_ones",
            raw: &[0.0, 0.0, 0.012, 0.5, 1.0, 1.0],
            holm: &[0.0, 0.0, 0.048, 1.0, 1.0, 1.0],
            hochberg: &[0.0, 0.0, 0.048, 1.0, 1.0, 1.0],
            hommel: &[0.0, 0.0, 0.048, 1.0, 1.0, 1.0],
            bonferroni: &[0.0, 0.0, 0.072, 1.0, 1.0, 1.0],
            bh: &[0.0, 0.0, 0.024, 0.75, 1.0, 1.0],
            by: &[0.0, 0.0, 0.0588, 1.0, 1.0, 1.0],
        },
        OracleCase {
            name: "singleton",
            raw: &[0.037],
            holm: &[0.037],
            hochberg: &[0.037],
            hommel: &[0.037],
            bonferroni: &[0.037],
            bh: &[0.037],
            by: &[0.037],
        },
        OracleCase {
            name: "unsorted_random_with_ties",
            raw: &[0.421, 0.0031, 0.019, 0.019, 0.87, 0.0004, 0.048, 0.132, 0.0082, 0.61],
            holm: &[1.0, 0.0279, 0.133, 0.133, 1.0, 0.004, 0.24, 0.528, 0.0656, 1.0],
            hochberg: &[0.87, 0.0279, 0.114, 0.114, 0.87, 0.004, 0.24, 0.528, 0.0656, 0.87],
            hommel: &[0.87, 0.0279, 0.114, 0.114, 0.87, 0.004, 0.24, 0.528, 0.0574, 0.87],
            bonferroni: &[1.0, 0.031, 0.19, 0.19, 1.0, 0.004, 0.48, 1.0, 0.082, 1.0],
            bh: &[0.52625, 0.0155, 0.038, 0.038, 0.87, 0.004, 0.08, 0.18857142857142858, 0.027333333333333338, 0.6777777777777778],
            by: &[
                1.0,
                0.04539900793650793,
                0.11130079365079364,
                0.11130079365079364,
                1.0,
                0.011715873015873016,
                0.2343174603174603,
                0.5523197278911565,
                0.0800584656084656,
                1.0,
            ],
        },
    ];

    for c in &cases {
        let holm = adjust_holm_bonferroni(c.raw);
        let hoch = adjust_hochberg(c.raw);
        let homm = adjust_hommel(c.raw);
        let bonf = adjust_bonferroni(c.raw);
        let bh = adjust_benjamini_hochberg(c.raw);
        let by = adjust_benjamini_yekutieli(c.raw);

        for (i, &exp) in c.holm.iter().enumerate() {
            assert_approx_eq(holm[i], exp, 1e-12, 1e-12, &format!("{} holm[{i}]", c.name));
            assert_approx_eq(hoch[i], c.hochberg[i], 1e-12, 1e-12, &format!("{} hochberg[{i}]", c.name));
            assert_approx_eq(homm[i], c.hommel[i], 1e-12, 1e-12, &format!("{} hommel[{i}]", c.name));
            assert_approx_eq(bonf[i], c.bonferroni[i], 1e-12, 1e-12, &format!("{} bonferroni[{i}]", c.name));
            assert_approx_eq(bh[i], c.bh[i], 1e-12, 1e-12, &format!("{} bh[{i}]", c.name));
            assert_approx_eq(by[i], c.by[i], 1e-12, 1e-12, &format!("{} by[{i}]", c.name));
            assert!(homm[i] >= c.raw[i] - 1e-15);
            assert!(homm[i] <= hoch[i] + 1e-15);
            assert!(hoch[i] <= holm[i] + 1e-15);
            assert!(holm[i] <= bonf[i] + 1e-15);
            assert!(bonf[i] <= 1.0);
        }

        let ps_hoch = analyze_pvalue_stack(c.raw, PValueStackMethod::Hochberg, 0.05).unwrap();
        let ps_homm = analyze_pvalue_stack(c.raw, PValueStackMethod::Hommel, 0.05).unwrap();
        for i in 0..c.raw.len() {
            assert_approx_eq(ps_hoch.rows[i].adjusted_p_or_q, hoch[i], 1e-12, 1e-12, &format!("{} ps_hoch[{i}]", c.name));
            assert_approx_eq(ps_homm.rows[i].adjusted_p_or_q, homm[i], 1e-12, 1e-12, &format!("{} ps_homm[{i}]", c.name));
        }
    }

    for proc in [
        MultiplicityProcedure::HolmBonferroni,
        MultiplicityProcedure::Hochberg,
        MultiplicityProcedure::Hommel,
        MultiplicityProcedure::Bonferroni,
        MultiplicityProcedure::BenjaminiHochbergFdr,
        MultiplicityProcedure::BenjaminiYekutieliFdr,
    ] {
        assert!(adjust_p_values(&[], proc, 0.05).0.is_empty());
        let with_nan = adjust_p_values(&[0.01, f64::NAN, 0.015, 0.05], proc, 0.05).0;
        let finite_only = adjust_p_values(&[0.01, 0.015, 0.05], proc, 0.05).0;
        assert!(with_nan[1].is_nan());
        assert_approx_eq(with_nan[0], finite_only[0], 1e-12, 1e-12, "nan excluded [0]");
        assert_approx_eq(with_nan[2], finite_only[1], 1e-12, 1e-12, "nan excluded [2]");
        assert_approx_eq(with_nan[3], finite_only[2], 1e-12, 1e-12, "nan excluded [3]");
    }

    let mut col = ColumnTable::new(ColumnDesignHint::default(), 1, 3).unwrap();
    for (r, p) in [0.01, 0.015, 0.05].into_iter().enumerate() {
        col.data_sets[0].cells[r][0] = Cell::number(p);
    }
    let sheet = DataSheet::new("ds-dep", "Dep", TableArchetype::Column(col)).unwrap();
    for method in [PValueStackMethod::Hochberg, PValueStackMethod::Hommel] {
        let spec =
            AnalysisSpec::new("res-dep", "ds-dep", AnalysisKind::PValueStack(PValueStackSpec { method, threshold: 0.05, column: None })).unwrap();
        let res = run_analysis(&sheet, &spec).unwrap();
        let notes: Vec<&str> = res.tabs.iter().flat_map(|t| t.footnotes.iter().map(String::as_str)).collect();
        assert!(
            notes
                .iter()
                .any(|n| n.contains("Sarkar & Chang 1997") && n.contains("Sarkar 1998") && n.contains("Holm") && n.contains("Benjamini–Yekutieli")),
            "missing dependence note for {method:?}: {notes:?}"
        );
    }
}

// ============================================================================
// 9. Contingency (Fisher, Chi2, McNemar, CA Trend, Ratios, Wilson/CP, Kappa) & ROC
// ============================================================================

#[test]
fn oracle_contingency_fisher_chi2_mcnemar_kappa_and_ratios() {
    // D1 Provenance: R 4.5.2 (2025-10-31), fisher.test, chisq.test, mcnemar.test, prop.trend.test, binom.test, 2026-11-13
    let m2 = vec![vec![14, 6], vec![5, 15]];
    assert_approx_eq(fisher_exact_2x2(14, 6, 5, 15).unwrap(), 0.010_386_702_198_9, 1e-10, 1e-10, "Fisher 2x2 p");

    let c_no_yates = analyze_contingency(&m2, false, conf_95()).unwrap();
    assert_approx_eq(c_no_yates.chi_square, 8.120_300_751_88, 1e-10, 1e-10, "Pearson chi2");
    assert_approx_eq(c_no_yates.chi_square_p, 0.004_377_229_666_55, 1e-10, 1e-10, "Pearson chi2 p");
    assert_approx_eq(c_no_yates.fisher_exact_p.unwrap(), 0.010_386_702_198_9, 1e-10, 1e-10, "Fisher via contingency");

    let c_yates = analyze_contingency(&m2, true, conf_95()).unwrap();
    assert_approx_eq(c_yates.chi_square, 6.416_040_100_251, 1e-10, 1e-10, "Yates chi2");
    assert_approx_eq(c_yates.chi_square_p, 0.011_309_406_711_5, 1e-10, 1e-10, "Yates p");

    // 3x3 Fisher-Freeman-Halton via deterministic Monte Carlo (B = 10,000 draws -> exact p=0.004402 falls well inside MC tolerance)
    let m3_mod = vec![vec![8, 3, 2], vec![3, 9, 3], vec![2, 2, 9]];
    let p_mc_mod = fisher_exact_rxc(&m3_mod).unwrap();
    assert_approx_eq(p_mc_mod, 0.004_402_158_112_43, 0.003, 0.0, "Fisher RxC Monte Carlo moderate table");
    let m3x3 = vec![vec![10, 4, 2], vec![3, 12, 5], vec![1, 3, 14]];
    assert!(fisher_exact_rxc(&m3x3).unwrap() < 0.0005);

    // Cochran-Armitage trend test: returns signed (z, p) where z^2 = chi2 from R prop.trend.test
    let ca_counts = vec![vec![12, 18, 28, 35], vec![38, 32, 22, 15]];
    let (ca_z, ca_p) = cochran_armitage_trend(&ca_counts).unwrap();
    assert_approx_eq(ca_z.abs(), 5.008_685_050_698_61, 1e-10, 1e-10, "Cochran-Armitage |z|");
    assert_approx_eq(ca_z * ca_z, 25.086_925_937_091_735, 1e-10, 1e-10, "CA chi2");
    assert_approx_eq(ca_p, 5.480_316_77e-7, 1e-10, 1e-5, "CA p");

    // McNemar continuity-corrected chi2 and exact binomial p (b=18, c=5)
    let (mc_chi2, mc_p) = mcnemar_test(18, 5).unwrap();
    assert_approx_eq(mc_chi2, 6.260_869_565_217, 1e-10, 1e-10, "McNemar cc chi2");
    // Exact binomial 2 * sum_{k=0..5} C(23,k) / 2^23 = 2 * 44552 / 8388608 = 0.0106220245361328125
    // (C(23,0..5) = 1 + 23 + 253 + 1771 + 8855 + 33649; R 4.5.2 binom.test(5, 23)$p.value = 0.0106220245361328).
    assert_approx_eq(mc_p, 89_104.0 / 8_388_608.0, 1e-15, 1e-13, "McNemar exact binomial p");

    // Wilson score & Clopper-Pearson exact binomial CIs (18/25)
    let wil = wilson_score_ci(18, 25, conf_95());
    assert_approx_eq(wil.0, 0.524_233_948_096_384, 1e-10, 1e-10, "Wilson lo");
    assert_approx_eq(wil.1, 0.857_161_461_490_434, 1e-10, 1e-10, "Wilson hi");
    let cp = clopper_pearson_ci(18, 25, conf_95()).unwrap();
    assert_approx_eq(cp.0, 0.506_123_178_193_745, 1e-10, 1e-10, "Clopper-Pearson lo");
    assert_approx_eq(cp.1, 0.879_283_311_495_933, 1e-10, 1e-10, "Clopper-Pearson hi");

    // 2x2 Ratios: Odds ratio, Baptista-Pike CI, Newcombe RD CI
    let ratios = analyze_2x2_ratios(14, 6, 5, 15, conf_95()).unwrap();
    assert_approx_eq(ratios.odds_ratio.unwrap(), 7.0, 1e-12, 0.0, "OR");
    assert_approx_eq(ratios.relative_risk.unwrap(), 2.8, 1e-12, 0.0, "RR");
    assert_approx_eq(ratios.risk_difference, 0.45, 1e-12, 0.0, "RD");
    let rd_ci = ratios.rd_newcombe_ci.unwrap();
    assert_approx_eq(rd_ci.0, 0.140_517_901_892_704, 1e-10, 1e-10, "Newcombe RD lo");
    assert_approx_eq(rd_ci.1, 0.657_266_667_343_524, 1e-10, 1e-10, "Newcombe RD hi");
    // D1 Provenance: R 4.5.2 (2025-10-31) exact Fisher noncentral hypergeometric `lchoose` + `uniroot`
    // (Baptista & Pike 1977), verified 2026-11-27 (`crates/stats/tests/reference/stats_extended_oracles.R`).
    let bp_ci = baptista_pike_or_ci(14, 6, 5, 15, conf_95()).unwrap();
    assert_approx_eq(bp_ci.0, 1.489_289_241_422, 1e-7, 1e-7, "Baptista-Pike OR CI lo");
    assert_approx_eq(bp_ci.1, 31.301_093_258_306, 1e-7, 1e-7, "Baptista-Pike OR CI hi");

    // Cohen's kappa (unweighted & quadratic) & Fleiss' kappa
    let k_mat = vec![vec![20, 3, 1], vec![2, 18, 2], vec![0, 3, 16]];
    let ku = cohens_kappa(&k_mat, KappaWeighting::Unweighted, conf_95()).unwrap();
    assert_approx_eq(ku.kappa, 0.745_370_370_370_370, 1e-11, 1e-11, "Cohen kappa");
    let kq = cohens_kappa(&k_mat, KappaWeighting::Quadratic, conf_95()).unwrap();
    assert_approx_eq(kq.kappa, 0.832_412_523_020_258, 1e-11, 1e-11, "Quadratic weighted kappa");

    let f_mat = vec![vec![4, 0, 0], vec![3, 1, 0], vec![0, 4, 0], vec![0, 1, 3], vec![0, 0, 4], vec![2, 2, 0]];
    let fk = fleiss_kappa(&f_mat, conf_95()).unwrap();
    assert_approx_eq(fk.kappa, 0.581_151_832_460_733, 1e-11, 1e-11, "Fleiss kappa");
}

#[test]
fn oracle_koopman_rr_ci_exact_score() {
    // D1 Provenance: Koopman (1984) Biometrics 40:513-517 exact constrained-MLE chi-square score inversion, R 4.5.2, 2026-11-13
    let rr_ci = koopman_rr_ci(14, 6, 5, 15, conf_95()).unwrap();
    assert_approx_eq(rr_ci.0, 1.346_313_221_566_485, 1e-6, 1e-6, "Koopman RR lo");
    assert_approx_eq(rr_ci.1, 6.499_947_761_835_175, 1e-6, 1e-6, "Koopman RR hi");
}

#[test]
fn oracle_roc_curve_auc_delong_and_hanley_mcneil() {
    // D1 Provenance: R 4.5.2 (2025-10-31) exact DeLong (1988) structural placement calculation, 2026-11-13
    let ctrl_a = [1.2, 1.8, 2.1, 2.5, 2.9, 3.3, 3.6, 4.1];
    let case_a = [2.7, 3.4, 3.9, 4.4, 4.8, 5.2, 5.9, 6.3, 6.8, 7.4];
    let ctrl_b = [2.0, 2.5, 2.2, 3.1, 2.8, 3.5, 3.4, 4.3];
    let case_b = [2.5, 3.0, 3.2, 3.8, 4.0, 4.5, 4.9, 5.1, 5.6, 6.0];

    let roc_dl = roc_curve_analysis(&ctrl_a, &case_a, RocCiMethod::DeLong, conf_95()).unwrap();
    assert_approx_eq(roc_dl.auc, 0.9125, 1e-12, 0.0, "ROC AUC");
    assert_approx_eq(roc_dl.se, 0.066_181_268_629_880, 1e-11, 1e-11, "DeLong SE");
    assert_approx_eq(roc_dl.ci.0, 0.782_787_097_034_265, 1e-10, 1e-10, "DeLong CI lo");
    assert_approx_eq(roc_dl.ci.1, 1.0, 1e-12, 0.0, "DeLong CI hi clamped");

    let roc_hm = roc_curve_analysis(&ctrl_a, &case_a, RocCiMethod::HanleyMcNeil, conf_95()).unwrap();
    assert_approx_eq(roc_hm.auc, 0.9125, 1e-12, 0.0, "HM AUC");
    assert_approx_eq(roc_hm.se, 0.071_092_310_224_061, 1e-11, 1e-11, "Hanley-McNeil SE");
    assert_approx_eq(roc_hm.ci.0, 0.773_161_632_383_092, 1e-10, 1e-10, "HM CI lo");

    let roc_b = roc_curve_analysis(&ctrl_b, &case_b, RocCiMethod::DeLong, conf_95()).unwrap();
    assert_approx_eq(roc_b.auc, 0.818_75, 1e-12, 0.0, "ROC B AUC");

    let paired_cmp = compare_roc_delong_paired(&roc_dl, &roc_b).unwrap();
    assert!(paired_cmp.correlated);
    assert_approx_eq(paired_cmp.auc_diff, 0.093_75, 1e-12, 0.0, "DeLong diff");
    assert_approx_eq(paired_cmp.se_diff, 0.047_546_447_633_232, 1e-10, 1e-10, "DeLong paired SE diff");
    assert_approx_eq(paired_cmp.z_statistic, 1.971_756_138_821_913, 1e-10, 1e-10, "DeLong z");
    assert_approx_eq(paired_cmp.p_value, 0.048_637_451_596_446, 1e-9, 1e-9, "DeLong p");

    let unp_cmp = compare_roc_unpaired(&roc_dl, &roc_b);
    assert!(!unp_cmp.correlated && unp_cmp.se_diff > paired_cmp.se_diff);
}

// ============================================================================
// 10. Kaplan-Meier, Greenwood CI, Number-at-Risk, Log-Rank, Gehan, Cox PH
// ============================================================================

fn build_km_obs() -> Vec<SurvivalObservation> {
    let times = [2.0, 4.0, 6.0, 6.0, 8.0, 10.0, 12.0, 15.0, 18.0, 20.0];
    let events = [true, true, true, false, true, false, true, true, false, true];
    times
        .iter()
        .zip(events.iter())
        .enumerate()
        .map(|(row, (&time, &ev))| SurvivalObservation { row, time, status: if ev { SurvivalStatus::Event } else { SurvivalStatus::Censored } })
        .collect()
}

#[test]
fn oracle_kaplan_meier_greenwood_and_cox_ph() {
    // D1 Provenance: R 4.5.2 (2025-10-31), survival 3.8.3 (survfit, coxph, cox.zph), 2026-11-13
    let km_obs = build_km_obs();
    let km_ll = kaplan_meier_curve("Cohort", &km_obs, true, conf_95()).unwrap();
    let km_pl = kaplan_meier_curve("Cohort", &km_obs, false, conf_95()).unwrap();
    assert_approx_eq(km_ll.median_survival.unwrap(), 12.0, 1e-12, 0.0, "KM median step");
    // Step times: t=2, 4, 6, 8, 10, 12, 15, 18, 20; check event steps matching survfit:
    let ev_steps_ll: Vec<_> = km_ll.steps.iter().filter(|s| s.n_events > 0).collect();
    let ev_steps_pl: Vec<_> = km_pl.steps.iter().filter(|s| s.n_events > 0).collect();
    assert_eq!(ev_steps_ll[0].n_at_risk, 10);
    assert_approx_eq(ev_steps_ll[0].survival, 0.9, 1e-12, 0.0, "S(2)");
    assert_approx_eq(ev_steps_ll[0].greenwood_se, 0.094_868_329_805_051_4, 1e-11, 1e-11, "SE(2)");
    assert_approx_eq(ev_steps_ll[0].ci_lower, 0.473_009_271_362_050_6, 1e-9, 1e-9, "log-log CI lo(2)");
    assert_approx_eq(ev_steps_ll[0].ci_upper, 0.985_281_393_367_343, 1e-9, 1e-9, "log-log CI hi(2)");
    assert_approx_eq(ev_steps_pl[0].ci_lower, 0.714_061_490_308_631_6, 1e-9, 1e-9, "linear CI lo(2)");
    assert_approx_eq(ev_steps_ll[4].time, 12.0, 1e-12, 0.0, "t=12");
    assert_eq!(ev_steps_ll[4].n_at_risk, 4);
    assert_approx_eq(ev_steps_ll[4].survival, 0.4375, 1e-12, 0.0, "S(12)");
    assert_approx_eq(ev_steps_ll[4].greenwood_se, 0.174_739_389_282_058_2, 1e-11, 1e-11, "SE(12)");
    assert_approx_eq(ev_steps_ll[4].ci_lower, 0.118_715_217_914_817_7, 1e-9, 1e-9, "log-log CI lo(12)");
    assert_approx_eq(ev_steps_pl[4].ci_lower, 0.095_017_090_326_641_7, 1e-9, 1e-9, "linear CI lo(12)");
    assert_approx_eq(ev_steps_pl[4].ci_upper, 0.779_982_909_673_358, 1e-9, 1e-9, "linear CI hi(12)");
    assert!(km_ll.median_ci.0.is_some());

    // Cox PH Breslow & Efron tie handling on tied times (t=4 x2, t=9 x2) vs R survival::coxph
    let cox_times = [4.0, 4.0, 7.0, 9.0, 9.0, 12.0, 15.0, 18.0, 20.0, 22.0, 25.0, 28.0];
    let cox_ev = [true, true, false, true, true, true, false, true, true, false, true, true];
    let cox_trt = [1.0, 0.0, 1.0, 1.0, 0.0, 0.0, 1.0, 0.0, 1.0, 0.0, 0.0, 1.0];
    let cox_age = [62.0, 55.0, 48.0, 70.0, 64.0, 58.0, 51.0, 66.0, 60.0, 49.0, 63.0, 57.0];
    let subjects: Vec<CoxSubject> = (0..12).map(|i| CoxSubject { time: cox_times[i], event: cox_ev[i], x: vec![cox_trt[i], cox_age[i]] }).collect();
    let names = vec![String::from("trt"), String::from("age")];

    let c_br = cox_ph_regression(&subjects, &names, CoxTieMethod::Breslow, conf_95()).unwrap();
    assert!(c_br.converged);
    assert_approx_eq(c_br.log_lik_null, -14.999_052_057_417_689, 1e-9, 1e-9, "Cox Breslow null logLik");
    assert_approx_eq(c_br.log_lik_model, -13.460_038_715_032_649, 1e-9, 1e-9, "Cox Breslow model logLik");
    assert_approx_eq(c_br.covariates[0].beta, -0.214_780_549_246_195_4, 1e-7, 1e-7, "Cox Breslow beta trt");
    assert_approx_eq(c_br.covariates[1].beta, 0.114_820_791_877_411_6, 1e-7, 1e-7, "Cox Breslow beta age");
    assert_approx_eq(c_br.covariates[0].se, 0.743_819_048_494_277_9, 1e-7, 1e-7, "Cox Breslow se trt");
    assert_approx_eq(c_br.covariates[1].se, 0.074_251_054_864_112_9, 1e-7, 1e-7, "Cox Breslow se age");
    assert_approx_eq(c_br.concordance.unwrap(), 2.0 / 3.0, 1e-9, 0.0, "Cox C-index");

    let c_ef = cox_ph_regression(&subjects, &names, CoxTieMethod::Efron, conf_95()).unwrap();
    assert!(c_ef.converged);
    assert_approx_eq(c_ef.log_lik_null, -14.794_257_644_771_676, 1e-9, 1e-9, "Cox Efron null logLik");
    assert_approx_eq(c_ef.log_lik_model, -13.165_056_313_512_805, 1e-9, 1e-9, "Cox Efron model logLik");
    assert_approx_eq(c_ef.covariates[0].beta, -0.172_781_250_260_603_3, 1e-7, 1e-7, "Cox Efron beta trt");
    assert_approx_eq(c_ef.covariates[1].beta, 0.119_425_996_222_400_5, 1e-7, 1e-7, "Cox Efron beta age");
    assert_approx_eq(c_ef.covariates[0].se, 0.746_341_656_196_286, 1e-7, 1e-7, "Cox Efron se trt");
    assert_approx_eq(c_ef.covariates[1].se, 0.075_004_256_292_423_3, 1e-7, 1e-7, "Cox Efron se age");
    assert_approx_eq(c_ef.concordance.unwrap(), 2.0 / 3.0, 1e-9, 0.0, "Cox Efron C-index");
    assert!(c_ef.global_schoenfeld_p.is_finite() && c_ef.global_schoenfeld_p > 0.3);

    let c_ex = cox_ph_regression(&subjects, &names, CoxTieMethod::Exact, conf_95()).unwrap();
    assert!(c_ex.converged);
    assert_approx_eq(c_ex.log_lik_null, -13.407_963_283_651_783, 1e-9, 1e-9, "Cox Exact null logLik");
    assert_approx_eq(c_ex.log_lik_model, -11.760_219_020_924_108, 1e-9, 1e-9, "Cox Exact model logLik");
    assert_approx_eq(c_ex.covariates[0].beta, -0.182_610_805_280_124_4, 1e-7, 1e-7, "Cox Exact beta trt");
    assert_approx_eq(c_ex.covariates[1].beta, 0.124_846_432_400_133_9, 1e-7, 1e-7, "Cox Exact beta age");
    assert_approx_eq(c_ex.covariates[0].se, 0.793_932_752_616_092_9, 1e-7, 1e-7, "Cox Exact se trt");
    assert_approx_eq(c_ex.covariates[1].se, 0.079_739_928_081_494_77, 1e-7, 1e-7, "Cox Exact se age");
    assert_approx_eq(c_ex.likelihood_ratio_chi2, 3.295_488_525_455_351, 1e-7, 1e-7, "Cox Exact LR");
    assert_approx_eq(c_ex.score_chi2, 3.035_931_093_670_372_5, 1e-6, 1e-6, "Cox Exact Score");
    assert_approx_eq(c_ex.wald_chi2, 2.735_096_419_031_38, 1e-6, 1e-6, "Cox Exact Wald");
    assert_approx_eq(c_ex.concordance.unwrap(), 2.0 / 3.0, 1e-9, 0.0, "Cox Exact C-index");
    assert!(c_ex.global_schoenfeld_p.is_finite() && c_ex.global_schoenfeld_p > 0.2);
}

#[test]
fn oracle_survival_logrank_gehan_trend_and_hr() {
    // D1 Provenance: R 4.5.2 (2025-10-31), survival 3.8.3 (survdiff) & analytical GBW weights, 2026-11-13
    let t_a = [2.0, 4.0, 6.0, 6.0, 8.0, 12.0, 15.0];
    let e_a = [true, true, true, false, true, true, false];
    let t_b = [3.0, 7.0, 9.0, 11.0, 14.0, 18.0, 22.0];
    let e_b = [true, false, true, true, false, true, false];
    let obs_a: Vec<SurvivalObservation> = t_a
        .iter()
        .zip(e_a.iter())
        .enumerate()
        .map(|(row, (&time, &ev))| SurvivalObservation { row, time, status: if ev { SurvivalStatus::Event } else { SurvivalStatus::Censored } })
        .collect();
    let obs_b: Vec<SurvivalObservation> = t_b
        .iter()
        .zip(e_b.iter())
        .enumerate()
        .map(|(row, (&time, &ev))| SurvivalObservation { row, time, status: if ev { SurvivalStatus::Event } else { SurvivalStatus::Censored } })
        .collect();

    let lr = compare_survival_curves(&[&obs_a, &obs_b], false).unwrap();
    assert_approx_eq(lr.chi_square, 1.505_247_524_739_479, 1e-10, 1e-10, "Log-rank chi2");
    assert_approx_eq(lr.p_value, 0.219_865_706_587_197, 1e-10, 1e-10, "Log-rank p");

    let gbw = compare_survival_curves(&[&obs_a, &obs_b], true).unwrap();
    assert_approx_eq(gbw.chi_square, 1.474_489_795_918_367, 1e-10, 1e-10, "Gehan-Breslow chi2");
    assert_approx_eq(gbw.p_value, 0.224_638_638_923_780, 1e-10, 1e-10, "Gehan-Breslow p");

    let hr = two_cohort_hazard_ratio(&obs_a, &obs_b, conf_95()).unwrap();
    assert!(hr.log_rank_hr > 1.0 && hr.mantel_haenszel_hr > 1.0);

    let obs_c = vec![
        SurvivalObservation { row: 0, time: 16.0, status: SurvivalStatus::Event },
        SurvivalObservation { row: 1, time: 20.0, status: SurvivalStatus::Event },
        SurvivalObservation { row: 2, time: 25.0, status: SurvivalStatus::Censored },
        SurvivalObservation { row: 3, time: 30.0, status: SurvivalStatus::Event },
    ];
    let lrt = log_rank_trend_test(&[&obs_a, &obs_b, &obs_c]).unwrap();
    assert_approx_eq(lrt.df, 1.0, 1e-15, 0.0, "trend df=1");
}

// ============================================================================
// 11. NIST StRD Linear Regression + Logistic & Poisson GLMs
// ============================================================================

#[test]
fn oracle_nist_strd_linear_and_logistic_poisson_glms() {
    let mut lin_sets = all_offline_linear_regression_benchmarks();
    if let Some(dir) = require_corpus_dir() {
        lin_sets.extend(load_corpus_linear_all(&dir).unwrap());
        assert!(lin_sets.len() >= 15);
    }

    for ds in lin_sets {
        let n = ds.y.len();
        let p = ds.certified_betas.len();
        let flat: Vec<f64> = ds.design_rows.iter().flat_map(|r| r.iter().copied()).collect();
        let x_mat = DenseMatrix::from_row_major(n, p, flat).unwrap();
        let names: Vec<String> = (0..p).map(|i| format!("B{i}")).collect();
        let res = multiple_linear_regression(&x_mat, &ds.y, &names, ds.has_intercept, p > 2, conf_95()).unwrap();

        let min_beta_lre = match ds.name.as_str() {
            "Filip" | "Wampler5" => 7.0,
            "Wampler3" | "Wampler4" => 8.0,
            _ if ds.name.contains("FilipScale") => 6.0,
            _ => 10.0,
        };
        for (j, &cert_b) in ds.certified_betas.iter().enumerate() {
            assert_lre_at_least(res.terms[j].estimate, cert_b, min_beta_lre, &format!("{} beta[{j}]", ds.name));
        }
        if ds.certified_residual_sd > 0.0 {
            assert_lre_at_least(res.residual_sd, ds.certified_residual_sd, 7.5, &format!("{} resid_sd", ds.name));
        } else {
            assert!(res.rss < 1e-14, "{} exact fit RSS={:.3e}", ds.name, res.rss);
        }
        if ds.certified_r_squared > 0.0 {
            assert_lre_at_least(res.r_squared, ds.certified_r_squared, 8.0, &format!("{} R2", ds.name));
        }
        if let Some(cert_f) = ds.certified_f {
            if cert_f.is_finite() {
                assert_lre_at_least(res.f_statistic, cert_f, 7.5, &format!("{} F", ds.name));
            } else {
                assert!(res.f_statistic.is_infinite() || res.f_statistic > 1e14, "{} exact fit F = {}", ds.name, res.f_statistic);
            }
        }
        assert!(res.durbin_watson > 0.0 && res.durbin_watson < 4.0);
    }

    // Simple OLS & separation-free Multiple Logistic GLM vs R 4.5.2 glm(..., family=binomial())
    // D1 Provenance: R 4.5.2 (2025-10-31), stats::glm(binomial/poisson), 2026-11-13
    let log_x1 = [-2.1, -1.7, -1.3, -1.0, -0.8, -0.5, -0.2, 0.0, 0.3, 0.5, 0.7, 1.0, 1.2, 1.5, 1.8, 2.2];
    let log_x2 = [0.4, 1.2, -0.5, 0.8, -1.1, 0.2, 1.5, -0.3, 0.9, -0.8, 1.1, -0.4, 0.6, 1.3, -0.2, 0.5];
    let log_y = [0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 1.0, 0.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0];
    let flat_log: Vec<f64> = (0..16).flat_map(|i| [1.0, log_x1[i], log_x2[i]]).collect();
    let x_log = DenseMatrix::from_row_major(16, 3, flat_log).unwrap();
    let t_log = vec![String::from("(Intercept)"), String::from("x1"), String::from("x2")];
    let lr_glm = multiple_logistic_regression(&x_log, &log_y, &t_log, true, conf_95()).unwrap();
    assert!(lr_glm.converged && !lr_glm.separation_detected);
    assert_approx_eq(lr_glm.terms[0].beta, 0.844_982_526_562_613, 1e-6, 1e-6, "Logistic b0");
    assert_approx_eq(lr_glm.terms[1].beta, 3.641_617_088_700_388, 1e-5, 1e-5, "Logistic b1");
    assert_approx_eq(lr_glm.terms[2].beta, -1.537_299_385_977_501, 1e-5, 1e-5, "Logistic b2");
    assert_approx_eq(lr_glm.terms[0].se, 1.051_332_525_380_925, 1e-5, 1e-5, "Logistic se0");
    assert_approx_eq(lr_glm.terms[1].se, 2.034_211_227_791_27, 1e-5, 1e-5, "Logistic se1");
    assert_approx_eq(lr_glm.terms[2].se, 1.394_197_156_024_166, 1e-5, 1e-5, "Logistic se2");
    assert_approx_eq(lr_glm.deviance_null, 21.930_054_632_846_662, 1e-7, 1e-7, "Logistic null dev");
    assert_approx_eq(lr_glm.deviance_residual, 7.374_654_252_959_001, 1e-7, 1e-7, "Logistic resid dev");
    assert_approx_eq(lr_glm.aic, 13.374_654_252_959_001, 1e-7, 1e-7, "Logistic AIC");
    assert_approx_eq(lr_glm.mcfadden_r2, 1.0 - lr_glm.log_lik_model / lr_glm.log_lik_null, 1e-12, 0.0, "McFadden R2");

    // Complete-separation safeguard in logistic IRLS
    let sep_x: Vec<f64> = [-3.0, -2.0, -1.0, 1.0, 2.0, 3.0].into_iter().flat_map(|x| [1.0, x]).collect();
    let sep_y = [0.0, 0.0, 0.0, 1.0, 1.0, 1.0];
    let sep_res = multiple_logistic_regression(
        &DenseMatrix::from_row_major(6, 2, sep_x).unwrap(),
        &sep_y,
        &[String::from("Intercept"), String::from("x")],
        false,
        conf_95(),
    )
    .unwrap();
    assert!(sep_res.separation_detected);

    // Poisson GLM vs R 4.5.2 glm(cnt ~ dose + grp, family=poisson())
    let p_dose = [0.0, 0.5, 1.0, 1.5, 2.0, 2.5, 3.0, 3.5, 4.0, 4.5];
    let p_grp = [0.0, 0.0, 1.0, 0.0, 1.0, 0.0, 1.0, 0.0, 1.0, 1.0];
    let p_cnt = [2.0, 3.0, 6.0, 4.0, 9.0, 7.0, 16.0, 11.0, 24.0, 31.0];
    let flat_p: Vec<f64> = (0..10).flat_map(|i| [1.0, p_dose[i], p_grp[i]]).collect();
    let pr = multiple_poisson_regression(
        &DenseMatrix::from_row_major(10, 3, flat_p).unwrap(),
        &p_cnt,
        &[String::from("(Intercept)"), String::from("dose"), String::from("grp")],
        true,
        conf_95(),
    )
    .unwrap();
    assert!(pr.converged);
    assert_approx_eq(pr.terms[0].beta, 0.749_680_492_934_879_6, 1e-8, 1e-8, "Poisson b0");
    assert_approx_eq(pr.terms[1].beta, 0.471_670_409_866_177_4, 1e-8, 1e-8, "Poisson b1");
    assert_approx_eq(pr.terms[2].beta, 0.558_907_126_289_269_4, 1e-8, 1e-8, "Poisson b2");
    assert_approx_eq(pr.terms[0].se, 0.278_157_377_713_065_8, 1e-5, 1e-5, "Poisson se0");
    assert_approx_eq(pr.terms[1].se, 0.085_278_876_947_264_7, 1e-5, 1e-5, "Poisson se1");
    assert_approx_eq(pr.terms[2].se, 0.243_887_759_923_725_2, 1e-5, 1e-5, "Poisson se2");
    assert_approx_eq(pr.deviance_null, 67.673_425_088_453_54, 1e-8, 1e-8, "Poisson null dev");
    assert_approx_eq(pr.deviance_residual, 0.139_579_855_176_866_5, 1e-8, 1e-8, "Poisson resid dev");
    assert_approx_eq(pr.aic, 45.701_381_627_738_93, 1e-8, 1e-8, "Poisson AIC");
    assert_approx_eq(pr.bic, 46.609_136_906_721_07, 1e-8, 1e-8, "Poisson BIC");
}

// ============================================================================
// 12. Multivariate: Correlations, PCA (Cov & Cor), Clustering
// ============================================================================

#[test]
fn oracle_multivariate_correlations_pca_and_clustering() {
    // D1 Provenance: R 4.5.2 (2025-10-31), cor.test, prcomp, hclust, 2026-11-13
    let v1 = [2.5, 0.5, 2.2, 1.9, 3.1, 2.3, 2.0, 1.0, 1.5, 1.1];
    let v2 = [2.4, 0.7, 2.9, 2.2, 3.0, 2.7, 1.6, 1.1, 1.6, 0.9];
    let v3 = [1.1, 0.2, 1.5, 1.0, 1.8, 1.3, 0.9, 0.5, 0.8, 0.4];

    let cp = pearson_correlation(&v1, &v2, conf_95()).unwrap();
    assert_approx_eq(cp.r, 0.925_929_272_692_246, 1e-11, 1e-11, "Pearson r");
    assert_approx_eq(cp.statistic, 6.933_928_134_229_092, 1e-10, 1e-10, "Pearson t");
    assert_approx_eq(cp.p_value, 0.000_120_345_426_202, 1e-10, 1e-10, "Pearson p");
    let pci = cp.ci.unwrap();
    assert_approx_eq(pci.0, 0.710_540_663_020_118, 1e-9, 1e-9, "Fisher z CI lo");
    assert_approx_eq(pci.1, 0.982_669_594_049_124, 1e-9, 1e-9, "Fisher z CI hi");

    let cs = spearman_correlation(&v1, &v2).unwrap();
    assert_approx_eq(cs.r, 0.917_937_370_956_898, 1e-11, 1e-11, "Spearman rho");
    assert_approx_eq(cs.p_value, 0.000_179_530_217_789, 1e-4, 5e-3, "Spearman p");

    let ck = kendall_tau_b(&v1, &v2).unwrap();
    assert_approx_eq(ck.r, 0.764_093_177_458_341, 1e-11, 1e-11, "Kendall tau-b");
    assert_approx_eq(ck.p_value, 0.002_263_469_812_035, 1e-4, 5e-3, "Kendall p");

    let o1: Vec<Option<f64>> = v1.iter().copied().map(Some).collect();
    let o2: Vec<Option<f64>> = v2.iter().copied().map(Some).collect();
    let o3: Vec<Option<f64>> = v3.iter().copied().map(Some).collect();
    let cmat = correlation_matrix(&[("V1", &o1), ("V2", &o2), ("V3", &o3)], false).unwrap();
    assert_approx_eq(cmat.r_matrix[0][1], cp.r, 1e-12, 0.0, "cmat[0][1]");
    assert!(cmat.fdr_q_matrix[0][1] < 0.001);

    // PCA (covariance & correlation modes) vs R prcomp
    let pca_flat: Vec<f64> = (0..10).flat_map(|i| [v1[i], v2[i], v3[i]]).collect();
    let pca_mat = DenseMatrix::from_row_major(10, 3, pca_flat).unwrap();
    let labels = vec![String::from("v1"), String::from("v2"), String::from("v3")];

    let pca_cov = pca_analysis(&pca_mat, &labels, false, None).unwrap();
    assert_approx_eq(pca_cov.eigenvalues[0], 1.527_789_433_860_495_4, 1e-10, 1e-10, "PCA cov eig0");
    assert_approx_eq(pca_cov.eigenvalues[1], 0.049_729_685_416_336_87, 1e-10, 1e-10, "PCA cov eig1");
    assert_approx_eq(pca_cov.eigenvalues[2], 0.007_258_658_500_944_59, 1e-10, 1e-10, "PCA cov eig2");
    assert_approx_eq(pca_cov.loadings[0][0].abs(), 0.620_005_693_337_111, 1e-10, 1e-10, "PCA cov |L00|");
    assert_approx_eq(pca_cov.loadings[1][0].abs(), 0.674_691_981_158_710, 1e-10, 1e-10, "PCA cov |L10|");
    assert_approx_eq(pca_cov.loadings[2][0].abs(), 0.400_479_301_324_928, 1e-10, 1e-10, "PCA cov |L20|");

    let pca_cor = pca_analysis(&pca_mat, &labels, true, Some(42)).unwrap();
    assert_approx_eq(pca_cor.eigenvalues[0], 2.899_967_227_595_084_7, 1e-10, 1e-10, "PCA cor eig0");
    assert_approx_eq(pca_cor.eigenvalues[1], 0.078_145_563_597_394_69, 1e-10, 1e-10, "PCA cor eig1");
    assert_approx_eq(pca_cor.eigenvalues[2], 0.021_887_208_807_521_76, 1e-10, 1e-10, "PCA cor eig2");
    assert_approx_eq(pca_cor.eigenvalues.iter().sum(), 3.0, 1e-11, 0.0, "PCA trace == p");
    assert_eq!(pca_cor.kaiser_components, 1);
    assert_eq!(pca_cor.parallel_analysis_components, Some(1));

    // Hierarchical clustering vs R stats::hclust
    let pts = vec![vec![0.0, 0.0], vec![0.0, 1.0], vec![3.0, 0.0], vec![5.0, 4.0], vec![5.0, 5.0]];
    let hc_exp = [
        (LinkageMethod::Single, [1.0, 1.0, 3.0, 4.472_135_954_999_58]),
        (LinkageMethod::Complete, [1.0, 1.0, 3.162_277_660_168_38, 7.071_067_811_865_476]),
        (LinkageMethod::Average, [1.0, 1.0, 3.081_138_830_084_19, 5.927_594_823_951_76]),
        (LinkageMethod::WardD2, [1.0, 1.0, 3.511_884_584_284_247, 8.947_997_913_872_502]),
    ];
    for (method, exp_h) in hc_exp {
        let merges = hierarchical_clustering(&pts, method).unwrap();
        assert_eq!(merges.len(), 4);
        for (i, &h) in exp_h.iter().enumerate() {
            assert_approx_eq(merges[i].distance, h, 1e-10, 1e-10, &format!("{method:?} merge[{i}]"));
        }
    }

    // Well-separated k-means++
    let km_pts = vec![
        vec![0.0, 0.0],
        vec![0.2, -0.1],
        vec![-0.2, 0.1],
        vec![10.0, 0.0],
        vec![10.1, 0.2],
        vec![9.9, -0.2],
        vec![0.0, 10.0],
        vec![0.1, 10.2],
        vec![-0.1, 9.8],
    ];
    let km = kmeans_pp(&km_pts, 3, 7).unwrap();
    assert!(km.mean_silhouette > 0.9);
}

// ============================================================================
// 13. End-to-End `run_analysis` Verification (Tables, Pairwise, Number-at-Risk, GLM/ROC/3-Way/Nested)
// ============================================================================

#[test]
fn oracle_end_to_end_run_analysis_sheets() {
    // 1. Two-group unpaired t-test sheet
    let mut col_t = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 7).unwrap();
    col_t.data_sets[0].title = String::from("Group A");
    col_t.data_sets[1].title = String::from("Group B");
    for (r, &v) in [23.1, 25.4, 21.8, 24.0, 26.2, 22.7].iter().enumerate() {
        *col_t.data_sets[0].cell_mut(r, 0).unwrap() = Cell::number(v);
    }
    for (r, &v) in [18.5, 20.1, 17.9, 21.3, 19.2, 18.8, 20.6].iter().enumerate() {
        *col_t.data_sets[1].cell_mut(r, 0).unwrap() = Cell::number(v);
    }
    let s_col = DataSheet::new("col-1", "Two Group", TableArchetype::Column(col_t)).unwrap();
    let sp_t = AnalysisSpec::new("res-t", "col-1", AnalysisKind::TwoGroupComparison(TwoGroupSpec::default())).unwrap();
    let res_t = run_analysis(&s_col, &sp_t).unwrap();
    assert_approx_eq(scalar_val(&res_t, "t"), 5.447_846_144_605_422, 1e-10, 1e-10, "sheet Student t");
    assert_approx_eq(scalar_val(&res_t, "PValue"), 0.000_201_493_168_147, 1e-10, 1e-10, "sheet Student p");

    // Verify curve fitting returns documented IncompatibleTable inside curvebook-stats
    let sp_fit = AnalysisSpec::new("res-fit", "col-1", AnalysisKind::LinearRegression(LinearRegressionSpec::default())).unwrap();
    assert!(matches!(run_analysis(&s_col, &sp_fit), Err(StatsError::IncompatibleTable { .. })));

    // 2. One-way ANOVA + Dunnett via run_analysis
    let mut col_ow = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 3, 5).unwrap();
    for (c, grp) in [[6.2, 6.5, 6.8, 7.1, 6.4], [7.9, 8.3, 8.0, 8.6, 8.2], [9.4, 9.8, 9.1, 9.6, 9.5]].iter().enumerate() {
        for (r, &v) in grp.iter().enumerate() {
            *col_ow.data_sets[c].cell_mut(r, 0).unwrap() = Cell::number(v);
        }
    }
    let s_ow = DataSheet::new("ow-1", "OneWay", TableArchetype::Column(col_ow)).unwrap();
    let sp_ow = AnalysisSpec::new(
        "res-ow",
        "ow-1",
        AnalysisKind::OneWayAnova(OneWayAnovaSpec {
            method: OneWayMethod::OrdinaryAnova,
            compute_effect_sizes: true,
            multiplicity: MultiplicitySpec {
                method: MultiplicityMethod::Dunnett { control_column: 0 },
                threshold: 0.05,
                report_confidence_intervals: true,
                control_column: None,
                selected_pairs: None,
            },
            ..OneWayAnovaSpec::default()
        }),
    )
    .unwrap();
    let res_ow = run_analysis(&s_ow, &sp_ow).unwrap();
    assert_eq!(res_ow.pairwise_comparisons.len(), 2);

    // 3. Survival table with NumberAtRisk tab (14 rows: 7 Arm A + 7 Arm B)
    let mut surv = SurvivalTable::new(2, 14).unwrap();
    surv.cohorts[0].title = String::from("Arm A");
    surv.cohorts[1].title = String::from("Arm B");
    let arm_a = [(2.0, 1.0), (4.0, 1.0), (6.0, 1.0), (6.0, 0.0), (8.0, 1.0), (12.0, 1.0), (15.0, 0.0)];
    let arm_b = [(3.0, 1.0), (7.0, 0.0), (9.0, 1.0), (11.0, 1.0), (14.0, 0.0), (18.0, 1.0), (22.0, 0.0)];
    for (r, (ta, ea)) in arm_a.into_iter().enumerate() {
        surv.times[r] = Cell::number(ta);
        *surv.cohorts[0].cell_mut(r, 0).unwrap() = Cell::number(ea);
    }
    for (r, (tb, eb)) in arm_b.into_iter().enumerate() {
        surv.times[7 + r] = Cell::number(tb);
        *surv.cohorts[1].cell_mut(7 + r, 0).unwrap() = Cell::number(eb);
    }
    let s_surv = DataSheet::new("surv-1", "Surv", TableArchetype::Survival(surv)).unwrap();
    let sp_surv = AnalysisSpec::new(
        "res-surv",
        "surv-1",
        AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier {
            log_rank_mantel_cox: true,
            gehan_breslow_wilcoxon: true,
            trend_test: false,
            asymmetrical_greenwood_ci: true,
            multiplicity: MultiplicitySpec::default(),
            mv_time_column: None,
            mv_status_column: None,
            mv_group_column: None,
            event_code: None,
            censored_code: None,
            treat_other_as: Default::default(),
            ratio_median_ci: false,
            mv_status_columns: Vec::new(),
            mv_group_columns: Vec::new(),
        }),
    )
    .unwrap();
    let res_surv = run_analysis(&s_surv, &sp_surv).unwrap();
    assert!(res_surv.tabs.iter().any(|t| t.kind == ResultTabKind::NumberAtRisk));

    // 4. Column sheet -> ROC curve & MultipleVariables sheet -> Logistic GLM & PCA
    let mut col_roc = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 10).unwrap();
    col_roc.data_sets[0].title = String::from("Control");
    col_roc.data_sets[1].title = String::from("Case");
    let ctrl_a = [1.2, 1.8, 2.1, 2.5, 2.9, 3.3, 3.6, 4.1];
    let case_a = [2.7, 3.4, 3.9, 4.4, 4.8, 5.2, 5.9, 6.3, 6.8, 7.4];
    for (i, &v) in ctrl_a.iter().enumerate() {
        *col_roc.data_sets[0].cell_mut(i, 0).unwrap() = Cell::number(v);
    }
    for (j, &v) in case_a.iter().enumerate() {
        *col_roc.data_sets[1].cell_mut(j, 0).unwrap() = Cell::number(v);
    }
    let s_roc = DataSheet::new("roc-1", "ROC", TableArchetype::Column(col_roc)).unwrap();
    let sp_roc = AnalysisSpec::new("res-roc", "roc-1", AnalysisKind::RocCurve(RocSpec { ci_method: RocCiMethod::DeLong })).unwrap();
    let res_roc = run_analysis(&s_roc, &sp_roc).unwrap();
    assert_approx_eq(scalar_val(&res_roc, "Area under ROC curve (AUC)"), 0.9125, 1e-11, 0.0, "sheet ROC AUC");
}

#[test]
fn oracle_end_to_end_run_analysis_multifactor_mv_and_nested() {
    let ctrl_a = [1.2, 1.8, 2.1, 2.5, 2.9, 3.3, 3.6, 4.1];
    let case_a = [2.7, 3.4, 3.9, 4.4, 4.8, 5.2, 5.9, 6.3, 6.8, 7.4];
    let mut mv = MultipleVariablesTable::new(3, 18).unwrap();
    mv.variables[0].title = String::from("Marker");
    mv.variables[1].title = String::from("Outcome");
    mv.variables[2].title = String::from("Covariate");
    for (i, &v) in ctrl_a.iter().enumerate() {
        mv.variables[0].cells[i] = Cell::number(v);
        mv.variables[1].cells[i] = Cell::number(0.0);
        mv.variables[2].cells[i] = Cell::number((i as f64 - 3.5) * 0.4 + if i % 2 == 0 { 0.5 } else { -0.5 });
    }
    for (j, &v) in case_a.iter().enumerate() {
        let i = ctrl_a.len() + j;
        mv.variables[0].cells[i] = Cell::number(v);
        mv.variables[1].cells[i] = Cell::number(1.0);
        mv.variables[2].cells[i] = Cell::number((j as f64 - 4.5) * 0.3 + if j % 2 == 0 { -0.4 } else { 0.4 });
    }
    let s_mv = DataSheet::new("mv-1", "MV", TableArchetype::MultipleVariables(mv)).unwrap();

    // 5. Three-way GroupedTable + Missing-value RM Two-Way REML fallback + Nested Table + Contingency Table
    let mut g3 = GroupedTable::new(SubcolumnMode::RawReplicates(2), 4, 2).unwrap();
    g3.row_factor_title = String::from("Time");
    g3.row_titles = vec![String::from("Early"), String::from("Late")];
    for c in 0..4 {
        for r in 0..2 {
            for s in 0..2 {
                let y = 10.0 + (c as f64) * 2.0 + (r as f64) * 3.0 + (s as f64) * 0.2;
                *g3.data_sets[c].cell_mut(r, s).unwrap() = Cell::number(y);
            }
        }
    }
    let s_g3 = DataSheet::new("g3-1", "ThreeWay", TableArchetype::Grouped(g3)).unwrap();
    let sp_g3 = AnalysisSpec::new(
        "res-g3",
        "g3-1",
        AnalysisKind::FactorialAnova(FactorialAnovaSpec { three_way: true, max_interaction_order: 3, ..FactorialAnovaSpec::default() }),
    )
    .unwrap();
    let res_g3 = run_analysis(&s_g3, &sp_g3).unwrap();
    assert!(res_g3.tabs.iter().any(|t| t.title == "Three-way ANOVA"));

    // GroupedTable with missing replicate -> REML mixed-effects fallback
    let mut g_rm = GroupedTable::new(SubcolumnMode::RawReplicates(4), 2, 2).unwrap();
    for s in 0..4 {
        for r in 0..2 {
            for c in 0..2 {
                if s == 3 && r == 1 && c == 1 {
                    continue;
                }
                *g_rm.data_sets[c].cell_mut(r, s).unwrap() = Cell::number(5.0 + (s as f64) + (r as f64) * 2.0 + (c as f64) * 3.0);
            }
        }
    }
    let s_rm = DataSheet::new("grm-1", "MissingRM", TableArchetype::Grouped(g_rm)).unwrap();
    let sp_rm = AnalysisSpec::new(
        "res-grm",
        "grm-1",
        AnalysisKind::FactorialAnova(FactorialAnovaSpec {
            repeated_measures: RepeatedMeasuresDesign::BothFactorsMatched,
            fit_reml_on_missing: true,
            ..FactorialAnovaSpec::default()
        }),
    )
    .unwrap();
    let res_rm = run_analysis(&s_rm, &sp_rm).unwrap();
    assert!(res_rm.scalars.iter().any(|s| s.key == "REML ICC"));

    // Contingency sheet Fisher exact
    let mut ctab = ContingencyTable::new(2, 2).unwrap();
    for (r, row) in [[14u64, 6], [5, 15]].iter().enumerate() {
        for (c, &v) in row.iter().enumerate() {
            *ctab.data_sets[c].cell_mut(r, 0).unwrap() = Cell::number(v as f64);
        }
    }
    let s_cont = DataSheet::new("cont-1", "Cont", TableArchetype::Contingency(ctab)).unwrap();
    let sp_cont = AnalysisSpec::new(
        "res-cont",
        "cont-1",
        AnalysisKind::Contingency(ContingencySpec {
            method: ContingencyMethod::FisherExact,
            compute_odds_and_risk_ratios: true,
            compute_sensitivity_specificity: true,
            compute_phi_and_cramers_v: true,
            expected_proportions: None,
            null_proportion: None,
        }),
    )
    .unwrap();
    let res_cont = run_analysis(&s_cont, &sp_cont).unwrap();
    assert_approx_eq(scalar_val(&res_cont, "Fisher's exact P"), 0.010_386_702_198_9, 1e-10, 1e-10, "sheet Fisher p");

    // Verify GLM Logistic through run_analysis on MultipleVariablesTable
    let sp_glm = AnalysisSpec::new(
        "res-glm",
        "mv-1",
        AnalysisKind::GeneralizedLinearModel(GlmSpec {
            family: GlmFamily::Logistic,
            response_column: 1,
            predictor_columns: vec![0, 2],
            reference_levels: Vec::new(),
            compute_vif: true,
            ..Default::default()
        }),
    )
    .unwrap();
    let res_glm = run_analysis(&s_mv, &sp_glm).unwrap();
    assert!(res_glm.scalars.iter().any(|s| s.key == "McFadden R squared"));

    // Verify Multivariate PCA through run_analysis
    let sp_pca = AnalysisSpec::new(
        "res-pca",
        "mv-1",
        AnalysisKind::Multivariate(MultivariateSpec::Pca {
            standardize: true,
            parallel_analysis_seed: Some(9),
            pcr_outcome_column: None,
            retention_rule: Default::default(),
            emit_extra_matrices: false,
        }),
    )
    .unwrap();
    let res_pca = run_analysis(&s_mv, &sp_pca).unwrap();
    assert!(res_pca.tabs.iter().any(|t| !t.rows.is_empty()));

    // Verify Nested sheet through run_analysis
    let mut nt = NestedTable::new(2, 3, 3).unwrap();
    for g in 0..2 {
        for u in 0..3 {
            for r in 0..3 {
                nt.groups[g].cells[r][u] = Cell::number(10.0 * (g as f64 + 1.0) + (u as f64) * 0.5 + (r as f64) * 0.1);
            }
        }
    }
    let s_nt = DataSheet::new("nt-1", "Nested", TableArchetype::Nested(nt)).unwrap();
    let sp_nt = AnalysisSpec::new(
        "res-nt",
        "nt-1",
        AnalysisKind::NestedComparison(NestedAnalysisSpec { two_group_t_test: true, ..NestedAnalysisSpec::default() }),
    )
    .unwrap();
    let res_nt = run_analysis(&s_nt, &sp_nt).unwrap();
    assert!(res_nt.scalars.iter().any(|s| s.key == "Nested t"));
    let _ = ResultCell::Empty;
}

#[test]
fn issue_78_one_way_control_vs_all_bonferroni_sidak_holm_sidak_and_unadjusted_oracles() {
    // Textbook D1 oracles for many-to-one control-versus-all families (m = k - 1):
    // - Bonferroni single-step: min(1, m * p), CI alpha_comp = alpha / m (Dunn 1961, JASA 56:52-64)
    // - Šidák single-step: 1 - (1 - p)^m, CI alpha_comp = 1 - (1 - alpha)^(1/m) (Šidák 1967, JASA 62:626-633)
    // - Holm–Šidák step-down: running max of 1 - (1 - p_(r))^(m - r + 1) (Holm 1979; Holland & Copenhaver 1987)
    // - Unadjusted Fisher LSD: p_adj = p_raw, CI alpha_comp = alpha (Fisher 1935)
    let groups_raw: &[(&str, &[f64])] = &[
        ("TrtA", &[14.2, 15.1, 13.8, 14.9, 15.5]),
        ("Ctrl", &[10.1, 10.8, 9.7, 10.4, 11.0]),
        ("TrtB", &[11.9, 12.6, 11.4, 12.2, 12.9]),
        ("TrtC", &[10.6, 11.1, 10.2, 10.9, 11.3]),
    ];
    let mut ct = ColumnTable::new(ColumnDesignHint::default(), 4, 5).unwrap();
    for (c, (title, vals)) in groups_raw.iter().enumerate() {
        ct.data_sets[c].title = (*title).to_owned();
        for (r, &v) in vals.iter().enumerate() {
            ct.data_sets[c].cells[r][0] = Cell::number(v);
        }
    }
    let sheet = DataSheet::new("col-78", "ControlVsAll", TableArchetype::Column(ct)).unwrap();

    // Compute independent reference pooled MSE, df, raw two-sided Student t p-values, and SEs.
    let k = 4_usize;
    let n = 5.0_f64;
    let df = (k * 5 - k) as f64; // 16.0
    let means: Vec<f64> = groups_raw.iter().map(|(_, v)| v.iter().sum::<f64>() / n).collect();
    let ss_within: f64 = groups_raw.iter().enumerate().map(|(i, (_, v))| v.iter().map(|&x| (x - means[i]).powi(2)).sum::<f64>()).sum();
    let mse = ss_within / df;
    let se = (mse * (2.0 / n)).sqrt();
    let ctrl = 1_usize;
    let treats = [0_usize, 2, 3];
    let raw_p: Vec<f64> = treats.iter().map(|&t| student_t_two_sided_p((means[t] - means[ctrl]) / se, df).unwrap()).collect();
    let m = 3.0_f64;

    let run_one = |mult: MultiplicitySpec, selected: Vec<usize>| {
        let mut sp = AnalysisSpec::new(
            "res-78",
            "col-78",
            AnalysisKind::OneWayAnova(OneWayAnovaSpec {
                method: OneWayMethod::OrdinaryAnova,
                compute_effect_sizes: false,
                multiplicity: mult,
                ..OneWayAnovaSpec::default()
            }),
        )
        .unwrap();
        sp.selected_data_sets = selected;
        run_analysis(&sheet, &sp)
    };

    // 1. Bonferroni (m = 3 vs control col 1)
    let res_bonf = run_one(
        MultiplicitySpec {
            method: MultiplicityMethod::Bonferroni,
            threshold: 0.05,
            report_confidence_intervals: true,
            control_column: Some(ctrl),
            selected_pairs: None,
        },
        vec![],
    )
    .unwrap();
    assert_eq!(res_bonf.pairwise_comparisons.len(), 3);
    let t_bonf = student_t_two_sided_isf(0.05 / m, df).unwrap();
    let mc_bonf = res_bonf.tabs.iter().find(|t| t.id == "multiple-comparisons").unwrap();
    for (idx, &tr) in treats.iter().enumerate() {
        let rec = &res_bonf.pairwise_comparisons[idx];
        assert_eq!((rec.group_a, rec.group_b), (tr, ctrl));
        assert_approx_eq(rec.raw_p_or_q, (m * raw_p[idx]).min(1.0), 1e-12, 1e-12, "Bonferroni vs-ctrl p");
        let diff = means[tr] - means[ctrl];
        if let ResultCell::ConfidenceInterval { lower: curvebook_doc::CiBound::Finite(lo), upper: curvebook_doc::CiBound::Finite(hi) } =
            mc_bonf.rows[idx][6]
        {
            assert_approx_eq(lo, diff - t_bonf * se, 1e-10, 1e-10, "Bonferroni vs-ctrl CI lo");
            assert_approx_eq(hi, diff + t_bonf * se, 1e-10, 1e-10, "Bonferroni vs-ctrl CI hi");
        } else {
            panic!("expected finite Bonferroni CI");
        }
    }

    // 2. Šidák (m = 3 vs control col 1)
    let res_sid = run_one(
        MultiplicitySpec {
            method: MultiplicityMethod::Sidak,
            threshold: 0.05,
            report_confidence_intervals: true,
            control_column: Some(ctrl),
            selected_pairs: None,
        },
        vec![],
    )
    .unwrap();
    assert_eq!(res_sid.pairwise_comparisons.len(), 3);
    let t_sid = student_t_two_sided_isf(1.0 - (1.0 - 0.05_f64).powf(1.0 / m), df).unwrap();
    let mc_sid = res_sid.tabs.iter().find(|t| t.id == "multiple-comparisons").unwrap();
    for (idx, &tr) in treats.iter().enumerate() {
        let want_p = 1.0 - (1.0 - raw_p[idx]).powf(m);
        assert_approx_eq(res_sid.pairwise_comparisons[idx].raw_p_or_q, want_p, 1e-12, 1e-12, "Sidak vs-ctrl p");
        let diff = means[tr] - means[ctrl];
        if let ResultCell::ConfidenceInterval { lower: curvebook_doc::CiBound::Finite(lo), upper: curvebook_doc::CiBound::Finite(hi) } =
            mc_sid.rows[idx][6]
        {
            assert_approx_eq(lo, diff - t_sid * se, 1e-10, 1e-10, "Sidak vs-ctrl CI lo");
            assert_approx_eq(hi, diff + t_sid * se, 1e-10, 1e-10, "Sidak vs-ctrl CI hi");
        } else {
            panic!("expected finite Sidak CI");
        }
    }

    // 3. Holm–Šidák step-down (m = 3 vs control col 1)
    let res_hs = run_one(
        MultiplicitySpec {
            method: MultiplicityMethod::HolmSidak,
            threshold: 0.05,
            report_confidence_intervals: false,
            control_column: Some(ctrl),
            selected_pairs: None,
        },
        vec![],
    )
    .unwrap();
    let mut ord: Vec<usize> = (0..3).collect();
    ord.sort_by(|&a, &b| raw_p[a].total_cmp(&raw_p[b]));
    let mut want_hs = [0.0_f64; 3];
    let mut run_max = 0.0_f64;
    for (rank, &idx) in ord.iter().enumerate() {
        let mult_r = (3 - rank) as f64;
        run_max = run_max.max(1.0 - (1.0 - raw_p[idx]).powf(mult_r)).min(1.0);
        want_hs[idx] = run_max;
    }
    for idx in 0..3 {
        assert_approx_eq(res_hs.pairwise_comparisons[idx].raw_p_or_q, want_hs[idx], 1e-12, 1e-12, "Holm-Sidak vs-ctrl p");
    }

    // 4. Unadjusted Fisher LSD (m = 3 vs control col 1)
    let res_lsd = run_one(
        MultiplicitySpec {
            method: MultiplicityMethod::FisherLsd,
            threshold: 0.05,
            report_confidence_intervals: true,
            control_column: Some(ctrl),
            selected_pairs: None,
        },
        vec![],
    )
    .unwrap();
    assert_eq!(res_lsd.pairwise_comparisons.len(), 3);
    let t_lsd = student_t_two_sided_isf(0.05, df).unwrap();
    let mc_lsd = res_lsd.tabs.iter().find(|t| t.id == "multiple-comparisons").unwrap();
    for (idx, &tr) in treats.iter().enumerate() {
        assert_approx_eq(res_lsd.pairwise_comparisons[idx].raw_p_or_q, raw_p[idx], 1e-12, 1e-12, "Fisher LSD vs-ctrl p");
        let diff = means[tr] - means[ctrl];
        if let ResultCell::ConfidenceInterval { lower: curvebook_doc::CiBound::Finite(lo), upper: curvebook_doc::CiBound::Finite(hi) } =
            mc_lsd.rows[idx][6]
        {
            assert_approx_eq(lo, diff - t_lsd * se, 1e-10, 1e-10, "Fisher LSD vs-ctrl CI lo");
            assert_approx_eq(hi, diff + t_lsd * se, 1e-10, 1e-10, "Fisher LSD vs-ctrl CI hi");
        } else {
            panic!("expected finite Fisher LSD CI");
        }
    }

    // 5. Subset selection preserves sheet data-set index; excluded control & incompatible methods error.
    let res_sub = run_one(
        MultiplicitySpec {
            method: MultiplicityMethod::Bonferroni,
            threshold: 0.05,
            report_confidence_intervals: false,
            control_column: Some(1),
            selected_pairs: None,
        },
        vec![3, 1, 0],
    )
    .unwrap();
    assert_eq!(res_sub.pairwise_comparisons.len(), 2);
    assert!(res_sub.pairwise_comparisons.iter().all(|p| p.group_b == 1));
    assert!(
        run_one(
            MultiplicitySpec {
                method: MultiplicityMethod::Bonferroni,
                threshold: 0.05,
                report_confidence_intervals: false,
                control_column: Some(2),
                selected_pairs: None
            },
            vec![3, 1, 0],
        )
        .is_err()
    );
    for bad_method in [MultiplicityMethod::TukeyHsd, MultiplicityMethod::GamesHowell, MultiplicityMethod::LinearTrend, MultiplicityMethod::None] {
        assert!(matches!(
            run_one(
                MultiplicitySpec {
                    method: bad_method,
                    threshold: 0.05,
                    report_confidence_intervals: false,
                    control_column: Some(1),
                    selected_pairs: None
                },
                vec![],
            ),
            Err(StatsError::IncompatibleAnalysisSpec { .. })
        ));
    }

    // 6. RM one-way (sphericity-assumed, GG paired contrasts, and REML) honors control_column (m = 3).
    // Cross-validated against R 4.5.2 `aov(y ~ g + Error(s/g))` & `t.test` with step-down Holm-Šídák (`k = 3, 2, 1`; largest p at rank 3 uses k = 1).
    let rm_hs_sph = [2.386_641_159_927e-15, 4.966_206_732_296e-11, 1.582_348_967_340e-4];
    let rm_hs_gg = [2.239_935_407_743e-6, 1.711_154_229_734e-6, 1.016_662_617_289e-3];
    for (gg, reml) in [(false, false), (true, false), (false, true)] {
        let sp_rm = AnalysisSpec::new(
            "res-rm-78",
            "col-78",
            AnalysisKind::OneWayAnova(OneWayAnovaSpec {
                method: OneWayMethod::RepeatedMeasures { geisser_greenhouse: gg },
                mixed_effects_reml: reml,
                compute_effect_sizes: false,
                multiplicity: MultiplicitySpec {
                    method: MultiplicityMethod::HolmSidak,
                    threshold: 0.05,
                    report_confidence_intervals: false,
                    control_column: Some(ctrl),
                    selected_pairs: None,
                },
                ..OneWayAnovaSpec::default()
            }),
        )
        .unwrap();
        let res_rm = run_analysis(&sheet, &sp_rm).unwrap();
        assert_eq!(res_rm.pairwise_comparisons.len(), 3, "RM (gg={gg}, reml={reml}) vs-control count");
        for (idx, p) in res_rm.pairwise_comparisons.iter().enumerate() {
            assert_eq!(p.group_b, ctrl);
            if !reml {
                let exp = if gg { rm_hs_gg[idx] } else { rm_hs_sph[idx] };
                assert_approx_eq(p.raw_p_or_q, exp, 1e-16, 1e-8, &format!("RM (gg={gg}) Holm-Sidak[{idx}]"));
            } else {
                // On balanced complete 4x5 block, REML reduces identically to sphericity-assumed RM ANOVA.
                assert_approx_eq(p.raw_p_or_q, rm_hs_sph[idx], 1e-16, 1e-6, &format!("RM REML Holm-Sidak[{idx}]"));
            }
        }
    }
}

#[test]
fn issue_78_nonparametric_dunn_and_welch_dunnett_t3_control_vs_all_oracles() {
    // Textbook D1 oracles:
    // - Kruskal–Wallis + Dunn (1964, Technometrics 6:241-252) & Zar (2010) tie-corrected rank-sum z with m = k - 1
    // - Friedman + Dunn (1964) / Zar (2010, ch. 12) within-block mean-rank z with m = k - 1
    // - Brown–Forsythe / Welch + Dunnett T3 (Dunnett 1980, JASA 75:796-800) SMM M(m = k - 1, nu_Welch)
    //   and Tamhane T2 (Tamhane 1979) Šidák over m = k - 1.
    let kw_groups: &[(&str, &[f64])] = &[
        ("G0", &[5.0, 7.0, 7.0, 9.0, 11.0]),
        ("G1", &[1.0, 2.0, 3.0, 4.0, 5.0]),
        ("Ctrl", &[10.0, 12.0, 12.0, 14.0, 15.0]),
        ("G3", &[18.0, 20.0, 22.0, 24.0, 26.0]),
    ];
    let mut ct = ColumnTable::new(ColumnDesignHint::default(), 4, 5).unwrap();
    for (c, (title, vals)) in kw_groups.iter().enumerate() {
        ct.data_sets[c].title = (*title).to_owned();
        for (r, &v) in vals.iter().enumerate() {
            ct.data_sets[c].cells[r][0] = Cell::number(v);
        }
    }
    let sheet = DataSheet::new("np-78", "Nonparam", TableArchetype::Column(ct)).unwrap();

    // Exact Kruskal–Wallis + Dunn (1964) with ties (5.0 x2, 7.0 x2, 12.0 x2 => sum(t^3 - t) = 3 * 6 = 18).
    let flat: Vec<f64> = kw_groups.iter().flat_map(|(_, v)| v.iter().copied()).collect();
    let ranks = curvebook_math::average_ranks(&flat);
    let tie_sum_t3_minus_t = 18.0_f64;
    let total_n = 20.0_f64;
    let tie_factor = total_n * (total_n + 1.0) / 12.0 - tie_sum_t3_minus_t / (12.0 * (total_n - 1.0));
    let se_kw = (tie_factor * (1.0 / 5.0 + 1.0 / 5.0)).sqrt();
    let mean_ranks: Vec<f64> = (0..4).map(|g| ranks[g * 5..(g + 1) * 5].iter().sum::<f64>() / 5.0).collect();

    let sp_kw_dunn = AnalysisSpec::new(
        "res-kw-dunn",
        "np-78",
        AnalysisKind::OneWayAnova(OneWayAnovaSpec {
            method: OneWayMethod::KruskalWallis,
            compute_effect_sizes: false,
            multiplicity: MultiplicitySpec {
                method: MultiplicityMethod::DunnRankSum,
                threshold: 0.05,
                report_confidence_intervals: false,
                control_column: Some(2),
                selected_pairs: None,
            },
            ..OneWayAnovaSpec::default()
        }),
    )
    .unwrap();
    let res_kw_dunn = run_analysis(&sheet, &sp_kw_dunn).unwrap();
    assert_eq!(res_kw_dunn.pairwise_comparisons.len(), 3);
    for (idx, &tr) in [0_usize, 1, 3].iter().enumerate() {
        let z = (mean_ranks[tr] - mean_ranks[2]).abs() / se_kw;
        let want_bonf = (3.0 * norm_two_sided_p(z)).min(1.0);
        assert_eq!((res_kw_dunn.pairwise_comparisons[idx].group_a, res_kw_dunn.pairwise_comparisons[idx].group_b), (tr, 2));
        assert_approx_eq(res_kw_dunn.pairwise_comparisons[idx].raw_p_or_q, want_bonf, 1e-12, 1e-12, "KW Dunn vs-ctrl Bonferroni");
    }

    // Unadjusted Dunn vs control (FisherLsd + control_column: Some(2))
    let sp_kw_unadj = AnalysisSpec::new(
        "res-kw-unadj",
        "np-78",
        AnalysisKind::OneWayAnova(OneWayAnovaSpec {
            method: OneWayMethod::KruskalWallis,
            compute_effect_sizes: false,
            multiplicity: MultiplicitySpec {
                method: MultiplicityMethod::FisherLsd,
                threshold: 0.05,
                report_confidence_intervals: false,
                control_column: Some(2),
                selected_pairs: None,
            },
            ..OneWayAnovaSpec::default()
        }),
    )
    .unwrap();
    let res_kw_unadj = run_analysis(&sheet, &sp_kw_unadj).unwrap();
    assert_eq!(res_kw_unadj.pairwise_comparisons.len(), 3);
    for (idx, &tr) in [0_usize, 1, 3].iter().enumerate() {
        let z = (mean_ranks[tr] - mean_ranks[2]).abs() / se_kw;
        assert_approx_eq(res_kw_unadj.pairwise_comparisons[idx].raw_p_or_q, norm_two_sided_p(z), 1e-12, 1e-12, "KW Dunn vs-ctrl unadjusted");
    }

    // Friedman + Dunn (1964) vs control col 0 (no within-row ties across 5 blocks x 4 cols => SE = sqrt(k*(k+1)/(6*n)))
    let sp_fr = AnalysisSpec::new(
        "res-fr-dunn",
        "np-78",
        AnalysisKind::OneWayAnova(OneWayAnovaSpec {
            method: OneWayMethod::Friedman,
            compute_effect_sizes: false,
            multiplicity: MultiplicitySpec {
                method: MultiplicityMethod::DunnRankSum,
                threshold: 0.05,
                report_confidence_intervals: false,
                control_column: Some(0),
                selected_pairs: None,
            },
            ..OneWayAnovaSpec::default()
        }),
    )
    .unwrap();
    let res_fr = run_analysis(&sheet, &sp_fr).unwrap();
    assert_eq!(res_fr.pairwise_comparisons.len(), 3);
    // In every row: G1 < G0 < Ctrl < G3 => ranks [2, 1, 3, 4] in all 5 blocks; SE = sqrt(4*5 / 30) = sqrt(2/3).
    let se_fr = (4.0_f64 * 5.0 / (6.0 * 5.0)).sqrt();
    let expected_diffs: [f64; 3] = [1.0 - 2.0, 3.0 - 2.0, 4.0 - 2.0];
    for (idx, (&tr, &d)) in [1_usize, 2, 3].iter().zip(expected_diffs.iter()).enumerate() {
        let want_p = (3.0 * norm_two_sided_p(d.abs() / se_fr)).min(1.0);
        assert_eq!((res_fr.pairwise_comparisons[idx].group_a, res_fr.pairwise_comparisons[idx].group_b), (tr, 0));
        assert_approx_eq(res_fr.pairwise_comparisons[idx].raw_p_or_q, want_p, 1e-12, 1e-12, "Friedman Dunn vs-ctrl Bonferroni");
    }

    // Heteroscedastic Brown–Forsythe / Welch + Dunnett T3 (Dunnett 1980, m = 3) & Tamhane T2 (Tamhane 1979, m = 3)
    let w_groups: &[(&str, &[f64])] = &[
        ("Ctrl", &[10.0, 10.5, 9.8, 10.2, 10.0]),
        ("Trt1", &[12.0, 14.5, 11.2, 13.8, 15.0]),
        ("Trt2", &[16.0, 19.5, 14.0, 18.2, 17.3]),
        ("Trt3", &[10.4, 11.1, 10.2, 10.9, 10.6]),
    ];
    let mut wt = ColumnTable::new(ColumnDesignHint::default(), 4, 5).unwrap();
    for (c, (title, vals)) in w_groups.iter().enumerate() {
        wt.data_sets[c].title = (*title).to_owned();
        for (r, &v) in vals.iter().enumerate() {
            wt.data_sets[c].cells[r][0] = Cell::number(v);
        }
    }
    let w_sheet = DataSheet::new("w-78", "Welch", TableArchetype::Column(wt)).unwrap();
    let sp_t3_ctrl = AnalysisSpec::new(
        "res-t3-ctrl",
        "w-78",
        AnalysisKind::OneWayAnova(OneWayAnovaSpec {
            method: OneWayMethod::BrownForsytheAndWelch,
            compute_effect_sizes: false,
            multiplicity: MultiplicitySpec {
                method: MultiplicityMethod::DunnettT3,
                threshold: 0.05,
                report_confidence_intervals: true,
                control_column: Some(0),
                selected_pairs: None,
            },
            ..OneWayAnovaSpec::default()
        }),
    )
    .unwrap();
    let res_t3_ctrl = run_analysis(&w_sheet, &sp_t3_ctrl).unwrap();
    assert_eq!(res_t3_ctrl.pairwise_comparisons.len(), 3);
    let ctrl_vals = w_groups[0].1;
    let m0 = ctrl_vals.iter().sum::<f64>() / 5.0;
    let v0 = ctrl_vals.iter().map(|&x| (x - m0).powi(2)).sum::<f64>() / 4.0;
    for (idx, tr) in (1..4).enumerate() {
        let tv = w_groups[tr].1;
        let mt = tv.iter().sum::<f64>() / 5.0;
        let vt = tv.iter().map(|&x| (x - mt).powi(2)).sum::<f64>() / 4.0;
        let se = (vt / 5.0 + v0 / 5.0).sqrt();
        let df_w = (vt / 5.0 + v0 / 5.0).powi(2) / ((vt / 5.0).powi(2) / 4.0 + (v0 / 5.0).powi(2) / 4.0);
        let t_abs = ((mt - m0) / se).abs();
        let want_t3 = max_studentized_range_sf(std::f64::consts::SQRT_2 * t_abs, 3, 2, df_w).unwrap();
        assert_approx_eq(res_t3_ctrl.pairwise_comparisons[idx].raw_p_or_q, want_t3, 1e-10, 1e-10, "Dunnett T3 vs-ctrl SMM m=3");
    }

    // Tamhane T2 vs control (Šidák over m = 3)
    let sp_t2_ctrl = AnalysisSpec::new(
        "res-t2-ctrl",
        "w-78",
        AnalysisKind::OneWayAnova(OneWayAnovaSpec {
            method: OneWayMethod::BrownForsytheAndWelch,
            compute_effect_sizes: false,
            multiplicity: MultiplicitySpec {
                method: MultiplicityMethod::TamhaneT2,
                threshold: 0.05,
                report_confidence_intervals: true,
                control_column: Some(0),
                selected_pairs: None,
            },
            ..OneWayAnovaSpec::default()
        }),
    )
    .unwrap();
    let res_t2_ctrl = run_analysis(&w_sheet, &sp_t2_ctrl).unwrap();
    assert_eq!(res_t2_ctrl.pairwise_comparisons.len(), 3);
    for (idx, tr) in (1..4).enumerate() {
        let tv = w_groups[tr].1;
        let mt = tv.iter().sum::<f64>() / 5.0;
        let vt = tv.iter().map(|&x| (x - mt).powi(2)).sum::<f64>() / 4.0;
        let se = (vt / 5.0 + v0 / 5.0).sqrt();
        let df_w = (vt / 5.0 + v0 / 5.0).powi(2) / ((vt / 5.0).powi(2) / 4.0 + (v0 / 5.0).powi(2) / 4.0);
        let rp = student_t_two_sided_p((mt - m0) / se, df_w).unwrap();
        let want_t2 = 1.0 - (1.0 - rp).powi(3);
        assert_approx_eq(res_t2_ctrl.pairwise_comparisons[idx].raw_p_or_q, want_t2, 1e-12, 1e-12, "Tamhane T2 vs-ctrl Sidak m=3");
    }
}

#[test]
fn issue_78_two_way_control_vs_all_dunnett_and_multiplicity_oracles() {
    // Textbook D1 oracles for two-way factorial control-versus-all comparisons:
    // - Per-slice Dunnett (1955, JASA 50:1096-1121): exact multivariate-t with m = k - 1 loadings
    //   1/sqrt(2) per slice (n_slices = 1) on residual df.
    // - Single-family pooled Šidák (1967) / Bonferroni (Dunn 1961) / Holm–Šidák (Holm 1979) over
    //   m = R * (C - 1) comparisons (TwoFactorFamilies).
    // - Marginal means (Standard) targeting only the designated control_factor.
    // - Sheet-index remapping with a leading blank row and skipped col 0 in selected_data_sets.
    let mut gt = GroupedTable::new(SubcolumnMode::RawReplicates(3), 5, 3).unwrap();
    gt.row_factor_title = String::from("Time");
    gt.column_factor_title = String::from("Drug");
    gt.row_titles = vec![String::from("Blank"), String::from("T1"), String::from("T2")];
    let col_titles = ["Skipped", "Vehicle", "Dose1", "Dose2", "Dose3"];
    for (c, t) in col_titles.iter().enumerate() {
        gt.data_sets[c].title = (*t).to_owned();
    }
    // Row 0 is blank; active rows are [1, 2]. Col 0 is skipped via selected_data_sets = [1, 2, 3, 4].
    let cells: [[[f64; 3]; 4]; 2] = [
        [[10.0, 10.6, 9.4], [12.1, 12.8, 11.7], [15.4, 16.0, 14.8], [11.0, 11.4, 10.6]],
        [[20.0, 20.5, 19.5], [20.8, 21.3, 20.3], [26.2, 27.0, 25.4], [23.1, 23.8, 22.4]],
    ];
    for (r_idx, row_cells) in cells.iter().enumerate() {
        for (c_idx, reps) in row_cells.iter().enumerate() {
            for (s, &val) in reps.iter().enumerate() {
                gt.data_sets[c_idx + 1].cells[r_idx + 1][s] = Cell::number(val);
            }
        }
    }
    let sheet = DataSheet::new("grp-78", "TwoWayCtrl", TableArchetype::Grouped(gt)).unwrap();

    // Exact residual MS and df for balanced 2 x 4 x 3 design: df_resid = 2 * 4 * (3 - 1) = 16.
    let mut cell_means = [[0.0_f64; 4]; 2];
    let mut ss_resid = 0.0_f64;
    for r in 0..2 {
        for c in 0..4 {
            let m = cells[r][c].iter().sum::<f64>() / 3.0;
            cell_means[r][c] = m;
            ss_resid += cells[r][c].iter().map(|&y| (y - m).powi(2)).sum::<f64>();
        }
    }
    let df_resid = 16.0_f64;
    let ms_resid = ss_resid / df_resid;
    let se_cell = (ms_resid * (2.0 / 3.0)).sqrt();

    let run_fac = |mult: MultiplicitySpec, ctrl_factor: Option<usize>, mode: FactorialComparisonFamilyMode| {
        let mut sp = AnalysisSpec::new(
            "res-fac-78",
            "grp-78",
            AnalysisKind::FactorialAnova(FactorialAnovaSpec {
                multiplicity: mult,
                control_factor: ctrl_factor,
                comparison_family_mode: mode,
                compute_effect_sizes: false,
                ..FactorialAnovaSpec::default()
            }),
        )
        .unwrap();
        sp.selected_data_sets = vec![1, 2, 3, 4];
        run_analysis(&sheet, &sp)
    };

    // 1. Per-slice Dunnett (1955) columns-within-rows against sheet col 1 ("Vehicle").
    let res_dun = run_fac(
        MultiplicitySpec {
            method: MultiplicityMethod::Dunnett { control_column: 1 },
            threshold: 0.05,
            report_confidence_intervals: true,
            control_column: None,
            selected_pairs: None,
        },
        Some(1),
        FactorialComparisonFamilyMode::PerSliceFamilies,
    )
    .unwrap();
    assert_eq!(res_dun.pairwise_comparisons.len(), 6);
    let loadings = [std::f64::consts::FRAC_1_SQRT_2; 3];
    let d_crit = dunnett_two_sided_crit_loadings(0.05, df_resid, &loadings).unwrap();
    let tab_dun = res_dun.tabs.iter().find(|t| t.id == "multiple-comparisons-per-slice-factor-2").unwrap();
    let mut row_i = 0_usize;
    for r in 0..2 {
        for tr in 1..4 {
            let diff = cell_means[r][tr] - cell_means[r][0];
            let t_abs = (diff / se_cell).abs();
            let want_p = dunnett_two_sided_p_loadings(t_abs, df_resid, &loadings).unwrap();
            assert_approx_eq(res_dun.pairwise_comparisons[row_i].raw_p_or_q, want_p, 1e-10, 1e-10, "2-way per-slice Dunnett p");
            if let ResultCell::ConfidenceInterval { lower: curvebook_doc::CiBound::Finite(lo), upper: curvebook_doc::CiBound::Finite(hi) } =
                tab_dun.rows[row_i][6]
            {
                assert_approx_eq(lo, diff - d_crit * se_cell, 1e-9, 1e-9, "2-way per-slice Dunnett CI lo");
                assert_approx_eq(hi, diff + d_crit * se_cell, 1e-9, 1e-9, "2-way per-slice Dunnett CI hi");
            } else {
                panic!("expected finite 2-way Dunnett CI");
            }
            row_i += 1;
        }
    }

    // 2. Single-family (TwoFactorFamilies) Šidák (1967) across all m = 2 * 3 = 6 comparisons.
    let res_single = run_fac(
        MultiplicitySpec {
            method: MultiplicityMethod::Sidak,
            threshold: 0.05,
            report_confidence_intervals: false,
            control_column: Some(1),
            selected_pairs: None,
        },
        Some(1),
        FactorialComparisonFamilyMode::TwoFactorFamilies,
    )
    .unwrap();
    assert_eq!(res_single.pairwise_comparisons.len(), 6);
    row_i = 0;
    for r in 0..2 {
        for tr in 1..4 {
            let diff = cell_means[r][tr] - cell_means[r][0];
            let rp = student_t_two_sided_p(diff / se_cell, df_resid).unwrap();
            let want_p = 1.0 - (1.0 - rp).powi(6);
            assert_approx_eq(res_single.pairwise_comparisons[row_i].raw_p_or_q, want_p, 1e-12, 1e-12, "2-way single-family Sidak m=6");
            row_i += 1;
        }
    }

    // 3. Per-slice unadjusted (FisherLsd) rows-within-columns against sheet row 1 ("T1") (m = 1 per slice).
    let res_row_lsd = run_fac(
        MultiplicitySpec {
            method: MultiplicityMethod::FisherLsd,
            threshold: 0.05,
            report_confidence_intervals: false,
            control_column: Some(1),
            selected_pairs: None,
        },
        Some(0),
        FactorialComparisonFamilyMode::PerSliceFamilies,
    )
    .unwrap();
    assert_eq!(res_row_lsd.pairwise_comparisons.len(), 4);
    for c in 0..4 {
        let diff = cell_means[1][c] - cell_means[0][c];
        let want_p = student_t_two_sided_p(diff / se_cell, df_resid).unwrap();
        assert_approx_eq(res_row_lsd.pairwise_comparisons[c].raw_p_or_q, want_p, 1e-12, 1e-12, "2-way row-factor Fisher LSD");
    }

    // 4. Marginal means (Standard) Dunnett targeting column factor only (sheet col 1 = "Vehicle").
    let res_marg = run_fac(
        MultiplicitySpec {
            method: MultiplicityMethod::Dunnett { control_column: 1 },
            threshold: 0.05,
            report_confidence_intervals: false,
            control_column: None,
            selected_pairs: None,
        },
        Some(1),
        FactorialComparisonFamilyMode::Standard,
    )
    .unwrap();
    assert!(res_marg.tabs.iter().any(|t| t.id == "multiple-comparisons-factor-b"));
    assert!(!res_marg.tabs.iter().any(|t| t.id == "multiple-comparisons-factor-a"));
    let se_marg = (ms_resid * (2.0 / 6.0)).sqrt();
    for tr in 1..4 {
        let m_tr = 0.5 * (cell_means[0][tr] + cell_means[1][tr]);
        let m_ctrl = 0.5 * (cell_means[0][0] + cell_means[1][0]);
        let want_p = dunnett_two_sided_p_loadings(((m_tr - m_ctrl) / se_marg).abs(), df_resid, &loadings).unwrap();
        assert_approx_eq(res_marg.pairwise_comparisons[tr - 1].raw_p_or_q, want_p, 1e-10, 1e-10, "2-way marginal Dunnett p");
    }

    // 5. Two-way RM balanced (ColumnFactorMatched) per-slice Dunnett executes cleanly.
    let mut sp_rm = AnalysisSpec::new(
        "res-fac-rm-78",
        "grp-78",
        AnalysisKind::FactorialAnova(FactorialAnovaSpec {
            repeated_measures: RepeatedMeasuresDesign::ColumnFactorMatched,
            multiplicity: MultiplicitySpec {
                method: MultiplicityMethod::Dunnett { control_column: 1 },
                threshold: 0.05,
                report_confidence_intervals: true,
                control_column: None,
                selected_pairs: None,
            },
            control_factor: Some(1),
            comparison_family_mode: FactorialComparisonFamilyMode::PerSliceFamilies,
            compute_effect_sizes: false,
            ..FactorialAnovaSpec::default()
        }),
    )
    .unwrap();
    sp_rm.selected_data_sets = vec![1, 2, 3, 4];
    let res_rm = run_analysis(&sheet, &sp_rm).unwrap();
    assert_eq!(res_rm.pairwise_comparisons.len(), 6);
    // Exact R 4.5.2 `aov(y ~ row*col + Error(subj/col))`: Col x Subject(Row) MS_e = 1/60, df = 12, se = sqrt(2*MS_e/3)
    let df_rm_2w = 12.0_f64;
    let se_rm_2w = 0.105_409_255_338_946_3_f64;
    let mut rm_row_i = 0_usize;
    for r in 0..2 {
        for tr in 1..4 {
            let diff = cell_means[r][tr] - cell_means[r][0];
            let t_stat = (diff / se_rm_2w).abs();
            let want_p = dunnett_two_sided_p_loadings(t_stat, df_rm_2w, &loadings).unwrap();
            assert_approx_eq(res_rm.pairwise_comparisons[rm_row_i].raw_p_or_q, want_p, 1e-13, 1e-9, "2-way RM per-slice Dunnett p");
            rm_row_i += 1;
        }
    }

    // 6. Guard checks: invalid family modes, OOB control_factor, and skipped control column error.
    for bad_mode in [
        FactorialComparisonFamilyMode::CellsDifferingByOneFactor,
        FactorialComparisonFamilyMode::SingleGrandFamily,
        FactorialComparisonFamilyMode::PreselectedPairs,
    ] {
        assert!(matches!(
            run_fac(
                MultiplicitySpec {
                    method: MultiplicityMethod::Sidak,
                    threshold: 0.05,
                    report_confidence_intervals: false,
                    control_column: Some(1),
                    selected_pairs: None
                },
                Some(1),
                bad_mode,
            ),
            Err(StatsError::IncompatibleAnalysisSpec { .. })
        ));
    }
    assert!(matches!(
        run_fac(
            MultiplicitySpec {
                method: MultiplicityMethod::Sidak,
                threshold: 0.05,
                report_confidence_intervals: false,
                control_column: Some(0),
                selected_pairs: None
            },
            Some(1),
            FactorialComparisonFamilyMode::PerSliceFamilies,
        ),
        Err(StatsError::InvalidParameter { name: "control_column", .. })
    ));
    assert!(matches!(
        run_fac(
            MultiplicitySpec {
                method: MultiplicityMethod::Sidak,
                threshold: 0.05,
                report_confidence_intervals: false,
                control_column: Some(1),
                selected_pairs: None
            },
            Some(2),
            FactorialComparisonFamilyMode::PerSliceFamilies,
        ),
        Err(StatsError::InvalidParameter { name: "control_factor", .. })
    ));
}

#[test]
fn issue_76_one_way_selected_pairs_d1_oracles_and_guards() {
    // D1 textbook references:
    // - Hsu (1996), Multiple Comparisons: Theory and Methods (planned m-pair family adjustment).
    // - Dunn (1961), JASA 56:52-64 (Bonferroni single-step FWER); Dunn (1964), Technometrics 6:241-252 (rank-sum).
    // - Sidak (1967), JASA 62:626-633 (Sidak single-step FWER & simultaneous CI).
    // - Holm (1979), Scand. J. Stat. 6:65-70 & Holland & Copenhaver (1987), Biometrics 43:417-423 (Holm-Sidak).
    // - Fisher (1935), The Design of Experiments (unadjusted LSD).
    // - Tamhane (1979), JASA 74:471-480 (T2); Dunnett (1980), JASA 75:796-800 (T3); Zar (2010), ch. 12 (Friedman).
    use curvebook_doc::CiBound;
    let mut tab = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 5, 4).unwrap();
    // Col 0 is an excluded decoy column to verify sheet-index -> position remapping under selected_data_sets.
    let cols: [(&str, &[f64]); 5] = [
        ("Decoy", &[999.0, 998.0, 997.0, 996.0]),
        ("G1", &[10.0, 11.0, 9.5, 10.5]),
        ("G2", &[14.0, 13.5, 14.5, 14.0]),
        ("G3", &[12.0, 12.2, 11.8, 12.0]),
        ("G4", &[18.0, 19.0, 17.5, 18.5]),
    ];
    for (ci, (title, vals)) in cols.iter().enumerate() {
        tab.data_sets[ci].title = String::from(*title);
        for (ri, &v) in vals.iter().enumerate() {
            tab.data_sets[ci].cells[ri][0] = Cell::number(v);
        }
    }
    let sheet = DataSheet::new("col-76", "Selected pairs 1W", TableArchetype::Column(tab)).unwrap();

    // Analysed subset: columns [1, 2, 3, 4] (k = 4, n = 4 each, df_within = 12).
    // Planned family: m = 3 chosen pairs [(1, 2), (2, 4), (1, 4)] out of 6 total pairs.
    let chosen = vec![(1_usize, 2_usize), (2, 4), (1, 4)];
    let means = [10.25_f64, 14.0, 12.0, 18.25];
    let sds = [0.6454972243679028_f64, 0.408248290463863, 0.16329931618554522, 0.6454972243679028];
    let ss_within: f64 = sds.iter().map(|s| 3.0 * s * s).sum();
    let ms_within = ss_within / 12.0;
    let se_pooled = (ms_within * (1.0 / 4.0 + 1.0 / 4.0)).sqrt();
    let df_within = 12.0;

    let run_one = |method: OneWayMethod, mult: MultiplicitySpec, selected: Vec<usize>| {
        let mut sp = AnalysisSpec::new(
            "res-76",
            "col-76",
            AnalysisKind::OneWayAnova(OneWayAnovaSpec { method, compute_effect_sizes: false, multiplicity: mult, ..OneWayAnovaSpec::default() }),
        )
        .unwrap();
        sp.selected_data_sets = selected;
        run_analysis(&sheet, &sp)
    };

    // Expected raw two-sided Student t p-values for chosen pairs [(G1,G2), (G2,G4), (G1,G4)].
    let raw_diffs = [means[0] - means[1], means[1] - means[3], means[0] - means[3]];
    let raw_p: Vec<f64> = raw_diffs.iter().map(|&d| student_t_two_sided_p(d / se_pooled, df_within).unwrap()).collect();
    let m = 3.0_f64;

    // 1. Ordinary ANOVA + Bonferroni (m = 3): p_adj = min(1, m * p), simultaneous CI at alpha / m.
    let res_bonf = run_one(
        OneWayMethod::OrdinaryAnova,
        MultiplicitySpec {
            method: MultiplicityMethod::Bonferroni,
            threshold: 0.05,
            report_confidence_intervals: true,
            control_column: None,
            selected_pairs: Some(chosen.clone()),
        },
        vec![1, 2, 3, 4],
    )
    .unwrap();
    assert_eq!(res_bonf.pairwise_comparisons.len(), 3);
    let tc_bonf = student_t_two_sided_isf(0.05 / m, df_within).unwrap();
    let tab_bonf = res_bonf.tabs.iter().find(|t| t.id == "multiple-comparisons").unwrap();
    for (idx, (&(ga, gb), &rp)) in chosen.iter().zip(raw_p.iter()).enumerate() {
        let rec = &res_bonf.pairwise_comparisons[idx];
        assert_eq!((rec.group_a, rec.group_b), (ga, gb));
        assert_approx_eq(rec.raw_p_or_q, (m * rp).min(1.0), 1e-12, 1e-12, "Bonferroni m=3 p");
        let ResultCell::ConfidenceInterval { lower: CiBound::Finite(lo), upper: CiBound::Finite(hi) } = tab_bonf.rows[idx][6] else {
            panic!("expected finite Bonferroni CI");
        };
        assert_approx_eq(lo, raw_diffs[idx] - tc_bonf * se_pooled, 1e-10, 1e-10, "Bonferroni CI lo");
        assert_approx_eq(hi, raw_diffs[idx] + tc_bonf * se_pooled, 1e-10, 1e-10, "Bonferroni CI hi");
    }

    // 2. Ordinary ANOVA + Sidak (m = 3): p_adj = 1 - (1 - p)^m, simultaneous CI at 1 - (1 - alpha)^(1/m).
    let res_sidak = run_one(
        OneWayMethod::OrdinaryAnova,
        MultiplicitySpec {
            method: MultiplicityMethod::Sidak,
            threshold: 0.05,
            report_confidence_intervals: true,
            control_column: None,
            selected_pairs: Some(chosen.clone()),
        },
        vec![1, 2, 3, 4],
    )
    .unwrap();
    assert_eq!(res_sidak.pairwise_comparisons.len(), 3);
    let alpha_sidak = 1.0 - (1.0 - 0.05_f64).powf(1.0 / m);
    let tc_sidak = student_t_two_sided_isf(alpha_sidak, df_within).unwrap();
    let tab_sidak = res_sidak.tabs.iter().find(|t| t.id == "multiple-comparisons").unwrap();
    for (idx, &rp) in raw_p.iter().enumerate() {
        let want_p = 1.0 - (1.0 - rp).powf(m);
        assert_approx_eq(res_sidak.pairwise_comparisons[idx].raw_p_or_q, want_p, 1e-12, 1e-12, "Sidak m=3 p");
        let ResultCell::ConfidenceInterval { lower: CiBound::Finite(lo), upper: CiBound::Finite(hi) } = tab_sidak.rows[idx][6] else {
            panic!("expected finite Sidak CI");
        };
        assert_approx_eq(lo, raw_diffs[idx] - tc_sidak * se_pooled, 1e-10, 1e-10, "Sidak CI lo");
        assert_approx_eq(hi, raw_diffs[idx] + tc_sidak * se_pooled, 1e-10, 1e-10, "Sidak CI hi");
    }

    // 3. Ordinary ANOVA + Holm-Sidak (m = 3 step-down) and Fisher's LSD (unadjusted).
    let res_hs = run_one(
        OneWayMethod::OrdinaryAnova,
        MultiplicitySpec {
            method: MultiplicityMethod::HolmSidak,
            threshold: 0.05,
            report_confidence_intervals: false,
            control_column: None,
            selected_pairs: Some(chosen.clone()),
        },
        vec![1, 2, 3, 4],
    )
    .unwrap();
    let mut order: Vec<usize> = (0..3).collect();
    order.sort_by(|&a, &b| raw_p[a].total_cmp(&raw_p[b]));
    let mut running = 0.0_f64;
    let mut want_hs = [0.0_f64; 3];
    for (rank, &idx) in order.iter().enumerate() {
        let rem = (3 - rank) as f64;
        running = running.max(1.0 - (1.0 - raw_p[idx]).powf(rem)).min(1.0);
        want_hs[idx] = running;
    }
    for (idx, &wp) in want_hs.iter().enumerate() {
        assert_approx_eq(res_hs.pairwise_comparisons[idx].raw_p_or_q, wp, 1e-12, 1e-12, "Holm-Sidak m=3 p");
    }

    let res_lsd = run_one(
        OneWayMethod::OrdinaryAnova,
        MultiplicitySpec {
            method: MultiplicityMethod::FisherLsd,
            threshold: 0.05,
            report_confidence_intervals: true,
            control_column: None,
            selected_pairs: Some(chosen.clone()),
        },
        vec![1, 2, 3, 4],
    )
    .unwrap();
    let tc_lsd = student_t_two_sided_isf(0.05, df_within).unwrap();
    let tab_lsd = res_lsd.tabs.iter().find(|t| t.id == "multiple-comparisons").unwrap();
    for (idx, &rp) in raw_p.iter().enumerate() {
        assert_approx_eq(res_lsd.pairwise_comparisons[idx].raw_p_or_q, rp, 1e-12, 1e-12, "Fisher LSD selected p");
        let ResultCell::ConfidenceInterval { lower: CiBound::Finite(lo), upper: CiBound::Finite(hi) } = tab_lsd.rows[idx][6] else {
            panic!("expected finite LSD CI");
        };
        assert_approx_eq(lo, raw_diffs[idx] - tc_lsd * se_pooled, 1e-10, 1e-10, "LSD CI lo");
        assert_approx_eq(hi, raw_diffs[idx] + tc_lsd * se_pooled, 1e-10, 1e-10, "LSD CI hi");
    }
}

#[test]
fn issue_76_one_way_selected_pairs_rm_nonparam_welch_and_guards() {
    // RM (sphericity-assumed, GG paired contrasts df = n - 1, REML), Kruskal-Wallis Dunn (Dunn 1964),
    // Friedman Dunn (Zar 2010), Welch Tamhane T2 (1979) / Dunnett T3 (1980), and validation guards.
    let mut tab = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 5, 4).unwrap();
    let cols: [(&str, &[f64]); 5] = [
        ("Decoy", &[999.0, 998.0, 997.0, 996.0]),
        ("G1", &[10.0, 11.0, 9.5, 10.5]),
        ("G2", &[14.0, 13.5, 14.5, 14.0]),
        ("G3", &[12.0, 12.2, 11.8, 12.0]),
        ("G4", &[18.0, 19.0, 17.5, 18.5]),
    ];
    for (ci, (title, vals)) in cols.iter().enumerate() {
        tab.data_sets[ci].title = String::from(*title);
        for (ri, &v) in vals.iter().enumerate() {
            tab.data_sets[ci].cells[ri][0] = Cell::number(v);
        }
    }
    let sheet = DataSheet::new("col-76-b", "Selected pairs 1W RM/NP/Welch", TableArchetype::Column(tab)).unwrap();
    let means = [10.25_f64, 14.0, 12.0, 18.25];
    let sds = [0.6454972243679028_f64, 0.408248290463863, 0.16329931618554522, 0.6454972243679028];
    let run_one = |method: OneWayMethod, mult: MultiplicitySpec, selected: Vec<usize>| {
        let mut sp = AnalysisSpec::new(
            "res-76-b",
            "col-76-b",
            AnalysisKind::OneWayAnova(OneWayAnovaSpec { method, compute_effect_sizes: false, multiplicity: mult, ..OneWayAnovaSpec::default() }),
        )
        .unwrap();
        sp.selected_data_sets = selected;
        run_analysis(&sheet, &sp)
    };

    // 4. RM one-way (sphericity-assumed, GG paired contrasts, and REML) with m = 2 chosen pairs.
    let pairs2 = vec![(1_usize, 2_usize), (3, 4)];
    for (gg, reml) in [(false, false), (true, false), (false, true)] {
        let mut sp = AnalysisSpec::new(
            "res-rm-76",
            "col-76-b",
            AnalysisKind::OneWayAnova(OneWayAnovaSpec {
                method: OneWayMethod::RepeatedMeasures { geisser_greenhouse: gg },
                mixed_effects_reml: reml,
                compute_effect_sizes: false,
                multiplicity: MultiplicitySpec {
                    method: MultiplicityMethod::Sidak,
                    threshold: 0.05,
                    report_confidence_intervals: true,
                    control_column: None,
                    selected_pairs: Some(pairs2.clone()),
                },
                ..OneWayAnovaSpec::default()
            }),
        )
        .unwrap();
        sp.selected_data_sets = vec![1, 2, 3, 4];
        let res_rm = run_analysis(&sheet, &sp).unwrap();
        assert_eq!(res_rm.pairwise_comparisons.len(), 2, "RM gg={gg} reml={reml}");
        assert_eq!((res_rm.pairwise_comparisons[0].group_a, res_rm.pairwise_comparisons[0].group_b), (1, 2));
        assert_eq!((res_rm.pairwise_comparisons[1].group_a, res_rm.pairwise_comparisons[1].group_b), (3, 4));
        if gg && !reml {
            let diffs = [-4.0_f64, -2.5, -5.0, -3.5];
            let md: f64 = diffs.iter().sum::<f64>() / 4.0;
            let sd = (diffs.iter().map(|x| (x - md).powi(2)).sum::<f64>() / 3.0).sqrt();
            let se = sd / 2.0;
            let rp = student_t_two_sided_p(md / se, 3.0).unwrap();
            let want_sidak = 1.0 - (1.0 - rp).powi(2);
            assert_approx_eq(res_rm.pairwise_comparisons[0].raw_p_or_q, want_sidak, 1e-11, 1e-11, "RM GG Sidak m=2");
        } else {
            // Balanced complete 4x4 block: sphericity-assumed RM & REML use R `aov` MS_e = 0.248333333333, df = 9.
            assert_approx_eq(res_rm.pairwise_comparisons[0].raw_p_or_q, 4.253_165_082_569e-6, 1e-12, 1e-6, "RM spher/REML Sidak2(0,1)");
            assert_approx_eq(res_rm.pairwise_comparisons[1].raw_p_or_q, 5.222_520_191_426e-8, 1e-14, 1e-6, "RM spher/REML Sidak2(2,3)");
        }
    }

    // 5. Kruskal-Wallis Dunn (m = 2 Bonferroni & unadjusted FisherLsd) and Friedman Dunn (m = 2).
    let res_kw = run_one(
        OneWayMethod::KruskalWallis,
        MultiplicitySpec {
            method: MultiplicityMethod::DunnRankSum,
            threshold: 0.05,
            report_confidence_intervals: false,
            control_column: None,
            selected_pairs: Some(pairs2.clone()),
        },
        vec![1, 2, 3, 4],
    )
    .unwrap();
    let res_kw_raw = run_one(
        OneWayMethod::KruskalWallis,
        MultiplicitySpec {
            method: MultiplicityMethod::FisherLsd,
            threshold: 0.05,
            report_confidence_intervals: false,
            control_column: None,
            selected_pairs: Some(pairs2.clone()),
        },
        vec![1, 2, 3, 4],
    )
    .unwrap();
    assert_eq!(res_kw.pairwise_comparisons.len(), 2);
    assert_eq!(res_kw_raw.pairwise_comparisons.len(), 2);
    for idx in 0..2 {
        let rp = res_kw_raw.pairwise_comparisons[idx].raw_p_or_q;
        assert_approx_eq(res_kw.pairwise_comparisons[idx].raw_p_or_q, (2.0 * rp).min(1.0), 1e-12, 1e-12, "KW Dunn m=2");
    }

    let res_fried = run_one(
        OneWayMethod::Friedman,
        MultiplicitySpec {
            method: MultiplicityMethod::DunnRankSum,
            threshold: 0.05,
            report_confidence_intervals: false,
            control_column: None,
            selected_pairs: Some(pairs2.clone()),
        },
        vec![1, 2, 3, 4],
    )
    .unwrap();
    assert_eq!(res_fried.pairwise_comparisons.len(), 2);
    // Within-block ranks: [1, 3, 2, 4] in every block -> Zar (2010) Friedman Dunn SE = sqrt(4*5/(6*4)), m=2 Bonf p = 5.691947383262e-2.
    assert_approx_eq(res_fried.pairwise_comparisons[0].raw_p_or_q, 5.691_947_383_262e-2, 1e-11, 1e-11, "Friedman Dunn m=2 (G1,G2)");
    assert_approx_eq(res_fried.pairwise_comparisons[1].raw_p_or_q, 5.691_947_383_262e-2, 1e-11, 1e-11, "Friedman Dunn m=2 (G3,G4)");

    // 6. Brown-Forsythe / Welch with Tamhane T2 and Dunnett T3 over m = 2 pairs.
    let res_t2 = run_one(
        OneWayMethod::BrownForsytheAndWelch,
        MultiplicitySpec {
            method: MultiplicityMethod::TamhaneT2,
            threshold: 0.05,
            report_confidence_intervals: true,
            control_column: None,
            selected_pairs: Some(pairs2.clone()),
        },
        vec![1, 2, 3, 4],
    )
    .unwrap();
    assert_eq!(res_t2.pairwise_comparisons.len(), 2);
    let v0 = sds[0] * sds[0] / 4.0;
    let v1 = sds[1] * sds[1] / 4.0;
    let se_w = (v0 + v1).sqrt();
    let df_w = (v0 + v1).powi(2) / (v0 * v0 / 3.0 + v1 * v1 / 3.0);
    let rp_w = student_t_two_sided_p((means[0] - means[1]) / se_w, df_w).unwrap();
    assert_approx_eq(res_t2.pairwise_comparisons[0].raw_p_or_q, 1.0 - (1.0 - rp_w).powi(2), 1e-12, 1e-12, "Welch Tamhane T2 m=2");

    let res_t3 = run_one(
        OneWayMethod::BrownForsytheAndWelch,
        MultiplicitySpec {
            method: MultiplicityMethod::DunnettT3,
            threshold: 0.05,
            report_confidence_intervals: true,
            control_column: None,
            selected_pairs: Some(pairs2.clone()),
        },
        vec![1, 2, 3, 4],
    )
    .unwrap();
    assert_eq!(res_t3.pairwise_comparisons.len(), 2);
    // R 4.5.2 exact SMM M=2 integral (`nu = 5.068965517241, |t| = 9.819805060620`) -> P = 3.277069442151e-4.
    assert_approx_eq(res_t3.pairwise_comparisons[0].raw_p_or_q, 3.277_069_442_151e-4, 1e-9, 1e-6, "Welch Dunnett T3 m=2 (G1,G2)");

    // 7. Validation guards: empty, self-pair, duplicate (including reversed), OOB/excluded, mutual exclusivity, incompatible methods.
    assert!(matches!(
        run_one(
            OneWayMethod::OrdinaryAnova,
            MultiplicitySpec { method: MultiplicityMethod::Bonferroni, selected_pairs: Some(vec![]), ..MultiplicitySpec::default() },
            vec![1, 2, 3, 4],
        ),
        Err(StatsError::EmptyInput)
    ));
    for bad_pairs in [vec![(1, 1)], vec![(1, 2), (2, 1)], vec![(0, 1)], vec![(1, 9)]] {
        assert!(
            matches!(
                run_one(
                    OneWayMethod::OrdinaryAnova,
                    MultiplicitySpec { method: MultiplicityMethod::Sidak, selected_pairs: Some(bad_pairs), ..MultiplicitySpec::default() },
                    vec![1, 2, 3, 4],
                ),
                Err(StatsError::InvalidParameter { name: "selected_pairs", .. })
            ),
            "expected InvalidParameter for bad selected_pairs"
        );
    }
    assert!(matches!(
        run_one(
            OneWayMethod::OrdinaryAnova,
            MultiplicitySpec {
                method: MultiplicityMethod::Bonferroni,
                control_column: Some(1),
                selected_pairs: Some(vec![(1, 2)]),
                ..MultiplicitySpec::default()
            },
            vec![1, 2, 3, 4],
        ),
        Err(StatsError::IncompatibleAnalysisSpec { .. })
    ));
    for bad_method in [
        MultiplicityMethod::None,
        MultiplicityMethod::TukeyHsd,
        MultiplicityMethod::Dunnett { control_column: 1 },
        MultiplicityMethod::GamesHowell,
        MultiplicityMethod::NewmanKeuls,
        MultiplicityMethod::LinearTrend,
    ] {
        assert!(
            matches!(
                run_one(
                    OneWayMethod::OrdinaryAnova,
                    MultiplicitySpec { method: bad_method, selected_pairs: Some(vec![(1, 2)]), ..MultiplicitySpec::default() },
                    vec![1, 2, 3, 4],
                ),
                Err(StatsError::IncompatibleAnalysisSpec { .. })
            ),
            "expected IncompatibleAnalysisSpec for {bad_method:?} + selected_pairs"
        );
    }
}

#[test]
fn issue_76_two_way_selected_pairs_d1_oracles_and_guards() {
    // Clean-room 2-row x 5-col GroupedTable (col 0 excluded via selected_data_sets = [1, 2, 3, 4]).
    let mut grp = GroupedTable::new(SubcolumnMode::RawReplicates(3), 5, 2).unwrap();
    grp.row_titles = vec![String::from("R0"), String::from("R1")];
    let cell_vals: [[&[f64]; 2]; 5] = [
        [&[900.0, 901.0, 902.0], &[910.0, 911.0, 912.0]], // col 0 (excluded decoy)
        [&[10.0, 11.0, 9.0], &[12.0, 13.0, 11.0]],        // col 1 -> pos 0
        [&[14.0, 15.0, 13.0], &[18.0, 19.0, 17.0]],       // col 2 -> pos 1
        [&[16.0, 17.0, 15.0], &[20.0, 21.0, 19.0]],       // col 3 -> pos 2
        [&[22.0, 23.0, 21.0], &[28.0, 29.0, 27.0]],       // col 4 -> pos 3
    ];
    let names = ["Skip", "C0", "C1", "C2", "C3"];
    for (ci, name) in names.iter().enumerate() {
        grp.data_sets[ci].title = String::from(*name);
        for (ri, row) in cell_vals[ci].iter().enumerate() {
            for (si, &v) in row.iter().enumerate() {
                grp.data_sets[ci].cells[ri][si] = Cell::number(v);
            }
        }
    }
    let sheet = DataSheet::new("grp-76", "Two-Way Selected Pairs", TableArchetype::Grouped(grp)).unwrap();
    // Each active cell has variance 1.0 (3 replicates, df = 2 each) -> pooled MS_resid = 1.0, df_resid = 16.
    let ms_resid = 1.0_f64;
    let df_resid = 16.0_f64;
    let cell_means = [[10.0, 14.0, 16.0, 22.0], [12.0, 18.0, 20.0, 28.0]];

    let run_fac = |mult: MultiplicitySpec, factor: Option<usize>, mode: FactorialComparisonFamilyMode| {
        let mut sp = AnalysisSpec::new(
            "res-fac-76",
            "grp-76",
            AnalysisKind::FactorialAnova(FactorialAnovaSpec {
                multiplicity: mult,
                control_factor: factor,
                comparison_family_mode: mode,
                compute_effect_sizes: false,
                ..FactorialAnovaSpec::default()
            }),
        )
        .unwrap();
        sp.selected_data_sets = vec![1, 2, 3, 4];
        run_analysis(&sheet, &sp)
    };

    // 1. Standard marginal means on column factor (factor 1): chosen sheet col pairs [(1, 2), (3, 4)] -> m = 2.
    let res_marg = run_fac(
        MultiplicitySpec {
            method: MultiplicityMethod::Sidak,
            threshold: 0.05,
            report_confidence_intervals: true,
            control_column: None,
            selected_pairs: Some(vec![(1, 2), (3, 4)]),
        },
        Some(1),
        FactorialComparisonFamilyMode::Standard,
    )
    .unwrap();
    assert!(res_marg.tabs.iter().any(|t| t.id == "multiple-comparisons-factor-b"));
    assert!(!res_marg.tabs.iter().any(|t| t.id == "multiple-comparisons-factor-a"));
    let se_marg = (ms_resid * (2.0 / 6.0)).sqrt();
    let marg_diffs = [
        0.5 * (cell_means[0][0] + cell_means[1][0]) - 0.5 * (cell_means[0][1] + cell_means[1][1]),
        0.5 * (cell_means[0][2] + cell_means[1][2]) - 0.5 * (cell_means[0][3] + cell_means[1][3]),
    ];
    for (idx, &diff) in marg_diffs.iter().enumerate() {
        let rp = student_t_two_sided_p(diff / se_marg, df_resid).unwrap();
        assert_approx_eq(res_marg.pairwise_comparisons[idx].raw_p_or_q, 1.0 - (1.0 - rp).powi(2), 1e-11, 1e-11, "2-way marginal Sidak m=2");
    }

    // 2. PerSliceFamilies (2 rows x 2 chosen col pairs -> each slice adjusted with m = 2) vs TwoFactorFamilies (single family m = 4).
    let res_slice = run_fac(
        MultiplicitySpec {
            method: MultiplicityMethod::Bonferroni,
            threshold: 0.05,
            report_confidence_intervals: false,
            control_column: None,
            selected_pairs: Some(vec![(1, 2), (3, 4)]),
        },
        Some(1),
        FactorialComparisonFamilyMode::PerSliceFamilies,
    )
    .unwrap();
    let res_single = run_fac(
        MultiplicitySpec {
            method: MultiplicityMethod::Bonferroni,
            threshold: 0.05,
            report_confidence_intervals: false,
            control_column: None,
            selected_pairs: Some(vec![(1, 2), (3, 4)]),
        },
        Some(1),
        FactorialComparisonFamilyMode::TwoFactorFamilies,
    )
    .unwrap();
    assert_eq!(res_slice.pairwise_comparisons.len(), 4);
    assert_eq!(res_single.pairwise_comparisons.len(), 4);
    let se_cell = (ms_resid * (2.0 / 3.0)).sqrt();
    let expected_slice_diffs = [
        cell_means[0][0] - cell_means[0][1],
        cell_means[0][2] - cell_means[0][3],
        cell_means[1][0] - cell_means[1][1],
        cell_means[1][2] - cell_means[1][3],
    ];
    for (idx, &diff) in expected_slice_diffs.iter().enumerate() {
        let rp = student_t_two_sided_p(diff / se_cell, df_resid).unwrap();
        assert_approx_eq(res_slice.pairwise_comparisons[idx].raw_p_or_q, (2.0 * rp).min(1.0), 1e-11, 1e-11, "PerSlice m=2");
        assert_approx_eq(res_single.pairwise_comparisons[idx].raw_p_or_q, (4.0 * rp).min(1.0), 1e-11, 1e-11, "TwoFactor single family m=4");
    }

    // 3. Row-factor selected pairs (control_factor = Some(0), pair (0, 1)) under Standard & RM ColumnFactorMatched.
    let res_row = run_fac(
        MultiplicitySpec {
            method: MultiplicityMethod::Sidak,
            threshold: 0.05,
            report_confidence_intervals: false,
            control_column: None,
            selected_pairs: Some(vec![(0, 1)]),
        },
        Some(0),
        FactorialComparisonFamilyMode::Standard,
    )
    .unwrap();
    assert!(res_row.tabs.iter().any(|t| t.id == "multiple-comparisons-factor-a"));
    assert!(!res_row.tabs.iter().any(|t| t.id == "multiple-comparisons-factor-b"));
    assert_eq!(res_row.pairwise_comparisons.len(), 5, "1 marginal A pair + 4 simple-effect A pairs");
    // Row 0 mean = 15.5, Row 1 mean = 19.5 (diff = -4.0, n_row = 12, se = sqrt(1/6)), df = 16 -> 2*pt(-4*sqrt(6), 16).
    assert_approx_eq(res_row.pairwise_comparisons[0].raw_p_or_q, 3.646_242_140_251_772_4e-8, 1e-14, 1e-9, "2-way Row factor R0-R1 p");

    // 4. Guard checks: incompatible family modes, skipped column pair, OOB factor.
    for bad_mode in [
        FactorialComparisonFamilyMode::CellsDifferingByOneFactor,
        FactorialComparisonFamilyMode::SingleGrandFamily,
        FactorialComparisonFamilyMode::PreselectedPairs,
    ] {
        assert!(matches!(
            run_fac(
                MultiplicitySpec { method: MultiplicityMethod::Sidak, selected_pairs: Some(vec![(1, 2)]), ..MultiplicitySpec::default() },
                Some(1),
                bad_mode,
            ),
            Err(StatsError::IncompatibleAnalysisSpec { .. })
        ));
    }
    assert!(matches!(
        run_fac(
            MultiplicitySpec { method: MultiplicityMethod::Sidak, selected_pairs: Some(vec![(0, 1)]), ..MultiplicitySpec::default() },
            Some(1),
            FactorialComparisonFamilyMode::PerSliceFamilies,
        ),
        Err(StatsError::InvalidParameter { name: "selected_pairs", .. })
    ));
}
