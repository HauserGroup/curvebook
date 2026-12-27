//! Fraction-of-total normalization and exact binomial confidence intervals
//! (`AnalysisKind::FractionOfTotal`, `R23.3`).
//!
//! Computes proportions or percentages relative to column totals, row totals, the table grand
//! total, or all three simultaneously, with optional exact Clopper–Pearson (1934) beta-quantile
//! or Wilson (1927) score confidence intervals for non-negative integer count tables.
//!
//! References:
//! - Clopper, C. J., & Pearson, E. S. (1934). The use of confidence or fiducial limits illustrated
//!   in the case of the binomial. *Biometrika*, 26(4), 404–413. `doi:10.1093/biomet/26.4.404`.
//! - Wilson, E. B. (1927). Probable inference, the law of succession, and statistical inference.
//!   *Journal of the American Statistical Association*, 22(158), 209–212.
//!   `doi:10.1080/01621459.1927.10502953`.
//! - Newcombe, R. G. (1998). Two-sided confidence intervals for the single proportion: comparison of
//!   seven methods. *Statistics in Medicine*, 17(8), 857–872.
//!   `doi:10.1002/(SICI)1097-0258(19980430)17:8<857::AID-SIM777>3.0.CO;2-E`.

use curvebook_doc::error::MAX_SHEET_ID_BYTES;
use curvebook_doc::{
    AnalysisSpec, Cell, ColumnDesignHint, DataSetColumn, DataSheet, FractionDenominator, FractionOfTotalSpec, MAX_TITLE_BYTES,
    MultipleVariablesTable, PartsOfWholeTable, ProportionCiMethod, ResultCell, ResultScalarEntry, ResultSheet, ResultStatus, ResultTab,
    ResultTabKind, SubcolumnMode, TableArchetype, VariableColumn, VariableRole, validate_data_sets,
};
use curvebook_math::{dist, sum};

use crate::error::TransformError;
use crate::import::validate_cell_budget;
use crate::ops::{TransformContext, bounded_suffixed_str, fallback_row_labels, resolve_selected_columns};
use crate::sheet_helpers::{AnalyzableShellSpec, clone_analyzable_shell};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Basis {
    Column,
    Row,
    Grand,
}

