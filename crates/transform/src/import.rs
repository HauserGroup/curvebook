//! Four-stage [`ImportLinkSpec`] data import, filtering, reshaping, placement, and
//! circular-link detection pipeline (`docs/implementation/data-tables-and-transforms.md` §6).

use std::collections::{BTreeMap, BTreeSet, HashMap};

use curvebook_doc::{
    BaselineOperation, Cell, CellCoord, CellValue, CiBound, DataSheet, DelimitedField, DelimitedScanError, DelimitedScanOptions,
    DelimitedVisitorError, ImportFilterSpec, ImportLinkSpec, ImportReshapeMode, InfoSheet, LinkSource, LinkedDataRegion, MAX_DATA_SETS, MAX_ROWS,
    MAX_SUBCOLUMNS, MAX_TITLE_BYTES, NestedGroupColumn, PlacementMode, ResultCell, ResultSheet, SheetCellRange, SheetId, TableArchetype, XColumnMode,
    default_column_label, default_missing_sentinels, find_conflicting_sentinels, is_delimited_missing_sentinel, looks_like_detection_limit_token,
    parse_delimited_field_cell_with_sentinels, scan_delimited, transpose_cell_grid, truncate_utf8_to_bytes, validate_data_sets, validate_rows,
    validate_sheet_cells, validate_title,
};

use crate::error::TransformError;
use crate::formula::{FormulaContext, FormulaValue, ScalarEnv, eval_column_expr, parse_formula};

mod growth;
mod headers;
mod literal_reparse;
pub(crate) use growth::validate_cell_budget;
use growth::{check_transform_cell_budget, ensure_sheet_columns, ensure_sheet_rows};
use literal_reparse::{
    LiteralReparseInput, Stage2Buffers, apply_stage2_decimation, apply_stage2_windows, collect_xlsx_post_transpose_headers, pop_promoted_row_headers,
    reparse_target_literal_text_columns, target_can_infer_mv_leading_zeros, target_needs_literal_reparse,
};

/// Maximum total dense `Cell` slots allowed in a target sheet during transform/import placement.
pub const MAX_IMPORT_CELLS: usize = 10_000_000;

/// Optional post-filter transformations applied during Stage 2/3 of import.
#[derive(Debug, Clone, PartialEq, Default, serde::Serialize, serde::Deserialize)]
pub struct ImportPipelineOptions {
    /// Optional baseline subtraction/ratio against `baseline_col` (in the filtered grid).
    pub baseline: Option<(usize, BaselineOperation)>,
    /// Optional cell coordinates `(row, col)` to mark `excluded = true` after shaping.
    pub exclude_coords: Vec<(usize, usize)>,
    /// Optional row-level exclusion formula (rows where predicate evaluates true have all cells marked excluded).
    pub exclude_row_predicate: Option<String>,
    /// Optional provenance identifier when attaching a [`LinkedDataRegion`].
    pub link_id: Option<String>,
    /// Optional provenance summary text.
    pub provenance_summary: Option<String>,
    /// Optional explicit thousands grouping override (`None` = auto-infer, `Some(None)` = disable grouping, `Some(Some(ch))` = explicit separator).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thousands_separator_override: Option<Option<char>>,
}

