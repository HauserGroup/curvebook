//! Full clean-room `.pzfx` XML project importer (§4.1).
//!
//! Capabilities:
//! - Automatic encoding detection (`UTF-8` with/without BOM, `UTF-16LE`/`UTF-16BE` with/without
//!   BOM, and declared `ISO-8859-1`, `Windows-1252`, `MacRoman`) via [`curvebook_format_core::xml::parse_xml_bytes_with_options`].
//! - Stop-after-root parsing and streaming opaque `<Template>` skipping up to 256 MiB raw input
//!   (reporting skipped opaque and/or trailing bytes in a single [`ImportWarningKind::IgnoredSection`]
//!   warning).
//! - Unwrapping XSLT-wrapped `.pzfx` payloads (`<xsl:stylesheet>` direct child root) and local-name
//!   matching across default and prefixed XML namespaces.
//! - `<Table>`, `<HugeTable>`, and `<Table1024>` plus `ExtTableType="Nested"` and
//!   `ExtTableType="MultipleVariables"` (including `YColumn@MVType="Categorical"|"Continues"`).
//! - Native v9 2-subcolumn summary modes (`SD` -> [`SubcolumnMode::MeanSd`], `SE`/`SEM` ->
//!   [`SubcolumnMode::MeanSem`]) on both Y columns and `XFormat="error"` X columns, while keeping
//!   2-subcolumn `%CV` lossless in [`SubcolumnMode::MeanCvN`] with empty `N` and a typed
//!   [`ImportWarningKind::MissingMetadata`] warning.
//! - Rich-text conversion (`<b>`, `<i>`, `<sup>`, `<sub>`, `<br/>`, `<Font Face="Symbol">` via
//!   `SYMBOL.TXT`), strict ISO-8601 `ConstantValue::Date`, `<SubColumnTitles>`, `Decimals` (`0..=15`),
//!   `<TableSequence>` / `<InfoSequence>` ordering & `Selected="1"` selection, per-table embedded
//!   `<Table><Info ID="...">` links, and colour tags (`Table@Highlighted`, `FloatingNote@Color`).

use std::collections::{HashMap, HashSet, VecDeque};

use curvebook_doc::{
    Cell, CellValue, ConstantValue, DataSheet, DocError, FloatingNote, InfoSheet, MAX_DATA_SETS, MAX_DISPLAY_DECIMALS, MAX_SHEETS_PER_PROJECT,
    ProjectDocument, RectPt, SheetId, SubcolumnMode, TableArchetype, TableFormatMetadata, TableKind, ValidationMode, VariableRole, XColumnMode,
    XTimeDisplayFormat, default_column_label, validate_data_sets, validate_rows, validate_subcolumns,
};

use super::export::PZFX_ROOT_ELEMENT;
use super::richtext::{
    attr_ci, extract_pzfx_table_color_tag, parse_pzfx_constant_date, pzfx_element_has_nonempty_script, pzfx_element_to_markup,
    pzfx_element_to_plain_and_markup, pzfx_element_to_plain_text,
};
use curvebook_format_core::archive::{validate_archive_save_limits, validate_project_document_with_mode};
use curvebook_format_core::error::{FormatError, ImportReport, ImportWarning, ImportWarningKind};
use curvebook_format_core::import_common::{
    NormalizedDatasetColumn, NormalizedInfoSheetInput, NormalizedTableInput, build_info_sheet, build_table_archetype_from_normalized,
    link_info_to_data_sheet,
};
use curvebook_format_core::xml::{
    MAX_XML_OPAQUE_BYTES, MAX_XML_OPAQUE_DOM_BYTES, MAX_XML_OPAQUE_NODES, ParsedXml, XmlElement, XmlLimits, XmlParseOptions,
};

mod cell_parse;
mod sheet_id;
mod subcolumn_titles;
mod summary_format;
#[cfg(test)]
mod tests;

pub use sheet_id::{UnnamedConstantNames, allocate_valid_unique_sheet_id, clamp_title};

use cell_parse::{
    CellParseOptions, DecimalEvidence, DocImportContext, EvFormatRole, LoneCommaReading, NumericParseScope, SeparatorGuess, SubcolumnNumericStats,
    TableDecimalEvidence, TableNumericStatsView, allowed_y_subcolumns_for_kind, classify_ev_format, collect_document_import_context,
    collect_info_decimal_evidence, element_is_excluded, emit_table_numeric_cell_warnings, extract_labeled_subcolumns, extract_raw_subcolumn_strings,
    parse_decimals_attr, parse_pzfx_scalar_f64, warn_x_advanced_excluded_start_dates,
};
#[allow(unused_imports)]
pub(crate) use cell_parse::{PzfxTokenClass, classify_pzfx_numeric_token};
use sheet_id::{attach_root_notes, collect_element_notes_text, extract_floating_notes, is_truthy_attr, push_capped_floating_note};
use subcolumn_titles::{apply_table_subcolumn_titles, build_optional_subcolumn_titles, parse_subcolumn_titles_element};
use summary_format::{
    ErrorSubcolumnMeta, PzfxXModeCtx, detect_decimal_separator_attr, extract_element_title, legacy_limits_are_lower_first,
    normalize_error_subcolumns, parse_replicates_attr, parse_subcolumns_attr, resolve_subcolumn_mode, resolve_table_kind, resolve_x_mode,
    warn_discarded_subcolumns, warn_discarded_x_subcolumns, warn_domain_and_non_numeric_anomalies, warn_ignored_sections, widen_y_subcolumn_mode,
};

/// Maximum total dense `Cell` entries allocated across all tables of a single `.pzfx` import.
pub const MAX_IMPORT_CELLS: usize = curvebook_format_core::csv::MAX_IMPORT_CELLS;

/// Leading ASCII magic bytes identifying legacy binary `.pzf` files.
pub const BINARY_PZF_MAGIC: &[u8; 4] = b"PCFF";

/// Canonical refusal message for unsupported legacy binary `.pzf` inputs.
pub const BINARY_PZF_UNSUPPORTED_MESSAGE: &str =
    "This file uses the older binary `.pzf` format, which CurveBook doesn't read. Re-save it as `.pzfx` or `.prism` and open it again.";

/// Return `true` when `bytes` start with the legacy binary `.pzf` (`PCFF`) header.
#[must_use]
pub fn is_binary_pzf_bytes(bytes: &[u8]) -> bool {
    bytes.starts_with(BINARY_PZF_MAGIC)
}

/// Construct the canonical [`FormatError::UnsupportedFormat`] for legacy binary `.pzf` files.
#[must_use]
pub fn binary_pzf_unsupported_error() -> FormatError {
    FormatError::UnsupportedFormat { reason: String::from(BINARY_PZF_UNSUPPORTED_MESSAGE) }
}

/// Standard XML parse options for `.pzfx`: stop after root, skip opaque `<Template>` bodies, and
/// allow raw input up to [`MAX_XML_OPAQUE_BYTES`] while bounding the parsed DOM by
/// [`MAX_XML_OPAQUE_NODES`] and the [`MAX_XML_OPAQUE_DOM_BYTES`] structural heap budget.
#[must_use]
fn pzfx_xml_parse_options() -> XmlParseOptions {
    XmlParseOptions::default()
        .with_limits(XmlLimits { max_bytes: MAX_XML_OPAQUE_BYTES, max_nodes: MAX_XML_OPAQUE_NODES, ..XmlLimits::default() })
        .with_max_dom_bytes(MAX_XML_OPAQUE_DOM_BYTES)
        .with_stop_after_root(true)
        .with_opaque_elements(["Template"])
}

