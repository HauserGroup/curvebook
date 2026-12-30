//! Cached preview grid preparation, reshaping, unstacking, and preview table rendering.

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::sync::Arc;

use curvebook_doc::{Cell, CellValue, ImportFilterSpec, SheetCellRange, SheetId, resolve_delimited_number_separators};
use curvebook_format::{CsvOptions, collapse_merged_header_rows};
use curvebook_math::SafeClamp;
use egui::{Context, RichText, Stroke, Ui, vec2};

use crate::UiApp;
use crate::dialogs_canvas::ImportThousandsSeparator;
use crate::egui_shell::Tokens;
use crate::grid_view::{ImportOriginKind, format_cell_display};
use crate::import_state::commit::{extract_datasheet_grid, extract_resultsheet_grid};
use crate::import_state::{
    ImportState, MAX_PREVIEW_PARSE_BYTES, MAX_PREVIEW_PARSE_ROWS, SpreadsheetRowFilterOptions, UnstackGridOptions, UnstackGroupOrder,
    canonical_encoding_id, parse_delimited_records_bounded, slice_delimited_preview_prefix, unstack_cell_grid,
};

use super::super::{ImportWizardPipelineDraft, WizardBlockReshape};
use super::commit::{PreparedWizardImport, extract_delimited_preamble};

const MAX_UNSTACK_PREVIEW_CELLS: usize = 50_000;
const MAX_UNSTACK_COMMIT_CELLS: usize = 500_000;
const WIZARD_PREVIEW_CACHE_KEY: &str = "cb_import_wizard_prepared_preview_v1";
const WIZARD_XLSX_RAW_PREVIEW_CACHE_KEY: &str = "cb_import_wizard_xlsx_raw_preview_v1";
const WIZARD_PREVIEW_BUILD_COUNT_KEY: &str = "cb_import_wizard_preview_build_count_v1";

#[derive(Clone, PartialEq, Eq, Default)]
struct XlsxRawPreviewCacheKey {
    source_fingerprint: (usize, u64, u64),
    xlsx_sheets: Vec<(usize, String, bool)>,
    header_rows: usize,
    has_row_titles: bool,
    skip_rows: usize,
    cell_range: String,
    extract_preamble_info: bool,
    split_by_column: Option<usize>,
    row_filter: SpreadsheetRowFilterOptions,
    propagate_title_header: bool,
    transpose: bool,
    fill_merged_cells: bool,
}

type XlsxRawPreviewResult = Result<Arc<(Vec<Vec<Cell>>, Vec<String>)>, String>;

#[derive(Clone)]
struct CachedXlsxRawPreview {
    key: XlsxRawPreviewCacheKey,
    result: XlsxRawPreviewResult,
}

impl Default for CachedXlsxRawPreview {
    fn default() -> Self {
        Self { key: XlsxRawPreviewCacheKey::default(), result: Ok(Arc::new((Vec::new(), Vec::new()))) }
    }
}

#[derive(Clone, PartialEq, Eq, Default)]
struct WizardPreviewCacheKey {
    mutation_seq: u64,
    locale: String,
    locale_decimal: char,
    locale_thousands: Option<char>,
    wiz_revision: u64,
    origin_kind: ImportOriginKind,
    encoding: &'static str,
    delimiter: char,
    decimal_separator: char,
    thousands_separator: ImportThousandsSeparator,
    header_rows: usize,
    has_row_titles: bool,
    skip_rows: usize,
    cell_range: String,
    extract_preamble_info: bool,
    source_sheet_id: Option<SheetId>,
    source_tab_id: Option<String>,
    source_range: SheetCellRange,
    split_by_column: Option<usize>,
    filter: ImportFilterSpec,
    row_filter: SpreadsheetRowFilterOptions,
    propagate_title_header: bool,
    transpose: bool,
    skip_contiguous_blanks: bool,
    fill_merged_cells: bool,
    xlsx_sheets: Vec<(usize, String, bool)>,
    source_fingerprint: (usize, u64, u64),
    missing_tokens_draft: String,
    excluded_tokens_draft: String,
    extract_info_metadata: bool,
    filter_predicate_draft: String,
    unstack_value_column: Option<usize>,
    block_reshape: WizardBlockReshape,
    plate_values_per_row_draft: String,
    plate_rows_per_dataset_draft: String,
}

#[derive(Clone, Default)]
struct CachedWizardPreview {
    key: WizardPreviewCacheKey,
    prepared: Arc<PreparedWizardImport>,
}

pub(in crate::egui_shell::import_wizard) fn clear_wizard_preview_cache(ctx: &Context) {
    ctx.data_mut(|d| {
        d.remove_temp::<CachedWizardPreview>(egui::Id::unique(WIZARD_PREVIEW_CACHE_KEY));
        d.remove_temp::<CachedXlsxRawPreview>(egui::Id::unique(WIZARD_XLSX_RAW_PREVIEW_CACHE_KEY));
    });
}

