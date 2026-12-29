//! Executed method, estimator, fallback, runtime *P*-value algorithm, and CI-method
//! honesty checks (`CB-2034` class and `docs/pitfalls.md #10`).

use curvebook_doc::{
    AnalysisKind, ChecklistStatus, ClusterDistance, ContingencyMethod, CorrelationMethod, FitMethod, KMeansAlgorithm, LeveneCenter, MultivariateSpec,
    OneWayMethod, ResultCell, ResultSheet, RuntimePValueMethod, TwoGroupMethod,
};

use super::text::{affirms_any, affirms_word, mentions_any, normalize_text, parse_unsigned_after};
use crate::metamorphic::runner::CoherenceViolation;

/// Detected repeated-measures estimator that actually ran on `sheet`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ExecutedRmEstimator {
    None,
    ClassicalOls,
    CompoundSymmetryReml,
    Ar1Reml,
    UnstructuredReml,
    UnstructuredShrinkageFallback,
}

impl ExecutedRmEstimator {
    pub(super) const fn is_reml(self) -> bool {
        matches!(self, Self::CompoundSymmetryReml | Self::Ar1Reml | Self::UnstructuredReml)
    }
}

/// Detect the repeated-measures estimator that actually ran from `sheet.tabs`, `sheet.scalars`,
/// and `sheet.checklist` (portable across `2b4a344b1`, `bb86c83f5`, and `HEAD`).
#[must_use]
pub(super) fn detect_executed_rm_estimator(sheet: &ResultSheet) -> ExecutedRmEstimator {
    let has_est_diag = |needle: &str| {
        sheet
            .checklist
            .iter()
            .any(|c| c.assumption == "Repeated-measures estimator" && c.diagnostic_metric.as_deref().is_some_and(|m| m.contains(needle)))
    };
    let is_shrinkage_fallback = sheet.tabs.iter().any(|t| t.title.contains("Shrinkage Fallback") || t.title.contains("REML Not Fitted"))
        || sheet.scalars.iter().any(|sc| sc.key == "Mean diagonal variance (shrinkage fallback)" || sc.key == "Fallback denominator df")
        || has_est_diag("Shrinkage")
        || has_est_diag("shrinkage fallback")
        || has_est_diag("REML skipped");
    if is_shrinkage_fallback {
        return ExecutedRmEstimator::UnstructuredShrinkageFallback;
    }
    if sheet.tabs.iter().any(|t| matches!(t.id.as_str(), "ar1-reml" | "ar1-reml-covariance" | "ar1-reml-correlation")) || has_est_diag("AR(1)") {
        return ExecutedRmEstimator::Ar1Reml;
    }
    if sheet.tabs.iter().any(|t| matches!(t.id.as_str(), "unstructured-reml-covariance" | "unstructured-reml-correlation"))
        || has_est_diag("Unstructured")
    {
        return ExecutedRmEstimator::UnstructuredReml;
    }
    if sheet.tabs.iter().any(|t| t.id == "mixed-reml") || has_est_diag("Compound Symmetry") {
        return ExecutedRmEstimator::CompoundSymmetryReml;
    }
    if sheet.tabs.iter().any(|t| (t.id == "rm-one-way-anova" && !t.title.contains("REML")) || t.id == "rm-sphericity")
        || sheet.scalars.iter().any(|sc| sc.key == "Greenhouse-Geisser epsilon")
        || has_est_diag("Classical")
    {
        return ExecutedRmEstimator::ClassicalOls;
    }
    ExecutedRmEstimator::None
}

/// Check that an unstructured RM shrinkage fallback sheet does not contradict itself in its
/// checklist by claiming mixed-effects REML / Kenward-Roger / Satterthwaite df ran.
pub(super) fn check_rm_shrinkage_checklist_honesty(sheet: &ResultSheet, violations: &mut Vec<CoherenceViolation>) {
    if detect_executed_rm_estimator(sheet) != ExecutedRmEstimator::UnstructuredShrinkageFallback {
        return;
    }
    for item in &sheet.checklist {
        let norm = normalize_text(&item.explanation);
        if affirms_any(&norm, &["fitted mixed-effects reml", "with kenward-roger degrees of freedom", "with satterthwaite degrees of freedom"]) {
            violations.push(CoherenceViolation::new(
                "checklist_dishonest",
                format!(
                    "sheet `{}` used unstructured shrinkage fallback (REML skipped), but checklist `{}` claims REML / KR / Satterthwaite ran",
                    sheet.id.as_str(),
                    item.assumption
                ),
            ));
        }
    }
}

/// Run all executed-method and fallback honesty checks on a computed readable `ResultSheet`.
pub(super) fn check_executed_method_honesty(sheet: &ResultSheet, prose: &str, violations: &mut Vec<CoherenceViolation>) {
    check_runtime_p_value_method(sheet, prose, violations);
    check_rm_and_reml_honesty(sheet, prose, violations);
    check_ci_method_fallbacks(sheet, prose, violations);
    check_nonlinear_execution_honesty(sheet, prose, violations);
    check_test_family_honesty(sheet, prose, violations);
}

