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
//! - **Open-source black-box statistical reference (`D1`):** Loaded from
//!   `crates/stats/tests/oracles/reference_*.json` (backed by R `stats`, `survival`,
//!   `nlme`, `MASS`, Python `scipy`, `statsmodels`, and `mpmath`).

use crate::common::{
    cell_ci_finite, cell_num, col_sheet, col_sheet_cells, grouped_sheet, mv_num_sheet, run_kind, run_kind_sel, scalar, survival_sheet, tab_by_id,
};
use curvebook_doc::{
    AnalysisKind, Cell, ColumnDesignHint, ConfidenceLevel, ContingencyMethod, ContingencySpec, CoxTieMethod, DataSheet, DescriptiveSpec,
    FactorialAnovaSpec, FactorialComparisonFamilyMode, GlmFamily, GlmSpec, LinearRegressionSpec, MultipleVariablesTable, MultiplicityMethod,
    MultiplicitySpec, MultivariateSpec, NestedAnalysisSpec, NestedTable, OneWayAnovaSpec, OneWayMethod, RepeatedMeasuresDesign, ResultCell,
    ResultTabKind, RocCiMethod, RocSpec, SubcolumnMode, SumOfSquaresType, SummarizedPoint, SurvivalAnalysisSpec, SurvivalObservation, SurvivalStatus,
    TableArchetype, TwoGroupSpec,
};
use curvebook_math::DenseMatrix;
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
    all_offline_anova_benchmarks, all_offline_linear_regression_benchmarks, all_offline_univariate_benchmarks, load_corpus_anova_all,
    load_corpus_linear_all, load_corpus_univariate_all, require_or_resolve_nist_strd_dir,
};
use curvebook_testkit::oracle::CaseFile;
use curvebook_testkit::{assert_approx_eq, assert_lre_at_least, oracle_univariate_f64};

fn ref_desc_oracles() -> &'static CaseFile {
    static ORACLES: std::sync::LazyLock<CaseFile> = std::sync::LazyLock::new(|| {
        CaseFile::from_json_str("reference_descriptive_two_group.json", include_str!("../oracles/reference_descriptive_two_group.json"))
            .expect("valid reference_descriptive_two_group.json")
    });
    &ORACLES
}

fn ref_anova_oracles() -> &'static CaseFile {
    static ORACLES: std::sync::LazyLock<CaseFile> = std::sync::LazyLock::new(|| {
        CaseFile::from_json_str("reference_anova_posthoc.json", include_str!("../oracles/reference_anova_posthoc.json"))
            .expect("valid reference_anova_posthoc.json")
    });
    &ORACLES
}

fn ref_cat_surv_glm_oracles() -> &'static CaseFile {
    static ORACLES: std::sync::LazyLock<CaseFile> = std::sync::LazyLock::new(|| {
        CaseFile::from_json_str("reference_categorical_survival_glm.json", include_str!("../oracles/reference_categorical_survival_glm.json"))
            .expect("valid reference_categorical_survival_glm.json")
    });
    &ORACLES
}

fn ref_tost_boot_oracles() -> &'static CaseFile {
    static ORACLES: std::sync::LazyLock<CaseFile> = std::sync::LazyLock::new(|| {
        CaseFile::from_json_str("reference_tost_bootstrap.json", include_str!("../oracles/reference_tost_bootstrap.json"))
            .expect("valid reference_tost_bootstrap.json")
    });
    &ORACLES
}

fn ref_nb2_dfbetas_oracles() -> &'static CaseFile {
    static ORACLES: std::sync::LazyLock<CaseFile> = std::sync::LazyLock::new(|| {
        CaseFile::from_json_str("reference_nb2_dfbetas_r461.json", include_str!("../oracles/reference_nb2_dfbetas_r461.json"))
            .expect("valid reference_nb2_dfbetas_r461.json")
    });
    &ORACLES
}

fn ref_python_exact_oracles() -> &'static CaseFile {
    static ORACLES: std::sync::LazyLock<CaseFile> = std::sync::LazyLock::new(|| {
        CaseFile::from_json_str("reference_python_and_exact_oracles.json", include_str!("../oracles/reference_python_and_exact_oracles.json"))
            .expect("valid reference_python_and_exact_oracles.json")
    });
    &ORACLES
}

/// The cached NIST StRD corpus (`corpus/nist-strd`, gitignored, `cargo xtask corpus --fetch`), or
/// `None` when it is absent so offline runs still exercise the embedded benchmarks.
/// Fails closed on incomplete directories or when `CURVEBOOK_REQUIRE_CORPUS` is enabled.
fn require_corpus_dir() -> Option<std::path::PathBuf> {
    require_or_resolve_nist_strd_dir("curvebook-stats::d1_reference_oracles")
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
    let oracles = ref_desc_oracles();
    let vals = [2.0, 4.0, 4.0, 8.0, 16.0, 32.0];
    let s = summarize_column("Sample", &vals, 2, conf_95(), Some(90.0)).unwrap();
    assert_eq!(s.n, 6);
    assert_eq!(s.excluded_count, 2);

    let vals10 = [2.0, 4.0, 6.0, 8.0, 10.0, 12.0, 14.0, 16.0, 18.0, 20.0];
    let s10 = summarize_column("Sample10", &vals10, 0, conf_95(), Some(90.0)).unwrap();

    let seq: Vec<f64> = (1..=10).map(|v| v as f64).collect();
    let mci = exact_binomial_median_ci(&seq, conf_95()).unwrap();
    assert_eq!(mci.lower_rank_1based, 2);
    assert_eq!(mci.upper_rank_1based, 9);

    let pts = [
        SummarizedPoint { mean: 10.0, sd: 2.0, n: 5.0, ss_within: 16.0, df_within: 4.0 },
        SummarizedPoint { mean: 14.0, sd: 3.0, n: 5.0, ss_within: 36.0, df_within: 4.0 },
    ];
    let pooled = summarize_pre_summarized_points("Pooled", &pts, conf_95()).unwrap();

    let x7 = [1.5, 2.2, 3.7, 5.1, 8.9, 13.4, 21.0];
    let t6_inputs: [(&str, &[f64], f64); 3] = [("X7_80", &x7, 80.0), ("X10_75", &vals10, 75.0), ("X10_95", &vals10, 95.0)];
    let mut t6_lo = Vec::new();
    let mut t6_hi = Vec::new();
    for (name, v, p_hi) in t6_inputs {
        let st = summarize_column(name, v, 0, conf_95(), Some(p_hi)).unwrap();
        t6_lo.push(st.custom_lower_percentile.unwrap().1);
        t6_hi.push(st.custom_upper_percentile.unwrap().1);
    }

    oracles.assert_case(
        "descriptive_quantiles_ratios_median_ci",
        &[
            ("min", s.min.into()),
            ("max", s.max.into()),
            ("sum", s.sum.into()),
            ("mean", s.mean.into()),
            ("median", s.median.into()),
            ("q1", s.q1.into()),
            ("q3", s.q3.into()),
            ("iqr", s.iqr.into()),
            ("p90_n6", s.custom_upper_percentile.unwrap().1.into()),
            ("p10_n6", s.custom_lower_percentile.unwrap().1.into()),
            ("p10_n10", s10.custom_lower_percentile.unwrap().1.into()),
            ("p90_n10", s10.custom_upper_percentile.unwrap().1.into()),
            ("geom_mean", s.geometric_mean.unwrap().into()),
            ("harm_mean", s.harmonic_mean.unwrap().into()),
            ("rms", s.quadratic_mean.into()),
            ("mci_lo", mci.lower.into()),
            ("mci_hi", mci.upper.into()),
            ("mci_conf", mci.actual_confidence_percent.into()),
            ("pooled_n", pooled.total_n.into()),
            ("pooled_mean", pooled.mean.into()),
            ("pooled_sd", pooled.sd.unwrap().into()),
            ("type6_lo", t6_lo.into()),
            ("type6_hi", t6_hi.into()),
        ],
    );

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

    let x7 = [1.5, 2.2, 3.7, 5.1, 8.9, 13.4, 21.0];
    let x10 = [2.0, 4.0, 6.0, 8.0, 10.0, 12.0, 14.0, 16.0, 18.0, 20.0];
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
    let oracles = ref_desc_oracles();
    let skewed_25 = [0.1, 0.1, 0.1, 0.2, 0.2, 0.2, 0.3, 0.4, 0.5, 0.5, 0.6, 0.7, 0.8, 1.0, 1.1, 1.3, 1.5, 1.8, 2.1, 2.5, 3.0, 3.5, 4.0, 5.0, 6.0];
    let sw_r = shapiro_wilk(&skewed_25, 0.05).unwrap();
    assert!(!sw_r.passed);

    let x_norm = [10.2, 9.8, 10.5, 11.1, 9.4, 10.0, 10.7, 9.9, 10.3, 10.1, 9.6, 10.8];
    let sw_n = shapiro_wilk(&x_norm, 0.05).unwrap();
    assert!(sw_n.passed);

    let small_samples: [&[f64]; 5] = [&[1.0, 2.0, 3.0], &[1.0, 1.0, 2.0], &[1.0, 1.5, 10.0], &[1.0, 2.0, 3.0, 10.0], &[1.0, 2.0, 3.0, 4.0, 20.0]];
    let small_sw: Vec<_> = small_samples.iter().map(|s| shapiro_wilk(s, 0.05).unwrap()).collect();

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

    let mut with_two_outliers = x_norm.to_vec();
    with_two_outliers.push(35.0);
    with_two_outliers.push(42.0);
    let g_single = grubbs_outliers(&with_two_outliers, 0.05, false).unwrap();
    assert_eq!(g_single.outliers.len(), 1);
    assert_approx_eq(g_single.outliers[0].value, 42.0, 1e-12, 0.0, "single Grubbs flags max outlier");

    let g_iter = grubbs_outliers(&with_two_outliers, 0.05, true).unwrap();
    assert_eq!(g_iter.outliers.len(), 2);
    assert_eq!(g_iter.cleaned_values.len(), x_norm.len());

    let r_res = rout_outliers(&with_two_outliers, 1.0).unwrap();
    assert_eq!(r_res.outliers.len(), 2);

    oracles.assert_case(
        "normality_shapiro_wilk",
        &[
            ("skew25_w", sw_r.statistic.into()),
            ("skew25_p", sw_r.p_value.into()),
            ("norm12_w", sw_n.statistic.into()),
            ("norm12_p", sw_n.p_value.into()),
            ("small_w", small_sw.iter().map(|r| r.statistic).collect::<Vec<_>>().into()),
            ("small_p", small_sw.iter().map(|r| r.p_value).collect::<Vec<_>>().into()),
        ],
    );
    oracles.assert_case(
        "rout_cauchy_irls_r_mirror",
        &[
            ("rout_center", r_res.robust_center.into()),
            ("rout_rsdr", r_res.rsdr.into()),
            ("rout_t0", r_res.outliers[0].score.into()),
            ("rout_p0", r_res.outliers[0].threshold_or_p.into()),
            ("rout_t1", r_res.outliers[1].score.into()),
            ("rout_p1", r_res.outliers[1].threshold_or_p.into()),
        ],
    );
}

// ============================================================================
// 3. One-Sample & Two-Group Parametric Tests, Effect Sizes & Bland-Altman
// ============================================================================

