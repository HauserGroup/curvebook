//! Analysis description dispatch, descriptive/transform/simulation narratives, and power specs.

use std::fmt::Write as _;

use curvebook_doc::{
    AnalysisKind, AnalysisSpec, AsymmetricCiTransformPolicy, BaselineKind, BaselineOperation, ChecklistStatus, ContingencySimDesign,
    CorrelationPowerMethod, DataSheet, DescriptiveSpec, ErrorPropagationMode, ExtractColumnRef, FractionDenominator, FractionOfTotalSpec,
    FrequencyBinningRule, FrequencyDistributionSpec, FrequencyOutputMode, MathTransformPreset, MonteCarloHitOp, MonteCarloSpec, NormalizeAnchor,
    OutlierSpec, PharmacologyTransformPreset, PowerAnalysisSpec, PowerEffectSpec, PowerOneSidedDirection, PowerSolveTarget, PowerTailMode,
    PowerTestFamily, ProjectDocument, ProportionCiMethod, ResultSheet, RowStatisticsSpec, RowSummaryKind, SimulationMode, SimulationNoise,
    SubcolumnAggregation, SubcolumnMode, TransformAnalysisSpec, TwoProportionsMethod,
};

use super::describe_groups::{
    describe_ancova, describe_bland_altman, describe_factorial_anova, describe_levene_test, describe_manova, describe_multiple_row_tests,
    describe_nested, describe_one_way_anova, describe_pvalue_stack, describe_two_group,
};
use super::describe_models::{
    describe_cmh, describe_competing_risks, describe_contingency, describe_glm, describe_multivariate, describe_passing_bablok, describe_roc,
    describe_survival,
};
use super::describe_regression::{
    describe_area_under_curve, describe_curve_calculus, describe_linear_regression, describe_nonlinear_regression, describe_simple_logistic,
    describe_spline_lowess, format_hook_source_with_doc,
};
use super::{ReportBlock, code, column_title_at, format_exact_float, plain, plain_para};

pub(super) fn describe_analysis_kind(
    doc: &ProjectDocument,
    spec: &AnalysisSpec,
    res: &ResultSheet,
    source_ds: Option<&DataSheet>,
) -> Vec<ReportBlock> {
    match &spec.kind {
        AnalysisKind::TwoGroupComparison(s) => describe_two_group(s, res, source_ds),
        AnalysisKind::MultipleRowTTests(s) => describe_multiple_row_tests(s, res),
        AnalysisKind::OneWayAnova(s) => describe_one_way_anova(s, res, source_ds),
        AnalysisKind::Ancova(s) => describe_ancova(s, res, source_ds),
        AnalysisKind::FactorialAnova(s) => describe_factorial_anova(s, res, source_ds),
        AnalysisKind::NestedComparison(s) => describe_nested(s, res, source_ds),
        AnalysisKind::BlandAltman(s) => describe_bland_altman(s, source_ds, spec.confidence_level.percent()),
        AnalysisKind::PassingBablok(s) => describe_passing_bablok(s, source_ds),
        AnalysisKind::PValueStack(s) => describe_pvalue_stack(s, source_ds),
        AnalysisKind::PowerAnalysis(s) => {
            let effective = resolve_effective_power_spec(doc, res, s);
            let mut blocks = vec![ReportBlock::Paragraph(vec![plain(describe_power_analysis_spec_base(&effective))])];
            if let Some(da_prose) = describe_power_design_analysis(&effective, Some(res)) {
                blocks.push(ReportBlock::Paragraph(vec![plain(da_prose)]));
            }
            blocks
        }
        AnalysisKind::Contingency(s) => describe_contingency(s, spec, source_ds, res),
        AnalysisKind::Survival(s) => describe_survival(s, res, source_ds),
        AnalysisKind::RocCurve(s) => describe_roc(s, res),
        AnalysisKind::GeneralizedLinearModel(s) => describe_glm(s, res, source_ds),
        AnalysisKind::Multivariate(s) => describe_multivariate(s, res, source_ds),
        AnalysisKind::LinearRegression(s) => describe_linear_regression(s, res),
        AnalysisKind::NonlinearRegression(s) => describe_nonlinear_regression(doc, s, res, source_ds),
        AnalysisKind::FitSplineLowess(s) => describe_spline_lowess(s, res),
        AnalysisKind::AreaUnderCurve(s) => describe_area_under_curve(s, res, source_ds),
        AnalysisKind::DescriptiveStats(s) => describe_descriptive(s, res, source_ds),
        AnalysisKind::OutlierDetection(s) => describe_outlier_detection(s),
        AnalysisKind::Transform(s) => describe_transform(s, source_ds),
        AnalysisKind::SimpleLogisticRegression(s) => describe_simple_logistic(s, res),
        AnalysisKind::LeveneTest(s) => describe_levene_test(s),
        AnalysisKind::Manova(s) => describe_manova(s, source_ds),
        AnalysisKind::CompetingRisks(s) => describe_competing_risks(s, res, source_ds),
        AnalysisKind::CochranMantelHaenszel(s) => describe_cmh(s, res, source_ds),
        AnalysisKind::ImportedSnapshot(s) => {
            let label = if s.original_kind_label.trim().is_empty() { "Imported analysis" } else { s.original_kind_label.as_str() };
            vec![ReportBlock::Paragraph(vec![plain(format!("Preserved external result snapshot ({label}); not computed by CurveBook."))])]
        }
        AnalysisKind::RowStatistics(s) => describe_row_statistics(s, source_ds, spec.confidence_level.percent()),
        AnalysisKind::FractionOfTotal(s) => describe_fraction_of_total(s, res, spec.confidence_level.percent()),
        AnalysisKind::CurveCalculus(s) => describe_curve_calculus(s),
        AnalysisKind::MonteCarloSimulation(s) => describe_monte_carlo(doc, s),
        AnalysisKind::FrequencyDistribution(s) => describe_frequency_distribution(s, res),
    }
}

