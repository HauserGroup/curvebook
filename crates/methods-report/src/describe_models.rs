//! Contingency, survival, competing-risks, diagnostic, GLM, and multivariate narratives.

use std::fmt::Write as _;

use curvebook_doc::{
    AnalysisSpec, ClusterDirection, ClusterDistance, ClusterLinkage, CmhSpec, CompetingRisksSpec, ContingencyMethod, ContingencySpec,
    CorrelationMethod, CoxTieMethod, DataSheet, GlmDispersionMode, GlmFamily, GlmSpec, GlmWeightSpec, KMeansAlgorithm, KappaWeighting,
    MultiplicityMethod, MultiplicitySpec, MultivariateSpec, PassingBablokSpec, PcaRetentionRule, RegressionCiMethod, ResultCell, ResultSheet,
    ResultStatus, RocCiMethod, RocSpec, RuntimePValueMethod, SurvivalAnalysisSpec, SurvivalOtherValuePolicy, TableArchetype,
};
use curvebook_math::SafeClamp;

use super::describe_groups::{describe_multiplicity_runs, describe_non_anova_multiplicity_runs};
use super::{
    ReportBlock, TextRun, code, column_title_at, format_exact_float, math_pm, multiplicity_adjustment_clause, para, plain, plain_para,
    push_code_list, push_labeled_code,
};

pub(super) fn describe_competing_risks(s: &CompetingRisksSpec, res: &ResultSheet, source_ds: Option<&DataSheet>) -> Vec<ReportBlock> {
    let ci_desc = if s.log_log_ci {
        "complementary log-log transformed confidence intervals (Choudhury 2002)"
    } else {
        "linear symmetric Wald confidence intervals clipped to [0, 1]"
    };
    let gray_clause = if !res.is_computed_readable() || res.tabs.iter().any(|t| t.id == "cr-gray-test") {
        format!(
            " Between-group equality of primary-event CIFs was evaluated using Gray's K-sample weighted subdistribution test (Gray 1988; Fine & Gray 1999) with weight exponent rho = {}.",
            format_exact_float(s.gray_rho)
        )
    } else {
        String::from(" A single cohort was analyzed without between-group hypothesis testing.")
    };
    let mut runs = vec![plain(format!(
        "Cumulative incidence functions (CIF) in the presence of competing risks were estimated nonparametrically via the Aalen-Johansen estimator (Aalen & Johansen 1978) with Greenwood/Marubini-Valsecchi standard errors and {ci_desc}, encoding censored = {}, primary event = {}, and competing event = {}.{gray_clause}",
        format_exact_float(s.censored_code),
        format_exact_float(s.primary_event_code),
        s.competing_event_code.map_or_else(|| String::from("all other non-censored codes"), format_exact_float),
    ))];
    for (label, col) in [(" Time column: ", s.time_column), (" Status column: ", s.status_column), (" Group column: ", s.group_column)] {
        if let Some(c) = col {
            push_labeled_code(&mut runs, label, column_title_at(source_ds, c), ".");
        }
    }
    para(runs)
}

pub(super) fn describe_cmh(s: &CmhSpec, source_ds: Option<&DataSheet>) -> Vec<ReportBlock> {
    let cc_desc = if s.continuity_correction {
        "with the 0.5 continuity correction (primary) and without continuity correction"
    } else {
        "without continuity correction (primary) and with the 0.5 continuity correction"
    };
    let mut runs = vec![plain(format!(
        "Stratified 2 x 2 x K contingency tables were analyzed using the Cochran-Mantel-Haenszel (CMH) conditional independence chi-square test {cc_desc} (Mantel & Haenszel 1959). The common Mantel-Haenszel odds ratio and its variance-stabilized confidence interval were estimated via the Robins-Breslow-Greenland (1986) variance estimator, and homogeneity of odds ratios across strata was assessed via the Breslow-Day test with Tarone's adjustment (Tarone 1985)."
    ))];
    if let (Some(ec), Some(oc), Some(sc)) = (s.exposure_column, s.outcome_column, s.stratum_column) {
        push_labeled_code(&mut runs, " Columns: exposure ", column_title_at(source_ds, ec), "");
        push_labeled_code(&mut runs, ", outcome ", column_title_at(source_ds, oc), "");
        push_labeled_code(&mut runs, ", stratum ", column_title_at(source_ds, sc), "");
        if let Some(cc) = s.count_column {
            push_labeled_code(&mut runs, ", count ", column_title_at(source_ds, cc), "");
        }
        runs.push(plain("."));
    }
    para(runs)
}

pub(super) fn describe_passing_bablok(s: &PassingBablokSpec, source_ds: Option<&DataSheet>) -> Vec<ReportBlock> {
    para(vec![
        plain("Nonparametric Passing-Bablok method-comparison regression of "),
        code(super::passing_bablok_column_title(source_ds, s.y_column)),
        plain(" against "),
        code(super::passing_bablok_column_title(source_ds, s.x_column)),
        plain(
            " computed the shifted median of valid pairwise slopes and median intercept, with rank-based confidence intervals and CUSUM linearity testing against the fitted regression line.",
        ),
    ])
}