#[test]
fn oracle_one_sample_and_two_group_parametric_r_reference() {
    let oracles = ref_desc_oracles();
    let x_norm = [10.2, 9.8, 10.5, 11.1, 9.4, 10.0, 10.7, 9.9, 10.3, 10.1, 9.6, 10.8];
    let t1 = one_sample_t_test(&x_norm, 9.75, true, conf_95()).unwrap();
    let t1_one = one_sample_t_test(&x_norm, 9.75, false, conf_95()).unwrap();
    assert_approx_eq(t1_one.p_value, 0.5 * t1.p_value, 1e-12, 1e-12, "1-tailed p");

    let w1 = one_sample_wilcoxon(&x_norm, 9.75, true, conf_95()).unwrap();

    let g_a = [23.1, 25.4, 21.8, 24.0, 26.2, 22.7];
    let g_b = [18.5, 20.1, 17.9, 21.3, 19.2, 18.8, 20.6];

    let ut = unpaired_t_test(&g_a, &g_b, true, conf_95()).unwrap();
    let d_ci = ut.effect_sizes.cohens_d_ci.unwrap();
    let wt = welch_t_test(&g_a, &g_b, true, conf_95()).unwrap();
    let ft = f_test_variances(&g_a, &g_b).unwrap();
    let lev_bf = levene_variance_test(&[&g_a, &g_b], true).unwrap();

    let pre = [120.0, 132.0, 118.0, 140.0, 125.0, 135.0, 128.0, 144.0];
    let post = [112.0, 124.0, 115.0, 129.0, 121.0, 126.0, 120.0, 133.0];
    let pt = paired_t_test(&pre, &post, true, conf_95()).unwrap();
    let rp = ratio_paired_t_test(&pre, &post, true, conf_95()).unwrap();
    let rci = rp.geometric_mean_ratio_ci.unwrap();

    oracles.assert_case(
        "one_sample_and_two_group_parametric",
        &[
            ("t1_t", t1.t_statistic.into()),
            ("t1_df", t1.df.into()),
            ("t1_p", t1.p_value.into()),
            ("t1_disc", t1.discrepancy.into()),
            ("t1_ci_lo", t1.ci.0.into()),
            ("t1_ci_hi", t1.ci.1.into()),
            ("w1_v", w1.w_plus.into()),
            ("w1_p", w1.p_value.into()),
            ("ut_diff", ut.difference.into()),
            ("ut_t", ut.t_statistic.into()),
            ("ut_df", ut.df.into()),
            ("ut_p", ut.p_value.into()),
            ("ut_ci_lo", ut.ci.0.into()),
            ("ut_ci_hi", ut.ci.1.into()),
            ("ut_d", ut.effect_sizes.cohens_d.into()),
            ("ut_g", ut.effect_sizes.hedges_g.into()),
            ("ut_d_ci_lo", d_ci.0.into()),
            ("ut_d_ci_hi", d_ci.1.into()),
            ("wt_t", wt.t_statistic.into()),
            ("wt_df", wt.df.into()),
            ("wt_p", wt.p_value.into()),
            ("wt_ci_lo", wt.ci.0.into()),
            ("wt_ci_hi", wt.ci.1.into()),
            ("ft_f", ft.f_statistic.into()),
            ("ft_p", ft.p_value.into()),
            ("lev_f", lev_bf.f_statistic.into()),
            ("lev_p", lev_bf.p_value.into()),
            ("pt_diff", pt.mean_of_differences.into()),
            ("pt_t", pt.t_statistic.into()),
            ("pt_p", pt.p_value.into()),
            ("pt_ci_lo", pt.ci.0.into()),
            ("pt_ci_hi", pt.ci.1.into()),
            ("rp_t", rp.t_statistic.into()),
            ("rp_p", rp.p_value.into()),
            ("rp_geom", rp.geometric_mean_ratio.unwrap().into()),
            ("rp_ci_lo", rci.0.into()),
            ("rp_ci_hi", rci.1.into()),
        ],
    );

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
    let oracles = ref_desc_oracles();
    let g_a = [23.1, 25.4, 21.8, 24.0, 26.2, 22.7];
    let g_b = [18.5, 20.1, 17.9, 21.3, 19.2, 18.8, 20.6];
    let mw_ex = mann_whitney_u(&g_a, &g_b, true, conf_95()).unwrap();
    assert!(mw_ex.exact_p_used, "n=13 untied should use exact DP");
    let hl_ci = mw_ex.hodges_lehmann_ci.unwrap();

    let t_a = [4.0, 5.0, 5.0, 7.0, 8.0, 9.0, 10.0, 10.0, 12.0, 14.0];
    let t_b = [2.0, 3.0, 5.0, 5.0, 6.0, 7.0, 7.0, 8.0, 11.0];
    let mw_tie_asymp = mann_whitney_u_with_method(&t_a, &t_b, true, conf_95(), MannWhitneyPMethod::Asymptotic).unwrap();
    assert!(!mw_tie_asymp.exact_p_used, "explicit Asymptotic mode uses tie-/continuity-corrected normal");
    let mw_tie_exact = mann_whitney_u(&t_a, &t_b, true, conf_95()).unwrap();
    assert!(mw_tie_exact.exact_p_used, "default Auto uses exact Streitberg-Rohmel DP at N = 19");

    let xa = [10.1, 11.3, 12.5, 14.2, 15.8, 17.1, 18.9, 20.6];
    let xb = [9.0, 10.1, 11.1, 12.6, 14.0, 15.1, 16.7, 18.2];
    let wm_ex = wilcoxon_matched_pairs(&xa, &xb, true, conf_95(), false).unwrap();
    assert!(wm_ex.exact_p_used);

    let p1 = [10.0, 12.0, 15.0, 14.0, 18.0, 20.0, 22.0, 19.0, 16.0, 15.0, 25.0, 28.0];
    let p2 = [8.0, 12.0, 11.0, 12.0, 14.0, 16.0, 22.0, 15.0, 13.0, 12.0, 19.0, 21.0];
    let wm_tie = wilcoxon_matched_pairs(&p1, &p2, true, conf_95(), false).unwrap();
    assert!(!wm_tie.exact_p_used);
    assert_eq!(wm_tie.n_pairs, 12);
    assert_eq!(wm_tie.n_effective, 10);

    let wm_pratt = wilcoxon_matched_pairs(&p1, &p2, true, conf_95(), true).unwrap();
    assert_eq!(wm_pratt.n_effective, 12);

    let ks = ks_two_sample(&g_a, &g_b).unwrap();
    assert!(ks.exact_p_used);

    oracles.assert_case(
        "nonparametric_mann_whitney_wilcoxon_ks",
        &[
            ("mw_ex_u_min", mw_ex.u_min.into()),
            ("mw_ex_u_a", mw_ex.u_a.into()),
            ("mw_ex_p", mw_ex.p_value.into()),
            ("mw_ex_hl", mw_ex.hodges_lehmann_diff.into()),
            ("mw_ex_hl_lo", hl_ci.0.into()),
            ("mw_ex_hl_hi", hl_ci.1.into()),
            ("mw_ex_cliff", mw_ex.cliffs_delta.into()),
            ("mw_tie_u_a", mw_tie_asymp.u_a.into()),
            ("mw_tie_asymp_p", mw_tie_asymp.p_value.into()),
            ("mw_tie_hl", mw_tie_asymp.hodges_lehmann_diff.into()),
            ("mw_tie_exact_p", mw_tie_exact.p_value.into()),
            ("wm_ex_wplus", wm_ex.w_plus.into()),
            ("wm_ex_wminus", wm_ex.w_minus.into()),
            ("wm_ex_p", wm_ex.p_value.into()),
            ("wm_tie_wplus", wm_tie.w_plus.into()),
            ("wm_tie_p", wm_tie.p_value.into()),
            ("wm_pratt_wplus", wm_pratt.w_plus.into()),
            ("ks_d", ks.d_statistic.into()),
            ("ks_p", ks.p_value.into()),
        ],
    );
}

#[test]
fn issue_71_mann_whitney_exact_dp_untied_and_tied_oracles() {
    use curvebook_doc::analysis::AlternativeHypothesis;
    use curvebook_stats::two_group::mann_whitney_u_with_alternative;

    let oracles = ref_desc_oracles();
    struct MwInput {
        prefix: &'static str,
        a: Vec<f64>,
        b: Vec<f64>,
        exact: bool,
        has_u_a: bool,
        alt1: Option<AlternativeHypothesis>,
        check_swap: bool,
    }
    let cases = [
        MwInput {
            prefix: "n45",
            a: (0..23).map(|i| (2 * i + 1) as f64).collect(),
            b: (1..=8).map(|i| (2 * i) as f64).chain((23..=36).map(|i| (2 * i) as f64)).collect(),
            exact: true,
            has_u_a: true,
            alt1: Some(AlternativeHypothesis::Less),
            check_swap: true,
        },
        MwInput {
            prefix: "n108",
            a: (0..46).map(|i| (2 * i + 1) as f64).collect(),
            b: (1..=25).map(|i| (2 * i) as f64).chain((46..=82).map(|i| (2 * i) as f64)).collect(),
            exact: true,
            has_u_a: true,
            alt1: None,
            check_swap: false,
        },
        MwInput {
            prefix: "n19",
            a: vec![4.0, 5.0, 5.0, 7.0, 8.0, 9.0, 10.0, 10.0, 12.0, 14.0],
            b: vec![2.0, 3.0, 5.0, 5.0, 6.0, 7.0, 7.0, 8.0, 11.0],
            exact: true,
            has_u_a: false,
            alt1: Some(AlternativeHypothesis::Greater),
            check_swap: true,
        },
        MwInput {
            prefix: "n20_heavy",
            a: vec![0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 5.0],
            b: vec![0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 2.0, 3.0],
            exact: true,
            has_u_a: false,
            alt1: Some(AlternativeHypothesis::Less),
            check_swap: false,
        },
        MwInput {
            prefix: "n20_skew",
            a: vec![0.0, 0.0, 10.0, 20.0, 30.0],
            b: vec![0.0; 15],
            exact: true,
            has_u_a: false,
            alt1: Some(AlternativeHypothesis::Greater),
            check_swap: true,
        },
        MwInput {
            prefix: "n24_skew",
            a: vec![0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 2.0, 3.0, 4.0],
            b: vec![0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.5],
            exact: true,
            has_u_a: false,
            alt1: Some(AlternativeHypothesis::Greater),
            check_swap: false,
        },
        MwInput {
            prefix: "n24_asym",
            a: vec![1.0, 1.0, 1.0, 2.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0, 10.0],
            b: vec![1.0, 1.0, 1.0, 1.0, 1.0, 2.0, 2.0, 2.0, 3.0, 4.0, 5.0],
            exact: true,
            has_u_a: false,
            alt1: Some(AlternativeHypothesis::Greater),
            check_swap: false,
        },
        MwInput {
            prefix: "n60",
            a: (0..25).map(|i| (i % 6) as f64).collect(),
            b: (0..35).map(|i| ((i % 6) + usize::from(i % 3 == 0)) as f64).collect(),
            exact: true,
            has_u_a: false,
            alt1: Some(AlternativeHypothesis::Less),
            check_swap: false,
        },
        MwInput {
            prefix: "n200",
            a: (0..95).map(|i| (2 * i + 1) as f64).collect(),
            b: (1..=40).map(|i| (2 * i) as f64).chain((95..=159).map(|i| (2 * i) as f64)).collect(),
            exact: true,
            has_u_a: true,
            alt1: Some(AlternativeHypothesis::Less),
            check_swap: false,
        },
        MwInput {
            prefix: "n120",
            a: (0..50).map(|i| (i % 8) as f64).collect(),
            b: (0..70).map(|i| ((i % 8) + usize::from(i % 4 == 0)) as f64).collect(),
            exact: true,
            has_u_a: false,
            alt1: Some(AlternativeHypothesis::Less),
            check_swap: false,
        },
        MwInput {
            prefix: "n260",
            a: (0..130).map(|i| i as f64).collect(),
            b: (0..130).map(|i| i as f64 + 15.0).collect(),
            exact: false,
            has_u_a: true,
            alt1: None,
            check_swap: false,
        },
    ];
    let mut owned: Vec<(String, f64)> = Vec::new();
    for c in &cases {
        let mw2 = mann_whitney_u(&c.a, &c.b, true, conf_95()).unwrap();
        assert_eq!(mw2.exact_p_used, c.exact, "{}", c.prefix);
        if c.has_u_a {
            owned.push((format!("{}_u_a", c.prefix), mw2.u_a));
        }
        owned.push((format!("{}_p2", c.prefix), mw2.p_value));
        if let Some(alt) = c.alt1 {
            let mw1 = mann_whitney_u_with_alternative(&c.a, &c.b, alt, conf_95(), MannWhitneyPMethod::Auto).unwrap();
            assert_eq!(mw1.exact_p_used, c.exact, "{} 1-tail exact flag", c.prefix);
            owned.push((format!("{}_p1", c.prefix), mw1.p_value));
            if c.check_swap {
                let flipped = match alt {
                    AlternativeHypothesis::Greater => AlternativeHypothesis::Less,
                    AlternativeHypothesis::Less => AlternativeHypothesis::Greater,
                    AlternativeHypothesis::TwoSided => AlternativeHypothesis::TwoSided,
                };
                assert_approx_eq(
                    mann_whitney_u_with_alternative(&c.b, &c.a, flipped, conf_95(), MannWhitneyPMethod::Auto).unwrap().p_value,
                    mw1.p_value,
                    1e-13,
                    1e-13,
                    &format!("{} swap 1-tail", c.prefix),
                );
            }
        }
        if c.check_swap {
            assert_approx_eq(
                mann_whitney_u(&c.b, &c.a, true, conf_95()).unwrap().p_value,
                mw2.p_value,
                1e-13,
                1e-13,
                &format!("{} swap 2-tail", c.prefix),
            );
        }
    }
    let refs: Vec<(&str, curvebook_testkit::oracle::ActualValue)> = owned.iter().map(|(k, v)| (k.as_str(), (*v).into())).collect();
    oracles.assert_case("issue_71_mann_whitney_exact_dp_and_asymptotic", &refs);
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
    let oracles = ref_anova_oracles();
    let ctrl = [6.2, 6.5, 6.8, 7.1, 6.4];
    let low = [7.9, 8.3, 8.0, 8.6, 8.2, 8.5];
    let high = [9.4, 9.8, 9.1, 9.6];
    let mid = [7.0, 7.3, 6.9, 7.4, 7.2];

    let ow = ordinary_one_way_anova(&[("Ctrl", &ctrl), ("Low", &low), ("High", &high), ("Mid", &mid)], conf_95()).unwrap();
    let g_inputs: Vec<GroupComparisonInput> = ow
        .group_labels
        .iter()
        .enumerate()
        .map(|(i, l)| GroupComparisonInput { index: i, label: l.clone(), n: ow.group_n[i] as f64, mean: ow.group_means[i], sd: ow.group_sds[i] })
        .collect();
    let uv = unequal_variance_one_way_anova(&g_inputs).unwrap();
    let eff = compute_anova_effect_sizes(ow.ss_between, ow.ss_within, ow.ss_total, 3.0, 16.0, conf_95());
    let e_ci = eff.eta_squared_ci.unwrap();
    let f_ci = eff.cohens_f_ci.unwrap();
    assert!(variance_homogeneity_tests(&[&ctrl, &low, &high, &mid]).unwrap().brown_forsythe_p > 0.1);

    let blocks = vec![
        vec![10.2, 12.1, 14.5, 13.8],
        vec![11.0, 12.8, 15.1, 14.2],
        vec![9.5, 11.4, 13.9, 12.7],
        vec![12.1, 13.5, 16.0, 15.4],
        vec![10.8, 12.0, 14.2, 13.6],
        vec![11.4, 13.1, 15.6, 14.9],
    ];
    let rm = rm_one_way_anova(&blocks).unwrap();

    oracles.assert_case(
        "unbalanced_one_way_welch_bf_rm_sphericity",
        &[
            ("ss_between", ow.ss_between.into()),
            ("ss_within", ow.ss_within.into()),
            ("f_stat", ow.f_statistic.into()),
            ("p_val", ow.p_value.into()),
            ("bartlett_chi2", ow.variance_tests.bartlett_chi2.into()),
            ("bartlett_p", ow.variance_tests.bartlett_p.into()),
            ("welch_w", uv.welch_w.into()),
            ("welch_df2", uv.welch_df2.into()),
            ("welch_p", uv.welch_p.into()),
            ("bf_f_star", uv.brown_forsythe_f_star.into()),
            ("bf_df2", uv.brown_forsythe_df2.into()),
            ("bf_p", uv.brown_forsythe_p.into()),
            ("omega_sq", eff.omega_squared.into()),
            ("eta_sq", eff.eta_squared.into()),
            ("cohens_f", eff.cohens_f.into()),
            ("eta_ci_lo", e_ci.0.into()),
            ("eta_ci_hi", e_ci.1.into()),
            ("f_ci_lo", f_ci.0.into()),
            ("f_ci_hi", f_ci.1.into()),
            ("rm_ss_trt", rm.ss_treatment.into()),
            ("rm_ss_subj", rm.ss_subjects.into()),
            ("rm_ss_res", rm.ss_residual.into()),
            ("rm_f", rm.f_treatment.into()),
            ("rm_p", rm.p_uncorrected.into()),
            ("mauchly_w", rm.sphericity.mauchly_w.into()),
            ("mauchly_chi2", rm.sphericity.mauchly_chi2.into()),
            ("mauchly_p", rm.sphericity.mauchly_p.into()),
            ("gg_eps", rm.sphericity.greenhouse_geisser_eps.into()),
            ("hf_eps", rm.sphericity.huynh_feldt_eps.into()),
        ],
    );
}

