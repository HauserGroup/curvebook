//! Release-compatibility, load-normalization (`T1C-4`), streaming Waffle counting (`T1C-1`),
//! and per-result-tab streaming budget (`T1C-6`) tests for `.curvebook` archives.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use curvebook_doc::{
    AnalysisKind, Cell, ColumnDesignHint, ColumnTable, DataSheet, DocError, GraphSheet, GraphSpec, MAX_RESULT_TAB_CELLS, NamedCheckpoint,
    OneWayAnovaSpec, PartsOfWholeLayout, PartsOfWholeTable, ProjectDocument, ResultCell, ResultSheet, ResultStatus, ResultTab, ResultTabKind,
    SheetId, TableArchetype,
};
use curvebook_format::plate::parse_cbplate_json_with_warnings;
use curvebook_format::versioned::parse_preferences_json_with_warnings;
use curvebook_format::{
    FormatError, ZipArchive, ZipWriter, open_project_bytes, open_project_bytes_with_warnings, save_project_bytes, serialize_cbplate_json,
    validate_project_document,
};
use serde_json::{Value, json};

const ALPHA1_COMPAT_BYTES: &[u8] = include_bytes!("../fixtures/compat/alpha.1/project.curvebook");
const ALPHA2_COMPAT_BYTES: &[u8] = include_bytes!("../fixtures/compat/alpha.2/project.curvebook");
const ALPHA3_COMPAT_BYTES: &[u8] = include_bytes!("../fixtures/compat/alpha.3/project.curvebook");
const ALPHA3_UNTRIMMED_NOTE_BYTES: &[u8] = include_bytes!("../fixtures/compat/alpha.3/untrimmed-note-id.curvebook");
const ALPHA3_LONG_CP_BYTES: &[u8] = include_bytes!("../fixtures/compat/alpha.3/long-checkpoint-id.curvebook");
const ALPHA4_COMPAT_BYTES: &[u8] = include_bytes!("../fixtures/compat/alpha.4/project.curvebook");
const V030_COMPAT_BYTES: &[u8] = include_bytes!("../fixtures/compat/v0.3.0/project.curvebook");
const V030_TEMPLATE_BYTES: &[u8] = include_bytes!("../fixtures/compat/v0.3.0/project.cbtemplate");

fn rewrite_archive_doc_json(bytes: &[u8], mutate: impl FnOnce(&str) -> String) -> Vec<u8> {
    let zip = ZipArchive::from_bytes(bytes).unwrap();
    let doc_text = std::str::from_utf8(zip.get("document.json").unwrap()).unwrap();
    let updated_doc = mutate(doc_text);
    let mut manifest: Value = serde_json::from_str(zip.get_utf8("manifest.json").unwrap().unwrap()).unwrap();
    manifest["document_crc32"] = json!(crc32fast::hash(updated_doc.as_bytes()));
    let mut zw = ZipWriter::new();
    for (name, payload) in zip.iter() {
        if name != "manifest.json" && name != "document.json" {
            zw.add_file(name, payload.to_vec()).unwrap();
        }
    }
    zw.add_file("manifest.json", serde_json::to_vec(&manifest).unwrap()).unwrap();
    zw.add_file("document.json", updated_doc.into_bytes()).unwrap();
    zw.finish().unwrap()
}

#[test]
fn release_compat_fixtures_open_save_and_reopen_identically() {
    let fixtures: [(&str, &[u8], bool); 7] = [
        ("alpha.1/project.curvebook", ALPHA1_COMPAT_BYTES, false),
        ("alpha.2/project.curvebook", ALPHA2_COMPAT_BYTES, false),
        ("alpha.3/project.curvebook", ALPHA3_COMPAT_BYTES, false),
        ("alpha.3/untrimmed-note-id.curvebook", ALPHA3_UNTRIMMED_NOTE_BYTES, true),
        ("alpha.3/long-checkpoint-id.curvebook", ALPHA3_LONG_CP_BYTES, true),
        ("alpha.4/project.curvebook", ALPHA4_COMPAT_BYTES, false),
        ("v0.3.0/project.curvebook", V030_COMPAT_BYTES, false),
    ];

    for (label, bytes, expect_warnings) in fixtures {
        let (doc1, open_warnings) = open_project_bytes_with_warnings(bytes).unwrap_or_else(|e| panic!("{label}: open failed: {e}"));
        if expect_warnings {
            assert!(!open_warnings.is_empty(), "{label}: expected normalization warning(s)");
        }
        let saved1 = save_project_bytes(&doc1).unwrap_or_else(|e| panic!("{label}: save failed: {e}"));
        let (doc2, reopened_warnings) = open_project_bytes_with_warnings(&saved1).unwrap_or_else(|e| panic!("{label}: reopen failed: {e}"));
        assert!(reopened_warnings.is_empty(), "{label}: reopened after save must produce 0 warnings, got: {reopened_warnings:?}");
        assert_eq!(doc2, doc1, "{label}: reopen equality failed");

        let saved2 = save_project_bytes(&doc2).unwrap();
        let doc3 = open_project_bytes(&saved2).unwrap();
        assert_eq!(doc3, doc1, "{label}: second round-trip equality failed");
    }
}

