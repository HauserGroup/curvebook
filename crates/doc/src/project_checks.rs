//! Finite-float inspection and document-level validation helpers extracted from `crate::project` and `crate::links`.

use std::collections::HashSet;

use crate::archetypes::{DataSetColumn, MAX_CALCULATED_FORMULA_BYTES, TableArchetype, XColumnMode};
use crate::cell::{Cell, CellValue};
use crate::error::{DocError, MAX_SHEET_CELLS, MAX_SHEET_ID_BYTES, ValidationMode, validate_title, validate_title_with_mode};
use crate::ids::FloatingNote;
use crate::info::{ConstantValue, InfoSheet};
use crate::links::{LinkSource, LinkedDataRegion, XlsxLinkTarget};
use crate::project::{LegacyLinkRef, MAX_LEGACY_UNVERIFIED_LINKS, MAX_PROJECT_CHECKPOINT_BYTES, MAX_PROJECT_CHECKPOINTS, NamedCheckpoint};
use crate::result::{CiBound, ResultCell, ResultSheet};

/// Maximum number of live [`LinkedDataRegion`] entries allowed on a single [`crate::DataSheet`].
pub const MAX_LINKED_REGIONS_PER_SHEET: usize = 256;

/// Maximum number of custom missing-value sentinels allowed on an [`crate::ImportFilterSpec`].
pub(crate) const MAX_IMPORT_MISSING_SENTINELS: usize = 128;

pub(crate) fn validate_linked_regions(regions: &[LinkedDataRegion]) -> Result<(), DocError> {
    if regions.len() > MAX_LINKED_REGIONS_PER_SHEET {
        return Err(DocError::TooManyCells { count: regions.len(), max: MAX_LINKED_REGIONS_PER_SHEET });
    }
    for region in regions {
        if region.id.trim().is_empty() {
            return Err(DocError::EmptyIdentifier);
        }
        validate_title(&region.id)?;
        validate_title(&region.provenance_summary)?;
        if let Some(digest) = &region.source_digest {
            validate_title(digest)?;
        }
        if let Some(coords) = &region.owned_cells
            && coords.len() > MAX_SHEET_CELLS
        {
            return Err(DocError::TooManyCells { count: coords.len(), max: MAX_SHEET_CELLS });
        }
        match &region.spec.source {
            LinkSource::Clipboard => {}
            LinkSource::InternalSheet { sheet_id, tab_id, .. } => {
                sheet_id.validate_non_empty_bounded()?;
                if let Some(tid) = tab_id {
                    validate_title(tid)?;
                }
            }
            LinkSource::ExternalDelimitedFile { path, relative_path, .. } => {
                if path.contains('\0') {
                    return Err(DocError::InvalidIdentifier { reason: "external link path must not contain NUL bytes" });
                }
                validate_title(path)?;
                if let Some(rel) = relative_path {
                    if rel.contains('\0') {
                        return Err(DocError::InvalidIdentifier { reason: "external link relative_path must not contain NUL bytes" });
                    }
                    validate_title(rel)?;
                }
            }
            LinkSource::ExternalXlsx { path, relative_path, target, header_rows, .. } => {
                if path.trim().is_empty() {
                    return Err(DocError::EmptyIdentifier);
                }
                if path.contains('\0') {
                    return Err(DocError::InvalidIdentifier { reason: "external xlsx path must not contain NUL bytes" });
                }
                validate_title(path)?;
                if let Some(rel) = relative_path {
                    if rel.contains('\0') {
                        return Err(DocError::InvalidIdentifier { reason: "external xlsx relative_path must not contain NUL bytes" });
                    }
                    validate_title(rel)?;
                }
                if *header_rows > 16 {
                    return Err(DocError::InvalidIdentifier { reason: "external xlsx header_rows must be at most 16" });
                }
                match target {
                    XlsxLinkTarget::WorksheetRange { sheet_name, cell_range } => {
                        if sheet_name.trim().is_empty() {
                            return Err(DocError::EmptyIdentifier);
                        }
                        if sheet_name.contains('\0') {
                            return Err(DocError::InvalidIdentifier { reason: "xlsx sheet_name must not contain NUL bytes" });
                        }
                        validate_title(sheet_name)?;
                        if let Some(range) = cell_range {
                            if range.trim().is_empty() {
                                return Err(DocError::EmptyIdentifier);
                            }
                            if range.contains('\0') {
                                return Err(DocError::InvalidIdentifier { reason: "xlsx cell_range must not contain NUL bytes" });
                            }
                            validate_title(range)?;
                        }
                    }
                    XlsxLinkTarget::Table { table_name, .. } => {
                        if table_name.trim().is_empty() {
                            return Err(DocError::EmptyIdentifier);
                        }
                        if table_name.contains('\0') {
                            return Err(DocError::InvalidIdentifier { reason: "xlsx table_name must not contain NUL bytes" });
                        }
                        validate_title(table_name)?;
                    }
                    XlsxLinkTarget::DefinedName { name, scope_sheet } => {
                        if name.trim().is_empty() {
                            return Err(DocError::EmptyIdentifier);
                        }
                        if name.contains('\0') {
                            return Err(DocError::InvalidIdentifier { reason: "xlsx defined name must not contain NUL bytes" });
                        }
                        validate_title(name)?;
                        if let Some(scope) = scope_sheet {
                            if scope.trim().is_empty() {
                                return Err(DocError::EmptyIdentifier);
                            }
                            if scope.contains('\0') {
                                return Err(DocError::InvalidIdentifier { reason: "xlsx scope_sheet must not contain NUL bytes" });
                            }
                            validate_title(scope)?;
                        }
                    }
                }
            }
        }
        let filter = &region.spec.filter;
        if let Some(pred) = &filter.exclude_row_predicate
            && pred.len() > MAX_CALCULATED_FORMULA_BYTES
        {
            return Err(DocError::TitleTooLong { byte_len: pred.len(), max: MAX_CALCULATED_FORMULA_BYTES });
        }
        if let Some(rm) = &filter.row_match {
            validate_title(&rm.equals)?;
        }
        if filter.missing_sentinels.len() > MAX_IMPORT_MISSING_SENTINELS {
            return Err(DocError::TooManyCells { count: filter.missing_sentinels.len(), max: MAX_IMPORT_MISSING_SENTINELS });
        }
        for sentinel in &filter.missing_sentinels {
            validate_title(sentinel)?;
        }
        if filter.excluded_sentinels.len() > MAX_IMPORT_MISSING_SENTINELS {
            return Err(DocError::TooManyCells { count: filter.excluded_sentinels.len(), max: MAX_IMPORT_MISSING_SENTINELS });
        }
        for sentinel in &filter.excluded_sentinels {
            validate_title(sentinel)?;
        }
        let conflicts = crate::find_conflicting_sentinels(&filter.missing_sentinels, &filter.excluded_sentinels);
        if !conflicts.is_empty() {
            return Err(DocError::InvalidIdentifier { reason: "missing_sentinels and excluded_sentinels must not contain overlapping tokens" });
        }
        if let Some(pat) = &filter.filter_pattern {
            validate_title(pat)?;
        }
    }
    Ok(())
}