// ============================================================================
// 6. Kruskal-Wallis + Dunn + Friedman (with Ties & Exact Kendall's W)
// ============================================================================

#[test]
fn oracle_kruskal_wallis_dunn_and_friedman_with_ties() {
    let oracles = ref_anova_oracles();
    let g1 = [12.1, 14.3, 14.3, 15.0, 16.2];
    let g2 = [18.5, 19.0, 19.0, 21.4, 22.0];
    let g3 = [15.0, 16.8, 17.2, 18.5, 20.1];
    let kw_asymp = kruskal_wallis_test_with_method(&[&g1, &g2, &g3], KruskalWallisPMethod::Asymptotic).unwrap();
    assert!(!kw_asymp.exact_p_used, "Asymptotic mode must use chi-square approximation");
    let kw = kruskal_wallis_test(&[&g1, &g2, &g3]).unwrap();
    assert!(kw.exact_p_used, "default Auto uses exact conditional permutation DP at (5,5,5)");
    assert_approx_eq(kw.h_statistic, kw_asymp.h_statistic, 1e-12, 1e-12, "KW exact H == asymp H");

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

    let fr_blocks = vec![
        vec![5.1, 6.2, 7.4, 8.0],
        vec![4.8, 5.5, 6.9, 7.1],
        vec![6.0, 6.0, 7.8, 8.5],
        vec![5.3, 6.1, 6.1, 7.9],
        vec![4.5, 5.8, 7.0, 7.6],
        vec![5.9, 6.4, 7.2, 8.1],
    ];
    let fr = friedman_test(&fr_blocks).unwrap();
    assert_approx_eq(fr.kendalls_w, fr.q_statistic / (6.0 * 3.0), 1e-12, 0.0, "Kendall W");

    oracles.assert_case(
        "kruskal_wallis_friedman_with_ties",
        &[
            ("kw_h", kw_asymp.h_statistic.into()),
            ("kw_df", kw_asymp.df.into()),
            ("kw_asymp_p", kw_asymp.p_value.into()),
            ("kw_exact_p", kw.p_value.into()),
            ("friedman_q", fr.q_statistic.into()),
            ("friedman_df", fr.df.into()),
            ("friedman_p", fr.p_value.into()),
        ],
    );
    oracles.assert_case(
        "dunn_rank_sum_ties_r_mirror",
        &[
            ("dunn_se0", dunn_bonf[0].se_diff.into()),
            ("dunn_z", dunn_bonf.iter().map(|r| r.statistic).collect::<Vec<_>>().into()),
            ("dunn_raw_p", dunn_bonf.iter().map(|r| r.raw_p).collect::<Vec<_>>().into()),
            ("dunn_bonf_p", dunn_bonf.iter().map(|r| r.adjusted_p_or_q).collect::<Vec<_>>().into()),
            ("dunn_sidak_0", dunn_sidak[0].adjusted_p_or_q.into()),
            ("dunn_sidak_1", dunn_sidak[1].adjusted_p_or_q.into()),
        ],
    );
}

#[test]
fn issue_72_kruskal_wallis_exact_permutation_and_dunn_oracles() {
    let oracles = ref_anova_oracles();
    struct KwInput {
        prefix: &'static str,
        groups: Vec<Vec<f64>>,
        exact: bool,
        has_h: bool,
        check_perm: bool,
    }
    let cases = [
        KwInput {
            prefix: "k2_n14",
            groups: vec![vec![1.0, 3.0, 5.0, 7.0, 9.0, 11.0], vec![2.0, 4.0, 6.0, 8.0, 10.0, 12.0, 14.0, 16.0]],
            exact: true,
            has_h: false,
            check_perm: false,
        },
        KwInput {
            prefix: "kw333a",
            groups: vec![vec![1.0, 2.0, 3.0], vec![4.0, 5.0, 6.0], vec![7.0, 8.0, 9.0]],
            exact: true,
            has_h: true,
            check_perm: false,
        },
        KwInput {
            prefix: "kw333b",
            groups: vec![vec![1.0, 2.0, 5.0], vec![3.0, 4.0, 6.0], vec![7.0, 8.0, 9.0]],
            exact: true,
            has_h: true,
            check_perm: false,
        },
        KwInput {
            prefix: "kw555_tie",
            groups: vec![vec![0.0, 0.0, 0.0, 1.0, 2.0], vec![0.0, 0.0, 1.0, 2.0, 3.0], vec![0.0, 1.0, 2.0, 3.0, 4.0]],
            exact: true,
            has_h: false,
            check_perm: true,
        },
        KwInput {
            prefix: "kw399",
            groups: vec![
                vec![1.0, 2.0, 5.0],
                vec![3.0, 4.0, 6.0, 8.0, 10.0, 12.0, 14.0, 16.0, 18.0],
                vec![7.0, 9.0, 11.0, 13.0, 15.0, 17.0, 19.0, 20.0, 21.0],
            ],
            exact: true,
            has_h: false,
            check_perm: true,
        },
        KwInput {
            prefix: "kw3444",
            groups: vec![vec![1.0, 2.0, 4.0], vec![3.0, 5.0, 7.0, 8.0], vec![6.0, 9.0, 10.0, 12.0], vec![11.0, 13.0, 14.0, 15.0]],
            exact: true,
            has_h: false,
            check_perm: true,
        },
        KwInput {
            prefix: "kw4444_tie",
            groups: vec![vec![1.0, 2.0, 2.0, 4.0], vec![2.0, 3.0, 5.0, 6.0], vec![5.0, 7.0, 8.0, 8.0], vec![8.0, 9.0, 10.0, 11.0]],
            exact: true,
            has_h: false,
            check_perm: false,
        },
        KwInput {
            prefix: "kw5x3_max",
            groups: vec![vec![1.0, 2.0, 3.0], vec![4.0, 5.0, 6.0], vec![7.0, 8.0, 9.0], vec![10.0, 11.0, 12.0], vec![13.0, 14.0, 15.0]],
            exact: true,
            has_h: true,
            check_perm: false,
        },
        KwInput {
            prefix: "kw5x3_115",
            groups: vec![vec![1.0, 2.0, 5.0], vec![3.0, 4.0, 8.0], vec![6.0, 7.0, 11.0], vec![9.0, 10.0, 13.0], vec![12.0, 14.0, 15.0]],
            exact: true,
            has_h: true,
            check_perm: false,
        },
        KwInput {
            prefix: "kw30",
            groups: vec![
                (1..=10).map(f64::from).collect(),
                (0..10).map(|i| (3 + 2 * i) as f64).collect(),
                (0..10).map(|i| (6 + 2 * i) as f64).collect(),
            ],
            exact: false,
            has_h: true,
            check_perm: false,
        },
    ];
    let mut owned: Vec<(String, f64)> = Vec::new();
    for c in &cases {
        let slices: Vec<&[f64]> = c.groups.iter().map(Vec::as_slice).collect();
        let kw = kruskal_wallis_test(&slices).unwrap();
        assert_eq!(kw.exact_p_used, c.exact, "{}", c.prefix);
        if c.has_h {
            owned.push((format!("{}_h", c.prefix), kw.h_statistic));
        }
        owned.push((format!("{}_p", c.prefix), kw.p_value));
        if c.check_perm {
            let mut rot = slices.clone();
            rot.rotate_left(1);
            assert_approx_eq(kw.p_value, kruskal_wallis_test(&rot).unwrap().p_value, 1e-13, 1e-13, &format!("{} perm invariance", c.prefix));
        }
    }
    let at2 = [1.0, 2.0, 2.0, 5.0, 7.0];
    let bt2 = [2.0, 4.0, 5.0, 8.0, 9.0, 10.0];
    let kw2_t = kruskal_wallis_test(&[&at2, &bt2]).unwrap();
    assert!(kw2_t.exact_p_used);
    assert_approx_eq(kw2_t.p_value, mann_whitney_u(&at2, &bt2, true, conf_95()).unwrap().p_value, 1e-12, 1e-12, "k=2 tied KW == exact MW");

    let d0 = [1.0, 2.0, 2.0];
    let d1 = [2.0, 4.0, 5.0, 6.0, 7.0];
    let d2 = [7.0, 8.0, 9.0, 10.0];
    let kw_d = kruskal_wallis_test(&[&d0, &d1, &d2]).unwrap();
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
    owned.push(("dunn_se_02".into(), dunn[1].se_diff));
    owned.push(("dunn_z_02".into(), dunn[1].statistic));
    owned.push(("dunn_raw_p_02".into(), dunn[1].raw_p));
    owned.push(("dunn_bonf_p_02".into(), dunn[1].adjusted_p_or_q));
    let refs: Vec<(&str, curvebook_testkit::oracle::ActualValue)> = owned.iter().map(|(k, v)| (k.as_str(), (*v).into())).collect();
    oracles.assert_case("issue_72_kruskal_wallis_exact_and_dunn", &refs);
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

    let oracles = ref_anova_oracles();
    let res1 = fit_factorial_anova(&tw_obs, 2, SumOfSquaresType::TypeI).unwrap();
    assert!(res1.unbalanced);
    let res3 = fit_factorial_anova(&tw_obs, 2, SumOfSquaresType::TypeIII).unwrap();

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
    let th1 = fit_factorial_anova(&th_obs, 3, SumOfSquaresType::TypeI).unwrap();

    oracles.assert_case(
        "two_way_and_three_way_anova_type_i_iii",
        &[
            ("tw_ss_resid", res1.ss_residual.into()),
            ("tw_t1_ss", res1.terms.iter().map(|t| t.ss).collect::<Vec<_>>().into()),
            ("tw_t3_ss", res3.terms.iter().map(|t| t.ss).collect::<Vec<_>>().into()),
            ("tw_t3_f_a", res3.terms[0].f_statistic.unwrap().into()),
            ("tw_t3_f_b", res3.terms[1].f_statistic.unwrap().into()),
            ("th_df_resid", th3.df_residual.into()),
            ("th_ss_resid", th3.ss_residual.into()),
            ("th_t3_ss", th3.terms.iter().map(|t| t.ss).collect::<Vec<_>>().into()),
            ("th_t1_a", th1.terms[0].ss.into()),
            ("th_t1_abc", th1.terms[6].ss.into()),
        ],
    );
}