impl Basis {
    const fn tab_id(self) -> &'static str {
        match self {
            Self::Column => "fraction-column",
            Self::Row => "fraction-row",
            Self::Grand => "fraction-grand",
        }
    }

    fn tab_title(self, output_percent: bool) -> String {
        let noun = if output_percent { "Percent" } else { "Fraction" };
        match self {
            Self::Column => format!("{noun} of column total"),
            Self::Row => format!("{noun} of row total"),
            Self::Grand => format!("{noun} of grand total"),
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct FractionCell {
    value: Option<f64>,
    ci: Option<(f64, f64)>,
}

/// Compute exact two-sided Clopper–Pearson (1934) binomial proportion confidence interval at
/// significance level `alpha = 1 - confidence` for integer counts `0 <= k <= n` (`n >= 1`).
#[must_use]
pub fn clopper_pearson_ci(k: f64, n: f64, alpha: f64) -> Option<(f64, f64)> {
    if !is_valid_binomial_counts(k, n) {
        return None;
    }
    dist::clopper_pearson_ci(k, n, alpha).ok()
}

/// Compute two-sided Wilson (1927) score binomial proportion confidence interval (without continuity
/// correction) at significance level `alpha = 1 - confidence` for counts `0 <= k <= n` (`n >= 1`).
#[must_use]
pub fn wilson_score_ci(k: f64, n: f64, alpha: f64) -> Option<(f64, f64)> {
    if !is_valid_binomial_counts(k, n) {
        return None;
    }
    dist::wilson_score_ci(k, n, alpha).ok()
}

fn is_exact_nonneg_integer(v: f64) -> bool {
    v.is_finite() && v >= 0.0 && v.fract() == 0.0 && v <= 9_007_199_254_740_992.0
}

fn is_valid_binomial_counts(k: f64, n: f64) -> bool {
    is_exact_nonneg_integer(k) && is_exact_nonneg_integer(n) && n >= 1.0 && k <= n
}

/// Execute [`AnalysisKind::FractionOfTotal`](curvebook_doc::AnalysisKind::FractionOfTotal) against
/// a compatible [`DataSheet`] (`Column`, `Xy`, `Grouped`, `Contingency`, `PartsOfWhole`, or
/// `MultipleVariables`) and return a populated [`ResultSheet`] with tabs, scalars, and
/// `analyzable_data`.
pub fn execute_fraction_of_total(
    source: &DataSheet,
    analysis: &AnalysisSpec,
    spec: &FractionOfTotalSpec,
    ctx: &TransformContext<'_>,
) -> Result<ResultSheet, TransformError> {
    source.archetype.validate()?;
    let conf = analysis.confidence_level.percent() / 100.0;
    let alpha = analysis.confidence_level.alpha();
    if !alpha.is_finite() || !(0.0 < alpha && alpha < 1.0) {
        return Err(TransformError::InvalidSpec { message: format!("confidence alpha must be in (0, 1), got {alpha}") });
    }

    let col_count = source.archetype.column_count();
    let selected = resolve_selected_columns(col_count, &ctx.selected_data_sets, &analysis.selected_data_sets)?;
    if selected.is_empty() {
        return Err(TransformError::InvalidInput { message: String::from("table has no data columns for Fraction of Total") });
    }

    let (col_titles, row_labels, matrix, ci_eligible) = extract_numeric_matrix(&source.archetype, &selected)?;
    let n_rows = matrix.len();
    let n_cols = col_titles.len();

    let row_totals: Vec<f64> = matrix
        .iter()
        .map(|row| {
            let active: Vec<f64> = row.iter().copied().flatten().collect();
            sum::sum(&active)
        })
        .collect();
    let col_totals: Vec<f64> = (0..n_cols)
        .map(|c| {
            let active: Vec<f64> = matrix.iter().filter_map(|row| row.get(c).copied().flatten()).collect();
            sum::sum(&active)
        })
        .collect();
    let all_active: Vec<f64> = matrix.iter().flat_map(|row| row.iter().copied().flatten()).collect();
    let grand_total = sum::sum(&all_active);

    let row_ci_valid: Vec<bool> = ci_eligible.iter().map(|row| row.iter().all(|&ok| ok)).collect();
    let col_ci_valid: Vec<bool> = (0..n_cols).map(|c| ci_eligible.iter().all(|row| row.get(c).copied().unwrap_or(true))).collect();
    let grand_ci_valid = row_ci_valid.iter().all(|&ok| ok);
    let basis_validity = BasisCiValidity { row_ok: &row_ci_valid, col_ok: &col_ci_valid, grand_ok: grand_ci_valid };

    let bases: &[Basis] = match spec.denominator {
        FractionDenominator::ColumnTotal => &[Basis::Column],
        FractionDenominator::RowTotal => &[Basis::Row],
        FractionDenominator::GrandTotal => &[Basis::Grand],
        FractionDenominator::AllThree => &[Basis::Column, Basis::Row, Basis::Grand],
    };

    let mut sheet = ResultSheet::new(analysis.clone())?;
    sheet.status = ResultStatus::UpToDate;

    let mut primary_grid: Option<Vec<Vec<FractionCell>>> = None;
    for (tab_idx, &basis) in bases.iter().enumerate() {
        let (grid, omitted_ci_cells) = compute_basis_grid(&BasisGridInput {
            matrix: &matrix,
            row_totals: &row_totals,
            col_totals: &col_totals,
            grand_total,
            validity: basis_validity,
            basis,
            spec,
            alpha,
        });
        let tab = build_fraction_tab(&FractionTabInput {
            col_titles: &col_titles,
            row_labels: &row_labels,
            grid: &grid,
            basis,
            spec,
            conf,
            omitted_ci: omitted_ci_cells,
            is_main: tab_idx == 0,
        });
        sheet.tabs.push(tab);
        if primary_grid.is_none() {
            primary_grid = Some(grid);
        }
    }

    if grand_total.is_finite() {
        sheet.scalars.push(ResultScalarEntry { key: String::from("GrandTotal"), data_set_index: None, value: grand_total, units: None });
    }
    for (local_idx, &orig_col) in selected.iter().enumerate() {
        if let Some(&tot) = col_totals.get(local_idx)
            && tot.is_finite()
        {
            sheet.scalars.push(ResultScalarEntry { key: String::from("ColumnTotal"), data_set_index: Some(orig_col), value: tot, units: None });
        }
    }
    #[allow(clippy::cast_precision_loss)]
    sheet.scalars.push(ResultScalarEntry { key: String::from("RowCount"), data_set_index: None, value: n_rows as f64, units: None });

    if let Some(grid) = primary_grid {
        let analyzable = build_analyzable_sheet(source, analysis, spec, &col_titles, &row_labels, &grid, ctx)?;
        sheet.analyzable_data = Some(analyzable);
    }

    Ok(sheet)
}

type ExtractedMatrix = (Vec<String>, Vec<String>, Vec<Vec<Option<f64>>>, Vec<Vec<bool>>);

#[derive(Clone, Copy)]
struct BasisCiValidity<'a> {
    row_ok: &'a [bool],
    col_ok: &'a [bool],
    grand_ok: bool,
}

fn extract_dataset_matrix(
    data_sets: &[DataSetColumn],
    mode: SubcolumnMode,
    row_titles: &[String],
    row_count: usize,
    selected: &[usize],
) -> ExtractedMatrix {
    let col_titles: Vec<String> = selected.iter().filter_map(|&c| data_sets.get(c).map(|ds| ds.title.clone())).collect();
    let labels = fallback_row_labels(row_titles, row_count);
    let mut matrix = Vec::with_capacity(row_count);
    let mut ci_eligible = Vec::with_capacity(row_count);
    for r in 0..row_count {
        let mut row = Vec::with_capacity(selected.len());
        let mut row_ok = Vec::with_capacity(selected.len());
        for &c in selected {
            let (val, ok) = match data_sets.get(c).and_then(|ds| ds.cells.get(r)) {
                None => (None, true),
                Some(subs) if mode.is_pre_summarized() => {
                    let v = subs.first().and_then(Cell::active_number);
                    // Pre-summarized rows carry summary statistics rather than raw counts.
                    (v, v.is_none())
                }
                Some(subs) if mode == SubcolumnMode::Single => {
                    let v = subs.first().and_then(Cell::active_number);
                    (v, v.is_none_or(is_exact_nonneg_integer))
                }
                Some(subs) => {
                    let active: Vec<f64> = subs.iter().filter_map(Cell::active_number).collect();
                    match active.as_slice() {
                        [] => (None, true),
                        [single] => (Some(*single), is_exact_nonneg_integer(*single)),
                        many => {
                            // Averaging >= 2 replicates yields a sample mean rather than a raw binomial count.
                            (sum::mean(many).ok(), false)
                        }
                    }
                }
            };
            row.push(val);
            row_ok.push(ok);
        }
        matrix.push(row);
        ci_eligible.push(row_ok);
    }
    (col_titles, labels, matrix, ci_eligible)
}

fn extract_numeric_matrix(arch: &TableArchetype, selected: &[usize]) -> Result<ExtractedMatrix, TransformError> {
    match arch {
        TableArchetype::Column(t) => Ok(extract_dataset_matrix(&t.data_sets, t.subcolumn_mode, &t.row_titles, t.row_count(), selected)),
        TableArchetype::Xy(t) => {
            let (col_titles, mut labels, matrix, ci_eligible) =
                extract_dataset_matrix(&t.data_sets, t.y_subcolumn_mode, &t.row_titles, t.row_count(), selected);
            for (r, label) in labels.iter_mut().enumerate() {
                if t.row_titles.get(r).is_none_or(|s| s.trim().is_empty())
                    && let Ok(Some(x)) = t.x_summary_at(r)
                    && x.is_finite()
                {
                    let norm = if x == 0.0 { 0.0 } else { x };
                    *label = format!("{norm}");
                }
            }
            Ok((col_titles, labels, matrix, ci_eligible))
        }
        TableArchetype::Grouped(t) => Ok(extract_dataset_matrix(&t.data_sets, t.subcolumn_mode, &t.row_titles, t.row_count(), selected)),
        TableArchetype::Contingency(t) => Ok(extract_dataset_matrix(&t.data_sets, SubcolumnMode::Single, &t.row_titles, t.row_count(), selected)),
        TableArchetype::PartsOfWhole(t) => Ok(extract_dataset_matrix(&t.data_sets, SubcolumnMode::Single, &t.slice_labels, t.row_count(), selected)),
        TableArchetype::MultipleVariables(mv) => {
            let row_count = mv.row_count();
            let col_titles: Vec<String> = selected.iter().filter_map(|&c| mv.variables.get(c).map(|v| v.title.clone())).collect();
            let labels = fallback_row_labels(&mv.row_titles, row_count);
            let mut matrix = Vec::with_capacity(row_count);
            let mut ci_eligible = Vec::with_capacity(row_count);
            for r in 0..row_count {
                let mut row = Vec::with_capacity(selected.len());
                let mut row_ok = Vec::with_capacity(selected.len());
                for &c in selected {
                    let v = mv.variables.get(c).and_then(|var| var.cells.get(r)).and_then(Cell::active_number);
                    row.push(v);
                    row_ok.push(v.is_none_or(is_exact_nonneg_integer));
                }
                matrix.push(row);
                ci_eligible.push(row_ok);
            }
            Ok((col_titles, labels, matrix, ci_eligible))
        }
        TableArchetype::Survival(_) | TableArchetype::Nested(_) => {
            Err(TransformError::IncompatibleTable { operation: "Fraction of Total", kind: arch.kind() })
        }
    }
}

struct BasisGridInput<'a> {
    matrix: &'a [Vec<Option<f64>>],
    row_totals: &'a [f64],
    col_totals: &'a [f64],
    grand_total: f64,
    validity: BasisCiValidity<'a>,
    basis: Basis,
    spec: &'a FractionOfTotalSpec,
    alpha: f64,
}

