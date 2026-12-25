//! Preserved table- and cell-level formatting metadata imported from external `.prism` and
//! `.pzfx` interchange files (`TableFormatMetadata`, `XTimeDisplayFormat`, `CellRowRange`,
//! `CellAlignmentRange`).
//!
//! Keeps optional interchange display metadata compact (interval-encoded row ranges rather than
//! per-cell expansion) and strictly bounded so hostile files cannot amplify memory or JSON size.

use std::collections::{BTreeMap, BinaryHeap};

use crate::TableKind;
use crate::cell::{Cell, CellValue};
use crate::error::{
    DocError, MAX_DATA_SETS, MAX_DISPLAY_DECIMALS, MAX_ROWS, MAX_SUBCOLUMNS, ValidationMode, validate_rows, validate_title, validate_title_with_mode,
};
use crate::schema::{
    SchemaNode, array_schema, bool_schema, const_string_schema, enum_schema, integer_schema, nullable_schema, object_schema, one_of_schema,
    string_schema, title_string_schema,
};

/// Maximum number of interval ranges permitted in each range vector of [`TableFormatMetadata`].
pub const MAX_FORMAT_METADATA_RANGES: usize = 65_536;

/// Target column slot inside a [`crate::DataSheet`] for cell- and column-level display metadata.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize)]
pub enum TableColumnTarget {
    /// Row-title stub column (`rowTitlesDataSet` / `<RowTitlesColumn>`).
    RowTitles,
    /// Independent *X* (or Survival time) column subcolumn `subcol`.
    X {
        /// Zero-based subcolumn index within the *X* column.
        subcol: usize,
    },
    /// Data-set, cohort, variable, or group column `col`, subcolumn `subcol`.
    Data {
        /// Zero-based data-set / variable / group column index.
        col: usize,
        /// Zero-based replicate or summary subcolumn index.
        subcol: usize,
    },
}

impl TableColumnTarget {
    fn validate(self, kind: TableKind, col_count: usize) -> Result<(), DocError> {
        match self {
            Self::RowTitles => Ok(()),
            Self::X { subcol } => {
                if subcol >= MAX_SUBCOLUMNS {
                    return Err(DocError::TooManySubcolumns { count: subcol.saturating_add(1), max: MAX_SUBCOLUMNS });
                }
                Ok(())
            }
            Self::Data { col, subcol } => {
                if col >= MAX_DATA_SETS || (col_count > 0 && col >= col_count) {
                    return Err(DocError::InvalidCellValue { archetype: kind, row: 0, col, reason: "format_metadata target column out of bounds" });
                }
                if subcol >= MAX_SUBCOLUMNS {
                    return Err(DocError::TooManySubcolumns { count: subcol.saturating_add(1), max: MAX_SUBCOLUMNS });
                }
                Ok(())
            }
        }
    }
}

/// Inclusive zero-based row range `[start_row, end_row]` carrying a boolean cell attribute
/// (such as `SCI_NOTATION` or `SECTION_TITLE`) on a [`TableColumnTarget`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize)]
pub struct CellRowRange {
    /// Target column and subcolumn slot.
    pub target: TableColumnTarget,
    /// Inclusive starting zero-based row index.
    pub start_row: usize,
    /// Inclusive ending zero-based row index (`>= start_row`).
    pub end_row: usize,
}

impl CellRowRange {
    /// Construct a new [`CellRowRange`].
    #[must_use]
    pub const fn new(target: TableColumnTarget, start_row: usize, end_row: usize) -> Self {
        Self { target, start_row, end_row }
    }

