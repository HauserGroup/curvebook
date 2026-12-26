//! Shared OS-free sensitivity headline extraction, in-memory un-excluding, and `SP5.4`
//! exclusion-sensitivity sentence formatting.
//!
//! Used directly by `curvebook-methods-report` (`#4.1b`, `SP5.4`) and re-used by
//! `curvebook-engine` (`analysis.sensitivityCompare`, `R26.12`) so both layers share one
//! canonical extraction and un-excluding pipeline.

use std::collections::HashSet;

use curvebook_doc::analysis::{AnalysisRecomputeStrategy, descriptor_for_kind};
use curvebook_doc::{
    AnalysisKind, AnalysisSpec, CiBound, DataSheet, HookSource, OneWayMethod, ProjectDocument, ResultCell, ResultSheet, ResultStatus, ResultTab,
    ResultTabKind, ResultTabSeContext, SheetId, TableArchetype, TwoGroupMethod, analysis_uses_xy_x, analyzed_column_indices,
    resolve_result_excluded_cell_count, se_decimal_places,
};
use curvebook_math::format_exact_float;

use crate::format_stat_value;

/// Confidence-interval bounds for a sensitivity headline estimate.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HeadlineCi {
    pub lower: CiBound,
    pub upper: CiBound,
}

/// Fitted parameter summary row extracted from a regression/curve-fit [`ResultSheet`].
#[derive(Debug, Clone, PartialEq)]
pub struct FitParamHeadline {
    pub name: String,
    pub estimate: Option<f64>,
    pub se: Option<f64>,
    pub ci: Option<HeadlineCi>,
    pub status_note: Option<String>,
}

/// Apples-to-apples headline metrics extracted from a computed [`ResultSheet`].
#[derive(Debug, Clone, PartialEq, Default)]
pub struct SensitivityHeadline {
    pub primary_estimate_label: Option<String>,
    pub primary_estimate: Option<f64>,
    pub primary_se_decimals: Option<usize>,
    pub output_significant_digits: Option<u8>,
    pub primary_ci: Option<HeadlineCi>,
    pub primary_ci_label: Option<String>,
    pub effect_size_label: Option<String>,
    pub effect_size: Option<f64>,
    pub test_statistic_label: Option<String>,
    pub test_statistic: Option<f64>,
    pub p_value: Option<f64>,
    pub p_value_formatted: Option<String>,
    pub fit_parameters: Vec<FitParamHeadline>,
    pub aicc: Option<f64>,
    pub aicc_note: Option<String>,
    pub residual_scale_label: Option<String>,
    pub residual_scale: Option<f64>,
    pub r_squared: Option<f64>,
    pub n_analyzed: Option<usize>,
}

/// Estimate and optional confidence interval for one arm of an exclusion sensitivity comparison.
#[derive(Debug, Clone, PartialEq)]
pub struct ExclusionBranchEstimate {
    pub estimate: f64,
    pub ci: Option<HeadlineCi>,
}

/// Typed with-vs-without-exclusions comparison summary emitted into Methods Reports (`SP5.4`).
#[derive(Debug, Clone, PartialEq)]
pub struct ExclusionSensitivityDelta {
    pub excluded_count: usize,
    pub confidence_percent: f64,
    pub metric_label: String,
    pub with_exclusions: ExclusionBranchEstimate,
    pub without_exclusions: Result<ExclusionBranchEstimate, String>,
}

/// Clone `ds` in memory with `excluded = false` across every cell inside the analyzed scope of
/// `spec` (matching [`resolve_result_excluded_cell_count`]).
#[must_use]
pub fn unexclude_data_sheet(ds: &DataSheet, spec: &AnalysisSpec) -> DataSheet {
    let mut cloned = ds.clone();
    cloned.frozen = false;
    let analyzed_cols = analyzed_column_indices(ds, spec);
    match &mut cloned.archetype {
        TableArchetype::Xy(t) => {
            let uses_x = analysis_uses_xy_x(&spec.kind)
                || matches!(&spec.kind, AnalysisKind::BlandAltman(ba) if ba.xy_compare_x_vs_y.unwrap_or(t.data_sets.len() == 1));
            if uses_x {
                for row in &mut t.x_cells {
                    for cell in row {
                        cell.excluded = false;
                    }
                }
            }
            for &col_idx in &analyzed_cols {
                if let Some(col) = t.data_sets.get_mut(col_idx) {
                    for row in &mut col.cells {
                        for cell in row {
                            cell.excluded = false;
                        }
                    }
                }
            }
        }
        TableArchetype::Column(t) => clear_data_set_exclusions(&mut t.data_sets, &analyzed_cols),
        TableArchetype::Grouped(t) => clear_data_set_exclusions(&mut t.data_sets, &analyzed_cols),
        TableArchetype::Contingency(t) => clear_data_set_exclusions(&mut t.data_sets, &analyzed_cols),
        TableArchetype::PartsOfWhole(t) => clear_data_set_exclusions(&mut t.data_sets, &analyzed_cols),
        TableArchetype::Survival(t) => {
            for cell in &mut t.times {
                cell.excluded = false;
            }
            for &col_idx in &analyzed_cols {
                if let Some(cohort) = t.cohorts.get_mut(col_idx) {
                    for row in &mut cohort.cells {
                        for cell in row {
                            cell.excluded = false;
                        }
                    }
                }
            }
        }
        TableArchetype::Nested(t) => {
            for &col_idx in &analyzed_cols {
                if let Some(group) = t.groups.get_mut(col_idx) {
                    for row in &mut group.cells {
                        for cell in row {
                            cell.excluded = false;
                        }
                    }
                }
            }
        }
        TableArchetype::MultipleVariables(t) => {
            for &col_idx in &analyzed_cols {
                if let Some(var) = t.variables.get_mut(col_idx) {
                    for cell in &mut var.cells {
                        cell.excluded = false;
                    }
                }
            }
        }
    }
    cloned
}

