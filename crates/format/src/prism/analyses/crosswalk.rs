use std::collections::{BTreeMap, HashSet};

use curvebook_doc::{
    AnalysisKind, ConfidenceLevel, PairwiseComparisonRecord, ResultScalarEntry, ResultSheet, ResultTab, SheetId, default_column_label,
};

use super::registry::AnalysisVerificationStatus;
use super::translate::{get_obj, get_str, map_nonlinear_equation, normalize_equation_name};

/// Outcome of translating an external `.prism` analysis `parameters.json` into a CurveBook
/// [`AnalysisKind`].
#[derive(Debug, Clone, PartialEq)]
pub struct TranslatedAnalysis {
    pub kind: AnalysisKind,
    pub verification: AnalysisVerificationStatus,
    /// Optional confidence level derived from translated post-test `significanceLevel`.
    pub confidence_level: Option<ConfidenceLevel>,
    /// Human-readable descriptions of options or equation settings that blocked lossless live translation.
    pub blocking_options: Vec<String>,
}

/// Bound relation carried by a cached external `.prism` value (for example `pValue.state`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CachedBound {
    /// Cached value is an exact numeric point (`P_VALUE_EQUAL` or absent `state`).
    Equal,
    /// Cached value is an upper bound (`P_VALUE_LESS`, e.g. `p < 1e-15`).
    LessThan,
    /// Cached value is a lower bound (`P_VALUE_GREATER`, e.g. `p > 0.1`).
    GreaterThan,
}

impl CachedBound {
    /// Check whether `recomputed` agrees with `cached` under this bound and tolerances.
    #[must_use]
    pub fn agrees(self, recomputed: f64, cached: f64, abs_tol: f64, rel_tol: f64) -> bool {
        let abs_t = if abs_tol.is_finite() && abs_tol >= 0.0 { abs_tol } else { 0.0 };
        let rel_t = if rel_tol.is_finite() && rel_tol >= 0.0 { rel_tol } else { 0.0 };
        match self {
            Self::Equal => {
                let abs_diff = (recomputed - cached).abs();
                let scale = recomputed.abs().max(cached.abs());
                abs_diff <= abs_t.max(rel_t * scale)
            }
            Self::LessThan => recomputed <= cached + abs_t,
            Self::GreaterThan => recomputed + abs_t >= cached,
        }
    }
}

/// Single numeric disagreement observed between a recomputed CurveBook scalar or pairwise quantity
/// and a cached `.prism` value (§5.2).
#[derive(Debug, Clone, PartialEq)]
pub struct CachedScalarDiff {
    /// Canonical CurveBook scalar or pairwise key (never contains user titles; safe for aggregate diagnostics).
    pub key: String,
    /// Concise mathematical symbol for user-facing warnings (for example `"p"`, `"q"`, `"t"`, `"F"`).
    pub symbol: String,
    /// Human-readable quantity label for user-facing warnings (may include the group or pair label).
    pub quantity_label: String,
    pub data_set_index: Option<usize>,
    pub recomputed: f64,
    pub cached: f64,
    pub bound: CachedBound,
    pub abs_diff: f64,
    pub rel_diff: f64,
}

/// Summary of comparing a recomputed [`ResultSheet`] against cached external scalars and pairwise
/// post-test results (§5.2).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct CachedResultDiagnostic {
    /// Total scalar + pairwise quantities compared.
    pub compared_count: usize,
    /// Number of pairwise comparison quantities (adjusted *p*/*q* and mean differences) compared.
    pub pairwise_compared_count: usize,
    /// Number of pairwise comparison quantities that disagreed beyond tolerance.
    pub pairwise_disagreements: usize,
    pub disagreements: Vec<CachedScalarDiff>,
    /// Number of compared values per canonical CurveBook scalar/pairwise key.
    pub compared_by_key: BTreeMap<String, usize>,
}

/// How a crosswalked cached scalar is compared with CurveBook's recomputed value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CrosswalkComparison {
    /// Signed values must agree.
    Signed,
    /// Only magnitudes are compared. Used for quantities whose sign depends on which group is
    /// subtracted from which (a mean difference or a *t* statistic), where CurveBook keeps its own
    /// documented subtraction order.
    Magnitude,
}

/// Declarative link from one field of a cached `.prism` `results.json` to one CurveBook result
/// scalar, used only to verify a mapping row against the corpus (§5.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CachedScalarLink {
    /// External `analysisClass` identifier the link applies to.
    pub foreign_class: &'static str,
    /// Dotted path below the `results.json` `content` object. A `*` segment matches every key of
    /// an object. The data-set index is read from `id.col.idx` on the nearest enclosing object;
    /// fields with no such ancestor compare against whole-analysis (`data_set_index: None`) scalars.
    pub cached_path: &'static str,
    /// [`ResultScalarEntry::key`] emitted by CurveBook for the same quantity.
    pub curvebook_key: &'static str,
    pub comparison: CrosswalkComparison,
}

/// Declarative link from a cached `.prism` `multipleComparisons.tests` object to
/// [`ResultSheet::pairwise_comparisons`] (§5.2).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CachedPairwiseLink {
    /// External `analysisClass` identifier the link applies to.
    pub foreign_class: &'static str,
    /// Dotted path below `results.json` `content` pointing to the `multipleComparisons.tests` object.
    pub tests_path: &'static str,
    /// Field name for contrast magnitude (for example `"meansDifference"`), or `None` for rank tests.
    pub diff_field: Option<&'static str>,
    /// Optional absolute tolerance override used solely for cached pairwise *p*/*q* comparisons
    /// (keeping omnibus scalars and pairwise `|meansDifference|` at `abs_tol`/`rel_tol`).
    ///
    /// Set to `Some(1e-5)` for `ordinaryAnovaModel.multipleComparisons.tests` because external
    /// `.prism` Studentized-range tail quadrature (AS-190/Copenhaver-Holland) exhibits up to
    /// `4.8e-6` absolute error at small `df` (`5..8`) and large `q` (`10..33`), while CurveBook's
    /// exact quadrature remains unchanged (`1e-13..1e-15`).
    pub p_abs_tol: Option<f64>,
}