    /// Return `true` when this range applies to `(target, row)`.
    #[must_use]
    pub const fn contains(&self, target: TableColumnTarget, row: usize) -> bool {
        matches!((self.target, target), (TableColumnTarget::RowTitles, TableColumnTarget::RowTitles)) && row >= self.start_row && row <= self.end_row
            || matches!(
                (self.target, target),
                (TableColumnTarget::X { subcol: a }, TableColumnTarget::X { subcol: b }) if a == b
            ) && row >= self.start_row
                && row <= self.end_row
            || matches!(
                (self.target, target),
                (TableColumnTarget::Data { col: c1, subcol: s1 }, TableColumnTarget::Data { col: c2, subcol: s2 }) if c1 == c2 && s1 == s2
            ) && row >= self.start_row
                && row <= self.end_row
    }
}

/// Horizontal text/numeric alignment imported from `.prism` `cellAlignments`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize)]
pub enum CellHorizontalAlignment {
    /// Automatic alignment (numbers right, text left).
    Auto,
    /// Left-aligned cell text.
    Left,
    /// Center-aligned cell text.
    Center,
    /// Right-aligned cell text.
    Right,
    /// Decimal-point-aligned numeric cell text.
    Decimal,
}

/// Horizontal alignment applied to an inclusive row range `[start_row, end_row]` on a
/// [`TableColumnTarget`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize)]
pub struct CellAlignmentRange {
    /// Target column and subcolumn slot.
    pub target: TableColumnTarget,
    /// Inclusive starting zero-based row index.
    pub start_row: usize,
    /// Inclusive ending zero-based row index (`>= start_row`).
    pub end_row: usize,
    /// Horizontal alignment for cells in `[start_row, end_row]`.
    pub alignment: CellHorizontalAlignment,
}

impl CellAlignmentRange {
    /// Construct a new [`CellAlignmentRange`].
    #[must_use]
    pub const fn new(target: TableColumnTarget, start_row: usize, end_row: usize, alignment: CellHorizontalAlignment) -> Self {
        Self { target, start_row, end_row, alignment }
    }
}

/// Preserved time/date display formatting paired with a numeric *X* column (for example `.pzfx`
/// `<XAdvancedColumn>` `hh:mm:ss` labels imported alongside numeric `<XColumn>` values).
#[derive(Debug, Clone, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub struct XTimeDisplayFormat {
    /// Optional column title from `<XAdvancedColumn><Title>` (for example `"Elapsed (h)"`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// Optional fixed decimal places (`0..=15`) declared on `<XAdvancedColumn Decimals="...">`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub display_decimals: Option<u8>,
    /// Optional time/date format hint (for example `"time"`, `"date"`, or `<XAdvancedColumn>` format).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub format_hint: Option<String>,
    /// Per-row formatted display strings (for example `["00:00:00", "01:30:00"]`), aligned to table rows.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub formatted_labels: Vec<String>,
}

impl XTimeDisplayFormat {
    /// Return `true` when all fields are unset/empty.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.title.is_none() && self.display_decimals.is_none() && self.format_hint.is_none() && self.formatted_labels.is_empty()
    }

    /// Whether [`Self::format_hint`] says that the labels are calendar dates rather than clock times.
    #[must_use]
    pub fn is_calendar_date(&self) -> bool {
        self.format_hint
            .as_deref()
            .map(str::trim)
            .is_some_and(|hint| ["date", "dates", "startenddate", "start-end-date"].iter().any(|name| hint.eq_ignore_ascii_case(name)))
    }

    /// Validate string bounds, display decimals, and row count ceiling.
    pub fn validate(&self, kind: TableKind, row_count: usize) -> Result<(), DocError> {
        if let Some(title) = &self.title {
            validate_title(title)?;
        }
        if self.display_decimals.is_some_and(|d| d > MAX_DISPLAY_DECIMALS) {
            return Err(DocError::InvalidCellValue { archetype: kind, row: 0, col: 0, reason: "x_time_display.display_decimals must be in 0..=15" });
        }
        if let Some(hint) = &self.format_hint {
            validate_title(hint)?;
        }
        validate_rows(self.formatted_labels.len())?;
        if self.formatted_labels.len() > row_count {
            return Err(DocError::InvalidCellValue {
                archetype: kind,
                row: self.formatted_labels.len(),
                col: 0,
                reason: "x_time_display.formatted_labels exceeds table row count",
            });
        }
        for label in &self.formatted_labels {
            validate_title(label)?;
        }
        Ok(())
    }

    /// Normalize recoverable string lengths when `mode == ValidationMode::Normalize`, then validate strictly.
    pub fn validate_with_mode(
        &mut self,
        kind: TableKind,
        row_count: usize,
        mode: ValidationMode,
        warnings: &mut Vec<String>,
    ) -> Result<(), DocError> {
        if mode == ValidationMode::Normalize {
            if let Some(title) = &mut self.title {
                validate_title_with_mode(title, "x_time_display title", mode, warnings)?;
            }
            if let Some(hint) = &mut self.format_hint {
                validate_title_with_mode(hint, "x_time_display format_hint", mode, warnings)?;
            }
            for label in &mut self.formatted_labels {
                validate_title_with_mode(label, "x_time_display label", mode, warnings)?;
            }
        }
        self.validate(kind, row_count)
    }

    /// Total UTF-8 text byte count stored in this display format descriptor.
    #[must_use]
    pub fn text_bytes(&self) -> usize {
        let mut total = self.title.as_deref().map_or(0, str::len).saturating_add(self.format_hint.as_deref().map_or(0, str::len));
        for label in &self.formatted_labels {
            total = total.saturating_add(label.len());
        }
        total
    }
}

