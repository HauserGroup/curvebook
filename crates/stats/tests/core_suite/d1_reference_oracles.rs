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

use crate::common::{
    cell_ci_finite, col_sheet, col_sheet_cells, grouped_sheet, mv_num_sheet, run_kind, run_kind_sel, scalar, survival_sheet, tab_by_id,
};
use curvebook_doc::{
    AnalysisKind, Cell, ColumnDesignHint, ConfidenceLevel, ContingencyMethod, ContingencySpec, CoxTieMethod, DataSheet, DescriptiveSpec,
    FactorialAnovaSpec, FactorialComparisonFamilyMode, GlmFamily, GlmSpec, LinearRegressionSpec, MultipleVariablesTable, MultiplicityMethod,
    MultiplicitySpec, MultivariateSpec, NestedAnalysisSpec, NestedTable, OneWayAnovaSpec, OneWayMethod, RepeatedMeasuresDesign, ResultCell,
    ResultTabKind, RocCiMethod, RocSpec, SubcolumnMode, SumOfSquaresType, SummarizedPoint, SurvivalAnalysisSpec, SurvivalObservation, SurvivalStatus,
    TableArchetype, TwoGroupSpec,
};
use curvebook_math::DenseMatrix;
use curvebook_math::dist::{
    dunnett_two_sided_crit_loadings, dunnett_two_sided_p_loadings, max_studentized_range_sf, norm_two_sided_p, student_t_two_sided_isf,
    student_t_two_sided_p,
};
use curvebook_stats::StatsError;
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
use curvebook_stats::regression::{
    multiple_linear_regression, multiple_logistic_regression, multiple_negbin_regression, multiple_poisson_regression,
};
use curvebook_stats::roc::{compare_roc_delong_paired, compare_roc_unpaired, roc_curve_analysis};
use curvebook_stats::survival::{
    CoxSubject, compare_survival_curves, cox_ph_regression, kaplan_meier_curve, log_rank_trend_test, two_cohort_hazard_ratio,
};
use curvebook_stats::two_group::{
    MannWhitneyPMethod, bland_altman, f_test_variances, ks_two_sample, levene_variance_test, lognormal_unpaired_t_test, mann_whitney_u,
    mann_whitney_u_with_method, multiple_row_t_tests, paired_t_test, ratio_paired_t_test, unpaired_t_test, welch_t_test, wilcoxon_matched_pairs,
};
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

fn mult_spec(method: MultiplicityMethod, ci: bool, ctrl: Option<usize>, pairs: Option<Vec<(usize, usize)>>) -> MultiplicitySpec {
    MultiplicitySpec { method, threshold: 0.05, report_confidence_intervals: ci, control_column: ctrl, selected_pairs: pairs }
}

fn run_ow(sheet: &DataSheet, method: OneWayMethod, mult: MultiplicitySpec, selected: Vec<usize>) -> Result<curvebook_doc::ResultSheet, StatsError> {
    let kind = AnalysisKind::OneWayAnova(OneWayAnovaSpec { method, compute_effect_sizes: false, multiplicity: mult, ..OneWayAnovaSpec::default() });
    run_kind_sel(sheet, kind, selected)
}

fn run_fac_sel(
    sheet: &DataSheet,
    mult: MultiplicitySpec,
    control_factor: Option<usize>,
    mode: FactorialComparisonFamilyMode,
    rm: RepeatedMeasuresDesign,
    selected: Vec<usize>,
) -> Result<curvebook_doc::ResultSheet, StatsError> {
    let kind = AnalysisKind::FactorialAnova(FactorialAnovaSpec {
        repeated_measures: rm,
        multiplicity: mult,
        control_factor,
        comparison_family_mode: mode,
        compute_effect_sizes: false,
        ..FactorialAnovaSpec::default()
    });
    run_kind_sel(sheet, kind, selected)
}

fn assert_ci_cell_approx(cell: &ResultCell, exp_lo: f64, exp_hi: f64, tol: f64, label: &str) {
    let (lo, hi) = cell_ci_finite(cell);
    assert_approx_eq(lo, exp_lo, tol, tol, &format!("{label} CI lo"));
    assert_approx_eq(hi, exp_hi, tol, tol, &format!("{label} CI hi"));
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
    assert_eq!(mci.lower_rank_1based, 2);
    assert_eq!(mci.upper_rank_1based, 9);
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
    let excl_cells =
        [Cell::number(10.0), Cell::number(12.0), Cell::parse_import_token("*9999.0", '.', true), Cell::number(14.0), Cell::excluded_number(5000.0)];
    let sheet = col_sheet_cells("d1", ColumnDesignHint::UnpairedReplicates, &[("Group", &excl_cells)]);
    let res = run_kind_sel(&sheet, AnalysisKind::DescriptiveStats(DescriptiveSpec::default()), vec![0]).unwrap();
    assert_approx_eq(scalar(&res, "Mean"), 12.0, 1e-12, 0.0, "excluded points omitted from mean");
    assert_approx_eq(scalar(&res, "N"), 3.0, 1e-12, 0.0, "excluded points omitted from N");
}

#[test]
fn oracle_descriptive_type6_percentiles_visibility_and_precision_validation() {
    use curvebook_doc::DescriptiveMetricVisibility;

    // D1 Provenance: R 4.5.2 `quantile(x, probs, type = 6)` (Hyndman & Fan 1996 Definition 6).
    let x7 = [1.5, 2.2, 3.7, 5.1, 8.9, 13.4, 21.0];
    let x10 = [2.0, 4.0, 6.0, 8.0, 10.0, 12.0, 14.0, 16.0, 18.0, 20.0];
    struct PctCase<'a> {
        name: &'a str,
        vals: &'a [f64],
        p_hi: f64,
        exp_lo: f64,
        exp_hi: f64,
        citation: &'a str,
    }
    let cases = [
        PctCase { name: "X7_80", vals: &x7, p_hi: 80.0, exp_lo: 1.92, exp_hi: 16.44, citation: "R 4.5.2 Hyndman & Fan 1996 Type 6 n=7 P20/P80" },
        PctCase { name: "X10_75", vals: &x10, p_hi: 75.0, exp_lo: 5.5, exp_hi: 16.5, citation: "R 4.5.2 Hyndman & Fan 1996 Type 6 n=10 P25/P75" },
        PctCase {
            name: "X10_95",
            vals: &x10,
            p_hi: 95.0,
            exp_lo: 2.0,
            exp_hi: 20.0,
            citation: "R 4.5.2 Hyndman & Fan 1996 Type 6 n=10 P5/P95 clamped",
        },
    ];
    for c in &cases {
        let s = summarize_column(c.name, c.vals, 0, conf_95(), Some(c.p_hi)).unwrap();
        assert_approx_eq(s.custom_lower_percentile.unwrap().1, c.exp_lo, 1e-13, 0.0, c.citation);
        assert_approx_eq(s.custom_upper_percentile.unwrap().1, c.exp_hi, 1e-13, 0.0, c.citation);
    }
    let s7_75 = summarize_column("X7", &x7, 0, conf_95(), Some(75.0)).unwrap();
    assert_approx_eq(s7_75.custom_lower_percentile.unwrap().1, s7_75.q1, 1e-13, 0.0, "n=7 Type 6 P25 == Q1");
    assert_approx_eq(s7_75.custom_upper_percentile.unwrap().1, s7_75.q3, 1e-13, 0.0, "n=7 Type 6 P75 == Q3");

    // Degenerate / invalid input guards.
    assert!(matches!(summarize_column("Empty", &[], 0, conf_95(), None), Err(StatsError::EmptyInput)));
    for bad in [&[1.0, f64::NAN, 3.0][..], &[1.0, f64::INFINITY, 3.0]] {
        assert!(matches!(summarize_column("Bad", bad, 0, conf_95(), None), Err(StatsError::Math(curvebook_math::MathError::DomainError { .. }))));
    }
    let s10_50 = summarize_column("X10", &x10, 0, conf_95(), Some(50.0)).unwrap();
    assert_approx_eq(s10_50.custom_lower_percentile.unwrap().1, s10_50.median, 1e-13, 0.0, "n=10 P50 == median");
    assert_approx_eq(s10_50.custom_upper_percentile.unwrap().1, s10_50.median, 1e-13, 0.0, "n=10 P50 upper == median");
    for bad_p in [49.9, 100.0, 0.0, -5.0, f64::NAN, f64::INFINITY] {
        assert!(matches!(summarize_column("BadP", &x10, 0, conf_95(), Some(bad_p)), Err(StatsError::InvalidParameter { .. })), "P={bad_p}");
    }

    // Per-metric visibility toggles and significant_digits bounds via run_analysis.
    let sheet = col_sheet("d-vis", &[("Assay", &x10)]);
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
    let base_res =
        run_kind(&sheet, AnalysisKind::DescriptiveStats(DescriptiveSpec { custom_upper_percentile: Some(90.0), ..Default::default() })).unwrap();
    let base_tab = tab_by_id(&base_res, "desc-summary");
    for lbl in target_hidden_rows {
        assert!(base_tab.row_labels.iter().any(|l| l == lbl), "baseline missing `{lbl}`");
    }
    assert!(base_tab.footnotes.iter().any(|f| f.contains(sd_ci_footnote)));

    let mut vis = DescriptiveMetricVisibility::all();
    (vis.harmonic_mean, vis.quadratic_mean, vis.ci_of_sd, vis.skewness_kurtosis) = (false, false, false, false);
    let desc_spec = DescriptiveSpec {
        visible_metrics: vis,
        significant_digits: Some(4),
        custom_upper_percentile: Some(90.0),
        save_as_default: true,
        ..Default::default()
    };
    let res = run_kind(&sheet, AnalysisKind::DescriptiveStats(desc_spec)).unwrap();
    let tab = tab_by_id(&res, "desc-summary");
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
    let res_min = run_kind(&sheet, AnalysisKind::DescriptiveStats(DescriptiveSpec { visible_metrics: none_vis, ..Default::default() })).unwrap();
    assert_eq!(tab_by_id(&res_min, "desc-summary").row_labels, vec!["Number of values", "Excluded values"]);

    for bad_digits in [0_u8, 16_u8] {
        let kind = AnalysisKind::DescriptiveStats(DescriptiveSpec { significant_digits: Some(bad_digits), ..Default::default() });
        assert!(matches!(run_kind(&sheet, kind), Err(StatsError::InvalidParameter { name: "significant_digits", .. })));
    }
}