/// The archive, folder and template that v0.3.0 wrote from one document must keep every value that file holds:
/// nothing in the original JSON may be lost or changed except the schema version.
#[test]
fn v030_archive_folder_and_template_keep_every_stored_value() {
    fn assert_contains(new: &Value, old: &Value, path: &str) {
        match (new, old) {
            (Value::Object(n), Value::Object(o)) => {
                for (key, old_val) in o {
                    let at = format!("{path}/{key}");
                    match n.get(key) {
                        Some(new_val) => assert_contains(new_val, old_val, &at),
                        None => panic!("{at} was dropped (was {old_val})"),
                    }
                }
            }
            (Value::Array(n), Value::Array(o)) => {
                assert_eq!(n.len(), o.len(), "{path} length");
                for (idx, (new_val, old_val)) in n.iter().zip(o).enumerate() {
                    assert_contains(new_val, old_val, &format!("{path}/{idx}"));
                }
            }
            _ => assert_eq!(new, old, "{path}"),
        }
    }
    let original = |bytes: &[u8]| -> Value {
        let mut raw: Value = serde_json::from_slice(ZipArchive::from_bytes(bytes).unwrap().get("document.json").unwrap()).unwrap();
        assert_eq!(raw["schema_version"], 14, "fixture must be a real v0.3.0 file");
        raw["schema_version"] = json!(curvebook_doc::CURRENT_SCHEMA_VERSION);
        // Retired `GroupedTable::replicate_stacking` is stripped on migration to v20.
        if let Some(sheets) = raw.get_mut("data_sheets").and_then(Value::as_array_mut) {
            for ds in sheets {
                if let Some(grouped) = ds.get_mut("archetype").and_then(|a| a.get_mut("Grouped")).and_then(Value::as_object_mut) {
                    grouped.remove("replicate_stacking");
                }
            }
        }
        // Retired `ChecklistStatus::Pass` from pre-1.0 files deserializes as `Info` via serde alias,
        // and retired `NonlinearFitSpec::comparison: null` is stripped on migration to v20.
        if let Some(results) = raw.get_mut("result_sheets").and_then(Value::as_array_mut) {
            for res in results {
                if let Some(nl) = res
                    .get_mut("analysis")
                    .and_then(|a| a.get_mut("kind"))
                    .and_then(|k| k.get_mut("NonlinearRegression"))
                    .and_then(Value::as_object_mut)
                    && nl.get("comparison") == Some(&Value::Null)
                {
                    nl.remove("comparison");
                }
                if let Some(checklist) = res.get_mut("checklist").and_then(Value::as_array_mut) {
                    for item in checklist {
                        if item.get("status") == Some(&json!("Pass")) {
                            item["status"] = json!("Info");
                        }
                    }
                }
            }
        }
        raw
    };

    let (archive_doc, warnings) = open_project_bytes_with_warnings(V030_COMPAT_BYTES).unwrap();
    assert!(warnings.is_empty(), "{warnings:?}");
    assert_eq!((archive_doc.data_sheets.len(), archive_doc.result_sheets.len(), archive_doc.graph_sheets.len()), (3, 3, 3));
    assert_contains(&serde_json::to_value(&archive_doc).unwrap(), &original(V030_COMPAT_BYTES), "");

    let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/compat/v0.3.0/project.curvebook.d");
    let folder_doc = curvebook_format::open_project_unpacked_dir(&folder).unwrap();
    assert_eq!(folder_doc.data_sheets, archive_doc.data_sheets);
    assert_eq!(folder_doc.result_sheets, archive_doc.result_sheets);
    assert_eq!(folder_doc.graph_sheets, archive_doc.graph_sheets);

    let template = curvebook_format::archive::open_template_bytes(V030_TEMPLATE_BYTES).unwrap();
    assert_contains(&serde_json::to_value(&template).unwrap(), &original(V030_TEMPLATE_BYTES), "");
}

