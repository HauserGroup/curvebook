//! Graph specification series, point override, and multivariate encoding remapping.

use curvebook_doc::{
    AnalysisKind, ColorChannelMapping, DataSheet, FactorialComparisonFamilyMode, GraphSpec, PointStyleOverride, ResultSheet, SheetId,
    SizeChannelMapping, TableKind,
};

use super::super::super::helpers::column_subcolumn_count;
use super::col_plan::{ColMapTarget, ConversionColPlan};

/// Lightweight shape summary of a converted `DataSheet` used to validate `point_overrides`
/// without cloning the underlying cell matrix.
#[derive(Debug, Clone)]
pub(crate) struct ConvertedSheetBounds {
    row_count: usize,
    subcol_counts: Vec<usize>,
}

impl ConvertedSheetBounds {
    pub(super) fn from_data_sheet(ds: &DataSheet) -> Self {
        let cols = ds.archetype.column_count();
        let subcol_counts = (0..cols).map(|c| column_subcolumn_count(&ds.archetype, c)).collect();
        Self { row_count: ds.archetype.row_count(), subcol_counts }
    }

    /// Bounds after columns only moved: each keeps its subcolumn count at its new position. Any other
    /// plan leaves the bounds unchanged.
    pub(super) fn with_moved_columns(mut self, plan: &ConversionColPlan) -> Self {
        if !plan.preserves_cell_shape || plan.transposes_row_subcol || !plan.cols.iter().all(|c| matches!(c, ColMapTarget::Exact(_))) {
            return self;
        }
        let widest = self.subcol_counts.iter().copied().max().unwrap_or(0);
        let mut moved = vec![widest; plan.converted_col_count];
        for (target, &count) in plan.cols.iter().zip(&self.subcol_counts) {
            if let ColMapTarget::Exact(new_col) = target
                && let Some(slot) = moved.get_mut(*new_col)
            {
                *slot = count;
            }
        }
        self.subcol_counts = moved;
        self
    }

    fn subcol_count(&self, col: usize) -> usize {
        self.subcol_counts.get(col).copied().unwrap_or(0)
    }
}

pub(super) fn graph_references_sheet(spec: &GraphSpec, target_sheet_id: &SheetId) -> bool {
    spec.primary_source_sheet_id == *target_sheet_id || spec.series.iter().any(|s| s.source_sheet_id == *target_sheet_id)
}

