use std::collections::BTreeSet;
use std::fs;

use crate::common::{
    RawZipEntry, TempDirGuard, build_raw_zip, build_zip_entries, encode_rgba_png, pzfx_tables, sample_checkpoint_project, sample_column_project,
};
use curvebook_doc::{Cell, CellCoord, TableArchetype};
use curvebook_format::prism::MAX_PROJECT_CELLS;
use curvebook_format::pzfx::MAX_IMPORT_CELLS;
use curvebook_format::{
    ArchiveKind, ArchiveManifest, FormatError, MAX_ARCHIVE_ENTRY_BYTES, MAX_ARCHIVE_FILE_BYTES, MAX_ARCHIVE_UNCOMPRESSED_BYTES, MAX_ZIP_ENTRIES,
    MAX_ZIP_ENTRY_BYTES, ZipArchive, import_prism_bytes, import_pzfx_str, is_unpacked_project_dir, native_archive_zip_limits, open_project_bytes,
    open_project_file, open_project_unpacked_dir, save_project_bytes, save_project_file, save_project_unpacked_dir, save_template_bytes,
};
use serde_json::json;

#[test]
fn zip_and_unpacked_dir_preserve_exclusion_notes_and_checkpoints() {
    let doc = sample_checkpoint_project();

    let zip_bytes = save_project_bytes(&doc).unwrap();
    let decoded_zip = open_project_bytes(&zip_bytes).unwrap();
    assert_eq!(decoded_zip, doc);
    assert_eq!(decoded_zip.data_sheets[0].exclusion_note(CellCoord::new(1, 0, 1)).unwrap().reason_tag, "pipetting_error");
    assert_eq!(
        (decoded_zip.data_sheets[0].exclusion_notes.len(), decoded_zip.checkpoints.len(), decoded_zip.checkpoints[0].id.as_str()),
        (1, 1, "cp-baseline")
    );

    let root = TempDirGuard::new("roundtrip").unwrap();
    let proj_dir = root.child("assay.curvebook.d");
    assert!(!is_unpacked_project_dir(&proj_dir));
    save_project_unpacked_dir(&doc, &proj_dir).unwrap();
    assert!(is_unpacked_project_dir(&proj_dir));

    let decoded_dir = open_project_unpacked_dir(&proj_dir).unwrap();
    assert_eq!(decoded_dir, doc);
    assert_eq!(decoded_dir.data_sheets[1].exclusion_note(CellCoord::new(0, 1, 0)).unwrap().reason_tag, "hemolyzed");
    assert_eq!(decoded_dir.checkpoints, doc.checkpoints);

    let zip_file = root.child("assay.curvebook");
    fs::write(&zip_file, &zip_bytes).unwrap();
    let empty_dir = root.child("empty.curvebook.d");
    fs::create_dir_all(&empty_dir).unwrap();
    assert!(!is_unpacked_project_dir(&zip_file) && !is_unpacked_project_dir(&empty_dir));

    let tpl_dir = root.child("assay.cbtemplate.d");
    save_project_unpacked_dir(&doc, &tpl_dir).unwrap();
    assert!(!save_template_bytes(&doc).unwrap().is_empty());
    let mut tpl_manifest: ArchiveManifest = serde_json::from_slice(&fs::read(tpl_dir.join("manifest.json")).unwrap()).unwrap();
    tpl_manifest.kind = ArchiveKind::Template;
    fs::write(tpl_dir.join("manifest.json"), serde_json::to_vec_pretty(&tpl_manifest).unwrap()).unwrap();
    assert!(!is_unpacked_project_dir(&tpl_dir));
    assert!(matches!(open_project_unpacked_dir(&tpl_dir), Err(FormatError::InvalidArchiveKind { expected: "project", found: "template" })));
}

#[test]
fn unpacked_dir_is_deterministic_git_friendly_and_preserves_repo_files() {
    let mut doc = sample_checkpoint_project();
    let root = TempDirGuard::new("git-diff").unwrap();
    let proj_dir = root.child("study.curvebook.d");

    save_project_unpacked_dir(&doc, &proj_dir).unwrap();
    fs::create_dir_all(proj_dir.join(".git")).unwrap();
    fs::write(proj_dir.join(".git/HEAD"), b"ref: refs/heads/main\n").unwrap();
    fs::write(proj_dir.join(".gitignore"), b"*.tmp\n").unwrap();
    fs::write(proj_dir.join("README.md"), b"# Study Repository\n").unwrap();

    let manifest_v1 = fs::read_to_string(proj_dir.join("manifest.json")).unwrap();
    let document_v1 = fs::read_to_string(proj_dir.join("document.json")).unwrap();
    let sheet1_v1 = fs::read_to_string(proj_dir.join("sheets/data-xy.csv")).unwrap();
    let sheet2_v1 = fs::read_to_string(proj_dir.join("sheets/data-col.csv")).unwrap();
    assert!(
        manifest_v1.contains("\n  \"format\": \"curvebook-archive\"")
            && document_v1.contains("\n  \"schema_version\":")
            && !document_v1.contains('\t')
            && sheet2_v1.contains("Vehicle")
    );

    save_project_unpacked_dir(&doc, &proj_dir).unwrap();
    assert_eq!(fs::read_to_string(proj_dir.join("manifest.json")).unwrap(), manifest_v1);
    assert_eq!(fs::read_to_string(proj_dir.join("document.json")).unwrap(), document_v1);
    assert_eq!(fs::read_to_string(proj_dir.join("sheets/data-xy.csv")).unwrap(), sheet1_v1);
    assert_eq!(fs::read_to_string(proj_dir.join("sheets/data-col.csv")).unwrap(), sheet2_v1);

    if let TableArchetype::Xy(ref mut xy) = doc.data_sheets[0].archetype {
        xy.data_sets[0].cells[2][1] = Cell::number(91.25);
    }
    save_project_unpacked_dir(&doc, &proj_dir).unwrap();
    assert_eq!(fs::read_to_string(proj_dir.join("sheets/data-col.csv")).unwrap(), sheet2_v1);
    assert_ne!(fs::read_to_string(proj_dir.join("sheets/data-xy.csv")).unwrap(), sheet1_v1);
    assert_eq!(fs::read(proj_dir.join(".git/HEAD")).unwrap(), b"ref: refs/heads/main\n");
    assert_eq!(fs::read(proj_dir.join(".gitignore")).unwrap(), b"*.tmp\n");
    assert_eq!(fs::read(proj_dir.join("README.md")).unwrap(), b"# Study Repository\n");

    let document_v2 = fs::read_to_string(proj_dir.join("document.json")).unwrap();
    let (lines1, lines2): (Vec<_>, Vec<_>) = (document_v1.lines().collect(), document_v2.lines().collect());
    assert_eq!(lines1.len(), lines2.len());
    assert_eq!(lines1.iter().zip(&lines2).filter(|(a, b)| a != b).count(), 1);
}