fn compute_basis_grid(input: &BasisGridInput<'_>) -> (Vec<Vec<FractionCell>>, usize) {
    let BasisGridInput { matrix, row_totals, col_totals, grand_total, validity, basis, spec, alpha } = *input;
    let scale = if spec.output_percent { 100.0 } else { 1.0 };
    let mut omitted_ci = 0_usize;
    let mut grid = Vec::with_capacity(matrix.len());

    for (r, row) in matrix.iter().enumerate() {
        let mut out_row = Vec::with_capacity(row.len());
        for (c, &cell_opt) in row.iter().enumerate() {
            let Some(val) = cell_opt else {
                out_row.push(FractionCell { value: None, ci: None });
                continue;
            };
            let (denom, basis_ok) = match basis {
                Basis::Column => (col_totals.get(c).copied().unwrap_or(0.0), validity.col_ok.get(c).copied().unwrap_or(false)),
                Basis::Row => (row_totals.get(r).copied().unwrap_or(0.0), validity.row_ok.get(r).copied().unwrap_or(false)),
                Basis::Grand => (grand_total, validity.grand_ok),
            };
            let frac = if denom != 0.0 && denom.is_finite() {
                let scaled = (val / denom) * scale;
                scaled.is_finite().then_some(scaled)
            } else {
                None
            };
            let ci = match spec.ci_method {
                ProportionCiMethod::None => None,
                ProportionCiMethod::Wilson => {
                    let raw = if basis_ok { wilson_score_ci(val, denom, alpha) } else { None };
                    if raw.is_none() {
                        omitted_ci += 1;
                    }
                    raw.map(|(lo, hi)| (lo * scale, hi * scale))
                }
                ProportionCiMethod::ClopperPearson => {
                    let raw = if basis_ok { clopper_pearson_ci(val, denom, alpha) } else { None };
                    if raw.is_none() {
                        omitted_ci += 1;
                    }
                    raw.map(|(lo, hi)| (lo * scale, hi * scale))
                }
            };
            out_row.push(FractionCell { value: frac, ci });
        }
        grid.push(out_row);
    }
    (grid, omitted_ci)
}