fn clear_data_set_exclusions(cols: &mut [curvebook_doc::DataSetColumn], analyzed_cols: &[usize]) {
    for &col_idx in analyzed_cols {
        if let Some(col) = cols.get_mut(col_idx) {
            for row in &mut col.cells {
                for cell in row {
                    cell.excluded = false;
                }
            }
        }
    }
}

/// Extract structured apples-to-apples headline metrics from a computed [`ResultSheet`].
#[must_use]
pub fn extract_sensitivity_headline(res: &ResultSheet) -> SensitivityHeadline {
    let mut out = SensitivityHeadline {
        n_analyzed: extract_n_analyzed(res),
        output_significant_digits: res.analysis.kind.output_significant_digits(),
        ..SensitivityHeadline::default()
    };
    match &res.analysis.kind {
        AnalysisKind::TwoGroupComparison(tg) => extract_two_group_headline(res, tg.method, &mut out),
        AnalysisKind::OneWayAnova(spec) => extract_one_way_anova_headline(res, spec.method, &mut out),
        AnalysisKind::NonlinearRegression(_) => extract_nonlinear_headline(res, &mut out),
        AnalysisKind::LinearRegression(_) => extract_linear_headline(res, &mut out),
        _ => extract_generic_headline(res, &mut out),
    }
    out
}

fn extract_n_analyzed(res: &ResultSheet) -> Option<usize> {
    if let Some(acc) = res.paired_observation_accounting() {
        return Some(acc.pairs_analyzed);
    }
    if let Some(acc) = res.observation_accounting() {
        return Some(acc.analyzed);
    }
    if let Some(tab) = res.tabs.iter().find(|t| t.id == "nonlinear_gof")
        && let Some(cell) = kv_first_cell_matching(tab, |lbl| lbl.eq_ignore_ascii_case("Number of points analyzed"))
        && let Some(n) = cell.as_i64()
        && n >= 0
    {
        return usize::try_from(n).ok();
    }
    None
}

fn normalize_eponym_dashes(text: &str) -> String {
    text.replace("Mann-Whitney", "Mann\u{2013}Whitney")
        .replace("Hodges-Lehmann", "Hodges\u{2013}Lehmann")
        .replace("Brunner-Munzel", "Brunner\u{2013}Munzel")
        .replace("Kolmogorov-Smirnov", "Kolmogorov\u{2013}Smirnov")
        .replace("Kruskal-Wallis", "Kruskal\u{2013}Wallis")
        .replace("Greenhouse-Geisser", "Greenhouse\u{2013}Geisser")
        .replace("Brown-Forsythe", "Brown\u{2013}Forsythe")
}

fn kv_row_matching_indexed(tab: &ResultTab, pred: impl Fn(&str) -> bool) -> Option<(usize, &str, &ResultCell)> {
    tab.row_labels
        .iter()
        .zip(tab.rows.iter())
        .enumerate()
        .find_map(|(idx, (lbl, row))| if pred(lbl) { row.first().map(|cell| (idx, lbl.as_str(), cell)) } else { None })
}

fn kv_row_matching(tab: &ResultTab, pred: impl Fn(&str) -> bool) -> Option<(&str, &ResultCell)> {
    kv_row_matching_indexed(tab, pred).map(|(_, lbl, cell)| (lbl, cell))
}

fn kv_first_cell_matching(tab: &ResultTab, pred: impl Fn(&str) -> bool) -> Option<&ResultCell> {
    kv_row_matching(tab, pred).map(|(_, cell)| cell)
}

fn first_pvalue_in_tab(tab: &ResultTab) -> Option<(f64, String)> {
    for row in &tab.rows {
        for cell in row {
            if let ResultCell::PValue { raw, formatted, .. } = cell
                && raw.is_finite()
            {
                return Some((*raw, formatted.clone()));
            }
        }
    }
    None
}

fn cell_ci(cell: &ResultCell) -> Option<HeadlineCi> {
    match *cell {
        ResultCell::ConfidenceInterval { lower, upper } => Some(HeadlineCi { lower, upper }),
        _ => None,
    }
}

fn cell_finite_f64(cell: &ResultCell) -> Option<f64> {
    cell.as_f64().filter(|v| v.is_finite())
}

fn set_kv_estimate_and_ci(out: &mut SensitivityHeadline, tab: &ResultTab, est_match: impl Fn(&str) -> bool, ci_match: impl Fn(&str) -> bool) {
    let se_ctx = ResultTabSeContext::from_tab(tab);
    if let Some((row_idx, lbl, cell)) = kv_row_matching_indexed(tab, est_match)
        && let Some(val) = cell_finite_f64(cell)
    {
        out.primary_estimate_label = Some(normalize_eponym_dashes(lbl));
        out.primary_estimate = Some(val);
        out.primary_se_decimals = se_ctx.decimals_for_cell(row_idx, 0);
    }
    if let Some((row_idx, lbl, cell)) = kv_row_matching_indexed(tab, ci_match)
        && let Some(ci) = cell_ci(cell)
    {
        out.primary_ci_label = Some(normalize_eponym_dashes(lbl));
        out.primary_ci = Some(ci);
        if out.primary_se_decimals.is_none() {
            out.primary_se_decimals = se_ctx.decimals_for_cell(row_idx, 0);
        }
    }
}

