#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Canonical data-ingestion and locale equivalence matrix (R28.18).
//!
//! Pushes one canonical hostile fixture (quoted numbers, `+`/`-`/`=`/`@` labels,
//! thousands separators, comma decimals, excluded cells with reasons, dates,
//! blank rows, and paired subject IDs) through:
//! - typed edits (`table.setCell` / `table.setCells` + `table.excludeCellsWithReason`),
//! - clipboard paste (`table.paste` delimited text & structured `rows`),
//! - `table.importCsv` (inline & file, quoted & unquoted),
//! - `table.pasteLink` (external delimited file & internal sheet),
//! - `table.importTidyLong`,
//! - `table.importPlateMap`,
//! - CSV export -> re-import (`table.exportCsv` -> `table.importCsv`), and
//! - `.pzfx` export -> re-import (`project.exportPzfx` -> `table.importPzfx`)
//!
//! in both `en-US` and `de-DE` locales, asserting identical `DataSheet` values,
//! cell types, exclusion flags/notes (or explicit lossy warnings), and subject
//! alignment across paths. Any known-open divergences are guarded by strict
//! `xfail` ledger checks keyed by `CB-*` IDs so the suite turns red the moment
//! a tracked bug is fixed.

use crate::prelude::*;
use std::fs;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Locale {
    EnUs,
    DeDe,
}

impl Locale {
    const ALL: [Self; 2] = [Self::EnUs, Self::DeDe];

    const fn label(self) -> &'static str {
        match self {
            Self::EnUs => "en-US",
            Self::DeDe => "de-DE",
        }
    }

    const fn delimiter(self) -> &'static str {
        match self {
            Self::EnUs => ",",
            Self::DeDe => ";",
        }
    }

    const fn decimal_sep(self) -> &'static str {
        match self {
            Self::EnUs => ".",
            Self::DeDe => ",",
        }
    }
}

/// Canonical hostile headers with `+`, `-`, `=`, `@` prefixes.
const HOSTILE_HEADERS: [&str; 4] = ["+LPS", "-LPS", "=SUM(A1:A2)", "@ctrl"];

/// Paired subject IDs with an interior blank row at index 2.
const HOSTILE_SUBJECTS: [&str; 6] = ["Subj_01", "Subj_02", "", "Subj_03", "Subj_04", "Subj_05"];

/// Canonical expected 6x4 cell grid (values, cell types, exclusion flags).
fn canonical_cells() -> Vec<Vec<Cell>> {
    vec![
        // Row 0 (Subj_01): quoted number, thousands+decimal, decimal, excluded+reason
        vec![Cell::number(12.5), Cell::number(1234.56), Cell::number(0.15), Cell::excluded_number(99.95)],
        // Row 1 (Subj_02): quoted negative decimal, thousands int, negative decimal, scientific
        vec![Cell::number(-0.75), Cell::number(10_000.0), Cell::number(-8.5), Cell::number(0.0125)],
        // Row 2 (""): interior blank row
        vec![Cell::empty(), Cell::empty(), Cell::empty(), Cell::empty()],
        // Row 3 (Subj_03): quoted thousands+decimal, negative thousands+decimal, excluded+reason, int
        vec![Cell::number(1234.5), Cell::number(-2500.25), Cell::excluded_number(0.55), Cell::number(42.0)],
        // Row 4 (Subj_04): +, -, =, @ text labels
        vec![Cell::text("+treat"), Cell::text("-ctrl"), Cell::text("=1+1"), Cell::text("@tag")],
        // Row 5 (Subj_05): ISO dates, zero decimal, million thousands
        vec![Cell::text("2026-03-15"), Cell::text("2026-03-16"), Cell::number(0.0), Cell::number(1_000_000.0)],
    ]
}

/// Locale-formatted token grid matching `canonical_cells()`, with `(raw_token, force_quote)`.
fn locale_raw_grid(locale: Locale) -> Vec<Vec<(&'static str, bool)>> {
    match locale {
        Locale::EnUs => vec![
            vec![("12.5", true), ("1,234.56", true), ("0.15", false), ("99.95*", false)],
            vec![("-0.75", true), ("10,000", true), ("-8.5", false), ("1.25e-2", false)],
            vec![("", false), ("", false), ("", false), ("", false)],
            vec![("1,234.5", true), ("-2,500.25", true), ("0.55*", false), ("42", false)],
            vec![("+treat", false), ("-ctrl", false), ("=1+1", false), ("@tag", false)],
            vec![("2026-03-15", false), ("2026-03-16", false), ("0.0", false), ("1,000,000", true)],
        ],
        Locale::DeDe => vec![
            vec![("12,5", true), ("1.234,56", false), ("0,15", false), ("99,95*", false)],
            vec![("-0,75", true), ("10.000", false), ("-8,5", false), ("1,25e-2", false)],
            vec![("", false), ("", false), ("", false), ("", false)],
            vec![("1.234,5", true), ("-2.500,25", false), ("0,55*", false), ("42", false)],
            vec![("+treat", false), ("-ctrl", false), ("=1+1", false), ("@tag", false)],
            vec![("2026-03-15", false), ("2026-03-16", false), ("0,0", false), ("1.000.000", false)],
        ],
    }
}

fn format_delimited_field(raw: &str, force_quote: bool, delim: char) -> String {
    if force_quote || raw.contains(delim) || raw.contains('"') || raw.contains('\n') {
        format!("\"{}\"", raw.replace('"', "\"\""))
    } else {
        raw.to_owned()
    }
}

/// Build canonical delimited CSV text (with header and paired Subject ID column) for `locale`.
fn canonical_csv_text(locale: Locale, quote_all_numbers: bool) -> String {
    let delim = match locale {
        Locale::EnUs => ',',
        Locale::DeDe => ';',
    };
    let mut lines = Vec::new();
    let mut header = vec![String::from("Subject")];
    for h in HOSTILE_HEADERS {
        header.push(format_delimited_field(h, false, delim));
    }
    lines.push(header.join(&delim.to_string()));

    let raw_grid = locale_raw_grid(locale);
    for (r, row) in raw_grid.iter().enumerate() {
        let mut fields = vec![format_delimited_field(HOSTILE_SUBJECTS[r], false, delim)];
        for &(tok, force_q) in row {
            let should_quote = force_q || (quote_all_numbers && !tok.is_empty());
            fields.push(format_delimited_field(tok, should_quote, delim));
        }
        lines.push(fields.join(&delim.to_string()));
    }
    lines.join("\n")
}

/// Build canonical body-only TSV text (without subject column) for clipboard paste.
fn canonical_body_tsv(locale: Locale) -> String {
    let raw_grid = locale_raw_grid(locale);
    raw_grid
        .iter()
        .map(|row| row.iter().map(|&(tok, force_q)| format_delimited_field(tok, force_q, '\t')).collect::<Vec<_>>().join("\t"))
        .collect::<Vec<_>>()
        .join("\n")
}

/// Snapshot of the semantic content of a Column `DataSheet` for equivalence checking.
#[derive(Debug, Clone)]
struct ColumnSnapshot {
    headers: Vec<String>,
    subjects: Vec<String>,
    cells: Vec<Vec<Cell>>,
    exclusion_notes: Vec<(CellCoord, String, String)>,
}

fn snapshot_column_sheet(sheet: &DataSheet) -> ColumnSnapshot {
    let TableArchetype::Column(col) = &sheet.archetype else {
        panic!("expected Column archetype for `{}`, got {:?}", sheet.id.as_str(), sheet.kind());
    };
    let headers: Vec<String> = col.data_sets.iter().map(|d| d.title.clone()).collect();
    let row_count = col.row_count();
    let mut subjects = col.row_titles.clone();
    subjects.resize(row_count, String::new());
    let mut cells = Vec::with_capacity(row_count);
    for r in 0..row_count {
        let mut row = Vec::with_capacity(col.data_sets.len());
        for ds_col in &col.data_sets {
            row.push(ds_col.cell(r, 0).cloned().unwrap_or_else(Cell::empty));
        }
        cells.push(row);
    }
    let exclusion_notes: Vec<(CellCoord, String, String)> =
        sheet.exclusion_notes.iter().map(|n| (n.coord, n.reason_tag.clone(), n.note.clone())).collect();
    ColumnSnapshot { headers, subjects, cells, exclusion_notes }
}

fn cells_equal(a: &Cell, b: &Cell) -> bool {
    if a.excluded != b.excluded {
        return false;
    }
    match (&a.value, &b.value) {
        (CellValue::Empty, CellValue::Empty) => true,
        (CellValue::Text(sa), CellValue::Text(sb)) => sa == sb,
        (CellValue::Number(na), CellValue::Number(nb)) => (na - nb).abs() <= 1e-12 * na.abs().max(nb.abs()).max(1.0),
        _ => false,
    }
}

