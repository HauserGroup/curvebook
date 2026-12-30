//! Keeps stored group numbers (controls, selected pairs, preselected cells, graph brackets) on the
//! groups they were chosen for.
//!
//! - Factorial analyses: the factor is stored in `control_factor` the first time it can be resolved.
//! - Multiple Variables tables: `AnalysisSpec::level_numbering` names the levels behind the numbers,
//!   and the numbers move to the same names before every calculation.
//! - Texts and settings that quote a value of a group: the same names keep the quoted number on its group.
//! - Brackets on Grouped tables: `PairwiseBracketSpec::cells` names the table cells.
//!
//! Projects from older versions store bare numbers. They are given the meaning they had there when
//! the project is opened.

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet, HashSet};

use curvebook_doc::{
    AnalysisKind, AnalysisSpec, Cell, CellValue, CmhSpec, ComparedCell, CurveContrastFamily, DataSheet, ErrorCode, FactorialAnovaSpec, FormulaTerm,
    GlmFamily, LevelNumbering, ModelFormulaSpec, MultipleVariablesTable, MultiplicitySpec, NonlinearFitSpec, ParameterScope, ProjectDocument,
    ResultSheet, ResultStatus, SheetId, SurvivalAnalysisSpec, TableArchetype, TableKind, TwoGroupMethod, TwoGroupSpec, VariableColumn, VariableRole,
    has_spec_level_references, nl_selected_data_sets_are_curves, quoted_data_set_numbers, renumber_result_model_equations, renumber_result_quotes,
    settle_spec_level_references,
};

use crate::EngineError;
use crate::dag::resolve_source_table;

/// Groups that the numbers of `analysis` count in the current data of `source`; `None` when the
/// analysis has no groups named by levels or they cannot be read.
fn current_level_numbering(source: &DataSheet, analysis: &AnalysisSpec) -> Option<Vec<LevelNumbering>> {
    let TableArchetype::MultipleVariables(mv) = &source.archetype else {
        return None;
    };
    match &analysis.kind {
        AnalysisKind::FactorialAnova(spec) => Some(curvebook_stats::anova::factorial_level_numbering(mv, spec)),
        AnalysisKind::Ancova(spec) => curvebook_stats::anova::ancova_level_numbering(source, analysis, spec).map(|n| vec![n]),
        AnalysisKind::Survival(spec @ SurvivalAnalysisSpec::KaplanMeier { .. }) => {
            curvebook_stats::survival::kaplan_meier_level_numbering(source, analysis, spec).map(|n| vec![n])
        }
        AnalysisKind::NonlinearRegression(spec) => curve_level_numbering(source, spec).map(|n| vec![n]),
        AnalysisKind::CompetingRisks(spec) => {
            let levels = curvebook_stats::competing_risks::mv_group_labels(mv, &analysis.selected_data_sets, spec)?;
            Some(vec![LevelNumbering::single(spec.group_column?, levels)])
        }
        _ => None,
    }
}

/// Groups behind the curves of a fit (one or more response columns); `None` when a curve is not
/// keyed by group levels.
fn curve_level_numbering(source: &DataSheet, spec: &NonlinearFitSpec) -> Option<LevelNumbering> {
    if spec.mv_group_columns.is_empty() {
        return None;
    }
    let responses: Vec<usize> = if spec.mv_y_columns.is_empty() { spec.mv_y_column.into_iter().collect() } else { spec.mv_y_columns.clone() };
    let keys = curvebook_fit::extract_mv_curve_keys(source, &spec.mv_group_columns, &spec.mv_x_columns, &responses).ok()?;
    let multi_y = responses.len() > 1;
    let levels = keys
        .into_iter()
        .map(|(y_slot, mut tokens)| {
            if multi_y {
                tokens.push(format!("__cb_y_{y_slot}"));
            }
            tokens
        })
        .collect();
    Some(LevelNumbering { columns: spec.mv_group_columns.clone(), levels })
}

