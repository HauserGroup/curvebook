//! Direction-aware and provenance-aware ROC execution helpers (`EW-A13`, `SC-A1.10`).

use curvebook_doc::{ResultTab, ResultTabKind, RocAbnormalDirection, RocEvaluationScope, RocSpec};
use curvebook_math::ConfidenceLevel;
use curvebook_stats_core::common::{build_tab, ci_cell, num_cell, text_cell};
use curvebook_stats_core::error::StatsError;

use super::{
    RocEvaluationProvenance, RocInferenceOmissionReason, RocOperatingPoint, RocPValueMethod, empirical_roc_and_placements,
    evaluate_roc_prespecified_cutpoint, roc_curve_analysis, roc_curve_analysis_with_provenance,
};

pub(super) struct RocInfer {
    pub(super) se: f64,
    pub(super) ci: (f64, f64),
    pub(super) p_val: f64,
    pub(super) p_method: RocPValueMethod,
}

#[derive(Clone, Copy)]
pub(super) struct OrientedPrespecifiedCutpointEval {
    pub(super) cutpoint: f64,
    pub(super) tp: usize,
    pub(super) fn_count: usize,
    pub(super) tn: usize,
    pub(super) fp: usize,
    pub(super) sensitivity: f64,
    pub(super) sensitivity_ci: Option<(f64, f64)>,
    pub(super) specificity: f64,
    pub(super) specificity_ci: Option<(f64, f64)>,
    pub(super) youden_j: f64,
    pub(super) ci_omitted_reason: Option<&'static str>,
}

pub(super) struct OrientedRocOutcome {
    pub(super) auc: f64,
    pub(super) n_controls: usize,
    pub(super) n_cases: usize,
    pub(super) optimal_cutoff: RocOperatingPoint,
    pub(super) points: Vec<RocOperatingPoint>,
    pub(super) infer: Option<RocInfer>,
    pub(super) omit_reason: Option<&'static str>,
    pub(super) prespecified_eval: Option<OrientedPrespecifiedCutpointEval>,
}

#[inline]
pub(super) fn orient_score(v: f64, lower_is_pos: bool) -> f64 {
    if lower_is_pos { if v == 0.0 { 0.0 } else { -v } } else { v }
}

const fn omission_sheet_reason(reason: RocInferenceOmissionReason) -> &'static str {
    match reason {
        RocInferenceOmissionReason::ApparentInSampleOptimism => {
            "Undefined: apparent in-sample ROC (inferential SE, CI, and P omitted to avoid optimism bias)"
        }
        RocInferenceOmissionReason::MissingProvenance => "Undefined: evaluation provenance unspecified (inferential SE, CI, and P omitted)",
        RocInferenceOmissionReason::ConstantPredictions => "Undefined: constant predictions (all scores identical)",
        RocInferenceOmissionReason::InsufficientGroupSize => {
            "Undefined: insufficient group size (fewer than 2 observations in a group; DeLong SE, CI, and P omitted)"
        }
        RocInferenceOmissionReason::PerfectSeparation => {
            "Undefined: perfect separation (nonparametric DeLong variance is zero; inferential SE, CI, and P omitted)"
        }
    }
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

    let (auc, n_controls, n_cases, mut optimal_cutoff, mut points, infer, omit_reason) = if let Some(scope) = roc_spec.evaluation_scope {
        let prov = match scope {
            RocEvaluationScope::ApparentInSample => RocEvaluationProvenance::ApparentInSample,
            RocEvaluationScope::ExternalValidation => RocEvaluationProvenance::ExternalIndependent,
        };
        let rep = roc_curve_analysis_with_provenance(&ctrl_eff, &case_eff, roc_spec.ci_method, confidence, prov)?;
        let infer = match (rep.se, rep.ci, rep.p_value_vs_05, rep.p_value_method) {
            (Some(se), Some(ci), Some(p_val), Some(p_method)) => Some(RocInfer { se, ci, p_val, p_method }),
            _ => None,
        };
        let omit_reason = rep.inference_omission.map(omission_sheet_reason);
        (rep.auc, rep.n_controls, rep.n_cases, rep.optimal_cutoff, rep.points, infer, omit_reason)
    } else {
        let emp = empirical_roc_and_placements(&ctrl_eff, &case_eff)?;
        if emp.all_constant {
            let rep = roc_curve_analysis_with_provenance(
                &ctrl_eff,
                &case_eff,
                roc_spec.ci_method,
                confidence,
                RocEvaluationProvenance::ExternalIndependent,
            )?;
            (rep.auc, rep.n_controls, rep.n_cases, rep.optimal_cutoff, rep.points, None, rep.inference_omission.map(omission_sheet_reason))
        } else {
            let r = roc_curve_analysis(&ctrl_eff, &case_eff, roc_spec.ci_method, confidence)?;
            (
                r.auc,
                r.n_controls,
                r.n_cases,
                r.optimal_cutoff,
                r.points,
                Some(RocInfer { se: r.se, ci: r.ci, p_val: r.p_value_vs_05, p_method: r.p_value_method }),
                None,
            )
        }
    };
    optimal_cutoff.cutoff = orient_score(optimal_cutoff.cutoff, lower);
    for pt in &mut points {
        pt.cutoff = orient_score(pt.cutoff, lower);
    }
    let prespecified_eval = match roc_spec.prespecified_cutpoint {
        Some(c) => {
            let ev = evaluate_roc_prespecified_cutpoint(&ctrl_eff, &case_eff, orient_score(c, lower), confidence)?;
            let (sensitivity_ci, specificity_ci, ci_omitted_reason) = if apparent {
                (None, None, Some("Undefined: apparent in-sample classification (Wilson CI omitted to avoid optimism bias)"))
            } else {
                (Some(ev.sensitivity_ci), Some(ev.specificity_ci), None)
            };
            Some(OrientedPrespecifiedCutpointEval {
                cutpoint: c,
                tp: ev.tp,
                fn_count: ev.fn_count,
                tn: ev.tn,
                fp: ev.fp,
                sensitivity: ev.sensitivity,
                sensitivity_ci,
                specificity: ev.specificity,
                specificity_ci,
                youden_j: ev.youden_j,
                ci_omitted_reason,
            })
        }
        None => None,
    };
    Ok(OrientedRocOutcome { auc, n_controls, n_cases, optimal_cutoff, points, infer, omit_reason, prespecified_eval })
}

