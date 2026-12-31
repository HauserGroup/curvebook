//! Model-specific residual builders and calibration-aware Shapiro–Wilk diagnostics (`SC-A5.1`).
//!
//! References:
//! - Royston, P. (1992). Approximating the Shapiro–Wilk W-test for non-normality.
//!   *Statistics and Computing*, 2(3), 117-119. `doi:10.1007/BF01891203`.
//! - Royston, P. (1995). Remark AS R94: A remark on Algorithm AS 181: The W-test for normality.
//!   *Journal of the Royal Statistical Society, Series C (Applied Statistics)*, 44(4), 547-551.
//!   `doi:10.2307/2986146`.
//! - Rochon, J., Gondan, M., & Kieser, M. (2012). To test or not to test: Preliminary assessment
//!   of normality when comparing two independent samples. *BMC Medical Research Methodology*, 12, 81.
//!   `doi:10.1186/1471-2288-12-81`.
//! - Kozak, M., & Piepho, H.-P. (2018). What's normal anyway? Residual plots are more telling than
//!   significance tests when checking ANOVA assumptions. *Journal of Agronomy and Crop Science*,
//!   204(1), 86-98. `doi:10.1111/jac.12220`.
//! - Pinheiro, J. C., & Bates, D. M. (2000). *Mixed-Effects Models in S and S-PLUS*. Springer.
//! - McCullagh, P., & Nelder, J. A. (1989). *Generalized Linear Models*, 2nd ed. Chapman & Hall.

use curvebook_doc::{ChecklistItem, ChecklistStatus, ResidualDefinition, ResidualKind, ResidualNormalityCalibration};
use curvebook_math::format_adaptive_scalar;

use crate::common::checklist_item;
use crate::error::StatsError;
use crate::primitives::normality::shapiro_wilk;

/// Zero-variance diagnostic omission message required by `SC-A5.1`.
pub const ZERO_RESIDUAL_VARIANCE_REASON: &str = "Zero residual variance: standardized residual / normality test not applicable";

/// Summary-only input omission message required by `SC-A5.1`.
pub const SUMMARY_ONLY_RESIDUALS_REASON: &str = "Raw observations unavailable (summary-only input)";

/// Model-appropriate residual vector paired with its [`ResidualDefinition`] and optional omission reason.
#[derive(Debug, Clone, PartialEq)]
pub struct ModelResiduals {
    /// Residual definition, numeric scale, model identity, and calibration regime.
    pub definition: ResidualDefinition,
    /// Computed finite residual values (empty when `omitted_reason` is `Some`).
    pub values: Vec<f64>,
    /// Explicit reason when model residuals cannot be computed or standardized.
    pub omitted_reason: Option<&'static str>,
}

impl ModelResiduals {
    /// Construct an omitted residual descriptor with no numeric values.
    #[must_use]
    pub fn omitted(kind: ResidualKind, model_label: impl Into<String>, reason: &'static str) -> Self {
        Self { definition: ResidualDefinition::new(kind, model_label), values: Vec::new(), omitted_reason: Some(reason) }
    }
}

/// Pooled within-group centered residuals `y_gj - y_bar_g` (or `ln(y_gj) - mean(ln y_g)` when `log_scale`).
///
/// Matches equal-variance Student *t*, lognormal *t*, and ordinary one-way/factorial ANOVA (`SC-A5.1`).
#[must_use]
pub fn pooled_group_residuals(groups: &[&[f64]], log_scale: bool, model_label: &str) -> ModelResiduals {
    let kind = if log_scale { ResidualKind::PooledLog } else { ResidualKind::PooledRaw };
    let mut values = Vec::new();
    for &g in groups {
        let transformed: Vec<f64> = if log_scale {
            if g.iter().any(|&v| !v.is_finite() || v <= 0.0) {
                return ModelResiduals::omitted(kind, model_label, "Non-positive or non-finite values prevent log-scale residuals");
            }
            g.iter().map(|&v| v.ln()).collect()
        } else {
            g.iter().copied().filter(|v| v.is_finite()).collect()
        };
        if transformed.is_empty() {
            continue;
        }
        let mean = transformed.iter().sum::<f64>() / (transformed.len() as f64);
        values.extend(transformed.into_iter().map(|v| v - mean));
    }
    ModelResiduals { definition: ResidualDefinition::new(kind, model_label), values, omitted_reason: None }
}