/// Optional table- and cell-level display/interchange formatting metadata attached to a
/// [`crate::DataSheet`].
#[derive(Debug, Clone, PartialEq, Default, serde::Serialize, serde::Deserialize)]
pub struct TableFormatMetadata {
    /// Secondary *X* error column preserved from `.prism` `xDataSetFormat == "date_se"` alongside
    /// [`crate::XColumnMode::DateOrElapsedTime`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub x_error_cells: Vec<Cell>,
    /// Whether the *X* column is formatted in scientific notation (`.pzfx` `XColumn@Scientific="1"`
    /// or `.prism` `commonAttributes: ["SCI_NOTATION"]`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub x_scientific: bool,
    /// Sorted zero-based data-set/variable column indices formatted in scientific notation
    /// (`.pzfx` `YColumn@Scientific="1"` or `.prism` `commonAttributes: ["SCI_NOTATION"]`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub scientific_columns: Vec<usize>,
    /// Per-cell/row-range `SCI_NOTATION` attributes imported from `.prism` `cellAttributes`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub scientific_ranges: Vec<CellRowRange>,
    /// Per-cell/row-range `SECTION_TITLE` attributes imported from `.prism` `cellAttributes`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub section_title_ranges: Vec<CellRowRange>,
    /// Per-cell/row-range horizontal alignments imported from `.prism` `cellAlignments`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cell_alignments: Vec<CellAlignmentRange>,
    /// Subcolumn title scheme imported from `.prism` `subColumnTitleType` (for example `"default"`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subcolumn_title_type: Option<String>,
    /// Reference zero date imported from `.prism` `dateTimeConversion.zeroDate`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub x_zero_date: Option<String>,
    /// Pairwise-comparison data link identifier imported from `.prism` `pairwiseComparisonsDataUid`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pairwise_comparisons_data_uid: Option<String>,
    /// Time/date display formatting imported from `.pzfx` `<XAdvancedColumn>` alongside numeric `<XColumn>`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub x_time_display: Option<XTimeDisplayFormat>,
}

