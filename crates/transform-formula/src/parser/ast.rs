use std::fmt;

/// Variable or constant reference inside a formula AST.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum VarRef {
    /// Bare identifier such as `X`, `Y`, `A`, `pi`, or `Height_m`.
    Ident(String),
    /// Bracketed identifier such as `[Body Mass]` or `[HotNM]`.
    Bracketed(String),
    /// Explicit `col("Name")` column lookup.
    ColumnByName(String),
    /// Explicit zero-based `col(idx)` column lookup.
    ColumnByIndex(usize),
    /// Explicit `Info("Key")` metadata constant lookup.
    InfoConstant(String),
    /// 1-based row number (`$row`).
    RowOneBased,
    /// 0-based row index (`$index`).
    IndexZeroBased,
}

/// Unary prefix operator.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnaryOp {
    /// Arithmetic negation (`-x`).
    Neg,
    /// Unary plus (`+x`).
    Pos,
    /// Logical negation (`!x` or `NOT x`).
    Not,
}

/// Binary infix operator.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinaryOp {
    /// Addition (`a + b`).
    Add,
    /// Subtraction (`a - b`).
    Sub,
    /// Multiplication (`a * b`).
    Mul,
    /// Division (`a / b`; yields `Missing` when `b == 0`).
    Div,
    /// Floating-point remainder (`a % b`).
    Mod,
    /// Exponentiation (`a ^ b`).
    Pow,
    /// Equality comparison (`a == b` or `a = b`, emitting `1.0` or `0.0`).
    Eq,
    /// Inequality comparison (`a != b` or `a <> b`).
    Ne,
    /// Strictly less than (`a < b`).
    Lt,
    /// Less than or equal (`a <= b`).
    Le,
    /// Strictly greater than (`a > b`).
    Gt,
    /// Greater than or equal (`a >= b`).
    Ge,
    /// Logical conjunction (`a && b` or `a AND b`).
    And,
    /// Logical disjunction (`a || b` or `a OR b`).
    Or,
}

/// Sort direction inside a window `ORDER BY` clause.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SortDirection {
    /// Ascending sort order (`ASC`).
    Asc,
    /// Descending sort order (`DESC`).
    Desc,
}

/// Missing/null placement inside a window `ORDER BY` clause.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum NullsOrder {
    /// Place missing values before finite/non-missing values (`NULLS FIRST`).
    First,
    /// Place missing values after finite/non-missing values (`NULLS LAST`).
    Last,
}

/// One ordering key expression inside `OVER (... ORDER BY ...)`.
#[derive(Debug, Clone, PartialEq)]
pub struct OrderByExpr {
    /// Key expression evaluated per row within the partition.
    pub expr: Expr,
    /// Ascending vs descending sort direction.
    pub direction: SortDirection,
    /// Placement of [`crate::FormulaValue::Missing`] keys relative to non-missing keys.
    pub nulls: NullsOrder,
}

/// Frame endpoint inside `OVER (... ROWS ...)`.
#[derive(Debug, Clone, PartialEq)]
pub enum FrameBound {
    /// Start of the partition (`UNBOUNDED PRECEDING`).
    UnboundedPreceding,
    /// `n` rows before the current row (`<expr> PRECEDING`).
    Preceding(Box<Expr>),
    /// The current row (`CURRENT ROW`).
    CurrentRow,
    /// `n` rows after the current row (`<expr> FOLLOWING`).
    Following(Box<Expr>),
    /// End of the partition (`UNBOUNDED FOLLOWING`).
    UnboundedFollowing,
}

/// Inclusive row-frame bounds inside `OVER (... ROWS ...)`.
#[derive(Debug, Clone, PartialEq)]
pub struct WindowFrame {
    /// Lower row-frame bound.
    pub start: FrameBound,
    /// Upper row-frame bound.
    pub end: FrameBound,
}

/// Window specification parsed from `OVER (...)`.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct WindowSpec {
    /// Expressions partitioning rows into independent groups (`PARTITION BY ...`).
    pub partition_by: Vec<Expr>,
    /// Intra-partition sort keys (`ORDER BY ...`).
    pub order_by: Vec<OrderByExpr>,
    /// Optional explicit `ROWS BETWEEN ...` sliding window frame; `None` uses the default partition/peer frame.
    pub frame: Option<WindowFrame>,
}

