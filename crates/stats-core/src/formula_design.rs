//! Shared linear-predictor formula compiler (`ModelFormulaSpec` -> dense design matrix and
//! column-to-term span mapping) used by selective-term multifactor ANOVA and reusable by
//! generalized linear models and Cox proportional hazards regression.
//!
//! # References
//!
//! - Wilkinson, G. N., & Rogers, C. E. (1973). Symbolic description of factorial models for analysis
//!   of variance. *Journal of the Royal Statistical Society, Series C (Applied Statistics)*, 22(3),
//!   392–399. `doi:10.2307/2346786`.
//! - Searle, S. R. (1987). *Linear Models for Unbalanced Data*. Wiley.
//! - Maxwell, S. E., & Delaney, H. D. (2004). *Designing Experiments and Analyzing Data: A Model
//!   Comparison Perspective* (2nd ed.). Lawrence Erlbaum.
//! - McCullagh, P., & Nelder, J. A. (1989). *Generalized Linear Models* (2nd ed.). Chapman &
//!   Hall/CRC.
//! - Fox, J. (2016). *Applied Regression Analysis and Generalized Linear Models* (3rd ed.). SAGE
//!   Publications (Ch. 4, logarithmic and power predictor transformations).

use std::collections::{HashMap, HashSet};

use curvebook_doc::{Cell, CellValue, FormulaTerm, LevelNumbering, ModelFormulaSpec, MultipleVariablesTable, VariableColumn, VariableRole};
use curvebook_math::linalg::matrix::MAX_MATRIX_ELEMENTS;
use curvebook_math::linalg::{DenseMatrix, svd};

use crate::error::StatsError;

mod plan;

use plan::{TermCoding, plan_formula_terms};

/// Maximum number of expanded design-matrix columns allowed by [`compile_formula_design`].
pub const MAX_FORMULA_DESIGN_COLS: usize = 4_096;

/// Maximum number of distinct levels allowed for a single categorical predictor before expansion
/// (`MAX_FORMULA_DESIGN_COLS + 1`, matching `L - 1` reference or sum-to-zero contrast columns).
pub const MAX_FORMULA_CATEGORICAL_LEVELS: usize = MAX_FORMULA_DESIGN_COLS + 1;

/// Categorical contrast coding convention used when expanding categorical predictors in a formula.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CategoricalCoding {
    /// Sum-to-zero (deviation / effect) coding with the last level equal to `-1` across all
    /// `L - 1` contrast columns, yielding orthogonal Type III ANOVA hypotheses on unweighted means
    /// (Searle 1987; Maxwell & Delaney 2004).
    SumToZero,
    /// Reference (treatment / dummy) coding with level `0` as the omitted baseline and indicator
    /// columns for levels `1..L`, standard for GLMs with intercept and Cox PH regression
    /// (McCullagh & Nelder 1989).
    ReferenceFirst,
    /// Wilkinson–Rogers treatment coding for no-intercept GLMs: behaves identically to
    /// [`Self::ReferenceFirst`] when `include_intercept == true`, and expands the first
    /// categorical main-effect term into all `L` level indicators when `include_intercept == false`
    /// while keeping subsequent categorical terms reference-coded (Wilkinson & Rogers 1973).
    ReferenceFirstNoInterceptFull,
}

/// Predictor column descriptor supplied to [`compile_formula_design`].
#[derive(Debug, Clone, Copy)]
pub enum FormulaPredictorColumn<'a> {
    /// Continuous numeric predictor with finite values (`len == n_rows`).
    Continuous {
        /// Predictor column title.
        name: &'a str,
        /// Per-row finite observations.
        values: &'a [f64],
    },
    /// Categorical factor predictor with zero-based level indices in `0..levels.len()`.
    Categorical {
        /// Factor title.
        name: &'a str,
        /// Ordered distinct level labels.
        levels: &'a [String],
        /// Per-row zero-based level indices (`len == n_rows`).
        level_indices: &'a [usize],
    },
}

impl<'a> FormulaPredictorColumn<'a> {
    /// Display name of this predictor column.
    #[must_use]
    pub const fn name(&self) -> &'a str {
        match self {
            Self::Continuous { name, .. } | Self::Categorical { name, .. } => name,
        }
    }

    /// Number of observation rows in this predictor column.
    #[must_use]
    pub const fn len(&self) -> usize {
        match self {
            Self::Continuous { values, .. } => values.len(),
            Self::Categorical { level_indices, .. } => level_indices.len(),
        }
    }

    /// True when the predictor has zero rows.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

/// Column slice within a [`CompiledDesignMatrix`] belonging to one [`FormulaTerm`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompiledTermSpan {
    /// Original symbolic term from [`ModelFormulaSpec`].
    pub term: FormulaTerm,
    /// Human-readable term label (e.g. `"Dose"`, `"Drug × Dose"`, `"Age^2"`, `"sqrt(Concentration)"`).
    pub name: String,
    /// Zero-based starting column index inside [`CompiledDesignMatrix::matrix`].
    pub col_start: usize,
    /// Number of contiguous columns occupied by this term.
    pub col_count: usize,
}

/// Compiled design matrix produced by [`compile_formula_design`].
#[derive(Debug, Clone)]
pub struct CompiledDesignMatrix {
    /// Dense `n_rows x n_cols` design matrix.
    pub matrix: DenseMatrix,
    /// Per-column human-readable parameter names (`len == matrix.ncols()`).
    pub column_names: Vec<String>,
    /// Ordered spans mapping each [`FormulaTerm`] to its column range inside `matrix`.
    pub term_spans: Vec<CompiledTermSpan>,
    /// Whether column `0` is an intercept column of ones.
    pub has_intercept: bool,
}

