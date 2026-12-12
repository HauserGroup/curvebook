//! Unified long-format [`MultipleVariablesTable`] pivot and extraction kernel (`R17.12`).
//!
//! Implements tidy long-to-wide reshaping (`Wickham, 2014`, *Tidy Data*, Journal of Statistical
//! Software, `doi:10.18637/jss.v059.i10`) shared by both Extract & Rearrange
//! (`TransformAnalysisSpec::SelectAndTransform`) and `table.convertArchetype`.

use std::collections::{BTreeMap, BTreeSet};

use curvebook_doc::{
    Cell, CellCoord, CellValue, ColumnDesignHint, ColumnTable, ContingencyTable, DataSetColumn, DocError, ExtractColumnRef, ExtractRoleBindings,
    GroupedTable, LevelOrderSpec, MAX_SUBCOLUMNS, MAX_TITLE_BYTES, MultipleVariablesTable, SubcolumnMode, TableArchetype, TableKind, VariableColumn,
    VariableRole, VariableSource, XColumnMode, XyTable, truncate_utf8_to_bytes, validate_data_sets, validate_rows, validate_subcolumns,
};
use curvebook_math::{normalize_zero, sum};

use crate::error::TransformError;
use crate::import::validate_cell_budget;
use crate::sheet_helpers::{
    bounded_prefixed_title, count_mv_row_occupied, is_occupied, mv_cell_level_token, mv_row_count, non_empty_or, parse_numeric_row_spacing,
    set_dataset_cell, set_x_cell, validate_title_slice,
};

const MAX_EXACT_F64_COUNT: u64 = 1_u64 << 53;
const MAX_PREVIEW_DATASET_NAMES: usize = 8;

/// Subcolumn alignment mode for [`MvPivotPlan::Grouped`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum GroupedSubcolAlign {
    /// Explicit replicate identifier column (numeric or categorical/text).
    Replicate(usize),
    /// Subject/block identifier column aligning matched replicates across factor cells.
    Subject(usize),
}

/// Resolved column-role plan for pivoting a [`MultipleVariablesTable`] into a target archetype.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MvPivotPlan {
    /// Pivot `(X, Response, optional Group, optional Replicate)` into [`TableArchetype::Xy`].
    Xy {
        /// Independent *X* variable column index.
        x_col: usize,
        /// Numeric *Y* response variable column index.
        response_col: usize,
        /// Optional grouping variable creating one data set per level (`None` creates a single `Y` data set).
        group_col: Option<usize>,
        /// Optional replicate identifier variable creating replicate subcolumns.
        replicate_col: Option<usize>,
    },
    /// Unstack `(Group, Response, optional Subject, optional RowTitle)` into [`TableArchetype::Column`].
    Column {
        /// Grouping variable producing one output column per level.
        group_col: usize,
        /// Numeric response variable column index.
        response_col: usize,
        /// Optional subject/block identifier column aligning matched rows across groups.
        subject_col: Option<usize>,
        /// Optional custom row-title column.
        row_title_col: Option<usize>,
    },
    /// Pivot `(RowFactor, ColFactor, Response, optional Replicate/Subject)` into [`TableArchetype::Grouped`].
    Grouped {
        /// Row-factor variable column index.
        row_factor_col: usize,
        /// Column-factor variable column index.
        col_factor_col: usize,
        /// Numeric response variable column index.
        response_col: usize,
        /// Optional replicate or subject subcolumn alignment variable (`None` packs replicates in row order).
        subcol_align: Option<GroupedSubcolAlign>,
    },
    /// Cross-tabulate `(RowFactor, ColFactor, optional Count)` into [`TableArchetype::Contingency`].
    Contingency {
        /// Row-factor variable column index.
        row_factor_col: usize,
        /// Column-factor variable column index.
        col_factor_col: usize,
        /// Optional non-negative integer count variable (`None` counts `1` per valid row).
        count_col: Option<usize>,
    },
}

/// Formatting options applied when constructing output sheet titles during [`execute_mv_pivot`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct MvPivotOptions {
    /// When `true`, prefixes output row/column level labels with `<Variable Title>: `.
    pub include_variable_name_prefixes: bool,
}

/// Result produced by [`execute_mv_pivot`].
#[derive(Debug, Clone, PartialEq)]
pub struct MvPivotOutput {
    /// Constructed target [`TableArchetype`].
    pub archetype: TableArchetype,
    /// Mapping from source `(row, col, 0)` coordinates on the input `MultipleVariablesTable` to destination coordinates.
    pub coord_map: BTreeMap<CellCoord, CellCoord>,
    /// Count of occupied cells preserved in `archetype`.
    pub preserved_cells: usize,
    /// Count of occupied cells dropped during pivoting.
    pub dropped_cells: usize,
    /// Count of `excluded == true` cells preserved in `archetype`.
    pub preserved_exclusions: usize,
    /// `true` when structural/metadata loss occurred.
    pub schema_lossy: bool,
    /// Non-fatal warnings (duplicate averaging, replicate collisions, unbalanced slots, skipped rows).
    pub warnings: Vec<String>,
}

/// Lightweight output-shape preview returned by [`preview_mv_extract_shape`] for interactive UI feedback.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MvPivotShapePreview {
    /// Target table archetype (`Xy`, `Column`, `Grouped`, or `Contingency`).
    pub target_kind: TableKind,
    /// Number of rows in the pivoted output table.
    pub row_count: usize,
    /// Number of output data-set columns.
    pub dataset_count: usize,
    /// Number of subcolumns per data set (`1` when unstacked/single).
    pub subcolumn_count: usize,
    /// Sample of up to eight output data-set titles.
    pub dataset_names_sample: Vec<String>,
    /// Non-fatal warnings generated while computing the pivot shape.
    pub warnings: Vec<String>,
}

/// Return all source variable column indices referenced by `plan` (in canonical role order, deduplicated).
#[must_use]
pub fn mv_pivot_plan_bound_cols(plan: &MvPivotPlan) -> Vec<usize> {
    let mut cols = Vec::with_capacity(4);
    let mut push_unique = |c: usize| {
        if !cols.contains(&c) {
            cols.push(c);
        }
    };
    match *plan {
        MvPivotPlan::Xy { x_col, response_col, group_col, replicate_col } => {
            push_unique(x_col);
            push_unique(response_col);
            if let Some(gc) = group_col {
                push_unique(gc);
            }
            if let Some(rc) = replicate_col {
                push_unique(rc);
            }
        }
        MvPivotPlan::Column { group_col, response_col, subject_col, row_title_col } => {
            push_unique(group_col);
            push_unique(response_col);
            if let Some(sc) = subject_col {
                push_unique(sc);
            }
            if let Some(rtc) = row_title_col {
                push_unique(rtc);
            }
        }
        MvPivotPlan::Grouped { row_factor_col, col_factor_col, response_col, subcol_align } => {
            push_unique(row_factor_col);
            push_unique(col_factor_col);
            push_unique(response_col);
            match subcol_align {
                Some(GroupedSubcolAlign::Replicate(c) | GroupedSubcolAlign::Subject(c)) => push_unique(c),
                None => {}
            }
        }
        MvPivotPlan::Contingency { row_factor_col, col_factor_col, count_col } => {
            push_unique(row_factor_col);
            push_unique(col_factor_col);
            if let Some(cc) = count_col {
                push_unique(cc);
            }
        }
    }
    cols
}

/// Resolve an [`ExtractRoleBindings`] + target [`TableKind`] against `mv` into a validated [`MvPivotPlan`].
pub fn resolve_mv_pivot_plan(
    mv: &MultipleVariablesTable,
    target_kind: TableKind,
    roles: &ExtractRoleBindings,
    row_title_col: Option<usize>,
) -> Result<MvPivotPlan, TransformError> {
    if mv.variables.is_empty() {
        return Err(TransformError::InvalidInput { message: String::from("MultipleVariables table has no variables") });
    }
    let resolve_opt = |role_name: &str, opt: Option<&ExtractColumnRef>| -> Result<Option<usize>, TransformError> {
        match opt {
            Some(col_ref) => resolve_column_ref(mv, role_name, col_ref).map(Some),
            None => Ok(None),
        }
    };
    let require = |role_name: &str, opt: Option<&ExtractColumnRef>, target_label: &str| -> Result<usize, TransformError> {
        let Some(col_ref) = opt else {
            return Err(TransformError::InvalidSpec { message: format!("{target_label} extraction requires a `{role_name}` variable binding") });
        };
        resolve_column_ref(mv, role_name, col_ref)
    };

    match target_kind {
        TableKind::Xy => {
            let x_col = require("x", roles.x.as_ref(), "XY")?;
            let response_col = require("response", roles.response.as_ref(), "XY")?;
            let group_col = resolve_opt("group", roles.group.as_ref())?;
            let replicate_col = resolve_opt("replicate", roles.replicate.as_ref())?;
            ensure_disjoint_roles(mv, &[("x", Some(x_col)), ("response", Some(response_col)), ("group", group_col), ("replicate", replicate_col)])?;
            Ok(MvPivotPlan::Xy { x_col, response_col, group_col, replicate_col })
        }
        TableKind::Column => {
            let group_col = require("group", roles.group.as_ref(), "Column")?;
            let response_col = require("response", roles.response.as_ref(), "Column")?;
            let subject_col = resolve_opt("subject", roles.subject.as_ref())?;
            if let Some(rtc) = row_title_col
                && rtc >= mv.variables.len()
            {
                return Err(TransformError::InvalidSpec {
                    message: format!("row_title_column index {rtc} exceeds variable count {}", mv.variables.len()),
                });
            }
            ensure_disjoint_roles(mv, &[("group", Some(group_col)), ("response", Some(response_col)), ("subject", subject_col)])?;
            if let Some(rtc) = row_title_col
                && (rtc == group_col || rtc == response_col)
            {
                let title = mv.variables.get(rtc).map_or("", |v| v.title.as_str());
                return Err(TransformError::InvalidSpec {
                    message: format!("row_title_column `{title}` cannot be the same as `group` or `response`"),
                });
            }
            Ok(MvPivotPlan::Column { group_col, response_col, subject_col, row_title_col })
        }
        TableKind::Grouped => {
            let row_factor_col = require("row_factor", roles.row_factor.as_ref(), "Grouped")?;
            let col_factor_col = require("column_factor", roles.column_factor.as_ref(), "Grouped")?;
            let response_col = require("response", roles.response.as_ref(), "Grouped")?;
            if roles.replicate.is_some() && roles.subject.is_some() {
                return Err(TransformError::InvalidSpec {
                    message: String::from("Grouped extraction cannot bind both `subject` and `replicate` roles simultaneously"),
                });
            }
            let rep_col = resolve_opt("replicate", roles.replicate.as_ref())?;
            let subj_col = resolve_opt("subject", roles.subject.as_ref())?;
            ensure_disjoint_roles(
                mv,
                &[
                    ("row_factor", Some(row_factor_col)),
                    ("column_factor", Some(col_factor_col)),
                    ("response", Some(response_col)),
                    ("replicate", rep_col),
                    ("subject", subj_col),
                ],
            )?;
            let subcol_align = rep_col.map(GroupedSubcolAlign::Replicate).or_else(|| subj_col.map(GroupedSubcolAlign::Subject));
            Ok(MvPivotPlan::Grouped { row_factor_col, col_factor_col, response_col, subcol_align })
        }
        TableKind::Contingency => {
            let row_factor_col = require("row_factor", roles.row_factor.as_ref(), "Contingency")?;
            let col_factor_col = require("column_factor", roles.column_factor.as_ref(), "Contingency")?;
            let count_col = resolve_opt("response", roles.response.as_ref())?;
            ensure_disjoint_roles(mv, &[("row_factor", Some(row_factor_col)), ("column_factor", Some(col_factor_col)), ("response", count_col)])?;
            Ok(MvPivotPlan::Contingency { row_factor_col, col_factor_col, count_col })
        }
        other => Err(TransformError::InvalidSpec {
            message: format!("explicit variable role bindings are supported for XY, Column, Grouped, and Contingency targets, not {}", other.label()),
        }),
    }
}