/// Formula abstract syntax tree node.
///
/// Implements iterative [`Clone`], [`PartialEq`], [`fmt::Debug`], and [`Drop`] so deep
/// left-associative binary expression chains (up to `(MAX_TOKENS - 1) / 2`) never overflow
/// small thread or WebAssembly stacks.
pub enum Expr {
    /// Numeric literal (`f64`).
    Number(f64),
    /// Quoted string literal.
    Text(String),
    /// Column, scalar, row-index, or `InfoSheet` variable reference.
    Var(VarRef),
    /// Unary prefix operation (`-x`, `+x`, `!x`).
    Unary {
        /// Prefix operator.
        op: UnaryOp,
        /// Operand sub-expression.
        expr: Box<Expr>,
    },
    /// Binary infix operation (`left op right`).
    Binary {
        /// Infix operator.
        op: BinaryOp,
        /// Left-hand operand.
        left: Box<Expr>,
        /// Right-hand operand.
        right: Box<Expr>,
    },
    /// Standard scalar or aggregate function call (`name(args...)`).
    Call {
        /// Function identifier (matched case-insensitively during evaluation).
        name: String,
        /// Positional argument expressions.
        args: Vec<Expr>,
    },
    /// SQL-style analytic/window function call (`name(args...) [FILTER (WHERE ...)] OVER (...)`).
    WindowCall {
        /// Window or aggregate function identifier.
        name: String,
        /// Positional argument expressions.
        args: Vec<Expr>,
        /// Optional `FILTER (WHERE <predicate>)` row mask applied prior to aggregation; `None` includes all frame rows.
        filter: Option<Box<Expr>>,
        /// Optional `OVER (...)` partition, sort, and row-frame specification.
        window: Option<WindowSpec>,
    },
}

fn push_frame_bound_expr(bound: FrameBound, stack: &mut Vec<Expr>) {
    match bound {
        FrameBound::Preceding(e) | FrameBound::Following(e) => stack.push(*e),
        FrameBound::UnboundedPreceding | FrameBound::CurrentRow | FrameBound::UnboundedFollowing => {}
    }
}

impl Drop for Expr {
    fn drop(&mut self) {
        fn drain_children(node: &mut Expr, stack: &mut Vec<Expr>) {
            match node {
                Expr::Number(_) | Expr::Text(_) | Expr::Var(_) => {}
                Expr::Unary { expr, .. } => {
                    stack.push(std::mem::replace(expr.as_mut(), Expr::Number(0.0)));
                }
                Expr::Binary { left, right, .. } => {
                    stack.push(std::mem::replace(left.as_mut(), Expr::Number(0.0)));
                    stack.push(std::mem::replace(right.as_mut(), Expr::Number(0.0)));
                }
                Expr::Call { args, .. } => {
                    stack.append(args);
                }
                Expr::WindowCall { args, filter, window, .. } => {
                    stack.append(args);
                    if let Some(f) = filter.take() {
                        stack.push(*f);
                    }
                    if let Some(mut w) = window.take() {
                        stack.append(&mut w.partition_by);
                        for o in std::mem::take(&mut w.order_by) {
                            stack.push(o.expr);
                        }
                        if let Some(frame) = w.frame.take() {
                            push_frame_bound_expr(frame.start, stack);
                            push_frame_bound_expr(frame.end, stack);
                        }
                    }
                }
            }
        }

        let mut stack = Vec::new();
        drain_children(self, &mut stack);
        while let Some(mut node) = stack.pop() {
            drain_children(&mut node, &mut stack);
        }
    }
}

#[derive(Clone, Copy)]
enum FrameBoundKind {
    UnboundedPreceding,
    Preceding,
    CurrentRow,
    Following,
    UnboundedFollowing,
}

