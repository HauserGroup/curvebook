//! Graph specification series, point override, and multivariate encoding remapping.

use curvebook_doc::{
    AnalysisKind, ColorChannelMapping, DataSheet, FactorialComparisonFamilyMode, GraphSpec, LayoutItem, PointStyleOverride, ProjectDocument,
    ResultSheet, SheetId, SizeChannelMapping, TableArchetype, TableKind,
};

use super::super::super::helpers::column_subcolumn_count;
use super::col_plan::{ColMapTarget, ConversionColPlan};
use super::remap_analysis::SourceRemapMeta;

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

/// Whether `spec` references `target_sheet_id` directly or via a comparison bracket or
/// `ModelEquation` bound to a result sheet whose `source_sheet_id == target_sheet_id` (`F8`).
pub(crate) fn graph_references_sheet_or_results(spec: &GraphSpec, target_sheet_id: &SheetId, result_sheets: &[ResultSheet]) -> bool {
    if graph_references_sheet(spec, target_sheet_id) {
        return true;
    }
    let result_matches = |res_id: &SheetId| {
        result_sheets.iter().find(|r| r.id == *res_id).is_some_and(|r| r.analysis.source_sheet_id.as_ref() == Some(target_sheet_id))
    };
    spec.comparisons.iter().any(|c| result_matches(&c.result_sheet_id))
        || spec
            .annotations
            .iter()
            .any(|ann| matches!(ann, curvebook_doc::GraphAnnotation::ModelEquation { result_sheet_id, .. } if result_matches(result_sheet_id)))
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

fn map_exact_col_only(plan: &ConversionColPlan, col: usize, role: &str) -> Result<usize, String> {
    match plan.cols.get(col) {
        Some(ColMapTarget::Exact(new_c)) => Ok(*new_c),
        Some(ColMapTarget::Expanded(_)) => Err(format!("{role} (col {col}) split across multiple columns after conversion")),
        Some(ColMapTarget::MovedToX) => Err(format!("{role} (col {col}) moved into X column")),
        Some(ColMapTarget::Unmappable) | None => Err(format!("{role} (col {col}) cannot be mapped after conversion")),
    }
}

fn remap_graph_comparisons_and_equations_for_conversion(
    spec: &mut GraphSpec,
    target_sheet_id: &SheetId,
    plan: &ConversionColPlan,
    ctx: &GraphRemapContext<'_>,
    warnings: &mut Vec<String>,
    graph_id: &SheetId,
) {
    let keeps_brackets = plan.keeps_comparison_brackets();
    let all_unmappable = plan.all_unmappable();
    let primary_matches = spec.primary_source_sheet_id == *target_sheet_id;
    let belongs_to_target = |res_id: &SheetId| -> (bool, Option<&ResultSheet>) {
        let rs = ctx.result_sheets.iter().find(|r| r.id == *res_id);
        let belongs = rs.map_or(primary_matches, |r| r.analysis.source_sheet_id.as_ref() == Some(target_sheet_id));
        (belongs, rs)
    };

    let mut kept_comparisons = Vec::with_capacity(spec.comparisons.len());
    for mut cmp in std::mem::take(&mut spec.comparisons) {
        let (belongs, rs) = belongs_to_target(&cmp.result_sheet_id);
        if !belongs {
            kept_comparisons.push(cmp);
            continue;
        }
        if !keeps_brackets {
            if all_unmappable {
                if plan.drop_stale_annotations_on_unmappable {
                    warnings
                        .push(format!("Graph `{graph_id}` dropped comparison bracket because `{target_sheet_id}` changed table shape or archetype"));
                } else {
                    kept_comparisons.push(cmp);
                }
                continue;
            }
            if rs.is_some_and(|r| {
                r.frozen
                    || matches!(r.status, curvebook_doc::ResultStatus::Failed { .. })
                    || !r.analysis.kind.is_compatible_with(plan.target_table_kind)
            }) {
                kept_comparisons.push(cmp);
                continue;
            }
            if let Some(cells) = cmp.cells.as_mut() {
                let moved = cells.iter_mut().try_for_each(|c| {
                    c.column = map_exact_col_only(plan, c.column, "graph comparison cell")?;
                    Ok::<(), String>(())
                });
                match moved {
                    Ok(()) => kept_comparisons.push(cmp),
                    Err(reason) => warnings.push(format!("Graph `{graph_id}` dropped comparison bracket: {reason}")),
                }
                continue;
            }
            match (
                map_exact_col_only(plan, cmp.group_a, "graph comparison group_a"),
                map_exact_col_only(plan, cmp.group_b, "graph comparison group_b"),
            ) {
                (Ok(ga), Ok(gb)) => {
                    cmp.group_a = ga;
                    cmp.group_b = gb;
                    kept_comparisons.push(cmp);
                }
                (Err(reason), _) | (_, Err(reason)) => {
                    warnings.push(format!("Graph `{graph_id}` dropped comparison bracket: {reason}"));
                }
            }
            continue;
        }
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
            let (belongs, rs) = belongs_to_target(result_sheet_id);
            if !belongs {
                kept_annotations.push(ann);
                continue;
            }
            let curve_indexed = plan.target_table_kind == TableKind::MultipleVariables
                && rs.is_some_and(|r| {
                    matches!(
                        &r.analysis.kind,
                        AnalysisKind::NonlinearRegression(nl)
                            if !nl.mv_group_columns.is_empty()
                                || !nl.mv_y_columns.is_empty()
                                || nl.mv_y_column.is_some()
                                || nl.plot_distribution.is_some()
                    )
                });
            let mv_to_xy_curve_indexed = plan.target_table_kind == TableKind::Xy
                && plan.cols.iter().any(|c| matches!(c, ColMapTarget::MovedToX))
                && rs.is_some_and(|r| matches!(&r.analysis.kind, AnalysisKind::NonlinearRegression(_) | AnalysisKind::LinearRegression(_)));
            if !keeps_brackets {
                if all_unmappable {
                    if plan.drop_stale_annotations_on_unmappable {
                        warnings.push(format!(
                            "Graph `{graph_id}` dropped model equation annotation because `{target_sheet_id}` changed table shape or archetype"
                        ));
                    } else {
                        kept_annotations.push(ann);
                    }
                    continue;
                }
                // Option B (`F53`): preserve `ModelEquation` across `XY -> Column -> XY -> MV`
                // round-trip (`session_invariant_fuzzer.rs:633,1093`) when `x_injected_at_col0`,
                // frozen, curve-indexed, or already `Failed` from an incompatible intermediate
                // table; map `MV -> Xy` curves via `selected_data_sets` (`F64`), otherwise remap
                // `Exact` or drop on `MovedToX`/`Expanded` (`F53`).
                let already_failed = rs.is_some_and(|r| matches!(r.status, curvebook_doc::ResultStatus::Failed { .. }));
                if rs.is_some_and(|r| r.frozen) || plan.x_injected_at_col0 || curve_indexed || already_failed {
                    kept_annotations.push(ann);
                    continue;
                }
                if mv_to_xy_curve_indexed && let Some(r) = rs {
                    let sel = &r.analysis.selected_data_sets;
                    if sel.is_empty() {
                        kept_annotations.push(ann);
                        continue;
                    }
                    let mapped = if !sel.iter().any(|&c| c >= plan.converted_col_count) {
                        if r.fitted_curves.len() == sel.len() {
                            r.fitted_curves.iter().position(|c| c.data_set_index == *data_set_index).and_then(|pos| sel.get(pos).copied())
                        } else {
                            sel.get(*data_set_index).copied()
                        }
                    } else {
                        None
                    };
                    if let Some(new_idx) = mapped {
                        *data_set_index = new_idx;
                        kept_annotations.push(ann);
                    } else {
                        warnings.push(format!(
                            "Graph `{graph_id}` dropped model equation annotation because curve {} on `{result_sheet_id}` could not be mapped after conversion",
                            *data_set_index
                        ));
                    }
                    continue;
                }
                match map_exact_col_only(plan, *data_set_index, "graph model equation data_set_index") {
                    Ok(mapped) => {
                        *data_set_index = mapped;
                        kept_annotations.push(ann);
                    }
                    Err(reason) => {
                        warnings.push(format!("Graph `{graph_id}` dropped model equation annotation: {reason}"));
                    }
                }
                continue;
            }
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

    remap_graph_comparisons_and_equations_for_conversion(spec, target_sheet_id, plan, ctx, warnings, graph_id);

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

fn live_table_has_leading_axis(kind: TableKind) -> bool {
    matches!(kind, TableKind::Xy | TableKind::Survival)
}

fn live_table_subcol_widths(arch: &TableArchetype) -> Vec<usize> {
    match arch {
        TableArchetype::Xy(xy) => vec![xy.y_subcolumn_mode.subcolumn_count().max(1); xy.data_sets.len()],
        TableArchetype::Grouped(grp) => vec![grp.subcolumn_mode.subcolumn_count().max(1); grp.data_sets.len()],
        TableArchetype::Nested(nes) => nes.groups.iter().map(|g| g.biological_unit_count().max(1)).collect(),
        _ => vec![1; arch.column_count()],
    }
}

fn decode_live_table_grid_col(grid_col: usize, leading_axis: usize, widths: &[usize]) -> Option<(usize, usize)> {
    let mut rem = grid_col.checked_sub(leading_axis)?;
    for (ds_idx, &w) in widths.iter().enumerate() {
        let w = w.max(1);
        if rem < w {
            return Some((ds_idx, rem));
        }
        rem -= w;
    }
    None
}

fn encode_live_table_grid_col(ds_idx: usize, sub_off: usize, leading_axis: usize, widths: &[usize]) -> Option<usize> {
    let dst_w = widths.get(ds_idx).copied()?.max(1);
    if sub_off >= dst_w {
        return None;
    }
    let prefix: usize = widths.get(..ds_idx)?.iter().map(|&w| w.max(1)).sum();
    leading_axis.checked_add(prefix)?.checked_add(sub_off)
}

/// Remap `LayoutItem::LiveTable::selected_cols` on a single `LayoutSheet` for `target_sheet_id`
/// (`F9`, `F35`).
fn remap_layout_sheet_live_tables_for_col_plan(
    ls: &mut curvebook_doc::LayoutSheet,
    target_sheet_id: &SheetId,
    is_data_sheet: bool,
    plan: &ConversionColPlan,
    source_meta: &SourceRemapMeta,
    dst_widths: &[usize],
    warnings: &mut Vec<String>,
) {
    let src_kind = source_meta.source_kind.unwrap_or(plan.target_table_kind);
    let src_leading = usize::from(live_table_has_leading_axis(src_kind));
    let dst_leading = usize::from(live_table_has_leading_axis(plan.target_table_kind));
    let src_widths: Vec<usize> =
        if source_meta.subcol_widths.len() == plan.cols.len() { source_meta.subcol_widths.clone() } else { vec![1; plan.cols.len()] };
    let lid = ls.id.clone();
    for item in &mut ls.spec.items {
        let LayoutItem::LiveTable { id: item_id, source_sheet_id, tab_id, selected_cols: Some(cols), .. } = item else {
            continue;
        };
        if source_sheet_id != target_sheet_id || cols.is_empty() || (!is_data_sheet && tab_id.is_some()) {
            continue;
        }
        let before = cols.len();
        let mut mapped = Vec::with_capacity(before);
        for &gc in cols.iter() {
            if src_leading == 1 && gc == 0 {
                if dst_leading == 1 || plan.x_injected_at_col0 {
                    mapped.push(0);
                }
                continue;
            }
            let Some((ds_idx, sub_off)) = decode_live_table_grid_col(gc, src_leading, &src_widths) else {
                continue;
            };
            match plan.cols.get(ds_idx) {
                Some(ColMapTarget::Exact(new_ds)) => {
                    if let Some(ngc) = encode_live_table_grid_col(*new_ds, sub_off, dst_leading, dst_widths) {
                        mapped.push(ngc);
                    }
                }
                Some(ColMapTarget::Expanded(expanded)) => {
                    let src_w = src_widths.get(ds_idx).copied().unwrap_or(1);
                    if src_w <= 1 {
                        for &new_ds in expanded {
                            if let Some(ngc) = encode_live_table_grid_col(new_ds, 0, dst_leading, dst_widths) {
                                mapped.push(ngc);
                            }
                        }
                    } else if let Some(&new_ds) = expanded.get(sub_off)
                        && let Some(ngc) = encode_live_table_grid_col(new_ds, 0, dst_leading, dst_widths)
                    {
                        mapped.push(ngc);
                    }
                }
                Some(ColMapTarget::MovedToX) => {
                    if dst_leading == 1 {
                        mapped.push(0);
                    }
                }
                Some(ColMapTarget::Unmappable) | None => {}
            }
        }
        if mapped.len() < before {
            warnings.push(format!(
                "Layout `{lid}` live table `{item_id}` dropped {} column selection(s) after editing `{target_sheet_id}`",
                before - mapped.len()
            ));
        }
        *cols = mapped;
    }
}

/// Remap `LayoutItem::LiveTable::selected_cols` bound directly to data sheet (or genuinely
/// tab-less analyzable result sheet with `tab_id: None`) `target_sheet_id` across column edits and
/// conversions (`F9`, `F35`, `F50`).
pub(crate) fn remap_layout_live_tables_for_col_plan(
    doc: &mut ProjectDocument,
    target_sheet_id: &SheetId,
    plan: &ConversionColPlan,
    source_meta: &SourceRemapMeta,
    converted_sheet_override: Option<&DataSheet>,
    warnings: &mut Vec<String>,
) {
    let is_data_sheet = doc.data_sheet(target_sheet_id).is_some();
    let targets_data_cols = is_data_sheet
        || doc.result_sheet(target_sheet_id).is_some_and(|rs| rs.tabs.is_empty() && rs.scalars.is_empty() && rs.analyzable_data.is_some());
    if !targets_data_cols {
        return;
    }
    let dst_widths: Vec<usize> = converted_sheet_override
        .or_else(|| doc.data_sheet(target_sheet_id))
        .or_else(|| doc.result_sheet(target_sheet_id).and_then(|rs| rs.analyzable_data.as_ref()))
        .map_or_else(|| vec![1; plan.converted_col_count], |ds| live_table_subcol_widths(&ds.archetype));

    for ls in &mut doc.layout_sheets {
        remap_layout_sheet_live_tables_for_col_plan(ls, target_sheet_id, is_data_sheet, plan, source_meta, &dst_widths, warnings);
    }
}

fn remap_selected_tab_indices(selected: &mut Vec<usize>, old_labels: &[String], new_labels: &[String]) {
    if selected.is_empty() || old_labels == new_labels {
        return;
    }
    let trimmed_old: Vec<&str> = old_labels.iter().map(|s| s.trim()).collect();
    let trimmed_new: Vec<&str> = new_labels.iter().map(|s| s.trim()).collect();

    // First resolve every selected index whose old label is unique in `old_labels` and uniquely
    // present in `new_labels`. Ambiguous labels abort the remap so we never guess between duplicates.
    let mut resolved: Vec<Option<usize>> = Vec::with_capacity(selected.len());
    let mut used_new: Vec<bool> = vec![false; new_labels.len()];
    for &idx in selected.iter() {
        let Some(&lbl) = trimmed_old.get(idx).filter(|s| !s.is_empty()) else {
            return;
        };
        if trimmed_old.iter().filter(|&&s| s == lbl).count() != 1 {
            return;
        }
        let matches: Vec<usize> = trimmed_new.iter().enumerate().filter(|&(_, &s)| s == lbl).map(|(i, _)| i).collect();
        match matches.as_slice() {
            [new_i] => {
                if let Some(slot) = used_new.get_mut(*new_i) {
                    *slot = true;
                }
                resolved.push(Some(*new_i));
            }
            [] => resolved.push(None),
            _ => return,
        }
    }

    // Preserve in-place renames when label count is unchanged and the same position now holds a
    // brand-new label that did not exist in `old_labels` and was not claimed by another match.
    let same_len = old_labels.len() == new_labels.len();
    let mut mapped = Vec::with_capacity(selected.len());
    for (&old_idx, matched) in selected.iter().zip(resolved) {
        if let Some(new_idx) = matched {
            mapped.push(new_idx);
        } else if same_len
            && used_new.get(old_idx).is_some_and(|&used| !used)
            && let Some(&fresh_lbl) = trimmed_new.get(old_idx)
            && !fresh_lbl.is_empty()
            && !trimmed_old.contains(&fresh_lbl)
        {
            if let Some(slot) = used_new.get_mut(old_idx) {
                *slot = true;
            }
            mapped.push(old_idx);
        }
    }
    *selected = mapped;
}

/// Keep `GraphAnnotation::EmbeddedResultTable` and `LayoutItem::LiveTable` `selected_rows` and
/// `selected_cols` pointing at the same named rows/columns when an upstream result tab regenerates
/// with shifted, reordered, or removed rows/columns (`F39`, `F9`).
pub(crate) fn remap_embedded_result_table_rows(
    doc: &mut curvebook_doc::ProjectDocument,
    result_sheet_id: &SheetId,
    old_tabs: &[curvebook_doc::ResultTab],
    new_tabs: &[curvebook_doc::ResultTab],
) {
    fn find_tab<'a>(tabs: &'a [curvebook_doc::ResultTab], tab_id: Option<&str>) -> Option<&'a curvebook_doc::ResultTab> {
        match tab_id {
            Some(id) => tabs.iter().find(|t| t.id == id || t.title.eq_ignore_ascii_case(id)),
            None => tabs.first(),
        }
    }
    for gs in &mut doc.graph_sheets {
        for ann in &mut gs.spec.annotations {
            let curvebook_doc::GraphAnnotation::EmbeddedResultTable { result_sheet_id: ann_res, tab_id, selected_rows, selected_cols, .. } = ann
            else {
                continue;
            };
            if ann_res != result_sheet_id {
                continue;
            }
            let (Some(old_tab), Some(new_tab)) = (find_tab(old_tabs, tab_id.as_deref()), find_tab(new_tabs, tab_id.as_deref())) else {
                continue;
            };
            if let Some(rows) = selected_rows.as_mut() {
                remap_selected_tab_indices(rows, &old_tab.row_labels, &new_tab.row_labels);
            }
            if let Some(cols) = selected_cols.as_mut() {
                remap_selected_tab_indices(cols, &old_tab.column_headers, &new_tab.column_headers);
            }
        }
    }
    for ls in &mut doc.layout_sheets {
        for item in &mut ls.spec.items {
            let LayoutItem::LiveTable { source_sheet_id, tab_id, selected_rows, selected_cols, .. } = item else {
                continue;
            };
            if source_sheet_id != result_sheet_id {
                continue;
            }
            let (Some(old_tab), Some(new_tab)) = (find_tab(old_tabs, tab_id.as_deref()), find_tab(new_tabs, tab_id.as_deref())) else {
                continue;
            };
            if let Some(rows) = selected_rows.as_mut() {
                remap_selected_tab_indices(rows, &old_tab.row_labels, &new_tab.row_labels);
            }
            if let Some(cols) = selected_cols.as_mut() {
                remap_selected_tab_indices(cols, &old_tab.column_headers, &new_tab.column_headers);
            }
        }
    }
}