struct FractionTabInput<'a> {
    col_titles: &'a [String],
    row_labels: &'a [String],
    grid: &'a [Vec<FractionCell>],
    basis: Basis,
    spec: &'a FractionOfTotalSpec,
    conf: f64,
    omitted_ci: usize,
    is_main: bool,
}

fn build_fraction_tab(input: &FractionTabInput<'_>) -> ResultTab {
    let FractionTabInput { col_titles, row_labels, grid, basis, spec, conf, omitted_ci, is_main } = *input;
    let with_ci = spec.ci_method != ProportionCiMethod::None;
    let mut column_headers = Vec::with_capacity(col_titles.len() * if with_ci { 3 } else { 1 });
    for title in col_titles {
        column_headers.push(title.clone());
        if with_ci {
            column_headers.push(format!("{title} (Lower CI)"));
            column_headers.push(format!("{title} (Upper CI)"));
        }
    }

    let mut rows = Vec::with_capacity(grid.len());
    for row in grid {
        let mut rcells = Vec::with_capacity(column_headers.len());
        for cell in row {
            rcells.push(cell.value.map_or(ResultCell::Empty, |v| ResultCell::Number { value: v, prefix: None, units: None }));
            if with_ci {
                rcells.push(cell.ci.map_or(ResultCell::Empty, |(lo, _)| ResultCell::Number { value: lo, prefix: None, units: None }));
                rcells.push(cell.ci.map_or(ResultCell::Empty, |(_, hi)| ResultCell::Number { value: hi, prefix: None, units: None }));
            }
        }
        rows.push(rcells);
    }

    let mut footnotes = Vec::new();
    match spec.ci_method {
        ProportionCiMethod::None => {}
        ProportionCiMethod::Wilson => {
            footnotes
                .push(format!("Binomial {:.1}% confidence intervals use Wilson (1927) score limits without continuity correction.", conf * 100.0));
        }
        ProportionCiMethod::ClopperPearson => {
            footnotes.push(format!("Binomial {:.1}% confidence intervals use exact Clopper-Pearson (1934) beta-quantile limits.", conf * 100.0));
        }
    }
    if omitted_ci > 0 {
        footnotes.push(format!(
            "Omitted binomial confidence intervals on {omitted_ci} cell(s) because binomial CIs require unaveraged non-negative integer counts across the entire denominator basis (0 <= k <= n, n >= 1)."
        ));
    }

    ResultTab {
        id: String::from(basis.tab_id()),
        title: basis.tab_title(spec.output_percent),
        kind: if is_main { ResultTabKind::MainSummary } else { ResultTabKind::DescriptiveSummary },
        column_headers,
        row_labels: row_labels.to_vec(),
        rows,
        footnotes,
    }
}

