//! OOXML `<mergeCell>` fast-slice discovery, overlapping anchor collection, A1 range parsing, and merge expansion.

use std::collections::{HashMap, HashSet};

use curvebook_doc::{CellValue, DocError, MAX_DATA_SETS, MAX_ROWS, MAX_SUBCOLUMNS, validate_rows};
use quick_xml::Reader;
use quick_xml::events::Event;

use curvebook_format_core::csv::MAX_IMPORT_CELLS;
use curvebook_format_core::error::FormatError;

use super::styles::XlsxDateFormatKind;
use super::worksheet::{enter_depth, parse_cell_ref, parse_merge_cell_element, reader_offset, reserve_text_bytes};
use super::{MAX_MERGED_RANGES_PER_SHEET, MAX_XLSX_SPARSE_MAP_BYTES, MergeRange, ParsedWorksheet};

pub(super) fn merge_anchor_range_for_import(
    parsed_range: Option<MergeRange>,
    fill_merged_cells: bool,
    skip_rows: usize,
    effective_header_rows: usize,
) -> Option<MergeRange> {
    let mr = parsed_range?;
    if fill_merged_cells {
        return Some(mr);
    }
    if effective_header_rows == 0 {
        return None;
    }
    let total_rows = mr.r2.saturating_sub(mr.r1).saturating_add(1);
    let skipped = skip_rows.min(total_rows);
    let remaining = total_rows.saturating_sub(skipped);
    let header_count = effective_header_rows.min(remaining);
    if header_count == 0 {
        return None;
    }
    let header_r1 = mr.r1.saturating_add(skipped);
    let header_r2 = header_r1.saturating_add(header_count - 1).min(mr.r2);
    Some(MergeRange { r1: header_r1, c1: mr.c1, r2: header_r2, c2: mr.c2 })
}

const fn is_xml_prefix_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.') || b >= 0x80
}

fn has_merge_cell_open_tag(segment: &str) -> bool {
    let bytes = segment.as_bytes();
    let mut search_from = 0_usize;
    while let Some(rel) = segment.get(search_from..).and_then(|s| s.find("mergeCell")) {
        let name_pos = search_from + rel;
        let after_name = name_pos + "mergeCell".len();
        let next_b = bytes.get(after_name).copied();
        let is_merge_tag_suffix = matches!(next_b, Some(b' ' | b'\t' | b'\r' | b'\n' | b'/' | b'>'))
            || (next_b == Some(b's') && bytes.get(after_name + 1).is_some_and(|b| matches!(b, b' ' | b'\t' | b'\r' | b'\n' | b'/' | b'>')));
        if is_merge_tag_suffix {
            let mut tag_start = name_pos;
            if tag_start > 0 && bytes.get(tag_start - 1) == Some(&b':') {
                tag_start -= 1;
                let prefix_end = tag_start;
                while tag_start > 0 && bytes.get(tag_start - 1).is_some_and(|&b| is_xml_prefix_byte(b)) {
                    tag_start -= 1;
                }
                if tag_start == prefix_end {
                    search_from = after_name;
                    continue;
                }
            }
            if tag_start > 0 && bytes.get(tag_start - 1) == Some(&b'<') {
                return true;
            }
        }
        search_from = after_name;
    }
    false
}

