//! End-to-end engine compatibility upgrade tests across every archived release fixture
//! (`alpha.1`..`alpha.4` and `T1C-4` edge variants) plus load-time normalization of legacy
//! `MultipleRowTTests` `Dunnett` / `control_column` specs (`T1D-6`).

#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]

use std::fs;

use curvebook_doc::{
    AnalysisKind, AnalysisSpec, ErrorCode, MultipleRowTestsSpec, MultiplicityMethod, MultiplicitySpec, ProjectDocument, ResultSheet, ResultStatus,
    SheetId,
};
use curvebook_engine::{ExternalPathPolicy, Session};
use curvebook_format::recovery::{CrashRecoveryJournal, MemoryJournalBackend};
use curvebook_format::{ZipArchive, open_project_bytes, save_project_bytes};
use serde_json::json;

use super::common::TempDir;

const ALPHA1_COMPAT_BYTES: &[u8] = include_bytes!("../../../format/tests/fixtures/compat/alpha.1/project.curvebook");
const ALPHA2_COMPAT_BYTES: &[u8] = include_bytes!("../../../format/tests/fixtures/compat/alpha.2/project.curvebook");
const ALPHA3_COMPAT_BYTES: &[u8] = include_bytes!("../../../format/tests/fixtures/compat/alpha.3/project.curvebook");
const ALPHA3_UNTRIMMED_NOTE_BYTES: &[u8] = include_bytes!("../../../format/tests/fixtures/compat/alpha.3/untrimmed-note-id.curvebook");
const ALPHA3_LONG_CP_BYTES: &[u8] = include_bytes!("../../../format/tests/fixtures/compat/alpha.3/long-checkpoint-id.curvebook");
const ALPHA4_COMPAT_BYTES: &[u8] = include_bytes!("../../../format/tests/fixtures/compat/alpha.4/project.curvebook");

#[test]
fn compat_fixtures_open_noop_update_params_save_and_reopen_with_parity() {
    let fixtures: [(&str, &[u8], bool); 6] = [
        ("alpha.1/project.curvebook", ALPHA1_COMPAT_BYTES, false),
        ("alpha.2/project.curvebook", ALPHA2_COMPAT_BYTES, false),
        ("alpha.3/project.curvebook", ALPHA3_COMPAT_BYTES, false),
        ("alpha.3/untrimmed-note-id.curvebook", ALPHA3_UNTRIMMED_NOTE_BYTES, true),
        ("alpha.3/long-checkpoint-id.curvebook", ALPHA3_LONG_CP_BYTES, true),
        ("alpha.4/project.curvebook", ALPHA4_COMPAT_BYTES, false),
    ];

    for (idx, (label, bytes, expect_open_warnings)) in fixtures.into_iter().enumerate() {
        let dir = TempDir::new(&format!("compat-upg-{idx}"));
        let input_path = dir.child("input.curvebook");
        let saved_path = dir.child("upgraded.curvebook");
        fs::write(&input_path, bytes).expect("write compat fixture copy");

        let mut session = Session::new().with_path_policy(ExternalPathPolicy::workdir(dir.path()).expect("workdir policy"));
        let opened =
            session.execute("project.open", json!({ "path": "input.curvebook" })).unwrap_or_else(|e| panic!("{label}: project.open failed: {e}"));
        if expect_open_warnings {
            assert!(!opened.warnings.is_empty(), "{label}: expected open warnings on first load");
        }

        let target_result_ids: Vec<SheetId> =
            session.document().result_sheets.iter().filter(|rs| !rs.is_imported()).map(|rs| rs.id.clone()).collect();

        for rs_id in &target_result_ids {
            session
                .execute("analysis.updateParams", json!({ "sheet_id": rs_id.as_str() }))
                .unwrap_or_else(|e| panic!("{label}: no-op analysis.updateParams failed for `{rs_id}`: {e}"));
            let rs = session.document().result_sheet(rs_id).unwrap();
            assert_eq!(rs.status, ResultStatus::UpToDate, "{label}: `{rs_id}` should be UpToDate after updateParams");
        }

        session.execute("project.save", json!({ "path": "upgraded.curvebook" })).unwrap_or_else(|e| panic!("{label}: project.save failed: {e}"));
        let before_reopen = session.document().clone();

        let mut reopened_session = Session::new().with_path_policy(ExternalPathPolicy::workdir(dir.path()).expect("workdir policy"));
        let reopened = reopened_session
            .execute("project.open", json!({ "path": saved_path.file_name().unwrap().to_string_lossy() }))
            .unwrap_or_else(|e| panic!("{label}: reopen project.open failed: {e}"));
        assert!(reopened.warnings.is_empty(), "{label}: reopening upgraded saved archive must produce 0 warnings, got: {:?}", reopened.warnings);
        assert_eq!(reopened_session.document(), &before_reopen, "{label}: reopen document parity mismatch");
    }
}

