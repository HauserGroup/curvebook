//! Shared row-edit remapping for dependent analyses and graphs
//! (`CB-1640`, `CB-1642`).

use std::collections::{HashSet, VecDeque};

use curvebook_doc::{
    AnalysisKind, BaselineKind, ComparedCell, ErrorCode, MAX_SHEET_CELLS, MultiplicityMethod, MultiplicitySpec, ProjectDocument, ResultSheet,
    SheetId, TableKind, TransformAnalysisSpec,
};

use crate::EngineError;
use crate::cmd::helpers::{remap_point_overrides_on_delete_rows, remap_point_overrides_on_permute_rows, shift_point_overrides_on_insert_rows};

/// Mapping of zero-based row indices across a structural row edit (`table.insertRows`,
/// `table.deleteRows`, `table.sortRows`, `table.reverseRows`, or `PlacementMode::InsertRows` paste/import).
#[derive(Debug, Clone)]
pub(crate) enum RowMap {
    Insert { start_row: usize, count: usize, old_rows: usize },
    Permute { inv_perm: Vec<usize> },
    Delete { deleted_rows_sorted: Vec<usize>, old_rows: usize },
}

impl RowMap {
    pub(crate) const fn old_row_count(&self) -> usize {
        match self {
            Self::Insert { old_rows, .. } | Self::Delete { old_rows, .. } => *old_rows,
            Self::Permute { inv_perm } => inv_perm.len(),
        }
    }

    pub(crate) const fn new_row_count(&self) -> usize {
        match self {
            Self::Insert { count, old_rows, .. } => old_rows.saturating_add(*count),
            Self::Permute { inv_perm } => inv_perm.len(),
            Self::Delete { deleted_rows_sorted, old_rows } => old_rows.saturating_sub(deleted_rows_sorted.len()),
        }
    }

    pub(crate) fn map_row(&self, old_row: usize) -> Option<usize> {
        match self {
            Self::Insert { start_row, count, .. } => {
                if old_row >= *start_row {
                    old_row.checked_add(*count)
                } else {
                    Some(old_row)
                }
            }
            Self::Permute { inv_perm } => inv_perm.get(old_row).copied(),
            Self::Delete { deleted_rows_sorted, .. } => match deleted_rows_sorted.binary_search(&old_row) {
                Ok(_) => None,
                Err(before) => Some(old_row.saturating_sub(before)),
            },
        }
    }

    /// Map an inclusive row window `[start_row..=end_row]` when it remains a contiguous block of
    /// identical length after the row edit; returns `None` if the edit splits or scatters the window.
    pub(crate) fn map_contiguous_range(&self, start_row: usize, end_row: usize) -> Option<(usize, usize)> {
        if start_row > end_row {
            return None;
        }
        match self {
            Self::Insert { start_row: at_row, count, .. } => {
                if *at_row <= start_row {
                    Some((start_row.checked_add(*count)?, end_row.checked_add(*count)?))
                } else if *at_row > end_row {
                    Some((start_row, end_row))
                } else {
                    None
                }
            }
            Self::Permute { inv_perm } => {
                let mut min_new = usize::MAX;
                let mut max_new = 0_usize;
                for r in start_row..=end_row {
                    let mapped = if r < inv_perm.len() { *inv_perm.get(r)? } else { r };
                    min_new = min_new.min(mapped);
                    max_new = max_new.max(mapped);
                }
                if max_new.saturating_sub(min_new) == end_row.saturating_sub(start_row) { Some((min_new, max_new)) } else { None }
            }
            Self::Delete { deleted_rows_sorted, .. } => {
                let before_start = deleted_rows_sorted.partition_point(|&r| r < start_row);
                if deleted_rows_sorted.get(before_start).is_some_and(|&r| r <= end_row) {
                    return None;
                }
                Some((start_row.saturating_sub(before_start), end_row.saturating_sub(before_start)))
            }
        }
    }
}

