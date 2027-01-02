//! Observation accounting, sample-size summaries, and exclusion audit reporting.

use curvebook_chart::{infer_nested_replicate_noun, infer_nested_unit_noun, nested_graph_unit_summary, pluralize_nested_noun};
use curvebook_doc::{
    AnalysisKind, AnalysisSpec, Cell, DataSetColumn, DataSheet, ObservationAccounting, ObservationAccountingKind, PairedObservationAccounting,
    ProjectDocument, ResultSheet, SubcolumnMode, TableArchetype,
};

use super::{ReportBlock, TextRun, bullet_kv, column_title_at, format_exact_float, passing_bablok_column_title, plain};

pub(super) fn build_manuscript_sample_size_paragraph(doc: &ProjectDocument, res: &ResultSheet, source_ds: Option<&DataSheet>) -> Option<ReportBlock> {
    let mut sentences = Vec::new();
    let paired_accounting = res.paired_observation_accounting();
    let obs_accounting = res.observation_accounting();
    if let Some(acc) = &paired_accounting {
        sentences.push(paired_observations_sentence(acc));
    } else {
        if let Some(ds) = source_ds
            && let Some(summary) = describe_manuscript_sample_sizes(ds, res)
        {
            sentences.push(summary);
        }
        if let Some(acc) = obs_accounting {
            sentences.push(observation_accounting_sentence(acc));
        }
    }

    if let Some(ds) = source_ds
        && let TableArchetype::Nested(nested) = &ds.archetype
        && let Some(graph) = doc.graph_sheets.iter().find(|g| g.spec.primary_source_sheet_id == ds.id)
        && let Some(line) = nested_graph_unit_summary(graph, nested)
    {
        sentences.push(format!("Nested graph summary: {line}."));
    }

    if let Some(ds) = source_ds {
        let (excluded_count, documented_count) = resolve_exclusion_counts(ds, res);
        if excluded_count == 0 {
            if paired_accounting.is_none() {
                sentences.push(String::from("No observations were manually excluded prior to analysis."));
            }
        } else {
            if documented_count > 0 {
                sentences.push(format!(
                    "{excluded_count} observation(s) were manually excluded prior to analysis ({documented_count} with documented justification)."
                ));
            } else {
                sentences.push(format!("{excluded_count} observation(s) were manually excluded prior to analysis."));
            }
            sentences.push(format_exclusion_reasons_sentence(ds, res));
        }
    }

    if sentences.is_empty() { None } else { Some(ReportBlock::Paragraph(vec![plain(sentences.join(" "))])) }
}

fn format_nonzero_reasons(items: &[(usize, &str)]) -> String {
    items.iter().filter(|(n, _)| *n > 0).map(|(n, why)| format!("{n} {why}")).collect::<Vec<_>>().join(", ")
}

fn format_paired_omission_reasons(acc: &PairedObservationAccounting) -> String {
    format_nonzero_reasons(&[
        (acc.omitted_missing_partner, "missing a partner value"),
        (acc.omitted_excluded, "containing an excluded cell"),
        (acc.omitted_non_numeric, "containing a non-numeric cell"),
    ])
}

fn paired_observations_sentence(acc: &PairedObservationAccounting) -> String {
    let pairs = acc.pairs_analyzed;
    let omitted = acc.rows_omitted();
    if omitted == 0 {
        format!("Complete-case pairing analyzed {pairs} complete pair(s) with no omitted rows.")
    } else {
        format!("Complete-case pairing analyzed {pairs} complete pair(s); {omitted} row(s) were omitted ({}).", format_paired_omission_reasons(acc))
    }
}

fn format_observation_omission_reasons(acc: &ObservationAccounting) -> String {
    format_nonzero_reasons(&[
        (acc.omitted_missing, "missing a required value"),
        (acc.omitted_excluded, "containing an excluded cell"),
        (acc.omitted_non_numeric, "containing a non-numeric cell"),
        (acc.omitted_invalid, "with an excluded or invalid domain value"),
        (acc.omitted_out_of_range, "outside configured X/Y range bounds"),
    ])
}

fn observation_accounting_detail(acc: &ObservationAccounting) -> String {
    let analyzed = acc.analyzed;
    let omitted = acc.rows_omitted();
    let non_num_suffix =
        if acc.ignored_non_numeric_cells > 0 { format!(" {} non-numeric cell(s) ignored.", acc.ignored_non_numeric_cells) } else { String::new() };
    if acc.kind == ObservationAccountingKind::MixedEffectsAnova {
        return format!("{analyzed} active observation(s) analyzed by mixed-effects REML (no listwise subject deletion).{non_num_suffix}");
    }
    if acc.kind == ObservationAccountingKind::Unpaired && omitted == 0 {
        return if acc.ignored_non_numeric_cells == 0 {
            format!("{analyzed} active numeric observation(s) analyzed; 0 non-numeric cells ignored.")
        } else {
            format!("{analyzed} active numeric observation(s) analyzed; {} non-numeric cell(s) ignored.", acc.ignored_non_numeric_cells)
        };
    }
    let (head, omit_label) = match acc.kind {
        ObservationAccountingKind::Paired => (format!("{analyzed} complete pair(s) analyzed"), "row(s) omitted by complete-case pairing"),
        ObservationAccountingKind::ListwiseAnova => (format!("{analyzed} complete row(s)/block(s) analyzed"), "row(s) omitted by listwise filtering"),
        ObservationAccountingKind::Regression => (format!("{analyzed} observation(s) analyzed"), "row(s)/observation(s) omitted"),
        ObservationAccountingKind::Survival => (
            if let (Some(ev), Some(cens)) = (acc.events, acc.censored) {
                format!("{analyzed} subject(s) analyzed ({ev} event(s), {cens} censored)")
            } else {
                format!("{analyzed} subject(s) analyzed")
            },
            "row(s) omitted",
        ),
        ObservationAccountingKind::Unpaired => (format!("{analyzed} active numeric observation(s) analyzed"), "row(s) omitted"),
        ObservationAccountingKind::MixedEffectsAnova => (String::new(), ""),
    };
    if omitted == 0 {
        format!("{head}; no rows omitted.{non_num_suffix}")
    } else {
        format!("{head}; {omitted} {omit_label} ({}).{non_num_suffix}", format_observation_omission_reasons(acc))
    }
}

