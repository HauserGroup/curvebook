//! One-way ANOVA and ANCOVA narratives plus shared repeated-measures and post-hoc fallback helpers.

use std::borrow::Cow;

use curvebook_doc::{
    AncovaSpec, Cell, DataSheet, MixedModelDfMethod, MultiplicityMethod, MultiplicitySpec, OneWayAnovaSpec, OneWayMethod, ResidualCovariance,
    ResultSheet, ResultStatus, ResultTabKind, RmSphericityCorrection, RuntimePValueMethod, StableGroupRef, SumOfSquaresType, TableArchetype,
};

use super::super::{
    ReportBlock, TextRun, code, column_title_at, format_exact_float, multiplicity_adjustment_clause, plain, push_code_list, push_labeled_code,
    push_selected_pairs_clause,
};
use super::correlation::{describe_dunn_multiplicity_runs, describe_multiplicity_runs, effective_multiplicity_spec, result_has_posthoc_ci};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum RmEstimator {
    None,
    ClassicalBalancedOls,
    CompoundSymmetryReml,
    UnstructuredReml,
    UnstructuredShrinkageFallback,
    Ar1Reml,
}

/// Stated instead of the effect sizes when a computed result leaves them blank.
pub(super) const UNDEFINED_EFFECT_SIZES: &str = " Effect sizes are undefined and not reported, because the response does not vary.";

pub(super) fn is_unstructured_shrinkage_fallback(res: &ResultSheet) -> bool {
    res.tabs.iter().any(|t| {
        (t.id == "unstructured-reml-covariance" || t.id == "unstructured-reml-correlation")
            && (t.title.contains("Shrinkage Fallback") || t.title.contains("REML Not Fitted"))
    }) || res.checklist.iter().any(|c| {
        c.diagnostic_metric.as_deref().is_some_and(|m| m.contains("REML skipped") || m.contains("shrinkage fallback"))
            || c.explanation.contains("Unstructured REML was skipped")
    })
}

pub(super) fn result_used_dunnett_smm_fallback(res: &ResultSheet) -> bool {
    res.is_computed_readable()
        && res.tabs.iter().filter(|t| t.kind == ResultTabKind::MultipleComparisons).any(|t| {
            t.footnotes.iter().any(|f| f.contains("Studentized Maximum Modulus"))
                || t.column_headers.iter().any(|h| h.contains("SMM") || h.contains("Studentized Maximum Modulus"))
        })
}

pub(super) fn describe_dunnett_smm_fallback_runs(eff_mult: &MultiplicitySpec, has_ci: bool) -> Vec<TextRun> {
    let thresh = format_exact_float(eff_mult.threshold);
    let ci_note = if eff_mult.report_confidence_intervals && has_ci { " with simultaneous confidence intervals" } else { "" };
    multiplicity_adjustment_clause(
        "Multiple comparisons against the designated control group fell back from exact Dunnett loadings to conservative Studentized Maximum Modulus (SMM) FWER adjustment (non-estimable single-factor contrast correlation structure) at ",
        false,
        &thresh,
        format!("{ci_note}."),
    )
    .to_vec()
}

pub(super) fn describe_posthoc_with_dunnett_fallback(eff_mult: &MultiplicitySpec, res: &ResultSheet, has_ci: bool) -> Vec<TextRun> {
    if matches!(eff_mult.method, MultiplicityMethod::Dunnett { .. }) && result_used_dunnett_smm_fallback(res) {
        describe_dunnett_smm_fallback_runs(eff_mult, has_ci)
    } else {
        describe_multiplicity_runs(eff_mult, has_ci)
    }
}

fn resolve_one_way_rm_estimator(s: &OneWayAnovaSpec, res: &ResultSheet) -> RmEstimator {
    if !matches!(s.method, OneWayMethod::RepeatedMeasures | OneWayMethod::LognormalRepeatedMeasures) {
        return RmEstimator::None;
    }
    if is_unstructured_shrinkage_fallback(res) {
        return RmEstimator::UnstructuredShrinkageFallback;
    }
    if res.tabs.iter().any(|t| t.id == "ar1-reml" || t.id == "ar1-reml-covariance" || t.id == "ar1-reml-correlation") {
        return RmEstimator::Ar1Reml;
    }
    if res.tabs.iter().any(|t| t.id == "unstructured-reml-covariance" || t.id == "unstructured-reml-correlation") {
        return RmEstimator::UnstructuredReml;
    }
    if res.tabs.iter().any(|t| t.id == "mixed-reml") {
        return RmEstimator::CompoundSymmetryReml;
    }
    if res.tabs.iter().any(|t| t.id == "rm-one-way-anova" && !t.title.contains("REML"))
        || res.scalars.iter().any(|sc| sc.key == "Greenhouse-Geisser epsilon")
    {
        return RmEstimator::ClassicalBalancedOls;
    }
    match s.residual_covariance {
        ResidualCovariance::Ar1 => RmEstimator::Ar1Reml,
        ResidualCovariance::Unstructured => RmEstimator::UnstructuredReml,
        ResidualCovariance::CompoundSymmetry => {
            if s.mixed_effects_reml {
                RmEstimator::CompoundSymmetryReml
            } else {
                RmEstimator::ClassicalBalancedOls
            }
        }
    }
}

