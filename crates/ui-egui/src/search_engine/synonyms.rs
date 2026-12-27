//! Canonical English scientific aliases and localized `syn.<id>` synonym resolvers for
//! `ANALYSIS_CATALOG` (all 43 entries) and all built-in curve-fitting equations (`R36.6`, `DP2.3`,
//! `I4.3`, Decision #7).
//!
//! Strictly neutral scientific terminology (zero competitor product names per `docs/clean-room.md`).

use curvebook_fit::EquationCategory;

use crate::i18n;

/// Split a localized synonym string from `catalog.tsv` into trimmed, non-empty search phrases.
///
/// Recognizes ASCII `,` / `;` as well as Japanese `、` and Arabic `،` list separators.
pub(crate) fn split_synonym_phrases(raw: &str) -> impl Iterator<Item = &str> {
    raw.split([',', ';', '、', '،']).map(str::trim).filter(|s| !s.is_empty())
}

/// Canonical English scientific aliases for every entry in [`crate::dialogs_canvas::ANALYSIS_CATALOG`].
#[must_use]
pub fn analysis_english_aliases(catalog_id: &str) -> &'static [&'static str] {
    match catalog_id {
        "transform.math" => &[
            "transform",
            "log transform",
            "log10",
            "ln",
            "log2",
            "exp",
            "concentration",
            "logit",
            "probit",
            "Lineweaver-Burk",
            "double reciprocal",
            "reciprocal",
            "enzyme kinetics",
        ],
        "transform.normalize" => &["normalize", "0% to 100%", "percent", "rescale", "min max", "standardize response"],
        "transform.baseline" => &["baseline", "remove baseline", "subtract baseline", "background subtraction", "fold change", "ratio to control"],
        "transform.transpose" => &["transpose", "swap rows and columns", "flip table", "rotate table"],
        "transform.prune" => &["prune", "downsample", "decimate", "subsample", "bin average", "reduce rows"],
        "transform.select" => &["select and transform", "filter rows", "subset table", "reshape table"],
        "transform.simulate" => &["simulate", "Monte Carlo", "synthetic data", "mock curve", "generate data"],
        "transform.random_sample" => &["random sample", "stratified sample", "subsample rows", "random subset"],
        "transform.auc" => &["AUC", "area under curve", "trapezoid", "integral", "Bailer", "pharmacokinetics", "PK"],
        "transform.curve_calculus" => &[
            "smooth",
            "Savitzky-Golay",
            "moving average",
            "LOWESS",
            "differentiate",
            "derivative",
            "first derivative",
            "second derivative",
            "integrate",
            "cumulative integral",
            "curve calculus",
        ],
        "transform.row_statistics" => &["row statistics", "replicate summary", "row mean", "row median", "SD", "SEM", "CV", "geometric mean"],
        "transform.fraction_of_total" => &["fraction of total", "percent of total", "proportion", "relative abundance", "Wilson CI"],
        "stats.descriptive" => &[
            "descriptive statistics",
            "column statistics",
            "summary statistics",
            "mean",
            "median",
            "SD",
            "SEM",
            "IQR",
            "quartiles",
            "percentiles",
            "confidence interval",
            "Shapiro-Wilk",
        ],
        "stats.outliers" => &["outlier", "outliers", "ROUT", "Grubbs", "anomaly", "clean data", "FDR outlier"],
        "stats.two_group" => &[
            "t-test",
            "Welch",
            "Welch t-test",
            "Student t-test",
            "unpaired t-test",
            "paired t-test",
            "one-sample t-test",
            "one-sample Wilcoxon",
            "one-sample ratio t",
            "one-sample test",
            "Mann-Whitney",
            "Mann-Whitney U",
            "Wilcoxon",
            "Wilcoxon signed-rank",
            "Kolmogorov-Smirnov",
            "Cohen's d",
            "Hedges' g",
            "two-group",
        ],
        "stats.one_way_anova" => &[
            "ANOVA",
            "one-way ANOVA",
            "Welch",
            "Welch ANOVA",
            "Brown-Forsythe",
            "Kruskal-Wallis",
            "Friedman",
            "repeated measures ANOVA",
            "Tukey",
            "Dunnett",
            "Bonferroni",
            "Holm-Sidak",
            "Games-Howell",
            "Dunn",
        ],
        "stats.nested" => &["nested t-test", "nested ANOVA", "hierarchical", "mixed model", "REML", "pseudoreplication", "biological replicates"],
        "stats.roc" => &["ROC", "ROC curve", "AUC", "DeLong", "sensitivity", "specificity", "Youden", "diagnostic accuracy"],
        "stats.factorial_anova" => &[
            "two-way ANOVA",
            "three-way ANOVA",
            "factorial ANOVA",
            "mixed-effects",
            "REML",
            "interaction",
            "Geisser-Greenhouse",
            "repeated measures",
        ],
        "fit.linear" => &["linear regression", "regression", "OLS", "Deming", "slope", "intercept", "R-squared", "standard curve", "interpolate"],
        "stats.simple_logistic" => &["logistic regression", "binary regression", "odds ratio", "X50", "LD50", "ED50", "ROC AUC", "Tjur R2"],
        "fit.nonlinear" => &[
            "curve fit",
            "nonlinear regression",
            "regression",
            "dose response",
            "dose-response",
            "IC50",
            "EC50",
            "4PL",
            "5PL",
            "3PL",
            "Michaelis-Menten",
            "Hill",
            "Boltzmann",
            "Gaussian",
            "exponential",
            "AICc",
            "extra sum-of-squares F test",
            "interpolate",
            "interpolation",
            "standard curve",
            "interpolate unknowns",
        ],
        "stats.survival_km" => &[
            "Kaplan-Meier",
            "survival",
            "survival analysis",
            "log-rank",
            "Mantel-Cox",
            "Gehan-Breslow-Wilcoxon",
            "time to event",
            "median survival",
            "hazard ratio",
            "Greenwood CI",
        ],
        "stats.survival_cox" => {
            &["Cox", "Cox regression", "proportional hazards", "hazard ratio", "survival", "forest plot", "time to event", "Efron", "Breslow"]
        }
        "stats.contingency" => &[
            "contingency table",
            "chi-square",
            "Fisher's exact",
            "Fisher exact",
            "odds ratio",
            "relative risk",
            "McNemar",
            "sensitivity",
            "specificity",
            "2x2",
        ],
        "stats.ancova" => &["ANCOVA", "analysis of covariance", "covariate", "adjusted means", "homogeneity of slopes"],
        "stats.glm" => &[
            "multiple regression",
            "GLM",
            "generalized linear model",
            "multiple linear regression",
            "multiple logistic regression",
            "Poisson regression",
            "negative binomial",
            "VIF",
            "odds ratio",
            "rate ratio",
        ],
        "stats.pca" => &["PCA", "principal component analysis", "scree plot", "loadings", "biplot", "parallel analysis", "dimensionality reduction"],
        "stats.pcr" => &["PCR", "principal component regression", "PCA regression", "collinearity"],
        "stats.corr_matrix" => {
            &["correlation", "correlation matrix", "Pearson", "Spearman", "Kendall", "heatmap", "correlation heatmap", "rank correlation"]
        }
        "stats.clustering" => &["clustering", "cluster analysis", "k-means", "hierarchical clustering", "dendrogram", "Ward", "heatmap"],
        "stats.multiple_row_t_tests" => &[
            "multiple t-tests",
            "row t-tests",
            "volcano",
            "volcano plot",
            "FDR",
            "Benjamini-Hochberg",
            "Holm-Sidak",
            "Mann-Whitney",
            "differential expression",
        ],
        "stats.bland_altman" => &["Bland-Altman", "method comparison", "limits of agreement", "bias plot", "agreement"],
        "stats.levene" => &["Levene", "Brown-Forsythe", "homogeneity of variance", "equal variances", "homoscedasticity"],
        "stats.frequency_distribution" => &["histogram", "frequency distribution", "bins", "cumulative distribution", "ECDF", "density"],
        "stats.passing_bablok" => &["Passing-Bablok", "method comparison", "nonparametric regression", "CUSUM"],
        "stats.multiple_imputation" => &["multiple imputation", "MICE", "PMM", "missing data", "Rubin's rules"],
        "stats.pvalue_stack" => {
            &["p-value adjustment", "multiplicity", "FDR", "FWER", "Bonferroni", "Holm", "Sidak", "Benjamini-Hochberg", "q-value"]
        }
        "fit.spline_lowess" => &["spline", "LOWESS", "Akima", "cubic spline", "smoothing spline", "curve smoothing", "interpolation"],
        "stats.manova" => &["MANOVA", "multivariate ANOVA", "Pillai", "Wilks lambda", "Hotelling-Lawley", "Roy"],
        "stats.competing_risks" => &["competing risks", "Aalen-Johansen", "cumulative incidence", "CIF", "Gray's test", "survival"],
        "stats.cmh" => &["CMH", "Cochran-Mantel-Haenszel", "stratified 2x2", "common odds ratio", "forest plot", "Breslow-Day", "Tarone"],
        "stats.normality" => {
            &["normality", "lognormality", "Shapiro-Wilk", "D'Agostino-Pearson", "Anderson-Darling", "Kolmogorov-Smirnov", "Q-Q plot"]
        }
        _ => &[],
    }
}

