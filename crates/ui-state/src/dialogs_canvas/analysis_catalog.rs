//! Static searchable `Analyze...` catalog, descriptor-backed categories, unified search normalization,
//! curated table-archetype lists, and default [`AnalysisKind`] mapping.

use curvebook_doc::{
    AnalysisKind, AnalysisKindDescriptor, AnalysisKindId, AnalysisUiCategory, AncovaSpec, AreaUnderCurveSpec, BaselineOperation, BlandAltmanSpec,
    CmhSpec, CompetingRisksSpec, ContingencySpec, CoxTieMethod, CurveCalculusSpec, DescriptiveSpec, ErrorPropagationMode, FactorialAnovaSpec,
    FractionOfTotalSpec, FrequencyDistributionSpec, GlmFamily, GlmSpec, LeveneTestSpec, LinearRegressionSpec, ManovaSpec, MathTransformPreset,
    MultipleRowTestsSpec, MultiplicitySpec, MultivariateSpec, NestedAnalysisSpec, NonlinearFitSpec, NormalizeAnchor, OneWayAnovaSpec, OneWayMethod,
    OutlierSpec, PValueStackSpec, PassingBablokSpec, RocSpec, RowStatisticsSpec, SimpleLogisticSpec, SplineLowessSpec, SurvivalAnalysisSpec,
    TableKind, TransformAnalysisSpec, TwoGroupSpec,
};

// ============================================================================
// Analyze... Catalog, Search, Variable Roles, Duplicate Prompt, Cmd+Shift+P, Retarget
// ============================================================================

/// High-level grouping in the searchable `Analyze...` dialog, backed directly by
/// [`curvebook_doc::ALL_ANALYSIS_DESCRIPTORS`] (`AnalysisUiCategory`).
pub type AnalysisCategory = AnalysisUiCategory;

/// Search examples advertised in the Analyze picker search box placeholder (`R10.39`).
pub const ADVERTISED_ANALYZE_SEARCH_EXAMPLES: &[&str] = &["t-test", "ANOVA", "nonlinear", "PCA"];

/// Normalize both typed search queries and indexed catalog text with one canonical rule so
/// hyphenated, dashed, underscored, slashed, accented, and spaced variants match identically (`R10.39`).
#[must_use]
pub fn normalize_analyze_search_text(input: &str) -> String {
    crate::search_match::normalize_text(input)
}

/// Match `query` against `indexed_text` using the unified `frizbee`-backed matcher.
///
/// Single-character query tokens (such as `"t"` in `"t-test"` or `"p"` in `"p-value"`) match
/// whole normalized tokens (or prefix when it is the sole single-char query) to avoid noisy
/// mid-word false positives.
#[must_use]
pub fn analyze_search_matches(indexed_text: &str, query: &str) -> bool {
    crate::search_match::matches_filter(query, &[indexed_text])
}

/// Static descriptor for an entry shown inside `Analyze...`, backed by
/// [`curvebook_doc::ALL_ANALYSIS_DESCRIPTORS`] for identity, category, and coarse table compatibility.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AnalysisCatalogItem {
    pub id: &'static str,
    pub kind_id: AnalysisKindId,
    pub label: &'static str,
    pub keywords: &'static str,
    pub summary: &'static str,
}

impl AnalysisCatalogItem {
    /// Return the authoritative [`AnalysisKindDescriptor`] from `curvebook_doc::ALL_ANALYSIS_DESCRIPTORS`.
    #[must_use]
    pub const fn descriptor(&self) -> &'static AnalysisKindDescriptor {
        self.kind_id.descriptor()
    }

    /// Return the UI category derived directly from [`Self::descriptor`].
    #[must_use]
    pub const fn category(&self) -> AnalysisCategory {
        self.descriptor().ui_category
    }

    /// Check coarse table compatibility from [`Self::descriptor`] and apply method-specific rules
    /// when a descriptor covers multiple methods or table-restricted presets (`R10.39`).
    #[must_use]
    pub fn is_compatible_with(&self, table_kind: TableKind) -> bool {
        let desc = self.descriptor();
        if !desc.supports_table_kind(table_kind) {
            return false;
        }
        if desc.has_method_specific_table_rules {
            return default_analysis_kind_for_table(self.id, Some(table_kind), false).is_some_and(|kind| kind.is_compatible_with(table_kind));
        }
        true
    }
}