fn compare_column_snapshot(
    actual: &ColumnSnapshot,
    expected_headers: &[&str],
    expected_subjects: Option<&[&str]>,
    expected_cells: &[Vec<Cell>],
) -> Result<(), String> {
    let exp_h: Vec<String> = expected_headers.iter().map(|s| (*s).to_owned()).collect();
    if actual.headers != exp_h {
        return Err(format!("header mismatch: actual={:?}, expected={:?}", actual.headers, exp_h));
    }
    if let Some(exp_subj) = expected_subjects {
        let exp_s: Vec<String> = exp_subj.iter().map(|s| (*s).to_owned()).collect();
        if actual.subjects != exp_s {
            return Err(format!("subject alignment mismatch: actual={:?}, expected={:?}", actual.subjects, exp_s));
        }
    }
    if actual.cells.len() != expected_cells.len() {
        return Err(format!("row count mismatch: actual={}, expected={}", actual.cells.len(), expected_cells.len()));
    }
    for (r, (act_row, exp_row)) in actual.cells.iter().zip(expected_cells.iter()).enumerate() {
        if act_row.len() != exp_row.len() {
            return Err(format!("row {r} col count mismatch: actual={}, expected={}", act_row.len(), exp_row.len()));
        }
        for (c, (a, e)) in act_row.iter().zip(exp_row.iter()).enumerate() {
            if !cells_equal(a, e) {
                return Err(format!("cell ({r}, {c}) mismatch: actual={a:?}, expected={e:?}"));
            }
        }
    }
    Ok(())
}

use curvebook_testkit::xfail::{XfailEntry, assert_strict_xfail};

/// Build the canonical hostile Column `DataSheet` via typed engine edits in `locale`.
fn build_canonical_via_typed_edits(session: &mut Session, sheet_id: &str, locale: Locale) -> Result<(), String> {
    ok_cmd(
        session,
        "sheet.createData",
        json!({
            "sheet_id": sheet_id,
            "title": format!("Typed {}", locale.label()),
            "kind": "column",
            "cols": 4,
            "rows": 6
        }),
    );
    ok_cmd(session, "table.setTitles", json!({ "sheet_id": sheet_id, "titles": HOSTILE_HEADERS }));
    ok_cmd(
        session,
        "table.setRowTitles",
        json!({
            "sheet_id": sheet_id,
            "titles": HOSTILE_SUBJECTS,
        }),
    );

    let raw_grid = locale_raw_grid(locale);
    for (r, row) in raw_grid.iter().enumerate() {
        for (c, &(tok, _)) in row.iter().enumerate() {
            let val: Value = if tok.is_empty() { Value::Null } else { json!(tok) };
            ok_cmd(
                session,
                "table.setCell",
                json!({
                    "sheet_id": sheet_id,
                    "row": r,
                    "col": c,
                    "value": val,
                    "decimal_separator": locale.decimal_sep(),
                }),
            );
        }
    }

    // Attach structured exclusion reasons/notes on the two excluded observations.
    ok_cmd(
        session,
        "table.excludeCellsWithReason",
        json!({
            "sheet_id": sheet_id,
            "row": 0,
            "col": 3,
            "reason_tag": "outlier",
            "note": "pipette bubble",
            "timestamp_utc": "unix:1700000000"
        }),
    );
    ok_cmd(
        session,
        "table.excludeCellsWithReason",
        json!({
            "sheet_id": sheet_id,
            "row": 3,
            "col": 2,
            "reason_tag": "artifact",
            "note": "hemolysis",
            "timestamp_utc": "unix:1700000001"
        }),
    );

    let snap = snapshot_column_sheet(ds(session, sheet_id));
    compare_column_snapshot(&snap, &HOSTILE_HEADERS, Some(&HOSTILE_SUBJECTS), &canonical_cells())
}

/// Build an exact canonical reference Column `DataSheet` (using finite JSON numbers)
/// for export -> re-import and internal pasteLink baselines.
fn build_exact_reference_sheet(session: &mut Session, sheet_id: &str) {
    ok_cmd(
        session,
        "sheet.createData",
        json!({
            "sheet_id": sheet_id,
            "title": "Canonical Hostile",
            "kind": "column",
            "cols": 4,
            "rows": 6
        }),
    );
    ok_cmd(session, "table.setTitles", json!({ "sheet_id": sheet_id, "titles": HOSTILE_HEADERS }));
    ok_cmd(session, "table.setRowTitles", json!({ "sheet_id": sheet_id, "titles": HOSTILE_SUBJECTS }));
    for (r, row) in canonical_cells().iter().enumerate() {
        for (c, cell) in row.iter().enumerate() {
            let val = match &cell.value {
                CellValue::Empty => Value::Null,
                CellValue::Number(n) => json!(n),
                CellValue::Text(s) => json!(s),
            };
            ok_cmd(
                session,
                "table.setCell",
                json!({
                    "sheet_id": sheet_id,
                    "row": r,
                    "col": c,
                    "value": val,
                    "excluded": cell.excluded,
                }),
            );
        }
    }
    ok_cmd(
        session,
        "table.excludeCellsWithReason",
        json!({
            "sheet_id": sheet_id,
            "row": 0,
            "col": 3,
            "reason_tag": "outlier",
            "note": "pipette bubble",
            "timestamp_utc": "unix:1700000000"
        }),
    );
    ok_cmd(
        session,
        "table.excludeCellsWithReason",
        json!({
            "sheet_id": sheet_id,
            "row": 3,
            "col": 2,
            "reason_tag": "artifact",
            "note": "hemolysis",
            "timestamp_utc": "unix:1700000001"
        }),
    );
}