fn check_runtime_p_value_method(sheet: &ResultSheet, prose: &str, violations: &mut Vec<CoherenceViolation>) {
    let Some(method) = sheet.runtime_p_value_method() else {
        return;
    };
    let id = sheet.id.as_str();
    match method {
        RuntimePValueMethod::ExactConditionalPermutation
        | RuntimePValueMethod::ExactSignedRank
        | RuntimePValueMethod::ExactSmirnov
        | RuntimePValueMethod::ExactHypergeometric
        | RuntimePValueMethod::ExactMannWhitneyRank => {
            if affirms_any(
                prose,
                &[
                    "asymptotic normal p-value",
                    "asymptotic chi-square",
                    "asymptotic kolmogorov",
                    "asymptotic student-t",
                    "asymptotic mann-whitney",
                    "monte carlo permutation",
                    "satterthwaite student-t",
                ],
            ) {
                violations.push(CoherenceViolation::new(
                    "p_value_method_mismatch",
                    format!("sheet `{id}` ran {method:?} but methods report claims an asymptotic or Monte Carlo P-value method"),
                ));
            }
            if matches!(method, RuntimePValueMethod::ExactMannWhitneyRank)
                && affirms_any(prose, &["delong z-test", "hanley-mcneil z-test", "newcombe score test"])
            {
                violations.push(CoherenceViolation::new(
                    "p_value_method_mismatch",
                    format!("sheet `{id}` ran ExactMannWhitneyRank for ROC but methods report claims another AUC P-value test"),
                ));
            }
        }
        RuntimePValueMethod::ExactPermutation { evaluations } => {
            if affirms_any(prose, &["monte carlo", "asymptotic", "satterthwaite", "up to "]) {
                violations.push(CoherenceViolation::new(
                    "p_value_method_mismatch",
                    format!("sheet `{id}` ran ExactPermutation({evaluations}) but methods report claims Monte Carlo / asymptotic / unexecuted bound"),
                ));
            }
            check_permutation_count(id, prose, *evaluations, violations);
        }
        RuntimePValueMethod::MonteCarloPermutation { evaluations, seed } => {
            if affirms_any(prose, &["exact enumeration", "exact hypergeometric", "exact conditional permutation", "up to "]) {
                violations.push(CoherenceViolation::new(
                    "p_value_method_mismatch",
                    format!("sheet `{id}` ran MonteCarloPermutation({evaluations}) but methods report claims exact enumeration/hypergeometric"),
                ));
            }
            if !mentions_any(prose, &["monte carlo"]) {
                violations.push(CoherenceViolation::new(
                    "p_value_method_mismatch",
                    format!("sheet `{id}` ran MonteCarloPermutation({evaluations}) but methods report omits Monte Carlo disclosure"),
                ));
            }
            check_permutation_count(id, prose, *evaluations, violations);
            if let Some(expected_seed) = seed {
                check_seed_value(id, prose, *expected_seed, violations);
            }
        }
        RuntimePValueMethod::AsymptoticNormal
        | RuntimePValueMethod::AsymptoticChiSquare
        | RuntimePValueMethod::AsymptoticKolmogorov
        | RuntimePValueMethod::AsymptoticStudentT
        | RuntimePValueMethod::AsymptoticMannWhitneyRank => {
            if affirms_any(
                prose,
                &[
                    "exact conditional permutation",
                    "exact conditional hypergeometric",
                    "exact signed-rank",
                    "exact two-sample smirnov",
                    "exact hypergeometric",
                    "exact mann-whitney",
                    "exact enumeration",
                    "monte carlo permutation",
                ],
            ) {
                violations.push(CoherenceViolation::new(
                    "p_value_method_mismatch",
                    format!("sheet `{id}` ran {method:?} but methods report claims an exact or Monte Carlo P-value method"),
                ));
            }
            if matches!(method, RuntimePValueMethod::AsymptoticChiSquare)
                && matches!(&sheet.analysis.kind, AnalysisKind::Contingency(c) if c.method == ContingencyMethod::FisherExact)
                && !mentions_any(prose, &["chi-square", "chi square", "asymptotic"])
            {
                violations.push(CoherenceViolation::new(
                    "fallback_undisclosed",
                    format!("sheet `{id}` fell back from Fisher's exact to AsymptoticChiSquare without disclosing chi-square fallback"),
                ));
            }
        }
        RuntimePValueMethod::SatterthwaiteT => {
            if affirms_any(prose, &["permutation p value", "exact enumeration", "monte carlo permutation"]) {
                violations.push(CoherenceViolation::new(
                    "p_value_method_mismatch",
                    format!("sheet `{id}` ran SatterthwaiteT but methods report claims permutation P value"),
                ));
            }
        }
        RuntimePValueMethod::DeLongZ => {
            if affirms_any(prose, &["hanley-mcneil z-test", "newcombe score test", "mann-whitney rank test"]) {
                violations.push(CoherenceViolation::new(
                    "p_value_method_mismatch",
                    format!("sheet `{id}` ran DeLongZ but methods report names a different ROC P-value test"),
                ));
            }
        }
        RuntimePValueMethod::HanleyMcNeilZ => {
            if affirms_any(prose, &["delong z-test", "newcombe score test", "mann-whitney rank test"]) {
                violations.push(CoherenceViolation::new(
                    "p_value_method_mismatch",
                    format!("sheet `{id}` ran HanleyMcNeilZ but methods report names a different ROC P-value test"),
                ));
            }
        }
        RuntimePValueMethod::NewcombeScore => {
            if affirms_any(prose, &["delong z-test", "hanley-mcneil z-test", "mann-whitney rank test"]) {
                violations.push(CoherenceViolation::new(
                    "p_value_method_mismatch",
                    format!("sheet `{id}` ran NewcombeScore but methods report names a different ROC P-value test"),
                ));
            }
        }
        RuntimePValueMethod::MixedExactAndAsymptotic => {
            if affirms_any(prose, &["(exact permutation p values)", "(exact signed-rank p value)"]) && !mentions_any(prose, &["asymptotic"]) {
                violations.push(CoherenceViolation::new(
                    "p_value_method_mismatch",
                    format!("sheet `{id}` ran MixedExactAndAsymptotic but methods report claims only exact P values"),
                ));
            }
            if affirms_any(prose, &["asymptotic normal p-value approximation"]) && !mentions_any(prose, &["exact"]) {
                violations.push(CoherenceViolation::new(
                    "p_value_method_mismatch",
                    format!("sheet `{id}` ran MixedExactAndAsymptotic but methods report claims only asymptotic normal P values"),
                ));
            }
        }
    }
}

