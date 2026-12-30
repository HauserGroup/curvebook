//! OOXML structured Table (`xl/tables/table*.xml`), workbook `<definedNames>`, and targeted
//! single-worksheet typed grid extraction for live external `.xlsx` links.

use curvebook_doc::{Cell, DocError, XlsxLinkTarget, validate_rows};
use curvebook_format_core::archive::MAX_ARCHIVE_FILE_BYTES;
use curvebook_format_core::csv::MAX_IMPORT_CELLS;
use curvebook_format_core::error::{FormatError, ImportWarning};
use curvebook_format_core::xml::{XmlElement, XmlLimits, parse_xml_with_limits};
use curvebook_format_core::zip::{ZipIndex, ZipLimits};

use super::builder::{cell_as_label, extract_xlsx_headers_window};
use super::merge::{expand_merged_cells, merge_anchor_range_for_import, parse_a1_cell_range};
use super::styles::load_xlsx_styles;
use super::worksheet::{DateTimeWarningWindow, WorksheetParseConfig, emit_date_time_column_warning, emit_worksheet_warnings, parse_worksheet_xml};
use super::{
    MAX_XLSX_SPARSE_MAP_BYTES, MergeRange, WorkbookManifest, XlsxSheetInfo, decode_xml_entry, load_shared_strings, parse_rels_xml,
    parse_workbook_manifest, read_zip_entry, workbook_dir, workbook_rels_path,
};

const MAX_XLSX_TABLES: usize = 4_096;
const MAX_XLSX_DEFINED_NAMES: usize = 4_096;

/// Metadata describing an OOXML structured Table (`xl/tables/table*.xml`) inside an `.xlsx` workbook.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct XlsxTableInfo {
    /// Internal OOXML `name` attribute of the table.
    pub name: String,
    /// User-facing `displayName` attribute of the table (falls back to `name`).
    pub display_name: String,
    /// Worksheet display name hosting this table.
    pub sheet_name: String,
    /// Zero-based worksheet index in workbook order.
    pub sheet_index: usize,
    /// Canonical A1 rectangle of the table (e.g. `"B4:F24"`).
    pub ref_range: String,
    /// Number of leading header rows declared by `headerRowCount` (OOXML default `1`).
    pub header_row_count: usize,
    /// Number of trailing totals rows declared by `totalsRowCount` (OOXML default `0`).
    pub totals_row_count: usize,
}

/// Metadata describing a single-area workbook `<definedName>` pointing to a worksheet range.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct XlsxDefinedNameInfo {
    /// Defined name identifier from `xl/workbook.xml`.
    pub name: String,
    /// Target worksheet display name.
    pub sheet_name: String,
    /// Zero-based index of `sheet_name` in workbook order.
    pub sheet_index: usize,
    /// Canonical A1 rectangle without `$` anchors (e.g. `"B4:F24"`).
    pub ref_range: String,
    /// Optional OOXML `localSheetId` when the defined name is sheet-scoped.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub local_sheet_id: Option<usize>,
    /// Optional display name of the worksheet scoping this defined name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scope_sheet: Option<String>,
}

/// Read-only target inventory of an `.xlsx` workbook (worksheets, structured tables, defined names).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct XlsxWorkbookTargets {
    /// Worksheets in workbook order.
    pub sheets: Vec<XlsxSheetInfo>,
    /// OOXML structured tables discovered via worksheet relationships.
    pub tables: Vec<XlsxTableInfo>,
    /// Single-area worksheet `<definedNames>` from `xl/workbook.xml`.
    pub defined_names: Vec<XlsxDefinedNameInfo>,
}

/// Extraction options for [`extract_xlsx_typed_grid`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct XlsxExtractOptions {
    /// Leading rows skipped before `header_rows` (relative to the resolved target range).
    pub skip_rows: usize,
    /// Number of header rows merged into column titles (`0` = no header row).
    pub header_rows: usize,
    /// When `true`, extract column 0 into `row_titles` instead of `rows`.
    pub has_row_titles: bool,
    /// When `true`, expand OOXML `<mergeCell>` values across body rows before cropping.
    pub fill_merged_cells: bool,
    /// When `true` and headers were extracted, prepend them as row 0 of `rows` so
    /// `apply_import_link_pipeline` with `propagate_title_header = true` promotes them.
    pub include_header_row: bool,
}

