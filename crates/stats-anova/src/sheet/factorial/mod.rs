//! `ResultSheet` builder for factorial specs: two-way, three-way, repeated-measures two-way,
//! mixed-model REML on incomplete repeated-measures data, and multifactor *N*-way ANOVA.
//!
//! References:
//! - Maxwell, S. E., & Delaney, H. D. (2004). *Designing Experiments and Analyzing Data: A Model
//!   Comparison Perspective* (2nd ed.). Lawrence Erlbaum.
//! - Searle, S. R. (1987). *Linear Models for Unbalanced Data*. Wiley.

mod cells;
mod descriptives;
mod formula;
mod grouped;
mod mv;
mod reml;

use curvebook_doc::{
    AnalysisKind, AnalysisSpec, ChecklistStatus, ComparedCell, ComparisonCell, DataSheet, FactorialAnovaSpec, FactorialComparisonFamilyMode,
    MultiplicityMethod, ObservationAccountingKind, RepeatedMeasuresDesign, ResultCell, ResultSheet, ResultTab, ResultTabKind, SumOfSquaresType,
    TableArchetype,
};

use curvebook_math::ConfidenceLevel;

use crate::effect_sizes::{CONSTANT_RESPONSE_NOTE, constant_response, populate_factorial_partial_eta_cis};
use crate::factorial::{FactorialObservations, finalize_term_p_values};
use crate::posthoc::{FactorialMultiplicityOpts, FactorialPostHocContext, run_factorial_multiplicity_with_options};
use crate::results::FactorialAnovaResult;
use curvebook_stats_core::common::{
    TabBuilder, append_ignored_text_checklist_and_footnote, append_listwise_filtered_checklist_and_footnote, append_small_sample_note,
    append_uncheckable_assumptions, append_zero_variance_groups_warning, checklist_item, constant_sample_value, enforce_summary_mode_matrix,
    init_result_sheet, num_cell, opt_ci_cell, opt_num_cell, p_cell_at_alpha, push_scalar, sanitize_result_sheet_floats, try_resolve_selected_indices,
};
use curvebook_stats_core::error::StatsError;

pub use cells::{
    FactorialCell, factorial_cell_label, factorial_design_cells, factorial_factor_levels, factorial_level_numbering, reference_factors,
    resolve_reference_factor,
};
pub use formula::classical_rm_fits_requested_terms;
use grouped::{GroupedFactorialOutcome, append_spearman_heteroscedasticity, build_consolidated_data_tab, run_grouped_factorial};
use mv::run_multifactor_mv;
pub(crate) use reml::push_reml_df_scalars;

/// Return `true` when any active subject has at least one missing/excluded repeated-measures cell.
pub fn grouped_rm_has_incomplete_subjects(grouped: &curvebook_doc::GroupedTable, selected_cols: &[usize], rm: RepeatedMeasuresDesign) -> bool {
    grouped::grouped_rm_has_incomplete_subjects_impl(grouped, selected_cols, rm)
}

