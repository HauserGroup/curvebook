//! Automatic per-cell `Group Descriptives` (`SC-A1.2`) and `2×2 Interaction Contrast`
//! (difference-of-differences, `SC-A1.1`) tabs for factorial and repeated-measures ANOVA.
//!
//! References:
//! - Maxwell, S. E., Delaney, H. D., & Kelley, K. (2017). *Designing Experiments and Analyzing Data*
//!   (3rd ed.). Routledge. Ch. 7, Ch. 11–12.
//! - Gelman, A., & Stern, H. (2006). The difference between "significant" and "not significant" is
//!   not itself statistically significant. *The American Statistician*, 60(4), 328–331.
//! - Krzywinski, M., & Altman, N. (2013). Points of significance: Error bars. *Nature Methods*,
//!   10(10), 921–922.
//! - Hyndman, R. J., & Fan, Y. (1996). Sample quantiles in statistical packages. *The American
//!   Statistician*, 50(4), 361–365.
//! - Percie du Sert, N., et al. (2020). The ARRIVE guidelines 2.0. *PLOS Biology*, 18(7), e3000410.

use std::collections::BTreeMap;

use crate::effect_sizes::scale_pow2;
use curvebook_doc::{
    AnalysisSpec, DataSheet, FactorialAnovaSpec, MixedModelDfMethod, PValueFormat, RepeatedMeasuresDesign, ResultCell, ResultTab, ResultTabKind,
    TableArchetype,
};
use curvebook_math::ConfidenceLevel;
use curvebook_math::dist::{student_t_two_sided_isf, student_t_two_sided_p};
use curvebook_math::sum::SummaryMoments;
use curvebook_stats_core::common::{
    TabBuilder, count_cell, finite_ci_cell, mv_cell_token, num_cell, p_cell_at_alpha, quantile_type6_sorted, text_cell,
};

use crate::factorial::FactorialObservations;
use crate::posthoc::FactorialPostHocContext;
use crate::results::FactorialAnovaResult;

/// Upper bound on Cartesian-product cell enumeration for 3-way / N-way `Group Descriptives` so sparse
/// high-way GLMs stay bounded.
const MAX_CARTESIAN_DESC_CELLS: usize = 256;

/// Enumerate every coordinate tuple in the Cartesian product of `radices` in row-major order.
fn cartesian_coords(radices: &[usize]) -> Vec<Vec<usize>> {
    let total = radices.iter().try_fold(1_usize, |acc, &r| acc.checked_mul(r)).unwrap_or(usize::MAX);
    if total == 0 || total > MAX_CARTESIAN_DESC_CELLS {
        return Vec::new();
    }
    let mut out = Vec::with_capacity(total);
    let mut cur = vec![0_usize; radices.len()];
    for _ in 0..total {
        out.push(cur.clone());
        for pos in (0..radices.len()).rev() {
            cur[pos] += 1;
            if cur[pos] < radices[pos] {
                break;
            }
            cur[pos] = 0;
        }
    }
    out
}

fn source_to_compacted(factor_source_indices: &[Option<Vec<usize>>], factor: usize) -> BTreeMap<usize, usize> {
    factor_source_indices
        .get(factor)
        .and_then(Option::as_ref)
        .map(|src| src.iter().enumerate().map(|(compacted, &orig)| (orig, compacted)).collect())
        .unwrap_or_default()
}

struct ScannedDescCells {
    raw_by_cell: BTreeMap<Vec<usize>, Vec<f64>>,
    missing_by_cell: BTreeMap<Vec<usize>, usize>,
    excluded_by_cell: BTreeMap<Vec<usize>, usize>,
    unassigned: usize,
    has_source_scan: bool,
}

