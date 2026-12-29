use curvebook_doc::{
    CellValue, ChecklistStatus, CiBound, DataSheet, MultiplicityMethod, MultiplicitySpec, OneWayMethod, PValueFormat, ResultCell, ResultSheet,
    ResultTab, ResultTabKind, SummaryPointError, TableArchetype,
};
use curvebook_math::sum::SummaryMoments;
use curvebook_math::{ConfidenceLevel, SafeClamp};

use super::multiplicity::push_pairwise_outputs;
use crate::effect_sizes::{pow2_scale_exp, scale_pow2};
use crate::one_way::ordinary_one_way_anova;
use crate::results::{OneWayAnovaResult, VarianceHomogeneityResult};
use curvebook_stats_core::common::{
    TabBuilder, checklist_item, ci_cell, extract_numeric_columns, num_cell, opt_ci_cell, p_cell_at_alpha, push_scalar, text_cell,
    try_resolve_selected_indices, validate_finite_slice,
};
use curvebook_stats_core::error::StatsError;
use curvebook_stats_core::multiplicity::{GroupComparisonInput, compare_groups_pairwise_with_confidence, linear_trend_test};
use curvebook_stats_core::primitives::summary::validate_and_ln_transform;

pub(crate) fn spec_selected_from_sheet(sheet: &ResultSheet) -> Vec<usize> {
    sheet.analysis.selected_data_sets.clone()
}

pub(crate) type ExtractedOneWayInputs = (Vec<GroupComparisonInput>, Option<OneWayAnovaResult>, Vec<Vec<f64>>, Vec<(String, usize)>, usize);

