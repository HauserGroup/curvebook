//! Data-table row, column/group, subcolumn titles, display decimals, and MV rename propagation.

use std::collections::BTreeSet;

use curvebook_doc::{
    AnalysisKind, DataSetColumn, DataSheet, ExtractColumnRef, MultipleVariablesTable, NestedGroupColumn, NestedTable, ProjectDocument, SheetId,
    TableArchetype, TransformAnalysisSpec, VariableSource, default_column_label, validate_rows, validate_title,
};
use curvebook_transform::formula::{DependencyTarget, extract_dependencies, parse_formula};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;

use super::cells::{mutate_data_sheet_and_recalc, mutate_doc_data_sheet_and_recalc};
use crate::cmd::Ctx;
use crate::cmd::helpers::{bad_input, require_unfrozen_data_sheet_mut};
use crate::{CommandOutcome, EngineError, ErrorCode};

fn set_row_title(arch: &mut TableArchetype, row: usize, title: Option<String>) -> Result<(), EngineError> {
    let row_count = arch.row_count();
    let val = title.unwrap_or_default();
    match arch {
        TableArchetype::Xy(t) => set_row_title_vec(&mut t.row_titles, row_count, row, val),
        TableArchetype::Column(t) => set_row_title_vec(&mut t.row_titles, row_count, row, val),
        TableArchetype::Grouped(t) => set_row_title_vec(&mut t.row_titles, row_count, row, val),
        TableArchetype::Contingency(t) => set_row_title_vec(&mut t.row_titles, row_count, row, val),
        TableArchetype::Survival(t) => set_row_title_vec(&mut t.row_titles, row_count, row, val),
        TableArchetype::PartsOfWhole(t) => set_row_title_vec(&mut t.slice_labels, row_count, row, val),
        TableArchetype::MultipleVariables(t) => set_row_title_vec(&mut t.row_titles, row_count, row, val),
        TableArchetype::Nested(t) => set_row_title_vec(&mut t.row_titles, row_count, row, val),
    }
}

fn set_row_title_vec(titles: &mut Vec<String>, row_count: usize, row: usize, val: String) -> Result<(), EngineError> {
    if row >= row_count {
        return Err(EngineError::with_code(ErrorCode::BadInput, format!("row {row} out of range (row count {row_count})"))
            .with_remediation(format!("Choose a row index in 0..{row_count}.")));
    }
    let needed = row.checked_add(1).ok_or_else(|| EngineError::with_code(ErrorCode::BadInput, "row index overflow"))?;
    validate_rows(needed)?;
    validate_title(&val)?;
    if titles.len() < needed {
        titles.resize(needed, String::new());
    }
    if let Some(slot) = titles.get_mut(row) {
        *slot = val;
    }
    Ok(())
}

fn validate_row_title_batch(arch: &TableArchetype, start_row: usize, titles: &[Option<String>]) -> Result<(), EngineError> {
    let row_count = arch.row_count();
    if !titles.is_empty() {
        let end_exclusive =
            start_row.checked_add(titles.len()).ok_or_else(|| EngineError::with_code(ErrorCode::BadInput, "row title range overflow"))?;
        if end_exclusive > row_count {
            return Err(EngineError::with_code(
                ErrorCode::BadInput,
                format!("row title range {start_row}..{end_exclusive} exceeds row count {row_count}"),
            ));
        }
    }
    for s in titles.iter().flatten() {
        validate_title(s)?;
    }
    Ok(())
}

fn set_group_title(arch: &mut TableArchetype, col: usize, title: &str) -> Result<(), EngineError> {
    validate_title(title)?;
    match arch {
        TableArchetype::Xy(t) => set_ds_title(&mut t.data_sets, col, title),
        TableArchetype::Column(t) => set_ds_title(&mut t.data_sets, col, title),
        TableArchetype::Grouped(t) => set_ds_title(&mut t.data_sets, col, title),
        TableArchetype::Contingency(t) => set_ds_title(&mut t.data_sets, col, title),
        TableArchetype::PartsOfWhole(t) => set_ds_title(&mut t.data_sets, col, title),
        TableArchetype::Survival(t) => set_ds_title(&mut t.cohorts, col, title),
        TableArchetype::MultipleVariables(t) => {
            let var = t.variables.get_mut(col).ok_or_else(|| EngineError::with_code(ErrorCode::BadInput, format!("variable {col} out of range")))?;
            var.title = title.to_owned();
            Ok(())
        }
        TableArchetype::Nested(t) => {
            let grp = t.groups.get_mut(col).ok_or_else(|| EngineError::with_code(ErrorCode::BadInput, format!("group {col} out of range")))?;
            grp.title = title.to_owned();
            Ok(())
        }
    }
}

fn set_ds_title(sets: &mut [DataSetColumn], col: usize, title: &str) -> Result<(), EngineError> {
    validate_title(title)?;
    let ds = sets.get_mut(col).ok_or_else(|| EngineError::with_code(ErrorCode::BadInput, format!("column {col} out of range")))?;
    ds.title = title.to_owned();
    Ok(())
}

fn set_nested_subcol_title(nested: &mut NestedTable, col_opt: Option<usize>, subcol: usize, title: &str) -> Result<(), EngineError> {
    validate_title(title)?;
    if let Some(col) = col_opt {
        let grp = nested.groups.get_mut(col).ok_or_else(|| EngineError::with_code(ErrorCode::BadInput, format!("group {col} out of range")))?;
        assign_nested_group_subcol_title(grp, subcol, title)?;
    } else {
        for grp in &mut nested.groups {
            assign_nested_group_subcol_title(grp, subcol, title)?;
        }
    }
    Ok(())
}

fn assign_nested_group_subcol_title(grp: &mut NestedGroupColumn, subcol: usize, title: &str) -> Result<(), EngineError> {
    let width = grp.cells.first().map_or(grp.subcolumn_titles.len(), Vec::len);
    assign_subcol_title(&mut grp.subcolumn_titles, width, subcol, title)
}

