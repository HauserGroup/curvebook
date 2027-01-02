//! Engine-level class-wide guard for `save-and-reopen` (`docs/audit/classes.md#save-and-reopen`).
//!
//! Exercises public `Session::execute` JSON commands across `.curvebook`, `.curvebook.d/`,
//! `.cbtemplate`, Save As link portability (`CB-1441`, `CB-1662`), `v0.5.0..HEAD` commands
//! (`table.setStudyDesign`, `graph.editCaption`, `project.recalculate` single-sheet provenance,
//! deterministic `Simulate` seeds, `FileConstantKind::{SaveDate, SheetName}`), and WAL recovery.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use crate::prelude::*;
use std::fs;

use curvebook_format::MemoryJournalBackend;

#[test]
fn guard_engine_v050_save_reopen_zip_unpacked_template_and_svg_parity() {
    let dir = TempDir::new("save-reopen-engine-v050");
    let mut session = Session::new().with_path_policy(ExternalPathPolicy::workdir(dir.path()).expect("workdir policy"));

    // 1. Build a rich project via public `Session::execute` JSON commands including v0.5.0..HEAD features.
    session
        .execute("sheet.createData", json!({ "sheet_id": "d-col", "title": "Assay", "kind": "column", "cols": 2, "rows": 4, "auto_graph": false }))
        .unwrap();
    session
        .execute(
            "table.setCells",
            json!({
                "sheet_id": "d-col",
                "edits": [
                    { "row": 0, "col": 0, "value": 10.0 }, { "row": 1, "col": 0, "value": 11.0 },
                    { "row": 2, "col": 0, "value": 10.5 }, { "row": 3, "col": 0, "value": 11.5 },
                    { "row": 0, "col": 1, "value": 18.0 }, { "row": 1, "col": 1, "value": 19.0 },
                    { "row": 2, "col": 1, "value": 18.5 }, { "row": 3, "col": 1, "value": 19.5 },
                ]
            }),
        )
        .unwrap();

    // v18 `table.setStudyDesign`
    session
        .execute(
            "table.setStudyDesign",
            json!({
                "sheet_id": "d-col",
                "study_design": {
                    "quantity_label": "Response",
                    "units": "nM",
                    "reference_group": { "kind": "column", "col": 0 }
                }
            }),
        )
        .unwrap();

    // Run two-group analysis (populates `producer_revision`, `residual_definition`, scalars, tabs)
    session
        .execute("stats.run", json!({ "sheet_id": "res-t", "source_sheet_id": "d-col", "kind": "unpaired_t" }))
        .unwrap();

    // Run deterministic seeded transform with explicit seed
    session
        .execute(
            "transform.run",
            json!({
                "sheet_id": "res-sim",
                "source_sheet_id": "d-col",
                "kind": "random_sample",
                "sample_size": 2,
                "seed": 424242
            }),
        )
        .unwrap();

    // Create graph + v0.5.0 `graph.editCaption` + v19 `{{file:save_date}}`/`{{file:sheet_name}}` hooks
    session
        .execute("graph.create", json!({ "sheet_id": "g-col", "data_sheet_id": "d-col", "kind": "column", "title": "Assay {{file:sheet_name}}" }))
        .unwrap();
    session
        .execute("graph.editCaption", json!({ "sheet_id": "g-col", "action": "sync" }))
        .unwrap();
    session
        .execute("graph.editCaption", json!({ "sheet_id": "g-col", "action": "insert_prose", "text": "Author caption note." }))
        .unwrap();

    let svg_before = session
        .execute("graph.exportSvg", json!({ "sheet_id": "g-col" }))
        .unwrap()
        .payload["svg"]
        .as_str()
        .unwrap()
        .to_owned();
    let rev_before = session.document().result_sheet(&SheetId::new("res-t")).unwrap().producer_revision.clone();
    assert!(rev_before.is_some(), "native calculation must populate producer_revision");

    // 2. Save to `.curvebook` ZIP and `.curvebook.d/` unpacked dir, reopen both, and compare full document + SVG.
    session.execute("project.save", json!({ "path": "study.curvebook" })).unwrap();
    assert!(!session.is_dirty(), "session must be clean after project.save");
    let doc_before = session.document().clone();

    session.execute("project.save", json!({ "path": "study.curvebook.d", "unpacked": true })).unwrap();
    assert!(!session.is_dirty(), "session must be clean after unpacked project.save");

    for (label, params) in [
        ("zip", json!({ "path": "study.curvebook" })),
        ("unpacked", json!({ "path": "study.curvebook.d", "unpacked": true })),
    ] {
        let mut reopened = Session::new().with_path_policy(ExternalPathPolicy::workdir(dir.path()).expect("workdir policy"));
        let out = reopened.execute("project.open", params).unwrap_or_else(|e| panic!("{label} open failed: {e}"));
        assert!(out.warnings.is_empty(), "{label} reopen emitted unexpected warnings: {:?}", out.warnings);
        assert_eq!(reopened.document(), &doc_before, "{label}: reopened document must equal saved document");

        let svg_after = reopened
            .execute("graph.exportSvg", json!({ "sheet_id": "g-col" }))
            .unwrap()
            .payload["svg"]
            .as_str()
            .unwrap()
            .to_owned();
        assert_eq!(svg_after, svg_before, "{label}: reopened figure SVG must match pre-save SVG");

        // Deterministic `project.recalculate` must preserve Simulate output verbatim.
        let sim_before = reopened.document().result_sheet(&SheetId::new("res-sim")).unwrap().analyzable_data.clone();
        reopened.execute("project.recalculate", json!({ "sheet_id": "res-sim" })).unwrap();
        let sim_after = reopened.document().result_sheet(&SheetId::new("res-sim")).unwrap().analyzable_data.clone();
        assert_eq!(sim_after, sim_before, "{label}: recalculating Simulate must deterministically reuse stored seed");
    }

    // 3. `project.saveTemplate` -> `project.instantiateTemplate` preserves study_design and strips cached results.
    session.execute("project.saveTemplate", json!({ "path": "study.cbtemplate" })).unwrap();
    let mut from_tpl = Session::new().with_path_policy(ExternalPathPolicy::workdir(dir.path()).expect("workdir policy"));
    let inst = from_tpl.execute("project.instantiateTemplate", json!({ "path": "study.cbtemplate", "title": "Instantiated" })).unwrap();
    assert!(inst.warnings.is_empty(), "template instantiate warnings: {:?}", inst.warnings);
    assert_eq!(
        from_tpl.document().data_sheet(&SheetId::new("d-col")).unwrap().study_design,
        doc_before.data_sheet(&SheetId::new("d-col")).unwrap().study_design,
        "template instantiate must preserve study_design"
    );
    let tpl_res = from_tpl.document().result_sheet(&SheetId::new("res-t")).unwrap();
    assert_eq!(tpl_res.status, ResultStatus::Dirty);
    assert!(tpl_res.producer_revision.is_none());
    assert!(tpl_res.residual_definition.is_none(), "template instantiate must clear residual_definition");
}

