//! Contingency, survival, competing-risks, diagnostic, GLM, and multivariate narratives.

mod multivariate;

use curvebook_doc::{
    AnalysisSpec, CmhSpec, CompetingRisksSpec, ContingencyMethod, ContingencySpec, CoxTieMethod, DataSheet, ExpectedInputMode, FormulaTerm,
    KappaWeighting, ModelFormulaSpec, MultiplicityMethod, MultiplicitySpec, PassingBablokSpec, RegressionCiMethod, ResultCell, ResultSheet,
    ResultTab, RocCiMethod, RocSpec, RuntimePValueMethod, SurvivalAnalysisSpec, SurvivalOtherValuePolicy, TableArchetype,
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

pub(super) fn collect_formula_column_indices(formula: &ModelFormulaSpec) -> Vec<usize> {
    let mut cols = Vec::new();
    let mut push = |c: usize| {
        if !cols.contains(&c) {
            cols.push(c);
        }
    };
    for term in &formula.terms {
        match *term {
            FormulaTerm::Main(c) | FormulaTerm::Power { column: c, .. } | FormulaTerm::Sqrt(c) | FormulaTerm::Ln(c) | FormulaTerm::Log10(c) => {
                push(c);
            }
            FormulaTerm::Interaction2(a, b) => {
                push(a);
                push(b);
            }
            FormulaTerm::Interaction3(a, b, c) => {
                push(a);
                push(b);
                push(c);
            }
        }
    }
    cols
}

pub(super) fn describe_cmh(s: &CmhSpec, res: &ResultSheet, source_ds: Option<&DataSheet>) -> Vec<ReportBlock> {
    let cc_desc = if s.continuity_correction {
        "with the 0.5 continuity correction (primary) and without continuity correction"
    } else {
        "without continuity correction (primary) and with the 0.5 continuity correction"
    };
    let cmh_tab = res.is_computed_readable().then(|| res.tabs.iter().find(|t| t.id == "cmh-summary")).flatten();
    let (has_common_or, has_rbg_ci, has_bdt) = if let Some(tab) = cmh_tab {
        let or_row = tab.row_labels.iter().position(|l| l.starts_with("Common odds ratio")).and_then(|i| tab.rows.get(i));
        let has_or = or_row.is_some_and(|r| matches!(r.first(), Some(ResultCell::Number { value, .. }) if value.is_finite()));
        let has_ci = or_row.is_some_and(|r| matches!(r.get(3), Some(ResultCell::ConfidenceInterval { .. })));
        let bdt_row = tab.row_labels.iter().position(|l| l.starts_with("Breslow-Day-Tarone")).and_then(|i| tab.rows.get(i));
        let has_bdt = bdt_row.is_some_and(|r| matches!(r.first(), Some(ResultCell::Number { value, .. }) if value.is_finite()));
        (has_or, has_ci, has_bdt)
    } else {
        (true, true, true)
    };
    let or_clause = match (has_common_or, has_rbg_ci) {
        (true, true) => {
            " The common Mantel-Haenszel odds ratio and its variance-stabilized confidence interval were estimated via the Robins-Breslow-Greenland (1986) variance estimator"
        }
        (true, false) => {
            " The common Mantel-Haenszel odds ratio was estimated, while its Robins-Breslow-Greenland confidence interval was omitted because the estimate lay on the zero boundary"
        }
        (false, _) => {
            " The common Mantel-Haenszel odds ratio and Robins-Breslow-Greenland confidence interval were undefined because discordant off-diagonal sums vanished across strata"
        }
    };
    let bdt_clause = if has_bdt {
        ", and homogeneity of odds ratios across strata was assessed via the Breslow-Day test with Tarone's adjustment (Tarone 1985)."
    } else {
        "; the Breslow-Day-Tarone homogeneity test was omitted because fewer than 2 strata with finite positive fitted cell counts were available."
    };
    let mut runs = vec![plain(format!(
        "Stratified 2 x 2 x K contingency tables were analyzed using the Cochran-Mantel-Haenszel (CMH) conditional independence chi-square test {cc_desc} (Mantel & Haenszel 1959).{or_clause}{bdt_clause}"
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

fn contingency_active_dims(spec: &AnalysisSpec, source_ds: Option<&DataSheet>, method: ContingencyMethod) -> Option<(usize, usize)> {
    let ds = source_ds?;
    let TableArchetype::Contingency(t) = &ds.archetype else {
        return None;
    };
    let selected_cols: Vec<usize> = if spec.selected_data_sets.is_empty() {
        (0..t.data_sets.len()).collect()
    } else {
        spec.selected_data_sets.iter().copied().filter(|&idx| idx < t.data_sets.len()).collect()
    };
    let raw_rows = t.row_count();
    let raw_cols = selected_cols.len();
    if method == ContingencyMethod::McNemarPaired {
        return Some((raw_rows, raw_cols));
    }
    let mut active_rows = 0_usize;
    let mut col_has_pos = vec![false; raw_cols];
    for r in 0..raw_rows {
        let mut row_has_pos = false;
        for (pos, &c_idx) in selected_cols.iter().enumerate() {
            if let Some(cell) = t.data_sets.get(c_idx).and_then(|col| col.cell(r, 0))
                && !cell.excluded
                && cell.active_number().is_some_and(|v| v > 0.0)
            {
                row_has_pos = true;
                if let Some(slot) = col_has_pos.get_mut(pos) {
                    *slot = true;
                }
            }
        }
        if row_has_pos {
            active_rows += 1;
        }
    }
    let active_cols = col_has_pos.into_iter().filter(|&has| has).count();
    if active_rows > 0 && active_cols > 0 { Some((active_rows, active_cols)) } else { Some((raw_rows, raw_cols)) }
}

fn contingency_table_is_2x2(s: &ContingencySpec, spec: &AnalysisSpec, source_ds: Option<&DataSheet>, res: &ResultSheet) -> bool {
    if let Some((r, c)) = contingency_active_dims(spec, source_ds, s.method) {
        return r == 2 && c == 2;
    }
    res.tabs.iter().any(|tab| tab.id == "contingency-ratios")
        || res.tabs.iter().find(|t| t.id == "contingency-main").is_some_and(|t| t.row_labels.iter().any(|l| l.contains("Yates") || l.contains("2x2")))
}

fn append_chi_square_adequacy(runs: &mut Vec<TextRun>) {
    runs.extend([
        plain(" Asymptotic chi-square adequacy assumes expected cell counts "),
        math_pm("E >= 5", "E \\ge 5"),
        plain(" (verified in assumption diagnostics)."),
    ]);
}

fn append_contingency_ci_limit_runs(runs: &mut Vec<TextRun>, res: &ResultSheet) {
    let mut unavail = Vec::new();
    let mut has_open = false;
    for tab_id in ["contingency-ratios", "contingency-mcnemar"] {
        let Some(tab) = res.tabs.iter().find(|t| t.id == tab_id) else {
            continue;
        };
        for (r_idx, row) in tab.rows.iter().enumerate() {
            match row.get(1) {
                Some(ResultCell::Text(txt)) if txt.starts_with("Undefined:") => {
                    let lbl = tab.row_labels.get(r_idx).map_or("interval", String::as_str);
                    unavail.push(format!("{lbl} ({txt})"));
                }
                Some(
                    ResultCell::ConfidenceInterval { lower: curvebook_doc::CiBound::Open, .. }
                    | ResultCell::ConfidenceInterval { upper: curvebook_doc::CiBound::Open, .. },
                ) => {
                    has_open = true;
                }
                _ => {}
            }
        }
    }
    if !unavail.is_empty() {
        runs.push(plain(format!(" Unavailable effect-size confidence intervals: {}.", unavail.join("; "))));
    }
    if has_open {
        runs.push(plain(" One or more 2x2 ratio intervals had an open infinite bound due to a zero cell or perfect separation."));
    }
}

fn describe_parts_of_whole_gof(s: &ContingencySpec) -> Vec<ReportBlock> {
    let gof_name = match s.method {
        ContingencyMethod::LikelihoodRatioG2 => "one-way likelihood-ratio G-squared goodness-of-fit test",
        _ => "one-way chi-square goodness-of-fit test",
    };
    let mut runs = vec![plain(format!("Part-of-whole frequencies were evaluated using a {gof_name}."))];
    if let Some(props) = &s.expected_proportions {
        let formatted: Vec<String> = props.iter().map(|&p| format_exact_float(p)).collect();
        let sum_str = format_exact_float(props.iter().sum::<f64>());
        let clause = match s.expected_input_mode {
            Some(ExpectedInputMode::Counts) => format!(
                " Expected counts were specified directly ({}; sum = {sum_str}), normalized to proportions summing to 1.0.",
                formatted.join(", ")
            ),
            Some(ExpectedInputMode::Proportions) => format!(
                " Expected proportions or percentages were specified explicitly ({}; sum = {sum_str}, normalized to unit sum).",
                formatted.join(", ")
            ),
            _ => format!(" Expected counts were parameterized from custom ratios ({}, normalized to unit sum).", formatted.join(", ")),
        };
        runs.push(plain(clause));
    } else {
        runs.push(plain(" Uniform equal expected proportions were assumed across slices."));
    }
    append_chi_square_adequacy(&mut runs);
    para(runs)
}

pub(super) fn describe_contingency(s: &ContingencySpec, spec: &AnalysisSpec, source_ds: Option<&DataSheet>, res: &ResultSheet) -> Vec<ReportBlock> {
    if matches!(source_ds.map(|ds| &ds.archetype), Some(TableArchetype::PartsOfWhole(_)))
        && matches!(s.method, ContingencyMethod::PearsonChiSquare { .. } | ContingencyMethod::LikelihoodRatioG2)
    {
        return describe_parts_of_whole_gof(s);
    }

    let is_2x2 = contingency_table_is_2x2(s, spec, source_ds, res);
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
                "Multi-rater nominal agreement across fixed rater counts per subject was evaluated using Fleiss' chance-corrected kappa (reporting overall P_bar, chance-expected agreement P_e, asymptotic standard error, confidence interval, and Z-test against kappa = 0).",
            );
        }
        ContingencyMethod::ExactBinomial => {
            let p0 = format_exact_float(s.null_proportion.unwrap_or(0.5));
            return plain_para(format!(
                "Binary successes versus total trials were compared against the null proportion p0 = {p0} (H0: p = {p0}) using an exact one-sample binomial test (reporting Sterne and doubled-tail two-sided P values alongside one-sided lower/upper exact tail probabilities), with exact Clopper-Pearson, Wilson score, and Agresti-Coull binomial proportion confidence intervals."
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
        ContingencyMethod::CochranArmitageTrend => match contingency_active_dims(spec, source_ds, s.method) {
            Some((2, c)) if c >= 3 => String::from("Cochran-Armitage Z-test for ordered trend across columns"),
            Some((r, 2)) if r >= 3 => String::from("Cochran-Armitage Z-test for ordered trend across rows"),
            _ => String::from("Cochran-Armitage Z-test for ordered trend across ordered categories (2 x C or R x 2)"),
        },
        ContingencyMethod::McNemarPaired => {
            let has_disc_or = !res.is_computed_readable() || res.lookup_scalar("Discordant odds ratio", None).is_some();
            if has_disc_or {
                String::from(
                    "McNemar's test for paired discordant binary proportions (reporting the paired discordant odds ratio with exact Clopper-Pearson CI)",
                )
            } else {
                String::from("McNemar's test for paired discordant binary proportions")
            }
        }
    };

    let up_to_date = res.is_computed_readable();
    let main_tab = up_to_date.then(|| res.tabs.iter().find(|t| t.id == "contingency-main")).flatten();
    let ratios_emitted = if main_tab.is_some() { res.tabs.iter().any(|t| t.id == "contingency-ratios") } else { is_2x2 };
    let phi_emitted = if let Some(mt) = main_tab {
        mt.column_headers
            .iter()
            .position(|h| h == "Cramer's V / Phi")
            .is_some_and(|col| mt.rows.iter().any(|r| matches!(r.get(col), Some(ResultCell::Number { value, .. }) if value.is_finite())))
    } else {
        true
    };

    let mut runs = vec![plain(format!("Categorical counts were evaluated using {test_desc}."))];
    if s.compute_odds_and_risk_ratios && is_2x2 && ratios_emitted {
        runs.push(plain(
            " For 2x2 tables, effect sizes included the odds ratio and reciprocal odds ratio (1/OR, Baptista-Pike exact CI), relative risk (Koopman asymptotic score CI), risk difference (Newcombe score CI), and number needed to treat (NNT).",
        ));
    }
    if s.compute_sensitivity_specificity && is_2x2 && ratios_emitted {
        let executed_cp = if up_to_date {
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
    if (s.compute_odds_and_risk_ratios || s.compute_sensitivity_specificity) && is_2x2 && !ratios_emitted {
        runs.push(plain(" Because at least one row margin was zero, unpaired 2x2 odds/risk ratios and diagnostic accuracy metrics were omitted."));
    }
    if s.compute_phi_and_cramers_v {
        if phi_emitted {
            runs.push(plain(" Association strength was quantified with phi / Cramer's V."));
        } else {
            runs.push(plain(" Auxiliary phi / Cramer's V was omitted because at least one table margin was zero."));
        }
    }
    if up_to_date {
        append_contingency_ci_limit_runs(&mut runs, res);
    }
    if matches!(s.method, ContingencyMethod::PearsonChiSquare { .. } | ContingencyMethod::LikelihoodRatioG2 | ContingencyMethod::CochranArmitageTrend)
    {
        append_chi_square_adequacy(&mut runs);
    }
    if res.is_computed_readable()
        && let Some(blank_note) = res.checklist.iter().find(|c| c.assumption.starts_with("Blank ") && c.assumption.ends_with(" skipped"))
    {
        runs.push(plain(format!(" {}", blank_note.explanation)));
    }
    para(runs)
}

fn append_custom_status_coding_run(
    runs: &mut Vec<TextRun>,
    status_codes: Option<&curvebook_doc::SurvivalStatusCodes>,
    treat_other_as: SurvivalOtherValuePolicy,
    source_ds: Option<&DataSheet>,
) {
    let has_typed = status_codes.is_some_and(|sc| !sc.is_empty());
    if has_typed || treat_other_as != SurvivalOtherValuePolicy::Exclude {
        let fmt_code = |typed: Option<&curvebook_doc::SurvivalStatusCode>, default: &str| match typed {
            Some(curvebook_doc::SurvivalStatusCode::Text(s)) => format!("\"{}\"", s.trim()),
            Some(curvebook_doc::SurvivalStatusCode::Number(v)) => format_exact_float(*v),
            None => String::from(default),
        };
        // Codes the analysis leaves unset are the survival table's own.
        let (table_ev, table_cen) = match source_ds.map(|ds| &ds.archetype) {
            Some(TableArchetype::Survival(t)) => (t.event_code.to_string(), t.censored_code.to_string()),
            _ => (String::from("1"), String::from("0")),
        };
        let ev = fmt_code(status_codes.and_then(|sc| sc.event.as_ref()), &table_ev);
        let cen = fmt_code(status_codes.and_then(|sc| sc.censored.as_ref()), &table_cen);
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
    let has_two_cohort_hr = up_to_date && res.tabs.iter().any(|t| t.id == "hazard-ratio");
    let has_pairwise_tab = up_to_date && res.tabs.iter().any(|t| t.id == "survival-pairwise");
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
    let has_pairwise_expected = has_pairwise_tab || (!up_to_date && !paired_multi_endpoints && est_cohorts.is_some_and(|k| k >= 3));
    let hr_clause = if (up_to_date && has_two_cohort_hr) || (!up_to_date && !paired_multi_endpoints && est_cohorts.is_none_or(|k| k == 2)) {
        ", and hazard ratios (log-rank and Mantel-Haenszel for two cohorts)"
    } else if has_pairwise_expected {
        ", and pairwise hazard ratios"
    } else {
        ""
    };
    let is_single_cohort = if up_to_date {
        cmp_tab.is_none()
            && !has_two_cohort_hr
            && !has_pairwise_tab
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
    } else if has_pairwise_expected {
        String::from(
            " Median survival times, numbers at risk, and pairwise hazard ratios were summarized without omnibus inter-cohort tests (pairwise log-rank comparisons are reported below).",
        )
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

struct CoxDescribeArgs<'a> {
    time_column: usize,
    status_column: usize,
    predictor_columns: &'a [usize],
    tie_method: CoxTieMethod,
    formula: Option<&'a ModelFormulaSpec>,
    covariate_profiles: &'a [curvebook_doc::CovariateProfile],
    nested_comparison: Option<&'a ModelFormulaSpec>,
    emit_cox_snell_residuals: bool,
    ci_method: RegressionCiMethod,
    status_codes: Option<&'a curvebook_doc::SurvivalStatusCodes>,
    treat_other_as: SurvivalOtherValuePolicy,
}

fn describe_cox_ph(args: CoxDescribeArgs<'_>, res: &ResultSheet, source_ds: Option<&DataSheet>) -> Vec<ReportBlock> {
    let CoxDescribeArgs {
        time_column,
        status_column,
        predictor_columns,
        tie_method,
        formula,
        covariate_profiles,
        nested_comparison,
        emit_cox_snell_residuals,
        ci_method,
        status_codes,
        treat_other_as,
    } = args;
    let tie_lbl = match tie_method {
        CoxTieMethod::Breslow => "Breslow",
        CoxTieMethod::Efron => "Efron",
        CoxTieMethod::Exact => "Exact",
    };
    let up_to_date = res.is_computed_readable();
    let cox_tab = up_to_date.then(|| res.tabs.iter().find(|t| t.id == "cox-ph")).flatten();
    let eff_pred_labels: Vec<String> = if !predictor_columns.is_empty() {
        predictor_columns.iter().map(|&c| column_title_at(source_ds, c)).collect()
    } else if let Some(f) = formula {
        let mut cols = collect_formula_column_indices(f);
        if let Some(nf) = nested_comparison {
            for c in collect_formula_column_indices(nf) {
                if !cols.contains(&c) {
                    cols.push(c);
                }
            }
        }
        cols.into_iter().map(|c| column_title_at(source_ds, c)).collect()
    } else if let Some(tab) = cox_tab {
        tab.row_labels.clone()
    } else {
        Vec::new()
    };
    let non_converged = up_to_date && res.scalars.iter().any(|sc| sc.key == "Converged" && sc.value == 0.0);
    let (any_se_finite, any_se_missing) = if let Some(tab) = cox_tab {
        let se_col = tab.column_headers.iter().position(|h| h == "SE").unwrap_or(1);
        let any_fin = tab.rows.iter().any(|r| matches!(r.get(se_col), Some(ResultCell::Number { value, .. }) if value.is_finite()));
        let any_miss = tab.rows.iter().any(|r| !matches!(r.get(se_col), Some(ResultCell::Number { value, .. }) if value.is_finite()))
            || tab.footnotes.iter().any(|f| {
                let fl = f.to_ascii_lowercase();
                fl.contains("did not converge") || fl.contains("separation") || fl.contains("non-estimable se")
            });
        (any_fin, any_miss)
    } else {
        (true, non_converged)
    };
    let has_concordance = cox_tab.is_none() || res.lookup_scalar("Concordance (C-index)", None).is_some();
    let has_schoenfeld = cox_tab.is_none() || res.lookup_scalar("Global Schoenfeld P", None).is_some();

    let mut reported_parts: Vec<&str> = vec!["regression coefficients (beta)"];
    if cox_tab.is_none() || (!non_converged && !any_se_missing) {
        reported_parts.push("Wald z-statistics");
        reported_parts.push("hazard ratios with confidence intervals");
    } else if any_se_finite {
        reported_parts.push("hazard ratios");
        reported_parts.push("Wald z-statistics and confidence intervals where estimable");
    } else {
        reported_parts.push("hazard ratios");
    }
    if has_concordance {
        reported_parts.push("Harrell's concordance index (C-index)");
    }
    reported_parts.push("likelihood-ratio omnibus test");
    if has_schoenfeld {
        reported_parts.push("Schoenfeld residual proportional-hazards tests");
    }
    let reported_clause = if let Some((last, head)) = reported_parts.split_last() {
        if head.is_empty() { (*last).to_owned() } else { format!("{}, and {last}", head.join(", ")) }
    } else {
        String::new()
    };

    let mut runs = vec![
        plain("Semi-parametric Cox proportional hazards regression modeled time "),
        code(column_title_at(source_ds, time_column)),
        plain(" and event status "),
        code(column_title_at(source_ds, status_column)),
        plain(" across predictors ("),
    ];
    push_code_list(&mut runs, eff_pred_labels);
    runs.push(plain(format!(") using {tie_lbl} tie handling. Reported outputs include {reported_clause}.")));
    if non_converged {
        runs.push(plain(
            " The Cox partial-likelihood fit did not converge (or exhibited monotone likelihood / separation); non-estimable standard errors, Wald z-statistics, P values, and hazard-ratio confidence intervals were omitted.",
        ));
    } else if any_se_missing {
        runs.push(plain(
            " Separation or collinearity prevented variance estimation for one or more covariates; non-estimable standard errors, Wald z-statistics, P values, and hazard-ratio confidence intervals were omitted.",
        ));
    }
    if !has_concordance {
        runs.push(plain(" Harrell's concordance index (C-index) was unavailable because no comparable subject pairs existed."));
    }
    if !has_schoenfeld {
        if non_converged || any_se_missing {
            runs.push(plain(
                " Schoenfeld proportional-hazards residual tests were omitted because the fit did not converge or covariance was non-estimable.",
            ));
        } else {
            runs.push(plain(
                " Schoenfeld proportional-hazards residual tests were omitted because fewer than 3 events (or fewer than 2 distinct event times) were observed.",
            ));
        }
    }
    if ci_method == RegressionCiMethod::ProfileLikelihood {
        let recorded_ci = if up_to_date { tab_first_row_text(res, "cox-beta-cis", "CI method") } else { None };
        if recorded_ci == Some("Wald") {
            if non_converged {
                runs.push(plain(
                    " Profile-likelihood confidence intervals were requested, but asymptotic Wald confidence intervals were used as a fallback where estimable.",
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
        let omitted =
            up_to_date.then(|| res.tabs.iter().find(|t| t.id == "cox-nested-comparison").and_then(nested_comparison_omitted_reason)).flatten();
        if let Some(reason) = omitted {
            runs.push(plain(format!(
                " Nested Cox partial-likelihood ratio test against the reduced specification was omitted because {reason}; models were compared via Delta AICc instead."
            )));
        } else {
            runs.push(plain(" Nested model comparison evaluated a partial-likelihood ratio test against a reduced specification."));
        }
    }
    if emit_cox_snell_residuals {
        runs.push(plain(" Cox-Snell and covariate residual diagnostics were emitted."));
    }
    if !covariate_profiles.is_empty() {
        runs.push(plain(format!(" Predicted survival curves were generated for {} covariate profile(s).", covariate_profiles.len())));
    }
    append_custom_status_coding_run(&mut runs, status_codes, treat_other_as, source_ds);
    para(runs)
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
            status_codes,
            treat_other_as,
            ratio_median_ci,
            mv_status_columns,
            mv_group_columns,
            compute_rmst,
            rmst_horizon,
            reference_group,
            display_metric,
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
                "Time-to-event distributions with right-censoring were estimated by the Kaplan-Meier product-limit method using {ci_mode} (pointwise CIs omitted as unavailable at S(t) = 0 and S(t) = 1 where boundary Greenwood variance is indeterminate or zero).{comparison_sentence}"
            ))];
            // Explicit pairs set their own direction, and a single cohort has no hazard ratio.
            let has_tab = |id: &str| res.tabs.iter().any(|t| t.id == id);
            let free_direction = multiplicity.selected_pairs.is_none();
            let reference_sets_direction = if up_to_date {
                has_tab("hazard-ratio") || (free_direction && has_tab("survival-pairwise"))
            } else {
                !is_single_cohort && !paired_multi_endpoints && (free_direction || est_cohorts == Some(2))
            };
            if let Some(ref_grp) = reference_group
                && reference_sets_direction
            {
                let ref_label = match ref_grp {
                    curvebook_doc::StableGroupRef::Level { label } => label.trim().to_owned(),
                    curvebook_doc::StableGroupRef::Column { index } => column_title_at(source_ds, *index),
                };
                if !ref_label.is_empty() {
                    runs.push(plain(format!(" Hazard ratios use {ref_label} as the reference denominator.")));
                }
            }
            if let Some(metric) = display_metric
                && *metric != curvebook_doc::SurvivalDisplayMetric::FractionSurvival
            {
                runs.push(plain(format!(
                    " Schedule table values, Greenwood SE, and inverted/scaled CIs were displayed as {}; inference tests and medians remained invariant.",
                    metric.schedule_value_header()
                )));
            }
            if let (Some(tc), Some(sc)) = (mv_time_column, mv_status_column) {
                let g_lbl = mv_group_column.map_or_else(|| String::from("none"), |gc| column_title_at(source_ds, gc));
                push_labeled_code(&mut runs, " Extracted from multivariable columns: time=", column_title_at(source_ds, *tc), "");
                push_labeled_code(&mut runs, ", status=", column_title_at(source_ds, *sc), "");
                push_labeled_code(&mut runs, ", group=", g_lbl, ".");
            }
            append_custom_status_coding_run(&mut runs, status_codes.as_ref(), *treat_other_as, source_ds);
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
            if paired_multi_endpoints {
                if has_explicit_multiplicity {
                    runs.push(plain(
                        " Multiple endpoints on the same subjects are paired rather than independent cohorts, so independent pairwise log-rank post-hoc comparisons were not computed.",
                    ));
                }
            } else if up_to_date && !res.tabs.iter().any(|t| t.id == "survival-pairwise") {
                if has_explicit_multiplicity {
                    if multi_status {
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
            status_codes,
            treat_other_as,
            ..
        } => describe_cox_ph(
            CoxDescribeArgs {
                time_column: *time_column,
                status_column: *status_column,
                predictor_columns,
                tie_method: *tie_method,
                formula: formula.as_ref(),
                covariate_profiles,
                nested_comparison: nested_comparison.as_ref(),
                emit_cox_snell_residuals: *emit_cox_snell_residuals,
                ci_method: *ci_method,
                status_codes: status_codes.as_ref(),
                treat_other_as: *treat_other_as,
            },
            res,
            source_ds,
        ),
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
    let ci_omitted = matches!(s.evaluation_scope, Some(curvebook_doc::RocEvaluationScope::ApparentInSample))
        || recorded_ci.is_some_and(|c| {
            let low = c.to_ascii_lowercase();
            low.contains("omit") || low.contains("apparent") || low.contains("undefined")
        });
    let is_lower = matches!(s.abnormal_direction, curvebook_doc::RocAbnormalDirection::LowerIsPositive);
    let dir_clause = if is_lower {
        " Direction used: lower score values indicate the positive/abnormal group."
    } else {
        " Direction used: higher score values indicate the positive/abnormal group."
    };
    let scope_clause = match s.evaluation_scope {
        Some(curvebook_doc::RocEvaluationScope::ApparentInSample) => {
            " Evaluation scope: apparent in-sample scores (inferential AUC SE, CI, and P value omitted to avoid optimism bias)."
        }
        Some(curvebook_doc::RocEvaluationScope::ExternalValidation) => " Evaluation scope: external/independent validation scores.",
        None => " Evaluation scope: unspecified.",
    };
    let op_str = if is_lower { "<=" } else { ">=" };
    let prespec_clause = match s.prespecified_cutpoint {
        Some(c) if matches!(s.evaluation_scope, Some(curvebook_doc::RocEvaluationScope::ApparentInSample)) => format!(
            " Apparent in-sample sensitivity and specificity were evaluated at the declared cutpoint {op_str} {} (Wilson score confidence intervals omitted due to optimism bias).",
            format_exact_float(c)
        ),
        Some(c) => format!(
            " Sensitivity and specificity with Wilson (1927) score confidence intervals were evaluated at the pre-specified cutpoint {op_str} {}.",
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
    let auc_clause = if ci_omitted {
        String::from("and area under the curve (AUC)")
    } else {
        format!("and area under the curve (AUC) with confidence intervals via {ci_method}{p_clause}")
    };
    let omitted_clause =
        if res.is_computed_readable() && ci_omitted && !matches!(s.evaluation_scope, Some(curvebook_doc::RocEvaluationScope::ApparentInSample)) {
            " Inferential AUC SE, CI, and P value were omitted (see summary table reason)."
        } else {
            ""
        };
    vec![ReportBlock::Paragraph(vec![plain(format!(
        "Diagnostic discrimination was quantified via Receiver Operating Characteristic (ROC) curve analysis, computing sensitivity, specificity, an exploratory (post-selection) Youden's J cutpoint, {auc_clause}.{dir_clause}{scope_clause}{omitted_clause}{prespec_clause}{optimism_clause}"
    ))])]
}

#[cfg(test)]
mod tests {
    use curvebook_doc::{
        AnalysisKind, AnalysisSpec, ChecklistItem, ChecklistStatus, ContingencyMethod, ContingencySpec, ContingencyTable, DataSheet, ProjectDocument,
        ResultSheet, ResultStatus, SheetId, TableArchetype,
    };

    use crate::{ReportFormat, generate_methods_report};

    #[test]
    fn contingency_methods_report_surfaces_blank_trend_columns_skipped() -> Result<(), Box<dyn std::error::Error>> {
        let mut doc = ProjectDocument::new("TrendBlank")?;
        doc.add_data_sheet(DataSheet::new("ct-1", "CT", TableArchetype::Contingency(ContingencyTable::new(4, 2)?))?)?;
        let ca_kind = AnalysisKind::Contingency(ContingencySpec { method: ContingencyMethod::CochranArmitageTrend, ..Default::default() });
        let mut ct_rs = ResultSheet::new(AnalysisSpec::new("ca-1", "ct-1", ca_kind)?)?;
        ct_rs.status = ResultStatus::UpToDate;
        ct_rs.checklist.push(ChecklistItem {
            assumption: "Blank columns skipped".into(),
            status: ChecklistStatus::Warn,
            diagnostic_metric: None,
            explanation: "Skipped completely blank column(s) (BlankMid) before assigning Cochran-Armitage ordinal scores.".into(),
            remediation: None,
        });
        doc.add_result_sheet(ct_rs)?;
        let txt = generate_methods_report(&doc, &SheetId::new("ca-1"), ReportFormat::PlainText)?;
        assert!(txt.contains("BlankMid"), "{txt}");
        Ok(())
    }

    #[test]
    fn contingency_methods_report_discloses_unavailable_and_open_effect_cis() -> Result<(), Box<dyn std::error::Error>> {
        use curvebook_doc::{CiBound, ResultCell, ResultTab, ResultTabKind};

        let mut doc = ProjectDocument::new("ContingencyLimits")?;
        doc.add_data_sheet(DataSheet::new("ct-1", "CT", TableArchetype::Contingency(ContingencyTable::new(2, 2)?))?)?;
        let kind = AnalysisKind::Contingency(ContingencySpec { compute_odds_and_risk_ratios: true, ..Default::default() });
        let mut rs = ResultSheet::new(AnalysisSpec::new("res-1", "ct-1", kind)?)?;
        rs.status = ResultStatus::UpToDate;
        rs.tabs.push(ResultTab {
            id: "contingency-ratios".into(),
            title: "Effect sizes & diagnostic proportions".into(),
            kind: ResultTabKind::ParametersAndConfidenceIntervals,
            column_headers: vec!["Estimate".into(), "95% CI".into()],
            row_labels: vec!["Odds ratio (Baptista-Pike CI)".into(), "Relative risk (Koopman CI)".into()],
            rows: vec![
                vec![ResultCell::Empty, ResultCell::Text("Undefined: zero column margin".into())],
                vec![ResultCell::Text("∞".into()), ResultCell::ConfidenceInterval { lower: CiBound::Finite(1.2), upper: CiBound::Open }],
            ],
            footnotes: Vec::new(),
        });
        doc.add_result_sheet(rs)?;
        let txt = generate_methods_report(&doc, &SheetId::new("res-1"), ReportFormat::PlainText)?;
        assert!(txt.contains("Odds ratio (Baptista-Pike CI)") && txt.contains("Undefined: zero column margin"), "{txt}");
        assert!(txt.contains("open infinite bound"), "{txt}");
        Ok(())
    }

    #[test]
    fn roc_methods_report_omits_ci_for_apparent_scope_and_states_direction_and_scope() -> Result<(), Box<dyn std::error::Error>> {
        use curvebook_doc::{RocAbnormalDirection, RocEvaluationScope, RocSpec};

        let render = |spec_inner: RocSpec| -> Result<String, Box<dyn std::error::Error>> {
            let mut rs = ResultSheet::new(AnalysisSpec::new("roc-1", "d-1", AnalysisKind::RocCurve(spec_inner))?)?;
            rs.status = ResultStatus::UpToDate;
            let AnalysisKind::RocCurve(s) = &rs.analysis.kind else {
                return Err("expected RocCurve analysis kind".into());
            };
            let blocks = super::describe_roc(s, &rs);
            let txt = blocks
                .into_iter()
                .flat_map(|b| match b {
                    crate::ReportBlock::Paragraph(runs) => runs,
                    _ => Vec::new(),
                })
                .map(|r| match r {
                    crate::TextRun::Plain(t) | crate::TextRun::Bold(t) | crate::TextRun::Code(t) => t,
                    crate::TextRun::Math { plain, .. } => plain,
                })
                .collect::<Vec<_>>()
                .join("");
            Ok(txt)
        };

        let apparent = render(RocSpec {
            evaluation_scope: Some(RocEvaluationScope::ApparentInSample),
            abnormal_direction: RocAbnormalDirection::LowerIsPositive,
            ..Default::default()
        })?;
        assert!(!apparent.contains("confidence intervals via"), "apparent scope must omit CI clause: {apparent}");
        assert!(apparent.contains("Direction used: lower score values"), "{apparent}");

        let unspecified = render(RocSpec { evaluation_scope: None, ..Default::default() })?;
        assert!(unspecified.contains("Evaluation scope: unspecified."), "{unspecified}");
        assert!(unspecified.contains("Direction used: higher score values"), "{unspecified}");

        let external = render(RocSpec { evaluation_scope: Some(RocEvaluationScope::ExternalValidation), ..Default::default() })?;
        assert!(external.contains("confidence intervals via"), "{external}");
        assert!(external.contains("external/independent validation"), "{external}");

        // F1 sibling: apparent in-sample scope with prespecified_cutpoint must not claim Wilson CIs were computed.
        let apparent_cut =
            render(RocSpec { evaluation_scope: Some(RocEvaluationScope::ApparentInSample), prespecified_cutpoint: Some(2.5), ..Default::default() })?;
        assert!(!apparent_cut.contains("Wilson (1927) score confidence intervals were evaluated"), "{apparent_cut}");
        assert!(
            apparent_cut.contains("Apparent in-sample sensitivity and specificity were evaluated at the declared cutpoint >= 2.5"),
            "{apparent_cut}"
        );
        assert!(apparent_cut.contains("Wilson score confidence intervals omitted due to optimism bias"), "{apparent_cut}");

        let external_cut = render(RocSpec {
            evaluation_scope: Some(RocEvaluationScope::ExternalValidation),
            prespecified_cutpoint: Some(2.5),
            ..Default::default()
        })?;
        assert!(
            external_cut.contains("Wilson (1927) score confidence intervals were evaluated at the pre-specified cutpoint >= 2.5"),
            "{external_cut}"
        );
        Ok(())
    }
}
