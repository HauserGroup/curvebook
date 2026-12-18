use std::collections::{BTreeMap, HashSet};

use curvebook_math::SafeClamp;

use curvebook_doc::{
    AnalysisKind, AreaUnderCurveSpec, AsymmetricCiTransformPolicy, AucBaseline, ConfidenceLevel, ConvergenceStrictness, DataSheet, DescriptiveSpec,
    ErrorPropagationMode, FactorialAnovaSpec, FactorialComparisonFamilyMode, FitMethod, IdentifiabilityMode, MathTransformPreset,
    ModelComparisonMethod, ModelComparisonQuestion, MultiplicityMethod, MultiplicitySpec, NonlinearFitSpec, NormalizeAnchor, OneWayAnovaSpec,
    OneWayMethod, OutlierHandling, OutlierSpec, ParameterRule, ParameterScope, RemlZeroVariancePolicy, RepeatedMeasuresDesign, ReplicateFitMode,
    RmSphericityCorrection, SubcolumnAggregation, SurvivalAnalysisSpec, TableArchetype, TransformAnalysisSpec, TwoGroupMethod, TwoGroupSpec,
    WeightingScheme, WeightingSource, validate_confidence_level,
};

use super::crosswalk::TranslatedAnalysis;
use super::registry::{AnalysisVerificationStatus, extract_analysis_design_key, find_analysis_mapping, find_verified_analysis_design};

/// Translate an external `.prism` `parameters.json` document into a CurveBook [`AnalysisKind`]
/// and any blocking option notes. Returns `None` when `foreign_class` is unmapped.
#[must_use]
pub fn translate_analysis_parameters(foreign_class: &str, params_json: &serde_json::Value) -> Option<TranslatedAnalysis> {
    let row = find_analysis_mapping(foreign_class)?;
    let content = params_json.get("content").and_then(serde_json::Value::as_object).or_else(|| params_json.as_object());
    let design_key = extract_analysis_design_key(row.foreign_class, params_json);
    let mut blocking = Vec::new();
    let mut confidence_level = None;
    let kind = match row.foreign_class {
        "T_TESTS_AND_NONPARAMETRIC" => translate_two_group(content, &mut blocking),
        "ONE_WAY_ANOVA" => {
            let (k, cl) = translate_one_way_anova(content, &mut blocking);
            confidence_level = cl;
            k
        }
        "TWO_WAY_ANOVA" => {
            let (k, cl) = translate_two_way_anova(content, &mut blocking);
            confidence_level = cl;
            k
        }
        "NONLINEAR_REGRESSION" => translate_nonlinear(content, &mut blocking),
        "NORMALITY_TESTS" => translate_normality_tests(content, &mut blocking),
        "TRNSFORM" => translate_math_transform(content, &mut blocking),
        "NORMALIZE" => translate_normalize(content, &mut blocking),
        "DESCRIPTIVE_STATISTICS" => translate_descriptive(content, &mut blocking),
        "AREA_UNDER_CURVE" => translate_auc(content, &mut blocking),
        "IDENTIFY_OUTLIERS" => translate_outliers(content, &mut blocking),
        "SURVIVAL" => translate_survival(content, &mut blocking),
        _ => return None,
    };
    // Additive (no-interaction) two-way ANOVA (`max_interaction_order < 2`) is translated cleanly,
    // but the corpus-verified `ORDINARY_ANOVA` promotion row covers interaction models only.
    let unpromoted_additive_two_way = matches!(&kind, AnalysisKind::FactorialAnova(f) if f.max_interaction_order < 2);
    let verification = if blocking.is_empty() && !unpromoted_additive_two_way && find_verified_analysis_design(&design_key).is_some() {
        AnalysisVerificationStatus::CorpusVerified
    } else {
        AnalysisVerificationStatus::Unverified
    };
    Some(TranslatedAnalysis { kind, verification, confidence_level, blocking_options: blocking })
}

pub(super) type JsonMap = serde_json::Map<String, serde_json::Value>;

pub(super) fn get_str<'a>(map: Option<&'a JsonMap>, key: &str) -> Option<&'a str> {
    map?.get(key)?.as_str()
}

pub(super) fn get_obj<'a>(map: Option<&'a JsonMap>, key: &str) -> Option<&'a JsonMap> {
    map?.get(key)?.as_object()
}

pub(super) fn get_bool(map: Option<&JsonMap>, key: &str) -> Option<bool> {
    map?.get(key)?.as_bool()
}

fn get_f64(map: Option<&JsonMap>, key: &str) -> Option<f64> {
    map?.get(key)?.as_f64().filter(|v| v.is_finite())
}

fn translate_two_group(content: Option<&JsonMap>, blocking: &mut Vec<String>) -> AnalysisKind {
    let design = get_str(content, "experimentalDesign").unwrap_or("UNPAIRED_T_TEST");
    let method = match design {
        "UNPAIRED_T_TEST" => TwoGroupMethod::UnpairedT,
        "WELCH_T_TEST" | "UNPAIRED_WELCH_T_TEST" => TwoGroupMethod::WelchT,
        "PAIRED_T_TEST" => TwoGroupMethod::PairedT,
        "RATIO_PAIRED_T_TEST" => TwoGroupMethod::RatioPairedT,
        "LOGNORMAL_UNPAIRED_T_TEST" => TwoGroupMethod::LognormalUnpairedT,
        "MANN_WHITNEY" | "MANN_WHITNEY_TEST" => TwoGroupMethod::MannWhitneyU,
        "WILCOXON" | "WILCOXON_TEST" | "WILCOXON_MATCHED_PAIRS" => TwoGroupMethod::WilcoxonSignedRank,
        "KOLMOGOROV_SMIRNOV" | "KOLMOGOROV_SMIRNOV_TEST" => TwoGroupMethod::KolmogorovSmirnov,
        other => {
            blocking.push(format!("unmapped experimentalDesign `{other}`"));
            TwoGroupMethod::UnpairedT
        }
    };
    let options = get_obj(content, "options");
    let two_tailed = match get_str(options, "pValueTailType") {
        None | Some("P_VALUE_TWO_TAILED") => true,
        Some("P_VALUE_ONE_TAILED") => false,
        Some(other) => {
            blocking.push(format!("unmapped pValueTailType `{other}`"));
            true
        }
    };
    AnalysisKind::TwoGroupComparison(TwoGroupSpec { method, two_tailed, compute_effect_sizes: true, ..TwoGroupSpec::default() })
}

struct ParsedPostTests {
    multiplicity: MultiplicitySpec,
    confidence_level: Option<ConfidenceLevel>,
    control_factor: Option<usize>,
    comparison_family_mode: FactorialComparisonFamilyMode,
}

impl Default for ParsedPostTests {
    fn default() -> Self {
        Self {
            multiplicity: MultiplicitySpec::default(),
            confidence_level: None,
            control_factor: None,
            comparison_family_mode: FactorialComparisonFamilyMode::Standard,
        }
    }
}

fn map_two_way_means_design_type(
    pairwise: Option<&JsonMap>,
    family_label: &str,
    blocking: &mut Vec<String>,
) -> Option<(usize, FactorialComparisonFamilyMode, &'static str)> {
    let Some(means_design) = get_str(pairwise, "meansDesignType") else {
        blocking.push(format!("two-way {family_label} comparison is missing `meansDesignType`"));
        return None;
    };
    match means_design {
        "COMPARE_CELLS_BY_COLUMNS_WITHIN_ROWS_SEPARATE_FAMILIES" => {
            Some((1_usize, FactorialComparisonFamilyMode::PerSliceFamilies, "COMPARE_CELLS_BY_COLUMNS_WITHIN_ROWS_SEPARATE_FAMILIES"))
        }
        "COMPARE_CELLS_BY_ROWS_WITHIN_COLUMNS_SEPARATE_FAMILIES" => {
            Some((0_usize, FactorialComparisonFamilyMode::PerSliceFamilies, "COMPARE_CELLS_BY_ROWS_WITHIN_COLUMNS_SEPARATE_FAMILIES"))
        }
        "COMPARE_CELLS_BY_COLUMNS_WITHIN_ROWS_SINGLE_FAMILY" => {
            Some((1_usize, FactorialComparisonFamilyMode::TwoFactorFamilies, "COMPARE_CELLS_BY_COLUMNS_WITHIN_ROWS_SINGLE_FAMILY"))
        }
        "COMPARE_CELLS_BY_ROWS_WITHIN_COLUMNS_SINGLE_FAMILY" => {
            Some((0_usize, FactorialComparisonFamilyMode::TwoFactorFamilies, "COMPARE_CELLS_BY_ROWS_WITHIN_COLUMNS_SINGLE_FAMILY"))
        }
        "COMPARE_COLUMNS" => Some((1_usize, FactorialComparisonFamilyMode::Standard, "COMPARE_COLUMNS")),
        "COMPARE_ROWS" => Some((0_usize, FactorialComparisonFamilyMode::Standard, "COMPARE_ROWS")),
        "COMPARE_CELLS" => {
            blocking.push(format!("two-way {family_label} `COMPARE_CELLS` requires two-dimensional cell coordinates"));
            None
        }
        other => {
            blocking.push(format!("unmapped two-way {family_label} meansDesignType `{other}`"));
            None
        }
    }
}

fn parse_pair_member_indices(member: &serde_json::Value) -> (Option<usize>, Option<usize>) {
    let obj = member.as_object();
    let col_idx = get_obj(obj, "col").and_then(|c| c.get("idx")).and_then(serde_json::Value::as_u64).and_then(|i| usize::try_from(i).ok());
    let row_idx = get_obj(obj, "row").and_then(|r| r.get("idx")).and_then(serde_json::Value::as_u64).and_then(|i| usize::try_from(i).ok());
    (row_idx, col_idx)
}

fn parse_control_vs_all_target(
    pairwise: Option<&JsonMap>,
    design_obj: Option<&JsonMap>,
    is_two_way: bool,
    blocking: &mut Vec<String>,
) -> Option<(usize, Option<usize>, FactorialComparisonFamilyMode)> {
    let control_id = get_obj(design_obj, "controlID");
    let col_idx = get_obj(control_id, "col").and_then(|c| c.get("idx")).and_then(serde_json::Value::as_u64).and_then(|i| usize::try_from(i).ok());
    let row_idx = get_obj(control_id, "row").and_then(|r| r.get("idx")).and_then(serde_json::Value::as_u64).and_then(|i| usize::try_from(i).ok());

    if !is_two_way {
        if row_idx.is_some() {
            blocking.push(String::from("one-way control-versus-all controlID specifies a row index"));
            return None;
        }
        return match col_idx {
            Some(c) => Some((c, None, FactorialComparisonFamilyMode::Standard)),
            None => {
                blocking.push(String::from("control-versus-all control group is missing"));
                None
            }
        };
    }

    let (target_factor, family_mode, means_design) = map_two_way_means_design_type(pairwise, "control-versus-all", blocking)?;
    match (target_factor, row_idx, col_idx) {
        (0, Some(r), None) => Some((r, Some(0), family_mode)),
        (1, None, Some(c)) => Some((c, Some(1), family_mode)),
        _ => {
            blocking.push(format!("two-way control-versus-all controlID does not match `{means_design}`"));
            None
        }
    }
}

