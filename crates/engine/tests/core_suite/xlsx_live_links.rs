//! End-to-end engine & DAG integration tests for live external `.xlsx` linking,
//! fail-closed uncached-formula guards, relative-path portability, split-root confinement,
//! `table.relinkSource`, and basename-only `InfoSheet` source provenance.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::fs;
use std::path::Path;

use crate::prelude::*;
use curvebook_doc::{ConstantValue, LinkSource, TableArchetype, XlsxLinkTarget};
use curvebook_format::zip::ZipWriter;

fn build_qpcr_xlsx(table_name: &str, rows: &[(&str, f64, f64, f64)], uncached_first_treated: bool) -> Vec<u8> {
    let mut rows_xml = String::from(
        r#"<row r="1"><c r="A1" t="inlineStr"><is><t>qPCR Run 3</t></is></c></row>
<row r="2">
  <c r="B2" t="inlineStr"><is><t>Sample</t></is></c>
  <c r="C2" t="inlineStr"><is><t>Control</t></is></c>
  <c r="D2" t="inlineStr"><is><t>DrugA</t></is></c>
  <c r="E2" t="inlineStr"><is><t>DrugB</t></is></c>
</row>"#,
    );
    for (idx, (sample, ctrl, a, b)) in rows.iter().enumerate() {
        let r = idx + 3;
        let drug_a_cell = if idx == 0 && uncached_first_treated {
            format!(r#"<c r="D{r}"><f>C{r}+2.0</f></c>"#)
        } else {
            format!(r#"<c r="D{r}"><f>C{r}+2.0</f><v>{a}</v></c>"#)
        };
        rows_xml.push_str(&format!(
            r#"<row r="{r}">
  <c r="B{r}" t="inlineStr"><is><t>{sample}</t></is></c>
  <c r="C{r}"><v>{ctrl}</v></c>
  {drug_a_cell}
  <c r="E{r}"><f>C{r}+5.0</f><v>{b}</v></c>
</row>"#
        ));
    }
    let last_row = rows.len() + 2;
    let table_ref = format!("B2:E{last_row}");

    let rels = r#"<?xml version="1.0" encoding="UTF-8"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
  <Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="xl/workbook.xml"/>
</Relationships>"#;
    let wb = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">
  <sheets><sheet name="dCt" sheetId="1" r:id="rId1"/></sheets>
  <definedNames><definedName name="dCt_Named">dCt!$B$2:$E${last_row}</definedName></definedNames>
</workbook>"#
    );
    let wb_rels = r#"<?xml version="1.0" encoding="UTF-8"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
  <Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/>
</Relationships>"#;
    let sheet1 = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">
  <sheetData>{rows_xml}</sheetData>
  <tableParts count="1"><tablePart r:id="rIdT1"/></tableParts>
</worksheet>"#
    );
    let sheet1_rels = r#"<?xml version="1.0" encoding="UTF-8"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
  <Relationship Id="rIdT1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/table" Target="../tables/table1.xml"/>
</Relationships>"#;
    let table1 = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<table xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" id="1" name="{table_name}" displayName="{table_name}" ref="{table_ref}" headerRowCount="1">
  <tableColumns count="4">
    <tableColumn id="1" name="Sample"/>
    <tableColumn id="2" name="Control"/>
    <tableColumn id="3" name="DrugA"/>
    <tableColumn id="4" name="DrugB"/>
  </tableColumns>
</table>"#
    );

    let mut zw = ZipWriter::new();
    for (name, content) in [
        ("_rels/.rels", rels),
        ("xl/workbook.xml", wb.as_str()),
        ("xl/_rels/workbook.xml.rels", wb_rels),
        ("xl/worksheets/sheet1.xml", sheet1.as_str()),
        ("xl/worksheets/_rels/sheet1.xml.rels", sheet1_rels),
        ("xl/tables/table1.xml", table1.as_str()),
    ] {
        zw.add_file(name, content.as_bytes().to_vec()).unwrap();
    }
    zw.finish().unwrap()
}

fn write_bytes(path: &Path, bytes: &[u8]) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(path, bytes).unwrap();
}