/// Complete scientific analysis catalog filtered dynamically by active table archetype and query.
pub const ANALYSIS_CATALOG: &[AnalysisCatalogItem] = &[
    AnalysisCatalogItem {
        id: "transform.math",
        kind_id: AnalysisKindId::Transform,
        label: "Transform Math (Log / Exp / Scale / Lineweaver\u{2013}Burk)",
        keywords: "transform log ln log10 log2 concentration logit probit lineweaver burk double reciprocal 1/x 1/y enzyme kinetics",
        summary: "Create a linked derived table via scalar mathematical or enzyme-kinetics reciprocal functions.",
    },
    AnalysisCatalogItem {
        id: "transform.normalize",
        kind_id: AnalysisKindId::Transform,
        label: "Normalize (0% - 100%)",
        keywords: "normalize percent baseline anchor hooked min max",
        summary: "Rescale curves or columns between control anchor endpoints.",
    },
    AnalysisCatalogItem {
        id: "transform.baseline",
        kind_id: AnalysisKindId::Transform,
        label: "Remove Baseline and Column Math",
        keywords: "baseline subtract ratio fractional control column",
        summary: "Compute difference, ratio, or percent change vs baseline columns.",
    },
    AnalysisCatalogItem {
        id: "transform.transpose",
        kind_id: AnalysisKindId::Transform,
        label: "Transpose Rows and Columns",
        keywords: "transpose flip rotate rows columns",
        summary: "Create a live linked transposed table.",
    },
    AnalysisCatalogItem {
        id: "transform.prune",
        kind_id: AnalysisKindId::Transform,
        label: "Prune Rows",
        keywords: "prune decimate downsample average window",
        summary: "Subsample or block-average noisy high-frequency recordings.",
    },
    AnalysisCatalogItem {
        id: "transform.select",
        kind_id: AnalysisKindId::Transform,
        label: "Select and Transform",
        keywords: "select subset filter query table",
        summary: "Filter rows and reshape into another analyzable table archetype.",
    },
    AnalysisCatalogItem {
        id: "transform.simulate",
        kind_id: AnalysisKindId::Transform,
        label: "Simulate Data",
        keywords: "simulate monte carlo synthetic equation noise",
        summary: "Generate deterministic or noisy replicate data from a parametric curve.",
    },
    AnalysisCatalogItem {
        id: "transform.random_sample",
        kind_id: AnalysisKindId::Transform,
        label: "Random Sample Rows",
        keywords: "sample random stratified subset rows seed reproducible",
        summary: "Draw a reproducible simple or stratified random sample of rows.",
    },
    AnalysisCatalogItem {
        id: "transform.auc",
        kind_id: AnalysisKindId::AreaUnderCurve,
        label: "Area Under the Curve",
        keywords: "auc area under curve trapezoid baseline peak kinetic partial bailer integral",
        summary: "Trapezoidal positive, negative, net, and total area under XY curves with peak detection.",
    },
    AnalysisCatalogItem {
        id: "transform.curve_calculus",
        kind_id: AnalysisKindId::CurveCalculus,
        label: "Smooth, Differentiate, or Integrate Curve",
        keywords: "smooth savitzky golay moving average lowess derivative first second cumulative integral curve calculus dy/dx",
        summary: "Savitzky-Golay, moving-average, or LOWESS smoothing, numerical derivatives (dY/dX, d2Y/dX2), and cumulative integration.",
    },
    AnalysisCatalogItem {
        id: "transform.row_statistics",
        kind_id: AnalysisKindId::RowStatistics,
        label: "Row Statistics (Replicate Summaries)",
        keywords: "row statistics summary replicates mean sd sem cv ci median quartiles percentiles geometric total sum",
        summary: "Compute per-row totals, means (SD/SEM/%CV/CI), medians (quartiles/percentiles), or geometric means across replicates.",
    },
    AnalysisCatalogItem {
        id: "transform.fraction_of_total",
        kind_id: AnalysisKindId::FractionOfTotal,
        label: "Fraction of Total",
        keywords: "fraction of total percent proportion normalize column row grand total wilson clopper pearson binomial ci",
        summary: "Express each cell as a fraction or percentage of its column, row, or grand total with optional binomial CIs.",
    },
    AnalysisCatalogItem {
        id: "stats.descriptive",
        kind_id: AnalysisKindId::DescriptiveStats,
        label: "Descriptive Statistics",
        keywords: "column statistics descriptive mean sd sem median iqr percentile shapiro-wilk d'agostino normality trimmed mean winsorized robust spread mad sn qn harrell-davis harrell davis quantile",
        summary: "Quantiles, parametric/nonparametric moments, CIs, and normality battery.",
    },
    AnalysisCatalogItem {
        id: "stats.outliers",
        kind_id: AnalysisKindId::OutlierDetection,
        label: "Identify Outliers (ROUT / Grubbs)",
        keywords: "outlier grubbs rout fdr anomaly clean",
        summary: "Single-value Grubbs or FDR-controlled ROUT outlier detection.",
    },
    AnalysisCatalogItem {
        id: "stats.two_group",
        kind_id: AnalysisKindId::TwoGroupComparison,
        label: "Two-Group and One-Sample Tests",
        keywords: "t-test t test t tests one-sample one sample one-sample wilcoxon ratio t hypothetical reference two-group unpaired welch paired mann-whitney u wilcoxon signed-rank kolmogorov smirnov lognormal effect size yuen trimmed mean paired yuen shift function doksum decile harrell-davis harrell davis",
        summary: "Compare two groups or test a sample against a reference value with parametric and nonparametric methods.",
    },
    AnalysisCatalogItem {
        id: "stats.one_way_anova",
        kind_id: AnalysisKindId::OneWayAnova,
        label: "One-Way ANOVA and Nonparametric Alternatives",
        keywords: "one-way anova multi-group brown-forsythe welch repeated measures kruskal-wallis friedman tukey dunnett fdr trimmed mean trimmed means yuen t1way winsorized",
        summary: "Compare three or more groups with multiplicity-adjusted comparisons.",
    },
    AnalysisCatalogItem {
        id: "stats.nested",
        kind_id: AnalysisKindId::NestedComparison,
        label: "Nested t-Test / Nested One-Way ANOVA",
        keywords: "nested hierarchical mixed reml biological technical replicates t-test t test anova",
        summary: "Account for biological units nested inside experimental groups.",
    },
    AnalysisCatalogItem {
        id: "stats.roc",
        kind_id: AnalysisKindId::RocCurve,
        label: "ROC Curve (DeLong CI)",
        keywords: "roc auc sensitivity specificity youden delong diagnostic",
        summary: "Receiver operating characteristic curve, AUC CI, and Youden threshold.",
    },
    AnalysisCatalogItem {
        id: "stats.factorial_anova",
        kind_id: AnalysisKindId::FactorialAnova,
        label: "Two-Way / Three-Way / Multifactor ANOVA",
        keywords: "two-way three-way factorial anova mixed reml interaction",
        summary: "Multi-factor variance decomposition with interaction and RM tests.",
    },
    AnalysisCatalogItem {
        id: "fit.linear",
        kind_id: AnalysisKindId::LinearRegression,
        label: "Linear Regression",
        keywords: "simple linear regression slope intercept r2 deming interpolate unknowns",
        summary: "Ordinary or Model II Deming regression with confidence/prediction bands.",
    },
    AnalysisCatalogItem {
        id: "stats.simple_logistic",
        kind_id: AnalysisKindId::SimpleLogisticRegression,
        label: "Simple Logistic Regression",
        keywords: "simple logistic regression binary xy odds ratio x50 profile likelihood roc tjur",
        summary: "Single-predictor binary logistic regression on XY tables with profile-likelihood CIs, X50, and ROC AUC.",
    },
    AnalysisCatalogItem {
        id: "fit.nonlinear",
        kind_id: AnalysisKindId::NonlinearRegression,
        label: "Nonlinear Regression (Curve Fit)",
        keywords: "nonlinear regression curve fit dose-response dose response ec50 ic50 4pl 5pl michaelis menten hill exponential aicc parameter contrast contrasts pairwise difference holm bh fdr interpolate interpolation standard curve unknown unknowns calibration",
        summary: "Fit 4PL/5PL dose\u{2013}response curves, enzyme kinetics, exponential, or custom nonlinear models.",
    },
    AnalysisCatalogItem {
        id: "stats.survival_km",
        kind_id: AnalysisKindId::Survival,
        label: "Kaplan\u{2013}Meier Survival Analysis",
        keywords: "survival kaplan-meier kaplan meier log-rank mantel-cox gehan breslow greenwood median",
        summary: "Product-limit survival curves, log-rank tests, and number-at-risk table.",
    },
    AnalysisCatalogItem {
        id: "stats.survival_cox",
        kind_id: AnalysisKindId::Survival,
        label: "Cox Proportional Hazards Regression",
        keywords: "cox proportional hazards hazard ratio survival efron breslow exact",
        summary: "Multivariable time-to-event hazard ratios from survival or MV tables.",
    },
    AnalysisCatalogItem {
        id: "stats.contingency",
        kind_id: AnalysisKindId::Contingency,
        label: "Contingency Table (Chi-Square / Fisher's Exact)",
        keywords: "contingency chi-square fisher exact odds ratio relative risk mcnemar trend",
        summary: "Exact and asymptotic contingency tests plus diagnostic accuracy metrics.",
    },
    AnalysisCatalogItem {
        id: "stats.ancova",
        kind_id: AnalysisKindId::Ancova,
        label: "Analysis of Covariance (ANCOVA)",
        keywords: "ancova covariance adjusted means covariate homogeneity slopes type iii group",
        summary: "One-way k-group ANCOVA with continuous covariates, slope-homogeneity test, and adjusted pairwise comparisons.",
    },
    AnalysisCatalogItem {
        id: "stats.glm",
        kind_id: AnalysisKindId::GeneralizedLinearModel,
        label: "Multiple Regression (Linear / Logistic / Poisson / Negative Binomial)",
        keywords: "multiple linear logistic poisson negative binomial negbin nb2 overdispersed glm vif odds ratio rate ratio variance inflation",
        summary: "Multivariable modeling over Multiple Variables continuous and categorical predictors.",
    },
    AnalysisCatalogItem {
        id: "stats.pca",
        kind_id: AnalysisKindId::Multivariate,
        label: "Principal Component Analysis (PCA)",
        keywords: "pca principal components scree loadings biplot parallel analysis",
        summary: "Standardized PCA with scores, loadings, and Horn parallel-analysis thresholds.",
    },
    AnalysisCatalogItem {
        id: "stats.pcr",
        kind_id: AnalysisKindId::Multivariate,
        label: "Principal Component Regression (PCR)",
        keywords: "pcr principal component regression pca predictors outcome response",
        summary: "Principal component regression with strict predictor/outcome separation.",
    },
    AnalysisCatalogItem {
        id: "stats.corr_matrix",
        kind_id: AnalysisKindId::Multivariate,
        label: "Correlation Matrix (Pearson / Spearman / Kendall)",
        keywords: "correlation matrix pearson spearman kendall tau tau_b rank heatmap xy correlation r r2 pearson r spearman rho",
        summary: "All-pairs correlation coefficients (Pearson r, Spearman rho, Kendall tau-b) with adjusted p-values.",
    },
    AnalysisCatalogItem {
        id: "stats.clustering",
        kind_id: AnalysisKindId::Multivariate,
        label: "Cluster Analysis (K-Means / Hierarchical)",
        keywords: "cluster kmeans hierarchical dendrogram",
        summary: "Unsupervised clustering of observations (raw values) or variables (standardized).",
    },
    AnalysisCatalogItem {
        id: "stats.multiple_row_t_tests",
        kind_id: AnalysisKindId::MultipleRowTTests,
        label: "Multiple Row t-Tests",
        keywords: "multiple row t-test t test t tests row by row mann-whitney u wilcoxon fdr holm sidak row-wise",
        summary: "Row-wise two-group parametric or rank comparisons with multiplicity control.",
    },
    AnalysisCatalogItem {
        id: "stats.bland_altman",
        kind_id: AnalysisKindId::BlandAltman,
        label: "Bland\u{2013}Altman Method Comparison",
        keywords: "bland altman bias limits of agreement method comparison agreement",
        summary: "Paired bias and 95% limits of agreement across two measurement methods.",
    },
    AnalysisCatalogItem {
        id: "stats.levene",
        kind_id: AnalysisKindId::LeveneTest,
        label: "Levene / Brown\u{2013}Forsythe Variance Test",
        keywords: "levene brown forsythe homogeneity equal variances variance test homoscedasticity spread median mean deviation",
        summary: "Test whether the selected columns have equal variances (median-centered Brown\u{2013}Forsythe or mean-centered Levene).",
    },
    AnalysisCatalogItem {
        id: "stats.frequency_distribution",
        kind_id: AnalysisKindId::FrequencyDistribution,
        label: "Frequency Distribution (Histogram)",
        keywords: "frequency distribution histogram bins sturges scott freedman diaconis cumulative density gaussian overlay counts percentages",
        summary: "Bin data into uniform frequency intervals, cumulative distributions, and histograms with optional Gaussian overlays.",
    },
    AnalysisCatalogItem {
        id: "stats.passing_bablok",
        kind_id: AnalysisKindId::PassingBablok,
        label: "Passing\u{2013}Bablok Regression",
        keywords: "passing bablok nonparametric method comparison slope intercept cusum",
        summary: "Rank-based Passing\u{2013}Bablok regression with exact/bootstrap CIs and CUSUM check.",
    },
    AnalysisCatalogItem {
        id: "stats.multiple_imputation",
        kind_id: AnalysisKindId::Multivariate,
        label: "Multiple Imputation (PMM)",
        keywords: "multiple imputation pmm mice missing data rubin rules",
        summary: "Chained predictive mean matching imputations pooled via Rubin's rules.",
    },
    AnalysisCatalogItem {
        id: "stats.pvalue_stack",
        kind_id: AnalysisKindId::PValueStack,
        label: "Multiple Testing p-Value Adjustment",
        keywords: "p-value p value p-values p values stack multiplicity fdr bonferroni holm sidak benjamini hochberg bky yekutieli q-value discovery",
        summary: "Adjust a column stack of raw p-values across 9 FWER/FDR procedures and flag discoveries.",
    },
    AnalysisCatalogItem {
        id: "fit.spline_lowess",
        kind_id: AnalysisKindId::FitSplineLowess,
        label: "Fit Spline / LOWESS Curve",
        keywords: "spline lowess akima smoothing cubic point to point curve interpolation nonparametric",
        summary: "Model-free XY natural cubic spline, Akima subspline, smoothing spline, LOWESS, or point-to-point curve.",
    },
    AnalysisCatalogItem {
        id: "stats.manova",
        kind_id: AnalysisKindId::Manova,
        label: "One-Way MANOVA",
        keywords: "manova multivariate anova pillai wilks lambda hotelling lawley roy sscp responses",
        summary: "One-way multivariate ANOVA across multiple responses (Pillai, Wilks, Hotelling-Lawley, Roy).",
    },
    AnalysisCatalogItem {
        id: "stats.competing_risks",
        kind_id: AnalysisKindId::CompetingRisks,
        label: "Cumulative Incidence (Competing Risks)",
        keywords: "competing risks cif cumulative incidence aalen-johansen aalen johansen gray subdistribution survival",
        summary: "Aalen\u{2013}Johansen cumulative incidence curves with Greenwood CIs and Gray's K-sample test.",
    },
    AnalysisCatalogItem {
        id: "stats.cmh",
        kind_id: AnalysisKindId::CochranMantelHaenszel,
        label: "Stratified 2x2xK (Cochran\u{2013}Mantel\u{2013}Haenszel)",
        keywords: "cmh cochran mantel haenszel stratified 2x2xk common odds ratio breslow day tarone homogeneity",
        summary: "Stratified 2x2xK CMH chi-square test, common Mantel-Haenszel OR CI, and Breslow-Day/Tarone homogeneity.",
    },
    AnalysisCatalogItem {
        id: "stats.normality",
        kind_id: AnalysisKindId::DescriptiveStats,
        label: "Normality and Lognormality Tests",
        keywords: "normality lognormality shapiro-wilk shapiro wilk d'agostino anderson darling kolmogorov smirnov qq plot likelihood",
        summary: "Run normality & lognormality tests, relative likelihood comparison, and Normal + Lognormal Q-Q plots.",
    },
];