fn observation_accounting_sentence(acc: &ObservationAccounting) -> String {
    format!("Observation accounting: {}", observation_accounting_detail(acc))
}

fn count_row_observations(row: &[Cell], mode: SubcolumnMode) -> usize {
    match mode {
        SubcolumnMode::MeanSdN | SubcolumnMode::MeanSemN | SubcolumnMode::MeanCvN => {
            if row.first().and_then(Cell::active_number).is_none() {
                return 0;
            }
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            row.get(2).and_then(Cell::active_number).filter(|v| *v >= 1.0 && *v <= 1e9).map_or(1, |v| v.round() as usize)
        }
        SubcolumnMode::MeanSd | SubcolumnMode::MeanSem | SubcolumnMode::MeanLowHigh | SubcolumnMode::UpperLowerLimits | SubcolumnMode::MedianIqr => {
            usize::from(row.first().and_then(Cell::active_number).is_some())
        }
        SubcolumnMode::Single | SubcolumnMode::RawReplicates(_) => row.iter().filter(|c| c.active_number().is_some()).count(),
    }
}

fn count_column_observations(col: &DataSetColumn, mode: SubcolumnMode) -> usize {
    col.cells.iter().fold(0_usize, |acc, row| acc.saturating_add(count_row_observations(row, mode)))
}

fn join_items_prose(parts: &[String]) -> String {
    match parts {
        [a, b] => format!("{a} and {b}"),
        _ => parts.join(", "),
    }
}

fn format_named_sample_counts(noun: &str, unit: &str, items: &[(String, usize)]) -> Option<String> {
    if items.is_empty() {
        return None;
    }
    let total: usize = items.iter().map(|(_, n)| *n).sum();
    if total == 0 {
        return None;
    }
    if items.len() <= 6 {
        let parts: Vec<String> = items.iter().map(|(label, n)| format!("{label} (n = {n})")).collect();
        Some(format!("{noun} comprised {}.", join_items_prose(&parts)))
    } else {
        let min_n = items.iter().map(|(_, n)| *n).min().unwrap_or(0);
        let max_n = items.iter().map(|(_, n)| *n).max().unwrap_or(0);
        Some(format!("The analysis spanned {} {unit} (N = {total} observations; range n = {min_n} to {max_n}).", items.len()))
    }
}

fn selected_indices(total: usize, selected: &[usize]) -> Vec<usize> {
    if selected.is_empty() { (0..total).collect() } else { selected.iter().copied().filter(|&i| i < total).collect() }
}

fn mv_numeric_response_indices(mv: &curvebook_doc::MultipleVariablesTable, limit: usize) -> Vec<usize> {
    mv.variables
        .iter()
        .enumerate()
        .filter(|(_, v)| !matches!(v.role, curvebook_doc::VariableRole::Categorical | curvebook_doc::VariableRole::Label))
        .map(|(i, _)| i)
        .take(limit)
        .collect()
}

fn dedup_in_bounds(indices: &[usize], total: usize) -> Vec<usize> {
    let mut out = Vec::with_capacity(indices.len());
    for &idx in indices {
        if idx < total && !out.contains(&idx) {
            out.push(idx);
        }
    }
    out
}

/// Return the effective column indices analyzed by `spec` on `ds`.
///
/// Subset-column analyses (`TwoGroupComparison`, `RocCurve`, `MultipleRowTTests`, `BlandAltman`,
/// and `PValueStack { column: Some(c) }`) execute on a strict subset of table columns even when
/// `selected_data_sets` is empty, so both Study Context and manuscript sample-size summaries
/// report only the analyzed column(s).
fn xy_multivariate_raw_columns(spec: &AnalysisSpec, mv: &curvebook_doc::MultivariateSpec, xy_y_count: usize) -> Vec<usize> {
    let raw_total = 1 + xy_y_count;
    let mut raw = Vec::new();
    match mv {
        curvebook_doc::MultivariateSpec::Pca { pcr_outcome_column: Some(outcome), .. } => {
            if spec.selected_data_sets.is_empty() {
                raw.extend(0..raw_total);
            } else {
                raw.extend(spec.selected_data_sets.iter().copied());
                raw.push(*outcome);
            }
        }
        curvebook_doc::MultivariateSpec::MultipleImputation { response_column, predictor_columns, .. }
            if response_column.is_some() || !predictor_columns.is_empty() =>
        {
            if let Some(resp) = *response_column {
                raw.push(resp);
            }
            raw.extend(predictor_columns.iter().copied());
            if !spec.selected_data_sets.is_empty() {
                raw.extend(spec.selected_data_sets.iter().copied());
            } else if response_column.is_some() && predictor_columns.is_empty() {
                raw.extend(0..raw_total);
            }
        }
        _ => {
            return selected_indices(raw_total, &spec.selected_data_sets);
        }
    }
    dedup_in_bounds(&raw, raw_total)
}