/// Within-group standardized residuals `(y_gj - y_bar_g) / s_g` (or log-scale when `log_scale`).
///
/// Preserves group-specific scale rather than pooling heteroscedastic raw residuals as i.i.d. (`SC-A5.1`).
#[must_use]
pub fn welch_group_standardized_residuals(groups: &[&[f64]], log_scale: bool, model_label: &str) -> ModelResiduals {
    let kind = if log_scale { ResidualKind::LogGroupStandardized } else { ResidualKind::GroupStandardized };
    let mut values = Vec::new();
    for &g in groups {
        let transformed: Vec<f64> = if log_scale {
            if g.iter().any(|&v| !v.is_finite() || v <= 0.0) {
                return ModelResiduals::omitted(kind, model_label, "Non-positive or non-finite values prevent log-scale standardized residuals");
            }
            g.iter().map(|&v| v.ln()).collect()
        } else {
            g.iter().copied().filter(|v| v.is_finite()).collect()
        };
        if transformed.len() < 2 {
            return ModelResiduals::omitted(kind, model_label, "Requires at least 2 finite observations per group for group SD standardization");
        }
        let n = transformed.len() as f64;
        let mean = transformed.iter().sum::<f64>() / n;
        let ss = transformed.iter().map(|&v| (v - mean) * (v - mean)).sum::<f64>();
        let sd = (ss / (n - 1.0)).sqrt();
        if !sd.is_finite() || sd <= 0.0 {
            return ModelResiduals::omitted(kind, model_label, ZERO_RESIDUAL_VARIANCE_REASON);
        }
        values.extend(transformed.into_iter().map(|v| (v - mean) / sd));
    }
    ModelResiduals { definition: ResidualDefinition::new(kind, model_label), values, omitted_reason: None }
}

/// Within-pair centered differences `d_i - d_bar` (or centered log-differences when `log_scale`).
///
/// Matches paired *t*-test and ratio paired *t*-test (`SC-A5.1`).
#[must_use]
pub fn paired_difference_residuals(diffs: &[f64], log_scale: bool, model_label: &str) -> ModelResiduals {
    let kind = if log_scale { ResidualKind::PairedCenteredLogDifference } else { ResidualKind::PairedCenteredDifference };
    let finite: Vec<f64> = diffs.iter().copied().filter(|v| v.is_finite()).collect();
    if finite.is_empty() {
        return ModelResiduals::omitted(kind, model_label, "Requires at least 3 residuals");
    }
    let mean = finite.iter().sum::<f64>() / (finite.len() as f64);
    let values = finite.into_iter().map(|v| v - mean).collect();
    ModelResiduals { definition: ResidualDefinition::new(kind, model_label), values, omitted_reason: None }
}

/// Subject-centered conditional residuals `y_ij - y_hat_ij_cond` for RM ANOVA and REML mixed-effects models.
///
/// Explicitly distinguished from [`marginal_residuals`] (`y_ij - X_ij * beta_hat`), which retain within-subject correlation.
#[must_use]
pub fn conditional_residuals(values: Vec<f64>, model_label: &str) -> ModelResiduals {
    ModelResiduals { definition: ResidualDefinition::new(ResidualKind::Conditional, model_label), values, omitted_reason: None }
}

/// Compute subject-centered conditional residuals `y_ij - y_bar_.j - y_bar_i. + y_bar_..` from complete finite blocks.
#[must_use]
pub fn rm_block_conditional_residuals(blocks: &[Vec<f64>], k_conds: usize, model_label: &str) -> ModelResiduals {
    if blocks.is_empty() || k_conds == 0 {
        return ModelResiduals::omitted(ResidualKind::Conditional, model_label, "Requires at least 3 residuals");
    }
    if blocks.iter().any(|b| b.len() != k_conds) {
        return ModelResiduals::omitted(
            ResidualKind::Conditional,
            model_label,
            "Ragged repeated-measures blocks prevent balanced conditional residuals",
        );
    }
    if blocks.iter().flatten().any(|v| !v.is_finite()) {
        return ModelResiduals::omitted(ResidualKind::Conditional, model_label, "Non-finite values prevent conditional residuals");
    }
    let mut values = Vec::with_capacity(blocks.len().saturating_mul(k_conds));
    let k = k_conds as f64;
    let nb = blocks.len() as f64;
    let col_means: Vec<f64> = (0..k_conds).map(|j| blocks.iter().map(|b| b[j]).sum::<f64>() / nb).collect();
    let grand = col_means.iter().sum::<f64>() / k;
    for b in blocks {
        let row_mean = b.iter().sum::<f64>() / k;
        for (j, &v) in b.iter().enumerate() {
            values.push(v - col_means[j] - row_mean + grand);
        }
    }
    conditional_residuals(values, model_label)
}

