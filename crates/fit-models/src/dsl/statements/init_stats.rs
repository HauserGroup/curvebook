//! Dataset summary statistics (`INIT_STAT_NAMES`), initial-value rules, and transform compilation.
//!
//! References:
//! - Aho, A. V., Lam, M. S., Sethi, R. & Ullman, J. D. (2006). *Compilers: Principles, Techniques, and
//!   Tools*, 2nd ed. Addison-Wesley.

use std::collections::{BTreeSet, HashMap, HashSet};

use crate::dsl::ast::{CompiledInitRule, CompiledProgram, DatasetFilter, Expr, OpCode};
use crate::dsl::compile::{compile_target_resolved, compile_transform_target_resolved};
use crate::dsl::limits::MAX_TOTAL_OPCODES;
use crate::dsl::parser::LocalResolver;
use crate::error::FitError;
use crate::library::estimate_x_at_ymid;
use crate::types::DataPoint;

const INIT_STAT_NAMES: [&str; 21] = [
    "YMIN",
    "YMAX",
    "XMIN",
    "XMAX",
    "XMID",
    "YMID",
    "XATYMIN",
    "XATYMAX",
    "XATY50",
    "XATYMID",
    "YATXMIN",
    "YATXMID",
    "YATXMAX",
    "SPAN",
    "SIGN",
    "INITIALVALUE",
    "MEANCOLUMNTITLE",
    "LOGMEANCOLUMNTITLE",
    "SLOPEATXMIN",
    "SLOPEATXMID",
    "SLOPEATXMAX",
];

fn scaled_mean_slice(values: &[f64]) -> f64 {
    if values.is_empty() {
        return f64::NAN;
    }
    let mut max_abs = 0.0_f64;
    for &v in values {
        if !v.is_finite() {
            return f64::NAN;
        }
        let a = v.abs();
        if a > max_abs {
            max_abs = a;
        }
    }
    if max_abs == 0.0 {
        return 0.0;
    }
    let inv = 1.0 / max_abs;
    let sum_s: f64 = values.iter().map(|&v| curvebook_math::scale_div(v, max_abs, inv)).sum();
    (sum_s / values.len() as f64) * max_abs
}

fn scaled_mean_pts(pts: &[(f64, f64)], pick: impl Fn((f64, f64)) -> f64) -> f64 {
    if pts.is_empty() {
        return f64::NAN;
    }
    let mut max_abs = 0.0_f64;
    for &p in pts {
        let v = pick(p);
        if !v.is_finite() {
            return f64::NAN;
        }
        let a = v.abs();
        if a > max_abs {
            max_abs = a;
        }
    }
    if max_abs == 0.0 {
        return 0.0;
    }
    let inv = 1.0 / max_abs;
    let sum_s: f64 = pts.iter().map(|&p| curvebook_math::scale_div(pick(p), max_abs, inv)).sum();
    (sum_s / pts.len() as f64) * max_abs
}

