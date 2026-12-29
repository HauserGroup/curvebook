//! One-way ANOVA, ANCOVA, factorial ANOVA, and nested analysis narratives.

use curvebook_doc::{
    AncovaSpec, Cell, ChecklistStatus, DataSheet, FactorialAnovaSpec, FactorialComparisonFamilyMode, MixedModelDfMethod, MultiplicityMethod,
    MultiplicitySpec, NestedAnalysisSpec, OneWayAnovaSpec, OneWayMethod, RemlZeroVariancePolicy, RepeatedMeasuresDesign, ResidualCovariance,
    ResultCell, ResultSheet, ResultStatus, RmSphericityCorrection, RuntimePValueMethod, SumOfSquaresType, TableArchetype,
};

use super::super::{
    ReportBlock, TextRun, code, column_title_at, format_exact_float, multiplicity_adjustment_clause, para, plain, push_code_list, push_labeled_code,
    push_selected_pairs_clause,
};
use super::correlation::{describe_dunn_multiplicity_runs, describe_multiplicity_runs, effective_multiplicity_spec, result_has_posthoc_ci};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RmEstimator {
    None,
    ClassicalBalancedOls,
    CompoundSymmetryReml,
    UnstructuredReml,
    Ar1Reml,
}

/// Stated instead of the effect sizes when a computed result leaves them blank.
const UNDEFINED_EFFECT_SIZES: &str = " Effect sizes are undefined and not reported, because the response does not vary.";