pub(super) fn effective_analyzed_column_indices(ds: &DataSheet, spec: &AnalysisSpec) -> Vec<usize> {
    let total = ds.archetype.column_count();
    match &spec.kind {
        AnalysisKind::TwoGroupComparison(tg) if tg.method.is_one_sample() => match &ds.archetype {
            TableArchetype::Column(t) if spec.selected_data_sets.is_empty() => {
                return if t.data_sets.is_empty() { Vec::new() } else { vec![0] };
            }
            TableArchetype::MultipleVariables(mv) => {
                if let Some(r_col) = tg.mv_response_column {
                    return if r_col < mv.variables.len() { vec![r_col] } else { Vec::new() };
                }
                if spec.selected_data_sets.is_empty() {
                    return mv_numeric_response_indices(mv, 1);
                }
            }
            _ => {}
        },
        AnalysisKind::TwoGroupComparison(tg) => match &ds.archetype {
            TableArchetype::Column(t) if spec.selected_data_sets.is_empty() => {
                return (0..t.data_sets.len().min(2)).collect();
            }
            TableArchetype::MultipleVariables(mv) => {
                if let (Some(g), Some(r)) = (tg.mv_group_column, tg.mv_response_column) {
                    return dedup_in_bounds(&[g, r], mv.variables.len());
                }
                if spec.selected_data_sets.is_empty()
                    && tg.mv_group_column.is_none()
                    && tg.mv_response_column.is_none()
                    && !mv.variables.iter().any(|v| v.role == curvebook_doc::VariableRole::Categorical)
                {
                    return mv_numeric_response_indices(mv, 2);
                }
            }
            _ => {}
        },
        AnalysisKind::RocCurve(_) if spec.selected_data_sets.is_empty() => match &ds.archetype {
            TableArchetype::Column(t) => return (0..t.data_sets.len().min(2)).collect(),
            TableArchetype::MultipleVariables(mv) => return mv_numeric_response_indices(mv, 2),
            _ => {}
        },
        AnalysisKind::MultipleRowTTests(_) if spec.selected_data_sets.is_empty() => {
            if matches!(&ds.archetype, TableArchetype::Grouped(_) | TableArchetype::Xy(_)) {
                return (0..total.min(2)).collect();
            }
        }
        AnalysisKind::BlandAltman(ba) => match &ds.archetype {
            TableArchetype::Xy(xy) if ba.xy_compare_x_vs_y.unwrap_or(xy.data_sets.len() == 1) => {
                let y_col = ba.effective_xy_y_column();
                return if y_col < total { vec![y_col] } else { Vec::new() };
            }
            TableArchetype::Column(_) | TableArchetype::MultipleVariables(_) | TableArchetype::Xy(_) => {
                return dedup_in_bounds(&[ba.column_a, ba.column_b], total);
            }
            _ => {}
        },
        AnalysisKind::GeneralizedLinearModel(s) if matches!(&ds.archetype, TableArchetype::Xy(_)) => {
            let y_idx = match spec.selected_data_sets.as_slice() {
                [sel] if s.response_column == 0 || s.response_column == *sel => *sel,
                _ => s.response_column,
            };
            return (y_idx < total).then_some(y_idx).into_iter().collect();
        }
        AnalysisKind::NonlinearRegression(nl)
            if matches!(&ds.archetype, TableArchetype::MultipleVariables(_)) && curvebook_doc::nl_selected_data_sets_are_curves(nl) =>
        {
            let cols: Vec<usize> =
                nl.mv_x_columns.iter().copied().chain(nl.effective_mv_y_columns()).chain(nl.mv_group_columns.iter().copied()).collect();
            return dedup_in_bounds(&cols, total);
        }
        AnalysisKind::Multivariate(mv) => {
            if let TableArchetype::Xy(xy) = &ds.archetype {
                return xy_multivariate_raw_columns(spec, mv, xy.data_sets.len());
            }
        }
        AnalysisKind::PValueStack(ps) => {
            if let Some(col) = ps.column {
                return if col < total { vec![col] } else { Vec::new() };
            }
        }
        _ => {}
    }
    selected_indices(total, &spec.selected_data_sets)
}

fn describe_xy_sample_sizes(ds: &DataSheet, t: &curvebook_doc::XyTable, spec: &AnalysisSpec, selected: &[usize]) -> Option<String> {
    if matches!(&spec.kind, AnalysisKind::Multivariate(_)) {
        let items: Vec<(String, usize)> = selected_indices(1 + t.data_sets.len(), selected)
            .into_iter()
            .filter_map(|idx| {
                if idx == 0 {
                    let n = (0..t.row_count()).filter(|&r| t.x_value_at(r).is_some()).count();
                    Some((passing_bablok_column_title(Some(ds), 0), n))
                } else {
                    let col = t.data_sets.get(idx - 1)?;
                    let n = col.cells.iter().fold(0_usize, |acc, row| acc.saturating_add(count_row_observations(row, t.y_subcolumn_mode)));
                    Some((passing_bablok_column_title(Some(ds), idx), n))
                }
            })
            .collect();
        return format_named_sample_counts("Sample sizes", "variables", &items);
    }
    let items: Vec<(String, usize)> = selected_indices(t.data_sets.len(), selected)
        .into_iter()
        .filter_map(|idx| {
            let col = t.data_sets.get(idx)?;
            let n = col
                .cells
                .iter()
                .enumerate()
                .filter(|(r, _)| t.x_value_at(*r).is_some())
                .fold(0_usize, |acc, (_, row)| acc.saturating_add(count_row_observations(row, t.y_subcolumn_mode)));
            Some((column_title_at(Some(ds), idx), n))
        })
        .collect();
    format_named_sample_counts("Sample sizes", "series", &items)
}

fn sum_non_negative_first_subcol(cols: &[DataSetColumn], indices: &[usize]) -> f64 {
    indices
        .iter()
        .filter_map(|&idx| cols.get(idx))
        .flat_map(|col| col.cells.iter())
        .filter_map(|row| row.first().and_then(Cell::active_number).filter(|v| *v >= 0.0))
        .sum()
}

fn parse_reduced_contingency_dims(res: &ResultSheet) -> Option<(usize, usize)> {
    res.checklist.iter().find(|c| c.assumption == "Empty margin reduction").and_then(|c| {
        let metric = c.diagnostic_metric.as_deref()?;
        let (_, rhs) = metric.rsplit_once("->")?;
        let (r_str, c_str) = rhs.split_once('x')?;
        Some((r_str.trim().parse::<usize>().ok()?, c_str.trim().parse::<usize>().ok()?))
    })
}

fn active_contingency_dims(t: &curvebook_doc::ContingencyTable, selected: &[usize]) -> (usize, usize) {
    let n_rows = t.row_count();
    let mut row_has_pos = vec![false; n_rows];
    let mut active_cols = 0_usize;
    for &c_idx in selected {
        let Some(col) = t.data_sets.get(c_idx) else {
            continue;
        };
        let mut col_has_pos = false;
        for (r, row) in col.cells.iter().enumerate() {
            if row.first().and_then(Cell::active_number).is_some_and(|v| v > 0.0) {
                col_has_pos = true;
                if let Some(slot) = row_has_pos.get_mut(r) {
                    *slot = true;
                }
            }
        }
        if col_has_pos {
            active_cols += 1;
        }
    }
    let active_rows = row_has_pos.into_iter().filter(|&b| b).count();
    (active_rows, active_cols)
}