fn extract_two_group_headline(res: &ResultSheet, method: TwoGroupMethod, out: &mut SensitivityHeadline) {
    let Some(tab) = res.tabs.iter().find(|t| t.kind == ResultTabKind::MainSummary) else {
        return;
    };
    if let Some((p, fmt)) = kv_first_cell_matching(tab, |l| l.eq_ignore_ascii_case("P value"))
        .and_then(|c| match c {
            ResultCell::PValue { raw, formatted, .. } if raw.is_finite() => Some((*raw, formatted.clone())),
            _ => None,
        })
        .or_else(|| first_pvalue_in_tab(tab))
    {
        out.p_value = Some(p);
        out.p_value_formatted = Some(fmt);
    }

    match method {
        TwoGroupMethod::UnpairedT | TwoGroupMethod::WelchT => {
            set_kv_estimate_and_ci(out, tab, |l| l.starts_with("Difference between means"), |l| l.contains("CI of difference"));
            set_kv_stat(out, tab, "t statistic", "t");
            set_kv_effect_prefer(out, tab, |l| l.starts_with("Hedges' g_s"), |l| l.starts_with("Cohen's d_s"));
        }
        TwoGroupMethod::LognormalUnpairedT | TwoGroupMethod::LognormalWelchT => {
            set_kv_estimate_and_ci(out, tab, |l| l.starts_with("Geometric mean ratio"), |l| l.contains("CI of geometric ratio"));
            if out.primary_estimate.is_none() {
                set_kv_estimate_and_ci(out, tab, |l| l.starts_with("Difference of ln means"), |l| l.contains("CI of ln difference"));
            }
            set_kv_stat(out, tab, "t statistic", "t");
            set_kv_effect_prefer(out, tab, |l| l.starts_with("Hedges' g_s"), |l| l.starts_with("Cohen's d_s"));
        }
        TwoGroupMethod::PairedT => {
            set_kv_estimate_and_ci(out, tab, |l| l.starts_with("Mean of differences"), |l| l.contains("CI of difference"));
            set_kv_stat(out, tab, "t statistic", "t");
            set_kv_effect_prefer(out, tab, |l| l.starts_with("Hedges' g_z"), |l| l.starts_with("Cohen's d_z"));
        }
        TwoGroupMethod::RatioPairedT => {
            set_kv_estimate_and_ci(out, tab, |l| l.starts_with("Geometric mean of ratios"), |l| l.contains("CI of ratio"));
            set_kv_stat(out, tab, "t statistic", "t");
            set_kv_effect_prefer(out, tab, |l| l.starts_with("Hedges' g_z"), |l| l.starts_with("Cohen's d_z"));
        }
        TwoGroupMethod::MannWhitneyU => {
            set_kv_estimate_and_ci(
                out,
                tab,
                |l| l.starts_with("Hodges-Lehmann median diff") || l.starts_with("Hodges\u{2013}Lehmann median diff"),
                |l| l.contains("CI of") && l.contains("median diff"),
            );
            if let Some((_, cell)) = kv_row_matching(tab, |l| l.starts_with("Mann-Whitney U") || l.starts_with("Mann\u{2013}Whitney U"))
                && let Some(val) = cell_finite_f64(cell)
            {
                out.test_statistic_label = Some(String::from("Mann\u{2013}Whitney U"));
                out.test_statistic = Some(val);
            }
            set_kv_effect(out, tab, |l| l.starts_with("Cliff's delta"));
        }
        TwoGroupMethod::BrunnerMunzel => {
            set_kv_estimate_and_ci(out, tab, |l| l.to_ascii_lowercase().contains("relative effect") || l.contains("p_hat"), |l| l.contains("CI"));
            if let Some(w) = res.lookup_scalar("BrunnerMunzelW", None).filter(|v| v.is_finite()) {
                out.test_statistic_label = Some(String::from("Brunner\u{2013}Munzel W"));
                out.test_statistic = Some(w);
            }
        }
        TwoGroupMethod::WilcoxonSignedRank => {
            set_kv_estimate_and_ci(
                out,
                tab,
                |l| l.starts_with("Hodges-Lehmann pseudomedian") || l.starts_with("Hodges\u{2013}Lehmann pseudomedian"),
                |l| l.contains("CI of") && l.contains("pseudomedian"),
            );
            if out.primary_estimate.is_none() {
                set_kv_estimate_and_ci(out, tab, |l| l.starts_with("Median of paired differences"), |_| false);
            }
            set_kv_stat(out, tab, "Sum of positive ranks (W+)", "W+");
            set_kv_effect(out, tab, |l| l.starts_with("Rank-biserial r"));
        }
        TwoGroupMethod::PairedSignTest => {
            set_kv_estimate_and_ci(out, tab, |l| l.to_ascii_lowercase().contains("median"), |l| l.contains("CI"));
            if out.primary_estimate.is_none()
                && let Some(v) = res.lookup_scalar("median_difference", None).filter(|v| v.is_finite())
            {
                out.primary_estimate_label = Some(String::from("Median of paired differences"));
                out.primary_estimate = Some(v);
            }
        }
        TwoGroupMethod::YuenT | TwoGroupMethod::PairedYuenT => {
            set_kv_estimate_and_ci(
                out,
                tab,
                |l| l.to_ascii_lowercase().contains("trimmed mean") && l.to_ascii_lowercase().contains("diff"),
                |l| l.contains("CI"),
            );
            if out.primary_estimate.is_none()
                && let Some(v) = res.lookup_scalar("TrimmedMeanDifference", None).filter(|v| v.is_finite())
            {
                out.primary_estimate_label = Some(String::from("Trimmed mean difference"));
                out.primary_estimate = Some(v);
            }
            if out.primary_ci.is_none()
                && let (Some(lo), Some(hi)) = (res.lookup_scalar("CILower", None), res.lookup_scalar("CIUpper", None))
                && lo.is_finite()
                && hi.is_finite()
            {
                out.primary_ci = Some(HeadlineCi { lower: CiBound::Finite(lo), upper: CiBound::Finite(hi) });
            }
            if let Some(t) = res.lookup_scalar("TStatistic", None).filter(|v| v.is_finite()) {
                out.test_statistic_label = Some(String::from("Yuen t"));
                out.test_statistic = Some(t);
            }
        }
        TwoGroupMethod::OneSampleT { .. } | TwoGroupMethod::OneSampleRatioT { .. } | TwoGroupMethod::OneSampleWilcoxon { .. } => {
            set_kv_estimate_and_ci(
                out,
                tab,
                |l| {
                    l.starts_with("Discrepancy")
                        || l.starts_with("Hodges-Lehmann")
                        || l.starts_with("Hodges\u{2013}Lehmann")
                        || l.starts_with("Geometric mean ratio")
                        || l.starts_with("Actual mean")
                        || l.starts_with("Actual median")
                        || l.starts_with("Mean")
                        || l.starts_with("Median")
                },
                |l| l.contains("CI"),
            );
            set_kv_stat(out, tab, "t statistic", "t");
        }
        TwoGroupMethod::KolmogorovSmirnov => {
            set_kv_estimate_and_ci(
                out,
                tab,
                |l| l.contains("Kolmogorov-Smirnov D") || l.contains("Kolmogorov\u{2013}Smirnov D") || l.starts_with("KS D"),
                |_| false,
            );
            if let Some(d) = res.lookup_scalar("KSD", None).filter(|v| v.is_finite()) {
                out.test_statistic_label = Some(String::from("KS D"));
                out.test_statistic = Some(d);
                if out.primary_estimate.is_none() {
                    out.primary_estimate_label = Some(String::from("Kolmogorov\u{2013}Smirnov D"));
                    out.primary_estimate = Some(d);
                }
            }
        }
        TwoGroupMethod::ShiftFunction => {
            if let Some(v) = res.lookup_scalar("ShiftMedian", None).filter(|v| v.is_finite()) {
                out.primary_estimate_label = Some(String::from("Median decile shift (0.5)"));
                out.primary_estimate = Some(v);
                if let (Some(lo), Some(hi)) = (res.lookup_scalar("ShiftMedianSimCiLower", None), res.lookup_scalar("ShiftMedianSimCiUpper", None))
                    && lo.is_finite()
                    && hi.is_finite()
                {
                    out.primary_ci = Some(HeadlineCi { lower: CiBound::Finite(lo), upper: CiBound::Finite(hi) });
                }
            }
        }
    }
}