/// Single pre-extracted cached scalar reference from a `.prism` `results.json`.
#[derive(Debug, Clone, PartialEq)]
pub struct CachedScalarRef {
    pub key: String,
    pub data_set_index: Option<usize>,
    pub value: f64,
    pub bound: CachedBound,
    pub comparison: CrosswalkComparison,
}

/// Single pre-extracted cached pairwise post-test reference from a `.prism` `results.json`.
#[derive(Debug, Clone, PartialEq)]
pub struct CachedPairwiseRef {
    pub col_a: usize,
    pub col_b: usize,
    /// `(value, bound, is_fdr_q)` extracted from `pValueAdjusted`, `qValue`, or `pValueIndividual`.
    pub p_or_q: Option<(f64, CachedBound, bool)>,
    pub means_diff: Option<f64>,
    /// Optional absolute tolerance override applied solely to `p_or_q` comparisons.
    pub p_abs_tol: Option<f64>,
}

/// Transient cached scalar and pairwise reference extracted from a `.prism` `results.json`
/// for post-recompute agreement checks (never persisted to `.curvebook`).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct CachedAnalysisReference {
    pub scalars: Vec<CachedScalarRef>,
    pub pairwise: Vec<CachedPairwiseRef>,
    /// `true` when `results.json` came from the external negative-slope inhibitor 4PL
    /// (`Y = Bottom + (Top - Bottom) / (1 + 10^((LogIC50 - X) * HillSlope))`), whose
    /// `HillSlope` is the exact algebraic negation of CurveBook's `log_inhibitor_vs_response_4pl`.
    pub negate_inhibitor_4pl_hill_slope: bool,
}

/// Transient 3-hop cached snapshot payload preserved alongside a promoted live `.prism` analysis
/// so `curvebook-engine` can fall back cleanly if first recalculation fails on degenerate input.
#[derive(Debug, Clone, PartialEq)]
pub struct ImportedAnalysisFallback {
    pub original_kind_label: String,
    pub tabs: Vec<ResultTab>,
    pub scalars: Vec<ResultScalarEntry>,
}

/// Transient metadata emitted in [`crate::ImportReport::promoted_analyses`] for each promoted
/// live `.prism` analysis; consumed by `curvebook-engine` after first recalculation and never
/// serialized into `.curvebook` files.
#[derive(Debug, Clone, PartialEq)]
pub struct PromotedAnalysisRef {
    pub sheet_id: SheetId,
    pub analysis_uid: String,
    pub title: String,
    pub foreign_class: String,
    pub abs_tol: f64,
    pub rel_tol: f64,
    pub reference: CachedAnalysisReference,
    pub fallback: ImportedAnalysisFallback,
}

/// Maximum number of cached values one link may yield from a single `results.json`.
const MAX_VALUES_PER_LINK: usize = 1024;

const fn link(foreign_class: &'static str, cached_path: &'static str, curvebook_key: &'static str) -> CachedScalarLink {
    CachedScalarLink { foreign_class, cached_path, curvebook_key, comparison: CrosswalkComparison::Signed }
}

const fn link_magnitude(foreign_class: &'static str, cached_path: &'static str, curvebook_key: &'static str) -> CachedScalarLink {
    CachedScalarLink { foreign_class, cached_path, curvebook_key, comparison: CrosswalkComparison::Magnitude }
}

pub(super) const TT: &str = "T_TESTS_AND_NONPARAMETRIC";
pub(super) const OW: &str = "ONE_WAY_ANOVA";
pub(super) const TW: &str = "TWO_WAY_ANOVA";
pub(super) const DS: &str = "DESCRIPTIVE_STATISTICS";
const NT: &str = "NORMALITY_TESTS";
const SV: &str = "SURVIVAL";
pub(super) const NL: &str = "NONLINEAR_REGRESSION";