/// Resolve which factorial factor `mult` targets (matching `stats-anova` factor-0-first resolution).
pub(super) fn resolve_factorial_multiplicity_target_factor(
    mult: &MultiplicitySpec,
    control_factor: Option<usize>,
    radices: &[usize],
) -> Option<usize> {
    let indices: Vec<usize> = match &mult.method {
        MultiplicityMethod::Dunnett { control_column } => vec![*control_column],
        _ => {
            if let Some(ctrl) = mult.control_column {
                vec![ctrl]
            } else if let Some(pairs) = &mult.selected_pairs {
                if pairs.is_empty() {
                    return None;
                }
                pairs.iter().flat_map(|&(a, b)| [a, b]).collect()
            } else {
                return None;
            }
        }
    };
    if let Some(target_f) = control_factor {
        return (target_f < radices.len()).then_some(target_f);
    }
    radices.iter().enumerate().find_map(|(f_idx, &len)| (len >= 2 && indices.iter().all(|&i| i < len)).then_some(f_idx))
}

fn remap_multiplicity_indices(
    mult: &mut MultiplicitySpec,
    map_idx: impl Fn(usize) -> Option<usize>,
    is_delete: bool,
    sheet_title: &str,
    warnings: &mut Vec<String>,
) {
    if let MultiplicityMethod::Dunnett { control_column } = &mut mult.method {
        match map_idx(*control_column) {
            Some(mapped) => *control_column = mapped,
            None if is_delete => {
                let old = *control_column;
                *control_column = 0;
                warnings.push(format!("Result sheet `{sheet_title}`: Dunnett control row {old} was deleted; reset to row 0"));
            }
            None => {}
        }
    }
    if let Some(ctrl) = mult.control_column {
        match map_idx(ctrl) {
            Some(mapped) => mult.control_column = Some(mapped),
            None if is_delete => {
                mult.control_column = None;
                warnings.push(format!("Result sheet `{sheet_title}`: cleared deleted control row {ctrl} from multiplicity settings"));
            }
            None => {}
        }
    }
    if let Some(pairs) = &mut mult.selected_pairs {
        if is_delete {
            let before_len = pairs.len();
            pairs.retain_mut(|(a, b)| {
                let (Some(na), Some(nb)) = (map_idx(*a), map_idx(*b)) else { return false };
                *a = na;
                *b = nb;
                true
            });
            if pairs.len() < before_len {
                warnings.push(format!(
                    "Result sheet `{sheet_title}`: dropped {} multiplicity pair(s) referencing deleted row(s)",
                    before_len - pairs.len()
                ));
            }
            if pairs.is_empty() {
                mult.selected_pairs = None;
            }
        } else {
            for (a, b) in pairs.iter_mut() {
                if let Some(na) = map_idx(*a) {
                    *a = na;
                }
                if let Some(nb) = map_idx(*b) {
                    *b = nb;
                }
            }
        }
    }
}

fn transform_preserves_row_indices(rs: &ResultSheet) -> bool {
    match &rs.analysis.kind {
        AnalysisKind::Transform(spec) => match spec {
            TransformAnalysisSpec::Math { pharmacology_preset, .. } => pharmacology_preset.is_none(),
            TransformAnalysisSpec::Normalize { .. } | TransformAnalysisSpec::RemoveBaseline { .. } => true,
            TransformAnalysisSpec::PruneRows { .. }
            | TransformAnalysisSpec::RandomSample { .. }
            | TransformAnalysisSpec::SelectAndTransform { .. }
            | TransformAnalysisSpec::Transpose { .. }
            | TransformAnalysisSpec::Simulate { .. } => false,
        },
        AnalysisKind::FractionOfTotal(_) | AnalysisKind::RowStatistics(_) | AnalysisKind::OutlierDetection(_) => true,
        _ => false,
    }
}

fn result_sheet_output_shape(rs: &ResultSheet, fallback_kind: TableKind, fallback_cols: usize) -> (TableKind, usize) {
    match &rs.analyzable_data {
        Some(ds) => (ds.kind(), ds.archetype.column_count()),
        None => (fallback_kind, fallback_cols),
    }
}

fn sheet_has_downstream_dependents_with_row_state(doc: &ProjectDocument, sheet_id: &SheetId) -> bool {
    doc.graph_sheets.iter().any(|gs| {
        !gs.spec.point_overrides.is_empty()
            && (gs.spec.primary_source_sheet_id == *sheet_id || gs.spec.series.iter().any(|s| s.source_sheet_id == *sheet_id))
    }) || doc.result_sheets.iter().any(|rs| !rs.is_imported() && !rs.frozen && rs.analysis.source_sheet_id.as_ref() == Some(sheet_id))
}