#[test]
fn qpcr_live_xlsx_table_grows_recalculates_anova_graph_and_records_basename_provenance() {
    let ws = TempWorkspace::new("qpcr-live-xlsx");
    let xlsx_path = ws.workdir.join("qpcr_run3.xlsx");
    let initial_rows = [("R1", 1.0, 3.1, 6.2), ("R2", 1.2, 3.3, 6.5), ("R3", 1.1, 3.2, 6.4)];
    write_bytes(&xlsx_path, &build_qpcr_xlsx("dCt_Summary", &initial_rows, false));

    let mut session =
        Session::from_document(ProjectDocument::new("qPCR Live").unwrap()).with_path_policy(ExternalPathPolicy::workdir(&ws.workdir).unwrap());

    // 1. Read-only `list_targets: true` enumerates workbook targets without mutating document.
    let list_out =
        session.execute("table.importXlsx", json!({ "path": xlsx_path.display().to_string(), "list_targets": true })).expect("list_targets");
    assert!(!list_out.mutated);
    assert_eq!(list_out.payload["tables"][0]["name"], json!("dCt_Summary"));
    assert_eq!(list_out.payload["defined_names"][0]["name"], json!("dCt_Named"));

    // 2. Import Excel Table with `link: true` (defaults `record_source_constants` to true).
    let imp = session
        .execute(
            "table.importXlsx",
            json!({
                "path": xlsx_path.display().to_string(),
                "title": "qPCR dCt",
                "archetype": "Column",
                "table_name": "dCt_Summary",
                "has_row_titles": true,
                "link": true
            }),
        )
        .expect("linked xlsx import");
    assert!(imp.mutated);
    assert_eq!(imp.payload["linked"], json!(true));
    let ds_id_str = imp.payload["imported_sheet_ids"][0].as_str().expect("imported sheet_id").to_owned();
    let ds_id = SheetId::new(&ds_id_str);

    // Verify paired InfoSheet has basename-only `Source File` and `Source Location` constants.
    let info_id = session.document().paired_info_sheet_id(&ds_id).expect("paired info sheet").clone();
    let info = session.document().info_sheet(&info_id).unwrap();
    let src_file = info.get_constant("Source File").expect("Source File constant");
    assert_eq!(src_file.value, ConstantValue::Text(String::from("qpcr_run3.xlsx")));
    assert!(!src_file.value.display_text().contains('/'), "Source File must be basename-only");
    let src_loc = info.get_constant("Source Location").expect("Source Location constant");
    assert!(src_loc.value.display_text().contains("dCt_Summary"), "unexpected Source Location: {:?}", src_loc.value);
    let initial_notes = info.notes_markdown.clone();

    // 3. Create One-Way ANOVA + Graph downstream of `ds_id`.
    let anova_out = session
        .execute(
            "analysis.run",
            json!({
                "sheet_id": "res-anova",
                "source_sheet_id": ds_id_str,
                "kind": serde_json::to_value(curvebook_doc::AnalysisKind::OneWayAnova(curvebook_doc::OneWayAnovaSpec::default())).unwrap()
            }),
        )
        .expect("create ANOVA");
    let _ = anova_out;
    session
        .execute(
            "graph.create",
            json!({
                "sheet_id": "gr-qpcr",
                "title": "dCt by Treatment",
                "data_sheet_id": ds_id_str
            }),
        )
        .expect("create graph");

    let w_before = session.document().result_sheet(&SheetId::new("res-anova")).unwrap().lookup_scalar("Welch W", None).expect("Welch W before");
    let ds_before = session.document().data_sheet(&ds_id).unwrap();
    assert_eq!(ds_before.archetype.row_count(), 3);

    // 4. Edit `.xlsx` on disk: grow table from 3 -> 5 rows and shift DrugA values substantially.
    let updated_rows = [("R1", 1.0, 9.5, 6.2), ("R2", 1.2, 9.8, 6.5), ("R3", 1.1, 9.6, 6.4), ("R4", 1.3, 9.7, 6.6), ("R5", 1.15, 9.9, 6.3)];
    write_bytes(&xlsx_path, &build_qpcr_xlsx("dCt_Summary", &updated_rows, false));

    let recalc = session.execute("project.recalculate", json!({ "include_external_links": true })).expect("recalculate");
    assert!(recalc.mutated);
    let deltas = recalc.payload["link_deltas"].as_array().expect("link_deltas array");
    assert_eq!(deltas.len(), 1);
    assert_eq!(deltas[0]["rows_before"], json!(3));
    assert_eq!(deltas[0]["rows_after"], json!(5));

    let ds_after = session.document().data_sheet(&ds_id).unwrap();
    assert_eq!(ds_after.archetype.row_count(), 5);
    assert_eq!(ds_after.archetype.data_cell(CellCoord::new(0, 1, 0)).map(|c| &c.value), Some(&CellValue::Number(9.5)));
    assert_eq!(ds_after.archetype.data_cell(CellCoord::new(4, 1, 0)).map(|c| &c.value), Some(&CellValue::Number(9.9)));
    if let TableArchetype::Column(col) = &ds_after.archetype {
        assert_eq!(col.row_titles.get(4).map(String::as_str), Some("R5"));
    }

    let w_after = session.document().result_sheet(&SheetId::new("res-anova")).unwrap().lookup_scalar("Welch W", None).expect("Welch W after");
    assert!((w_after - w_before).abs() > 1e-6, "ANOVA Welch W should update after live Excel refresh (before={w_before}, after={w_after})");

    // Notes markdown must NOT be spammed on refresh, while Source Location reflects new range.
    let info_after = session.document().info_sheet(&info_id).unwrap();
    assert_eq!(info_after.notes_markdown, initial_notes);
    assert!(info_after.get_constant("Source Location").unwrap().value.display_text().contains("B2:E7"));
}