/// Cached-result scalar crosswalk. Every link names one quantity with the same textbook definition
/// on both sides; quantities whose definitions differ (for example hazard-ratio estimators that use
/// different names for different methods) are deliberately left out rather than adjusted.
pub const CACHED_SCALAR_LINKS: &[CachedScalarLink] = &[
    // Two-group tests (Student 1908, Welch 1947, Mann & Whitney 1947, Wilcoxon 1945). The sign of
    // `t` follows the group subtraction order, so only its magnitude is compared.
    link(TT, "unpairedTTestModel.unpairedTTest.pValue.value", "PValue"),
    link_magnitude(TT, "unpairedTTestModel.unpairedTTest.t", "t"),
    link(TT, "welchTTestModel.welchTTest.pValue.value", "PValue"),
    link_magnitude(TT, "welchTTestModel.welchTTest.t", "t"),
    link(TT, "pairedTTestModel.pairedTTest.pValue.value", "PValue"),
    link_magnitude(TT, "pairedTTestModel.pairedTTest.t", "t"),
    link(TT, "mannWhitneyTestModel.mannWhitneyTest.pValue.value", "PValue"),
    link(TT, "wilcoxonTestModel.wilcoxonTest.pValue.value", "PValue"),
    // One-way designs (Fisher 1925; Kruskal & Wallis 1952; Friedman 1937).
    link(OW, "ordinaryAnovaModel.anovaTable.colFactor.fTest.f", "F"),
    link(OW, "ordinaryAnovaModel.anovaTable.colFactor.fTest.pValue.value", "P value"),
    link(OW, "ordinaryAnovaModel.anovaTable.colFactor.r2", "R squared"),
    link(OW, "ordinaryAnovaModel.anovaTable.residual.ms", "MS residual"),
    link(OW, "repeatedMeasuresGlmAnovaModel.anovaTable.colFactor.fTest.f", "F (treatment)"),
    link(OW, "repeatedMeasuresGlmAnovaModel.anovaTable.colFactor.fTest.pValue.value", "P value"),
    link(OW, "kruskalWallisTestModel.kruskalWallisTest.statistic", "Kruskal-Wallis H"),
    link(OW, "kruskalWallisTestModel.kruskalWallisTest.pValue.value", "P value"),
    link(OW, "friedmanTestModel.friedmanTest.pValue.value", "P value"),
    // Two-way factorial designs (Maxwell, Delaney & Kelley 2017), ordinary and repeated measures.
    link(TW, "ordinaryAnovaModel.anovaTable.rowFactor.fTest.f", "Row Factor: F"),
    link(TW, "ordinaryAnovaModel.anovaTable.rowFactor.fTest.pValue.value", "Row Factor: P"),
    link(TW, "ordinaryAnovaModel.anovaTable.colFactor.fTest.f", "Column Factor: F"),
    link(TW, "ordinaryAnovaModel.anovaTable.colFactor.fTest.pValue.value", "Column Factor: P"),
    link(TW, "ordinaryAnovaModel.anovaTable.rowFactorVsColFactor.fTest.f", "Row Factor × Column Factor: F"),
    link(TW, "ordinaryAnovaModel.anovaTable.rowFactorVsColFactor.fTest.pValue.value", "Row Factor × Column Factor: P"),
    link(TW, "ordinaryAnovaModel.anovaTable.residual.ms", "MS residual"),
    link(TW, "repeatedMeasuresGlmAnovaModel.anovaTable.rowFactor.fTest.f", "Row Factor: F"),
    link(TW, "repeatedMeasuresGlmAnovaModel.anovaTable.rowFactor.fTest.pValue.value", "Row Factor: P"),
    link(TW, "repeatedMeasuresGlmAnovaModel.anovaTable.colFactor.fTest.f", "Column Factor: F"),
    link(TW, "repeatedMeasuresGlmAnovaModel.anovaTable.colFactor.fTest.pValue.value", "Column Factor: P"),
    link(TW, "repeatedMeasuresGlmAnovaModel.anovaTable.rowFactorVsColFactor.fTest.f", "Row Factor × Column Factor: F"),
    link(TW, "repeatedMeasuresGlmAnovaModel.anovaTable.rowFactorVsColFactor.fTest.pValue.value", "Row Factor × Column Factor: P"),
    link(TW, "repeatedMeasuresGlmAnovaModel.anovaTable.residual.ms", "MS residual"),
    // Per-data-set descriptive statistics (sample moments; Type-7 median).
    link(DS, "samples.*.value.n", "N"),
    link(DS, "samples.*.value.mean", "Mean"),
    link(DS, "samples.*.value.sd", "SD"),
    link(DS, "samples.*.value.meanSE", "SEM"),
    link(DS, "samples.*.value.median", "Median"),
    // Per-data-set normality and lognormality battery (Royston 1995; D'Agostino & Pearson 1973;
    // Anderson & Darling 1954 / Stephens 1986; Lilliefors 1967). Cached `.prism` files store
    // unadjusted Anderson-Darling A^2 (`andersonDarlingTest.A2`) alongside the Stephens Case 3
    // p-value; CurveBook publishes both `AndersonDarlingA2` (unadjusted) and `AndersonDarlingA2Star`
    // (Stephens-modified). Lilliefors KS p-values (`kolmogorovSmirnovTest.pValue.value`) are left
    // out because cached files use the Dallal & Wilkinson (1986) analytic approximation and censor
    // every p > 0.10 to `0.1` (`state: "P_VALUE_GREATER"`), whereas CurveBook computes continuous
    // Lilliefors upper-tail probabilities in `[0, 1]` via deterministic Monte Carlo PCHIP tables.
    link(NT, "samples.*.value.normalityModel.shapiroWilkTest.W", "ShapiroWilkW"),
    link(NT, "samples.*.value.normalityModel.shapiroWilkTest.pValue.value", "ShapiroWilkP"),
    link(NT, "samples.*.value.normalityModel.dAgostinoPearsonTest.K2", "DAgostinoPearsonK2"),
    link(NT, "samples.*.value.normalityModel.dAgostinoPearsonTest.pValue.value", "DAgostinoPearsonP"),
    link(NT, "samples.*.value.normalityModel.andersonDarlingTest.A2", "AndersonDarlingA2"),
    link(NT, "samples.*.value.normalityModel.andersonDarlingTest.pValue.value", "AndersonDarlingP"),
    link(NT, "samples.*.value.normalityModel.kolmogorovSmirnovTest.distance", "KolmogorovSmirnovD"),
    link(NT, "samples.*.value.lognormalityModel.shapiroWilkTest.W", "LognormalShapiroWilkW"),
    link(NT, "samples.*.value.lognormalityModel.shapiroWilkTest.pValue.value", "LognormalShapiroWilkP"),
    link(NT, "samples.*.value.lognormalityModel.dAgostinoPearsonTest.K2", "LognormalDAgostinoPearsonK2"),
    link(NT, "samples.*.value.lognormalityModel.dAgostinoPearsonTest.pValue.value", "LognormalDAgostinoPearsonP"),
    link(NT, "samples.*.value.lognormalityModel.andersonDarlingTest.A2", "LognormalAndersonDarlingA2"),
    link(NT, "samples.*.value.lognormalityModel.andersonDarlingTest.pValue.value", "LognormalAndersonDarlingP"),
    link(NT, "samples.*.value.lognormalityModel.kolmogorovSmirnovTest.distance", "LognormalKolmogorovSmirnovD"),
    link(NT, "samples.*.value.relativeLikelihoodTest.probabilityNormal", "PNormal"),
    link(NT, "samples.*.value.relativeLikelihoodTest.probabilityLognormal", "PLognormal"),
    // Survival curve comparison (Mantel 1966 log-rank; Gehan 1965 / Breslow 1970).
    link(SV, "curveComparison.logrankMantelCoxTest.chiSquared", "Log-rank chi-square"),
    link(SV, "curveComparison.logrankMantelCoxTest.pValue.value", "Log-rank P value"),
    link(SV, "curveComparison.gehanBreslowWilcoxonTest.chiSquared", "Gehan-Breslow-Wilcoxon chi-square"),
    link(SV, "curveComparison.gehanBreslowWilcoxonTest.pValue.value", "Gehan-Breslow-Wilcoxon P"),
    // Per-data-set nonlinear regression parameter estimates (More 1978 Levenberg-Marquardt;
    // Motulsky & Christopoulos 2004).
    link(NL, "models.*.value.parameters.Top.*.value.estimate", "Top"),
    link(NL, "models.*.value.parameters.Bottom.*.value.estimate", "Bottom"),
    link(NL, "models.*.value.parameters.Span.*.value.estimate", "Span"),
    link(NL, "models.*.value.parameters.LogIC50.*.value.estimate", "LogIC50"),
    link(NL, "models.*.value.parameters.logIC50.*.value.estimate", "LogIC50"),
    link(NL, "models.*.value.parameters.LogEC50.*.value.estimate", "LogEC50"),
    link(NL, "models.*.value.parameters.logEC50.*.value.estimate", "LogEC50"),
    link(NL, "models.*.value.parameters.logECF.*.value.estimate", "LogECF"),
    link(NL, "models.*.value.parameters.HillSlope.*.value.estimate", "HillSlope"),
    link(NL, "models.*.value.parameters.Hillslope.*.value.estimate", "HillSlope"),
    link(NL, "models.*.value.parameters.EC50.*.value.estimate", "EC50"),
    link(NL, "models.*.value.parameters.IC50.*.value.estimate", "IC50"),
    link(NL, "models.*.value.parameters.Y0.*.value.estimate", "Y0"),
    link(NL, "models.*.value.parameters.Plateau.*.value.estimate", "Plateau"),
    link(NL, "models.*.value.parameters.K.*.value.estimate", "K"),
    link(NL, "models.*.value.parameters.K.*.value.estimate", "Koff"),
    link(NL, "models.*.value.parameters.Half Life.*.value.estimate", "HalfLife"),
    link(NL, "models.*.value.parameters.HalfLife.*.value.estimate", "HalfLife"),
    link(NL, "models.*.value.parameters.Half-time.*.value.estimate", "HalfTime"),
    link(NL, "models.*.value.parameters.Tau.*.value.estimate", "Tau"),
    link(NL, "models.*.value.parameters.Ymax.*.value.estimate", "Ymax"),
    link(NL, "models.*.value.parameters.Slope.*.value.estimate", "Slope"),
    link(NL, "models.*.value.parameters.YIntercept.*.value.estimate", "YIntercept"),
    link(NL, "models.*.value.parameters.Yintercept.*.value.estimate", "YIntercept"),
    link(NL, "models.*.value.parameters.Vmax.*.value.estimate", "Vmax"),
    link(NL, "models.*.value.parameters.Km.*.value.estimate", "Km"),
    link(NL, "models.*.value.parameters.Bmax.*.value.estimate", "Bmax"),
    link(NL, "models.*.value.parameters.Kd.*.value.estimate", "Kd"),
    link(NL, "models.*.value.parameters.NS.*.value.estimate", "NS"),
    link(NL, "models.*.value.parameters.Background.*.value.estimate", "Background"),
    link(NL, "models.*.value.parameters.Amplitude.*.value.estimate", "Amplitude"),
    link(NL, "models.*.value.parameters.Mean.*.value.estimate", "Mean"),
    link(NL, "models.*.value.parameters.SD.*.value.estimate", "SD"),
    link(NL, "models.*.value.parameters.Center.*.value.estimate", "Center"),
    link(NL, "models.*.value.parameters.Width.*.value.estimate", "Width"),
    link(NL, "models.*.value.parameters.B0.*.value.estimate", "B0"),
    link(NL, "models.*.value.parameters.B1.*.value.estimate", "B1"),
    link(NL, "models.*.value.parameters.B2.*.value.estimate", "B2"),
    link(NL, "models.*.value.parameters.A.*.value.estimate", "Alpha"),
    link(NL, "models.*.value.parameters.B.*.value.estimate", "Beta"),
    // Per-data-set total area (composite trapezoidal rule) and outlier counts (Motulsky & Brown 2006).
    link("AREA_UNDER_CURVE", "samples.*.value.summary.totalArea", "TotalArea"),
    link("IDENTIFY_OUTLIERS", "samples.*.value.outlierCount", "OutlierCount"),
];

