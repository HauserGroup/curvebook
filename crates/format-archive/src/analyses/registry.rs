use std::fmt;

use super::crosswalk::{DS, NL, OW, TT, TW};
use super::translate::{JsonMap, get_bool, get_obj, get_str};

/// Minimum corpus-compared analyses required to promote a `.prism` analysis design to live recompute.
pub const MIN_VERIFIED_DESIGN_ANALYSES: usize = 20;

/// Minimum distinct corpus source records required to promote a `.prism` analysis design.
pub const MIN_VERIFIED_DESIGN_SOURCES: usize = 2;

/// Numerator of the minimum full-agreement ratio (`99 / 100` = 99%) required to promote a design.
pub const MIN_VERIFIED_DESIGN_AGREEMENT_NUM: usize = 99;

/// Denominator of the minimum full-agreement ratio (`99 / 100` = 99%) required to promote a design.
pub const MIN_VERIFIED_DESIGN_AGREEMENT_DEN: usize = 100;

/// Verification status for a translated foreign `.prism` analysis design (§5.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AnalysisVerificationStatus {
    /// Recomputed CurveBook outputs matched cached corpus results within tolerance across the
    /// promotion bar AND CurveBook's own statistical kernel passes its textbook D1 oracle.
    CorpusVerified,
    /// Parameter mapping is documented and implemented, but live translation remains off by default
    /// until corpus-wide cached-vs-recomputed verification clears the per-design promotion bar.
    Unverified,
}

/// Data-driven specification mapping one external `.prism` `analysisClass` identifier to CurveBook
/// semantics with a textbook justification and numeric comparison tolerance (§5.2).
///
/// Per-design promotion status lives in [`VERIFIED_ANALYSIS_DESIGNS`], keyed by
/// [`AnalysisDesignKey`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AnalysisMappingRow {
    /// Exact external `analysisClass` wire identifier (for example `"TRNSFORM"` or `"ONE_WAY_ANOVA"`).
    pub foreign_class: &'static str,
    /// Target CurveBook `AnalysisKind` family label.
    pub curvebook_kind_label: &'static str,
    /// Textbook statistical or mathematical definition justifying semantic equivalence.
    pub justification: &'static str,
    /// Documented relative tolerance for cached-vs-recomputed scalar agreement checks.
    pub relative_tolerance: f64,
    /// Documented absolute tolerance for cached-vs-recomputed scalar agreement checks near zero.
    pub absolute_tolerance: f64,
}