/// Collect localized search synonym phrases for an `ANALYSIS_CATALOG` entry in `locale`.
///
/// Combines `syn.<catalog_id>` phrases from `catalog.tsv` with any legacy `analysis.*` keys.
#[must_use]
pub fn analysis_localized_synonyms(locale: &str, catalog_id: &str) -> Vec<&'static str> {
    let mut phrases = Vec::new();
    if let Some(raw) = i18n::synonym_for_locale(locale, catalog_id) {
        phrases.extend(split_synonym_phrases(raw));
    }
    let legacy_keys: &[&str] = match catalog_id {
        "stats.one_way_anova" => &["analysis.one_way_anova"],
        "stats.survival_km" => &["analysis.kaplan_meier"],
        "fit.nonlinear" => &["analysis.nonlinear_regression", "analysis.dose_response"],
        "transform.baseline" => &["analysis.remove_baseline"],
        _ => &[],
    };
    for key in legacy_keys {
        if let Some(lbl) = i18n::try_tr(locale, key)
            && !phrases.contains(&lbl)
        {
            phrases.push(lbl);
        }
    }
    phrases
}

/// Map a built-in [`EquationCategory`] to its `syn.eq.cat.*` suffix key in `catalog.tsv` (without
/// the leading `"syn."` prefix).
#[must_use]
pub const fn equation_category_synonym_key(category: EquationCategory) -> &'static str {
    match category {
        EquationCategory::DoseResponseStimulation => "eq.cat.dose_response_stimulation",
        EquationCategory::DoseResponseInhibition => "eq.cat.dose_response_inhibition",
        EquationCategory::ReceptorBinding => "eq.cat.receptor_binding",
        EquationCategory::EnzymeKinetics => "eq.cat.enzyme_kinetics",
        EquationCategory::Exponential => "eq.cat.exponential",
        EquationCategory::Polynomial => "eq.cat.polynomial",
        EquationCategory::Gaussian => "eq.cat.gaussian",
        EquationCategory::SineWave => "eq.cat.sine_wave",
        EquationCategory::Growth => "eq.cat.growth",
        EquationCategory::Peak => "eq.cat.peak",
        EquationCategory::StandardCurve => "eq.cat.standard_curve",
        EquationCategory::Radiobiology => "eq.cat.radiobiology",
        EquationCategory::NistBenchmark => "eq.cat.nist_benchmark",
        EquationCategory::UserDefined => "",
    }
}