#[test]
fn alpha3_multiple_row_t_tests_dunnett_and_control_column_normalizes_on_load_for_update_and_retarget() {
    // Verify ALPHA3 fixture actually carries schema_version 9 (alpha.3).
    let zip = ZipArchive::from_bytes(ALPHA3_COMPAT_BYTES).expect("alpha.3 zip");
    let manifest: serde_json::Value = serde_json::from_slice(zip.get("manifest.json").expect("manifest")).expect("manifest JSON");
    assert_eq!(manifest["schema_version"], 9);

    // Build an alpha.3-based document holding legacy MultipleRowTTests with BOTH Dunnett and stale control_column
    // against valid multi-replicate Grouped tables so recalculation, `analysis.updateParams`, and `analysis.retargetData` succeed.
    let mut legacy_doc: ProjectDocument = open_project_bytes(ALPHA3_COMPAT_BYTES).expect("decode alpha.3 base");
    let make_grouped_mrow_src = |id: &str, title: &str, base: f64| {
        let mut grp = curvebook_doc::GroupedTable::new(curvebook_doc::SubcolumnMode::RawReplicates(3), 2, 2).unwrap();
        grp.row_titles = vec![String::from("Row1"), String::from("Row2")];
        grp.data_sets[0].title = String::from("Ctrl");
        grp.data_sets[1].title = String::from("Drug");
        grp.data_sets[0].cells = vec![
            vec![curvebook_doc::Cell::number(base), curvebook_doc::Cell::number(base + 0.2), curvebook_doc::Cell::number(base - 0.1)],
            vec![curvebook_doc::Cell::number(base + 1.0), curvebook_doc::Cell::number(base + 1.1), curvebook_doc::Cell::number(base + 0.9)],
        ];
        grp.data_sets[1].cells = vec![
            vec![curvebook_doc::Cell::number(base + 4.0), curvebook_doc::Cell::number(base + 4.1), curvebook_doc::Cell::number(base + 3.9)],
            vec![curvebook_doc::Cell::number(base + 6.0), curvebook_doc::Cell::number(base + 6.2), curvebook_doc::Cell::number(base + 5.8)],
        ];
        curvebook_doc::DataSheet::new(id, title, curvebook_doc::TableArchetype::Grouped(grp)).unwrap()
    };
    legacy_doc.add_data_sheet(make_grouped_mrow_src("grp-mrow-1", "Grouped MRow 1", 10.0)).expect("add grp-mrow-1");
    legacy_doc.add_data_sheet(make_grouped_mrow_src("grp-mrow-2", "Grouped MRow 2", 20.0)).expect("add grp-mrow-2");
    let legacy_mrow = ResultSheet::new(
        AnalysisSpec::new(
            "res-legacy-mrow",
            "grp-mrow-1",
            AnalysisKind::MultipleRowTTests(MultipleRowTestsSpec {
                multiplicity: MultiplicitySpec {
                    method: MultiplicityMethod::Dunnett { control_column: 0 },
                    control_column: Some(0),
                    ..MultiplicitySpec::default()
                },
                ..MultipleRowTestsSpec::default()
            }),
        )
        .expect("legacy mrow analysis spec"),
    )
    .expect("legacy mrow result sheet");
    legacy_doc.add_result_sheet(legacy_mrow).expect("add legacy mrow");
    let legacy_bytes = save_project_bytes(&legacy_doc).expect("serialize legacy archive");

    // 1. Opening via `project.open` normalizes MultipleRowTTests + emits warning, then allows updateParams & retargetData.
    let dir = TempDir::new("t1d6-alpha3-mrow");
    let legacy_path = dir.child("legacy-alpha3-mrow.curvebook");
    fs::write(&legacy_path, &legacy_bytes).expect("write legacy archive");

    let mut session = Session::new().with_path_policy(ExternalPathPolicy::workdir(dir.path()).expect("workdir policy"));
    let opened = session.execute("project.open", json!({ "path": "legacy-alpha3-mrow.curvebook" })).expect("project.open must normalize cleanly");
    assert!(
        opened.warnings.iter().any(|w| w.contains("res-legacy-mrow") && w.contains("Dunnett")),
        "expected MultipleRowTTests normalization warning, got: {:?}",
        opened.warnings
    );

    let normalized_rs = session.document().result_sheet(&SheetId::new("res-legacy-mrow")).unwrap();
    let AnalysisKind::MultipleRowTTests(ref mr) = normalized_rs.analysis.kind else {
        panic!("expected MultipleRowTTests");
    };
    assert_eq!(mr.multiplicity.method, MultiplicityMethod::HolmSidak);
    assert_eq!(mr.multiplicity.control_column, None);

    // Subsequent no-op and mutating `analysis.updateParams`, plus `analysis.retargetData`, must succeed.
    session
        .execute("analysis.updateParams", json!({ "sheet_id": "res-legacy-mrow" }))
        .expect("no-op updateParams must succeed after load normalization");
    session
        .execute("analysis.updateParams", json!({ "sheet_id": "res-legacy-mrow", "paired": false }))
        .expect("updateParams must succeed after load normalization");
    session
        .execute("analysis.retargetData", json!({ "sheet_id": "res-legacy-mrow", "source_sheet_id": "grp-mrow-2" }))
        .expect("retargetData must succeed after load normalization");
    assert_eq!(
        session.document().result_sheet(&SheetId::new("res-legacy-mrow")).unwrap().analysis.source_sheet_id.as_ref().map(SheetId::as_str),
        Some("grp-mrow-2")
    );

    // Live command validation still rejects explicit Dunnett / control_column on MultipleRowTTests.
    let bad_err = session
        .execute("analysis.updateParams", json!({ "sheet_id": "res-legacy-mrow", "multiplicity": "dunnett", "control_column": 0 }))
        .expect_err("explicit Dunnett on MultipleRowTTests must still fail BadInput");
    assert_eq!(bad_err.code, ErrorCode::BadInput);

    // Save and reopen produces zero normalization warnings and identical state.
    session.execute("project.save", json!({ "path": "upgraded-mrow.curvebook" })).expect("save upgraded archive");
    let before_reopen = session.document().clone();
    let mut reopened_session = Session::new().with_path_policy(ExternalPathPolicy::workdir(dir.path()).expect("workdir policy"));
    let reopened = reopened_session.execute("project.open", json!({ "path": "upgraded-mrow.curvebook" })).expect("reopen upgraded archive");
    assert!(reopened.warnings.is_empty(), "expected 0 warnings after saving normalized project, got: {:?}", reopened.warnings);
    assert_eq!(reopened_session.document(), &before_reopen);

    // 2. Same non-Dunnett stale control_column normalization also works across recovery snapshot load.
    let mut stale_ctrl_doc = open_project_bytes(ALPHA3_COMPAT_BYTES).expect("alpha.3 base");
    stale_ctrl_doc.add_data_sheet(make_grouped_mrow_src("grp-mrow-rec", "Grouped MRow Rec", 15.0)).expect("add grp-mrow-rec");
    let stale_mrow = ResultSheet::new(
        AnalysisSpec::new(
            "res-stale-ctrl",
            "grp-mrow-rec",
            AnalysisKind::MultipleRowTTests(MultipleRowTestsSpec {
                multiplicity: MultiplicitySpec { method: MultiplicityMethod::Bonferroni, control_column: Some(1), ..MultiplicitySpec::default() },
                ..MultipleRowTestsSpec::default()
            }),
        )
        .expect("stale ctrl analysis spec"),
    )
    .expect("stale ctrl mrow");
    stale_ctrl_doc.add_result_sheet(stale_mrow).expect("add stale ctrl mrow");
    let stale_bytes = save_project_bytes(&stale_ctrl_doc).expect("save stale ctrl bytes");
    let mut backend = MemoryJournalBackend::new();
    {
        let (mut j, _) = CrashRecoveryJournal::open_or_recover(backend, "seed", 30_000, 1_000).expect("open journal");
        j.checkpoint(&stale_bytes).expect("checkpoint legacy snapshot");
        backend = j.abandon();
    }
    let (mut rec_sess, _j2, rec_report) = Session::open_with_recovery(backend, "rec", 30_000, 40_000).expect("recovery open");
    assert!(
        rec_report.warnings.iter().any(|w| w.message.contains("res-stale-ctrl")),
        "expected recovery normalization warning, got: {:?}",
        rec_report.warnings
    );
    rec_sess.execute("analysis.updateParams", json!({ "sheet_id": "res-stale-ctrl" })).expect("updateParams after recovery normalization");
}