fn ols_slope(pts: &[(f64, f64)]) -> f64 {
    if pts.len() < 2 {
        return f64::NAN;
    }
    if pts.len() == 2 {
        let (Some(&(x0, y0)), Some(&(x1, y1))) = (pts.first(), pts.get(1)) else {
            return f64::NAN;
        };
        if !x0.is_finite() || !y0.is_finite() || !x1.is_finite() || !y1.is_finite() {
            return f64::NAN;
        }
        let dx = x1 - x0;
        let dy = y1 - y0;
        let slope = if dx.is_finite() && dy.is_finite() {
            if dx == 0.0 {
                return f64::NAN;
            }
            dy / dx
        } else {
            let hdx = 0.5 * x1 - 0.5 * x0;
            if hdx == 0.0 || !hdx.is_finite() {
                return f64::NAN;
            }
            (0.5 * y1 - 0.5 * y0) / hdx
        };
        return if slope.is_finite() { slope } else { f64::NAN };
    }
    let mx = scaled_mean_pts(pts, |(x, _)| x);
    let my = scaled_mean_pts(pts, |(_, y)| y);
    if !mx.is_finite() || !my.is_finite() {
        return f64::NAN;
    }
    let hx = if pts.iter().any(|&(x, _)| !(x - mx).is_finite()) { 0.5 } else { 1.0 };
    let hy = if pts.iter().any(|&(_, y)| !(y - my).is_finite()) { 0.5 } else { 1.0 };
    let (hmx, hmy) = (hx * mx, hy * my);
    let mut max_dx = 0.0_f64;
    let mut max_dy = 0.0_f64;
    for &(x, y) in pts {
        let adx = (hx * x - hmx).abs();
        let ady = (hy * y - hmy).abs();
        if adx > max_dx {
            max_dx = adx;
        }
        if ady > max_dy {
            max_dy = ady;
        }
    }
    if max_dx == 0.0 || !max_dx.is_finite() || !max_dy.is_finite() {
        return f64::NAN;
    }
    if max_dy == 0.0 {
        return 0.0;
    }
    let inv_dx = 1.0 / max_dx;
    let inv_dy = 1.0 / max_dy;
    let mut sxx = 0.0_f64;
    let mut sxy = 0.0_f64;
    for &(x, y) in pts {
        let u = curvebook_math::scale_div(hx * x - hmx, max_dx, inv_dx);
        let v = curvebook_math::scale_div(hy * y - hmy, max_dy, inv_dy);
        sxx += u * u;
        sxy += u * v;
    }
    if !(sxx > 0.0 && sxx.is_finite() && sxy.is_finite()) {
        return f64::NAN;
    }
    let ratio = sxy / sxx;
    let scale_ratio = max_dy / max_dx;
    let slope = if scale_ratio.is_finite() { ratio * scale_ratio * (hx / hy) } else { ((ratio * max_dy) / max_dx) * (hx / hy) };
    if slope.is_finite() { slope } else { f64::NAN }
}

fn collapse_replicate_knots(sorted_pts: &[(f64, f64)], eps: f64) -> Vec<(f64, f64)> {
    let mut knots: Vec<(f64, f64)> = Vec::new();
    let mut i = 0_usize;
    while i < sorted_pts.len() {
        let Some(&(x_base, _)) = sorted_pts.get(i) else {
            break;
        };
        let start = i;
        while let Some(&(x, _)) = sorted_pts.get(i) {
            if (x - x_base).abs() <= eps {
                i += 1;
            } else {
                break;
            }
        }
        if i > start
            && let Some(group) = sorted_pts.get(start..i)
        {
            knots.push((scaled_mean_pts(group, |(x, _)| x), scaled_mean_pts(group, |(_, y)| y)));
        }
    }
    knots
}

fn interpolate_y_at_x_knots(knots: &[(f64, f64)], x_target: f64) -> f64 {
    let Some(&(first_x, first_y)) = knots.first() else {
        return f64::NAN;
    };
    if knots.len() == 1 || x_target <= first_x {
        return first_y;
    }
    for pair in knots.windows(2) {
        let (Some(&(x0, y0)), Some(&(x1, y1))) = (pair.first(), pair.get(1)) else {
            continue;
        };
        if x0 <= x_target && x_target <= x1 {
            let dx = x1 - x0;
            if dx == 0.0 {
                return 0.5 * y0 + 0.5 * y1;
            }
            let frac = if dx.is_finite() {
                (x_target - x0) / dx
            } else {
                let hdx = 0.5 * x1 - 0.5 * x0;
                if hdx == 0.0 || !hdx.is_finite() {
                    return 0.5 * y0 + 0.5 * y1;
                }
                (0.5 * x_target - 0.5 * x0) / hdx
            };
            let dy = y1 - y0;
            return if dy.is_finite() { y0 + dy * frac } else { (1.0 - frac) * y0 + frac * y1 };
        }
    }
    knots.last().map_or(first_y, |&(_, y)| y)
}

fn compute_empirical_slopes(sorted_pts: &[(f64, f64)]) -> (f64, f64, f64) {
    let n = sorted_pts.len();
    if n < 2 {
        return (f64::NAN, f64::NAN, f64::NAN);
    }
    if n >= 30 {
        let k = n / 10;
        let mid_start = (n - k) / 2;
        let s_min = sorted_pts.get(..k).map_or(f64::NAN, ols_slope);
        let s_mid = sorted_pts.get(mid_start..mid_start + k).map_or(f64::NAN, ols_slope);
        let s_max = sorted_pts.get(n - k..).map_or(f64::NAN, ols_slope);
        (s_min, s_mid, s_max)
    } else {
        let s_min = sorted_pts.get(..2).map_or(f64::NAN, ols_slope);
        let s_max = sorted_pts.get(n - 2..).map_or(f64::NAN, ols_slope);
        let m = n / 2;
        let mid_slice = if n.is_multiple_of(2) { sorted_pts.get(m - 1..m + 1) } else { sorted_pts.get(m - 1..m + 2) };
        let s_mid = mid_slice.map_or(f64::NAN, ols_slope);
        (s_min, s_mid, s_max)
    }
}