#[cfg(any(test, feature = "test-support"))]
pub(in crate::egui_shell::import_wizard) fn wizard_preview_cache_builds(ctx: &Context) -> u64 {
    ctx.data(|d| d.get_temp::<u64>(egui::Id::unique(WIZARD_PREVIEW_BUILD_COUNT_KEY))).unwrap_or(0)
}

fn hash_slice_pair(bytes: &[u8]) -> (u64, u64) {
    let mut h1 = DefaultHasher::new();
    0x517c_c1b7_2722_0a95u64.hash(&mut h1);
    bytes.hash(&mut h1);
    let mut h2 = DefaultHasher::new();
    0x9e37_79b9_7f4a_7c15u64.hash(&mut h2);
    bytes.hash(&mut h2);
    (h1.finish(), h2.finish())
}

fn fingerprint_xlsx_bytes(bytes: &[u8]) -> (usize, u64, u64) {
    const SAMPLE: usize = 1024;
    if bytes.len() <= SAMPLE * 4 {
        let (h1, h2) = hash_slice_pair(bytes);
        return (bytes.len(), h1, h2);
    }
    let mid = bytes.len() / 2;
    let mut h1 = DefaultHasher::new();
    let mut h2 = DefaultHasher::new();
    0x517c_c1b7_2722_0a95u64.hash(&mut h1);
    0x9e37_79b9_7f4a_7c15u64.hash(&mut h2);
    bytes.len().hash(&mut h1);
    bytes.len().hash(&mut h2);
    for chunk in [
        bytes.get(..SAMPLE).unwrap_or(&[]),
        bytes.get(mid..mid.saturating_add(SAMPLE).min(bytes.len())).unwrap_or(&[]),
        bytes.get(bytes.len().saturating_sub(SAMPLE)..).unwrap_or(&[]),
    ] {
        chunk.hash(&mut h1);
        chunk.hash(&mut h2);
    }
    (bytes.len(), h1.finish(), h2.finish())
}

fn preview_row_budget(wiz: &ImportState) -> usize {
    MAX_PREVIEW_PARSE_ROWS.saturating_add(wiz.header_rows.min(16)).saturating_add(64)
}

fn fingerprint_wizard_source(wiz: &ImportState, state: &ImportWizardPipelineDraft) -> (usize, u64, u64) {
    match wiz.origin_kind {
        ImportOriginKind::XlsxWorkbook => fingerprint_xlsx_bytes(&wiz.raw_bytes_cache),
        ImportOriginKind::Clipboard | ImportOriginKind::ExternalDelimitedFile | ImportOriginKind::Reshape => {
            let src_raw = if !state.raw_source_draft.is_empty() { state.raw_source_draft.as_str() } else { wiz.raw_text.as_str() };
            let delim = if wiz.delimiter == '\0' { '\t' } else { wiz.delimiter };
            match slice_delimited_preview_prefix(src_raw, delim, '"', preview_row_budget(wiz), MAX_PREVIEW_PARSE_BYTES) {
                Ok(prefix) => {
                    let (h1, h2) = hash_slice_pair(prefix.as_bytes());
                    (src_raw.len(), h1, h2)
                }
                Err(err) => {
                    let (h1, h2) = hash_slice_pair(err.as_bytes());
                    (src_raw.len(), h1 ^ 0xdead_beef, h2 ^ 0xbeef_dead)
                }
            }
        }
        ImportOriginKind::InternalDataSheet | ImportOriginKind::InternalResultSheet => (0, 0, 0),
    }
}