fn resolve_one_way_rm_estimator(s: &OneWayAnovaSpec, res: &ResultSheet) -> RmEstimator {
    if !matches!(s.method, OneWayMethod::RepeatedMeasures { .. } | OneWayMethod::LognormalRepeatedMeasures { .. }) {
        return RmEstimator::None;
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

pub(crate) fn describe_one_way_anova(s: &OneWayAnovaSpec, res: &ResultSheet, source_ds: Option<&DataSheet>) -> Vec<ReportBlock> {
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
        OneWayMethod::RepeatedMeasures { .. } => describe_rm_one_way_header(s, res, s.effective_sphericity_correction()),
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
        OneWayMethod::LognormalRepeatedMeasures { .. } => {
            let df_lbl = df_method_label(s.df_method);
            match resolve_one_way_rm_estimator(s, res) {
                RmEstimator::Ar1Reml => vec![plain(format!(
                    "Strictly positive matched observations were natural-logarithm transformed and analyzed via a mixed-effects REML model with first-order autoregressive AR(1) residual covariance (corr = rho^|i-j|) and {df_lbl} degrees of freedom, reporting back-transformed geometric mean ratios."
                ))],
                RmEstimator::UnstructuredReml => vec![plain(format!(
                    "Strictly positive matched observations were natural-logarithm transformed and analyzed via a mixed-effects REML model with unstructured residual covariance and {df_lbl} degrees of freedom, reporting back-transformed geometric mean ratios."
                ))],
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
        OneWayMethod::RepeatedMeasures { .. } | OneWayMethod::LognormalRepeatedMeasures { .. } => {
            let rm_est = resolve_one_way_rm_estimator(s, res);
            let is_reml = matches!(rm_est, RmEstimator::CompoundSymmetryReml | RmEstimator::UnstructuredReml | RmEstimator::Ar1Reml);
            if !is_reml || s.compute_effect_sizes {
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
        RmEstimator::CompoundSymmetryReml => vec![plain(format!(
            "Matched subject blocks were analyzed via a compound-symmetry mixed-effects REML model with {df_lbl} degrees of freedom."
        ))],
        RmEstimator::ClassicalBalancedOls | RmEstimator::None => match sph_corr {
            RmSphericityCorrection::GreenhouseGeisser => vec![plain(
                "Matched subject blocks were analyzed via classical repeated-measures one-way ANOVA with the Geisser-Greenhouse sphericity correction applied to treatment degrees of freedom (reporting epsilon_GG, epsilon_HF, and Mauchly's sphericity test).",
            )],
            RmSphericityCorrection::HuynhFeldt => vec![plain(
                "Matched subject blocks were analyzed via classical repeated-measures one-way ANOVA with the Huynh-Feldt (1976) sphericity correction applied to treatment degrees of freedom (reporting epsilon_GG, epsilon_HF, and Mauchly's sphericity test).",
            )],
            RmSphericityCorrection::None => vec![plain(
                "Matched subject blocks were analyzed via classical repeated-measures one-way ANOVA assuming compound symmetry / sphericity (with Geisser-Greenhouse and Huynh-Feldt epsilon diagnostics reported).",
            )],
        },
    }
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
    let eff_mult = effective_multiplicity_spec(mult, res);
    match eff_mult.method {
        MultiplicityMethod::None => runs.push(plain("Their P values and confidence intervals are not adjusted for multiple comparisons.")),
        MultiplicityMethod::TukeyHsd => {
            let ci_note = if eff_mult.report_confidence_intervals && has_ci { " with multiplicity-adjusted confidence intervals" } else { "" };
            runs.extend(multiplicity_adjustment_clause(
                "Multiple comparisons used the Tukey-Kramer studentized range adjustment at ",
                false,
                &format_exact_float(eff_mult.threshold),
                format!("{ci_note}."),
            ));
        }
        _ => runs.extend(describe_multiplicity_runs(&eff_mult, has_ci)),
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
                runs.extend(describe_multiplicity_runs(&eff_mult, has_ci));
            }
        }
        OneWayMethod::RepeatedMeasures { .. } | OneWayMethod::LognormalRepeatedMeasures { .. } => {
            if matches!(
                eff_mult.method,
                MultiplicityMethod::GamesHowell | MultiplicityMethod::TamhaneT2 | MultiplicityMethod::DunnettT3 | MultiplicityMethod::DunnRankSum
            ) && matches!(res.status, ResultStatus::Failed { .. })
            {
                runs.push(plain(" The requested post-hoc procedure is incompatible with parametric repeated-measures ANOVA."));
                return;
            }
            if res.tabs.iter().any(|t| t.id == "run-blocked-contrasts") && eff_mult.method != MultiplicityMethod::LinearTrend {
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
                runs.extend(describe_multiplicity_runs(&eff_mult, has_ci));
            }
        }
        OneWayMethod::WelchAnova | OneWayMethod::LognormalWelch | OneWayMethod::BrownForsytheAndWelch | OneWayMethod::LognormalWelchBf => {
            append_welch_posthoc_runs(runs, &eff_mult, res, source_ds, has_ci);
        }
        OneWayMethod::KruskalWallis => {
            runs.push(plain(" "));
            runs.extend(describe_dunn_multiplicity_runs(&eff_mult, source_ds, "rank-sum"));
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
        runs.extend(describe_multiplicity_runs(&eff_mult, has_ci));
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
    if let Some(numbering) = res.analysis.level_numbering.first() {
        return numbering.labels();
    }
    if let Some(tab) = res.tabs.iter().find(|t| t.id == "ancova-adjusted-means")
        && !tab.row_labels.is_empty()
    {
        return tab.row_labels.clone();
    }
    let Some(ds) = source_ds else {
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
            let mut levels = Vec::new();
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
                if covs_ok && seen.insert(g_lbl.clone()) {
                    levels.push(g_lbl);
                }
            }
            if levels.len() >= 2 { levels } else { g_var.ordered_levels_with(&g_var.level_order).into_iter().map(|lv| lv.level).collect() }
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
            runs.extend(multiplicity_adjustment_clause(
                ". Multiple comparisons used unequal-variance Welch t comparisons versus the control group with heteroscedastic Dunnett loadings and Satterthwaite degrees of freedom at ",
                false,
                &thresh,
                format!("{ci_note}."),
            ));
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

fn append_control_clause(runs: &mut Vec<TextRun>, mult: &MultiplicitySpec, source_ds: Option<&DataSheet>) {
    if let Some(control_column) = mult.effective_control_column() {
        push_labeled_code(runs, " Control column for post-hoc comparisons: ", column_title_at(source_ds, control_column), ".");
    } else if let Some(pairs) = mult.selected_pairs.as_deref() {
        push_selected_pairs_clause(runs, format!(" Planned pairwise comparisons evaluated {} selected pair(s): ", pairs.len()), pairs, |i| {
            column_title_at(source_ds, i)
        });
    }
}

fn df_method_label(df_method: MixedModelDfMethod) -> &'static str {
    match df_method {
        MixedModelDfMethod::KenwardRoger => "Kenward-Roger",
        MixedModelDfMethod::Satterthwaite => "Satterthwaite",
    }
}

fn is_mv_three_way_rm(s: &FactorialAnovaSpec) -> bool {
    !s.multifactor_columns.is_empty() && s.three_way_rm_factors.is_some_and(|flags| flags.iter().any(|&f| f))
}

fn reml_hit_zero_boundary(res: &ResultSheet) -> bool {
    if !res.is_computed_readable() {
        return true;
    }
    let checklist_boundary = res.checklist.iter().any(|c| {
        c.assumption == "REML convergence and variance boundaries" && matches!(c.status, ChecklistStatus::Info | ChecklistStatus::Warn) && {
            let lower = c.explanation.to_ascii_lowercase();
            lower.contains("boundary") || lower.contains("singular") || lower.contains("at zero") || lower.contains("sigma^2 = 0")
        }
    });
    let footnote_boundary = res.tabs.iter().filter(|t| t.id == "mixed-reml").flat_map(|t| t.footnotes.iter()).any(|f| {
        f.contains("DropZeroRandomTerm policy") || f.contains("LegacyFallback policy") || f.contains("zero boundary") || f.contains("at zero")
    });
    checklist_boundary || footnote_boundary
}

fn resolve_factorial_rm_estimator(s: &FactorialAnovaSpec, res: &ResultSheet, source_ds: Option<&DataSheet>) -> RmEstimator {
    if is_mv_three_way_rm(s) {
        return RmEstimator::ClassicalBalancedOls;
    }
    if s.repeated_measures == RepeatedMeasuresDesign::None || !s.multifactor_columns.is_empty() {
        return RmEstimator::None;
    }
    let has_est_diag = |needle: &str| {
        res.checklist
            .iter()
            .any(|c| c.assumption == "Repeated-measures estimator" && c.diagnostic_metric.as_deref().is_some_and(|m| m.contains(needle)))
    };
    if res.tabs.iter().any(|t| t.id == "ar1-reml" || t.id == "ar1-reml-covariance" || t.id == "ar1-reml-correlation") || has_est_diag("AR(1)") {
        return RmEstimator::Ar1Reml;
    }
    if res.tabs.iter().any(|t| t.id == "unstructured-reml-covariance" || t.id == "unstructured-reml-correlation") || has_est_diag("Unstructured") {
        return RmEstimator::UnstructuredReml;
    }
    if res.tabs.iter().any(|t| t.id == "mixed-reml") || has_est_diag("Compound Symmetry") {
        return RmEstimator::CompoundSymmetryReml;
    }
    if res.tabs.iter().any(|t| t.id == "rm-sphericity") || has_est_diag("Classical") {
        return RmEstimator::ClassicalBalancedOls;
    }
    if s.residual_covariance == ResidualCovariance::Ar1 {
        return RmEstimator::Ar1Reml;
    }
    if s.residual_covariance == ResidualCovariance::Unstructured {
        return RmEstimator::UnstructuredReml;
    }
    if s.mixed_effects_reml || s.three_way {
        return RmEstimator::CompoundSymmetryReml;
    }
    if s.fit_reml_on_missing
        && let Some(TableArchetype::Grouped(grouped)) = source_ds.map(|ds| &ds.archetype)
        && grouped.has_missing_replicates()
    {
        return RmEstimator::CompoundSymmetryReml;
    }
    RmEstimator::ClassicalBalancedOls
}

pub(crate) fn describe_factorial_anova(s: &FactorialAnovaSpec, res: &ResultSheet, source_ds: Option<&DataSheet>) -> Vec<ReportBlock> {
    let design_label = if !s.multifactor_columns.is_empty() {
        let order = if s.formula.is_none() { format!(" (up to order-{} interactions)", s.max_interaction_order) } else { String::new() };
        format!("multifactor {}-way general linear model{order}", s.multifactor_columns.len())
    } else if s.three_way {
        String::from("three-way factorial ANOVA")
    } else {
        String::from("two-way factorial ANOVA")
    };
    let mv_three_way_rm = is_mv_three_way_rm(s);
    let rm_label = if mv_three_way_rm {
        "repeated measures on the specified within-subject factor(s)"
    } else {
        match s.repeated_measures {
            RepeatedMeasuresDesign::None => "no repeated-measures matching (all factors between-subjects)",
            RepeatedMeasuresDesign::RowFactorMatched => "repeated measures matched across the row factor",
            RepeatedMeasuresDesign::ColumnFactorMatched => "repeated measures matched across the column factor",
            RepeatedMeasuresDesign::BothFactorsMatched => "repeated measures matched across both row and column factors",
        }
    };
    let df_lbl = df_method_label(s.df_method);
    let rm_estimator = resolve_factorial_rm_estimator(s, res, source_ds);
    let is_reml = matches!(rm_estimator, RmEstimator::UnstructuredReml | RmEstimator::CompoundSymmetryReml | RmEstimator::Ar1Reml);
    let ss_label = match s.ss_type {
        // REML fits test every term adjusted for all others, whatever type is requested.
        SumOfSquaresType::TypeI if !is_reml => "Type I (sequential)",
        SumOfSquaresType::TypeI | SumOfSquaresType::TypeIII => "Type III (partial / marginal)",
    };
    let reml_text = match rm_estimator {
        RmEstimator::None => String::new(),
        RmEstimator::Ar1Reml => format!(
            " Repeated-measures correlations were modeled with a first-order autoregressive AR(1) residual covariance structure (corr = rho^|i-j|) estimated by restricted maximum likelihood (REML) with {df_lbl} degrees of freedom."
        ),
        RmEstimator::UnstructuredReml => format!(
            " Repeated-measures correlations were modeled with an unstructured residual covariance matrix estimated by Cholesky restricted maximum likelihood (REML) with {df_lbl} degrees of freedom."
        ),
        RmEstimator::CompoundSymmetryReml => format!(
            " Repeated-measures mixed-effects restricted maximum likelihood (REML) with compound-symmetry covariance and {df_lbl} degrees of freedom was fitted."
        ),
        RmEstimator::ClassicalBalancedOls => String::from(
            " Complete repeated-measures cells were analyzed using classical balanced repeated-measures ANOVA (OLS) with Mauchly, Greenhouse-Geisser, and Huynh-Feldt sphericity diagnostics.",
        ),
    };
    let mut runs = vec![plain(format!("Factorial comparisons used {design_label} with {ss_label} sums of squares and {rm_label}.{reml_text}"))];
    if let Some(resp) = s.response_column {
        push_labeled_code(&mut runs, " Response variable: ", column_title_at(source_ds, resp), ".");
    }
    if rm_estimator == RmEstimator::ClassicalBalancedOls
        && let Some(msg) = match s.sphericity_correction {
            RmSphericityCorrection::None => None,
            RmSphericityCorrection::GreenhouseGeisser => {
                Some(" Repeated-measures F-test P values applied the Greenhouse-Geisser (1959) epsilon sphericity correction.")
            }
            RmSphericityCorrection::HuynhFeldt => {
                Some(" Repeated-measures F-test P values applied the Huynh-Feldt / Lecoutre epsilon sphericity correction.")
            }
        }
    {
        runs.push(plain(msg));
    }
    if rm_estimator == RmEstimator::CompoundSymmetryReml
        && let Some(msg) = match s.reml_zero_variance_policy {
            RemlZeroVariancePolicy::BoundAtZero => None,
            RemlZeroVariancePolicy::Unbounded => Some(" REML random-effect variance components were estimated without a lower zero bound."),
            RemlZeroVariancePolicy::DropZeroRandomTerm if reml_hit_zero_boundary(res) => {
                Some(" Zero random-effect variance components in REML were dropped and the reduced model was refitted.")
            }
            RemlZeroVariancePolicy::LegacyFallback if reml_hit_zero_boundary(res) => {
                Some(" REML zero-variance boundary fits fell back to ordinary OLS fixed-effects ANOVA.")
            }
            RemlZeroVariancePolicy::DropZeroRandomTerm | RemlZeroVariancePolicy::LegacyFallback => None,
        }
    {
        runs.push(plain(msg));
    }
    if let Some(flags) = s.three_way_rm_factors {
        runs.push(plain(format!(
            " Explicit three-way repeated-measures topology flags [factor_0={}, factor_1={}, factor_2={}] were applied.",
            flags[0], flags[1], flags[2]
        )));
    }
    append_fitted_terms(&mut runs, s, res);
    let mode_uses_factor_target = factorial_mode_uses_factor_target(s.comparison_family_mode);
    append_factorial_family_mode_run(&mut runs, s, mode_uses_factor_target);
    for (enabled, msg) in [
        (s.swap_direction, " Pairwise contrast direction was reversed (B - A)."),
        (
            s.heteroscedasticity_test,
            " Residual heteroscedasticity was assessed via Spearman rank correlation of |residual| against predicted values.",
        ),
        (s.emit_consolidated_data_tab, " A consolidated tidy data tab was emitted."),
    ] {
        if enabled {
            runs.push(plain(msg));
        }
    }
    if s.compute_effect_sizes {
        let eta_cell = |t: &curvebook_doc::ResultTab| {
            let col = t.column_headers.iter().position(|h| h == "Partial eta squared")?;
            Some(t.rows.iter().any(|row| matches!(row.get(col), Some(ResultCell::Number { .. }))))
        };
        let undefined = res.is_computed_readable() && res.tabs.iter().find_map(eta_cell) == Some(false);
        runs.push(plain(if undefined {
            UNDEFINED_EFFECT_SIZES
        } else if is_reml {
            " Effect sizes are not reported for REML mixed-effects fits."
        } else {
            " Partial eta-squared and eta-squared effect sizes were calculated."
        }));
    }
    append_factorial_posthoc_runs(&mut runs, s, res, source_ds, mode_uses_factor_target);
    para(runs)
}

const fn factorial_mode_uses_factor_target(mode: FactorialComparisonFamilyMode) -> bool {
    matches!(
        mode,
        FactorialComparisonFamilyMode::Standard | FactorialComparisonFamilyMode::TwoFactorFamilies | FactorialComparisonFamilyMode::PerSliceFamilies
    )
}

fn append_factorial_family_mode_run(runs: &mut Vec<TextRun>, s: &FactorialAnovaSpec, mode_uses_factor_target: bool) {
    let has_single_target_factor = s.multiplicity.method != MultiplicityMethod::None
        && mode_uses_factor_target
        && (s.multiplicity.effective_control_column().is_some() || s.multiplicity.selected_pairs.is_some() || s.all_pairs_factor.is_some());
    match s.comparison_family_mode {
        FactorialComparisonFamilyMode::Standard => {}
        FactorialComparisonFamilyMode::CellsDifferingByOneFactor => {
            runs.push(plain(" Post-hoc comparisons restricted contrasts to cell means differing in one factor level."));
        }
        FactorialComparisonFamilyMode::PerSliceFamilies => {
            runs.push(plain(" Post-hoc multiplicity correction partitioned comparisons into per-slice simple-effect families."));
        }
        FactorialComparisonFamilyMode::TwoFactorFamilies => {
            if has_single_target_factor {
                runs.push(plain(" Post-hoc multiplicity correction pooled simple-effect comparisons for the targeted factor into a single family."));
            } else {
                runs.push(plain(" Post-hoc multiplicity correction partitioned comparisons into two-factor marginal families."));
            }
        }
        FactorialComparisonFamilyMode::SingleGrandFamily => {
            runs.push(plain(" Post-hoc multiplicity correction pooled all contrasts into a single grand family."));
        }
        FactorialComparisonFamilyMode::PreselectedPairs => {
            runs.push(plain(format!(" Post-hoc comparisons evaluated {} preselected cell pair(s).", s.preselected_pairs.len())));
        }
    }
}

fn append_factorial_posthoc_runs(
    runs: &mut Vec<TextRun>,
    s: &FactorialAnovaSpec,
    res: &ResultSheet,
    source_ds: Option<&DataSheet>,
    mode_uses_factor_target: bool,
) {
    runs.push(plain(" "));
    if s.multiplicity.method == MultiplicityMethod::None {
        runs.push(plain("Post-hoc pairwise comparisons were not requested (none computed)."));
        return;
    }
    let eff_mult = effective_multiplicity_spec(&s.multiplicity, res);
    runs.extend(describe_multiplicity_runs(&eff_mult, result_has_posthoc_ci(res)));
    if !mode_uses_factor_target {
        return;
    }
    if !s.multifactor_columns.is_empty()
        && let Some(TableArchetype::MultipleVariables(mv)) = source_ds.map(|ds| &ds.archetype)
    {
        append_mv_factorial_control_clause(runs, s, mv, &res.analysis.level_numbering);
    } else if let Some(ctrl_idx) = s.multiplicity.effective_control_column() {
        append_grouped_factorial_control_clause(runs, s, ctrl_idx, res, source_ds);
    } else if let Some(pairs) = s.multiplicity.selected_pairs.as_deref() {
        let is_three_way =
            s.three_way || matches!(source_ds.map(|ds| &ds.archetype), Some(TableArchetype::Grouped(g)) if g.three_way_grouping.is_some());
        let factor_desc = match (is_three_way, s.control_factor) {
            (false, Some(0)) | (true, Some(2)) => "row-factor",
            (false, Some(1)) => "column-factor",
            _ => "factor",
        };
        runs.push(plain(format!(" Planned pairwise comparisons evaluated {} selected {factor_desc} pair(s).", pairs.len())));
    } else if let Some(target_f) = s.all_pairs_factor {
        append_grouped_factorial_all_pairs_target_clause(runs, s, target_f, source_ds);
    }
}

/// Name the terms of the fitted model when they are not simply all main effects and interactions.
fn append_fitted_terms(runs: &mut Vec<TextRun>, s: &FactorialAnovaSpec, res: &ResultSheet) {
    let reduced_order = s.multifactor_columns.is_empty() && s.max_interaction_order < if s.three_way { 3 } else { 2 };
    if s.formula.is_none() && !reduced_order {
        return;
    }
    let terms: Vec<String> = if res.is_computed_readable() {
        res.scalars.iter().filter_map(|sc| sc.key.strip_suffix(": F")).map(String::from).collect()
    } else {
        Vec::new()
    };
    if !terms.is_empty() {
        runs.push(plain(" The fitted model contained only these terms: "));
        push_code_list(runs, terms);
        runs.push(plain("."));
    } else if s.formula.is_some() {
        runs.push(plain(" An explicit model formula selects the main effects and interactions in the model."));
    }
}

fn extract_executed_factorial_control_target(res: &ResultSheet) -> Option<(usize, String)> {
    if !res.is_computed_readable() {
        return None;
    }
    for tab in &res.tabs {
        let target_f = if tab.id == "multiple-comparisons-factor-a" {
            Some(0)
        } else if tab.id == "multiple-comparisons-factor-b" {
            Some(1)
        } else if let Some(rest) = tab.id.strip_prefix("multiple-comparisons-factor-") {
            rest.parse::<usize>().ok().and_then(|n| n.checked_sub(1))
        } else if let Some(rest) = tab.id.strip_prefix("multiple-comparisons-family-factor-") {
            rest.parse::<usize>().ok().and_then(|n| n.checked_sub(1))
        } else if let Some(rest) = tab.id.strip_prefix("multiple-comparisons-per-slice-factor-") {
            rest.parse::<usize>().ok().and_then(|n| n.checked_sub(1))
        } else {
            None
        };
        let Some(f_idx) = target_f else {
            continue;
        };
        for note in &tab.footnotes {
            if let Some(after) = note.split_once("against control level `").map(|(_, r)| r)
                && let Some((lbl, _)) = after.rsplit_once("` (index ")
            {
                return Some((f_idx, lbl.to_owned()));
            }
            if let Some(after) = note.split_once(" against `").map(|(_, r)| r)
                && let Some((lbl, _)) = after.rsplit_once('`')
            {
                return Some((f_idx, lbl.to_owned()));
            }
        }
    }
    None
}

fn append_grouped_factorial_control_clause(
    runs: &mut Vec<TextRun>,
    s: &FactorialAnovaSpec,
    ctrl_idx: usize,
    res: &ResultSheet,
    source_ds: Option<&DataSheet>,
) {
    // CB-1555: Prefer the exact resolved factor & control label recorded on the computed result
    // sheet (after dropping blank rows and applying 3-way factor order). When uncomputed and
    // `control_factor` is `None`, emit no clause rather than guessing from raw table dimensions.
    let is_three_way = s.three_way;
    if let Some((target_f, ctrl_lbl)) = extract_executed_factorial_control_target(res) {
        if is_three_way {
            match target_f {
                2 => push_labeled_code(runs, " Control row-factor level for post-hoc comparisons: ", ctrl_lbl, "."),
                f => push_labeled_code(runs, &format!(" Control factor-{} level for post-hoc comparisons: ", f + 1), ctrl_lbl, "."),
            }
        } else {
            match target_f {
                0 => push_labeled_code(runs, " Control row-factor level for post-hoc comparisons: ", ctrl_lbl, "."),
                1 => push_labeled_code(runs, " Control column-factor level for post-hoc comparisons: ", ctrl_lbl, "."),
                f => push_labeled_code(runs, &format!(" Control factor-{} level for post-hoc comparisons: ", f + 1), ctrl_lbl, "."),
            }
        }
        return;
    }

    match s.control_factor {
        Some(0) if !is_three_way => {
            let ctrl_lbl = match source_ds.map(|ds| &ds.archetype) {
                Some(TableArchetype::Grouped(g)) => {
                    g.row_titles.get(ctrl_idx).filter(|t| !t.trim().is_empty()).cloned().unwrap_or_else(|| format!("Row {}", ctrl_idx + 1))
                }
                _ => format!("Level {}", ctrl_idx + 1),
            };
            push_labeled_code(runs, " Control row-factor level for post-hoc comparisons: ", ctrl_lbl, ".");
        }
        Some(1) if !is_three_way => {
            push_labeled_code(runs, " Control column-factor level for post-hoc comparisons: ", column_title_at(source_ds, ctrl_idx), ".");
        }
        Some(f) => runs.push(plain(format!(" Control level {} targeted factor {}.", ctrl_idx + 1, f + 1))),
        None => {}
    }
}

fn append_grouped_factorial_all_pairs_target_clause(runs: &mut Vec<TextRun>, s: &FactorialAnovaSpec, target_f: usize, source_ds: Option<&DataSheet>) {
    let is_three_way = s.three_way || matches!(source_ds.map(|ds| &ds.archetype), Some(TableArchetype::Grouped(g)) if g.three_way_grouping.is_some());
    let prefix = if s.comparison_family_mode == FactorialComparisonFamilyMode::Standard {
        " All-pairwise marginal-mean comparisons targeted"
    } else {
        " Simple-effect comparisons targeted"
    };
    let factor_desc: String = if is_three_way {
        match (target_f, source_ds.map(|ds| &ds.archetype)) {
            (0, Some(TableArchetype::Grouped(g))) => g
                .three_way_grouping
                .as_ref()
                .map(|t| t.factor_1_name.trim())
                .filter(|n| !n.is_empty())
                .map_or_else(|| String::from("Factor A"), str::to_owned),
            (1, Some(TableArchetype::Grouped(g))) => g
                .three_way_grouping
                .as_ref()
                .map(|t| t.factor_2_name.trim())
                .filter(|n| !n.is_empty())
                .map_or_else(|| String::from("Factor B"), str::to_owned),
            (2, _) => String::from("the row factor"),
            _ => String::from("the selected factor"),
        }
    } else {
        match target_f {
            0 => String::from("the row factor"),
            1 => String::from("the column factor"),
            _ => String::from("the selected factor"),
        }
    };
    runs.push(plain(format!("{prefix} {factor_desc} (factor {}).", target_f + 1)));
}

fn append_mv_factorial_control_clause(
    runs: &mut Vec<TextRun>,
    s: &FactorialAnovaSpec,
    mv: &curvebook_doc::MultipleVariablesTable,
    numbering: &[curvebook_doc::LevelNumbering],
) {
    let factor_levels: Vec<Vec<String>> = s
        .multifactor_columns
        .iter()
        .enumerate()
        .map(|(factor, &col_idx)| {
            // The stored numbers count the stored numbering.
            if let Some(stored) = numbering.get(factor).filter(|n| n.columns == [col_idx]) {
                return stored.labels();
            }
            mv.variables
                .get(col_idx)
                .map(|var| var.ordered_levels_with(&var.level_order).into_iter().map(|lv| lv.level).collect())
                .unwrap_or_default()
        })
        .collect();

    if let Some(ctrl_idx) = s.multiplicity.effective_control_column() {
        let (target_f, ctrl_lbl) = if let Some(f) = s.control_factor {
            let lbl = factor_levels.get(f).and_then(|lv| lv.get(ctrl_idx)).cloned().unwrap_or_else(|| format!("Level {}", ctrl_idx + 1));
            (f, lbl)
        } else if let Some((f, lbl)) =
            factor_levels.iter().enumerate().find_map(|(f, lv)| (lv.len() >= 2).then(|| lv.get(ctrl_idx).cloned().map(|lbl| (f, lbl))).flatten())
        {
            (f, lbl)
        } else {
            (0, format!("Level {}", ctrl_idx + 1))
        };
        push_labeled_code(runs, &format!(" Control factor-{} level for post-hoc comparisons: ", target_f + 1), ctrl_lbl, ".");
    } else if let Some(pairs) = s.multiplicity.selected_pairs.as_deref() {
        let (target_f, levels) = if let Some(f) = s.control_factor {
            (Some(f), factor_levels.get(f))
        } else if let Some((f, lv)) =
            factor_levels.iter().enumerate().find(|(_, lv)| lv.len() >= 2 && pairs.iter().all(|&(a, b)| lv.get(a).is_some() && lv.get(b).is_some()))
        {
            (Some(f), Some(lv))
        } else {
            (None, None)
        };
        let factor_desc = target_f.map_or_else(|| String::from("factor"), |f| format!("factor-{}", f + 1));
        push_selected_pairs_clause(
            runs,
            format!(" Planned pairwise comparisons evaluated {} selected {factor_desc} pair(s): ", pairs.len()),
            pairs,
            |idx| levels.and_then(|lv| lv.get(idx)).cloned().unwrap_or_else(|| format!("Level {}", idx + 1)),
        );
    } else if let Some(target_f) = s.all_pairs_factor {
        let prefix = if s.comparison_family_mode == FactorialComparisonFamilyMode::Standard {
            " All-pairwise marginal-mean comparisons targeted"
        } else {
            " Simple-effect comparisons targeted"
        };
        if let Some(title) = s.multifactor_columns.get(target_f).and_then(|&c| mv.variables.get(c)).map(|v| v.title.trim()).filter(|t| !t.is_empty())
        {
            push_labeled_code(runs, &format!("{prefix} factor "), title.to_owned(), &format!(" (factor {}).", target_f + 1));
        } else {
            runs.push(plain(format!("{prefix} factor {}.", target_f + 1)));
        }
    }
}

pub(crate) fn describe_nested(s: &NestedAnalysisSpec, res: &ResultSheet, source_ds: Option<&DataSheet>) -> Vec<ReportBlock> {
    let test_name = if s.two_group_t_test { "nested hierarchical t-test" } else { "nested hierarchical one-way ANOVA" };
    let df_lbl = df_method_label(s.df_method);
    let mut runs = vec![plain(format!(
        "Subcolumn technical/biological replicates nested within clusters were analyzed via a {test_name} (mixed-effects REML variance decomposition of cluster vs. residual variance with {df_lbl} denominator degrees of freedom). "
    ))];
    if s.two_group_t_test {
        runs.push(plain("Post-hoc pairwise comparisons were not computed because the nested t-test compares only two groups."));
        return vec![ReportBlock::Paragraph(runs)];
    }
    if s.multiplicity.method == MultiplicityMethod::None {
        runs.push(plain("Post-hoc pairwise comparisons were not requested (none computed)."));
        return vec![ReportBlock::Paragraph(runs)];
    }
    let has_posthoc_tab = res.tabs.iter().any(|t| t.id == "multiple-comparisons" || t.id == "linear-trend");
    let fewer_than_three = if res.is_computed_readable() {
        !has_posthoc_tab
    } else if let Some(ds) = source_ds {
        let count = if res.analysis.selected_data_sets.is_empty() { ds.archetype.column_count() } else { res.analysis.selected_data_sets.len() };
        count < 3
    } else {
        false
    };
    if fewer_than_three {
        runs.push(plain("Post-hoc pairwise comparisons were not computed because fewer than three groups were analyzed."));
    } else if s.multiplicity.method == MultiplicityMethod::LinearTrend {
        runs.push(plain("A post-hoc test for linear trend across ordered group means was performed."));
    } else {
        append_control_clause(&mut runs, &s.multiplicity, source_ds);
        if s.multiplicity.effective_control_column().is_some() || s.multiplicity.selected_pairs.is_some() {
            runs.push(plain(" "));
        }
        let eff_mult = effective_multiplicity_spec(&s.multiplicity, res);
        runs.extend(describe_multiplicity_runs(&eff_mult, result_has_posthoc_ci(res)));
    }
    vec![ReportBlock::Paragraph(runs)]
}