impl Default for XlsxExtractOptions {
    fn default() -> Self {
        Self { skip_rows: 0, header_rows: 1, has_row_titles: false, fill_merged_cells: false, include_header_row: true }
    }
}

/// Typed grid and formula-cache diagnostics extracted from one [`XlsxLinkTarget`].
#[derive(Debug, Clone, PartialEq)]
pub struct XlsxExtractedGrid {
    /// Dense typed cells (row 0 holds collapsed column headers when `include_header_row` is true and headers exist).
    pub rows: Vec<Vec<Cell>>,
    /// Parallel leading-zero integer text aligned with `rows` (empty when the target contains no
    /// leading-zero numeric XML or zero-padded custom integer cells).
    pub leading_zero_rows: Vec<Vec<Option<String>>>,
    /// Collapsed column header strings (empty when `header_rows == 0`).
    pub headers: Vec<String>,
    /// Whether row 0 of `rows` holds column headers (Excel tables can switch their header row off).
    pub has_header_row: bool,
    /// Extracted row titles when `has_row_titles` is true (aligned with data rows).
    pub row_titles: Vec<String>,
    /// Canonical resolved worksheet/range string (e.g. `"dCt!B4:F24"`).
    pub resolved_range: String,
    /// Display name of the resolved worksheet.
    pub sheet_name: String,
    /// Number of formula cells with a cached `<v>`/`<is>` value inside the extracted region.
    pub cached_formula_cells: usize,
    /// Number of formula cells missing a cached value inside the extracted region.
    pub uncached_formula_cells: usize,
    /// Sample cell coordinates (e.g. `"C5"`) of uncached formulas.
    pub uncached_formula_examples: Vec<String>,
    /// Non-fatal import warnings emitted while reading the worksheet.
    pub warnings: Vec<ImportWarning>,
}

/// Enumerate worksheets, OOXML structured tables, and single-area `<definedNames>` without
/// inflating worksheet cell grids.
pub fn inspect_xlsx_targets(bytes: &[u8]) -> Result<XlsxWorkbookTargets, FormatError> {
    if bytes.len() > MAX_ARCHIVE_FILE_BYTES {
        return Err(FormatError::FileTooLarge {
            path: String::from(".xlsx"),
            actual_bytes: Some(bytes.len() as u64),
            limit_bytes: MAX_ARCHIVE_FILE_BYTES,
        });
    }
    let mut index = ZipIndex::from_bytes_strict_budget(bytes, ZipLimits::default())?;
    let manifest = parse_workbook_manifest(&mut index)?;
    let tables = parse_workbook_tables(&mut index, &manifest.sheets)?;
    Ok(XlsxWorkbookTargets { sheets: manifest.sheets, tables, defined_names: manifest.defined_names })
}

/// Parse single-area worksheet `<definedNames>` from an already-parsed `xl/workbook.xml` root.
pub(super) fn parse_defined_names_from_workbook(wb_root: &XmlElement, sheets: &[XlsxSheetInfo]) -> Vec<XlsxDefinedNameInfo> {
    let Some(dn_parent) = wb_root.first_child("definedNames") else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for el in dn_parent.children_named("definedName") {
        if out.len() >= MAX_XLSX_DEFINED_NAMES {
            break;
        }
        let Some(name) = el.attr("name").map(str::trim).filter(|s| !s.is_empty()) else {
            continue;
        };
        if name.starts_with("_xlnm.") {
            continue;
        }
        if el.attr("hidden").is_some_and(|v| matches!(v.trim(), "1" | "true" | "TRUE")) {
            continue;
        }
        let formula = el.plain_text();
        let Some((sheet_name_raw, ref_range)) = parse_single_area_formula(&formula) else {
            continue;
        };
        let Some(sheet) =
            sheets.iter().find(|s| s.name == sheet_name_raw).or_else(|| sheets.iter().find(|s| s.name.eq_ignore_ascii_case(&sheet_name_raw)))
        else {
            continue;
        };
        let local_sheet_id = el.attr("localSheetId").and_then(|v| v.trim().parse::<usize>().ok());
        let scope_sheet = local_sheet_id.and_then(|idx| sheets.get(idx).map(|s| s.name.clone()));
        out.push(XlsxDefinedNameInfo {
            name: name.to_owned(),
            sheet_name: sheet.name.clone(),
            sheet_index: sheet.index,
            ref_range,
            local_sheet_id,
            scope_sheet,
        });
    }
    out
}