fn check_permutation_count(id: &str, prose: &str, expected: u64, violations: &mut Vec<CoherenceViolation>) {
    for (prefix, marker) in
        [("all ", " group splits"), ("(", " draws"), ("; ", " seeded monte carlo permutations"), (" ", " monte carlo permutations")]
    {
        for (pos, val) in parse_unsigned_after(prose, prefix) {
            let tail = prose.get(pos..).unwrap_or("");
            let expected_phrase = format!("{prefix}{val}{marker}");
            if tail.starts_with(&expected_phrase) && (val as u64) != expected {
                violations.push(CoherenceViolation::new(
                    "permutation_count_mismatch",
                    format!("sheet `{id}` executed {expected} permutation evaluations but methods report states `{val}`"),
                ));
            }
        }
    }
}

fn check_seed_value(id: &str, prose: &str, expected_seed: u64, violations: &mut Vec<CoherenceViolation>) {
    for prefix in ["seed = ", "seed "] {
        for (_, val) in parse_unsigned_after(prose, prefix) {
            if (val as u64) != expected_seed {
                violations.push(CoherenceViolation::new(
                    "seed_mismatch",
                    format!("sheet `{id}` executed seed {expected_seed} but methods report states seed `{val}`"),
                ));
            }
        }
    }
}

fn check_rm_and_reml_honesty(sheet: &ResultSheet, prose: &str, violations: &mut Vec<CoherenceViolation>) {
    let est = detect_executed_rm_estimator(sheet);
    let id = sheet.id.as_str();
    if est.is_reml() {
        if !mentions_any(prose, &["reml", "mixed-effects", "mixed effects", "restricted maximum likelihood"]) {
            violations.push(CoherenceViolation::new(
                "estimator_mismatch",
                format!("sheet `{id}` executed {est:?} but methods report omits REML / mixed-effects disclosure"),
            ));
        }
        if affirms_any(prose, &["classical balanced repeated-measures", "classical repeated-measures one-way anova"]) {
            violations.push(CoherenceViolation::new(
                "estimator_mismatch",
                format!("sheet `{id}` executed {est:?} but methods report claims classical balanced RM ANOVA"),
            ));
        }
        // CB-2034: REML always tests Type III (marginal) fixed effects, never Type I (sequential).
        if matches!(sheet.analysis.kind, AnalysisKind::FactorialAnova(_))
            && affirms_any(prose, &["type i (sequential)", "type i sums of squares", "sequential sums of squares"])
        {
            violations.push(CoherenceViolation::new(
                "estimator_mismatch",
                format!("sheet `{id}` executed {est:?} (marginal/Type III tests) but methods report claims Type I (sequential) sums of squares"),
            ));
        }
        match est {
            ExecutedRmEstimator::Ar1Reml => {
                if !mentions_any(prose, &["ar(1)", "autoregressive"]) {
                    violations.push(CoherenceViolation::new(
                        "estimator_mismatch",
                        format!("sheet `{id}` executed AR(1) REML but methods report does not mention AR(1)/autoregressive covariance"),
                    ));
                }
                if affirms_any(prose, &["unstructured residual covariance", "compound-symmetry mixed-effects"]) {
                    violations.push(CoherenceViolation::new(
                        "estimator_mismatch",
                        format!("sheet `{id}` executed AR(1) REML but methods report names unstructured or compound-symmetry covariance"),
                    ));
                }
            }
            ExecutedRmEstimator::UnstructuredReml => {
                if !mentions_any(prose, &["unstructured"]) {
                    violations.push(CoherenceViolation::new(
                        "estimator_mismatch",
                        format!("sheet `{id}` executed unstructured REML but methods report does not mention unstructured covariance"),
                    ));
                }
                if affirms_any(prose, &["ar(1)", "compound-symmetry mixed-effects"]) {
                    violations.push(CoherenceViolation::new(
                        "estimator_mismatch",
                        format!("sheet `{id}` executed unstructured REML but methods report names AR(1) or compound-symmetry covariance"),
                    ));
                }
            }
            ExecutedRmEstimator::CompoundSymmetryReml => {
                if affirms_any(prose, &["ar(1) residual covariance", "unstructured residual covariance"]) {
                    violations.push(CoherenceViolation::new(
                        "estimator_mismatch",
                        format!("sheet `{id}` executed compound-symmetry REML but methods report names AR(1) or unstructured covariance"),
                    ));
                }
            }
            ExecutedRmEstimator::None | ExecutedRmEstimator::ClassicalOls | ExecutedRmEstimator::UnstructuredShrinkageFallback => {}
        }
    } else if est == ExecutedRmEstimator::UnstructuredShrinkageFallback {
        if affirms_any(
            prose,
            &["cholesky-parameterized unstructured", "cholesky reml", "fitted mixed-effects reml", "with kenward-roger", "with satterthwaite"],
        ) {
            violations.push(CoherenceViolation::new(
                "estimator_mismatch",
                format!(
                    "sheet `{id}` ran unstructured shrinkage fallback (REML skipped), but methods report claims Cholesky REML or KR/Satterthwaite df"
                ),
            ));
        }
        if !mentions_any(prose, &["shrinkage", "fallback", "reml skipped", "reml was skipped", "reml did not run"]) {
            violations.push(CoherenceViolation::new(
                "fallback_undisclosed",
                format!("sheet `{id}` ran unstructured shrinkage fallback (REML skipped), but methods report does not disclose the fallback"),
            ));
        }
    } else if est == ExecutedRmEstimator::ClassicalOls
        && affirms_any(
            prose,
            &[
                "mixed-effects reml",
                "mixed-effects restricted maximum likelihood",
                "compound-symmetry mixed-effects",
                "ar(1) residual covariance",
                "unstructured residual covariance",
            ],
        )
    {
        violations.push(CoherenceViolation::new(
            "estimator_mismatch",
            format!("sheet `{id}` executed classical balanced RM ANOVA but methods report claims mixed-effects REML"),
        ));
    }

    if sheet.tabs.iter().any(|t| t.id == "run-blocked-contrasts") && !mentions_any(prose, &["reference condition", "within-run"]) {
        violations.push(CoherenceViolation::new(
            "estimator_mismatch",
            format!("sheet `{id}` executed run-blocked contrasts against a reference condition but methods report omits that restriction"),
        ));
    }
}