/// The specification with its `reference_group` as control column, the way the analysis ran it.
fn with_reference_as_control<'a>(s: &'a OneWayAnovaSpec, res: &ResultSheet, source_ds: Option<&DataSheet>) -> Cow<'a, OneWayAnovaSpec> {
    let (Some(reference), Some(ds), Some(_)) = (s.reference_group.as_ref(), source_ds, s.multiplicity.effective_control_column()) else {
        return Cow::Borrowed(s);
    };
    let is_blocked =
        matches!(s.method, OneWayMethod::RepeatedMeasures { .. } | OneWayMethod::LognormalRepeatedMeasures { .. } | OneWayMethod::Friedman);
    if is_blocked && !matches!(ds.archetype, TableArchetype::Column(_) | TableArchetype::Grouped(_)) {
        return Cow::Borrowed(s);
    }
    let selected = &res.analysis.selected_data_sets;
    let column = match reference {
        StableGroupRef::Column { index } => Some(*index),
        StableGroupRef::Level { label } => (0..)
            .map_while(|i| ds.archetype.column_title(i).map(|title| (i, title)))
            .find(|(i, title)| title == label && (selected.is_empty() || selected.contains(i)))
            .map(|(i, _)| i),
    };
    column.map_or(Cow::Borrowed(s), |column| {
        let mut resolved = s.clone();
        resolved.multiplicity = resolved.multiplicity.with_control_column(column);
        Cow::Owned(resolved)
    })
}

