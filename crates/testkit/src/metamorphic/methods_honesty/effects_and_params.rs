//! Effect-size honesty (`CB-2035` class), alpha/confidence-level, sidedness, sphericity,
//! pairing/checklist, and sample-accounting honesty checks.

use curvebook_doc::analysis::AlternativeHypothesis;
use curvebook_doc::{
    AnalysisKind, ContingencyMethod, CorrelationMethod, FitMethod, GlmFamily, LognormalRowTestMode, MultivariateSpec, OneWayMethod, OutlierSpec,
    PowerTailMode, RepeatedMeasuresDesign, ResultCell, ResultSheet, RmSphericityCorrection, TwoGroupMethod, default_rationales_for_kind,
    test_assumptions_for_kind,
};

use super::executed_method::{ExecutedRmEstimator, detect_executed_rm_estimator};
use super::text::{
    affirms_any, affirms_any_word, clause_is_negated, extract_alpha_values, extract_confidence_percents, extract_fdr_q_values, find_word,
    mentions_any, normalize_text, parse_f64_after, parse_unsigned_after, split_sentences,
};
use crate::metamorphic::runner::CoherenceViolation;

/// Run Dimensions 6 & 7: effect sizes, alpha/CI, sidedness, sphericity, pairing/checklist, and sample accounting.
pub(super) fn check_effects_and_params_honesty(sheet: &ResultSheet, prose: &str, violations: &mut Vec<CoherenceViolation>) {
    check_effect_size_honesty(sheet, prose, violations);
    check_alpha_and_confidence_honesty(sheet, prose, violations);
    check_sidedness_honesty(sheet, prose, violations);
    check_sphericity_honesty(sheet, prose, violations);
    check_pairing_and_checklist_honesty(sheet, prose, violations);
    check_sample_accounting_honesty(sheet, prose, violations);
}