#[test]
fn reopened_xlsx_link_requires_authorization_and_supports_relative_folder_relocation() {
    let ws = TempWorkspace::new("xlsx-reopen-reloc");
    let orig_dir = ws.workdir.join("exp_original");
    let moved_dir = ws.workdir.join("exp_moved");
    let orig_xlsx = orig_dir.join("plate_data.xlsx");
    let orig_proj = orig_dir.join("study.curvebook");

    write_bytes(&orig_xlsx, &build_qpcr_xlsx("dCt_Summary", &[("R1", 1.0, 3.0, 6.0), ("R2", 1.2, 3.2, 6.2)], false));

    let policy = ExternalPathPolicy::workdir(&ws.workdir).unwrap();
    let mut s1 = Session::from_document(ProjectDocument::new("Portable Study").unwrap()).with_path_policy(policy.clone());
    let imp = s1
        .execute(
            "table.importXlsx",
            json!({
                "path": orig_xlsx.display().to_string(),
                "archetype": "Column",
                "table_name": "dCt_Summary",
                "has_row_titles": true,
                "link": true
            }),
        )
        .expect("import linked xlsx");
    let ds_id = SheetId::new(imp.payload["imported_sheet_ids"][0].as_str().unwrap());
    s1.execute("project.save", json!({ "path": orig_proj.display().to_string() })).expect("save project");

    // Verify `relative_path` was computed on save.
    let saved_region = &s1.document().data_sheet(&ds_id).unwrap().linked_regions[0];
    assert_eq!(saved_region.spec.source.external_relative_path(), Some("plate_data.xlsx"));

    // Move BOTH `.curvebook` and `.xlsx` into `exp_moved/`, update the moved `.xlsx`, and remove original `.xlsx`.
    fs::create_dir_all(&moved_dir).unwrap();
    let moved_proj = moved_dir.join("study.curvebook");
    let moved_xlsx = moved_dir.join("plate_data.xlsx");
    fs::copy(&orig_proj, &moved_proj).unwrap();
    write_bytes(&moved_xlsx, &build_qpcr_xlsx("dCt_Summary", &[("R1", 10.0, 20.0, 30.0), ("R2", 11.0, 21.0, 31.0)], false));
    fs::remove_file(&orig_xlsx).unwrap();

    // Reopen in a fresh session: cached values render immediately, unauthorized refresh retains cached values + warns.
    let mut s2 = Session::new().with_path_policy(policy);
    s2.execute("project.open", json!({ "path": moved_proj.display().to_string() })).expect("reopen moved project");
    assert_eq!(
        s2.document().data_sheet(&ds_id).unwrap().archetype.data_cell(CellCoord::new(0, 0, 0)).map(|c| &c.value),
        Some(&CellValue::Number(1.0)),
        "cached cell value should be preserved on reopen"
    );

    let unauth = s2.execute("project.recalculate", json!({ "include_external_links": true })).expect("unauth recalc");
    assert!(
        unauth.warnings.iter().any(|w| w.to_ascii_lowercase().contains("authorized") || w.to_ascii_lowercase().contains("approval")),
        "expected authorization warning, got {:?}",
        unauth.warnings
    );
    assert_eq!(
        s2.document().data_sheet(&ds_id).unwrap().archetype.data_cell(CellCoord::new(0, 0, 0)).map(|c| &c.value),
        Some(&CellValue::Number(1.0)),
        "unauthorized refresh must not overwrite cached cells"
    );

    // Authorize the moved `.xlsx` path -> relative_path fallback resolves seamlessly!
    let auth = s2
        .execute(
            "project.recalculate",
            json!({
                "include_external_links": true,
                "authorized_external_paths": [moved_xlsx.display().to_string()]
            }),
        )
        .expect("authorized recalc");
    assert!(auth.mutated);
    assert_eq!(
        s2.document().data_sheet(&ds_id).unwrap().archetype.data_cell(CellCoord::new(0, 0, 0)).map(|c| &c.value),
        Some(&CellValue::Number(10.0)),
        "relative-path fallback should read updated moved workbook once authorized"
    );
}