fn describe_manuscript_sample_sizes(ds: &DataSheet, res: &ResultSheet) -> Option<String> {
    let spec = &res.analysis;
    let eff_indices = effective_analyzed_column_indices(ds, spec);
    let selected = eff_indices.as_slice();
    let column_counts = |cols: &[DataSetColumn], mode: SubcolumnMode| -> Option<String> {
        let items: Vec<(String, usize)> = selected
            .iter()
            .copied()
            .filter_map(|idx| cols.get(idx).map(|c| (column_title_at(Some(ds), idx), count_column_observations(c, mode))))
            .collect();
        format_named_sample_counts("Sample sizes", "groups", &items)
    };
    match &ds.archetype {
        TableArchetype::Column(t) => column_counts(&t.data_sets, t.subcolumn_mode),
        TableArchetype::Grouped(t) => column_counts(&t.data_sets, t.subcolumn_mode),
        TableArchetype::Xy(t) => describe_xy_sample_sizes(ds, t, spec, selected),
        TableArchetype::Survival(t) => {
            let items: Vec<(String, usize)> = selected
                .iter()
                .copied()
                .filter_map(|idx| {
                    let cohort = t.cohorts.get(idx)?;
                    let n = cohort
                        .cells
                        .iter()
                        .enumerate()
                        .filter(|(r, row)| {
                            t.times.get(*r).and_then(Cell::active_number).is_some() && row.first().and_then(Cell::active_number).is_some()
                        })
                        .count();
                    Some((column_title_at(Some(ds), idx), n))
                })
                .collect();
            format_named_sample_counts("Cohort sample sizes", "cohorts", &items)
        }
        TableArchetype::Nested(t) => {
            let unit_noun = infer_nested_unit_noun(t);
            let rep_noun = infer_nested_replicate_noun(t).unwrap_or_else(|| String::from("replicate"));
            let mut parts = Vec::new();
            let mut total_units = 0_usize;
            let mut total_reps = 0_usize;
            for &idx in selected {
                if let Some(group) = t.groups.get(idx) {
                    let n_sub = group.cells.first().map_or(0, Vec::len);
                    let mut units = 0_usize;
                    let mut group_reps = 0_usize;
                    for s_idx in 0..n_sub {
                        let c_n = group.cells.iter().filter(|row| row.get(s_idx).and_then(Cell::active_number).is_some()).count();
                        if c_n > 0 {
                            units += 1;
                            group_reps += c_n;
                        }
                    }
                    total_units += units;
                    total_reps += group_reps;
                    let unit_lbl = pluralize_nested_noun(&unit_noun, units);
                    let rep_lbl = pluralize_nested_noun(&rep_noun, group_reps);
                    parts.push(format!("{} (n = {units} {unit_lbl}; {group_reps} {rep_lbl})", column_title_at(Some(ds), idx)));
                }
            }
            if total_units == 0 {
                None
            } else if parts.len() <= 6 {
                Some(format!("Group sample sizes comprised {}.", join_items_prose(&parts)))
            } else {
                let unit_lbl = pluralize_nested_noun(&unit_noun, total_units);
                let rep_lbl = pluralize_nested_noun(&rep_noun, total_reps);
                Some(format!("The nested design spanned {} groups (n = {total_units} {unit_lbl}; {total_reps} {rep_lbl}).", parts.len()))
            }
        }
        TableArchetype::Contingency(t) => {
            let total = sum_non_negative_first_subcol(&t.data_sets, selected);
            (total > 0.0).then(|| {
                let raw_r = t.row_count();
                let raw_c = selected.len();
                let reduced_dims = if res.is_computed_readable() {
                    parse_reduced_contingency_dims(res)
                } else if matches!(
                    &spec.kind,
                    AnalysisKind::Contingency(cs)
                        if !matches!(
                            cs.method,
                            curvebook_doc::ContingencyMethod::CohenKappa { .. }
                                | curvebook_doc::ContingencyMethod::FleissKappa
                                | curvebook_doc::ContingencyMethod::McNemarPaired
                                | curvebook_doc::ContingencyMethod::ExactBinomial
                        )
                ) {
                    let (ar, ac) = active_contingency_dims(t, selected);
                    (ar > 0 && ac > 0 && (ar < raw_r || ac < raw_c)).then_some((ar, ac))
                } else {
                    None
                };
                if let Some((eff_r, eff_c)) = reduced_dims
                    && (eff_r < raw_r || eff_c < raw_c)
                {
                    format!(
                        "The contingency table comprised {raw_r} x {raw_c} raw cells, reduced to {eff_r} x {eff_c} active non-empty cells after dropping all-zero margins (total count N = {}).",
                        format_exact_float(total)
                    )
                } else {
                    format!("The contingency table comprised {raw_r} x {raw_c} cells (total count N = {}).", format_exact_float(total))
                }
            })
        }
        TableArchetype::PartsOfWhole(t) => {
            let total = sum_non_negative_first_subcol(&t.data_sets, selected);
            (total > 0.0).then(|| format!("The dataset comprised {} categories (total N = {}).", t.row_count(), format_exact_float(total)))
        }
        TableArchetype::MultipleVariables(t) => {
            let rows = t.row_count();
            let cols = t.variables.len();
            (rows > 0 && cols > 0).then(|| format!("The multivariable dataset comprised {rows} rows across {cols} variables."))
        }
    }
}

pub(super) fn observation_accounting_bullet(acc: &ObservationAccounting) -> Vec<TextRun> {
    let label = match acc.kind {
        ObservationAccountingKind::Paired => "Paired observations",
        ObservationAccountingKind::Survival => "Survival observation accounting",
        ObservationAccountingKind::ListwiseAnova
        | ObservationAccountingKind::MixedEffectsAnova
        | ObservationAccountingKind::Regression
        | ObservationAccountingKind::Unpaired => "Observation accounting",
    };
    bullet_kv(label, [plain(observation_accounting_detail(acc))])
}

