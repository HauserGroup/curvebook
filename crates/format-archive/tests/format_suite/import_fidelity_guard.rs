//! Generative import-fidelity guard for `curvebook-format-archive`.
//!
//! Rule: every value in a file is imported unchanged, or the user is told via an
//! `ImportWarning` that names the difference. Each test writes raw archive bytes
//! directly from an independent ground-truth model (never deriving expected values
//! from a second import), imports via `import_prism_bytes`, and checks every cell,
//! upper/lower error subcolumn, X vs Y placement, date/end-date value, header, and
//! exclusion flag against the written ground truth.
//!
//! Zero external dev-dependencies: uses a deterministic seeded `SplitMix64` PRNG
//! and prints the seed and minimal failing case parameters on any assertion failure.

use std::collections::BTreeSet;

use curvebook_doc::{
    Cell, CellHorizontalAlignment, CellValue, ConstantValue, DataSheet, SubcolumnMode, TableArchetype, TableColumnTarget, VariableRole, XColumnMode,
};
use curvebook_format_archive::{export_prism_bytes, import_prism_bytes};
use curvebook_format_core::error::ImportWarning;
use serde_json::{Value, json};

use crate::common::{ExternalArchiveZipBuilder, build_zip_entries};

const DEFAULT_SEED: u64 = 0x2026_1228_A4C7_1F0D;

// Deterministically seeded SplitMix64 PRNG (zero external dev-dependencies).

#[derive(Clone)]
struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Self {
        Self(seed)
    }

    fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn range(&mut self, upper: usize) -> usize {
        assert!(upper > 0);
        (self.next_u64() as usize) % upper
    }

    fn bool(&mut self, numerator: usize, denominator: usize) -> bool {
        self.range(denominator) < numerator
    }

    fn choose<'a, T>(&mut self, items: &'a [T]) -> &'a T {
        &items[self.range(items.len())]
    }

    /// Generate a finite non-trivial numeric value alongside its canonical CSV token.
    fn number_and_token(&mut self) -> (f64, String) {
        match self.range(6) {
            0 => {
                let v = (self.range(19_999) as i64 - 9_999) as f64;
                (v, format!("{v:.0}"))
            }
            1 => {
                let whole = self.range(500) as i64 - 250;
                let frac = self.range(9_999) + 1;
                let s = format!("{whole}.{frac:04}");
                let v: f64 = s.parse().unwrap();
                (v, s)
            }
            2 => {
                let mant = ((self.range(900) + 100) as f64) / 100.0;
                let exp = self.range(17) as i32 - 8;
                let sign = if self.bool(1, 2) { "-" } else { "" };
                let s = format!("{sign}{mant:.2}e{exp}");
                let v: f64 = s.parse().unwrap();
                (v, s)
            }
            3 => {
                let v = 10.0_f64.powi(-(self.range(4) as i32 + 1)) * ((self.range(99) + 1) as f64);
                let s = format!("{v:.6}");
                let parsed: f64 = s.parse().unwrap();
                (parsed, s)
            }
            4 => {
                // Keep exact subnormals / extreme finite values inside representable range.
                const EXTREMES: &[(f64, &str)] =
                    &[(5e-324, "5e-324"), (2.225_073_858_507_201_4e-308, "2.2250738585072014e-308"), (1e150, "1e150"), (-1e150, "-1e150")];
                let (v, s) = *self.choose(EXTREMES);
                (v, s.to_owned())
            }
            _ => {
                // Avoid collisions with other subcolumns by encoding a high-precision fraction.
                let base = (self.range(9_000) + 1_000) as f64 / 100.0;
                let tweak = (self.range(999) + 1) as f64 * 0.0001;
                let s = format!("{:.4}", base + tweak);
                let v: f64 = s.parse().unwrap();
                (v, s)
            }
        }
    }

    fn distinct_positive_numbers(&mut self, count: usize) -> Vec<(f64, String)> {
        let mut out = Vec::with_capacity(count);
        for i in 0..count {
            let v = (i as f64) * 3.25 + ((self.range(200) + 1) as f64) / 100.0 + 1.0;
            let s = format!("{v:.2}");
            let parsed: f64 = s.parse().unwrap();
            out.push((parsed, s));
        }
        out
    }

    fn iso_date(&mut self) -> String {
        let year = 2018 + self.range(10);
        let month = 1 + self.range(12);
        let max_day = match month {
            2 => 28,
            4 | 6 | 9 | 11 => 30,
            _ => 31,
        };
        let day = 1 + self.range(max_day);
        format!("{year:04}-{month:02}-{day:02}")
    }

    fn hms(&mut self) -> (String, f64) {
        let h = self.range(48);
        let m = self.range(60);
        let s = self.range(60);
        let total_secs = (h as f64) * 3_600.0 + (m as f64) * 60.0 + (s as f64);
        (format!("{h:02}:{m:02}:{s:02}"), total_secs)
    }

    fn row_exclusions(&mut self, rows: usize) -> (BTreeSet<usize>, String) {
        let mut set = BTreeSet::new();
        for r in 0..rows {
            if self.bool(1, 3) {
                set.insert(r);
            }
        }
        (set.clone(), encode_row_ranges(&set))
    }
}

fn encode_row_ranges(rows: &BTreeSet<usize>) -> String {
    let mut parts = Vec::new();
    let mut iter = rows.iter().copied();
    let Some(mut start) = iter.next() else {
        return String::new();
    };
    let mut end = start;
    for r in iter {
        if r == end + 1 {
            end = r;
        } else {
            parts.push(if start == end { format!("{start}") } else { format!("{start}~{end}") });
            start = r;
            end = r;
        }
    }
    parts.push(if start == end { format!("{start}") } else { format!("{start}~{end}") });
    parts.join(",")
}

#[derive(Clone, Debug)]
enum ExpectedCell {
    Empty,
    Number(f64),
    Text(String),
}

fn csv_escape(field: &str) -> String {
    if field.contains([',', '"', '\n', '\r']) { format!("\"{}\"", field.replace('"', "\"\"")) } else { field.to_owned() }
}

fn assert_cell_value_eq(got: &CellValue, expected: &ExpectedCell, tol: f64, ctx: &str) {
    match (got, expected) {
        (CellValue::Empty, ExpectedCell::Empty) => {}
        (CellValue::Text(g), ExpectedCell::Text(e)) => assert_eq!(g, e, "{ctx}: text mismatch"),
        (CellValue::Number(g), ExpectedCell::Number(e)) => {
            if *e == 0.0 {
                assert_eq!(*g, 0.0, "{ctx}: expected 0.0, got {g:?}");
            } else {
                let scale = e.abs().max(1e-300);
                let diff = (g - e).abs();
                assert!(
                    g.is_finite() && diff <= scale * tol,
                    "{ctx}: numeric mismatch: got {g:?}, expected {e:?} (diff={diff:e}, tol={:e})",
                    scale * tol
                );
            }
        }
        _ => panic!("{ctx}: value kind mismatch: got {got:?}, expected {expected:?}"),
    }
}

fn dataset_json_with_attrs(title: &str, value_types: &[&str], exclusions: &[BTreeSet<usize>], censored: Option<&[BTreeSet<usize>]>) -> Value {
    let reps: Vec<Value> = value_types
        .iter()
        .enumerate()
        .map(|(i, vt)| {
            let mut attrs = Vec::new();
            if let Some(ex) = exclusions.get(i)
                && !ex.is_empty()
            {
                attrs.push(json!({ "rows": encode_row_ranges(ex), "attributes": ["EXCLUDED"] }));
            }
            if let Some(cs) = censored.and_then(|c| c.get(i))
                && !cs.is_empty()
            {
                attrs.push(json!({ "rows": encode_row_ranges(cs), "attributes": ["CENSORED"] }));
            }
            if attrs.is_empty() { json!({ "valueType": vt }) } else { json!({ "valueType": vt, "cellAttributes": attrs }) }
        })
        .collect();
    json!({ "title": title, "replicates": reps })
}

fn warning_messages(warnings: &[ImportWarning]) -> Vec<&str> {
    warnings.iter().map(|w| w.message.as_str()).collect()
}

fn data_sets_of(sheet: &DataSheet) -> &[curvebook_doc::DataSetColumn] {
    match &sheet.archetype {
        TableArchetype::Xy(t) => &t.data_sets,
        TableArchetype::Column(t) => &t.data_sets,
        TableArchetype::Grouped(t) => &t.data_sets,
        TableArchetype::Survival(t) => &t.cohorts,
        TableArchetype::Contingency(t) => &t.data_sets,
        TableArchetype::PartsOfWhole(t) => &t.data_sets,
        TableArchetype::Nested(_) => panic!("use groups on Nested"),
        TableArchetype::MultipleVariables(_) => panic!("use variables on MultipleVariables"),
    }
}

fn unit_seconds(unit: &str) -> f64 {
    match unit {
        "Seconds" => 1.0,
        "Minutes" => 60.0,
        "Hours" => 3_600.0,
        "Days" => 86_400.0,
        _ => panic!("unknown unit {unit}"),
    }
}

fn fmt_dot_num(v: f64, decimals: usize) -> String {
    format!("{v:.decimals$}")
}

fn fmt_grouped_num(v: f64, decimals: usize, thousands: char, decimal: char) -> String {
    let neg = v < 0.0;
    let abs_str = format!("{:.decimals$}", v.abs());
    let (int_part, frac_part) = abs_str.split_once('.').unwrap_or((&abs_str, ""));
    let mut grouped = String::new();
    for (idx, ch) in int_part.chars().rev().enumerate() {
        if idx > 0 && idx % 3 == 0 {
            grouped.push(thousands);
        }
        grouped.push(ch);
    }
    let grouped_int: String = grouped.chars().rev().collect();
    let sign = if neg { "-" } else { "" };
    if decimals == 0 { format!("{sign}{grouped_int}") } else { format!("{sign}{grouped_int}{decimal}{frac_part}") }
}