/// Verify that a row edit on `root_sheet_id` does not break any contiguous `RowRangeMean` baseline
/// window on directly or transitively dependent analyses (`CB-1640`).
pub(crate) fn validate_row_edit_preserves_analysis_windows(
    doc: &ProjectDocument,
    root_sheet_id: &SheetId,
    row_map: &RowMap,
) -> Result<(), EngineError> {
    let mut visited: HashSet<SheetId> = HashSet::new();
    let mut queue: VecDeque<SheetId> = VecDeque::new();
    queue.push_back(root_sheet_id.clone());
    visited.insert(root_sheet_id.clone());

    while let Some(curr_id) = queue.pop_front() {
        for rs in &doc.result_sheets {
            if rs.is_imported() || rs.analysis.source_sheet_id.as_ref() != Some(&curr_id) {
                continue;
            }
            if let AnalysisKind::Transform(TransformAnalysisSpec::RemoveBaseline {
                baseline_kind: Some(BaselineKind::RowRangeMean { start_row, end_row }),
                ..
            }) = &rs.analysis.kind
                && row_map.map_contiguous_range(*start_row, *end_row).is_none()
            {
                return Err(EngineError::with_code(
                    ErrorCode::Conflict,
                    format!(
                        "row edit on `{root_sheet_id}` would split baseline removal window rows {start_row}..={end_row} on result sheet `{}`",
                        rs.id
                    ),
                )
                .with_remediation("Update or remove the RowRangeMean baseline analysis before reordering or splitting its baseline rows."));
            }
            if !rs.frozen && transform_preserves_row_indices(rs) && visited.insert(rs.id.clone()) {
                queue.push_back(rs.id.clone());
            }
        }
    }
    Ok(())
}

/// Move the table cells named by brackets and results on `target_sheet_id` with their rows.
///
/// A frozen result keeps its numbers but still names cells of the live table, so it moves too.
/// When rows are deleted, brackets or compared cells referencing a deleted row are dropped.
fn remap_compared_cells_for_row_edit(doc: &mut ProjectDocument, target_sheet_id: &SheetId, row_map: &RowMap, warnings: &mut Vec<String>) {
    let is_delete = matches!(row_map, RowMap::Delete { .. });
    for gs in doc.graph_sheets.iter_mut().filter(|gs| gs.spec.primary_source_sheet_id == *target_sheet_id) {
        if is_delete {
            let before = gs.spec.comparisons.len();
            gs.spec.comparisons.retain_mut(|b| {
                let Some(cells) = b.cells.as_mut() else { return true };
                for cell in cells.iter_mut() {
                    let Some(row) = row_map.map_row(cell.row) else { return false };
                    cell.row = row;
                }
                true
            });
            if gs.spec.comparisons.len() < before {
                warnings.push(format!(
                    "Graph `{}` dropped {} comparison bracket(s) referencing deleted row(s)",
                    gs.id,
                    before - gs.spec.comparisons.len()
                ));
            }
        } else {
            gs.spec.comparisons.iter_mut().filter_map(|b| b.cells.as_mut()).flatten().for_each(|cell: &mut ComparedCell| {
                if let Some(row) = row_map.map_row(cell.row) {
                    cell.row = row;
                }
            });
        }
    }
    for rs in doc.result_sheets.iter_mut().filter(|rs| rs.analysis.source_sheet_id.as_ref() == Some(target_sheet_id)) {
        if is_delete {
            rs.comparison_cells.retain_mut(|c| {
                let Some(row) = row_map.map_row(c.cell.row) else { return false };
                c.cell.row = row;
                true
            });
        } else {
            rs.comparison_cells.iter_mut().for_each(|c| {
                if let Some(row) = row_map.map_row(c.cell.row) {
                    c.cell.row = row;
                }
            });
        }
    }
}

/// Preselected cell pairs of the factorial results built on `root_sheet_id` or on copies that keep
/// its shape, before an edit.
pub(crate) struct PreselectedCells {
    shape: (usize, usize),
    pairs: Vec<(SheetId, Vec<(usize, usize)>)>,
}