fn scan_mv_desc_cells(mv: &curvebook_doc::MultipleVariablesTable, obs: &FactorialObservations, fac_spec: &FactorialAnovaSpec) -> ScannedDescCells {
    let mut raw_by_cell: BTreeMap<Vec<usize>, Vec<f64>> = BTreeMap::new();
    let mut missing_by_cell: BTreeMap<Vec<usize>, usize> = BTreeMap::new();
    let mut excluded_by_cell: BTreeMap<Vec<usize>, usize> = BTreeMap::new();
    let mut unassigned = 0_usize;
    let Some(resp_var) = fac_spec.response_column.and_then(|idx| mv.variables.get(idx)) else {
        return ScannedDescCells { raw_by_cell, missing_by_cell, excluded_by_cell, unassigned, has_source_scan: false };
    };
    let cell_has_entry = |c: Option<&curvebook_doc::Cell>| c.is_some_and(|cell| cell.excluded || !cell.is_empty());
    for r in 0..mv.row_count() {
        let rc = resp_var.cells.get(r);
        let any_fac = fac_spec.multifactor_columns.iter().any(|&c_idx| mv.variables.get(c_idx).is_some_and(|v| cell_has_entry(v.cells.get(r))));
        if !cell_has_entry(rc) && !any_fac {
            continue;
        }
        let coords_opt: Option<Vec<usize>> = fac_spec
            .multifactor_columns
            .iter()
            .enumerate()
            .map(|(f_pos, &c_idx)| {
                let cell = mv.variables.get(c_idx)?.cells.get(r)?;
                if cell.excluded {
                    return None;
                }
                let tok = mv_cell_token(cell)?;
                obs.factor_levels.get(f_pos)?.iter().position(|l| l == &tok)
            })
            .collect();
        if let Some(coords) = coords_opt {
            if let Some(y) = rc.and_then(|c| c.active_number()).filter(|v| v.is_finite()) {
                raw_by_cell.entry(coords).or_default().push(y);
            } else if rc.is_some_and(|c| c.excluded) {
                *excluded_by_cell.entry(coords).or_insert(0) += 1;
            } else {
                *missing_by_cell.entry(coords).or_insert(0) += 1;
            }
        } else {
            unassigned += 1;
        }
    }
    ScannedDescCells { raw_by_cell, missing_by_cell, excluded_by_cell, unassigned, has_source_scan: true }
}

fn scan_three_way_grouped_desc_cells(
    grouped: &curvebook_doc::GroupedTable,
    selected_data_sets: &[usize],
    factor_source_indices: &[Option<Vec<usize>>],
) -> ScannedDescCells {
    let mut raw_by_cell: BTreeMap<Vec<usize>, Vec<f64>> = BTreeMap::new();
    let mut missing_by_cell: BTreeMap<Vec<usize>, usize> = BTreeMap::new();
    let mut excluded_by_cell: BTreeMap<Vec<usize>, usize> = BTreeMap::new();
    let selected: Vec<usize> = if selected_data_sets.is_empty() {
        (0..grouped.data_sets.len()).collect()
    } else {
        selected_data_sets.iter().copied().filter(|&c| c < grouped.data_sets.len()).collect()
    };
    let map_a = source_to_compacted(factor_source_indices, 0);
    let map_b = source_to_compacted(factor_source_indices, 1);
    let map_r = source_to_compacted(factor_source_indices, 2);
    for (c_pos, &orig_c) in selected.iter().enumerate() {
        let (Some(&ci1), Some(&ci2)) = (map_a.get(&(c_pos / 2)), map_b.get(&(c_pos % 2))) else {
            continue;
        };
        let ds = &grouped.data_sets[orig_c];
        for r in 0..grouped.row_count() {
            let Some(&ri) = map_r.get(&r) else {
                continue;
            };
            let coords = vec![ci1, ci2, ri];
            if let Some(cell_row) = ds.cells.get(r) {
                for cell in cell_row {
                    if let Some(v) = cell.active_number().filter(|v| v.is_finite()) {
                        raw_by_cell.entry(coords.clone()).or_default().push(v);
                    } else if cell.excluded {
                        *excluded_by_cell.entry(coords.clone()).or_insert(0) += 1;
                    } else {
                        *missing_by_cell.entry(coords.clone()).or_insert(0) += 1;
                    }
                }
            }
        }
    }
    ScannedDescCells { raw_by_cell, missing_by_cell, excluded_by_cell, unassigned: 0, has_source_scan: true }
}