#[test]
fn unpacked_dir_prunes_stale_sheet_files_on_resave() {
    let mut doc = sample_checkpoint_project();
    let root = TempDirGuard::new("prune").unwrap();
    let proj_dir = root.child("prune.curvebook.d");

    save_project_unpacked_dir(&doc, &proj_dir).unwrap();
    fs::write(proj_dir.join("README.md"), b"keep me").unwrap();
    assert!(proj_dir.join("sheets/data-xy.csv").is_file() && proj_dir.join("sheets/data-col.csv").is_file());

    doc.data_sheets.retain(|ds| ds.id.as_str() != "data-col");
    save_project_unpacked_dir(&doc, &proj_dir).unwrap();
    assert!(proj_dir.join("sheets/data-xy.csv").is_file() && !proj_dir.join("sheets/data-col.csv").exists());
    assert_eq!(open_project_unpacked_dir(&proj_dir).unwrap(), doc);

    doc.result_sheets.clear();
    doc.graph_sheets.clear();
    doc.layout_sheets.clear();
    doc.data_sheets.clear();
    doc.active_sheet_id = None;
    doc.family_anchor_sheet_id = None;
    save_project_unpacked_dir(&doc, &proj_dir).unwrap();
    assert!(!proj_dir.join("sheets/data-xy.csv").exists() && !proj_dir.join("sheets").exists());
    assert_eq!(
        (fs::read(proj_dir.join("README.md")).unwrap().as_slice(), open_project_unpacked_dir(&proj_dir).unwrap()),
        (b"keep me".as_slice(), doc)
    );
}

#[test]
fn unpacked_dir_rejects_traversal_tampering_and_corrupt_entries() {
    let doc = sample_checkpoint_project();
    let root = TempDirGuard::new("security").unwrap();
    let proj_dir = root.child("sec.curvebook.d");
    save_project_unpacked_dir(&doc, &proj_dir).unwrap();

    let orig_manifest_bytes = fs::read(proj_dir.join("manifest.json")).unwrap();
    let orig_manifest: ArchiveManifest = serde_json::from_slice(&orig_manifest_bytes).unwrap();
    for bad_rel in ["../outside.csv", "/etc/passwd", "sheets\\data-xy.csv", "C:/evil.csv", ""] {
        let mut tampered = orig_manifest.clone();
        tampered.sheets[0].csv_path = Some(String::from(bad_rel));
        fs::write(proj_dir.join("manifest.json"), serde_json::to_vec_pretty(&tampered).unwrap()).unwrap();
        assert!(!is_unpacked_project_dir(&proj_dir));
        assert!(matches!(open_project_unpacked_dir(&proj_dir), Err(FormatError::UnsafePath { .. })), "{bad_rel:?}");
    }
    fs::write(proj_dir.join("manifest.json"), &orig_manifest_bytes).unwrap();

    let orig_csv = fs::read(proj_dir.join("sheets/data-xy.csv")).unwrap();
    fs::write(proj_dir.join("sheets/data-xy.csv"), b"tampered,csv\n").unwrap();
    assert!(matches!(open_project_unpacked_dir(&proj_dir), Err(FormatError::CorruptCrc { .. })));

    fs::remove_file(proj_dir.join("sheets/data-xy.csv")).unwrap();
    assert!(matches!(open_project_unpacked_dir(&proj_dir), Err(FormatError::MissingArchiveEntry { .. })));
    fs::write(proj_dir.join("sheets/data-xy.csv"), &orig_csv).unwrap();

    fs::write(proj_dir.join("manifest.json"), [0xff_u8, 0xfe, 0x00]).unwrap();
    assert!(matches!(open_project_unpacked_dir(&proj_dir), Err(FormatError::InvalidZip { .. })));

    // Malicious .curvebook.tx/COMMITTING listing arbitrary non-stage paths must fail without deleting user/.git files,
    // and valid stage names must not be cleaned up before snapshot validation succeeds.
    let tx_root = root.child("tx_sec.curvebook.d");
    let tx_doc = sample_column_project("Unpacked Security");
    save_project_unpacked_dir(&tx_doc, &tx_root).unwrap();
    fs::create_dir_all(tx_root.join(".git")).unwrap();
    fs::write(tx_root.join(".git/config"), b"[core]\n").unwrap();
    fs::write(tx_root.join("README.md"), b"# Notes\n").unwrap();
    fs::write(tx_root.join("analysis.py"), b"print(1)\n").unwrap();
    let tx_dir = tx_root.join(".curvebook.tx");
    fs::create_dir_all(&tx_dir).unwrap();
    fs::write(
        tx_dir.join("COMMITTING"),
        serde_json::to_vec(&json!({
            "format": "curvebook-unpacked-tx", "version": 1,
            "stage_paths": [".git/config", "README.md", "analysis.py"], "prior_csv_paths": [], "new_csv_paths": []
        }))
        .unwrap(),
    )
    .unwrap();
    assert!(matches!(save_project_unpacked_dir(&tx_doc, &tx_root), Err(FormatError::UnsafePath { .. })));
    assert!(tx_root.join(".git/config").exists() && tx_root.join("README.md").exists() && tx_root.join("analysis.py").exists());

    let dummy_stage = tx_root.join(".document.json.stage.1234.9");
    fs::write(&dummy_stage, b"staged").unwrap();
    fs::write(
        tx_dir.join("COMMITTING"),
        serde_json::to_vec(&json!({
            "format": "curvebook-unpacked-tx", "version": 1,
            "stage_paths": [".document.json.stage.1234.9"], "prior_csv_paths": [], "new_csv_paths": []
        }))
        .unwrap(),
    )
    .unwrap();
    assert!(matches!(save_project_unpacked_dir(&tx_doc, &tx_root), Err(FormatError::MissingArchiveEntry { .. })));
    assert!(dummy_stage.exists());
}