pub(crate) fn normalize_checkpoints_metadata(checkpoints: &mut [NamedCheckpoint], warnings: &mut Vec<String>) -> Result<(), DocError> {
    for cp in checkpoints {
        validate_title_with_mode(&mut cp.name, "checkpoint name", ValidationMode::Normalize, warnings)?;
        validate_title_with_mode(&mut cp.note, "checkpoint note", ValidationMode::Normalize, warnings)?;
        validate_title_with_mode(&mut cp.created_utc, "checkpoint timestamp", ValidationMode::Normalize, warnings)?;
    }
    Ok(())
}

pub(crate) fn validate_checkpoints_structural(checkpoints: &[NamedCheckpoint]) -> Result<(), DocError> {
    if checkpoints.len() > MAX_PROJECT_CHECKPOINTS {
        return Err(DocError::TooManyCells { count: checkpoints.len(), max: MAX_PROJECT_CHECKPOINTS });
    }
    let mut total_snapshot_bytes = 0usize;
    for cp in checkpoints {
        if cp.id.trim().is_empty() {
            return Err(DocError::EmptyIdentifier);
        }
        validate_title(&cp.id)?;
        validate_title(&cp.name)?;
        validate_title(&cp.note)?;
        validate_title(&cp.created_utc)?;
        total_snapshot_bytes = total_snapshot_bytes.saturating_add(cp.snapshot_json.len());
        if total_snapshot_bytes > MAX_PROJECT_CHECKPOINT_BYTES {
            return Err(DocError::ProjectCellTextTooLarge { total_bytes: total_snapshot_bytes, max_bytes: MAX_PROJECT_CHECKPOINT_BYTES });
        }
    }
    Ok(())
}