struct EquationPatternRule {
    exact_ids: &'static [&'static str],
    substrings: &'static [&'static str],
    values: &'static [&'static str],
}

impl EquationPatternRule {
    fn matches(&self, eq_id: &str) -> bool {
        self.exact_ids.contains(&eq_id) || self.substrings.iter().any(|sub| eq_id.contains(sub))
    }
}

const EQUATION_FAMILY_RULES: &[EquationPatternRule] = &[
    EquationPatternRule { exact_ids: &["classic_sigmoidal_dose_response_variable_slope"], substrings: &["_4pl"], values: &["eq.4pl", "eq.hill"] },
    EquationPatternRule { exact_ids: &[], substrings: &["_5pl"], values: &["eq.5pl", "eq.hill"] },
    EquationPatternRule { exact_ids: &["classic_sigmoidal_dose_response"], substrings: &["_3pl"], values: &["eq.3pl"] },
    EquationPatternRule { exact_ids: &[], substrings: &["hill", "allosteric_sigmoidal", "normalized_var"], values: &["eq.hill"] },
    EquationPatternRule {
        exact_ids: &["michaelis_menten", "kcat_enzyme_kinetics"],
        substrings: &["inhibition", "morrison"],
        values: &["eq.michaelis_menten"],
    },
    EquationPatternRule { exact_ids: &[], substrings: &["boltzmann"], values: &["eq.boltzmann"] },
    EquationPatternRule { exact_ids: &[], substrings: &["schild"], values: &["eq.schild"] },
    EquationPatternRule { exact_ids: &[], substrings: &["fit_ki", "competition"], values: &["eq.cheng_prusoff"] },
    EquationPatternRule { exact_ids: &[], substrings: &["gompertz"], values: &["eq.gompertz"] },
    EquationPatternRule { exact_ids: &[], substrings: &["lorentzian"], values: &["eq.lorentzian"] },
    EquationPatternRule { exact_ids: &[], substrings: &["decay", "dissoc"], values: &["eq.decay"] },
];