impl FrameBoundKind {
    fn from_bound(bound: &FrameBound) -> (Self, Option<&Expr>) {
        match bound {
            FrameBound::UnboundedPreceding => (Self::UnboundedPreceding, None),
            FrameBound::Preceding(e) => (Self::Preceding, Some(e)),
            FrameBound::CurrentRow => (Self::CurrentRow, None),
            FrameBound::Following(e) => (Self::Following, Some(e)),
            FrameBound::UnboundedFollowing => (Self::UnboundedFollowing, None),
        }
    }

    fn rebuild(self, iter: &mut std::vec::Drain<'_, Expr>) -> FrameBound {
        match self {
            Self::UnboundedPreceding => FrameBound::UnboundedPreceding,
            Self::Preceding => FrameBound::Preceding(Box::new(iter.next().unwrap_or(Expr::Number(0.0)))),
            Self::CurrentRow => FrameBound::CurrentRow,
            Self::Following => FrameBound::Following(Box::new(iter.next().unwrap_or(Expr::Number(0.0)))),
            Self::UnboundedFollowing => FrameBound::UnboundedFollowing,
        }
    }
}

struct WindowCloneMeta {
    part_len: usize,
    order_meta: Vec<(SortDirection, NullsOrder)>,
    frame_meta: Option<(FrameBoundKind, FrameBoundKind)>,
    total_exprs: usize,
}

enum CloneTask<'a> {
    Visit(&'a Expr),
    BuildUnary(UnaryOp),
    BuildBinary(BinaryOp),
    BuildCall { name: String, argc: usize },
    BuildWindowCall { name: String, argc: usize, has_filter: bool, window_meta: Option<WindowCloneMeta> },
}

fn schedule_window_clone<'a>(name: &str, args: &'a [Expr], filter: Option<&'a Expr>, window: Option<&'a WindowSpec>, tasks: &mut Vec<CloneTask<'a>>) {
    let mut frame_end_expr: Option<&'a Expr> = None;
    let mut frame_start_expr: Option<&'a Expr> = None;
    let window_meta = window.map(|w| {
        let mut total_exprs = w.partition_by.len() + w.order_by.len();
        let frame_meta = w.frame.as_ref().map(|f| {
            let (sk, se) = FrameBoundKind::from_bound(&f.start);
            let (ek, ee) = FrameBoundKind::from_bound(&f.end);
            frame_start_expr = se;
            frame_end_expr = ee;
            if se.is_some() {
                total_exprs += 1;
            }
            if ee.is_some() {
                total_exprs += 1;
            }
            (sk, ek)
        });
        let order_meta = w.order_by.iter().map(|o| (o.direction, o.nulls)).collect();
        WindowCloneMeta { part_len: w.partition_by.len(), order_meta, frame_meta, total_exprs }
    });
    tasks.push(CloneTask::BuildWindowCall { name: name.to_owned(), argc: args.len(), has_filter: filter.is_some(), window_meta });
    if let Some(e) = frame_end_expr {
        tasks.push(CloneTask::Visit(e));
    }
    if let Some(e) = frame_start_expr {
        tasks.push(CloneTask::Visit(e));
    }
    if let Some(w) = window {
        for o in w.order_by.iter().rev() {
            tasks.push(CloneTask::Visit(&o.expr));
        }
        for p in w.partition_by.iter().rev() {
            tasks.push(CloneTask::Visit(p));
        }
    }
    if let Some(f) = filter {
        tasks.push(CloneTask::Visit(f));
    }
    for arg in args.iter().rev() {
        tasks.push(CloneTask::Visit(arg));
    }
}