/// Complete data-driven mapping table covering the 11 corpus-observed `.prism` analysis classes.
///
/// Live-recompute promotion is decided per design in [`VERIFIED_ANALYSIS_DESIGNS`]; any design not
/// listed there (or carrying blocking options) imports as a read-only v9 `ResultSheet` snapshot.
pub const ANALYSIS_MAPPINGS: &[AnalysisMappingRow] = &[
    AnalysisMappingRow {
        foreign_class: "T_TESTS_AND_NONPARAMETRIC",
        curvebook_kind_label: "TwoGroupComparison",
        justification: "Student (1908) pooled t-test, Welch (1947) unequal-variance t-test, Mann & Whitney (1947) rank-sum test, Wilcoxon (1945) / Pratt (1959) signed-rank test, and Smirnov (1948) two-sample KS test.",
        relative_tolerance: 1e-6,
        absolute_tolerance: 1e-9,
    },
    AnalysisMappingRow {
        foreign_class: "ONE_WAY_ANOVA",
        curvebook_kind_label: "OneWayAnova",
        justification: "Fisher (1925) one-way ANOVA, Brown & Forsythe (1974) / Welch (1951) heteroscedastic ANOVA, Greenhouse & Geisser (1959) RM ANOVA, Kruskal & Wallis (1952), and Friedman (1937).",
        relative_tolerance: 1e-6,
        absolute_tolerance: 1e-9,
    },
    AnalysisMappingRow {
        foreign_class: "TWO_WAY_ANOVA",
        curvebook_kind_label: "FactorialAnova",
        justification: "Maxwell, Delaney, & Kelley (2017) Type III factorial ANOVA and Kenward & Roger (1997) REML linear mixed-effects models for repeated-measures factorial designs.",
        relative_tolerance: 1e-5,
        absolute_tolerance: 1e-8,
    },
    AnalysisMappingRow {
        foreign_class: "NONLINEAR_REGRESSION",
        curvebook_kind_label: "NonlinearRegression",
        justification: "More (1978) Levenberg-Marquardt nonlinear least squares, Motulsky & Christopoulos (2004) profile-likelihood and Wald parameter intervals, and Motulsky & Brown (2006) ROUT outlier detection.",
        relative_tolerance: 1e-4,
        absolute_tolerance: 1e-7,
    },
    AnalysisMappingRow {
        foreign_class: "NORMALITY_TESTS",
        curvebook_kind_label: "DescriptiveStats",
        justification: "Shapiro & Wilk (1965) / Royston (1995), D'Agostino & Pearson (1973) omnibus K^2, Anderson & Darling (1954) A^2*, and Lilliefors (1967) normality and lognormality tests.",
        relative_tolerance: 1e-5,
        absolute_tolerance: 1e-8,
    },
    AnalysisMappingRow {
        foreign_class: "TRNSFORM",
        curvebook_kind_label: "Transform::Math",
        justification: "Element-wise scalar mathematical transforms (log10, ln, exp10, exp, reciprocal, sqrt, square, logit, probit, arcsin-sqrt, affine scaling) with endpoint or first-order delta-method error propagation.",
        relative_tolerance: 1e-9,
        absolute_tolerance: 1e-12,
    },
    AnalysisMappingRow {
        foreign_class: "NORMALIZE",
        curvebook_kind_label: "Transform::Normalize",
        justification: "Linear rescaling (y - a0) / (a100 - a0) onto [0%, 100%] or [0, 1] using column extrema, boundary rows, or fixed numeric anchors.",
        relative_tolerance: 1e-9,
        absolute_tolerance: 1e-12,
    },
    AnalysisMappingRow {
        foreign_class: "DESCRIPTIVE_STATISTICS",
        curvebook_kind_label: "DescriptiveStats",
        justification: "Univariate sample moments (mean, SD, SEM, CV, skewness, kurtosis, geometric mean), Hyndman & Fan (1996) Type-7 quantiles, and Student-t confidence intervals.",
        relative_tolerance: 1e-6,
        absolute_tolerance: 1e-9,
    },
    AnalysisMappingRow {
        foreign_class: "AREA_UNDER_CURVE",
        curvebook_kind_label: "AreaUnderCurve",
        justification: "Composite trapezoidal quadrature above a fixed or first-point baseline with peak filtering and Bailer (1988) independent-cohort AUC standard error.",
        relative_tolerance: 1e-6,
        absolute_tolerance: 1e-9,
    },
    AnalysisMappingRow {
        foreign_class: "IDENTIFY_OUTLIERS",
        curvebook_kind_label: "OutlierDetection",
        justification: "Grubbs (1969) extreme studentized deviate (single and iterative ESD) and Motulsky & Brown (2006) univariate ROUT FDR outlier detection.",
        relative_tolerance: 1e-6,
        absolute_tolerance: 1e-9,
    },
    AnalysisMappingRow {
        foreign_class: "SURVIVAL",
        curvebook_kind_label: "Survival::KaplanMeier",
        justification: "Kaplan & Meier (1958) product-limit survival estimator, Mantel (1966) log-rank test, Gehan (1965) / Breslow (1970) generalized Wilcoxon test, Tarone (1975) trend test, and Kalbfleisch & Prentice (2002) log-log Greenwood CIs.",
        relative_tolerance: 1e-6,
        absolute_tolerance: 1e-9,
    },
];

/// Look up the [`AnalysisMappingRow`] for an external `analysisClass` identifier.
#[must_use]
pub fn find_analysis_mapping(foreign_class: &str) -> Option<&'static AnalysisMappingRow> {
    ANALYSIS_MAPPINGS.iter().find(|row| row.foreign_class.eq_ignore_ascii_case(foreign_class.trim()))
}