#[test]
fn t1c4_alpha3_untrimmed_note_id_and_long_checkpoint_id_strictly_fail_raw_and_normalize_on_load() {
    // Variant 1: untrimmed floating note ID (" note-1 ") produced by v0.1.0-alpha.3 CLI.
    let note_zip = ZipArchive::from_bytes(ALPHA3_UNTRIMMED_NOTE_BYTES).unwrap();
    let note_raw_doc = note_zip.get("document.json").unwrap();
    assert!(
        serde_json::from_slice::<ProjectDocument>(note_raw_doc).is_err(),
        "raw alpha.3 untrimmed note ID must fail strict ProjectDocument deserialization before load normalization"
    );

    let (note_doc, note_warnings) = open_project_bytes_with_warnings(ALPHA3_UNTRIMMED_NOTE_BYTES).unwrap();
    assert!(
        note_warnings.iter().any(|w| w.contains("note-1") && w.contains("whitespace")),
        "expected trimmed-whitespace warning for untrimmed note ID, got {note_warnings:?}"
    );
    assert_eq!(note_doc.data_sheets[0].floating_notes[0].id.as_str(), "note-1");

    // Variant 2: 300-byte checkpoint ID produced by v0.1.0-alpha.3 CLI.
    let cp_zip = ZipArchive::from_bytes(ALPHA3_LONG_CP_BYTES).unwrap();
    let cp_raw_doc: ProjectDocument = serde_json::from_slice(cp_zip.get("document.json").unwrap()).unwrap();
    assert_eq!(cp_raw_doc.checkpoints[0].id.len(), 300);
    assert!(
        matches!(validate_project_document(&cp_raw_doc), Err(FormatError::Doc(DocError::InvalidIdentifier { .. }))),
        "raw 300-byte checkpoint ID must fail Strict validate_project_document"
    );

    let (cp_doc, cp_warnings) = open_project_bytes_with_warnings(ALPHA3_LONG_CP_BYTES).unwrap();
    assert!(
        cp_warnings.iter().any(|w| w.contains("checkpoint id") && w.contains("256")),
        "expected shortened-checkpoint warning, got {cp_warnings:?}"
    );
    assert!(cp_doc.checkpoints[0].id.len() <= 256);

    // Checkpoint snapshot containing an untrimmed note ID also normalizes and re-serializes cleanly.
    let mut snap_source = ProjectDocument::new("Snapshot Source").unwrap();
    snap_source
        .add_data_sheet(
            DataSheet::new("d1", "D1", TableArchetype::Column(ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, 1).unwrap())).unwrap(),
        )
        .unwrap();
    let mut outer = snap_source.clone();
    outer.checkpoints.push(NamedCheckpoint {
        id: String::from("cp-snap"),
        name: String::from("Snap"),
        note: String::new(),
        created_utc: String::from("2026-11-30T00:00:00Z"),
        snapshot_json: serde_json::to_string(&snap_source).unwrap(),
    });
    let valid_outer = save_project_bytes(&outer).unwrap();
    let dirty_outer = rewrite_archive_doc_json(&valid_outer, |raw| {
        let mut v: Value = serde_json::from_str(raw).unwrap();
        let mut snap: Value = serde_json::from_str(v["checkpoints"][0]["snapshot_json"].as_str().unwrap()).unwrap();
        snap["data_sheets"][0]["floating_notes"] = json!([{
            "id": " snap-note ",
            "fill_color": {"r": 255, "g": 247, "b": 204, "a": 255},
            "bounds_pt": {"x": 10.0, "y": 10.0, "width": 100.0, "height": 50.0},
            "minimized": false,
            "body_markdown": "inside snapshot"
        }]);
        v["checkpoints"][0]["snapshot_json"] = Value::String(serde_json::to_string(&snap).unwrap());
        serde_json::to_string(&v).unwrap()
    });
    let (norm_outer, outer_warnings) = open_project_bytes_with_warnings(&dirty_outer).unwrap();
    assert!(outer_warnings.iter().any(|w| w.contains("snap-note")));
    let resaved = save_project_bytes(&norm_outer).unwrap();
    let (_final_doc, final_warnings) = open_project_bytes_with_warnings(&resaved).unwrap();
    assert!(final_warnings.is_empty());
}

#[test]
fn t1c1_v9_waffle10x10_counts_only_graph_layouts_and_handles_large_decoy_cells() {
    // 1. A large schema-v9 archive (>200k text cells containing literal `"Waffle10x10"`)
    //    must NOT trigger a full Value DOM parse and must emit zero Waffle warnings when no
    //    GraphSheet uses `PartsOfWholeLayout::Waffle10x10`.
    let mut decoy_doc = ProjectDocument::new("Waffle Decoy").unwrap();
    let rows = 50_000;
    let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 4, rows).unwrap();
    for ds in &mut col.data_sets {
        for r in 0..rows {
            ds.cells[r][0] = Cell::text(if r == 0 { "Waffle10x10" } else { "ctrl" });
        }
    }
    decoy_doc.add_data_sheet(DataSheet::new("d1", "Waffle10x10 Table", TableArchetype::Column(col)).unwrap()).unwrap();
    let decoy_bytes = save_project_bytes(&decoy_doc).unwrap();
    let (opened_decoy, decoy_warnings) = open_project_bytes_with_warnings(&decoy_bytes).unwrap();
    assert!(decoy_warnings.is_empty(), "decoy `Waffle10x10` strings must emit 0 warnings, got {decoy_warnings:?}");
    assert_eq!(opened_decoy, decoy_doc);

    // 2. Real legacy `Waffle10x10` in GraphSheet + decoy string in cell reports exact count = 1.
    let mut parts_doc = ProjectDocument::new("Real Waffle").unwrap();
    let mut parts = PartsOfWholeTable::new(1, 2).unwrap();
    parts.slice_labels[0] = String::from("Waffle10x10");
    parts.data_sets[0].cells[0][0] = Cell::number(40.0);
    parts.data_sets[0].cells[1][0] = Cell::number(60.0);
    parts_doc.add_data_sheet(DataSheet::new("d-parts", "Waffle10x10 Data", TableArchetype::PartsOfWhole(parts)).unwrap()).unwrap();
    let mut gspec = GraphSpec::default_for_data_sheet(&parts_doc.data_sheets[0]);
    gspec.series[0].gdo = curvebook_doc::GraphicalDataObject::PartsOfWhole { layout: PartsOfWholeLayout::Donut, show_center_total: true };
    parts_doc
        .add_graph_sheet(GraphSheet {
            id: SheetId::new("g-parts"),
            title: String::from("Waffle10x10 Title"),
            initialized: true,
            spec: gspec,
            floating_notes: Vec::new(),
            color_tag: None,
            origin: None,
        })
        .unwrap();
    let saved_parts = save_project_bytes(&parts_doc).unwrap();
    let legacy_parts = rewrite_archive_doc_json(&saved_parts, |raw| {
        let mut v: Value = serde_json::from_str(raw).unwrap();
        v["graph_sheets"][0]["spec"]["series"][0]["gdo"]["PartsOfWhole"]["layout"] = Value::String(String::from("Waffle10x10"));
        serde_json::to_string(&v).unwrap()
    });
    let (opened_parts, parts_warnings) = open_project_bytes_with_warnings(&legacy_parts).unwrap();
    assert!(
        parts_warnings.iter().any(|w| w.contains("normalized 1 legacy")),
        "expected exact count of 1 graph Waffle10x10 series (ignoring data/title strings), got {parts_warnings:?}"
    );
    assert_eq!(opened_parts, parts_doc);
}