impl Clone for Expr {
    fn clone(&self) -> Self {
        let mut tasks = vec![CloneTask::Visit(self)];
        let mut vals: Vec<Self> = Vec::new();
        while let Some(task) = tasks.pop() {
            match task {
                CloneTask::Visit(node) => match node {
                    Self::Number(v) => vals.push(Self::Number(*v)),
                    Self::Text(s) => vals.push(Self::Text(s.clone())),
                    Self::Var(v) => vals.push(Self::Var(v.clone())),
                    Self::Unary { op, expr } => {
                        tasks.push(CloneTask::BuildUnary(*op));
                        tasks.push(CloneTask::Visit(expr));
                    }
                    Self::Binary { op, left, right } => {
                        tasks.push(CloneTask::BuildBinary(*op));
                        tasks.push(CloneTask::Visit(right));
                        tasks.push(CloneTask::Visit(left));
                    }
                    Self::Call { name, args } => {
                        tasks.push(CloneTask::BuildCall { name: name.clone(), argc: args.len() });
                        for arg in args.iter().rev() {
                            tasks.push(CloneTask::Visit(arg));
                        }
                    }
                    Self::WindowCall { name, args, filter, window } => {
                        schedule_window_clone(name, args, filter.as_deref(), window.as_ref(), &mut tasks);
                    }
                },
                CloneTask::BuildUnary(op) => {
                    let inner = vals.pop().unwrap_or(Self::Number(0.0));
                    vals.push(Self::Unary { op, expr: Box::new(inner) });
                }
                CloneTask::BuildBinary(op) => {
                    let right = vals.pop().unwrap_or(Self::Number(0.0));
                    let left = vals.pop().unwrap_or(Self::Number(0.0));
                    vals.push(Self::Binary { op, left: Box::new(left), right: Box::new(right) });
                }
                CloneTask::BuildCall { name, argc } => {
                    let start = vals.len().saturating_sub(argc);
                    let args = vals.drain(start..).collect();
                    vals.push(Self::Call { name, args });
                }
                CloneTask::BuildWindowCall { name, argc, has_filter, window_meta } => {
                    let total = argc + usize::from(has_filter) + window_meta.as_ref().map_or(0, |m| m.total_exprs);
                    let start = vals.len().saturating_sub(total);
                    let mut drain = vals.drain(start..);
                    let args: Vec<Self> = drain.by_ref().take(argc).collect();
                    let filter = if has_filter { drain.next().map(Box::new) } else { None };
                    let window = window_meta.map(|meta| {
                        let partition_by: Vec<Self> = drain.by_ref().take(meta.part_len).collect();
                        let order_by: Vec<OrderByExpr> = meta
                            .order_meta
                            .into_iter()
                            .filter_map(|(direction, nulls)| drain.next().map(|expr| OrderByExpr { expr, direction, nulls }))
                            .collect();
                        let frame = meta.frame_meta.map(|(sk, ek)| WindowFrame { start: sk.rebuild(&mut drain), end: ek.rebuild(&mut drain) });
                        WindowSpec { partition_by, order_by, frame }
                    });
                    drop(drain);
                    vals.push(Self::WindowCall { name, args, filter, window });
                }
            }
        }
        vals.pop().unwrap_or(Self::Number(0.0))
    }
}

fn push_frame_bound_eq_pairs<'a>(a: &'a FrameBound, b: &'a FrameBound, stack: &mut Vec<(&'a Expr, &'a Expr)>) -> bool {
    match (a, b) {
        (FrameBound::UnboundedPreceding, FrameBound::UnboundedPreceding)
        | (FrameBound::CurrentRow, FrameBound::CurrentRow)
        | (FrameBound::UnboundedFollowing, FrameBound::UnboundedFollowing) => true,
        (FrameBound::Preceding(ea), FrameBound::Preceding(eb)) | (FrameBound::Following(ea), FrameBound::Following(eb)) => {
            stack.push((ea, eb));
            true
        }
        _ => false,
    }
}

fn push_window_eq_pairs<'a>(wa: &'a WindowSpec, wb: &'a WindowSpec, stack: &mut Vec<(&'a Expr, &'a Expr)>) -> bool {
    if wa.partition_by.len() != wb.partition_by.len() || wa.order_by.len() != wb.order_by.len() {
        return false;
    }
    match (&wa.frame, &wb.frame) {
        (None, None) => {}
        (Some(fa), Some(fb)) => {
            if !push_frame_bound_eq_pairs(&fa.start, &fb.start, stack) || !push_frame_bound_eq_pairs(&fa.end, &fb.end, stack) {
                return false;
            }
        }
        _ => return false,
    }
    for (oa, ob) in wa.order_by.iter().zip(wb.order_by.iter()) {
        if oa.direction != ob.direction || oa.nulls != ob.nulls {
            return false;
        }
        stack.push((&oa.expr, &ob.expr));
    }
    for (pa, pb) in wa.partition_by.iter().zip(wb.partition_by.iter()) {
        stack.push((pa, pb));
    }
    true
}