#[test]
fn oracle_rm_two_way_reml_mixed_and_nested_anova() {
    let oracles = ref_anova_oracles();
    let rm2_data = vec![
        vec![vec![10.1, 11.2, 13.0, 12.5], vec![12.0, 13.4, 15.2, 14.8], vec![14.1, 15.0, 16.8, 16.2]],
        vec![vec![11.0, 12.0, 13.9, 13.1], vec![12.9, 14.1, 16.0, 15.5], vec![15.0, 15.9, 17.7, 17.0]],
        vec![vec![9.4, 10.6, 12.2, 11.8], vec![11.3, 12.6, 14.5, 14.0], vec![13.2, 14.3, 16.1, 15.4]],
        vec![vec![10.6, 11.7, 13.4, 12.9], vec![12.4, 13.8, 15.7, 15.1], vec![14.5, 15.5, 17.2, 16.7]],
        vec![vec![11.5, 12.6, 14.2, 13.8], vec![13.5, 14.7, 16.6, 16.0], vec![15.4, 16.4, 18.1, 17.5]],
    ];
    let (rm_both, _) = fit_rm_two_way_anova(&rm2_data, "Dose", "Time", RepeatedMeasuresDesign::BothFactorsMatched).unwrap();
    let (rm_col, _) = fit_rm_two_way_anova(&rm2_data, "Dose", "Time", RepeatedMeasuresDesign::ColumnFactorMatched).unwrap();
    let (rm_row, _) = fit_rm_two_way_anova(&rm2_data, "Dose", "Time", RepeatedMeasuresDesign::RowFactorMatched).unwrap();

    let y_reml = vec![10.1, 10.4, 9.9, 12.2, 12.5, 11.9, 12.1, 8.8, 9.1, 14.2, 14.5, 14.0, 16.1, 15.8, 16.4, 13.0, 13.3, 12.7, 13.1];
    let c_reml = vec![0, 0, 0, 1, 1, 1, 1, 2, 2, 3, 3, 3, 4, 4, 4, 5, 5, 5, 5];
    let mut x_raw = vec![0.0_f64; y_reml.len() * 2];
    for i in 0..y_reml.len() {
        x_raw[i * 2] = 1.0;
        x_raw[i * 2 + 1] = if i < 9 { 1.0 } else { -1.0 };
    }
    let x_mat = DenseMatrix::from_row_major(y_reml.len(), 2, x_raw).unwrap();
    let reml = fit_random_intercept_reml(&x_mat, &y_reml, &c_reml, &[("Group", 1, 1)]).unwrap();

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
    assert!(nb.t_nested.is_some());
    assert_approx_eq(nb.t_nested.unwrap().powi(2), nb.f_among_groups, 1e-12, 1e-12, "nested t^2 == F");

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

    oracles.assert_case(
        "rm_two_way_reml_nested",
        &[
            ("rm2_both_f", rm_both.terms[0..3].iter().map(|t| t.f_statistic.unwrap()).collect::<Vec<_>>().into()),
            ("rm2_col_f", rm_col.terms[0..3].iter().map(|t| t.f_statistic.unwrap()).collect::<Vec<_>>().into()),
            ("rm2_row_f", rm_row.terms[0..3].iter().map(|t| t.f_statistic.unwrap()).collect::<Vec<_>>().into()),
            ("reml_s2_rand", reml.sigma2_random.into()),
            ("reml_s2_err", reml.sigma2_error.into()),
            ("reml_f", reml.fixed_terms[0].f_statistic.unwrap().into()),
            ("nb_ss_grp", nb.ss_groups.into()),
            ("nb_ss_sub", nb.ss_subclusters.into()),
            ("nb_ss_err", nb.ss_error.into()),
            ("nb_f", nb.f_among_groups.into()),
            ("nb_var_sub", nb.variance_subclusters.into()),
            ("nb_var_err", nb.variance_error.into()),
            ("nu_var_sub", nu.variance_subclusters.into()),
            ("nu_var_err", nu.variance_error.into()),
            ("nu_f", nu.f_among_groups.into()),
        ],
    );
}

// ============================================================================
// 8. Multiplicity: Tukey, Dunnett (Exact Multivariate-t), Sidak, Holm, BKY FDR
// ============================================================================

#[test]
fn oracle_multiplicity_tukey_dunnett_sidak_holm_bky_fdr() {
    let oracles = ref_anova_oracles();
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

    let tukey = compare_groups_with_procedure(&inputs, ow.ms_within, ow.df_within, MultiplicityProcedure::TukeyKramer, 0.05, true).unwrap();
    assert_eq!(tukey.len(), 6);
    let mid_ctrl_ci = tukey[2].ci.unwrap();
    let (lo, hi) = if mid_ctrl_ci.0.abs() > mid_ctrl_ci.1.abs() { (-mid_ctrl_ci.1, -mid_ctrl_ci.0) } else { mid_ctrl_ci };

    let dunnett =
        compare_groups_with_procedure(&inputs, ow.ms_within, ow.df_within, MultiplicityProcedure::Dunnett { control_column: 0 }, 0.05, true).unwrap();
    assert_eq!(dunnett.len(), 3);
    assert!(dunnett[1].adjusted_p_or_q < 1e-8);

    let raw = [0.001, 0.008, 0.039, 0.041, 0.25];
    oracles.assert_case(
        "multiplicity_tukey_dunnett_and_padjust",
        &[
            ("tukey_diff0", tukey[0].mean_diff.abs().into()),
            ("tukey_p0", tukey[0].adjusted_p_or_q.into()),
            ("tukey_p1", tukey[1].adjusted_p_or_q.into()),
            ("tukey_p2", tukey[2].adjusted_p_or_q.into()),
            ("tukey_ci_lo", lo.into()),
            ("tukey_ci_hi", hi.into()),
            ("tukey_p3", tukey[3].adjusted_p_or_q.into()),
            ("tukey_p4", tukey[4].adjusted_p_or_q.into()),
            ("tukey_p5", tukey[5].adjusted_p_or_q.into()),
            ("dunnett_t0", dunnett[0].statistic.abs().into()),
            ("dunnett_p0", dunnett[0].adjusted_p_or_q.into()),
            ("dunnett_t1", dunnett[1].statistic.abs().into()),
            ("dunnett_t2", dunnett[2].statistic.abs().into()),
            ("dunnett_p2", dunnett[2].adjusted_p_or_q.into()),
            ("padj_bonf1", adjust_bonferroni(&raw)[1].into()),
            ("padj_sidak1", adjust_sidak(&raw)[1].into()),
            ("padj_holm1", adjust_holm_bonferroni(&raw)[1].into()),
            ("padj_hs1", adjust_holm_sidak(&raw)[1].into()),
            ("padj_bh2", adjust_benjamini_hochberg(&raw)[2].into()),
            ("padj_by0", adjust_benjamini_yekutieli(&raw)[0].into()),
        ],
    );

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

    let tr = linear_trend_test(&[inputs[0].clone(), inputs[1].clone(), inputs[2].clone()], ow.ms_within, ow.df_within).unwrap();
    assert!(tr.slope_estimate > 1.0 && tr.f_statistic > 100.0 && tr.p_value < 1e-8);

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

    let oracles = ref_anova_oracles();
    let raw_cases: [&[f64]; 7] = [
        &[0.01, 0.02, 0.04, 0.05],
        &[0.01, 0.015, 0.05],
        &[0.005, 0.011, 0.025, 0.030, 0.045, 0.20, 0.50],
        &[0.01, 0.01, 0.04, 0.04, 0.04, 0.25],
        &[0.0, 0.0, 0.012, 0.5, 1.0, 1.0],
        &[0.037],
        &[0.421, 0.0031, 0.019, 0.019, 0.87, 0.0004, 0.048, 0.132, 0.0082, 0.61],
    ];
    let mut owned: Vec<(String, Vec<f64>)> = Vec::new();
    for (ci, raw) in raw_cases.iter().enumerate() {
        let holm = adjust_holm_bonferroni(raw);
        let hoch = adjust_hochberg(raw);
        let homm = adjust_hommel(raw);
        let bonf = adjust_bonferroni(raw);
        let bh = adjust_benjamini_hochberg(raw);
        let by = adjust_benjamini_yekutieli(raw);
        for i in 0..raw.len() {
            assert!(homm[i] >= raw[i] - 1e-15);
            assert!(homm[i] <= hoch[i] + 1e-15);
            assert!(hoch[i] <= holm[i] + 1e-15);
            assert!(holm[i] <= bonf[i] + 1e-15);
            assert!(bonf[i] <= 1.0);
        }
        let ps_hoch = analyze_pvalue_stack(raw, PValueStackMethod::Hochberg, 0.05).unwrap();
        let ps_homm = analyze_pvalue_stack(raw, PValueStackMethod::Hommel, 0.05).unwrap();
        for i in 0..raw.len() {
            assert_approx_eq(ps_hoch.rows[i].adjusted_p_or_q, hoch[i], 1e-12, 1e-12, &format!("c{ci} ps_hoch[{i}]"));
            assert_approx_eq(ps_homm.rows[i].adjusted_p_or_q, homm[i], 1e-12, 1e-12, &format!("c{ci} ps_homm[{i}]"));
        }
        owned.push((format!("c{ci}_holm"), holm));
        owned.push((format!("c{ci}_hochberg"), hoch));
        owned.push((format!("c{ci}_hommel"), homm));
        owned.push((format!("c{ci}_bonferroni"), bonf));
        owned.push((format!("c{ci}_bh"), bh));
        owned.push((format!("c{ci}_by"), by));
    }
    let refs: Vec<(&str, curvebook_testkit::oracle::ActualValue)> = owned.iter().map(|(k, v)| (k.as_str(), v.clone().into())).collect();
    oracles.assert_case("standard_seven_padjust_procedures", &refs);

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
    let oracles = ref_cat_surv_glm_oracles();
    let m2 = vec![vec![14, 6], vec![5, 15]];
    let f_2x2 = fisher_exact_2x2(14, 6, 5, 15).unwrap();
    let c_no_yates = analyze_contingency(&m2, false, conf_95()).unwrap();
    assert_approx_eq(c_no_yates.fisher_exact_p.unwrap(), f_2x2, 1e-12, 1e-12, "Fisher via contingency");
    let c_yates = analyze_contingency(&m2, true, conf_95()).unwrap();

    let m3_mod = vec![vec![8, 3, 2], vec![3, 9, 3], vec![2, 2, 9]];
    let p_mc_mod = fisher_exact_rxc(&m3_mod).unwrap();
    let m3x3 = vec![vec![10, 4, 2], vec![3, 12, 5], vec![1, 3, 14]];
    assert!(fisher_exact_rxc(&m3x3).unwrap() < 0.0005);

    let ca_counts = vec![vec![12, 18, 28, 35], vec![38, 32, 22, 15]];
    let (ca_z, ca_p) = cochran_armitage_trend(&ca_counts).unwrap();

    let (mc_chi2, mc_p) = mcnemar_test(18, 5).unwrap();
    let wil = wilson_score_ci(18, 25, conf_95());
    let cp = clopper_pearson_ci(18, 25, conf_95()).unwrap();

    let ratios = analyze_2x2_ratios(14, 6, 5, 15, conf_95()).unwrap();
    let rd_ci = ratios.rd_newcombe_ci.unwrap();
    let bp_ci = baptista_pike_or_ci(14, 6, 5, 15, conf_95()).unwrap();

    let k_mat = vec![vec![20, 3, 1], vec![2, 18, 2], vec![0, 3, 16]];
    let ku = cohens_kappa(&k_mat, KappaWeighting::Unweighted, conf_95()).unwrap();
    let kq = cohens_kappa(&k_mat, KappaWeighting::Quadratic, conf_95()).unwrap();

    let f_mat = vec![vec![4, 0, 0], vec![3, 1, 0], vec![0, 4, 0], vec![0, 1, 3], vec![0, 0, 4], vec![2, 2, 0]];
    let fk = fleiss_kappa(&f_mat, conf_95()).unwrap();
    let rr_ci = koopman_rr_ci(14, 6, 5, 15, conf_95()).unwrap();

    oracles.assert_case(
        "contingency_fisher_chi2_mcnemar_kappa_ratios_koopman",
        &[
            ("fisher_2x2", f_2x2.into()),
            ("chi2_no_yates", c_no_yates.chi_square.into()),
            ("chi2_no_yates_p", c_no_yates.chi_square_p.into()),
            ("chi2_yates", c_yates.chi_square.into()),
            ("chi2_yates_p", c_yates.chi_square_p.into()),
            ("fisher_3x3_mod", p_mc_mod.into()),
            ("ca_abs_z", ca_z.abs().into()),
            ("ca_chi2", (ca_z * ca_z).into()),
            ("ca_p", ca_p.into()),
            ("mcnemar_chi2", mc_chi2.into()),
            ("mcnemar_p", mc_p.into()),
            ("wilson_lo", wil.0.into()),
            ("wilson_hi", wil.1.into()),
            ("cp_lo", cp.0.into()),
            ("cp_hi", cp.1.into()),
            ("or", ratios.odds_ratio.unwrap().into()),
            ("rr", ratios.relative_risk.unwrap().into()),
            ("rd", ratios.risk_difference.into()),
            ("rd_ci_lo", rd_ci.0.into()),
            ("rd_ci_hi", rd_ci.1.into()),
            ("bp_lo", bp_ci.0.into()),
            ("bp_hi", bp_ci.1.into()),
            ("kappa_u", ku.kappa.into()),
            ("kappa_q", kq.kappa.into()),
            ("fleiss_kappa", fk.kappa.into()),
            ("koopman_lo", rr_ci.0.into()),
            ("koopman_hi", rr_ci.1.into()),
        ],
    );
}

#[test]
fn oracle_koopman_rr_ci_exact_score() {
    let oracles = ref_cat_surv_glm_oracles();
    let cid = "contingency_fisher_chi2_mcnemar_kappa_ratios_koopman";
    let rr_ci = koopman_rr_ci(14, 6, 5, 15, conf_95()).unwrap();
    oracles.assert_assertion(cid, "koopman_lo", rr_ci.0);
    oracles.assert_assertion(cid, "koopman_hi", rr_ci.1);
}

#[test]
fn oracle_roc_curve_auc_delong_and_hanley_mcneil() {
    let oracles = ref_cat_surv_glm_oracles();
    let ctrl_a = [1.2, 1.8, 2.1, 2.5, 2.9, 3.3, 3.6, 4.1];
    let case_a = [2.7, 3.4, 3.9, 4.4, 4.8, 5.2, 5.9, 6.3, 6.8, 7.4];
    let ctrl_b = [2.0, 2.5, 2.2, 3.1, 2.8, 3.5, 3.4, 4.3];
    let case_b = [2.5, 3.0, 3.2, 3.8, 4.0, 4.5, 4.9, 5.1, 5.6, 6.0];

    let roc_dl = roc_curve_analysis(&ctrl_a, &case_a, RocCiMethod::DeLong, conf_95()).unwrap();
    let roc_hm = roc_curve_analysis(&ctrl_a, &case_a, RocCiMethod::HanleyMcNeil, conf_95()).unwrap();
    assert_approx_eq(roc_hm.auc, roc_dl.auc, 1e-12, 0.0, "HM AUC == DeLong AUC");
    let roc_b = roc_curve_analysis(&ctrl_b, &case_b, RocCiMethod::DeLong, conf_95()).unwrap();
    let paired_cmp = compare_roc_delong_paired(&roc_dl, &roc_b).unwrap();
    assert!(paired_cmp.correlated);

    oracles.assert_case(
        "roc_delong_and_hanley_mcneil",
        &[
            ("auc_a", roc_dl.auc.into()),
            ("dl_se", roc_dl.se.into()),
            ("dl_ci_lo", roc_dl.ci.0.into()),
            ("dl_ci_hi", roc_dl.ci.1.into()),
            ("hm_se", roc_hm.se.into()),
            ("hm_ci_lo", roc_hm.ci.0.into()),
            ("auc_b", roc_b.auc.into()),
            ("paired_diff", paired_cmp.auc_diff.into()),
            ("paired_se", paired_cmp.se_diff.into()),
            ("paired_z", paired_cmp.z_statistic.into()),
            ("paired_p", paired_cmp.p_value.into()),
        ],
    );

    let unp_cmp = compare_roc_unpaired(&roc_dl, &roc_b);
    assert!(!unp_cmp.correlated && unp_cmp.se_diff > paired_cmp.se_diff);
}