struct ParsedSelectedPairs {
    pairs: Vec<(usize, usize)>,
    control_factor: Option<usize>,
    family_mode: FactorialComparisonFamilyMode,
}

fn parse_selected_pairs_target(
    pairwise: Option<&JsonMap>,
    design_obj: Option<&JsonMap>,
    is_two_way: bool,
    blocking: &mut Vec<String>,
) -> Option<ParsedSelectedPairs> {
    let (target_factor, family_mode, means_design) = if is_two_way {
        let (tf, fm, md) = map_two_way_means_design_type(pairwise, "selected-pairs", blocking)?;
        (Some(tf), fm, Some(md))
    } else {
        (None, FactorialComparisonFamilyMode::Standard, None)
    };

    let Some(raw_list) = design_obj.and_then(|d| d.get("selectedPairIDList")).and_then(serde_json::Value::as_array) else {
        blocking.push(String::from("selected-pairs comparison is missing `selectedPairIDList`"));
        return None;
    };
    if raw_list.is_empty() {
        blocking.push(String::from("selected-pairs comparison has empty `selectedPairIDList`"));
        return None;
    }

    let mut pairs = Vec::new();
    let mut seen = HashSet::new();
    let mut null_slots = 0_usize;

    for entry in raw_list {
        let Some(pair_arr) = entry.as_array() else {
            blocking.push(String::from("selected-pairs entry is not a two-element pair"));
            return None;
        };
        let [first, second] = pair_arr.as_slice() else {
            blocking.push(String::from("selected-pairs entry does not contain two members"));
            return None;
        };
        if first.is_null() && second.is_null() {
            null_slots += 1;
            continue;
        }
        if first.is_null() || second.is_null() {
            blocking.push(String::from("selected-pairs entry has an incomplete pair"));
            return None;
        }
        let (r0, c0) = parse_pair_member_indices(first);
        let (r1, c1) = parse_pair_member_indices(second);
        let (idx_a, idx_b) = match target_factor {
            None => match (r0, c0, r1, c1) {
                (None, Some(a), None, Some(b)) => (a, b),
                _ => {
                    blocking.push(String::from("one-way selected-pairs member is missing `col.idx` or specifies a row index"));
                    return None;
                }
            },
            Some(0) => match (r0, c0, r1, c1) {
                (Some(a), None, Some(b), None) => (a, b),
                _ => {
                    let md = means_design.unwrap_or("COMPARE_ROWS");
                    blocking.push(format!("two-way selected-pairs member does not match `{md}`"));
                    return None;
                }
            },
            Some(1) => match (r0, c0, r1, c1) {
                (None, Some(a), None, Some(b)) => (a, b),
                _ => {
                    let md = means_design.unwrap_or("COMPARE_COLUMNS");
                    blocking.push(format!("two-way selected-pairs member does not match `{md}`"));
                    return None;
                }
            },
            Some(_) => {
                blocking.push(String::from("unmapped two-way selected-pairs factor axis"));
                return None;
            }
        };
        if idx_a == idx_b {
            blocking.push(format!("selected-pairs list contains self-pair ({idx_a}, {idx_b})"));
            return None;
        }
        let canon = (idx_a.min(idx_b), idx_a.max(idx_b));
        if !seen.insert(canon) {
            blocking.push(format!("selected-pairs list contains duplicate pair ({idx_a}, {idx_b})"));
            return None;
        }
        pairs.push((idx_a, idx_b));
    }

    if pairs.is_empty() {
        if null_slots > 0 {
            blocking.push(String::from("selected-pairs list contains only null placeholders (targets omitted)"));
        } else {
            blocking.push(String::from("selected-pairs comparison has empty `selectedPairIDList`"));
        }
        return None;
    }

    Some(ParsedSelectedPairs { pairs, control_factor: target_factor, family_mode })
}

/// Translate `postTests` into a [`MultiplicitySpec`] plus optional two-way control-factor and
/// comparison-family routing.
///
/// `multipleComparisons.type` selects the branch (`STATISTICAL` → `statistical.test`, `FDR` →
/// `fdr.test`, `NO_CORRECTION` → unadjusted), and `pairwiseTests.pairwiseDesign.type` selects the
/// comparison family. `BONFERRONI_DUNN` denotes single-step Bonferroni (Dunn 1961) and
/// `BONFERRONI_SIDAK` denotes single-step Šidák (1967), with no distinguishing sub-field in
/// `parameters.json` (see `docs/evidence/interop-format-notes.md`). `ALL_VS_ALL`,
/// `CONTROL_VS_ALL`, and one-way / 1D two-way `SELECTED_VS_SELECTED` families translate; column
/// targets keep their sheet data-set indices and must lie in the analysed selection
/// ([`check_control_in_selection`]). Trailing `[null, null]` placeholder slots in
/// `selectedPairIDList` are skipped when at least one valid pair is present; empty lists,
/// all-null placeholder lists, incomplete pairs, `STATISTICAL` with `NO_TEST`, unknown test names,
/// and 2D `COMPARE_CELLS` targets stay explicitly blocked.
fn parse_post_test_threshold(mc: Option<&JsonMap>, is_fdr: bool, blocking: &mut Vec<String>) -> (f64, Option<ConfidenceLevel>) {
    if is_fdr {
        let opts = get_obj(get_obj(mc, "fdr"), "options");
        if let Some(raw_pct) = opts.and_then(|o| o.get("discoveryLevel")) {
            let Some(pct) = raw_pct.as_f64().filter(|&v| v.is_finite() && v > 0.0 && v < 100.0) else {
                blocking.push(String::from("invalid FDR `discoveryLevel`; must be finite percent in (0, 100)"));
                return (0.05, None);
            };
            return (pct / 100.0, None);
        }
        let Some(raw) = opts.and_then(|o| o.get("q").or_else(|| o.get("Q")).or_else(|| o.get("desiredFdr")).or_else(|| o.get("significanceLevel")))
        else {
            return (0.05, None);
        };
        let Some(q) = raw.as_f64().filter(|&v| v.is_finite() && v > 0.0 && v < 1.0) else {
            blocking.push(String::from("invalid FDR threshold `Q`; must be finite in (0, 1)"));
            return (0.05, None);
        };
        return (q, None);
    }

    let opts = get_obj(get_obj(mc, "statistical"), "options");
    let Some(raw) = opts.and_then(|o| o.get("significanceLevel")) else {
        return (0.05, None);
    };
    let Some(alpha) = raw.as_f64().filter(|&v| v.is_finite() && v > 0.0 && v < 1.0) else {
        blocking.push(String::from("invalid statistical `significanceLevel`; must be finite in (0, 1)"));
        return (0.05, None);
    };
    let pct = (1.0 - alpha) * 100.0;
    match validate_confidence_level(pct) {
        Ok(cl) => (alpha, Some(cl)),
        Err(_) => {
            blocking.push(String::from("statistical `significanceLevel` yields confidence level outside [0.01, 99.99]%"));
            (alpha, None)
        }
    }
}

fn map_all_vs_all_method(test: &str, is_two_way: bool, blocking: &mut Vec<String>) -> MultiplicityMethod {
    match test {
        "TUKEY" | "TUKEY_HSD" => MultiplicityMethod::TukeyHsd,
        "HOLM_SIDAK" => MultiplicityMethod::HolmSidak,
        "BONFERRONI_DUNN" | "BONFERRONI" => MultiplicityMethod::Bonferroni,
        "BONFERRONI_SIDAK" | "SIDAK" => MultiplicityMethod::Sidak,
        "DUNNET_T3" | "DUNNETT_T3" => MultiplicityMethod::DunnettT3,
        "GAMES_HOWELL" => MultiplicityMethod::GamesHowell,
        "TAMHANE_T2" => MultiplicityMethod::TamhaneT2,
        "DUNN" if !is_two_way => MultiplicityMethod::DunnRankSum,
        "BENJAMINI_HOCHBERG" => MultiplicityMethod::BenjaminiHochbergFdr,
        "BENJAMINI_YEKUTIELI" => MultiplicityMethod::BenjaminiYekutieliFdr,
        "TWO_STAGE_BKY" | "BENJAMINI_KRIEGER_YEKUTIELI" => MultiplicityMethod::TwoStageBkyFdr,
        "FISHER_LSD" | "UNCORRECTED_FISHER_LSD" => MultiplicityMethod::FisherLsd,
        other => {
            blocking.push(format!("unmapped multipleComparisons test `{other}`"));
            MultiplicityMethod::None
        }
    }
}

fn apply_two_way_all_vs_all_design(pairwise: Option<&JsonMap>, parsed: &mut ParsedPostTests, blocking: &mut Vec<String>) {
    if let Some((tf, fm, _)) = map_two_way_means_design_type(pairwise, "all-versus-all", blocking) {
        parsed.control_factor = Some(tf);
        parsed.comparison_family_mode = fm;
    }
}

