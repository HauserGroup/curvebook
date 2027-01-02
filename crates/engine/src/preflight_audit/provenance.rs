//! Calculation producer provenance registry and advisory matching (`R39.34`).
//!
//! Matches saved [`ResultSheet`] metadata against documented historical calculation/default
//! changes while keeping `F2.11` live-rendering corrections strictly separate.

use curvebook_doc::{
    AnalysisKind, AnalysisSpec, CURRENT_SCHEMA_VERSION, LegacyAdvisoryOrigin, MultiplicityMethod, OneWayMethod, ProducerRevision, ResultSheet,
    TwoGroupMethod,
};
use serde::{Deserialize, Serialize};

/// Distinguishes historical calculation changes from `F2.11` live-rendering rules.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CorrectionCategory {
    /// A historical calculation or default change affecting persisted numerical outputs/advisories.
    HistoricalCalculation,
    /// A live figure-rendering rule (`F2.11`, verified by `R38.17`), never a calculation defect.
    LiveRenderingF211,
}

impl CorrectionCategory {
    /// Canonical human-readable badge text distinguishing historical calculations from `F2.11` rendering.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::HistoricalCalculation => "Historical calculation notice",
            Self::LiveRenderingF211 => "Live rendering rule (F2.11)",
        }
    }
}

/// Confidence level when matching a documented calculation correction against a [`ResultSheet`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProvenanceCertainty {
    /// The stored [`ProducerRevision`] falls strictly inside the affected schema/build range.
    ConfirmedFromProducerRevision,
    /// `producer_revision` is absent (`None`), so CurveBook cannot rule out the historical range.
    UncertainMissingProvenance,
}

impl ProvenanceCertainty {
    /// Short human-readable label explaining certainty.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::ConfirmedFromProducerRevision => "Confirmed from producer revision",
            Self::UncertainMissingProvenance => "Uncertain (missing producer revision)",
        }
    }
}

/// Declarative entry describing one documented historical calculation or default change.
pub struct CalculationCorrectionRule {
    /// Stable identifier (for example `"CALC-LEGACY-TWO-GROUP-WELCH-DEFAULT"`).
    pub id: &'static str,
    /// Upper exclusive schema bound (`producer.schema_version < schema_before` is affected).
    pub schema_before: u32,
    /// Category tag (`HistoricalCalculation` vs `LiveRenderingF211`).
    pub category: CorrectionCategory,
    /// Plain-language description of the method and parameter combination affected.
    pub method_description: &'static str,
    /// Plain factual consequence statement (`SP3.3`; never prescriptive).
    pub summary: &'static str,
    /// Predicate matching the affected [`AnalysisSpec`] method and parameters.
    pub matches_spec: fn(&AnalysisSpec) -> bool,
}

fn is_legacy_one_sample_unadjusted(spec: &AnalysisSpec) -> bool {
    matches!(
        &spec.kind,
        AnalysisKind::TwoGroupComparison(s)
            if matches!(s.method, TwoGroupMethod::OneSampleT { .. } | TwoGroupMethod::OneSampleWilcoxon { .. })
                && s.multiplicity.method == MultiplicityMethod::None
    )
}

fn is_legacy_auc_replicate_mode(spec: &AnalysisSpec) -> bool {
    matches!(&spec.kind, AnalysisKind::AreaUnderCurve(s) if s.replicate_mode == curvebook_doc::AucReplicateMode::RowMeanOnly)
}

fn is_legacy_two_group_student_t(spec: &AnalysisSpec) -> bool {
    matches!(&spec.kind, AnalysisKind::TwoGroupComparison(s) if matches!(s.method, TwoGroupMethod::UnpairedT))
}

fn is_legacy_one_way_ordinary_anova(spec: &AnalysisSpec) -> bool {
    matches!(&spec.kind, AnalysisKind::OneWayAnova(s) if matches!(s.method, OneWayMethod::OrdinaryAnova))
}

