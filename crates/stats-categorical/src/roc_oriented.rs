//! Direction-aware and provenance-aware ROC execution helpers (`EW-A13`, `SC-A1.10`).

use curvebook_doc::{RocAbnormalDirection, RocEvaluationScope, RocSpec};
use curvebook_math::ConfidenceLevel;
use curvebook_stats_core::error::StatsError;

use super::{
    RocEvaluationProvenance, RocOperatingPoint, RocPValueMethod, empirical_roc_and_placements, evaluate_roc_prespecified_cutpoint,
    roc_curve_analysis, roc_curve_analysis_with_provenance,
};

pub(super) struct RocInfer {
    pub(super) se: f64,
    pub(super) ci: (f64, f64),
    pub(super) p_val: f64,
    pub(super) p_method: RocPValueMethod,
}

pub(super) struct OrientedRocOutcome {
    pub(super) auc: f64,
    pub(super) n_controls: usize,
    pub(super) n_cases: usize,
    pub(super) optimal_cutoff: RocOperatingPoint,
    pub(super) points: Vec<RocOperatingPoint>,
    pub(super) infer: Option<RocInfer>,
    pub(super) omit_reason: Option<&'static str>,
    pub(super) prespecified_eval: Option<super::RocPrespecifiedCutpointEval>,
}

#[inline]
pub(super) fn orient_score(v: f64, lower_is_pos: bool) -> f64 {
    if lower_is_pos { if v == 0.0 { 0.0 } else { -v } } else { v }
}

pub(super) fn eval_oriented_roc(
    controls: &[f64],
    cases: &[f64],
    roc_spec: &RocSpec,
    confidence: ConfidenceLevel,
) -> Result<OrientedRocOutcome, StatsError> {
    let lower = matches!(roc_spec.abnormal_direction, RocAbnormalDirection::LowerIsPositive);
    let ctrl_eff: Vec<f64> = controls.iter().map(|&v| orient_score(v, lower)).collect();
    let case_eff: Vec<f64> = cases.iter().map(|&v| orient_score(v, lower)).collect();
    let apparent = matches!(roc_spec.evaluation_scope, Some(RocEvaluationScope::ApparentInSample));
    let emp = empirical_roc_and_placements(&ctrl_eff, &case_eff)?;
    let omit_reason = if apparent {
        Some("Undefined: apparent in-sample ROC (inferential SE, CI, and P omitted to avoid optimism bias)")
    } else if emp.all_constant {
        Some("Undefined: constant predictions (all scores identical)")
    } else {
        None
    };
    let (auc, n_controls, n_cases, mut optimal_cutoff, mut points, infer) = if omit_reason.is_some() {
        let prov = if apparent { RocEvaluationProvenance::ApparentInSample } else { RocEvaluationProvenance::ExternalIndependent };
        let rep = roc_curve_analysis_with_provenance(&ctrl_eff, &case_eff, roc_spec.ci_method, confidence, prov)?;
        (rep.auc, rep.n_controls, rep.n_cases, rep.optimal_cutoff, rep.points, None)
    } else {
        let r = roc_curve_analysis(&ctrl_eff, &case_eff, roc_spec.ci_method, confidence)?;
        (
            r.auc,
            r.n_controls,
            r.n_cases,
            r.optimal_cutoff,
            r.points,
            Some(RocInfer { se: r.se, ci: r.ci, p_val: r.p_value_vs_05, p_method: r.p_value_method }),
        )
    };
    optimal_cutoff.cutoff = orient_score(optimal_cutoff.cutoff, lower);
    for pt in &mut points {
        pt.cutoff = orient_score(pt.cutoff, lower);
    }
    let prespecified_eval = match roc_spec.prespecified_cutpoint {
        Some(c) => {
            let mut ev = evaluate_roc_prespecified_cutpoint(&ctrl_eff, &case_eff, orient_score(c, lower), confidence)?;
            ev.cutpoint = c;
            Some(ev)
        }
        None => None,
    };
    Ok(OrientedRocOutcome { auc, n_controls, n_cases, optimal_cutoff, points, infer, omit_reason, prespecified_eval })
}