fn parse_multiplicity(post_tests: Option<&JsonMap>, is_two_way: bool, blocking: &mut Vec<String>) -> ParsedPostTests {
    let mut parsed = ParsedPostTests::default();
    let Some(pt) = post_tests else {
        return parsed;
    };
    if matches!(get_str(Some(pt), "type"), None | Some("NO_TESTS")) {
        return parsed;
    }
    let pairwise = get_obj(Some(pt), "pairwiseTests");
    let mc = get_obj(pairwise, "multipleComparisons");
    let mc_type = get_str(mc, "type");
    let design_obj = get_obj(pairwise, "pairwiseDesign");
    let family = get_str(design_obj, "type").unwrap_or("ALL_VS_ALL");
    let is_fdr = mc_type == Some("FDR");
    let (threshold, conf_level) = parse_post_test_threshold(mc, is_fdr, blocking);
    parsed.multiplicity.threshold = threshold;
    parsed.confidence_level = conf_level;

    let raw_test = match mc_type {
        Some("NO_CORRECTION") => {
            if family == "CONTROL_VS_ALL" {
                if let Some((ctrl, control_factor, family_mode)) = parse_control_vs_all_target(pairwise, design_obj, is_two_way, blocking) {
                    parsed.multiplicity.method = MultiplicityMethod::FisherLsd;
                    parsed.multiplicity.control_column = Some(ctrl);
                    parsed.control_factor = control_factor;
                    parsed.comparison_family_mode = family_mode;
                }
            } else if family == "SELECTED_VS_SELECTED" {
                if let Some(sel) = parse_selected_pairs_target(pairwise, design_obj, is_two_way, blocking) {
                    parsed.multiplicity.method = MultiplicityMethod::FisherLsd;
                    parsed.multiplicity.selected_pairs = Some(sel.pairs);
                    parsed.control_factor = sel.control_factor;
                    parsed.comparison_family_mode = sel.family_mode;
                }
            } else if family == "ALL_VS_ALL" {
                parsed.multiplicity.method = MultiplicityMethod::FisherLsd;
                if is_two_way {
                    apply_two_way_all_vs_all_design(pairwise, &mut parsed, blocking);
                }
            } else {
                blocking.push(format!("unadjusted pairwise comparison family `{family}`"));
            }
            return parsed;
        }
        None => {
            if family != "ALL_VS_ALL" {
                blocking.push(format!("unadjusted pairwise comparison family `{family}`"));
            }
            return parsed;
        }
        Some("STATISTICAL") => get_str(get_obj(mc, "statistical"), "test").or_else(|| get_str(mc, "statistical")),
        Some("FDR") => get_str(get_obj(mc, "fdr"), "test").or_else(|| get_str(mc, "fdr")),
        Some(other) => {
            blocking.push(format!("unmapped multipleComparisons type `{other}`"));
            return parsed;
        }
    };

    let raw_upper = raw_test.map(str::to_ascii_uppercase);
    let Some(test) = raw_upper.as_deref().filter(|t| *t != "NO_TEST" && *t != "NONE" && *t != "NO_CORRECTION") else {
        if family == "CONTROL_VS_ALL" || family == "SELECTED_VS_SELECTED" {
            let token = raw_upper.as_deref().unwrap_or("NONE");
            blocking.push(format!("unspecified statistical test `{token}` for pairwise comparison family `{family}`"));
        } else if family != "ALL_VS_ALL" {
            blocking.push(format!("unadjusted pairwise comparison family `{family}`"));
        }
        return parsed;
    };

    match family {
        "CONTROL_VS_ALL" => {
            let mapped = match test {
                "DUNNET" | "DUNNETT" => Some(None),
                "HOLM_SIDAK" => Some(Some(MultiplicityMethod::HolmSidak)),
                "BONFERRONI_DUNN" | "BONFERRONI" => Some(Some(MultiplicityMethod::Bonferroni)),
                "BONFERRONI_SIDAK" | "SIDAK" => Some(Some(MultiplicityMethod::Sidak)),
                "DUNN" if !is_two_way => Some(Some(MultiplicityMethod::DunnRankSum)),
                "DUNNET_T3" | "DUNNETT_T3" => Some(Some(MultiplicityMethod::DunnettT3)),
                "TAMHANE_T2" => Some(Some(MultiplicityMethod::TamhaneT2)),
                "FISHER_LSD" | "UNCORRECTED_FISHER_LSD" => Some(Some(MultiplicityMethod::FisherLsd)),
                "BENJAMINI_HOCHBERG" => Some(Some(MultiplicityMethod::BenjaminiHochbergFdr)),
                "BENJAMINI_YEKUTIELI" => Some(Some(MultiplicityMethod::BenjaminiYekutieliFdr)),
                "TWO_STAGE_BKY" | "BENJAMINI_KRIEGER_YEKUTIELI" => Some(Some(MultiplicityMethod::TwoStageBkyFdr)),
                _ => None,
            };
            let Some(method_opt) = mapped else {
                blocking.push(format!("unmapped pairwise comparison family `{family}` with `{test}`"));
                return parsed;
            };
            if let Some((ctrl, control_factor, family_mode)) = parse_control_vs_all_target(pairwise, design_obj, is_two_way, blocking) {
                match method_opt {
                    None => {
                        parsed.multiplicity.method = MultiplicityMethod::Dunnett { control_column: ctrl };
                        parsed.multiplicity.control_column = None;
                    }
                    Some(method) => {
                        parsed.multiplicity.method = method;
                        parsed.multiplicity.control_column = Some(ctrl);
                    }
                }
                parsed.control_factor = control_factor;
                parsed.comparison_family_mode = family_mode;
            }
        }
        "SELECTED_VS_SELECTED" => {
            let mapped = match test {
                "HOLM_SIDAK" => Some(MultiplicityMethod::HolmSidak),
                "BONFERRONI_DUNN" | "BONFERRONI" => Some(MultiplicityMethod::Bonferroni),
                "BONFERRONI_SIDAK" | "SIDAK" => Some(MultiplicityMethod::Sidak),
                "DUNN" if !is_two_way => Some(MultiplicityMethod::DunnRankSum),
                "DUNNET_T3" | "DUNNETT_T3" => Some(MultiplicityMethod::DunnettT3),
                "TAMHANE_T2" => Some(MultiplicityMethod::TamhaneT2),
                "FISHER_LSD" | "UNCORRECTED_FISHER_LSD" => Some(MultiplicityMethod::FisherLsd),
                "BENJAMINI_HOCHBERG" => Some(MultiplicityMethod::BenjaminiHochbergFdr),
                "BENJAMINI_YEKUTIELI" => Some(MultiplicityMethod::BenjaminiYekutieliFdr),
                "TWO_STAGE_BKY" | "BENJAMINI_KRIEGER_YEKUTIELI" => Some(MultiplicityMethod::TwoStageBkyFdr),
                _ => None,
            };
            let Some(method) = mapped else {
                blocking.push(format!("unmapped pairwise comparison family `{family}` with `{test}`"));
                return parsed;
            };
            if let Some(sel) = parse_selected_pairs_target(pairwise, design_obj, is_two_way, blocking) {
                parsed.multiplicity.method = method;
                parsed.multiplicity.selected_pairs = Some(sel.pairs);
                parsed.control_factor = sel.control_factor;
                parsed.comparison_family_mode = sel.family_mode;
            }
        }
        "ALL_VS_ALL" => {
            parsed.multiplicity.method = map_all_vs_all_method(test, is_two_way, blocking);
            if is_two_way {
                apply_two_way_all_vs_all_design(pairwise, &mut parsed, blocking);
            }
        }
        other => {
            blocking.push(format!("unmapped pairwise comparison family `{other}` with `{test}`"));
        }
    }
    parsed
}

/// Check that control-versus-all and selected-pairs column indices (sheet data-set indices on
/// one-way ANOVA and column-factor two-way ANOVA) lie within the analysed data sets. An empty
/// selection analyses every data set.
pub fn check_control_in_selection(kind: &AnalysisKind, selected: &[usize]) -> Result<(), String> {
    if selected.is_empty() {
        return Ok(());
    }
    let mult = match kind {
        AnalysisKind::OneWayAnova(spec) => Some(&spec.multiplicity),
        AnalysisKind::FactorialAnova(spec) if spec.control_factor == Some(1) => Some(&spec.multiplicity),
        _ => None,
    };
    let Some(mult) = mult else {
        return Ok(());
    };
    if let Some(control_column) = mult.effective_control_column()
        && !selected.contains(&control_column)
    {
        return Err(String::from("control group is not among the analysed data sets"));
    }
    if let Some(pairs) = mult.selected_pairs.as_deref()
        && pairs.iter().any(|(a, b)| !selected.contains(a) || !selected.contains(b))
    {
        return Err(String::from("selected comparison pair references a data set outside the analysed selection"));
    }
    Ok(())
}

fn translate_one_way_anova(content: Option<&JsonMap>, blocking: &mut Vec<String>) -> (AnalysisKind, Option<ConfidenceLevel>) {
    let rm = get_obj(content, "repeatedMeasures");
    let assume_sphericity = get_bool(rm, "assumeSphericity").unwrap_or(false);
    let design = get_str(content, "experimentalDesign").unwrap_or("ORDINARY_ANOVA");
    let method = match design {
        "ORDINARY_ANOVA" => OneWayMethod::OrdinaryAnova,
        "BROWN_FORSYTHE_ANOVA" | "BROWN_FORSYTHE_AND_WELCH" | "BROWN_FORSYTHE_WELCH" | "WELCH_ANOVA" => OneWayMethod::BrownForsytheAndWelch,
        "REPEATED_MEASURES_ANOVA" => OneWayMethod::RepeatedMeasures { geisser_greenhouse: !assume_sphericity },
        "KRUSKAL_WALLIS" | "KRUSKAL_WALLIS_TEST" => OneWayMethod::KruskalWallis,
        "FRIEDMAN_TEST" | "FRIEDMAN" => OneWayMethod::Friedman,
        other => {
            blocking.push(format!("unmapped experimentalDesign `{other}`"));
            OneWayMethod::OrdinaryAnova
        }
    };
    let parsed = parse_multiplicity(get_obj(content, "postTests"), false, blocking);
    (
        AnalysisKind::OneWayAnova(OneWayAnovaSpec {
            method,
            compute_effect_sizes: true,
            multiplicity: parsed.multiplicity,
            ..OneWayAnovaSpec::default()
        }),
        parsed.confidence_level,
    )
}