/// Compute a lightweight output-shape preview for a [`MultipleVariablesTable`] extraction plan
/// without allocating full output cell grids.
pub fn preview_mv_extract_shape(
    mv: &MultipleVariablesTable,
    target_kind: TableKind,
    roles: &ExtractRoleBindings,
    options: &MvPivotOptions,
) -> Result<MvPivotShapePreview, TransformError> {
    preview_mv_pivot(mv, resolve_mv_pivot_plan(mv, target_kind, roles, None)?, options)
}

pub(crate) fn preview_mv_pivot(
    mv: &MultipleVariablesTable,
    plan: MvPivotPlan,
    options: &MvPivotOptions,
) -> Result<MvPivotShapePreview, TransformError> {
    match plan {
        MvPivotPlan::Xy { x_col, response_col, group_col, replicate_col } => {
            let prep = prepare_xy_pivot(mv, x_col, response_col, group_col, replicate_col, options)?;
            Ok(MvPivotShapePreview {
                target_kind: TableKind::Xy,
                row_count: prep.n_rows,
                dataset_count: prep.dataset_titles.len(),
                subcolumn_count: prep.max_reps,
                dataset_names_sample: prep.dataset_titles.into_iter().take(MAX_PREVIEW_DATASET_NAMES).collect(),
                warnings: prep.warnings,
            })
        }
        MvPivotPlan::Column { group_col, response_col, subject_col, row_title_col } => {
            let prep = prepare_column_pivot(mv, group_col, response_col, subject_col, row_title_col, options, false)?;
            Ok(MvPivotShapePreview {
                target_kind: TableKind::Column,
                row_count: prep.row_count(),
                dataset_count: prep.group_titles.len(),
                subcolumn_count: 1,
                dataset_names_sample: prep.group_titles.into_iter().take(MAX_PREVIEW_DATASET_NAMES).collect(),
                warnings: prep.warnings,
            })
        }
        MvPivotPlan::Grouped { row_factor_col, col_factor_col, response_col, subcol_align } => {
            let prep = prepare_grouped_pivot(mv, row_factor_col, col_factor_col, response_col, subcol_align, options, false)?;
            Ok(MvPivotShapePreview {
                target_kind: TableKind::Grouped,
                row_count: prep.row_titles.len(),
                dataset_count: prep.col_titles.len(),
                subcolumn_count: prep.max_reps,
                dataset_names_sample: prep.col_titles.into_iter().take(MAX_PREVIEW_DATASET_NAMES).collect(),
                warnings: prep.warnings,
            })
        }
        MvPivotPlan::Contingency { row_factor_col, col_factor_col, count_col } => {
            let prep = prepare_contingency_pivot(mv, row_factor_col, col_factor_col, count_col, options)?;
            Ok(MvPivotShapePreview {
                target_kind: TableKind::Contingency,
                row_count: prep.row_titles.len(),
                dataset_count: prep.col_titles.len(),
                subcolumn_count: 1,
                dataset_names_sample: prep.col_titles.into_iter().take(MAX_PREVIEW_DATASET_NAMES).collect(),
                warnings: prep.warnings,
            })
        }
    }
}

/// Execute a validated [`MvPivotPlan`] against `mv` and return the pivoted archetype with coordinate
/// remapping, cell-preservation accounting, and diagnostics.
pub fn execute_mv_pivot(mv: &MultipleVariablesTable, plan: MvPivotPlan, options: &MvPivotOptions) -> Result<MvPivotOutput, TransformError> {
    execute_mv_pivot_with_subject_policy(mv, plan, options, false)
}

// Role-free saved analyses use the original active observations and entry ordering.
pub(crate) fn execute_legacy_subject_pivot(
    mv: &MultipleVariablesTable,
    plan: MvPivotPlan,
    options: &MvPivotOptions,
) -> Result<MvPivotOutput, TransformError> {
    execute_mv_pivot_with_subject_policy(mv, plan, options, true)
}

fn execute_mv_pivot_with_subject_policy(
    mv: &MultipleVariablesTable,
    plan: MvPivotPlan,
    options: &MvPivotOptions,
    legacy_subjects: bool,
) -> Result<MvPivotOutput, TransformError> {
    if mv.variables.is_empty() {
        return Err(TransformError::InvalidInput { message: String::from("MultipleVariables table has no variables") });
    }
    validate_plan_indices(mv, &plan)?;
    match plan {
        MvPivotPlan::Xy { x_col, response_col, group_col, replicate_col } => {
            execute_xy_pivot(mv, x_col, response_col, group_col, replicate_col, options)
        }
        MvPivotPlan::Column { group_col, response_col, subject_col, row_title_col } => {
            execute_column_pivot(mv, group_col, response_col, subject_col, row_title_col, options, legacy_subjects)
        }
        MvPivotPlan::Grouped { row_factor_col, col_factor_col, response_col, subcol_align } => {
            execute_grouped_pivot(mv, row_factor_col, col_factor_col, response_col, subcol_align, options, legacy_subjects)
        }
        MvPivotPlan::Contingency { row_factor_col, col_factor_col, count_col } => {
            execute_contingency_pivot(mv, row_factor_col, col_factor_col, count_col, options)
        }
    }
}

fn resolve_column_ref(mv: &MultipleVariablesTable, role_name: &str, col_ref: &ExtractColumnRef) -> Result<usize, TransformError> {
    match col_ref {
        ExtractColumnRef::Index(idx) => {
            if *idx >= mv.variables.len() {
                return Err(TransformError::InvalidSpec {
                    message: format!("role `{role_name}` column index {idx} exceeds variable count {}", mv.variables.len()),
                });
            }
            Ok(*idx)
        }
        ExtractColumnRef::Name(raw_name) => {
            let needle = raw_name.trim();
            if needle.is_empty() {
                return Err(TransformError::InvalidSpec { message: format!("role `{role_name}` variable name must not be empty") });
            }
            let exact: Vec<usize> = mv.variables.iter().enumerate().filter(|(_, v)| v.title.trim() == needle).map(|(i, _)| i).collect();
            match exact.as_slice() {
                [only] => return Ok(*only),
                [] => {}
                many => {
                    return Err(TransformError::InvalidSpec {
                        message: format!("ambiguous variable name `{needle}` for role `{role_name}` (matches {} columns)", many.len()),
                    });
                }
            }
            let ci: Vec<usize> =
                mv.variables.iter().enumerate().filter(|(_, v)| v.title.trim().eq_ignore_ascii_case(needle)).map(|(i, _)| i).collect();
            match ci.as_slice() {
                [only] => Ok(*only),
                [] => Err(TransformError::InvalidSpec { message: format!("variable `{needle}` bound to role `{role_name}` was not found") }),
                many => Err(TransformError::InvalidSpec {
                    message: format!("ambiguous variable name `{needle}` for role `{role_name}` (matches {} columns)", many.len()),
                }),
            }
        }
    }
}

fn ensure_disjoint_roles(mv: &MultipleVariablesTable, pairs: &[(&str, Option<usize>)]) -> Result<(), TransformError> {
    let mut seen: BTreeMap<usize, &str> = BTreeMap::new();
    for &(role_name, col_opt) in pairs {
        let Some(col) = col_opt else {
            continue;
        };
        if let Some(&prev_role) = seen.get(&col) {
            let title = mv.variables.get(col).map_or("", |v| v.title.as_str());
            return Err(TransformError::InvalidSpec {
                message: format!("column `{title}` ({col}) cannot be bound to both `{prev_role}` and `{role_name}`"),
            });
        }
        seen.insert(col, role_name);
    }
    Ok(())
}

fn validate_plan_indices(mv: &MultipleVariablesTable, plan: &MvPivotPlan) -> Result<(), TransformError> {
    let n = mv.variables.len();
    for c in mv_pivot_plan_bound_cols(plan) {
        if c >= n {
            return Err(TransformError::InvalidSpec { message: format!("column index {c} exceeds variable count {n}") });
        }
    }
    match *plan {
        MvPivotPlan::Xy { x_col, response_col, group_col, replicate_col } => {
            ensure_disjoint_roles(mv, &[("x", Some(x_col)), ("response", Some(response_col)), ("group", group_col), ("replicate", replicate_col)])
        }
        MvPivotPlan::Column { group_col, response_col, subject_col, row_title_col } => {
            ensure_disjoint_roles(mv, &[("group", Some(group_col)), ("response", Some(response_col)), ("subject", subject_col)])?;
            if let Some(rtc) = row_title_col
                && (rtc == group_col || rtc == response_col)
            {
                return Err(TransformError::InvalidSpec { message: format!("row_title_column ({rtc}) cannot equal group_col or response_col") });
            }
            Ok(())
        }
        MvPivotPlan::Grouped { row_factor_col, col_factor_col, response_col, subcol_align } => ensure_disjoint_roles(
            mv,
            &[
                ("row_factor", Some(row_factor_col)),
                ("column_factor", Some(col_factor_col)),
                ("response", Some(response_col)),
                (
                    "subcol_align",
                    subcol_align.map(|a| match a {
                        GroupedSubcolAlign::Replicate(c) | GroupedSubcolAlign::Subject(c) => c,
                    }),
                ),
            ],
        ),
        MvPivotPlan::Contingency { row_factor_col, col_factor_col, count_col } => {
            ensure_disjoint_roles(mv, &[("row_factor", Some(row_factor_col)), ("column_factor", Some(col_factor_col)), ("count", count_col)])
        }
    }
}

// ============================================================================
// Shared cell, level-ordering, and replicate slotting helpers
// ============================================================================

fn mv_cell_at(mv: &MultipleVariablesTable, col: usize, row: usize) -> Cell {
    mv.variables.get(col).and_then(|v| v.cells.get(row)).cloned().unwrap_or_default()
}

fn normalize_level_token(tok: String) -> String {
    if tok == "-0" { String::from("0") } else { tok }
}

/// Order `active_levels` using `VariableColumn::ordered_levels()` (honoring `table.setCategoricalOrder`).
fn ordered_active_levels(var: &VariableColumn, active_levels: &BTreeSet<String>) -> Vec<String> {
    let mut out = Vec::with_capacity(active_levels.len());
    let mut seen = BTreeSet::new();
    for summary in var.ordered_levels() {
        let tok = normalize_level_token(summary.level);
        if active_levels.contains(&tok) && seen.insert(tok.clone()) {
            out.push(tok);
        }
    }
    for tok in active_levels {
        if seen.insert(tok.clone()) {
            out.push(tok.clone());
        }
    }
    out
}