impl PreselectedCells {
    pub(crate) fn capture(doc: &ProjectDocument, root_sheet_id: &SheetId) -> Option<Self> {
        let archetype = &doc.data_sheet(root_sheet_id).filter(|ds| ds.kind() == TableKind::Grouped)?.archetype;
        let shape = (archetype.row_count(), archetype.column_count());
        let pairs: Vec<_> = doc
            .result_sheets
            .iter()
            .filter(|rs| !rs.is_imported() && follows_shape_of(doc, rs, root_sheet_id))
            .filter_map(|rs| match &rs.analysis.kind {
                AnalysisKind::FactorialAnova(spec) if !spec.preselected_pairs.is_empty() => Some((rs.id.clone(), spec.preselected_pairs.clone())),
                _ => None,
            })
            .collect();
        (!pairs.is_empty()).then_some(Self { shape, pairs })
    }

    /// Renumber the pairs for a table that grew or shrank at its end. Pairs already moved by the edit are
    /// left alone. A cell that is gone gets a number that no table has, so the analysis fails instead of
    /// comparing another cell.
    pub(crate) fn follow_size_change(before_edit: Option<Self>, doc: &mut ProjectDocument, root_sheet_id: &SheetId) {
        Self::follow_size_change_impl(before_edit, doc, root_sheet_id, false);
    }

    /// Renumber pairs after `table.importCsv`; when `replaced` is true, two-way `preselected_pairs`
    /// were already remapped by unique column title (`F25`), so only `three_way` row-width changes
    /// are adjusted here.
    pub(crate) fn follow_size_change_after_import(before_edit: Option<Self>, doc: &mut ProjectDocument, root_sheet_id: &SheetId, replaced: bool) {
        Self::follow_size_change_impl(before_edit, doc, root_sheet_id, replaced);
    }

    fn follow_size_change_impl(before_edit: Option<Self>, doc: &mut ProjectDocument, root_sheet_id: &SheetId, only_three_way: bool) {
        let Some(Self { shape, pairs }) = before_edit else {
            return;
        };
        let Some(new_shape) = doc.data_sheet(root_sheet_id).map(|ds| (ds.archetype.row_count(), ds.archetype.column_count())) else {
            return;
        };
        for (id, before) in pairs {
            let Some(AnalysisKind::FactorialAnova(spec)) = doc.result_sheets.iter_mut().find(|rs| rs.id == id).map(|rs| &mut rs.analysis.kind) else {
                continue;
            };
            if only_three_way && !spec.three_way {
                continue;
            }
            let (old_width, new_width) = if spec.three_way { (shape.0, new_shape.0) } else { (shape.1, new_shape.1) };
            if spec.preselected_pairs != before || new_width == old_width {
                continue;
            }
            for cell in spec.preselected_pairs.iter_mut().flat_map(|(a, b)| [a, b]) {
                if let (Some(outer), Some(inner)) = (cell.checked_div(old_width), cell.checked_rem(old_width)) {
                    let moved = outer.checked_mul(new_width).and_then(|base| base.checked_add(inner));
                    *cell = moved.filter(|_| inner < new_width).unwrap_or(MAX_SHEET_CELLS);
                }
            }
        }
    }
}

/// `rs` reads `root_sheet_id` directly or through transformed copies with the same rows.
fn follows_shape_of(doc: &ProjectDocument, rs: &ResultSheet, root_sheet_id: &SheetId) -> bool {
    let mut visited: HashSet<&SheetId> = HashSet::new();
    let mut source = rs.analysis.source_sheet_id.as_ref();
    while let Some(id) = source {
        if id == root_sheet_id {
            return true;
        }
        if !visited.insert(id) {
            return false;
        }
        source = doc
            .result_sheet(id)
            .filter(|parent| !parent.frozen && transform_preserves_row_indices(parent))
            .and_then(|parent| parent.analysis.source_sheet_id.as_ref());
    }
    false
}