// 1. External `.prism` X column layouts & never shifting X into Y (CB-2039)

#[test]
fn import_fidelity_guard_external_xy_x_layouts_and_placement() {
    let mut rng = Rng::new(DEFAULT_SEED ^ 0x1001);
    const X_FORMATS: &[(&str, usize, &str)] = &[
        ("y_single", 1, "num"),
        ("y_replicates", 2, "num"),
        ("y_replicates", 3, "num"),
        ("y_replicates", 4, "num"),
        ("y_sd", 2, "num"),
        ("y_se", 2, "num"),
        ("y_cv", 2, "num"),
        ("y_sd_n", 3, "num"),
        ("y_se_n", 3, "num"),
        ("y_cv_n", 3, "num"),
        ("y_errorBar", 2, "num"),
        ("date", 1, "date"),
        ("date_se", 2, "date_se"),
        ("date_se", 2, "hms_unit"),
        ("timeSpan", 1, "hms_unit"),
        ("timeSpan", 1, "hms_unitless"),
        ("series", 0, "series"),
        ("unheard_of", 1, "num"),
    ];
    const UNITS: &[&str] = &["Seconds", "Minutes", "Hours", "Days"];
    const MISSING_WORDS: &[&str] = &["NA", "NaN", "null", ".", "n/a"];

    for case_idx in 0..80 {
        let (x_fmt, x_cols, kind) = X_FORMATS[case_idx % X_FORMATS.len()];
        let rows = 1 + rng.range(6);
        let y_count = 1 + rng.range(4);
        let has_rt = rng.bool(1, 2);
        let unit = *rng.choose(UNITS);
        let ctx_head =
            format!("seed={DEFAULT_SEED:#x} case={case_idx} x_fmt={x_fmt} x_cols={x_cols} kind={kind} rows={rows} y_count={y_count} rt={has_rt}");

        let start = (rng.range(20) as f64) * 0.5;
        let step = 0.5 + (rng.range(10) as f64) * 0.5;

        let mut rt_vals = Vec::with_capacity(rows);
        let mut x_expected: Vec<Vec<ExpectedCell>> = vec![Vec::with_capacity(rows); x_cols.max(1)];
        let mut x_tokens: Vec<Vec<String>> = vec![Vec::with_capacity(rows); x_cols];
        let mut x_excl = vec![BTreeSet::new(); x_cols.max(1)];
        let mut x_err_expected = Vec::with_capacity(rows);

        for r in 0..rows {
            rt_vals.push(format!("R{r}"));
            if kind == "series" {
                x_expected[0].push(ExpectedCell::Number(start + (r as f64) * step));
                if rng.bool(1, 4) {
                    x_excl[0].insert(r);
                }
            } else {
                for s in 0..x_cols {
                    if rng.bool(1, 5) {
                        x_excl[s].insert(r);
                    }
                    let (tok, exp) = match kind {
                        "num" if rng.bool(1, 8) => (String::new(), ExpectedCell::Empty),
                        "num" => { let (v, t) = rng.number_and_token(); (t, ExpectedCell::Number(v)) }
                        "date" | "date_se" if s == 1 && rng.bool(1, 4) => (String::new(), ExpectedCell::Empty),
                        "date" | "date_se" => { let d = rng.iso_date(); (d.clone(), ExpectedCell::Text(d)) }
                        "hms_unit" | "hms_unitless" => {
                            let (tok, secs) = rng.hms();
                            let denom = if kind == "hms_unitless" { 3_600.0 } else { unit_seconds(unit) };
                            (tok, ExpectedCell::Number(secs / denom))
                        }
                        _ => panic!("unexpected x kind {kind}"),
                    };
                    if kind == "date_se" || (kind == "hms_unit" && x_cols == 2) {
                        if s == 0 { x_expected[0].push(exp); } else { x_err_expected.push(exp); }
                    } else {
                        x_expected[s].push(exp);
                    }
                    x_tokens[s].push(tok);
                }
            }
        }

        let mut y_expected: Vec<Vec<ExpectedCell>> = vec![Vec::with_capacity(rows); y_count];
        let mut y_tokens: Vec<Vec<String>> = vec![Vec::with_capacity(rows); y_count];
        let mut y_excl = Vec::with_capacity(y_count);
        for c in 0..y_count {
            let (ex, _) = rng.row_exclusions(rows);
            y_excl.push(ex);
            for _r in 0..rows {
                match rng.range(10) {
                    0 => { y_tokens[c].push(String::new()); y_expected[c].push(ExpectedCell::Empty); }
                    1 => { let w = *rng.choose(MISSING_WORDS); y_tokens[c].push(w.to_owned()); y_expected[c].push(ExpectedCell::Text(w.to_owned())); }
                    _ => { let (v, t) = rng.number_and_token(); y_tokens[c].push(t); y_expected[c].push(ExpectedCell::Number(v)); }
                }
            }
        }

        let mut csv = String::new();
        for r in 0..rows {
            let mut fields = Vec::new();
            if has_rt { fields.push(csv_escape(&rt_vals[r])); }
            for x_col in &x_tokens { fields.push(csv_escape(&x_col[r])); }
            for y_col in &y_tokens { fields.push(csv_escape(&y_col[r])); }
            csv.push_str(&fields.join(","));
            csv.push('\n');
        }
        let y_uids: Vec<String> = (0..y_count).map(|c| format!("ds-y{c}")).collect();
        let mut table = json!({ "uid": "t-1", "format": "xy", "dataFormat": "y_single", "xDataSet": "ds-x", "xDataSetFormat": x_fmt, "dataSets": y_uids });
        if has_rt { table.as_object_mut().unwrap().insert(String::from("rowTitlesDataSet"), json!("ds-rt")); }
        let mut sheet_json = json!({ "uid": "d-1", "title": "XY Guard", "table": table });
        if kind == "hms_unit" { sheet_json.as_object_mut().unwrap().insert(String::from("dateTimeConversion"), json!({ "units": unit })); }
        let mut builder = ExternalArchiveZipBuilder::new("XY Guard").data_sheet_custom("d-1", sheet_json, Some(("t-1", csv.as_bytes())));
        if has_rt { builder = builder.str_dataset("ds-rt", "Row"); }
        let x_json = match kind {
            "series" => {
                let mut rep = json!({ "valueType": "real", "startValue": start, "interval": step });
                if !x_excl[0].is_empty() {
                    rep.as_object_mut()
                        .unwrap()
                        .insert(String::from("cellAttributes"), json!([{ "rows": encode_row_ranges(&x_excl[0]), "attributes": ["EXCLUDED"] }]));
                }
                json!({ "title": "XSeq", "replicates": [rep] })
            }
            "hms_unit" | "hms_unitless" => {
                let vts = vec!["timespan"; x_cols];
                let mut j = dataset_json_with_attrs("XTime", &vts, &x_excl, None);
                if kind == "hms_unit" {
                    j.as_object_mut().unwrap().insert(String::from("dateTimeConversion"), json!({ "units": unit }));
                }
                j
            }
            "date" | "date_se" => {
                let vts = vec!["date"; x_cols];
                dataset_json_with_attrs("XDate", &vts, &x_excl, None)
            }
            _ => {
                let vts = vec!["real"; x_cols];
                dataset_json_with_attrs("XNum", &vts, &x_excl, None)
            }
        };
        builder = builder.dataset_json("ds-x", x_json);
        for (c, uid) in y_uids.iter().enumerate() {
            builder = builder.dataset_json(uid, dataset_json_with_attrs(&format!("Y{c}"), &["real"], &[y_excl[c].clone()], None));
        }

        let rep = import_prism_bytes(&builder.build()).unwrap_or_else(|e| panic!("{ctx_head}: import error {e:?}"));
        assert_eq!(rep.document.data_sheets.len(), 1, "{ctx_head}: sheet was skipped: {:?}", warning_messages(&rep.warnings));
        let ds = &rep.document.data_sheets[0];
        let TableArchetype::Xy(xy) = &ds.archetype else { panic!("{ctx_head}: expected Xy") };

        assert_eq!(xy.x_mode, expected_xy_x_mode(x_fmt, kind, x_cols, unit, start, step), "{ctx_head}: x_mode mismatch");
        assert_xy_case_cells(ds, xy, x_fmt, kind, x_cols, rows, has_rt, &rt_vals, &x_expected, &x_err_expected, &x_excl, &y_expected, &y_excl, &rep.warnings, &ctx_head);
    }
    assert_ambiguous_and_missing_x();
}