fn contingency_table_is_2x2(spec: &AnalysisSpec, source_ds: Option<&DataSheet>, res: &ResultSheet) -> bool {
    if let Some(ds) = source_ds {
        return match &ds.archetype {
            TableArchetype::Contingency(t) => {
                let n_cols = if spec.selected_data_sets.is_empty() {
                    t.data_sets.len()
                } else {
                    spec.selected_data_sets.iter().filter(|&&idx| idx < t.data_sets.len()).count()
                };
                t.row_count() == 2 && n_cols == 2
            }
            _ => false,
        };
    }
    res.tabs.iter().any(|tab| tab.id == "contingency-effects")
}

fn append_chi_square_adequacy(runs: &mut Vec<TextRun>) {
    runs.extend([
        plain(" Asymptotic chi-square adequacy assumes expected cell counts "),
        math_pm("E >= 5", "E \\ge 5"),
        plain(" (verified in assumption diagnostics)."),
    ]);
}

pub(super) fn describe_contingency(s: &ContingencySpec, spec: &AnalysisSpec, source_ds: Option<&DataSheet>, res: &ResultSheet) -> Vec<ReportBlock> {
    if matches!(source_ds.map(|ds| &ds.archetype), Some(TableArchetype::PartsOfWhole(_)))
        && matches!(s.method, ContingencyMethod::PearsonChiSquare { .. } | ContingencyMethod::LikelihoodRatioG2)
    {
        let gof_name = match s.method {
            ContingencyMethod::LikelihoodRatioG2 => "one-way likelihood-ratio G-squared goodness-of-fit test",
            _ => "one-way chi-square goodness-of-fit test",
        };
        let mut runs = vec![plain(format!("Part-of-whole frequencies were evaluated using a {gof_name}."))];
        if let Some(props) = &s.expected_proportions {
            let formatted: Vec<String> = props.iter().map(|&p| format_exact_float(p)).collect();
            runs.push(plain(format!(" Expected counts were parameterized from custom ratios ({}, normalized to unit sum).", formatted.join(", "))));
        } else {
            runs.push(plain(" Uniform equal expected proportions were assumed across slices."));
        }
        append_chi_square_adequacy(&mut runs);
        return para(runs);
    }

    let is_2x2 = contingency_table_is_2x2(spec, source_ds, res);
    let test_desc = match s.method {
        ContingencyMethod::CohenKappa { weighting } => {
            let weight_desc = match weighting {
                KappaWeighting::Unweighted => "unweighted nominal agreement (identity weights)",
                KappaWeighting::Linear => "linear ordinal agreement weights (1 - |i - j| / (K - 1))",
                KappaWeighting::Quadratic => "quadratic Fleiss-Cohen ordinal agreement weights (1 - ((i - j) / (K - 1))^2)",
            };
            return plain_para(format!(
                "Inter-rater agreement across square K x K classifications was quantified using Cohen's kappa with {weight_desc}, reporting observed agreement P_o, chance-expected agreement P_e, asymptotic standard error, Wald confidence interval, and a normal Z-test against kappa = 0."
            ));
        }
        ContingencyMethod::FleissKappa => {
            return plain_para(
                "Multi-rater nominal agreement across fixed rater counts per subject was evaluated using Fleiss' chance-corrected kappa (reporting overall P_bar, chance-expected agreement P_e, asymptotic standard error, confidence interval, and Z-test against kappa = 0, alongside category-wise conditional kappa estimates).",
            );
        }
        ContingencyMethod::ExactBinomial => {
            let p0 = format_exact_float(s.null_proportion.unwrap_or(0.5));
            return plain_para(format!(
                "Binary successes versus total trials were compared against the null proportion p0 = {p0} using an exact one-sample binomial test (reporting Sterne and doubled-tail two-sided P values alongside one-sided lower/upper exact tail probabilities), with exact Clopper-Pearson, Wilson score, and Agresti-Coull binomial proportion confidence intervals."
            ));
        }
        ContingencyMethod::PearsonChiSquare { yates_continuity: true } if is_2x2 => {
            String::from("Pearson's chi-square contingency test with Yates' continuity correction for 2x2 tables")
        }
        ContingencyMethod::PearsonChiSquare { .. } => String::from("Pearson's chi-square contingency test"),
        ContingencyMethod::LikelihoodRatioG2 => String::from("Likelihood-ratio G-squared contingency test"),
        ContingencyMethod::FisherExact => match res.runtime_p_value_method() {
            Some(curvebook_doc::RuntimePValueMethod::MonteCarloPermutation { evaluations, seed }) => {
                let seed_clause = seed.map_or_else(String::new, |val| format!(", seed = {val}"));
                format!("Fisher's exact test evaluated by deterministic Monte Carlo permutation ({evaluations} draws{seed_clause})")
            }
            Some(curvebook_doc::RuntimePValueMethod::AsymptoticChiSquare) => {
                let reason = if res.checklist.iter().any(|c| c.assumption == "Fisher exact large-table fallback") {
                    "because the table exceeds 4,096 cells"
                } else if let Some(item) = res.checklist.iter().find(|c| c.assumption == "Fisher exact large-N fallback") {
                    if item.explanation.contains("50,000") {
                        "because N > 50,000 for an R x C table"
                    } else if item.explanation.contains("1,000,000") {
                        "because N > 1,000,000"
                    } else {
                        "because the table exceeded exact-test size limits"
                    }
                } else if is_2x2 {
                    "because N > 1,000,000"
                } else {
                    "because the R x C table exceeded exact-test size limits (N > 50,000 or > 4,096 cells)"
                };
                format!("asymptotic Pearson's chi-square contingency test (automatic fallback from Fisher's exact test {reason})")
            }
            _ => String::from("Fisher's exact conditional hypergeometric test"),
        },
        ContingencyMethod::BarnardExact => {
            String::from("Barnard's unconditional exact score test maximizing nuisance probability across pi in [0, 1] without fixing both margins")
        }
        ContingencyMethod::CochranArmitageTrend => String::from("Cochran-Armitage chi-square test for ordered trend across columns"),
        ContingencyMethod::McNemarPaired => String::from("McNemar's test for paired discordant binary proportions"),
    };

    let mut runs = vec![plain(format!("Categorical counts were evaluated using {test_desc}."))];
    if s.compute_odds_and_risk_ratios && is_2x2 {
        runs.push(plain(
            " For 2x2 tables, effect sizes included the odds ratio and reciprocal odds ratio (1/OR, Baptista-Pike exact CI), relative risk (Koopman asymptotic score CI), risk difference (Newcombe score CI), and number needed to treat (NNT).",
        ));
    }
    if s.compute_sensitivity_specificity && is_2x2 {
        let executed_cp = if res.is_computed_readable() {
            res.tabs
                .iter()
                .find(|t| t.id == "contingency-ratios")
                .map_or(s.diagnostic_ci_method == curvebook_doc::DiagnosticCiMethod::ClopperPearson, |t| {
                    t.row_labels.iter().any(|l| l.contains("Clopper-Pearson"))
                })
        } else {
            s.diagnostic_ci_method == curvebook_doc::DiagnosticCiMethod::ClopperPearson
        };
        let ci_desc = if executed_cp { "exact Clopper-Pearson (1934) intervals" } else { "Wilson score intervals" };
        runs.push(plain(format!(
            " Diagnostic accuracy metrics (sensitivity, specificity, PPV, NPV) were computed for the 2x2 table with {ci_desc}."
        )));
    }
    if s.compute_phi_and_cramers_v {
        runs.push(plain(" Association strength was quantified with phi / Cramer's V."));
    }
    if matches!(s.method, ContingencyMethod::PearsonChiSquare { .. } | ContingencyMethod::LikelihoodRatioG2 | ContingencyMethod::CochranArmitageTrend)
    {
        append_chi_square_adequacy(&mut runs);
    }
    para(runs)
}

