//! Topological dependency DAG, cycle detection, and deterministic evaluation of calculated
//! variables in `MultipleVariablesTable` (`docs/implementation/data-tables-and-transforms.md` §4).

use std::cmp::Reverse;
use std::collections::{BTreeSet, BinaryHeap, HashMap};
use std::sync::atomic::{AtomicBool, Ordering};

use curvebook_doc::{Cell, DataSheet, InfoSheet, MultipleVariablesTable, TableArchetype, VariableRole, VariableSource, default_column_label};

use crate::error::TransformError;
use crate::formula::eval::{
    ColumnTitleIndex, FormulaContext, FormulaEvalBudget, FormulaValue, MultipleVariablesContext, estimate_formula_row_ops,
    eval_column_expr_with_budget, is_builtin_constant,
};
use crate::formula::parser::{Expr, FrameBound, VarRef, parse_formula};

/// Referenced dependency target extracted statically from a formula AST.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum DependencyTarget {
    /// Column referenced by identifier or bracketed/quoted title (for example `[Body Mass]` or `col("Dose")`).
    ColumnName(String),
    /// Column referenced by explicit zero-based index (`col(0)`).
    ColumnIndex(usize),
    /// Metadata constant referenced on the paired `InfoSheet` (`Info("Key")`).
    InfoConstant(String),
}

/// Extract all static column and `InfoSheet` references from an [`Expr`].
#[must_use]
pub fn extract_dependencies(expr: &Expr) -> Vec<DependencyTarget> {
    let mut targets = BTreeSet::new();
    collect_deps(expr, &mut targets);
    targets.into_iter().collect()
}

fn push_frame_bound_refs<'a>(bound: &'a FrameBound, stack: &mut Vec<&'a Expr>) {
    match bound {
        FrameBound::Preceding(e) | FrameBound::Following(e) => stack.push(e),
        FrameBound::UnboundedPreceding | FrameBound::CurrentRow | FrameBound::UnboundedFollowing => {}
    }
}

fn walk_expr_vars<'a>(expr: &'a Expr, mut visit_var: impl FnMut(&'a VarRef)) {
    let mut stack = vec![expr];
    while let Some(node) = stack.pop() {
        match node {
            Expr::Number(_) | Expr::Text(_) => {}
            Expr::Var(vref) => visit_var(vref),
            Expr::Unary { expr: inner, .. } => stack.push(inner),
            Expr::Binary { left, right, .. } => {
                stack.push(left);
                stack.push(right);
            }
            Expr::Call { args, .. } => {
                for arg in args {
                    stack.push(arg);
                }
            }
            Expr::WindowCall { args, filter, window, .. } => {
                for arg in args {
                    stack.push(arg);
                }
                if let Some(f) = filter {
                    stack.push(f);
                }
                if let Some(w) = window {
                    for p in &w.partition_by {
                        stack.push(p);
                    }
                    for o in &w.order_by {
                        stack.push(&o.expr);
                    }
                    if let Some(frame) = &w.frame {
                        push_frame_bound_refs(&frame.start, &mut stack);
                        push_frame_bound_refs(&frame.end, &mut stack);
                    }
                }
            }
        }
    }
}

fn collect_deps(expr: &Expr, out: &mut BTreeSet<DependencyTarget>) {
    walk_expr_vars(expr, |vref| match vref {
        VarRef::Ident(name) => {
            if !is_builtin_constant(name) {
                out.insert(DependencyTarget::ColumnName(name.clone()));
            }
        }
        VarRef::Bracketed(name) | VarRef::ColumnByName(name) => {
            out.insert(DependencyTarget::ColumnName(name.clone()));
        }
        VarRef::ColumnByIndex(idx) => {
            out.insert(DependencyTarget::ColumnIndex(*idx));
        }
        VarRef::InfoConstant(key) => {
            out.insert(DependencyTarget::InfoConstant(key.clone()));
        }
        VarRef::RowOneBased | VarRef::IndexZeroBased => {}
    });
}

/// Validate that assigning `formula` to column `target_col` in `mv` introduces neither
/// direct self-references nor multi-hop dependency cycles across calculated variables.
pub fn validate_no_formula_cycle(mv: &MultipleVariablesTable, target_col: usize, formula: &str) -> Result<(), TransformError> {
    let n_cols = mv.variables.len();
    if target_col >= n_cols {
        return Err(TransformError::InvalidSpec {
            message: format!("target column index {target_col} out of bounds for table with {n_cols} variables"),
        });
    }
    let target_expr = parse_formula(formula)?;
    let title_index = ColumnTitleIndex::from_mv(mv);
    let _ = plan_calculated_variables(mv, &title_index, Some((target_col, target_expr)))?;
    Ok(())
}