fn ordered_subject_levels(var: &VariableColumn, levels: BTreeMap<String, usize>, legacy_subjects: bool) -> Vec<String> {
    if legacy_subjects {
        let mut entries: Vec<_> = levels.into_iter().collect();
        entries.sort_by_key(|(_, row)| *row);
        entries.into_iter().map(|(level, _)| level).collect()
    } else {
        ordered_active_levels(var, &levels.into_keys().collect())
    }
}

fn format_level_label(var_title: &str, level: &str, include_prefix: bool) -> String {
    if include_prefix && !var_title.trim().is_empty() {
        bounded_prefixed_title(var_title, level, MAX_TITLE_BYTES)
    } else {
        truncate_utf8_to_bytes(level, MAX_TITLE_BYTES).to_owned()
    }
}

enum ParsedNumericResponse {
    Valid(Cell),
    Empty,
    InvalidNonNumericOrNonFinite,
}

fn parse_numeric_response_cell(cell: &Cell) -> ParsedNumericResponse {
    match &cell.value {
        CellValue::Number(v) if v.is_finite() => {
            ParsedNumericResponse::Valid(Cell { value: CellValue::Number(normalize_zero(*v)), excluded: cell.excluded })
        }
        CellValue::Number(_) => ParsedNumericResponse::InvalidNonNumericOrNonFinite,
        CellValue::Text(s) if !s.trim().is_empty() => ParsedNumericResponse::InvalidNonNumericOrNonFinite,
        CellValue::Text(_) | CellValue::Empty => {
            if cell.excluded {
                ParsedNumericResponse::InvalidNonNumericOrNonFinite
            } else {
                ParsedNumericResponse::Empty
            }
        }
    }
}

fn is_categorical_or_text_replicate(var: &VariableColumn) -> bool {
    if matches!(var.role, VariableRole::Categorical | VariableRole::Label) {
        return true;
    }
    if var.level_order != LevelOrderSpec::default() {
        return true;
    }
    if !var.role_inferred {
        return false;
    }
    var.cells.iter().any(|c| matches!(&c.value, CellValue::Text(s) if !s.trim().is_empty()))
}

#[derive(Clone)]
enum ReplicateSlotKey {
    Numeric(f64),
    Categorical(usize),
}

struct ReplicateSlotMapper {
    one_based_int: bool,
    zero_based_int: bool,
    rank_by_bits: BTreeMap<u64, usize>,
}

impl ReplicateSlotMapper {
    fn from_values<I: IntoIterator<Item = f64>>(vals: I) -> Self {
        let mut sorted: Vec<f64> = vals.into_iter().filter(|v| v.is_finite()).map(normalize_zero).collect();
        sorted.sort_by(f64::total_cmp);
        sorted.dedup_by(|a, b| a.to_bits() == b.to_bits());
        let all_int = sorted.iter().all(|&v| v.fract() == 0.0 && v >= 0.0 && v <= (MAX_SUBCOLUMNS as f64));
        let one_based_int = !sorted.is_empty() && all_int && sorted.iter().all(|&v| v >= 1.0);
        let zero_based_int = !one_based_int && !sorted.is_empty() && all_int && sorted.iter().all(|&v| v < (MAX_SUBCOLUMNS as f64));
        let rank_by_bits = sorted.into_iter().enumerate().map(|(idx, v)| (v.to_bits(), idx)).collect();
        Self { one_based_int, zero_based_int, rank_by_bits }
    }

    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    fn slot_for(&self, v: f64) -> Option<usize> {
        if !v.is_finite() {
            return None;
        }
        let norm = normalize_zero(v);
        if self.one_based_int {
            return Some((norm as usize).saturating_sub(1));
        }
        if self.zero_based_int {
            return Some(norm as usize);
        }
        self.rank_by_bits.get(&norm.to_bits()).copied()
    }
}

type RepBucketMap<T> = BTreeMap<(usize, usize), Vec<(Option<ReplicateSlotKey>, usize, T)>>;
type SlottedBucketMap<T> = BTreeMap<(usize, usize), Vec<(usize, usize, T)>>;
type AssignedBucketSlots<T> = Result<(Vec<(usize, usize, T)>, usize), TransformError>;
type SubjectObsMap<K> = BTreeMap<K, Vec<(usize, f64, bool)>>;

fn assign_bucket_slots<T>(
    mut entries: Vec<(Option<ReplicateSlotKey>, usize, T)>,
    num_mapper: Option<&ReplicateSlotMapper>,
    reserved_slots: usize,
) -> AssignedBucketSlots<T> {
    entries.sort_by(|a, b| match (&a.0, &b.0) {
        (Some(ReplicateSlotKey::Numeric(ra)), Some(ReplicateSlotKey::Numeric(rb))) => ra.total_cmp(rb).then_with(|| a.1.cmp(&b.1)),
        (Some(ReplicateSlotKey::Categorical(ia)), Some(ReplicateSlotKey::Categorical(ib))) => ia.cmp(ib).then_with(|| a.1.cmp(&b.1)),
        (Some(_), None) => std::cmp::Ordering::Less,
        (None, Some(_)) => std::cmp::Ordering::Greater,
        _ => a.1.cmp(&b.1),
    });

    let mut used = BTreeSet::new();
    let mut placed = Vec::with_capacity(entries.len());
    let mut colliding = Vec::new();
    let mut unkeyed = Vec::new();

    for (rep_opt, old_row, item) in entries {
        let desired_slot = match rep_opt {
            Some(ReplicateSlotKey::Numeric(rep)) => num_mapper.and_then(|m| m.slot_for(rep)),
            Some(ReplicateSlotKey::Categorical(slot)) => Some(slot),
            None => None,
        };
        if let Some(slot) = desired_slot {
            if slot >= MAX_SUBCOLUMNS {
                return Err(DocError::TooManySubcolumns { count: slot + 1, max: MAX_SUBCOLUMNS }.into());
            }
            if used.insert(slot) {
                placed.push((slot, old_row, item));
            } else {
                colliding.push((slot, old_row, item));
            }
        } else {
            unkeyed.push((old_row, item));
        }
    }

    let collisions = colliding.len();
    let mut next_collision = reserved_slots;
    for (desired_slot, old_row, item) in colliding {
        let mut s = desired_slot.saturating_add(1).max(next_collision);
        loop {
            if s >= MAX_SUBCOLUMNS {
                return Err(DocError::TooManySubcolumns { count: s + 1, max: MAX_SUBCOLUMNS }.into());
            }
            if used.insert(s) {
                break;
            }
            s += 1;
        }
        next_collision = s.saturating_add(1);
        placed.push((s, old_row, item));
    }

    let mut next_free = next_collision;
    for (old_row, item) in unkeyed {
        loop {
            if next_free >= MAX_SUBCOLUMNS {
                return Err(DocError::TooManySubcolumns { count: next_free + 1, max: MAX_SUBCOLUMNS }.into());
            }
            if used.insert(next_free) {
                break;
            }
            next_free += 1;
        }
        placed.push((next_free, old_row, item));
        next_free += 1;
    }

    placed.sort_by_key(|(s, _, _)| *s);
    Ok((placed, collisions))
}

fn slot_buckets<T>(buckets: RepBucketMap<T>, use_numeric_mapper: bool) -> Result<(SlottedBucketMap<T>, usize, usize, usize), TransformError> {
    let mapper = use_numeric_mapper.then(|| {
        ReplicateSlotMapper::from_values(buckets.values().flat_map(|entries| {
            entries.iter().filter_map(|(k, _, _)| match k {
                Some(ReplicateSlotKey::Numeric(v)) => Some(*v),
                _ => None,
            })
        }))
    });

    // Reserve every named slot across the pivot, even when it is absent in this bucket.
    let reserved_slots = buckets
        .values()
        .flatten()
        .filter_map(|(key, _, _)| match key.as_ref()? {
            ReplicateSlotKey::Numeric(rep) => mapper.as_ref()?.slot_for(*rep),
            ReplicateSlotKey::Categorical(slot) => Some(*slot),
        })
        .max()
        .map_or(0, |slot| slot + 1);
    let mut assigned_buckets: SlottedBucketMap<T> = BTreeMap::new();
    let mut max_reps = 1_usize;
    let mut total_collisions = 0_usize;

    for (key, entries) in buckets {
        let (assigned, collisions) = assign_bucket_slots(entries, mapper.as_ref(), reserved_slots)?;
        total_collisions += collisions;
        if let Some(bucket_max) = assigned.iter().map(|(s, _, _)| s + 1).max() {
            max_reps = max_reps.max(bucket_max);
        }
        assigned_buckets.insert(key, assigned);
    }

    let mut unbalanced_cells = 0_usize;
    if max_reps >= 2 {
        for assigned in assigned_buckets.values() {
            if assigned.len() < max_reps {
                unbalanced_cells += 1;
            }
        }
    }

    Ok((assigned_buckets, max_reps, total_collisions, unbalanced_cells))
}

fn build_padded_subcolumn_titles(base_labels: &[String], max_reps: usize) -> Vec<String> {
    if base_labels.is_empty() {
        return Vec::new();
    }
    let mut out: Vec<_> = base_labels.iter().take(max_reps).map(|label| truncate_utf8_to_bytes(label, MAX_TITLE_BYTES).to_owned()).collect();
    let mut used: BTreeSet<_> = out.iter().cloned().collect();
    let mut extra = 1;
    while out.len() < max_reps {
        let title = format!("Extra observation {extra}");
        extra += 1;
        if used.insert(title.clone()) {
            out.push(title);
        }
    }
    out
}

fn count_exclusions_in_datasets(data_sets: &[DataSetColumn]) -> usize {
    data_sets.iter().map(|ds| ds.cells.iter().flat_map(|r| r.iter()).filter(|c| c.excluded).count()).sum()
}

fn warn_calculated_if_any(mv: &MultipleVariablesTable, col: usize, warnings: &mut Vec<String>) {
    if let Some(var) = mv.variables.get(col)
        && matches!(var.source, VariableSource::Calculated { .. })
    {
        warnings.push(format!("Calculated variable `{}` evaluated/frozen to static cells", var.title));
    }
}

// ============================================================================
// 1. XY pivot
// ============================================================================

struct PreparedXyPivot {
    n_rows: usize,
    max_reps: usize,
    dataset_titles: Vec<String>,
    subcolumn_titles: Vec<String>,
    x_title: String,
    sorted_x_keys: Vec<f64>,
    sorted_x_excluded: Vec<bool>,
    remap_x: Vec<usize>,
    assigned_buckets: SlottedBucketMap<(Cell, bool)>,
    preserved_header_cells: usize,
    dropped_cells: usize,
    schema_lossy: bool,
    warnings: Vec<String>,
}