impl TableFormatMetadata {
    /// Return `true` when no formatting metadata fields are populated.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.x_error_cells.is_empty()
            && !self.x_scientific
            && self.scientific_columns.is_empty()
            && self.scientific_ranges.is_empty()
            && self.section_title_ranges.is_empty()
            && self.cell_alignments.is_empty()
            && self.subcolumn_title_type.is_none()
            && self.x_zero_date.is_none()
            && self.pairwise_comparisons_data_uid.is_none()
            && self.x_time_display.as_ref().is_none_or(XTimeDisplayFormat::is_empty)
    }

    /// Return `true` when zero-based data-set/variable column `col` is marked scientific notation.
    #[must_use]
    pub fn is_column_scientific(&self, col: usize) -> bool {
        self.scientific_columns.contains(&col)
    }

    /// Return `true` when `(target, row)` is formatted in scientific notation via either column-level
    /// metadata or a cell-level `SCI_NOTATION` range.
    #[must_use]
    pub fn is_cell_scientific(&self, target: TableColumnTarget, row: usize) -> bool {
        match target {
            TableColumnTarget::X { .. } if self.x_scientific => return true,
            TableColumnTarget::Data { col, .. } if self.is_column_scientific(col) => return true,
            _ => {}
        }
        self.scientific_ranges.iter().any(|r| r.contains(target, row))
    }

    /// Return `true` when `(target, row)` carries a `SECTION_TITLE` cell attribute.
    #[must_use]
    pub fn is_section_title(&self, target: TableColumnTarget, row: usize) -> bool {
        self.section_title_ranges.iter().any(|r| r.contains(target, row))
    }

    /// Look up the last matching horizontal alignment for `(target, row)`, if any.
    #[must_use]
    pub fn cell_alignment(&self, target: TableColumnTarget, row: usize) -> Option<CellHorizontalAlignment> {
        self.cell_alignments.iter().rev().find(|r| r.target == target && row >= r.start_row && row <= r.end_row).map(|r| r.alignment)
    }

    /// Clear row-bound values when stripping raw observations for templates or blank clones while
    /// retaining column-level formatting metadata.
    pub fn clear_row_values(&mut self, clear_x: bool) {
        if clear_x {
            self.x_error_cells.clear();
            if let Some(td) = &mut self.x_time_display {
                td.formatted_labels.clear();
                if td.is_empty() {
                    self.x_time_display = None;
                }
            }
        }
        self.scientific_ranges.clear();
        self.section_title_ranges.clear();
        self.cell_alignments.clear();
        self.pairwise_comparisons_data_uid = None;
    }

    /// Drop the *X* errors and formatted *X* labels, which describe the original *X* values and are
    /// wrong once those values change.
    pub fn clear_x_values(&mut self) {
        self.x_error_cells.clear();
        if let Some(td) = &mut self.x_time_display {
            td.formatted_labels.clear();
        }
    }

    /// Blank the formatted *X* label of `row`, which described the *X* value it was imported with.
    pub fn clear_x_label(&mut self, row: usize) {
        if let Some(td) = &mut self.x_time_display
            && let Some(label) = td.formatted_labels.get_mut(row)
        {
            label.clear();
            if td.formatted_labels.iter().all(String::is_empty) {
                td.formatted_labels.clear();
            }
        }
    }

    /// Follow `insert_rows` blank rows being inserted at `at_row`. A range spanning the insertion
    /// point grows over the new rows.
    pub fn insert_rows(&mut self, at_row: usize, insert_rows: usize) {
        if at_row < self.x_error_cells.len() {
            self.x_error_cells.splice(at_row..at_row, std::iter::repeat_n(Cell::empty(), insert_rows));
        }
        if let Some(td) = &mut self.x_time_display
            && at_row < td.formatted_labels.len()
        {
            td.formatted_labels.splice(at_row..at_row, std::iter::repeat_n(String::new(), insert_rows));
        }
        let moved = |row: usize| if row >= at_row { row.saturating_add(insert_rows) } else { row };
        for r in self.scientific_ranges.iter_mut().chain(&mut self.section_title_ranges) {
            (r.start_row, r.end_row) = (moved(r.start_row), moved(r.end_row));
        }
        for r in &mut self.cell_alignments {
            (r.start_row, r.end_row) = (moved(r.start_row), moved(r.end_row));
        }
    }

    /// Rebuild row-bound metadata so that new row `i` carries what row `source_rows[i]` had. Serves
    /// both reordering and taking a subset of rows.
    ///
    /// Ranges can fragment when rows are shuffled. If that exceeds the persisted range limit, that
    /// kind of display attribute is dropped rather than left on the wrong rows.
    pub fn select_rows(&mut self, source_rows: &[usize]) {
        if !self.x_error_cells.is_empty() {
            self.x_error_cells = source_rows.iter().map(|&r| self.x_error_cells.get(r).cloned().unwrap_or_default()).collect();
        }
        if let Some(td) = &mut self.x_time_display
            && !td.formatted_labels.is_empty()
        {
            td.formatted_labels = source_rows.iter().map(|&r| td.formatted_labels.get(r).cloned().unwrap_or_default()).collect();
        }
        for ranges in [&mut self.scientific_ranges, &mut self.section_title_ranges] {
            let spans = ranges.iter().map(|r| (r.target, r.start_row, r.end_row, ()));
            *ranges = select_span_rows(spans, source_rows).into_iter().map(|(t, a, b, ())| CellRowRange::new(t, a, b)).collect();
        }
        let spans = self.cell_alignments.iter().map(|r| (r.target, r.start_row, r.end_row, r.alignment));
        self.cell_alignments = select_span_rows(spans, source_rows).into_iter().map(|(t, a, b, al)| CellAlignmentRange::new(t, a, b, al)).collect();
    }

    /// Renumber data columns through `new_index`; entries on columns mapped to `None` are dropped.
    pub fn map_columns(&mut self, new_index: impl Fn(usize) -> Option<usize>) {
        let map_target = |target: &mut TableColumnTarget| match target {
            TableColumnTarget::RowTitles | TableColumnTarget::X { .. } => true,
            TableColumnTarget::Data { col, .. } => new_index(*col).map(|c| *col = c).is_some(),
        };
        self.scientific_columns = self.scientific_columns.iter().filter_map(|&c| new_index(c)).collect();
        self.scientific_columns.sort_unstable();
        self.scientific_columns.dedup();
        self.scientific_ranges.retain_mut(|r| map_target(&mut r.target));
        self.section_title_ranges.retain_mut(|r| map_target(&mut r.target));
        self.cell_alignments.retain_mut(|r| map_target(&mut r.target));
    }

    /// Cut entries that lie outside a `row_count` × `col_count` table.
    pub fn fit_to_table(&mut self, row_count: usize, col_count: usize) {
        self.x_error_cells.truncate(row_count);
        if let Some(td) = &mut self.x_time_display {
            td.formatted_labels.truncate(row_count);
        }
        self.map_columns(|c| (c < col_count).then_some(c));
        let fit = |start: usize, end: &mut usize| {
            *end = (*end).min(row_count.saturating_sub(1));
            start < row_count
        };
        self.scientific_ranges.retain_mut(|r| fit(r.start_row, &mut r.end_row));
        self.section_title_ranges.retain_mut(|r| fit(r.start_row, &mut r.end_row));
        self.cell_alignments.retain_mut(|r| fit(r.start_row, &mut r.end_row));
    }

    /// Return the first non-finite float location inside [`Self::x_error_cells`], if any.
    #[must_use]
    pub fn first_non_finite_float(&self, sheet_id: &str) -> Option<String> {
        for (row, cell) in self.x_error_cells.iter().enumerate() {
            if let CellValue::Number(v) = cell.value
                && !v.is_finite()
            {
                return Some(format!("data_sheet[{sheet_id}].format_metadata.x_error_cells[{row}]"));
            }
        }
        None
    }

    /// Validate that every numeric cell in [`Self::x_error_cells`] is finite.
    pub fn validate_finite(&self, kind: TableKind) -> Result<(), DocError> {
        for (row, cell) in self.x_error_cells.iter().enumerate() {
            if let CellValue::Number(v) = cell.value
                && !v.is_finite()
            {
                return Err(DocError::InvalidCellValue { archetype: kind, row, col: 0, reason: "format_metadata.x_error_cells must be finite" });
            }
        }
        Ok(())
    }

    /// Validate structural bounds on all formatting metadata fields against owning sheet dimensions.
    pub fn validate(&self, kind: TableKind, row_count: usize, col_count: usize) -> Result<(), DocError> {
        validate_rows(self.x_error_cells.len())?;
        if self.x_error_cells.len() > row_count {
            return Err(DocError::InvalidCellValue {
                archetype: kind,
                row: self.x_error_cells.len(),
                col: 0,
                reason: "format_metadata.x_error_cells exceeds table row count",
            });
        }
        if self.scientific_columns.len() > MAX_DATA_SETS {
            return Err(DocError::TooManyDataSets { count: self.scientific_columns.len(), max: MAX_DATA_SETS });
        }
        for &col in &self.scientific_columns {
            if col >= MAX_DATA_SETS || (col_count > 0 && col >= col_count) {
                return Err(DocError::InvalidCellValue { archetype: kind, row: 0, col, reason: "format_metadata.scientific_columns out of bounds" });
            }
        }
        validate_row_ranges(kind, row_count, col_count, &self.scientific_ranges, "format_metadata.scientific_ranges")?;
        validate_row_ranges(kind, row_count, col_count, &self.section_title_ranges, "format_metadata.section_title_ranges")?;
        if self.cell_alignments.len() > MAX_FORMAT_METADATA_RANGES {
            return Err(DocError::TooManyCells { count: self.cell_alignments.len(), max: MAX_FORMAT_METADATA_RANGES });
        }
        for entry in &self.cell_alignments {
            entry.target.validate(kind, col_count)?;
            validate_row_span(kind, row_count, entry.start_row, entry.end_row, "format_metadata.cell_alignments")?;
        }
        if let Some(s) = &self.subcolumn_title_type {
            validate_title(s)?;
        }
        if let Some(s) = &self.x_zero_date {
            validate_title(s)?;
        }
        if let Some(s) = &self.pairwise_comparisons_data_uid {
            validate_title(s)?;
        }
        if let Some(td) = &self.x_time_display {
            td.validate(kind, row_count)?;
        }
        Ok(())
    }

    /// Normalize recoverable anomalies when `mode == ValidationMode::Normalize`, then validate strictly.
    pub fn validate_with_mode(
        &mut self,
        kind: TableKind,
        row_count: usize,
        col_count: usize,
        mode: ValidationMode,
        warnings: &mut Vec<String>,
    ) -> Result<(), DocError> {
        if mode == ValidationMode::Normalize {
            if self.scientific_ranges.len() > MAX_FORMAT_METADATA_RANGES {
                let dropped = self.scientific_ranges.len() - MAX_FORMAT_METADATA_RANGES;
                self.scientific_ranges.truncate(MAX_FORMAT_METADATA_RANGES);
                warnings.push(format!("truncated {dropped} excess scientific_ranges entries beyond limit {MAX_FORMAT_METADATA_RANGES}"));
            }
            if self.section_title_ranges.len() > MAX_FORMAT_METADATA_RANGES {
                let dropped = self.section_title_ranges.len() - MAX_FORMAT_METADATA_RANGES;
                self.section_title_ranges.truncate(MAX_FORMAT_METADATA_RANGES);
                warnings.push(format!("truncated {dropped} excess section_title_ranges entries beyond limit {MAX_FORMAT_METADATA_RANGES}"));
            }
            if self.cell_alignments.len() > MAX_FORMAT_METADATA_RANGES {
                let dropped = self.cell_alignments.len() - MAX_FORMAT_METADATA_RANGES;
                self.cell_alignments.truncate(MAX_FORMAT_METADATA_RANGES);
                warnings.push(format!("truncated {dropped} excess cell_alignments entries beyond limit {MAX_FORMAT_METADATA_RANGES}"));
            }
            if let Some(s) = &mut self.subcolumn_title_type {
                validate_title_with_mode(s, "subcolumn_title_type", mode, warnings)?;
            }
            if let Some(s) = &mut self.x_zero_date {
                validate_title_with_mode(s, "x_zero_date", mode, warnings)?;
            }
            if let Some(s) = &mut self.pairwise_comparisons_data_uid {
                validate_title_with_mode(s, "pairwise_comparisons_data_uid", mode, warnings)?;
            }
            if let Some(td) = &mut self.x_time_display {
                td.validate_with_mode(kind, row_count, mode, warnings)?;
            }
        }
        self.validate(kind, row_count, col_count)
    }

    /// Cumulative UTF-8 byte length of text payloads stored inside this metadata struct.
    #[must_use]
    pub fn text_bytes(&self) -> usize {
        let mut total = self
            .subcolumn_title_type
            .as_deref()
            .map_or(0, str::len)
            .saturating_add(self.x_zero_date.as_deref().map_or(0, str::len))
            .saturating_add(self.pairwise_comparisons_data_uid.as_deref().map_or(0, str::len));
        for cell in &self.x_error_cells {
            if let CellValue::Text(s) = &cell.value {
                total = total.saturating_add(s.len());
            }
        }
        if let Some(td) = &self.x_time_display {
            total = total.saturating_add(td.text_bytes());
        }
        total
    }
}