/// Ordered short curated catalog entry IDs surfaced first when `Analyze` opens on `table_kind` (`R10.39`).
#[must_use]
pub const fn curated_entry_ids_for_table_kind(table_kind: TableKind) -> &'static [&'static str] {
    match table_kind {
        TableKind::Xy => &["fit.linear", "fit.nonlinear", "transform.auc", "stats.corr_matrix"],
        TableKind::Column => &["stats.descriptive", "stats.two_group", "stats.one_way_anova", "stats.normality"],
        TableKind::Grouped => &["stats.factorial_anova", "stats.multiple_row_t_tests", "stats.descriptive", "transform.row_statistics"],
        TableKind::Contingency => &["stats.contingency", "stats.cmh"],
        TableKind::Survival => &["stats.survival_km", "stats.competing_risks"],
        TableKind::Nested => &["stats.nested", "transform.normalize", "transform.math"],
        TableKind::MultipleVariables => &["stats.descriptive", "stats.glm", "stats.corr_matrix", "stats.pca"],
        TableKind::PartsOfWhole => &["stats.contingency", "transform.normalize", "transform.math"],
    }
}

/// Look up a static [`AnalysisCatalogItem`] by its canonical catalog identifier.
#[must_use]
pub fn catalog_item_by_id(id: &str) -> Option<&'static AnalysisCatalogItem> {
    ANALYSIS_CATALOG.iter().find(|item| item.id == id)
}