/// Single source of truth for documented historical calculation/default corrections (`R39.34`).
pub const DOCUMENTED_CALCULATION_CORRECTIONS: &[CalculationCorrectionRule] = &[
    CalculationCorrectionRule {
        id: "CALC-LEGACY-ONE-SAMPLE-MULTIPLICITY",
        schema_before: 17,
        category: CorrectionCategory::HistoricalCalculation,
        method_description: "One-sample test without multiple-comparison adjustment",
        summary: "Earlier versions of CurveBook defaulted multi-column one-sample tests to unadjusted p-values (newer versions default to Holm-Bonferroni). If this result came from an earlier version, saved values remain unchanged; edit the analysis settings to switch to Holm-Bonferroni.",
        matches_spec: is_legacy_one_sample_unadjusted,
    },
    CalculationCorrectionRule {
        id: "CALC-LEGACY-AUC-REPLICATE-MODE",
        schema_before: 17,
        category: CorrectionCategory::HistoricalCalculation,
        method_description: "Area under the curve with default replicate handling",
        summary: "Earlier versions of CurveBook treated replicates implicitly as independent time points rather than recording an explicit replicate setting. If this result came from an earlier version, saved estimates remain unchanged on reopen.",
        matches_spec: is_legacy_auc_replicate_mode,
    },
    CalculationCorrectionRule {
        id: "CALC-LEGACY-TWO-GROUP-WELCH-DEFAULT",
        schema_before: 13,
        category: CorrectionCategory::HistoricalCalculation,
        method_description: "Two-group comparison using equal-variance Student's t-test",
        summary: "Earlier versions of CurveBook defaulted unpaired two-group comparisons to equal-variance Student's t-test (newer versions default to Welch's t-test). If this result came from an earlier version, saved results keep Student's t-test unchanged on reopen.",
        matches_spec: is_legacy_two_group_student_t,
    },
    CalculationCorrectionRule {
        id: "CALC-LEGACY-ONE-WAY-WELCH-DEFAULT",
        schema_before: 13,
        category: CorrectionCategory::HistoricalCalculation,
        method_description: "One-way ANOVA using equal-variance Fisher ANOVA",
        summary: "Earlier versions of CurveBook defaulted one-way ANOVA to equal-variance Fisher ANOVA (newer versions default to Welch ANOVA). If this result came from an earlier version, saved results keep equal-variance ANOVA unchanged on reopen.",
        matches_spec: is_legacy_one_way_ordinary_anova,
    },
];

/// Concrete advisory emitted when a [`ResultSheet`] matches a documented calculation correction.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CalculationCorrectionAdvisory {
    /// Stable rule ID from [`DOCUMENTED_CALCULATION_CORRECTIONS`].
    pub id: String,
    /// Always [`CorrectionCategory::HistoricalCalculation`] (never live-rendering rules).
    pub category: CorrectionCategory,
    /// Confirmed against stored `producer_revision` or uncertain because provenance is missing.
    pub certainty: ProvenanceCertainty,
    /// Affected method and parameter label.
    pub method_description: String,
    /// Affected producer schema range label (e.g. `"schema < v17"`).
    pub affected_range: String,
    /// Plain-language consequence summary.
    pub summary: String,
}

/// Complete producer-provenance evaluation for a single [`ResultSheet`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProducerProvenanceAssessment {
    /// Recorded producing build, or `None` when historical/unknown/imported/not yet calculated.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub producer_revision: Option<ProducerRevision>,
    /// Whether an explicit native recalculation can be offered to the user (`!imported && !frozen`).
    pub recalculate_eligible: bool,
    /// Human-readable explanation when `producer_revision` is missing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub missing_provenance_note: Option<String>,
    /// Explicit note separating historical calculation notices from live-rendering corrections.
    pub rendering_separation_note: String,
    /// Documented historical calculation advisories matching this result sheet.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub advisories: Vec<CalculationCorrectionAdvisory>,
}