/// Source data bundle passed into [`apply_import_link_pipeline`].
#[derive(Debug, Clone)]
pub enum ImportSourcePayload<'a> {
    /// Upstream in-project [`DataSheet`] referenced by [`LinkSource::InternalSheet`].
    InternalData(&'a DataSheet),
    /// Upstream in-project [`DataSheet`] without propagating source column/row titles (used for derived analyzable tabs).
    InternalDataWithoutTitles(&'a DataSheet),
    /// Upstream in-project [`ResultSheet`] (analyzable or terminal tab) referenced by [`LinkSource::InternalSheet`].
    InternalResult(&'a ResultSheet),
    /// Raw CSV/TSV or clipboard delimited text buffer paired with field and decimal separators.
    DelimitedText {
        /// UTF-8 delimited text payload.
        text: &'a str,
        /// Column field separator character (for example `','`, `'\t'`, or `';'`).
        delimiter: char,
        /// Decimal point character (`'.'` or `','`).
        decimal_separator: char,
    },
    /// Pre-parsed structured 2D grid of [`Cell`]s (preserving newlines, quotes, and explicit exclusion flags).
    TypedGrid(&'a [Vec<Cell>]),
    /// Grid extracted from an external `.xlsx` target, with row titles already split from the data columns.
    WorkbookGrid {
        /// Dense typed cells (row 0 holds the column headers when `has_header_row` is true).
        rows: &'a [Vec<Cell>],
        /// Parallel leading-zero integer text aligned with `rows` (empty when absent).
        leading_zero_rows: &'a [Vec<Option<String>>],
        /// Row titles aligned with the data rows (empty when the link has no row-title column).
        row_titles: &'a [String],
        /// Whether the source really has a header row (Excel tables can switch theirs off).
        has_header_row: bool,
    },
}

/// Summary of a completed 4-stage import pipeline run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportPipelineReport {
    /// Number of rows written or inserted into the target [`DataSheet`].
    pub rows_placed: usize,
    /// Number of columns or subcolumn slots spanned per placed row.
    pub cols_placed: usize,
    /// Inclusive destination [`SheetCellRange`] populated on the target [`DataSheet`].
    pub target_range: SheetCellRange,
    /// Optional sparse/empty owned-cell footprint (`Some(vec![])` for empty links, `Some(coords)` for ragged rows, `None` for dense rectangles).
    pub owned_cells: Option<Vec<CellCoord>>,
    /// Human-readable provenance summary string recorded for any attached [`LinkedDataRegion`].
    pub provenance_summary: String,
    /// Non-fatal warnings raised during parsing or separator resolution (e.g. dot-decimal override under a comma-decimal locale).
    pub warnings: Vec<String>,
}

/// Detect circular dependencies across [`DataSheet::linked_regions`] using Kahn's topological sort.
///
/// Returns `Ok(order)` of `SheetId`s if acyclic, or [`TransformError::CircularDependency`] if a cycle exists.
pub fn detect_link_cycles(sheets: &[DataSheet]) -> Result<Vec<SheetId>, TransformError> {
    let mut idx_by_id: BTreeMap<&str, usize> = BTreeMap::new();
    for (i, s) in sheets.iter().enumerate() {
        idx_by_id.insert(s.id.as_str(), i);
    }

    let n = sheets.len();
    let mut dependents = vec![Vec::new(); n];
    let mut in_degree = vec![0_usize; n];

    for (dst_idx, sheet) in sheets.iter().enumerate() {
        let mut seen = BTreeSet::new();
        for region in &sheet.linked_regions {
            if let Some(up_id) = region.spec.source.upstream_sheet_id() {
                if up_id == &sheet.id {
                    return Err(TransformError::CircularDependency { cycle: vec![sheet.id.to_string(), sheet.id.to_string()] });
                }
                if let Some(&src_idx) = idx_by_id.get(up_id.as_str())
                    && seen.insert(src_idx)
                {
                    if let Some(deps) = dependents.get_mut(src_idx) {
                        deps.push(dst_idx);
                    }
                    if let Some(deg) = in_degree.get_mut(dst_idx) {
                        *deg += 1;
                    }
                }
            }
        }
    }

    let mut queue: Vec<usize> = in_degree.iter().enumerate().filter_map(|(i, &deg)| (deg == 0).then_some(i)).collect();
    let mut order = Vec::with_capacity(n);
    let mut cursor = 0;
    while let Some(&u) = queue.get(cursor) {
        cursor += 1;
        if let Some(sheet) = sheets.get(u) {
            order.push(sheet.id.clone());
        }
        if let Some(deps) = dependents.get(u) {
            for &v in deps {
                if let Some(deg) = in_degree.get_mut(v) {
                    *deg = deg.saturating_sub(1);
                    if *deg == 0 {
                        queue.push(v);
                    }
                }
            }
        }
    }

    if order.len() < n {
        let remaining: Vec<usize> = in_degree.iter().enumerate().filter_map(|(i, &deg)| (deg > 0).then_some(i)).collect();
        let cycle = find_sheet_cycle(sheets, &dependents, &remaining);
        return Err(TransformError::CircularDependency { cycle });
    }
    Ok(order)
}

fn find_sheet_cycle(sheets: &[DataSheet], adj: &[Vec<usize>], remaining: &[usize]) -> Vec<String> {
    if let Some(idxs) = crate::sheet_helpers::find_directed_cycle(sheets.len(), adj, remaining) {
        return idxs.into_iter().filter_map(|i| sheets.get(i).map(|s| s.id.to_string())).collect();
    }
    remaining.iter().filter_map(|&i| sheets.get(i).map(|s| s.id.to_string())).collect()
}

/// Write the X, time or slice cells split off a whole-table import, and the title of that column.
fn place_row_keys(arch: &mut TableArchetype, start_row: usize, row_keys: Vec<Vec<Cell>>, title: Option<&Cell>) -> Result<(), TransformError> {
    let end_row =
        start_row.checked_add(row_keys.len()).ok_or_else(|| TransformError::InvalidSpec { message: String::from("target row offset overflow") })?;
    ensure_sheet_rows(arch, end_row)?;
    write_row_keys(arch, start_row, row_keys);
    if let Some(title) = title.and_then(headers::header_cell_title) {
        validate_title(&title)?;
        match arch {
            TableArchetype::Xy(t) => t.x_title = title,
            TableArchetype::Survival(t) => t.time_title = title,
            _ => {}
        }
    }
    Ok(())
}

fn place_row_titles(target: &mut DataSheet, first_row: usize, labels: &[Cell]) {
    let titles = target.archetype.row_titles_mut();
    for (offset, label) in labels.iter().enumerate() {
        if let Some(slot) = titles.get_mut(first_row.saturating_add(offset)) {
            *slot = row_label_text(label);
        }
    }
}

fn source_decimal_separator(source: &LinkSource, payload: &ImportSourcePayload<'_>) -> char {
    match (source, payload) {
        (LinkSource::ExternalDelimitedFile { decimal_separator, .. }, _)
        | (LinkSource::Clipboard, ImportSourcePayload::DelimitedText { decimal_separator, .. }) => *decimal_separator,
        _ => '.',
    }
}

/// Execute the 4-stage [`ImportLinkSpec`] pipeline into `target` (respecting `target.frozen`),
/// optionally updating `info_sheet` provenance notes.
pub fn apply_import_link_pipeline(
    target: &mut DataSheet,
    spec: &ImportLinkSpec,
    payload: ImportSourcePayload<'_>,
    opts: &ImportPipelineOptions,
    mut info_sheet: Option<&mut InfoSheet>,
) -> Result<ImportPipelineReport, TransformError> {
    target.ensure_mutable()?;

    if let Some(up_id) = spec.source.upstream_sheet_id()
        && up_id == &target.id
    {
        return Err(TransformError::CircularDependency { cycle: vec![target.id.to_string(), target.id.to_string()] });
    }

    // Stage 1: Extract raw grid and any source column/row headers.
    let is_tabular_header_source = matches!(
        payload,
        ImportSourcePayload::DelimitedText { .. }
            | ImportSourcePayload::TypedGrid(_)
            | ImportSourcePayload::WorkbookGrid { has_header_row: true, .. }
    );
    let has_titled_rows =
        matches!(payload, ImportSourcePayload::WorkbookGrid { .. }) && matches!(spec.source, LinkSource::ExternalXlsx { has_row_titles: true, .. });
    let has_internal_row_titles = matches!(payload, ImportSourcePayload::InternalData(_)) && spec.filter.unstack_group_column.is_none();
    let needs_literal_reparse = target_needs_literal_reparse(target, spec, opts);
    let can_mv_leading_zero = target_can_infer_mv_leading_zeros(target, spec, opts);
    let promote_first_row_header =
        is_tabular_header_source && spec.placement.propagate_title_header && !spec.placement.transpose && spec.filter.unstack_group_column.is_none();
    let promote_post_transpose_header =
        is_tabular_header_source && spec.placement.propagate_title_header && spec.placement.transpose && spec.filter.unstack_group_column.is_none();
    // Once parsed, a missing value (`NA`) looks like an empty field, so wrapping needs the source text to find blank lines.
    let wraps_source_lines = matches!(payload, ImportSourcePayload::DelimitedText { .. })
        && matches!(spec.placement.reshape, ImportReshapeMode::ByRows { .. })
        && !spec.placement.transpose;
    let retain_raw = needs_literal_reparse
        || wraps_source_lines
        || spec.filter.row_match.is_some()
        || (matches!(payload, ImportSourcePayload::DelimitedText { .. } | ImportSourcePayload::WorkbookGrid { .. })
            && (promote_first_row_header || promote_post_transpose_header));
    let decimal_separator = source_decimal_separator(&spec.source, &payload);
    let unstack_level_order: Option<Vec<String>> = spec.filter.unstack_group_column.and_then(|group_col| {
        let (ImportSourcePayload::InternalData(sheet) | ImportSourcePayload::InternalDataWithoutTitles(sheet)) = payload else { return None };
        let TableArchetype::MultipleVariables(mv) = &sheet.archetype else { return None };
        let range_start = match &spec.source {
            LinkSource::InternalSheet { range, .. } => range.start.col.min(range.end.col),
            _ => 0,
        };
        let src_col = range_start.saturating_add(spec.filter.col_window.map_or(0, |(s, _)| s)).saturating_add(group_col);
        let levels: Vec<String> = mv.variables.get(src_col)?.ordered_levels().into_iter().map(|l| l.level).collect();
        (!levels.is_empty()).then_some(levels)
    });
    let ExtractedStage1 {
        grid: mut raw_grid,
        raw_fields,
        xlsx_leading_zero,
        col_headers: mut header_row,
        mut row_headers,
        warnings: mut stage1_warnings,
    } = extract_stage1(&spec.source, &spec.filter, payload, retain_raw, can_mv_leading_zero, opts.thousands_separator_override)?;
    let stage2_needs_reparse = needs_literal_reparse || (can_mv_leading_zero && (!raw_fields.is_empty() || !xlsx_leading_zero.is_empty()));
    clear_blank_source_lines(&mut raw_grid, if wraps_source_lines { &raw_fields } else { &[] });

    // Stage 2: Row/column window, decimation, unstacking, baseline, and exclusion rules.
    let stage2_ctx = Stage2TargetContext {
        target,
        placement: &spec.placement,
        filter: &spec.filter,
        opts,
        info_sheet: info_sheet.as_deref(),
        needs_literal_reparse: stage2_needs_reparse,
        promote_first_row_header,
        promote_post_transpose_header,
        has_titled_rows,
        decimal_separator,
        unstack_level_order: unstack_level_order.as_deref(),
    };
    let mut shaped =
        apply_stage2_filter(raw_grid, raw_fields, xlsx_leading_zero, &mut header_row, &mut row_headers, &mut stage1_warnings, &stage2_ctx)?;

    // Stage 3: Orientation (transpose), blank-skipping, and placement at anchor.
    if spec.placement.skip_contiguous_blanks {
        shaped = collapse_contiguous_blank_rows_with_headers(shaped, &mut row_headers);
    }
    if spec.placement.transpose {
        let transpose_rows = shaped.len();
        let transpose_cols = shaped.iter().map(Vec::len).max().unwrap_or(0);
        let dense_cells = transpose_rows.checked_mul(transpose_cols);
        check_transform_cell_budget(dense_cells, "transposed import")?;
        if let Some(total) = dense_cells {
            validate_sheet_cells(total)?;
        }
        shaped = transpose_cell_grid(&shaped);
        // Delimited horizontal tables carry series titles in column 0, which becomes row 0 after transpose.
        if promote_post_transpose_header
            && header_row.is_empty()
            && let Some(parsed_hdr) = shaped.try_remove(0)
        {
            header_row = if !row_headers.is_empty() { std::mem::take(&mut row_headers) } else { parsed_hdr };
        } else if has_internal_row_titles {
            header_row = std::mem::take(&mut row_headers);
        }
    }
    if !spec.placement.reshape.is_none() {
        // Blank source lines were cleared above, so any other all-missing row holds real missing values.
        shaped = apply_stage3_reshape(shaped, &spec.placement.reshape, |cell| !wraps_source_lines && cell.is_empty())?;
        header_row.clear();
    }

    // Whole-table imports keep the leading X, time or slice column outside the data-set columns.
    let keeps_row_order = !spec.placement.transpose && spec.placement.reshape.is_none();
    let key_width = if spec.placement.import_layout && keeps_row_order { row_key_width(&target.archetype, has_titled_rows) } else { 0 };
    let mut row_keys: Vec<Vec<Cell>> = Vec::new();
    let mut key_headers: Vec<Cell> = Vec::new();
    if key_width > 0 {
        row_keys = shaped.iter_mut().map(|row| row.drain(..key_width.min(row.len())).collect()).collect();
        key_headers = header_row.drain(..key_width.min(header_row.len())).collect();
    }

    let rows_placed = shaped.len();
    let cols_placed = shaped.iter().map(Vec::len).max().unwrap_or(0);
    let header_only_clipboard = matches!(spec.source, LinkSource::Clipboard) && rows_placed == 0 && !header_row.is_empty();
    let header_col_limit = if header_only_clipboard { header_row.len() } else { cols_placed };

    // Validate all propagated column titles that fall within non-empty placed columns before mutating `target`.
    let propagate_headers = spec.placement.propagate_title_header
        && ((rows_placed > 0 && cols_placed > 0) || header_only_clipboard)
        && (!spec.placement.transpose || promote_post_transpose_header || has_internal_row_titles);
    let validated_headers = if propagate_headers {
        validate_propagated_headers(&header_row, header_col_limit, &target.archetype, spec.placement.import_layout)?
    } else {
        Vec::new()
    };

    let (target_range, owned_cells) = place_grid(target, &shaped, spec.placement.mode, spec.placement.anchor)?;

    if propagate_headers {
        let base_col = target_range.start.col;
        let base_sub = target_range.start.subcol;
        for (offset, title_opt) in validated_headers.iter().enumerate() {
            if let Some(title) = title_opt.as_deref()
                && (header_only_clipboard || shaped.iter().any(|row| row.get(offset).is_some()))
                && let Ok((col, 0)) = advance_col_sub(&target.archetype, base_col, base_sub, offset)
            {
                set_column_title_if_possible(&mut target.archetype, col, title);
            }
        }
    }

    if !row_keys.is_empty() {
        let title = key_headers.first().filter(|_| spec.placement.propagate_title_header && key_width == 1);
        place_row_keys(&mut target.archetype, target_range.start.row, row_keys, title)?;
    }
    if has_titled_rows && keeps_row_order {
        place_row_titles(target, target_range.start.row, &row_headers);
    }

    // Stage 4: Provenance tracking & InfoSheet audit entry.
    let provenance_summary = opts.provenance_summary.clone().unwrap_or_else(|| format_provenance(spec, rows_placed, cols_placed));
    if !matches!(spec.source, LinkSource::Clipboard) {
        let link_id = opts.link_id.clone().unwrap_or_else(|| next_unique_link_id(&target.linked_regions));
        let mut persisted_spec = spec.clone();
        persisted_spec.filter.baseline = opts.baseline.or(spec.filter.baseline);
        persisted_spec.filter.exclude_row_predicate = opts.exclude_row_predicate.clone().or_else(|| spec.filter.exclude_row_predicate.clone());
        target.add_linked_region(LinkedDataRegion::new(link_id, persisted_spec, target_range, provenance_summary.clone(), owned_cells.clone()))?;
    }
    if let Some(ref mut info) = info_sheet {
        if !info.notes_markdown.is_empty() {
            info.notes_markdown.push('\n');
        }
        info.notes_markdown.push_str(&format!("- Import `{}`: {provenance_summary}", target.title));
    }

    Ok(ImportPipelineReport { rows_placed, cols_placed, target_range, owned_cells, provenance_summary, warnings: stage1_warnings })
}

fn internal_col_max_sub(arch: &TableArchetype, col: usize) -> usize {
    match arch {
        TableArchetype::Xy(t) => t.y_subcolumn_mode.subcolumn_count().saturating_sub(1),
        TableArchetype::Column(t) => t.subcolumn_mode.subcolumn_count().saturating_sub(1),
        TableArchetype::Grouped(t) => t.subcolumn_mode.subcolumn_count().saturating_sub(1),
        TableArchetype::Nested(t) => t.groups.get(col).map_or(0, |g| g.biological_unit_count().saturating_sub(1)),
        _ => 0,
    }
}

fn validate_internal_data_extract_budget(sheet: &DataSheet, range: SheetCellRange) -> Result<(), TransformError> {
    let row_count = sheet.archetype.row_count();
    let col_count = sheet.archetype.column_count();
    if row_count == 0
        || col_count == 0
        || range.end.row < range.start.row
        || range.end.col < range.start.col
        || range.start.row >= row_count
        || range.start.col >= col_count
    {
        return Ok(());
    }
    let end_row = range.end.row.min(row_count - 1);
    let end_col = range.end.col.min(col_count - 1);
    let row_span = end_row - range.start.row + 1;
    let mut width = 0_usize;
    for c in range.start.col..=end_col {
        let max_sub = internal_col_max_sub(&sheet.archetype, c);
        let s_min = if c == range.start.col { range.start.subcol } else { 0 };
        let s_max = if c == range.end.col { range.end.subcol.min(max_sub) } else { max_sub };
        if s_max >= s_min {
            width = width.checked_add(s_max - s_min + 1).ok_or_else(|| TransformError::InvalidSpec {
                message: format!("internal data import cell allocation overflows budget cap {MAX_IMPORT_CELLS}"),
            })?;
        }
    }
    if width == 0 {
        return Ok(());
    }
    check_transform_cell_budget(row_span.checked_mul(width), "internal data import")
}

struct ExtractedStage1 {
    grid: Vec<Vec<Cell>>,
    raw_fields: Vec<Vec<(String, bool)>>,
    xlsx_leading_zero: Vec<Vec<Option<String>>>,
    col_headers: Vec<Cell>,
    row_headers: Vec<Cell>,
    warnings: Vec<String>,
}

impl ExtractedStage1 {
    fn grid_only(grid: Vec<Vec<Cell>>) -> Self {
        Self { grid, raw_fields: Vec::new(), xlsx_leading_zero: Vec::new(), col_headers: Vec::new(), row_headers: Vec::new(), warnings: Vec::new() }
    }

    fn delimited(grid: Vec<Vec<Cell>>, raw_fields: Vec<Vec<(String, bool)>>, warnings: Vec<String>) -> Self {
        Self { grid, raw_fields, xlsx_leading_zero: Vec::new(), col_headers: Vec::new(), row_headers: Vec::new(), warnings }
    }
}

fn extract_stage1(
    source: &LinkSource,
    filter: &ImportFilterSpec,
    payload: ImportSourcePayload<'_>,
    retain_raw: bool,
    retain_raw_if_leading_zero: bool,
    thousands_override: Option<Option<char>>,
) -> Result<ExtractedStage1, TransformError> {
    match (source, payload) {
        (LinkSource::InternalSheet { range, .. }, ImportSourcePayload::InternalData(sheet)) => {
            validate_internal_data_extract_budget(sheet, *range)?;
            let grid = sheet.extract_cell_grid(*range);
            let (col_headers, row_headers) = if grid.is_empty() { (Vec::new(), Vec::new()) } else { extract_internal_source_headers(sheet, *range) };
            Ok(ExtractedStage1 { grid, raw_fields: Vec::new(), xlsx_leading_zero: Vec::new(), col_headers, row_headers, warnings: Vec::new() })
        }
        (LinkSource::InternalSheet { range, .. }, ImportSourcePayload::InternalDataWithoutTitles(sheet)) => {
            validate_internal_data_extract_budget(sheet, *range)?;
            Ok(ExtractedStage1::grid_only(sheet.extract_cell_grid(*range)))
        }
        (LinkSource::InternalSheet { tab_id, range, .. }, ImportSourcePayload::InternalResult(res)) => {
            let tab = if let Some(tid) = tab_id { res.tabs.iter().find(|t| &t.id == tid) } else { res.tabs.first() };
            let Some(tab) = tab else {
                let available: Vec<&str> = res.tabs.iter().map(|t| t.id.as_str()).collect();
                let missing = tab_id.as_deref().unwrap_or("<default>");
                return Err(TransformError::InvalidInput {
                    message: format!("referenced ResultTab `{missing}` not found on `{}` (available: {})", res.id, available.join(", ")),
                });
            };
            let col_count = tab.rows.iter().map(Vec::len).max().unwrap_or(0).max(tab.column_headers.len());
            if tab.rows.is_empty()
                || col_count == 0
                || range.end.row < range.start.row
                || range.end.col < range.start.col
                || range.start.row >= tab.rows.len()
                || range.start.col >= col_count
            {
                return Ok(ExtractedStage1::grid_only(Vec::new()));
            }
            let end_r = range.end.row.min(tab.rows.len() - 1);
            let end_c = range.end.col.min(col_count - 1);
            let row_span = end_r - range.start.row + 1;
            let width = end_c - range.start.col + 1;
            check_transform_cell_budget(row_span.checked_mul(width), "internal result import")?;
            let mut grid = Vec::with_capacity(row_span);
            for row in tab.rows.get(range.start.row..=end_r).unwrap_or_default() {
                let mut row_cells = Vec::with_capacity(width);
                for c in range.start.col..=end_c {
                    row_cells.push(row.get(c).map_or_else(Cell::empty, result_cell_to_cell));
                }
                grid.push(row_cells);
            }
            let headers = (range.start.col..=end_c).map(|c| tab.column_headers.get(c).map_or_else(Cell::empty, |h| Cell::text(h.clone()))).collect();
            Ok(ExtractedStage1 {
                grid,
                raw_fields: Vec::new(),
                xlsx_leading_zero: Vec::new(),
                col_headers: headers,
                row_headers: Vec::new(),
                warnings: Vec::new(),
            })
        }
        (&LinkSource::ExternalDelimitedFile { delimiter, decimal_separator, .. }, ImportSourcePayload::DelimitedText { text, .. })
        | (&LinkSource::Clipboard, ImportSourcePayload::DelimitedText { text, delimiter, decimal_separator }) => {
            let sep = DelimitedSepConfig { delimiter, decimal_sep: decimal_separator, thousands_override };
            let sentinels = curvebook_doc::SentinelMapping { missing: &filter.missing_sentinels, excluded: &filter.excluded_sentinels };
            let (g, raw, w) = parse_delimited_text_and_raw_with_blanks(
                text,
                sep,
                filter.parse_asterisk_exclusions,
                sentinels,
                true,
                retain_raw,
                retain_raw_if_leading_zero,
            )?;
            Ok(ExtractedStage1::delimited(g, raw, w))
        }
        (LinkSource::Clipboard, ImportSourcePayload::InternalData(sheet) | ImportSourcePayload::InternalDataWithoutTitles(sheet)) => {
            let full = SheetCellRange::new(CellCoord::default(), CellCoord::new(usize::MAX, usize::MAX, usize::MAX));
            validate_internal_data_extract_budget(sheet, full)?;
            Ok(ExtractedStage1::grid_only(sheet.extract_cell_grid(full)))
        }
        (LinkSource::Clipboard | LinkSource::ExternalXlsx { .. }, ImportSourcePayload::TypedGrid(grid)) => {
            let total_cells = grid.iter().try_fold(0_usize, |acc, r| acc.checked_add(r.len()));
            check_transform_cell_budget(total_cells, "typed grid paste")?;
            Ok(ExtractedStage1::grid_only(grid.to_vec()))
        }
        (LinkSource::ExternalXlsx { .. }, ImportSourcePayload::WorkbookGrid { rows, leading_zero_rows, row_titles, has_header_row }) => {
            let total_cells = rows.iter().try_fold(0_usize, |acc, r| acc.checked_add(r.len()));
            check_transform_cell_budget(total_cells, "linked workbook range")?;
            let mut row_headers = Vec::new();
            if !row_titles.is_empty() {
                // The header row carries a blank title so titles stay aligned whether or not it is promoted.
                row_headers.extend(has_header_row.then(Cell::empty));
                row_headers.extend(row_titles.iter().map(|title| if title.trim().is_empty() { Cell::empty() } else { Cell::text(title.clone()) }));
            }
            let xlsx_leading_zero =
                if (retain_raw || retain_raw_if_leading_zero) && !leading_zero_rows.is_empty() { leading_zero_rows.to_vec() } else { Vec::new() };
            Ok(ExtractedStage1 {
                grid: rows.to_vec(),
                raw_fields: Vec::new(),
                xlsx_leading_zero,
                col_headers: Vec::new(),
                row_headers,
                warnings: Vec::new(),
            })
        }
        _ => Err(TransformError::InvalidInput { message: String::from("mismatched LinkSource and ImportSourcePayload") }),
    }
}

fn source_col_title_cell(arch: &TableArchetype, col: usize) -> Cell {
    let raw = match arch {
        TableArchetype::Xy(t) => t.data_sets.get(col).map(|d| d.title.as_str()),
        TableArchetype::Column(t) => t.data_sets.get(col).map(|d| d.title.as_str()),
        TableArchetype::Grouped(t) => t.data_sets.get(col).map(|d| d.title.as_str()),
        TableArchetype::Contingency(t) => t.data_sets.get(col).map(|d| d.title.as_str()),
        TableArchetype::PartsOfWhole(t) => t.data_sets.get(col).map(|d| d.title.as_str()),
        TableArchetype::Survival(t) => t.cohorts.get(col).map(|d| d.title.as_str()),
        TableArchetype::MultipleVariables(t) => t.variables.get(col).map(|v| v.title.as_str()),
        TableArchetype::Nested(t) => t.groups.get(col).map(|g| g.title.as_str()),
    };
    raw.map(str::trim).filter(|s| !s.is_empty()).map_or_else(Cell::empty, Cell::text)
}

fn source_row_title_cell(arch: &TableArchetype, row: usize) -> Cell {
    arch.row_title(row).map(str::trim).filter(|s| !s.is_empty()).map_or_else(Cell::empty, Cell::text)
}

fn extract_internal_source_headers(sheet: &DataSheet, range: SheetCellRange) -> (Vec<Cell>, Vec<Cell>) {
    let row_count = sheet.archetype.row_count();
    let col_count = sheet.archetype.column_count();
    if row_count == 0
        || col_count == 0
        || range.end.row < range.start.row
        || range.end.col < range.start.col
        || range.start.row >= row_count
        || range.start.col >= col_count
    {
        return (Vec::new(), Vec::new());
    }
    let end_row = range.end.row.min(row_count - 1);
    let end_col = range.end.col.min(col_count - 1);
    let mut col_headers = Vec::new();
    for c in range.start.col..=end_col {
        let max_sub = internal_col_max_sub(&sheet.archetype, c);
        let s_min = if c == range.start.col { range.start.subcol } else { 0 };
        let s_max = if c == range.end.col { range.end.subcol.min(max_sub) } else { max_sub };
        if s_max < s_min {
            continue;
        }
        for s in s_min..=s_max {
            col_headers.push(if s == 0 { source_col_title_cell(&sheet.archetype, c) } else { Cell::empty() });
        }
    }
    let row_headers = (range.start.row..=end_row).map(|r| source_row_title_cell(&sheet.archetype, r)).collect();
    (col_headers, row_headers)
}

fn format_ci_bound(bound: CiBound, is_lower: bool) -> String {
    match bound {
        CiBound::Finite(v) => {
            let clean = if v == 0.0 { 0.0 } else { v };
            if clean.fract() == 0.0 && clean.abs() < 1e12 { format!("{clean:.0}") } else { clean.to_string() }
        }
        CiBound::Open => String::from(if is_lower { "-inf" } else { "+inf" }),
        CiBound::Unavailable => String::from("Unavailable"),
    }
}

fn result_cell_to_cell(rc: &ResultCell) -> Cell {
    match rc {
        ResultCell::Empty => Cell::empty(),
        ResultCell::Number { value, .. } => Cell::number(*value),
        ResultCell::Integer(n) => Cell::number(*n as f64),
        ResultCell::PValue { raw, .. } => Cell::number(*raw),
        ResultCell::Text(s) => Cell::text(s.clone()),
        ResultCell::Boolean(b) => Cell::number(if *b { 1.0 } else { 0.0 }),
        ResultCell::ConfidenceInterval { lower, upper } => {
            Cell::text(format!("[{}, {}]", format_ci_bound(*lower, true), format_ci_bound(*upper, false)))
        }
    }
}

fn map_delimited_scan_error(err: DelimitedScanError) -> TransformError {
    match err {
        DelimitedScanError::UnexpectedQuoteInUnquotedField { .. } => {
            TransformError::InvalidInput { message: String::from("unexpected quote inside unquoted delimited field") }
        }
        DelimitedScanError::UnexpectedCharAfterClosingQuote { ch, .. } => {
            TransformError::InvalidInput { message: format!("unexpected character `{ch}` after closing quote in delimited text") }
        }
        DelimitedScanError::UnclosedQuotedField { .. } => {
            TransformError::InvalidInput { message: String::from("unclosed quoted field at end of delimited text") }
        }
    }
}

#[derive(Clone, Copy)]
struct DelimitedSepConfig {
    delimiter: char,
    decimal_sep: char,
    thousands_override: Option<Option<char>>,
}

#[cfg(test)]
fn parse_delimited_text(text: &str, delimiter: char, decimal_sep: char, parse_asterisk: bool) -> Result<Vec<Vec<Cell>>, TransformError> {
    let sep = DelimitedSepConfig { delimiter, decimal_sep, thousands_override: None };
    Ok(parse_delimited_text_and_raw_with_blanks(text, sep, parse_asterisk, curvebook_doc::SentinelMapping::default(), false, false, false)?.0)
}

type ParsedGridWithRaw = (Vec<Vec<Cell>>, Vec<Vec<(String, bool)>>, Vec<Vec<Option<String>>>);
type ParsedDelimitedWithWarnings = (Vec<Vec<Cell>>, Vec<Vec<(String, bool)>>, Vec<String>);

fn parse_delimited_text_and_raw_with_blanks(
    text: &str,
    sep: DelimitedSepConfig,
    parse_asterisk: bool,
    mapping: curvebook_doc::SentinelMapping<'_>,
    preserve_blank_lines: bool,
    retain_raw: bool,
    retain_raw_if_leading_zero: bool,
) -> Result<ParsedDelimitedWithWarnings, TransformError> {
    let conflicts = find_conflicting_sentinels(mapping.missing, mapping.excluded);
    if !conflicts.is_empty() {
        return Err(TransformError::InvalidSpec { message: format!("conflicting missing and excluded sentinel token(s): {}", conflicts.join(", ")) });
    }
    let DelimitedSepConfig { delimiter, decimal_sep, thousands_override } = sep;
    if decimal_sep != '.' && decimal_sep != ',' {
        return Err(TransformError::InvalidSpec { message: format!("unsupported decimal separator `{decimal_sep}` (expected '.' or ',')") });
    }
    let max_cols = MAX_DATA_SETS.saturating_mul(MAX_SUBCOLUMNS);
    let max_cells = MAX_IMPORT_CELLS;

    let mut raw_rows: Vec<Vec<DelimitedField>> = Vec::new();
    let mut current_row: Vec<DelimitedField> = Vec::new();
    let mut total_cells = 0_usize;
    let scan_opts = DelimitedScanOptions { delimiter, quote_char: (delimiter != '"').then_some('"') };

    scan_delimited(text, scan_opts, |field| {
        // Live-link row_window operates on 0-based raw source rows (matching preview/unlinked CSV
        // parsing), whereas unit helper `parse_delimited_text` preserves legacy blank-line skipping.
        if !preserve_blank_lines && field.end_of_record && field.field_index == 0 && !field.quoted && field.text.is_empty() {
            return Ok(());
        }
        if current_row.len() >= max_cols {
            return Err(TransformError::InvalidSpec { message: format!("delimited column count exceeds limit {max_cols}") });
        }
        let next_total = total_cells.saturating_add(1);
        if next_total > max_cells {
            return Err(TransformError::InvalidSpec { message: format!("delimited cell count exceeds limit {max_cells}") });
        }
        total_cells = next_total;
        let end_of_record = field.end_of_record;
        current_row.push(field);
        if end_of_record {
            if raw_rows.len() >= MAX_ROWS {
                return Err(TransformError::InvalidSpec { message: format!("delimited row count exceeds limit {MAX_ROWS}") });
            }
            raw_rows.push(std::mem::take(&mut current_row));
        }
        Ok(())
    })
    .map_err(|err| match err {
        DelimitedVisitorError::Syntax(s) => map_delimited_scan_error(s),
        DelimitedVisitorError::Callback(e) => e,
    })?;

    let (eff_decimal, thousands, overrode_comma_decimal_to_dot) = match thousands_override {
        Some(explicit) => (decimal_sep, explicit.filter(|&sep| sep != decimal_sep), false),
        None => {
            let resolved = curvebook_doc::resolve_delimited_number_separators(
                raw_rows.iter().take(128).flat_map(|row| row.iter().map(|f| f.text.as_str())),
                delimiter,
                decimal_sep,
            );
            (resolved.decimal_separator, resolved.thousands_separator, resolved.overrode_comma_decimal_to_dot)
        }
    };
    let mut warnings = Vec::new();
    if overrode_comma_decimal_to_dot {
        warnings.push(String::from(
            "Detected dot-decimal values in pasted/imported block under a comma-decimal locale; parsed numbers using `.` as the decimal separator.",
        ));
    }
    let default_sentinels;
    let sentinels: &[String] = if mapping.missing.is_empty() {
        default_sentinels = default_missing_sentinels();
        &default_sentinels
    } else {
        mapping.missing
    };
    let eff_mapping = curvebook_doc::SentinelMapping { missing: sentinels, excluded: mapping.excluded };
    let keep_raw = retain_raw
        || (retain_raw_if_leading_zero
            && raw_rows.iter().any(|row| row.iter().any(|f| curvebook_doc::is_leading_zero_integer_token(&f.text, parse_asterisk))));
    let mut cell_rows = Vec::with_capacity(raw_rows.len());
    let mut raw_text_rows = if keep_raw { Vec::with_capacity(raw_rows.len()) } else { Vec::new() };
    let mut dl_tokens: Vec<String> = Vec::new();
    for row in raw_rows {
        let mut cells = Vec::with_capacity(row.len());
        let mut raws = if keep_raw { Vec::with_capacity(row.len()) } else { Vec::new() };
        for field in row {
            let t = field.text.trim();
            if !field.quoted
                && looks_like_detection_limit_token(t)
                && !is_delimited_missing_sentinel(t, sentinels)
                && !is_delimited_missing_sentinel(t, mapping.excluded)
                && dl_tokens.len() < 8
                && !dl_tokens.iter().any(|x| x == t)
            {
                dl_tokens.push(t.to_owned());
            }
            cells.push(parse_delimited_field_cell_with_sentinels(
                &field.text,
                field.quoted,
                eff_decimal,
                thousands,
                parse_asterisk,
                eff_mapping,
                curvebook_doc::CellParseMode::Numeric,
            ));
            if keep_raw {
                raws.push((field.text, field.quoted));
            }
        }
        cell_rows.push(cells);
        if keep_raw {
            raw_text_rows.push(raws);
        }
    }
    if !dl_tokens.is_empty() {
        warnings.push(format!("Retained detection-limit token(s) as text for review: {}.", dl_tokens.join(", ")));
    }
    Ok((cell_rows, raw_text_rows, warnings))
}

struct Stage2TargetContext<'a> {
    target: &'a DataSheet,
    placement: &'a curvebook_doc::ImportPlacementSpec,
    filter: &'a ImportFilterSpec,
    opts: &'a ImportPipelineOptions,
    info_sheet: Option<&'a InfoSheet>,
    needs_literal_reparse: bool,
    promote_first_row_header: bool,
    promote_post_transpose_header: bool,
    has_titled_rows: bool,
    decimal_separator: char,
    unstack_level_order: Option<&'a [String]>,
}

fn apply_stage2_filter(
    mut grid: Vec<Vec<Cell>>,
    mut raw_fields: Vec<Vec<(String, bool)>>,
    mut xlsx_leading_zero: Vec<Vec<Option<String>>>,
    header_row: &mut Vec<Cell>,
    row_headers: &mut Vec<Cell>,
    warnings: &mut Vec<String>,
    ctx: &Stage2TargetContext<'_>,
) -> Result<Vec<Vec<Cell>>, TransformError> {
    let filter = ctx.filter;
    let opts = ctx.opts;
    let info_sheet = ctx.info_sheet;
    apply_stage2_windows(
        &mut Stage2Buffers { grid: &mut grid, raw_fields: &mut raw_fields, xlsx_leading_zero: &mut xlsx_leading_zero, header_row, row_headers },
        filter.row_window,
        filter.col_window,
    )?;

    if ctx.promote_first_row_header
        && header_row.is_empty()
        && let Some(mut parsed_hdr) = grid.try_remove(0)
    {
        let lz_hdr = xlsx_leading_zero.try_remove(0);
        *header_row = if let Some(raw_hdr) = raw_fields.try_remove(0) {
            raw_hdr.into_iter().map(|(raw, _)| headers::raw_header_token_to_cell(&raw)).collect()
        } else {
            if let Some(lz_row) = lz_hdr {
                for (cell, lz) in parsed_hdr.iter_mut().zip(lz_row) {
                    if let Some(raw) = lz {
                        *cell = Cell::text(raw);
                    }
                }
            }
            parsed_hdr
        };
        let _ = row_headers.try_remove(0);
    }

    if let Some(ref row_match) = filter.row_match {
        // `row_match.column` counts the raw source columns, so the row-title column takes part in the match.
        let prepended_row_titles = ctx.has_titled_rows && !row_headers.is_empty();
        if prepended_row_titles {
            for (row, title) in grid.iter_mut().zip(std::mem::take(row_headers)) {
                row.insert(0, title);
            }
            for lz_row in &mut xlsx_leading_zero {
                lz_row.insert(0, None);
            }
            if !header_row.is_empty() {
                header_row.insert(0, Cell::empty());
            }
        }
        (grid, raw_fields, xlsx_leading_zero) = apply_stage2_row_match(grid, raw_fields, xlsx_leading_zero, row_match, header_row, row_headers)?;
        if prepended_row_titles {
            *row_headers = pop_promoted_row_headers(&mut grid, &mut xlsx_leading_zero);
            let _ = header_row.try_remove(0);
        }
    }

    if !ctx.needs_literal_reparse && !ctx.promote_post_transpose_header {
        raw_fields.clear();
        xlsx_leading_zero.clear();
    }

    apply_stage2_decimation(
        &mut Stage2Buffers { grid: &mut grid, raw_fields: &mut raw_fields, xlsx_leading_zero: &mut xlsx_leading_zero, header_row, row_headers },
        filter.decimate_every_k,
    )?;

    if let Some(group_col) = filter.unstack_group_column {
        let (unstacked, hdr) = unstack_grid_by_group(&grid, group_col, ctx.unstack_level_order)?;
        grid = unstacked;
        raw_fields.clear();
        xlsx_leading_zero.clear();
        *header_row = hdr;
        row_headers.clear();
    }

    if let Some((base_col, op)) = opts.baseline.or(filter.baseline) {
        if !row_headers.is_empty() {
            let mut kept_headers = Vec::with_capacity(row_headers.len());
            for (row, hdr) in grid.iter().zip(std::mem::take(row_headers)) {
                if !row.iter().all(Cell::is_empty) {
                    kept_headers.push(hdr);
                }
            }
            *row_headers = kept_headers;
        }
        apply_grid_baseline(&mut grid, base_col, op)?;
        raw_fields.clear();
        xlsx_leading_zero.clear();
    }

    if ctx.promote_post_transpose_header && header_row.is_empty() && row_headers.is_empty() {
        if !raw_fields.is_empty() {
            *row_headers = raw_fields.iter().map(|r| r.first().map_or_else(Cell::empty, |(raw, _)| headers::raw_header_token_to_cell(raw))).collect();
        } else if !xlsx_leading_zero.is_empty() {
            *row_headers = collect_xlsx_post_transpose_headers(&grid, &xlsx_leading_zero);
        }
    }

    if ctx.needs_literal_reparse && (!raw_fields.is_empty() || !xlsx_leading_zero.is_empty()) {
        let raw_header_offset = usize::from(ctx.promote_post_transpose_header && header_row.is_empty());
        let reparse_input = LiteralReparseInput {
            target: ctx.target,
            placement: ctx.placement,
            header_row,
            raw_fields: &raw_fields,
            xlsx_leading_zero: &xlsx_leading_zero,
            parse_asterisk: filter.parse_asterisk_exclusions,
            raw_header_offset,
        };
        reparse_target_literal_text_columns(&reparse_input, &mut grid, warnings);
        raw_fields.clear();
        xlsx_leading_zero.clear();
    } else if !raw_fields.is_empty() || !xlsx_leading_zero.is_empty() {
        raw_fields.clear();
        xlsx_leading_zero.clear();
    }

    if let Some(pred) = opts.exclude_row_predicate.as_deref().or(filter.exclude_row_predicate.as_deref()) {
        apply_row_exclusion_predicate(&mut grid, header_row, pred, info_sheet)?;
    }

    apply_filter_pattern(&mut grid, filter.filter_pattern.as_deref(), ctx.decimal_separator);

    for &(r, c) in &opts.exclude_coords {
        if let Some(cell) = grid.get_mut(r).and_then(|row| row.get_mut(c)) {
            cell.excluded = true;
        }
    }

    Ok(grid)
}

fn apply_stage2_row_match(
    grid: Vec<Vec<Cell>>,
    raw_fields: Vec<Vec<(String, bool)>>,
    xlsx_leading_zero: Vec<Vec<Option<String>>>,
    row_match: &curvebook_doc::ColumnEqualsFilter,
    header_row: &mut Vec<Cell>,
    row_headers: &mut Vec<Cell>,
) -> Result<ParsedGridWithRaw, TransformError> {
    let max_width = grid.iter().map(Vec::len).max().unwrap_or(0);
    if !grid.is_empty() && row_match.column >= max_width {
        return Err(TransformError::InvalidSpec {
            message: format!("row_match.column {} out of bounds for grid with {max_width} column(s)", row_match.column),
        });
    }
    let needle = row_match.equals.trim();
    let has_raw = !raw_fields.is_empty();
    let has_lz = !xlsx_leading_zero.is_empty();
    let has_row_headers = !row_headers.is_empty();
    let mut kept = Vec::with_capacity(grid.len());
    let mut kept_raw = if has_raw { Vec::with_capacity(raw_fields.len()) } else { Vec::new() };
    let mut kept_lz = if has_lz { Vec::with_capacity(xlsx_leading_zero.len()) } else { Vec::new() };
    let mut kept_row_headers = if has_row_headers { Vec::with_capacity(row_headers.len()) } else { Vec::new() };
    let mut raw_iter = raw_fields.into_iter();
    let mut lz_iter = xlsx_leading_zero.into_iter();
    let mut hdr_iter = std::mem::take(row_headers).into_iter();
    for mut row in grid {
        let raw_row_opt = raw_iter.next();
        let lz_row_opt = lz_iter.next();
        let hdr_opt = hdr_iter.next();
        let matches = raw_row_opt
            .as_ref()
            .and_then(|r| r.get(row_match.column))
            .map(|(raw, _)| raw.trim() == needle)
            .or_else(|| lz_row_opt.as_ref().and_then(|r| r.get(row_match.column)).and_then(Option::as_deref).map(|lz| lz.trim() == needle))
            .unwrap_or_else(|| row.get(row_match.column).is_some_and(|cell| cell_display_trimmed(cell) == needle));
        if !matches {
            continue;
        }
        if row_match.drop_column {
            let _ = row.try_remove(row_match.column);
        }
        kept.push(row);
        if let Some(mut raw_row) = raw_row_opt {
            if row_match.drop_column {
                let _ = raw_row.try_remove(row_match.column);
            }
            kept_raw.push(raw_row);
        }
        if let Some(mut lz_row) = lz_row_opt {
            if row_match.drop_column {
                let _ = lz_row.try_remove(row_match.column);
            }
            kept_lz.push(lz_row);
        }
        if let Some(hdr) = hdr_opt {
            kept_row_headers.push(hdr);
        }
    }
    if has_row_headers {
        *row_headers = kept_row_headers;
    }
    if row_match.drop_column {
        let _ = header_row.try_remove(row_match.column);
    }
    Ok((kept, if has_raw { kept_raw } else { Vec::new() }, if has_lz { kept_lz } else { Vec::new() }))
}

fn contains_ignore_case(haystack: &str, needle_lower: &str) -> bool {
    if needle_lower.is_empty() {
        return true;
    }
    if haystack.is_ascii() && needle_lower.is_ascii() {
        let nb = needle_lower.as_bytes();
        haystack.as_bytes().windows(nb.len()).any(|w| w.eq_ignore_ascii_case(nb))
    } else {
        haystack.to_lowercase().contains(needle_lower)
    }
}

fn apply_filter_pattern(grid: &mut [Vec<Cell>], pattern: Option<&str>, decimal_separator: char) {
    use std::fmt::Write as _;

    let Some(pat) = pattern.map(str::trim).filter(|s| !s.is_empty()) else {
        return;
    };
    let needle = pat.to_lowercase();
    let mut num_buf = String::with_capacity(32);
    for row in grid.iter_mut() {
        for cell in row.iter_mut() {
            if cell.is_empty() {
                continue;
            }
            let matched = match &cell.value {
                CellValue::Text(s) => contains_ignore_case(s.trim(), &needle),
                CellValue::Number(v) if v.is_finite() => {
                    num_buf.clear();
                    let norm = if *v == 0.0 { 0.0 } else { *v };
                    let _ = write!(&mut num_buf, "{norm}");
                    if decimal_separator == '.' {
                        contains_ignore_case(&num_buf, &needle)
                    } else {
                        let sep_buf = num_buf.replace('.', &decimal_separator.to_string());
                        contains_ignore_case(&sep_buf, &needle)
                    }
                }
                CellValue::Empty | CellValue::Number(_) => false,
            };
            if matched {
                cell.excluded = true;
            }
        }
    }
}

/// Remove the fields of blank source lines, leaving empty rows that [`flatten_rows_for_wrap`] drops.
/// In single-column text only trailing lines count as blank; an earlier empty line is a missing value.
fn clear_blank_source_lines(grid: &mut [Vec<Cell>], raw_fields: &[Vec<(String, bool)>]) {
    let is_blank = |raw: &[(String, bool)]| raw.iter().all(|(text, quoted)| !quoted && text.trim().is_empty());
    let single_column = raw_fields.iter().all(|raw| raw.len() <= 1);
    let content_end = raw_fields.iter().rposition(|raw| !is_blank(raw)).map_or(0, |last| last + 1);
    for (idx, (row, raw)) in grid.iter_mut().zip(raw_fields).enumerate() {
        if is_blank(raw) && (!single_column || idx >= content_end) {
            row.clear();
        }
    }
}

/// Flatten rows for wrapping. Blank rows are dropped, but empty cells inside a row stay, and in
/// single-column input every row before the last non-blank one stays because it is one value.
fn flatten_rows_for_wrap<T>(mut rows: Vec<Vec<T>>, is_empty_cell: impl Fn(&T) -> bool) -> Vec<T> {
    let is_blank = |row: &Vec<T>| row.iter().all(&is_empty_cell);
    if rows.iter().all(|row| row.len() <= 1) {
        let content_end = rows.iter().rposition(|row| !is_blank(row)).map_or(0, |last| last + 1);
        rows.truncate(content_end);
    } else {
        rows.retain(|row| !is_blank(row));
    }
    rows.into_iter().flatten().collect()
}

/// Reshape a 2D row-major grid by dropping completely blank rows while preserving empty cells
/// inside non-blank rows (and missing values in single-column input), then wrapping the flattened
/// sequence into rows of `values_per_row` (`CB-1675`).
#[must_use]
pub fn wrap_grid_rows_preserving_interior_blanks<T, F>(rows: Vec<Vec<T>>, values_per_row: usize, is_empty_cell: F) -> Vec<Vec<T>>
where
    F: Fn(&T) -> bool,
{
    let per_row = values_per_row.max(1);
    let flat = flatten_rows_for_wrap(rows, is_empty_cell);
    if flat.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::with_capacity(flat.len().div_ceil(per_row));
    let mut iter = flat.into_iter();
    loop {
        let chunk: Vec<T> = iter.by_ref().take(per_row).collect();
        if chunk.is_empty() {
            break;
        }
        out.push(chunk);
    }
    out
}

fn apply_stage3_reshape(
    grid: Vec<Vec<Cell>>,
    reshape: &ImportReshapeMode,
    is_blank_cell: impl Fn(&Cell) -> bool,
) -> Result<Vec<Vec<Cell>>, TransformError> {
    match reshape {
        ImportReshapeMode::None => Ok(grid),
        ImportReshapeMode::ByRows { values_per_row, wrap_after_rows } => {
            let per_row = *values_per_row;
            if per_row == 0 {
                return Err(TransformError::InvalidSpec { message: String::from("reshape.values_per_row must be >= 1") });
            }
            if let Some(0) = wrap_after_rows {
                return Err(TransformError::InvalidSpec { message: String::from("reshape.wrap_after_rows must be >= 1") });
            }
            if let Some(max_rows) = *wrap_after_rows {
                let flat = flatten_rows_for_wrap(grid, is_blank_cell);
                if flat.is_empty() {
                    return Ok(Vec::new());
                }
                let block_cells = per_row
                    .checked_mul(max_rows)
                    .ok_or_else(|| TransformError::InvalidSpec { message: String::from("reshape block size overflow") })?;
                let num_blocks = flat.len().div_ceil(block_cells);
                let out_cols = num_blocks
                    .checked_mul(per_row)
                    .ok_or_else(|| TransformError::InvalidSpec { message: String::from("reshape column count overflow") })?;
                let out_rows = if num_blocks > 1 { max_rows } else { flat.len().div_ceil(per_row) };
                validate_rows(out_rows)?;
                validate_data_sets(out_cols)?;
                check_transform_cell_budget(out_rows.checked_mul(out_cols), "reshaped import")?;
                let mut out = vec![vec![Cell::empty(); out_cols]; out_rows];
                for (idx, cell) in flat.into_iter().enumerate() {
                    let block = idx / block_cells;
                    let rem = idx % block_cells;
                    let r = rem / per_row;
                    let c = block * per_row + (rem % per_row);
                    if let Some(slot) = out.get_mut(r).and_then(|row| row.get_mut(c)) {
                        *slot = cell;
                    }
                }
                Ok(out)
            } else {
                let out = wrap_grid_rows_preserving_interior_blanks(grid, per_row, is_blank_cell);
                if out.is_empty() {
                    return Ok(Vec::new());
                }
                validate_rows(out.len())?;
                validate_data_sets(per_row)?;
                check_transform_cell_budget(out.len().checked_mul(per_row), "reshaped import")?;
                Ok(out)
            }
        }
        ImportReshapeMode::ByColumns { values_per_col } => {
            if let Some(0) = values_per_col {
                return Err(TransformError::InvalidSpec { message: String::from("reshape.values_per_col must be >= 1") });
            }
            let max_cols = grid.iter().map(Vec::len).max().unwrap_or(0);
            if max_cols == 0 {
                return Ok(Vec::new());
            }
            let mut flat = Vec::with_capacity(grid.len().saturating_mul(max_cols));
            for c in 0..max_cols {
                for row in &grid {
                    flat.push(row.get(c).cloned().unwrap_or_else(Cell::empty));
                }
            }
            if flat.is_empty() {
                return Ok(Vec::new());
            }
            if let Some(per_col) = *values_per_col {
                let out_cols = flat.len().div_ceil(per_col);
                let out_rows = per_col.min(flat.len());
                validate_rows(out_rows)?;
                validate_data_sets(out_cols)?;
                check_transform_cell_budget(out_rows.checked_mul(out_cols), "reshaped import")?;
                let mut out = vec![vec![Cell::empty(); out_cols]; out_rows];
                for (idx, cell) in flat.into_iter().enumerate() {
                    let c = idx / per_col;
                    let r = idx % per_col;
                    if let Some(slot) = out.get_mut(r).and_then(|row| row.get_mut(c)) {
                        *slot = cell;
                    }
                }
                Ok(out)
            } else {
                validate_rows(flat.len())?;
                check_transform_cell_budget(Some(flat.len()), "reshaped import")?;
                Ok(flat.into_iter().map(|c| vec![c]).collect())
            }
        }
    }
}

fn cell_display_trimmed(cell: &Cell) -> String {
    match &cell.value {
        CellValue::Text(s) => s.trim().to_owned(),
        CellValue::Number(v) if v.is_finite() => {
            let norm = if *v == 0.0 { 0.0 } else { *v };
            format!("{norm}")
        }
        CellValue::Empty | CellValue::Number(_) => String::new(),
    }
}

fn unstack_grid_by_group(
    grid: &[Vec<Cell>],
    group_col: usize,
    preferred_level_order: Option<&[String]>,
) -> Result<(Vec<Vec<Cell>>, Vec<Cell>), TransformError> {
    let non_blank: Vec<&Vec<Cell>> = grid.iter().filter(|row| !row.iter().all(Cell::is_empty)).collect();
    let max_width = non_blank.iter().map(|r| r.len()).max().unwrap_or(0);
    if !non_blank.is_empty() && max_width > 2 {
        return Err(TransformError::InvalidSpec {
            message: format!(
                "unstack_group_column requires a 2-column (group, value) window, found {max_width} columns; narrow with col_window first"
            ),
        });
    }
    if !non_blank.is_empty() && max_width < 2 {
        return Err(TransformError::InvalidSpec {
            message: String::from("unstack_group_column requires at least one value column alongside the group column"),
        });
    }

    let mut group_order: Vec<String> = Vec::new();
    let mut buckets: BTreeMap<String, Vec<Cell>> = BTreeMap::new();

    for row in non_blank {
        let Some(g_cell) = row.get(group_col) else {
            return Err(TransformError::InvalidSpec { message: format!("unstack_group_column {group_col} out of bounds") });
        };
        if g_cell.excluded {
            continue;
        }
        let key = match &g_cell.value {
            CellValue::Text(s) => s.trim().to_owned(),
            CellValue::Number(v) if v.is_finite() => {
                let norm = if *v == 0.0 { 0.0 } else { *v };
                format!("{norm}")
            }
            _ => continue,
        };
        if key.is_empty() {
            continue;
        }
        let val_cell = row.iter().enumerate().find(|&(idx, _)| idx != group_col).map_or_else(Cell::empty, |(_, c)| c.clone());
        if !buckets.contains_key(&key) {
            group_order.push(key.clone());
        }
        buckets.entry(key).or_default().push(val_cell);
    }

    if let Some(pref) = preferred_level_order {
        let rank = |k: &str| pref.iter().position(|lvl| lvl == k).unwrap_or(usize::MAX);
        group_order.sort_by_key(|k| rank(k));
    }

    let max_rows = buckets.values().map(Vec::len).max().unwrap_or(0);
    let cols = group_order.len();
    validate_rows(max_rows)?;
    validate_data_sets(cols)?;
    check_transform_cell_budget(max_rows.checked_mul(cols), "unstacked grid")?;
    let mut out = vec![vec![Cell::empty(); cols]; max_rows];
    for (c, key) in group_order.iter().enumerate() {
        if let Some(vals) = buckets.get(key) {
            for (out_row, cell) in out.iter_mut().zip(vals.iter()) {
                if let Some(slot) = out_row.get_mut(c) {
                    *slot = cell.clone();
                }
            }
        }
    }
    let header = group_order.into_iter().map(Cell::text).collect();
    Ok((out, header))
}

fn apply_grid_baseline(grid: &mut Vec<Vec<Cell>>, base_col: usize, op: BaselineOperation) -> Result<(), TransformError> {
    grid.retain(|row| !row.iter().all(Cell::is_empty));
    for row in grid.iter_mut() {
        let Some(base_val) = row.get(base_col).and_then(Cell::active_number) else {
            return Err(TransformError::InvalidInput { message: format!("baseline column {base_col} missing active numeric value") });
        };
        for cell in row.iter_mut() {
            let Some(v) = cell.value.finite_f64() else {
                continue;
            };
            cell.value = match crate::ops::normalize_baseline::apply_baseline_op(v, base_val, op) {
                Some(res) => CellValue::from_finite_or_empty(res),
                None => CellValue::Empty,
            };
        }
    }
    Ok(())
}

/// Header/label lookup tables built once per grid so variable resolution is `O(1)`.
/// Lookup order and first-match semantics mirror a linear scan: exact header text, then
/// Unicode case-insensitive header text, then case-insensitive default column label.
struct ImportColumnIndex {
    exact: HashMap<String, usize>,
    folded: HashMap<String, usize>,
    labels: HashMap<String, usize>,
}

impl ImportColumnIndex {
    fn new(header_row: &[Cell], col_labels: &[String]) -> Self {
        let mut exact = HashMap::new();
        let mut folded = HashMap::new();
        for (pos, cell) in header_row.iter().enumerate() {
            if let Some(text) = cell.active_text() {
                let t = text.trim();
                exact.entry(t.to_owned()).or_insert(pos);
                folded.entry(t.to_lowercase()).or_insert(pos);
            }
        }
        let mut labels = HashMap::new();
        for (pos, lbl) in col_labels.iter().enumerate() {
            labels.entry(lbl.to_lowercase()).or_insert(pos);
        }
        Self { exact, folded, labels }
    }

    fn resolve(&self, name: &str) -> Option<usize> {
        let needle = name.trim();
        self.exact
            .get(needle)
            .or_else(|| {
                let lowered = needle.to_lowercase();
                self.folded.get(&lowered).or_else(|| self.labels.get(&lowered))
            })
            .copied()
    }
}

struct ImportGridEnv<'a> {
    grid: &'a [Vec<Cell>],
    index: &'a ImportColumnIndex,
    col_labels: &'a [String],
    info_sheet: Option<&'a InfoSheet>,
}