#[test]
fn uncached_excel_formulas_fail_closed_and_retain_cached_cells() {
    let ws = TempWorkspace::new("xlsx-uncached-formulas");
    let xlsx_path = ws.workdir.join("formulas.xlsx");
    write_bytes(&xlsx_path, &build_qpcr_xlsx("dCt_Summary", &[("R1", 1.0, 3.5, 6.0), ("R2", 2.0, 4.5, 7.0)], false));

    let mut session =
        Session::from_document(ProjectDocument::new("Formula Guard").unwrap()).with_path_policy(ExternalPathPolicy::workdir(&ws.workdir).unwrap());

    // Initial link succeeds with cached formula values.
    let imp = session
        .execute(
            "table.importXlsx",
            json!({
                "path": xlsx_path.display().to_string(),
                "archetype": "Column",
                "table_name": "dCt_Summary",
                "has_row_titles": true,
                "link": true
            }),
        )
        .expect("initial cached import");
    let ds_id = SheetId::new(imp.payload["imported_sheet_ids"][0].as_str().unwrap());

    // Overwrite workbook with an uncached formula cell (missing `<v>`).
    write_bytes(&xlsx_path, &build_qpcr_xlsx("dCt_Summary", &[("R1", 1.0, 99.0, 6.0), ("R2", 2.0, 4.5, 7.0)], true));

    // Refresh MUST fail-closed: keep cached 3.5, mark [Stale], and emit UncachedExcelFormulas warning.
    let out = session.execute("project.recalculate", json!({ "include_external_links": true })).expect("recalc fails closed");
    assert!(out.warnings.iter().any(|w| w.contains("uncached formula")), "expected uncached formula warning, got {:?}", out.warnings);
    let ds = session.document().data_sheet(&ds_id).unwrap();
    assert_eq!(
        ds.archetype.data_cell(CellCoord::new(0, 1, 0)).map(|c| &c.value),
        Some(&CellValue::Number(3.5)),
        "cached cell value must be retained when workbook has uncached formulas"
    );
    assert!(ds.linked_regions[0].provenance_summary.starts_with("[Stale] "));

    // Also verify starting a brand-new live link against an uncached workbook is rejected up front.
    let err = session
        .execute(
            "table.importXlsx",
            json!({
                "path": xlsx_path.display().to_string(),
                "archetype": "Column",
                "table_name": "dCt_Summary",
                "has_row_titles": true,
                "link": true
            }),
        )
        .expect_err("initial live link with uncached formulas must error");
    assert_eq!(err.code, ErrorCode::BadInput);
}