/// Tail qualifier for an external `.prism` analysis design key.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum DesignTail {
    /// Analysis class has no one-tailed vs. two-tailed option.
    NotApplicable,
    /// Two-tailed hypothesis test (`P_VALUE_TWO_TAILED` or absent default).
    TwoTailed,
    /// One-tailed hypothesis test (`P_VALUE_ONE_TAILED`).
    OneTailed,
}

/// Canonical per-design key identifying an external `.prism` analysis configuration for
/// corpus verification and live-recompute promotion.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct AnalysisDesignKey {
    pub foreign_class: String,
    pub experimental_design: Option<String>,
    pub tail: DesignTail,
    pub post_test_family: Option<String>,
    pub post_test: Option<String>,
}

impl AnalysisDesignKey {
    /// Stable canonical label shared between `curvebook-format` and `xtask interop-corpus`.
    #[must_use]
    pub fn canonical_label(&self) -> String {
        self.to_string()
    }
}

impl fmt::Display for AnalysisDesignKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.foreign_class)?;
        if let Some(design) = &self.experimental_design {
            write!(f, " | {design}")?;
        }
        match self.tail {
            DesignTail::NotApplicable => {}
            DesignTail::TwoTailed => f.write_str(" | two-tailed")?,
            DesignTail::OneTailed => f.write_str(" | one-tailed")?,
        }
        match (&self.post_test_family, &self.post_test) {
            (Some(family), Some(test)) => write!(f, " | {family}:{test}")?,
            (Some(family), None) => write!(f, " | {family}:<none>")?,
            (None, Some(test)) => write!(f, " | <none>:{test}")?,
            (None, None) => {}
        }
        Ok(())
    }
}

/// Corpus evidence snapshot justifying live-recompute promotion for one [`VerifiedAnalysisDesign`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CorpusDesignEvidence {
    pub analyses_compared: usize,
    pub distinct_source_records: usize,
    pub analyses_fully_agreed: usize,
    pub verified_on: &'static str,
}

impl CorpusDesignEvidence {
    /// Returns `true` iff this design clears all promotion thresholds (`>= 20` analyses compared,
    /// `>= 2` distinct source records, `>= 99%` full agreement, and a non-empty verification date).
    #[must_use]
    pub const fn meets_bar(&self) -> bool {
        if self.analyses_compared < MIN_VERIFIED_DESIGN_ANALYSES
            || self.distinct_source_records < MIN_VERIFIED_DESIGN_SOURCES
            || self.analyses_fully_agreed > self.analyses_compared
            || self.verified_on.is_empty()
        {
            return false;
        }
        let lhs = (self.analyses_fully_agreed as u128) * (MIN_VERIFIED_DESIGN_AGREEMENT_DEN as u128);
        let rhs = (self.analyses_compared as u128) * (MIN_VERIFIED_DESIGN_AGREEMENT_NUM as u128);
        lhs >= rhs
    }
}

/// Declarative row authorizing default live-recompute promotion for one corpus-verified `.prism`
/// analysis design.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VerifiedAnalysisDesign {
    pub foreign_class: &'static str,
    pub experimental_design: Option<&'static str>,
    pub tail: DesignTail,
    pub post_test_family: Option<&'static str>,
    pub post_test: Option<&'static str>,
    pub requires_pairwise_check: bool,
    pub evidence: CorpusDesignEvidence,
    pub notes: &'static str,
}

impl VerifiedAnalysisDesign {
    /// Owned [`AnalysisDesignKey`] corresponding to this static table row.
    #[must_use]
    pub fn design_key(&self) -> AnalysisDesignKey {
        AnalysisDesignKey {
            foreign_class: self.foreign_class.to_owned(),
            experimental_design: self.experimental_design.map(str::to_owned),
            tail: self.tail,
            post_test_family: self.post_test_family.map(str::to_owned),
            post_test: self.post_test.map(str::to_owned),
        }
    }
}