#[test]
fn guard_save_as_relative_and_distant_folder_link_portability() {
    // 1. CB-1662: Saving with a relative path (without workdir restriction) must NOT wipe portable `relative_path`.
    let dir = TempDir::new("save-reopen-links");
    let data_dir = dir.child("study");
    fs::create_dir_all(&data_dir).unwrap();
    let csv_path = data_dir.join("measurements.csv");
    fs::write(&csv_path, "Ctrl,Drug\n10,20\n12,22\n").unwrap();

    let mut session = Session::new();
    session
        .execute("sheet.createData", json!({ "sheet_id": "d1", "title": "Linked", "kind": "column", "cols": 2, "rows": 4, "auto_graph": false }))
        .unwrap();
    session
        .execute("table.importCsv", json!({ "sheet_id": "d1", "path": csv_path.to_string_lossy(), "link": true, "has_header": true }))
        .unwrap();

    let abs_proj = data_dir.join("proj.curvebook");
    session.execute("project.save", json!({ "path": abs_proj.to_string_lossy() })).unwrap();
    let rel_after_abs = session.document().data_sheet(&SheetId::new("d1")).unwrap().linked_regions[0]
        .spec
        .source
        .external_relative_path()
        .map(str::to_owned);
    assert_eq!(rel_after_abs.as_deref(), Some("measurements.csv"), "absolute save in same dir must record portable relative_path");

    // Save again via a relative path from current working directory (computed relative to cwd if possible,
    // or verify relative save inside workdir preserves relative_path).
    let cwd = std::env::current_dir().unwrap();
    if let Ok(rel_proj) = abs_proj.strip_prefix(&cwd) {
        session.execute("project.save", json!({ "path": rel_proj.to_string_lossy() })).unwrap();
        let rel_after = session.document().data_sheet(&SheetId::new("d1")).unwrap().linked_regions[0]
            .spec
            .source
            .external_relative_path()
            .map(str::to_owned);
        assert_eq!(rel_after.as_deref(), Some("measurements.csv"), "CB-1662: relative save path must preserve portable relative_path");
    } else {
        // Fallback: save to a workdir-relative path via ExternalPathPolicy::workdir
        let mut s2 = Session::from_document(session.document().clone())
            .with_path_policy(ExternalPathPolicy::workdir(&data_dir).expect("workdir"));
        s2.execute("project.save", json!({ "path": "proj-rel.curvebook" })).unwrap();
        let rel_after = s2.document().data_sheet(&SheetId::new("d1")).unwrap().linked_regions[0]
            .spec
            .source
            .external_relative_path()
            .map(str::to_owned);
        assert_eq!(rel_after.as_deref(), Some("measurements.csv"), "CB-1662: relative save path must preserve portable relative_path");
    }

    // 2. CB-1441: Save As to a distant folder (>3 parent hops) must clear the old relative path so a decoy
    //    same-named CSV beside the distant project never shadows the authorized original.
    let distant_dir = dir.child("a/b/c/d/e/distant");
    fs::create_dir_all(&distant_dir).unwrap();
    let decoy_csv = distant_dir.join("measurements.csv");
    fs::write(&decoy_csv, "Ctrl,Drug\n999,999\n999,999\n").unwrap();
    let distant_proj = distant_dir.join("distant.curvebook");

    session.execute("project.save", json!({ "path": distant_proj.to_string_lossy() })).unwrap();
    let rel_after_distant = session.document().data_sheet(&SheetId::new("d1")).unwrap().linked_regions[0]
        .spec
        .source
        .external_relative_path()
        .map(str::to_owned);
    assert!(
        rel_after_distant.is_none(),
        "CB-1441: Save As to distant folder (>3 parent hops) must clear stale relative_path, got {rel_after_distant:?}"
    );

    // Update original CSV and recalculate with only the original path authorized: must read original, NOT decoy!
    fs::write(&csv_path, "Ctrl,Drug\n15,25\n17,27\n").unwrap();
    let mut reopened = Session::new();
    reopened.execute("project.open", json!({ "path": distant_proj.to_string_lossy() })).unwrap();
    reopened
        .execute(
            "project.recalculate",
            json!({ "include_external_links": true, "authorized_external_paths": [csv_path.to_string_lossy()] }),
        )
        .unwrap();
    let ds = reopened.document().data_sheet(&SheetId::new("d1")).unwrap();
    assert_eq!(
        ds.cell(CellCoord::new(0, 0, 0)).and_then(|c| c.active_number()),
        Some(15.0),
        "CB-1441: refresh after distant Save As must read original CSV (15.0), not decoy (999.0)"
    );
}