fn build_factorial_main_tab(
    result: &FactorialAnovaResult,
    fac_spec: &FactorialAnovaSpec,
    is_reml_table: bool,
    estimator_note: Option<String>,
    p_fmt: curvebook_doc::PValueFormat,
    confidence: ConfidenceLevel,
    sphericity_terms: Option<&[(Option<f64>, f64)]>,
) -> ResultTab {
    let alpha = confidence.alpha();
    let pct = confidence.percent();
    let tab_title = if fac_spec.three_way { "Three-Way ANOVA" } else { "Factorial ANOVA" };
    let mut main_tab = if is_reml_table {
        let mut tab = TabBuilder::new("factorial-anova", tab_title, ResultTabKind::AnovaTable).headers(["Num df", "Den df", "F", "P value"]);
        for t in &result.terms {
            tab.push_row(
                t.name.clone(),
                [
                    num_cell(t.df),
                    opt_num_cell(t.den_df),
                    opt_num_cell(t.f_statistic),
                    t.p_value.map_or(ResultCell::Empty, |p| p_cell_at_alpha(p, p_fmt, alpha)),
                ],
            );
        }
        let is_non_reml_fallback = estimator_note.as_deref().is_some_and(|n| n.contains("unstructured REML skipped"));
        if is_non_reml_fallback {
            tab.push_footnote(
                "Unstructured REML was skipped due to insufficient subjects or residual df; Wald F statistics use the regularized SPD moment fallback with conservative between-subject denominator degrees of freedom.",
            );
        } else {
            tab.push_footnote(
                "Mixed-effects REML fixed-effects table reports Wald F statistics with per-term Kenward-Roger or Satterthwaite denominator degrees of freedom so each P value equals F(Num df, Den df).",
            );
        }
        tab
    } else {
        let mut headers = vec![String::from("SS"), String::from("df"), String::from("MS"), String::from("F"), String::from("P value")];
        if fac_spec.compute_effect_sizes {
            headers.extend([
                String::from("Partial eta squared"),
                format!("{pct}% CI (partial eta^2)"),
                String::from("Eta squared (total SS, descriptive)"),
            ]);
        }
        let sph_short = sphericity_terms.and(match fac_spec.sphericity_correction {
            curvebook_doc::RmSphericityCorrection::GreenhouseGeisser => Some("G-G"),
            curvebook_doc::RmSphericityCorrection::HuynhFeldt => Some("H-F"),
            curvebook_doc::RmSphericityCorrection::None => None,
        });
        if let Some(short) = sph_short {
            headers.extend([format!("{short} epsilon"), String::from("df1 adj"), String::from("df2 adj")]);
        }
        let mut tab = TabBuilder::new("factorial-anova", tab_title, ResultTabKind::AnovaTable).headers(headers);
        for (idx, t) in result.terms.iter().enumerate() {
            let mut r = vec![
                num_cell(t.ss),
                num_cell(t.df),
                num_cell(t.ms),
                opt_num_cell(t.f_statistic),
                t.p_value.map_or(ResultCell::Empty, |p| p_cell_at_alpha(p, p_fmt, alpha)),
            ];
            if fac_spec.compute_effect_sizes {
                r.push(opt_num_cell(t.partial_eta_squared));
                r.push(opt_ci_cell(t.partial_eta_squared_ci));
                r.push(opt_num_cell(t.eta_squared));
            }
            if sph_short.is_some()
                && let Some(&(eps_opt, den_df)) = sphericity_terms.and_then(|s| s.get(idx))
            {
                if let Some(eps) = eps_opt {
                    r.extend([num_cell(eps), num_cell(t.df * eps), num_cell(den_df * eps)]);
                } else {
                    r.extend([ResultCell::Empty, num_cell(t.df), num_cell(den_df)]);
                }
            }
            tab.push_row(t.name.clone(), r);
        }
        let pad_extra = usize::from(fac_spec.compute_effect_sizes) * 3 + usize::from(sph_short.is_some()) * 3;
        if result.error_strata.is_empty() {
            let mut r_res =
                vec![num_cell(result.ss_residual), num_cell(result.df_residual), num_cell(result.ms_residual), ResultCell::Empty, ResultCell::Empty];
            r_res.extend(std::iter::repeat_n(ResultCell::Empty, pad_extra));
            tab.push_row("Residual", r_res);
        } else {
            for stratum in &result.error_strata {
                let mut r_s = vec![num_cell(stratum.ss), num_cell(stratum.df), num_cell(stratum.ms), ResultCell::Empty, ResultCell::Empty];
                r_s.extend(std::iter::repeat_n(ResultCell::Empty, pad_extra));
                tab.push_row(stratum.name.clone(), r_s);
            }
        }
        let mut r_tot = vec![num_cell(result.ss_total), num_cell(result.df_total), ResultCell::Empty, ResultCell::Empty, ResultCell::Empty];
        r_tot.extend(std::iter::repeat_n(ResultCell::Empty, pad_extra));
        tab.push_row("Total", r_tot);
        if fac_spec.compute_effect_sizes {
            tab.push_footnote(
                "Partial eta squared = SS_effect / (SS_effect + SS_error) carries exact noncentral-F confidence intervals (Steiger 2004); classical eta squared = SS_effect / SS_total is a descriptive supplement.",
            );
        }
        if let Some(short) = sph_short {
            let corr_name = if short == "G-G" { "Greenhouse-Geisser" } else { "Huynh-Feldt (Lecoutre 1991)" };
            tab.push_footnote(format!(
                "{corr_name} sphericity adjustment applied to within-subject terms (Greenhouse & Geisser 1959; Huynh & Feldt 1976): displayed P values use F(df1 adj, df2 adj) with df1 adj = epsilon * df and df2 adj = epsilon * den_df."
            ));
        }
        tab
    };
    if let Some(note) = estimator_note {
        main_tab.push_footnote(note);
    }
    main_tab.build()
}