fn describe_frequency_distribution(s: &FrequencyDistributionSpec, res: &ResultSheet) -> Vec<ReportBlock> {
    let requested_desc = match s.binning_rule {
        FrequencyBinningRule::AutoSturges => String::from("Sturges' rule (Sturges, 1926)"),
        FrequencyBinningRule::AutoScott => String::from("Scott's normal-reference rule (Scott, 1979)"),
        FrequencyBinningRule::AutoFreedmanDiaconis => String::from("the Freedman-Diaconis interquartile-range rule (Freedman & Diaconis, 1981)"),
        FrequencyBinningRule::ExplicitWidth { width } => format!("an explicit uniform bin width of {}", format_exact_float(width)),
    };
    let effective_note = if res.is_computed_readable() {
        res.checklist.iter().find(|c| c.assumption == "Binning rule" && c.status == ChecklistStatus::Warn).map(|c| c.explanation.as_str())
    } else {
        None
    };
    let base_rule_desc = match effective_note {
        Some(note) if note.contains("single unit-width bin") => {
            String::from("a single unit-width bin centered on the constant active data value (automatic binning fallback)")
        }
        Some(note) if note.contains("to Sturges' rule") => {
            format!("Sturges' rule (Sturges, 1926; fallback from {requested_desc})")
        }
        Some(note) if note.contains("to Scott's rule") => {
            format!("Scott's normal-reference rule (Scott, 1979; fallback from {requested_desc} due to zero IQR)")
        }
        Some(note) if note.contains("capped at") => {
            format!("{requested_desc} (bin count capped at the automatic safety ceiling)")
        }
        _ => requested_desc,
    };
    let rule_desc = if effective_note.is_some_and(|note| note.contains("Floating-point resolution")) {
        match res.lookup_scalar("Bin count", None) {
            Some(k) if k >= 1.0 => {
                format!("{base_rule_desc} (reduced to {} strictly ascending bin(s) due to floating-point precision)", format_exact_float(k))
            }
            _ => format!("{base_rule_desc} (bin count reduced due to floating-point precision)"),
        }
    } else {
        base_rule_desc
    };
    let bounds_desc = match (s.first_bin_center, s.last_bin_center) {
        (Some(lo), Some(hi)) => format!(" spanning bin centers from {} to {}", format_exact_float(lo), format_exact_float(hi)),
        (Some(lo), None) => format!(" anchored at first bin center {}", format_exact_float(lo)),
        (None, Some(hi)) => format!(" anchored at last bin center {}", format_exact_float(hi)),
        (None, None) => String::new(),
    };
    let mode_desc = match s.output_mode {
        FrequencyOutputMode::Counts => "raw counts per bin",
        FrequencyOutputMode::RelativeFrequency => "relative frequencies per bin",
        FrequencyOutputMode::Percentages => "percentages per bin",
        FrequencyOutputMode::Density => "probability density per bin",
        FrequencyOutputMode::CumulativeCounts => "cumulative counts up to each upper bin edge",
        FrequencyOutputMode::CumulativeFrequency => "cumulative relative frequencies (empirical CDF at upper bin edges)",
        FrequencyOutputMode::CumulativePercentages => "cumulative percentages up to each upper bin edge",
    };
    let agg_desc = match s.aggregation {
        SubcolumnAggregation::PooledGrandSample => "pooling all active replicate observations within each data set",
        SubcolumnAggregation::RowMeans => "averaging active replicates per row before binning",
        SubcolumnAggregation::PerSubcolumn => "tabulating each replicate subcolumn separately",
    };
    let gauss_desc = if s.overlay_gaussian {
        let curve_kind = if s.output_mode.is_cumulative() { "cumulative distribution" } else { "density" };
        if res.is_computed_readable() {
            let emitted_gauss = res.fitted_curves.iter().filter(|c| c.equation_id.starts_with("histogram_gaussian_")).count();
            let skipped_gauss = res.checklist.iter().any(|c| c.assumption == "Gaussian density overlay" && c.status == ChecklistStatus::Warn);
            if emitted_gauss == 0 {
                String::from(" A Gaussian overlay was requested but omitted because n < 2 or sample SD equaled zero.")
            } else if skipped_gauss {
                format!(
                    " A Gaussian {curve_kind} curve parameterized by sample mean and SD was overlaid for series with n >= 2 and positive SD (omitted where n < 2 or SD = 0)."
                )
            } else {
                format!(" A Gaussian {curve_kind} curve parameterized by each series' sample mean and SD was overlaid.")
            }
        } else {
            format!(" A Gaussian {curve_kind} curve parameterized by each series' sample mean and SD was overlaid.")
        }
    } else {
        String::new()
    };
    vec![ReportBlock::Paragraph(vec![plain(format!(
        "Frequency distributions were tabulated into uniform right-closed bins using {rule_desc}{bounds_desc}, {agg_desc}, and reported as {mode_desc}.{gauss_desc}"
    ))])]
}

fn describe_row_statistics(s: &RowStatisticsSpec, source_ds: Option<&DataSheet>, conf_percent: f64) -> Vec<ReportBlock> {
    let conf_pct = format_exact_float(conf_percent);
    let summary_desc = match s.summary {
        RowSummaryKind::MeanSd => String::from("arithmetic mean, sample standard deviation (SD), and active replicate count N"),
        RowSummaryKind::MeanSem => String::from("arithmetic mean, standard error of the mean (SEM), and active replicate count N"),
        RowSummaryKind::MeanCv => String::from("arithmetic mean, percentage coefficient of variation (%CV), and active replicate count N"),
        RowSummaryKind::MeanCi => format!("arithmetic mean and two-sided Student's t {conf_pct}% confidence interval"),
        RowSummaryKind::MeanMinMax => String::from("arithmetic mean with minimum and maximum bounds"),
        RowSummaryKind::Total => String::from("row-wise sum (total) across active entries"),
        RowSummaryKind::MedianQuartiles => {
            String::from("median with first/third quartiles (Q1, Q3) and interquartile range (IQR; Hyndman-Fan type 6)")
        }
        RowSummaryKind::MedianMinMax => String::from("median with minimum and maximum bounds"),
        RowSummaryKind::MedianPercentiles => {
            let upper = s.upper_percentile.unwrap_or(90.0);
            let lower = 100.0 - upper;
            format!(
                "median (Hyndman-Fan type 6) with symmetric {}th and {}th percentiles (Hyndman-Fan type 7)",
                format_exact_float(lower),
                format_exact_float(upper)
            )
        }
        RowSummaryKind::GeometricMeanSd => String::from("geometric mean and geometric SD factor over strictly positive observations"),
        RowSummaryKind::GeometricMeanCi => {
            format!("geometric mean and back-transformed {conf_pct}% confidence interval over strictly positive observations")
        }
    };
    let scope_desc = match source_ds.map(|ds| &ds.archetype) {
        Some(curvebook_doc::TableArchetype::Column(_) | curvebook_doc::TableArchetype::MultipleVariables(_)) => "across selected columns in each row",
        _ => "across active replicates in each row",
    };
    let is_pre_sum = source_ds.is_some_and(|ds| ds.archetype.primary_subcolumn_mode().is_some_and(SubcolumnMode::is_pre_summarized));
    let pre_sum_note = if is_pre_sum {
        " On pre-summarized tables, raw-replicate-only metrics (min/max, order statistics, and geometric summaries) are left blank where not reconstructible from entered summaries."
    } else {
        ""
    };
    vec![ReportBlock::Paragraph(vec![plain(format!(
        "Row-wise summary statistics computed the {summary_desc} {scope_desc}, exposing an analyzable summary table for downstream analyses.{pre_sum_note}"
    ))])]
}

fn describe_fraction_of_total(s: &FractionOfTotalSpec, res: &ResultSheet, conf_percent: f64) -> Vec<ReportBlock> {
    let scale = if s.output_percent { "percentages (0% to 100%)" } else { "unit fractions (0.0 to 1.0)" };
    let denom = match s.denominator {
        FractionDenominator::ColumnTotal => "column totals",
        FractionDenominator::RowTotal => "row totals",
        FractionDenominator::GrandTotal => "the table grand total",
        FractionDenominator::AllThree => "column, row, and grand totals in separate output tabs",
    };
    let ci_note = match s.ci_method {
        ProportionCiMethod::None => String::new(),
        ProportionCiMethod::Wilson | ProportionCiMethod::ClopperPearson => {
            let method_lbl = match s.ci_method {
                ProportionCiMethod::Wilson => "Wilson (1927) score",
                ProportionCiMethod::ClopperPearson => "exact Clopper-Pearson (1934) beta-quantile",
                ProportionCiMethod::None => "",
            };
            let conf_str = format_exact_float(conf_percent);
            if res.is_computed_readable() {
                let mut computed_ci = 0_usize;
                let mut omitted_ci = 0_usize;
                for tab in &res.tabs {
                    if !tab.id.starts_with("fraction-") {
                        continue;
                    }
                    let ci_pairs: Vec<(usize, usize)> = tab
                        .column_headers
                        .iter()
                        .enumerate()
                        .filter_map(|(idx, h)| {
                            if h.ends_with("(Lower CI)") && idx >= 1 {
                                Some((idx, idx - 1))
                            } else if h.ends_with("(Upper CI)") && idx >= 2 {
                                Some((idx, idx - 2))
                            } else {
                                None
                            }
                        })
                        .collect();
                    for row in &tab.rows {
                        for &(c_idx, val_idx) in &ci_pairs {
                            let val_present = !matches!(row.get(val_idx), None | Some(curvebook_doc::ResultCell::Empty));
                            if !val_present {
                                continue;
                            }
                            match row.get(c_idx) {
                                Some(curvebook_doc::ResultCell::Number { value, .. }) if value.is_finite() => computed_ci += 1,
                                Some(curvebook_doc::ResultCell::ConfidenceInterval { .. }) => computed_ci += 1,
                                _ => omitted_ci += 1,
                            }
                        }
                    }
                }
                if computed_ci == 0 {
                    format!(
                        " Binomial proportion {conf_str}% confidence intervals ({method_lbl}) were requested but omitted because the table does not contain unaveraged non-negative integer counts."
                    )
                } else if omitted_ci > 0 {
                    format!(
                        " Binomial proportion {conf_str}% confidence intervals ({method_lbl}) were computed only for eligible unaveraged non-negative integer count totals and omitted on non-integer or averaged cells."
                    )
                } else {
                    format!(
                        " Binomial proportion {conf_str}% confidence intervals were computed for non-negative integer count tables using the {method_lbl} interval."
                    )
                }
            } else {
                format!(
                    " Binomial proportion {conf_str}% confidence intervals were computed for non-negative integer count tables using the {method_lbl} interval."
                )
            }
        }
    };
    vec![ReportBlock::Paragraph(vec![plain(format!(
        "Fraction-of-total reduction expressed each active cell as {scale} relative to {denom}, exposing an analyzable table for downstream analyses.{ci_note}"
    ))])]
}