/// Import a `.pzfx` XML byte buffer into a [`ProjectDocument`] and compatibility warnings.
pub fn import_pzfx_bytes(bytes: &[u8]) -> Result<ImportReport, FormatError> {
    let mut used_cells = 0_usize;
    import_pzfx_bytes_with_used_cells(bytes, &mut used_cells)
}

/// Import a `.pzfx` XML string into a [`ProjectDocument`] and compatibility warnings.
pub fn import_pzfx_str(xml: &str) -> Result<ImportReport, FormatError> {
    let mut used_cells = 0_usize;
    import_pzfx_str_with_used_cells(xml, &mut used_cells)
}

/// Import `.pzfx` bytes while charging allocated cells against an accumulated project total.
pub fn import_pzfx_bytes_with_used_cells(bytes: &[u8], used_cells: &mut usize) -> Result<ImportReport, FormatError> {
    if is_binary_pzf_bytes(bytes) {
        return Err(binary_pzf_unsupported_error());
    }
    let parsed = curvebook_format_core::xml::parse_xml_bytes_with_options(bytes, &pzfx_xml_parse_options())?;
    import_parsed_pzfx(parsed, used_cells)
}

pub(crate) fn import_pzfx_str_with_used_cells(xml: &str, used_cells: &mut usize) -> Result<ImportReport, FormatError> {
    if is_binary_pzf_bytes(xml.as_bytes()) {
        return Err(binary_pzf_unsupported_error());
    }
    let parsed = curvebook_format_core::xml::parse_xml_with_options(xml, &pzfx_xml_parse_options())?;
    import_parsed_pzfx(parsed, used_cells)
}

fn is_pzfx_root_local_name(local: &str) -> bool {
    local == "PrismFile" || local == PZFX_ROOT_ELEMENT || local.ends_with("PrismFile")
}

fn unwrap_pzfx_root(root: &XmlElement) -> Result<&XmlElement, FormatError> {
    let local = root.local_name();
    if is_pzfx_root_local_name(local) {
        return Ok(root);
    }
    if local.eq_ignore_ascii_case("stylesheet") {
        if let Some(inner) = root.child_elements().find(|child| is_pzfx_root_local_name(child.local_name())) {
            return Ok(inner);
        }
        for child in root.child_elements() {
            if child.local_name().eq_ignore_ascii_case("template")
                && let Some(inner) = child.child_elements().find(|grand| is_pzfx_root_local_name(grand.local_name()))
            {
                return Ok(inner);
            }
        }
    }
    Err(FormatError::UnsupportedFormat { reason: format!("unexpected `.pzfx` root element `<{local}>`") })
}

fn import_parsed_pzfx(parsed: ParsedXml, used_cells: &mut usize) -> Result<ImportReport, FormatError> {
    let root = unwrap_pzfx_root(&parsed.root)?;
    let mut warnings = Vec::new();
    check_schema_version(root, &mut warnings);
    emit_opaque_and_trailing_warning(&parsed, &mut warnings);

    let title = extract_element_title(root).unwrap_or_else(|| String::from("Imported Project"));
    let clamped_title = clamp_title(&title, "project", &mut warnings);
    let mut doc = ProjectDocument::new(clamped_title)?;
    let mut used_ids = HashSet::new();
    let ordered_tables = collect_ordered_table_elements(root)?;
    let created_label = root.first_child("Created").map(XmlElement::plain_text).unwrap_or_default();
    let doc_ctx = collect_document_import_context(root, &ordered_tables.entries, detect_decimal_separator_attr(root), &created_label);

    let info_summary = import_info_sections(root, &ordered_tables.entries, &mut doc, &mut used_ids, &mut warnings, &doc_ctx)?;
    let table_summary = import_table_sections(&ordered_tables, &info_summary, &mut doc, &mut used_ids, &mut warnings, used_cells, &doc_ctx)?;
    attach_root_notes(root, &mut doc, &mut used_ids, &mut warnings)?;
    apply_selection_state(&mut doc, &info_summary, &table_summary);
    warn_ignored_sections(root, &mut warnings);

    let mut doc_warnings = Vec::new();
    validate_project_document_with_mode(&mut doc, ValidationMode::Normalize, &mut doc_warnings)?;
    for msg in doc_warnings {
        warnings.push(ImportWarning::new(ImportWarningKind::TruncatedMetadata, "pzfx", msg));
    }
    validate_archive_save_limits(&doc)?;
    Ok(ImportReport::new(doc, warnings))
}

fn emit_opaque_and_trailing_warning(parsed: &ParsedXml, warnings: &mut Vec<ImportWarning>) {
    let opaque_count = parsed.skipped_opaque.len();
    let opaque_bytes = parsed.total_opaque_bytes();
    let trailing = parsed.trailing_bytes;
    if opaque_count == 0 && trailing == 0 {
        return;
    }
    let (source, message) = match (opaque_count > 0, trailing > 0) {
        (true, true) => {
            let first_name = parsed.skipped_opaque.first().map_or("Template", |entry| entry.local_name());
            (
                first_name,
                format!(
                    "skipped {opaque_count} opaque `<{first_name}>` section(s) ({opaque_bytes} byte(s)) and ignored {trailing} trailing byte(s) after root element"
                ),
            )
        }
        (true, false) => {
            let first_name = parsed.skipped_opaque.first().map_or("Template", |entry| entry.local_name());
            (first_name, format!("skipped {opaque_count} opaque `<{first_name}>` section(s) ({opaque_bytes} byte(s)) during `.pzfx` import"))
        }
        (false, true) => ("trailing", format!("ignored {trailing} trailing byte(s) after `.pzfx` root element closed")),
        (false, false) => return,
    };
    warnings.push(ImportWarning::new(ImportWarningKind::IgnoredSection, source, message));
}

fn check_schema_version(root: &XmlElement, warnings: &mut Vec<ImportWarning>) {
    let Some((attr_name, raw)) = root
        .attr("PrismXMLVersion")
        .map(|v| ("PrismXMLVersion", v))
        .or_else(|| root.attr("SchemaVersion").map(|v| ("SchemaVersion", v)))
        .or_else(|| root.attr("Version").map(|v| ("Version", v)))
    else {
        return;
    };
    let trimmed = raw.trim();
    let major = trimmed.split('.').next().and_then(|head| head.parse::<u32>().ok());
    match major {
        Some(1..=11) => {}
        _ => warnings.push(ImportWarning::new(
            ImportWarningKind::MissingMetadata,
            attr_name,
            format!("unrecognized `.pzfx` {attr_name} `{trimmed}`; imported using compatibility fallback"),
        )),
    }
}

struct SequenceRefSpec<'a> {
    id: &'a str,
    selected: bool,
}

fn collect_sequence_refs<'a>(root: &'a XmlElement, seq_tag: &'static str) -> (bool, Vec<SequenceRefSpec<'a>>) {
    let mut seq_selected = false;
    let mut refs = Vec::new();
    for seq in root.children_named(seq_tag) {
        if is_truthy_attr(seq.attr("Selected")) {
            seq_selected = true;
        }
        for ref_el in seq.children_named("Ref") {
            if let Some(id) = ref_el.attr("ID").map(str::trim).filter(|s| !s.is_empty()) {
                refs.push(SequenceRefSpec { id, selected: is_truthy_attr(ref_el.attr("Selected")) });
            }
        }
    }
    (seq_selected, refs)
}

