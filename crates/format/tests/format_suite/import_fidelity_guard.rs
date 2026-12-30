//! Generative `proptest!` import-fidelity guard across all importers re-exported by `curvebook-format`
//! (CSV/TSV delimited text, `.prism` external archives, `.pzfx` XML, `.xlsx` OOXML, and `.cbplate`).
//!
//! Every test constructs raw serialized payloads directly from generated ground-truth models
//! (never round-tripping through CurveBook's own encoder to derive expected values) and asserts:
//! every cell, error value (upper and lower separately), X/Y placement, header/date text, well
//! coordinate, and exclusion matches ground truth — or an `ImportWarning` names the difference.

use std::collections::BTreeMap;

use curvebook_doc::ImportFilterSpec;
use curvebook_doc::{Cell, CellValue, PlateGeometry, PlateWellRole, SubcolumnMode, TableArchetype, TableKind, XColumnMode};
use curvebook_format::plate::parse_cbplate_json_with_warnings;
use curvebook_format::prism::import_prism_bytes;
use curvebook_format::pzfx::import_pzfx_str;
use curvebook_format::xlsx::import_xlsx_bytes;
use curvebook_format::{
    CsvFilteredImportSpec, CsvOptions, FormatRegistry, ImportOptions, ImportWarning, ImportWarningKind, decode_delimited_text_bytes,
    import_csv_sheets_with_filter, import_csv_to_datasheet, import_csv_to_datasheet_with_x_mode,
};
use proptest::prelude::*;
use serde_json::json;

use crate::common::{ExternalArchiveZipBuilder, build_zip_str_entries};

fn approx_eq(a: f64, b: f64) -> bool {
    if a == b {
        return true;
    }
    let scale = a.abs().max(b.abs()).max(1.0);
    (a - b).abs() <= 1e-9 * scale
}

fn assert_cell_matches(actual: &Cell, expected: &Cell, ctx: &str) -> Result<(), TestCaseError> {
    prop_assert_eq!(actual.excluded, expected.excluded, "{}: exclusion mismatch actual={:?} expected={:?}", ctx, actual, expected);
    match (&actual.value, &expected.value) {
        (CellValue::Empty, CellValue::Empty) => Ok(()),
        (CellValue::Number(a), CellValue::Number(b)) => {
            prop_assert!(approx_eq(*a, *b), "{}: numeric mismatch actual={:?} expected={:?}", ctx, a, b);
            Ok(())
        }
        (CellValue::Text(a), CellValue::Text(b)) => {
            prop_assert_eq!(a.as_str(), b.as_str(), "{}: text mismatch", ctx);
            Ok(())
        }
        other => Err(TestCaseError::fail(format!("{ctx}: cell variant mismatch (actual, expected) = {other:?}"))),
    }
}

fn warn_mentions(warnings: &[ImportWarning], needle: &str) -> bool {
    let n = needle.to_ascii_lowercase();
    warnings.iter().any(|w| w.message.to_ascii_lowercase().contains(&n) || w.source.to_ascii_lowercase().contains(&n))
}

fn warn_has_kind(warnings: &[ImportWarning], kind: ImportWarningKind) -> bool {
    warnings.iter().any(|w| w.kind == kind)
}

fn csv_quote(raw: &str, delim: char, force: bool) -> String {
    if force || raw.contains(delim) || raw.contains('"') || raw.contains('\n') || raw.contains('\r') {
        format!("\"{}\"", raw.replace('"', "\"\""))
    } else {
        raw.to_owned()
    }
}

fn format_grouped_number(val: f64, dec_sep: char, group_sep: Option<char>, decimals: usize) -> String {
    let neg = val < 0.0;
    let abs = val.abs();
    let s = format!("{abs:.decimals$}");
    let (int_part, frac_part) = match s.split_once('.') {
        Some((i, f)) => (i, Some(f)),
        None => (s.as_str(), None),
    };
    let grouped = match group_sep {
        Some(gs) if int_part.len() > 3 => {
            let mut rev = String::with_capacity(int_part.len() + int_part.len() / 3);
            for (idx, ch) in int_part.chars().rev().enumerate() {
                if idx > 0 && idx % 3 == 0 {
                    rev.push(gs);
                }
                rev.push(ch);
            }
            rev.chars().rev().collect::<String>()
        }
        _ => int_part.to_owned(),
    };
    let mut out = String::new();
    if neg {
        out.push('-');
    }
    out.push_str(&grouped);
    if let Some(f) = frac_part
        && decimals > 0
    {
        out.push(dec_sep);
        out.push_str(f);
    }
    out
}

fn xml_escape(raw: &str) -> String {
    raw.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

fn arb_safe_label() -> impl Strategy<Value = String> {
    "[A-Za-z][A-Za-z0-9_]{2,8}".prop_filter("avoid missing sentinels", |s| {
        !matches!(s.to_ascii_lowercase().as_str(), "na" | "nan" | "null" | "inf" | "nd" | "none" | "missing" | "true" | "false")
    })
}

#[derive(Debug, Clone)]
enum GenCell {
    Empty,
    Num { value: f64, decimals: usize, scientific: bool, excluded: bool },
    Text(String),
}

impl GenCell {
    fn expected_cell(&self) -> Cell {
        match self {
            Self::Empty => Cell::empty(),
            Self::Num { value, excluded: true, .. } => Cell::excluded_number(*value),
            Self::Num { value, excluded: false, .. } => Cell::number(*value),
            Self::Text(s) => Cell::text(s.clone()),
        }
    }

    fn format_csv(&self, dec_sep: char, group_sep: Option<char>) -> String {
        match self {
            Self::Empty => String::new(),
            Self::Text(s) => s.clone(),
            Self::Num { value, decimals, scientific, excluded } => {
                let mut tok = if *scientific {
                    let s = format!("{value:.2e}");
                    if dec_sep == ',' { s.replace('.', ",") } else { s }
                } else {
                    format_grouped_number(*value, dec_sep, group_sep, *decimals)
                };
                if *excluded {
                    tok.push('*');
                }
                tok
            }
        }
    }
}

fn arb_gen_cell(allow_text: bool, allow_excluded: bool) -> BoxedStrategy<GenCell> {
    let num = prop_oneof![
        (-500_000_i64..500_000_i64, 0usize..=2usize, any::<bool>()).prop_map(move |(raw, dec, excl)| {
            let divisor = 10_f64.powi(i32::try_from(dec).unwrap_or(0));
            let val = (raw as f64) / divisor;
            let val = if val == 0.0 { 0.0 } else { val };
            GenCell::Num { value: val, decimals: dec, scientific: false, excluded: allow_excluded && excl }
        }),
        (-200_i64..200_i64, -5_i32..=5_i32, any::<bool>()).prop_map(move |(mant, exp, excl)| {
            let base = if mant == 0 { 1.5 } else { (mant as f64) / 10.0 };
            let val = format!("{base:.2e}").parse::<f64>().unwrap_or(base) * 10_f64.powi(exp);
            let rounded = format!("{val:.2e}").parse::<f64>().unwrap_or(val);
            GenCell::Num { value: rounded, decimals: 2, scientific: true, excluded: allow_excluded && excl }
        }),
    ];
    if allow_text {
        prop_oneof![
            1 => Just(GenCell::Empty),
            6 => num,
            2 => arb_safe_label().prop_map(GenCell::Text),
        ]
        .boxed()
    } else {
        prop_oneof![
            1 => Just(GenCell::Empty),
            7 => num,
        ]
        .boxed()
    }
}

fn arb_iso_date() -> impl Strategy<Value = String> {
    (2018_u32..=2027_u32, 1_u32..=12_u32, 1_u32..=28_u32).prop_map(|(y, m, d)| format!("{y:04}-{m:02}-{d:02}"))
}

fn arb_hms() -> impl Strategy<Value = (String, f64)> {
    (0_u32..=48_u32, 0_u32..=59_u32, 0_u32..=59_u32).prop_map(|(h, m, s)| {
        let hours = f64::from(h) + f64::from(m) / 60.0 + f64::from(s) / 3600.0;
        (format!("{h:02}:{m:02}:{s:02}"), hours)
    })
}

fn build_xlsx_bytes(sheet_name: &str, shared_strings: &[String], rows_xml: &str) -> Vec<u8> {
    let rels = r#"<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="xl/workbook.xml"/></Relationships>"#;
    let wb = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?><workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheets><sheet name="{}" sheetId="1" r:id="rId1"/></sheets></workbook>"#,
        xml_escape(sheet_name)
    );
    let wb_rels = if shared_strings.is_empty() {
        r#"<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/></Relationships>"#
    } else {
        r#"<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/><Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/sharedStrings" Target="sharedStrings.xml"/></Relationships>"#
    };
    let sheet = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData>{rows_xml}</sheetData></worksheet>"#
    );
    if shared_strings.is_empty() {
        build_zip_str_entries(&[
            ("_rels/.rels", rels),
            ("xl/workbook.xml", &wb),
            ("xl/_rels/workbook.xml.rels", wb_rels),
            ("xl/worksheets/sheet1.xml", &sheet),
        ])
    } else {
        let mut sst =
            String::from(r#"<?xml version="1.0" encoding="UTF-8"?><sst xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">"#);
        for si in shared_strings {
            sst.push_str("<si>");
            sst.push_str(si);
            sst.push_str("</si>");
        }
        sst.push_str("</sst>");
        build_zip_str_entries(&[
            ("_rels/.rels", rels),
            ("xl/workbook.xml", &wb),
            ("xl/_rels/workbook.xml.rels", wb_rels),
            ("xl/worksheets/sheet1.xml", &sheet),
            ("xl/sharedStrings.xml", &sst),
        ])
    }
}