/// Build the automatic `Group Descriptives` tab (`SC-A1.2`) preserving every factor's real name
/// and separating descriptive cell counts (including empty / missing / excluded cells) from fitted
/// model membership (`obs.rows`).
pub(super) fn build_factorial_group_descriptives_tab(
    sheet: &DataSheet,
    spec: &AnalysisSpec,
    obs: &FactorialObservations,
    fac_spec: &FactorialAnovaSpec,
    factor_source_indices: &[Option<Vec<usize>>],
    is_summary_only: bool,
) -> ResultTab {
    let mut headers: Vec<String> = obs
        .factor_names
        .iter()
        .enumerate()
        .map(|(i, n)| if n.trim().is_empty() { format!("Factor {}", i + 1) } else { n.trim().to_owned() })
        .collect();
    headers.extend([
        String::from("n"),
        String::from("Missing"),
        String::from("Excluded"),
        String::from("n (fitted)"),
        String::from("Mean"),
        String::from("SD (data spread)"),
        String::from("Median"),
    ]);

    let mut fitted_by_cell: BTreeMap<Vec<usize>, Vec<f64>> = BTreeMap::new();
    for (coords, y) in &obs.rows {
        fitted_by_cell.entry(coords.clone()).or_default().push(*y);
    }

    type RawDescRow = (Vec<String>, Vec<f64>, usize, usize, usize);
    let mut raw_rows: Vec<RawDescRow> = Vec::new();
    let mut cartesian_capped = false;
    let mut unassigned_omitted = 0_usize;

    if !fac_spec.three_way
        && obs.factor_names.len() == 2
        && let TableArchetype::Grouped(grouped) = &sheet.archetype
    {
        let selected: Vec<usize> = if spec.selected_data_sets.is_empty() {
            (0..grouped.data_sets.len()).collect()
        } else {
            spec.selected_data_sets.iter().copied().filter(|&c| c < grouped.data_sets.len()).collect()
        };
        let row_map = source_to_compacted(factor_source_indices, 0);
        let col_map = source_to_compacted(factor_source_indices, 1);
        let row_names: Vec<String> = (0..grouped.row_count())
            .map(|r| grouped.row_titles.get(r).filter(|s| !s.trim().is_empty()).cloned().unwrap_or_else(|| format!("Row {}", r + 1)))
            .collect();
        for (r, r_name) in row_names.iter().enumerate() {
            for &c in &selected {
                let ds = &grouped.data_sets[c];
                let c_name = if ds.title.trim().is_empty() { format!("Column {}", c + 1) } else { ds.title.trim().to_owned() };
                let mut vals = Vec::new();
                let mut missing = 0_usize;
                let mut excluded = 0_usize;
                if let Some(cell_row) = ds.cells.get(r) {
                    for cell in cell_row {
                        if let Some(v) = cell.active_number().filter(|v| v.is_finite()) {
                            vals.push(v);
                        } else if cell.excluded {
                            excluded += 1;
                        } else {
                            missing += 1;
                        }
                    }
                }
                let fitted_key = row_map.get(&r).copied().zip(col_map.get(&c).copied());
                let fitted_n = fitted_key.and_then(|(ri, ci)| fitted_by_cell.get(&vec![ri, ci])).map_or(0, Vec::len);
                raw_rows.push((vec![r_name.clone(), c_name], vals, missing, excluded, fitted_n));
            }
        }
    } else {
        let ScannedDescCells { mut raw_by_cell, missing_by_cell, excluded_by_cell, unassigned, has_source_scan } = match &sheet.archetype {
            TableArchetype::MultipleVariables(mv) if !fac_spec.multifactor_columns.is_empty() => scan_mv_desc_cells(mv, obs, fac_spec),
            TableArchetype::Grouped(grouped) if fac_spec.three_way && obs.factor_names.len() == 3 => {
                scan_three_way_grouped_desc_cells(grouped, &spec.selected_data_sets, factor_source_indices)
            }
            _ => ScannedDescCells {
                raw_by_cell: BTreeMap::new(),
                missing_by_cell: BTreeMap::new(),
                excluded_by_cell: BTreeMap::new(),
                unassigned: 0,
                has_source_scan: false,
            },
        };
        unassigned_omitted = unassigned;
        let radices: Vec<usize> = obs.factor_levels.iter().map(Vec::len).collect();
        let grid = cartesian_coords(&radices);
        let coords_iter: Vec<Vec<usize>> = if !grid.is_empty() {
            grid
        } else {
            cartesian_capped = true;
            let mut keys: Vec<Vec<usize>> =
                fitted_by_cell.keys().chain(raw_by_cell.keys()).chain(missing_by_cell.keys()).chain(excluded_by_cell.keys()).cloned().collect();
            keys.sort();
            keys.dedup();
            keys
        };
        for coords in coords_iter {
            let names: Vec<String> = coords
                .iter()
                .enumerate()
                .map(|(f, &lvl)| obs.factor_levels.get(f).and_then(|v| v.get(lvl)).cloned().unwrap_or_else(|| format!("{}", lvl + 1)))
                .collect();
            let fitted_n = fitted_by_cell.get(&coords).map_or(0, Vec::len);
            let (vals, missing, excluded) = if has_source_scan {
                (
                    raw_by_cell.remove(&coords).unwrap_or_default(),
                    missing_by_cell.get(&coords).copied().unwrap_or(0),
                    excluded_by_cell.get(&coords).copied().unwrap_or(0),
                )
            } else {
                (fitted_by_cell.get(&coords).cloned().unwrap_or_default(), 0, 0)
            };
            raw_rows.push((names, vals, missing, excluded, fitted_n));
        }
    }

    let mut has_empty = false;
    let mut has_single = false;
    let mut desc_fitted_differ = false;
    let mut tab = TabBuilder::new("group-descriptives", "Group Descriptives", ResultTabKind::DescriptiveSummary).headers(headers);

    for (idx, (level_names, vals, missing, excluded, fitted_n)) in raw_rows.into_iter().enumerate() {
        let n = vals.len();
        if n != fitted_n {
            desc_fitted_differ = true;
        }
        let mut row: Vec<ResultCell> = level_names.into_iter().map(text_cell).collect();
        row.push(count_cell(n));
        row.push(count_cell(missing));
        row.push(count_cell(excluded));
        row.push(count_cell(fitted_n));
        if n == 0 {
            has_empty = true;
            row.extend([ResultCell::Empty, ResultCell::Empty, ResultCell::Empty]);
        } else {
            let (mean_c, sd_c) = match SummaryMoments::from_slice(&vals) {
                Ok(m) if n >= 2 => (num_cell(m.mean), m.sample_sd().ok().map_or(ResultCell::Empty, num_cell)),
                Ok(m) => {
                    has_single = true;
                    (num_cell(m.mean), ResultCell::Empty)
                }
                Err(_) => (ResultCell::Empty, ResultCell::Empty),
            };
            let med_c = if is_summary_only {
                text_cell("Unavailable (summary-only input)")
            } else {
                let mut sorted = vals;
                sorted.sort_by(f64::total_cmp);
                quantile_type6_sorted(&sorted, 0.5).map_or(ResultCell::Empty, num_cell)
            };
            row.extend([mean_c, sd_c, med_c]);
        }
        tab.push_row(format!("Cell {}", idx + 1), row);
    }

    tab.push_footnote(
        "Mean and sample SD (data spread, n - 1) use compensated Neumaier summation; median uses Hyndman-Fan Type 6 (Krzywinski & Altman 2013; Hyndman & Fan 1996).",
    );
    if has_empty {
        tab.push_footnote("Cells with n = 0 omit mean, SD, and median.");
    }
    if has_single {
        tab.push_footnote("SD is undefined (omitted) for cells with n < 2.");
    }
    if desc_fitted_differ {
        tab.push_footnote(format!(
            "Descriptive cell counts (n) differ from fitted model membership (n (fitted), total = {}); listwise exclusion or incomplete repeated-measures subjects account for the difference.",
            obs.rows.len()
        ));
    }
    if unassigned_omitted > 0 {
        tab.push_footnote(format!(
            "{unassigned_omitted} non-empty row(s) had missing, excluded, or dropped factor assignments and could not be attributed to an individual cell."
        ));
    }
    if cartesian_capped {
        tab.push_footnote(format!(
            "Design exceeds {MAX_CARTESIAN_DESC_CELLS} Cartesian-product cells; only observed or missing-response cells are listed."
        ));
    }
    tab.build()
}