const EQUATION_ALIAS_RULES: &[EquationPatternRule] = &[
    EquationPatternRule {
        exact_ids: &["classic_sigmoidal_dose_response_variable_slope"],
        substrings: &["_4pl"],
        values: &["4PL", "four-parameter logistic", "variable Hill slope", "Hill equation", "Hill"],
    },
    EquationPatternRule {
        exact_ids: &[],
        substrings: &["_5pl"],
        values: &["5PL", "five-parameter logistic", "asymmetric sigmoid", "Richards", "Hill"],
    },
    EquationPatternRule {
        exact_ids: &["classic_sigmoidal_dose_response"],
        substrings: &["_3pl"],
        values: &["3PL", "three-parameter logistic", "standard slope", "sigmoidal"],
    },
    EquationPatternRule {
        exact_ids: &[],
        substrings: &["agonist", "ec50", "_ecf", "sigmoidal_dose_response"],
        values: &["EC50", "dose response", "dose-response", "potency"],
    },
    EquationPatternRule {
        exact_ids: &[],
        substrings: &["inhibitor", "ic50", "logic50"],
        values: &["IC50", "inhibition", "dose response", "dose-response"],
    },
    EquationPatternRule { exact_ids: &[], substrings: &["_ecf"], values: &["EC80", "EC90", "ECanything", "ECf"] },
    EquationPatternRule { exact_ids: &[], substrings: &["bell_shaped"], values: &["hormesis", "U-shaped", "inverted U", "biphasic"] },
    EquationPatternRule { exact_ids: &[], substrings: &["schild"], values: &["Schild", "Gaddum-Schild", "pA2", "Kb", "competitive antagonism"] },
    EquationPatternRule {
        exact_ids: &[],
        substrings: &["operational_model"],
        values: &["Black-Leff", "tau", "transducer ratio", "efficacy", "partial agonist"],
    },
    EquationPatternRule { exact_ids: &[], substrings: &["fit_ki"], values: &["Cheng-Prusoff", "Ki", "affinity", "competitive binding"] },
    EquationPatternRule { exact_ids: &[], substrings: &["motulsky_mahan"], values: &["Motulsky-Mahan", "residence time", "koff", "kon"] },
    EquationPatternRule { exact_ids: &[], substrings: &["hill", "allosteric_sigmoidal"], values: &["Hill", "Hill slope", "cooperativity"] },
    EquationPatternRule {
        exact_ids: &["michaelis_menten"],
        substrings: &[],
        values: &["Michaelis-Menten", "Km", "Vmax", "hyperbola", "enzyme kinetics"],
    },
    EquationPatternRule { exact_ids: &["kcat_enzyme_kinetics"], substrings: &[], values: &["kcat", "turnover number", "Michaelis-Menten", "Km"] },
    EquationPatternRule { exact_ids: &[], substrings: &["morrison"], values: &["Morrison", "tight binding", "Ki", "IC50"] },
    EquationPatternRule { exact_ids: &[], substrings: &["substrate_inhibition"], values: &["substrate inhibition", "Ki", "Km", "Vmax"] },
    EquationPatternRule {
        exact_ids: &[],
        substrings: &["boltzmann"],
        values: &["Boltzmann", "V50", "electrophysiology", "patch clamp", "sigmoidal", "activation curve"],
    },
    EquationPatternRule { exact_ids: &[], substrings: &["gompertz"], values: &["Gompertz", "tumor growth", "bacterial growth", "S-curve"] },
    EquationPatternRule { exact_ids: &[], substrings: &["logistic_growth"], values: &["Verhulst", "carrying capacity", "S-curve"] },
    EquationPatternRule { exact_ids: &[], substrings: &["malthusian"], values: &["Malthusian", "exponential growth", "doubling time"] },
    EquationPatternRule {
        exact_ids: &[],
        substrings: &["decay", "dissoc"],
        values: &["exponential decay", "exponential", "half-life", "tau", "washout"],
    },
    EquationPatternRule { exact_ids: &[], substrings: &["association"], values: &["exponential association", "exponential", "kobs", "onset"] },
    EquationPatternRule { exact_ids: &[], substrings: &["gaussian"], values: &["Gaussian", "bell curve", "normal distribution", "peak"] },
    EquationPatternRule { exact_ids: &[], substrings: &["lorentzian"], values: &["Lorentzian", "Cauchy", "spectroscopy peak", "FWHM"] },
    EquationPatternRule { exact_ids: &[], substrings: &["weibull"], values: &["Weibull", "skewed peak"] },
    EquationPatternRule { exact_ids: &[], substrings: &["sine", "sinc"], values: &["oscillation", "periodic", "circadian", "frequency", "phase"] },
    EquationPatternRule { exact_ids: &[], substrings: &["polynomial_2", "poly_2"], values: &["quadratic", "parabola", "second order polynomial"] },
    EquationPatternRule { exact_ids: &[], substrings: &["polynomial_3", "poly_3"], values: &["cubic", "third order polynomial"] },
    EquationPatternRule { exact_ids: &[], substrings: &["polynomial_4", "poly_4"], values: &["quartic", "fourth order polynomial"] },
    EquationPatternRule {
        exact_ids: &["straight_line", "line_through_origin"],
        substrings: &["poly_1"],
        values: &["linear", "straight line", "slope", "intercept"],
    },
    EquationPatternRule { exact_ids: &[], substrings: &["probit"], values: &["probit", "LD50", "dose-response", "bioassay"] },
    EquationPatternRule { exact_ids: &[], substrings: &["power_law", "power_series"], values: &["allometric", "scaling law", "Freundlich"] },
    EquationPatternRule { exact_ids: &[], substrings: &["pade"], values: &["Pade", "rational function"] },
    EquationPatternRule {
        exact_ids: &[],
        substrings: &["segmental_linear", "hinge"],
        values: &["piecewise linear", "breakpoint", "biphasic linear"],
    },
    EquationPatternRule {
        exact_ids: &[],
        substrings: &["linear_quadratic"],
        values: &["LQ model", "alpha/beta", "radiobiology", "clonogenic survival"],
    },
    EquationPatternRule { exact_ids: &[], substrings: &["nist_"], values: &["NIST StRD", "NIST", "reference benchmark", "nonlinear benchmark"] },
];