struct OrderedTableEntry<'a> {
    el: &'a XmlElement,
    is_huge: bool,
    selected_from_ref: bool,
}

struct OrderedTables<'a> {
    sequence_selected: bool,
    entries: Vec<OrderedTableEntry<'a>>,
}

fn is_table_element_local_name(local: &str) -> Option<bool> {
    match local {
        "Table" => Some(false),
        "HugeTable" | "Table1024" => Some(true),
        _ => None,
    }
}

fn collect_ordered_table_elements(root: &XmlElement) -> Result<OrderedTables<'_>, FormatError> {
    let (sequence_selected, refs) = collect_sequence_refs(root, "TableSequence");
    let mut raw_tables: Vec<(&XmlElement, bool)> = Vec::new();
    for seq in root.children_named("TableSequence") {
        for child in seq.child_elements() {
            if let Some(is_huge) = is_table_element_local_name(child.local_name()) {
                if raw_tables.len() >= MAX_SHEETS_PER_PROJECT {
                    return Err(FormatError::Doc(DocError::TooManySheets { count: raw_tables.len() + 1, max: MAX_SHEETS_PER_PROJECT }));
                }
                raw_tables.push((child, is_huge));
            }
        }
    }
    for seq in root.children_named("HugeTableSequence") {
        for child in seq.child_elements() {
            if is_table_element_local_name(child.local_name()).is_some() {
                if raw_tables.len() >= MAX_SHEETS_PER_PROJECT {
                    return Err(FormatError::Doc(DocError::TooManySheets { count: raw_tables.len() + 1, max: MAX_SHEETS_PER_PROJECT }));
                }
                raw_tables.push((child, true));
            }
        }
    }
    for child in root.child_elements() {
        if let Some(is_huge) = is_table_element_local_name(child.local_name()) {
            if raw_tables.len() >= MAX_SHEETS_PER_PROJECT {
                return Err(FormatError::Doc(DocError::TooManySheets { count: raw_tables.len() + 1, max: MAX_SHEETS_PER_PROJECT }));
            }
            raw_tables.push((child, is_huge));
        }
    }

    let mut by_id: HashMap<&str, VecDeque<usize>> = HashMap::with_capacity(raw_tables.len());
    for (idx, &(el, _)) in raw_tables.iter().enumerate() {
        if let Some(id) = el.attr("ID").map(str::trim) {
            by_id.entry(id).or_default().push_back(idx);
        }
    }

    let mut consumed = vec![false; raw_tables.len()];
    let mut entries = Vec::with_capacity(raw_tables.len());
    for seq_ref in &refs {
        if let Some(queue) = by_id.get_mut(seq_ref.id)
            && let Some(idx) = queue.pop_front()
            && let Some(&(el, is_huge)) = raw_tables.get(idx)
        {
            if let Some(slot) = consumed.get_mut(idx) {
                *slot = true;
            }
            entries.push(OrderedTableEntry { el, is_huge, selected_from_ref: seq_ref.selected });
        }
    }
    for (idx, (el, is_huge)) in raw_tables.into_iter().enumerate() {
        if !consumed.get(idx).copied().unwrap_or(true) {
            entries.push(OrderedTableEntry { el, is_huge, selected_from_ref: is_truthy_attr(el.attr("Selected")) });
        }
    }
    Ok(OrderedTables { sequence_selected, entries })
}

struct CandidateInfo<'a> {
    el: &'a XmlElement,
    owner_table_idx: Option<usize>,
}

struct InfoImportSummary {
    sequence_selected: bool,
    selected_info_id: Option<SheetId>,
    primary_top_level_info: Option<SheetId>,
    by_raw_id: HashMap<String, SheetId>,
    by_owner_table_idx: HashMap<usize, SheetId>,
}