fn build_wizard_preview_cache_key(app: &UiApp, wiz: &ImportState, state: &ImportWizardPipelineDraft) -> WizardPreviewCacheKey {
    let xlsx_sheets = if wiz.origin_kind == ImportOriginKind::XlsxWorkbook {
        wiz.xlsx_sheets.iter().map(|s| (s.index, s.name.clone(), s.selected)).collect()
    } else {
        Vec::new()
    };
    WizardPreviewCacheKey {
        mutation_seq: app.mutation_seq(),
        locale: app.locale.clone(),
        locale_decimal: app.locale_preset.decimal_separator,
        locale_thousands: app.locale_preset.thousands_separator,
        wiz_revision: wiz.revision,
        origin_kind: wiz.origin_kind,
        encoding: canonical_encoding_id(&wiz.encoding),
        delimiter: wiz.delimiter,
        decimal_separator: wiz.decimal_separator,
        thousands_separator: wiz.thousands_separator,
        header_rows: wiz.header_rows,
        has_row_titles: wiz.has_row_titles,
        skip_rows: wiz.skip_rows,
        cell_range: wiz.cell_range.clone(),
        extract_preamble_info: wiz.extract_preamble_info,
        source_sheet_id: wiz.source_sheet_id.clone(),
        source_tab_id: wiz.source_tab_id.clone(),
        source_range: wiz.source_range,
        split_by_column: wiz.split_by_column,
        filter: wiz.filter.clone(),
        row_filter: wiz.row_filter.clone(),
        propagate_title_header: wiz.placement.propagate_title_header,
        transpose: wiz.placement.transpose,
        skip_contiguous_blanks: wiz.placement.skip_contiguous_blanks,
        fill_merged_cells: wiz.reshape.fill_merged_cells,
        xlsx_sheets,
        source_fingerprint: fingerprint_wizard_source(wiz, state),
        missing_tokens_draft: state.missing_tokens_draft.clone(),
        excluded_tokens_draft: state.excluded_tokens_draft.clone(),
        extract_info_metadata: state.extract_info_metadata,
        filter_predicate_draft: state.filter_predicate_draft.clone(),
        unstack_value_column: state.unstack_value_column,
        block_reshape: state.block_reshape,
        plate_values_per_row_draft: state.plate_values_per_row_draft.clone(),
        plate_rows_per_dataset_draft: state.plate_rows_per_dataset_draft.clone(),
    }
}

fn build_xlsx_raw_preview_cache_key(wiz: &ImportState, source_fingerprint: (usize, u64, u64)) -> XlsxRawPreviewCacheKey {
    let xlsx_sheets = wiz.xlsx_sheets.iter().map(|s| (s.index, s.name.clone(), s.selected)).collect();
    XlsxRawPreviewCacheKey {
        source_fingerprint,
        xlsx_sheets,
        header_rows: wiz.header_rows,
        has_row_titles: wiz.has_row_titles,
        skip_rows: wiz.skip_rows,
        cell_range: wiz.cell_range.clone(),
        extract_preamble_info: wiz.extract_preamble_info,
        split_by_column: wiz.split_by_column,
        row_filter: wiz.row_filter.clone(),
        propagate_title_header: wiz.placement.propagate_title_header,
        transpose: wiz.placement.transpose,
        fill_merged_cells: wiz.reshape.fill_merged_cells,
    }
}

fn prepare_xlsx_raw_preview_cached(ctx: &Context, wiz: &ImportState, source_fingerprint: (usize, u64, u64)) -> XlsxRawPreviewResult {
    let raw_key = build_xlsx_raw_preview_cache_key(wiz, source_fingerprint);
    let raw_cache_id = egui::Id::unique(WIZARD_XLSX_RAW_PREVIEW_CACHE_KEY);
    if let Some(cached) = ctx.data(|d| d.get_temp::<CachedXlsxRawPreview>(raw_cache_id))
        && cached.key == raw_key
    {
        return cached.result;
    }
    let result = wiz.preview_xlsx_grid_and_titles_capped(true).map(Arc::new);
    ctx.data_mut(|d| {
        d.insert_temp(raw_cache_id, CachedXlsxRawPreview { key: raw_key, result: result.clone() });
    });
    result
}

fn postprocess_xlsx_preview(wiz: &ImportState, state: &ImportWizardPipelineDraft, raw: XlsxRawPreviewResult) -> PreparedWizardImport {
    let missing_tokens: Vec<&str> = state.missing_tokens_draft.split(',').map(str::trim).filter(|s| !s.is_empty()).collect();
    let pair = match raw {
        Ok(pair) => pair,
        Err(err) => {
            return PreparedWizardImport {
                grid: Vec::new(),
                extracted_kv: Vec::new(),
                extracted_notes: String::new(),
                split_blocks: Vec::new(),
                unstack_warning: None,
                unstack_error: None,
                parse_error: Some(err),
            };
        }
    };
    let (raw_grid, raw_titles) = &*pair;
    let mut grid = raw_grid.clone();
    if !missing_tokens.is_empty() {
        for row in &mut grid {
            for cell in row.iter_mut() {
                if let CellValue::Text(ref s) = cell.value
                    && missing_tokens.iter().any(|m| m.eq_ignore_ascii_case(s.trim()))
                {
                    *cell = Cell::empty();
                }
            }
        }
    }
    let split_blocks = if wiz.split_by_column.is_some() { raw_titles.clone() } else { Vec::new() };
    PreparedWizardImport {
        grid,
        extracted_kv: Vec::new(),
        extracted_notes: String::new(),
        split_blocks,
        unstack_warning: None,
        unstack_error: None,
        parse_error: None,
    }
}