pub(crate) fn extract_one_way_inputs(
    sheet: &DataSheet,
    selected: &[usize],
    method: OneWayMethod,
    confidence: ConfidenceLevel,
) -> Result<ExtractedOneWayInputs, StatsError> {
    match &sheet.archetype {
        TableArchetype::Column(col_tab) => {
            let _ = try_resolve_selected_indices(selected, col_tab.data_sets.len())?;
        }
        TableArchetype::MultipleVariables(mv) => {
            let _ = try_resolve_selected_indices(selected, mv.variables.len())?;
        }
        other => return Err(StatsError::IncompatibleTable { analysis: "one-way ANOVA", actual: other.kind() }),
    }
    if let TableArchetype::Column(col_tab) = &sheet.archetype
        && col_tab.subcolumn_mode.supports_parametric_moments()
    {
        if matches!(
            method,
            OneWayMethod::LognormalOrdinary | OneWayMethod::LognormalWelch | OneWayMethod::LognormalWelchBf | OneWayMethod::TrimmedMeansAnova
        ) {
            return Err(StatsError::RequiresRawReplicates);
        }
        let indices = try_resolve_selected_indices(selected, col_tab.data_sets.len())?;
        let mut inputs = Vec::with_capacity(indices.len());
        let mut excluded_total = 0_usize;
        for idx in indices {
            let ds = &col_tab.data_sets[idx];
            excluded_total += ds.cells.iter().flatten().filter(|c| c.excluded).count();
            let mut points = Vec::new();
            for (r, subs) in ds.cells.iter().enumerate() {
                if let (Some(c0), Some(c1), Some(c2)) = (subs.first(), subs.get(1), subs.get(2))
                    && !c0.excluded
                    && !c1.excluded
                    && !c2.excluded
                    && c0.active_number().is_some()
                    && let CellValue::Number(raw_n) = c2.value
                    && !raw_n.is_finite()
                {
                    return Err(StatsError::InvalidParameter { name: "group_n", value: raw_n });
                }
                match col_tab.summarized_point(r, idx) {
                    Ok(Some(pt)) => points.push(pt),
                    Ok(None) => {}
                    Err(SummaryPointError::SampleSizeBelowOne { n }) => {
                        return Err(StatsError::InvalidParameter { name: "group_n", value: n });
                    }
                    Err(err) => return Err(StatsError::SummaryPoint(err)),
                }
            }
            if points.is_empty() {
                return Err(StatsError::InsufficientSampleSize { context: "pre-summarized group", required: 2, actual: 0 });
            }
            let pooled = curvebook_stats_core::primitives::summary::summarize_pre_summarized_points(&ds.title, &points, ConfidenceLevel::DEFAULT_95)?;
            inputs.push(GroupComparisonInput {
                index: idx,
                label: ds.title.clone(),
                n: pooled.total_n,
                mean: pooled.mean,
                sd: pooled.sd.unwrap_or(0.0),
            });
        }
        return Ok((inputs, None, Vec::new(), Vec::new(), excluded_total));
    }

    let mut cols = extract_numeric_columns(sheet, selected)?;
    if selected.is_empty() {
        // Analysing every data set skips those without a single active numeric value (for example
        // a blank trailing column); an explicitly selected empty data set still fails below.
        cols.retain(|c| !c.values.is_empty());
    }
    let excluded_total: usize = cols.iter().map(|c| c.excluded_count).sum();
    let ignored_non_numeric: Vec<(String, usize)> =
        cols.iter().filter(|c| c.non_numeric_count > 0).map(|c| (c.label.clone(), c.non_numeric_count)).collect();
    let is_lognormal = matches!(method, OneWayMethod::LognormalOrdinary | OneWayMethod::LognormalWelch | OneWayMethod::LognormalWelchBf);
    let mut raw_slices: Vec<Vec<f64>> = if is_lognormal {
        let mut out_logs = Vec::with_capacity(cols.len());
        for c in &cols {
            out_logs.push(validate_and_ln_transform(&c.values, "lognormal_x")?);
        }
        out_logs
    } else {
        cols.iter().map(|c| c.values.clone()).collect()
    };
    if !matches!(method, OneWayMethod::KruskalWallis) {
        crate::effect_sizes::settle_constant_rows(&mut raw_slices);
    }
    let paired: Vec<(&str, &[f64])> = cols.iter().zip(raw_slices.iter()).map(|(c, v)| (c.label.as_str(), v.as_slice())).collect();
    if matches!(method, OneWayMethod::KruskalWallis | OneWayMethod::TrimmedMeansAnova) {
        if cols.len() < 2 {
            return Err(StatsError::InsufficientSampleSize { context: "ANOVA groups", required: 2, actual: cols.len() });
        }
        let mut inputs = Vec::with_capacity(cols.len());
        for col in &cols {
            validate_finite_slice(&col.values)?;
            let m = SummaryMoments::from_slice(&col.values)?;
            inputs.push(GroupComparisonInput {
                index: col.index,
                label: col.label.clone(),
                n: col.values.len() as f64,
                mean: m.mean,
                sd: m.sample_sd().unwrap_or(0.0),
            });
        }
        return Ok((inputs, None, raw_slices, ignored_non_numeric, excluded_total));
    }
    let res = ordinary_one_way_anova(&paired, confidence)?;
    let inputs = cols
        .iter()
        .enumerate()
        .map(|(i, c)| GroupComparisonInput {
            index: c.index,
            label: c.label.clone(),
            n: res.group_n[i] as f64,
            mean: res.group_means[i],
            sd: res.group_sds[i],
        })
        .collect();
    Ok((inputs, Some(res), raw_slices, ignored_non_numeric, excluded_total))
}

pub(crate) fn build_lognormal_group_summary_tab(id: &str, title: &str, log_inputs: &[GroupComparisonInput]) -> ResultTab {
    let mut tab =
        TabBuilder::new(id, title, ResultTabKind::DescriptiveSummary).headers(["N", "Geometric Mean", "Geometric SD Factor", "Mean (ln)", "SD (ln)"]);
    for g in log_inputs {
        tab.push_row(g.label.clone(), [num_cell(g.n), num_cell(g.mean.exp()), num_cell(g.sd.exp()), num_cell(g.mean), num_cell(g.sd)]);
    }
    tab.build()
}