fn remap_point_override_for_conversion(
    mut ov: PointStyleOverride,
    plan: &ConversionColPlan,
    converted_bounds: Option<&ConvertedSheetBounds>,
    warnings: &mut Vec<String>,
    graph_id: &SheetId,
) -> Vec<PointStyleOverride> {
    let row_ok = |point_index: usize| converted_bounds.is_none_or(|b| point_index < b.row_count);
    let subcol_ok = |series_index: usize, subcol: Option<usize>| match (converted_bounds, subcol) {
        (Some(b), Some(sc)) => sc < b.subcol_count(series_index),
        _ => true,
    };
    match plan.cols.get(ov.series_index) {
        Some(ColMapTarget::Exact(new_col)) if !plan.transposes_row_subcol => {
            ov.series_index = *new_col;
            if row_ok(ov.point_index) && subcol_ok(*new_col, ov.subcol) {
                vec![ov]
            } else {
                warnings.push(format!(
                    "Graph `{graph_id}` dropped out-of-bounds point override ({}, {}) after conversion",
                    ov.series_index, ov.point_index
                ));
                Vec::new()
            }
        }
        Some(ColMapTarget::Exact(new_col)) => {
            if ov.point_index != 0 {
                warnings.push(format!("Graph `{graph_id}` dropped point override on out-of-range row {} after conversion", ov.point_index));
                return Vec::new();
            }
            if let Some(sc) = ov.subcol {
                ov.series_index = *new_col;
                ov.point_index = sc;
                ov.subcol = None;
                if row_ok(ov.point_index) && subcol_ok(*new_col, ov.subcol) { vec![ov] } else { Vec::new() }
            } else if let Some(b) = converted_bounds {
                (0..b.row_count)
                    .map(|dst_r| {
                        let mut cloned = ov.clone();
                        cloned.series_index = *new_col;
                        cloned.point_index = dst_r;
                        cloned.subcol = None;
                        cloned
                    })
                    .collect()
            } else {
                ov.series_index = *new_col;
                ov.subcol = None;
                vec![ov]
            }
        }
        Some(ColMapTarget::Expanded(cols)) if !plan.transposes_row_subcol && !cols.is_empty() => {
            if let Some(sc) = ov.subcol {
                let Some(&new_col) = cols.get(sc) else {
                    warnings
                        .push(format!("Graph `{graph_id}` dropped point override with out-of-range subcolumn {sc} on column {}", ov.series_index));
                    return Vec::new();
                };
                ov.series_index = new_col;
                ov.subcol = None;
                if row_ok(ov.point_index) && subcol_ok(new_col, ov.subcol) { vec![ov] } else { Vec::new() }
            } else if row_ok(ov.point_index) {
                cols.iter()
                    .filter_map(|&new_col| {
                        let mut cloned = ov.clone();
                        cloned.series_index = new_col;
                        cloned.subcol = None;
                        subcol_ok(new_col, None).then_some(cloned)
                    })
                    .collect()
            } else {
                Vec::new()
            }
        }
        Some(ColMapTarget::Expanded(cols)) if !cols.is_empty() => {
            let Some(&new_col) = cols.get(ov.point_index) else {
                warnings.push(format!(
                    "Graph `{graph_id}` dropped point override with out-of-range row {} on transposed column {}",
                    ov.point_index, ov.series_index
                ));
                return Vec::new();
            };
            if let Some(sc) = ov.subcol {
                ov.series_index = new_col;
                ov.point_index = sc;
                ov.subcol = None;
                if row_ok(ov.point_index) && subcol_ok(new_col, None) { vec![ov] } else { Vec::new() }
            } else if let Some(b) = converted_bounds {
                (0..b.row_count)
                    .map(|dst_r| {
                        let mut cloned = ov.clone();
                        cloned.series_index = new_col;
                        cloned.point_index = dst_r;
                        cloned.subcol = None;
                        cloned
                    })
                    .collect()
            } else {
                ov.series_index = new_col;
                ov.subcol = None;
                vec![ov]
            }
        }
        _ => {
            warnings.push(format!("Graph `{graph_id}` dropped point override for unmappable column {}", ov.series_index));
            Vec::new()
        }
    }
}

struct SeriesOverrideRemap {
    prev_sheet_id: SheetId,
    prev_ds_idx: usize,
    target_slots: Vec<usize>,
}

fn remap_graph_point_overrides_for_conversion(
    spec: &mut GraphSpec,
    target_sheet_id: &SheetId,
    series_remaps: &[SeriesOverrideRemap],
    plan: &ConversionColPlan,
    converted_bounds: Option<&ConvertedSheetBounds>,
    warnings: &mut Vec<String>,
    graph_id: &SheetId,
) {
    let mut kept_overrides = Vec::with_capacity(spec.point_overrides.len());
    for mut ov in std::mem::take(&mut spec.point_overrides) {
        if !series_remaps.is_empty() {
            let old_slot = ov.series_index;
            let Some(entry) = series_remaps.get(old_slot) else {
                warnings.push(format!("Graph `{graph_id}` dropped orphaned point override on series {old_slot}"));
                continue;
            };
            if entry.prev_sheet_id != *target_sheet_id {
                if let Some(&new_slot) = entry.target_slots.first() {
                    ov.series_index = new_slot;
                    kept_overrides.push(ov);
                }
                continue;
            }
            if entry.target_slots.is_empty() {
                warnings.push(format!("Graph `{graph_id}` dropped point override for removed series {old_slot}"));
                continue;
            }
            ov.series_index = entry.prev_ds_idx;
            for mut mapped in remap_point_override_for_conversion(ov, plan, converted_bounds, warnings, graph_id) {
                if let Some(&new_slot) =
                    entry.target_slots.iter().find(|&&slot| spec.series.get(slot).is_some_and(|s| s.data_set_index == mapped.series_index))
                {
                    mapped.series_index = new_slot;
                    kept_overrides.push(mapped);
                }
            }
        } else if spec.primary_source_sheet_id != *target_sheet_id {
            kept_overrides.push(ov);
        } else {
            kept_overrides.extend(remap_point_override_for_conversion(ov, plan, converted_bounds, warnings, graph_id));
        }
    }
    spec.point_overrides = kept_overrides;
}