#[test]
fn guard_wal_recovery_v050_commands_and_clean_discard() {
    let (mut live, mut journal, _) = Session::open_with_recovery(MemoryJournalBackend::new(), "sr-wal-1", 5_000, 1_000).unwrap();
    live.execute_and_record(
        &mut journal,
        "sheet.createData",
        json!({ "sheet_id": "d1", "title": "WAL Study", "kind": "column", "cols": 2, "rows": 3, "auto_graph": false }),
    )
    .unwrap();
    live.execute_and_record(
        &mut journal,
        "table.setCells",
        json!({
            "sheet_id": "d1",
            "edits": [
                { "row": 0, "col": 0, "value": 1.0 }, { "row": 1, "col": 0, "value": 2.0 }, { "row": 2, "col": 0, "value": 3.0 },
                { "row": 0, "col": 1, "value": 5.0 }, { "row": 1, "col": 1, "value": 6.0 }, { "row": 2, "col": 1, "value": 7.0 }
            ]
        }),
    )
    .unwrap();
    live.execute_and_record(
        &mut journal,
        "table.setStudyDesign",
        json!({ "sheet_id": "d1", "study_design": { "quantity_label": "Signal", "units": "RFU" } }),
    )
    .unwrap();
    live.execute_and_record(&mut journal, "stats.run", json!({ "sheet_id": "r1", "source_sheet_id": "d1", "kind": "unpaired_t" })).unwrap();
    live.execute_and_record(&mut journal, "graph.create", json!({ "sheet_id": "g1", "data_sheet_id": "d1", "kind": "column" })).unwrap();
    live.execute_and_record(&mut journal, "graph.editCaption", json!({ "sheet_id": "g1", "action": "sync" })).unwrap();
    live.execute_and_record(&mut journal, "graph.editCaption", json!({ "sheet_id": "g1", "action": "insert_prose", "text": "Recovered caption." }))
        .unwrap();

    let expected = live.document().clone();
    let (mut recovered, rec_journal, _) = Session::open_with_recovery(journal.abandon(), "sr-wal-2", 5_000, 7_000).unwrap();
    assert_eq!(recovered.document(), &expected, "WAL recovery must reproduce v0.5.0 study_design, caption, and results identically");

    // Cleanly closing the journal after discarding unsaved edits must leave no pending commands.
    let clean_backend = recovered.close_journal_cleanly(rec_journal).unwrap();
    let (reopened_clean, _, report) = Session::open_with_recovery(clean_backend, "sr-wal-3", 5_000, 13_000).unwrap();
    assert!(report.recovered_commands.is_empty(), "clean close must leave zero pending WAL commands");
    assert_eq!(reopened_clean.document().data_sheets.len(), expected.data_sheets.len());
}

