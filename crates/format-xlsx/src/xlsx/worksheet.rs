//! Streaming OOXML worksheet XML parser, cell commit, coordinate decoding, and worksheet warnings.

use std::borrow::Cow;
use std::collections::{BTreeSet, HashSet};

use curvebook_doc::{Cell, CellValue, DocError, MAX_DATA_SETS, MAX_ROWS, MAX_SUBCOLUMNS};
use quick_xml::Reader;
use quick_xml::events::{BytesStart, Event};

use curvebook_format_core::error::{FormatError, ImportWarning, ImportWarningKind};
use curvebook_format_core::xml::{MAX_XML_DEPTH, decode_xml_entities};

use super::merge::collect_overlapping_merge_anchors;
use super::script_runs::ScriptRuns;
use super::styles::{XlsxDateFormatKind, XlsxStyles, format_zero_padded_integer};
use super::{
    EXCEL_1904_TO_1900_DAY_OFFSET, MAX_IMPORT_TEXT_BYTES, MAX_MERGED_RANGES_PER_SHEET, MAX_XLSX_SPARSE_COL, MAX_XLSX_SPARSE_ROW, MergeRange,
    ParsedWorksheet, SharedStrings, XlsxCellType, XlsxSheetInfo,
};

pub(super) struct WorksheetParseConfig<'a> {
    pub(super) sheet_name: &'a str,
    pub(super) shared_strings: &'a SharedStrings,
    pub(super) styles: &'a XlsxStyles,
    pub(super) date_1904: bool,
    pub(super) parsed_range: Option<MergeRange>,
    pub(super) anchor_range: Option<MergeRange>,
    pub(super) max_sparse_bytes: usize,
}

pub(super) struct WorksheetParser<'a> {
    cfg: &'a WorksheetParseConfig<'a>,
    merge_anchors: HashSet<(usize, usize)>,
    current_row_idx: Option<usize>,
    current_row_hidden: bool,
    next_row_guess: usize,
    next_col_in_row: usize,
    active_cell: Option<ActiveCellState>,
    capture_tag: CaptureTag,
    phonetic_depth: usize,
    ws: ParsedWorksheet,
    cumulative_text_bytes: &'a mut usize,
}

impl<'a> WorksheetParser<'a> {
    pub(super) fn parse(xml: &str, cfg: &'a WorksheetParseConfig<'a>, cumulative_text_bytes: &'a mut usize) -> Result<ParsedWorksheet, FormatError> {
        let merge_anchors = match cfg.anchor_range {
            Some(mr) => collect_overlapping_merge_anchors(xml, mr)?,
            None => HashSet::new(),
        };
        let mut parser = Self {
            cfg,
            merge_anchors,
            current_row_idx: None,
            current_row_hidden: false,
            next_row_guess: 0,
            next_col_in_row: 0,
            active_cell: None,
            capture_tag: CaptureTag::None,
            phonetic_depth: 0,
            ws: ParsedWorksheet::default(),
            cumulative_text_bytes,
        };
        let mut reader = Reader::from_str(xml);
        reader.config_mut().check_end_names = true;
        let mut depth = 0_usize;
        let mut saw_root = false;

        loop {
            let offset = reader_offset(&reader);
            let event = reader.read_event().map_err(|err| FormatError::XmlParse { offset, reason: format!("malformed worksheet XML: {err}") })?;
            match event {
                Event::Start(start) => {
                    depth = enter_depth(depth)?;
                    if depth == 1 {
                        saw_root = true;
                    }
                    parser.handle_ws_start(&start, depth, offset)?;
                }
                Event::Empty(start) => {
                    let _ = enter_depth(depth)?;
                    if depth == 0 {
                        saw_root = true;
                    }
                    parser.handle_ws_empty(&start, offset)?;
                }
                Event::End(end) => {
                    if depth == 0 {
                        return Err(FormatError::XmlParse { offset, reason: String::from("unexpected closing tag in worksheet XML") });
                    }
                    let name = end.local_name();
                    match name.as_ref() {
                        "v" | "t" => {
                            parser.capture_tag = CaptureTag::None;
                        }
                        "rPh" if parser.phonetic_depth > 0 => {
                            parser.phonetic_depth -= 1;
                        }
                        "r" => {
                            if let Some(cell) = parser.active_cell.as_mut() {
                                cell.runs.end_run();
                            }
                        }
                        "c" => {
                            parser.capture_tag = CaptureTag::None;
                            parser.phonetic_depth = 0;
                            if let Some(cell_state) = parser.active_cell.take() {
                                parser.commit_cell(cell_state, offset)?;
                            }
                        }
                        "row" => {
                            parser.current_row_idx = None;
                            parser.current_row_hidden = false;
                            parser.next_col_in_row = 0;
                        }
                        _ => {}
                    }
                    depth -= 1;
                }
                Event::Text(text) => {
                    if let Some(ref mut cell) = parser.active_cell {
                        append_captured_text(cell, parser.capture_tag, parser.phonetic_depth, text.as_ref(), *parser.cumulative_text_bytes)?;
                    }
                }
                Event::CData(cdata) => {
                    if let Some(ref mut cell) = parser.active_cell {
                        append_captured_text(cell, parser.capture_tag, parser.phonetic_depth, cdata.as_ref(), *parser.cumulative_text_bytes)?;
                    }
                }
                Event::GeneralRef(entity) => {
                    if let Some(ref mut cell) = parser.active_cell {
                        append_captured_entity(
                            cell,
                            parser.capture_tag,
                            parser.phonetic_depth,
                            entity.as_ref(),
                            offset,
                            *parser.cumulative_text_bytes,
                        )?;
                    }
                }
                Event::DocType(_) => {
                    return Err(FormatError::XmlParse { offset, reason: String::from("DOCTYPE declarations are forbidden in XLSX XML") });
                }
                Event::Eof => break,
                _ => {}
            }
        }

        if !saw_root || depth != 0 || parser.active_cell.is_some() {
            return Err(FormatError::XmlParse {
                offset: reader_offset(&reader),
                reason: if !saw_root {
                    String::from("empty worksheet XML document")
                } else {
                    String::from("unexpected EOF with unclosed XML element in worksheet")
                },
            });
        }

        Ok(parser.ws)
    }