fn import_info_sections(
    root: &XmlElement,
    ordered_tables: &[OrderedTableEntry<'_>],
    doc: &mut ProjectDocument,
    used_ids: &mut HashSet<String>,
    warnings: &mut Vec<ImportWarning>,
    doc_ctx: &DocImportContext,
) -> Result<InfoImportSummary, FormatError> {
    let (sequence_selected, refs) = collect_sequence_refs(root, "InfoSequence");
    let mut candidates: Vec<CandidateInfo<'_>> = Vec::new();
    let max_infos = MAX_SHEETS_PER_PROJECT.saturating_sub(ordered_tables.len());
    for seq in root.children_named("InfoSequence") {
        for info_el in seq.children_named("Info") {
            if candidates.len() >= max_infos {
                return Err(FormatError::Doc(DocError::TooManySheets {
                    count: ordered_tables.len().saturating_add(candidates.len()).saturating_add(1),
                    max: MAX_SHEETS_PER_PROJECT,
                }));
            }
            candidates.push(CandidateInfo { el: info_el, owner_table_idx: None });
        }
    }
    for info_el in root.children_named("Info") {
        if candidates.len() >= max_infos {
            return Err(FormatError::Doc(DocError::TooManySheets {
                count: ordered_tables.len().saturating_add(candidates.len()).saturating_add(1),
                max: MAX_SHEETS_PER_PROJECT,
            }));
        }
        candidates.push(CandidateInfo { el: info_el, owner_table_idx: None });
    }
    for (table_idx, entry) in ordered_tables.iter().enumerate() {
        for info_el in entry.el.children_named("Info") {
            if candidates.len() >= max_infos {
                return Err(FormatError::Doc(DocError::TooManySheets {
                    count: ordered_tables.len().saturating_add(candidates.len()).saturating_add(1),
                    max: MAX_SHEETS_PER_PROJECT,
                }));
            }
            candidates.push(CandidateInfo { el: info_el, owner_table_idx: Some(table_idx) });
        }
    }

    let mut by_id: HashMap<&str, VecDeque<usize>> = HashMap::with_capacity(candidates.len());
    for (idx, cand) in candidates.iter().enumerate() {
        if let Some(id) = cand.el.attr("ID").map(str::trim) {
            by_id.entry(id).or_default().push_back(idx);
        }
    }

    let mut consumed = vec![false; candidates.len()];
    let mut ordered: Vec<(usize, bool)> = Vec::with_capacity(candidates.len());
    for seq_ref in &refs {
        if let Some(queue) = by_id.get_mut(seq_ref.id)
            && let Some(idx) = queue.pop_front()
        {
            if let Some(slot) = consumed.get_mut(idx) {
                *slot = true;
            }
            ordered.push((idx, seq_ref.selected));
        }
    }
    for (idx, cand) in candidates.iter().enumerate() {
        if !consumed.get(idx).copied().unwrap_or(true) {
            ordered.push((idx, is_truthy_attr(cand.el.attr("Selected"))));
        }
    }

    let mut selected_info_id = None;
    let mut primary_top_level_info = None;
    let mut by_raw_id = HashMap::new();
    let mut by_owner_table_idx = HashMap::new();

    for (out_idx, &(cand_idx, is_selected)) in ordered.iter().enumerate() {
        let Some(cand) = candidates.get(cand_idx) else {
            continue;
        };
        let sheet = parse_info_element(cand.el, out_idx + 1, used_ids, warnings, doc_ctx)?;
        let sheet_id = sheet.id.clone();
        if let Some(raw_id) = cand.el.attr("ID").map(str::trim).filter(|s| !s.is_empty()) {
            by_raw_id.entry(raw_id.to_owned()).or_insert_with(|| sheet_id.clone());
        }
        if let Some(table_idx) = cand.owner_table_idx {
            by_owner_table_idx.entry(table_idx).or_insert_with(|| sheet_id.clone());
        } else if primary_top_level_info.is_none() {
            primary_top_level_info = Some(sheet_id.clone());
        }
        if is_selected && selected_info_id.is_none() {
            selected_info_id = Some(sheet_id.clone());
        }
        doc.add_info_sheet(sheet)?;
    }

    Ok(InfoImportSummary { sequence_selected, selected_info_id, primary_top_level_info, by_raw_id, by_owner_table_idx })
}

fn parse_info_element(
    info_el: &XmlElement,
    one_based_idx: usize,
    used_ids: &mut HashSet<String>,
    warnings: &mut Vec<ImportWarning>,
    doc_ctx: &DocImportContext,
) -> Result<InfoSheet, FormatError> {
    let id = allocate_valid_unique_sheet_id(info_el.attr("ID"), "info", one_based_idx, used_ids, warnings);
    let raw_title = extract_element_title(info_el).unwrap_or_else(|| format!("Info {one_based_idx}"));
    let title = clamp_title(&raw_title, id.as_str(), warnings);

    let color_tag = extract_pzfx_table_color_tag(info_el);
    let num_scope = doc_ctx.numeric_scope(info_el, collect_info_decimal_evidence(info_el));
    let mut constants: Vec<(String, ConstantValue, Option<String>)> = Vec::new();
    let raw_name = |c_el: &XmlElement| {
        c_el.first_child("Name")
            .map(|el| pzfx_element_to_plain_text(el).trim().to_owned())
            .or_else(|| c_el.attr("Name").map(|s| s.trim().to_owned()))
            .unwrap_or_default()
    };
    let mut unnamed = UnnamedConstantNames::new(info_el.children_named("Constant").map(raw_name));
    for c_el in info_el.children_named("Constant") {
        let name_raw = raw_name(c_el);
        let value_el = c_el.first_child("Value");
        let has_script = value_el.is_some_and(pzfx_element_has_nonempty_script);
        let (val_plain, val_markup) = match value_el {
            Some(el) => pzfx_element_to_plain_and_markup(el),
            None => {
                let attr_val = c_el.attr("Value").map(str::to_owned).unwrap_or_default();
                (attr_val.clone(), attr_val)
            }
        };
        let val_trimmed = val_plain.trim();
        let units = c_el
            .first_child("Units")
            .map(|el| clamp_title(pzfx_element_to_plain_text(el).trim(), "units", warnings))
            .or_else(|| c_el.attr("Units").map(|s| clamp_title(s.trim(), "units", warnings)))
            .filter(|u| !u.is_empty());
        let name = if name_raw.is_empty() {
            if val_trimmed.is_empty() && units.is_none() {
                continue;
            }
            let fallback = unnamed.allocate();
            warnings.push(ImportWarning::new(
                ImportWarningKind::MissingMetadata,
                id.as_str(),
                format!("info sheet `{}` contained an unnamed constant; assigned fallback name `{fallback}`", id),
            ));
            fallback
        } else {
            clamp_title(&name_raw, "constant", warnings)
        };
        let value = if val_trimmed.is_empty() {
            ConstantValue::Empty
        } else if has_script {
            if parse_pzfx_constant_date(val_trimmed).is_some()
                || !matches!(classify_pzfx_numeric_token(val_trimmed), PzfxTokenClass::Empty | PzfxTokenClass::PlainText)
            {
                warnings.push(ImportWarning::new(
                    ImportWarningKind::CoercedValue,
                    id.as_str(),
                    format!(
                        "info sheet `{id}` constant `{name}` kept superscript/subscript value as text instead of parsing concatenated digits as a number"
                    ),
                ));
            }
            ConstantValue::Text(val_markup.trim().to_owned())
        } else if let Some(date_val) = parse_pzfx_constant_date(val_trimmed) {
            date_val
        } else if !has_redundant_leading_zero(val_trimmed)
            && let Some(num) = parse_pzfx_scalar_f64(val_trimmed, num_scope, LoneCommaReading::Thousands)
        {
            if let Some(SeparatorGuess { pattern, reading }) = num.guess {
                warnings.push(ImportWarning::new(
                    ImportWarningKind::CoercedValue,
                    id.as_str(),
                    format!(
                        "read ambiguous `{pattern}` constant `{name}` = `{val_trimmed}` on info sheet `{id}` as the {reading} number {}",
                        num.value
                    ),
                ));
            }
            ConstantValue::Number(num.value)
        } else {
            if classify_pzfx_numeric_token(val_trimmed) == PzfxTokenClass::MalformedNumeric {
                warnings.push(ImportWarning::new(ImportWarningKind::CoercedValue, id.as_str(), format!("info sheet `{id}` constant `{name}` kept malformed, overflowing, or underflowing numeric `{val_trimmed}` as text")));
            }
            ConstantValue::Text(val_markup.trim().to_owned())
        };
        constants.push((name, value, units));
    }
    let notes_markdown = collect_element_notes_text(info_el);
    let mut used_note_ids = HashSet::new();
    let info_src = id.as_str().to_owned();
    let floating_notes = extract_floating_notes(info_el, &info_src, &mut used_note_ids, warnings);
    build_info_sheet(NormalizedInfoSheetInput { id, title, color_tag, constants, notes_markdown, floating_notes })
}

struct TableImportSummary {
    sequence_selected: bool,
    selected_table_id: Option<SheetId>,
}

fn import_table_sections(
    ordered: &OrderedTables<'_>,
    info_summary: &InfoImportSummary,
    doc: &mut ProjectDocument,
    used_ids: &mut HashSet<String>,
    warnings: &mut Vec<ImportWarning>,
    total_cells: &mut usize,
    doc_ctx: &DocImportContext,
) -> Result<TableImportSummary, FormatError> {
    let mut selected_table_id = None;

    for (idx, entry) in ordered.entries.iter().enumerate() {
        let empty_table_ev = TableDecimalEvidence::default();
        let table_ev_plan = doc_ctx.table_evidences.get(idx).unwrap_or(&empty_table_ev);
        let inputs = TableParseInputs { one_based_idx: idx + 1, is_huge: entry.is_huge, used_cells: *total_cells, doc_ctx, table_ev_plan };
        let mut ds = parse_table_element(entry.el, inputs, used_ids, warnings)?;
        let actual_cells = ds.archetype.allocated_cell_slots();
        let next_total = total_cells.checked_add(actual_cells).ok_or_else(|| FormatError::XmlLimitExceeded {
            offset: 0,
            reason: format!("table `{}` cell allocation overflows budget cap ({MAX_IMPORT_CELLS})", ds.id),
        })?;
        if next_total > MAX_IMPORT_CELLS {
            let remaining = MAX_IMPORT_CELLS.saturating_sub(*total_cells);
            return Err(FormatError::XmlLimitExceeded {
                offset: 0,
                reason: format!(
                    "table `{}` cell allocation ({actual_cells}) exceeds remaining import budget ({remaining}, cap {MAX_IMPORT_CELLS})",
                    ds.id
                ),
            });
        }
        *total_cells = next_total;

        let explicit_info_id = info_summary
            .by_owner_table_idx
            .get(&idx)
            .cloned()
            .or_else(|| entry.el.attr("InfoID").map(str::trim).and_then(|raw| info_summary.by_raw_id.get(raw)).cloned());
        if let Some(linked_info_id) = explicit_info_id {
            if let Some(info_sheet) = doc.info_sheet_mut(&linked_info_id) {
                link_info_to_data_sheet(info_sheet, &mut ds, true);
            } else {
                ds.info_sheet_id = Some(linked_info_id);
            }
        } else if ds.info_sheet_id.is_none() {
            ds.info_sheet_id = info_summary.primary_top_level_info.clone().or_else(|| doc.info_sheets.first().map(|s| s.id.clone()));
        }

        if entry.selected_from_ref && selected_table_id.is_none() {
            selected_table_id = Some(ds.id.clone());
        }
        doc.add_data_sheet(ds)?;
    }

    Ok(TableImportSummary { sequence_selected: ordered.sequence_selected, selected_table_id })
}

fn apply_selection_state(doc: &mut ProjectDocument, info: &InfoImportSummary, tables: &TableImportSummary) {
    let chosen = if info.sequence_selected && info.selected_info_id.is_some() {
        info.selected_info_id.clone()
    } else if tables.selected_table_id.is_some() {
        tables.selected_table_id.clone()
    } else if info.selected_info_id.is_some() {
        info.selected_info_id.clone()
    } else {
        doc.active_sheet_id.clone().or_else(|| doc.info_sheets.first().map(|s| s.id.clone()))
    };
    let _ = tables.sequence_selected;
    if let Some(id) = chosen
        && doc.sheet_section(&id).is_some()
    {
        doc.active_sheet_id = Some(id.clone());
        doc.family_anchor_sheet_id = Some(id);
    }
}

struct TableParseInputs<'a> {
    one_based_idx: usize,
    is_huge: bool,
    used_cells: usize,
    doc_ctx: &'a DocImportContext,
    table_ev_plan: &'a TableDecimalEvidence,
}