#[test]
fn missing_file_missing_table_expansion_conflict_and_relink_recovery() {
    let ws = TempWorkspace::new("xlsx-relink-and-conflicts");
    let orig_xlsx = ws.workdir.join("v1.xlsx");
    let new_xlsx = ws.workdir.join("v2_renamed.xlsx");
    write_bytes(&orig_xlsx, &build_qpcr_xlsx("dCt_Summary", &[("R1", 1.0, 3.0, 6.0), ("R2", 2.0, 4.0, 7.0)], false));

    let mut session =
        Session::from_document(ProjectDocument::new("Relink Study").unwrap()).with_path_policy(ExternalPathPolicy::workdir(&ws.workdir).unwrap());
    let imp = session
        .execute(
            "table.importXlsx",
            json!({
                "path": orig_xlsx.display().to_string(),
                "archetype": "Column",
                "table_name": "dCt_Summary",
                "has_row_titles": true,
                "link": true
            }),
        )
        .expect("import linked xlsx");
    let ds_id_str = imp.payload["imported_sheet_ids"][0].as_str().unwrap().to_owned();
    let ds_id = SheetId::new(&ds_id_str);
    let region_id = session.document().data_sheet(&ds_id).unwrap().linked_regions[0].id.clone();

    // 1. Expansion conflict: add row 2 and place user data at row 2 col 0 right below the 2-row linked region, then grow table to 3 rows.
    session.execute("table.insertRows", json!({ "sheet_id": ds_id_str, "at_row": 2, "count": 1 })).expect("add row 2");
    session
        .execute("table.setCells", json!({ "sheet_id": ds_id_str, "edits": [{ "row": 2, "col": 0, "value": 777.0 }] }))
        .expect("seed neighbor cell");
    write_bytes(&orig_xlsx, &build_qpcr_xlsx("dCt_Summary", &[("R1", 1.0, 3.0, 6.0), ("R2", 2.0, 4.0, 7.0), ("R3", 3.0, 5.0, 8.0)], false));
    let conflict_out = session.execute("project.recalculate", json!({ "include_external_links": true })).expect("recalc conflict");
    assert!(
        conflict_out.warnings.iter().any(|w| w.to_ascii_lowercase().contains("conflict") || w.to_ascii_lowercase().contains("populated")),
        "expected expansion conflict warning, got {:?}",
        conflict_out.warnings
    );
    assert_eq!(
        session.document().data_sheet(&ds_id).unwrap().archetype.data_cell(CellCoord::new(2, 0, 0)).map(|c| &c.value),
        Some(&CellValue::Number(777.0)),
        "user cell must never be overwritten on expansion conflict"
    );
    // Clear the conflicting cell so subsequent relink tests proceed cleanly.
    session.execute("table.clearCells", json!({ "sheet_id": ds_id_str, "cells": [{ "row": 2, "col": 0 }] })).expect("clear conflict cell");

    // 2. Rename table inside `orig_xlsx` -> TargetNotFound retains cached values and warns.
    write_bytes(&orig_xlsx, &build_qpcr_xlsx("RenamedTable", &[("R1", 5.0, 8.0, 11.0), ("R2", 6.0, 9.0, 12.0)], false));
    let missing_tbl = session.execute("project.recalculate", json!({ "include_external_links": true })).expect("target not found");
    assert!(
        missing_tbl.warnings.iter().any(|w| w.contains("dCt_Summary") || w.to_ascii_lowercase().contains("target")),
        "expected target-not-found warning, got {:?}",
        missing_tbl.warnings
    );

    // 3. Delete `orig_xlsx` and place new workbook at `new_xlsx` with table `RenamedTable` -> recover via `table.relinkSource`.
    fs::remove_file(&orig_xlsx).unwrap();
    write_bytes(&new_xlsx, &build_qpcr_xlsx("RenamedTable", &[("R1", 15.0, 25.0, 35.0), ("R2", 16.0, 26.0, 36.0)], false));

    let relink = session
        .execute(
            "table.relinkSource",
            json!({
                "sheet_id": ds_id_str,
                "region_id": region_id,
                "path": new_xlsx.display().to_string(),
                "xlsx_target": { "kind": "table", "table_name": "RenamedTable", "include_totals_row": false }
            }),
        )
        .expect("relink external xlsx");
    assert!(relink.mutated);

    let ds = session.document().data_sheet(&ds_id).unwrap();
    assert_eq!(ds.archetype.data_cell(CellCoord::new(0, 0, 0)).map(|c| &c.value), Some(&CellValue::Number(15.0)));
    assert!(matches!(
        &ds.linked_regions[0].spec.source,
        LinkSource::ExternalXlsx { target: XlsxLinkTarget::Table { table_name, .. }, .. } if table_name == "RenamedTable"
    ));

    let info_id = session.document().paired_info_sheet_id(&ds_id).unwrap();
    let info = session.document().info_sheet(info_id).unwrap();
    assert_eq!(info.get_constant("Source File").unwrap().value, ConstantValue::Text(String::from("v2_renamed.xlsx")));
}