/// Marginal residuals `y_ij - X_ij * beta_hat` (retaining within-subject correlation; Pinheiro & Bates 2000).
#[must_use]
pub fn marginal_residuals(values: Vec<f64>, model_label: &str) -> ModelResiduals {
    ModelResiduals { definition: ResidualDefinition::new(ResidualKind::Marginal, model_label), values, omitted_reason: None }
}

/// Generalized linear model Pearson or signed deviance residuals (non-Gaussian; never Shapiro–Wilk tested).
#[must_use]
pub fn glm_residuals(kind: ResidualKind, values: Vec<f64>, model_label: &str) -> ModelResiduals {
    let effective = match kind {
        ResidualKind::GlmPearson | ResidualKind::GlmDeviance => kind,
        _ => ResidualKind::GlmDeviance,
    };
    ModelResiduals { definition: ResidualDefinition::new(effective, model_label), values, omitted_reason: None }
}

/// Build a diagnostics-only Shapiro–Wilk residual normality item (`SC-A5.1`).
///
/// Emits [`ChecklistStatus::Warn`] when a calibrated Gaussian check rejects normality (`DP5`), and
/// [`ChecklistStatus::Info`] otherwise (non-rejection, dependent RM/REML or heteroscedastic Welch
/// caveats, inapplicable non-Gaussian GLMs, or unavailable checks); never prescribes a test switch,
/// exclusion, or transformation (`SP3.3`, `SP7.3`).
#[must_use]
pub fn build_residual_normality_checklist(res: &ModelResiduals, alpha: f64) -> ChecklistItem {
    const NAME: &str = "Residual normality (Shapiro-Wilk)";
    if res.definition.calibration == ResidualNormalityCalibration::InapplicableNonGaussian {
        return checklist_item(NAME, ChecklistStatus::Info, Some(String::from("Not applicable")), res.definition.kind.calibration_caveat());
    }
    if let Some(reason) = res.omitted_reason {
        return checklist_item(NAME, ChecklistStatus::Info, Some(String::from("Omitted")), reason);
    }
    let n = res.values.len();
    if n < 3 {
        return checklist_item(NAME, ChecklistStatus::Info, Some(format!("n = {n}")), "Requires at least 3 residuals");
    }
    if n > 5000 {
        return checklist_item(
            NAME,
            ChecklistStatus::Info,
            Some(format!("n = {n}")),
            "Residual count exceeds Royston's Shapiro-Wilk range limit (5000); inspect the Normal Q-Q plot or D'Agostino-Pearson diagnostic instead.",
        );
    }
    match shapiro_wilk(&res.values, alpha) {
        Ok(sw) => {
            let (status, explanation) = match res.definition.calibration {
                ResidualNormalityCalibration::StandardGaussian => {
                    if sw.passed {
                        (ChecklistStatus::Info, format!("No violation detected by Shapiro-Wilk. {}", res.definition.kind.calibration_caveat()))
                    } else {
                        (
                            ChecklistStatus::Warn,
                            String::from(
                                "Diagnostics-only Shapiro-Wilk W (Royston 1992, 1995) suggests residuals may depart from Gaussian normality. Inspect the Normal Q-Q plot alongside this statistic.",
                            ),
                        )
                    }
                }
                _ => (ChecklistStatus::Info, res.definition.kind.calibration_caveat().to_owned()),
            };
            checklist_item(
                NAME,
                status,
                Some(format!(
                    "Shapiro-Wilk W = {:.4}, P = {} ({})",
                    sw.statistic,
                    format_adaptive_scalar(sw.p_value, 4),
                    res.definition.kind.label()
                )),
                explanation,
            )
        }
        Err(StatsError::ZeroVariance { .. }) => {
            checklist_item(NAME, ChecklistStatus::Info, Some(String::from("Zero variance")), ZERO_RESIDUAL_VARIANCE_REASON)
        }
        Err(err) => checklist_item(NAME, ChecklistStatus::Info, None, format!("Residual normality diagnostic unavailable: {err}.")),
    }
}