fn describe_monte_carlo(doc: &ProjectDocument, s: &MonteCarloSpec) -> Vec<ReportBlock> {
    let mut runs = vec![plain(format!(
        "A deterministic chained Monte Carlo simulation (Metropolis & Ulam 1949; Robert & Casella 2004) executed {} iteration(s) from master seed {} using SplitMix64/Xoshiro256** per-iteration seed derivation.",
        s.iterations, s.seed
    ))];
    if let Some(ref ds_id) = s.downstream_result_sheet_id {
        runs.push(plain(" Each simulated dataset re-evaluated downstream analysis sheet "));
        runs.push(code(ds_id.as_str()));
        runs.push(plain("."));
    }
    if !s.tracked_scalars.is_empty() {
        let labels: Vec<&str> = s.tracked_scalars.iter().map(|t| t.label.as_str()).collect();
        runs.push(plain(format!(" Tracked scalars recorded per iteration: {}.", labels.join(", "))));
    }
    if !s.hit_rules.is_empty() {
        let rule_descs: Vec<String> = s
            .hit_rules
            .iter()
            .map(|r| {
                let name = s.tracked_scalars.get(r.scalar_index).map_or("scalar", |t| t.label.as_str());
                match r.op {
                    MonteCarloHitOp::LessThan => format!("{name} < {}", format_exact_float(r.threshold)),
                    MonteCarloHitOp::LessOrEqual => format!("{name} <= {}", format_exact_float(r.threshold)),
                    MonteCarloHitOp::GreaterThan => format!("{name} > {}", format_exact_float(r.threshold)),
                    MonteCarloHitOp::GreaterOrEqual => format!("{name} >= {}", format_exact_float(r.threshold)),
                    MonteCarloHitOp::Between => {
                        format!("{} <= {name} <= {}", format_exact_float(r.threshold), format_exact_float(r.upper_threshold.unwrap_or(r.threshold)))
                    }
                }
            })
            .collect();
        runs.push(plain(format!(
            " Iterations were partitioned into Hits, Not Hits, and All summaries under the conjunction: {}.",
            rule_descs.join(" AND ")
        )));
    } else {
        runs.push(plain(" Summary statistics and per-iteration tables were emitted for All, Hits, and Not Hits partitions."));
    }
    let downstream_excludes_flagged = s.downstream_result_sheet_id.as_ref().is_some_and(|cid| {
        doc.result_sheet(cid).is_some_and(|rs| {
            matches!(
                &rs.analysis.kind,
                AnalysisKind::NonlinearRegression(nl) if nl.fit_flag_rules.as_ref().is_some_and(|rules| rules.exclude_flagged_from_summary)
            )
        })
    });
    if s.exclude_flagged_fits || downstream_excludes_flagged {
        runs.push(plain(" Iterations with flagged, ambiguous, or non-converged downstream nonlinear fits were excluded from summaries."));
    }
    vec![ReportBlock::Paragraph(runs)]
}