    fn handle_ws_start(&mut self, start: &BytesStart<'_>, depth: usize, offset: usize) -> Result<(), FormatError> {
        match start.local_name().as_ref() {
            "row" => {
                let row = parse_row_attr(start, self.next_row_guess, offset)?;
                self.current_row_idx = Some(row.row_idx);
                self.current_row_hidden = row.hidden;
                self.next_row_guess = row.row_idx.saturating_add(1);
                self.next_col_in_row = 0;
            }
            "c" => {
                let row_fallback = self.current_row_idx.unwrap_or(self.next_row_guess);
                let cell = begin_cell(start, row_fallback, &mut self.next_col_in_row, self.cfg.parsed_range, &self.merge_anchors, offset)?;
                self.active_cell = Some(cell);
                self.capture_tag = CaptureTag::None;
                self.phonetic_depth = 0;
            }
            "f" if self.active_cell.is_some() => {
                if let Some(cell) = self.active_cell.as_mut() {
                    cell.has_formula = true;
                }
            }
            "v" if self.active_cell.is_some() => {
                if let Some(cell) = self.active_cell.as_mut() {
                    cell.saw_value = true;
                }
                self.capture_tag = CaptureTag::Value;
            }
            "rPh" if self.active_cell.is_some() => {
                self.phonetic_depth = self.phonetic_depth.saturating_add(1);
            }
            "t" if self.active_cell.is_some() && self.phonetic_depth == 0 => {
                if let Some(cell) = self.active_cell.as_mut() {
                    cell.saw_inline = true;
                }
                self.capture_tag = CaptureTag::InlineText;
            }
            "vertAlign" => self.read_vert_align(start, offset)?,
            "mergeCell" if depth <= MAX_XML_DEPTH => {
                record_merge_cell(start, offset, &mut self.ws)?;
            }
            _ => {}
        }
        Ok(())
    }

    fn handle_ws_empty(&mut self, start: &BytesStart<'_>, offset: usize) -> Result<(), FormatError> {
        match start.local_name().as_ref() {
            "row" => {
                let row = parse_row_attr(start, self.next_row_guess, offset)?;
                self.next_row_guess = row.row_idx.saturating_add(1);
            }
            "c" => {
                let row_fallback = self.current_row_idx.unwrap_or(self.next_row_guess);
                let _ = begin_cell(start, row_fallback, &mut self.next_col_in_row, self.cfg.parsed_range, &self.merge_anchors, offset)?;
            }
            "f" if self.active_cell.is_some() => {
                if let Some(cell) = self.active_cell.as_mut() {
                    cell.has_formula = true;
                }
            }
            "v" if self.active_cell.is_some() => {
                if let Some(cell) = self.active_cell.as_mut() {
                    cell.saw_value = true;
                }
            }
            "t" if self.active_cell.is_some() && self.phonetic_depth == 0 => {
                if let Some(cell) = self.active_cell.as_mut() {
                    cell.saw_inline = true;
                }
            }
            "vertAlign" => self.read_vert_align(start, offset)?,
            "mergeCell" => {
                record_merge_cell(start, offset, &mut self.ws)?;
            }
            _ => {}
        }
        Ok(())
    }

    fn read_vert_align(&mut self, start: &BytesStart<'_>, offset: usize) -> Result<(), FormatError> {
        match self.active_cell.as_mut() {
            Some(cell) if self.phonetic_depth == 0 => cell.runs.read_vert_align(start, offset),
            _ => Ok(()),
        }
    }

