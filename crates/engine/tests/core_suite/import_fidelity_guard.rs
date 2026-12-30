#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Generative end-to-end `Session::execute` import-fidelity guard (`import-fidelity` bug class).
//!
//! Rule: Every value written to a file is imported unchanged, or the user is told via a warning
//! naming the difference. Each test writes ground-truth tables to one import format, runs the
//! public `Session::execute` command, and compares every imported cell, error value, exclusion,
//! row title, and header against the ground truth (never against a second import).

use std::fmt::Write as _;
use std::fs;

use crate::prelude::*;
use curvebook_format::zip::ZipWriter;

/// Deterministic SplitMix64 PRNG so failures replay identically across runs.
struct Rng(u64);

impl Rng {
    const fn new(seed: u64) -> Self {
        Self(seed)
    }

    fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn usize_range(&mut self, lo: usize, hi_exclusive: usize) -> usize {
        if hi_exclusive <= lo {
            return lo;
        }
        lo + (self.next_u64() as usize) % (hi_exclusive - lo)
    }

    fn chance(&mut self, num: usize, den: usize) -> bool {
        self.usize_range(0, den) < num
    }

    fn f64_cents(&mut self, lo_cents: i64, hi_cents: i64) -> f64 {
        let span = u64::try_from(hi_cents - lo_cents + 1).unwrap_or(1);
        let raw = lo_cents + i64::try_from(self.next_u64() % span).unwrap_or(0);
        let v = (raw as f64) / 100.0;
        if v == 0.0 { 0.0 } else { v }
    }
}

fn approx_eq(a: f64, b: f64) -> bool {
    let diff = (a - b).abs();
    let scale = a.abs().max(b.abs()).max(1.0);
    diff <= 1e-9 * scale
}

fn format_num_locale(v: f64, dec: char, group_thousands: bool) -> String {
    let neg = v < 0.0;
    let abs = v.abs();
    let raw = format!("{abs:.2}");
    let (int_part, frac_part) = raw.split_once('.').unwrap_or((&raw, "00"));
    let int_fmt = if group_thousands && int_part.len() > 3 {
        let sep = if dec == ',' { '.' } else { ',' };
        let mut out = String::new();
        for (idx, ch) in int_part.chars().enumerate() {
            let rem = int_part.len() - idx;
            if idx > 0 && rem % 3 == 0 {
                out.push(sep);
            }
            out.push(ch);
        }
        out
    } else {
        int_part.to_owned()
    };
    let sign = if neg { "-" } else { "" };
    format!("{sign}{int_fmt}{dec}{frac_part}")
}

fn quote_csv_field(s: &str, delim: char) -> String {
    if s.contains(delim) || s.contains('"') || s.contains('\n') || s.contains('\r') {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.to_owned()
    }
}

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;").replace('\'', "&apos;")
}

fn col_letters(mut idx: usize) -> String {
    let mut out = Vec::new();
    loop {
        out.push((b'A' + (idx % 26) as u8) as char);
        if idx < 26 {
            break;
        }
        idx = idx / 26 - 1;
    }
    out.into_iter().rev().collect()
}

fn warning_mentions_any(warnings: &[String], needles: &[&str]) -> bool {
    warnings.iter().any(|w| {
        let wl = w.to_ascii_lowercase();
        needles.iter().any(|n| wl.contains(&n.to_ascii_lowercase()))
    })
}

fn assert_num_cell(
    failures: &mut Vec<String>,
    ctx: &str,
    got: Option<&Cell>,
    expected: f64,
    expected_excluded: bool,
    warnings: &[String],
    warn_needles: &[&str],
) {
    let Some(cell) = got else {
        failures.push(format!("{ctx}: missing cell (expected {expected}, excl={expected_excluded})"));
        return;
    };
    match &cell.value {
        CellValue::Number(n) if approx_eq(*n, expected) => {
            if cell.excluded != expected_excluded && !warning_mentions_any(warnings, warn_needles) {
                failures
                    .push(format!("{ctx}: exclusion mismatch got={} expected={expected_excluded} (val={n}) warnings={warnings:?}", cell.excluded));
            }
        }
        other => {
            if !warning_mentions_any(warnings, warn_needles) {
                failures.push(format!(
                    "{ctx}: value mismatch got={other:?} excl={} expected={expected} excl={expected_excluded} warnings={warnings:?}",
                    cell.excluded
                ));
            }
        }
    }
}

fn assert_text_cell(
    failures: &mut Vec<String>,
    ctx: &str,
    got: Option<&Cell>,
    expected: &str,
    expected_excluded: bool,
    warnings: &[String],
    warn_needles: &[&str],
) {
    let Some(cell) = got else {
        failures.push(format!("{ctx}: missing text cell (expected {expected:?})"));
        return;
    };
    match &cell.value {
        CellValue::Text(t) if t == expected => {
            if cell.excluded != expected_excluded && !warning_mentions_any(warnings, warn_needles) {
                failures.push(format!(
                    "{ctx}: text exclusion mismatch got={} expected={expected_excluded} text={t:?} warnings={warnings:?}",
                    cell.excluded
                ));
            }
        }
        other => {
            if !warning_mentions_any(warnings, warn_needles) {
                failures.push(format!(
                    "{ctx}: text mismatch got={other:?} excl={} expected={expected:?} excl={expected_excluded} warnings={warnings:?}",
                    cell.excluded
                ));
            }
        }
    }
}

fn assert_empty_cell(failures: &mut Vec<String>, ctx: &str, got: Option<&Cell>, warnings: &[String], warn_needles: &[&str]) {
    if let Some(cell) = got
        && !cell.is_empty()
        && !warning_mentions_any(warnings, warn_needles)
    {
        failures.push(format!("{ctx}: expected empty cell, got {cell:?} warnings={warnings:?}"));
    }
}

fn finish_failures(guard_name: &str, seed: u64, failures: &[String]) {
    if !failures.is_empty() {
        let mut msg = format!("{guard_name} (seed={seed:#x}) caught {} violation(s):\n", failures.len());
        for (i, f) in failures.iter().take(25).enumerate() {
            let _ = writeln!(msg, "  [{}] {f}", i + 1);
        }
        if failures.len() > 25 {
            let _ = writeln!(msg, "  ... and {} more", failures.len() - 25);
        }
        panic!("{msg}");
    }
}

// ---------------------------------------------------------------------------
// 1. table.importCsv
// ---------------------------------------------------------------------------