fn set_kv_stat(out: &mut SensitivityHeadline, tab: &ResultTab, row_prefix: &str, label: &str) {
    if let Some((_, cell)) = kv_row_matching(tab, |l| l.starts_with(row_prefix))
        && let Some(val) = cell_finite_f64(cell)
    {
        out.test_statistic_label = Some(label.to_owned());
        out.test_statistic = Some(val);
    }
}

fn set_kv_effect(out: &mut SensitivityHeadline, tab: &ResultTab, pred: impl Fn(&str) -> bool) {
    if let Some((lbl, cell)) = kv_row_matching(tab, pred)
        && let Some(val) = cell_finite_f64(cell)
    {
        out.effect_size_label = Some(normalize_eponym_dashes(lbl));
        out.effect_size = Some(val);
    }
}

fn set_kv_effect_prefer(out: &mut SensitivityHeadline, tab: &ResultTab, primary: impl Fn(&str) -> bool, fallback: impl Fn(&str) -> bool) {
    set_kv_effect(out, tab, primary);
    if out.effect_size.is_none() {
        set_kv_effect(out, tab, fallback);
    }
}

fn extract_one_way_anova_headline(res: &ResultSheet, method: OneWayMethod, out: &mut SensitivityHeadline) {
    // Require a genuine AnovaTable tab (never match synthetic non-ANOVA mock tabs).
    let Some(anova_tab) = res.tabs.iter().find(|t| t.kind == ResultTabKind::AnovaTable) else {
        return;
    };

    // Extract omnibus P value from the AnovaTable tab (preferring Welch's ANOVA row when present).
    let p_row_idx = anova_tab
        .row_labels
        .iter()
        .position(|l| l.eq_ignore_ascii_case("Welch's ANOVA"))
        .or_else(|| anova_tab.row_labels.iter().position(|l| l.starts_with("Treatment")))
        .unwrap_or(0);
    if let Some(row) = anova_tab.rows.get(p_row_idx) {
        for cell in row {
            if let ResultCell::PValue { raw, formatted, .. } = cell
                && raw.is_finite()
            {
                out.p_value = Some(*raw);
                out.p_value_formatted = Some(formatted.clone());
                break;
            }
        }
    }
    if out.p_value.is_none()
        && let Some((p, fmt)) = first_pvalue_in_tab(anova_tab)
    {
        out.p_value = Some(p);
        out.p_value_formatted = Some(fmt);
    }

    match method {
        OneWayMethod::WelchAnova | OneWayMethod::LognormalWelch | OneWayMethod::BrownForsytheAndWelch | OneWayMethod::LognormalWelchBf => {
            if let Some(w) = res.lookup_scalar("Welch W", None).filter(|v| v.is_finite()) {
                out.test_statistic_label = Some(String::from("Welch W"));
                out.test_statistic = Some(w);
            }
            if let Some(eta) = res.lookup_scalar("Eta squared", None).filter(|v| v.is_finite()) {
                out.effect_size_label = Some(String::from("Eta squared"));
                out.effect_size = Some(eta);
            }
        }
        OneWayMethod::OrdinaryAnova | OneWayMethod::LognormalOrdinary => {
            if let Some(f) = res.lookup_scalar("F", None).filter(|v| v.is_finite()) {
                out.test_statistic_label = Some(String::from("F"));
                out.test_statistic = Some(f);
            }
            extract_anova_tab_eta_with_ci(anova_tab, out);
        }
        OneWayMethod::RepeatedMeasures { .. } | OneWayMethod::LognormalRepeatedMeasures { .. } => {
            if let Some(f) = res.lookup_scalar("F (treatment)", None).filter(|v| v.is_finite()) {
                out.test_statistic_label = Some(String::from("F (treatment)"));
                out.test_statistic = Some(f);
            }
            if let Some(pe) = res.lookup_scalar("Partial eta squared", None).filter(|v| v.is_finite()) {
                out.effect_size_label = Some(String::from("Partial eta squared"));
                out.effect_size = Some(pe);
            }
        }
        OneWayMethod::KruskalWallis => {
            if let Some(h) = res.lookup_scalar("Kruskal-Wallis H", None).filter(|v| v.is_finite()) {
                out.test_statistic_label = Some(String::from("Kruskal\u{2013}Wallis H"));
                out.test_statistic = Some(h);
            }
            if let Some(eps) = res.lookup_scalar("Epsilon squared", None).filter(|v| v.is_finite()) {
                out.effect_size_label = Some(String::from("Epsilon squared"));
                out.effect_size = Some(eps);
            }
        }
        OneWayMethod::Friedman => {
            if let Some(q) = res.lookup_scalar("Friedman Q", None).filter(|v| v.is_finite()) {
                out.test_statistic_label = Some(String::from("Friedman Q"));
                out.test_statistic = Some(q);
            }
            if let Some(w) = res.lookup_scalar("Kendall's W", None).filter(|v| v.is_finite()) {
                out.effect_size_label = Some(String::from("Kendall's W"));
                out.effect_size = Some(w);
            }
        }
        OneWayMethod::TrimmedMeansAnova => {
            if let Some(f) = res.lookup_scalar("TrimmedAnovaF", None).filter(|v| v.is_finite()) {
                out.test_statistic_label = Some(String::from("Trimmed-means F"));
                out.test_statistic = Some(f);
            }
        }
    }

    // Prefer the first multiplicity contrast estimate + CI when present; otherwise fall back to
    // omnibus eta^2 (with its CI if present) or omnibus effect size.
    if out.primary_estimate.is_none()
        && let Some(mc_tab) = res.tabs.iter().find(|t| t.kind == ResultTabKind::MultipleComparisons)
    {
        extract_first_contrast_from_mc_tab(mc_tab, out);
    }
    if out.primary_estimate.is_none()
        && let (Some(lbl), Some(val)) = (out.effect_size_label.clone(), out.effect_size)
    {
        out.primary_estimate_label = Some(lbl);
        out.primary_estimate = Some(val);
    }
}