/// Build the [`ProducerRevision`] identifying this compiling CurveBook binary and schema version.
#[must_use]
pub fn current_producer_revision() -> ProducerRevision {
    ProducerRevision::new(env!("CARGO_PKG_VERSION"), CURRENT_SCHEMA_VERSION, option_env!("CURVEBOOK_REVISION_ID").map(str::to_owned))
}

/// Evaluate a [`ResultSheet`] against [`DOCUMENTED_CALCULATION_CORRECTIONS`] without mutating it.
#[must_use]
pub fn assess_result_producer_provenance(rs: &ResultSheet) -> ProducerProvenanceAssessment {
    let recalculate_eligible = !rs.is_imported() && !rs.frozen;
    let rendering_separation_note = String::from(
        "Historical calculation notices are separate from live-rendering rules (saved figure styles, small-n bars, and colour-map centering).",
    );
    if rs.is_imported() {
        return ProducerProvenanceAssessment {
            producer_revision: None,
            recalculate_eligible: false,
            missing_provenance_note: Some(String::from("Imported read-only snapshot: native CurveBook calculation provenance does not apply.")),
            rendering_separation_note,
            advisories: Vec::new(),
        };
    }
    let missing_provenance_note = rs.producer_revision.is_none().then(|| {
        String::from(
            "No producer revision is recorded on this result, so CurveBook cannot confirm which build produced it or rule out historical calculation changes.",
        )
    });
    let mut advisories = Vec::new();
    for rule in DOCUMENTED_CALCULATION_CORRECTIONS {
        if !(rule.matches_spec)(&rs.analysis) {
            continue;
        }
        let certainty = match &rs.legacy_advisory_origin {
            Some(LegacyAdvisoryOrigin::Confirmed { revision }) => {
                if revision.schema_version < rule.schema_before {
                    ProvenanceCertainty::ConfirmedFromProducerRevision
                } else {
                    continue;
                }
            }
            Some(LegacyAdvisoryOrigin::UnknownOrigin) => ProvenanceCertainty::UncertainMissingProvenance,
            None => match &rs.producer_revision {
                Some(rev) if rev.schema_version < rule.schema_before => ProvenanceCertainty::ConfirmedFromProducerRevision,
                Some(_) => continue,
                None => ProvenanceCertainty::UncertainMissingProvenance,
            },
        };
        advisories.push(CalculationCorrectionAdvisory {
            id: String::from(rule.id),
            category: rule.category,
            certainty,
            method_description: String::from(rule.method_description),
            affected_range: format!("schema < v{}", rule.schema_before),
            summary: String::from(rule.summary),
        });
    }
    ProducerProvenanceAssessment {
        producer_revision: rs.producer_revision.clone(),
        recalculate_eligible,
        missing_provenance_note,
        rendering_separation_note,
        advisories,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use curvebook_doc::{AnalysisKind, AnalysisSpec, SheetId, TwoGroupMethod, TwoGroupSpec};

    #[test]
    fn missing_provenance_advisory_uses_conditional_wording_without_internal_ids() {
        let spec = AnalysisSpec::new(
            SheetId::new("r1"),
            SheetId::new("d1"),
            AnalysisKind::TwoGroupComparison(TwoGroupSpec { method: TwoGroupMethod::UnpairedT, ..TwoGroupSpec::default() }),
        )
        .unwrap();
        let rs = ResultSheet::new(spec).unwrap();
        let assessment = assess_result_producer_provenance(&rs);
        assert!(!assessment.rendering_separation_note.contains("F2.11"), "unexpected internal ID: {}", assessment.rendering_separation_note);
        let adv = assessment.advisories.iter().find(|a| a.id == "CALC-LEGACY-TWO-GROUP-WELCH-DEFAULT").expect("Student t advisory");
        assert!(adv.summary.contains("If this result came from an earlier version"), "expected conditional plain wording: {}", adv.summary);
        assert!(!adv.summary.contains("schema v13") && !adv.summary.contains("UnpairedT"), "must not expose schema/variant names: {}", adv.summary);
    }
}