#[test]
fn descriptive_integer_counts_emit_exact_result_cell_integer() {
    let mut cells = vec![Cell::number(12.0); 123];
    cells.extend([Cell::excluded_number(99.0), Cell::excluded_number(100.0)]);
    let ds_123 = col_sheet_cells("d-123", ColumnDesignHint::UnpairedReplicates, &[("S", &cells)]);
    let res_123 = run_kind(&ds_123, AnalysisKind::DescriptiveStats(DescriptiveSpec { significant_digits: Some(2), ..Default::default() })).unwrap();
    let tab_123 = tab_by_id(&res_123, "desc-summary");
    let row_of = |lbl: &str| &tab_123.rows[tab_123.row_labels.iter().position(|l| l == lbl).unwrap()][0];
    assert_eq!(*row_of("Number of values"), ResultCell::Integer(123));
    assert_eq!(*row_of("Excluded values"), ResultCell::Integer(2));
    assert!(matches!(*row_of("Mean"), ResultCell::Number { value, .. } if (value - 12.0).abs() < 1e-12));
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

    struct MwOracleCase {
        name: &'static str,
        citation: &'static str,
        a: Vec<f64>,
        b: Vec<f64>,
        exact: bool,
        exp_u_a: Option<f64>,
        exp_p2: f64,
        exp_p1: Option<f64>,
        tol_abs: f64,
        tol_rel: f64,
        check_swap: bool,
    }
    let cases = [
        MwOracleCase {
            name: "N=45 untied",
            citation: "R 4.5.2 wilcox.test exact=TRUE (Mann & Whitney 1947)",
            a: (0..23).map(|i| (2 * i + 1) as f64).collect(),
            b: (1..=8).map(|i| (2 * i) as f64).chain((23..=36).map(|i| (2 * i) as f64)).collect(),
            exact: true,
            exp_u_a: Some(148.0),
            exp_p2: 0.016_601_200_621_972_425,
            exp_p1: Some(0.008_300_600_310_986_213),
            tol_abs: 1e-12,
            tol_rel: 1e-12,
            check_swap: true,
        },
        MwOracleCase {
            name: "N=108 untied",
            citation: "R 4.5.2 wilcox.test exact=TRUE (Mann & Whitney 1947)",
            a: (0..46).map(|i| (2 * i + 1) as f64).collect(),
            b: (1..=25).map(|i| (2 * i) as f64).chain((46..=82).map(|i| (2 * i) as f64)).collect(),
            exact: true,
            exp_u_a: Some(825.0),
            exp_p2: 0.000_148_080_809_947_160_62,
            exp_p1: None,
            tol_abs: 1e-12,
            tol_rel: 1e-12,
            check_swap: false,
        },
        MwOracleCase {
            name: "N=19 tied",
            citation: "Streitberg & Röhmel (1986) conditional permutation DP",
            a: vec![4.0, 5.0, 5.0, 7.0, 8.0, 9.0, 10.0, 10.0, 12.0, 14.0],
            b: vec![2.0, 3.0, 5.0, 5.0, 6.0, 7.0, 7.0, 8.0, 11.0],
            exact: true,
            exp_u_a: None,
            exp_p2: 6260.0 / 46189.0,
            exp_p1: Some(284.0 / 4199.0),
            tol_abs: 1e-12,
            tol_rel: 1e-12,
            check_swap: true,
        },
        MwOracleCase {
            name: "N=20 heavy-tie",
            citation: "Streitberg & Röhmel (1986) exact p=1.0",
            a: vec![0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 5.0],
            b: vec![0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 2.0, 3.0],
            exact: true,
            exp_u_a: None,
            exp_p2: 1.0,
            exp_p1: Some(0.5),
            tol_abs: 1e-12,
            tol_rel: 1e-12,
            check_swap: false,
        },
        MwOracleCase {
            name: "N=20 skewed empty-tail",
            citation: "Streitberg & Röhmel (1986) empty opposite tail p2=p1=1/114",
            a: vec![0.0, 0.0, 10.0, 20.0, 30.0],
            b: vec![0.0; 15],
            exact: true,
            exp_u_a: None,
            exp_p2: 1.0 / 114.0,
            exp_p1: Some(1.0 / 114.0),
            tol_abs: 1e-12,
            tol_rel: 1e-12,
            check_swap: true,
        },
        MwOracleCase {
            name: "N=24 skewed",
            citation: "Streitberg & Röhmel (1986) asymmetric tied N=24",
            a: vec![0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 2.0, 3.0, 4.0],
            b: vec![0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.5],
            exact: true,
            exp_u_a: None,
            exp_p2: 173.0 / 966.0,
            exp_p1: Some(65.0 / 966.0),
            tol_abs: 1e-12,
            tol_rel: 1e-12,
            check_swap: false,
        },
        MwOracleCase {
            name: "N=24 asym",
            citation: "Streitberg & Röhmel (1986) asymmetric tied N=24b",
            a: vec![1.0, 1.0, 1.0, 2.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0, 10.0],
            b: vec![1.0, 1.0, 1.0, 1.0, 1.0, 2.0, 2.0, 2.0, 3.0, 4.0, 5.0],
            exact: true,
            exp_u_a: None,
            exp_p2: 45_891.0 / 832_048.0,
            exp_p1: Some(35_279.0 / 1_248_072.0),
            tol_abs: 1e-12,
            tol_rel: 1e-12,
            check_swap: false,
        },
        MwOracleCase {
            name: "N=60 discrete ordinal",
            citation: "Streitberg & Röhmel (1986) tied N=60",
            a: (0..25).map(|i| (i % 6) as f64).collect(),
            b: (0..35).map(|i| ((i % 6) + usize::from(i % 3 == 0)) as f64).collect(),
            exact: true,
            exp_u_a: None,
            exp_p2: 0.399_625_726_545_443_15,
            exp_p1: Some(0.199_550_214_718_174_1),
            tol_abs: 1e-12,
            tol_rel: 1e-12,
            check_swap: false,
        },
        MwOracleCase {
            name: "N=200 untied",
            citation: "R 4.5.2 wilcox.test exact=TRUE near-budget N=200",
            a: (0..95).map(|i| (2 * i + 1) as f64).collect(),
            b: (1..=40).map(|i| (2 * i) as f64).chain((95..=159).map(|i| (2 * i) as f64)).collect(),
            exact: true,
            exp_u_a: Some(2_980.0),
            exp_p2: 5.914_269_068_716_662e-7,
            exp_p1: Some(2.957_134_534_358_331e-7),
            tol_abs: 1e-14,
            tol_rel: 1e-11,
            check_swap: false,
        },
        MwOracleCase {
            name: "N=120 tied",
            citation: "Streitberg & Röhmel (1986) near-budget N=120",
            a: (0..50).map(|i| (i % 8) as f64).collect(),
            b: (0..70).map(|i| ((i % 8) + usize::from(i % 4 == 0)) as f64).collect(),
            exact: true,
            exp_u_a: None,
            exp_p2: 0.475_745_260_746_708_03,
            exp_p1: Some(0.237_858_150_566_633_04),
            tol_abs: 1e-11,
            tol_rel: 1e-11,
            check_swap: false,
        },
        MwOracleCase {
            name: "N=260 above-budget asymp",
            citation: "R 4.5.2 wilcox.test exact=FALSE correct=TRUE (Hollander, Wolfe & Chicken 2014)",
            a: (0..130).map(|i| i as f64).collect(),
            b: (0..130).map(|i| i as f64 + 15.0).collect(),
            exact: false,
            exp_u_a: Some(6612.5),
            exp_p2: 0.002_445_420_453_906_451_3,
            exp_p1: None,
            tol_abs: 1e-10,
            tol_rel: 1e-10,
            check_swap: false,
        },
    ];
    for c in &cases {
        let mw2 = mann_whitney_u(&c.a, &c.b, true, conf_95()).unwrap();
        assert_eq!(mw2.exact_p_used, c.exact, "{} ({})", c.name, c.citation);
        if let Some(u) = c.exp_u_a {
            assert_approx_eq(mw2.u_a, u, 1e-12, 0.0, &format!("{} U_a", c.name));
        }
        assert_approx_eq(mw2.p_value, c.exp_p2, c.tol_abs, c.tol_rel, &format!("{} 2-tail", c.name));
        if let Some(p1) = c.exp_p1 {
            let mw1 = mann_whitney_u(&c.a, &c.b, false, conf_95()).unwrap();
            assert_eq!(mw1.exact_p_used, c.exact, "{} 1-tail exact flag", c.name);
            assert_approx_eq(mw1.p_value, p1, c.tol_abs, c.tol_rel, &format!("{} 1-tail", c.name));
            if c.check_swap {
                assert_approx_eq(
                    mann_whitney_u(&c.b, &c.a, false, conf_95()).unwrap().p_value,
                    mw1.p_value,
                    1e-13,
                    1e-13,
                    &format!("{} swap 1-tail", c.name),
                );
            }
        }
        if c.check_swap {
            assert_approx_eq(
                mann_whitney_u(&c.b, &c.a, true, conf_95()).unwrap().p_value,
                mw2.p_value,
                1e-13,
                1e-13,
                &format!("{} swap 2-tail", c.name),
            );
        }
    }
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

    struct KwOracleCase {
        name: &'static str,
        citation: &'static str,
        groups: Vec<Vec<f64>>,
        exact: bool,
        exp_h: Option<f64>,
        exp_p: f64,
        tol: f64,
        check_perm: bool,
    }
    let cases = [
        KwOracleCase {
            name: "k=2 N=14 untied",
            citation: "R 4.5.2 wilcox.test exact=TRUE",
            groups: vec![vec![1.0, 3.0, 5.0, 7.0, 9.0, 11.0], vec![2.0, 4.0, 6.0, 8.0, 10.0, 12.0, 14.0, 16.0]],
            exact: true,
            exp_h: None,
            exp_p: 0.282_384_282_384_282_4,
            tol: 1e-12,
            check_perm: false,
        },
        KwOracleCase {
            name: "KW1952 (3,3,3) H=7.2",
            citation: "Kruskal & Wallis (1952) Table 6.1",
            groups: vec![vec![1.0, 2.0, 3.0], vec![4.0, 5.0, 6.0], vec![7.0, 8.0, 9.0]],
            exact: true,
            exp_h: Some(7.2),
            exp_p: 1.0 / 280.0,
            tol: 1e-12,
            check_perm: false,
        },
        KwOracleCase {
            name: "KW1952 (3,3,3) H=268/45",
            citation: "Kruskal & Wallis (1952) Table 6.1",
            groups: vec![vec![1.0, 2.0, 5.0], vec![3.0, 4.0, 6.0], vec![7.0, 8.0, 9.0]],
            exact: true,
            exp_h: Some(268.0 / 45.0),
            exp_p: 0.025,
            tol: 1e-12,
            check_perm: false,
        },
        KwOracleCase {
            name: "k=3 (5,5,5) heavy-tie",
            citation: "Baglivo, Olivier & Pagano (1992) exact DP",
            groups: vec![vec![0.0, 0.0, 0.0, 1.0, 2.0], vec![0.0, 0.0, 1.0, 2.0, 3.0], vec![0.0, 1.0, 2.0, 3.0, 4.0]],
            exact: true,
            exp_h: None,
            exp_p: 6631.0 / 21_021.0,
            tol: 1e-12,
            check_perm: true,
        },
        KwOracleCase {
            name: "k=3 (3,9,9) N=21",
            citation: "Meyer & Seaman (2013) exact DP",
            groups: vec![
                vec![1.0, 2.0, 5.0],
                vec![3.0, 4.0, 6.0, 8.0, 10.0, 12.0, 14.0, 16.0, 18.0],
                vec![7.0, 9.0, 11.0, 13.0, 15.0, 17.0, 19.0, 20.0, 21.0],
            ],
            exact: true,
            exp_h: None,
            exp_p: 182_103.0 / 32_332_300.0,
            tol: 1e-12,
            check_perm: true,
        },
        KwOracleCase {
            name: "k=4 (3,4,4,4) MITM",
            citation: "Iman, Quade & Alexander (1975) exact MITM",
            groups: vec![vec![1.0, 2.0, 4.0], vec![3.0, 5.0, 7.0, 8.0], vec![6.0, 9.0, 10.0, 12.0], vec![11.0, 13.0, 14.0, 15.0]],
            exact: true,
            exp_h: None,
            exp_p: 487.0 / 2_627_625.0,
            tol: 1e-12,
            check_perm: true,
        },
        KwOracleCase {
            name: "k=4 (4,4,4,4) tied",
            citation: "Baglivo, Olivier & Pagano (1992) exact DP",
            groups: vec![vec![1.0, 2.0, 2.0, 4.0], vec![2.0, 3.0, 5.0, 6.0], vec![5.0, 7.0, 8.0, 8.0], vec![8.0, 9.0, 10.0, 11.0]],
            exact: true,
            exp_h: None,
            exp_p: 2.0 / 18_375.0,
            tol: 1e-12,
            check_perm: false,
        },
        KwOracleCase {
            name: "k=5 (3,3,3,3,3) max-sep",
            citation: "Meyer & Seaman (2013) B&B+MITM",
            groups: vec![vec![1.0, 2.0, 3.0], vec![4.0, 5.0, 6.0], vec![7.0, 8.0, 9.0], vec![10.0, 11.0, 12.0], vec![13.0, 14.0, 15.0]],
            exact: true,
            exp_h: Some(13.5),
            exp_p: 1.0 / 1_401_400.0,
            tol: 1e-12,
            check_perm: false,
        },
        KwOracleCase {
            name: "k=5 (3,3,3,3,3) H=11.5",
            citation: "Meyer & Seaman (2013) B&B+MITM",
            groups: vec![vec![1.0, 2.0, 5.0], vec![3.0, 4.0, 8.0], vec![6.0, 7.0, 11.0], vec![9.0, 10.0, 13.0], vec![12.0, 14.0, 15.0]],
            exact: true,
            exp_h: Some(11.5),
            exp_p: 71.0 / 53_900.0,
            tol: 1e-12,
            check_perm: false,
        },
        KwOracleCase {
            name: "k=3 N=30 above-budget",
            citation: "R 4.5.2 kruskal.test chi^2(2)",
            groups: vec![
                (1..=10).map(f64::from).collect(),
                (0..10).map(|i| (3 + 2 * i) as f64).collect(),
                (0..10).map(|i| (6 + 2 * i) as f64).collect(),
            ],
            exact: false,
            exp_h: Some(11.716_956_327_985_745),
            exp_p: 0.002_855_586_111_375_120_3,
            tol: 1e-10,
            check_perm: false,
        },
    ];
    for c in &cases {
        let slices: Vec<&[f64]> = c.groups.iter().map(Vec::as_slice).collect();
        let kw = kruskal_wallis_test(&slices).unwrap();
        assert_eq!(kw.exact_p_used, c.exact, "{} ({})", c.name, c.citation);
        if let Some(h) = c.exp_h {
            assert_approx_eq(kw.h_statistic, h, c.tol, if c.exact { 0.0 } else { c.tol }, &format!("{} H", c.name));
        }
        assert_approx_eq(kw.p_value, c.exp_p, c.tol, c.tol, &format!("{} p", c.name));
        if c.check_perm {
            let mut rot = slices.clone();
            rot.rotate_left(1);
            assert_approx_eq(kw.p_value, kruskal_wallis_test(&rot).unwrap().p_value, 1e-13, 1e-13, &format!("{} perm invariance", c.name));
        }
    }
    let at2 = [1.0, 2.0, 2.0, 5.0, 7.0];
    let bt2 = [2.0, 4.0, 5.0, 8.0, 9.0, 10.0];
    let kw2_t = kruskal_wallis_test(&[&at2, &bt2]).unwrap();
    assert!(kw2_t.exact_p_used);
    assert_approx_eq(kw2_t.p_value, mann_whitney_u(&at2, &bt2, true, conf_95()).unwrap().p_value, 1e-12, 1e-12, "k=2 tied KW == exact MW");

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

    for (design, exp_f, label) in [
        (RepeatedMeasuresDesign::BothFactorsMatched, [16_176.550_46, 4_401.769_23, 21.498_01], "RM2 Both"),
        (RepeatedMeasuresDesign::ColumnFactorMatched, [29.302_42, 5_984.104_58, 17.633_99], "RM2 Col"),
        (RepeatedMeasuresDesign::RowFactorMatched, [19_591.600_00, 13.509_93, 19.985_19], "RM2 Row"),
    ] {
        let (res, _) = fit_rm_two_way_anova(&rm2_data, "Dose", "Time", design).unwrap();
        for (i, &ef) in exp_f.iter().enumerate() {
            assert_approx_eq(res.terms[i].f_statistic.unwrap(), ef, 1e-4, 1e-5, &format!("{label} F[{i}]"));
        }
    }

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

#[test]
fn oracle_roc_curve_newcombe_score_ci() {
    // D1 Provenance: Python 3.13 + mpmath (50-digit precision, findroot) solving Newcombe (2006,
    // Stat Med 25(4):559-573, Part 2, Method 5, doi:10.1002/sim.2324), 2026-12-03.
    let ctrl_a = [1.2, 1.8, 2.1, 2.5, 2.9, 3.3, 3.6, 4.1];
    let case_a = [2.7, 3.4, 3.9, 4.4, 4.8, 5.2, 5.9, 6.3, 6.8, 7.4];

    // 1. Standard 95% and 99% CIs on (n0=8, n1=10, AUC=0.9125) — naturally bounded inside (0, 1).
    let nc_95 = roc_curve_analysis(&ctrl_a, &case_a, RocCiMethod::Newcombe, conf_95()).unwrap();
    assert_approx_eq(nc_95.auc, 0.9125, 1e-12, 0.0, "Newcombe AUC");
    assert_approx_eq(nc_95.se, 0.073_824_157_636_266_36, 1e-12, 1e-12, "Newcombe SE (95%)");
    assert_approx_eq(nc_95.ci.0, 0.652_153_138_656_026_1, 1e-11, 1e-11, "Newcombe CI lo (95%)");
    assert_approx_eq(nc_95.ci.1, 0.980_687_646_324_95, 1e-11, 1e-11, "Newcombe CI hi (95%)");

    let nc_99 = roc_curve_analysis(&ctrl_a, &case_a, RocCiMethod::Newcombe, ConfidenceLevel::new(99.0).unwrap()).unwrap();
    assert_approx_eq(nc_99.ci.0, 0.552_500_549_694_973_1, 1e-11, 1e-11, "Newcombe CI lo (99%)");
    assert_approx_eq(nc_99.ci.1, 0.986_737_904_705_294_2, 1e-11, 1e-11, "Newcombe CI hi (99%)");

    // 2. Worked examples: (n0=50, n1=50, AUC=0.9), (n0=10, n1=10, AUC=0.8), (n0=20, n1=5, AUC=0.8).
    let ctrl_50: Vec<f64> = (0..50).map(f64::from).collect();
    let mut case_50 = vec![100.0; 45];
    case_50.extend(std::iter::repeat_n(-1.0, 5));
    let nc_50 = roc_curve_analysis(&ctrl_50, &case_50, RocCiMethod::Newcombe, conf_95()).unwrap();
    assert_approx_eq(nc_50.auc, 0.9, 1e-12, 0.0, "Newcombe worked 50/50 AUC");
    assert_approx_eq(nc_50.se, 0.032_123_863_150_811_38, 1e-12, 1e-12, "Newcombe worked 50/50 SE");
    assert_approx_eq(nc_50.ci.0, 0.815_916_351_642_687_2, 1e-11, 1e-11, "Newcombe worked 50/50 lo");
    assert_approx_eq(nc_50.ci.1, 0.946_221_823_234_212_2, 1e-11, 1e-11, "Newcombe worked 50/50 hi");

    let ctrl_10: Vec<f64> = (0..10).map(f64::from).collect();
    let mut case_10 = vec![100.0; 8];
    case_10.extend(std::iter::repeat_n(-1.0, 2));
    let nc_10 = roc_curve_analysis(&ctrl_10, &case_10, RocCiMethod::Newcombe, conf_95()).unwrap();
    assert_approx_eq(nc_10.auc, 0.8, 1e-12, 0.0, "Newcombe worked 10/10 AUC");
    assert_approx_eq(nc_10.se, 0.101_980_390_271_855_7, 1e-12, 1e-12, "Newcombe worked 10/10 SE");
    assert_approx_eq(nc_10.ci.0, 0.541_800_987_257_357_1, 1e-11, 1e-11, "Newcombe worked 10/10 lo");
    assert_approx_eq(nc_10.ci.1, 0.925_519_815_922_747_6, 1e-11, 1e-11, "Newcombe worked 10/10 hi");

    let ctrl_20: Vec<f64> = (0..20).map(f64::from).collect();
    let case_5 = [100.0, 100.0, 100.0, 100.0, -1.0];
    let nc_asym = roc_curve_analysis(&ctrl_20, &case_5, RocCiMethod::Newcombe, conf_95()).unwrap();
    assert_approx_eq(nc_asym.auc, 0.8, 1e-12, 0.0, "Newcombe asym 20/5 AUC");
    assert_approx_eq(nc_asym.se, 0.113_333_333_333_333_33, 1e-12, 1e-12, "Newcombe asym 20/5 SE");
    assert_approx_eq(nc_asym.ci.0, 0.511_593_926_968_869_8, 1e-11, 1e-11, "Newcombe asym 20/5 lo");
    assert_approx_eq(nc_asym.ci.1, 0.932_571_782_869_338_4, 1e-11, 1e-11, "Newcombe asym 20/5 hi");

    // 3. Analytical boundary factoring at AUC == 1.0 and AUC == 0.0 (n0=5, n1=5).
    let (sep_c, sep_k) = ([1.0, 2.0, 3.0, 4.0, 5.0], [10.0, 20.0, 30.0, 40.0, 50.0]);
    let nc_sep = roc_curve_analysis(&sep_c, &sep_k, RocCiMethod::Newcombe, conf_95()).unwrap();
    assert_approx_eq(nc_sep.auc, 1.0, 1e-12, 0.0, "Newcombe sep AUC");
    assert_approx_eq(nc_sep.se, 0.0, 1e-12, 0.0, "Newcombe sep SE");
    assert_approx_eq(nc_sep.ci.0, 0.642_702_823_931_043, 1e-11, 1e-11, "Newcombe sep lo");
    assert_approx_eq(nc_sep.ci.1, 1.0, 1e-12, 0.0, "Newcombe sep hi");

    let nc_rev = roc_curve_analysis(&sep_k, &sep_c, RocCiMethod::Newcombe, conf_95()).unwrap();
    assert_approx_eq(nc_rev.auc, 0.0, 1e-12, 0.0, "Newcombe rev AUC");
    assert_approx_eq(nc_rev.ci.0, 0.0, 1e-12, 0.0, "Newcombe rev lo");
    assert_approx_eq(nc_rev.ci.1, 0.357_297_176_068_956_9, 1e-11, 1e-11, "Newcombe rev hi");

    // 4. All-tied (AUC=0.5), heavy ties (AUC=0.75), and single-subject groups (n0=10,n1=1 and n0=1,n1=1).
    let nc_tied = roc_curve_analysis(&[5.0; 5], &[5.0; 5], RocCiMethod::Newcombe, conf_95()).unwrap();
    assert_approx_eq(nc_tied.se, 0.191_485_421_551_267_62, 1e-12, 1e-12, "Newcombe tied SE");
    assert_approx_eq(nc_tied.ci.0, 0.205_613_057_289_471_4, 1e-11, 1e-11, "Newcombe tied lo");
    assert_approx_eq(nc_tied.ci.1, 0.794_386_942_710_528_6, 1e-11, 1e-11, "Newcombe tied hi");

    let nc_ties = roc_curve_analysis(&[1.0, 1.0, 1.0, 2.0, 2.0, 2.0], &[1.0, 2.0, 2.0, 2.0, 3.0, 3.0], RocCiMethod::Newcombe, conf_95()).unwrap();
    assert_approx_eq(nc_ties.auc, 0.75, 1e-12, 0.0, "Newcombe heavy ties AUC");
    assert_approx_eq(nc_ties.se, 0.146_892_412_848_250_8, 1e-12, 1e-12, "Newcombe heavy ties SE");
    assert_approx_eq(nc_ties.ci.0, 0.415_687_534_613_062_7, 1e-11, 1e-11, "Newcombe heavy ties lo");
    assert_approx_eq(nc_ties.ci.1, 0.920_966_813_733_780_7, 1e-11, 1e-11, "Newcombe heavy ties hi");

    let c10: Vec<f64> = (1..=10).map(f64::from).collect();
    let nc_single = roc_curve_analysis(&c10, &[9.5], RocCiMethod::Newcombe, conf_95()).unwrap();
    assert_approx_eq(nc_single.se, 0.178_510_584_302_819_34, 1e-12, 1e-12, "Newcombe single-case SE");
    assert_approx_eq(nc_single.ci.0, 0.325_292_682_853_379_7, 1e-11, 1e-11, "Newcombe single-case lo");
    assert_approx_eq(nc_single.ci.1, 0.993_063_822_355_097_4, 1e-11, 1e-11, "Newcombe single-case hi");

    let nc_1_1 = roc_curve_analysis(&[1.0], &[2.0], RocCiMethod::Newcombe, conf_95()).unwrap();
    assert_approx_eq(nc_1_1.ci.0, 0.206_549_314_377_237_4, 1e-11, 1e-11, "Newcombe n0=1,n1=1 sep lo");
    assert_approx_eq(nc_1_1.ci.1, 1.0, 1e-12, 0.0, "Newcombe n0=1,n1=1 sep hi");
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

    struct CoxTieCase {
        name: &'static str,
        method: CoxTieMethod,
        ll_null: f64,
        ll_model: f64,
        beta: [f64; 2],
        se: [f64; 2],
        extra_chi2: Option<(f64, f64, f64)>,
        min_schoenfeld_p: Option<f64>,
    }
    let cox_cases = [
        CoxTieCase {
            name: "Cox Breslow",
            method: CoxTieMethod::Breslow,
            ll_null: -14.999_052_057_417_689,
            ll_model: -13.460_038_715_032_649,
            beta: [-0.214_780_549_246_195_4, 0.114_820_791_877_411_6],
            se: [0.743_819_048_494_277_9, 0.074_251_054_864_112_9],
            extra_chi2: None,
            min_schoenfeld_p: None,
        },
        CoxTieCase {
            name: "Cox Efron",
            method: CoxTieMethod::Efron,
            ll_null: -14.794_257_644_771_676,
            ll_model: -13.165_056_313_512_805,
            beta: [-0.172_781_250_260_603_3, 0.119_425_996_222_400_5],
            se: [0.746_341_656_196_286, 0.075_004_256_292_423_3],
            extra_chi2: None,
            min_schoenfeld_p: Some(0.3),
        },
        CoxTieCase {
            name: "Cox Exact",
            method: CoxTieMethod::Exact,
            ll_null: -13.407_963_283_651_783,
            ll_model: -11.760_219_020_924_108,
            beta: [-0.182_610_805_280_124_4, 0.124_846_432_400_133_9],
            se: [0.793_932_752_616_092_9, 0.079_739_928_081_494_77],
            extra_chi2: Some((3.295_488_525_455_351, 3.035_931_093_670_372_5, 2.735_096_419_031_38)),
            min_schoenfeld_p: Some(0.2),
        },
    ];
    for c in &cox_cases {
        let fit = cox_ph_regression(&subjects, &names, c.method, conf_95()).unwrap();
        assert!(fit.converged, "{}", c.name);
        assert_approx_eq(fit.log_lik_null, c.ll_null, 1e-9, 1e-9, &format!("{} null logLik", c.name));
        assert_approx_eq(fit.log_lik_model, c.ll_model, 1e-9, 1e-9, &format!("{} model logLik", c.name));
        for j in 0..2 {
            assert_approx_eq(fit.covariates[j].beta, c.beta[j], 1e-7, 1e-7, &format!("{} beta[{j}]", c.name));
            assert_approx_eq(fit.covariates[j].se, c.se[j], 1e-7, 1e-7, &format!("{} se[{j}]", c.name));
        }
        assert_approx_eq(fit.concordance.unwrap(), 2.0 / 3.0, 1e-9, 0.0, &format!("{} C-index", c.name));
        if let Some((lr, sc, wd)) = c.extra_chi2 {
            assert_approx_eq(fit.likelihood_ratio_chi2, lr, 1e-7, 1e-7, &format!("{} LR", c.name));
            assert_approx_eq(fit.score_chi2, sc, 1e-6, 1e-6, &format!("{} Score", c.name));
            assert_approx_eq(fit.wald_chi2, wd, 1e-6, 1e-6, &format!("{} Wald", c.name));
        }
        if let Some(min_p) = c.min_schoenfeld_p {
            assert!(fit.global_schoenfeld_p.is_finite() && fit.global_schoenfeld_p > min_p);
        }
    }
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
    // 1. Two-group unpaired t-test sheet + documented IncompatibleTable for curve fitting
    let s_col = col_sheet("col-1", &[("Group A", &[23.1, 25.4, 21.8, 24.0, 26.2, 22.7]), ("Group B", &[18.5, 20.1, 17.9, 21.3, 19.2, 18.8, 20.6])]);
    let res_t = run_kind(&s_col, AnalysisKind::TwoGroupComparison(TwoGroupSpec::default())).unwrap();
    assert_approx_eq(scalar(&res_t, "t"), 5.447_846_144_605_422, 1e-10, 1e-10, "sheet Student t");
    assert_approx_eq(scalar(&res_t, "PValue"), 0.000_201_493_168_147, 1e-10, 1e-10, "sheet Student p");
    assert!(matches!(run_kind(&s_col, AnalysisKind::LinearRegression(LinearRegressionSpec::default())), Err(StatsError::IncompatibleTable { .. })));

    // 2. One-way ANOVA + Dunnett via run_analysis
    let s_ow = col_sheet("ow-1", &[("A", &[6.2, 6.5, 6.8, 7.1, 6.4]), ("B", &[7.9, 8.3, 8.0, 8.6, 8.2]), ("C", &[9.4, 9.8, 9.1, 9.6, 9.5])]);
    let res_ow = run_kind(
        &s_ow,
        AnalysisKind::OneWayAnova(OneWayAnovaSpec {
            method: OneWayMethod::OrdinaryAnova,
            compute_effect_sizes: true,
            multiplicity: mult_spec(MultiplicityMethod::Dunnett { control_column: 0 }, true, None, None),
            ..Default::default()
        }),
    )
    .unwrap();
    assert_eq!(res_ow.pairwise_comparisons.len(), 2);

    // 3. Survival table with NumberAtRisk tab (14 rows: 7 Arm A + 7 Arm B)
    let arm_a = [(2.0, true), (4.0, true), (6.0, true), (6.0, false), (8.0, true), (12.0, true), (15.0, false)];
    let arm_b = [(3.0, true), (7.0, false), (9.0, true), (11.0, true), (14.0, false), (18.0, true), (22.0, false)];
    let s_surv = survival_sheet("surv-1", &[("Arm A", &arm_a), ("Arm B", &arm_b)]);
    let res_surv = run_kind(
        &s_surv,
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
            compute_rmst: false,
            rmst_horizon: None,
        }),
    )
    .unwrap();
    assert!(res_surv.tabs.iter().any(|t| t.kind == ResultTabKind::NumberAtRisk));

    // 4. Column sheet -> ROC curve
    let s_roc =
        col_sheet("roc-1", &[("Control", &[1.2, 1.8, 2.1, 2.5, 2.9, 3.3, 3.6, 4.1]), ("Case", &[2.7, 3.4, 3.9, 4.4, 4.8, 5.2, 5.9, 6.3, 6.8, 7.4])]);
    let res_roc = run_kind(&s_roc, AnalysisKind::RocCurve(RocSpec { ci_method: RocCiMethod::DeLong })).unwrap();
    assert_approx_eq(scalar(&res_roc, "Area under ROC curve (AUC)"), 0.9125, 1e-11, 0.0, "sheet ROC AUC");
}