/// Evaluate all `VariableSource::Calculated` columns in `table` in deterministic topological order.
///
/// Rejects self-references and multi-column dependency cycles with [`TransformError::CircularDependency`].
/// Returns the evaluated column indices in topological execution order.
pub fn evaluate_calculated_variables(table: &mut MultipleVariablesTable, info_sheet: Option<&InfoSheet>) -> Result<Vec<usize>, TransformError> {
    evaluate_calculated_variables_cancellable(table, info_sheet, None)
}

/// Evaluate all `VariableSource::Calculated` columns in `table` in deterministic topological order,
/// polling `cancelled` cooperatively between columns and inside formula row loops.
///
/// Rejects self-references and multi-column dependency cycles with [`TransformError::CircularDependency`],
/// oversized work budgets with [`TransformError::FormulaWorkLimitExceeded`], and cooperative cancellation
/// requests with [`TransformError::Cancelled`].
pub fn evaluate_calculated_variables_cancellable(
    table: &mut MultipleVariablesTable,
    info_sheet: Option<&InfoSheet>,
    cancelled: Option<&AtomicBool>,
) -> Result<Vec<usize>, TransformError> {
    let mut budget = FormulaEvalBudget::default();
    evaluate_calculated_variables_with_budget(table, info_sheet, cancelled, &mut budget)
}

struct StagedMultipleVariablesContext<'a> {
    table: &'a MultipleVariablesTable,
    info_sheet: Option<&'a InfoSheet>,
    title_index: &'a ColumnTitleIndex<'a>,
    staged: &'a HashMap<usize, Vec<Cell>>,
}

impl FormulaContext for StagedMultipleVariablesContext<'_> {
    fn validate_context(&self) -> Result<(), TransformError> {
        Ok(self.table.validate()?)
    }

    fn row_count(&self) -> usize {
        self.table.row_count()
    }

    fn resolve_column_index(&self, name: &str) -> Option<usize> {
        self.title_index.resolve(name)
    }

    fn resolve_column_index_exact(&self, name: &str) -> Option<usize> {
        self.title_index.resolve_ident(name)
    }

    fn column_count(&self) -> usize {
        self.table.variables.len()
    }

    fn column_values(&self, col_idx: usize) -> Option<Vec<FormulaValue>> {
        if let Some(cells) = self.staged.get(&col_idx) {
            return Some(cells.iter().map(FormulaValue::from_cell).collect());
        }
        let var = self.table.variables.get(col_idx)?;
        Some(var.cells.iter().map(FormulaValue::from_cell).collect())
    }

    fn resolve_info_constant(&self, name: &str) -> Option<FormulaValue> {
        MultipleVariablesContext { table: self.table, info_sheet: self.info_sheet }.resolve_info_constant(name)
    }
}

/// Evaluate all `VariableSource::Calculated` columns in `table` in deterministic topological order
/// against a shared [`FormulaEvalBudget`], staging outputs transactionally so zero partial column
/// mutations are committed if any column fails or is cancelled.
pub fn evaluate_calculated_variables_with_budget(
    table: &mut MultipleVariablesTable,
    info_sheet: Option<&InfoSheet>,
    cancelled: Option<&AtomicBool>,
    budget: &mut FormulaEvalBudget,
) -> Result<Vec<usize>, TransformError> {
    if cancelled.is_some_and(|flag| flag.load(Ordering::Relaxed)) {
        return Err(TransformError::Cancelled);
    }
    let (order, mut staged) = {
        let title_index = ColumnTitleIndex::from_mv(table);
        let (order, expr_by_col) = plan_calculated_variables(table, &title_index, None)?;
        if order.is_empty() {
            return Ok(Vec::new());
        }

        let row_count = table.row_count();
        let mut total_estimated_ops = budget.ops_used();
        for &col_idx in &order {
            if let Some(expr) = expr_by_col.get(col_idx).and_then(Option::as_ref) {
                total_estimated_ops = total_estimated_ops.saturating_add(estimate_formula_row_ops(expr, row_count));
            }
        }
        if total_estimated_ops > budget.max_row_ops {
            return Err(TransformError::FormulaWorkLimitExceeded { ops: total_estimated_ops, limit: budget.max_row_ops });
        }

        let mut staged: HashMap<usize, Vec<Cell>> = HashMap::with_capacity(order.len());
        for &col_idx in &order {
            if cancelled.is_some_and(|flag| flag.load(Ordering::Relaxed)) {
                return Err(TransformError::Cancelled);
            }
            let Some(expr) = expr_by_col.get(col_idx).and_then(Option::as_ref) else {
                continue;
            };
            let evaluated = {
                let ctx = StagedMultipleVariablesContext { table, info_sheet, title_index: &title_index, staged: &staged };
                eval_column_expr_with_budget(expr, &ctx, cancelled, budget)?
            };
            if let Some(var) = table.variables.get(col_idx) {
                let cells: Vec<Cell> = evaluated
                    .into_iter()
                    .enumerate()
                    .map(|(r, val)| {
                        let mut cell = val.into_cell();
                        if var.cells.get(r).is_some_and(|prev| prev.excluded) {
                            cell.excluded = true;
                        }
                        cell
                    })
                    .collect();
                staged.insert(col_idx, cells);
            }
        }
        (order, staged)
    };

    for &col_idx in &order {
        if let Some(cells) = staged.remove(&col_idx)
            && let Some(var) = table.variables.get_mut(col_idx)
        {
            var.cells = cells;
        }
    }

    Ok(order)
}