fn translate_two_way_anova(content: Option<&JsonMap>, blocking: &mut Vec<String>) -> (AnalysisKind, Option<ConfidenceLevel>) {
    let design = get_str(content, "experimentalDesign").unwrap_or("ORDINARY_ANOVA");
    let repeated_measures = match design {
        "ORDINARY_ANOVA" => RepeatedMeasuresDesign::None,
        "REPEATED_MEASURES_BY_ROWS" => RepeatedMeasuresDesign::RowFactorMatched,
        "REPEATED_MEASURES_BY_COLS" => RepeatedMeasuresDesign::ColumnFactorMatched,
        "REPEATED_MEASURES_BY_BOTH" | "REPEATED_MEASURES_BY_BOTH_FACTORS" => RepeatedMeasuresDesign::BothFactorsMatched,
        other => {
            blocking.push(format!("unmapped experimentalDesign `{other}`"));
            RepeatedMeasuresDesign::None
        }
    };
    let rm = get_obj(content, "repeatedMeasures");
    let is_rm = repeated_measures != RepeatedMeasuresDesign::None;
    let (mixed_effects_reml, fit_reml_on_missing) = if is_rm {
        match get_str(rm, "method") {
            None | Some("OPTIONAL") => (false, true),
            Some(m) if m.eq_ignore_ascii_case("GLM") => (false, false),
            Some(m) if m.eq_ignore_ascii_case("MIXED_EFFECTS") || m.eq_ignore_ascii_case("REML") => (true, true),
            Some(other) => {
                blocking.push(format!("unmapped repeatedMeasures method `{other}`"));
                (false, true)
            }
        }
    } else {
        (false, true)
    };
    let assume_sphericity = get_bool(rm, "assumeSphericity").unwrap_or(false);
    let sphericity_correction = if is_rm && !assume_sphericity { RmSphericityCorrection::GreenhouseGeisser } else { RmSphericityCorrection::None };
    let reml_zero_variance_policy = if is_rm && get_bool(rm, "removeNonPositiveRandomEffects") == Some(false) {
        RemlZeroVariancePolicy::Unbounded
    } else {
        RemlZeroVariancePolicy::BoundAtZero
    };
    let include_interaction = get_bool(get_obj(content, "options"), "includeInteractionTerm").unwrap_or(true);
    let max_interaction_order = if include_interaction { 2 } else { 1 };
    let parsed = parse_multiplicity(get_obj(content, "postTests"), true, blocking);
    (
        AnalysisKind::FactorialAnova(FactorialAnovaSpec {
            max_interaction_order,
            repeated_measures,
            mixed_effects_reml,
            fit_reml_on_missing,
            sphericity_correction,
            reml_zero_variance_policy,
            compute_effect_sizes: true,
            multiplicity: parsed.multiplicity,
            control_factor: parsed.control_factor,
            comparison_family_mode: parsed.comparison_family_mode,
            ..FactorialAnovaSpec::default()
        }),
        parsed.confidence_level,
    )
}

/// Collapse ASCII whitespace runs, trim, and lowercase an external equation title.
pub(super) fn normalize_equation_name(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for part in raw.split_whitespace() {
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(&part.to_ascii_lowercase());
    }
    out
}

/// Canonical CurveBook equation target plus exact algebraic parameter-mapping metadata.
#[derive(Debug, Clone, Copy)]
pub(super) struct MappedNonlinearEquation {
    pub(super) equation_id: &'static str,
    param_names: &'static [&'static str],
    param_renames: &'static [(&'static str, &'static str)],
    negated_params: &'static [&'static str],
    strictly_positive_params: &'static [&'static str],
}

impl MappedNonlinearEquation {
    const fn direct(equation_id: &'static str, param_names: &'static [&'static str]) -> Self {
        Self { equation_id, param_names, param_renames: &[], negated_params: &[], strictly_positive_params: &[] }
    }

    const fn with_positive(
        equation_id: &'static str,
        param_names: &'static [&'static str],
        strictly_positive_params: &'static [&'static str],
    ) -> Self {
        Self { equation_id, param_names, param_renames: &[], negated_params: &[], strictly_positive_params }
    }

    fn resolve_param_name(&self, external: &str) -> Option<&'static str> {
        let lower = external.trim().to_ascii_lowercase();
        for &(ext_lower, canon) in self.param_renames {
            if lower == ext_lower {
                return Some(canon);
            }
        }
        self.param_names.iter().copied().find(|p| p.eq_ignore_ascii_case(external.trim()))
    }

    pub(super) fn is_negated(&self, canon: &str) -> bool {
        self.negated_params.iter().any(|p| p.eq_ignore_ascii_case(canon))
    }

    fn is_strictly_positive(&self, canon: &str) -> bool {
        self.strictly_positive_params.iter().any(|p| p.eq_ignore_ascii_case(canon))
    }
}

/// Map documented built-in external equation names to canonical CurveBook `ParametricModel` IDs
/// only where functional forms and parameter domains are mathematically proven identical (up to
/// explicitly recorded parameter renames or exact sign bijection on `HillSlope`).
pub(super) fn map_nonlinear_equation(name: &str, definition: Option<&str>) -> Option<MappedNonlinearEquation> {
    let norm = normalize_equation_name(name);
    match norm.as_str() {
        "log(agonist) vs. response -- variable slope (four parameters)" | "log_agonist_vs_response_4pl" => {
            Some(MappedNonlinearEquation::direct("log_agonist_vs_response_4pl", &["Bottom", "Top", "LogEC50", "HillSlope"]))
        }
        "log(inhibitor) vs. response -- variable slope (four parameters)" => {
            // External built-in form is `Y = Bottom + (Top - Bottom) / (1 + 10^((LogIC50 - X) * HillSlope))`,
            // whose `HillSlope` is the exact negation of CurveBook's `(X - LogIC50) * HillSlope`
            // unless `definition` explicitly writes `(x-logic50)`.
            let compact_def: String = definition.unwrap_or("").chars().filter(|c| !c.is_whitespace()).map(|c| c.to_ascii_lowercase()).collect();
            let negated: &'static [&'static str] = if compact_def.contains("(x-logic50)") { &[] } else { &["HillSlope"] };
            Some(MappedNonlinearEquation {
                equation_id: "log_inhibitor_vs_response_4pl",
                param_names: &["Bottom", "Top", "LogIC50", "HillSlope"],
                param_renames: &[],
                negated_params: negated,
                strictly_positive_params: &[],
            })
        }
        "log_inhibitor_vs_response_4pl" => {
            Some(MappedNonlinearEquation::direct("log_inhibitor_vs_response_4pl", &["Bottom", "Top", "LogIC50", "HillSlope"]))
        }
        "log(agonist) vs. response (three parameters)" | "log_agonist_vs_response_3pl" => {
            Some(MappedNonlinearEquation::direct("log_agonist_vs_response_3pl", &["Bottom", "Top", "LogEC50"]))
        }
        "log(inhibitor) vs. response (three parameters)" | "log_inhibitor_vs_response_3pl" => {
            Some(MappedNonlinearEquation::direct("log_inhibitor_vs_response_3pl", &["Bottom", "Top", "LogIC50"]))
        }
        "log(agonist) vs. response -- find ecanything" | "log_agonist_vs_response_ecf" => {
            Some(MappedNonlinearEquation::direct("log_agonist_vs_response_ecf", &["Bottom", "Top", "LogECF", "HillSlope", "F"]))
        }
        "[agonist] vs. response (three parameters)" | "agonist_vs_response_3pl" => {
            Some(MappedNonlinearEquation::with_positive("agonist_vs_response_3pl", &["Bottom", "Top", "EC50"], &["EC50"]))
        }
        "[agonist] vs. response -- variable slope (four parameters)" | "agonist_vs_response_4pl" => {
            Some(MappedNonlinearEquation::with_positive("agonist_vs_response_4pl", &["Bottom", "Top", "EC50", "HillSlope"], &["EC50"]))
        }
        "[agonist] vs. normalized response -- variable slope" | "agonist_vs_response_normalized_var" => {
            Some(MappedNonlinearEquation::with_positive("agonist_vs_response_normalized_var", &["EC50", "HillSlope"], &["EC50"]))
        }
        "[inhibitor] vs. normalized response -- variable slope" | "inhibitor_vs_response_normalized_var" => {
            // CurveBook's `inhibitor_vs_response_normalized_var` uses `100 / (1 + (IC50 / X)^HillSlope)`
            // with unbounded signed `HillSlope` (negative for descending inhibition), matching identically.
            Some(MappedNonlinearEquation::with_positive("inhibitor_vs_response_normalized_var", &["IC50", "HillSlope"], &["IC50"]))
        }
        "one phase decay" | "one-phase decay" | "one_phase_decay" => {
            Some(MappedNonlinearEquation::direct("one_phase_decay", &["Y0", "Plateau", "K"]))
        }
        "one phase association" | "one-phase association" | "one_phase_association" => {
            Some(MappedNonlinearEquation::direct("one_phase_association", &["Y0", "Plateau", "K"]))
        }
        "one phase exponential association" | "classic_one_phase_association" => {
            Some(MappedNonlinearEquation::direct("classic_one_phase_association", &["Ymax", "K"]))
        }
        "michaelis-menten" | "michaelis_menten" => Some(MappedNonlinearEquation::with_positive("michaelis_menten", &["Vmax", "Km"], &["Km"])),
        "one site -- specific binding" | "hyperbola (x is concentration)" | "one_site_specific_binding" => {
            Some(MappedNonlinearEquation::with_positive("one_site_specific_binding", &["Bmax", "Kd"], &["Kd"]))
        }
        "one site -- total" | "one_site_total_and_ns" => {
            Some(MappedNonlinearEquation::with_positive("one_site_total_and_ns", &["Bmax", "Kd", "NS", "Background"], &["Kd"]))
        }
        "dissociation - one phase exponential decay" | "dissociation_one_phase" => Some(MappedNonlinearEquation {
            equation_id: "dissociation_one_phase",
            param_names: &["Y0", "NS", "Koff"],
            param_renames: &[("k", "Koff")],
            negated_params: &[],
            strictly_positive_params: &[],
        }),
        "straight line" | "line" | "linear" | "straight_line" => Some(MappedNonlinearEquation::direct("straight_line", &["Slope", "YIntercept"])),
        "semilog line -- x is log, y is linear" | "semi_log_line" => Some(MappedNonlinearEquation::direct("semi_log_line", &["Slope", "YIntercept"])),
        "semilog line -- x is linear, y is log" | "semilog_x_lin_y_log" => {
            Some(MappedNonlinearEquation::direct("semilog_x_lin_y_log", &["Slope", "YIntercept"]))
        }
        "second order polynomial (quadratic)" | "polynomial_2" => Some(MappedNonlinearEquation::direct("polynomial_2", &["B0", "B1", "B2"])),
        "gaussian" => Some(MappedNonlinearEquation::with_positive("gaussian", &["Amplitude", "Mean", "SD"], &["SD"])),
        "lorentzian (cauchy)" | "lorentzian" => {
            Some(MappedNonlinearEquation::with_positive("lorentzian", &["Amplitude", "Center", "Width"], &["Width"]))
        }
        "linear quadratic survival (y is percentage)" | "linear_quadratic_percent_surviving" => Some(MappedNonlinearEquation {
            equation_id: "linear_quadratic_percent_surviving",
            param_names: &["Alpha", "Beta"],
            param_renames: &[("a", "Alpha"), ("b", "Beta")],
            negated_params: &[],
            strictly_positive_params: &[],
        }),
        _ => None,
    }
}

fn apply_nonlinear_lower_bound(rule: &mut ParameterRule, value: f64, negated: bool, strict_pos: bool) {
    if negated {
        let bound = -value;
        rule.upper_bound = Some(rule.upper_bound.map_or(bound, |u| u.min(bound)));
    } else if !(strict_pos && value == 0.0) {
        rule.lower_bound = Some(rule.lower_bound.map_or(value, |l| l.max(value)));
    }
}