impl FormulaContext for ImportGridEnv<'_> {
    fn row_count(&self) -> usize {
        self.grid.len()
    }

    fn resolve_column_index(&self, name: &str) -> Option<usize> {
        self.index.resolve(name)
    }

    fn column_count(&self) -> usize {
        self.col_labels.len()
    }

    fn column_values(&self, col_idx: usize) -> Option<Vec<FormulaValue>> {
        if col_idx >= self.col_labels.len() {
            return None;
        }
        Some(self.grid.iter().map(|row| row.get(col_idx).map_or(FormulaValue::Missing, FormulaValue::from_cell)).collect())
    }

    fn resolve_info_constant(&self, name: &str) -> Option<FormulaValue> {
        ScalarEnv::new(Vec::new(), self.info_sheet).resolve_info_constant(name)
    }
}

fn apply_row_exclusion_predicate(
    grid: &mut [Vec<Cell>],
    header_row: &[Cell],
    pred: &str,
    info_sheet: Option<&InfoSheet>,
) -> Result<(), TransformError> {
    let expr = parse_formula(pred)?;
    if grid.is_empty() {
        return Ok(());
    }
    let col_count = grid.iter().map(Vec::len).max().unwrap_or(0).max(header_row.len());
    let col_labels: Vec<String> = (0..col_count).map(default_column_label).collect();
    let index = ImportColumnIndex::new(header_row, &col_labels);
    let flags = {
        let env = ImportGridEnv { grid, index: &index, col_labels: &col_labels, info_sheet };
        eval_column_expr(&expr, &env)?
    };
    for (row, val) in grid.iter_mut().zip(flags) {
        if val.as_bool() == Some(true) {
            for cell in row.iter_mut() {
                cell.excluded = true;
            }
        }
    }
    Ok(())
}

