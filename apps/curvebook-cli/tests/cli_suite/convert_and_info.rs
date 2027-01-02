//! `curvebook-cli convert`, `info`, and `export` integration tests covering `.pzfx`/`.prism`
//! interop, `.xlsx` sheet selection, import/figure warnings, robust fit status, metadata
//! sanitization, and raster/CSV export contracts.

use std::fs;
use std::path::Path;
use std::process::{Command, Output};

use curvebook_doc::{
    AnalysisKind, AnalysisSpec, Cell, ColumnDesignHint, ColumnTable, DataSheet, DescriptiveSpec, ErrorCode, GraphSheet, InfoSheet, LayoutSheet,
    LayoutSpec, PhysicalUnit, ProjectDocument, ResultCell, ResultProvenance, ResultSheet, ResultStatus, ResultTab, ResultTabKind, SheetId,
    SubcolumnMode, TableArchetype, XyTable,
};
use curvebook_engine::Session;
use curvebook_format::zip::ZipWriter;
use curvebook_format::{open_project_file, save_project_file};
use serde_json::json;

use super::common::{CliCase, CliExpect, CliHarness, TempDir, TestResult, build_xlsx_zip, run_cli_cases, run_cli_in, run_json, run_json_checked};

pub(crate) const SAMPLE_PZFX: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<PrismFile>
  <TableSequence>
    <Table ID="dose" TableType="XY" XFormat="numbers" YFormat="replicates" Replicates="2">
      <Title>Dose response</Title>
      <XColumn><Title>log dose</Title><Subcolumn><d>-9</d><d>-8</d><d>-7</d><d>-6</d></Subcolumn></XColumn>
      <YColumn><Title>Response</Title><Subcolumn><d>2.1</d><d>10.5</d><d>48.0</d><d>91.2</d></Subcolumn><Subcolumn><d>3.0</d><d Excluded="1">55.0</d><d>51.5</d><d>89.9</d></Subcolumn></YColumn>
    </Table>
    <Table ID="groups" TableType="OneWay">
      <Title>Groups</Title>
      <YColumn><Title>Control</Title><Subcolumn><d>1.2</d><d>1.4</d><d>1.1</d></Subcolumn></YColumn>
      <YColumn><Title>Treated</Title><Subcolumn><d>2.3</d><d>2.6</d><d>2.0</d></Subcolumn></YColumn>
    </Table>
  </TableSequence>
  <Graph ID="graph1"><Title>Dose curve</Title></Graph>
</PrismFile>
"#;

pub(crate) fn run_cli(dir: &Path, args: &[&str]) -> Output {
    run_cli_in(dir, args).unwrap()
}

pub(crate) fn csv_rows(path: &Path) -> Vec<String> {
    fs::read_to_string(path).unwrap().lines().map(str::to_owned).collect()
}

#[test]
fn r12_8_pzfx_info_lists_tables_and_convert_exports_the_first_table() {
    let tmp = TempDir::new("info").unwrap();
    fs::write(tmp.child("experiment.pzfx"), SAMPLE_PZFX).unwrap();

    let info = String::from_utf8(run_cli(tmp.path(), &["info", "experiment.pzfx"]).stdout).unwrap();
    assert!(
        info.contains("2 tables")
            && info.contains("`Dose response`")
            && info.contains("`Groups`")
            && info.contains("0 analyses, 0 graphs, 0 layouts"),
        "{info}"
    );

    run_cli(tmp.path(), &["convert", "experiment.pzfx", "experiment.csv"]);
    assert_eq!(csv_rows(&tmp.child("experiment.csv")), ["log dose,Response:Y1,Response:Y2", "-9,2.1,3", "-8,10.5,55*", "-7,48,51.5", "-6,91.2,89.9"]);
}

#[test]
fn r12_8_pzfx_sheet_flag_selects_a_table_by_title_and_project_conversion_works() {
    let tmp = TempDir::new("sheet").unwrap();
    fs::write(tmp.child("experiment.pzfx"), SAMPLE_PZFX).unwrap();

    run_cli(tmp.path(), &["convert", "experiment.pzfx", "groups.csv", "--sheet", "Groups"]);
    assert_eq!(csv_rows(&tmp.child("groups.csv")), ["Control,Treated", "1.2,2.3", "1.4,2.6", "1.1,2"]);

    run_cli(tmp.path(), &["convert", "experiment.pzfx", "experiment.curvebook"]);
    assert!(String::from_utf8(run_cli(tmp.path(), &["info", "experiment.curvebook"]).stdout).unwrap().contains("2 tables"));

    run_cli(tmp.path(), &["convert", "experiment.curvebook", "export.pzfx"]);
    let exported = String::from_utf8(run_cli(tmp.path(), &["info", "export.pzfx"]).stdout).unwrap();
    assert!(exported.contains("2 tables") && exported.contains("`Dose response`") && exported.contains("`Groups`"), "{exported}");
}

#[test]
fn r12_8_prism_csv_tables_import_and_unknown_parts_are_skipped_with_a_warning() {
    let tmp = TempDir::new("prism").unwrap();
    let mut zip = ZipWriter::new();
    zip.add_file("data/groups.csv", b"Control,Treated\n1.2,2.3\n1.4,2.6\n1.1,2.0\n".to_vec()).unwrap();
    zip.add_file("data/blob.bin", b"opaque".to_vec()).unwrap();
    fs::write(tmp.child("experiment.prism"), zip.finish().unwrap()).unwrap();

    let info = String::from_utf8(run_cli(tmp.path(), &["info", "experiment.prism"]).stdout).unwrap();
    assert!(info.contains("1 tables") && info.contains("Warnings (1)") && info.contains("data/blob.bin"), "{info}");

    run_cli(tmp.path(), &["convert", "experiment.prism", "experiment.csv"]);
    assert_eq!(csv_rows(&tmp.child("experiment.csv")), ["Control,Treated", "1.2,2.3", "1.4,2.6", "1.1,2"]);
}

#[test]
fn r12_8_legacy_binary_pzf_and_pcff_pzfx_are_refused_with_clear_error() {
    let tmp = TempDir::new("legacy_pzf").unwrap();
    let pcff_bytes = b"PCFF\x00\x01\x02\x03legacy-binary-payload";
    for name in ["legacy.pzfx", "legacy.pzf"] {
        fs::write(tmp.child(name), pcff_bytes).unwrap();
        let out = Command::new(CliHarness::bin()).current_dir(tmp.path()).args(["info", name]).output().unwrap();
        assert!(!out.status.success(), "expected failure for `{name}`");
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(
            stderr.contains("older binary") && stderr.contains(".pzf") && stderr.contains(".pzfx") && stderr.contains(".prism"),
            "{name}: {stderr}"
        );
    }
}