    fn commit_cell(&mut self, state: ActiveCellState, offset: usize) -> Result<(), FormatError> {
        let WorksheetParseConfig { sheet_name, shared_strings, styles, date_1904, parsed_range, max_sparse_bytes, .. } = *self.cfg;
        let ws = &mut self.ws;
        let cumulative_text_bytes = &mut *self.cumulative_text_bytes;
        let in_range = parsed_range.is_none_or(|mr| mr.contains(state.row, state.col));
        if !in_range && !self.merge_anchors.contains(&(state.row, state.col)) {
            return Ok(());
        }
        let max_cols = MAX_DATA_SETS.saturating_mul(MAX_SUBCOLUMNS).saturating_add(4);
        if !in_range && (state.row >= MAX_XLSX_SPARSE_ROW || state.col >= MAX_XLSX_SPARSE_COL) {
            return Ok(());
        }
        let mut precharged_text_bytes = false;
        let mut scripted_number = false;
        let mut date_time_kind: Option<XlsxDateFormatKind> = None;
        let mut leading_zero_text: Option<String> = None;
        let (cell, has_stored_cache) = match state.cell_type {
            XlsxCellType::SharedString => {
                if !state.saw_value {
                    (Cell::empty(), false)
                } else {
                    let idx_raw = state.value_buf.trim();
                    if idx_raw.is_empty() {
                        (Cell::empty(), false)
                    } else {
                        let idx: usize = idx_raw.parse().map_err(|_| FormatError::XmlParse {
                            offset,
                            reason: format!("invalid shared string index `{idx_raw}` in cell {}", state.coord_label()),
                        })?;
                        let text = shared_strings.strings.get(idx).ok_or_else(|| FormatError::XmlParse {
                            offset,
                            reason: format!(
                                "shared string index {idx} out of bounds (table len {}) in cell {}",
                                shared_strings.strings.len(),
                                state.coord_label()
                            ),
                        })?;
                        // Charge cumulative workbook text bytes BEFORE cloning to prevent shared-string OOM amplification.
                        reserve_text_bytes(cumulative_text_bytes, text.len(), "workbook")?;
                        precharged_text_bytes = true;
                        scripted_number = shared_strings.scripted_numbers.contains(&idx);
                        (Cell::text(text.clone()), true)
                    }
                }
            }
            XlsxCellType::InlineString => {
                if !state.saw_inline {
                    (Cell::empty(), false)
                } else {
                    let (text, is_scripted_number) = state.inline_text();
                    scripted_number = is_scripted_number;
                    (Cell::text(text), true)
                }
            }
            XlsxCellType::FormulaString => {
                if !state.saw_value {
                    (Cell::empty(), false)
                } else {
                    (Cell::text(decode_ooxml_escapes(&state.value_buf)), true)
                }
            }
            XlsxCellType::Boolean => {
                if !state.saw_value {
                    (Cell::empty(), false)
                } else {
                    let trimmed = state.value_buf.trim();
                    if trimmed.is_empty() {
                        (Cell::empty(), false)
                    } else if trimmed == "1" || trimmed.eq_ignore_ascii_case("true") {
                        (Cell::text("TRUE"), true)
                    } else if trimmed == "0" || trimmed.eq_ignore_ascii_case("false") {
                        (Cell::text("FALSE"), true)
                    } else {
                        if in_range {
                            ws.coerced_numeric_cells.record(cumulative_text_bytes, || state.coord_label())?;
                        }
                        (Cell::text(trimmed.to_owned()), true)
                    }
                }
            }
            XlsxCellType::Error => {
                if !state.saw_value {
                    (Cell::empty(), false)
                } else {
                    let err_txt = state.value_buf.trim();
                    if err_txt.is_empty() {
                        (Cell::empty(), false)
                    } else {
                        if in_range {
                            ws.error_cells.record(cumulative_text_bytes, || format!("{}={err_txt}", state.coord_label()))?;
                            ws.error_cell_coords.insert((state.row, state.col));
                        }
                        (Cell::text(err_txt.to_owned()), true)
                    }
                }
            }
            XlsxCellType::IsoDate => {
                if !state.saw_value {
                    (Cell::empty(), false)
                } else {
                    let txt = state.value_buf.trim();
                    if txt.is_empty() {
                        (Cell::empty(), false)
                    } else {
                        date_time_kind = Some(XlsxDateFormatKind::IsoText);
                        (Cell::text(txt.to_owned()), true)
                    }
                }
            }
            XlsxCellType::Numeric => {
                if !state.saw_value {
                    (Cell::empty(), false)
                } else {
                    let raw = state.value_buf.trim();
                    if raw.is_empty() {
                        (Cell::empty(), false)
                    } else if let Some((cell, dk, lz)) = decode_xlsx_numeric_cell(raw, state.style_idx, styles, date_1904) {
                        date_time_kind = dk;
                        leading_zero_text = lz;
                        (cell, true)
                    } else {
                        if in_range {
                            ws.coerced_numeric_cells.record(cumulative_text_bytes, || state.coord_label())?;
                        }
                        (Cell::text(raw.to_owned()), true)
                    }
                }
            }
        };

        if in_range && scripted_number {
            ws.scripted_number_cells.record(cumulative_text_bytes, || state.coord_label())?;
        }
        if in_range && state.has_formula {
            if has_stored_cache {
                ws.cached_formula_cells = ws.cached_formula_cells.saturating_add(1);
            } else {
                // A formula without a usable stored result is not a blank cell: the workbook was saved
                // without calculating it (common for files written by scripts). Record it so the import can say so.
                ws.uncached_formula_cells.record(cumulative_text_bytes, || state.coord_label())?;
            }
        }

        if cell.is_empty() {
            return Ok(());
        }

        if !precharged_text_bytes && let CellValue::Text(ref s) = cell.value {
            reserve_text_bytes(cumulative_text_bytes, s.len(), "workbook")?;
        }

        if parsed_range.is_none() {
            if state.row >= MAX_ROWS {
                return Err(FormatError::WorksheetRangeExceeded {
                    sheet_name: sheet_name.to_owned(),
                    cell: state.into_coord_label(),
                    detail: format!("exceeds maximum row count ({MAX_ROWS})"),
                });
            }
            if state.col >= max_cols {
                return Err(FormatError::WorksheetRangeExceeded {
                    sheet_name: sheet_name.to_owned(),
                    cell: state.into_coord_label(),
                    detail: format!("exceeds maximum column count ({max_cols})"),
                });
            }
        }

        let coord = (state.row, state.col);
        let is_new_coord = ws.insert_sparse_cell(coord, cell, max_sparse_bytes)?;
        if let Some(lz) = leading_zero_text {
            reserve_text_bytes(cumulative_text_bytes, lz.len(), "workbook")?;
            ws.leading_zero_raw.insert(coord, lz);
        } else if !is_new_coord {
            ws.leading_zero_raw.remove(&coord);
        }
        if is_new_coord && let Some(dk) = date_time_kind {
            ws.date_time_cells.push((state.row, state.col, dk));
        }
        if in_range {
            ws.max_row = Some(ws.max_row.map_or(state.row, |cur| cur.max(state.row)));
            ws.max_col = Some(ws.max_col.map_or(state.col, |cur| cur.max(state.col)));
            if self.current_row_hidden {
                ws.hidden_data_rows.insert(state.row);
            }
        }
        Ok(())
    }
}

pub(super) fn parse_worksheet_xml(
    xml: &str,
    cfg: &WorksheetParseConfig<'_>,
    cumulative_text_bytes: &mut usize,
) -> Result<ParsedWorksheet, FormatError> {
    WorksheetParser::parse(xml, cfg, cumulative_text_bytes)
}