/// Return whether an MV table has both a candidate status column and a distinct candidate time
/// column (matching Engine `persist_mv_km_defaults` before inferring `mv_group_column`).
fn mv_table_can_infer_km_time_and_status(sheet: &curvebook_doc::DataSheet, selected_data_sets: &[usize]) -> bool {
    let curvebook_doc::TableArchetype::MultipleVariables(mv) = &sheet.archetype else {
        return true;
    };
    let n_vars = mv.variables.len();
    let pool: Vec<usize> =
        if selected_data_sets.is_empty() { (0..n_vars).collect() } else { selected_data_sets.iter().copied().filter(|&i| i < n_vars).collect() };
    let is_status_candidate = |i: usize| {
        mv.variables.get(i).is_some_and(|v| {
            let mut has_num = false;
            for cell in &v.cells {
                if let Some(x) = cell.active_number() {
                    if !x.is_finite() || (x != 0.0 && x != 1.0) {
                        return false;
                    }
                    has_num = true;
                }
            }
            has_num
        })
    };
    let status_candidates: Vec<usize> = pool.iter().copied().filter(|&i| is_status_candidate(i)).collect();
    let status_col = status_candidates
        .iter()
        .copied()
        .find(|&i| {
            mv.variables.get(i).is_some_and(|v| {
                let lower = v.title.to_ascii_lowercase();
                ["status", "event", "censor", "death"].iter().any(|h| lower.contains(h))
            })
        })
        .or_else(|| status_candidates.first().copied());
    let Some(status_idx) = status_col else {
        return false;
    };
    pool.iter().copied().any(|i| {
        i != status_idx
            && mv.variables.get(i).is_some_and(|v| {
                v.role != curvebook_doc::VariableRole::Categorical && v.cells.iter().filter_map(|c| c.active_number()).any(|x| x >= 0.0)
            })
    })
}