/// Parse all OOXML structured tables (`xl/tables/table*.xml`) referenced by worksheet relationships.
pub(super) fn parse_workbook_tables(index: &mut ZipIndex<'_>, sheets: &[XlsxSheetInfo]) -> Result<Vec<XlsxTableInfo>, FormatError> {
    let mut tables = Vec::new();
    for sheet in sheets {
        let rels_path = workbook_rels_path(&sheet.path);
        let Some(rels_bytes) = read_zip_entry(index, &rels_path)? else {
            continue;
        };
        let rels_xml = decode_xml_entry(&rels_bytes, &rels_path)?;
        let base_dir = workbook_dir(&sheet.path);
        let rels = parse_rels_xml(&rels_xml, base_dir)?;
        let mut table_paths: Vec<String> =
            rels.values().filter(|rel| !rel.external && rel.rel_type.ends_with("/table")).map(|rel| rel.target.clone()).collect();
        table_paths.sort();
        table_paths.dedup();
        for table_path in table_paths {
            if tables.len() >= MAX_XLSX_TABLES {
                return Err(FormatError::ZipBomb { reason: format!("workbook structured table count exceeds maximum of {MAX_XLSX_TABLES}") });
            }
            let Some(table_bytes) = read_zip_entry(index, &table_path)? else {
                return Err(FormatError::MissingArchiveEntry { path: table_path });
            };
            let table_xml = decode_xml_entry(&table_bytes, &table_path)?;
            let root = parse_xml_with_limits(&table_xml, XmlLimits::default())?;
            if root.local_name() != "table" {
                return Err(FormatError::XmlParse {
                    offset: 0,
                    reason: format!("expected `<table>` root in `{table_path}`, found `<{}>`", root.local_name()),
                });
            }
            let name = root.attr("name").map(str::trim).unwrap_or("").to_owned();
            let display_name = root.attr("displayName").map(str::trim).filter(|s| !s.is_empty()).unwrap_or(name.as_str()).to_owned();
            if name.is_empty() && display_name.is_empty() {
                continue;
            }
            let Some(raw_ref) = root.attr("ref").map(str::trim).filter(|s| !s.is_empty()) else {
                continue;
            };
            let clean_ref = strip_a1_anchors(raw_ref);
            let _ = parse_a1_cell_range(&clean_ref)?;
            let header_row_count = root.attr("headerRowCount").and_then(|v| v.trim().parse::<usize>().ok()).unwrap_or(1);
            let totals_row_count = root.attr("totalsRowCount").and_then(|v| v.trim().parse::<usize>().ok()).unwrap_or(0);
            tables.push(XlsxTableInfo {
                name: if name.is_empty() { display_name.clone() } else { name },
                display_name,
                sheet_name: sheet.name.clone(),
                sheet_index: sheet.index,
                ref_range: clean_ref,
                header_row_count,
                totals_row_count,
            });
        }
    }
    Ok(tables)
}

pub(super) struct ResolvedXlsxTarget<'a> {
    pub(super) sheet: &'a XlsxSheetInfo,
    pub(super) range: Option<MergeRange>,
    pub(super) resolved_range_label: String,
    pub(super) table_header_rows: Option<usize>,
    pub(super) empty_after_totals_trim: bool,
}