pub(in crate::dsl) fn compute_dataset_stats(points: &[DataPoint], column_titles: &[f64]) -> [f64; 21] {
    let mut title_sum = 0.0_f64;
    let mut title_count = 0_usize;
    for &v in column_titles {
        if v.is_finite() {
            title_sum += v;
            title_count += 1;
        }
    }
    let mean_col_title = if title_count > 0 { title_sum / title_count as f64 } else { f64::NAN };
    let log_mean_col_title = if mean_col_title.is_finite() && mean_col_title > 0.0 { mean_col_title.log10() } else { f64::NAN };

    let mut finite_pts: Vec<(f64, f64)> = points.iter().filter(|p| p.x0().is_finite() && p.y.is_finite()).map(|p| (p.x0(), p.y)).collect();
    if finite_pts.is_empty() {
        return [
            0.0,
            1.0,
            0.0,
            1.0,
            0.5,
            0.5,
            0.0,
            1.0,
            0.5,
            0.5,
            0.0,
            0.5,
            1.0,
            1.0,
            1.0,
            1.0,
            mean_col_title,
            log_mean_col_title,
            f64::NAN,
            f64::NAN,
            f64::NAN,
        ];
    }
    finite_pts.sort_by(|a, b| a.0.total_cmp(&b.0));
    let xmin = finite_pts[0].0;
    let xmax = finite_pts[finite_pts.len() - 1].0;
    let mut ymin = finite_pts[0].1;
    let mut ymax = finite_pts[0].1;
    let mut x_at_ymin = finite_pts[0].0;
    let mut x_at_ymax = finite_pts[0].0;
    for &(x, y) in &finite_pts {
        if y < ymin {
            ymin = y;
            x_at_ymin = x;
        }
        if y > ymax {
            ymax = y;
            x_at_ymax = x;
        }
    }
    let x_span = xmax - xmin;
    let eps = if x_span.is_finite() { 1e-12 * x_span } else { 2e-12 * (0.5 * xmax - 0.5 * xmin) };
    let knots = collapse_replicate_knots(&finite_pts, eps);
    let left_vals: Vec<f64> = finite_pts.iter().filter(|&&(x, _)| (x - xmin).abs() <= eps).map(|&(_, y)| y).collect();
    let right_vals: Vec<f64> = finite_pts.iter().filter(|&&(x, _)| (xmax - x).abs() <= eps).map(|&(_, y)| y).collect();
    let y_at_xmin = if left_vals.is_empty() { finite_pts[0].1 } else { scaled_mean_slice(&left_vals) };
    let y_at_xmax = if right_vals.is_empty() { finite_pts[finite_pts.len() - 1].1 } else { scaled_mean_slice(&right_vals) };
    let xmid = 0.5 * xmin + 0.5 * xmax;
    let ymid = 0.5 * ymin + 0.5 * ymax;
    let y_at_xmid = interpolate_y_at_x_knots(&knots, xmid);
    let span = ymax - ymin;
    let sign = if y_at_xmax >= y_at_xmin { 1.0 } else { -1.0 };
    let est_50 = estimate_x_at_ymid(points);
    let x_at_ymid = if est_50.is_finite() { est_50 } else { xmid };
    let (slope_at_xmin, slope_at_xmid, slope_at_xmax) = compute_empirical_slopes(&knots);
    [
        ymin,
        ymax,
        xmin,
        xmax,
        xmid,
        ymid,
        x_at_ymin,
        x_at_ymax,
        x_at_ymid,
        x_at_ymid,
        y_at_xmin,
        y_at_xmid,
        y_at_xmax,
        span,
        sign,
        1.0,
        mean_col_title,
        log_mean_col_title,
        slope_at_xmin,
        slope_at_xmid,
        slope_at_xmax,
    ]
}