#[test]
fn t1c6_oversized_single_result_tab_is_rejected_below_global_20m_budget() {
    let mut doc = ProjectDocument::new("Oversized Tab").unwrap();
    doc.add_data_sheet(
        DataSheet::new("d1", "D1", TableArchetype::Column(ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, 1).unwrap())).unwrap(),
    )
    .unwrap();
    let mut rs =
        ResultSheet::new(curvebook_doc::AnalysisSpec::new("r1", "d1", AnalysisKind::OneWayAnova(OneWayAnovaSpec::default())).unwrap()).unwrap();
    rs.status = ResultStatus::UpToDate;
    rs.tabs.push(ResultTab {
        id: String::from("main"),
        title: String::from("Main"),
        kind: ResultTabKind::ParametersAndConfidenceIntervals,
        column_headers: vec![String::from("C")],
        row_labels: Vec::new(),
        rows: vec![vec![ResultCell::Empty]],
        footnotes: Vec::new(),
    });
    doc.add_result_sheet(rs).unwrap();
    let base_bytes = save_project_bytes(&doc).unwrap();

    // 16_001 rows x 250 cols = 4_000_250 cells (> MAX_RESULT_TAB_CELLS = 4_000_000), yet well below 20M global seq budget.
    let single_row = format!("[{}]", vec!["\"Empty\""; 250].join(","));
    let huge_rows = format!("[{}]", vec![single_row.as_str(); 16_001].join(","));
    let mutated = rewrite_archive_doc_json(&base_bytes, |raw| {
        let mut v: Value = serde_json::from_str(raw).unwrap();
        v["result_sheets"][0]["tabs"][0]["rows"] = json!(["__T1C6_ROWS__"]);
        serde_json::to_string(&v).unwrap().replacen("[\"__T1C6_ROWS__\"]", &huge_rows, 1)
    });
    let err = open_project_bytes(&mutated).unwrap_err();
    let expected = format!("result tab cell count 4000250 exceeds maximum {MAX_RESULT_TAB_CELLS}");
    assert!(
        matches!(&err, FormatError::Json(msg) if msg.contains(&expected))
            || matches!(err, FormatError::Doc(DocError::TooManyCells { count: 4_000_250, max }) if max == MAX_RESULT_TAB_CELLS),
        "expected per-tab MAX_RESULT_TAB_CELLS rejection, got {err:?}"
    );
}