fn encode_utf16(text: &str, big_endian: bool) -> Vec<u8> {
    let mut out = Vec::with_capacity(2 + text.len() * 2);
    out.extend_from_slice(if big_endian { &[0xFE, 0xFF] } else { &[0xFF, 0xFE] });
    for unit in text.encode_utf16() {
        out.extend_from_slice(&if big_endian { unit.to_be_bytes() } else { unit.to_le_bytes() });
    }
    out
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    #[test]
    fn import_fidelity_guard_csv_locale_and_thousands(
        cols in 2usize..=4usize,
        rows in 3usize..=7usize,
        use_euro in any::<bool>(),
        use_tsv in any::<bool>(),
        group_style in 0u8..=4u8, // 0=none, 1=locale, 2=space, 3=nbsp, 4=narrow_nbsp
        bom_mode in 0u8..=3u8,    // 0=utf8, 1=utf8_bom, 2=utf16le, 3=utf16be
        use_crlf in any::<bool>(),
        use_sep_directive in any::<bool>(),
        has_row_titles in any::<bool>(),
        seed_cells in prop::collection::vec(prop::collection::vec(arb_gen_cell(true, true), 7), 4),
    ) {
        let dec_sep = if use_euro { ',' } else { '.' };
        let delim = if use_tsv { '\t' } else if use_euro { ';' } else { ',' };
        let locale_group = if use_euro { '.' } else { ',' };
        let group_sep = match group_style {
            0 => None,
            1 => Some(locale_group),
            2 => Some(' '),
            3 => Some('\u{00A0}'),
            _ => Some('\u{202F}'),
        };

        let mut lines = Vec::with_capacity(rows + 2);
        if use_sep_directive && !use_tsv {
            lines.push(format!("sep={delim}"));
        }
        let mut header: Vec<String> = Vec::new();
        if has_row_titles {
            header.push(String::from("RowID"));
        }
        for c in 0..cols {
            header.push(format!("G{c}"));
        }
        lines.push(header.join(&delim.to_string()));

        let mut row_fields: Vec<Vec<String>> = (0..rows).map(|r| if has_row_titles { vec![format!("R{r}")] } else { Vec::new() }).collect();
        for col_cells in seed_cells.iter().take(cols) {
            for (fields, seed_cell) in row_fields.iter_mut().zip(col_cells) {
                let raw = seed_cell.format_csv(dec_sep, group_sep);
                // Force-quote only when comma is both delimiter and grouping char or decimal separator.
                let needs_quote = raw.contains(delim);
                fields.push(csv_quote(&raw, delim, needs_quote));
            }
        }
        for fields in row_fields {
            lines.push(fields.join(&delim.to_string()));
        }
        // Guarantee at least one unambiguous decimal token matching the locale so auto-detection
        // has firm evidence when verifying explicit options.
        let line_sep = if use_crlf { "\r\n" } else { "\n" };
        let text = lines.join(line_sep);
        let raw_bytes = match bom_mode {
            0 => text.as_bytes().to_vec(),
            1 => {
                let mut b = vec![0xEF, 0xBB, 0xBF];
                b.extend_from_slice(text.as_bytes());
                b
            }
            2 => encode_utf16(&text, false),
            _ => encode_utf16(&text, true),
        };
        let decoded = decode_delimited_text_bytes(&raw_bytes, "csv").unwrap();
        prop_assert_eq!(&decoded, &text, "encoding round-trip changed text (bom_mode={})", bom_mode);

        let explicit_opts = CsvOptions {
            delimiter: delim,
            decimal_separator: dec_sep,
            thousands_separator: group_sep,
            header_rows: 1,
            has_row_titles,
            parse_asterisk_exclusions: true,
            ..CsvOptions::csv()
        };
        let sheet = import_csv_to_datasheet("guard-csv", "GuardCSV", &decoded, TableKind::Column, SubcolumnMode::Single, &explicit_opts)
            .map_err(|e| TestCaseError::fail(format!("csv import failed: {e}")))?;
        let TableArchetype::Column(col_tbl) = &sheet.archetype else {
            return Err(TestCaseError::fail("expected ColumnTable"));
        };
        prop_assert_eq!(col_tbl.data_sets.len(), cols);
        prop_assert_eq!(col_tbl.row_count(), rows);
        for c in 0..cols {
            let exp_title = format!("G{c}");
            prop_assert_eq!(col_tbl.data_sets[c].title.as_str(), exp_title.as_str());
            for (r, seed_cell) in seed_cells[c].iter().enumerate().take(rows) {
                let actual = col_tbl.data_sets[c].cell(r, 0).cloned().unwrap_or_else(Cell::empty);
                let expected = seed_cell.expected_cell();
                assert_cell_matches(
                    &actual,
                    &expected,
                    &format!("csv explicit (r={r}, c={c}, euro={use_euro}, tsv={use_tsv}, group={group_style:?})"),
                )?;
            }
        }
        if has_row_titles {
            for r in 0..rows {
                let exp_rt = format!("R{r}");
                prop_assert_eq!(col_tbl.row_titles.get(r).map(String::as_str), Some(exp_rt.as_str()));
            }
        }
    }

    #[test]
    fn import_fidelity_guard_csv_xy_subcolumns_and_error_bars(
        x_mode_kind in 0u8..=4u8, // 0=Single, 1=MeanSdN, 2=MeanLowHigh, 3=UpperLowerLimits, 4=RawReplicates(2)
        y_mode_kind in 0u8..=4u8, // 0=Single, 1=MeanSdN, 2=MeanSemN, 3=MeanLowHigh, 4=UpperLowerLimits
        y_count in 1usize..=2usize,
        rows in 2usize..=5usize,
        has_row_titles in any::<bool>(),
        headerless in any::<bool>(),
        use_euro in any::<bool>(),
        x_nums in prop::collection::vec(prop::collection::vec((-500_i32..500_i32, any::<bool>()), 3), 5),
        y_nums in prop::collection::vec(prop::collection::vec(prop::collection::vec((-500_i32..500_i32, any::<bool>()), 3), 5), 2),
    ) {
        let x_mode = match x_mode_kind {
            0 => SubcolumnMode::Single,
            1 => SubcolumnMode::MeanSdN,
            2 => SubcolumnMode::MeanLowHigh,
            3 => SubcolumnMode::UpperLowerLimits,
            _ => SubcolumnMode::RawReplicates(2),
        };
        let y_mode = match y_mode_kind {
            0 => SubcolumnMode::Single,
            1 => SubcolumnMode::MeanSdN,
            2 => SubcolumnMode::MeanSemN,
            3 => SubcolumnMode::MeanLowHigh,
            _ => SubcolumnMode::UpperLowerLimits,
        };
        let dec_sep = if use_euro { ',' } else { '.' };
        let delim = if use_euro { ';' } else { ',' };
        let x_subs = x_mode.subcolumn_count();
        let y_subs = y_mode.subcolumn_count();

        let sub_suffix = |m: SubcolumnMode, s: usize| -> &'static str {
            match (m, s) {
                (SubcolumnMode::MeanSdN, 0) | (SubcolumnMode::MeanSemN, 0) | (SubcolumnMode::MeanLowHigh, 0) | (SubcolumnMode::UpperLowerLimits, 0) => "Mean",
                (SubcolumnMode::MeanSdN, 1) => "SD",
                (SubcolumnMode::MeanSemN, 1) => "SEM",
                (SubcolumnMode::MeanSdN, 2) | (SubcolumnMode::MeanSemN, 2) => "N",
                (SubcolumnMode::MeanLowHigh, 1) => "-Error",
                (SubcolumnMode::MeanLowHigh, 2) => "+Error",
                (SubcolumnMode::UpperLowerLimits, 1) => "Lower",
                (SubcolumnMode::UpperLowerLimits, 2) => "Upper",
                _ => "",
            }
        };

        let mut lines = Vec::new();
        if !headerless {
            let mut hdr = Vec::new();
            if has_row_titles {
                hdr.push(String::from("Row"));
            }
            match x_mode {
                SubcolumnMode::Single => hdr.push(String::from("Dose")),
                SubcolumnMode::RawReplicates(n) => {
                    for s in 0..n {
                        hdr.push(format!("Dose:{}", s + 1));
                    }
                }
                _ => {
                    for s in 0..x_subs {
                        hdr.push(format!("Dose:{}", sub_suffix(x_mode, s)));
                    }
                }
            }
            for yc in 0..y_count {
                match y_mode {
                    SubcolumnMode::Single => hdr.push(format!("Resp{yc}")),
                    _ => {
                        for s in 0..y_subs {
                            hdr.push(format!("Resp{yc}:{}", sub_suffix(y_mode, s)));
                        }
                    }
                }
            }
            lines.push(hdr.join(&delim.to_string()));
        }

        let fmt_val = |raw: i32, excl: bool| -> (String, Cell) {
            let v = f64::from(raw) / 10.0;
            let mut tok = format!("{v:.1}");
            if dec_sep == ',' {
                tok = tok.replace('.', ",");
            }
            if excl {
                tok.push('*');
            }
            let cell = if excl { Cell::excluded_number(v) } else { Cell::number(v) };
            (tok, cell)
        };

        let mut exp_x: Vec<Vec<Cell>> = Vec::with_capacity(rows);
        let mut exp_y: Vec<Vec<Vec<Cell>>> = vec![vec![Vec::with_capacity(y_subs); rows]; y_count];

        for r in 0..rows {
            let mut fields = Vec::new();
            if has_row_titles {
                fields.push(format!("Row{r}"));
            }
            let mut x_row = Vec::with_capacity(x_subs);
            for &(v, ex) in x_nums[r].iter().take(x_subs) {
                let (tok, cell) = fmt_val(v, ex);
                fields.push(tok);
                x_row.push(cell);
            }
            exp_x.push(x_row);
            for yc in 0..y_count {
                for &(v, ex) in y_nums[yc][r].iter().take(y_subs) {
                    let (tok, cell) = fmt_val(v, ex);
                    fields.push(tok);
                    exp_y[yc][r].push(cell);
                }
            }
            lines.push(fields.join(&delim.to_string()));
        }

        let text = lines.join("\n");
        let opts = CsvOptions {
            delimiter: delim,
            decimal_separator: dec_sep,
            thousands_separator: None,
            header_rows: usize::from(!headerless),
            has_row_titles,
            parse_asterisk_exclusions: true,
            ..CsvOptions::csv()
        };
        let sheet = if headerless {
            import_csv_to_datasheet_with_x_mode("xy", "XY", &text, TableKind::Xy, y_mode, Some(x_mode), &opts)
        } else {
            import_csv_to_datasheet("xy", "XY", &text, TableKind::Xy, y_mode, &opts)
        }
        .map_err(|e| TestCaseError::fail(format!("xy csv import failed: {e}")))?;

        let TableArchetype::Xy(xy) = &sheet.archetype else {
            return Err(TestCaseError::fail("expected XyTable"));
        };
        prop_assert_eq!(xy.y_subcolumn_mode, y_mode, "Y subcolumn mode changed");
        prop_assert_eq!(xy.data_sets.len(), y_count, "Y dataset count shifted (X leaked into Y?)");
        prop_assert_eq!(xy.row_count(), rows);
        for r in 0..rows {
            for (s, exp_cell) in exp_x[r].iter().enumerate().take(x_subs) {
                let actual = xy.x_cells.get(r).and_then(|row| row.get(s)).cloned().unwrap_or_else(Cell::empty);
                assert_cell_matches(&actual, exp_cell, &format!("xy X(r={r}, s={s}, x_mode={x_mode:?}, headerless={headerless})"))?;
            }
            for yc in 0..y_count {
                for (s, exp_cell) in exp_y[yc][r].iter().enumerate().take(y_subs) {
                    let actual = xy.data_sets[yc].cell(r, s).cloned().unwrap_or_else(Cell::empty);
                    assert_cell_matches(&actual, exp_cell, &format!("xy Y(c={yc}, r={r}, s={s}, y_mode={y_mode:?})"))?;
                }
            }
        }
    }

    #[test]
    fn import_fidelity_guard_csv_filtered_decimal_comma_conflict(
        vals in prop::collection::vec((1_i32..99_i32, 1_i32..9_i32), 2..=6),
    ) {
        let mut lines = vec![String::from("A,B")];
        for &(i, f) in &vals {
            lines.push(format!("{i},{f},{},{}", i + 1, (f % 8) + 1));
        }
        let text = lines.join("\n");
        let opts = CsvOptions {
            delimiter: ',',
            decimal_separator: ',',
            header_rows: 1,
            ..CsvOptions::csv()
        };
        let filter = ImportFilterSpec::default();
        let spec = CsvFilteredImportSpec {
            target_kind: TableKind::Column,
            subcolumn_mode: SubcolumnMode::Single,
            opts: &opts,
            filter: &filter,
            split_by_column: None,
            extract_preamble_info: false,
        };
        let res = import_csv_sheets_with_filter("conflict", "Conflict", &text, &spec)
            .map_err(|e| TestCaseError::fail(format!("csv conflict import failed: {e}")))?;
        let TableArchetype::Column(tbl) = &res.sheets[0].archetype else {
            return Err(TestCaseError::fail("expected ColumnTable"));
        };
        if tbl.data_sets.len() != 2 {
            prop_assert!(
                warn_mentions(&res.warnings, "decimal separator") && warn_mentions(&res.warnings, "delimiter"),
                "comma delimiter + decimal comma split {} columns with no warning: {:?}",
                tbl.data_sets.len(),
                res.warnings
            );
        }

        // With `;` or `\t` present alongside decimal-comma numbers, detect_delimiter_for_decimal must not pick `,`.
        let semi = format!("A;B\n{}", vals.iter().map(|&(i, f)| format!("{i},{f};{},{}", i + 1, f)).collect::<Vec<_>>().join("\n"));
        prop_assert_eq!(CsvOptions::detect_delimiter_for_decimal(&semi, ','), ';');
        let tab = format!("A\tB\n{}", vals.iter().map(|&(i, f)| format!("{i},{f}\t{},{}", i + 1, f)).collect::<Vec<_>>().join("\n"));
        prop_assert_eq!(CsvOptions::detect_delimiter_for_decimal(&tab, ','), '\t');
    }

    #[test]
    fn import_fidelity_guard_prism_xy_errors_dates_and_exclusions(
        x_kind in 0u8..=6u8, // 0=y_single, 1=y_sd, 2=y_se, 3=date, 4=date_se, 5=timespan, 6=series
        y_kind in 0u8..=4u8, // 0=y_single, 1=y_sd_n, 2=y_se_n, 3=y_high_low, 4=y_plus_minus(2col)
        has_rt in any::<bool>(),
        missing_x_json in any::<bool>(),
        rows in 2usize..=5usize,
        x_nums in prop::collection::vec((-1000_i32..1000_i32, any::<bool>()), 5),
        x_errs in prop::collection::vec((1_i32..100_i32, any::<bool>()), 5),
        start_dates in prop::collection::vec(arb_iso_date(), 5),
        end_dates in prop::collection::vec(arb_iso_date(), 5),
        hms_vals in prop::collection::vec(arb_hms(), 5),
        y_triples in prop::collection::vec(prop::collection::vec((-500_i32..500_i32, any::<bool>()), 3), 5),
        use_na_text in any::<bool>(),
    ) {
        let (x_fmt, _x_cols, x_rep_types): (&str, usize, Vec<&str>) = match x_kind {
            0 => ("y_single", 1, vec!["real"]),
            1 => ("y_sd", 2, vec!["real", "real"]),
            2 => ("y_se", 2, vec!["real", "real"]),
            3 => ("date", 1, vec!["date"]),
            4 => ("date_se", 2, vec!["date", "date"]),
            5 => ("timespan", 1, vec!["timespan"]),
            _ => ("series", 0, vec!["real"]),
        };
        let (y_fmt, y_csv_cols, expected_mode): (&str, usize, SubcolumnMode) = match y_kind {
            0 => ("y_single", 1, SubcolumnMode::Single),
            1 => ("y_sd_n", 3, SubcolumnMode::MeanSdN),
            2 => ("y_se_n", 3, SubcolumnMode::MeanSemN),
            3 => ("y_high_low", 3, SubcolumnMode::MeanLowHigh),
            _ => ("y_plus_minus", 2, SubcolumnMode::MeanLowHigh),
        };

        let mut csv_lines = Vec::with_capacity(rows);
        let mut exp_x0: Vec<Cell> = Vec::with_capacity(rows);
        let mut exp_x1: Vec<Cell> = Vec::with_capacity(rows);
        let mut exp_y: Vec<Vec<Cell>> = Vec::with_capacity(rows);
        let mut x_excl_0: Vec<usize> = Vec::new();
        let mut x_excl_1: Vec<usize> = Vec::new();
        let mut y_excl: Vec<Vec<usize>> = vec![Vec::new(); y_csv_cols];

        for r in 0..rows {
            let mut fields = Vec::new();
            if has_rt {
                fields.push(format!("S{r}"));
            }
            match x_kind {
                0 => {
                    let v = f64::from(x_nums[r].0) / 10.0;
                    fields.push(format!("{v:.1}"));
                    if x_nums[r].1 {
                        x_excl_0.push(r);
                    }
                    exp_x0.push(Cell { value: CellValue::Number(v), excluded: x_nums[r].1 });
                }
                1 | 2 => {
                    let v = f64::from(x_nums[r].0) / 10.0;
                    let e = f64::from(x_errs[r].0) / 10.0;
                    fields.push(format!("{v:.1}"));
                    fields.push(format!("{e:.1}"));
                    if x_nums[r].1 {
                        x_excl_0.push(r);
                    }
                    if x_errs[r].1 {
                        x_excl_1.push(r);
                    }
                    exp_x0.push(Cell { value: CellValue::Number(v), excluded: x_nums[r].1 });
                    exp_x1.push(Cell { value: CellValue::Number(e), excluded: x_errs[r].1 });
                }
                3 => {
                    fields.push(start_dates[r].clone());
                    if x_nums[r].1 {
                        x_excl_0.push(r);
                    }
                    exp_x0.push(Cell { value: CellValue::Text(start_dates[r].clone()), excluded: x_nums[r].1 });
                }
                4 => {
                    fields.push(start_dates[r].clone());
                    fields.push(end_dates[r].clone());
                    if x_nums[r].1 {
                        x_excl_0.push(r);
                    }
                    if x_errs[r].1 {
                        x_excl_1.push(r);
                    }
                    exp_x0.push(Cell { value: CellValue::Text(start_dates[r].clone()), excluded: x_nums[r].1 });
                    exp_x1.push(Cell { value: CellValue::Text(end_dates[r].clone()), excluded: x_errs[r].1 });
                }
                5 => {
                    fields.push(hms_vals[r].0.clone());
                    if x_nums[r].1 {
                        x_excl_0.push(r);
                    }
                    exp_x0.push(Cell { value: CellValue::Number(hms_vals[r].1), excluded: x_nums[r].1 });
                }
                _ => {
                    let v = 0.5 + (r as f64) * 2.0;
                    if x_nums[r].1 {
                        x_excl_0.push(r);
                    }
                    exp_x0.push(Cell { value: CellValue::Number(v), excluded: x_nums[r].1 });
                }
            }

            let mut raw_y_cells = Vec::with_capacity(y_csv_cols);
            for s in 0..y_csv_cols {
                if use_na_text && r == 0 && s == 0 && y_kind == 0 {
                    fields.push(String::from("NA"));
                    raw_y_cells.push(Cell::text("NA"));
                } else {
                    let (raw_i, excl) = y_triples[r][s];
                    let v = f64::from(raw_i) / 10.0;
                    fields.push(format!("{v:.1}"));
                    if excl {
                        y_excl[s].push(r);
                    }
                    raw_y_cells.push(Cell { value: CellValue::Number(v), excluded: excl });
                }
            }
            // Ground-truth CurveBook mapping:
            // - y_high_low raw CSV order is [Mean, +UpperErr, -LowerErr] -> CurveBook [Mean, -LowerErr, +UpperErr]
            // - y_plus_minus (2-col) raw CSV order is [Mean, +-Err] -> CurveBook [Mean, +-Err, +-Err]
            let mapped_y = match y_kind {
                3 => vec![raw_y_cells[0].clone(), raw_y_cells[2].clone(), raw_y_cells[1].clone()],
                4 => vec![raw_y_cells[0].clone(), raw_y_cells[1].clone(), raw_y_cells[1].clone()],
                _ => raw_y_cells,
            };
            exp_y.push(mapped_y);
            csv_lines.push(fields.join(","));
        }

        let csv_body = format!("{}\n", csv_lines.join("\n"));
        let mut table_json = json!({
            "uid": "t-1",
            "format": "xy",
            "dataFormat": y_fmt,
            "xDataSet": "ds-x",
            "xDataSetFormat": x_fmt,
            "dataSets": ["ds-y"]
        });
        if has_rt {
            table_json["rowTitlesDataSet"] = json!("ds-rt");
        }
        let mut builder = ExternalArchiveZipBuilder::new("GuardArchive")
            .data_sheet_custom(
                "d-1",
                json!({
                    "uid": "d-1",
                    "title": "Experiment",
                    "table": table_json
                }),
                Some(("t-1", csv_body.as_bytes())),
            );
        if has_rt {
            builder = builder.json_entry("data/sets/ds-rt.json", json!({ "title": "RowID", "replicates": [{ "valueType": "text" }] }));
        }
        if !missing_x_json {
            let mut reps = Vec::new();
            for (s, vt) in x_rep_types.iter().enumerate() {
                let excl_list = if s == 0 { &x_excl_0 } else { &x_excl_1 };
                let mut rep = json!({ "valueType": vt });
                if !excl_list.is_empty() {
                    let rows_spec = excl_list.iter().map(usize::to_string).collect::<Vec<_>>().join(",");
                    rep["cellAttributes"] = json!([{ "rows": rows_spec, "attributes": ["EXCLUDED"] }]);
                }
                if x_kind == 6 {
                    rep["startValue"] = json!(0.5);
                    rep["interval"] = json!(2.0);
                }
                reps.push(rep);
            }
            let x_title = if x_kind == 5 { "Elapsed" } else { "XCol" };
            builder = builder.json_entry("data/sets/ds-x.json", json!({ "title": x_title, "replicates": reps }));
        }
        let y_reps: Vec<_> = (0..y_csv_cols)
            .map(|s| {
                let mut rep = json!({ "valueType": "real" });
                if !y_excl[s].is_empty() {
                    let rows_spec = y_excl[s].iter().map(usize::to_string).collect::<Vec<_>>().join(",");
                    rep["cellAttributes"] = json!([{ "rows": rows_spec, "attributes": ["EXCLUDED"] }]);
                }
                rep
            })
            .collect();
        builder = builder.json_entry("data/sets/ds-y.json", json!({ "title": "YCol", "replicates": y_reps }));
        let zip = builder.build();

        let rep = import_prism_bytes(&zip).map_err(|e| TestCaseError::fail(format!("prism import failed: {e}")))?;
        prop_assert_eq!(rep.document.data_sheets.len(), 1);
        let ds = &rep.document.data_sheets[0];
        let TableArchetype::Xy(xy) = &ds.archetype else {
            return Err(TestCaseError::fail("expected XY table"));
        };
        prop_assert_eq!(xy.y_subcolumn_mode, expected_mode);
        prop_assert_eq!(xy.data_sets.len(), 1, "Y dataset count wrong (X leaked into Y?)");
        prop_assert_eq!(xy.row_count(), rows);

        // Verify Y cells (including separate lower & upper errors on y_high_low!)
        for (r, exp_row) in exp_y.iter().enumerate().take(rows) {
            for (s, exp_cell) in exp_row.iter().enumerate().take(expected_mode.subcolumn_count()) {
                let actual = xy.data_sets[0].cell(r, s).cloned().unwrap_or_else(Cell::empty);
                assert_cell_matches(
                    &actual,
                    exp_cell,
                    &format!(".prism Y(r={r}, s={s}, x_fmt={x_fmt}, y_fmt={y_fmt}, missing_x={missing_x_json})"),
                )?;
            }
        }

        // Verify row titles when present
        if has_rt {
            for r in 0..rows {
                let exp_rt = format!("S{r}");
                prop_assert_eq!(xy.row_titles.get(r).map(String::as_str), Some(exp_rt.as_str()));
            }
        }

        // Verify X cells & date_se end dates (CB-2038) & missing X warnings (CB-2039)
        if missing_x_json {
            prop_assert!(
                warn_mentions(&rep.warnings, "ds-x"),
                "missing X dataset file must warn naming ds-x: {:?}",
                rep.warnings
            );
            if x_kind == 6 {
                for r in 0..rows {
                    let xcell = xy.x_cells.get(r).and_then(|row| row.first()).cloned().unwrap_or_else(Cell::empty);
                    prop_assert!(xcell.is_empty(), "missing series X must stay blank, got {xcell:?}");
                }
            }
        } else {
            for r in 0..rows {
                let x0 = xy.x_cells.get(r).and_then(|row| row.first()).cloned().unwrap_or_else(Cell::empty);
                if x_kind == 6 {
                    let expected_x = 0.5 + (r as f64) * 2.0;
                    prop_assert!(
                        matches!(
                            xy.x_mode,
                            XColumnMode::GeneratedSequence { start, step, .. } if approx_eq(start, 0.5) && approx_eq(step, 2.0)
                        ),
                        "series X must keep GeneratedSequence(start=0.5, step=2.0), got {:?}",
                        xy.x_mode
                    );
                    prop_assert_eq!(x0.excluded, exp_x0[r].excluded, "series X({}) exclusion mismatch", r);
                    if exp_x0[r].excluded {
                        prop_assert_eq!(xy.x_value_at(r), None, "excluded series X({}) must return None from x_value_at", r);
                    } else {
                        let actual_x = xy.x_value_at(r).ok_or_else(|| TestCaseError::fail(format!("series X value missing at row {r}")))?;
                        prop_assert!(approx_eq(actual_x, expected_x), "series X({}) mismatch: actual={} expected={}", r, actual_x, expected_x);
                    }
                } else {
                    assert_cell_matches(&x0, &exp_x0[r], &format!(".prism X0(r={r}, x_fmt={x_fmt})"))?;
                    if matches!(x_kind, 1 | 2) {
                        let x1 = xy.x_cells.get(r).and_then(|row| row.get(1)).cloned().unwrap_or_else(Cell::empty);
                        assert_cell_matches(&x1, &exp_x1[r], &format!(".prism X1(r={r}, x_fmt={x_fmt})"))?;
                    }
                }
            }
            if x_kind == 4 {
                let fm = ds.format_metadata.as_ref().ok_or_else(|| TestCaseError::fail("date_se lost format_metadata (CB-2038)"))?;
                prop_assert_eq!(fm.x_error_cells.len(), rows, "date_se end-date count mismatch (CB-2038)");
                for r in 0..rows {
                    assert_cell_matches(&fm.x_error_cells[r], &exp_x1[r], &format!(".prism date_se end_date(r={r})"))?;
                }
                prop_assert!(
                    warn_mentions(&rep.warnings, "date_se"),
                    "date_se must warn that X error/end dates are not analyzed/plotted: {:?}",
                    rep.warnings
                );
            }
            if x_kind == 5 {
                let XColumnMode::DateOrElapsedTime { unit_label } = &xy.x_mode else {
                    return Err(TestCaseError::fail(format!("expected DateOrElapsedTime for timespan, got {:?}", xy.x_mode)));
                };
                prop_assert_eq!(unit_label.as_str(), "Hours");
            }
        }

        // FormatRegistry must preserve the exact document and warnings.
        let reg = FormatRegistry::default_registry();
        let warned = reg.import_document_bytes(curvebook_format::registry::DESC_PRISM.id, &zip, &ImportOptions::default()).unwrap();
        let (reg_doc, reg_warnings) = warned.into_parts();
        prop_assert_eq!(&reg_doc.data_sheets, &rep.document.data_sheets);
        prop_assert_eq!(reg_warnings.len(), rep.warnings.len());
    }

    #[test]
    fn import_fidelity_guard_pzfx_thousands_superscripts_errors_and_dates(
        grouped_thousands in 1_000_i64..999_999_i64,
        plain_int in 1_i64..99_i64,
        use_series_only in any::<bool>(),
        use_euro in any::<bool>(),
        sup_base in 1_u32..50_u32,
        sup_exp in 0_u32..9_u32,
        use_sub in any::<bool>(),
        mid_val in 10_i32..200_i32,
        lo_offset in 1_i32..20_i32,
        hi_offset in 21_i32..45_i32,
        inline_lower_first in any::<bool>(),
        excl_y in any::<bool>(),
        excl_end_date in any::<bool>(),
        start_date in arb_iso_date(),
        end_date in arb_iso_date(),
        y_format_kind in 0u8..=1u8, // 0=upper-lower-limits, 1=low-high
    ) {
        // 1. Grouped thousands (CB-2037)
        // - For comma-grouped tokens (`51,024` beside integer `7`), `.pzfx` must preserve thousands OR warn.
        // - For dot-grouped euro tokens (`10.000` beside decimal-comma `2,5`), `.pzfx` must read thousands AND warn.
        let gs = if use_euro { '.' } else { ',' };
        let grouped_str = format_grouped_number(grouped_thousands as f64, if use_euro { ',' } else { '.' }, Some(gs), 0);
        let neighbor = if use_euro { String::from("2,5") } else { plain_int.to_string() };
        let x_attr = if use_series_only { r#"XFormat="series" StartAt="0.5" Interval="1""# } else { r#"XFormat="none""# };
        let x_col = if use_series_only { r#"<XColumn Subcolumns="1"><Title>X</Title></XColumn>"# } else { "" };
        let tok_xml = format!(
            r#"<?xml version="1.0" encoding="UTF-8"?><PrismFile PrismXMLVersion="5.00"><TableSequence/><Table ID="T1" TableType="XY" {x_attr}><Title>Thousands</Title>{x_col}<YColumn Subcolumns="1"><Title>A</Title><Subcolumn><d>{grouped_str}</d><d>{neighbor}</d></Subcolumn></YColumn></Table></PrismFile>"#
        );
        let tok_rep = import_pzfx_str(&tok_xml).map_err(|e| TestCaseError::fail(format!("pzfx thousands failed: {e}")))?;
        let TableArchetype::Xy(xy_t) = &tok_rep.document.data_sheets[0].archetype else {
            return Err(TestCaseError::fail("expected XyTable for thousands check"));
        };
        let c0 = xy_t.data_sets[0].cell(0, 0).cloned().unwrap_or_else(Cell::empty);
        let expected_grouped = grouped_thousands as f64;
        if let CellValue::Number(v) = c0.value {
            if !approx_eq(v, expected_grouped) {
                prop_assert!(
                    warn_mentions(&tok_rep.warnings, "decimal") || warn_mentions(&tok_rep.warnings, "thousand"),
                    "grouped token `{grouped_str}` (neighbor `{neighbor}`) imported as {v} (expected {expected_grouped}) without warning: {:?}",
                    tok_rep.warnings
                );
            } else if !use_euro || grouped_str.matches('.').count() == 1 {
                // Ambiguous standalone `ddd,ddd` (with no dot decimal) or `ddd.ddd` (with decimal comma neighbor) should warn!
                if use_series_only {
                    prop_assert!(
                        warn_mentions(&tok_rep.warnings, "thousand") || warn_mentions(&tok_rep.warnings, "decimal"),
                        "ambiguous grouped `{grouped_str}` beside `{neighbor}` (series={use_series_only}) imported silently: {:?}",
                        tok_rep.warnings
                    );
                }
            }
        } else {
            prop_assert!(
                warn_mentions(&tok_rep.warnings, &grouped_str) || warn_mentions(&tok_rep.warnings, "thousand") || warn_mentions(&tok_rep.warnings, "text"),
                "grouped token `{grouped_str}` became non-number {c0:?} without warning: {:?}",
                tok_rep.warnings
            );
        }

        // 2. Superscript / subscript in `<d>` (CB-1753) — must NOT silently glue into a number!
        let tag = if use_sub { "Sub" } else { "Sup" };
        let glued_num = format!("{sup_base}{sup_exp}").parse::<f64>().unwrap_or(0.0);
        let sup_xml = format!(
            r#"<?xml version="1.0" encoding="UTF-8"?><PrismFile PrismXMLVersion="5.00"><TableSequence/><Table ID="T2" TableType="OneWay" XFormat="none"><Title>Script</Title><YColumn Subcolumns="1"><Title>Val</Title><Subcolumn><d>{sup_base}<{tag}>{sup_exp}</{tag}></d></Subcolumn></YColumn></Table></PrismFile>"#
        );
        let sup_rep = import_pzfx_str(&sup_xml).map_err(|e| TestCaseError::fail(format!("pzfx script failed: {e}")))?;
        let TableArchetype::Column(col_s) = &sup_rep.document.data_sheets[0].archetype else {
            return Err(TestCaseError::fail("expected ColumnTable for script check"));
        };
        let sc = col_s.data_sets[0].cell(0, 0).cloned().unwrap_or_else(Cell::empty);
        if matches!(sc.value, CellValue::Number(v) if approx_eq(v, glued_num)) {
            return Err(TestCaseError::fail(format!(
                "CB-1753: `{sup_base}<{tag}>{sup_exp}</{tag}>` was silently glued into number {glued_num}"
            )));
        }
        prop_assert!(
            warn_has_kind(&sup_rep.warnings, ImportWarningKind::UnsupportedScript)
                || warn_mentions(&sup_rep.warnings, "superscript")
                || warn_mentions(&sup_rep.warnings, "subscript"),
            "script cell `{sup_base}<{tag}>{sup_exp}</{tag}>` lacked script warning: {:?}",
            sup_rep.warnings
        );

        // 3. Asymmetric error limits (CB-2043 / CB-2044)
        let y_fmt = if y_format_kind == 0 { "upper-lower-limits" } else { "low-high" };
        let lower_val = f64::from(mid_val - lo_offset);
        let upper_val = f64::from(mid_val + hi_offset);
        let (s1, s2, t1, t2) = if inline_lower_first {
            (lower_val, upper_val, "<Title>Lower</Title>", "<Title>Upper</Title>")
        } else if y_format_kind == 0 {
            (upper_val, lower_val, "", "")
        } else {
            (lower_val, upper_val, "", "")
        };
        let excl_attr = if excl_y { r#" Excluded="1""# } else { "" };
        let err_xml = format!(
            r#"<?xml version="1.0" encoding="UTF-8"?><PrismFile PrismXMLVersion="5.00"><TableSequence/><Table ID="T3" TableType="OneWay" XFormat="none" YFormat="{y_fmt}"><Title>Limits</Title><YColumn Subcolumns="3"><Title>A</Title><Subcolumn><d{excl_attr}>{mid_val}</d></Subcolumn><Subcolumn>{t1}<d>{s1}</d></Subcolumn><Subcolumn>{t2}<d>{s2}</d></Subcolumn></YColumn></Table></PrismFile>"#
        );
        let err_rep = import_pzfx_str(&err_xml).map_err(|e| TestCaseError::fail(format!("pzfx limits failed: {e}")))?;
        let TableArchetype::Column(col_e) = &err_rep.document.data_sheets[0].archetype else {
            return Err(TestCaseError::fail("expected ColumnTable for limits check"));
        };
        let c_mid = col_e.data_sets[0].cell(0, 0).cloned().unwrap_or_else(Cell::empty);
        let c_lo = col_e.data_sets[0].cell(0, 1).cloned().unwrap_or_else(Cell::empty);
        let c_hi = col_e.data_sets[0].cell(0, 2).cloned().unwrap_or_else(Cell::empty);
        assert_cell_matches(&c_mid, &Cell { value: CellValue::Number(f64::from(mid_val)), excluded: excl_y }, &format!("pzfx {y_fmt} mid"))?;
        assert_cell_matches(&c_lo, &Cell::number(lower_val), &format!("pzfx {y_fmt} LOWER (inline={inline_lower_first})"))?;
        assert_cell_matches(&c_hi, &Cell::number(upper_val), &format!("pzfx {y_fmt} UPPER (inline={inline_lower_first})"))?;

        // 4. startenddate XAdvancedColumn preserves start/end dates & exclusion
        let end_excl_attr = if excl_end_date { r#" Excluded="1""# } else { "" };
        let dt_xml = format!(
            r#"<?xml version="1.0" encoding="UTF-8"?><PrismFile PrismXMLVersion="5.00"><TableSequence/><Table ID="T4" TableType="XY" XFormat="startenddate"><Title>Dates</Title><XColumn Subcolumns="1"><Title>Days</Title><Subcolumn><d>0</d></Subcolumn></XColumn><XAdvancedColumn Subcolumns="2"><Title>Range</Title><Subcolumn><d>{start_date}</d></Subcolumn><Subcolumn><d{end_excl_attr}>{end_date}</d></Subcolumn></XAdvancedColumn><YColumn Subcolumns="1"><Title>Y</Title><Subcolumn><d>4.5</d></Subcolumn></YColumn></Table></PrismFile>"#
        );
        let dt_rep = import_pzfx_str(&dt_xml).map_err(|e| TestCaseError::fail(format!("pzfx dates failed: {e}")))?;
        let ds_dt = &dt_rep.document.data_sheets[0];
        let fm = ds_dt.format_metadata.as_ref().ok_or_else(|| TestCaseError::fail("pzfx startenddate lost format_metadata"))?;
        prop_assert_eq!(
            fm.x_error_cells.first(),
            Some(&Cell { value: CellValue::Text(end_date.clone()), excluded: excl_end_date }),
            "pzfx startenddate end date mismatch"
        );
        let labels = fm.x_time_display.as_ref().map(|td| td.formatted_labels.as_slice()).unwrap_or(&[]);
        prop_assert_eq!(labels, [start_date.as_str()]);

        // FormatRegistry preserves warnings for PZFX too.
        let reg = FormatRegistry::default_registry();
        let (_, reg_warnings) = reg.import_document_bytes("pzfx", sup_xml.as_bytes(), &ImportOptions::default()).unwrap().into_parts();
        prop_assert_eq!(reg_warnings.len(), sup_rep.warnings.len());
    }

    #[test]
    fn import_fidelity_guard_xlsx_superscripts_and_formulas(
        base in 1_u32..50_u32,
        script_digit in 0_u32..9_u32,
        use_sub in any::<bool>(),
        use_shared_strings in any::<bool>(),
        num_val in -10_000_i32..10_000_i32,
        cached_val in -1000_i32..1000_i32,
    ) {
        let va = if use_sub { "subscript" } else { "superscript" };
        let tag = if use_sub { "sub" } else { "sup" };
        let expected_markup = format!("{base}<{tag}>{script_digit}</{tag}>");
        let glued_num = format!("{base}{script_digit}").parse::<f64>().unwrap_or(0.0);
        let rich_runs = format!(
            r#"<r><t>{base}</t></r><r><rPr><vertAlign val="{va}"/></rPr><t>{script_digit}</t></r>"#
        );
        let plain_num = f64::from(num_val) / 10.0;
        let cached = f64::from(cached_val) / 10.0;

        let (sst, c_script) = if use_shared_strings {
            (
                vec![String::from("<t>ColA</t>"), String::from("<t>ColB</t>"), String::from("<t>ColC</t>"), rich_runs],
                String::from(r#"<c r="A2" t="s"><v>3</v></c>"#),
            )
        } else {
            (
                Vec::new(),
                format!(r#"<c r="A2" t="inlineStr"><is>{rich_runs}</is></c>"#),
            )
        };
        let hdr_row = if use_shared_strings {
            r#"<row r="1"><c r="A1" t="s"><v>0</v></c><c r="B1" t="s"><v>1</v></c><c r="C1" t="s"><v>2</v></c></row>"#
        } else {
            r#"<row r="1"><c r="A1" t="inlineStr"><is><t>ColA</t></is></c><c r="B1" t="inlineStr"><is><t>ColB</t></is></c><c r="C1" t="inlineStr"><is><t>ColC</t></is></c></row>"#
        };
        let rows_xml = format!(
            r#"{hdr_row}<row r="2">{c_script}<c r="B2"><v>{plain_num}</v></c><c r="C2"><f>B2*2</f><v>{cached}</v></c></row><row r="3"><c r="A3"><v>5</v></c><c r="B3"><f>A3+1</f></c><c r="C3"><v>9</v></c></row>"#
        );
        let xlsx_bytes = build_xlsx_bytes("Data", &sst, &rows_xml);
        let rep = import_xlsx_bytes(&xlsx_bytes).map_err(|e| TestCaseError::fail(format!("xlsx import failed: {e}")))?;
        prop_assert_eq!(rep.document.data_sheets.len(), 1);
        let ds = &rep.document.data_sheets[0];
        let cell_at = |r: usize, c: usize| -> Result<Cell, TestCaseError> {
            match &ds.archetype {
                TableArchetype::Column(t) => Ok(t.data_sets.get(c).and_then(|d| d.cell(r, 0)).cloned().unwrap_or_else(Cell::empty)),
                TableArchetype::Xy(t) => {
                    if c == 0 {
                        Ok(t.x_cells.get(r).and_then(|row| row.first()).cloned().unwrap_or_else(Cell::empty))
                    } else {
                        Ok(t.data_sets.get(c - 1).and_then(|d| d.cell(r, 0)).cloned().unwrap_or_else(Cell::empty))
                    }
                }
                TableArchetype::MultipleVariables(t) => Ok(t.variables.get(c).and_then(|v| v.cells.get(r)).cloned().unwrap_or_else(Cell::empty)),
                other => Err(TestCaseError::fail(format!("unexpected XLSX archetype: {other:?}"))),
            }
        };

        // CB-2116: superscript/subscript run must NOT silently merge into a number.
        let a2 = cell_at(0, 0)?;
        if matches!(a2.value, CellValue::Number(v) if approx_eq(v, glued_num)) {
            return Err(TestCaseError::fail(format!(
                "CB-2116: XLSX {va} cell `{base}` + `{script_digit}` silently merged into {glued_num}"
            )));
        }
        assert_cell_matches(&a2, &Cell::text(expected_markup), &format!("xlsx {va} (shared={use_shared_strings})"))?;
        prop_assert!(
            warn_mentions(&rep.warnings, "superscript") || warn_mentions(&rep.warnings, "subscript"),
            "xlsx {va} cell lacked warning: {:?}",
            rep.warnings
        );

        // Plain numeric & formula with cached value must match ground truth.
        assert_cell_matches(&cell_at(0, 1)?, &Cell::number(plain_num), "xlsx plain numeric")?;
        assert_cell_matches(&cell_at(0, 2)?, &Cell::number(cached), "xlsx cached formula")?;

        // Formula WITHOUT cached <v> must be empty AND emit MissingCachedValue warning.
        prop_assert!(cell_at(1, 1)?.is_empty(), "uncached formula B3 must be empty");
        prop_assert!(
            warn_has_kind(&rep.warnings, ImportWarningKind::MissingCachedValue),
            "uncached formula B3 lacked MissingCachedValue warning: {:?}",
            rep.warnings
        );

        // FormatRegistry preserves XLSX warnings.
        let reg = FormatRegistry::default_registry();
        let (_, reg_warnings) = reg.import_document_bytes("xlsx", &xlsx_bytes, &ImportOptions::default()).unwrap().into_parts();
        prop_assert_eq!(reg_warnings.len(), rep.warnings.len());
    }

    #[test]
    fn import_fidelity_guard_cbplate_well_coordinates(
        is_384 in any::<bool>(),
        omit_version in any::<bool>(),
        plate_name in arb_safe_label(),
        x_title in arb_safe_label(),
        entries in prop::collection::vec(
            (
                0usize..384usize,
                prop_oneof![
                    Just(0u8), // Blank
                    Just(1u8), // PositiveControl
                    Just(2u8), // Excluded
                    Just(3u8), // Treatment
                ],
                arb_safe_label(),
                (-100_000_i32..100_000_i32),
                0usize..8usize,
            ),
            1..=32,
        ),
    ) {
        let geom = if is_384 { PlateGeometry::Wells384 } else { PlateGeometry::Wells96 };
        let well_count = geom.well_count();
        let mut expected_roles: BTreeMap<usize, PlateWellRole> = BTreeMap::new();
        for idx in 0..well_count {
            expected_roles.insert(idx, PlateWellRole::Excluded);
        }
        for (raw_idx, kind, grp, raw_dx, rep_idx) in entries {
            let idx = raw_idx % well_count;
            let role = match kind {
                0 => PlateWellRole::Blank,
                1 => PlateWellRole::PositiveControl,
                2 => PlateWellRole::Excluded,
                _ => PlateWellRole::Treatment { group_name: grp, dilution_x: f64::from(raw_dx) / 100.0, replicate: rep_idx },
            };
            expected_roles.insert(idx, role);
        }
        let ordered: Vec<PlateWellRole> = expected_roles.values().cloned().collect();
        let mut payload = json!({
            "name": plate_name,
            "geometry": if is_384 { "Wells384" } else { "Wells96" },
            "x_title": x_title,
            "wells": ordered,
        });
        if !omit_version {
            payload["format_version"] = json!(1);
        }
        let raw_json = serde_json::to_string(&payload).unwrap();
        let (parsed, warnings) = parse_cbplate_json_with_warnings(&raw_json)
            .map_err(|e| TestCaseError::fail(format!("cbplate parse failed: {e}")))?;
        prop_assert!(warnings.is_empty(), "unexpected cbplate warnings: {warnings:?}");
        prop_assert_eq!(parsed.geometry, geom);
        prop_assert_eq!(parsed.name.as_str(), plate_name.as_str());
        prop_assert_eq!(parsed.x_title.as_str(), x_title.as_str());
        prop_assert_eq!(parsed.wells.len(), well_count);
        for (idx, exp) in ordered.iter().enumerate() {
            let label = geom.label_for_index(idx).unwrap_or_default();
            prop_assert_eq!(&parsed.wells[idx], exp, "well {} (#{}) mismatch", label, idx);
        }
    }

    #[test]
    fn import_fidelity_guard_prism_missing_x_and_survival_end_dates(
        y0 in 1_i32..500_i32,
        y1 in 1_i32..500_i32,
        x0 in 1_i32..50_i32,
        x1 in 51_i32..100_i32,
        start_d in arb_iso_date(),
        end_d in arb_iso_date(),
        omit_format in any::<bool>(),
    ) {
        // 1. CB-2039: missing X dataset JSON without a recorded format must NOT shift X into Y;
        //    it must skip the table and warn naming the missing X dataset.
        let mut t = json!({
            "uid": "t-1",
            "format": "xy",
            "dataFormat": "y_single",
            "xDataSet": "ds-gone",
            "dataSets": ["ds-y"]
        });
        if !omit_format {
            t["xDataSetFormat"] = json!(" ");
        }
        let csv = format!("{x0},{y0}\n{x1},{y1}\n");
        let zip = ExternalArchiveZipBuilder::new("MissingX")
            .data_sheet_custom("d-1", json!({ "uid": "d-1", "title": "Data", "table": t }), Some(("t-1", csv.as_bytes())))
            .json_entry("data/sets/ds-y.json", json!({ "title": "Y", "replicates": [{ "valueType": "real" }] }))
            .build();
        let rep = import_prism_bytes(&zip).map_err(|e| TestCaseError::fail(format!(".prism missing-x failed: {e}")))?;
        prop_assert!(rep.document.data_sheets.is_empty(), "missing X without format must skip table, got {:?}", rep.document.data_sheets);
        prop_assert!(warn_mentions(&rep.warnings, "ds-gone"), "missing X warning must name ds-gone: {:?}", rep.warnings);

        // 2. Survival table with `date_se` end dates must warn that end dates were left out.
        let surv_csv = format!("{start_d},{end_d},1\n{start_d},{end_d},0\n");
        let surv_zip = ExternalArchiveZipBuilder::new("SurvEndDate")
            .data_sheet_custom(
                "d-s",
                json!({
                    "uid": "d-s",
                    "title": "Surv",
                    "table": {
                        "uid": "t-s",
                        "format": "survival",
                        "dataFormat": "y_single",
                        "xDataSet": "ds-sx",
                        "xDataSetFormat": "date_se",
                        "dataSets": ["ds-sy"]
                    }
                }),
                Some(("t-s", surv_csv.as_bytes())),
            )
            .json_entry("data/sets/ds-sx.json", json!({ "title": "Time", "replicates": [{ "valueType": "date" }, { "valueType": "date" }] }))
            .json_entry("data/sets/ds-sy.json", json!({ "title": "Cohort", "replicates": [{ "valueType": "int" }] }))
            .build();
        let surv_rep = import_prism_bytes(&surv_zip).map_err(|e| TestCaseError::fail(format!(".prism survival failed: {e}")))?;
        prop_assert!(
            warn_mentions(&surv_rep.warnings, "end date"),
            "survival date_se must warn about dropped end dates: {:?}",
            surv_rep.warnings
        );
    }

    #[test]
    fn import_fidelity_guard_csv_underflow_and_exact_zeros(
        bad_tok in prop_oneof![
            Just("1e-999"),
            Just("-1e-999"),
            Just("1.5e-999"),
            Just("1e-324"),
            Just("1e-400"),
        ],
        zero_tok in prop_oneof![
            Just("0"),
            Just("0.0"),
            Just("-0"),
            Just("-0.0"),
            Just("0e5"),
            Just("0e-999"),
            Just("0.0E+999"),
        ],
        use_euro in any::<bool>(),
    ) {
        let dec = if use_euro { ',' } else { '.' };
        let delim = if use_euro { ';' } else { ',' };
        let bad_local = if use_euro { bad_tok.replace('.', ",") } else { bad_tok.to_owned() };
        let zero_local = if use_euro { zero_tok.replace('.', ",") } else { zero_tok.to_owned() };
        let subnormal_local = "5e-324";
        let csv = format!("Bad{delim}Zero{delim}Sub\n{bad_local}{delim}{zero_local}{delim}{subnormal_local}\n");
        let opts = CsvOptions { delimiter: delim, decimal_separator: dec, header_rows: 1, ..CsvOptions::csv() };
        let sheet = import_csv_to_datasheet("uf", "Underflow", &csv, TableKind::Column, SubcolumnMode::Single, &opts)
            .map_err(|e| TestCaseError::fail(format!("csv underflow import failed: {e}")))?;
        let TableArchetype::Column(tbl) = &sheet.archetype else {
            return Err(TestCaseError::fail("expected ColumnTable"));
        };
        let c_bad = tbl.data_sets[0].cell(0, 0).cloned().unwrap_or_else(Cell::empty);
        assert_cell_matches(&c_bad, &Cell::text(bad_local), "underflowing scientific CSV cell must stay verbatim text")?;
        let c_zero = tbl.data_sets[1].cell(0, 0).cloned().unwrap_or_else(Cell::empty);
        prop_assert!(matches!(c_zero.value, CellValue::Number(v) if v == 0.0), "exact zero `{}` mismatch: {:?}", zero_tok, c_zero);
        let c_sub = tbl.data_sets[2].cell(0, 0).cloned().unwrap_or_else(Cell::empty);
        prop_assert!(matches!(c_sub.value, CellValue::Number(v) if v == 5e-324), "subnormal 5e-324 mismatch: {:?}", c_sub);
    }

    #[test]
    fn import_fidelity_guard_csv_decimal_comma_with_leading_label_column(
        label in prop_oneof![Just("0:01"), Just("0:02"), Just("2026-03-15"), Just("Ctrl")],
        int_part in 1_i32..99_i32,
        frac_part in 1_i32..99_i32,
    ) {
        let filter = ImportFilterSpec::default();
        let opts = CsvOptions { delimiter: ',', decimal_separator: ',', header_rows: 1, ..CsvOptions::csv() };
        let spec = CsvFilteredImportSpec {
            target_kind: TableKind::Xy,
            subcolumn_mode: SubcolumnMode::Single,
            opts: &opts,
            filter: &filter,
            split_by_column: None,
            extract_preamble_info: false,
        };
        let split_csv = format!("Time,Y\n{label},{int_part},{frac_part}\n");
        let res = import_csv_sheets_with_filter("f27", "LabelSplit", &split_csv, &spec)
            .map_err(|e| TestCaseError::fail(format!("csv failed: {e}")))?;
        prop_assert!(
            warn_mentions(&res.warnings, "delimiter") && warn_mentions(&res.warnings, "decimal separator"),
            "split decimal-comma row {:?} emitted no warning: {:?}",
            split_csv,
            res.warnings
        );

        let quoted_csv = format!("Time,Y\n{label},\"{int_part},{frac_part}\"\n");
        let ok_res = import_csv_sheets_with_filter("f27ok", "LabelQuoted", &quoted_csv, &spec)
            .map_err(|e| TestCaseError::fail(format!("quoted csv failed: {e}")))?;
        prop_assert!(
            !warn_mentions(&ok_res.warnings, "delimiter"),
            "quoted decimal-comma row {:?} emitted unexpected warning: {:?}",
            quoted_csv,
            ok_res.warnings
        );
    }
}

#[test]
fn import_fidelity_guard_csv_decimal_comma_extended_patterns() {
    let run = |csv: &str, header_rows: usize| {
        let opts = CsvOptions { delimiter: ',', decimal_separator: ',', header_rows, ..CsvOptions::csv() };
        let spec = CsvFilteredImportSpec {
            target_kind: TableKind::Column,
            subcolumn_mode: SubcolumnMode::Single,
            opts: &opts,
            filter: &ImportFilterSpec::default(),
            split_by_column: None,
            extract_preamble_info: false,
        };
        import_csv_sheets_with_filter("f38", "ExtendedSplit", csv, &spec).unwrap().warnings
    };
    let positives = [
        ("Time,Y\n\"0:01\",1,5\n", 1),
        ("Group,Y\n\"Ctrl\",1,5\n", 1),
        ("X,Label,Y\n1,Ctrl,2,5\n", 1),
        ("X,Y\n,1,5\n", 1),
        ("Ctrl,1,5\n", 0),
        ("1,5,2,5\n3,5,NA\n", 0),
        ("1,5,2,5\n\"3,5\",4,5\n", 0),
        ("A,B\n1.000,5,note\n", 1),
    ];
    for (csv, h) in positives {
        let ws = run(csv, h);
        assert!(
            warn_mentions(&ws, "delimiter") && warn_mentions(&ws, "decimal separator"),
            "F38 positive {csv:?} (h={h}) emitted no decimal-comma warning: {ws:?}"
        );
    }
    let negatives = [
        ("A,B\n1,2,note\n3,4,\n", 1),
        ("Time,Y\n0:01,\"1,5\"\n", 1),
        ("A,B,C\n1,2,3\n", 1),
        ("A,B\n\"1,5\",\"2,5\"\n", 1),
        ("1,2,3\n4,5,6\n", 0),
        ("\"1,5\",\"2,5\"\n\"3,5\",\"4,5\"\n", 0),
    ];
    for (csv, h) in negatives {
        let ws = run(csv, h);
        assert!(!warn_mentions(&ws, "delimiter"), "F38 negative {csv:?} (h={h}) emitted unexpected warning: {ws:?}");
    }
}