fn tab_first_row_text<'a>(sheet: &'a ResultSheet, tab_id: &str, header: &str) -> Option<&'a str> {
    let tab = sheet.tabs.iter().find(|t| t.id == tab_id)?;
    let col = tab.column_headers.iter().position(|h| h == header)?;
    match tab.rows.first()?.get(col) {
        Some(ResultCell::Text(s)) if !s.trim().is_empty() => Some(s.trim()),
        _ => None,
    }
}

fn check_ci_method_fallbacks(sheet: &ResultSheet, prose: &str, violations: &mut Vec<CoherenceViolation>) {
    let id = sheet.id.as_str();

    // 1. ROC AUC CI method (`roc-summary` tab).
    if let Some(ci_method) = tab_first_row_text(sheet, "roc-summary", "CI method") {
        let lower = normalize_text(ci_method);
        if lower.contains("wilson") {
            if !mentions_any(prose, &["wilson"]) {
                violations.push(CoherenceViolation::new(
                    "ci_method_mismatch",
                    format!("sheet `{id}` roc-summary recorded Wilson score CI fallback but methods report omits Wilson"),
                ));
            }
            if affirms_any(prose, &["via delong", "via hanley-mcneil", "via newcombe"]) {
                violations.push(CoherenceViolation::new(
                    "ci_method_mismatch",
                    format!("sheet `{id}` roc-summary recorded Wilson score CI fallback but methods report claims DeLong/Hanley-McNeil/Newcombe"),
                ));
            }
        } else if lower.contains("delong") {
            if affirms_any(prose, &["via wilson", "via hanley-mcneil", "via newcombe"]) {
                violations.push(CoherenceViolation::new(
                    "ci_method_mismatch",
                    format!("sheet `{id}` roc-summary recorded DeLong CI but methods report claims another AUC CI method"),
                ));
            }
        } else if lower.contains("hanley") {
            if affirms_any(prose, &["via wilson", "via delong", "via newcombe"]) {
                violations.push(CoherenceViolation::new(
                    "ci_method_mismatch",
                    format!("sheet `{id}` roc-summary recorded Hanley-McNeil CI but methods report claims another AUC CI method"),
                ));
            }
        } else if lower.contains("newcombe") && affirms_any(prose, &["via wilson", "via delong", "via hanley-mcneil"]) {
            violations.push(CoherenceViolation::new(
                "ci_method_mismatch",
                format!("sheet `{id}` roc-summary recorded Newcombe CI but methods report claims another AUC CI method"),
            ));
        }
    }

    // 2. Cox PH CI fallback (`cox-beta-cis`).
    if let Some(ci_method) = tab_first_row_text(sheet, "cox-beta-cis", "CI method") {
        let lower = normalize_text(ci_method);
        if lower == "wald"
            && affirms_any(prose, &["used asymmetrical profile partial likelihood", "profile-likelihood confidence intervals were computed"])
        {
            violations.push(CoherenceViolation::new(
                "ci_method_mismatch",
                format!("sheet `{id}` cox-beta-cis fell back to Wald CIs but methods report claims profile partial likelihood CIs"),
            ));
        }
    }

    // 3. GLM CI fallback (`glm-logistic-ratios` / `glm-poisson-ratios` / `glm-negbin-ratios`).
    for tab_id in ["glm-logistic-ratios", "glm-poisson-ratios", "glm-negbin-ratios"] {
        if let Some(ci_method) = tab_first_row_text(sheet, tab_id, "CI method") {
            let lower = normalize_text(ci_method);
            if lower == "wald" && affirms_any(prose, &["used venzon-moolgavkar profile likelihood"]) {
                violations.push(CoherenceViolation::new(
                    "ci_method_mismatch",
                    format!("sheet `{id}` {tab_id} recorded Wald CIs but methods report claims profile likelihood CIs"),
                ));
            } else if lower.contains("profile") && affirms_any(prose, &["used asymptotic wald intervals"]) {
                violations.push(CoherenceViolation::new(
                    "ci_method_mismatch",
                    format!("sheet `{id}` {tab_id} recorded Profile likelihood CIs but methods report claims Wald CIs"),
                ));
            }
        }
    }

    // 4. Contingency diagnostic proportion CIs (`contingency-ratios`).
    if let Some(tab) = sheet.tabs.iter().find(|t| t.id == "contingency-ratios") {
        let labels_joined = normalize_text(&tab.row_labels.join(" "));
        if labels_joined.contains("clopper-pearson") && affirms_any(prose, &["with wilson score intervals"]) {
            violations.push(CoherenceViolation::new(
                "ci_method_mismatch",
                format!("sheet `{id}` contingency-ratios used Clopper-Pearson CIs but methods report claims Wilson score intervals"),
            ));
        } else if labels_joined.contains("wilson")
            && !labels_joined.contains("clopper-pearson")
            && affirms_any(prose, &["with exact clopper-pearson"])
        {
            violations.push(CoherenceViolation::new(
                "ci_method_mismatch",
                format!("sheet `{id}` contingency-ratios used Wilson CIs but methods report claims Clopper-Pearson intervals"),
            ));
        }
    }

    // 5. Curve parameter contrast CIs (`curve_parameter_contrasts`).
    if sheet.tabs.iter().any(|t| t.id == "curve_parameter_contrasts") {
        let prof = sheet.lookup_scalar("contrast_profile_ci_count", None).unwrap_or(0.0).round() as usize;
        let wald = sheet.lookup_scalar("contrast_wald_ci_count", None).unwrap_or(0.0).round() as usize;
        let omit = sheet.lookup_scalar("contrast_omitted_ci_count", None).unwrap_or(0.0).round() as usize;
        if prof == 0 && wald > 0 && !mentions_any(prose, &["wald"]) {
            violations.push(CoherenceViolation::new(
                "ci_method_mismatch",
                format!("sheet `{id}` curve_parameter_contrasts used Wald CIs ({wald}) with 0 profile CIs, but methods report omits Wald"),
            ));
        }
        if prof == 0 && wald == 0 && omit > 0 && !mentions_any(prose, &["omitted"]) {
            violations.push(CoherenceViolation::new(
                "ci_method_mismatch",
                format!("sheet `{id}` curve_parameter_contrasts omitted all CIs ({omit}), but methods report does not disclose omission"),
            ));
        }
    }
}