#[cfg(test)]
mod tests {
    use super::{
        build_residual_normality_checklist, paired_difference_residuals, pooled_group_residuals, rm_block_conditional_residuals,
        welch_group_standardized_residuals,
    };
    use curvebook_doc::ChecklistStatus;

    // oracle: exact analytical closed-form identity — centered group sums equal 0,
    // standardized group sample variances equal 1, and RM double-centered residuals sum to 0 per row and column.
    #[test]
    fn closed_form_residual_identities() {
        let g1 = [2.0, 4.0, 6.0];
        let g2 = [10.0, 20.0, 30.0];
        let raw = pooled_group_residuals(&[&g1, &g2], false, "Student t");
        assert!(raw.values[..3].iter().sum::<f64>().abs() < 1e-12);
        assert!(raw.values[3..].iter().sum::<f64>().abs() < 1e-12);

        let w = welch_group_standardized_residuals(&[&g1, &g2], false, "Welch t");
        let v1: f64 = w.values[..3].iter().map(|x| x * x).sum::<f64>() / 2.0;
        let v2: f64 = w.values[3..].iter().map(|x| x * x).sum::<f64>() / 2.0;
        assert!((v1 - 1.0).abs() < 1e-12 && (v2 - 1.0).abs() < 1e-12);

        let wl = welch_group_standardized_residuals(&[&g1, &g2], true, "Lognormal Welch t");
        assert_eq!(wl.definition.kind, curvebook_doc::ResidualKind::LogGroupStandardized);
        assert!((wl.values[..3].iter().map(|x| x * x).sum::<f64>() / 2.0 - 1.0).abs() < 1e-12);
        assert!(welch_group_standardized_residuals(&[&[0.0, 1.0, 2.0], &g2], true, "Lognormal Welch t").omitted_reason.is_some());

        // Non-normal residuals on calibrated Gaussian check must emit Warn without small-sample low-power caveat.
        let skewed = [0.0, 0.01, 0.02, 0.03, 0.04, 0.05, 0.06, 0.07, 10.0, 25.0];
        let raw_skew = pooled_group_residuals(&[&skewed], false, "Student t");
        let item = build_residual_normality_checklist(&raw_skew, 0.05);
        assert_eq!(item.status, ChecklistStatus::Warn, "rejected Shapiro-Wilk must not emit Info: {item:?}");
        assert!(!item.explanation.to_ascii_lowercase().contains("small sample"), "rejection must not show small-sample caveat: {}", item.explanation);

        let pd = paired_difference_residuals(&[1.0, 3.0, 5.0], false, "Paired t");
        assert!(pd.values.iter().sum::<f64>().abs() < 1e-12);

        let blocks = vec![vec![1.0, 3.0, 5.0], vec![10.0, 12.0, 15.0], vec![20.0, 22.0, 26.0]];
        let rm = rm_block_conditional_residuals(&blocks, 3, "RM ANOVA");
        for r in 0..3 {
            assert!(rm.values[r * 3..r * 3 + 3].iter().sum::<f64>().abs() < 1e-12);
        }
        for c in 0..3 {
            assert!((0..3).map(|r| rm.values[r * 3 + c]).sum::<f64>().abs() < 1e-12);
        }
        assert_eq!(build_residual_normality_checklist(&rm, 0.05).status, ChecklistStatus::Info);
        assert!(rm_block_conditional_residuals(&[vec![1.0, 2.0], vec![3.0, 4.0, 5.0]], 3, "RM").omitted_reason.is_some());
        assert!(rm_block_conditional_residuals(&[vec![1.0, f64::NAN, 3.0]], 3, "RM").omitted_reason.is_some());
        assert!(rm_block_conditional_residuals(&[vec![1.0, f64::INFINITY, 3.0]], 3, "RM").omitted_reason.is_some());
    }
}