pub(crate) fn describe_one_way_anova(s: &OneWayAnovaSpec, res: &ResultSheet, source_ds: Option<&DataSheet>) -> Vec<ReportBlock> {
    let s = &*with_reference_as_control(s, res, source_ds);
    let mut runs = match s.method {
        OneWayMethod::OrdinaryAnova => {
            let is_pre_summarized = source_ds.is_some_and(|ds| match &ds.archetype {
                TableArchetype::Column(t) => t.subcolumn_mode.is_pre_summarized(),
                TableArchetype::Grouped(t) => t.subcolumn_mode.is_pre_summarized(),
                TableArchetype::Xy(t) => t.y_subcolumn_mode.is_pre_summarized(),
                _ => false,
            });
            let bf_ran = if res.is_computed_readable() {
                res.scalars.iter().any(|sc| sc.key == "Brown-Forsythe P value" && sc.value.is_finite())
                    || res.checklist.iter().any(|c| c.assumption == "Homogeneity of variances (Brown-Forsythe)")
            } else {
                !is_pre_summarized
            };
            let text = if bf_ran {
                "Group means across three or more independent conditions were compared using ordinary one-way ANOVA assuming homogeneous variances (checked via Brown-Forsythe test)."
            } else {
                "Group means across three or more independent conditions were compared using ordinary one-way ANOVA assuming homogeneous variances."
            };
            vec![plain(text)]
        }
        OneWayMethod::WelchAnova => vec![plain(
            "Group means across independent conditions were compared using Welch's heteroscedastic one-way ANOVA (W; Welch 1951) without assuming equal group variances.",
        )],
        OneWayMethod::BrownForsytheAndWelch => vec![plain(
            "Groups with potentially unequal variances were compared using Welch's ANOVA (W) and the Brown-Forsythe F* ANOVA without assuming variance homogeneity.",
        )],
        OneWayMethod::RepeatedMeasures => describe_rm_one_way_header(s, res, s.effective_sphericity_correction()),
        OneWayMethod::KruskalWallis => {
            let p_desc = match res.runtime_p_value_method() {
                Some(RuntimePValueMethod::ExactConditionalPermutation) => {
                    "Independent rank distributions were compared using the nonparametric Kruskal-Wallis H test with tie correction, epsilon-squared effect size, and exact conditional permutation P values given the observed group sizes and tie structure."
                }
                Some(RuntimePValueMethod::AsymptoticChiSquare) => {
                    "Independent rank distributions were compared using the nonparametric Kruskal-Wallis H test with tie correction, epsilon-squared effect size, and the tie-corrected asymptotic chi-square(k - 1) P-value approximation."
                }
                _ => {
                    "Independent rank distributions were compared using the nonparametric Kruskal-Wallis H test with tie correction and epsilon-squared effect size."
                }
            };
            vec![plain(p_desc)]
        }
        OneWayMethod::Friedman => {
            let p_desc = match res.runtime_p_value_method() {
                Some(RuntimePValueMethod::ExactConditionalPermutation) => {
                    "Matched subject blocks were compared using the nonparametric Friedman rank test with Kendall's W concordance and exact conditional permutation P values."
                }
                Some(RuntimePValueMethod::AsymptoticChiSquare) => {
                    "Matched subject blocks were compared using the nonparametric Friedman rank test with Kendall's W concordance and the tie-corrected asymptotic chi-square(k - 1) P-value approximation."
                }
                _ => "Matched subject blocks were compared using the nonparametric Friedman rank test with Kendall's W concordance.",
            };
            vec![plain(p_desc)]
        }
        OneWayMethod::LognormalOrdinary => vec![plain(
            "Strictly positive group observations were natural-logarithm transformed and compared using ordinary one-way ANOVA, reporting back-transformed geometric mean ratios.",
        )],
        OneWayMethod::LognormalWelch => vec![plain(
            "Strictly positive group observations were natural-logarithm transformed and compared using Welch's heteroscedastic one-way ANOVA (W; Welch 1951) without assuming equal log-scale variances, reporting back-transformed geometric mean ratios.",
        )],
        OneWayMethod::LognormalWelchBf => vec![plain(
            "Strictly positive group observations were natural-logarithm transformed and compared using Welch and Brown-Forsythe heteroscedastic one-way ANOVA, reporting back-transformed geometric mean ratios.",
        )],
        OneWayMethod::LognormalRepeatedMeasures => {
            let df_lbl = df_method_label(s.df_method);
            match resolve_one_way_rm_estimator(s, res) {
                RmEstimator::Ar1Reml => vec![plain(format!(
                    "Strictly positive matched observations were natural-logarithm transformed and analyzed via a mixed-effects REML model with first-order autoregressive AR(1) residual covariance (corr = rho^|i-j|) and {df_lbl} degrees of freedom, reporting back-transformed geometric mean ratios."
                ))],
                RmEstimator::UnstructuredReml => vec![plain(format!(
                    "Strictly positive matched observations were natural-logarithm transformed and analyzed via a mixed-effects REML model with unstructured residual covariance and {df_lbl} degrees of freedom, reporting back-transformed geometric mean ratios."
                ))],
                RmEstimator::UnstructuredShrinkageFallback => vec![plain(
                    "Strictly positive matched observations were natural-logarithm transformed; unstructured residual-covariance REML was skipped due to insufficient subjects or residual degrees of freedom, and a regularized symmetric positive-definite (SPD) moment shrinkage fallback covariance was used with conservative between-subject denominator degrees of freedom (REML AIC/BIC and Kenward-Roger/Satterthwaite degrees of freedom were omitted), reporting back-transformed geometric mean ratios.",
                )],
                RmEstimator::CompoundSymmetryReml => vec![plain(format!(
                    "Strictly positive matched observations were natural-logarithm transformed and analyzed via a compound-symmetry mixed-effects REML model with {df_lbl} degrees of freedom, reporting back-transformed geometric mean ratios."
                ))],
                RmEstimator::ClassicalBalancedOls | RmEstimator::None => {
                    let sph = match s.effective_sphericity_correction() {
                        RmSphericityCorrection::GreenhouseGeisser => "with Geisser-Greenhouse sphericity correction",
                        RmSphericityCorrection::HuynhFeldt => "with Huynh-Feldt (1976) sphericity correction",
                        RmSphericityCorrection::None => "assuming sphericity",
                    };
                    vec![plain(format!(
                        "Strictly positive matched observations were natural-logarithm transformed and analyzed via repeated-measures one-way ANOVA {sph}, reporting back-transformed geometric mean ratios."
                    ))]
                }
            }
        }
        OneWayMethod::TrimmedMeansAnova => {
            let up_to_date = res.is_computed_readable();
            let trim_prop = if up_to_date {
                res.scalars.iter().find(|sc| sc.key == "TrimProportion").map_or(s.trim_proportion, |sc| sc.value)
            } else {
                s.trim_proportion
            };
            let trim_pct = format_exact_float(trim_prop * 100.0);
            let counts: Vec<String> = if up_to_date {
                res.scalars
                    .iter()
                    .filter(|sc| sc.key == "TrimmedPerTail")
                    .enumerate()
                    .map(|(i, sc)| format!("group {}: {} per tail", i + 1, sc.value.round() as usize))
                    .collect()
            } else {
                Vec::new()
            };
            let counts_clause = if counts.is_empty() { String::new() } else { format!(" ({} trimmed)", counts.join(", ")) };
            vec![plain(format!(
                "Trimmed population means (not arithmetic means) across independent groups were compared using Wilcox's (2017) heteroscedastic one-way ANOVA on trimmed means with Winsorized variances and Welch-type degrees of freedom using {trim_pct}% trimming per tail{counts_clause}."
            ))]
        }
    };

    let has_scalar = |key: &str| !res.is_computed_readable() || res.scalars.iter().any(|sc| sc.key == key);
    match s.method {
        OneWayMethod::OrdinaryAnova | OneWayMethod::LognormalOrdinary if s.compute_effect_sizes => {
            runs.push(plain(if has_scalar("Eta squared") {
                " Variance-explained effect sizes (eta-squared, partial eta-squared, omega-squared, and Cohen's f) were computed."
            } else {
                UNDEFINED_EFFECT_SIZES
            }));
        }
        OneWayMethod::WelchAnova | OneWayMethod::BrownForsytheAndWelch | OneWayMethod::LognormalWelch | OneWayMethod::LognormalWelchBf
            if res.tabs.iter().any(|t| t.id == "effect-sizes") =>
        {
            runs.push(plain(match (has_scalar("Eta squared"), s.method) {
                (false, _) => UNDEFINED_EFFECT_SIZES,
                (true, OneWayMethod::LognormalWelch | OneWayMethod::LognormalWelchBf) => {
                    " Eta-squared, omega-squared and Cohen's f are descriptive: they come from the classical one-way sums of squares of the log-transformed values, not from the unequal-variance test."
                }
                (true, _) => {
                    " Eta-squared, omega-squared and Cohen's f are descriptive: they come from the classical one-way sums of squares, not from the unequal-variance test."
                }
            }));
        }
        OneWayMethod::RepeatedMeasures | OneWayMethod::LognormalRepeatedMeasures => {
            let rm_est = resolve_one_way_rm_estimator(s, res);
            let is_reml_or_shrinkage = matches!(
                rm_est,
                RmEstimator::CompoundSymmetryReml | RmEstimator::UnstructuredReml | RmEstimator::UnstructuredShrinkageFallback | RmEstimator::Ar1Reml
            );
            if !is_reml_or_shrinkage || s.compute_effect_sizes {
                runs.push(plain(if has_scalar("Partial eta squared") {
                    " Variance-explained effect size (partial eta-squared) was computed."
                } else {
                    UNDEFINED_EFFECT_SIZES
                }));
            }
        }
        OneWayMethod::OrdinaryAnova
        | OneWayMethod::LognormalOrdinary
        | OneWayMethod::WelchAnova
        | OneWayMethod::LognormalWelch
        | OneWayMethod::BrownForsytheAndWelch
        | OneWayMethod::LognormalWelchBf
        | OneWayMethod::KruskalWallis
        | OneWayMethod::Friedman
        | OneWayMethod::TrimmedMeansAnova => {}
    }

    append_one_way_posthoc_runs(&mut runs, s, res, source_ds);
    vec![ReportBlock::Paragraph(runs)]
}