fn check_nonlinear_execution_honesty(sheet: &ResultSheet, prose: &str, violations: &mut Vec<CoherenceViolation>) {
    let AnalysisKind::NonlinearRegression(nl) = &sheet.analysis.kind else {
        return;
    };
    if nl.plot_distribution.is_some() {
        return;
    }
    let id = sheet.id.as_str();

    if nl.plot_function_only {
        if affirms_any(prose, &["parameters were estimated by", "levenberg-marquardt", "cauchy-loss irls"]) {
            violations.push(CoherenceViolation::new(
                "estimator_mismatch",
                format!("sheet `{id}` ran plot_function_only (no fitting) but methods report claims parameter estimation"),
            ));
        }
        return;
    }

    if nl.method == FitMethod::RobustCauchy {
        if !mentions_any(prose, &["robust", "cauchy"]) {
            violations.push(CoherenceViolation::new(
                "estimator_mismatch",
                format!("sheet `{id}` ran RobustCauchy but methods report does not mention robust/Cauchy regression"),
            ));
        }
        if affirms_any(
            prose,
            &[
                "computed by venzon-moolgavkar profile-likelihood",
                "computed from the jacobian covariance matrix",
                "compared the primary model against",
            ],
        ) {
            violations.push(CoherenceViolation::new(
                "estimator_mismatch",
                format!("sheet `{id}` ran RobustCauchy (no LS CIs or model comparison) but methods report claims LS CIs or model comparison"),
            ));
        }
    }

    let withheld_irls = sheet
        .checklist
        .iter()
        .any(|c| c.diagnostic_metric.as_deref().is_some_and(|m| matches!(m, "WithheldInPredictedYIrls" | "NotApplicableInPredictedYIrls")));
    if withheld_irls && !mentions_any(prose, &["withheld", "not applicable", "does not maximize"]) {
        violations.push(CoherenceViolation::new(
            "fallback_undisclosed",
            format!("sheet `{id}` withheld likelihood criteria under Predicted-Y IRLS but methods report does not disclose this"),
        ));
    }

    let not_nested = sheet.checklist.iter().any(|c| c.assumption == "Model comparison nesting" && c.status == ChecklistStatus::Violated);
    if not_nested {
        if !mentions_any(prose, &["not nested", "not applicable", "notnested"]) {
            violations.push(CoherenceViolation::new(
                "fallback_undisclosed",
                format!("sheet `{id}` marked model comparison NotNested but methods report omits non-nested disclosure"),
            ));
        }
        if affirms_any(prose, &["using the extra-sum-of-squares f-test", "using the likelihood-ratio test"]) {
            violations.push(CoherenceViolation::new(
                "estimator_mismatch",
                format!("sheet `{id}` marked model comparison NotNested but methods report claims nested F/LRT ran"),
            ));
        }
    }

    let well_defined_only = sheet.tabs.iter().any(|t| t.id == "model_comparison_well_defined");
    if well_defined_only && !mentions_any(prose, &["well-defined fit"]) {
        violations.push(CoherenceViolation::new(
            "fallback_undisclosed",
            format!("sheet `{id}` selected model via well-defined fit pre-check but methods report omits this override"),
        ));
    }
}