fn collapse_contiguous_blank_rows_with_headers(grid: Vec<Vec<Cell>>, row_headers: &mut Vec<Cell>) -> Vec<Vec<Cell>> {
    let has_headers = !row_headers.is_empty();
    let mut out = Vec::with_capacity(grid.len());
    let mut kept_headers = if has_headers { Vec::with_capacity(row_headers.len()) } else { Vec::new() };
    let mut hdr_iter = std::mem::take(row_headers).into_iter();
    let mut prev_blank = false;
    for row in grid {
        let hdr_opt = hdr_iter.next();
        let is_blank = row.iter().all(Cell::is_empty);
        if is_blank && prev_blank {
            continue;
        }
        prev_blank = is_blank;
        out.push(row);
        if let Some(hdr) = hdr_opt {
            kept_headers.push(hdr);
        }
    }
    if has_headers {
        *row_headers = kept_headers;
    }
    out
}

fn place_grid(
    target: &mut DataSheet,
    grid: &[Vec<Cell>],
    mode: PlacementMode,
    anchor: CellCoord,
) -> Result<(SheetCellRange, Option<Vec<CellCoord>>), TransformError> {
    let existing_rows = target.archetype.row_count();
    let start_row = match mode {
        PlacementMode::Overwrite | PlacementMode::InsertRows => anchor.row,
        PlacementMode::AppendRows => {
            if matches!(&target.archetype, TableArchetype::Xy(xy) if matches!(xy.x_mode, XColumnMode::GeneratedSequence { .. })) {
                existing_rows
            } else {
                curvebook_doc::sheet_populated_row_count(target)
            }
        }
        PlacementMode::AppendColumns => anchor.row,
    };
    let start_col = match mode {
        PlacementMode::AppendColumns => target.archetype.column_count(),
        _ => anchor.col,
    };
    let anchor_subs = subcolumns_at_column(&target.archetype, start_col);
    if anchor.subcol >= anchor_subs {
        return Err(TransformError::InvalidSpec {
            message: format!("anchor.subcol {} out of bounds for target subcolumn count {anchor_subs}", anchor.subcol),
        });
    }
    let max_row_width = grid.iter().map(Vec::len).max().unwrap_or(0);
    if grid.is_empty() || max_row_width == 0 {
        let pos = CellCoord::new(start_row, start_col, anchor.subcol);
        return Ok((SheetCellRange::new(pos, pos), Some(Vec::new())));
    }

    let needed_rows =
        if mode == PlacementMode::InsertRows { existing_rows.max(start_row).checked_add(grid.len()) } else { start_row.checked_add(grid.len()) }
            .ok_or_else(|| TransformError::InvalidSpec { message: String::from("target row offset overflow") })?;
    let needed_cols = validate_grid_col_bounds(&target.archetype, start_col, anchor.subcol, max_row_width)?;
    let target_rows = existing_rows.max(needed_rows);
    let min_cols = needed_cols.max(target.archetype.column_count());
    ensure_sheet_columns(&mut target.archetype, min_cols, target_rows)?;
    if mode == PlacementMode::InsertRows && start_row < existing_rows {
        target.shift_rows_down(start_row, grid.len(), existing_rows);
        target.exclusion_notes.sort_by_key(|n| n.coord);
        target.plate_well_origins.sort_by_key(|o| o.coord);
    }

    let track_origins = !target.plate_well_origins.is_empty();
    let track_notes = mode == PlacementMode::Overwrite && !target.exclusion_notes.is_empty();
    let mut overwritten_coords = BTreeSet::new();
    let mut written_coords = Vec::new();
    let mut end_col_sub = (start_col, anchor.subcol);
    for (dr, row_cells) in grid.iter().enumerate() {
        let r = start_row + dr;
        let mut col = start_col;
        let mut subcol = anchor.subcol;
        for (dc, cell) in row_cells.iter().enumerate() {
            if dc > 0 {
                let col_subs = subcolumns_at_column(&target.archetype, col);
                subcol += 1;
                if subcol >= col_subs {
                    col = col.checked_add(1).ok_or_else(|| TransformError::InvalidSpec { message: String::from("target column offset overflow") })?;
                    subcol = 0;
                }
            }
            let coord = CellCoord::new(r, col, subcol);
            if let Some(slot) = target.archetype.data_cell_mut(coord) {
                *slot = cell.clone();
                written_coords.push(coord);
                if track_origins || track_notes {
                    overwritten_coords.insert(coord);
                }
                if (col, subcol) > end_col_sub {
                    end_col_sub = (col, subcol);
                }
            }
        }
    }
    if !overwritten_coords.is_empty() {
        target.plate_well_origins.retain(|o| !overwritten_coords.contains(&o.coord));
        if track_notes {
            target.exclusion_notes.retain(|n| !overwritten_coords.contains(&n.coord));
        }
    }

    if let TableArchetype::MultipleVariables(mv) = &mut target.archetype {
        for col in start_col..=end_col_sub.0 {
            if let Some(var) = mv.variables.get_mut(col) {
                var.refresh_inferred_role();
            }
        }
    }
    target.prune_stale_exclusion_notes();
    target.prune_stale_cell_metadata();

    let is_ragged = grid.iter().any(|row| row.len() != max_row_width);
    let owned_cells = is_ragged.then(|| {
        written_coords.sort_unstable();
        written_coords.dedup();
        written_coords
    });
    Ok((
        SheetCellRange::new(
            CellCoord::new(start_row, start_col, anchor.subcol),
            CellCoord::new(start_row + grid.len() - 1, end_col_sub.0, end_col_sub.1),
        ),
        owned_cells,
    ))
}