fn describe_descriptive(s: &DescriptiveSpec, res: &ResultSheet, source_ds: Option<&DataSheet>) -> Vec<ReportBlock> {
    const POOLED_DESC: &str = "Pre-summarized descriptive statistics reconstructed pooled mean, pooled SD, pooled SEM, and confidence intervals of the mean from entered Mean, Spread, and N entries (raw quantiles, normality tests, Q-Q plots, and rank-based tests require raw replicates).";
    const MEDIAN_IQR_DESC: &str = "Pre-summarized descriptive statistics reported entered medians and interquartile bounds (Q1, Q3, IQR) without fabricating arithmetic mean, SD, SEM, sample size N, confidence intervals, or normality tests.";
    const NORM_DESC: &str = " Normality and lognormality were evaluated using D'Agostino-Pearson, Shapiro-Wilk, Kolmogorov-Smirnov (Lilliefors), and Anderson-Darling tests.";

    let summary_mode = source_ds.and_then(|ds| ds.archetype.primary_subcolumn_mode()).filter(|m| m.is_pre_summarized());
    let summary_tab_id = if res.is_computed_readable() {
        res.tabs
            .iter()
            .find(|t| {
                matches!(
                    t.id.as_str(),
                    "desc-pooled" | "desc-summary-no-n" | "desc-summary-median-iqr" | "desc-summary-limits" | "desc-summary-interval"
                )
            })
            .map(|t| t.id.as_str())
    } else {
        None
    };
    let is_summary = summary_tab_id.is_some() || (!res.is_computed_readable() && summary_mode.is_some());
    let has_normality = if res.is_computed_readable() {
        res.tabs.iter().any(|t| t.id == "normality")
    } else {
        !is_summary && (s.run_normality_battery || s.normality_only)
    };
    let (has_normal_qq, has_lognormal_qq) = if res.is_computed_readable() {
        (res.tabs.iter().any(|t| t.id == "normal-qq"), res.tabs.iter().any(|t| t.id == "lognormal-qq"))
    } else {
        (!is_summary && (s.emit_qq_tabs || s.normality_only || s.run_normality_battery), !is_summary && (s.emit_qq_tabs || s.normality_only))
    };
    let one_sample_tab = if res.is_computed_readable() { res.tabs.iter().find(|t| t.id == "one-sample") } else { None };
    let has_one_sample =
        if res.is_computed_readable() { one_sample_tab.is_some() } else { !is_summary && !s.normality_only && s.hypothetical_value.is_some() };

    let qq_note = match (has_normal_qq, has_lognormal_qq) {
        (true, true) => " Normal and lognormal Q-Q coordinate tables were emitted.",
        (true, false) => " A normal Q-Q coordinate table was emitted.",
        (false, true) => " A lognormal Q-Q coordinate table was emitted.",
        (false, false) => "",
    };
    let norm = if has_normality { NORM_DESC } else { "" };
    let sig_note = s.significant_digits.map_or_else(String::new, |d| format!(" Results were formatted to {d} significant digits."));
    let xy_x_note = if s.include_x_column && matches!(source_ds.map(|ds| &ds.archetype), Some(curvebook_doc::TableArchetype::Xy(_))) {
        " The independent X column was included alongside the selected Y columns."
    } else {
        ""
    };

    if is_summary {
        let base = match summary_tab_id {
            Some("desc-pooled") => POOLED_DESC,
            Some("desc-summary-no-n") => {
                "Pre-summarized descriptive statistics reported entered means and single-row spread without fabricating sample size N (pooled variance, confidence intervals, quantiles, and normality tests require N or raw replicates)."
            }
            Some("desc-summary-median-iqr") => MEDIAN_IQR_DESC,
            Some("desc-summary-limits" | "desc-summary-interval") => {
                "Pre-summarized descriptive statistics reported entered means and summary interval bounds without fabricating sample size N, SD, SEM, confidence intervals, quantiles, or normality tests."
            }
            _ => match summary_mode {
                Some(SubcolumnMode::MeanSdN | SubcolumnMode::MeanSemN | SubcolumnMode::MeanCvN) => POOLED_DESC,
                Some(SubcolumnMode::MedianIqr) => MEDIAN_IQR_DESC,
                _ => {
                    "Pre-summarized descriptive statistics reported entered summary values and bounds without fabricating missing sample size N, dispersion, quantiles, or normality tests."
                }
            },
        };
        let hypo = if has_one_sample && let Some(v) = s.hypothetical_value {
            let tests = if one_sample_tab.is_some_and(|t| t.row_labels.iter().any(|l| l.contains("Wilcoxon"))) {
                "One-sample t and Wilcoxon tests"
            } else {
                "One-sample t tests"
            };
            format!(" {tests} evaluated departures from hypothetical reference {}.", format_exact_float(v))
        } else {
            String::new()
        };
        return plain_para(format!("{base}{xy_x_note}{norm}{qq_note}{hypo}{sig_note}"));
    }

    if s.normality_only {
        return plain_para(format!(
            "Normality and lognormality assessment ran the four-test battery (D'Agostino-Pearson, Shapiro-Wilk, Kolmogorov-Smirnov/Lilliefors, and Anderson-Darling) on both raw and natural-logarithm-transformed strictly positive observations, together with exact Jacobian-corrected AICc relative likelihood comparing Gaussian versus lognormal distributions.{xy_x_note}{qq_note}"
        ));
    }
    let agg = match s.aggregation {
        SubcolumnAggregation::RowMeans => "row replicate means",
        SubcolumnAggregation::PerSubcolumn => "individual replicate subcolumns",
        SubcolumnAggregation::PooledGrandSample => "pooled replicate observations",
    };
    let quant_note = match s.quantile_estimator {
        curvebook_doc::QuantileEstimator::HyndmanFanType6 => String::new(),
        curvebook_doc::QuantileEstimator::HarrellDavis => String::from(
            " Quartiles (25th, 50th, and 75th percentiles) were computed with the Harrell-Davis (1982) regularized-incomplete-beta weighted order-statistic quantile estimator.",
        ),
    };
    let pct_note = s.custom_upper_percentile.map_or_else(String::new, |p_hi| {
        let p_lo = ((100.0 - p_hi) * 1e6).round() / 1e6;
        match s.quantile_estimator {
            curvebook_doc::QuantileEstimator::HyndmanFanType6 => format!(
                " Custom symmetric percentiles ({p_lo}% and {p_hi}%) were computed via Hyndman-Fan Type 6 linear interpolation matching standard quartiles."
            ),
            curvebook_doc::QuantileEstimator::HarrellDavis => format!(
                " Custom symmetric percentiles ({p_lo}% and {p_hi}%) were computed via the Harrell-Davis (1982) quantile estimator matching standard quartiles."
            ),
        }
    });
    let robust_spread_note = if s.visible_metrics.robust_spread
        && (!res.is_computed_readable() || res.scalars.iter().any(|sc| sc.key == "MadUnscaled"))
    {
        String::from(
            " Robust measures of data dispersion (unscaled MAD, consistency-scaled MAD = 1.4826 * MAD [Hampel, 1974], and Rousseeuw & Croux [1993] S_n and Q_n with finite-sample corrections) were reported to describe the spread of observations rather than the sampling precision of a location estimate.",
        )
    } else {
        String::new()
    };
    let std_visibility = curvebook_doc::DescriptiveMetricVisibility { robust_spread: false, trimmed_mean: false, ..s.visible_metrics };
    let is_all_preset = std_visibility == curvebook_doc::DescriptiveMetricVisibility::all();
    let is_new_default_preset = std_visibility == curvebook_doc::DescriptiveMetricVisibility::default_for_new_analysis();
    let hidden_count = s.visible_metrics.hidden_count();
    let vis_note = if !is_all_preset && !is_new_default_preset && hidden_count > 0 {
        format!(" A customized metric subset was displayed ({hidden_count} metric group(s) hidden).")
    } else {
        String::new()
    };
    let hypo = if has_one_sample && let Some(v) = s.hypothetical_value {
        format!(" One-sample t and Wilcoxon tests evaluated departures from hypothetical reference {}.", format_exact_float(v))
    } else {
        String::new()
    };
    let boot_note = s.bootstrap_ci.map_or_else(String::new, |boot| {
        let method_name = match boot.method {
            curvebook_doc::BootstrapCiMethod::Bca => "bias-corrected and accelerated (BCa)",
            curvebook_doc::BootstrapCiMethod::Percentile => "percentile",
        };
        let target_label = match s.quantile_estimator {
            curvebook_doc::QuantileEstimator::HyndmanFanType6 => "the sample median",
            curvebook_doc::QuantileEstimator::HarrellDavis => {
                if !res.is_computed_readable() || res.scalars.iter().any(|sc| sc.key == "BootstrapQ1Lower") {
                    "the Harrell-Davis median and quartiles"
                } else {
                    "the Harrell-Davis median"
                }
            }
        };
        let computed = !res.is_computed_readable() || res.scalars.iter().any(|sc| sc.key == "BootstrapMedianLower");
        if computed {
            format!(
                " Nonparametric {method_name} bootstrap confidence intervals for {target_label} were computed (B = {} resamples, seed = {}; Efron, 1987; Efron & Tibshirani, 1993).",
                boot.resamples, boot.seed
            )
        } else {
            format!(
                " Nonparametric {method_name} bootstrap confidence intervals for {target_label} were requested (B = {} resamples, seed = {}) but could not be computed for the observed data.",
                boot.resamples, boot.seed
            )
        }
    });
    let trimmed_note = if s.visible_metrics.trimmed_mean {
        let up_to_date = res.is_computed_readable();
        let trim_prop = if up_to_date {
            res.scalars.iter().find(|sc| sc.key == "TrimProportion").map_or(s.trim_proportion, |sc| sc.value)
        } else {
            s.trim_proportion
        };
        let trim_pct = format_exact_float(trim_prop * 100.0);
        let counts: Vec<String> = if up_to_date {
            res.scalars.iter().filter(|sc| sc.key == "TrimmedPerTail").map(|sc| format!("{} per tail", sc.value.round() as usize)).collect()
        } else {
            Vec::new()
        };
        let counts_clause = if counts.is_empty() { String::new() } else { format!(" ({} trimmed across groups)", counts.join(", ")) };
        format!(
            " Symmetric {trim_pct}% trimmed means{counts_clause}, Winsorized variances, and Tukey-McLaughlin (1963) standard errors of the trimmed mean were also computed."
        )
    } else {
        String::new()
    };
    let core_metrics_summary = if is_all_preset {
        "mean, SD, SEM, median, IQR, range, geometric mean, and confidence intervals"
    } else if is_new_default_preset {
        "mean, SD, SEM, %CV, median, IQR, range, and confidence interval of the mean"
    } else if s.visible_metrics.geometric_mean {
        "mean, SD, SEM, median, IQR, range, geometric mean, and confidence intervals"
    } else {
        "mean, SD, SEM, median, IQR, range, and confidence intervals"
    };
    let gm_clause = if res.is_computed_readable()
        && let Some(tab) = res.tabs.iter().find(|t| t.id == "desc-summary")
    {
        let notes: Vec<String> = [("Geometric mean", "zero or negative values"), ("Harmonic mean", "zero or non-positive values")]
            .into_iter()
            .filter_map(|(row_name, reason)| {
                let r_idx = tab.row_labels.iter().position(|l| l == row_name)?;
                let row = tab.rows.get(r_idx)?;
                let cols: Vec<&str> = row
                    .iter()
                    .enumerate()
                    .filter_map(|(c, cell)| {
                        matches!(cell, curvebook_doc::ResultCell::Text(t) if t.starts_with("Undefined:"))
                            .then(|| tab.column_headers.get(c).map(String::as_str))
                            .flatten()
                    })
                    .collect();
                (!cols.is_empty()).then(|| format!("{row_name} was undefined for {} ({reason}; arithmetic mean not substituted)", cols.join(", ")))
            })
            .collect();
        if notes.is_empty() { String::new() } else { format!(" {}.", notes.join("; ")) }
    } else {
        String::new()
    };
    plain_para(format!(
        "Descriptive statistics ({core_metrics_summary}) summarized {agg}.{xy_x_note}{quant_note}{pct_note}{robust_spread_note}{trimmed_note}{gm_clause}{norm}{qq_note}{hypo}{boot_note}{sig_note}{vis_note}"
    ))
}

fn describe_outlier_detection(s: &OutlierSpec) -> Vec<ReportBlock> {
    let text = match s {
        OutlierSpec::Grubbs { alpha, iterative } => {
            let mode = if *iterative { "iterative ESD / Grubbs" } else { "single-pass Grubbs" };
            format!("Outliers were screened using {mode} extreme studentized deviate testing at alpha = {}.", format_exact_float(*alpha))
        }
        OutlierSpec::Rout { fdr_q_percent } => {
            format!(
                "Outliers were identified via ROUT (robust scale RSDR with Benjamini-Hochberg false discovery control at Q = {}%).",
                format_exact_float(*fdr_q_percent)
            )
        }
    };
    vec![ReportBlock::Paragraph(vec![plain(text)])]
}