fn check_test_family_honesty(sheet: &ResultSheet, prose: &str, violations: &mut Vec<CoherenceViolation>) {
    let id = sheet.id.as_str();
    match &sheet.analysis.kind {
        AnalysisKind::OneWayAnova(spec) => check_one_way_test_family(id, spec.method, prose, violations),
        AnalysisKind::TwoGroupComparison(spec) => check_two_group_test_family(id, spec.method, prose, violations),
        AnalysisKind::MultipleRowTTests(_) => check_multiple_row_test_family(sheet, prose, violations),
        AnalysisKind::LinearRegression(spec) => {
            if spec.deming_model_ii {
                if !mentions_any(prose, &["deming"]) {
                    violations
                        .push(CoherenceViolation::new("estimator_mismatch", format!("sheet `{id}` ran Deming regression but prose omits Deming")));
                }
                if affirms_any(prose, &["ordinary least-squares simple linear regression"]) {
                    violations.push(CoherenceViolation::new(
                        "estimator_mismatch",
                        format!("sheet `{id}` ran Deming regression but prose claims OLS simple linear regression"),
                    ));
                }
            } else if affirms_any(prose, &["deming linear regression"]) {
                violations.push(CoherenceViolation::new(
                    "estimator_mismatch",
                    format!("sheet `{id}` ran OLS linear regression but prose claims Deming regression"),
                ));
            }
        }
        AnalysisKind::NestedComparison(spec) => {
            if spec.two_group_t_test && affirms_any(prose, &["nested hierarchical one-way anova"]) {
                violations.push(CoherenceViolation::new(
                    "estimator_mismatch",
                    format!("sheet `{id}` ran nested t-test but prose claims nested one-way ANOVA"),
                ));
            } else if !spec.two_group_t_test && affirms_any(prose, &["nested hierarchical t-test"]) {
                violations.push(CoherenceViolation::new(
                    "estimator_mismatch",
                    format!("sheet `{id}` ran nested one-way ANOVA but prose claims nested t-test"),
                ));
            }
        }
        AnalysisKind::LeveneTest(spec) => match spec.center {
            LeveneCenter::Median if affirms_any(prose, &["levene's test"]) => {
                violations.push(CoherenceViolation::new(
                    "estimator_mismatch",
                    format!("sheet `{id}` ran median-centered Brown-Forsythe test but prose claims mean-centered Levene's test"),
                ));
            }
            LeveneCenter::Mean if affirms_any(prose, &["brown-forsythe test"]) => {
                violations.push(CoherenceViolation::new(
                    "estimator_mismatch",
                    format!("sheet `{id}` ran mean-centered Levene's test but prose claims Brown-Forsythe test"),
                ));
            }
            _ => {}
        },
        AnalysisKind::Multivariate(mv) => check_multivariate_honesty(sheet, mv, prose, violations),
        AnalysisKind::FrequencyDistribution(_) => check_frequency_fallback_honesty(sheet, prose, violations),
        AnalysisKind::DescriptiveStats(_) => check_descriptive_honesty(sheet, prose, violations),
        AnalysisKind::CompetingRisks(_) if !sheet.tabs.iter().any(|t| t.id == "cr-gray-test") && affirms_any(prose, &["gray's k-sample"]) => {
            violations.push(CoherenceViolation::new(
                "estimator_mismatch",
                format!("sheet `{id}` analyzed a single cohort without Gray's test, but methods report claims Gray's K-sample test ran"),
            ));
        }
        _ => {}
    }
}

fn check_one_way_test_family(id: &str, method: OneWayMethod, prose: &str, violations: &mut Vec<CoherenceViolation>) {
    let (required_groups, forbidden): (&[&[&str]], &[&str]) = match method {
        OneWayMethod::OrdinaryAnova => (&[&["ordinary one-way anova"]], &["welch's heteroscedastic", "kruskal-wallis", "friedman", "trimmed"]),
        OneWayMethod::WelchAnova => (&[&["welch"]], &["ordinary one-way anova assuming homogeneous", "kruskal-wallis", "friedman"]),
        OneWayMethod::BrownForsytheAndWelch => {
            (&[&["welch"], &["brown-forsythe"]], &["ordinary one-way anova assuming homogeneous", "kruskal-wallis", "friedman"])
        }
        OneWayMethod::KruskalWallis => (&[&["kruskal-wallis"]], &["ordinary one-way anova", "welch's heteroscedastic", "friedman"]),
        OneWayMethod::Friedman => (&[&["friedman"]], &["ordinary one-way anova", "welch's heteroscedastic", "kruskal-wallis"]),
        OneWayMethod::LognormalOrdinary => (
            &[&["ordinary one-way anova"], &["logarithm", "lognormal", "log-transformed"]],
            &["welch's heteroscedastic", "kruskal-wallis", "friedman"],
        ),
        OneWayMethod::LognormalWelch => {
            (&[&["welch"], &["logarithm", "lognormal", "log-transformed"]], &["ordinary one-way anova", "kruskal-wallis", "friedman"])
        }
        OneWayMethod::LognormalWelchBf => (
            &[&["welch"], &["brown-forsythe"], &["logarithm", "lognormal", "log-transformed"]],
            &["ordinary one-way anova", "kruskal-wallis", "friedman"],
        ),
        OneWayMethod::RepeatedMeasures { .. } => {
            (&[&["matched", "repeated-measures", "mixed-effects"]], &["kruskal-wallis", "friedman", "welch's heteroscedastic"])
        }
        OneWayMethod::LognormalRepeatedMeasures { .. } => {
            (&[&["logarithm", "lognormal", "log-transformed"]], &["kruskal-wallis", "friedman", "welch's heteroscedastic"])
        }
        OneWayMethod::TrimmedMeansAnova => (&[&["trimmed"]], &["ordinary one-way anova", "kruskal-wallis", "friedman"]),
    };
    for &group in required_groups {
        if !mentions_any(prose, group) {
            violations.push(CoherenceViolation::new(
                "estimator_mismatch",
                format!("sheet `{id}` ran OneWayMethod::{method:?} but methods report omits expected term (one of {group:?})"),
            ));
        }
    }
    for &bad in forbidden {
        if affirms_any(prose, &[bad]) {
            violations.push(CoherenceViolation::new(
                "estimator_mismatch",
                format!("sheet `{id}` ran OneWayMethod::{method:?} but methods report affirmatively claims `{bad}`"),
            ));
        }
    }
}