fn build_analyzable_sheet(
    source: &DataSheet,
    analysis: &AnalysisSpec,
    spec: &FractionOfTotalSpec,
    col_titles: &[String],
    row_labels: &[String],
    grid: &[Vec<FractionCell>],
    ctx: &TransformContext<'_>,
) -> Result<DataSheet, TransformError> {
    let data_id = ctx.output_id.clone().unwrap_or_else(|| bounded_suffixed_str(analysis.id.as_str(), "-fraction", MAX_SHEET_ID_BYTES));
    let data_title =
        ctx.output_title.clone().unwrap_or_else(|| bounded_suffixed_str(analysis.effective_title(), " (Fraction of Total)", MAX_TITLE_BYTES));
    let with_ci = spec.ci_method != ProportionCiMethod::None;
    let n_rows = grid.len();
    let n_cols = col_titles.len();

    let column_target = match &source.archetype {
        TableArchetype::Column(c) if !with_ci => {
            let design_hint = if c.design_hint == ColumnDesignHint::PrecomputedError { ColumnDesignHint::UnpairedReplicates } else { c.design_hint };
            Some((design_hint, SubcolumnMode::Single, n_cols))
        }
        _ => None,
    };
    let archetype = if let Some(mut shell) = clone_analyzable_shell(
        &source.archetype,
        AnalyzableShellSpec {
            n_cols,
            n_rows,
            xy_sub_mode: if with_ci { SubcolumnMode::UpperLowerLimits } else { SubcolumnMode::Single },
            grouped_sub_mode: if with_ci { SubcolumnMode::UpperLowerLimits } else { SubcolumnMode::RawReplicates(1) },
            column_target,
        },
    )? {
        match &mut shell {
            TableArchetype::Xy(t) => populate_fraction_datasets(&mut t.data_sets, col_titles, grid, with_ci),
            TableArchetype::Grouped(t) => populate_fraction_datasets(&mut t.data_sets, col_titles, grid, with_ci),
            TableArchetype::Column(t) => populate_fraction_datasets(&mut t.data_sets, col_titles, grid, false),
            _ => {}
        }
        shell
    } else if let TableArchetype::PartsOfWhole(p) = &source.archetype
        && !with_ci
        && grid.iter().flatten().all(|fc| fc.value.is_none_or(|v| v >= 0.0))
    {
        let mut out_p = PartsOfWholeTable::new(n_cols, n_rows)?;
        out_p.slice_labels = p.slice_labels.clone();
        populate_fraction_datasets(&mut out_p.data_sets, col_titles, grid, false);
        TableArchetype::PartsOfWhole(out_p)
    } else {
        build_mv_fraction_archetype(col_titles, row_labels, grid, with_ci)?
    };

    let sheet = DataSheet::new(data_id, data_title, archetype)?;
    sheet.validate()?;
    Ok(sheet)
}