pub(super) fn build_prespecified_cutpoint_tab(
    ev: &OrientedPrespecifiedCutpointEval,
    lower_is_pos: bool,
    confidence: ConfidenceLevel,
    cases_label: &str,
    controls_label: &str,
    n_cases: usize,
    n_controls: usize,
) -> ResultTab {
    let pct = confidence.percent();
    let op_str = if lower_is_pos { "<=" } else { ">=" };
    if let (Some(sens_ci), Some(spec_ci)) = (ev.sensitivity_ci, ev.specificity_ci) {
        let mut pre_tab = build_tab(
            "roc-prespecified-cutpoint",
            "Pre-specified cutpoint performance",
            ResultTabKind::MainSummary,
            vec![
                format!("Cutpoint ({op_str} positive)"),
                String::from("Sensitivity"),
                format!("Sensitivity {pct}% CI (Wilson)"),
                String::from("Specificity"),
                format!("Specificity {pct}% CI (Wilson)"),
                String::from("Youden J"),
                String::from("TP / Cases"),
                String::from("TN / Controls"),
            ],
            vec![format!("{cases_label} vs. {controls_label}")],
            vec![vec![
                num_cell(ev.cutpoint),
                num_cell(ev.sensitivity),
                ci_cell(sens_ci.0, sens_ci.1),
                num_cell(ev.specificity),
                ci_cell(spec_ci.0, spec_ci.1),
                num_cell(ev.youden_j),
                text_cell(format!("{} / {}", ev.tp, n_cases)),
                text_cell(format!("{} / {}", ev.tn, n_controls)),
            ]],
        );
        pre_tab.footnotes.push(format!(
            "Confirmatory classification at pre-specified cutpoint {op_str} {}; sensitivity and specificity confidence intervals use Wilson (1927) score bounds.",
            ev.cutpoint
        ));
        return pre_tab;
    }

    let reason = ev.ci_omitted_reason.unwrap_or("Undefined: apparent in-sample classification (Wilson CI omitted to avoid optimism bias)");
    let mut pre_tab = build_tab(
        "roc-prespecified-cutpoint",
        "Pre-specified cutpoint performance (apparent in-sample)",
        ResultTabKind::MainSummary,
        vec![
            format!("Cutpoint ({op_str} positive)"),
            String::from("Sensitivity (apparent)"),
            format!("Sensitivity {pct}% CI"),
            String::from("Specificity (apparent)"),
            format!("Specificity {pct}% CI"),
            String::from("Youden J (apparent)"),
            String::from("TP / Cases"),
            String::from("TN / Controls"),
        ],
        vec![format!("{cases_label} vs. {controls_label}")],
        vec![vec![
            num_cell(ev.cutpoint),
            num_cell(ev.sensitivity),
            text_cell(reason),
            num_cell(ev.specificity),
            text_cell(reason),
            num_cell(ev.youden_j),
            text_cell(format!("{} / {}", ev.tp, n_cases)),
            text_cell(format!("{} / {}", ev.tn, n_controls)),
        ]],
    );
    pre_tab.footnotes.push(format!(
        "Apparent (in-sample) classification at pre-specified cutpoint {op_str} {} (TP = {}, FN = {}, TN = {}, FP = {}); sensitivity and specificity reflect descriptive training-set performance and inferential Wilson confidence intervals are withheld to avoid optimism bias. Evaluate on an independent cohort for valid accuracy inference.",
        ev.cutpoint, ev.tp, ev.fn_count, ev.tn, ev.fp
    ));
    pre_tab
}