#[test]
fn oracle_roc_curve_newcombe_score_ci() {
    let oracles = ref_python_exact_oracles();
    let ctrl_a = [1.2, 1.8, 2.1, 2.5, 2.9, 3.3, 3.6, 4.1];
    let case_a = [2.7, 3.4, 3.9, 4.4, 4.8, 5.2, 5.9, 6.3, 6.8, 7.4];

    let nc_95 = roc_curve_analysis(&ctrl_a, &case_a, RocCiMethod::Newcombe, conf_95()).unwrap();
    let nc_99 = roc_curve_analysis(&ctrl_a, &case_a, RocCiMethod::Newcombe, ConfidenceLevel::new(99.0).unwrap()).unwrap();

    let ctrl_50: Vec<f64> = (0..50).map(f64::from).collect();
    let mut case_50 = vec![100.0; 45];
    case_50.extend(std::iter::repeat_n(-1.0, 5));
    let nc_50 = roc_curve_analysis(&ctrl_50, &case_50, RocCiMethod::Newcombe, conf_95()).unwrap();

    let ctrl_10: Vec<f64> = (0..10).map(f64::from).collect();
    let mut case_10 = vec![100.0; 8];
    case_10.extend(std::iter::repeat_n(-1.0, 2));
    let nc_10 = roc_curve_analysis(&ctrl_10, &case_10, RocCiMethod::Newcombe, conf_95()).unwrap();

    let ctrl_20: Vec<f64> = (0..20).map(f64::from).collect();
    let case_5 = [100.0, 100.0, 100.0, 100.0, -1.0];
    let nc_asym = roc_curve_analysis(&ctrl_20, &case_5, RocCiMethod::Newcombe, conf_95()).unwrap();

    let (sep_c, sep_k) = ([1.0, 2.0, 3.0, 4.0, 5.0], [10.0, 20.0, 30.0, 40.0, 50.0]);
    let nc_sep = roc_curve_analysis(&sep_c, &sep_k, RocCiMethod::Newcombe, conf_95()).unwrap();
    let nc_rev = roc_curve_analysis(&sep_k, &sep_c, RocCiMethod::Newcombe, conf_95()).unwrap();

    let nc_tied = roc_curve_analysis(&[5.0; 5], &[5.0; 5], RocCiMethod::Newcombe, conf_95()).unwrap();
    let nc_ties = roc_curve_analysis(&[1.0, 1.0, 1.0, 2.0, 2.0, 2.0], &[1.0, 2.0, 2.0, 2.0, 3.0, 3.0], RocCiMethod::Newcombe, conf_95()).unwrap();

    let c10: Vec<f64> = (1..=10).map(f64::from).collect();
    let nc_single = roc_curve_analysis(&c10, &[9.5], RocCiMethod::Newcombe, conf_95()).unwrap();
    let nc_1_1 = roc_curve_analysis(&[1.0], &[2.0], RocCiMethod::Newcombe, conf_95()).unwrap();

    oracles.assert_case(
        "roc_newcombe_score_ci_mpmath",
        &[
            ("nc95_auc", nc_95.auc.into()),
            ("nc95_se", nc_95.se.into()),
            ("nc95_lo", nc_95.ci.0.into()),
            ("nc95_hi", nc_95.ci.1.into()),
            ("nc99_lo", nc_99.ci.0.into()),
            ("nc99_hi", nc_99.ci.1.into()),
            ("nc50_auc", nc_50.auc.into()),
            ("nc50_se", nc_50.se.into()),
            ("nc50_lo", nc_50.ci.0.into()),
            ("nc50_hi", nc_50.ci.1.into()),
            ("nc10_auc", nc_10.auc.into()),
            ("nc10_se", nc_10.se.into()),
            ("nc10_lo", nc_10.ci.0.into()),
            ("nc10_hi", nc_10.ci.1.into()),
            ("nc_asym_auc", nc_asym.auc.into()),
            ("nc_asym_se", nc_asym.se.into()),
            ("nc_asym_lo", nc_asym.ci.0.into()),
            ("nc_asym_hi", nc_asym.ci.1.into()),
            ("nc_sep_auc", nc_sep.auc.into()),
            ("nc_sep_se", nc_sep.se.into()),
            ("nc_sep_lo", nc_sep.ci.0.into()),
            ("nc_sep_hi", nc_sep.ci.1.into()),
            ("nc_rev_auc", nc_rev.auc.into()),
            ("nc_rev_lo", nc_rev.ci.0.into()),
            ("nc_rev_hi", nc_rev.ci.1.into()),
            ("nc_tied_se", nc_tied.se.into()),
            ("nc_tied_lo", nc_tied.ci.0.into()),
            ("nc_tied_hi", nc_tied.ci.1.into()),
            ("nc_ties_auc", nc_ties.auc.into()),
            ("nc_ties_se", nc_ties.se.into()),
            ("nc_ties_lo", nc_ties.ci.0.into()),
            ("nc_ties_hi", nc_ties.ci.1.into()),
            ("nc_single_se", nc_single.se.into()),
            ("nc_single_lo", nc_single.ci.0.into()),
            ("nc_single_hi", nc_single.ci.1.into()),
            ("nc_1_1_lo", nc_1_1.ci.0.into()),
            ("nc_1_1_hi", nc_1_1.ci.1.into()),
        ],
    );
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
    let oracles = ref_cat_surv_glm_oracles();
    let cid = "survival_km_cox_logrank_gehan_rmst";

    let km_obs = build_km_obs();
    let km_ll = kaplan_meier_curve("Cohort", &km_obs, true, conf_95()).unwrap();
    let km_pl = kaplan_meier_curve("Cohort", &km_obs, false, conf_95()).unwrap();
    let ev_steps_ll: Vec<_> = km_ll.steps.iter().filter(|s| s.n_events > 0).collect();
    let ev_steps_pl: Vec<_> = km_pl.steps.iter().filter(|s| s.n_events > 0).collect();
    assert_eq!(ev_steps_ll[0].n_at_risk, 10);
    assert_approx_eq(ev_steps_ll[4].time, 12.0, 1e-12, 0.0, "t=12");
    assert_eq!(ev_steps_ll[4].n_at_risk, 4);
    assert!(km_ll.median_ci.0.is_some());

    oracles.assert_assertion(cid, "km_median", km_ll.median_survival.unwrap());
    oracles.assert_assertion(cid, "km_s2", ev_steps_ll[0].survival);
    oracles.assert_assertion(cid, "km_se2", ev_steps_ll[0].greenwood_se);
    oracles.assert_assertion(cid, "km_ll_lo2", ev_steps_ll[0].ci_lower);
    oracles.assert_assertion(cid, "km_ll_hi2", ev_steps_ll[0].ci_upper);
    oracles.assert_assertion(cid, "km_pl_lo2", ev_steps_pl[0].ci_lower);
    oracles.assert_assertion(cid, "km_s12", ev_steps_ll[4].survival);
    oracles.assert_assertion(cid, "km_se12", ev_steps_ll[4].greenwood_se);
    oracles.assert_assertion(cid, "km_ll_lo12", ev_steps_ll[4].ci_lower);
    oracles.assert_assertion(cid, "km_pl_lo12", ev_steps_pl[4].ci_lower);
    oracles.assert_assertion(cid, "km_pl_hi12", ev_steps_pl[4].ci_upper);

    let cox_times = [4.0, 4.0, 7.0, 9.0, 9.0, 12.0, 15.0, 18.0, 20.0, 22.0, 25.0, 28.0];
    let cox_ev = [true, true, false, true, true, true, false, true, true, false, true, true];
    let cox_trt = [1.0, 0.0, 1.0, 1.0, 0.0, 0.0, 1.0, 0.0, 1.0, 0.0, 0.0, 1.0];
    let cox_age = [62.0, 55.0, 48.0, 70.0, 64.0, 58.0, 51.0, 66.0, 60.0, 49.0, 63.0, 57.0];
    let subjects: Vec<CoxSubject> = (0..12).map(|i| CoxSubject { time: cox_times[i], event: cox_ev[i], x: vec![cox_trt[i], cox_age[i]] }).collect();
    let names = vec![String::from("trt"), String::from("age")];

    for (prefix, method, min_schoenfeld_p, check_extra) in [
        ("cox_bres", CoxTieMethod::Breslow, None, false),
        ("cox_efrn", CoxTieMethod::Efron, Some(0.3), false),
        ("cox_exct", CoxTieMethod::Exact, Some(0.2), true),
    ] {
        let fit = cox_ph_regression(&subjects, &names, method, conf_95()).unwrap();
        assert!(fit.converged, "{prefix}");
        oracles.assert_assertion(cid, &format!("{prefix}_ll0"), fit.log_lik_null);
        oracles.assert_assertion(cid, &format!("{prefix}_ll"), fit.log_lik_model);
        oracles.assert_assertion(cid, &format!("{prefix}_beta"), vec![fit.covariates[0].beta, fit.covariates[1].beta]);
        oracles.assert_assertion(cid, &format!("{prefix}_se"), vec![fit.covariates[0].se, fit.covariates[1].se]);
        oracles.assert_assertion(cid, "cox_cindex", fit.concordance.unwrap());
        if check_extra {
            oracles.assert_assertion(cid, "cox_exct_lr", fit.likelihood_ratio_chi2);
            oracles.assert_assertion(cid, "cox_exct_score", fit.score_chi2);
            oracles.assert_assertion(cid, "cox_exct_wald", fit.wald_chi2);
        }
        if let Some(min_p) = min_schoenfeld_p {
            assert!(fit.global_schoenfeld_p.is_finite() && fit.global_schoenfeld_p > min_p);
        }
    }
}

#[test]
fn oracle_survival_logrank_gehan_trend_and_hr() {
    let oracles = ref_cat_surv_glm_oracles();
    let cid = "survival_km_cox_logrank_gehan_rmst";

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
    oracles.assert_assertion(cid, "lr_chi2", lr.chi_square);
    oracles.assert_assertion(cid, "lr_p", lr.p_value);

    let gbw = compare_survival_curves(&[&obs_a, &obs_b], true).unwrap();
    oracles.assert_assertion(cid, "gbw_chi2", gbw.chi_square);
    oracles.assert_assertion(cid, "gbw_p", gbw.p_value);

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

    let oracles = ref_cat_surv_glm_oracles();
    let cid = "glm_logistic_poisson_and_nb2";

    let log_x1 = [-2.1, -1.7, -1.3, -1.0, -0.8, -0.5, -0.2, 0.0, 0.3, 0.5, 0.7, 1.0, 1.2, 1.5, 1.8, 2.2];
    let log_x2 = [0.4, 1.2, -0.5, 0.8, -1.1, 0.2, 1.5, -0.3, 0.9, -0.8, 1.1, -0.4, 0.6, 1.3, -0.2, 0.5];
    let log_y = [0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 1.0, 0.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0];
    let flat_log: Vec<f64> = (0..16).flat_map(|i| [1.0, log_x1[i], log_x2[i]]).collect();
    let x_log = DenseMatrix::from_row_major(16, 3, flat_log).unwrap();
    let t_log = vec![String::from("(Intercept)"), String::from("x1"), String::from("x2")];
    let lr_glm = multiple_logistic_regression(&x_log, &log_y, &t_log, true, conf_95()).unwrap();
    assert!(lr_glm.converged && !lr_glm.separation_detected);
    oracles.assert_assertion(cid, "log_b0", lr_glm.terms[0].beta);
    oracles.assert_assertion(cid, "log_b1", lr_glm.terms[1].beta);
    oracles.assert_assertion(cid, "log_b2", lr_glm.terms[2].beta);
    oracles.assert_assertion(cid, "log_se", lr_glm.terms.iter().map(|t| t.se).collect::<Vec<_>>());
    oracles.assert_assertion(cid, "log_dev_null", lr_glm.deviance_null);
    oracles.assert_assertion(cid, "log_dev_res", lr_glm.deviance_residual);
    oracles.assert_assertion(cid, "log_aic", lr_glm.aic);
    assert_approx_eq(lr_glm.mcfadden_r2, 1.0 - lr_glm.log_lik_model / lr_glm.log_lik_null, 1e-12, 0.0, "McFadden R2");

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
    oracles.assert_assertion(cid, "pois_beta", pr.terms.iter().map(|t| t.beta).collect::<Vec<_>>());
    oracles.assert_assertion(cid, "pois_se", pr.terms.iter().map(|t| t.se).collect::<Vec<_>>());
    oracles.assert_assertion(cid, "pois_dev_null", pr.deviance_null);
    oracles.assert_assertion(cid, "pois_dev_res", pr.deviance_residual);
    oracles.assert_assertion(cid, "pois_aic", pr.aic);
    oracles.assert_assertion(cid, "pois_bic", pr.bic);
}