/// Default pairwise multiplicity method for a new Kaplan–Meier analysis on `sheet`:
/// [`curvebook_doc::MultiplicityMethod::HolmBonferroni`] when `>= 3` cohorts are analyzed (`SP8.4`),
/// and [`curvebook_doc::MultiplicityMethod::None`] for 1 or 2 cohorts.
#[must_use]
pub fn default_km_multiplicity_for_sheet(
    sheet: &curvebook_doc::DataSheet,
    selected_data_sets: &[usize],
    mv_group_column: Option<usize>,
    mv_group_columns: &[usize],
) -> curvebook_doc::MultiplicityMethod {
    let infer_mv_group = mv_group_column.is_none() && mv_group_columns.is_empty() && mv_table_can_infer_km_time_and_status(sheet, selected_data_sets);
    SurvivalAnalysisSpec::default_km_multiplicity_method(sheet, selected_data_sets, mv_group_column, mv_group_columns, infer_mv_group)
}

/// Default [`AnalysisKind`] for catalog entry `id` opened on `sheet` with `selected_data_sets`.
///
/// Extends [`default_analysis_kind_for_table`] with sheet-dependent defaults such as
/// Holm–Bonferroni pairwise multiplicity for Kaplan–Meier survival analyses with `>= 3` cohorts
/// (`SP8.4`), while leaving 1- or 2-cohort survival analyses unadjusted (`None`).
#[must_use]
pub fn default_analysis_kind_for_sheet(id: &str, sheet: &curvebook_doc::DataSheet, selected_data_sets: &[usize]) -> Option<AnalysisKind> {
    let is_matched = matches!(&sheet.archetype, curvebook_doc::TableArchetype::Column(col) if col.is_matched());
    let mut kind = default_analysis_kind_for_table(id, Some(sheet.kind()), is_matched)?;
    if let AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier { multiplicity, mv_group_column, mv_group_columns, .. }) = &mut kind {
        multiplicity.method = default_km_multiplicity_for_sheet(sheet, selected_data_sets, *mv_group_column, mv_group_columns);
    }
    if id == "fit.nonlinear"
        && let AnalysisKind::NonlinearRegression(fit) = &mut kind
    {
        let xs: Vec<f64> = match &sheet.archetype {
            curvebook_doc::TableArchetype::Xy(xy) => {
                (0..xy.row_count()).filter_map(|r| xy.x_summary_at(r).ok().flatten()).filter(|x| x.is_finite()).collect()
            }
            curvebook_doc::TableArchetype::MultipleVariables(mv) => mv
                .variables
                .iter()
                .find(|v| !matches!(v.role, curvebook_doc::VariableRole::Label | curvebook_doc::VariableRole::Categorical))
                .map(|v| v.cells.iter().filter_map(|c| c.active_number()).filter(|x| x.is_finite()).collect())
                .unwrap_or_default(),
            _ => Vec::new(),
        };
        if !xs.is_empty() {
            fit.equation_id = String::from(curvebook_fit::suggested_default_dose_response_equation(&xs));
        }
    }
    Some(kind)
}