pub(super) fn resolve_xlsx_target<'a>(
    manifest: &'a WorkbookManifest,
    tables: &[XlsxTableInfo],
    target: &XlsxLinkTarget,
) -> Result<ResolvedXlsxTarget<'a>, FormatError> {
    match target {
        XlsxLinkTarget::WorksheetRange { sheet_name, cell_range } => {
            let needle = sheet_name.trim();
            let sheet = manifest
                .sheets
                .iter()
                .find(|s| s.name == needle)
                .or_else(|| manifest.sheets.iter().find(|s| s.name.eq_ignore_ascii_case(needle)))
                .ok_or_else(|| {
                    let available: Vec<&str> = manifest.sheets.iter().map(|s| s.name.as_str()).collect();
                    FormatError::InvalidPipeline {
                        reason: format!("worksheet `{sheet_name}` not found in workbook (available: {})", available.join(", ")),
                    }
                })?;
            let (range, label) = match cell_range.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                Some(raw) => {
                    let clean = strip_a1_anchors(raw);
                    let mr = parse_a1_cell_range(&clean)?;
                    (Some(mr), format!("{}!{clean}", sheet.name))
                }
                None => (None, sheet.name.clone()),
            };
            Ok(ResolvedXlsxTarget { sheet, range, resolved_range_label: label, table_header_rows: None, empty_after_totals_trim: false })
        }
        XlsxLinkTarget::Table { table_name, include_totals_row } => {
            let needle = table_name.trim();
            let table = tables
                .iter()
                .find(|t| t.name == needle || t.display_name == needle)
                .or_else(|| tables.iter().find(|t| t.name.eq_ignore_ascii_case(needle) || t.display_name.eq_ignore_ascii_case(needle)))
                .ok_or_else(|| {
                    let available: Vec<&str> = tables.iter().map(|t| t.display_name.as_str()).collect();
                    FormatError::InvalidPipeline {
                        reason: if available.is_empty() {
                            format!("Excel table `{table_name}` not found (workbook contains no structured tables)")
                        } else {
                            format!("Excel table `{table_name}` not found (available: {})", available.join(", "))
                        },
                    }
                })?;
            let sheet = manifest.sheets.get(table.sheet_index).ok_or_else(|| FormatError::InvalidPipeline {
                reason: format!("worksheet `{}` for Excel table `{}` is missing", table.sheet_name, table.display_name),
            })?;
            let mut mr = parse_a1_cell_range(&table.ref_range)?;
            let mut empty_after_totals_trim = false;
            if !include_totals_row && table.totals_row_count > 0 {
                let total_rows = mr.r2.saturating_sub(mr.r1).saturating_add(1);
                if table.totals_row_count >= total_rows {
                    empty_after_totals_trim = true;
                } else {
                    mr.r2 = mr.r2.saturating_sub(table.totals_row_count);
                }
            }
            let effective_ref = format_merge_range_a1(mr);
            Ok(ResolvedXlsxTarget {
                sheet,
                range: Some(mr),
                resolved_range_label: format!("{}!{effective_ref}", sheet.name),
                table_header_rows: Some(table.header_row_count),
                empty_after_totals_trim,
            })
        }
        XlsxLinkTarget::DefinedName { name, scope_sheet } => {
            let needle = name.trim();
            let dn = find_defined_name(&manifest.defined_names, needle, scope_sheet.as_deref())?.ok_or_else(|| {
                let available: Vec<&str> = manifest.defined_names.iter().map(|d| d.name.as_str()).collect();
                FormatError::InvalidPipeline {
                    reason: if available.is_empty() {
                        format!("defined name `{name}` not found (workbook contains no single-area defined names)")
                    } else {
                        format!("defined name `{name}` not found (available: {})", available.join(", "))
                    },
                }
            })?;
            let sheet = manifest.sheets.get(dn.sheet_index).ok_or_else(|| FormatError::InvalidPipeline {
                reason: format!("worksheet `{}` for defined name `{}` is missing", dn.sheet_name, dn.name),
            })?;
            let mr = parse_a1_cell_range(&dn.ref_range)?;
            Ok(ResolvedXlsxTarget {
                sheet,
                range: Some(mr),
                resolved_range_label: format!("{}!{}", sheet.name, dn.ref_range),
                table_header_rows: None,
                empty_after_totals_trim: false,
            })
        }
    }
}