fn check_two_group_test_family(id: &str, method: TwoGroupMethod, prose: &str, violations: &mut Vec<CoherenceViolation>) {
    let (required_groups, forbidden): (&[&[&str]], &[&str]) = match method {
        TwoGroupMethod::UnpairedT => {
            (&[&["student's t-test", "unpaired"]], &["welch's unequal-variance", "mann-whitney", "wilcoxon", "kolmogorov-smirnov", "brunner-munzel"])
        }
        TwoGroupMethod::WelchT => {
            (&[&["welch"]], &["assuming equal population variances", "mann-whitney", "wilcoxon", "kolmogorov-smirnov", "brunner-munzel"])
        }
        TwoGroupMethod::PairedT => (&[&["paired"]], &["unpaired student's t-test", "welch's unequal-variance", "mann-whitney", "wilcoxon"]),
        TwoGroupMethod::RatioPairedT => (&[&["ratio paired", "paired ratio"]], &["unpaired", "mann-whitney", "wilcoxon"]),
        TwoGroupMethod::LognormalUnpairedT => (&[&["lognormal", "logarithm"]], &["welch", "mann-whitney", "wilcoxon"]),
        TwoGroupMethod::LognormalWelchT => (&[&["welch"], &["lognormal", "logarithm"]], &["mann-whitney", "wilcoxon"]),
        TwoGroupMethod::MannWhitneyU => (&[&["mann-whitney"]], &["student's t-test", "welch's unequal-variance", "wilcoxon"]),
        TwoGroupMethod::BrunnerMunzel => (&[&["brunner-munzel"]], &["student's t-test", "mann-whitney", "wilcoxon"]),
        TwoGroupMethod::WilcoxonSignedRank => (&[&["wilcoxon"]], &["mann-whitney", "student's t-test", "welch's unequal-variance"]),
        TwoGroupMethod::KolmogorovSmirnov => (&[&["kolmogorov-smirnov"]], &["student's t-test", "mann-whitney", "wilcoxon"]),
        TwoGroupMethod::OneSampleT { .. } => (&[&["one-sample"]], &["mann-whitney", "wilcoxon", "paired sign test"]),
        TwoGroupMethod::OneSampleWilcoxon { .. } => (&[&["one-sample"], &["wilcoxon"]], &["one-sample student's t-test", "mann-whitney"]),
        TwoGroupMethod::PairedSignTest => (&[&["sign test"]], &["student's t-test", "mann-whitney", "wilcoxon"]),
        TwoGroupMethod::OneSampleRatioT { .. } => (&[&["one-sample"], &["ratio"]], &["one-sample wilcoxon", "mann-whitney"]),
        TwoGroupMethod::ShiftFunction => (&[&["shift function", "decile"]], &["student's t-test", "mann-whitney", "wilcoxon"]),
        TwoGroupMethod::YuenT => (&[&["yuen", "trimmed"]], &["paired yuen", "mann-whitney", "wilcoxon"]),
        TwoGroupMethod::PairedYuenT => (&[&["yuen", "trimmed"], &["paired"]], &["yuen's unpaired", "mann-whitney", "wilcoxon"]),
    };
    for &group in required_groups {
        if !mentions_any(prose, group) {
            violations.push(CoherenceViolation::new(
                "estimator_mismatch",
                format!("sheet `{id}` ran TwoGroupMethod::{method:?} but methods report omits expected term (one of {group:?})"),
            ));
        }
    }
    for &bad in forbidden {
        if affirms_any(prose, &[bad]) {
            violations.push(CoherenceViolation::new(
                "estimator_mismatch",
                format!("sheet `{id}` ran TwoGroupMethod::{method:?} but methods report affirmatively claims `{bad}`"),
            ));
        }
    }
}

fn check_multiple_row_test_family(sheet: &ResultSheet, prose: &str, violations: &mut Vec<CoherenceViolation>) {
    let Some(summary) = sheet.tabs.iter().find(|t| t.id == "multiple-row-summary") else {
        return;
    };
    let Some(row_idx) = summary.row_labels.iter().position(|l| l == "Test family") else {
        return;
    };
    let Some(ResultCell::Text(family_raw)) = summary.rows.get(row_idx).and_then(|r| r.first()) else {
        return;
    };
    let family = normalize_text(family_raw);
    let id = sheet.id.as_str();
    if family.contains("wilcoxon") && !mentions_any(prose, &["wilcoxon"]) {
        violations.push(CoherenceViolation::new("estimator_mismatch", format!("sheet `{id}` ran Wilcoxon row tests but prose omits Wilcoxon")));
    } else if family.contains("mann-whitney") && !mentions_any(prose, &["mann-whitney"]) {
        violations
            .push(CoherenceViolation::new("estimator_mismatch", format!("sheet `{id}` ran Mann-Whitney row tests but prose omits Mann-Whitney")));
    } else if family.contains("ratio paired") && !mentions_any(prose, &["ratio paired"]) {
        violations
            .push(CoherenceViolation::new("estimator_mismatch", format!("sheet `{id}` ran ratio paired row tests but prose omits ratio paired")));
    } else if family.contains("welch") && !mentions_any(prose, &["welch"]) {
        violations.push(CoherenceViolation::new("estimator_mismatch", format!("sheet `{id}` ran Welch row tests but prose omits Welch")));
    } else if family.contains("unpaired student") && affirms_any(prose, &["welch's unpaired", "mann-whitney", "wilcoxon"]) {
        violations
            .push(CoherenceViolation::new("estimator_mismatch", format!("sheet `{id}` ran Student unpaired row tests but prose claims Welch/rank")));
    }
}