/// Execute a [`FactorialAnovaSpec`] (Two-way, Three-way `2x2xK`, Repeated-Measures Two-way,
/// Mixed-Effects REML on missing RM data, or Multifactor `N`-way ANOVA).
pub fn run_factorial_anova(sheet: &DataSheet, spec: &AnalysisSpec, fac_spec: &FactorialAnovaSpec) -> Result<ResultSheet, StatsError> {
    enforce_summary_mode_matrix(sheet, &AnalysisKind::FactorialAnova(fac_spec.clone()))?;
    let mut out = init_result_sheet(spec)?;
    let p_fmt = spec.p_value_format;
    let confidence = spec.confidence_level;

    let resolved_kind;
    let fac_spec = if let TableArchetype::MultipleVariables(mv) = &sheet.archetype
        && fac_spec.multiplicity.method != MultiplicityMethod::None
    {
        let current = factorial_level_numbering(mv, fac_spec);
        resolved_kind = curvebook_doc::resolve_level_references(&AnalysisKind::FactorialAnova(fac_spec.clone()), &spec.level_numbering, &current)
            .map_err(|level| StatsError::ReferenceLevelWithoutData { level })?;
        if let AnalysisKind::FactorialAnova(resolved) = &resolved_kind { resolved } else { fac_spec }
    } else {
        fac_spec
    };

    let outcome = match &sheet.archetype {
        TableArchetype::Grouped(grouped) => run_grouped_factorial(grouped, &mut out, &spec.selected_data_sets, fac_spec, p_fmt, confidence.alpha())?,
        TableArchetype::MultipleVariables(mv) => {
            if !spec.selected_data_sets.is_empty() {
                let _ = try_resolve_selected_indices(&spec.selected_data_sets, mv.variables.len())?;
            }
            run_multifactor_mv(mv, &mut out, fac_spec, p_fmt, confidence.alpha())?
        }
        other => return Err(StatsError::IncompatibleTable { analysis: "factorial ANOVA", actual: other.kind() }),
    };
    let GroupedFactorialOutcome {
        mut result,
        observations: obs,
        post_hoc,
        aux_tabs,
        estimator_note,
        factor_source_indices,
        source_factor_radices,
        accounting,
        ignored_non_numeric,
        sphericity_term_adjustments,
    } = outcome;

    if result.terms.iter().any(|t| t.df > 0.0 && t.p_value.is_none()) {
        finalize_term_p_values(&mut result)?;
    }

    let is_reml_table = matches!(post_hoc, FactorialPostHocContext::Reml(_));
    if !is_reml_table {
        let ss_overflowed = !result.ss_total.is_finite()
            || !result.ss_residual.is_finite()
            || !result.ms_residual.is_finite()
            || result.terms.iter().any(|t| !t.ss.is_finite() || !t.ms.is_finite())
            || result.error_strata.iter().any(|s| !s.ss.is_finite() || !s.ms.is_finite());
        if ss_overflowed {
            return Err(StatsError::Math(curvebook_math::MathError::DomainError { name: "sum_of_squares", value: f64::INFINITY }));
        }
    }

    for term in &result.terms {
        if let Some(f) = term.f_statistic {
            push_scalar(&mut out, format!("{}: F", term.name), None, f);
        }
        if let Some(p) = term.p_value {
            push_scalar(&mut out, format!("{}: P", term.name), None, p);
        }
    }
    push_scalar(&mut out, "MS residual", None, result.ms_residual);

    if !is_reml_table && fac_spec.compute_effect_sizes {
        populate_factorial_partial_eta_cis(&mut result, confidence);
    }
    let mut main_tab =
        build_factorial_main_tab(&result, fac_spec, is_reml_table, estimator_note, p_fmt, confidence, sphericity_term_adjustments.as_deref());
    if constant_response(&obs.rows.iter().map(|&(_, y)| y).collect::<Vec<f64>>()).is_some() {
        main_tab.footnotes.push(String::from(CONSTANT_RESPONSE_NOTE));
    }
    out.tabs.push(main_tab);
    out.tabs.extend(aux_tabs);
    let is_summary_only = curvebook_doc::table_is_summary_only(sheet);
    out.tabs.push(descriptives::build_factorial_group_descriptives_tab(sheet, spec, &obs, fac_spec, &factor_source_indices, is_summary_only));
    if let Some(int_tab) = descriptives::build_two_by_two_interaction_contrast_tab(&obs, &result, &post_hoc, fac_spec, confidence, p_fmt) {
        out.tabs.push(int_tab);
    }

    maybe_append_factorial_residuals(&mut out, is_reml_table, &obs.rows, obs.factor_levels.len(), fac_spec, !result.error_strata.is_empty());

    if fac_spec.emit_consolidated_data_tab {
        out.tabs.push(build_consolidated_data_tab(&obs));
    }

    if fac_spec.heteroscedasticity_test {
        append_spearman_heteroscedasticity(&mut out, &obs, &post_hoc, p_fmt, confidence.alpha())?;
    }

    let find_source_pos = |factor: usize, raw_idx: usize| -> Option<usize> {
        if let Some(Some(src_indices)) = factor_source_indices.get(factor) {
            src_indices.iter().position(|&idx| idx == raw_idx)
        } else {
            (raw_idx < obs.factor_levels.get(factor).map_or(0, Vec::len)).then_some(raw_idx)
        }
    };

    // A stored factor whose requested level has no data is an error that names the level; it never
    // moves the comparison to another level or factor.
    let missing_level = |factor: usize, raw_idx: usize, name: &'static str| -> StatsError {
        cells::source_level_name(&sheet.archetype, &spec.selected_data_sets, fac_spec, factor, raw_idx)
            .map_or(StatsError::InvalidParameter { name, value: raw_idx as f64 }, |level| StatsError::ReferenceLevelWithoutData { level })
    };

    let require_comparable_factor = |factor: usize| -> Result<(), StatsError> {
        let levels = obs.factor_levels.get(factor).ok_or(StatsError::InvalidParameter { name: "control_factor", value: factor as f64 })?;
        if levels.len() < 2 {
            return Err(StatsError::InsufficientSampleSize { context: "control factor levels", required: 2, actual: levels.len() });
        }
        Ok(())
    };

    let mut effective_mult = fac_spec.multiplicity.clone();
    let mut effective_control_factor = fac_spec.control_factor;
    match curvebook_stats_core::multiplicity::validate_multiplicity_family_spec(&effective_mult)? {
        curvebook_stats_core::multiplicity::MultiplicityFamilySelection::AllPairs => {}
        curvebook_stats_core::multiplicity::MultiplicityFamilySelection::ControlVsAll(raw_ctrl) => {
            if let Some(target_f) = fac_spec.control_factor {
                require_comparable_factor(target_f)?;
                let pos = find_source_pos(target_f, raw_ctrl).ok_or_else(|| missing_level(target_f, raw_ctrl, "control_column"))?;
                effective_mult = effective_mult.with_control_column(pos);
            } else {
                let (target_f, pos) = (0..obs.factor_levels.len())
                    .find_map(|f| (obs.factor_levels[f].len() >= 2).then(|| find_source_pos(f, raw_ctrl).map(|pos| (f, pos))).flatten())
                    .ok_or(StatsError::InvalidParameter { name: "control_column", value: raw_ctrl as f64 })?;
                effective_mult = effective_mult.with_control_column(pos);
                effective_control_factor = Some(target_f);
            }
        }
        curvebook_stats_core::multiplicity::MultiplicityFamilySelection::SelectedPairs(raw_pairs) => {
            if let Some(target_f) = fac_spec.control_factor {
                require_comparable_factor(target_f)?;
                if let Some(missing) = raw_pairs.iter().flat_map(|&(a, b)| [a, b]).find(|&idx| find_source_pos(target_f, idx).is_none()) {
                    return Err(missing_level(target_f, missing, "selected_pairs"));
                }
                let remapped = curvebook_stats_core::multiplicity::resolve_selected_pair_positions(raw_pairs, |idx| find_source_pos(target_f, idx))?;
                effective_mult = effective_mult.with_selected_pairs(remapped);
            } else {
                let max_idx = raw_pairs.iter().map(|&(a, b)| a.max(b)).max().unwrap_or(0);
                let (target_f, remapped) = (0..obs.factor_levels.len())
                    .find_map(|f| {
                        (obs.factor_levels[f].len() >= 2)
                            .then(|| {
                                curvebook_stats_core::multiplicity::resolve_selected_pair_positions(raw_pairs, |idx| find_source_pos(f, idx))
                                    .ok()
                                    .map(|r| (f, r))
                            })
                            .flatten()
                    })
                    .ok_or(StatsError::InvalidParameter { name: "selected_pairs", value: max_idx as f64 })?;
                effective_mult = effective_mult.with_selected_pairs(remapped);
                effective_control_factor = Some(target_f);
            }
        }
    }

    let effective_preselected_pairs: Vec<(usize, usize)> = if effective_mult.method != MultiplicityMethod::None
        && fac_spec.comparison_family_mode == FactorialComparisonFamilyMode::PreselectedPairs
        && !fac_spec.preselected_pairs.is_empty()
    {
        let mapped = remap_preselected_cell_pairs(
            &fac_spec.preselected_pairs,
            &source_factor_radices,
            &obs.factor_levels,
            &factor_source_indices,
            |factor, idx| missing_level(factor, idx, "preselected_pairs"),
        )?;
        validate_preselected_cells_observed(sheet, spec, fac_spec, &obs, &fac_spec.preselected_pairs, &mapped)?;
        mapped
    } else {
        fac_spec.preselected_pairs.clone()
    };

    let two_way_interaction_p = if obs.factor_levels.len() == 2 && obs.factor_names.len() == 2 {
        let inter_name = format!("{} × {}", obs.factor_names[0], obs.factor_names[1]);
        result.terms.iter().find(|t| t.name == inter_name).and_then(|t| t.p_value)
    } else {
        None
    };

    run_factorial_multiplicity_with_options(
        &mut out,
        &obs,
        &post_hoc,
        &result,
        &FactorialMultiplicityOpts {
            mult_spec: &effective_mult,
            control_factor: effective_control_factor,
            all_pairs_factor: fac_spec.all_pairs_factor,
            family_mode: fac_spec.comparison_family_mode,
            preselected_pairs: &effective_preselected_pairs,
            swap_direction: fac_spec.swap_direction,
            p_fmt,
            confidence,
            two_way_interaction_p,
        },
    )?;

    name_compared_cells(&mut out, &sheet.archetype, &obs, &factor_source_indices, fac_spec);

    out.checklist.push(checklist_item(
        "Cell balance & sums of squares",
        ChecklistStatus::Info,
        Some(if is_reml_table {
            format!("Total N = {}", result.total_n)
        } else {
            format!("Total N = {}, df_resid = {:.1}", result.total_n, result.df_residual)
        }),
        if result.unbalanced {
            match result.ss_type {
                SumOfSquaresType::TypeIII => "Unbalanced cell sizes detected; Type III partial sums of squares (effect coding) used.",
                SumOfSquaresType::TypeI => "Unbalanced design with Type I sequential sums of squares (order-dependent).",
            }
        } else {
            "Balanced cell sizes; Type I and Type III sums of squares coincide."
        },
    ));

    let anova_ctx = if fac_spec.three_way {
        "Three-way ANOVA"
    } else if matches!(sheet.archetype, TableArchetype::MultipleVariables(_)) {
        "Multifactor ANOVA"
    } else {
        "Two-way ANOVA"
    };
    if accounting.kind == ObservationAccountingKind::ListwiseAnova && accounting.rows_omitted() > 0 {
        append_listwise_filtered_checklist_and_footnote(&mut out, anova_ctx, accounting.rows_omitted(), accounting.analyzed);
    }
    append_ignored_text_checklist_and_footnote(&mut out, anova_ctx, &ignored_non_numeric);
    let mut cell_values: std::collections::BTreeMap<&[usize], Vec<f64>> = std::collections::BTreeMap::new();
    for (lvl, y) in &obs.rows {
        cell_values.entry(lvl.as_slice()).or_default().push(*y);
    }
    let mut zero_var_cells = Vec::new();
    for (coords, vals) in &cell_values {
        if let Some(constant) = constant_sample_value(vals) {
            let label = coords
                .iter()
                .enumerate()
                .map(|(f_idx, &lvl)| obs.factor_levels.get(f_idx).and_then(|v| v.get(lvl)).map_or("?", String::as_str))
                .collect::<Vec<_>>()
                .join(" / ");
            zero_var_cells.push((label, vals.len(), constant));
        }
    }
    append_zero_variance_groups_warning(&mut out.checklist, &zero_var_cells);
    let cell_ns: Vec<usize> = cell_values.values().map(Vec::len).collect();
    append_small_sample_note(&mut out.checklist, &cell_ns, "per cell");
    append_uncheckable_assumptions(&mut out.checklist, None);
    out.observation_accounting = Some(accounting);

    sanitize_result_sheet_floats(&mut out)?;
    Ok(out)
}