pub(super) fn prepare_wizard_import_preview_cached(
    ctx: &Context,
    app: &UiApp,
    wiz: &ImportState,
    state: &ImportWizardPipelineDraft,
) -> Arc<PreparedWizardImport> {
    let key = build_wizard_preview_cache_key(app, wiz, state);
    let cache_id = egui::Id::unique(WIZARD_PREVIEW_CACHE_KEY);
    if let Some(cached) = ctx.data(|d| d.get_temp::<CachedWizardPreview>(cache_id))
        && cached.key == key
    {
        return cached.prepared;
    }
    let prepared = if wiz.origin_kind == ImportOriginKind::XlsxWorkbook {
        let raw = prepare_xlsx_raw_preview_cached(ctx, wiz, key.source_fingerprint);
        Arc::new(postprocess_xlsx_preview(wiz, state, raw))
    } else {
        Arc::new(prepare_wizard_import_data(app, wiz, state, true))
    };
    let count_id = egui::Id::unique(WIZARD_PREVIEW_BUILD_COUNT_KEY);
    ctx.data_mut(|d| {
        let next = d.get_temp::<u64>(count_id).unwrap_or(0).saturating_add(1);
        d.insert_temp(count_id, next);
        d.insert_temp(cache_id, CachedWizardPreview { key, prepared: Arc::clone(&prepared) });
    });
    prepared
}

fn token_matches_sentinel(trimmed: &str, sentinels: &[&str]) -> bool {
    sentinels.iter().any(|s| s.eq_ignore_ascii_case(trimmed))
}

fn cell_matches_excluded_sentinel(cell: &Cell, excluded_tokens: &[&str]) -> bool {
    if excluded_tokens.is_empty() {
        return false;
    }
    match &cell.value {
        CellValue::Text(s) => token_matches_sentinel(s.trim(), excluded_tokens),
        CellValue::Number(n) => {
            let s = format!("{n}");
            token_matches_sentinel(s.trim(), excluded_tokens)
                || (n.fract() == 0.0 && n.is_finite() && token_matches_sentinel(&format!("{}", *n as i64), excluded_tokens))
        }
        CellValue::Empty => false,
    }
}

fn wizard_csv_options(delim: char, decimal_sep: char, thousands_sep: Option<char>, excluded_sentinels: Vec<String>) -> CsvOptions {
    CsvOptions {
        delimiter: delim,
        quote_char: '"',
        decimal_separator: decimal_sep,
        thousands_separator: thousands_sep.filter(|&sep| sep != decimal_sep),
        header_rows: 0,
        has_row_titles: false,
        parse_asterisk_exclusions: false,
        missing_sentinels: Vec::new(),
        excluded_sentinels,
        ..CsvOptions::csv()
    }
}