fn remap_eliminated_outlier_rows(rs: &mut ResultSheet, sheet_id: &SheetId, row_map: &RowMap) {
    if matches!(row_map, RowMap::Delete { .. }) {
        rs.eliminated_outliers.retain_mut(|outlier| {
            if outlier.sheet_id != *sheet_id {
                return true;
            }
            let Some(new_row) = row_map.map_row(outlier.row) else { return false };
            outlier.row = new_row;
            true
        });
    } else {
        for outlier in rs.eliminated_outliers.iter_mut().filter(|o| o.sheet_id == *sheet_id) {
            if let Some(new_row) = row_map.map_row(outlier.row) {
                outlier.row = new_row;
            }
        }
    }
}

fn remap_grouped_preselected_pairs_for_row_edit(
    preselected_pairs: &mut Vec<(usize, usize)>,
    map_flat: impl Fn(usize) -> Option<usize>,
    is_delete: bool,
    rs_title: &str,
    warnings: &mut Vec<String>,
) {
    if is_delete {
        let before = preselected_pairs.len();
        preselected_pairs.retain_mut(|(a, b)| {
            let (Some(na), Some(nb)) = (map_flat(*a), map_flat(*b)) else {
                return false;
            };
            *a = na;
            *b = nb;
            true
        });
        if preselected_pairs.len() < before {
            warnings.push(format!(
                "Result sheet `{rs_title}`: dropped {} preselected cell pair(s) referencing deleted row(s)",
                before - preselected_pairs.len()
            ));
        }
    } else {
        for (a, b) in preselected_pairs {
            if let Some(na) = map_flat(*a) {
                *a = na;
            }
            if let Some(nb) = map_flat(*b) {
                *b = nb;
            }
        }
    }
}

fn remap_factorial_anova_for_row_edit(
    spec: &mut curvebook_doc::FactorialAnovaSpec,
    curr_cols: usize,
    row_map: &RowMap,
    rs_title: &str,
    warnings: &mut Vec<String>,
) {
    let is_mv = !spec.multifactor_columns.is_empty() || spec.response_column.is_some();
    if is_mv {
        return;
    }
    let old_rows = row_map.old_row_count();
    let new_rows = row_map.new_row_count();
    let is_delete = matches!(row_map, RowMap::Delete { .. });
    if !spec.three_way {
        let radices = [old_rows, curr_cols];
        let target_f = resolve_factorial_multiplicity_target_factor(&spec.multiplicity, spec.control_factor, &radices);
        if target_f == Some(0) {
            remap_multiplicity_indices(&mut spec.multiplicity, |r| row_map.map_row(r), is_delete, rs_title, warnings);
        } else if target_f == Some(1) && spec.control_factor.is_none() && old_rows < 2 && new_rows >= 2 {
            spec.control_factor = Some(1);
        }
        if !spec.preselected_pairs.is_empty() && curr_cols > 0 {
            remap_grouped_preselected_pairs_for_row_edit(
                &mut spec.preselected_pairs,
                |flat| row_map.map_row(flat / curr_cols).and_then(|nr| nr.checked_mul(curr_cols)?.checked_add(flat % curr_cols)),
                is_delete,
                rs_title,
                warnings,
            );
        }
    } else {
        let radices = [2, 2, old_rows];
        let target_f = resolve_factorial_multiplicity_target_factor(&spec.multiplicity, spec.control_factor, &radices);
        if target_f == Some(2) {
            remap_multiplicity_indices(&mut spec.multiplicity, |r| row_map.map_row(r), is_delete, rs_title, warnings);
        }
        if !spec.preselected_pairs.is_empty() && old_rows > 0 {
            remap_grouped_preselected_pairs_for_row_edit(
                &mut spec.preselected_pairs,
                |flat| row_map.map_row(flat % old_rows).and_then(|nr| (flat / old_rows).checked_mul(new_rows)?.checked_add(nr)),
                is_delete,
                rs_title,
                warnings,
            );
        }
    }
}