#[cfg(unix)]
#[test]
fn unpacked_dir_rejects_symlinks_escaping_root_and_dangling_symlinks() {
    use std::os::unix::fs::symlink;

    let doc = sample_checkpoint_project();
    let root = TempDirGuard::new("symlinks").unwrap();
    let outside_dir = root.child("outside");
    fs::create_dir_all(&outside_dir).unwrap();
    let outside_file = outside_dir.join("secret.csv");
    fs::write(&outside_file, b"top,secret\n").unwrap();

    let cases = [
        ("proj_a.curvebook.d", "sheets/data-xy.csv", false, outside_file.clone(), false),
        ("proj_b.curvebook.d", "sheets", true, outside_dir.clone(), false),
        ("proj_c.curvebook.d", "document.json", false, outside_file.clone(), true),
        ("proj_d.curvebook.d", "sheets/data-xy.csv", false, outside_dir.join("does_not_exist.csv"), false),
    ];
    for (dir_name, rel, is_dir, target, check_is_unpacked_false) in cases {
        let proj = root.child(dir_name);
        save_project_unpacked_dir(&doc, &proj).unwrap();
        if is_dir {
            fs::remove_dir_all(proj.join(rel)).unwrap();
        } else {
            fs::remove_file(proj.join(rel)).unwrap();
        }
        symlink(&target, proj.join(rel)).unwrap();
        if check_is_unpacked_false {
            assert!(!is_unpacked_project_dir(&proj), "{dir_name}");
        }
        assert!(matches!(open_project_unpacked_dir(&proj), Err(FormatError::UnsafePath { .. })), "{dir_name}: open");
        assert!(matches!(save_project_unpacked_dir(&doc, &proj), Err(FormatError::UnsafePath { .. })), "{dir_name}: save");
    }
    assert_eq!(fs::read(&outside_file).unwrap(), b"top,secret\n");
    let remaining: BTreeSet<String> = fs::read_dir(&outside_dir).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
    assert_eq!(remaining, BTreeSet::from([String::from("secret.csv")]));
}

fn build_large_table_xml(id: &str, attrs: &str, x_subcols: usize, rows: usize, y_prefix: &str, y_cols: usize) -> String {
    let mut xml = format!("<Table ID=\"{id}\" {attrs}><XColumn>");
    let sub_body: String = (0..rows).map(|r| format!("<d>{}</d>", r + 1)).collect();
    for _ in 0..x_subcols {
        xml.push_str("<Subcolumn>");
        xml.push_str(&sub_body);
        xml.push_str("</Subcolumn>");
    }
    xml.push_str("</XColumn>");
    for c in 0..y_cols {
        xml.push_str(&format!("<YColumn><Title>{y_prefix}{c}</Title></YColumn>"));
    }
    xml.push_str("</Table>");
    xml
}

#[test]
fn pzfx_multi_table_cell_budget_enforcement() {
    let t1 = build_large_table_xml("t1", "TableType=\"XY\" YFormat=\"replicates\" Replicates=\"50\"", 1, 2_500, "Y", 48);
    let t2 = build_large_table_xml("t2", "TableType=\"XY\" YFormat=\"replicates\" Replicates=\"50\"", 1, 2_500, "Y", 48);
    let s1 = build_large_table_xml("s1", "TableType=\"Survival\"", 1, 16_000, "Cohort", 250);
    let xerr = build_large_table_xml("xerr1", "TableType=\"XY\" XFormat=\"err\" YFormat=\"replicates\" Replicates=\"50\"", 3, 2_500, "Y", 48);

    for (label, table, expected_slots) in [("xy", &t1, 6_002_500), ("survival", &s1, 16_000 * 251), ("xerr", &xerr, 6_007_500)] {
        let slots = import_pzfx_str(&pzfx_tables(table)).unwrap().document.data_sheets[0].archetype.allocated_cell_slots();
        assert_eq!(slots, expected_slots, "{label}");
        assert!(slots <= MAX_IMPORT_CELLS);
    }

    for (label, second) in [("xy+xy", &t2), ("xy+survival", &s1), ("xy+xerr", &xerr)] {
        let err = import_pzfx_str(&pzfx_tables(&format!("{t1}{second}"))).unwrap_err();
        assert!(
            matches!(err, FormatError::XmlLimitExceeded { ref reason, .. } if reason.contains("budget") || reason.contains("cap")),
            "{label}: {err:?}"
        );
    }
}