/// Corpus-verified `.prism` analysis designs cleared for default live recomputation.
///
/// Every entry was empirically audited against the local interop corpus via
/// `cargo xtask interop-corpus --strict --observe` and clears all three promotion bars
/// (`>= 20` analyses compared, `>= 2` distinct source records, `>= 99%` full agreement, plus
/// non-zero pairwise agreement checks for post-test designs).
pub const VERIFIED_ANALYSIS_DESIGNS: &[VerifiedAnalysisDesign] = &[
    VerifiedAnalysisDesign {
        foreign_class: TT,
        experimental_design: Some("UNPAIRED_T_TEST"),
        tail: DesignTail::TwoTailed,
        post_test_family: None,
        post_test: None,
        requires_pairwise_check: false,
        evidence: CorpusDesignEvidence { analyses_compared: 571, distinct_source_records: 39, analyses_fully_agreed: 570, verified_on: "2026-11-27" },
        notes: "1/571 disagreement audited as stale cached results.json; direct recomputation from raw archive data.csv matches CurveBook to 12+ digits.",
    },
    VerifiedAnalysisDesign {
        foreign_class: TT,
        experimental_design: Some("PAIRED_T_TEST"),
        tail: DesignTail::TwoTailed,
        post_test_family: None,
        post_test: None,
        requires_pairwise_check: false,
        evidence: CorpusDesignEvidence { analyses_compared: 213, distinct_source_records: 13, analyses_fully_agreed: 213, verified_on: "2026-11-27" },
        notes: "100% agreement across all compared paired t-test scalars (|t| and two-tailed p).",
    },
    VerifiedAnalysisDesign {
        foreign_class: TT,
        experimental_design: Some("WELCH_T_TEST"),
        tail: DesignTail::TwoTailed,
        post_test_family: None,
        post_test: None,
        requires_pairwise_check: false,
        evidence: CorpusDesignEvidence { analyses_compared: 154, distinct_source_records: 19, analyses_fully_agreed: 154, verified_on: "2026-11-27" },
        notes: "100% agreement across all compared Welch t-test scalars (|t| and two-tailed p).",
    },
    VerifiedAnalysisDesign {
        foreign_class: TT,
        experimental_design: Some("MANN_WHITNEY_TEST"),
        tail: DesignTail::TwoTailed,
        post_test_family: None,
        post_test: None,
        requires_pairwise_check: false,
        evidence: CorpusDesignEvidence { analyses_compared: 257, distinct_source_records: 16, analyses_fully_agreed: 257, verified_on: "2026-12-01" },
        notes: "100% agreement across all 257 compared two-tailed Mann-Whitney tests after #71 exact Streitberg-Rohmel permutation DP; 4 degenerate single-column analyses with 0 cached scalars fall back cleanly to ImportedSnapshot.",
    },
    VerifiedAnalysisDesign {
        foreign_class: OW,
        experimental_design: Some("ORDINARY_ANOVA"),
        tail: DesignTail::NotApplicable,
        post_test_family: None,
        post_test: None,
        requires_pairwise_check: false,
        evidence: CorpusDesignEvidence { analyses_compared: 22, distinct_source_records: 5, analyses_fully_agreed: 22, verified_on: "2026-11-27" },
        notes: "100% agreement across omnibus F, P value, R squared, and MS residual.",
    },
    VerifiedAnalysisDesign {
        foreign_class: OW,
        experimental_design: Some("ORDINARY_ANOVA"),
        tail: DesignTail::NotApplicable,
        post_test_family: Some("ALL_VS_ALL"),
        post_test: Some("TUKEY"),
        requires_pairwise_check: true,
        evidence: CorpusDesignEvidence { analyses_compared: 423, distinct_source_records: 37, analyses_fully_agreed: 421, verified_on: "2026-11-27" },
        notes: "2/423 omnibus disagreements audited as stale cached results.json against raw data.csv; pairwise adjusted p uses 1e-5 external-cache tolerance for AS-190/Copenhaver-Holland tail quadrature while CurveBook stays exact (1e-13..1e-15) and omnibus/|mean diff| remain at 1e-9/1e-6.",
    },
    VerifiedAnalysisDesign {
        foreign_class: OW,
        experimental_design: Some("ORDINARY_ANOVA"),
        tail: DesignTail::NotApplicable,
        post_test_family: Some("CONTROL_VS_ALL"),
        post_test: Some("DUNNETT"),
        requires_pairwise_check: true,
        evidence: CorpusDesignEvidence { analyses_compared: 37, distinct_source_records: 17, analyses_fully_agreed: 37, verified_on: "2026-11-27" },
        notes: "100% omnibus and pairwise agreement (238/238 pairwise quantities) when Dunnett control lies in the analysed selection.",
    },
    VerifiedAnalysisDesign {
        foreign_class: OW,
        experimental_design: Some("ORDINARY_ANOVA"),
        tail: DesignTail::NotApplicable,
        post_test_family: Some("SELECTED_VS_SELECTED"),
        post_test: Some("BONFERRONI_SIDAK"),
        requires_pairwise_check: true,
        evidence: CorpusDesignEvidence { analyses_compared: 60, distinct_source_records: 5, analyses_fully_agreed: 60, verified_on: "2026-12-01" },
        notes: "100% omnibus and pairwise agreement (312/312 pairwise Sidak quantities, 0 failures) after #76/#77 selected-pairs and BONFERRONI_SIDAK -> Sidak fixes.",
    },
    VerifiedAnalysisDesign {
        foreign_class: OW,
        experimental_design: Some("KRUSKAL_WALLIS_TEST"),
        tail: DesignTail::NotApplicable,
        post_test_family: Some("CONTROL_VS_ALL"),
        post_test: Some("DUNN"),
        requires_pairwise_check: true,
        evidence: CorpusDesignEvidence { analyses_compared: 31, distinct_source_records: 7, analyses_fully_agreed: 31, verified_on: "2026-12-01" },
        notes: "100% omnibus (Kruskal-Wallis H, P value) and pairwise Dunn agreement (97/97 pairwise quantities, 0 failures) after #72/#78 exact permutation and control-vs-all fixes.",
    },
    VerifiedAnalysisDesign {
        foreign_class: TW,
        experimental_design: Some("ORDINARY_ANOVA"),
        tail: DesignTail::NotApplicable,
        post_test_family: None,
        post_test: None,
        requires_pairwise_check: false,
        evidence: CorpusDesignEvidence { analyses_compared: 71, distinct_source_records: 13, analyses_fully_agreed: 71, verified_on: "2026-11-27" },
        notes: "100% agreement across all 7 omnibus Type III ANOVA scalars; additive models with includeInteractionTerm == false translate to max_interaction_order = 1 and stay unpromoted.",
    },
    VerifiedAnalysisDesign {
        foreign_class: DS,
        experimental_design: None,
        tail: DesignTail::NotApplicable,
        post_test_family: None,
        post_test: None,
        requires_pairwise_check: false,
        evidence: CorpusDesignEvidence { analyses_compared: 139, distinct_source_records: 20, analyses_fully_agreed: 139, verified_on: "2026-11-27" },
        notes: "100% agreement across N, Mean, SD, SEM, and Median (2,240/2,240 scalars); SUB_COLUMN replicate handling remains blocked.",
    },
    VerifiedAnalysisDesign {
        foreign_class: "AREA_UNDER_CURVE",
        experimental_design: None,
        tail: DesignTail::NotApplicable,
        post_test_family: None,
        post_test: None,
        requires_pairwise_check: false,
        evidence: CorpusDesignEvidence { analyses_compared: 84, distinct_source_records: 6, analyses_fully_agreed: 84, verified_on: "2026-11-27" },
        notes: "100% agreement across TotalArea (249/249 scalars).",
    },
    VerifiedAnalysisDesign {
        foreign_class: "IDENTIFY_OUTLIERS",
        experimental_design: None,
        tail: DesignTail::NotApplicable,
        post_test_family: None,
        post_test: None,
        requires_pairwise_check: false,
        evidence: CorpusDesignEvidence { analyses_compared: 96, distinct_source_records: 10, analyses_fully_agreed: 96, verified_on: "2026-11-27" },
        notes: "100% agreement across OutlierCount; SUB_COLUMN and row-averaged replicates on multi-subcolumn tables remain blocked.",
    },
    VerifiedAnalysisDesign {
        foreign_class: "TRNSFORM",
        experimental_design: Some("Y:Y/K"),
        tail: DesignTail::NotApplicable,
        post_test_family: None,
        post_test: None,
        requires_pairwise_check: false,
        evidence: CorpusDesignEvidence { analyses_compared: 132, distinct_source_records: 2, analyses_fully_agreed: 132, verified_on: "2026-12-01" },
        notes: "100% transformed-value agreement across all 132 compared Y/K expression transforms (0 failures) after #79.",
    },
    VerifiedAnalysisDesign {
        foreign_class: "TRNSFORM",
        experimental_design: Some("Y:LOG10(Y)"),
        tail: DesignTail::NotApplicable,
        post_test_family: None,
        post_test: None,
        requires_pairwise_check: false,
        evidence: CorpusDesignEvidence { analyses_compared: 42, distinct_source_records: 3, analyses_fully_agreed: 42, verified_on: "2026-12-01" },
        notes: "100% transformed-value agreement across all 42 compared LOG10(Y) expression transforms (0 failures) after #79.",
    },
];