/// XML 1.0 fast path locating the single `<[prefix:]mergeCells>...</[prefix:]mergeCells>` slice
/// without tokenizing `<sheetData>` when the document contains no comments, CDATA, declarations
/// (`<!`), or post-prolog processing instructions (`<?`). Returns `None` to fall back to a full
/// `quick_xml::Reader` pass on any ambiguity.
pub(super) fn find_fast_merge_cells_slice(xml: &str) -> Option<(usize, &str)> {
    if xml.contains("<!") {
        return None;
    }
    let trimmed = xml.trim_start_matches([' ', '\t', '\r', '\n']);
    let after_decl = if let Some(rest) = trimmed.strip_prefix("<?xml")
        && rest.as_bytes().first().is_some_and(|b| matches!(b, b' ' | b'\t' | b'\r' | b'\n'))
        && let Some((_, tail)) = rest.split_once("?>")
    {
        tail
    } else {
        trimmed
    };
    if after_decl.contains("<?") {
        return None;
    }

    let bytes = xml.as_bytes();
    let mut search_from = 0_usize;
    let mut found: Option<(usize, &str, usize)> = None;
    while let Some(rel) = xml.get(search_from..).and_then(|s| s.find("mergeCells")) {
        let name_pos = search_from + rel;
        let after_name = name_pos + "mergeCells".len();
        if bytes.get(after_name).is_some_and(|b| matches!(b, b' ' | b'\t' | b'\r' | b'\n' | b'/' | b'>')) {
            let mut tag_start = name_pos;
            if tag_start > 0 && bytes.get(tag_start - 1) == Some(&b':') {
                tag_start -= 1;
                let prefix_end = tag_start;
                while tag_start > 0 && bytes.get(tag_start - 1).is_some_and(|&b| is_xml_prefix_byte(b)) {
                    tag_start -= 1;
                }
                if tag_start == prefix_end {
                    search_from = after_name;
                    continue;
                }
            }
            if tag_start > 0 && bytes.get(tag_start - 1) == Some(&b'<') {
                let open_lt = tag_start - 1;
                let full_name = xml.get(tag_start..after_name)?;
                found = Some((open_lt, full_name, after_name));
                break;
            }
        }
        search_from = after_name;
    }

    let (open_lt, full_name, after_name) = found?;
    let open_end_rel = curvebook_format_core::xml::find_xml_tag_end(xml.get(after_name..)?)?;
    let open_gt = after_name + open_end_rel;
    let is_self_closing = xml.get(after_name..open_gt)?.trim_end_matches([' ', '\t', '\r', '\n']).ends_with('/');
    let slice_end = if is_self_closing {
        open_gt + 1
    } else {
        let close_needle = format!("</{full_name}");
        let close_rel = xml.get(open_gt + 1..)?.find(&close_needle)?;
        let close_start = open_gt + 1 + close_rel;
        let after_close_name = close_start + close_needle.len();
        let close_rest = xml.get(after_close_name..)?;
        let ws_len = close_rest.bytes().take_while(|b| matches!(b, b' ' | b'\t' | b'\r' | b'\n')).count();
        if close_rest.as_bytes().get(ws_len) != Some(&b'>') {
            return None;
        }
        after_close_name + ws_len + 1
    };

    if has_merge_cell_open_tag(xml.get(..open_lt)?) || has_merge_cell_open_tag(xml.get(slice_end..)?) {
        return None;
    }
    Some((open_lt, xml.get(open_lt..slice_end)?))
}

pub(super) fn collect_overlapping_merge_anchors(xml: &str, mr: MergeRange) -> Result<HashSet<(usize, usize)>, FormatError> {
    if !xml.contains("mergeCell") {
        return Ok(HashSet::new());
    }
    if let Some((base_offset, slice)) = find_fast_merge_cells_slice(xml) {
        return collect_merge_anchors_from_xml(slice, base_offset, mr);
    }
    collect_merge_anchors_from_xml(xml, 0, mr)
}