fn plan_calculated_variables(
    table: &MultipleVariablesTable,
    title_index: &ColumnTitleIndex<'_>,
    override_col: Option<(usize, Expr)>,
) -> Result<(Vec<usize>, Vec<Option<Expr>>), TransformError> {
    let n_cols = table.variables.len();
    let mut parsed_cols: Vec<usize> = Vec::new();
    let mut is_calc = vec![false; n_cols];
    let mut expr_by_col: Vec<Option<Expr>> = vec![None; n_cols];

    if let Some((target_idx, expr)) = override_col
        && let (Some(calc_slot), Some(expr_slot)) = (is_calc.get_mut(target_idx), expr_by_col.get_mut(target_idx))
    {
        *calc_slot = true;
        *expr_slot = Some(expr);
        parsed_cols.push(target_idx);
    }

    for ((idx, var), (calc_slot, expr_slot)) in table.variables.iter().enumerate().zip(is_calc.iter_mut().zip(expr_by_col.iter_mut())) {
        if *calc_slot {
            continue;
        }
        if let VariableSource::Calculated { formula } = &var.source {
            let expr = parse_formula(formula)?;
            *calc_slot = true;
            *expr_slot = Some(expr);
            parsed_cols.push(idx);
        }
    }

    if parsed_cols.is_empty() {
        return Ok((Vec::new(), expr_by_col));
    }

    let (dependents, mut in_degree) = build_dependency_graph(table, title_index, &parsed_cols, &expr_by_col, &is_calc)?;
    let order = topo_sort_columns(table, &parsed_cols, &dependents, &mut in_degree)?;
    Ok((order, expr_by_col))
}

/// Evaluate calculated variables on a [`DataSheet`] if its archetype is `MultipleVariables`.
pub fn evaluate_data_sheet_calculated_variables(sheet: &mut DataSheet, info_sheet: Option<&InfoSheet>) -> Result<Vec<usize>, TransformError> {
    evaluate_data_sheet_calculated_variables_cancellable(sheet, info_sheet, None)
}

/// Evaluate calculated variables on a [`DataSheet`] if its archetype is `MultipleVariables`,
/// polling `cancelled` cooperatively during evaluation.
pub fn evaluate_data_sheet_calculated_variables_cancellable(
    sheet: &mut DataSheet,
    info_sheet: Option<&InfoSheet>,
    cancelled: Option<&AtomicBool>,
) -> Result<Vec<usize>, TransformError> {
    let mut budget = FormulaEvalBudget::default();
    evaluate_data_sheet_calculated_variables_with_budget(sheet, info_sheet, cancelled, &mut budget)
}