#[test]
fn plate_and_preferences_loads_normalize_recoverable_anomalies() {
    use curvebook_doc::{MAX_TITLE_BYTES, PlateGeometry, PlateWellRole};
    use curvebook_format::PlateMapFile;

    let long_name = "P".repeat(MAX_TITLE_BYTES + 128);
    let raw_plate = json!({
        "format_version": 1,
        "name": long_name,
        "geometry": "Wells96",
        "x_title": "Dose",
        "wells": vec![PlateWellRole::Blank; PlateGeometry::Wells96.well_count()],
    });
    let (loaded_plate, plate_warnings) = parse_cbplate_json_with_warnings(&raw_plate.to_string()).unwrap();
    assert!(!plate_warnings.is_empty());
    assert_eq!(loaded_plate.name.len(), MAX_TITLE_BYTES);
    assert!(serialize_cbplate_json(&loaded_plate, false).is_ok());

    let strict_err = PlateMapFile::new("X".repeat(MAX_TITLE_BYTES + 1), PlateGeometry::Wells96, "Dose", vec![PlateWellRole::Blank; 96]).unwrap_err();
    assert!(matches!(strict_err, FormatError::Doc(DocError::TitleTooLong { .. })));

    let (prefs, pref_warnings) = parse_preferences_json_with_warnings(r#"{"version":1,"locale":"   ","theme":"","shortcuts":{}}"#).unwrap();
    assert_eq!(prefs.locale, None);
    assert_eq!(prefs.theme, None);
    assert_eq!(pref_warnings.len(), 2);
}

#[test]
fn legacy_default_specs_and_cached_results_reopen_identically_across_schema_versions() {
    use curvebook_doc::{
        AnalysisSpec, CURRENT_SCHEMA_VERSION, ErrorBarMetric, ErrorBarSpec, MultiplicityMethod, MultiplicitySpec, OneWayMethod, ResultScalarEntry,
        TwoGroupMethod, TwoGroupSpec,
    };

    let mut doc = ProjectDocument::new("Legacy Defaults Reopen Guard").unwrap();
    let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 3, 4).unwrap();
    col.data_sets[0].title = String::from("Ctrl");
    col.data_sets[1].title = String::from("Low");
    col.data_sets[2].title = String::from("High");
    for (c_idx, vals) in [[10.0, 11.0, 12.0, 13.0], [15.0, 16.0, 17.0, 18.0], [22.0, 23.0, 24.0, 25.0]].into_iter().enumerate() {
        for (r_idx, v) in vals.into_iter().enumerate() {
            col.data_sets[c_idx].cells[r_idx] = vec![Cell::number(v)];
        }
    }
    let ds = DataSheet::new("data-guard", "Groups", TableArchetype::Column(col)).unwrap();
    let mut graph = GraphSheet::new_uninitialized_for_data("graph-guard", &ds).unwrap();
    graph.initialized = true;
    for series in &mut graph.spec.series {
        series.y_error_bars = Some(ErrorBarSpec { metric: ErrorBarMetric::Sd, ..ErrorBarSpec::default() });
    }
    doc.add_data_sheet(ds).unwrap();
    doc.add_graph_sheet(graph).unwrap();

    let mut tg_spec = AnalysisSpec::new(
        "res-tg-guard",
        "data-guard",
        AnalysisKind::TwoGroupComparison(TwoGroupSpec { method: TwoGroupMethod::UnpairedT, ..TwoGroupSpec::default() }),
    )
    .unwrap();
    tg_spec.selected_data_sets = vec![0, 1];
    let mut tg_res = ResultSheet::new(tg_spec).unwrap();
    tg_res.status = ResultStatus::UpToDate;
    tg_res.scalars.push(ResultScalarEntry { key: String::from("P value"), data_set_index: None, value: 0.001234, units: None });
    doc.add_result_sheet(tg_res).unwrap();

    let anova_spec = AnalysisSpec::new(
        "res-anova-guard",
        "data-guard",
        AnalysisKind::OneWayAnova(OneWayAnovaSpec {
            method: OneWayMethod::OrdinaryAnova,
            multiplicity: MultiplicitySpec { method: MultiplicityMethod::None, ..MultiplicitySpec::default() },
            ..OneWayAnovaSpec::default()
        }),
    )
    .unwrap();
    let mut anova_res = ResultSheet::new(anova_spec).unwrap();
    anova_res.status = ResultStatus::UpToDate;
    anova_res.scalars.push(ResultScalarEntry { key: String::from("P value"), data_set_index: None, value: 0.000042, units: None });
    doc.add_result_sheet(anova_res).unwrap();

    let base_bytes = save_project_bytes(&doc).unwrap();

    for schema_ver in 1..=CURRENT_SCHEMA_VERSION {
        let versioned_bytes = rewrite_archive_doc_json(&base_bytes, |raw| {
            let mut v: Value = serde_json::from_str(raw).unwrap();
            v["schema_version"] = json!(schema_ver);
            serde_json::to_string(&v).unwrap()
        });
        let zip = ZipArchive::from_bytes(&versioned_bytes).unwrap();
        let mut manifest: Value = serde_json::from_str(zip.get_utf8("manifest.json").unwrap().unwrap()).unwrap();
        manifest["schema_version"] = json!(schema_ver);
        let mut zw = ZipWriter::new();
        for (name, payload) in zip.iter() {
            if name != "manifest.json" {
                zw.add_file(name, payload.to_vec()).unwrap();
            }
        }
        zw.add_file("manifest.json", serde_json::to_vec(&manifest).unwrap()).unwrap();
        let archive_bytes = zw.finish().unwrap();

        let reopened = open_project_bytes(&archive_bytes).unwrap_or_else(|e| panic!("schema_version {schema_ver}: reopen failed: {e}"));
        assert_eq!(reopened.schema_version, CURRENT_SCHEMA_VERSION);

        let reopened_tg = reopened.result_sheet(&SheetId::new("res-tg-guard")).unwrap();
        assert_eq!(reopened_tg.status, ResultStatus::UpToDate);
        assert!(
            matches!(reopened_tg.analysis.kind, AnalysisKind::TwoGroupComparison(ref s) if s.method == TwoGroupMethod::UnpairedT),
            "schema v{schema_ver}: TwoGroupSpec.method must remain UnpairedT"
        );
        assert_eq!(reopened_tg.lookup_scalar("P value", None), Some(0.001234));

        let reopened_anova = reopened.result_sheet(&SheetId::new("res-anova-guard")).unwrap();
        assert_eq!(reopened_anova.status, ResultStatus::UpToDate);
        assert!(
            matches!(
                reopened_anova.analysis.kind,
                AnalysisKind::OneWayAnova(ref s)
                    if s.method == OneWayMethod::OrdinaryAnova && s.multiplicity.method == MultiplicityMethod::None
            ),
            "schema v{schema_ver}: OneWayAnovaSpec method/multiplicity must remain OrdinaryAnova/None"
        );
        assert_eq!(reopened_anova.lookup_scalar("P value", None), Some(0.000042));

        let reopened_graph = reopened.graph_sheet(&SheetId::new("graph-guard")).unwrap();
        assert!(
            reopened_graph.spec.series.iter().all(|s| s.y_error_bars.is_some_and(|eb| eb.metric == ErrorBarMetric::Sd)),
            "schema v{schema_ver}: ErrorBarSpec.metric must remain Sd"
        );
    }
}