// ============================================================================
// 12. Multivariate: Correlations, PCA (Cov & Cor), Clustering
// ============================================================================

#[test]
fn oracle_multivariate_correlations_pca_and_clustering() {
    let oracles = ref_cat_surv_glm_oracles();
    let v1 = [2.5, 0.5, 2.2, 1.9, 3.1, 2.3, 2.0, 1.0, 1.5, 1.1];
    let v2 = [2.4, 0.7, 2.9, 2.2, 3.0, 2.7, 1.6, 1.1, 1.6, 0.9];
    let v3 = [1.1, 0.2, 1.5, 1.0, 1.8, 1.3, 0.9, 0.5, 0.8, 0.4];

    let cp = pearson_correlation(&v1, &v2, conf_95()).unwrap();
    let pci = cp.ci.unwrap();
    let cs = spearman_correlation(&v1, &v2).unwrap();
    let ck = kendall_tau_b(&v1, &v2).unwrap();

    let o1: Vec<Option<f64>> = v1.iter().copied().map(Some).collect();
    let o2: Vec<Option<f64>> = v2.iter().copied().map(Some).collect();
    let o3: Vec<Option<f64>> = v3.iter().copied().map(Some).collect();
    let cmat = correlation_matrix(&[("V1", &o1), ("V2", &o2), ("V3", &o3)], false).unwrap();
    assert_approx_eq(cmat.r_matrix[0][1], cp.r, 1e-12, 0.0, "cmat[0][1]");
    assert!(cmat.fdr_q_matrix[0][1] < 0.001);

    let pca_flat: Vec<f64> = (0..10).flat_map(|i| [v1[i], v2[i], v3[i]]).collect();
    let pca_mat = DenseMatrix::from_row_major(10, 3, pca_flat).unwrap();
    let labels = vec![String::from("v1"), String::from("v2"), String::from("v3")];

    let pca_cov = pca_analysis(&pca_mat, &labels, false, None).unwrap();
    let pca_cor = pca_analysis(&pca_mat, &labels, true, Some(42)).unwrap();
    assert_approx_eq(pca_cor.eigenvalues.iter().sum(), 3.0, 1e-11, 0.0, "PCA trace == p");
    assert_eq!(pca_cor.kaiser_components, 1);
    assert_eq!(pca_cor.parallel_analysis_components, Some(1));

    let pts = vec![vec![0.0, 0.0], vec![0.0, 1.0], vec![3.0, 0.0], vec![5.0, 4.0], vec![5.0, 5.0]];
    let hc_s: Vec<f64> = hierarchical_clustering(&pts, LinkageMethod::Single).unwrap().iter().map(|m| m.distance).collect();
    let hc_c: Vec<f64> = hierarchical_clustering(&pts, LinkageMethod::Complete).unwrap().iter().map(|m| m.distance).collect();
    let hc_a: Vec<f64> = hierarchical_clustering(&pts, LinkageMethod::Average).unwrap().iter().map(|m| m.distance).collect();
    let hc_w: Vec<f64> = hierarchical_clustering(&pts, LinkageMethod::WardD2).unwrap().iter().map(|m| m.distance).collect();

    oracles.assert_case(
        "multivariate_correlations_pca_clustering",
        &[
            ("pearson_r", cp.r.into()),
            ("pearson_t", cp.statistic.into()),
            ("pearson_p", cp.p_value.into()),
            ("pearson_ci_lo", pci.0.into()),
            ("pearson_ci_hi", pci.1.into()),
            ("spearman_r", cs.r.into()),
            ("spearman_p", cs.p_value.into()),
            ("kendall_r", ck.r.into()),
            ("kendall_p", ck.p_value.into()),
            ("pca_cov_eig", pca_cov.eigenvalues.clone().into()),
            ("pca_cov_load", vec![pca_cov.loadings[0][0].abs(), pca_cov.loadings[1][0].abs(), pca_cov.loadings[2][0].abs()].into()),
            ("pca_cor_eig", pca_cor.eigenvalues.clone().into()),
            ("hc_single", hc_s.into()),
            ("hc_complete", hc_c.into()),
            ("hc_average", hc_a.into()),
            ("hc_ward", hc_w.into()),
        ],
    );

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
            ..Default::default()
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
    let oracles = ref_anova_oracles();
    let cid = "issue_78_control_vs_all_one_way_and_two_way";
    let groups_raw: &[(&str, &[f64])] = &[
        ("TrtA", &[14.2, 15.1, 13.8, 14.9, 15.5]),
        ("Ctrl", &[10.1, 10.8, 9.7, 10.4, 11.0]),
        ("TrtB", &[11.9, 12.6, 11.4, 12.2, 12.9]),
        ("TrtC", &[10.6, 11.1, 10.2, 10.9, 11.3]),
    ];
    let sheet = col_sheet("col-78", groups_raw);
    let ctrl = 1_usize;
    let treats = [0_usize, 2, 3];

    for (method, prefix, has_ci) in [
        (MultiplicityMethod::Bonferroni, "ow_bonf", true),
        (MultiplicityMethod::Sidak, "ow_sidak", true),
        (MultiplicityMethod::HolmSidak, "ow_hs", false),
        (MultiplicityMethod::FisherLsd, "ow_lsd", true),
    ] {
        let res = run_ow(&sheet, OneWayMethod::OrdinaryAnova, mult_spec(method, has_ci, Some(ctrl), None), vec![]).unwrap();
        assert_eq!(res.pairwise_comparisons.len(), 3, "{prefix}");
        for (idx, &tr) in treats.iter().enumerate() {
            assert_eq!(res.pairwise_comparisons[idx].group_a, tr);
            assert_eq!(res.pairwise_comparisons[idx].group_b, ctrl);
        }
        oracles.assert_assertion(cid, &format!("{prefix}_p"), res.pairwise_comparisons.iter().map(|r| r.raw_p_or_q).collect::<Vec<_>>());
        if has_ci {
            let tab = tab_by_id(&res, "multiple-comparisons");
            let cis: Vec<(f64, f64)> = (0..3).map(|i| cell_ci_finite(&tab.rows[i][6])).collect();
            oracles.assert_assertion(cid, &format!("{prefix}_lo"), cis.iter().map(|c| c.0).collect::<Vec<_>>());
            oracles.assert_assertion(cid, &format!("{prefix}_hi"), cis.iter().map(|c| c.1).collect::<Vec<_>>());
        }
    }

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

    for (gg, reml, key) in [(false, false, "rm_hs_sph"), (true, false, "rm_hs_gg"), (false, true, "rm_hs_reml")] {
        let kind = AnalysisKind::OneWayAnova(OneWayAnovaSpec {
            method: OneWayMethod::RepeatedMeasures { geisser_greenhouse: gg },
            mixed_effects_reml: reml,
            compute_effect_sizes: false,
            multiplicity: mult_spec(MultiplicityMethod::HolmSidak, false, Some(ctrl), None),
            ..Default::default()
        });
        let res_rm = run_kind(&sheet, kind).unwrap();
        assert_eq!(res_rm.pairwise_comparisons.len(), 3, "{key}");
        assert!(res_rm.pairwise_comparisons.iter().all(|p| p.group_b == ctrl));
        oracles.assert_assertion(cid, key, res_rm.pairwise_comparisons.iter().map(|p| p.raw_p_or_q).collect::<Vec<_>>());
    }
}

#[test]
fn issue_78_nonparametric_dunn_and_welch_dunnett_t3_control_vs_all_oracles() {
    let oracles = ref_anova_oracles();
    let cid = "issue_78_control_vs_all_one_way_and_two_way";
    let kw_groups: &[(&str, &[f64])] = &[
        ("G0", &[5.0, 7.0, 7.0, 9.0, 11.0]),
        ("G1", &[1.0, 2.0, 3.0, 4.0, 5.0]),
        ("Ctrl", &[10.0, 12.0, 12.0, 14.0, 15.0]),
        ("G3", &[18.0, 20.0, 22.0, 24.0, 26.0]),
    ];
    let sheet = col_sheet("np-78", kw_groups);
    for (mult, key) in [(MultiplicityMethod::DunnRankSum, "kw_bonf_p"), (MultiplicityMethod::FisherLsd, "kw_raw_p")] {
        let res = run_ow(&sheet, OneWayMethod::KruskalWallis, mult_spec(mult, false, Some(2), None), vec![]).unwrap();
        assert_eq!(res.pairwise_comparisons.len(), 3);
        for (idx, &tr) in [0_usize, 1, 3].iter().enumerate() {
            assert_eq!(res.pairwise_comparisons[idx].group_a, tr);
            assert_eq!(res.pairwise_comparisons[idx].group_b, 2);
        }
        oracles.assert_assertion(cid, key, res.pairwise_comparisons.iter().map(|r| r.raw_p_or_q).collect::<Vec<_>>());
    }

    let res_fr = run_ow(&sheet, OneWayMethod::Friedman, mult_spec(MultiplicityMethod::DunnRankSum, false, Some(0), None), vec![]).unwrap();
    assert_eq!(res_fr.pairwise_comparisons.len(), 3);
    for (idx, &tr) in [1_usize, 2, 3].iter().enumerate() {
        assert_eq!(res_fr.pairwise_comparisons[idx].group_a, tr);
        assert_eq!(res_fr.pairwise_comparisons[idx].group_b, 0);
    }
    oracles.assert_assertion(cid, "fr_p", res_fr.pairwise_comparisons.iter().map(|r| r.raw_p_or_q).collect::<Vec<_>>());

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
    oracles.assert_assertion(cid, "t3_p", res_t3.pairwise_comparisons.iter().map(|r| r.raw_p_or_q).collect::<Vec<_>>());
    oracles.assert_assertion(cid, "t2_p", res_t2.pairwise_comparisons.iter().map(|r| r.raw_p_or_q).collect::<Vec<_>>());
}

#[test]
fn issue_78_two_way_control_vs_all_dunnett_and_multiplicity_oracles() {
    let oracles = ref_anova_oracles();
    let cid = "issue_78_control_vs_all_one_way_and_two_way";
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
    let sel = vec![1, 2, 3, 4];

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
    let tab_dun = tab_by_id(&res_dun, "multiple-comparisons-per-slice-factor-2");
    let dun_cis: Vec<(f64, f64)> = (0..6).map(|i| cell_ci_finite(&tab_dun.rows[i][6])).collect();
    oracles.assert_assertion(cid, "tw_dun_slice_p", res_dun.pairwise_comparisons.iter().map(|r| r.raw_p_or_q).collect::<Vec<_>>());
    oracles.assert_assertion(cid, "tw_dun_slice_lo", dun_cis.iter().map(|c| c.0).collect::<Vec<_>>());
    oracles.assert_assertion(cid, "tw_dun_slice_hi", dun_cis.iter().map(|c| c.1).collect::<Vec<_>>());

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
    oracles.assert_assertion(cid, "tw_sidak6_p", res_single.pairwise_comparisons.iter().map(|r| r.raw_p_or_q).collect::<Vec<_>>());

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
    oracles.assert_assertion(cid, "tw_row_lsd_p", res_row_lsd.pairwise_comparisons.iter().map(|r| r.raw_p_or_q).collect::<Vec<_>>());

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
    oracles.assert_assertion(cid, "tw_dun_marg_p", res_marg.pairwise_comparisons[..3].iter().map(|r| r.raw_p_or_q).collect::<Vec<_>>());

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
    oracles.assert_assertion(cid, "tw_dun_rm_p", res_rm.pairwise_comparisons.iter().map(|r| r.raw_p_or_q).collect::<Vec<_>>());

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
    let oracles = ref_anova_oracles();
    let cid = "issue_76_selected_pairs_one_way_and_two_way";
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
    for (method, prefix, has_ci) in [
        (MultiplicityMethod::Bonferroni, "ow_bonf", true),
        (MultiplicityMethod::Sidak, "ow_sidak", true),
        (MultiplicityMethod::HolmSidak, "ow_hs", false),
        (MultiplicityMethod::FisherLsd, "ow_lsd", true),
    ] {
        let res = run_ow(&sheet, OneWayMethod::OrdinaryAnova, mult_spec(method, has_ci, None, Some(chosen.clone())), vec![1, 2, 3, 4]).unwrap();
        assert_eq!(res.pairwise_comparisons.len(), 3, "{prefix}");
        for (idx, &(ga, gb)) in chosen.iter().enumerate() {
            assert_eq!(res.pairwise_comparisons[idx].group_a, ga);
            assert_eq!(res.pairwise_comparisons[idx].group_b, gb);
        }
        oracles.assert_assertion(cid, &format!("{prefix}_p"), res.pairwise_comparisons.iter().map(|r| r.raw_p_or_q).collect::<Vec<_>>());
        if has_ci {
            let tab = tab_by_id(&res, "multiple-comparisons");
            let cis: Vec<(f64, f64)> = (0..3).map(|i| cell_ci_finite(&tab.rows[i][6])).collect();
            oracles.assert_assertion(cid, &format!("{prefix}_lo"), cis.iter().map(|c| c.0).collect::<Vec<_>>());
            oracles.assert_assertion(cid, &format!("{prefix}_hi"), cis.iter().map(|c| c.1).collect::<Vec<_>>());
        }
    }
}