/// Give each compared cell of a two-way Grouped table its source row and column.
///
/// The post-hoc routines leave positions among the levels with data in `comparison_cells`; other
/// designs have no single table cell per group.
fn name_compared_cells(
    out: &mut ResultSheet,
    archetype: &TableArchetype,
    obs: &FactorialObservations,
    factor_source_indices: &[Option<Vec<usize>>],
    fac_spec: &FactorialAnovaSpec,
) {
    let positions = std::mem::take(&mut out.comparison_cells);
    let [Some(rows), Some(columns)] = factor_source_indices else {
        return;
    };
    if fac_spec.three_way || !matches!(archetype, TableArchetype::Grouped(_)) {
        return;
    }
    let source = |row: usize, column: usize| Some(ComparedCell { row: *rows.get(row)?, column: *columns.get(column)? });
    if fac_spec.comparison_family_mode == FactorialComparisonFamilyMode::Standard {
        out.comparison_cells =
            positions.into_iter().filter_map(|c| Some(ComparisonCell { group: c.group, cell: source(c.cell.row, c.cell.column)? })).collect();
        return;
    }
    let n_columns = obs.factor_levels.get(1).map_or(0, Vec::len);
    let groups: std::collections::BTreeSet<usize> = out.pairwise_comparisons.iter().flat_map(|p| [p.group_a, p.group_b]).collect();
    out.comparison_cells = groups
        .into_iter()
        .filter_map(|group| Some(ComparisonCell { group, cell: source(group.checked_div(n_columns)?, group.checked_rem(n_columns)?)? }))
        .collect();
}