fn assign_subcol_title(titles: &mut Vec<String>, width: usize, subcol: usize, title: &str) -> Result<(), EngineError> {
    validate_title(title)?;
    if subcol >= width {
        return Err(EngineError::with_code(ErrorCode::BadInput, format!("subcolumn {subcol} out of range (width {width})")));
    }
    if titles.len() < width {
        titles.resize(width, String::new());
    }
    if let Some(slot) = titles.get_mut(subcol) {
        *slot = title.to_owned();
    }
    Ok(())
}

fn set_x_or_factor_title(
    arch: &mut TableArchetype,
    x_title: Option<&str>,
    row_factor: Option<&str>,
    col_factor: Option<&str>,
) -> Result<(), EngineError> {
    if let Some(xt) = x_title {
        validate_title(xt)?;
    }
    if let Some(rf) = row_factor {
        validate_title(rf)?;
    }
    if let Some(cf) = col_factor {
        validate_title(cf)?;
    }
    if let Some(xt) = x_title {
        match arch {
            TableArchetype::Xy(t) => t.x_title = xt.to_owned(),
            TableArchetype::Survival(t) => t.time_title = xt.to_owned(),
            _ => return Err(EngineError::with_code(ErrorCode::BadInput, "x_title/time_title applies only to XY or Survival tables")),
        }
    }
    if row_factor.is_some() || col_factor.is_some() {
        match arch {
            TableArchetype::Grouped(t) => {
                if let Some(rf) = row_factor {
                    t.row_factor_title = rf.to_owned();
                }
                if let Some(cf) = col_factor {
                    t.column_factor_title = cf.to_owned();
                }
            }
            TableArchetype::Contingency(t) => {
                if let Some(rf) = row_factor {
                    t.row_factor_title = rf.to_owned();
                }
                if let Some(cf) = col_factor {
                    t.column_factor_title = cf.to_owned();
                }
            }
            _ => return Err(EngineError::with_code(ErrorCode::BadInput, "factor titles apply only to Grouped or Contingency tables")),
        }
    }
    Ok(())
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SetRowTitlesParams {
    /// Target data sheet identifier.
    #[schemars(length(min = 1))]
    pub sheet_id: String,
    /// Batch of row titles (null clears a title).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub titles: Option<Vec<Option<String>>>,
    /// Starting row for `titles` batch (default 0).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start_row: Option<usize>,
    /// Single row index when `titles` is omitted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub row: Option<usize>,
    /// Single row title (omit or null to clear).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
}

fn row_title_at(arch: &TableArchetype, row: usize) -> String {
    let slice: &[String] = match arch {
        TableArchetype::Xy(t) => &t.row_titles,
        TableArchetype::Column(t) => &t.row_titles,
        TableArchetype::Grouped(t) => &t.row_titles,
        TableArchetype::Contingency(t) => &t.row_titles,
        TableArchetype::Survival(t) => &t.row_titles,
        TableArchetype::PartsOfWhole(t) => &t.slice_labels,
        TableArchetype::MultipleVariables(t) => &t.row_titles,
        TableArchetype::Nested(t) => &t.row_titles,
    };
    slice.get(row).cloned().unwrap_or_default()
}

fn transform_preserves_row_titles(rs: &curvebook_doc::ResultSheet) -> bool {
    if rs.is_imported() || rs.frozen {
        return false;
    }
    match &rs.analysis.kind {
        AnalysisKind::Transform(tx) => match tx {
            TransformAnalysisSpec::Math { pharmacology_preset, .. } => pharmacology_preset.is_none(),
            TransformAnalysisSpec::Normalize { .. }
            | TransformAnalysisSpec::RemoveBaseline { .. }
            | TransformAnalysisSpec::PruneRows { .. }
            | TransformAnalysisSpec::RandomSample { .. } => true,
            TransformAnalysisSpec::SelectAndTransform { roles, row_title_column, subject_column, contingency_count_column, .. } => {
                roles.as_ref().is_none_or(curvebook_doc::ExtractRoleBindings::is_empty)
                    && row_title_column.is_none()
                    && subject_column.is_none()
                    && contingency_count_column.is_none()
            }
            TransformAnalysisSpec::Transpose { .. } | TransformAnalysisSpec::Simulate { .. } => false,
        },
        AnalysisKind::FractionOfTotal(_) | AnalysisKind::RowStatistics(_) | AnalysisKind::OutlierDetection(_) => true,
        _ => false,
    }
}

pub(super) fn propagate_volcano_pinned_label_renames(doc: &mut ProjectDocument, sheet_id: &SheetId, renames: &[(String, String)]) {
    let active_renames: Vec<(&str, &str)> = renames
        .iter()
        .filter_map(|(old, new)| {
            let o = old.trim();
            let n = new.trim();
            (!o.is_empty() && !n.is_empty() && o != n).then_some((o, n))
        })
        .collect();
    if active_renames.is_empty() {
        return;
    }
    let mut row_title_chain: Vec<SheetId> = vec![sheet_id.clone()];
    let mut matching_results: BTreeSet<SheetId> = BTreeSet::new();
    let mut cursor = 0;
    while let Some(curr) = row_title_chain.get(cursor).cloned() {
        cursor += 1;
        for rs in &doc.result_sheets {
            if !rs.is_imported() && rs.analysis.source_sheet_id.as_ref() == Some(&curr) {
                matching_results.insert(rs.id.clone());
                if transform_preserves_row_titles(rs) && !row_title_chain.contains(&rs.id) {
                    row_title_chain.push(rs.id.clone());
                }
            }
        }
    }
    for gs in &mut doc.graph_sheets {
        if gs.spec.volcano.pinned_labels.is_empty() {
            continue;
        }
        let targets_sheet = gs.spec.primary_source_sheet_id == *sheet_id
            || matching_results.contains(&gs.spec.primary_source_sheet_id)
            || gs.spec.series.iter().any(|s| s.source_sheet_id == *sheet_id || matching_results.contains(&s.source_sheet_id));
        if !targets_sheet {
            continue;
        }
        for pinned in &mut gs.spec.volcano.pinned_labels {
            let trimmed = pinned.trim();
            if let Some((_, new_name)) = active_renames
                .iter()
                .find(|(old_name, _)| *old_name == trimmed)
                .or_else(|| active_renames.iter().find(|(old_name, _)| old_name.eq_ignore_ascii_case(trimmed)))
                && new_name.len() <= curvebook_doc::MAX_VOLCANO_PINNED_LABEL_BYTES
            {
                *pinned = (*new_name).to_owned();
            }
        }
    }
}

pub(crate) fn exec_set_row_titles(ctx: &mut Ctx<'_>, p: SetRowTitlesParams) -> Result<CommandOutcome, EngineError> {
    if p.titles.is_some() {
        if p.row.is_some() {
            return Err(crate::cmd::helpers::bad_input_ptr("/row", "`row` cannot be combined with batch `titles`"));
        }
        if p.title.is_some() {
            return Err(crate::cmd::helpers::bad_input_ptr("/title", "`title` cannot be combined with batch `titles`"));
        }
    } else if p.row.is_some() && p.start_row.is_some() {
        return Err(crate::cmd::helpers::bad_input_ptr("/start_row", "`start_row` applies only with batch `titles`, not single `row`"));
    }
    if let Some(ref title) = p.title {
        validate_title(title)?;
    }
    let raw_id = p.sheet_id.clone();
    let (id, updated, recalc) = mutate_doc_data_sheet_and_recalc(ctx, &raw_id, false, |doc, id| {
        let mut renames: Vec<(String, String)> = Vec::new();
        let updated = {
            let ds = require_unfrozen_data_sheet_mut(doc, id)?;
            let mut updated = 0usize;
            if let Some(titles) = p.titles {
                let start_row = p.start_row.unwrap_or(0);
                validate_row_title_batch(&ds.archetype, start_row, &titles)?;
                for (offset, title) in titles.into_iter().enumerate() {
                    let row = start_row.saturating_add(offset);
                    let old_t = row_title_at(&ds.archetype, row);
                    let new_t = title.clone().unwrap_or_default();
                    set_row_title(&mut ds.archetype, row, title)?;
                    renames.push((old_t, new_t));
                    updated = updated.saturating_add(1);
                }
            } else {
                let row = p.row.ok_or_else(|| {
                    bad_input("table.setRowTitles requires `titles` or `row`").with_remediation("Supply a `titles` array or a single `row` index.")
                })?;
                let old_t = row_title_at(&ds.archetype, row);
                let new_t = p.title.clone().unwrap_or_default();
                set_row_title(&mut ds.archetype, row, p.title)?;
                renames.push((old_t, new_t));
                updated = 1;
            }
            updated
        };
        propagate_volcano_pinned_label_renames(doc, id, &renames);
        Ok(updated)
    })?;
    Ok(recalc.outcome(
        "table.setRowTitles",
        "updated row titles",
        json!({
            "sheet_id": id.as_str(),
            "updated_count": updated,
        }),
    ))
}

// ---------------------------------------------------------------------------
// 5 & 6. table.setGroupTitles / table.setTitles
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SetTitlesParams {
    /// Target data sheet identifier.
    #[schemars(length(min = 1))]
    pub sheet_id: String,
    /// X or Survival time axis title.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub x_title: Option<String>,
    /// Row factor title (Grouped/Contingency).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub row_factor_title: Option<String>,
    /// Column factor title (Grouped/Contingency).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub column_factor_title: Option<String>,
    /// Batch of dataset/column/group titles.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub titles: Option<Vec<String>>,
    /// Starting column index for `titles` batch (default 0).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start_col: Option<usize>,
    /// Single dataset/column title.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// Column index for single `title` update.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub col: Option<usize>,
    /// Batch of row titles starting at row 0.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub row_titles: Option<Vec<Option<String>>>,
}

pub(crate) fn exec_set_group_titles(ctx: &mut Ctx<'_>, p: SetTitlesParams) -> Result<CommandOutcome, EngineError> {
    exec_set_titles_with_id("table.setGroupTitles", ctx, p)
}

pub(crate) fn exec_set_titles(ctx: &mut Ctx<'_>, p: SetTitlesParams) -> Result<CommandOutcome, EngineError> {
    exec_set_titles_with_id("table.setTitles", ctx, p)
}

fn resolve_mv_title_index(titles: &[String], name: &str) -> Option<usize> {
    let needle = name.trim();
    if let Some(pos) = titles.iter().position(|t| t.trim() == needle) {
        return Some(pos);
    }
    let needle_lower = needle.to_lowercase();
    if let Some(pos) = titles.iter().position(|t| t.trim().to_lowercase() == needle_lower) {
        return Some(pos);
    }
    (0..titles.len()).find(|&i| default_column_label(i).eq_ignore_ascii_case(needle))
}

pub(crate) fn resolve_mv_role_title_index(titles: &[String], name: &str) -> Option<usize> {
    let needle = name.trim();
    if needle.is_empty() {
        return None;
    }
    let exact: Vec<usize> = titles.iter().enumerate().filter(|(_, t)| t.trim() == needle).map(|(i, _)| i).collect();
    if let [only] = exact.as_slice() {
        return Some(*only);
    }
    if exact.len() > 1 {
        return None;
    }
    let needle_lower = needle.to_lowercase();
    let ci: Vec<usize> = titles.iter().enumerate().filter(|(_, t)| t.trim().to_lowercase() == needle_lower).map(|(i, _)| i).collect();
    match ci.as_slice() {
        [only] => Some(*only),
        _ => None,
    }
}

fn is_mv_column_preserving_transform(rs: &curvebook_doc::ResultSheet) -> bool {
    if rs.is_imported() || rs.frozen {
        return false;
    }
    match &rs.analysis.kind {
        AnalysisKind::Transform(tx) => match tx {
            TransformAnalysisSpec::Math { pharmacology_preset, .. } => pharmacology_preset.is_none(),
            TransformAnalysisSpec::Normalize { .. }
            | TransformAnalysisSpec::RemoveBaseline { .. }
            | TransformAnalysisSpec::PruneRows { .. }
            | TransformAnalysisSpec::RandomSample { .. } => true,
            TransformAnalysisSpec::SelectAndTransform { roles, target_archetype, .. } => {
                *target_archetype == curvebook_doc::TableKind::MultipleVariables
                    && roles.as_ref().is_none_or(curvebook_doc::ExtractRoleBindings::is_empty)
            }
            TransformAnalysisSpec::Transpose { .. } | TransformAnalysisSpec::Simulate { .. } => false,
        },
        _ => false,
    }
}

fn collect_mv_chain(doc: &ProjectDocument, sheet_id: &SheetId) -> Vec<SheetId> {
    let mut mv_chain: Vec<SheetId> = vec![sheet_id.clone()];
    let mut cursor = 0;
    while let Some(curr) = mv_chain.get(cursor).cloned() {
        cursor += 1;
        for rs in &doc.result_sheets {
            if rs.analysis.source_sheet_id.as_ref() == Some(&curr) && is_mv_column_preserving_transform(rs) && !mv_chain.contains(&rs.id) {
                mv_chain.push(rs.id.clone());
            }
        }
    }
    mv_chain
}

pub(crate) fn collect_downstream_mv_formulas(doc: &ProjectDocument, sheet_id: &SheetId) -> Vec<String> {
    let mv_chain = collect_mv_chain(doc, sheet_id);
    let mut out = Vec::new();
    for rs in &doc.result_sheets {
        if rs.analysis.source_sheet_id.as_ref().is_some_and(|src| mv_chain.contains(src))
            && let AnalysisKind::Transform(TransformAnalysisSpec::SelectAndTransform { filter_formula, derived_columns, .. }) = &rs.analysis.kind
        {
            if let Some(f) = filter_formula {
                out.push(f.clone());
            }
            for dc in derived_columns {
                out.push(dc.formula.clone());
            }
        }
    }
    if doc.data_sheet(sheet_id).is_some_and(|ds| matches!(ds.archetype, TableArchetype::MultipleVariables(_))) {
        for ds_other in &doc.data_sheets {
            for region in &ds_other.linked_regions {
                if let curvebook_doc::LinkSource::InternalSheet { sheet_id: ref src_id, .. } = region.spec.source
                    && mv_chain.contains(src_id)
                    && let Some(pred) = region.spec.filter.exclude_row_predicate.as_ref()
                {
                    out.push(pred.clone());
                }
            }
        }
    }
    out
}

// Match the source column that derived-column assignment would replace.
pub(super) fn is_derived_extract_role(name: &str, derived_columns: &[curvebook_doc::DerivedColumnFormula], source_titles: &[String]) -> bool {
    let Some(bound_col) = resolve_mv_role_title_index(source_titles, name) else {
        return false;
    };
    derived_columns.iter().any(|column| {
        let title = column.title.trim();
        let title_lower = title.to_lowercase();
        source_titles
            .iter()
            .position(|source| source.trim() == title)
            .or_else(|| source_titles.iter().position(|source| source.trim().to_lowercase() == title_lower))
            == Some(bound_col)
    })
}

pub(crate) fn collect_downstream_mv_role_names(doc: &ProjectDocument, sheet_id: &SheetId) -> Vec<String> {
    let Some(DataSheet { archetype: TableArchetype::MultipleVariables(mv), .. }) = doc.data_sheet(sheet_id) else {
        return Vec::new();
    };
    let source_titles: Vec<_> = mv.variables.iter().map(|variable| variable.title.clone()).collect();
    let mv_chain = collect_mv_chain(doc, sheet_id);
    let mut out = Vec::new();
    for rs in &doc.result_sheets {
        if rs.analysis.source_sheet_id.as_ref().is_some_and(|src| mv_chain.contains(src))
            && let AnalysisKind::Transform(TransformAnalysisSpec::SelectAndTransform { roles: Some(bindings), derived_columns, .. }) =
                &rs.analysis.kind
        {
            for (_, col_ref) in bindings.iter_refs() {
                if let ExtractColumnRef::Name(name) = col_ref
                    && !is_derived_extract_role(name, derived_columns, &source_titles)
                {
                    out.push(name.clone());
                }
            }
        }
    }
    out
}

pub(crate) fn validate_mv_title_edits_no_formula_collision(
    mv: &MultipleVariablesTable,
    downstream_formulas: &[String],
    downstream_role_names: &[String],
    old_titles: &[String],
    proposed_titles: &[String],
) -> Result<(), EngineError> {
    if old_titles == proposed_titles {
        return Ok(());
    }
    let mut formulas: Vec<&str> = mv
        .variables
        .iter()
        .filter_map(|v| match &v.source {
            VariableSource::Calculated { formula } => Some(formula.as_str()),
            VariableSource::Entered => None,
        })
        .collect();
    formulas.extend(downstream_formulas.iter().map(String::as_str));
    if formulas.is_empty() && downstream_role_names.is_empty() {
        return Ok(());
    }

    let mut referenced_cols = BTreeSet::new();
    let mut role_cols = BTreeSet::new();
    let mut resolved_refs: Vec<(String, usize, bool)> = Vec::new();
    for formula in formulas {
        if let Ok(expr) = parse_formula(formula) {
            for dep in extract_dependencies(&expr) {
                if let DependencyTarget::ColumnName(name) = dep
                    && let Some(col_idx) = resolve_mv_title_index(old_titles, &name)
                {
                    referenced_cols.insert(col_idx);
                    resolved_refs.push((name, col_idx, false));
                }
            }
        }
    }
    for role_name in downstream_role_names {
        if let Some(col_idx) = resolve_mv_role_title_index(old_titles, role_name) {
            referenced_cols.insert(col_idx);
            role_cols.insert(col_idx);
            resolved_refs.push((role_name.clone(), col_idx, true));
        }
    }

    for &dep_col in &referenced_cols {
        let Some(old_raw) = old_titles.get(dep_col) else {
            continue;
        };
        let Some(new_raw) = proposed_titles.get(dep_col) else {
            continue;
        };
        let old_trimmed = old_raw.trim();
        let new_trimmed = new_raw.trim();
        let usage_kind = if role_cols.contains(&dep_col) { "an active Extract & Rearrange role binding" } else { "a calculated formula" };
        if !old_trimmed.is_empty() && new_trimmed.is_empty() {
            return Err(EngineError::with_code(
                ErrorCode::Conflict,
                format!("cannot clear title of variable `{old_trimmed}` (column {dep_col}) because it is referenced by {usage_kind}"),
            )
            .with_remediation("Provide a non-empty, unique variable title."));
        }
        let effective_name = if new_trimmed.is_empty() { default_column_label(dep_col) } else { new_trimmed.to_owned() };
        for (other_col, other_raw) in proposed_titles.iter().enumerate() {
            if other_col == dep_col {
                continue;
            }
            let other_trimmed = other_raw.trim();
            let collides = if other_trimmed.is_empty() {
                default_column_label(other_col).eq_ignore_ascii_case(&effective_name)
            } else {
                other_trimmed.eq_ignore_ascii_case(&effective_name)
            };
            if collides {
                let target_desc = if role_cols.contains(&dep_col) { "role-bound" } else { "formula-referenced" };
                return Err(EngineError::with_code(
                    ErrorCode::Conflict,
                    format!("variable title `{effective_name}` would collide between column {other_col} and {target_desc} column {dep_col}"),
                )
                .with_remediation("Choose unique variable titles for columns referenced by calculated formulas or Extract & Rearrange roles."));
            }
        }
    }

    for (ref_name, orig_col, is_role) in resolved_refs {
        let ref_trimmed = ref_name.trim();
        let old_trimmed = old_titles.get(orig_col).map_or("", |s| s.trim());
        let new_trimmed = proposed_titles.get(orig_col).map_or("", |s| s.trim());
        let old_lower = old_trimmed.to_lowercase();
        let matches_old = old_trimmed == ref_trimmed
            || (old_lower == ref_trimmed.to_lowercase() && old_titles.iter().filter(|t| t.trim().to_lowercase() == old_lower).count() == 1);
        let is_rewritten_by_propagate = !old_trimmed.is_empty()
            && !new_trimmed.is_empty()
            && matches_old
            && !old_titles.get(..orig_col).is_some_and(|prevs| prevs.iter().any(|prev| prev.trim() == old_trimmed));
        let post_rename_token = if is_rewritten_by_propagate { new_trimmed } else { ref_trimmed };
        let rebounds_to = if is_role {
            resolve_mv_role_title_index(proposed_titles, post_rename_token)
        } else {
            resolve_mv_title_index(proposed_titles, post_rename_token)
        };
        if rebounds_to != Some(orig_col) {
            let ref_kind = if is_role { "an Extract & Rearrange role binding" } else { "a calculated formula" };
            let msg = match rebounds_to {
                Some(other_col) => {
                    format!("variable reference `{ref_trimmed}` in {ref_kind} would silently rebind from column {orig_col} to column {other_col}")
                }
                None => format!("variable reference `{ref_trimmed}` in {ref_kind} would no longer resolve to column {orig_col}"),
            };
            return Err(EngineError::with_code(ErrorCode::Conflict, msg)
                .with_remediation("Choose unique variable titles that do not shadow formula or role references."));
        }
    }
    Ok(())
}

fn rewrite_mv_formula_with_case_aliases(
    formula: &str,
    old_titles: &[String],
    base_renames: &[(String, String)],
    identity_titles: &[String],
) -> Option<String> {
    let mut owned_pairs: Vec<(String, String)> = base_renames.to_vec();
    for unchanged in identity_titles {
        owned_pairs.push((unchanged.clone(), unchanged.clone()));
    }
    if let Ok(expr) = parse_formula(formula) {
        for dep in extract_dependencies(&expr) {
            if let DependencyTarget::ColumnName(name) = dep {
                let needle = name.trim();
                let needle_lower = needle.to_lowercase();
                if needle.is_empty()
                    || owned_pairs.iter().any(|(o, _)| o == needle)
                    || old_titles.iter().filter(|t| t.trim().to_lowercase() == needle_lower).count() != 1
                {
                    continue;
                }
                if let Some((_, new_t)) = base_renames.iter().find(|(old_t, _)| old_t.to_lowercase() == needle_lower) {
                    owned_pairs.push((needle.to_owned(), new_t.clone()));
                }
            }
        }
    }
    let refs: Vec<(&str, &str)> = owned_pairs.iter().map(|(o, n)| (o.as_str(), n.as_str())).collect();
    curvebook_transform::formula::rewrite_formula_column_refs(formula, &refs)
}

pub(super) fn propagate_mv_variable_renames(doc: &mut ProjectDocument, sheet_id: &SheetId, old_titles: &[String]) {
    let (renames, identity_titles): (Vec<(String, String)>, Vec<String>) = {
        let Some(ds) = doc.data_sheet(sheet_id) else {
            return;
        };
        let TableArchetype::MultipleVariables(mv) = &ds.archetype else {
            return;
        };
        let mut pairs = Vec::new();
        let mut unchanged = Vec::new();
        for (idx, old_title) in old_titles.iter().enumerate() {
            let old_t = old_title.trim();
            if old_t.is_empty() || old_titles.get(..idx).is_some_and(|prevs| prevs.iter().any(|prev| prev.trim() == old_t)) {
                continue;
            }
            if let Some(var) = mv.variables.get(idx) {
                let new_t = var.title.trim();
                if !new_t.is_empty() && old_t != new_t {
                    pairs.push((old_t.to_owned(), new_t.to_owned()));
                } else if !new_t.is_empty() {
                    unchanged.push(old_t.to_owned());
                }
            }
        }
        (pairs, unchanged)
    };
    if renames.is_empty() {
        return;
    }
    if let Some(ds) = doc.data_sheet_mut(sheet_id)
        && let TableArchetype::MultipleVariables(mv) = &mut ds.archetype
    {
        for var in &mut mv.variables {
            if let VariableSource::Calculated { formula } = &mut var.source
                && let Some(rewritten) = rewrite_mv_formula_with_case_aliases(formula, old_titles, &renames, &identity_titles)
            {
                *formula = rewritten;
            }
        }
    }
    let mv_chain = collect_mv_chain(doc, sheet_id);
    for rs in &mut doc.result_sheets {
        if rs.frozen {
            continue;
        }
        if rs.analysis.source_sheet_id.as_ref().is_some_and(|src| mv_chain.contains(src))
            && let AnalysisKind::Transform(TransformAnalysisSpec::SelectAndTransform { filter_formula, derived_columns, roles, .. }) =
                &mut rs.analysis.kind
        {
            if let Some(f) = filter_formula.as_mut()
                && let Some(rewritten) = rewrite_mv_formula_with_case_aliases(f, old_titles, &renames, &identity_titles)
            {
                *f = rewritten;
            }
            for dc in derived_columns.iter_mut() {
                if let Some(rewritten) = rewrite_mv_formula_with_case_aliases(&dc.formula, old_titles, &renames, &identity_titles) {
                    dc.formula = rewritten;
                }
            }
            if let Some(bindings) = roles.as_mut() {
                for (_, col_ref) in bindings.iter_refs_mut() {
                    if let ExtractColumnRef::Name(name) = col_ref
                        && !is_derived_extract_role(name, derived_columns, old_titles)
                    {
                        let needle = name.trim();
                        let needle_lower = needle.to_lowercase();
                        if let Some((_, new_t)) = renames.iter().find(|(old_t, _)| old_t == needle).or_else(|| {
                            renames.iter().find(|(old_t, _)| {
                                old_t.to_lowercase() == needle_lower
                                    && old_titles.iter().filter(|t| t.trim().to_lowercase() == needle_lower).count() == 1
                            })
                        }) {
                            *name = new_t.clone();
                        }
                    }
                }
            }
        }
    }
    for ds_other in &mut doc.data_sheets {
        for region in &mut ds_other.linked_regions {
            if let curvebook_doc::LinkSource::InternalSheet { sheet_id: ref src_id, .. } = region.spec.source
                && mv_chain.contains(src_id)
                && let Some(pred) = region.spec.filter.exclude_row_predicate.as_mut()
                && let Some(rewritten) = rewrite_mv_formula_with_case_aliases(pred, old_titles, &renames, &identity_titles)
            {
                *pred = rewritten;
            }
        }
    }
}

fn exec_set_titles_with_id(command_id: &str, ctx: &mut Ctx<'_>, p: SetTitlesParams) -> Result<CommandOutcome, EngineError> {
    if p.titles.is_some() && p.title.is_some() {
        return Err(bad_input(format!("cannot combine `titles` with single `title` in `{command_id}`"))
            .with_remediation("Supply either `titles` (with optional `start_col`) or single `title` with `col`, not both.")
            .with_details(json!({ "pointer": "/titles" })));
    }
    if p.titles.is_some() && p.col.is_some() {
        return Err(crate::cmd::helpers::bad_input_ptr("/col", "`col` applies only with single `title`, not batch `titles`"));
    }
    if p.title.is_some() && p.start_col.is_some() {
        return Err(crate::cmd::helpers::bad_input_ptr("/start_col", "`start_col` applies only with batch `titles`, not single `title`"));
    }
    if p.titles.is_none() && p.title.is_none() {
        if p.col.is_some() {
            return Err(crate::cmd::helpers::bad_input_ptr("/col", "`col` requires `title`"));
        }
        if p.start_col.is_some() {
            return Err(crate::cmd::helpers::bad_input_ptr("/start_col", "`start_col` requires `titles`"));
        }
    }
    if p.title.is_some() && p.col.is_none() {
        return Err(bad_input("missing required `col` for single `title` update")
            .with_remediation("Provide `col` (or pass a `titles` array).")
            .with_details(json!({ "pointer": "/col" })));
    }
    if p.x_title.is_none()
        && p.row_factor_title.is_none()
        && p.column_factor_title.is_none()
        && p.titles.as_ref().is_none_or(Vec::is_empty)
        && p.title.is_none()
        && p.row_titles.as_ref().is_none_or(Vec::is_empty)
    {
        return Err(bad_input(format!(
            "{command_id} requires at least one title update (`title`/`col`, `titles`, `x_title`, `row_factor_title`, `column_factor_title`, or `row_titles`)"
        )));
    }
    if let Some(ref title) = p.title {
        validate_title(title)?;
    }
    let raw_id = p.sheet_id.clone();
    let (id, updated, recalc) = mutate_doc_data_sheet_and_recalc(ctx, &raw_id, false, |doc, id| {
        let downstream_formulas = collect_downstream_mv_formulas(doc, id);
        let downstream_role_names = collect_downstream_mv_role_names(doc, id);
        let (old_mv_titles, col_renames, row_renames, updated) = {
            let ds = require_unfrozen_data_sheet_mut(doc, id)?;
            let mut col_renames: Vec<(usize, String)> = Vec::new();
            let mut row_renames: Vec<(String, String)> = Vec::new();
            let old: Option<Vec<String>> = match &ds.archetype {
                TableArchetype::MultipleVariables(mv) => Some(mv.variables.iter().map(|v| v.title.clone()).collect()),
                _ => None,
            };
            if let Some(xt) = p.x_title.as_deref() {
                validate_title(xt)?;
            }
            if let Some(rf) = p.row_factor_title.as_deref() {
                validate_title(rf)?;
            }
            if let Some(cf) = p.column_factor_title.as_deref() {
                validate_title(cf)?;
            }
            if let Some(titles) = p.titles.as_deref() {
                for title in titles {
                    validate_title(title)?;
                }
            }
            if let Some(row_titles) = p.row_titles.as_deref() {
                validate_row_title_batch(&ds.archetype, 0, row_titles)?;
            }

            if let TableArchetype::MultipleVariables(mv) = &ds.archetype
                && let Some(ref old_titles) = old
                && (p.titles.is_some() || p.title.is_some())
            {
                let mut proposed_titles = old_titles.clone();
                if let Some(ref titles) = p.titles {
                    let start_col = p.start_col.unwrap_or(0);
                    for (offset, title) in titles.iter().enumerate() {
                        let col = start_col.checked_add(offset).ok_or_else(|| bad_input("column index overflow"))?;
                        let slot = proposed_titles.get_mut(col).ok_or_else(|| bad_input(format!("variable {col} out of range")))?;
                        *slot = title.clone();
                    }
                } else if let Some(ref title) = p.title {
                    let col = p.col.ok_or_else(|| {
                        bad_input("missing required `col` for single `title` update").with_remediation("Provide `col` (or pass a `titles` array).")
                    })?;
                    let slot = proposed_titles.get_mut(col).ok_or_else(|| bad_input(format!("variable {col} out of range")))?;
                    *slot = title.clone();
                }
                validate_mv_title_edits_no_formula_collision(mv, &downstream_formulas, &downstream_role_names, old_titles, &proposed_titles)?;
            }

            let mut updated = 0usize;
            if let Some(xt) = p.x_title.as_deref() {
                set_x_or_factor_title(&mut ds.archetype, Some(xt), None, None)?;
                updated = updated.saturating_add(1);
            }
            if p.row_factor_title.is_some() || p.column_factor_title.is_some() {
                set_x_or_factor_title(&mut ds.archetype, None, p.row_factor_title.as_deref(), p.column_factor_title.as_deref())?;
                updated = updated.saturating_add(1);
            }
            if let Some(titles) = p.titles {
                let start_col = p.start_col.unwrap_or(0);
                for (offset, title) in titles.iter().enumerate() {
                    let col = start_col.checked_add(offset).ok_or_else(|| bad_input("column index overflow"))?;
                    set_group_title(&mut ds.archetype, col, title)?;
                    col_renames.push((col, title.clone()));
                    updated = updated.saturating_add(1);
                }
            } else if let Some(title) = p.title.as_deref() {
                let col = p.col.ok_or_else(|| {
                    bad_input("missing required `col` for single `title` update").with_remediation("Provide `col` (or pass a `titles` array).")
                })?;
                set_group_title(&mut ds.archetype, col, title)?;
                col_renames.push((col, title.to_owned()));
                updated = updated.saturating_add(1);
            }
            if let Some(row_titles) = p.row_titles {
                for (idx, title) in row_titles.into_iter().enumerate() {
                    let old_t = row_title_at(&ds.archetype, idx);
                    let new_t = title.clone().unwrap_or_default();
                    set_row_title(&mut ds.archetype, idx, title)?;
                    row_renames.push((old_t, new_t));
                    updated = updated.saturating_add(1);
                }
            }
            if updated == 0 {
                return Err(bad_input(format!("{command_id} applied zero title updates")));
            }
            (old, col_renames, row_renames, updated)
        };
        if let Some(old_titles) = old_mv_titles.as_deref() {
            propagate_mv_variable_renames(doc, id, old_titles);
        }
        if !col_renames.is_empty() {
            for gs in &mut doc.graph_sheets {
                if let Some(caption) = &mut gs.spec.caption {
                    for (col, new_title) in &col_renames {
                        // Captions number the plotted columns in table order, whatever the series order.
                        let plotted: BTreeSet<usize> = gs.spec.series.iter().map(|s| s.data_set_index).collect();
                        if plotted.is_empty() {
                            caption.rename_group_label(id, *col, new_title);
                        } else if plotted.contains(col) {
                            caption.rename_group_label(id, plotted.range(..*col).count(), new_title);
                        }
                    }
                }
            }
        }
        if !row_renames.is_empty() {
            propagate_volcano_pinned_label_renames(doc, id, &row_renames);
        }
        Ok(updated)
    })?;
    Ok(recalc.outcome(
        command_id,
        "updated group titles",
        json!({
            "sheet_id": id.as_str(),
            "updated_count": updated,
        }),
    ))
}

// ---------------------------------------------------------------------------
// 7. table.setSubcolumnTitles
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SetSubcolumnTitlesParams {
    /// Target Nested data sheet identifier.
    #[schemars(length(min = 1))]
    pub sheet_id: String,
    /// Optional group index (omit to update all groups).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub col: Option<usize>,
    /// Batch of subcolumn titles.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub titles: Option<Vec<String>>,
    /// Starting subcolumn index (default 0).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start_subcol: Option<usize>,
    /// Single subcolumn index when `titles` is omitted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subcol: Option<usize>,
    /// Single subcolumn title.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
}

pub(crate) fn exec_set_subcolumn_titles(ctx: &mut Ctx<'_>, p: SetSubcolumnTitlesParams) -> Result<CommandOutcome, EngineError> {
    if p.titles.is_some() {
        if p.subcol.is_some() {
            return Err(crate::cmd::helpers::bad_input_ptr("/subcol", "`subcol` cannot be combined with batch `titles`"));
        }
        if p.title.is_some() {
            return Err(crate::cmd::helpers::bad_input_ptr("/title", "`title` cannot be combined with batch `titles`"));
        }
    } else if p.start_subcol.is_some() {
        return Err(crate::cmd::helpers::bad_input_ptr("/start_subcol", "`start_subcol` applies only with batch `titles`, not single `subcol`"));
    }
    if let Some(ref title) = p.title {
        validate_title(title)?;
    }
    if let Some(ref titles) = p.titles {
        for title in titles {
            validate_title(title)?;
        }
    }
    let raw_id = p.sheet_id.clone();
    let (id, updated, recalc) = mutate_data_sheet_and_recalc(ctx, &raw_id, false, |ds| {
        let TableArchetype::Nested(nested) = &mut ds.archetype else {
            return Err(bad_input(format!("sheet `{}` does not store explicit subcolumn titles (only Nested tables store subcolumn_titles)", ds.id))
                .with_remediation("Select a Nested data table."));
        };

        let mut updated = 0usize;
        if let Some(titles) = p.titles {
            let start_subcol = p.start_subcol.unwrap_or(0);
            for (offset, title) in titles.iter().enumerate() {
                let subcol = start_subcol.checked_add(offset).ok_or_else(|| bad_input("subcolumn index overflow"))?;
                set_nested_subcol_title(nested, p.col, subcol, title)?;
                updated = updated.saturating_add(1);
            }
        } else {
            let subcol = p.subcol.ok_or_else(|| bad_input("missing required `subcol`"))?;
            let title = p.title.as_deref().ok_or_else(|| bad_input("missing required `title`"))?;
            set_nested_subcol_title(nested, p.col, subcol, title)?;
            updated = 1;
        }
        Ok(updated)
    })?;
    Ok(recalc.outcome(
        "table.setSubcolumnTitles",
        "updated subcolumn titles",
        json!({
            "sheet_id": id.as_str(),
            "updated_count": updated,
        }),
    ))
}

/// Parameters for `table.setDisplayDecimals`.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SetDisplayDecimalsParams {
    /// Target data sheet identifier or title.
    #[schemars(length(min = 1))]
    pub sheet_id: String,
    /// Zero-based dataset/column index to update, or omit to update all columns.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub col: Option<usize>,
    /// Fixed decimal places (`0..=15`) for grid/export formatting, or `null` to restore automatic formatting.
    #[schemars(range(min = 0, max = 15))]
    #[serde(default)]
    pub decimals: Option<u8>,
    /// Whether to update the XY table's X column (`x_display_decimals`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub x_column: Option<bool>,
}

