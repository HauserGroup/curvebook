//! Generative import-fidelity guard for plate-well and row-label alignment (`CB-2115`).
//!
//! Generates varied 96-well and 384-well plates (full and partial shapes, sparse/dense wells,
//! blank or reader-flagged column 1, `A..H`/`A..P`/prefixed/numeric row labels, with and without
//! column headers, across CSV, TSV, and semicolon/decimal-comma inputs) and asserts through the
//! public `ImportState` API (`extract_plate_values_for_editor`, `compute_preview`, `preview_grid`)
//! that every written value lands at its exact well coordinate and headers/row-labels stay aligned.
#![forbid(unsafe_code)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use curvebook_ui_egui::{ImportOriginKind, ImportState, SpreadsheetFileKind};
use proptest::prelude::*;

const PLATE_96_ROWS: usize = 8;
const PLATE_96_COLS: usize = 12;
const PLATE_384_ROWS: usize = 16;
const PLATE_384_COLS: usize = 24;
const PREVIEW_MAX_COLS: usize = 24;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DelimFormat {
    Csv,
    Tsv,
    SemicolonComma,
}

impl DelimFormat {
    const fn sep(self) -> &'static str {
        match self {
            Self::Csv => ",",
            Self::Tsv => "\t",
            Self::SemicolonComma => ";",
        }
    }

    const fn delimiter(self) -> char {
        match self {
            Self::Csv => ',',
            Self::Tsv => '\t',
            Self::SemicolonComma => ';',
        }
    }

    const fn decimal(self) -> char {
        match self {
            Self::Csv | Self::Tsv => '.',
            Self::SemicolonComma => ',',
        }
    }

    const fn file_kind(self) -> SpreadsheetFileKind {
        match self {
            Self::Csv | Self::SemicolonComma => SpreadsheetFileKind::Csv,
            Self::Tsv => SpreadsheetFileKind::Tsv,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RowLabelMode {
    None,
    /// Blank first column paired with explicit `1..=cols` column header.
    EmptyWithColHeaders,
    UpperLetter,
    LowerLetter,
    Prefixed,
    /// Numeric-like row labels (`"1".."8"` / `"1".."16"`) with `has_row_titles = true`.
    NumericWithRowTitles,
}

impl RowLabelMode {
    const fn has_lead_col(self) -> bool {
        !matches!(self, Self::None)
    }

    const fn has_row_titles(self) -> bool {
        matches!(self, Self::NumericWithRowTitles)
    }

    fn label_for(self, r: usize) -> Option<String> {
        let letter = char::from(b'A' + u8::try_from(r).unwrap_or(0));
        match self {
            Self::None => None,
            Self::EmptyWithColHeaders => Some(String::new()),
            Self::UpperLetter => Some(letter.to_string()),
            Self::LowerLetter => Some(letter.to_ascii_lowercase().to_string()),
            Self::Prefixed => Some(format!("Row{}", r + 1)),
            Self::NumericWithRowTitles => Some((r + 1).to_string()),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum HeaderMode {
    None,
    SequentialAsHeader,
    SequentialAsData,
    NamedAsHeader,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Col0Mode {
    Numeric,
    AllBlank,
    UniformFlag(&'static str),
    SparseNumeric,
}

#[derive(Debug, Clone)]
struct PlateCase {
    rows: usize,
    cols: usize,
    format: DelimFormat,
    row_label: RowLabelMode,
    header: HeaderMode,
    col0: Col0Mode,
    /// Row-major sparse mask (`true` = numeric value present, `false` = empty well) for cols `0..cols`.
    present: Vec<bool>,
    /// Optional reader message used when `col0` is `UniformFlag` or in targeted edge-case checks.
    add_frac: bool,
}

impl PlateCase {
    fn is_384(&self) -> bool {
        self.rows > PLATE_96_ROWS || self.cols > PLATE_96_COLS
    }

    fn plate_cols(&self) -> usize {
        if self.is_384() { PLATE_384_COLS } else { PLATE_96_COLS }
    }

    fn plate_len(&self) -> usize {
        if self.is_384() { PLATE_384_ROWS * PLATE_384_COLS } else { PLATE_96_ROWS * PLATE_96_COLS }
    }

    fn well_value(r: usize, c: usize, add_frac: bool) -> f64 {
        let base = ((r + 1) * 1000 + (c + 1)) as f64;
        if add_frac { base + 0.25 } else { base }
    }

    fn format_num(&self, v: f64) -> String {
        let s = if self.add_frac { format!("{v:.2}") } else { format!("{v:.0}") };
        if self.format.decimal() == ',' { s.replace('.', ",") } else { s }
    }

    fn expected_plate(&self) -> Vec<Option<f64>> {
        let pcols = self.plate_cols();
        let mut out = vec![None; self.plate_len()];
        for r in 0..self.rows {
            for c in 0..self.cols {
                let val = if c == 0 {
                    match self.col0 {
                        Col0Mode::AllBlank | Col0Mode::UniformFlag(_) => None,
                        Col0Mode::Numeric => Some(Self::well_value(r, c, self.add_frac)),
                        Col0Mode::SparseNumeric => self.present[r * self.cols + c].then(|| Self::well_value(r, c, self.add_frac)),
                    }
                } else {
                    self.present[r * self.cols + c].then(|| Self::well_value(r, c, self.add_frac))
                };
                out[r * pcols + c] = val;
            }
        }
        out
    }

    fn render(&self) -> (String, usize) {
        let sep = self.format.sep();
        let mut lines = Vec::with_capacity(self.rows + 1);
        let header_rows = match self.header {
            HeaderMode::None => 0,
            HeaderMode::SequentialAsHeader => {
                let mut row = Vec::new();
                if self.row_label.has_lead_col() {
                    row.push(if self.row_label == RowLabelMode::EmptyWithColHeaders { String::new() } else { String::from("Row") });
                }
                row.extend((1..=self.cols).map(|c| c.to_string()));
                lines.push(row.join(sep));
                1
            }
            HeaderMode::SequentialAsData => {
                let mut row = Vec::new();
                if self.row_label.has_lead_col() {
                    row.push(String::new());
                }
                row.extend((1..=self.cols).map(|c| c.to_string()));
                lines.push(row.join(sep));
                0
            }
            HeaderMode::NamedAsHeader => {
                let mut row = Vec::new();
                if self.row_label.has_lead_col() {
                    row.push(String::from("Row"));
                }
                row.extend((1..=self.cols).map(|c| format!("C{c}")));
                lines.push(row.join(sep));
                1
            }
        };

        for r in 0..self.rows {
            let mut row = Vec::new();
            if let Some(lbl) = self.row_label.label_for(r) {
                row.push(lbl);
            }
            for c in 0..self.cols {
                let cell = if c == 0 {
                    match self.col0 {
                        Col0Mode::AllBlank => String::new(),
                        Col0Mode::UniformFlag(flag) => flag.to_owned(),
                        Col0Mode::Numeric => self.format_num(Self::well_value(r, c, self.add_frac)),
                        Col0Mode::SparseNumeric => {
                            if self.present[r * self.cols + c] {
                                self.format_num(Self::well_value(r, c, self.add_frac))
                            } else {
                                String::new()
                            }
                        }
                    }
                } else if self.present[r * self.cols + c] {
                    self.format_num(Self::well_value(r, c, self.add_frac))
                } else {
                    String::new()
                };
                row.push(cell);
            }
            lines.push(row.join(sep));
        }

        let mut text = lines.join("\n");
        text.push('\n');
        (text, header_rows)
    }

    fn import_state(&self) -> ImportState {
        let (raw_text, header_rows) = self.render();
        ImportState {
            origin_kind: ImportOriginKind::Clipboard,
            file_kind: self.format.file_kind(),
            delimiter: self.format.delimiter(),
            decimal_separator: self.format.decimal(),
            raw_text,
            header_rows,
            has_row_titles: self.row_label.has_row_titles(),
            ..ImportState::default()
        }
    }
}

fn format_well(idx: usize, is_384: bool) -> String {
    let pcols = if is_384 { PLATE_384_COLS } else { PLATE_96_COLS };
    let r = idx / pcols;
    let c = idx % pcols;
    format!("{}{}", char::from(b'A' + u8::try_from(r).unwrap_or(0)), c + 1)
}

fn assert_plate_matches(case: &PlateCase, context: &str) {
    let st = case.import_state();
    let expected = case.expected_plate();
    let exp_384 = case.is_384();

    let (actual, actual_384) = st
        .extract_plate_values_for_editor()
        .unwrap_or_else(|| panic!("{context}: extract_plate_values_for_editor returned None for raw=\n{}", st.raw_text));
    assert_eq!(actual_384, exp_384, "{context}: expected is_384={exp_384}, got {actual_384} (rows={}, cols={})", case.rows, case.cols);
    assert_eq!(actual.len(), expected.len(), "{context}: plate length mismatch");

    let mut mismatches = Vec::new();
    for (idx, (got, want)) in actual.iter().zip(expected.iter()).enumerate() {
        let ok = match (got, want) {
            (None, None) => true,
            (Some(a), Some(b)) => (a - b).abs() < 1e-9,
            _ => false,
        };
        if !ok {
            mismatches.push(format!("{}: got={got:?} want={want:?}", format_well(idx, exp_384)));
            if mismatches.len() >= 6 {
                break;
            }
        }
    }
    assert!(
        mismatches.is_empty(),
        "{context}: well coordinate mismatch ({:?}; row_label={:?}, header={:?}, col0={:?}, fmt={:?}, {}x{}):\nraw:\n{}",
        mismatches,
        case.row_label,
        case.header,
        case.col0,
        case.format,
        case.rows,
        case.cols,
        st.raw_text
    );
}

fn assert_preview_preserves_alignment(case: &PlateCase, context: &str) {
    let st = case.import_state();
    let snap = st.compute_preview();
    assert!(snap.error.is_none(), "{context}: compute_preview returned error: {:?}", snap.error);
    let table = snap.table.unwrap_or_else(|| panic!("{context}: compute_preview returned no table"));
    let expected_cols = case.cols + usize::from(case.row_label.has_lead_col());
    assert_eq!(
        table.total_cols, expected_cols,
        "{context}: preview total_cols={} != expected {} (headers={:?})",
        table.total_cols, expected_cols, table.headers
    );
    assert_eq!(
        table.truncated_cols,
        expected_cols > PREVIEW_MAX_COLS,
        "{context}: preview truncated_cols={} unexpected for expected_cols={expected_cols}",
        table.truncated_cols
    );
    let expected_rows = case.rows + usize::from(case.header == HeaderMode::SequentialAsData);
    assert_eq!(table.total_rows, expected_rows, "{context}: preview total_rows={} != expected {}", table.total_rows, expected_rows);

    let data_offset = usize::from(case.header == HeaderMode::SequentialAsData);
    let col_offset = usize::from(case.row_label.has_lead_col());
    let shown_cols = table.headers.len().min(expected_cols);
    let shown_data_cols = shown_cols.saturating_sub(col_offset);
    let pcols = case.plate_cols();
    let exp_plate = case.expected_plate();

    for r in 0..case.rows {
        let row = &table.rows[r + data_offset];
        if let Some(expected_lbl) = case.row_label.label_for(r) {
            assert_eq!(row[0].trim(), expected_lbl.trim(), "{context}: row {r} label drifted: got {:?} want {:?}", row[0], expected_lbl);
        }
        for c in 0..shown_data_cols {
            let cell_text = row[c + col_offset].trim();
            if let Some(want) = exp_plate[r * pcols + c] {
                let got: f64 =
                    cell_text.parse().unwrap_or_else(|e| panic!("{context}: row {r} col {c} expected {want}, got text {cell_text:?} ({e})"));
                assert!((got - want).abs() < 1e-9, "{context}: preview cell ({r},{c}) got {got} want {want}");
            } else if c == 0 {
                if let Col0Mode::UniformFlag(flag) = case.col0 {
                    assert_eq!(cell_text, flag, "{context}: preview col 0 flag drifted at row {r}");
                } else {
                    assert!(cell_text.is_empty(), "{context}: preview expected blank at ({r},{c}), got {cell_text:?}");
                }
            } else {
                assert!(cell_text.is_empty(), "{context}: preview expected blank at ({r},{c}), got {cell_text:?}");
            }
        }
    }

    if case.header == HeaderMode::SequentialAsHeader {
        let hdr_start = usize::from(case.row_label.has_lead_col());
        for c in 0..shown_data_cols {
            assert_eq!(
                table.headers[hdr_start + c].trim(),
                (c + 1).to_string(),
                "{context}: sequential header shifted at col {c}: {:?}",
                table.headers
            );
        }
    } else if case.header == HeaderMode::NamedAsHeader {
        let hdr_start = usize::from(case.row_label.has_lead_col());
        for c in 0..shown_data_cols {
            assert_eq!(table.headers[hdr_start + c].trim(), format!("C{}", c + 1), "{context}: named header shifted at col {c}: {:?}", table.headers);
        }
    }
}

fn arb_plate_case() -> impl Strategy<Value = PlateCase> {
    let shape = prop_oneof![
        4 => Just((PLATE_96_ROWS, PLATE_96_COLS)),
        3 => Just((PLATE_384_ROWS, PLATE_384_COLS)),
        3 => (2..=PLATE_96_ROWS, 2..=PLATE_96_COLS),
        2 => (9..=PLATE_384_ROWS, 2..=PLATE_384_COLS),
        2 => (2..=PLATE_384_ROWS, 13..=PLATE_384_COLS),
    ];
    let format = prop_oneof![Just(DelimFormat::Csv), Just(DelimFormat::Tsv), Just(DelimFormat::SemicolonComma)];
    let row_label = prop_oneof![
        3 => Just(RowLabelMode::None),
        2 => Just(RowLabelMode::EmptyWithColHeaders),
        2 => Just(RowLabelMode::UpperLetter),
        1 => Just(RowLabelMode::LowerLetter),
        2 => Just(RowLabelMode::Prefixed),
        1 => Just(RowLabelMode::NumericWithRowTitles),
    ];
    let header = prop_oneof![
        2 => Just(HeaderMode::None),
        2 => Just(HeaderMode::SequentialAsHeader),
        2 => Just(HeaderMode::SequentialAsData),
        1 => Just(HeaderMode::NamedAsHeader),
    ];
    let col0 = prop_oneof![
        3 => Just(Col0Mode::AllBlank),
        2 => Just(Col0Mode::UniformFlag("OVRFLW")),
        1 => Just(Col0Mode::UniformFlag("SAT")),
        2 => Just(Col0Mode::Numeric),
        2 => Just(Col0Mode::SparseNumeric),
    ];
    (shape, format, row_label, header, col0, any::<bool>()).prop_flat_map(|((rows, cols), format, raw_label, raw_header, col0, add_frac)| {
        // Keep the case unambiguous:
        // - Empty first column needs a sequential `1..=cols` header so it is distinguishable from
        //   an unlabelled plate whose column 1 happens to be blank.
        // - Without a row-label column, unstripped `1..=N` data headers are only unambiguous on
        //   full-height plates (8 rows + header = 9, or 16 rows + header = 17).
        let needs_seq_header = (raw_label == RowLabelMode::EmptyWithColHeaders
            && !matches!(raw_header, HeaderMode::SequentialAsHeader | HeaderMode::SequentialAsData))
            || (raw_label == RowLabelMode::None
                && raw_header == HeaderMode::SequentialAsData
                && !((rows == PLATE_96_ROWS && cols <= PLATE_96_COLS) || (rows == PLATE_384_ROWS && cols <= PLATE_384_COLS)))
            // Byte-identical to a headerless 8x12 96-well plate with a blank row-label column
            // (`import_state::tests::plate_editor_keeps_wells_in_place_when_plate_column_one_is_blank`).
            || (raw_label == RowLabelMode::None
                && raw_header == HeaderMode::None
                && col0 == Col0Mode::AllBlank
                && rows == PLATE_96_ROWS
                && cols == PLATE_96_COLS + 1);
        let header = if needs_seq_header { HeaderMode::SequentialAsHeader } else { raw_header };
        let len = rows * cols;
        prop::collection::vec(prop::bool::weighted(0.75), len).prop_map(move |mut present| {
            // Ensure at least one numeric well sits strictly after column 1 so blank/flag col 0
            // exercises row-label vs well-column discrimination (`CB-2115`).
            let has_post_col0 = (0..rows).any(|r| (1..cols).any(|c| present[r * cols + c]));
            if !has_post_col0 {
                present[rows / 2 * cols + 1] = true;
            }
            PlateCase { rows, cols, format, row_label: raw_label, header, col0, present, add_frac }
        })
    })
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    #[test]
    fn import_fidelity_guard_plate_random_delimited_plates_preserve_well_coordinates(case in arb_plate_case()) {
        assert_plate_matches(&case, "proptest");
    }

    #[test]
    fn import_fidelity_guard_plate_random_delimited_previews_preserve_alignment(case in arb_plate_case()) {
        assert_preview_preserves_alignment(&case, "proptest-preview");
    }
}

#[test]
fn import_fidelity_guard_plate_reader_flags_and_blank_col1_matrix() {
    let shapes = [(PLATE_96_ROWS, PLATE_96_COLS), (PLATE_384_ROWS, PLATE_384_COLS), (8, 10), (6, 12), (10, 14)];
    let formats = [DelimFormat::Csv, DelimFormat::Tsv, DelimFormat::SemicolonComma];
    let col0_modes = [Col0Mode::AllBlank, Col0Mode::UniformFlag("OVRFLW"), Col0Mode::UniformFlag("ND"), Col0Mode::Numeric];

    for (rows, cols) in shapes {
        for format in formats {
            for col0 in col0_modes {
                for row_label in [
                    RowLabelMode::None,
                    RowLabelMode::UpperLetter,
                    RowLabelMode::LowerLetter,
                    RowLabelMode::Prefixed,
                    RowLabelMode::NumericWithRowTitles,
                ] {
                    let case = PlateCase {
                        rows,
                        cols,
                        format,
                        row_label,
                        header: HeaderMode::None,
                        col0,
                        present: vec![true; rows * cols],
                        add_frac: format == DelimFormat::SemicolonComma,
                    };
                    let ctx = format!("matrix {rows}x{cols} {format:?} {row_label:?} {col0:?}");
                    assert_plate_matches(&case, &ctx);
                }

                // Empty leading column paired with explicit 1..=cols column header (as header and as data).
                for header in [HeaderMode::SequentialAsHeader, HeaderMode::SequentialAsData] {
                    let case = PlateCase {
                        rows,
                        cols,
                        format,
                        row_label: RowLabelMode::EmptyWithColHeaders,
                        header,
                        col0,
                        present: vec![true; rows * cols],
                        add_frac: format == DelimFormat::SemicolonComma,
                    };
                    let ctx = format!("empty-lead {rows}x{cols} {format:?} {header:?} {col0:?}");
                    assert_plate_matches(&case, &ctx);
                }
            }
        }
    }
}

#[test]
fn import_fidelity_guard_plate_preview_preserves_row_titles_with_text_wells() {
    let case = PlateCase {
        rows: PLATE_96_ROWS,
        cols: PLATE_96_COLS,
        format: DelimFormat::Csv,
        row_label: RowLabelMode::NumericWithRowTitles,
        header: HeaderMode::None,
        col0: Col0Mode::UniformFlag("OVRFLW"),
        present: vec![true; PLATE_96_ROWS * PLATE_96_COLS],
        add_frac: false,
    };
    assert_preview_preserves_alignment(&case, "mv-row-titles");
}

#[test]
fn import_fidelity_guard_plate_mixed_reader_flags_keep_unlabelled_wells_in_place() {
    // Unlabelled 8x12 plate with no row-label column and distinct reader messages in column 1:
    // column 1 must stay plate column 1 (None), never stripped as if it were row labels.
    let flags = ["OVRFLW", "SAT", "ND", "LOW", "OVRFLW", "ND", "SAT", "LOW"];
    let mut raw = String::from("1,2,3,4,5,6,7,8,9,10,11,12\n");
    for (r, flag) in flags.iter().enumerate() {
        let mut cells = vec![(*flag).to_owned()];
        cells.extend((1..12).map(|c| ((r + 1) * 100 + c + 1).to_string()));
        raw.push_str(&cells.join(","));
        raw.push('\n');
    }
    let st = ImportState {
        origin_kind: ImportOriginKind::Clipboard,
        file_kind: SpreadsheetFileKind::Csv,
        delimiter: ',',
        raw_text: raw.clone(),
        header_rows: 1,
        has_row_titles: false,
        ..ImportState::default()
    };
    let (vals, is_384) = st.extract_plate_values_for_editor().expect("8x12 plate");
    assert!(!is_384);
    assert_eq!(vals[0], None, "A1 holds OVRFLW and must stay empty (got {:?})\n{raw}", vals[0]);
    assert_eq!(vals[1], Some(102.0), "A2 must stay 102.0, not shift left into A1 (got {:?})\n{raw}", vals[1]);
    assert_eq!(vals[12], None, "B1 holds SAT and must stay empty");
    assert_eq!(vals[13], Some(202.0), "B2 must stay 202.0, not shift left into B1");
}

#[test]
fn import_fidelity_guard_plate_numeric_row_labels_with_row_header_not_shifted() {
    // 96-well plate with explicit `"Row,1,2,...,12"` header (13 columns total) and numeric-like
    // row labels `"1".."8"`: must remain a 96-well plate with well A1 = 101, not be promoted to a
    // 384-well plate with row label "1" placed inside well A1.
    let mut raw = String::from("Row,1,2,3,4,5,6,7,8,9,10,11,12\n");
    for r in 0..PLATE_96_ROWS {
        let mut cells = vec![(r + 1).to_string()];
        cells.extend((0..PLATE_96_COLS).map(|c| ((r + 1) * 100 + c + 1).to_string()));
        raw.push_str(&cells.join(","));
        raw.push('\n');
    }
    let st = ImportState {
        origin_kind: ImportOriginKind::Clipboard,
        file_kind: SpreadsheetFileKind::Csv,
        delimiter: ',',
        raw_text: raw.clone(),
        header_rows: 1,
        has_row_titles: false,
        ..ImportState::default()
    };
    let (vals, is_384) = st.extract_plate_values_for_editor().expect("96-well plate with numeric row labels");
    assert!(!is_384, "13-column plate with Row,1..12 header must remain 96-well, not 384-well\n{raw}");
    assert_eq!(vals[0], Some(101.0), "A1 must be 101.0, not row label 1.0 (got {:?})\n{raw}", vals[0]);
    assert_eq!(vals[12], Some(201.0), "B1 must be 201.0 (got {:?})\n{raw}", vals[12]);
}

#[test]
fn import_fidelity_guard_plate_preview_grid_and_compute_preview_align() {
    // Exercise both `preview_grid(None)` (origin_kind path) and `compute_preview()` (file_kind path)
    // across sparse plates with missing corner wells and interior blank rows.
    let mut rows = Vec::new();
    rows.push(String::from("Row\t1\t2\t3\t4\t5\t6\t7\t8\t9\t10\t11\t12"));
    for r in 0..PLATE_96_ROWS {
        let mut cells = vec![char::from(b'A' + u8::try_from(r).unwrap()).to_string()];
        for c in 0..PLATE_96_COLS {
            if (r == 0 && c == 0) || (r == 7 && c == 11) || (r == 3 && c == 5) {
                cells.push(String::new());
            } else {
                cells.push(format!("{}.5", (r + 1) * 100 + c + 1));
            }
        }
        rows.push(cells.join("\t"));
    }
    let raw = format!("{}\n", rows.join("\n"));
    let st = ImportState {
        origin_kind: ImportOriginKind::Clipboard,
        file_kind: SpreadsheetFileKind::Tsv,
        delimiter: '\t',
        decimal_separator: '.',
        raw_text: raw,
        header_rows: 1,
        has_row_titles: false,
        ..ImportState::default()
    };

    let grid = st.preview_grid(None);
    assert_eq!(grid.len(), 9, "preview_grid must keep header + 8 plate rows");
    assert_eq!(grid[0].len(), 13, "preview_grid header must keep Row + 12 columns");
    assert_eq!(grid[1].len(), 13, "preview_grid row A must keep label + 12 wells");
    assert!(grid[1][1].value.is_empty(), "preview_grid A1 must stay empty");
    assert_eq!(grid[1][2].value.finite_f64(), Some(102.5), "preview_grid A2 must stay 102.5");
    assert!(grid[4][6].value.is_empty(), "preview_grid D6 must stay empty");
    assert!(grid[8][12].value.is_empty(), "preview_grid H12 must stay empty");
    assert_eq!(grid[8][11].value.finite_f64(), Some(811.5), "preview_grid H11 must stay 811.5");

    let snap = st.compute_preview();
    assert!(snap.error.is_none(), "compute_preview error: {:?}", snap.error);
    let table = snap.table.expect("preview table");
    assert_eq!(table.headers, (0..13).map(|i| if i == 0 { String::from("Row") } else { i.to_string() }).collect::<Vec<_>>());
    assert_eq!(table.rows[0][0], "A");
    assert_eq!(table.rows[0][1], "");
    assert_eq!(table.rows[0][2], "102.5");
    assert_eq!(table.rows[7][12], "");
    assert_eq!(table.rows[7][11], "811.5");
}

#[test]
fn import_fidelity_guard_headerless_9x13_blank_col0_not_shifted() {
    let case = PlateCase {
        rows: 9,
        cols: 13,
        format: DelimFormat::Tsv,
        row_label: RowLabelMode::None,
        header: HeaderMode::None,
        col0: Col0Mode::AllBlank,
        present: vec![true; 9 * 13],
        add_frac: false,
    };
    assert_plate_matches(&case, "headerless 9x13 all-blank col0");
    assert_preview_preserves_alignment(&case, "headerless 9x13 all-blank col0");

    let flag_case = PlateCase {
        rows: 2,
        cols: 13,
        format: DelimFormat::Csv,
        row_label: RowLabelMode::None,
        header: HeaderMode::None,
        col0: Col0Mode::UniformFlag("OVRFLW"),
        present: vec![true; 2 * 13],
        add_frac: false,
    };
    assert_plate_matches(&flag_case, "headerless 2x13 uniform OVRFLW col0");
    assert_preview_preserves_alignment(&flag_case, "headerless 2x13 uniform OVRFLW col0");

    let named_8x13_blank = PlateCase {
        rows: 8,
        cols: 13,
        format: DelimFormat::Csv,
        row_label: RowLabelMode::None,
        header: HeaderMode::NamedAsHeader,
        col0: Col0Mode::AllBlank,
        present: vec![true; 8 * 13],
        add_frac: false,
    };
    assert_plate_matches(&named_8x13_blank, "named-header 8x13 all-blank col0");
    assert_preview_preserves_alignment(&named_8x13_blank, "named-header 8x13 all-blank col0");

    let flag_8x13 = PlateCase {
        rows: 8,
        cols: 13,
        format: DelimFormat::Csv,
        row_label: RowLabelMode::None,
        header: HeaderMode::None,
        col0: Col0Mode::UniformFlag("OVRFLW"),
        present: vec![true; 8 * 13],
        add_frac: false,
    };
    assert_plate_matches(&flag_8x13, "headerless 8x13 uniform OVRFLW col0");
    assert_preview_preserves_alignment(&flag_8x13, "headerless 8x13 uniform OVRFLW col0");
}
