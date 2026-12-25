//! Encoding of [`TableFormatMetadata`] into `.prism` replicate `commonAttributes`,
//! merged `cellAttributes`, and `cellAlignments` JSON structures.
//!
//! Mirrors [`crate::import::format_meta`] and keeps memory and time bounded to the number of
//! interval spans (`O(K log K)`) via sweep-line interval merging rather than per-row expansion.

use std::collections::BTreeMap;

use curvebook_doc::{CellHorizontalAlignment, CellRowRange, TableColumnTarget, TableFormatMetadata};
use serde_json::{Value, json};

/// Resolved per-replicate formatting attributes ready for `.prism` dataset JSON emission.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct ReplicateFormatAttrs {
    pub(super) common_sci_notation: bool,
    pub(super) sci_notation_spans: Vec<(usize, usize)>,
    pub(super) section_title_spans: Vec<(usize, usize)>,
    pub(super) cell_alignments: Vec<(usize, usize, &'static str)>,
}

impl ReplicateFormatAttrs {
    /// Return `true` when no replicate-level formatting attributes are present.
    #[must_use]
    pub(super) fn is_empty(&self) -> bool {
        !self.common_sci_notation && self.sci_notation_spans.is_empty() && self.section_title_spans.is_empty() && self.cell_alignments.is_empty()
    }
}

/// Resolve row-title (`DS_ATTR_RT`) formatting attributes from `fm`.
#[must_use]
pub(super) fn resolve_row_title_format_attrs(fm: Option<&TableFormatMetadata>, row_count: usize) -> ReplicateFormatAttrs {
    resolve_target_format_attrs(fm, TableColumnTarget::RowTitles, false, row_count)
}

/// Resolve *X* (or Survival time) replicate formatting attributes for zero-based `subcol`.
#[must_use]
pub(super) fn resolve_x_format_attrs(fm: Option<&TableFormatMetadata>, subcol: usize, row_count: usize) -> ReplicateFormatAttrs {
    let common_sci = subcol == 0 && fm.is_some_and(|m| m.x_scientific);
    resolve_target_format_attrs(fm, TableColumnTarget::X { subcol }, common_sci, row_count)
}

/// Resolve *Y* / variable / nested replicate formatting attributes for data column `col` and
/// CurveBook subcolumn `source_subcol`.
#[must_use]
pub(super) fn resolve_y_format_attrs(fm: Option<&TableFormatMetadata>, col: usize, source_subcol: usize, row_count: usize) -> ReplicateFormatAttrs {
    let common_sci = fm.is_some_and(|m| m.is_column_scientific(col));
    resolve_target_format_attrs(fm, TableColumnTarget::Data { col, subcol: source_subcol }, common_sci, row_count)
}

fn resolve_target_format_attrs(
    fm: Option<&TableFormatMetadata>,
    target: TableColumnTarget,
    common_sci_notation: bool,
    row_count: usize,
) -> ReplicateFormatAttrs {
    let Some(fm) = fm else {
        return ReplicateFormatAttrs::default();
    };
    if row_count == 0 {
        return ReplicateFormatAttrs { common_sci_notation, ..ReplicateFormatAttrs::default() };
    }
    let sci_notation_spans = if common_sci_notation { Vec::new() } else { collect_normalized_row_spans(&fm.scientific_ranges, target, row_count) };
    let section_title_spans = collect_normalized_row_spans(&fm.section_title_ranges, target, row_count);
    let cell_alignments = resolve_alignment_spans(fm, target, row_count);
    ReplicateFormatAttrs { common_sci_notation, sci_notation_spans, section_title_spans, cell_alignments }
}

fn collect_normalized_row_spans(ranges: &[CellRowRange], target: TableColumnTarget, row_count: usize) -> Vec<(usize, usize)> {
    let max_row = row_count.saturating_sub(1);
    let mut raw: Vec<(usize, usize)> = ranges
        .iter()
        .filter(|r| r.target == target && r.start_row <= r.end_row && r.start_row <= max_row)
        .map(|r| (r.start_row, r.end_row.min(max_row)))
        .collect();
    if raw.is_empty() {
        return raw;
    }
    raw.sort_unstable();
    let mut merged: Vec<(usize, usize)> = Vec::with_capacity(raw.len());
    for (start, end) in raw {
        if let Some(last) = merged.last_mut()
            && start <= last.1.saturating_add(1)
        {
            last.1 = last.1.max(end);
            continue;
        }
        merged.push((start, end));
    }
    merged
}