/// Decode a non-empty trimmed `<v>` numeric payload into `(cell, optional_date_kind, optional_leading_zero_text)`.
fn decode_xlsx_numeric_cell(
    raw: &str,
    style_idx: Option<usize>,
    styles: &XlsxStyles,
    date_1904: bool,
) -> Option<(Cell, Option<XlsxDateFormatKind>, Option<String>)> {
    let v = parse_finite_no_underflow(raw)?;
    let date_kind = style_idx.and_then(|s| styles.xf_date_kinds.get(s).copied().flatten()).map(|dk| match dk {
        XlsxDateFormatKind::LocaleDateOrTime => {
            if v.abs() >= 1.0 {
                XlsxDateFormatKind::DateOrDateTime
            } else {
                XlsxDateFormatKind::TimeOnly
            }
        }
        other => other,
    });
    if let Some(dk) = date_kind {
        let normalized = if date_1904 && dk == XlsxDateFormatKind::DateOrDateTime { v + EXCEL_1904_TO_1900_DAY_OFFSET } else { v };
        return Some((Cell::number(normalized), Some(dk), None));
    }
    let leading_zero = if curvebook_doc::is_leading_zero_integer_token(raw, false) {
        Some(raw.to_owned())
    } else {
        style_idx.and_then(|s| styles.xf_zero_pad_specs.get(s).copied().flatten()).and_then(|spec| format_zero_padded_integer(v, spec))
    };
    Some((Cell::number(v), None, leading_zero))
}

/// Parse a finite `f64`, rejecting nonzero tokens that silently underflow to `0.0` (e.g. `1e-999`).
fn parse_finite_no_underflow(raw: &str) -> Option<f64> {
    let v = raw.parse::<f64>().ok()?;
    if !v.is_finite() {
        return None;
    }
    if v == 0.0 {
        let mantissa = match raw.find(['e', 'E']) {
            Some(idx) => raw.get(..idx).unwrap_or(""),
            None => raw,
        };
        if mantissa.bytes().any(|b| matches!(b, b'1'..=b'9')) {
            return None;
        }
    }
    Some(v)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CaptureTag {
    None,
    Value,
    InlineText,
}

#[derive(Debug)]
struct ActiveCellState {
    row: usize,
    col: usize,
    has_explicit_ref: bool,
    cell_type: XlsxCellType,
    style_idx: Option<usize>,
    has_formula: bool,
    ignore_payload: bool,
    value_buf: String,
    inline_buf: String,
    /// Superscript and subscript runs of `inline_buf`.
    runs: ScriptRuns,
    saw_value: bool,
    saw_inline: bool,
}

fn decode_attr_cow<'a>(raw: &'a str, offset: usize) -> Result<Cow<'a, str>, FormatError> {
    if !raw.contains('&') {
        return Ok(Cow::Borrowed(raw));
    }
    decode_xml_entities(raw, offset).map(Cow::Owned)
}

struct ParsedRowAttr {
    row_idx: usize,
    hidden: bool,
}

fn parse_row_attr(start: &BytesStart<'_>, guess: usize, offset: usize) -> Result<ParsedRowAttr, FormatError> {
    let mut explicit_row: Option<usize> = None;
    let mut hidden = false;
    for attr_res in start.attributes().with_checks(false) {
        let attr = attr_res.map_err(|err| FormatError::XmlParse { offset, reason: format!("malformed XML attribute: {err}") })?;
        match attr.key.local_name().as_ref() {
            "r" if explicit_row.is_none() => {
                let raw_r = decode_attr_cow(attr.value.as_ref(), offset)?;
                let r_one_based: usize =
                    raw_r.trim().parse().map_err(|_| FormatError::XmlParse { offset, reason: format!("invalid worksheet `<row r=\"{raw_r}\">`") })?;
                if r_one_based == 0 {
                    return Err(FormatError::XmlParse { offset, reason: String::from("worksheet `<row r=\"0\">` must be >= 1") });
                }
                if r_one_based > MAX_XLSX_SPARSE_ROW {
                    return Err(FormatError::Doc(DocError::TooManyRows { count: r_one_based, max: MAX_ROWS }));
                }
                explicit_row = Some(r_one_based - 1);
            }
            "hidden" => {
                let raw_h = decode_attr_cow(attr.value.as_ref(), offset)?;
                hidden = matches!(raw_h.trim(), "1" | "true" | "TRUE");
            }
            _ => {}
        }
    }
    let row_idx = match explicit_row {
        Some(r) => r,
        None => {
            if guess >= MAX_XLSX_SPARSE_ROW {
                return Err(FormatError::Doc(DocError::TooManyRows { count: guess.saturating_add(1), max: MAX_ROWS }));
            }
            guess
        }
    };
    Ok(ParsedRowAttr { row_idx, hidden })
}

impl ActiveCellState {
    /// Decoded inline-string text, and whether it is a number kept as superscript or subscript markup.
    fn inline_text(&self) -> (String, bool) {
        match self.runs.scripted_number_markup(&self.inline_buf) {
            Some(markup) => (markup, true),
            None => (decode_ooxml_escapes(&self.inline_buf), false),
        }
    }

    fn coord_label(&self) -> String {
        if self.has_explicit_ref {
            format_a1_coord(self.row, self.col)
        } else {
            format!("R{}C{}", self.row.saturating_add(1), self.col.saturating_add(1))
        }
    }

    fn into_coord_label(self) -> String {
        self.coord_label()
    }
}