fn append_custom_status_coding_run(
    runs: &mut Vec<TextRun>,
    event_code: Option<f64>,
    censored_code: Option<f64>,
    treat_other_as: SurvivalOtherValuePolicy,
) {
    if event_code.is_some() || censored_code.is_some() || treat_other_as != SurvivalOtherValuePolicy::Exclude {
        let ev = event_code.map_or_else(|| String::from("1"), format_exact_float);
        let cen = censored_code.map_or_else(|| String::from("0"), format_exact_float);
        let other_lbl = match treat_other_as {
            SurvivalOtherValuePolicy::Exclude => "excluded",
            SurvivalOtherValuePolicy::Censor => "treated as right-censored",
            SurvivalOtherValuePolicy::Event => "treated as events",
        };
        runs.push(plain(format!(" Custom status coding used event={ev}, censored={cen} (other values {other_lbl}).")));
    }
}

pub(super) fn describe_survival(s: &SurvivalAnalysisSpec, res: &ResultSheet, source_ds: Option<&DataSheet>) -> Vec<ReportBlock> {
    match s {
        SurvivalAnalysisSpec::KaplanMeier {
            log_rank_mantel_cox,
            gehan_breslow_wilcoxon,
            trend_test,
            asymmetrical_greenwood_ci,
            multiplicity,
            mv_time_column,
            mv_status_column,
            mv_group_column,
            event_code,
            censored_code,
            treat_other_as,
            ratio_median_ci,
            mv_status_columns,
            mv_group_columns,
            compute_rmst,
            rmst_horizon,
        } => {
            let ci_mode = if *asymmetrical_greenwood_ci {
                "asymmetrical log-log transformed Greenwood confidence intervals"
            } else {
                "linear Greenwood standard-error confidence intervals"
            };
            let tests: Vec<&str> = [
                (*log_rank_mantel_cox, "Mantel-Cox log-rank test"),
                (*gehan_breslow_wilcoxon, "Gehan-Breslow-Wilcoxon early-weighted test"),
                (*trend_test, "log-rank test for trend"),
            ]
            .into_iter()
            .filter_map(|(on, lbl)| on.then_some(lbl))
            .collect();
            let tests_text = if tests.is_empty() { String::from("no inter-cohort hypothesis test selected") } else { tests.join(", ") };

            let mut runs = vec![plain(format!(
                "Time-to-event distributions with right-censoring were estimated by the Kaplan-Meier product-limit method using {ci_mode}. Survival curves were compared via {tests_text}, reporting median survival times, numbers at risk, and hazard ratios (log-rank and Mantel-Haenszel for two cohorts)."
            ))];
            if let (Some(tc), Some(sc)) = (mv_time_column, mv_status_column) {
                let g_lbl = mv_group_column.map_or_else(|| String::from("none"), |gc| column_title_at(source_ds, gc));
                push_labeled_code(&mut runs, " Extracted from multivariable columns: time=", column_title_at(source_ds, *tc), "");
                push_labeled_code(&mut runs, ", status=", column_title_at(source_ds, *sc), "");
                push_labeled_code(&mut runs, ", group=", g_lbl, ".");
            }
            append_custom_status_coding_run(&mut runs, *event_code, *censored_code, *treat_other_as);
            if *ratio_median_ci {
                runs.push(plain(" Ratio of median survival times with confidence interval was computed."));
            }
            if *compute_rmst {
                let tau_desc = match rmst_horizon {
                    Some(tau) => format!("a user-specified horizon tau = {}", format_exact_float(*tau)),
                    None => match res.lookup_scalar("RMST horizon (tau)", None) {
                        Some(tau) => format!("the default horizon tau = {} (smallest cohort maximum follow-up time)", format_exact_float(tau)),
                        None => String::from("the default horizon (smallest cohort maximum follow-up time)"),
                    },
                };
                runs.push(plain(format!(
                    " Restricted mean survival time (RMST) up to {tau_desc} was estimated by integrating the Kaplan-Meier curve with Greenwood-type variance (Klein & Moeschberger 2003), with between-group RMST differences and log-scale RMST ratios (Royston & Parmar 2013; Uno et al. 2014)."
                )));
            }
            if !mv_status_columns.is_empty() || !mv_group_columns.is_empty() {
                runs.push(plain(format!(
                    " Multi-endpoint/stratified multivariable extraction used {} status column(s) and {} grouping column(s).",
                    mv_status_columns.len().max(usize::from(mv_status_column.is_some())),
                    mv_group_columns.len().max(usize::from(mv_group_column.is_some()))
                )));
            }
            let has_explicit_multiplicity =
                multiplicity.method != MultiplicityMethod::None || multiplicity.selected_pairs.is_some() || multiplicity.control_column.is_some();
            if res.is_computed_readable() && !res.tabs.iter().any(|t| t.id == "survival-pairwise") {
                if has_explicit_multiplicity {
                    runs.push(plain(" Fewer than three active cohorts were analyzed, so pairwise log-rank post-hoc comparisons were not computed."));
                }
            } else if res.is_computed_readable()
                || has_explicit_multiplicity
                || source_ds.is_none_or(|ds| {
                    SurvivalAnalysisSpec::km_effective_cohort_count(ds, &res.analysis.selected_data_sets, *mv_group_column, mv_group_columns, false)
                        >= 3
                })
            {
                runs.extend(describe_survival_pairwise_runs(multiplicity, source_ds, res.analysis.level_numbering.first()));
            }
            para(runs)
        }
        SurvivalAnalysisSpec::CoxProportionalHazards {
            time_column,
            status_column,
            predictor_columns,
            tie_method,
            formula,
            covariate_profiles,
            nested_comparison,
            emit_cox_snell_residuals,
            ci_method,
            event_code,
            censored_code,
            treat_other_as,
            ..
        } => {
            let tie_lbl = match tie_method {
                CoxTieMethod::Breslow => "Breslow",
                CoxTieMethod::Efron => "Efron",
                CoxTieMethod::Exact => "Exact",
            };
            let mut runs = vec![
                plain("Semi-parametric Cox proportional hazards regression modeled time "),
                code(column_title_at(source_ds, *time_column)),
                plain(" and event status "),
                code(column_title_at(source_ds, *status_column)),
                plain(" across predictors ("),
            ];
            push_code_list(&mut runs, predictor_columns.iter().map(|&c| column_title_at(source_ds, c)));
            runs.push(plain(format!(
                ") using {tie_lbl} tie handling. Reported outputs include regression coefficients (beta), Wald z-statistics, hazard ratios with confidence intervals, Harrell's concordance index (C-index), likelihood-ratio omnibus test, and Schoenfeld residual proportional-hazards tests."
            )));
            if *ci_method == RegressionCiMethod::ProfileLikelihood {
                let recorded_ci = if res.is_computed_readable() { tab_first_row_text(res, "cox-beta-cis", "CI method") } else { None };
                let non_converged = res.is_computed_readable() && res.scalars.iter().any(|sc| sc.key == "Converged" && sc.value == 0.0);
                if recorded_ci == Some("Wald") {
                    if non_converged {
                        runs.push(plain(
                            " Profile-likelihood confidence intervals were requested, but the Cox fit did not converge; asymptotic Wald confidence intervals were used where estimable and non-estimable SE/Wald/CI bounds were omitted.",
                        ));
                    } else {
                        runs.push(plain(
                            " Profile-likelihood confidence intervals were requested, but asymptotic Wald confidence intervals were reported as a fallback.",
                        ));
                    }
                } else {
                    runs.push(plain(" Hazard-ratio and coefficient confidence intervals used asymmetrical profile partial likelihood."));
                }
            }
            for (on, msg) in [
                (formula.is_some(), " An explicit model formula specified interaction/nonlinear covariate terms."),
                (nested_comparison.is_some(), " Nested model comparison evaluated a partial-likelihood ratio test against a reduced specification."),
                (*emit_cox_snell_residuals, " Cox-Snell and covariate residual diagnostics were emitted."),
            ] {
                if on {
                    runs.push(plain(msg));
                }
            }
            if !covariate_profiles.is_empty() {
                runs.push(plain(format!(" Predicted survival curves were generated for {} covariate profile(s).", covariate_profiles.len())));
            }
            append_custom_status_coding_run(&mut runs, *event_code, *censored_code, *treat_other_as);
            para(runs)
        }
    }
}