fn map_grouped_comparison_index(
    idx: usize,
    plan: &ConversionColPlan,
    result_sheet: Option<&ResultSheet>,
    source_row_count: Option<usize>,
    role: &str,
) -> Result<usize, String> {
    let old_cols = plan.cols.len();
    let new_cols = plan.converted_col_count;
    let map_flat_cell = || -> Result<usize, String> {
        if old_cols == 0 {
            return Err(format!("{role} (cell {idx}) cannot be mapped with zero columns"));
        }
        let row = idx / old_cols;
        let col = idx % old_cols;
        let mapped_col = plan.map_one(col, role)?;
        row.checked_mul(new_cols)
            .and_then(|base| base.checked_add(mapped_col))
            .ok_or_else(|| format!("{role} (cell {idx}) overflowed remapped flat index"))
    };
    match result_sheet.map(|rs| &rs.analysis.kind) {
        Some(AnalysisKind::FactorialAnova(fac)) if fac.multifactor_columns.is_empty() && fac.response_column.is_none() => {
            if fac.three_way {
                Ok(idx)
            } else if fac.comparison_family_mode == FactorialComparisonFamilyMode::Standard {
                if let Some(old_rows) = source_row_count {
                    if idx < old_rows {
                        Ok(idx)
                    } else if idx < old_rows.saturating_add(old_cols) {
                        let col = idx.saturating_sub(old_rows);
                        let mapped_col = plan.map_one(col, role)?;
                        old_rows.checked_add(mapped_col).ok_or_else(|| format!("{role} index overflow"))
                    } else if old_cols == new_cols {
                        Ok(idx)
                    } else {
                        Err(format!("{role} (simple-effects group {idx}) cannot be mapped after Grouped column count changed"))
                    }
                } else {
                    map_flat_cell()
                }
            } else {
                map_flat_cell()
            }
        }
        None => map_flat_cell(),
        Some(_) => plan.map_one(idx, role),
    }
}

/// New group numbers of a compared pair of result `rs`.
pub(super) fn map_comparison_groups(
    (a, b): (usize, usize),
    plan: &ConversionColPlan,
    rs: Option<&ResultSheet>,
    source_row_count: Option<usize>,
) -> Result<(usize, usize), String> {
    if plan.target_table_kind == TableKind::MultipleVariables
        && rs.is_some_and(|r| {
            !r.analysis.level_numbering.is_empty()
                || matches!(
                    &r.analysis.kind,
                    AnalysisKind::FactorialAnova(_)
                        | AnalysisKind::Ancova(_)
                        | AnalysisKind::Survival(curvebook_doc::SurvivalAnalysisSpec::KaplanMeier { .. })
                        | AnalysisKind::CompetingRisks(_)
                )
                || matches!(&r.analysis.kind, AnalysisKind::TwoGroupComparison(tg) if tg.mv_group_column.is_some())
        })
    {
        return Ok((a, b));
    }
    let map = |group: usize, role: &str| {
        if plan.target_table_kind == TableKind::Grouped {
            map_grouped_comparison_index(group, plan, rs, source_row_count, role)
        } else {
            plan.map_one(group, role)
        }
    };
    Ok((map(a, "graph comparison group_a")?, map(b, "graph comparison group_b")?))
}

fn remap_graph_comparisons_and_equations_for_conversion(
    spec: &mut GraphSpec,
    plan: &ConversionColPlan,
    ctx: &GraphRemapContext<'_>,
    warnings: &mut Vec<String>,
    graph_id: &SheetId,
) {
    if !plan.keeps_comparison_brackets() {
        return;
    }

    let mut kept_comparisons = Vec::with_capacity(spec.comparisons.len());
    for mut cmp in std::mem::take(&mut spec.comparisons) {
        if let Some(cells) = cmp.cells.as_mut() {
            let moved = cells.iter_mut().try_for_each(|c| {
                c.column = plan.map_one(c.column, "graph comparison cell")?;
                Ok::<(), String>(())
            });
            match moved {
                Ok(()) => kept_comparisons.push(cmp),
                Err(reason) => warnings.push(format!("Graph `{graph_id}` dropped comparison bracket: {reason}")),
            }
            continue;
        }
        let rs = ctx.result_sheets.iter().find(|r| r.id == cmp.result_sheet_id);
        match map_comparison_groups((cmp.group_a, cmp.group_b), plan, rs, ctx.source_row_count) {
            Ok(groups) => {
                (cmp.group_a, cmp.group_b) = groups;
                kept_comparisons.push(cmp);
            }
            Err(reason) => {
                warnings.push(format!("Graph `{graph_id}` dropped comparison bracket: {reason}"));
            }
        }
    }
    spec.comparisons = kept_comparisons;

    let mut kept_annotations = Vec::with_capacity(spec.annotations.len());
    for mut ann in std::mem::take(&mut spec.annotations) {
        if let curvebook_doc::GraphAnnotation::ModelEquation { ref result_sheet_id, ref mut data_set_index, .. } = ann {
            let curve_indexed = plan.target_table_kind == TableKind::MultipleVariables
                && ctx.result_sheets.iter().find(|r| r.id == *result_sheet_id).is_some_and(|r| {
                    matches!(
                        &r.analysis.kind,
                        AnalysisKind::NonlinearRegression(nl)
                            if !nl.mv_group_columns.is_empty() || nl.mv_y_columns.len() > 1 || nl.plot_distribution.is_some()
                    )
                });
            if curve_indexed {
                kept_annotations.push(ann);
                continue;
            }
            match plan.map_one(*data_set_index, "graph model equation data_set_index") {
                Ok(mapped) => {
                    *data_set_index = mapped;
                    kept_annotations.push(ann);
                }
                Err(reason) => {
                    warnings.push(format!("Graph `{graph_id}` dropped model equation annotation: {reason}"));
                }
            }
        } else {
            kept_annotations.push(ann);
        }
    }
    spec.annotations = kept_annotations;
}

