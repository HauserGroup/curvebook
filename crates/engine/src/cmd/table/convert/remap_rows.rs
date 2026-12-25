//! Shared row-edit and categorical-level-order remapping for dependent analyses and graphs
//! (`CB-1640`, `CB-1642`, `CB-1643`).

use std::collections::{HashSet, VecDeque};

use curvebook_doc::{
    AnalysisKind, BaselineKind, ErrorCode, FactorialComparisonFamilyMode, MultiplicityMethod, MultiplicitySpec, ProjectDocument, ResultSheet,
    SheetId, SurvivalAnalysisSpec, TableKind, TransformAnalysisSpec,
};

use crate::EngineError;
use crate::cmd::helpers::{remap_point_overrides_on_permute_rows, shift_point_overrides_on_insert_rows};

/// Mapping of zero-based row indices across a structural row edit (`table.insertRows`,
/// `table.sortRows`, or `PlacementMode::InsertRows` paste/import).
#[derive(Debug, Clone)]
pub(crate) enum RowMap {
    Insert { start_row: usize, count: usize, old_rows: usize },
    Permute { inv_perm: Vec<usize> },
}

impl RowMap {
    pub(crate) const fn old_row_count(&self) -> usize {
        match self {
            Self::Insert { old_rows, .. } => *old_rows,
            Self::Permute { inv_perm } => inv_perm.len(),
        }
    }