fn collect_merge_anchors_from_xml(xml: &str, base_offset: usize, mr: MergeRange) -> Result<HashSet<(usize, usize)>, FormatError> {
    let mut reader = Reader::from_str(xml);
    reader.config_mut().check_end_names = true;
    let mut depth = 0_usize;
    let mut merge_tag_count = 0_usize;
    let mut anchors = HashSet::new();

    loop {
        let offset = base_offset.saturating_add(reader_offset(&reader));
        let event = reader.read_event().map_err(|err| FormatError::XmlParse { offset, reason: format!("malformed worksheet XML: {err}") })?;
        match event {
            Event::Start(start) => {
                depth = enter_depth(depth)?;
                if start.local_name().as_ref() == "mergeCell" {
                    if merge_tag_count >= MAX_MERGED_RANGES_PER_SHEET {
                        return Err(FormatError::ZipBomb { reason: format!("worksheet mergedCells count exceeds {MAX_MERGED_RANGES_PER_SHEET}") });
                    }
                    merge_tag_count = merge_tag_count.saturating_add(1);
                    if let Some(m) = parse_merge_cell_element(&start, offset)?
                        && m.intersects(mr)
                    {
                        anchors.insert((m.r1, m.c1));
                    }
                }
            }
            Event::Empty(start) => {
                let _ = enter_depth(depth)?;
                if start.local_name().as_ref() == "mergeCell" {
                    if merge_tag_count >= MAX_MERGED_RANGES_PER_SHEET {
                        return Err(FormatError::ZipBomb { reason: format!("worksheet mergedCells count exceeds {MAX_MERGED_RANGES_PER_SHEET}") });
                    }
                    merge_tag_count = merge_tag_count.saturating_add(1);
                    if let Some(m) = parse_merge_cell_element(&start, offset)?
                        && m.intersects(mr)
                    {
                        anchors.insert((m.r1, m.c1));
                    }
                }
            }
            Event::End(_) => {
                if depth == 0 {
                    return Err(FormatError::XmlParse { offset, reason: String::from("unexpected closing tag in worksheet XML") });
                }
                depth -= 1;
            }
            Event::DocType(_) => {
                return Err(FormatError::XmlParse { offset, reason: String::from("DOCTYPE declarations are forbidden in XLSX XML") });
            }
            Event::Eof => break,
            _ => {}
        }
    }

    Ok(anchors)
}

pub(super) fn parse_a1_cell_range(raw: &str) -> Result<MergeRange, FormatError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(FormatError::InvalidPipeline { reason: String::from("`cell_range` cannot be empty") });
    }
    let (start_raw, end_raw) = trimmed.split_once(':').unwrap_or((trimmed, trimmed));
    let (c1, Some(r1)) = parse_cell_ref(start_raw.trim(), 0)? else {
        return Err(FormatError::InvalidPipeline {
            reason: format!("invalid `cell_range` start reference `{start_raw}` (expected A1 notation like `B4:M11`)"),
        });
    };
    let (c2, Some(r2)) = parse_cell_ref(end_raw.trim(), 0)? else {
        return Err(FormatError::InvalidPipeline {
            reason: format!("invalid `cell_range` end reference `{end_raw}` (expected A1 notation like `B4:M11`)"),
        });
    };
    let mr = MergeRange { r1: r1.min(r2), c1: c1.min(c2), r2: r1.max(r2), c2: c1.max(c2) };
    let rows = mr.r2 - mr.r1 + 1;
    let cols = mr.c2 - mr.c1 + 1;
    validate_rows(rows)?;
    let max_cols = MAX_DATA_SETS.saturating_mul(MAX_SUBCOLUMNS).saturating_add(4);
    if cols > max_cols {
        return Err(FormatError::Doc(DocError::TooManyDataSets { count: cols, max: MAX_DATA_SETS }));
    }
    let cells = rows.checked_mul(cols).ok_or_else(|| FormatError::InvalidPipeline { reason: String::from("`cell_range` dimensions overflow") })?;
    if cells > MAX_IMPORT_CELLS {
        return Err(FormatError::Doc(DocError::TooManyCells { count: cells, max: MAX_IMPORT_CELLS }));
    }
    Ok(mr)
}

pub(super) fn expand_merged_cells(
    ws: &mut ParsedWorksheet,
    parsed_range: Option<MergeRange>,
    skip_rows: usize,
    cumulative_text_bytes: &mut usize,
) -> Result<(), FormatError> {
    expand_merged_cells_with_sparse_limit(ws, parsed_range, skip_rows, MAX_XLSX_SPARSE_MAP_BYTES, cumulative_text_bytes)
}

