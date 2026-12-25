use curvebook_doc::{CURRENT_SCHEMA_VERSION, ColumnDesignHint, ColumnTable, DataSheet, ProjectDocument, TableArchetype};

use super::unpacked::{
    MidCommitDirective, UNPACKED_TX_COMMIT_MARKER, UNPACKED_TX_DIR, UNPACKED_TX_NEXT_DIR, UNPACKED_TX_PREV_DIR, save_project_unpacked_dir_driven,
    save_project_unpacked_dir_driven_with_rollback, save_project_unpacked_dir_in_driven_with_rollback, save_project_unpacked_dir_with_hook,
};
use super::{DOCUMENT_PATH, MANIFEST_PATH, is_unpacked_project_dir, open_project_unpacked_dir, save_project_unpacked_dir};

fn test_col_sheet(id: &str, title: &str, val: f64) -> DataSheet {
    let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, 1).unwrap();
    col.data_sets[0].cells[0] = vec![curvebook_doc::Cell::number(val)];
    DataSheet::new(id, title, TableArchetype::Column(col)).unwrap()
}

#[test]
fn unpacked_save_rolls_back_committed_files_on_mid_commit_failure() {
    let dir = std::env::temp_dir().join(format!("cb-unpacked-rollback-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);

    let mut doc_v1 = ProjectDocument::new("Version One").unwrap();
    doc_v1.add_data_sheet(test_col_sheet("sheet-a", "A", 10.0)).unwrap();
    save_project_unpacked_dir(&doc_v1, &dir).unwrap();

    let mut doc_v2 = doc_v1.clone();
    doc_v2.title = String::from("Version Two");
    doc_v2.add_data_sheet(test_col_sheet("sheet-b", "B", 20.0)).unwrap();

    // Simulate failure right before committing `manifest.json` (after `document.json` and new CSV committed).
    let err = save_project_unpacked_dir_with_hook(&doc_v2, &dir, |rel| {
        if rel == MANIFEST_PATH { Err(std::io::Error::other("simulated disk failure")) } else { Ok(()) }
    })
    .unwrap_err();
    assert!(matches!(err, crate::error::FormatError::Io(_)));

    // Re-opening must recover intact `doc_v1` with zero CRC mismatch, zero leaked `sheet-b.csv`, and zero stage temps.
    let reloaded = open_project_unpacked_dir(&dir).unwrap();
    assert_eq!(reloaded, doc_v1);
    assert!(!dir.join("sheets/sheet-b.csv").exists());
    assert!(!dir.join(UNPACKED_TX_DIR).exists());
    for entry in std::fs::read_dir(&dir).unwrap() {
        let name = entry.unwrap().file_name().to_string_lossy().into_owned();
        assert!(!name.contains(".stage."), "leaked staging temp file: {name}");
    }

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn unpacked_save_succeeds_with_a_warning_when_the_saved_files_cannot_be_reread() {
    let dir = std::env::temp_dir().join(format!("cb-unpacked-reread-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let mut doc = ProjectDocument::new("Version One").unwrap();
    doc.add_data_sheet(test_col_sheet("sheet-a", "A", 10.0)).unwrap();
    save_project_unpacked_dir(&doc, &dir).unwrap();
    doc.title = String::from("Version Two");

    // The unchanged CSV is not rewritten; while the manifest is committed, something else makes it unreadable.
    let root = curvebook_platform::ConfinedDir::open_ambient(&dir).unwrap();
    let csv = dir.join("sheets/sheet-a.csv");
    let on_commit = |rel: &str| {
        if rel == MANIFEST_PATH {
            std::fs::remove_file(&csv).unwrap();
            std::fs::create_dir(&csv).unwrap();
        }
        MidCommitDirective::Proceed
    };
    let saved =
        save_project_unpacked_dir_in_driven_with_rollback(&doc, &root, None, true, on_commit, super::unpacked::confined_restore_file).unwrap();
    assert!(std::fs::read_to_string(dir.join(DOCUMENT_PATH)).unwrap().contains("Version Two"));
    assert_eq!(saved.fingerprint, None);
    assert!(matches!(saved.warnings.as_slice(), [w] if w.contains("was saved")), "{:?}", saved.warnings);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn unpacked_save_crash_between_document_and_manifest_recovers_on_reopen_and_resave() {
    let dir = std::env::temp_dir().join(format!("cb-unpacked-crash-tx-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);

    let mut doc_v1 = ProjectDocument::new("Version One").unwrap();
    doc_v1.add_data_sheet(test_col_sheet("sheet-a", "A", 10.0)).unwrap();
    doc_v1.add_data_sheet(test_col_sheet("sheet-c", "C", 30.0)).unwrap();
    save_project_unpacked_dir(&doc_v1, &dir).unwrap();

    let mut doc_v2 = ProjectDocument::new("Version Two").unwrap();
    doc_v2.add_data_sheet(test_col_sheet("sheet-a", "A", 10.0)).unwrap();
    doc_v2.add_data_sheet(test_col_sheet("sheet-b", "B", 20.0)).unwrap();

    // Abruptly crash right after `document.json` and `sheets/sheet-b.csv` rename, BEFORE `manifest.json` rename & pruning.
    let err = save_project_unpacked_dir_driven(&doc_v2, &dir, |rel| {
        if rel == MANIFEST_PATH { MidCommitDirective::SimulateCrash } else { MidCommitDirective::Proceed }
    })
    .unwrap_err();
    assert!(matches!(err, crate::error::FormatError::Io(_)));

    // Verify the torn on-disk state matches the bug window: new document.json vs old manifest.json.
    let disk_doc = std::fs::read_to_string(dir.join(DOCUMENT_PATH)).unwrap();
    let disk_manifest = std::fs::read_to_string(dir.join(MANIFEST_PATH)).unwrap();
    assert!(disk_doc.contains("Version Two"));
    assert!(disk_manifest.contains("Version One"));
    assert!(dir.join(UNPACKED_TX_DIR).join(UNPACKED_TX_COMMIT_MARKER).exists());

    // Reopen must recover a complete valid generation (`doc_v2`) repeatedly without CorruptCrc.
    assert!(is_unpacked_project_dir(&dir));
    assert_eq!(open_project_unpacked_dir(&dir).unwrap(), doc_v2);
    assert_eq!(open_project_unpacked_dir(&dir).unwrap(), doc_v2);

    // Subsequent save reconciles the interrupted transaction, prunes stale `sheet-c.csv`, and cleans all tx/stage artifacts.
    let mut doc_v3 = doc_v2.clone();
    doc_v3.title = String::from("Version Three");
    save_project_unpacked_dir(&doc_v3, &dir).unwrap();

    assert_eq!(open_project_unpacked_dir(&dir).unwrap(), doc_v3);
    assert!(!dir.join(UNPACKED_TX_DIR).exists());
    assert!(!dir.join("sheets/sheet-c.csv").exists());
    for entry in std::fs::read_dir(&dir).unwrap() {
        let name = entry.unwrap().file_name().to_string_lossy().into_owned();
        assert!(!name.contains(".stage."), "leaked staging temp file after recovery: {name}");
    }

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn unpacked_save_crash_falls_back_to_prev_and_recovers_initial_commit() {
    let dir = std::env::temp_dir().join(format!("cb-unpacked-crash-fallback-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);

    // Part A: crash on initial commit (no prior `prev/` snapshot exists) still recovers Gen 1 from `next/`.
    let mut doc_v1 = ProjectDocument::new("Initial Gen").unwrap();
    doc_v1.add_data_sheet(test_col_sheet("sheet-a", "A", 10.0)).unwrap();
    let _ = save_project_unpacked_dir_driven(&doc_v1, &dir, |rel| {
        if rel == MANIFEST_PATH { MidCommitDirective::SimulateCrash } else { MidCommitDirective::Proceed }
    })
    .unwrap_err();
    assert!(is_unpacked_project_dir(&dir));
    assert_eq!(open_project_unpacked_dir(&dir).unwrap(), doc_v1);
    save_project_unpacked_dir(&doc_v1, &dir).unwrap();
    assert!(!dir.join(UNPACKED_TX_DIR).exists());

    // Part B: crash updating to `doc_v2`, then corrupt `tx/next/document.json` -> must fall back cleanly to `tx/prev/` (`doc_v1`).
    let mut doc_v2 = doc_v1.clone();
    doc_v2.title = String::from("Second Gen");
    doc_v2.add_data_sheet(test_col_sheet("sheet-b", "B", 25.0)).unwrap();
    let _ = save_project_unpacked_dir_driven(&doc_v2, &dir, |rel| {
        if rel == MANIFEST_PATH { MidCommitDirective::SimulateCrash } else { MidCommitDirective::Proceed }
    })
    .unwrap_err();
    std::fs::write(dir.join(UNPACKED_TX_DIR).join(UNPACKED_TX_NEXT_DIR).join(DOCUMENT_PATH), b"{corrupt").unwrap();
    assert!(is_unpacked_project_dir(&dir));
    assert_eq!(open_project_unpacked_dir(&dir).unwrap(), doc_v1);

    // Re-saving reconciles cleanly to `doc_v1` and removes orphaned `sheet-b.csv`.
    save_project_unpacked_dir(&doc_v1, &dir).unwrap();
    assert_eq!(open_project_unpacked_dir(&dir).unwrap(), doc_v1);
    assert!(!dir.join("sheets/sheet-b.csv").exists());
    assert!(!dir.join(UNPACKED_TX_DIR).exists());

    // Part C: pre-commit `.curvebook.tx/next` with future schema version must block overwrite & preserve tx state.
    let future_dir = dir.join(UNPACKED_TX_DIR).join(UNPACKED_TX_NEXT_DIR);
    std::fs::create_dir_all(&future_dir).unwrap();
    let future_ver = CURRENT_SCHEMA_VERSION + 1;
    std::fs::write(
        future_dir.join(MANIFEST_PATH),
        format!(r#"{{"format":"curvebook-archive","schema_version":{future_ver},"kind":"project","title":"Future","document_crc32":0,"sheets":[]}}"#),
    )
    .unwrap();
    assert!(matches!(
        save_project_unpacked_dir(&doc_v1, &dir),
        Err(crate::error::FormatError::UnsupportedSchemaVersion { version, .. }) if version == future_ver
    ));

    // Removing the pending future tx leaves intact `doc_v1` (with only a benign non-COMMITTING folder ignored if removed).
    std::fs::remove_dir_all(dir.join(UNPACKED_TX_DIR)).unwrap();
    assert_eq!(open_project_unpacked_dir(&dir).unwrap(), doc_v1);

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn unpacked_save_preserves_tx_snapshots_and_reports_error_when_rollback_fails() {
    let dir = std::env::temp_dir().join(format!("cb-unpacked-rollback-fail-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);

    let mut doc_v1 = ProjectDocument::new("Version One").unwrap();
    doc_v1.add_data_sheet(test_col_sheet("sheet-a", "A", 10.0)).unwrap();
    save_project_unpacked_dir(&doc_v1, &dir).unwrap();

    let mut doc_v2 = doc_v1.clone();
    doc_v2.title = String::from("Version Two");
    doc_v2.add_data_sheet(test_col_sheet("sheet-b", "B", 20.0)).unwrap();

    // Commit succeeds for `document.json`, then fails at `manifest.json`, and rollback fails when rewriting `document.json`.
    let err = save_project_unpacked_dir_driven_with_rollback(
        &doc_v2,
        &dir,
        |rel| {
            if rel == MANIFEST_PATH {
                MidCommitDirective::FailRollback(std::io::Error::other("simulated manifest rename failure"))
            } else {
                MidCommitDirective::Proceed
            }
        },
        |path, _bytes| Err(crate::error::FormatError::Io(format!("simulated read-only rollback failure on {}", path.display()))),
    )
    .unwrap_err();

    let msg = err.to_string();
    assert!(msg.contains("simulated manifest rename failure"), "error must report commit failure: {msg}");
    assert!(msg.contains("rollback also failed"), "error must report rollback failure: {msg}");
    assert!(msg.contains("simulated read-only rollback failure"), "error must include rollback cause: {msg}");

    // Commit marker and snapshots MUST remain preserved on disk so reopen recovers a complete generation cleanly.
    assert!(dir.join(UNPACKED_TX_DIR).join(UNPACKED_TX_COMMIT_MARKER).is_file());
    assert!(dir.join(UNPACKED_TX_DIR).join(UNPACKED_TX_NEXT_DIR).join(MANIFEST_PATH).is_file());
    assert!(dir.join(UNPACKED_TX_DIR).join(UNPACKED_TX_PREV_DIR).join(MANIFEST_PATH).is_file());
    assert!(is_unpacked_project_dir(&dir));
    assert_eq!(open_project_unpacked_dir(&dir).unwrap(), doc_v2);

    // Even if `next/` were later unreadable, `prev/` recovery still yields complete `doc_v1`.
    let orig_next_doc = std::fs::read(dir.join(UNPACKED_TX_DIR).join(UNPACKED_TX_NEXT_DIR).join(DOCUMENT_PATH)).unwrap();
    std::fs::write(dir.join(UNPACKED_TX_DIR).join(UNPACKED_TX_NEXT_DIR).join(DOCUMENT_PATH), b"{corrupt").unwrap();
    assert_eq!(open_project_unpacked_dir(&dir).unwrap(), doc_v1);
    std::fs::write(dir.join(UNPACKED_TX_DIR).join(UNPACKED_TX_NEXT_DIR).join(DOCUMENT_PATH), orig_next_doc).unwrap();

    // Subsequent save reconciles the pending transaction and cleans `.curvebook.tx/`.
    let mut doc_v3 = doc_v2.clone();
    doc_v3.title = String::from("Version Three");
    save_project_unpacked_dir(&doc_v3, &dir).unwrap();
    assert_eq!(open_project_unpacked_dir(&dir).unwrap(), doc_v3);
    assert!(!dir.join(UNPACKED_TX_DIR).exists());

    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(unix)]
#[test]
fn unpacked_save_preserves_tx_when_root_becomes_readonly_after_document_publish() {
    use std::os::unix::fs::PermissionsExt as _;

    let dir = std::env::temp_dir().join(format!("cb-unpacked-ro-rollback-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);

    let mut doc_v1 = ProjectDocument::new("Gen 1").unwrap();
    doc_v1.add_data_sheet(test_col_sheet("sheet-a", "A", 1.0)).unwrap();
    save_project_unpacked_dir(&doc_v1, &dir).unwrap();

    let mut doc_v2 = doc_v1.clone();
    doc_v2.title = String::from("Gen 2");
    if let TableArchetype::Column(ref mut c) = doc_v2.data_sheets[0].archetype {
        c.data_sets[0].cells[0] = vec![curvebook_doc::Cell::number(2.0)];
    }

    let dir_clone = dir.clone();
    let res = save_project_unpacked_dir_driven(&doc_v2, &dir, move |rel| {
        if rel == MANIFEST_PATH {
            let _ = std::fs::set_permissions(&dir_clone, std::fs::Permissions::from_mode(0o555));
        }
        MidCommitDirective::Proceed
    });

    let _ = std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755));
    if let Err(err) = res {
        // Non-root UID: `manifest.json` rename AND `document.json` rollback both failed with PermissionDenied.
        let msg = err.to_string();
        assert!(msg.contains("rollback also failed"), "expected rollback failure in error, got: {msg}");
        assert!(dir.join(UNPACKED_TX_DIR).join(UNPACKED_TX_COMMIT_MARKER).is_file());
        assert!(is_unpacked_project_dir(&dir));
        assert_eq!(open_project_unpacked_dir(&dir).unwrap(), doc_v2);
        save_project_unpacked_dir(&doc_v2, &dir).unwrap();
        assert!(!dir.join(UNPACKED_TX_DIR).exists());
    } else {
        // Running with privileges that bypass 0o555 (e.g. root): save succeeded, so the reopened
        // project must equal doc_v2 and the transaction directory must be cleaned up (`CB-1959`).
        assert_eq!(open_project_unpacked_dir(&dir).unwrap(), doc_v2);
        assert!(!dir.join(UNPACKED_TX_DIR).exists());
    }

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn build_archive_entries_normalizes_older_version_identically_to_current() {
    use super::ArchiveKind;
    use super::io::build_archive_entries;

    let mut current = ProjectDocument::new("Borrow Path").unwrap();
    current.add_data_sheet(test_col_sheet("sheet-a", "A", 42.0)).unwrap();
    assert_eq!(current.schema_version, CURRENT_SCHEMA_VERSION);

    let mut legacy = current.clone();
    legacy.schema_version = 0;

    let current_entries = build_archive_entries(&current, ArchiveKind::Project).unwrap();
    let legacy_entries = build_archive_entries(&legacy, ArchiveKind::Project).unwrap();
    assert_eq!(current_entries, legacy_entries);
}

#[test]
fn issue_80_archive_document_ref_matches_owned_project_document_bytes() {
    use super::io::ArchiveDocumentRef;

    let mut doc = ProjectDocument::new("Zero-Clone Parity").unwrap();
    doc.schema_version = 4;
    doc.add_data_sheet(test_col_sheet("sheet-a", "A", 42.0)).unwrap();
    let raw = b"\x89PNG\r\n\x1a\nplaceholder".to_vec();
    let png_asset = curvebook_doc::ProjectImageAsset {
        asset_id: curvebook_doc::content_addressed_asset_id(&raw),
        media_type: curvebook_doc::ImageMimeKind::Png,
        pixel_size: (2, 2),
        bytes: raw,
    };
    doc.image_assets.push(png_asset);

    let mut expected_doc = doc.clone();
    expected_doc.schema_version = CURRENT_SCHEMA_VERSION;
    for asset in &mut expected_doc.image_assets {
        asset.bytes.clear();
    }

    let view = ArchiveDocumentRef::from_doc(&doc);
    assert_eq!(serde_json::to_vec_pretty(&view).unwrap(), serde_json::to_vec_pretty(&expected_doc).unwrap());
    assert_eq!(serde_json::to_vec(&view).unwrap(), serde_json::to_vec(&expected_doc).unwrap());
}

#[test]
fn issue_80_zero_sheet_compressed_archive_limit_refused_by_validator() {
    use super::io::measure_compressed_archive_bytes;
    use super::{FormatError, MAX_ARCHIVE_FILE_BYTES, save_project_bytes, validate_archive_save_limits};
    use curvebook_doc::{ConstantValue, InfoConstant, InfoSheet};

    // 1. Direct boundary check: 0 data sheets and 0 assets with compressed total > MAX_ARCHIVE_FILE_BYTES.
    let empty_doc = ProjectDocument::new("Zero Sheets").unwrap();
    let err =
        measure_compressed_archive_bytes(&empty_doc, 1024, b"{}", &[], MAX_ARCHIVE_FILE_BYTES as u64, flate2::Compression::default()).unwrap_err();
    assert!(matches!(err, FormatError::FileTooLarge { limit_bytes, .. } if limit_bytes == MAX_ARCHIVE_FILE_BYTES));

    // 2. End-to-end 0-datasheet, 0-asset document whose compact `document.json` is <= 256 MiB
    //    uncompressed (~172 MB of high-entropy base64-alphabet constants) yet > 128 MiB
    //    compressed must be refused identically by both `validate_archive_save_limits` and
    //    `save_project_bytes`.
    let mut high_entropy_doc = ProjectDocument::new("High Entropy Info Only").unwrap();
    let mut info = InfoSheet::new_preseeded("info-rand", "Random Constants").unwrap();
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut rng_state: u64 = 0x9e37_79b9_7f4a_7c15;
    let mut next_u64 = || -> u64 {
        rng_state ^= rng_state << 13;
        rng_state ^= rng_state >> 7;
        rng_state ^= rng_state << 17;
        rng_state
    };
    // 3,600 constants * 54,000 high-entropy 6-bit chars (~196 MB compact JSON < 256 MiB
    // uncompressed, ~147 MB Deflate-compressed > 128 MiB = MAX_ARCHIVE_FILE_BYTES,
    // staying within MAX_INFO_CONSTANTS and MAX_INFO_CONSTANT_TEXT_BYTES).
    const CONST_COUNT: usize = 3_600;
    const VALUE_LEN: usize = 54_000;
    info.constants.reserve(CONST_COUNT);
    for idx in 0..CONST_COUNT {
        let mut val = String::with_capacity(VALUE_LEN);
        while val.len() < VALUE_LEN {
            let mut bits = next_u64();
            for _ in 0..10 {
                if val.len() == VALUE_LEN {
                    break;
                }
                let byte = ALPHABET[(bits & 0x3f) as usize];
                val.push(char::from(byte));
                bits >>= 6;
            }
        }
        info.constants.push(InfoConstant { name: format!("k{idx:05}"), value: ConstantValue::Text(val), units: None });
    }
    high_entropy_doc.add_info_sheet(info).unwrap();

    let val_err = validate_archive_save_limits(&high_entropy_doc).unwrap_err();
    assert!(
        matches!(val_err, FormatError::FileTooLarge { limit_bytes, .. } if limit_bytes == MAX_ARCHIVE_FILE_BYTES),
        "expected FileTooLarge from validate_archive_save_limits, got {val_err:?}"
    );
    let save_err = save_project_bytes(&high_entropy_doc).unwrap_err();
    assert!(
        matches!(save_err, FormatError::FileTooLarge { limit_bytes, .. } if limit_bytes == MAX_ARCHIVE_FILE_BYTES),
        "expected FileTooLarge from save_project_bytes, got {save_err:?}"
    );
}

#[test]
fn issue_80_fast_path_upper_bound_catches_csv_header_and_sequence_expansion() {
    use super::io::{ArchiveDocumentRef, conservative_archive_total_upper_bound};
    use super::{FormatError, MAX_ARCHIVE_FILE_BYTES, save_project_bytes, validate_archive_save_limits};
    use curvebook_doc::{
        DataSetColumn, DataSheet, GroupedTable, MAX_TITLE_BYTES, ReplicateStacking, SequenceProgression, SubcolumnMode, TableArchetype, XColumnMode,
        XyTable,
    };

    // 1. Multi-subcolumn long-title table: 1 row * 256 replicates * 265 data sets with
    //    3,968-byte titles has compact `document.json` ~ 3.5 MiB (naive `3x` ~ 10.5 MiB
    //    << 128 MiB), yet its CSV header repeats every title 256x (~269 MiB > 256 MiB cap).
    let long_title = "T".repeat(MAX_TITLE_BYTES - 128);
    let mode = SubcolumnMode::RawReplicates(256);
    let mut data_sets = Vec::with_capacity(265);
    for _ in 0..265 {
        data_sets.push(DataSetColumn::new(long_title.clone(), 1, 256).unwrap());
    }
    let grouped_table = GroupedTable {
        row_factor_title: String::from("Row"),
        column_factor_title: String::from("Col"),
        row_titles: Vec::new(),
        row_numeric_spacing: None,
        subcolumn_mode: mode,
        replicate_stacking: ReplicateStacking::default(),
        three_way_grouping: None,
        data_sets,
    };
    let mut doc = ProjectDocument::new("Wide Header Expansion").unwrap();
    doc.add_data_sheet(DataSheet::new("wide", "Wide Headers", TableArchetype::Grouped(grouped_table)).unwrap()).unwrap();

    let compact_len = serde_json::to_vec(&ArchiveDocumentRef::from_doc(&doc)).unwrap().len() as u64;
    assert!(compact_len * 3 <= MAX_ARCHIVE_FILE_BYTES as u64, "fixture must defeat naive 3x bound (compact_len={compact_len})");
    assert!(
        conservative_archive_total_upper_bound(&doc, compact_len, 0, 3) > MAX_ARCHIVE_FILE_BYTES as u64,
        "sound fast-path bound must route wide-header table to exact validation"
    );
    assert!(matches!(validate_archive_save_limits(&doc), Err(FormatError::ZipBomb { .. })));
    assert!(matches!(save_project_bytes(&doc), Err(FormatError::ZipBomb { .. })));

    // 2. `XColumnMode::GeneratedSequence` with 400k rows and empty `x_cells` materializes
    //    400k numeric X values in CSV; upper bound must exceed actual `document.json` + CSV.
    let xy = XyTable {
        x_title: String::from("X"),
        x_mode: XColumnMode::GeneratedSequence { start: 1.0, step: 1.0, progression: SequenceProgression::Arithmetic },
        x_subcolumn_titles: Vec::new(),
        x_display_decimals: None,
        x_cells: vec![Vec::new(); 400_000].into(),
        row_titles: Vec::new(),
        row_titles_expanded: false,
        y_subcolumn_mode: SubcolumnMode::Single,
        data_sets: vec![DataSetColumn::new("Y", 400_000, 1).unwrap()],
    };
    let mut seq_doc = ProjectDocument::new("Generated Sequence").unwrap();
    seq_doc.add_data_sheet(DataSheet::new("seq", "Seq", TableArchetype::Xy(xy)).unwrap()).unwrap();
    let seq_compact = serde_json::to_vec(&ArchiveDocumentRef::from_doc(&seq_doc)).unwrap().len() as u64;
    let seq_csv = crate::csv::export_datasheet_to_csv(&seq_doc.data_sheets[0], &crate::csv::CsvOptions::csv()).unwrap();
    let seq_upper = conservative_archive_total_upper_bound(&seq_doc, seq_compact, 0, 3);
    assert!(
        seq_upper >= seq_compact + seq_csv.len() as u64,
        "seq_upper={seq_upper} must bound seq_compact={seq_compact} + seq_csv={}",
        seq_csv.len()
    );
    validate_archive_save_limits(&seq_doc).unwrap();
}

#[test]
fn inspect_existing_unpacked_entry_reuses_same_size_buffer_and_handles_missing() {
    use super::unpacked::{ExistingEntryState, PriorSnapshot, inspect_existing_unpacked_entry};

    let dir = std::env::temp_dir().join(format!("cb-inspect-entry-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("entry.json");

    assert!(matches!(
        inspect_existing_unpacked_entry(&path, b"abcd").unwrap(),
        ExistingEntryState::NeedsWrite { prior: PriorSnapshot::DidNotExist, perms: None }
    ));

    std::fs::write(&path, b"abcd").unwrap();
    assert!(matches!(inspect_existing_unpacked_entry(&path, b"abcd").unwrap(), ExistingEntryState::Unchanged));

    match inspect_existing_unpacked_entry(&path, b"wxyz").unwrap() {
        ExistingEntryState::NeedsWrite { prior: PriorSnapshot::Existed(bytes), perms } => {
            assert_eq!(bytes, b"abcd");
            assert!(perms.is_some());
        }
        _ => panic!("expected NeedsWrite with prior bytes on same-size change"),
    }

    match inspect_existing_unpacked_entry(&path, b"longer").unwrap() {
        ExistingEntryState::NeedsWrite { prior: PriorSnapshot::Existed(bytes), .. } => {
            assert_eq!(bytes, b"abcd");
        }
        _ => panic!("expected NeedsWrite with prior bytes on size change"),
    }

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn v10_estimation_volcano_and_bootstrap_distributions_roundtrip_and_migration() {
    use curvebook_doc::{
        AnalysisKind, AnalysisSpec, BootstrapCiMethod, BootstrapCiSpec, EstimationComparisonMode, EstimationEffectSize, EstimationPlotSpec,
        GraphKind, GraphSheet, ResultBootstrapDistribution, SheetId, TwoGroupSpec, VolcanoLabelMode, VolcanoLabelRank, VolcanoNsRenderMode,
        VolcanoSpec,
    };
    use curvebook_palette::Rgba8;

    let mut doc = ProjectDocument::new("Schema v10 Test").unwrap();
    let ds = test_col_sheet("ds1", "Groups", 12.0);
    doc.add_data_sheet(ds.clone()).unwrap();

    let mut res = curvebook_doc::ResultSheet::new(
        AnalysisSpec::new(SheetId::new("res1"), SheetId::new("ds1"), AnalysisKind::TwoGroupComparison(TwoGroupSpec::default())).unwrap(),
    )
    .unwrap();
    res.status = curvebook_doc::ResultStatus::UpToDate;
    res.bootstrap_distributions.push(ResultBootstrapDistribution {
        metric: String::from("mean_diff"),
        estimate: -4.0,
        lower: -5.2,
        upper: -2.8,
        bootstrap_se: 0.6,
        confidence_percent: 95.0,
        resamples: 2_000,
        seed: 42,
        method: BootstrapCiMethod::Bca,
        density_points: vec![(-6.0, 0.1), (-4.0, 1.0), (-2.0, 0.1)],
        support_min: -6.0,
        support_max: -2.0,
    });
    doc.add_result_sheet(res).unwrap();

    let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g1"), &ds).unwrap();
    gs.spec.kind = GraphKind::Diagnostic(curvebook_doc::DiagnosticPlotKind::Volcano);
    gs.spec.estimation = EstimationPlotSpec {
        effect_size: EstimationEffectSize::HedgesG,
        comparison_mode: EstimationComparisonMode::PairedRepeated,
        show_bootstrap_curve: false,
        paired_lines: true,
        bootstrap: BootstrapCiSpec { method: BootstrapCiMethod::Percentile, resamples: 2_500, seed: 99 },
    };
    gs.spec.volcano = VolcanoSpec {
        p_threshold: Some(0.01),
        fc_lower: Some(-1.5),
        fc_upper: Some(1.5),
        label_mode: VolcanoLabelMode::TopN,
        label_rank_by: VolcanoLabelRank::Significance,
        top_n_labels: 20,
        pinned_labels: vec![String::from("TP53"), String::from("EGFR")],
        up_color: Some(Rgba8::rgb(200, 30, 30)),
        down_color: None,
        ns_color: None,
        ns_alpha: 0.35,
        show_hit_counts: true,
        ns_render_mode: VolcanoNsRenderMode::Raster,
    };
    doc.add_graph_sheet(gs).unwrap();

    let bytes = super::save_project_bytes(&doc).unwrap();
    let reopened = super::open_project_bytes(&bytes).unwrap();
    assert_eq!(reopened.schema_version, CURRENT_SCHEMA_VERSION);
    assert_eq!(reopened.graph_sheets[0].spec.estimation, doc.graph_sheets[0].spec.estimation);
    assert_eq!(reopened.graph_sheets[0].spec.volcano, doc.graph_sheets[0].spec.volcano);
    assert_eq!(reopened.result_sheets[0].bootstrap_distributions, doc.result_sheets[0].bootstrap_distributions);

    // .cbtemplate must strip bootstrap_distributions just like analysis tabs.
    let tpl_bytes = super::save_template_bytes(&doc).unwrap();
    let tpl_reopened = super::open_template_bytes(&tpl_bytes).unwrap();
    assert!(tpl_reopened.result_sheets[0].bootstrap_distributions.is_empty(), "template must strip bootstrap_distributions");

    // v9 -> v10 migration syncs legacy estimation_paired_lines into estimation.paired_lines.
    let mut raw_val = serde_json::to_value(&doc).unwrap();
    raw_val["schema_version"] = serde_json::json!(9);
    raw_val["graph_sheets"][0].as_object_mut().unwrap()["spec"].as_object_mut().unwrap().remove("estimation");
    raw_val["graph_sheets"][0].as_object_mut().unwrap()["spec"].as_object_mut().unwrap().remove("volcano");
    raw_val["graph_sheets"][0]["spec"]["estimation_paired_lines"] = serde_json::json!(true);
    let migrated = super::migration::migrate_document_json(raw_val, 9).unwrap();
    let mig_doc: ProjectDocument = serde_json::from_value(migrated).unwrap();
    assert!(mig_doc.graph_sheets[0].spec.estimation.paired_lines);

    // Forward version (`CURRENT_SCHEMA_VERSION + 1`) must be rejected cleanly.
    let future_val = serde_json::json!({ "schema_version": CURRENT_SCHEMA_VERSION + 1 });
    assert!(super::migration::migrate_document_json(future_val, CURRENT_SCHEMA_VERSION + 1).is_err());
}

#[test]
fn schema_v10_extract_role_bindings_roundtrip_v9_migration_and_v11_refusal() {
    use curvebook_doc::{
        AnalysisKind, AnalysisSpec, ExtractColumnRef, ExtractRoleBindings, MultipleVariablesTable, ResultSheet, TransformAnalysisSpec,
    };

    let mut doc = ProjectDocument::new("V10 Extract Roles").unwrap();
    let mv = MultipleVariablesTable::new(4, 2).unwrap();
    doc.add_data_sheet(DataSheet::new("mv-1", "Long Data", TableArchetype::MultipleVariables(mv)).unwrap()).unwrap();

    let roles = ExtractRoleBindings {
        x: Some(ExtractColumnRef::Name(String::from("Dose"))),
        response: Some(ExtractColumnRef::Index(3)),
        group: Some(ExtractColumnRef::Name(String::from("Treatment"))),
        replicate: Some(ExtractColumnRef::Name(String::from("Replicate"))),
        ..Default::default()
    };
    let spec_v10 = AnalysisSpec::new(
        "res-v10",
        "mv-1",
        AnalysisKind::Transform(TransformAnalysisSpec::SelectAndTransform {
            filter_formula: None,
            target_archetype: curvebook_doc::TableKind::Xy,
            derived_columns: Vec::new(),
            complete_rows_only: true,
            subject_column: None,
            row_title_column: None,
            contingency_count_column: None,
            include_variable_name_prefixes: false,
            roles: Some(roles.clone()),
        }),
    )
    .unwrap();
    doc.add_result_sheet(ResultSheet::new(spec_v10).unwrap()).unwrap();

    let bytes = super::save_project_bytes(&doc).unwrap();
    let reopened = super::open_project_bytes(&bytes).unwrap();
    assert_eq!(reopened.schema_version, CURRENT_SCHEMA_VERSION);
    assert_eq!(
        reopened.result_sheets[0].analysis.kind,
        AnalysisKind::Transform(TransformAnalysisSpec::SelectAndTransform {
            filter_formula: None,
            target_archetype: curvebook_doc::TableKind::Xy,
            derived_columns: Vec::new(),
            complete_rows_only: true,
            subject_column: None,
            row_title_column: None,
            contingency_count_column: None,
            include_variable_name_prefixes: false,
            roles: Some(roles),
        })
    );

    // v9 -> CURRENT_SCHEMA_VERSION migration leaves SelectAndTransform.roles as None.
    let mut v9_val = serde_json::to_value(&doc).unwrap();
    v9_val["schema_version"] = serde_json::json!(9);
    v9_val["result_sheets"][0]["analysis"]["kind"]["Transform"]["SelectAndTransform"].as_object_mut().unwrap().remove("roles");
    let migrated_v9 = super::migration::migrate_document_json(v9_val, 9).unwrap();
    let mig_v9_doc: ProjectDocument = serde_json::from_value(migrated_v9).unwrap();
    assert_eq!(mig_v9_doc.schema_version, CURRENT_SCHEMA_VERSION);
    assert!(matches!(
        &mig_v9_doc.result_sheets[0].analysis.kind,
        AnalysisKind::Transform(TransformAnalysisSpec::SelectAndTransform { roles: None, .. })
    ));

    // Forward version (`CURRENT_SCHEMA_VERSION + 1`) must be rejected with UnsupportedSchemaVersion.
    let future_ver = CURRENT_SCHEMA_VERSION + 1;
    let mut future_val = serde_json::to_value(&doc).unwrap();
    future_val["schema_version"] = serde_json::json!(future_ver);
    assert!(matches!(
        super::migration::migrate_document_json(future_val, future_ver),
        Err(crate::error::FormatError::UnsupportedSchemaVersion { version, max_supported })
            if version == future_ver && max_supported == CURRENT_SCHEMA_VERSION
    ));
}

#[test]
fn unpacked_anchored_tx_resists_ancestor_symlink_swap_mid_commit_and_on_open() {
    use curvebook_platform::{PlatformError, WorkdirGuard};

    let root = std::env::temp_dir().join(format!("cb-unpacked-ancestor-swap-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let workdir = root.join("workdir");
    let outside = root.join("outside");
    std::fs::create_dir_all(workdir.join("sub")).unwrap();
    std::fs::create_dir_all(&outside).unwrap();

    // Seed an outside decoy unpacked project.
    let mut decoy = ProjectDocument::new("OUTSIDE_DECOY_SENTINEL").unwrap();
    decoy.add_data_sheet(test_col_sheet("decoy-a", "Decoy", 99.0)).unwrap();
    let outside_proj = outside.join("proj.curvebook.d");
    save_project_unpacked_dir(&decoy, &outside_proj).unwrap();
    let decoy_manifest_before = std::fs::read(outside_proj.join("manifest.json")).unwrap();

    let guard = WorkdirGuard::new(&workdir).unwrap();
    let mut doc_v1 = ProjectDocument::new("Inside V1").unwrap();
    doc_v1.add_data_sheet(test_col_sheet("sheet-a", "A", 1.0)).unwrap();

    // Save v1 into `workdir/sub/proj.curvebook.d` anchored to `WorkdirGuard`.
    let anchored_dir = guard.create_dir_all_and_open("sub/proj.curvebook.d").unwrap();
    super::save_project_unpacked_dir_in(&doc_v1, &anchored_dir).unwrap();

    // Save v2 while swapping `workdir/sub` -> symlink to `outside` mid-commit (right before manifest.json rename).
    let mut doc_v2 = doc_v1.clone();
    doc_v2.title = String::from("Inside V2");
    let wd_hook = workdir.clone();
    let out_hook = outside.clone();
    let mut swapped = false;
    super::save_project_unpacked_dir_in_with_hook(&doc_v2, &anchored_dir, |rel| {
        if rel == MANIFEST_PATH && !swapped {
            swapped = true;
            std::fs::rename(wd_hook.join("sub"), wd_hook.join("sub_moved"))?;
            #[cfg(unix)]
            std::os::unix::fs::symlink(&out_hook, wd_hook.join("sub"))?;
            #[cfg(windows)]
            if let Err(err) = std::os::windows::fs::symlink_dir(&out_hook, wd_hook.join("sub"))
                && err.kind() != std::io::ErrorKind::PermissionDenied
            {
                return Err(err);
            }
        }
        Ok(())
    })
    .unwrap();

    // Outside decoy project must remain completely untouched.
    assert_eq!(std::fs::read(outside_proj.join("manifest.json")).unwrap(), decoy_manifest_before);
    // Original moved inside directory received the v2 commit.
    let inside_reopened = open_project_unpacked_dir(&workdir.join("sub_moved/proj.curvebook.d")).unwrap();
    assert_eq!(inside_reopened.title, "Inside V2");

    // Subsequent open through WorkdirGuard via the now-swapped `sub/proj.curvebook.d` must fail closed.
    if workdir.join("sub").exists() {
        let open_err = guard.open_dir("sub/proj.curvebook.d").expect_err("open through swapped ancestor must fail closed");
        assert!(matches!(open_err, PlatformError::PathEscape { .. }), "expected PathEscape, got {open_err:?}");
    }

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn open_project_unpacked_dir_with_warnings_and_bytes_counts_only_manifest_entries() {
    use super::open_project_unpacked_dir_with_warnings_and_bytes;

    let dir = std::env::temp_dir().join(format!("cb-unpacked-bytes-count-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);

    let mut doc = ProjectDocument::new("Tracked Bytes").unwrap();
    doc.add_data_sheet(test_col_sheet("sheet-a", "A", 12.5)).unwrap();
    save_project_unpacked_dir(&doc, &dir).unwrap();

    let expected_bytes = std::fs::metadata(dir.join(MANIFEST_PATH)).unwrap().len()
        + std::fs::metadata(dir.join(DOCUMENT_PATH)).unwrap().len()
        + std::fs::metadata(dir.join("sheets/sheet-a.csv")).unwrap().len();

    let (reopened, warnings, bytes_read) = open_project_unpacked_dir_with_warnings_and_bytes(&dir).unwrap();
    assert_eq!(reopened, doc);
    assert!(warnings.is_empty());
    assert_eq!(bytes_read as u64, expected_bytes);

    // Untracked files inside the directory must not affect the verified byte total.
    std::fs::write(dir.join("untracked_notes.bin"), vec![0xAB_u8; 4096]).unwrap();
    let (reopened2, _, bytes_read2) = open_project_unpacked_dir_with_warnings_and_bytes(&dir).unwrap();
    assert_eq!(reopened2, doc);
    assert_eq!(bytes_read2 as u64, expected_bytes);

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn oversized_compressible_manifest_rejected_before_deserialization() {
    use super::{MAX_MANIFEST_BYTES, ensure_existing_unpacked_dir_not_newer, open_project_bytes, parse_and_validate_manifest, save_project_bytes};
    use crate::error::FormatError;
    use crate::zip::{ZipArchive, ZipWriter};

    let mut doc = ProjectDocument::new("Manifest Budget").unwrap();
    doc.add_data_sheet(test_col_sheet("sheet-a", "A", 1.0)).unwrap();
    let valid_bytes = save_project_bytes(&doc).unwrap();
    let parsed = ZipArchive::from_bytes(&valid_bytes).unwrap();
    let base_manifest = parsed.get(MANIFEST_PATH).unwrap();
    let doc_bytes = parsed.get(DOCUMENT_PATH).unwrap().to_vec();
    let csv_bytes = parsed.get("sheets/sheet-a.csv").unwrap().to_vec();

    // Pad `manifest.json` with highly compressible trailing whitespace to exceed MAX_MANIFEST_BYTES.
    let target_len = usize::try_from(MAX_MANIFEST_BYTES).unwrap() + 1024;
    let mut oversized_manifest = base_manifest.to_vec();
    oversized_manifest.resize(target_len, b' ');

    // Direct call to `parse_and_validate_manifest` rejects with FileTooLarge before JSON parsing.
    let oversized_text = std::str::from_utf8(&oversized_manifest).unwrap();
    assert!(matches!(parse_and_validate_manifest(oversized_text), Err(FormatError::FileTooLarge { .. })));

    // Oversized title in manifest (project title and sheet title) is rejected by `validate_title`.
    let oversized_title = "X".repeat(curvebook_doc::MAX_TITLE_BYTES + 1);
    let bad_title_manifest = String::from_utf8(base_manifest.to_vec()).unwrap().replace("Manifest Budget", &oversized_title);
    assert!(matches!(parse_and_validate_manifest(&bad_title_manifest), Err(FormatError::Doc(curvebook_doc::DocError::TitleTooLong { .. }))));
    let bad_sheet_title_manifest =
        String::from_utf8(base_manifest.to_vec()).unwrap().replace("\"title\": \"A\"", &format!("\"title\": \"{oversized_title}\""));
    assert!(matches!(parse_and_validate_manifest(&bad_sheet_title_manifest), Err(FormatError::Doc(curvebook_doc::DocError::TitleTooLong { .. }))));

    // Compressed ZIP archive with oversized manifest is rejected before decompression/deserialization.
    let mut writer = ZipWriter::with_limits(super::native_archive_zip_limits());
    writer.add_file(MANIFEST_PATH, oversized_manifest.clone()).unwrap();
    writer.add_file(DOCUMENT_PATH, doc_bytes).unwrap();
    writer.add_file("sheets/sheet-a.csv", csv_bytes).unwrap();
    let oversized_zip = writer.finish().unwrap();
    assert!(oversized_zip.len() < 64 * 1024, "compressible oversized manifest should stay small on disk");
    assert!(matches!(open_project_bytes(&oversized_zip), Err(FormatError::ZipBomb { .. } | FormatError::FileTooLarge { .. })));

    // Unpacked `.curvebook.d/` directory with oversized `manifest.json` is also rejected at MAX_MANIFEST_BYTES.
    let dir = std::env::temp_dir().join(format!("cb-unpacked-manifest-cap-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    save_project_unpacked_dir(&doc, &dir).unwrap();
    std::fs::write(dir.join(MANIFEST_PATH), &oversized_manifest).unwrap();

    assert!(matches!(open_project_unpacked_dir(&dir), Err(FormatError::ZipBomb { .. } | FormatError::FileTooLarge { .. })));
    assert!(matches!(ensure_existing_unpacked_dir_not_newer(&dir), Err(FormatError::FileTooLarge { .. } | FormatError::ZipBomb { .. })));
    assert!(!is_unpacked_project_dir(&dir));

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn overwrite_preflight_streams_large_padded_document_and_accepts_just_below_limit_archive() {
    use super::{MAX_MANIFEST_BYTES, ensure_existing_archive_not_newer_bytes, open_project_bytes, save_project_bytes};
    use crate::error::FormatError;
    use crate::zip::{ZipArchive, ZipWriter};

    // 1. Large padded `document.json` (> 8 MiB) with future `schema_version: 9999` is detected via streaming.
    let pad_len = 8 * 1024 * 1024 + 4096;
    let mut padded_doc = Vec::with_capacity(pad_len + 64);
    padded_doc.extend_from_slice(b"{");
    padded_doc.resize(1 + pad_len, b' ');
    padded_doc.extend_from_slice(b"\"schema_version\": 9999}");

    let mut future_writer = ZipWriter::with_limits(super::native_archive_zip_limits());
    future_writer.add_file(DOCUMENT_PATH, padded_doc).unwrap();
    let future_zip = future_writer.finish().unwrap();
    assert!(future_zip.len() < 64 * 1024, "padded document.json should compress tightly");

    let err = ensure_existing_archive_not_newer_bytes(&future_zip).unwrap_err();
    assert!(
        matches!(err, FormatError::UnsupportedSchemaVersion { version: 9999, max_supported: CURRENT_SCHEMA_VERSION }),
        "expected UnsupportedSchemaVersion(9999), got {err:?}"
    );

    // 2. Just-below-limit valid `.curvebook` archive opens and passes overwrite preflight cleanly.
    let mut doc = ProjectDocument::new("Just Below Limit").unwrap();
    doc.add_data_sheet(test_col_sheet("sheet-a", "A", 42.0)).unwrap();
    let valid_bytes = save_project_bytes(&doc).unwrap();
    let parsed = ZipArchive::from_bytes(&valid_bytes).unwrap();
    let base_manifest = parsed.get(MANIFEST_PATH).unwrap();
    let doc_bytes = parsed.get(DOCUMENT_PATH).unwrap().to_vec();
    let csv_bytes = parsed.get("sheets/sheet-a.csv").unwrap().to_vec();

    let below_limit_len = usize::try_from(MAX_MANIFEST_BYTES).unwrap() - 128;
    let mut large_valid_manifest = base_manifest.to_vec();
    large_valid_manifest.resize(below_limit_len, b' ');

    let mut ok_writer = ZipWriter::with_limits(super::native_archive_zip_limits());
    ok_writer.add_file(MANIFEST_PATH, large_valid_manifest).unwrap();
    ok_writer.add_file(DOCUMENT_PATH, doc_bytes).unwrap();
    ok_writer.add_file("sheets/sheet-a.csv", csv_bytes).unwrap();
    let ok_zip = ok_writer.finish().unwrap();

    ensure_existing_archive_not_newer_bytes(&ok_zip).unwrap();
    let reopened = open_project_bytes(&ok_zip).unwrap();
    assert_eq!(reopened, doc);
}

#[test]
fn concurrent_unpacked_project_saves_serialize_cleanly_without_torn_state() {
    use std::sync::{Arc, Barrier};

    let root = std::env::temp_dir().join(format!("cb-unpacked-concurrent-lock-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    let proj_dir = Arc::new(root.join("shared.curvebook.d"));

    // Build 6 distinct valid documents with different titles and sheet sets so staging,
    // `.curvebook.tx/` markers, renames, and stale-CSV pruning all actively contend.
    let docs: Vec<ProjectDocument> = (0_usize..6)
        .map(|i| {
            let mut d = ProjectDocument::new(format!("Writer {i}")).unwrap();
            d.add_data_sheet(test_col_sheet(&format!("sheet_{i}_a"), &format!("Col {i}A"), (i + 1) as f64)).unwrap();
            if i % 2 == 0 {
                d.add_data_sheet(test_col_sheet(&format!("sheet_{i}_b"), &format!("Col {i}B"), (i + 10) as f64)).unwrap();
            }
            d
        })
        .collect();
    save_project_unpacked_dir(&docs[0], &proj_dir).unwrap();

    let barrier = Arc::new(Barrier::new(docs.len()));
    let mut handles = Vec::new();
    for doc in &docs {
        let doc = doc.clone();
        let dir = Arc::clone(&proj_dir);
        let b = Arc::clone(&barrier);
        handles.push(std::thread::spawn(move || {
            b.wait();
            for _ in 0..4 {
                save_project_unpacked_dir(&doc, &dir)?;
            }
            Ok::<(), crate::FormatError>(())
        }));
    }

    for h in handles {
        h.join().expect("writer thread must not panic").expect("concurrent unpacked save must serialize cleanly");
    }
    assert!(!proj_dir.join(UNPACKED_TX_DIR).exists(), "no stale .curvebook.tx directory may remain");
    let (reopened, warnings, fp) = super::open_project_unpacked_dir_with_warnings_and_fingerprint(&proj_dir).unwrap();
    assert!(warnings.is_empty());
    assert!(fp.is_some());
    assert!(docs.iter().any(|candidate| candidate == &reopened), "reopened unpacked dir must match one complete writer snapshot");

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn single_pass_open_fingerprints_match_on_disk_for_packed_and_unpacked() {
    use curvebook_platform::{ConfinedDir, FileFingerprint, WorkdirGuard};

    let root = std::env::temp_dir().join(format!("cb-single-pass-open-fp-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();

    let mut doc = ProjectDocument::new("Single Pass FP").unwrap();
    doc.add_data_sheet(test_col_sheet("sheet-a", "A", 7.25)).unwrap();

    // 1. Packed archive: open_project_file_with_warnings_and_fingerprint matches FileFingerprint::capture and WorkdirGuard read.
    let packed_path = root.join("study.curvebook");
    super::save_project_file(&packed_path, &doc).unwrap();
    let (opened_packed, packed_warnings, packed_fp) = super::open_project_file_with_warnings_and_fingerprint(&packed_path).unwrap();
    assert_eq!(opened_packed, doc);
    assert!(packed_warnings.is_empty());
    assert_eq!(Some(packed_fp.clone()), FileFingerprint::capture(&packed_path).unwrap());

    let wg = WorkdirGuard::new(&root).unwrap();
    let (wg_bytes, wg_fp) = wg.read_regular_file_bytes_with_fingerprint("study.curvebook", super::MAX_ARCHIVE_FILE_BYTES).unwrap();
    assert_eq!(wg_fp, packed_fp);
    assert_eq!(super::open_project_bytes(&wg_bytes).unwrap(), doc);

    // 2. Unpacked directory: ambient and confined single-pass open fingerprints agree and track manifest + document + CSV bytes.
    let unpacked_dir = root.join("study.curvebook.d");
    save_project_unpacked_dir(&doc, &unpacked_dir).unwrap();
    let (opened_unpacked, unpacked_warnings, unpacked_fp) = super::open_project_unpacked_dir_with_warnings_and_fingerprint(&unpacked_dir).unwrap();
    assert_eq!(opened_unpacked, doc);
    assert!(unpacked_warnings.is_empty());
    let fp_ambient = unpacked_fp.expect("unpacked open must return fingerprint");

    let confined = ConfinedDir::open_ambient(&unpacked_dir).unwrap();
    let (opened_confined, _, fp_confined) = super::open_project_unpacked_dir_in_with_warnings_and_fingerprint(&confined).unwrap();
    assert_eq!(opened_confined, doc);
    assert_eq!(fp_confined, Some(fp_ambient.clone()));

    let expected_len = std::fs::metadata(unpacked_dir.join(MANIFEST_PATH)).unwrap().len()
        + std::fs::metadata(unpacked_dir.join(DOCUMENT_PATH)).unwrap().len()
        + std::fs::metadata(unpacked_dir.join("sheets/sheet-a.csv")).unwrap().len();
    assert_eq!(fp_ambient.len, expected_len);

    let _ = std::fs::remove_dir_all(&root);
}

fn test_png_image_asset(seed: u8) -> curvebook_doc::ProjectImageAsset {
    use image::{ImageFormat, Rgba, RgbaImage};
    use std::io::Cursor;

    let mut img = RgbaImage::new(16, 16);
    for (x, y, px) in img.enumerate_pixels_mut() {
        *px = Rgba([seed.wrapping_add((x * 13) as u8), seed.wrapping_add((y * 17) as u8), ((x ^ y) as u8).wrapping_mul(11), 255]);
    }
    let mut png_bytes = Vec::new();
    img.write_to(&mut Cursor::new(&mut png_bytes), ImageFormat::Png).unwrap();
    crate::ingest_image_asset(&png_bytes).unwrap()
}

fn assert_delta_tx_layout(dir: &std::path::Path, asset_rel: &str) {
    let tx_next = dir.join(UNPACKED_TX_DIR).join(UNPACKED_TX_NEXT_DIR);
    let tx_prev = dir.join(UNPACKED_TX_DIR).join(UNPACKED_TX_PREV_DIR);

    // Unchanged multi-byte asset and unchanged sheet must NOT be duplicated into `.curvebook.tx/`.
    assert!(!tx_next.join(asset_rel).exists(), "unchanged asset must not be copied into tx/next");
    assert!(!tx_prev.join(asset_rel).exists(), "unchanged asset must not be copied into tx/prev");
    assert!(!tx_next.join("sheets/sheet-unchanged.csv").exists(), "unchanged sheet must not be copied into tx/next");
    assert!(!tx_prev.join("sheets/sheet-unchanged.csv").exists(), "unchanged sheet must not be copied into tx/prev");

    // Modified/added/deleted entries must be recorded precisely in their delta snapshots.
    assert!(tx_next.join(MANIFEST_PATH).is_file());
    assert!(tx_prev.join(MANIFEST_PATH).is_file());
    assert!(tx_next.join(DOCUMENT_PATH).is_file());
    assert!(tx_prev.join(DOCUMENT_PATH).is_file());
    assert!(tx_next.join("sheets/sheet-modified.csv").is_file());
    assert!(tx_prev.join("sheets/sheet-modified.csv").is_file());
    assert!(tx_next.join("sheets/sheet-added.csv").is_file());
    assert!(!tx_prev.join("sheets/sheet-added.csv").exists());
    assert!(!tx_next.join("sheets/sheet-deleted.csv").exists());
    assert!(tx_prev.join("sheets/sheet-deleted.csv").is_file());
}

#[test]
fn unpacked_incremental_delta_overlay_skips_unchanged_assets_and_preserves_recovery_and_fingerprint_parity() {
    let dir = std::env::temp_dir().join(format!("cb-unpacked-delta-overlay-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);

    let png_asset = test_png_image_asset(7);
    let asset_rel = format!("assets/{}.{}", png_asset.asset_id, png_asset.media_type.extension());

    let mut doc_v1 = ProjectDocument::new("Delta Gen 1").unwrap();
    doc_v1.add_data_sheet(test_col_sheet("sheet-unchanged", "Keep", 11.0)).unwrap();
    doc_v1.add_data_sheet(test_col_sheet("sheet-modified", "Edit", 22.0)).unwrap();
    doc_v1.add_data_sheet(test_col_sheet("sheet-deleted", "Drop", 33.0)).unwrap();
    doc_v1.image_assets.push(png_asset.clone());
    save_project_unpacked_dir(&doc_v1, &dir).unwrap();

    // No-op re-save must succeed without leaving any tx directory.
    save_project_unpacked_dir(&doc_v1, &dir).unwrap();
    assert!(!dir.join(UNPACKED_TX_DIR).exists());

    // Build v2 keeping the PNG asset and `sheet-unchanged` untouched, modifying `sheet-modified`,
    // removing `sheet-deleted`, and adding `sheet-added`.
    let mut doc_v2 = ProjectDocument::new("Delta Gen 2").unwrap();
    doc_v2.add_data_sheet(test_col_sheet("sheet-unchanged", "Keep", 11.0)).unwrap();
    doc_v2.add_data_sheet(test_col_sheet("sheet-modified", "Edit", 99.5)).unwrap();
    doc_v2.add_data_sheet(test_col_sheet("sheet-added", "New", 44.0)).unwrap();
    doc_v2.image_assets.push(png_asset);

    // Simulate crash after committing `document.json` + changed/added CSVs, before `manifest.json`.
    let err = save_project_unpacked_dir_driven(&doc_v2, &dir, |rel| {
        if rel == MANIFEST_PATH { MidCommitDirective::SimulateCrash } else { MidCommitDirective::Proceed }
    })
    .unwrap_err();
    assert!(matches!(err, crate::FormatError::Io(_)));
    assert_delta_tx_layout(&dir, &asset_rel);

    // Mid-tx overlay open must recover exact `doc_v2` and produce a valid single-pass fingerprint.
    assert!(is_unpacked_project_dir(&dir));
    let (reopened_mid, warnings_mid, fp_mid) = super::open_project_unpacked_dir_with_warnings_and_fingerprint(&dir).unwrap();
    assert_eq!(reopened_mid, doc_v2);
    assert!(warnings_mid.is_empty());
    let fp_mid = fp_mid.expect("mid-tx overlay open must compute combined fingerprint");

    // Corrupting `tx/next/document.json` must fall back through delta `tx/prev` + untouched `root`
    // and reconstruct exact `doc_v1` (including deleted sheet + untouched asset).
    let tx_next_doc = dir.join(UNPACKED_TX_DIR).join(UNPACKED_TX_NEXT_DIR).join(DOCUMENT_PATH);
    let saved_next_doc = std::fs::read(&tx_next_doc).unwrap();
    std::fs::write(&tx_next_doc, b"{corrupt").unwrap();
    let (reopened_prev, warnings_prev, fp_prev) = super::open_project_unpacked_dir_with_warnings_and_fingerprint(&dir).unwrap();
    assert_eq!(reopened_prev, doc_v1);
    assert!(warnings_prev.is_empty());
    assert!(fp_prev.is_some());
    std::fs::write(&tx_next_doc, saved_next_doc).unwrap();

    // Re-saving `doc_v2` reconciles the pending delta tx cleanly, prunes `sheet-deleted.csv`,
    // and produces content-identical fingerprint (`len` + `sha256`) to the mid-tx overlay open.
    save_project_unpacked_dir(&doc_v2, &dir).unwrap();
    assert!(!dir.join(UNPACKED_TX_DIR).exists());
    assert!(!dir.join("sheets/sheet-deleted.csv").exists());
    assert!(dir.join("sheets/sheet-added.csv").is_file());
    assert!(dir.join(&asset_rel).is_file());

    let (reopened_after, warnings_after, fp_after) = super::open_project_unpacked_dir_with_warnings_and_fingerprint(&dir).unwrap();
    assert_eq!(reopened_after, doc_v2);
    assert!(warnings_after.is_empty());
    let fp_after = fp_after.expect("post-reconcile open must compute combined fingerprint");
    assert_eq!(fp_after.len, fp_mid.len);
    assert_eq!(fp_after.sha256, fp_mid.sha256);

    // Mid-commit rollback on a subsequent delta save must cleanly restore `doc_v2`.
    let mut doc_v3 = doc_v2.clone();
    doc_v3.title = String::from("Delta Gen 3");
    doc_v3.add_data_sheet(test_col_sheet("sheet-rollback", "Rollback", 55.0)).unwrap();
    let rollback_err = save_project_unpacked_dir_with_hook(&doc_v3, &dir, |rel| {
        if rel == MANIFEST_PATH { Err(std::io::Error::other("simulated disk failure")) } else { Ok(()) }
    })
    .unwrap_err();
    assert!(matches!(rollback_err, crate::FormatError::Io(_)));
    assert!(!dir.join(UNPACKED_TX_DIR).exists());
    assert!(!dir.join("sheets/sheet-rollback.csv").exists());
    assert_eq!(open_project_unpacked_dir(&dir).unwrap(), doc_v2);

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn save_project_bytes_borrows_assets_with_precomputed_crc_and_enforces_strict_checkpoints() {
    use std::borrow::Cow;

    use super::ArchiveKind;
    use super::io::build_archive_entries;
    use super::validation::validate_checkpoints_strict;
    use super::{native_archive_zip_limits, open_project_bytes, save_project_bytes};
    use crate::zip::ZipWriter;

    let png_asset = test_png_image_asset(42);
    let mut snapshot_doc = ProjectDocument::new("Checkpoint Baseline").unwrap();
    snapshot_doc.add_data_sheet(test_col_sheet("sheet-base", "Base", 3.5)).unwrap();
    let snapshot_json = serde_json::to_string(&snapshot_doc).unwrap();

    let mut doc = snapshot_doc.clone();
    doc.title = String::from("Borrowed Asset Save");
    doc.image_assets.push(png_asset);
    doc.checkpoints.push(curvebook_doc::NamedCheckpoint {
        id: String::from("cp-1"),
        name: String::from("Baseline"),
        note: String::from("Before edit"),
        created_utc: String::from("2026-12-09T12:00:00Z"),
        snapshot_json: snapshot_json.clone(),
    });

    // Verify `build_archive_entries` borrows image asset bytes directly (zero clone) and carries precomputed CRCs.
    let entries = build_archive_entries(&doc, ArchiveKind::Project).unwrap();
    let asset_entry = entries.iter().find(|entry| entry.path.starts_with("assets/")).expect("asset entry must exist");
    assert!(matches!(asset_entry.bytes, Cow::Borrowed(_)), "image asset entry must borrow without cloning");
    assert!(
        std::ptr::eq(asset_entry.bytes.as_ptr(), doc.image_assets[0].bytes.as_ptr()),
        "borrowed asset slice must point directly into doc.image_assets[0].bytes"
    );
    assert_eq!(asset_entry.crc32, Some(crc32fast::hash(&doc.image_assets[0].bytes)));
    for entry in &entries {
        if entry.path != MANIFEST_PATH {
            assert_eq!(entry.crc32, Some(crc32fast::hash(entry.bytes.as_ref())), "entry `{}` CRC must match payload", entry.path);
        }
    }

    // Verify `save_project_bytes` matches standard owned `ZipWriter` byte-for-byte and round-trips cleanly.
    let mut reference_writer = ZipWriter::with_limits(native_archive_zip_limits());
    for entry in &entries {
        reference_writer.add_file(&entry.path, entry.bytes.as_ref().to_vec()).unwrap();
    }
    let reference_zip = reference_writer.finish().unwrap();
    let saved_zip = save_project_bytes(&doc).unwrap();
    assert_eq!(saved_zip, reference_zip, "zero-clone precomputed-CRC save_project_bytes must be byte-identical");
    assert_eq!(open_project_bytes(&saved_zip).unwrap(), doc);

    // Verify read-only `validate_checkpoints_strict` and `save_project_bytes` strictly reject invalid checkpoints.
    assert!(validate_checkpoints_strict(&doc.checkpoints).is_ok());

    let mut dup_doc = doc.clone();
    dup_doc.checkpoints.push(doc.checkpoints[0].clone());
    assert!(matches!(validate_checkpoints_strict(&dup_doc.checkpoints), Err(crate::FormatError::Json(_))));
    assert!(matches!(save_project_bytes(&dup_doc), Err(crate::FormatError::Json(_))));

    let mut long_id_doc = doc.clone();
    long_id_doc.checkpoints[0].id = "x".repeat(curvebook_doc::error::MAX_SHEET_ID_BYTES + 1);
    assert!(matches!(
        validate_checkpoints_strict(&long_id_doc.checkpoints),
        Err(crate::FormatError::Doc(curvebook_doc::DocError::InvalidIdentifier { .. }))
    ));
    assert!(matches!(save_project_bytes(&long_id_doc), Err(crate::FormatError::Doc(curvebook_doc::DocError::InvalidIdentifier { .. }))));

    let mut empty_id_doc = doc.clone();
    empty_id_doc.checkpoints[0].id = String::from("   ");
    assert!(matches!(validate_checkpoints_strict(&empty_id_doc.checkpoints), Err(crate::FormatError::Doc(curvebook_doc::DocError::EmptyIdentifier))));

    let mut nested_doc = doc.clone();
    nested_doc.checkpoints[0].snapshot_json = serde_json::to_string(&doc).unwrap();
    assert!(matches!(validate_checkpoints_strict(&nested_doc.checkpoints), Err(crate::FormatError::Json(_))));
    // CB-1191: `save_project_bytes` skips re-parsing immutable checkpoint `snapshot_json` payloads
    // (only cheap structural checks run on save); strict validation and `open_project_bytes` still reject them.
    let nested_saved = save_project_bytes(&nested_doc).unwrap();
    assert!(matches!(open_project_bytes(&nested_saved), Err(crate::FormatError::Json(_))));

    let mut corrupt_cp_doc = doc.clone();
    corrupt_cp_doc.checkpoints[0].snapshot_json = String::from("{not-valid-json");
    assert!(validate_checkpoints_strict(&corrupt_cp_doc.checkpoints).is_err());
    let corrupt_saved = save_project_bytes(&corrupt_cp_doc).unwrap();
    assert!(open_project_bytes(&corrupt_saved).is_err());
}

#[test]
fn migrate_v13_to_v14_backfills_result_frozen_and_preserves_frozen_stale_roundtrip() {
    use super::{open_project_bytes, save_project_bytes};
    use curvebook_doc::{AnalysisKind, AnalysisSpec, DescriptiveSpec, ResultSheet, ResultStatus, SheetId};

    let mut doc = ProjectDocument::new("Schema v14 Migration").unwrap();
    doc.add_data_sheet(test_col_sheet("d1", "Data 1", 10.0)).unwrap();
    let spec = AnalysisSpec::new(SheetId::new("r1"), SheetId::new("d1"), AnalysisKind::DescriptiveStats(DescriptiveSpec::default())).unwrap();
    let mut rs = ResultSheet::new(spec).unwrap();
    rs.status = ResultStatus::UpToDate;
    doc.add_result_sheet(rs).unwrap();

    // Simulate a v13 JSON payload lacking `frozen` on ResultSheet and `row_gutter_pt`/`col_gutter_pt` on LayoutSpec.
    let mut v13_val = serde_json::to_value(&doc).unwrap();
    v13_val["schema_version"] = serde_json::json!(13);
    v13_val["result_sheets"][0].as_object_mut().unwrap().remove("frozen");

    let upgraded = super::migration::migrate_document_json(v13_val, 13).unwrap();
    assert_eq!(upgraded["schema_version"], serde_json::json!(CURRENT_SCHEMA_VERSION));
    assert_eq!(upgraded["result_sheets"][0]["frozen"], serde_json::json!(false));
    let decoded: ProjectDocument = serde_json::from_value(upgraded).unwrap();
    assert!(!decoded.result_sheets[0].frozen);

    // Round-trip a frozen + FrozenStale ResultSheet through native archive bytes.
    doc.result_sheets[0].frozen = true;
    doc.result_sheets[0].status = ResultStatus::FrozenStale;
    let saved = save_project_bytes(&doc).unwrap();
    let reopened = open_project_bytes(&saved).unwrap();
    assert!(reopened.result_sheets[0].frozen);
    assert_eq!(reopened.result_sheets[0].status, ResultStatus::FrozenStale);
}

#[test]
fn overwrite_preflight_checks_document_json_version_and_compression_even_when_manifest_supported() {
    use super::ensure_existing_archive_not_newer_bytes;
    use crate::FormatError;
    use crate::zip::ZipWriter;

    let future_ver = CURRENT_SCHEMA_VERSION + 5;
    // 1. manifest.json reports supported version, document.json has newer version first.
    let mut zw = ZipWriter::with_limits(super::native_archive_zip_limits());
    zw.add_file(MANIFEST_PATH, format!(r#"{{"schema_version":{CURRENT_SCHEMA_VERSION}}}"#).into_bytes()).unwrap();
    zw.add_file(DOCUMENT_PATH, format!(r#"{{"schema_version":{future_ver},"title":"Future"}}"#).into_bytes()).unwrap();
    let zip_prefix = zw.finish().unwrap();
    assert!(matches!(
        ensure_existing_archive_not_newer_bytes(&zip_prefix),
        Err(FormatError::UnsupportedSchemaVersion { version, max_supported: CURRENT_SCHEMA_VERSION }) if version == future_ver
    ));

    // 2. manifest.json reports supported version, document.json has newer version AFTER >512 bytes.
    let mut zw2 = ZipWriter::with_limits(super::native_archive_zip_limits());
    zw2.add_file(MANIFEST_PATH, format!(r#"{{"schema_version":{CURRENT_SCHEMA_VERSION}}}"#).into_bytes()).unwrap();
    let pad = "x".repeat(600);
    zw2.add_file(DOCUMENT_PATH, format!(r#"{{"title":"{pad}","schema_version":{future_ver}}}"#).into_bytes()).unwrap();
    let zip_late = zw2.finish().unwrap();
    assert!(matches!(
        ensure_existing_archive_not_newer_bytes(&zip_late),
        Err(FormatError::UnsupportedSchemaVersion { version, max_supported: CURRENT_SCHEMA_VERSION }) if version == future_ver
    ));

    // 3. manifest.json reports supported version, document.json uses unsupported Zstd compression (method 93).
    let mut raw = Vec::new();
    let mut writer = rawzip::ZipArchiveWriter::new(&mut raw);
    let (mut e1, cfg1) = writer.new_file(MANIFEST_PATH).compression_method(rawzip::CompressionMethod::STORE).start().unwrap();
    let mut w1 = cfg1.wrap(&mut e1);
    std::io::Write::write_all(&mut w1, format!(r#"{{"schema_version":{CURRENT_SCHEMA_VERSION}}}"#).as_bytes()).unwrap();
    let (_, d1) = w1.finish().unwrap();
    e1.finish(d1).unwrap();
    let (mut e2, cfg2) = writer.new_file(DOCUMENT_PATH).compression_method(rawzip::CompressionMethod::from(93)).start().unwrap();
    let mut w2 = cfg2.wrap(&mut e2);
    std::io::Write::write_all(&mut w2, b"zstd-payload").unwrap();
    let (_, d2) = w2.finish().unwrap();
    e2.finish(d2).unwrap();
    writer.finish().unwrap();
    assert!(matches!(
        ensure_existing_archive_not_newer_bytes(&raw),
        Err(FormatError::UnsupportedCompression { ref entry, method: 93 }) if entry == DOCUMENT_PATH
    ));
}

#[test]
fn measure_compressed_archive_bytes_counts_image_assets_uncompressed() {
    use curvebook_doc::{ImageMimeKind, ProjectImageAsset};
    use flate2::Compression;

    let mut doc = ProjectDocument::new("Stored Image Budget").unwrap();
    // Highly compressible payload (256 KiB of zeros) that deflate would shrink to <1 KiB,
    // but BorrowedZipWriter stores uncompressed (`METHOD_STORED`).
    let asset_len = 256 * 1024;
    let payload = vec![0_u8; asset_len];
    let asset = ProjectImageAsset {
        asset_id: curvebook_doc::content_addressed_asset_id(&payload),
        media_type: ImageMimeKind::Tiff,
        pixel_size: (16, 16),
        bytes: payload,
    };
    doc.image_assets.push(asset);

    let measured = super::io::measure_compressed_archive_bytes(&doc, 512, b"{}", &[], 128, Compression::fast()).unwrap();
    assert!(measured >= asset_len as u64, "expected stored image asset size >= {asset_len}, got {measured}");
}

#[test]
fn archive_open_normalize_prunes_dangling_axis_link_group_members_with_warning() {
    use crate::zip::ZipWriter;
    use curvebook_doc::{AxisLinkGroup, AxisSlot, SheetId, ValidationMode};

    let mut doc = ProjectDocument::new("Dangling Axis Link").unwrap();
    doc.axis_link_groups.push(AxisLinkGroup {
        id: String::from("grp-1"),
        name: String::from("Group 1"),
        axis_slot: AxisSlot::X,
        members: vec![SheetId::new("missing-graph")],
        manual_limits: None,
    });
    // Strict validation rejects dangling axis-link member; normalize mode prunes it with a warning.
    let mut warnings = Vec::new();
    let mut doc_copy = doc.clone();
    super::validate_project_document_with_mode(&mut doc_copy, ValidationMode::Normalize, &mut warnings).unwrap();
    assert!(doc_copy.axis_link_groups.is_empty());
    assert!(warnings.iter().any(|w| w.contains("axis_link_groups")), "expected warning, got {warnings:?}");

    // Streaming archive open (`open_project_bytes_with_warnings`, Normalize mode) also prunes cleanly.
    let base_bytes = super::save_project_bytes(&ProjectDocument::new("Dangling Axis Link").unwrap()).unwrap();
    let base_zip = crate::zip::ZipArchive::from_bytes(&base_bytes).unwrap();
    let doc_json = serde_json::to_vec(&doc).unwrap();
    let mut manifest_val: serde_json::Value = serde_json::from_slice(base_zip.get(MANIFEST_PATH).unwrap()).unwrap();
    manifest_val["document_crc32"] = serde_json::json!(crc32fast::hash(&doc_json));
    let mut zw = ZipWriter::with_limits(super::native_archive_zip_limits());
    zw.add_file(MANIFEST_PATH, serde_json::to_vec(&manifest_val).unwrap()).unwrap();
    zw.add_file(DOCUMENT_PATH, doc_json).unwrap();
    let bytes = zw.finish().unwrap();
    let (opened, open_warnings) = super::open_project_bytes_with_warnings(&bytes).unwrap();
    assert!(opened.axis_link_groups.is_empty());
    assert!(open_warnings.iter().any(|w| w.contains("axis_link_groups")), "expected open warning, got {open_warnings:?}");

    // Duplicate `axis_link_groups.id` must be rejected BEFORE dangling-member pruning on both paths.
    let mut dup_doc = doc.clone();
    dup_doc.axis_link_groups.push(AxisLinkGroup {
        id: String::from("grp-1"),
        name: String::from("Group 1 Duplicate"),
        axis_slot: AxisSlot::Y,
        members: vec![SheetId::new("missing-graph-2")],
        manual_limits: None,
    });
    let mut dup_warnings = Vec::new();
    let mut dup_copy = dup_doc.clone();
    assert!(
        super::validate_project_document_with_mode(&mut dup_copy, ValidationMode::Normalize, &mut dup_warnings).is_err(),
        "validate_project_document_with_mode(Normalize) must reject duplicate axis_link_groups.id even when members are dangling"
    );
    let dup_json = serde_json::to_vec(&dup_doc).unwrap();
    manifest_val["document_crc32"] = serde_json::json!(crc32fast::hash(&dup_json));
    let mut dup_zw = ZipWriter::with_limits(super::native_archive_zip_limits());
    dup_zw.add_file(MANIFEST_PATH, serde_json::to_vec(&manifest_val).unwrap()).unwrap();
    dup_zw.add_file(DOCUMENT_PATH, dup_json).unwrap();
    let dup_bytes = dup_zw.finish().unwrap();
    assert!(
        super::open_project_bytes_with_warnings(&dup_bytes).is_err(),
        "open_project_bytes_with_warnings must reject duplicate axis_link_groups.id even when members are dangling"
    );
}

#[test]
fn validate_archive_entry_limits_enforces_entry_count_and_byte_budgets() {
    use super::io::{ArchiveEntry, validate_archive_entry_limits};
    use crate::FormatError;
    use crate::zip::ZipLimits;
    use std::borrow::Cow;

    let limits = ZipLimits { max_entries: 2, max_entry_uncompressed_bytes: 8, max_total_uncompressed_bytes: 12 };
    let ok_entries = [
        ArchiveEntry { path: String::from("a.json"), bytes: Cow::Borrowed(b"123456"), crc32: None },
        ArchiveEntry { path: String::from("b.json"), bytes: Cow::Borrowed(b"123456"), crc32: None },
    ];
    validate_archive_entry_limits(&ok_entries, limits).expect("entries within limits must pass");

    let too_many = [
        ArchiveEntry { path: String::from("a.json"), bytes: Cow::Borrowed(b"1"), crc32: None },
        ArchiveEntry { path: String::from("b.json"), bytes: Cow::Borrowed(b"2"), crc32: None },
        ArchiveEntry { path: String::from("c.json"), bytes: Cow::Borrowed(b"3"), crc32: None },
    ];
    assert!(matches!(validate_archive_entry_limits(&too_many, limits), Err(FormatError::ZipBomb { .. })));

    let entry_too_large = [ArchiveEntry { path: String::from("big.json"), bytes: Cow::Borrowed(b"123456789"), crc32: None }];
    assert!(matches!(validate_archive_entry_limits(&entry_too_large, limits), Err(FormatError::ZipBomb { .. })));

    let total_too_large = [
        ArchiveEntry { path: String::from("a.json"), bytes: Cow::Borrowed(b"1234567"), crc32: None },
        ArchiveEntry { path: String::from("b.json"), bytes: Cow::Borrowed(b"1234567"), crc32: None },
    ];
    assert!(matches!(validate_archive_entry_limits(&total_too_large, limits), Err(FormatError::ZipBomb { .. })));
}

#[test]
fn ragged_linked_region_owned_cells_over_10k_and_100k_save_and_reopen() {
    use super::{open_project_bytes, save_project_bytes};
    use curvebook_doc::{
        CellCoord, ColumnDesignHint, ColumnTable, DataSheet, ImportFilterSpec, ImportLinkSpec, ImportPlacementSpec, LinkSource, LinkedDataRegion,
        MAX_LINKED_REGIONS_PER_SHEET, SheetCellRange, TableArchetype,
    };

    for rows in [3_400_usize, 34_000_usize] {
        let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 3, rows).unwrap();
        let mut owned = Vec::with_capacity(rows * 3 - 1);
        for r in 0..rows {
            let width = if r + 1 == rows { 2 } else { 3 };
            for c in 0..width {
                owned.push(CellCoord::new(r, c, 0));
            }
        }
        col.data_sets[0].cells[0][0] = curvebook_doc::Cell::number(1.0);
        let mut ds = DataSheet::new("d1", "Ragged Link", TableArchetype::Column(col)).unwrap();
        ds.linked_regions.push(LinkedDataRegion {
            id: String::from("link-1"),
            target_range: SheetCellRange::new(CellCoord::new(0, 0, 0), CellCoord::new(rows - 1, 2, 0)),
            owned_cells: Some(owned.clone()),
            spec: ImportLinkSpec { source: LinkSource::Clipboard, filter: ImportFilterSpec::default(), placement: ImportPlacementSpec::default() },
            provenance_summary: String::from("ragged csv"),
            source_digest: None,
            record_source_constants: false,
        });
        let mut doc = ProjectDocument::new("Ragged Link Project").unwrap();
        doc.add_data_sheet(ds).unwrap();

        let bytes = save_project_bytes(&doc).unwrap();
        let reopened = open_project_bytes(&bytes).unwrap();
        assert_eq!(reopened.data_sheets[0].linked_regions[0].owned_cells.as_ref().map(Vec::len), Some(owned.len()));
    }

    // Separate region-count limit still rejects > MAX_LINKED_REGIONS_PER_SHEET regions.
    let mut ds = test_col_sheet("d-many", "Too Many Regions", 1.0);
    for idx in 0..=MAX_LINKED_REGIONS_PER_SHEET {
        ds.linked_regions.push(LinkedDataRegion {
            id: format!("r-{idx}"),
            target_range: SheetCellRange::new(CellCoord::new(0, 0, 0), CellCoord::new(0, 0, 0)),
            owned_cells: None,
            spec: ImportLinkSpec { source: LinkSource::Clipboard, filter: ImportFilterSpec::default(), placement: ImportPlacementSpec::default() },
            provenance_summary: String::from("r"),
            source_digest: None,
            record_source_constants: false,
        });
    }
    assert!(ds.validate().is_err());
}

#[test]
fn schema_14_project_with_over_64_mib_checkpoints_migrates_and_opens() {
    use super::{DOCUMENT_PATH, MANIFEST_PATH, open_project_bytes, save_project_bytes};
    use crate::zip::ZipWriter;

    let mut base = ProjectDocument::new("Checkpoint Upgrade").unwrap();
    base.add_data_sheet(test_col_sheet("d1", "Data 1", 7.0)).unwrap();
    let mut base_v14 = serde_json::to_value(&base).unwrap();
    base_v14["schema_version"] = serde_json::json!(14);
    let compact_v14 = serde_json::to_string(&base_v14).unwrap();
    // Pad each schema-14 checkpoint snapshot to ~16 MiB so 5 checkpoints = ~80 MiB (> 64 MiB DOM cap, <= 128 MiB limit).
    let target_each: usize = 16 * 1024 * 1024;
    let pad = " ".repeat(target_each.saturating_sub(compact_v14.len()));
    let padded_v14 = format!("{compact_v14}{pad}");

    let mut doc = base.clone();
    for i in 0..5 {
        doc.checkpoints.push(curvebook_doc::NamedCheckpoint {
            id: format!("cp-{i}"),
            name: format!("Milestone {i}"),
            note: String::new(),
            created_utc: String::from("2026-04-01T00:00:00Z"),
            snapshot_json: padded_v14.clone(),
        });
    }

    let saved = save_project_bytes(&doc).unwrap();
    let zip = crate::zip::ZipArchive::from_bytes_with_limits(&saved, super::native_archive_zip_limits()).unwrap();
    let doc_text = String::from_utf8(zip.get(DOCUMENT_PATH).unwrap().to_vec()).unwrap();
    let v14_doc_bytes = doc_text.replacen("\"schema_version\":15", "\"schema_version\":14", 1).into_bytes();
    let mut manifest: serde_json::Value = serde_json::from_slice(zip.get(MANIFEST_PATH).unwrap()).unwrap();
    manifest["schema_version"] = serde_json::json!(14);
    manifest["document_crc32"] = serde_json::json!(crc32fast::hash(&v14_doc_bytes));

    let mut zw = ZipWriter::with_limits(super::native_archive_zip_limits());
    zw.add_file(MANIFEST_PATH, serde_json::to_vec(&manifest).unwrap()).unwrap();
    zw.add_file(DOCUMENT_PATH, v14_doc_bytes).unwrap();
    for (path, bytes) in zip.iter() {
        if path != MANIFEST_PATH && path != DOCUMENT_PATH {
            zw.add_file(path, bytes.to_vec()).unwrap();
        }
    }
    let v14_archive = zw.finish().unwrap();

    let reopened = open_project_bytes(&v14_archive).expect("schema-14 archive with >64 MiB checkpoints must open");
    assert_eq!(reopened.checkpoints.len(), 5);
    assert_eq!(reopened.schema_version, CURRENT_SCHEMA_VERSION);
}

#[test]
fn save_and_validate_limits_reject_manifest_exceeding_max_manifest_bytes() {
    use super::{FormatError, save_project_bytes, validate_archive_save_limits};
    use curvebook_doc::InfoSheet;

    // 500 info sheets × 4096-byte JSON-escaped titles (`\u0001` expands 6x -> ~24 KiB each) -> ~12 MiB > 4 MiB manifest.
    let mut doc = ProjectDocument::new("Oversized Manifest").unwrap();
    let escaped_title = "\u{0001}".repeat(curvebook_doc::MAX_TITLE_BYTES);
    for i in 0..curvebook_doc::MAX_SHEETS_PER_PROJECT {
        let info = InfoSheet::new_preseeded(format!("i{i}"), escaped_title.clone()).unwrap();
        doc.add_info_sheet(info).unwrap();
    }
    assert!(
        matches!(validate_archive_save_limits(&doc), Err(FormatError::ZipBomb { .. })),
        "validate_archive_save_limits must reject >4 MiB manifest.json"
    );
    assert!(matches!(save_project_bytes(&doc), Err(FormatError::ZipBomb { .. })), "save_project_bytes must reject >4 MiB manifest.json");
}

#[test]
fn open_archive_normalizes_and_prunes_dangling_layout_panel_settings() {
    use super::{open_project_bytes_with_warnings, open_project_json_bytes_with_warnings, save_project_bytes};
    use curvebook_doc::{GridPanelPlacement, LayoutSheet, LayoutSpec};

    let mut doc = ProjectDocument::new("Stale Panel Settings").unwrap();
    let mut spec = LayoutSpec::default();
    spec.keep_own_axis_label_panel_ids.push(String::from("panel-2"));
    spec.protrusion_grid.placements.push(GridPanelPlacement {
        item_id: String::from("panel-2"),
        row: 0,
        col: 1,
        row_span: 1,
        col_span: 1,
        tell_width: false,
        tell_height: false,
    });
    doc.add_layout_sheet(LayoutSheet::new("l1", "Layout 1", spec).unwrap()).unwrap();

    let saved = save_project_bytes(&doc).unwrap();
    let (reopened, warnings) = open_project_bytes_with_warnings(&saved).unwrap();
    assert!(reopened.layout_sheets[0].spec.keep_own_axis_label_panel_ids.is_empty());
    assert!(reopened.layout_sheets[0].spec.protrusion_grid.placements.is_empty());
    assert!(warnings.iter().any(|w| w.contains("layout `l1`") && w.contains("stale")), "warnings={warnings:?}");

    let json_bytes = serde_json::to_vec(&doc).unwrap();
    let (reopened_json, json_warnings) = open_project_json_bytes_with_warnings(&json_bytes).unwrap();
    assert!(reopened_json.layout_sheets[0].spec.keep_own_axis_label_panel_ids.is_empty());
    assert!(reopened_json.layout_sheets[0].spec.protrusion_grid.placements.is_empty());
    assert!(json_warnings.iter().any(|w| w.contains("layout `l1`") && w.contains("stale")), "warnings={json_warnings:?}");
}