/// Number of leading source columns that feed the X, time or slice column of `arch` instead of its data sets.
fn row_key_width(arch: &TableArchetype, has_titled_rows: bool) -> usize {
    match arch {
        TableArchetype::Xy(t) => t.x_mode.subcolumn_count(),
        TableArchetype::Survival(_) => 1,
        // Row titles already fill the slice labels.
        TableArchetype::PartsOfWhole(_) => usize::from(!has_titled_rows),
        TableArchetype::Column(_)
        | TableArchetype::Grouped(_)
        | TableArchetype::Contingency(_)
        | TableArchetype::MultipleVariables(_)
        | TableArchetype::Nested(_) => 0,
    }
}

fn row_label_text(cell: &Cell) -> String {
    truncate_utf8_to_bytes(&cell_display_trimmed(cell), MAX_TITLE_BYTES).to_owned()
}

fn write_row_keys(arch: &mut TableArchetype, start_row: usize, row_keys: Vec<Vec<Cell>>) {
    match arch {
        // Generated X values are computed from the table's own start and step.
        TableArchetype::Xy(t) if !matches!(t.x_mode, XColumnMode::GeneratedSequence { .. }) => {
            for (slots, keys) in t.x_cells.iter_mut().skip(start_row).zip(row_keys) {
                for (slot, cell) in slots.iter_mut().zip(keys) {
                    *slot = cell;
                }
            }
        }
        TableArchetype::Survival(t) => {
            for (slot, keys) in t.times.iter_mut().skip(start_row).zip(row_keys) {
                *slot = keys.into_iter().next().unwrap_or_else(Cell::empty);
            }
        }
        TableArchetype::PartsOfWhole(t) => {
            for (slot, keys) in t.slice_labels.iter_mut().skip(start_row).zip(row_keys) {
                *slot = keys.first().map(row_label_text).unwrap_or_default();
            }
        }
        _ => {}
    }
}