fn describe_rm_one_way_header(s: &OneWayAnovaSpec, res: &ResultSheet, sph_corr: RmSphericityCorrection) -> Vec<TextRun> {
    let df_lbl = df_method_label(s.df_method);
    match resolve_one_way_rm_estimator(s, res) {
        RmEstimator::Ar1Reml => vec![plain(format!(
            "Matched subject blocks were analyzed via a mixed-effects REML model with first-order autoregressive AR(1) residual covariance (corr = rho^|i-j|) and {df_lbl} degrees of freedom."
        ))],
        RmEstimator::UnstructuredReml => vec![plain(format!(
            "Matched subject blocks were analyzed via a mixed-effects REML model with unstructured residual covariance and {df_lbl} degrees of freedom."
        ))],
        RmEstimator::UnstructuredShrinkageFallback => vec![plain(
            "Unstructured residual-covariance REML was skipped due to insufficient subjects or residual degrees of freedom; matched subject blocks were analyzed using a regularized symmetric positive-definite (SPD) moment shrinkage fallback covariance with conservative between-subject denominator degrees of freedom (REML AIC/BIC and Kenward-Roger/Satterthwaite degrees of freedom were omitted).",
        )],
        RmEstimator::CompoundSymmetryReml => vec![plain(format!(
            "Matched subject blocks were analyzed via a compound-symmetry mixed-effects REML model with {df_lbl} degrees of freedom."
        ))],
        RmEstimator::ClassicalBalancedOls | RmEstimator::None => {
            let is_run_blocked = res.tabs.iter().any(|t| t.id == "run-blocked-contrasts" || t.title == "Run-Blocked One-Way ANOVA");
            if is_run_blocked {
                let sph_clause = match sph_corr {
                    RmSphericityCorrection::GreenhouseGeisser => {
                        "with the Geisser-Greenhouse sphericity correction applied to treatment degrees of freedom (reporting epsilon_GG, epsilon_HF, and Mauchly's sphericity test)"
                    }
                    RmSphericityCorrection::HuynhFeldt => {
                        "with the Huynh-Feldt (1976) sphericity correction applied to treatment degrees of freedom (reporting epsilon_GG, epsilon_HF, and Mauchly's sphericity test)"
                    }
                    RmSphericityCorrection::None => {
                        "assuming compound symmetry / sphericity (with Geisser-Greenhouse and Huynh-Feldt epsilon diagnostics reported)"
                    }
                };
                return vec![plain(format!(
                    "Technical replicates within each run-condition cell were averaged to one summary mean per run and condition, and analyzed via run-blocked repeated-measures one-way ANOVA {sph_clause}."
                ))];
            }
            match sph_corr {
                RmSphericityCorrection::GreenhouseGeisser => vec![plain(
                    "Matched subject blocks were analyzed via classical repeated-measures one-way ANOVA with the Geisser-Greenhouse sphericity correction applied to treatment degrees of freedom (reporting epsilon_GG, epsilon_HF, and Mauchly's sphericity test).",
                )],
                RmSphericityCorrection::HuynhFeldt => vec![plain(
                    "Matched subject blocks were analyzed via classical repeated-measures one-way ANOVA with the Huynh-Feldt (1976) sphericity correction applied to treatment degrees of freedom (reporting epsilon_GG, epsilon_HF, and Mauchly's sphericity test).",
                )],
                RmSphericityCorrection::None => vec![plain(
                    "Matched subject blocks were analyzed via classical repeated-measures one-way ANOVA assuming compound symmetry / sphericity (with Geisser-Greenhouse and Huynh-Feldt epsilon diagnostics reported).",
                )],
            }
        }
    }
}

fn run_blocked_tab_emitted_simultaneous_ci(res: &ResultSheet) -> bool {
    res.tabs
        .iter()
        .find(|t| t.id == "run-blocked-contrasts")
        .is_some_and(|t| t.column_headers.iter().any(|h| h.to_ascii_lowercase().contains("ci (simultaneous)")))
}