/// Describe complete-case pairing from the counts the analysis recorded, so the report states the
/// observations actually analyzed rather than inferring them from the exclusion mask alone.
pub(super) fn paired_observations_bullet(acc: &PairedObservationAccounting) -> Vec<TextRun> {
    let pairs = acc.pairs_analyzed;
    let omitted = acc.rows_omitted();
    let detail = if omitted == 0 {
        format!("{pairs} complete pair(s) analyzed; no rows omitted.")
    } else {
        format!("{pairs} complete pair(s) analyzed; {omitted} row(s) omitted by complete-case pairing ({}).", format_paired_omission_reasons(acc))
    };
    bullet_kv("Paired observations", [plain(detail)])
}

pub(super) fn exclusion_audit_bullet(ds: &DataSheet, res: &ResultSheet, excluded_count: usize, documented_count: usize) -> Vec<TextRun> {
    let detail = if excluded_count == 0 {
        String::from("0 cells masked as excluded prior to analysis.")
    } else {
        format!(
            "{excluded_count} cell(s) masked as excluded prior to analysis ({documented_count} with recorded audit justification note(s)). {}",
            format_exclusion_reasons_sentence(ds, res)
        )
    };
    bullet_kv("Observation exclusions", [plain(detail)])
}

fn count_excluded_cells_in_col(ds: &DataSheet, col_idx: usize) -> usize {
    if let Some(cols) = ds.archetype.data_set_columns() {
        return cols.get(col_idx).map_or(0, |c| c.cells.iter().flat_map(|row| row.iter()).filter(|cell| cell.excluded).count());
    }
    match &ds.archetype {
        TableArchetype::MultipleVariables(t) => t.variables.get(col_idx).map_or(0, |v| v.cells.iter().filter(|cell| cell.excluded).count()),
        TableArchetype::Nested(t) => {
            t.groups.get(col_idx).map_or(0, |g| g.cells.iter().flat_map(|row| row.iter()).filter(|cell| cell.excluded).count())
        }
        TableArchetype::Xy(_)
        | TableArchetype::Column(_)
        | TableArchetype::Grouped(_)
        | TableArchetype::Contingency(_)
        | TableArchetype::Survival(_)
        | TableArchetype::PartsOfWhole(_) => 0,
    }
}

fn format_exclusion_note_label(reason_tag: &str, note: &str) -> Option<String> {
    let tag = reason_tag.trim();
    let body = note.trim();
    match (tag.is_empty(), body.is_empty()) {
        (false, false) => Some(format!("{tag}: {body}")),
        (false, true) => Some(tag.to_owned()),
        (true, false) => Some(body.to_owned()),
        (true, true) => None,
    }
}

fn format_exclusion_reasons_sentence(ds: &DataSheet, res: &ResultSheet) -> String {
    let analyzed_cols = curvebook_doc::analyzed_column_indices(ds, &res.analysis);
    let mut group_parts = Vec::new();
    match &ds.archetype {
        TableArchetype::Xy(t) => {
            let uses_x = match &res.analysis.kind {
                AnalysisKind::Multivariate(mv) => xy_multivariate_raw_columns(&res.analysis, mv, t.data_sets.len()).contains(&0),
                AnalysisKind::BlandAltman(ba) => ba.xy_compare_x_vs_y.unwrap_or(t.data_sets.len() == 1),
                _ => curvebook_doc::analysis_uses_xy_x(&res.analysis.kind),
            };
            if uses_x {
                let x_excluded = t.x_cells.iter().flat_map(|r| r.iter()).filter(|c| c.excluded).count();
                if x_excluded > 0 {
                    let x_title = if t.x_title.trim().is_empty() { "X" } else { t.x_title.trim() };
                    group_parts.push(format!("{x_title} ({x_excluded}: no reason recorded)"));
                }
            }
        }
        TableArchetype::Survival(t) => {
            let time_excluded = t.times.iter().filter(|c| c.excluded).count();
            if time_excluded > 0 {
                let time_title = if t.time_title.trim().is_empty() { "Time" } else { t.time_title.trim() };
                group_parts.push(format!("{time_title} ({time_excluded}: no reason recorded)"));
            }
        }
        _ => {}
    }
    for col_idx in analyzed_cols {
        let col_excluded = count_excluded_cells_in_col(ds, col_idx);
        if col_excluded == 0 {
            continue;
        }
        let mut reason_counts: Vec<(String, usize)> = Vec::new();
        let mut reasoned_total = 0_usize;
        for note in ds.exclusion_notes.iter().filter(|n| n.coord.col == col_idx && ds.archetype.data_cell(n.coord).is_some_and(|c| c.excluded)) {
            if let Some(label) = format_exclusion_note_label(&note.reason_tag, &note.note) {
                reasoned_total = reasoned_total.saturating_add(1);
                if let Some((_, count)) = reason_counts.iter_mut().find(|(existing, _)| *existing == label) {
                    *count = count.saturating_add(1);
                } else {
                    reason_counts.push((label, 1));
                }
            }
        }
        let group_title = column_title_at(Some(ds), col_idx);
        let unreasoned = col_excluded.saturating_sub(reasoned_total);
        if reason_counts.is_empty() {
            group_parts.push(format!("{group_title} ({col_excluded}: no reason recorded)"));
        } else {
            let mut items: Vec<String> =
                reason_counts.into_iter().map(|(label, count)| if count > 1 { format!("{label} (x{count})") } else { label }).collect();
            if unreasoned > 0 {
                items.push(format!("{unreasoned} without a recorded reason"));
            }
            group_parts.push(format!("{group_title} ({col_excluded}: {})", items.join("; ")));
        }
    }
    if group_parts.is_empty() {
        String::from("No per-group exclusion reasons were recorded.")
    } else {
        format!("Exclusion reasons by group: {}.", group_parts.join("; "))
    }
}