/// Declarative pairwise post-test crosswalk covering one-way ANOVA models.
pub const CACHED_PAIRWISE_LINKS: &[CachedPairwiseLink] = &[
    CachedPairwiseLink {
        foreign_class: OW,
        tests_path: "ordinaryAnovaModel.multipleComparisons.tests",
        diff_field: Some("meansDifference"),
        // External `.prism` AS-190/Copenhaver-Holland Studentized-range tail quadrature has up to
        // 4.8e-6 absolute error at small df (5..8) and large q (10..33); CurveBook keeps its own
        // exact (1e-13..1e-15) quadrature and keeps omnibus/mean-diff checks at 1e-9/1e-6.
        p_abs_tol: Some(1e-5),
    },
    CachedPairwiseLink {
        foreign_class: OW,
        tests_path: "repeatedMeasuresGlmAnovaModel.multipleComparisons.tests",
        diff_field: Some("meansDifference"),
        p_abs_tol: None,
    },
    CachedPairwiseLink {
        foreign_class: OW,
        tests_path: "brownForsytheAnovaModel.multipleComparisons.tests",
        diff_field: Some("meansDifference"),
        p_abs_tol: None,
    },
    CachedPairwiseLink { foreign_class: OW, tests_path: "kruskalWallisTestModel.multipleComparisons.tests", diff_field: None, p_abs_tol: None },
];