pub(crate) struct GraphRemapContext<'a> {
    pub converted_bounds: Option<&'a ConvertedSheetBounds>,
    pub result_sheets: &'a [ResultSheet],
    pub source_row_count: Option<usize>,
}

pub(crate) fn remap_graph_spec_for_conversion(
    spec: &mut GraphSpec,
    target_sheet_id: &SheetId,
    plan: &ConversionColPlan,
    ctx: &GraphRemapContext<'_>,
    warnings: &mut Vec<String>,
    graph_id: &SheetId,
) {
    let GraphRemapContext { converted_bounds, .. } = *ctx;
    let has_overrides = !spec.point_overrides.is_empty();
    let mut kept_series = Vec::with_capacity(spec.series.len());
    let mut series_remaps: Vec<SeriesOverrideRemap> = if has_overrides { Vec::with_capacity(spec.series.len()) } else { Vec::new() };
    for mut s in std::mem::take(&mut spec.series) {
        let prev_sheet_id = if has_overrides { Some(s.source_sheet_id.clone()) } else { None };
        let prev_ds_idx = s.data_set_index;
        let target_slots = if s.source_sheet_id == *target_sheet_id {
            match plan.cols.get(s.data_set_index) {
                Some(ColMapTarget::Exact(new_col)) => {
                    let slot = kept_series.len();
                    s.data_set_index = *new_col;
                    kept_series.push(s);
                    if has_overrides { vec![slot] } else { Vec::new() }
                }
                Some(ColMapTarget::Expanded(cols)) if !cols.is_empty() => {
                    let mut slots = if has_overrides { Vec::with_capacity(cols.len()) } else { Vec::new() };
                    for &new_col in cols {
                        let slot = kept_series.len();
                        let mut expanded = s.clone();
                        expanded.data_set_index = new_col;
                        kept_series.push(expanded);
                        if has_overrides {
                            slots.push(slot);
                        }
                    }
                    slots
                }
                _ => {
                    let reason = plan
                        .map_one(s.data_set_index, "graph series")
                        .err()
                        .unwrap_or_else(|| format!("column {} has no target after conversion", s.data_set_index));
                    warnings.push(format!("Graph `{graph_id}` dropped series binding: {reason}"));
                    Vec::new()
                }
            }
        } else {
            let slot = kept_series.len();
            kept_series.push(s);
            if has_overrides { vec![slot] } else { Vec::new() }
        };
        if let Some(prev_sheet_id) = prev_sheet_id {
            series_remaps.push(SeriesOverrideRemap { prev_sheet_id, prev_ds_idx, target_slots });
        }
    }
    spec.series = kept_series;

    if has_overrides {
        remap_graph_point_overrides_for_conversion(spec, target_sheet_id, &series_remaps, plan, converted_bounds, warnings, graph_id);
    }

    if spec.primary_source_sheet_id == *target_sheet_id {
        remap_graph_comparisons_and_equations_for_conversion(spec, plan, ctx, warnings, graph_id);
    }

    if spec.primary_source_sheet_id == *target_sheet_id
        && let Some(mv) = &mut spec.multivariate
    {
        let mut clear_multivariate = false;
        match plan.map_one(mv.x_column, "graph multivariate x_column") {
            Ok(xc) => mv.x_column = xc,
            Err(reason) => {
                warnings.push(format!("Graph `{graph_id}` cleared multivariate encoding: {reason}"));
                clear_multivariate = true;
            }
        }
        if !clear_multivariate {
            match plan.map_one(mv.y_column, "graph multivariate y_column") {
                Ok(yc) => mv.y_column = yc,
                Err(reason) => {
                    warnings.push(format!("Graph `{graph_id}` cleared multivariate encoding: {reason}"));
                    clear_multivariate = true;
                }
            }
        }
        if clear_multivariate {
            spec.multivariate = None;
            return;
        }
        if let Some(lc) = mv.label_column {
            match plan.map_one(lc, "graph multivariate label_column") {
                Ok(nlc) => mv.label_column = Some(nlc),
                Err(reason) => {
                    warnings.push(format!("Graph `{graph_id}` cleared multivariate label_column: {reason}"));
                    mv.label_column = None;
                }
            }
        }
        match &mut mv.color {
            ColorChannelMapping::Categorical { column, .. } | ColorChannelMapping::Continuous { column, .. } => {
                match plan.map_one(*column, "graph multivariate color column") {
                    Ok(nc) => *column = nc,
                    Err(reason) => {
                        warnings.push(format!("Graph `{graph_id}` reset multivariate color channel to constant: {reason}"));
                        mv.color = ColorChannelMapping::Constant(
                            curvebook_palette::PaletteId::OkabeIto.swatches().first().copied().unwrap_or(curvebook_palette::Rgba8::BLACK),
                        );
                    }
                }
            }
            ColorChannelMapping::Constant(_) => {}
        }
        if let SizeChannelMapping::Variable { column, .. } = &mut mv.size {
            match plan.map_one(*column, "graph multivariate size column") {
                Ok(nc) => *column = nc,
                Err(reason) => {
                    warnings.push(format!("Graph `{graph_id}` reset multivariate size channel to constant: {reason}"));
                    mv.size = SizeChannelMapping::Constant { radius_pt: 5.0 };
                }
            }
        }
    }
}

