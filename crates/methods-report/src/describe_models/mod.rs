//! Contingency, survival, competing-risks, diagnostic, GLM, and multivariate narratives.

mod multivariate;

use curvebook_doc::{
    AnalysisSpec, CmhSpec, CompetingRisksSpec, ContingencyMethod, ContingencySpec, CoxTieMethod, DataSheet, KappaWeighting, MultiplicityMethod,
    MultiplicitySpec, PassingBablokSpec, RegressionCiMethod, ResultCell, ResultSheet, ResultTab, RocCiMethod, RocSpec, RuntimePValueMethod,
    SurvivalAnalysisSpec, SurvivalOtherValuePolicy, TableArchetype,
};

pub(super) use self::multivariate::{describe_glm, describe_multivariate};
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
    let (eff_censored, eff_primary) = match source_ds.map(|ds| &ds.archetype) {
        Some(TableArchetype::Survival(tbl))
            if s.competing_event_code.is_none()
                && (s.censored_code - 0.0).abs() <= 1e-9
                && (s.primary_event_code - 1.0).abs() <= 1e-9
                && (tbl.censored_code != 0 || tbl.event_code != 1) =>
        {
            #[allow(clippy::cast_precision_loss)]
            {
                (tbl.censored_code as f64, tbl.event_code as f64)
            }
        }
        _ => (s.censored_code, s.primary_event_code),
    };
    let gray_clause = if !res.is_computed_readable() || res.tabs.iter().any(|t| t.id == "cr-gray-test") {
        format!(
            " Between-group equality of primary- and competing-event CIFs was evaluated using Gray's K-sample weighted subdistribution test (Gray 1988; Fine & Gray 1999) with weight exponent rho = {}.",
            format_exact_float(s.gray_rho)
        )
    } else {
        String::from(" A single cohort was analyzed without between-group hypothesis testing.")
    };
    let mut runs = vec![plain(format!(
        "Cumulative incidence functions (CIF) in the presence of competing risks were estimated nonparametrically via the Aalen-Johansen estimator (Aalen & Johansen 1978) with Greenwood/Marubini-Valsecchi standard errors and {ci_desc}, encoding censored = {}, primary event = {}, and competing event = {}.{gray_clause}",
        format_exact_float(eff_censored),
        format_exact_float(eff_primary),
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
            Some(RuntimePValueMethod::MonteCarloPermutation { evaluations, seed }) => {
                let seed_clause = seed.map_or_else(String::new, |val| format!(", seed = {val}"));
                format!("Fisher's exact test evaluated by deterministic Monte Carlo permutation ({evaluations} draws{seed_clause})")
            }
            Some(RuntimePValueMethod::AsymptoticChiSquare) => {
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

pub(super) fn nested_comparison_omitted_reason(tab: &ResultTab) -> Option<&'static str> {
    tab.footnotes.iter().find_map(|f| {
        let fl = f.to_ascii_lowercase();
        if fl.contains("not nested") || fl.contains("strictly nested") {
            Some("the candidate models were not nested")
        } else if fl.contains("did not converge") {
            Some("at least one candidate model did not converge")
        } else if fl.contains("strictly different residual degrees of freedom") || fl.contains("strictly different parameter counts") {
            Some("the full and reduced models had equal degrees of freedom")
        } else if fl.contains("omitted") {
            Some("nesting or estimability requirements were not met")
        } else {
            None
        }
    })
}

fn build_km_comparison_sentence(
    log_rank_mantel_cox: bool,
    gehan_breslow_wilcoxon: bool,
    trend_test: bool,
    paired_multi_endpoints: bool,
    res: &ResultSheet,
    est_cohorts: Option<usize>,
) -> (String, bool) {
    let up_to_date = res.is_computed_readable();
    let cmp_tab = up_to_date.then(|| res.tabs.iter().find(|t| t.id == "curve-comparison")).flatten();
    let has_hr_tab = up_to_date && (res.tabs.iter().any(|t| t.id == "hazard-ratio") || res.tabs.iter().any(|t| t.id == "survival-pairwise"));
    let has_lr_executed = if up_to_date {
        cmp_tab.is_some_and(|t| t.row_labels.iter().any(|l| l.to_ascii_lowercase().contains("mantel-cox")))
    } else {
        log_rank_mantel_cox && !paired_multi_endpoints && est_cohorts.is_none_or(|k| k >= 2)
    };
    let has_gbw_executed = if up_to_date {
        cmp_tab.is_some_and(|t| t.row_labels.iter().any(|l| l.to_ascii_lowercase().contains("gehan-breslow")))
    } else {
        gehan_breslow_wilcoxon && !paired_multi_endpoints && est_cohorts.is_none_or(|k| k >= 2)
    };
    let has_trend_executed = if up_to_date {
        cmp_tab.is_some_and(|t| t.row_labels.iter().any(|l| l.to_ascii_lowercase().contains("trend")))
    } else {
        trend_test && !paired_multi_endpoints && est_cohorts.is_none_or(|k| k >= 3)
    };
    let tests: Vec<&str> = [
        (has_lr_executed, "Mantel-Cox log-rank test"),
        (has_gbw_executed, "Gehan-Breslow-Wilcoxon early-weighted test"),
        (has_trend_executed, "log-rank test for trend"),
    ]
    .into_iter()
    .filter_map(|(on, lbl)| on.then_some(lbl))
    .collect();
    let hr_clause = if (up_to_date && has_hr_tab) || (!up_to_date && !paired_multi_endpoints && est_cohorts.is_none_or(|k| k >= 2)) {
        ", and hazard ratios (log-rank and Mantel-Haenszel for two cohorts)"
    } else {
        ""
    };
    let is_single_cohort = if up_to_date {
        cmp_tab.is_none()
            && !has_hr_tab
            && !paired_multi_endpoints
            && est_cohorts.map_or_else(|| res.tabs.iter().find(|t| t.id == "km-summary").is_some_and(|t| t.rows.len() <= 1), |k| k <= 1)
    } else {
        !paired_multi_endpoints && est_cohorts.is_some_and(|k| k <= 1)
    };
    let sentence = if !tests.is_empty() {
        format!(" Survival curves were compared via {}, reporting median survival times, numbers at risk{hr_clause}.", tests.join(", "))
    } else if paired_multi_endpoints {
        String::from(
            " Multiple endpoints on the same subjects were summarized with median survival times and numbers at risk without independent inter-cohort hypothesis testing.",
        )
    } else if is_single_cohort {
        String::from(" A single cohort was summarized with median survival times and numbers at risk without inter-cohort hypothesis testing.")
    } else {
        format!(" Median survival times and numbers at risk{hr_clause} were summarized without inter-cohort hypothesis testing.")
    };
    (sentence, is_single_cohort)
}

fn append_km_optional_blocks(
    runs: &mut Vec<TextRun>,
    res: &ResultSheet,
    est_cohorts: Option<usize>,
    is_single_cohort: bool,
    ratio_median_ci: bool,
    compute_rmst: bool,
    rmst_horizon: Option<f64>,
) {
    let up_to_date = res.is_computed_readable();
    if ratio_median_ci {
        if up_to_date {
            if let Some(mr_tab) = res.tabs.iter().find(|t| t.id == "km-median-ratio") {
                let has_finite_ratio =
                    mr_tab.rows.iter().any(|r| r.iter().any(|c| matches!(c, ResultCell::Number { value, .. } if value.is_finite())));
                let has_ci = mr_tab.rows.iter().any(|r| r.iter().any(|c| matches!(c, ResultCell::ConfidenceInterval { .. })));
                match (has_finite_ratio, has_ci) {
                    (true, true) => runs.push(plain(" Ratio of median survival times with confidence interval was computed.")),
                    (true, false) => runs.push(plain(
                        " Ratio of median survival times was computed; its confidence interval was omitted because at least one cohort's median survival confidence interval was open-ended.",
                    )),
                    (false, _) => runs.push(plain(
                        " Ratio of median survival times was requested but unavailable because at least one cohort did not reach 50% survival.",
                    )),
                }
            }
        } else if est_cohorts.is_none_or(|k| k == 2) {
            runs.push(plain(" Ratio of median survival times with confidence interval was computed."));
        }
    }
    if compute_rmst {
        let tau_desc = match rmst_horizon {
            Some(tau) => format!("a user-specified horizon tau = {}", format_exact_float(tau)),
            None => match res.lookup_scalar("RMST horizon (tau)", None) {
                Some(tau) => format!("the default horizon tau = {} (smallest cohort maximum follow-up time)", format_exact_float(tau)),
                None => String::from("the default horizon (smallest cohort maximum follow-up time)"),
            },
        };
        let has_rmst_between_group = if up_to_date {
            res.tabs.iter().find(|t| t.id == "km-rmst").is_some_and(|t| t.row_labels.iter().any(|l| l.contains("difference") || l.contains("ratio")))
        } else {
            !is_single_cohort
        };
        let rmst_cmp_clause = if has_rmst_between_group {
            ", with between-group RMST differences and log-scale RMST ratios (Royston & Parmar 2013; Uno et al. 2014)"
        } else {
            ""
        };
        runs.push(plain(format!(
            " Restricted mean survival time (RMST) up to {tau_desc} was estimated by integrating the Kaplan-Meier curve with Greenwood-type variance (Klein & Moeschberger 2003){rmst_cmp_clause}."
        )));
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
            let up_to_date = res.is_computed_readable();
            let multi_status = mv_status_columns.len() >= 2;
            let paired_multi_endpoints = multi_status && mv_group_column.is_none() && mv_group_columns.is_empty();
            let est_cohorts = source_ds.map(|ds| {
                SurvivalAnalysisSpec::km_effective_cohort_count(ds, &res.analysis.selected_data_sets, *mv_group_column, mv_group_columns, false)
            });
            let (comparison_sentence, is_single_cohort) =
                build_km_comparison_sentence(*log_rank_mantel_cox, *gehan_breslow_wilcoxon, *trend_test, paired_multi_endpoints, res, est_cohorts);

            let mut runs = vec![plain(format!(
                "Time-to-event distributions with right-censoring were estimated by the Kaplan-Meier product-limit method using {ci_mode}.{comparison_sentence}"
            ))];
            if let (Some(tc), Some(sc)) = (mv_time_column, mv_status_column) {
                let g_lbl = mv_group_column.map_or_else(|| String::from("none"), |gc| column_title_at(source_ds, gc));
                push_labeled_code(&mut runs, " Extracted from multivariable columns: time=", column_title_at(source_ds, *tc), "");
                push_labeled_code(&mut runs, ", status=", column_title_at(source_ds, *sc), "");
                push_labeled_code(&mut runs, ", group=", g_lbl, ".");
            }
            append_custom_status_coding_run(&mut runs, *event_code, *censored_code, *treat_other_as);
            append_km_optional_blocks(&mut runs, res, est_cohorts, is_single_cohort, *ratio_median_ci, *compute_rmst, *rmst_horizon);
            if !mv_status_columns.is_empty() || !mv_group_columns.is_empty() {
                runs.push(plain(format!(
                    " Multi-endpoint/stratified multivariable extraction used {} status column(s) and {} grouping column(s).",
                    mv_status_columns.len().max(usize::from(mv_status_column.is_some())),
                    mv_group_columns.len().max(usize::from(mv_group_column.is_some()))
                )));
            }
            let has_explicit_multiplicity =
                multiplicity.method != MultiplicityMethod::None || multiplicity.selected_pairs.is_some() || multiplicity.control_column.is_some();
            if up_to_date && !res.tabs.iter().any(|t| t.id == "survival-pairwise") {
                if has_explicit_multiplicity {
                    if paired_multi_endpoints {
                        runs.push(plain(
                            " Multiple endpoints on the same subjects are paired rather than independent cohorts, so independent pairwise log-rank post-hoc comparisons were not computed.",
                        ));
                    } else if multi_status {
                        runs.push(plain(
                            " Fewer than three active groups per endpoint were analyzed, so pairwise log-rank post-hoc comparisons were not computed.",
                        ));
                    } else {
                        runs.push(plain(
                            " Fewer than three active cohorts were analyzed, so pairwise log-rank post-hoc comparisons were not computed.",
                        ));
                    }
                }
            } else if up_to_date || has_explicit_multiplicity || est_cohorts.is_none_or(|k| k >= 3) {
                let effective_mult = MultiplicitySpec {
                    threshold: crate::clean_alpha_cutoff(multiplicity.effective_significance_alpha(res.analysis.confidence_level.alpha())),
                    ..multiplicity.clone()
                };
                runs.extend(describe_survival_pairwise_runs(&effective_mult, source_ds, res.analysis.level_numbering.first()));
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
            if formula.is_some() {
                runs.push(plain(" An explicit model formula specified interaction/nonlinear covariate terms."));
            }
            if nested_comparison.is_some() {
                let omitted = res
                    .is_computed_readable()
                    .then(|| res.tabs.iter().find(|t| t.id == "cox-nested-comparison").and_then(nested_comparison_omitted_reason))
                    .flatten();
                if let Some(reason) = omitted {
                    runs.push(plain(format!(
                        " Nested Cox partial-likelihood ratio test against the reduced specification was omitted because {reason}; models were compared via Delta AICc instead."
                    )));
                } else {
                    runs.push(plain(" Nested model comparison evaluated a partial-likelihood ratio test against a reduced specification."));
                }
            }
            if *emit_cox_snell_residuals {
                runs.push(plain(" Cox-Snell and covariate residual diagnostics were emitted."));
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
        MultiplicityMethod::None => {
            runs.push(plain(" were reported without multiplicity adjustment."));
        }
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
        let is_mv = matches!(source_ds.map(|ds| &ds.archetype), Some(TableArchetype::MultipleVariables(_)));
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

pub(super) fn tab_first_row_text<'a>(res: &'a ResultSheet, tab_id: &str, header: &str) -> Option<&'a str> {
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