/// Whether text such as `007` would lose digits as a number; constants like it are read as text.
pub(crate) fn has_redundant_leading_zero(trimmed: &str) -> bool {
    let body = trimmed.strip_prefix(['+', '-', '\u{2212}']).unwrap_or(trimmed);
    let bytes = body.as_bytes();
    bytes.first() == Some(&b'0') && bytes.get(1).is_some_and(u8::is_ascii_digit)
}

fn parse_mv_type_attr(y_el: &XmlElement) -> Option<VariableRole> {
    let raw = y_el.attr("MVType")?.trim();
    if raw.eq_ignore_ascii_case("categorical") {
        Some(VariableRole::Categorical)
    } else if raw.eq_ignore_ascii_case("continues") || raw.eq_ignore_ascii_case("continuous") {
        Some(VariableRole::Continuous)
    } else if raw.eq_ignore_ascii_case("label") {
        Some(VariableRole::Label)
    } else {
        None
    }
}

fn parse_display_decimals_u8(col_el: &XmlElement) -> Option<u8> {
    let raw = parse_decimals_attr(col_el)?;
    let val = u8::try_from(raw).ok()?;
    (val <= MAX_DISPLAY_DECIMALS).then_some(val)
}

fn parse_table_element(
    table_el: &XmlElement,
    inputs: TableParseInputs<'_>,
    used_ids: &mut HashSet<String>,
    warnings: &mut Vec<ImportWarning>,
) -> Result<DataSheet, FormatError> {
    let TableParseInputs { one_based_idx, is_huge, used_cells, doc_ctx, table_ev_plan } = inputs;
    let id = allocate_valid_unique_sheet_id(table_el.attr("ID"), "data", one_based_idx, used_ids, warnings);
    let raw_title = extract_element_title(table_el).unwrap_or_else(|| format!("Data {one_based_idx}"));
    let title = clamp_title(&raw_title, id.as_str(), warnings);

    let kind = resolve_table_kind(table_el.attr("TableType"), table_el.attr("ExtTableType"), is_huge, id.as_str(), warnings);
    let num_ctx = doc_ctx.numeric_scope(table_el, table_ev_plan.table_ev);
    let reps = parse_replicates_attr(table_el.attr("Replicates"));
    if let Some(raw_rep) = reps.malformed {
        warnings.push(ImportWarning::new(
            ImportWarningKind::CoercedValue,
            id.as_str(),
            format!("invalid Replicates=\"{raw_rep}\" in table `{title}`, defaulting to 1"),
        ));
    }
    if reps.count > 0 {
        validate_subcolumns(reps.count)?;
    }

    let ev_role = classify_ev_format(table_el.attr("EVFormat"));
    let y_format = table_el
        .attr("YFormat")
        .filter(|s| !s.trim().is_empty())
        .or_else(|| (ev_role == EvFormatRole::SubcolumnModeFallback).then(|| table_el.attr("EVFormat")).flatten());
    let cell_opts = CellParseOptions { ev_role, column_excluded: false, preserve_leading_zeros: false };

    let row_titles_el = table_el.first_child("RowTitlesColumn");
    let row_factor_title = row_titles_el.and_then(extract_element_title).map(|raw| clamp_title(&raw, id.as_str(), warnings));
    let row_titles_declared_subs = row_titles_el.map(|el| parse_subcolumns_attr(el, id.as_str(), "RowTitlesColumn", warnings)).transpose()?.flatten();
    let row_titles_cols = row_titles_el.map(extract_raw_subcolumn_strings).unwrap_or_default();
    warn_discarded_subcolumns(
        warnings,
        (id.as_str(), &title),
        "RowTitlesColumn",
        row_titles_cols.len(),
        row_titles_declared_subs,
        1,
        "row-title column",
    );
    let row_titles_raw = row_titles_cols.into_iter().next().unwrap_or_default();
    let row_titles: Vec<String> = row_titles_raw.iter().map(|raw| clamp_title(raw, &format!("table `{title}` row title"), warnings)).collect();

    let parsed_x = parse_table_x_column(table_el, kind, id.as_str(), cell_opts, num_ctx, (table_ev_plan, doc_ctx.legacy_curvebook_layout), warnings)?;
    let mut parsed_y = parse_table_y_columns(table_el, id.as_str(), cell_opts, num_ctx, &table_ev_plan.y_evs, warnings)?;
    let mut subcol_titles_spec = parse_subcolumn_titles_element(table_el, id.as_str(), warnings);

    let y_resolution = resolve_subcolumn_mode(kind, y_format, reps, &parsed_y, id.as_str(), warnings)?;
    let subcolumn_mode = widen_y_subcolumn_mode(kind, y_resolution.mode, &parsed_y)?;
    if matches!(subcolumn_mode, SubcolumnMode::MeanLowHigh | SubcolumnMode::UpperLowerLimits | SubcolumnMode::MedianIqr)
        && kind != TableKind::Nested
        // Older CurveBook releases flattened per-column titles, so those cannot be matched up yet.
        && let Some(spec) = subcol_titles_spec.as_ref().filter(|spec| !(doc_ctx.legacy_curvebook_layout && spec.is_per_column()))
    {
        spec.fill_missing_titles(&mut parsed_y, subcolumn_mode.subcolumn_count());
    }
    let limits_lower_first = doc_ctx.legacy_curvebook_layout && legacy_limits_are_lower_first(parsed_y.iter().map(|col| col.subcolumns.as_slice()));
    let y_err_meta =
        ErrorSubcolumnMeta { mode: subcolumn_mode, is_plus_minus: y_resolution.is_plus_minus, is_no_n: y_resolution.is_no_n, limits_lower_first };
    let upper_limit_first: Vec<bool> = parsed_y
        .iter_mut()
        .map(|col| normalize_error_subcolumns(&mut col.subcolumns, &mut col.sub_titles, y_err_meta, (id.as_str(), &col.title), warnings))
        .collect();

    let max_y_rows = parsed_y.iter().flat_map(|col| col.subcolumns.iter().map(Vec::len)).max().unwrap_or(0);
    let max_x_rows = parsed_x.cols.iter().map(Vec::len).max().unwrap_or(0);
    let row_count = row_titles.len().max(max_x_rows).max(max_y_rows);
    validate_rows(row_count)?;

    let mut padded_row_titles = row_titles;
    padded_row_titles.resize(row_count, String::new());
    let has_row_titles = padded_row_titles.iter().any(|s| !s.is_empty());

    warn_discarded_x_subcolumns(warnings, (id.as_str(), &title), kind, &parsed_x, has_row_titles);
    if kind != TableKind::Nested {
        let allowed_y_subs = allowed_y_subcolumns_for_kind(kind, subcolumn_mode);
        let mode_desc = format!("{kind:?} mode {subcolumn_mode:?}");
        for col in &parsed_y {
            warn_discarded_subcolumns(
                warnings,
                (id.as_str(), &title),
                &col.title,
                col.subcolumns.len(),
                col.declared_subcolumns,
                allowed_y_subs,
                &mode_desc,
            );
        }
    }
    emit_table_numeric_cell_warnings(
        warnings,
        (id.as_str(), &title),
        &TableNumericStatsView {
            kind,
            x_mode: &parsed_x.mode,
            x_title: &parsed_x.title,
            subcolumn_mode,
            x_sub_stats: &parsed_x.sub_stats,
            parsed_y: &parsed_y,
        },
    );

    let remaining_cells = MAX_IMPORT_CELLS.saturating_sub(used_cells);
    let table_cells = estimate_table_cells(kind, subcolumn_mode, &parsed_x.mode, &parsed_y, row_count)?;
    if table_cells > remaining_cells {
        return Err(FormatError::XmlLimitExceeded {
            offset: 0,
            reason: format!(
                "table `{id}` cell allocation ({table_cells}) exceeds remaining import budget ({remaining_cells}, cap {MAX_IMPORT_CELLS})"
            ),
        });
    }

    let (effective_row_titles, effective_has_row_titles) =
        resolve_effective_row_titles(kind, &parsed_x, padded_row_titles, has_row_titles, row_count, &title, warnings);
    let mut arch = build_table_archetype(&PzfxTableBuildCtx {
        kind,
        subcolumn_mode,
        parsed_x: &parsed_x,
        parsed_y: &parsed_y,
        row_titles: effective_row_titles,
        has_row_titles: effective_has_row_titles,
        row_factor_title: row_factor_title.as_deref(),
        row_count,
    })?;
    if let Some(spec) = subcol_titles_spec.as_mut().filter(|_| doc_ctx.legacy_curvebook_layout) {
        spec.unflatten_legacy(&arch);
    }
    apply_table_subcolumn_titles(&mut arch, &parsed_y, subcol_titles_spec.as_ref(), &upper_limit_first);
    warn_domain_and_non_numeric_anomalies(id.as_str(), kind, &parsed_x.cols, &parsed_y, warnings);

    let format_metadata = build_pzfx_format_metadata(table_el, &parsed_x, &parsed_y, id.as_str(), row_count, warnings);
    let mut sheet = DataSheet::new(id, title, arch)?;
    sheet.color_tag = extract_pzfx_table_color_tag(table_el);
    sheet.format_metadata = format_metadata;
    let sheet_src = sheet.id.as_str().to_owned();
    let mut used_note_ids = HashSet::new();
    sheet.floating_notes = extract_floating_notes(table_el, &sheet_src, &mut used_note_ids, warnings);
    if let Some(table_notes) = collect_element_notes_text(table_el) {
        let draft = FloatingNote::new("note-1", RectPt::new(16.0, 16.0, 220.0, 64.0), table_notes);
        push_capped_floating_note(&mut sheet.floating_notes, draft, &sheet_src, &mut used_note_ids, warnings);
    }
    Ok(sheet)
}