fn prepare_xy_pivot(
    mv: &MultipleVariablesTable,
    x_col: usize,
    response_col: usize,
    group_col: Option<usize>,
    replicate_col: Option<usize>,
    options: &MvPivotOptions,
) -> Result<PreparedXyPivot, TransformError> {
    let rows = mv_row_count(mv);
    let bound_cols: Vec<usize> = [Some(x_col), Some(response_col), group_col, replicate_col].into_iter().flatten().collect();
    let x_var = mv
        .variables
        .get(x_col)
        .ok_or_else(|| TransformError::InvalidSpec { message: format!("x_col index {x_col} exceeds variable count {}", mv.variables.len()) })?;
    let resp_var = mv.variables.get(response_col).ok_or_else(|| TransformError::InvalidSpec {
        message: format!("response_col index {response_col} exceeds variable count {}", mv.variables.len()),
    })?;
    let group_var = group_col
        .map(|gc| {
            mv.variables
                .get(gc)
                .ok_or_else(|| TransformError::InvalidSpec { message: format!("group_col index {gc} exceeds variable count {}", mv.variables.len()) })
        })
        .transpose()?;
    let rep_var = replicate_col
        .map(|rc| {
            mv.variables.get(rc).ok_or_else(|| TransformError::InvalidSpec {
                message: format!("replicate_col index {rc} exceeds variable count {}", mv.variables.len()),
            })
        })
        .transpose()?;

    let rep_is_cat = rep_var.is_some_and(is_categorical_or_text_replicate);

    struct RawXyObs {
        old_r: usize,
        xi: usize,
        group_tok: String,
        rep_tok: Option<String>,
        rep_num: Option<f64>,
        y_cell: Cell,
        x_excluded: bool,
    }

    let mut x_keys: Vec<f64> = Vec::new();
    let mut x_index: BTreeMap<u64, usize> = BTreeMap::new();
    let mut x_any_active: BTreeSet<usize> = BTreeSet::new();
    let mut x_any_excluded: BTreeSet<usize> = BTreeSet::new();
    let mut active_groups: BTreeSet<String> = BTreeSet::new();
    let mut active_cat_reps: BTreeSet<String> = BTreeSet::new();
    let mut raw_obs: Vec<RawXyObs> = Vec::new();

    let mut dropped_cells = 0_usize;
    let mut preserved_header_cells = 0_usize;
    let mut schema_lossy = false;
    let mut warnings = Vec::new();

    let mut skipped_x_or_group = 0_usize;
    let mut skipped_bad_response = 0_usize;
    let mut skipped_bad_cat_rep = 0_usize;
    let mut bad_num_rep = 0_usize;

    let single_group_title = non_empty_or(&resp_var.title, "Y");

    for r in 0..rows {
        let x_cell = x_var.cells.get(r);
        let xv_opt = x_cell.and_then(|c| c.value.finite_f64());
        let g_tok_opt = match group_var {
            Some(gv) => mv_cell_level_token(gv.cells.get(r)),
            None => Some(single_group_title.clone()),
        };

        let (Some(xv), Some(g_tok)) = (xv_opt, g_tok_opt) else {
            let skipped = count_mv_row_occupied(mv, bound_cols.iter().copied(), r);
            if skipped > 0 {
                dropped_cells += skipped;
                schema_lossy = true;
                skipped_x_or_group += skipped;
            }
            continue;
        };

        let y_raw = mv_cell_at(mv, response_col, r);
        let y_cell = match parse_numeric_response_cell(&y_raw) {
            ParsedNumericResponse::Valid(c) => c,
            ParsedNumericResponse::Empty => Cell::empty(),
            ParsedNumericResponse::InvalidNonNumericOrNonFinite => {
                let skipped = count_mv_row_occupied(mv, bound_cols.iter().copied(), r);
                dropped_cells += skipped.max(1);
                schema_lossy = true;
                skipped_bad_response += 1;
                continue;
            }
        };

        let mut rep_tok = None;
        let mut rep_num = None;
        if let Some(rv) = rep_var {
            let rep_cell = rv.cells.get(r);
            if rep_is_cat {
                let Some(rt) = mv_cell_level_token(rep_cell) else {
                    let skipped = count_mv_row_occupied(mv, bound_cols.iter().copied(), r);
                    if skipped > 0 {
                        dropped_cells += skipped;
                        schema_lossy = true;
                        skipped_bad_cat_rep += 1;
                    }
                    continue;
                };
                active_cat_reps.insert(rt.clone());
                rep_tok = Some(rt);
                preserved_header_cells += 1;
            } else {
                let num_rep = rep_cell.and_then(Cell::active_number);
                if let Some(rv) = num_rep {
                    rep_num = Some(normalize_zero(rv));
                    preserved_header_cells += 1;
                } else if rep_cell.is_some_and(is_occupied) {
                    dropped_cells += 1;
                    schema_lossy = true;
                    bad_num_rep += 1;
                }
            }
        }

        let norm_x = normalize_zero(xv);
        let xi = *x_index.entry(norm_x.to_bits()).or_insert_with(|| {
            let idx = x_keys.len();
            x_keys.push(norm_x);
            idx
        });
        let x_excluded = x_cell.is_some_and(|c| c.excluded);
        if x_excluded {
            x_any_excluded.insert(xi);
        } else {
            x_any_active.insert(xi);
        }

        active_groups.insert(g_tok.clone());
        preserved_header_cells += if group_col.is_some() { 2 } else { 1 };
        raw_obs.push(RawXyObs { old_r: r, xi, group_tok: g_tok, rep_tok, rep_num, y_cell, x_excluded });
    }

    if skipped_x_or_group > 0 {
        warnings.push(format!("Dropped {skipped_x_or_group} cell(s) from rows with missing/non-numeric X or excluded group labels"));
    }
    if skipped_bad_response > 0 {
        warnings
            .push(format!("Skipped {skipped_bad_response} row(s) with non-numeric or non-finite (NaN/Inf) response values in `{}`", resp_var.title));
    }
    if skipped_bad_cat_rep > 0 {
        warnings.push(format!("Skipped {skipped_bad_cat_rep} row(s) with missing or excluded replicate labels"));
    }
    if bad_num_rep > 0 {
        warnings.push(String::from("Non-numeric or excluded replicate values cannot be mapped to explicit replicate slots and were ignored"));
    }

    if active_groups.is_empty() || x_keys.is_empty() {
        return Err(TransformError::InvalidInput { message: String::from("no valid (X, Response) rows available to pivot into XY") });
    }

    let ordered_groups = match group_var {
        Some(gv) => ordered_active_levels(gv, &active_groups),
        None => vec![single_group_title.clone()],
    };
    let group_idx_by_tok: BTreeMap<&str, usize> = ordered_groups.iter().enumerate().map(|(i, s)| (s.as_str(), i)).collect();

    let ordered_cat_reps = match rep_var {
        Some(rv) if rep_is_cat => ordered_active_levels(rv, &active_cat_reps),
        _ => Vec::new(),
    };
    let cat_rep_idx_by_tok: BTreeMap<&str, usize> = ordered_cat_reps.iter().enumerate().map(|(i, s)| (s.as_str(), i)).collect();

    let mut buckets: RepBucketMap<(Cell, bool)> = BTreeMap::new();
    for obs in raw_obs {
        let Some(&gi) = group_idx_by_tok.get(obs.group_tok.as_str()) else {
            continue;
        };
        let key_opt = if let Some(rt) = obs.rep_tok {
            cat_rep_idx_by_tok.get(rt.as_str()).copied().map(ReplicateSlotKey::Categorical)
        } else {
            obs.rep_num.map(ReplicateSlotKey::Numeric)
        };
        buckets.entry((obs.xi, gi)).or_default().push((key_opt, obs.old_r, (obs.y_cell, obs.x_excluded)));
    }

    let mut order: Vec<usize> = (0..x_keys.len()).collect();
    order.sort_by(|&a, &b| x_keys.get(a).copied().unwrap_or(f64::NAN).total_cmp(&x_keys.get(b).copied().unwrap_or(f64::NAN)));
    let mut remap_x = vec![0_usize; x_keys.len()];
    for (new_idx, &old_idx) in order.iter().enumerate() {
        if let Some(slot) = remap_x.get_mut(old_idx) {
            *slot = new_idx;
        }
    }

    let n_rows = order.len();
    let n_cols = ordered_groups.len();
    validate_data_sets(n_cols)?;
    validate_rows(n_rows)?;

    let use_num_mapper = replicate_col.is_some() && !rep_is_cat;
    let (assigned_buckets, mut max_reps, rep_collisions, unbalanced_cells) = slot_buckets(buckets, use_num_mapper)?;
    if rep_is_cat {
        max_reps = max_reps.max(ordered_cat_reps.len());
    }
    if rep_collisions > 0 {
        warnings.push(format!("{rep_collisions} duplicate replicate slot collision(s) moved to separate overflow subcolumns"));
    }
    if unbalanced_cells > 0 {
        warnings.push(format!("Unbalanced replicate counts across {unbalanced_cells} X x group cell(s); missing replicate slots left empty"));
    }
    validate_subcolumns(max_reps)?;

    let dataset_titles: Vec<String> = match group_var {
        Some(gv) => ordered_groups.iter().map(|g| format_level_label(&gv.title, g, options.include_variable_name_prefixes)).collect(),
        None => ordered_groups,
    };
    validate_title_slice(&dataset_titles)?;
    let subcolumn_titles = if rep_is_cat { build_padded_subcolumn_titles(&ordered_cat_reps, max_reps) } else { Vec::new() };
    validate_title_slice(&subcolumn_titles)?;
    validate_cell_budget(n_rows, n_cols, max_reps, 1, "MultipleVariables XY pivot")?;

    let sorted_x_keys = order.iter().filter_map(|&old_idx| x_keys.get(old_idx).copied()).collect();
    let sorted_x_excluded = order.iter().map(|&old_idx| x_any_excluded.contains(&old_idx) && !x_any_active.contains(&old_idx)).collect();

    Ok(PreparedXyPivot {
        n_rows,
        max_reps,
        dataset_titles,
        subcolumn_titles,
        x_title: non_empty_or(&x_var.title, "X"),
        sorted_x_keys,
        sorted_x_excluded,
        remap_x,
        assigned_buckets,
        preserved_header_cells,
        dropped_cells,
        schema_lossy,
        warnings,
    })
}

fn execute_xy_pivot(
    mv: &MultipleVariablesTable,
    x_col: usize,
    response_col: usize,
    group_col: Option<usize>,
    replicate_col: Option<usize>,
    options: &MvPivotOptions,
) -> Result<MvPivotOutput, TransformError> {
    let mut prep = prepare_xy_pivot(mv, x_col, response_col, group_col, replicate_col, options)?;
    warn_calculated_if_any(mv, response_col, &mut prep.warnings);

    let y_mode = if prep.max_reps == 1 { SubcolumnMode::Single } else { SubcolumnMode::RawReplicates(prep.max_reps) };
    let mut xy =
        XyTable::new_with_x_mode(XColumnMode::Numbers { subcolumn_mode: SubcolumnMode::Single }, y_mode, prep.dataset_titles.len(), prep.n_rows)?;
    xy.x_title = prep.x_title;
    for (new_r, (&xv, &x_excl)) in prep.sorted_x_keys.iter().zip(prep.sorted_x_excluded.iter()).enumerate() {
        set_x_cell(&mut xy, new_r, 0, Cell { value: CellValue::Number(xv), excluded: x_excl });
    }
    for (ds, title) in xy.data_sets.iter_mut().zip(prep.dataset_titles) {
        ds.title = title;
        if !prep.subcolumn_titles.is_empty() {
            ds.subcolumn_titles = prep.subcolumn_titles.clone();
        }
    }

    let mut coord_map = BTreeMap::new();
    let mut preserved = prep.preserved_header_cells;
    for ((old_xi, gi), assigned) in prep.assigned_buckets {
        let Some(&dst_r) = prep.remap_x.get(old_xi) else {
            continue;
        };
        let shared_x_excluded = prep.sorted_x_excluded.get(dst_r).copied().unwrap_or(false);
        for (s, old_r, (mut cell, x_excluded)) in assigned {
            let y_was_excluded = cell.excluded;
            if x_excluded && !shared_x_excluded {
                cell.excluded = true;
                if !y_was_excluded {
                    coord_map.entry(CellCoord::new(old_r, x_col, 0)).or_insert(CellCoord::new(dst_r, gi, s));
                }
            }
            if is_occupied(&cell) {
                preserved += 1;
            }
            set_dataset_cell(&mut xy.data_sets, gi, dst_r, s, cell);
            coord_map.insert(CellCoord::new(old_r, response_col, 0), CellCoord::new(dst_r, gi, s));
        }
    }

    let preserved_exclusions = xy.x_cells.iter().flat_map(|r| r.iter()).filter(|c| c.excluded).count() + count_exclusions_in_datasets(&xy.data_sets);

    Ok(MvPivotOutput {
        archetype: TableArchetype::Xy(xy),
        coord_map,
        preserved_cells: preserved,
        dropped_cells: prep.dropped_cells,
        preserved_exclusions,
        schema_lossy: prep.schema_lossy,
        warnings: prep.warnings,
    })
}

