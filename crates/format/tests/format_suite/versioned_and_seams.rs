//! Integration tests for C3 (atomic writes), C4 (versioned files), C5 (format registry seam),
//! and B5 (persisted Draft 2020-12 JSON Schemas).

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::sync::Arc;

use crate::common::{TempDirGuard, assert_no_lock_temp_or_evict_leftovers, build_zip_entries, open_dir_journal, sample_column_project};
use curvebook_doc::{CURRENT_SCHEMA_VERSION, ProjectDocument};
use curvebook_format::{
    BATCH_SCHEMA_V1, CURRENT_JOURNAL_VERSION, CURRENT_LOCK_VERSION, CURRENT_PREFERENCES_VERSION, CrashRecoveryJournal, CsvOptions, ExportOptions,
    ExportSource, Exporter, FormatDescriptor, FormatError, FormatKind, FormatRegistry, ImportOptions, ImportPayload, JOURNAL_FILE_NAME,
    JournalBackend, JournalLockLease, JournalOpRecord, LOCKFILE_NAME, MemoryJournalBackend, PreferencesFile, VersionStep, all_persisted_schemas,
    compute_record_crc32, export_datasheet_to_csv, import_prism_bytes, import_pzfx_bytes, instantiate_template_bytes, is_unpacked_project_dir,
    load_preferences_file, normalize_batch_manifest_v1, normalize_batch_manifest_v1_with_warnings, open_archive_bytes, open_project_bytes,
    open_project_unpacked_dir, open_template_bytes, parse_preferences_json, recovery::is_dead_local_owner, save_preferences_file, save_project_file,
    save_project_unpacked_dir, save_template_file, upgrade, validate_batch_manifest_version,
};
use serde_json::{Value, json};

fn step_1_to_2(val: &mut Value) -> Result<(), FormatError> {
    let obj = val.as_object_mut().ok_or_else(|| FormatError::Json(String::from("expected object")))?;
    obj.insert(String::from("v"), json!(2));
    obj.insert(String::from("migrated_from_1"), json!(true));
    Ok(())
}

fn step_2_to_3(val: &mut Value) -> Result<(), FormatError> {
    let obj = val.as_object_mut().ok_or_else(|| FormatError::Json(String::from("expected object")))?;
    obj.insert(String::from("v"), json!(3));
    obj.insert(String::from("migrated_from_2"), json!(true));
    Ok(())
}

#[test]
fn versioned_upgrade_steps_and_bounds() {
    let steps = [VersionStep { from_version: 1, apply: step_1_to_2 }, VersionStep { from_version: 2, apply: step_2_to_3 }];
    let upgraded = upgrade(json!({ "v": 1, "name": "alpha" }), 1, 1, 3, &steps).unwrap();
    assert_eq!(
        (&upgraded["v"], &upgraded["migrated_from_1"], &upgraded["migrated_from_2"], &upgraded["name"]),
        (&json!(3), &json!(true), &json!(true), &json!("alpha"))
    );
    assert_eq!(upgrade(json!({ "v": 3 }), 3, 1, 3, &steps).unwrap()["v"], 3);
    for (ver, slice) in [(4_u32, &steps[..]), (0, &steps[..]), (1, &steps[1..])] {
        assert_eq!(
            upgrade(json!({ "v": ver }), ver, 1, 3, slice).unwrap_err(),
            FormatError::UnsupportedSchemaVersion { version: ver, max_supported: 3 }
        );
    }
}

