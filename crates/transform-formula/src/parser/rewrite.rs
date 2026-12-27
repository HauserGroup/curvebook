use super::ast::VarRef;
use super::parse::parse_formula_internal;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ColRefKind {
    Bracketed,
    Ident,
    ColumnByName,
    ColumnByIndex(usize),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct ColRefSpan {
    pub(super) start: usize,
    pub(super) end: usize,
    pub(super) name: String,
    pub(super) kind: ColRefKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum LevelCompareKind {
    Eq,
    Ne,
    CountIf,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct LevelCompareSpan {
    pub(super) var: VarRef,
    pub(super) lit_start: usize,
    pub(super) lit_end: usize,
    pub(super) expr_start: usize,
    pub(super) expr_end: usize,
    pub(super) kind: LevelCompareKind,
    pub(super) value: String,
}

#[derive(Default)]
pub(super) struct CollectedSpans {
    pub(super) refs: Vec<ColRefSpan>,
    pub(super) levels: Vec<LevelCompareSpan>,
}

fn escape_formula_string_literal(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            other => out.push(other),
        }
    }
    out
}

fn splice_formula_edits(formula: &str, mut edits: Vec<(usize, usize, String)>) -> Option<String> {
    if edits.is_empty() {
        return None;
    }
    edits.sort_by_key(|(start, _, _)| *start);
    let mut out = String::with_capacity(formula.len() + edits.len() * 8);
    let mut cursor = 0usize;
    for (start, end, replacement) in edits {
        if start < cursor || end > formula.len() || start > end {
            return None;
        }
        out.push_str(formula.get(cursor..start)?);
        out.push_str(&replacement);
        cursor = end;
    }
    out.push_str(formula.get(cursor..)?);
    Some(out)
}

fn format_col_ref_replacement(kind: ColRefKind, target_name: &str) -> String {
    match kind {
        ColRefKind::Bracketed | ColRefKind::Ident => {
            if target_name.contains(']') {
                format!("col(\"{}\")", escape_formula_string_literal(target_name))
            } else {
                format!("[{target_name}]")
            }
        }
        ColRefKind::ColumnByName => format!("\"{}\"", escape_formula_string_literal(target_name)),
        ColRefKind::ColumnByIndex(_) => target_name.to_string(),
    }
}

/// Rewrite positional column references (`col(idx)` and positional letter aliases such as `C`,
/// `[C]`, or `col("C")`) when a new variable titled `inserted_title` is inserted at `insert_idx`
/// into a `MultipleVariablesTable` whose pre-insertion titles are `old_titles`.
///
/// Uses the evaluator's exact lookup rules to preserve each reference's resolved input column.
/// Returns `Ok(Some(rewritten))` if the formula changed, `Ok(None)` if it already preserves all
/// bindings, or `Err(reason)` if the inserted column title would silently shadow/rebind a
/// non-positional reference.
pub fn rewrite_formula_on_mv_insert_column(
    formula: &str,
    old_titles: &[String],
    insert_idx: usize,
    inserted_title: &str,
) -> Result<Option<String>, String> {
    let old_refs: Vec<&str> = old_titles.iter().map(String::as_str).collect();
    let mut new_refs: Vec<&str> = Vec::with_capacity(old_refs.len().saturating_add(1));
    let clamped_idx = insert_idx.min(old_refs.len());
    new_refs.extend_from_slice(old_refs.get(..clamped_idx).unwrap_or(&[]));
    new_refs.push(inserted_title);
    new_refs.extend_from_slice(old_refs.get(clamped_idx..).unwrap_or(&[]));

    let Ok((_, collected)) = parse_formula_internal(formula, true) else {
        return Ok(None);
    };
    let mut edits: Vec<(usize, usize, String)> = Vec::new();
    for span in collected.refs {
        match span.kind {
            ColRefKind::ColumnByIndex(orig_col) => {
                if orig_col >= clamped_idx {
                    let new_col = orig_col.saturating_add(1);
                    edits.push((span.start, span.end, new_col.to_string()));
                }
            }
            ColRefKind::Ident | ColRefKind::Bracketed | ColRefKind::ColumnByName => {
                let is_ident = matches!(span.kind, ColRefKind::Ident);
                let orig_col = if is_ident {
                    crate::eval::resolve_ident_mv_titles(&old_refs, &span.name)
                } else {
                    crate::eval::resolve_mv_titles(&old_refs, &span.name)
                };
                let Some(orig_col) = orig_col else {
                    continue;
                };
                let expected_new_col = if orig_col >= clamped_idx { orig_col.saturating_add(1) } else { orig_col };
                let after_col = if is_ident {
                    crate::eval::resolve_ident_mv_titles(&new_refs, &span.name)
                } else {
                    crate::eval::resolve_mv_titles(&new_refs, &span.name)
                };
                if after_col == Some(expected_new_col) {
                    continue;
                }
                let needle = span.name.trim();
                let matched_old_title = old_refs.iter().any(|t| t.trim().eq_ignore_ascii_case(needle));
                let was_positional_alias = !matched_old_title && curvebook_doc::default_column_label(orig_col).eq_ignore_ascii_case(needle);
                if was_positional_alias && orig_col >= clamped_idx {
                    let new_alias = curvebook_doc::default_column_label(expected_new_col);
                    let alias_resolves = if is_ident {
                        crate::eval::resolve_ident_mv_titles(&new_refs, &new_alias)
                    } else {
                        crate::eval::resolve_mv_titles(&new_refs, &new_alias)
                    };
                    if alias_resolves == Some(expected_new_col) {
                        let replacement = match span.kind {
                            ColRefKind::Ident => new_alias,
                            ColRefKind::Bracketed => format!("[{new_alias}]"),
                            ColRefKind::ColumnByName => format!("\"{}\"", escape_formula_string_literal(&new_alias)),
                            ColRefKind::ColumnByIndex(_) => unreachable_or_fallback(expected_new_col),
                        };
                        edits.push((span.start, span.end, replacement));
                        continue;
                    }
                    let orig_title = old_refs.get(orig_col).map_or("", |t| t.trim());
                    if !orig_title.is_empty() && crate::eval::resolve_mv_titles(&new_refs, orig_title) == Some(expected_new_col) {
                        edits.push((span.start, span.end, format_col_ref_replacement(span.kind, orig_title)));
                        continue;
                    }
                    if !matches!(span.kind, ColRefKind::ColumnByName) {
                        edits.push((span.start, span.end, format!("col({expected_new_col})")));
                        continue;
                    }
                }
                let rebound_desc = match after_col {
                    Some(other_col) => format!("column {other_col}"),
                    None => String::from("no column"),
                };
                return Err(format!(
                    "inserting variable `{}` at column {clamped_idx} would silently rebind formula reference `{needle}` from column {orig_col} to {rebound_desc}",
                    inserted_title.trim(),
                ));
            }
        }
    }
    Ok(splice_formula_edits(formula, edits))
}

fn unreachable_or_fallback(col: usize) -> String {
    col.to_string()
}

/// Rewrite column references in `formula` according to simultaneous `(old_title, new_title)` renames.
///
/// Matches column names using exact trimmed lookup first and falls back to a unique ASCII
/// case-insensitive match when no exact match exists (consistent with formula column resolution),
/// preserving string literals, partial substrings, function names, window keywords, and
/// `Info(...)` metadata lookups untouched.
///
/// Returns `Some(rewritten)` if at least one column reference was updated, or `None` if no
/// references matched or `formula` could not be parsed.
#[must_use]
pub fn rewrite_formula_column_refs(formula: &str, renames: &[(&str, &str)]) -> Option<String> {
    let pairs: Vec<(&str, &str)> =
        renames.iter().map(|(old, new)| (old.trim(), new.trim())).filter(|(old, new)| !old.is_empty() && !new.is_empty()).collect();
    if !pairs.iter().any(|(old, new)| old != new) {
        return None;
    }
    let (_, collected) = parse_formula_internal(formula, true).ok()?;
    let mut edits: Vec<(usize, usize, String)> = Vec::new();
    for span in collected.refs {
        if matches!(span.kind, ColRefKind::ColumnByIndex(_)) {
            continue;
        }
        let needle = span.name.trim();
        let matched = pairs.iter().find(|&&(old, _)| old == needle).or_else(|| {
            let mut ci = pairs.iter().filter(|&&(old, _)| old.eq_ignore_ascii_case(needle));
            let first = ci.next()?;
            if ci.next().is_some() { None } else { Some(first) }
        });
        let Some(&(old_title, new_title)) = matched else {
            continue;
        };
        if old_title == new_title {
            continue;
        }
        let replacement = format_col_ref_replacement(span.kind, new_title);
        edits.push((span.start, span.end, replacement));
    }
    splice_formula_edits(formula, edits)
}

fn eq_level_text(a: &str, b: &str) -> bool {
    if a.is_ascii() && b.is_ascii() { a.eq_ignore_ascii_case(b) } else { a.to_lowercase() == b.to_lowercase() }
}

/// Rewrite string literals compared against a recoded categorical column (`col_idx`) in
/// equality/inequality (`=`, `==`, `!=`, `<>`) or `countif(col, "level")` expressions according
/// to simultaneous exact `(from, to)` level mappings and the distinct `observed_levels_before`
/// present in that column before recoding.
///
/// Resolves variable references with the evaluator's exact lookup rules (covering case-insensitive
/// names, positional aliases, and `col(...)`). Only rewrites predicates whose matched observed
/// levels actually changed; when a partial recode splits case variants (e.g. `Placebo` recoded
/// while `placebo` remains untouched), preserves the predicate for both changed and untouched
/// labels.
///
/// Returns `Some(rewritten)` if at least one expression was updated, or `None` if nothing changed
/// or `formula` could not be parsed.
#[must_use]
pub fn rewrite_formula_recoded_level_literals(
    formula: &str,
    col_titles: &[String],
    col_idx: usize,
    observed_levels_before: &[String],
    mappings: &[(String, String)],
) -> Option<String> {
    let pairs: Vec<(&str, &str)> =
        mappings.iter().map(|(from, to)| (from.trim(), to.trim())).filter(|(from, to)| !from.is_empty() && from != to).collect();
    if pairs.is_empty() {
        return None;
    }
    let title_refs: Vec<&str> = col_titles.iter().map(String::as_str).collect();
    let (_, collected) = parse_formula_internal(formula, true).ok()?;
    let mut edits: Vec<(usize, usize, String)> = Vec::new();
    let mut countif_expansions: Vec<(usize, usize, usize, usize, Vec<String>)> = Vec::new();
    for span in collected.levels {
        let var_matches = match &span.var {
            VarRef::Ident(name) => crate::eval::resolve_ident_mv_titles(&title_refs, name) == Some(col_idx),
            VarRef::Bracketed(name) | VarRef::ColumnByName(name) => crate::eval::resolve_mv_titles(&title_refs, name) == Some(col_idx),
            VarRef::ColumnByIndex(idx) => *idx == col_idx,
            VarRef::InfoConstant(_) | VarRef::RowOneBased | VarRef::IndexZeroBased => false,
        };
        if !var_matches {
            continue;
        }
        let mut any_changed = false;
        let mut targets: Vec<String> = Vec::new();
        for observed in observed_levels_before {
            if !eq_level_text(observed, &span.value) {
                continue;
            }
            let mapped = match pairs.iter().find(|&&(from, _)| observed.as_str() == from) {
                Some(&(_, to_label)) => {
                    any_changed = true;
                    to_label.to_string()
                }
                None => observed.clone(),
            };
            if !targets.iter().any(|existing| eq_level_text(existing, &mapped)) {
                targets.push(mapped);
            }
        }
        if !any_changed || targets.is_empty() {
            continue;
        }
        if targets.len() == 1 {
            if let Some(to_label) = targets.first() {
                edits.push((span.lit_start, span.lit_end, format!("\"{}\"", escape_formula_string_literal(to_label))));
            }
        } else if span.lit_start >= span.expr_start && span.lit_end <= span.expr_end {
            if matches!(span.kind, LevelCompareKind::CountIf) {
                countif_expansions.push((span.expr_start, span.expr_end, span.lit_start, span.lit_end, targets));
            } else if let Some(expr_src) = formula.get(span.expr_start..span.expr_end) {
                let rel_start = span.lit_start - span.expr_start;
                let rel_end = span.lit_end - span.expr_start;
                if let (Some(prefix), Some(suffix)) = (expr_src.get(..rel_start), expr_src.get(rel_end..)) {
                    let parts: Vec<String> =
                        targets.iter().map(|target| format!("{prefix}\"{}\"{suffix}", escape_formula_string_literal(target))).collect();
                    let joiner = match span.kind {
                        LevelCompareKind::Eq => " || ",
                        LevelCompareKind::Ne => " && ",
                        LevelCompareKind::CountIf => " + ",
                    };
                    edits.push((span.expr_start, span.expr_end, format!("({})", parts.join(joiner))));
                }
            }
        }
    }
    countif_expansions.sort_by_key(|&(start, end, _, _, _)| end.saturating_sub(start));
    for (expr_start, expr_end, lit_start, lit_end, targets) in countif_expansions {
        let Some(expr_src) = formula.get(expr_start..expr_end) else {
            continue;
        };
        let mut inner_edits: Vec<(usize, usize, String)> = Vec::new();
        let mut remaining_edits: Vec<(usize, usize, String)> = Vec::with_capacity(edits.len());
        for (s, e, rep) in edits {
            if s >= expr_start && e <= expr_end {
                inner_edits.push((s - expr_start, e - expr_start, rep));
            } else {
                remaining_edits.push((s, e, rep));
            }
        }
        edits = remaining_edits;
        let rel_lit_start = lit_start - expr_start;
        let rel_lit_end = lit_end - expr_start;
        let has_postfix = expr_src.get(rel_lit_end..).is_some_and(|tail| tail.trim() != ")");
        let mut parts: Vec<String> = Vec::with_capacity(targets.len());
        let mut ok = true;
        for target in &targets {
            let mut branch_edits = inner_edits.clone();
            branch_edits.push((rel_lit_start, rel_lit_end, format!("\"{}\"", escape_formula_string_literal(target))));
            if let Some(spliced) = splice_formula_edits(expr_src, branch_edits) {
                parts.push(if has_postfix { format!("({spliced})") } else { spliced });
            } else {
                ok = false;
                break;
            }
        }
        if ok {
            edits.push((expr_start, expr_end, format!("({})", parts.join(" + "))));
        }
    }
    splice_formula_edits(formula, edits)
}