fn assign_ds_display_decimals(sets: &mut [curvebook_doc::DataSetColumn], col: Option<usize>, decimals: Option<u8>) -> Result<usize, EngineError> {
    if let Some(c) = col {
        let ds = sets.get_mut(c).ok_or_else(|| bad_input(format!("column {c} out of range")))?;
        ds.display_decimals = decimals;
        Ok(1)
    } else {
        for ds in sets.iter_mut() {
            ds.display_decimals = decimals;
        }
        Ok(sets.len())
    }
}

pub(crate) fn exec_set_display_decimals(ctx: &mut Ctx<'_>, p: SetDisplayDecimalsParams) -> Result<CommandOutcome, EngineError> {
    if let Some(d) = p.decimals
        && d > curvebook_doc::MAX_DISPLAY_DECIMALS
    {
        return Err(bad_input(format!("`decimals` ({d}) must be in 0..={}", curvebook_doc::MAX_DISPLAY_DECIMALS))
            .with_details(json!({ "pointer": "/decimals" })));
    }
    let raw_id = p.sheet_id.clone();
    let decimals = p.decimals;
    let col = p.col;
    let x_column = p.x_column;
    let (id, updated, recalc) = mutate_data_sheet_and_recalc(ctx, &raw_id, false, |ds| {
        if x_column.is_some() && !matches!(ds.archetype, TableArchetype::Xy(_)) {
            return Err(bad_input("`x_column` is only supported on XY tables")
                .with_remediation("Omit `x_column` or select an XY data table.")
                .with_details(json!({ "pointer": "/x_column" })));
        }
        let mut updated = 0_usize;
        match &mut ds.archetype {
            TableArchetype::Xy(t) => {
                if x_column == Some(true) || (col.is_none() && x_column != Some(false)) {
                    t.x_display_decimals = decimals;
                    updated = updated.saturating_add(1);
                }
                if col.is_some() || x_column != Some(true) {
                    updated = updated.saturating_add(assign_ds_display_decimals(&mut t.data_sets, col, decimals)?);
                }
            }
            TableArchetype::Column(t) => {
                updated = assign_ds_display_decimals(&mut t.data_sets, col, decimals)?;
            }
            TableArchetype::Grouped(t) => {
                updated = assign_ds_display_decimals(&mut t.data_sets, col, decimals)?;
            }
            TableArchetype::Contingency(t) => {
                updated = assign_ds_display_decimals(&mut t.data_sets, col, decimals)?;
            }
            TableArchetype::PartsOfWhole(t) => {
                updated = assign_ds_display_decimals(&mut t.data_sets, col, decimals)?;
            }
            TableArchetype::Survival(t) => {
                updated = assign_ds_display_decimals(&mut t.cohorts, col, decimals)?;
            }
            TableArchetype::MultipleVariables(t) => {
                if let Some(c) = col {
                    let var = t.variables.get_mut(c).ok_or_else(|| bad_input(format!("variable {c} out of range")))?;
                    var.display_decimals = decimals;
                    updated = 1;
                } else {
                    for var in &mut t.variables {
                        var.display_decimals = decimals;
                    }
                    updated = t.variables.len();
                }
            }
            TableArchetype::Nested(_) => {
                return Err(bad_input("Nested tables do not store per-column `display_decimals`")
                    .with_remediation("Select an XY, Column, Grouped, Contingency, Survival, PartsOfWhole, or MultipleVariables table."));
            }
        }
        if updated == 0 {
            return Err(bad_input("table.setDisplayDecimals applied zero updates"));
        }
        Ok(updated)
    })?;
    Ok(recalc.outcome(
        "table.setDisplayDecimals",
        "updated display decimal places",
        json!({
            "sheet_id": id.as_str(),
            "decimals": decimals,
            "updated_count": updated,
        }),
    ))
}