impl PartialEq for Expr {
    fn eq(&self, other: &Self) -> bool {
        let mut stack = vec![(self, other)];
        while let Some((a, b)) = stack.pop() {
            match (a, b) {
                (Self::Number(x), Self::Number(y)) => {
                    if x != y {
                        return false;
                    }
                }
                (Self::Text(x), Self::Text(y)) => {
                    if x != y {
                        return false;
                    }
                }
                (Self::Var(x), Self::Var(y)) => {
                    if x != y {
                        return false;
                    }
                }
                (Self::Unary { op: oa, expr: ea }, Self::Unary { op: ob, expr: eb }) => {
                    if oa != ob {
                        return false;
                    }
                    stack.push((ea, eb));
                }
                (Self::Binary { op: oa, left: la, right: ra }, Self::Binary { op: ob, left: lb, right: rb }) => {
                    if oa != ob {
                        return false;
                    }
                    stack.push((ra, rb));
                    stack.push((la, lb));
                }
                (Self::Call { name: na, args: aa }, Self::Call { name: nb, args: ab }) => {
                    if na != nb || aa.len() != ab.len() {
                        return false;
                    }
                    for pair in aa.iter().zip(ab.iter()) {
                        stack.push(pair);
                    }
                }
                (
                    Self::WindowCall { name: na, args: aa, filter: fa, window: wa },
                    Self::WindowCall { name: nb, args: ab, filter: fb, window: wb },
                ) => {
                    if na != nb || aa.len() != ab.len() {
                        return false;
                    }
                    match (fa, fb) {
                        (None, None) => {}
                        (Some(ea), Some(eb)) => stack.push((ea, eb)),
                        _ => return false,
                    }
                    match (wa, wb) {
                        (None, None) => {}
                        (Some(w_a), Some(w_b)) => {
                            if !push_window_eq_pairs(w_a, w_b, &mut stack) {
                                return false;
                            }
                        }
                        _ => return false,
                    }
                    for pair in aa.iter().zip(ab.iter()) {
                        stack.push(pair);
                    }
                }
                _ => return false,
            }
        }
        true
    }
}

enum DebugStep<'a> {
    Expr(&'a Expr),
    Lit(&'static str),
    DebugStr(&'a str),
    UnaryOp(UnaryOp),
    BinaryOp(BinaryOp),
    OrderTail(SortDirection, NullsOrder),
}

fn push_expr_list_debug<'a>(items: &'a [Expr], stack: &mut Vec<DebugStep<'a>>) {
    stack.push(DebugStep::Lit("]"));
    for (idx, item) in items.iter().enumerate().rev() {
        stack.push(DebugStep::Expr(item));
        if idx > 0 {
            stack.push(DebugStep::Lit(", "));
        }
    }
    stack.push(DebugStep::Lit("["));
}

fn push_frame_bound_debug<'a>(bound: &'a FrameBound, stack: &mut Vec<DebugStep<'a>>) {
    match bound {
        FrameBound::UnboundedPreceding => stack.push(DebugStep::Lit("UnboundedPreceding")),
        FrameBound::CurrentRow => stack.push(DebugStep::Lit("CurrentRow")),
        FrameBound::UnboundedFollowing => stack.push(DebugStep::Lit("UnboundedFollowing")),
        FrameBound::Preceding(e) => {
            stack.push(DebugStep::Lit(")"));
            stack.push(DebugStep::Expr(e));
            stack.push(DebugStep::Lit("Preceding("));
        }
        FrameBound::Following(e) => {
            stack.push(DebugStep::Lit(")"));
            stack.push(DebugStep::Expr(e));
            stack.push(DebugStep::Lit("Following("));
        }
    }
}