fn normalize_experimental_design_alias(raw: &str) -> String {
    let upper = raw.trim().to_ascii_uppercase();
    match upper.as_str() {
        "WELCH_T_TEST" | "UNPAIRED_WELCH_T_TEST" => String::from("WELCH_T_TEST"),
        "BROWN_FORSYTHE_ANOVA" | "BROWN_FORSYTHE_AND_WELCH" | "BROWN_FORSYTHE_WELCH" | "WELCH_ANOVA" => String::from("BROWN_FORSYTHE_ANOVA"),
        "MANN_WHITNEY" | "MANN_WHITNEY_TEST" => String::from("MANN_WHITNEY_TEST"),
        "WILCOXON" | "WILCOXON_TEST" | "WILCOXON_MATCHED_PAIRS" => String::from("WILCOXON_TEST"),
        "KRUSKAL_WALLIS" | "KRUSKAL_WALLIS_TEST" => String::from("KRUSKAL_WALLIS_TEST"),
        "FRIEDMAN" | "FRIEDMAN_TEST" => String::from("FRIEDMAN_TEST"),
        "REPEATED_MEASURES_BY_BOTH" | "REPEATED_MEASURES_BY_BOTH_FACTORS" => String::from("REPEATED_MEASURES_BY_BOTH_FACTORS"),
        _ => upper,
    }
}