// ============================================================================
// 2. Column pivot (unstacked OR subject-matched)
// ============================================================================

enum PreparedColumnBody {
    Unstacked { buckets: Vec<Vec<(usize, Cell, Option<String>)>>, max_rows: usize },
    Matched { subject_titles: Vec<String>, averaged_cells: BTreeMap<(usize, usize), (Cell, Option<usize>)> },
}

struct PreparedColumnPivot {
    group_titles: Vec<String>,
    body: PreparedColumnBody,
    preserved_header_cells: usize,
    dropped_cells: usize,
    schema_lossy: bool,
    warnings: Vec<String>,
}

impl PreparedColumnPivot {
    fn row_count(&self) -> usize {
        match &self.body {
            PreparedColumnBody::Unstacked { max_rows, .. } => *max_rows,
            PreparedColumnBody::Matched { subject_titles, .. } => subject_titles.len(),
        }
    }
}

fn prepare_column_pivot(
    mv: &MultipleVariablesTable,
    group_col: usize,
    response_col: usize,
    subject_col: Option<usize>,
    row_title_col: Option<usize>,
    options: &MvPivotOptions,
    legacy_subjects: bool,
) -> Result<PreparedColumnPivot, TransformError> {
    let rows = mv_row_count(mv);
    let mut dropped_cells = 0_usize;
    let mut preserved_header_cells = 0_usize;
    let mut schema_lossy = false;
    let mut warnings = Vec::new();
    let mut skipped_bad_response = 0_usize;

    let group_var = mv.variables.get(group_col).ok_or_else(|| TransformError::InvalidSpec {
        message: format!("group_col index {group_col} exceeds variable count {}", mv.variables.len()),
    })?;
    let resp_var = mv.variables.get(response_col).ok_or_else(|| TransformError::InvalidSpec {
        message: format!("response_col index {response_col} exceeds variable count {}", mv.variables.len()),
    })?;
    let row_title_var = row_title_col
        .map(|rtc| {
            mv.variables.get(rtc).ok_or_else(|| TransformError::InvalidSpec {
                message: format!("row_title_col index {rtc} exceeds variable count {}", mv.variables.len()),
            })
        })
        .transpose()?;

    let Some(sc) = subject_col else {
        let mut active_groups = BTreeSet::new();
        let mut raw_by_group: BTreeMap<String, Vec<(usize, Cell, Option<String>)>> = BTreeMap::new();
        let mut skipped_unstack_cells = 0_usize;

        for r in 0..rows {
            let Some(gk) = mv_cell_level_token(group_var.cells.get(r)) else {
                let skipped = count_mv_row_occupied(mv, [group_col, response_col], r);
                if skipped > 0 {
                    dropped_cells += skipped;
                    schema_lossy = true;
                    skipped_unstack_cells += skipped;
                }
                continue;
            };
            let raw_val = mv_cell_at(mv, response_col, r);
            let cell = match parse_numeric_response_cell(&raw_val) {
                ParsedNumericResponse::Valid(c) => c,
                ParsedNumericResponse::Empty => Cell::empty(),
                ParsedNumericResponse::InvalidNonNumericOrNonFinite => {
                    let skipped = count_mv_row_occupied(mv, [group_col, response_col], r);
                    dropped_cells += skipped.max(1);
                    schema_lossy = true;
                    skipped_bad_response += 1;
                    continue;
                }
            };
            let rt = row_title_var.and_then(|rtv| mv_cell_level_token(rtv.cells.get(r)));
            active_groups.insert(gk.clone());
            preserved_header_cells += 1;
            raw_by_group.entry(gk).or_default().push((r, cell, rt));
        }

        if skipped_unstack_cells > 0 {
            warnings.push(format!("Dropped {skipped_unstack_cells} cell(s) from rows with missing or excluded group labels"));
        }
        if skipped_bad_response > 0 {
            warnings.push(format!(
                "Skipped {skipped_bad_response} row(s) with non-numeric or non-finite (NaN/Inf) response values in `{}`",
                resp_var.title
            ));
        }
        if active_groups.is_empty() {
            return Err(TransformError::InvalidInput { message: String::from("no group levels found to unstack into Column table") });
        }

        let ordered_groups = ordered_active_levels(group_var, &active_groups);
        let group_titles: Vec<String> =
            ordered_groups.iter().map(|g| format_level_label(&group_var.title, g, options.include_variable_name_prefixes)).collect();
        let mut buckets = Vec::with_capacity(ordered_groups.len());
        for g in &ordered_groups {
            buckets.push(raw_by_group.remove(g).unwrap_or_default());
        }
        let max_rows = buckets.iter().map(Vec::len).max().unwrap_or(0);
        validate_data_sets(group_titles.len())?;
        validate_rows(max_rows)?;
        validate_title_slice(&group_titles)?;
        validate_cell_budget(max_rows, group_titles.len(), 1, 0, "MultipleVariables Column unstack")?;

        return Ok(PreparedColumnPivot {
            group_titles,
            body: PreparedColumnBody::Unstacked { buckets, max_rows },
            preserved_header_cells,
            dropped_cells,
            schema_lossy,
            warnings,
        });
    };

    // Subject-matched Column pivot
    let subj_var = mv
        .variables
        .get(sc)
        .ok_or_else(|| TransformError::InvalidSpec { message: format!("subject_col index {sc} exceeds variable count {}", mv.variables.len()) })?;
    let bound_cols = [group_col, response_col, sc];
    let mut active_subjects = BTreeMap::new();
    let mut active_groups = BTreeMap::new();
    let mut custom_title_by_subj: BTreeMap<String, String> = BTreeMap::new();
    let mut raw_buckets: SubjectObsMap<(String, String)> = BTreeMap::new();
    let mut skipped_missing_levels = 0_usize;

    for r in 0..rows {
        let (Some(sid), Some(gl)) = (mv_cell_level_token(subj_var.cells.get(r)), mv_cell_level_token(group_var.cells.get(r))) else {
            let skipped = count_mv_row_occupied(mv, bound_cols, r);
            if skipped > 0 {
                dropped_cells += skipped;
                schema_lossy = true;
                skipped_missing_levels += skipped;
            }
            continue;
        };
        let raw_val = mv_cell_at(mv, response_col, r);
        if legacy_subjects && raw_val.active_number().is_none() {
            continue;
        }
        let (val, val_excl) = match parse_numeric_response_cell(&raw_val) {
            ParsedNumericResponse::Valid(c) => match c.value {
                CellValue::Number(v) => (v, c.excluded),
                _ => continue,
            },
            ParsedNumericResponse::Empty => continue,
            ParsedNumericResponse::InvalidNonNumericOrNonFinite => {
                let skipped = count_mv_row_occupied(mv, bound_cols, r);
                dropped_cells += skipped.max(1);
                schema_lossy = true;
                skipped_bad_response += 1;
                continue;
            }
        };

        if let Some(rtv) = row_title_var
            && let Some(lbl) = mv_cell_level_token(rtv.cells.get(r)).or_else(|| legacy_subjects.then(|| sid.clone()))
        {
            custom_title_by_subj.entry(sid.clone()).or_insert(lbl);
        }
        active_subjects.entry(sid.clone()).or_insert(r);
        active_groups.entry(gl.clone()).or_insert(r);
        preserved_header_cells += 2;
        raw_buckets.entry((sid, gl)).or_default().push((r, val, val_excl));
    }

    if !legacy_subjects && skipped_missing_levels > 0 {
        warnings.push(format!("Dropped {skipped_missing_levels} cell(s) from rows with missing or excluded subject/group labels"));
    }
    if !legacy_subjects && skipped_bad_response > 0 {
        warnings
            .push(format!("Skipped {skipped_bad_response} row(s) with non-numeric or non-finite (NaN/Inf) response values in `{}`", resp_var.title));
    }
    if active_subjects.is_empty() || active_groups.is_empty() {
        return Err(TransformError::InvalidInput { message: String::from("no valid subject-group observations available for rearrangement") });
    }

    let ordered_subjects = ordered_subject_levels(subj_var, active_subjects, legacy_subjects);
    let ordered_groups = ordered_subject_levels(group_var, active_groups, legacy_subjects);
    let subject_titles: Vec<String> = ordered_subjects
        .iter()
        .map(|s| {
            let raw = custom_title_by_subj.get(s).map_or(s.as_str(), String::as_str);
            if legacy_subjects { raw.to_owned() } else { truncate_utf8_to_bytes(raw, MAX_TITLE_BYTES).to_owned() }
        })
        .collect();
    let group_titles: Vec<String> =
        ordered_groups.iter().map(|g| format_level_label(&group_var.title, g, options.include_variable_name_prefixes)).collect();

    validate_data_sets(group_titles.len())?;
    validate_rows(subject_titles.len())?;
    validate_title_slice(&group_titles)?;
    validate_title_slice(&subject_titles)?;
    validate_cell_budget(subject_titles.len(), group_titles.len(), 1, 0, "MultipleVariables Column subject pivot")?;

    let mut dup_cells = 0_usize;
    let mut incomplete_subjects = 0_usize;
    let mut averaged_cells = BTreeMap::new();

    for (s_idx, s_tok) in ordered_subjects.iter().enumerate() {
        let mut missing_for_subj = false;
        for (g_idx, g_tok) in ordered_groups.iter().enumerate() {
            let Some(obs_list) = raw_buckets.get(&(s_tok.clone(), g_tok.clone())) else {
                missing_for_subj = true;
                continue;
            };
            let active_vals: Vec<f64> = obs_list.iter().filter(|(_, _, ex)| !*ex).map(|(_, v, _)| *v).collect();
            if !active_vals.is_empty() {
                if active_vals.len() > 1 {
                    dup_cells += 1;
                }
                if let Ok(m) = sum::mean(&active_vals) {
                    let src_row = obs_list.iter().find(|(_, _, ex)| !*ex).map(|(r, _, _)| *r);
                    averaged_cells.insert((s_idx, g_idx), (Cell::number(m), src_row));
                }
            } else if let Some(&(old_r, v, _)) = obs_list.first() {
                averaged_cells.insert((s_idx, g_idx), (Cell { value: CellValue::Number(v), excluded: true }, Some(old_r)));
            } else {
                missing_for_subj = true;
            }
        }
        if missing_for_subj {
            incomplete_subjects += 1;
        }
    }

    if dup_cells > 0 {
        warnings.push(format!("averaged duplicate observations in {dup_cells} subject x group cell(s) during rearrangement"));
    }
    if !legacy_subjects && incomplete_subjects > 0 {
        warnings.push(format!("{incomplete_subjects} subject(s) have incomplete blocks across groups; missing cells left empty"));
    }

    Ok(PreparedColumnPivot {
        group_titles,
        body: PreparedColumnBody::Matched { subject_titles, averaged_cells },
        preserved_header_cells,
        dropped_cells,
        schema_lossy,
        warnings,
    })
}