/// Describe run-blocked contrasts, which compare each condition only with the reference condition
/// (`CB-1421`).
fn append_run_blocked_contrast_runs(runs: &mut Vec<TextRun>, mult: &MultiplicitySpec, res: &ResultSheet, has_ci: bool) {
    let reference = res
        .tabs
        .iter()
        .find(|t| t.id == "run-blocked-contrasts")
        .and_then(|t| t.row_labels.first())
        .and_then(|label| label.rsplit_once(" - "))
        .map(|(_, reference)| reference.to_owned());
    runs.push(plain(" Within-run contrasts compared each condition only with the reference condition"));
    if let Some(reference) = reference {
        runs.push(plain(" "));
        runs.push(code(reference));
    }
    runs.push(plain(". "));
    let mut eff_mult = effective_multiplicity_spec(mult, res);
    let emitted_sim_ci = run_blocked_tab_emitted_simultaneous_ci(res);
    if emitted_sim_ci {
        eff_mult.report_confidence_intervals = true;
    }
    let eff_has_ci = has_ci || emitted_sim_ci;
    match eff_mult.method {
        MultiplicityMethod::None | MultiplicityMethod::LinearTrend => {
            runs.push(plain("Their P values and confidence intervals are not adjusted for multiple comparisons."));
        }
        MultiplicityMethod::TukeyHsd => {
            let ci_note = if eff_mult.report_confidence_intervals && eff_has_ci { " with multiplicity-adjusted confidence intervals" } else { "" };
            runs.extend(multiplicity_adjustment_clause(
                "Multiple comparisons used the Tukey-Kramer studentized range adjustment at ",
                false,
                &format_exact_float(eff_mult.threshold),
                format!("{ci_note}."),
            ));
        }
        _ => runs.extend(describe_posthoc_with_dunnett_fallback(&eff_mult, res, eff_has_ci)),
    }
}

fn append_one_way_posthoc_runs(runs: &mut Vec<TextRun>, s: &OneWayAnovaSpec, res: &ResultSheet, source_ds: Option<&DataSheet>) {
    let has_ci = result_has_posthoc_ci(res);
    let eff_mult = effective_multiplicity_spec(&s.multiplicity, res);
    match s.method {
        OneWayMethod::OrdinaryAnova | OneWayMethod::LognormalOrdinary => {
            append_control_clause(runs, &eff_mult, source_ds);
            runs.push(plain(" "));
            if eff_mult.method == MultiplicityMethod::LinearTrend {
                runs.push(plain("A post-hoc test for linear trend across ordered group means was performed."));
            } else if eff_mult.method == MultiplicityMethod::DunnRankSum && matches!(res.status, ResultStatus::Failed { .. }) {
                runs.push(plain("The requested nonparametric rank-sum post-hoc procedure is incompatible with ordinary parametric ANOVA."));
            } else {
                runs.extend(describe_posthoc_with_dunnett_fallback(&eff_mult, res, has_ci));
            }
        }
        OneWayMethod::RepeatedMeasures | OneWayMethod::LognormalRepeatedMeasures => {
            if matches!(
                eff_mult.method,
                MultiplicityMethod::GamesHowell | MultiplicityMethod::TamhaneT2 | MultiplicityMethod::DunnettT3 | MultiplicityMethod::DunnRankSum
            ) && matches!(res.status, ResultStatus::Failed { .. })
            {
                runs.push(plain(" The requested post-hoc procedure is incompatible with parametric repeated-measures ANOVA."));
                return;
            }
            if res.tabs.iter().any(|t| t.id == "run-blocked-contrasts") {
                if eff_mult.method == MultiplicityMethod::LinearTrend {
                    runs.push(plain(" A post-hoc test for linear trend across ordered condition means was performed."));
                }
                append_run_blocked_contrast_runs(runs, &eff_mult, res, has_ci);
                return;
            }
            append_control_clause(runs, &eff_mult, source_ds);
            runs.push(plain(" "));
            if eff_mult.method == MultiplicityMethod::None {
                runs.push(plain("Post-hoc pairwise comparisons were not requested (none computed)."));
            } else if eff_mult.method == MultiplicityMethod::LinearTrend {
                runs.push(plain("A post-hoc test for linear trend across ordered condition means was performed."));
            } else {
                let rm_est = resolve_one_way_rm_estimator(s, res);
                let paired_non_sphericity = rm_est == RmEstimator::ClassicalBalancedOls
                    && s.effective_sphericity_correction() != RmSphericityCorrection::None
                    && (eff_mult.method.is_pairwise_adjustment()
                        || matches!(
                            eff_mult.method,
                            MultiplicityMethod::FisherLsd
                                | MultiplicityMethod::TukeyHsd
                                | MultiplicityMethod::Dunnett { .. }
                                | MultiplicityMethod::NewmanKeuls
                                | MultiplicityMethod::Duncan
                                | MultiplicityMethod::Scheffe
                        ));
                if paired_non_sphericity {
                    runs.push(plain("Without assuming sphericity, matched-pair difference t contrasts (df = n - 1) were used: "));
                }
                runs.extend(describe_posthoc_with_dunnett_fallback(&eff_mult, res, has_ci));
            }
        }
        OneWayMethod::WelchAnova | OneWayMethod::LognormalWelch | OneWayMethod::BrownForsytheAndWelch | OneWayMethod::LognormalWelchBf => {
            append_welch_posthoc_runs(runs, &eff_mult, res, source_ds, has_ci);
        }
        OneWayMethod::KruskalWallis => {
            if s.multiplicity.method == MultiplicityMethod::None {
                runs.push(plain(" Post-hoc pairwise comparisons were not computed for the Kruskal-Wallis test."));
            } else {
                runs.push(plain(" "));
                runs.extend(describe_dunn_multiplicity_runs(&eff_mult, source_ds, "rank-sum"));
            }
        }
        OneWayMethod::Friedman => {
            if eff_mult.method.is_pairwise_adjustment()
                || matches!(eff_mult.method, MultiplicityMethod::DunnRankSum | MultiplicityMethod::FisherLsd | MultiplicityMethod::Dunnett { .. })
            {
                runs.push(plain(" "));
                runs.extend(describe_dunn_multiplicity_runs(&eff_mult, source_ds, "within-block mean rank"));
            } else {
                runs.push(plain(" Post-hoc pairwise comparisons were not computed for the Friedman rank test."));
            }
        }
        OneWayMethod::TrimmedMeansAnova => {
            append_trimmed_means_posthoc_runs(runs, s, res, source_ds, has_ci);
        }
    }
}