pub(in crate::dsl) fn canonicalize_init_expr(
    expr: &mut Expr,
    any_slots: &HashMap<String, (usize, usize)>,
    specific_slots: Option<&HashMap<String, (usize, usize)>>,
) {
    let mut stack = vec![expr];
    while let Some(node) = stack.pop() {
        match node {
            Expr::Num(_) => {}
            Expr::Ident(name) => {
                let is_shadowed = any_slots.contains_key(name.as_str()) || specific_slots.is_some_and(|m| m.contains_key(name.as_str()));
                if !is_shadowed && let Some(&canon) = INIT_STAT_NAMES.iter().find(|&&s| s.eq_ignore_ascii_case(name)) {
                    *name = canon.to_owned();
                }
            }
            Expr::Unary { rhs, .. } => stack.push(rhs.as_mut()),
            Expr::Binary { lhs, rhs, .. } => {
                stack.push(lhs.as_mut());
                stack.push(rhs.as_mut());
            }
            Expr::Call { args, .. } => {
                for arg in args {
                    stack.push(arg);
                }
            }
            Expr::If { cond, then_br, else_br } => {
                stack.push(cond.as_mut());
                stack.push(then_br.as_mut());
                stack.push(else_br.as_mut());
            }
        }
    }
}

fn with_line(mut err: FitError, line_no: usize) -> FitError {
    if let FitError::DslCompileError { line, .. } = &mut err
        && *line <= 1
    {
        *line = line_no;
    }
    err
}

pub(in crate::dsl) fn ensure_no_data_vars(prog: &CompiledProgram, section_name: &str, line_no: usize) -> Result<(), FitError> {
    if prog.code.iter().any(|op| matches!(op, OpCode::LoadPredictor(_) | OpCode::LoadY)) {
        return Err(FitError::DslCompileError { message: format!("{section_name} cannot reference X or Y"), line: line_no, column: 1 });
    }
    Ok(())
}

/// Return `true` when every dataset matching `target` is guaranteed to be matched by at least
/// one filter in `providers` (exact finite/cofinite set coverage over `DatasetFilter`).
fn filter_is_covered_by(target: &DatasetFilter, providers: &[DatasetFilter]) -> bool {
    if providers.contains(&DatasetFilter::Any) {
        return true;
    }
    let mut excludes = providers.iter().filter_map(|p| match p {
        DatasetFilter::Exclude(v) => Some(v.as_slice()),
        _ => None,
    });
    if let Some(first_excl) = excludes.next() {
        let mut missed: Vec<usize> = first_excl.to_vec();
        for excl in excludes {
            missed.retain(|ds| excl.contains(ds));
        }
        for p in providers {
            if let DatasetFilter::Include(inc) = p {
                missed.retain(|ds| !inc.contains(ds));
            }
        }
        return match target {
            DatasetFilter::Any => missed.is_empty(),
            DatasetFilter::Exclude(t) => missed.iter().all(|ds| t.contains(ds)),
            DatasetFilter::Include(t) => t.iter().all(|ds| !missed.contains(ds)),
        };
    }
    let DatasetFilter::Include(target_ids) = target else {
        return false;
    };
    target_ids.iter().all(|ds| providers.iter().any(|p| p.matches(*ds)))
}

struct InitSlotTable {
    any_slots: HashMap<String, (usize, usize)>,
    scoped_slots: HashMap<String, (usize, usize)>,
    slot_filters: Vec<Vec<DatasetFilter>>,
    slot_names: Vec<Vec<String>>,
}

impl InitSlotTable {
    fn new() -> Self {
        Self { any_slots: HashMap::new(), scoped_slots: HashMap::new(), slot_filters: Vec::new(), slot_names: Vec::new() }
    }

    fn lookup_slot(&self, name: &str) -> Option<usize> {
        self.any_slots.get(name).or_else(|| self.scoped_slots.get(name)).map(|&(slot, _)| slot)
    }

    fn covered_specific(&self, filter: &DatasetFilter) -> Option<HashMap<String, (usize, usize)>> {
        if self.scoped_slots.is_empty() {
            return None;
        }
        let mut out = HashMap::new();
        for (name, &(slot, ord)) in &self.scoped_slots {
            if filter_is_covered_by(filter, &self.slot_filters[slot]) {
                out.insert(name.clone(), (slot, ord));
            }
        }
        (!out.is_empty()).then_some(out)
    }