/// Remap row-indexed analysis settings (`RemoveBaseline::RowRangeMean`, Grouped `FactorialAnova`
/// row multiplicity & `preselected_pairs`, `Contingency::nnt_treatment_row`, `eliminated_outliers`)
/// and graph point overrides / Grouped comparison brackets across direct and row-preserving
/// downstream transform chains (`CB-1640`, `CB-1642`).
pub(crate) fn remap_dependents_for_row_edit(
    doc: &mut ProjectDocument,
    root_sheet_id: &SheetId,
    row_map: &RowMap,
    warnings: &mut Vec<String>,
) -> Result<(), EngineError> {
    validate_row_edit_preserves_analysis_windows(doc, root_sheet_id, row_map)?;
    let Some((root_kind, root_cols)) = doc.resolve_source_data_sheet(root_sheet_id).map(|ds| (ds.kind(), ds.archetype.column_count())) else {
        return Ok(());
    };

    let new_rows = row_map.new_row_count();
    let is_delete = matches!(row_map, RowMap::Delete { .. });
    let mut visited: HashSet<SheetId> = HashSet::from([root_sheet_id.clone()]);
    let mut queue: VecDeque<(SheetId, TableKind, usize)> = VecDeque::from([(root_sheet_id.clone(), root_kind, root_cols)]);

    while let Some((curr_id, curr_kind, curr_cols)) = queue.pop_front() {
        match row_map {
            RowMap::Insert { start_row, count, .. } => shift_point_overrides_on_insert_rows(doc, &curr_id, *start_row, *count),
            RowMap::Permute { inv_perm } => remap_point_overrides_on_permute_rows(doc, &curr_id, inv_perm),
            RowMap::Delete { deleted_rows_sorted, .. } => remap_point_overrides_on_delete_rows(doc, &curr_id, deleted_rows_sorted),
        }
        if curr_kind == TableKind::Grouped {
            remap_compared_cells_for_row_edit(doc, &curr_id, row_map, warnings);
        }

        let mut next_transforms: Vec<(SheetId, TableKind, usize)> = Vec::new();
        let mut transposed_children: Vec<(SheetId, TableKind, super::SourceRemapMeta)> = Vec::new();
        let mut non_preserving_children: Vec<SheetId> = Vec::new();
        for rs in &mut doc.result_sheets {
            if rs.is_imported() {
                continue;
            }
            remap_eliminated_outlier_rows(rs, &curr_id, row_map);
            if rs.analysis.source_sheet_id.as_ref() != Some(&curr_id) {
                continue;
            }
            let rs_title = rs.analysis.effective_title().to_owned();

            match &mut rs.analysis.kind {
                AnalysisKind::Transform(TransformAnalysisSpec::RemoveBaseline { baseline_kind, .. }) => {
                    if let Some(BaselineKind::RowRangeMean { start_row, end_row }) = baseline_kind.as_mut()
                        && let Some((ns, ne)) = row_map.map_contiguous_range(*start_row, *end_row)
                    {
                        *start_row = ns;
                        *end_row = ne;
                    }
                }
                AnalysisKind::FactorialAnova(spec) => {
                    if curr_kind == TableKind::Grouped {
                        remap_factorial_anova_for_row_edit(spec, curr_cols, row_map, &rs_title, warnings);
                    }
                }
                AnalysisKind::Contingency(spec) => {
                    if let Some(r) = spec.nnt_treatment_row {
                        match row_map.map_row(r) {
                            Some(nr) => spec.nnt_treatment_row = Some(nr),
                            None if is_delete => {
                                spec.nnt_treatment_row = None;
                                warnings.push(format!("Result sheet `{rs_title}`: cleared deleted NNT treatment row {r}"));
                            }
                            None => {}
                        }
                    }
                }
                AnalysisKind::Transform(_)
                | AnalysisKind::DescriptiveStats(_)
                | AnalysisKind::TwoGroupComparison(_)
                | AnalysisKind::OneWayAnova(_)
                | AnalysisKind::Ancova(_)
                | AnalysisKind::MultipleRowTTests(_)
                | AnalysisKind::NestedComparison(_)
                | AnalysisKind::BlandAltman(_)
                | AnalysisKind::PassingBablok(_)
                | AnalysisKind::PValueStack(_)
                | AnalysisKind::Survival(_)
                | AnalysisKind::GeneralizedLinearModel(_)
                | AnalysisKind::Multivariate(_)
                | AnalysisKind::Manova(_)
                | AnalysisKind::CompetingRisks(_)
                | AnalysisKind::CochranMantelHaenszel(_)
                | AnalysisKind::NonlinearRegression(_)
                | AnalysisKind::OutlierDetection(_)
                | AnalysisKind::RocCurve(_)
                | AnalysisKind::LinearRegression(_)
                | AnalysisKind::FitSplineLowess(_)
                | AnalysisKind::PowerAnalysis(_)
                | AnalysisKind::SimpleLogisticRegression(_)
                | AnalysisKind::LeveneTest(_)
                | AnalysisKind::AreaUnderCurve(_)
                | AnalysisKind::ImportedSnapshot(_)
                | AnalysisKind::RowStatistics(_)
                | AnalysisKind::FractionOfTotal(_)
                | AnalysisKind::CurveCalculus(_)
                | AnalysisKind::MonteCarloSimulation(_)
                | AnalysisKind::FrequencyDistribution(_) => {}
            }

            // The table of a frozen result keeps its rows, so nothing built on it moves (see `convert/mod.rs`).
            if rs.frozen {
                continue;
            }
            classify_row_edit_child(rs, curr_kind, curr_cols, &mut next_transforms, &mut transposed_children, &mut non_preserving_children);
        }

        remap_transposed_children_for_row_edit(doc, &transposed_children, row_map, new_rows, warnings);

        for (child_id, child_kind, child_cols) in next_transforms {
            if visited.insert(child_id.clone()) {
                queue.push_back((child_id, child_kind, child_cols));
            }
        }
        for child_id in non_preserving_children {
            if sheet_has_downstream_dependents_with_row_state(doc, &child_id) {
                warnings.push(format!(
                    "row-indexed settings or point formatting downstream of `{child_id}` could not be automatically remapped after editing `{root_sheet_id}`"
                ));
            }
        }
    }
    Ok(())
}