const fn alignment_wire_name(alignment: CellHorizontalAlignment) -> &'static str {
    match alignment {
        CellHorizontalAlignment::Auto => "auto",
        CellHorizontalAlignment::Left => "left",
        CellHorizontalAlignment::Center => "center",
        CellHorizontalAlignment::Right => "right",
        CellHorizontalAlignment::Decimal => "decimal",
    }
}

/// Resolve overlapping [`TableFormatMetadata::cell_alignments`] spans for `target` in `O(K log K)`
/// time with last-span-wins precedence (matching [`TableFormatMetadata::cell_alignment`]), merging
/// adjacent identical alignments into minimal disjoint inclusive spans.
fn resolve_alignment_spans(fm: &TableFormatMetadata, target: TableColumnTarget, row_count: usize) -> Vec<(usize, usize, &'static str)> {
    let max_row = row_count.saturating_sub(1);
    let mut events: Vec<(usize, bool, usize, &'static str)> = Vec::new();
    for (order_idx, entry) in fm.cell_alignments.iter().enumerate() {
        if entry.target != target || entry.start_row > entry.end_row || entry.start_row > max_row {
            continue;
        }
        let start = entry.start_row;
        let end = entry.end_row.min(max_row);
        let name = alignment_wire_name(entry.alignment);
        events.push((start, true, order_idx, name));
        events.push((end.saturating_add(1), false, order_idx, name));
    }
    if events.is_empty() {
        return Vec::new();
    }
    events.sort_unstable_by_key(|&(pos, _, _, _)| pos);

    let mut active: BTreeMap<usize, &'static str> = BTreeMap::new();
    let mut out: Vec<(usize, usize, &'static str)> = Vec::new();
    let mut prev_pos = 0_usize;
    let mut idx = 0_usize;

    while let Some(&(pos, _, _, _)) = events.get(idx) {
        if prev_pos < pos
            && let Some((_, &winner)) = active.last_key_value()
        {
            let span_end = pos - 1;
            if let Some(last) = out.last_mut()
                && last.1.saturating_add(1) == prev_pos
                && last.2 == winner
            {
                last.1 = span_end;
            } else {
                out.push((prev_pos, span_end, winner));
            }
        }
        while let Some(&(ev_pos, is_start, order_idx, name)) = events.get(idx) {
            if ev_pos != pos {
                break;
            }
            if is_start {
                active.insert(order_idx, name);
            } else {
                active.remove(&order_idx);
            }
            idx += 1;
        }
        prev_pos = pos;
    }

    out
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AttrKind {
    Excluded,
    SciNotation,
    SectionTitle,
    TextOverride,
}

#[derive(Debug, Default)]
struct ActiveAttrCounts {
    excluded: i32,
    sci: i32,
    section: i32,
    text: i32,
}

impl ActiveAttrCounts {
    fn apply(&mut self, kind: AttrKind, delta: i32) {
        match kind {
            AttrKind::Excluded => self.excluded = self.excluded.saturating_add(delta),
            AttrKind::SciNotation => self.sci = self.sci.saturating_add(delta),
            AttrKind::SectionTitle => self.section = self.section.saturating_add(delta),
            AttrKind::TextOverride => self.text = self.text.saturating_add(delta),
        }
    }

    const fn mask(&self) -> u8 {
        let mut m = 0_u8;
        if self.excluded > 0 {
            m |= FLAG_EXCLUDED;
        }
        if self.sci > 0 {
            m |= FLAG_SCI_NOTATION;
        }
        if self.section > 0 {
            m |= FLAG_SECTION_TITLE;
        }
        if self.text > 0 {
            m |= FLAG_TEXT_OVERRIDE;
        }
        m
    }
}

const FLAG_EXCLUDED: u8 = 1 << 0;
const FLAG_SCI_NOTATION: u8 = 1 << 1;
const FLAG_SECTION_TITLE: u8 = 1 << 2;
const FLAG_TEXT_OVERRIDE: u8 = 1 << 3;

fn push_rows_as_events(rows: &[usize], kind: AttrKind, events: &mut Vec<(usize, AttrKind, i32)>) {
    let mut iter = rows.iter().copied();
    let Some(mut start) = iter.next() else {
        return;
    };
    let mut prev = start;
    for r in iter {
        if r == prev.saturating_add(1) {
            prev = r;
        } else if r == prev {
            continue;
        } else {
            events.push((start, kind, 1));
            events.push((prev.saturating_add(1), kind, -1));
            start = r;
            prev = r;
        }
    }
    events.push((start, kind, 1));
    events.push((prev.saturating_add(1), kind, -1));
}

fn push_spans_as_events(spans: &[(usize, usize)], kind: AttrKind, events: &mut Vec<(usize, AttrKind, i32)>) {
    for &(start, end) in spans {
        if start <= end {
            events.push((start, kind, 1));
            events.push((end.saturating_add(1), kind, -1));
        }
    }
}

fn format_row_span(start: usize, end: usize) -> String {
    if start == end { start.to_string() } else { format!("{start}~{end}") }
}

/// Build sorted, disjoint, non-overlapping `.prism` `cellAttributes` JSON entries combining
/// `"EXCLUDED"`, `"SCI_NOTATION"`, `"SECTION_TITLE"`, and (for `VariableDataSet` numeric-default
/// replicates) `"NUMERIC"` / text-row overrides.
#[must_use]
pub(super) fn build_merged_cell_attributes(
    excluded_rows: &[usize],
    text_rows: &[usize],
    attrs: &ReplicateFormatAttrs,
    variable_numeric_default: bool,
) -> Vec<Value> {
    let mut events: Vec<(usize, AttrKind, i32)> = Vec::new();
    push_rows_as_events(excluded_rows, AttrKind::Excluded, &mut events);
    if variable_numeric_default {
        push_rows_as_events(text_rows, AttrKind::TextOverride, &mut events);
    }
    push_spans_as_events(&attrs.sci_notation_spans, AttrKind::SciNotation, &mut events);
    push_spans_as_events(&attrs.section_title_spans, AttrKind::SectionTitle, &mut events);

    if events.is_empty() {
        return Vec::new();
    }
    events.sort_unstable_by_key(|&(pos, _, _)| pos);

    let mut counts = ActiveAttrCounts::default();
    let mut merged: Vec<(usize, usize, u8)> = Vec::new();
    let mut prev_pos = 0_usize;
    let mut idx = 0_usize;

    while let Some(&(pos, _, _)) = events.get(idx) {
        let mask = counts.mask();
        if prev_pos < pos && mask != 0 {
            let span_end = pos - 1;
            if let Some(last) = merged.last_mut()
                && last.1.saturating_add(1) == prev_pos
                && last.2 == mask
            {
                last.1 = span_end;
            } else {
                merged.push((prev_pos, span_end, mask));
            }
        }
        while let Some(&(ev_pos, kind, delta)) = events.get(idx) {
            if ev_pos != pos {
                break;
            }
            counts.apply(kind, delta);
            idx += 1;
        }
        prev_pos = pos;
    }

    merged
        .into_iter()
        .map(|(start, end, mask)| {
            let mut list: Vec<&'static str> = Vec::with_capacity(4);
            if variable_numeric_default && (mask & FLAG_TEXT_OVERRIDE) == 0 {
                list.push("NUMERIC");
            }
            if (mask & FLAG_EXCLUDED) != 0 {
                list.push("EXCLUDED");
            }
            if (mask & FLAG_SCI_NOTATION) != 0 {
                list.push("SCI_NOTATION");
            }
            if (mask & FLAG_SECTION_TITLE) != 0 {
                list.push("SECTION_TITLE");
            }
            json!({ "rows": format_row_span(start, end), "attributes": list })
        })
        .collect()
}

/// Encode resolved `(start, end, alignment)` spans as per-replicate `.prism` `cellAlignments`.
#[must_use]
pub(super) fn build_cell_alignments_json(spans: &[(usize, usize, &'static str)]) -> Vec<Value> {
    spans.iter().map(|&(start, end, alignment)| json!({ "rows": format_row_span(start, end), "alignment": alignment })).collect()
}

/// Build one `.prism` `DriverReplicate` JSON object with merged `commonAttributes`,
/// `cellAttributes`, and `cellAlignments`.
#[must_use]
pub(super) fn build_replicate_json(
    value_type: &str,
    decimals: Option<u8>,
    row_count: usize,
    excluded_rows: &[usize],
    attrs: &ReplicateFormatAttrs,
) -> Value {
    let mut map = serde_json::Map::new();
    map.insert(String::from("@class"), Value::String(String::from("DriverReplicate")));
    map.insert(String::from("valueType"), Value::String(value_type.to_owned()));
    let is_numeric = matches!(value_type, "real" | "int");
    let mut common_attrs: Vec<&'static str> = Vec::new();
    if is_numeric {
        common_attrs.push("NUMERIC");
        map.insert(String::from("significantDigitsCount"), json!(7));
    }
    if attrs.common_sci_notation {
        common_attrs.push("SCI_NOTATION");
    }
    if !common_attrs.is_empty() {
        map.insert(String::from("commonAttributes"), json!(common_attrs));
    }
    if value_type != "string"
        && let Some(d) = decimals
    {
        map.insert(String::from("decimalsLength"), json!(d));
    }
    if row_count > 0 {
        map.insert(String::from("firstRow"), json!(0));
        map.insert(String::from("lastRow"), json!(row_count - 1));
    }
    let cell_attrs = build_merged_cell_attributes(excluded_rows, &[], attrs, false);
    if !cell_attrs.is_empty() {
        map.insert(String::from("cellAttributes"), Value::Array(cell_attrs));
    }
    if !attrs.cell_alignments.is_empty() {
        map.insert(String::from("cellAlignments"), Value::Array(build_cell_alignments_json(&attrs.cell_alignments)));
    }
    Value::Object(map)
}

#[cfg(test)]
mod tests {
    use curvebook_doc::{CellAlignmentRange, CellHorizontalAlignment, CellRowRange, TableColumnTarget, TableFormatMetadata};
    use serde_json::json;

    use super::{build_cell_alignments_json, build_merged_cell_attributes, resolve_y_format_attrs};

    #[test]
    fn merged_cell_attributes_combines_overlapping_excluded_sci_and_section_title_spans() {
        let mut fm = TableFormatMetadata::default();
        fm.scientific_ranges.push(CellRowRange::new(TableColumnTarget::Data { col: 0, subcol: 0 }, 2, 4));
        fm.section_title_ranges.push(CellRowRange::new(TableColumnTarget::Data { col: 0, subcol: 0 }, 2, 2));
        let attrs = resolve_y_format_attrs(Some(&fm), 0, 0, 6);

        let merged = build_merged_cell_attributes(&[1, 2], &[], &attrs, false);
        assert_eq!(
            merged,
            vec![
                json!({ "rows": "1", "attributes": ["EXCLUDED"] }),
                json!({ "rows": "2", "attributes": ["EXCLUDED", "SCI_NOTATION", "SECTION_TITLE"] }),
                json!({ "rows": "3~4", "attributes": ["SCI_NOTATION"] }),
            ]
        );
    }

    #[test]
    fn variable_dataset_keeps_numeric_flag_on_numeric_rows_with_extra_attrs_and_omits_on_text() {
        let mut fm = TableFormatMetadata::default();
        fm.scientific_ranges.push(CellRowRange::new(TableColumnTarget::Data { col: 0, subcol: 0 }, 1, 2));
        let attrs = resolve_y_format_attrs(Some(&fm), 0, 0, 4);

        let merged = build_merged_cell_attributes(&[1, 2], &[0, 1], &attrs, true);
        assert_eq!(
            merged,
            vec![
                json!({ "rows": "0", "attributes": [] }),
                json!({ "rows": "1", "attributes": ["EXCLUDED", "SCI_NOTATION"] }),
                json!({ "rows": "2", "attributes": ["NUMERIC", "EXCLUDED", "SCI_NOTATION"] }),
            ]
        );
    }

    #[test]
    fn overlapping_cell_alignments_use_last_wins_and_merge_adjacent_runs() {
        let mut fm = TableFormatMetadata::default();
        let target = TableColumnTarget::Data { col: 0, subcol: 0 };
        fm.cell_alignments.push(CellAlignmentRange::new(target, 0, 5, CellHorizontalAlignment::Left));
        fm.cell_alignments.push(CellAlignmentRange::new(target, 2, 3, CellHorizontalAlignment::Right));
        fm.cell_alignments.push(CellAlignmentRange::new(target, 4, 4, CellHorizontalAlignment::Right));
        let attrs = resolve_y_format_attrs(Some(&fm), 0, 0, 6);

        assert_eq!(
            build_cell_alignments_json(&attrs.cell_alignments),
            vec![
                json!({ "rows": "0~1", "alignment": "left" }),
                json!({ "rows": "2~4", "alignment": "right" }),
                json!({ "rows": "5", "alignment": "left" }),
            ]
        );
    }
}