#[cfg(test)]
mod f19_mv_chain_tests {
    use curvebook_doc::{AnalysisKind, ResultStatus, SheetId, TransformAnalysisSpec};
    use serde_json::json;

    use crate::Session;

    #[test]
    fn f19_set_titles_propagates_mv_rename_through_prune_rows_to_select_and_transform() {
        let mut s = Session::new();
        s.execute("table.importCsv", json!({ "sheet_id": "mv", "archetype": "multiple_variables", "csv": "Dose,Y\n1,10\n2,20\n3,30\n" })).unwrap();
        s.execute("transform.run", json!({ "sheet_id": "pr1", "source_sheet_id": "mv", "kind": "prune_rows", "every_k_rows": 1 })).unwrap();
        s.execute(
            "transform.run",
            json!({ "sheet_id": "st1", "source_sheet_id": "pr1", "kind": "select_and_transform", "target_archetype": "multiple_variables", "filter_formula": "[Dose] > 1" }),
        )
        .unwrap();
        assert_eq!(s.document().result_sheet(&SheetId::new("st1")).unwrap().status, ResultStatus::UpToDate);

        s.execute("table.setTitles", json!({ "sheet_id": "mv", "col": 0, "title": "Conc" })).unwrap();
        let st1 = s.document().result_sheet(&SheetId::new("st1")).unwrap();
        assert_eq!(st1.status, ResultStatus::UpToDate);
        let AnalysisKind::Transform(TransformAnalysisSpec::SelectAndTransform { filter_formula, .. }) = &st1.analysis.kind else {
            panic!("expected SelectAndTransform");
        };
        assert_eq!(filter_formula.as_deref(), Some("[Conc] > 1"));
    }
}