struct ParsedXColumn<'a> {
    source_el: Option<&'a XmlElement>,
    advanced_el: Option<&'a XmlElement>,
    title: String,
    mode: XColumnMode,
    display_decimals: Option<u8>,
    scientific: bool,
    declared_subs: Option<usize>,
    sub_titles: Vec<Option<String>>,
    cols: Vec<Vec<Cell>>,
    sub_stats: Vec<SubcolumnNumericStats>,
    is_text_x: bool,
    is_start_end_date: bool,
    /// `<XAdvancedColumn>` holds end dates, which are kept as `x_error_cells`.
    has_end_dates: bool,
}

fn parse_table_x_column<'a>(
    table_el: &'a XmlElement,
    kind: TableKind,
    table_id: &str,
    cell_opts: CellParseOptions,
    num_ctx: NumericParseScope,
    (table_ev_plan, legacy_curvebook_layout): (&TableDecimalEvidence, bool),
    warnings: &mut Vec<ImportWarning>,
) -> Result<ParsedXColumn<'a>, FormatError> {
    let x_el = table_el.first_child("XColumn");
    let x_adv_el = table_el.first_child("XAdvancedColumn");
    let primary_el = x_el.or(x_adv_el);

    let mut chosen_el = primary_el;
    let mut x_sub_titles = Vec::new();
    let mut x_sub_stats = Vec::new();
    let primary_x_ev = if x_el.is_some() { table_ev_plan.x_ev } else { table_ev_plan.x_adv_ev }.unwrap_or_default();
    let mut x_cols = if let Some(el) = primary_el {
        let x_opts = CellParseOptions { column_excluded: element_is_excluded(el), ..cell_opts };
        let (subs_t, cols, stats) = extract_labeled_subcolumns(el, primary_x_ev, table_id, warnings, x_opts, num_ctx);
        x_sub_titles = subs_t;
        x_sub_stats = stats;
        cols
    } else {
        Vec::new()
    };

    if x_cols.iter().all(Vec::is_empty)
        && let Some(adv_el) = x_adv_el
        && x_el.is_some()
    {
        let adv_opts = CellParseOptions { column_excluded: element_is_excluded(adv_el), ..cell_opts };
        let adv_ev = table_ev_plan.x_adv_ev.unwrap_or_default();
        let (subs_t, cols, stats) = extract_labeled_subcolumns(adv_el, adv_ev, table_id, warnings, adv_opts, num_ctx);
        if cols.iter().any(|c| !c.is_empty()) {
            chosen_el = Some(adv_el);
            x_sub_titles = subs_t;
            x_sub_stats = stats;
            x_cols = cols;
        }
    }

    let x_declared_subs = chosen_el.map(|el| parse_subcolumns_attr(el, table_id, "XColumn", warnings)).transpose()?.flatten().or_else(|| {
        if chosen_el.is_some() {
            None
        } else {
            x_adv_el.and_then(|el| parse_subcolumns_attr(el, table_id, "XAdvancedColumn", warnings).ok().flatten())
        }
    });
    let explicit_x_title =
        x_el.and_then(extract_element_title).or_else(|| x_adv_el.and_then(extract_element_title)).map(|raw| clamp_title(&raw, table_id, warnings));
    let display_decimals = x_el.and_then(parse_display_decimals_u8).or_else(|| x_adv_el.and_then(parse_display_decimals_u8));
    let scientific =
        x_el.is_some_and(|el| is_truthy_attr(attr_ci(el, "scientific"))) || x_adv_el.is_some_and(|el| is_truthy_attr(attr_ci(el, "scientific")));

    let x_resolution = resolve_x_mode(
        &PzfxXModeCtx {
            kind,
            table_el,
            x_el: x_el.or(x_adv_el),
            explicit_x_title: explicit_x_title.as_deref(),
            x_cols: &x_cols,
            x_declared_subs,
            scope: num_ctx,
            table_id,
        },
        warnings,
    )?;
    let x_mode = x_resolution.mode;
    let x_title = explicit_x_title.unwrap_or_else(|| match &x_mode {
        XColumnMode::DateOrElapsedTime { unit_label } => unit_label.clone(),
        _ => String::from("X"),
    });
    let x_err_meta = ErrorSubcolumnMeta {
        mode: match x_mode {
            XColumnMode::Numbers { subcolumn_mode } => subcolumn_mode,
            _ => SubcolumnMode::Single,
        },
        is_plus_minus: x_resolution.is_plus_minus,
        is_no_n: x_resolution.is_no_n,
        limits_lower_first: legacy_curvebook_layout && legacy_limits_are_lower_first(std::iter::once(x_cols.as_slice())),
    };
    normalize_error_subcolumns(&mut x_cols, &mut x_sub_titles, x_err_meta, (table_id, &x_title), warnings);

    Ok(ParsedXColumn {
        source_el: chosen_el,
        advanced_el: x_adv_el,
        title: x_title,
        mode: x_mode,
        display_decimals,
        scientific,
        declared_subs: x_declared_subs,
        sub_titles: x_sub_titles,
        cols: x_cols,
        sub_stats: x_sub_stats,
        is_text_x: x_resolution.is_text_x,
        is_start_end_date: x_resolution.is_start_end_date,
        has_end_dates: x_adv_el
            .is_some_and(|el| extract_raw_subcolumn_strings(el).get(1).is_some_and(|end| end.iter().any(|raw| !raw.trim().is_empty()))),
    })
}