#[test]
fn import_fidelity_guard_csv_new_and_replace_locales_exclusions_and_edge_values() {
    let seed = 0xC1F0_2026_0001_u64;
    let mut rng = Rng::new(seed);
    let mut failures = Vec::new();

    // A) Generative matrix: new sheet AND replace: true, dot & comma decimals, grouped thousands,
    //    asterisk exclusions, row titles, X/Y/error subcolumns (MeanSdN / MeanLowHigh).
    for case in 0..16 {
        let use_eu = case % 2 == 1;
        let use_replace = (case / 2) % 2 == 1;
        let (delim, dec, delim_str, dec_str) = if use_eu { (';', ',', ";", ",") } else { (',', '.', ",", ".") };
        let submode = if (case / 4) % 2 == 0 { "MeanSdN" } else { "MeanLowHigh" };
        let rows = rng.usize_range(2, 5);
        let group_thousands = rng.chance(3, 4);

        let mut rt_gt = Vec::new();
        let mut x_gt = Vec::new();
        let mut y_gt = Vec::new();
        let mut csv = String::new();
        let h_cols = if submode == "MeanSdN" {
            ["Row", "X", "Treat:Mean", "Treat:SD", "Treat:N"]
        } else {
            ["Row", "X", "Treat:Mean", "Treat:Low", "Treat:High"]
        };
        csv.push_str(&h_cols.iter().map(|h| quote_csv_field(h, delim)).collect::<Vec<_>>().join(&delim.to_string()));
        csv.push('\n');

        for r in 0..rows {
            let rt = format!("{:04}", 7 + r * 13);
            let x_val = rng.f64_cents(100, 50_000);
            let m_val = if group_thousands { rng.f64_cents(100_000, 999_999) } else { rng.f64_cents(-50_000, 50_000) };
            let s1_val = if submode == "MeanSdN" { rng.f64_cents(10, 500) } else { (m_val - rng.f64_cents(10, 200)).round() };
            let s2_val = if submode == "MeanSdN" { rng.usize_range(2, 12) as f64 } else { (m_val + rng.f64_cents(10, 200)).round() };
            let x_excl = rng.chance(1, 5);
            let m_excl = rng.chance(1, 4);
            let s1_excl = rng.chance(1, 5);
            let s2_excl = rng.chance(1, 6);

            let fmt_tok = |v: f64, excl: bool, grp: bool| {
                let s = format_num_locale(v, dec, grp);
                let s = if excl { format!("{s}*") } else { s };
                quote_csv_field(&s, delim)
            };
            let row_str = [
                quote_csv_field(&rt, delim),
                fmt_tok(x_val, x_excl, false),
                fmt_tok(m_val, m_excl, group_thousands),
                fmt_tok(s1_val, s1_excl, false),
                fmt_tok(s2_val, s2_excl, false),
            ]
            .join(&delim.to_string());
            csv.push_str(&row_str);
            csv.push('\n');

            rt_gt.push(rt);
            x_gt.push((x_val, x_excl));
            y_gt.push([(m_val, m_excl), (s1_val, s1_excl), (s2_val, s2_excl)]);
        }

        let mut session = Session::new();
        let target_id = "csv-target";
        if use_replace {
            ok_cmd(&mut session, "sheet.createData", json!({ "sheet_id": target_id, "kind": "Xy", "rows": 1, "cols": 1 }));
        }
        let mut params = json!({
            "sheet_id": target_id,
            "csv": csv,
            "delimiter": delim_str,
            "decimal_separator": dec_str,
            "has_header": true,
            "has_row_titles": true,
            "archetype": "Xy",
            "subcolumn_mode": submode,
        });
        if use_replace {
            params["replace"] = json!(true);
        }
        let out = ok_cmd(&mut session, "table.importCsv", params);
        let sheet = ds(&session, target_id);
        let tag = format!("csv case={case} eu={use_eu} replace={use_replace} sub={submode} grp={group_thousands}");

        let TableArchetype::Xy(xy) = &sheet.archetype else {
            failures.push(format!("{tag}: expected Xy archetype, got {:?}", sheet.archetype.kind()));
            continue;
        };
        if xy.row_titles != rt_gt {
            failures.push(format!("{tag}: row_titles mismatch got={:?} expected={rt_gt:?}", xy.row_titles));
        }
        for r in 0..rows {
            let (xv, xe) = x_gt[r];
            assert_num_cell(&mut failures, &format!("{tag} r{r}.x"), xy.x_cells.get(r).and_then(|row| row.first()), xv, xe, &out.warnings, &["x"]);
            for (s, &(yv, ye)) in y_gt[r].iter().enumerate() {
                assert_num_cell(
                    &mut failures,
                    &format!("{tag} r{r}.y[{s}]"),
                    xy.data_sets.first().and_then(|d| d.cells.get(r)).and_then(|row| row.get(s)),
                    yv,
                    ye,
                    &out.warnings,
                    &["coerced", "subcolumn", "dropped", "excluded", "precision", "parse"],
                );
            }
        }
    }

    // B) Leading-zero text identifiers in untyped MultipleVariables (new, replace: true, replace: false).
    for (mode, precreate, use_replace) in [("new", false, false), ("replace", true, true), ("existing", true, false)] {
        let mut session = Session::new();
        let target_id = "csv-mv";
        if precreate {
            ok_cmd(&mut session, "sheet.createData", json!({ "sheet_id": target_id, "kind": "MultipleVariables", "rows": 1, "cols": 1 }));
        }
        let csv = "SampleID,Value,Zeros\n00123,12.5,0\n0007,25.0,-0\n0042,37.5*,0.5\n+0042,50.0,0e3\n";
        let mut params = json!({ "sheet_id": target_id, "csv": csv, "has_header": true, "replace": use_replace });
        if !precreate || use_replace {
            params["archetype"] = json!("MultipleVariables");
        }
        let out = ok_cmd(&mut session, "table.importCsv", params);
        let sheet = ds(&session, target_id);
        let tag = format!("csv-mv mode={mode}");
        let TableArchetype::MultipleVariables(mv) = &sheet.archetype else {
            failures.push(format!("{tag}: expected MultipleVariables"));
            continue;
        };
        let cell = |c: usize, r: usize| mv.variables.get(c).and_then(|v| v.cells.get(r));
        if mv.variables.first().map(|v| v.role) != Some(VariableRole::Categorical) {
            failures.push(format!("{tag}: expected SampleID role Categorical, got {:?}", mv.variables.first().map(|v| v.role)));
        }
        for (r, id_str) in ["00123", "0007", "0042", "+0042"].iter().enumerate() {
            assert_text_cell(&mut failures, &format!("{tag} r{r}.id"), cell(0, r), id_str, false, &out.warnings, &[]);
        }
        assert_num_cell(&mut failures, &format!("{tag} r2.val"), cell(1, 2), 37.5, true, &out.warnings, &["excluded"]);
        if mv.variables.get(2).map(|v| v.role) != Some(VariableRole::Continuous) {
            failures.push(format!("{tag}: Zeros column must stay Continuous, got {:?}", mv.variables.get(2).map(|v| v.role)));
        }
        for (r, z) in [0.0, -0.0, 0.5, 0.0].iter().enumerate() {
            assert_num_cell(&mut failures, &format!("{tag} r{r}.zero"), cell(2, r), *z, false, &out.warnings, &[]);
        }
    }

    // C) convert_x_time_unit (`seconds`, `minutes`, `hours`) against exact numeric ground truth.
    for (unit, expected_x) in [("seconds", [0.0_f64, 90.0, 5430.0]), ("minutes", [0.0_f64, 1.5, 90.5]), ("hours", [0.0_f64, 0.025, 90.5 / 60.0])] {
        let mut session = Session::new();
        let out = ok_cmd(
            &mut session,
            "table.importCsv",
            json!({
                "sheet_id": "csv-time",
                "csv": "Elapsed,Signal\n0:00,10\n1:30,20\n1:30:30,30\n",
                "has_header": true,
                "archetype": "Xy",
                "convert_x_time_unit": unit,
            }),
        );
        let TableArchetype::Xy(xy) = &ds(&session, "csv-time").archetype else {
            failures.push(format!("csv-time unit={unit}: expected Xy"));
            continue;
        };
        for (r, &ex) in expected_x.iter().enumerate() {
            assert_num_cell(
                &mut failures,
                &format!("csv-time unit={unit} r{r}.x"),
                xy.x_cells.get(r).and_then(|row| row.first()),
                ex,
                false,
                &out.warnings,
                &["elapsed", "time"],
            );
        }
    }

    // D) Scientific underflow `1e-999` (new + replace: true): must not silently become `0.0`.
    for use_replace in [false, true] {
        let mut session = Session::new();
        let target_id = "csv-underflow";
        if use_replace {
            ok_cmd(&mut session, "sheet.createData", json!({ "sheet_id": target_id, "kind": "Column", "rows": 1, "cols": 1 }));
        }
        let out = ok_cmd(
            &mut session,
            "table.importCsv",
            json!({
                "sheet_id": target_id,
                "csv": "V\n1e-999\n2.5\n",
                "has_header": true,
                "archetype": "Column",
                "replace": use_replace,
            }),
        );
        let cell = ds(&session, target_id).cell(CellCoord::new(0, 0, 0));
        if matches!(cell.map(|c| &c.value), Some(CellValue::Number(n)) if *n == 0.0)
            && !warning_mentions_any(&out.warnings, &["underflow", "1e-999", "zero", "precision", "subnormal", "overflow"])
        {
            failures.push(format!("csv-underflow replace={use_replace}: `1e-999` silently became 0.0 without warning; warnings={:?}", out.warnings));
        }
    }

    finish_failures("import_fidelity_guard_csv", seed, &failures);
}

// ---------------------------------------------------------------------------
// 2. table.importXlsx
// ---------------------------------------------------------------------------

