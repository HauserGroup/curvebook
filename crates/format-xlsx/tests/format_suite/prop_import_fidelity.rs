//! Generative import-fidelity guard for OOXML `.xlsx` workbooks.
//!
//! Class rule (`docs/audit/classes.md`, `import-fidelity`):
//! Every value in a file is imported unchanged, or the user is told via an `ImportWarning` that
//! names the difference. Ground-truth tables are written directly to real `.xlsx` ZIP/XML bytes,
//! imported through the public API, and compared cell-by-cell against what was written (never
//! against a second import).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::float_cmp, clippy::panic)]

use curvebook_doc::{Cell, CellCoord, CellValue, DataSheet, SubcolumnMode, TableArchetype, TableKind, XlsxLinkTarget};
use curvebook_format_core::{ImportWarning, ImportWarningKind, ZipWriter};
use curvebook_format_xlsx::{XlsxExtractOptions, XlsxImportOptions, extract_xlsx_typed_grid, import_xlsx_bytes_with_options};
use proptest::prelude::*;
use proptest::test_runner::Config as ProptestConfig;

const PROPTEST_CASES: u32 = 48;
const EXCEL_1904_TO_1900_DAY_OFFSET: f64 = 1_462.0;

fn guard_config() -> ProptestConfig {
    ProptestConfig { cases: PROPTEST_CASES, failure_persistence: None, ..ProptestConfig::default() }
}

#[derive(Debug, Clone)]
enum RawCell {
    Empty,
    OmittedEmpty,
    Number(f64),
    SharedString(String),
    InlineString(String),
    FormulaString {
        formula: String,
        cached: String,
    },
    FormulaNumber {
        formula: String,
        cached: Option<f64>,
    },
    /// Numeric formula with explicit empty/blank `<v>` tag instead of omitting `<v>`.
    FormulaBlankCache {
        formula: String,
        blank_xml: &'static str,
    },
    /// Shared formula continuation `<f t="shared" si="0"/>` without cached value.
    FormulaSharedUncached,
    UntypedTextInNumeric(String),
    Boolean {
        raw: &'static str,
    },
    Error(&'static str),
    IsoDate(String),
    DateSerial {
        value: f64,
        style_idx: usize,
    },
    RichScript {
        parts: Vec<ScriptPart>,
        use_shared_string: bool,
    },
}

#[derive(Debug, Clone)]
struct ScriptPart {
    text: String,
    script: Option<&'static str>, // Some("superscript") | Some("subscript") | None
}

impl ScriptPart {
    fn plain(text: impl Into<String>) -> Self {
        Self { text: text.into(), script: None }
    }

    fn sup(text: impl Into<String>) -> Self {
        Self { text: text.into(), script: Some("superscript") }
    }

    fn sub(text: impl Into<String>) -> Self {
        Self { text: text.into(), script: Some("subscript") }
    }

    fn joined_plain(parts: &[Self]) -> String {
        parts.iter().map(|p| p.text.as_str()).collect()
    }

    fn expected_markup(parts: &[Self]) -> String {
        let mut out = String::new();
        for p in parts {
            match p.script {
                Some("superscript") => {
                    out.push_str("<sup>");
                    out.push_str(&p.text);
                    out.push_str("</sup>");
                }
                Some("subscript") => {
                    out.push_str("<sub>");
                    out.push_str(&p.text);
                    out.push_str("</sub>");
                }
                _ => out.push_str(&p.text),
            }
        }
        out
    }
}

type EncodedCell = (usize, bool, String);
type EncodedRow = (usize, bool, Vec<Option<EncodedCell>>);

#[derive(Debug, Default)]
struct XlsxBuilder {
    sheet_name: String,
    date_1904: bool,
    styles_xml: Option<String>,
    shared_strings: Vec<String>,
    rows: Vec<EncodedRow>,
    merges: Vec<String>,
    table_part: Option<(String, String, String, usize, usize)>,
    defined_names: Vec<(String, String)>,
}

impl XlsxBuilder {
    fn new(sheet_name: &str) -> Self {
        Self { sheet_name: sheet_name.to_owned(), ..Self::default() }
    }

    fn push_shared_string_xml(&mut self, si_inner_xml: String) -> usize {
        let idx = self.shared_strings.len();
        self.shared_strings.push(si_inner_xml);
        idx
    }