fn execute_column_pivot(
    mv: &MultipleVariablesTable,
    group_col: usize,
    response_col: usize,
    subject_col: Option<usize>,
    row_title_col: Option<usize>,
    options: &MvPivotOptions,
    legacy_subjects: bool,
) -> Result<MvPivotOutput, TransformError> {
    let mut prep = prepare_column_pivot(mv, group_col, response_col, subject_col, row_title_col, options, legacy_subjects)?;
    if !legacy_subjects {
        warn_calculated_if_any(mv, response_col, &mut prep.warnings);
    }

    let mut coord_map = BTreeMap::new();
    let mut preserved = prep.preserved_header_cells;

    let col_tbl = match prep.body {
        PreparedColumnBody::Unstacked { buckets, max_rows } => {
            let mut tbl =
                ColumnTable::new_with_subcolumns(ColumnDesignHint::UnpairedReplicates, SubcolumnMode::Single, prep.group_titles.len(), max_rows)?;
            let mut row_titles = vec![String::new(); max_rows];
            for (ci, g_name) in prep.group_titles.into_iter().enumerate() {
                if let Some(ds) = tbl.data_sets.get_mut(ci) {
                    ds.title = g_name;
                }
                if let Some(bucket) = buckets.get(ci) {
                    for (dst_r, (old_r, cell, rt)) in bucket.iter().enumerate() {
                        if is_occupied(cell) {
                            preserved += 1;
                        }
                        if let Some(lbl) = rt
                            && let Some(rt_slot) = row_titles.get_mut(dst_r)
                            && rt_slot.is_empty()
                        {
                            *rt_slot = truncate_utf8_to_bytes(lbl, MAX_TITLE_BYTES).to_owned();
                        }
                        set_dataset_cell(&mut tbl.data_sets, ci, dst_r, 0, cell.clone());
                        coord_map.insert(CellCoord::new(*old_r, response_col, 0), CellCoord::new(dst_r, ci, 0));
                    }
                }
            }
            if row_titles.iter().any(|s| !s.is_empty()) {
                tbl.row_titles = row_titles;
                tbl.row_titles_expanded = true;
            }
            tbl
        }
        PreparedColumnBody::Matched { subject_titles, averaged_cells } => {
            let mut tbl = ColumnTable::new(ColumnDesignHint::PairedRepeatedMeasures, prep.group_titles.len(), subject_titles.len())?;
            tbl.row_titles = subject_titles;
            tbl.row_titles_expanded = true;
            for (ds, g_name) in tbl.data_sets.iter_mut().zip(prep.group_titles) {
                ds.title = g_name;
            }
            for ((s_idx, g_idx), (cell, src_row_opt)) in averaged_cells {
                if is_occupied(&cell) {
                    preserved += 1;
                }
                set_dataset_cell(&mut tbl.data_sets, g_idx, s_idx, 0, cell);
                if let Some(old_r) = src_row_opt {
                    coord_map.insert(CellCoord::new(old_r, response_col, 0), CellCoord::new(s_idx, g_idx, 0));
                }
            }
            tbl
        }
    };

    let preserved_exclusions = count_exclusions_in_datasets(&col_tbl.data_sets);
    Ok(MvPivotOutput {
        archetype: TableArchetype::Column(col_tbl),
        coord_map,
        preserved_cells: preserved,
        dropped_cells: prep.dropped_cells,
        preserved_exclusions,
        schema_lossy: prep.schema_lossy,
        warnings: prep.warnings,
    })
}

// ============================================================================
// 3. Grouped pivot (pack / Replicate / Subject)
// ============================================================================

enum PreparedGroupedCells {
    Slotted(SlottedBucketMap<Cell>),
    SubjectMatched(BTreeMap<(usize, usize, usize), (Cell, Option<usize>)>),
}

struct PreparedGroupedPivot {
    row_factor_title: String,
    col_factor_title: String,
    row_titles: Vec<String>,
    row_numeric_spacing: Option<Vec<Option<f64>>>,
    col_titles: Vec<String>,
    subcolumn_titles: Vec<String>,
    max_reps: usize,
    cells: PreparedGroupedCells,
    preserved_header_cells: usize,
    dropped_cells: usize,
    schema_lossy: bool,
    warnings: Vec<String>,
}

fn prepare_grouped_pivot(
    mv: &MultipleVariablesTable,
    row_factor_col: usize,
    col_factor_col: usize,
    response_col: usize,
    subcol_align: Option<GroupedSubcolAlign>,
    options: &MvPivotOptions,
    legacy_subjects: bool,
) -> Result<PreparedGroupedPivot, TransformError> {
    if let Some(GroupedSubcolAlign::Subject(subj_col)) = subcol_align {
        prepare_grouped_subject_pivot(mv, row_factor_col, col_factor_col, response_col, subj_col, options, legacy_subjects)
    } else {
        let rep_col = match subcol_align {
            Some(GroupedSubcolAlign::Replicate(rc)) => Some(rc),
            _ => None,
        };
        prepare_grouped_replicate_pivot(mv, row_factor_col, col_factor_col, response_col, rep_col, options)
    }
}

fn prepare_grouped_subject_pivot(
    mv: &MultipleVariablesTable,
    row_factor_col: usize,
    col_factor_col: usize,
    response_col: usize,
    subj_col: usize,
    options: &MvPivotOptions,
    legacy_subjects: bool,
) -> Result<PreparedGroupedPivot, TransformError> {
    let rows = mv_row_count(mv);
    let bound_cols = [row_factor_col, col_factor_col, response_col, subj_col];

    let mut dropped_cells = 0_usize;
    let mut preserved_header_cells = 0_usize;
    let mut schema_lossy = false;
    let mut warnings = Vec::new();
    let mut skipped_missing_factors = 0_usize;
    let mut skipped_bad_response = 0_usize;

    let mut active_rows = BTreeMap::new();
    let mut active_cols = BTreeMap::new();
    let mut active_subjects = BTreeMap::new();
    let mut raw_buckets: SubjectObsMap<(String, String, String)> = BTreeMap::new();

    let subj_var = mv
        .variables
        .get(subj_col)
        .ok_or_else(|| TransformError::InvalidSpec { message: format!("subj_col index {subj_col} exceeds variable count {}", mv.variables.len()) })?;
    let row_var = mv.variables.get(row_factor_col).ok_or_else(|| TransformError::InvalidSpec {
        message: format!("row_factor_col index {row_factor_col} exceeds variable count {}", mv.variables.len()),
    })?;
    let col_var = mv.variables.get(col_factor_col).ok_or_else(|| TransformError::InvalidSpec {
        message: format!("col_factor_col index {col_factor_col} exceeds variable count {}", mv.variables.len()),
    })?;
    let resp_var = mv.variables.get(response_col).ok_or_else(|| TransformError::InvalidSpec {
        message: format!("response_col index {response_col} exceeds variable count {}", mv.variables.len()),
    })?;

    for r in 0..rows {
        let (Some(sid), Some(rl), Some(cl)) =
            (mv_cell_level_token(subj_var.cells.get(r)), mv_cell_level_token(row_var.cells.get(r)), mv_cell_level_token(col_var.cells.get(r)))
        else {
            let skipped = count_mv_row_occupied(mv, bound_cols, r);
            if skipped > 0 {
                dropped_cells += skipped;
                schema_lossy = true;
                skipped_missing_factors += skipped;
            }
            continue;
        };
        let raw_val = mv_cell_at(mv, response_col, r);
        if legacy_subjects && raw_val.active_number().is_none() {
            continue;
        }
        let (val, val_excl) = match parse_numeric_response_cell(&raw_val) {
            ParsedNumericResponse::Valid(c) => match c.value {
                CellValue::Number(v) => (v, c.excluded),
                _ => continue,
            },
            ParsedNumericResponse::Empty => continue,
            ParsedNumericResponse::InvalidNonNumericOrNonFinite => {
                let skipped = count_mv_row_occupied(mv, bound_cols, r);
                dropped_cells += skipped.max(1);
                schema_lossy = true;
                skipped_bad_response += 1;
                continue;
            }
        };
        active_rows.entry(rl.clone()).or_insert(r);
        active_cols.entry(cl.clone()).or_insert(r);
        active_subjects.entry(sid.clone()).or_insert(r);
        preserved_header_cells += 3;
        raw_buckets.entry((rl, cl, sid)).or_default().push((r, val, val_excl));
    }

    if !legacy_subjects && skipped_missing_factors > 0 {
        warnings.push(format!("Dropped {skipped_missing_factors} cell(s) from rows with missing or excluded factor/subject labels"));
    }
    if !legacy_subjects && skipped_bad_response > 0 {
        warnings
            .push(format!("Skipped {skipped_bad_response} row(s) with non-numeric or non-finite (NaN/Inf) response values in `{}`", resp_var.title));
    }
    if active_rows.is_empty() || active_cols.is_empty() || active_subjects.is_empty() {
        return Err(TransformError::InvalidInput { message: String::from("no valid grouped subject observations available for rearrangement") });
    }

    let ordered_rows = ordered_subject_levels(row_var, active_rows, legacy_subjects);
    let ordered_cols = ordered_subject_levels(col_var, active_cols, legacy_subjects);
    let ordered_subjects = ordered_subject_levels(subj_var, active_subjects, legacy_subjects);
    let max_reps = ordered_subjects.len();
    validate_rows(ordered_rows.len())?;
    validate_data_sets(ordered_cols.len())?;
    validate_subcolumns(max_reps)?;

    let row_numeric_spacing = if legacy_subjects { None } else { parse_numeric_row_spacing(&ordered_rows) };
    let row_titles: Vec<String> =
        ordered_rows.iter().map(|lvl| format_level_label(&row_var.title, lvl, options.include_variable_name_prefixes)).collect();
    let col_titles: Vec<String> =
        ordered_cols.iter().map(|lvl| format_level_label(&col_var.title, lvl, options.include_variable_name_prefixes)).collect();
    let subcolumn_titles: Vec<String> =
        if legacy_subjects { Vec::new() } else { ordered_subjects.iter().map(|s| truncate_utf8_to_bytes(s, MAX_TITLE_BYTES).to_owned()).collect() };
    validate_title_slice(&row_titles)?;
    validate_title_slice(&col_titles)?;
    validate_title_slice(&subcolumn_titles)?;
    validate_cell_budget(row_titles.len(), col_titles.len(), max_reps, 0, "MultipleVariables Grouped subject pivot")?;

    let mut dup_cells = 0_usize;
    let mut missing_slots = 0_usize;
    let mut averaged = BTreeMap::new();
    for (ri, r_tok) in ordered_rows.iter().enumerate() {
        for (ci, c_tok) in ordered_cols.iter().enumerate() {
            for (si, s_tok) in ordered_subjects.iter().enumerate() {
                let Some(obs_list) = raw_buckets.get(&(r_tok.clone(), c_tok.clone(), s_tok.clone())) else {
                    missing_slots += 1;
                    continue;
                };
                let active_vals: Vec<f64> = obs_list.iter().filter(|(_, _, ex)| !*ex).map(|(_, v, _)| *v).collect();
                if !active_vals.is_empty() {
                    if active_vals.len() > 1 {
                        dup_cells += 1;
                    }
                    if let Ok(m) = sum::mean(&active_vals) {
                        let src_row = obs_list.iter().find(|(_, _, ex)| !*ex).map(|(r, _, _)| *r);
                        averaged.insert((ri, ci, si), (Cell::number(m), src_row));
                    }
                } else if let Some(&(old_r, v, _)) = obs_list.first() {
                    averaged.insert((ri, ci, si), (Cell { value: CellValue::Number(v), excluded: true }, Some(old_r)));
                } else {
                    missing_slots += 1;
                }
            }
        }
    }
    if dup_cells > 0 {
        warnings.push(format!("averaged duplicate observations in {dup_cells} row x column x subject cell(s) during rearrangement"));
    }
    if !legacy_subjects && missing_slots > 0 {
        warnings.push(format!("Incomplete subject blocks across {missing_slots} row x column x subject cell(s); missing slots left empty"));
    }

    Ok(PreparedGroupedPivot {
        row_factor_title: row_var.title.clone(),
        col_factor_title: col_var.title.clone(),
        row_titles,
        row_numeric_spacing,
        col_titles,
        subcolumn_titles,
        max_reps,
        cells: PreparedGroupedCells::SubjectMatched(averaged),
        preserved_header_cells,
        dropped_cells,
        schema_lossy,
        warnings,
    })
}