pub(crate) fn describe_ancova(s: &AncovaSpec, res: &ResultSheet, source_ds: Option<&DataSheet>) -> Vec<ReportBlock> {
    let ss_label = match s.ss_type {
        SumOfSquaresType::TypeIII => "Type III (marginal) sums of squares",
        SumOfSquaresType::TypeI => "Type I (sequential, covariates entered prior to group) sums of squares",
    };
    let mut runs = vec![plain("One-way analysis of covariance (ANCOVA; Maxwell & Delaney 2004; Kutner et al. 2005) ")];
    if let Some(ds) = source_ds {
        match &ds.archetype {
            TableArchetype::MultipleVariables(_) => {
                runs.push(plain("modeled response "));
                runs.push(code(column_title_at(source_ds, s.response_column)));
                runs.push(plain(" across grouping factor "));
                runs.push(code(column_title_at(source_ds, s.group_column)));
                if !s.covariate_columns.is_empty() {
                    runs.push(plain(" adjusting for continuous covariate(s) "));
                    push_code_list(&mut runs, s.covariate_columns.iter().map(|&c| column_title_at(source_ds, c)));
                }
                runs.push(plain(format!(" using {ss_label}.")));
            }
            TableArchetype::Xy(xy) => {
                let x_lbl = if xy.x_title.trim().is_empty() { "X" } else { xy.x_title.trim() };
                runs.push(plain("compared Y data sets as grouping levels adjusting for continuous covariate "));
                runs.push(code(x_lbl));
                runs.push(plain(format!(" using {ss_label}.")));
            }
            _ => {
                runs.push(plain(format!("evaluated group differences adjusted for continuous covariate(s) using {ss_label}.")));
            }
        }
    } else {
        runs.push(plain(format!("evaluated group differences adjusted for continuous covariate(s) using {ss_label}.")));
    }
    runs.push(plain(" Estimated marginal (adjusted) group means and standard errors were evaluated at the grand covariate mean(s)."));
    if s.test_homogeneity_of_slopes {
        if !res.is_computed_readable() || res.tabs.iter().any(|t| t.id == "ancova-homogeneity") {
            runs.push(plain(
                " Homogeneity of regression slopes was tested via the group-by-covariate interaction F-test comparing separate-slope and common-slope models.",
            ));
        } else {
            runs.push(plain(
                " Homogeneity-of-slopes interaction testing was requested but skipped due to insufficient residual degrees of freedom or rank deficiency in the interaction model.",
            ));
        }
    }
    if s.compute_effect_sizes {
        runs.push(plain(" Partial eta-squared and partial omega-squared effect sizes were reported for the group factor and each covariate."));
    }
    if s.multiplicity.method != MultiplicityMethod::None {
        let has_ci = result_has_posthoc_ci(res);
        let eff_mult = effective_multiplicity_spec(&s.multiplicity, res);
        runs.push(plain(" Covariate-adjusted pairwise group comparisons: "));
        runs.extend(describe_posthoc_with_dunnett_fallback(&eff_mult, res, has_ci));
        append_ancova_control_clause(&mut runs, s, res, source_ds);
    }
    vec![ReportBlock::Paragraph(runs)]
}

#[allow(clippy::cast_possible_truncation)]
fn ancova_cell_category_label(cell: &Cell) -> Option<String> {
    if cell.excluded {
        return None;
    }
    match &cell.value {
        curvebook_doc::CellValue::Empty => None,
        curvebook_doc::CellValue::Text(s) => {
            let trimmed = s.trim();
            if trimmed.is_empty() { None } else { Some(trimmed.to_owned()) }
        }
        curvebook_doc::CellValue::Number(v) if v.is_finite() => {
            let vn = if *v == 0.0 { 0.0 } else { *v };
            let rounded = vn.round();
            if (vn - rounded).abs() <= 1e-12 && rounded.abs() < 1e15 { Some(format!("{}", rounded as i64)) } else { Some(format!("{vn}")) }
        }
        _ => None,
    }
}