pub(super) fn prepare_wizard_import_data(
    app: &UiApp,
    wiz: &ImportState,
    state: &ImportWizardPipelineDraft,
    preview_cap: bool,
) -> PreparedWizardImport {
    let missing_tokens: Vec<&str> = state.missing_tokens_draft.split(',').map(str::trim).filter(|s| !s.is_empty()).collect();
    let excluded_tokens: Vec<&str> =
        state.excluded_tokens_draft.split(',').map(str::trim).filter(|s| !s.is_empty() && !token_matches_sentinel(s, &missing_tokens)).collect();
    let mut extracted_kv = Vec::new();
    let mut extracted_notes = String::new();
    let mut split_blocks = Vec::new();
    if wiz.origin_kind == ImportOriginKind::XlsxWorkbook {
        let (mut grid, titles) = match wiz.preview_xlsx_grid_and_titles_capped(preview_cap) {
            Ok(res) => res,
            Err(err) => {
                return PreparedWizardImport {
                    grid: Vec::new(),
                    extracted_kv,
                    extracted_notes,
                    split_blocks,
                    unstack_warning: None,
                    unstack_error: None,
                    parse_error: Some(err),
                };
            }
        };
        if !missing_tokens.is_empty() || !excluded_tokens.is_empty() {
            for row in &mut grid {
                for cell in row.iter_mut() {
                    if let CellValue::Text(ref s) = cell.value
                        && token_matches_sentinel(s.trim(), &missing_tokens)
                    {
                        *cell = Cell::empty();
                    } else if cell_matches_excluded_sentinel(cell, &excluded_tokens) {
                        cell.excluded = true;
                    }
                }
            }
        }
        if wiz.split_by_column.is_some() {
            split_blocks = titles;
        }
        return PreparedWizardImport {
            grid,
            extracted_kv,
            extracted_notes,
            split_blocks,
            unstack_warning: None,
            unstack_error: None,
            parse_error: None,
        };
    }
    let mut extract_error: Option<String> = None;
    let mut grid = match wiz.origin_kind {
        ImportOriginKind::Clipboard | ImportOriginKind::ExternalDelimitedFile | ImportOriginKind::Reshape => {
            let src_raw = if !state.raw_source_draft.is_empty() { state.raw_source_draft.as_str() } else { wiz.raw_text.as_str() };
            let delim = if wiz.delimiter == '\0' { '\t' } else { wiz.delimiter };
            let opts = wizard_csv_options(
                delim,
                wiz.decimal_separator,
                wiz.thousands_separator.as_char(),
                excluded_tokens.iter().map(|s| (*s).to_owned()).collect(),
            );
            let mut records = match parse_delimited_records_bounded(src_raw, &wiz.encoding, &opts, preview_cap.then(|| preview_row_budget(wiz))) {
                Ok(r) => r,
                Err(err) => {
                    return PreparedWizardImport {
                        grid: Vec::new(),
                        extracted_kv,
                        extracted_notes,
                        split_blocks,
                        unstack_warning: None,
                        unstack_error: None,
                        parse_error: Some(err),
                    };
                }
            };
            let row_start = wiz.filter.row_window.map_or(0, |(s, _)| s);
            let (kvs, notes) = extract_delimited_preamble(&mut records, row_start, state.extract_info_metadata, wiz.decimal_separator);
            extracted_kv = kvs;
            extracted_notes = notes;
            build_wizard_grid_from_records(records, delim, wiz, &missing_tokens, &excluded_tokens, preview_cap)
        }
        ImportOriginKind::InternalDataSheet => match read_internal_data_sheet_grid(app, wiz, &missing_tokens, preview_cap) {
            Ok(g) => g,
            Err(err) => {
                extract_error = Some(err);
                Vec::new()
            }
        },
        ImportOriginKind::InternalResultSheet => match read_internal_result_sheet_grid(app, wiz, &missing_tokens, preview_cap) {
            Ok(g) => g,
            Err(err) => {
                extract_error = Some(err);
                Vec::new()
            }
        },
        ImportOriginKind::XlsxWorkbook => Vec::new(),
    };

    if extract_error.is_some() {
        return PreparedWizardImport {
            grid,
            extracted_kv,
            extracted_notes,
            split_blocks,
            unstack_warning: None,
            unstack_error: extract_error,
            parse_error: None,
        };
    }
    let (unstack_warning, unstack_error) = apply_wizard_grid_transforms(&mut grid, &mut split_blocks, app, wiz, state, preview_cap);
    PreparedWizardImport { grid, extracted_kv, extracted_notes, split_blocks, unstack_warning, unstack_error, parse_error: None }
}

fn build_wizard_grid_from_records(
    mut records: Vec<Vec<String>>,
    delim: char,
    wiz: &ImportState,
    missing_tokens: &[&str],
    excluded_tokens: &[&str],
    preview_cap: bool,
) -> Vec<Vec<Cell>> {
    records.retain(|row| row.iter().any(|cell| !cell.trim().is_empty()));
    let hdr_n = if wiz.header_rows > 1 && records.len() >= wiz.header_rows { wiz.header_rows } else { 0 };
    let collapsed_hdr = records.get(..hdr_n).filter(|_| hdr_n > 1).map(collapse_merged_header_rows);
    let raw_body_rows = records.get(hdr_n..).unwrap_or(&[]);
    let body_rows = if preview_cap && raw_body_rows.len() > MAX_PREVIEW_PARSE_ROWS {
        raw_body_rows.get(..MAX_PREVIEW_PARSE_ROWS).unwrap_or(raw_body_rows)
    } else {
        raw_body_rows
    };

    let (eff_decimal, eff_thousands) = match wiz.thousands_separator {
        ImportThousandsSeparator::Auto => {
            let resolved_sep = resolve_delimited_number_separators(body_rows.iter().flatten().map(String::as_str), delim, wiz.decimal_separator);
            (resolved_sep.decimal_separator, resolved_sep.thousands_separator)
        }
        ImportThousandsSeparator::None => (wiz.decimal_separator, None),
        explicit => (wiz.decimal_separator, explicit.as_char().filter(|&sep| sep != wiz.decimal_separator)),
    };

    let mut out = Vec::with_capacity(body_rows.len() + usize::from(collapsed_hdr.is_some()));
    if let Some(hdr) = collapsed_hdr {
        out.push(hdr.into_iter().map(Cell::text).collect());
    }
    for row in body_rows {
        out.push(
            row.iter()
                .map(|tok| {
                    let trimmed = tok.trim();
                    if token_matches_sentinel(trimmed, missing_tokens) {
                        Cell::empty()
                    } else {
                        let mut cell =
                            Cell::parse_import_token_with_thousands(trimmed, eff_decimal, eff_thousands, wiz.filter.parse_asterisk_exclusions);
                        if token_matches_sentinel(trimmed, excluded_tokens) {
                            cell.excluded = true;
                        }
                        cell
                    }
                })
                .collect(),
        );
    }
    out
}

