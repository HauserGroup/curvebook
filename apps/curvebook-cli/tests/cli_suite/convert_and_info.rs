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
use serde_json::{Value, json};

use super::common::{CliHarness, TempDir};

fn run_cli_output(args: &[&str]) -> Output {
    CliHarness::run(args).expect("run curvebook-cli")
}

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
    let out = Command::new(env!("CARGO_BIN_EXE_curvebook-cli")).current_dir(dir).args(args).output().unwrap();
    assert!(
        out.status.success(),
        "curvebook-cli {args:?} failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    out
}

pub(crate) fn csv_rows(path: &Path) -> Vec<String> {
    fs::read_to_string(path).unwrap().lines().map(str::to_owned).collect()
}

#[test]
fn r12_8_pzfx_info_lists_tables_and_convert_exports_the_first_table() {
    let tmp = TempDir::new("info").unwrap();
    fs::write(tmp.path().join("experiment.pzfx"), SAMPLE_PZFX).unwrap();

    let info = String::from_utf8(run_cli(tmp.path(), &["info", "experiment.pzfx"]).stdout).unwrap();
    assert!(info.contains("2 tables"), "{info}");
    assert!(info.contains("`Dose response`") && info.contains("`Groups`"), "{info}");
    assert!(info.contains("0 analyses, 0 graphs, 0 layouts"), "for .pzfx, graphs and analysis results are not imported: {info}");

    run_cli(tmp.path(), &["convert", "experiment.pzfx", "experiment.csv"]);
    assert_eq!(
        csv_rows(&tmp.path().join("experiment.csv")),
        ["log dose,Response:Y1,Response:Y2", "-9,2.1,3", "-8,10.5,55*", "-7,48,51.5", "-6,91.2,89.9"],
        "first table, replicate subcolumns side by side, excluded value marked with `*`"
    );
}

#[test]
fn r12_8_pzfx_sheet_flag_selects_a_table_by_title_and_project_conversion_works() {
    let tmp = TempDir::new("sheet").unwrap();
    fs::write(tmp.path().join("experiment.pzfx"), SAMPLE_PZFX).unwrap();

    run_cli(tmp.path(), &["convert", "experiment.pzfx", "groups.csv", "--sheet", "Groups"]);
    assert_eq!(csv_rows(&tmp.path().join("groups.csv")), ["Control,Treated", "1.2,2.3", "1.4,2.6", "1.1,2"]);

    run_cli(tmp.path(), &["convert", "experiment.pzfx", "experiment.curvebook"]);
    let reopened = String::from_utf8(run_cli(tmp.path(), &["info", "experiment.curvebook"]).stdout).unwrap();
    assert!(reopened.contains("2 tables"), "{reopened}");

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
    fs::write(tmp.path().join("experiment.prism"), zip.finish().unwrap()).unwrap();

    let info = String::from_utf8(run_cli(tmp.path(), &["info", "experiment.prism"]).stdout).unwrap();
    assert!(info.contains("1 tables"), "{info}");
    assert!(info.contains("Warnings (1)") && info.contains("data/blob.bin"), "{info}");

    run_cli(tmp.path(), &["convert", "experiment.prism", "experiment.csv"]);
    assert_eq!(csv_rows(&tmp.path().join("experiment.csv")), ["Control,Treated", "1.2,2.3", "1.4,2.6", "1.1,2"]);
}

#[test]
fn r12_8_legacy_binary_pzf_and_pcff_pzfx_are_refused_with_clear_error() {
    let tmp = TempDir::new("legacy_pzf").unwrap();
    let pcff_bytes = b"PCFF\x00\x01\x02\x03legacy-binary-payload";
    fs::write(tmp.path().join("legacy.pzfx"), pcff_bytes).unwrap();
    fs::write(tmp.path().join("legacy.pzf"), pcff_bytes).unwrap();

    for name in ["legacy.pzfx", "legacy.pzf"] {
        let out = Command::new(env!("CARGO_BIN_EXE_curvebook-cli")).current_dir(tmp.path()).args(["info", name]).output().unwrap();
        assert!(!out.status.success(), "expected failure for legacy binary file `{name}`");
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(
            stderr.contains("older binary") && stderr.contains(".pzf") && stderr.contains(".pzfx") && stderr.contains(".prism"),
            "unexpected error for `{name}`: {stderr}"
        );
    }
}