/// Extract a dense typed grid, headers, optional row titles, and formula-cache diagnostics from
/// one [`XlsxLinkTarget`] inside raw `.xlsx` workbook bytes, inflating only the single target sheet.
pub fn extract_xlsx_typed_grid(bytes: &[u8], target: &XlsxLinkTarget, opts: &XlsxExtractOptions) -> Result<XlsxExtractedGrid, FormatError> {
    if bytes.len() > MAX_ARCHIVE_FILE_BYTES {
        return Err(FormatError::FileTooLarge {
            path: String::from(".xlsx"),
            actual_bytes: Some(bytes.len() as u64),
            limit_bytes: MAX_ARCHIVE_FILE_BYTES,
        });
    }
    let mut index = ZipIndex::from_bytes_strict_budget(bytes, ZipLimits::default())?;
    let mut manifest = parse_workbook_manifest(&mut index)?;
    let mut warnings = std::mem::take(&mut manifest.warnings);
    if manifest.sheets.is_empty() {
        return Err(FormatError::InvalidPipeline { reason: String::from("workbook contains no worksheets") });
    }
    let tables = if matches!(target, XlsxLinkTarget::Table { .. }) { parse_workbook_tables(&mut index, &manifest.sheets)? } else { Vec::new() };
    let resolved = resolve_xlsx_target(&manifest, &tables, target)?;
    let sheet_info = resolved.sheet;
    let sheet_name = sheet_info.name.clone();
    let resolved_range = resolved.resolved_range_label.clone();

    if resolved.empty_after_totals_trim {
        return Ok(XlsxExtractedGrid {
            rows: Vec::new(),
            leading_zero_rows: Vec::new(),
            headers: Vec::new(),
            has_header_row: false,
            row_titles: Vec::new(),
            resolved_range,
            sheet_name,
            cached_formula_cells: 0,
            uncached_formula_cells: 0,
            uncached_formula_examples: Vec::new(),
            warnings,
        });
    }

    let effective_header_rows = match resolved.table_header_rows {
        Some(0) => 0,
        _ => opts.header_rows,
    };
    let shared_strings = load_shared_strings(&mut index, manifest.shared_strings_path.as_deref())?;
    let styles = load_xlsx_styles(&mut index, manifest.styles_path.as_deref())?;
    let Some(ws_bytes) = read_zip_entry(&mut index, &sheet_info.path)? else {
        return Err(FormatError::MissingArchiveEntry { path: sheet_info.path.clone() });
    };
    let ws_xml = decode_xml_entry(&ws_bytes, &sheet_info.path)?;
    drop(ws_bytes);

    let parsed_range = resolved.range;
    let merge_anchor_range = merge_anchor_range_for_import(parsed_range, opts.fill_merged_cells, opts.skip_rows, effective_header_rows);
    let mut cumulative_text_bytes = 0_usize;
    let parse_cfg = WorksheetParseConfig {
        sheet_name: &sheet_info.name,
        shared_strings: &shared_strings,
        styles: &styles,
        date_1904: manifest.date_1904,
        parsed_range,
        anchor_range: merge_anchor_range,
        max_sparse_bytes: MAX_XLSX_SPARSE_MAP_BYTES,
    };
    let mut parsed = parse_worksheet_xml(&ws_xml, &parse_cfg, &mut cumulative_text_bytes)?;
    drop(ws_xml);

    emit_worksheet_warnings(&sheet_info.name, &parsed, opts.skip_rows, effective_header_rows, opts.fill_merged_cells, parsed_range, &mut warnings);
    if opts.fill_merged_cells {
        expand_merged_cells(&mut parsed, parsed_range, opts.skip_rows, &mut cumulative_text_bytes)?;
    }

    let cached_formula_cells = parsed.cached_formula_cells;
    let uncached_formula_cells = parsed.uncached_formula_cells.count();
    let uncached_formula_examples = parsed.uncached_formula_cells.samples().to_vec();

    let (row_lo, col_lo, total_rows, total_cols) = if let Some(mr) = parsed_range {
        (mr.r1, mr.c1, mr.r2 - mr.r1 + 1, mr.c2 - mr.c1 + 1)
    } else {
        match (parsed.max_row, parsed.max_col) {
            (Some(max_r), Some(max_c)) => {
                let rows =
                    max_r.checked_add(1).ok_or_else(|| FormatError::InvalidPipeline { reason: String::from("worksheet row dimension overflow") })?;
                let cols = max_c
                    .checked_add(1)
                    .ok_or_else(|| FormatError::InvalidPipeline { reason: String::from("worksheet column dimension overflow") })?;
                (0_usize, 0_usize, rows, cols)
            }
            _ => {
                return Ok(XlsxExtractedGrid {
                    rows: Vec::new(),
                    leading_zero_rows: Vec::new(),
                    headers: Vec::new(),
                    has_header_row: false,
                    row_titles: Vec::new(),
                    resolved_range,
                    sheet_name,
                    cached_formula_cells,
                    uncached_formula_cells,
                    uncached_formula_examples,
                    warnings,
                });
            }
        }
    };

    let total_grid_cells =
        total_rows.checked_mul(total_cols).ok_or_else(|| FormatError::InvalidPipeline { reason: String::from("worksheet dimensions overflow") })?;
    if total_grid_cells > MAX_IMPORT_CELLS {
        return Err(FormatError::Doc(DocError::TooManyCells { count: total_grid_cells, max: MAX_IMPORT_CELLS }));
    }

    let skipped = opts.skip_rows.min(total_rows);
    let remaining_rows = total_rows.saturating_sub(skipped);
    let header_count = effective_header_rows.min(remaining_rows);
    let mut headers = extract_xlsx_headers_window(&parsed, row_lo + skipped, col_lo, header_count, total_cols, &mut cumulative_text_bytes)?;
    emit_date_time_column_warning(
        sheet_info,
        &parsed,
        DateTimeWarningWindow {
            date_1904: manifest.date_1904,
            header_row_lo: row_lo.saturating_add(skipped),
            data_row_lo: row_lo.saturating_add(skipped).saturating_add(header_count),
            data_row_hi: row_lo.saturating_add(total_rows),
            col_lo,
            total_cols,
        },
        &headers,
        &mut warnings,
    );

    let data_start_rel = skipped + header_count;
    let data_row_count = total_rows.saturating_sub(data_start_rel);
    validate_rows(data_row_count)?;
    let data_row_abs_lo = row_lo.saturating_add(data_start_rel);
    let mut data_rows = parsed.cells.take_dense_window(data_row_abs_lo, data_row_count, col_lo, total_cols);
    let has_leading_zeros = !parsed.leading_zero_raw.is_empty();
    let mut lz_data_rows: Vec<Vec<Option<String>>> = if has_leading_zeros {
        (0..data_row_count)
            .map(|r_rel| {
                let r_abs = data_row_abs_lo.saturating_add(r_rel);
                (0..total_cols).map(|c_rel| parsed.leading_zero_raw.get(&(r_abs, col_lo.saturating_add(c_rel))).cloned()).collect()
            })
            .collect()
    } else {
        Vec::new()
    };

    let mut row_titles = Vec::new();
    if opts.has_row_titles && total_cols > 0 {
        if !headers.is_empty() {
            headers.remove(0);
        }
        row_titles.reserve(data_rows.len());
        for (r_rel, row) in data_rows.iter_mut().enumerate() {
            let lz_title = lz_data_rows.get_mut(r_rel).and_then(|lz_row| (!lz_row.is_empty()).then(|| lz_row.remove(0)).flatten());
            let label = if let Some(lz) = lz_title {
                if !row.is_empty() {
                    let _ = row.remove(0);
                }
                lz.trim().to_owned()
            } else if row.is_empty() {
                String::new()
            } else {
                cell_as_label(&row.remove(0))
            };
            row_titles.push(label);
        }
    }

    let mut rows = Vec::with_capacity(data_rows.len() + usize::from(opts.include_header_row && !headers.is_empty()));
    let has_header_row = opts.include_header_row && !headers.is_empty();
    if has_header_row {
        rows.push(headers.iter().map(|h| if h.trim().is_empty() { Cell::empty() } else { Cell::text(h.clone()) }).collect());
    }
    rows.extend(data_rows);
    let any_remaining_lz = lz_data_rows.iter().any(|r| r.iter().any(Option::is_some));
    let leading_zero_rows = if any_remaining_lz {
        let mut out = Vec::with_capacity(lz_data_rows.len() + usize::from(has_header_row));
        if has_header_row {
            out.push(Vec::new());
        }
        out.extend(lz_data_rows);
        out
    } else {
        Vec::new()
    };

    Ok(XlsxExtractedGrid {
        rows,
        leading_zero_rows,
        headers,
        has_header_row,
        row_titles,
        resolved_range,
        sheet_name,
        cached_formula_cells,
        uncached_formula_cells,
        uncached_formula_examples,
        warnings,
    })
}