enum XlsxCell<'a> {
    Empty,
    Num(f64),
    NumRaw(&'a str),
    Str(String),
    Script { base: &'a str, script: &'a str, kind: &'static str },
    DateSerial { serial: f64, style_idx: usize },
    Formula { expr: &'a str, cached: f64 },
    Error(&'a str),
}

fn build_xlsx_bytes(sheet_name: &str, date1904: bool, rows: &[Vec<XlsxCell<'_>>]) -> Vec<u8> {
    const MAIN: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
    const REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
    const PKG: &str = "http://schemas.openxmlformats.org/package/2006/relationships";

    let mut body = String::new();
    for (r, row) in rows.iter().enumerate() {
        let _ = write!(body, r#"<row r="{}">"#, r + 1);
        for (c, cell) in row.iter().enumerate() {
            let addr = format!("{}{}", col_letters(c), r + 1);
            match cell {
                XlsxCell::Empty => {}
                XlsxCell::Num(v) => {
                    let _ = write!(body, r#"<c r="{addr}"><v>{v}</v></c>"#);
                }
                XlsxCell::NumRaw(raw) => {
                    let _ = write!(body, r#"<c r="{addr}"><v>{raw}</v></c>"#);
                }
                XlsxCell::Str(s) => {
                    let _ = write!(body, r#"<c r="{addr}" t="inlineStr"><is><t>{}</t></is></c>"#, xml_escape(s));
                }
                XlsxCell::Script { base, script, kind } => {
                    let _ = write!(
                        body,
                        r#"<c r="{addr}" t="inlineStr"><is><r><t>{}</t></r><r><rPr><vertAlign val="{kind}"/></rPr><t>{}</t></r></is></c>"#,
                        xml_escape(base),
                        xml_escape(script)
                    );
                }
                XlsxCell::DateSerial { serial, style_idx } => {
                    let _ = write!(body, r#"<c r="{addr}" s="{style_idx}"><v>{serial}</v></c>"#);
                }
                XlsxCell::Formula { expr, cached } => {
                    let _ = write!(body, r#"<c r="{addr}"><f>{}</f><v>{cached}</v></c>"#, xml_escape(expr));
                }
                XlsxCell::Error(err) => {
                    let _ = write!(body, r#"<c r="{addr}" t="e"><v>{}</v></c>"#, xml_escape(err));
                }
            }
        }
        body.push_str("</row>");
    }

    let wb_pr = if date1904 { r#"<workbookPr date1904="1"/>"# } else { "" };
    let styles = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<styleSheet xmlns="{MAIN}">
  <numFmts count="3">
    <numFmt numFmtId="164" formatCode="yyyy-mm-dd"/>
    <numFmt numFmtId="165" formatCode="hh:mm:ss"/>
    <numFmt numFmtId="166" formatCode="0000"/>
  </numFmts>
  <cellXfs count="4">
    <xf numFmtId="0"/>
    <xf numFmtId="164" applyNumberFormat="1"/>
    <xf numFmtId="165" applyNumberFormat="1"/>
    <xf numFmtId="166" applyNumberFormat="1"/>
  </cellXfs>
</styleSheet>"#
    );
    let wb = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<workbook xmlns="{MAIN}" xmlns:r="{REL}">{wb_pr}<sheets><sheet name="{}" sheetId="1" r:id="rId1"/></sheets></workbook>"#,
        xml_escape(sheet_name)
    );
    let wb_rels = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<Relationships xmlns="{PKG}">
  <Relationship Id="rId1" Type="{REL}/worksheet" Target="worksheets/sheet1.xml"/>
  <Relationship Id="rId2" Type="{REL}/styles" Target="styles.xml"/>
</Relationships>"#
    );
    let sheet_xml = format!(r#"<?xml version="1.0" encoding="UTF-8"?><worksheet xmlns="{MAIN}"><sheetData>{body}</sheetData></worksheet>"#);
    let root_rels = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<Relationships xmlns="{PKG}">
  <Relationship Id="rId1" Type="{REL}/officeDocument" Target="xl/workbook.xml"/>
</Relationships>"#
    );

    let mut zw = ZipWriter::new();
    for (name, content) in [
        ("_rels/.rels", root_rels),
        ("xl/workbook.xml", wb),
        ("xl/_rels/workbook.xml.rels", wb_rels),
        ("xl/styles.xml", styles),
        ("xl/worksheets/sheet1.xml", sheet_xml),
    ] {
        zw.add_file(name, content.into_bytes()).unwrap();
    }
    zw.finish().unwrap()
}

#[test]
fn import_fidelity_guard_xlsx_numeric_sparse_dates_scripts_formulas_and_link() {
    let seed = 0xC1F0_2026_0002_u64;
    let mut rng = Rng::new(seed);
    let mut failures = Vec::new();
    let ws = TempWorkspace::new("if-guard-xlsx");

    for case in 0..8 {
        let date1904 = case % 2 == 1;
        let keep_link = (case / 2) % 2 == 1;
        let num_a = rng.f64_cents(-10_000, 50_000);
        let num_b = rng.f64_cents(100, 90_000);
        let cached_f = ((num_a + num_b) * 100.0).round() / 100.0;
        let expected_date = "2024-03-15";
        // Serial for 2024-03-15: 1900 epoch (with Lotus leap bug) = 45366; 1904 epoch = 43904.
        let date_serial = if date1904 { 43904.0 } else { 45366.0 };

        let rows = vec![
            vec![
                XlsxCell::Str(String::from("Date")),
                XlsxCell::DateSerial { serial: 0.375, style_idx: 2 }, // 09:00:00 time-only header
                XlsxCell::Str(String::from("Script")),
                XlsxCell::Str(String::from("Formula")),
                XlsxCell::Str(String::from("Edge")),
                XlsxCell::Str(String::from("SampleID")),
            ],
            vec![
                XlsxCell::DateSerial { serial: date_serial, style_idx: 1 },
                XlsxCell::Num(num_a),
                XlsxCell::Script { base: "10", script: "3", kind: "superscript" },
                XlsxCell::Formula { expr: "B2+1", cached: cached_f },
                XlsxCell::Str(format!("{num_b:.2}*")),
                XlsxCell::NumRaw("00123"),
            ],
            vec![
                XlsxCell::Empty,
                XlsxCell::Error("#DIV/0!"),
                XlsxCell::Script { base: "H", script: "2", kind: "subscript" },
                XlsxCell::NumRaw("1e-999"),
                XlsxCell::Empty,
                XlsxCell::DateSerial { serial: 42.0, style_idx: 3 },
            ],
        ];
        let bytes = build_xlsx_bytes("Data", date1904, &rows);
        let path = ws.workdir.join(format!("guard_{case}.xlsx"));
        fs::write(&path, &bytes).unwrap();

        let mut session =
            Session::from_document(ProjectDocument::new("XLSX Guard").unwrap()).with_path_policy(ExternalPathPolicy::workdir(&ws.workdir).unwrap());
        let out = ok_cmd(
            &mut session,
            "table.importXlsx",
            json!({
                "path": path.display().to_string(),
                "archetype": "MultipleVariables",
                "has_header": true,
                "link": keep_link,
            }),
        );
        let sid = out.payload["imported_sheet_ids"][0].as_str().unwrap().to_owned();
        let tag = format!("xlsx case={case} date1904={date1904} link={keep_link}");

        let check_sheet = |failures: &mut Vec<String>, s: &Session, warnings: &[String], phase: &str| {
            let sheet = ds(s, &sid);
            let TableArchetype::MultipleVariables(mv) = &sheet.archetype else {
                failures.push(format!("{tag} {phase}: expected MultipleVariables"));
                return;
            };
            // Time-only header col 1 must be `09:00:00` or warn if raw serial `0.375` leaks.
            let h1 = mv.variables.get(1).map(|v| v.title.as_str()).unwrap_or("");
            if !h1.contains("09:00") && !warning_mentions_any(warnings, &["time", "header", "09:00", "0.375"]) {
                failures.push(format!("{tag} {phase}: time-only header lost/raw got={h1:?} warnings={warnings:?}"));
            }
            // Date cell col 0 row 0.
            let d0 = mv.variables.first().and_then(|v| v.cells.first());
            match d0.map(|c| &c.value) {
                Some(CellValue::Text(t)) if t.contains(expected_date) => {}
                Some(CellValue::Number(n)) if approx_eq(*n, date_serial) => {
                    if !warning_mentions_any(warnings, &["date", "serial", "1904"]) {
                        failures
                            .push(format!("{tag} {phase}: date serial {n} not formatted as {expected_date} without warning; warnings={warnings:?}"));
                    }
                }
                other => {
                    if !warning_mentions_any(warnings, &["date", "1904", "serial"]) {
                        failures.push(format!("{tag} {phase}: date mismatch got={other:?} expected={expected_date} warnings={warnings:?}"));
                    }
                }
            }
            let mv_cell = |c: usize, r: usize| mv.variables.get(c).and_then(|v| v.cells.get(r));
            // Numeric cell col 1 row 0 & formula cached value col 3 row 0.
            assert_num_cell(failures, &format!("{tag} {phase} r0.c1"), mv_cell(1, 0), num_a, false, warnings, &["coerced"]);
            assert_num_cell(failures, &format!("{tag} {phase} r0.c3(formula)"), mv_cell(3, 0), cached_f, false, warnings, &["formula"]);
            // Superscript run col 2 row 0 & subscript run col 2 row 1.
            assert_text_cell(
                failures,
                &format!("{tag} {phase} r0.c2(sup)"),
                mv_cell(2, 0),
                "10<sup>3</sup>",
                false,
                warnings,
                &["superscript", "subscript"],
            );
            assert_text_cell(
                failures,
                &format!("{tag} {phase} r1.c2(sub)"),
                mv_cell(2, 1),
                "H<sub>2</sub>",
                false,
                warnings,
                &["superscript", "subscript"],
            );
            // Asterisk exclusion col 4 row 0 & sparse gaps col 0/4 row 1.
            assert_num_cell(failures, &format!("{tag} {phase} r0.c4(excl)"), mv_cell(4, 0), num_b, true, warnings, &["excluded", "text", "*"]);
            assert_empty_cell(failures, &format!("{tag} {phase} r1.c0(sparse)"), mv_cell(0, 1), warnings, &[]);
            assert_empty_cell(failures, &format!("{tag} {phase} r1.c4(sparse)"), mv_cell(4, 1), warnings, &[]);
            // Formula error `#DIV/0!` col 1 row 1 must warn.
            if !warning_mentions_any(warnings, &["#DIV/0!", "error"]) {
                failures.push(format!("{tag} {phase}: `#DIV/0!` error cell not reported in warnings={warnings:?}"));
            }
            // Scientific underflow `1e-999` col 3 row 1 must not silently become `0.0`.
            if matches!(mv_cell(3, 1).map(|c| &c.value), Some(CellValue::Number(n)) if *n == 0.0)
                && !warning_mentions_any(warnings, &["underflow", "1e-999", "zero", "precision", "subnormal", "overflow"])
            {
                failures.push(format!("{tag} {phase}: `1e-999` silently became 0.0 without warning; warnings={warnings:?}"));
            }
            // Leading-zero MV IDs (raw `<v>00123</v>` + `formatCode="0000"` `42` -> `"0042"`) stay Text across import and link refresh.
            assert_text_cell(failures, &format!("{tag} {phase} r0.c5(lz)"), mv_cell(5, 0), "00123", false, warnings, &[]);
            assert_text_cell(failures, &format!("{tag} {phase} r1.c5(lz)"), mv_cell(5, 1), "0042", false, warnings, &[]);
            if mv.variables.get(5).map(|v| v.role) != Some(VariableRole::Categorical) {
                failures.push(format!("{tag} {phase}: SampleID role expected Categorical, got {:?}", mv.variables.get(5).map(|v| v.role)));
            }
        };

        check_sheet(&mut failures, &session, &out.warnings, "import");
        if keep_link {
            let ref_out = ok_cmd(&mut session, "project.recalculate", json!({ "include_external_links": true }));
            check_sheet(&mut failures, &session, &ref_out.warnings, "refresh");
        }
    }

    finish_failures("import_fidelity_guard_xlsx", seed, &failures);
}

// ---------------------------------------------------------------------------
// 3. table.importPzfx
// ---------------------------------------------------------------------------

#[test]
fn import_fidelity_guard_pzfx_scripts_asym_errors_exclusions_mv_labels_and_underflow() {
    let seed = 0xC1F0_2026_0003_u64;
    let mut rng = Rng::new(seed);
    let mut failures = Vec::new();

    for case in 0..8 {
        let (yfmt, expected_mode) = match case % 4 {
            0 => ("low-high", SubcolumnMode::MeanLowHigh),
            1 => ("upper-lower-limits", SubcolumnMode::UpperLowerLimits),
            2 => ("median-iqr", SubcolumnMode::MedianIqr),
            _ => ("plus-minus", SubcolumnMode::MeanLowHigh),
        };
        let rows = rng.usize_range(2, 4);
        let mut x_gt = Vec::new();
        let mut y_gt = Vec::new();
        let mut x_xml = String::new();
        let mut y_s0 = String::new();
        let mut y_s1 = String::new();
        let mut y_s2 = String::new();

        for r in 0..rows {
            let x = rng.f64_cents(100, 10_000);
            let m = rng.f64_cents(2_000, 8_000);
            let lo = if yfmt == "plus-minus" {
                rng.f64_cents(50, 500)
            } else if yfmt == "low-high" {
                rng.f64_cents(50, 400)
            } else {
                rng.f64_cents(1_000, 1_900)
            };
            let hi = if yfmt == "plus-minus" {
                lo
            } else if yfmt == "low-high" {
                rng.f64_cents(500, 900)
            } else {
                rng.f64_cents(8_100, 9_500)
            };
            let xe = r == 0 && rng.chance(1, 2);
            let me = rng.chance(1, 3);
            let le = rng.chance(1, 3);
            let he = yfmt != "plus-minus" && rng.chance(1, 3);

            let attr = |e: bool| if e { r#" Excluded="1""# } else { "" };
            let _ = write!(x_xml, "<d{}>{x:.2}</d>", attr(xe));
            let _ = write!(y_s0, "<d{}>{m:.2}</d>", attr(me));
            // `.pzfx` `upper-lower-limits` natively stores `[Center, Upper, Lower]`; CurveBook normalizes to `[Center, Lower, Upper]`.
            if yfmt == "upper-lower-limits" {
                let _ = write!(y_s1, "<d{}>{hi:.2}</d>", attr(he));
                let _ = write!(y_s2, "<d{}>{lo:.2}</d>", attr(le));
            } else {
                let _ = write!(y_s1, "<d{}>{lo:.2}</d>", attr(le));
                if yfmt != "plus-minus" {
                    let _ = write!(y_s2, "<d{}>{hi:.2}</d>", attr(he));
                }
            }
            x_gt.push((x, xe));
            y_gt.push([(m, me), (lo, le), (hi, if yfmt == "plus-minus" { le } else { he })]);
        }

        let subcols_attr = if yfmt == "plus-minus" { "2" } else { "3" };
        let third_sub = if yfmt == "plus-minus" { String::new() } else { format!("<Subcolumn>{y_s2}</Subcolumn>") };
        let xml = format!(
            concat!(
                "<?xml version=\"1.0\" encoding=\"UTF-8\"?>",
                "<PrismFile><TableSequence>",
                "<Table ID=\"xy-guard\" TableType=\"XY\" YFormat=\"{yfmt}\">",
                "<Title>Asym Errors</Title>",
                "<XColumn><Title>Dose</Title><Subcolumn>{x_xml}</Subcolumn></XColumn>",
                "<YColumn Subcolumns=\"{subcols_attr}\"><Title>Resp</Title>",
                "<Subcolumn>{y_s0}</Subcolumn><Subcolumn>{y_s1}</Subcolumn>{third_sub}</YColumn>",
                "</Table>",
                "<Table ID=\"mv-guard\" TableType=\"MultipleVariables\" ExtTableType=\"MultipleVariables\">",
                "<Title>MV Labels</Title>",
                "<YColumn MVType=\"Label\" Subcolumns=\"1\"><Title>Barcode</Title>",
                "<Subcolumn><d>00123</d><d Excluded=\"1\">0007</d><d>0042</d></Subcolumn></YColumn>",
                "<YColumn MVType=\"Continues\" Subcolumns=\"1\"><Title>Conc</Title>",
                "<Subcolumn><d>10<Font Super=\"1\">3</Font></d><d>2.5<sup>-3</sup></d><d>1e-999</d></Subcolumn></YColumn>",
                "</Table>",
                "</TableSequence></PrismFile>"
            ),
            yfmt = yfmt,
            x_xml = x_xml,
            subcols_attr = subcols_attr,
            y_s0 = y_s0,
            y_s1 = y_s1,
            third_sub = third_sub,
        );

        let mut session = Session::new();
        let out = ok_cmd(&mut session, "table.importPzfx", json!({ "xml": xml }));
        let tag = format!("pzfx case={case} yfmt={yfmt}");

        let xy_sheet = session.document().data_sheets.iter().find(|s| s.title == "Asym Errors");
        let Some(xy_sheet) = xy_sheet else {
            failures.push(format!("{tag}: missing imported XY sheet"));
            continue;
        };
        let TableArchetype::Xy(xy) = &xy_sheet.archetype else {
            failures.push(format!("{tag}: expected XY archetype"));
            continue;
        };
        if xy.y_subcolumn_mode != expected_mode {
            failures.push(format!("{tag}: subcolumn_mode got={:?} expected={expected_mode:?}", xy.y_subcolumn_mode));
        }
        for r in 0..rows {
            assert_num_cell(
                &mut failures,
                &format!("{tag} r{r}.x"),
                xy.x_cells.get(r).and_then(|row| row.first()),
                x_gt[r].0,
                x_gt[r].1,
                &out.warnings,
                &["excluded", "xy-guard"],
            );
            for (s, &(yv, ye)) in y_gt[r].iter().enumerate() {
                assert_num_cell(
                    &mut failures,
                    &format!("{tag} r{r}.y[{s}]"),
                    xy.data_sets.first().and_then(|d| d.cells.get(r)).and_then(|row| row.get(s)),
                    yv,
                    ye,
                    &out.warnings,
                    &["PlusMinus", "duplicated", "low-high", "error", "subcolumn"],
                );
            }
        }

        let mv_sheet = session.document().data_sheets.iter().find(|s| s.title == "MV Labels");
        let Some(mv_sheet) = mv_sheet else {
            failures.push(format!("{tag}: missing imported MV sheet"));
            continue;
        };
        let TableArchetype::MultipleVariables(mv) = &mv_sheet.archetype else {
            failures.push(format!("{tag}: expected MultipleVariables archetype"));
            continue;
        };
        for (r, expected, excl) in [(0, "00123", false), (1, "0007", true), (2, "0042", false)] {
            assert_text_cell(
                &mut failures,
                &format!("{tag} mv.label.r{r}"),
                mv.variables.first().and_then(|v| v.cells.get(r)),
                expected,
                excl,
                &out.warnings,
                &["leading", "00123", "0007", "0042"],
            );
        }
        // Superscript inside numeric cell (`<Font Super="1">` and `<sup>`) must not be joined into `103` or `2.5-3`!
        let c0 = mv.variables.get(1).and_then(|v| v.cells.first());
        if matches!(c0.map(|c| &c.value), Some(CellValue::Number(n)) if approx_eq(*n, 103.0)) {
            failures.push(format!("{tag}: `10<Font Super=\"1\">3</Font>` was flattened into number 103; warnings={:?}", out.warnings));
        } else {
            assert_text_cell(
                &mut failures,
                &format!("{tag} mv.conc.r0(FontSuper)"),
                c0,
                "10<sup>3</sup>",
                false,
                &out.warnings,
                &["superscript", "10^3", "103", "Font", "formatting"],
            );
        }
        let c1 = mv.variables.get(1).and_then(|v| v.cells.get(1));
        assert_text_cell(
            &mut failures,
            &format!("{tag} mv.conc.r1(sup)"),
            c1,
            "2.5<sup>-3</sup>",
            false,
            &out.warnings,
            &["superscript", "2.5", "formatting"],
        );
        // `1e-999` underflow check.
        let c2 = mv.variables.get(1).and_then(|v| v.cells.get(2));
        if matches!(c2.map(|c| &c.value), Some(CellValue::Number(n)) if *n == 0.0)
            && !warning_mentions_any(&out.warnings, &["underflow", "1e-999", "zero", "precision", "subnormal", "overflow"])
        {
            failures.push(format!("{tag}: `1e-999` silently became 0.0 without warning; warnings={:?}", out.warnings));
        }
    }

    finish_failures("import_fidelity_guard_pzfx", seed, &failures);
}

// ---------------------------------------------------------------------------
// 4. table.importPrism (external ID-indexed `.prism` archive)
// ---------------------------------------------------------------------------

fn add_zip_json(zw: &mut ZipWriter, name: &str, v: &Value) {
    zw.add_file(name, serde_json::to_vec(v).unwrap()).unwrap();
}

#[test]
fn import_fidelity_guard_prism_archive_xy_high_low_mv_attrs_survival_date_se_and_underflow() {
    let seed = 0xC1F0_2026_0004_u64;
    let mut rng = Rng::new(seed);
    let mut failures = Vec::new();

    for case in 0..4 {
        let mut zw = ZipWriter::new();
        add_zip_json(
            &mut zw,
            "document.json",
            &json!({
                "sheets": { "data": ["s-xy", "s-mv", "s-surv"] },
                "sheetAttributesMap": {
                    "s-xy": { "title": "XY HighLow" },
                    "s-mv": { "title": "MV Attrs" },
                    "s-surv": { "title": "Surv DateSE" }
                }
            }),
        );

        // Sheet 1: XY with y_high_low ([0: Center, 1: +Err, 2: -Err] -> CurveBook [0: Mean, 1: -Err, 2: +Err]),
        // EXCLUDED cellAttributes on X and Y subcolumns, and `1e-999`.
        let m0 = rng.f64_cents(1_000, 5_000);
        let up0 = rng.f64_cents(100, 400);
        let lo0 = rng.f64_cents(500, 900);
        let m1 = rng.f64_cents(6_000, 9_000);
        let up1 = rng.f64_cents(200, 600);
        let lo1 = rng.f64_cents(100, 300);

        add_zip_json(
            &mut zw,
            "data/sheets/s-xy/sheet.json",
            &json!({
                "uid": "s-xy",
                "title": "XY HighLow",
                "table": {
                    "uid": "t-xy",
                    "format": "xy",
                    "dataFormat": "y_high_low",
                    "xDataSet": "ds-xy-x",
                    "xDataSetFormat": "y_single",
                    "dataSets": ["ds-xy-y"]
                }
            }),
        );
        add_zip_json(
            &mut zw,
            "data/sets/ds-xy-x.json",
            &json!({
                "@class": "DataSet",
                "uid": "ds-xy-x",
                "title": "Dose",
                "format": "y_single",
                "replicates": [{
                    "valueType": "real",
                    "cellAttributes": [{ "rows": "1", "attributes": ["EXCLUDED"] }]
                }]
            }),
        );
        add_zip_json(
            &mut zw,
            "data/sets/ds-xy-y.json",
            &json!({
                "@class": "DataSet",
                "uid": "ds-xy-y",
                "title": "Response",
                "format": "y_high_low",
                "replicates": [
                    { "valueType": "real", "cellAttributes": [{ "rows": "0", "attributes": ["EXCLUDED"] }] },
                    { "valueType": "real" },
                    { "valueType": "real", "cellAttributes": [{ "rows": "1", "attributes": ["EXCLUDED"] }] }
                ]
            }),
        );
        // CSV cols: X, Mean, +Err (sub 1), -Err (sub 2)
        let xy_csv = format!("1.0,{m0:.2},{up0:.2},{lo0:.2}\n2.0,{m1:.2},{up1:.2},{lo1:.2}\n3.0,1e-999,0.50,0.25\n");
        zw.add_file("data/tables/t-xy/data.csv", xy_csv.into_bytes()).unwrap();

        // Sheet 2: MultipleVariables with VariableDataSet cellAttributes (NUMERIC default, EXCLUDED, leading-zero string).
        add_zip_json(
            &mut zw,
            "data/sheets/s-mv/sheet.json",
            &json!({
                "uid": "s-mv",
                "title": "MV Attrs",
                "table": {
                    "uid": "t-mv",
                    "format": "multivariable",
                    "dataFormat": "y_single",
                    "dataSets": ["ds-mv-id", "ds-mv-val"]
                }
            }),
        );
        add_zip_json(
            &mut zw,
            "data/sets/ds-mv-id.json",
            &json!({
                "@class": "VariableDataSet",
                "uid": "ds-mv-id",
                "title": "SampleID",
                "format": "text",
                "replicates": [{
                    "valueType": "string",
                    "cellAttributes": [{ "rows": "1", "attributes": ["EXCLUDED"] }]
                }]
            }),
        );
        add_zip_json(
            &mut zw,
            "data/sets/ds-mv-val.json",
            &json!({
                "@class": "VariableDataSet",
                "uid": "ds-mv-val",
                "title": "Reading",
                "format": "y_single",
                "commonAttributes": ["NUMERIC"],
                "replicates": [{
                    "valueType": "real",
                    "cellAttributes": [
                        { "rows": "0", "attributes": ["EXCLUDED", "NUMERIC"] },
                        { "rows": "2", "attributes": ["SCI_NOTATION", "NUMERIC"] }
                    ]
                }]
            }),
        );
        let v0 = rng.f64_cents(100, 9_999);
        let v1 = rng.f64_cents(100, 9_999);
        let mv_csv = format!("00123,{v0:.2}\n0007,{v1:.2}\n0042,1e-999\n");
        zw.add_file("data/tables/t-mv/data.csv", mv_csv.into_bytes()).unwrap();

        // Sheet 3: Survival with date_se X format (2 X cols) + CENSORED row.
        add_zip_json(
            &mut zw,
            "data/sheets/s-surv/sheet.json",
            &json!({
                "uid": "s-surv",
                "title": "Surv DateSE",
                "table": {
                    "uid": "t-surv",
                    "format": "survival",
                    "dataFormat": "y_single",
                    "xDataSet": "ds-surv-x",
                    "xDataSetFormat": "date_se",
                    "dataSets": ["ds-surv-c"]
                }
            }),
        );
        add_zip_json(
            &mut zw,
            "data/sets/ds-surv-x.json",
            &json!({
                "@class": "DataSet",
                "uid": "ds-surv-x",
                "title": "Elapsed",
                "format": "date_se",
                "dateTimeUnits": "days",
                "replicates": [{ "valueType": "real" }, { "valueType": "real" }]
            }),
        );
        add_zip_json(
            &mut zw,
            "data/sets/ds-surv-c.json",
            &json!({
                "@class": "DataSet",
                "uid": "ds-surv-c",
                "title": "CohortA",
                "format": "y_single",
                "replicates": [{
                    "valueType": "int",
                    "cellAttributes": [{ "rows": "1", "attributes": ["CENSORED"] }]
                }]
            }),
        );
        let surv_csv = "5,0.5,1\n10,1.0,\n15,1.5,1\n";
        zw.add_file("data/tables/t-surv/data.csv", surv_csv.as_bytes().to_vec()).unwrap();

        let bytes = zw.finish().unwrap();
        let b64 = encode_base64(&bytes);
        let mut session = Session::new();
        let out = ok_cmd(&mut session, "table.importPrism", json!({ "bytes_base64": b64 }));
        let tag = format!("archive case={case}");

        // Verify XY y_high_low swap + exclusions + 1e-999.
        if let Some(xy_ds) = session.document().data_sheets.iter().find(|s| s.title == "XY HighLow") {
            let TableArchetype::Xy(xy) = &xy_ds.archetype else {
                failures.push(format!("{tag}: expected XY archetype"));
                continue;
            };
            if xy.y_subcolumn_mode != SubcolumnMode::MeanLowHigh {
                failures.push(format!("{tag}: expected MeanLowHigh, got {:?}", xy.y_subcolumn_mode));
            }
            assert_num_cell(&mut failures, &format!("{tag} xy.x.r0"), xy.x_cells.first().and_then(|r| r.first()), 1.0, false, &out.warnings, &[]);
            assert_num_cell(
                &mut failures,
                &format!("{tag} xy.x.r1"),
                xy.x_cells.get(1).and_then(|r| r.first()),
                2.0,
                true,
                &out.warnings,
                &["excluded"],
            );
            // Swapped: sub 1 = -Err (lo), sub 2 = +Err (up)
            assert_num_cell(&mut failures, &format!("{tag} xy.y.r0[0]"), xy.data_sets[0].cells[0].first(), m0, true, &out.warnings, &["excluded"]);
            assert_num_cell(&mut failures, &format!("{tag} xy.y.r0[1]"), xy.data_sets[0].cells[0].get(1), lo0, false, &out.warnings, &["swap"]);
            assert_num_cell(&mut failures, &format!("{tag} xy.y.r0[2]"), xy.data_sets[0].cells[0].get(2), up0, false, &out.warnings, &["swap"]);
            assert_num_cell(&mut failures, &format!("{tag} xy.y.r1[0]"), xy.data_sets[0].cells[1].first(), m1, false, &out.warnings, &[]);
            assert_num_cell(&mut failures, &format!("{tag} xy.y.r1[1]"), xy.data_sets[0].cells[1].get(1), lo1, true, &out.warnings, &["excluded"]);
            assert_num_cell(&mut failures, &format!("{tag} xy.y.r1[2]"), xy.data_sets[0].cells[1].get(2), up1, false, &out.warnings, &[]);
            if matches!(xy.data_sets[0].cells[2].first().map(|c| &c.value), Some(CellValue::Number(n)) if *n == 0.0)
                && !warning_mentions_any(&out.warnings, &["underflow", "1e-999", "zero", "precision", "subnormal", "overflow"])
            {
                failures.push(format!("{tag} xy.y.r2[0]: `1e-999` silently became 0.0 without warning; warnings={:?}", out.warnings));
            }
        } else {
            failures.push(format!("{tag}: missing XY HighLow sheet; warnings={:?}", out.warnings));
        }

        // Verify MV VariableDataSet attrs + leading zeros + 1e-999.
        if let Some(mv_ds) = session.document().data_sheets.iter().find(|s| s.title == "MV Attrs") {
            let TableArchetype::MultipleVariables(mv) = &mv_ds.archetype else {
                failures.push(format!("{tag}: expected MV archetype"));
                continue;
            };
            assert_text_cell(&mut failures, &format!("{tag} mv.id.r0"), mv.variables[0].cells.first(), "00123", false, &out.warnings, &["leading"]);
            assert_text_cell(&mut failures, &format!("{tag} mv.id.r1"), mv.variables[0].cells.get(1), "0007", true, &out.warnings, &["excluded"]);
            assert_num_cell(&mut failures, &format!("{tag} mv.val.r0"), mv.variables[1].cells.first(), v0, true, &out.warnings, &["excluded"]);
            assert_num_cell(&mut failures, &format!("{tag} mv.val.r1"), mv.variables[1].cells.get(1), v1, false, &out.warnings, &[]);
            if matches!(mv.variables[1].cells.get(2).map(|c| &c.value), Some(CellValue::Number(n)) if *n == 0.0)
                && !warning_mentions_any(&out.warnings, &["underflow", "1e-999", "zero", "precision", "subnormal", "overflow"])
            {
                failures.push(format!("{tag} mv.val.r2: `1e-999` silently became 0.0 without warning; warnings={:?}", out.warnings));
            }
        } else {
            failures.push(format!("{tag}: missing MV Attrs sheet; warnings={:?}", out.warnings));
        }

        // Verify Survival date_se (either preserved with warning or warned that X error cols dropped).
        if let Some(surv_ds) = session.document().data_sheets.iter().find(|s| s.title == "Surv DateSE") {
            let TableArchetype::Survival(surv) = &surv_ds.archetype else {
                failures.push(format!("{tag}: expected Survival archetype"));
                continue;
            };
            assert_num_cell(
                &mut failures,
                &format!("{tag} surv.t.r0"),
                surv.times.first(),
                5.0,
                false,
                &out.warnings,
                &["date_se", "end date", "left out"],
            );
            assert_num_cell(
                &mut failures,
                &format!("{tag} surv.t.r1"),
                surv.times.get(1),
                10.0,
                false,
                &out.warnings,
                &["date_se", "end date", "left out"],
            );
            assert_num_cell(
                &mut failures,
                &format!("{tag} surv.t.r2"),
                surv.times.get(2),
                15.0,
                false,
                &out.warnings,
                &["date_se", "end date", "left out"],
            );
            if !warning_mentions_any(&out.warnings, &["date_se", "X error", "end date", "left out"]) {
                failures.push(format!("{tag} surv: `date_se` secondary X error column dropped without warning; warnings={:?}", out.warnings));
            }
            let r1_event = surv.cohorts[0].cell(1, 0).and_then(|c| c.active_number());
            if r1_event != Some(surv.censored_code as f64) {
                failures.push(format!("{tag} surv.c.r1: expected censored code {}, got {r1_event:?}", surv.censored_code));
            }
        } else if !warning_mentions_any(&out.warnings, &["s-surv", "date_se", "Surv DateSE", "unsupported"]) {
            failures.push(format!("{tag}: Surv DateSE sheet skipped without warning; warnings={:?}", out.warnings));
        }
    }

    finish_failures("import_fidelity_guard_archive", seed, &failures);
}

// ---------------------------------------------------------------------------
// 5. table.importTidyLong
// ---------------------------------------------------------------------------

#[test]
fn import_fidelity_guard_tidy_long_numeric_text_missing_na_and_exclusions() {
    let seed = 0xC1F0_2026_0005_u64;
    let mut rng = Rng::new(seed);
    let mut failures = Vec::new();

    for case in 0..8 {
        let is_grouped = case % 2 == 1;
        let use_eu = (case / 2) % 2 == 1;
        let dec = if use_eu { ',' } else { '.' };
        let delim = if use_eu { ';' } else { ',' };
        let v_a0 = rng.f64_cents(100, 9_999);
        let v_a1 = rng.f64_cents(100, 9_999);
        let v_b0 = rng.f64_cents(-5_000, 5_000);
        let v_b1 = rng.f64_cents(100, 9_999);

        let fnum = |v: f64, excl: bool| {
            let s = format_num_locale(v, dec, false);
            if excl { format!("{s}*") } else { s }
        };

        let mut csv = if is_grouped { format!("Row{delim}Group{delim}Value{delim}Excl\n") } else { format!("Group{delim}Value{delim}Excl\n") };
        if is_grouped {
            let _ = writeln!(csv, "R1{delim}Ctrl{delim}{}{delim}false", fnum(v_a0, false));
            let _ = writeln!(csv, "R1{delim}Ctrl{delim}{}{delim}", fnum(v_a1, true));
            let _ = writeln!(csv, "R1{delim}Drug{delim}NA*{delim}false");
            let _ = writeln!(csv, "R2{delim}Ctrl{delim}{}{delim}true", fnum(v_b0, false));
            let _ = writeln!(csv, "R2{delim}Drug{delim}{}{delim}outlier", fnum(v_b1, false));
            let _ = writeln!(csv, "R2{delim}Drug{delim}badtxt{delim}false");
            let _ = writeln!(csv, "R2{delim}Drug{delim}{delim}false");
            let _ = writeln!(csv, "R2{delim}{delim}99{delim}false"); // blank group -> must warn
        } else {
            let _ = writeln!(csv, "Ctrl{delim}{}{delim}false", fnum(v_a0, false));
            let _ = writeln!(csv, "Ctrl{delim}{}{delim}", fnum(v_a1, true));
            let _ = writeln!(csv, "Ctrl{delim}NA*{delim}false");
            let _ = writeln!(csv, "Drug{delim}{}{delim}true", fnum(v_b0, false));
            let _ = writeln!(csv, "Drug{delim}{}{delim}outlier", fnum(v_b1, false));
            let _ = writeln!(csv, "Drug{delim}badtxt{delim}false");
            let _ = writeln!(csv, "Drug{delim}{delim}false");
            let _ = writeln!(csv, "{delim}99{delim}false"); // blank group -> must warn
        }

        let mut session = Session::new();
        let params = if is_grouped {
            json!({
                "sheet_id": "tidy-g",
                "target_kind": "Grouped",
                "csv": csv,
                "delimiter": delim.to_string(),
                "decimal_sep": dec.to_string(),
                "x_col": "Row",
                "group_col": "Group",
                "value_col": "Value",
                "excluded_col": "Excl",
            })
        } else {
            json!({
                "sheet_id": "tidy-c",
                "target_kind": "Column",
                "csv": csv,
                "delimiter": delim.to_string(),
                "decimal_sep": dec.to_string(),
                "group_col": "Group",
                "value_col": "Value",
                "excluded_col": "Excl",
            })
        };
        let out = ok_cmd(&mut session, "table.importTidyLong", params);
        let tag = format!("tidy case={case} grouped={is_grouped} eu={use_eu}");

        if !warning_mentions_any(&out.warnings, &["skipped", "blank"]) {
            failures.push(format!("{tag}: blank-group skipped row not reported; warnings={:?}", out.warnings));
        }

        if is_grouped {
            let TableArchetype::Grouped(grp) = &ds(&session, "tidy-g").archetype else {
                failures.push(format!("{tag}: expected Grouped archetype"));
                continue;
            };
            // R1 Ctrl: sub 0 = v_a0 (active), sub 1 = v_a1 (excl=true via `*`).
            assert_num_cell(&mut failures, &format!("{tag} R1.Ctrl[0]"), grp.data_sets[0].cells[0].first(), v_a0, false, &out.warnings, &[]);
            assert_num_cell(
                &mut failures,
                &format!("{tag} R1.Ctrl[1]"),
                grp.data_sets[0].cells[0].get(1),
                v_a1,
                true,
                &out.warnings,
                &["excluded", "*"],
            );
            // R1 Drug: `NA*` must preserve excluded flag or warn.
            if let Some(na_cell) = grp.data_sets[1].cells[0].first()
                && !na_cell.is_empty()
                && !na_cell.excluded
                && !warning_mentions_any(&out.warnings, &["NA", "excluded", "text", "coerced"])
            {
                failures.push(format!("{tag} R1.Drug[0] `NA*`: got non-excluded {na_cell:?} without warning; warnings={:?}", out.warnings));
            }
            // R2 Ctrl: v_b0 excluded via `excluded_col="true"`.
            assert_num_cell(&mut failures, &format!("{tag} R2.Ctrl[0]"), grp.data_sets[0].cells[1].first(), v_b0, true, &out.warnings, &["excluded"]);
            // R2 Drug: v_b1 excluded via `excluded_col="outlier"`.
            assert_num_cell(&mut failures, &format!("{tag} R2.Drug[0]"), grp.data_sets[1].cells[1].first(), v_b1, true, &out.warnings, &["excluded"]);
            // R2 Drug sub 1: text `badtxt`.
            assert_text_cell(
                &mut failures,
                &format!("{tag} R2.Drug[1]"),
                grp.data_sets[1].cells[1].get(1),
                "badtxt",
                false,
                &out.warnings,
                &["badtxt", "text", "coerced"],
            );
        } else {
            let TableArchetype::Column(col) = &ds(&session, "tidy-c").archetype else {
                failures.push(format!("{tag}: expected Column archetype"));
                continue;
            };
            assert_num_cell(&mut failures, &format!("{tag} Ctrl.r0"), col.data_sets[0].cells[0].first(), v_a0, false, &out.warnings, &[]);
            assert_num_cell(
                &mut failures,
                &format!("{tag} Ctrl.r1"),
                col.data_sets[0].cells[1].first(),
                v_a1,
                true,
                &out.warnings,
                &["excluded", "*"],
            );
            if let Some(na_cell) = col.data_sets[0].cells[2].first()
                && !na_cell.is_empty()
                && !na_cell.excluded
                && !warning_mentions_any(&out.warnings, &["NA", "excluded", "text", "coerced"])
            {
                failures.push(format!("{tag} Ctrl.r2 `NA*`: got non-excluded {na_cell:?} without warning; warnings={:?}", out.warnings));
            }
            assert_num_cell(&mut failures, &format!("{tag} Drug.r0"), col.data_sets[1].cells[0].first(), v_b0, true, &out.warnings, &["excluded"]);
            assert_num_cell(&mut failures, &format!("{tag} Drug.r1"), col.data_sets[1].cells[1].first(), v_b1, true, &out.warnings, &["excluded"]);
            assert_text_cell(
                &mut failures,
                &format!("{tag} Drug.r2"),
                col.data_sets[1].cells[2].first(),
                "badtxt",
                false,
                &out.warnings,
                &["badtxt", "text", "coerced"],
            );
        }
    }

    finish_failures("import_fidelity_guard_tidy_long", seed, &failures);
}

// ---------------------------------------------------------------------------
// 6. table.pasteLink & table.relinkSource
// ---------------------------------------------------------------------------

#[test]
fn import_fidelity_guard_paste_link_and_relink_row_match_colon_headers_and_updates() {
    let seed = 0xC1F0_2026_0006_u64;
    let mut rng = Rng::new(seed);
    let mut failures = Vec::new();
    let ws = TempWorkspace::new("if-guard-link");

    for case in 0..4 {
        let v1 = rng.f64_cents(100, 5_000);
        let v2 = rng.f64_cents(100, 5_000);
        let v3 = rng.f64_cents(100, 5_000);
        let v4 = rng.f64_cents(100, 5_000);

        let book1 = ws.workdir.join(format!("src_{case}_a.xlsx"));
        let book2 = ws.workdir.join(format!("src_{case}_b.xlsx"));

        let rows1 = vec![
            vec![
                XlsxCell::Str(String::from("Sample")),
                XlsxCell::Str(String::from("Batch")),
                XlsxCell::Str(String::from("Dose:Control")),
                XlsxCell::Str(String::from("GroupA:Mean")),
            ],
            vec![XlsxCell::Str(String::from("r1")), XlsxCell::Str(String::from("keep")), XlsxCell::Num(v1), XlsxCell::Num(v2)],
            vec![XlsxCell::Str(String::from("r2")), XlsxCell::Str(String::from("skip")), XlsxCell::Num(999.0), XlsxCell::Num(888.0)],
            vec![XlsxCell::Str(String::from("r3")), XlsxCell::Str(String::from("keep")), XlsxCell::Num(v3), XlsxCell::Num(v4)],
        ];
        fs::write(&book1, build_xlsx_bytes("Run", false, &rows1)).unwrap();

        let mut session =
            Session::from_document(ProjectDocument::new("Link Guard").unwrap()).with_path_policy(ExternalPathPolicy::workdir(&ws.workdir).unwrap());
        ok_cmd(&mut session, "sheet.createData", json!({ "sheet_id": "dst", "kind": "Column", "rows": 1, "cols": 1 }));

        // pasteLink with has_row_titles: true, row_match on col 1 ("Batch" == "keep"), and headers containing `:`.
        let paste_out = ok_cmd(
            &mut session,
            "table.pasteLink",
            json!({
                "target_sheet_id": "dst",
                "source_path": book1.display().to_string(),
                "xlsx_sheet": "Run",
                "xlsx_has_row_titles": true,
                "filter": { "row_match": { "column": 1, "equals": "keep" } },
            }),
        );
        let tag = format!("link case={case}");
        let check_headers = |failures: &mut Vec<String>, s: &Session, phase: &str, warnings: &[String]| {
            let TableArchetype::Column(col) = &ds(s, "dst").archetype else {
                failures.push(format!("{tag} {phase}: expected Column archetype"));
                return;
            };
            let titles: Vec<&str> = col.data_sets.iter().map(|d| d.title.as_str()).collect();
            for expected in ["Dose:Control", "GroupA:Mean"] {
                if !titles.contains(&expected) && !warning_mentions_any(warnings, &[expected, "header", "title"]) {
                    failures.push(format!("{tag} {phase}: colon header `{expected}` changed/lost got={titles:?} warnings={warnings:?}"));
                }
            }
        };

        check_headers(&mut failures, &session, "pasteLink", &paste_out.warnings);
        {
            let TableArchetype::Column(col) = &ds(&session, "dst").archetype else { continue };
            if col.row_titles != ["r1", "r3"] {
                failures.push(format!("{tag} pasteLink: row_titles mismatch got={:?} expected=[\"r1\", \"r3\"]", col.row_titles));
            }
            // `filter.row_match` drops the discriminator column (`Batch`, col 1), leaving `Dose:Control` (0) and `GroupA:Mean` (1).
            assert_num_cell(
                &mut failures,
                &format!("{tag} pasteLink r0.c0"),
                col.data_sets.first().and_then(|d| d.cells.first()).and_then(|r| r.first()),
                v1,
                false,
                &paste_out.warnings,
                &[],
            );
            assert_num_cell(
                &mut failures,
                &format!("{tag} pasteLink r0.c1"),
                col.data_sets.get(1).and_then(|d| d.cells.first()).and_then(|r| r.first()),
                v2,
                false,
                &paste_out.warnings,
                &[],
            );
            assert_num_cell(
                &mut failures,
                &format!("{tag} pasteLink r1.c0"),
                col.data_sets.first().and_then(|d| d.cells.get(1)).and_then(|r| r.first()),
                v3,
                false,
                &paste_out.warnings,
                &[],
            );
            assert_num_cell(
                &mut failures,
                &format!("{tag} pasteLink r1.c1"),
                col.data_sets.get(1).and_then(|d| d.cells.get(1)).and_then(|r| r.first()),
                v4,
                false,
                &paste_out.warnings,
                &[],
            );
        }

        // Refresh unchanged source -> identical values, no spurious drift.
        let before = ds(&session, "dst").archetype.clone();
        ok_cmd(&mut session, "project.recalculate", json!({ "include_external_links": true }));
        if ds(&session, "dst").archetype != before {
            failures.push(format!("{tag} noop-refresh: archetype changed on unchanged source"));
        }

        // Relink to updated workbook with modified value, dropped row, and `#DIV/0!` coerced/error cell.
        let v1_new = rng.f64_cents(5_100, 9_999);
        let rows2 = vec![
            vec![
                XlsxCell::Str(String::from("Sample")),
                XlsxCell::Str(String::from("Batch")),
                XlsxCell::Str(String::from("Dose:Control")),
                XlsxCell::Str(String::from("GroupA:Mean")),
            ],
            vec![XlsxCell::Str(String::from("r1")), XlsxCell::Str(String::from("keep")), XlsxCell::Num(v1_new), XlsxCell::Error("#DIV/0!")],
            vec![XlsxCell::Str(String::from("r2")), XlsxCell::Str(String::from("skip")), XlsxCell::Num(777.0), XlsxCell::Num(666.0)],
        ];
        fs::write(&book2, build_xlsx_bytes("Run", false, &rows2)).unwrap();

        let region_id = ds(&session, "dst").linked_regions[0].id.clone();
        let relink_out = ok_cmd(
            &mut session,
            "table.relinkSource",
            json!({
                "sheet_id": "dst",
                "region_id": region_id,
                "path": book2.display().to_string(),
                "xlsx_sheet": "Run",
            }),
        );
        check_headers(&mut failures, &session, "relinkSource", &relink_out.warnings);
        if !warning_mentions_any(&relink_out.warnings, &["#DIV/0!", "error"]) {
            failures.push(format!("{tag} relinkSource: `#DIV/0!` error cell not reported in warnings={:?}", relink_out.warnings));
        }
        let TableArchetype::Column(col) = &ds(&session, "dst").archetype else { continue };
        assert_num_cell(
            &mut failures,
            &format!("{tag} relinkSource r0.c0"),
            col.data_sets.first().and_then(|d| d.cells.first()).and_then(|r| r.first()),
            v1_new,
            false,
            &relink_out.warnings,
            &[],
        );
        // Row r3 was dropped -> cell (1, 0) must be cleared.
        assert_empty_cell(
            &mut failures,
            &format!("{tag} relinkSource dropped r1.c0"),
            col.data_sets.first().and_then(|d| d.cells.get(1)).and_then(|r| r.first()),
            &relink_out.warnings,
            &[],
        );
    }

    finish_failures("import_fidelity_guard_paste_link_relink", seed, &failures);
}