fn subcolumns_at_column(arch: &TableArchetype, col: usize) -> usize {
    match arch {
        TableArchetype::Xy(t) => t.y_subcolumn_mode.subcolumn_count().max(1),
        TableArchetype::Column(t) => t.subcolumn_mode.subcolumn_count().max(1),
        TableArchetype::Grouped(t) => t.subcolumn_mode.subcolumn_count().max(1),
        TableArchetype::Nested(t) => t
            .groups
            .get(col)
            .map_or_else(|| t.groups.first().map_or(1, NestedGroupColumn::biological_unit_count), NestedGroupColumn::biological_unit_count)
            .max(1),
        _ => 1,
    }
}

fn advance_col_sub(arch: &TableArchetype, base_col: usize, base_sub: usize, offset: usize) -> Result<(usize, usize), TransformError> {
    let overflow = || TransformError::InvalidSpec { message: String::from("target column/subcolumn offset overflow") };
    if let TableArchetype::Nested(t) = arch {
        let default_units = t.groups.first().map_or(1, NestedGroupColumn::biological_unit_count).max(1);
        let mut col = base_col;
        let mut cur_sub = base_sub;
        let mut rem = offset;
        while let Some(group) = t.groups.get(col)
            && rem > 0
        {
            let cap = group.biological_unit_count().max(1);
            let avail = cap.saturating_sub(cur_sub);
            if rem < avail {
                return Ok((col, cur_sub + rem));
            }
            rem -= avail;
            col = col.checked_add(1).ok_or_else(overflow)?;
            cur_sub = 0;
        }
        if rem == 0 {
            return Ok((col, cur_sub));
        }
        let flat = cur_sub.checked_add(rem).ok_or_else(overflow)?;
        let final_col = col.checked_add(flat / default_units).ok_or_else(overflow)?;
        return Ok((final_col, flat % default_units));
    }
    let subs_per_col = subcolumns_at_column(arch, base_col);
    if subs_per_col <= 1 {
        let col = base_col.checked_add(offset).ok_or_else(overflow)?;
        Ok((col, 0))
    } else {
        let flat = base_sub.checked_add(offset).ok_or_else(overflow)?;
        let col = base_col.checked_add(flat / subs_per_col).ok_or_else(overflow)?;
        Ok((col, flat % subs_per_col))
    }
}