fn ancova_group_levels(s: &AncovaSpec, res: &ResultSheet, source_ds: Option<&DataSheet>) -> Vec<String> {
    if let Some(numbering) = res.analysis.level_numbering.first().filter(|n| !n.levels.is_empty()) {
        return numbering.labels();
    }
    if res.is_computed_up_to_date()
        && let Some(tab) = res.tabs.iter().find(|t| t.id == "ancova-adjusted-means")
        && !tab.row_labels.is_empty()
    {
        return tab.row_labels.clone();
    }
    let Some(ds) = source_ds else {
        if res.is_computed_readable()
            && let Some(tab) = res.tabs.iter().find(|t| t.id == "ancova-adjusted-means")
            && !tab.row_labels.is_empty()
        {
            return tab.row_labels.clone();
        }
        return Vec::new();
    };
    match &ds.archetype {
        TableArchetype::MultipleVariables(mv) => {
            let Some(y_var) = mv.variables.get(s.response_column) else {
                return Vec::new();
            };
            let Some(g_var) = mv.variables.get(s.group_column) else {
                return Vec::new();
            };
            let mut seen = std::collections::BTreeSet::new();
            for r in 0..mv.row_count() {
                let Some(_) = y_var.cells.get(r).and_then(Cell::active_number).filter(|v| v.is_finite()) else {
                    continue;
                };
                let Some(g_lbl) = g_var.cells.get(r).and_then(ancova_cell_category_label) else {
                    continue;
                };
                let covs_ok = s
                    .covariate_columns
                    .iter()
                    .all(|&c| mv.variables.get(c).and_then(|v| v.cells.get(r)).and_then(Cell::active_number).is_some_and(f64::is_finite));
                if covs_ok {
                    seen.insert(g_lbl);
                }
            }
            let ordered: Vec<String> = g_var.ordered_levels_with(&g_var.level_order).into_iter().map(|lv| lv.level).collect();
            let active: Vec<String> = ordered.iter().filter(|lv| seen.contains(*lv)).cloned().collect();
            if active.len() >= 2 { active } else { ordered }
        }
        TableArchetype::Xy(xy) => {
            let selected: Vec<usize> = if res.analysis.selected_data_sets.is_empty() {
                (0..xy.data_sets.len()).collect()
            } else {
                res.analysis.selected_data_sets.iter().copied().filter(|&c| c < xy.data_sets.len()).collect()
            };
            selected.into_iter().map(|c| column_title_at(Some(ds), c)).collect()
        }
        _ => Vec::new(),
    }
}

fn append_ancova_control_clause(runs: &mut Vec<TextRun>, s: &AncovaSpec, res: &ResultSheet, source_ds: Option<&DataSheet>) {
    let levels = ancova_group_levels(s, res, source_ds);
    let level_at = |idx: usize| levels.get(idx).cloned().unwrap_or_else(|| format!("Group {}", idx + 1));
    if let Some(control_idx) = s.multiplicity.effective_control_column() {
        push_labeled_code(runs, " Control group level for post-hoc comparisons: ", level_at(control_idx), ".");
    } else if let Some(pairs) = s.multiplicity.selected_pairs.as_deref() {
        push_selected_pairs_clause(
            runs,
            format!(" Planned pairwise comparisons evaluated {} selected group pair(s): ", pairs.len()),
            pairs,
            level_at,
        );
    }
}

pub(crate) fn append_welch_posthoc_runs(
    runs: &mut Vec<TextRun>,
    mult: &MultiplicitySpec,
    res: &ResultSheet,
    source_ds: Option<&DataSheet>,
    has_ci: bool,
) {
    let eff_base = effective_multiplicity_spec(mult, res);
    runs.push(plain(" "));
    match eff_base.method {
        MultiplicityMethod::None => {
            runs.push(plain("Post-hoc pairwise comparisons were not requested (none computed)."));
        }
        MultiplicityMethod::DunnRankSum => {
            if matches!(res.status, ResultStatus::Failed { .. }) {
                runs.push(plain("The requested rank-sum post-hoc procedure is incompatible with Welch/Brown-Forsythe ANOVA."));
            } else {
                runs.push(plain("Post-hoc pairwise comparisons were not computed."));
            }
        }
        MultiplicityMethod::GamesHowell | MultiplicityMethod::TamhaneT2 | MultiplicityMethod::DunnettT3 => {
            runs.extend(describe_multiplicity_runs(&eff_base, has_ci));
            append_control_clause(runs, &eff_base, source_ds);
        }
        MultiplicityMethod::TukeyHsd | MultiplicityMethod::NewmanKeuls | MultiplicityMethod::Duncan => {
            let eff_mult = MultiplicitySpec { method: MultiplicityMethod::GamesHowell, ..eff_base };
            runs.extend(describe_multiplicity_runs(&eff_mult, has_ci));
        }
        MultiplicityMethod::Dunnett { control_column } => {
            let ctrl_name = column_title_at(source_ds, control_column);
            let thresh = format_exact_float(eff_base.threshold);
            let ci_note = if eff_base.report_confidence_intervals && has_ci { " with multiplicity-adjusted confidence intervals" } else { "" };
            runs.push(plain("Control column for post-hoc comparisons: "));
            runs.push(code(ctrl_name));
            let lead = if result_used_dunnett_smm_fallback(res) {
                ". Multiple comparisons used unequal-variance Welch t comparisons versus the control group, falling back from heteroscedastic Dunnett loadings to conservative Studentized Maximum Modulus (SMM) FWER adjustment (non-estimable single-factor contrast correlation structure) with Satterthwaite degrees of freedom at "
            } else {
                ". Multiple comparisons used unequal-variance Welch t comparisons versus the control group with heteroscedastic Dunnett loadings and Satterthwaite degrees of freedom at "
            };
            runs.extend(multiplicity_adjustment_clause(lead, false, &thresh, format!("{ci_note}.")));
        }
        MultiplicityMethod::LinearTrend => {
            runs.push(plain(
                "A heteroscedastic polynomial test for linear trend across ordered groups was performed using per-group variances and Welch-Satterthwaite denominator degrees of freedom.",
            ));
        }
        m if m.is_pairwise_adjustment() || matches!(m, MultiplicityMethod::Scheffe | MultiplicityMethod::FisherLsd) => {
            runs.push(plain("Per-pair Welch unequal-variance t tests with Welch-Satterthwaite degrees of freedom were evaluated: "));
            runs.extend(describe_multiplicity_runs(&eff_base, has_ci));
            append_control_clause(runs, &eff_base, source_ds);
        }
        _ => {}
    }
}