#[test]
fn oracle_end_to_end_run_analysis_multifactor_mv_and_nested() {
    use crate::common::{contingency_sheet, grouped_sheet_fill, nested_sheet};
    let ctrl_a = [1.2, 1.8, 2.1, 2.5, 2.9, 3.3, 3.6, 4.1];
    let case_a = [2.7, 3.4, 3.9, 4.4, 4.8, 5.2, 5.9, 6.3, 6.8, 7.4];
    let mut mv = MultipleVariablesTable::new(3, 18).unwrap();
    for (i, t) in ["Marker", "Outcome", "Covariate"].iter().enumerate() {
        mv.variables[i].title = (*t).to_owned();
    }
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

    // 5. Three-way GroupedTable + Missing-value RM Two-Way REML fallback + Contingency + GLM + PCA + Nested
    let s_g3 = grouped_sheet_fill("g3-1", 4, 2, 2, |c, r, s| Some(10.0 + c as f64 * 2.0 + r as f64 * 3.0 + s as f64 * 0.2));
    let res_g3 =
        run_kind(&s_g3, AnalysisKind::FactorialAnova(FactorialAnovaSpec { three_way: true, max_interaction_order: 3, ..Default::default() }))
            .unwrap();
    assert!(res_g3.tabs.iter().any(|t| t.title == "Three-way ANOVA"));

    let s_rm =
        grouped_sheet_fill("grm-1", 2, 2, 4, |c, r, s| (s != 3 || r != 1 || c != 1).then_some(5.0 + s as f64 + r as f64 * 2.0 + c as f64 * 3.0));
    let res_rm = run_kind(
        &s_rm,
        AnalysisKind::FactorialAnova(FactorialAnovaSpec {
            repeated_measures: RepeatedMeasuresDesign::BothFactorsMatched,
            fit_reml_on_missing: true,
            ..Default::default()
        }),
    )
    .unwrap();
    assert!(res_rm.scalars.iter().any(|s| s.key == "REML ICC"));

    let s_cont = contingency_sheet("cont-1", &[&[14, 6], &[5, 15]]);
    let res_cont = run_kind(
        &s_cont,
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
    assert_approx_eq(scalar(&res_cont, "Fisher's exact P"), 0.010_386_702_198_9, 1e-10, 1e-10, "sheet Fisher p");

    let res_glm = run_kind(
        &s_mv,
        AnalysisKind::GeneralizedLinearModel(GlmSpec {
            family: GlmFamily::Logistic,
            response_column: 1,
            predictor_columns: vec![0, 2],
            compute_vif: true,
            ..Default::default()
        }),
    )
    .unwrap();
    assert!(res_glm.scalars.iter().any(|s| s.key == "McFadden R squared"));

    let res_pca = run_kind(
        &s_mv,
        AnalysisKind::Multivariate(MultivariateSpec::Pca {
            standardize: true,
            parallel_analysis_seed: Some(9),
            pcr_outcome_column: None,
            retention_rule: Default::default(),
            emit_extra_matrices: false,
        }),
    )
    .unwrap();
    assert!(res_pca.tabs.iter().any(|t| !t.rows.is_empty()));

    let s_nt = nested_sheet(
        "nt-1",
        &[
            ("G0", &[&[10.0, 10.1, 10.2], &[10.5, 10.6, 10.7], &[11.0, 11.1, 11.2]]),
            ("G1", &[&[20.0, 20.1, 20.2], &[20.5, 20.6, 20.7], &[21.0, 21.1, 21.2]]),
        ],
    );
    let res_nt = run_kind(&s_nt, AnalysisKind::NestedComparison(NestedAnalysisSpec { two_group_t_test: true, ..Default::default() })).unwrap();
    assert!(res_nt.scalars.iter().any(|s| s.key == "Nested t"));
}

#[test]
fn issue_78_one_way_control_vs_all_bonferroni_sidak_holm_sidak_and_unadjusted_oracles() {
    // Textbook D1 oracles for many-to-one control-versus-all families (m = k - 1):
    // - Bonferroni: min(1, m*p), CI alpha/m (Dunn 1961, JASA 56:52-64)
    // - Šidák: 1-(1-p)^m, CI 1-(1-alpha)^(1/m) (Šidák 1967, JASA 62:626-633)
    // - Holm–Šidák step-down (Holm 1979; Holland & Copenhaver 1987)
    // - Unadjusted Fisher LSD (Fisher 1935)
    let groups_raw: &[(&str, &[f64])] = &[
        ("TrtA", &[14.2, 15.1, 13.8, 14.9, 15.5]),
        ("Ctrl", &[10.1, 10.8, 9.7, 10.4, 11.0]),
        ("TrtB", &[11.9, 12.6, 11.4, 12.2, 12.9]),
        ("TrtC", &[10.6, 11.1, 10.2, 10.9, 11.3]),
    ];
    let sheet = col_sheet("col-78", groups_raw);
    let df = 16.0_f64;
    let ctrl = 1_usize;
    let treats = [0_usize, 2, 3];
    let m = 3.0_f64;
    let means: Vec<f64> = groups_raw.iter().map(|(_, v)| v.iter().sum::<f64>() / 5.0).collect();
    let ss_within: f64 = groups_raw.iter().enumerate().map(|(i, (_, v))| v.iter().map(|&x| (x - means[i]).powi(2)).sum::<f64>()).sum();
    let se = ((ss_within / df) * (2.0 / 5.0)).sqrt();
    let raw_p: Vec<f64> = treats.iter().map(|&t| student_t_two_sided_p((means[t] - means[ctrl]) / se, df).unwrap()).collect();

    let mut ord: Vec<usize> = (0..3).collect();
    ord.sort_by(|&a, &b| raw_p[a].total_cmp(&raw_p[b]));
    let mut want_hs = [0.0_f64; 3];
    let mut run_max = 0.0_f64;
    for (rank, &idx) in ord.iter().enumerate() {
        run_max = run_max.max(1.0 - (1.0 - raw_p[idx]).powf((3 - rank) as f64)).min(1.0);
        want_hs[idx] = run_max;
    }

    let family_cases: &[(MultiplicityMethod, &str, Vec<f64>, Option<f64>)] = &[
        (MultiplicityMethod::Bonferroni, "Bonferroni", raw_p.iter().map(|&p| (m * p).min(1.0)).collect(), Some(0.05 / m)),
        (MultiplicityMethod::Sidak, "Sidak", raw_p.iter().map(|&p| 1.0 - (1.0 - p).powf(m)).collect(), Some(1.0 - (1.0 - 0.05_f64).powf(1.0 / m))),
        (MultiplicityMethod::HolmSidak, "Holm-Sidak", want_hs.to_vec(), None),
        (MultiplicityMethod::FisherLsd, "Fisher LSD", raw_p.clone(), Some(0.05)),
    ];
    for (method, label, exp_p, ci_alpha) in family_cases {
        let res = run_ow(&sheet, OneWayMethod::OrdinaryAnova, mult_spec(*method, ci_alpha.is_some(), Some(ctrl), None), vec![]).unwrap();
        assert_eq!(res.pairwise_comparisons.len(), 3, "{label}");
        let mc = ci_alpha.map(|_| tab_by_id(&res, "multiple-comparisons"));
        let t_crit = ci_alpha.map(|a| student_t_two_sided_isf(a, df).unwrap());
        for (idx, &tr) in treats.iter().enumerate() {
            let rec = &res.pairwise_comparisons[idx];
            assert_eq!(rec.group_a, tr);
            assert_eq!(rec.group_b, ctrl);
            assert_approx_eq(rec.raw_p_or_q, exp_p[idx], 1e-12, 1e-12, &format!("{label} vs-ctrl p"));
            if let (Some(tab), Some(tc)) = (mc, t_crit) {
                let diff = means[tr] - means[ctrl];
                assert_ci_cell_approx(&tab.rows[idx][6], diff - tc * se, diff + tc * se, 1e-10, label);
            }
        }
    }

    // 5. Subset selection preserves sheet data-set index; excluded control & incompatible methods error.
    let res_sub =
        run_ow(&sheet, OneWayMethod::OrdinaryAnova, mult_spec(MultiplicityMethod::Bonferroni, false, Some(1), None), vec![3, 1, 0]).unwrap();
    assert_eq!(res_sub.pairwise_comparisons.len(), 2);
    assert!(res_sub.pairwise_comparisons.iter().all(|p| p.group_b == 1));
    assert!(run_ow(&sheet, OneWayMethod::OrdinaryAnova, mult_spec(MultiplicityMethod::Bonferroni, false, Some(2), None), vec![3, 1, 0]).is_err());
    for bad in [MultiplicityMethod::TukeyHsd, MultiplicityMethod::GamesHowell, MultiplicityMethod::LinearTrend, MultiplicityMethod::None] {
        assert!(matches!(
            run_ow(&sheet, OneWayMethod::OrdinaryAnova, mult_spec(bad, false, Some(1), None), vec![]),
            Err(StatsError::IncompatibleAnalysisSpec { .. })
        ));
    }

    // 6. RM one-way (sphericity-assumed, GG paired contrasts, and REML) honors control_column (m = 3).
    // Cross-validated against R 4.5.2 `aov(y ~ g + Error(s/g))` & `t.test` with step-down Holm-Šídák.
    let rm_hs_sph = [2.386_641_159_927e-15, 4.966_206_732_296e-11, 1.582_348_967_340e-4];
    let rm_hs_gg = [2.239_935_407_743e-6, 1.711_154_229_734e-6, 1.016_662_617_289e-3];
    for (gg, reml, exp, rel) in [(false, false, &rm_hs_sph, 1e-8), (true, false, &rm_hs_gg, 1e-8), (false, true, &rm_hs_sph, 1e-6)] {
        let kind = AnalysisKind::OneWayAnova(OneWayAnovaSpec {
            method: OneWayMethod::RepeatedMeasures { geisser_greenhouse: gg },
            mixed_effects_reml: reml,
            compute_effect_sizes: false,
            multiplicity: mult_spec(MultiplicityMethod::HolmSidak, false, Some(ctrl), None),
            ..Default::default()
        });
        let res_rm = run_kind(&sheet, kind).unwrap();
        assert_eq!(res_rm.pairwise_comparisons.len(), 3, "RM (gg={gg}, reml={reml})");
        for (idx, p) in res_rm.pairwise_comparisons.iter().enumerate() {
            assert_eq!(p.group_b, ctrl);
            assert_approx_eq(p.raw_p_or_q, exp[idx], 1e-16, rel, &format!("RM (gg={gg}, reml={reml})[{idx}]"));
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
    let sheet = col_sheet("np-78", kw_groups);
    let flat: Vec<f64> = kw_groups.iter().flat_map(|(_, v)| v.iter().copied()).collect();
    let ranks = curvebook_math::average_ranks(&flat);
    let tie_factor = 20.0_f64 * 21.0 / 12.0 - 18.0 / (12.0 * 19.0);
    let se_kw = (tie_factor * 0.4).sqrt();
    let mean_ranks: Vec<f64> = (0..4).map(|g| ranks[g * 5..(g + 1) * 5].iter().sum::<f64>() / 5.0).collect();

    for (mult, scale, label) in
        [(MultiplicityMethod::DunnRankSum, 3.0_f64, "KW Dunn Bonferroni"), (MultiplicityMethod::FisherLsd, 1.0, "KW Dunn unadj")]
    {
        let res = run_ow(&sheet, OneWayMethod::KruskalWallis, mult_spec(mult, false, Some(2), None), vec![]).unwrap();
        assert_eq!(res.pairwise_comparisons.len(), 3);
        for (idx, &tr) in [0_usize, 1, 3].iter().enumerate() {
            let z = (mean_ranks[tr] - mean_ranks[2]).abs() / se_kw;
            assert_eq!(res.pairwise_comparisons[idx].group_a, tr);
            assert_eq!(res.pairwise_comparisons[idx].group_b, 2);
            assert_approx_eq(res.pairwise_comparisons[idx].raw_p_or_q, (scale * norm_two_sided_p(z)).min(1.0), 1e-12, 1e-12, label);
        }
    }

    // Friedman + Dunn (1964) vs control col 0 (no within-row ties across 5 blocks x 4 cols => SE = sqrt(2/3)).
    let res_fr = run_ow(&sheet, OneWayMethod::Friedman, mult_spec(MultiplicityMethod::DunnRankSum, false, Some(0), None), vec![]).unwrap();
    assert_eq!(res_fr.pairwise_comparisons.len(), 3);
    let se_fr = (4.0_f64 * 5.0 / (6.0 * 5.0)).sqrt();
    for (idx, (&tr, &d)) in [1_usize, 2, 3].iter().zip([1.0_f64 - 2.0, 3.0 - 2.0, 4.0 - 2.0].iter()).enumerate() {
        assert_eq!(res_fr.pairwise_comparisons[idx].group_a, tr);
        assert_eq!(res_fr.pairwise_comparisons[idx].group_b, 0);
        assert_approx_eq(
            res_fr.pairwise_comparisons[idx].raw_p_or_q,
            (3.0 * norm_two_sided_p(d.abs() / se_fr)).min(1.0),
            1e-12,
            1e-12,
            "Friedman Dunn",
        );
    }

    // Heteroscedastic Brown–Forsythe / Welch + Dunnett T3 (Dunnett 1980, m = 3) & Tamhane T2 (Tamhane 1979, m = 3)
    let w_groups: &[(&str, &[f64])] = &[
        ("Ctrl", &[10.0, 10.5, 9.8, 10.2, 10.0]),
        ("Trt1", &[12.0, 14.5, 11.2, 13.8, 15.0]),
        ("Trt2", &[16.0, 19.5, 14.0, 18.2, 17.3]),
        ("Trt3", &[10.4, 11.1, 10.2, 10.9, 10.6]),
    ];
    let w_sheet = col_sheet("w-78", w_groups);
    let res_t3 =
        run_ow(&w_sheet, OneWayMethod::BrownForsytheAndWelch, mult_spec(MultiplicityMethod::DunnettT3, true, Some(0), None), vec![]).unwrap();
    let res_t2 =
        run_ow(&w_sheet, OneWayMethod::BrownForsytheAndWelch, mult_spec(MultiplicityMethod::TamhaneT2, true, Some(0), None), vec![]).unwrap();
    assert_eq!(res_t3.pairwise_comparisons.len(), 3);
    assert_eq!(res_t2.pairwise_comparisons.len(), 3);
    let m0 = w_groups[0].1.iter().sum::<f64>() / 5.0;
    let v0 = w_groups[0].1.iter().map(|&x| (x - m0).powi(2)).sum::<f64>() / 4.0;
    for (idx, tr) in (1..4).enumerate() {
        let mt = w_groups[tr].1.iter().sum::<f64>() / 5.0;
        let vt = w_groups[tr].1.iter().map(|&x| (x - mt).powi(2)).sum::<f64>() / 4.0;
        let se = (vt / 5.0 + v0 / 5.0).sqrt();
        let df_w = (vt / 5.0 + v0 / 5.0).powi(2) / ((vt / 5.0).powi(2) / 4.0 + (v0 / 5.0).powi(2) / 4.0);
        let want_t3 = max_studentized_range_sf(std::f64::consts::SQRT_2 * ((mt - m0) / se).abs(), 3, 2, df_w).unwrap();
        let want_t2 = 1.0 - (1.0 - student_t_two_sided_p((mt - m0) / se, df_w).unwrap()).powi(3);
        assert_approx_eq(res_t3.pairwise_comparisons[idx].raw_p_or_q, want_t3, 1e-10, 1e-10, "Dunnett T3 vs-ctrl SMM m=3");
        assert_approx_eq(res_t2.pairwise_comparisons[idx].raw_p_or_q, want_t2, 1e-12, 1e-12, "Tamhane T2 vs-ctrl Sidak m=3");
    }
}

#[test]
fn issue_78_two_way_control_vs_all_dunnett_and_multiplicity_oracles() {
    // Textbook D1 oracles for two-way factorial control-versus-all comparisons:
    // - Per-slice Dunnett (1955, JASA 50:1096-1121); pooled Šidák (1967) / Bonferroni (Dunn 1961) / Holm–Šidák (Holm 1979)
    // - Marginal means (Standard) targeting control_factor; sheet-index remapping with leading blank row & skipped col 0.
    let cells: [[[f64; 3]; 4]; 2] = [
        [[10.0, 10.6, 9.4], [12.1, 12.8, 11.7], [15.4, 16.0, 14.8], [11.0, 11.4, 10.6]],
        [[20.0, 20.5, 19.5], [20.8, 21.3, 20.3], [26.2, 27.0, 25.4], [23.1, 23.8, 22.4]],
    ];
    let sheet = grouped_sheet(
        "grp-78",
        SubcolumnMode::RawReplicates(3),
        &["Blank", "T1", "T2"],
        &[
            ("Skipped", &[&[], &[], &[]]),
            ("Vehicle", &[&[], &cells[0][0], &cells[1][0]]),
            ("Dose1", &[&[], &cells[0][1], &cells[1][1]]),
            ("Dose2", &[&[], &cells[0][2], &cells[1][2]]),
            ("Dose3", &[&[], &cells[0][3], &cells[1][3]]),
        ],
    );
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
    let ms_resid = ss_resid / 16.0;
    let se_cell = (ms_resid * (2.0 / 3.0)).sqrt();
    let sel = vec![1, 2, 3, 4];
    let loadings = [std::f64::consts::FRAC_1_SQRT_2; 3];

    // 1. Per-slice Dunnett (1955) vs sheet col 1 ("Vehicle").
    let res_dun = run_fac_sel(
        &sheet,
        mult_spec(MultiplicityMethod::Dunnett { control_column: 1 }, true, None, None),
        Some(1),
        FactorialComparisonFamilyMode::PerSliceFamilies,
        RepeatedMeasuresDesign::None,
        sel.clone(),
    )
    .unwrap();
    assert_eq!(res_dun.pairwise_comparisons.len(), 6);
    let d_crit = dunnett_two_sided_crit_loadings(0.05, df_resid, &loadings).unwrap();
    let tab_dun = tab_by_id(&res_dun, "multiple-comparisons-per-slice-factor-2");
    for (row_i, (r, tr)) in (0..2).flat_map(|r| (1..4).map(move |tr| (r, tr))).enumerate() {
        let diff = cell_means[r][tr] - cell_means[r][0];
        let want_p = dunnett_two_sided_p_loadings((diff / se_cell).abs(), df_resid, &loadings).unwrap();
        assert_approx_eq(res_dun.pairwise_comparisons[row_i].raw_p_or_q, want_p, 1e-10, 1e-10, "2-way per-slice Dunnett p");
        assert_ci_cell_approx(&tab_dun.rows[row_i][6], diff - d_crit * se_cell, diff + d_crit * se_cell, 1e-9, "2-way Dunnett");
    }

    // 2. Single-family Šidák (1967) m = 6 & 3. Row-factor Fisher LSD & 4. Marginal Dunnett & 5. RM ColumnFactorMatched Dunnett.
    let res_single = run_fac_sel(
        &sheet,
        mult_spec(MultiplicityMethod::Sidak, false, Some(1), None),
        Some(1),
        FactorialComparisonFamilyMode::TwoFactorFamilies,
        RepeatedMeasuresDesign::None,
        sel.clone(),
    )
    .unwrap();
    assert_eq!(res_single.pairwise_comparisons.len(), 6);
    for (row_i, (r, tr)) in (0..2).flat_map(|r| (1..4).map(move |tr| (r, tr))).enumerate() {
        let rp = student_t_two_sided_p((cell_means[r][tr] - cell_means[r][0]) / se_cell, df_resid).unwrap();
        assert_approx_eq(res_single.pairwise_comparisons[row_i].raw_p_or_q, 1.0 - (1.0 - rp).powi(6), 1e-12, 1e-12, "2-way single-family Sidak m=6");
    }

    let res_row_lsd = run_fac_sel(
        &sheet,
        mult_spec(MultiplicityMethod::FisherLsd, false, Some(1), None),
        Some(0),
        FactorialComparisonFamilyMode::PerSliceFamilies,
        RepeatedMeasuresDesign::None,
        sel.clone(),
    )
    .unwrap();
    assert_eq!(res_row_lsd.pairwise_comparisons.len(), 4);
    for c in 0..4 {
        let want_p = student_t_two_sided_p((cell_means[1][c] - cell_means[0][c]) / se_cell, df_resid).unwrap();
        assert_approx_eq(res_row_lsd.pairwise_comparisons[c].raw_p_or_q, want_p, 1e-12, 1e-12, "2-way row-factor Fisher LSD");
    }

    let res_marg = run_fac_sel(
        &sheet,
        mult_spec(MultiplicityMethod::Dunnett { control_column: 1 }, false, None, None),
        Some(1),
        FactorialComparisonFamilyMode::Standard,
        RepeatedMeasuresDesign::None,
        sel.clone(),
    )
    .unwrap();
    assert!(
        res_marg.tabs.iter().any(|t| t.id == "multiple-comparisons-factor-b")
            && !res_marg.tabs.iter().any(|t| t.id == "multiple-comparisons-factor-a")
    );
    let se_marg = (ms_resid * (2.0 / 6.0)).sqrt();
    for tr in 1..4 {
        let diff = 0.5 * (cell_means[0][tr] + cell_means[1][tr]) - 0.5 * (cell_means[0][0] + cell_means[1][0]);
        let want_p = dunnett_two_sided_p_loadings((diff / se_marg).abs(), df_resid, &loadings).unwrap();
        assert_approx_eq(res_marg.pairwise_comparisons[tr - 1].raw_p_or_q, want_p, 1e-10, 1e-10, "2-way marginal Dunnett p");
    }

    // Exact R 4.5.2 `aov(y ~ row*col + Error(subj/col))`: Col x Subject(Row) MS_e = 1/60, df = 12, se = sqrt(2*MS_e/3)
    let res_rm = run_fac_sel(
        &sheet,
        mult_spec(MultiplicityMethod::Dunnett { control_column: 1 }, true, None, None),
        Some(1),
        FactorialComparisonFamilyMode::PerSliceFamilies,
        RepeatedMeasuresDesign::ColumnFactorMatched,
        sel.clone(),
    )
    .unwrap();
    assert_eq!(res_rm.pairwise_comparisons.len(), 6);
    for (row_i, (r, tr)) in (0..2).flat_map(|r| (1..4).map(move |tr| (r, tr))).enumerate() {
        let want_p =
            dunnett_two_sided_p_loadings(((cell_means[r][tr] - cell_means[r][0]) / 0.105_409_255_338_946_3_f64).abs(), 12.0, &loadings).unwrap();
        assert_approx_eq(res_rm.pairwise_comparisons[row_i].raw_p_or_q, want_p, 1e-13, 1e-9, "2-way RM per-slice Dunnett p");
    }

    // 6. Guard checks: invalid family modes, OOB control_factor, and skipped control column error.
    for bad_mode in [
        FactorialComparisonFamilyMode::CellsDifferingByOneFactor,
        FactorialComparisonFamilyMode::SingleGrandFamily,
        FactorialComparisonFamilyMode::PreselectedPairs,
    ] {
        assert!(matches!(
            run_fac_sel(
                &sheet,
                mult_spec(MultiplicityMethod::Sidak, false, Some(1), None),
                Some(1),
                bad_mode,
                RepeatedMeasuresDesign::None,
                sel.clone()
            ),
            Err(StatsError::IncompatibleAnalysisSpec { .. })
        ));
    }
    assert!(matches!(
        run_fac_sel(
            &sheet,
            mult_spec(MultiplicityMethod::Sidak, false, Some(0), None),
            Some(1),
            FactorialComparisonFamilyMode::PerSliceFamilies,
            RepeatedMeasuresDesign::None,
            sel.clone()
        ),
        Err(StatsError::InvalidParameter { name: "control_column", .. })
    ));
    assert!(matches!(
        run_fac_sel(
            &sheet,
            mult_spec(MultiplicityMethod::Sidak, false, Some(1), None),
            Some(2),
            FactorialComparisonFamilyMode::PerSliceFamilies,
            RepeatedMeasuresDesign::None,
            sel
        ),
        Err(StatsError::InvalidParameter { name: "control_factor", .. })
    ));
}

#[test]
fn issue_76_one_way_selected_pairs_d1_oracles_and_guards() {
    // D1 textbook references: Hsu (1996); Dunn (1961, JASA 56:52-64; 1964, Technometrics 6:241-252);
    // Sidak (1967, JASA 62:626-633); Holm (1979) & Holland & Copenhaver (1987); Fisher (1935);
    // Tamhane (1979, JASA 74:471-480); Dunnett (1980, JASA 75:796-800); Zar (2010), ch. 12.
    let sheet = col_sheet(
        "col-76",
        &[
            ("Decoy", &[999.0, 998.0, 997.0, 996.0]),
            ("G1", &[10.0, 11.0, 9.5, 10.5]),
            ("G2", &[14.0, 13.5, 14.5, 14.0]),
            ("G3", &[12.0, 12.2, 11.8, 12.0]),
            ("G4", &[18.0, 19.0, 17.5, 18.5]),
        ],
    );
    let chosen = vec![(1_usize, 2_usize), (2, 4), (1, 4)];
    let means = [10.25_f64, 14.0, 12.0, 18.25];
    let sds = [0.6454972243679028_f64, 0.408248290463863, 0.16329931618554522, 0.6454972243679028];
    let se_pooled = ((sds.iter().map(|s| 3.0 * s * s).sum::<f64>() / 12.0) * 0.5).sqrt();
    let df_within = 12.0_f64;
    let m = 3.0_f64;
    let raw_diffs = [means[0] - means[1], means[1] - means[3], means[0] - means[3]];
    let raw_p: Vec<f64> = raw_diffs.iter().map(|&d| student_t_two_sided_p(d / se_pooled, df_within).unwrap()).collect();

    let mut order: Vec<usize> = (0..3).collect();
    order.sort_by(|&a, &b| raw_p[a].total_cmp(&raw_p[b]));
    let mut running = 0.0_f64;
    let mut want_hs = [0.0_f64; 3];
    for (rank, &idx) in order.iter().enumerate() {
        running = running.max(1.0 - (1.0 - raw_p[idx]).powf((3 - rank) as f64)).min(1.0);
        want_hs[idx] = running;
    }

    let cases: &[(MultiplicityMethod, &str, Vec<f64>, Option<f64>)] = &[
        (MultiplicityMethod::Bonferroni, "Bonferroni m=3", raw_p.iter().map(|&p| (m * p).min(1.0)).collect(), Some(0.05 / m)),
        (
            MultiplicityMethod::Sidak,
            "Sidak m=3",
            raw_p.iter().map(|&p| 1.0 - (1.0 - p).powf(m)).collect(),
            Some(1.0 - (1.0 - 0.05_f64).powf(1.0 / m)),
        ),
        (MultiplicityMethod::HolmSidak, "Holm-Sidak m=3", want_hs.to_vec(), None),
        (MultiplicityMethod::FisherLsd, "Fisher LSD", raw_p.clone(), Some(0.05)),
    ];
    for (method, label, exp_p, ci_alpha) in cases {
        let res = run_ow(&sheet, OneWayMethod::OrdinaryAnova, mult_spec(*method, ci_alpha.is_some(), None, Some(chosen.clone())), vec![1, 2, 3, 4])
            .unwrap();
        assert_eq!(res.pairwise_comparisons.len(), 3, "{label}");
        let tab = ci_alpha.map(|_| tab_by_id(&res, "multiple-comparisons"));
        let tc = ci_alpha.map(|a| student_t_two_sided_isf(a, df_within).unwrap());
        for (idx, &(ga, gb)) in chosen.iter().enumerate() {
            let rec = &res.pairwise_comparisons[idx];
            assert_eq!(rec.group_a, ga);
            assert_eq!(rec.group_b, gb);
            assert_approx_eq(rec.raw_p_or_q, exp_p[idx], 1e-12, 1e-12, label);
            if let (Some(t), Some(c)) = (tab, tc) {
                assert_ci_cell_approx(&t.rows[idx][6], raw_diffs[idx] - c * se_pooled, raw_diffs[idx] + c * se_pooled, 1e-10, label);
            }
        }
    }
}

#[test]
fn issue_76_one_way_selected_pairs_rm_nonparam_welch_and_guards() {
    // RM (sphericity-assumed, GG paired contrasts df = n - 1, REML), Kruskal-Wallis Dunn (Dunn 1964),
    // Friedman Dunn (Zar 2010), Welch Tamhane T2 (1979) / Dunnett T3 (1980), and validation guards.
    let sheet = col_sheet(
        "col-76-b",
        &[
            ("Decoy", &[999.0, 998.0, 997.0, 996.0]),
            ("G1", &[10.0, 11.0, 9.5, 10.5]),
            ("G2", &[14.0, 13.5, 14.5, 14.0]),
            ("G3", &[12.0, 12.2, 11.8, 12.0]),
            ("G4", &[18.0, 19.0, 17.5, 18.5]),
        ],
    );
    let means = [10.25_f64, 14.0, 12.0, 18.25];
    let sds = [0.6454972243679028_f64, 0.408248290463863, 0.16329931618554522, 0.6454972243679028];
    let sel = vec![1, 2, 3, 4];
    let pairs2 = vec![(1_usize, 2_usize), (3, 4)];

    // 4. RM one-way (sphericity-assumed, GG paired contrasts, and REML) with m = 2 chosen pairs.
    for (gg, reml) in [(false, false), (true, false), (false, true)] {
        let kind = AnalysisKind::OneWayAnova(OneWayAnovaSpec {
            method: OneWayMethod::RepeatedMeasures { geisser_greenhouse: gg },
            mixed_effects_reml: reml,
            compute_effect_sizes: false,
            multiplicity: mult_spec(MultiplicityMethod::Sidak, true, None, Some(pairs2.clone())),
            ..Default::default()
        });
        let res_rm = run_kind_sel(&sheet, kind, sel.clone()).unwrap();
        assert_eq!(res_rm.pairwise_comparisons.len(), 2, "RM gg={gg} reml={reml}");
        assert_eq!(res_rm.pairwise_comparisons[0].group_a, 1);
        assert_eq!(res_rm.pairwise_comparisons[0].group_b, 2);
        assert_eq!(res_rm.pairwise_comparisons[1].group_a, 3);
        assert_eq!(res_rm.pairwise_comparisons[1].group_b, 4);
        if gg && !reml {
            let diffs = [-4.0_f64, -2.5, -5.0, -3.5];
            let md = diffs.iter().sum::<f64>() / 4.0;
            let se = (diffs.iter().map(|x| (x - md).powi(2)).sum::<f64>() / 3.0).sqrt() / 2.0;
            let want = 1.0 - (1.0 - student_t_two_sided_p(md / se, 3.0).unwrap()).powi(2);
            assert_approx_eq(res_rm.pairwise_comparisons[0].raw_p_or_q, want, 1e-11, 1e-11, "RM GG Sidak m=2");
        } else {
            // Balanced complete 4x4 block: sphericity-assumed RM & REML use R `aov` MS_e = 0.248333333333, df = 9.
            assert_approx_eq(res_rm.pairwise_comparisons[0].raw_p_or_q, 4.253_165_082_569e-6, 1e-12, 1e-6, "RM spher/REML Sidak2(0,1)");
            assert_approx_eq(res_rm.pairwise_comparisons[1].raw_p_or_q, 5.222_520_191_426e-8, 1e-14, 1e-6, "RM spher/REML Sidak2(2,3)");
        }
    }

    // 5. Kruskal-Wallis Dunn (m = 2 Bonferroni & unadjusted FisherLsd) and Friedman Dunn (m = 2).
    let res_kw =
        run_ow(&sheet, OneWayMethod::KruskalWallis, mult_spec(MultiplicityMethod::DunnRankSum, false, None, Some(pairs2.clone())), sel.clone())
            .unwrap();
    let res_kw_raw =
        run_ow(&sheet, OneWayMethod::KruskalWallis, mult_spec(MultiplicityMethod::FisherLsd, false, None, Some(pairs2.clone())), sel.clone())
            .unwrap();
    assert_eq!(res_kw.pairwise_comparisons.len(), 2);
    assert_eq!(res_kw_raw.pairwise_comparisons.len(), 2);
    for idx in 0..2 {
        assert_approx_eq(
            res_kw.pairwise_comparisons[idx].raw_p_or_q,
            (2.0 * res_kw_raw.pairwise_comparisons[idx].raw_p_or_q).min(1.0),
            1e-12,
            1e-12,
            "KW Dunn m=2",
        );
    }

    let res_fried =
        run_ow(&sheet, OneWayMethod::Friedman, mult_spec(MultiplicityMethod::DunnRankSum, false, None, Some(pairs2.clone())), sel.clone()).unwrap();
    assert_eq!(res_fried.pairwise_comparisons.len(), 2);
    // Zar (2010) Friedman Dunn SE = sqrt(4*5/(6*4)), m=2 Bonf p = 5.691947383262e-2.
    for idx in 0..2 {
        assert_approx_eq(res_fried.pairwise_comparisons[idx].raw_p_or_q, 5.691_947_383_262e-2, 1e-11, 1e-11, "Friedman Dunn m=2");
    }

    // 6. Brown-Forsythe / Welch with Tamhane T2 and Dunnett T3 over m = 2 pairs.
    let res_t2 =
        run_ow(&sheet, OneWayMethod::BrownForsytheAndWelch, mult_spec(MultiplicityMethod::TamhaneT2, true, None, Some(pairs2.clone())), sel.clone())
            .unwrap();
    let res_t3 =
        run_ow(&sheet, OneWayMethod::BrownForsytheAndWelch, mult_spec(MultiplicityMethod::DunnettT3, true, None, Some(pairs2)), sel.clone()).unwrap();
    assert_eq!(res_t2.pairwise_comparisons.len(), 2);
    assert_eq!(res_t3.pairwise_comparisons.len(), 2);
    let v0 = sds[0] * sds[0] / 4.0;
    let v1 = sds[1] * sds[1] / 4.0;
    let df_w = (v0 + v1).powi(2) / (v0 * v0 / 3.0 + v1 * v1 / 3.0);
    let rp_w = student_t_two_sided_p((means[0] - means[1]) / (v0 + v1).sqrt(), df_w).unwrap();
    assert_approx_eq(res_t2.pairwise_comparisons[0].raw_p_or_q, 1.0 - (1.0 - rp_w).powi(2), 1e-12, 1e-12, "Welch Tamhane T2 m=2");
    // R 4.5.2 exact SMM M=2 integral (`nu = 5.068965517241, |t| = 9.819805060620`) -> P = 3.277069442151e-4.
    assert_approx_eq(res_t3.pairwise_comparisons[0].raw_p_or_q, 3.277_069_442_151e-4, 1e-9, 1e-6, "Welch Dunnett T3 m=2 (G1,G2)");

    // 7. Validation guards: empty, self-pair, duplicate, OOB/excluded, mutual exclusivity, incompatible methods.
    assert!(matches!(
        run_ow(&sheet, OneWayMethod::OrdinaryAnova, mult_spec(MultiplicityMethod::Bonferroni, false, None, Some(vec![])), sel.clone()),
        Err(StatsError::EmptyInput)
    ));
    for bad_pairs in [vec![(1, 1)], vec![(1, 2), (2, 1)], vec![(0, 1)], vec![(1, 9)]] {
        assert!(matches!(
            run_ow(&sheet, OneWayMethod::OrdinaryAnova, mult_spec(MultiplicityMethod::Sidak, false, None, Some(bad_pairs)), sel.clone()),
            Err(StatsError::InvalidParameter { name: "selected_pairs", .. })
        ));
    }
    assert!(matches!(
        run_ow(&sheet, OneWayMethod::OrdinaryAnova, mult_spec(MultiplicityMethod::Bonferroni, false, Some(1), Some(vec![(1, 2)])), sel.clone()),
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
        assert!(matches!(
            run_ow(&sheet, OneWayMethod::OrdinaryAnova, mult_spec(bad_method, false, None, Some(vec![(1, 2)])), sel.clone()),
            Err(StatsError::IncompatibleAnalysisSpec { .. })
        ));
    }
}

#[test]
fn issue_76_two_way_selected_pairs_d1_oracles_and_guards() {
    let sheet = grouped_sheet(
        "grp-76",
        SubcolumnMode::RawReplicates(3),
        &["R0", "R1"],
        &[
            ("Skip", &[&[900.0, 901.0, 902.0], &[910.0, 911.0, 912.0]]),
            ("C0", &[&[10.0, 11.0, 9.0], &[12.0, 13.0, 11.0]]),
            ("C1", &[&[14.0, 15.0, 13.0], &[18.0, 19.0, 17.0]]),
            ("C2", &[&[16.0, 17.0, 15.0], &[20.0, 21.0, 19.0]]),
            ("C3", &[&[22.0, 23.0, 21.0], &[28.0, 29.0, 27.0]]),
        ],
    );
    let df_resid = 16.0_f64;
    let sel = vec![1, 2, 3, 4];
    let cell_means = [[10.0, 14.0, 16.0, 22.0], [12.0, 18.0, 20.0, 28.0]];
    let pairs = vec![(1, 2), (3, 4)];

    // 1. Standard marginal means on column factor (factor 1): m = 2.
    let res_marg = run_fac_sel(
        &sheet,
        mult_spec(MultiplicityMethod::Sidak, true, None, Some(pairs.clone())),
        Some(1),
        FactorialComparisonFamilyMode::Standard,
        RepeatedMeasuresDesign::None,
        sel.clone(),
    )
    .unwrap();
    assert!(
        res_marg.tabs.iter().any(|t| t.id == "multiple-comparisons-factor-b")
            && !res_marg.tabs.iter().any(|t| t.id == "multiple-comparisons-factor-a")
    );
    let se_marg = (2.0_f64 / 6.0).sqrt();
    for (idx, diff) in [
        0.5 * (cell_means[0][0] + cell_means[1][0]) - 0.5 * (cell_means[0][1] + cell_means[1][1]),
        0.5 * (cell_means[0][2] + cell_means[1][2]) - 0.5 * (cell_means[0][3] + cell_means[1][3]),
    ]
    .into_iter()
    .enumerate()
    {
        let rp = student_t_two_sided_p(diff / se_marg, df_resid).unwrap();
        assert_approx_eq(res_marg.pairwise_comparisons[idx].raw_p_or_q, 1.0 - (1.0 - rp).powi(2), 1e-11, 1e-11, "2-way marginal Sidak m=2");
    }

    // 2. PerSliceFamilies (m = 2) vs TwoFactorFamilies (m = 4).
    let res_slice = run_fac_sel(
        &sheet,
        mult_spec(MultiplicityMethod::Bonferroni, false, None, Some(pairs.clone())),
        Some(1),
        FactorialComparisonFamilyMode::PerSliceFamilies,
        RepeatedMeasuresDesign::None,
        sel.clone(),
    )
    .unwrap();
    let res_single = run_fac_sel(
        &sheet,
        mult_spec(MultiplicityMethod::Bonferroni, false, None, Some(pairs)),
        Some(1),
        FactorialComparisonFamilyMode::TwoFactorFamilies,
        RepeatedMeasuresDesign::None,
        sel.clone(),
    )
    .unwrap();
    assert_eq!(res_slice.pairwise_comparisons.len(), 4);
    assert_eq!(res_single.pairwise_comparisons.len(), 4);
    let se_cell = (2.0_f64 / 3.0).sqrt();
    for (idx, diff) in [
        cell_means[0][0] - cell_means[0][1],
        cell_means[0][2] - cell_means[0][3],
        cell_means[1][0] - cell_means[1][1],
        cell_means[1][2] - cell_means[1][3],
    ]
    .into_iter()
    .enumerate()
    {
        let rp = student_t_two_sided_p(diff / se_cell, df_resid).unwrap();
        assert_approx_eq(res_slice.pairwise_comparisons[idx].raw_p_or_q, (2.0 * rp).min(1.0), 1e-11, 1e-11, "PerSlice m=2");
        assert_approx_eq(res_single.pairwise_comparisons[idx].raw_p_or_q, (4.0 * rp).min(1.0), 1e-11, 1e-11, "TwoFactor single family m=4");
    }

    // 3. Row-factor selected pairs (control_factor = Some(0), pair (0, 1)).
    let res_row = run_fac_sel(
        &sheet,
        mult_spec(MultiplicityMethod::Sidak, false, None, Some(vec![(0, 1)])),
        Some(0),
        FactorialComparisonFamilyMode::Standard,
        RepeatedMeasuresDesign::None,
        sel.clone(),
    )
    .unwrap();
    assert!(
        res_row.tabs.iter().any(|t| t.id == "multiple-comparisons-factor-a") && !res_row.tabs.iter().any(|t| t.id == "multiple-comparisons-factor-b")
    );
    assert_eq!(res_row.pairwise_comparisons.len(), 5, "1 marginal A pair + 4 simple-effect A pairs");
    assert_approx_eq(res_row.pairwise_comparisons[0].raw_p_or_q, 3.646_242_140_251_772_4e-8, 1e-14, 1e-9, "2-way Row factor R0-R1 p");

    // 4. Guard checks: incompatible family modes, skipped column pair.
    for bad_mode in [
        FactorialComparisonFamilyMode::CellsDifferingByOneFactor,
        FactorialComparisonFamilyMode::SingleGrandFamily,
        FactorialComparisonFamilyMode::PreselectedPairs,
    ] {
        assert!(matches!(
            run_fac_sel(
                &sheet,
                mult_spec(MultiplicityMethod::Sidak, false, None, Some(vec![(1, 2)])),
                Some(1),
                bad_mode,
                RepeatedMeasuresDesign::None,
                sel.clone()
            ),
            Err(StatsError::IncompatibleAnalysisSpec { .. })
        ));
    }
    assert!(matches!(
        run_fac_sel(
            &sheet,
            mult_spec(MultiplicityMethod::Sidak, false, None, Some(vec![(0, 1)])),
            Some(1),
            FactorialComparisonFamilyMode::PerSliceFamilies,
            RepeatedMeasuresDesign::None,
            sel
        ),
        Err(StatsError::InvalidParameter { name: "selected_pairs", .. })
    ));
}

#[test]
fn d1_kaplan_meier_rmst_matches_r_survival_oracle() {
    use curvebook_stats::survival::{kaplan_meier_curve, kaplan_meier_rmst};

    // Black-box D1 oracle values generated on R 4.5.2 with `survival::survfit(Surv(t, s) ~ 1)`
    // and `summary(fit, rmean = tau)$table` (Klein & Moeschberger 2003; Royston & Parmar 2013;
    // Uno et al. 2014).
    let raw_a = [(1.0, true), (2.0, true), (2.0, true), (3.0, false), (4.0, true), (5.0, true), (6.0, false), (8.0, true), (10.0, false)];
    let raw_b = [(2.0, true), (4.0, false), (5.0, true), (5.0, true), (6.0, false), (7.0, true), (8.0, true), (9.0, false), (12.0, false)];
    let obs_a: Vec<SurvivalObservation> = raw_a
        .iter()
        .enumerate()
        .map(|(row, &(time, ev))| SurvivalObservation { row, time, status: if ev { SurvivalStatus::Event } else { SurvivalStatus::Censored } })
        .collect();
    let obs_b: Vec<SurvivalObservation> = raw_b
        .iter()
        .enumerate()
        .map(|(row, &(time, ev))| SurvivalObservation { row, time, status: if ev { SurvivalStatus::Event } else { SurvivalStatus::Censored } })
        .collect();

    let km_a = kaplan_meier_curve("Arm A", &obs_a, true, ConfidenceLevel::DEFAULT_95).unwrap();
    let km_b = kaplan_meier_curve("Arm B", &obs_b, true, ConfidenceLevel::DEFAULT_95).unwrap();

    // 1. Explicit horizon tau = 8.0
    let rmst_8 = kaplan_meier_rmst(&[km_a.clone(), km_b.clone()], Some(8.0), ConfidenceLevel::DEFAULT_95).unwrap();
    assert!(!rmst_8.tau_is_default);
    assert_approx_eq(rmst_8.tau, 8.0, 1e-12, 0.0, "RMST tau=8");
    assert_approx_eq(rmst_8.groups[0].rmst, 4.955_555_555_555_555, 1e-12, 1e-12, "RMST A tau=8");
    assert_approx_eq(rmst_8.groups[0].se, 0.937_755_543_589_910, 1e-12, 1e-12, "RMST SE A tau=8");
    assert_approx_eq(rmst_8.groups[0].ci.0, 3.117_588_463_816_551, 1e-10, 1e-10, "RMST CI lo A tau=8");
    assert_approx_eq(rmst_8.groups[0].ci.1, 6.793_522_647_294_559, 1e-10, 1e-10, "RMST CI hi A tau=8");
    assert_approx_eq(rmst_8.groups[1].rmst, 6.412_698_412_698_411, 1e-12, 1e-12, "RMST B tau=8");
    assert_approx_eq(rmst_8.groups[1].se, 0.680_842_752_176_742, 1e-12, 1e-12, "RMST SE B tau=8");
    assert_approx_eq(rmst_8.groups[1].ci.0, 5.078_271_139_296_868, 1e-10, 1e-10, "RMST CI lo B tau=8");
    assert_approx_eq(rmst_8.groups[1].ci.1, 7.747_125_686_099_954, 1e-10, 1e-10, "RMST CI hi B tau=8");
    assert_eq!(rmst_8.comparisons.len(), 1);
    let cmp8 = &rmst_8.comparisons[0];
    assert_approx_eq(cmp8.diff, -1.457_142_857_142_856, 1e-12, 1e-12, "RMST diff tau=8");
    assert_approx_eq(cmp8.diff_se, 1.158_849_564_320_239, 1e-12, 1e-12, "RMST diff SE tau=8");
    assert_approx_eq(cmp8.diff_ci.0, -3.728_446_266_710_457, 1e-10, 1e-10, "RMST diff CI lo tau=8");
    assert_approx_eq(cmp8.diff_ci.1, 0.814_160_552_424_744, 1e-10, 1e-10, "RMST diff CI hi tau=8");
    assert_approx_eq(cmp8.diff_p_value, 0.208_607_138_076_122, 1e-10, 1e-10, "RMST diff p tau=8");
    assert_approx_eq(cmp8.ratio.unwrap(), 0.772_772_277_227_723, 1e-12, 1e-12, "RMST ratio tau=8");
    assert_approx_eq(cmp8.ratio_ci.unwrap().0, 0.505_074_615_753_037, 1e-10, 1e-10, "RMST ratio CI lo tau=8");
    assert_approx_eq(cmp8.ratio_ci.unwrap().1, 1.182_354_000_430_934, 1e-10, 1e-10, "RMST ratio CI hi tau=8");
    assert_approx_eq(cmp8.ratio_p_value.unwrap(), 0.234_841_677_028_857, 1e-10, 1e-10, "RMST ratio p tau=8");

    // 2. Default horizon tau = min(10.0, 12.0) = 10.0 via full ResultSheet pipeline
    let sheet = survival_sheet("surv-rmst", &[("Arm A", &raw_a), ("Arm B", &raw_b)]);
    let res = run_kind(
        &sheet,
        AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier {
            log_rank_mantel_cox: true,
            gehan_breslow_wilcoxon: false,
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
            compute_rmst: true,
            rmst_horizon: None,
        }),
    )
    .unwrap();
    let rmst_tab = res.tabs.iter().find(|t| t.id == "km-rmst").expect("km-rmst tab");
    assert!(rmst_tab.footnotes.iter().any(|f| f.contains("tau = 10")));
    assert_approx_eq(scalar(&res, "RMST horizon (tau)"), 10.0, 1e-12, 0.0, "default RMST tau=10");
    assert_approx_eq(scalar(&res, "RMST (Arm A)"), 5.355_555_555_555_555, 1e-12, 1e-12, "sheet RMST A tau=10");
    assert_approx_eq(scalar(&res, "RMST SE (Arm A)"), 1.133_628_622_872_295, 1e-12, 1e-12, "sheet RMST SE A tau=10");
    assert_approx_eq(scalar(&res, "RMST (Arm B)"), 7.047_619_047_619_046, 1e-12, 1e-12, "sheet RMST B tau=10");
    assert_approx_eq(scalar(&res, "RMST SE (Arm B)"), 0.920_801_064_060_680, 1e-12, 1e-12, "sheet RMST SE B tau=10");
    assert_approx_eq(scalar(&res, "RMST difference"), -1.692_063_492_063_49, 1e-12, 1e-12, "sheet RMST diff tau=10");
    assert_approx_eq(scalar(&res, "RMST difference SE"), 1.460_475_420_597_901, 1e-12, 1e-12, "sheet RMST diff SE tau=10");
    assert_approx_eq(scalar(&res, "RMST difference P value"), 0.246_631_368_073_581, 1e-10, 1e-10, "sheet RMST diff p tau=10");
    assert_approx_eq(scalar(&res, "RMST ratio"), 0.759_909_909_909_910, 1e-12, 1e-12, "sheet RMST ratio tau=10");
    assert_approx_eq(scalar(&res, "RMST ratio P value"), 0.269_704_213_920_415, 1e-10, 1e-10, "sheet RMST ratio p tau=10");
}

#[test]
fn oracle_brunner_munzel_matches_scipy_and_neubert_brunner_permutation() {
    use curvebook_stats::two_group::{BrunnerMunzelPMethod, brunner_munzel, brunner_munzel_with_method};

    // D1 Provenance: SciPy 1.x (`uv run --offline --python 3.13 --with scipy`,
    // `scipy.stats.brunnermunzel(..., distribution='t')`) and Brunner & Munzel (2000) Table 1,
    // plus exact combinatorial Neubert & Brunner (2007) studentized permutation enumeration.
    struct BmOracleCase {
        name: &'static str,
        a: &'static [f64],
        b: &'static [f64],
        w: f64,
        p2: f64,
        p1: f64,
        p_hat: f64,
        se: f64,
        df: f64,
    }
    let cases = [
        BmOracleCase {
            name: "Brunner & Munzel (2000) Table 1 pain scores",
            a: &[1.0, 2.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 2.0, 4.0, 1.0, 1.0],
            b: &[3.0, 3.0, 4.0, 3.0, 1.0, 2.0, 3.0, 1.0, 1.0, 5.0, 4.0],
            w: 3.137_467_482_302_95,
            p2: 0.005_786_208_666_151_47,
            p1: 0.002_893_104_333_075_73,
            p_hat: 0.788_961_038_961_039,
            se: 0.092_100_090_468_168_6,
            df: 17.682_841_979_481_5,
        },
        BmOracleCase {
            name: "heteroscedastic unequal-n",
            a: &[1.0, 2.0, 3.0, 4.0, 5.0, 6.0],
            b: &[3.1, 3.2, 3.3, 3.4, 3.5, 100.0, 200.0, 300.0],
            w: 1.122_497_216_032_18,
            p2: 0.290_638_601_648_767,
            p1: 0.145_319_300_824_383,
            p_hat: 0.687_5,
            se: 0.167_038_276_195_265,
            df: 9.020_618_556_701_03,
        },
        BmOracleCase {
            name: "heavy cross-group ties",
            a: &[1.0, 1.0, 2.0, 2.0, 3.0],
            b: &[2.0, 2.0, 3.0, 3.0, 4.0, 4.0],
            w: 2.806_067_666_331_57,
            p2: 0.022_209_173_871_932_6,
            p1: 0.011_104_586_935_966_3,
            p_hat: 0.833_333_333_333_333,
            se: 0.118_790_197_874_703,
            df: 8.283_813_974_987_8,
        },
        BmOracleCase {
            name: "one constant group (S1^2 = 0, S2^2 > 0)",
            a: &[5.0, 5.0, 5.0, 5.0],
            b: &[1.0, 3.0, 5.0, 7.0, 9.0],
            w: 0.0,
            p2: 1.0,
            p1: 0.5,
            p_hat: 0.5,
            se: 0.223_606_797_749_979,
            df: 4.0,
        },
        BmOracleCase {
            name: "small n (3 vs 4)",
            a: &[1.0, 3.0, 5.0],
            b: &[2.0, 4.0, 6.0, 8.0],
            w: 1.161_895_003_862_23,
            p2: 0.298_235_448_309_579,
            p1: 0.149_117_724_154_789,
            p_hat: 0.75,
            se: 0.215_165_741_455_968,
            df: 4.948_453_608_247_42,
        },
    ];

    for c in &cases {
        let r2 = brunner_munzel(c.a, c.b, true, conf_95()).unwrap();
        assert_approx_eq(r2.statistic, c.w, 1e-11, 1e-11, &format!("{} W", c.name));
        assert_approx_eq(r2.p_value, c.p2, 1e-11, 1e-11, &format!("{} p2", c.name));
        assert_approx_eq(r2.relative_effect, c.p_hat, 1e-12, 1e-12, &format!("{} p_hat", c.name));
        assert_approx_eq(r2.se_p_hat, c.se, 1e-12, 1e-12, &format!("{} se", c.name));
        assert_approx_eq(r2.df, c.df, 1e-11, 1e-11, &format!("{} df", c.name));
        assert!((0.0..=1.0).contains(&r2.relative_effect_ci.0) && (0.0..=1.0).contains(&r2.relative_effect_ci.1));
        assert!(r2.relative_effect_ci.0 <= r2.relative_effect && r2.relative_effect <= r2.relative_effect_ci.1);

        let r1 = brunner_munzel(c.a, c.b, false, conf_95()).unwrap();
        assert_approx_eq(r1.p_value, c.p1, 1e-11, 1e-11, &format!("{} p1", c.name));

        // Swap symmetry: swapping (a, b) negates W, sends p_hat -> 1 - p_hat, preserves df & p.
        let r_swap = brunner_munzel(c.b, c.a, true, conf_95()).unwrap();
        assert_approx_eq(r_swap.statistic, -r2.statistic, 1e-12, 1e-12, &format!("{} swap W", c.name));
        assert_approx_eq(r_swap.relative_effect, 1.0 - r2.relative_effect, 1e-12, 1e-12, &format!("{} swap p_hat", c.name));
        assert_approx_eq(r_swap.p_value, r2.p_value, 1e-12, 1e-12, &format!("{} swap p2", c.name));
    }

    // Exact 95% Student-t CI for relative effect on Brunner & Munzel (2000) Table 1 pain scores
    // (SciPy 1.18.1 `t.ppf(0.975, df=17.6828419794815) * se` around `p_hat = 0.788961038961039`).
    let bm_t1 = brunner_munzel(cases[0].a, cases[0].b, true, conf_95()).unwrap();
    assert_approx_eq(bm_t1.relative_effect_ci.0, 0.595_216_864_253_737, 1e-11, 1e-11, "Table 1 95% CI lo");
    assert_approx_eq(bm_t1.relative_effect_ci.1, 0.982_705_213_668_342, 1e-11, 1e-11, "Table 1 95% CI hi");

    // Exact studentized permutation oracle on complete separation (n_a = 5, n_b = 5 -> C(10, 5) = 252):
    // Only 2 of 252 splits achieve complete separation (all A < B or all B < A).
    let sep_a = [1.0, 2.0, 3.0, 4.0, 5.0];
    let sep_b = [10.0, 11.0, 12.0, 13.0, 14.0];
    let perm_2 =
        brunner_munzel_with_method(&sep_a, &sep_b, true, conf_95(), BrunnerMunzelPMethod::StudentizedPermutation { n_permutations: 1_000, seed: 7 })
            .unwrap();
    assert!(perm_2.exact_permutation_used);
    assert!(perm_2.complete_separation_adjusted);
    assert_eq!(perm_2.permutations_evaluated, Some(252));
    assert_approx_eq(perm_2.p_value, 2.0 / 252.0, 1e-14, 0.0, "exact permutation complete-sep 2-tail");

    let perm_1 =
        brunner_munzel_with_method(&sep_a, &sep_b, false, conf_95(), BrunnerMunzelPMethod::StudentizedPermutation { n_permutations: 1_000, seed: 7 })
            .unwrap();
    assert!(perm_1.exact_permutation_used);
    assert_approx_eq(perm_1.p_value, 1.0 / 252.0, 1e-14, 0.0, "exact permutation complete-sep 1-tail");
}

fn sum_contrast_one_way_design(timepoints: &[usize], n_levels: usize) -> DenseMatrix {
    let n = timepoints.len();
    let p = n_levels;
    let mut data = vec![0.0_f64; n * p];
    for (r, &tp) in timepoints.iter().enumerate() {
        data[r * p] = 1.0;
        if tp < n_levels - 1 {
            data[r * p + 1 + tp] = 1.0;
        } else {
            for c in 1..p {
                data[r * p + c] = -1.0;
            }
        }
    }
    DenseMatrix::from_row_major(n, p, data).unwrap()
}

#[test]
fn d1_reml_ar1_and_aic_bic_oracles_balanced_and_unbalanced() {
    use curvebook_doc::{MixedModelDfMethod, ResidualCovariance};
    use curvebook_stats::anova::{
        fit_ar1_rm_reml_with_df_method, fit_ar1_rm_reml_with_options, fit_random_intercept_reml_with_df_method,
        fit_unstructured_rm_reml_with_df_method,
    };

    // Reference: R 4.5.2 nlme::gls(..., method="REML") with options(contrasts=c("contr.sum","contr.poly")).
    // Dataset 1: Balanced 8 subjects x 4 equally spaced timepoints.
    let y_bal: Vec<f64> = vec![
        10.4, 12.1, 13.8, 14.5, 8.1, 9.4, 11.7, 13.9, 12.3, 13.9, 14.6, 15.1, 9.2, 11.5, 13.9, 15.8, 11.0, 12.2, 13.1, 13.4, 7.5, 8.9, 11.2, 13.6,
        10.8, 11.7, 12.9, 14.8, 9.7, 11.0, 13.3, 14.1,
    ];
    let subj_bal: Vec<usize> = (0..8).flat_map(|s| [s; 4]).collect();
    let tp_bal: Vec<usize> = (0..8).flat_map(|_| 0..4).collect();
    let labels = vec![String::from("T1"), String::from("T2"), String::from("T3"), String::from("T4")];
    let x_bal = sum_contrast_one_way_design(&tp_bal, 4);
    let terms = [("Time", 1, 3)];

    let cs_bal = fit_random_intercept_reml_with_df_method(&x_bal, &y_bal, &subj_bal, &terms, MixedModelDfMethod::Satterthwaite).unwrap();
    let ar1_bal_sat = fit_ar1_rm_reml_with_df_method(&x_bal, &y_bal, &subj_bal, &tp_bal, &labels, &terms, MixedModelDfMethod::Satterthwaite).unwrap();
    let ar1_bal_kr = fit_ar1_rm_reml_with_df_method(&x_bal, &y_bal, &subj_bal, &tp_bal, &labels, &terms, MixedModelDfMethod::KenwardRoger).unwrap();
    let un_bal =
        fit_unstructured_rm_reml_with_df_method(&x_bal, &y_bal, &subj_bal, &tp_bal, &labels, &terms, MixedModelDfMethod::Satterthwaite).unwrap();

    assert!(ar1_bal_sat.converged && !ar1_bal_sat.at_boundary && !ar1_bal_sat.two_timepoint_cs_equivalent);
    assert_approx_eq(ar1_bal_sat.sigma2, 1.651_503_885_495, 1e-4, 1e-4, "Balanced AR1 sigma2");
    assert_approx_eq(ar1_bal_sat.rho, 0.861_874_350_025, 1e-4, 1e-4, "Balanced AR1 rho");
    assert_approx_eq(ar1_bal_sat.fixed_terms[0].f_statistic.unwrap(), 46.414_827_744_596, 1e-3, 1e-4, "Balanced AR1 F");
    assert_approx_eq(cs_bal.aic, 101.567_822_455_596, 1e-3, 1e-4, "Balanced CS AIC");
    assert_approx_eq(cs_bal.bic, 109.561_049_516_647, 1e-3, 1e-4, "Balanced CS BIC");
    assert_approx_eq(ar1_bal_sat.aic, 88.079_965_749_661, 1e-3, 1e-4, "Balanced AR1 AIC");
    assert_approx_eq(ar1_bal_sat.bic, 96.073_192_810_712, 1e-3, 1e-4, "Balanced AR1 BIC");
    assert_approx_eq(un_bal.aic, 85.372_286_653_460, 1e-2, 1e-3, "Balanced UN AIC");
    assert_approx_eq(un_bal.bic, 104.023_149_795_913, 1e-2, 1e-3, "Balanced UN BIC");
    // AR(1) wins on BIC over both CS and UN for this AR(1) dataset.
    assert!(ar1_bal_sat.bic < cs_bal.bic && ar1_bal_sat.bic < un_bal.bic);
    assert!(ar1_bal_sat.satterthwaite_df[0].is_finite() && ar1_bal_sat.satterthwaite_df[0] >= 1.0);
    assert!(ar1_bal_kr.kenward_roger_df[0].is_finite() && ar1_bal_kr.kenward_roger_df[0] >= 1.0);
    assert!(ar1_bal_kr.fixed_terms[0].f_statistic.unwrap() > 0.0 && ar1_bal_kr.fixed_terms[0].p_value.unwrap() < 0.001);

    // Dataset 2: Unbalanced (drop indices 1, 6, 19 -> interior gaps at t=1 for subj 0, t=2 for subj 1, t=3 for subj 4).
    let drop_idx = [1_usize, 6, 19];
    let mut y_unb = Vec::new();
    let mut subj_unb = Vec::new();
    let mut tp_unb = Vec::new();
    for i in 0..y_bal.len() {
        if !drop_idx.contains(&i) {
            y_unb.push(y_bal[i]);
            subj_unb.push(subj_bal[i]);
            tp_unb.push(tp_bal[i]);
        }
    }
    let x_unb = sum_contrast_one_way_design(&tp_unb, 4);

    let cs_unb = fit_random_intercept_reml_with_df_method(&x_unb, &y_unb, &subj_unb, &terms, MixedModelDfMethod::Satterthwaite).unwrap();
    let ar1_unb = fit_ar1_rm_reml_with_df_method(&x_unb, &y_unb, &subj_unb, &tp_unb, &labels, &terms, MixedModelDfMethod::Satterthwaite).unwrap();
    let un_unb =
        fit_unstructured_rm_reml_with_df_method(&x_unb, &y_unb, &subj_unb, &tp_unb, &labels, &terms, MixedModelDfMethod::Satterthwaite).unwrap();

    assert_approx_eq(ar1_unb.sigma2, 1.612_987_044_408, 1e-4, 1e-4, "Unbalanced AR1 sigma2");
    assert_approx_eq(ar1_unb.rho, 0.856_837_783_597, 1e-4, 1e-4, "Unbalanced AR1 rho");
    assert_approx_eq(ar1_unb.fixed_terms[0].f_statistic.unwrap(), 46.931_422_430_879, 1e-3, 1e-4, "Unbalanced AR1 F");
    assert_approx_eq(cs_unb.aic, 92.202_545_766_498, 1e-3, 1e-4, "Unbalanced CS AIC");
    assert_approx_eq(cs_unb.bic, 99.515_800_715_707, 1e-3, 1e-4, "Unbalanced CS BIC");
    assert_approx_eq(ar1_unb.aic, 82.827_989_056_369, 1e-3, 1e-4, "Unbalanced AR1 AIC");
    assert_approx_eq(ar1_unb.bic, 90.141_244_005_578, 1e-3, 1e-4, "Unbalanced AR1 BIC");
    assert_approx_eq(un_unb.aic, 82.821_860_797_596, 2e-2, 1e-3, "Unbalanced UN AIC");
    assert_approx_eq(un_unb.bic, 99.886_122_345_751, 2e-2, 1e-3, "Unbalanced UN BIC");

    // End-to-end ResultSheet check for CS, UN, and AR(1) emitting REML AIC and BIC scalars.
    let cols: Vec<(&str, Vec<f64>)> = (0..4)
        .map(|t| {
            let vals: Vec<f64> = (0..8).map(|s| y_bal[s * 4 + t]).collect();
            (labels[t].as_str(), vals)
        })
        .collect();
    let col_slices: Vec<(&str, &[f64])> = cols.iter().map(|(l, v)| (*l, v.as_slice())).collect();
    let sheet = col_sheet("ar1-bal", &col_slices);
    for cov in [ResidualCovariance::CompoundSymmetry, ResidualCovariance::Unstructured, ResidualCovariance::Ar1] {
        let rs = run_kind(
            &sheet,
            AnalysisKind::OneWayAnova(OneWayAnovaSpec {
                method: OneWayMethod::RepeatedMeasures { geisser_greenhouse: false },
                mixed_effects_reml: true,
                residual_covariance: cov,
                ..OneWayAnovaSpec::default()
            }),
        )
        .unwrap();
        let aic = scalar(&rs, "REML AIC");
        let bic = scalar(&rs, "REML BIC");
        assert!(aic.is_finite() && bic.is_finite(), "{cov:?} must emit finite REML AIC & BIC");
        if cov == ResidualCovariance::Ar1 {
            assert_approx_eq(scalar(&rs, "REML rho (AR1)"), 0.861_874_350_025, 1e-4, 1e-4, "Sheet AR1 rho");
            assert_approx_eq(aic, 88.079_965_749_661, 1e-3, 1e-4, "Sheet AR1 AIC");
            assert_approx_eq(bic, 96.073_192_810_712, 1e-3, 1e-4, "Sheet AR1 BIC");
            assert_eq!(tab_by_id(&rs, "ar1-reml").rows.len(), 5);
        }
    }

    // Degenerate case 1: Unequal timepoint spacing refused with typed error (explicit positions & numeric labels).
    let bad_pos = [0.0, 1.0, 3.0, 7.0];
    assert!(matches!(
        fit_ar1_rm_reml_with_options(&x_bal, &y_bal, &subj_bal, &tp_bal, &labels, Some(&bad_pos), &terms, MixedModelDfMethod::KenwardRoger, 80),
        Err(StatsError::InvalidParameter { name: "ar1_timepoint_spacing", .. })
    ));
    let unequal_labels = vec![String::from("0"), String::from("1"), String::from("3"), String::from("7")];
    assert!(matches!(
        fit_ar1_rm_reml_with_df_method(&x_bal, &y_bal, &subj_bal, &tp_bal, &unequal_labels, &terms, MixedModelDfMethod::KenwardRoger),
        Err(StatsError::InvalidParameter { name: "ar1_timepoint_spacing", .. })
    ));

    // Degenerate case 2: Non-convergence returns typed StatsError::NotConverged.
    assert!(matches!(
        fit_ar1_rm_reml_with_options(&x_bal, &y_bal, &subj_bal, &tp_bal, &labels, None, &terms, MixedModelDfMethod::KenwardRoger, 1),
        Err(StatsError::NotConverged { algorithm: "ar1_reml" })
    ));

    // Degenerate case 3: Two timepoints -> AR(1) matches CompoundSymmetry and flags two_timepoint_cs_equivalent.
    let y_2tp = vec![10.1, 12.2, 8.3, 10.5, 12.0, 14.1, 9.4, 11.7, 11.2, 13.1, 7.9, 10.2];
    let subj_2tp = vec![0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5];
    let tp_2tp = vec![0, 1, 0, 1, 0, 1, 0, 1, 0, 1, 0, 1];
    let lbl_2tp = vec![String::from("Pre"), String::from("Post")];
    let x_2tp = sum_contrast_one_way_design(&tp_2tp, 2);
    let terms_2tp = [("Time", 1, 1)];
    let cs_2 = fit_random_intercept_reml_with_df_method(&x_2tp, &y_2tp, &subj_2tp, &terms_2tp, MixedModelDfMethod::KenwardRoger).unwrap();
    let ar1_2 = fit_ar1_rm_reml_with_df_method(&x_2tp, &y_2tp, &subj_2tp, &tp_2tp, &lbl_2tp, &terms_2tp, MixedModelDfMethod::KenwardRoger).unwrap();
    assert!(ar1_2.two_timepoint_cs_equivalent);
    assert_approx_eq(ar1_2.rho, cs_2.icc, 1e-4, 1e-4, "2-tp AR1 rho == CS ICC");
    assert_approx_eq(ar1_2.sigma2, cs_2.sigma2_random + cs_2.sigma2_error, 1e-4, 1e-4, "2-tp AR1 sigma2 == CS total var");
    assert_approx_eq(ar1_2.reml_log_lik, cs_2.reml_log_lik, 1e-5, 1e-5, "2-tp AR1 logLik == CS logLik");
    assert_approx_eq(ar1_2.aic, cs_2.aic, 1e-4, 1e-4, "2-tp AR1 AIC == CS AIC");
    assert_approx_eq(ar1_2.bic, cs_2.bic, 1e-4, 1e-4, "2-tp AR1 BIC == CS BIC");
    assert_approx_eq(ar1_2.fixed_terms[0].f_statistic.unwrap(), cs_2.fixed_terms[0].f_statistic.unwrap(), 1e-3, 1e-3, "2-tp AR1 F == CS F");
    assert_approx_eq(ar1_2.satterthwaite_df[0], cs_2.satterthwaite_df[0], 1e-2, 1e-2, "2-tp AR1 Sat df == CS Sat df");
    assert_approx_eq(ar1_2.kenward_roger_df[0], cs_2.kenward_roger_df[0], 1e-2, 1e-2, "2-tp AR1 KR df == CS KR df");

    // Degenerate case 4: rho near +1 and rho near -1 stay strictly in (-1, 1), flag at_boundary, and stay finite.
    let y_pos_extreme: Vec<f64> = (0..6)
        .flat_map(|s| {
            let base = (s as f64) * 50.0;
            [base + 1.0, base + 2.0001, base + 3.0, base + 4.0001]
        })
        .collect();
    let subj_6: Vec<usize> = (0..6).flat_map(|s| [s; 4]).collect();
    let tp_6: Vec<usize> = (0..6).flat_map(|_| 0..4).collect();
    let x_6 = sum_contrast_one_way_design(&tp_6, 4);
    let fit_pos = fit_ar1_rm_reml_with_df_method(&x_6, &y_pos_extreme, &subj_6, &tp_6, &labels, &terms, MixedModelDfMethod::KenwardRoger).unwrap();
    assert!(fit_pos.rho > 0.99 && fit_pos.rho < 1.0 && fit_pos.at_boundary && fit_pos.aic.is_finite() && fit_pos.bic.is_finite());

    let y_neg_extreme: Vec<f64> = (0..6)
        .flat_map(|s| {
            let amp = (s as f64) * 20.0 + 10.0;
            let sign = if s % 2 == 0 { 1.0 } else { -1.0 };
            [sign * amp + 0.001, -sign * amp, sign * amp, -sign * amp - 0.001]
        })
        .collect();
    let fit_neg = fit_ar1_rm_reml_with_df_method(&x_6, &y_neg_extreme, &subj_6, &tp_6, &labels, &terms, MixedModelDfMethod::KenwardRoger).unwrap();
    assert!(fit_neg.rho < -0.99 && fit_neg.rho > -1.0 && fit_neg.at_boundary && fit_neg.aic.is_finite() && fit_neg.bic.is_finite());
}

#[test]
fn d1_negative_binomial_nb2_regression_mass_oracles_and_degenerate_cases() {
    // D1 black-box oracle cross-validated against R 4.5.2 `MASS::glm.nb`, `stats::glm`,
    // `MASS::confint`, and Self & Liang (1987) 0.5*chi2_0 + 0.5*chi2_1 boundary-mixture LRT.
    let x1 = [0.0, 0.2, 0.4, 0.6, 0.8, 1.0, 1.2, 1.4, 1.6, 1.8, 0.1, 0.3, 0.5, 0.7, 0.9, 1.1, 1.3, 1.5, 1.7, 1.9];
    let x2 = [0.0, 1.0, 0.0, 1.0, 0.0, 1.0, 0.0, 1.0, 0.0, 1.0, 1.0, 0.0, 1.0, 0.0, 1.0, 0.0, 1.0, 0.0, 1.0, 0.0];
    let y_od = [1.0, 7.0, 2.0, 14.0, 3.0, 5.0, 19.0, 8.0, 4.0, 38.0, 4.0, 1.0, 11.0, 2.0, 22.0, 6.0, 35.0, 9.0, 52.0, 16.0];
    let n = y_od.len();
    let mut flat = Vec::with_capacity(n * 3);
    for i in 0..n {
        flat.extend_from_slice(&[1.0, x1[i], x2[i]]);
    }
    let x_mat = DenseMatrix::from_row_major(n, 3, flat).unwrap();
    let names = vec![String::from("Intercept"), String::from("x1"), String::from("x2")];

    let nb = multiple_negbin_regression(&x_mat, &y_od, &names, true, ConfidenceLevel::DEFAULT_95).unwrap();
    assert!(nb.converged);
    assert!(!nb.poisson_limit_reached);
    assert_approx_eq(nb.theta, 4.629_573_950_997, 1e-4, 1e-4, "NB2 theta");
    assert_approx_eq(nb.se_theta, 2.105_699_600_021, 1e-3, 1e-3, "NB2 SE(theta)");
    assert_approx_eq(nb.log_lik_model, -58.871_395_192_068, 1e-6, 1e-6, "NB2 logLik");
    assert_approx_eq(nb.log_lik_poisson, -72.563_041_695_884, 1e-6, 1e-6, "Poisson logLik");
    assert_approx_eq(nb.deviance_null, 67.222_360_078_078, 1e-4, 1e-4, "NB2 null deviance");
    assert_approx_eq(nb.deviance_residual, 18.095_623_492_537, 1e-4, 1e-4, "NB2 residual deviance");
    assert_approx_eq(nb.pearson_chi2, 18.487_144_957_835, 1e-4, 1e-4, "NB2 Pearson chi2");
    assert_approx_eq(nb.dispersion_pearson, 1.087_479_115_167, 1e-4, 1e-4, "NB2 Pearson dispersion");
    assert_approx_eq(nb.aic, 125.742_790_384_135, 1e-5, 1e-5, "NB2 AIC");
    assert_approx_eq(nb.aicc, 125.742_790_384_135 + (2.0 * 4.0 * 5.0) / 15.0, 1e-5, 1e-5, "NB2 AICc");
    assert_approx_eq(nb.lrt_vs_poisson_chi2, 27.383_293_007_633, 1e-5, 1e-5, "NB2 vs Poisson LRT");
    assert_approx_eq(nb.lrt_vs_poisson_p, 8.343_333_075_763e-8, 1e-10, 1e-4, "NB2 vs Poisson boundary-mixture P");

    let exp_beta: [f64; 3] = [0.383_927_9, 1.258_168_9, 1.181_256_8];
    let exp_se: [f64; 3] = [0.340_329_2, 0.236_727_6, 0.267_715_2];
    let exp_wald_lo: [f64; 3] = [-0.283_105_0, 0.794_191_4, 0.656_544_5];
    let exp_wald_hi: [f64; 3] = [1.050_961, 1.722_146, 1.705_969];
    for j in 0..3 {
        assert_approx_eq(nb.terms[j].beta, exp_beta[j], 1e-5, 1e-5, &format!("NB2 beta[{j}]"));
        assert_approx_eq(nb.terms[j].se, exp_se[j], 1e-5, 1e-5, &format!("NB2 se[{j}]"));
        assert_approx_eq(nb.terms[j].exp_beta, exp_beta[j].exp(), 1e-4, 1e-4, &format!("NB2 IRR[{j}]"));
        assert_approx_eq(nb.terms[j].exp_beta_ci.0, exp_wald_lo[j].exp(), 1e-4, 1e-4, &format!("NB2 IRR Wald lo[{j}]"));
        assert_approx_eq(nb.terms[j].exp_beta_ci.1, exp_wald_hi[j].exp(), 1e-4, 1e-4, &format!("NB2 IRR Wald hi[{j}]"));
    }

    // Sheet-level NB2 with Profile-Likelihood CIs + influence diagnostics cross-checked vs MASS::confint.
    let mv_od = mv_num_sheet("nb-od", &[("Y", &y_od), ("x1", &x1), ("x2", &x2)]);
    let res_nb_prof = run_kind(
        &mv_od,
        AnalysisKind::GeneralizedLinearModel(GlmSpec {
            family: GlmFamily::NegativeBinomial,
            response_column: 0,
            predictor_columns: vec![1, 2],
            compute_vif: true,
            ci_method: curvebook_doc::RegressionCiMethod::ProfileLikelihood,
            emit_influence_diagnostics: true,
            ..Default::default()
        }),
    )
    .unwrap();
    assert_approx_eq(scalar(&res_nb_prof, "Dispersion (theta)"), 4.629_573_950_997, 1e-4, 1e-4, "sheet theta");
    assert_approx_eq(scalar(&res_nb_prof, "SE(theta)"), 2.105_699_600_021, 1e-3, 1e-3, "sheet SE(theta)");
    assert_approx_eq(scalar(&res_nb_prof, "LRT vs Poisson chi-square"), 27.383_293_007_633, 1e-5, 1e-5, "sheet LRT");
    assert_approx_eq(scalar(&res_nb_prof, "LRT vs Poisson P value"), 8.343_333_075_763e-8, 1e-10, 1e-4, "sheet LRT P");
    let ratios_tab = tab_by_id(&res_nb_prof, "glm-negbin-ratios");
    let exp_prof_lo = [-0.307_169_9, 0.792_180_5, 0.659_573_7];
    let exp_prof_hi = [1.049_336, 1.743_857, 1.711_356];
    for j in 0..3 {
        assert_ci_cell_approx(&ratios_tab.rows[j][2], exp_prof_lo[j], exp_prof_hi[j], 1e-3, &format!("NB2 profile beta CI[{j}]"));
    }
    assert!(res_nb_prof.tabs.iter().any(|t| t.id == "glm-negbin-diagnostics"));
    assert!(res_nb_prof.tabs.iter().any(|t| t.id == "glm-negbin-residuals"));
    assert!(res_nb_prof.tabs.iter().any(|t| t.id == "glm-negbin-correlation"));

    // 2. Near-Poisson / underdispersed dataset: theta -> inf cleanly detected as Poisson limit.
    let xp = [0.0, 0.5, 1.0, 1.5, 2.0, 2.5, 3.0, 3.5, 4.0, 4.5, 5.0, 5.5];
    let yp = [2.0, 3.0, 4.0, 6.0, 8.0, 11.0, 14.0, 19.0, 25.0, 33.0, 44.0, 58.0];
    let mut flat_p = Vec::with_capacity(xp.len() * 2);
    for &xv in &xp {
        flat_p.extend_from_slice(&[1.0, xv]);
    }
    let x_pois = DenseMatrix::from_row_major(xp.len(), 2, flat_p).unwrap();
    let names_p = vec![String::from("Intercept"), String::from("x1")];
    let nb_lim = multiple_negbin_regression(&x_pois, &yp, &names_p, false, ConfidenceLevel::DEFAULT_95).unwrap();
    assert!(nb_lim.converged);
    assert!(nb_lim.poisson_limit_reached);
    assert!(nb_lim.theta.is_infinite());
    assert!(nb_lim.se_theta.is_nan());
    assert_approx_eq(nb_lim.terms[0].beta, 0.891_309_7, 1e-5, 1e-5, "Poisson-limit beta0");
    assert_approx_eq(nb_lim.terms[1].beta, 0.578_943_7, 1e-5, 1e-5, "Poisson-limit beta1");
    assert_approx_eq(nb_lim.lrt_vs_poisson_chi2, 0.0, 1e-12, 1e-12, "Poisson-limit LRT");
    assert_approx_eq(nb_lim.lrt_vs_poisson_p, 1.0, 1e-12, 1e-12, "Poisson-limit LRT P");

    let mv_p = mv_num_sheet("nb-lim", &[("Y", &yp), ("x1", &xp)]);
    let res_lim = run_kind(
        &mv_p,
        AnalysisKind::GeneralizedLinearModel(GlmSpec {
            family: GlmFamily::NegativeBinomial,
            response_column: 0,
            predictor_columns: vec![1],
            ..Default::default()
        }),
    )
    .unwrap();
    assert_approx_eq(scalar(&res_lim, "Poisson limit reached"), 1.0, 1e-12, 1e-12, "sheet Poisson limit flag");

    // 3. Degenerate cases:
    // (a) Constant positive counts -> Poisson limit cleanly, intercept = ln(5), slope = 0.
    let y_const = [5.0; 12];
    let nb_const = multiple_negbin_regression(&x_pois, &y_const, &names_p, false, ConfidenceLevel::DEFAULT_95).unwrap();
    assert!(nb_const.converged && nb_const.poisson_limit_reached);
    assert_approx_eq(nb_const.terms[0].beta, 5.0_f64.ln(), 1e-6, 1e-6, "constant-y intercept");
    assert_approx_eq(nb_const.terms[1].beta, 0.0, 1e-6, 1e-6, "constant-y slope");

    // (b) All-zero outcomes -> typed InvalidParameter error.
    let y_zero = [0.0; 12];
    assert!(matches!(
        multiple_negbin_regression(&x_pois, &y_zero, &names_p, false, ConfidenceLevel::DEFAULT_95),
        Err(StatsError::InvalidParameter { name: "negbin_events", .. })
    ));

    // (c) Negative, non-integer, and NaN counts -> typed InvalidParameter error.
    let mut y_neg = yp;
    y_neg[0] = -1.0;
    assert!(matches!(
        multiple_negbin_regression(&x_pois, &y_neg, &names_p, false, ConfidenceLevel::DEFAULT_95),
        Err(StatsError::InvalidParameter { name: "negbin_y", .. })
    ));
    let mut y_frac = yp;
    y_frac[2] = 4.5;
    assert!(matches!(
        multiple_negbin_regression(&x_pois, &y_frac, &names_p, false, ConfidenceLevel::DEFAULT_95),
        Err(StatsError::InvalidParameter { name: "negbin_y", .. })
    ));
    let mut y_nan = yp;
    y_nan[1] = f64::NAN;
    assert!(matches!(
        multiple_negbin_regression(&x_pois, &y_nan, &names_p, false, ConfidenceLevel::DEFAULT_95),
        Err(StatsError::InvalidParameter { name: "negbin_y", .. })
    ));

    // (d) Quasi-complete separation (all zeros in one binary group) -> typed NotConverged error.
    let x_sep =
        DenseMatrix::from_row_major(10, 2, vec![1.0, 0.0, 1.0, 0.0, 1.0, 0.0, 1.0, 0.0, 1.0, 0.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0])
            .unwrap();
    let y_sep = [6.0, 8.0, 5.0, 7.0, 9.0, 0.0, 0.0, 0.0, 0.0, 0.0];
    assert!(matches!(multiple_negbin_regression(&x_sep, &y_sep, &names_p, false, ConfidenceLevel::DEFAULT_95), Err(StatsError::NotConverged { .. })));

    // (e) QuasiPoisson dispersion mode rejected on NegativeBinomial family.
    assert!(matches!(
        run_kind(
            &mv_od,
            AnalysisKind::GeneralizedLinearModel(GlmSpec {
                family: GlmFamily::NegativeBinomial,
                response_column: 0,
                predictor_columns: vec![1, 2],
                dispersion_mode: curvebook_doc::GlmDispersionMode::QuasiPoisson,
                ..Default::default()
            }),
        ),
        Err(StatsError::IncompatibleAnalysisSpec { .. })
    ));
}

#[test]
fn d1_oracle_tost_equivalence_r_4_5_2() {
    // D1 Provenance: R 4.5.2 (2025-10-31) `stats::t.test` with shifted `mu` for lower/upper
    // one-sided hypotheses and `conf.level = 0.90` (`alpha = 0.05`, `1 - 2*alpha = 0.90`),
    // cross-checked against Schuirmann (1987) and Lakens (2017).
    use curvebook_doc::{EquivalenceBoundsUnit, EquivalenceSpec};
    use curvebook_stats::two_group::{TostDecision, tost_one_sample, tost_paired, tost_unpaired_student, tost_welch};

    let a = [10.1, 10.4, 9.9, 10.2, 10.0, 10.3, 9.8, 10.1];
    let b = [9.2, 11.1, 10.4, 9.5, 10.8, 10.0, 11.4, 9.6, 10.2, 10.7];
    let eq_raw_08 = EquivalenceSpec { lower: -0.8, upper: 0.8, unit: EquivalenceBoundsUnit::Raw };

    // 1. Unequal-variance unpaired Welch TOST (bounds [-0.8, 0.8], alpha = 0.05)
    let w = tost_welch(&a, &b, eq_raw_08, conf_95()).unwrap();
    assert_approx_eq(w.t_lower, 2.547_817_555_741_47, 1e-10, 1e-10, "Welch TOST t_lo");
    assert_approx_eq(w.p_lower, 0.013_831_425_800_534_1, 1e-10, 1e-10, "Welch TOST p_lo");
    assert_approx_eq(w.t_upper, -4.134_982_590_465_66, 1e-10, 1e-10, "Welch TOST t_hi");
    assert_approx_eq(w.p_upper, 0.000_882_677_388_388_361, 1e-10, 1e-10, "Welch TOST p_hi");
    assert_approx_eq(w.df, 10.676_938_789_884_1, 1e-10, 1e-10, "Welch TOST df");
    assert_approx_eq(w.p_tost, 0.013_831_425_800_534_1, 1e-10, 1e-10, "Welch TOST p_tost");
    assert_approx_eq(w.ci_tost.0, -0.621_165_457_211_744, 1e-10, 1e-10, "Welch TOST ci90 lo");
    assert_approx_eq(w.ci_tost.1, 0.241_165_457_211_745, 1e-10, 1e-10, "Welch TOST ci90 hi");
    assert_eq!(w.decision, TostDecision::Equivalent);

    // 2. Unequal-variance unpaired Student TOST (bounds [-0.8, 0.8], alpha = 0.05)
    let s = tost_unpaired_student(&a, &b, eq_raw_08, conf_95()).unwrap();
    assert_approx_eq(s.t_lower, 2.302_988_743_921_49, 1e-10, 1e-10, "Student TOST t_lo");
    assert_approx_eq(s.p_lower, 0.017_519_487_355_391_3, 1e-10, 1e-10, "Student TOST p_lo");
    assert_approx_eq(s.t_upper, -3.737_637_469_643_07, 1e-10, 1e-10, "Student TOST t_hi");
    assert_approx_eq(s.p_upper, 0.000_896_987_603_748_951, 1e-10, 1e-10, "Student TOST p_hi");
    assert_approx_eq(s.df, 16.0, 1e-12, 0.0, "Student TOST df");
    assert_approx_eq(s.p_tost, 0.017_519_487_355_391_3, 1e-10, 1e-10, "Student TOST p_tost");
    assert_approx_eq(s.ci_tost.0, -0.652_437_797_553_047, 1e-10, 1e-10, "Student TOST ci90 lo");
    assert_approx_eq(s.ci_tost.1, 0.272_437_797_553_048, 1e-10, 1e-10, "Student TOST ci90 hi");
    assert_eq!(s.decision, TostDecision::Equivalent);

    // 3. Standardized bounds d in [-0.5, 0.5] (Student, pooled SD)
    let eq_std_05 = EquivalenceSpec { lower: -0.5, upper: 0.5, unit: EquivalenceBoundsUnit::Standardized };
    let sd_res = tost_unpaired_student(&a, &b, eq_std_05, conf_95()).unwrap();
    assert_approx_eq(sd_res.standardizing_sd.unwrap(), 0.558_401_737_103_315, 1e-10, 1e-10, "Student TOST pooled SD");
    assert_eq!(sd_res.standardizing_sd_label, Some("Pooled SD"));
    assert_approx_eq(sd_res.raw_bounds.0, -0.279_200_868_551_658, 1e-10, 1e-10, "Student TOST std raw lo");
    assert_approx_eq(sd_res.raw_bounds.1, 0.279_200_868_551_658, 1e-10, 1e-10, "Student TOST std raw hi");
    assert_approx_eq(sd_res.t_lower, 0.336_768_190_528_67, 1e-10, 1e-10, "Student TOST std t_lo");
    assert_approx_eq(sd_res.p_lower, 0.370_334_219_611_111, 1e-10, 1e-10, "Student TOST std p_lo");
    assert_approx_eq(sd_res.t_upper, -1.771_416_916_250_25, 1e-10, 1e-10, "Student TOST std t_hi");
    assert_approx_eq(sd_res.p_upper, 0.047_767_072_697_369_8, 1e-10, 1e-10, "Student TOST std p_hi");
    assert_approx_eq(sd_res.p_tost, 0.370_334_219_611_111, 1e-10, 1e-10, "Student TOST std p_tost");
    assert_eq!(sd_res.decision, TostDecision::Inconclusive);

    // 4. Paired TOST (bounds [-0.4, 0.4], alpha = 0.05)
    let p2 = [10.3, 10.2, 10.1, 10.0, 10.2, 10.1, 9.9, 10.3];
    let eq_raw_04 = EquivalenceSpec { lower: -0.4, upper: 0.4, unit: EquivalenceBoundsUnit::Raw };
    let p = tost_paired(&a, &p2, eq_raw_04, conf_95()).unwrap();
    assert_approx_eq(p.t_lower, 5.138_005_755_058_42, 1e-10, 1e-10, "Paired TOST t_lo");
    assert_approx_eq(p.p_lower, 0.000_670_848_563_181_011, 1e-10, 1e-10, "Paired TOST p_lo");
    assert_approx_eq(p.t_upper, -6.201_041_428_518_77, 1e-10, 1e-10, "Paired TOST t_hi");
    assert_approx_eq(p.p_upper, 0.000_222_401_190_624_077, 1e-10, 1e-10, "Paired TOST p_hi");
    assert_approx_eq(p.df, 7.0, 1e-12, 0.0, "Paired TOST df");
    assert_approx_eq(p.p_tost, 0.000_670_848_563_181_011, 1e-10, 1e-10, "Paired TOST p_tost");
    assert_approx_eq(p.ci_tost.0, -0.171_167_570_081_832, 1e-10, 1e-10, "Paired TOST ci90 lo");
    assert_approx_eq(p.ci_tost.1, 0.096_167_570_081_832_2, 1e-10, 1e-10, "Paired TOST ci90 hi");
    assert_eq!(p.decision, TostDecision::Equivalent);

    // 5. One-sample TOST (mu0 = 10.0, bounds [-0.5, 0.5], alpha = 0.05)
    let eq_raw_05 = EquivalenceSpec { lower: -0.5, upper: 0.5, unit: EquivalenceBoundsUnit::Raw };
    let o = tost_one_sample(&a, 10.0, eq_raw_05, conf_95()).unwrap();
    assert_approx_eq(o.t_lower, 8.485_281_374_238_57, 1e-10, 1e-10, "One-sample TOST t_lo");
    assert_approx_eq(o.p_lower, 3.123_215_447_092_71e-5, 1e-10, 1e-10, "One-sample TOST p_lo");
    assert_approx_eq(o.t_upper, -5.656_854_249_492_39, 1e-10, 1e-10, "One-sample TOST t_hi");
    assert_approx_eq(o.p_upper, 0.000_384_490_774_505_389, 1e-10, 1e-10, "One-sample TOST p_hi");
    assert_approx_eq(o.df, 7.0, 1e-12, 0.0, "One-sample TOST df");
    assert_approx_eq(o.p_tost, 0.000_384_490_774_505_389, 1e-10, 1e-10, "One-sample TOST p_tost");
    assert_approx_eq(10.0 + o.ci_tost.0, 9.966_033_062_084_99, 1e-10, 1e-10, "One-sample TOST mean ci90 lo");
    assert_approx_eq(10.0 + o.ci_tost.1, 10.233_966_937_915, 1e-10, 1e-10, "One-sample TOST mean ci90 hi");
    assert_eq!(o.decision, TostDecision::Equivalent);
}

#[test]
fn d1_oracle_bootstrap_bca_and_percentile() {
    use curvebook_doc::{BootstrapCiMethod, BootstrapCiSpec, DescriptiveSpec, TwoGroupMethod, TwoGroupSpec};
    use curvebook_math::rng::DeterministicRng;
    use curvebook_stats::bootstrap::{
        bca_adjusted_quantiles, bca_jackknife_acceleration, bootstrap_ci_one_sample, bootstrap_ci_two_sample, sample_mean_stat,
        two_group_mean_diff_stat,
    };

    // 1. Exact deterministic BCa math vs mpmath (dps = 30, tol = 1e-12; Efron 1987).
    let x = [1.2, 1.5, 2.1, 2.8, 3.4, 5.0, 7.2, 12.5, 18.0, 31.4];
    let theta_hat = sample_mean_stat(&x).unwrap();
    assert_approx_eq(theta_hat, 8.51, 1e-12, 1e-12, "skewed sample theta_hat");

    let mut jack = Vec::with_capacity(x.len());
    for skip in 0..x.len() {
        let sub: Vec<f64> = x.iter().enumerate().filter_map(|(i, &v)| (i != skip).then_some(v)).collect();
        jack.push(sample_mean_stat(&sub).unwrap());
    }
    let accel = bca_jackknife_acceleration(&jack).unwrap();
    assert_approx_eq(accel, 0.078_167_712_878_558_81, 1e-12, 1e-12, "mpmath exact jackknife acceleration a");

    // Case A: prop_less = 10/20 = 0.5
    let case_a = bca_adjusted_quantiles(0.5, accel, ConfidenceLevel::DEFAULT_95).unwrap();
    assert_approx_eq(case_a.z0, 0.0, 1e-12, 1e-12, "BCa Case A z0");
    assert_approx_eq(case_a.alpha1, 0.044_605_116_410_466_26, 1e-12, 1e-12, "BCa Case A alpha1");
    assert_approx_eq(case_a.alpha2, 0.989_681_754_402_134_2, 1e-12, 1e-12, "BCa Case A alpha2");

    // Case B: prop_less = 13/20 = 0.65
    let case_b = bca_adjusted_quantiles(0.65, accel, ConfidenceLevel::DEFAULT_95).unwrap();
    assert_approx_eq(case_b.z0, 0.385_320_466_407_567_6, 1e-12, 1e-12, "BCa Case B z0");
    assert_approx_eq(case_b.alpha1, 0.154_636_735_272_730_7, 1e-12, 1e-12, "BCa Case B alpha1");
    assert_approx_eq(case_b.alpha2, 0.999_437_156_408_063_3, 1e-12, 1e-12, "BCa Case B alpha2");

    // 2. Monte Carlo cross-check vs R 4.5.2 boot::boot.ci (B = 9999, documented MC tol ~0.15 for skewed n=10).
    let perc_x = bootstrap_ci_one_sample(
        &x,
        ConfidenceLevel::DEFAULT_95,
        BootstrapCiSpec { method: BootstrapCiMethod::Percentile, resamples: 9_999, seed: 2026 },
        sample_mean_stat,
    )
    .unwrap();
    assert_approx_eq(perc_x.lower, 3.53, 0.15, 0.15, "R boot.ci percentile lower");
    assert_approx_eq(perc_x.upper, 14.91, 0.15, 0.15, "R boot.ci percentile upper");

    let bca_x = bootstrap_ci_one_sample(
        &x,
        ConfidenceLevel::DEFAULT_95,
        BootstrapCiSpec { method: BootstrapCiMethod::Bca, resamples: 9_999, seed: 2026 },
        sample_mean_stat,
    )
    .unwrap();
    assert_approx_eq(bca_x.lower, 4.205_136_613_669_6, 0.15, 0.15, "R boot.ci BCa lower");
    assert_approx_eq(bca_x.upper, 16.942_942_731_065_5, 0.25, 0.25, "R boot.ci BCa upper");
    assert!(bca_x.lower > perc_x.lower && bca_x.upper > perc_x.upper, "BCa shifts right-skewed CI upward");

    // 3. Monte Carlo cross-check vs SciPy 1.18.1 scipy.stats.bootstrap on two-group difference (diff = 3.23, tol ~0.08).
    let g1 = [10.1, 11.3, 9.8, 12.4, 10.9, 11.7, 10.2, 13.0, 9.5, 11.8];
    let g2 = [12.5, 14.1, 13.2, 15.8, 14.0, 13.9, 16.2, 14.7, 13.5, 15.1];
    let perc_2g = bootstrap_ci_two_sample(
        &g2,
        &g1,
        ConfidenceLevel::DEFAULT_95,
        BootstrapCiSpec { method: BootstrapCiMethod::Percentile, resamples: 9_999, seed: 2026 },
        two_group_mean_diff_stat,
    )
    .unwrap();
    assert_approx_eq(perc_2g.estimate, 3.23, 1e-12, 1e-12, "two-group diff");
    assert_approx_eq(perc_2g.lower, 2.26, 0.08, 0.08, "SciPy bootstrap percentile lower");
    assert_approx_eq(perc_2g.upper, 4.20, 0.08, 0.08, "SciPy bootstrap percentile upper");

    let bca_2g = bootstrap_ci_two_sample(
        &g2,
        &g1,
        ConfidenceLevel::DEFAULT_95,
        BootstrapCiSpec { method: BootstrapCiMethod::Bca, resamples: 9_999, seed: 2026 },
        two_group_mean_diff_stat,
    )
    .unwrap();
    assert_approx_eq(bca_2g.lower, 2.27, 0.08, 0.08, "SciPy bootstrap BCa lower");
    assert_approx_eq(bca_2g.upper, 4.21, 0.08, 0.08, "SciPy bootstrap BCa upper");

    // 4. Seeded coverage simulation on normal N(10, 2^2) and skewed LogNormal(0, 0.6^2) data.
    let mut rng = DeterministicRng::from_seed(0x5232_3635_434F_5631);
    let trials = 120_usize;
    let n_sim = 25_usize;
    let mut covered_norm = 0_usize;
    let mut covered_skew = 0_usize;
    let true_skew_mean = (0.5 * 0.6_f64 * 0.6_f64).exp();
    for t in 0..trials {
        let norm_sample: Vec<f64> = (0..n_sim).map(|_| rng.normal(10.0, 2.0).unwrap()).collect();
        let ci_n = bootstrap_ci_one_sample(
            &norm_sample,
            ConfidenceLevel::DEFAULT_95,
            BootstrapCiSpec { method: BootstrapCiMethod::Bca, resamples: 400, seed: 1000 + t as u64 },
            sample_mean_stat,
        )
        .unwrap();
        if ci_n.lower <= 10.0 && 10.0 <= ci_n.upper {
            covered_norm += 1;
        }

        let skew_sample: Vec<f64> = (0..n_sim).map(|_| rng.normal(0.0, 0.6).unwrap().exp()).collect();
        let ci_s = bootstrap_ci_one_sample(
            &skew_sample,
            ConfidenceLevel::DEFAULT_95,
            BootstrapCiSpec { method: BootstrapCiMethod::Bca, resamples: 400, seed: 2000 + t as u64 },
            sample_mean_stat,
        )
        .unwrap();
        if ci_s.lower <= true_skew_mean && true_skew_mean <= ci_s.upper {
            covered_skew += 1;
        }
    }
    let cov_norm = (covered_norm as f64) / (trials as f64);
    let cov_skew = (covered_skew as f64) / (trials as f64);
    assert!((0.86..=0.99).contains(&cov_norm), "unexpected normal BCa 95% coverage: {cov_norm:.3}");
    assert!((0.84..=0.99).contains(&cov_skew), "unexpected skewed BCa 95% coverage: {cov_skew:.3}");

    // 5. End-to-end ResultSheet wiring on TwoGroupComparison and DescriptiveStats.
    let col_sheet = col_sheet("boot-d1", &[("G2", &g2), ("G1", &g1)]);
    let boot_spec = BootstrapCiSpec { method: BootstrapCiMethod::Bca, resamples: 500, seed: 77 };
    let res_tg = run_kind(
        &col_sheet,
        AnalysisKind::TwoGroupComparison(TwoGroupSpec { method: TwoGroupMethod::WelchT, bootstrap_ci: Some(boot_spec), ..TwoGroupSpec::default() }),
    )
    .unwrap();
    let boot_tab = res_tg.tabs.iter().find(|t| t.id == "bootstrap-ci").expect("bootstrap-ci tab");
    assert_eq!(boot_tab.row_labels.len(), 4, "mean diff, median diff, Hedges g, Cliff's delta");
    assert_approx_eq(scalar(&res_tg, "BootstrapResamples"), 500.0, 1e-12, 1e-12, "two-group resamples scalar");
    assert_approx_eq(scalar(&res_tg, "BootstrapSeed"), 77.0, 1e-12, 1e-12, "two-group seed scalar");
    assert!(scalar(&res_tg, "BootstrapMeanDiffLower") < scalar(&res_tg, "BootstrapMeanDiffUpper"));
    assert!(scalar(&res_tg, "BootstrapHedgesGLower") < scalar(&res_tg, "BootstrapHedgesGUpper"));
    assert!(scalar(&res_tg, "BootstrapCliffsDeltaLower") <= scalar(&res_tg, "BootstrapCliffsDeltaUpper"));

    let res_desc =
        run_kind(&col_sheet, AnalysisKind::DescriptiveStats(DescriptiveSpec { bootstrap_ci: Some(boot_spec), ..DescriptiveSpec::default() }))
            .unwrap();
    let desc_tab = res_desc.tabs.iter().find(|t| t.id == "desc-summary").expect("desc-summary tab");
    assert!(desc_tab.row_labels.iter().any(|l| l.contains("Bootstrap CI of Median (BCa)")));
    assert!(desc_tab.row_labels.iter().any(|l| l == "Bootstrap resamples (B)"));
    assert!(desc_tab.row_labels.iter().any(|l| l == "Bootstrap seed"));
    assert!(
        crate::common::scalar_ds(&res_desc, "BootstrapMedianLower", Some(0)) <= crate::common::scalar_ds(&res_desc, "BootstrapMedianUpper", Some(0))
    );
}

#[test]
fn d1_jzs_bayes_factors_match_mpmath_and_rouder_oracles() {
    use curvebook_doc::{BayesFactorSpec, TwoGroupMethod, TwoGroupSpec};
    use curvebook_stats::two_group::{
        JZS_DEFAULT_PRIOR_SCALE_R, JZS_ROBUSTNESS_GRID_R, JZS_ULTRAWIDE_PRIOR_SCALE_R, JZS_WIDE_PRIOR_SCALE_R, jzs_robustness_curve,
        jzs_t_bayes_factor,
    };

    // 1. Verified 30-digit mpmath.quad log-space + Rouder et al. (2009) oracle cases.
    // Recommended tolerance: 1e-7 relative on BF10/BF01, 1e-7 absolute on log10(BF10).
    type JzsCase = (&'static str, f64, f64, f64, f64, f64, f64, Option<f64>);
    let cases: [JzsCase; 9] = [
        (
            "t=0 N=20 df=19 medium",
            0.0,
            20.0,
            19.0,
            JZS_DEFAULT_PRIOR_SCALE_R,
            0.232_326_294_376_465_1,
            4.304_291_094_918_36,
            Some(-0.633_901_634_554_661),
        ),
        (
            "t=2 N=20 df=19 medium",
            2.0,
            20.0,
            19.0,
            JZS_DEFAULT_PRIOR_SCALE_R,
            1.205_772_601_585_995,
            0.829_343_774_012_334_6,
            Some(0.081_265_411_296_457_01),
        ),
        (
            "t=2 N=20 df=19 wide",
            2.0,
            20.0,
            19.0,
            JZS_WIDE_PRIOR_SCALE_R,
            0.983_150_655_075_492_5,
            1.017_138_110_865_841,
            Some(-0.007_379_927_076_659_895),
        ),
        (
            "t=2 N=20 df=19 ultrawide",
            2.0,
            20.0,
            19.0,
            JZS_ULTRAWIDE_PRIOR_SCALE_R,
            0.761_034_378_159_029_1,
            1.314_001_086_809_032,
            Some(-0.118_595_724_428_457_7),
        ),
        ("Rouder 2009 p.231 t=2.03 N=80 df=79 r=1", 2.03, 80.0, 79.0, JZS_WIDE_PRIOR_SCALE_R, 0.642_076_488_071_957_2, 1.557_446_844_071_217, None),
        (
            "Two-sample n1=15 n2=25 t=3.2",
            3.2,
            9.375,
            38.0,
            JZS_DEFAULT_PRIOR_SCALE_R,
            13.544_858_532_112_56,
            0.073_828_751_893_507_74,
            Some(1.131_774_473_448_646),
        ),
        (
            "Large |t|=25 N=30 df=29",
            25.0,
            30.0,
            29.0,
            JZS_DEFAULT_PRIOR_SCALE_R,
            9.948_959_258_879_715e17,
            1.0 / 9.948_959_258_879_715e17,
            Some(17.997_777_652_427_57),
        ),
        (
            "Extreme |t|=50 N=50 df=49",
            50.0,
            50.0,
            49.0,
            JZS_DEFAULT_PRIOR_SCALE_R,
            1.294_824_185_171_517e40,
            1.0 / 1.294_824_185_171_517e40,
            Some(40.112_210_802_708_01),
        ),
        ("Small df=1 t=1.5 N=2", 1.5, 2.0, 1.0, JZS_DEFAULT_PRIOR_SCALE_R, 0.891_287_699_519_621, 1.121_972_176_367_936, None),
    ];

    for (label, t, n_eff, df, r, exp_bf10, exp_bf01, exp_log10) in cases {
        let got = jzs_t_bayes_factor(t, n_eff, df, r).unwrap();
        assert_approx_eq(got.bf10, exp_bf10, 0.0, 1e-7, &format!("{label} BF10"));
        assert_approx_eq(got.bf01, exp_bf01, 0.0, 1e-7, &format!("{label} BF01"));
        if let Some(l10) = exp_log10 {
            assert_approx_eq(got.log10_bf10, l10, 1e-7, 0.0, &format!("{label} log10(BF10)"));
        }
        // Symmetry in sign of t.
        let neg = jzs_t_bayes_factor(-t, n_eff, df, r).unwrap();
        assert_approx_eq(neg.log_bf10, got.log_bf10, 1e-12, 1e-12, &format!("{label} symmetry"));
    }

    // Check explicit log_BF10 values for extreme |t| cases.
    let big25 = jzs_t_bayes_factor(25.0, 30.0, 29.0, JZS_DEFAULT_PRIOR_SCALE_R).unwrap();
    assert_approx_eq(big25.log_bf10, 41.441_414_529_501_1, 1e-7, 1e-7, "t=25 log_BF10");
    let big50 = jzs_t_bayes_factor(50.0, 50.0, 49.0, JZS_DEFAULT_PRIOR_SCALE_R).unwrap();
    assert_approx_eq(big50.log_bf10, 92.361_778_641_350_2, 1e-7, 1e-7, "t=50 log_BF10");

    // 2. Robustness curve spans [0.1, 2.0], includes presets and custom r in ascending order.
    let curve = jzs_robustness_curve(2.0, 20.0, 19.0, 0.6).unwrap();
    assert_eq!(curve.len(), JZS_ROBUSTNESS_GRID_R.len() + 1);
    assert_approx_eq(curve[0].prior_scale_r, 0.1, 1e-12, 0.0, "robustness min r");
    assert_approx_eq(curve[curve.len() - 1].prior_scale_r, 2.0, 1e-12, 0.0, "robustness max r");
    assert!(curve.windows(2).all(|w| w[0].prior_scale_r < w[1].prior_scale_r));
    assert!(curve.iter().any(|p| (p.prior_scale_r - 0.6).abs() < 1e-12));

    // 3. ResultSheet end-to-end for pooled unpaired, paired, and one-sample t-tests.
    let two_group_sheet = col_sheet(
        "bf-two-group",
        &[("A", &[10.1, 10.4, 9.9, 10.2, 10.0, 10.3, 9.8, 10.1]), ("B", &[10.6, 11.1, 10.8, 10.9, 11.2, 10.7, 11.0, 10.8])],
    );
    let pooled = run_kind(
        &two_group_sheet,
        AnalysisKind::TwoGroupComparison(TwoGroupSpec {
            method: TwoGroupMethod::UnpairedT,
            bayes_factor: Some(BayesFactorSpec::default()),
            ..TwoGroupSpec::default()
        }),
    )
    .unwrap();
    let t_val = scalar(&pooled, "t");
    let exp_pooled = jzs_t_bayes_factor(t_val, 4.0, 14.0, JZS_DEFAULT_PRIOR_SCALE_R).unwrap();
    assert_approx_eq(scalar(&pooled, "BF10"), exp_pooled.bf10, 0.0, 1e-7, "sheet pooled BF10");
    assert_approx_eq(scalar(&pooled, "BF01"), exp_pooled.bf01, 0.0, 1e-7, "sheet pooled BF01");
    assert_approx_eq(scalar(&pooled, "Log10BF10"), exp_pooled.log10_bf10, 1e-7, 0.0, "sheet pooled log10(BF10)");
    assert_approx_eq(scalar(&pooled, "BayesFactorPriorScaleR"), JZS_DEFAULT_PRIOR_SCALE_R, 1e-12, 0.0, "sheet prior r");
    assert!(pooled.tabs.iter().any(|tab| tab.id == "bayes-factor-robustness"));

    let paired = run_kind(
        &two_group_sheet,
        AnalysisKind::TwoGroupComparison(TwoGroupSpec {
            method: TwoGroupMethod::PairedT,
            bayes_factor: Some(BayesFactorSpec { prior_scale_r: 1.0 }),
            ..TwoGroupSpec::default()
        }),
    )
    .unwrap();
    let exp_paired = jzs_t_bayes_factor(scalar(&paired, "t"), 8.0, 7.0, 1.0).unwrap();
    assert_approx_eq(scalar(&paired, "BF10"), exp_paired.bf10, 0.0, 1e-7, "sheet paired BF10");

    let one_sample = run_kind(
        &two_group_sheet,
        AnalysisKind::TwoGroupComparison(TwoGroupSpec {
            method: TwoGroupMethod::OneSampleT { hypothetical: 10.0 },
            bayes_factor: Some(BayesFactorSpec::default()),
            ..TwoGroupSpec::default()
        }),
    )
    .unwrap();
    let exp_one = jzs_t_bayes_factor(scalar(&one_sample, "t"), 8.0, 7.0, JZS_DEFAULT_PRIOR_SCALE_R).unwrap();
    assert_approx_eq(scalar(&one_sample, "BF10"), exp_one.bf10, 0.0, 1e-7, "sheet one-sample BF10");

    // 4. Degenerate & unsupported cases return typed errors.
    assert!(matches!(
        jzs_t_bayes_factor(1.0, 10.0, 0.5, JZS_DEFAULT_PRIOR_SCALE_R),
        Err(StatsError::InvalidParameter { name: "bayes_factor_df", .. })
    ));
    assert!(matches!(
        jzs_t_bayes_factor(1.0, 0.0, 9.0, JZS_DEFAULT_PRIOR_SCALE_R),
        Err(StatsError::InvalidParameter { name: "bayes_factor_effective_n", .. })
    ));
    assert!(matches!(jzs_t_bayes_factor(1.0, 10.0, 9.0, 0.0), Err(StatsError::InvalidParameter { name: "bayes_factor.prior_scale_r", .. })));
    assert!(matches!(jzs_t_bayes_factor(1.0, 10.0, 9.0, -0.5), Err(StatsError::InvalidParameter { name: "bayes_factor.prior_scale_r", .. })));
    assert!(matches!(jzs_t_bayes_factor(1.0, 10.0, 9.0, f64::NAN), Err(StatsError::InvalidParameter { name: "bayes_factor.prior_scale_r", .. })));
    assert!(matches!(
        jzs_t_bayes_factor(f64::INFINITY, 10.0, 9.0, JZS_DEFAULT_PRIOR_SCALE_R),
        Err(StatsError::InvalidParameter { name: "bayes_factor_t", .. })
    ));
    assert!(matches!(
        run_kind(
            &two_group_sheet,
            AnalysisKind::TwoGroupComparison(TwoGroupSpec {
                method: TwoGroupMethod::WelchT,
                bayes_factor: Some(BayesFactorSpec::default()),
                ..TwoGroupSpec::default()
            }),
        ),
        Err(StatsError::InvalidParameter { name: "bayes_factor_unsupported_for_welch_t", .. })
    ));
    let zero_var_sheet = col_sheet("bf-zero-var", &[("A", &[5.0, 5.0, 5.0, 5.0]), ("B", &[5.0, 5.0, 5.0, 5.0])]);
    assert!(matches!(
        run_kind(
            &zero_var_sheet,
            AnalysisKind::TwoGroupComparison(TwoGroupSpec {
                method: TwoGroupMethod::UnpairedT,
                bayes_factor: Some(BayesFactorSpec::default()),
                ..TwoGroupSpec::default()
            }),
        ),
        Err(StatsError::ZeroVariance { .. })
    ));
}