#[test]
fn issue_76_one_way_selected_pairs_rm_nonparam_welch_and_guards() {
    let oracles = ref_anova_oracles();
    let cid = "issue_76_selected_pairs_one_way_and_two_way";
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
    let sel = vec![1, 2, 3, 4];
    let pairs2 = vec![(1_usize, 2_usize), (3, 4)];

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
            oracles.assert_assertion(cid, "rm_gg_sidak2", res_rm.pairwise_comparisons[0].raw_p_or_q);
        } else {
            oracles.assert_assertion(cid, "rm_sph_sidak2_0", res_rm.pairwise_comparisons[0].raw_p_or_q);
            oracles.assert_assertion(cid, "rm_sph_sidak2_1", res_rm.pairwise_comparisons[1].raw_p_or_q);
        }
    }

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
    for idx in 0..2 {
        oracles.assert_assertion(cid, "friedman_dunn_m2", res_fried.pairwise_comparisons[idx].raw_p_or_q);
    }

    let res_t2 =
        run_ow(&sheet, OneWayMethod::BrownForsytheAndWelch, mult_spec(MultiplicityMethod::TamhaneT2, true, None, Some(pairs2.clone())), sel.clone())
            .unwrap();
    let res_t3 =
        run_ow(&sheet, OneWayMethod::BrownForsytheAndWelch, mult_spec(MultiplicityMethod::DunnettT3, true, None, Some(pairs2)), sel.clone()).unwrap();
    assert_eq!(res_t2.pairwise_comparisons.len(), 2);
    assert_eq!(res_t3.pairwise_comparisons.len(), 2);
    oracles.assert_assertion(cid, "welch_t2_m2", res_t2.pairwise_comparisons[0].raw_p_or_q);
    oracles.assert_assertion(cid, "welch_t3_m2", res_t3.pairwise_comparisons[0].raw_p_or_q);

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
    let sel = vec![1, 2, 3, 4];
    let pairs = vec![(1, 2), (3, 4)];

    let oracles = ref_anova_oracles();
    let cid = "issue_76_selected_pairs_one_way_and_two_way";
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
    oracles.assert_assertion(cid, "tw_marg_sidak2", res_marg.pairwise_comparisons[..2].iter().map(|r| r.raw_p_or_q).collect::<Vec<_>>());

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
    oracles.assert_assertion(cid, "tw_slice_bonf2", res_slice.pairwise_comparisons.iter().map(|r| r.raw_p_or_q).collect::<Vec<_>>());
    oracles.assert_assertion(cid, "tw_single_bonf4", res_single.pairwise_comparisons.iter().map(|r| r.raw_p_or_q).collect::<Vec<_>>());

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
    oracles.assert_assertion(cid, "tw_row_r0_r1_p", res_row.pairwise_comparisons[0].raw_p_or_q);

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

    let oracles = ref_cat_surv_glm_oracles();
    let cid = "survival_km_cox_logrank_gehan_rmst";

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

    let rmst_8 = kaplan_meier_rmst(&[km_a.clone(), km_b.clone()], Some(8.0), ConfidenceLevel::DEFAULT_95).unwrap();
    assert!(!rmst_8.tau_is_default);
    assert_approx_eq(rmst_8.tau, 8.0, 1e-12, 0.0, "RMST tau=8");
    assert_eq!(rmst_8.comparisons.len(), 1);
    let cmp8 = &rmst_8.comparisons[0];
    oracles.assert_assertion(cid, "rmst8_a", rmst_8.groups[0].rmst);
    oracles.assert_assertion(cid, "rmst8_a_se", rmst_8.groups[0].se);
    oracles.assert_assertion(cid, "rmst8_a_lo", rmst_8.groups[0].ci.0);
    oracles.assert_assertion(cid, "rmst8_a_hi", rmst_8.groups[0].ci.1);
    oracles.assert_assertion(cid, "rmst8_b", rmst_8.groups[1].rmst);
    oracles.assert_assertion(cid, "rmst8_b_se", rmst_8.groups[1].se);
    oracles.assert_assertion(cid, "rmst8_b_lo", rmst_8.groups[1].ci.0);
    oracles.assert_assertion(cid, "rmst8_b_hi", rmst_8.groups[1].ci.1);
    oracles.assert_assertion(cid, "rmst8_diff", cmp8.diff);
    oracles.assert_assertion(cid, "rmst8_diff_se", cmp8.diff_se);
    oracles.assert_assertion(cid, "rmst8_diff_lo", cmp8.diff_ci.0);
    oracles.assert_assertion(cid, "rmst8_diff_hi", cmp8.diff_ci.1);
    oracles.assert_assertion(cid, "rmst8_diff_p", cmp8.diff_p_value);
    oracles.assert_assertion(cid, "rmst8_ratio", cmp8.ratio.unwrap());
    oracles.assert_assertion(cid, "rmst8_ratio_lo", cmp8.ratio_ci.unwrap().0);
    oracles.assert_assertion(cid, "rmst8_ratio_hi", cmp8.ratio_ci.unwrap().1);
    oracles.assert_assertion(cid, "rmst8_ratio_p", cmp8.ratio_p_value.unwrap());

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
    oracles.assert_assertion(cid, "rmst10_a", scalar(&res, "RMST (Arm A)"));
    oracles.assert_assertion(cid, "rmst10_a_se", scalar(&res, "RMST SE (Arm A)"));
    oracles.assert_assertion(cid, "rmst10_b", scalar(&res, "RMST (Arm B)"));
    oracles.assert_assertion(cid, "rmst10_b_se", scalar(&res, "RMST SE (Arm B)"));
    oracles.assert_assertion(cid, "rmst10_diff", scalar(&res, "RMST difference"));
    oracles.assert_assertion(cid, "rmst10_diff_se", scalar(&res, "RMST difference SE"));
    oracles.assert_assertion(cid, "rmst10_diff_p", scalar(&res, "RMST difference P value"));
    oracles.assert_assertion(cid, "rmst10_ratio", scalar(&res, "RMST ratio"));
    oracles.assert_assertion(cid, "rmst10_ratio_p", scalar(&res, "RMST ratio P value"));
}

#[test]
fn oracle_brunner_munzel_matches_scipy_and_neubert_brunner_permutation() {
    use curvebook_stats::two_group::{BrunnerMunzelPMethod, brunner_munzel, brunner_munzel_with_method};

    let oracles = ref_python_exact_oracles();
    let pairs: [(&[f64], &[f64]); 5] = [
        (&[1.0, 2.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 2.0, 4.0, 1.0, 1.0], &[3.0, 3.0, 4.0, 3.0, 1.0, 2.0, 3.0, 1.0, 1.0, 5.0, 4.0]),
        (&[1.0, 2.0, 3.0, 4.0, 5.0, 6.0], &[3.1, 3.2, 3.3, 3.4, 3.5, 100.0, 200.0, 300.0]),
        (&[1.0, 1.0, 2.0, 2.0, 3.0], &[2.0, 2.0, 3.0, 3.0, 4.0, 4.0]),
        (&[5.0, 5.0, 5.0, 5.0], &[1.0, 3.0, 5.0, 7.0, 9.0]),
        (&[1.0, 3.0, 5.0], &[2.0, 4.0, 6.0, 8.0]),
    ];

    let mut ws = Vec::new();
    let mut p2s = Vec::new();
    let mut p1s = Vec::new();
    let mut phats = Vec::new();
    let mut ses = Vec::new();
    let mut dfs = Vec::new();
    for (idx, &(a, b)) in pairs.iter().enumerate() {
        let r2 = brunner_munzel(a, b, true, conf_95()).unwrap();
        assert!((0.0..=1.0).contains(&r2.relative_effect_ci.0) && (0.0..=1.0).contains(&r2.relative_effect_ci.1));
        assert!(r2.relative_effect_ci.0 <= r2.relative_effect && r2.relative_effect <= r2.relative_effect_ci.1);
        let r1 = brunner_munzel(a, b, false, conf_95()).unwrap();
        let r_swap = brunner_munzel(b, a, true, conf_95()).unwrap();
        assert_approx_eq(r_swap.statistic, -r2.statistic, 1e-12, 1e-12, &format!("BM[{idx}] swap W"));
        assert_approx_eq(r_swap.relative_effect, 1.0 - r2.relative_effect, 1e-12, 1e-12, &format!("BM[{idx}] swap p_hat"));
        assert_approx_eq(r_swap.p_value, r2.p_value, 1e-12, 1e-12, &format!("BM[{idx}] swap p2"));
        ws.push(r2.statistic);
        p2s.push(r2.p_value);
        p1s.push(r1.p_value);
        phats.push(r2.relative_effect);
        ses.push(r2.se_p_hat);
        dfs.push(r2.df);
    }

    let bm_t1 = brunner_munzel(pairs[0].0, pairs[0].1, true, conf_95()).unwrap();
    let sep_a = [1.0, 2.0, 3.0, 4.0, 5.0];
    let sep_b = [10.0, 11.0, 12.0, 13.0, 14.0];
    let perm_2 =
        brunner_munzel_with_method(&sep_a, &sep_b, true, conf_95(), BrunnerMunzelPMethod::StudentizedPermutation { n_permutations: 1_000, seed: 7 })
            .unwrap();
    assert!(perm_2.exact_permutation_used && perm_2.complete_separation_adjusted);
    assert_eq!(perm_2.permutations_evaluated, Some(252));
    let perm_1 =
        brunner_munzel_with_method(&sep_a, &sep_b, false, conf_95(), BrunnerMunzelPMethod::StudentizedPermutation { n_permutations: 1_000, seed: 7 })
            .unwrap();
    assert!(perm_1.exact_permutation_used);

    oracles.assert_case(
        "brunner_munzel_scipy_and_permutation",
        &[
            ("w", ws.into()),
            ("p2", p2s.into()),
            ("p1", p1s.into()),
            ("p_hat", phats.into()),
            ("se", ses.into()),
            ("df", dfs.into()),
            ("t1_ci_lo", bm_t1.relative_effect_ci.0.into()),
            ("t1_ci_hi", bm_t1.relative_effect_ci.1.into()),
            ("perm_p2", perm_2.p_value.into()),
            ("perm_p1", perm_1.p_value.into()),
        ],
    );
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

    let oracles = ref_cat_surv_glm_oracles();
    assert!(ar1_bal_sat.converged && !ar1_bal_sat.at_boundary && !ar1_bal_sat.two_timepoint_cs_equivalent);
    assert!(ar1_bal_sat.bic < cs_bal.bic && ar1_bal_sat.bic < un_bal.bic);
    assert!(ar1_bal_sat.satterthwaite_df[0].is_finite() && ar1_bal_sat.satterthwaite_df[0] >= 1.0);
    assert!(ar1_bal_kr.kenward_roger_df[0].is_finite() && ar1_bal_kr.kenward_roger_df[0] >= 1.0);
    assert!(ar1_bal_kr.fixed_terms[0].f_statistic.unwrap() > 0.0 && ar1_bal_kr.fixed_terms[0].p_value.unwrap() < 0.001);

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

    oracles.assert_case(
        "reml_ar1_aic_bic_balanced_and_unbalanced",
        &[
            ("bal_ar1_sigma2", ar1_bal_sat.sigma2.into()),
            ("bal_ar1_rho", ar1_bal_sat.rho.into()),
            ("bal_ar1_f", ar1_bal_sat.fixed_terms[0].f_statistic.unwrap().into()),
            ("bal_cs_aic", cs_bal.aic.into()),
            ("bal_cs_bic", cs_bal.bic.into()),
            ("bal_ar1_aic", ar1_bal_sat.aic.into()),
            ("bal_ar1_bic", ar1_bal_sat.bic.into()),
            ("bal_un_aic", un_bal.aic.into()),
            ("bal_un_bic", un_bal.bic.into()),
            ("unb_ar1_sigma2", ar1_unb.sigma2.into()),
            ("unb_ar1_rho", ar1_unb.rho.into()),
            ("unb_ar1_f", ar1_unb.fixed_terms[0].f_statistic.unwrap().into()),
            ("unb_cs_aic", cs_unb.aic.into()),
            ("unb_cs_bic", cs_unb.bic.into()),
            ("unb_ar1_aic", ar1_unb.aic.into()),
            ("unb_ar1_bic", ar1_unb.bic.into()),
            ("unb_un_aic", un_unb.aic.into()),
            ("unb_un_bic", un_unb.bic.into()),
        ],
    );

    let cols: Vec<(&str, Vec<f64>)> = (0..4)
        .map(|t| {
            let vals: Vec<f64> = (0..8).map(|s| y_bal[s * 4 + t]).collect();
            (labels[t].as_str(), vals)
        })
        .collect();
    let col_slices: Vec<(&str, &[f64])> = cols.iter().map(|(l, v)| (*l, v.as_slice())).collect();
    let sheet = col_sheet("ar1-bal", &col_slices);
    let cid = "reml_ar1_aic_bic_balanced_and_unbalanced";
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
            oracles.assert_assertion(cid, "bal_ar1_rho", scalar(&rs, "REML rho (AR1)"));
            oracles.assert_assertion(cid, "bal_ar1_aic", aic);
            oracles.assert_assertion(cid, "bal_ar1_bic", bic);
            assert_eq!(tab_by_id(&rs, "ar1-reml").rows.len(), 6);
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

    let oracles = ref_cat_surv_glm_oracles();
    let cid = "glm_logistic_poisson_and_nb2";
    let dfb_oracles = ref_nb2_dfbetas_oracles();

    let nb = multiple_negbin_regression(&x_mat, &y_od, &names, true, ConfidenceLevel::DEFAULT_95).unwrap();
    assert!(nb.converged);
    assert!(!nb.poisson_limit_reached);
    oracles.assert_assertion(cid, "nb_theta", nb.theta);
    oracles.assert_assertion(cid, "nb_se_theta", nb.se_theta);
    oracles.assert_assertion(cid, "nb_ll", nb.log_lik_model);
    oracles.assert_assertion(cid, "nb_ll_pois", nb.log_lik_poisson);
    oracles.assert_assertion(cid, "nb_dev_null", nb.deviance_null);
    oracles.assert_assertion(cid, "nb_dev_res", nb.deviance_residual);
    oracles.assert_assertion(cid, "nb_pearson_chi2", nb.pearson_chi2);
    oracles.assert_assertion(cid, "nb_disp_pearson", nb.dispersion_pearson);
    oracles.assert_assertion(cid, "nb_aic", nb.aic);
    oracles.assert_assertion(cid, "nb_aicc", nb.aicc);
    oracles.assert_assertion(cid, "nb_lrt", nb.lrt_vs_poisson_chi2);
    oracles.assert_assertion(cid, "nb_lrt_p", nb.lrt_vs_poisson_p);
    oracles.assert_assertion(cid, "nb_beta", nb.terms.iter().map(|t| t.beta).collect::<Vec<_>>());
    oracles.assert_assertion(cid, "nb_se", nb.terms.iter().map(|t| t.se).collect::<Vec<_>>());
    oracles.assert_assertion(cid, "nb_irr", nb.terms.iter().map(|t| t.exp_beta).collect::<Vec<_>>());
    oracles.assert_assertion(cid, "nb_irr_lo", nb.terms.iter().map(|t| t.exp_beta_ci.0).collect::<Vec<_>>());
    oracles.assert_assertion(cid, "nb_irr_hi", nb.terms.iter().map(|t| t.exp_beta_ci.1).collect::<Vec<_>>());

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
    oracles.assert_assertion(cid, "nb_theta", scalar(&res_nb_prof, "Dispersion (theta)"));
    oracles.assert_assertion(cid, "nb_se_theta", scalar(&res_nb_prof, "SE(theta)"));
    oracles.assert_assertion(cid, "nb_lrt", scalar(&res_nb_prof, "LRT vs Poisson chi-square"));
    oracles.assert_assertion(cid, "nb_lrt_p", scalar(&res_nb_prof, "LRT vs Poisson P value"));
    let ratios_tab = tab_by_id(&res_nb_prof, "glm-negbin-ratios");
    let prof_cis: Vec<(f64, f64)> = (0..3).map(|j| cell_ci_finite(&ratios_tab.rows[j][2])).collect();
    oracles.assert_assertion(cid, "nb_prof_lo", prof_cis.iter().map(|c| c.0).collect::<Vec<_>>());
    oracles.assert_assertion(cid, "nb_prof_hi", prof_cis.iter().map(|c| c.1).collect::<Vec<_>>());

    let nb_diag = tab_by_id(&res_nb_prof, "glm-negbin-diagnostics");
    dfb_oracles.assert_case(
        "nb2_dfbetas_r461",
        &[
            ("row0", (0..3).map(|j| cell_num(&nb_diag.rows[0][8 + j])).collect::<Vec<_>>().into()),
            ("row_last", (0..3).map(|j| cell_num(&nb_diag.rows[n - 1][8 + j])).collect::<Vec<_>>().into()),
        ],
    );
    assert!(res_nb_prof.tabs.iter().any(|t| t.id == "glm-negbin-residuals"));
    assert!(res_nb_prof.tabs.iter().any(|t| t.id == "glm-negbin-correlation"));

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
    oracles.assert_assertion(cid, "nb_lim_beta", vec![nb_lim.terms[0].beta, nb_lim.terms[1].beta]);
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
    use curvebook_doc::{EquivalenceBoundsUnit, EquivalenceSpec};
    use curvebook_stats::two_group::{TostDecision, tost_one_sample, tost_paired, tost_unpaired_student, tost_welch};

    let oracles = ref_tost_boot_oracles();
    let a = [10.1, 10.4, 9.9, 10.2, 10.0, 10.3, 9.8, 10.1];
    let b = [9.2, 11.1, 10.4, 9.5, 10.8, 10.0, 11.4, 9.6, 10.2, 10.7];
    let eq_raw_08 = EquivalenceSpec { lower: -0.8, upper: 0.8, unit: EquivalenceBoundsUnit::Raw };

    let w = tost_welch(&a, &b, eq_raw_08, conf_95()).unwrap();
    assert_eq!(w.decision, TostDecision::Equivalent);

    let s = tost_unpaired_student(&a, &b, eq_raw_08, conf_95()).unwrap();
    assert_eq!(s.decision, TostDecision::Equivalent);

    let eq_std_05 = EquivalenceSpec { lower: -0.5, upper: 0.5, unit: EquivalenceBoundsUnit::Standardized };
    let sd_res = tost_unpaired_student(&a, &b, eq_std_05, conf_95()).unwrap();
    assert_eq!(sd_res.standardizing_sd_label, Some("Pooled SD"));
    assert_eq!(sd_res.decision, TostDecision::Inconclusive);

    let p2 = [10.3, 10.2, 10.1, 10.0, 10.2, 10.1, 9.9, 10.3];
    let eq_raw_04 = EquivalenceSpec { lower: -0.4, upper: 0.4, unit: EquivalenceBoundsUnit::Raw };
    let p = tost_paired(&a, &p2, eq_raw_04, conf_95()).unwrap();
    assert_eq!(p.decision, TostDecision::Equivalent);

    let eq_raw_05 = EquivalenceSpec { lower: -0.5, upper: 0.5, unit: EquivalenceBoundsUnit::Raw };
    let o = tost_one_sample(&a, 10.0, eq_raw_05, conf_95()).unwrap();
    assert_eq!(o.decision, TostDecision::Equivalent);

    oracles.assert_case(
        "tost_equivalence_welch_student_paired_onesample",
        &[
            ("welch_t_lo", w.t_lower.into()),
            ("welch_p_lo", w.p_lower.into()),
            ("welch_t_hi", w.t_upper.into()),
            ("welch_p_hi", w.p_upper.into()),
            ("welch_df", w.df.into()),
            ("welch_p_tost", w.p_tost.into()),
            ("welch_ci_lo", w.ci_tost.0.into()),
            ("welch_ci_hi", w.ci_tost.1.into()),
            ("stu_t_lo", s.t_lower.into()),
            ("stu_p_lo", s.p_lower.into()),
            ("stu_t_hi", s.t_upper.into()),
            ("stu_p_hi", s.p_upper.into()),
            ("stu_df", s.df.into()),
            ("stu_p_tost", s.p_tost.into()),
            ("stu_ci_lo", s.ci_tost.0.into()),
            ("stu_ci_hi", s.ci_tost.1.into()),
            ("std_sd", sd_res.standardizing_sd.unwrap().into()),
            ("std_raw_lo", sd_res.raw_bounds.0.into()),
            ("std_raw_hi", sd_res.raw_bounds.1.into()),
            ("std_t_lo", sd_res.t_lower.into()),
            ("std_p_lo", sd_res.p_lower.into()),
            ("std_t_hi", sd_res.t_upper.into()),
            ("std_p_hi", sd_res.p_upper.into()),
            ("std_p_tost", sd_res.p_tost.into()),
            ("paired_t_lo", p.t_lower.into()),
            ("paired_p_lo", p.p_lower.into()),
            ("paired_t_hi", p.t_upper.into()),
            ("paired_p_hi", p.p_upper.into()),
            ("paired_df", p.df.into()),
            ("paired_p_tost", p.p_tost.into()),
            ("paired_ci_lo", p.ci_tost.0.into()),
            ("paired_ci_hi", p.ci_tost.1.into()),
            ("one_t_lo", o.t_lower.into()),
            ("one_p_lo", o.p_lower.into()),
            ("one_t_hi", o.t_upper.into()),
            ("one_p_hi", o.p_upper.into()),
            ("one_df", o.df.into()),
            ("one_p_tost", o.p_tost.into()),
            ("one_ci_lo", (10.0 + o.ci_tost.0).into()),
            ("one_ci_hi", (10.0 + o.ci_tost.1).into()),
        ],
    );
}