pub(super) fn expand_merged_cells_with_sparse_limit(
    ws: &mut ParsedWorksheet,
    parsed_range: Option<MergeRange>,
    skip_rows: usize,
    max_sparse_bytes: usize,
    cumulative_text_bytes: &mut usize,
) -> Result<(), FormatError> {
    let merges = ws.merges.clone();
    let anchor_date_kinds: HashMap<(usize, usize), XlsxDateFormatKind> =
        if ws.date_time_cells.is_empty() { HashMap::new() } else { ws.date_time_cells.iter().map(|&(r, c, dk)| ((r, c), dk)).collect() };
    let max_cols = MAX_DATA_SETS.saturating_mul(MAX_SUBCOLUMNS).saturating_add(4);
    let mut added = 0_usize;
    for m in merges {
        if let Some(mr) = parsed_range
            && !m.intersects(mr)
        {
            continue;
        }
        let min_row = match parsed_range {
            Some(mr) => mr.r1.saturating_add(skip_rows),
            None => skip_rows,
        };
        if m.r2 < min_row {
            continue;
        }
        let Some(anchor) = ws.cells.get(&(m.r1, m.c1)).cloned() else {
            continue;
        };
        if anchor.is_empty() {
            continue;
        }
        let (r_start, r_end, c_start, c_end) = match parsed_range {
            Some(mr) => (m.r1.max(min_row), m.r2.min(mr.r2), m.c1.max(mr.c1), m.c2.min(mr.c2)),
            None => (m.r1.max(min_row), m.r2, m.c1, m.c2),
        };
        if r_start > r_end {
            continue;
        }
        if parsed_range.is_none() {
            if r_end >= MAX_ROWS {
                return Err(FormatError::Doc(DocError::TooManyRows { count: r_end + 1, max: MAX_ROWS }));
            }
            if c_end >= max_cols {
                return Err(FormatError::Doc(DocError::TooManyDataSets { count: c_end + 1, max: MAX_DATA_SETS }));
            }
        }
        let span_r = r_end.saturating_sub(r_start).saturating_add(1);
        let span_c = c_end.saturating_sub(c_start).saturating_add(1);
        let span_cells = span_r
            .checked_mul(span_c)
            .ok_or_else(|| FormatError::InvalidPipeline { reason: String::from("merged cell range dimensions overflow") })?;
        added = added.saturating_add(span_cells);
        if added > MAX_IMPORT_CELLS {
            return Err(FormatError::Doc(DocError::TooManyCells { count: added, max: MAX_IMPORT_CELLS }));
        }
        let text_len = match &anchor.value {
            CellValue::Text(s) => s.len(),
            CellValue::Empty | CellValue::Number(_) => 0,
        };
        let anchor_date_kind = anchor_date_kinds.get(&(m.r1, m.c1)).copied();
        let anchor_leading_zero = ws.leading_zero_raw.get(&(m.r1, m.c1)).cloned();
        for r in r_start..=r_end {
            for c in c_start..=c_end {
                if (r, c) == (m.r1, m.c1) || ws.cells.contains_key(&(r, c)) {
                    continue;
                }
                if text_len > 0 {
                    reserve_text_bytes(cumulative_text_bytes, text_len, "expanded merged cells")?;
                }
                let is_new = ws.insert_sparse_cell((r, c), anchor.clone(), max_sparse_bytes)?;
                if is_new && let Some(dk) = anchor_date_kind {
                    ws.date_time_cells.push((r, c, dk));
                }
                if is_new && let Some(ref lz) = anchor_leading_zero {
                    reserve_text_bytes(cumulative_text_bytes, lz.len(), "expanded merged cells")?;
                    ws.leading_zero_raw.insert((r, c), lz.clone());
                }
            }
        }
        ws.max_row = Some(ws.max_row.map_or(r_end, |cur| cur.max(r_end)));
        ws.max_col = Some(ws.max_col.map_or(c_end, |cur| cur.max(c_end)));
    }
    Ok(())
}