    fn register(&mut self, name: String, canon_param: Option<&str>, filter: &DatasetFilter, rule_idx: usize) -> usize {
        let slot = self.lookup_slot(&name).or_else(|| canon_param.and_then(|c| self.lookup_slot(c))).unwrap_or_else(|| {
            let s = self.slot_filters.len();
            self.slot_filters.push(Vec::new());
            self.slot_names.push(Vec::new());
            s
        });
        if !self.slot_names[slot].iter().any(|existing| existing == &name) {
            self.slot_names[slot].push(name);
        }
        if let Some(canon) = canon_param
            && !self.slot_names[slot].iter().any(|existing| existing == canon)
        {
            self.slot_names[slot].push(canon.to_owned());
        }
        let filters = &mut self.slot_filters[slot];
        if *filter == DatasetFilter::Any {
            filters.clear();
            filters.push(DatasetFilter::Any);
        } else if !filters.contains(&DatasetFilter::Any) && !filters.contains(filter) {
            filters.push(filter.clone());
        }
        let covers_any = filter_is_covered_by(&DatasetFilter::Any, &self.slot_filters[slot]);
        for spelling in &self.slot_names[slot] {
            if covers_any {
                self.scoped_slots.remove(spelling.as_str());
                self.any_slots.insert(spelling.clone(), (slot, rule_idx));
            } else {
                self.scoped_slots.insert(spelling.clone(), (slot, rule_idx));
            }
        }
        slot
    }

    fn slot_count(&self) -> usize {
        self.slot_filters.len()
    }
}

pub(in crate::dsl) fn compile_initial_rules(
    raw_init_lines: Vec<(usize, DatasetFilter, String, Expr)>,
    param_names: &[String],
    param_map: &HashMap<String, usize>,
    total_opcodes: &mut usize,
) -> Result<(Vec<CompiledInitRule>, usize), FitError> {
    if raw_init_lines.is_empty() {
        return Ok((Vec::new(), 0));
    }
    let stat_map: HashMap<String, usize> = INIT_STAT_NAMES.iter().enumerate().map(|(i, &n)| (n.to_owned(), i)).collect();
    let mut slots = InitSlotTable::new();
    let mut compiled = Vec::with_capacity(raw_init_lines.len());

    for (rule_idx, (line_no, filter, name, mut rhs)) in raw_init_lines.into_iter().enumerate() {
        let covered_scoped = slots.covered_specific(&filter);
        let specific = covered_scoped.as_ref();
        canonicalize_init_expr(&mut rhs, &slots.any_slots, specific);
        let resolver = LocalResolver::Scoped { any: &slots.any_slots, specific };
        let remaining = MAX_TOTAL_OPCODES.saturating_sub(*total_opcodes);
        let prog = compile_target_resolved(&rhs, &resolver, &stat_map, remaining).map_err(|e| with_line(e, line_no))?;
        *total_opcodes = total_opcodes.saturating_add(prog.code.len());
        if *total_opcodes > MAX_TOTAL_OPCODES {
            return Err(FitError::DslCompileError {
                message: format!("[InitialValues] exceeds total bytecode budget ({MAX_TOTAL_OPCODES} opcodes)"),
                line: line_no,
                column: 1,
            });
        }
        ensure_no_data_vars(&prog, "[InitialValues]", line_no)?;
        let param_idx = param_map.get(&name).copied().or_else(|| param_names.iter().position(|p| p.eq_ignore_ascii_case(&name)));
        let canon_param = param_idx.and_then(|idx| param_names.get(idx)).map(String::as_str);
        let slot = slots.register(name, canon_param, &filter, rule_idx);
        compiled.push(CompiledInitRule { filter, slot, param_idx, prog });
    }
    Ok((compiled, slots.slot_count()))
}

pub(in crate::dsl) type CompiledTransforms = Vec<(String, usize, CompiledProgram)>;