pub(crate) fn validate_checkpoints_unique_ids(checkpoints: &[NamedCheckpoint], enforce_id_byte_cap: bool) -> Result<(), DocError> {
    let mut seen_ids = HashSet::with_capacity(checkpoints.len());
    for cp in checkpoints {
        if enforce_id_byte_cap && cp.id.len() > MAX_SHEET_ID_BYTES {
            return Err(DocError::InvalidIdentifier { reason: "checkpoint id must be at most 256 UTF-8 bytes" });
        }
        if !seen_ids.insert(cp.id.as_str()) {
            return Err(DocError::InvalidIdentifier { reason: "duplicate checkpoint id" });
        }
    }
    Ok(())
}

pub(crate) fn validate_legacy_unverified_links(links: &[LegacyLinkRef], strict_sheet_id: bool) -> Result<(), DocError> {
    if links.len() > MAX_LEGACY_UNVERIFIED_LINKS {
        return Err(DocError::TooManyCells { count: links.len(), max: MAX_LEGACY_UNVERIFIED_LINKS });
    }
    for link in links {
        if strict_sheet_id {
            link.sheet_id.validate()?;
        } else {
            link.sheet_id.validate_non_empty_bounded()?;
        }
        if link.region_id.trim().is_empty() {
            return Err(DocError::EmptyIdentifier);
        }
        validate_title(&link.region_id)?;
    }
    Ok(())
}

pub(crate) fn first_non_finite_notes_float(notes: &[FloatingNote], sheet_id: &str) -> Option<String> {
    for (idx, note) in notes.iter().enumerate() {
        let b = note.bounds_pt;
        if !b.x.is_finite() || !b.y.is_finite() || !b.width.is_finite() || !b.height.is_finite() {
            return Some(format!("{sheet_id}.floating_notes[{idx}].bounds_pt"));
        }
    }
    None
}

fn first_non_finite_cell_rows(rows: &[Vec<Cell>], ctx: &str) -> Option<String> {
    for (r, row) in rows.iter().enumerate() {
        for (s, cell) in row.iter().enumerate() {
            if let CellValue::Number(v) = cell.value
                && !v.is_finite()
            {
                return Some(format!("{ctx}[{r}][{s}]"));
            }
        }
    }
    None
}

fn first_non_finite_dataset_columns(cols: &[DataSetColumn], ctx: &str) -> Option<String> {
    for (c, col) in cols.iter().enumerate() {
        if let Some(loc) = first_non_finite_cell_rows(&col.cells, &format!("{ctx}.col[{c}]")) {
            return Some(loc);
        }
    }
    None
}

pub(crate) fn first_non_finite_archetype_float(arch: &TableArchetype, ctx: &str) -> Option<String> {
    match arch {
        TableArchetype::Xy(t) => {
            if let XColumnMode::GeneratedSequence { start, step, .. } = t.x_mode
                && (!start.is_finite() || !step.is_finite())
            {
                return Some(format!("{ctx}.x_mode"));
            }
            first_non_finite_cell_rows(&t.x_cells, &format!("{ctx}.x_cells")).or_else(|| first_non_finite_dataset_columns(&t.data_sets, ctx))
        }
        TableArchetype::Column(t) => first_non_finite_dataset_columns(&t.data_sets, ctx),
        TableArchetype::Grouped(t) => {
            if let Some(loc) = first_non_finite_dataset_columns(&t.data_sets, ctx) {
                return Some(loc);
            }
            if let Some(spacing) = &t.row_numeric_spacing {
                for (row, maybe_v) in spacing.iter().enumerate() {
                    if maybe_v.is_some_and(|v| !v.is_finite()) {
                        return Some(format!("{ctx}.row_numeric_spacing[{row}]"));
                    }
                }
            }
            None
        }
        TableArchetype::Contingency(t) => first_non_finite_dataset_columns(&t.data_sets, ctx),
        TableArchetype::Survival(t) => {
            for (r, cell) in t.times.iter().enumerate() {
                if let CellValue::Number(v) = cell.value
                    && !v.is_finite()
                {
                    return Some(format!("{ctx}.times[{r}]"));
                }
            }
            first_non_finite_dataset_columns(&t.cohorts, ctx)
        }
        TableArchetype::PartsOfWhole(t) => first_non_finite_dataset_columns(&t.data_sets, ctx),
        TableArchetype::MultipleVariables(t) => {
            for (c, var) in t.variables.iter().enumerate() {
                for (r, cell) in var.cells.iter().enumerate() {
                    if let CellValue::Number(v) = cell.value
                        && !v.is_finite()
                    {
                        return Some(format!("{ctx}.var[{c}][{r}]"));
                    }
                }
            }
            None
        }
        TableArchetype::Nested(t) => {
            for (g_idx, grp) in t.groups.iter().enumerate() {
                if let Some(loc) = first_non_finite_cell_rows(&grp.cells, &format!("{ctx}.group[{g_idx}]")) {
                    return Some(loc);
                }
            }
            None
        }
    }
}