#[test]
fn ingestion_matrix_typed_edit_clipboard_import_csv_and_paste_link_equivalence() {
    let expected = canonical_cells();
    let dir = TempDir::new("ingest-matrix-core");

    for locale in Locale::ALL {
        let tag = locale.label();

        // 1. Typed edit (`table.setCell` + `table.excludeCellsWithReason`).
        {
            let mut s = Session::new();
            let res = build_canonical_via_typed_edits(&mut s, "typed", locale);
            match locale {
                Locale::DeDe => {
                    res.unwrap_or_else(|e| panic!("typed edit [{tag}] failed: {e}"));
                    let snap = snapshot_column_sheet(ds(&s, "typed"));
                    assert_eq!(
                        snap.exclusion_notes,
                        vec![
                            (CellCoord::new(0, 3, 0), String::from("outlier"), String::from("pipette bubble")),
                            (CellCoord::new(3, 2, 0), String::from("artifact"), String::from("hemolysis")),
                        ],
                        "typed edit [{tag}] must retain structured exclusion notes"
                    );
                }
                Locale::EnUs => {
                    // `table.setCell` passes `thousands_separator = None` when `decimal_separator == '.'`,
                    // so single-comma `"10,000"` stays text while multi-group / decimal-bearing tokens
                    // parse as numbers. Tracked under CB-1956 with exact present-value checks so any
                    // other corruption fails immediately and the suite turns red once fixed.
                    let snap = snapshot_column_sheet(ds(&s, "typed"));
                    assert_eq!(snap.cells[0][1], Cell::number(1234.56));
                    assert_eq!(snap.cells[1][1], Cell::text("10,000"));
                    assert_eq!(snap.cells[3][0], Cell::number(1234.5));
                    assert_eq!(snap.cells[3][1], Cell::number(-2500.25));
                    assert_eq!(snap.cells[5][3], Cell::number(1_000_000.0));
                    assert_strict_xfail(XfailEntry::new("CB-1956", "table.setCell en-US comma thousands separator parsing"), || res);
                }
            }
        }

        // 2. Clipboard paste (`table.paste` delimited TSV text).
        {
            let mut s = Session::new();
            ok_cmd(&mut s, "sheet.createData", json!({ "sheet_id": "clip", "title": "Clip", "kind": "column", "cols": 4, "rows": 6 }));
            ok_cmd(&mut s, "table.setTitles", json!({ "sheet_id": "clip", "titles": HOSTILE_HEADERS }));
            ok_cmd(&mut s, "table.setRowTitles", json!({ "sheet_id": "clip", "titles": HOSTILE_SUBJECTS }));
            // Seed a stale exclusion note at (0, 3) to verify CB-039 clearing on paste replacement.
            ok_cmd(&mut s, "table.setCell", json!({ "sheet_id": "clip", "row": 0, "col": 3, "value": 1.0 }));
            ok_cmd(
                &mut s,
                "table.excludeCellsWithReason",
                json!({ "sheet_id": "clip", "row": 0, "col": 3, "reason_tag": "stale", "note": "old note", "timestamp_utc": "unix:1" }),
            );

            let tsv = canonical_body_tsv(locale);
            ok_cmd(
                &mut s,
                "table.paste",
                json!({
                    "sheet_id": "clip",
                    "text": tsv,
                    "delimiter": "\t",
                    "decimal_separator": locale.decimal_sep(),
                    "start_row": 0,
                    "start_col": 0
                }),
            );
            let snap = snapshot_column_sheet(ds(&s, "clip"));
            compare_column_snapshot(&snap, &HOSTILE_HEADERS, Some(&HOSTILE_SUBJECTS), &expected)
                .unwrap_or_else(|e| panic!("clipboard paste [{tag}] failed: {e}"));
            assert!(
                snap.exclusion_notes.is_empty(),
                "clipboard paste [{tag}] must clear stale exclusion notes on replaced cells (CB-039), got {:?}",
                snap.exclusion_notes
            );
        }

        // 3. `table.importCsv` (inline unquoted/mixed AND fully-quoted numbers, both file and inline).
        for quote_all in [false, true] {
            let mut s = Session::new();
            let csv_text = canonical_csv_text(locale, quote_all);
            let csv_path = dir.child(&format!("hostile_{tag}_{quote_all}.csv"));
            fs::write(&csv_path, &csv_text).expect("write hostile csv");

            ok_cmd(
                &mut s,
                "table.importCsv",
                json!({
                    "sheet_id": "csv-inline",
                    "csv": csv_text,
                    "archetype": "Column",
                    "delimiter": locale.delimiter(),
                    "decimal_separator": locale.decimal_sep(),
                    "has_header": true,
                    "has_row_titles": true
                }),
            );
            let snap_inline = snapshot_column_sheet(ds(&s, "csv-inline"));
            compare_column_snapshot(&snap_inline, &HOSTILE_HEADERS, Some(&HOSTILE_SUBJECTS), &expected)
                .unwrap_or_else(|e| panic!("importCsv inline [{tag}, quote_all={quote_all}] failed: {e}"));

            ok_cmd(
                &mut s,
                "table.importCsv",
                json!({
                    "sheet_id": "csv-file",
                    "path": csv_path.to_string_lossy(),
                    "archetype": "Column",
                    "delimiter": locale.delimiter(),
                    "decimal_separator": locale.decimal_sep(),
                    "has_header": true,
                    "has_row_titles": true
                }),
            );
            let snap_file = snapshot_column_sheet(ds(&s, "csv-file"));
            compare_column_snapshot(&snap_file, &HOSTILE_HEADERS, Some(&HOSTILE_SUBJECTS), &expected)
                .unwrap_or_else(|e| panic!("importCsv file [{tag}, quote_all={quote_all}] failed: {e}"));
        }

        // 4. `table.pasteLink` from external delimited CSV file, `table.importCsv` with `link: true`,
        //    and internal canonical sheet `table.pasteLink`.
        {
            let mut s = Session::new();
            let csv_text = canonical_csv_text(locale, false);
            let csv_path = dir.child(&format!("hostile_link_{tag}.csv"));
            fs::write(&csv_path, &csv_text).expect("write hostile link csv");

            // 4a. Linked `table.importCsv` (`link: true`, `replace: true` on body+header file).
            let body_csv_with_header = {
                let delim = locale.delimiter();
                let mut lines = vec![HOSTILE_HEADERS.join(delim)];
                let raw_grid = locale_raw_grid(locale);
                let delim_ch = delim.chars().next().expect("delim char");
                for row in &raw_grid {
                    lines.push(row.iter().map(|&(tok, force_q)| format_delimited_field(tok, force_q, delim_ch)).collect::<Vec<_>>().join(delim));
                }
                lines.join("\n")
            };
            let linked_csv_path = dir.child(&format!("hostile_linked_body_{tag}.csv"));
            fs::write(&linked_csv_path, &body_csv_with_header).expect("write hostile linked body csv");

            ok_cmd(&mut s, "sheet.createData", json!({ "sheet_id": "link-csv", "title": "Link CSV", "kind": "column", "cols": 4, "rows": 6 }));
            ok_cmd(
                &mut s,
                "table.importCsv",
                json!({
                    "sheet_id": "link-csv",
                    "path": linked_csv_path.to_string_lossy(),
                    "delimiter": locale.delimiter(),
                    "decimal_separator": locale.decimal_sep(),
                    "has_header": true,
                    "link": true,
                    "replace": true
                }),
            );
            let snap_link_csv = snapshot_column_sheet(ds(&s, "link-csv"));
            compare_column_snapshot(&snap_link_csv, &HOSTILE_HEADERS, None, &expected)
                .unwrap_or_else(|e| panic!("linked importCsv [{tag}] failed: {e}"));

            // 4b. `table.pasteLink` from external delimited file (body TSV with header propagation).
            let body_tsv_with_header = format!("{}\n{}", HOSTILE_HEADERS.join("\t"), canonical_body_tsv(locale));
            let tsv_path = dir.child(&format!("hostile_link_{tag}.tsv"));
            fs::write(&tsv_path, &body_tsv_with_header).expect("write hostile link tsv");

            ok_cmd(&mut s, "sheet.createData", json!({ "sheet_id": "link-ext", "title": "Link Ext", "kind": "column", "cols": 4, "rows": 6 }));
            ok_cmd(&mut s, "table.setRowTitles", json!({ "sheet_id": "link-ext", "titles": HOSTILE_SUBJECTS }));
            ok_cmd(
                &mut s,
                "table.pasteLink",
                json!({
                    "target_sheet_id": "link-ext",
                    "source_path": tsv_path.to_string_lossy(),
                    "delimiter": "\t",
                    "decimal_separator": locale.decimal_sep(),
                    "anchor": { "row": 0, "col": 0 },
                    "propagate_title_header": true
                }),
            );
            let snap_ext = snapshot_column_sheet(ds(&s, "link-ext"));
            compare_column_snapshot(&snap_ext, &HOSTILE_HEADERS, Some(&HOSTILE_SUBJECTS), &expected)
                .unwrap_or_else(|e| panic!("pasteLink external [{tag}] failed: {e}"));

            // 4c. Internal sheet `pasteLink` from exact reference sheet (with header & row-title propagation).
            build_exact_reference_sheet(&mut s, "canon-src");
            ok_cmd(&mut s, "sheet.createData", json!({ "sheet_id": "link-int", "title": "Link Int", "kind": "column", "cols": 4, "rows": 6 }));
            ok_cmd(
                &mut s,
                "table.pasteLink",
                json!({
                    "target_sheet_id": "link-int",
                    "source_sheet_id": "canon-src",
                    "anchor": { "row": 0, "col": 0 },
                    "propagate_title_header": true
                }),
            );
            let snap_int = snapshot_column_sheet(ds(&s, "link-int"));
            compare_column_snapshot(&snap_int, &HOSTILE_HEADERS, None, &expected)
                .unwrap_or_else(|e| panic!("pasteLink internal [{tag}] failed: {e}"));
        }
    }
}