#[test]
fn r12_8_id_indexed_archive_imports_data_readonly_snapshot_and_warns_on_opaque_graph() {
    let tmp = TempDir::new("id_indexed").unwrap();
    let mut zip = ZipWriter::new();
    for (path, bytes) in [
        ("document.json", br#"{"$id":"doc-1","@class":"Document","formatVersion":"1-6-0","title":"Study","sheets":{"data":["d-src"],"info":[],"analyses":["an-1"],"graphs":["g-1"],"layouts":[]},"sheetAttributesMap":{"d-src":{"title":"Groups"},"an-1":{"title":"Unpaired t test"},"g-1":{"title":"Group Plot"}}}"#.as_slice()),
        ("data/sheets/d-src/sheet.json", br#"{"uid":"d-src","table":{"uid":"t-src","format":"column","dataFormat":"y_single","dataSets":["ds-a","ds-b"]}}"#),
        ("data/sets/ds-a.json", br#"{"title":"Control","replicates":[{"valueType":"real"}]}"#),
        ("data/sets/ds-b.json", br#"{"title":"Treated","replicates":[{"valueType":"real"}]}"#),
        ("data/tables/t-src/data.csv", b"1.2,2.3\n1.4,2.6\n1.1,2.0\n"),
        ("analyses/an-1/sheet.json", br#"{"uid":"an-1","title":"Unpaired t test","analysisClass":"T_TESTS_AND_NONPARAMETRIC","preferredResultSheet":"rs-1","inputSheets":[{"uid":"d-src","title":"Groups"}],"resultSheets":[{"uid":"rs-1","title":"Tabular results"}]}"#),
        ("analyses/an-1/result_sheets/rs-1.json", br#"{"uid":"rs-1","name":"Tabular results","dataSheet":"v-1"}"#),
        ("data/sheets/v-1/sheet.json", br#"{"uid":"v-1","flags":["ANALYSIS_VIEW"],"table":{"uid":"t-v1","format":"view","dataFormat":"text","rowTitlesDataSet":"ds-k","dataSets":["ds-v"]}}"#),
        ("data/sets/ds-k.json", br#"{"title":"Metric","replicates":[{"valueType":"string"}]}"#),
        ("data/sets/ds-v.json", br#"{"title":"Value","replicates":[{"valueType":"string"}]}"#),
        ("data/tables/t-v1/data.csv", b"P value,0.0021\n"),
        ("graphs/g-1/sheet.json", br#"{"uid":"g-1","title":"Group Plot"}"#),
        ("graphs/g-1/data.bin", b"PCFFGRA4opaque"),
    ] {
        zip.add_file(path, bytes.to_vec()).unwrap();
    }
    fs::write(tmp.child("study.prism"), zip.finish().unwrap()).unwrap();

    let info = String::from_utf8(run_cli(tmp.path(), &["info", "study.prism"]).stdout).unwrap();
    assert!(info.contains("1 tables") && info.contains("1 analyses") && info.contains("Warnings ("), "{info}");

    run_cli(tmp.path(), &["convert", "study.prism", "groups.csv"]);
    assert_eq!(csv_rows(&tmp.child("groups.csv")), ["Control,Treated", "1.2,2.3", "1.4,2.6", "1.1,2"]);

    run_cli(tmp.path(), &["convert", "study.prism", "study.curvebook"]);
    let reopened = String::from_utf8(run_cli(tmp.path(), &["info", "study.curvebook"]).stdout).unwrap();
    assert!(reopened.contains("1 tables") && reopened.contains("1 analyses"), "{reopened}");
}

#[test]
fn r12_8_public_format_docs_keep_honest_export_and_legacy_pzf_copy() {
    let repo_root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    for (rel, is_html) in
        [("docs/open-pzfx-files.html", true), ("docs/faq.html", true), ("docs/file-formats.md", false), ("docs/reference/files.md", false)]
    {
        let content = fs::read_to_string(repo_root.join(rel)).unwrap_or_else(|e| panic!("failed to read {rel}: {e}"));
        let export_copy = if is_html {
            "<code>.pzfx</code> export saves your data tables and info sheets only. Analyses, graphs and layouts stay in your <code>.curvebook</code> project."
        } else {
            "`.pzfx` export saves your data tables and info sheets only. Analyses, graphs and layouts stay in your `.curvebook` project."
        };
        let untested_copy = if is_html {
            "Written to match the <code>.pzfx</code> structure of real files; not tested in other applications"
        } else {
            "Written to match the `.pzfx` structure of real files; not tested in other applications"
        };
        assert!(content.contains(export_copy), "{rel} missing §4.2 copy");
        assert!(content.contains(untested_copy), "{rel} missing §6.3 copy");
        assert!(content.contains("PCFF") && content.contains("Merge Project"), "{rel}");
    }
    let schema_ver = curvebook_doc::CURRENT_SCHEMA_VERSION;
    assert!(fs::read_to_string(repo_root.join("docs/file-formats.md")).unwrap().contains(&format!("CURRENT_SCHEMA_VERSION = {schema_ver}")));
    assert!(fs::read_to_string(repo_root.join("docs/reference/files.md")).unwrap().contains(&format!("| {schema_ver} |")));
    let landing = fs::read_to_string(repo_root.join("docs/open-pzfx-files.html")).unwrap();
    for needle in [
        "https://www.nature.com/articles/sdata201618",
        "pzfx-format-specification.html",
        "File › Export › .pzfx file…",
        "curvebook-cli convert experiment.curvebook export.pzfx",
    ] {
        assert!(landing.contains(needle), "open-pzfx-files.html missing {needle}");
    }
    let spec = fs::read_to_string(repo_root.join("docs/pzfx-format-specification.html")).unwrap();
    for needle in
        ["Empirical specification of", "and says which parts are still unknown", "130ab2f63ec643bee541b74c960e10db", "<code>.dt</code>", "PCFFGRA4"]
    {
        assert!(spec.contains(needle), "pzfx-format-specification.html missing {needle}");
    }
}

#[test]
fn cli_info_lists_xlsx_sheets_and_convert_selects_subset() -> TestResult {
    let tmp = TempDir::new("xlsx")?;
    let (xlsx_path, out_path) = (tmp.child("workbook.xlsx"), tmp.child("converted.curvebook"));
    let bytes = build_xlsx_zip(&[
        (
            "xl/workbook.xml",
            r#"<?xml version="1.0" encoding="UTF-8"?><workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheets><sheet name="RunOne" sheetId="1" r:id="rId1"/><sheet name="RunTwo" sheetId="2" r:id="rId2"/></sheets></workbook>"#,
        ),
        (
            "xl/_rels/workbook.xml.rels",
            r#"<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/><Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet2.xml"/></Relationships>"#,
        ),
        (
            "xl/worksheets/sheet1.xml",
            r#"<?xml version="1.0" encoding="UTF-8"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData><row r="1"><c r="A1" t="inlineStr"><is><t>Dose</t></is></c><c r="B1" t="inlineStr"><is><t>Resp</t></is></c></row><row r="2"><c r="A2"><v>0.5</v></c><c r="B2"><v>11.0</v></c></row></sheetData></worksheet>"#,
        ),
        (
            "xl/worksheets/sheet2.xml",
            r#"<?xml version="1.0" encoding="UTF-8"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData><row r="1"><c r="A1" t="inlineStr"><is><t>Ctrl</t></is></c><c r="B1" t="inlineStr"><is><t>Drug</t></is></c></row><row r="2"><c r="A2"><v>2.5</v></c><c r="B2"><v>8.5</v></c></row></sheetData></worksheet>"#,
        ),
    ]);
    fs::write(&xlsx_path, bytes).map_err(|e| format!("write xlsx: {e}"))?;

    let info_json = run_json(&["info", CliHarness::path_str(&xlsx_path)?, "--list-sheets", "--json"])?;
    assert_eq!(
        (&info_json["sheet_count"], &info_json["sheets"][0]["name"], &info_json["sheets"][1]["name"]),
        (&json!(2), &json!("RunOne"), &json!("RunTwo"))
    );

    run_json(&["convert", CliHarness::path_str(&xlsx_path)?, CliHarness::path_str(&out_path)?, "--xlsx-sheets", "RunTwo", "--json"])?;
    let doc = open_project_file(&out_path).map_err(|e| format!("load converted: {e}"))?;
    assert_eq!((doc.data_sheets.len(), doc.data_sheets[0].title.as_str()), (1, "RunTwo"));
    let TableArchetype::Xy(xy) = &doc.data_sheets[0].archetype else {
        return Err(String::from("expected XY sheet"));
    };
    assert_eq!((&xy.x_cells[0][0], &xy.data_sets[0].cells[0][0]), (&Cell::number(2.5), &Cell::number(8.5)));
    Ok(())
}

#[test]
fn cli_convert_forwards_r17_7_xlsx_split_preamble_and_range_flags() -> TestResult {
    let tmp = TempDir::new("r17-7-xlsx")?;
    let (xlsx_path, out_path) = (tmp.child("stacked.xlsx"), tmp.child("stacked.curvebook"));
    let bytes = build_xlsx_zip(&[
        (
            "xl/workbook.xml",
            r#"<?xml version="1.0" encoding="UTF-8"?><workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheets><sheet name="Read" sheetId="1" r:id="rId1"/></sheets></workbook>"#,
        ),
        (
            "xl/_rels/workbook.xml.rels",
            r#"<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/></Relationships>"#,
        ),
        (
            "xl/worksheets/sheet1.xml",
            r#"<?xml version="1.0" encoding="UTF-8"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData><row r="1"><c r="A1" t="inlineStr"><is><t>Protocol: Kinetic</t></is></c></row><row r="2"><c r="A2" t="inlineStr"><is><t>Channel</t></is></c><c r="B2" t="inlineStr"><is><t>Time</t></is></c><c r="C2" t="inlineStr"><is><t>A01</t></is></c></row><row r="3"><c r="A3" t="inlineStr"><is><t>Ch1</t></is></c><c r="B3"><v>0</v></c><c r="C3"><v>10</v></c></row><row r="4"><c r="A4" t="inlineStr"><is><t>Ch1</t></is></c><c r="B4"><v>10</v></c><c r="C4"><v>20</v></c></row><row r="5"><c r="A5" t="inlineStr"><is><t>Ch2</t></is></c><c r="B5"><v>0</v></c><c r="C5"><v>3</v></c></row><row r="6"><c r="A6" t="inlineStr"><is><t>Ch2</t></is></c><c r="B6"><v>10</v></c><c r="C6"><v>6</v></c></row></sheetData></worksheet>"#,
        ),
    ]);
    fs::write(&xlsx_path, bytes).map_err(|e| format!("write xlsx: {e}"))?;

    run_json(&[
        "convert",
        CliHarness::path_str(&xlsx_path)?,
        CliHarness::path_str(&out_path)?,
        "--xlsx-skip-rows",
        "1",
        "--xlsx-split-by-column",
        "0",
        "--xlsx-extract-preamble",
        "--json",
    ])?;
    let doc = open_project_file(&out_path).map_err(|e| format!("open converted: {e}"))?;
    assert_eq!((doc.data_sheets.len(), doc.info_sheets.len()), (2, 1));
    Ok(())
}

#[test]
fn cli_convert_and_info_surface_pzfx_and_prism_import_warnings() -> TestResult {
    let dir = TempDir::new("cli-warn")?;
    let (pzfx_path, archive_path, out_curvebook) = (dir.child("legacy.pzfx"), dir.child("legacy.prism"), dir.child("converted.curvebook"));
    fs::write(&pzfx_path, "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<PrismFile>\n  <TableSequence>\n    <Table ID=\"t1\" TableType=\"XY\" YFormat=\"PlusMinus\">\n      <XColumn><Subcolumn><d>1</d><d>2</d></Subcolumn></XColumn>\n      <YColumn><Subcolumn><d>10</d><d>20</d></Subcolumn><Subcolumn><d>0.5</d><d>1.0</d></Subcolumn></YColumn>\n    </Table>\n  </TableSequence>\n  <UserEquations><Equation Name=\"Custom\"/></UserEquations>\n</PrismFile>").map_err(|e| e.to_string())?;

    let mut zw = ZipWriter::new();
    zw.add_file("manifest.json", br#"{"title":"Bundle","analyses":[{"id":"a1"}]}"#.to_vec()).map_err(|e| e.to_string())?;
    zw.add_file("sheets/s1.csv", b"X,Y\n1,2\n3,4\n".to_vec()).map_err(|e| e.to_string())?;
    zw.add_file("db/cache.sqlite", b"SQLite format 3\0data".to_vec()).map_err(|e| e.to_string())?;
    fs::write(&archive_path, zw.finish().map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;

    let (pzfx_str, out_str, archive_str) =
        (CliHarness::path_str(&pzfx_path)?, CliHarness::path_str(&out_curvebook)?, CliHarness::path_str(&archive_path)?);
    let archive_out_cb = dir.child("converted_archive.curvebook");
    let archive_out_str = CliHarness::path_str(&archive_out_cb)?;

    let bad_script = dir.child("bad_script.json");
    fs::write(&bad_script, serde_json::to_vec(&json!([{ "cmd": "sheet.createData", "param": { "kind": "Column" } }])).map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())?;
    let bad_script_str = CliHarness::path_str(&bad_script)?;

    run_cli_cases(&[
        CliCase {
            label: "pzfx_human",
            args: &["convert", pzfx_str, out_str],
            stdin: None,
            expect: CliExpect::Ok,
            stdout_contains: &[],
            stderr_contains: &["warning:", "[CoercedValue]", "[UnsupportedEquation]"],
        },
        CliCase {
            label: "bad_script",
            args: &["run", bad_script_str, "--json"],
            stdin: None,
            expect: CliExpect::ExitCode(2),
            stdout_contains: &[],
            stderr_contains: &[],
        },
    ])?;

    let info_val = run_json(&["info", "--json", archive_str])?;
    let warnings = info_val["warnings"].as_array().ok_or("expected warnings")?;
    assert!(
        warnings.iter().any(|w| w.as_str().unwrap_or("").contains("[UnsupportedAnalysis]"))
            && warnings.iter().any(|w| w.as_str().unwrap_or("").contains("SQLite"))
    );

    let conv_val = run_json(&["convert", "--json", archive_str, archive_out_str])?;
    assert!(conv_val["warnings"].as_array().ok_or("expected warnings")?.iter().any(|w| w.as_str().unwrap_or("").contains("[UnsupportedAnalysis]")));

    let mut doc = ProjectDocument::new("Column Summary Study").map_err(|e| e.to_string())?;
    let mut col = ColumnTable::new(ColumnDesignHint::PrecomputedError, 2, 2).map_err(|e| e.to_string())?;
    col.subcolumn_mode = SubcolumnMode::MeanSdN;
    doc.add_data_sheet(DataSheet::new("col-1", "Summary Column", TableArchetype::Column(col)).map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())?;
    let proj = dir.child("column_summary.curvebook");
    save_project_file(&proj, &doc).map_err(|e| e.to_string())?;
    assert_eq!(run_json(&["info", &proj.display().to_string(), "--json"])?["tables"][0]["subcolumn_mode"], json!("MeanSdN"));

    let warn_pzfx = dir.child("warn_base.pzfx");
    fs::write(&warn_pzfx, r#"<?xml version="1.0" encoding="UTF-8"?><PrismFile><TableSequence><Table ID="Table0" TableType="OneWay"><Title>Data 1</Title><YColumn Width="81" Decimals="1" Subcolumns="1"><Title>Ctrl</Title><Subcolumn><d>1.0</d><d>2.0</d></Subcolumn></YColumn></Table></TableSequence><Graph ID="Graph0"><Title>Unsupported Legacy Graph</Title></Graph></PrismFile>"#).map_err(|e| e.to_string())?;
    let manifest = dir.child("manifest.json");
    fs::write(
        &manifest,
        serde_json::to_vec(
            &json!({ "schema": "curvebook.batch.v1", "project": "warn_base.pzfx", "exports": [{ "format": "curvebook", "out": "out.curvebook" }] }),
        )
        .map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;
    let (batch_json, batch_stderr) = run_json_checked(&["batch", &manifest.display().to_string(), "--json"])?;
    assert!(!batch_json["warnings"].as_array().ok_or("missing batch warnings")?.is_empty() && batch_stderr.contains("warning:"));

    // CB-1115: a direct `<command-id> --in legacy.pzfx` keeps the input's import warnings, on stderr and,
    // prefixed with `input:`, in the JSON `warnings`.
    let (direct_json, direct_stderr) = run_json_checked(&["project.recalculate", "--in", pzfx_str, "--json"])?;
    let direct_warnings = direct_json["warnings"].as_array().ok_or("missing direct-command warnings")?;
    assert!(
        direct_warnings.iter().any(|w| w.as_str().is_some_and(|w| w.starts_with("input:") && w.contains("[UnsupportedEquation]"))),
        "{direct_warnings:?}"
    );
    assert!(direct_stderr.contains("warning: input:") && direct_stderr.contains("[CoercedValue]"), "{direct_stderr}");
    Ok(())
}

fn build_promoted_archive_fixture_bytes() -> TestResult<Vec<u8>> {
    let mut zip = ZipWriter::new();
    let ttest_params = json!({"content": {"experimentalDesign": "UNPAIRED_T_TEST", "options": {"pValueTailType": "P_VALUE_TWO_TAILED"}}});
    for (path, value) in [
        (
            "document.json",
            json!({ "formatVersion": "1-6-0", "title": "CLI Promoted Archive", "sheets": { "data": ["d-groups", "d-single"], "analyses": ["an-ttest", "an-stale", "an-fallback"] }, "sheetAttributesMap": { "d-groups": { "title": "Groups" }, "d-single": { "title": "Single" }, "an-ttest": { "title": "Agreeing T-Test" }, "an-stale": { "title": "Stale T-Test" }, "an-fallback": { "title": "Degenerate T-Test" } } }),
        ),
        (
            "data/sheets/d-groups/sheet.json",
            json!({"uid": "d-groups", "title": "Groups", "table": {"uid": "t-groups", "format": "column", "dataFormat": "y_single", "dataSets": ["ds-a", "ds-b"]}}),
        ),
        ("data/sets/ds-a.json", json!({"title": "Control", "replicates": [{"valueType": "real"}]})),
        ("data/sets/ds-b.json", json!({"title": "Treated", "replicates": [{"valueType": "real"}]})),
        (
            "data/sheets/d-single/sheet.json",
            json!({"uid": "d-single", "title": "Single", "table": {"uid": "t-single", "format": "column", "dataFormat": "y_single", "dataSets": ["ds-only"]}}),
        ),
        ("data/sets/ds-only.json", json!({"title": "Only", "replicates": [{"valueType": "real"}]})),
        (
            "analyses/an-ttest/sheet.json",
            json!({"uid": "an-ttest", "title": "Agreeing T-Test", "analysisClass": "T_TESTS_AND_NONPARAMETRIC", "inputSheets": [{"uid": "d-groups"}]}),
        ),
        ("analyses/an-ttest/parameters.json", ttest_params.clone()),
        (
            "analyses/an-ttest/results.json",
            json!({"content": {"unpairedTTestModel": {"unpairedTTest": {"t": -6.123_724_356_957_945, "pValue": {"state": "P_VALUE_EQUAL", "value": 0.003_602_232_609_1}}}}}),
        ),
        (
            "analyses/an-stale/sheet.json",
            json!({"uid": "an-stale", "title": "Stale T-Test", "analysisClass": "T_TESTS_AND_NONPARAMETRIC", "inputSheets": [{"uid": "d-groups"}]}),
        ),
        ("analyses/an-stale/parameters.json", ttest_params.clone()),
        (
            "analyses/an-stale/results.json",
            json!({"content": {"unpairedTTestModel": {"unpairedTTest": {"t": -6.123_724_356_957_945, "pValue": {"state": "P_VALUE_EQUAL", "value": 0.156}}}}}),
        ),
        (
            "analyses/an-fallback/sheet.json",
            json!({"uid": "an-fallback", "title": "Degenerate T-Test", "analysisClass": "T_TESTS_AND_NONPARAMETRIC", "inputSheets": [{"uid": "d-single"}], "preferredResultSheet": "rs-fb", "resultSheets": [{"uid": "rs-fb", "title": "Cached Fallback"}]}),
        ),
        ("analyses/an-fallback/parameters.json", ttest_params),
        ("analyses/an-fallback/result_sheets/rs-fb.json", json!({"uid": "rs-fb", "name": "Cached Fallback", "dataSheet": "view-fb"})),
        (
            "data/sheets/view-fb/sheet.json",
            json!({"uid": "view-fb", "flags": ["ANALYSIS_VIEW"], "table": {"uid": "t-view-fb", "format": "view", "dataFormat": "text", "rowTitlesDataSet": "ds-fb-rt", "dataSets": ["ds-fb-v"]}}),
        ),
        ("data/sets/ds-fb-rt.json", json!({"title": "Metric", "replicates": [{"valueType": "string"}]})),
        ("data/sets/ds-fb-v.json", json!({"title": "Value", "replicates": [{"valueType": "string"}]})),
    ] {
        zip.add_file(path, serde_json::to_vec(&value).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    }
    for (path, csv) in [
        ("data/tables/t-groups/data.csv", b"10,20\n12,22\n14,24\n".as_slice()),
        ("data/tables/t-single/data.csv", b"1\n2\n3\n".as_slice()),
        ("data/tables/t-view-fb/data.csv", b"P value,0.042\n".as_slice()),
    ] {
        zip.add_file(path, csv.to_vec()).map_err(|e| e.to_string())?;
    }
    zip.finish().map_err(|e| format!("zip finish: {e}"))
}

#[test]
fn cli_info_and_convert_surface_promoted_archive_disagreement_and_fallback_warnings() -> TestResult {
    let dir = TempDir::new("cli-promoted-archive")?;
    let (archive_path, out_json_cb, out_human_cb) =
        (dir.child("promoted.prism"), dir.child("promoted_json.curvebook"), dir.child("promoted_human.curvebook"));
    fs::write(&archive_path, build_promoted_archive_fixture_bytes()?).map_err(|e| format!("write archive: {e}"))?;
    let (archive_str, out_json_str, out_human_str) =
        (CliHarness::path_str(&archive_path)?, CliHarness::path_str(&out_json_cb)?, CliHarness::path_str(&out_human_cb)?);

    let info_val = run_json(&["info", "--json", archive_str])?;
    let info_warnings = info_val["warnings"].as_array().ok_or("expected warnings")?;
    assert!(
        info_warnings
            .iter()
            .any(|w| w.as_str().unwrap_or("").contains("[RecomputedResultDisagreement]") && w.as_str().unwrap_or("").contains("Stale T-Test"))
    );
    assert!(
        info_warnings
            .iter()
            .any(|w| w.as_str().unwrap_or("").contains("[AnalysisRecomputeFallback]") && w.as_str().unwrap_or("").contains("Degenerate T-Test"))
    );
    assert!(!info_warnings.iter().any(|w| w.as_str().unwrap_or("").contains("analyses/an-ttest")));

    let conv_val = run_json(&["convert", "--json", archive_str, out_json_str])?;
    let conv_warnings = conv_val["warnings"].as_array().ok_or("expected warnings")?;
    assert!(conv_warnings.iter().any(|w| w.as_str().unwrap_or("").contains("[RecomputedResultDisagreement]")));
    assert!(conv_warnings.iter().any(|w| w.as_str().unwrap_or("").contains("[AnalysisRecomputeFallback]")));
    assert!(!conv_warnings.iter().any(|w| w.as_str().unwrap_or("").contains("pending_result_sheet")));

    let converted_doc = open_project_file(&out_json_cb).map_err(|e| format!("open converted: {e}"))?;
    for live_id in ["an-ttest", "an-stale"] {
        let rs = converted_doc.result_sheet(&SheetId::new(live_id)).ok_or_else(|| format!("missing {live_id}"))?;
        assert_eq!((&rs.status, &rs.provenance), (&ResultStatus::UpToDate, &ResultProvenance::Computed));
    }
    let fb = converted_doc.result_sheet(&SheetId::new("an-fallback")).ok_or("missing an-fallback")?;
    assert_eq!(fb.status, ResultStatus::Imported);
    assert!(matches!(fb.provenance, ResultProvenance::Imported { .. }) && fb.tabs.len() == 1);

    run_cli_cases(&[CliCase {
        label: "human_convert",
        args: &["convert", archive_str, out_human_str],
        stdin: None,
        expect: CliExpect::Ok,
        stdout_contains: &[],
        stderr_contains: &["[RecomputedResultDisagreement]", "[AnalysisRecomputeFallback]"],
    }])
}

#[test]
fn r45_cli_info_and_convert_render_robust_not_applicable_status() {
    let dir = TempDir::new("info").unwrap();
    let proj_path = dir.child("robust_study.curvebook");

    let mut session = Session::new();
    for (cmd, params) in [
        (
            "sheet.createData",
            json!({ "sheet_id": "xy-1", "title": "Decay", "kind": "xy", "rows": 7, "cols": 1, "replicates": 1, "auto_graph": false }),
        ),
        (
            "table.setXCells",
            json!({ "sheet_id": "xy-1", "edits": [{ "row": 0, "value": 0.0 }, { "row": 1, "value": 1.0 }, { "row": 2, "value": 2.0 }, { "row": 3, "value": 4.0 }, { "row": 4, "value": 8.0 }, { "row": 5, "value": 12.0 }] }),
        ),
        (
            "table.setCells",
            json!({ "sheet_id": "xy-1", "edits": [{ "row": 0, "col": 0, "subcol": 0, "value": 100.0 }, { "row": 1, "col": 0, "subcol": 0, "value": 74.1 }, { "row": 2, "col": 0, "subcol": 0, "value": 54.9 }, { "row": 3, "col": 0, "subcol": 0, "value": 30.1 }, { "row": 4, "col": 0, "subcol": 0, "value": 9.1 }, { "row": 5, "col": 0, "subcol": 0, "value": 2.7 }, { "row": 6, "col": 0, "subcol": 0, "value": 50.0 }] }),
        ),
        (
            "fit.run",
            json!({ "sheet_id": "fit-robust", "source_sheet_id": "xy-1", "kind": "one_phase_decay", "method": "robust", "confidence_bands": true, "prediction_bands": true, "emit_covariance_tab": true, "interpolate_unknowns": true, "comparison": { "method": "f_test", "alternative_equation_id": "straight_line" } }),
        ),
    ] {
        session.execute(cmd, params).unwrap();
    }
    save_project_file(&proj_path, session.document()).unwrap();

    let path_str = proj_path.to_str().unwrap();
    let (csv_path, json_path) = (dir.child("robust_out.csv"), dir.child("robust_out.json"));
    run_cli_cases(&[
        CliCase {
            label: "human_info",
            args: &["info", path_str],
            stdin: None,
            expect: CliExpect::Ok,
            stdout_contains: &["inference: not applicable (Robust mode)"],
            stderr_contains: &[],
        },
        CliCase {
            label: "convert_csv",
            args: &["convert", path_str, csv_path.to_str().unwrap(), "--sheet", "fit-robust"],
            stdin: None,
            expect: CliExpect::Ok,
            stdout_contains: &[],
            stderr_contains: &[],
        },
        CliCase {
            label: "convert_json",
            args: &["convert", path_str, json_path.to_str().unwrap(), "--sheet", "fit-robust", "--format", "json"],
            stdin: None,
            expect: CliExpect::Ok,
            stdout_contains: &[],
            stderr_contains: &[],
        },
    ])
    .unwrap();

    let parsed = run_json(&["info", "--json", path_str]).unwrap();
    let analysis = &parsed["analyses"][0];
    assert_eq!(analysis["inference_availability"], json!("NotApplicableInRobustMode"));
    assert!(analysis["scalars"]["RSDR"].as_f64().is_some_and(f64::is_finite));
    assert!(serde_json::to_string(analysis).unwrap().contains("\"Not applicable\""));
    assert!(!analysis["tabs"].as_array().unwrap().iter().any(|t| t["id"] == "nonlinear_covariance"));

    let csv_body = fs::read_to_string(&csv_path).unwrap();
    assert!(csv_body.contains("Not applicable") && csv_body.contains("RSDR"));
    let json_body = fs::read_to_string(&json_path).unwrap();
    assert!(json_body.contains("\"Not applicable\"") && json_body.contains("NotApplicableInRobustMode"));
}

#[test]
fn r1_s12_08_info_sanitizes_control_and_escape_bytes_in_human_output() -> TestResult {
    let dir = TempDir::new("info-esc")?;
    let proj_path = dir.child("escaped_titles.curvebook");

    let mut doc = ProjectDocument::new("proj\u{1b}[31m-red\u{7}\u{9b}2J\nspoof").map_err(|e| e.to_string())?;
    let ds = DataSheet::new(
        SheetId::new("data-1"),
        "ok\u{1b}[1A\u{1b}[2K\u{1b}]52;c;ZWNobyBwd25lZA==\u{7}",
        TableArchetype::Column(ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 3).map_err(|e| e.to_string())?),
    )
    .map_err(|e| e.to_string())?;
    let info = InfoSheet::new_preseeded(SheetId::new("info-1"), "Exp \u{7f} Notes\rTitle").map_err(|e| e.to_string())?;
    let graph = GraphSheet::new_uninitialized_for_data(SheetId::new("graph-1"), &ds).map_err(|e| e.to_string())?;
    let mut layout = LayoutSheet::new(SheetId::new("layout-1"), "Fig 1 \u{1b}]0;owned\u{7}", LayoutSpec::default()).map_err(|e| e.to_string())?;
    layout.title = String::from("Fig αβγ \u{1b}[2K\u{9d}");

    doc.add_data_sheet(ds).map_err(|e| e.to_string())?;
    doc.add_info_sheet(info).map_err(|e| e.to_string())?;
    doc.add_graph_sheet(graph).map_err(|e| e.to_string())?;
    doc.add_layout_sheet(layout).map_err(|e| e.to_string())?;
    save_project_file(&proj_path, &doc).map_err(|e| e.to_string())?;

    let path_str = CliHarness::path_str(&proj_path)?;
    let out = CliHarness::run(&["info", path_str])?;
    assert!(out.status.success());
    for byte in [0x1bu8, 0x07, 0x7f, 0x0d] {
        assert!(!out.stdout.contains(&byte), "raw control byte {byte:#x} leaked");
    }
    let text = String::from_utf8(out.stdout).map_err(|e| format!("non-utf8 stdout: {e}"))?;
    assert!(!text.chars().any(|c| c != '\n' && c.is_control()) && text.contains(r"\u{1b}[1A") && text.contains("Fig αβγ"));

    let parsed = run_json(&["info", "--json", path_str])?;
    assert_eq!(parsed["tables"][0]["title"], "ok\u{1b}[1A\u{1b}[2K\u{1b}]52;c;ZWNobyBwd25lZA==\u{7}");
    Ok(())
}

#[test]
fn fa_x1_05_raster_target_alignment_and_dpi_bounds() {
    let dir = TempDir::new("x1-05").unwrap();
    let mut normal_doc = ProjectDocument::new("Normal Layout").expect("normal doc");
    normal_doc.add_layout_sheet(LayoutSheet::new("lay_ok", "Normal Page", LayoutSpec::default()).expect("layout")).expect("add");
    let normal_archive = dir.child("normal.curvebook");
    save_project_file(&normal_archive, &normal_doc).expect("save normal archive");
    let normal_str = normal_archive.display().to_string();

    for bad_dpi in ["17", "10", "0", "2401"] {
        let out_png = dir.child(&format!("bad_{bad_dpi}.png"));
        let res = CliHarness::run(&["convert", &normal_str, &out_png.display().to_string(), "--sheet", "lay_ok", "--dpi", bad_dpi]).unwrap();
        assert!(!res.status.success(), "accepted out-of-range --dpi {bad_dpi}");
        assert!(!out_png.exists());
    }

    let ok_png = dir.child("ok_18.png");
    let bad_dpi_manifest = dir.child("bad_dpi_batch.json");
    fs::write(&bad_dpi_manifest, serde_json::to_vec_pretty(&json!({ "schema": "curvebook.batch.v1", "project": &normal_str, "exports": [{ "sheet": "lay_ok", "format": "png", "dpi": 17, "out": "never_dpi17.png" }] })).unwrap()).unwrap();

    let mut extreme_doc = ProjectDocument::new("Extreme Aspect Doc").expect("extreme doc");
    extreme_doc
        .add_layout_sheet(
            LayoutSheet::new(
                "lay_extreme",
                "Extreme Banner",
                LayoutSpec { width: 72_000.0, height: 720.0, unit: PhysicalUnit::Points, ..LayoutSpec::default() },
            )
            .expect("layout"),
        )
        .expect("add");
    let extreme_archive = dir.child("extreme.curvebook");
    save_project_file(&extreme_archive, &extreme_doc).expect("save extreme archive");
    let extreme_str = extreme_archive.display().to_string();
    let extreme_png = dir.child("extreme.png");

    let wd_str = dir.path_str();
    let ok_png_str = ok_png.display().to_string();
    let bad_dpi_str = bad_dpi_manifest.display().to_string();
    let extreme_png_str = extreme_png.display().to_string();
    run_cli_cases(&[
        CliCase {
            label: "ok_dpi_18",
            args: &["convert", &normal_str, &ok_png_str, "--sheet", "lay_ok", "--dpi", "18"],
            stdin: None,
            expect: CliExpect::Ok,
            stdout_contains: &[],
            stderr_contains: &[],
        },
        CliCase {
            label: "batch_dpi_17",
            args: &["batch", &bad_dpi_str, "--workdir", &wd_str],
            stdin: None,
            expect: CliExpect::ExitCode(2),
            stdout_contains: &[],
            stderr_contains: &[],
        },
        CliCase {
            label: "conv_extreme",
            args: &["convert", &extreme_str, &extreme_png_str, "--sheet", "lay_extreme", "--dpi", "72"],
            stdin: None,
            expect: CliExpect::ExitCode(1),
            stdout_contains: &[],
            stderr_contains: &[],
        },
        CliCase {
            label: "bench_extreme",
            args: &["bench", &extreme_str],
            stdin: None,
            expect: CliExpect::ExitCode(1),
            stdout_contains: &[],
            stderr_contains: &[],
        },
    ])
    .unwrap();
    assert!(ok_png.is_file() && !dir.child("never_dpi17.png").exists() && !extreme_png.exists());
}

#[test]
fn fa_sec04_04_cli_convert_and_export_refuse_failed_result_sheet_csv_and_tsv() {
    let dir = TempDir::new("sec04-04-cli").unwrap();
    let mut doc = ProjectDocument::new("Failed Result Export Doc").expect("new doc");
    doc.add_data_sheet(DataSheet::new("d1", "Data 1", TableArchetype::Xy(XyTable::new(SubcolumnMode::Single, 1, 2).expect("xy"))).expect("ds"))
        .expect("add");
    let mut rs = ResultSheet::new(AnalysisSpec::new("res_fail", "d1", AnalysisKind::DescriptiveStats(DescriptiveSpec::default())).expect("analysis"))
        .expect("result");
    rs.status = ResultStatus::Failed { code: ErrorCode::BadInput, message: String::from("singular matrix") };
    rs.tabs.push(ResultTab {
        id: String::from("summary"),
        title: String::from("Summary"),
        kind: ResultTabKind::MainSummary,
        column_headers: vec![String::from("Mean"), String::from("SD")],
        row_labels: vec![String::from("Row1")],
        rows: vec![vec![ResultCell::Number { value: 3.0, prefix: None, units: None }, ResultCell::Number { value: 0.5, prefix: None, units: None }]],
        footnotes: vec![],
    });
    doc.add_result_sheet(rs).expect("add failed result");

    let archive = dir.child("failed_result.curvebook");
    save_project_file(&archive, &doc).expect("save archive");
    let (archive_str, out_csv, out_tsv) = (archive.display().to_string(), dir.child("stale_export.csv"), dir.child("stale_export.tsv"));
    let (out_csv_str, out_tsv_str) = (out_csv.display().to_string(), out_tsv.display().to_string());
    run_cli_cases(&[
        CliCase {
            label: "convert_csv",
            args: &["convert", &archive_str, &out_csv_str, "--sheet", "res_fail"],
            stdin: None,
            expect: CliExpect::ExitCode(1),
            stdout_contains: &[],
            stderr_contains: &["export refused"],
        },
        CliCase {
            label: "export_tsv",
            args: &["export", &archive_str, &out_tsv_str, "--format", "tsv", "--sheet", "res_fail"],
            stdin: None,
            expect: CliExpect::ExitCode(1),
            stdout_contains: &[],
            stderr_contains: &["export refused"],
        },
    ])
    .unwrap();
    let export_out = std::process::Command::new(CliHarness::bin())
        .args(["export", &archive_str, &out_csv_str, "--format", "csv", "--sheet", "res_fail"])
        .output()
        .unwrap();
    assert!(!export_out.status.success());
    let export_stderr = String::from_utf8_lossy(&export_out.stderr);
    assert!(!export_stderr.contains("invalid import pipeline"), "CB-106 leaked wrong domain label: {export_stderr}");
    assert!(!out_csv.exists() && !out_tsv.exists());
}

/// R0.36: `convert` prints each figure warning exactly once in text mode.
#[test]
fn r0_36_convert_prints_figure_warning_once() {
    use curvebook_doc::{EmbeddedTableStyle, GraphAnnotation, RectPt};

    let dir = TempDir::new("r036-warn-once").unwrap();
    let mut doc = ProjectDocument::new("Warn Once Doc").expect("new doc");
    let mut xy = XyTable::new(SubcolumnMode::Single, 1, 3).expect("xy");
    for (i, v) in [1.0, 2.0, 3.0].into_iter().enumerate() {
        xy.x_cells[i][0] = Cell::number(v);
        xy.data_sets[0].cells[i][0] = Cell::number(v * 2.0);
    }
    let ds = DataSheet::new("data-1", "Data 1", TableArchetype::Xy(xy)).expect("ds");
    let mut graph = GraphSheet::new_uninitialized_for_data(SheetId::new("graph-1"), &ds).expect("graph");
    graph.initialized = true;
    doc.add_data_sheet(ds).expect("add data");
    doc.add_graph_sheet(graph).expect("add graph");

    let mut res =
        ResultSheet::new(AnalysisSpec::new("res-bad", "missing-data", AnalysisKind::DescriptiveStats(DescriptiveSpec::default())).expect("spec"))
            .expect("result");
    res.status = ResultStatus::Dirty;
    res.tabs.push(ResultTab {
        id: String::from("summary"),
        title: String::from("Summary"),
        kind: ResultTabKind::MainSummary,
        column_headers: vec![String::from("Value")],
        row_labels: vec![String::from("Stale")],
        rows: vec![vec![ResultCell::Text(String::from("STALE"))]],
        footnotes: vec![],
    });
    doc.add_result_sheet(res).expect("add result");
    if let Some(g) = doc.graph_sheet_mut(&SheetId::new("graph-1")) {
        g.spec.annotations.push(GraphAnnotation::EmbeddedResultTable {
            result_sheet_id: SheetId::new("res-bad"),
            tab_id: None,
            bounds_pt: RectPt::new(10.0, 10.0, 100.0, 40.0),
            selected_rows: None,
            selected_cols: None,
            style: EmbeddedTableStyle::default(),
        });
    }
    let archive = dir.child("warn.curvebook");
    save_project_file(&archive, &doc).expect("save");
    let out =
        CliHarness::run(&["convert", &archive.display().to_string(), &dir.child("out.svg").display().to_string(), "--sheet", "graph-1"]).unwrap();
    assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(stderr.matches("failed_embedded_result_table").count(), 1, "figure warning must print once: {stderr}");
}

#[test]
fn cli_convert_and_export_support_pptx_and_docx() {
    use curvebook_format::ZipArchive;

    let dir = TempDir::new("cli-ooxml").unwrap();
    let mut doc = ProjectDocument::new("CLI OOXML Study").expect("new doc");
    let mut xy = XyTable::new(SubcolumnMode::Single, 1, 3).expect("xy");
    for (i, v) in [1.0, 2.0, 3.0].into_iter().enumerate() {
        xy.x_cells[i][0] = Cell::number(v);
        xy.data_sets[0].cells[i][0] = Cell::number(v * 3.0);
    }
    let ds = DataSheet::new("data-1", "Data 1", TableArchetype::Xy(xy)).expect("ds");
    let mut graph = GraphSheet::new_uninitialized_for_data(SheetId::new("graph-1"), &ds).expect("graph");
    graph.title = String::from("Kinetic Curve");
    graph.initialized = true;
    doc.add_data_sheet(ds).expect("add data");
    doc.add_graph_sheet(graph).expect("add graph");

    let mut session = curvebook_engine::Session::from_document(doc);
    session.execute("stats.run", serde_json::json!({ "sheet_id": "res-1", "source_sheet_id": "data-1", "kind": "descriptive" })).expect("stats.run");

    let archive = dir.child("study.curvebook");
    save_project_file(&archive, session.document()).expect("save archive");

    let out_pptx = dir.child("slides.pptx");
    let out_docx = dir.child("report.docx");
    let single_pptx = dir.child("single.pptx");

    let pptx_res = CliHarness::run(&["convert", &archive.display().to_string(), &out_pptx.display().to_string(), "--dpi", "144", "--json"]).unwrap();
    assert!(pptx_res.status.success(), "pptx stderr: {}", String::from_utf8_lossy(&pptx_res.stderr));
    let pptx_json: serde_json::Value = serde_json::from_slice(&pptx_res.stdout).expect("pptx json");
    assert_eq!(pptx_json["format"], "pptx");
    let pptx_zip = ZipArchive::from_bytes(&std::fs::read(&out_pptx).expect("read pptx")).expect("valid pptx zip");
    assert!(pptx_zip.get("ppt/presentation.xml").is_some());
    assert!(pptx_zip.get("ppt/slides/slide1.xml").is_some());

    let docx_res = CliHarness::run(&["convert", &archive.display().to_string(), &out_docx.display().to_string(), "--dpi", "144", "--json"]).unwrap();
    assert!(docx_res.status.success(), "docx stderr: {}", String::from_utf8_lossy(&docx_res.stderr));
    let docx_json: serde_json::Value = serde_json::from_slice(&docx_res.stdout).expect("docx json");
    assert_eq!(docx_json["format"], "docx");
    let docx_zip = ZipArchive::from_bytes(&std::fs::read(&out_docx).expect("read docx")).expect("valid docx zip");
    let doc_xml = std::str::from_utf8(docx_zip.get("word/document.xml").expect("document.xml")).expect("utf8");
    assert!(doc_xml.contains("Kinetic Curve"));
    assert!(doc_xml.contains("<w:tbl>"));
    assert!(doc_xml.contains("Statistical Methods"));

    let single_res =
        CliHarness::run(&["export", &archive.display().to_string(), &single_pptx.display().to_string(), "--sheet", "graph-1", "--dpi", "144"])
            .unwrap();
    assert!(single_res.status.success(), "single pptx stderr: {}", String::from_utf8_lossy(&single_res.stderr));
    assert!(single_pptx.is_file());
}

/// `CB-1116`: converting into a `.curvebook.d` that is also a git repository succeeds and reports the bytes
/// of the project entries only. The deep `.git` tree (past the directory walker's depth cap) used to fail
/// the export after the project had already been written.
#[test]
fn cli_convert_to_unpacked_dir_ignores_existing_git_tree_when_reporting_bytes() -> TestResult {
    let dir = TempDir::new("cli-unpacked-git")?;
    let doc = ProjectDocument::new("Git Study").map_err(|e| e.to_string())?;
    let proj = dir.child("study.curvebook");
    save_project_file(&proj, &doc).map_err(|e| e.to_string())?;
    let out = dir.child("study.curvebook.d");
    let mut deep = out.join(".git");
    for level in 0..20 {
        deep = deep.join(format!("d{level}"));
    }
    fs::create_dir_all(&deep).map_err(|e| e.to_string())?;
    fs::write(deep.join("object"), vec![0_u8; 4096]).map_err(|e| e.to_string())?;

    let val = run_json(&["convert", "--json", &proj.display().to_string(), &out.display().to_string()])?;
    let reported = val["bytes_written"].as_u64().ok_or("missing bytes_written")?;
    let project_bytes: u64 = ["manifest.json", "document.json"].iter().map(|name| fs::metadata(out.join(name)).map(|m| m.len()).unwrap_or(0)).sum();
    assert!(reported > 0 && reported == project_bytes, "reported {reported}, project files {project_bytes}");
    assert!(deep.join("object").exists(), "the writer must leave `.git` alone");
    Ok(())
}

/// `CB-1129`: an explicit `--format dir` into a plain directory that holds its own `manifest.json` is a
/// usage error and leaves the directory untouched; a `.curvebook.d` target still works.
#[test]
fn cli_explicit_unpacked_format_refuses_arbitrary_directory() -> TestResult {
    let dir = TempDir::new("cli-unpacked-explicit")?;
    let doc = ProjectDocument::new("Explicit Dir").map_err(|e| e.to_string())?;
    let proj = dir.child("study.curvebook");
    save_project_file(&proj, &doc).map_err(|e| e.to_string())?;
    let webapp = dir.child("webapp");
    fs::create_dir_all(&webapp).map_err(|e| e.to_string())?;
    let foreign_manifest = br#"{"name":"my-pwa","start_url":"/"}"#;
    fs::write(webapp.join("manifest.json"), foreign_manifest).map_err(|e| e.to_string())?;

    for format in ["dir", "unpacked", "curvebook.d"] {
        let out = CliHarness::run(&["convert", &proj.display().to_string(), &webapp.display().to_string(), "--format", format, "--json"])?;
        assert_eq!(out.status.code(), Some(2), "--format {format}: stdout {}", String::from_utf8_lossy(&out.stdout));
        assert_eq!(fs::read(webapp.join("manifest.json")).map_err(|e| e.to_string())?, foreign_manifest.to_vec(), "--format {format}");
        assert!(!webapp.join("document.json").exists(), "--format {format}");
    }
    let suffixed = dir.child("study.curvebook.d");
    let ok = run_json(&["convert", "--json", &proj.display().to_string(), &suffixed.display().to_string(), "--format", "dir"])?;
    assert!(ok["bytes_written"].as_u64().is_some_and(|b| b > 0));
    Ok(())
}

/// `CB-1130`: `--json` errors keep the engine's typed code. A directory named like an archive is
/// `bad_input` (not a retryable `io_error`), and a non-TrueType `--ttf-font` is `bad_input` (not
/// `internal_error`).
#[test]
fn cli_json_errors_keep_typed_codes_for_bad_inputs() -> TestResult {
    let dir = TempDir::new("cli-typed-errors")?;
    let fake_archive = dir.child("folder.curvebook");
    fs::create_dir_all(&fake_archive).map_err(|e| e.to_string())?;
    let svg = dir.child("out.svg");
    let out = CliHarness::run(&["convert", &fake_archive.display().to_string(), &svg.display().to_string(), "--json"])?;
    let err: serde_json::Value = serde_json::from_slice(&out.stdout).map_err(|e| e.to_string())?;
    assert_eq!((&err["error"]["code"], &err["error"]["retryable"]), (&json!("bad_input"), &json!(false)), "{err}");

    let doc = ProjectDocument::new("Typed Errors").map_err(|e| e.to_string())?;
    let proj = dir.child("study.curvebook");
    save_project_file(&proj, &doc).map_err(|e| e.to_string())?;
    let notes = dir.child("notes.txt");
    fs::write(&notes, "not a font").map_err(|e| e.to_string())?;
    let pdf = dir.child("out.pdf");
    let out =
        CliHarness::run(&["convert", &proj.display().to_string(), &pdf.display().to_string(), "--ttf-font", &notes.display().to_string(), "--json"])?;
    let err: serde_json::Value = serde_json::from_slice(&out.stdout).map_err(|e| e.to_string())?;
    assert_eq!(err["error"]["code"], json!("bad_input"), "{err}");
    Ok(())
}