fn parse_cached_bound(enclosing: &serde_json::Value) -> CachedBound {
    match enclosing.get("state").and_then(serde_json::Value::as_str).map(str::trim) {
        Some(s) if s.eq_ignore_ascii_case("P_VALUE_LESS") => CachedBound::LessThan,
        Some(s) if s.eq_ignore_ascii_case("P_VALUE_GREATER") => CachedBound::GreaterThan,
        _ => CachedBound::Equal,
    }
}

/// Read every cached value that `link` selects from a `results.json` document, paired with the
/// data-set index of its nearest `id.col.idx` ancestor.
#[must_use]
pub fn cached_values_for_link(link: &CachedScalarLink, results_val: &serde_json::Value) -> Vec<(Option<usize>, f64)> {
    cached_values_with_bounds_for_link(link, results_val).into_iter().map(|(col, v, _)| (col, v)).collect()
}

fn cached_values_with_bounds_for_link(link: &CachedScalarLink, results_val: &serde_json::Value) -> Vec<(Option<usize>, f64, CachedBound)> {
    let root = results_val.get("content").unwrap_or(results_val);
    let segments: Vec<&str> = link.cached_path.split('.').filter(|s| !s.is_empty()).collect();
    let mut out = Vec::new();
    collect_link_values_with_bounds(root, &segments, None, &mut out);
    out
}

fn collect_link_values_with_bounds(val: &serde_json::Value, segments: &[&str], col: Option<usize>, out: &mut Vec<(Option<usize>, f64, CachedBound)>) {
    if out.len() >= MAX_VALUES_PER_LINK {
        return;
    }
    // When a nonlinear model comparison stores both `Model 1` (primary) and `Model 2` (competing
    // constrained or shared model) under `models.*`, restrict crosswalk extraction to `Model 1`
    // so competing-model estimates never compare against the primary CurveBook fit.
    if let Some(model_name) = val.get("id").and_then(|id| id.get("model")).and_then(|m| m.get("name")).and_then(serde_json::Value::as_str)
        && !model_name.eq_ignore_ascii_case("Model 1")
    {
        return;
    }
    let col = val
        .get("id")
        .and_then(|id| id.get("col"))
        .and_then(|c| c.get("idx"))
        .and_then(serde_json::Value::as_u64)
        .and_then(|i| usize::try_from(i).ok())
        .or(col);
    match segments.split_first() {
        None => {
            if let Some(v) = val.as_f64().filter(|v| v.is_finite()) {
                out.push((col, v, CachedBound::Equal));
            }
        }
        Some((&"value", [])) => {
            if let Some(child) = val.get("value")
                && let Some(v) = child.as_f64().filter(|v| v.is_finite())
            {
                out.push((col, v, parse_cached_bound(val)));
            }
        }
        Some((&"*", rest)) => {
            if let Some(map) = val.as_object() {
                for child in map.values() {
                    collect_link_values_with_bounds(child, rest, col, out);
                }
            }
        }
        Some((segment, rest)) => {
            if let Some(child) = val.get(*segment) {
                collect_link_values_with_bounds(child, rest, col, out);
            }
        }
    }
}

/// Return `true` when `results_val` records a `NONLINEAR_REGRESSION` `Model 1` using the external
/// negative-slope inhibitor 4PL (`Y = Bottom + (Top - Bottom) / (1 + 10^((LogIC50 - X) * HillSlope))`),
/// whose `HillSlope` is the exact algebraic negation of CurveBook's `log_inhibitor_vs_response_4pl`
/// (`(X - LogIC50) * HillSlope`).
fn cached_results_has_negated_inhibitor_4pl_hill_slope(foreign_class: &str, results_val: &serde_json::Value) -> bool {
    if !foreign_class.trim().eq_ignore_ascii_case(NL) {
        return false;
    }
    let root = results_val.get("content").unwrap_or(results_val);
    let Some(models) = root.get("models").and_then(serde_json::Value::as_object) else {
        return false;
    };
    models.values().any(|entry| {
        let model_name = entry.pointer("/id/model/name").and_then(serde_json::Value::as_str);
        if model_name.is_some_and(|n| !n.eq_ignore_ascii_case("Model 1")) {
            return false;
        }
        let target = "log(inhibitor) vs. response -- variable slope (four parameters)";
        entry.pointer("/id/model/title").and_then(serde_json::Value::as_str).is_some_and(|s| normalize_equation_name(s) == target)
            || entry.pointer("/value/modelDescription").and_then(serde_json::Value::as_str).is_some_and(|s| normalize_equation_name(s) == target)
    })
}