#[test]
fn r12_8_id_indexed_archive_imports_data_readonly_snapshot_and_warns_on_opaque_graph() {
    let tmp = TempDir::new("id_indexed").unwrap();
    let mut zip = ZipWriter::new();
    zip.add_file(
        "document.json",
        br#"{"$id":"doc-1","@class":"Document","formatVersion":"1-6-0","title":"Study","sheets":{"data":["d-src"],"info":[],"analyses":["an-1"],"graphs":["g-1"],"layouts":[]},"sheetAttributesMap":{"d-src":{"title":"Groups"},"an-1":{"title":"Unpaired t test"},"g-1":{"title":"Group Plot"}}}"#
            .to_vec(),
    )
    .unwrap();
    zip.add_file(
        "data/sheets/d-src/sheet.json",
        br#"{"uid":"d-src","table":{"uid":"t-src","format":"column","dataFormat":"y_single","dataSets":["ds-a","ds-b"]}}"#.to_vec(),
    )
    .unwrap();
    zip.add_file("data/sets/ds-a.json", br#"{"title":"Control","replicates":[{"valueType":"real"}]}"#.to_vec()).unwrap();
    zip.add_file("data/sets/ds-b.json", br#"{"title":"Treated","replicates":[{"valueType":"real"}]}"#.to_vec()).unwrap();
    zip.add_file("data/tables/t-src/data.csv", b"1.2,2.3\n1.4,2.6\n1.1,2.0\n".to_vec()).unwrap();
    zip.add_file(
        "analyses/an-1/sheet.json",
        br#"{"uid":"an-1","title":"Unpaired t test","analysisClass":"T_TESTS_AND_NONPARAMETRIC","preferredResultSheet":"rs-1","inputSheets":[{"uid":"d-src","title":"Groups"}],"resultSheets":[{"uid":"rs-1","title":"Tabular results"}]}"#
            .to_vec(),
    )
    .unwrap();
    zip.add_file("analyses/an-1/result_sheets/rs-1.json", br#"{"uid":"rs-1","name":"Tabular results","dataSheet":"v-1"}"#.to_vec()).unwrap();
    zip.add_file(
        "data/sheets/v-1/sheet.json",
        br#"{"uid":"v-1","flags":["ANALYSIS_VIEW"],"table":{"uid":"t-v1","format":"view","dataFormat":"text","rowTitlesDataSet":"ds-k","dataSets":["ds-v"]}}"#
            .to_vec(),
    )
    .unwrap();
    zip.add_file("data/sets/ds-k.json", br#"{"title":"Metric","replicates":[{"valueType":"string"}]}"#.to_vec()).unwrap();
    zip.add_file("data/sets/ds-v.json", br#"{"title":"Value","replicates":[{"valueType":"string"}]}"#.to_vec()).unwrap();
    zip.add_file("data/tables/t-v1/data.csv", b"P value,0.0021\n".to_vec()).unwrap();
    zip.add_file("graphs/g-1/sheet.json", br#"{"uid":"g-1","title":"Group Plot"}"#.to_vec()).unwrap();
    zip.add_file("graphs/g-1/data.bin", b"PCFFGRA4opaque".to_vec()).unwrap();

    fs::write(tmp.path().join("study.prism"), zip.finish().unwrap()).unwrap();

    let info = String::from_utf8(run_cli(tmp.path(), &["info", "study.prism"]).stdout).unwrap();
    assert!(info.contains("1 tables"), "{info}");
    assert!(info.contains("1 analyses"), "preferred analysis snapshot should import as a read-only result: {info}");
    assert!(info.contains("Warnings ("), "opaque binary graph and unverified analysis should emit warnings: {info}");

    run_cli(tmp.path(), &["convert", "study.prism", "groups.csv"]);
    assert_eq!(
        csv_rows(&tmp.path().join("groups.csv")),
        ["Control,Treated", "1.2,2.3", "1.4,2.6", "1.1,2"],
        "headerless archive CSV must preserve row 0"
    );

    run_cli(tmp.path(), &["convert", "study.prism", "study.curvebook"]);
    let reopened = String::from_utf8(run_cli(tmp.path(), &["info", "study.curvebook"]).stdout).unwrap();
    assert!(reopened.contains("1 tables") && reopened.contains("1 analyses"), "{reopened}");
}

#[test]
fn r12_8_public_format_docs_keep_honest_export_and_legacy_pzf_copy() {
    let repo_root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let docs = [("docs/open-pzfx-files.html", true), ("docs/faq.html", true), ("docs/file-formats.md", false), ("docs/reference/files.md", false)];
    for (rel, is_html) in docs {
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
        assert!(content.contains(export_copy), "{rel} missing §4.2 honest data-only export copy");
        assert!(content.contains(untested_copy), "{rel} missing §6.3 honest corpus-conformance copy");
        assert!(content.contains("PCFF"), "{rel} must document binary PCFF / .pzf refusal");
        assert!(content.contains("Merge Project"), "{rel} must document File › Merge Project");
    }
    let schema_ver = curvebook_doc::CURRENT_SCHEMA_VERSION;
    let file_formats = fs::read_to_string(repo_root.join("docs/file-formats.md")).unwrap();
    assert!(file_formats.contains(&format!("CURRENT_SCHEMA_VERSION = {schema_ver}")), "docs/file-formats.md must document schema v{schema_ver}");
    let ref_files = fs::read_to_string(repo_root.join("docs/reference/files.md")).unwrap();
    assert!(ref_files.contains(&format!("| {schema_ver} |")), "docs/reference/files.md must document schema v{schema_ver}");
    let landing = fs::read_to_string(repo_root.join("docs/open-pzfx-files.html")).unwrap();
    assert!(
        landing.contains("https://www.nature.com/articles/sdata201618")
            && landing.contains("pzfx-format-specification.html")
            && landing.contains("File › Export › .pzfx file…")
            && landing.contains("curvebook-cli convert experiment.curvebook export.pzfx"),
        "docs/open-pzfx-files.html must include FAIR citation, spec page link, and .pzfx export paths"
    );
    let spec = fs::read_to_string(repo_root.join("docs/pzfx-format-specification.html")).unwrap();
    assert!(
        spec.contains("The closest thing we have to an actual specification")
            && spec.contains("proprietary blob hidden by the vendor")
            && spec.contains("130ab2f63ec643bee541b74c960e10db")
            && spec.contains("<code>.dt</code>")
            && spec.contains("PCFFGRA4"),
        "docs/pzfx-format-specification.html must document empirical .prism/.pzfx structure and proprietary blobs"
    );
}

fn build_xlsx_zip(entries: &[(&str, &str)]) -> Vec<u8> {
    let mut zw = ZipWriter::new();
    for (name, xml) in entries {
        zw.add_file(name, xml.as_bytes().to_vec()).expect("add zip entry");
    }
    zw.finish().expect("finish zip")
}

#[test]
fn cli_info_lists_xlsx_sheets_and_convert_selects_subset() -> Result<(), String> {
    let tmp = TempDir::new("xlsx")?;
    let xlsx_path = tmp.path().join("workbook.xlsx");
    let out_path = tmp.path().join("converted.curvebook");

    let workbook = r#"<?xml version="1.0" encoding="UTF-8"?>
<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">
  <sheets>
    <sheet name="RunOne" sheetId="1" r:id="rId1"/>
    <sheet name="RunTwo" sheetId="2" r:id="rId2"/>
  </sheets>
</workbook>"#;
    let wb_rels = r#"<?xml version="1.0" encoding="UTF-8"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
  <Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/>
  <Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet2.xml"/>
</Relationships>"#;
    let sheet1 = r#"<?xml version="1.0" encoding="UTF-8"?>
<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">
  <sheetData>
    <row r="1"><c r="A1" t="inlineStr"><is><t>Dose</t></is></c><c r="B1" t="inlineStr"><is><t>Resp</t></is></c></row>
    <row r="2"><c r="A2"><v>0.5</v></c><c r="B2"><v>11.0</v></c></row>
  </sheetData>
</worksheet>"#;
    let sheet2 = r#"<?xml version="1.0" encoding="UTF-8"?>
<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">
  <sheetData>
    <row r="1"><c r="A1" t="inlineStr"><is><t>Ctrl</t></is></c><c r="B1" t="inlineStr"><is><t>Drug</t></is></c></row>
    <row r="2"><c r="A2"><v>2.5</v></c><c r="B2"><v>8.5</v></c></row>
  </sheetData>
</worksheet>"#;

    let bytes = build_xlsx_zip(&[
        ("xl/workbook.xml", workbook),
        ("xl/_rels/workbook.xml.rels", wb_rels),
        ("xl/worksheets/sheet1.xml", sheet1),
        ("xl/worksheets/sheet2.xml", sheet2),
    ]);
    fs::write(&xlsx_path, bytes).map_err(|e| format!("write xlsx: {e}"))?;

    let info_out = CliHarness::run(&["info", xlsx_path.to_str().ok_or("bad path")?, "--list-sheets", "--json"])?;
    if !info_out.status.success() {
        return Err(format!(
            "cli info failed: stdout={} stderr={}",
            String::from_utf8_lossy(&info_out.stdout),
            String::from_utf8_lossy(&info_out.stderr)
        ));
    }
    let info_json: Value = serde_json::from_slice(&info_out.stdout).map_err(|e| format!("parse info json: {e}"))?;
    assert_eq!(info_json["sheet_count"], 2);
    assert_eq!(info_json["sheets"][0]["name"], "RunOne");
    assert_eq!(info_json["sheets"][1]["name"], "RunTwo");

    let conv_out = CliHarness::run(&[
        "convert",
        xlsx_path.to_str().ok_or("bad path")?,
        out_path.to_str().ok_or("bad out path")?,
        "--xlsx-sheets",
        "RunTwo",
        "--json",
    ])?;
    if !conv_out.status.success() {
        return Err(format!(
            "cli convert failed: stdout={} stderr={}",
            String::from_utf8_lossy(&conv_out.stdout),
            String::from_utf8_lossy(&conv_out.stderr)
        ));
    }
    let doc = open_project_file(&out_path).map_err(|e| format!("load converted project: {e}"))?;
    assert_eq!(doc.data_sheets.len(), 1);
    assert_eq!(doc.data_sheets[0].title, "RunTwo");
    let TableArchetype::Xy(xy) = &doc.data_sheets[0].archetype else {
        return Err(format!("expected XY sheet, got {:?}", doc.data_sheets[0].archetype));
    };
    assert_eq!(xy.x_cells[0][0], Cell::number(2.5));
    assert_eq!(xy.data_sets[0].cells[0][0], Cell::number(8.5));
    Ok(())
}

#[test]
fn cli_convert_forwards_r17_7_xlsx_split_preamble_and_range_flags() -> Result<(), String> {
    let tmp = TempDir::new("r17-7-xlsx")?;
    let xlsx_path = tmp.path().join("stacked.xlsx");
    let out_path = tmp.path().join("stacked.curvebook");

    let workbook = r#"<?xml version="1.0" encoding="UTF-8"?>
<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">
  <sheets><sheet name="Read" sheetId="1" r:id="rId1"/></sheets>
</workbook>"#;
    let wb_rels = r#"<?xml version="1.0" encoding="UTF-8"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
  <Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/>
</Relationships>"#;
    let sheet1 = r#"<?xml version="1.0" encoding="UTF-8"?>
<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData>
  <row r="1"><c r="A1" t="inlineStr"><is><t>Protocol: Kinetic</t></is></c></row>
  <row r="2"><c r="A2" t="inlineStr"><is><t>Channel</t></is></c><c r="B2" t="inlineStr"><is><t>Time</t></is></c><c r="C2" t="inlineStr"><is><t>A01</t></is></c></row>
  <row r="3"><c r="A3" t="inlineStr"><is><t>Ch1</t></is></c><c r="B3"><v>0</v></c><c r="C3"><v>10</v></c></row>
  <row r="4"><c r="A4" t="inlineStr"><is><t>Ch1</t></is></c><c r="B4"><v>10</v></c><c r="C4"><v>20</v></c></row>
  <row r="5"><c r="A5" t="inlineStr"><is><t>Ch2</t></is></c><c r="B5"><v>0</v></c><c r="C5"><v>3</v></c></row>
  <row r="6"><c r="A6" t="inlineStr"><is><t>Ch2</t></is></c><c r="B6"><v>10</v></c><c r="C6"><v>6</v></c></row>
</sheetData></worksheet>"#;

    let bytes = build_xlsx_zip(&[("xl/workbook.xml", workbook), ("xl/_rels/workbook.xml.rels", wb_rels), ("xl/worksheets/sheet1.xml", sheet1)]);
    fs::write(&xlsx_path, bytes).map_err(|e| format!("write xlsx: {e}"))?;

    let conv_out = CliHarness::run(&[
        "convert",
        xlsx_path.to_str().ok_or("bad path")?,
        out_path.to_str().ok_or("bad out path")?,
        "--xlsx-skip-rows",
        "1",
        "--xlsx-split-by-column",
        "0",
        "--xlsx-extract-preamble",
        "--json",
    ])?;
    if !conv_out.status.success() {
        return Err(format!(
            "cli convert failed: stdout={} stderr={}",
            String::from_utf8_lossy(&conv_out.stdout),
            String::from_utf8_lossy(&conv_out.stderr)
        ));
    }
    let doc = open_project_file(&out_path).map_err(|e| format!("open converted project: {e}"))?;
    assert_eq!(doc.data_sheets.len(), 2);
    assert_eq!(doc.info_sheets.len(), 1);
    Ok(())
}

#[test]
fn cli_convert_and_info_surface_pzfx_and_prism_import_warnings() -> Result<(), String> {
    let dir = TempDir::new("cli-warn")?;
    let pzfx_path = dir.path().join("legacy.pzfx");
    let archive_path = dir.path().join("legacy.prism");
    let out_curvebook = dir.path().join("converted.curvebook");

    let xml = concat!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n",
        "<PrismFile>\n",
        "  <TableSequence>\n",
        "    <Table ID=\"t1\" TableType=\"XY\" YFormat=\"PlusMinus\">\n",
        "      <XColumn><Subcolumn><d>1</d><d>2</d></Subcolumn></XColumn>\n",
        "      <YColumn><Subcolumn><d>10</d><d>20</d></Subcolumn><Subcolumn><d>0.5</d><d>1.0</d></Subcolumn></YColumn>\n",
        "    </Table>\n",
        "  </TableSequence>\n",
        "  <UserEquations><Equation Name=\"Custom\"/></UserEquations>\n",
        "</PrismFile>",
    );
    fs::write(&pzfx_path, xml).map_err(|e| format!("write pzfx: {e}"))?;

    let mut zw = ZipWriter::new();
    zw.add_file("manifest.json", br#"{"title":"Bundle","analyses":[{"id":"a1"}]}"#.to_vec()).map_err(|e| format!("zip manifest: {e}"))?;
    zw.add_file("sheets/s1.csv", b"X,Y\n1,2\n3,4\n".to_vec()).map_err(|e| format!("zip csv: {e}"))?;
    zw.add_file("db/cache.sqlite", b"SQLite format 3\0data".to_vec()).map_err(|e| format!("zip sqlite: {e}"))?;
    let zip_bytes = zw.finish().map_err(|e| format!("zip finish: {e}"))?;
    fs::write(&archive_path, zip_bytes).map_err(|e| format!("write archive: {e}"))?;

    // 1. Human `convert` surfaces formatted warnings on stderr
    let pzfx_str = pzfx_path.to_str().ok_or("non-utf8 pzfx path")?;
    let out_str = out_curvebook.to_str().ok_or("non-utf8 out path")?;
    let convert_human = CliHarness::run(&["convert", pzfx_str, out_str])?;
    if !convert_human.status.success() {
        return Err(format!("human convert failed: {}", String::from_utf8_lossy(&convert_human.stderr)));
    }
    let stderr = String::from_utf8_lossy(&convert_human.stderr);
    assert!(stderr.contains("warning:"), "expected stderr warnings: {stderr}");
    assert!(stderr.contains("[CoercedValue]"), "expected CoercedValue tag in stderr: {stderr}");
    assert!(stderr.contains("[UnsupportedEquation]"), "expected UnsupportedEquation tag in stderr: {stderr}");

    // 2. JSON `convert` and `info` preserve warnings cleanly for `.prism`
    let archive_str = archive_path.to_str().ok_or("non-utf8 archive path")?;
    let info_json_out = CliHarness::run(&["info", "--json", archive_str])?;
    if !info_json_out.status.success() {
        return Err(format!(
            "json info failed: stdout={} stderr={}",
            String::from_utf8_lossy(&info_json_out.stdout),
            String::from_utf8_lossy(&info_json_out.stderr)
        ));
    }
    let info_val: Value = serde_json::from_slice(&info_json_out.stdout).map_err(|e| format!("parse info json: {e}"))?;
    let warnings = info_val["warnings"].as_array().ok_or("expected warnings array in info --json")?;
    assert!(warnings.iter().any(|w| w.as_str().unwrap_or("").contains("[UnsupportedAnalysis]")), "warnings: {warnings:?}");
    assert!(warnings.iter().any(|w| w.as_str().unwrap_or("").contains("SQLite")), "warnings: {warnings:?}");

    let archive_out_cb = dir.path().join("converted_archive.curvebook");
    let archive_out_str = archive_out_cb.to_str().ok_or("non-utf8 out path")?;
    let conv_json_out = CliHarness::run(&["convert", "--json", archive_str, archive_out_str])?;
    if !conv_json_out.status.success() {
        return Err(format!(
            "json convert failed: stdout={} stderr={}",
            String::from_utf8_lossy(&conv_json_out.stdout),
            String::from_utf8_lossy(&conv_json_out.stderr)
        ));
    }
    let conv_val: Value = serde_json::from_slice(&conv_json_out.stdout).map_err(|e| format!("parse convert json: {e}"))?;
    let conv_warnings = conv_val["warnings"].as_array().ok_or("expected warnings array in convert --json")?;
    assert!(conv_warnings.iter().any(|w| w.as_str().unwrap_or("").contains("[UnsupportedAnalysis]")), "warnings: {conv_warnings:?}");

    // 3. `info --json` reports Column subcolumn_mode (`MeanSdN`).
    let mut doc = ProjectDocument::new("Column Summary Study").map_err(|e| e.to_string())?;
    let mut col = ColumnTable::new(ColumnDesignHint::PrecomputedError, 2, 2).map_err(|e| e.to_string())?;
    col.subcolumn_mode = SubcolumnMode::MeanSdN;
    doc.add_data_sheet(DataSheet::new("col-1", "Summary Column", TableArchetype::Column(col)).map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())?;
    let proj = dir.child("column_summary.curvebook");
    save_project_file(&proj, &doc).map_err(|e| e.to_string())?;
    let col_info = CliHarness::run_ok_json(&["info", &proj.display().to_string(), "--json"])?;
    assert_eq!(col_info["tables"][0]["subcolumn_mode"], json!("MeanSdN"));

    // 4. `run` rejects unknown command keys (`param` typo) with exit 2; `batch` propagates base `.pzfx` warnings to JSON & stderr.
    let bad_script = dir.child("bad_script.json");
    fs::write(&bad_script, serde_json::to_vec(&json!([{ "cmd": "sheet.createData", "param": { "kind": "Column" } }])).map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())?;
    assert_eq!(CliHarness::run(&["run", &bad_script.display().to_string(), "--json"])?.status.code(), Some(2));

    let warn_pzfx = dir.child("warn_base.pzfx");
    fs::write(
        &warn_pzfx,
        r#"<?xml version="1.0" encoding="UTF-8"?><PrismFile><TableSequence><Table ID="Table0" TableType="OneWay"><Title>Data 1</Title><YColumn Width="81" Decimals="1" Subcolumns="1"><Title>Ctrl</Title><Subcolumn><d>1.0</d><d>2.0</d></Subcolumn></YColumn></Table></TableSequence><Graph ID="Graph0"><Title>Unsupported Legacy Graph</Title></Graph></PrismFile>"#,
    )
    .map_err(|e| e.to_string())?;
    let manifest = dir.child("manifest.json");
    fs::write(
        &manifest,
        serde_json::to_vec(&json!({
            "schema": "curvebook.batch.v1",
            "project": "warn_base.pzfx",
            "exports": [{ "format": "curvebook", "out": "out.curvebook" }]
        }))
        .map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;
    let (batch_json, batch_stderr) = CliHarness::run_checked_json(&["batch", &manifest.display().to_string(), "--json"])?;
    assert!(!batch_json["warnings"].as_array().ok_or("missing batch warnings")?.is_empty());
    assert!(batch_stderr.contains("warning:"), "missing stderr warning: {batch_stderr}");
    Ok(())
}

fn build_promoted_archive_fixture_bytes() -> Result<Vec<u8>, String> {
    let mut zip = ZipWriter::new();
    let add_json = |zw: &mut ZipWriter, path: &str, value: Value| -> Result<(), String> {
        let bytes = serde_json::to_vec(&value).map_err(|e| format!("json {path}: {e}"))?;
        zw.add_file(path, bytes).map_err(|e| format!("zip {path}: {e}"))
    };
    add_json(
        &mut zip,
        "document.json",
        json!({
            "formatVersion": "1-6-0",
            "title": "CLI Promoted Archive",
            "sheets": { "data": ["d-groups", "d-single"], "analyses": ["an-ttest", "an-stale", "an-fallback"] },
            "sheetAttributesMap": {
                "d-groups": { "title": "Groups" },
                "d-single": { "title": "Single" },
                "an-ttest": { "title": "Agreeing T-Test" },
                "an-stale": { "title": "Stale T-Test" },
                "an-fallback": { "title": "Degenerate T-Test" }
            }
        }),
    )?;
    add_json(
        &mut zip,
        "data/sheets/d-groups/sheet.json",
        json!({"uid": "d-groups", "title": "Groups", "table": {"uid": "t-groups", "format": "column", "dataFormat": "y_single", "dataSets": ["ds-a", "ds-b"]}}),
    )?;
    add_json(&mut zip, "data/sets/ds-a.json", json!({"title": "Control", "replicates": [{"valueType": "real"}]}))?;
    add_json(&mut zip, "data/sets/ds-b.json", json!({"title": "Treated", "replicates": [{"valueType": "real"}]}))?;
    zip.add_file("data/tables/t-groups/data.csv", b"10,20\n12,22\n14,24\n".to_vec()).map_err(|e| e.to_string())?;

    add_json(
        &mut zip,
        "data/sheets/d-single/sheet.json",
        json!({"uid": "d-single", "title": "Single", "table": {"uid": "t-single", "format": "column", "dataFormat": "y_single", "dataSets": ["ds-only"]}}),
    )?;
    add_json(&mut zip, "data/sets/ds-only.json", json!({"title": "Only", "replicates": [{"valueType": "real"}]}))?;
    zip.add_file("data/tables/t-single/data.csv", b"1\n2\n3\n".to_vec()).map_err(|e| e.to_string())?;

    let ttest_params = json!({"content": {"experimentalDesign": "UNPAIRED_T_TEST", "options": {"pValueTailType": "P_VALUE_TWO_TAILED"}}});
    add_json(
        &mut zip,
        "analyses/an-ttest/sheet.json",
        json!({"uid": "an-ttest", "title": "Agreeing T-Test", "analysisClass": "T_TESTS_AND_NONPARAMETRIC", "inputSheets": [{"uid": "d-groups"}]}),
    )?;
    add_json(&mut zip, "analyses/an-ttest/parameters.json", ttest_params.clone())?;
    add_json(
        &mut zip,
        "analyses/an-ttest/results.json",
        json!({"content": {"unpairedTTestModel": {"unpairedTTest": {"t": -6.123_724_356_957_945, "pValue": {"state": "P_VALUE_EQUAL", "value": 0.003_602_232_609_1}}}}}),
    )?;

    add_json(
        &mut zip,
        "analyses/an-stale/sheet.json",
        json!({"uid": "an-stale", "title": "Stale T-Test", "analysisClass": "T_TESTS_AND_NONPARAMETRIC", "inputSheets": [{"uid": "d-groups"}]}),
    )?;
    add_json(&mut zip, "analyses/an-stale/parameters.json", ttest_params.clone())?;
    add_json(
        &mut zip,
        "analyses/an-stale/results.json",
        json!({"content": {"unpairedTTestModel": {"unpairedTTest": {"t": -6.123_724_356_957_945, "pValue": {"state": "P_VALUE_EQUAL", "value": 0.156}}}}}),
    )?;

    add_json(
        &mut zip,
        "analyses/an-fallback/sheet.json",
        json!({
            "uid": "an-fallback",
            "title": "Degenerate T-Test",
            "analysisClass": "T_TESTS_AND_NONPARAMETRIC",
            "inputSheets": [{"uid": "d-single"}],
            "preferredResultSheet": "rs-fb",
            "resultSheets": [{"uid": "rs-fb", "title": "Cached Fallback"}]
        }),
    )?;
    add_json(&mut zip, "analyses/an-fallback/parameters.json", ttest_params)?;
    add_json(&mut zip, "analyses/an-fallback/result_sheets/rs-fb.json", json!({"uid": "rs-fb", "name": "Cached Fallback", "dataSheet": "view-fb"}))?;
    add_json(
        &mut zip,
        "data/sheets/view-fb/sheet.json",
        json!({"uid": "view-fb", "flags": ["ANALYSIS_VIEW"], "table": {"uid": "t-view-fb", "format": "view", "dataFormat": "text", "rowTitlesDataSet": "ds-fb-rt", "dataSets": ["ds-fb-v"]}}),
    )?;
    add_json(&mut zip, "data/sets/ds-fb-rt.json", json!({"title": "Metric", "replicates": [{"valueType": "string"}]}))?;
    add_json(&mut zip, "data/sets/ds-fb-v.json", json!({"title": "Value", "replicates": [{"valueType": "string"}]}))?;
    zip.add_file("data/tables/t-view-fb/data.csv", b"P value,0.042\n".to_vec()).map_err(|e| e.to_string())?;

    zip.finish().map_err(|e| format!("zip finish: {e}"))
}

#[test]
fn cli_info_and_convert_surface_promoted_archive_disagreement_and_fallback_warnings() -> Result<(), String> {
    let dir = TempDir::new("cli-promoted-archive")?;
    let archive_path = dir.child("promoted.prism");
    let out_json_cb = dir.child("promoted_json.curvebook");
    let out_human_cb = dir.child("promoted_human.curvebook");
    fs::write(&archive_path, build_promoted_archive_fixture_bytes()?).map_err(|e| format!("write archive: {e}"))?;

    let archive_str = archive_path.to_str().ok_or("non-utf8 archive path")?;
    let out_json_str = out_json_cb.to_str().ok_or("non-utf8 out json path")?;
    let out_human_str = out_human_cb.to_str().ok_or("non-utf8 out human path")?;

    // 1. `info --json` reports recomputed warnings in JSON and live vs Imported statuses.
    let info_val = CliHarness::run_ok_json(&["info", "--json", archive_str])?;
    let info_warnings = info_val["warnings"].as_array().ok_or("expected warnings array in info --json")?;
    assert!(
        info_warnings
            .iter()
            .any(|w| w.as_str().unwrap_or("").contains("[RecomputedResultDisagreement]") && w.as_str().unwrap_or("").contains("Stale T-Test")),
        "missing disagreement warning in info --json: {info_warnings:?}"
    );
    assert!(
        info_warnings
            .iter()
            .any(|w| w.as_str().unwrap_or("").contains("[AnalysisRecomputeFallback]") && w.as_str().unwrap_or("").contains("Degenerate T-Test")),
        "missing fallback warning in info --json: {info_warnings:?}"
    );
    assert!(
        !info_warnings.iter().any(|w| w.as_str().unwrap_or("").contains("analyses/an-ttest")),
        "unexpected warning for agreeing promoted analysis: {info_warnings:?}"
    );

    // 2. `convert --json` emits disagreement & fallback warnings with ZERO `pending_result_sheet`,
    //    and writes a `.curvebook` archive with live UpToDate promoted results and Imported fallback.
    let conv_val = CliHarness::run_ok_json(&["convert", "--json", archive_str, out_json_str])?;
    let conv_warnings = conv_val["warnings"].as_array().ok_or("expected warnings array in convert --json")?;
    assert!(
        conv_warnings.iter().any(|w| w.as_str().unwrap_or("").contains("[RecomputedResultDisagreement]")),
        "missing disagreement warning in convert --json: {conv_warnings:?}"
    );
    assert!(
        conv_warnings.iter().any(|w| w.as_str().unwrap_or("").contains("[AnalysisRecomputeFallback]")),
        "missing fallback warning in convert --json: {conv_warnings:?}"
    );
    assert!(
        !conv_warnings.iter().any(|w| w.as_str().unwrap_or("").contains("pending_result_sheet")),
        "promoted analyses must already be recomputed without pending_result_sheet: {conv_warnings:?}"
    );

    let converted_doc = open_project_file(&out_json_cb).map_err(|e| format!("open converted .curvebook: {e}"))?;
    for live_id in ["an-ttest", "an-stale"] {
        let rs = converted_doc.result_sheet(&SheetId::new(live_id)).ok_or_else(|| format!("missing {live_id}"))?;
        assert_eq!(rs.status, ResultStatus::UpToDate);
        assert_eq!(rs.provenance, ResultProvenance::Computed);
    }
    let fb = converted_doc.result_sheet(&SheetId::new("an-fallback")).ok_or("missing an-fallback")?;
    assert_eq!(fb.status, ResultStatus::Imported);
    assert!(matches!(fb.provenance, ResultProvenance::Imported { .. }));
    assert_eq!(fb.tabs.len(), 1);

    // 3. Human `convert` prints both warning tags on stderr.
    let human_out = CliHarness::run(&["convert", archive_str, out_human_str])?;
    if !human_out.status.success() {
        return Err(format!("human convert failed: {}", String::from_utf8_lossy(&human_out.stderr)));
    }
    let stderr = String::from_utf8_lossy(&human_out.stderr);
    assert!(stderr.contains("[RecomputedResultDisagreement]"), "missing disagreement warning on stderr: {stderr}");
    assert!(stderr.contains("[AnalysisRecomputeFallback]"), "missing fallback warning on stderr: {stderr}");
    Ok(())
}

#[test]
fn r45_cli_info_and_convert_render_robust_not_applicable_status() {
    let dir = TempDir::new("info").unwrap();
    let proj_path = dir.path().join("robust_study.curvebook");

    let mut session = Session::new();
    session
        .execute(
            "sheet.createData",
            json!({
                "sheet_id": "xy-1",
                "title": "Decay",
                "kind": "xy",
                "rows": 7,
                "cols": 1,
                "replicates": 1,
                "auto_graph": false
            }),
        )
        .unwrap();
    session
        .execute(
            "table.setXCells",
            json!({
                "sheet_id": "xy-1",
                "edits": [
                    { "row": 0, "value": 0.0 },
                    { "row": 1, "value": 1.0 },
                    { "row": 2, "value": 2.0 },
                    { "row": 3, "value": 4.0 },
                    { "row": 4, "value": 8.0 },
                    { "row": 5, "value": 12.0 }
                ]
            }),
        )
        .unwrap();
    session
        .execute(
            "table.setCells",
            json!({
                "sheet_id": "xy-1",
                "edits": [
                    { "row": 0, "col": 0, "subcol": 0, "value": 100.0 },
                    { "row": 1, "col": 0, "subcol": 0, "value": 74.1 },
                    { "row": 2, "col": 0, "subcol": 0, "value": 54.9 },
                    { "row": 3, "col": 0, "subcol": 0, "value": 30.1 },
                    { "row": 4, "col": 0, "subcol": 0, "value": 9.1 },
                    { "row": 5, "col": 0, "subcol": 0, "value": 2.7 },
                    { "row": 6, "col": 0, "subcol": 0, "value": 50.0 }
                ]
            }),
        )
        .unwrap();
    session
        .execute(
            "fit.run",
            json!({
                "sheet_id": "fit-robust",
                "source_sheet_id": "xy-1",
                "kind": "one_phase_decay",
                "method": "robust",
                "confidence_bands": true,
                "prediction_bands": true,
                "emit_covariance_tab": true,
                "interpolate_unknowns": true,
                "comparison": { "method": "f_test", "alternative_equation_id": "straight_line" }
            }),
        )
        .unwrap();

    save_project_file(&proj_path, session.document()).unwrap();

    let path_str = proj_path.to_str().unwrap();

    // 1. Human `info` prints explicit "not applicable (Robust mode)" marker.
    let human_out = CliHarness::run(&["info", path_str]).expect("run curvebook-cli");
    assert!(human_out.status.success(), "stderr: {}", String::from_utf8_lossy(&human_out.stderr));
    let human_txt = String::from_utf8(human_out.stdout).unwrap();
    assert!(human_txt.contains("inference: not applicable (Robust mode)"), "human output: {human_txt}");

    // 2. JSON `info --json` reports NotApplicableInRobustMode, RSDR scalar, and "Not applicable" inference cells.
    let json_out = CliHarness::run(&["info", "--json", path_str]).expect("run curvebook-cli");
    assert!(json_out.status.success(), "stderr: {}", String::from_utf8_lossy(&json_out.stderr));
    let parsed: Value = serde_json::from_slice(&json_out.stdout).unwrap();
    let analysis = &parsed["analyses"][0];
    assert_eq!(analysis["inference_availability"], json!("NotApplicableInRobustMode"));
    assert!(analysis["scalars"]["RSDR"].as_f64().is_some_and(f64::is_finite));
    let raw_analysis = serde_json::to_string(analysis).unwrap();
    assert!(raw_analysis.contains("\"Not applicable\""));
    assert!(!analysis["tabs"].as_array().unwrap().iter().any(|t| t["id"] == "nonlinear_covariance"));

    // 3. `convert` to CSV and JSON exports cleanly with "Not applicable" cells.
    let csv_path = dir.path().join("robust_out.csv");
    let conv_csv = CliHarness::run(&["convert", path_str, csv_path.to_str().unwrap(), "--sheet", "fit-robust"]).expect("run curvebook-cli");
    assert!(conv_csv.status.success(), "convert csv failed: {}", String::from_utf8_lossy(&conv_csv.stderr));
    let csv_body = fs::read_to_string(&csv_path).unwrap();
    assert!(csv_body.contains("Not applicable"));
    assert!(csv_body.contains("RSDR"));

    let json_path = dir.path().join("robust_out.json");
    let conv_json =
        CliHarness::run(&["convert", path_str, json_path.to_str().unwrap(), "--sheet", "fit-robust", "--format", "json"]).expect("run curvebook-cli");
    assert!(conv_json.status.success(), "convert json failed: {}", String::from_utf8_lossy(&conv_json.stderr));
    let json_body = fs::read_to_string(&json_path).unwrap();
    assert!(json_body.contains("\"Not applicable\""));
    assert!(json_body.contains("NotApplicableInRobustMode"));
}

#[test]
fn r1_s12_08_info_sanitizes_control_and_escape_bytes_in_human_output() -> Result<(), String> {
    let dir = TempDir::new("info-esc")?;
    let proj_path = dir.path().join("escaped_titles.curvebook");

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

    let path_str = proj_path.to_str().ok_or("non-utf8 path")?;
    let out = CliHarness::run(&["info", path_str])?;
    if !out.status.success() {
        return Err(format!("cli info failed: {}", String::from_utf8_lossy(&out.stderr)));
    }

    assert!(!out.stdout.contains(&0x1b), "raw ESC 0x1b leaked to stdout: {:?}", String::from_utf8_lossy(&out.stdout));
    assert!(!out.stdout.contains(&0x07), "raw BEL 0x07 leaked to stdout");
    assert!(!out.stdout.contains(&0x7f), "raw DEL 0x7f leaked to stdout");
    assert!(!out.stdout.contains(&0x0d), "raw CR 0x0d leaked to stdout");

    let text = String::from_utf8(out.stdout.clone()).map_err(|e| format!("non-utf8 stdout: {e}"))?;
    assert!(!text.chars().any(|c| c != '\n' && c.is_control()), "unexpected control character in human stdout: {text:?}");
    assert!(text.contains(r"\u{1b}[1A"), "expected escaped ESC sequence in output: {text}");
    assert!(text.contains("Fig αβγ"), "expected valid UTF-8 printable chars preserved: {text}");

    let json_out = CliHarness::run(&["info", "--json", path_str])?;
    if !json_out.status.success() {
        return Err(format!("cli info --json failed: {}", String::from_utf8_lossy(&json_out.stderr)));
    }
    let parsed: Value = serde_json::from_slice(&json_out.stdout).map_err(|e| format!("invalid json output: {e}"))?;
    assert_eq!(parsed["tables"][0]["title"], "ok\u{1b}[1A\u{1b}[2K\u{1b}]52;c;ZWNobyBwd25lZA==\u{7}");

    Ok(())
}

#[test]
fn fa_x1_05_raster_target_alignment_and_dpi_bounds() {
    let dir = TempDir::new("x1-05").unwrap();

    // 1. Valid normal layout archive to test DPI lower/upper bounds (18..=2400).
    let mut normal_doc = ProjectDocument::new("Normal Layout").expect("normal doc");
    let normal_layout = LayoutSheet::new("lay_ok", "Normal Page", LayoutSpec::default()).expect("normal layout");
    normal_doc.add_layout_sheet(normal_layout).expect("add normal layout");
    let normal_archive = dir.path().join("normal.curvebook");
    save_project_file(&normal_archive, &normal_doc).expect("save normal archive");
    let normal_str = normal_archive.display().to_string();

    for bad_dpi in ["17", "10", "0", "2401"] {
        let out_png = dir.path().join(format!("bad_{bad_dpi}.png"));
        let out_str = out_png.display().to_string();
        let res = run_cli_output(&["convert", &normal_str, &out_str, "--sheet", "lay_ok", "--dpi", bad_dpi]);
        assert!(!res.status.success(), "convert accepted out-of-range --dpi {bad_dpi}");
        assert!(!out_png.exists(), "failed dpi {bad_dpi} must not create output PNG");
    }

    let ok_png = dir.path().join("ok_18.png");
    let ok_png_str = ok_png.display().to_string();
    let ok_res = run_cli_output(&["convert", &normal_str, &ok_png_str, "--sheet", "lay_ok", "--dpi", "18"]);
    assert!(ok_res.status.success(), "convert at --dpi 18 failed: stderr={}", String::from_utf8_lossy(&ok_res.stderr));
    assert!(ok_png.is_file(), "expected valid 18 DPI PNG output");

    // Batch manifest export with DPI 17 must also fail cleanly.
    let bad_dpi_manifest = dir.path().join("bad_dpi_batch.json");
    let manifest = json!({
        "schema": "curvebook.batch.v1",
        "project": &normal_str,
        "exports": [
            { "sheet": "lay_ok", "format": "png", "dpi": 17, "out": "never_dpi17.png" }
        ]
    });
    fs::write(&bad_dpi_manifest, serde_json::to_vec_pretty(&manifest).expect("json")).expect("write bad dpi manifest");
    let wd_str = dir.path().display().to_string();
    let bad_dpi_manifest_str = bad_dpi_manifest.display().to_string();
    let batch_res = run_cli_output(&["batch", &bad_dpi_manifest_str, "--workdir", &wd_str]);
    assert!(!batch_res.status.success(), "batch accepted out-of-range dpi 17");
    assert!(!Path::new(&dir.path().join("never_dpi17.png")).exists());

    // 2. Extreme aspect-ratio layout (72000 x 720 pt = 1000 x 10 in) must fail rather than distorting.
    let mut extreme_doc = ProjectDocument::new("Extreme Aspect Doc").expect("extreme doc");
    let extreme_spec = LayoutSpec { width: 72_000.0, height: 720.0, unit: PhysicalUnit::Points, ..LayoutSpec::default() };
    let extreme_layout = LayoutSheet::new("lay_extreme", "Extreme Banner", extreme_spec).expect("extreme layout");
    extreme_doc.add_layout_sheet(extreme_layout).expect("add extreme layout");
    let extreme_archive = dir.path().join("extreme.curvebook");
    save_project_file(&extreme_archive, &extreme_doc).expect("save extreme archive");
    let extreme_str = extreme_archive.display().to_string();

    let extreme_png = dir.path().join("extreme.png");
    let extreme_png_str = extreme_png.display().to_string();
    let conv_extreme = run_cli_output(&["convert", &extreme_str, &extreme_png_str, "--sheet", "lay_extreme", "--dpi", "72"]);
    assert!(!conv_extreme.status.success(), "convert must reject unrenderable extreme raster target instead of distorting");
    assert!(!extreme_png.exists(), "rejected extreme raster target must not write distorted PNG");

    let bench_extreme = run_cli_output(&["bench", &extreme_str]);
    assert!(!bench_extreme.status.success(), "bench must reject extreme raster target instead of clamping independently");
}

#[test]
fn fa_sec04_04_cli_convert_and_export_refuse_failed_result_sheet_csv_and_tsv() {
    let dir = TempDir::new("sec04-04-cli").unwrap();
    let mut doc = ProjectDocument::new("Failed Result Export Doc").expect("new doc");
    let xy = XyTable::new(SubcolumnMode::Single, 1, 2).expect("xy");
    let ds = DataSheet::new("d1", "Data 1", TableArchetype::Xy(xy)).expect("ds");
    doc.add_data_sheet(ds).expect("add data");

    let analysis = AnalysisSpec::new("res_fail", "d1", AnalysisKind::DescriptiveStats(DescriptiveSpec::default())).expect("analysis");
    let mut rs = ResultSheet::new(analysis).expect("result");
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

    let archive = dir.path().join("failed_result.curvebook");
    save_project_file(&archive, &doc).expect("save archive");
    let archive_str = archive.display().to_string();

    let out_csv = dir.path().join("stale_export.csv");
    let out_csv_str = out_csv.display().to_string();
    let res_csv = run_cli_output(&["convert", &archive_str, &out_csv_str, "--sheet", "res_fail"]);
    assert!(!res_csv.status.success(), "CLI convert CSV must refuse Failed ResultSheet");
    assert!(!out_csv.exists(), "refused convert CSV must not create output file");

    let out_tsv = dir.path().join("stale_export.tsv");
    let out_tsv_str = out_tsv.display().to_string();
    let res_tsv = run_cli_output(&["export", &archive_str, &out_tsv_str, "--format", "tsv", "--sheet", "res_fail"]);
    assert!(!res_tsv.status.success(), "CLI export TSV must refuse Failed ResultSheet");
    assert!(!out_tsv.exists(), "refused export TSV must not create output file");
}

/// R0.36: `convert` prints each figure warning exactly once in text mode.
#[test]
fn r0_36_convert_prints_figure_warning_once() {
    use curvebook_doc::{EmbeddedTableStyle, GraphAnnotation, GraphSheet, RectPt, SheetId};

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

    // Dirty result whose analysis cannot be recalculated (missing source sheet).
    let spec = AnalysisSpec::new("res-bad", "missing-data", AnalysisKind::DescriptiveStats(DescriptiveSpec::default())).expect("spec");
    let mut res = ResultSheet::new(spec).expect("result");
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
    let archive = dir.path().join("warn.curvebook");
    save_project_file(&archive, &doc).expect("save");
    let archive_str = archive.display().to_string();

    let svg = dir.path().join("out.svg");
    let out = run_cli_output(&["convert", &archive_str, &svg.display().to_string(), "--sheet", "graph-1"]);
    assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
    let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
    assert_eq!(stderr.matches("failed_embedded_result_table").count(), 1, "figure warning must print once: {stderr}");
}