fn collect_matching_rules(eq_id: &str, rules: &[EquationPatternRule]) -> Vec<&'static str> {
    let mut out = Vec::new();
    for rule in rules {
        if rule.matches(eq_id) {
            for &val in rule.values {
                if !out.contains(&val) {
                    out.push(val);
                }
            }
        }
    }
    out
}

/// Return the specific named equation-family synonym keys (`"eq.*"`, without `"syn."`) that apply
/// to `eq_id`.
#[must_use]
pub fn equation_family_synonym_keys(eq_id: &str) -> Vec<&'static str> {
    collect_matching_rules(eq_id, EQUATION_FAMILY_RULES)
}

/// Equation-specific canonical English scientific aliases (high specificity; ranked above broad
/// category aliases).
#[must_use]
pub fn equation_specific_english_aliases(eq_id: &str) -> Vec<&'static str> {
    collect_matching_rules(eq_id, EQUATION_ALIAS_RULES)
}

/// Category-level canonical English aliases guaranteeing every built-in equation has meaningful
/// English search terms.
#[must_use]
pub const fn equation_category_english_aliases(category: EquationCategory) -> &'static [&'static str] {
    match category {
        EquationCategory::DoseResponseStimulation => &["dose response", "agonist", "EC50", "sigmoid", "pharmacology", "curve fit"],
        EquationCategory::DoseResponseInhibition => &["dose response", "inhibitor", "IC50", "antagonist", "pharmacology", "curve fit"],
        EquationCategory::ReceptorBinding => &["receptor binding", "radioligand", "Bmax", "Kd", "Ki", "saturation", "competition"],
        EquationCategory::EnzymeKinetics => &["enzyme kinetics", "Michaelis-Menten", "Km", "Vmax", "kcat", "catalysis"],
        EquationCategory::Exponential => &["exponential", "decay", "association", "half-life", "rate constant", "kinetics"],
        EquationCategory::Polynomial => &["polynomial", "curve fit", "standard curve", "degree"],
        EquationCategory::Gaussian => &["Gaussian", "normal", "bell curve", "cumulative distribution"],
        EquationCategory::SineWave => &["sine wave", "oscillation", "periodic", "wavelength", "amplitude"],
        EquationCategory::Growth => &["growth curve", "population growth", "sigmoid", "asymptote"],
        EquationCategory::Peak => &["peak", "chromatography", "spectroscopy", "deconvolution"],
        EquationCategory::StandardCurve => &["standard curve", "calibration", "assay", "interpolation"],
        EquationCategory::Radiobiology => &["radiobiology", "radiation survival", "linear-quadratic", "dose Gy"],
        EquationCategory::NistBenchmark => &["NIST StRD", "benchmark", "validation", "nonlinear regression"],
        EquationCategory::UserDefined => &["custom equation", "user equation"],
    }
}