type RowSpan<T> = (TableColumnTarget, usize, usize, T);

/// Row spans after new row `i` takes old row `source_rows[i]`, merged back into runs. On overlap the
/// last span wins. Returns nothing when the result would exceed [`MAX_FORMAT_METADATA_RANGES`].
fn select_span_rows<T: Copy + PartialEq>(spans: impl Iterator<Item = RowSpan<T>>, source_rows: &[usize]) -> Vec<RowSpan<T>> {
    let mut by_target: BTreeMap<TableColumnTarget, Vec<(usize, usize, T)>> = BTreeMap::new();
    for (target, start, end, value) in spans {
        by_target.entry(target).or_default().push((start, end, value));
    }
    let mut out: Vec<RowSpan<T>> = Vec::new();
    for (target, spans) in by_target {
        // Spans sorted by start with a running "latest wins" lookup keep this linear in rows per
        // target instead of rows times spans.
        let mut order: Vec<usize> = (0..spans.len()).collect();
        order.sort_by_key(|&i| spans.get(i).map(|s| s.0));
        let row_end = source_rows.iter().max().map_or(0, |&r| r.saturating_add(1)).min(MAX_ROWS);
        let mut value_at: Vec<Option<T>> = Vec::with_capacity(row_end);
        let mut active: BinaryHeap<usize> = BinaryHeap::new();
        let mut pending = order.into_iter().peekable();
        for row in 0..row_end {
            while let Some(i) = pending.next_if(|&i| spans.get(i).is_some_and(|s| s.0 <= row)) {
                active.push(i);
            }
            while active.peek().is_some_and(|&i| spans.get(i).is_none_or(|s| s.1 < row)) {
                active.pop();
            }
            value_at.push(active.peek().and_then(|&i| spans.get(i)).map(|s| s.2));
        }
        let first_of_target = out.len();
        for (new_row, &old_row) in source_rows.iter().enumerate() {
            let Some(value) = value_at.get(old_row).copied().flatten() else { continue };
            let at_limit = out.len() >= MAX_FORMAT_METADATA_RANGES;
            let run_continues = out.len() > first_of_target;
            match out.last_mut() {
                Some(last) if run_continues && last.2 + 1 == new_row && last.3 == value => last.2 = new_row,
                _ if at_limit => return Vec::new(),
                _ => out.push((target, new_row, new_row, value)),
            }
        }
    }
    out
}