fn read_internal_data_sheet_grid(app: &UiApp, wiz: &ImportState, missing_tokens: &[&str], preview_cap: bool) -> Result<Vec<Vec<Cell>>, String> {
    let Some(sid) = wiz.source_sheet_id.as_ref() else {
        return Ok(Vec::new());
    };
    let Some(ds) = app.document().data_sheet(sid) else {
        return Ok(Vec::new());
    };
    let row_cap = preview_cap.then_some(128);
    let col_cap = preview_cap.then_some(24);
    let (_, _, grid) = extract_datasheet_grid(ds, row_cap, col_cap, missing_tokens)?;
    Ok(grid)
}

fn read_internal_result_sheet_grid(app: &UiApp, wiz: &ImportState, missing_tokens: &[&str], preview_cap: bool) -> Result<Vec<Vec<Cell>>, String> {
    let Some(sid) = wiz.source_sheet_id.as_ref() else {
        return Ok(Vec::new());
    };
    let Some(rs) = app.document().result_sheet(sid) else {
        return Ok(Vec::new());
    };
    let row_cap = preview_cap.then_some(128);
    let col_cap = preview_cap.then_some(24);
    let (headers, _, mut rows) = extract_resultsheet_grid(rs, wiz.source_tab_id.as_deref(), None, row_cap, col_cap, missing_tokens)?;
    if rs.analyzable_data.is_none() && !headers.is_empty() {
        let mut out = Vec::with_capacity(rows.len() + 1);
        out.push(headers.into_iter().map(Cell::text).collect());
        out.append(&mut rows);
        return Ok(out);
    }
    Ok(rows)
}

/// Apply text filter, row window, and row decimation strictly to data rows below `body_start`
/// so the header/title row is preserved intact (`CB-1821`).
fn apply_wizard_row_filter_and_window(
    grid: &mut Vec<Vec<Cell>>,
    app: &UiApp,
    wiz: &ImportState,
    state: &ImportWizardPipelineDraft,
    body_start: usize,
) {
    if !state.filter_predicate_draft.trim().is_empty() {
        let needle = state.filter_predicate_draft.trim().to_lowercase();
        let mut next = Vec::with_capacity(grid.len());
        for (idx, row) in std::mem::take(grid).into_iter().enumerate() {
            if idx < body_start || row.iter().any(|c| format_cell_display(c, &app.locale_preset).to_lowercase().contains(&needle)) {
                next.push(row);
            }
        }
        *grid = next;
    }
    if let Some((r0, r1)) = wiz.filter.row_window {
        let mut next = Vec::new();
        if body_start > 0 && !grid.is_empty() {
            next.push(grid[0].clone());
        }
        let data_rows = grid.get(body_start..).unwrap_or(&[]);
        if r0 <= r1 && r0 < data_rows.len() {
            next.extend_from_slice(&data_rows[r0..=r1.min(data_rows.len() - 1)]);
        }
        *grid = next;
    }
}

fn apply_wizard_decimate(grid: &mut Vec<Vec<Cell>>, has_hdr: bool, decimate_every_k: Option<usize>) {
    if let Some(k) = decimate_every_k
        && k >= 1
    {
        let hdr_n = usize::from(has_hdr && !grid.is_empty());
        let taken = std::mem::take(grid);
        let mut it = taken.into_iter();
        let mut next = Vec::new();
        for _ in 0..hdr_n {
            if let Some(hdr) = it.next() {
                next.push(hdr);
            }
        }
        next.extend(it.step_by(k));
        *grid = next;
    }
}