fn count_active_exclusion_notes_scoped(ds: &DataSheet, analyzed_cols: &[usize]) -> usize {
    ds.exclusion_notes
        .iter()
        .filter(|note| analyzed_cols.contains(&note.coord.col) && ds.archetype.data_cell(note.coord).is_some_and(|cell| cell.excluded))
        .count()
}

pub(super) fn resolve_exclusion_counts(ds: &DataSheet, res: &ResultSheet) -> (usize, usize) {
    let analyzed_cols = curvebook_doc::analyzed_column_indices(ds, &res.analysis);
    let excluded_count = curvebook_doc::resolve_result_excluded_cell_count(ds, res);
    let documented_count = count_active_exclusion_notes_scoped(ds, &analyzed_cols).min(excluded_count);
    (excluded_count, documented_count)
}

#[cfg(test)]
mod tests {
    use curvebook_doc::{
        AnalysisKind, AnalysisSpec, Cell, DataSheet, LevelNumbering, MultipleVariablesTable, NonlinearFitSpec, ProjectDocument, ResultSheet, SheetId,
        TableArchetype, VariableRole,
    };

    use super::effective_analyzed_column_indices;
    use crate::{ReportFormat, generate_methods_report};

    #[test]
    fn f25_mv_grouped_nonlinear_curve_selection_resolves_curve_labels_not_mv_columns() -> Result<(), Box<dyn std::error::Error>> {
        let mut mv = MultipleVariablesTable::new(3, 8)?;
        mv.variables[0].title = "Dose".into();
        mv.variables[1].title = "Response".into();
        mv.variables[2].title = "Group".into();
        mv.variables[2].lock_role(VariableRole::Categorical);
        let groups = ["Ctrl", "Ctrl", "Low", "Low", "Med", "Med", "High", "High"];
        for (r, g) in groups.into_iter().enumerate() {
            mv.variables[0].cells[r] = Cell::number((r + 1) as f64);
            mv.variables[1].cells[r] = Cell::number((r + 3) as f64);
            mv.variables[2].cells[r] = Cell::text(g);
        }
        let ds = DataSheet::new("mv-grp-nl", "MvGrpNl", TableArchetype::MultipleVariables(mv))?;
        let mut nl = NonlinearFitSpec::new("straight_line");
        nl.mv_x_columns = vec![0];
        nl.mv_y_columns = vec![1];
        nl.mv_group_columns = vec![2];
        let mut spec = AnalysisSpec::new("fit-mv-grp", "mv-grp-nl", AnalysisKind::NonlinearRegression(Box::new(nl)))?;
        spec.selected_data_sets = vec![1, 3]; // Curves "Low" (1) and "High" (3 >= mv.variables.len())
        spec.level_numbering = vec![LevelNumbering::single(2, vec!["Ctrl".into(), "Low".into(), "Med".into(), "High".into()])];

        assert_eq!(effective_analyzed_column_indices(&ds, &spec), vec![0, 1, 2]);

        let mut doc = ProjectDocument::new("MvCurveSelection")?;
        doc.add_data_sheet(ds)?;
        doc.add_result_sheet(ResultSheet::new(spec)?)?;
        let report = generate_methods_report(&doc, &SheetId::new("fit-mv-grp"), ReportFormat::PlainText)?;
        assert!(report.contains("Selected curves analyzed: Low, High"), "12d must list curve labels Low, High: {report}");
        assert!(!report.contains("Selected columns analyzed: Response"), "12d must not interpret curve indices as MV columns: {report}");
        Ok(())
    }

    #[test]
    fn f45_xy_multivariate_x_zero_indexing_in_study_context_sample_sizes_and_labels() -> Result<(), Box<dyn std::error::Error>> {
        use curvebook_doc::{MultivariateSpec, PcaRetentionRule, ResultScalarEntry, ResultStatus, SubcolumnMode, XyTable};

        use crate::{ReportScope, dataset_or_curve_label, generate_methods_report_with_scope};

        let mut xy = XyTable::new(SubcolumnMode::Single, 2, 4)?;
        xy.x_title = "Dose".into();
        xy.data_sets[0].title = "WT".into();
        xy.data_sets[1].title = "KO".into();
        for r in 0..4 {
            xy.set_x_cell(r, Cell::number((r + 1) as f64))?;
            xy.data_sets[0].cells[r][0] = Cell::number(10.0 + r as f64);
            xy.data_sets[1].cells[r][0] = Cell::number(20.0 + r as f64);
        }
        let ds = DataSheet::new("xy-mv", "XyMv", TableArchetype::Xy(xy))?;
        let mk_pca = |id: &str, selected: Vec<usize>| -> Result<ResultSheet, Box<dyn std::error::Error>> {
            let mut spec = AnalysisSpec::new(
                id,
                "xy-mv",
                AnalysisKind::Multivariate(MultivariateSpec::Pca {
                    standardize: true,
                    parallel_analysis_seed: None,
                    pcr_outcome_column: None,
                    retention_rule: PcaRetentionRule::FixedCount(2),
                    emit_extra_matrices: false,
                }),
            )?;
            spec.selected_data_sets = selected;
            let mut rs = ResultSheet::new(spec)?;
            rs.status = ResultStatus::UpToDate;
            rs.scalars.push(ResultScalarEntry { key: "Loading".into(), value: 0.7, units: None, data_set_index: Some(0) });
            rs.scalars.push(ResultScalarEntry { key: "Loading".into(), value: 0.6, units: None, data_set_index: Some(2) });
            Ok(rs)
        };

        // 1. selected_data_sets = [1, 2] -> WT and KO (index 2 must not be dropped).
        let rs_y = mk_pca("pca-y", vec![1, 2])?;
        assert_eq!(effective_analyzed_column_indices(&ds, &rs_y.analysis), vec![1, 2]);
        assert_eq!(dataset_or_curve_label(&rs_y, Some(&ds), 0), "Dose");
        assert_eq!(dataset_or_curve_label(&rs_y, Some(&ds), 1), "WT");
        assert_eq!(dataset_or_curve_label(&rs_y, Some(&ds), 2), "KO");

        let mut doc = ProjectDocument::new("XyMvReport")?;
        doc.add_data_sheet(ds.clone())?;
        doc.add_result_sheet(rs_y)?;
        let full_y = generate_methods_report_with_scope(&doc, &SheetId::new("pca-y"), ReportFormat::PlainText, ReportScope::FullReport)?;
        let meth_y = generate_methods_report_with_scope(&doc, &SheetId::new("pca-y"), ReportFormat::PlainText, ReportScope::Methods)?;
        assert!(full_y.contains("Selected columns analyzed: WT, KO"), "{full_y}");
        assert!(full_y.contains("[Dose]") && full_y.contains("[KO]"), "{full_y}");
        assert!(meth_y.contains("Sample sizes comprised WT (n = 4) and KO (n = 4)."), "{meth_y}");

        // 2. selected_data_sets = [0, 1] -> Dose and WT (never WT, KO).
        let rs_xy = mk_pca("pca-xy", vec![0, 1])?;
        doc.add_result_sheet(rs_xy)?;
        let full_xy = generate_methods_report_with_scope(&doc, &SheetId::new("pca-xy"), ReportFormat::PlainText, ReportScope::FullReport)?;
        let meth_xy = generate_methods_report_with_scope(&doc, &SheetId::new("pca-xy"), ReportFormat::PlainText, ReportScope::Methods)?;
        assert!(full_xy.contains("Selected columns analyzed: Dose, WT"), "{full_xy}");
        assert!(meth_xy.contains("Sample sizes comprised Dose (n = 4) and WT (n = 4)."), "{meth_xy}");

        // 3. selected_data_sets = [] -> All columns analyzed: Dose, WT, KO.
        let rs_all = mk_pca("pca-all", vec![])?;
        doc.add_result_sheet(rs_all)?;
        let full_all = generate_methods_report_with_scope(&doc, &SheetId::new("pca-all"), ReportFormat::PlainText, ReportScope::FullReport)?;
        assert!(full_all.contains("All columns analyzed: Dose, WT, KO"), "{full_all}");
        Ok(())
    }