fn validate_grid_col_bounds(arch: &TableArchetype, base_col: usize, base_sub: usize, width: usize) -> Result<usize, TransformError> {
    if width == 0 {
        return Ok(arch.column_count());
    }
    let (end_col, _) = advance_col_sub(arch, base_col, base_sub, width - 1)?;
    end_col.checked_add(1).ok_or_else(|| TransformError::InvalidSpec { message: String::from("target column/subcolumn offset overflow") })
}

fn set_column_title_if_possible(arch: &mut TableArchetype, col: usize, title: &str) {
    match arch {
        TableArchetype::Xy(t) => {
            if let Some(ds) = t.data_sets.get_mut(col) {
                ds.title = title.to_owned();
            }
        }
        TableArchetype::Column(t) => {
            if let Some(ds) = t.data_sets.get_mut(col) {
                ds.title = title.to_owned();
            }
        }
        TableArchetype::Grouped(t) => {
            if let Some(ds) = t.data_sets.get_mut(col) {
                ds.title = title.to_owned();
            }
        }
        TableArchetype::Contingency(t) => {
            if let Some(ds) = t.data_sets.get_mut(col) {
                ds.title = title.to_owned();
            }
        }
        TableArchetype::Survival(t) => {
            if let Some(ds) = t.cohorts.get_mut(col) {
                ds.title = title.to_owned();
            }
        }
        TableArchetype::PartsOfWhole(t) => {
            if let Some(ds) = t.data_sets.get_mut(col) {
                ds.title = title.to_owned();
            }
        }
        TableArchetype::MultipleVariables(mv) => {
            if let Some(var) = mv.variables.get_mut(col) {
                var.title = title.to_owned();
            }
        }
        TableArchetype::Nested(t) => {
            if let Some(grp) = t.groups.get_mut(col) {
                grp.title = title.to_owned();
            }
        }
    }
}