fn normalize_post_test_alias(upper: &str) -> String {
    match upper {
        "TUKEY" | "TUKEY_HSD" => String::from("TUKEY"),
        "DUNNET" | "DUNNETT" => String::from("DUNNETT"),
        _ => upper.to_owned(),
    }
}

fn normalize_post_test_choice(family: String, raw_test: Option<&str>) -> (Option<String>, Option<String>) {
    let Some(raw) = raw_test.map(str::trim).filter(|s| !s.is_empty()) else {
        return (None, None);
    };
    let upper = raw.to_ascii_uppercase();
    if matches!(upper.as_str(), "NO_TEST" | "NONE") {
        return (None, None);
    }
    if upper == "NO_CORRECTION" {
        return (Some(family), Some(String::from("NO_CORRECTION")));
    }
    (Some(family), Some(normalize_post_test_alias(&upper)))
}

fn extract_post_test_key(content: Option<&JsonMap>) -> (Option<String>, Option<String>) {
    let Some(pt) = get_obj(content, "postTests") else {
        return (None, None);
    };
    let Some(pt_type) = get_str(Some(pt), "type").map(|s| s.trim().to_ascii_uppercase()).filter(|s| !s.is_empty()) else {
        return (None, None);
    };
    if pt_type == "NO_TESTS" {
        return (None, None);
    }
    let Some(pairwise) = get_obj(Some(pt), "pairwiseTests") else {
        return (Some(pt_type), None);
    };
    let design_obj = get_obj(Some(pairwise), "pairwiseDesign");
    let family =
        get_str(design_obj, "type").map(|s| s.trim().to_ascii_uppercase()).filter(|s| !s.is_empty()).unwrap_or_else(|| String::from("ALL_VS_ALL"));
    let mc = get_obj(Some(pairwise), "multipleComparisons");
    let mc_type = get_str(mc, "type").map(|s| s.trim().to_ascii_uppercase()).filter(|s| !s.is_empty());
    match mc_type.as_deref() {
        Some("NO_CORRECTION") => (Some(family), Some(String::from("NO_CORRECTION"))),
        Some("STATISTICAL") => {
            let raw = get_str(get_obj(mc, "statistical"), "test").or_else(|| get_str(mc, "statistical"));
            normalize_post_test_choice(family, raw)
        }
        Some("FDR") => {
            let raw = get_str(get_obj(mc, "fdr"), "test").or_else(|| get_str(mc, "fdr"));
            normalize_post_test_choice(family, raw)
        }
        Some(other) => (Some(family), Some(other.to_owned())),
        None => (Some(family), None),
    }
}