#[test]
fn prism_multi_entry_cumulative_project_cell_budget_enforcement() {
    assert_eq!(MAX_PROJECT_CELLS, MAX_IMPORT_CELLS);

    let xy_csv = format!("X{}\n{}", ",Y".repeat(2_400), "0\n".repeat(2_500));
    let col_csv = format!("C0{}\n{}", ",C".repeat(999), "1\n".repeat(2_500));
    let make_manifest = |paths: &[&str]| -> Vec<u8> {
        let sheets: Vec<String> =
            paths.iter().map(|p| format!("{{\"csv_path\":\"{p}\",\"kind\":\"xy\",\"subcolumn_mode\":\"replicates\",\"replicates\":50}}")).collect();
        format!("{{\"title\":\"Budget Test\",\"sheets\":[{}]}}", sheets.join(",")).into_bytes()
    };

    // Single XY CSV (6,002,500 <= MAX_PROJECT_CELLS) succeeds.
    let single_zip = build_zip_entries(&[("manifest.json", &make_manifest(&["tables/t1.csv"])), ("tables/t1.csv", xy_csv.as_bytes())]);
    assert_eq!(import_prism_bytes(&single_zip).unwrap().document.data_sheets[0].archetype.allocated_cell_slots(), 6_002_500);

    // Two XY CSVs (12,005,000) & Five Column CSVs (12,500,000) exceed MAX_PROJECT_CELLS.
    let two_xy = build_zip_entries(&[
        ("manifest.json", &make_manifest(&["tables/t1.csv", "tables/t2.csv"])),
        ("tables/t1.csv", xy_csv.as_bytes()),
        ("tables/t2.csv", xy_csv.as_bytes()),
    ]);
    assert!(matches!(import_prism_bytes(&two_xy), Err(FormatError::CsvParse { ref reason, .. }) if reason.contains("budget")));

    let five_col = build_zip_entries(&[
        ("tables/col_1.csv", col_csv.as_bytes()),
        ("tables/col_2.csv", col_csv.as_bytes()),
        ("tables/col_3.csv", col_csv.as_bytes()),
        ("tables/col_4.csv", col_csv.as_bytes()),
        ("tables/col_5.csv", col_csv.as_bytes()),
    ]);
    assert!(matches!(import_prism_bytes(&five_col), Err(FormatError::CsvParse { ref reason, .. }) if reason.contains("budget")));

    // Combined CSV (6,002,500) + embedded .pzfx Survival (4,016,000) > MAX_PROJECT_CELLS.
    let surv_xml = pzfx_tables(&build_large_table_xml("s1", "TableType=\"Survival\"", 1, 16_000, "Cohort", 250));
    let mixed_over = build_zip_entries(&[
        ("manifest.json", &make_manifest(&["tables/t1.csv"])),
        ("tables/t1.csv", xy_csv.as_bytes()),
        ("embedded/extra.pzfx", surv_xml.as_bytes()),
    ]);
    assert!(
        matches!(import_prism_bytes(&mixed_over), Err(FormatError::XmlLimitExceeded { ref reason, .. }) if reason.contains("budget") || reason.contains("cap"))
    );

    // Combined CSV (6,002,500) + small embedded .pzfx (2 cells) succeeds.
    let small_pzfx = pzfx_tables("<Table ID=\"p1\" TableType=\"Column\"><Column><Subcolumn><d>1</d><d>2</d></Subcolumn></Column></Table>");
    let mixed_ok = build_zip_entries(&[
        ("manifest.json", &make_manifest(&["tables/t1.csv"])),
        ("tables/t1.csv", xy_csv.as_bytes()),
        ("embedded/small.pzfx", small_pzfx.as_bytes()),
    ]);
    assert_eq!(import_prism_bytes(&mixed_ok).unwrap().document.data_sheets.len(), 2);
}

#[test]
fn issue_80_large_imported_projects_compact_save_and_reopen() {
    // Reproduce the corpus failure shape: a modest tabular import (~700k cells) whose 2-space
    // pretty-printed `document.json` (~81 MiB) exceeds generic `MAX_ZIP_ENTRY_BYTES` (64 MiB),
    // while its compact schema-v9 `document.json` (~24 MiB) saves and reopens cleanly in both
    // `.curvebook` and `.curvebook.d/`.
    let pzfx_table = build_large_table_xml("t_big", "TableType=\"XY\" YFormat=\"replicates\" Replicates=\"50\"", 1, 1_400, "Y", 10);
    let pzfx_rep = import_pzfx_str(&pzfx_tables(&pzfx_table)).unwrap();
    assert_eq!(pzfx_rep.document.data_sheets[0].archetype.allocated_cell_slots(), 701_400);

    let saved_pzfx = save_project_bytes(&pzfx_rep.document).unwrap();
    // Determinism check: saving twice yields identical bytes.
    assert_eq!(saved_pzfx, save_project_bytes(&pzfx_rep.document).unwrap());
    let zip = ZipArchive::from_bytes_with_limits(&saved_pzfx, native_archive_zip_limits()).unwrap();
    let doc_bytes = zip.get("document.json").unwrap();
    // Compact fallback triggers because 701,400 cells exceed 64 MiB when pretty-printed.
    assert!(doc_bytes.starts_with(b"{\"schema_version\":"));
    assert!((doc_bytes.len() as u64) < MAX_ZIP_ENTRY_BYTES);
    assert_eq!(open_project_bytes(&saved_pzfx).unwrap(), pzfx_rep.document);

    // Matching `.prism` import with the same cell count saves, reopens, and overwrites cleanly.
    let archive_csv = format!("X{}\n{}", ",Y".repeat(500), "0\n".repeat(1_400));
    let archive_manifest =
        br#"{"title":"Large Archive","sheets":[{"csv_path":"tables/t1.csv","kind":"xy","subcolumn_mode":"replicates","replicates":50}]}"#;
    let archive_zip = build_zip_entries(&[("manifest.json", archive_manifest), ("tables/t1.csv", archive_csv.as_bytes())]);
    let archive_rep = import_prism_bytes(&archive_zip).unwrap();
    let saved_archive = save_project_bytes(&archive_rep.document).unwrap();
    assert_eq!(open_project_bytes(&saved_archive).unwrap(), archive_rep.document);

    let root = TempDirGuard::new("issue80-compact").unwrap();
    let dir_path = root.child("large.curvebook.d");
    save_project_unpacked_dir(&archive_rep.document, &dir_path).unwrap();
    assert!(is_unpacked_project_dir(&dir_path));
    assert_eq!(open_project_unpacked_dir(&dir_path).unwrap(), archive_rep.document);
}