fn extract_column_only_idx(entry: &serde_json::Value) -> Option<usize> {
    let id = entry.get("id")?.as_object()?;
    if id.contains_key("row") {
        return None;
    }
    id.get("col").and_then(|c| c.get("idx")).and_then(serde_json::Value::as_u64).and_then(|i| usize::try_from(i).ok())
}

fn extract_bounded_number(val: &serde_json::Value) -> Option<(f64, CachedBound)> {
    if let Some(n) = val.as_f64().filter(|v| v.is_finite()) {
        return Some((n, CachedBound::Equal));
    }
    let n = val.get("value").and_then(serde_json::Value::as_f64).filter(|v| v.is_finite())?;
    Some((n, parse_cached_bound(val)))
}

fn collect_pairwise_refs_for_link(link: &CachedPairwiseLink, results_val: &serde_json::Value, out: &mut Vec<CachedPairwiseRef>) {
    let mut cur = results_val.get("content").unwrap_or(results_val);
    for seg in link.tests_path.split('.').filter(|s| !s.is_empty()) {
        let Some(next) = cur.get(seg) else {
            return;
        };
        cur = next;
    }
    let Some(tests_map) = cur.as_object() else {
        return;
    };
    let mut emitted_for_link = 0usize;
    let mut seen_pairs: HashSet<(usize, usize)> = HashSet::new();
    for outer in tests_map.values() {
        let Some(col_a) = extract_column_only_idx(outer) else {
            continue;
        };
        let Some(inner_map) = outer.get("value").and_then(serde_json::Value::as_object) else {
            continue;
        };
        for inner in inner_map.values() {
            if emitted_for_link >= MAX_VALUES_PER_LINK {
                return;
            }
            let Some(col_b) = extract_column_only_idx(inner) else {
                continue;
            };
            if col_a == col_b {
                continue;
            }
            let Some(val_obj) = inner.get("value").and_then(serde_json::Value::as_object) else {
                continue;
            };
            if let Some(status) = val_obj.get("status").and_then(serde_json::Value::as_str)
                && !status.eq_ignore_ascii_case("VALID")
            {
                continue;
            }
            let p_or_q = val_obj
                .get("pValueAdjusted")
                .and_then(extract_bounded_number)
                .map(|(v, b)| (v, b, false))
                .or_else(|| val_obj.get("qValue").and_then(extract_bounded_number).map(|(v, b)| (v, b, true)))
                .or_else(|| val_obj.get("pValueIndividual").and_then(extract_bounded_number).map(|(v, b)| (v, b, false)));
            let means_diff = link
                .diff_field
                .and_then(|field| val_obj.get(field))
                .and_then(|v| v.as_f64().or_else(|| v.get("value").and_then(serde_json::Value::as_f64)))
                .filter(|v| v.is_finite());
            if p_or_q.is_none() && means_diff.is_none() {
                continue;
            }
            let pair_key = (col_a.min(col_b), col_a.max(col_b));
            if !seen_pairs.insert(pair_key) {
                continue;
            }
            out.push(CachedPairwiseRef { col_a, col_b, p_or_q, means_diff, p_abs_tol: link.p_abs_tol });
            emitted_for_link += 1;
        }
    }
}

/// Return `true` when `params.json` overrides `"log(inhibitor) vs. response -- variable slope (four parameters)"`
/// with an explicit `(x-logic50)` definition matching CurveBook's unnegated HillSlope sign.
fn params_has_inhibitor_4pl_positive_def(params_json: &serde_json::Value) -> bool {
    let content = params_json.get("content").and_then(serde_json::Value::as_object).or_else(|| params_json.as_object());
    let eq = get_obj(get_obj(content, "model"), "equation");
    let Some(name) = get_str(eq, "name") else {
        return false;
    };
    let definition = get_str(eq, "definition");
    map_nonlinear_equation(name, definition).is_some_and(|m| m.equation_id == "log_inhibitor_vs_response_4pl" && !m.is_negated("HillSlope"))
}

/// Extract all crosswalked scalar and pairwise references from a `.prism` `results.json` document
/// in one bounded pass.
#[must_use]
pub fn extract_cached_analysis_reference(foreign_class: &str, results_val: &serde_json::Value) -> CachedAnalysisReference {
    extract_cached_analysis_reference_with_params(foreign_class, None, results_val)
}

/// Extract all crosswalked scalar and pairwise references from `.prism` `results.json`, consulting
/// optional `parameters.json` (for example `(x-logic50)` equation definition overrides).
#[must_use]
pub fn extract_cached_analysis_reference_with_params(
    foreign_class: &str,
    params_val: Option<&serde_json::Value>,
    results_val: &serde_json::Value,
) -> CachedAnalysisReference {
    let class = foreign_class.trim();
    let negate_hill =
        cached_results_has_negated_inhibitor_4pl_hill_slope(class, results_val) && !params_val.is_some_and(params_has_inhibitor_4pl_positive_def);
    let mut reference = CachedAnalysisReference { negate_inhibitor_4pl_hill_slope: negate_hill, ..CachedAnalysisReference::default() };
    for scalar_link in CACHED_SCALAR_LINKS.iter().filter(|l| l.foreign_class.eq_ignore_ascii_case(class)) {
        for (data_set_index, value, bound) in cached_values_with_bounds_for_link(scalar_link, results_val) {
            reference.scalars.push(CachedScalarRef {
                key: scalar_link.curvebook_key.to_owned(),
                data_set_index,
                value,
                bound,
                comparison: scalar_link.comparison,
            });
        }
    }
    for pw_link in CACHED_PAIRWISE_LINKS.iter().filter(|l| l.foreign_class.eq_ignore_ascii_case(class)) {
        collect_pairwise_refs_for_link(pw_link, results_val, &mut reference.pairwise);
    }
    reference
}

