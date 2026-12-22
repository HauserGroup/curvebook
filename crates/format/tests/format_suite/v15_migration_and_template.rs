//! Schema `v14 -> v15` migration, `ExternalXlsx` / `FileConstant` archive round-trips,
//! forward `v16` refusal, and `.cbtemplate` external-link privacy stripping tests.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use curvebook_doc::{
    CURRENT_SCHEMA_VERSION, Cell, CellCoord, ColumnDesignHint, ColumnTable, DataSheet, FileConstantKind, HookSource, ImportFilterSpec,
    ImportLinkSpec, ImportPlacementSpec, InfoSheet, InternalLinkKind, LinkSource, LinkedDataRegion, ProjectDocument, SheetCellRange, SheetId,
    TableArchetype, XlsxLinkTarget, extract_template_hooks,
};
use curvebook_format::FormatError;
use curvebook_format::archive::{migrate_document_json, open_project_bytes, open_template_bytes, save_project_bytes, save_template_bytes};
use serde_json::json;

use crate::common::build_zip_str_entries;

fn col_sheet(id: &str, title: &str, vals: &[f64]) -> DataSheet {
    let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, vals.len()).unwrap();
    col.data_sets[0].title = String::from("Group A");
    for (r, &v) in vals.iter().enumerate() {
        col.data_sets[0].cells[r][0] = Cell::number(v);
    }
    DataSheet::new(id, title, TableArchetype::Column(col)).unwrap()
}

fn build_archive_zip_from_doc_json(doc_json: &serde_json::Value, schema_version: u32) -> Vec<u8> {
    let doc_bytes = serde_json::to_vec_pretty(doc_json).unwrap();
    let crc = crc32fast::hash(&doc_bytes);
    let manifest = serde_json::to_string_pretty(&json!({
        "format": "curvebook-archive",
        "schema_version": schema_version,
        "kind": "Project",
        "title": doc_json.get("title").and_then(|v| v.as_str()).unwrap_or("Test"),
        "document_crc32": crc,
        "sheets": [],
    }))
    .unwrap();
    let doc_str = String::from_utf8(doc_bytes).unwrap();
    build_zip_str_entries(&[("manifest.json", &manifest), ("document.json", &doc_str)])
}

#[test]
fn v14_to_v15_migration_roundtrips_and_v16_is_refused_with_unsupported_schema_version() {
    assert_eq!(CURRENT_SCHEMA_VERSION, 15);

    let mut doc = ProjectDocument::new("V14 Study").unwrap();
    doc.add_data_sheet(col_sheet("ds-1", "Assay", &[1.0, 2.0, 3.0])).unwrap();
    let mut v14_json = serde_json::to_value(&doc).unwrap();
    v14_json["schema_version"] = json!(14);

    // Direct JSON migration v14 -> v15.
    let migrated = migrate_document_json(v14_json.clone(), 14).expect("migrate v14 -> v15");
    assert_eq!(migrated["schema_version"], json!(15));

    // Full archive open upgrades v14 -> v15 cleanly.
    let v14_zip = build_archive_zip_from_doc_json(&v14_json, 14);
    let reopened = open_project_bytes(&v14_zip).expect("open v14 archive");
    assert_eq!(reopened.schema_version, CURRENT_SCHEMA_VERSION);
    assert_eq!(reopened.data_sheets.len(), 1);

    // Future schema v16 is cleanly refused with FormatError::UnsupportedSchemaVersion.
    let mut v16_json = v14_json;
    v16_json["schema_version"] = json!(CURRENT_SCHEMA_VERSION + 1);
    let v16_zip = build_archive_zip_from_doc_json(&v16_json, CURRENT_SCHEMA_VERSION + 1);
    assert!(matches!(
        open_project_bytes(&v16_zip),
        Err(FormatError::UnsupportedSchemaVersion { version, max_supported })
            if version == CURRENT_SCHEMA_VERSION + 1 && max_supported == CURRENT_SCHEMA_VERSION
    ));
}