pub(crate) fn augment_pairwise_tabs_with_lognormal_ratios(out: &mut ResultSheet, confidence: ConfidenceLevel) {
    let pct = confidence.percent();
    for tab in &mut out.tabs {
        if tab.kind != ResultTabKind::MultipleComparisons || tab.column_headers.first().map(String::as_str) != Some("Mean Diff.") {
            continue;
        }
        tab.column_headers[0] = String::from("Log Mean Diff.");
        let ci_col = tab.column_headers.iter().position(|h| h.contains("CI of Diff."));
        let cov_prefix = ci_col.and_then(|idx| tab.column_headers.get(idx)).map_or("", |h| {
            if h.contains("Simultaneous") {
                "Simultaneous "
            } else if h.contains("Marginal") {
                "Marginal "
            } else {
                ""
            }
        });
        if let Some(ci_idx) = ci_col {
            tab.column_headers[ci_idx] = format!("{pct}% {cov_prefix}CI of Log Diff.");
        }
        tab.column_headers.push(String::from("Geometric Mean Ratio (A / B)"));
        tab.column_headers.push(format!("{pct}% {cov_prefix}CI of Ratio"));
        for row in &mut tab.rows {
            let ratio_cell = match row.first() {
                Some(ResultCell::Number { value: diff, .. }) if diff.is_finite() => {
                    let r = diff.exp();
                    if r.is_finite() { num_cell(r) } else { ResultCell::Empty }
                }
                _ => ResultCell::Empty,
            };
            let ratio_ci_cell = match ci_col.and_then(|idx| row.get(idx)) {
                Some(ResultCell::ConfidenceInterval { lower: CiBound::Finite(lower), upper: CiBound::Finite(upper) }) => {
                    let lo = lower.exp();
                    let hi = upper.exp();
                    if lo.is_finite() && hi.is_finite() { ci_cell(lo, hi) } else { ResultCell::Empty }
                }
                _ => ResultCell::Empty,
            };
            row.push(ratio_cell);
            row.push(ratio_ci_cell);
        }
        tab.footnotes.push(String::from(
            "Back-transformed geometric mean ratios (GM_A / GM_B = exp(log mean diff.)) and asymmetric confidence intervals exp(CI_log) are computed from natural-log-scale contrasts.",
        ));
    }
}

pub(crate) fn build_variance_homogeneity_tab(vt: &VarianceHomogeneityResult, is_summary: bool, p_fmt: PValueFormat, alpha: f64) -> ResultTab {
    let mut tab = TabBuilder::new("variance-homogeneity", "Test for Homogeneity of Variances", ResultTabKind::Diagnostics).headers([
        "Statistic",
        "DFn / df",
        "DFd",
        "P value",
        "Status",
    ]);
    if vt.available {
        let status = |p: f64| text_cell(if p >= alpha { "Equal variances not rejected" } else { "Variances differ" });
        if vt.brown_forsythe_p.is_finite() {
            tab.push_row(
                "Brown-Forsythe",
                [
                    num_cell(vt.brown_forsythe_f),
                    num_cell(vt.brown_forsythe_df1),
                    num_cell(vt.brown_forsythe_df2),
                    p_cell_at_alpha(vt.brown_forsythe_p, p_fmt, alpha),
                    status(vt.brown_forsythe_p),
                ],
            );
        } else {
            tab.push_row(
                "Brown-Forsythe",
                [
                    ResultCell::Empty,
                    num_cell(vt.brown_forsythe_df1),
                    num_cell(vt.brown_forsythe_df2),
                    ResultCell::Empty,
                    text_cell("Not computable (zero within-group deviation variance)"),
                ],
            );
        }
        tab.push_row(
            "Bartlett",
            [
                num_cell(vt.bartlett_chi2),
                num_cell(vt.bartlett_df),
                ResultCell::Empty,
                p_cell_at_alpha(vt.bartlett_p, p_fmt, alpha),
                status(vt.bartlett_p),
            ],
        );
    } else {
        let unavail_status = if is_summary { "Not computable from summary statistics" } else { "Not computable (group n < 2)" };
        tab.push_row(
            "Brown-Forsythe",
            [ResultCell::Empty, num_cell(vt.brown_forsythe_df1), num_cell(vt.brown_forsythe_df2), ResultCell::Empty, text_cell(unavail_status)],
        );
        tab.push_row("Bartlett", [ResultCell::Empty, num_cell(vt.bartlett_df), ResultCell::Empty, ResultCell::Empty, text_cell(unavail_status)]);
    }
    if !vt.available {
        tab.push_footnote(if is_summary {
            "Brown-Forsythe and Bartlett variance homogeneity tests cannot be computed from pre-summarized Mean/SD/N data; raw replicate observations are required."
        } else {
            "Brown-Forsythe and Bartlett variance homogeneity tests are not computable when any group has fewer than 2 observations."
        });
    }
    tab.build()
}