fn check_multivariate_honesty(sheet: &ResultSheet, mv: &MultivariateSpec, prose: &str, violations: &mut Vec<CoherenceViolation>) {
    let id = sheet.id.as_str();
    match mv {
        MultivariateSpec::CorrelationMatrix { spearman_rank, method } => {
            let resolved = CorrelationMethod::resolve(*spearman_rank, *method);
            match resolved {
                CorrelationMethod::Pearson => {
                    if !affirms_word(prose, "pearson") || affirms_word(prose, "spearman") || affirms_word(prose, "kendall") {
                        violations.push(CoherenceViolation::new(
                            "estimator_mismatch",
                            format!("sheet `{id}` ran Pearson correlation matrix but methods report contradicts it"),
                        ));
                    }
                }
                CorrelationMethod::Spearman => {
                    if !affirms_word(prose, "spearman") || affirms_word(prose, "pearson") || affirms_word(prose, "kendall") {
                        violations.push(CoherenceViolation::new(
                            "estimator_mismatch",
                            format!("sheet `{id}` ran Spearman correlation matrix but methods report contradicts it"),
                        ));
                    }
                }
                CorrelationMethod::KendallTauB => {
                    if !affirms_word(prose, "kendall") || affirms_word(prose, "pearson") || affirms_word(prose, "spearman") {
                        violations.push(CoherenceViolation::new(
                            "estimator_mismatch",
                            format!("sheet `{id}` ran Kendall tau-b correlation matrix but methods report contradicts it"),
                        ));
                    }
                }
            }
        }
        MultivariateSpec::Clustering { distance, kmeans_algorithm, .. } => {
            if *distance != ClusterDistance::Euclidean && *kmeans_algorithm != KMeansAlgorithm::Lloyd {
                if !mentions_any(prose, &["lloyd"]) {
                    violations.push(CoherenceViolation::new(
                        "fallback_undisclosed",
                        format!("sheet `{id}` fell back to Lloyd's algorithm for non-Euclidean distance but methods report omits Lloyd fallback"),
                    ));
                }
                if affirms_any(prose, &["using the hartigan-wong", "using the macqueen"]) {
                    violations.push(CoherenceViolation::new(
                        "estimator_mismatch",
                        format!("sheet `{id}` fell back to Lloyd's algorithm but methods report claims Hartigan-Wong/MacQueen ran"),
                    ));
                }
            }
        }
        MultivariateSpec::MultipleImputation { .. } => {
            if let Some(eff_m) = sheet.lookup_scalar("Imputations (m)", None).filter(|v| v.is_finite() && *v >= 1.0) {
                let expected = eff_m.round() as usize;
                for (pos, val) in parse_unsigned_after(prose, "m =") {
                    let before = prose.get(pos.saturating_sub(18)..pos).unwrap_or("");
                    if before.contains("requested") {
                        continue;
                    }
                    if val != expected {
                        violations.push(CoherenceViolation::new(
                            "estimator_mismatch",
                            format!("sheet `{id}` executed m = {expected} imputations but methods report states m = {val}"),
                        ));
                    }
                }
            }
        }
        MultivariateSpec::Pca { pcr_outcome_column, .. } => {
            if pcr_outcome_column.is_some() && !mentions_any(prose, &["principal component regression", "pcr"]) {
                violations.push(CoherenceViolation::new(
                    "estimator_mismatch",
                    format!("sheet `{id}` ran PCR but methods report omits principal component regression"),
                ));
            }
        }
    }
}

fn check_frequency_fallback_honesty(sheet: &ResultSheet, prose: &str, violations: &mut Vec<CoherenceViolation>) {
    let Some(note) =
        sheet.checklist.iter().find(|c| c.assumption == "Binning rule" && c.status == ChecklistStatus::Warn).map(|c| c.explanation.as_str())
    else {
        return;
    };
    let id = sheet.id.as_str();
    if note.contains("single unit-width bin") && !mentions_any(prose, &["single unit-width bin"]) {
        violations.push(CoherenceViolation::new(
            "fallback_undisclosed",
            format!("sheet `{id}` fell back to a single unit-width bin but methods report does not disclose this fallback"),
        ));
    } else if note.contains("to Sturges' rule") && !mentions_any(prose, &["sturges"]) {
        violations.push(CoherenceViolation::new(
            "fallback_undisclosed",
            format!("sheet `{id}` fell back to Sturges' rule but methods report omits Sturges fallback"),
        ));
    } else if note.contains("to Scott's rule") && !mentions_any(prose, &["scott"]) {
        violations.push(CoherenceViolation::new(
            "fallback_undisclosed",
            format!("sheet `{id}` fell back to Scott's rule but methods report omits Scott fallback"),
        ));
    }
}

fn check_descriptive_honesty(sheet: &ResultSheet, prose: &str, violations: &mut Vec<CoherenceViolation>) {
    let id = sheet.id.as_str();
    let has_normality = sheet.tabs.iter().any(|t| t.id == "normality");
    let has_qq = sheet.tabs.iter().any(|t| t.id == "normal-qq" || t.id == "lognormal-qq");
    if !has_normality && affirms_any(prose, &["normality and lognormality were evaluated"]) {
        violations.push(CoherenceViolation::new(
            "estimator_mismatch",
            format!("sheet `{id}` has no normality tab but methods report claims normality tests were evaluated"),
        ));
    }
    if !has_qq && affirms_any(prose, &["q-q coordinate tables were emitted"]) {
        violations.push(CoherenceViolation::new(
            "estimator_mismatch",
            format!("sheet `{id}` has no Q-Q tab but methods report claims Q-Q tables were emitted"),
        ));
    }
    if let AnalysisKind::DescriptiveStats(spec) = &sheet.analysis.kind
        && spec.bootstrap_ci.is_some()
        && !sheet.scalars.iter().any(|sc| sc.key == "BootstrapMedianLower")
        && super::options_and_formula::sentence_has_both_affirmed(prose, "bootstrap confidence intervals", "were computed")
        && !mentions_any(prose, &["could not be computed"])
    {
        violations.push(CoherenceViolation::new(
            "fallback_undisclosed",
            format!("sheet `{id}` could not compute descriptive bootstrap CIs but methods report claims they were computed"),
        ));
    }
}
