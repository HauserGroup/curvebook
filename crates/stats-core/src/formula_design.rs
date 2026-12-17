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

use std::collections::HashMap;

use curvebook_doc::{Cell, CellValue, FormulaTerm, ModelFormulaSpec, MultipleVariablesTable, VariableColumn, VariableRole};
use curvebook_math::linalg::matrix::MAX_MATRIX_ELEMENTS;
use curvebook_math::linalg::{DenseMatrix, svd};

use crate::error::StatsError;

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

fn validate_formula_design_budget(
    predictors: &[FormulaPredictorColumn<'_>],
    formula: &ModelFormulaSpec,
    coding: CategoricalCoding,
    n_rows: usize,
) -> Result<usize, StatsError> {
    let get_pred =
        |idx: usize| -> Result<&FormulaPredictorColumn<'_>, StatsError> { predictors.get(idx).ok_or(StatsError::MissingColumn { index: idx }) };
    let mut projected_cols = usize::from(formula.include_intercept);
    let mut expanded_first_cat_full = false;

    for &term in &formula.terms {
        let term_cols = match term {
            FormulaTerm::Main(c) => {
                let p = get_pred(c)?;
                let use_full = !formula.include_intercept
                    && coding == CategoricalCoding::ReferenceFirstNoInterceptFull
                    && !expanded_first_cat_full
                    && matches!(p, FormulaPredictorColumn::Categorical { levels, .. } if levels.len() >= 2);
                if use_full {
                    expanded_first_cat_full = true;
                }
                projected_single_column_count(p, use_full)
            }
            FormulaTerm::Interaction2(a, b) => {
                if a == b {
                    return Err(StatsError::InvalidParameter { name: "interaction_duplicate_column", value: a as f64 });
                }
                let pa = get_pred(a)?;
                let pb = get_pred(b)?;
                let ca = projected_single_column_count(pa, false);
                if ca > MAX_FORMULA_DESIGN_COLS {
                    return Err(StatsError::InvalidParameter { name: "formula_design_columns", value: ca as f64 });
                }
                let cb = projected_single_column_count(pb, false);
                if cb > MAX_FORMULA_DESIGN_COLS {
                    return Err(StatsError::InvalidParameter { name: "formula_design_columns", value: cb as f64 });
                }
                let prod = ca.checked_mul(cb).ok_or(StatsError::InvalidParameter { name: "formula_design_columns", value: f64::INFINITY })?;
                if prod > MAX_FORMULA_DESIGN_COLS {
                    return Err(StatsError::InvalidParameter { name: "formula_design_columns", value: prod as f64 });
                }
                prod
            }
            FormulaTerm::Interaction3(a, b, c) => {
                if a == b || a == c || b == c {
                    return Err(StatsError::InvalidParameter { name: "interaction_duplicate_column", value: a as f64 });
                }
                let pa = get_pred(a)?;
                let pb = get_pred(b)?;
                let pc = get_pred(c)?;
                let ca = projected_single_column_count(pa, false);
                if ca > MAX_FORMULA_DESIGN_COLS {
                    return Err(StatsError::InvalidParameter { name: "formula_design_columns", value: ca as f64 });
                }
                let cb = projected_single_column_count(pb, false);
                if cb > MAX_FORMULA_DESIGN_COLS {
                    return Err(StatsError::InvalidParameter { name: "formula_design_columns", value: cb as f64 });
                }
                let cc = projected_single_column_count(pc, false);
                if cc > MAX_FORMULA_DESIGN_COLS {
                    return Err(StatsError::InvalidParameter { name: "formula_design_columns", value: cc as f64 });
                }
                let cab = ca.checked_mul(cb).ok_or(StatsError::InvalidParameter { name: "formula_design_columns", value: f64::INFINITY })?;
                if cab > MAX_FORMULA_DESIGN_COLS {
                    return Err(StatsError::InvalidParameter { name: "formula_design_columns", value: cab as f64 });
                }
                let cabc = cab.checked_mul(cc).ok_or(StatsError::InvalidParameter { name: "formula_design_columns", value: f64::INFINITY })?;
                if cabc > MAX_FORMULA_DESIGN_COLS {
                    return Err(StatsError::InvalidParameter { name: "formula_design_columns", value: cabc as f64 });
                }
                cabc
            }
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
    let mut expanded_first_cat_full = false;

    for &term in &formula.terms {
        let col_start = cols.len();
        let (term_name, expanded) = match term {
            FormulaTerm::Main(c) => {
                let p = get_pred(c)?;
                let use_full = !formula.include_intercept
                    && coding == CategoricalCoding::ReferenceFirstNoInterceptFull
                    && !expanded_first_cat_full
                    && matches!(p, FormulaPredictorColumn::Categorical { levels, .. } if levels.len() >= 2);
                if use_full {
                    expanded_first_cat_full = true;
                }
                (p.name().to_owned(), encode_single_column(p, coding, use_full)?)
            }
            FormulaTerm::Interaction2(a, b) => {
                if a == b {
                    return Err(StatsError::InvalidParameter { name: "interaction_duplicate_column", value: a as f64 });
                }
                let pa = get_pred(a)?;
                let pb = get_pred(b)?;
                let ea = encode_single_column(pa, coding, false)?;
                let eb = encode_single_column(pb, coding, false)?;
                (format!("{} × {}", pa.name(), pb.name()), kronecker_columns(&ea, &eb)?)
            }
            FormulaTerm::Interaction3(a, b, c) => {
                if a == b || a == c || b == c {
                    return Err(StatsError::InvalidParameter { name: "interaction_duplicate_column", value: a as f64 });
                }
                let pa = get_pred(a)?;
                let pb = get_pred(b)?;
                let pc = get_pred(c)?;
                let ea = encode_single_column(pa, coding, false)?;
                let eb = encode_single_column(pb, coding, false)?;
                let ec = encode_single_column(pc, coding, false)?;
                let expanded_i3 = if ea.is_empty() || eb.is_empty() || ec.is_empty() {
                    Vec::new()
                } else {
                    let eab = kronecker_columns(&ea, &eb)?;
                    kronecker_columns(&eab, &ec)?
                };
                (format!("{} × {} × {}", pa.name(), pb.name(), pc.name()), expanded_i3)
            }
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

/// Encode a `VariableColumn` as a binary `{0.0, 1.0}` logistic outcome, supporting both numeric
/// `{0, 1}` columns and 2-level categorical/text columns (ordered via `level_order`, with level 0
/// mapped to `0.0` and level 1 mapped to `1.0`).
pub fn encode_binary_outcome_column(var: &VariableColumn, row_count: usize) -> Result<BinaryOutcomeEncoding, StatsError> {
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
    if var.role == VariableRole::Categorical || (has_text && !has_num) {
        let mut active_cells = Vec::new();
        for r in 0..row_count {
            if let Some(cell) = var.cells.get(r)
                && !cell.excluded
            {
                match &cell.value {
                    CellValue::Text(s) if !s.trim().is_empty() => active_cells.push(Cell::text(s.trim())),
                    CellValue::Number(v) if v.is_finite() => active_cells.push(Cell::text(format!("{v}"))),
                    _ => {}
                }
            }
        }
        let temp_col = VariableColumn {
            title: var.title.clone(),
            role: VariableRole::Categorical,
            role_inferred: false,
            source: var.source.clone(),
            level_order: var.level_order.clone(),
            cells: active_cells.into(),
            display_decimals: None,
        };
        let levels: Vec<String> = temp_col.ordered_levels_with(&var.level_order).into_iter().map(|s| s.level).collect();
        if levels.len() != 2 {
            return Err(StatsError::InvalidParameter { name: "logistic_text_levels", value: levels.len() as f64 });
        }
        let neg_lbl = levels[0].clone();
        let pos_lbl = levels[1].clone();
        let mut values = Vec::with_capacity(row_count);
        for r in 0..row_count {
            let val = var.cells.get(r).and_then(|c| {
                if c.excluded {
                    return None;
                }
                let tok = match &c.value {
                    CellValue::Text(s) => {
                        let t = s.trim();
                        if t.is_empty() {
                            return None;
                        }
                        t.to_owned()
                    }
                    CellValue::Number(v) if v.is_finite() => format!("{v}"),
                    _ => return None,
                };
                if tok == neg_lbl {
                    Some(0.0)
                } else if tok == pos_lbl {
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
    let tok = match &cell.value {
        CellValue::Text(s) => {
            let trimmed = s.trim();
            if trimmed.is_empty() {
                return None;
            }
            trimmed.to_owned()
        }
        CellValue::Number(v) if v.is_finite() => format!("{v}"),
        _ => return None,
    };
    Some(RetainedMvPred::Categorical(tok))
}

/// Resolve ordered categorical levels and promote explicit or default reference levels to index `0`
/// strictly from retained complete-case rows.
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
        let cells: Vec<Cell> = retained_rows
            .iter()
            .filter_map(|row| match get_preds(row).get(pos).and_then(Option::as_ref) {
                Some(RetainedMvPred::Categorical(tok)) => Some(Cell::text(tok.as_str())),
                _ => None,
            })
            .collect();
        let retained_col = VariableColumn {
            title: var.title.clone(),
            role: var.role,
            role_inferred: var.role_inferred,
            source: var.source.clone(),
            level_order: var.level_order.clone(),
            cells: cells.into(),
            display_decimals: var.display_decimals,
        };
        let mut lvls: Vec<String> =
            retained_col.ordered_levels_with(&var.level_order).into_iter().filter(|s| s.included_count > 0).map(|s| s.level).collect();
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
            None => lvls.first().cloned(),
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
mod tests {
    use super::*;

    #[test]
    fn compiled_design_matrix_numerical_rank_distinguishes_full_rank_and_collinear() {
        let x1 = [1.0, 2.0, 3.0, 4.0, 5.0];
        let x2 = [1.0, 4.0, 9.0, 16.0, 25.0];
        let x_collinear = [5.0, 7.0, 9.0, 11.0, 13.0]; // 2 * x1 + 3
        let zeros = [0.0; 5];

        let full_preds =
            [FormulaPredictorColumn::Continuous { name: "x1", values: &x1 }, FormulaPredictorColumn::Continuous { name: "x2", values: &x2 }];
        let full_formula = ModelFormulaSpec { include_intercept: true, terms: vec![FormulaTerm::Main(0), FormulaTerm::Main(1)] };
        // oracle: exact linear-algebraic rank of full-rank, collinear, intercept-only, and zero design matrices
        let full = compile_formula_design(&full_preds, &full_formula, CategoricalCoding::ReferenceFirst).expect("full rank compile");
        assert_eq!(full.matrix.ncols(), 3);
        assert_eq!(full.numerical_rank().expect("full rank svd"), 3);

        let collinear_preds = [
            FormulaPredictorColumn::Continuous { name: "x1", values: &x1 },
            FormulaPredictorColumn::Continuous { name: "x_lin", values: &x_collinear },
        ];
        let collinear = compile_formula_design(&collinear_preds, &full_formula, CategoricalCoding::ReferenceFirst).expect("collinear compile");
        assert_eq!(collinear.matrix.ncols(), 3);
        assert_eq!(collinear.numerical_rank().expect("collinear svd"), 2);

        let intercept_only = ModelFormulaSpec { include_intercept: true, terms: Vec::new() };
        let intercept_dm = compile_formula_design(&full_preds, &intercept_only, CategoricalCoding::ReferenceFirst).expect("intercept compile");
        assert_eq!(intercept_dm.numerical_rank().expect("intercept svd"), 1);

        let zero_preds = [FormulaPredictorColumn::Continuous { name: "z", values: &zeros }];
        let zero_formula = ModelFormulaSpec { include_intercept: false, terms: vec![FormulaTerm::Main(0)] };
        let zero_dm = compile_formula_design(&zero_preds, &zero_formula, CategoricalCoding::ReferenceFirst).expect("zero compile");
        assert_eq!(zero_dm.numerical_rank().expect("zero svd"), 0);
    }

    #[test]
    fn projected_single_column_count_handles_continuous_and_categorical_levels() {
        let vals = [1.0, 2.0, 3.0];
        let cont = FormulaPredictorColumn::Continuous { name: "x", values: &vals };
        assert_eq!(projected_single_column_count(&cont, false), 1);
        assert_eq!(projected_single_column_count(&cont, true), 1);

        let levels4: Vec<String> = ["A", "B", "C", "D"].iter().map(|s| (*s).to_owned()).collect();
        let idx = [0, 1, 2, 3];
        let cat4 = FormulaPredictorColumn::Categorical { name: "g", levels: &levels4, level_indices: &idx };
        assert_eq!(projected_single_column_count(&cat4, false), 3);
        assert_eq!(projected_single_column_count(&cat4, true), 4);

        let empty_levels: Vec<String> = Vec::new();
        let cat0 = FormulaPredictorColumn::Categorical { name: "empty", levels: &empty_levels, level_indices: &[] };
        assert_eq!(projected_single_column_count(&cat0, false), 0);
        assert_eq!(projected_single_column_count(&cat0, true), 0);

        let one_level = vec![String::from("only")];
        let cat1 = FormulaPredictorColumn::Categorical { name: "single", levels: &one_level, level_indices: &[0] };
        assert_eq!(projected_single_column_count(&cat1, false), 0);
        assert_eq!(projected_single_column_count(&cat1, true), 1);
    }

    #[test]
    fn validate_formula_design_budget_enforces_exact_cap_and_rejects_overflow() {
        let vals = [1.0, 2.0, 3.0, 4.0];
        let levels4: Vec<String> = ["A", "B", "C", "D"].iter().map(|s| (*s).to_owned()).collect();
        let idx4 = [0, 1, 2, 3];
        let preds = [
            FormulaPredictorColumn::Categorical { name: "g", levels: &levels4, level_indices: &idx4 },
            FormulaPredictorColumn::Continuous { name: "x", values: &vals },
        ];
        // Intercept (1) + g (3) + x (1) + g:x (3*1) = 8 columns.
        let formula =
            ModelFormulaSpec { include_intercept: true, terms: vec![FormulaTerm::Main(0), FormulaTerm::Main(1), FormulaTerm::Interaction2(0, 1)] };
        assert_eq!(validate_formula_design_budget(&preds, &formula, CategoricalCoding::ReferenceFirst, 4).expect("valid budget"), 8);

        // Exact cap: MAX_FORMULA_DESIGN_COLS + 1 levels -> MAX_FORMULA_DESIGN_COLS reference columns.
        let cap_levels: Vec<String> = (0..=MAX_FORMULA_DESIGN_COLS).map(|i| format!("L{i}")).collect();
        let cap_pred = [FormulaPredictorColumn::Categorical { name: "big", levels: &cap_levels, level_indices: &[0] }];
        let at_cap = ModelFormulaSpec { include_intercept: false, terms: vec![FormulaTerm::Main(0)] };
        assert_eq!(
            validate_formula_design_budget(&cap_pred, &at_cap, CategoricalCoding::ReferenceFirst, 1).expect("exact cap accepted"),
            MAX_FORMULA_DESIGN_COLS
        );

        // One column over cap (adding intercept) must fail with formula_design_columns.
        let over_cap = ModelFormulaSpec { include_intercept: true, terms: vec![FormulaTerm::Main(0)] };
        let err = validate_formula_design_budget(&cap_pred, &over_cap, CategoricalCoding::ReferenceFirst, 1)
            .expect_err("over-cap formula must be rejected");
        assert!(matches!(err, StatsError::InvalidParameter { name: "formula_design_columns", .. }));

        // Matrix element budget exceeded must fail with matrix_elements.
        let elem_err = validate_formula_design_budget(&cap_pred, &at_cap, CategoricalCoding::ReferenceFirst, MAX_MATRIX_ELEMENTS)
            .expect_err("excess matrix elements must be rejected");
        assert!(matches!(elem_err, StatsError::InvalidParameter { name: "matrix_elements", .. }));

        // Empty formula (0 columns) must fail with EmptyInput.
        let empty = ModelFormulaSpec { include_intercept: false, terms: Vec::new() };
        assert!(matches!(validate_formula_design_budget(&preds, &empty, CategoricalCoding::ReferenceFirst, 4), Err(StatsError::EmptyInput)));

        // Duplicate interaction column must fail with interaction_duplicate_column.
        let dup_inter = ModelFormulaSpec { include_intercept: true, terms: vec![FormulaTerm::Interaction2(0, 0)] };
        let dup_err =
            validate_formula_design_budget(&preds, &dup_inter, CategoricalCoding::ReferenceFirst, 4).expect_err("duplicate interaction must fail");
        assert!(matches!(dup_err, StatsError::InvalidParameter { name: "interaction_duplicate_column", .. }));
    }
}