fn begin_cell(
    start: &BytesStart<'_>,
    row_fallback: usize,
    next_col_in_row: &mut usize,
    parsed_range: Option<MergeRange>,
    merge_anchors: &HashSet<(usize, usize)>,
    offset: usize,
) -> Result<ActiveCellState, FormatError> {
    // Single-pass borrowed scan over `r`/`t`/`s` attributes with zero heap allocations on the
    // common non-entity path (`CB-1200`).
    let mut raw_ref: Option<Cow<'_, str>> = None;
    let mut raw_type: Option<Cow<'_, str>> = None;
    let mut raw_style: Option<Cow<'_, str>> = None;
    for attr_res in start.attributes().with_checks(false) {
        let attr = attr_res.map_err(|err| FormatError::XmlParse { offset, reason: format!("malformed XML attribute: {err}") })?;
        match attr.key.local_name().as_ref() {
            "r" if raw_ref.is_none() => raw_ref = Some(attr.value),
            "t" if raw_type.is_none() => raw_type = Some(attr.value),
            "s" if raw_style.is_none() => raw_style = Some(attr.value),
            _ => {}
        }
    }
    let style_idx = match raw_style.as_deref() {
        Some(raw) => decode_attr_cow(raw, offset)?.trim().parse::<usize>().ok(),
        None => None,
    };
    let cell_type = match raw_type.as_deref() {
        Some(raw) => {
            let decoded = decode_attr_cow(raw, offset)?;
            XlsxCellType::from_attr(Some(decoded.as_ref()))
        }
        None => XlsxCellType::Numeric,
    };
    let (row, col, has_explicit_ref) = match raw_ref.as_deref() {
        Some(raw) => {
            let r_str = decode_attr_cow(raw, offset)?;
            let (col_idx, opt_row) = parse_cell_ref(&r_str, offset)?;
            let row_idx = opt_row.unwrap_or(row_fallback);
            if row_idx >= MAX_XLSX_SPARSE_ROW {
                return Err(FormatError::Doc(DocError::TooManyRows { count: row_idx.saturating_add(1), max: MAX_ROWS }));
            }
            *next_col_in_row = col_idx.saturating_add(1);
            (row_idx, col_idx, true)
        }
        None => {
            let col_idx = *next_col_in_row;
            if row_fallback >= MAX_XLSX_SPARSE_ROW {
                return Err(FormatError::Doc(DocError::TooManyRows { count: row_fallback.saturating_add(1), max: MAX_ROWS }));
            }
            if col_idx >= MAX_XLSX_SPARSE_COL {
                return Err(FormatError::Doc(DocError::TooManyDataSets { count: col_idx.saturating_add(1), max: MAX_DATA_SETS }));
            }
            *next_col_in_row = col_idx.saturating_add(1);
            (row_fallback, col_idx, false)
        }
    };

    let in_range = parsed_range.is_none_or(|mr| mr.contains(row, col));
    let ignore_payload = !in_range && !merge_anchors.contains(&(row, col));

    Ok(ActiveCellState {
        row,
        col,
        has_explicit_ref,
        cell_type,
        style_idx,
        has_formula: false,
        ignore_payload,
        value_buf: String::new(),
        inline_buf: String::new(),
        runs: ScriptRuns::default(),
        saw_value: false,
        saw_inline: false,
    })
}

pub(super) fn reserve_text_bytes(total: &mut usize, added: usize, ctx: &str) -> Result<(), FormatError> {
    let next = total.checked_add(added).ok_or_else(|| FormatError::ZipBomb { reason: format!("{ctx} decoded text size overflow") })?;
    if next > MAX_IMPORT_TEXT_BYTES {
        return Err(FormatError::ZipBomb { reason: format!("{ctx} decoded text exceeds {MAX_IMPORT_TEXT_BYTES} byte limit") });
    }
    *total = next;
    Ok(())
}

pub(super) fn parse_merge_cell_element(start: &BytesStart<'_>, offset: usize) -> Result<Option<MergeRange>, FormatError> {
    let Some(ref_attr) = find_attr(start, "ref", offset)? else {
        return Ok(None);
    };
    let (start_ref, end_ref) = ref_attr.split_once(':').unwrap_or((&ref_attr, &ref_attr));
    let (c1, Some(r1)) = parse_cell_ref(start_ref.trim(), offset)? else {
        return Err(FormatError::XmlParse { offset, reason: format!("invalid mergeCell ref `{ref_attr}`") });
    };
    let (c2, Some(r2)) = parse_cell_ref(end_ref.trim(), offset)? else {
        return Err(FormatError::XmlParse { offset, reason: format!("invalid mergeCell ref `{ref_attr}`") });
    };
    Ok(Some(MergeRange { r1: r1.min(r2), c1: c1.min(c2), r2: r1.max(r2), c2: c1.max(c2) }))
}

fn record_merge_cell(start: &BytesStart<'_>, offset: usize, ws: &mut ParsedWorksheet) -> Result<(), FormatError> {
    if ws.merge_tag_count >= MAX_MERGED_RANGES_PER_SHEET {
        return Err(FormatError::ZipBomb { reason: format!("worksheet mergedCells count exceeds {MAX_MERGED_RANGES_PER_SHEET}") });
    }
    ws.merge_tag_count = ws.merge_tag_count.saturating_add(1);
    if let Some(range) = parse_merge_cell_element(start, offset)?
        && ws.seen_merges.insert(range)
    {
        ws.merges.push(range);
    }
    Ok(())
}

/// Parse an Excel A1-style reference like `"C5"` or `"$C$5"` into `(0-based col, Some(0-based row))`.
pub(super) fn parse_cell_ref(raw: &str, offset: usize) -> Result<(usize, Option<usize>), FormatError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(FormatError::XmlParse { offset, reason: String::from("empty cell reference") });
    }
    let col_part = trimmed.strip_prefix('$').unwrap_or(trimmed);
    let mut col = 0_usize;
    let mut saw_col = false;
    let mut split_idx = col_part.len();
    for (idx, b) in col_part.bytes().enumerate() {
        if b.is_ascii_alphabetic() {
            saw_col = true;
            let val = usize::from(b.to_ascii_uppercase() - b'A') + 1;
            col = col
                .checked_mul(26)
                .and_then(|c| c.checked_add(val))
                .ok_or_else(|| FormatError::XmlParse { offset, reason: format!("column overflow in `{raw}`") })?;
        } else {
            split_idx = idx;
            break;
        }
    }
    if !saw_col || col == 0 {
        return Err(FormatError::XmlParse { offset, reason: format!("missing column letters in cell reference `{raw}`") });
    }
    if col > MAX_XLSX_SPARSE_COL {
        return Err(FormatError::Doc(DocError::TooManyDataSets { count: col, max: MAX_DATA_SETS }));
    }
    let row_part = col_part.get(split_idx..).unwrap_or("");
    let row = if row_part.is_empty() {
        None
    } else {
        let row_digits = row_part.strip_prefix('$').unwrap_or(row_part);
        let r_one_based: usize =
            row_digits.parse().map_err(|_| FormatError::XmlParse { offset, reason: format!("invalid row index in cell reference `{raw}`") })?;
        if r_one_based == 0 {
            return Err(FormatError::XmlParse { offset, reason: format!("row index 0 in cell reference `{raw}` must be >= 1") });
        }
        if r_one_based > MAX_XLSX_SPARSE_ROW {
            return Err(FormatError::Doc(DocError::TooManyRows { count: r_one_based, max: MAX_ROWS }));
        }
        Some(r_one_based - 1)
    };
    Ok((col - 1, row))
}

