//! Analysis family matching, duplicate result label formatting, and variable candidate collection.

use curvebook_doc::{AnalysisKind, DataSheet, ProjectDocument, ResultCell, ResultTab, SheetId, TableArchetype, VariableRole};

use super::VariableCandidate;

pub(super) fn same_analysis_family(a: &AnalysisKind, b: &AnalysisKind) -> bool {
    match (a, b) {
        (AnalysisKind::DescriptiveStats(x), AnalysisKind::DescriptiveStats(y)) => x.normality_only == y.normality_only,
        (AnalysisKind::Transform(x), AnalysisKind::Transform(y)) => std::mem::discriminant(x) == std::mem::discriminant(y),
        (AnalysisKind::Multivariate(x), AnalysisKind::Multivariate(y)) => std::mem::discriminant(x) == std::mem::discriminant(y),
        (AnalysisKind::Survival(x), AnalysisKind::Survival(y)) => std::mem::discriminant(x) == std::mem::discriminant(y),
        (AnalysisKind::OutlierDetection(x), AnalysisKind::OutlierDetection(y)) => std::mem::discriminant(x) == std::mem::discriminant(y),
        _ => std::mem::discriminant(a) == std::mem::discriminant(b),
    }
}

/// Build human-readable labels for existing result sheets in the duplicate-analysis prompt (`R10.39`).
///
/// Shows sheet titles rather than bare IDs. When titles repeat, appends the source table title;
/// when choices are still identical, distinguishes them by 1-based sheet order in the project.
#[must_use]
pub fn format_duplicate_result_labels(doc: &ProjectDocument, existing_result_ids: &[SheetId]) -> Vec<String> {
    let entries: Vec<(String, Option<String>, usize)> = existing_result_ids
        .iter()
        .enumerate()
        .map(|(idx, rid)| {
            let rs = doc.result_sheet(rid);
            let title = rs.map(|r| r.title().trim()).filter(|t| !t.is_empty()).map_or_else(|| format!("Untitled result {}", idx + 1), str::to_owned);
            let source_title = rs
                .and_then(|r| r.analysis.source_sheet_id.as_ref())
                .and_then(|sid| doc.data_sheet(sid).map(|ds| ds.title.trim()).or_else(|| doc.result_sheet(sid).map(|r| r.title().trim())))
                .filter(|t| !t.is_empty())
                .map(str::to_owned);
            let sheet_order = doc.result_sheets.iter().position(|r| r.id == *rid).map_or(idx + 1, |pos| pos + 1);
            (title, source_title, sheet_order)
        })
        .collect();

    let with_source: Vec<String> = entries
        .iter()
        .map(|(title, src, _)| {
            let title_repeats = entries.iter().filter(|(t, _, _)| t == title).count() > 1;
            if title_repeats {
                if let Some(src_title) = src { format!("{title} \u{2014} {src_title}") } else { title.clone() }
            } else {
                title.clone()
            }
        })
        .collect();

    with_source
        .iter()
        .enumerate()
        .map(|(idx, label)| {
            let repeats = with_source.iter().filter(|other| *other == label).count() > 1;
            if repeats {
                let order = entries[idx].2;
                format!("{label} (#{order})")
            } else {
                label.clone()
            }
        })
        .collect()
}

pub(in crate::dialogs_canvas) fn collect_variable_candidates(sheet: &DataSheet) -> Vec<VariableCandidate> {
    let TableArchetype::MultipleVariables(mv) = &sheet.archetype else {
        return Vec::new();
    };
    let is_numeric_var = |v: &curvebook_doc::VariableColumn| !matches!(v.role, VariableRole::Label | VariableRole::Categorical);
    let default_resp_col = mv
        .variables
        .iter()
        .enumerate()
        .rev()
        .find(|(_, v)| is_numeric_var(v) && v.cells.iter().any(|c| c.active_number().is_some()))
        .map(|(i, _)| i)
        .or_else(|| mv.variables.iter().enumerate().rev().find(|(_, v)| is_numeric_var(v)).map(|(i, _)| i))
        .unwrap_or(0);
    mv.variables
        .iter()
        .enumerate()
        .map(|(col_index, var)| VariableCandidate {
            col_index,
            title: var.title.clone(),
            role: var.role,
            role_inferred: var.role_inferred,
            selected: true,
            is_response: col_index == default_resp_col,
        })
        .collect()
}

pub(super) fn collect_result_tab_candidates(tab: &ResultTab) -> Vec<VariableCandidate> {
    tab.column_headers
        .iter()
        .enumerate()
        .map(|(col_index, header)| {
            let has_text = tab.rows.iter().filter_map(|r| r.get(col_index)).any(|c| matches!(c, ResultCell::Text(_) | ResultCell::Boolean(_)));
            VariableCandidate {
                col_index,
                title: header.clone(),
                role: if has_text { VariableRole::Categorical } else { VariableRole::Continuous },
                role_inferred: true,
                selected: true,
                is_response: col_index == 0,
            }
        })
        .collect()
}