/// Build the `2×2 Interaction Contrast` (difference-of-differences) tab (`SC-A1.1`).
///
/// Returns `None` when the design is not `2 × 2`.
pub(super) fn build_two_by_two_interaction_contrast_tab(
    obs: &FactorialObservations,
    result: &FactorialAnovaResult,
    post_hoc: &FactorialPostHocContext,
    fac_spec: &FactorialAnovaSpec,
    confidence: ConfidenceLevel,
    p_fmt: PValueFormat,
) -> Option<ResultTab> {
    if obs.factor_levels.len() != 2 || obs.factor_levels[0].len() != 2 || obs.factor_levels[1].len() != 2 {
        return None;
    }
    if fac_spec.max_interaction_order < 2
        || (fac_spec.formula.is_some() && !result.terms.iter().any(|t| t.name.contains('\u{00d7}') || t.name.contains(':')))
    {
        return None;
    }
    let [a1, a2] = [obs.factor_levels[0][0].as_str(), obs.factor_levels[0][1].as_str()];
    let [b1, b2] = [obs.factor_levels[1][0].as_str(), obs.factor_levels[1][1].as_str()];
    let sign = if fac_spec.swap_direction { -1.0 } else { 1.0 };
    let direction = if fac_spec.swap_direction {
        format!("({a2} - {a1}) at {b1} minus ({a2} - {a1}) at {b2}")
    } else {
        format!("({a2} - {a1}) at {b2} minus ({a2} - {a1}) at {b1}")
    };
    let pct = confidence.percent();
    let alpha = confidence.alpha();
    let mut tab = TabBuilder::new("interaction-contrast-2x2", "2×2 Interaction Contrast", ResultTabKind::ParametersAndConfidenceIntervals).headers([
        String::from("Direction"),
        String::from("Estimate"),
        String::from("SE"),
        String::from("t"),
        String::from("df"),
        format!("{pct}% CI"),
        String::from("P value"),
        String::from("Note"),
    ]);

    let mut cells: [[Vec<f64>; 2]; 2] = Default::default();
    for (coords, y) in &obs.rows {
        if coords.len() == 2 && coords[0] < 2 && coords[1] < 2 {
            cells[coords[0]][coords[1]].push(*y);
        }
    }
    let counts = [[cells[0][0].len(), cells[0][1].len()], [cells[1][0].len(), cells[1][1].len()]];
    if counts.iter().flatten().any(|&n| n == 0) {
        tab.push_row(
            "Difference of differences",
            [
                text_cell(direction),
                ResultCell::Empty,
                ResultCell::Empty,
                ResultCell::Empty,
                ResultCell::Empty,
                ResultCell::Empty,
                ResultCell::Empty,
                text_cell("Interaction contrast omitted: one or more 2×2 cells are empty (n = 0)."),
            ],
        );
        return Some(tab.build());
    }

    let (est, se_opt, df_opt, note) = match post_hoc {
        FactorialPostHocContext::Reml(m) => {
            let empty_tup = [Vec::new()];
            let w00 = m.avg_design_over(&[], &empty_tup, &[(0, 0), (1, 0)]);
            let w01 = m.avg_design_over(&[], &empty_tup, &[(0, 0), (1, 1)]);
            let w10 = m.avg_design_over(&[], &empty_tup, &[(0, 1), (1, 0)]);
            let w11 = m.avg_design_over(&[], &empty_tup, &[(0, 1), (1, 1)]);
            let sum_pos: Vec<f64> = w11.iter().zip(&w00).map(|(&a, &b)| a + b).collect();
            let sum_neg: Vec<f64> = w10.iter().zip(&w01).map(|(&a, &b)| a + b).collect();
            let (wa, wb) = if fac_spec.swap_direction { (sum_neg, sum_pos) } else { (sum_pos, sum_neg) };
            match m.eval_weight_vecs(&wa, &wb) {
                Ok(Some(c)) => {
                    let se_opt = (c.se.is_finite() && c.se > 0.0).then_some(c.se);
                    let df_opt = (c.df.is_finite() && c.df > 0.0).then_some(c.df);
                    let note = if se_opt.is_none() || df_opt.is_none() {
                        String::from("Undefined (zero residual df or zero residual variance).")
                    } else {
                        match m.df_method {
                            MixedModelDfMethod::KenwardRoger => String::from("Mixed-effects REML interaction contrast (Kenward-Roger df)"),
                            MixedModelDfMethod::Satterthwaite => String::from("Mixed-effects REML interaction contrast (Satterthwaite df)"),
                        }
                    };
                    (c.diff, se_opt, df_opt, note)
                }
                Ok(None) => (f64::NAN, None, None, String::from("Interaction contrast is not estimable under the fitted REML model formula.")),
                Err(_) => (f64::NAN, None, None, String::from("Interaction contrast could not be evaluated under the fitted REML model.")),
            }
        }
        FactorialPostHocContext::RmBalanced(m) if m.design == RepeatedMeasuresDesign::BothFactorsMatched && m.s_count >= 2 => {
            let diffs: Vec<f64> = (0..m.s_count)
                .map(|s| sign * ((m.cell_samples[1][1][s] - m.cell_samples[1][0][s]) - (m.cell_samples[0][1][s] - m.cell_samples[0][0][s])))
                .collect();
            let max_abs = diffs.iter().map(|v| v.abs()).fold(0.0_f64, f64::max);
            let scaled: Vec<f64> = if max_abs.is_finite() && max_abs > 0.0 { diffs.iter().map(|v| v / max_abs).collect() } else { diffs };
            let scale = if max_abs.is_finite() && max_abs > 0.0 { max_abs } else { 1.0 };
            match SummaryMoments::from_slice(&scaled) {
                Ok(dm) => {
                    let df = (m.s_count - 1) as f64;
                    let se_opt = dm.sample_sd().ok().map(|sd| sd * scale / (m.s_count as f64).sqrt()).filter(|se| se.is_finite() && *se > 0.0);
                    (dm.mean * scale, se_opt, Some(df), String::from("Complete 2×2 repeated-measures subject contrast"))
                }
                Err(_) => (f64::NAN, None, None, String::from("Undefined")),
            }
        }
        _ => {
            let mean_of = |v: &[f64]| SummaryMoments::from_slice(v).map(|m| m.mean).unwrap_or(f64::NAN);
            let m00 = mean_of(&cells[0][0]);
            let m01 = mean_of(&cells[0][1]);
            let m10 = mean_of(&cells[1][0]);
            let m11 = mean_of(&cells[1][1]);
            let est = sign * ((m11 - m10) - (m01 - m00));
            let inv_sum = 1.0 / (counts[0][0] as f64) + 1.0 / (counts[0][1] as f64) + 1.0 / (counts[1][0] as f64) + 1.0 / (counts[1][1] as f64);
            let (se_val, df_err) = match post_hoc {
                // Keep variance/SE in scaled space so extreme magnitudes (e.g. 1e-170) never underflow MS to zero.
                FactorialPostHocContext::RmBalanced(m) => {
                    let se =
                        if m.err_ab_ms.is_finite() && m.err_ab_ms > 0.0 { scale_pow2((m.err_ab_ms * inv_sum).sqrt(), m.err_exp) } else { f64::NAN };
                    (se, m.err_ab_df)
                }
                FactorialPostHocContext::Ols(m) => (m.sd_resid * inv_sum.sqrt(), m.df_resid),
                _ => {
                    let (ms_err, df_err) = if fac_spec.has_repeated_measures() && !result.error_strata.is_empty() {
                        let last = &result.error_strata[result.error_strata.len() - 1];
                        (last.ms, last.df)
                    } else {
                        (result.ms_residual, result.df_residual)
                    };
                    let se = if ms_err.is_finite() && ms_err > 0.0 { (ms_err * inv_sum).sqrt() } else { f64::NAN };
                    (se, df_err)
                }
            };
            if df_err <= 0.0 || !se_val.is_finite() || se_val <= 0.0 {
                (est, None, Some(df_err), String::from("Undefined (zero residual df or zero residual variance)."))
            } else {
                (est, Some(se_val), Some(df_err), String::from("t² equals the 2×2 interaction F statistic"))
            }
        }
    };

    let (se_c, t_c, ci_c, p_c, final_note) = match (se_opt, df_opt) {
        (Some(se), Some(df)) if df > 0.0 && est.is_finite() => {
            let t_stat = est / se;
            let p_val = student_t_two_sided_p(t_stat, df).ok();
            let ci = student_t_two_sided_isf(alpha, df).ok().map(|tc| (est - tc * se, est + tc * se));
            (
                num_cell(se),
                num_cell(t_stat),
                ci.map_or(ResultCell::Empty, |(lo, hi)| finite_ci_cell(lo, hi)),
                p_val.map_or(ResultCell::Empty, |p| p_cell_at_alpha(p, p_fmt, alpha)),
                note,
            )
        }
        _ => (
            ResultCell::Empty,
            ResultCell::Empty,
            ResultCell::Empty,
            ResultCell::Empty,
            if note == "t² equals the 2×2 interaction F statistic" {
                String::from("Undefined (zero residual df or zero residual variance).")
            } else {
                note
            },
        ),
    };
    tab.push_row(
        "Difference of differences",
        [text_cell(direction), num_cell(est), se_c, t_c, df_opt.map_or(ResultCell::Empty, num_cell), ci_c, p_c, text_cell(final_note)],
    );
    tab.push_footnote(
        "2×2 interaction contrast (difference of differences) follows Maxwell, Delaney & Kelley (2017, Ch. 7); direction can be reversed in the analysis options.",
    );
    Some(tab.build())
}

#[cfg(test)]
#[path = "descriptives_tests.rs"]
mod tests;
