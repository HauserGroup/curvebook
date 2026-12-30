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

use curvebook_doc::{
    AnalysisSpec, DataSheet, FactorialAnovaSpec, PValueFormat, RepeatedMeasuresDesign, ResultCell, ResultTab, ResultTabKind, TableArchetype,
};
use curvebook_math::ConfidenceLevel;
use curvebook_math::dist::{student_t_two_sided_isf, student_t_two_sided_p};
use curvebook_math::sum::SummaryMoments;
use curvebook_stats_core::common::{TabBuilder, count_cell, finite_ci_cell, num_cell, p_cell_at_alpha, quantile_type6_sorted, text_cell};

use crate::factorial::FactorialObservations;
use crate::posthoc::FactorialPostHocContext;
use crate::results::FactorialAnovaResult;

/// Build the automatic `Group Descriptives` tab (`SC-A1.2`) preserving every factor's real name
/// and separating descriptive cell counts (including empty / missing / excluded cells) from fitted
/// model membership (`obs.rows`).
pub(super) fn build_factorial_group_descriptives_tab(
    sheet: &DataSheet,
    spec: &AnalysisSpec,
    obs: &FactorialObservations,
    fac_spec: &FactorialAnovaSpec,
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
        String::from("Missing / excluded"),
        String::from("n (fitted)"),
        String::from("Mean"),
        String::from("SD (data spread)"),
        String::from("Median"),
    ]);

    let mut fitted_by_cell: BTreeMap<Vec<usize>, Vec<f64>> = BTreeMap::new();
    for (coords, y) in &obs.rows {
        fitted_by_cell.entry(coords.clone()).or_default().push(*y);
    }

    // Track per-cell raw observations + missing/excluded counts when source is a two-way GroupedTable.
    let mut raw_rows: Vec<(Vec<String>, Vec<f64>, usize, usize)> = Vec::new();
    if !fac_spec.three_way
        && obs.factor_names.len() == 2
        && let TableArchetype::Grouped(grouped) = &sheet.archetype
    {
        let selected: Vec<usize> = if spec.selected_data_sets.is_empty() {
            (0..grouped.data_sets.len()).collect()
        } else {
            spec.selected_data_sets.iter().copied().filter(|&c| c < grouped.data_sets.len()).collect()
        };
        let row_names: Vec<String> = (0..grouped.row_count())
            .map(|r| grouped.row_titles.get(r).filter(|s| !s.trim().is_empty()).cloned().unwrap_or_else(|| format!("Row {}", r + 1)))
            .collect();
        for (r, r_name) in row_names.iter().enumerate() {
            for &c in &selected {
                let ds = &grouped.data_sets[c];
                let c_name = if ds.title.trim().is_empty() { format!("Column {}", c + 1) } else { ds.title.trim().to_owned() };
                let mut vals = Vec::new();
                let mut missing_excl = 0_usize;
                if let Some(cell_row) = ds.cells.get(r) {
                    for cell in cell_row {
                        if let Some(v) = cell.active_number()
                            && v.is_finite()
                        {
                            vals.push(v);
                        } else {
                            missing_excl += 1;
                        }
                    }
                }
                let fitted_n = obs.factor_levels[0]
                    .iter()
                    .position(|l| l == r_name)
                    .zip(obs.factor_levels[1].iter().position(|l| l == &c_name))
                    .and_then(|(ri, ci)| fitted_by_cell.get(&vec![ri, ci]))
                    .map_or(0, Vec::len);
                raw_rows.push((vec![r_name.clone(), c_name], vals, missing_excl, fitted_n));
            }
        }
    } else {
        for (coords, vals) in &fitted_by_cell {
            let names: Vec<String> = coords
                .iter()
                .enumerate()
                .map(|(f, &lvl)| obs.factor_levels.get(f).and_then(|v| v.get(lvl)).cloned().unwrap_or_else(|| format!("{}", lvl + 1)))
                .collect();
            raw_rows.push((names, vals.clone(), 0, vals.len()));
        }
    }

    let mut has_empty = false;
    let mut has_single = false;
    let mut desc_fitted_differ = false;
    let mut tab = TabBuilder::new("group-descriptives", "Group Descriptives", ResultTabKind::DescriptiveSummary).headers(headers);

    for (idx, (level_names, vals, missing_excl, fitted_n)) in raw_rows.into_iter().enumerate() {
        let n = vals.len();
        if n != fitted_n {
            desc_fitted_differ = true;
        }
        let mut row: Vec<ResultCell> = level_names.into_iter().map(text_cell).collect();
        row.push(count_cell(n));
        row.push(count_cell(missing_excl));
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
    is_reml_table: bool,
    confidence: ConfidenceLevel,
    p_fmt: PValueFormat,
) -> Option<ResultTab> {
    if obs.factor_levels.len() != 2 || obs.factor_levels[0].len() != 2 || obs.factor_levels[1].len() != 2 || is_reml_table {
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
        FactorialPostHocContext::RmBalanced(m) if m.design == RepeatedMeasuresDesign::BothFactorsMatched && m.s_count >= 2 => {
            let diffs: Vec<f64> = (0..m.s_count)
                .map(|s| sign * ((m.cell_samples[1][1][s] - m.cell_samples[1][0][s]) - (m.cell_samples[0][1][s] - m.cell_samples[0][0][s])))
                .collect();
            match SummaryMoments::from_slice(&diffs) {
                Ok(dm) => {
                    let df = (m.s_count - 1) as f64;
                    let se_opt = dm.sample_sd().ok().map(|sd| sd / (m.s_count as f64).sqrt()).filter(|se| se.is_finite() && *se > 0.0);
                    (dm.mean, se_opt, Some(df), String::from("Complete 2×2 repeated-measures subject contrast"))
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
            let (ms_err, df_err) = if fac_spec.has_repeated_measures() && !result.error_strata.is_empty() {
                let last = &result.error_strata[result.error_strata.len() - 1];
                (last.ms, last.df)
            } else {
                (result.ms_residual, result.df_residual)
            };
            if df_err <= 0.0 || !ms_err.is_finite() || ms_err <= 0.0 {
                (est, None, Some(df_err), String::from("Undefined (zero residual df or zero residual variance)."))
            } else {
                let inv_sum = 1.0 / (counts[0][0] as f64) + 1.0 / (counts[0][1] as f64) + 1.0 / (counts[1][0] as f64) + 1.0 / (counts[1][1] as f64);
                let se = (ms_err * inv_sum).sqrt();
                (est, (se.is_finite() && se > 0.0).then_some(se), Some(df_err), String::from("t² equals the 2×2 interaction F statistic"))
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
        "2×2 interaction contrast (difference of differences) follows Maxwell, Delaney & Kelley (2017, Ch. 7); flip direction using swap_direction.",
    );
    Some(tab.build())
}

#[cfg(test)]
mod tests {
    use crate::run_factorial_anova;
    use curvebook_doc::{
        AnalysisKind, AnalysisSpec, Cell, CiBound, DataSheet, FactorialAnovaSpec, GroupedTable, RepeatedMeasuresDesign, ResultCell, SheetId,
        SubcolumnMode, TableArchetype,
    };

    fn cell_f(c: &ResultCell) -> f64 {
        match *c {
            ResultCell::Number { value, .. } => value,
            ResultCell::PValue { raw, .. } => raw,
            _ => f64::NAN,
        }
    }

    fn cell_i(c: &ResultCell) -> i64 {
        match *c {
            ResultCell::Integer(n) => n,
            _ => -1,
        }
    }

    #[test]
    fn sc_a1_1_and_sc_a1_2_factorial_descriptives_and_2x2_interaction_oracle() -> Result<(), Box<dyn std::error::Error>> {
        // 1. Unbalanced 2x2 between-subjects (3, 4, 4, 3) with one extra excluded cell in (A2, B2).
        let mut g = GroupedTable::new(SubcolumnMode::RawReplicates(4), 2, 2)?;
        g.row_factor_title = String::from("Drug");
        g.column_factor_title = String::from("Time");
        g.row_titles = vec![String::from("Ctrl"), String::from("Trt")];
        g.data_sets[0].title = String::from("T0");
        g.data_sets[1].title = String::from("T1");
        let vals: [[&[f64]; 2]; 2] = [[&[10.0, 11.0, 9.5], &[14.0, 15.2, 13.8, 14.5]], [&[12.0, 13.1, 11.8, 12.5], &[22.0, 23.5, 21.8]]];
        for (r, row_vals) in vals.iter().enumerate() {
            for (c, slice) in row_vals.iter().enumerate() {
                for (s, &v) in slice.iter().enumerate() {
                    g.data_sets[c].cells[r][s] = Cell::number(v);
                }
            }
        }
        // User-excluded outlier in (Trt, T1, subcol 3).
        g.data_sets[1].cells[1][3] = Cell::number(999.0);
        g.data_sets[1].cells[1][3].excluded = true;
        let sh = DataSheet::new(SheetId::new("f-22"), "Fac2x2", TableArchetype::Grouped(g))?;
        let spec = AnalysisSpec::new(SheetId::new("r-f22"), sh.id.clone(), AnalysisKind::FactorialAnova(FactorialAnovaSpec::default()))?;
        let rs = run_factorial_anova(&sh, &spec, &FactorialAnovaSpec::default())?;

        let gd = rs.tabs.iter().find(|t| t.id == "group-descriptives").ok_or("missing group-descriptives")?;
        assert_eq!(&gd.column_headers[..2], &["Drug", "Time"]);
        assert_eq!(gd.rows.len(), 4);
        assert_eq!(cell_i(&gd.rows[3][2]), 3); // descriptive n
        assert_eq!(cell_i(&gd.rows[3][3]), 1); // missing/excluded
        assert_eq!(cell_i(&gd.rows[3][4]), 3); // fitted n

        let ic = rs.tabs.iter().find(|t| t.id == "interaction-contrast-2x2").ok_or("missing interaction-contrast-2x2")?;
        // oracle: exact closed-form unbalanced 2x2 interaction verified against R 4.x lm(y ~ a * b), Maxwell et al. (2017) Ch. 7
        assert!((cell_f(&ic.rows[0][1]) - 5.875).abs() < 1e-10);
        assert!((cell_f(&ic.rows[0][2]) - 0.769153575187).abs() < 1e-10);
        assert!((cell_f(&ic.rows[0][3]) - 7.638266517288).abs() < 1e-9);
        assert!((cell_f(&ic.rows[0][4]) - 10.0).abs() < 1e-12);
        match ic.rows[0][5] {
            ResultCell::ConfidenceInterval { lower: CiBound::Finite(lo), upper: CiBound::Finite(hi) } => {
                // oracle: exact Student-t CI verified against R 4.x confint(lm(y ~ a * b)), Maxwell et al. (2017) Ch. 7
                assert!((lo - 4.161219035983).abs() < 1e-9, "lo={lo}");
                assert!((hi - 7.588780964017).abs() < 1e-9, "hi={hi}");
            }
            ref other => return Err(format!("expected finite CI, got {other:?}").into()),
        }
        assert!((cell_f(&ic.rows[0][6]) - 1.761776747474e-5).abs() < 1e-9);

        // Reversed direction flips sign & CI while preserving two-sided P.
        let rev_cfg = FactorialAnovaSpec { swap_direction: true, ..Default::default() };
        let spec_rev = AnalysisSpec::new(SheetId::new("r-f22-rev"), sh.id.clone(), AnalysisKind::FactorialAnova(rev_cfg.clone()))?;
        let rs_rev = run_factorial_anova(&sh, &spec_rev, &rev_cfg)?;
        let ic_rev = rs_rev.tabs.iter().find(|t| t.id == "interaction-contrast-2x2").ok_or("missing reversed interaction")?;
        assert!((cell_f(&ic_rev.rows[0][1]) + 5.875).abs() < 1e-10);
        assert!((cell_f(&ic_rev.rows[0][6]) - 1.761776747474e-5).abs() < 1e-9);

        // 2. Complete 2x2 BothFactorsMatched RM (5 subjects) verified against R 4.x t.test(d).
        let mut g_rm = GroupedTable::new(SubcolumnMode::RawReplicates(5), 2, 2)?;
        g_rm.row_factor_title = String::from("Drug");
        g_rm.column_factor_title = String::from("Time");
        let rm_vals =
            [[[10.0, 11.2, 9.8, 10.5, 11.0], [13.0, 14.0, 12.5, 13.2, 14.1]], [[12.0, 12.8, 11.5, 12.2, 12.9], [20.0, 22.1, 19.2, 20.8, 21.5]]];
        for (r, rv) in rm_vals.iter().enumerate() {
            for (c, sv) in rv.iter().enumerate() {
                for (s, &v) in sv.iter().enumerate() {
                    g_rm.data_sets[c].cells[r][s] = Cell::number(v);
                }
            }
        }
        let sh_rm = DataSheet::new(SheetId::new("rm-22"), "Rm2x2", TableArchetype::Grouped(g_rm))?;
        let rm_cfg = FactorialAnovaSpec { repeated_measures: RepeatedMeasuresDesign::BothFactorsMatched, ..Default::default() };
        let spec_rm = AnalysisSpec::new(SheetId::new("r-rm22"), sh_rm.id.clone(), AnalysisKind::FactorialAnova(rm_cfg.clone()))?;
        let rs_rm = run_factorial_anova(&sh_rm, &spec_rm, &rm_cfg)?;
        let ic_rm = rs_rm.tabs.iter().find(|t| t.id == "interaction-contrast-2x2").ok_or("missing RM interaction")?;
        // oracle: exact paired difference-of-differences t-test verified against R 4.x t.test(d), Maxwell et al. (2017) Ch. 11
        assert!((cell_f(&ic_rm.rows[0][1]) - 5.58).abs() < 1e-10);
        assert!((cell_f(&ic_rm.rows[0][2]) - 0.285306852354).abs() < 1e-10);
        assert!((cell_f(&ic_rm.rows[0][3]) - 19.557889878795).abs() < 1e-9);
        assert!((cell_f(&ic_rm.rows[0][4]) - 4.0).abs() < 1e-12);
        assert!((cell_f(&ic_rm.rows[0][6]) - 4.030247806822e-5).abs() < 1e-9);

        // 3. Empty cell (n = 0) and single-obs cell (n = 1) omit SD / interaction cleanly with notes.
        let mut g_miss = GroupedTable::new(SubcolumnMode::RawReplicates(2), 2, 2)?;
        g_miss.row_factor_title = String::from("Dose");
        g_miss.column_factor_title = String::from("Genotype");
        g_miss.data_sets[0].cells[0][0] = Cell::number(1.0);
        g_miss.data_sets[0].cells[0][1] = Cell::number(3.0);
        g_miss.data_sets[1].cells[0][0] = Cell::number(5.0); // n = 1 -> SD omitted
        g_miss.data_sets[0].cells[1][0] = Cell::number(2.0);
        g_miss.data_sets[0].cells[1][1] = Cell::number(4.0);
        // (1, 1) left completely empty (n = 0).
        let sh_m = DataSheet::new(SheetId::new("miss-22"), "Miss2x2", TableArchetype::Grouped(g_miss))?;
        let spec_m = AnalysisSpec::new(SheetId::new("r-m22"), sh_m.id.clone(), AnalysisKind::FactorialAnova(FactorialAnovaSpec::default()))?;
        let rs_m = run_factorial_anova(&sh_m, &spec_m, &FactorialAnovaSpec::default())?;
        let gd_m = rs_m.tabs.iter().find(|t| t.id == "group-descriptives").ok_or("missing miss descriptives")?;
        assert_eq!(cell_i(&gd_m.rows[3][2]), 0);
        assert!(matches!(gd_m.rows[1][6], ResultCell::Empty)); // SD omitted for n=1
        assert!(gd_m.footnotes.iter().any(|f| f.contains("n = 0")));
        assert!(gd_m.footnotes.iter().any(|f| f.contains("n < 2")));
        let ic_m = rs_m.tabs.iter().find(|t| t.id == "interaction-contrast-2x2").ok_or("missing miss interaction")?;
        assert!(matches!(ic_m.rows[0][1], ResultCell::Empty));
        assert!(matches!(ic_m.rows[0][7], ResultCell::Text(ref s) if s.contains("empty")));
        Ok(())
    }
}