pub(crate) fn first_non_finite_info_float(info: &InfoSheet) -> Option<String> {
    for (idx, c) in info.constants.iter().enumerate() {
        if let ConstantValue::Number(v) = c.value
            && !v.is_finite()
        {
            return Some(format!("{}.constants[{idx}]", info.id));
        }
    }
    first_non_finite_notes_float(&info.floating_notes, info.id.as_str())
}

fn result_cell_is_finite(cell: &ResultCell) -> bool {
    match cell {
        ResultCell::Number { value, .. } => value.is_finite(),
        ResultCell::PValue { raw, .. } => raw.is_finite(),
        ResultCell::ConfidenceInterval { lower, upper } => {
            let bound_ok = |b: CiBound| match b {
                CiBound::Open | CiBound::Unavailable => true,
                CiBound::Finite(v) => v.is_finite(),
            };
            bound_ok(*lower) && bound_ok(*upper)
        }
        ResultCell::Empty | ResultCell::Integer(_) | ResultCell::Text(_) | ResultCell::Boolean(_) => true,
    }
}

fn first_non_finite_result_tabs_and_curves(res: &ResultSheet) -> Option<String> {
    for (tab_idx, tab) in res.tabs.iter().enumerate() {
        for (r, row) in tab.rows.iter().enumerate() {
            for (c, cell) in row.iter().enumerate() {
                if !result_cell_is_finite(cell) {
                    return Some(format!("{}.tabs[{tab_idx}].rows[{r}][{c}]", res.id));
                }
            }
        }
    }
    for (idx, cmp) in res.pairwise_comparisons.iter().enumerate() {
        if cmp.estimate_diff.is_some_and(|v| !v.is_finite()) || !cmp.raw_p_or_q.is_finite() {
            return Some(format!("{}.pairwise_comparisons[{idx}]", res.id));
        }
    }
    for (c_idx, curve) in res.fitted_curves.iter().enumerate() {
        for (p_idx, pt) in curve.points.iter().enumerate() {
            if [Some(pt.x), Some(pt.y), pt.ci_lower, pt.ci_upper, pt.pred_lower, pt.pred_upper].into_iter().flatten().any(|v| !v.is_finite()) {
                return Some(format!("{}.fitted_curves[{c_idx}].points[{p_idx}]", res.id));
            }
        }
    }
    for (idx, detail) in res.cell_details.iter().enumerate() {
        if detail.raw_value.is_some_and(|v| !v.is_finite()) {
            return Some(format!("{}.cell_details[{idx}].raw_value", res.id));
        }
    }
    for (idx, dist) in res.bootstrap_distributions.iter().enumerate() {
        if [dist.estimate, dist.lower, dist.upper, dist.bootstrap_se, dist.confidence_percent, dist.support_min, dist.support_max]
            .into_iter()
            .any(|v| !v.is_finite())
        {
            return Some(format!("{}.bootstrap_distributions[{idx}]", res.id));
        }
        for (p_idx, &(x, d)) in dist.density_points.iter().enumerate() {
            if !x.is_finite() || !d.is_finite() {
                return Some(format!("{}.bootstrap_distributions[{idx}].density_points[{p_idx}]", res.id));
            }
        }
    }
    None
}

pub(crate) fn first_non_finite_result_float(res: &ResultSheet) -> Option<String> {
    for (idx, s) in res.scalars.iter().enumerate() {
        if !s.value.is_finite() {
            return Some(format!("{}.scalars[{idx}]", res.id));
        }
    }
    if let Some(loc) = first_non_finite_result_tabs_and_curves(res) {
        return Some(loc);
    }
    if let Some(data) = &res.analyzable_data
        && let Some(loc) = first_non_finite_archetype_float(&data.archetype, res.id.as_str())
            .or_else(|| first_non_finite_notes_float(&data.floating_notes, res.id.as_str()))
    {
        return Some(loc);
    }
    if let Some(field) = res.analysis.first_non_finite_float() {
        return Some(format!("{}.{field}", res.id.as_str()));
    }
    first_non_finite_notes_float(&res.floating_notes, res.id.as_str())
}