    #[test]
    fn f55_xy_multivariate_exclusion_audit_attributes_y_columns_and_gates_x_on_selection() -> Result<(), Box<dyn std::error::Error>> {
        use curvebook_doc::{CellCoord, CellExclusionNote, MultivariateSpec, PcaRetentionRule, SubcolumnMode, XyTable};

        use crate::{ReportScope, generate_methods_report_with_scope};

        let mut xy = XyTable::new(SubcolumnMode::Single, 2, 4)?;
        xy.x_title = "Dose".into();
        xy.data_sets[0].title = "WT".into();
        xy.data_sets[1].title = "KO".into();
        for r in 0..4 {
            xy.set_x_cell(r, Cell::number((r + 1) as f64))?;
            xy.data_sets[0].cells[r][0] = Cell::number(10.0 + r as f64);
            xy.data_sets[1].cells[r][0] = Cell::number(20.0 + r as f64);
        }
        xy.set_x_cell(0, Cell::excluded_number(1.0))?;
        xy.data_sets[0].cells[0][0] = Cell::excluded_number(10.0);
        xy.data_sets[1].cells[1][0] = Cell::excluded_number(21.0);
        let mut ds = DataSheet::new("xy-ex", "XyEx", TableArchetype::Xy(xy))?;
        ds.exclusion_notes.push(CellExclusionNote {
            coord: CellCoord { row: 0, col: 0, subcol: 0 },
            reason_tag: "pipetting_error".into(),
            note: "Contaminated".into(),
            timestamp_utc: "2026-12-30T00:00:00Z".into(),
        });

        let mut doc = ProjectDocument::new("XyMvExcl")?;
        doc.add_data_sheet(ds)?;

        let mk_pca = |id: &str, selected: Vec<usize>| -> Result<ResultSheet, Box<dyn std::error::Error>> {
            let mut spec = AnalysisSpec::new(
                id,
                "xy-ex",
                AnalysisKind::Multivariate(MultivariateSpec::Pca {
                    standardize: true,
                    parallel_analysis_seed: None,
                    pcr_outcome_column: None,
                    retention_rule: PcaRetentionRule::FixedCount(2),
                    emit_extra_matrices: false,
                }),
            )?;
            spec.selected_data_sets = selected;
            Ok(ResultSheet::new(spec)?)
        };

        // (a) selected_data_sets = [1, 2] (WT, KO): Dose (X) must NOT be counted; WT & KO must both appear.
        doc.add_result_sheet(mk_pca("pca-y", vec![1, 2])?)?;
        let r_y = generate_methods_report_with_scope(&doc, &SheetId::new("pca-y"), ReportFormat::PlainText, ReportScope::FullReport)?;
        assert!(r_y.contains("2 cell(s) masked as excluded prior to analysis (1 with recorded audit justification note(s))"), "{r_y}");
        assert!(r_y.contains("WT (1: pipetting_error: Contaminated)"), "{r_y}");
        assert!(r_y.contains("KO (1: no reason recorded)"), "{r_y}");
        assert!(!r_y.contains("Dose ("), "unselected X column Dose must not appear in exclusion reasons: {r_y}");

        // (b) selected_data_sets = [0, 2] (Dose, KO): Dose (X) & KO must appear; WT must NOT appear.
        doc.add_result_sheet(mk_pca("pca-x-ko", vec![0, 2])?)?;
        let r_xko = generate_methods_report_with_scope(&doc, &SheetId::new("pca-x-ko"), ReportFormat::PlainText, ReportScope::FullReport)?;
        assert!(r_xko.contains("2 cell(s) masked as excluded prior to analysis (0 with recorded audit justification note(s))"), "{r_xko}");
        assert!(r_xko.contains("Dose (1: no reason recorded)"), "{r_xko}");
        assert!(r_xko.contains("KO (1: no reason recorded)"), "{r_xko}");
        assert!(!r_xko.contains("WT ("), "unselected WT column must not appear in exclusion reasons: {r_xko}");

        // (c) CorrelationMatrix with [1, 2] and MultipleImputation with response=2, predictors=[1] also omit Dose.
        let mut corr_spec = AnalysisSpec::new(
            "corr-y",
            "xy-ex",
            AnalysisKind::Multivariate(MultivariateSpec::CorrelationMatrix { method: curvebook_doc::CorrelationMethod::Pearson }),
        )?;
        corr_spec.selected_data_sets = vec![1, 2];
        doc.add_result_sheet(ResultSheet::new(corr_spec)?)?;
        let r_corr = generate_methods_report_with_scope(&doc, &SheetId::new("corr-y"), ReportFormat::PlainText, ReportScope::FullReport)?;
        assert!(r_corr.contains("2 cell(s) masked as excluded") && r_corr.contains("WT (1:") && !r_corr.contains("Dose ("), "{r_corr}");

        let mi_spec = AnalysisSpec::new(
            "mi-y",
            "xy-ex",
            AnalysisKind::Multivariate(MultivariateSpec::MultipleImputation {
                imputations_m: 3,
                max_iters: 5,
                seed: 7,
                response_column: Some(2),
                predictor_columns: vec![1],
            }),
        )?;
        doc.add_result_sheet(ResultSheet::new(mi_spec)?)?;
        let r_mi = generate_methods_report_with_scope(&doc, &SheetId::new("mi-y"), ReportFormat::PlainText, ReportScope::FullReport)?;
        assert!(r_mi.contains("2 cell(s) masked as excluded") && r_mi.contains("WT (1:") && !r_mi.contains("Dose ("), "{r_mi}");
        Ok(())
    }