/// Default [`AnalysisKind`] for catalog entry `id` opened on a `table_kind` source.
///
/// Matches [`default_analysis_kind_for_id`] except where the table decides the method: matched
/// columns (`is_matched`) are compared by a matched test, and on a Grouped table one-way ANOVA is the
/// run-blocked comparison, which needs repeated measures.
#[must_use]
pub fn default_analysis_kind_for_table(id: &str, table_kind: Option<TableKind>, is_matched: bool) -> Option<AnalysisKind> {
    if id == "stats.two_group" && is_matched {
        return Some(AnalysisKind::TwoGroupComparison(TwoGroupSpec { method: curvebook_doc::TwoGroupMethod::PairedT, ..TwoGroupSpec::default() }));
    }
    if id == "stats.one_way_anova" && (is_matched || table_kind == Some(TableKind::Grouped)) {
        return Some(AnalysisKind::OneWayAnova(OneWayAnovaSpec::for_method(OneWayMethod::RepeatedMeasures { geisser_greenhouse: true })));
    }
    default_analysis_kind_for_id(id)
}

/// Map a static catalog identifier into its default [`AnalysisKind`].
#[must_use]
pub fn default_analysis_kind_for_id(id: &str) -> Option<AnalysisKind> {
    match id {
        "transform.math" => Some(AnalysisKind::Transform(TransformAnalysisSpec::Math {
            x_transform: None,
            y_transform: Some(MathTransformPreset::Log10),
            error_propagation: ErrorPropagationMode::ReplicateEndpoints,
            pharmacology_preset: None,
            interchange_xy: false,
            zero_x_substitute: None,
            asymmetric_ci_policy: Default::default(),
        })),
        "transform.normalize" => Some(AnalysisKind::Transform(TransformAnalysisSpec::Normalize {
            zero_anchor: NormalizeAnchor::ColumnMin,
            hundred_anchor: NormalizeAnchor::ColumnMax,
            output_percent: true,
            per_data_set: true,
        })),
        "transform.baseline" => Some(AnalysisKind::Transform(TransformAnalysisSpec::RemoveBaseline {
            baseline_columns: vec![0],
            operation: BaselineOperation::Difference,
            baseline_kind: None,
            retain_unselected_columns: false,
        })),
        "transform.transpose" => Some(AnalysisKind::Transform(TransformAnalysisSpec::Transpose { swap_row_and_column_titles: true })),
        "transform.prune" => Some(AnalysisKind::Transform(TransformAnalysisSpec::PruneRows { every_k_rows: 2, average_window: false })),
        "transform.select" => Some(AnalysisKind::Transform(TransformAnalysisSpec::SelectAndTransform {
            filter_formula: None,
            target_archetype: TableKind::Xy,
            derived_columns: Vec::new(),
            complete_rows_only: false,
            subject_column: None,
            row_title_column: None,
            contingency_count_column: None,
            include_variable_name_prefixes: false,
            roles: None,
        })),
        "transform.simulate" => Some(AnalysisKind::Transform(TransformAnalysisSpec::Simulate {
            seed: 42,
            row_count: 13,
            replicates: 3,
            x_min: -9.0,
            x_max: -3.0,
            equation_id: String::from("log_agonist_vs_response_4pl"),
            parameters: Vec::new(),
            noise: curvebook_doc::SimulationNoise::None,
            simulation_mode: None,
        })),
        "transform.random_sample" => Some(AnalysisKind::Transform(TransformAnalysisSpec::RandomSample {
            seed: 1,
            sample_size: 10,
            stratify_column: None,
            proportional_allocation: true,
        })),
        "transform.auc" => Some(AnalysisKind::AreaUnderCurve(AreaUnderCurveSpec::default())),
        "transform.curve_calculus" => Some(AnalysisKind::CurveCalculus(CurveCalculusSpec::default())),
        "transform.row_statistics" => Some(AnalysisKind::RowStatistics(RowStatisticsSpec::default())),
        "transform.fraction_of_total" => Some(AnalysisKind::FractionOfTotal(FractionOfTotalSpec::default())),
        "stats.descriptive" => Some(AnalysisKind::DescriptiveStats(DescriptiveSpec::for_new_analysis())),
        "stats.normality" => Some(AnalysisKind::DescriptiveStats(DescriptiveSpec {
            run_normality_battery: true,
            normality_only: true,
            emit_qq_tabs: true,
            ..DescriptiveSpec::default()
        })),
        "stats.outliers" => Some(AnalysisKind::OutlierDetection(OutlierSpec::Rout { fdr_q_percent: 1.0 })),
        "stats.two_group" => Some(AnalysisKind::TwoGroupComparison(TwoGroupSpec::default())),
        "stats.one_way_anova" => Some(AnalysisKind::OneWayAnova(OneWayAnovaSpec::default())),
        "stats.ancova" => Some(AnalysisKind::Ancova(AncovaSpec::default())),
        "stats.nested" => Some(AnalysisKind::NestedComparison(NestedAnalysisSpec::default())),
        "stats.roc" => Some(AnalysisKind::RocCurve(RocSpec::default())),
        "stats.factorial_anova" => Some(AnalysisKind::FactorialAnova(FactorialAnovaSpec::default())),
        "fit.linear" => Some(AnalysisKind::LinearRegression(LinearRegressionSpec::default())),
        "fit.nonlinear" => Some(AnalysisKind::NonlinearRegression(Box::new(NonlinearFitSpec::new("log_agonist_vs_response_4pl")))),
        "fit.spline_lowess" => Some(AnalysisKind::FitSplineLowess(SplineLowessSpec::default())),
        "stats.survival_km" => Some(AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier {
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
            status_codes: None,
            ratio_median_ci: false,
            mv_status_columns: Vec::new(),
            mv_group_columns: Vec::new(),
            compute_rmst: false,
            rmst_horizon: None,
            reference_group: None,
            display_metric: None,
        })),
        "stats.survival_cox" => Some(AnalysisKind::Survival(SurvivalAnalysisSpec::CoxProportionalHazards {
            time_column: 0,
            status_column: 1,
            predictor_columns: vec![2],
            reference_levels: Vec::new(),
            tie_method: CoxTieMethod::Efron,
            formula: None,
            covariate_profiles: Vec::new(),
            nested_comparison: None,
            emit_cox_snell_residuals: false,
            ci_method: Default::default(),
            event_code: None,
            censored_code: None,
            treat_other_as: Default::default(),
            status_codes: None,
        })),
        "stats.contingency" => Some(AnalysisKind::Contingency(ContingencySpec::default())),
        "stats.glm" | "stats.multiple_regression" => Some(AnalysisKind::GeneralizedLinearModel(GlmSpec {
            family: GlmFamily::Linear,
            response_column: 0,
            predictor_columns: vec![1],
            reference_levels: Vec::new(),
            compute_vif: true,
            ..Default::default()
        })),
        "stats.pca" | "stats.pcr" | "pca" | "pcr" => Some(AnalysisKind::Multivariate(MultivariateSpec::Pca {
            standardize: true,
            parallel_analysis_seed: Some(42),
            pcr_outcome_column: None,
            retention_rule: Default::default(),
            emit_extra_matrices: false,
        })),
        "stats.corr_matrix" | "stats.correlation" => {
            Some(AnalysisKind::Multivariate(MultivariateSpec::CorrelationMatrix { spearman_rank: false, method: None }))
        }
        "stats.clustering" => Some(AnalysisKind::Multivariate(MultivariateSpec::Clustering {
            k_means_k: None,
            distance: curvebook_doc::ClusterDistance::default(),
            linkage: curvebook_doc::ClusterLinkage::default(),
            k_sweep_max: None,
            consensus_optimal_k: false,
            kmeans_algorithm: Default::default(),
            cluster_direction: Default::default(),
            cut_height: None,
            emit_anova_tab: false,
        })),
        "stats.multiple_row_t_tests" => Some(AnalysisKind::MultipleRowTTests(MultipleRowTestsSpec::default())),
        "stats.bland_altman" => Some(AnalysisKind::BlandAltman(BlandAltmanSpec::default())),
        "stats.passing_bablok" => Some(AnalysisKind::PassingBablok(PassingBablokSpec::default())),
        "stats.multiple_imputation" => Some(AnalysisKind::Multivariate(MultivariateSpec::MultipleImputation {
            imputations_m: 5,
            max_iters: 10,
            seed: 42,
            response_column: None,
            predictor_columns: Vec::new(),
        })),
        "stats.pvalue_stack" => Some(AnalysisKind::PValueStack(PValueStackSpec::default())),
        "stats.power" => Some(AnalysisKind::PowerAnalysis(curvebook_doc::PowerAnalysisSpec::default())),
        "stats.simple_logistic" => Some(AnalysisKind::SimpleLogisticRegression(SimpleLogisticSpec::default())),
        "stats.levene" => Some(AnalysisKind::LeveneTest(LeveneTestSpec::default())),
        "stats.frequency_distribution" => Some(AnalysisKind::FrequencyDistribution(FrequencyDistributionSpec::default())),
        "stats.manova" => Some(AnalysisKind::Manova(ManovaSpec::default())),
        "stats.competing_risks" => Some(AnalysisKind::CompetingRisks(CompetingRisksSpec::default())),
        "stats.cmh" => Some(AnalysisKind::CochranMantelHaenszel(CmhSpec::default())),
        _ => None,
    }
}