fn describe_transform(s: &TransformAnalysisSpec, source_ds: Option<&DataSheet>) -> Vec<ReportBlock> {
    let runs = match s {
        TransformAnalysisSpec::Math {
            x_transform,
            y_transform,
            error_propagation,
            pharmacology_preset,
            interchange_xy,
            zero_x_substitute,
            asymmetric_ci_policy,
        } => {
            let x_str = x_transform.map_or_else(|| String::from("none"), |p| format_math_preset(p, "X"));
            let y_str = y_transform.map_or_else(|| String::from("none"), |p| format_math_preset(p, "Y"));
            let err_str = match error_propagation {
                ErrorPropagationMode::ReplicateEndpoints => "replicate endpoint propagation",
                ErrorPropagationMode::FirstOrderDeltaMethod => "first-order Taylor delta method",
            };
            let mut extra = String::new();
            let lead = if let Some(preset) = pharmacology_preset {
                let lbl = match preset {
                    PharmacologyTransformPreset::LineweaverBurk => String::from("Lineweaver-Burk (1/X, 1/Y)"),
                    PharmacologyTransformPreset::EadieHofstee => String::from("Eadie-Hofstee (Y/X, Y)"),
                    PharmacologyTransformPreset::HanesWoolf => String::from("Hanes-Woolf (X, X/Y)"),
                    PharmacologyTransformPreset::Scatchard => String::from("Scatchard (Y, Y/X)"),
                    PharmacologyTransformPreset::Hill { y_max: Some(ym) } => {
                        format!("Hill (log10 X, log10(Y / (Y_max - Y)); Y_max = {})", format_exact_float(*ym))
                    }
                    PharmacologyTransformPreset::Hill { y_max: None } => String::from("Hill (log10 X, log10(Y / (Y_max - Y)))"),
                };
                if x_transform.is_some() || y_transform.is_some() {
                    format!(
                        "Mathematical table transformation using the {lbl} pharmacology linearizing preset followed by (X: {x_str}; Y: {y_str}) with {err_str} for summary error columns."
                    )
                } else {
                    format!(
                        "Mathematical table transformation using the {lbl} pharmacology linearizing preset with {err_str} for summary error columns."
                    )
                }
            } else {
                format!("Mathematical table transformation (X: {x_str}; Y: {y_str}) with {err_str} for summary error columns.")
            };
            if *interchange_xy {
                extra.push_str(" X and Y coordinates were interchanged.");
            }
            if let Some(sub) = zero_x_substitute {
                let target_phrase = if is_log_x_transform(*x_transform, *pharmacology_preset) {
                    "prior to logarithmic transformation"
                } else {
                    "prior to X transformation"
                };
                let _ = write!(extra, " Zero X values were substituted with {} {target_phrase}.", format_exact_float(*sub));
            }
            let has_pre_sum_ci = source_ds.is_none_or(|ds| ds.archetype.primary_subcolumn_mode().is_some_and(SubcolumnMode::is_pre_summarized));
            if has_pre_sum_ci {
                match asymmetric_ci_policy {
                    AsymmetricCiTransformPolicy::Default => {}
                    AsymmetricCiTransformPolicy::AsymmetricEndpoints => {
                        extra.push_str(" Nonlinear confidence intervals preserved exact transformed asymmetric endpoints.");
                    }
                    AsymmetricCiTransformPolicy::Omit => {
                        extra.push_str(" Transformed confidence intervals were omitted under nonlinear scaling.");
                    }
                }
            }
            vec![plain(format!("{lead}{extra}"))]
        }
        TransformAnalysisSpec::Normalize { zero_anchor, hundred_anchor, output_percent, per_data_set } => {
            let scale = if *output_percent { "0% to 100%" } else { "0.0 to 1.0" };
            let scope = if *per_data_set { "per dataset" } else { "globally across datasets" };
            let zero_desc = format_anchor(zero_anchor, source_ds);
            let hundred_desc = format_anchor(hundred_anchor, source_ds);
            let division = describe_normalize_division(zero_anchor, hundred_anchor, *output_percent, source_ds);
            vec![plain(format!("Data normalization onto [{scale}] {scope} anchored at 0={zero_desc} and 100={hundred_desc} ({division})."))]
        }
        TransformAnalysisSpec::RemoveBaseline { baseline_columns, operation, baseline_kind, retain_unselected_columns } => {
            let source_desc = describe_baseline_source(baseline_columns, baseline_kind.as_ref(), source_ds);
            let retain = if *retain_unselected_columns { " Unselected columns were retained unchanged." } else { "" };
            let body = match operation {
                BaselineOperation::Difference => format!("Baseline removal (difference) relative to {source_desc}."),
                BaselineOperation::Ratio => format!("Baseline removal (ratio: each value divided by {source_desc})."),
                BaselineOperation::PercentChange => {
                    format!("Baseline removal (percent change: 100 * (Y - baseline) / baseline relative to {source_desc}).")
                }
                BaselineOperation::FractionalChange => {
                    format!("Baseline removal (fractional change: (Y - baseline) / baseline relative to {source_desc}).")
                }
                BaselineOperation::Add => format!("Baseline removal (addition) relative to {source_desc}."),
                BaselineOperation::Multiply => format!("Baseline removal (multiplication) relative to {source_desc}."),
            };
            vec![plain(format!("{body}{retain}"))]
        }
        TransformAnalysisSpec::Transpose { swap_row_and_column_titles } => {
            vec![plain(format!("Matrix transposition (swap row/column titles = {swap_row_and_column_titles})."))]
        }
        TransformAnalysisSpec::PruneRows { every_k_rows, average_window } => {
            vec![plain(format!("Periodic row pruning every {every_k_rows} row(s) (average_window = {average_window})."))]
        }
        TransformAnalysisSpec::SelectAndTransform {
            filter_formula,
            target_archetype,
            derived_columns,
            complete_rows_only,
            subject_column,
            row_title_column,
            contingency_count_column,
            include_variable_name_prefixes,
            roles,
        } => {
            let flt = filter_formula.as_deref().unwrap_or("none");
            let mut extra = Vec::new();
            if let Some(bindings) = roles.as_ref().filter(|r| !r.is_empty()) {
                let src_cols = source_ds.map_or(0, |ds| ds.archetype.column_count());
                let role_parts: Vec<String> = bindings
                    .iter_refs()
                    .map(|(role_name, col_ref)| {
                        let label = match role_name {
                            "x" => "X",
                            "response" => "Response",
                            "group" => "Group",
                            "row_factor" => "Row factor",
                            "column_factor" => "Column factor",
                            "replicate" => "Replicate",
                            "subject" => "Subject",
                            other => other,
                        };
                        let target = match col_ref {
                            ExtractColumnRef::Name(name) => name.trim().to_owned(),
                            ExtractColumnRef::Index(idx) => {
                                if *idx >= src_cols {
                                    derived_columns.get(*idx - src_cols).map_or_else(|| column_title_at(source_ds, *idx), |d| d.title.clone())
                                } else {
                                    column_title_at(source_ds, *idx)
                                }
                            }
                        };
                        format!("{label}: {target}")
                    })
                    .collect();
                extra.push(format!("variable roles ({})", role_parts.join(", ")));
            }
            if *complete_rows_only {
                extra.push(String::from("complete-case row filtering"));
            }
            if let Some(col) = subject_column {
                extra.push(format!("subject/block column '{}'", column_title_at(source_ds, *col)));
            }
            if let Some(col) = row_title_column {
                extra.push(format!("row-title column '{}'", column_title_at(source_ds, *col)));
            }
            if let Some(col) = contingency_count_column {
                extra.push(format!("contingency count column '{}'", column_title_at(source_ds, *col)));
            }
            if *include_variable_name_prefixes {
                extra.push(String::from("variable-name column prefixes"));
            }
            let extra_clause = if extra.is_empty() { String::new() } else { format!(" with {}", extra.join(", ")) };
            if derived_columns.is_empty() {
                vec![plain(format!("Subset selection and archetype reshape into {}{extra_clause} (filter: {flt}).", target_archetype.label()))]
            } else {
                let names: Vec<&str> = derived_columns.iter().map(|d| d.title.as_str()).collect();
                vec![plain(format!(
                    "Subset selection, derived column transforms ({}), and archetype reshape into {}{extra_clause} (filter: {flt}).",
                    names.join(", "),
                    target_archetype.label()
                ))]
            }
        }
        TransformAnalysisSpec::Simulate { seed, row_count, replicates, x_min, x_max, equation_id, noise, simulation_mode, .. } => {
            match simulation_mode {
                Some(SimulationMode::Contingency2x2(spec)) => {
                    let design_lbl = match spec.design {
                        ContingencySimDesign::FixedGrandTotal => "multinomial fixed grand total",
                        ContingencySimDesign::FixedRowTotals => "independent binomial fixed row totals",
                        ContingencySimDesign::FixedColumnTotals => "independent binomial fixed column totals",
                        ContingencySimDesign::PoissonCounts => "independent Poisson cell counts",
                    };
                    vec![plain(format!("Monte Carlo 2x2 contingency table simulation using {design_lbl} sampling (RNG seed = {seed})."))]
                }
                Some(SimulationMode::Column(spec)) => {
                    let n_groups = spec.column_means.len().max(spec.hooked_means.len());
                    let re_note =
                        spec.random_effect_sd.map_or_else(String::new, |sd| format!(", subject random-effect SD = {}", format_exact_float(sd)));
                    let outlier_note = if spec.outlier_fraction > 0.0 {
                        format!(
                            ", outlier contamination = {}% (shift = {} SD)",
                            format_exact_float(spec.outlier_fraction * 100.0),
                            format_exact_float(spec.outlier_shift_sd)
                        )
                    } else {
                        String::new()
                    };
                    vec![plain(format!(
                        "Monte Carlo multi-group column simulation ({n_groups} group(s) x {row_count} rows, within-group SD = {}{re_note}{outlier_note}, RNG seed = {seed}).",
                        format_exact_float(spec.within_sd)
                    ))]
                }
                None | Some(SimulationMode::XyCurve) => {
                    let noise_str = match noise {
                        SimulationNoise::None => String::from("noise-free"),
                        SimulationNoise::Gaussian { sd } => format!("Gaussian noise (SD = {})", format_exact_float(*sd)),
                        SimulationNoise::RelativePercent { cv_percent } => format!("relative noise (%CV = {})", format_exact_float(*cv_percent)),
                        SimulationNoise::Poisson => String::from("Poisson count noise"),
                    };
                    vec![
                        plain("Monte Carlo curve simulation for "),
                        code(equation_id),
                        plain(format!(
                            " ({row_count} rows x {replicates} replicates, X in [{}, {}], {noise_str}, RNG seed = {seed}).",
                            format_exact_float(*x_min),
                            format_exact_float(*x_max)
                        )),
                    ]
                }
            }
        }
        TransformAnalysisSpec::RandomSample { seed, sample_size, stratify_column, proportional_allocation } => {
            let strat_desc = match stratify_column {
                Some(col_idx) => {
                    let alloc = if *proportional_allocation { "proportional" } else { "equal-quota" };
                    format!(" stratified by column {} using {alloc} allocation", col_idx + 1)
                }
                None => String::from(" without stratification"),
            };
            vec![plain(format!(
                "Seeded deterministic Fisher-Yates random sampling without replacement selected n = {sample_size} rows{strat_desc} (RNG seed = {seed})."
            ))]
        }
    };
    vec![ReportBlock::Paragraph(runs)]
}