#[test]
fn ingestion_matrix_tidy_long_locale_and_subject_alignment() {
    // Canonical tidy-long representation of the hostile fixture (numeric + excluded + paired subjects + +/-/=/@ groups).
    // Uses paired subject IDs (`Subj_01`..`Subj_04`) with an intentionally omitted observation for Subj_02 in `+LPS`
    // to verify paired subject alignment does not shift rows (CB-115 / R30.6).
    let expected_headers = HOSTILE_HEADERS;
    let expected_subjects = ["Subj_01", "Subj_02", "Subj_03", "Subj_04"];
    let expected_cells = [
        vec![Cell::number(12.5), Cell::number(1234.56), Cell::number(0.15), Cell::excluded_number(99.95)],
        vec![Cell::empty(), Cell::number(10_000.0), Cell::number(-8.5), Cell::number(0.0125)],
        vec![Cell::number(1234.5), Cell::number(-2500.25), Cell::excluded_number(0.55), Cell::number(42.0)],
        vec![Cell::number(0.0), Cell::number(1_000_000.0), Cell::empty(), Cell::empty()],
    ];

    for locale in Locale::ALL {
        let tag = locale.label();
        let delim = match locale {
            Locale::EnUs => ',',
            Locale::DeDe => ';',
        };
        let rows: Vec<(&str, &str, &str, &str, bool)> = match locale {
            Locale::EnUs => vec![
                ("Subj_01", "+LPS", "12.5", "false", true),
                ("Subj_01", "-LPS", "1,234.56", "false", true),
                ("Subj_01", "=SUM(A1:A2)", "0.15", "false", false),
                ("Subj_01", "@ctrl", "99.95", "true", false),
                // Subj_02 omits +LPS on purpose to guard subject alignment.
                ("Subj_02", "-LPS", "10,000", "false", true),
                ("Subj_02", "=SUM(A1:A2)", "-8.5", "false", false),
                ("Subj_02", "@ctrl", "1.25e-2", "false", false),
                ("Subj_03", "+LPS", "1,234.5", "false", true),
                ("Subj_03", "-LPS", "-2,500.25", "false", true),
                ("Subj_03", "=SUM(A1:A2)", "0.55", "true", false),
                ("Subj_03", "@ctrl", "42", "false", false),
                ("Subj_04", "+LPS", "0.0", "false", false),
                ("Subj_04", "-LPS", "1,000,000", "false", true),
            ],
            Locale::DeDe => vec![
                ("Subj_01", "+LPS", "12,5", "false", true),
                ("Subj_01", "-LPS", "1.234,56", "false", false),
                ("Subj_01", "=SUM(A1:A2)", "0,15", "false", false),
                ("Subj_01", "@ctrl", "99,95", "true", false),
                ("Subj_02", "-LPS", "10.000", "false", false),
                ("Subj_02", "=SUM(A1:A2)", "-8,5", "false", false),
                ("Subj_02", "@ctrl", "1,25e-2", "false", false),
                ("Subj_03", "+LPS", "1.234,5", "false", true),
                ("Subj_03", "-LPS", "-2.500,25", "false", false),
                ("Subj_03", "=SUM(A1:A2)", "0,55", "true", false),
                ("Subj_03", "@ctrl", "42", "false", false),
                ("Subj_04", "+LPS", "0,0", "false", false),
                ("Subj_04", "-LPS", "1.000.000", "false", false),
            ],
        };

        let mut lines = vec![format!("Subject{delim}Group{delim}Value{delim}Excluded")];
        for (subj, grp, val, excl, force_q) in rows {
            lines.push(format!(
                "{}{delim}{}{delim}{}{delim}{}",
                format_delimited_field(subj, false, delim),
                format_delimited_field(grp, false, delim),
                format_delimited_field(val, force_q, delim),
                excl,
            ));
        }
        let csv_text = lines.join("\n");

        let mut s = Session::new();
        ok_cmd(
            &mut s,
            "table.importTidyLong",
            json!({
                "sheet_id": "tidy-col",
                "title": format!("Tidy {tag}"),
                "csv": csv_text,
                "delimiter": locale.delimiter(),
                "decimal_sep": locale.decimal_sep(),
                "target_kind": "Column",
                "mapping": {
                    "group_col": "Group",
                    "replicate_col": "Subject",
                    "value_col": "Value",
                    "excluded_col": "Excluded"
                }
            }),
        );

        let snap = snapshot_column_sheet(ds(&s, "tidy-col"));
        // `table.importTidyLong` sets `thousands_separator: None`, so thousands-grouped values
        // (`1,234.56` in en-US, `1.234,56` in de-DE) are not parsed as numbers.
        // Narrow the CB-1956 strict xfail probe exclusively to the thousands-grouped cells and pin
        // their exact present values so any other regression fails immediately as a hard assertion.
        const THOUSANDS_CELLS: &[(usize, usize)] = &[(0, 1), (1, 1), (2, 0), (2, 1), (3, 1)];
        assert_eq!(snap.headers, expected_headers, "tidy-long [{tag}] headers must match +/-/=/@");
        assert_eq!(snap.cells.len(), expected_cells.len(), "tidy-long [{tag}] row count mismatch");
        for (r, (act_row, exp_row)) in snap.cells.iter().zip(expected_cells.iter()).enumerate() {
            assert_eq!(act_row.len(), exp_row.len(), "tidy-long [{tag}] row {r} col count mismatch");
            for (c, (a, e)) in act_row.iter().zip(exp_row.iter()).enumerate() {
                if !THOUSANDS_CELLS.contains(&(r, c)) {
                    assert!(cells_equal(a, e), "tidy-long [{tag}] non-thousands cell ({r}, {c}) mismatch: actual={a:?}, expected={e:?}");
                }
            }
        }
        match locale {
            Locale::EnUs => {
                assert_eq!(snap.cells[0][1], Cell::number(1234.56));
                assert_eq!(snap.cells[1][1], Cell::text("10,000"));
                assert_eq!(snap.cells[2][0], Cell::number(1234.5));
                assert_eq!(snap.cells[2][1], Cell::number(-2500.25));
                assert_eq!(snap.cells[3][1], Cell::number(1_000_000.0));
            }
            Locale::DeDe => {
                assert_eq!(snap.cells[0][1], Cell::number(1234.56));
                assert_eq!(snap.cells[1][1], Cell::number(10.0));
                assert_eq!(snap.cells[2][0], Cell::number(1234.5));
                assert_eq!(snap.cells[2][1], Cell::number(-2500.25));
                assert_eq!(snap.cells[3][1], Cell::number(1_000_000.0));
            }
        }
        assert_strict_xfail(XfailEntry::new("CB-1956", "table.importTidyLong thousands separator parsing"), || {
            for &(r, c) in THOUSANDS_CELLS {
                if !cells_equal(&snap.cells[r][c], &expected_cells[r][c]) {
                    return Err(format!(
                        "tidy-long [{tag}] thousands cell ({r}, {c}) mismatch: actual={:?}, expected={:?}",
                        snap.cells[r][c], expected_cells[r][c]
                    ));
                }
            }
            Ok(())
        });
        // `pivot_tidy_to_column` aligns paired observations on identical row indices (R30.6),
        // but does not copy `replicate_col` labels into `ColumnTable.row_titles` (`CB-1956`).
        assert_eq!(snap.subjects, vec!["", "", "", ""], "tidy-long [{tag}] expected blank row_titles, got {:?}", snap.subjects);
        assert_strict_xfail(XfailEntry::new("CB-1956", "table.importTidyLong populate ColumnTable.row_titles from replicate_col"), || {
            if snap.subjects == expected_subjects.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>() {
                Ok(())
            } else {
                Err(format!("tidy-long [{tag}] row_titles left empty: {:?}", snap.subjects))
            }
        });
    }
}

#[test]
fn ingestion_matrix_plate_map_locale_equivalence() {
    // 96-well plate layout using hostile `+`/`-`/`=`/`@` group labels, blanks, and excluded wells.
    let mut label_grid: Vec<Vec<Option<String>>> = vec![vec![None; 12]; 8];
    label_grid[0][0] = Some(String::from("+LPS"));
    label_grid[0][1] = Some(String::from("+LPS"));
    label_grid[0][2] = Some(String::from("-LPS"));
    label_grid[0][3] = Some(String::from("-LPS"));
    label_grid[0][4] = Some(String::from("=SUM(A1:A2)"));
    label_grid[0][5] = Some(String::from("@ctrl"));
    label_grid[0][6] = Some(String::from("Blank"));

    let mut snapshots = Vec::new();
    for locale in Locale::ALL {
        let tag = locale.label();
        let delim = match locale {
            Locale::EnUs => ',',
            Locale::DeDe => ';',
        };
        // Per-well readings table ingested via `table.importCsv` in `locale` (with quoted numbers,
        // thousands separators, comma decimals, and an excluded reading at A2).
        let well_csv = match locale {
            Locale::EnUs => concat!(
                "Well,Signal\n",
                "A1,\"12.5\"\n",
                "A2,99.95*\n",
                "A3,\"1,234.56\"\n",
                "A4,0.15\n",
                "A5,\"-8.5\"\n",
                "A6,1.25e-2\n",
                "A7,0.05\n",
            )
            .to_owned(),
            Locale::DeDe => format!(
                "Well{delim}Signal\n\
                 A1{delim}\"12,5\"\n\
                 A2{delim}99,95*\n\
                 A3{delim}1.234,56\n\
                 A4{delim}0,15\n\
                 A5{delim}\"-8,5\"\n\
                 A6{delim}1,25e-2\n\
                 A7{delim}0,05\n"
            ),
        };

        let mut s = Session::new();
        ok_cmd(
            &mut s,
            "table.importCsv",
            json!({
                "sheet_id": "plate-raw",
                "csv": well_csv,
                "archetype": "MultipleVariables",
                "delimiter": locale.delimiter(),
                "decimal_separator": locale.decimal_sep(),
                "has_header": true
            }),
        );
        ok_cmd(
            &mut s,
            "table.importPlateMap",
            json!({
                "sheet_id": "plate-mapped",
                "title": format!("Plate {tag}"),
                "geometry": 96,
                "source": {
                    "sheet_id": "plate-raw",
                    "value_column": "Signal",
                    "match_wells": "by_well_id"
                },
                "label_grid": label_grid,
                "blank_labels": ["Blank"],
                "target_kind": "Column"
            }),
        );

        let sheet = ds(&s, "plate-mapped");
        snapshots.push((tag, snapshot_column_sheet(sheet), sheet.plate_well_origins.clone()));
    }

    let (tag_us, snap_us, origins_us) = &snapshots[0];
    let (tag_de, snap_de, origins_de) = &snapshots[1];
    assert_eq!(snap_us.headers, snap_de.headers, "plate-map headers differ between {tag_us} and {tag_de}");
    assert_eq!(snap_us.cells.len(), snap_de.cells.len(), "plate-map row counts differ");
    for (r, (ru, rd)) in snap_us.cells.iter().zip(snap_de.cells.iter()).enumerate() {
        for (c, (cu, cd)) in ru.iter().zip(rd.iter()).enumerate() {
            assert!(cells_equal(cu, cd), "plate-map cell ({r}, {c}) differs: {tag_us}={cu:?} vs {tag_de}={cd:?}");
        }
    }
    assert_eq!(origins_us, origins_de, "plate-map well provenance must be identical across locales");
    assert_eq!(snap_us.headers, vec!["+LPS", "-LPS", "=SUM(A1:A2)", "@ctrl", "Blank"], "plate-map must preserve +/-/=/@ group headers verbatim");
    // A2 was excluded in the raw readings CSV so `+LPS` receives only active well A1 (12.5).
    assert!(cells_equal(&snap_us.cells[0][0], &Cell::number(12.5)));
    assert!(cells_equal(&snap_us.cells[0][1], &Cell::number(1234.56)));
    assert!(cells_equal(&snap_us.cells[1][1], &Cell::number(0.15)));
    assert!(cells_equal(&snap_us.cells[0][2], &Cell::number(-8.5)));
    assert!(cells_equal(&snap_us.cells[0][3], &Cell::number(0.0125)));
    assert!(cells_equal(&snap_us.cells[0][4], &Cell::number(0.05)));
}