#[test]
fn preferences_migration_and_refuse_overwrite_newer_version() {
    let migrated = parse_preferences_json(r#"{ "theme": "paper", "shortcuts": { "save": "Cmd+S" }, "recent_limit": 12 }"#).unwrap();
    assert_eq!(
        (migrated.version, migrated.theme.as_deref(), migrated.shortcuts.get("save").map(String::as_str), migrated.extra.get("recent_limit")),
        (CURRENT_PREFERENCES_VERSION, Some("paper"), Some("Cmd+S"), Some(&json!(12)))
    );
    assert_eq!(
        parse_preferences_json(r#"{ "version": 99, "theme": "dark" }"#).unwrap_err(),
        FormatError::UnsupportedSchemaVersion { version: 99, max_supported: CURRENT_PREFERENCES_VERSION }
    );

    let dir = TempDirGuard::new("w8b-format-test").unwrap();
    let prefs_path = dir.child("nested").join("preferences.json");
    let mut prefs = PreferencesFile {
        locale: Some(String::from("en-US")),
        theme: Some(String::from("light")),
        shortcuts: BTreeMap::from([(String::from("export"), String::from("Cmd+E"))]),
        ..Default::default()
    };
    prefs.extra.insert(String::from("telemetry_opt_in"), json!(false));

    save_preferences_file(&prefs_path, &prefs).unwrap();
    assert_eq!(load_preferences_file(&prefs_path).unwrap(), prefs);

    let newer_disk = r#"{"version":99,"future_feature":{"enabled":true}}"#;
    fs::write(&prefs_path, newer_disk).unwrap();
    assert_eq!(
        save_preferences_file(&prefs_path, &prefs).unwrap_err(),
        FormatError::UnsupportedSchemaVersion { version: 99, max_supported: CURRENT_PREFERENCES_VERSION }
    );
    assert_eq!(fs::read_to_string(&prefs_path).unwrap(), newer_disk);

    let newer_mem = PreferencesFile { version: 2, ..Default::default() };
    assert_eq!(
        save_preferences_file(&dir.child("other.json"), &newer_mem).unwrap_err(),
        FormatError::UnsupportedSchemaVersion { version: 2, max_supported: CURRENT_PREFERENCES_VERSION }
    );
}

#[test]
fn batch_manifest_version_validation() {
    assert!(validate_batch_manifest_version(&json!({ "schema": BATCH_SCHEMA_V1 })).is_ok());
    assert_eq!(
        validate_batch_manifest_version(&json!({ "schema": "curvebook.batch.v2" })).unwrap_err(),
        FormatError::UnsupportedSchemaVersion { version: 2, max_supported: 1 }
    );
    for bad in [json!({ "schema": "lumencraft.batch.v1" }), json!({}), json!({ "schema": "unknown.format" })] {
        assert!(matches!(validate_batch_manifest_version(&bad), Err(FormatError::UnsupportedFormat { .. })), "{bad}");
    }
}

#[test]
fn journal_and_lock_version_validation_and_atomic_cleanup() {
    let record = JournalOpRecord::new(1, json!({ "op": "rename_sheet" })).unwrap();
    assert_eq!(
        (record.format_version, JournalOpRecord::from_json_str(&record.to_ndjson_line().unwrap()).unwrap()),
        (CURRENT_JOURNAL_VERSION, record.clone())
    );

    let legacy_rec = json!({ "seq": record.seq, "crc32": record.crc32, "command_json": record.command_json }).to_string();
    assert_eq!(JournalOpRecord::from_json_str(&legacy_rec).unwrap().format_version, 1);

    let future_rec = json!({ "format_version": 99, "seq": 1, "crc32": record.crc32, "command_json": { "op": "rename_sheet" } }).to_string();
    assert_eq!(
        JournalOpRecord::from_json_str(&future_rec).unwrap_err(),
        FormatError::UnsupportedSchemaVersion { version: 99, max_supported: CURRENT_JOURNAL_VERSION }
    );

    assert_eq!(JournalLockLease::new("session-1", 10_000, 5_000).unwrap().format_version, CURRENT_LOCK_VERSION);
    let future_lease =
        serde_json::to_vec(&json!({ "format_version": 5, "owner_id": "future-writer", "acquired_epoch_ms": 10_000, "ttl_ms": 5_000 })).unwrap();
    assert_eq!(
        JournalLockLease::from_json_bytes(&future_lease).unwrap_err(),
        FormatError::UnsupportedSchemaVersion { version: 5, max_supported: CURRENT_LOCK_VERSION }
    );

    let dir = TempDirGuard::new("w8b-format-test").unwrap();
    for (sub, fname, bytes, expected_ver, max_ver) in [
        ("recovery", JOURNAL_FILE_NAME, format!("{future_rec}\n").into_bytes(), 99, CURRENT_JOURNAL_VERSION),
        ("lock_recovery", LOCKFILE_NAME, future_lease, 5, CURRENT_LOCK_VERSION),
    ] {
        let d = dir.child(sub);
        fs::create_dir_all(&d).unwrap();
        fs::write(d.join(fname), bytes).unwrap();
        assert_eq!(
            open_dir_journal(&d, "writer", 5_000, 12_000).unwrap_err(),
            FormatError::UnsupportedSchemaVersion { version: expected_ver, max_supported: max_ver }
        );
    }

    let clean_dir = dir.child("clean_recovery");
    let (mut session, _) = open_dir_journal(&clean_dir, "writer-4", 5_000, 12_000).unwrap();
    session.renew_lease(13_000).unwrap();
    session.checkpoint(b"snap-bytes").unwrap();
    session.close_cleanly(b"snap-bytes").unwrap();

    let artifacts_dir = dir.child("artifacts");
    fs::create_dir_all(&artifacts_dir).unwrap();
    let doc = sample_column_project("Versioned Seams Study");
    save_project_file(&artifacts_dir.join("out.curvebook"), &doc).unwrap();
    save_template_file(&artifacts_dir.join("out.cbtemplate"), &doc).unwrap();
    save_project_unpacked_dir(&doc, &artifacts_dir.join("out.curvebook.d")).unwrap();
    assert_no_lock_temp_or_evict_leftovers(&artifacts_dir);
    assert_no_lock_temp_or_evict_leftovers(&clean_dir);
}

#[test]
fn format_registry_lookup_and_roundtrips() {
    let mut reg = FormatRegistry::default_registry();
    assert_eq!(
        reg.supported_import_formats().into_iter().map(|d| d.id).collect::<Vec<_>>(),
        vec!["curvebook", "curvebook.d", "cbtemplate", "cbplate", "prism", "pzfx", "xlsx", "csv", "tsv"]
    );
    assert_eq!(
        reg.supported_export_formats().into_iter().map(|d| d.id).collect::<Vec<_>>(),
        vec![
            "curvebook",
            "curvebook.d",
            "cbtemplate",
            "cbplate",
            "prism",
            "pzfx",
            "csv",
            "tsv",
            "json",
            "svg",
            "pdf",
            "png",
            "jpg",
            "tiff",
            "emf",
            "pptx",
            "docx"
        ]
    );
    assert_eq!(reg.exporter_by_format("prism").unwrap().descriptor().kind, FormatKind::ForeignProject);

    assert_eq!(
        (
            reg.importer_by_format("curvebook").unwrap().descriptor().kind,
            reg.importer_by_format(".CURVEBOOK.D").unwrap().descriptor().id,
            reg.exporter_by_format("tif").unwrap().descriptor().id
        ),
        (FormatKind::Archive, "curvebook.d", "tiff")
    );
    for (p, id) in [("nested/study.curvebook.d", "curvebook.d"), ("STUDY.PZFX", "pzfx"), ("legacy.prism", "prism"), ("workbook.XLSX", "xlsx")] {
        assert_eq!(reg.importer_for_path(Path::new(p)).unwrap().descriptor().id, id, "{p}");
    }
    assert_eq!(reg.importer_by_format("pzfx").unwrap().descriptor().label, ".pzfx files");
    assert_eq!(reg.importer_by_format("prism").unwrap().descriptor().label, ".prism files");
    assert_eq!(
        (
            reg.exporter_for_path(Path::new("figure.TIFF")).unwrap().descriptor().id,
            reg.exporter_for_path(Path::new("out.curvebook.d")).unwrap().descriptor().kind
        ),
        ("tiff", FormatKind::ProjectDir)
    );

    let dir = TempDirGuard::new("w8b-format-test").unwrap();
    let doc = sample_column_project("Versioned Seams Study");
    let unpacked = dir.child("bundle.curvebook.d");
    reg.exporter_for_path(&unpacked).unwrap().export_path(ExportSource::Document(&doc), &unpacked, &ExportOptions::default()).unwrap();
    assert_eq!(
        reg.importer_for_path(&unpacked).unwrap().import_path(&unpacked, &ImportOptions::default()).unwrap().into_document().unwrap().title,
        doc.title
    );

    let archive_bytes = reg.exporter_by_format("curvebook").unwrap().export_bytes(ExportSource::Document(&doc), &ExportOptions::default()).unwrap();
    assert_eq!(
        reg.importer_by_format("curvebook")
            .unwrap()
            .import_bytes(&archive_bytes, &ImportOptions::default())
            .unwrap()
            .into_document()
            .unwrap()
            .data_sheets
            .len(),
        1
    );

    let csv_bytes =
        reg.exporter_by_format("csv").unwrap().export_bytes(ExportSource::DataSheet(&doc.data_sheets[0]), &ExportOptions::default()).unwrap();
    assert!(matches!(
        reg.importer_by_format("csv").unwrap().import_bytes(&csv_bytes, &ImportOptions::default()).unwrap(),
        ImportPayload::DataSheet(_)
    ));
    assert!(matches!(
        reg.exporter_by_format("svg").unwrap().export_bytes(ExportSource::Document(&doc), &ExportOptions::default()),
        Err(FormatError::UnsupportedFormat { .. })
    ));

    struct CustomSvgExporter;
    impl Exporter for CustomSvgExporter {
        fn descriptor(&self) -> FormatDescriptor {
            FormatDescriptor { id: "svg", label: "Custom SVG", extensions: &["svg"], kind: FormatKind::FigureVector }
        }
        fn export_bytes(&self, _source: ExportSource<'_>, _opts: &ExportOptions) -> Result<Vec<u8>, FormatError> {
            Ok(b"<svg/>".to_vec())
        }
    }
    reg.register_exporter(Arc::new(CustomSvgExporter));
    assert_eq!(
        reg.exporter_for_path(Path::new("plot.svg")).unwrap().export_bytes(ExportSource::Document(&doc), &ExportOptions::default()).unwrap(),
        b"<svg/>"
    );
}

#[test]
fn persisted_schemas_cover_all_six_draft_2020_12_formats() {
    let schemas = all_persisted_schemas();
    assert_eq!(
        schemas.iter().map(|(n, _)| *n).collect::<Vec<_>>(),
        vec![
            "archive-manifest.schema.json",
            "document.schema.json",
            "batch-v1.schema.json",
            "preferences.schema.json",
            "journal-record.schema.json",
            "plate-map.schema.json",
        ]
    );
    for (name, schema) in &schemas {
        let obj = schema.as_object().unwrap();
        assert!(
            !obj.is_empty()
                && obj.get("$schema").and_then(Value::as_str) == Some("https://json-schema.org/draft/2020-12/schema")
                && obj.get("$id").and_then(Value::as_str).is_some_and(|s| !s.is_empty())
                && obj.get("title").and_then(Value::as_str).is_some_and(|s| !s.is_empty()),
            "{name}"
        );
    }
    let find = |k: &str| &schemas.iter().find(|(n, _)| *n == k).unwrap().1;
    assert!(find("batch-v1.schema.json")["properties"]["schema"]["const"] == BATCH_SCHEMA_V1 && find("batch-v1.schema.json").get("not").is_some());
    assert_eq!(find("preferences.schema.json")["additionalProperties"], json!(true));
    let journal = find("journal-record.schema.json");
    assert!(
        journal["oneOf"].as_array().map(Vec::len) == Some(2)
            && journal["$defs"].get("JournalOpRecord").is_some()
            && journal["$defs"].get("JournalLockLease").is_some()
    );
    let plate_map = find("plate-map.schema.json");
    assert_eq!(plate_map["properties"]["format_version"]["maximum"], json!(1));
    assert_eq!(plate_map["properties"]["wells"]["minItems"], json!(96));
    assert_eq!(plate_map["properties"]["wells"]["maxItems"], json!(384));
    assert!(plate_map["$defs"].get("PlateWellRole").is_some());
}

fn synthesize_legacy_archive_zip(doc: &ProjectDocument, kind: &str) -> Vec<u8> {
    let ds0 = &doc.data_sheets[0];
    let doc_bytes = serde_json::to_vec_pretty(doc).unwrap();
    let csv_bytes = export_datasheet_to_csv(ds0, &CsvOptions::csv()).unwrap().into_bytes();
    let manifest = json!({
        "format": "lumencraft-archive", "schema_version": CURRENT_SCHEMA_VERSION, "kind": kind, "title": doc.title,
        "document_crc32": crc32fast::hash(&doc_bytes),
        "sheets": [{ "id": ds0.id, "section": "Data", "title": ds0.title, "csv_path": "sheets/data-1.csv", "crc32": crc32fast::hash(&csv_bytes) }]
    });
    build_zip_entries(&[
        ("document.json", &doc_bytes),
        ("sheets/data-1.csv", &csv_bytes),
        ("manifest.json", &serde_json::to_vec_pretty(&manifest).unwrap()),
    ])
}

#[test]
fn explicit_rejection_of_legacy_lumencraft_archives_and_renamed_interchange_files() {
    let reg = FormatRegistry::default_registry();
    for id in ["lumencraft", ".lumencraft", "lumencraft.d", ".lumencraft.d", "lctemplate", ".lctemplate"] {
        assert!(reg.importer_by_format(id).is_none() && reg.exporter_by_format(id).is_none(), "{id}");
    }
    for p in ["legacy.lumencraft", "legacy.lctemplate", "legacy.lumencraft.d"] {
        assert!(reg.importer_for_path(Path::new(p)).is_none() && reg.exporter_for_path(Path::new(p)).is_none(), "{p}");
    }

    let doc = sample_column_project("Versioned Seams Study");
    let (legacy_proj, legacy_tpl) = (synthesize_legacy_archive_zip(&doc, "Project"), synthesize_legacy_archive_zip(&doc, "Template"));
    assert!(matches!(open_project_bytes(&legacy_proj), Err(FormatError::UnsupportedFormat { .. })));
    assert!(matches!(open_archive_bytes(&legacy_proj), Err(FormatError::UnsupportedFormat { .. })));
    assert!(matches!(open_template_bytes(&legacy_tpl), Err(FormatError::UnsupportedFormat { .. })));
    assert!(matches!(instantiate_template_bytes(&legacy_tpl, Some("Renamed")), Err(FormatError::UnsupportedFormat { .. })));
    assert!(matches!(import_prism_bytes(&legacy_proj), Err(FormatError::UnsupportedFormat { .. })));
    assert!(matches!(import_prism_bytes(&legacy_tpl), Err(FormatError::UnsupportedFormat { .. })));
    assert!(import_pzfx_bytes(&legacy_proj).is_err());

    let dir = TempDirGuard::new("w8b-format-test").unwrap();
    for (suffix, bytes) in [
        ("renamed.curvebook", &legacy_proj),
        ("renamed.cbtemplate", &legacy_tpl),
        ("renamed.prism", &legacy_proj),
        ("renamed_tpl.prism", &legacy_tpl),
        ("renamed.pzfx", &legacy_proj),
        ("renamed.csv", &legacy_proj),
        ("renamed.tsv", &legacy_proj),
    ] {
        let path = dir.child(suffix);
        fs::write(&path, bytes).unwrap();
        assert!(reg.importer_for_path(&path).unwrap().import_path(&path, &ImportOptions::default()).is_err(), "{suffix}");
    }
}

#[test]
fn explicit_rejection_of_legacy_unpacked_dirs_batch_manifests_and_owner_pids() {
    let reg = FormatRegistry::default_registry();
    let doc = sample_column_project("Versioned Seams Study");
    let dir = TempDirGuard::new("w8b-format-test").unwrap();

    let doc_bytes = serde_json::to_vec_pretty(&doc).unwrap();
    let legacy_manifest = serde_json::to_vec_pretty(&json!({ "format": "lumencraft-archive", "schema_version": CURRENT_SCHEMA_VERSION, "kind": "Project", "title": doc.title, "document_crc32": crc32fast::hash(&doc_bytes), "sheets": [] })).unwrap();
    for dir_name in ["old.lumencraft.d", "renamed.curvebook.d"] {
        let unpacked = dir.child(dir_name);
        fs::create_dir_all(&unpacked).unwrap();
        fs::write(unpacked.join("document.json"), &doc_bytes).unwrap();
        fs::write(unpacked.join("manifest.json"), &legacy_manifest).unwrap();
        assert!(!is_unpacked_project_dir(&unpacked) && matches!(open_project_unpacked_dir(&unpacked), Err(FormatError::UnsupportedFormat { .. })));
    }
    assert!(reg.importer_for_path(&dir.child("old.lumencraft.d")).is_none());
    let renamed = dir.child("renamed.curvebook.d");
    assert!(matches!(
        reg.importer_for_path(&renamed).unwrap().import_path(&renamed, &ImportOptions::default()),
        Err(FormatError::UnsupportedFormat { .. })
    ));

    let legacy_batch = serde_json::to_vec(&json!({ "schema": "lumencraft.batch.v1", "commands": [] })).unwrap();
    for s in ["lumencraft.batch.v1", "lumencraft.batch.v2"] {
        assert!(matches!(validate_batch_manifest_version(&json!({ "schema": s })), Err(FormatError::UnsupportedFormat { .. })));
    }
    for suffix in ["batch.curvebook", "batch.cbtemplate", "batch.prism", "batch.pzfx"] {
        let path = dir.child(suffix);
        fs::write(&path, &legacy_batch).unwrap();
        assert!(reg.importer_for_path(&path).unwrap().import_path(&path, &ImportOptions::default()).is_err(), "{suffix}");
    }
    assert!(!is_dead_local_owner("lumencraft-pid-999999999"));
}

#[test]
fn journal_v1_crc_verified_before_v2_upgrade_and_batch_manifest_normalizes() {
    let v1_cmd = json!({ "command_id": "sheet.rename", "params": { "id": "data_1", "new_title": "Normalized Title" } });
    let v1_crc = compute_record_crc32(1, &v1_cmd).unwrap();
    let v1_line = json!({ "format_version": 1, "seq": 1, "crc32": v1_crc, "command_json": v1_cmd }).to_string();

    let mut mem = MemoryJournalBackend::new();
    mem.append_journal_line(&v1_line).unwrap();
    let (mut journal, report) = CrashRecoveryJournal::open_or_recover(mem, "migrator", 10_000, 1_000).unwrap();
    assert_eq!(
        report.recovered_commands,
        vec![json!({ "command_id": "sheet.rename", "params": { "sheet_id": "data_1", "title": "Normalized Title" } })]
    );

    journal.record_command(json!({ "command_id": "sheet.freeze", "params": { "sheet_id": "data_1" } })).unwrap();
    let tail = JournalOpRecord::from_json_str(std::str::from_utf8(journal.backend().journal_bytes()).unwrap().lines().last().unwrap()).unwrap();
    assert_eq!(tail.format_version, 2);

    let mut bad_rec = JournalOpRecord { format_version: 1, seq: 1, crc32: v1_crc ^ 0xFFFF, command_json: v1_cmd.clone() };
    assert!(matches!(bad_rec.upgrade_to_current(), Err(FormatError::CorruptCrc { .. })));

    let mut tampered = MemoryJournalBackend::new();
    tampered.append_journal_line(&json!({ "format_version": 1, "seq": 1, "crc32": v1_crc ^ 1, "command_json": v1_cmd }).to_string()).unwrap();
    tampered.append_journal_line(&tail.to_ndjson_line().unwrap()).unwrap();
    assert!(matches!(CrashRecoveryJournal::open_or_recover(tampered, "migrator-bad", 10_000, 1_000), Err(FormatError::CorruptCrc { .. })));

    let mut manifest = json!({
        "schema": BATCH_SCHEMA_V1,
        "inputs": [{ "csv": "in.csv", "sheetId": "s1", "tableKind": "xy", "subcolumnMode": "replicate", "decimalSeparator": "." }],
        "commands": [{ "command": "graph.create", "params": { "id": "g1", "source_sheet_id": "s1" } }, { "method": "sheet.rename", "params": { "id": "s1", "new_title": "Dose" } }],
        "exports": [{ "out": "out.pdf", "sheetId": "g1", "tabIndex": 0, "pdfVersion": "1.7", "ttfFont": "font.ttf" }]
    });
    assert!(normalize_batch_manifest_v1_with_warnings(&mut manifest).unwrap().len() >= 8);
    assert_eq!(
        manifest,
        json!({
            "schema": BATCH_SCHEMA_V1,
            "inputs": [{ "csv": "in.csv", "sheet": "s1", "kind": "xy", "subcolumn_mode": "replicate", "decimal_separator": "." }],
            "commands": [{ "cmd": "graph.create", "params": { "sheet_id": "g1", "data_sheet_id": "s1" } }, { "cmd": "sheet.rename", "params": { "sheet_id": "s1", "title": "Dose" } }],
            "exports": [{ "out": "out.pdf", "sheet": "g1", "tab_index": 0, "pdf_version": "1.7", "ttf_font": "font.ttf" }]
        })
    );
    assert!(
        normalize_batch_manifest_v1(&mut manifest).is_ok() && normalize_batch_manifest_v1(&mut json!({ "schema": "curvebook.batch.v2" })).is_err()
    );

    let mut ann = json!({ "schema": BATCH_SCHEMA_V1, "commands": [{ "cmd": "graph.addAnnotation", "params": { "id": "g1", "type": "shape", "color": "#ff0000", "rect_pt": { "x": 10.0, "y": 10.0, "width": 50.0, "height": 20.0 } } }] });
    assert_eq!(normalize_batch_manifest_v1_with_warnings(&mut ann).unwrap().len(), 4);
    assert_eq!(
        ann["commands"][0]["params"],
        json!({ "sheet_id": "g1", "kind": "shape", "stroke_color": "#ff0000", "bounds_pt": { "x": 10.0, "y": 10.0, "width": 50.0, "height": 20.0 } })
    );
}

fn build_v9_provenance_fixture() -> ProjectDocument {
    use curvebook_doc::{
        AnalysisSpec, BracketLabelMode, BracketStyle, Cell, CellCoord, ColumnDesignHint, ColumnTable, CompactLetterDisplaySpec, DataSheet,
        EmbeddedTableStyle, EquationDisplayMode, FittedCurveOverlay, GraphAnnotation, GraphSheet, GraphSpec, ImportFilterSpec, ImportLinkSpec,
        ImportPlacementSpec, InfoSheet, InternalLinkKind, LayoutItem, LayoutSheet, LayoutSpec, LinkSource, LinkedDataRegion, PairwiseBracketSpec,
        RectPt, RegressionOverlaySpec, ResultCell, ResultScalarEntry, ResultSheet, ResultStatus, ResultTab, ResultTabKind, SheetCellRange, SheetId,
        SheetOrigin, SubcolumnMode, TableArchetype, XColumnMode, XyTable,
    };

    let mut doc = ProjectDocument::new("V9 Full Provenance Study").unwrap();
    let origin = SheetOrigin::new("incoming_run.curvebook", "curvebook", "unix:1795700100").unwrap();

    let mut xy = XyTable::new(SubcolumnMode::MeanSd, 1, 2).unwrap();
    xy.x_mode = XColumnMode::Numbers { subcolumn_mode: SubcolumnMode::MeanSem };
    xy.x_cells = vec![vec![Cell::number(1.0), Cell::number(0.1)], vec![Cell::number(2.0), Cell::number(0.2)]].into();
    xy.x_subcolumn_titles = vec![String::from("X Mean"), String::from("X SEM")];
    xy.x_display_decimals = Some(2);
    xy.data_sets[0].title = String::from("Drug A");
    xy.data_sets[0].subcolumn_titles = vec![String::from("Mean"), String::from("SD")];
    xy.data_sets[0].display_decimals = Some(3);
    xy.data_sets[0].cells = vec![vec![Cell::number(10.0), Cell::number(1.2)], vec![Cell::number(20.0), Cell::number(1.8)]].into();
    let mut ds = DataSheet::new("xy-1", "Dose Curve", TableArchetype::Xy(xy)).unwrap();
    ds.origin = Some(origin.clone());
    doc.add_data_sheet(ds).unwrap();

    let mut info = InfoSheet::new_preseeded("info-1", "Study Info").unwrap();
    info.origin = Some(origin.clone());
    doc.add_info_sheet(info).unwrap();

    let mut imp_linked = ResultSheet::new_imported(
        AnalysisSpec::new_imported_snapshot("imp-fit", Some(SheetId::new("xy-1")), "Imported 4PL").unwrap(),
        "external_archive",
        "Dose-response 4PL",
        "Preserved cached output",
    )
    .unwrap();
    imp_linked.origin = Some(origin.clone());
    imp_linked.tabs.push(ResultTab {
        id: String::from("summary"),
        title: String::from("Summary"),
        kind: ResultTabKind::MainSummary,
        column_headers: vec![String::from("Value")],
        row_labels: vec![String::from("IC50")],
        rows: vec![vec![ResultCell::Number { value: 12.5, prefix: None, units: None }]],
        footnotes: Vec::new(),
    });
    imp_linked.scalars.push(ResultScalarEntry { key: String::from("IC50"), data_set_index: Some(0), value: 12.5, units: Some(String::from("nM")) });
    imp_linked.fitted_curves.push(FittedCurveOverlay {
        data_set_index: 0,
        equation_id: String::from("imported_curve"),
        converged: true,
        ambiguous: false,
        points: vec![curvebook_doc::CurveSamplePoint { x: 1.0, y: 10.0, ci_lower: None, ci_upper: None, pred_lower: None, pred_upper: None }],
    });
    doc.add_result_sheet(imp_linked).unwrap();

    let mut imp_unlinked = ResultSheet::new_imported(
        AnalysisSpec::new_imported_snapshot("imp-orphan", None, "Orphan Summary").unwrap(),
        "external_archive",
        "Summary Table",
        "Source table absent in archive",
    )
    .unwrap();
    imp_unlinked.status = ResultStatus::ImportedStale;
    imp_unlinked.tabs.push(ResultTab {
        id: String::from("tab0"),
        title: String::from("Table"),
        kind: ResultTabKind::MainSummary,
        column_headers: vec![String::from("Metric")],
        row_labels: vec![String::from("Total")],
        rows: vec![vec![ResultCell::Number { value: 99.0, prefix: None, units: None }]],
        footnotes: Vec::new(),
    });
    doc.add_result_sheet(imp_unlinked).unwrap();

    let mut ds2 =
        DataSheet::new("col-2", "Linked Target", TableArchetype::Column(ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, 1).unwrap()))
            .unwrap();
    ds2.linked_regions.push(LinkedDataRegion {
        id: String::from("lnk-imp"),
        spec: ImportLinkSpec {
            source: LinkSource::InternalSheet {
                sheet_id: SheetId::new("imp-fit"),
                kind: InternalLinkKind::TerminalResultSheet,
                tab_id: Some(String::from("summary")),
                range: SheetCellRange::new(CellCoord::new(0, 0, 0), CellCoord::new(0, 0, 0)),
            },
            filter: ImportFilterSpec::default(),
            placement: ImportPlacementSpec::default(),
        },
        target_range: SheetCellRange::new(CellCoord::new(0, 0, 0), CellCoord::new(0, 0, 0)),
        provenance_summary: String::from("Imported link"),
        owned_cells: None,
        source_digest: None,
        record_source_constants: false,
    });
    doc.add_data_sheet(ds2).unwrap();

    let mut gspec = GraphSpec::default_for_data_sheet(&doc.data_sheets[0]);
    gspec.series[0].regression_overlay = Some(RegressionOverlaySpec {
        result_sheet_id: SheetId::new("imp-fit"),
        sample_segments: 256,
        show_confidence_band: false,
        show_prediction_band: false,
        shaded_ribbon: true,
    });
    gspec.comparisons.push(PairwiseBracketSpec {
        result_sheet_id: SheetId::new("imp-fit"),
        group_a: 0,
        group_b: 1,
        style: BracketStyle::Square,
        label_mode: BracketLabelMode::SummaryStars,
        hide_if_non_significant: false,
        stroke_width_pt: 0.75,
        font_size_pt: 8.5,
        bracket_step_pt: Some(12.0),
        cells: None,
    });
    gspec.compact_letter_display = Some(CompactLetterDisplaySpec::new("imp-fit"));
    gspec.annotations.push(GraphAnnotation::EmbeddedResultTable {
        result_sheet_id: SheetId::new("imp-fit"),
        tab_id: Some(String::from("summary")),
        bounds_pt: RectPt::new(10.0, 10.0, 80.0, 40.0),
        selected_rows: None,
        selected_cols: None,
        style: EmbeddedTableStyle::default(),
    });
    gspec.annotations.push(GraphAnnotation::ModelEquation {
        result_sheet_id: SheetId::new("imp-fit"),
        data_set_index: 0,
        mode: EquationDisplayMode::Substituted,
        bounds_pt: RectPt::new(10.0, 60.0, 80.0, 30.0),
        font_size_pt: 8.0,
        bordered: false,
    });
    let gs = GraphSheet {
        id: SheetId::new("g-1"),
        title: String::from("Dose Plot"),
        initialized: true,
        spec: gspec,
        floating_notes: Vec::new(),
        color_tag: None,
        origin: Some(origin.clone()),
    };
    doc.add_graph_sheet(gs).unwrap();

    let mut lspec = LayoutSpec::default();
    lspec.items.push(LayoutItem::LiveTable {
        id: String::from("lt-imp"),
        source_sheet_id: SheetId::new("imp-fit"),
        tab_id: Some(String::from("summary")),
        bounds_pt: RectPt::new(10.0, 10.0, 100.0, 60.0),
        selected_rows: None,
        selected_cols: None,
        style: EmbeddedTableStyle::default(),
    });
    lspec.items.push(LayoutItem::LiveGraph {
        id: String::from("lg-1"),
        graph_sheet_id: SheetId::new("g-1"),
        bounds_pt: RectPt::new(120.0, 10.0, 100.0, 80.0),
        scale_percent: 100.0,
        badge_override: None,
    });
    let mut ls = LayoutSheet::new("l-1", "Plate Layout", lspec).unwrap();
    ls.origin = Some(origin);
    doc.add_layout_sheet(ls).unwrap();
    doc.active_sheet_id = Some(SheetId::new("imp-fit"));
    doc.family_anchor_sheet_id = Some(SheetId::new("imp-orphan"));
    doc
}

#[test]
fn v9_archive_migration_selection_clearing_and_template_stripping() {
    use curvebook_format::{
        migrate_document_json, open_archive_bytes_with_warnings, open_project_unpacked_dir_with_warnings, save_project_bytes, save_template_bytes,
        strip_project_data_for_template, validate_project_document,
    };

    let doc = build_v9_provenance_fixture();

    // Direct archive round-trip AND streaming visitor path (schema_version omitted in document.json).
    let archive_bytes = save_project_bytes(&doc).unwrap();
    assert_eq!(open_project_bytes(&archive_bytes).unwrap(), doc);

    let mut streamed_val = serde_json::to_value(&doc).unwrap();
    streamed_val.as_object_mut().unwrap().remove("schema_version");
    let streamed_bytes = serde_json::to_vec(&streamed_val).unwrap();
    let streamed_manifest = json!({
        "format": "curvebook-archive",
        "schema_version": CURRENT_SCHEMA_VERSION,
        "kind": "Project",
        "title": doc.title,
        "document_crc32": crc32fast::hash(&streamed_bytes),
        "sheets": []
    });
    let streamed_zip = build_zip_entries(&[("document.json", &streamed_bytes), ("manifest.json", &serde_json::to_vec(&streamed_manifest).unwrap())]);
    assert_eq!(open_project_bytes(&streamed_zip).unwrap(), doc);

    // v8 and v9 migration chains upgrade schema_version to CURRENT_SCHEMA_VERSION.
    let base_v8 = sample_column_project("V8 Legacy");
    let mut v8_val = serde_json::to_value(&base_v8).unwrap();
    v8_val["schema_version"] = json!(8_u32);
    assert_eq!(migrate_document_json(v8_val, 8).unwrap()["schema_version"], json!(CURRENT_SCHEMA_VERSION));
    let mut v9_val = serde_json::to_value(&base_v8).unwrap();
    v9_val["schema_version"] = json!(9_u32);
    assert_eq!(migrate_document_json(v9_val, 9).unwrap()["schema_version"], json!(CURRENT_SCHEMA_VERSION));

    // Dangling active_sheet_id & family_anchor_sheet_id cleared on archive AND unpacked-dir load with warnings.
    let mut dangling_val = serde_json::to_value(&base_v8).unwrap();
    dangling_val["active_sheet_id"] = json!("missing-active");
    dangling_val["family_anchor_sheet_id"] = json!("missing-anchor");
    let dangling_bytes = serde_json::to_vec(&dangling_val).unwrap();
    let dangling_manifest = json!({
        "format": "curvebook-archive",
        "schema_version": CURRENT_SCHEMA_VERSION,
        "kind": "Project",
        "title": base_v8.title,
        "document_crc32": crc32fast::hash(&dangling_bytes),
        "sheets": []
    });
    let dangling_zip = build_zip_entries(&[("document.json", &dangling_bytes), ("manifest.json", &serde_json::to_vec(&dangling_manifest).unwrap())]);
    let (_kind, cleaned_doc, archive_warnings) = open_archive_bytes_with_warnings(&dangling_zip).unwrap();
    assert_eq!((cleaned_doc.active_sheet_id, cleaned_doc.family_anchor_sheet_id, archive_warnings.len()), (None, None, 2));

    let dir = TempDirGuard::new("v9-dangling").unwrap();
    let unpacked_dangling = dir.child("dangling.curvebook.d");
    fs::create_dir_all(&unpacked_dangling).unwrap();
    fs::write(unpacked_dangling.join("document.json"), &dangling_bytes).unwrap();
    fs::write(unpacked_dangling.join("manifest.json"), serde_json::to_vec(&dangling_manifest).unwrap()).unwrap();
    let (unpacked_doc, unpacked_warnings) = open_project_unpacked_dir_with_warnings(&unpacked_dangling).unwrap();
    assert_eq!((unpacked_doc.active_sheet_id, unpacked_doc.family_anchor_sheet_id, unpacked_warnings.len()), (None, None, 2));

    // Template stripping drops imported results, prunes dangling references, clears origin & selection IDs, and validates.
    let mut doc_with_imp_graphs = doc.clone();
    // Graph anchored on a dropped imported result WITH a surviving series from `xy-1` -> primary_source_sheet_id retargeted to `xy-1`.
    let mut g_retarget_spec = curvebook_doc::GraphSpec::default_for_data_sheet(&doc.data_sheets[0]);
    g_retarget_spec.primary_source_sheet_id = curvebook_doc::SheetId::new("imp-fit");
    doc_with_imp_graphs
        .add_graph_sheet(curvebook_doc::GraphSheet {
            id: curvebook_doc::SheetId::new("g-retarget"),
            title: String::from("Retargeted Plot"),
            initialized: true,
            spec: g_retarget_spec,
            floating_notes: Vec::new(),
            color_tag: None,
            origin: None,
        })
        .unwrap();
    // Graph anchored ONLY on a dropped imported result (no surviving series) + LiveGraph item -> both dropped cleanly.
    let mut g_drop_spec = curvebook_doc::GraphSpec::default_for_data_sheet(&doc.data_sheets[0]);
    g_drop_spec.primary_source_sheet_id = curvebook_doc::SheetId::new("imp-fit");
    g_drop_spec.series[0].source_sheet_id = curvebook_doc::SheetId::new("imp-fit");
    doc_with_imp_graphs
        .add_graph_sheet(curvebook_doc::GraphSheet {
            id: curvebook_doc::SheetId::new("g-drop"),
            title: String::from("Orphan Imported Plot"),
            initialized: true,
            spec: g_drop_spec,
            floating_notes: Vec::new(),
            color_tag: None,
            origin: None,
        })
        .unwrap();
    doc_with_imp_graphs.layout_sheets[0].spec.items.push(curvebook_doc::LayoutItem::LiveGraph {
        id: String::from("lg-drop"),
        graph_sheet_id: curvebook_doc::SheetId::new("g-drop"),
        bounds_pt: curvebook_doc::RectPt::new(10.0, 100.0, 80.0, 60.0),
        scale_percent: 100.0,
        badge_override: None,
    });
    doc_with_imp_graphs.active_sheet_id = Some(curvebook_doc::SheetId::new("g-drop"));

    let stripped = strip_project_data_for_template(&doc_with_imp_graphs).unwrap();
    validate_project_document(&stripped).unwrap();
    assert!(stripped.result_sheets.is_empty());
    assert!(stripped.data_sheets.iter().all(|s| s.origin.is_none()) && stripped.info_sheets.iter().all(|s| s.origin.is_none()));
    assert!(stripped.graph_sheets.iter().all(|s| s.origin.is_none()) && stripped.layout_sheets.iter().all(|s| s.origin.is_none()));
    assert!(stripped.data_sheets[1].linked_regions.is_empty());
    assert!(stripped.graph_sheets[0].spec.series[0].regression_overlay.is_none() && stripped.graph_sheets[0].spec.comparisons.is_empty());
    assert!(stripped.graph_sheets[0].spec.compact_letter_display.is_none() && stripped.graph_sheets[0].spec.annotations.is_empty());
    assert_eq!(stripped.graph_sheet(&curvebook_doc::SheetId::new("g-retarget")).unwrap().spec.primary_source_sheet_id.as_str(), "xy-1");
    assert!(stripped.graph_sheet(&curvebook_doc::SheetId::new("g-drop")).is_none(), "graph with only dropped imported source must be removed");
    assert_eq!((stripped.layout_sheets[0].spec.items.len(), stripped.active_sheet_id, stripped.family_anchor_sheet_id), (1, None, None));
    assert!(open_template_bytes(&save_template_bytes(&doc_with_imp_graphs).unwrap()).unwrap().result_sheets.is_empty());
}

#[test]
fn v9_result_export_provenance_and_csv_two_subcolumn_x() {
    use curvebook_doc::{ResultProvenance, ResultStatus, SubcolumnMode, TableArchetype, TableKind, XColumnMode};
    use curvebook_format::{
        export_result_sheet_json, export_result_sheet_tidy_csv, import_csv_to_datasheet, parse_delimited_records, result_sheet_export_warning,
        try_export_result_sheet_tidy_csv_with_warnings, try_export_result_tab_csv_with_warnings,
    };

    let doc = build_v9_provenance_fixture();
    let opts = CsvOptions::csv();
    let (imp_rs, stale_rs) = (&doc.result_sheets[0], &doc.result_sheets[1]);

    let imp_json: Value = serde_json::from_str(&export_result_sheet_json(imp_rs, false).unwrap()).unwrap();
    assert_eq!(imp_json["provenance"]["Imported"]["source_format"], json!("external_archive"));
    assert_eq!(imp_json["status"], json!("Imported"));

    let (tidy_imp_str, tidy_imp_warn) = try_export_result_sheet_tidy_csv_with_warnings(imp_rs, &opts).unwrap();
    assert!(!tidy_imp_warn.is_empty());
    let tidy_imp = parse_delimited_records(&tidy_imp_str, &opts).unwrap();
    assert_eq!((tidy_imp[0].len(), tidy_imp[0][21].as_str()), (22, "provenance"));
    assert!(tidy_imp[1..].iter().all(|r| r.len() == 22 && r[21] == "imported:external_archive"));

    let tidy_stale = parse_delimited_records(&export_result_sheet_tidy_csv(stale_rs, &opts), &opts).unwrap();
    assert!(tidy_stale[1..].iter().all(|r| r.len() == 22 && r[21] == "imported_stale:external_archive"));

    let (_wide_csv, wide_warn) = try_export_result_tab_csv_with_warnings(stale_rs, &stale_rs.tabs[0], &opts).unwrap();
    assert!(wide_warn.iter().any(|w| w.contains("stale imported snapshot")));
    assert!(result_sheet_export_warning(imp_rs).is_some());

    let mut failed_rs = imp_rs.clone();
    failed_rs.provenance = ResultProvenance::Computed;
    failed_rs.status = ResultStatus::Failed { code: curvebook_doc::ErrorCode::SolverFailed, message: String::from("boom") };
    assert!(try_export_result_tab_csv_with_warnings(&failed_rs, &failed_rs.tabs[0], &opts).is_err());

    // CSV header detection for 2-subcolumn X MeanSd and MeanSem.
    for (hdr, expected) in [("X:Mean,X:SD,Y:Mean,Y:SD", SubcolumnMode::MeanSd), ("X:Mean,X:SEM,Y:Mean,Y:SEM", SubcolumnMode::MeanSem)] {
        let csv_text = format!("{hdr}\n1.0,0.1,10.0,1.0\n2.0,0.2,20.0,2.0\n");
        let ds = import_csv_to_datasheet("csv-2sub", "CSV 2Sub", &csv_text, TableKind::Xy, expected, &opts).unwrap();
        let TableArchetype::Xy(t) = &ds.archetype else { panic!("expected XY table") };
        assert_eq!(t.x_mode, XColumnMode::Numbers { subcolumn_mode: expected });
        assert_eq!(t.y_subcolumn_mode, expected);
        assert_eq!(t.x_cells[0][1].active_number(), Some(0.1));
    }
}

#[test]
fn v8_to_v9_migrations_remove_baseline_and_legacy_formulas() {
    use curvebook_doc::{
        AnalysisKind, AnalysisSpec, BaselineOperation, ChecklistStatus, DerivedColumnFormula, ResultSheet, TableKind, TransformAnalysisSpec,
    };
    use curvebook_format::migrate_document_json;

    // D-5: v8 RemoveBaseline JSON omitted `retain_unselected_columns`.
    let mut rb_res = serde_json::to_value(
        ResultSheet::new(
            AnalysisSpec::new(
                "res-rb",
                "xy-1",
                AnalysisKind::Transform(TransformAnalysisSpec::RemoveBaseline {
                    baseline_columns: vec![0],
                    operation: BaselineOperation::Difference,
                    baseline_kind: None,
                    retain_unselected_columns: false,
                }),
            )
            .unwrap(),
        )
        .unwrap(),
    )
    .unwrap();
    rb_res["analysis"]["kind"]["Transform"]["RemoveBaseline"].as_object_mut().unwrap().remove("retain_unselected_columns");

    // D-7: v8 SelectAndTransform formula with `log(x)`, `int(y)`, string literal `"log(x)"`, `[int(z)]`, `log10(x)`, `count(A)`.
    let st_res = serde_json::to_value(
        ResultSheet::new(
            AnalysisSpec::new(
                "res-st",
                "mv-1",
                AnalysisKind::Transform(TransformAnalysisSpec::SelectAndTransform {
                    filter_formula: Some(String::from("log(X) > 0 && Label != \"log(X)\"")),
                    target_archetype: TableKind::MultipleVariables,
                    derived_columns: vec![DerivedColumnFormula::new("Calc", "int(X) + log10(X) + [int(X)] + count(X)")],
                    complete_rows_only: false,
                    subject_column: None,
                    row_title_column: None,
                    contingency_count_column: None,
                    include_variable_name_prefixes: false,
                    roles: None,
                }),
            )
            .unwrap(),
        )
        .unwrap(),
    )
    .unwrap();

    let v8_doc = json!({
        "schema_version": 8,
        "title": "Legacy v8 Transforms",
        "data_sheets": [],
        "info_sheets": [],
        "result_sheets": [rb_res, st_res],
        "graph_sheets": [],
        "layout_sheets": [],
    });

    let doc: curvebook_doc::ProjectDocument = serde_json::from_value(migrate_document_json(v8_doc, 8).unwrap()).unwrap();
    assert_eq!(doc.schema_version, CURRENT_SCHEMA_VERSION);

    let AnalysisKind::Transform(TransformAnalysisSpec::RemoveBaseline { retain_unselected_columns, .. }) = &doc.result_sheets[0].analysis.kind else {
        panic!("expected RemoveBaseline");
    };
    assert!(*retain_unselected_columns, "D-5: v8 RemoveBaseline must default retain_unselected_columns to true");

    let AnalysisKind::Transform(TransformAnalysisSpec::SelectAndTransform { filter_formula, derived_columns, .. }) =
        &doc.result_sheets[1].analysis.kind
    else {
        panic!("expected SelectAndTransform");
    };
    assert_eq!(filter_formula.as_deref(), Some("ln(X) > 0 && Label != \"log(X)\""));
    assert_eq!(derived_columns[0].formula, "floor(X) + log10(X) + [int(X)] + count(X)");
    assert!(doc.result_sheets[1].checklist.iter().any(|c| c.status == ChecklistStatus::Warn && c.explanation.contains("COUNT")));
}

#[test]
fn v8_to_v9_migrations_remap_curve_and_pharma_equations() {
    use curvebook_doc::{
        AnalysisKind, AnalysisSpec, FitMethod, ModelComparisonMethod, ModelComparisonQuestion, NonlinearFitSpec, ParameterRule, ParameterScope,
        ResultSheet, WeightingScheme,
    };
    use curvebook_format::migrate_document_json;

    // Build a realistic v8 JSON document exercising C-5 and C-6.
    let make_nlr = |id: &str, eq_id: &str, rules: Vec<ParameterRule>, cmp_json: Option<Value>| -> Value {
        let mut spec = NonlinearFitSpec::new(eq_id);
        spec.method = FitMethod::LeastSquares;
        spec.weighting = WeightingScheme::None;
        spec.parameter_rules = rules;
        let an = AnalysisSpec::new(id, "xy-1", AnalysisKind::NonlinearRegression(Box::new(spec))).unwrap();
        let mut v = serde_json::to_value(ResultSheet::new(an).unwrap()).unwrap();
        if let Some(cmp) = cmp_json {
            v["analysis"]["kind"]["NonlinearRegression"]["comparison"] = cmp;
        }
        v
    };

    let rule = |name: &str, scope: ParameterScope, init: Option<f64>, lo: Option<f64>, hi: Option<f64>| ParameterRule {
        name: String::from(name),
        scope,
        initial_override: init,
        lower_bound: lo,
        upper_bound: hi,
    };

    let v8_doc = json!({
        "schema_version": 8,
        "title": "Legacy v8 Equations",
        "data_sheets": [],
        "info_sheets": [],
        "result_sheets": [
            make_nlr("r-lor", "lorentzian", vec![rule("Width", ParameterScope::Constant(10.0), Some(8.0), Some(2.0), Some(20.0))], None),
            make_nlr("r-sin", "sine_wave", vec![rule("Frequency", ParameterScope::Local, Some(0.5), None, None)], Some(json!({ "Aicc": { "alternative_equation_id": "sine_wave" } }))),
            make_nlr("r-dsin", "damped_sine_wave", vec![rule("Frequency", ParameterScope::Constant(2.0), Some(4.0), Some(0.5), Some(5.0)), rule("Baseline", ParameterScope::Constant(1.0), None, None, None)], None),
            make_nlr("r-sinc", "sinc_wave", vec![rule("Width", ParameterScope::Constant(2.0), None, None, None), rule("Center", ParameterScope::Constant(1.0), None, None, None), rule("Baseline", ParameterScope::Constant(0.0), None, None, None)], None),
            make_nlr("r-5pl", "log_agonist_vs_response_5pl", vec![rule("LogXb", ParameterScope::Local, Some(-6.0), None, None)], None),
            make_nlr("r-allo", "allosteric_ec50_shift", vec![rule("Kb", ParameterScope::Constant(100.0), Some(10.0), Some(1.0), Some(1000.0)), rule("alpha", ParameterScope::Constant(0.1), None, None, None)], None),
            make_nlr("r-2ki", "two_sites_fit_ki", vec![rule("LogKi_1", ParameterScope::Local, None, None, None), rule("LogKi_2", ParameterScope::Local, None, None, None), rule("HotConc_nM", ParameterScope::Constant(5.0), None, None, None), rule("HotKd_nM", ParameterScope::Constant(2.0), None, None, None)], None),
            make_nlr("r-assoc", "association_kinetics_one_conc", vec![rule("Kobs", ParameterScope::Local, Some(0.2), None, None)], None),
            make_nlr("r-op-log", "operational_model_agonist", vec![rule("Emax", ParameterScope::SharedGlobal, Some(100.0), None, None)], None),
            make_nlr("r-op-conc", "operational_model_agonist_conc", vec![rule("Emax", ParameterScope::SharedGlobal, Some(100.0), None, None)], None),
        ],
        "graph_sheets": [],
        "layout_sheets": [],
    });

    let doc: curvebook_doc::ProjectDocument = serde_json::from_value(migrate_document_json(v8_doc, 8).unwrap()).unwrap();
    let expect_nlr = |idx: usize| -> &NonlinearFitSpec {
        let AnalysisKind::NonlinearRegression(spec) = &doc.result_sheets[idx].analysis.kind else {
            panic!("expected NonlinearRegression at index {idx}");
        };
        spec
    };

    let lor = expect_nlr(0);
    assert_eq!(
        (
            &lor.parameter_rules[0].scope,
            lor.parameter_rules[0].initial_override,
            lor.parameter_rules[0].lower_bound,
            lor.parameter_rules[0].upper_bound
        ),
        (&ParameterScope::Constant(5.0), Some(4.0), Some(1.0), Some(10.0))
    );

    let sin = expect_nlr(1);
    assert_eq!(
        (sin.equation_id.as_str(), sin.effective_comparison()),
        (
            "classic_sine_wave",
            Some((
                ModelComparisonMethod::Aicc,
                ModelComparisonQuestion::AlternativeEquation { alternative_equation_id: String::from("classic_sine_wave") }
            ))
        )
    );

    let dsin = expect_nlr(2);
    assert_eq!(
        (
            dsin.parameter_rules.len(),
            dsin.parameter_rules[0].name.as_str(),
            &dsin.parameter_rules[0].scope,
            dsin.parameter_rules[0].lower_bound,
            dsin.parameter_rules[0].upper_bound
        ),
        (1, "Wavelength", &ParameterScope::Constant(0.5), Some(0.2), Some(2.0))
    );

    let sinc = expect_nlr(3);
    assert_eq!(
        (sinc.parameter_rules.len(), sinc.parameter_rules[0].name.as_str(), &sinc.parameter_rules[0].scope),
        (1, "Wavelength", &ParameterScope::Constant(4.0 * std::f64::consts::PI))
    );

    assert_eq!(expect_nlr(4).parameter_rules[0].name, "LogEC50");

    let allo = expect_nlr(5);
    assert_eq!(
        (
            allo.parameter_rules[0].name.as_str(),
            &allo.parameter_rules[0].scope,
            allo.parameter_rules[0].lower_bound,
            allo.parameter_rules[0].upper_bound,
            allo.parameter_rules[1].name.as_str(),
            &allo.parameter_rules[1].scope,
        ),
        ("LogKB", &ParameterScope::Constant(2.0), Some(0.0), Some(3.0), "Logalpha", &ParameterScope::Constant(-1.0))
    );

    let ki2_names: Vec<&str> = expect_nlr(6).parameter_rules.iter().map(|r| r.name.as_str()).collect();
    assert_eq!(ki2_names, vec!["LogKiHi", "LogKiLo", "HotNM", "HotKdNMHi", "HotKdNMLo"]);

    assert_eq!((expect_nlr(7).equation_id.as_str(), expect_nlr(7).parameter_rules[0].name.as_str()), ("classic_one_phase_association", "K"));
    assert_eq!(
        (expect_nlr(8).equation_id.as_str(), expect_nlr(8).parameter_rules[0].name.as_str()),
        ("operational_model_depletion_log", "EffectMax")
    );
    assert_eq!(
        (expect_nlr(9).equation_id.as_str(), expect_nlr(9).parameter_rules[0].name.as_str()),
        ("operational_model_depletion_conc", "EffectMax")
    );
}

#[test]
fn v8_to_v9_streamed_mv_formula_migration_preserves_v9_verbatim() {
    use curvebook_doc::{MultipleVariablesTable, TableArchetype, VariableColumn, VariableRole, VariableSource};
    use curvebook_format::save_project_bytes;

    // Verify D-7 on streamed `.curvebook` archive with MultipleVariables calculated column:
    // v8 archive rewrites `log(A) + int(A)` -> `ln(A) + floor(A)`, while v9 archive keeps `log(A) + int(A)` verbatim.
    let mut mv = MultipleVariablesTable::new(0, 1).unwrap();
    mv.variables.push(VariableColumn {
        title: String::from("A"),
        role: VariableRole::Continuous,
        role_inferred: false,
        source: VariableSource::Entered,
        cells: vec![curvebook_doc::Cell::number(10.0)].into(),
        display_decimals: None,
        level_order: Default::default(),
    });
    mv.variables.push(VariableColumn {
        title: String::from("B"),
        role: VariableRole::Calculated,
        role_inferred: false,
        source: VariableSource::Calculated { formula: String::from("log(A) + int(A)") },
        cells: vec![curvebook_doc::Cell::number(1.0)].into(),
        display_decimals: None,
        level_order: Default::default(),
    });
    let mut v9_proj = curvebook_doc::ProjectDocument::new("V9 Formula").unwrap();
    v9_proj.add_data_sheet(curvebook_doc::DataSheet::new("mv-1", "MV", TableArchetype::MultipleVariables(mv)).unwrap()).unwrap();
    let v9_bytes = save_project_bytes(&v9_proj).unwrap();
    let v9_reopened = open_project_bytes(&v9_bytes).unwrap();
    let TableArchetype::MultipleVariables(v9_mv) = &v9_reopened.data_sheets[0].archetype else { panic!("mv") };
    assert_eq!(v9_mv.variables[1].source, VariableSource::Calculated { formula: String::from("log(A) + int(A)") });

    // Downgrade saved unpacked directory's manifest & document.json schema_version to 8 to exercise streamed v8 open.
    let dir = TempDirGuard::new("w2b-v8-mv-formula").unwrap();
    let unpacked = dir.child("legacy.curvebook.d");
    save_project_unpacked_dir(&v9_proj, &unpacked).unwrap();
    let doc_path = unpacked.join("document.json");
    let mut doc_val: Value = serde_json::from_slice(&fs::read(&doc_path).unwrap()).unwrap();
    doc_val["schema_version"] = json!(8);
    let new_doc_bytes = serde_json::to_vec(&doc_val).unwrap();
    fs::write(&doc_path, &new_doc_bytes).unwrap();
    let manifest_path = unpacked.join("manifest.json");
    let mut man_val: Value = serde_json::from_slice(&fs::read(&manifest_path).unwrap()).unwrap();
    man_val["schema_version"] = json!(8);
    man_val["document_crc32"] = json!(crc32fast::hash(&new_doc_bytes));
    fs::write(&manifest_path, serde_json::to_vec(&man_val).unwrap()).unwrap();
    let v8_opened = open_project_unpacked_dir(&unpacked).unwrap();
    let TableArchetype::MultipleVariables(v8_mv) = &v8_opened.data_sheets[0].archetype else { panic!("mv") };
    assert_eq!(v8_mv.variables[1].source, VariableSource::Calculated { formula: String::from("ln(A) + floor(A)") });
}

#[test]
fn w3a_template_transitive_prune_waffle_migration_wal_limits_and_checkpoint_budget() {
    use curvebook_doc::{
        AnalysisKind, AnalysisSpec, DescriptiveSpec, GraphKind, GraphSheet, GraphSpec, NamedCheckpoint, PartsOfWholeLayout, ProjectDocument,
        ResultSheet, SheetId, TableArchetype,
    };
    use curvebook_format::archive::{MAX_ARCHIVE_FILE_BYTES, open_project_bytes_with_warnings};
    use curvebook_format::recovery::{CrashRecoveryJournal, JournalLimits, MemoryJournalBackend};
    use curvebook_format::{FormatError, save_project_bytes, strip_project_data_for_template, validate_project_document};

    // 1. F-6: strip_project_data_for_template transitively drops computed ResultSheets chained onto dropped snapshots.
    let mut doc = build_v9_provenance_fixture();
    let imp_id = doc.result_sheets[0].id.clone();
    let chained =
        ResultSheet::new(AnalysisSpec::new("res-chained", imp_id.clone(), AnalysisKind::DescriptiveStats(DescriptiveSpec::default())).unwrap())
            .unwrap();
    doc.add_result_sheet(chained).unwrap();
    let mut gs = GraphSpec::default_for_data_sheet(&doc.data_sheets[0]);
    gs.kind = GraphKind::Xy;
    gs.primary_source_sheet_id = SheetId::new("res-chained");
    gs.series.clear();
    doc.add_graph_sheet(GraphSheet {
        id: SheetId::new("g-chained"),
        title: String::from("Chained"),
        initialized: true,
        spec: gs,
        floating_notes: Vec::new(),
        color_tag: None,
        origin: None,
    })
    .unwrap();
    let stripped = strip_project_data_for_template(&doc).unwrap();
    assert!(stripped.result_sheet(&SheetId::new("res-chained")).is_none(), "chained result sourced from dropped snapshot must be pruned");
    assert!(stripped.graph_sheet(&SheetId::new("g-chained")).is_none(), "graph sourced only from pruned chained result must be dropped");

    // 2. FI-3 + DE-12: checkpoints allow >64 MiB up to 128 MiB budget and reject id > 256 bytes.
    let mut cp_doc = ProjectDocument::new("CP Budget").unwrap();
    let empty_doc_str = serde_json::to_string(&ProjectDocument::new("Snap").unwrap()).unwrap();
    let mut heavy_snap = ProjectDocument::new("Heavy").unwrap();
    let mut col = curvebook_doc::ColumnTable::new(curvebook_doc::ColumnDesignHint::UnpairedReplicates, 1, 500_000).unwrap();
    for cell_row in &mut col.data_sets[0].cells {
        cell_row[0] = curvebook_doc::Cell::number(1.25);
    }
    heavy_snap.add_data_sheet(curvebook_doc::DataSheet::new("d1", "D1", TableArchetype::Column(col)).unwrap()).unwrap();
    let heavy_json = serde_json::to_string(&heavy_snap).unwrap();
    let big_count = (66 * 1024 * 1024) / heavy_json.len() + 1;
    assert!(big_count <= 32 && heavy_json.len() * big_count < MAX_ARCHIVE_FILE_BYTES);
    for idx in 0..big_count {
        cp_doc.checkpoints.push(NamedCheckpoint {
            id: format!("cp-{idx}"),
            name: format!("CP {idx}"),
            note: String::new(),
            created_utc: String::from("2026-11-28T00:00:00Z"),
            snapshot_json: heavy_json.clone(),
        });
    }
    assert!(validate_project_document(&cp_doc).is_ok(), "66+ MiB checkpoints within 128 MiB must pass archive validation");
    cp_doc.checkpoints.clear();
    cp_doc.checkpoints.push(NamedCheckpoint {
        id: "c".repeat(257),
        name: String::from("Bad ID"),
        note: String::new(),
        created_utc: String::from("2026-11-28T00:00:00Z"),
        snapshot_json: empty_doc_str,
    });
    assert!(validate_project_document(&cp_doc).is_err(), "checkpoint id > 256 bytes must fail validation");

    // 3. N13-1: legacy "Waffle10x10" in .curvebook ZIP opens normalized to Donut with warning.
    let mut base_doc = ProjectDocument::new("Waffle Compat").unwrap();
    let parts_ds =
        curvebook_doc::DataSheet::new("d1", "Parts", TableArchetype::PartsOfWhole(curvebook_doc::PartsOfWholeTable::new(1, 3).unwrap())).unwrap();
    base_doc.add_data_sheet(parts_ds).unwrap();
    let mut g_parts = GraphSpec::default_for_data_sheet(&base_doc.data_sheets[0]);
    g_parts.series[0].gdo = curvebook_doc::GraphicalDataObject::PartsOfWhole { layout: PartsOfWholeLayout::Donut, show_center_total: true };
    base_doc
        .add_graph_sheet(GraphSheet {
            id: SheetId::new("g1"),
            title: String::from("Parts Graph"),
            initialized: true,
            spec: g_parts,
            floating_notes: Vec::new(),
            color_tag: None,
            origin: None,
        })
        .unwrap();
    let saved_bytes = save_project_bytes(&base_doc).unwrap();
    // Rewrite document.json inside zip to simulate a pre-e24ad32 v9 archive containing Waffle10x10.
    let orig_zip = curvebook_format::ZipArchive::from_bytes(&saved_bytes).unwrap();
    let doc_text = std::str::from_utf8(orig_zip.get("document.json").unwrap()).unwrap().replace("\"Donut\"", "\"Waffle10x10\"");
    let mut manifest: serde_json::Value = serde_json::from_str(orig_zip.get_utf8("manifest.json").unwrap().unwrap()).unwrap();
    manifest["document_crc32"] = serde_json::json!(crc32fast::hash(doc_text.as_bytes()));
    let mut zw = curvebook_format::ZipWriter::new();
    for (name, bytes) in orig_zip.iter() {
        if name != "manifest.json" && name != "document.json" {
            zw.add_file(name, bytes.to_vec()).unwrap();
        }
    }
    zw.add_file("manifest.json", serde_json::to_vec(&manifest).unwrap()).unwrap();
    zw.add_file("document.json", doc_text.into_bytes()).unwrap();
    let legacy_bytes = zw.finish().unwrap();
    let (opened_doc, open_warnings) = open_project_bytes_with_warnings(&legacy_bytes).unwrap();
    assert!(open_warnings.iter().any(|w| w.contains("Waffle10x10") && w.contains("Donut")));
    let curvebook_doc::GraphicalDataObject::PartsOfWhole { layout, .. } = &opened_doc.graph_sheets[0].spec.series[0].gdo else {
        panic!("expected PartsOfWhole");
    };
    assert_eq!(*layout, PartsOfWholeLayout::Donut);

    // 3b. FormatRegistry packed `.curvebook` and unpacked `.curvebook.d` adapters preserve archive loader warnings.
    let reg = FormatRegistry::default_registry();
    let (reg_doc, reg_warnings) = reg
        .importer_by_format("curvebook")
        .unwrap()
        .import_bytes(&legacy_bytes, &ImportOptions::default())
        .unwrap()
        .into_document_and_warnings()
        .unwrap();
    assert_eq!(reg_doc.title, base_doc.title);
    assert!(
        reg_warnings.iter().any(|w| w.message.contains("Waffle10x10") && w.message.contains("Donut")),
        "packed FormatRegistry adapter must preserve loader warnings: {reg_warnings:?}"
    );

    let unpacked_dir = TempDirGuard::new("r30-14-unpacked-warn").unwrap();
    let bundle = unpacked_dir.child("legacy.curvebook.d");
    curvebook_format::save_project_unpacked_dir(&base_doc, &bundle).unwrap();
    let unpacked_doc_text = std::fs::read_to_string(bundle.join("document.json")).unwrap().replace("\"Donut\"", "\"Waffle10x10\"");
    let mut unpacked_manifest: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(bundle.join("manifest.json")).unwrap()).unwrap();
    unpacked_manifest["document_crc32"] = serde_json::json!(crc32fast::hash(unpacked_doc_text.as_bytes()));
    std::fs::write(bundle.join("document.json"), unpacked_doc_text).unwrap();
    std::fs::write(bundle.join("manifest.json"), serde_json::to_vec(&unpacked_manifest).unwrap()).unwrap();
    let (unpacked_doc, unpacked_warnings) =
        reg.importer_for_path(&bundle).unwrap().import_path(&bundle, &ImportOptions::default()).unwrap().into_document_and_warnings().unwrap();
    assert_eq!(unpacked_doc.title, base_doc.title);
    assert!(
        unpacked_warnings.iter().any(|w| w.message.contains("Waffle10x10") && w.message.contains("Donut")),
        "unpacked FormatRegistry adapter must preserve loader warnings: {unpacked_warnings:?}"
    );

    // 4. R1-3: CrashRecoveryJournal returns JournalLimitExceeded on line/count/byte limits.
    let limits = JournalLimits { max_line_bytes: 128, max_records: 2, max_bytes: 200 };
    let mut j = CrashRecoveryJournal::open_or_recover_with_limits(MemoryJournalBackend::new(), "owner", 5_000, 100, limits).unwrap().0;
    assert!(matches!(
        j.record_command(serde_json::json!({ "command_id": "sheet.rename", "params": { "title": "a".repeat(200) } })),
        Err(FormatError::JournalLimitExceeded { .. })
    ));
}