pub(crate) fn build_one_way_tab(res: &OneWayAnovaResult, include_effect: bool, confidence: ConfidenceLevel, p_fmt: PValueFormat) -> ResultTab {
    let mut headers = vec![String::from("SS"), String::from("df"), String::from("MS"), String::from("F"), String::from("P value")];
    let pct = confidence.percent();
    if include_effect {
        headers.push(String::from("Eta squared (eta^2)"));
        headers.push(format!("{pct}% CI (eta^2)"));
        headers.push(String::from("Omega squared (omega^2)"));
        headers.push(format!("{pct}% CI (omega^2)"));
        headers.push(String::from("Cohen's f"));
        headers.push(format!("{pct}% CI (Cohen's f)"));
    }
    let mut row_treat = vec![
        num_cell(res.ss_between),
        num_cell(res.df_between),
        num_cell(res.ms_between),
        num_cell(res.f_statistic),
        p_cell_at_alpha(res.p_value, p_fmt, confidence.alpha()),
    ];
    let mut row_resid = vec![num_cell(res.ss_within), num_cell(res.df_within), num_cell(res.ms_within), ResultCell::Empty, ResultCell::Empty];
    let mut row_total = vec![num_cell(res.ss_total), num_cell(res.df_total), ResultCell::Empty, ResultCell::Empty, ResultCell::Empty];
    if include_effect {
        row_treat.extend([
            num_cell(res.effect_sizes.eta_squared),
            opt_ci_cell(res.effect_sizes.eta_squared_ci),
            num_cell(res.effect_sizes.omega_squared),
            opt_ci_cell(res.effect_sizes.omega_squared_ci),
            num_cell(res.effect_sizes.cohens_f),
            opt_ci_cell(res.effect_sizes.cohens_f_ci),
        ]);
        row_resid.extend(vec![ResultCell::Empty; 6]);
        row_total.extend(vec![ResultCell::Empty; 6]);
    }
    let tab = TabBuilder::new("anova-table", "ANOVA Summary", ResultTabKind::AnovaTable)
        .headers(headers)
        .row("Treatment (between columns)", row_treat)
        .row("Residual (within columns)", row_resid)
        .row("Total", row_total);
    if res.ss_total > 0.0 { tab.build() } else { tab.footnote(crate::effect_sizes::CONSTANT_RESPONSE_NOTE).build() }
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct OneWayErrorTerms {
    pub(crate) ms_within: f64,
    pub(crate) df_within: f64,
    pub(crate) ss_total: f64,
}

pub(crate) fn append_one_way_multiplicity(
    out: &mut ResultSheet,
    inputs: &[GroupComparisonInput],
    error_terms: OneWayErrorTerms,
    mult: &MultiplicitySpec,
    p_fmt: PValueFormat,
    confidence: ConfidenceLevel,
) -> Result<(), StatsError> {
    let OneWayErrorTerms { ms_within, df_within, ss_total } = error_terms;
    let _ = curvebook_stats_core::multiplicity::validate_multiplicity_family_spec(mult)?;
    let max_sd = inputs.iter().map(|g| g.sd).fold(0.0_f64, f64::max);
    let max_mean_diff = inputs.first().map_or(0.0, |first| inputs.iter().map(|g| (g.mean - first.mean).abs()).fold(0.0_f64, f64::max));

    // Guard against squaring underflow on subnormal / 1e-300 data where `ms_within` rounded to
    // 0.0 even though within-group SDs are strictly positive: rescale inputs by an exact power of 2
    // so pooled pairwise contrasts retain full precision without fabricating SE = 0, P = 0.
    let underflowed_mse = ms_within == 0.0 && max_sd > 0.0 && max_sd.is_finite();
    if mult.method == MultiplicityMethod::LinearTrend {
        let (trend, r_squared) = if underflowed_mse {
            let max_mag = inputs.iter().map(|g| g.mean.abs().max(g.sd)).fold(0.0_f64, f64::max);
            let exp = pow2_scale_exp(max_mag);
            let scaled_inputs: Vec<GroupComparisonInput> = inputs
                .iter()
                .map(|g| GroupComparisonInput {
                    index: g.index,
                    label: g.label.clone(),
                    n: g.n,
                    mean: scale_pow2(g.mean, -exp),
                    sd: scale_pow2(g.sd, -exp),
                })
                .collect();
            let ss_w_s: f64 = scaled_inputs.iter().map(|g| (g.n - 1.0).max(0.0) * g.sd * g.sd).sum();
            let mse_s = if df_within > 0.0 { ss_w_s / df_within } else { 0.0 };
            let mut tr = linear_trend_test(&scaled_inputs, mse_s, df_within)?;
            tr.slope_estimate = scale_pow2(tr.slope_estimate, exp);
            let grand_s: f64 = scaled_inputs.iter().map(|g| g.n * g.mean).sum::<f64>() / scaled_inputs.iter().map(|g| g.n).sum::<f64>().max(1.0);
            let ss_b_s: f64 = scaled_inputs.iter().map(|g| g.n * (g.mean - grand_s).powi(2)).sum();
            let ss_tot_s = ss_b_s + ss_w_s;
            let r2 = if ss_tot_s > 0.0 { (tr.ss_trend / ss_tot_s).clamp_or_lo(0.0, 1.0) } else { f64::NAN };
            (tr, r2)
        } else {
            let tr = linear_trend_test(inputs, ms_within, df_within)?;
            let r2 = if ss_total > 0.0 { (tr.ss_trend / ss_total).clamp_or_lo(0.0, 1.0) } else { f64::NAN };
            (tr, r2)
        };
        push_scalar(out, "Linear trend F", None, trend.f_statistic);
        push_scalar(out, "Linear trend P", None, trend.p_value);
        out.tabs.push(
            TabBuilder::new("linear-trend", "Test for Linear Trend", ResultTabKind::MultipleComparisons)
                .headers(["Slope", "R squared", "F", "P value"])
                .row(
                    "Linear trend",
                    [
                        num_cell(trend.slope_estimate),
                        num_cell(r_squared),
                        num_cell(trend.f_statistic),
                        p_cell_at_alpha(trend.p_value, p_fmt, confidence.alpha()),
                    ],
                )
                .build(),
        );
        return Ok(());
    }

    // Genuine zero within-group error variance with distinct group means (e.g. [5,5,5], [6,6,6]):
    // parametric pooled-SE pairwise tests divide non-zero differences by SE = 0 and are undefined.
    let uses_pooled_mse = !matches!(mult.method, MultiplicityMethod::GamesHowell | MultiplicityMethod::TamhaneT2 | MultiplicityMethod::DunnettT3);
    if uses_pooled_mse && ms_within == 0.0 && !underflowed_mse && (ss_total > 0.0 || max_mean_diff > 0.0) {
        let note = "Post-hoc pairwise comparisons were omitted because pooled within-group residual variance is zero (SE = 0) while group means differ, so Student t / studentized-range contrasts are undefined.";
        if let Some(tab) = out.tabs.iter_mut().find(|t| t.id == "anova-table" || t.id == "rm-one-way-anova") {
            tab.footnotes.push(String::from(note));
        }
        out.checklist.push(checklist_item(
            "Post-hoc multiple comparisons",
            ChecklistStatus::Warn,
            Some(String::from("Omitted (MS_within = 0, SE = 0)")),
            note,
        ));
        return Ok(());
    }

    let mut details = if underflowed_mse {
        let max_mag = inputs.iter().map(|g| g.mean.abs().max(g.sd)).fold(0.0_f64, f64::max);
        let exp = pow2_scale_exp(max_mag);
        let scaled_inputs: Vec<GroupComparisonInput> = inputs
            .iter()
            .map(|g| GroupComparisonInput {
                index: g.index,
                label: g.label.clone(),
                n: g.n,
                mean: scale_pow2(g.mean, -exp),
                sd: scale_pow2(g.sd, -exp),
            })
            .collect();
        let ss_w_s: f64 = scaled_inputs.iter().map(|g| (g.n - 1.0).max(0.0) * g.sd * g.sd).sum();
        let mse_s = if df_within > 0.0 { ss_w_s / df_within } else { 0.0 };
        let mut res = compare_groups_pairwise_with_confidence(&scaled_inputs, mse_s, df_within, mult, confidence)?;
        for d in &mut res {
            d.mean_diff = scale_pow2(d.mean_diff, exp);
            d.se_diff = scale_pow2(d.se_diff, exp);
            d.ci = d.ci.map(|(lo, hi)| (scale_pow2(lo, exp), scale_pow2(hi, exp)));
        }
        res
    } else {
        compare_groups_pairwise_with_confidence(inputs, ms_within, df_within, mult, confidence)?
    };
    for d in &mut details {
        if d.se_diff <= 0.0 || !d.se_diff.is_finite() {
            d.ci = None;
        }
    }
    push_pairwise_outputs(out, &details, "Multiple Comparisons", p_fmt, confidence);
    Ok(())
}