/// Extract the canonical [`AnalysisDesignKey`] for an external `.prism` analysis from its
/// `analysisClass` and `parameters.json`, normalizing known corpus aliases.
#[must_use]
pub fn extract_analysis_design_key(foreign_class: &str, params_json: &serde_json::Value) -> AnalysisDesignKey {
    let class = foreign_class.trim().to_ascii_uppercase();
    let content = params_json.get("content").and_then(serde_json::Value::as_object).or_else(|| params_json.as_object());
    let experimental_design =
        get_str(content, "experimentalDesign").map(str::trim).filter(|s| !s.is_empty()).map(normalize_experimental_design_alias).or_else(|| {
            if class == NL {
                get_str(get_obj(get_obj(content, "model"), "equation"), "name")
                    .map(|s| s.split_whitespace().collect::<Vec<_>>().join(" "))
                    .filter(|s| !s.is_empty())
            } else if class == "TRNSFORM" {
                let sf = get_obj(get_obj(content, "calc"), "standardFunction");
                let mut parts = Vec::new();
                for (axis, key) in [("X", "xTransform"), ("Y", "yTransform")] {
                    if let Some(obj) = get_obj(sf, key)
                        && get_bool(Some(obj), "enabled") == Some(true)
                    {
                        let func = get_str(Some(obj), "function").unwrap_or("?").trim();
                        parts.push(format!("{axis}:{func}"));
                    }
                }
                (!parts.is_empty()).then(|| parts.join(" | "))
            } else {
                None
            }
        });
    let tail = if class == TT {
        match get_str(get_obj(content, "options"), "pValueTailType").map(|s| s.trim().to_ascii_uppercase()).as_deref() {
            Some("P_VALUE_ONE_TAILED") => DesignTail::OneTailed,
            None | Some("P_VALUE_TWO_TAILED") => DesignTail::TwoTailed,
            Some(_) => DesignTail::NotApplicable,
        }
    } else {
        DesignTail::NotApplicable
    };
    let (post_test_family, post_test) = extract_post_test_key(content);
    AnalysisDesignKey { foreign_class: class, experimental_design, tail, post_test_family, post_test }
}

/// Look up a corpus-verified promotion entry matching `key`.
#[must_use]
pub fn find_verified_analysis_design(key: &AnalysisDesignKey) -> Option<&'static VerifiedAnalysisDesign> {
    VERIFIED_ANALYSIS_DESIGNS.iter().find(|row| {
        row.foreign_class.eq_ignore_ascii_case(&key.foreign_class)
            && match (row.experimental_design, key.experimental_design.as_deref()) {
                (Some(a), Some(b)) => a.eq_ignore_ascii_case(b),
                (None, None) => true,
                _ => false,
            }
            && row.tail == key.tail
            && match (row.post_test_family, key.post_test_family.as_deref()) {
                (Some(a), Some(b)) => a.eq_ignore_ascii_case(b),
                (None, None) => true,
                _ => false,
            }
            && match (row.post_test, key.post_test.as_deref()) {
                (Some(a), Some(b)) => a.eq_ignore_ascii_case(b),
                (None, None) => true,
                _ => false,
            }
    })
}