impl CompiledDesignMatrix {
    /// Compute the numerical column rank of the compiled design matrix via singular value
    /// decomposition (`svd`).
    pub fn numerical_rank(&self) -> Result<usize, StatsError> {
        Ok(svd(&self.matrix)?.rank())
    }
}

fn projected_single_column_count(pred: &FormulaPredictorColumn<'_>, full_indicators: bool) -> usize {
    match *pred {
        FormulaPredictorColumn::Continuous { .. } => 1,
        FormulaPredictorColumn::Categorical { levels, .. } => {
            if levels.is_empty() {
                0
            } else if full_indicators {
                levels.len()
            } else {
                levels.len().saturating_sub(1)
            }
        }
    }
}

fn formula_has_main(formula: &ModelFormulaSpec, col: usize) -> bool {
    formula.terms.contains(&FormulaTerm::Main(col))
}

fn formula_has_int2(formula: &ModelFormulaSpec, a: usize, b: usize) -> bool {
    formula.terms.iter().any(|t| matches!(*t, FormulaTerm::Interaction2(u, v) if (u == a && v == b) || (u == b && v == a)))
}

fn is_categorical_pred(pred: &FormulaPredictorColumn<'_>) -> bool {
    matches!(pred, FormulaPredictorColumn::Categorical { .. })
}

fn has_no_levels(pred: &FormulaPredictorColumn<'_>) -> bool {
    matches!(pred, FormulaPredictorColumn::Categorical { levels, .. } if levels.is_empty())
}

fn has_fewer_than_two_levels(pred: &FormulaPredictorColumn<'_>) -> bool {
    matches!(pred, FormulaPredictorColumn::Categorical { levels, .. } if levels.len() < 2)
}

fn reduce_cell_indicators_to_contrasts(full_cells: Vec<(String, Vec<f64>)>, coding: CategoricalCoding) -> Vec<(String, Vec<f64>)> {
    let m = full_cells.len();
    if m < 2 {
        return Vec::new();
    }
    match coding {
        CategoricalCoding::SumToZero => {
            let last_vals = &full_cells[m - 1].1;
            full_cells
                .iter()
                .take(m - 1)
                .map(|(name, vals)| (name.clone(), vals.iter().zip(last_vals.iter()).map(|(&a, &b)| a - b).collect()))
                .collect()
        }
        CategoricalCoding::ReferenceFirst | CategoricalCoding::ReferenceFirstNoInterceptFull => {
            let ref_name = full_cells[0].0.clone();
            full_cells.into_iter().skip(1).map(|(name, vals)| (format!("{name} vs {ref_name}"), vals)).collect()
        }
    }
}

fn checked_mul_budget(a: usize, b: usize) -> Result<usize, StatsError> {
    if a > MAX_FORMULA_DESIGN_COLS {
        return Err(StatsError::InvalidParameter { name: "formula_design_columns", value: a as f64 });
    }
    if b > MAX_FORMULA_DESIGN_COLS {
        return Err(StatsError::InvalidParameter { name: "formula_design_columns", value: b as f64 });
    }
    let prod = a.checked_mul(b).ok_or(StatsError::InvalidParameter { name: "formula_design_columns", value: f64::INFINITY })?;
    if prod > MAX_FORMULA_DESIGN_COLS {
        return Err(StatsError::InvalidParameter { name: "formula_design_columns", value: prod as f64 });
    }
    Ok(prod)
}