fn find_defined_name<'a>(
    names: &'a [XlsxDefinedNameInfo],
    needle: &str,
    scope_sheet: Option<&str>,
) -> Result<Option<&'a XlsxDefinedNameInfo>, FormatError> {
    if let Some(scope) = scope_sheet.map(str::trim).filter(|s| !s.is_empty()) {
        return Ok(names.iter().find(|d| d.name == needle && d.scope_sheet.as_deref() == Some(scope)).or_else(|| {
            names.iter().find(|d| d.name.eq_ignore_ascii_case(needle) && d.scope_sheet.as_deref().is_some_and(|s| s.eq_ignore_ascii_case(scope)))
        }));
    }
    let global = names
        .iter()
        .find(|d| d.name == needle && d.local_sheet_id.is_none())
        .or_else(|| names.iter().find(|d| d.name.eq_ignore_ascii_case(needle) && d.local_sheet_id.is_none()));
    if global.is_some() {
        return Ok(global);
    }
    let scoped: Vec<&XlsxDefinedNameInfo> = names.iter().filter(|d| d.name.eq_ignore_ascii_case(needle)).collect();
    if scoped.len() > 1 {
        let sheets: Vec<&str> = scoped.iter().filter_map(|d| d.scope_sheet.as_deref()).collect();
        return Err(FormatError::InvalidPipeline {
            reason: format!("defined name `{needle}` exists on several worksheets ({}); choose one worksheet for it", sheets.join(", ")),
        });
    }
    Ok(scoped.first().copied())
}