fn is_log_x_transform(x_transform: Option<MathTransformPreset>, pharmacology_preset: Option<PharmacologyTransformPreset>) -> bool {
    matches!(
        x_transform,
        Some(
            MathTransformPreset::Ln
                | MathTransformPreset::Log10
                | MathTransformPreset::Log2
                | MathTransformPreset::ConcentrationToLogM { .. }
                | MathTransformPreset::ConcentrationToNegativeLogM { .. }
        )
    ) || matches!(pharmacology_preset, Some(PharmacologyTransformPreset::Hill { .. }))
}

fn format_math_preset(preset: MathTransformPreset, axis_symbol: &str) -> String {
    match preset {
        MathTransformPreset::Ln => format!("ln({axis_symbol})"),
        MathTransformPreset::Log10 => format!("log10({axis_symbol})"),
        MathTransformPreset::Log2 => format!("log2({axis_symbol})"),
        MathTransformPreset::Exp10 => format!("10^{axis_symbol}"),
        MathTransformPreset::Exp => format!("exp({axis_symbol})"),
        MathTransformPreset::Reciprocal => format!("1 / {axis_symbol}"),
        MathTransformPreset::Sqrt => format!("sqrt({axis_symbol})"),
        MathTransformPreset::Square => format!("{axis_symbol}^2"),
        MathTransformPreset::Logit => format!("logit({axis_symbol})"),
        MathTransformPreset::Probit => format!("probit({axis_symbol})"),
        MathTransformPreset::ArcsinSqrt => format!("arcsin(sqrt({axis_symbol}))"),
        MathTransformPreset::LinearScale { slope, intercept } => {
            format!("{} * {axis_symbol} + {}", format_exact_float(slope), format_exact_float(intercept))
        }
        MathTransformPreset::ConcentrationToLogM { molar_unit_factor } => {
            format!("log10({axis_symbol} * {})", format_exact_float(molar_unit_factor))
        }
        MathTransformPreset::ConcentrationToNegativeLogM { molar_unit_factor } => {
            format!("-log10({axis_symbol} * {})", format_exact_float(molar_unit_factor))
        }
    }
}

pub(super) fn format_anchor(anchor: &NormalizeAnchor, source_ds: Option<&DataSheet>) -> String {
    match anchor {
        NormalizeAnchor::ColumnMin => String::from("column minimum"),
        NormalizeAnchor::ColumnMax => String::from("column maximum"),
        NormalizeAnchor::ColumnSum => String::from("column sum"),
        NormalizeAnchor::FirstRow => String::from("first row"),
        NormalizeAnchor::LastRow => String::from("last row"),
        NormalizeAnchor::FixedValue(v) => format_exact_float(*v),
        NormalizeAnchor::ControlColumnMean { column } => {
            if source_ds.is_some() {
                format!("mean of control column '{}' (column {})", column_title_at(source_ds, *column), column + 1)
            } else {
                format!("mean of control column {}", column + 1)
            }
        }
        NormalizeAnchor::Hooked(h) => format!("hooked scalar ({})", format_hook_source_with_doc(None, h)),
    }
}

pub(super) fn describe_normalize_division(
    zero_anchor: &NormalizeAnchor,
    hundred_anchor: &NormalizeAnchor,
    output_percent: bool,
    source_ds: Option<&DataSheet>,
) -> String {
    let zero_desc = format_anchor(zero_anchor, source_ds);
    let hundred_desc = format_anchor(hundred_anchor, source_ds);
    let scale_suffix = if output_percent { " and multiplied by 100%" } else { "" };
    if matches!(zero_anchor, NormalizeAnchor::FixedValue(v) if *v == 0.0) {
        format!("each value was divided by {hundred_desc}{scale_suffix}")
    } else {
        format!("each value was computed as (Y - {zero_desc}) / ({hundred_desc} - {zero_desc}){scale_suffix}")
    }
}

pub(super) fn describe_baseline_source(baseline_columns: &[usize], baseline_kind: Option<&BaselineKind>, source_ds: Option<&DataSheet>) -> String {
    let fmt_cols = |cols: &[usize]| -> String {
        if cols.is_empty() {
            String::from("none")
        } else {
            cols.iter().map(|&c| format!("'{}'", column_title_at(source_ds, c))).collect::<Vec<_>>().join(", ")
        }
    };
    match baseline_kind {
        None => format!("baseline column(s) {}", fmt_cols(baseline_columns)),
        Some(BaselineKind::ColumnsRowWise(cols)) => format!("row-wise mean of baseline column(s) {}", fmt_cols(cols)),
        Some(BaselineKind::ColumnsMean(cols)) => format!("grand mean of baseline column(s) {}", fmt_cols(cols)),
        Some(BaselineKind::Constant(v)) => format!("constant scalar baseline {}", format_exact_float(*v)),
        Some(BaselineKind::RowRangeMean { start_row, end_row }) => {
            format!("per-column mean across rows {}..={}", start_row + 1, end_row + 1)
        }
        Some(BaselineKind::FirstAndLastLinear { first_k, last_k }) => {
            format!("linear baseline interpolated across first {first_k} and last {last_k} rows")
        }
        Some(BaselineKind::PairedEveryOtherColumn) => String::from("paired every-other-column baselines"),
        Some(BaselineKind::OlsLinearWithX { first_k, last_k }) => {
            format!("OLS linear baseline against X fitted on first {first_k} and last {last_k} rows")
        }
    }
}