#[test]
fn guard_project_merge_isolates_dangling_caption_sheet_references() {
    let mut host = Session::new();
    host.execute("sheet.createData", json!({ "sheet_id": "d-host", "title": "Host Data", "kind": "column", "cols": 1, "rows": 2, "auto_graph": false }))
        .unwrap();

    let mut donor_doc = ProjectDocument::new("Donor").unwrap();
    let ds = DataSheet::new("d-donor", "Donor Data", TableArchetype::Column(ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, 2).unwrap()))
        .unwrap();
    let mut gspec = GraphSpec::default_for_data_sheet(&ds);
    gspec.caption = Some(curvebook_doc::FigureCaptionSpec {
        spans: vec![curvebook_doc::CaptionSpan {
            id: String::from("sp-dangling"),
            kind: curvebook_doc::CaptionSpanKind::LinkedClause {
                clause_key: String::from("group_count:0"),
                binding: curvebook_doc::CaptionBindingTarget::Group {
                    source_sheet_id: SheetId::new("d-host"),
                    group_index: 0,
                    expected_label: Some(String::from("Other")),
                },
                last_value: None,
                required_qualification: false,
            },
        }],
        auto_generated: false,
    });
    donor_doc.add_data_sheet(ds).unwrap();
    donor_doc
        .add_graph_sheet(curvebook_doc::GraphSheet {
            id: SheetId::new("g-donor"),
            title: String::from("Donor Graph"),
            initialized: true,
            spec: gspec,
            floating_notes: Vec::new(),
            color_tag: None,
            origin: None,
        })
        .unwrap();
    let dir = TempDir::new("save-reopen-merge-caption");
    let donor_path = dir.child("donor.curvebook");
    curvebook_format::save_project_file(&donor_path, &donor_doc).unwrap();

    host.execute("project.merge", json!({ "path": donor_path.to_string_lossy() })).unwrap();
    let merged_graph = host.document().graph_sheet(&SheetId::new("g-donor")).unwrap();
    let caption = merged_graph.spec.caption.as_ref().unwrap();
    let bound_id = match &caption.spans[0].kind {
        curvebook_doc::CaptionSpanKind::LinkedClause {
            binding: curvebook_doc::CaptionBindingTarget::Group { source_sheet_id, .. },
            ..
        } => source_sheet_id.as_str(),
        other => panic!("unexpected caption span: {other:?}"),
    };
    assert_ne!(
        bound_id, "d-host",
        "project.merge must isolate dangling caption sheet reference so it never silently binds to host sheet `d-host`"
    );
}