    fn push_shared_text(&mut self, text: &str) -> usize {
        let escaped = xml_escape(text);
        let preserve = needs_xml_preserve(text);
        let space_attr = if preserve { r#" xml:space="preserve""# } else { "" };
        self.push_shared_string_xml(format!("<t{space_attr}>{escaped}</t>"))
    }

    fn encode_cell(&mut self, cell: &RawCell) -> Option<String> {
        match cell {
            RawCell::Empty => Some(String::new()),
            RawCell::OmittedEmpty => None,
            RawCell::Number(v) => Some(format!("<v>{v}</v>")),
            RawCell::SharedString(s) => {
                let idx = self.push_shared_text(s);
                Some(format!(r#" t="s"><v>{idx}</v>"#))
            }
            RawCell::InlineString(s) => {
                let escaped = xml_escape(s);
                let space_attr = if needs_xml_preserve(s) { r#" xml:space="preserve""# } else { "" };
                Some(format!(r#" t="inlineStr"><is><t{space_attr}>{escaped}</t></is>"#))
            }
            RawCell::FormulaString { formula, cached } => {
                let f = xml_escape(formula);
                let c = xml_escape(cached);
                Some(format!(r#" t="str"><f>{f}</f><v>{c}</v>"#))
            }
            RawCell::FormulaNumber { formula, cached } => {
                let f = xml_escape(formula);
                match cached {
                    Some(v) => Some(format!("><f>{f}</f><v>{v}</v>")),
                    None => Some(format!("><f>{f}</f>")),
                }
            }
            RawCell::FormulaBlankCache { formula, blank_xml } => {
                let f = xml_escape(formula);
                Some(format!("><f>{f}</f>{blank_xml}"))
            }
            RawCell::FormulaSharedUncached => Some(String::from(r#"><f t="shared" si="0"/>"#)),
            RawCell::UntypedTextInNumeric(raw) => Some(format!("><v>{}</v>", xml_escape(raw))),
            RawCell::Boolean { raw, .. } => Some(format!(r#" t="b"><v>{raw}</v>"#)),
            RawCell::Error(err) => Some(format!(r#" t="e"><v>{}</v>"#, xml_escape(err))),
            RawCell::IsoDate(iso) => Some(format!(r#" t="d"><v>{}</v>"#, xml_escape(iso))),
            RawCell::DateSerial { value, style_idx } => Some(format!(r#" s="{style_idx}"><v>{value}</v>"#)),
            RawCell::RichScript { parts, use_shared_string, .. } => {
                let mut runs = String::new();
                for part in parts {
                    let escaped = xml_escape(&part.text);
                    let space_attr = if needs_xml_preserve(&part.text) { r#" xml:space="preserve""# } else { "" };
                    match part.script {
                        Some(val) => {
                            runs.push_str(&format!(r#"<r><rPr><vertAlign val="{val}"/></rPr><t{space_attr}>{escaped}</t></r>"#));
                        }
                        None => {
                            runs.push_str(&format!("<r><t{space_attr}>{escaped}</t></r>"));
                        }
                    }
                }
                if *use_shared_string {
                    let idx = self.push_shared_string_xml(runs);
                    Some(format!(r#" t="s"><v>{idx}</v>"#))
                } else {
                    Some(format!(r#" t="inlineStr"><is>{runs}</is>"#))
                }
            }
        }
    }

    fn add_row(&mut self, row_1based: usize, hidden: bool, cells: Vec<(usize, bool, RawCell)>) {
        let mut encoded = Vec::with_capacity(cells.len());
        for (col_0based, explicit_ref, raw) in cells {
            if let Some(body) = self.encode_cell(&raw) {
                encoded.push(Some((col_0based, explicit_ref, body)));
            } else {
                encoded.push(None);
            }
        }
        self.rows.push((row_1based, hidden, encoded));
    }

    fn finish(self) -> Vec<u8> {
        let rels = r#"<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="xl/workbook.xml"/></Relationships>"#;
        let wb_pr = if self.date_1904 { r#"<workbookPr date1904="1"/>"# } else { "" };
        let defined_names_xml = if self.defined_names.is_empty() {
            String::new()
        } else {
            let inner: String = self
                .defined_names
                .iter()
                .map(|(name, formula)| format!(r#"<definedName name="{}">{}</definedName>"#, xml_escape(name), xml_escape(formula)))
                .collect();
            format!("<definedNames>{inner}</definedNames>")
        };
        let wb = format!(
            r#"<?xml version="1.0" encoding="UTF-8"?><workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">{wb_pr}<sheets><sheet name="{}" sheetId="1" r:id="rId1"/></sheets>{defined_names_xml}</workbook>"#,
            xml_escape(&self.sheet_name)
        );
        let sst_rel = if !self.shared_strings.is_empty() {
            r#"<Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/sharedStrings" Target="sharedStrings.xml"/>"#
        } else {
            ""
        };
        let styles_rel = if self.styles_xml.is_some() {
            r#"<Relationship Id="rId3" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="styles.xml"/>"#
        } else {
            ""
        };
        let wb_rels = format!(
            r#"<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/>{sst_rel}{styles_rel}</Relationships>"#
        );

        let mut sheet_data = String::new();
        for (row_1based, hidden, cells) in &self.rows {
            let hidden_attr = if *hidden { r#" hidden="1""# } else { "" };
            sheet_data.push_str(&format!(r#"<row r="{row_1based}"{hidden_attr}>"#));
            for slot in cells.iter().flatten() {
                let (col_0based, explicit_ref, body) = slot;
                let ref_attr = if *explicit_ref { format!(r#" r="{}{row_1based}""#, col_label(*col_0based)) } else { String::new() };
                if body.is_empty() {
                    sheet_data.push_str(&format!(r#"<c{ref_attr}/>"#));
                } else if body.starts_with('<') {
                    sheet_data.push_str(&format!(r#"<c{ref_attr}>{body}</c>"#));
                } else {
                    sheet_data.push_str(&format!(r#"<c{ref_attr}{body}</c>"#));
                }
            }
            sheet_data.push_str("</row>");
        }

        let merges_xml = if self.merges.is_empty() {
            String::new()
        } else {
            let inner: String = self.merges.iter().map(|m| format!(r#"<mergeCell ref="{m}"/>"#)).collect();
            format!(r#"<mergeCells count="{}">{inner}</mergeCells>"#, self.merges.len())
        };
        let table_parts_xml = if self.table_part.is_some() { r#"<tableParts count="1"><tablePart r:id="rIdT1"/></tableParts>"# } else { "" };
        let ws = format!(
            r#"<?xml version="1.0" encoding="UTF-8"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheetData>{sheet_data}</sheetData>{merges_xml}{table_parts_xml}</worksheet>"#
        );

        let mut writer = ZipWriter::new();
        writer.add_file("_rels/.rels", rels.as_bytes().to_vec()).unwrap();
        writer.add_file("xl/workbook.xml", wb.as_bytes().to_vec()).unwrap();
        writer.add_file("xl/_rels/workbook.xml.rels", wb_rels.as_bytes().to_vec()).unwrap();
        writer.add_file("xl/worksheets/sheet1.xml", ws.as_bytes().to_vec()).unwrap();
        if !self.shared_strings.is_empty() {
            let items: String = self.shared_strings.iter().map(|si| format!("<si>{si}</si>")).collect();
            let sst = format!(
                r#"<?xml version="1.0" encoding="UTF-8"?><sst xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" count="{}" uniqueCount="{}">{items}</sst>"#,
                self.shared_strings.len(),
                self.shared_strings.len()
            );
            writer.add_file("xl/sharedStrings.xml", sst.as_bytes().to_vec()).unwrap();
        }
        if let Some(styles) = &self.styles_xml {
            writer.add_file("xl/styles.xml", styles.as_bytes().to_vec()).unwrap();
        }
        if let Some((name, ref_range, col_names_xml, header_rows, totals_rows)) = &self.table_part {
            let ws_rels = r#"<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rIdT1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/table" Target="../tables/table1.xml"/></Relationships>"#;
            let table_xml = format!(
                r#"<?xml version="1.0" encoding="UTF-8"?><table xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" id="1" name="{}" displayName="{}" ref="{ref_range}" headerRowCount="{header_rows}" totalsRowCount="{totals_rows}">{col_names_xml}</table>"#,
                xml_escape(name),
                xml_escape(name)
            );
            writer.add_file("xl/worksheets/_rels/sheet1.xml.rels", ws_rels.as_bytes().to_vec()).unwrap();
            writer.add_file("xl/tables/table1.xml", table_xml.as_bytes().to_vec()).unwrap();
        }
        writer.finish().unwrap()
    }
}

fn col_label(mut col: usize) -> String {
    let mut out = Vec::new();
    loop {
        out.push((b'A' + (col % 26) as u8) as char);
        if col < 26 {
            break;
        }
        col = col / 26 - 1;
    }
    out.into_iter().rev().collect()
}

fn xml_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            '\r' => out.push_str("&#13;"),
            '\n' => out.push_str("&#10;"),
            '\t' => out.push_str("&#9;"),
            other => out.push(other),
        }
    }
    out
}

fn needs_xml_preserve(s: &str) -> bool {
    s.starts_with(char::is_whitespace) || s.ends_with(char::is_whitespace) || s.contains("  ")
}

fn assert_cell_eq(actual: &Cell, expected: &Cell, ctx: &str) {
    match (&actual.value, &expected.value) {
        (CellValue::Number(a), CellValue::Number(e)) => {
            assert_eq!(a.to_bits(), e.to_bits(), "{ctx}: numeric mismatch actual={a:?} expected={e:?}");
        }
        _ => assert_eq!(actual, expected, "{ctx}: cell mismatch"),
    }
    assert_eq!(actual.excluded, expected.excluded, "{ctx}: excluded mismatch");
}

fn assert_num_eq(actual: &Cell, expected: f64, ctx: &str) {
    match actual.value {
        CellValue::Number(a) => {
            let ea = if expected == 0.0 { 0.0 } else { expected };
            let aa = if a == 0.0 { 0.0 } else { a };
            assert_eq!(aa.to_bits(), ea.to_bits(), "{ctx}: numeric mismatch actual={a:?} expected={expected:?}");
        }
        ref other => panic!("{ctx}: expected number {expected:?}, got {other:?}"),
    }
    assert!(!actual.excluded, "{ctx}: unexpected excluded flag");
}

fn sheet_col_cell(ds: &DataSheet, row: usize, data_col: usize) -> Option<&Cell> {
    match &ds.archetype {
        TableArchetype::Xy(xy) => {
            if data_col == 0 {
                xy.x_cells.get(row).and_then(|subs| subs.first())
            } else {
                xy.data_sets.get(data_col - 1).and_then(|col| col.cell(row, 0))
            }
        }
        TableArchetype::Survival(surv) => {
            if data_col == 0 {
                surv.times.get(row)
            } else {
                surv.cohorts.get(data_col - 1).and_then(|col| col.cell(row, 0))
            }
        }
        other => other.data_cell(CellCoord::new(row, data_col, 0)),
    }
}

fn has_warning_matching(warnings: &[ImportWarning], pred: impl Fn(&ImportWarning) -> bool) -> bool {
    warnings.iter().any(pred)
}

fn arb_number() -> impl Strategy<Value = f64> {
    prop_oneof![
        Just(0.0_f64),
        Just(1.0_f64),
        Just(-1.0_f64),
        Just(5e-324_f64), // smallest positive subnormal
        Just(f64::MIN_POSITIVE),
        Just(1e-12_f64),
        Just(-1.23456789e-9_f64),
        Just(9_007_199_254_740_992.0_f64), // 2^53
        Just(1.23456789012345e15_f64),
        Just(1e300_f64),
        Just(-1e300_f64),
        (-100_000.0_f64..100_000.0_f64).prop_map(|v| (v * 1000.0).round() / 1000.0),
    ]
}

fn arb_locale_string() -> impl Strategy<Value = String> {
    prop_oneof![
        Just(String::from("1,234.56")),
        Just(String::from("1.234,56")),
        Just(String::from("1 234,56")),
        Just(String::from("1\u{00A0}234,56")),
        Just(String::from("1'234.56")),
        Just(String::from("12,5")),
        Just(String::from("12.5")),
        Just(String::from("-0,001")),
        Just(String::from("+1.23e-4")),
        Just(String::from("1,23e-4")),
        Just(String::from("1234,567")),
        Just(String::from("  padded  ")),
        Just(String::from("a & b < c > \"d\" 'e'")),
        Just(String::from("line1\nline2")),
        Just(String::from("tab\there")),
        Just(String::from("2025-01-01 to 2025-01-31")),
    ]
}

fn arb_header(idx: usize) -> impl Strategy<Value = String> {
    let base = format!("Col{idx}");
    prop_oneof![Just(base), Just(format!("Group_{idx}")), Just(format!("Dilution 1:{}", (idx + 1) * 10)), Just(format!("A & B {idx}")),]
}

fn arb_numeric_or_sparse_cell() -> impl Strategy<Value = (RawCell, Cell)> {
    prop_oneof![
        2 => Just((RawCell::OmittedEmpty, Cell::empty())),
        1 => Just((RawCell::Empty, Cell::empty())),
        6 => arb_number().prop_map(|v| (RawCell::Number(v), Cell::number(v))),
    ]
}

fn arb_numeric_script_case() -> impl Strategy<Value = Vec<ScriptPart>> {
    // CB-2116 class: digits concatenated with superscript/subscript digits or `*`
    prop_oneof![
        (
            prop::sample::select(vec!["10", "12.5", "5,2", "-3.4", "100", "1,234", "0.25"]),
            prop::sample::select(vec!["1", "2", "3", "0", "*"]),
            prop::sample::select(vec!["superscript", "subscript"]),
        )
            .prop_map(|(base, exp, kind)| {
                let p2 = if kind == "superscript" { ScriptPart::sup(exp) } else { ScriptPart::sub(exp) };
                vec![ScriptPart::plain(base), p2]
            }),
        // Leading superscript digit
        (prop::sample::select(vec!["1", "2", "9"]), prop::sample::select(vec!["2.5", "10", "3,4"]))
            .prop_map(|(sup, base)| vec![ScriptPart::sup(sup), ScriptPart::plain(base)]),
        // Middle superscript digit
        (prop::sample::select(vec!["1", "12"]), prop::sample::select(vec!["3", "2"]), prop::sample::select(vec!["4", "5"]))
            .prop_map(|(a, b, c)| vec![ScriptPart::plain(a), ScriptPart::sup(b), ScriptPart::plain(c)]),
    ]
}

fn arb_scientific_script_case() -> impl Strategy<Value = Vec<ScriptPart>> {
    // Number followed by superscript exponent or footnote marker that doesn't parse as a plain number when joined.
    // (Plain chemical formulas like H2O are excluded because existing unit test explicitly preserves `"H2O"`.)
    (
        prop::sample::select(vec![
            "10",
            "12.5",
            "2.4",
            "1e-999",
            "-1e-999",
            "1e400",
            "1,5e-999",
            "1,000.5e-999",
            "1.000,5e-999",
            "*1e-999",
            "*-1e-999",
            "1e-999*",
            "\u{2212}2.5E+500",
        ]),
        prop::sample::select(vec!["-3", "\u{2212}3", "a", "\u{2020}", "1,a"]),
    )
        .prop_map(|(base, sup)| vec![ScriptPart::plain(base), ScriptPart::sup(sup)])
}

fn arb_error_token() -> impl Strategy<Value = &'static str> {
    prop::sample::select(vec!["#N/A", "#DIV/0!", "#VALUE!", "#REF!", "#NAME?", "#NUM!", "#NULL!"])
}

proptest! {
    #![proptest_config(guard_config())]

    /// Numeric cells across scales (subnormals, extremes, negatives, 2^53), sparse omitted cells,
    /// explicit vs omitted `r` attributes, and row titles import bit-identically with no false warnings.
    #[test]
    fn import_fidelity_guard_numeric_and_sparse_cells(
        rows in 1usize..=10,
        cols in 1usize..=5,
        kind_idx in 0usize..=3,
        has_row_titles in any::<bool>(),
        omit_some_refs in any::<bool>(),
        data in prop::collection::vec(prop::collection::vec(arb_numeric_or_sparse_cell(), 1..=5), 1..=10),
    ) {
        let mut wb = XlsxBuilder::new("Nums");
        let headers: Vec<String> = (0..cols).map(|c| format!("C{c}")).collect();
        wb.add_row(1, false, headers.iter().enumerate().map(|(c, h)| (c, true, RawCell::InlineString(h.clone()))).collect());

        let mut expected_grid = vec![vec![Cell::empty(); cols]; rows];
        for r in 0..rows {
            let row_cells_src = &data[r % data.len()];
            let mut xml_row = Vec::new();
            let mut prev_omitted = false;
            for c in 0..cols {
                let (raw, exp) = if has_row_titles && c == 0 {
                    let lbl = format!("Row{r}");
                    (RawCell::InlineString(lbl.clone()), Cell::text(lbl))
                } else {
                    row_cells_src[c % row_cells_src.len()].clone()
                };
                expected_grid[r][c] = exp;
                let is_omitted = matches!(raw, RawCell::OmittedEmpty);
                // Valid OOXML requires an explicit `r` attribute whenever a preceding cell in the row was omitted.
                let explicit = !omit_some_refs || prev_omitted;
                prev_omitted = is_omitted;
                xml_row.push((c, explicit, raw));
            }
            wb.add_row(r + 2, false, xml_row);
        }

        // If every cell in the last row is empty, the workbook omits trailing empty rows from `max_row`.
        let eff_rows = (0..rows)
            .rev()
            .find(|&r| expected_grid[r].iter().any(|c| !c.is_empty()))
            .map_or(0, |r| r + 1);

        let table_kind = match kind_idx {
            0 => Some(TableKind::MultipleVariables),
            1 => Some(TableKind::Column),
            2 if !has_row_titles && cols >= 2 => Some(TableKind::Xy),
            _ => None,
        };
        let use_row_titles = has_row_titles && cols >= 2;
        let opts = XlsxImportOptions {
            table_kind,
            has_row_titles: use_row_titles,
            ..XlsxImportOptions::default()
        };
        let bytes = wb.finish();
        let report = import_xlsx_bytes_with_options(&bytes, &opts).expect("import numeric workbook");
        let ds = &report.document.data_sheets[0];

        assert!(
            report.warnings.is_empty(),
            "clean numeric+sparse sheet should not emit warnings, got {:?}",
            report.warnings
        );

        let col_offset = usize::from(use_row_titles);
        for (r, exp_row) in expected_grid.iter().enumerate().take(eff_rows) {
            if use_row_titles {
                let want = match &exp_row[0].value {
                    CellValue::Text(s) => s.as_str(),
                    _ => "",
                };
                assert_eq!(ds.archetype.row_titles()[r], want, "row title mismatch at r={r}");
            }
            for (c, exp) in exp_row.iter().enumerate().take(cols).skip(col_offset) {
                let data_col = c - col_offset;
                let got = sheet_col_cell(ds, r, data_col).unwrap_or_else(|| {
                    panic!("missing cell ({r}, {data_col}) in {:?}", ds.archetype)
                });
                match (&got.value, &exp.value) {
                    (CellValue::Number(a), CellValue::Number(e)) => {
                        let aa = if *a == 0.0 { 0.0 } else { *a };
                        let ee = if *e == 0.0 { 0.0 } else { *e };
                        assert_eq!(aa.to_bits(), ee.to_bits(), "r={r} c={c} got={a:?} exp={e:?}");
                    }
                    _ => assert_cell_eq(got, exp, &format!("r={r} c={c}")),
                }
            }
        }
    }

    /// String cells (shared, inline, formula-cached string) holding locale-formatted numbers,
    /// XML entities, whitespace, and newlines are imported verbatim as text. Untyped numeric cells
    /// containing non-numeric/non-finite tokens stay text and emit a `CoercedValue` warning.
    #[test]
    fn import_fidelity_guard_strings_locale_and_escapes(
        rows in 1usize..=8,
        cols in 1usize..=4,
        locale_samples in prop::collection::vec(arb_locale_string(), 1..=16),
        kind_choices in prop::collection::vec(0usize..=4, 1..=32),
    ) {
        let mut wb = XlsxBuilder::new("Strings");
        wb.add_row(1, false, (0..cols).map(|c| (c, true, RawCell::SharedString(format!("S{c}")))).collect());

        let mut expected = vec![vec![Cell::empty(); cols]; rows];
        let mut expect_coerced_warning = false;
        let mut expect_formula_warning = false;
        for r in 0..rows {
            let mut row_xml = Vec::new();
            for c in 0..cols {
                let s = &locale_samples[(r * cols + c) % locale_samples.len()];
                let choice = kind_choices[(r * cols + c) % kind_choices.len()];
                let (raw, exp) = match choice {
                    0 => (RawCell::SharedString(s.clone()), Cell::text(s.clone())),
                    1 => (RawCell::InlineString(s.clone()), Cell::text(s.clone())),
                    2 => {
                        expect_formula_warning = true;
                        (RawCell::FormulaString { formula: format!(r#""{}""#, s.replace('"', "")), cached: s.clone() }, Cell::text(s.clone()))
                    }
                    3 => {
                        expect_coerced_warning = true;
                        let bad = if (r + c) % 2 == 0 { "NaN" } else { "1,234.56" };
                        (RawCell::UntypedTextInNumeric(String::from(bad)), Cell::text(bad))
                    }
                    _ => (RawCell::OmittedEmpty, Cell::empty()),
                };
                expected[r][c] = exp;
                row_xml.push((c, true, raw));
            }
            wb.add_row(r + 2, false, row_xml);
        }

        let eff_rows = (0..rows)
            .rev()
            .find(|&r| expected[r].iter().any(|c| !c.is_empty()))
            .map_or(0, |r| r + 1);
        let bytes = wb.finish();
        let report = import_xlsx_bytes_with_options(
            &bytes,
            &XlsxImportOptions { table_kind: Some(TableKind::MultipleVariables), ..XlsxImportOptions::default() },
        )
        .expect("import strings workbook");
        let ds = &report.document.data_sheets[0];
        for (r, exp_row) in expected.iter().enumerate().take(eff_rows) {
            for (c, exp_cell) in exp_row.iter().enumerate().take(cols) {
                let got = ds.archetype.data_cell(CellCoord::new(r, c, 0)).expect("cell");
                assert_cell_eq(got, exp_cell, &format!("r={r} c={c}"));
            }
        }
        if expect_coerced_warning {
            assert!(
                has_warning_matching(&report.warnings, |w| {
                    w.kind == ImportWarningKind::CoercedValue && w.message.contains("non-finite/non-numeric")
                }),
                "expected CoercedValue warning for untyped non-numeric text, got {:?}",
                report.warnings
            );
        }
        if expect_formula_warning {
            assert!(
                has_warning_matching(&report.warnings, |w| {
                    w.kind == ImportWarningKind::CoercedValue && w.message.contains("formula cell(s)")
                }),
                "expected CoercedValue warning for formula cells, got {:?}",
                report.warnings
            );
        }
    }

    /// Rich-text superscript/subscript runs whose joined text would parse as a number must never
    /// silently concatenate digits into a number or drop script markup without warning (`CB-2116`).
    #[test]
    fn import_fidelity_guard_rich_text_numeric_scripts(
        cases in prop::collection::vec((arb_numeric_script_case(), any::<bool>()), 1..=8),
    ) {
        let mut wb = XlsxBuilder::new("Scripts");
        wb.add_row(1, false, vec![(0, true, RawCell::InlineString(String::from("Val")))]);

        let mut expected_rows = Vec::with_capacity(cases.len());
        for (idx, (parts, use_shared_string)) in cases.into_iter().enumerate() {
            let joined = ScriptPart::joined_plain(&parts);
            let markup = ScriptPart::expected_markup(&parts);
            wb.add_row(
                idx + 2,
                false,
                vec![(0, true, RawCell::RichScript { parts, use_shared_string })],
            );
            expected_rows.push((joined, markup, use_shared_string));
        }

        let bytes = wb.finish();
        let report = import_xlsx_bytes_with_options(
            &bytes,
            &XlsxImportOptions { table_kind: Some(TableKind::MultipleVariables), ..XlsxImportOptions::default() },
        )
        .expect("import rich-text numeric script workbook");
        let ds = &report.document.data_sheets[0];

        for (r, (joined, markup, use_shared)) in expected_rows.iter().enumerate() {
            let got = ds.archetype.data_cell(CellCoord::new(r, 0, 0)).expect("script cell");
            let CellValue::Text(actual_text) = &got.value else {
                panic!("row {r} (shared={use_shared}): rich-text script `{markup}` was parsed as non-text {got:?}");
            };
            assert_eq!(
                actual_text, markup,
                "row {r} (shared={use_shared}): numeric-risk script must keep markup `{markup}`, got `{actual_text}` (joined `{joined}`)"
            );
        }
        assert!(
            has_warning_matching(&report.warnings, |w| {
                w.kind == ImportWarningKind::CoercedValue
                    && (w.message.contains("superscript") || w.message.contains("subscript"))
            }),
            "expected superscript/subscript warning for numeric-risk cell, got {:?}",
            report.warnings
        );
    }

    /// Numbers with non-numeric superscript exponents/footnotes (e.g. `10<sup>-3</sup>`,
    /// `12.5<sup>a</sup>`) must preserve script markup or emit an `ImportWarning` naming the loss.
    #[test]
    fn import_fidelity_guard_rich_text_scientific_scripts(
        cases in prop::collection::vec((arb_scientific_script_case(), any::<bool>()), 1..=6),
    ) {
        let mut wb = XlsxBuilder::new("SciScripts");
        wb.add_row(1, false, vec![(0, true, RawCell::InlineString(String::from("Val")))]);

        let mut expected_rows = Vec::with_capacity(cases.len());
        for (idx, (parts, use_shared_string)) in cases.into_iter().enumerate() {
            let joined = ScriptPart::joined_plain(&parts);
            let markup = ScriptPart::expected_markup(&parts);
            wb.add_row(
                idx + 2,
                false,
                vec![(0, true, RawCell::RichScript { parts, use_shared_string })],
            );
            expected_rows.push((joined, markup, use_shared_string));
        }

        let bytes = wb.finish();
        let report = import_xlsx_bytes_with_options(
            &bytes,
            &XlsxImportOptions { table_kind: Some(TableKind::MultipleVariables), ..XlsxImportOptions::default() },
        )
        .expect("import rich-text scientific script workbook");
        let ds = &report.document.data_sheets[0];

        for (r, (joined, markup, use_shared)) in expected_rows.iter().enumerate() {
            let got = ds.archetype.data_cell(CellCoord::new(r, 0, 0)).expect("script cell");
            let CellValue::Text(actual_text) = &got.value else {
                panic!("row {r} (shared={use_shared}): scientific script `{markup}` was parsed as non-text {got:?}");
            };
            if actual_text == joined {
                let coord = format!("A{}", r + 2);
                assert!(
                    has_warning_matching(&report.warnings, |w| {
                        (w.message.contains("superscript") || w.message.contains("subscript"))
                            && (w.message.contains(&coord) || w.source == "SciScripts")
                    }),
                    "row {r} (shared={use_shared}, cell {coord}): script `{markup}` was flattened to `{actual_text}` with NO warning (warnings: {:?})",
                    report.warnings
                );
            }
        }
    }

    /// Cached formulas import their stored values and warn; uncached formulas (omitted `<v>`,
    /// empty/blank `<v>`, shared continuation) import as empty cells and emit `MissingCachedValue`;
    /// error cells and booleans preserve their exact tokens and warn when required.
    #[test]
    fn import_fidelity_guard_formulas_errors_and_booleans(
        rows in 2usize..=10,
        choices in prop::collection::vec(0usize..=9, 1..=20),
        err_tokens in prop::collection::vec(arb_error_token(), 1..=10),
        nums in prop::collection::vec(arb_number(), 1..=10),
    ) {
        let mut wb = XlsxBuilder::new("Formulas");
        wb.add_row(
            1,
            false,
            vec![
                (0, true, RawCell::InlineString(String::from("X"))),
                (1, true, RawCell::InlineString(String::from("Y"))),
            ],
        );

        let mut expected_cached = 0usize;
        let mut expected_uncached = 0usize;
        let mut expected_errors = 0usize;
        let mut expected_invalid_bools = 0usize;
        let mut expected_y = Vec::with_capacity(rows);
        let mut first_uncached_coord: Option<String> = None;

        for r in 0..rows {
            let choice = choices[r % choices.len()];
            let n = nums[r % nums.len()];
            let err = err_tokens[r % err_tokens.len()];
            let row_1based = r + 2;
            let (raw_y, exp_y) = match choice {
                0 => {
                    expected_cached += 1;
                    (RawCell::FormulaNumber { formula: format!("A{row_1based}*2"), cached: Some(n) }, Cell::number(n))
                }
                1 => {
                    expected_uncached += 1;
                    first_uncached_coord.get_or_insert_with(|| format!("B{row_1based}"));
                    (RawCell::FormulaNumber { formula: format!("A{row_1based}*2"), cached: None }, Cell::empty())
                }
                2 => {
                    expected_uncached += 1;
                    first_uncached_coord.get_or_insert_with(|| format!("B{row_1based}"));
                    (RawCell::FormulaBlankCache { formula: format!("A{row_1based}*2"), blank_xml: "<v></v>" }, Cell::empty())
                }
                3 => {
                    expected_uncached += 1;
                    first_uncached_coord.get_or_insert_with(|| format!("B{row_1based}"));
                    (RawCell::FormulaBlankCache { formula: format!("A{row_1based}*2"), blank_xml: "<v>   </v>" }, Cell::empty())
                }
                4 => {
                    expected_uncached += 1;
                    first_uncached_coord.get_or_insert_with(|| format!("B{row_1based}"));
                    (RawCell::FormulaSharedUncached, Cell::empty())
                }
                5 => {
                    expected_cached += 1;
                    // CurveBook stores empty/whitespace-only text as `Cell::empty()` (`CellValue::is_empty()`).
                    (RawCell::FormulaString { formula: String::from(r#""""#), cached: String::new() }, Cell::empty())
                }
                6 => {
                    expected_errors += 1;
                    (RawCell::Error(err), Cell::text(err))
                }
                7 => (RawCell::Boolean { raw: "1" }, Cell::text("TRUE")),
                8 => (RawCell::Boolean { raw: "0" }, Cell::text("FALSE")),
                _ => {
                    expected_invalid_bools += 1;
                    (RawCell::Boolean { raw: "maybe" }, Cell::text("maybe"))
                }
            };
            expected_y.push(exp_y);
            wb.add_row(row_1based, false, vec![(0, true, RawCell::Number(r as f64)), (1, true, raw_y)]);
        }

        let bytes = wb.finish();
        let report = import_xlsx_bytes_with_options(&bytes, &XlsxImportOptions::default()).expect("import formulas workbook");
        assert_eq!(report.formula_cells.cached, expected_cached, "cached formula count mismatch");
        assert_eq!(report.formula_cells.uncached, expected_uncached, "uncached formula count mismatch");

        if expected_uncached > 0 {
            let coord = first_uncached_coord.unwrap();
            assert!(
                has_warning_matching(&report.warnings, |w| {
                    w.kind == ImportWarningKind::MissingCachedValue
                        && w.message.contains(&format!("{expected_uncached} formula cell(s)"))
                        && w.message.contains(&coord)
                }),
                "missing or incomplete MissingCachedValue warning (expected count={expected_uncached}, first={coord}): {:?}",
                report.warnings
            );
        } else {
            assert!(
                !has_warning_matching(&report.warnings, |w| w.kind == ImportWarningKind::MissingCachedValue),
                "unexpected MissingCachedValue warning: {:?}",
                report.warnings
            );
        }
        if expected_cached > 0 {
            assert!(
                has_warning_matching(&report.warnings, |w| {
                    w.kind == ImportWarningKind::CoercedValue
                        && w.message.contains(&format!("{expected_cached} formula cell(s)"))
                }),
                "missing cached formula warning: {:?}",
                report.warnings
            );
        }
        if expected_errors > 0 {
            assert!(
                has_warning_matching(&report.warnings, |w| {
                    w.kind == ImportWarningKind::CoercedValue
                        && w.message.contains(&format!("{expected_errors} error cell(s)"))
                }),
                "missing error-cell warning: {:?}",
                report.warnings
            );
        }
        if expected_invalid_bools > 0 {
            assert!(
                has_warning_matching(&report.warnings, |w| {
                    w.kind == ImportWarningKind::CoercedValue && w.message.contains("non-finite/non-numeric")
                }),
                "missing invalid boolean warning: {:?}",
                report.warnings
            );
        }

        let ds = &report.document.data_sheets[0];
        for (r, exp) in expected_y.iter().enumerate() {
            let got = sheet_col_cell(ds, r, 1).expect("Y cell");
            assert_cell_eq(got, exp, &format!("r={r}"));
        }
    }

    /// Date/time serials, 1900 vs 1904 epochs, ISO dates (`t="d"`), date headers (`CB-1773`), and
    /// time-only headers must either import unchanged or emit an `ImportWarning` naming the difference.
    #[test]
    fn import_fidelity_guard_dates_times_and_epochs(
        date_1904 in any::<bool>(),
        date_serial in 40_000i32..50_000i32,
        time_seconds in 0u32..86_400u32,
        header_is_time in any::<bool>(),
    ) {
        let styles = r#"<?xml version="1.0" encoding="UTF-8"?><styleSheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><numFmts count="1"><numFmt numFmtId="164" formatCode="yyyy-mm-dd hh:mm"/></numFmts><cellXfs count="4"><xf numFmtId="0"/><xf numFmtId="14" applyNumberFormat="1"/><xf numFmtId="20" applyNumberFormat="1"/><xf numFmtId="164" applyNumberFormat="1"/></cellXfs></styleSheet>"#;
        let mut wb = XlsxBuilder::new("Dates");
        wb.date_1904 = date_1904;
        wb.styles_xml = Some(String::from(styles));

        let raw_date = f64::from(date_serial);
        let raw_time = f64::from(time_seconds) / 86_400.0;
        let iso_str = String::from("2025-03-15T08:30:00Z");

        let hdr_c0 = if header_is_time {
            RawCell::DateSerial { value: raw_time, style_idx: 2 }
        } else {
            RawCell::DateSerial { value: raw_date, style_idx: 1 }
        };
        wb.add_row(
            1,
            false,
            vec![
                (0, true, hdr_c0),
                (1, true, RawCell::InlineString(String::from("Dt"))),
                (2, true, RawCell::InlineString(String::from("Tm"))),
                (3, true, RawCell::InlineString(String::from("Iso"))),
            ],
        );
        wb.add_row(
            2,
            false,
            vec![
                (0, true, RawCell::Number(1.0)),
                (1, true, RawCell::DateSerial { value: raw_date, style_idx: 1 }),
                (2, true, RawCell::DateSerial { value: raw_time, style_idx: 2 }),
                (3, true, RawCell::IsoDate(iso_str.clone())),
            ],
        );

        let bytes = wb.finish();
        let report = import_xlsx_bytes_with_options(
            &bytes,
            &XlsxImportOptions { table_kind: Some(TableKind::MultipleVariables), ..XlsxImportOptions::default() },
        )
        .expect("import dates workbook");
        let ds = &report.document.data_sheets[0];

        let expected_date = if date_1904 { raw_date + EXCEL_1904_TO_1900_DAY_OFFSET } else { raw_date };
        assert_num_eq(ds.archetype.data_cell(CellCoord::new(0, 1, 0)).unwrap(), expected_date, "date serial");
        assert_num_eq(ds.archetype.data_cell(CellCoord::new(0, 2, 0)).unwrap(), raw_time, "time fraction");
        assert_cell_eq(ds.archetype.data_cell(CellCoord::new(0, 3, 0)).unwrap(), &Cell::text(iso_str), "iso date");

        // Data date/time columns must emit an epoch warning naming the columns.
        let epoch_tag = if date_1904 { "1904" } else { "1900" };
        assert!(
            has_warning_matching(&report.warnings, |w| {
                w.message.contains("Dt") && w.message.contains("Tm") && w.message.contains(epoch_tag)
            }),
            "expected date/time epoch warning for Dt/Tm ({epoch_tag}), got {:?}",
            report.warnings
        );
        assert!(
            has_warning_matching(&report.warnings, |w| w.message.contains("Iso") && w.message.contains("ISO-8601")),
            "expected ISO-8601 warning for Iso, got {:?}",
            report.warnings
        );

        // Header cell: either imported unchanged as raw serial string OR warned explicitly.
        let TableArchetype::MultipleVariables(ref mv) = ds.archetype else { panic!("expected MultipleVariables") };
        let got_hdr = &mv.variables[0].title;
        let raw_hdr_str = if header_is_time { raw_time.to_string() } else { expected_date.to_string() };
        if !header_is_time {
            // CB-1773: date-formatted header serial warns naming the column.
            assert!(
                has_warning_matching(&report.warnings, |w| {
                    w.message.contains("date-formatted header") && w.message.contains(got_hdr)
                }),
                "date header `{got_hdr}` must emit warning, got {:?}",
                report.warnings
            );
        } else if *got_hdr != raw_hdr_str {
            assert!(
                has_warning_matching(&report.warnings, |w| {
                    w.message.contains("header") && (w.message.contains(got_hdr) || w.message.contains("08:"))
                }),
                "time-only header converted raw serial `{raw_hdr_str}` -> `{got_hdr}` with NO ImportWarning naming it! warnings: {:?}",
                report.warnings
            );
        }
    }

    /// Subcolumns (SD, SEM, %CV, asymmetric -Error/+Error, Lower/Upper limits, Median/Q1/Q3),
    /// hidden rows, and merged cells preserve exact positions and emit warnings when required.
    #[test]
    fn import_fidelity_guard_archetypes_subcolumns_and_merges(
        mode_idx in 0usize..=6,
        fill_merged in any::<bool>(),
        hide_second_row in any::<bool>(),
        vals in prop::collection::vec(arb_number(), 6..=18),
        hdr_title in arb_header(1),
    ) {
        let mode = match mode_idx {
            0 => SubcolumnMode::MeanSdN,
            1 => SubcolumnMode::MeanSemN,
            2 => SubcolumnMode::MeanCvN,
            3 => SubcolumnMode::MeanLowHigh,
            4 => SubcolumnMode::UpperLowerLimits,
            5 => SubcolumnMode::MedianIqr,
            _ => SubcolumnMode::RawReplicates(2),
        };
        let subs = mode.subcolumn_count();
        let mut wb = XlsxBuilder::new("Subcols");
        let sub_labels: &[&str] = match mode {
            SubcolumnMode::MeanSdN => &["Mean", "SD", "N"],
            SubcolumnMode::MeanSemN => &["Mean", "SEM", "N"],
            SubcolumnMode::MeanCvN => &["Mean", "%CV", "N"],
            SubcolumnMode::MeanLowHigh => &["Mean", "-Error", "+Error"],
            SubcolumnMode::UpperLowerLimits => &["Mean", "Lower", "Upper"],
            SubcolumnMode::MedianIqr => &["Median", "Q1", "Q3"],
            _ => &["Y1", "Y2"],
        };
        let mut hdr_row = vec![(0, true, RawCell::InlineString(String::from("X")))];
        for (s, lbl) in sub_labels.iter().enumerate() {
            hdr_row.push((1 + s, true, RawCell::InlineString(format!("{hdr_title}:{lbl}"))));
        }
        wb.add_row(1, false, hdr_row);

        // Row 2: normal values
        let mut r2 = vec![(0, true, RawCell::Number(vals[0]))];
        for s in 0..subs {
            r2.push((1 + s, true, RawCell::Number(vals[1 + s])));
        }
        wb.add_row(2, false, r2);

        // Row 3: optionally hidden, with merge across subcols 0..2 when subs >= 2
        let mut r3 = vec![(0, true, RawCell::Number(vals[4]))];
        r3.push((1, true, RawCell::Number(vals[5])));
        for s in 2..subs {
            r3.push((1 + s, true, RawCell::Number(vals[(5 + s) % vals.len()])));
        }
        wb.add_row(3, hide_second_row, r3);
        wb.merges.push(String::from("B3:C3"));

        let bytes = wb.finish();
        let opts = XlsxImportOptions {
            table_kind: Some(TableKind::Xy),
            subcolumn_mode: mode,
            fill_merged_cells: fill_merged,
            ..XlsxImportOptions::default()
        };
        let report = import_xlsx_bytes_with_options(&bytes, &opts).expect("import xy subcolumns");
        let TableArchetype::Xy(ref xy) = report.document.data_sheets[0].archetype else {
            panic!("expected Xy table");
        };
        assert_eq!(xy.data_sets[0].title, hdr_title, "subcolumn suffix stripping must preserve `{hdr_title}`");
        assert_num_eq(&xy.x_cells[0][0], vals[0], "X r0");
        assert_num_eq(&xy.x_cells[1][0], vals[4], "X r1");
        for s in 0..subs {
            assert_num_eq(xy.data_sets[0].cell(0, s).unwrap(), vals[1 + s], &format!("r0 s{s}"));
        }
        assert_num_eq(xy.data_sets[0].cell(1, 0).unwrap(), vals[5], "r1 s0 merge anchor");
        if fill_merged {
            assert_num_eq(xy.data_sets[0].cell(1, 1).unwrap(), vals[5], "r1 s1 expanded merge");
            assert!(
                has_warning_matching(&report.warnings, |w| w.kind == ImportWarningKind::CoercedValue && w.message.contains("expanded")),
                "expected expanded merge warning, got {:?}",
                report.warnings
            );
        } else {
            assert_eq!(xy.data_sets[0].cell(1, 1).unwrap(), &Cell::empty(), "r1 s1 unexpanded merge must be empty");
            assert!(
                has_warning_matching(&report.warnings, |w| w.kind == ImportWarningKind::IgnoredSection && w.message.contains("merged range")),
                "expected ignored merge warning, got {:?}",
                report.warnings
            );
        }
        if hide_second_row {
            assert!(
                has_warning_matching(&report.warnings, |w| w.message.contains("hidden row(s)")),
                "expected hidden row warning, got {:?}",
                report.warnings
            );
        }
    }

    /// `extract_xlsx_typed_grid` (used for live `.xlsx` table / defined-name links) must satisfy
    /// the same import-fidelity rule: every cell matches ground truth or an `ImportWarning` names
    /// the difference (including `date1904` +1462 day serial normalization and uncached formulas).
    #[test]
    fn import_fidelity_guard_typed_grid_targets(
        date_1904 in any::<bool>(),
        include_totals in any::<bool>(),
        uncached in any::<bool>(),
        date_serial in 40_000i32..48_000i32,
        num_val in arb_number(),
    ) {
        let styles = r#"<?xml version="1.0" encoding="UTF-8"?><styleSheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><cellXfs count="2"><xf numFmtId="0"/><xf numFmtId="14" applyNumberFormat="1"/></cellXfs></styleSheet>"#;
        let mut wb = XlsxBuilder::new("Linked");
        wb.date_1904 = date_1904;
        wb.styles_xml = Some(String::from(styles));
        wb.add_row(
            1,
            false,
            vec![
                (0, true, RawCell::InlineString(String::from("Sample"))),
                (1, true, RawCell::InlineString(String::from("Date"))),
                (2, true, RawCell::InlineString(String::from("Value"))),
            ],
        );
        let raw_date = f64::from(date_serial);
        wb.add_row(
            2,
            false,
            vec![
                (0, true, RawCell::InlineString(String::from("S1"))),
                (1, true, RawCell::DateSerial { value: raw_date, style_idx: 1 }),
                (
                    2,
                    true,
                    RawCell::FormulaNumber { formula: String::from("1+1"), cached: if uncached { None } else { Some(num_val) } },
                ),
            ],
        );
        wb.add_row(
            3,
            false,
            vec![
                (0, true, RawCell::InlineString(String::from("Total"))),
                (1, true, RawCell::Number(1.0)),
                (2, true, RawCell::Number(num_val)),
            ],
        );
        let cols_xml = r#"<tableColumns count="3"><tableColumn id="1" name="Sample"/><tableColumn id="2" name="Date"/><tableColumn id="3" name="Value"/></tableColumns>"#;
        wb.table_part = Some((String::from("AssayTbl"), String::from("A1:C3"), String::from(cols_xml), 1, 1));
        wb.defined_names.push((String::from("AssayRange"), String::from("Linked!$A$1:$C$2")));

        let bytes = wb.finish();
        let grid = extract_xlsx_typed_grid(
            &bytes,
            &XlsxLinkTarget::Table { table_name: String::from("AssayTbl"), include_totals_row: include_totals },
            &XlsxExtractOptions { skip_rows: 0, header_rows: 1, has_row_titles: true, fill_merged_cells: false, include_header_row: false },
        )
        .expect("extract table grid");

        let expected_rows = if include_totals { 2 } else { 1 };
        assert_eq!(grid.rows.len(), expected_rows);
        assert_eq!(grid.headers, vec!["Date", "Value"]);
        assert_eq!(grid.row_titles[0], "S1");
        assert_eq!(grid.uncached_formula_cells, usize::from(uncached));
        assert_eq!(grid.cached_formula_cells, usize::from(!uncached));

        let expected_date = if date_1904 { raw_date + EXCEL_1904_TO_1900_DAY_OFFSET } else { raw_date };
        assert_num_eq(&grid.rows[0][0], expected_date, "typed grid date");
        if uncached {
            assert_eq!(grid.rows[0][1], Cell::empty());
            assert!(
                has_warning_matching(&grid.warnings, |w| w.kind == ImportWarningKind::MissingCachedValue && w.message.contains("C2")),
                "missing uncached formula warning in typed grid: {:?}",
                grid.warnings
            );
        } else {
            assert_num_eq(&grid.rows[0][1], num_val, "typed grid cached formula");
        }

        // Also verify single-area DefinedName resolves the exact same cell window without dropping rows/cols.
        let dn_grid = extract_xlsx_typed_grid(
            &bytes,
            &XlsxLinkTarget::DefinedName { name: String::from("AssayRange"), scope_sheet: None },
            &XlsxExtractOptions { skip_rows: 0, header_rows: 1, has_row_titles: true, fill_merged_cells: false, include_header_row: false },
        )
        .expect("extract defined name grid");
        assert_eq!(dn_grid.rows.len(), 1);
        assert_eq!(dn_grid.headers, vec!["Date", "Value"]);
        assert_num_eq(&dn_grid.rows[0][0], expected_date, "defined name date");

        if date_1904 {
            assert!(
                has_warning_matching(&grid.warnings, |w| {
                    w.message.contains("1904") || w.message.contains("1462") || w.message.contains("Date")
                }),
                "extract_xlsx_typed_grid shifted date serial {raw_date} -> {expected_date} (+1462 days) with NO ImportWarning! warnings: {:?}",
                grid.warnings
            );
        }
    }

    /// `XlsxCellType::Numeric` must never silently underflow nonzero scientific notation (e.g.
    /// `"1e-999"`, `"-1e-999"`, `"1e-324"`) to `0.0`: keep it verbatim as text with a
    /// `CoercedValue` warning, while exact zeros (`"0"`, `"-0.0"`, `"0e5"`, `"0.0e-999"`) and
    /// representable subnormals (`"5e-324"`) remain `Cell::number` with zero warnings (`F9`).
    #[test]
    fn import_fidelity_guard_numeric_underflow_and_exact_zeros(
        bad_tok in prop::sample::select(vec!["1e-999", "-1e-999", "1.5e-999", "1e-324", "1e-400", "1e999", "-1e999", "NaN", "Inf"]),
        zero_tok in prop::sample::select(vec!["0", "0.0", "-0", "-0.0", "0e5", "0.0e-999", "0E+999"]),
        use_subnormal in any::<bool>(),
    ) {
        let mut wb = XlsxBuilder::new("Underflow");
        wb.add_row(
            1,
            false,
            vec![
                (0, true, RawCell::InlineString(String::from("Bad"))),
                (1, true, RawCell::InlineString(String::from("Zero"))),
                (2, true, RawCell::InlineString(String::from("Sub"))),
                (3, true, RawCell::InlineString(String::from("Str"))),
            ],
        );
        let sub_tok = if use_subnormal { "5e-324" } else { "2.2250738585072014e-308" };
        wb.add_row(
            2,
            false,
            vec![
                (0, true, RawCell::UntypedTextInNumeric(String::from(bad_tok))),
                (1, true, RawCell::UntypedTextInNumeric(String::from(zero_tok))),
                (2, true, RawCell::UntypedTextInNumeric(String::from(sub_tok))),
                (3, true, RawCell::InlineString(String::from(bad_tok))),
            ],
        );

        let bytes = wb.finish();
        let report = import_xlsx_bytes_with_options(
            &bytes,
            &XlsxImportOptions { table_kind: Some(TableKind::MultipleVariables), ..XlsxImportOptions::default() },
        )
        .expect("import underflow workbook");
        let ds = &report.document.data_sheets[0];

        assert_cell_eq(ds.archetype.data_cell(CellCoord::new(0, 0, 0)).unwrap(), &Cell::text(bad_tok), &format!("bad={bad_tok}"));
        assert_num_eq(ds.archetype.data_cell(CellCoord::new(0, 1, 0)).unwrap(), 0.0, &format!("zero={zero_tok}"));
        let expected_sub = sub_tok.parse::<f64>().unwrap();
        assert_num_eq(ds.archetype.data_cell(CellCoord::new(0, 2, 0)).unwrap(), expected_sub, &format!("sub={sub_tok}"));
        assert_cell_eq(ds.archetype.data_cell(CellCoord::new(0, 3, 0)).unwrap(), &Cell::text(bad_tok), &format!("str={bad_tok}"));

        let coerced: Vec<&ImportWarning> = report
            .warnings
            .iter()
            .filter(|w| w.kind == ImportWarningKind::CoercedValue && w.message.contains("non-finite/non-numeric"))
            .collect();
        assert_eq!(
            coerced.len(),
            1,
            "expected exactly 1 coerced numeric warning for `{bad_tok}` (and none for `{zero_tok}` / `{sub_tok}`), got {:?}",
            report.warnings
        );
        assert!(
            coerced[0].message.contains("1 non-finite/non-numeric") && coerced[0].message.contains("A2"),
            "warning must report count 1 and cell A2 for `{bad_tok}`, got {:?}",
            coerced[0]
        );
    }
}

/// Thousands-grouped (`1,000.5e-999`, `1.000,5e-999`) and `*`-prefixed (`*1e-999`, `*-1e-999`)
/// underflow/overflow scientific literals followed by script markup must keep their `<sup>`/`<sub>`
/// tags and emit a `CoercedValue` warning, while non-numeric prose/units (`H<sub>2</sub>O`,
/// `m<sup>2</sup>`, `"Table 1<sup>a</sup>"`) and malformed thousands grouping stay flattened with
/// zero warnings (`F40`).
#[test]
fn import_fidelity_guard_grouped_and_starred_scientific_scripts() {
    let positive_cases: &[(&str, &str, &str)] = &[
        ("1,000.5e-999", "a", "superscript"),
        ("1.000,5e-999", "a", "superscript"),
        ("1,000,000e400", "a", "superscript"),
        ("1.000.000E+500", "a", "superscript"),
        ("*1e-999", "a", "superscript"),
        ("*-1e-999", "a", "superscript"),
        ("1e-999*", "a", "superscript"),
        ("*1,000.5e-999", "a", "superscript"),
        ("1,000.5e-999*", "a", "superscript"),
        ("-1,000.5E+500", "1", "subscript"),
    ];

    for use_shared_string in [false, true] {
        let mut wb = XlsxBuilder::new("GroupedSci");
        wb.add_row(1, false, vec![(0, true, RawCell::InlineString(String::from("Val")))]);
        for (idx, &(base, script_text, kind)) in positive_cases.iter().enumerate() {
            let p2 = if kind == "superscript" { ScriptPart::sup(script_text) } else { ScriptPart::sub(script_text) };
            wb.add_row(idx + 2, false, vec![(0, true, RawCell::RichScript { parts: vec![ScriptPart::plain(base), p2], use_shared_string })]);
        }
        let report = import_xlsx_bytes_with_options(
            &wb.finish(),
            &XlsxImportOptions { table_kind: Some(TableKind::MultipleVariables), ..XlsxImportOptions::default() },
        )
        .expect("import grouped/starred scientific scripts");
        let ds = &report.document.data_sheets[0];
        for (idx, &(base, script_text, kind)) in positive_cases.iter().enumerate() {
            let tag = if kind == "superscript" { "sup" } else { "sub" };
            let expected = format!("{base}<{tag}>{script_text}</{tag}>");
            let got = ds.archetype.data_cell(CellCoord::new(idx, 0, 0)).expect("script cell");
            assert_eq!(got, &Cell::text(&expected), "shared={use_shared_string} row={idx}: expected `{expected}`, got {got:?}");
        }
        assert!(
            has_warning_matching(&report.warnings, |w| {
                w.kind == ImportWarningKind::CoercedValue
                    && w.message.contains(&format!("kept {} cell(s) with superscript/subscript", positive_cases.len()))
            }),
            "shared={use_shared_string}: expected superscript/subscript warning for all {} cells, got {:?}",
            positive_cases.len(),
            report.warnings
        );
    }

    type ScriptRunSpec = (&'static str, Option<&'static str>);
    let negative_cases: &[(&[ScriptRunSpec], &str)] = &[
        (&[("H", None), ("2", Some("subscript")), ("O", None)], "H2O"),
        (&[("m", None), ("2", Some("superscript"))], "m2"),
        (&[("Table 1", None), ("a", Some("superscript"))], "Table 1a"),
        (&[("1,2.3e-999", None), ("a", Some("superscript"))], "1,2.3e-999a"),
        (&[("1,2345.6e-999", None), ("a", Some("superscript"))], "1,2345.6e-999a"),
        (&[("1234,567.8e-999", None), ("a", Some("superscript"))], "1234,567.8e-999a"),
        (&[("1,000.5.6e-999", None), ("a", Some("superscript"))], "1,000.5.6e-999a"),
        (&[("1,,000.5e-999", None), ("a", Some("superscript"))], "1,,000.5e-999a"),
        (&[("1,000,5e-999", None), ("a", Some("superscript"))], "1,000,5e-999a"),
        (&[("1.2.3e-999", None), ("a", Some("superscript"))], "1.2.3e-999a"),
    ];

    let mut wb = XlsxBuilder::new("SilentNeg");
    wb.add_row(1, false, vec![(0, true, RawCell::InlineString(String::from("Label")))]);
    for (idx, &(spec, _)) in negative_cases.iter().enumerate() {
        let parts = spec.iter().map(|&(t, script)| ScriptPart { text: t.to_owned(), script }).collect();
        wb.add_row(idx + 2, false, vec![(0, true, RawCell::RichScript { parts, use_shared_string: idx % 2 == 0 })]);
    }
    let report = import_xlsx_bytes_with_options(
        &wb.finish(),
        &XlsxImportOptions { table_kind: Some(TableKind::MultipleVariables), ..XlsxImportOptions::default() },
    )
    .expect("import negative script cases");
    let ds = &report.document.data_sheets[0];
    for (idx, &(_, expected_plain)) in negative_cases.iter().enumerate() {
        let got = ds.archetype.data_cell(CellCoord::new(idx, 0, 0)).expect("negative cell");
        assert_eq!(got, &Cell::text(expected_plain), "row={idx}: expected silent plain `{expected_plain}`, got {got:?}");
    }
    assert!(report.warnings.is_empty(), "negative cases must emit zero warnings, got {:?}", report.warnings);
}