fn power_summary_tab_number(res: &ResultSheet, row_label: &str) -> Option<f64> {
    let tab = res.tabs.iter().find(|t| t.id == "power-summary")?;
    let idx = tab.row_labels.iter().position(|lbl| lbl == row_label)?;
    tab.rows.get(idx)?.first()?.as_f64().filter(|v| v.is_finite())
}

fn apply_power_effect_override(base: &PowerAnalysisSpec, eff: &mut PowerAnalysisSpec, eff_sz: f64) {
    let matches_rich_baseline = match &base.effect {
        PowerEffectSpec::Standardized(_) | PowerEffectSpec::Unspecified => false,
        _ => curvebook_stats::power::solve_power(&curvebook_stats::power::power_request_from_doc_spec(base))
            .ok()
            .is_some_and(|r| (eff_sz - r.effect_size).abs() <= 1e-12 * r.effect_size.abs().max(1.0)),
    };
    if !matches_rich_baseline {
        eff.effect = PowerEffectSpec::Standardized(eff_sz);
    }
}

pub(super) fn resolve_effective_power_spec(doc: &ProjectDocument, res: &ResultSheet, base: &PowerAnalysisSpec) -> PowerAnalysisSpec {
    let mut eff = base.clone();
    if !res.scalars.is_empty() || !res.tabs.is_empty() {
        let res_val = |scalar_key: &str, row_lbl: &str| {
            res.lookup_scalar(scalar_key, None).or_else(|| power_summary_tab_number(res, row_lbl)).filter(|v| v.is_finite())
        };
        if let Some(alpha) = res_val("Alpha", "Significance level (alpha)").filter(|v| *v > 0.0 && *v < 1.0) {
            eff.alpha = alpha;
        }
        if base.solve_target != PowerSolveTarget::Power
            && let Some(tp) = res_val("TargetPower", "Target power (1 - beta)").filter(|v| *v > 0.0 && *v < 1.0)
        {
            eff.target_power = Some(tp);
        }
        if base.solve_target != PowerSolveTarget::DetectableEffect
            && let Some(eff_sz) = res_val("EffectSize", "Standardized effect size")
        {
            apply_power_effect_override(base, &mut eff, eff_sz);
        }
        if base.solve_target != PowerSolveTarget::SampleSize {
            if let Some(n1) = res_val("NPerGroup", "Sample size (n1 / per group)").filter(|v| *v > 0.0) {
                eff.sample_size = Some(n1);
            }
            if let Some(n2) = res_val("NGroup2", "Sample size (group 2)").filter(|v| *v > 0.0) {
                eff.sample_size_group2 = Some(n2);
            }
        }
        return eff;
    }

    if let Some(info_id) = &base.info_sheet_id
        && let Some(info) = doc.info_sheet(info_id)
    {
        let info_f64 = |names: &[&str]| names.iter().find_map(|name| info.get_constant(name).and_then(|c| c.value.as_finite_f64()));
        if let Some(alpha) = info_f64(&["Alpha", "alpha"]).filter(|v| *v > 0.0 && *v < 1.0) {
            eff.alpha = alpha;
        }
        if base.solve_target != PowerSolveTarget::Power
            && let Some(pw) = info_f64(&["Target Power", "target_power", "Target power"]).filter(|v| *v > 0.0 && *v < 1.0)
        {
            eff.target_power = Some(pw);
        }
        if base.solve_target != PowerSolveTarget::DetectableEffect
            && let Some(eff_sz) = info_f64(&["Effect Size", "effect_size", "Effect size"])
        {
            apply_power_effect_override(base, &mut eff, eff_sz);
        }
        if base.solve_target != PowerSolveTarget::SampleSize {
            if let Some(n1) = info_f64(&["N per group", "sample_size", "n1"]).filter(|v| *v > 0.0)
                && base.sample_size.is_none_or(|prev| (n1 - prev).abs() > 1e-12 * prev.abs().max(1.0))
            {
                eff.sample_size = Some(n1);
            }
            if let Some(n2) = info_f64(&["N group 2", "sample_size_group2", "n2"]).filter(|v| *v > 0.0)
                && base.sample_size_group2.is_none_or(|prev| (n2 - prev).abs() > 1e-12 * prev.abs().max(1.0))
            {
                eff.sample_size_group2 = Some(n2);
            }
        }
    }
    eff
}

/// Describe a first-class [`PowerAnalysisSpec`] in neutral ICMJE/ARRIVE methods prose (`R2-S07-10`).
#[must_use]
pub fn describe_power_analysis_spec(spec: &PowerAnalysisSpec) -> String {
    let mut base = describe_power_analysis_spec_base(spec);
    if let Some(da_prose) = describe_power_design_analysis(spec, None) {
        base.push(' ');
        base.push_str(&da_prose);
    }
    base
}