fn append_survival_scoped_adjustment(runs: &mut Vec<TextRun>, mult: &MultiplicitySpec, thresh: &str) {
    match mult.method {
        MultiplicityMethod::FisherLsd => {
            runs.push(plain(" reported unadjusted Fisher's LSD P values without familywise error control."));
        }
        m if m.is_pairwise_adjustment() => {
            let eff_spec = MultiplicitySpec { report_confidence_intervals: false, ..mult.clone() };
            runs.push(plain(": "));
            runs.extend(describe_multiplicity_runs(&eff_spec, false));
        }
        MultiplicityMethod::TamhaneT2 => {
            runs.extend(multiplicity_adjustment_clause(" used Sidak FWER adjustment at ", false, thresh, "."));
        }
        _ => {
            runs.extend(multiplicity_adjustment_clause(" used Bonferroni FWER adjustment at ", false, thresh, "."));
        }
    }
}

pub(super) fn describe_survival_pairwise_runs(
    mult: &MultiplicitySpec,
    source_ds: Option<&DataSheet>,
    cohorts: Option<&curvebook_doc::LevelNumbering>,
) -> Vec<TextRun> {
    let thresh = format_exact_float(mult.threshold);
    let mut runs = vec![plain(" For "), math_pm(">= 3", "\\ge 3"), plain(" cohorts, ")];
    if let Some(pairs) = mult.selected_pairs.as_deref() {
        runs.push(plain(format!("pairwise log-rank comparisons across {} selected cohort pair(s)", pairs.len())));
        append_survival_scoped_adjustment(&mut runs, mult, &thresh);
        return runs;
    }
    if let Some(control_column) = mult.effective_control_column() {
        // Cohorts are levels on a Multiple Variables table and columns on a Survival table.
        let is_mv = matches!(source_ds.map(|ds| &ds.archetype), Some(curvebook_doc::TableArchetype::MultipleVariables(_)));
        let control = match cohorts.and_then(|n| n.label(control_column)) {
            Some(label) => label,
            None if is_mv => format!("Group {}", control_column + 1),
            None => column_title_at(source_ds, control_column),
        };
        push_labeled_code(&mut runs, "pairwise log-rank comparisons against control cohort ", control, "");
        append_survival_scoped_adjustment(&mut runs, mult, &thresh);
        return runs;
    }
    match mult.method {
        MultiplicityMethod::None | MultiplicityMethod::FisherLsd => {
            runs.extend(describe_non_anova_multiplicity_runs(
                mult,
                "pairwise log-rank comparisons across all cohort pairs were reported without multiplicity adjustment.",
                "pairwise log-rank comparisons across all cohort pairs reported unadjusted Fisher's LSD P values without familywise error control.",
                None,
            ));
        }
        m if m.is_pairwise_adjustment() => {
            runs.push(plain("pairwise log-rank comparisons used "));
            let mut mult_runs = describe_non_anova_multiplicity_runs(mult, "", "", None);
            if let Some(TextRun::Plain(text)) = mult_runs.first_mut()
                && let Some(stripped) = text.strip_prefix("Multiple comparisons used ")
            {
                *text = stripped.to_owned();
            }
            runs.extend(mult_runs);
        }
        _ => {
            runs.extend(multiplicity_adjustment_clause(
                "pairwise log-rank comparisons across all cohort pairs mapped the ANOVA/rank post-hoc setting to Bonferroni FWER adjustment at ",
                false,
                &thresh,
                ".",
            ));
        }
    }
    runs
}