#[test]
fn example_curvebook_projects_load_and_compile_cleanly() {
    use std::path::Path;

    let examples_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples");
    let expected = ["dose-response-ic50.curvebook", "one-way-anova.curvebook", "multi-panel-layout.curvebook"];

    let mut discovered: Vec<std::path::PathBuf> = std::fs::read_dir(&examples_dir)
        .unwrap_or_else(|e| panic!("failed to read {}: {e}", examples_dir.display()))
        .filter_map(|entry| entry.ok().map(|e| e.path()))
        .filter(|p| p.extension().and_then(|s| s.to_str()) == Some("curvebook"))
        .collect();
    discovered.sort();

    for name in expected {
        assert!(
            discovered.iter().any(|p| p.file_name().and_then(|s| s.to_str()) == Some(name)),
            "missing expected runnable example `{name}` in {}",
            examples_dir.display()
        );
    }

    for path in &discovered {
        let label = path.file_name().and_then(|s| s.to_str()).unwrap_or("<unknown>");
        let (doc, warnings) =
            curvebook_format::open_project_file_with_warnings(path).unwrap_or_else(|e| panic!("{label}: failed to open example project: {e}"));
        assert!(warnings.is_empty(), "{label}: expected 0 load warnings, got: {warnings:?}");
        assert!(!doc.data_sheets.is_empty(), "{label}: expected at least one data sheet");
        assert!(!doc.result_sheets.is_empty(), "{label}: expected at least one result sheet");
        assert!(!doc.graph_sheets.is_empty(), "{label}: expected at least one graph sheet");

        for graph in &doc.graph_sheets {
            let scene =
                curvebook_chart::compile_graph(graph, &doc).unwrap_or_else(|e| panic!("{label}: failed to compile graph `{}`: {e}", graph.id));
            assert!(!scene.primitives.is_empty(), "{label}: graph `{}` compiled to empty scene", graph.id);
        }
        for layout in &doc.layout_sheets {
            let scene =
                curvebook_chart::compile_layout(layout, &doc).unwrap_or_else(|e| panic!("{label}: failed to compile layout `{}`: {e}", layout.id));
            assert!(!scene.primitives.is_empty(), "{label}: layout `{}` compiled to empty scene", layout.id);
        }

        let resaved = save_project_bytes(&doc).unwrap_or_else(|e| panic!("{label}: save round-trip failed: {e}"));
        let reopened = open_project_bytes(&resaved).unwrap_or_else(|e| panic!("{label}: reopen round-trip failed: {e}"));
        assert_eq!(reopened, doc, "{label}: round-trip document mismatch");
    }
}