#[test]
fn issue_80_project_at_import_limit_saves_and_reopens_and_over_limit_refused_up_front() {
    let limits = native_archive_zip_limits();
    assert_eq!(limits.max_entries, MAX_ZIP_ENTRIES);
    assert_eq!(limits.max_entry_uncompressed_bytes, MAX_ARCHIVE_ENTRY_BYTES);
    assert_eq!(limits.max_total_uncompressed_bytes, MAX_ARCHIVE_UNCOMPRESSED_BYTES);

    // 1. Project with > 64 MiB compact `document.json` (~96 MiB, well above generic
    //    MAX_ZIP_ENTRY_BYTES = 64 MiB and matching the largest corpus `.prism` compact size,
    //    yet within `.prism`'s 128 MiB lazy read budget and native 256 MiB archive cap)
    //    imports, saves as `.curvebook` and `.curvebook.d/`, overwrites on re-save, and reopens.
    let constant_value = "v".repeat(39_000);
    let make_info_json = |id: &str, count: usize| -> Vec<u8> {
        let entries: Vec<String> = (0..count).map(|i| format!("{{\"name\":\"k{i:05}\",\"value\":\"{constant_value}\"}}")).collect();
        format!("{{\"id\":\"{id}\",\"title\":\"Info {id}\",\"constants\":[{}]}}", entries.join(",")).into_bytes()
    };
    let info_a = make_info_json("info-a", 1_250); // ~49 MB JSON (< 64 MiB per .prism entry, within MAX_INFO_CONSTANTS)
    let info_b = make_info_json("info-b", 1_250); // ~49 MB JSON (< 64 MiB per .prism entry; total ~98 MB < 128 MiB read budget)
    let at_limit_archive =
        build_zip_entries(&[("manifest.json", br#"{"title":"Near Limit Study"}"#), ("info/a.json", &info_a), ("info/b.json", &info_b)]);
    let imported = import_prism_bytes(&at_limit_archive).unwrap();
    assert_eq!(imported.document.info_sheets.len(), 2);

    let saved_zip = save_project_bytes(&imported.document).unwrap();
    assert!(saved_zip.len() <= MAX_ARCHIVE_FILE_BYTES);
    let inspected = ZipArchive::from_bytes_with_limits(&saved_zip, limits).unwrap();
    let compact_len = inspected.get("document.json").unwrap().len() as u64;
    assert!(compact_len > MAX_ZIP_ENTRY_BYTES && compact_len <= MAX_ARCHIVE_ENTRY_BYTES, "compact_len={compact_len}");
    assert_eq!(open_project_bytes(&saved_zip).unwrap(), imported.document);

    // Disk save, reopen, and overwrite (exercising ensure_existing_archive_not_newer & unpacked
    // forward-overwrite guards on a > 64 MiB compact `document.json`).
    let root = TempDirGuard::new("issue80-limit").unwrap();
    let archive_path = root.child("near_limit.curvebook");
    save_project_file(&archive_path, &imported.document).unwrap();
    save_project_file(&archive_path, &imported.document).unwrap();
    assert_eq!(open_project_file(&archive_path).unwrap(), imported.document);

    let dir_path = root.child("near_limit.curvebook.d");
    save_project_unpacked_dir(&imported.document, &dir_path).unwrap();
    assert!(is_unpacked_project_dir(&dir_path));
    save_project_unpacked_dir(&imported.document, &dir_path).unwrap();
    assert_eq!(open_project_unpacked_dir(&dir_path).unwrap(), imported.document);
    drop((imported, saved_zip, inspected, info_a, info_b, at_limit_archive));

    // 1b. `.pzfx` project right near the native 256 MiB archive limit (~240 MiB total uncompressed,
    //     ~234 MiB compact `document.json` > MAX_ARCHIVE_FILE_BYTES = 128 MiB) imports, saves,
    //     overwrites in both `.curvebook` and `.curvebook.d/` (verifying unpacked overwrite above
    //     128 MiB), and reopens cleanly.
    let near_256m_pzfx = build_large_table_xml("t_near_limit", "TableType=\"XY\" YFormat=\"replicates\" Replicates=\"50\"", 1, 2_500, "Y", 56);
    let near_256m = import_pzfx_str(&pzfx_tables(&near_256m_pzfx)).unwrap();
    let near_256m_zip = save_project_bytes(&near_256m.document).unwrap();
    assert!(near_256m_zip.len() <= MAX_ARCHIVE_FILE_BYTES);
    let near_256m_inspected = ZipArchive::from_bytes_with_limits(&near_256m_zip, limits).unwrap();
    let near_256m_doc_len = near_256m_inspected.get("document.json").unwrap().len() as u64;
    assert!(
        near_256m_doc_len > MAX_ARCHIVE_FILE_BYTES as u64 && near_256m_doc_len <= MAX_ARCHIVE_ENTRY_BYTES,
        "near_256m_doc_len={near_256m_doc_len}"
    );
    assert_eq!(open_project_bytes(&near_256m_zip).unwrap(), near_256m.document);

    let near_256m_dir = root.child("near_256m.curvebook.d");
    save_project_unpacked_dir(&near_256m.document, &near_256m_dir).unwrap();
    save_project_unpacked_dir(&near_256m.document, &near_256m_dir).unwrap();
    assert_eq!(open_project_unpacked_dir(&near_256m_dir).unwrap(), near_256m.document);
    drop((near_256m, near_256m_zip, near_256m_inspected));

    // 2. Project exceeding the native 256 MiB compact `document.json` archive cap while still
    //    under MAX_IMPORT_CELLS (10M cells): 2,500 rows * 62 Y-cols * 50 replicates = 7,752,500
    //    cells (~271 MB compact JSON > 256 MiB) is refused UP FRONT at `.pzfx` AND `.prism` import
    //    with the same FormatError::ZipBomb as save/reopen.
    let over_pzfx = build_large_table_xml("t_over", "TableType=\"XY\" YFormat=\"replicates\" Replicates=\"50\"", 1, 2_500, "Y", 62);
    let pzfx_err = import_pzfx_str(&pzfx_tables(&over_pzfx)).unwrap_err();
    assert!(matches!(pzfx_err, FormatError::ZipBomb { .. }), "expected ZipBomb on over-archive-cap .pzfx import, got {pzfx_err:?}");

    let over_csv = format!("X{}\n{}", ",Y".repeat(3_100), "0\n".repeat(2_500));
    let over_manifest =
        br#"{"title":"Over Archive Cap","sheets":[{"csv_path":"tables/over.csv","kind":"xy","subcolumn_mode":"replicates","replicates":50}]}"#;
    let over_archive = build_zip_entries(&[("manifest.json", over_manifest), ("tables/over.csv", over_csv.as_bytes())]);
    let archive_err = import_prism_bytes(&over_archive).unwrap_err();
    assert!(matches!(archive_err, FormatError::ZipBomb { .. }), "expected ZipBomb on over-archive-cap .prism import, got {archive_err:?}");

    // 3. Compressed archive byte caps (native MAX_ARCHIVE_FILE_BYTES = 128 MiB; external `.prism`
    //    MAX_EXTERNAL_ARCHIVE_FILE_BYTES = 256 MiB) are enforced consistently on in-memory paths.
    let oversized_native = vec![0_u8; MAX_ARCHIVE_FILE_BYTES + 1];
    assert!(matches!(
        open_project_bytes(&oversized_native),
        Err(FormatError::FileTooLarge { limit_bytes, .. }) if limit_bytes == MAX_ARCHIVE_FILE_BYTES
    ));
    drop(oversized_native);
    let oversized_external = vec![0_u8; curvebook_format::MAX_EXTERNAL_ARCHIVE_FILE_BYTES + 1];
    assert!(matches!(
        import_prism_bytes(&oversized_external),
        Err(FormatError::FileTooLarge { limit_bytes, .. }) if limit_bytes == curvebook_format::MAX_EXTERNAL_ARCHIVE_FILE_BYTES
    ));
}

#[test]
fn save_project_allows_damaged_targets_and_blocks_newer_schema() {
    // CB-186: ensure_existing_archive_not_newer / save_project_file must allow overwriting
    // truncated archives, renamed non-ZIP files, and empty files, while still blocking a proven
    // newer schema version.
    let root = TempDirGuard::new("cb186-damaged-target").unwrap();
    let doc = curvebook_doc::ProjectDocument::new("Rebuilt Project").unwrap();

    // 1. Truncated `.curvebook` archive.
    let valid_bytes = save_project_bytes(&doc).unwrap();
    let truncated_path = root.child("truncated.curvebook");
    std::fs::write(&truncated_path, &valid_bytes[..valid_bytes.len() / 2]).unwrap();
    save_project_file(&truncated_path, &doc).expect("overwriting truncated .curvebook must succeed");
    assert_eq!(open_project_file(&truncated_path).unwrap().title, "Rebuilt Project");

    // 2. CSV renamed to `.curvebook`.
    let csv_renamed_path = root.child("csv_renamed.curvebook");
    std::fs::write(&csv_renamed_path, b"X,Y\n1,2\n").unwrap();
    save_project_file(&csv_renamed_path, &doc).expect("overwriting renamed CSV must succeed");
    assert_eq!(open_project_file(&csv_renamed_path).unwrap().title, "Rebuilt Project");

    // 3. Empty file.
    let empty_path = root.child("empty.curvebook");
    std::fs::write(&empty_path, b"").unwrap();
    save_project_file(&empty_path, &doc).expect("overwriting empty file must succeed");
    assert_eq!(open_project_file(&empty_path).unwrap().title, "Rebuilt Project");

    // 4. Archive from a newer release must still be refused.
    let future_manifest =
        format!(r#"{{"format":"curvebook","schema_version":{},"kind":"project","sheets":[]}}"#, curvebook_doc::CURRENT_SCHEMA_VERSION + 10);
    let future_zip = build_zip_entries(&[("manifest.json", future_manifest.as_bytes()), ("document.json", b"{}")]);
    let future_path = root.child("future.curvebook");
    std::fs::write(&future_path, &future_zip).unwrap();
    let err = save_project_file(&future_path, &doc).unwrap_err();
    assert!(matches!(err, FormatError::UnsupportedSchemaVersion { .. }), "newer release must be refused, got {err:?}");
}

#[test]
fn open_project_json_enforces_archive_memory_budget() {
    // CB-185: standalone .json projects must enforce the same bounded streaming/DOM budget as archives.
    // 1. Current schema with a huge hostile numeric array inside `data_sheets`.
    let mut hostile_current = String::with_capacity(4 * 1024 * 1024);
    let _ = std::fmt::Write::write_fmt(
        &mut hostile_current,
        format_args!(r#"{{"schema_version":{},"title":"Hostile","data_sheets":[0"#, curvebook_doc::CURRENT_SCHEMA_VERSION),
    );
    for _ in 0..1_500_000_usize {
        hostile_current.push_str(",0");
    }
    hostile_current.push_str(r#"],"info_sheets":[],"result_sheets":[],"graph_sheets":[],"layout_sheets":[]}"#);
    let err_current = curvebook_format::archive::open_project_json_bytes_with_warnings(hostile_current.as_bytes()).unwrap_err();
    assert!(matches!(err_current, FormatError::Json(_)), "hostile current-schema JSON must fail within budget, got {err_current:?}");

    // 2. Legacy schema with a huge hostile numeric array under an unknown key (stopped by JsonDomBudget).
    let mut hostile_legacy = String::with_capacity(4 * 1024 * 1024);
    hostile_legacy.push_str(
        r#"{"schema_version":8,"title":"HostileLegacy","data_sheets":[],"info_sheets":[],"result_sheets":[],"graph_sheets":[],"layout_sheets":[],"extra_blob":[0"#,
    );
    for _ in 0..1_500_000_usize {
        hostile_legacy.push_str(",0");
    }
    hostile_legacy.push_str("]}");
    let err_legacy = curvebook_format::archive::open_project_json_bytes_with_warnings(hostile_legacy.as_bytes()).unwrap_err();
    assert!(matches!(err_legacy, FormatError::Json(_)), "hostile legacy JSON must fail within JsonDomBudget, got {err_legacy:?}");
}

/// Build a spec-compliant PNG of approximately `target_bytes` by inserting a valid CRC-32 `tEXt`
/// ancillary chunk before `IEND` of a 1x1 RGBA PNG.
fn build_large_valid_png(target_bytes: usize, tag: u8) -> Vec<u8> {
    let base = encode_rgba_png(1, 1);
    assert!(base.len() >= 12);
    let iend_offset = base.len() - 12;
    let payload_len = target_bytes.saturating_sub(base.len() + 12 + 4);
    let mut chunk_data = Vec::with_capacity(4 + payload_len);
    chunk_data.extend_from_slice(b"pad\0");
    let fill = b'A'.wrapping_add(tag % 26);
    chunk_data.resize(4 + payload_len, fill);

    let mut crc_hasher = crc32fast::Hasher::new();
    crc_hasher.update(b"tEXt");
    crc_hasher.update(&chunk_data);
    let crc = crc_hasher.finalize();

    let mut out = Vec::with_capacity(base.len() + 12 + chunk_data.len());
    out.extend_from_slice(&base[..iend_offset]);
    out.extend_from_slice(&(chunk_data.len() as u32).to_be_bytes());
    out.extend_from_slice(b"tEXt");
    out.extend_from_slice(&chunk_data);
    out.extend_from_slice(&crc.to_be_bytes());
    out.extend_from_slice(&base[iend_offset..]);
    out
}

#[cfg(target_os = "linux")]
fn read_proc_self_status_kib(key: &str) -> Option<u64> {
    let status = fs::read_to_string("/proc/self/status").ok()?;
    for line in status.lines() {
        if let Some(rest) = line.strip_prefix(key) {
            let num = rest.split_whitespace().next()?;
            return num.parse::<u64>().ok();
        }
    }
    None
}

#[test]
fn native_archive_open_bytes_and_file_do_not_duplicate_large_image_assets() {
    const ASSET_COUNT: usize = 4;
    const PER_ASSET_BYTES: usize = 16 * 1024 * 1024;
    const TOTAL_ASSET_BYTES: u64 = (ASSET_COUNT * PER_ASSET_BYTES) as u64;
    // Both `open_project_bytes` (above the caller-owned input slice) and `open_project_file`
    // (total open peak with no compressed-file buffer retained in RAM) must hold only a single
    // copy of the decoded image assets (< 1.5x total payload, well below the old 2x-3x peak).
    // Peak-RSS sampling reads `/proc/self/status`, so the bound only applies on Linux.
    #[cfg(target_os = "linux")]
    const MAX_ALLOWED_PEAK_DELTA_BYTES: u64 = TOTAL_ASSET_BYTES * 3 / 2;

    if let Ok(mode) = std::env::var("CURVEBOOK_ZIPMEM_CHILD_MODE") {
        let archive_path = std::env::var("CURVEBOOK_ZIPMEM_ARCHIVE_PATH").expect("archive path env");
        match mode.as_str() {
            "bytes" => {
                let archive_bytes = fs::read(&archive_path).expect("read archive fixture");
                #[cfg(target_os = "linux")]
                let rss_before_kib = read_proc_self_status_kib("VmRSS:").expect("VmRSS");

                let doc = open_project_bytes(&archive_bytes).expect("open_project_bytes");
                assert_eq!(doc.image_assets.len(), ASSET_COUNT);
                let total_loaded: u64 = doc.image_assets.iter().map(|a| a.bytes.len() as u64).sum();
                assert!(total_loaded >= TOTAL_ASSET_BYTES - 4096);

                #[cfg(target_os = "linux")]
                {
                    let hwm_after_kib = read_proc_self_status_kib("VmHWM:").expect("VmHWM");
                    let delta_bytes = hwm_after_kib.saturating_sub(rss_before_kib) * 1024;
                    assert!(
                        delta_bytes < MAX_ALLOWED_PEAK_DELTA_BYTES,
                        "open_project_bytes peak RSS delta {delta_bytes} bytes exceeded single-ownership bound {MAX_ALLOWED_PEAK_DELTA_BYTES} bytes (rss_before={rss_before_kib} KiB, hwm_after={hwm_after_kib} KiB)"
                    );
                }
                drop(doc);
                drop(archive_bytes);
            }
            "file" => {
                #[cfg(target_os = "linux")]
                let rss_before_kib = read_proc_self_status_kib("VmRSS:").expect("VmRSS");

                let doc = open_project_file(std::path::Path::new(&archive_path)).expect("open_project_file");
                assert_eq!(doc.image_assets.len(), ASSET_COUNT);
                let total_loaded: u64 = doc.image_assets.iter().map(|a| a.bytes.len() as u64).sum();
                assert!(total_loaded >= TOTAL_ASSET_BYTES - 4096);

                #[cfg(target_os = "linux")]
                {
                    let hwm_after_kib = read_proc_self_status_kib("VmHWM:").expect("VmHWM");
                    let delta_bytes = hwm_after_kib.saturating_sub(rss_before_kib) * 1024;
                    assert!(
                        delta_bytes < MAX_ALLOWED_PEAK_DELTA_BYTES,
                        "open_project_file peak RSS delta {delta_bytes} bytes exceeded single-ownership bound {MAX_ALLOWED_PEAK_DELTA_BYTES} bytes (rss_before={rss_before_kib} KiB, hwm_after={hwm_after_kib} KiB)"
                    );
                }
                drop(doc);
            }
            other => panic!("unexpected child mode `{other}`"),
        }
        return;
    }

    let mut doc = sample_column_project("Large Image Assets");
    for idx in 0..ASSET_COUNT {
        let png = build_large_valid_png(PER_ASSET_BYTES, idx as u8);
        let asset = curvebook_format::ingest_image_asset(&png).expect("valid large PNG asset");
        doc.image_assets.push(asset);
    }

    let root = TempDirGuard::new("zipmem-single-ownership").unwrap();
    let archive_path = root.child("large_assets.curvebook");
    save_project_file(&archive_path, &doc).expect("save 64 MiB asset archive");
    drop(doc);

    let exe = std::env::current_exe().expect("current test executable");
    for mode in ["bytes", "file"] {
        let out = std::process::Command::new(&exe)
            .args(["--exact", "unpacked_and_pzfx_budget::native_archive_open_bytes_and_file_do_not_duplicate_large_image_assets", "--nocapture"])
            .env("CURVEBOOK_ZIPMEM_CHILD_MODE", mode)
            .env("CURVEBOOK_ZIPMEM_ARCHIVE_PATH", &archive_path)
            .output()
            .expect("spawn isolated RSS measurement child");
        assert!(
            out.status.success(),
            "isolated `{mode}` memory probe failed:\nstdout:\n{}\nstderr:\n{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
    }
}

#[test]
fn native_archive_open_bytes_and_file_reject_over_256mib_budget_before_hydration() {
    let doc = sample_column_project("Budget Guard");
    let doc_bytes = serde_json::to_vec(&doc).unwrap();
    let manifest_bytes = serde_json::to_vec(&json!({
        "format": "curvebook-archive",
        "schema_version": curvebook_doc::CURRENT_SCHEMA_VERSION,
        "kind": "Project",
        "title": doc.title,
        "document_crc32": crc32fast::hash(&doc_bytes),
        "sheets": [],
        "assets": []
    }))
    .unwrap();

    let root = TempDirGuard::new("zipmem-budget-256mib").unwrap();

    // 1. Central directory declares 5 * 60 MiB = 300 MiB > 256 MiB (`MAX_ARCHIVE_UNCOMPRESSED_BYTES`).
    //    Both byte-slice and file opens must reject up front in the central directory with `ZipBomb`.
    let declared_over_entries = vec![
        RawZipEntry::stored(b"manifest.json", &manifest_bytes),
        RawZipEntry::stored(b"document.json", &doc_bytes),
        RawZipEntry { declared_uncompressed: Some(60 * 1024 * 1024), ..RawZipEntry::stored(b"extra/a.bin", b"a") },
        RawZipEntry { declared_uncompressed: Some(60 * 1024 * 1024), ..RawZipEntry::stored(b"extra/b.bin", b"b") },
        RawZipEntry { declared_uncompressed: Some(60 * 1024 * 1024), ..RawZipEntry::stored(b"extra/c.bin", b"c") },
        RawZipEntry { declared_uncompressed: Some(60 * 1024 * 1024), ..RawZipEntry::stored(b"extra/d.bin", b"d") },
        RawZipEntry { declared_uncompressed: Some(60 * 1024 * 1024), ..RawZipEntry::stored(b"extra/e.bin", b"e") },
    ];
    let declared_zip = build_raw_zip(&declared_over_entries, b"");
    let declared_path = root.child("declared_over_256mib.curvebook");
    fs::write(&declared_path, &declared_zip).unwrap();

    assert!(
        matches!(open_project_bytes(&declared_zip), Err(FormatError::ZipBomb { .. })),
        "open_project_bytes must reject central-directory declared > 256 MiB"
    );
    assert!(
        matches!(open_project_file(&declared_path), Err(FormatError::ZipBomb { .. })),
        "open_project_file must reject central-directory declared > 256 MiB"
    );

    // 2. Cumulative actual decompressed stream > 256 MiB with a spoofed header on the 5th entry:
    //    `z1..z4` honestly declare 54 MiB each (216 MiB <= 256 MiB), and `z5` spoofs 1024 bytes in
    //    the central directory while decompressing to 54 MiB (exceeding the remaining ~40 MiB of
    //    the 256 MiB cumulative budget mid-stream). Both byte-slice and file opens must reject
    //    with `FormatError::ZipBomb` via O(1)-memory streaming verification.
    let chunk_54mib = vec![0_u8; 54 * 1024 * 1024];
    let lying_stream_entries = vec![
        RawZipEntry::stored(b"manifest.json", &manifest_bytes),
        RawZipEntry::stored(b"document.json", &doc_bytes),
        RawZipEntry::deflated(b"extra/z1.bin", &chunk_54mib),
        RawZipEntry::deflated(b"extra/z2.bin", &chunk_54mib),
        RawZipEntry::deflated(b"extra/z3.bin", &chunk_54mib),
        RawZipEntry::deflated(b"extra/z4.bin", &chunk_54mib),
        RawZipEntry { declared_uncompressed: Some(1024), ..RawZipEntry::deflated(b"extra/z5.bin", &chunk_54mib) },
    ];
    let lying_zip = build_raw_zip(&lying_stream_entries, b"");
    drop(chunk_54mib);
    let lying_path = root.child("lying_stream_over_256mib.curvebook");
    fs::write(&lying_path, &lying_zip).unwrap();

    assert!(
        matches!(open_project_bytes(&lying_zip), Err(FormatError::ZipBomb { .. })),
        "open_project_bytes must reject spoofed deflate stream > 256 MiB"
    );
    assert!(
        matches!(open_project_file(&lying_path), Err(FormatError::ZipBomb { .. })),
        "open_project_file must reject spoofed deflate stream > 256 MiB"
    );
}
