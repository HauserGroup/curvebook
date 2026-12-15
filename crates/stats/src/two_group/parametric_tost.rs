//! Core TOST equivalence contrast evaluator (Schuirmann 1987; Lakens 2017; Goulet-Pelletier & Cousineau 2018; Caldwell 2022).

use curvebook_doc::{EquivalenceBoundsUnit, EquivalenceSpec};
use curvebook_math::dist::{nct_cdf, nct_sf, student_t_cdf, student_t_sf, student_t_two_sided_isf, student_t_two_sided_p};
use curvebook_math::{ConfidenceLevel, SafeClamp, noncentral_t_ci};

use super::{TostDecision, TostResult};
use crate::error::StatsError;

pub(super) fn validate_equivalence_spec(eq: &EquivalenceSpec, confidence: ConfidenceLevel) -> Result<f64, StatsError> {
    if !eq.lower.is_finite() {
        return Err(StatsError::InvalidParameter { name: "equivalence.lower", value: eq.lower });
    }
    if !eq.upper.is_finite() {
        return Err(StatsError::InvalidParameter { name: "equivalence.upper", value: eq.upper });
    }
    if eq.lower >= eq.upper {
        return Err(StatsError::InvalidParameter { name: "equivalence_bounds_order", value: eq.lower });
    }
    let alpha = confidence.alpha();
    if !alpha.is_finite() || alpha <= 0.0 || alpha >= 0.5 {
        return Err(StatsError::InvalidParameter { name: "equivalence_alpha", value: alpha });
    }
    Ok(alpha)
}

pub(super) struct TostContrastInput {
    pub(super) method_label: &'static str,
    pub(super) estimate: f64,
    pub(super) se: f64,
    pub(super) df: f64,
    pub(super) std_sd: f64,
    pub(super) std_sd_label: &'static str,
    pub(super) ncp_scale: f64,
}

pub(super) fn tost_from_contrast(input: TostContrastInput, eq: EquivalenceSpec, confidence: ConfidenceLevel) -> Result<TostResult, StatsError> {
    let TostContrastInput { method_label, estimate, se, df, std_sd, std_sd_label, ncp_scale } = input;
    let alpha = validate_equivalence_spec(&eq, confidence)?;
    if !estimate.is_finite() || !se.is_finite() || se <= 0.0 {
        return Err(StatsError::ZeroVariance { context: method_label });
    }
    if !df.is_finite() || df <= 0.0 {
        return Err(StatsError::InvalidParameter { name: "tost_df", value: df });
    }

    let (raw_lower, raw_upper, standardizing_sd, standardizing_sd_label) = match eq.unit {
        EquivalenceBoundsUnit::Raw => (eq.lower, eq.upper, None, None),
        EquivalenceBoundsUnit::Standardized => {
            if !std_sd.is_finite() || std_sd <= 0.0 {
                return Err(StatsError::ZeroVariance { context: "TOST standardized bounds" });
            }
            if !ncp_scale.is_finite() || ncp_scale <= 0.0 {
                return Err(StatsError::InvalidParameter { name: "tost_ncp_scale", value: ncp_scale });
            }
            (eq.lower * std_sd, eq.upper * std_sd, Some(std_sd), Some(std_sd_label))
        }
    };

    let t_lower = (estimate - raw_lower) / se;
    let t_upper = (estimate - raw_upper) / se;
    let nhst_t = estimate / se;
    let (p_lower, p_upper) = match eq.unit {
        EquivalenceBoundsUnit::Raw => (student_t_sf(t_lower, df)?.clamp_or_lo(0.0, 1.0), student_t_cdf(t_upper, df)?.clamp_or_lo(0.0, 1.0)),
        EquivalenceBoundsUnit::Standardized => {
            // Exact noncentral-t TOST for standardized Cohen's d margins (Steiger & Fouladi 1997;
            // Goulet-Pelletier & Cousineau 2018; Caldwell 2022): under H_0k: delta = d_k,
            // T = estimate / se ~ t(df, ncp = d_k * ncp_scale), accounting for sampling error in SD.
            let ncp_lower = eq.lower * ncp_scale;
            let ncp_upper = eq.upper * ncp_scale;
            (nct_sf(nhst_t, df, ncp_lower)?.clamp_or_lo(0.0, 1.0), nct_cdf(nhst_t, df, ncp_upper)?.clamp_or_lo(0.0, 1.0))
        }
    };
    let p_tost = p_lower.max(p_upper);

    let ci_percent = (1.0 - 2.0 * alpha) * 100.0;
    let ci_tost = match eq.unit {
        EquivalenceBoundsUnit::Raw => {
            let t_crit_tost = student_t_two_sided_isf(2.0 * alpha, df)?;
            (estimate - t_crit_tost * se, estimate + t_crit_tost * se)
        }
        EquivalenceBoundsUnit::Standardized => {
            if let Ok((ncp_lo, ncp_hi)) = noncentral_t_ci(nhst_t, df, ci_percent) {
                ((ncp_lo / ncp_scale) * std_sd, (ncp_hi / ncp_scale) * std_sd)
            } else {
                let t_crit_tost = student_t_two_sided_isf(2.0 * alpha, df)?;
                (estimate - t_crit_tost * se, estimate + t_crit_tost * se)
            }
        }
    };

    let nhst_p_two_sided = student_t_two_sided_p(nhst_t, df)?.clamp_or_lo(0.0, 1.0);

    let decision = if p_tost < alpha {
        TostDecision::Equivalent
    } else if ci_tost.1 <= raw_lower || ci_tost.0 >= raw_upper {
        TostDecision::NotEquivalent
    } else {
        TostDecision::Inconclusive
    };

    let bounds_reason = eq.reason.as_deref().map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned);

    Ok(TostResult {
        method_label,
        estimate,
        se,
        df,
        specified_bounds: (eq.lower, eq.upper),
        bounds_unit: eq.unit,
        bounds_reason,
        standardizing_sd,
        standardizing_sd_label,
        raw_bounds: (raw_lower, raw_upper),
        t_lower,
        p_lower,
        t_upper,
        p_upper,
        p_tost,
        alpha,
        ci_percent,
        ci_tost,
        nhst_p_two_sided,
        decision,
    })
}