/// Check `sheet.checklist`, `test_assumptions_for_kind`, and `default_rationales_for_kind` for
/// design contradictions (callable even without `report_text` via `check_result_sheet_label_honesty`).
pub(super) fn check_sheet_assumptions_and_checklist_honesty(sheet: &ResultSheet, violations: &mut Vec<CoherenceViolation>) {
    let id = sheet.id.as_str();
    let pairing = classify_design_pairing(&sheet.analysis.kind);

    if let Some(assump) = test_assumptions_for_kind(&sheet.analysis.kind) {
        let combined = normalize_text(&format!("{} {} {}", assump.test_label, assump.supporting_assumptions, assump.uncheckable_assumptions));
        if pairing == DesignPairing::PairedOrMatched
            && affirms_any(&combined, &["independent groups", "independent observations across groups", "unpaired"])
        {
            violations.push(CoherenceViolation::new(
                "assumptions_design_mismatch",
                format!(
                    "sheet `{id}` is paired/matched ({:?}) but test_assumptions_for_kind describes it as independent/unpaired",
                    sheet.analysis.kind
                ),
            ));
        }
    }

    let rationales = default_rationales_for_kind(&sheet.analysis.kind);
    let has_welch_unpaired_rationale = rationales.iter().any(|r| r.id == "welch_unpaired");
    if has_welch_unpaired_rationale {
        let incompatible = pairing == DesignPairing::PairedOrMatched
            || matches!(
                &sheet.analysis.kind,
                AnalysisKind::MultipleRowTTests(mr) if mr.nonparametric || mr.assume_equal_sd
            )
            || matches!(
                &sheet.analysis.kind,
                AnalysisKind::TwoGroupComparison(tg) if !matches!(tg.method, TwoGroupMethod::WelchT | TwoGroupMethod::LognormalWelchT)
            );
        if incompatible {
            violations.push(CoherenceViolation::new(
                "rationale_design_mismatch",
                format!("sheet `{id}` emitted `welch_unpaired` default rationale for a paired, equal-SD, or non-Welch analysis (CB-2034 class)"),
            ));
        }
    }
    if matches!(&sheet.analysis.kind, AnalysisKind::NonlinearRegression(nl) if nl.method == FitMethod::RobustCauchy)
        && rationales.iter().any(|r| r.id == "profile_likelihood_ci")
    {
        violations.push(CoherenceViolation::new(
            "rationale_design_mismatch",
            format!("sheet `{id}` emitted `profile_likelihood_ci` default rationale for RobustCauchy regression"),
        ));
    }

    for item in &sheet.checklist {
        let text = normalize_text(&format!("{} {} {}", item.assumption, item.diagnostic_metric.as_deref().unwrap_or(""), item.explanation));
        let is_remediation_or_match_warning =
            item.remediation.is_some() || text.contains("consider ") || text.contains("marked as matched") || text.contains("ignores the matching");
        if is_remediation_or_match_warning {
            continue;
        }
        if pairing == DesignPairing::PairedOrMatched
            && affirms_any(&text, &["independent groups", "independent observations across groups", "unpaired test"])
        {
            violations.push(CoherenceViolation::new(
                "checklist_dishonest",
                format!("sheet `{id}` checklist item `{}` describes a paired/matched analysis as independent/unpaired", item.assumption),
            ));
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DesignPairing {
    PairedOrMatched,
    UnpairedIndependent,
    Neutral,
}

fn classify_design_pairing(kind: &AnalysisKind) -> DesignPairing {
    match kind {
        AnalysisKind::TwoGroupComparison(spec) => match spec.method {
            TwoGroupMethod::PairedT
            | TwoGroupMethod::RatioPairedT
            | TwoGroupMethod::WilcoxonSignedRank
            | TwoGroupMethod::PairedSignTest
            | TwoGroupMethod::PairedYuenT => DesignPairing::PairedOrMatched,
            TwoGroupMethod::UnpairedT
            | TwoGroupMethod::WelchT
            | TwoGroupMethod::LognormalUnpairedT
            | TwoGroupMethod::LognormalWelchT
            | TwoGroupMethod::MannWhitneyU
            | TwoGroupMethod::BrunnerMunzel
            | TwoGroupMethod::KolmogorovSmirnov
            | TwoGroupMethod::YuenT
            | TwoGroupMethod::ShiftFunction => DesignPairing::UnpairedIndependent,
            TwoGroupMethod::OneSampleT { .. } | TwoGroupMethod::OneSampleWilcoxon { .. } | TwoGroupMethod::OneSampleRatioT { .. } => {
                DesignPairing::Neutral
            }
        },
        AnalysisKind::MultipleRowTTests(mr) => {
            if mr.paired || mr.lognormal_mode == LognormalRowTestMode::RatioPaired {
                DesignPairing::PairedOrMatched
            } else {
                DesignPairing::UnpairedIndependent
            }
        }
        AnalysisKind::OneWayAnova(spec) => match spec.method {
            OneWayMethod::RepeatedMeasures { .. } | OneWayMethod::LognormalRepeatedMeasures { .. } | OneWayMethod::Friedman => {
                DesignPairing::PairedOrMatched
            }
            _ => DesignPairing::UnpairedIndependent,
        },
        AnalysisKind::FactorialAnova(spec) => {
            let has_rm =
                spec.repeated_measures != RepeatedMeasuresDesign::None || spec.three_way_rm_factors.is_some_and(|flags| flags.iter().any(|&f| f));
            if has_rm { DesignPairing::PairedOrMatched } else { DesignPairing::UnpairedIndependent }
        }
        AnalysisKind::Contingency(spec) if spec.method == ContingencyMethod::McNemarPaired => DesignPairing::PairedOrMatched,
        _ => DesignPairing::Neutral,
    }
}

// ---------------------------------------------------------------------------
// Dimension 6: Effect-Size Honesty (`CB-2035` class)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy)]
struct EffectSizeSpec {
    name: &'static str,
    sheet_keys: &'static [&'static str],
    prose_synonyms: &'static [&'static str],
    /// When `true`, omitting this effect size from `prose` while computed on `sheet` is a violation.
    require_in_prose_when_present: bool,
}

const EFFECT_SIZE_CATALOG: &[EffectSizeSpec] = &[
    EffectSizeSpec {
        name: "eta-squared",
        sheet_keys: &["eta squared", "eta^2", "eta-squared"],
        prose_synonyms: &["eta-squared", "eta squared", "eta^2"],
        require_in_prose_when_present: true,
    },
    EffectSizeSpec {
        name: "partial eta-squared",
        sheet_keys: &["partial eta squared", "partial eta^2", "partial eta-squared"],
        prose_synonyms: &["partial eta-squared", "partial eta squared", "partial eta^2"],
        require_in_prose_when_present: true,
    },
    EffectSizeSpec {
        name: "omega-squared",
        sheet_keys: &["omega squared", "omega^2", "omega-squared"],
        prose_synonyms: &["omega-squared", "omega squared", "omega^2"],
        require_in_prose_when_present: true,
    },
    EffectSizeSpec {
        name: "partial omega-squared",
        sheet_keys: &["partial omega squared", "partial omega^2", "partial omega-squared"],
        prose_synonyms: &["partial omega-squared", "partial omega squared", "partial omega^2"],
        require_in_prose_when_present: true,
    },
    EffectSizeSpec {
        name: "Cohen's f",
        sheet_keys: &["cohen's f", "cohens f", "cohensf"],
        prose_synonyms: &["cohen's f", "cohens f"],
        require_in_prose_when_present: true,
    },
    EffectSizeSpec {
        name: "epsilon-squared",
        sheet_keys: &["epsilon squared", "epsilon^2", "epsilon-squared"],
        prose_synonyms: &["epsilon-squared", "epsilon squared", "epsilon^2"],
        require_in_prose_when_present: true,
    },
    EffectSizeSpec {
        name: "Kendall's W",
        sheet_keys: &["kendall's w", "kendalls w", "kendall w"],
        prose_synonyms: &["kendall's w", "kendall w"],
        require_in_prose_when_present: true,
    },
    EffectSizeSpec {
        name: "Cohen's d",
        sheet_keys: &["cohen's d", "cohens d", "cohensd", "cohensdz"],
        prose_synonyms: &["cohen's d", "cohen's d_s", "cohen's d_z", "cohens d"],
        require_in_prose_when_present: true,
    },
    EffectSizeSpec {
        name: "Hedges' g",
        sheet_keys: &["hedges' g", "hedges g", "hedgesg", "hedgesgz"],
        prose_synonyms: &["hedges' g", "hedges' g_s", "hedges' g_z", "hedges g"],
        require_in_prose_when_present: true,
    },
    EffectSizeSpec {
        name: "Glass's delta",
        sheet_keys: &["glass's delta", "glass delta", "glassdelta"],
        prose_synonyms: &["glass's delta", "glass delta"],
        require_in_prose_when_present: true,
    },
    EffectSizeSpec {
        name: "Cliff's delta",
        sheet_keys: &["cliff's delta", "cliffs delta", "cliffsdelta"],
        prose_synonyms: &["cliff's delta", "cliffs delta"],
        require_in_prose_when_present: true,
    },
    EffectSizeSpec {
        name: "rank-biserial correlation",
        sheet_keys: &["rank-biserial", "rank biserial", "rankbiserial"],
        prose_synonyms: &["rank-biserial", "rank biserial"],
        require_in_prose_when_present: true,
    },
    EffectSizeSpec {
        name: "Hodges-Lehmann",
        sheet_keys: &["hodges-lehmann", "hodges lehmann"],
        prose_synonyms: &["hodges-lehmann", "hodges lehmann"],
        require_in_prose_when_present: false, // checked specifically for TwoGroupComparison below
    },
    EffectSizeSpec {
        name: "Cramer's V",
        sheet_keys: &["cramer's v", "cramers v", "cramersv"],
        prose_synonyms: &["cramer's v", "cramers v", "phi"],
        require_in_prose_when_present: true,
    },
    EffectSizeSpec {
        name: "odds ratio",
        sheet_keys: &["odds ratio", "oddsratio", "or_beta", "mantel-haenszel or", "common odds ratio"],
        prose_synonyms: &["odds ratio"],
        require_in_prose_when_present: true,
    },
    EffectSizeSpec {
        name: "relative risk",
        sheet_keys: &["relative risk", "relativerisk"],
        prose_synonyms: &["relative risk"],
        require_in_prose_when_present: true,
    },
    EffectSizeSpec {
        name: "NNT",
        sheet_keys: &["number needed to treat", "nnt"],
        prose_synonyms: &["number needed to treat", "nnt"],
        require_in_prose_when_present: true,
    },
    EffectSizeSpec {
        name: "hazard ratio",
        sheet_keys: &["hazard ratio", "hazardratio"],
        prose_synonyms: &["hazard ratio"],
        require_in_prose_when_present: true,
    },
    EffectSizeSpec {
        name: "incidence rate ratio",
        sheet_keys: &["incidence rate ratio", "irr"],
        prose_synonyms: &["incidence rate ratio"],
        require_in_prose_when_present: true,
    },
    EffectSizeSpec {
        name: "Cohen's/Fleiss' kappa",
        sheet_keys: &["cohen's kappa", "fleiss' kappa", "fleiss kappa", "kappa"],
        prose_synonyms: &["kappa"],
        require_in_prose_when_present: true,
    },
    EffectSizeSpec {
        name: "AUC",
        sheet_keys: &["roc auc", "roc_auc", "area under roc curve", "area under the roc", "auc"],
        prose_synonyms: &["auc", "area under the curve"],
        require_in_prose_when_present: true,
    },
];

fn effect_key_matches(effect: &EffectSizeSpec, raw: &str) -> bool {
    let norm = normalize_text(raw);
    effect.sheet_keys.iter().any(|&k| {
        if k.starts_with("partial ") {
            norm.contains(k)
        } else if k == "eta squared" || k == "eta^2" || k == "eta-squared" {
            norm.contains(k) && !norm.contains("partial eta")
        } else if k == "omega squared" || k == "omega^2" || k == "omega-squared" {
            norm.contains(k) && !norm.contains("partial omega")
        } else if k == "nnt" || k == "irr" || k == "kappa" || k == "auc" {
            find_word(&norm, k).is_some()
                && !norm.contains("trapezoidal auc")
                && !norm.contains("fitted curve auc")
                && !norm.contains("net auc")
                && !norm.contains("curve auc")
        } else {
            norm.contains(k)
        }
    })
}

/// Return `true` when `sheet` presents at least one finite numeric value for `effect` in its tabs
/// (falling back to `scalars` only when `sheet.tabs` is empty, so internal hooked scalars emitted
/// when `compute_effect_sizes: false` do not trigger false omissions).
fn sheet_presents_effect_size(sheet: &ResultSheet, effect: &EffectSizeSpec) -> bool {
    if sheet.tabs.is_empty() {
        return sheet.scalars.iter().any(|sc| sc.value.is_finite() && effect_key_matches(effect, &sc.key));
    }
    sheet_tabs_have_finite_effect_size(sheet, effect)
}

/// Return `true` when `sheet` computed at least one finite numeric value for `effect` in either
/// its tabs or its scalars (used for false-claim / hallucination checks).
fn sheet_has_finite_effect_size(sheet: &ResultSheet, effect: &EffectSizeSpec) -> bool {
    sheet.scalars.iter().any(|sc| sc.value.is_finite() && effect_key_matches(effect, &sc.key)) || sheet_tabs_have_finite_effect_size(sheet, effect)
}

fn sheet_tabs_have_finite_effect_size(sheet: &ResultSheet, effect: &EffectSizeSpec) -> bool {
    for tab in &sheet.tabs {
        if effect.name == "AUC" && tab.id == "fit_auc" {
            continue;
        }
        for (c_idx, header) in tab.column_headers.iter().enumerate() {
            if effect_key_matches(effect, header) && tab.rows.iter().any(|row| row.get(c_idx).is_some_and(cell_is_finite_number)) {
                return true;
            }
        }
        for (r_idx, row_label) in tab.row_labels.iter().enumerate() {
            if effect_key_matches(effect, row_label) && tab.rows.get(r_idx).is_some_and(|row| row.iter().any(cell_is_finite_number)) {
                return true;
            }
        }
    }
    false
}

const fn cell_is_finite_number(cell: &ResultCell) -> bool {
    match cell {
        ResultCell::Number { value, .. } => value.is_finite(),
        ResultCell::Integer(_) => true,
        _ => false,
    }
}

/// Return `true` when `prose` affirmatively claims that `effect` was computed/calculated/reported.
fn prose_affirms_effect_computed(prose: &str, effect: &EffectSizeSpec) -> bool {
    let claim_verbs = [
        "were computed",
        "was computed",
        "were calculated",
        "was calculated",
        "were reported",
        "was reported",
        "were estimated",
        "was estimated",
        "was quantified",
        "are descriptive",
        "included the ",
        "included ",
        "reporting ",
        "estimation",
    ];
    for sentence in split_sentences(prose) {
        let has_verb = claim_verbs.iter().any(|v| sentence.contains(v));
        if !has_verb {
            continue;
        }
        for &syn in effect.prose_synonyms {
            if let Some(pos) = find_word(sentence, syn) {
                // Distinguish plain "eta-squared" / "omega-squared" from their "partial ..." variants.
                if matches!(syn, "eta-squared" | "eta squared" | "eta^2" | "omega-squared" | "omega squared" | "omega^2") {
                    let before = sentence.get(pos.saturating_sub(10)..pos).unwrap_or("");
                    if before.contains("partial") {
                        continue;
                    }
                }
                if !clause_is_negated(sentence, pos) {
                    return true;
                }
            }
        }
    }
    false
}

fn check_effect_size_honesty(sheet: &ResultSheet, prose: &str, violations: &mut Vec<CoherenceViolation>) {
    // Power analysis / Monte Carlo / Transform / Plot-only curves discuss effect-size inputs or parameters rather than computed data effect sizes.
    if matches!(
        sheet.analysis.kind,
        AnalysisKind::PowerAnalysis(_)
            | AnalysisKind::MonteCarloSimulation(_)
            | AnalysisKind::Transform(_)
            | AnalysisKind::PValueStack(_)
            | AnalysisKind::AreaUnderCurve(_)
            | AnalysisKind::CurveCalculus(_)
            | AnalysisKind::FrequencyDistribution(_)
            | AnalysisKind::RowStatistics(_)
            | AnalysisKind::FractionOfTotal(_)
            | AnalysisKind::FitSplineLowess(_)
            | AnalysisKind::OutlierDetection(_)
    ) {
        return;
    }

    let id = sheet.id.as_str();
    let is_two_group = matches!(sheet.analysis.kind, AnalysisKind::TwoGroupComparison(_));
    let is_glm_logistic = matches!(&sheet.analysis.kind, AnalysisKind::GeneralizedLinearModel(g) if g.family == GlmFamily::Logistic);
    let is_one_way_ordinary = matches!(
        &sheet.analysis.kind,
        AnalysisKind::OneWayAnova(s) if matches!(s.method, OneWayMethod::OrdinaryAnova | OneWayMethod::LognormalOrdinary)
    );
    let has_plain_eta_sq = EFFECT_SIZE_CATALOG.first().is_some_and(|e| sheet_has_finite_effect_size(sheet, e));

    for effect in EFFECT_SIZE_CATALOG {
        let presented = sheet_presents_effect_size(sheet, effect);
        let computed = sheet_has_finite_effect_size(sheet, effect)
            // In one-way between-subjects ANOVA, partial eta^2 equals eta^2 identically.
            || (is_one_way_ordinary && effect.name == "partial eta-squared" && has_plain_eta_sq);
        let require_prose = effect.require_in_prose_when_present || (is_two_group && effect.name == "Hodges-Lehmann");

        // 1. Omission check (`CB-2035`): computed and presented on sheet -> must be mentioned in prose!
        if presented && require_prose {
            let mentioned = effect.prose_synonyms.iter().any(|&syn| prose.contains(syn));
            if !mentioned && !(is_glm_logistic && effect.name == "NNT") {
                violations.push(CoherenceViolation::new(
                    "effect_size_omitted",
                    format!(
                        "sheet `{id}` computed finite effect size `{}` on the result sheet, but methods report omits it (CB-2035 class)",
                        effect.name
                    ),
                ));
            }
        }

        // 2. False-claim / hallucination check (`CB-2034` / `CB-2035`): claimed as computed in prose -> must be finite on sheet!
        if !computed && prose_affirms_effect_computed(prose, effect) {
            let is_tost_unit = effect.name == "Cohen's d" && prose.contains("standardized equivalence bounds");
            if !is_tost_unit {
                violations.push(CoherenceViolation::new(
                    "effect_size_falsely_claimed",
                    format!(
                        "sheet `{id}` methods report claims `{}` was computed, but no finite numeric `{}` appears on the result sheet",
                        effect.name, effect.name
                    ),
                ));
            }
        }
    }

    // Also check GLM pseudo-R^2 / Linear R^2 and Correlation r/rho/tau:
    if let AnalysisKind::Multivariate(MultivariateSpec::CorrelationMatrix { spearman_rank, method }) = &sheet.analysis.kind {
        let resolved = CorrelationMethod::resolve(*spearman_rank, *method);
        let expected_sym = match resolved {
            CorrelationMethod::Pearson => "pearson",
            CorrelationMethod::Spearman => "spearman",
            CorrelationMethod::KendallTauB => "kendall",
        };
        if !prose.contains(expected_sym) {
            violations.push(CoherenceViolation::new(
                "effect_size_omitted",
                format!("sheet `{id}` computed {expected_sym} correlation matrix but methods report omits it"),
            ));
        }
    }
}

// ---------------------------------------------------------------------------
// Dimension 7: Alpha, Confidence Level, Sidedness, Sphericity, Pairing & Accounting
// ---------------------------------------------------------------------------

fn check_alpha_and_confidence_honesty(sheet: &ResultSheet, prose: &str, violations: &mut Vec<CoherenceViolation>) {
    let id = sheet.id.as_str();
    let base_conf_pct = sheet.analysis.confidence_level.percent();
    let base_alpha = sheet.analysis.confidence_level.alpha();

    // 1. Confidence percentages preceding CI / limits of agreement.
    let mut allowed_conf_pcts = vec![base_conf_pct];
    if matches!(&sheet.analysis.kind, AnalysisKind::TwoGroupComparison(s) if s.equivalence.is_some()) {
        allowed_conf_pcts.push(100.0 * (1.0 - 2.0 * base_alpha));
    }
    if let AnalysisKind::PowerAnalysis(p) = &sheet.analysis.kind {
        let alpha = sheet.lookup_scalar("Alpha", None).unwrap_or(p.alpha);
        if alpha > 0.0 && alpha < 1.0 {
            allowed_conf_pcts.push(100.0 * (1.0 - alpha));
        }
    }
    for pct in extract_confidence_percents(prose) {
        if !allowed_conf_pcts.iter().any(|&a| (pct - a).abs() <= 0.05) {
            violations.push(CoherenceViolation::new(
                "confidence_level_mismatch",
                format!("sheet `{id}` methods report states {pct}% CI/LoA, expected one of {allowed_conf_pcts:?}%"),
            ));
        }
    }

    // 2. Explicit `alpha = <val>` thresholds.
    // FWER/unadjusted ANOVA, KM, and one-sample analyses execute at `base_alpha` (`1 - confidence`),
    // NOT raw `multiplicity.threshold`; only threshold-screening analyses (`MultipleRowTTests` and
    // `PValueStack`) execute FWER/unadjusted comparisons at their explicit `threshold`, and FDR `Q`
    // is never valid when printed as `alpha = Q`.
    let mut allowed_alphas = vec![base_alpha];
    match &sheet.analysis.kind {
        AnalysisKind::MultipleRowTTests(mr) if !mr.multiplicity.method.is_fdr() => {
            if mr.multiplicity.threshold.is_finite() && mr.multiplicity.threshold > 0.0 && mr.multiplicity.threshold < 1.0 {
                allowed_alphas.push(mr.multiplicity.threshold);
            }
        }
        AnalysisKind::PowerAnalysis(p) => {
            allowed_alphas.push(sheet.lookup_scalar("Alpha", None).unwrap_or(p.alpha));
        }
        AnalysisKind::PValueStack(ps) if !ps.method.is_fdr() => {
            allowed_alphas.push(sheet.lookup_scalar("Threshold", None).unwrap_or(ps.threshold));
        }
        AnalysisKind::OutlierDetection(OutlierSpec::Grubbs { alpha, .. }) => {
            allowed_alphas.push(*alpha);
        }
        _ => {}
    }
    for alpha in extract_alpha_values(prose) {
        if !allowed_alphas.iter().any(|&a| (alpha - a).abs() <= 1e-6) {
            violations.push(CoherenceViolation::new(
                "alpha_mismatch",
                format!("sheet `{id}` methods report states alpha = {alpha}, expected one of {allowed_alphas:?}"),
            ));
        }
    }

    // 3. Explicit FDR `Q = <val>` thresholds (non-percentage).
    let mut allowed_qs = Vec::new();
    if let Some(mult) = sheet.analysis.kind.multiplicity_spec()
        && mult.method.is_fdr()
    {
        allowed_qs.push(mult.threshold);
    }
    if let AnalysisKind::PValueStack(ps) = &sheet.analysis.kind
        && ps.method.is_fdr()
    {
        allowed_qs.push(sheet.lookup_scalar("Threshold", None).unwrap_or(ps.threshold));
    }
    if let AnalysisKind::NonlinearRegression(nl) = &sheet.analysis.kind
        && nl.parameter_contrasts.as_ref().is_some_and(|c| c.adjustment == curvebook_doc::CurveContrastAdjustment::BenjaminiHochbergFdr)
    {
        allowed_qs.push(base_alpha);
    }
    if !allowed_qs.is_empty() {
        for q in extract_fdr_q_values(prose) {
            if !allowed_qs.iter().any(|&a| (q - a).abs() <= 1e-6) {
                violations.push(CoherenceViolation::new(
                    "alpha_mismatch",
                    format!("sheet `{id}` methods report states Q = {q}, expected one of {allowed_qs:?}"),
                ));
            }
        }
    }

    // 4. ROUT `Q = <val>%` percentages.
    let expected_rout_q = match &sheet.analysis.kind {
        AnalysisKind::OutlierDetection(OutlierSpec::Rout { fdr_q_percent }) => Some(*fdr_q_percent),
        AnalysisKind::NonlinearRegression(nl) => match nl.method {
            FitMethod::RoutOutlierElimination { fdr_q_percent } => Some(fdr_q_percent),
            FitMethod::LeastSquares if nl.effective_outlier_handling() != curvebook_doc::OutlierHandling::None => Some(1.0),
            _ => None,
        },
        _ => None,
    };
    if let Some(expected_q) = expected_rout_q {
        for (_, val, pct) in parse_f64_after(prose, "q =") {
            if pct && (val - expected_q).abs() > 1e-4 {
                violations.push(CoherenceViolation::new(
                    "alpha_mismatch",
                    format!("sheet `{id}` methods report states ROUT Q = {val}%, expected {expected_q}%"),
                ));
            }
        }
    }
}

fn check_sidedness_honesty(sheet: &ResultSheet, prose: &str, violations: &mut Vec<CoherenceViolation>) {
    let id = sheet.id.as_str();
    // Strip TOST phrases ("two one-sided tests", "both one-sided t statistics"), binomial exact tail wording,
    // and Gelman–Carlin design-analysis two-sided threshold disclosure before inspecting primary tail wording.
    let cleaned = prose
        .replace("two one-sided tests", "")
        .replace("both one-sided", "")
        .replace("one-sided lower/upper exact tail", "")
        .replace("two-sided rejection threshold", "")
        .replace("two-sided threshold", "");

    match &sheet.analysis.kind {
        AnalysisKind::TwoGroupComparison(spec) => {
            let always_two_sided = matches!(spec.method, TwoGroupMethod::KolmogorovSmirnov | TwoGroupMethod::ShiftFunction);
            let alt = if always_two_sided { AlternativeHypothesis::TwoSided } else { spec.effective_alternative() };
            match alt {
                AlternativeHypothesis::TwoSided => {
                    if affirms_any(&cleaned, &["hypothesis testing was one-sided", "one-sided (", "one-tailed"]) {
                        violations.push(CoherenceViolation::new(
                            "sidedness_mismatch",
                            format!("sheet `{id}` ran two-sided {:?} but methods report claims one-sided/one-tailed", spec.method),
                        ));
                    }
                }
                AlternativeHypothesis::Greater | AlternativeHypothesis::Less => {
                    if !mentions_any(&cleaned, &["one-sided", "one-tailed"]) {
                        violations.push(CoherenceViolation::new(
                            "sidedness_mismatch",
                            format!("sheet `{id}` ran one-sided ({alt:?}) {:?} but methods report omits one-sided wording", spec.method),
                        ));
                    }
                    if affirms_any(&cleaned, &["hypothesis testing was two-sided", "hypothesis testing was two-tailed"]) {
                        violations.push(CoherenceViolation::new(
                            "sidedness_mismatch",
                            format!("sheet `{id}` ran one-sided ({alt:?}) {:?} but methods report claims two-sided", spec.method),
                        ));
                    }
                    if alt == AlternativeHypothesis::Greater
                        && affirms_any(&cleaned, &["a < b", "mean(a) - mean(b) < 0", "ratio a / b < 1", "mean < ", "median < "])
                    {
                        violations.push(CoherenceViolation::new(
                            "sidedness_mismatch",
                            format!("sheet `{id}` ran Greater one-sided test but methods report states Less direction"),
                        ));
                    }
                    if alt == AlternativeHypothesis::Less
                        && affirms_any(&cleaned, &["a > b", "mean(a) - mean(b) > 0", "ratio a / b > 1", "mean > ", "median > "])
                    {
                        violations.push(CoherenceViolation::new(
                            "sidedness_mismatch",
                            format!("sheet `{id}` ran Less one-sided test but methods report states Greater direction"),
                        ));
                    }
                }
            }
        }
        AnalysisKind::PowerAnalysis(spec) => match spec.tail_mode {
            PowerTailMode::TwoSided if affirms_any(&cleaned, &["one-sided", "one-tailed"]) => {
                violations.push(CoherenceViolation::new(
                    "sidedness_mismatch",
                    format!("sheet `{id}` PowerAnalysis is TwoSided but methods report claims one-sided"),
                ));
            }
            PowerTailMode::OneSided(_) if affirms_any(&cleaned, &["two-sided", "two-tailed"]) => {
                violations.push(CoherenceViolation::new(
                    "sidedness_mismatch",
                    format!("sheet `{id}` PowerAnalysis is OneSided but methods report claims two-sided"),
                ));
            }
            _ => {}
        },
        _ => {}
    }
}

fn check_sphericity_honesty(sheet: &ResultSheet, prose: &str, violations: &mut Vec<CoherenceViolation>) {
    let est = detect_executed_rm_estimator(sheet);
    let id = sheet.id.as_str();

    if est.is_reml() {
        if affirms_any(
            prose,
            &[
                "applied the greenhouse-geisser",
                "applied the huynh-feldt",
                "with the geisser-greenhouse sphericity correction",
                "with geisser-greenhouse sphericity correction",
                "with the huynh-feldt (1976) sphericity correction",
                "with huynh-feldt (1976) sphericity correction",
            ],
        ) {
            violations.push(CoherenceViolation::new(
                "sphericity_mismatch",
                format!("sheet `{id}` ran REML ({est:?}) but methods report claims classical GG/HF sphericity correction was applied"),
            ));
        }
        return;
    }

    if est != ExecutedRmEstimator::ClassicalOls {
        return;
    }

    let corr = match &sheet.analysis.kind {
        AnalysisKind::OneWayAnova(spec)
            if matches!(spec.method, OneWayMethod::RepeatedMeasures { .. } | OneWayMethod::LognormalRepeatedMeasures { .. }) =>
        {
            spec.effective_sphericity_correction()
        }
        AnalysisKind::FactorialAnova(spec) => spec.sphericity_correction,
        _ => return,
    };

    match corr {
        RmSphericityCorrection::GreenhouseGeisser => {
            if !mentions_any(prose, &["geisser-greenhouse", "greenhouse-geisser"]) {
                violations.push(CoherenceViolation::new(
                    "sphericity_mismatch",
                    format!("sheet `{id}` applied Greenhouse-Geisser sphericity correction but methods report omits it"),
                ));
            }
            if affirms_any(prose, &["assuming sphericity", "applied the huynh-feldt", "with the huynh-feldt", "with huynh-feldt"]) {
                violations.push(CoherenceViolation::new(
                    "sphericity_mismatch",
                    format!("sheet `{id}` applied Greenhouse-Geisser correction but methods report claims sphericity assumed or Huynh-Feldt"),
                ));
            }
        }
        RmSphericityCorrection::HuynhFeldt => {
            if !mentions_any(prose, &["huynh-feldt"]) {
                violations.push(CoherenceViolation::new(
                    "sphericity_mismatch",
                    format!("sheet `{id}` applied Huynh-Feldt sphericity correction but methods report omits it"),
                ));
            }
            if affirms_any(
                prose,
                &[
                    "assuming sphericity",
                    "applied the greenhouse-geisser",
                    "with the geisser-greenhouse sphericity",
                    "with geisser-greenhouse sphericity",
                ],
            ) {
                violations.push(CoherenceViolation::new(
                    "sphericity_mismatch",
                    format!("sheet `{id}` applied Huynh-Feldt correction but methods report claims sphericity assumed or Greenhouse-Geisser"),
                ));
            }
        }
        RmSphericityCorrection::None => {
            if affirms_any(
                prose,
                &[
                    "applied the greenhouse-geisser",
                    "applied the huynh-feldt",
                    "with the geisser-greenhouse sphericity correction",
                    "with geisser-greenhouse sphericity correction",
                    "with the huynh-feldt (1976) sphericity correction",
                    "with huynh-feldt (1976) sphericity correction",
                ],
            ) {
                violations.push(CoherenceViolation::new(
                    "sphericity_mismatch",
                    format!("sheet `{id}` assumed sphericity (RmSphericityCorrection::None) but methods report claims GG/HF correction was applied"),
                ));
            }
        }
    }
}

fn check_pairing_and_checklist_honesty(sheet: &ResultSheet, prose: &str, violations: &mut Vec<CoherenceViolation>) {
    let id = sheet.id.as_str();
    let pairing = classify_design_pairing(&sheet.analysis.kind);

    match pairing {
        DesignPairing::PairedOrMatched => {
            if affirms_any(
                prose,
                &[
                    "unpaired student's t-test",
                    "unpaired lognormal",
                    "welch's unequal-variance t-test",
                    "welch's unpaired t-test",
                    "no repeated-measures matching",
                    "independent groups were compared",
                ],
            ) {
                violations.push(CoherenceViolation::new(
                    "pairing_mismatch",
                    format!("sheet `{id}` is paired/matched/RM but methods report describes it as unpaired / between-subjects"),
                ));
            }
        }
        DesignPairing::UnpairedIndependent => {
            // Strip harmless phrases like "paired with", "paired info sheet", and "no repeated-measures matching",
            // and use word-boundary matching so "paired student's t-test" never matches inside "unpaired student's t-test".
            let cleaned = prose.replace("paired with", "").replace("paired info sheet", "").replace("no repeated-measures matching", "");
            if affirms_any_word(
                &cleaned,
                &[
                    "paired student's t-test",
                    "ratio paired t-test",
                    "matched-pairs",
                    "matched subject blocks",
                    "repeated-measures one-way anova",
                    "repeated measures matched across",
                ],
            ) {
                violations.push(CoherenceViolation::new(
                    "pairing_mismatch",
                    format!("sheet `{id}` is unpaired/independent but methods report describes it as paired/matched/RM"),
                ));
            }
        }
        DesignPairing::Neutral => {}
    }
}

fn check_sample_accounting_honesty(sheet: &ResultSheet, prose: &str, violations: &mut Vec<CoherenceViolation>) {
    let id = sheet.id.as_str();
    if let Some(acc) = sheet.observation_accounting()
        && acc.excluded_cells > 0
        && affirms_any(prose, &["no excluded cells", "0 excluded cell", "no cells were excluded"])
    {
        violations.push(CoherenceViolation::new(
            "sample_accounting_mismatch",
            format!("sheet `{id}` recorded {} excluded cell(s) in observation_accounting but methods report claims none", acc.excluded_cells),
        ));
    }
    if let Some(paired) = sheet.paired_observation_accounting() {
        for (pos, n_pairs) in parse_unsigned_after(prose, "out of ") {
            let tail = prose.get(pos..).unwrap_or("");
            if tail.starts_with(&format!("out of {n_pairs} pair")) && n_pairs != paired.pairs_analyzed {
                violations.push(CoherenceViolation::new(
                    "sample_accounting_mismatch",
                    format!("sheet `{id}` recorded {} complete pair(s) but methods report states {n_pairs} pair(s)", paired.pairs_analyzed),
                ));
            }
        }
    }
}