fn append_trimmed_means_posthoc_runs(runs: &mut Vec<TextRun>, s: &OneWayAnovaSpec, res: &ResultSheet, source_ds: Option<&DataSheet>, has_ci: bool) {
    runs.push(plain(" "));
    let mult = effective_multiplicity_spec(&s.multiplicity, res);
    match mult.method {
        MultiplicityMethod::None => {
            runs.push(plain("Post-hoc pairwise comparisons were not requested (none computed)."));
        }
        MultiplicityMethod::DunnRankSum | MultiplicityMethod::LinearTrend => {
            if matches!(res.status, ResultStatus::Failed { .. }) {
                runs.push(plain("The requested post-hoc procedure is incompatible with trimmed-means one-way ANOVA."));
            } else {
                runs.push(plain("Post-hoc pairwise comparisons were not computed."));
            }
        }
        _ => {
            let eff_method = curvebook_stats::anova::executed_one_way_multiplicity_method(s);
            let eff_mult = MultiplicitySpec { method: eff_method, ..mult.clone() };
            runs.push(plain("Pairwise Yuen trimmed-mean contrasts with Welch-type degrees of freedom (Yuen 1974; Wilcox 2017) were evaluated: "));
            runs.extend(describe_multiplicity_runs(&eff_mult, has_ci));
            append_control_clause(runs, &mult, source_ds);
        }
    }
}

pub(super) fn append_control_clause(runs: &mut Vec<TextRun>, mult: &MultiplicitySpec, source_ds: Option<&DataSheet>) {
    if let Some(control_column) = mult.effective_control_column() {
        push_labeled_code(runs, " Control column for post-hoc comparisons: ", column_title_at(source_ds, control_column), ".");
    } else if let Some(pairs) = mult.selected_pairs.as_deref() {
        push_selected_pairs_clause(runs, format!(" Planned pairwise comparisons evaluated {} selected pair(s): ", pairs.len()), pairs, |i| {
            column_title_at(source_ds, i)
        });
    }
}

pub(super) fn df_method_label(df_method: MixedModelDfMethod) -> &'static str {
    match df_method {
        MixedModelDfMethod::KenwardRoger => "Kenward-Roger",
        MixedModelDfMethod::Satterthwaite => "Satterthwaite",
    }
}

#[cfg(test)]
mod tests {
    use curvebook_doc::{
        AnalysisKind, AnalysisSpec, AncovaSpec, DataSheet, MultiplicityMethod, MultiplicitySpec, ProjectDocument, ResultSheet, ResultStatus,
        ResultTab, ResultTabKind, SheetId, SubcolumnMode, TableArchetype, XyTable,
    };

    use crate::{ReportFormat, generate_methods_report};

    #[test]
    fn f25_ancova_group_levels_skips_stale_tab_labels_when_dirty_or_frozen_stale() -> Result<(), Box<dyn std::error::Error>> {
        let mut doc = ProjectDocument::new("AncovaStale")?;
        let mut xy = XyTable::new(SubcolumnMode::Single, 3, 4)?;
        xy.data_sets[0].title = "Inserted".into();
        xy.data_sets[1].title = "Vehicle".into();
        xy.data_sets[2].title = "Treated".into();
        doc.add_data_sheet(DataSheet::new("xy-anc", "XY", TableArchetype::Xy(xy))?)?;

        let spec = AnalysisSpec::new(
            "res-anc",
            "xy-anc",
            AnalysisKind::Ancova(AncovaSpec {
                multiplicity: MultiplicitySpec { method: MultiplicityMethod::Dunnett { control_column: 1 }, ..MultiplicitySpec::default() },
                ..AncovaSpec::default()
            }),
        )?;
        let stale_tab = ResultTab {
            id: "ancova-adjusted-means".into(),
            title: "Adjusted Means".into(),
            kind: ResultTabKind::MainSummary,
            column_headers: vec!["Mean".into()],
            row_labels: vec!["Vehicle".into(), "Treated".into()],
            rows: Vec::new(),
            footnotes: Vec::new(),
        };

        for (frozen, status) in [(false, ResultStatus::Dirty), (true, ResultStatus::FrozenStale)] {
            let mut rs = ResultSheet::new(spec.clone())?;
            rs.frozen = frozen;
            rs.status = status.clone();
            rs.tabs.push(stale_tab.clone());
            if let Some(existing) = doc.result_sheet_mut(&SheetId::new("res-anc")) {
                *existing = rs;
            } else {
                doc.add_result_sheet(rs)?;
            }
            let report = generate_methods_report(&doc, &SheetId::new("res-anc"), ReportFormat::PlainText)?;
            assert!(
                report.contains("Control group level for post-hoc comparisons: Vehicle."),
                "status={status:?} must resolve live control 'Vehicle', not stale tab row_labels[1]='Treated': {report}"
            );
        }
        Ok(())
    }
}