/// Evaluate calculated variables on a [`DataSheet`] if its archetype is `MultipleVariables`
/// against a shared [`FormulaEvalBudget`], polling `cancelled` cooperatively during evaluation.
pub fn evaluate_data_sheet_calculated_variables_with_budget(
    sheet: &mut DataSheet,
    info_sheet: Option<&InfoSheet>,
    cancelled: Option<&AtomicBool>,
    budget: &mut FormulaEvalBudget,
) -> Result<Vec<usize>, TransformError> {
    sheet.ensure_mutable()?;
    if cancelled.is_some_and(|flag| flag.load(Ordering::Relaxed)) {
        return Err(TransformError::Cancelled);
    }
    match &mut sheet.archetype {
        TableArchetype::MultipleVariables(mv) => evaluate_calculated_variables_with_budget(mv, info_sheet, cancelled, budget),
        _ => Ok(Vec::new()),
    }
}

/// Freeze a calculated variable column in a `MultipleVariables` [`DataSheet`] into directly entered
/// values (`VariableSource::Entered`), detaching its formula while preserving evaluated cells,
/// exclusion flags, and inferred column role.
///
/// Returns `Ok(Some(previous_formula))` when the column was calculated, or `Ok(None)` if it was
/// already manually entered.
pub fn unlink_calculated_variable(sheet: &mut DataSheet, col: usize) -> Result<Option<String>, TransformError> {
    sheet.ensure_mutable()?;
    let TableArchetype::MultipleVariables(mv) = &mut sheet.archetype else {
        return Err(TransformError::IncompatibleTable { operation: "unlink_calculated_variable", kind: sheet.archetype.kind() });
    };
    let n_cols = mv.variables.len();
    let Some(var) = mv.variables.get_mut(col) else {
        return Err(TransformError::InvalidSpec { message: format!("column index {col} out of bounds for table with {n_cols} variables") });
    };
    let previous = match std::mem::replace(&mut var.source, VariableSource::Entered) {
        VariableSource::Calculated { formula } => Some(formula),
        VariableSource::Entered => None,
    };
    if previous.is_some() || var.role == VariableRole::Calculated {
        var.role = VariableRole::Continuous;
        var.role_inferred = true;
        var.refresh_inferred_role();
    }
    Ok(previous)
}

fn col_display_name(table: &MultipleVariablesTable, idx: usize) -> String {
    let title = table.variables.get(idx).map_or("", |v| v.title.as_str());
    if title.trim().is_empty() { default_column_label(idx) } else { title.to_owned() }
}

fn build_dependency_graph(
    table: &MultipleVariablesTable,
    title_index: &ColumnTitleIndex<'_>,
    parsed_cols: &[usize],
    expr_by_col: &[Option<Expr>],
    is_calc: &[bool],
) -> Result<(Vec<Vec<usize>>, Vec<usize>), TransformError> {
    let n_cols = table.variables.len();
    let mut dependents = vec![Vec::new(); n_cols];
    let mut in_degree = vec![0_usize; n_cols];

    for &col_idx in parsed_cols {
        let Some(expr) = expr_by_col.get(col_idx).and_then(Option::as_ref) else {
            continue;
        };
        let deps = resolve_col_deps(n_cols, title_index, expr);
        for dep in deps {
            if dep == col_idx {
                let name = col_display_name(table, col_idx);
                return Err(TransformError::CircularDependency { cycle: vec![name.clone(), name] });
            }
            if is_calc.get(dep).copied().unwrap_or(false) {
                if let Some(dep_list) = dependents.get_mut(dep) {
                    dep_list.push(col_idx);
                }
                if let Some(deg) = in_degree.get_mut(col_idx) {
                    *deg += 1;
                }
            }
        }
    }

    Ok((dependents, in_degree))
}

fn resolve_col_deps(col_count: usize, title_index: &ColumnTitleIndex<'_>, expr: &Expr) -> BTreeSet<usize> {
    let mut out = BTreeSet::new();
    walk_expr_vars(expr, |vref| match vref {
        VarRef::Ident(name) => {
            if !is_builtin_constant(name)
                && let Some(idx) = title_index.resolve_ident(name)
            {
                out.insert(idx);
            }
        }
        VarRef::Bracketed(name) | VarRef::ColumnByName(name) => {
            if let Some(idx) = title_index.resolve(name) {
                out.insert(idx);
            }
        }
        VarRef::ColumnByIndex(idx) => {
            if *idx < col_count {
                out.insert(*idx);
            }
        }
        VarRef::InfoConstant(_) | VarRef::RowOneBased | VarRef::IndexZeroBased => {}
    });
    out
}