#[test]
fn ingestion_matrix_csv_and_pzfx_export_reimport_roundtrip() {
    let expected = canonical_cells();

    // 1. CSV export -> re-import in both `en-US` and `de-DE`.
    for locale in Locale::ALL {
        let tag = locale.label();
        let mut s = Session::new();
        build_exact_reference_sheet(&mut s, "src");

        // Lossless round-trip (`neutralize_formulas: false`) preserves `+`/`-`/`=`/`@` verbatim.
        let exp = ok_cmd(
            &mut s,
            "table.exportCsv",
            json!({
                "sheet_id": "src",
                "delimiter": locale.delimiter(),
                "decimal_separator": locale.decimal_sep(),
                "neutralize_formulas": false
            }),
        );
        let csv_text = exp.payload["csv"].as_str().expect("exported csv string");
        ok_cmd(
            &mut s,
            "table.importCsv",
            json!({
                "sheet_id": "reimp",
                "csv": csv_text,
                "archetype": "Column",
                "delimiter": locale.delimiter(),
                "decimal_separator": locale.decimal_sep(),
                "has_header": true,
                "has_row_titles": true
            }),
        );
        let snap = snapshot_column_sheet(ds(&s, "reimp"));
        compare_column_snapshot(&snap, &HOSTILE_HEADERS, Some(&HOSTILE_SUBJECTS), &expected)
            .unwrap_or_else(|e| panic!("CSV export->reimport (neutralize_formulas=false) [{tag}] failed: {e}"));

        // Default spreadsheet-safe export (`neutralize_formulas: true`) prefixes formula-like headers/cells with `'`.
        let exp_safe = ok_cmd(
            &mut s,
            "table.exportCsv",
            json!({
                "sheet_id": "src",
                "delimiter": locale.delimiter(),
                "decimal_separator": locale.decimal_sep()
            }),
        );
        let csv_safe = exp_safe.payload["csv"].as_str().expect("exported safe csv");
        assert!(csv_safe.contains("'+LPS") && csv_safe.contains("'=SUM(A1:A2)") && csv_safe.contains("'@ctrl"));
    }

    // 2. `.pzfx` export -> re-import preserves values, cell types, +/-/=/@ labels, dates, blank row,
    //    paired subject IDs, exclusion flags, AND emits an explicit warning for dropped exclusion notes.
    {
        let mut s = Session::new();
        build_exact_reference_sheet(&mut s, "src");

        let exp = ok_cmd(&mut s, "project.exportPzfx", json!({ "return_bytes": true }));
        let b64 = exp.payload["bytes_base64"].as_str().expect("pzfx base64");
        let preflight_dropped = exp.payload["preflight"]["dropped"].to_string().to_ascii_lowercase();
        assert!(
            exp.warnings.iter().any(|w| w.contains("Unrepresentable table features")) && preflight_dropped.contains("exclusion"),
            "project.exportPzfx must emit an explicit lossy warning + preflight detail when exclusion audit notes are dropped; warnings={:?}, dropped={}",
            exp.warnings,
            preflight_dropped
        );

        let mut s_reimp = Session::new();
        ok_cmd(&mut s_reimp, "table.importPzfx", json!({ "bytes_base64": b64 }));
        assert_eq!(s_reimp.document().data_sheets.len(), 1);
        let reimp_sheet = &s_reimp.document().data_sheets[0];
        let snap = snapshot_column_sheet(reimp_sheet);
        compare_column_snapshot(&snap, &HOSTILE_HEADERS, Some(&HOSTILE_SUBJECTS), &expected)
            .unwrap_or_else(|e| panic!("PZFX export->reimport failed: {e}"));
        assert!(snap.exclusion_notes.is_empty(), "pzfx format does not store exclusion audit notes (warned on export)");
    }
}

#[test]
fn ingestion_matrix_cb125_locale_disambiguation_across_paths() {
    // CB-125: Under de-DE (comma decimal), `"100.000"` and `"1.234"` must consistently
    // resolve as 100_000 and 1_234 across typed edit, clipboard paste, importCsv, and pasteLink,
    // while under en-US (dot decimal) they resolve as 100.0 and 1.234.
    let dir = TempDir::new("ingest-matrix-cb125");
    for locale in Locale::ALL {
        let tag = locale.label();
        let (exp_a, exp_b) = match locale {
            Locale::EnUs => (100.0, 1.234),
            Locale::DeDe => (100_000.0, 1_234.0),
        };
        let delim = locale.delimiter();

        // Typed edit
        let mut s_typed = Session::new();
        ok_cmd(&mut s_typed, "sheet.createData", json!({ "sheet_id": "t", "title": "T", "kind": "column", "cols": 1, "rows": 2 }));
        ok_cmd(
            &mut s_typed,
            "table.setCell",
            json!({ "sheet_id": "t", "row": 0, "col": 0, "value": "100.000", "decimal_separator": locale.decimal_sep() }),
        );
        ok_cmd(
            &mut s_typed,
            "table.setCell",
            json!({ "sheet_id": "t", "row": 1, "col": 0, "value": "1.234", "decimal_separator": locale.decimal_sep() }),
        );
        let snap_t = snapshot_column_sheet(ds(&s_typed, "t"));
        assert!(cells_equal(&snap_t.cells[0][0], &Cell::number(exp_a)), "typed [{tag}] 100.000 -> {:?}", snap_t.cells[0][0]);
        assert!(cells_equal(&snap_t.cells[1][0], &Cell::number(exp_b)), "typed [{tag}] 1.234 -> {:?}", snap_t.cells[1][0]);

        // Clipboard paste
        let mut s_paste = Session::new();
        ok_cmd(&mut s_paste, "sheet.createData", json!({ "sheet_id": "p", "title": "P", "kind": "column", "cols": 1, "rows": 2 }));
        ok_cmd(
            &mut s_paste,
            "table.paste",
            json!({ "sheet_id": "p", "text": "100.000\n1.234\n", "delimiter": "\t", "decimal_separator": locale.decimal_sep(), "start_row": 0, "start_col": 0 }),
        );
        let snap_p = snapshot_column_sheet(ds(&s_paste, "p"));
        assert!(cells_equal(&snap_p.cells[0][0], &Cell::number(exp_a)), "paste [{tag}] 100.000 -> {:?}", snap_p.cells[0][0]);
        assert!(cells_equal(&snap_p.cells[1][0], &Cell::number(exp_b)), "paste [{tag}] 1.234 -> {:?}", snap_p.cells[1][0]);

        // importCsv + pasteLink (with a non-ambiguous anchor value so delimiter/thousands inference is clear)
        let csv = match locale {
            Locale::EnUs => "Val\n100.000\n1.234\n0.5\n",
            Locale::DeDe => "Val\n100.000\n1.234\n0,5\n",
        };
        let path = dir.child(&format!("cb125_{tag}.csv"));
        fs::write(&path, csv).expect("write cb125 csv");

        let mut s_csv = Session::new();
        ok_cmd(
            &mut s_csv,
            "table.importCsv",
            json!({ "sheet_id": "c", "path": path.to_string_lossy(), "archetype": "Column", "delimiter": delim, "decimal_separator": locale.decimal_sep(), "has_header": true }),
        );
        let snap_c = snapshot_column_sheet(ds(&s_csv, "c"));
        assert!(
            cells_equal(&snap_c.cells[0][0], &Cell::number(exp_a)) && cells_equal(&snap_c.cells[1][0], &Cell::number(exp_b)),
            "importCsv [{tag}] got ({:?}, {:?}), expected ({exp_a}, {exp_b})",
            snap_c.cells[0][0],
            snap_c.cells[1][0]
        );

        let mut s_link = Session::new();
        ok_cmd(&mut s_link, "sheet.createData", json!({ "sheet_id": "l", "title": "L", "kind": "column", "cols": 1, "rows": 3 }));
        ok_cmd(
            &mut s_link,
            "table.pasteLink",
            json!({
                "target_sheet_id": "l",
                "source_path": path.to_string_lossy(),
                "delimiter": delim,
                "decimal_separator": locale.decimal_sep(),
                "anchor": { "row": 0, "col": 0 },
                "propagate_title_header": true
            }),
        );
        let snap_l = snapshot_column_sheet(ds(&s_link, "l"));
        assert!(cells_equal(&snap_l.cells[0][0], &Cell::number(exp_a)), "pasteLink [{tag}] 100.000 -> {:?}", snap_l.cells[0][0]);
        assert!(cells_equal(&snap_l.cells[1][0], &Cell::number(exp_b)), "pasteLink [{tag}] 1.234 -> {:?}", snap_l.cells[1][0]);
    }
}