fn parse_table_y_columns(
    table_el: &XmlElement,
    table_id: &str,
    cell_opts: CellParseOptions,
    num_ctx: NumericParseScope,
    y_evs: &[DecimalEvidence],
    warnings: &mut Vec<ImportWarning>,
) -> Result<Vec<ParsedYColumn>, FormatError> {
    let mut y_elements: Vec<&XmlElement> =
        table_el.children_named("YColumn").chain(table_el.children_named("Column")).chain(table_el.children_named("VariableColumn")).collect();
    if y_elements.len() > MAX_DATA_SETS && y_elements.len() <= 32_768 {
        let orig_len = y_elements.len();
        while y_elements.len() > MAX_DATA_SETS && y_elements.last().is_some_and(|el| pzfx_column_is_all_blank(el)) {
            y_elements.pop();
        }
        if y_elements.len() < orig_len {
            warnings.push(ImportWarning::new(
                ImportWarningKind::TruncatedMetadata,
                table_id,
                format!(
                    "trimmed {} trailing blank Y column(s) in table `{table_id}` beyond the {MAX_DATA_SETS}-column limit",
                    orig_len - y_elements.len()
                ),
            ));
        }
    }
    validate_data_sets(y_elements.len())?;

    let mut parsed_y: Vec<ParsedYColumn> = Vec::with_capacity(y_elements.len());
    for (c_idx, y_el) in y_elements.iter().enumerate() {
        let col_title = extract_element_title(y_el).map(|raw| clamp_title(&raw, table_id, warnings)).unwrap_or_else(|| default_column_label(c_idx));
        let declared_subcolumns = parse_subcolumns_attr(y_el, table_id, &col_title, warnings)?;
        let display_decimals = parse_display_decimals_u8(y_el);
        let scientific = is_truthy_attr(attr_ci(y_el, "scientific"));
        let mv_type = parse_mv_type_attr(y_el);
        let y_opts = CellParseOptions { column_excluded: element_is_excluded(y_el), preserve_leading_zeros: matches!(mv_type, Some(VariableRole::Label | VariableRole::Categorical)), ..cell_opts };
        let col_ev = y_evs.get(c_idx).copied().unwrap_or_default();
        let (sub_titles, subcolumns, sub_stats) = extract_labeled_subcolumns(y_el, col_ev, table_id, warnings, y_opts, num_ctx);
        parsed_y.push(ParsedYColumn {
            title: col_title,
            declared_subcolumns,
            display_decimals,
            scientific,
            mv_type,
            sub_titles,
            subcolumns,
            sub_stats,
        });
    }
    Ok(parsed_y)
}

fn resolve_effective_row_titles(
    kind: TableKind,
    parsed_x: &ParsedXColumn<'_>,
    padded_row_titles: Vec<String>,
    has_row_titles: bool,
    row_count: usize,
    title: &str,
    warnings: &mut Vec<ImportWarning>,
) -> (Vec<String>, bool) {
    let is_text_x = parsed_x.is_text_x;
    let x_el = parsed_x.source_el;
    if kind == TableKind::PartsOfWhole
        && !has_row_titles
        && let Some(first_x_raw) = x_el.and_then(|el| extract_raw_subcolumn_strings(el).into_iter().next())
    {
        let mut labels: Vec<String> = first_x_raw.iter().map(|raw| clamp_title(raw, &format!("table `{title}` slice label"), warnings)).collect();
        labels.resize(row_count, String::new());
        (labels, true)
    } else if kind == TableKind::Xy
        && is_text_x
        && !has_row_titles
        && let Some(first_x_raw) = x_el.and_then(|el| extract_raw_subcolumn_strings(el).into_iter().next())
    {
        let mut labels: Vec<String> = first_x_raw.iter().map(|raw| clamp_title(raw, &format!("table `{title}` row title"), warnings)).collect();
        labels.resize(row_count, String::new());
        let any_non_empty = labels.iter().any(|s| !s.is_empty());
        (labels, any_non_empty)
    } else {
        (padded_row_titles, has_row_titles)
    }
}

struct ParsedYColumn {
    title: String,
    declared_subcolumns: Option<usize>,
    display_decimals: Option<u8>,
    scientific: bool,
    mv_type: Option<VariableRole>,
    sub_titles: Vec<Option<String>>,
    subcolumns: Vec<Vec<Cell>>,
    sub_stats: Vec<SubcolumnNumericStats>,
}

fn pzfx_column_is_all_blank(col_el: &XmlElement) -> bool {
    if element_is_excluded(col_el) {
        return false;
    }
    let check_d = |d: &XmlElement| !element_is_excluded(d) && pzfx_element_to_plain_text(d).trim().is_empty();
    col_el.children_named("d").all(check_d)
        && col_el.children_named("Subcolumn").all(|sub| !element_is_excluded(sub) && sub.children_named("d").all(check_d))
}

fn build_pzfx_format_metadata(
    table_el: &XmlElement,
    parsed_x: &ParsedXColumn<'_>,
    parsed_y: &[ParsedYColumn],
    table_id: &str,
    row_count: usize,
    warnings: &mut Vec<ImportWarning>,
) -> Option<TableFormatMetadata> {
    let mut meta = TableFormatMetadata {
        x_scientific: parsed_x.scientific,
        scientific_columns: parsed_y.iter().enumerate().filter_map(|(idx, col)| col.scientific.then_some(idx)).collect(),
        ..TableFormatMetadata::default()
    };
    if let Some(zd) =
        attr_ci(table_el, "zerodate").or_else(|| parsed_x.advanced_el.and_then(|el| attr_ci(el, "zerodate"))).map(str::trim).filter(|s| !s.is_empty())
    {
        meta.x_zero_date = Some(clamp_title(zd, table_id, warnings));
    }
    if let Some(adv_el) = parsed_x.advanced_el {
        let (td, end_dates) = parse_x_advanced_time_display(table_el, adv_el, table_id, row_count, warnings);
        meta.x_time_display = td;
        if let Some(end_cells) = end_dates {
            meta.x_error_cells = end_cells;
        }
    }
    (!meta.is_empty()).then_some(meta)
}