    pub(crate) const fn new_row_count(&self) -> usize {
        match self {
            Self::Insert { count, old_rows, .. } => old_rows.saturating_add(*count),
            Self::Permute { inv_perm } => inv_perm.len(),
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

fn remap_multiplicity_indices(mult: &mut MultiplicitySpec, map_idx: impl Fn(usize) -> Option<usize>) {
    if let MultiplicityMethod::Dunnett { control_column } = &mut mult.method
        && let Some(mapped) = map_idx(*control_column)
    {
        *control_column = mapped;
    }
    if let Some(ref mut ctrl) = mult.control_column
        && let Some(mapped) = map_idx(*ctrl)
    {
        *ctrl = mapped;
    }
    if let Some(ref mut pairs) = mult.selected_pairs {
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

fn unflatten_mixed_radix(radices: &[usize], mut flat: usize) -> Option<Vec<usize>> {
    let total: usize = radices.iter().try_fold(1_usize, |acc, &r| acc.checked_mul(r))?;
    if flat >= total {
        return None;
    }
    let mut coords = vec![0_usize; radices.len()];
    for pos in (0..radices.len()).rev() {
        let r = *radices.get(pos)?;
        if r == 0 {
            return None;
        }
        if let Some(slot) = coords.get_mut(pos) {
            *slot = flat % r;
        }
        flat /= r;
    }
    Some(coords)
}

fn flatten_mixed_radix(radices: &[usize], coords: &[usize]) -> Option<usize> {
    if radices.len() != coords.len() {
        return None;
    }
    radices.iter().zip(coords).try_fold(0_usize, |acc, (&r, &c)| if c < r { acc.checked_mul(r)?.checked_add(c) } else { None })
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

fn remap_grouped_graph_comparisons_for_row_edit(doc: &mut ProjectDocument, target_sheet_id: &SheetId, col_count: usize, row_map: &RowMap) {
    let old_rows = row_map.old_row_count();
    let new_rows = row_map.new_row_count();
    if col_count == 0 {
        return;
    }
    let factorial_modes: Vec<(SheetId, bool, FactorialComparisonFamilyMode)> = doc
        .result_sheets
        .iter()
        .filter_map(|rs| match &rs.analysis.kind {
            AnalysisKind::FactorialAnova(fac) if fac.multifactor_columns.is_empty() && fac.response_column.is_none() => {
                Some((rs.id.clone(), fac.three_way, fac.comparison_family_mode))
            }
            _ => None,
        })
        .collect();

    for gs in &mut doc.graph_sheets {
        if gs.spec.primary_source_sheet_id != *target_sheet_id || gs.spec.comparisons.is_empty() {
            continue;
        }
        for cmp in &mut gs.spec.comparisons {
            let Some(&(_, three_way, mode)) = factorial_modes.iter().find(|(rid, _, _)| *rid == cmp.result_sheet_id) else {
                continue;
            };
            let map_idx = |idx: usize| -> Option<usize> {
                if three_way {
                    if old_rows == 0 {
                        return None;
                    }
                    if mode == FactorialComparisonFamilyMode::Standard {
                        return Some(idx);
                    }
                    let ab = idx / old_rows;
                    let row = idx % old_rows;
                    let new_row = row_map.map_row(row)?;
                    ab.checked_mul(new_rows)?.checked_add(new_row)
                } else if mode == FactorialComparisonFamilyMode::Standard {
                    if idx < old_rows {
                        row_map.map_row(idx)
                    } else if idx < old_rows.saturating_add(col_count) {
                        new_rows.checked_add(idx.saturating_sub(old_rows))
                    } else {
                        Some(idx)
                    }
                } else {
                    let row = idx / col_count;
                    let col = idx % col_count;
                    let new_row = row_map.map_row(row)?;
                    new_row.checked_mul(col_count)?.checked_add(col)
                }
            };
            if let (Some(na), Some(nb)) = (map_idx(cmp.group_a), map_idx(cmp.group_b)) {
                cmp.group_a = na;
                cmp.group_b = nb;
            }
        }
    }
}

fn remap_eliminated_outlier_rows(rs: &mut ResultSheet, sheet_id: &SheetId, row_map: &RowMap) {
    for outlier in rs.eliminated_outliers.iter_mut().filter(|o| o.sheet_id == *sheet_id) {
        if let Some(new_row) = row_map.map_row(outlier.row) {
            outlier.row = new_row;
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
    let Some((root_kind, root_cols)) = doc.data_sheet(root_sheet_id).map(|ds| (ds.kind(), ds.archetype.column_count())) else {
        return Ok(());
    };

    let old_rows = row_map.old_row_count();
    let new_rows = row_map.new_row_count();
    let mut visited: HashSet<SheetId> = HashSet::from([root_sheet_id.clone()]);
    let mut queue: VecDeque<(SheetId, TableKind, usize)> = VecDeque::from([(root_sheet_id.clone(), root_kind, root_cols)]);

    while let Some((curr_id, curr_kind, curr_cols)) = queue.pop_front() {
        match row_map {
            RowMap::Insert { start_row, count, .. } => shift_point_overrides_on_insert_rows(doc, &curr_id, *start_row, *count),
            RowMap::Permute { inv_perm } => remap_point_overrides_on_permute_rows(doc, &curr_id, inv_perm),
        }
        if curr_kind == TableKind::Grouped {
            remap_grouped_graph_comparisons_for_row_edit(doc, &curr_id, curr_cols, row_map);
        }

        let mut next_transforms: Vec<(SheetId, TableKind, usize)> = Vec::new();
        let mut non_preserving_children: Vec<SheetId> = Vec::new();
        for rs in &mut doc.result_sheets {
            if rs.is_imported() {
                continue;
            }
            remap_eliminated_outlier_rows(rs, &curr_id, row_map);
            if rs.analysis.source_sheet_id.as_ref() != Some(&curr_id) {
                continue;
            }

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
                    let is_mv = !spec.multifactor_columns.is_empty() || spec.response_column.is_some();
                    if !is_mv && curr_kind == TableKind::Grouped {
                        if !spec.three_way {
                            let radices = [old_rows, curr_cols];
                            let target_f = resolve_factorial_multiplicity_target_factor(&spec.multiplicity, spec.control_factor, &radices);
                            if target_f == Some(0) {
                                remap_multiplicity_indices(&mut spec.multiplicity, |r| row_map.map_row(r));
                            } else if target_f == Some(1) && spec.control_factor.is_none() && old_rows < 2 && new_rows >= 2 {
                                spec.control_factor = Some(1);
                            }
                            if !spec.preselected_pairs.is_empty() && curr_cols > 0 {
                                for (a, b) in &mut spec.preselected_pairs {
                                    if let Some(na) =
                                        row_map.map_row(*a / curr_cols).and_then(|nr| nr.checked_mul(curr_cols)?.checked_add(*a % curr_cols))
                                    {
                                        *a = na;
                                    }
                                    if let Some(nb) =
                                        row_map.map_row(*b / curr_cols).and_then(|nr| nr.checked_mul(curr_cols)?.checked_add(*b % curr_cols))
                                    {
                                        *b = nb;
                                    }
                                }
                            }
                        } else {
                            let radices = [2, 2, old_rows];
                            let target_f = resolve_factorial_multiplicity_target_factor(&spec.multiplicity, spec.control_factor, &radices);
                            if target_f == Some(2) {
                                remap_multiplicity_indices(&mut spec.multiplicity, |r| row_map.map_row(r));
                            }
                            if !spec.preselected_pairs.is_empty() && old_rows > 0 {
                                for (a, b) in &mut spec.preselected_pairs {
                                    if let Some(na) =
                                        row_map.map_row(*a % old_rows).and_then(|nr| (*a / old_rows).checked_mul(new_rows)?.checked_add(nr))
                                    {
                                        *a = na;
                                    }
                                    if let Some(nb) =
                                        row_map.map_row(*b % old_rows).and_then(|nr| (*b / old_rows).checked_mul(new_rows)?.checked_add(nr))
                                    {
                                        *b = nb;
                                    }
                                }
                            }
                        }
                    }
                }
                AnalysisKind::Contingency(spec) => {
                    if let Some(ref mut r) = spec.nnt_treatment_row
                        && let Some(nr) = row_map.map_row(*r)
                    {
                        *r = nr;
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
            if transform_preserves_row_indices(rs) {
                let (out_kind, out_cols) = result_sheet_output_shape(rs, curr_kind, curr_cols);
                next_transforms.push((rs.id.clone(), out_kind, out_cols));
            } else if rs.analyzable_data.is_some() {
                non_preserving_children.push(rs.id.clone());
            }
        }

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

/// Remap categorical level indices stored in dependent MultipleVariables analyses (`FactorialAnova`
/// multiplicity & `preselected_pairs`, `Ancova` multiplicity, `KaplanMeier` multiplicity) after
/// `table.setCategoricalOrder` reorders `col_idx`'s levels from `old_levels` to `new_levels`
/// (`CB-1643`).
pub(crate) fn remap_mv_categorical_level_order_dependents(
    doc: &mut ProjectDocument,
    sheet_id: &SheetId,
    col_idx: usize,
    old_levels: &[String],
    new_levels: &[String],
    col_level_counts_before: &[usize],
) {
    if old_levels == new_levels || old_levels.is_empty() {
        return;
    }
    let level_map: Vec<Option<usize>> = old_levels.iter().map(|lbl| new_levels.iter().position(|n| n == lbl)).collect();
    let map_lvl = |old_idx: usize| -> Option<usize> { level_map.get(old_idx).copied().flatten() };

    for rs in &mut doc.result_sheets {
        if rs.is_imported() || rs.analysis.source_sheet_id.as_ref() != Some(sheet_id) {
            continue;
        }
        match &mut rs.analysis.kind {
            AnalysisKind::FactorialAnova(spec) => {
                let Some(factor_pos) = spec.multifactor_columns.iter().position(|&c| c == col_idx) else {
                    continue;
                };
                let old_radices: Vec<usize> = spec
                    .multifactor_columns
                    .iter()
                    .map(|&c| if c == col_idx { old_levels.len() } else { col_level_counts_before.get(c).copied().unwrap_or(0) })
                    .collect();
                let mut new_radices = old_radices.clone();
                if let Some(slot) = new_radices.get_mut(factor_pos) {
                    *slot = new_levels.len();
                }
                let target_f = resolve_factorial_multiplicity_target_factor(&spec.multiplicity, spec.control_factor, &old_radices);
                if target_f == Some(factor_pos) {
                    remap_multiplicity_indices(&mut spec.multiplicity, map_lvl);
                }
                if !spec.preselected_pairs.is_empty() {
                    let remap_flat = |flat: usize| -> Option<usize> {
                        let mut coords = unflatten_mixed_radix(&old_radices, flat)?;
                        let cur = *coords.get(factor_pos)?;
                        let mapped = map_lvl(cur)?;
                        if let Some(slot) = coords.get_mut(factor_pos) {
                            *slot = mapped;
                        }
                        flatten_mixed_radix(&new_radices, &coords)
                    };
                    for (a, b) in &mut spec.preselected_pairs {
                        if let (Some(na), Some(nb)) = (remap_flat(*a), remap_flat(*b)) {
                            *a = na;
                            *b = nb;
                        }
                    }
                }
            }
            AnalysisKind::Ancova(spec) => {
                if spec.group_column == col_idx {
                    remap_multiplicity_indices(&mut spec.multiplicity, map_lvl);
                }
            }
            AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier { mv_group_column, multiplicity, .. }) if *mv_group_column == Some(col_idx) => {
                remap_multiplicity_indices(multiplicity, map_lvl);
            }
            _ => {}
        }
    }
}