#[test]
fn ingestion_matrix_structured_rows_paste_and_xy_dates_equivalence() {
    // 1. Structured `rows` clipboard paste preserves +/-/=/@ text and explicit `excluded: true` flags (CB-040)
    //    in both `en-US` and `de-DE`.
    for locale in Locale::ALL {
        let tag = locale.label();
        let mut s = Session::new();
        ok_cmd(&mut s, "sheet.createData", json!({ "sheet_id": "sr", "title": "SR", "kind": "column", "cols": 4, "rows": 2 }));
        ok_cmd(&mut s, "table.setTitles", json!({ "sheet_id": "sr", "titles": HOSTILE_HEADERS }));
        let (num_tok, excl_tok) = match locale {
            Locale::EnUs => ("12.5", "99.95"),
            Locale::DeDe => ("12,5", "99,95"),
        };
        ok_cmd(
            &mut s,
            "table.paste",
            json!({
                "sheet_id": "sr",
                "decimal_separator": locale.decimal_sep(),
                "start_row": 0,
                "start_col": 0,
                "rows": [
                    [num_tok, "+treat", "=1+1", { "value": excl_tok, "excluded": true, "decimal_separator": locale.decimal_sep() }],
                    ["2026-03-15", "-ctrl", "@tag", null]
                ]
            }),
        );
        let snap = snapshot_column_sheet(ds(&s, "sr"));
        assert!(cells_equal(&snap.cells[0][0], &Cell::number(12.5)), "structured rows [{tag}] (0,0)");
        assert_eq!(snap.cells[0][1], Cell::text("+treat"), "structured rows [{tag}] (0,1)");
        assert_eq!(snap.cells[0][2], Cell::text("=1+1"), "structured rows [{tag}] (0,2)");
        assert!(cells_equal(&snap.cells[0][3], &Cell::excluded_number(99.95)), "structured rows [{tag}] (0,3) excluded");
        assert_eq!(snap.cells[1][0], Cell::text("2026-03-15"), "structured rows [{tag}] (1,0) date");
        assert_eq!(snap.cells[1][1], Cell::text("-ctrl"), "structured rows [{tag}] (1,1)");
        assert_eq!(snap.cells[1][2], Cell::text("@tag"), "structured rows [{tag}] (1,2)");
        assert_eq!(snap.cells[1][3], Cell::empty(), "structured rows [{tag}] (1,3)");
    }

    // 2. XY table with ISO dates as X column stays identical (`CellValue::Text`) across
    //    `importCsv`, CSV export -> re-import, and `.pzfx` export -> re-import in both locales (CB-176).
    for locale in Locale::ALL {
        let tag = locale.label();
        let csv = match locale {
            Locale::EnUs => "Date,+LPS\n2026-03-15,12.5\n2026-03-16,99.95*\n,\n2026-03-17,0.15\n",
            Locale::DeDe => "Date;+LPS\n2026-03-15;12,5\n2026-03-16;99,95*\n;\n2026-03-17;0,15\n",
        };
        let mut s = Session::new();
        ok_cmd(
            &mut s,
            "table.importCsv",
            json!({
                "sheet_id": "xy-date",
                "csv": csv,
                "archetype": "XY",
                "delimiter": locale.delimiter(),
                "decimal_separator": locale.decimal_sep(),
                "has_header": true
            }),
        );
        let check_xy = |sheet: &DataSheet, label: &str| {
            let TableArchetype::Xy(xy) = &sheet.archetype else { panic!("{label}: expected XY") };
            assert_eq!(xy.x_title, "Date", "{label}: x_title");
            assert_eq!(xy.data_sets[0].title, "+LPS", "{label}: y_title");
            assert_eq!(xy.x_cells[0][0], Cell::text("2026-03-15"), "{label}: x[0]");
            assert_eq!(xy.x_cells[1][0], Cell::text("2026-03-16"), "{label}: x[1]");
            assert_eq!(xy.x_cells[2][0], Cell::empty(), "{label}: x[2] blank");
            assert_eq!(xy.x_cells[3][0], Cell::text("2026-03-17"), "{label}: x[3]");
            assert!(cells_equal(&xy.data_sets[0].cells[0][0], &Cell::number(12.5)), "{label}: y[0]");
            assert!(cells_equal(&xy.data_sets[0].cells[1][0], &Cell::excluded_number(99.95)), "{label}: y[1]");
            assert_eq!(xy.data_sets[0].cells[2][0], Cell::empty(), "{label}: y[2]");
            assert!(cells_equal(&xy.data_sets[0].cells[3][0], &Cell::number(0.15)), "{label}: y[3]");
        };
        check_xy(ds(&s, "xy-date"), &format!("xy importCsv [{tag}]"));

        let exp = ok_cmd(
            &mut s,
            "table.exportCsv",
            json!({ "sheet_id": "xy-date", "delimiter": locale.delimiter(), "decimal_separator": locale.decimal_sep(), "neutralize_formulas": false }),
        );
        ok_cmd(
            &mut s,
            "table.importCsv",
            json!({
                "sheet_id": "xy-reimp",
                "csv": exp.payload["csv"].as_str().expect("csv"),
                "archetype": "XY",
                "delimiter": locale.delimiter(),
                "decimal_separator": locale.decimal_sep(),
                "has_header": true
            }),
        );
        check_xy(ds(&s, "xy-reimp"), &format!("xy csv roundtrip [{tag}]"));

        let pzfx = ok_cmd(&mut s, "project.exportPzfx", json!({ "return_bytes": true }));
        let mut s2 = Session::new();
        ok_cmd(&mut s2, "table.importPzfx", json!({ "bytes_base64": pzfx.payload["bytes_base64"].as_str().expect("b64") }));
        check_xy(&s2.document().data_sheets[0], &format!("xy pzfx roundtrip [{tag}]"));
    }
}

fn first_variable(session: &Session) -> &VariableColumn {
    let TableArchetype::MultipleVariables(mv) = &ds(session, "mv").archetype else { panic!("multiple-variables sheet") };
    &mv.variables[0]
}

fn mv_session() -> Session {
    let mut session = Session::new();
    ok_cmd(&mut session, "sheet.createData", json!({ "sheet_id": "mv", "kind": "multiple_variables", "cols": 1, "rows": 4, "auto_graph": false }));
    session
}

#[test]
fn role_change_reads_text_numbers_with_the_supplied_decimal_separator() {
    for (separator, expected) in [(None, [1.5, 1234.5]), (Some(","), [1500.0, 1.2345])] {
        for (role, expect_locked) in [("continuous", true), ("auto", false)] {
            let mut session = mv_session();
            ok_cmd(&mut session, "table.setVariableRole", json!({ "sheet_id": "mv", "col": 0, "role": "categorical" }));
            let texts = if separator.is_some() { ["1.500", "1,2345"] } else { ["1.500", "1234.5"] };
            for (row, text) in texts.iter().enumerate() {
                ok_cmd(&mut session, "table.setCell", json!({ "sheet_id": "mv", "row": row, "col": 0, "value": text }));
            }
            let mut params = json!({ "sheet_id": "mv", "col": 0, "role": role });
            if let Some(sep) = separator {
                params["decimal_separator"] = json!(sep);
            }
            ok_cmd(&mut session, "table.setVariableRole", params);
            let var = first_variable(&session);
            assert_eq!((var.role, var.role_inferred), (VariableRole::Continuous, !expect_locked), "{separator:?} {role}");
            assert_eq!([cell_num(&session, "mv", 0, 0, 0), cell_num(&session, "mv", 1, 0, 0)], expected.map(Some), "{separator:?} {role}");
        }
    }
    let err =
        err_cmd(&mut mv_session(), "table.setVariableRole", json!({ "sheet_id": "mv", "col": 0, "role": "continuous", "decimal_separator": ";" }));
    assert_eq!(err.code, curvebook_engine::ErrorCode::BadInput);
}

#[test]
fn correcting_a_text_typo_returns_an_inferred_column_to_continuous() {
    let mut session = mv_session();
    let set = |session: &mut Session, row: usize, value: &str| {
        ok_cmd(session, "table.setCell", json!({ "sheet_id": "mv", "row": row, "col": 0, "value": value }));
    };
    set(&mut session, 0, "Ctrl");
    set(&mut session, 1, "Na");
    set(&mut session, 2, "7*");
    let var = first_variable(&session);
    assert_eq!((var.role, var.role_inferred), (VariableRole::Categorical, true));
    // Everything that is not a plain number still stays verbatim (`R36.8`).
    assert_eq!(var.cells[1].value, CellValue::Text(String::from("Na")));
    assert_eq!((&var.cells[2].value, var.cells[2].excluded), (&CellValue::Text(String::from("7*")), false));

    for (row, value) in ["5", "6", "7"].iter().enumerate() {
        set(&mut session, row, value);
    }
    let var = first_variable(&session);
    assert_eq!((var.role, var.role_inferred), (VariableRole::Continuous, true));
    assert_eq!(var.cells.iter().filter_map(Cell::active_number).collect::<Vec<_>>(), vec![5.0, 6.0, 7.0]);

    // A role the user chose keeps numeric-looking identifiers as text.
    ok_cmd(&mut session, "table.setVariableRole", json!({ "sheet_id": "mv", "col": 0, "role": "categorical" }));
    set(&mut session, 3, "007");
    assert_eq!(first_variable(&session).cells[3].value, CellValue::Text(String::from("007")));
}

#[test]
fn requested_decimal_comma_is_not_also_detected_as_the_column_delimiter() {
    let import = |csv: &str, extra: Value| {
        let mut params = json!({ "csv": csv, "title": "T", "archetype": "column", "header_rows": 0 });
        params.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        let mut s = Session::new();
        let out = s.execute("table.importCsv", params).expect("import");
        let ds = &s.document().data_sheets[0].archetype;
        let grid: Vec<Vec<Cell>> =
            (0..ds.row_count()).map(|r| (0..ds.column_count()).map(|c| ds.data_cell(CellCoord::new(r, c, 0)).cloned().unwrap()).collect()).collect();
        (grid, out.warnings.join("\n"))
    };
    let n = Cell::number;
    let clash = "comma is both the column delimiter and the decimal separator";

    let (grid, warnings) = import("1,5\n2,5\n3,5", json!({ "decimal_separator": "," }));
    assert_eq!(grid, [[n(1.5)], [n(2.5)], [n(3.5)]]);
    assert!(!warnings.contains(clash), "{warnings}");
    // Dot decimals, and commas that cannot be decimal marks, still separate columns.
    assert_eq!(import("1.5,2\n3.5,4", json!({ "decimal_separator": "." })).0, [[n(1.5), n(2.0)], [n(3.5), n(4.0)]]);
    assert_eq!(import("1,2,3\n4,5,6", json!({ "decimal_separator": "," })).0, [[n(1.0), n(2.0), n(3.0)], [n(4.0), n(5.0), n(6.0)]]);
    // Quoted decimal commas leave the comma free to separate columns.
    let (grid, warnings) = import("\"1,5\",\"2,5\"\n\"3,5\",\"4,5\"", json!({ "decimal_separator": "," }));
    assert_eq!(grid, [[n(1.5), n(2.5)], [n(3.5), n(4.5)]]);
    assert!(!warnings.contains(clash), "{warnings}");
    // An explicit clash is obeyed, and reported.
    let (grid, warnings) = import("1,5\n2,5", json!({ "decimal_separator": ",", "delimiter": "," }));
    assert_eq!(grid, [[n(1.0), n(5.0)], [n(2.0), n(5.0)]]);
    assert!(warnings.contains(clash), "{warnings}");
}