fn classify_row_edit_child(
    rs: &ResultSheet,
    curr_kind: TableKind,
    curr_cols: usize,
    next_transforms: &mut Vec<(SheetId, TableKind, usize)>,
    transposed_children: &mut Vec<(SheetId, TableKind, super::SourceRemapMeta)>,
    non_preserving_children: &mut Vec<SheetId>,
) {
    if transform_preserves_row_indices(rs) {
        let (out_kind, out_cols) = result_sheet_output_shape(rs, curr_kind, curr_cols);
        next_transforms.push((rs.id.clone(), out_kind, out_cols));
    } else if matches!(&rs.analysis.kind, AnalysisKind::Transform(TransformAnalysisSpec::Transpose { .. }))
        && let Some(ref az) = rs.analyzable_data
    {
        transposed_children.push((rs.id.clone(), az.kind(), super::SourceRemapMeta::from_data_sheet(az)));
    } else if rs.analyzable_data.is_some() {
        non_preserving_children.push(rs.id.clone());
    }
}

fn remap_transposed_children_for_row_edit(
    doc: &mut ProjectDocument,
    transposed_children: &[(SheetId, TableKind, super::SourceRemapMeta)],
    row_map: &RowMap,
    new_rows: usize,
    warnings: &mut Vec<String>,
) {
    let is_delete = matches!(row_map, RowMap::Delete { .. });
    for (child_id, child_kind, child_meta) in transposed_children {
        let cols = match row_map {
            RowMap::Insert { start_row, count, old_rows } => {
                (0..*old_rows).map(|r| super::ColMapTarget::Exact(if r >= *start_row { r.saturating_add(*count) } else { r })).collect()
            }
            RowMap::Permute { inv_perm } => inv_perm.iter().map(|&new_r| super::ColMapTarget::Exact(new_r)).collect(),
            RowMap::Delete { deleted_rows_sorted, old_rows } => (0..*old_rows)
                .map(|r| match deleted_rows_sorted.binary_search(&r) {
                    Ok(_) => super::ColMapTarget::Unmappable,
                    Err(before) => super::ColMapTarget::Exact(r.saturating_sub(before)),
                })
                .collect(),
        };
        let col_plan = super::ConversionColPlan {
            cols,
            x_injected_at_col0: false,
            preserves_cell_shape: true,
            transposes_row_subcol: false,
            target_table_kind: *child_kind,
            converted_col_count: new_rows,
        };
        if is_delete {
            warnings.extend(super::remap_result_and_graph_dependents_for_delete(doc, child_id, &col_plan, child_meta, None));
        } else {
            warnings.extend(super::remap_result_and_graph_dependents(doc, child_id, &col_plan, child_meta, None));
        }
    }
}