fn expected_xy_x_mode(x_fmt: &str, kind: &str, x_cols: usize, unit: &str, start: f64, step: f64) -> XColumnMode {
    match x_fmt {
        "y_single" | "unheard_of" => XColumnMode::Numbers { subcolumn_mode: SubcolumnMode::Single },
        "y_replicates" => XColumnMode::Numbers { subcolumn_mode: SubcolumnMode::RawReplicates(x_cols) },
        "y_sd" | "y_cv" | "y_errorBar" => XColumnMode::Numbers { subcolumn_mode: SubcolumnMode::MeanSd },
        "y_se" => XColumnMode::Numbers { subcolumn_mode: SubcolumnMode::MeanSem },
        "y_sd_n" | "y_cv_n" => XColumnMode::Numbers { subcolumn_mode: SubcolumnMode::MeanSdN },
        "y_se_n" => XColumnMode::Numbers { subcolumn_mode: SubcolumnMode::MeanSemN },
        "date" | "date_se" => XColumnMode::DateOrElapsedTime { unit_label: if kind == "hms_unit" { unit.to_owned() } else { String::from("Date") } },
        "timeSpan" => XColumnMode::DateOrElapsedTime { unit_label: if kind == "hms_unitless" { String::from("Hours") } else { unit.to_owned() } },
        "series" => XColumnMode::GeneratedSequence { start, step, progression: curvebook_doc::SequenceProgression::Arithmetic },
        _ => panic!("unexpected x_fmt {x_fmt}"),
    }
}

#[allow(clippy::too_many_arguments)]
fn assert_xy_case_cells(
    ds: &DataSheet,
    xy: &curvebook_doc::XyTable,
    x_fmt: &str,
    kind: &str,
    x_cols: usize,
    rows: usize,
    has_rt: bool,
    rt_vals: &[String],
    x_expected: &[Vec<ExpectedCell>],
    x_err_expected: &[ExpectedCell],
    x_excl: &[BTreeSet<usize>],
    y_expected: &[Vec<ExpectedCell>],
    y_excl: &[BTreeSet<usize>],
    warnings: &[ImportWarning],
    ctx_head: &str,
) {
    let x_sub_check = if x_fmt == "date_se" { 1 } else { x_cols.max(1) };
    for r in 0..rows {
        if has_rt {
            assert_eq!(xy.row_titles[r], rt_vals[r], "{ctx_head}: row title [{r}]");
        }
        for s in 0..x_sub_check {
            if kind == "series" {
                match xy.x_cells[r].get(s) {
                    Some(got_cell) => {
                        assert_eq!(got_cell.value, CellValue::Empty, "{ctx_head}: series x[{r}][{s}] should be empty placeholder");
                        assert_eq!(got_cell.excluded, x_excl[s].contains(&r), "{ctx_head}: series x[{r}][{s}] exclusion mismatch");
                    }
                    None => assert!(!x_excl[s].contains(&r), "{ctx_head}: series x[{r}][{s}] missing placeholder for excluded row"),
                }
            } else {
                let got_cell = &xy.x_cells[r][s];
                assert_cell_value_eq(&got_cell.value, &x_expected[s][r], 1e-12, &format!("{ctx_head} x[{r}][{s}]"));
                assert_eq!(got_cell.excluded, x_excl[s].contains(&r), "{ctx_head}: x[{r}][{s}] exclusion mismatch");
            }
        }
    }
    if x_fmt == "date_se" && (x_err_expected.iter().any(|e| !matches!(e, ExpectedCell::Empty)) || !x_excl[1].is_empty()) {
        let fm = ds.format_metadata.as_ref().unwrap_or_else(|| panic!("{ctx_head}: date_se lost format_metadata"));
        assert_eq!(fm.x_error_cells.len(), rows, "{ctx_head}: x_error_cells len");
        for r in 0..rows {
            assert_cell_value_eq(&fm.x_error_cells[r].value, &x_err_expected[r], 1e-12, &format!("{ctx_head} x_err[{r}]"));
            assert_eq!(fm.x_error_cells[r].excluded, x_excl[1].contains(&r), "{ctx_head}: x_err[{r}] exclusion mismatch");
        }
        assert!(warnings.iter().any(|w| w.message.contains("date_se")), "{ctx_head}: expected date_se warning, got {:?}", warning_messages(warnings));
    }
    assert_eq!(xy.data_sets.len(), y_expected.len(), "{ctx_head}: y dataset count");
    for (c, y_col) in y_expected.iter().enumerate() {
        for (r, exp) in y_col.iter().enumerate() {
            let got_cell = &xy.data_sets[c].cells[r][0];
            assert_cell_value_eq(&got_cell.value, exp, 1e-12, &format!("{ctx_head} y[{c}][{r}]"));
            assert_eq!(got_cell.excluded, y_excl[c].contains(&r), "{ctx_head}: y[{c}][{r}] exclusion mismatch");
        }
    }
}

fn assert_ambiguous_and_missing_x() {
    // Contradictory / unknown X formats and missing X dataset without recorded format MUST skip with warning.
    for (x_fmt, declared) in [
        (Some("unheard_of"), Some(2)),
        (Some("unheard_of"), Some(0)),
        (Some("y_replicates"), Some(0)),
        (Some("y_single"), Some(2)),
        (Some("y_errorBar"), Some(1)),
        (Some("timeSpan"), Some(2)),
        (Some("date"), Some(2)),
        (Some("date_se"), Some(1)),
        (None, None),
    ] {
        let mut table = json!({ "uid": "t-1", "format": "xy", "dataFormat": "y_single", "xDataSet": "ds-x", "dataSets": ["ds-y0"] });
        if let Some(f) = x_fmt {
            table.as_object_mut().unwrap().insert(String::from("xDataSetFormat"), json!(f));
        }
        let mut builder = ExternalArchiveZipBuilder::new("Bad X").data_sheet("d-1", table, "1,2,50\n").dataset("ds-y0", "Y0", &["real"]);
        if let Some(reps) = declared {
            builder = builder.dataset("ds-x", "X", &vec!["real"; reps]);
        }
        let rep = import_prism_bytes(&builder.build()).unwrap();
        assert!(
            rep.document.data_sheets.is_empty(),
            "seed={DEFAULT_SEED:#x} x_fmt={x_fmt:?} declared={declared:?}: ambiguous X must skip table instead of shifting Y"
        );
        assert!(
            rep.warnings.iter().any(|w| w.message.contains("skipping table")),
            "seed={DEFAULT_SEED:#x} x_fmt={x_fmt:?} declared={declared:?}: missing skip warning: {:?}",
            warning_messages(&rep.warnings)
        );
    }

    // Missing X dataset JSON WITH recorded format preserves Y values and warns.
    for (x_fmt, x_vals, expected_x, warn_substr) in [
        ("y_single", "7.5,", ExpectedCell::Number(7.5), "without its title"),
        ("y_sd", "7.5,0.5,", ExpectedCell::Number(7.5), "without its title"),
        ("series", "", ExpectedCell::Empty, "left blank"),
    ] {
        let csv = format!("{x_vals}42.0\n");
        let zip = ExternalArchiveZipBuilder::new("Missing X Meta")
            .data_sheet_custom(
                "d-1",
                json!({
                    "uid": "d-1", "title": "Miss X",
                    "table": { "uid": "t-1", "format": "xy", "dataFormat": "y_single", "xDataSet": "ds-x", "xDataSetFormat": x_fmt, "dataSets": ["ds-y0"] }
                }),
                Some(("t-1", csv.as_bytes())),
            )
            .dataset("ds-y0", "Y0", &["real"])
            .build();
        let rep = import_prism_bytes(&zip).unwrap();
        assert_eq!(rep.document.data_sheets.len(), 1, "x_fmt={x_fmt}: should keep table");
        let TableArchetype::Xy(xy) = &rep.document.data_sheets[0].archetype else { panic!("expected Xy") };
        assert_cell_value_eq(&xy.data_sets[0].cells[0][0].value, &ExpectedCell::Number(42.0), 1e-12, &format!("missing-x {x_fmt} y"));
        if !matches!(expected_x, ExpectedCell::Empty) {
            assert_cell_value_eq(&xy.x_cells[0][0].value, &expected_x, 1e-12, &format!("missing-x {x_fmt} x"));
        }
        assert!(
            rep.warnings.iter().any(|w| w.message.contains(warn_substr)),
            "missing-x {x_fmt}: expected warning containing `{warn_substr}`, got {:?}",
            warning_messages(&rep.warnings)
        );
    }
}

// 2. Error subcolumns (upper vs lower), swaps, mismatches & exclusions (CB-2043/2044)