#[test]
fn csv_import_replace_preserves_dropped_exclusion_and_decimal_comma_warnings() {
    // Repro A (F20): replacing an existing MultipleVariables sheet drops the CoercedValue warning
    // about trailing-asterisk exclusions imported as active literal text.
    let mut s = Session::new();
    ok_cmd(&mut s, "sheet.createData", json!({ "sheet_id": "mv-rep", "kind": "multiple_variables", "cols": 1, "rows": 2 }));
    let rep_mv = ok_cmd(
        &mut s,
        "table.importCsv",
        json!({
            "sheet_id": "mv-rep",
            "replace": true,
            "archetype": "multiple_variables",
            "has_header": true,
            "csv": "Reading\n5.1\n5.3*\nn/d*\n"
        }),
    );
    assert!(
        rep_mv.warnings.iter().any(|w| w.contains("trailing-asterisk") && w.contains("2")),
        "expected dropped asterisk exclusion warning on replace: true import, got: {:?}",
        rep_mv.warnings
    );
    let mv_arch = &s.document().data_sheet(&SheetId::new("mv-rep")).unwrap().archetype;
    assert_eq!(mv_arch.data_cell(CellCoord::new(1, 0, 0)), Some(&Cell::text("5.3*")));
    assert_eq!(mv_arch.data_cell(CellCoord::new(2, 0, 0)), Some(&Cell::text("n/d*")));

    // Repro B (F20): replacing an existing sheet with delimiter="," and decimal_separator=","
    // skips decimal-comma-split detection and emits no warning.
    let mut s2 = Session::new();
    ok_cmd(&mut s2, "sheet.createData", json!({ "sheet_id": "col-rep", "kind": "column", "cols": 2, "rows": 1 }));
    let rep_dec = ok_cmd(
        &mut s2,
        "table.importCsv",
        json!({
            "sheet_id": "col-rep",
            "replace": true,
            "archetype": "column",
            "has_header": true,
            "delimiter": ",",
            "decimal_separator": ",",
            "csv": "A,B\n1,5,2,5\n"
        }),
    );
    assert!(
        rep_dec.warnings.iter().any(|w| w.contains("comma is both the column delimiter and the decimal separator")),
        "expected decimal-comma clash warning on replace: true import, got: {:?}",
        rep_dec.warnings
    );
    assert_eq!(s2.document().data_sheet(&SheetId::new("col-rep")).unwrap().archetype.column_count(), 4);
}

#[test]
fn csv_import_convert_x_time_unit_preserves_unrelated_coerced_value_warnings() {
    // Use 3 header columns with 4 unquoted numeric fragments per row so format-core emits the
    // decimal-comma-split CoercedValue warning alongside the elapsed-time X warning (note:
    // 2-column "Time,Y\n0:01,1,5\n" is currently missed by format-core's
    // detect_decimal_comma_split_columns because 0:01 is non-numeric so 2 fragments !> 2 headers).
    let csv = "Time,Y,Z\n0:01,1,5,2,5\n2024-01-05,3,5,4,5\n";

    // New-sheet path (F21).
    let mut s = Session::new();
    let out = ok_cmd(
        &mut s,
        "table.importCsv",
        json!({
            "sheet_id": "xy-new",
            "archetype": "xy",
            "has_header": true,
            "convert_x_time_unit": "seconds",
            "delimiter": ",",
            "decimal_separator": ",",
            "csv": csv
        }),
    );
    assert!(
        out.warnings.iter().all(|w| !w.contains("elapsed-time")),
        "converted elapsed-time warning should still be suppressed: {:?}",
        out.warnings
    );
    assert_eq!(
        out.warnings.iter().filter(|w| w.contains("date text")).count(),
        1,
        "remaining date-text warning should be emitted exactly once: {:?}",
        out.warnings
    );
    assert!(
        out.warnings.iter().any(|w| w.contains("comma is both the column delimiter and the decimal separator")),
        "expected decimal-comma clash warning to survive convert_x_time_unit (new sheet), got: {:?}",
        out.warnings
    );

    // Replace existing sheet path without filter (F20 + F21).
    let mut s2 = Session::new();
    ok_cmd(&mut s2, "sheet.createData", json!({ "sheet_id": "xy-rep", "kind": "xy", "cols": 1, "rows": 1 }));
    let rep_out = ok_cmd(
        &mut s2,
        "table.importCsv",
        json!({
            "sheet_id": "xy-rep",
            "replace": true,
            "archetype": "xy",
            "has_header": true,
            "convert_x_time_unit": "seconds",
            "delimiter": ",",
            "decimal_separator": ",",
            "csv": csv
        }),
    );
    assert!(
        rep_out.warnings.iter().all(|w| !w.contains("elapsed-time")),
        "converted elapsed-time warning should still be suppressed on replace: {:?}",
        rep_out.warnings
    );
    assert_eq!(
        rep_out.warnings.iter().filter(|w| w.contains("date text")).count(),
        1,
        "remaining date-text warning should be emitted exactly once on replace: {:?}",
        rep_out.warnings
    );
    assert!(
        rep_out.warnings.iter().any(|w| w.contains("comma is both the column delimiter and the decimal separator")),
        "expected decimal-comma clash warning to survive convert_x_time_unit (replace), got: {:?}",
        rep_out.warnings
    );
}

#[test]
fn csv_mv_untyped_leading_zero_ids_preserved_while_explicit_continuous_and_zeros_stay_numeric() {
    // 1. Untyped MV CSV (new, replace: true, replace: false, and live-linked replace: true):
    //    leading-zero IDs (including signed `+0042`/`-0042` and trailing-asterisk `0042*`) infer
    //    Categorical and preserve Text, while `0`, `-0`, `0.5`, `0,5`, and `0e3` stay numeric.
    let dir = TempWorkspace::new("f35-mv-lz");
    let linked_path = dir.workdir.join("mv_ids.csv");
    let eu_csv = "BatchID;Reading;Zeros\n00123;12,5;0\n0007;25,0;-0\n-0042;30,0;0,5\n0042*;37,5*;0e3\n";
    std::fs::write(&linked_path, eu_csv).unwrap();

    for (label, precreate, replace, link) in [
        ("new", false, false, false),
        ("replace_true", true, true, false),
        ("replace_false", true, false, false),
        ("replace_true_link", true, true, true),
    ] {
        let mut s = Session::new().with_path_policy(ExternalPathPolicy::workdir(&dir.workdir).unwrap());
        if precreate {
            ok_cmd(&mut s, "sheet.createData", json!({ "sheet_id": "mv-lz", "kind": "multiple_variables", "cols": 1, "rows": 1 }));
        }
        let mut params = json!({
            "sheet_id": "mv-lz",
            "has_header": true,
            "delimiter": ";",
            "decimal_separator": ",",
            "replace": replace,
            "link": link,
        });
        if !precreate || replace {
            params["archetype"] = json!("multiple_variables");
        }
        if link {
            params["path"] = json!(linked_path.display().to_string());
        } else {
            params["csv"] = json!(eu_csv);
        }
        let out = ok_cmd(&mut s, "table.importCsv", params);
        assert!(
            out.warnings.iter().any(|w| w.contains("BatchID") && w.contains("1 trailing-asterisk")),
            "{label}: expected trailing-asterisk warning for 0042*, got {:?}",
            out.warnings
        );
        let check = |session: &Session, phase: &str| {
            let TableArchetype::MultipleVariables(mv) = &ds(session, "mv-lz").archetype else { panic!("expected MultipleVariables") };
            assert_eq!((mv.variables[0].role, mv.variables[0].role_inferred), (VariableRole::Categorical, true), "{label}/{phase}");
            assert_eq!(
                mv.variables[0].cells.iter().cloned().collect::<Vec<_>>(),
                vec![Cell::text("00123"), Cell::text("0007"), Cell::text("-0042"), Cell::text("0042*")],
                "{label}/{phase} BatchID cells"
            );
            assert_eq!(mv.variables[1].role, VariableRole::Continuous, "{label}/{phase}");
            assert_eq!(mv.variables[1].cells[3], Cell::excluded_number(37.5), "{label}/{phase}");
            assert_eq!(mv.variables[2].role, VariableRole::Continuous, "{label}/{phase} Zeros must remain Continuous");
            assert_eq!(
                mv.variables[2].cells.iter().map(|c| c.active_number()).collect::<Vec<_>>(),
                vec![Some(0.0), Some(-0.0), Some(0.5), Some(0.0)],
                "{label}/{phase} Zeros numeric values"
            );
        };
        check(&s, "import");
        if link {
            ok_cmd(&mut s, "project.recalculate", json!({ "include_external_links": true }));
            check(&s, "refresh");
        }
    }

    // 2. Explicit locked `Continuous` MV column still parses `"007"` as `Number(7.0)` on `replace: false`,
    //    and `table.setVariableRole { role: "auto" }` does not coerce leading-zero text back to numbers.
    let mut s = mv_session();
    ok_cmd(&mut s, "table.setVariableRole", json!({ "sheet_id": "mv", "col": 0, "role": "continuous" }));
    ok_cmd(&mut s, "table.importCsv", json!({ "sheet_id": "mv", "replace": false, "has_header": true, "csv": "Code\n007\n0042\n" }));
    let var = first_variable(&s);
    assert_eq!((var.role, var.role_inferred), (VariableRole::Continuous, false));
    assert_eq!([cell_num(&s, "mv", 0, 0, 0), cell_num(&s, "mv", 1, 0, 0)], [Some(7.0), Some(42.0)]);

    // Switching an inferred leading-zero column via `role: "auto"` keeps Text; explicit `"continuous"` converts.
    let mut s2 = Session::new();
    ok_cmd(&mut s2, "table.importCsv", json!({ "sheet_id": "mv", "archetype": "multiple_variables", "has_header": true, "csv": "ID\n007\n0042\n" }));
    ok_cmd(&mut s2, "table.setCell", json!({ "sheet_id": "mv", "row": 1, "col": 0, "value": "0099" }));
    assert_eq!(first_variable(&s2).cells[1], Cell::text("0099"));
    ok_cmd(&mut s2, "table.setVariableRole", json!({ "sheet_id": "mv", "col": 0, "role": "auto" }));
    assert_eq!(first_variable(&s2).role, VariableRole::Categorical);
    assert_eq!(first_variable(&s2).cells[0], Cell::text("007"));
    ok_cmd(&mut s2, "table.setVariableRole", json!({ "sheet_id": "mv", "col": 0, "role": "continuous" }));
    assert_eq!(first_variable(&s2).role, VariableRole::Continuous);
    assert_eq!([cell_num(&s2, "mv", 0, 0, 0), cell_num(&s2, "mv", 1, 0, 0)], [Some(7.0), Some(99.0)]);
}