fn apply_wizard_grid_transforms(
    grid: &mut Vec<Vec<Cell>>,
    split_blocks: &mut Vec<String>,
    app: &UiApp,
    wiz: &ImportState,
    state: &ImportWizardPipelineDraft,
    preview_cap: bool,
) -> (Option<String>, Option<String>) {
    let mut unstack_warning = None;
    let mut unstack_error = None;
    let has_hdr = wiz.has_header_row();
    let body_start = usize::from(has_hdr && !grid.is_empty());
    apply_wizard_row_filter_and_window(grid, app, wiz, state, body_start);
    if let Some(scol) = wiz.split_by_column {
        let body_start = usize::from(has_hdr && !grid.is_empty());
        let mut first_label: Option<String> = None;
        for row in grid.iter().skip(body_start) {
            let lbl = row.get(scol).map(|c| format_cell_display(c, &app.locale_preset)).unwrap_or_default();
            let trimmed = lbl.trim();
            if !trimmed.is_empty() && !split_blocks.iter().any(|b| b == trimmed) {
                if first_label.is_none() {
                    first_label = Some(trimmed.to_owned());
                }
                split_blocks.push(trimmed.to_owned());
            }
        }
        if let Some(target_lbl) = first_label {
            let mut next = Vec::new();
            for (idx, mut row) in std::mem::take(grid).into_iter().enumerate() {
                if idx < body_start {
                    let _ = row.try_remove(scol);
                    next.push(row);
                } else {
                    let lbl = row.get(scol).map(|c| format_cell_display(c, &app.locale_preset)).unwrap_or_default();
                    if lbl.trim() == target_lbl {
                        let _ = row.try_remove(scol);
                        next.push(row);
                    }
                }
            }
            *grid = next;
        }
    } else if let Some(rm) = &wiz.filter.row_match {
        let body_start = usize::from(has_hdr && !grid.is_empty());
        let target = rm.equals.trim();
        let mut next = Vec::new();
        for (idx, mut row) in std::mem::take(grid).into_iter().enumerate() {
            if idx < body_start {
                if rm.drop_column {
                    let _ = row.try_remove(rm.column);
                }
                next.push(row);
            } else {
                let val = row.get(rm.column).map(|c| format_cell_display(c, &app.locale_preset)).unwrap_or_default();
                if val.trim() == target {
                    if rm.drop_column {
                        let _ = row.try_remove(rm.column);
                    }
                    next.push(row);
                }
            }
        }
        *grid = next;
    }
    if let Some(gcol) = wiz.filter.unstack_group_column {
        let skip_header = wiz.has_header_row();
        let max_cells = if preview_cap { MAX_UNSTACK_PREVIEW_CELLS } else { MAX_UNSTACK_COMMIT_CELLS };
        match unstack_wizard_grid(grid, gcol, state.unstack_value_column, skip_header, max_cells, &app.locale_preset) {
            Ok((pivoted, warn)) => {
                *grid = pivoted;
                unstack_warning = warn;
            }
            Err(err) => {
                grid.clear();
                unstack_error = Some(err);
                return (unstack_warning, unstack_error);
            }
        }
    } else if let Some((c0, c1)) = wiz.filter.col_window {
        for row in grid.iter_mut() {
            if c0 <= c1 && c0 < row.len() {
                *row = row[c0..=c1.min(row.len() - 1)].to_vec();
            } else {
                row.clear();
            }
        }
    }
    apply_wizard_decimate(grid, has_hdr, wiz.filter.decimate_every_k);
    if wiz.placement.skip_contiguous_blanks {
        grid.retain(|row| row.iter().any(|c| !c.is_empty()));
    }
    if wiz.placement.transpose {
        *grid = curvebook_doc::transpose_cell_grid(grid);
    }
    if state.block_reshape != WizardBlockReshape::None {
        match reshape_block_grid(std::mem::take(grid), state) {
            Ok(reshaped) => *grid = reshaped,
            Err(err) => {
                grid.clear();
                unstack_error = Some(err);
                return (unstack_warning, unstack_error);
            }
        }
    }
    (unstack_warning, unstack_error)
}

fn reshape_block_grid(grid: Vec<Vec<Cell>>, state: &ImportWizardPipelineDraft) -> Result<Vec<Vec<Cell>>, String> {
    let (width, rows_per_ds) = match state.block_reshape {
        WizardBlockReshape::Plate96 => (12usize, 8usize),
        WizardBlockReshape::Plate384 => (24usize, 16usize),
        WizardBlockReshape::RowWrapBlock => (
            state.plate_values_per_row_draft.trim().parse::<usize>().unwrap_or(12).clamp_or_lo(1, 64),
            state.plate_rows_per_dataset_draft.trim().parse::<usize>().unwrap_or(8).clamp_or_lo(1, 512),
        ),
        WizardBlockReshape::None => return Ok(grid),
    };
    let flat_len: usize = grid.iter().map(Vec::len).sum();
    if flat_len == 0 {
        return Ok(Vec::new());
    }
    if flat_len > curvebook_doc::MAX_SHEET_CELLS {
        return Err(format!("Block reshape input ({flat_len} cells) exceeds the maximum of {} cells.", curvebook_doc::MAX_SHEET_CELLS));
    }
    let flat: Vec<Cell> = grid.into_iter().flatten().collect();
    let block_cap = width.saturating_mul(rows_per_ds).max(width);
    let blocks: Vec<&[Cell]> = flat.chunks(block_cap).collect();
    if blocks.len() <= 1 {
        return Ok(flat.chunks(width).map(<[Cell]>::to_vec).collect());
    }
    let out_cols = blocks.len().checked_mul(width).ok_or_else(|| String::from("Block reshape column count overflowed safe bounds."))?;
    if out_cols > curvebook_doc::MAX_DATA_SETS {
        return Err(format!(
            "Block reshape would create {out_cols} columns ({} blocks × {width}), exceeding the maximum of {} columns; increase Values/Row or Rows/DataSet.",
            blocks.len(),
            curvebook_doc::MAX_DATA_SETS
        ));
    }
    let out_rows = blocks.iter().map(|b| b.len().div_ceil(width)).max().unwrap_or(0);
    let total_cells = out_rows.checked_mul(out_cols).ok_or_else(|| String::from("Block reshape cell count overflowed safe bounds."))?;
    if total_cells > curvebook_doc::MAX_SHEET_CELLS {
        return Err(format!(
            "Block reshape output ({out_rows} × {out_cols} = {total_cells} cells) exceeds the maximum of {} cells.",
            curvebook_doc::MAX_SHEET_CELLS
        ));
    }
    let mut out = vec![vec![Cell::empty(); out_cols]; out_rows];
    for (b_idx, block) in blocks.iter().enumerate() {
        for (r_idx, row_slice) in block.chunks(width).enumerate() {
            for (c_idx, cell) in row_slice.iter().enumerate() {
                if let Some(slot) = out.get_mut(r_idx).and_then(|r| r.get_mut(b_idx * width + c_idx)) {
                    *slot = cell.clone();
                }
            }
        }
    }
    Ok(out)
}