#[test]
fn import_fidelity_guard_external_error_subcolumns_and_exclusions() {
    let mut rng = Rng::new(DEFAULT_SEED ^ 0x2002);
    const DATA_FORMATS: &[(&str, usize)] = &[
        ("y_high_low", 3),
        ("y_plus_minus", 2),
        ("y_plus_minus", 3),
        ("y_sd", 2),
        ("y_se", 2),
        ("y_cv", 2),
        ("y_sd_n", 3),
        ("y_se_n", 3),
        ("y_cv_n", 3),
        ("y_replicates", 3),
    ];

    // Part A: 70 randomized matched tables checking every subcolumn, upper/lower swap, exclusion & title.
    for case_idx in 0..70 {
        let format = *rng.choose(&["xy", "grouped", "column"]);
        let (data_format, base_reps) = DATA_FORMATS[case_idx % DATA_FORMATS.len()];
        let rows = 1 + rng.range(5);
        let ds_count = 2 + rng.range(3);
        let use_own_titles = rng.bool(1, 2);
        let include_subcol_titles = rng.bool(2, 3);
        let ctx_head =
            format!("seed={DEFAULT_SEED:#x} err_case={case_idx} fmt={format} df={data_format} base_reps={base_reps} rows={rows} ds={ds_count}");

        let mut ds_reps = Vec::with_capacity(ds_count);
        for _ in 0..ds_count {
            if data_format == "y_plus_minus" {
                ds_reps.push(if rng.bool(1, 2) { 3 } else { 2 });
            } else {
                ds_reps.push(base_reps);
            }
        }
        let target_subs = match data_format {
            "y_high_low" | "y_plus_minus" | "y_sd_n" | "y_se_n" | "y_cv_n" | "y_replicates" => 3,
            _ => 2,
        };

        let mut raw_vals: Vec<Vec<Vec<(f64, String)>>> = Vec::new();
        let mut raw_excl: Vec<Vec<BTreeSet<usize>>> = Vec::new();
        let mut ds_titles = Vec::new();
        let mut raw_sub_titles: Vec<Vec<String>> = Vec::new();
        for c in 0..ds_count {
            ds_titles.push(format!("Grp{c}"));
            let reps = ds_reps[c];
            let mut cols_vals = vec![Vec::with_capacity(rows); reps];
            let mut cols_excl = Vec::with_capacity(reps);
            for _s in 0..reps {
                let (ex, _) = rng.row_exclusions(rows);
                cols_excl.push(ex);
            }
            for _r in 0..rows {
                let distinct = rng.distinct_positive_numbers(reps);
                for (s, item) in distinct.into_iter().enumerate() {
                    cols_vals[s].push(item);
                }
            }
            raw_vals.push(cols_vals);
            raw_excl.push(cols_excl);
            raw_sub_titles.push((0..target_subs).map(|s| format!("C{c}S{s}")).collect());
        }

        let mut csv = String::new();
        for r in 0..rows {
            let mut fields = Vec::new();
            if format == "xy" { fields.push(format!("{r}")); }
            for c in 0..ds_count { for s in 0..ds_reps[c] { fields.push(raw_vals[c][s][r].1.clone()); } }
            csv.push_str(&fields.join(","));
            csv.push('\n');
        }
        let y_uids: Vec<String> = (0..ds_count).map(|c| format!("ds-y{c}")).collect();
        let mut table = json!({ "uid": "t-1", "format": format, "dataFormat": data_format, "dataSets": y_uids });
        if format == "xy" {
            table.as_object_mut().unwrap().insert(String::from("xDataSet"), json!("ds-x"));
            table.as_object_mut().unwrap().insert(String::from("xDataSetFormat"), json!("y_single"));
        }
        if include_subcol_titles { table.as_object_mut().unwrap().insert(String::from("subcolumnTitlesDataSet"), json!("ds-sub")); }
        let mut sheet_json = json!({ "uid": "d-1", "title": "Err Guard", "table": table });
        if use_own_titles { sheet_json.as_object_mut().unwrap().insert(String::from("flags"), json!(["DATASETS_USES_OWN_TITLES"])); }
        let mut builder = ExternalArchiveZipBuilder::new("Err Guard").data_sheet_custom("d-1", sheet_json, Some(("t-1", csv.as_bytes())));
        if format == "xy" { builder = builder.dataset("ds-x", "X", &["real"]); }
        for c in 0..ds_count {
            let vts = vec!["real"; ds_reps[c]];
            builder = builder.dataset_json(&y_uids[c], dataset_json_with_attrs(&ds_titles[c], &vts, &raw_excl[c], None));
        }
        if include_subcol_titles {
            let titles_arr: Vec<Value> = (0..ds_count)
                .map(|c| {
                    let reps: Vec<Value> = (0..ds_reps[c]).map(|s| json!({ "replicate": s, "name": raw_sub_titles[c][s] })).collect();
                    json!({ "column": c, "replicates": reps })
                })
                .collect();
            builder = builder.json_entry("data/sets/ds-sub.json", json!({ "titles": titles_arr }));
        }

        let rep = import_prism_bytes(&builder.build()).unwrap_or_else(|e| panic!("{ctx_head}: {e:?}"));
        assert_eq!(rep.document.data_sheets.len(), 1, "{ctx_head}: skipped: {:?}", warning_messages(&rep.warnings));
        let sets = data_sets_of(&rep.document.data_sheets[0]);
        assert_eq!(sets.len(), ds_count, "{ctx_head}: dataset count");

        // Matched replicate counts must NOT emit a false mismatch warning.
        assert!(
            !rep.warnings.iter().any(|w| w.message.contains("columns than `")),
            "{ctx_head}: unexpected mismatch warning: {:?}",
            warning_messages(&rep.warnings)
        );

        assert_error_subcolumns_datasets(sets, data_format, &ds_reps, target_subs, rows, &ds_titles, &raw_vals, &raw_excl, include_subcol_titles, use_own_titles, &raw_sub_titles, &ctx_head);
    }
    check_mismatched_replicate_cases(&mut rng);
}

#[allow(clippy::too_many_arguments)]
fn assert_error_subcolumns_datasets(
    sets: &[curvebook_doc::DataSetColumn],
    data_format: &str,
    ds_reps: &[usize],
    target_subs: usize,
    rows: usize,
    ds_titles: &[String],
    raw_vals: &[Vec<Vec<(f64, String)>>],
    raw_excl: &[Vec<BTreeSet<usize>>],
    include_subcol_titles: bool,
    use_own_titles: bool,
    raw_sub_titles: &[Vec<String>],
    ctx_head: &str,
) {
    for (c, set) in sets.iter().enumerate() {
        assert_eq!(set.title, ds_titles[c], "{ctx_head}: ds[{c}] title");
        let swap_3 = data_format == "y_high_low" || (data_format == "y_plus_minus" && ds_reps[c] >= 3);
        let dup_2 = data_format == "y_plus_minus" && ds_reps[c] == 2;
        for r in 0..rows {
            for s in 0..target_subs {
                let src = match s {
                    1 if swap_3 => 2,
                    2 if swap_3 => 1,
                    2 if dup_2 => 1,
                    other => other,
                };
                let got = &set.cells[r][s];
                assert_cell_value_eq(&got.value, &ExpectedCell::Number(raw_vals[c][src][r].0), 1e-12, &format!("{ctx_head} ds[{c}][{r}][{s}]"));
                assert_eq!(got.excluded, raw_excl[c][src].contains(&r), "{ctx_head}: ds[{c}][{r}][{s}] exclusion (src={src})");
            }
        }
        if include_subcol_titles && (use_own_titles || c == 0 || ds_reps[c] >= target_subs) {
            let expected_titles: Vec<String> = (0..target_subs)
                .map(|s| {
                    let src = if swap_3 { match s { 1 => 2, 2 => 1, other => other } } else { s };
                    if src < ds_reps[c] { raw_sub_titles[c][src].clone() } else { String::new() }
                })
                .collect();
            assert_eq!(set.subcolumn_titles, expected_titles, "{ctx_head}: ds[{c}] subcolumn_titles");
        }
    }
}

fn check_mismatched_replicate_cases(rng: &mut Rng) {
    // Part B: 30 randomized mismatched-replicate cases (dataset 0 must NEVER read dataset 1).
    const MISMATCHES: &[(&str, [usize; 2], usize, &str)] = &[
        ("y_high_low", [2, 2], 3, "fewer"),
        ("y_high_low", [1, 1], 3, "fewer"),
        ("y_high_low", [3, 2], 3, "fewer"),
        ("y_plus_minus", [1, 1], 3, "fewer"),
        ("y_sd", [3, 2], 2, "more"),
        ("y_sd_n", [2, 3], 3, "fewer"),
        ("y_se_n", [2, 3], 3, "fewer"),
        ("y_single", [2, 1], 1, "more"),
    ];
    for case_idx in 0..30 {
        let (data_format, reps_pair, target_subs, expected_word) = MISMATCHES[case_idx % MISMATCHES.len()];
        let rows = 1 + rng.range(4);
        let ctx_head = format!("seed={DEFAULT_SEED:#x} mismatch_case={case_idx} df={data_format} reps={reps_pair:?}");
        let mut vals = Vec::new();
        for c in 0..2 {
            let distinct = rng.distinct_positive_numbers(rows * reps_pair[c]);
            let mut ds_v = vec![Vec::with_capacity(rows); reps_pair[c]];
            for r in 0..rows { for s in 0..reps_pair[c] { ds_v[s].push(distinct[r * reps_pair[c] + s].clone()); } }
            vals.push(ds_v);
        }
        let mut csv = String::new();
        for r in 0..rows {
            let mut fields = Vec::new();
            for c in 0..2 { for s in 0..reps_pair[c] { fields.push(vals[c][s][r].1.clone()); } }
            csv.push_str(&fields.join(","));
            csv.push('\n');
        }
        let zip = ExternalArchiveZipBuilder::new("Mismatch Guard")
            .typed_sheet(("d-1", "t-1"), "grouped", data_format, json!({}), &["ds-y0", "ds-y1"], &csv)
            .dataset("ds-y0", "Alpha", &vec!["real"; reps_pair[0]])
            .dataset("ds-y1", "Beta", &vec!["real"; reps_pair[1]])
            .build();
        let rep = import_prism_bytes(&zip).unwrap();
        let sets = data_sets_of(&rep.document.data_sheets[0]);
        let swap_3 = data_format == "y_high_low";
        for c in 0..2 {
            for r in 0..rows {
                for s in 0..target_subs {
                    let src = match s { 1 if swap_3 => 2, 2 if swap_3 => 1, other => other };
                    let expected = if src < reps_pair[c] { ExpectedCell::Number(vals[c][src][r].0) } else { ExpectedCell::Empty };
                    assert_cell_value_eq(&sets[c].cells[r][s].value, &expected, 1e-12, &format!("{ctx_head} ds[{c}][{r}][{s}]"));
                }
            }
        }
        let bad_name = if reps_pair[0] != target_subs { "`Alpha`" } else { "`Beta`" };
        assert!(
            rep.warnings.iter().any(|w| w.message.contains("columns than `") && w.message.contains(expected_word) && w.message.contains(bad_name)),
            "{ctx_head}: expected mismatch warning naming `{expected_word}` and {bad_name}, got {:?}",
            warning_messages(&rep.warnings)
        );
    }
}