fn topo_sort_columns(
    table: &MultipleVariablesTable,
    parsed_cols: &[usize],
    dependents: &[Vec<usize>],
    in_degree: &mut [usize],
) -> Result<Vec<usize>, TransformError> {
    let mut ready = BinaryHeap::new();
    for &col_idx in parsed_cols {
        if in_degree.get(col_idx).copied() == Some(0) {
            ready.push(Reverse(col_idx));
        }
    }

    let mut order = Vec::with_capacity(parsed_cols.len());
    while let Some(Reverse(col)) = ready.pop() {
        order.push(col);
        if let Some(nexts) = dependents.get(col) {
            for &next in nexts {
                if let Some(deg) = in_degree.get_mut(next) {
                    *deg = deg.saturating_sub(1);
                    if *deg == 0 {
                        ready.push(Reverse(next));
                    }
                }
            }
        }
    }

    if order.len() < parsed_cols.len() {
        let remaining: Vec<usize> = parsed_cols.iter().copied().filter(|&c| in_degree.get(c).copied().unwrap_or(0) > 0).collect();
        let cycle = find_cycle_names(table, dependents, &remaining);
        return Err(TransformError::CircularDependency { cycle });
    }

    Ok(order)
}

fn find_cycle_names(table: &MultipleVariablesTable, dependents: &[Vec<usize>], remaining: &[usize]) -> Vec<String> {
    let mut state = vec![0_u8; table.variables.len()];
    for &start in remaining {
        if state.get(start).copied() == Some(0)
            && let Some(cycle_idxs) = dfs_cycle(start, dependents, &mut state)
        {
            return cycle_idxs.into_iter().map(|i| col_display_name(table, i)).collect();
        }
    }
    remaining.iter().map(|&i| col_display_name(table, i)).collect()
}

/// Iterative three-color DFS cycle finder using an explicit `(node, next_edge_idx)` stack.
fn dfs_cycle(start: usize, adj: &[Vec<usize>], state: &mut [u8]) -> Option<Vec<usize>> {
    let mut frames: Vec<(usize, usize)> = vec![(start, 0)];
    let mut path: Vec<usize> = vec![start];
    if let Some(slot) = state.get_mut(start) {
        *slot = 1;
    }

    while let Some((node, edge_idx)) = frames.last_mut() {
        let cur = *node;
        if let Some(&next) = adj.get(cur).and_then(|edges| edges.get(*edge_idx)) {
            *edge_idx += 1;
            match state.get(next).copied() {
                Some(1) => {
                    let pos = path.iter().position(|&x| x == next).unwrap_or(0);
                    let mut cycle = path.get(pos..).unwrap_or_default().to_vec();
                    cycle.push(next);
                    return Some(cycle);
                }
                Some(0) => {
                    if let Some(slot) = state.get_mut(next) {
                        *slot = 1;
                    }
                    path.push(next);
                    frames.push((next, 0));
                }
                _ => {}
            }
        } else {
            let _ = frames.pop();
            let _ = path.pop();
            if let Some(slot) = state.get_mut(cur) {
                *slot = 2;
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use curvebook_doc::{Cell, MultipleVariablesTable};

    use super::{evaluate_calculated_variables, validate_no_formula_cycle};
    use crate::error::TransformError;

    #[test]
    fn aud_04_02_dag_handles_deep_ast_and_long_cycle_iteratively() {
        std::thread::Builder::new()
            .stack_size(1024 * 1024)
            .spawn(|| {
                let mut mv = MultipleVariablesTable::new(2, 1).unwrap();
                (mv.variables[0].title, mv.variables[1].title) = (String::from("X"), String::from("Sum"));
                mv.variables[0].cells[0] = Cell::number(1.0);
                let deep = format!("={}", vec!["1"; 8_000].join("+"));
                mv.variables[1].set_calculated_formula(&deep);
                validate_no_formula_cycle(&mv, 1, &deep).unwrap();
                evaluate_calculated_variables(&mut mv, None).unwrap();
                assert_eq!(mv.variables[1].cells[0].active_number(), Some(8_000.0));

                let n = 600_usize;
                let mut cyc = MultipleVariablesTable::new(n, 1).unwrap();
                for i in 0..n {
                    cyc.variables[i].title = format!("V{i}");
                    cyc.variables[i].set_calculated_formula(&format!("=[V{}] + 1", (i + n - 1) % n));
                }
                let TransformError::CircularDependency { cycle } = evaluate_calculated_variables(&mut cyc, None).unwrap_err() else {
                    panic!("expected CircularDependency")
                };
                assert_eq!(cycle.len(), n + 1);
            })
            .unwrap()
            .join()
            .unwrap();
    }
}
