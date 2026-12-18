//! Synthetic regression tests for binary `.pzf` refusal in registry/`.prism` and
//! external ID-indexed `.prism` dialect routing (refusal instead of headerless CSV data loss).
#![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]

use std::path::Path;

use curvebook_doc::{CellValue, ProjectDocument, SubcolumnMode, TableArchetype};
use curvebook_format::{
    BINARY_PZF_UNSUPPORTED_MESSAGE, FormatError, FormatRegistry, binary_pzf_unsupported_error, import_prism_bytes, import_pzfx_bytes,
    import_pzfx_str, is_binary_pzf_bytes,
};

use super::common::{ExternalArchiveZipBuilder, build_zip_entries, xy_sheet};

#[test]
fn binary_pcff_pzf_bytes_are_refused_before_utf8_decode_and_pzf_is_never_registered() {
    let pcff_non_utf8 = b"PCFF\x00\x01\xFF\xFE\x80\x90legacy-binary";
    assert!(is_binary_pzf_bytes(pcff_non_utf8));
    assert!(is_binary_pzf_bytes(b"PCFF"));
    assert!(!is_binary_pzf_bytes(b"PCF"));
    assert!(!is_binary_pzf_bytes(b"<PrismFile/>"));
    assert!(!is_binary_pzf_bytes(b"PK\x03\x04"));

    let expected = binary_pzf_unsupported_error();
    assert_eq!(expected, FormatError::UnsupportedFormat { reason: String::from(BINARY_PZF_UNSUPPORTED_MESSAGE) });

    assert_eq!(import_pzfx_bytes(pcff_non_utf8), Err(expected.clone()));
    assert_eq!(import_pzfx_str("PCFFascii"), Err(expected.clone()));
    assert_eq!(import_prism_bytes(pcff_non_utf8), Err(expected));

    let reg = FormatRegistry::default_registry();
    assert!(reg.importer_by_format("pzf").is_none());
    assert!(reg.importer_by_format(".pzf").is_none());
    assert!(reg.importer_for_path(Path::new("legacy.pzf")).is_none());
    assert!(reg.supported_import_formats().iter().all(|desc| desc.id != "pzf" && !desc.extensions.contains(&"pzf")));
}