fn validate_propagated_headers(
    header_row: &[Cell],
    header_col_limit: usize,
    arch: &TableArchetype,
    import_layout: bool,
) -> Result<Vec<Option<String>>, TransformError> {
    let is_group_header = subcolumns_at_column(arch, 0) > 1 || matches!(arch, TableArchetype::Nested(_));
    let mut titles = Vec::with_capacity(header_col_limit.min(header_row.len()));
    for hdr in header_row.iter().take(header_col_limit) {
        let title_opt = headers::header_cell_title(hdr).map(|title| {
            if !import_layout || !is_group_header {
                return title;
            }
            if let TableArchetype::Nested(nested) = arch
                && let Some((base, _)) = title.rsplit_once(':')
            {
                let base_t = base.trim();
                let group_shares_prefix = nested.groups.iter().any(|g| {
                    g.subcolumn_titles.len() >= 2
                        && g.subcolumn_titles.iter().any(|s| s == &title)
                        && g.subcolumn_titles.iter().any(|s| s != &title)
                        && g.subcolumn_titles.iter().all(|s| s.rsplit_once(':').is_some_and(|(b, _)| b.trim() == base_t))
                });
                if group_shares_prefix {
                    return base_t.to_owned();
                }
            }
            headers::strip_known_subcolumn_suffix(&title).trim().to_owned()
        });
        if let Some(ref title) = title_opt {
            validate_title(title)?;
        }
        titles.push(title_opt);
    }
    Ok(titles)
}

fn next_unique_link_id(existing: &[LinkedDataRegion]) -> String {
    let mut seq = existing.len().saturating_add(1);
    loop {
        let candidate = format!("link-{seq}");
        if !existing.iter().any(|r| r.id == candidate) {
            return candidate;
        }
        seq = seq.saturating_add(1);
    }
}

fn format_provenance(spec: &ImportLinkSpec, rows: usize, cols: usize) -> String {
    let origin = match &spec.source {
        LinkSource::Clipboard => String::from("clipboard"),
        LinkSource::InternalSheet { sheet_id, .. } => format!("sheet:{sheet_id}"),
        LinkSource::ExternalDelimitedFile { path, .. } => format!("file:{path}"),
        LinkSource::ExternalXlsx { path, target, .. } => format!("xlsx:{path} ({})", target.display_label()),
    };
    let tx = if spec.placement.transpose { ", transposed" } else { "" };
    format!("Linked {rows}x{cols} from {origin}{tx}")
}

#[cfg(test)]
#[path = "import_tests.rs"]
mod import_pipeline_tests;