#[test]
fn guard_moved_project_folder_save_preserves_portable_relative_link() {
    // F5 (Blind Searcher): moving a project folder (`old/proj.curvebook` + `old/data.csv` -> `new/...`),
    // opening it, and saving in place or Save As to a sibling/subfolder must keep portable relative link
    // resolution pointing to `new/data.csv` instead of clobbering it against stale pre-move `old/data.csv`.
    let dir = TempDir::new("save-reopen-moved-folder");
    let old_dir = dir.child("old_study");
    let new_dir = dir.child("new_study");
    fs::create_dir_all(&old_dir).unwrap();
    let old_csv = old_dir.join("data.csv");
    fs::write(&old_csv, "Ctrl,Drug\n10,20\n12,22\n").unwrap();

    let mut s1 = Session::new();
    s1.execute("sheet.createData", json!({ "sheet_id": "d1", "title": "Data", "kind": "column", "cols": 2, "rows": 4, "auto_graph": false })).unwrap();
    s1.execute("table.importCsv", json!({ "sheet_id": "d1", "path": old_csv.to_string_lossy(), "link": true, "has_header": true })).unwrap();
    let old_proj = old_dir.join("proj.curvebook");
    s1.execute("project.save", json!({ "path": old_proj.to_string_lossy() })).unwrap();

    // Move the entire folder `old_study` -> `new_study` (so `old_study/data.csv` no longer exists).
    fs::rename(&old_dir, &new_dir).unwrap();
    let moved_proj = new_dir.join("proj.curvebook");
    let moved_csv = new_dir.join("data.csv");
    let saved_v2 = new_dir.join("proj_v2.curvebook");

    // Open moved project and Save As in the same moved folder.
    let mut s2 = Session::new();
    s2.execute("project.open", json!({ "path": moved_proj.to_string_lossy() })).unwrap();
    s2.execute("project.save", json!({ "path": saved_v2.to_string_lossy() })).unwrap();

    let rel_after_save = s2.document().data_sheet(&SheetId::new("d1")).unwrap().linked_regions[0]
        .spec
        .source
        .external_relative_path()
        .map(str::to_owned);
    assert_eq!(
        rel_after_save.as_deref(),
        Some("data.csv"),
        "F5: saving a moved project folder must preserve portable relative_path `data.csv`, got {rel_after_save:?}"
    );

    // Update moved CSV and verify reopened `proj_v2.curvebook` refreshes from `new_study/data.csv`.
    fs::write(&moved_csv, "Ctrl,Drug\n77,88\n79,90\n").unwrap();
    let mut s3 = Session::new();
    s3.execute("project.open", json!({ "path": saved_v2.to_string_lossy() })).unwrap();
    s3.execute(
        "project.recalculate",
        json!({ "include_external_links": true, "authorized_external_paths": [moved_csv.to_string_lossy()] }),
    )
    .unwrap();
    assert_eq!(
        s3.document().data_sheet(&SheetId::new("d1")).unwrap().cell(CellCoord::new(0, 0, 0)).and_then(|c| c.active_number()),
        Some(77.0),
        "F5: reopened moved project must refresh from moved `data.csv` (77.0)"
    );
}