fn push_window_debug<'a>(w: &'a WindowSpec, stack: &mut Vec<DebugStep<'a>>) {
    stack.push(DebugStep::Lit(" })"));
    if let Some(frame) = &w.frame {
        stack.push(DebugStep::Lit(" })"));
        push_frame_bound_debug(&frame.end, stack);
        stack.push(DebugStep::Lit(", end: "));
        push_frame_bound_debug(&frame.start, stack);
        stack.push(DebugStep::Lit("Some(WindowFrame { start: "));
    } else {
        stack.push(DebugStep::Lit("None"));
    }
    stack.push(DebugStep::Lit(", frame: "));
    stack.push(DebugStep::Lit("]"));
    for (idx, ord) in w.order_by.iter().enumerate().rev() {
        stack.push(DebugStep::OrderTail(ord.direction, ord.nulls));
        stack.push(DebugStep::Expr(&ord.expr));
        stack.push(DebugStep::Lit("OrderByExpr { expr: "));
        if idx > 0 {
            stack.push(DebugStep::Lit(", "));
        }
    }
    stack.push(DebugStep::Lit(", order_by: ["));
    push_expr_list_debug(&w.partition_by, stack);
    stack.push(DebugStep::Lit("Some(WindowSpec { partition_by: "));
}

impl fmt::Debug for Expr {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut stack = vec![DebugStep::Expr(self)];
        while let Some(step) = stack.pop() {
            match step {
                DebugStep::Lit(s) => f.write_str(s)?,
                DebugStep::DebugStr(s) => fmt::Debug::fmt(s, f)?,
                DebugStep::UnaryOp(op) => fmt::Debug::fmt(&op, f)?,
                DebugStep::BinaryOp(op) => fmt::Debug::fmt(&op, f)?,
                DebugStep::OrderTail(dir, nulls) => write!(f, ", direction: {dir:?}, nulls: {nulls:?} }}")?,
                DebugStep::Expr(node) => match node {
                    Self::Number(v) => write!(f, "Number({v:?})")?,
                    Self::Text(s) => write!(f, "Text({s:?})")?,
                    Self::Var(v) => write!(f, "Var({v:?})")?,
                    Self::Unary { op, expr } => {
                        stack.push(DebugStep::Lit(" }"));
                        stack.push(DebugStep::Expr(expr));
                        stack.push(DebugStep::Lit(", expr: "));
                        stack.push(DebugStep::UnaryOp(*op));
                        stack.push(DebugStep::Lit("Unary { op: "));
                    }
                    Self::Binary { op, left, right } => {
                        stack.push(DebugStep::Lit(" }"));
                        stack.push(DebugStep::Expr(right));
                        stack.push(DebugStep::Lit(", right: "));
                        stack.push(DebugStep::Expr(left));
                        stack.push(DebugStep::Lit(", left: "));
                        stack.push(DebugStep::BinaryOp(*op));
                        stack.push(DebugStep::Lit("Binary { op: "));
                    }
                    Self::Call { name, args } => {
                        stack.push(DebugStep::Lit(" }"));
                        push_expr_list_debug(args, &mut stack);
                        stack.push(DebugStep::Lit(", args: "));
                        stack.push(DebugStep::DebugStr(name));
                        stack.push(DebugStep::Lit("Call { name: "));
                    }
                    Self::WindowCall { name, args, filter, window } => {
                        stack.push(DebugStep::Lit(" }"));
                        if let Some(w) = window {
                            push_window_debug(w, &mut stack);
                        } else {
                            stack.push(DebugStep::Lit("None"));
                        }
                        stack.push(DebugStep::Lit(", window: "));
                        if let Some(flt) = filter {
                            stack.push(DebugStep::Lit(")"));
                            stack.push(DebugStep::Expr(flt));
                            stack.push(DebugStep::Lit("Some("));
                        } else {
                            stack.push(DebugStep::Lit("None"));
                        }
                        stack.push(DebugStep::Lit(", filter: "));
                        push_expr_list_debug(args, &mut stack);
                        stack.push(DebugStep::Lit(", args: "));
                        stack.push(DebugStep::DebugStr(name));
                        stack.push(DebugStep::Lit("WindowCall { name: "));
                    }
                },
            }
        }
        Ok(())
    }
}