#[test]
fn delimited_export_excluded_modes_header_toggle_and_roundtrip() {
    let mut s = Session::new();
    ok_cmd(&mut s, "sheet.createData", json!({ "sheet_id": "mix", "title": "Mixed Export", "kind": "column", "cols": 2, "rows": 4 }));
    ok_cmd(&mut s, "table.setTitles", json!({ "sheet_id": "mix", "titles": ["Dose, \"ng/mL\"", "Notes"] }));
    let active_hi = 1.234_567_890_123_456_7_f64;
    let excl_hi = 45.678_901_234_567_89_f64;
    ok_cmd(
        &mut s,
        "table.setCells",
        json!({
            "sheet_id": "mix",
            "start_row": 0,
            "start_col": 0,
            "rows": [
                [0.0, "ok"],
                [active_hi, "QC_FAIL"],
                [excl_hi, "note, quoted"],
                [null, "keep"],
            ]
        }),
    );
    ok_cmd(
        &mut s,
        "table.excludeCells",
        json!({ "sheet_id": "mix", "range": { "start": { "row": 2, "col": 0, "subcol": 0 }, "end": { "row": 2, "col": 0, "subcol": 0 } }, "excluded": true }),
    );
    ok_cmd(
        &mut s,
        "table.excludeCells",
        json!({ "sheet_id": "mix", "range": { "start": { "row": 1, "col": 1, "subcol": 0 }, "end": { "row": 1, "col": 1, "subcol": 0 } }, "excluded": true }),
    );

    // 1. Default (`marked`, `include_column_titles = true`): full precision, zero warnings, lossless round-trip.
    let marked = ok_cmd(&mut s, "table.exportCsv", json!({ "sheet_id": "mix" }));
    assert_eq!(marked.payload["excluded_mode"], json!("marked"));
    assert_eq!(marked.payload["excluded_cells_count"], json!(2));
    assert_eq!(marked.payload["include_column_titles"], json!(true));
    assert!(marked.warnings.is_empty(), "marked export must not emit lossy warning, got {:?}", marked.warnings);
    let marked_csv = marked.payload["csv"].as_str().expect("marked csv");
    assert!(marked_csv.starts_with("\"Dose, \"\"ng/mL\"\"\",Notes\n"), "quoted header mismatch: {marked_csv}");
    assert!(marked_csv.contains(&format!("{active_hi}")), "full-precision active value missing: {marked_csv}");
    assert!(marked_csv.contains(&format!("{excl_hi}*")), "marked excluded number missing: {marked_csv}");
    assert!(marked_csv.contains("\"[excluded]:QC_FAIL\""), "marked excluded text missing: {marked_csv}");

    ok_cmd(
        &mut s,
        "table.importCsv",
        json!({
            "sheet_id": "mix-re-marked",
            "archetype": "column",
            "has_header": true,
            "csv": marked_csv,
        }),
    );
    let re_ds = s.document().data_sheet(&SheetId::new("mix-re-marked")).expect("reimported marked");
    let TableArchetype::Column(re_col) = &re_ds.archetype else { panic!("expected column") };
    assert_eq!(re_col.data_sets[0].title, "Dose, \"ng/mL\"");
    assert_eq!(re_col.data_sets[0].cell(0, 0), Some(&Cell::number(0.0)));
    assert_eq!(re_col.data_sets[0].cell(1, 0), Some(&Cell::number(active_hi)));
    assert_eq!(re_col.data_sets[0].cell(2, 0), Some(&Cell::excluded_number(excl_hi)));
    assert_eq!(re_col.data_sets[0].cell(3, 0), Some(&Cell::empty()));
    assert_eq!(re_col.data_sets[1].cell(1, 0), Some(&Cell::excluded_text("QC_FAIL")));

    // 2. `blank`: excluded cells become empty fields, lossy warning emitted with exact count.
    let blank = ok_cmd(&mut s, "table.exportCsv", json!({ "sheet_id": "mix", "excluded_mode": "blank" }));
    assert_eq!(blank.payload["excluded_mode"], json!("blank"));
    assert_eq!(blank.payload["excluded_cells_count"], json!(2));
    assert!(
        blank.warnings.iter().any(|w| w.contains("excluded_flags_dropped") && w.contains('2')),
        "blank export must warn about dropped flags: {:?}",
        blank.warnings
    );
    let blank_csv = blank.payload["csv"].as_str().expect("blank csv");
    assert!(!blank_csv.contains(&format!("{excl_hi}")) && !blank_csv.contains("QC_FAIL") && !blank_csv.contains("[excluded]:"));
    assert_eq!(blank_csv.lines().nth(1), Some("0,ok"));
    assert_eq!(blank_csv.lines().nth(2), Some(format!("{active_hi},").as_str()));
    assert_eq!(blank_csv.lines().nth(3), Some(",\"note, quoted\""));

    // 3. `plain_value` + `include_column_titles: false`: header omitted, raw values emitted, R39.2 sentinel reimport works.
    let plain = ok_cmd(&mut s, "table.exportCsv", json!({ "sheet_id": "mix", "excluded_mode": "plain_value", "include_column_titles": false }));
    assert_eq!(plain.payload["excluded_mode"], json!("plain_value"));
    assert_eq!(plain.payload["excluded_cells_count"], json!(2));
    assert_eq!(plain.payload["include_column_titles"], json!(false));
    assert!(plain.warnings.iter().any(|w| w.contains("excluded_flags_dropped") && w.contains('2')));
    let plain_csv = plain.payload["csv"].as_str().expect("plain csv");
    let plain_lines: Vec<&str> = plain_csv.lines().collect();
    assert_eq!(plain_lines.len(), 4, "header row must be omitted: {plain_csv}");
    assert_eq!(plain_lines[0], "0,ok");
    assert_eq!(plain_lines[1], format!("{active_hi},QC_FAIL"));
    assert_eq!(plain_lines[2], format!("{excl_hi},\"note, quoted\""));
    assert_eq!(plain_lines[3], ",keep");

    ok_cmd(
        &mut s,
        "table.importCsv",
        json!({
            "sheet_id": "mix-re-plain",
            "archetype": "column",
            "has_header": false,
            "filter": { "excluded_sentinels": ["QC_FAIL"] },
            "csv": plain_csv,
        }),
    );
    let re_plain = s.document().data_sheet(&SheetId::new("mix-re-plain")).expect("reimported plain");
    let TableArchetype::Column(rp) = &re_plain.archetype else { panic!("expected column") };
    assert_eq!(rp.data_sets[0].cell(0, 0), Some(&Cell::number(0.0)));
    assert_eq!(rp.data_sets[0].cell(2, 0), Some(&Cell::number(excl_hi)));
    assert_eq!(rp.data_sets[1].cell(1, 0), Some(&Cell::excluded_text("QC_FAIL")));

    // 4. Clean sheet with zero excluded cells emits no warning even under `plain_value`.
    ok_cmd(&mut s, "sheet.createData", json!({ "sheet_id": "clean", "title": "Clean", "kind": "column", "cols": 1, "rows": 1 }));
    ok_cmd(&mut s, "table.setCell", json!({ "sheet_id": "clean", "row": 0, "col": 0, "value": 1.5 }));
    let clean_out = ok_cmd(&mut s, "table.exportCsv", json!({ "sheet_id": "clean", "excluded_mode": "plain_value" }));
    assert_eq!(clean_out.payload["excluded_cells_count"], json!(0));
    assert!(clean_out.warnings.is_empty(), "clean sheet must not warn: {:?}", clean_out.warnings);
}