/// Combined canonical English aliases for a built-in equation (specific + category).
#[must_use]
pub fn equation_english_aliases(eq_id: &str, category: EquationCategory) -> Vec<&'static str> {
    let mut out = equation_specific_english_aliases(eq_id);
    for &alias in equation_category_english_aliases(category) {
        if !out.contains(&alias) {
            out.push(alias);
        }
    }
    out
}

/// Localized search synonym phrases for a built-in equation in `locale`, separated into
/// `(family_phrases, category_phrases)` so specific named families outrank broad categories.
#[must_use]
pub fn equation_localized_synonyms(locale: &str, eq_id: &str, category: EquationCategory) -> (Vec<&'static str>, Vec<&'static str>) {
    let mut family = Vec::new();
    for key in equation_family_synonym_keys(eq_id) {
        if let Some(raw) = i18n::synonym_for_locale(locale, key) {
            for phrase in split_synonym_phrases(raw) {
                if !family.contains(&phrase) {
                    family.push(phrase);
                }
            }
        }
    }
    let mut cat = Vec::new();
    let cat_key = equation_category_synonym_key(category);
    if !cat_key.is_empty()
        && let Some(raw) = i18n::synonym_for_locale(locale, cat_key)
    {
        for phrase in split_synonym_phrases(raw) {
            if !family.contains(&phrase) && !cat.contains(&phrase) {
                cat.push(phrase);
            }
        }
    }
    (family, cat)
}