#[test]
fn schema_v10_wave2_options_roundtrip_and_v9_strict_streaming_validation() {
    use curvebook_doc::{
        AnalysisKind, AnalysisSpec, BayesFactorSpec, BootstrapCiMethod, BootstrapCiSpec, DescriptiveSpec, EquivalenceBoundsUnit, EquivalenceSpec,
        MAX_TITLE_BYTES, NamedCheckpoint, ResultSheet, TwoGroupMethod, TwoGroupSpec,
    };
    use curvebook_format::{open_project_bytes_with_warnings, save_project_bytes, validate_project_document};

    // 1. Round-trip v10 TwoGroupSpec (equivalence, bootstrap_ci, bayes_factor) and DescriptiveSpec (bootstrap_ci).
    let mut doc = sample_column_project("V10 Wave2 Roundtrip");
    let src_id = doc.data_sheets[0].id.as_str().to_owned();
    let expected_eq = EquivalenceSpec { lower: -1.25, upper: 1.75, unit: EquivalenceBoundsUnit::Standardized, reason: None };
    let expected_boot = BootstrapCiSpec { method: BootstrapCiMethod::Percentile, resamples: 2_500, seed: 98_765 };
    let expected_bf = BayesFactorSpec { prior_scale_r: 1.0 };
    let tg_spec = AnalysisSpec::new(
        "res-tg-v10",
        src_id.as_str(),
        AnalysisKind::TwoGroupComparison(TwoGroupSpec {
            method: TwoGroupMethod::UnpairedT,
            equivalence: Some(expected_eq.clone()),
            bootstrap_ci: Some(expected_boot),
            bayes_factor: Some(expected_bf),
            ..Default::default()
        }),
    )
    .unwrap();
    let desc_spec = AnalysisSpec::new(
        "res-desc-v10",
        src_id.as_str(),
        AnalysisKind::DescriptiveStats(DescriptiveSpec { bootstrap_ci: Some(expected_boot), ..Default::default() }),
    )
    .unwrap();
    doc.add_result_sheet(ResultSheet::new(tg_spec).unwrap()).unwrap();
    doc.add_result_sheet(ResultSheet::new(desc_spec).unwrap()).unwrap();

    let saved = save_project_bytes(&doc).unwrap();
    let (reopened, warnings) = open_project_bytes_with_warnings(&saved).unwrap();
    assert!(warnings.is_empty(), "clean v10 round-trip must emit no warnings: {warnings:?}");
    assert_eq!(reopened.schema_version, CURRENT_SCHEMA_VERSION);
    let reopened_tg = reopened.result_sheet(&curvebook_doc::SheetId::new("res-tg-v10")).unwrap();
    match &reopened_tg.analysis.kind {
        AnalysisKind::TwoGroupComparison(spec) => {
            assert_eq!(spec.equivalence, Some(expected_eq));
            assert_eq!(spec.bootstrap_ci, Some(expected_boot));
            assert_eq!(spec.bayes_factor, Some(expected_bf));
        }
        other => panic!("expected TwoGroupComparison, got {other:?}"),
    }
    let reopened_desc = reopened.result_sheet(&curvebook_doc::SheetId::new("res-desc-v10")).unwrap();
    match &reopened_desc.analysis.kind {
        AnalysisKind::DescriptiveStats(spec) => assert_eq!(spec.bootstrap_ci, Some(expected_boot)),
        other => panic!("expected DescriptiveStats, got {other:?}"),
    }

    // 2. Forward refusal: schema version CURRENT_SCHEMA_VERSION + 1 must be rejected.
    let mut future_val = serde_json::to_value(&doc).unwrap();
    future_val["schema_version"] = json!(CURRENT_SCHEMA_VERSION + 1);
    let future_doc_bytes = serde_json::to_vec(&future_val).unwrap();
    let future_manifest = json!({
        "format": "curvebook-archive",
        "schema_version": CURRENT_SCHEMA_VERSION + 1,
        "kind": "Project",
        "title": doc.title,
        "document_crc32": crc32fast::hash(&future_doc_bytes),
        "sheets": []
    });
    let future_manifest_bytes = serde_json::to_vec(&future_manifest).unwrap();
    let future_zip = build_zip_entries(&[("manifest.json", &future_manifest_bytes), ("document.json", &future_doc_bytes)]);
    assert!(matches!(open_project_bytes(&future_zip), Err(FormatError::UnsupportedSchemaVersion { .. })));

    // 3. Strict vs Normalize streaming validation on a v9 document with an oversized DataSheet title:
    //    - Strict mode (via checkpoint validation in validate_project_document) MUST reject it.
    //    - Normalize mode (via open_project_bytes_with_warnings) truncates it with a warning.
    let base_v9 = sample_column_project("V9 Strict Check");
    let mut v9_val = serde_json::to_value(&base_v9).unwrap();
    v9_val["schema_version"] = json!(9);
    v9_val["data_sheets"][0]["title"] = json!("X".repeat(MAX_TITLE_BYTES + 16));
    let v9_json = serde_json::to_string(&v9_val).unwrap();

    let mut host = ProjectDocument::new("Strict Host").unwrap();
    host.checkpoints.push(NamedCheckpoint {
        id: String::from("cp-v9-oversized"),
        name: String::from("Legacy v9"),
        note: String::new(),
        created_utc: String::from("2026-12-03T00:00:00Z"),
        snapshot_json: v9_json.clone(),
    });
    assert!(
        validate_project_document(&host).is_err(),
        "ValidationMode::Strict must reject oversized DataSheet title in v9 streamed document instead of silently normalizing"
    );

    let v9_manifest = json!({
        "format": "curvebook-archive",
        "schema_version": 9,
        "kind": "Project",
        "title": base_v9.title,
        "document_crc32": crc32fast::hash(v9_json.as_bytes()),
        "sheets": []
    });
    let v9_manifest_bytes = serde_json::to_vec(&v9_manifest).unwrap();
    let v9_zip = build_zip_entries(&[("manifest.json", &v9_manifest_bytes), ("document.json", v9_json.as_bytes())]);
    let (norm_doc, norm_warnings) = open_project_bytes_with_warnings(&v9_zip).unwrap();
    assert_eq!(norm_doc.schema_version, CURRENT_SCHEMA_VERSION);
    assert!(norm_doc.data_sheets[0].title.len() <= MAX_TITLE_BYTES);
    assert!(norm_warnings.iter().any(|w| w.contains("truncated oversized")), "expected truncation warning, got {norm_warnings:?}");
}