fn apply_nonlinear_upper_bound(rule: &mut ParameterRule, value: f64, negated: bool) {
    if negated {
        let bound = -value;
        rule.lower_bound = Some(rule.lower_bound.map_or(bound, |l| l.max(bound)));
    } else {
        rule.upper_bound = Some(rule.upper_bound.map_or(value, |u| u.min(value)));
    }
}

fn translate_nonlinear_constraint_entry(
    raw_name: &str,
    entry: &serde_json::Value,
    mapped: &MappedNonlinearEquation,
    rules: &mut BTreeMap<&'static str, ParameterRule>,
    blocking: &mut Vec<String>,
) {
    let Some(obj) = entry.as_object() else {
        blocking.push(format!("unsupported non-object constraint for `{raw_name}`"));
        return;
    };
    let ctype = get_str(Some(obj), "type").unwrap_or("");
    if ctype.is_empty() || ctype.eq_ignore_ascii_case("NO_CONSTRAINT") || ctype.eq_ignore_ascii_case("NONE") {
        return;
    }
    let Some(canon) = mapped.resolve_param_name(raw_name) else {
        blocking.push(format!("constraint references unknown parameter `{raw_name}`"));
        return;
    };
    let negated = mapped.is_negated(canon);
    let strict_pos = mapped.is_strictly_positive(canon);
    let rule = rules.entry(canon).or_insert_with(|| ParameterRule {
        name: canon.to_owned(),
        scope: ParameterScope::Local,
        initial_override: None,
        lower_bound: None,
        upper_bound: None,
    });
    match ctype {
        "CONST" => match get_f64(Some(obj), "value") {
            Some(v) => rule.scope = ParameterScope::Constant(if negated { -v } else { v }),
            None => blocking.push(format!("non-numeric CONST constraint value for `{raw_name}`")),
        },
        "GREATER" => match get_f64(Some(obj), "value") {
            Some(v) => apply_nonlinear_lower_bound(rule, v, negated, strict_pos),
            None => blocking.push(format!("non-numeric GREATER constraint value for `{raw_name}`")),
        },
        "LESS" => match get_f64(Some(obj), "value") {
            Some(v) => apply_nonlinear_upper_bound(rule, v, negated),
            None => blocking.push(format!("non-numeric LESS constraint value for `{raw_name}`")),
        },
        "BETWEEN" => {
            let lo = get_f64(Some(obj), "min").or_else(|| get_f64(Some(obj), "lower"));
            let hi = get_f64(Some(obj), "max").or_else(|| get_f64(Some(obj), "upper"));
            match (lo, hi) {
                (Some(l), Some(u)) if l <= u => {
                    apply_nonlinear_lower_bound(rule, l, negated, strict_pos);
                    apply_nonlinear_upper_bound(rule, u, negated);
                }
                _ => blocking.push(format!("invalid BETWEEN constraint bounds for `{raw_name}`")),
            }
        }
        "SHARE" => rule.scope = ParameterScope::SharedGlobal,
        "SH_GREATER" => match get_f64(Some(obj), "value") {
            Some(v) => {
                rule.scope = ParameterScope::SharedGlobal;
                apply_nonlinear_lower_bound(rule, v, negated, strict_pos);
            }
            None => blocking.push(format!("non-numeric SH_GREATER constraint value for `{raw_name}`")),
        },
        "SH_LESS" => match get_f64(Some(obj), "value") {
            Some(v) => {
                rule.scope = ParameterScope::SharedGlobal;
                apply_nonlinear_upper_bound(rule, v, negated);
            }
            None => blocking.push(format!("non-numeric SH_LESS constraint value for `{raw_name}`")),
        },
        "CONST_DS_TITLE" => rule.scope = ParameterScope::ColumnTitleConstant,
        other => blocking.push(format!("unsupported parameter constraint `{other}`")),
    }
}

fn translate_nonlinear_initial_values(
    model_obj: Option<&JsonMap>,
    mapped: &MappedNonlinearEquation,
    rules: &mut BTreeMap<&'static str, ParameterRule>,
    blocking: &mut Vec<String>,
) {
    let Some(inits) = get_obj(model_obj, "initialValues") else {
        return;
    };
    for (raw_name, val) in inits {
        let Some(entries) = val.as_array() else {
            continue;
        };
        let mut custom_vals: Vec<f64> = Vec::new();
        let mut has_invalid = false;
        for entry in entries {
            let Some(eobj) = entry.as_object() else {
                continue;
            };
            if get_bool(Some(eobj), "isAuto").unwrap_or(true) {
                continue;
            }
            match get_f64(Some(eobj), "value") {
                Some(v) => custom_vals.push(v),
                None => has_invalid = true,
            }
        }
        if has_invalid {
            blocking.push(format!("non-numeric manual initial value for `{raw_name}`"));
            continue;
        }
        let Some(&first) = custom_vals.first() else {
            continue;
        };
        let all_same = custom_vals.iter().all(|&v| (v - first).abs() <= 1e-12 * first.abs().max(1.0));
        if !all_same {
            blocking.push(format!("per-dataset manual initial values for `{raw_name}` are not supported"));
            continue;
        }
        let Some(canon) = mapped.resolve_param_name(raw_name) else {
            blocking.push(format!("initial value references unknown parameter `{raw_name}`"));
            continue;
        };
        let v = if mapped.is_negated(canon) { -first } else { first };
        let rule = rules.entry(canon).or_insert_with(|| ParameterRule {
            name: canon.to_owned(),
            scope: ParameterScope::Local,
            initial_override: None,
            lower_bound: None,
            upper_bound: None,
        });
        rule.initial_override = Some(v);
    }
}

fn translate_nonlinear_parameter_rules(
    model_obj: Option<&JsonMap>,
    mapped: &MappedNonlinearEquation,
    blocking: &mut Vec<String>,
) -> Vec<ParameterRule> {
    let mut rules: BTreeMap<&'static str, ParameterRule> = BTreeMap::new();
    if let Some(cons) = get_obj(model_obj, "constraints") {
        for (raw_name, entry) in cons {
            translate_nonlinear_constraint_entry(raw_name, entry, mapped, &mut rules, blocking);
        }
    }
    translate_nonlinear_initial_values(model_obj, mapped, &mut rules, blocking);
    for rule in rules.values() {
        if let (Some(l), Some(u)) = (rule.lower_bound, rule.upper_bound)
            && l > u
        {
            blocking.push(format!("infeasible parameter bounds for `{}`", rule.name));
        }
    }
    rules.into_values().collect()
}

fn parse_range_endpoint(range_obj: &JsonMap, key: &str, blocking: &mut Vec<String>) -> Option<f64> {
    let ep = range_obj.get(key)?.as_object()?;
    if !get_bool(Some(ep), "enabled").unwrap_or(false) {
        return None;
    }
    match get_f64(Some(ep), "value") {
        Some(v) => Some(v),
        None => {
            blocking.push(format!("non-numeric range endpoint `{key}`"));
            None
        }
    }
}

fn translate_nonlinear_range(data: Option<&JsonMap>, spec: &mut NonlinearFitSpec, blocking: &mut Vec<String>) {
    let Some(rng) = get_obj(data, "range") else {
        return;
    };
    for (k, v) in rng {
        if !matches!(k.as_str(), "minX" | "maxX" | "minY" | "maxY") && v.as_object().and_then(|o| get_bool(Some(o), "enabled")).unwrap_or(false) {
            blocking.push(format!("unsupported data.range key `{k}`"));
        }
    }
    let min_x = parse_range_endpoint(rng, "minX", blocking);
    let max_x = parse_range_endpoint(rng, "maxX", blocking);
    if let (Some(lo), Some(hi)) = (min_x, max_x)
        && lo > hi
    {
        blocking.push(String::from("invalid data.range: minX > maxX"));
    } else if min_x.is_some() || max_x.is_some() {
        spec.x_range_filter = Some((min_x, max_x));
    }

    let min_y = parse_range_endpoint(rng, "minY", blocking);
    let max_y = parse_range_endpoint(rng, "maxY", blocking);
    if let (Some(lo), Some(hi)) = (min_y, max_y)
        && lo > hi
    {
        blocking.push(String::from("invalid data.range: minY > maxY"));
    } else if min_y.is_some() || max_y.is_some() {
        spec.y_range_filter = Some((min_y, max_y));
    }
}

fn translate_nonlinear_weighting(method: Option<&JsonMap>, spec: &mut NonlinearFitSpec, blocking: &mut Vec<String>) {
    let Some(w_obj) = get_obj(method, "weighting") else {
        return;
    };
    let Some(w_type) = get_str(Some(w_obj), "type") else {
        return;
    };
    match w_type {
        "NO_WEIGHTING" => {
            spec.weighting = WeightingScheme::None;
            spec.weighting_source = WeightingSource::ObservedY;
        }
        "1/Y^2" | "RELATIVE" | "ONE_OVER_Y2" => {
            // Response-power weighting uses predicted curve heights `1 / Y_hat^2` via IRLS
            // (Carroll & Ruppert 1988; Motulsky & Christopoulos 2004).
            spec.weighting = WeightingScheme::RelativeSquare;
            spec.weighting_source = WeightingSource::PredictedY;
        }
        "1/Y" | "POISSON" | "ONE_OVER_Y" => {
            spec.weighting = WeightingScheme::Relative;
            spec.weighting_source = WeightingSource::PredictedY;
        }
        "1/Y^K" | "GENERAL" => match get_f64(Some(w_obj), "k") {
            Some(k) => {
                spec.weighting = WeightingScheme::GeneralPowerY(k);
                spec.weighting_source = WeightingSource::PredictedY;
            }
            None => blocking.push(String::from("missing or non-numeric exponent `k` for general power weighting")),
        },
        "1/X" | "ONE_OVER_X" => {
            spec.weighting = WeightingScheme::InverseX;
            spec.weighting_source = WeightingSource::ObservedY;
        }
        "1/X^2" | "ONE_OVER_X2" => {
            spec.weighting = WeightingScheme::InverseX2;
            spec.weighting_source = WeightingSource::ObservedY;
        }
        "1/SD^2" | "OBSERVED_SD" => {
            spec.weighting = WeightingScheme::ObservedSd;
            spec.weighting_source = WeightingSource::ObservedY;
        }
        other => {
            blocking.push(format!("unmapped weighting `{other}`"));
            spec.weighting = WeightingScheme::None;
        }
    }
}