#[test]
fn d1_oracle_bootstrap_bca_and_percentile() {
    use curvebook_doc::{BootstrapCiMethod, BootstrapCiSpec, DescriptiveSpec, TwoGroupMethod, TwoGroupSpec};
    use curvebook_math::rng::DeterministicRng;
    use curvebook_stats::bootstrap::{
        bca_adjusted_quantiles, bca_jackknife_acceleration, bootstrap_ci_one_sample, bootstrap_ci_two_sample, sample_mean_stat,
        two_group_mean_diff_stat,
    };

    let py_oracles = ref_python_exact_oracles();
    let r_oracles = ref_tost_boot_oracles();

    let x = [1.2, 1.5, 2.1, 2.8, 3.4, 5.0, 7.2, 12.5, 18.0, 31.4];
    let theta_hat = sample_mean_stat(&x).unwrap();
    let mut jack = Vec::with_capacity(x.len());
    for skip in 0..x.len() {
        let sub: Vec<f64> = x.iter().enumerate().filter_map(|(i, &v)| (i != skip).then_some(v)).collect();
        jack.push(sample_mean_stat(&sub).unwrap());
    }
    let accel = bca_jackknife_acceleration(&jack).unwrap();
    let case_a = bca_adjusted_quantiles(0.5, accel, ConfidenceLevel::DEFAULT_95).unwrap();
    let case_b = bca_adjusted_quantiles(0.65, accel, ConfidenceLevel::DEFAULT_95).unwrap();

    let perc_x = bootstrap_ci_one_sample(
        &x,
        ConfidenceLevel::DEFAULT_95,
        BootstrapCiSpec { method: BootstrapCiMethod::Percentile, resamples: 9_999, seed: 2026 },
        sample_mean_stat,
    )
    .unwrap();
    let bca_x = bootstrap_ci_one_sample(
        &x,
        ConfidenceLevel::DEFAULT_95,
        BootstrapCiSpec { method: BootstrapCiMethod::Bca, resamples: 9_999, seed: 2026 },
        sample_mean_stat,
    )
    .unwrap();
    assert!(bca_x.lower > perc_x.lower && bca_x.upper > perc_x.upper, "BCa shifts right-skewed CI upward");
    r_oracles.assert_case(
        "bootstrap_one_sample_r_boot_ci",
        &[("perc_lo", perc_x.lower.into()), ("perc_hi", perc_x.upper.into()), ("bca_lo", bca_x.lower.into()), ("bca_hi", bca_x.upper.into())],
    );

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
    let bca_2g = bootstrap_ci_two_sample(
        &g2,
        &g1,
        ConfidenceLevel::DEFAULT_95,
        BootstrapCiSpec { method: BootstrapCiMethod::Bca, resamples: 9_999, seed: 2026 },
        two_group_mean_diff_stat,
    )
    .unwrap();
    py_oracles.assert_case(
        "bootstrap_bca_mpmath_and_scipy",
        &[
            ("theta_hat", theta_hat.into()),
            ("accel", accel.into()),
            ("case_a_z0", case_a.z0.into()),
            ("case_a_alpha1", case_a.alpha1.into()),
            ("case_a_alpha2", case_a.alpha2.into()),
            ("case_b_z0", case_b.z0.into()),
            ("case_b_alpha1", case_b.alpha1.into()),
            ("case_b_alpha2", case_b.alpha2.into()),
            ("two_group_diff", perc_2g.estimate.into()),
            ("scipy_perc_lo", perc_2g.lower.into()),
            ("scipy_perc_hi", perc_2g.upper.into()),
            ("scipy_bca_lo", bca_2g.lower.into()),
            ("scipy_bca_hi", bca_2g.upper.into()),
        ],
    );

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

    let py_oracles = ref_python_exact_oracles();
    let jzs_inputs: [(f64, f64, f64, f64); 9] = [
        (0.0, 20.0, 19.0, JZS_DEFAULT_PRIOR_SCALE_R),
        (2.0, 20.0, 19.0, JZS_DEFAULT_PRIOR_SCALE_R),
        (2.0, 20.0, 19.0, JZS_WIDE_PRIOR_SCALE_R),
        (2.0, 20.0, 19.0, JZS_ULTRAWIDE_PRIOR_SCALE_R),
        (2.03, 80.0, 79.0, JZS_WIDE_PRIOR_SCALE_R),
        (3.2, 9.375, 38.0, JZS_DEFAULT_PRIOR_SCALE_R),
        (25.0, 30.0, 29.0, JZS_DEFAULT_PRIOR_SCALE_R),
        (50.0, 50.0, 49.0, JZS_DEFAULT_PRIOR_SCALE_R),
        (1.5, 2.0, 1.0, JZS_DEFAULT_PRIOR_SCALE_R),
    ];
    let got_jzs: Vec<_> = jzs_inputs
        .iter()
        .map(|&(t, n_eff, df, r)| {
            let got = jzs_t_bayes_factor(t, n_eff, df, r).unwrap();
            let neg = jzs_t_bayes_factor(-t, n_eff, df, r).unwrap();
            assert_approx_eq(neg.log_bf10, got.log_bf10, 1e-12, 1e-12, "JZS symmetry");
            got
        })
        .collect();
    py_oracles.assert_case(
        "jzs_bayes_factors_mpmath_and_rouder",
        &[
            ("bf10", got_jzs.iter().map(|g| g.bf10).collect::<Vec<_>>().into()),
            ("bf01", got_jzs.iter().map(|g| g.bf01).collect::<Vec<_>>().into()),
            ("log10_bf10_0", got_jzs[0].log10_bf10.into()),
            ("log10_bf10_1", got_jzs[1].log10_bf10.into()),
            ("log10_bf10_2", got_jzs[2].log10_bf10.into()),
            ("log10_bf10_3", got_jzs[3].log10_bf10.into()),
            ("log10_bf10_5", got_jzs[5].log10_bf10.into()),
            ("log10_bf10_6", got_jzs[6].log10_bf10.into()),
            ("log10_bf10_7", got_jzs[7].log10_bf10.into()),
            ("log_bf10_25", got_jzs[6].log_bf10.into()),
            ("log_bf10_50", got_jzs[7].log_bf10.into()),
        ],
    );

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