// 3. Nested, Survival (CB-2038), Contingency, MultipleVariables, X-drops

#[test]
fn import_fidelity_guard_external_all_archetypes_and_x_drops() {
    let mut rng = Rng::new(DEFAULT_SEED ^ 0x3003);

    // 3A. Survival tables with numeric times, dates, date_se end dates, y_errorBar X error, CENSORED & exclusions.
    for case_idx in 0..25 {
        let mode = case_idx % 5;
        let rows = 2 + rng.range(5);
        let ctx_head = format!("seed={DEFAULT_SEED:#x} surv_case={case_idx} mode={mode} rows={rows}");
        let (x_excl, _) = rng.row_exclusions(rows);
        let (y_excl, _) = rng.row_exclusions(rows);
        let mut censored = BTreeSet::new();
        let mut time_expected = Vec::with_capacity(rows);
        let mut x_tok0 = Vec::with_capacity(rows);
        let mut x_tok1 = Vec::with_capacity(rows);
        let mut end_nonempty = 0_usize;
        let mut y_tok = Vec::with_capacity(rows);
        let mut y_expected = Vec::with_capacity(rows);

        for r in 0..rows {
            match mode {
                0 => {
                    let (v, t) = rng.number_and_token();
                    x_tok0.push(t);
                    time_expected.push(ExpectedCell::Number(v.abs()));
                    // Ensure non-negative elapsed time token matches.
                    let abs_tok = format!("{:.3}", v.abs() + 0.5);
                    let abs_v: f64 = abs_tok.parse().unwrap();
                    x_tok0[r] = abs_tok;
                    time_expected[r] = ExpectedCell::Number(abs_v);
                }
                1 => {
                    let d = rng.iso_date();
                    x_tok0.push(d.clone());
                    time_expected.push(ExpectedCell::Text(d));
                }
                2 => {
                    let d0 = rng.iso_date();
                    x_tok0.push(d0.clone());
                    time_expected.push(ExpectedCell::Text(d0));
                    if rng.bool(2, 3) {
                        x_tok1.push(rng.iso_date());
                        end_nonempty += 1;
                    } else {
                        x_tok1.push(String::new());
                    }
                }
                3 => {
                    let t0 = format!("{:.2}", (r as f64) * 2.0 + 1.0);
                    let v0: f64 = t0.parse().unwrap();
                    x_tok0.push(t0);
                    time_expected.push(ExpectedCell::Number(v0));
                    if rng.bool(2, 3) {
                        x_tok1.push(String::from("0.25"));
                        end_nonempty += 1;
                    } else {
                        x_tok1.push(String::new());
                    }
                }
                _ => {
                    let v = 1.0 + (r as f64) * 2.0;
                    time_expected.push(ExpectedCell::Number(v));
                }
            }
            if rng.bool(1, 5) {
                censored.insert(r);
                y_tok.push(String::new());
                y_expected.push(ExpectedCell::Number(0.0)); // default censored_code is 0
            } else if rng.bool(1, 2) {
                y_tok.push(String::from("1"));
                y_expected.push(ExpectedCell::Number(1.0));
            } else {
                y_tok.push(String::from("0"));
                y_expected.push(ExpectedCell::Number(0.0));
            }
        }

        let mut csv = String::new();
        for r in 0..rows {
            let mut fields = Vec::new();
            if mode != 4 {
                fields.push(x_tok0[r].clone());
            }
            if mode == 2 || mode == 3 {
                fields.push(x_tok1[r].clone());
            }
            fields.push(y_tok[r].clone());
            csv.push_str(&fields.join(","));
            csv.push('\n');
        }

        let (x_fmt, x_json) = match mode {
            0 => ("y_single", dataset_json_with_attrs("Time", &["real"], std::slice::from_ref(&x_excl), None)),
            1 => ("date", dataset_json_with_attrs("Start", &["date"], std::slice::from_ref(&x_excl), None)),
            2 => ("date_se", dataset_json_with_attrs("Span", &["date", "date"], &[x_excl.clone(), BTreeSet::new()], None)),
            3 => ("y_errorBar", dataset_json_with_attrs("Time", &["real", "real"], &[x_excl.clone(), BTreeSet::new()], None)),
            _ => {
                let mut rep = json!({ "valueType": "real", "startValue": 1.0, "interval": 2.0 });
                if !x_excl.is_empty() {
                    rep.as_object_mut()
                        .unwrap()
                        .insert(String::from("cellAttributes"), json!([{ "rows": encode_row_ranges(&x_excl), "attributes": ["EXCLUDED"] }]));
                }
                ("series", json!({ "title": "Time", "replicates": [rep] }))
            }
        };

        let zip = ExternalArchiveZipBuilder::new("Surv Guard")
            .typed_sheet(("d-1", "t-1"), "survival", "y_single", json!({ "xDataSet": "ds-x", "xDataSetFormat": x_fmt }), &["ds-c0"], &csv)
            .dataset_json("ds-x", x_json)
            .dataset_json("ds-c0", dataset_json_with_attrs("Cohort", &["int"], std::slice::from_ref(&y_excl), Some(&[censored])))
            .build();
        let rep = import_prism_bytes(&zip).unwrap();
        let TableArchetype::Survival(surv) = &rep.document.data_sheets[0].archetype else { panic!("{ctx_head}: expected Survival") };
        for r in 0..rows {
            assert_cell_value_eq(&surv.times[r].value, &time_expected[r], 1e-12, &format!("{ctx_head} time[{r}]"));
            assert_eq!(surv.times[r].excluded, x_excl.contains(&r), "{ctx_head}: time[{r}] excl");
            assert_cell_value_eq(&surv.cohorts[0].cells[r][0].value, &y_expected[r], 1e-12, &format!("{ctx_head} cohort[{r}]"));
            assert_eq!(surv.cohorts[0].cells[r][0].excluded, y_excl.contains(&r), "{ctx_head}: cohort[{r}] excl");
        }
        if mode == 1 || mode == 2 {
            assert!(
                rep.warnings.iter().any(|w| w.message.contains("as text")),
                "{ctx_head}: expected text time warning, got {:?}",
                warning_messages(&rep.warnings)
            );
        }
        if mode == 2 && end_nonempty > 0 {
            assert!(
                rep.warnings.iter().any(|w| w.message.contains(&format!("left out {end_nonempty} end date(s)"))),
                "{ctx_head}: expected end-date drop warning ({end_nonempty}), got {:?}",
                warning_messages(&rep.warnings)
            );
        }
        if mode == 3 && end_nonempty > 0 {
            assert!(
                rep.warnings.iter().any(|w| w.message.contains(&format!("left out {end_nonempty} X error value(s)"))),
                "{ctx_head}: expected X error drop warning ({end_nonempty}), got {:?}",
                warning_messages(&rep.warnings)
            );
        }
    }

    check_archetype_x_drops(&mut rng);
    check_multiple_variables_numeric_attrs(&mut rng);
}

fn check_archetype_x_drops(rng: &mut Rng) {
    // 3B. Nested, Contingency, Column, Grouped + X values dropped must warn.
    for case_idx in 0..30 {
        let format = *rng.choose(&["nested", "contingency", "column", "grouped"]);
        let rows = 2 + rng.range(4);
        let units = if format == "nested" { 2 + rng.range(3) } else { 1 };
        let attach_x = rng.bool(1, 2);
        let attach_series_x = !attach_x && rng.bool(1, 2);
        let ctx_head = format!("seed={DEFAULT_SEED:#x} arch_case={case_idx} fmt={format} units={units} attach_x={attach_x}");
        let mut x_filled = 0_usize;
        let mut vals = vec![Vec::with_capacity(rows); units];
        let mut excl = Vec::with_capacity(units);
        for _u in 0..units {
            excl.push(rng.row_exclusions(rows).0);
        }
        let mut csv = String::new();
        for r in 0..rows {
            let mut fields = Vec::new();
            if attach_x {
                if rng.bool(2, 3) {
                    fields.push(format!("{}", r + 1));
                    x_filled += 1;
                } else {
                    fields.push(String::new());
                }
            }
            for u in 0..units {
                let (v, t) = if format == "contingency" {
                    let n = rng.range(500);
                    (n as f64, format!("{n}"))
                } else {
                    rng.number_and_token()
                };
                vals[u].push(v);
                fields.push(t);
            }
            csv.push_str(&fields.join(","));
            csv.push('\n');
        }
        let df = if format == "nested" { "y_replicates" } else { "y_single" };
        let mut extra = json!({});
        if format == "nested" {
            extra.as_object_mut().unwrap().insert(String::from("replicatesCount"), json!(units));
        }
        if attach_x {
            extra.as_object_mut().unwrap().insert(String::from("xDataSet"), json!("ds-x"));
            extra.as_object_mut().unwrap().insert(String::from("xDataSetFormat"), json!("y_single"));
        } else if attach_series_x {
            extra.as_object_mut().unwrap().insert(String::from("xDataSet"), json!("ds-x"));
            extra.as_object_mut().unwrap().insert(String::from("xDataSetFormat"), json!("series"));
        }
        let mut builder = ExternalArchiveZipBuilder::new("Arch Guard")
            .typed_sheet(("d-1", "t-1"), format, df, extra, &["ds-y0"], &csv)
            .dataset_json("ds-y0", dataset_json_with_attrs("Col0", &vec!["real"; units], &excl, None));
        if attach_x {
            builder = builder.dataset("ds-x", "X", &["real"]);
        } else if attach_series_x {
            builder =
                builder.dataset_json("ds-x", json!({ "title": "X", "replicates": [{ "valueType": "real", "startValue": 0.0, "interval": 1.0 }] }));
        }
        let rep = import_prism_bytes(&builder.build()).unwrap();
        let cells = match &rep.document.data_sheets[0].archetype {
            TableArchetype::Nested(n) => &n.groups[0].cells,
            _ => &data_sets_of(&rep.document.data_sheets[0])[0].cells,
        };
        for r in 0..rows {
            for u in 0..units {
                assert_cell_value_eq(&cells[r][u].value, &ExpectedCell::Number(vals[u][r]), 1e-12, &format!("{ctx_head} [{r}][{u}]"));
                assert_eq!(cells[r][u].excluded, excl[u].contains(&r), "{ctx_head}: excl [{r}][{u}]");
            }
        }
        if attach_x && x_filled > 0 {
            assert!(
                rep.warnings.iter().any(|w| w.message.contains(&format!("left out {x_filled} X value(s)"))),
                "{ctx_head}: expected X drop warning ({x_filled}), got {:?}",
                warning_messages(&rep.warnings)
            );
        } else if attach_series_x {
            assert!(
                rep.warnings.iter().any(|w| w.message.contains("left out the generated X series")),
                "{ctx_head}: expected generated X series drop warning, got {:?}",
                warning_messages(&rep.warnings)
            );
        }
    }

}