fn extract_anova_tab_eta_with_ci(anova_tab: &ResultTab, out: &mut SensitivityHeadline) {
    let Some(row) = anova_tab.rows.first() else {
        return;
    };
    let eta_col = anova_tab.column_headers.iter().position(|h| h.to_ascii_lowercase().starts_with("eta squared"));
    let eta_ci_col = anova_tab.column_headers.iter().position(|h| h.to_ascii_lowercase().contains("ci (eta"));
    if let Some(col_idx) = eta_col
        && let Some(val) = row.get(col_idx).and_then(cell_finite_f64)
    {
        out.effect_size_label = Some(String::from("Eta squared"));
        out.effect_size = Some(val);
        out.primary_estimate_label = Some(String::from("Eta squared"));
        out.primary_estimate = Some(val);
        if let Some(ci_idx) = eta_ci_col
            && let Some(ci) = row.get(ci_idx).and_then(cell_ci)
        {
            out.primary_ci = Some(ci);
            out.primary_ci_label = anova_tab.column_headers.get(ci_idx).cloned();
        }
    }
}

fn extract_first_contrast_from_mc_tab(mc_tab: &ResultTab, out: &mut SensitivityHeadline) {
    let est_col = mc_tab.column_headers.iter().position(|h| {
        let low = h.to_ascii_lowercase();
        low.contains("mean diff") || low.contains("ratio") || low.contains("rank") && low.contains("diff") || low.contains("contrast")
    });
    let ci_col = mc_tab.column_headers.iter().position(|h| h.to_ascii_lowercase().contains("ci"));
    let se_ctx = ResultTabSeContext::from_tab(mc_tab);
    if let (Some(est_idx), Some(row), Some(row_lbl)) = (est_col, mc_tab.rows.first(), mc_tab.row_labels.first())
        && let Some(val) = row.get(est_idx).and_then(cell_finite_f64)
    {
        let hdr = mc_tab.column_headers.get(est_idx).map(String::as_str).unwrap_or("Contrast");
        out.primary_estimate_label = Some(format!("{hdr} ({row_lbl})"));
        out.primary_estimate = Some(val);
        out.primary_se_decimals = se_ctx.decimals_for_cell(0, est_idx);
        if let Some(ci_idx) = ci_col
            && let Some(ci) = row.get(ci_idx).and_then(cell_ci)
        {
            out.primary_ci = Some(ci);
            out.primary_ci_label = mc_tab.column_headers.get(ci_idx).cloned();
            if out.primary_se_decimals.is_none() {
                out.primary_se_decimals = se_ctx.decimals_for_cell(0, ci_idx);
            }
        }
    }
}