/// Keep `GraphAnnotation::EmbeddedResultTable::selected_rows` pointing at the same named rows
/// when an upstream result tab regenerates with shifted or reordered rows (`F39`).
pub(crate) fn remap_embedded_result_table_rows(
    doc: &mut curvebook_doc::ProjectDocument,
    result_sheet_id: &SheetId,
    old_tabs: &[curvebook_doc::ResultTab],
    new_tabs: &[curvebook_doc::ResultTab],
) {
    fn find_tab<'a>(tabs: &'a [curvebook_doc::ResultTab], tab_id: Option<&str>) -> Option<&'a curvebook_doc::ResultTab> {
        match tab_id {
            Some(id) => tabs.iter().find(|t| t.id == id),
            None => tabs.first(),
        }
    }
    for gs in &mut doc.graph_sheets {
        for ann in &mut gs.spec.annotations {
            let curvebook_doc::GraphAnnotation::EmbeddedResultTable { result_sheet_id: ann_res, tab_id, selected_rows: Some(rows), .. } = ann else {
                continue;
            };
            if ann_res != result_sheet_id || rows.is_empty() {
                continue;
            }
            let (Some(old_tab), Some(new_tab)) = (find_tab(old_tabs, tab_id.as_deref()), find_tab(new_tabs, tab_id.as_deref())) else {
                continue;
            };
            if old_tab.row_labels == new_tab.row_labels {
                continue;
            }
            let mut mapped = Vec::with_capacity(rows.len());
            let mut all_unique_and_matched = true;
            for &r in rows.iter() {
                let Some(lbl) = old_tab.row_labels.get(r).map(|s| s.trim()).filter(|s| !s.is_empty()) else {
                    all_unique_and_matched = false;
                    break;
                };
                if old_tab.row_labels.iter().filter(|s| s.trim() == lbl).count() != 1 {
                    all_unique_and_matched = false;
                    break;
                }
                let matches: Vec<usize> = new_tab.row_labels.iter().enumerate().filter(|(_, s)| s.trim() == lbl).map(|(i, _)| i).collect();
                if let [new_r] = matches.as_slice() {
                    mapped.push(*new_r);
                } else {
                    all_unique_and_matched = false;
                    break;
                }
            }
            if all_unique_and_matched {
                *rows = mapped;
            }
        }
    }
}