fn check_multiple_variables_numeric_attrs(rng: &mut Rng) {
    // 3C. MultipleVariables (`VariableDataSet`) with NUMERIC + text overrides, string IDs, roles & exclusions.
    for case_idx in 0..25 {
        let rows = 2 + rng.range(5);
        let ctx_head = format!("seed={DEFAULT_SEED:#x} mv_case={case_idx} rows={rows}");
        let mut csv = String::new();
        let mut v0_exp = Vec::new();
        let mut v1_exp = Vec::new();
        let mut v2_exp = Vec::new();
        let (ex0, _) = rng.row_exclusions(rows);
        let mut text_override_rows = BTreeSet::new();
        let mut num_rows = BTreeSet::new();

        for r in 0..rows {
            // Variable 0: continuous numeric with occasional explicit text override.
            let (t0, e0) = if rng.bool(1, 3) {
                text_override_rows.insert(r);
                let s = format!("note-{r}");
                (s.clone(), ExpectedCell::Text(s))
            } else {
                num_rows.insert(r);
                let (v, t) = rng.number_and_token();
                (t, ExpectedCell::Number(v))
            };
            // Variable 1: string label preserving leading zeros & missing-value words.
            let s1 = *rng.choose(&["0042", "000", "NA", "null", "Grp A", "123"]);
            // Variable 2: categorical numeric-or-text.
            let (t2, e2) = if rng.bool(1, 2) {
                ("1".to_owned(), ExpectedCell::Number(1.0))
            } else {
                ("Ctrl".to_owned(), ExpectedCell::Text(String::from("Ctrl")))
            };
            csv.push_str(&format!("{},{},{}\n", csv_escape(&t0), csv_escape(s1), csv_escape(&t2)));
            v0_exp.push(e0);
            v1_exp.push(ExpectedCell::Text(s1.to_owned()));
            v2_exp.push(e2);
        }

        let mut v0_attrs = Vec::new();
        if !ex0.is_empty() {
            v0_attrs.push(json!({ "rows": encode_row_ranges(&ex0), "attributes": ["EXCLUDED"] }));
        }
        if !num_rows.is_empty() {
            v0_attrs.push(json!({ "rows": encode_row_ranges(&num_rows), "attributes": ["NUMERIC"] }));
        }
        if !text_override_rows.is_empty() {
            v0_attrs.push(json!({ "rows": encode_row_ranges(&text_override_rows), "attributes": ["BOLD"] }));
        }
        let zip = ExternalArchiveZipBuilder::new("MV Guard")
            .typed_sheet(("d-1", "t-1"), "multivariable", "y_single", json!({}), &["v0", "v1", "v2"], &csv)
            .dataset_json(
                "v0",
                json!({
                    "@class": "VariableDataSet", "title": "Measure", "currentType": "continuous", "isManual": true,
                    "replicates": [{ "valueType": "real", "commonAttributes": ["NUMERIC"], "cellAttributes": v0_attrs }]
                }),
            )
            .dataset_json(
                "v1",
                json!({
                    "@class": "VariableDataSet", "title": "ID", "currentType": "label", "isManual": true,
                    "replicates": [{ "valueType": "string" }]
                }),
            )
            .dataset_json(
                "v2",
                json!({
                    "@class": "VariableDataSet", "title": "Arm", "currentType": "categorical", "isManual": false,
                    "replicates": [{ "valueType": "real" }]
                }),
            )
            .build();
        let rep = import_prism_bytes(&zip).unwrap();
        let TableArchetype::MultipleVariables(mv) = &rep.document.data_sheets[0].archetype else { panic!("{ctx_head}: expected MultipleVariables") };
        assert_eq!(mv.variables[0].role, VariableRole::Continuous);
        assert!(!mv.variables[0].role_inferred);
        assert_eq!(mv.variables[1].role, VariableRole::Label);
        assert_eq!(mv.variables[2].role, VariableRole::Categorical);
        assert!(mv.variables[2].role_inferred);
        let mv_ctx = format!("{ctx_head} v0_attrs={v0_attrs:?}");
        for r in 0..rows {
            assert_cell_value_eq(&mv.variables[0].cells[r].value, &v0_exp[r], 1e-12, &format!("{mv_ctx} v0[{r}]"));
            assert_eq!(mv.variables[0].cells[r].excluded, ex0.contains(&r), "{mv_ctx}: v0[{r}] excl");
            assert_cell_value_eq(&mv.variables[1].cells[r].value, &v1_exp[r], 1e-12, &format!("{mv_ctx} v1[{r}]"));
            assert_cell_value_eq(&mv.variables[2].cells[r].value, &v2_exp[r], 1e-12, &format!("{mv_ctx} v2[{r}]"));
        }
    }
}

// 4. Rich text, headers, info constants & numeric underflow probes

#[test]
fn import_fidelity_guard_external_rich_text_headers_notes_and_info() {
    let mut rng = Rng::new(DEFAULT_SEED ^ 0x4004);
    for case_idx in 0..60 {
        let base_digit = 1 + rng.range(9);
        let sup_digit = rng.range(10);
        let use_comma_range = rng.bool(1, 2);
        let title_str = format!("X{base_digit}{sup_digit}");
        let range = if use_comma_range { String::from("2,1") } else { String::from("2~2") };
        let baseline = if rng.bool(1, 2) { "superscript" } else { "subscript" };
        let tag = if baseline == "superscript" { "sup" } else { "sub" };
        let expected_markup = format!("X{base_digit}<{tag}>{sup_digit}</{tag}>");
        let ctx_head = format!("seed={DEFAULT_SEED:#x} rt_case={case_idx} range={range} baseline={baseline}");

        let date_val = rng.iso_date();
        let leading_zero = format!("00{}", 10 + rng.range(89));
        let long_digits = format!("1234567890123456{:02}", rng.range(99));
        let (num_val, num_tok) = rng.number_and_token();
        let col_align = *rng.choose(&["left", "center", "right", "decimal"]);
        let expected_align = match col_align {
            "left" => CellHorizontalAlignment::Left,
            "center" => CellHorizontalAlignment::Center,
            "right" => CellHorizontalAlignment::Right,
            _ => CellHorizontalAlignment::Decimal,
        };

        let zip = ExternalArchiveZipBuilder::new("RT Guard")
            .data_sheet_custom(
                "d-1",
                json!({
                    "uid": "d-1",
                    "title": { "string": title_str, "formatting": [{ "range": range, "attributes": { "baseline": baseline } }] },
                    "cellAlignments": [{ "column": 0, "rows": "0", "alignment": col_align }],
                    "table": { "uid": "t-1", "format": "column", "dataFormat": "y_single", "dataSets": ["ds-0"] }
                }),
                Some(("t-1", b"10\n20\n")),
            )
            .json_entry(
                "data/sets/ds-0.json",
                json!({
                    "title": { "string": title_str, "formatting": [{ "range": range, "attributes": { "baseline": baseline } }] },
                    "replicates": [{ "valueType": "real", "cellAttributes": [{ "rows": "1", "attributes": ["SCI_NOTATION"] }] }]
                }),
            )
            .info_sheet(
                "info-1",
                json!({
                    "uid": "info-1",
                    "title": { "string": "InfoAB", "formatting": [{ "range": "4~5", "attributes": { "fontWeight": "bold" } }] },
                    "linkedDataSheetID": "d-1",
                    "alertText": { "string": "Note!", "formatting": [{ "range": "0~4", "attributes": { "italic": true } }] },
                    "constants": [
                        { "name": "", "value": "kept" },
                        { "name": "Code", "value": leading_zero },
                        { "name": "LongId", "value": long_digits },
                        { "name": "When", "value": date_val },
                        { "name": "Dose", "value": num_tok },
                        { "name": "SuperConst", "value": { "string": title_str, "formatting": [{ "range": range, "attributes": { "baseline": baseline } }] } }
                    ]
                }),
            )
            .build();

        let rep = import_prism_bytes(&zip).unwrap();
        let ds = &rep.document.data_sheets[0];
        assert_eq!(ds.title, expected_markup, "{ctx_head}: sheet title markup");
        assert_eq!(data_sets_of(ds)[0].title, expected_markup, "{ctx_head}: dataset title markup");
        let meta = ds.format_metadata.as_ref().expect("expected format_metadata");
        assert_eq!(meta.cell_alignment(TableColumnTarget::Data { col: 0, subcol: 0 }, 0), Some(expected_align), "{ctx_head}: align");
        assert!(meta.is_cell_scientific(TableColumnTarget::Data { col: 0, subcol: 0 }, 1), "{ctx_head}: sci");

        let info = &rep.document.info_sheets[0];
        assert_eq!(info.title, "Info<b>AB</b>", "{ctx_head}: info title markup");
        assert_eq!(info.alert_text.as_deref(), Some("<i>Note!</i>"), "{ctx_head}: alertText");
        assert_eq!(info.constants.len(), 6, "{ctx_head}: unnamed constant must be kept");
        assert!(rep.warnings.iter().any(|w| w.message.contains("unnamed constant")), "{ctx_head}: unnamed warning");
        assert_eq!(info.get_constant("Code").unwrap().value, ConstantValue::Text(leading_zero), "{ctx_head}: leading-zero ID");
        assert_eq!(info.get_constant("LongId").unwrap().value, ConstantValue::Text(long_digits), "{ctx_head}: long digit ID");
        assert_eq!(info.get_constant("When").unwrap().value, ConstantValue::Date(date_val), "{ctx_head}: date");
        let mant = num_tok.strip_prefix('-').unwrap_or(&num_tok).split(['e', 'E']).next().unwrap_or(&num_tok);
        let sig_digits = mant.bytes().filter(u8::is_ascii_digit).skip_while(|&b| b == b'0').count();
        match (&info.get_constant("Dose").unwrap().value, sig_digits > 15) {
            (ConstantValue::Text(got_txt), true) => assert_eq!(got_txt, &num_tok, "{ctx_head}: high-precision Dose text"),
            (ConstantValue::Number(got_num), false) => {
                assert_cell_value_eq(&CellValue::Number(*got_num), &ExpectedCell::Number(num_val), 1e-12, &format!("{ctx_head} Dose"));
            }
            (other, expect_text) => panic!("{ctx_head}: Dose tok={num_tok} (expect_text={expect_text}) got {other:?}"),
        }
        assert_eq!(info.get_constant("SuperConst").unwrap().value, ConstantValue::Text(expected_markup), "{ctx_head}: SuperConst");
    }

    // Extreme underflowing scientific notation in an info constant MUST NOT silently collapse to Number(0.0).
    let underflow_zip = ExternalArchiveZipBuilder::new("Info Underflow")
        .info_sheet("info-u", json!({ "uid": "info-u", "title": "U", "constants": [{ "name": "Tiny", "value": "1e-999" }] }))
        .build();
    let rep = import_prism_bytes(&underflow_zip).unwrap();
    let tiny = &rep.document.info_sheets[0].get_constant("Tiny").unwrap().value;
    let silent_zero = matches!(tiny, ConstantValue::Number(v) if *v == 0.0)
        && !rep.warnings.iter().any(|w| w.message.contains("1e-999") || w.message.contains("Tiny"));
    assert!(
        !silent_zero,
        "seed={DEFAULT_SEED:#x}: info constant `1e-999` silently underflowed to {tiny:?} with warnings {:?}",
        warning_messages(&rep.warnings)
    );
}