fn extract_nonlinear_headline(res: &ResultSheet, out: &mut SensitivityHeadline) {
    let Some(param_tab) = res.tabs.iter().find(|t| t.kind == ResultTabKind::ParametersAndConfidenceIntervals) else {
        return;
    };
    let est_col = param_tab.column_headers.iter().position(|h| h.eq_ignore_ascii_case("Best-fit value")).unwrap_or(0);
    let se_col = param_tab.column_headers.iter().position(|h| h.eq_ignore_ascii_case("Std. Error"));
    let ci_col = param_tab.column_headers.iter().position(|h| h.to_ascii_lowercase().contains("confidence interval"));

    for (row_lbl, row) in param_tab.row_labels.iter().zip(param_tab.rows.iter()) {
        if row_lbl.ends_with("(Constant)") {
            continue;
        }
        let est_cell = row.get(est_col);
        let estimate = est_cell.and_then(cell_finite_f64);
        let se = se_col.and_then(|idx| row.get(idx)).and_then(cell_finite_f64);
        let ci_cell = ci_col.and_then(|idx| row.get(idx));
        let ci = ci_cell.and_then(cell_ci);
        let mut status_note = match est_cell {
            Some(ResultCell::Text(s)) if !s.trim().is_empty() => Some(s.clone()),
            Some(ResultCell::Number { prefix: Some(p), .. }) if p == "~" => Some(String::from("Ambiguous")),
            _ => None,
        };
        if status_note.is_none()
            && let Some(ResultCell::Text(s)) = ci_cell
            && !s.trim().is_empty()
        {
            status_note = Some(s.clone());
        }
        out.fit_parameters.push(FitParamHeadline { name: row_lbl.clone(), estimate, se, ci, status_note });
    }

    // Choose headline parameter: prefer biologically central location/potency parameters when present.
    let preferred = out.fit_parameters.iter().find(|p| {
        p.estimate.is_some()
            && ["logec50", "ec50", "logic50", "ic50", "km", "kd", "ki", "k", "slope"].iter().any(|key| p.name.to_ascii_lowercase().starts_with(key))
    });
    if let Some(p) = preferred.or_else(|| out.fit_parameters.iter().find(|p| p.estimate.is_some())) {
        out.primary_estimate_label = Some(p.name.clone());
        out.primary_estimate = p.estimate;
        out.primary_se_decimals = p.se.and_then(se_decimal_places);
        out.primary_ci = p.ci;
        if p.ci.is_some() {
            out.primary_ci_label = Some(format!("CI ({})", p.name));
        }
    }

    if let Some(gof) = res.tabs.iter().find(|t| t.id == "nonlinear_gof") {
        if let Some(cell) = kv_first_cell_matching(gof, |l| l.eq_ignore_ascii_case("AICc")) {
            match cell {
                ResultCell::Number { value, .. } if value.is_finite() => out.aicc = Some(*value),
                ResultCell::Text(s) if !s.trim().is_empty() => out.aicc_note = Some(s.clone()),
                _ => {}
            }
        }
        if let Some(val) = kv_first_cell_matching(gof, |l| l.eq_ignore_ascii_case("R squared")).and_then(cell_finite_f64) {
            out.r_squared = Some(val);
        }
        if let Some((lbl, cell)) = kv_row_matching(gof, |l| l.eq_ignore_ascii_case("Sy.x"))
            && let Some(val) = cell_finite_f64(cell)
        {
            out.residual_scale_label = Some(lbl.to_owned());
            out.residual_scale = Some(val);
        } else if let Some((lbl, cell)) = kv_row_matching(gof, |l| l.starts_with("RSDR"))
            && let Some(val) = cell_finite_f64(cell)
        {
            out.residual_scale_label = Some(lbl.to_owned());
            out.residual_scale = Some(val);
        }
    }
    if out.r_squared.is_none() {
        out.r_squared = res.lookup_scalar("R2", None).filter(|v| v.is_finite());
    }
}