fn populate_fraction_datasets(data_sets: &mut [DataSetColumn], col_titles: &[String], grid: &[Vec<FractionCell>], with_ci: bool) {
    for (c, ds) in data_sets.iter_mut().enumerate() {
        if let Some(title) = col_titles.get(c) {
            ds.title = title.clone();
        }
        for (r, row) in grid.iter().enumerate() {
            if let Some(fc) = row.get(c)
                && let Some(slot) = ds.cells.get_mut(r)
            {
                if with_ci {
                    *slot = vec![
                        fc.value.map_or_else(Cell::empty, Cell::number),
                        fc.ci.map_or_else(Cell::empty, |(lo, _)| Cell::number(lo)),
                        fc.ci.map_or_else(Cell::empty, |(_, hi)| Cell::number(hi)),
                    ];
                } else {
                    *slot = vec![fc.value.map_or_else(Cell::empty, Cell::number)];
                }
            }
        }
    }
}

fn build_mv_fraction_archetype(
    col_titles: &[String],
    row_labels: &[String],
    grid: &[Vec<FractionCell>],
    with_ci: bool,
) -> Result<TableArchetype, TransformError> {
    let n_rows = grid.len();
    let var_count = col_titles
        .len()
        .checked_mul(if with_ci { 3 } else { 1 })
        .ok_or_else(|| TransformError::InvalidSpec { message: String::from("fraction-of-total column count overflow") })?;
    validate_data_sets(var_count)?;
    validate_cell_budget(n_rows, var_count, 1, 0, "fraction-of-total analyzable sheet")?;
    let mut variables = Vec::with_capacity(var_count);
    for (c, title) in col_titles.iter().enumerate() {
        let mut main_col = VariableColumn::new(title.clone(), n_rows)?;
        main_col.lock_role(VariableRole::Continuous);
        for (cell, row) in main_col.cells.iter_mut().zip(grid.iter()) {
            if let Some(v) = row.get(c).and_then(|fc| fc.value) {
                *cell = Cell::number(v);
            }
        }
        variables.push(main_col);

        if with_ci {
            let mut lo_col = VariableColumn::new(bounded_suffixed_str(title, " (Lower CI)", MAX_TITLE_BYTES), n_rows)?;
            lo_col.lock_role(VariableRole::Continuous);
            let mut hi_col = VariableColumn::new(bounded_suffixed_str(title, " (Upper CI)", MAX_TITLE_BYTES), n_rows)?;
            hi_col.lock_role(VariableRole::Continuous);
            for ((lo_cell, hi_cell), row) in lo_col.cells.iter_mut().zip(hi_col.cells.iter_mut()).zip(grid.iter()) {
                if let Some((lo, hi)) = row.get(c).and_then(|fc| fc.ci) {
                    *lo_cell = Cell::number(lo);
                    *hi_cell = Cell::number(hi);
                }
            }
            variables.push(lo_col);
            variables.push(hi_col);
        }
    }
    let mv = MultipleVariablesTable { row_titles: row_labels.to_vec(), row_titles_expanded: !row_labels.is_empty(), variables };
    Ok(TableArchetype::MultipleVariables(mv))
}