fn remap_preselected_cell_pairs(
    raw_pairs: &[(usize, usize)],
    source_radices: &[usize],
    compacted_levels: &[Vec<String>],
    factor_source_indices: &[Option<Vec<usize>>],
    missing_level: impl Fn(usize, usize) -> StatsError,
) -> Result<Vec<(usize, usize)>, StatsError> {
    let n_factors = compacted_levels.len();
    if source_radices.len() != n_factors {
        return Ok(raw_pairs.to_vec());
    }
    let total_source: usize = source_radices
        .iter()
        .try_fold(1_usize, |acc, &r| acc.checked_mul(r))
        .ok_or(StatsError::InvalidParameter { name: "preselected_pairs", value: f64::INFINITY })?;
    let compacted_radices: Vec<usize> = compacted_levels.iter().map(Vec::len).collect();
    let map_flat = |flat: usize| -> Result<usize, StatsError> {
        if flat >= total_source {
            return Err(StatsError::InvalidParameter { name: "preselected_pairs", value: flat as f64 });
        }
        let mut rem = flat;
        let mut coords = vec![0_usize; n_factors];
        for pos in (0..n_factors).rev() {
            let r = source_radices[pos];
            if r == 0 {
                return Err(StatsError::InvalidParameter { name: "preselected_pairs", value: flat as f64 });
            }
            coords[pos] = rem % r;
            rem /= r;
        }
        let mut mapped_flat = 0_usize;
        for f in 0..n_factors {
            let orig_coord = coords[f];
            let new_coord = if let Some(Some(src_indices)) = factor_source_indices.get(f) {
                src_indices.iter().position(|&idx| idx == orig_coord).ok_or_else(|| missing_level(f, orig_coord))?
            } else if orig_coord < compacted_radices[f] {
                orig_coord
            } else {
                return Err(StatsError::InvalidParameter { name: "preselected_pairs", value: flat as f64 });
            };
            mapped_flat = mapped_flat * compacted_radices[f] + new_coord;
        }
        Ok(mapped_flat)
    };
    let mut out = Vec::with_capacity(raw_pairs.len());
    for &(a, b) in raw_pairs {
        out.push((map_flat(a)?, map_flat(b)?));
    }
    Ok(out)
}