fn validate_row_span(kind: TableKind, row_count: usize, start_row: usize, end_row: usize, reason: &'static str) -> Result<(), DocError> {
    if start_row > end_row || end_row >= MAX_ROWS || (row_count > 0 && end_row >= row_count) {
        return Err(DocError::InvalidCellValue { archetype: kind, row: end_row, col: 0, reason });
    }
    if row_count == 0 {
        return Err(DocError::InvalidCellValue { archetype: kind, row: end_row, col: 0, reason });
    }
    Ok(())
}

fn validate_row_ranges(kind: TableKind, row_count: usize, col_count: usize, ranges: &[CellRowRange], reason: &'static str) -> Result<(), DocError> {
    if ranges.len() > MAX_FORMAT_METADATA_RANGES {
        return Err(DocError::TooManyCells { count: ranges.len(), max: MAX_FORMAT_METADATA_RANGES });
    }
    for range in ranges {
        range.target.validate(kind, col_count)?;
        validate_row_span(kind, row_count, range.start_row, range.end_row, reason)?;
    }
    Ok(())
}

/// Construct the Draft 2020-12 JSON Schema node for [`TableFormatMetadata`].
pub(crate) fn table_format_metadata_schema() -> SchemaNode {
    let idx = integer_schema().with_minimum_i64(0);
    let target_schema = one_of_schema(vec![
        const_string_schema("RowTitles"),
        object_schema(vec![("X", object_schema(vec![("subcol", idx.clone())], &["subcol"], false))], &["X"], false),
        object_schema(
            vec![("Data", object_schema(vec![("col", idx.clone()), ("subcol", idx.clone())], &["col", "subcol"], false))],
            &["Data"],
            false,
        ),
    ]);
    let row_range_schema = object_schema(
        vec![("target", target_schema.clone()), ("start_row", idx.clone()), ("end_row", idx.clone())],
        &["target", "start_row", "end_row"],
        false,
    );
    let align_enum = enum_schema(&["Auto", "Left", "Center", "Right", "Decimal"]);
    let align_range_schema = object_schema(
        vec![("target", target_schema), ("start_row", idx.clone()), ("end_row", idx.clone()), ("alignment", align_enum)],
        &["target", "start_row", "end_row", "alignment"],
        false,
    );
    let cell_value_schema = one_of_schema(vec![
        const_string_schema("Empty"),
        object_schema(vec![("Number", crate::schema::number_schema())], &["Number"], false),
        object_schema(vec![("Text", string_schema())], &["Text"], false),
    ]);
    let cell_schema = object_schema(vec![("value", cell_value_schema), ("excluded", bool_schema())], &["value", "excluded"], false);
    let x_time_display_schema = object_schema(
        vec![
            ("title", nullable_schema(title_string_schema())),
            ("display_decimals", nullable_schema(integer_schema().with_minimum_i64(0).with_maximum_i64(i64::from(MAX_DISPLAY_DECIMALS)))),
            ("format_hint", nullable_schema(title_string_schema())),
            ("formatted_labels", array_schema(title_string_schema())),
        ],
        &[],
        false,
    );
    object_schema(
        vec![
            ("x_error_cells", array_schema(cell_schema)),
            ("x_scientific", bool_schema()),
            ("scientific_columns", SchemaNode { max_items: Some(MAX_DATA_SETS as u64), ..array_schema(idx) }),
            ("scientific_ranges", SchemaNode { max_items: Some(MAX_FORMAT_METADATA_RANGES as u64), ..array_schema(row_range_schema.clone()) }),
            ("section_title_ranges", SchemaNode { max_items: Some(MAX_FORMAT_METADATA_RANGES as u64), ..array_schema(row_range_schema) }),
            ("cell_alignments", SchemaNode { max_items: Some(MAX_FORMAT_METADATA_RANGES as u64), ..array_schema(align_range_schema) }),
            ("subcolumn_title_type", nullable_schema(title_string_schema())),
            ("x_zero_date", nullable_schema(title_string_schema())),
            ("pairwise_comparisons_data_uid", nullable_schema(title_string_schema())),
            ("x_time_display", nullable_schema(x_time_display_schema)),
        ],
        &[],
        false,
    )
    .with_title("TableFormatMetadata")
}