pub(super) fn serialize_grid_for_import(grid: &[Vec<Cell>], delimiter: char, decimal_sep: char, preserve_asterisk: bool) -> String {
    crate::import_state::commit::serialize_delimited_rows(grid, delimiter, decimal_sep, preserve_asterisk)
}

fn unstack_wizard_grid(
    grid: &[Vec<Cell>],
    group_col: usize,
    value_col: Option<usize>,
    skip_header_row: bool,
    max_cells: usize,
    preset: &crate::i18n::LocalePreset,
) -> Result<(Vec<Vec<Cell>>, Option<String>), String> {
    let opts = UnstackGridOptions {
        group_col,
        value_col,
        skip_header_row,
        trim_and_skip_empty_keys: false,
        fill_missing_value_with_empty: false,
        group_order: UnstackGroupOrder::Lexicographic,
        max_groups: None,
        max_cells,
        include_header_row_in_cell_budget: true,
    };
    let unstacked = unstack_cell_grid(grid, opts, preset)?;
    let mut pivoted = Vec::new();
    if !unstacked.headers.is_empty() {
        pivoted.reserve(unstacked.body_rows.len() + 1);
        pivoted.push(unstacked.headers.into_iter().map(Cell::text).collect());
        pivoted.extend(unstacked.body_rows);
    }
    Ok((pivoted, unstacked.omitted_columns_warning))
}

pub(super) fn render_preview_grid_table(ui: &mut Ui, app: &UiApp, grid: &[Vec<Cell>], tokens: &Tokens) {
    let max_rows = grid.len().min(30);
    let max_cols = grid.iter().map(Vec::len).max().unwrap_or(0).min(12);
    egui::Frame::new().fill(tokens.panel_bg).stroke(Stroke::new(1.0, tokens.border)).corner_radius(4.0).inner_margin(vec2(6.0, 4.0)).show(
        ui,
        |box_ui| {
            if max_rows == 0 || max_cols == 0 {
                box_ui.label(RichText::new("No preview rows parsed.").color(tokens.text_muted));
                return;
            }
            egui::ScrollArea::horizontal().id_salt("import_preview_hscroll").auto_shrink([false, true]).show(box_ui, |hscroll| {
                egui::Grid::new("import_preview_table").striped(true).spacing(vec2(10.0, 3.0)).show(hscroll, |tbl| {
                    tbl.label(RichText::new("#").strong().color(tokens.text_muted));
                    for c in 0..max_cols {
                        tbl.label(RichText::new(format!("Col {}", c + 1)).strong().color(tokens.text_muted));
                    }
                    tbl.end_row();
                    for (r, row) in grid.iter().take(max_rows).enumerate() {
                        tbl.label(RichText::new(format!("{}", r + 1)).color(tokens.text_muted));
                        for c in 0..max_cols {
                            let cell_opt = row.get(c);
                            let txt = cell_opt.map(|cell| format_cell_display(cell, &app.locale_preset)).unwrap_or_default();
                            let ex = cell_opt.is_some_and(|cell| cell.excluded);
                            let mut rt = RichText::new(if ex { format!("{txt}*") } else { txt }).color(if ex {
                                tokens.excluded_cell_text
                            } else {
                                tokens.text_primary
                            });
                            if ex {
                                rt = rt.italics().strikethrough();
                            }
                            tbl.label(rt);
                        }
                        tbl.end_row();
                    }
                });
            });
        },
    );
}
