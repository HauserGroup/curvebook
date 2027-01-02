//! External `.xlsx` / `.csv` live-link refresh parity, unchanged-link no-op invariant,
//! unreadable/locked-link isolation, and `{{file:...}}` / `HookSource::FileConstant` reactivity.

use std::fs;

use super::{assert_matches_fresh_recalc, link_info_to_sheet, scene_texts, session_with_info};
use crate::prelude::*;
use curvebook_chart::compile_graph;
use curvebook_format::zip::ZipWriter;

type Rows<'a> = &'a [&'a [&'a str]];

fn build_xlsx_bytes(sheets: &[(&str, Rows<'_>)], table: Option<(usize, &str)>) -> Vec<u8> {
    const MAIN: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
    const REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
    const PKG: &str = "http://schemas.openxmlformats.org/package/2006/relationships";
    let mut zw = ZipWriter::new();
    let mut add = |name: &str, xml: String| zw.add_file(name, xml.into_bytes()).unwrap();
    add(
        "_rels/.rels",
        format!(r#"<Relationships xmlns="{PKG}"><Relationship Id="rId1" Type="{REL}/officeDocument" Target="xl/workbook.xml"/></Relationships>"#),
    );
    let (mut sheet_tags, mut sheet_rels) = (String::new(), String::new());
    for (i, (name, rows)) in sheets.iter().enumerate() {
        let id = i + 1;
        sheet_tags.push_str(&format!(r#"<sheet name="{name}" sheetId="{id}" r:id="rId{id}"/>"#));
        sheet_rels.push_str(&format!(r#"<Relationship Id="rId{id}" Type="{REL}/worksheet" Target="worksheets/sheet{id}.xml"/>"#));
        let mut body = String::new();
        for (r, row) in rows.iter().enumerate() {
            body.push_str(&format!(r#"<row r="{}">"#, r + 1));
            for (c, value) in row.iter().enumerate() {
                if value.is_empty() {
                    continue;
                }
                let at = format!("{}{}", (b'A' + u8::try_from(c).unwrap()) as char, r + 1);
                body.push_str(&if value.parse::<f64>().is_ok() {
                    format!(r#"<c r="{at}"><v>{value}</v></c>"#)
                } else {
                    format!(r#"<c r="{at}" t="inlineStr"><is><t>{value}</t></is></c>"#)
                });
            }
            body.push_str("</row>");
        }
        let part = if i == 0 && table.is_some() { r#"<tableParts count="1"><tablePart r:id="rIdT"/></tableParts>"# } else { "" };
        add(
            &format!("xl/worksheets/sheet{id}.xml"),
            format!(r#"<worksheet xmlns="{MAIN}" xmlns:r="{REL}"><sheetData>{body}</sheetData>{part}</worksheet>"#),
        );
    }
    add("xl/workbook.xml", format!(r#"<workbook xmlns="{MAIN}" xmlns:r="{REL}"><sheets>{sheet_tags}</sheets></workbook>"#));
    add("xl/_rels/workbook.xml.rels", format!(r#"<Relationships xmlns="{PKG}">{sheet_rels}</Relationships>"#));
    if let Some((header, range)) = table {
        add(
            "xl/worksheets/_rels/sheet1.xml.rels",
            format!(r#"<Relationships xmlns="{PKG}"><Relationship Id="rIdT" Type="{REL}/table" Target="../tables/table1.xml"/></Relationships>"#),
        );
        add(
            "xl/tables/table1.xml",
            format!(r#"<table xmlns="{MAIN}" id="1" name="Tbl" displayName="Tbl" ref="{range}" headerRowCount="{header}"/>"#),
        );
    }
    zw.finish().unwrap()
}

#[test]
fn fresh_recalc_xlsx_unchanged_refresh_is_noop_across_archetypes() {
    // Covers CB-1429 (X/time shifted into Y on refresh across archetypes).
    let plain: Rows<'_> = &[&["A", "B", "C"], &["1", "10", "100"], &["2", "20", "200"], &["3", "30", "300"]];
    for kind in ["Xy", "Column", "Grouped", "Contingency", "Survival", "PartsOfWhole", "MultipleVariables", "Nested"] {
        let ws = TempWorkspace::new(&format!("fr-noop-{kind}"));
        let path = ws.workdir.join("book.xlsx");
        fs::write(&path, build_xlsx_bytes(&[("S", plain)], None)).unwrap();
        let mut s = Session::new().with_path_policy(ExternalPathPolicy::workdir(&ws.workdir).unwrap());
        let out = ok_cmd(&mut s, "table.importXlsx", json!({ "path": path.display().to_string(), "link": true, "archetype": kind }));
        let sid = SheetId::new(out.payload["imported_sheet_ids"][0].as_str().unwrap());
        let before = s.document().data_sheet(&sid).unwrap().archetype.clone();
        let ref_out = ok_cmd(&mut s, "project.recalculate", json!({ "include_external_links": true }));
        assert_eq!(s.document().data_sheet(&sid).unwrap().archetype, before, "unchanged {kind} link mutated on refresh");
        assert!(ref_out.warnings.is_empty(), "unchanged {kind} link emitted warnings: {:?}", ref_out.warnings);
    }
}

#[test]
fn fresh_recalc_xlsx_headerless_table_and_header_rows_zero_noop() {
    // Covers CB-1430 (headerRowCount="0") and CB-1533 (header_rows: 0).
    let plain: Rows<'_> = &[&["A", "B", "C"], &["1", "10", "100"], &["2", "20", "200"], &["3", "30", "300"]];
    {
        let ws = TempWorkspace::new("fr-hdr0-tbl");
        let path = ws.workdir.join("book.xlsx");
        fs::write(&path, build_xlsx_bytes(&[("S", &plain[1..])], Some((0, "A1:C3")))).unwrap();
        let mut s = Session::new().with_path_policy(ExternalPathPolicy::workdir(&ws.workdir).unwrap());
        let out = ok_cmd(
            &mut s,
            "table.importXlsx",
            json!({ "path": path.display().to_string(), "link": true, "archetype": "Column", "table_name": "Tbl" }),
        );
        let sid = SheetId::new(out.payload["imported_sheet_ids"][0].as_str().unwrap());
        let before = s.document().data_sheet(&sid).unwrap().archetype.clone();
        ok_cmd(&mut s, "project.recalculate", json!({ "include_external_links": true }));
        assert_eq!(s.document().data_sheet(&sid).unwrap().archetype, before, "headerRowCount=0 link drifted on refresh");
    }
    {
        let ws = TempWorkspace::new("fr-hdr-rows-0");
        let path = ws.workdir.join("book.xlsx");
        fs::write(&path, build_xlsx_bytes(&[("S", &plain[1..])], None)).unwrap();
        let mut s = Session::new().with_path_policy(ExternalPathPolicy::workdir(&ws.workdir).unwrap());
        let out =
            ok_cmd(&mut s, "table.importXlsx", json!({ "path": path.display().to_string(), "link": true, "archetype": "Column", "header_rows": 0 }));
        let sid = SheetId::new(out.payload["imported_sheet_ids"][0].as_str().unwrap());
        let before = s.document().data_sheet(&sid).unwrap().archetype.clone();
        ok_cmd(&mut s, "project.recalculate", json!({ "include_external_links": true }));
        assert_eq!(s.document().data_sheet(&sid).unwrap().archetype, before, "header_rows=0 link drifted on refresh");
    }
}

#[test]
fn fresh_recalc_xlsx_row_match_with_row_titles_noop() {
    // Covers CB-1431 (row_match with has_row_titles: true empties table on refresh).
    let titled: Rows<'_> = &[&["Id", "Grp", "V"], &["r1", "x", "10"], &["r2", "y", "20"], &["r3", "x", "30"]];
    let ws = TempWorkspace::new("fr-row-match");
    let path = ws.workdir.join("book.xlsx");
    fs::write(&path, build_xlsx_bytes(&[("S", titled)], None)).unwrap();
    let mut s = Session::new().with_path_policy(ExternalPathPolicy::workdir(&ws.workdir).unwrap());
    let out = ok_cmd(
        &mut s,
        "table.importXlsx",
        json!({
            "path": path.display().to_string(),
            "link": true,
            "archetype": "Column",
            "has_row_titles": true,
            "row_match": { "column": 1, "equals": "x" }
        }),
    );
    let sid = SheetId::new(out.payload["imported_sheet_ids"][0].as_str().unwrap());
    let before = s.document().data_sheet(&sid).unwrap().archetype.clone();
    ok_cmd(&mut s, "project.recalculate", json!({ "include_external_links": true }));
    assert_eq!(s.document().data_sheet(&sid).unwrap().archetype, before, "row_match link drifted on refresh");
}

#[test]
fn fresh_recalc_xlsx_and_csv_link_mutation_propagates_and_isolates_unreadable() {
    // Covers CB-1440 (damaged .xlsx aborts recalc) and CB-1535 (unreadable/locked .csv aborts
    // sibling links), plus multi-hop external-link -> transform -> analysis -> graph propagation.
    let ws = TempWorkspace::new("fr-ext-links");
    let xlsx_good = ws.workdir.join("good.xlsx");
    let xlsx_bad = ws.workdir.join("bad.xlsx");
    let csv_good = ws.workdir.join("good.csv");
    let csv_bad = ws.workdir.join("bad.csv");

    fs::write(&xlsx_good, build_xlsx_bytes(&[("S", &[&["A", "B"], &["10", "20"], &["12", "22"], &["14", "24"]])], None)).unwrap();
    fs::write(&xlsx_bad, build_xlsx_bytes(&[("S", &[&["A"], &["1"], &["2"]])], None)).unwrap();
    fs::write(&csv_good, "5\n6\n7\n").unwrap();
    fs::write(&csv_bad, "1\n2\n3\n").unwrap();

    let mut s = Session::new().with_path_policy(ExternalPathPolicy::workdir(&ws.workdir).unwrap());
    let g_out = ok_cmd(&mut s, "table.importXlsx", json!({ "path": xlsx_good.display().to_string(), "link": true, "archetype": "Column" }));
    let good_xlsx_id = SheetId::new(g_out.payload["imported_sheet_ids"][0].as_str().unwrap());
    let b_out =
        ok_cmd(&mut s, "table.importXlsx", json!({ "path": xlsx_bad.display().to_string(), "link": true, "archetype": "Column", "merge": true }));
    let bad_xlsx_id = SheetId::new(b_out.payload["imported_sheet_ids"][0].as_str().unwrap());

    ok_cmd(&mut s, "sheet.createData", json!({ "sheet_id": "ds-csv-good", "kind": "Column", "rows": 3, "cols": 1 }));
    ok_cmd(&mut s, "sheet.createData", json!({ "sheet_id": "ds-csv-bad", "kind": "Column", "rows": 3, "cols": 1 }));
    ok_cmd(&mut s, "table.pasteLink", json!({ "target_sheet_id": "ds-csv-good", "source_path": csv_good.display().to_string() }));
    ok_cmd(&mut s, "table.pasteLink", json!({ "target_sheet_id": "ds-csv-bad", "source_path": csv_bad.display().to_string() }));

    ok_cmd(&mut s, "stats.run", json!({ "sheet_id": "res-xlsx", "source_sheet_id": good_xlsx_id.as_str(), "kind": "unpaired_t" }));
    ok_cmd(&mut s, "stats.run", json!({ "sheet_id": "res-csv", "source_sheet_id": "ds-csv-good", "kind": "descriptive" }));
    ok_cmd(&mut s, "graph.create", json!({ "sheet_id": "g-xlsx", "data_sheet_id": good_xlsx_id.as_str() }));

    // Corrupt bad.xlsx, lock bad.csv, update good.xlsx and good.csv.
    let bad_xlsx_before = s.document().data_sheet(&bad_xlsx_id).unwrap().archetype.clone();
    let bad_csv_before = s.document().data_sheet(&SheetId::new("ds-csv-bad")).unwrap().archetype.clone();
    fs::write(&xlsx_bad, b"NOT A ZIP").unwrap();
    fs::write(&xlsx_good, build_xlsx_bytes(&[("S", &[&["A", "B"], &["100", "200"], &["102", "202"], &["104", "204"]])], None)).unwrap();
    fs::write(&csv_good, "50\n60\n70\n").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&csv_bad, fs::Permissions::from_mode(0o000)).unwrap();
    }

    let ref_out = ok_cmd(&mut s, "project.recalculate", json!({ "include_external_links": true }));

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&csv_bad, fs::Permissions::from_mode(0o644));
    }

    assert!(ref_out.warnings.iter().any(|w| w.contains("bad.xlsx")), "damaged xlsx must warn: {:?}", ref_out.warnings);
    assert!(ref_out.warnings.iter().any(|w| w.contains("bad.csv")), "unreadable csv must warn: {:?}", ref_out.warnings);
    assert_eq!(s.document().data_sheet(&bad_xlsx_id).unwrap().archetype, bad_xlsx_before, "damaged xlsx must retain cached cells");
    assert_eq!(s.document().data_sheet(&SheetId::new("ds-csv-bad")).unwrap().archetype, bad_csv_before, "unreadable csv must retain cached cells");
    assert_eq!(
        s.document().data_sheet(&good_xlsx_id).unwrap().cell(CellCoord::new(0, 0, 0)).unwrap().active_number(),
        Some(100.0),
        "healthy xlsx sibling must refresh"
    );
    assert_eq!(
        s.document().data_sheet(&SheetId::new("ds-csv-good")).unwrap().cell(CellCoord::new(0, 0, 0)).unwrap().active_number(),
        Some(50.0),
        "healthy csv sibling must refresh"
    );
    assert!((rs(&s, "res-csv").lookup_scalar("Mean", Some(0)).unwrap() - 60.0).abs() < 1e-9);
    assert_matches_fresh_recalc(&s, "after partial external link refresh");
}

#[test]
fn fresh_recalc_file_and_info_hooks_resolve_and_update() {
    // Covers CB-1436 (`{{file:...}}` hooks unresolved) and reactive updates when project metadata
    // or sheet counts change (including `HookSource::FileConstant` in analyses).
    let mut s = session_with_info("info-1", "Meta");
    ok_cmd(&mut s, "info.setConstant", json!({ "sheet_id": "info-1", "name": "Lab", "value": "Hauser" }));
    ok_cmd(&mut s, "sheet.createData", json!({ "sheet_id": "ds-1", "title": "Primary", "kind": "Column", "rows": 3, "cols": 1 }));
    for r in 0..3 {
        ok_cmd(&mut s, "table.setCell", json!({ "sheet_id": "ds-1", "row": r, "col": 0, "value": (r + 1) as f64 * 10.0 }));
    }
    link_info_to_sheet(&mut s, "info-1", "ds-1");
    ok_cmd(&mut s, "graph.create", json!({ "sheet_id": "g-1", "title": "Figure 1", "data_sheet_id": "ds-1" }));
    ok_cmd(
        &mut s,
        "graph.addAnnotation",
        json!({
            "sheet_id": "g-1",
            "kind": "text_box",
            "x_pt": 10.0,
            "y_pt": 10.0,
            "width_pt": 220.0,
            "height_pt": 30.0,
            "text": "D={{file:data_sheets}} G={{file:graphs}} S={{file:sheet_name}} V={{file:version}} L={{info:Lab}}"
        }),
    );

    let scene1 = compile_graph(s.document().graph_sheet(&SheetId::new("g-1")).unwrap(), s.document()).unwrap();
    let texts1 = scene_texts(&scene1);
    let joined1 = texts1.join(" | ");
    assert!(!joined1.contains("{{file:"), "unresolved {{{{file:...}}}} hook in graph scene: {joined1}");
    assert!(!joined1.contains("{{info:"), "unresolved {{{{info:...}}}} hook in graph scene: {joined1}");
    assert!(joined1.contains("D=1") && joined1.contains("G=1") && joined1.contains("L=Hauser"), "unexpected resolved hook text: {joined1}");

    // Add a second data sheet and a second graph sheet -> {{file:data_sheets}} and {{file:graphs}} must update!
    ok_cmd(&mut s, "sheet.createData", json!({ "sheet_id": "ds-2", "kind": "Column", "rows": 2, "cols": 1 }));
    ok_cmd(&mut s, "graph.create", json!({ "sheet_id": "g-2", "data_sheet_id": "ds-2" }));
    let scene2 = compile_graph(s.document().graph_sheet(&SheetId::new("g-1")).unwrap(), s.document()).unwrap();
    let joined2 = scene_texts(&scene2).join(" | ");
    assert!(joined2.contains("D=2") && joined2.contains("G=2"), "file count hooks did not update: {joined2}");

    // Also test HookSource::FileConstant(DataSheetCount) inside Normalize -> must update when sheets are added/deleted!
    ok_cmd(
        &mut s,
        "transform.run",
        json!({
            "sheet_id": "res-file-hook",
            "source_sheet_id": "ds-1",
            "kind": "normalize",
            "zero_anchor": { "FixedValue": 0.0 },
            "hundred_anchor": { "Hooked": { "FileConstant": "data_sheet_count" } },
            "output_percent": true
        }),
    );
    assert_matches_fresh_recalc(&s, "HookSource::FileConstant initial");
    ok_cmd(&mut s, "sheet.createData", json!({ "sheet_id": "ds-3", "kind": "Column", "rows": 2, "cols": 1 }));
    assert_matches_fresh_recalc(&s, "HookSource::FileConstant after sheet.createData");
    ok_cmd(&mut s, "sheet.delete", json!({ "sheet_id": "ds-3" }));
    assert_matches_fresh_recalc(&s, "HookSource::FileConstant after sheet.delete (A->B->A)");

    // F6: Frozen FileConstant ResultSheet transitions to FrozenStale when sheet count changes.
    let snap_fc = rs(&s, "res-file-hook").clone();
    ok_cmd(&mut s, "sheet.freeze", json!({ "sheet_id": "res-file-hook" }));
    ok_cmd(&mut s, "sheet.createData", json!({ "sheet_id": "ds-4", "kind": "Column", "rows": 2, "cols": 1 }));
    let after_fc = rs(&s, "res-file-hook");
    assert_eq!(after_fc.status, ResultStatus::FrozenStale, "F6: frozen FileConstant result must become FrozenStale on sheet.createData");
    assert_eq!(after_fc.scalars, snap_fc.scalars, "F6: frozen FileConstant scalars must stay untouched");

    // F6 (template edge case): instantiating a template containing a FileConstant ResultSheet leaves it Dirty.
    let ws = TempWorkspace::new("fr-fc-tmpl");
    let tmpl_path = ws.workdir.join("fc.cbtemplate");
    let mut s_io = Session::from_document(s.document().clone()).with_path_policy(ExternalPathPolicy::workdir(&ws.workdir).unwrap());
    ok_cmd(&mut s_io, "project.saveTemplate", json!({ "path": tmpl_path.display().to_string() }));
    let mut s_inst = Session::new().with_path_policy(ExternalPathPolicy::workdir(&ws.workdir).unwrap());
    ok_cmd(&mut s_inst, "project.instantiateTemplate", json!({ "path": tmpl_path.display().to_string() }));
    assert_eq!(
        rs(&s_inst, "res-file-hook").status,
        ResultStatus::Dirty,
        "F6: template instantiation must leave FileConstant result Dirty, not prematurely Failed"
    );
}

#[test]
fn fresh_recalc_internal_link_exclude_predicate_updates_on_info_constant_edit() {
    // F12: internal LinkedDataRegion with `exclude_row_predicate` referencing a paired InfoSheet
    // constant must refresh when that InfoSheet constant changes even though source DataSheet is clean.
    let mut s = session_with_info("info-pred", "Pred");
    ok_cmd(&mut s, "info.setConstant", json!({ "sheet_id": "info-pred", "name": "Cutoff", "value": 15.0 }));
    ok_cmd(&mut s, "sheet.createData", json!({ "sheet_id": "ds-src", "kind": "Column", "rows": 3, "cols": 1 }));
    ok_cmd(&mut s, "table.setTitles", json!({ "sheet_id": "ds-src", "titles": ["Val"] }));
    for (r, v) in [10.0, 20.0, 30.0].into_iter().enumerate() {
        ok_cmd(&mut s, "table.setCell", json!({ "sheet_id": "ds-src", "row": r, "col": 0, "value": v }));
    }
    ok_cmd(&mut s, "sheet.createData", json!({ "sheet_id": "ds-dst", "kind": "Column", "rows": 3, "cols": 1 }));
    link_info_to_sheet(&mut s, "info-pred", "ds-dst");
    ok_cmd(
        &mut s,
        "table.pasteLink",
        json!({
            "target_sheet_id": "ds-dst",
            "source_sheet_id": "ds-src",
            "source_kind": "data",
            "filter": { "exclude_row_predicate": "col(0) > [Cutoff]" }
        }),
    );
    assert_matches_fresh_recalc(&s, "F12 initial predicate");
    ok_cmd(&mut s, "info.setConstant", json!({ "sheet_id": "info-pred", "name": "Cutoff", "value": 25.0 }));
    assert_matches_fresh_recalc(&s, "F12 after info.setConstant Cutoff=25");
}

#[test]
fn fresh_recalc_f14_unchanged_external_link_refresh_is_noop() {
    // F14: Refreshing an unchanged external link via `project.recalculate { include_external_links: true }`
    // short-circuits as a true no-op (refreshed_links == 0, mutated == false, no undo step),
    // while modifying the external file on disk refreshes it cleanly.
    let ws = TempDir::new("fresh-recalc-f14-noop");
    let csv_path = ws.child("data.csv");
    fs::write(&csv_path, "A,B\n10,20\n30,40\n").unwrap();

    let mut s = Session::new().with_path_policy(ExternalPathPolicy::workdir(&ws.path).unwrap());
    ok_cmd(&mut s, "sheet.createData", json!({ "sheet_id": "ds-csv", "kind": "Column", "rows": 2, "cols": 2 }));
    ok_cmd(
        &mut s,
        "table.importCsv",
        json!({ "sheet_id": "ds-csv", "path": csv_path.display().to_string(), "archetype": "column", "link": true, "replace": true }),
    );
    let undo_before = s.undo_depth();
    let out = ok_cmd(&mut s, "project.recalculate", json!({ "include_external_links": true }));
    let refreshed = out.payload.get("refreshed_links").and_then(Value::as_u64).unwrap_or(0);
    assert!(
        refreshed == 0 && !out.mutated,
        "F14: unchanged external link refresh should be a no-op (got refreshed_links={refreshed}, mutated={})",
        out.mutated
    );
    assert_eq!(s.undo_depth(), undo_before, "unchanged external link refresh must not push an undo entry");

    // Modifying the external file must still refresh and update values.
    fs::write(&csv_path, "A,B\n15,25\n35,45\n").unwrap();
    let out2 = ok_cmd(&mut s, "project.recalculate", json!({ "include_external_links": true }));
    assert_eq!(out2.payload.get("refreshed_links").and_then(Value::as_u64), Some(1));
    assert!(out2.mutated);
    assert_matches_fresh_recalc(&s, "F14 after external CSV edit");
}