fn validate_formula_design_budget(
    predictors: &[FormulaPredictorColumn<'_>],
    formula: &ModelFormulaSpec,
    coding: CategoricalCoding,
    n_rows: usize,
) -> Result<usize, StatsError> {
    let get_pred =
        |idx: usize| -> Result<&FormulaPredictorColumn<'_>, StatsError> { predictors.get(idx).ok_or(StatsError::MissingColumn { index: idx }) };
    let mut projected_cols = usize::from(formula.include_intercept);
    let plans = plan_formula_terms(predictors, formula, coding)?;

    for (&term, plan) in formula.terms.iter().zip(&plans) {
        let term_cols = match term {
            FormulaTerm::Main(_) | FormulaTerm::Interaction2(..) | FormulaTerm::Interaction3(..) => match plan {
                Some(TermCoding::Blocks(blocks)) => {
                    let mut total = 0_usize;
                    for block in blocks {
                        let mut count = 1_usize;
                        for &(c, full) in block {
                            count = checked_mul_budget(count, projected_single_column_count(get_pred(c)?, full))?;
                        }
                        total = total.saturating_add(count);
                    }
                    total
                }
                Some(TermCoding::CellContrasts { factors, .. }) => {
                    let mut cells = 1_usize;
                    for &c in factors {
                        cells = checked_mul_budget(cells, projected_single_column_count(get_pred(c)?, true))?;
                    }
                    cells.saturating_sub(1)
                }
                None => 0,
            },
            FormulaTerm::Power { column, degree } => {
                if degree < 2 {
                    return Err(StatsError::InvalidParameter { name: "power_degree", value: f64::from(degree) });
                }
                let _ = get_pred(column)?;
                1
            }
            FormulaTerm::Sqrt(column) | FormulaTerm::Ln(column) | FormulaTerm::Log10(column) => {
                let _ = get_pred(column)?;
                1
            }
        };

        projected_cols = projected_cols.saturating_add(term_cols);
        if projected_cols > MAX_FORMULA_DESIGN_COLS {
            return Err(StatsError::InvalidParameter { name: "formula_design_columns", value: projected_cols as f64 });
        }
    }

    if projected_cols == 0 {
        return Err(StatsError::EmptyInput);
    }
    let total_elems = n_rows.checked_mul(projected_cols).ok_or(StatsError::InvalidParameter { name: "matrix_elements", value: f64::INFINITY })?;
    if total_elems > MAX_MATRIX_ELEMENTS {
        return Err(StatsError::InvalidParameter { name: "matrix_elements", value: total_elems as f64 });
    }
    Ok(projected_cols)
}

fn encode_single_column(
    pred: &FormulaPredictorColumn<'_>,
    coding: CategoricalCoding,
    full_indicators: bool,
) -> Result<Vec<(String, Vec<f64>)>, StatsError> {
    match *pred {
        FormulaPredictorColumn::Continuous { name, values } => {
            if values.len() > MAX_MATRIX_ELEMENTS {
                return Err(StatsError::InvalidParameter { name: "matrix_elements", value: values.len() as f64 });
            }
            if let Some(&bad) = values.iter().find(|v| !v.is_finite()) {
                return Err(StatsError::InvalidParameter { name: "formula_predictor", value: bad });
            }
            Ok(vec![(name.to_owned(), values.to_vec())])
        }
        FormulaPredictorColumn::Categorical { name, levels, level_indices } => {
            let n_levels = levels.len();
            if n_levels == 0 || (!full_indicators && n_levels < 2) {
                return Ok(Vec::new());
            }
            let n_rows = level_indices.len();
            let n_cols = if full_indicators { n_levels } else { n_levels - 1 };
            if n_cols > MAX_FORMULA_DESIGN_COLS {
                return Err(StatsError::InvalidParameter { name: "formula_design_columns", value: n_cols as f64 });
            }
            let total_elems = n_rows.checked_mul(n_cols).ok_or(StatsError::InvalidParameter { name: "matrix_elements", value: f64::INFINITY })?;
            if total_elems > MAX_MATRIX_ELEMENTS {
                return Err(StatsError::InvalidParameter { name: "matrix_elements", value: total_elems as f64 });
            }
            for &idx in level_indices {
                if idx >= n_levels {
                    return Err(StatsError::InvalidParameter { name: "categorical_level_index", value: idx as f64 });
                }
            }
            if full_indicators {
                let mut encoded = Vec::with_capacity(n_cols);
                for (k, lvl_name) in levels.iter().enumerate() {
                    let col_name = format!("{name}[{lvl_name}]");
                    let col: Vec<f64> = level_indices.iter().map(|&lvl| if lvl == k { 1.0 } else { 0.0 }).collect();
                    encoded.push((col_name, col));
                }
                return Ok(encoded);
            }
            let mut encoded = Vec::with_capacity(n_cols);
            match coding {
                CategoricalCoding::SumToZero => {
                    for (k, lvl_name) in levels.iter().enumerate().take(n_cols) {
                        let col_name = format!("{name}[{lvl_name}]");
                        let mut col = Vec::with_capacity(n_rows);
                        for &lvl in level_indices {
                            let val = if lvl == k {
                                1.0
                            } else if lvl == n_levels - 1 {
                                -1.0
                            } else {
                                0.0
                            };
                            col.push(val);
                        }
                        encoded.push((col_name, col));
                    }
                }
                CategoricalCoding::ReferenceFirst | CategoricalCoding::ReferenceFirstNoInterceptFull => {
                    let ref_lvl = &levels[0];
                    for (k, lvl_name) in levels.iter().enumerate().skip(1) {
                        let col_name = format!("{name}[{lvl_name} vs {ref_lvl}]");
                        let col: Vec<f64> = level_indices.iter().map(|&lvl| if lvl == k { 1.0 } else { 0.0 }).collect();
                        encoded.push((col_name, col));
                    }
                }
            }
            Ok(encoded)
        }
    }
}

fn kronecker_columns(left: &[(String, Vec<f64>)], right: &[(String, Vec<f64>)]) -> Result<Vec<(String, Vec<f64>)>, StatsError> {
    if left.is_empty() || right.is_empty() {
        return Ok(Vec::new());
    }
    let total = left.len().checked_mul(right.len()).ok_or(StatsError::InvalidParameter { name: "formula_design_columns", value: f64::INFINITY })?;
    if total > MAX_FORMULA_DESIGN_COLS {
        return Err(StatsError::InvalidParameter { name: "formula_design_columns", value: total as f64 });
    }
    let n_rows = left.first().map_or(0, |(_, v)| v.len());
    let total_elems = n_rows.checked_mul(total).ok_or(StatsError::InvalidParameter { name: "matrix_elements", value: f64::INFINITY })?;
    if total_elems > MAX_MATRIX_ELEMENTS {
        return Err(StatsError::InvalidParameter { name: "matrix_elements", value: total_elems as f64 });
    }
    let mut out = Vec::with_capacity(total);
    for (ln, lv) in left {
        for (rn, rv) in right {
            let prod: Vec<f64> = lv.iter().zip(rv.iter()).map(|(&a, &b)| a * b).collect();
            if let Some(&bad) = prod.iter().find(|v| !v.is_finite()) {
                return Err(StatsError::InvalidParameter { name: "formula_interaction", value: bad });
            }
            out.push((format!("{ln}:{rn}"), prod));
        }
    }
    Ok(out)
}

/// Crossed columns of the listed predictors (`true` = full level indicators), or none when any factor
/// contributes no column. Checking first avoids building a large intermediate product for nothing.
fn cross_columns(
    predictors: &[FormulaPredictorColumn<'_>],
    parts: &[(usize, bool)],
    coding: CategoricalCoding,
) -> Result<Vec<(String, Vec<f64>)>, StatsError> {
    let mut encoded = Vec::with_capacity(parts.len());
    for &(c, full) in parts {
        let part = encode_single_column(predictors.get(c).ok_or(StatsError::MissingColumn { index: c })?, coding, full)?;
        if part.is_empty() {
            return Ok(Vec::new());
        }
        encoded.push(part);
    }
    let mut parts = encoded.into_iter();
    let Some(mut product) = parts.next() else { return Ok(Vec::new()) };
    for part in parts {
        product = kronecker_columns(&product, &part)?;
    }
    Ok(product)
}

/// Build the design columns a planned term contributes.
fn expand_term(
    predictors: &[FormulaPredictorColumn<'_>],
    plan: Option<&TermCoding>,
    coding: CategoricalCoding,
) -> Result<Vec<(String, Vec<f64>)>, StatsError> {
    match plan {
        None => Ok(Vec::new()),
        Some(TermCoding::Blocks(blocks)) => {
            let mut out = Vec::new();
            for block in blocks {
                out.extend(cross_columns(predictors, block, coding)?);
            }
            Ok(out)
        }
        Some(TermCoding::CellContrasts { factors, continuous }) => {
            let cells: Vec<(usize, bool)> = factors.iter().map(|&c| (c, true)).collect();
            let contrasts = reduce_cell_indicators_to_contrasts(cross_columns(predictors, &cells, coding)?, coding);
            if continuous.is_empty() || contrasts.is_empty() {
                return Ok(contrasts);
            }
            let slopes: Vec<(usize, bool)> = continuous.iter().map(|&c| (c, false)).collect();
            kronecker_columns(&contrasts, &cross_columns(predictors, &slopes, coding)?)
        }
    }
}

type CompiledFormulaTerm = (String, Vec<(String, Vec<f64>)>);

fn compile_positive_log_term(
    pred: &FormulaPredictorColumn<'_>,
    n_rows: usize,
    fn_label: &str,
    err_name: &'static str,
    transform: fn(f64) -> f64,
) -> Result<CompiledFormulaTerm, StatsError> {
    let FormulaPredictorColumn::Continuous { name, values } = *pred else {
        return Err(StatsError::IncompatibleAnalysisSpec { expected: "continuous predictor column for logarithmic formula term" });
    };
    let mut transformed = Vec::with_capacity(n_rows);
    for &v in values {
        if !v.is_finite() || v <= 0.0 {
            return Err(StatsError::InvalidParameter { name: err_name, value: v });
        }
        transformed.push(transform(v));
    }
    let label = format!("{fn_label}({name})");
    Ok((label.clone(), vec![(label, transformed)]))
}

/// Compile a [`ModelFormulaSpec`] against typed predictor columns into a dense design matrix
/// with deterministic column names and column-to-term span ranges (Wilkinson & Rogers 1973;
/// Searle 1987; McCullagh & Nelder 1989).
pub fn compile_formula_design(
    predictors: &[FormulaPredictorColumn<'_>],
    formula: &ModelFormulaSpec,
    coding: CategoricalCoding,
) -> Result<CompiledDesignMatrix, StatsError> {
    if predictors.is_empty() {
        return Err(StatsError::EmptyInput);
    }
    let n_rows = predictors[0].len();
    if n_rows == 0 {
        return Err(StatsError::EmptyInput);
    }
    for p in predictors {
        if p.len() != n_rows {
            return Err(StatsError::DimensionMismatch { expected: n_rows, actual: p.len() });
        }
    }

    let projected_cols = validate_formula_design_budget(predictors, formula, coding, n_rows)?;

    let mut cols: Vec<Vec<f64>> = Vec::with_capacity(projected_cols);
    let mut column_names: Vec<String> = Vec::with_capacity(projected_cols);
    let mut term_spans: Vec<CompiledTermSpan> = Vec::with_capacity(formula.terms.len());

    if formula.include_intercept {
        cols.push(vec![1.0_f64; n_rows]);
        column_names.push(String::from("Intercept"));
    }

    let get_pred =
        |idx: usize| -> Result<&FormulaPredictorColumn<'_>, StatsError> { predictors.get(idx).ok_or(StatsError::MissingColumn { index: idx }) };
    let plans = plan_formula_terms(predictors, formula, coding)?;

    for (&term, plan) in formula.terms.iter().zip(&plans) {
        let col_start = cols.len();
        let (term_name, expanded) = match term {
            FormulaTerm::Main(c) => (get_pred(c)?.name().to_owned(), expand_term(predictors, plan.as_ref(), coding)?),
            FormulaTerm::Interaction2(a, b) => {
                (format!("{} × {}", get_pred(a)?.name(), get_pred(b)?.name()), expand_term(predictors, plan.as_ref(), coding)?)
            }
            FormulaTerm::Interaction3(a, b, c) => (
                format!("{} × {} × {}", get_pred(a)?.name(), get_pred(b)?.name(), get_pred(c)?.name()),
                expand_term(predictors, plan.as_ref(), coding)?,
            ),
            FormulaTerm::Power { column, degree } => {
                if degree < 2 {
                    return Err(StatsError::InvalidParameter { name: "power_degree", value: f64::from(degree) });
                }
                let p = get_pred(column)?;
                let FormulaPredictorColumn::Continuous { name, values } = *p else {
                    return Err(StatsError::IncompatibleAnalysisSpec { expected: "continuous predictor column for Power formula term" });
                };
                let exp_i = i32::from(degree);
                let mut powered = Vec::with_capacity(n_rows);
                for &v in values {
                    let pv = v.powi(exp_i);
                    if !pv.is_finite() {
                        return Err(StatsError::InvalidParameter { name: "power_term_value", value: pv });
                    }
                    powered.push(pv);
                }
                let label = format!("{name}^{degree}");
                (label.clone(), vec![(label, powered)])
            }
            FormulaTerm::Sqrt(column) => {
                let p = get_pred(column)?;
                let FormulaPredictorColumn::Continuous { name, values } = *p else {
                    return Err(StatsError::IncompatibleAnalysisSpec { expected: "continuous predictor column for Sqrt formula term" });
                };
                let mut roots = Vec::with_capacity(n_rows);
                for &v in values {
                    if !v.is_finite() || v < 0.0 {
                        return Err(StatsError::InvalidParameter { name: "sqrt_term_value", value: v });
                    }
                    roots.push(v.sqrt());
                }
                let label = format!("sqrt({name})");
                (label.clone(), vec![(label, roots)])
            }
            FormulaTerm::Ln(column) => compile_positive_log_term(get_pred(column)?, n_rows, "ln", "ln_term_value", f64::ln)?,
            FormulaTerm::Log10(column) => compile_positive_log_term(get_pred(column)?, n_rows, "log10", "log10_term_value", f64::log10)?,
        };

        let col_count = expanded.len();
        let next_total = cols.len().saturating_add(col_count);
        if next_total > MAX_FORMULA_DESIGN_COLS {
            return Err(StatsError::InvalidParameter { name: "formula_design_columns", value: next_total as f64 });
        }
        for (cname, col_vals) in expanded {
            column_names.push(cname);
            cols.push(col_vals);
        }
        term_spans.push(CompiledTermSpan { term, name: term_name, col_start, col_count });
    }

    let n_cols = cols.len();
    if n_cols == 0 {
        return Err(StatsError::EmptyInput);
    }
    let total_elems = n_rows.checked_mul(n_cols).ok_or(StatsError::InvalidParameter { name: "matrix_elements", value: f64::INFINITY })?;
    if total_elems > MAX_MATRIX_ELEMENTS {
        return Err(StatsError::InvalidParameter { name: "matrix_elements", value: total_elems as f64 });
    }
    let mut data = Vec::new();
    data.try_reserve_exact(total_elems).map_err(|_| StatsError::InvalidParameter { name: "matrix_elements", value: total_elems as f64 })?;
    data.resize(total_elems, 0.0_f64);
    for (c, col) in cols.iter().enumerate() {
        for (r, &v) in col.iter().enumerate() {
            if let Some(slot) = data.get_mut(r * n_cols + c) {
                *slot = v;
            }
        }
    }
    drop(cols);
    let matrix = DenseMatrix::from_row_major(n_rows, n_cols, data)?;
    Ok(CompiledDesignMatrix { matrix, column_names, term_spans, has_intercept: formula.include_intercept })
}

/// Resolve a [`ModelFormulaSpec`] of categorical factorial terms (`Main`, `Interaction2`,
/// `Interaction3`) into deduplicated local factor-index subsets (`0..factor_count`) for
/// selective-term factorial ANOVA (Searle 1987; Maxwell & Delaney 2004).
///
/// When `source_columns` is non-empty (e.g. `FactorialAnovaSpec::multifactor_columns` on a
/// `MultipleVariablesTable`), each term's column index is matched against `source_columns` first
/// (mapping table column indices to local factor indices `0..source_columns.len()`). When
/// `source_columns` is empty (e.g. `GroupedTable` factorial factors), indices are interpreted
/// directly as local factor indices `0..factor_count`.
pub fn resolve_factorial_formula_subsets(
    formula: &ModelFormulaSpec,
    factor_count: usize,
    source_columns: &[usize],
) -> Result<Vec<Vec<usize>>, StatsError> {
    if formula.terms.is_empty() {
        return Err(StatsError::EmptyInput);
    }
    let map_col = |col: usize| -> Result<usize, StatsError> {
        if !source_columns.is_empty() {
            source_columns.iter().position(|&c| c == col).ok_or(StatsError::MissingColumn { index: col })
        } else if col < factor_count {
            Ok(col)
        } else {
            Err(StatsError::MissingColumn { index: col })
        }
    };

    let mut subsets: Vec<Vec<usize>> = Vec::with_capacity(formula.terms.len());
    for &term in &formula.terms {
        let mut sub = match term {
            FormulaTerm::Main(a) => vec![map_col(a)?],
            FormulaTerm::Interaction2(a, b) => {
                let fa = map_col(a)?;
                let fb = map_col(b)?;
                if fa == fb {
                    return Err(StatsError::InvalidParameter { name: "interaction_duplicate_factor", value: a as f64 });
                }
                vec![fa, fb]
            }
            FormulaTerm::Interaction3(a, b, c) => {
                let fa = map_col(a)?;
                let fb = map_col(b)?;
                let fc = map_col(c)?;
                if fa == fb || fa == fc || fb == fc {
                    return Err(StatsError::InvalidParameter { name: "interaction_duplicate_factor", value: a as f64 });
                }
                vec![fa, fb, fc]
            }
            FormulaTerm::Power { .. } | FormulaTerm::Sqrt(_) | FormulaTerm::Ln(_) | FormulaTerm::Log10(_) => {
                return Err(StatsError::IncompatibleAnalysisSpec {
                    expected: "categorical Main, Interaction2, or Interaction3 terms for factorial ANOVA formula",
                });
            }
        };
        sub.sort_unstable();
        if !subsets.contains(&sub) {
            subsets.push(sub);
        }
    }
    Ok(subsets)
}

/// Validate that every column referenced by `formula` appears in `allowed_columns` before solving.
pub fn validate_formula_predictor_columns(formula: &ModelFormulaSpec, allowed_columns: &[usize]) -> Result<(), StatsError> {
    for c in collect_formula_columns(formula) {
        if !allowed_columns.contains(&c) {
            return Err(StatsError::InvalidParameter { name: "formula_predictor_column", value: c as f64 });
        }
    }
    Ok(())
}

/// Remap table-level column indices inside a [`ModelFormulaSpec`] into local
/// `0..source_columns.len()` indices against `source_columns` (e.g. `GlmSpec::predictor_columns`
/// or `CoxProportionalHazards::predictor_columns`).
///
/// Every column referenced in `formula.terms` must appear explicitly in `source_columns`;
/// out-of-scope indices return [`StatsError::MissingColumn`] rather than silently falling back to
/// local positional indexing. Valid intercept-only formulas (`include_intercept == true`,
/// `terms.is_empty()`) are preserved cleanly for nested null-model comparisons.
pub fn remap_formula_columns(formula: &ModelFormulaSpec, source_columns: &[usize]) -> Result<ModelFormulaSpec, StatsError> {
    if source_columns.is_empty() {
        return Err(StatsError::EmptyInput);
    }
    if formula.terms.is_empty() {
        if formula.include_intercept {
            return Ok(ModelFormulaSpec { include_intercept: true, terms: Vec::new() });
        }
        return Err(StatsError::EmptyInput);
    }
    let map_idx =
        |c: usize| -> Result<usize, StatsError> { source_columns.iter().position(|&sc| sc == c).ok_or(StatsError::MissingColumn { index: c }) };
    let mut terms = Vec::with_capacity(formula.terms.len());
    for &t in &formula.terms {
        let mapped = match t {
            FormulaTerm::Main(a) => FormulaTerm::Main(map_idx(a)?),
            FormulaTerm::Interaction2(a, b) => FormulaTerm::Interaction2(map_idx(a)?, map_idx(b)?),
            FormulaTerm::Interaction3(a, b, c) => FormulaTerm::Interaction3(map_idx(a)?, map_idx(b)?, map_idx(c)?),
            FormulaTerm::Power { column, degree } => FormulaTerm::Power { column: map_idx(column)?, degree },
            FormulaTerm::Sqrt(a) => FormulaTerm::Sqrt(map_idx(a)?),
            FormulaTerm::Ln(a) => FormulaTerm::Ln(map_idx(a)?),
            FormulaTerm::Log10(a) => FormulaTerm::Log10(map_idx(a)?),
        };
        terms.push(mapped);
    }
    Ok(ModelFormulaSpec { include_intercept: formula.include_intercept, terms })
}

/// Collect the deduplicated ordered list of predictor column indices referenced by a [`ModelFormulaSpec`].
#[must_use]
pub fn collect_formula_columns(formula: &ModelFormulaSpec) -> Vec<usize> {
    let mut cols = Vec::new();
    let mut push_unique = |c: usize| {
        if !cols.contains(&c) {
            cols.push(c);
        }
    };
    for &t in &formula.terms {
        match t {
            FormulaTerm::Main(a) | FormulaTerm::Power { column: a, .. } | FormulaTerm::Sqrt(a) | FormulaTerm::Ln(a) | FormulaTerm::Log10(a) => {
                push_unique(a)
            }
            FormulaTerm::Interaction2(a, b) => {
                push_unique(a);
                push_unique(b);
            }
            FormulaTerm::Interaction3(a, b, c) => {
                push_unique(a);
                push_unique(b);
                push_unique(c);
            }
        }
    }
    cols
}

/// Binary outcome encoding resolved from a numeric (`0`/`1`) or 2-level text variable column
/// for logistic regression.
#[derive(Debug, Clone, PartialEq)]
pub struct BinaryOutcomeEncoding {
    /// Per-row binary value (`Some(0.0)` or `Some(1.0)`), `None` if cell is blank, excluded, or invalid.
    pub values: Vec<Option<f64>>,
    /// Label representing `y = 0` (reference/negative class).
    pub negative_label: String,
    /// Label representing `y = 1` (event/positive class).
    pub positive_label: String,
    /// True when the column was encoded from 2-level text labels rather than numeric `0`/`1`.
    pub from_text: bool,
}

/// Look up a single-column binary level pinning (`[level_0, level_1]`) from
/// `AnalysisSpec::level_numbering` for `col`.
#[must_use]
pub fn pinned_binary_levels(level_numbering: &[LevelNumbering], col: usize) -> Option<[String; 2]> {
    level_numbering.iter().find_map(|n| {
        if n.columns.as_slice() == [col]
            && let [a, b] = n.levels.as_slice()
            && let ([l0], [l1]) = (a.as_slice(), b.as_slice())
            && !l0.is_empty()
            && !l1.is_empty()
            && l0 != l1
        {
            Some([l0.clone(), l1.clone()])
        } else {
            None
        }
    })
}

/// Encode a `VariableColumn` as a binary `{0.0, 1.0}` logistic outcome, supporting both numeric
/// `{0, 1}` columns and 2-level categorical/text columns (ordered via `level_order`, with level 0
/// mapped to `0.0` and level 1 mapped to `1.0`).
pub fn encode_binary_outcome_column(var: &VariableColumn, row_count: usize) -> Result<BinaryOutcomeEncoding, StatsError> {
    encode_binary_outcome_column_with_pinned(var, row_count, None)
}

/// Encode a `VariableColumn` as a binary `{0.0, 1.0}` logistic outcome with optional pinned
/// `[negative, positive]` polarity from `AnalysisSpec::level_numbering`.
///
/// When `pinned` is `Some([neg, pos])`, uses `[neg, pos]` as exact `[0.0, 1.0]` polarity
/// regardless of `var.ordered_levels_with`, returning
/// `Err(StatsError::InvalidParameter { name: "logistic_text_levels", .. })` if either pinned level
/// has zero active observations or if any extra active level is present.
pub fn encode_binary_outcome_column_with_pinned(
    var: &VariableColumn,
    row_count: usize,
    pinned: Option<&[String; 2]>,
) -> Result<BinaryOutcomeEncoding, StatsError> {
    let mut has_text = false;
    let mut has_num = false;
    for r in 0..row_count {
        if let Some(cell) = var.cells.get(r)
            && !cell.excluded
        {
            match &cell.value {
                CellValue::Text(s) if !s.trim().is_empty() => has_text = true,
                CellValue::Number(v) if v.is_finite() => has_num = true,
                _ => {}
            }
        }
    }
    if pinned.is_some() || var.role == VariableRole::Categorical || (has_text && !has_num) {
        let levels: Vec<String> = if var.cells.len() <= row_count {
            var.ordered_levels_with(&var.level_order).into_iter().filter(|s| s.included_count > 0).map(|s| s.level).collect()
        } else {
            let scoped = VariableColumn {
                title: var.title.clone(),
                role: VariableRole::Categorical,
                role_inferred: false,
                source: var.source.clone(),
                level_order: var.level_order.clone(),
                cells: var.cells.get(..row_count).unwrap_or(&[]).to_vec().into(),
                display_decimals: var.display_decimals,
            };
            scoped.ordered_levels_with(&var.level_order).into_iter().filter(|s| s.included_count > 0).map(|s| s.level).collect()
        };
        let (neg_lbl, pos_lbl) = if let Some([neg, pos]) = pinned {
            let has_neg = levels.iter().any(|l| l == neg);
            let has_pos = levels.iter().any(|l| l == pos);
            if neg == pos || !has_neg || !has_pos || levels.len() != 2 {
                return Err(StatsError::InvalidParameter { name: "logistic_text_levels", value: levels.len() as f64 });
            }
            (neg.clone(), pos.clone())
        } else {
            if levels.len() != 2 {
                return Err(StatsError::InvalidParameter { name: "logistic_text_levels", value: levels.len() as f64 });
            }
            (levels[0].clone(), levels[1].clone())
        };
        let mut values = Vec::with_capacity(row_count);
        for r in 0..row_count {
            let val = var.cells.get(r).and_then(Cell::categorical_token).and_then(|tok| {
                if tok.as_ref() == neg_lbl {
                    Some(0.0)
                } else if tok.as_ref() == pos_lbl {
                    Some(1.0)
                } else {
                    None
                }
            });
            values.push(val);
        }
        return Ok(BinaryOutcomeEncoding { values, negative_label: neg_lbl, positive_label: pos_lbl, from_text: has_text || !has_num });
    }
    let mut values = Vec::with_capacity(row_count);
    for r in 0..row_count {
        values.push(var.cells.get(r).and_then(Cell::active_number));
    }
    Ok(BinaryOutcomeEncoding { values, negative_label: String::from("0"), positive_label: String::from("1"), from_text: false })
}

/// Shared retained cell value extracted from a `MultipleVariablesTable` predictor column
/// during complete-case GLM or Cox proportional hazards row collection.
pub enum RetainedMvPred {
    /// Trimmed non-empty categorical level token.
    Categorical(String),
    /// Finite numeric predictor observation.
    Numeric(f64),
}

/// Owned predictor column buffer adapted to [`FormulaPredictorColumn`] for formula compilation.
pub enum OwnedFormulaPred {
    /// Continuous numeric column (`values.len() == n_obs`).
    Continuous {
        /// Predictor column title.
        name: String,
        /// Per-row finite observations.
        values: Vec<f64>,
    },
    /// Categorical factor column with ordered `levels` and per-row indices (`level_indices.len() == n_obs`).
    Categorical {
        /// Predictor column title.
        name: String,
        /// Distinct ordered category labels (level `0` is reference).
        levels: Vec<String>,
        /// Zero-based level index per row (`0..levels.len()`).
        level_indices: Vec<usize>,
    },
}

impl OwnedFormulaPred {
    /// Borrow this owned column as a [`FormulaPredictorColumn`] for [`compile_formula_design`].
    pub fn as_col(&self) -> FormulaPredictorColumn<'_> {
        match self {
            Self::Continuous { name, values } => FormulaPredictorColumn::Continuous { name: name.as_str(), values: values.as_slice() },
            Self::Categorical { name, levels, level_indices } => {
                FormulaPredictorColumn::Categorical { name: name.as_str(), levels: levels.as_slice(), level_indices: level_indices.as_slice() }
            }
        }
    }
}

/// Assembled owned predictor columns plus auxiliary continuous metadata shared by GLM and Cox builders.
pub struct AssembledMvPredictors {
    /// One [`OwnedFormulaPred`] per entry in `pred_cols`.
    pub owned_preds: Vec<OwnedFormulaPred>,
    /// Index in `pred_cols` of the first required continuous predictor (used by GLM `1/X` weighting).
    pub first_cont_idx: Option<usize>,
    /// Mean of each required continuous predictor (`0.0` for non-required or categorical slots; used by Cox profiles).
    pub cont_means: Vec<f64>,
}

/// Build an `O(1)` label-to-index lookup map preserving first-match order of `levels`.
pub fn build_level_index_map(levels: &[String]) -> HashMap<&str, usize> {
    let mut map = HashMap::with_capacity(levels.len());
    for (idx, lvl) in levels.iter().enumerate() {
        map.entry(lvl.as_str()).or_insert(idx);
    }
    map
}

/// Extract a [`RetainedMvPred`] from a single cell of a `MultipleVariablesTable` predictor column.
pub fn extract_mv_pred_cell(cell: &Cell, is_cat: bool) -> Option<RetainedMvPred> {
    if cell.excluded {
        return None;
    }
    if !is_cat {
        return cell.active_number().map(RetainedMvPred::Numeric);
    }
    cell.categorical_token().map(|tok| RetainedMvPred::Categorical(tok.into_owned()))
}

/// Resolve ordered categorical levels and promote explicit or default reference levels to index `0`
/// strictly from retained complete-case rows while preserving the source column's entry-order
/// baseline across cell exclusions.
pub fn resolve_mv_categorical_levels<R>(
    mv: &MultipleVariablesTable,
    pred_cols: &[usize],
    required_mask: &[bool],
    is_cat: &[bool],
    reference_levels: &[(usize, String)],
    retained_rows: &[R],
    get_preds: impl Fn(&R) -> &[Option<RetainedMvPred>],
) -> Result<Vec<Option<Vec<String>>>, StatsError> {
    let mut cat_levels = Vec::with_capacity(pred_cols.len());
    for (pos, &pc) in pred_cols.iter().enumerate() {
        if !is_cat[pos] || !required_mask[pos] {
            cat_levels.push(None);
            continue;
        }
        let var = &mv.variables[pc];
        let mut retained_set: HashSet<&str> = HashSet::new();
        for row in retained_rows {
            if let Some(RetainedMvPred::Categorical(tok)) = get_preds(row).get(pos).and_then(Option::as_ref) {
                retained_set.insert(tok.as_str());
            }
        }
        let full_summaries = var.ordered_levels_with(&var.level_order);
        let mut lvls: Vec<String> = full_summaries.iter().filter(|s| retained_set.contains(s.level.as_str())).map(|s| s.level.clone()).collect();
        if lvls.len() > MAX_FORMULA_CATEGORICAL_LEVELS {
            return Err(StatsError::InvalidParameter { name: "formula_design_columns", value: lvls.len() as f64 });
        }
        let explicit_ref = reference_levels.iter().rev().find(|(idx, _)| *idx == pc).map(|(_, l)| l.clone());
        let ref_lvl = match explicit_ref {
            Some(req) => {
                if !lvls.iter().any(|existing| existing == &req) {
                    return Err(StatsError::InvalidParameter { name: "reference_levels", value: pc as f64 });
                }
                Some(req)
            }
            None => {
                if let Some(default_ref) = full_summaries.first()
                    && !retained_set.contains(default_ref.level.as_str())
                    && !lvls.is_empty()
                {
                    return Err(StatsError::InvalidParameter { name: "reference_levels", value: pc as f64 });
                }
                lvls.first().cloned()
            }
        };
        if let Some(rl) = ref_lvl {
            lvls.retain(|l| l != &rl);
            let mut ordered = Vec::with_capacity(lvls.len() + 1);
            ordered.push(rl);
            ordered.extend(lvls);
            cat_levels.push(Some(ordered));
        } else {
            cat_levels.push(None);
        }
    }
    Ok(cat_levels)
}

/// Assemble column-major [`OwnedFormulaPred`] buffers from retained rows using `O(1)` per-row
/// `HashMap` categorical level indexing.
pub fn assemble_mv_owned_predictors<R>(
    mv: &MultipleVariablesTable,
    pred_cols: &[usize],
    required_mask: &[bool],
    cat_levels: &[Option<Vec<String>>],
    retained_rows: &[R],
    get_preds: impl Fn(&R) -> &[Option<RetainedMvPred>],
) -> AssembledMvPredictors {
    let n_obs = retained_rows.len();
    let mut owned_preds = Vec::with_capacity(pred_cols.len());
    let mut first_cont_idx: Option<usize> = None;
    let mut cont_means = vec![0.0_f64; pred_cols.len()];
    for (pos, &pc) in pred_cols.iter().enumerate() {
        let title = mv.variables[pc].title.clone();
        if !required_mask[pos] {
            owned_preds.push(OwnedFormulaPred::Continuous { name: title, values: vec![0.0; n_obs] });
            continue;
        }
        if let Some(levels) = &cat_levels[pos] {
            let level_idx = build_level_index_map(levels);
            let mut lidx = Vec::with_capacity(n_obs);
            for row in retained_rows {
                let tok = match get_preds(row).get(pos).and_then(Option::as_ref) {
                    Some(RetainedMvPred::Categorical(s)) => s.as_str(),
                    _ => "",
                };
                lidx.push(level_idx.get(tok).copied().unwrap_or(0));
            }
            owned_preds.push(OwnedFormulaPred::Categorical { name: title, levels: levels.clone(), level_indices: lidx });
        } else {
            let mut vals = Vec::with_capacity(n_obs);
            let mut sum = 0.0_f64;
            for row in retained_rows {
                let v = match get_preds(row).get(pos).and_then(Option::as_ref) {
                    Some(RetainedMvPred::Numeric(x)) => *x,
                    _ => 0.0,
                };
                sum += v;
                vals.push(v);
            }
            if first_cont_idx.is_none() {
                first_cont_idx = Some(pos);
            }
            if n_obs > 0 {
                cont_means[pos] = sum / (n_obs as f64);
            }
            owned_preds.push(OwnedFormulaPred::Continuous { name: title, values: vals });
        }
    }
    AssembledMvPredictors { owned_preds, first_cont_idx, cont_means }
}

#[cfg(test)]
#[path = "formula_design_tests.rs"]
mod tests;