/// A finite number written exactly as CurveBook writes it, so reading it as a number loses nothing.
fn canonical_number(raw: &str) -> Option<f64> {
    raw.parse::<f64>().ok().filter(|v| v.is_finite() && v.to_string() == raw)
}

fn parse_x_advanced_time_display(
    table_el: &XmlElement,
    adv_el: &XmlElement,
    table_id: &str,
    row_count: usize,
    warnings: &mut Vec<ImportWarning>,
) -> (Option<XTimeDisplayFormat>, Option<Vec<Cell>>) {
    let title = extract_element_title(adv_el).map(|raw| clamp_title(&raw, table_id, warnings)).filter(|s| !s.is_empty());
    let display_decimals = parse_display_decimals_u8(adv_el);
    let format_hint = attr_ci(adv_el, "xformat")
        .or_else(|| attr_ci(adv_el, "format"))
        .or_else(|| attr_ci(table_el, "xformat"))
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|raw| clamp_title(raw, table_id, warnings));
    let mut raw_subs = extract_raw_subcolumn_strings(adv_el).into_iter();
    warn_x_advanced_excluded_start_dates(adv_el, table_id, row_count, warnings);
    let mut formatted_labels = raw_subs
        .next()
        .map(|raw_col| raw_col.into_iter().take(row_count).map(|raw| clamp_title(raw.trim(), &format!("table `{table_id}` XAdvancedColumn"), warnings)).collect::<Vec<String>>())
        .unwrap_or_default();
    if formatted_labels.iter().all(|s| s.is_empty()) {
        formatted_labels.clear();
    }
    // Beside real dates, entries such as `9.10` are dates too; beside plain numbers they are numbers.
    let first_is_numeric = !formatted_labels.is_empty() && formatted_labels.iter().all(|s| s.is_empty() || canonical_number(s).is_some());
    let end_dates = adv_el.children_named("Subcolumn").nth(1).and_then(|sub_el| {
        let sub_excluded = element_is_excluded(sub_el);
        let mut cells: Vec<Cell> = sub_el
            .children_named("d")
            .take(row_count)
            .map(|d_el| {
                let s = clamp_title(pzfx_element_to_markup(d_el).trim(), &format!("table `{table_id}` XAdvancedColumn"), warnings);
                let number = canonical_number(&s).filter(|_| first_is_numeric);
                let value = match number {
                    Some(v) => CellValue::Number(v),
                    None if s.is_empty() => CellValue::Empty,
                    None => CellValue::Text(s),
                };
                Cell { value, excluded: sub_excluded || element_is_excluded(d_el) }
            })
            .collect();
        if cells.iter().all(|c| c.is_empty() && !c.excluded) {
            return None;
        }
        cells.resize(row_count, Cell::empty());
        Some(cells)
    });
    let td = XTimeDisplayFormat { title, display_decimals, format_hint, formatted_labels };
    ((!td.is_empty()).then_some(td), end_dates)
}

fn estimate_table_cells(
    kind: TableKind,
    subcolumn_mode: SubcolumnMode,
    x_mode: &XColumnMode,
    parsed_y: &[ParsedYColumn],
    row_count: usize,
) -> Result<usize, FormatError> {
    let overflow = || FormatError::XmlLimitExceeded { offset: 0, reason: format!("table cell count overflows budget cap of {MAX_IMPORT_CELLS}") };
    match kind {
        TableKind::Xy => {
            validate_subcolumns(subcolumn_mode.subcolumn_count())?;
            let x_subs = x_mode.subcolumn_count();
            let y_cols = parsed_y.len().checked_mul(subcolumn_mode.subcolumn_count()).ok_or_else(overflow)?;
            let total_cols = x_subs.checked_add(y_cols).ok_or_else(overflow)?;
            total_cols.checked_mul(row_count).ok_or_else(overflow)
        }
        TableKind::Column | TableKind::Grouped => {
            validate_subcolumns(subcolumn_mode.subcolumn_count())?;
            let total_cols = parsed_y.len().checked_mul(subcolumn_mode.subcolumn_count()).ok_or_else(overflow)?;
            total_cols.checked_mul(row_count).ok_or_else(overflow)
        }
        TableKind::Contingency | TableKind::PartsOfWhole | TableKind::MultipleVariables => parsed_y.len().checked_mul(row_count).ok_or_else(overflow),
        TableKind::Survival => {
            let total_cols = parsed_y.len().checked_add(1).ok_or_else(overflow)?;
            total_cols.checked_mul(row_count).ok_or_else(overflow)
        }
        TableKind::Nested => {
            let max_units = parsed_y.iter().map(|col| col.subcolumns.len().max(col.declared_subcolumns.unwrap_or(0))).max().unwrap_or(1).max(1);
            validate_subcolumns(max_units)?;
            let mut total: usize = 0;
            for col in parsed_y {
                let units = col.subcolumns.len().max(col.declared_subcolumns.unwrap_or(0)).max(1);
                let group_cells = units.checked_mul(row_count).ok_or_else(overflow)?;
                total = total.checked_add(group_cells).ok_or_else(overflow)?;
            }
            Ok(total)
        }
    }
}

struct PzfxTableBuildCtx<'a> {
    kind: TableKind,
    subcolumn_mode: SubcolumnMode,
    parsed_x: &'a ParsedXColumn<'a>,
    parsed_y: &'a [ParsedYColumn],
    row_titles: Vec<String>,
    has_row_titles: bool,
    row_factor_title: Option<&'a str>,
    row_count: usize,
}

fn build_table_archetype(ctx: &PzfxTableBuildCtx<'_>) -> Result<TableArchetype, FormatError> {
    let PzfxTableBuildCtx { kind, subcolumn_mode, parsed_x, parsed_y, ref row_titles, has_row_titles, row_factor_title, row_count } = *ctx;
    let row_titles = row_titles.clone();
    let x_subcolumn_titles =
        if kind == TableKind::Xy { build_optional_subcolumn_titles(&parsed_x.sub_titles, parsed_x.mode.subcolumn_count()) } else { Vec::new() };
    let effective_row_titles = if kind == TableKind::PartsOfWhole && !has_row_titles { vec![String::new(); row_count] } else { row_titles };
    let datasets = parsed_y
        .iter()
        .map(|col| NormalizedDatasetColumn {
            title: Some(col.title.clone()),
            display_decimals: col.display_decimals,
            subcolumn_titles: None,
            subcolumns: col.subcolumns.clone(),
            mv_role: col.mv_type,
            mv_role_locked: true,
            nested_units: (kind == TableKind::Nested).then(|| col.subcolumns.len().max(col.declared_subcolumns.unwrap_or(0)).max(1)),
        })
        .collect();

    build_table_archetype_from_normalized(NormalizedTableInput {
        kind,
        subcolumn_mode,
        row_count,
        x_mode: parsed_x.mode.clone(),
        x_title: Some(parsed_x.title.clone()),
        x_display_decimals: parsed_x.display_decimals,
        x_subcolumn_titles,
        x_subcolumns: parsed_x.cols.clone(),
        row_titles: effective_row_titles,
        row_titles_expanded: has_row_titles,
        row_factor_title: row_factor_title.map(str::to_owned),
        datasets,
    })
}