#[test]
fn storage_contract_migration_future_refusal_and_reopen_preserves_legacy_defaults() {
    use curvebook_doc::analysis::AlternativeHypothesis;
    use curvebook_doc::{
        AnalysisSpec, CURRENT_SCHEMA_VERSION, ConfidenceLevel, ContingencySpec, FigureStyleProfile, GraphSheet, GraphSpec, MultiplicityMethod,
        MultiplicitySpec, SeriesStyleOverrideFlags, SurvivalAnalysisSpec, SurvivalOtherValuePolicy, TransformAnalysisSpec, TwoGroupMethod,
        TwoGroupSpec,
    };
    use curvebook_format::archive::{ensure_existing_archive_not_newer_bytes, migrate_document_json};

    fn repack_with_version(base_zip: &[u8], doc_json: &Value, schema_version: u32) -> Vec<u8> {
        let zip = ZipArchive::from_bytes(base_zip).unwrap();
        let mut manifest: Value = serde_json::from_str(zip.get_utf8("manifest.json").unwrap().unwrap()).unwrap();
        let doc_bytes = serde_json::to_vec(doc_json).unwrap();
        manifest["schema_version"] = json!(schema_version);
        manifest["document_crc32"] = json!(crc32fast::hash(&doc_bytes));
        let mut zw = ZipWriter::new();
        for (name, payload) in zip.iter() {
            if name != "manifest.json" && name != "document.json" {
                zw.add_file(name, payload.to_vec()).unwrap();
            }
        }
        zw.add_file("manifest.json", serde_json::to_vec(&manifest).unwrap()).unwrap();
        zw.add_file("document.json", doc_bytes).unwrap();
        zw.finish().unwrap()
    }

    let mut doc = ProjectDocument::new("Contract Fixture").unwrap();
    let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 4).unwrap();
    col.data_sets[0].title = String::from("Ctrl");
    col.data_sets[1].title = String::from("Drug");
    for r in 0..4 {
        col.data_sets[0].cells[r][0] = Cell::number(r as f64 + 1.0);
        col.data_sets[1].cells[r][0] = Cell::number(r as f64 + 3.0);
    }
    doc.add_data_sheet(DataSheet::new("ds-1", "Data", TableArchetype::Column(col)).unwrap()).unwrap();

    let mut tg = TwoGroupSpec {
        method: TwoGroupMethod::UnpairedT,
        two_tailed: false,
        alternative: Some(AlternativeHypothesis::Less),
        ..TwoGroupSpec::default()
    };
    tg.multiplicity.method = MultiplicityMethod::None;
    let mut tg_analysis = AnalysisSpec::new("res-tg", "ds-1", AnalysisKind::TwoGroupComparison(tg)).unwrap();
    tg_analysis.confidence_level = ConfidenceLevel::new(99.9).unwrap();
    let mut tg_res = ResultSheet::new(tg_analysis).unwrap();
    tg_res.frozen = true;
    tg_res.status = ResultStatus::FrozenStale;
    doc.result_sheets.push(tg_res);
    let imp_spec = AnalysisSpec::new(
        "res-imp",
        "ds-1",
        AnalysisKind::ImportedSnapshot(curvebook_doc::ImportedSnapshotSpec { original_kind_label: String::from("t test") }),
    )
    .unwrap();
    doc.result_sheets.push(ResultSheet::new_imported(imp_spec, "external", "t test", "Preserved provenance").unwrap());

    let cont = ContingencySpec { null_proportion: Some(0.3), ..ContingencySpec::default() };
    doc.result_sheets.push(ResultSheet::new(AnalysisSpec::new("res-cont", "ds-1", AnalysisKind::Contingency(cont)).unwrap()).unwrap());

    let km = SurvivalAnalysisSpec::KaplanMeier {
        log_rank_mantel_cox: true,
        gehan_breslow_wilcoxon: false,
        trend_test: false,
        asymmetrical_greenwood_ci: true,
        multiplicity: MultiplicitySpec::default(),
        mv_time_column: None,
        mv_status_column: None,
        mv_group_column: None,
        status_codes: Some(curvebook_doc::SurvivalStatusCodes {
            event: Some(curvebook_doc::SurvivalStatusCode::Number(2.0)),
            censored: Some(curvebook_doc::SurvivalStatusCode::Number(5.0)),
        }),
        treat_other_as: SurvivalOtherValuePolicy::Exclude,
        ratio_median_ci: false,
        mv_status_columns: Vec::new(),
        mv_group_columns: Vec::new(),
        compute_rmst: false,
        rmst_horizon: None,
        reference_group: None,
        display_metric: None,
    };
    doc.result_sheets.push(ResultSheet::new(AnalysisSpec::new("res-km", "ds-1", AnalysisKind::Survival(km)).unwrap()).unwrap());

    doc.result_sheets.push(
        ResultSheet::new(
            AnalysisSpec::new(
                "res-sim",
                "ds-1",
                AnalysisKind::Transform(TransformAnalysisSpec::Simulate {
                    seed: 123_456,
                    row_count: 5,
                    replicates: 2,
                    x_min: 0.0,
                    x_max: 4.0,
                    equation_id: String::from("line"),
                    parameters: vec![(String::from("slope"), 2.0)],
                    noise: curvebook_doc::SimulationNoise::None,
                    simulation_mode: None,
                }),
            )
            .unwrap(),
        )
        .unwrap(),
    );

    let mut gspec = GraphSpec::default_for_data_sheet(&doc.data_sheets[0]);
    gspec.figure_style.profile = FigureStyleProfile::UnifiedV1;
    gspec.series[0].style_overrides = SeriesStyleOverrideFlags { marker_shape: true, ..SeriesStyleOverrideFlags::default() };
    doc.graph_sheets.push(GraphSheet {
        id: SheetId::new("graph-1"),
        title: String::from("Graph"),
        initialized: true,
        spec: gspec,
        floating_notes: Vec::new(),
        color_tag: None,
        origin: None,
    });

    // Save, copy, and reopen idempotently.
    let saved = save_project_bytes(&doc).unwrap();
    let copied_bytes = saved.clone();
    let reopened = open_project_bytes(&copied_bytes).unwrap();
    assert_eq!(reopened, doc);
    assert_eq!(reopened.result_sheets[0].status, ResultStatus::FrozenStale);
    assert!(reopened.result_sheets[0].frozen);
    assert_eq!(reopened.result_sheets[1].status, ResultStatus::Imported);
    assert!(reopened.result_sheets[1].provenance.is_imported());
    assert_eq!(reopened.result_sheets[0].analysis.confidence_level.percent(), 99.9);
    assert_eq!(reopened.graph_sheets[0].spec.figure_style.profile, FigureStyleProfile::UnifiedV1);
    assert!(reopened.graph_sheets[0].spec.series[0].style_overrides.marker_shape);

    // Explicitly stamped `"LegacyV1"` payloads from 0.x archives deserialize cleanly as `UnifiedV1`.
    let mut legacy_profile_json = serde_json::to_value(&doc).unwrap();
    legacy_profile_json["graph_sheets"][0]["spec"]["figure_style"]["profile"] = json!("LegacyV1");
    let legacy_profile_archive = repack_with_version(&saved, &legacy_profile_json, CURRENT_SCHEMA_VERSION);
    let reopened_legacy_profile = open_project_bytes(&legacy_profile_archive).unwrap();
    assert_eq!(reopened_legacy_profile.graph_sheets[0].spec.figure_style.profile, FigureStyleProfile::UnifiedV1);

    // Simulate a genuine v16 archive (manifest + document at schema 16) omitting v17's `multiplicity`.
    let mut v16_json = serde_json::to_value(&doc).unwrap();
    v16_json["schema_version"] = json!(16);
    if let Some(tg_obj) = v16_json["result_sheets"][0]["analysis"]["kind"]["TwoGroupComparison"].as_object_mut() {
        tg_obj.remove("multiplicity");
    }
    let migrated_v16 = migrate_document_json(v16_json.clone(), 16).unwrap();
    assert_eq!(migrated_v16["schema_version"], json!(CURRENT_SCHEMA_VERSION));
    let v16_archive = repack_with_version(&saved, &v16_json, 16);
    let from_v16 = open_project_bytes(&v16_archive).unwrap();
    if let AnalysisKind::TwoGroupComparison(spec) = &from_v16.result_sheets[0].analysis.kind {
        assert_eq!(spec.method, TwoGroupMethod::UnpairedT);
        assert_eq!(spec.alternative, Some(AlternativeHypothesis::Less));
        assert_eq!(spec.multiplicity.method, MultiplicityMethod::None);
    } else {
        panic!("expected TwoGroupComparison");
    }

    // Future schema (CURRENT + 1) with hypothetical additive 1.x fields is refused on open AND overwrite preflight.
    let future_ver = CURRENT_SCHEMA_VERSION + 1;
    let mut future_json = serde_json::to_value(&doc).unwrap();
    future_json["schema_version"] = json!(future_ver);
    future_json["data_sheets"][0]["value_bounds"] = json!([{"row": 0, "col": 0, "subcol": 0, "kind": "below_limit", "limit": 0.5}]);
    future_json["data_sheets"][0]["visit_schedule"] = json!({"visits": ["Day 0", "Day 7"]});
    future_json["data_sheets"][0]["imputation_provenance"] = json!([]);
    let future_archive = repack_with_version(&saved, &future_json, future_ver);

    assert!(matches!(
        open_project_bytes(&future_archive),
        Err(FormatError::UnsupportedSchemaVersion { version, max_supported }) if version == future_ver && max_supported == CURRENT_SCHEMA_VERSION
    ));
    assert!(matches!(
        ensure_existing_archive_not_newer_bytes(&future_archive),
        Err(FormatError::UnsupportedSchemaVersion { version, max_supported }) if version == future_ver && max_supported == CURRENT_SCHEMA_VERSION
    ));
}