// 5. Legacy `.prism` CSV/TSV archives: separators & grouped thousands (CB-2037)

#[test]
fn import_fidelity_guard_legacy_csv_separators_thousands_and_exclusions() {
    let mut rng = Rng::new(DEFAULT_SEED ^ 0x5005);
    for case_idx in 0..60 {
        let locale_mode = case_idx % 3;
        let (delim, dec, thousands, ext) = match locale_mode {
            0 => (',', '.', Some(','), "csv"),
            1 => (';', ',', Some('.'), "csv"),
            _ => ('\t', '.', None, "tsv"),
        };
        let kind = *rng.choose(&["column", "xy", "grouped"]);
        let rows = 2 + rng.range(5);
        let cols = 2 + rng.range(3);
        let decimals = 1 + rng.range(3);
        let ctx_head = format!("seed={DEFAULT_SEED:#x} legacy_case={case_idx} delim={delim:?} dec={dec:?} th={thousands:?} kind={kind}");

        let mut expected = vec![Vec::with_capacity(rows); cols];
        let mut excl = vec![vec![false; rows]; cols];
        let mut csv = String::new();
        let headers: Vec<String> = (0..cols).map(|c| if kind == "xy" && c == 0 { String::from("X") } else { format!("Col{c}") }).collect();
        csv.push_str(&headers.join(&delim.to_string()));
        csv.push('\n');

        for r in 0..rows {
            let mut fields = Vec::new();
            for c in 0..cols {
                // Force values >= 1000 often to exercise grouped thousands parsing (CB-2037).
                let mag = if rng.bool(2, 3) { 1_000.0 + (rng.range(99_000) as f64) } else { rng.range(900) as f64 };
                let frac = (rng.range(10_usize.pow(decimals as u32)) as f64) / 10_f64.powi(decimals as i32);
                let sign = if rng.bool(1, 5) { -1.0 } else { 1.0 };
                let raw_val = sign * (mag + frac);
                let formatted = match thousands {
                    Some(th) if raw_val.abs() >= 1_000.0 => fmt_grouped_num(raw_val, decimals, th, dec),
                    _ => fmt_dot_num(raw_val, decimals).replace('.', &dec.to_string()),
                };
                let parsed: f64 = fmt_dot_num(raw_val, decimals).parse().unwrap();
                let is_ex = rng.bool(1, 6);
                excl[c][r] = is_ex;
                expected[c].push(parsed);
                let tok = if is_ex { format!("{formatted}*") } else { formatted };
                fields.push(csv_escape(&tok));
            }
            csv.push_str(&fields.join(&delim.to_string()));
            csv.push('\n');
        }

        let path = format!("data/table.{ext}");
        let manifest = serde_json::to_vec(&json!({
            "title": "Legacy Guard",
            "sheets": [{
                "title": "T1",
                "kind": kind,
                "csvPath": path,
                "delimiter": delim,
                "decimalSeparator": dec,
                "hasRowTitles": false
            }]
        }))
        .unwrap();
        let zip = build_zip_entries(&[("manifest.json", &manifest), (&path, csv.as_bytes())]);
        let rep = import_prism_bytes(&zip).unwrap_or_else(|e| panic!("{ctx_head}: {e:?}"));
        assert_eq!(rep.document.data_sheets.len(), 1, "{ctx_head}: expected 1 sheet");
        let ds = &rep.document.data_sheets[0];
        if kind == "xy" {
            let TableArchetype::Xy(xy) = &ds.archetype else { panic!("{ctx_head}: expected Xy") };
            for r in 0..rows {
                assert_cell_value_eq(&xy.x_cells[r][0].value, &ExpectedCell::Number(expected[0][r]), 1e-9, &format!("{ctx_head} x[{r}]"));
                assert_eq!(xy.x_cells[r][0].excluded, excl[0][r], "{ctx_head}: x[{r}] excl");
                for c in 1..cols {
                    assert_cell_value_eq(
                        &xy.data_sets[c - 1].cells[r][0].value,
                        &ExpectedCell::Number(expected[c][r]),
                        1e-9,
                        &format!("{ctx_head} y[{}][{r}]", c - 1),
                    );
                    assert_eq!(xy.data_sets[c - 1].cells[r][0].excluded, excl[c][r], "{ctx_head}: y[{}][{r}] excl", c - 1);
                }
            }
        } else {
            let sets = data_sets_of(ds);
            for c in 0..cols {
                for r in 0..rows {
                    assert_cell_value_eq(&sets[c].cells[r][0].value, &ExpectedCell::Number(expected[c][r]), 1e-9, &format!("{ctx_head} c[{c}][{r}]"));
                    assert_eq!(sets[c].cells[r][0].excluded, excl[c][r], "{ctx_head}: c[{c}][{r}] excl");
                }
            }
        }
    }
}

// 6. External `.prism` CSV special tokens (underflow, grouped, dates, NA)