fn check_cell_capture_budget(
    cell: &ActiveCellState,
    capture_tag: CaptureTag,
    current_buf_len: usize,
    added: usize,
    cumulative_text_bytes: usize,
) -> Result<(), FormatError> {
    let next_buf_len =
        current_buf_len.checked_add(added).ok_or_else(|| FormatError::ZipBomb { reason: String::from("workbook decoded text size overflow") })?;
    // Allow short scalar `<v>` payloads (numbers, shared-string indices, booleans) even when
    // `cumulative_text_bytes` is already at `MAX_IMPORT_TEXT_BYTES`, while enforcing the full
    // remaining workbook text budget incrementally on all inline strings and larger payloads.
    let allow_scalar_headroom = matches!(capture_tag, CaptureTag::Value)
        && matches!(cell.cell_type, XlsxCellType::Numeric | XlsxCellType::SharedString | XlsxCellType::Boolean)
        && next_buf_len <= 64;
    if allow_scalar_headroom {
        return Ok(());
    }
    let mut projected = cumulative_text_bytes;
    reserve_text_bytes(&mut projected, next_buf_len, "workbook")
}

fn append_captured_text(
    cell: &mut ActiveCellState,
    capture_tag: CaptureTag,
    phonetic_depth: usize,
    text: &str,
    cumulative_text_bytes: usize,
) -> Result<(), FormatError> {
    if cell.ignore_payload {
        return Ok(());
    }
    match capture_tag {
        CaptureTag::None => Ok(()),
        CaptureTag::Value => {
            check_cell_capture_budget(cell, capture_tag, cell.value_buf.len(), text.len(), cumulative_text_bytes)?;
            cell.value_buf.push_str(text);
            Ok(())
        }
        CaptureTag::InlineText if phonetic_depth == 0 => {
            check_cell_capture_budget(cell, capture_tag, cell.inline_buf.len(), text.len(), cumulative_text_bytes)?;
            let start = cell.inline_buf.len();
            cell.inline_buf.push_str(text);
            cell.runs.note_text(start, cell.inline_buf.len());
            Ok(())
        }
        CaptureTag::InlineText => Ok(()),
    }
}

fn append_captured_entity(
    cell: &mut ActiveCellState,
    capture_tag: CaptureTag,
    phonetic_depth: usize,
    entity_name: &str,
    offset: usize,
    cumulative_text_bytes: usize,
) -> Result<(), FormatError> {
    if cell.ignore_payload {
        return Ok(());
    }
    match capture_tag {
        CaptureTag::None => Ok(()),
        CaptureTag::Value => {
            let wrapped = format!("&{entity_name};");
            let decoded = decode_xml_entities(&wrapped, offset)?;
            check_cell_capture_budget(cell, capture_tag, cell.value_buf.len(), decoded.len(), cumulative_text_bytes)?;
            cell.value_buf.push_str(&decoded);
            Ok(())
        }
        CaptureTag::InlineText if phonetic_depth == 0 => {
            let wrapped = format!("&{entity_name};");
            let decoded = decode_xml_entities(&wrapped, offset)?;
            check_cell_capture_budget(cell, capture_tag, cell.inline_buf.len(), decoded.len(), cumulative_text_bytes)?;
            let start = cell.inline_buf.len();
            cell.inline_buf.push_str(&decoded);
            cell.runs.note_text(start, cell.inline_buf.len());
            Ok(())
        }
        CaptureTag::InlineText => Ok(()),
    }
}

pub(super) fn find_attr(start: &BytesStart<'_>, target_local: &str, offset: usize) -> Result<Option<String>, FormatError> {
    for attr_res in start.attributes().with_checks(false) {
        let attr = attr_res.map_err(|err| FormatError::XmlParse { offset, reason: format!("malformed XML attribute: {err}") })?;
        if attr.key.local_name().as_ref() == target_local {
            return decode_xml_entities(attr.value.as_ref(), offset).map(Some);
        }
    }
    Ok(None)
}

pub(super) fn append_entity(dst: &mut String, entity_name: &str, offset: usize) -> Result<(), FormatError> {
    let wrapped = format!("&{entity_name};");
    let decoded = decode_xml_entities(&wrapped, offset)?;
    dst.push_str(&decoded);
    Ok(())
}

pub(super) fn enter_depth(current: usize) -> Result<usize, FormatError> {
    let next = current.saturating_add(1);
    if next > MAX_XML_DEPTH {
        return Err(FormatError::XmlDepthExceeded { depth: next, max: MAX_XML_DEPTH });
    }
    Ok(next)
}

pub(super) fn reader_offset(reader: &Reader<&[u8]>) -> usize {
    usize::try_from(reader.buffer_position()).unwrap_or(usize::MAX)
}