pub(super) fn scalar_display_meta(curvebook_key: &str, data_set_index: Option<usize>) -> (String, String) {
    let (sym, base) = match curvebook_key {
        "PValue" | "P value" => ("p", "P value"),
        "Row Factor: P" => ("p", "Row Factor P value"),
        "Column Factor: P" => ("p", "Column Factor P value"),
        "Row Factor × Column Factor: P" => ("p", "Row Factor × Column Factor P value"),
        "Log-rank P value" => ("p", "Log-rank P value"),
        "Gehan-Breslow-Wilcoxon P" => ("p", "Gehan-Breslow-Wilcoxon P value"),
        "t" => ("t", "t statistic"),
        "F" => ("F", "F statistic"),
        "Row Factor: F" => ("F", "Row Factor F statistic"),
        "Column Factor: F" => ("F", "Column Factor F statistic"),
        "Row Factor × Column Factor: F" => ("F", "Row Factor × Column Factor F statistic"),
        "R squared" => ("R²", "R squared"),
        "MS residual" => ("MS", "MS residual"),
        "N" => ("n", "N"),
        "Mean" => ("mean", "Mean"),
        "SD" => ("SD", "SD"),
        "SEM" => ("SEM", "SEM"),
        "Median" => ("median", "Median"),
        "Log-rank chi-square" => ("χ²", "Log-rank chi-square"),
        "Gehan-Breslow-Wilcoxon chi-square" => ("χ²", "Gehan-Breslow-Wilcoxon chi-square"),
        "TotalArea" => ("AUC", "Total area"),
        "OutlierCount" => ("outliers", "Outlier count"),
        other => (other, other),
    };
    let label = match data_set_index {
        Some(idx) => format!("{base} (column {})", idx + 1),
        None => base.to_owned(),
    };
    (sym.to_owned(), label)
}

fn resolve_factorial_alias_scalar<'a>(recomputed: &'a ResultSheet, key: &str) -> Option<&'a ResultScalarEntry> {
    if !matches!(&recomputed.analysis.kind, AnalysisKind::FactorialAnova(_)) {
        return None;
    }
    let (nth_non_interaction, want_interaction, suffix) = match key {
        "Row Factor: F" => (0, false, ": F"),
        "Row Factor: P" => (0, false, ": P"),
        "Column Factor: F" => (1, false, ": F"),
        "Column Factor: P" => (1, false, ": P"),
        "Row Factor × Column Factor: F" => (0, true, ": F"),
        "Row Factor × Column Factor: P" => (0, true, ": P"),
        _ => return None,
    };
    recomputed
        .scalars
        .iter()
        .filter(|e| e.data_set_index.is_none() && e.value.is_finite() && e.key.ends_with(suffix) && e.key.contains(" × ") == want_interaction)
        .nth(nth_non_interaction)
}

fn compare_scalar_ref(
    recomputed: &ResultSheet,
    scalar_ref: &CachedScalarRef,
    negate_hill: bool,
    abs_t: f64,
    rel_t: f64,
    diag: &mut CachedResultDiagnostic,
) {
    let Some(rec) = recomputed
        .scalars
        .iter()
        .find(|e| e.key.eq_ignore_ascii_case(&scalar_ref.key) && e.data_set_index == scalar_ref.data_set_index && e.value.is_finite())
        .or_else(|| if scalar_ref.data_set_index.is_none() { resolve_factorial_alias_scalar(recomputed, &scalar_ref.key) } else { None })
    else {
        return;
    };
    let expected_cached = if negate_hill && scalar_ref.key.eq_ignore_ascii_case("HillSlope") { -scalar_ref.value } else { scalar_ref.value };
    let (a, b) = match scalar_ref.comparison {
        CrosswalkComparison::Signed => (rec.value, expected_cached),
        CrosswalkComparison::Magnitude => (rec.value.abs(), expected_cached.abs()),
    };
    diag.compared_count += 1;
    *diag.compared_by_key.entry(scalar_ref.key.clone()).or_insert(0) += 1;
    if !scalar_ref.bound.agrees(a, b, abs_t, rel_t) {
        let abs_diff = (a - b).abs();
        let scale = a.abs().max(b.abs());
        let rel_diff = if scale > 0.0 { abs_diff / scale } else { 0.0 };
        let (symbol, quantity_label) = scalar_display_meta(&scalar_ref.key, scalar_ref.data_set_index);
        diag.disagreements.push(CachedScalarDiff {
            key: scalar_ref.key.clone(),
            symbol,
            quantity_label,
            data_set_index: scalar_ref.data_set_index,
            recomputed: rec.value,
            cached: scalar_ref.value,
            bound: scalar_ref.bound,
            abs_diff,
            rel_diff,
        });
    }
}

fn pairwise_display_label(cmp: &PairwiseComparisonRecord) -> String {
    let a = if cmp.label_a.trim().is_empty() { default_column_label(cmp.group_a) } else { cmp.label_a.clone() };
    let b = if cmp.label_b.trim().is_empty() { default_column_label(cmp.group_b) } else { cmp.label_b.clone() };
    format!("{a} vs {b}")
}