fn describe_power_analysis_spec_base(spec: &PowerAnalysisSpec) -> String {
    let target_desc = match spec.solve_target {
        PowerSolveTarget::SampleSize => "required sample size",
        PowerSolveTarget::Power => "planned statistical power (1 - beta)",
        PowerSolveTarget::DetectableEffect => "minimum detectable effect size",
    };
    let tail_desc = match spec.tail_mode {
        PowerTailMode::TwoSided => "two-sided",
        PowerTailMode::OneSided(PowerOneSidedDirection::Greater) => "one-sided (greater alternative)",
        PowerTailMode::OneSided(PowerOneSidedDirection::Less) => "one-sided (less alternative)",
    };
    let family_detail = match spec.family {
        PowerTestFamily::TwoProportions => {
            let uses_cohens_h = spec.two_proportions_mode == TwoProportionsMethod::CohensH || matches!(spec.effect, PowerEffectSpec::Standardized(_));
            if uses_cohens_h {
                format!("{} (uncorrected arcsine Cohen's h transformation)", spec.family.label())
            } else {
                let mode = match spec.two_proportions_mode {
                    TwoProportionsMethod::PooledNullUnpooledAlt => "pooled null / unpooled alternative variance",
                    TwoProportionsMethod::Unpooled => "unpooled variance",
                    TwoProportionsMethod::CohensH => "arcsine Cohen's h transformation",
                };
                let cc = if spec.continuity_correction { " with continuity correction" } else { "" };
                format!("{} ({mode}{cc})", spec.family.label())
            }
        }
        PowerTestFamily::Correlation => {
            let corr_mode = match spec.correlation_method {
                CorrelationPowerMethod::FisherZ => "Fisher z approximation",
                CorrelationPowerMethod::FisherZWithTCrit => "Fisher z with t critical value",
                CorrelationPowerMethod::ExactTTransform => "exact t transformation",
                CorrelationPowerMethod::ConditionalSlopeT => "conditional slope t formulation",
            };
            format!("{} ({corr_mode})", spec.family.label())
        }
        PowerTestFamily::OneWayAnova => {
            let eff_k = spec.num_groups.or(match &spec.effect {
                PowerEffectSpec::GroupMeansAndSd { means, .. } if means.len() >= 2 => Some(means.len()),
                _ => None,
            });
            let k_str = eff_k.map_or_else(|| String::from("unspecified"), |k| k.to_string());
            format!("{} (k = {k_str} groups)", spec.family.label())
        }
        PowerTestFamily::ChiSquare => {
            format!("{} (df = {})", spec.family.label(), format_exact_float(spec.chi_square_df))
        }
        PowerTestFamily::LogRankSurvival => {
            let surv_lbl = match spec.survival_method {
                curvebook_doc::SurvivalPowerMethod::Schoenfeld => "Schoenfeld log-rank formula",
                curvebook_doc::SurvivalPowerMethod::Freedman => "Freedman log-rank formula",
            };
            format!("{} ({surv_lbl})", spec.family.label())
        }
        PowerTestFamily::TwoSampleUnpairedT
        | PowerTestFamily::TwoSamplePairedT
        | PowerTestFamily::OneSampleT
        | PowerTestFamily::SimpleLinearRegression => String::from(spec.family.label()),
    };
    // A detectable-effect plan solves for the difference, so zero there means that none was entered.
    let assumed = |name: &str, value: f64| {
        if spec.solve_target == curvebook_doc::PowerSolveTarget::DetectableEffect && value == 0.0 {
            String::new()
        } else {
            format!("{name} = {}, ", format_exact_float(value))
        }
    };
    let effect_desc = match &spec.effect {
        PowerEffectSpec::Unspecified => String::from("effect size solved or left unspecified"),
        PowerEffectSpec::Standardized(d) => format!("standardized {} = {}", spec.family.default_effect_label(), format_exact_float(*d)),
        PowerEffectSpec::MeanDiffAndSd { mean_diff, sd, sd_group2, within_pair_correlation } => {
            let mut extra = format!("{}SD = {}", assumed("mean difference", *mean_diff), format_exact_float(*sd));
            if let Some(sd2) = sd_group2 {
                let _ = write!(extra, ", group 2 SD = {}", format_exact_float(*sd2));
            }
            if let Some(rho) = within_pair_correlation {
                let _ = write!(extra, ", within-pair correlation r = {}", format_exact_float(*rho));
            }
            extra
        }
        PowerEffectSpec::PairedDiff { mean_diff, sd_diff } => {
            format!("{}SD of differences = {}", assumed("paired mean difference", *mean_diff), format_exact_float(*sd_diff))
        }
        PowerEffectSpec::GroupMeansAndSd { means, within_sd } => {
            format!("{} group means with within-group SD = {}", means.len(), format_exact_float(*within_sd))
        }
        PowerEffectSpec::TwoProportions { p1, p2 } => {
            format!("proportions p1 = {} vs p2 = {}", format_exact_float(*p1), format_exact_float(*p2))
        }
        PowerEffectSpec::BaselineProportion { p1 } => {
            format!("baseline proportion p1 = {}", format_exact_float(*p1))
        }
        PowerEffectSpec::RSquared(r2) => format!("R^2 = {}", format_exact_float(*r2)),
        PowerEffectSpec::RegressionSlope { beta1, sigma_x, sigma_eps } => format!(
            "{}sigma_X = {}, residual sigma_eps = {}",
            assumed("slope beta1", *beta1),
            format_exact_float(*sigma_x),
            format_exact_float(*sigma_eps)
        ),
        PowerEffectSpec::HazardRatio { hazard_ratio, event_prob_group1, event_prob_group2 } => {
            let mut extra = format!("hazard ratio HR = {}", format_exact_float(*hazard_ratio));
            if let Some(p1) = event_prob_group1 {
                let _ = write!(extra, ", event prob group 1 = {}", format_exact_float(*p1));
            }
            if let Some(p2) = event_prob_group2 {
                let _ = write!(extra, ", event prob group 2 = {}", format_exact_float(*p2));
            }
            extra
        }
    };
    let mut parts = vec![format!(
        "A priori power and sample-size planning solved for {target_desc} under {family_detail} using {tail_desc} significance level alpha = {}",
        format_exact_float(spec.alpha)
    )];
    if let Some(pw) = spec.target_power {
        parts.push(format!("target power = {}", format_exact_float(pw)));
    }
    if let Some(n1) = spec.sample_size {
        if let Some(n2) = spec.sample_size_group2 {
            parts.push(format!("sample sizes n1 = {}, n2 = {}", format_exact_float(n1), format_exact_float(n2)));
        } else {
            parts.push(format!("sample size n = {} (allocation ratio k = {})", format_exact_float(n1), format_exact_float(spec.allocation_ratio)));
        }
    } else if matches!(spec.family, PowerTestFamily::TwoSampleUnpairedT | PowerTestFamily::TwoProportions | PowerTestFamily::LogRankSurvival)
        && (spec.allocation_ratio - 1.0).abs() > 1e-12
    {
        parts.push(format!("allocation ratio k = {}", format_exact_float(spec.allocation_ratio)));
    }
    if let Some(ev) = spec.target_events {
        parts.push(format!("target events D = {}", format_exact_float(ev)));
    }
    if let (Some(p1), Some(p2)) = (spec.event_prob_group1, spec.event_prob_group2) {
        parts.push(format!("cumulative event probabilities p1 = {}, p2 = {}", format_exact_float(p1), format_exact_float(p2)));
    }
    parts.push(effect_desc);
    format!("{}.", parts.join("; "))
}

fn format_design_prob(p: f64) -> String {
    if p == 0.0 {
        String::from("0")
    } else if p < 1e-4 {
        format!("{p:.2e}")
    } else {
        format!("{p:.4}")
    }
}

fn describe_power_design_analysis(spec: &PowerAnalysisSpec, res: Option<&ResultSheet>) -> Option<String> {
    if spec.assumed_true_effect.is_none() && spec.assumed_true_effect_range.is_none() {
        return None;
    }
    if !curvebook_stats::power::design_analysis_supports_family(spec.family) {
        return Some(format!(
            "Design analysis for Type S (sign) error and exaggeration ratio (Gelman & Carlin, 2014) is not applicable for {}.",
            spec.family.label()
        ));
    }

    let source_clause =
        spec.assumed_effect_source.as_deref().map(str::trim).filter(|s| !s.is_empty()).map_or_else(String::new, |s| format!(" (source: {s})"));
    let two_sided_clause = if matches!(spec.tail_mode, PowerTailMode::OneSided(_)) { " using a two-sided rejection threshold" } else { "" };

    let mut sentences = Vec::new();
    let solved = curvebook_stats::power::solve_power(&curvebook_stats::power::power_request_from_doc_spec(spec)).ok();
    let computed_summary = solved.as_ref().and_then(|r| match &r.design_analysis {
        Some(curvebook_stats::power::DesignAnalysisOutcome::Computed(s)) => Some(s),
        _ => None,
    });

    if let Some(d) = spec.assumed_true_effect {
        let d_str = format_exact_float(d);
        let type_s = res
            .filter(|r| r.is_computed_readable())
            .and_then(|r| r.lookup_scalar("TypeSErrorRate", None))
            .or_else(|| computed_summary.and_then(|s| s.single).and_then(|pt| pt.type_s));
        let exag = res
            .filter(|r| r.is_computed_readable())
            .and_then(|r| r.lookup_scalar("ExaggerationRatio", None))
            .or_else(|| computed_summary.and_then(|s| s.single).and_then(|pt| pt.exaggeration));

        if d == 0.0 {
            sentences.push(format!(
                "Design analysis (Gelman & Carlin, 2014) evaluated an assumed true effect from outside this study of 0{source_clause}{two_sided_clause}; because the assumed true effect is zero (no true direction), both the Type S error rate and exaggeration ratio are undefined."
            ));
        } else if let (Some(ts), Some(ex)) = (type_s, exag) {
            sentences.push(format!(
                "Design analysis (Gelman & Carlin, 2014) evaluated an assumed true effect from outside this study of {d_str}{source_clause}{two_sided_clause}: if the true difference is {d_str}, a significant result would have the wrong sign with probability {} and would overstate the difference by about {:.2}-fold on average.",
                format_design_prob(ts),
                ex
            ));
        } else {
            sentences.push(format!(
                "Design analysis (Gelman & Carlin, 2014) evaluated an assumed true effect from outside this study of {d_str}{source_clause}{two_sided_clause}."
            ));
        }
    }

    if let Some([lo, hi]) = spec.assumed_true_effect_range {
        sentences.push(format!(
            "Plausible external assumed true effects from {} to {}{source_clause} were swept across the planned design{two_sided_clause} (Gelman & Carlin, 2014).",
            format_exact_float(lo),
            format_exact_float(hi)
        ));
    }

    if sentences.is_empty() { None } else { Some(sentences.join(" ")) }
}

#[cfg(test)]
mod power_alloc_tests {
    use super::*;

    #[test]
    fn two_group_sample_size_plan_states_unequal_allocation_ratio() {
        let spec = PowerAnalysisSpec {
            family: PowerTestFamily::TwoSampleUnpairedT,
            solve_target: curvebook_doc::PowerSolveTarget::SampleSize,
            allocation_ratio: 2.0,
            sample_size: None,
            sample_size_group2: None,
            target_power: Some(0.8),
            effect: PowerEffectSpec::Standardized(0.5),
            ..PowerAnalysisSpec::default()
        };
        let text = describe_power_analysis_spec_base(&spec);
        assert!(text.contains("allocation ratio k = 2"), "expected unequal allocation ratio in: {text}");
    }
}