fn validate_preselected_cells_observed(
    sheet: &DataSheet,
    spec: &AnalysisSpec,
    fac_spec: &FactorialAnovaSpec,
    obs: &FactorialObservations,
    raw_pairs: &[(usize, usize)],
    mapped_pairs: &[(usize, usize)],
) -> Result<(), StatsError> {
    let radices: Vec<usize> = obs.factor_levels.iter().map(Vec::len).collect();
    let Some(total) = radices.iter().try_fold(1_usize, |acc, &r| acc.checked_mul(r)) else {
        return Ok(());
    };
    let observed_cells: std::collections::HashSet<&[usize]> = obs.rows.iter().map(|(lvl, _)| lvl.as_slice()).collect();
    let unflatten = |mut flat: usize| -> Option<Vec<usize>> {
        if flat >= total || radices.is_empty() {
            return None;
        }
        let mut coords = vec![0_usize; radices.len()];
        for pos in (0..radices.len()).rev() {
            let r = *radices.get(pos)?;
            if r == 0 {
                return None;
            }
            if let Some(slot) = coords.get_mut(pos) {
                *slot = flat % r;
            }
            flat /= r;
        }
        Some(coords)
    };
    for (&(raw_a, raw_b), &(mapped_a, mapped_b)) in raw_pairs.iter().zip(mapped_pairs) {
        for (raw_flat, mapped_flat) in [(raw_a, mapped_a), (raw_b, mapped_b)] {
            if let Some(coords) = unflatten(mapped_flat)
                && !observed_cells.contains(coords.as_slice())
            {
                let level = cells::factorial_cell_label(&sheet.archetype, &spec.selected_data_sets, fac_spec, &spec.level_numbering, raw_flat)
                    .unwrap_or_else(|| {
                        coords
                            .iter()
                            .enumerate()
                            .map(|(f, &lvl)| obs.factor_levels.get(f).and_then(|v| v.get(lvl)).map_or("?", String::as_str))
                            .collect::<Vec<_>>()
                            .join(" : ")
                    });
                return Err(StatsError::ReferenceLevelWithoutData { level });
            }
        }
    }
    Ok(())
}