pub(super) fn decode_ooxml_escapes(raw: &str) -> String {
    if !raw.contains("_x") {
        return raw.to_owned();
    }
    let bytes = raw.as_bytes();
    let mut out = String::with_capacity(raw.len());
    let mut idx = 0_usize;
    while idx < bytes.len() {
        if bytes.get(idx..idx + 7).is_some_and(|win| {
            win.first() == Some(&b'_')
                && win.get(1) == Some(&b'x')
                && win.get(6) == Some(&b'_')
                && win.get(2..6).is_some_and(|hex| hex.iter().all(u8::is_ascii_hexdigit))
        }) && let Some(hex_str) = raw.get(idx + 2..idx + 6)
            && let Ok(code) = u32::from_str_radix(hex_str, 16)
            && let Some(ch) = char::from_u32(code)
            && (ch == '\r' || ch == '\n' || ch == '\t' || ch == '_' || !ch.is_control())
        {
            out.push(ch);
            idx += 7;
            continue;
        }
        if let Some(rest) = raw.get(idx..)
            && let Some(ch) = rest.chars().next()
        {
            out.push(ch);
            idx += ch.len_utf8();
        } else {
            break;
        }
    }
    out
}

pub(super) fn emit_worksheet_warnings(
    sheet_name: &str,
    ws: &ParsedWorksheet,
    skip_rows: usize,
    header_rows: usize,
    fill_merged_cells: bool,
    parsed_range: Option<MergeRange>,
    warnings: &mut Vec<ImportWarning>,
) {
    if ws.cached_formula_cells > 0 {
        warnings.push(ImportWarning::new(
            ImportWarningKind::CoercedValue,
            sheet_name,
            format!("worksheet `{sheet_name}` contained {} formula cell(s); imported their stored results", ws.cached_formula_cells),
        ));
    }
    if !ws.uncached_formula_cells.is_empty() {
        let more = if ws.uncached_formula_cells.count() > ws.uncached_formula_cells.samples().len() { ", ..." } else { "" };
        warnings.push(ImportWarning::new(
            ImportWarningKind::MissingCachedValue,
            sheet_name,
            format!(
                "worksheet `{sheet_name}` contained {} formula cell(s) without a stored result (first: {}{more}); \
                 they were imported as empty cells. Open the workbook in a spreadsheet application, recalculate, \
                 save it, and import again.",
                ws.uncached_formula_cells.count(),
                ws.uncached_formula_cells.samples().join(", ")
            ),
        ));
    }
    if !ws.error_cells.is_empty() {
        let sample = ws.error_cells.first().unwrap_or_default();
        warnings.push(ImportWarning::new(
            ImportWarningKind::CoercedValue,
            sheet_name,
            format!("worksheet `{sheet_name}` contained {} error cell(s) (first: {sample})", ws.error_cells.count()),
        ));
    }
    if !ws.coerced_numeric_cells.is_empty() {
        let sample = ws.coerced_numeric_cells.first().unwrap_or_default();
        warnings.push(ImportWarning::new(
            ImportWarningKind::CoercedValue,
            sheet_name,
            format!(
                "worksheet `{sheet_name}` had {} non-finite/non-numeric value(s) kept as text (first: {sample})",
                ws.coerced_numeric_cells.count()
            ),
        ));
    }
    if !ws.scripted_number_cells.is_empty() {
        let sample = ws.scripted_number_cells.first().unwrap_or_default();
        warnings.push(ImportWarning::new(
            ImportWarningKind::CoercedValue,
            sheet_name,
            format!(
                "worksheet `{sheet_name}` kept {} cell(s) with superscript/subscript formatting as text instead of parsing concatenated digits as a number (first: {sample})",
                ws.scripted_number_cells.count()
            ),
        ));
    }
    let offset_rows = skip_rows.saturating_add(header_rows);
    let body_merges = ws
        .merges
        .iter()
        .filter(|m| {
            let in_range = parsed_range.is_none_or(|mr| m.intersects(mr));
            let body_lo = parsed_range.map_or(offset_rows, |mr| mr.r1.saturating_add(offset_rows));
            in_range && m.r2 >= body_lo
        })
        .count();
    let hidden_lo = parsed_range.map_or(skip_rows, |mr| mr.r1.saturating_add(skip_rows));
    let hidden_count = ws.hidden_data_rows.iter().filter(|&&r| r >= hidden_lo && parsed_range.is_none_or(|mr| r <= mr.r2)).count();
    if hidden_count > 0 {
        warnings.push(ImportWarning::new(
            ImportWarningKind::CoercedValue,
            sheet_name,
            format!(
                "worksheet `{sheet_name}` contained {hidden_count} hidden row(s) that were imported as active rows (hidden Excel/AutoFilter rows are not skipped)"
            ),
        ));
    }
    if body_merges > 0 {
        if fill_merged_cells {
            warnings.push(ImportWarning::new(
                ImportWarningKind::CoercedValue,
                sheet_name,
                format!("worksheet `{sheet_name}` expanded {body_merges} merged range(s) in data rows from their top-left cell values"),
            ));
        } else {
            warnings.push(ImportWarning::new(
                ImportWarningKind::IgnoredSection,
                sheet_name,
                format!("worksheet `{sheet_name}` had {body_merges} merged range(s) in data rows; kept top-left cell values"),
            ));
        }
    }
}

pub(super) fn excel_col_label(col: usize) -> String {
    let mut n = col + 1;
    let mut letters = Vec::new();
    while n > 0 {
        let rem = (n - 1) % 26;
        letters.push((b'A' + rem as u8) as char);
        n = (n - 1) / 26;
    }
    letters.iter().rev().collect()
}

pub(super) fn format_a1_coord(row: usize, col: usize) -> String {
    format!("{}{}", excel_col_label(col), row + 1)
}

#[derive(Clone, Copy)]
pub(super) struct DateTimeWarningWindow {
    pub(super) date_1904: bool,
    pub(super) header_row_lo: usize,
    pub(super) data_row_lo: usize,
    pub(super) data_row_hi: usize,
    pub(super) col_lo: usize,
    pub(super) total_cols: usize,
}