#[test]
fn external_xlsx_link_and_file_constant_hooks_roundtrip_through_archive() {
    let mut doc = ProjectDocument::new("qPCR Live Study").unwrap();
    let mut ds = col_sheet("ds-qpcr", "dCt Summary", &[1.5, 2.5, 3.5]);
    let mut region = LinkedDataRegion::new(
        "lnk-xlsx-1",
        ImportLinkSpec {
            source: LinkSource::ExternalXlsx {
                path: String::from("/lab/experiments/qpcr_run3.xlsx"),
                relative_path: Some(String::from("qpcr_run3.xlsx")),
                target: XlsxLinkTarget::Table { table_name: String::from("dCt_Summary"), include_totals_row: false },
                skip_rows: 0,
                header_rows: 1,
                has_row_titles: true,
                fill_merged_cells: false,
            },
            filter: ImportFilterSpec::default(),
            placement: ImportPlacementSpec::default(),
        },
        SheetCellRange::new(CellCoord::new(0, 0, 0), CellCoord::new(2, 0, 0)),
        "qpcr_run3.xlsx · Table: dCt_Summary (dCt!B2:D5)",
        None,
    );
    region.source_digest = Some(String::from("0123456789abcdef"));
    region.record_source_constants = true;
    ds.add_linked_region(region).unwrap();
    doc.add_data_sheet(ds).unwrap();

    let mut info = InfoSheet::new_preseeded("info-1", "Info 1").unwrap();
    info.notes_markdown = String::from("File: {{file:name}} ({{file:stem}}), v{{file:version}}, sheets={{file:data_sheets}}");
    doc.add_info_sheet(info).unwrap();

    let extracted = extract_template_hooks(&doc.info_sheets[0].notes_markdown);
    assert!(extracted.contains(&HookSource::FileConstant(FileConstantKind::FileName)));
    assert!(extracted.contains(&HookSource::FileConstant(FileConstantKind::FileStem)));
    assert!(extracted.contains(&HookSource::FileConstant(FileConstantKind::CurveBookVersion)));
    assert!(extracted.contains(&HookSource::FileConstant(FileConstantKind::DataSheetCount)));

    let bytes = save_project_bytes(&doc).expect("save v15 project");
    let reopened = open_project_bytes(&bytes).expect("reopen v15 project");
    assert_eq!(reopened.schema_version, 15);
    assert_eq!(reopened.data_sheets[0].linked_regions.len(), 1);
    let r = &reopened.data_sheets[0].linked_regions[0];
    assert_eq!(r.source_digest.as_deref(), Some("0123456789abcdef"));
    assert!(r.record_source_constants);
    assert!(matches!(
        &r.spec.source,
        LinkSource::ExternalXlsx {
            path,
            relative_path: Some(rel),
            target: XlsxLinkTarget::Table { table_name, include_totals_row: false },
            ..
        } if path == "/lab/experiments/qpcr_run3.xlsx" && rel == "qpcr_run3.xlsx" && table_name == "dCt_Summary"
    ));
}

#[test]
fn cbtemplate_strips_external_csv_and_xlsx_links_while_preserving_internal_links() {
    let mut doc = ProjectDocument::new("Lab Template").unwrap();
    let src = col_sheet("ds-src", "Raw", &[1.0, 2.0]);
    let mut dst = col_sheet("ds-dst", "Derived", &[1.0, 2.0]);

    // 1. Internal link — MUST be preserved in `.cbtemplate`.
    dst.add_linked_region(LinkedDataRegion::new(
        "lnk-internal",
        ImportLinkSpec {
            source: LinkSource::InternalSheet {
                sheet_id: SheetId::new("ds-src"),
                kind: InternalLinkKind::DataSheet,
                tab_id: None,
                range: SheetCellRange::new(CellCoord::new(0, 0, 0), CellCoord::new(1, 0, 0)),
            },
            filter: ImportFilterSpec::default(),
            placement: ImportPlacementSpec::default(),
        },
        SheetCellRange::new(CellCoord::new(0, 0, 0), CellCoord::new(1, 0, 0)),
        "Raw!A1:A2",
        None,
    ))
    .unwrap();
    // 2. External CSV link — MUST be stripped so host path never leaks.
    dst.add_linked_region(LinkedDataRegion::new(
        "lnk-csv",
        ImportLinkSpec {
            source: LinkSource::ExternalDelimitedFile {
                path: String::from("/lab/private/secret.csv"),
                relative_path: Some(String::from("secret.csv")),
                delimiter: ',',
                decimal_separator: '.',
            },
            filter: ImportFilterSpec::default(),
            placement: ImportPlacementSpec::default(),
        },
        SheetCellRange::new(CellCoord::new(0, 0, 0), CellCoord::new(1, 0, 0)),
        "secret.csv",
        None,
    ))
    .unwrap();
    // 3. External XLSX link — MUST be stripped so host path never leaks.
    dst.add_linked_region(LinkedDataRegion::new(
        "lnk-xlsx",
        ImportLinkSpec {
            source: LinkSource::ExternalXlsx {
                path: String::from("/lab/private/qpcr.xlsx"),
                relative_path: Some(String::from("qpcr.xlsx")),
                target: XlsxLinkTarget::Table { table_name: String::from("dCt_Summary"), include_totals_row: false },
                skip_rows: 0,
                header_rows: 1,
                has_row_titles: false,
                fill_merged_cells: false,
            },
            filter: ImportFilterSpec::default(),
            placement: ImportPlacementSpec::default(),
        },
        SheetCellRange::new(CellCoord::new(0, 0, 0), CellCoord::new(1, 0, 0)),
        "qpcr.xlsx",
        None,
    ))
    .unwrap();

    doc.add_data_sheet(src).unwrap();
    doc.add_data_sheet(dst).unwrap();

    let tpl_bytes = save_template_bytes(&doc).expect("save cbtemplate");
    let tpl_doc = open_template_bytes(&tpl_bytes).expect("open cbtemplate");
    let dst_after = tpl_doc.data_sheet(&SheetId::new("ds-dst")).expect("ds-dst in template");
    assert_eq!(dst_after.linked_regions.len(), 1, "expected only internal link to survive template stripping");
    assert_eq!(dst_after.linked_regions[0].id, "lnk-internal");
    assert!(!dst_after.linked_regions[0].spec.source.is_external());

    // Confirm raw serialized JSON contains zero leaked local host paths.
    let raw = serde_json::to_string(&tpl_doc).unwrap();
    assert!(!raw.contains("/lab/private"), "template leaked external host path: {raw}");
}