fn tab_first_row_text<'a>(res: &'a ResultSheet, tab_id: &str, header: &str) -> Option<&'a str> {
    let tab = res.tabs.iter().find(|t| t.id == tab_id)?;
    let col_idx = tab.column_headers.iter().position(|h| h == header)?;
    match tab.rows.first()?.get(col_idx) {
        Some(ResultCell::Text(txt)) if !txt.trim().is_empty() => Some(txt.trim()),
        _ => None,
    }
}

pub(super) fn describe_roc(s: &RocSpec, res: &ResultSheet) -> Vec<ReportBlock> {
    let recorded_ci = if res.is_computed_readable() { tab_first_row_text(res, "roc-summary", "CI method") } else { None };

    let ci_method = match recorded_ci {
        Some("Wilson score") => "Wilson score interval",
        Some("DeLong (1988)") => "DeLong (1988) nonparametric variance estimation",
        Some("Hanley-McNeil (1982)") => "Hanley-McNeil (1982) binomial standard-error approximation",
        Some("Newcombe (2006) score") => "Newcombe (2006) score-type confidence interval",
        Some(other) => other,
        None => match s.ci_method {
            RocCiMethod::DeLong => "DeLong nonparametric variance estimation",
            RocCiMethod::HanleyMcNeil => "Hanley-McNeil binomial standard-error approximation",
            RocCiMethod::Newcombe => "Newcombe (2006) score-type confidence interval",
        },
    };
    let p_clause = match res.runtime_p_value_method() {
        Some(RuntimePValueMethod::DeLongZ) => String::from(" and P values against AUC = 0.5 via the DeLong z-test"),
        Some(RuntimePValueMethod::HanleyMcNeilZ) => String::from(" and P values against AUC = 0.5 via the Hanley-McNeil z-test"),
        Some(RuntimePValueMethod::NewcombeScore) => String::from(" and P values against AUC = 0.5 via the Newcombe score test at AUC = 0.5"),
        Some(RuntimePValueMethod::ExactMannWhitneyRank) => String::from(" and P values against AUC = 0.5 via the exact Mann-Whitney rank test"),
        Some(RuntimePValueMethod::AsymptoticMannWhitneyRank) => {
            String::from(" and P values against AUC = 0.5 via the asymptotic Mann-Whitney rank test")
        }
        _ => String::new(),
    };
    let prespec_clause = match s.prespecified_cutpoint {
        Some(c) => format!(
            " Sensitivity and specificity with Wilson (1927) score confidence intervals were evaluated at the pre-specified cutpoint >= {}.",
            format_exact_float(c)
        ),
        None => String::new(),
    };
    let optimism_clause = if res.is_computed_readable()
        && res.checklist.iter().any(|c| c.assumption == "Youden J cutpoint (exploratory)" && c.explanation.contains("Ewald 2006"))
    {
        " Because min(n_cases, n_controls) <= 50, in-sample sensitivity and specificity at the data-driven Youden's J cutpoint carry optimism bias (Ewald 2006)."
    } else {
        ""
    };
    vec![ReportBlock::Paragraph(vec![plain(format!(
        "Diagnostic discrimination was quantified via Receiver Operating Characteristic (ROC) curve analysis, computing sensitivity, specificity, an exploratory (post-selection) Youden's J cutpoint, and area under the curve (AUC) with confidence intervals via {ci_method}{p_clause}.{prespec_clause}{optimism_clause}"
    ))])]
}