#[test]
fn import_fidelity_guard_external_csv_special_tokens() {
    let mut rng = Rng::new(DEFAULT_SEED ^ 0x6006);

    // 6A. Dotted day.month numbers in a `date` X column must warn when read as numbers.
    for case_idx in 0..20 {
        let day = 1 + rng.range(28);
        let month = 1 + rng.range(12);
        let tok = format!("{day}.{month:02}");
        let expected_num: f64 = tok.parse().unwrap();
        let csv = format!("{tok},10\n");
        let zip = ExternalArchiveZipBuilder::new("Date Dot")
            .typed_sheet(("d-1", "t-1"), "xy", "y_single", json!({ "xDataSet": "ds-x", "xDataSetFormat": "date" }), &["ds-y"], &csv)
            .dataset("ds-x", "Date", &["date"])
            .dataset("ds-y", "Y", &["real"])
            .build();
        let rep = import_prism_bytes(&zip).unwrap();
        let TableArchetype::Xy(xy) = &rep.document.data_sheets[0].archetype else { panic!("expected Xy") };
        if let CellValue::Number(n) = xy.x_cells[0][0].value {
            assert!((n - expected_num).abs() <= 1e-12, "case {case_idx} tok={tok}: got {n}");
            assert!(
                rep.warnings.iter().any(|w| w.message.contains("day.month") && w.message.contains(&tok)),
                "case {case_idx} tok={tok}: dotted date parsed as number without day.month warning: {:?}",
                warning_messages(&rep.warnings)
            );
        }
    }

    // 6B. Grouped thousands, decimal commas, missing-value words, and extreme underflow/overflow tokens.
    const SPECIAL: &[&str] = &["1,234.5", "12,345,678.9", "12,5", "NA", "NaN", "null", ".", "n/a", "1e-999", "1e999"];
    for case_idx in 0..40 {
        let tok = SPECIAL[case_idx % SPECIAL.len()];
        let csv = format!("{},5.0\n", csv_escape(tok));
        let zip = ExternalArchiveZipBuilder::new("Special Token")
            .column_sheet("d-1", "t-1", "y_single", &["ds-0", "ds-1"], &csv)
            .dataset("ds-0", "S", &["real"])
            .dataset("ds-1", "Check", &["real"])
            .build();
        let rep = import_prism_bytes(&zip).unwrap();
        let got = &data_sets_of(&rep.document.data_sheets[0])[0].cells[0][0].value;
        // Neighboring column must never shift.
        assert_cell_value_eq(&data_sets_of(&rep.document.data_sheets[0])[1].cells[0][0].value, &ExpectedCell::Number(5.0), 1e-12, tok);

        match tok {
            "NA" | "NaN" | "null" | "." | "n/a" => {
                assert_eq!(got, &CellValue::Text(tok.to_owned()), "seed={DEFAULT_SEED:#x} missing word `{tok}` altered to {got:?}");
            }
            "1e-999" => {
                let silent_zero = matches!(got, CellValue::Number(v) if *v == 0.0)
                    && !rep.warnings.iter().any(|w| w.message.contains("1e-999") || w.message.contains("underflow"));
                assert!(
                    !silent_zero,
                    "seed={DEFAULT_SEED:#x}: external `.prism` CSV cell `1e-999` silently underflowed to {got:?} with warnings {:?}",
                    warning_messages(&rep.warnings)
                );
            }
            "1e999" => {
                let silent_bad = !matches!(got, CellValue::Text(s) if s == "1e999")
                    && !rep.warnings.iter().any(|w| w.message.contains("1e999") || w.message.contains("overflow"));
                assert!(
                    !silent_bad,
                    "seed={DEFAULT_SEED:#x}: external `.prism` CSV cell `1e999` silently became {got:?} with warnings {:?}",
                    warning_messages(&rep.warnings)
                );
            }
            "1,234.5" => {
                let ok = matches!(got, CellValue::Number(v) if (v - 1234.5).abs() <= 1e-9)
                    || matches!(got, CellValue::Text(s) if s == tok)
                    || rep.warnings.iter().any(|w| w.message.contains(tok));
                assert!(ok, "seed={DEFAULT_SEED:#x}: `{tok}` silently corrupted to {got:?}");
            }
            "12,345,678.9" => {
                let ok = matches!(got, CellValue::Number(v) if (v - 12_345_678.9).abs() <= 1e-6)
                    || matches!(got, CellValue::Text(s) if s == tok)
                    || rep.warnings.iter().any(|w| w.message.contains(tok));
                assert!(ok, "seed={DEFAULT_SEED:#x}: `{tok}` silently corrupted to {got:?}");
            }
            "12,5" => {
                let ok = matches!(got, CellValue::Number(v) if (v - 12.5).abs() <= 1e-9)
                    || matches!(got, CellValue::Text(s) if s == tok)
                    || rep.warnings.iter().any(|w| w.message.contains(tok));
                assert!(ok, "seed={DEFAULT_SEED:#x}: `{tok}` silently corrupted to {got:?}");
            }
            _ => {}
        }
    }
}

// 7. Embedded `.pzfx` forwarding & export->import against original truth

#[test]
fn import_fidelity_guard_embedded_pzfx_and_roundtrip_fidelity() {
    let mut rng = Rng::new(DEFAULT_SEED ^ 0x7007);

    // 7A. Embedded `.pzfx` inside a legacy `.prism` archive forwards warnings and preserves superscripts & exclusions.
    for case_idx in 0..15 {
        let base = 1 + rng.range(9);
        let sup = rng.range(10);
        let (num_v, num_tok) = rng.number_and_token();
        let pzfx = format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<GraphPadPrismFile PrismXMLVersion="5.00">
  <Table ID="Table0" TableType="OneWay" YFormat="none">
    <Title>Embedded {case_idx}</Title>
    <YColumn Width="81" Decimals="2" Subcolumns="1">
      <Title>Values</Title>
      <Subcolumn>
        <d>{num_tok}</d>
        <d Excluded="1">{num_tok}</d>
        <d>{base}<Font Super="1">{sup}</Font></d>
      </Subcolumn>
    </YColumn>
  </Table>
</GraphPadPrismFile>"#
        );
        let zip = build_zip_entries(&[("embedded.pzfx", pzfx.as_bytes())]);
        let rep = import_prism_bytes(&zip).unwrap();
        assert_eq!(rep.document.data_sheets.len(), 1, "embedded pzfx case {case_idx}");
        let col = &data_sets_of(&rep.document.data_sheets[0])[0];
        assert_cell_value_eq(&col.cells[0][0].value, &ExpectedCell::Number(num_v), 1e-12, &format!("pzfx case {case_idx} r0"));
        assert!(!col.cells[0][0].excluded);
        assert_cell_value_eq(&col.cells[1][0].value, &ExpectedCell::Number(num_v), 1e-12, &format!("pzfx case {case_idx} r1"));
        assert!(col.cells[1][0].excluded, "pzfx case {case_idx} r1 exclusion dropped");
        // CB-1753: `<Font Super="1">` digit MUST NOT be silently glued into `Number(base*10+sup)` without warning.
        let glued = (base * 10 + sup) as f64;
        let got_sup = &col.cells[2][0].value;
        let silently_glued = matches!(got_sup, CellValue::Number(n) if (n - glued).abs() < 1e-9)
            && !rep.warnings.iter().any(|w| w.message.contains("super") || w.message.contains("script"));
        assert!(
            !silently_glued,
            "seed={DEFAULT_SEED:#x} pzfx case {case_idx}: `{base}<Font Super=\"1\">{sup}</Font>` silently glued into {got_sup:?} with warnings {:?}",
            warning_messages(&rep.warnings)
        );
    }

    // 7B. Export->import checked against the ORIGINAL ground-truth model (never second import vs second import).
    for case_idx in 0..15 {
        let rows = 2 + rng.range(5);
        let mut x_gt = Vec::with_capacity(rows);
        let mut y_gt = Vec::with_capacity(rows);
        let mut lo_gt = Vec::with_capacity(rows);
        let mut hi_gt = Vec::with_capacity(rows);
        let mut excl_gt = vec![[false; 3]; rows];

        let mut xy = curvebook_doc::XyTable::new(SubcolumnMode::MeanLowHigh, 1, rows).unwrap();
        for r in 0..rows {
            let distinct = rng.distinct_positive_numbers(4);
            x_gt.push(distinct[0].0);
            y_gt.push(distinct[1].0);
            lo_gt.push(distinct[2].0);
            hi_gt.push(distinct[3].0);
            excl_gt[r] = [rng.bool(1, 4), rng.bool(1, 4), rng.bool(1, 4)];
            xy.x_cells[r][0] = Cell::number(x_gt[r]);
            xy.data_sets[0].cells[r][0] = if excl_gt[r][0] { Cell::excluded_number(y_gt[r]) } else { Cell::number(y_gt[r]) };
            xy.data_sets[0].cells[r][1] = if excl_gt[r][1] { Cell::excluded_number(lo_gt[r]) } else { Cell::number(lo_gt[r]) };
            xy.data_sets[0].cells[r][2] = if excl_gt[r][2] { Cell::excluded_number(hi_gt[r]) } else { Cell::number(hi_gt[r]) };
        }
        let mut doc = curvebook_doc::ProjectDocument::new("RT Truth").unwrap();
        doc.add_data_sheet(DataSheet::new("d-rt", "Asym", TableArchetype::Xy(xy)).unwrap()).unwrap();
        let exported = export_prism_bytes(&doc).unwrap();
        let re = import_prism_bytes(&exported.bytes).unwrap();
        let TableArchetype::Xy(xy_re) = &re.document.data_sheets[0].archetype else { panic!("expected Xy") };
        for r in 0..rows {
            assert_cell_value_eq(&xy_re.x_cells[r][0].value, &ExpectedCell::Number(x_gt[r]), 1e-12, &format!("rt {case_idx} x[{r}]"));
            assert_cell_value_eq(&xy_re.data_sets[0].cells[r][0].value, &ExpectedCell::Number(y_gt[r]), 1e-12, &format!("rt {case_idx} mean[{r}]"));
            assert_cell_value_eq(&xy_re.data_sets[0].cells[r][1].value, &ExpectedCell::Number(lo_gt[r]), 1e-12, &format!("rt {case_idx} lo[{r}]"));
            assert_cell_value_eq(&xy_re.data_sets[0].cells[r][2].value, &ExpectedCell::Number(hi_gt[r]), 1e-12, &format!("rt {case_idx} hi[{r}]"));
            assert_eq!(xy_re.data_sets[0].cells[r][0].excluded, excl_gt[r][0], "rt {case_idx} excl mean[{r}]");
            assert_eq!(xy_re.data_sets[0].cells[r][1].excluded, excl_gt[r][1], "rt {case_idx} excl lo[{r}]");
            assert_eq!(xy_re.data_sets[0].cells[r][2].excluded, excl_gt[r][2], "rt {case_idx} excl hi[{r}]");
        }
    }
}