#[cfg(test)]
#[path = "analysis_catalog_parity_tests.rs"]
mod analysis_catalog_parity_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dialogs_canvas::AnalyzeDialogState;

    #[test]
    fn analyze_curation_surfaces_correlation_normality_and_row_statistics_within_budget() {
        for (tk, expected) in [
            (TableKind::Xy, &["fit.linear", "fit.nonlinear", "transform.auc", "stats.corr_matrix"][..]),
            (TableKind::Column, &["stats.descriptive", "stats.two_group", "stats.one_way_anova", "stats.normality"][..]),
            (TableKind::Grouped, &["stats.factorial_anova", "stats.multiple_row_t_tests", "stats.descriptive", "transform.row_statistics"][..]),
        ] {
            assert_eq!(curated_entry_ids_for_table_kind(tk), expected, "curated list mismatch for {tk:?}");
            let az = AnalyzeDialogState { source_table_kind: Some(tk), ..Default::default() };
            let curated_ids: Vec<&str> = az.curated_entries().into_iter().map(|item| item.id).collect();
            assert_eq!(curated_ids, expected, "compatible curated_entries mismatch for {tk:?}");
            assert!((2..=4).contains(&curated_ids.len()), "curated list out of budget for {tk:?}");
        }
    }

    #[test]
    fn analyze_catalog_search_discovers_interpolation_standard_curve_one_sample_and_xy_correlation() {
        for (tk, query, expected_id) in [
            (TableKind::Xy, "interpolate", "fit.nonlinear"),
            (TableKind::Xy, "standard curve", "fit.nonlinear"),
            (TableKind::Xy, "xy correlation", "stats.corr_matrix"),
            (TableKind::Xy, "spearman rho", "stats.corr_matrix"),
            (TableKind::Column, "one-sample wilcoxon", "stats.two_group"),
            (TableKind::Column, "ratio t", "stats.two_group"),
            (TableKind::Column, "hypothetical", "stats.two_group"),
        ] {
            let az = AnalyzeDialogState { source_table_kind: Some(tk), search_query: query.to_owned(), ..Default::default() };
            let hit_ids: Vec<&str> = az.ordered_matching_entries().into_iter().map(|item| item.id).collect();
            assert!(hit_ids.contains(&expected_id), "query `{query}` on {tk:?} must match `{expected_id}`, got {hit_ids:?}");
        }
    }

    #[test]
    fn transform_simulate_and_fit_nonlinear_sheet_defaults_match_engine() {
        assert_eq!(
            default_analysis_kind_for_id("transform.simulate"),
            Some(AnalysisKind::Transform(TransformAnalysisSpec::Simulate {
                seed: 42,
                row_count: 13,
                replicates: 3,
                x_min: -9.0,
                x_max: -3.0,
                equation_id: String::from("log_agonist_vs_response_4pl"),
                parameters: Vec::new(),
                noise: curvebook_doc::SimulationNoise::None,
                simulation_mode: None,
            }))
        );

        let mut raw_xy = curvebook_doc::XyTable::new(curvebook_doc::SubcolumnMode::Single, 1, 4).expect("xy");
        for (row, x) in [0.001, 0.01, 0.1, 1.0].into_iter().enumerate() {
            raw_xy.x_cells[row][0] = curvebook_doc::Cell::number(x);
            raw_xy.data_sets[0].cells[row][0] = curvebook_doc::Cell::number(10.0 * (row as f64 + 1.0));
        }
        let raw_sheet = curvebook_doc::DataSheet::new("xy-raw", "Raw Conc", curvebook_doc::TableArchetype::Xy(raw_xy)).expect("sheet");
        let Some(AnalysisKind::NonlinearRegression(raw_fit)) = default_analysis_kind_for_sheet("fit.nonlinear", &raw_sheet, &[]) else {
            panic!("expected nonlinear regression for raw XY");
        };
        assert_eq!(raw_fit.equation_id, "agonist_vs_response_4pl");

        let mut log_xy = curvebook_doc::XyTable::new(curvebook_doc::SubcolumnMode::Single, 1, 4).expect("xy");
        for (row, x) in [-9.0, -7.0, -5.0, -3.0].into_iter().enumerate() {
            log_xy.x_cells[row][0] = curvebook_doc::Cell::number(x);
            log_xy.data_sets[0].cells[row][0] = curvebook_doc::Cell::number(10.0 * (row as f64 + 1.0));
        }
        let log_sheet = curvebook_doc::DataSheet::new("xy-log", "Log Conc", curvebook_doc::TableArchetype::Xy(log_xy)).expect("sheet");
        let Some(AnalysisKind::NonlinearRegression(log_fit)) = default_analysis_kind_for_sheet("fit.nonlinear", &log_sheet, &[]) else {
            panic!("expected nonlinear regression for log XY");
        };
        assert_eq!(log_fit.equation_id, "log_agonist_vs_response_4pl");
    }
}