fn translate_nonlinear_outliers(method: Option<&JsonMap>, spec: &mut NonlinearFitSpec, blocking: &mut Vec<String>) {
    let Some(out_obj) = get_obj(method, "outliers") else {
        return;
    };
    let Some(out_m) = get_str(Some(out_obj), "method") else {
        return;
    };
    let parse_q = |blocking: &mut Vec<String>| -> f64 {
        match out_obj.get("q") {
            None => 1.0,
            Some(v) => match v.as_f64().filter(|&q| q.is_finite() && q > 0.0 && q <= 50.0) {
                Some(q) => q,
                None => {
                    blocking.push(String::from("invalid ROUT outlier threshold `q`"));
                    1.0
                }
            },
        }
    };
    match out_m {
        "DO_NOT_HANDLE" | "NONE" => spec.outlier_handling = OutlierHandling::None,
        "ELIMINATE" | "ROUT_ELIMINATE" => {
            let q = parse_q(blocking);
            if spec.method != FitMethod::LeastSquares {
                blocking.push(String::from("ROUT outlier elimination requires least-squares fittingMethod"));
                return;
            }
            spec.outlier_handling = OutlierHandling::Eliminate;
            spec.method = FitMethod::RoutOutlierElimination { fdr_q_percent: q };
            spec.emit_cleaned_data_tab = get_bool(Some(out_obj), "outputCleanedData").unwrap_or(false);
        }
        "COUNT" | "IDENTIFY_AND_COUNT" | "ROUT_COUNT" => {
            let q = parse_q(blocking);
            if spec.method != FitMethod::LeastSquares {
                blocking.push(String::from("ROUT outlier counting requires least-squares fittingMethod"));
                return;
            }
            spec.outlier_handling = OutlierHandling::IdentifyAndCountOnly;
            spec.method = FitMethod::RoutOutlierElimination { fdr_q_percent: q };
            spec.emit_cleaned_data_tab = get_bool(Some(out_obj), "outputCleanedData").unwrap_or(false);
        }
        other => blocking.push(format!("unmapped outlier method `{other}`")),
    }
}

fn translate_nonlinear_model_comparison(
    content: Option<&JsonMap>,
    mapped: &MappedNonlinearEquation,
    spec: &mut NonlinearFitSpec,
    blocking: &mut Vec<String>,
) {
    let Some(mc) = get_obj(content, "modelComparison") else {
        return;
    };
    let Some(mc_type) = get_str(Some(mc), "type") else {
        return;
    };
    if mc_type == "NO_COMPARISON" {
        return;
    }
    let comp_method = match get_str(Some(mc), "method").unwrap_or("STAT_TEST") {
        "STAT_TEST" | "F_TEST" => ModelComparisonMethod::ExtraSumOfSquaresF,
        "AICC" | "AIC" => ModelComparisonMethod::Aicc,
        other => {
            blocking.push(format!("unmapped modelComparison method `{other}`"));
            return;
        }
    };
    let opts = get_obj(Some(mc), "options");
    let question = match mc_type {
        "CONSTRAINED_PARAMETER" => {
            let raw_param = get_str(opts, "parameterName").unwrap_or("");
            // Exact corpus wire spelling is `hypoteticalValue` (missing `h`).
            let raw_val = get_f64(opts, "hypoteticalValue").or_else(|| get_f64(opts, "hypotheticalValue"));
            match (mapped.resolve_param_name(raw_param), raw_val) {
                (Some(canon), Some(v)) => {
                    let val = if mapped.is_negated(canon) { -v } else { v };
                    ModelComparisonQuestion::ParameterEqualsTheoretical { param: canon.to_owned(), theoretical_value: val }
                }
                _ => {
                    blocking.push(format!("invalid CONSTRAINED_PARAMETER comparison options for `{raw_param}`"));
                    return;
                }
            }
        }
        "SHARED_PARAMETERS" => {
            let Some(arr) = opts.and_then(|o| o.get("sharedParameters")).and_then(serde_json::Value::as_array) else {
                blocking.push(String::from("missing sharedParameters in SHARED_PARAMETERS modelComparison"));
                return;
            };
            let mut shared = Vec::with_capacity(arr.len());
            for item in arr {
                let raw_p = item.as_str().unwrap_or("");
                match mapped.resolve_param_name(raw_p) {
                    Some(canon) => shared.push(canon.to_owned()),
                    None => {
                        blocking.push(format!("unknown shared comparison parameter `{raw_p}`"));
                        return;
                    }
                }
            }
            if shared.is_empty() {
                blocking.push(String::from("empty sharedParameters in SHARED_PARAMETERS modelComparison"));
                return;
            }
            ModelComparisonQuestion::ParameterInvarianceAcrossDatasets { shared_params: shared }
        }
        other => {
            blocking.push(format!("unsupported modelComparison `{other}`"));
            return;
        }
    };
    spec.comparison_method = Some(comp_method);
    spec.comparison_question = Some(question);
    spec.prefer_well_defined_fit = get_bool(Some(mc), "preferUnambiguousFit").unwrap_or(false);
}

fn translate_nonlinear(content: Option<&JsonMap>, blocking: &mut Vec<String>) -> AnalysisKind {
    let model_obj = get_obj(content, "model");
    let eq_obj = get_obj(model_obj, "equation");
    let raw_eq_name = get_str(eq_obj, "name").unwrap_or("");
    let raw_eq_def = get_str(eq_obj, "definition");
    let mapped = map_nonlinear_equation(raw_eq_name, raw_eq_def);
    let eq_id = match mapped {
        Some(m) => m.equation_id,
        None => {
            blocking.push(format!("unmapped nonlinear equation `{raw_eq_name}`"));
            "log_agonist_vs_response_4pl"
        }
    };

    let mut spec = NonlinearFitSpec::new(eq_id);
    if let Some(m) = mapped {
        spec.parameter_rules = translate_nonlinear_parameter_rules(model_obj, &m, blocking);
        translate_nonlinear_model_comparison(content, &m, &mut spec, blocking);
    }

    let data = get_obj(content, "data");
    if let Some(rep_mode) = get_str(data, "handleReplicatesAs") {
        spec.replicate_fit_mode = match rep_mode {
            "AVERAGE" => ReplicateFitMode::RowMeansOnly,
            "INDIVIDUAL" => ReplicateFitMode::IndividualReplicates,
            other => {
                blocking.push(format!("unmapped handleReplicatesAs `{other}`"));
                ReplicateFitMode::IndividualReplicates
            }
        };
    }
    translate_nonlinear_range(data, &mut spec, blocking);

    let method = get_obj(content, "method");
    if let Some(fit_m) = get_str(method, "fittingMethod") {
        spec.method = match fit_m {
            "LS" | "LEAST_SQUARES" => FitMethod::LeastSquares,
            "POISSON" => FitMethod::PoissonDeviance,
            "ROBUST" => FitMethod::RobustCauchy,
            other => {
                blocking.push(format!("unmapped fittingMethod `{other}`"));
                FitMethod::LeastSquares
            }
        };
    }
    translate_nonlinear_weighting(method, &mut spec, blocking);
    translate_nonlinear_outliers(method, &mut spec, blocking);
    if let Some(conv) = get_obj(method, "convergence") {
        if let Some(max_iters) = conv.get("maxIterations").and_then(serde_json::Value::as_u64)
            && let Ok(n) = usize::try_from(max_iters)
            && n > 0
        {
            spec.max_iters = n.clamp_or_lo(1, NonlinearFitSpec::HARD_MAX_ITERS);
        }
        if let Some(criteria) = get_str(Some(conv), "criteriaType") {
            let switch_to_strict = get_bool(Some(conv), "switchToStrictCriteria").unwrap_or(false);
            spec.convergence_strictness = match criteria {
                "QUICK" => ConvergenceStrictness::Quick,
                "MEDIUM" if switch_to_strict => ConvergenceStrictness::Strict,
                "MEDIUM" => ConvergenceStrictness::Medium,
                "STRICT" => ConvergenceStrictness::Strict,
                other => {
                    blocking.push(format!("unmapped convergence criteriaType `{other}`"));
                    ConvergenceStrictness::Default
                }
            };
        }
    }

    let conf = get_obj(content, "confidence");
    if let Some(ci_m) = get_str(conf, "ciMethod") {
        match ci_m {
            "PROFILE_LIKELIHOOD" | "ASYMMETRICAL" => spec.profile_likelihood_ci = true,
            "WALD" | "SYMMETRICAL" => spec.profile_likelihood_ci = false,
            other => blocking.push(format!("unmapped ciMethod `{other}`")),
        }
    }
    if let Some(calc_se) = get_bool(conf, "calcSE") {
        spec.show_standard_errors = Some(calc_se);
    }
    if let Some(ambig_m) = get_str(conf, "ambiguityTestMethod") {
        spec.identifiability_mode = match ambig_m {
            "CONDITION_NUMBER" => Some(IdentifiabilityMode::IdentifyUnstableParameters),
            "PAR_DEPENDENCY" => Some(IdentifiabilityMode::IdentifyAmbiguousFits),
            "NONE" => Some(IdentifiabilityMode::ReportAll),
            other => {
                blocking.push(format!("unmapped ambiguityTestMethod `{other}`"));
                None
            }
        };
    }
    if get_bool(get_obj(content, "interpolation"), "enabled") == Some(true) {
        spec.interpolate_unknowns = true;
    }
    AnalysisKind::NonlinearRegression(Box::new(spec))
}

/// Map `data.handleReplicatesAs` onto CurveBook replicate aggregation. Corpus spellings are
/// `AVERAGE` (row means) and `COLUMN` (all replicate values pooled per data set). `SUB_COLUMN`
/// (one summary per subcolumn) blocks live translation until its per-subcolumn result scope is
/// verified, and any other value blocks rather than silently defaulting to row means.
fn parse_subcolumn_agg(content: Option<&JsonMap>, blocking: &mut Vec<String>) -> SubcolumnAggregation {
    match get_str(get_obj(content, "data"), "handleReplicatesAs") {
        None | Some("AVERAGE") => SubcolumnAggregation::RowMeans,
        Some("COLUMN") => SubcolumnAggregation::PooledGrandSample,
        Some("SUB_COLUMN") => {
            blocking.push(String::from("per-subcolumn replicate handling `SUB_COLUMN` is not yet corpus-verified"));
            SubcolumnAggregation::PerSubcolumn
        }
        Some(other) => {
            blocking.push(format!("unmapped handleReplicatesAs `{other}`"));
            SubcolumnAggregation::RowMeans
        }
    }
}