fn prepare_grouped_replicate_pivot(
    mv: &MultipleVariablesTable,
    row_factor_col: usize,
    col_factor_col: usize,
    response_col: usize,
    rep_col: Option<usize>,
    options: &MvPivotOptions,
) -> Result<PreparedGroupedPivot, TransformError> {
    let rows = mv_row_count(mv);
    let mut bound_cols = vec![row_factor_col, col_factor_col, response_col];
    if let Some(rc) = rep_col {
        bound_cols.push(rc);
    }
    let mut dropped_cells = 0_usize;
    let mut preserved_header_cells = 0_usize;
    let mut schema_lossy = false;
    let mut warnings = Vec::new();
    let mut skipped_missing_factors = 0_usize;
    let mut skipped_bad_response = 0_usize;
    let row_var = mv.variables.get(row_factor_col).ok_or_else(|| TransformError::InvalidSpec {
        message: format!("row_factor_col index {row_factor_col} exceeds variable count {}", mv.variables.len()),
    })?;
    let col_var = mv.variables.get(col_factor_col).ok_or_else(|| TransformError::InvalidSpec {
        message: format!("col_factor_col index {col_factor_col} exceeds variable count {}", mv.variables.len()),
    })?;
    let resp_var = mv.variables.get(response_col).ok_or_else(|| TransformError::InvalidSpec {
        message: format!("response_col index {response_col} exceeds variable count {}", mv.variables.len()),
    })?;
    let rep_var = rep_col
        .map(|rc| {
            mv.variables
                .get(rc)
                .ok_or_else(|| TransformError::InvalidSpec { message: format!("rep_col index {rc} exceeds variable count {}", mv.variables.len()) })
        })
        .transpose()?;
    let rep_is_cat = rep_var.is_some_and(is_categorical_or_text_replicate);

    struct RawGroupedObs {
        old_r: usize,
        row_tok: String,
        col_tok: String,
        rep_tok: Option<String>,
        rep_num: Option<f64>,
        cell: Cell,
    }

    let mut active_rows = BTreeSet::new();
    let mut active_cols = BTreeSet::new();
    let mut active_cat_reps = BTreeSet::new();
    let mut raw_obs = Vec::new();
    let mut skipped_bad_cat_rep = 0_usize;
    let mut bad_num_rep = 0_usize;

    for r in 0..rows {
        let (Some(rl), Some(cl)) = (mv_cell_level_token(row_var.cells.get(r)), mv_cell_level_token(col_var.cells.get(r))) else {
            let skipped = count_mv_row_occupied(mv, bound_cols.iter().copied(), r);
            if skipped > 0 {
                dropped_cells += skipped;
                schema_lossy = true;
                skipped_missing_factors += skipped;
            }
            continue;
        };

        let raw_val = mv_cell_at(mv, response_col, r);
        let cell = match parse_numeric_response_cell(&raw_val) {
            ParsedNumericResponse::Valid(c) => c,
            ParsedNumericResponse::Empty => Cell::empty(),
            ParsedNumericResponse::InvalidNonNumericOrNonFinite => {
                let skipped = count_mv_row_occupied(mv, bound_cols.iter().copied(), r);
                dropped_cells += skipped.max(1);
                schema_lossy = true;
                skipped_bad_response += 1;
                continue;
            }
        };

        let mut rep_tok = None;
        let mut rep_num = None;
        if let Some(rv) = rep_var {
            let rep_cell = rv.cells.get(r);
            if rep_is_cat {
                let Some(rt) = mv_cell_level_token(rep_cell) else {
                    let skipped = count_mv_row_occupied(mv, bound_cols.iter().copied(), r);
                    if skipped > 0 {
                        dropped_cells += skipped;
                        schema_lossy = true;
                        skipped_bad_cat_rep += 1;
                    }
                    continue;
                };
                active_cat_reps.insert(rt.clone());
                rep_tok = Some(rt);
                preserved_header_cells += 1;
            } else {
                let num_rep = rep_cell.and_then(Cell::active_number);
                if let Some(rv) = num_rep {
                    rep_num = Some(normalize_zero(rv));
                    preserved_header_cells += 1;
                } else if rep_cell.is_some_and(is_occupied) {
                    dropped_cells += 1;
                    schema_lossy = true;
                    bad_num_rep += 1;
                }
            }
        }

        active_rows.insert(rl.clone());
        active_cols.insert(cl.clone());
        preserved_header_cells += 2;
        raw_obs.push(RawGroupedObs { old_r: r, row_tok: rl, col_tok: cl, rep_tok, rep_num, cell });
    }

    if skipped_missing_factors > 0 {
        warnings.push(format!("Dropped {skipped_missing_factors} cell(s) from rows with missing or excluded factor levels"));
    }
    if skipped_bad_response > 0 {
        warnings
            .push(format!("Skipped {skipped_bad_response} row(s) with non-numeric or non-finite (NaN/Inf) response values in `{}`", resp_var.title));
    }
    if skipped_bad_cat_rep > 0 {
        warnings.push(format!("Skipped {skipped_bad_cat_rep} row(s) with missing or excluded replicate labels"));
    }
    if bad_num_rep > 0 {
        warnings.push(String::from("Non-numeric or excluded replicate values cannot be mapped to explicit replicate slots and were ignored"));
    }

    if active_rows.is_empty() || active_cols.is_empty() {
        return Err(TransformError::InvalidInput { message: String::from("no factor levels found to build Grouped table") });
    }

    let ordered_rows = ordered_active_levels(row_var, &active_rows);
    let ordered_cols = ordered_active_levels(col_var, &active_cols);
    let row_idx_by_tok: BTreeMap<&str, usize> = ordered_rows.iter().enumerate().map(|(i, s)| (s.as_str(), i)).collect();
    let col_idx_by_tok: BTreeMap<&str, usize> = ordered_cols.iter().enumerate().map(|(i, s)| (s.as_str(), i)).collect();

    let ordered_cat_reps = match rep_var {
        Some(rv) if rep_is_cat => ordered_active_levels(rv, &active_cat_reps),
        _ => Vec::new(),
    };
    let cat_rep_idx_by_tok: BTreeMap<&str, usize> = ordered_cat_reps.iter().enumerate().map(|(i, s)| (s.as_str(), i)).collect();

    let mut buckets: RepBucketMap<Cell> = BTreeMap::new();
    for obs in raw_obs {
        let (Some(&ri), Some(&ci)) = (row_idx_by_tok.get(obs.row_tok.as_str()), col_idx_by_tok.get(obs.col_tok.as_str())) else {
            continue;
        };
        let key_opt = if let Some(rt) = obs.rep_tok {
            cat_rep_idx_by_tok.get(rt.as_str()).copied().map(ReplicateSlotKey::Categorical)
        } else {
            obs.rep_num.map(ReplicateSlotKey::Numeric)
        };
        buckets.entry((ri, ci)).or_default().push((key_opt, obs.old_r, obs.cell));
    }

    let use_num_mapper = rep_col.is_some() && !rep_is_cat;
    let (assigned_buckets, mut max_reps, rep_collisions, unbalanced_cells) = slot_buckets(buckets, use_num_mapper)?;
    if rep_is_cat {
        max_reps = max_reps.max(ordered_cat_reps.len());
    }
    if rep_collisions > 0 {
        warnings.push(format!("{rep_collisions} duplicate replicate slot collision(s) moved to separate overflow subcolumns"));
    }
    if unbalanced_cells > 0 {
        warnings.push(format!("Unbalanced replicate counts across {unbalanced_cells} row x column cell(s); missing replicate slots left empty"));
    }

    validate_rows(ordered_rows.len())?;
    validate_data_sets(ordered_cols.len())?;
    validate_subcolumns(max_reps)?;

    let row_numeric_spacing = parse_numeric_row_spacing(&ordered_rows);
    let row_titles: Vec<String> =
        ordered_rows.iter().map(|lvl| format_level_label(&row_var.title, lvl, options.include_variable_name_prefixes)).collect();
    let col_titles: Vec<String> =
        ordered_cols.iter().map(|lvl| format_level_label(&col_var.title, lvl, options.include_variable_name_prefixes)).collect();
    let subcolumn_titles = if rep_is_cat { build_padded_subcolumn_titles(&ordered_cat_reps, max_reps) } else { Vec::new() };
    validate_title_slice(&row_titles)?;
    validate_title_slice(&col_titles)?;
    validate_title_slice(&subcolumn_titles)?;
    validate_cell_budget(row_titles.len(), col_titles.len(), max_reps, 0, "MultipleVariables Grouped pivot")?;

    Ok(PreparedGroupedPivot {
        row_factor_title: row_var.title.clone(),
        col_factor_title: col_var.title.clone(),
        row_titles,
        row_numeric_spacing,
        col_titles,
        subcolumn_titles,
        max_reps,
        cells: PreparedGroupedCells::Slotted(assigned_buckets),
        preserved_header_cells,
        dropped_cells,
        schema_lossy,
        warnings,
    })
}