fn push_formula_columns(formula: &ModelFormulaSpec, out: &mut Vec<usize>) {
    let mut push_unique = |c: usize| {
        if !out.contains(&c) {
            out.push(c);
        }
    };
    for term in &formula.terms {
        match *term {
            FormulaTerm::Main(c) | FormulaTerm::Power { column: c, .. } | FormulaTerm::Sqrt(c) | FormulaTerm::Ln(c) | FormulaTerm::Log10(c) => {
                push_unique(c);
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
}

fn formula_predictor_columns(
    predictor_columns: &[usize],
    formula: Option<&ModelFormulaSpec>,
    nested_comparison: Option<&ModelFormulaSpec>,
) -> Vec<usize> {
    let mut cols = predictor_columns.to_vec();
    if cols.is_empty()
        && let Some(f) = formula
    {
        push_formula_columns(f, &mut cols);
        if let Some(nf) = nested_comparison {
            push_formula_columns(nf, &mut cols);
        }
    }
    cols
}

fn default_formula_reference_level_for_col(mv: &MultipleVariablesTable, col: usize, required_cols: &[usize]) -> Option<String> {
    let var = mv.variables.get(col)?;
    if var.role != VariableRole::Categorical {
        return None;
    }
    let n_rows = mv.row_count();
    let mut active_tokens: BTreeSet<String> = BTreeSet::new();
    for r in 0..n_rows {
        let row_ok = required_cols.iter().all(|&rc| {
            mv.variables.get(rc).and_then(|v| v.cells.get(r)).is_some_and(|cell| {
                !cell.excluded
                    && match &cell.value {
                        CellValue::Text(s) => !s.trim().is_empty(),
                        CellValue::Number(x) => x.is_finite(),
                        CellValue::Empty => false,
                    }
            })
        });
        if !row_ok {
            continue;
        }
        if let Some(cell) = var.cells.get(r) {
            let tok = match &cell.value {
                CellValue::Text(s) if !s.trim().is_empty() => Some(s.trim().to_owned()),
                CellValue::Number(v) if v.is_finite() => Some(format!("{v}")),
                _ => None,
            };
            if let Some(t) = tok {
                active_tokens.insert(t);
            }
        }
    }
    if active_tokens.is_empty() {
        return None;
    }
    var.ordered_levels_with(&var.level_order).into_iter().find(|s| active_tokens.contains(&s.level)).map(|s| s.level)
}

fn collect_missing_formula_reference_levels(source: &DataSheet, analysis: &AnalysisSpec) -> Vec<(usize, String)> {
    let TableArchetype::MultipleVariables(mv) = &source.archetype else {
        return Vec::new();
    };
    let (pred_cols, mut required_cols, existing_refs): (Vec<usize>, Vec<usize>, &[(usize, String)]) = match &analysis.kind {
        AnalysisKind::GeneralizedLinearModel(spec) => {
            let preds = formula_predictor_columns(&spec.predictor_columns, spec.formula.as_ref(), spec.nested_comparison.as_ref());
            let mut req = vec![spec.response_column];
            req.extend(preds.iter().copied());
            (preds, req, &spec.reference_levels)
        }
        AnalysisKind::Survival(SurvivalAnalysisSpec::CoxProportionalHazards {
            time_column,
            status_column,
            predictor_columns,
            formula,
            nested_comparison,
            reference_levels,
            ..
        }) => {
            let preds = formula_predictor_columns(predictor_columns, formula.as_ref(), nested_comparison.as_ref());
            let mut req = vec![*time_column, *status_column];
            req.extend(preds.iter().copied());
            (preds, req, reference_levels)
        }
        _ => return Vec::new(),
    };
    required_cols.sort_unstable();
    required_cols.dedup();
    let mut missing = Vec::new();
    for pc in pred_cols {
        if existing_refs.iter().any(|(c, _)| *c == pc) {
            continue;
        }
        if let Some(lvl) = default_formula_reference_level_for_col(mv, pc, &required_cols) {
            missing.push((pc, lvl));
        }
    }
    missing
}

/// Pin default baseline `reference_levels` for categorical `GLM` / `CoxProportionalHazards`
/// predictors so subsequent exclusions, row edits, level reorders, or alphabetical recodes cannot
/// silently flip regression baseline coding (`F59c`).
fn pin_default_formula_reference_levels(source: &DataSheet, analysis: &mut AnalysisSpec) {
    let missing = collect_missing_formula_reference_levels(source, analysis);
    if missing.is_empty() {
        return;
    }
    match &mut analysis.kind {
        AnalysisKind::GeneralizedLinearModel(spec) => spec.reference_levels.extend(missing),
        AnalysisKind::Survival(SurvivalAnalysisSpec::CoxProportionalHazards { reference_levels, .. }) => reference_levels.extend(missing),
        _ => {}
    }
}

/// Return `true` when `method` is a one-sample test that does not split rows by a categorical group column.
const fn is_one_sample_two_group(method: TwoGroupMethod) -> bool {
    match method {
        TwoGroupMethod::OneSampleT { .. } | TwoGroupMethod::OneSampleWilcoxon { .. } | TwoGroupMethod::OneSampleRatioT { .. } => true,
        TwoGroupMethod::UnpairedT
        | TwoGroupMethod::WelchT
        | TwoGroupMethod::PairedT
        | TwoGroupMethod::RatioPairedT
        | TwoGroupMethod::LognormalUnpairedT
        | TwoGroupMethod::LognormalWelchT
        | TwoGroupMethod::MannWhitneyU
        | TwoGroupMethod::BrunnerMunzel
        | TwoGroupMethod::WilcoxonSignedRank
        | TwoGroupMethod::KolmogorovSmirnov
        | TwoGroupMethod::PairedSignTest
        | TwoGroupMethod::ShiftFunction
        | TwoGroupMethod::YuenT
        | TwoGroupMethod::PairedYuenT => false,
    }
}

/// Return `true` when `kind` uses `AnalysisSpec::level_numbering` to pin binary level polarity
/// (`[lvl_0, lvl_1]`) across level reorders, frequency shifts, and recodes (`F59d`).
const fn uses_pinned_binary_polarity(kind: &AnalysisKind) -> bool {
    match kind {
        AnalysisKind::TwoGroupComparison(spec) => !is_one_sample_two_group(spec.method),
        AnalysisKind::CochranMantelHaenszel(_) => true,
        AnalysisKind::GeneralizedLinearModel(spec) => matches!(spec.family, GlmFamily::Logistic),
        _ => false,
    }
}

/// Return `true` when `entry` is a valid 2-level single-column polarity pin for `col`.
fn is_valid_binary_pin(entry: &LevelNumbering, col: usize) -> bool {
    entry.columns.as_slice() == [col] && matches!(entry.levels.as_slice(), [a, b] if a.len() == 1 && b.len() == 1 && a != b)
}

fn resolve_mv_two_group_col(mv: &MultipleVariablesTable, analysis: &AnalysisSpec, spec: &TwoGroupSpec) -> Option<usize> {
    if let Some(col) = spec.mv_group_column {
        return (col < mv.variables.len()).then_some(col);
    }
    let pool: Vec<usize> = if analysis.selected_data_sets.is_empty() {
        (0..mv.variables.len()).collect()
    } else {
        if analysis.selected_data_sets.iter().any(|&c| c >= mv.variables.len()) {
            return None;
        }
        analysis.selected_data_sets.clone()
    };
    let mut cat_cols =
        pool.into_iter().filter(|&i| Some(i) != spec.mv_response_column && mv.variables.get(i).is_some_and(|v| v.role == VariableRole::Categorical));
    let first = cat_cols.next()?;
    cat_cols.next().is_none().then_some(first)
}

fn is_cmh_count_like_title(title: &str) -> bool {
    let t = title.trim().to_ascii_lowercase();
    matches!(
        t.as_str(),
        "count"
            | "counts"
            | "freq"
            | "frequency"
            | "frequencies"
            | "n"
            | "weight"
            | "weights"
            | "cases"
            | "subjects"
            | "total"
            | "obs"
            | "observations"
    ) || t.contains("count")
        || t.contains("freq")
}

fn is_valid_cmh_count_value(v: f64) -> bool {
    v.is_finite() && v >= 0.0 && (v - v.round()).abs() <= 1e-9 && v <= (u64::MAX as f64)
}

fn column_is_valid_auto_cmh_count(col: &VariableColumn) -> bool {
    if !matches!(col.role, VariableRole::Continuous | VariableRole::Calculated) || !is_cmh_count_like_title(&col.title) {
        return false;
    }
    let mut saw_active = false;
    for cell in &col.cells {
        if let Some(v) = cell.active_number() {
            if !is_valid_cmh_count_value(v) {
                return false;
            }
            saw_active = true;
        }
    }
    saw_active
}

fn resolve_mv_cmh_cols(mv: &MultipleVariablesTable, spec: &CmhSpec) -> Option<(usize, usize, usize, Option<usize>)> {
    let n_vars = mv.variables.len();
    if n_vars < 3 {
        return None;
    }
    let cat_cols: Vec<usize> = mv.variables.iter().enumerate().filter(|(_, v)| v.role == VariableRole::Categorical).map(|(i, _)| i).collect();
    let pick = |explicit: Option<usize>, used: &[usize]| -> Option<usize> {
        if let Some(idx) = explicit {
            (idx < n_vars && !used.contains(&idx)).then_some(idx)
        } else {
            cat_cols.iter().copied().find(|c| !used.contains(c))
        }
    };
    let exp_col = pick(spec.exposure_column, &[])?;
    let out_col = pick(spec.outcome_column, &[exp_col])?;
    let str_col = pick(spec.stratum_column, &[exp_col, out_col])?;
    let cnt_col = match spec.count_column {
        Some(idx) if idx < n_vars && idx != exp_col && idx != out_col && idx != str_col => Some(idx),
        Some(_) => return None,
        None => mv
            .variables
            .iter()
            .enumerate()
            .find(|&(i, v)| i != exp_col && i != out_col && i != str_col && column_is_valid_auto_cmh_count(v))
            .map(|(i, _)| i),
    };
    Some((exp_col, out_col, str_col, cnt_col))
}

fn order_cmh_active_levels(col: &VariableColumn, active_first_seen: Vec<String>) -> Vec<String> {
    let mut ordered = Vec::with_capacity(active_first_seen.len());
    let mut ordered_set: HashSet<String> = HashSet::with_capacity(active_first_seen.len());
    {
        let active_set: HashSet<&str> = active_first_seen.iter().map(String::as_str).collect();
        for s in col.ordered_levels() {
            if active_set.contains(s.level.as_str()) && ordered_set.insert(s.level.clone()) {
                ordered.push(s.level);
            }
        }
    }
    for lvl in active_first_seen {
        if ordered_set.insert(lvl.clone()) {
            ordered.push(lvl);
        }
    }
    ordered
}

fn cmh_active_exp_out_levels(
    mv: &MultipleVariablesTable,
    exp_col: usize,
    out_col: usize,
    str_col: usize,
    cnt_col: Option<usize>,
) -> Option<(Vec<String>, Vec<String>)> {
    let (exp_var, out_var, str_var) = (mv.variables.get(exp_col)?, mv.variables.get(out_col)?, mv.variables.get(str_col)?);
    let cnt_var = match cnt_col {
        Some(cc) => Some(mv.variables.get(cc)?),
        None => None,
    };
    let mut exp_seen = Vec::new();
    let mut exp_set = HashSet::new();
    let mut out_seen = Vec::new();
    let mut out_set = HashSet::new();
    for row in 0..mv.row_count() {
        let e_tok = exp_var.cells.get(row).and_then(|c| c.categorical_token().map(Cow::into_owned));
        let o_tok = out_var.cells.get(row).and_then(|c| c.categorical_token().map(Cow::into_owned));
        let s_tok = str_var.cells.get(row).and_then(|c| c.categorical_token().map(Cow::into_owned));
        let cnt_ok = cnt_var.is_none_or(|v| v.cells.get(row).and_then(Cell::active_number).is_some_and(is_valid_cmh_count_value));
        if let (Some(e), Some(o), Some(_), true) = (e_tok, o_tok, s_tok, cnt_ok) {
            if exp_set.insert(e.clone()) {
                exp_seen.push(e);
            }
            if out_set.insert(o.clone()) {
                out_seen.push(o);
            }
        }
    }
    Some((order_cmh_active_levels(exp_var, exp_seen), order_cmh_active_levels(out_var, out_seen)))
}

fn logistic_binary_text_levels(var: &VariableColumn, row_count: usize) -> Vec<String> {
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
    if !(var.role == VariableRole::Categorical || (has_text && !has_num)) {
        return Vec::new();
    }
    if var.cells.len() <= row_count {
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
    }
}

/// Compute desired binary-polarity `level_numbering` entries for MV `TwoGroupComparison`,
/// `CochranMantelHaenszel`, and `GeneralizedLinearModel(Logistic)`, preserving any already-pinned
/// valid 2-level entry for the active column(s) (`F59d`).
///
/// Returns `None` when the analysis does not use pinned binary polarity or when its column
/// selection is currently poisoned/unresolvable (leaving any existing pins untouched).
fn desired_binary_polarity_pins(source: &DataSheet, analysis: &AnalysisSpec) -> Option<Vec<LevelNumbering>> {
    if !uses_pinned_binary_polarity(&analysis.kind) {
        return None;
    }
    let TableArchetype::MultipleVariables(mv) = &source.archetype else {
        return Some(Vec::new());
    };
    match &analysis.kind {
        AnalysisKind::TwoGroupComparison(spec) => {
            let Some(g_col) = resolve_mv_two_group_col(mv, analysis, spec) else {
                return spec.mv_group_column.is_none().then(Vec::new);
            };
            if let Some(existing) = analysis.level_numbering.iter().find(|n| is_valid_binary_pin(n, g_col)) {
                return Some(vec![existing.clone()]);
            }
            let levels: Vec<String> =
                mv.variables.get(g_col)?.ordered_levels().into_iter().filter(|l| l.included_count > 0).map(|l| l.level).collect();
            if levels.len() == 2 { Some(vec![LevelNumbering::single(g_col, levels)]) } else { Some(Vec::new()) }
        }
        AnalysisKind::CochranMantelHaenszel(spec) => {
            let (exp_col, out_col, str_col, cnt_col) = resolve_mv_cmh_cols(mv, spec)?;
            let existing_exp = analysis.level_numbering.iter().find(|n| is_valid_binary_pin(n, exp_col)).cloned();
            let existing_out = analysis.level_numbering.iter().find(|n| is_valid_binary_pin(n, out_col)).cloned();
            if let (Some(e), Some(o)) = (&existing_exp, &existing_out) {
                return Some(vec![e.clone(), o.clone()]);
            }
            let (exp_levels, out_levels) = cmh_active_exp_out_levels(mv, exp_col, out_col, str_col, cnt_col)?;
            let mut pins = Vec::with_capacity(2);
            if let Some(e) = existing_exp {
                pins.push(e);
            } else if exp_levels.len() == 2 {
                pins.push(LevelNumbering::single(exp_col, exp_levels));
            }
            if let Some(o) = existing_out {
                pins.push(o);
            } else if out_levels.len() == 2 {
                pins.push(LevelNumbering::single(out_col, out_levels));
            }
            Some(pins)
        }
        AnalysisKind::GeneralizedLinearModel(spec) if spec.family == GlmFamily::Logistic => {
            let resp_col = spec.response_column;
            let var = mv.variables.get(resp_col)?;
            if let Some(existing) = analysis.level_numbering.iter().find(|n| is_valid_binary_pin(n, resp_col)) {
                return Some(vec![existing.clone()]);
            }
            let levels = logistic_binary_text_levels(var, mv.row_count());
            if levels.len() == 2 { Some(vec![LevelNumbering::single(resp_col, levels)]) } else { Some(Vec::new()) }
        }
        _ => None,
    }
}

fn needs_binary_polarity_pin(source: &DataSheet, analysis: &AnalysisSpec) -> bool {
    desired_binary_polarity_pins(source, analysis).is_some_and(|desired| desired != analysis.level_numbering)
}

/// Clear stale binary-polarity pins when `analysis.updateParams` changes the grouping/exposure/
/// outcome/response column, GLM family, or analysis variant so the new selection settles cleanly.
fn clear_stale_binary_polarity_pins(source: &DataSheet, previous: &AnalysisSpec, updated: &mut AnalysisSpec) {
    if std::mem::discriminant(&previous.kind) != std::mem::discriminant(&updated.kind) {
        updated.level_numbering.clear();
        return;
    }
    match (&previous.kind, &updated.kind) {
        (AnalysisKind::TwoGroupComparison(old), AnalysisKind::TwoGroupComparison(new)) => {
            let col_changed = old.mv_group_column != new.mv_group_column
                || is_one_sample_two_group(old.method) != is_one_sample_two_group(new.method)
                || (old.mv_group_column.is_none() && previous.selected_data_sets != updated.selected_data_sets);
            if col_changed {
                updated.level_numbering.clear();
            }
        }
        (AnalysisKind::CochranMantelHaenszel(old), AnalysisKind::CochranMantelHaenszel(new)) => {
            let exp_changed = old.exposure_column != new.exposure_column;
            let out_changed = old.outcome_column != new.outcome_column;
            if exp_changed && out_changed {
                updated.level_numbering.clear();
            } else if exp_changed || out_changed {
                let TableArchetype::MultipleVariables(mv) = &source.archetype else {
                    updated.level_numbering.clear();
                    return;
                };
                let old_cols = resolve_mv_cmh_cols(mv, old);
                let new_cols = resolve_mv_cmh_cols(mv, new);
                let keep_col = match (exp_changed, old_cols, new_cols) {
                    (true, Some((_, old_out, _, _)), Some((_, new_out, _, _))) if old_out == new_out => Some(new_out),
                    (false, Some((old_exp, _, _, _)), Some((new_exp, _, _, _))) if old_exp == new_exp => Some(new_exp),
                    _ => None,
                };
                updated.level_numbering.retain(|n| keep_col.is_some_and(|c| is_valid_binary_pin(n, c)));
            }
        }
        (AnalysisKind::GeneralizedLinearModel(old), AnalysisKind::GeneralizedLinearModel(new))
            if old.response_column != new.response_column || old.family != new.family =>
        {
            updated.level_numbering.clear();
        }
        _ => {}
    }
}

/// Store the factor and the level names behind the group numbers of `analysis`, and move the numbers
/// to the same levels in the current data of `source`.
pub(crate) fn settle_analysis(source: &DataSheet, analysis: &mut AnalysisSpec) {
    pin_default_formula_reference_levels(source, analysis);
    if uses_pinned_binary_polarity(&analysis.kind) {
        if let Some(pins) = desired_binary_polarity_pins(source, analysis) {
            analysis.level_numbering = pins;
        }
        return;
    }
    if !has_spec_level_references(analysis) {
        // A quoted value may still need the names; `settle_with_quotes` decides.
        return;
    }
    if let AnalysisKind::FactorialAnova(spec) = &mut analysis.kind
        && spec.control_factor.is_none()
    {
        spec.control_factor = curvebook_stats::anova::resolve_reference_factor(&source.archetype, &analysis.selected_data_sets, spec);
    }
    if matches!(source.archetype, TableArchetype::MultipleVariables(_)) {
        if let Some(current) = current_level_numbering(source, analysis) {
            analysis.level_numbering = settle_spec_level_references(analysis, current);
        }
    } else {
        analysis.level_numbering.clear();
    }
}

/// The values of this analysis are numbered by group, so a quoted number counts levels.
fn numbers_values_by_group(kind: &AnalysisKind) -> bool {
    match kind {
        AnalysisKind::NonlinearRegression(spec) => !spec.mv_group_columns.is_empty(),
        AnalysisKind::TwoGroupComparison(spec) => spec.mv_group_column.is_some(),
        AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier { .. }) | AnalysisKind::CompetingRisks(_) => true,
        _ => false,
    }
}

/// Numbers that texts and settings use to quote values of `rs`, when these count levels in `source`.
fn quoted_levels(doc: &ProjectDocument, source: &DataSheet, rs: &ResultSheet) -> BTreeSet<usize> {
    if source.kind() == TableKind::MultipleVariables && numbers_values_by_group(&rs.analysis.kind) {
        quoted_data_set_numbers(doc, &rs.id)
    } else {
        BTreeSet::new()
    }
}

/// A recalculation can move numbers in texts, because they quote a value of a group.
pub(crate) fn has_quoted_levels(doc: &ProjectDocument) -> bool {
    doc.result_sheets.iter().any(|rs| {
        !rs.analysis.level_numbering.is_empty() && numbers_values_by_group(&rs.analysis.kind) && !quoted_data_set_numbers(doc, &rs.id).is_empty()
    })
}

/// Settle `analysis`, and return the new number of every value in `quoted` whose group has moved.
///
/// A quoted group without data keeps its name after the current groups, so the quote never shows the
/// value of another group.
fn settle_with_quotes(source: &DataSheet, analysis: &mut AnalysisSpec, quoted: &BTreeSet<usize>) -> BTreeMap<usize, usize> {
    let stored = analysis.level_numbering.first().cloned();
    settle_analysis(source, analysis);
    if !has_spec_level_references(analysis) && !uses_pinned_binary_polarity(&analysis.kind) {
        if quoted.is_empty() {
            analysis.level_numbering.clear();
        } else if let Some(current) = current_level_numbering(source, analysis) {
            analysis.level_numbering = current;
        }
    }
    let (Some(stored), Some(next)) = (stored, analysis.level_numbering.first_mut()) else {
        return BTreeMap::new();
    };
    if stored.columns != next.columns {
        return BTreeMap::new();
    }
    let mut moved = BTreeMap::new();
    for &number in quoted {
        let Some(names) = stored.levels.get(number) else {
            continue;
        };
        let position = next.levels.iter().position(|candidate| candidate == names).unwrap_or_else(|| {
            next.levels.push(names.clone());
            next.levels.len().saturating_sub(1)
        });
        if position != number {
            moved.insert(number, position);
        }
    }
    moved
}

/// Settle the analysis of result `index` before it is calculated.
pub(crate) fn settle_result(doc: &mut ProjectDocument, index: usize) {
    let Some(existing) = doc.result_sheets.get(index) else {
        return;
    };
    let Some(Ok(source)) = existing.analysis.source_sheet_id.as_ref().map(|id| resolve_source_table(doc, id)) else {
        return;
    };
    let quoted = quoted_levels(doc, source, existing);
    let needs_formula_refs = !collect_missing_formula_reference_levels(source, &existing.analysis).is_empty();
    let needs_polarity_pins = needs_binary_polarity_pin(source, &existing.analysis);
    if !has_spec_level_references(&existing.analysis)
        && existing.analysis.level_numbering.is_empty()
        && quoted.is_empty()
        && !needs_formula_refs
        && !needs_polarity_pins
    {
        return;
    }
    let mut analysis = existing.analysis.clone();
    let id = existing.id.clone();
    let moved = settle_with_quotes(source, &mut analysis, &quoted);
    if let Some(target) = doc.result_sheets.get_mut(index) {
        target.analysis = analysis;
    }
    if !moved.is_empty() {
        renumber_result_quotes(doc, &id, |number| moved.get(&number).copied().unwrap_or(number));
        renumber_result_model_equations(doc, &id, |number| moved.get(&number).copied().unwrap_or(number));
    }
}

/// Group numbers that a parameter change states itself. The others are inherited, and must keep
/// their groups.
#[derive(Debug, Clone, Copy)]
pub(crate) struct GivenReferences {
    /// A control group or selected pairs.
    levels: bool,
    /// The factor of the control group or pairs.
    factor: bool,
    /// Preselected cells.
    cells: bool,
    /// Curve contrasts, per-curve fixed parameters, or curve-indexed `selected_data_sets`.
    curves: bool,
    /// Explicit GLM/Cox categorical `reference_levels`.
    reference_levels: bool,
}

impl GivenReferences {
    /// Read which numbers are present in the parameter objects of a change.
    pub(crate) fn from_params(params: &[&serde_json::Value]) -> Self {
        let has = |key: &str| params.iter().any(|p| p.get(key).is_some_and(|v| !v.is_null()));
        let has_spec = params.iter().any(|p| p.get("multiplicity").is_some_and(serde_json::Value::is_object));
        Self {
            levels: has("control_column") || has("selected_pairs") || has_spec,
            factor: has("control_factor"),
            cells: has("preselected_pairs"),
            curves: has("parameter_contrasts") || has("parameter_rules") || has("selected_data_sets"),
            reference_levels: params.iter().any(|p| p.get("reference_levels").is_some()),
        }
    }
}

/// Follow a parameter change that leaves stored group numbers as they were in `previous`.
///
/// `previous` must be settled. Numbers given in the change count the current groups. A control or
/// pairs given without `control_factor` stay on the stored factor when it has those levels, and are
/// resolved again otherwise. `given` is `None` when the change replaced the whole analysis kind,
/// which then states every number itself.
pub(crate) fn follow_parameter_change(
    source: &DataSheet,
    previous: &AnalysisSpec,
    updated: &mut AnalysisSpec,
    given: Option<GivenReferences>,
) -> Result<(), EngineError> {
    updated.level_numbering.clone_from(&previous.level_numbering);
    clear_stale_binary_polarity_pins(source, previous, updated);
    let Some(given) = given else {
        return Ok(());
    };
    let selected = updated.selected_data_sets.clone();
    let cohort_columns = |numbering: Option<&LevelNumbering>| numbering.map(|n| n.columns.clone());
    let new_cohorts = if matches!(updated.kind, AnalysisKind::Survival(_)) { current_level_numbering(source, updated) } else { None };
    match (&previous.kind, &mut updated.kind) {
        (AnalysisKind::FactorialAnova(old), AnalysisKind::FactorialAnova(new)) => follow_factorial_change(source, &selected, old, new, given),
        (AnalysisKind::Ancova(old), AnalysisKind::Ancova(new))
            if source.kind() == TableKind::Xy && !given.levels && old.multiplicity == new.multiplicity =>
        {
            let columns = source.archetype.column_count();
            let analysed = |selection: &[usize]| -> Vec<usize> { if selection.is_empty() { (0..columns).collect() } else { selection.to_vec() } };
            let (before, after) = (analysed(&previous.selected_data_sets), analysed(&selected));
            let mut dropped = false;
            new.multiplicity.for_each_level_number(|index| match before.get(*index).map(|c| after.iter().position(|a| a == c)) {
                Some(Some(position)) => *index = position,
                Some(None) => dropped = true,
                None => {}
            });
            if dropped {
                Err(needs_new_reference("/selected_data_sets", "the comparisons refer to a data set that is no longer analysed"))
            } else {
                Ok(())
            }
        }
        (AnalysisKind::Ancova(old), AnalysisKind::Ancova(new))
            if !given.levels && old.group_column != new.group_column && names_same_numbers(&old.multiplicity, &new.multiplicity) =>
        {
            Err(needs_new_reference("/group_column", "the chosen control group or compared pairs are groups of another column"))
        }
        (AnalysisKind::Survival(old), AnalysisKind::Survival(new)) if !given.levels => {
            let (
                SurvivalAnalysisSpec::KaplanMeier { multiplicity: before, mv_status_columns: old_status, .. },
                SurvivalAnalysisSpec::KaplanMeier { multiplicity: after, mv_status_columns: new_status, .. },
            ) = (old, new)
            else {
                return Ok(());
            };
            let regrouped = !previous.level_numbering.is_empty()
                && (old_status != new_status
                    || new_cohorts.is_some_and(|n| cohort_columns(n.first()) != cohort_columns(previous.level_numbering.first())));
            if regrouped && names_same_numbers(before, after) {
                Err(needs_new_reference("/mv_group_column", "the chosen control group or compared pairs are groups of other columns"))
            } else {
                Ok(())
            }
        }
        (AnalysisKind::NonlinearRegression(old), AnalysisKind::NonlinearRegression(new))
            if source.kind() == TableKind::MultipleVariables && !given.curves =>
        {
            let old_y: Vec<usize> = if old.mv_y_columns.is_empty() { old.mv_y_column.into_iter().collect() } else { old.mv_y_columns.clone() };
            let new_y: Vec<usize> = if new.mv_y_columns.is_empty() { new.mv_y_column.into_iter().collect() } else { new.mv_y_columns.clone() };
            let regrouped = old.mv_group_columns != new.mv_group_columns || (old_y != new_y && (old_y.len() > 1 || new_y.len() > 1));
            let has_ctrl = old.parameter_contrasts.as_ref().is_some_and(|c| matches!(c.family, CurveContrastFamily::VsControl { .. }))
                && old.parameter_contrasts == new.parameter_contrasts;
            let has_per_ds = old.parameter_rules.iter().any(|r| matches!(r.scope, ParameterScope::PerDatasetConstant(_)))
                && old.parameter_rules == new.parameter_rules;
            let has_curve_sel =
                nl_selected_data_sets_are_curves(old) && !previous.selected_data_sets.is_empty() && previous.selected_data_sets == selected;
            if regrouped && (has_ctrl || has_per_ds || has_curve_sel) {
                let ptr = if old.mv_group_columns != new.mv_group_columns { "/mv_group_columns" } else { "/mv_y_columns" };
                Err(needs_new_reference(ptr, "the chosen control curve or per-curve settings belong to other grouping columns"))
            } else {
                Ok(())
            }
        }
        (AnalysisKind::GeneralizedLinearModel(_), AnalysisKind::GeneralizedLinearModel(new)) if !given.reference_levels => {
            let active_preds = formula_predictor_columns(&new.predictor_columns, new.formula.as_ref(), new.nested_comparison.as_ref());
            new.reference_levels.retain(|(col, _)| active_preds.contains(col));
            Ok(())
        }
        (
            AnalysisKind::Survival(SurvivalAnalysisSpec::CoxProportionalHazards { .. }),
            AnalysisKind::Survival(SurvivalAnalysisSpec::CoxProportionalHazards {
                predictor_columns,
                formula,
                nested_comparison,
                reference_levels,
                ..
            }),
        ) if !given.reference_levels => {
            let active_preds = formula_predictor_columns(predictor_columns, formula.as_ref(), nested_comparison.as_ref());
            reference_levels.retain(|(col, _)| active_preds.contains(col));
            Ok(())
        }
        _ => Ok(()),
    }
}

/// Both settings name groups, and by the same numbers.
fn names_same_numbers(a: &MultiplicitySpec, b: &MultiplicitySpec) -> bool {
    let numbers = |m: &MultiplicitySpec| (m.effective_control_column(), m.selected_pairs.clone());
    numbers(a) == numbers(b) && numbers(a) != (None, None)
}

fn needs_new_reference(pointer: &str, message: &str) -> EngineError {
    EngineError::with_code(ErrorCode::BadInput, message)
        .with_details(serde_json::json!({ "pointer": pointer }))
        .with_remediation("Give the control group or compared pairs again in the same command, or remove them first.")
}

fn follow_factorial_change(
    source: &DataSheet,
    selected: &[usize],
    old: &FactorialAnovaSpec,
    new: &mut FactorialAnovaSpec,
    given: GivenReferences,
) -> Result<(), EngineError> {
    let same_levels = old.multiplicity.effective_control_column() == new.multiplicity.effective_control_column()
        && old.multiplicity.selected_pairs == new.multiplicity.selected_pairs
        && old.control_factor == new.control_factor;
    let same_cells = old.preselected_pairs == new.preselected_pairs;
    let grouped = matches!(source.archetype, TableArchetype::Grouped(_));
    let design_changed = if grouped { old.three_way != new.three_way } else { old.multifactor_columns != new.multifactor_columns };
    if !design_changed {
        if !same_levels && old.control_factor == new.control_factor && new.control_factor.is_some() {
            let mut unpinned = new.clone();
            unpinned.control_factor = None;
            let stays = new
                .control_factor
                .is_some_and(|factor| curvebook_stats::anova::reference_factors(&source.archetype, selected, &unpinned).contains(&factor));
            if !stays {
                new.control_factor = None;
            }
        }
        return Ok(());
    }
    // Only numbers that the change did not give are carried over to the other design.
    let (same_levels, same_cells) = (same_levels && !given.levels && !given.factor, same_cells && !given.cells);
    let mut carried = old.clone();
    if !same_levels {
        carried.multiplicity = MultiplicitySpec::default();
    }
    if !same_cells {
        carried.preselected_pairs.clear();
    }
    let (converted, pointer) = if grouped {
        let (rows, columns) = (source.archetype.row_count(), source.archetype.column_count());
        (carried.with_three_way(new.three_way, rows, columns, selected), "/three_way")
    } else {
        (carried.with_factor_columns(new.multifactor_columns.clone()), "/multifactor_columns")
    };
    let Some(converted) = converted else {
        return Err(needs_new_reference(pointer, "the chosen control group or compared pairs have no equivalent after this change"));
    };
    if same_levels {
        new.control_factor = converted.control_factor;
    } else if !given.factor && old.control_factor == new.control_factor {
        new.control_factor = None;
    }
    if same_cells {
        new.preselected_pairs = converted.preselected_pairs;
    }
    Ok(())
}

/// Return `true` when a stored number of `analysis` still lacks its factor or level names.
fn is_unsettled(source: &DataSheet, analysis: &AnalysisSpec) -> bool {
    if !collect_missing_formula_reference_levels(source, analysis).is_empty() {
        return true;
    }
    if needs_binary_polarity_pin(source, analysis) {
        return true;
    }
    if !has_spec_level_references(analysis) {
        return false;
    }
    let lacks_names = matches!(source.archetype, TableArchetype::MultipleVariables(_)) && analysis.level_numbering.is_empty();
    let lacks_factor = matches!(&analysis.kind, AnalysisKind::FactorialAnova(spec)
        if spec.control_factor.is_none() && (spec.multiplicity.effective_control_column().is_some() || spec.multiplicity.selected_pairs.is_some()));
    lacks_names || lacks_factor
}

/// Settle a document that was just loaded. A result from an older version has no cell list, so a
/// bracket on it may need its analysis to run once.
pub(crate) fn settle_loaded_document(doc: &mut ProjectDocument) {
    settle(doc, true);
}

/// Settle what a command added, and refresh the group numbers of brackets that name their cells.
pub(crate) fn settle_after_command(doc: &mut ProjectDocument) {
    settle(doc, false);
}

fn settle(doc: &mut ProjectDocument, from_older_version: bool) {
    for index in 0..doc.result_sheets.len() {
        let settled = doc.result_sheets.get(index).filter(|rs| !rs.is_imported()).and_then(|rs| {
            let source = resolve_source_table(doc, rs.analysis.source_sheet_id.as_ref()?).ok()?;
            // The levels in the table are not those of an outdated frozen result.
            let frozen_stale = matches!(rs.status, ResultStatus::FrozenStale);
            let nameless = rs.analysis.level_numbering.is_empty() && !frozen_stale;
            let quoted = if nameless { quoted_levels(doc, source, rs) } else { BTreeSet::new() };
            let unsettled = is_unsettled(source, &rs.analysis) && !(frozen_stale && rs.analysis.level_numbering.is_empty());
            (unsettled || !quoted.is_empty()).then(|| {
                let mut analysis = rs.analysis.clone();
                settle_with_quotes(source, &mut analysis, &quoted);
                analysis
            })
        });
        if let (Some(analysis), Some(rs)) = (settled, doc.result_sheets.get_mut(index)) {
            rs.analysis = analysis;
        }
    }
    settle_brackets(doc, from_older_version);
}

struct BracketUpdate {
    graph_index: usize,
    bracket_index: usize,
    cells: Option<[ComparedCell; 2]>,
    groups: (usize, usize),
}

fn settle_brackets(doc: &mut ProjectDocument, from_older_version: bool) {
    let mut recomputed: Vec<(SheetId, Option<ResultSheet>)> = Vec::new();
    let mut updates: Vec<BracketUpdate> = Vec::new();
    for (graph_index, graph) in doc.graph_sheets.iter().enumerate() {
        for (bracket_index, bracket) in graph.spec.comparisons.iter().enumerate() {
            let Some(result) = doc.result_sheet(&bracket.result_sheet_id) else {
                continue;
            };
            let is_grouped_two_way =
                matches!(&result.analysis.kind, AnalysisKind::FactorialAnova(f) if !f.three_way && f.multifactor_columns.is_empty());
            if !is_grouped_two_way || result.is_imported() || result.analysis.source_sheet_id.as_ref() != Some(&graph.spec.primary_source_sheet_id) {
                continue;
            }
            let stored_groups = (bracket.group_a, bracket.group_b);
            if bracket.cells.is_some() {
                if let Some(groups) = result.bracket_groups(bracket).filter(|groups| *groups != stored_groups) {
                    updates.push(BracketUpdate { graph_index, bracket_index, cells: bracket.cells, groups });
                }
                continue;
            }
            let cells = if result.comparison_cells.is_empty() {
                if !from_older_version {
                    continue;
                }
                if !recomputed.iter().any(|(id, _)| *id == result.id) {
                    recomputed.push((result.id.clone(), recompute_for_cells(doc, result)));
                }
                recomputed
                    .iter()
                    .find(|(id, _)| *id == result.id)
                    .and_then(|(_, fresh)| fresh.as_ref())
                    .filter(|fresh| names_same_groups(result, fresh, stored_groups))
                    .and_then(|fresh| fresh.bracket_cells(stored_groups.0, stored_groups.1))
            } else {
                result.bracket_cells(stored_groups.0, stored_groups.1)
            };
            if cells.is_some() {
                updates.push(BracketUpdate { graph_index, bracket_index, cells, groups: stored_groups });
            }
        }
    }
    for BracketUpdate { graph_index, bracket_index, cells, groups } in updates {
        if let Some(bracket) = doc.graph_sheets.get_mut(graph_index).and_then(|g| g.spec.comparisons.get_mut(bracket_index)) {
            bracket.cells = cells;
            (bracket.group_a, bracket.group_b) = groups;
        }
    }
}

fn recompute_for_cells(doc: &ProjectDocument, result: &ResultSheet) -> Option<ResultSheet> {
    if result.pairwise_comparisons.is_empty() {
        return None;
    }
    let source = resolve_source_table(doc, result.analysis.source_sheet_id.as_ref()?).ok()?;
    let AnalysisKind::FactorialAnova(spec) = &result.analysis.kind else {
        return None;
    };
    curvebook_stats::anova::run_factorial_anova(source, &result.analysis, spec).ok()
}

/// Both results give the pair `groups` the same two names, so the numbers mean the same cells.
fn names_same_groups(stored: &ResultSheet, fresh: &ResultSheet, groups: (usize, usize)) -> bool {
    let names = |rs: &ResultSheet| {
        rs.pairwise_comparisons.iter().find_map(|r| match (r.group_a, r.group_b) {
            pair if pair == groups => Some((r.label_a.clone(), r.label_b.clone())),
            (b, a) if (a, b) == groups => Some((r.label_b.clone(), r.label_a.clone())),
            _ => None,
        })
    };
    names(stored).is_some_and(|pair| names(fresh) == Some(pair))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use curvebook_doc::{AnalysisKind, AnalysisSpec, CmhSpec, LevelNumbering, SheetId};
    use serde_json::{Value, json};

    use crate::Session;

    fn ok(s: &mut Session, cmd: &str, params: Value) {
        s.execute(cmd, params).unwrap_or_else(|e| panic!("command `{cmd}` failed: {e}"));
    }

    fn pins_of(s: &Session, id: &str) -> Vec<LevelNumbering> {
        s.document().result_sheet(&SheetId::new(id)).unwrap().analysis.level_numbering.clone()
    }

    fn seed_mv(s: &mut Session, titles: &[&str], rows: &[Vec<Value>]) {
        ok(s, "sheet.createData", json!({ "sheet_id": "mv", "kind": "multiple_variables", "cols": titles.len(), "rows": rows.len() }));
        ok(s, "table.setTitles", json!({ "sheet_id": "mv", "titles": titles }));
        let edits: Vec<Value> = rows
            .iter()
            .enumerate()
            .flat_map(|(r, vals)| vals.iter().enumerate().map(move |(c, v)| json!({ "row": r, "col": c, "value": v })))
            .collect();
        ok(s, "table.setCells", json!({ "sheet_id": "mv", "edits": edits }));
    }

    #[test]
    fn f59d_two_group_pins_preserves_recodes_remaps_and_resets_on_param_change() {
        let mut s = Session::new();
        let rows: Vec<Vec<Value>> = [
            ("Ctrl", "East", 10.0),
            ("Drug", "West", 25.0),
            ("Ctrl", "East", 11.0),
            ("Drug", "West", 27.0),
            ("Ctrl", "West", 9.5),
            ("Drug", "East", 26.0),
            ("Drug", "West", 28.0),
            ("Drug", "West", 29.0),
        ]
        .into_iter()
        .map(|(g, a, y)| vec![json!(g), json!(a), json!(y)])
        .collect();
        seed_mv(&mut s, &["Group", "AltGroup", "Y"], &rows);
        ok(
            &mut s,
            "stats.run",
            json!({ "sheet_id": "tg", "source_sheet_id": "mv", "kind": "unpaired_t", "mv_group_column": 0, "mv_response_column": 2 }),
        );

        let pin = |col: usize, a: &str, b: &str| vec![LevelNumbering::single(col, vec![a.to_owned(), b.to_owned()])];
        assert_eq!(pins_of(&s, "tg"), pin(0, "Ctrl", "Drug"));

        // Explicit & FrequencyDescending reorders must NOT overwrite pinned order.
        ok(&mut s, "table.setCategoricalOrder", json!({ "sheet_id": "mv", "col": 0, "levels": ["Drug", "Ctrl"] }));
        assert_eq!(pins_of(&s, "tg"), pin(0, "Ctrl", "Drug"));
        ok(&mut s, "table.setCategoricalOrder", json!({ "sheet_id": "mv", "col": 0, "order": "frequency_descending" }));
        assert_eq!(pins_of(&s, "tg"), pin(0, "Ctrl", "Drug"));

        // Recode renames in place; alphabetical reorder keeps [Vehicle, Drug].
        ok(&mut s, "table.recodeLevels", json!({ "sheet_id": "mv", "col": 0, "mappings": { "Ctrl": "Vehicle" } }));
        assert_eq!(pins_of(&s, "tg"), pin(0, "Vehicle", "Drug"));
        ok(&mut s, "table.setCategoricalOrder", json!({ "sheet_id": "mv", "col": 0, "order": "alphabetical" }));
        assert_eq!(pins_of(&s, "tg"), pin(0, "Vehicle", "Drug"));

        // Insert/delete unreferenced col 0 remaps pin column 0 -> 1 -> 0; excluding `Vehicle` preserves pin.
        ok(&mut s, "table.insertColumn", json!({ "sheet_id": "mv", "at_col": 0, "title": "Lead" }));
        assert_eq!(pins_of(&s, "tg"), pin(1, "Vehicle", "Drug"));
        let veh_cells: Vec<Value> = [0, 2, 4].into_iter().map(|r| json!({ "row": r, "col": 1 })).collect();
        ok(&mut s, "table.excludeCells", json!({ "sheet_id": "mv", "cells": veh_cells, "excluded": true }));
        assert_eq!(pins_of(&s, "tg"), pin(1, "Vehicle", "Drug"));
        ok(&mut s, "table.excludeCells", json!({ "sheet_id": "mv", "cells": veh_cells, "excluded": false }));
        ok(&mut s, "table.deleteColumns", json!({ "sheet_id": "mv", "col": 0 }));
        assert_eq!(pins_of(&s, "tg"), pin(0, "Vehicle", "Drug"));

        // Switching mv_group_column clears stale pin and settles on AltGroup (col 1).
        ok(&mut s, "analysis.updateParams", json!({ "sheet_id": "tg", "mv_group_column": 1 }));
        assert_eq!(pins_of(&s, "tg"), pin(1, "East", "West"));
    }

    #[test]
    fn f59d_cmh_pins_explicit_and_autodetected_preserves_and_resets_on_param_change() {
        let mut s = Session::new();
        let rows: Vec<Vec<Value>> = [
            ("Unexposed", "Healthy", "S1", "ArmB", 5.0),
            ("Unexposed", "Sick", "S1", "ArmB", 10.0),
            ("Exposed", "Healthy", "S1", "ArmA", 4.0),
            ("Exposed", "Sick", "S1", "ArmA", 14.0),
            ("Unexposed", "Healthy", "S2", "ArmB", 6.0),
            ("Unexposed", "Sick", "S2", "ArmB", 8.0),
            ("Exposed", "Healthy", "S2", "ArmA", 3.0),
            ("Exposed", "Sick", "S2", "ArmA", 12.0),
        ]
        .into_iter()
        .map(|(e, o, st, ae, cnt)| vec![json!(e), json!(o), json!(st), json!(ae), json!(cnt)])
        .collect();
        seed_mv(&mut s, &["Exposure", "Outcome", "Stratum", "AltExp", "Count"], &rows);

        ok(
            &mut s,
            "stats.run",
            json!({ "sheet_id": "cmh", "source_sheet_id": "mv", "kind": "cmh", "exposure_column": 0, "outcome_column": 1, "stratum_column": 2, "count_column": 4 }),
        );
        let expected = vec![
            LevelNumbering::single(0, vec!["Unexposed".into(), "Exposed".into()]),
            LevelNumbering::single(1, vec!["Healthy".into(), "Sick".into()]),
        ];
        assert_eq!(pins_of(&s, "cmh"), expected);

        // Auto-detected CMH (all column Option fields None) settles to the same pins.
        let mut auto_spec = AnalysisSpec::new("cmh-auto", "mv", AnalysisKind::CochranMantelHaenszel(CmhSpec::default())).unwrap();
        super::settle_analysis(s.document().data_sheet(&SheetId::new("mv")).unwrap(), &mut auto_spec);
        assert_eq!(auto_spec.level_numbering, expected);

        ok(&mut s, "table.setCategoricalOrder", json!({ "sheet_id": "mv", "col": 0, "order": "alphabetical" }));
        ok(&mut s, "table.setCategoricalOrder", json!({ "sheet_id": "mv", "col": 1, "levels": ["Sick", "Healthy"] }));
        assert_eq!(pins_of(&s, "cmh"), expected);
        ok(&mut s, "table.recodeLevels", json!({ "sheet_id": "mv", "col": 0, "mappings": { "Unexposed": "Control" } }));
        assert_eq!(
            pins_of(&s, "cmh"),
            vec![
                LevelNumbering::single(0, vec!["Control".into(), "Exposed".into()]),
                LevelNumbering::single(1, vec!["Healthy".into(), "Sick".into()])
            ]
        );
        ok(&mut s, "analysis.updateParams", json!({ "sheet_id": "cmh", "exposure_column": 3 }));
        assert_eq!(
            pins_of(&s, "cmh"),
            vec![LevelNumbering::single(3, vec!["ArmB".into(), "ArmA".into()]), LevelNumbering::single(1, vec!["Healthy".into(), "Sick".into()])]
        );
    }

    #[test]
    fn f59d_logistic_glm_pins_text_response_skips_numeric_and_resets_on_family_or_col_change() {
        let mut s = Session::new();
        let rows: Vec<Vec<Value>> = [
            ("No", "Fail", 0.0, 1.0),
            ("Yes", "Pass", 1.0, 8.0),
            ("No", "Fail", 0.0, 2.0),
            ("Yes", "Pass", 1.0, 9.0),
            ("No", "Fail", 0.0, 3.0),
            ("Yes", "Pass", 1.0, 10.0),
            ("Yes", "Pass", 1.0, 11.0),
            ("Yes", "Pass", 1.0, 12.0),
        ]
        .into_iter()
        .map(|(o, ao, nb, x)| vec![json!(o), json!(ao), json!(nb), json!(x)])
        .collect();
        seed_mv(&mut s, &["Outcome", "AltOutcome", "NumBin", "X"], &rows);

        ok(
            &mut s,
            "stats.run",
            json!({ "sheet_id": "log-txt", "source_sheet_id": "mv", "kind": "logistic_glm", "response_column": 0, "predictor_columns": [3] }),
        );
        ok(
            &mut s,
            "stats.run",
            json!({ "sheet_id": "log-num", "source_sheet_id": "mv", "kind": "logistic_glm", "response_column": 2, "predictor_columns": [3] }),
        );

        assert_eq!(pins_of(&s, "log-txt"), vec![LevelNumbering::single(0, vec!["No".into(), "Yes".into()])]);
        assert!(pins_of(&s, "log-num").is_empty(), "continuous numeric 0/1 logistic response must not pin level_numbering");

        ok(&mut s, "table.setCategoricalOrder", json!({ "sheet_id": "mv", "col": 0, "order": "frequency_descending" }));
        assert_eq!(pins_of(&s, "log-txt"), vec![LevelNumbering::single(0, vec!["No".into(), "Yes".into()])]);
        ok(&mut s, "table.recodeLevels", json!({ "sheet_id": "mv", "col": 0, "mappings": { "No": "Absent" } }));
        assert_eq!(pins_of(&s, "log-txt"), vec![LevelNumbering::single(0, vec!["Absent".into(), "Yes".into()])]);
        ok(&mut s, "analysis.updateParams", json!({ "sheet_id": "log-txt", "response_column": 1 }));
        assert_eq!(pins_of(&s, "log-txt"), vec![LevelNumbering::single(1, vec!["Fail".into(), "Pass".into()])]);
        ok(&mut s, "analysis.updateParams", json!({ "sheet_id": "log-txt", "family": "linear", "response_column": 2 }));
        assert!(pins_of(&s, "log-txt").is_empty());
    }
}