fn extract_linear_headline(res: &ResultSheet, out: &mut SensitivityHeadline) {
    let Some(tab) = res.tabs.iter().find(|t| t.kind == ResultTabKind::MainSummary || t.kind == ResultTabKind::ParametersAndConfidenceIntervals)
    else {
        return;
    };
    set_kv_estimate_and_ci(
        out,
        tab,
        |l| l.eq_ignore_ascii_case("Slope") || l.starts_with("Slope "),
        |l| l.to_ascii_lowercase().contains("ci") && l.to_ascii_lowercase().contains("slope"),
    );
    if out.primary_estimate.is_none()
        && let Some(slope) = res.lookup_scalar("Slope", Some(0)).or_else(|| res.lookup_scalar("Slope", None)).filter(|v| v.is_finite())
    {
        out.primary_estimate_label = Some(String::from("Slope"));
        out.primary_estimate = Some(slope);
    }
    if let Some((p, fmt)) = kv_first_cell_matching(tab, |l| l.to_ascii_lowercase().contains("p value"))
        .and_then(|c| match c {
            ResultCell::PValue { raw, formatted, .. } if raw.is_finite() => Some((*raw, formatted.clone())),
            _ => None,
        })
        .or_else(|| first_pvalue_in_tab(tab))
    {
        out.p_value = Some(p);
        out.p_value_formatted = Some(fmt);
    }
    if let Some(r2) = res.lookup_scalar("R2", Some(0)).or_else(|| res.lookup_scalar("R2", None)).filter(|v| v.is_finite()) {
        out.r_squared = Some(r2);
    }
    if let Some(slope) = out.primary_estimate {
        out.fit_parameters.push(FitParamHeadline {
            name: String::from("Slope"),
            estimate: Some(slope),
            se: kv_first_cell_matching(tab, |l| l.to_ascii_lowercase().contains("se") && l.to_ascii_lowercase().contains("slope"))
                .and_then(cell_finite_f64),
            ci: out.primary_ci,
            status_note: None,
        });
    }
    if let Some(intercept) = res.lookup_scalar("YIntercept", Some(0)).or_else(|| res.lookup_scalar("YIntercept", None)).filter(|v| v.is_finite()) {
        let int_ci = kv_first_cell_matching(tab, |l| {
            let low = l.to_ascii_lowercase();
            low.contains("ci") && low.contains("intercept")
        })
        .and_then(cell_ci);
        out.fit_parameters.push(FitParamHeadline {
            name: String::from("Y-intercept"),
            estimate: Some(intercept),
            se: None,
            ci: int_ci,
            status_note: None,
        });
    }
}

fn extract_generic_headline(res: &ResultSheet, out: &mut SensitivityHeadline) {
    let Some(tab) = res
        .tabs
        .iter()
        .find(|t| matches!(t.kind, ResultTabKind::MainSummary | ResultTabKind::ParametersAndConfidenceIntervals | ResultTabKind::AnovaTable))
    else {
        return;
    };
    if let Some((p, fmt)) = first_pvalue_in_tab(tab) {
        out.p_value = Some(p);
        out.p_value_formatted = Some(fmt);
    }
    // Look for a row with a numeric estimate followed by a CI row (key-value layout), or a tabular
    // row with a number + CI cell in the same row.
    for (idx, (lbl, row)) in tab.row_labels.iter().zip(tab.rows.iter()).enumerate() {
        if let Some(val) = row.first().and_then(cell_finite_f64) {
            if let Some(ci) = row.iter().skip(1).find_map(cell_ci) {
                out.primary_estimate_label = Some(lbl.clone());
                out.primary_estimate = Some(val);
                out.primary_ci = Some(ci);
                return;
            }
            if let Some((next_lbl, next_row)) = tab.row_labels.get(idx + 1).zip(tab.rows.get(idx + 1))
                && next_lbl.to_ascii_lowercase().contains("ci")
                && let Some(ci) = next_row.first().and_then(cell_ci)
            {
                out.primary_estimate_label = Some(lbl.clone());
                out.primary_estimate = Some(val);
                out.primary_ci = Some(ci);
                out.primary_ci_label = Some(next_lbl.clone());
                return;
            }
        }
    }
    // Fallback: first finite number in MainSummary if no paired CI row existed.
    if let Some((lbl, row)) = tab.row_labels.iter().zip(tab.rows.iter()).find(|(_, r)| r.first().and_then(cell_finite_f64).is_some())
        && let Some(val) = row.first().and_then(cell_finite_f64)
    {
        out.primary_estimate_label = Some(lbl.clone());
        out.primary_estimate = Some(val);
    }
}

/// Evaluate a single [`AnalysisSpec`] against an in-memory [`DataSheet`] using CurveBook's
/// OS-free `stats` / `fit` engines (shared by `methods-report` exclusion sensitivity).
pub(crate) fn evaluate_spec_for_methods_report(doc: &ProjectDocument, spec: &AnalysisSpec, source_ds: &DataSheet) -> Result<ResultSheet, String> {
    let desc = descriptor_for_kind(&spec.kind);
    match desc.recompute_strategy {
        AnalysisRecomputeStrategy::Stats => {
            if !spec.kind.is_compatible_with(source_ds.kind()) {
                return Err(format!("analysis `{}` is incompatible with {} table", spec.effective_title(), source_ds.kind().label()));
            }
            curvebook_stats::run_analysis(source_ds, spec).map_err(|e| e.to_string())
        }
        AnalysisRecomputeStrategy::Fit => {
            let primary_info_id = resolve_origin_info_sheet_id_for_report(doc, source_ds, spec);
            let has_explicit_info_hook =
                spec.kind.hooked_sources().iter().any(|h| matches!(h, HookSource::InfoConstant { info_sheet_id: Some(_), .. }));
            let hooks = curvebook_fit::HookContext {
                info_sheets: if primary_info_id.is_some() || has_explicit_info_hook { &doc.info_sheets } else { &[] },
                result_sheets: &doc.result_sheets,
                data_sheets: &doc.data_sheets,
                primary_info_sheet_id: primary_info_id,
                visited_sheets: HashSet::new(),
            };
            curvebook_fit::execute_analysis(spec, source_ds, &hooks).map_err(|e| e.to_string())
        }
        AnalysisRecomputeStrategy::Transform
        | AnalysisRecomputeStrategy::PowerWithInfoHooks
        | AnalysisRecomputeStrategy::PreserveSnapshot
        | AnalysisRecomputeStrategy::MonteCarloEngine => {
            Err(String::from("exclusion sensitivity comparison is not defined for this analysis family"))
        }
    }
}