#[test]
fn study_design_v17_migration_v18_roundtrip_and_future_refusal() {
    use curvebook_doc::{CURRENT_SCHEMA_VERSION, StudyNormalizationBasis, StudySourceRef};

    // 1. A schema-v17 archive lacking `study_design` migrates cleanly to v18 with `None` (zero overhead).
    let mut legacy = ProjectDocument::new("V17 Study").unwrap();
    legacy
        .add_data_sheet(
            DataSheet::new("d-legacy", "Legacy", TableArchetype::MultipleVariables(curvebook_doc::MultipleVariablesTable::new(4, 3).unwrap()))
                .unwrap(),
        )
        .unwrap();
    let legacy_bytes = save_project_bytes(&legacy).unwrap();
    let v17_bytes = rewrite_archive_doc_json(&legacy_bytes, |raw| {
        let mut v: Value = serde_json::from_str(raw).unwrap();
        v["schema_version"] = json!(17);
        serde_json::to_string(&v).unwrap()
    });
    let migrated = open_project_bytes(&v17_bytes).expect("migrate v17 -> v18");
    assert_eq!(migrated.schema_version, CURRENT_SCHEMA_VERSION);
    assert!(migrated.data_sheets[0].study_design.is_none());

    // 2. Round-trip unnamed groups, nested cultures, day blocks, and normalization basis through v18 archive.
    let mut doc = ProjectDocument::new("Nested Culture Study").unwrap();
    let mut mv = curvebook_doc::MultipleVariablesTable::new(5, 4).unwrap();
    mv.variables[0].title = String::new(); // unnamed group column
    mv.variables[1].title = String::from("Culture");
    mv.variables[2].title = String::from("Donor");
    mv.variables[3].title = String::from("DayBlock");
    mv.variables[4].title = String::from("Viability");
    let mut ds = DataSheet::new("d-nested", "Assay", TableArchetype::MultipleVariables(mv)).unwrap();
    ds.study_design = Some(curvebook_doc::StudyDeclaration {
        allocation: Some(StudySourceRef::Level { col: 0, level_index: Some(0), label: None }),
        block: Some(StudySourceRef::Column { col: 3 }),
        parent: Some(StudySourceRef::Column { col: 1 }),
        independent_unit: Some(StudySourceRef::Column { col: 2 }),
        quantity_label: Some(String::from("Viability")),
        units: Some(String::from("%")),
        reference_group: Some(StudySourceRef::Level { col: 0, level_index: Some(1), label: None }),
        normalization_basis: Some(StudyNormalizationBasis::Reference { source: StudySourceRef::Level { col: 0, level_index: Some(1), label: None } }),
    });
    doc.add_data_sheet(ds).unwrap();
    let saved = save_project_bytes(&doc).expect("save v18 study_design archive");
    let reopened = open_project_bytes(&saved).expect("reopen v18 study_design archive");
    assert_eq!(reopened.schema_version, CURRENT_SCHEMA_VERSION);
    assert_eq!(reopened.data_sheets[0].study_design, doc.data_sheets[0].study_design);

    // 3. An older reader refuses `CURRENT_SCHEMA_VERSION + 1`.
    let future_bytes = rewrite_archive_doc_json(&saved, |raw| {
        let mut v: Value = serde_json::from_str(raw).unwrap();
        v["schema_version"] = json!(CURRENT_SCHEMA_VERSION + 1);
        serde_json::to_string(&v).unwrap()
    });
    let zip = ZipArchive::from_bytes(&future_bytes).unwrap();
    let mut manifest: Value = serde_json::from_str(zip.get_utf8("manifest.json").unwrap().unwrap()).unwrap();
    manifest["schema_version"] = json!(CURRENT_SCHEMA_VERSION + 1);
    let mut zw = ZipWriter::new();
    for (name, payload) in zip.iter() {
        if name != "manifest.json" {
            zw.add_file(name, payload.to_vec()).unwrap();
        }
    }
    zw.add_file("manifest.json", serde_json::to_vec(&manifest).unwrap()).unwrap();
    let future_archive = zw.finish().unwrap();
    assert!(matches!(
        open_project_bytes(&future_archive),
        Err(FormatError::UnsupportedSchemaVersion { version, max_supported })
            if version == CURRENT_SCHEMA_VERSION + 1 && max_supported == CURRENT_SCHEMA_VERSION
    ));
}