#[test]
fn split_root_policy_blocks_reading_xlsx_from_write_only_root() {
    let ws = TempWorkspace::new("xlsx-split-roots");
    let read_root = ws.workdir.join("read_only");
    let write_root = ws.workdir.join("write_only");
    fs::create_dir_all(&read_root).unwrap();
    fs::create_dir_all(&write_root).unwrap();

    let allowed_xlsx = read_root.join("allowed.xlsx");
    let blocked_xlsx = write_root.join("write_only_secret.xlsx");
    let bytes = build_qpcr_xlsx("dCt_Summary", &[("R1", 1.0, 3.0, 6.0)], false);
    write_bytes(&allowed_xlsx, &bytes);
    write_bytes(&blocked_xlsx, &bytes);

    let policy = ExternalPathPolicy::split_roots(&[read_root], &[write_root]).unwrap();
    let mut session = Session::from_document(ProjectDocument::new("Split Root XLSX").unwrap()).with_path_policy(policy);

    // Reading from write-only root must fail with PathEscape for `table.importXlsx`.
    let imp_err = session
        .execute("table.importXlsx", json!({ "path": blocked_xlsx.display().to_string(), "table_name": "dCt_Summary", "link": true }))
        .expect_err("write-only root must not be readable");
    assert_eq!(imp_err.code, ErrorCode::PathEscape);

    // Import from allowed read root succeeds.
    let imp = session
        .execute(
            "table.importXlsx",
            json!({
                "path": allowed_xlsx.display().to_string(),
                "archetype": "Column",
                "table_name": "dCt_Summary",
                "has_row_titles": true,
                "link": true
            }),
        )
        .expect("allowed read root import");
    let ds_id_str = imp.payload["imported_sheet_ids"][0].as_str().unwrap().to_owned();
    let region_id = session.document().data_sheet(&SheetId::new(&ds_id_str)).unwrap().linked_regions[0].id.clone();

    // `table.pasteLink` targeting write-only root must fail with PathEscape.
    let paste_err = session
        .execute(
            "table.pasteLink",
            json!({
                "target_sheet_id": ds_id_str,
                "source_path": blocked_xlsx.display().to_string(),
                "xlsx_table_name": "dCt_Summary"
            }),
        )
        .expect_err("pasteLink from write-only root must fail");
    assert_eq!(paste_err.code, ErrorCode::PathEscape);

    // `table.relinkSource` targeting write-only root must fail with PathEscape and leave link intact.
    let relink_err = session
        .execute(
            "table.relinkSource",
            json!({
                "sheet_id": ds_id_str,
                "region_id": region_id,
                "path": blocked_xlsx.display().to_string()
            }),
        )
        .expect_err("relinkSource from write-only root must fail");
    assert_eq!(relink_err.code, ErrorCode::PathEscape);
}