pub(super) fn emit_date_time_column_warning(
    sheet_info: &XlsxSheetInfo,
    ws: &ParsedWorksheet,
    window: DateTimeWarningWindow,
    headers: &[String],
    warnings: &mut Vec<ImportWarning>,
) {
    let DateTimeWarningWindow { date_1904, header_row_lo, data_row_lo, data_row_hi, col_lo, total_cols } = window;
    if ws.date_time_cells.is_empty() {
        return;
    }
    let mut header_serial_cols: BTreeSet<usize> = BTreeSet::new();
    let mut header_time_cols: BTreeSet<usize> = BTreeSet::new();
    let mut serial_cols: BTreeSet<usize> = BTreeSet::new();
    let mut iso_cols: BTreeSet<usize> = BTreeSet::new();
    for &(r, c, kind) in &ws.date_time_cells {
        if c < col_lo || c >= col_lo.saturating_add(total_cols) {
            continue;
        }
        if r >= header_row_lo && r < data_row_lo {
            match kind {
                XlsxDateFormatKind::DateOrDateTime | XlsxDateFormatKind::LocaleDateOrTime => {
                    header_serial_cols.insert(c - col_lo);
                }
                XlsxDateFormatKind::TimeOnly => {
                    header_time_cols.insert(c - col_lo);
                }
                XlsxDateFormatKind::IsoText => {}
            }
        } else if r >= data_row_lo && r < data_row_hi {
            match kind {
                XlsxDateFormatKind::IsoText => {
                    iso_cols.insert(c - col_lo);
                }
                XlsxDateFormatKind::DateOrDateTime | XlsxDateFormatKind::TimeOnly | XlsxDateFormatKind::LocaleDateOrTime => {
                    serial_cols.insert(c - col_lo);
                }
            }
        }
    }
    let format_cols = |cols: BTreeSet<usize>| -> String {
        cols.into_iter()
            .map(|c_rel| {
                headers
                    .get(c_rel)
                    .map(|s| s.trim())
                    .filter(|s| !s.is_empty())
                    .map_or_else(|| format!("Column {}", excel_col_label(col_lo + c_rel)), str::to_owned)
            })
            .collect::<Vec<_>>()
            .join(", ")
    };
    let epoch_note = if date_1904 {
        "1904 date system (date serials normalized by +1462 days to the 1900 serial epoch)"
    } else {
        "1900 date system (numeric day/fraction serials)"
    };
    if !header_serial_cols.is_empty() {
        warnings.push(ImportWarning::new(
            ImportWarningKind::CoercedValue,
            &sheet_info.name,
            format!(
                "worksheet `{}` has Excel date-formatted header cell(s) ({}) imported as numeric date serials using the {epoch_note}",
                sheet_info.name,
                format_cols(header_serial_cols)
            ),
        ));
    }
    if !header_time_cols.is_empty() {
        warnings.push(ImportWarning::new(
            ImportWarningKind::CoercedValue,
            &sheet_info.name,
            format!(
                "worksheet `{}` formatted Excel time header cell(s) ({}) as HH:MM[:SS] clock text",
                sheet_info.name,
                format_cols(header_time_cols)
            ),
        ));
    }
    if !serial_cols.is_empty() {
        warnings.push(ImportWarning::new(
            ImportWarningKind::CoercedValue,
            &sheet_info.name,
            format!("worksheet `{}` imported Excel date/time column(s) ({}) using the {epoch_note}", sheet_info.name, format_cols(serial_cols)),
        ));
    }
    if !iso_cols.is_empty() {
        warnings.push(ImportWarning::new(
            ImportWarningKind::CoercedValue,
            &sheet_info.name,
            format!("worksheet `{}` imported ISO-8601 date/time column(s) ({}) as text", sheet_info.name, format_cols(iso_cols)),
        ));
    }
}

fn find_gap_cutoff(sorted_indices: &[usize], min_gap: usize) -> Option<usize> {
    sorted_indices.windows(2).rev().find_map(|w| match w {
        [prev, next] if next.saturating_sub(*prev) >= min_gap => Some(*next),
        _ => None,
    })
}

pub(super) fn emit_stray_far_cell_warning(
    sheet_name: &str,
    ws: &ParsedWorksheet,
    total_rows: usize,
    total_cols: usize,
    warnings: &mut Vec<ImportWarning>,
) {
    if ws.cells.len() < 2 {
        return;
    }
    let total_grid = total_rows.saturating_mul(total_cols);
    if total_grid < 500 || ws.cells.len().saturating_mul(10) > total_grid {
        return;
    }
    let occ_rows: Vec<usize> = ws.cells.row_indices().collect();
    let occ_cols: Vec<usize> = ws.cells.keys().map(|(_, c)| c).collect::<BTreeSet<_>>().into_iter().collect();

    let stray_row_start = find_gap_cutoff(&occ_rows, 50);
    let stray_col_start = find_gap_cutoff(&occ_cols, 10);

    let mut stray_pairs: Vec<(usize, usize)> = Vec::new();
    for (r, c) in ws.cells.keys() {
        let in_stray_row = stray_row_start.is_some_and(|r_cut| r >= r_cut);
        let in_stray_col = stray_col_start.is_some_and(|c_cut| c >= c_cut);
        if in_stray_row || in_stray_col {
            stray_pairs.push((r, c));
            if stray_pairs.len() > 5 {
                return;
            }
        }
    }
    if stray_pairs.is_empty() || stray_pairs.len().saturating_mul(2) >= ws.cells.len() {
        return;
    }
    stray_pairs.sort_unstable();
    let stray_coords: Vec<String> = stray_pairs.into_iter().map(|(r, c)| format_a1_coord(r, c)).collect();
    warnings.push(ImportWarning::new(
        ImportWarningKind::IgnoredSection,
        sheet_name,
        format!(
            "worksheet `{sheet_name}` imported a mostly empty {total_rows}x{total_cols} area due to isolated distant cell(s): {} (specify `cell_range` to import only the dense table)",
            stray_coords.join(", "),
        ),
    ));
}