fn resolve_origin_info_sheet_id_for_report<'a>(doc: &'a ProjectDocument, source_ds: &'a DataSheet, spec: &AnalysisSpec) -> Option<&'a SheetId> {
    if let Some(ref id) = source_ds.info_sheet_id
        && doc.info_sheet(id).is_some()
    {
        return Some(id);
    }
    let mut cursor = spec.source_sheet_id.as_ref()?;
    let mut seen: HashSet<&SheetId> = HashSet::new();
    while seen.insert(cursor) {
        if let Some(ds) = doc.data_sheet(cursor) {
            if let Some(ref id) = ds.info_sheet_id
                && doc.info_sheet(id).is_some()
            {
                return Some(id);
            }
            break;
        }
        if let Some(res) = doc.result_sheet(cursor) {
            cursor = res.analysis.source_sheet_id.as_ref()?;
        } else {
            break;
        }
    }
    None
}

/// Compute the with-vs-without-exclusions comparison for `res` when `source_ds` has at least one
/// excluded cell in the analyzed scope (`SP5.4`).
#[must_use]
pub fn compute_exclusion_sensitivity_delta(doc: &ProjectDocument, res: &ResultSheet, source_ds: &DataSheet) -> Option<ExclusionSensitivityDelta> {
    if res.status != ResultStatus::UpToDate || res.is_imported() || matches!(res.analysis.kind, AnalysisKind::ImportedSnapshot(_)) {
        return None;
    }
    let excluded_count = resolve_result_excluded_cell_count(source_ds, res);
    if excluded_count == 0 {
        return None;
    }
    let desc = descriptor_for_kind(&res.analysis.kind);
    if !matches!(desc.recompute_strategy, AnalysisRecomputeStrategy::Stats | AnalysisRecomputeStrategy::Fit) {
        return None;
    }
    let base_headline = extract_sensitivity_headline(res);
    let base_est = base_headline.primary_estimate?;
    let metric_label = base_headline.primary_estimate_label.unwrap_or_else(|| String::from("primary estimate"));

    let unexcluded = unexclude_data_sheet(source_ds, &res.analysis);
    let without_exclusions = match evaluate_spec_for_methods_report(doc, &res.analysis, &unexcluded) {
        Ok(unexcl_res) => match &unexcl_res.status {
            ResultStatus::Failed { message, .. } => Err(message.clone()),
            _ => {
                let unexcl_headline = extract_sensitivity_headline(&unexcl_res);
                if let Some(est) = unexcl_headline.primary_estimate {
                    Ok(ExclusionBranchEstimate { estimate: est, ci: unexcl_headline.primary_ci })
                } else {
                    Err(String::from("no finite primary estimate produced"))
                }
            }
        },
        Err(reason) => Err(reason),
    };

    Some(ExclusionSensitivityDelta {
        excluded_count,
        confidence_percent: res.analysis.confidence_level.percent(),
        metric_label,
        with_exclusions: ExclusionBranchEstimate { estimate: base_est, ci: base_headline.primary_ci },
        without_exclusions,
    })
}

/// Format a single [`CiBound`] as plain text.
#[must_use]
pub fn format_ci_bound(bound: CiBound) -> String {
    match bound {
        CiBound::Finite(v) if v.is_finite() => format_stat_value(v),
        CiBound::Finite(_) | CiBound::Unavailable => String::from("unavailable"),
        CiBound::Open => String::from("unbounded"),
    }
}

/// Format an estimate and optional confidence interval (e.g., `"2.5 (95% CI 1.1 to 3.9)"`).
#[must_use]
pub fn format_estimate_with_ci(estimate: f64, ci: Option<HeadlineCi>, conf_pct: &str) -> String {
    let est_str = format_stat_value(estimate);
    match ci {
        Some(HeadlineCi { lower: CiBound::Unavailable, upper: CiBound::Unavailable }) | None => {
            format!("{est_str} ({conf_pct}% CI unavailable)")
        }
        Some(HeadlineCi { lower, upper }) => {
            format!("{est_str} ({conf_pct}% CI {} to {})", format_ci_bound(lower), format_ci_bound(upper))
        }
    }
}

/// Format the factual `SP5.4` exclusion-sensitivity sentence giving both estimates and both
/// confidence intervals (with and without exclusions), never judging whether the shift matters
/// or calling the result "unchanged" (`SP5.4`, `SP7.2`).
#[must_use]
pub fn format_exclusion_sensitivity_sentence(delta: &ExclusionSensitivityDelta) -> String {
    let pct = format_exact_float(delta.confidence_percent);
    let with_str = format_estimate_with_ci(delta.with_exclusions.estimate, delta.with_exclusions.ci, &pct);
    let metric = delta.metric_label.trim();
    match &delta.without_exclusions {
        Ok(all_data) => {
            let without_str = format_estimate_with_ci(all_data.estimate, all_data.ci, &pct);
            format!(
                "Sensitivity to exclusions ({metric}): {with_str} with {} observation(s) excluded versus {without_str} with all observations included.",
                delta.excluded_count
            )
        }
        Err(reason) => {
            format!(
                "Sensitivity to exclusions ({metric}): {with_str} with {} observation(s) excluded; re-evaluating with all observations included did not yield a comparable estimate ({reason}).",
                delta.excluded_count
            )
        }
    }
}