#[test]
fn external_indexed_archive_dialect_imports_headerless_csv_without_losing_first_row() {
    // Minimized synthetic archive following the ID-indexed `.prism` structure.
    let headerless_csv = b"1.0,10.5,1.2,3\n2.0,22.0,1.8,3\n";
    let result_csv = b"0.991,4.25\n";
    let root_builder = ExternalArchiveZipBuilder::untitled()
        .sheet_title("tbl-uid-1", "Dose Curve")
        .register_analysis_uid("an-uid-1")
        .typed_sheet(
            "tbl-uid-1",
            "grid-uid-1",
            "xy",
            "y_sd_n",
            serde_json::json!({"xDataSet": "ds-x", "xDataSetFormat": "y_single"}),
            &["ds-y1"],
            "1.0,10.5,1.2,3\n2.0,22.0,1.8,3\n",
        )
        .dataset("ds-x", "Conc", &["real"])
        .dataset("ds-y1", "Response", &["real", "real", "int"])
        .entry("analyses/an-uid-1/result.csv", result_csv.as_slice());
    let root_entries = root_builder.into_entries();
    let root_zip = build_zip_entries(&root_entries.iter().map(|(k, v)| (k.as_str(), v.as_slice())).collect::<Vec<_>>());
    let rep = import_prism_bytes(&root_zip).unwrap();
    assert_eq!(rep.document.data_sheets.len(), 1);
    let ds = &rep.document.data_sheets[0];
    assert_eq!(ds.title, "Dose Curve");
    let TableArchetype::Xy(xy) = &ds.archetype else { panic!("expected XY table, got {:?}", ds.archetype) };
    assert_eq!(
        (xy.y_subcolumn_mode, xy.row_count(), xy.x_value_at(0), xy.x_value_at(1), xy.data_sets[0].title.as_str()),
        (SubcolumnMode::MeanSdN, 2, Some(1.0), Some(2.0), "Response")
    );
    assert_eq!(
        (
            &xy.data_sets[0].cell(0, 0).unwrap().value,
            &xy.data_sets[0].cell(0, 1).unwrap().value,
            &xy.data_sets[0].cell(0, 2).unwrap().value,
            &xy.data_sets[0].cell(1, 0).unwrap().value,
        ),
        (&CellValue::Number(10.5), &CellValue::Number(1.2), &CellValue::Number(3.0), &CellValue::Number(22.0))
    );

    // Nested `data/document.json` (found anywhere by filename) also routes to the external importer.
    let mut nested_entries: Vec<(String, Vec<u8>)> = root_entries
        .iter()
        .filter(|(k, _)| k != "analyses/an-uid-1/result.csv")
        .map(|(k, v)| (if k == "document.json" { "data/document.json".into() } else { k.clone() }, v.clone()))
        .collect();
    nested_entries.push(("preview.png".into(), b"\x89PNG\r\n\x1a\n".to_vec()));
    let nested_zip = build_zip_entries(&nested_entries.iter().map(|(k, v)| (k.as_str(), v.as_slice())).collect::<Vec<_>>());
    let nested_rep = import_prism_bytes(&nested_zip).unwrap();
    assert_eq!(nested_rep.document.data_sheets.len(), 1);
    assert_eq!(nested_rep.document.data_sheets[0].archetype.row_count(), 2);
    let sheet_json = &root_entries.iter().find(|(k, _)| k == "data/sheets/tbl-uid-1/sheet.json").unwrap().1;

    // `sheetAttributesMap`-only and `sheets.analyses`-only variants stay on the external path and
    // never fall back to `import_csv_pass` for unindexed CSVs.
    let attrs_only_zip =
        build_zip_entries(&[("document.json", br#"{"sheetAttributesMap":{"s1":{"title":"T"}}}"#), ("data/s1/data.csv", headerless_csv)]);
    let attrs_rep = import_prism_bytes(&attrs_only_zip).unwrap();
    assert!(attrs_rep.document.data_sheets.is_empty(), "unlisted CSV must not be imported as a data sheet");

    let analyses_only_zip = build_zip_entries(&[("document.json", br#"{"sheets":{"analyses":["a1"]}}"#), ("analyses/a1/data.csv", result_csv)]);
    let analyses_rep = import_prism_bytes(&analyses_only_zip).unwrap();
    assert!(analyses_rep.document.data_sheets.is_empty(), "analysis CSV must not be imported as a data sheet");

    // Malformed external `document.json` refuses with a typed JSON error instead of falling back to `import_csv_pass`
    let malformed_indexed_zip = build_zip_entries(&[
        ("document.json", br#"{"sheets":{"data":["tbl-uid-1"]},"sheetAttributesMap":{"tbl-uid-1":{"#),
        ("data/sheets/tbl-uid-1/data.csv", headerless_csv),
    ]);
    assert!(matches!(import_prism_bytes(&malformed_indexed_zip), Err(FormatError::Json(_))));

    let truncated_with_sheet_marker_zip = build_zip_entries(&[
        ("document.json", b"{\"truncated"),
        ("data/sheets/tbl-uid-1/sheet.json", sheet_json),
        ("data/sheets/tbl-uid-1/data.csv", headerless_csv),
    ]);
    assert!(matches!(import_prism_bytes(&truncated_with_sheet_marker_zip), Err(FormatError::Json(_))));

    // Control 1: CurveBook-native embedded `document.json` with `data_sheets` still imports cleanly.
    let mut native_doc = ProjectDocument::new("Native Embedded").unwrap();
    native_doc.add_data_sheet(xy_sheet("d1", SubcolumnMode::Single, 1, 2)).unwrap();
    let native_zip = build_zip_entries(&[("document.json", &serde_json::to_vec(&native_doc).unwrap())]);
    let native_rep = import_prism_bytes(&native_zip).unwrap();
    assert_eq!(native_rep.document.title, "Native Embedded");
    assert_eq!(native_rep.document.data_sheets.len(), 1);

    // Control 2: `manifest.json` + headered CSV stays on the generic path and keeps passing.
    let generic_manifest_zip = build_zip_entries(&[
        ("manifest.json", br#"{"title":"Generic Synthetic","sheets":[{"id":"s1","title":"Dose","kind":"xy","csv_path":"sheets/s1.csv"}]}"#),
        ("sheets/s1.csv", b"X,Y\n1,10\n2,20\n"),
    ]);
    let generic_rep = import_prism_bytes(&generic_manifest_zip).unwrap();
    assert_eq!(generic_rep.document.title, "Generic Synthetic");
    assert_eq!(generic_rep.document.data_sheets.len(), 1);

    // Control 3: Plain headered CSV ZIP (no `document.json`) stays on the generic path.
    let plain_csv_zip = build_zip_entries(&[("tables/dose.csv", b"A,B\n1,2\n3,4\n")]);
    assert_eq!(import_prism_bytes(&plain_csv_zip).unwrap().document.data_sheets.len(), 1);
}