pub(in crate::dsl) fn compile_transforms(
    raw_transform_lines: Vec<(usize, String, Expr)>,
    param_map: &HashMap<String, usize>,
    total_opcodes: &mut usize,
) -> Result<(CompiledTransforms, usize), FitError> {
    if raw_transform_lines.is_empty() {
        return Ok((Vec::new(), 0));
    }
    let mut local_map: HashMap<String, usize> = HashMap::new();
    let mut compiled = Vec::with_capacity(raw_transform_lines.len());
    for (line_no, name, rhs) in raw_transform_lines {
        let resolver = LocalResolver::Flat(&local_map);
        let remaining = MAX_TOTAL_OPCODES.saturating_sub(*total_opcodes);
        let prog = compile_transform_target_resolved(&rhs, &resolver, param_map, remaining).map_err(|e| with_line(e, line_no))?;
        *total_opcodes = total_opcodes.saturating_add(prog.code.len());
        if *total_opcodes > MAX_TOTAL_OPCODES {
            return Err(FitError::DslCompileError {
                message: format!("[Transforms] exceeds total bytecode budget ({MAX_TOTAL_OPCODES} opcodes)"),
                line: line_no,
                column: 1,
            });
        }
        ensure_no_data_vars(&prog, "[Transforms]", line_no)?;
        let slot = if let Some(&s) = local_map.get(&name) {
            s
        } else {
            let s = local_map.len();
            local_map.insert(name.clone(), s);
            s
        };
        compiled.push((name, slot, prog));
    }
    Ok((compiled, local_map.len()))
}

pub(crate) fn expr_references_y(expr: &Expr) -> bool {
    let mut stack = vec![expr];
    while let Some(node) = stack.pop() {
        match node {
            Expr::Num(_) => {}
            Expr::Ident(n) => {
                if n.eq_ignore_ascii_case("Y") {
                    return true;
                }
            }
            Expr::Unary { rhs, .. } => stack.push(rhs),
            Expr::Binary { lhs, rhs, .. } => {
                stack.push(rhs);
                stack.push(lhs);
            }
            Expr::Call { args, .. } => {
                for a in args {
                    stack.push(a);
                }
            }
            Expr::If { cond, then_br, else_br } => {
                stack.push(else_br);
                stack.push(then_br);
                stack.push(cond);
            }
        }
    }
    false
}

/// Parse a 1-based multi-column predictor identifier (`X1`, `X2`, ..., `x2`) into its
/// zero-based predictor index (`0`, `1`, ...). Returns `None` for `"X"`, `"X0"`, `"X00"`,
/// non-digit suffixes, or integer overflow.
pub(in crate::dsl) fn parse_predictor_index(name: &str) -> Option<usize> {
    let rest = name.strip_prefix(['X', 'x'])?;
    if rest.is_empty() || !rest.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    rest.parse::<usize>().ok()?.checked_sub(1)
}

pub(in crate::dsl) fn is_builtin_constant_or_var(name: &str) -> bool {
    if parse_predictor_index(name).is_some() {
        return true;
    }
    let u = name.to_ascii_uppercase();
    matches!(u.as_str(), "X" | "T" | "Y" | "DS" | "DATASET" | "PI" | "E" | "LN2" | "LN10" | "SQRT2" | "INF" | "NAN")
}

pub(super) fn collect_free_idents_with_declared_locals(
    expr: &Expr,
    bound_locals: &BTreeSet<String>,
    declared_locals: &HashSet<&str>,
    seen: &mut BTreeSet<String>,
    order: &mut Vec<String>,
) {
    let mut stack = vec![expr];
    while let Some(node) = stack.pop() {
        match node {
            Expr::Num(_) => {}
            Expr::Ident(name) => {
                if !bound_locals.contains(name)
                    && (!is_builtin_constant_or_var(name) || declared_locals.contains(name.as_str()))
                    && !seen.contains(name)
                {
                    seen.insert(name.clone());
                    order.push(name.clone());
                }
            }
            Expr::Unary { rhs, .. } => stack.push(rhs),
            Expr::Binary { lhs, rhs, .. } => {
                stack.push(rhs);
                stack.push(lhs);
            }
            Expr::Call { args, .. } => {
                for a in args.iter().rev() {
                    stack.push(a);
                }
            }
            Expr::If { cond, then_br, else_br } => {
                stack.push(else_br);
                stack.push(then_br);
                stack.push(cond);
            }
        }
    }
}