#[test]
fn duplicate_sheet_and_relink_preserve_legacy_unverified_link_typed_cells() {
    use curvebook_doc::{
        Cell, CellCoord, ColumnDesignHint, ColumnTable, DataSheet, ImportFilterSpec, ImportLinkSpec, ImportPlacementSpec, InternalLinkKind,
        LegacyLinkRef, LinkSource, LinkedDataRegion, PlacementMode, SheetCellRange, TableArchetype,
    };

    // 1. `sheet.duplicate` copies `legacy_unverified_links` so manually typed cells inside the
    //    legacy link bounding box survive recalculation on the duplicate.
    let mut doc = ProjectDocument::new("Legacy Dup").unwrap();
    let mut src =
        DataSheet::new("src", "Source", TableArchetype::Column(ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, 2).unwrap())).unwrap();
    src.set_cell(CellCoord::new(0, 0, 0), Cell::number(10.0)).unwrap();
    src.set_cell(CellCoord::new(1, 0, 0), Cell::number(20.0)).unwrap();
    doc.add_data_sheet(src).unwrap();

    let mut dst =
        DataSheet::new("dst", "Dest", TableArchetype::Column(ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, 3).unwrap())).unwrap();
    dst.set_cell(CellCoord::new(0, 0, 0), Cell::number(10.0)).unwrap();
    dst.set_cell(CellCoord::new(1, 0, 0), Cell::number(20.0)).unwrap();
    dst.set_cell(CellCoord::new(2, 0, 0), Cell::number(999.0)).unwrap();
    let region = LinkedDataRegion::new(
        "lnk-legacy",
        ImportLinkSpec {
            source: LinkSource::InternalSheet {
                sheet_id: SheetId::new("src"),
                kind: InternalLinkKind::DataSheet,
                tab_id: None,
                range: SheetCellRange::new(CellCoord::new(0, 0, 0), CellCoord::new(1, 0, 0)),
            },
            filter: ImportFilterSpec::default(),
            placement: ImportPlacementSpec { mode: PlacementMode::Overwrite, anchor: CellCoord::new(0, 0, 0), ..Default::default() },
        },
        SheetCellRange::new(CellCoord::new(0, 0, 0), CellCoord::new(2, 0, 0)),
        "legacy link",
        None,
    );
    dst.add_linked_region(region).unwrap();
    doc.add_data_sheet(dst).unwrap();
    doc.legacy_unverified_links.push(LegacyLinkRef { sheet_id: SheetId::new("dst"), region_id: String::from("lnk-legacy") });

    let mut session = Session::from_document(doc);
    let dup = session.execute("sheet.duplicate", json!({ "sheet_id": "dst", "new_sheet_id": "dst-copy" })).unwrap();
    assert_eq!(dup.payload["sheet_id"], "dst-copy");
    session.execute("project.recalculate", json!({})).unwrap();
    let copy_typed = session.document().data_sheet(&SheetId::new("dst-copy")).unwrap().cell(CellCoord::new(2, 0, 0)).unwrap();
    assert_eq!(copy_typed.active_number(), Some(999.0), "typed cell 999 in legacy link area must survive sheet.duplicate + recalc");

    // 2. `table.relinkSource` preserves unwritten typed cells in a legacy unverified external link area.
    let ws = TempWorkspace::new("legacy-relink-preserve");
    let csv_a = ws.workdir.join("a.csv");
    let csv_b = ws.workdir.join("b.csv");
    fs::write(&csv_a, "10\n20\n").unwrap();
    fs::write(&csv_b, "30\n40\n").unwrap();

    let mut ext_doc = ProjectDocument::new("Legacy Relink").unwrap();
    let mut ext_ds =
        DataSheet::new("ext", "Ext", TableArchetype::Column(ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, 3).unwrap())).unwrap();
    ext_ds.set_cell(CellCoord::new(0, 0, 0), Cell::number(10.0)).unwrap();
    ext_ds.set_cell(CellCoord::new(1, 0, 0), Cell::number(20.0)).unwrap();
    ext_ds.set_cell(CellCoord::new(2, 0, 0), Cell::number(999.0)).unwrap();
    let ext_region = LinkedDataRegion::new(
        "lnk-ext-legacy",
        ImportLinkSpec {
            source: LinkSource::ExternalDelimitedFile {
                path: csv_a.display().to_string(),
                relative_path: None,
                delimiter: ',',
                decimal_separator: '.',
            },
            filter: ImportFilterSpec::default(),
            placement: ImportPlacementSpec { mode: PlacementMode::Overwrite, anchor: CellCoord::new(0, 0, 0), ..Default::default() },
        },
        SheetCellRange::new(CellCoord::new(0, 0, 0), CellCoord::new(2, 0, 0)),
        "legacy ext link",
        None,
    );
    ext_ds.add_linked_region(ext_region).unwrap();
    ext_doc.add_data_sheet(ext_ds).unwrap();
    ext_doc.legacy_unverified_links.push(LegacyLinkRef { sheet_id: SheetId::new("ext"), region_id: String::from("lnk-ext-legacy") });

    let mut ext_session = Session::from_document(ext_doc);
    let relink_out = ext_session
        .execute("table.relinkSource", json!({ "sheet_id": "ext", "region_id": "lnk-ext-legacy", "path": csv_b.display().to_string() }))
        .unwrap();
    assert!(
        relink_out.warnings.iter().any(|w| w.contains("preserved 1 cell")),
        "relinkSource must warn when preserving unwritten legacy cells; got {:?}",
        relink_out.warnings
    );
    let relinked = ext_session.document().data_sheet(&SheetId::new("ext")).unwrap();
    assert_eq!(relinked.cell(CellCoord::new(0, 0, 0)).unwrap().active_number(), Some(30.0));
    assert_eq!(relinked.cell(CellCoord::new(1, 0, 0)).unwrap().active_number(), Some(40.0));
    assert_eq!(relinked.cell(CellCoord::new(2, 0, 0)).unwrap().active_number(), Some(999.0), "typed cell 999 must survive table.relinkSource");
    assert!(ext_session.document().legacy_unverified_links.is_empty(), "legacy marker should be cleared once relink verifies footprint");
}