    #[test]
    fn mv_paired_inferred_columns_preserve_exclusion_reasons_and_honest_paired_accounting() -> Result<(), Box<dyn std::error::Error>> {
        use curvebook_doc::{CellCoord, CellExclusionNote, ObservationAccounting, PairedObservationAccounting, TwoGroupMethod, TwoGroupSpec};

        use crate::{ReportScope, generate_methods_report_with_scope};

        let mut mv = MultipleVariablesTable::new(3, 6)?;
        mv.variables[0].title = "Subject".into();
        mv.variables[0].lock_role(VariableRole::Label);
        mv.variables[1].title = "Group".into();
        mv.variables[1].lock_role(VariableRole::Categorical);
        mv.variables[2].title = "Response".into();
        mv.variables[2].lock_role(VariableRole::Continuous);
        let rows = [
            ("S1", "Pre", 10.0, false),
            ("S1", "Post", 14.0, false),
            ("S2", "Pre", 20.0, false),
            ("S2", "Post", 25.0, false),
            ("S3", "Pre", 30.0, false),
            ("S3", "Post", 35.0, true),
        ];
        for (r, (s, g, y, excl)) in rows.into_iter().enumerate() {
            mv.variables[0].cells[r] = Cell::text(s);
            mv.variables[1].cells[r] = Cell::text(g);
            mv.variables[2].cells[r] = if excl { Cell::excluded_number(y) } else { Cell::number(y) };
        }
        let mut ds = DataSheet::new("mv-paired-f4", "MvPairedF4", TableArchetype::MultipleVariables(mv))?;
        ds.exclusion_notes.push(CellExclusionNote {
            coord: CellCoord { row: 5, col: 2, subcol: 0 },
            reason_tag: "Protocol".into(),
            note: "Instrument fault".into(),
            timestamp_utc: "2027-01-02T00:00:00Z".into(),
        });

        let mut doc = ProjectDocument::new("MvPairedF4Doc")?;
        doc.add_data_sheet(ds)?;

        let paired_acc = PairedObservationAccounting { pairs_analyzed: 2, omitted_excluded: 1, omitted_non_numeric: 0, omitted_missing_partner: 1 };

        let mk_result = |id: &str, tg: TwoGroupSpec| -> Result<ResultSheet, Box<dyn std::error::Error>> {
            let spec = AnalysisSpec::new(id, "mv-paired-f4", AnalysisKind::TwoGroupComparison(tg))?;
            let mut res = ResultSheet::new(spec)?;
            paired_acc.push_scalars(&mut res);
            res.observation_accounting = Some(ObservationAccounting::from_paired(paired_acc, 0, 1));
            res.status = curvebook_doc::ResultStatus::UpToDate;
            Ok(res)
        };

        let res_inferred =
            mk_result("paired-inferred", TwoGroupSpec { method: TwoGroupMethod::PairedT, subject_variable: Some(0), ..TwoGroupSpec::default() })?;
        let res_explicit = mk_result(
            "paired-explicit",
            TwoGroupSpec {
                method: TwoGroupMethod::PairedT,
                subject_variable: Some(0),
                mv_group_column: Some(1),
                mv_response_column: Some(2),
                ..TwoGroupSpec::default()
            },
        )?;
        doc.add_result_sheet(res_inferred)?;
        doc.add_result_sheet(res_explicit)?;

        for scope in [ReportScope::Methods, ReportScope::FullReport] {
            let rep_inf = generate_methods_report_with_scope(&doc, &SheetId::new("paired-inferred"), ReportFormat::PlainText, scope)?;
            let rep_exp = generate_methods_report_with_scope(&doc, &SheetId::new("paired-explicit"), ReportFormat::PlainText, scope)?;
            for (label, report) in [("inferred", &rep_inf), ("explicit", &rep_exp)] {
                assert!(
                    report.contains("Response (1: Protocol: Instrument fault)"),
                    "{label} ({scope:?}) must report exclusion reason on inferred response column: {report}"
                );
                assert!(
                    report.contains("2 complete pair(s) analyzed") || report.contains("analyzed 2 complete pair(s)"),
                    "{label} ({scope:?}) must report 2 complete pairs: {report}"
                );
                assert!(
                    report.contains("2 row(s)") && report.contains("1 missing a partner value, 1 containing an excluded cell"),
                    "{label} ({scope:?}) must report 2 omitted rows (1 missing partner, 1 excluded): {report}"
                );
            }
        }
        Ok(())
    }
}