fn compare_pairwise_ref(recomputed: &ResultSheet, pw: &CachedPairwiseRef, abs_t: f64, rel_t: f64, diag: &mut CachedResultDiagnostic) {
    let target_pair = (pw.col_a.min(pw.col_b), pw.col_a.max(pw.col_b));
    let matched = match pw.p_or_q {
        Some((_, _, is_fdr_q)) => recomputed
            .pairwise_comparisons
            .iter()
            .find(|cmp| (cmp.group_a.min(cmp.group_b), cmp.group_a.max(cmp.group_b)) == target_pair && cmp.is_fdr_q == is_fdr_q),
        None => recomputed.pairwise_comparisons.iter().find(|cmp| (cmp.group_a.min(cmp.group_b), cmp.group_a.max(cmp.group_b)) == target_pair),
    };
    let Some(cmp) = matched else {
        return;
    };
    let pair_label = pairwise_display_label(cmp);

    if let Some((cached_p, bound, is_fdr_q)) = pw.p_or_q
        && cmp.raw_p_or_q.is_finite()
    {
        let (key, symbol, qty_suffix) =
            if is_fdr_q { ("Pairwise FDR q", "q", "FDR q-value") } else { ("Pairwise adjusted P", "p", "adjusted p-value") };
        let p_abs = pw.p_abs_tol.filter(|t| t.is_finite() && *t >= 0.0).map_or(abs_t, |override_tol| abs_t.max(override_tol));
        diag.compared_count += 1;
        diag.pairwise_compared_count += 1;
        *diag.compared_by_key.entry(key.to_owned()).or_insert(0) += 1;
        if !bound.agrees(cmp.raw_p_or_q, cached_p, p_abs, rel_t) {
            let abs_diff = (cmp.raw_p_or_q - cached_p).abs();
            let scale = cmp.raw_p_or_q.abs().max(cached_p.abs());
            let rel_diff = if scale > 0.0 { abs_diff / scale } else { 0.0 };
            diag.pairwise_disagreements += 1;
            diag.disagreements.push(CachedScalarDiff {
                key: key.to_owned(),
                symbol: symbol.to_owned(),
                quantity_label: format!("{pair_label} {qty_suffix}"),
                data_set_index: None,
                recomputed: cmp.raw_p_or_q,
                cached: cached_p,
                bound,
                abs_diff,
                rel_diff,
            });
        }
    }

    if let Some(cached_diff) = pw.means_diff
        && let Some(rec_diff) = cmp.estimate_diff.filter(|v| v.is_finite())
    {
        let key = "Pairwise mean difference";
        let a = rec_diff.abs();
        let b = cached_diff.abs();
        diag.compared_count += 1;
        diag.pairwise_compared_count += 1;
        *diag.compared_by_key.entry(key.to_owned()).or_insert(0) += 1;
        if !CachedBound::Equal.agrees(a, b, abs_t, rel_t) {
            let abs_diff = (a - b).abs();
            let scale = a.max(b);
            let rel_diff = if scale > 0.0 { abs_diff / scale } else { 0.0 };
            diag.pairwise_disagreements += 1;
            diag.disagreements.push(CachedScalarDiff {
                key: key.to_owned(),
                symbol: String::from("|mean diff|"),
                quantity_label: format!("{pair_label} mean difference"),
                data_set_index: None,
                recomputed: a,
                cached: b,
                bound: CachedBound::Equal,
                abs_diff,
                rel_diff,
            });
        }
    }
}

/// Compare a recomputed [`ResultSheet`] against a pre-extracted [`CachedAnalysisReference`]
/// (both scalars and pairwise post-test comparisons) within
/// `max(abs_tol, rel_tol * max(|recomputed|, |cached|))`, respecting [`CachedBound`] inequalities.
///
/// Unmatched cached entries are skipped rather than counted as agreement. CurveBook never adjusts
/// its own outputs to match cached values.
#[must_use]
pub fn compare_recomputed_against_reference(
    recomputed: &ResultSheet,
    reference: &CachedAnalysisReference,
    abs_tol: f64,
    rel_tol: f64,
) -> CachedResultDiagnostic {
    let mut diag = CachedResultDiagnostic::default();
    let abs_t = if abs_tol.is_finite() && abs_tol >= 0.0 { abs_tol } else { 0.0 };
    let rel_t = if rel_tol.is_finite() && rel_tol >= 0.0 { rel_tol } else { 0.0 };
    let negate_hill = reference.negate_inhibitor_4pl_hill_slope
        && matches!(&recomputed.analysis.kind, AnalysisKind::NonlinearRegression(nl) if nl.equation_id == "log_inhibitor_vs_response_4pl");
    for scalar_ref in &reference.scalars {
        compare_scalar_ref(recomputed, scalar_ref, negate_hill, abs_t, rel_t, &mut diag);
    }
    for pw in &reference.pairwise {
        compare_pairwise_ref(recomputed, pw, abs_t, rel_t, &mut diag);
    }
    diag
}

/// Compare a recomputed [`ResultSheet`] against a cached `results.json` through
/// [`CACHED_SCALAR_LINKS`] and [`CACHED_PAIRWISE_LINKS`].
#[must_use]
pub fn compare_recomputed_against_cached_results(
    recomputed: &ResultSheet,
    foreign_class: &str,
    results_val: &serde_json::Value,
    abs_tol: f64,
    rel_tol: f64,
) -> CachedResultDiagnostic {
    let reference = extract_cached_analysis_reference(foreign_class, results_val);
    compare_recomputed_against_reference(recomputed, &reference, abs_tol, rel_tol)
}