fn maybe_append_factorial_residuals(
    out: &mut ResultSheet,
    is_reml_table: bool,
    obs_rows: &[(Vec<usize>, f64)],
    num_factors: usize,
    fac_spec: &FactorialAnovaSpec,
    has_error_strata: bool,
) {
    if is_reml_table
        || obs_rows.is_empty()
        || fac_spec.has_repeated_measures()
        || has_error_strata
        || fac_spec.formula.is_some()
        || fac_spec.max_interaction_order < num_factors
    {
        return;
    }
    append_factorial_residuals(out, obs_rows, fac_spec.three_way);
}

fn append_factorial_residuals(out: &mut ResultSheet, obs_rows: &[(Vec<usize>, f64)], three_way: bool) {
    let mut cell_sums: std::collections::HashMap<&[usize], (f64, usize)> = std::collections::HashMap::new();
    for (coords, y) in obs_rows {
        let entry = cell_sums.entry(coords.as_slice()).or_insert((0.0, 0));
        entry.0 += *y;
        entry.1 += 1;
    }
    let mut obs_v = Vec::with_capacity(obs_rows.len());
    let mut pred_v = Vec::with_capacity(obs_rows.len());
    let mut res_v = Vec::with_capacity(obs_rows.len());
    let mut ord_v = Vec::with_capacity(obs_rows.len());
    for (idx, (coords, y)) in obs_rows.iter().enumerate() {
        let (s, cnt) = cell_sums.get(coords.as_slice()).copied().unwrap_or((0.0, 1));
        let mean = s / (cnt.max(1) as f64);
        obs_v.push(*y);
        pred_v.push(mean);
        res_v.push(*y - mean);
        ord_v.push(idx + 1);
    }
    if let Ok(rows) = curvebook_stats_core::residuals::build_residual_diagnostic_rows(&obs_v, &pred_v, &res_v, &ord_v) {
        let fac_label = if three_way { "Three-way factorial ANOVA" } else { "Factorial ANOVA" };
        let def = curvebook_doc::ResidualDefinition::new(curvebook_doc::ResidualKind::PooledRaw, fac_label).with_qq_reference_line_for_n(rows.len());
        out.tabs.push(curvebook_stats_core::residuals::build_residuals_result_tab("factorial-residuals", "Factorial ANOVA Residuals", &def, &rows));
        out.residual_definition = Some(def);
    }
}
