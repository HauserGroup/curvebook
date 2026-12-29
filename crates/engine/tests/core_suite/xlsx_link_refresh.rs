//! A refresh of an external `.xlsx` link must reproduce what the import placed: same columns, same
//! rows, same row titles, and a visible warning whenever the source cannot supply that.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::fs;
use std::path::PathBuf;

use crate::prelude::*;
use curvebook_doc::{ConstantValue, TableArchetype};
use curvebook_format::zip::ZipWriter;

type Rows<'a> = &'a [&'a [&'a str]];

/// Workbook with one worksheet per entry; numeric-looking text becomes a number, `#…` an error cell.
#[derive(Default)]
struct Workbook<'a> {
    sheets: Vec<(&'a str, Rows<'a>)>,
    /// `(headerRowCount, ref)` of a structured table named `Tbl` on the first sheet.
    table: Option<(usize, &'a str)>,
    /// `(name, localSheetId, formula)`.
    names: Vec<(&'a str, Option<usize>, &'a str)>,
}

impl Workbook<'_> {
    fn bytes(&self) -> Vec<u8> {
        const MAIN: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
        const REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
        const PKG: &str = "http://schemas.openxmlformats.org/package/2006/relationships";
        let mut zw = ZipWriter::new();
        let mut add = |name: &str, xml: String| zw.add_file(name, xml.into_bytes()).unwrap();
        add(
            "_rels/.rels",
            format!(r#"<Relationships xmlns="{PKG}"><Relationship Id="rId1" Type="{REL}/officeDocument" Target="xl/workbook.xml"/></Relationships>"#),
        );
        let (mut sheet_tags, mut sheet_rels, mut names) = (String::new(), String::new(), String::new());
        for (i, (name, rows)) in self.sheets.iter().enumerate() {
            let id = i + 1;
            sheet_tags.push_str(&format!(r#"<sheet name="{name}" sheetId="{id}" r:id="rId{id}"/>"#));
            sheet_rels.push_str(&format!(r#"<Relationship Id="rId{id}" Type="{REL}/worksheet" Target="worksheets/sheet{id}.xml"/>"#));
            let mut body = String::new();
            for (r, row) in rows.iter().enumerate() {
                body.push_str(&format!(r#"<row r="{}">"#, r + 1));
                for (c, value) in row.iter().enumerate() {
                    let at = format!("{}{}", (b'A' + u8::try_from(c).unwrap()) as char, r + 1);
                    if value.is_empty() {
                        continue;
                    }
                    body.push_str(&if value.starts_with('#') {
                        format!(r#"<c r="{at}" t="e"><v>{value}</v></c>"#)
                    } else if value.parse::<f64>().is_ok() {
                        format!(r#"<c r="{at}"><v>{value}</v></c>"#)
                    } else {
                        format!(r#"<c r="{at}" t="inlineStr"><is><t>{value}</t></is></c>"#)
                    });
                }
                body.push_str("</row>");
            }
            let part = if i == 0 && self.table.is_some() { r#"<tableParts count="1"><tablePart r:id="rIdT"/></tableParts>"# } else { "" };
            add(
                &format!("xl/worksheets/sheet{id}.xml"),
                format!(r#"<worksheet xmlns="{MAIN}" xmlns:r="{REL}"><sheetData>{body}</sheetData>{part}</worksheet>"#),
            );
        }
        for (name, scope, formula) in &self.names {
            let scope = scope.map(|s| format!(r#" localSheetId="{s}""#)).unwrap_or_default();
            names.push_str(&format!(r#"<definedName name="{name}"{scope}>{formula}</definedName>"#));
        }
        add(
            "xl/workbook.xml",
            format!(r#"<workbook xmlns="{MAIN}" xmlns:r="{REL}"><sheets>{sheet_tags}</sheets><definedNames>{names}</definedNames></workbook>"#),
        );
        add("xl/_rels/workbook.xml.rels", format!(r#"<Relationships xmlns="{PKG}">{sheet_rels}</Relationships>"#));
        if let Some((header, range)) = self.table {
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
}

struct Linked {
    ws: TempWorkspace,
    path: PathBuf,
    session: Session,
}

impl Linked {
    fn new(name: &str, wb: &Workbook<'_>) -> Self {
        let ws = TempWorkspace::new(name);
        let path = ws.workdir.join("book.xlsx");
        fs::write(&path, wb.bytes()).unwrap();
        let session =
            Session::from_document(ProjectDocument::new("Links").unwrap()).with_path_policy(ExternalPathPolicy::workdir(&ws.workdir).unwrap());
        Self { ws, path, session }
    }

    fn import(&mut self, mut params: Value) -> SheetId {
        params["path"] = json!(self.path.display().to_string());
        params["link"] = json!(true);
        let out = self.session.execute("table.importXlsx", params).expect("linked import");
        SheetId::new(out.payload["imported_sheet_ids"][0].as_str().unwrap())
    }

    fn paste(&mut self, mut params: Value) -> CommandOutcome {
        self.session.execute("sheet.createData", json!({ "sheet_id": "dst", "kind": "Column", "rows": 1, "cols": 1 })).expect("target table");
        params["target_sheet_id"] = json!("dst");
        params["source_path"] = json!(self.path.display().to_string());
        self.session.execute("table.pasteLink", params).expect("paste link")
    }

    fn rewrite(&self, sheet: &str, rows: Rows<'_>) {
        fs::write(&self.path, Workbook { sheets: vec![(sheet, rows)], ..Workbook::default() }.bytes()).unwrap();
    }

    fn refresh(&mut self) -> CommandOutcome {
        self.session.execute("project.recalculate", json!({ "include_external_links": true })).expect("refresh")
    }

    fn arch(&self, id: &SheetId) -> TableArchetype {
        self.session.document().data_sheet(id).unwrap().archetype.clone()
    }

    fn column(&self, id: &SheetId, col: usize) -> Vec<Option<f64>> {
        let arch = self.arch(id);
        (0..arch.row_count()).map(|r| arch.data_cell(CellCoord::new(r, col, 0)).and_then(|c| c.active_number())).collect()
    }

    fn titles(&self, id: &SheetId) -> Vec<String> {
        self.arch(id).row_titles().to_vec()
    }
}

const PLAIN: Rows<'_> = &[&["A", "B", "C", "D"], &["1", "10", "100", "7"], &["2", "20", "200", "8"], &["3", "30", "300", "9"]];
const TITLED: Rows<'_> = &[&["Id", "A", "B", "C"], &["r1", "1", "10", "100"], &["r2", "2", "20", "200"], &["r3", "3", "30", "300"]];

#[test]
fn refreshing_an_unchanged_workbook_is_a_no_op_for_every_archetype() {
    let suffixed: Rows<'_> = &[&["X", "S:Mean", "S:SD", "S:N"], &["1", "10", "1", "3"], &["2", "20", "2", "4"]];
    let x_errors: Rows<'_> = &[&["Dose:Mean", "Dose:SD", "Dose:N", "Y"], &["1", "0.1", "3", "10"], &["2", "0.2", "4", "20"]];
    let nested: Rows<'_> = &[&["G1:a", "G1:b", "G2:a", "G2:b"], &["1", "2", "3", "4"], &["5", "6", "7", "8"]];
    let mut cases: Vec<(String, Rows<'_>, Value)> = Vec::new();
    for kind in ["Xy", "Column", "Grouped", "Contingency", "Survival", "PartsOfWhole", "MultipleVariables", "Nested"] {
        cases.push((format!("{kind} plain"), PLAIN, json!({ "archetype": kind })));
        cases.push((format!("{kind} titled"), TITLED, json!({ "archetype": kind, "has_row_titles": true })));
    }
    cases.push((String::from("Xy MeanSdN"), suffixed, json!({ "archetype": "Xy", "subcolumn_mode": "MeanSdN" })));
    cases.push((String::from("Xy X errors"), x_errors, json!({ "archetype": "Xy" })));
    cases.push((String::from("Nested groups"), nested, json!({ "archetype": "Nested" })));
    for (label, rows, params) in cases {
        let mut link = Linked::new("noop", &Workbook { sheets: vec![("S", rows)], ..Workbook::default() });
        let id = link.import(params);
        let before = link.arch(&id);
        let out = link.refresh();
        assert_eq!(link.arch(&id), before, "{label}");
        assert_eq!(out.warnings, Vec::<String>::new(), "{label}");
    }
}

#[test]
fn refresh_updates_x_values_and_clears_rows_the_source_dropped() {
    let mut link = Linked::new("xy-shrink", &Workbook { sheets: vec![("S", TITLED)], ..Workbook::default() });
    let id = link.import(json!({ "archetype": "Xy", "has_row_titles": true }));
    link.rewrite("S", &[&["Id", "Dose", "B", "C"], &["q1", "5", "50", "500"]]);
    link.refresh();
    let TableArchetype::Xy(xy) = link.arch(&id) else { panic!("XY table expected") };
    assert_eq!(xy.x_title, "Dose");
    assert_eq!(xy.x_cells.iter().map(|row| row[0].active_number()).collect::<Vec<_>>(), vec![Some(5.0), None, None]);
    assert_eq!(link.column(&id, 0), vec![Some(50.0), None, None]);
    assert_eq!(link.titles(&id), ["q1", "", ""]);
}

#[test]
fn refresh_does_not_replace_x_values_typed_below_the_link() {
    let mut link = Linked::new("x-conflict", &Workbook { sheets: vec![("S", PLAIN)], ..Workbook::default() });
    let id = link.import(json!({ "archetype": "Xy" }));
    link.rewrite("S", &PLAIN[..3]);
    link.refresh();
    link.session.execute("table.setXCells", json!({ "sheet_id": id.as_str(), "row": 2, "value": 99.0 })).expect("type X below the link");
    let before = link.arch(&id);
    link.rewrite("S", PLAIN);
    let out = link.refresh();
    assert!(out.warnings.iter().any(|w| w.contains("row 3 already holds an X")), "{:?}", out.warnings);
    assert_eq!(link.arch(&id), before);
}

#[test]
fn headerless_excel_table_keeps_its_first_row() {
    let wb = Workbook { sheets: vec![("S", &PLAIN[1..])], table: Some((0, "A1:D3")), ..Workbook::default() };
    let mut link = Linked::new("headerless", &wb);
    let id = link.import(json!({ "archetype": "Column", "table_name": "Tbl" }));
    let before = link.arch(&id);
    link.refresh();
    assert_eq!(link.arch(&id), before);
    link.paste(json!({ "xlsx_table_name": "Tbl" }));
    let dst = SheetId::new("dst");
    assert_eq!(link.column(&dst, 0), vec![Some(1.0), Some(2.0), Some(3.0)]);
    link.refresh();
    assert_eq!(link.column(&dst, 0), vec![Some(1.0), Some(2.0), Some(3.0)]);
}

#[test]
fn row_match_counts_the_row_title_column_on_refresh() {
    let rows: Rows<'_> = &[&["Id", "Grp", "V"], &["a", "x", "1"], &["b", "y", "2"], &["c", "x", "3"], &["d", "y", "4"]];
    for (column, equals, values, titles) in [(1, "y", vec![Some(2.0), Some(4.0)], vec!["b", "d"]), (0, "c", vec![Some(3.0)], vec!["x"])] {
        let mut link = Linked::new("row-match", &Workbook { sheets: vec![("S", rows)], ..Workbook::default() });
        let id = link.import(json!({ "archetype": "Column", "has_row_titles": true, "row_match": { "column": column, "equals": equals } }));
        assert_eq!((link.column(&id, 0), link.titles(&id)), (values.clone(), titles.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>()));
        let before = link.arch(&id);
        link.refresh();
        assert_eq!(link.arch(&id), before);
    }
}

#[test]
fn row_titles_follow_the_rows_that_a_filter_keeps() {
    let rows: Rows<'_> = &[&["Id", "V"], &["r1", "1"], &["r2", "2"], &["r3", "3"], &["r4", "4"]];
    let mut link = Linked::new("titles", &Workbook { sheets: vec![("S", rows)], ..Workbook::default() });
    link.paste(json!({ "xlsx_has_row_titles": true, "filter": { "decimate_every_k": 2 } }));
    let id = SheetId::new("dst");
    for _ in 0..2 {
        assert_eq!((link.column(&id, 0), link.titles(&id)), (vec![Some(1.0), Some(3.0)], vec![String::from("r1"), String::from("r3")]));
        link.refresh();
    }

    let mut link = Linked::new("titles-header", &Workbook { sheets: vec![("S", rows)], ..Workbook::default() });
    link.paste(json!({ "xlsx_has_row_titles": true, "propagate_title_header": false }));
    assert_eq!(link.titles(&id), ["", "r1", "r2", "r3", "r4"]);
    assert_eq!(link.column(&id, 0), vec![None, Some(1.0), Some(2.0), Some(3.0), Some(4.0)]);
}

#[test]
fn error_cells_and_an_emptied_source_are_reported() {
    let with_error: Rows<'_> = &[&["V"], &["1"], &["#DIV/0!"]];
    let mut link = Linked::new("warnings", &Workbook { sheets: vec![("S", with_error)], ..Workbook::default() });
    let pasted = link.paste(json!({}));
    assert!(pasted.warnings.iter().any(|w| w.contains("#DIV/0!")), "{:?}", pasted.warnings);
    let refreshed = link.refresh();
    assert!(refreshed.warnings.iter().any(|w| w.contains("#DIV/0!")), "{:?}", refreshed.warnings);
    link.rewrite("S", &[&["V"]]);
    let emptied = link.refresh();
    assert!(emptied.warnings.iter().any(|w| w.contains("is now empty")), "{:?}", emptied.warnings);
}

#[test]
fn a_damaged_workbook_keeps_its_cells_and_lets_other_links_refresh() {
    let mut link = Linked::new("damaged", &Workbook { sheets: vec![("S", PLAIN)], ..Workbook::default() });
    let broken = link.import(json!({ "archetype": "Column" }));
    let good_path = link.path.clone();
    link.path = link.ws.workdir.join("other.xlsx");
    link.rewrite("S", PLAIN);
    let good = link.import(json!({ "archetype": "Column", "merge": true }));
    link.rewrite("S", &[&["A"], &["42"]]);
    fs::write(&good_path, b"PK not a workbook").unwrap();
    let before = link.arch(&broken);
    let out = link.refresh();
    assert!(out.warnings.iter().any(|w| w.contains("book.xlsx") && w.contains("could not be read")), "{:?}", out.warnings);
    assert_eq!(link.arch(&broken), before);
    assert_eq!(link.column(&good, 0)[0], Some(42.0));
}

#[test]
fn sheet_scoped_and_quoted_defined_names_resolve_to_their_own_sheet() {
    let (a, b, c): (Rows<'_>, Rows<'_>, Rows<'_>) = (&[&["V"], &["1"]], &[&["V"], &["2"]], &[&["V"], &["3"]]);
    let wb = Workbook {
        sheets: vec![("Plain", a), ("Run2", b), ("Run (2)", c)],
        names: vec![
            ("Vals", Some(0), "Plain!$A$1:$A$2"),
            ("Vals", Some(1), "Run2!$A$1:$A$2"),
            ("Paren", None, "'Run (2)'!$A$1:$A$2"),
            ("Calc", None, "OFFSET(Plain!$A$1,0,0)"),
        ],
        ..Workbook::default()
    };
    let mut link = Linked::new("names", &wb);
    let ambiguous = link
        .session
        .execute("table.importXlsx", json!({ "path": link.path.display().to_string(), "defined_name": "Vals", "link": true }))
        .expect_err("two sheets define the name");
    assert!(ambiguous.to_string().contains("Plain, Run2"), "{ambiguous}");
    let run2 = link.import(json!({ "archetype": "Column", "defined_name": "Vals", "defined_name_scope": "Run2" }));
    assert_eq!(link.column(&run2, 0), vec![Some(2.0)]);
    link.refresh();
    assert_eq!(link.column(&run2, 0), vec![Some(2.0)]);
    let paren = link.import(json!({ "archetype": "Column", "defined_name": "Paren" }));
    assert_eq!(link.column(&paren, 0), vec![Some(3.0)]);
}

#[test]
fn saving_far_away_forgets_the_relative_path() {
    let mut link = Linked::new("far", &Workbook { sheets: vec![("S", PLAIN)], ..Workbook::default() });
    let id = link.import(json!({ "archetype": "Column" }));
    let relative =
        |link: &Linked| link.session.document().data_sheet(&id).unwrap().linked_regions[0].spec.source.external_relative_path().map(str::to_owned);
    link.session.execute("project.save", json!({ "path": link.ws.workdir.join("p.curvebook").display().to_string() })).expect("save");
    assert_eq!(relative(&link).as_deref(), Some("book.xlsx"));
    let far = link.ws.workdir.join("a/b/c/d/e");
    fs::create_dir_all(&far).unwrap();
    fs::write(far.join("book.xlsx"), Workbook { sheets: vec![("S", &[&["A"], &["666"]])], ..Workbook::default() }.bytes()).unwrap();
    link.session.execute("project.save", json!({ "path": far.join("p.curvebook").display().to_string() })).expect("save far away");
    assert_eq!(relative(&link), None);
    link.refresh();
    assert_eq!(link.column(&id, 0)[0], Some(1.0));
}

#[test]
fn source_constants_keep_user_values_and_one_pair_per_link() {
    let mut link = Linked::new("constants", &Workbook { sheets: vec![("Assay", PLAIN), ("Assay 2", PLAIN)], ..Workbook::default() });
    let id = link.import(json!({ "archetype": "Column", "sheets": ["Assay"], "record_source_constants": true }));
    let info_id = link.session.document().paired_info_sheet_id(&id).unwrap().clone();
    let constant = |link: &Linked, name: &str| match link.session.document().info_sheet(&info_id).unwrap().get_constant(name).map(|c| c.value.clone())
    {
        Some(ConstantValue::Text(text)) => text,
        other => panic!("{name}: {other:?}"),
    };
    assert_eq!(constant(&link, "Source Location"), "Assay");
    let mut paste = json!({ "target_sheet_id": id.as_str(), "xlsx_sheet": "Assay 2", "start_col": 6 });
    paste["source_path"] = json!(link.path.display().to_string());
    link.session.execute("table.pasteLink", paste).expect("second link");
    link.refresh();
    assert_eq!((constant(&link, "Source Location"), constant(&link, "Source Location 2")), (String::from("Assay"), String::from("Assay 2")));

    link.session
        .execute("info.setConstant", json!({ "sheet_id": info_id.as_str(), "name": "Source File", "value": "Notebook 12, page 4" }))
        .expect("user value");
    link.refresh();
    assert_eq!(constant(&link, "Source File"), "Notebook 12, page 4");
}

#[test]
fn unlinked_import_records_the_worksheet_it_read() {
    let mut link = Linked::new("unlinked", &Workbook { sheets: vec![("Assay", PLAIN)], ..Workbook::default() });
    let out = link
        .session
        .execute("table.importXlsx", json!({ "path": link.path.display().to_string(), "record_source_constants": true }))
        .expect("import");
    let info_id = SheetId::new(out.payload["info_sheet_id"].as_str().unwrap());
    let info = link.session.document().info_sheet(&info_id).unwrap();
    assert_eq!(info.get_constant("Source Location").unwrap().value.display_text(), "Assay");
}

#[test]
fn header_rows_zero_link_stays_stable_across_refresh() {
    // CB-1533: explicit `header_rows: 0` with default `has_header` must not turn row 1 into a blank on refresh.
    let mut link = Linked::new("hdr0", &Workbook { sheets: vec![("S", &[&["1"], &["2"], &["3"]])], ..Workbook::default() });
    let id = link.import(json!({ "archetype": "Column", "header_rows": 0 }));
    let before = link.column(&id, 0);
    assert_eq!(before, vec![Some(1.0), Some(2.0), Some(3.0)]);
    link.refresh();
    assert_eq!(link.column(&id, 0), before, "refreshing unchanged header_rows: 0 link must not shift data");

    // Explicit `has_header: true` + `header_rows: 0` is contradictory and must be refused with BadInput.
    let mut link2 = Linked::new("hdr0-true", &Workbook { sheets: vec![("S", &[&["H"], &["1"], &["2"], &["3"]])], ..Workbook::default() });
    let err = link2
        .session
        .execute(
            "table.importXlsx",
            json!({ "path": link2.path.display().to_string(), "link": true, "archetype": "Column", "has_header": true, "header_rows": 0 }),
        )
        .expect_err("contradictory has_header: true + header_rows: 0 must fail");
    assert_eq!(err.code, ErrorCode::BadInput);
    assert_eq!(err.details.as_ref().and_then(|d| d.get("pointer")).and_then(Value::as_str), Some("/header_rows"));
}

#[test]
fn case_mismatched_sheet_and_scoped_defined_names_keep_stable_source_constants() {
    // CB-1534: linking `sheets: ["assay"]` to worksheet `Assay` must not duplicate Source File pairs on refresh.
    let mut link = Linked::new(
        "case-prov",
        &Workbook {
            sheets: vec![("Assay", PLAIN), ("Assay 2", PLAIN)],
            names: vec![("Data", Some(0), "Assay!$A$1:$B$2"), ("Data", Some(1), "'Assay 2'!$A$1:$B$2")],
            ..Workbook::default()
        },
    );
    let id = link.import(json!({ "archetype": "Column", "sheets": ["assay"], "record_source_constants": true }));
    let info_id = link.session.document().paired_info_sheet_id(&id).unwrap().clone();
    for _ in 0..3 {
        link.refresh();
    }
    let source_file_count =
        link.session.document().info_sheet(&info_id).unwrap().constants.iter().filter(|c| c.name.starts_with("Source File")).count();
    assert_eq!(source_file_count, 1, "repeated refreshes of case-mismatched sheet name must keep 1 Source File pair");

    // Two links to same defined name scoped to different sheets must keep distinct pairs.
    let mut link2 = Linked::new(
        "scoped-names",
        &Workbook {
            sheets: vec![("Assay", PLAIN), ("Assay 2", PLAIN)],
            names: vec![("Data", Some(0), "Assay!$A$1:$B$2"), ("Data", Some(1), "'Assay 2'!$A$1:$B$2")],
            ..Workbook::default()
        },
    );
    let id2 = link2.import(json!({
        "archetype": "Column",
        "defined_name": "Data",
        "defined_name_scope": "Assay",
        "record_source_constants": true
    }));
    let info2 = link2.session.document().paired_info_sheet_id(&id2).unwrap().clone();
    link2
        .session
        .execute(
            "table.pasteLink",
            json!({
                "target_sheet_id": id2.as_str(),
                "source_path": link2.path.display().to_string(),
                "xlsx_defined_name": "Data",
                "xlsx_defined_name_scope": "Assay 2",
                "start_col": 4,
                "record_source_constants": true
            }),
        )
        .expect("second scoped defined_name link");
    link2.refresh();
    let info_sheet = link2.session.document().info_sheet(&info2).unwrap();
    let loc1 = info_sheet.get_constant("Source Location").unwrap().value.display_text();
    let loc2 = info_sheet.get_constant("Source Location 2").unwrap().value.display_text();
    assert!(loc1.contains("Assay!Data"), "first pair should include scope Assay; got {loc1}");
    assert!(loc2.contains("Assay 2!Data"), "second pair should include scope Assay 2; got {loc2}");
}

#[test]
fn unreadable_external_link_warns_and_allows_other_links_to_refresh() {
    // CB-1535: an unreadable or locked external file (`IoError`) must produce a warning instead of
    // aborting refresh, while oversized files remain fail-closed (`ResourceLimit`, covered by
    // `r1_x1_03_oversized_files_rejected_before_allocation`).
    let ws = TempWorkspace::new("unreadable-ext-link");
    let bad_csv = ws.workdir.join("bad.csv");
    let good_csv = ws.workdir.join("good.csv");
    fs::write(&bad_csv, "10\n20\n").unwrap();
    fs::write(&good_csv, "1\n2\n").unwrap();

    let mut s = Session::new();
    s.execute("sheet.createData", json!({ "sheet_id": "d-bad", "kind": "column", "cols": 1, "rows": 2 })).unwrap();
    s.execute("sheet.createData", json!({ "sheet_id": "d-good", "kind": "column", "cols": 1, "rows": 2 })).unwrap();
    s.execute("table.pasteLink", json!({ "target_sheet_id": "d-bad", "source_path": bad_csv.display().to_string() })).unwrap();
    s.execute("table.pasteLink", json!({ "target_sheet_id": "d-good", "source_path": good_csv.display().to_string() })).unwrap();

    // Update good_csv and make bad_csv unreadable (Unix mode 000) or exclusively locked (Windows).
    fs::write(&good_csv, "77\n88\n").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&bad_csv, fs::Permissions::from_mode(0o000)).unwrap();
    }
    #[cfg(windows)]
    let _exclusive_lock = {
        use std::os::windows::fs::OpenOptionsExt;
        fs::OpenOptions::new().read(true).write(true).share_mode(0).open(&bad_csv).unwrap()
    };

    let recalc_out = s.execute("project.recalculate", json!({ "include_external_links": true })).expect("refresh must not abort on unreadable link");

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&bad_csv, fs::Permissions::from_mode(0o644));
    }
    #[cfg(windows)]
    drop(_exclusive_lock);

    assert!(
        recalc_out.warnings.iter().any(|w| w.contains("could not be read")),
        "unreadable external link must emit warning; got {:?}",
        recalc_out.warnings
    );
    let good_val = s.document().data_sheet(&SheetId::new("d-good")).unwrap().cell(CellCoord::new(0, 0, 0)).unwrap().active_number();
    assert_eq!(good_val, Some(77.0), "healthy second external link must still refresh");
}

#[test]
fn paste_link_rejects_mismatched_internal_source_kind() {
    // CB-1647: explicit `source_kind` and `link_spec` kind must match the source sheet's section/kind.
    let mut s = Session::new();
    s.execute("sheet.createData", json!({ "sheet_id": "src-data", "kind": "column", "cols": 1, "rows": 4 })).unwrap();
    s.execute("sheet.createData", json!({ "sheet_id": "dst-data", "kind": "column", "cols": 1, "rows": 4 })).unwrap();
    for r in 0..4 {
        s.execute("table.setCell", json!({ "sheet_id": "src-data", "row": r, "col": 0, "value": (r + 1) as f64 })).unwrap();
    }
    s.execute("stats.run", json!({ "sheet_id": "res-desc", "source_sheet_id": "src-data", "kind": "descriptive" })).unwrap();

    // Shorthand: `analyzable_result` pointing at a DataSheet must be rejected.
    let err1 = s
        .execute("table.pasteLink", json!({ "target_sheet_id": "dst-data", "source_sheet_id": "src-data", "source_kind": "analyzable_result" }))
        .expect_err("DataSheet with analyzable_result source_kind must fail");
    assert_eq!(err1.code, ErrorCode::BadInput);

    // Direct `link_spec`: `AnalyzableResultSheet` pointing at a DataSheet must also be rejected.
    let err2 = s
        .execute(
            "table.pasteLink",
            json!({
                "target_sheet_id": "dst-data",
                "link_spec": {
                    "source": {
                        "InternalSheet": {
                            "sheet_id": "src-data",
                            "kind": "AnalyzableResultSheet",
                            "tab_id": null,
                            "range": { "start": { "row": 0, "col": 0, "subcol": 0 }, "end": { "row": 2, "col": 0, "subcol": 0 } }
                        }
                    },
                    "filter": {},
                    "placement": { "mode": "Overwrite", "anchor": { "row": 0, "col": 0, "subcol": 0 } }
                }
            }),
        )
        .expect_err("link_spec with mismatched InternalLinkKind must fail");
    assert_eq!(err2.code, ErrorCode::BadInput);

    // `data` pointing at a ResultSheet must be rejected.
    let err3 = s
        .execute("table.pasteLink", json!({ "target_sheet_id": "dst-data", "source_sheet_id": "res-desc", "source_kind": "data" }))
        .expect_err("ResultSheet with data source_kind must fail");
    assert_eq!(err3.code, ErrorCode::BadInput);
}

#[test]
fn relative_save_keeps_external_link_relative_path_and_failed_save_preserves_doc() {
    // CB-1662: saving to a relative path must absolutize before computing link relative paths, and
    // a failed save must not alter in-memory link relative_path values.
    let cwd = std::env::current_dir().unwrap();
    let rel_dir_name = format!(
        "target/tmp-cb1662-{}-{}",
        std::process::id(),
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos())
    );
    let abs_dir = cwd.join(&rel_dir_name);
    fs::create_dir_all(&abs_dir).unwrap();

    let book = abs_dir.join("book.xlsx");
    fs::write(&book, Workbook { sheets: vec![("S", &[&["X", "Y"], &["1", "10"], &["2", "20"]])], ..Default::default() }.bytes()).unwrap();

    let mut s = Session::new();
    s.execute("table.importXlsx", json!({ "path": book.display().to_string(), "link": true })).unwrap();

    // 1) Save with absolute path -> relative_path is "book.xlsx".
    let abs_proj = abs_dir.join("study.curvebook");
    s.execute("project.save", json!({ "path": abs_proj.display().to_string() })).unwrap();
    let rel_after_abs = s.document().data_sheets[0].linked_regions[0].spec.source.external_relative_path().map(str::to_owned);
    assert_eq!(rel_after_abs.as_deref(), Some("book.xlsx"));

    // 2) Save again through a relative path -> relative_path must still be "book.xlsx".
    let rel_proj = format!("{rel_dir_name}/study.curvebook");
    s.execute("project.save", json!({ "path": rel_proj })).unwrap();
    let rel_after_rel = s.document().data_sheets[0].linked_regions[0].spec.source.external_relative_path().map(str::to_owned);
    assert_eq!(rel_after_rel.as_deref(), Some("book.xlsx"));

    // 3) A failed save to a read-only target elsewhere must leave in-memory relative_path intact.
    let other_dir = abs_dir.join("a/b/c/d");
    fs::create_dir_all(&other_dir).unwrap();
    let ro_target = other_dir.join("locked.curvebook");
    fs::write(&ro_target, b"locked").unwrap();
    let mut perms = fs::metadata(&ro_target).unwrap().permissions();
    perms.set_readonly(true);
    fs::set_permissions(&ro_target, perms).unwrap();

    let err = s.execute("project.save", json!({ "path": ro_target.display().to_string() })).expect_err("read-only target must fail");
    assert_eq!(err.code, ErrorCode::Conflict);
    let rel_after_fail = s.document().data_sheets[0].linked_regions[0].spec.source.external_relative_path().map(str::to_owned);
    assert_eq!(rel_after_fail.as_deref(), Some("book.xlsx"), "failed save must not mutate in-memory relative_path");

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&ro_target, fs::Permissions::from_mode(0o644));
    }
    #[cfg(not(unix))]
    {
        let mut rw = fs::metadata(&ro_target).unwrap().permissions();
        rw.set_readonly(false);
        let _ = fs::set_permissions(&ro_target, rw);
    }
    let _ = fs::remove_dir_all(&abs_dir);
}

#[test]
fn multi_sheet_xlsx_source_constants_relink_range_and_header_rows_zero() {
    // CB-1803, CB-1804, CB-1805.
    let ws = TempWorkspace::new("xlsx-1803-1805");
    let book = ws.workdir.join("multi.xlsx");
    fs::write(
        &book,
        Workbook {
            sheets: vec![("S", &[&["1", "10"], &["2", "20"], &["3", "30"]]), ("Second", &[&["A", "B"], &["4", "40"], &["5", "50"]])],
            ..Default::default()
        }
        .bytes(),
    )
    .unwrap();

    // CB-1804: importing multiple worksheets with record_source_constants records each sheet's own name.
    let mut s = Session::new();
    s.execute("table.importXlsx", json!({ "path": book.display().to_string(), "sheets": ["S", "Second"], "record_source_constants": true })).unwrap();
    assert_eq!(s.document().data_sheets.len(), 2);
    let loc0 = s
        .document()
        .paired_info_sheet_id(&s.document().data_sheets[0].id)
        .and_then(|iid| s.document().info_sheet(iid))
        .and_then(|info| info.constants.iter().find(|c| c.name == "Source Location"))
        .and_then(|c| match &c.value {
            ConstantValue::Text(t) => Some(t.as_str()),
            _ => None,
        });
    let loc1 = s
        .document()
        .paired_info_sheet_id(&s.document().data_sheets[1].id)
        .and_then(|iid| s.document().info_sheet(iid))
        .and_then(|info| info.constants.iter().find(|c| c.name == "Source Location"))
        .and_then(|c| match &c.value {
            ConstantValue::Text(t) => Some(t.as_str()),
            _ => None,
        });
    assert_eq!(loc0, Some("S"));
    assert_eq!(loc1, Some("Second"));

    // CB-1803: link=true + header_rows=0 (with default has_header) uses 0 header rows for import,
    // stored link header_rows, and propagate_title_header so relinkSource keeps rows consistent.
    let mut s2 = Session::new();
    s2.execute("table.importXlsx", json!({ "path": book.display().to_string(), "sheets": ["S"], "link": true, "header_rows": 0 })).unwrap();
    let sheet_id = s2.document().data_sheets[0].id.as_str().to_owned();
    let region_id = s2.document().data_sheets[0].linked_regions[0].id.clone();
    assert_eq!(s2.document().data_sheets[0].archetype.row_count(), 3);
    assert!(!s2.document().data_sheets[0].linked_regions[0].spec.placement.propagate_title_header);

    // CB-1805: relinkSource with only xlsx_cell_range keeps the current worksheet ("S") and narrows to 2 rows.
    s2.execute("table.relinkSource", json!({ "sheet_id": sheet_id, "region_id": region_id, "xlsx_cell_range": "A1:B2" })).unwrap();
    let ds2 = &s2.document().data_sheets[0];
    assert_eq!(ds2.linked_regions[0].target_range.end.row, 1, "xlsx_cell_range alone must narrow target range to 2 rows");
    assert!(ds2.cell(CellCoord::new(2, 0, 0)).unwrap().active_number().is_none(), "row 3 outside A1:B2 must be cleared");
    assert!(
        matches!(
            &ds2.linked_regions[0].spec.source,
            LinkSource::ExternalXlsx { target: XlsxLinkTarget::WorksheetRange { sheet_name, cell_range }, .. }
                if sheet_name == "S" && cell_range.as_deref() == Some("A1:B2")
        ),
        "relinkSource must keep worksheet S and apply A1:B2"
    );

    // CB-1805: conflicting xlsx_target + shorthand xlsx_cell_range must be rejected.
    let conflict = s2
        .execute(
            "table.relinkSource",
            json!({
                "sheet_id": sheet_id,
                "region_id": region_id,
                "xlsx_target": { "kind": "worksheet_range", "sheet_name": "S" },
                "xlsx_cell_range": "A1:B2"
            }),
        )
        .expect_err("conflicting xlsx_target + xlsx_cell_range must fail");
    assert_eq!(conflict.code, ErrorCode::BadInput);
}

#[test]
fn superscript_number_is_the_same_text_with_a_warning_on_import_and_refresh() {
    // Closes the plain run the fixture opens, so the cell reads 10 with a superscript 3.
    const TEN_CUBED: &str = r#"10</t><r><rPr><vertAlign val="superscript"/></rPr><t>3</t></r><t>"#;
    let rows: Rows<'_> = &[&["A", "B"], &[TEN_CUBED, "1"], &["7", "2"]];
    let mut linked = Linked::new("xlsx-superscript", &Workbook { sheets: vec![("S", rows)], ..Workbook::default() });
    let id = linked.import(json!({}));
    let imported = linked.arch(&id);
    assert_eq!(imported.data_cell(CellCoord::new(0, 0, 0)), Some(&Cell::text("10<sup>3</sup>")));
    linked.refresh();
    assert_eq!(linked.arch(&id), imported, "unchanged workbook");

    linked.rewrite("S", &[&["A", "B"], &[TEN_CUBED, "1"], &["7", "2"], &["8", "3"]]);
    let out = linked.refresh();
    let refreshed = linked.arch(&id);
    assert_eq!(refreshed.row_count(), 3);
    for (row, col) in [(0, 0), (0, 1), (1, 0), (1, 1)] {
        assert_eq!(refreshed.data_cell(CellCoord::new(row, col, 0)), imported.data_cell(CellCoord::new(row, col, 0)), "cell {row},{col}");
    }
    assert!(out.warnings.iter().any(|w| w.contains("kept 1 cell(s) with superscript/subscript formatting as text")), "{:?}", out.warnings);
}