fn execute_grouped_pivot(
    mv: &MultipleVariablesTable,
    row_factor_col: usize,
    col_factor_col: usize,
    response_col: usize,
    subcol_align: Option<GroupedSubcolAlign>,
    options: &MvPivotOptions,
    legacy_subjects: bool,
) -> Result<MvPivotOutput, TransformError> {
    let mut prep = prepare_grouped_pivot(mv, row_factor_col, col_factor_col, response_col, subcol_align, options, legacy_subjects)?;
    if !legacy_subjects {
        warn_calculated_if_any(mv, response_col, &mut prep.warnings);
    }

    let mut grouped = GroupedTable::new(SubcolumnMode::RawReplicates(prep.max_reps), prep.col_titles.len(), prep.row_titles.len())?;
    grouped.row_factor_title = prep.row_factor_title;
    grouped.column_factor_title = prep.col_factor_title;
    grouped.row_numeric_spacing = prep.row_numeric_spacing;
    grouped.row_titles = prep.row_titles;
    for (ds, title) in grouped.data_sets.iter_mut().zip(prep.col_titles) {
        ds.title = title;
        if !prep.subcolumn_titles.is_empty() {
            ds.subcolumn_titles = prep.subcolumn_titles.clone();
        }
    }

    let mut coord_map = BTreeMap::new();
    let mut preserved = prep.preserved_header_cells;
    match prep.cells {
        PreparedGroupedCells::Slotted(assigned_buckets) => {
            for ((ri, ci), assigned) in assigned_buckets {
                for (s, old_r, cell) in assigned {
                    if is_occupied(&cell) {
                        preserved += 1;
                    }
                    set_dataset_cell(&mut grouped.data_sets, ci, ri, s, cell);
                    coord_map.insert(CellCoord::new(old_r, response_col, 0), CellCoord::new(ri, ci, s));
                }
            }
        }
        PreparedGroupedCells::SubjectMatched(averaged) => {
            for ((ri, ci, si), (cell, src_row_opt)) in averaged {
                if is_occupied(&cell) {
                    preserved += 1;
                }
                set_dataset_cell(&mut grouped.data_sets, ci, ri, si, cell);
                if let Some(old_r) = src_row_opt {
                    coord_map.insert(CellCoord::new(old_r, response_col, 0), CellCoord::new(ri, ci, si));
                }
            }
        }
    }

    let preserved_exclusions = count_exclusions_in_datasets(&grouped.data_sets);
    Ok(MvPivotOutput {
        archetype: TableArchetype::Grouped(grouped),
        coord_map,
        preserved_cells: preserved,
        dropped_cells: prep.dropped_cells,
        preserved_exclusions,
        schema_lossy: prep.schema_lossy,
        warnings: prep.warnings,
    })
}

// ============================================================================
// 4. Contingency pivot
// ============================================================================

struct PreparedContingencyPivot {
    row_factor_title: String,
    col_factor_title: String,
    row_titles: Vec<String>,
    col_titles: Vec<String>,
    counts: BTreeMap<(usize, usize), u64>,
    source_coords: BTreeMap<(usize, usize), usize>,
    preserved_cells: usize,
    dropped_cells: usize,
    schema_lossy: bool,
    warnings: Vec<String>,
}

enum ParsedCountCell {
    Count(u64),
    MissingOrExcluded,
    NonNumericOrNonFinite,
}

#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, clippy::cast_precision_loss)]
fn parse_contingency_count_cell(cell: &Cell, row: usize, col: usize) -> Result<ParsedCountCell, TransformError> {
    if cell.excluded || cell.is_empty() {
        return Ok(ParsedCountCell::MissingOrExcluded);
    }
    match &cell.value {
        CellValue::Empty => Ok(ParsedCountCell::MissingOrExcluded),
        CellValue::Number(v) if !v.is_finite() => Ok(ParsedCountCell::NonNumericOrNonFinite),
        CellValue::Number(v) if *v >= 0.0 && v.fract() == 0.0 && *v <= (MAX_EXACT_F64_COUNT as f64) => Ok(ParsedCountCell::Count(*v as u64)),
        CellValue::Number(_) => Err(TransformError::Doc(DocError::InvalidCellValue {
            archetype: TableKind::Contingency,
            row,
            col,
            reason: "contingency table cells must be exact non-negative integer counts <= 2^53",
        })),
        CellValue::Text(s) => {
            if s.trim().is_empty() {
                Ok(ParsedCountCell::MissingOrExcluded)
            } else {
                Ok(ParsedCountCell::NonNumericOrNonFinite)
            }
        }
    }
}

fn prepare_contingency_pivot(
    mv: &MultipleVariablesTable,
    row_factor_col: usize,
    col_factor_col: usize,
    count_col: Option<usize>,
    options: &MvPivotOptions,
) -> Result<PreparedContingencyPivot, TransformError> {
    let rows = mv_row_count(mv);
    let bound_cols: Vec<usize> = [Some(row_factor_col), Some(col_factor_col), count_col].into_iter().flatten().collect();

    struct RawContObs {
        old_r: usize,
        row_tok: String,
        col_tok: String,
        count: u64,
    }

    let mut active_rows = BTreeSet::new();
    let mut active_cols = BTreeSet::new();
    let mut raw_obs = Vec::new();
    let mut dropped_cells = 0_usize;
    let mut schema_lossy = false;
    let mut warnings = Vec::new();
    let mut skipped_missing = 0_usize;
    let mut skipped_non_numeric = 0_usize;

    let row_var = mv.variables.get(row_factor_col).ok_or_else(|| TransformError::InvalidSpec {
        message: format!("row_factor_col index {row_factor_col} exceeds variable count {}", mv.variables.len()),
    })?;
    let col_var = mv.variables.get(col_factor_col).ok_or_else(|| TransformError::InvalidSpec {
        message: format!("col_factor_col index {col_factor_col} exceeds variable count {}", mv.variables.len()),
    })?;

    for r in 0..rows {
        let row_active = mv_cell_level_token(row_var.cells.get(r));
        let col_active = mv_cell_level_token(col_var.cells.get(r));
        let parsed_cnt = match count_col {
            Some(vc) => parse_contingency_count_cell(&mv_cell_at(mv, vc, r), r, vc)?,
            None => ParsedCountCell::Count(1),
        };
        match (row_active, col_active, parsed_cnt) {
            (Some(rk), Some(ck), ParsedCountCell::Count(cnt)) => {
                active_rows.insert(rk.clone());
                active_cols.insert(ck.clone());
                raw_obs.push(RawContObs { old_r: r, row_tok: rk, col_tok: ck, count: cnt });
            }
            (_, _, ParsedCountCell::NonNumericOrNonFinite) => {
                let skipped = count_mv_row_occupied(mv, bound_cols.iter().copied(), r);
                dropped_cells += skipped.max(1);
                schema_lossy = true;
                skipped_non_numeric += 1;
            }
            _ => {
                let skipped = count_mv_row_occupied(mv, bound_cols.iter().copied(), r);
                if skipped > 0 {
                    dropped_cells += skipped;
                    schema_lossy = true;
                    skipped_missing += skipped;
                }
            }
        }
    }

    if skipped_missing > 0 {
        warnings.push(format!("Dropped {skipped_missing} cell(s) from rows with missing or excluded factor/count values"));
    }
    if skipped_non_numeric > 0 {
        warnings.push(format!("Skipped {skipped_non_numeric} row(s) with non-numeric or non-finite (NaN/Inf) count values"));
    }
    if active_rows.is_empty() || active_cols.is_empty() {
        return Err(TransformError::InvalidInput {
            message: String::from("no complete (Row Factor, Column Factor) pairs found to cross-tabulate into Contingency"),
        });
    }

    let ordered_rows = ordered_active_levels(row_var, &active_rows);
    let ordered_cols = ordered_active_levels(col_var, &active_cols);
    let row_idx_by_tok: BTreeMap<&str, usize> = ordered_rows.iter().enumerate().map(|(i, s)| (s.as_str(), i)).collect();
    let col_idx_by_tok: BTreeMap<&str, usize> = ordered_cols.iter().enumerate().map(|(i, s)| (s.as_str(), i)).collect();

    let mut counts: BTreeMap<(usize, usize), u64> = BTreeMap::new();
    let mut source_coords: BTreeMap<(usize, usize), usize> = BTreeMap::new();
    for obs in raw_obs {
        let (Some(&ri), Some(&ci)) = (row_idx_by_tok.get(obs.row_tok.as_str()), col_idx_by_tok.get(obs.col_tok.as_str())) else {
            continue;
        };
        let entry = counts.entry((ri, ci)).or_insert(0);
        let next = entry.checked_add(obs.count).filter(|&sum| sum <= MAX_EXACT_F64_COUNT).ok_or_else(|| TransformError::InvalidInput {
            message: format!("cross-tabulated contingency count exceeds exact IEEE-754 integer limit ({MAX_EXACT_F64_COUNT})"),
        })?;
        *entry = next;
        source_coords.entry((ri, ci)).or_insert(obs.old_r);
    }

    let row_titles: Vec<String> =
        ordered_rows.iter().map(|lvl| format_level_label(&row_var.title, lvl, options.include_variable_name_prefixes)).collect();
    let col_titles: Vec<String> =
        ordered_cols.iter().map(|lvl| format_level_label(&col_var.title, lvl, options.include_variable_name_prefixes)).collect();

    validate_rows(row_titles.len())?;
    validate_data_sets(col_titles.len())?;
    validate_title_slice(&row_titles)?;
    validate_title_slice(&col_titles)?;
    validate_cell_budget(row_titles.len(), col_titles.len(), 1, 0, "MultipleVariables Contingency crosstab")?;

    let preserved_cells = row_titles.len().saturating_mul(col_titles.len());
    warnings.push(String::from("Cross-tabulated categorical MultipleVariables factors into Contingency counts"));

    Ok(PreparedContingencyPivot {
        row_factor_title: non_empty_or(&row_var.title, "Outcome / Exposure"),
        col_factor_title: non_empty_or(&col_var.title, "Group"),
        row_titles,
        col_titles,
        counts,
        source_coords,
        preserved_cells,
        dropped_cells,
        schema_lossy,
        warnings,
    })
}

fn execute_contingency_pivot(
    mv: &MultipleVariablesTable,
    row_factor_col: usize,
    col_factor_col: usize,
    count_col: Option<usize>,
    options: &MvPivotOptions,
) -> Result<MvPivotOutput, TransformError> {
    let prep = prepare_contingency_pivot(mv, row_factor_col, col_factor_col, count_col, options)?;
    let mut cont = ContingencyTable::new(prep.col_titles.len(), prep.row_titles.len())?;
    cont.row_factor_title = prep.row_factor_title;
    cont.column_factor_title = prep.col_factor_title;
    cont.row_titles = prep.row_titles;

    let mut coord_map = BTreeMap::new();
    for (ci, col_lbl) in prep.col_titles.into_iter().enumerate() {
        if let Some(ds) = cont.data_sets.get_mut(ci) {
            ds.title = col_lbl;
        }
        for ri in 0..cont.row_count() {
            let val = prep.counts.get(&(ri, ci)).copied().unwrap_or(0);
            #[allow(clippy::cast_precision_loss)]
            {
                set_dataset_cell(&mut cont.data_sets, ci, ri, 0, Cell::number(val as f64));
            }
            if let (Some(cc), Some(&old_r)) = (count_col, prep.source_coords.get(&(ri, ci))) {
                coord_map.insert(CellCoord::new(old_r, cc, 0), CellCoord::new(ri, ci, 0));
            }
        }
    }
    cont.validate_counts()?;

    Ok(MvPivotOutput {
        archetype: TableArchetype::Contingency(cont),
        coord_map,
        preserved_cells: prep.preserved_cells,
        dropped_cells: prep.dropped_cells,
        preserved_exclusions: 0,
        schema_lossy: prep.schema_lossy,
        warnings: prep.warnings,
    })
}