fn translate_normality_tests(content: Option<&JsonMap>, blocking: &mut Vec<String>) -> AnalysisKind {
    let calc = get_obj(content, "calc");
    let tests = get_obj(calc, "tests");
    // Exact corpus wire spelling is `shaproWilks` (missing `i`).
    let any_test = get_bool(tests, "shaproWilks").unwrap_or(false)
        || get_bool(tests, "shapiroWilk").unwrap_or(false)
        || get_bool(tests, "dAgostinoPearson").unwrap_or(false)
        || get_bool(tests, "andersonDarling").unwrap_or(false)
        || get_bool(tests, "kolmogorovSmirnov").unwrap_or(false);
    if tests.is_some() && !any_test {
        blocking.push(String::from("no recognized normality test enabled in calc.tests"));
    }
    AnalysisKind::DescriptiveStats(DescriptiveSpec {
        aggregation: parse_subcolumn_agg(content, blocking),
        custom_upper_percentile: None,
        run_normality_battery: true,
        hypothetical_value: None,
        normality_only: false,
        emit_qq_tabs: false,
        ..DescriptiveSpec::default()
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TransformAxis {
    X,
    Y,
}

fn parse_transform_k(obj: &JsonMap, axis: TransformAxis, fn_label: &str, allow_zero: bool, blocking: &mut Vec<String>) -> Option<f64> {
    if axis == TransformAxis::Y {
        if get_bool(Some(obj), "kSameForAll") == Some(false) {
            blocking.push(String::from("per-column transform constant `kSameForAll: false` is unsupported"));
            return None;
        }
        if obj.get("kList").and_then(serde_json::Value::as_array).is_some_and(|list| !list.is_empty()) {
            blocking.push(String::from("per-column transform constant `kList` is unsupported"));
            return None;
        }
    }
    let Some(k) = get_f64(Some(obj), "k") else {
        blocking.push(format!("missing or non-finite transform constant `k` for `{fn_label}`"));
        return None;
    };
    if !allow_zero && (k == 0.0 || !(1.0 / k).is_finite()) {
        blocking.push(format!("zero or non-invertible transform divisor `k` for `{fn_label}`"));
        return None;
    }
    Some(k)
}

fn normalize_transform_expr(raw: &str, axis: TransformAxis) -> String {
    let compact: String = raw.chars().filter(|c| !c.is_ascii_whitespace()).map(|c| c.to_ascii_uppercase()).collect();
    let assign_prefix = match axis {
        TransformAxis::X => "X=",
        TransformAxis::Y => "Y=",
    };
    compact.strip_prefix(assign_prefix).unwrap_or(&compact).to_owned()
}

fn parse_transform_fn(axis_obj: Option<&JsonMap>, axis: TransformAxis, blocking: &mut Vec<String>) -> Option<MathTransformPreset> {
    let obj = axis_obj?;
    if !get_bool(Some(obj), "enabled").unwrap_or(false) {
        return None;
    }
    let raw_fn = get_str(Some(obj), "function").unwrap_or("").trim();
    let norm = normalize_transform_expr(raw_fn, axis);

    let canonical = match (axis, norm.as_str()) {
        (_, "LOG10" | "LOG") | (TransformAxis::X, "LOG10(X)") | (TransformAxis::Y, "LOG10(Y)") => "LOG10",
        (_, "LN") | (TransformAxis::X, "LN(X)") | (TransformAxis::Y, "LN(Y)") => "LN",
        (_, "LOG2") | (TransformAxis::X, "LOG2(X)") | (TransformAxis::Y, "LOG2(Y)") => "LOG2",
        (_, "EXP10" | "TEN_TO_X" | "ANTILOG10") | (TransformAxis::X, "10^X" | "10^(X)") | (TransformAxis::Y, "10^Y" | "10^(Y)") => "EXP10",
        (_, "EXP" | "E_TO_X") | (TransformAxis::X, "EXP(X)" | "E^X" | "E^(X)") | (TransformAxis::Y, "EXP(Y)" | "E^Y" | "E^(Y)") => "EXP",
        (_, "RECIPROCAL" | "ONE_OVER_X") | (TransformAxis::X, "1/X") | (TransformAxis::Y, "1/Y") => "RECIPROCAL",
        (_, "SQRT") | (TransformAxis::X, "SQRT(X)") | (TransformAxis::Y, "SQRT(Y)") => "SQRT",
        (_, "SQUARE" | "X_SQUARED") | (TransformAxis::X, "X^2" | "X*X") | (TransformAxis::Y, "Y^2" | "Y*Y") => "SQUARE",
        (_, "LOGIT") | (TransformAxis::X, "LOGIT(X)") | (TransformAxis::Y, "LOGIT(Y)") => "LOGIT",
        (_, "PROBIT") | (TransformAxis::X, "PROBIT(X)") | (TransformAxis::Y, "PROBIT(Y)") => "PROBIT",
        (_, "ARCSIN_SQRT") | (TransformAxis::X, "ARCSIN(SQRT(X))" | "ASIN(SQRT(X))") | (TransformAxis::Y, "ARCSIN(SQRT(Y))" | "ASIN(SQRT(Y))") => {
            "ARCSIN_SQRT"
        }
        (_, "MULTIPLY") | (TransformAxis::X, "X*K" | "K*X") | (TransformAxis::Y, "Y*K" | "K*Y") => "MULTIPLY",
        (_, "DIVIDE") | (TransformAxis::X, "X/K") | (TransformAxis::Y, "Y/K") => "DIVIDE",
        (_, "ADD") | (TransformAxis::X, "X+K" | "K+X") | (TransformAxis::Y, "Y+K" | "K+Y") => "ADD",
        (_, "SUBTRACT") | (TransformAxis::X, "X-K") | (TransformAxis::Y, "Y-K") => "SUBTRACT",
        (TransformAxis::X, "K-X") | (TransformAxis::Y, "K-Y") => "K_MINUS_V",
        (TransformAxis::X, "-X") | (TransformAxis::Y, "-Y") => "NEGATE",
        _ => {
            blocking.push(format!("unmapped transform function `{raw_fn}`"));
            return None;
        }
    };

    match canonical {
        "LOG10" => Some(MathTransformPreset::Log10),
        "LN" => Some(MathTransformPreset::Ln),
        "LOG2" => Some(MathTransformPreset::Log2),
        "EXP10" => Some(MathTransformPreset::Exp10),
        "EXP" => Some(MathTransformPreset::Exp),
        "RECIPROCAL" => Some(MathTransformPreset::Reciprocal),
        "SQRT" => Some(MathTransformPreset::Sqrt),
        "SQUARE" => Some(MathTransformPreset::Square),
        "LOGIT" => Some(MathTransformPreset::Logit),
        "PROBIT" => Some(MathTransformPreset::Probit),
        "ARCSIN_SQRT" => Some(MathTransformPreset::ArcsinSqrt),
        "MULTIPLY" => {
            let k = parse_transform_k(obj, axis, raw_fn, true, blocking)?;
            Some(MathTransformPreset::LinearScale { slope: k, intercept: 0.0 })
        }
        "DIVIDE" => {
            let k = parse_transform_k(obj, axis, raw_fn, false, blocking)?;
            Some(MathTransformPreset::LinearScale { slope: 1.0 / k, intercept: 0.0 })
        }
        "ADD" => {
            let k = parse_transform_k(obj, axis, raw_fn, true, blocking)?;
            Some(MathTransformPreset::LinearScale { slope: 1.0, intercept: k })
        }
        "SUBTRACT" => {
            let k = parse_transform_k(obj, axis, raw_fn, true, blocking)?;
            Some(MathTransformPreset::LinearScale { slope: 1.0, intercept: -k })
        }
        "K_MINUS_V" => {
            let k = parse_transform_k(obj, axis, raw_fn, true, blocking)?;
            Some(MathTransformPreset::LinearScale { slope: -1.0, intercept: k })
        }
        "NEGATE" => Some(MathTransformPreset::LinearScale { slope: -1.0, intercept: 0.0 }),
        _ => None,
    }
}

fn translate_math_transform(content: Option<&JsonMap>, blocking: &mut Vec<String>) -> AnalysisKind {
    let calc = get_obj(content, "calc");
    let std_fn = get_obj(calc, "standardFunction");
    if get_str(calc, "transformType").is_some_and(|t| !t.eq_ignore_ascii_case("STANDARD")) {
        blocking.push(String::from("non-standard transformType"));
    }
    if let Some(rep_mode) = get_str(get_obj(content, "data"), "handleReplicatesAs")
        && !rep_mode.eq_ignore_ascii_case("INDIVIDUAL")
    {
        blocking.push(format!("unmapped transform handleReplicatesAs `{rep_mode}`"));
    }
    if get_bool(std_fn, "interchangeXY") == Some(true) {
        blocking.push(String::from("unsupported transform option `interchangeXY`"));
    }
    let x_transform = parse_transform_fn(get_obj(std_fn, "xTransform"), TransformAxis::X, blocking);
    let y_transform = parse_transform_fn(get_obj(std_fn, "yTransform"), TransformAxis::Y, blocking);
    if x_transform.is_none() && y_transform.is_none() && blocking.is_empty() {
        blocking.push(String::from("no transform enabled on X or Y"));
    }
    let (error_propagation, asymmetric_ci_policy) = match get_str(std_fn, "handleSDAs").map(str::to_ascii_uppercase).as_deref() {
        Some("DELETE") => (ErrorPropagationMode::ReplicateEndpoints, AsymmetricCiTransformPolicy::Omit),
        Some("DELTA_METHOD") => (ErrorPropagationMode::FirstOrderDeltaMethod, AsymmetricCiTransformPolicy::Default),
        Some("ASYMMETRIC" | "UPPER_LOWER" | "ENDPOINTS") => {
            (ErrorPropagationMode::ReplicateEndpoints, AsymmetricCiTransformPolicy::AsymmetricEndpoints)
        }
        None => (ErrorPropagationMode::ReplicateEndpoints, AsymmetricCiTransformPolicy::Default),
        Some(other) => {
            blocking.push(format!("unmapped transform handleSDAs `{other}`"));
            (ErrorPropagationMode::ReplicateEndpoints, AsymmetricCiTransformPolicy::Default)
        }
    };
    AnalysisKind::Transform(TransformAnalysisSpec::Math {
        x_transform,
        y_transform,
        error_propagation,
        pharmacology_preset: None,
        interchange_xy: false,
        zero_x_substitute: None,
        asymmetric_ci_policy,
    })
}

fn parse_normalize_anchor(anchor_obj: Option<&JsonMap>, default_anchor: NormalizeAnchor, blocking: &mut Vec<String>) -> NormalizeAnchor {
    let Some(obj) = anchor_obj else {
        return default_anchor;
    };
    match get_str(Some(obj), "defineAs").unwrap_or("").to_ascii_uppercase().as_str() {
        "" => default_anchor,
        "SMALLEST" | "MIN" => NormalizeAnchor::ColumnMin,
        "LARGEST" | "MAX" => NormalizeAnchor::ColumnMax,
        "FIRST" | "FIRST_ROW" => NormalizeAnchor::FirstRow,
        "LAST" | "LAST_ROW" => NormalizeAnchor::LastRow,
        "SUM" => NormalizeAnchor::ColumnSum,
        "VALUE" | "CUSTOM" => match get_f64(Some(obj), "customValue") {
            Some(v) => NormalizeAnchor::FixedValue(v),
            None => {
                blocking.push(String::from("non-numeric or linked custom normalize anchor"));
                default_anchor
            }
        },
        other => {
            blocking.push(format!("unmapped normalize anchor `{other}`"));
            default_anchor
        }
    }
}

fn translate_normalize(content: Option<&JsonMap>, blocking: &mut Vec<String>) -> AnalysisKind {
    let calc = get_obj(content, "calc");
    let zero_anchor = parse_normalize_anchor(get_obj(calc, "value_0"), NormalizeAnchor::ColumnMin, blocking);
    let hundred_anchor = parse_normalize_anchor(get_obj(calc, "value_100"), NormalizeAnchor::ColumnMax, blocking);
    let output_percent = !matches!(get_str(get_obj(content, "options"), "reportResultsAs"), Some("FRACTIONS") | Some("FRACTION"));
    AnalysisKind::Transform(TransformAnalysisSpec::Normalize { zero_anchor, hundred_anchor, output_percent, per_data_set: true })
}

fn translate_descriptive(content: Option<&JsonMap>, blocking: &mut Vec<String>) -> AnalysisKind {
    let pct = get_f64(get_obj(content, "options"), "percentileLevel").filter(|&p| (50.0..100.0).contains(&p));
    AnalysisKind::DescriptiveStats(DescriptiveSpec {
        aggregation: parse_subcolumn_agg(content, blocking),
        custom_upper_percentile: pct,
        run_normality_battery: false,
        hypothetical_value: None,
        normality_only: false,
        emit_qq_tabs: false,
        ..DescriptiveSpec::default()
    })
}

fn translate_auc(content: Option<&JsonMap>, blocking: &mut Vec<String>) -> AnalysisKind {
    match get_str(get_obj(content, "data"), "handleReplicatesAs") {
        None | Some("AVERAGE") | Some("COLUMN") => {}
        Some("SUB_COLUMN") => {
            blocking.push(String::from("AUC per-subcolumn replicate handling `SUB_COLUMN` is not translated"));
        }
        Some(other) => {
            blocking.push(format!("unmapped AUC handleReplicatesAs `{other}`"));
        }
    }
    let calc = get_obj(content, "calc");
    let baseline_obj = get_obj(calc, "baseline");
    let use_specific = match baseline_obj.and_then(|b| b.get("useSpecificValue")) {
        None => true,
        Some(v) => match v.as_bool() {
            Some(b) => b,
            None => {
                blocking.push(String::from("AUC baseline `useSpecificValue` is not boolean"));
                true
            }
        },
    };
    let baseline = if use_specific {
        let fixed_val = match baseline_obj.and_then(|b| b.get("value")) {
            Some(raw) => match raw.as_f64().filter(|v| v.is_finite()) {
                Some(v) => v,
                None => {
                    blocking.push(String::from("AUC specific baseline `value` is missing or non-numeric"));
                    0.0
                }
            },
            None => {
                if get_bool(baseline_obj, "useSpecificValue") == Some(true) {
                    blocking.push(String::from("AUC specific baseline missing numeric `value`"));
                }
                0.0
            }
        };
        AucBaseline::Fixed { value: fixed_val }
    } else {
        AucBaseline::FirstPoint
    };
    let peak_obj = get_obj(calc, "peak");
    if get_bool(calc, "includeNegativePeaks") == Some(true)
        || get_bool(peak_obj, "includeNegativePeaks") == Some(true)
        || get_bool(peak_obj, "peaksBelowBaseline") == Some(true)
    {
        blocking.push(String::from("AUC negative-peak / below-baseline integration is not translated"));
    }
    let peak_w = get_obj(peak_obj, "width");
    if peak_obj.and_then(|p| get_f64(Some(p), "minimumWidth")).is_some_and(|w| w > 0.0)
        || peak_w.and_then(|w| get_f64(Some(w), "minimumXUnitCount")).is_some_and(|w| w > 0.0)
        || peak_w.and_then(|w| get_f64(Some(w), "minimumDataPointCount")).is_some_and(|c| c > 0.0)
        || peak_obj.and_then(|p| get_f64(Some(p), "minimumXCount")).is_some_and(|c| c > 0.0)
    {
        blocking.push(String::from("AUC peak minimum-width / minimum-X-count filters are not translated"));
    }
    let peak_h = get_obj(peak_obj, "height");
    let min_peak_height = match peak_h.and_then(|p| p.get("minimumYUnitCount")) {
        None => 0.0,
        Some(v) => match v.as_f64().filter(|&h| h.is_finite() && h >= 0.0) {
            Some(h) => h,
            None => {
                blocking.push(String::from("invalid AUC `minimumYUnitCount` peak filter"));
                0.0
            }
        },
    };
    if let Some(raw_amp) = peak_h.and_then(|p| p.get("minimumAmplitudePercentage"))
        && raw_amp.as_f64().is_none_or(|p| !p.is_finite() || p != 0.0)
    {
        blocking
            .push(String::from("AUC `minimumAmplitudePercentage` (peak height %) does not match CurveBook `min_area_fraction` (positive area %)"));
    }
    AnalysisKind::AreaUnderCurve(AreaUnderCurveSpec { baseline, min_peak_height, min_area_fraction: 0.0, ..AreaUnderCurveSpec::default() })
}

fn translate_outliers(content: Option<&JsonMap>, blocking: &mut Vec<String>) -> AnalysisKind {
    match get_str(get_obj(content, "data"), "handleReplicatesAs") {
        None | Some("AVERAGE") | Some("COLUMN") => {}
        Some("SUB_COLUMN") => {
            blocking.push(String::from("per-subcolumn replicate handling `SUB_COLUMN` is not yet corpus-verified"));
        }
        Some(other) => {
            blocking.push(format!("unmapped handleReplicatesAs `{other}`"));
        }
    }
    let calc = get_obj(content, "calc");
    let method = get_str(calc, "method").unwrap_or("ROUT");
    let spec = match method.to_ascii_uppercase().as_str() {
        "ROUT" => {
            let q = match calc.and_then(|c| c.get("q")) {
                None => 1.0,
                Some(raw) => match raw.as_f64().filter(|&v| v.is_finite() && v > 0.0 && v <= 100.0) {
                    Some(v) => v,
                    None => {
                        blocking.push(String::from("invalid ROUT outlier threshold `q`"));
                        1.0
                    }
                },
            };
            OutlierSpec::Rout { fdr_q_percent: q }
        }
        "GRUBBS_SINGLE" | "GRUBBS" => {
            let alpha = match calc.and_then(|c| c.get("alpha")) {
                None => 0.05,
                Some(raw) => match raw.as_f64().filter(|&v| v.is_finite() && v > 0.0 && v < 1.0) {
                    Some(v) => v,
                    None => {
                        blocking.push(String::from("invalid Grubbs outlier threshold `alpha`"));
                        0.05
                    }
                },
            };
            OutlierSpec::Grubbs { alpha, iterative: false }
        }
        "GRUBBS_ITERATIVE" | "ESD" => {
            let alpha = match calc.and_then(|c| c.get("alpha")) {
                None => 0.05,
                Some(raw) => match raw.as_f64().filter(|&v| v.is_finite() && v > 0.0 && v < 1.0) {
                    Some(v) => v,
                    None => {
                        blocking.push(String::from("invalid Grubbs outlier threshold `alpha`"));
                        0.05
                    }
                },
            };
            OutlierSpec::Grubbs { alpha, iterative: true }
        }
        other => {
            blocking.push(format!("unmapped outlier method `{other}`"));
            OutlierSpec::Rout { fdr_q_percent: 1.0 }
        }
    };
    AnalysisKind::OutlierDetection(spec)
}

fn source_sheet_max_y_subcolumns(source_ds: &DataSheet) -> usize {
    match &source_ds.archetype {
        TableArchetype::Xy(t) => t.y_subcolumn_mode.subcolumn_count(),
        TableArchetype::Column(t) => t.subcolumn_mode.subcolumn_count(),
        TableArchetype::Grouped(t) => t.subcolumn_mode.subcolumn_count(),
        TableArchetype::Nested(t) => t.groups.iter().map(|g| g.subcolumn_titles.len()).max().unwrap_or(1),
        TableArchetype::Contingency(_) | TableArchetype::Survival(_) | TableArchetype::PartsOfWhole(_) | TableArchetype::MultipleVariables(_) => 1,
    }
}

/// Validate analysis options whose translation depends on the resolved source [`DataSheet`] layout
/// (for example, replicate aggregation modes on multi-subcolumn tables).
pub fn check_source_sheet_option_compatibility(foreign_class: &str, params_json: &serde_json::Value, source_ds: &DataSheet) -> Result<(), String> {
    if foreign_class.trim().eq_ignore_ascii_case("IDENTIFY_OUTLIERS") {
        let content = params_json.get("content").and_then(serde_json::Value::as_object).or_else(|| params_json.as_object());
        let handle_reps = get_str(get_obj(content, "data"), "handleReplicatesAs");
        if matches!(handle_reps, None | Some("AVERAGE")) && source_sheet_max_y_subcolumns(source_ds) > 1 {
            return Err(String::from("outlier detection with row-averaged replicates on a multi-subcolumn table is not yet translated"));
        }
    }
    Ok(())
}

fn translate_survival(content: Option<&JsonMap>, _blocking: &mut Vec<String>) -> AnalysisKind {
    let calc = get_obj(content, "calc");
    let log_rank_mantel_cox = get_bool(calc, "logrankTest").unwrap_or(false) || get_bool(calc, "twoGroupsLogrankTest").unwrap_or(true);
    let gehan_breslow_wilcoxon =
        get_bool(calc, "gehanBreslowWilcoxonTest").unwrap_or(false) || get_bool(calc, "twoGroupsGehanBreslowWilcoxonTest").unwrap_or(false);
    let trend_test = get_bool(calc, "logrankTestForTrend").unwrap_or(false);
    let asymmetrical_greenwood_ci = !get_str(calc, "ciMethod").is_some_and(|m| m.eq_ignore_ascii_case("SYMMETRICAL"));
    AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier {
        log_rank_mantel_cox,
        gehan_breslow_wilcoxon,
        trend_test,
        asymmetrical_greenwood_ci,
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
    })
}