pub(super) fn describe_glm(s: &GlmSpec, res: &ResultSheet, source_ds: Option<&DataSheet>) -> Vec<ReportBlock> {
    let family_desc = match s.family {
        GlmFamily::Linear => {
            "ordinary least-squares multiple linear regression (with F-test, adjusted R^2, AICc, Durbin-Watson autocorrelation, and Cook's distance)"
        }
        GlmFamily::Logistic => {
            "multiple logistic regression via iteratively reweighted least squares (reporting log-odds beta, Wald z, odds ratios with CIs, McFadden/Nagelkerke/Tjur pseudo-R^2, Hosmer-Lemeshow goodness of fit, and ROC AUC)"
        }
        GlmFamily::Poisson => {
            "log-link Poisson regression via iteratively reweighted least squares (reporting incidence rate ratios with CIs, deviance, AICc, and Pearson dispersion)"
        }
        GlmFamily::NegativeBinomial => {
            "log-link Negative Binomial (NB2) regression via alternating iteratively reweighted least squares and profile-likelihood dispersion estimation (reporting theta with SE, incidence rate ratios with CIs, deviance, AICc, and boundary-mixture Poisson-vs-NB likelihood ratio test)"
        }
    };
    let resp_lbl = column_title_at(source_ds, s.response_column);
    let vif_note = if s.compute_vif { " Predictor multicollinearity was evaluated using Variance Inflation Factors (VIF)." } else { "" };
    let mut runs = vec![plain("Multivariable modeling of response "), code(resp_lbl), plain(" on predictors (")];
    push_code_list(&mut runs, s.predictor_columns.iter().map(|&c| column_title_at(source_ds, c)));
    runs.push(plain(format!(") used {family_desc}.{vif_note}")));
    match s.weights {
        GlmWeightSpec::None => {}
        GlmWeightSpec::Scheme(_) => runs.push(plain(" Weighted least squares (WLS) used analytical observation weighting.")),
        GlmWeightSpec::Column(col) => {
            runs.push(plain(" Weighted estimation used explicit observation weights from "));
            runs.push(code(column_title_at(source_ds, col)));
            runs.push(plain("."));
        }
    }
    match s.dispersion_mode {
        GlmDispersionMode::Canonical => {}
        GlmDispersionMode::QuasiPoisson => {
            runs.push(plain(" Overdispersion was adjusted using quasi-Poisson Pearson chi-square dispersion scaling (phi_hat = X^2 / df)."));
        }
        GlmDispersionMode::RobustSandwich => {
            runs.push(plain(" Standard errors used Huber-White heteroscedasticity-consistent sandwich covariance."));
        }
    }
    if s.ci_method == RegressionCiMethod::ProfileLikelihood {
        if s.family == GlmFamily::Linear {
            runs.push(plain(" Parameter confidence intervals used Student-t intervals."));
        } else {
            let tab_id = match s.family {
                GlmFamily::Logistic => "glm-logistic-ratios",
                GlmFamily::NegativeBinomial => "glm-negbin-ratios",
                GlmFamily::Linear | GlmFamily::Poisson => "glm-poisson-ratios",
            };
            let tab_ci = if res.is_computed_readable() { tab_first_row_text(res, tab_id, "CI method") } else { None };
            let used_profile = match tab_ci {
                Some("Profile likelihood") => true,
                Some("Wald") => false,
                _ => s.dispersion_mode != GlmDispersionMode::RobustSandwich,
            };
            if used_profile {
                runs.push(plain(" Parameter confidence intervals used Venzon-Moolgavkar profile likelihood."));
            } else {
                runs.push(plain(" Parameter confidence intervals used asymptotic Wald intervals."));
            }
        }
    }
    if s.formula.is_some() {
        runs.push(plain(" An explicit model formula specified intercept, interaction, or nonlinear predictor terms."));
    }
    if s.nested_comparison.is_some() {
        runs.push(plain(" Nested model comparison tested a reduced formula via Extra-SS F or likelihood-ratio deviance test and Delta AICc."));
    }
    if let Some(cut) = s.classification_cutoff {
        runs.push(plain(format!(" Logistic classification used probability cutoff {}.", format_exact_float(cut))));
    }
    if s.emit_influence_diagnostics {
        runs.push(plain(" Row-level leverage (h_ii), Cook's D, DFBETAs, and residual diagnostics were emitted."));
    }
    vec![ReportBlock::Paragraph(runs)]
}