fn strip_a1_anchors(raw: &str) -> String {
    raw.trim().chars().filter(|&ch| ch != '$').collect()
}

fn parse_single_area_formula(raw: &str) -> Option<(String, String)> {
    let trimmed = raw.trim().strip_prefix('=').unwrap_or(raw.trim()).trim();
    let is_plain_reference = |part: &str| !part.contains([',', '(', '[', ' ', '!']) && !part.contains("#REF");
    let (sheet_part, range_part) = if let Some(rest) = trimmed.strip_prefix('\'') {
        let mut sheet = String::new();
        let mut chars = rest.chars().peekable();
        let mut closed = false;
        while let Some(ch) = chars.next() {
            if ch == '\'' {
                if chars.peek() == Some(&'\'') {
                    let _ = chars.next();
                    sheet.push('\'');
                } else {
                    closed = true;
                    break;
                }
            } else {
                sheet.push(ch);
            }
        }
        if !closed || sheet.is_empty() {
            return None;
        }
        let remainder: String = chars.collect();
        let range = remainder.strip_prefix('!')?.trim();
        (sheet, range.to_owned())
    } else {
        let (sheet, range) = trimmed.split_once('!')?;
        let sheet = sheet.trim();
        let range = range.trim();
        // Excel quotes every sheet name that holds one of these characters.
        if !is_plain_reference(sheet) || sheet.is_empty() || range.is_empty() {
            return None;
        }
        (sheet.to_owned(), range.to_owned())
    };
    if !is_plain_reference(&range_part) {
        return None;
    }
    let clean_range = strip_a1_anchors(&range_part);
    parse_a1_cell_range(&clean_range).ok()?;
    Some((sheet_part, clean_range))
}

fn format_merge_range_a1(mr: MergeRange) -> String {
    let start = format!("{}{}", col_index_to_a1(mr.c1), mr.r1 + 1);
    let end = format!("{}{}", col_index_to_a1(mr.c2), mr.r2 + 1);
    if start == end { start } else { format!("{start}:{end}") }
}

fn col_index_to_a1(mut col: usize) -> String {
    let mut chars = Vec::new();
    loop {
        let rem = col % 26;
        chars.push((b'A' + rem as u8) as char);
        if col < 26 {
            break;
        }
        col = col / 26 - 1;
    }
    chars.reverse();
    chars.into_iter().collect()
}