pub(in crate::dsl) fn collect_free_idents(expr: &Expr, bound_locals: &BTreeSet<String>, seen: &mut BTreeSet<String>, order: &mut Vec<String>) {
    let empty_declared = HashSet::new();
    collect_free_idents_with_declared_locals(expr, bound_locals, &empty_declared, seen, order);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ols_slope_is_scale_invariant_across_extreme_and_subnormal_regimes() {
        // oracle: exact linear relation y = 2.5 * x across normal (1e-300..1e307) and subnormal (1e-315) scales
        for &(scale, rel_tol) in &[(1e-315_f64, 1e-8), (1e-300, 1e-12), (1e-160, 1e-12), (1e-26, 1e-12), (1.0, 1e-12), (1e160, 1e-12), (1e307, 1e-12)]
        {
            let pts: Vec<(f64, f64)> = (1..=6).map(|i| (i as f64 * scale, 2.5 * i as f64 * scale)).collect();
            let s = ols_slope(&pts);
            assert!(s.is_finite(), "ols_slope must be finite at scale {scale:e}, got {s}");
            assert!((s - 2.5).abs() <= rel_tol * 2.5, "ols_slope mismatch at scale {scale:e}: got {s}");
        }

        // Near-overflow opposite-sign span [-1.5e308, 1.5e308] where x - mx can overflow unscaled.
        let wide_pts = [(-1.5e308, -1.5e308), (-1.5e308, -1.5e308), (1.5e308, 1.5e308)];
        let s_wide = ols_slope(&wide_pts);
        assert!(s_wide.is_finite() && (s_wide - 1.0).abs() <= 1e-12, "wide slope={s_wide}");

        // Degenerate cases: < 2 pts, constant X -> NaN; constant Y -> 0.0.
        assert!(ols_slope(&[]).is_nan());
        assert!(ols_slope(&[(1.0, 2.0)]).is_nan());
        assert!(ols_slope(&[(3.0, 1.0), (3.0, 2.0), (3.0, 3.0)]).is_nan());
        assert_eq!(ols_slope(&[(1.0, 7.0), (2.0, 7.0), (4.0, 7.0)]), 0.0);
    }

    #[test]
    fn compute_dataset_stats_preserves_interpolation_knots_and_midpoints_at_extreme_scales() {
        // Femtomolar non-uniform spacing: xmid falls asymmetrically between knots[0] and knots[1].
        let femto_pts = [DataPoint::xy(0.0, 0.0), DataPoint::xy(4e-16, 4.0), DataPoint::xy(1e-15, 10.0)];
        let femto_stats = compute_dataset_stats(&femto_pts, &[]);
        // XMID = 5e-16 lies 1/6 of the way from 4e-16 (y=4) to 1e-15 (y=10) -> YATXMID = 5.0.
        assert!((femto_stats[4] - 5e-16).abs() <= 1e-28, "femto XMID={}", femto_stats[4]);
        assert!((femto_stats[11] - 5.0).abs() <= 1e-12, "femto YATXMID must interpolate, got {}", femto_stats[11]);

        // Yoctomolar scale (|x| <= 1e-24): knots must not collapse and empirical slopes stay exact.
        let yocto_pts: Vec<DataPoint> = (1..=5).map(|i| DataPoint::xy(i as f64 * 1e-26, 3.0 * i as f64 * 1e-26)).collect();
        let yocto_stats = compute_dataset_stats(&yocto_pts, &[]);
        for idx in [18, 19, 20] {
            assert!(yocto_stats[idx].is_finite() && (yocto_stats[idx] - 3.0).abs() <= 1e-12, "yocto SLOPEAT*[{idx}]={}", yocto_stats[idx]);
        }

        // Near-overflow scale (~1e308): XMID and YMID must not overflow to +Inf.
        let huge_pts = [DataPoint::xy(1.0e308, 1.0e308), DataPoint::xy(1.2e308, 1.2e308), DataPoint::xy(1.4e308, 1.4e308)];
        let huge_stats = compute_dataset_stats(&huge_pts, &[]);
        assert!(huge_stats[4].is_finite() && (huge_stats[4] - 1.2e308).abs() <= 1e296, "huge XMID={}", huge_stats[4]);
        assert!(huge_stats[5].is_finite() && (huge_stats[5] - 1.2e308).abs() <= 1e296, "huge YMID={}", huge_stats[5]);
        assert!(huge_stats[11].is_finite() && (huge_stats[11] - 1.2e308).abs() <= 1e296, "huge YATXMID={}", huge_stats[11]);
        for idx in [18, 19, 20] {
            assert!(huge_stats[idx].is_finite() && (huge_stats[idx] - 1.0).abs() <= 1e-12, "huge SLOPEAT*[{idx}]={}", huge_stats[idx]);
        }
    }
}