fn resolve_mi_effective_settings(res: &ResultSheet, requested_m: usize, requested_iters: usize) -> (usize, usize) {
    let scalar_m = res.lookup_scalar("Imputations (m)", None).filter(|v| v.is_finite() && *v >= 1.0).map(|v| v.round() as usize);
    let scalar_iters = res.lookup_scalar("Max iterations", None).filter(|v| v.is_finite() && *v >= 1.0).map(|v| v.round() as usize);
    if let (Some(m), Some(iters)) = (scalar_m, scalar_iters) {
        return (m, iters);
    }
    if matches!(res.status, ResultStatus::Failed { .. }) {
        return (requested_m, requested_iters);
    }
    (requested_m.clamp_or_lo(2, 50), requested_iters.clamp_or_lo(1, 100))
}

pub(super) fn describe_multivariate(s: &MultivariateSpec, res: &ResultSheet, source_ds: Option<&DataSheet>) -> Vec<ReportBlock> {
    match s {
        MultivariateSpec::Pca { standardize, parallel_analysis_seed, pcr_outcome_column, retention_rule, emit_extra_matrices } => {
            let matrix_kind =
                if *standardize { "standardized correlation matrix (z-scored variables)" } else { "unstandardized sample covariance matrix" };
            let pa_note = match retention_rule {
                PcaRetentionRule::KaiserOrParallel => match parallel_analysis_seed {
                    Some(seed) => format!(
                        " Component retention combined the Kaiser criterion (eigenvalue >= 1) with Horn's parallel analysis at the 95th percentile (RNG seed {seed})."
                    ),
                    None => String::from(" Component retention was evaluated using the Kaiser eigenvalue criterion."),
                },
                PcaRetentionRule::EigenvalueCutoff(cut) => {
                    format!(" Component retention kept all principal components with eigenvalue > {}.", format_exact_float(*cut))
                }
                PcaRetentionRule::FixedCount(n) => format!(" Component retention kept the leading {n} principal component(s)."),
                PcaRetentionRule::CumulativeVariancePercent(pct) => {
                    format!(" Component retention kept the minimal prefix explaining >= {}% cumulative variance.", format_exact_float(*pct))
                }
                PcaRetentionRule::SelectAll => String::from(" All non-trivial principal components were retained."),
            };
            let pa_extra = if !matches!(retention_rule, PcaRetentionRule::KaiserOrParallel)
                && let Some(seed) = parallel_analysis_seed
            {
                format!(" Horn's parallel analysis 95th-percentile reference thresholds were additionally evaluated (RNG seed {seed}).")
            } else {
                String::new()
            };
            let extra_note = if *emit_extra_matrices {
                " Extended diagnostic matrices (standardized data, covariance/correlation, squared cosines, and variable contributions) were emitted."
            } else {
                ""
            };
            let prose = if let Some(outcome_col) = pcr_outcome_column {
                let outcome_name = column_title_at(source_ds, *outcome_col);
                vec![
                    plain(format!(
                        "Principal component regression (PCR) decomposed the predictor {matrix_kind} across complete multivariate rows while strictly excluding outcome "
                    )),
                    code(&outcome_name),
                    plain(format!(
                        " (column {}) to prevent target leakage.{pa_note}{pa_extra}{extra_note} Retained orthogonal component scores were then regressed on ",
                        outcome_col + 1
                    )),
                    code(outcome_name),
                    plain(" by ordinary least squares and back-transformed onto the original predictor scale."),
                ]
            } else {
                vec![plain(format!(
                    "Principal component analysis (PCA) decomposed the {matrix_kind} across complete multivariate rows.{pa_note}{pa_extra}{extra_note}"
                ))]
            };
            vec![ReportBlock::Paragraph(prose)]
        }
        MultivariateSpec::CorrelationMatrix { spearman_rank, method } => {
            let resolved = CorrelationMethod::resolve(*spearman_rank, *method);
            let corr_kind = match resolved {
                CorrelationMethod::Pearson => "Pearson product-moment correlation (r)",
                CorrelationMethod::Spearman => "Spearman rank correlation (rho)",
                CorrelationMethod::KendallTauB => "Kendall's tau-b tie-adjusted rank correlation (Kendall 1938, 1945)",
            };
            let p_method_clause = if resolved == CorrelationMethod::Spearman {
                match res.runtime_p_value_method() {
                    Some(RuntimePValueMethod::ExactConditionalPermutation) => " (exact permutation P values)",
                    Some(RuntimePValueMethod::AsymptoticStudentT) => " (asymptotic Student-t P-value approximation)",
                    Some(RuntimePValueMethod::MixedExactAndAsymptotic) => {
                        " (exact permutation for small untied pairs and asymptotic Student-t approximation for larger or tied pairs)"
                    }
                    _ => "",
                }
            } else {
                ""
            };
            vec![ReportBlock::Paragraph(vec![plain(format!(
                "Pairwise associations were quantified via {corr_kind}{p_method_clause} using pairwise complete observations, with upper-triangle P values adjusted for false discovery rate via the Benjamini-Hochberg procedure."
            ))])]
        }
        MultivariateSpec::Clustering {
            k_means_k,
            distance,
            linkage,
            k_sweep_max,
            consensus_optimal_k,
            kmeans_algorithm,
            cluster_direction,
            cut_height,
            emit_anova_tab,
        } => {
            let dist_desc = match distance {
                ClusterDistance::Euclidean => "Euclidean distance",
                ClusterDistance::Manhattan => "Manhattan (L1) distance",
                ClusterDistance::Pearson => "Pearson correlation dissimilarity (1 - r)",
                ClusterDistance::Cosine => "cosine dissimilarity (1 - cos)",
            };
            let link_desc = match linkage {
                ClusterLinkage::Ward => "Ward.D2 minimum-variance",
                ClusterLinkage::Complete => "complete (furthest-neighbor)",
                ClusterLinkage::Single => "single (nearest-neighbor)",
                ClusterLinkage::Upgma => "UPGMA (unweighted average)",
                ClusterLinkage::Wpgma => "WPGMA (weighted average)",
                ClusterLinkage::Centroid => "UPGMC centroid",
                ClusterLinkage::Median => "WPGMC median",
            };
            let sweep_desc = k_sweep_max.map_or_else(
                || String::from("a candidate-k WCSS elbow and mean-silhouette sweep (k >= 2)"),
                |k_max| format!("a candidate-k WCSS elbow and mean-silhouette sweep up to k = {k_max}"),
            );
            let lloyd_fallback = *distance != ClusterDistance::Euclidean && *kmeans_algorithm != KMeansAlgorithm::Lloyd;
            let algo_note = if lloyd_fallback {
                " using Lloyd's algorithm (fallback from requested Euclidean-only algorithm for non-Euclidean dissimilarity)"
            } else {
                match kmeans_algorithm {
                    KMeansAlgorithm::Lloyd => "",
                    KMeansAlgorithm::HartiganWong => " using the Hartigan-Wong (1979) live-transfer algorithm",
                    KMeansAlgorithm::MacQueen => " using the MacQueen (1967) incremental update algorithm",
                }
            };
            let kmeans_seed = if res.is_computed_readable() {
                res.scalars.iter().find(|sc| sc.key == "KMeansSeed").map_or(curvebook_stats::multivariate::KMEANS_DEFAULT_SEED, |sc| sc.value as u64)
            } else {
                curvebook_stats::multivariate::KMEANS_DEFAULT_SEED
            };
            let mode = match k_means_k {
                Some(k) => format!("with k-means++ partitioning{algo_note} (RNG seed = {kmeans_seed}) into k = {k} clusters alongside {sweep_desc}"),
                None => format!(
                    "with k-means++ partitioning{algo_note} (RNG seed = {kmeans_seed}) selecting the cluster count maximizing mean silhouette across {sweep_desc}"
                ),
            };
            let mut extra = String::new();
            if *consensus_optimal_k {
                let _ = write!(
                    extra,
                    " Optimal cluster count was additionally evaluated by the 17-index consensus suite (including the Tibshirani et al. 2001 Gap statistic, RNG seed = {kmeans_seed})."
                );
            }
            match cluster_direction {
                ClusterDirection::Rows => {}
                ClusterDirection::Columns => extra.push_str(" Hierarchical clustering operated on variables (columns)."),
                ClusterDirection::Both => extra.push_str(" Biclustering clustered both rows and columns independently."),
            }
            if let Some(h) = cut_height {
                let _ = write!(extra, " Dendrogram tree cut applied at height {}.", format_exact_float(*h));
            }
            if *emit_anova_tab {
                extra.push_str(" A one-way ANOVA feature-separation summary tab across clusters was emitted.");
            }
            vec![ReportBlock::Paragraph(vec![plain(format!(
                "Unsupervised multivariate clustering was performed on complete observations using {dist_desc} and {link_desc} hierarchical agglomerative linkage (with cophenetic correlation), paired {mode}.{extra}"
            ))])]
        }
        MultivariateSpec::MultipleImputation { imputations_m, max_iters, seed, response_column, predictor_columns } => {
            let (eff_m, eff_iters) = resolve_mi_effective_settings(res, *imputations_m, *max_iters);
            let clamp_note = if eff_m != *imputations_m || eff_iters != *max_iters {
                format!(" (clamped from requested m = {imputations_m}, max_iters = {max_iters})")
            } else {
                String::new()
            };
            let mut runs = vec![plain(format!(
                "Missing data were handled by Multiple Imputation by Chained Equations (m = {eff_m} imputed datasets, max_iters = {eff_iters}, RNG seed = {seed}{clamp_note}). Estimates were combined using Rubin's (1987) pooling rules (within-imputation variance U, between-imputation variance B, total variance T, relative increase in variance RIV, fraction of missing information FMI, and Barnard-Rubin adjusted degrees of freedom)."
            ))];
            if let Some(resp) = response_column {
                let r_lbl = column_title_at(source_ds, *resp);
                runs.push(plain(" Downstream pooled regression modeled "));
                runs.push(code(r_lbl));
                runs.push(plain(" on ("));
                push_code_list(&mut runs, predictor_columns.iter().map(|&c| column_title_at(source_ds, c)));
                runs.push(plain(")."));
            }
            vec![ReportBlock::Paragraph(runs)]
        }
    }
}
