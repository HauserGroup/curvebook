//! End-to-end engine compatibility upgrade tests across every archived release fixture
//! (`alpha.1`..`alpha.4`, `v0.3.0` and `T1C-4` edge variants) plus load-time normalization of legacy
//! `MultipleRowTTests` `Dunnett` / `control_column` specs (`T1D-6`).

#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]

use crate::prelude::*;
use std::fs;

use curvebook_format::recovery::{CrashRecoveryJournal, MemoryJournalBackend};
use curvebook_format::{ZipArchive, open_project_bytes, save_project_bytes};

const ALPHA1_COMPAT_BYTES: &[u8] = include_bytes!("../../../format/tests/fixtures/compat/alpha.1/project.curvebook");
const ALPHA2_COMPAT_BYTES: &[u8] = include_bytes!("../../../format/tests/fixtures/compat/alpha.2/project.curvebook");
const ALPHA3_COMPAT_BYTES: &[u8] = include_bytes!("../../../format/tests/fixtures/compat/alpha.3/project.curvebook");
const ALPHA3_UNTRIMMED_NOTE_BYTES: &[u8] = include_bytes!("../../../format/tests/fixtures/compat/alpha.3/untrimmed-note-id.curvebook");
const ALPHA3_LONG_CP_BYTES: &[u8] = include_bytes!("../../../format/tests/fixtures/compat/alpha.3/long-checkpoint-id.curvebook");
const ALPHA4_COMPAT_BYTES: &[u8] = include_bytes!("../../../format/tests/fixtures/compat/alpha.4/project.curvebook");
const V030_COMPAT_BYTES: &[u8] = include_bytes!("../../../format/tests/fixtures/compat/v0.3.0/project.curvebook");

#[test]
fn compat_fixtures_open_noop_update_params_save_and_reopen_with_parity() {
    let fixtures: [(&str, &[u8], bool); 7] = [
        ("alpha.1/project.curvebook", ALPHA1_COMPAT_BYTES, false),
        ("alpha.2/project.curvebook", ALPHA2_COMPAT_BYTES, false),
        ("alpha.3/project.curvebook", ALPHA3_COMPAT_BYTES, false),
        ("alpha.3/untrimmed-note-id.curvebook", ALPHA3_UNTRIMMED_NOTE_BYTES, true),
        ("alpha.3/long-checkpoint-id.curvebook", ALPHA3_LONG_CP_BYTES, true),
        ("alpha.4/project.curvebook", ALPHA4_COMPAT_BYTES, false),
        ("v0.3.0/project.curvebook", V030_COMPAT_BYTES, false),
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
        ]
        .into();
        grp.data_sets[1].cells = vec![
            vec![curvebook_doc::Cell::number(base + 4.0), curvebook_doc::Cell::number(base + 4.1), curvebook_doc::Cell::number(base + 3.9)],
            vec![curvebook_doc::Cell::number(base + 6.0), curvebook_doc::Cell::number(base + 6.2), curvebook_doc::Cell::number(base + 5.8)],
        ]
        .into();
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

mod alpha1_project_upgrade {
    use crate::common;
    use crate::prelude::*;
    use common::TempDir;
    use curvebook_format::ZipArchive;
    use std::fs;

    const ALPHA1_PROJECT: &[u8] = include_bytes!("../fixtures/r14_6/alpha1-upgrade.curvebook");

    const ALPHA1_SCRIPT: &str = include_str!("../fixtures/r14_6/make-alpha1-project.ndjson");

    // The upgrade test only means something while the current schema is newer than Alpha.1's v2.
    const _: () = assert!(CURRENT_SCHEMA_VERSION > 2);

    /// Edits applied to both the upgraded and the freshly built project.
    fn apply_edits(session: &mut Session) {
        session.execute("table.setCell", json!({ "sheet_id": "col1", "row": 0, "col": 0, "value": 12.0 })).expect("edit column cell");
        session.execute("table.setCell", json!({ "sheet_id": "xy1", "row": 2, "col": 0, "value": 30.0 })).expect("edit xy cell");
    }

    /// Build the fixture project with the current build by replaying the Alpha.1 script (minus the save).
    fn fresh_project_from_script() -> Session {
        let mut session = Session::new();
        for line in ALPHA1_SCRIPT.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')) {
            let cmd: Value = serde_json::from_str(line).expect("script line is JSON");
            let id = cmd["cmd"].as_str().expect("script line has cmd");
            if id == "project.save" {
                continue;
            }
            let mut params = cmd["params"].clone();
            // Alpha.1 defaulted `"one_way_anova"` to `OrdinaryAnova`; saved Alpha.1 projects
            // intentionally preserve `OrdinaryAnova` while v13+ defaults new `"one_way_anova"`
            // calls to `WelchAnova` (`R33.10`, `SP4.2`/`SP4.3`).
            if id == "stats.run" && params["kind"].as_str() == Some("one_way_anova") {
                params["kind"] = json!("ordinary_one_way_anova");
            }
            session.execute(id, params).unwrap_or_else(|e| panic!("fresh replay of `{id}` failed: {e:?}"));
        }
        session
    }

    fn session_in(dir: &TempDir) -> Session {
        let mut session = Session::new();
        session.set_path_policy(ExternalPathPolicy::workdir(dir.path()).expect("workdir policy"));
        session
    }

    fn scalars(session: &Session, sheet: &str) -> Vec<(String, f64)> {
        let res = session.document().result_sheet(&SheetId::new(sheet)).unwrap_or_else(|| panic!("result sheet `{sheet}`"));
        assert_eq!(res.status, ResultStatus::UpToDate, "`{sheet}` must be up to date");
        res.scalars.iter().map(|s| (s.key.clone(), s.value)).collect()
    }

    fn assert_rel(actual: f64, expected: f64, rel_tol: f64, label: &str) {
        let scale = expected.abs().max(1e-12);
        assert!((actual - expected).abs() <= rel_tol * scale, "{label}: {actual} vs {expected} (rel tol {rel_tol})");
    }

    fn graph_svg(session: &mut Session, sheet: &str) -> String {
        let out = session.execute("graph.exportSvg", json!({ "sheet_id": sheet })).unwrap_or_else(|e| panic!("export `{sheet}`: {e:?}"));
        out.payload["svg"].as_str().unwrap_or_else(|| panic!("`{sheet}` SVG payload: {}", out.payload)).to_owned()
    }

    #[test]
    fn fixture_is_an_alpha1_schema_v2_archive() {
        let zip = ZipArchive::from_bytes(ALPHA1_PROJECT).expect("fixture is a zip archive");
        let manifest: Value = serde_json::from_slice(zip.get("manifest.json").expect("manifest")).expect("manifest JSON");
        assert_eq!(manifest["schema_version"], 2, "fixture must stay the file Alpha.1 wrote");
        let document: Value = serde_json::from_slice(zip.get("document.json").expect("document")).expect("document JSON");
        assert_eq!(document["schema_version"], 2);
    }

    #[test]
    fn alpha1_project_opens_edits_recomputes_and_round_trips() {
        let dir = TempDir::new("r14-6-alpha1");
        let original = dir.child("alpha1-upgrade.curvebook");
        fs::write(&original, ALPHA1_PROJECT).expect("write fixture copy");

        // 1. Open through the same command the desktop and MCP use.
        let mut session = session_in(&dir);
        let opened = session.execute("project.open", json!({ "path": original.to_string_lossy() })).expect("open Alpha.1 project");
        assert_eq!(opened.payload["schema_version"], CURRENT_SCHEMA_VERSION);
        assert_eq!(opened.payload["sheet_count"], 6);

        // 2. Sheets, analysis specs, and graph links survive the migration.
        let doc = session.document();
        assert_eq!(doc.schema_version, CURRENT_SCHEMA_VERSION);
        assert_eq!(doc.data_sheet(&SheetId::new("col1")).expect("col1").title, "Group response");
        assert_eq!(doc.data_sheet(&SheetId::new("xy1")).expect("xy1").title, "Dose response");
        let anova = doc.result_sheet(&SheetId::new("res-anova")).expect("res-anova");
        assert!(matches!(anova.analysis.kind, AnalysisKind::OneWayAnova(_)), "res-anova kind: {:?}", anova.analysis.kind);
        assert_eq!(anova.analysis.source_sheet_id.as_ref().map(SheetId::as_str), Some("col1"));
        let fit = doc.result_sheet(&SheetId::new("res-fit")).expect("res-fit");
        assert!(matches!(fit.analysis.kind, AnalysisKind::NonlinearRegression(_)), "res-fit kind: {:?}", fit.analysis.kind);
        assert_eq!(fit.analysis.source_sheet_id.as_ref().map(SheetId::as_str), Some("xy1"));
        for (graph, source) in [("g-col", "col1"), ("g-xy", "xy1")] {
            let g = doc.graph_sheet(&SheetId::new(graph)).unwrap_or_else(|| panic!("graph `{graph}`"));
            assert_eq!(g.spec.primary_source_sheet_id.as_str(), source, "`{graph}` source");
        }

        // 3. Alpha.1's cached results load as written (F = 224, MS residual = 2/3; Zar §10.1 by hand).
        assert_rel(lookup_scalar(&session, "res-anova", "F"), 224.0, 1e-9, "cached Alpha.1 F");
        assert_rel(lookup_scalar(&session, "res-anova", "MS residual"), 2.0 / 3.0, 1e-9, "cached Alpha.1 MS residual");

        // 4. Edit source cells: linked analyses and graphs recompute.
        let col_svg_before = graph_svg(&mut session, "g-col");
        let xy_svg_before = graph_svg(&mut session, "g-xy");
        let fit_logec50_before = lookup_scalar(&session, "res-fit", "LogEC50");
        apply_edits(&mut session);

        // Group A becomes [12, 10, 11, 10]: means 10.75, 14, 22; grand mean 187/12.
        // SS within = 2.75 + 2 + 2 = 6.75 (df 9); SS between = 4 * sum((mean - grand)^2) (df 2).
        let grand = 187.0 / 12.0;
        let ss_between = 4.0 * [10.75_f64, 14.0, 22.0].iter().map(|m| (m - grand).powi(2)).sum::<f64>();
        let expected_f = (ss_between / 2.0) / (6.75 / 9.0);
        assert_rel(lookup_scalar(&session, "res-anova", "F"), expected_f, 1e-9, "edited F");
        assert_rel(lookup_scalar(&session, "res-anova", "MS residual"), 0.75, 1e-9, "edited MS residual");
        assert!(
            (lookup_scalar(&session, "res-fit", "LogEC50") - fit_logec50_before).abs() > 1e-3,
            "editing xy1 must refit res-fit (LogEC50 stayed {fit_logec50_before})"
        );
        let col_svg_after = graph_svg(&mut session, "g-col");
        let xy_svg_after = graph_svg(&mut session, "g-xy");
        assert_ne!(col_svg_before, col_svg_after, "g-col must redraw after editing col1");
        assert_ne!(xy_svg_before, xy_svg_after, "g-xy must redraw after editing xy1");

        // 5. The upgraded analyses compute what a project made by the current build computes.
        let mut fresh = fresh_project_from_script();
        apply_edits(&mut fresh);
        for (sheet, tol) in [("res-anova", 1e-9), ("res-fit", 1e-6)] {
            let upgraded = scalars(&session, sheet);
            let reference = scalars(&fresh, sheet);
            for (key, expected) in &reference {
                let actual = upgraded.iter().find(|(k, _)| k == key).map(|(_, v)| *v);
                let actual = actual.unwrap_or_else(|| panic!("upgraded `{sheet}` lacks scalar `{key}` that a fresh project reports"));
                assert_rel(actual, *expected, tol, &format!("{sheet} {key}"));
            }
        }

        // 6. Save a copy, reopen it, and get the same document and drawings back.
        let copy = dir.child("alpha1-upgrade-copy.curvebook");
        session.execute("project.save", json!({ "path": copy.to_string_lossy() })).expect("save copy");
        assert_eq!(fs::read(&original).expect("read original"), ALPHA1_PROJECT, "saving a copy must not touch the Alpha.1 file");

        let mut reopened = session_in(&dir);
        reopened.execute("project.open", json!({ "path": copy.to_string_lossy() })).expect("reopen copy");
        assert_eq!(reopened.document().schema_version, CURRENT_SCHEMA_VERSION);
        assert_eq!(reopened.document(), session.document(), "reopened copy must equal the saved document");
        assert_eq!(graph_svg(&mut reopened, "g-col"), col_svg_after);
        assert_eq!(graph_svg(&mut reopened, "g-xy"), xy_svg_after);
    }
}

mod deprecation_and_migration {
    use crate::prelude::*;
    use curvebook_engine::ErrorCode;
    use curvebook_engine::cmd::registry;
    use curvebook_format::{
        BATCH_SCHEMA_V1, CURRENT_JOURNAL_VERSION, JournalBackend, JournalOpRecord, MemoryJournalBackend, compute_record_crc32,
        normalize_batch_manifest_v1, normalize_batch_manifest_v1_with_warnings, normalize_command_params_in_place,
    };
    use std::sync::atomic::AtomicBool;

    #[test]
    fn no_deprecated_wire_aliases_remain_in_registry_schemas() {
        fn assert_no_legacy_alias_keys(val: &Value, command_id: &str) {
            match val {
                Value::Object(map) => {
                    assert!(!map.contains_key("x-aliases"), "command `{command_id}` schema still emits retired `x-aliases`");
                    assert!(!map.contains_key("x-deprecated-aliases"), "command `{command_id}` schema still emits retired `x-deprecated-aliases`");
                    map.values().for_each(|v| assert_no_legacy_alias_keys(v, command_id));
                }
                Value::Array(items) => items.iter().for_each(|v| assert_no_legacy_alias_keys(v, command_id)),
                _ => {}
            }
        }

        for spec in registry().specs() {
            let schema = (spec.input_schema)();
            assert_no_legacy_alias_keys(&schema, spec.id);
        }

        // All retired wire aliases (including previously Stage-4-retained sheet.createData/sheet.rename)
        // must fail with BadInput.
        let mut session = Session::new();
        ok_cmd(&mut session, "sheet.createData", json!({ "sheet_id": "d1", "kind": "xy", "rows": 3, "cols": 1 }));
        ok_cmd(&mut session, "sheet.createData", json!({ "sheet_id": "mv1", "kind": "multiple_variables", "rows": 2, "cols": 1 }));
        assert_bad_inputs(
            &mut session,
            &[
                ("sheet.createData", json!({ "sheet_id": "d2", "archetype": "xy", "rows": 3, "cols": 1 })),
                ("sheet.rename", json!({ "id": "d1", "new_title": "Retired Rename" })),
                ("table.setCells", json!({ "sheet_id": "d1", "cells": [{ "row": 0, "col": 0, "value": 1.0 }] })),
                ("table.convertArchetype", json!({ "sheet_id": "d1", "target_kind": "column", "previewOnly": true })),
                ("graph.create", json!({ "source_sheet_id": "d1" })),
                ("table.setCell", json!({ "sheet_id": "d1", "row": 0, "col": 0, "raw": "1.5" })),
                ("table.importCsv", json!({ "text": "x,y\n1,2\n", "kind": "xy" })),
                ("table.setCategoricalOrder", json!({ "sheet_id": "mv1", "column": 0, "order": ["A"] })),
                (
                    "table.importPlateMap",
                    json!({ "values": vec![1.0_f64; 96], "template": { "name": "P96", "geometry": "96", "x_title": "Conc", "wells": [{ "kind": "treatment", "group": "Drug", "x": 1.0, "rep": 1 }] } }),
                ),
            ],
        );
    }

    #[test]
    fn canonical_calls_emit_zero_warnings_and_retired_aliases_fail_all_callers() {
        let mut session = Session::new();
        let cancel = AtomicBool::new(false);

        let clean = session
            .execute_with_caller(
                "sheet.createData",
                json!({ "sheet_id": "d1", "title": "Dose", "kind": "xy", "rows": 4, "cols": 1 }),
                Caller::Mcp,
                &cancel,
            )
            .expect("canonical createData");
        assert!(clean.warnings.is_empty(), "expected zero warnings: {:?}", clean.warnings);

        for (idx, caller) in [Caller::Ui, Caller::Cli, Caller::Mcp, Caller::Control, Caller::Replay].iter().copied().enumerate() {
            let err = session
                .execute_with_caller("sheet.rename", json!({ "id": "d1", "new_title": format!("Renamed {idx}") }), caller, &cancel)
                .expect_err("retired alias must be rejected");
            assert_eq!(err.code, ErrorCode::BadInput, "caller={caller:?} got {err}");
        }

        // AUD-02-26: error messages never advertise retired aliases.
        ok_cmd(&mut session, "sheet.createData", json!({ "sheet_id": "mv-1", "kind": "multiple_variables", "cols": 2, "rows": 2 }));
        ok_cmd(&mut session, "layout.create", json!({ "sheet_id": "lay-1" }));
        for (cmd_id, params, must_contain, forbidden) in [
            ("table.setCells", json!({ "sheet_id": "d1" }), None, &["`cells`"][..]),
            ("table.paste", json!({ "sheet_id": "d1" }), None, &["`tsv`", "`grid`"]),
            ("table.pasteLink", json!({ "target_sheet_id": "d1" }), Some("`source_path`"), &["`path`"]),
            ("table.importCsv", json!({}), None, &["/`text`", "`csv`/`text`"]),
            ("table.importPzfx", json!({}), None, &["`xml`/`text`"]),
            ("layout.addPanel", json!({ "sheet_id": "lay-1", "kind": "text" }), None, &["`text`"]),
            ("table.setCalculatedVariable", json!({ "sheet_id": "mv-1", "formula": "1 + 1" }), None, &["`column`"]),
        ] {
            let msg = err_cmd(&mut session, cmd_id, params).to_string();
            if let Some(req) = must_contain {
                assert!(msg.contains(req), "`{cmd_id}` missing `{req}`: {msg}");
            }
            for bad in forbidden {
                assert!(!msg.contains(bad), "`{cmd_id}` advertised retired `{bad}`: {msg}");
            }
        }
    }

    #[test]
    fn ops_journal_v1_migrates_to_v2_crc_first_replays_cleanly_and_new_appends_write_v2_canonical() {
        let v1_commands = [
            json!({ "command_id": "sheet.createData", "params": { "id": "xy1", "name": "Legacy XY", "archetype": "xy", "row_count": 3, "columns": 1, "autoGraph": false } }),
            json!({ "command_id": "table.setCell", "params": { "sheetId": "xy1", "coordinate": { "row": 0, "column": 0 }, "value": 42.5 } }),
            json!({ "command_id": "sheet.rename", "params": { "id": "xy1", "new_title": "Migrated XY" } }),
            json!({ "command_id": "graph.create", "params": { "id": "g1", "source_sheet": "xy1", "kind": "xy" } }),
        ];

        let mut backend = MemoryJournalBackend::new();
        for (idx, cmd) in v1_commands.iter().enumerate() {
            let seq = (idx + 1) as u64;
            let line = json!({ "format_version": 1, "seq": seq, "crc32": compute_record_crc32(seq, cmd).unwrap(), "command_json": cmd }).to_string();
            backend.append_journal_line(&line).unwrap();
        }

        let (mut session, mut journal, report) = Session::open_with_recovery(backend, "r165-test", 10_000, 1_000).expect("open v1 journal");
        assert!(report.warnings.is_empty() && report.recovered_commands.len() == 4);
        assert_eq!(report.recovered_commands[2], json!({ "command_id": "sheet.rename", "params": { "sheet_id": "xy1", "title": "Migrated XY" } }));
        assert_eq!(session.document().data_sheets[0].title, "Migrated XY");
        assert_eq!(session.document().graph_sheets.len(), 1);

        // Live append with canonical params emits zero warnings AND persists v2 canonical.
        let cancel = AtomicBool::new(false);
        let live_out = session
            .execute_with_caller_and_record(&mut journal, "sheet.rename", json!({ "sheet_id": "xy1", "title": "Updated XY" }), Caller::Cli, &cancel)
            .expect("live record");
        assert!(live_out.warnings.is_empty());

        let journal_text = std::str::from_utf8(journal.backend().journal_bytes()).unwrap();
        let tail_rec = JournalOpRecord::from_json_str(journal_text.lines().last().unwrap()).unwrap();
        assert_eq!(tail_rec.format_version, CURRENT_JOURNAL_VERSION);
        assert_eq!(tail_rec.command_json, json!({ "command_id": "sheet.rename", "params": { "sheet_id": "xy1", "title": "Updated XY" } }));

        // Tampered v1 payload fails CRC verification before upgrade.
        let mut tampered = MemoryJournalBackend::new();
        let mut bad_cmd = v1_commands[0].clone();
        bad_cmd["params"]["name"] = json!("Tampered");
        let orig_crc = compute_record_crc32(1, &v1_commands[0]).unwrap();
        tampered.append_journal_line(&json!({ "format_version": 1, "seq": 1, "crc32": orig_crc, "command_json": bad_cmd }).to_string()).unwrap();
        let err = Session::open_with_recovery(tampered, "tampered", 10_000, 1_000).expect_err("tampered v1 must fail CRC");
        assert!(err.to_string().to_ascii_lowercase().contains("crc") || err.to_string().contains("checksum"), "got: {err}");
    }

    #[test]
    fn batch_manifest_v1_normalization_upgrades_commands_to_zero_warning_execution() {
        let mut manifest = json!({
            "schema": BATCH_SCHEMA_V1,
            "inputs": [{ "csv": "data.csv", "sheetId": "raw", "tableKind": "xy", "subcolumnMode": "replicate", "decimalSeparator": "." }],
            "commands": [
                { "command": "sheet.createData", "params": { "id": "d1", "name": "Assay", "archetype": "xy", "rows": 4, "cols": 1 } },
                { "method": "table.setXCells", "params": { "sheetId": "d1", "x": [1.0, 2.0, 3.0] } },
                { "method": "table.setCells", "params": { "sheetId": "d1", "cells": [{ "row": 0, "column": 0, "value": 2.0 }, { "row": 1, "column": 0, "value": 4.0 }, { "row": 2, "column": 0, "value": 6.0 }] } },
                { "cmd": "analysis.run", "params": { "id": "fit1", "source_sheet": "d1", "kind": "linear", "deming_model_ii": true } },
                { "cmd": "graph.create", "params": { "id": "g1", "source_sheet_id": "d1", "kind": "xy" } }
            ],
            "exports": [{ "out": "fit.csv", "sheetId": "fit1", "tabIndex": 0, "pdfVersion": "1.7", "ttfFont": "font.ttf" }]
        });

        assert!(!normalize_batch_manifest_v1_with_warnings(&mut manifest).expect("normalize batch").is_empty());

        let mut session = Session::new();
        let cancel = AtomicBool::new(false);
        for cmd_obj in manifest["commands"].as_array().unwrap() {
            let out = session.execute_with_caller(cmd_obj["cmd"].as_str().unwrap(), cmd_obj["params"].clone(), Caller::Cli, &cancel).unwrap();
            assert!(out.warnings.is_empty(), "normalized batch emitted warning: {:?}", out.warnings);
        }
        assert!(normalize_batch_manifest_v1(&mut manifest).is_ok());

        let mut plate_params = json!({ "sheetId": "plate1", "wells": [{ "type": "blank" }], "template": { "plateGeometry": "wells_96", "roles": [{ "kind": "blank" }] } });
        let _ = normalize_command_params_in_place("table.importPlateMap", &mut plate_params);
        assert_eq!(
            plate_params,
            json!({ "sheet_id": "plate1", "roles": [{ "role": "blank" }], "template": { "geometry": "wells_96", "wells": [{ "role": "blank" }] } })
        );
    }

    #[test]
    fn v10_migrated_ragged_and_empty_links_preserve_manual_cells_on_first_refresh() {
        use std::fs;

        use crate::common::{TempDir, cell_num};
        use curvebook_doc::{
            Cell, CellCoord, ImportFilterSpec, ImportLinkSpec, ImportPlacementSpec, LinkSource, LinkedDataRegion, SheetCellRange, SheetId,
        };
        use curvebook_format::zip::ZipWriter;
        use curvebook_format::{ZipArchive, save_project_bytes};

        let dir = TempDir::new("v10-link-mig");
        let ragged_csv = dir.child("ragged.csv");
        let empty_csv = dir.child("empty.csv");
        fs::write(&ragged_csv, "10,20\n30\n").unwrap();
        fs::write(&empty_csv, "").unwrap();

        let mut base = Session::new();
        ok_cmd(&mut base, "sheet.createData", json!({ "sheet_id": "d-rag", "kind": "column", "cols": 2, "rows": 2 }));
        ok_cmd(
            &mut base,
            "table.setCells",
            json!({
                "sheet_id": "d-rag",
                "edits": [
                    { "row": 0, "col": 0, "value": 10.0 },
                    { "row": 0, "col": 1, "value": 20.0 },
                    { "row": 1, "col": 0, "value": 30.0 },
                    { "row": 1, "col": 1, "value": 999.0 }
                ]
            }),
        );
        ok_cmd(&mut base, "sheet.createData", json!({ "sheet_id": "d-emp", "kind": "column", "cols": 1, "rows": 1 }));
        ok_cmd(&mut base, "table.setCell", json!({ "sheet_id": "d-emp", "row": 0, "col": 0, "value": 999.0 }));

        let mut doc = base.document().clone();
        doc.data_sheet_mut(&SheetId::new("d-rag")).unwrap().linked_regions.push(LinkedDataRegion {
            id: String::from("rag-link"),
            spec: ImportLinkSpec {
                source: LinkSource::ExternalDelimitedFile {
                    path: ragged_csv.to_string_lossy().into_owned(),
                    delimiter: ',',
                    decimal_separator: '.',
                    relative_path: None,
                },
                filter: ImportFilterSpec::default(),
                placement: ImportPlacementSpec::default(),
            },
            target_range: SheetCellRange::new(CellCoord::new(0, 0, 0), CellCoord::new(1, 1, 0)),
            provenance_summary: String::from("v10 ragged"),
            owned_cells: None,
            source_digest: None,
            record_source_constants: false,
        });
        doc.data_sheet_mut(&SheetId::new("d-emp")).unwrap().linked_regions.push(LinkedDataRegion {
            id: String::from("emp-link"),
            spec: ImportLinkSpec {
                source: LinkSource::ExternalDelimitedFile {
                    path: empty_csv.to_string_lossy().into_owned(),
                    delimiter: ',',
                    decimal_separator: '.',
                    relative_path: None,
                },
                filter: ImportFilterSpec::default(),
                placement: ImportPlacementSpec::default(),
            },
            target_range: SheetCellRange::new(CellCoord::new(0, 0, 0), CellCoord::new(0, 0, 0)),
            provenance_summary: String::from("v10 empty"),
            owned_cells: None,
            source_digest: None,
            record_source_constants: false,
        });

        // Synthesize a schema v9 archive ZIP lacking `owned_cells` fields.
        let v10_bytes = save_project_bytes(&doc).unwrap();
        let v10_zip = ZipArchive::from_bytes(&v10_bytes).unwrap();
        let mut manifest_val: Value = serde_json::from_slice(v10_zip.get("manifest.json").unwrap()).unwrap();
        manifest_val["schema_version"] = json!(9);
        let mut doc_val = serde_json::to_value(&doc).unwrap();
        doc_val["schema_version"] = json!(9);
        for ds in doc_val["data_sheets"].as_array_mut().unwrap() {
            for reg in ds["linked_regions"].as_array_mut().unwrap() {
                reg.as_object_mut().unwrap().remove("owned_cells");
            }
        }
        let doc_bytes = serde_json::to_vec(&doc_val).unwrap();
        let crc = doc_bytes.iter().fold(0xFFFF_FFFF_u32, |mut c, &b| {
            c ^= u32::from(b);
            for _ in 0..8 {
                c = if c & 1 != 0 { (c >> 1) ^ 0xEDB8_8320 } else { c >> 1 };
            }
            c
        }) ^ 0xFFFF_FFFF;
        manifest_val["document_crc32"] = json!(crc);
        let manifest_bytes = serde_json::to_vec(&manifest_val).unwrap();
        let mut zw = ZipWriter::new();
        for (name, bytes) in v10_zip.iter() {
            if name != "manifest.json" && name != "document.json" {
                zw.add_file(name, bytes.to_vec()).unwrap();
            }
        }
        zw.add_file("manifest.json", manifest_bytes).unwrap();
        zw.add_file("document.json", doc_bytes).unwrap();
        let zip_bytes = zw.finish().unwrap();
        let v9_path = dir.child("legacy-v9.curvebook");
        fs::write(&v9_path, &zip_bytes).unwrap();

        let mut reopened = Session::new();
        ok_cmd(&mut reopened, "project.open", json!({ "path": v9_path.to_string_lossy() }));

        // Save and reopen before refreshing to ensure the migrated marker persists across v10 saves.
        let v10_path = dir.child("migrated-v10.curvebook");
        ok_cmd(&mut reopened, "project.save", json!({ "path": v10_path.to_string_lossy() }));
        let mut after_resave = Session::new();
        ok_cmd(&mut after_resave, "project.open", json!({ "path": v10_path.to_string_lossy() }));

        let recalc = ok_cmd(
            &mut after_resave,
            "project.recalculate",
            json!({
                "include_external_links": true,
                "authorized_external_paths": [ragged_csv.to_string_lossy(), empty_csv.to_string_lossy()]
            }),
        );
        assert!(!recalc.warnings.is_empty(), "expected preservation warning on first migrated refresh");
        assert_eq!(cell_num(&after_resave, "d-rag", 1, 1, 0), Some(999.0));
        assert_eq!(cell_num(&after_resave, "d-rag", 0, 1, 0), Some(20.0));
        assert_eq!(cell_num(&after_resave, "d-rag", 1, 0, 0), Some(30.0));
        assert_eq!(cell_num(&after_resave, "d-emp", 0, 0, 0), Some(999.0));

        // Manual cell (1,1) in d-rag is now editable and outside the recorded sparse footprint.
        ok_cmd(&mut after_resave, "table.setCell", json!({ "sheet_id": "d-rag", "row": 1, "col": 1, "value": 888.0 }));
        assert_eq!(cell_num(&after_resave, "d-rag", 1, 1, 0), Some(888.0));
        let _ = Cell::empty();
    }
}

#[test]
fn saved_legacy_default_projects_reopen_and_rerun_identically_across_schema_versions() {
    use curvebook_doc::{CURRENT_SCHEMA_VERSION, ErrorBarMetric, OneWayMethod, TwoGroupMethod};
    use curvebook_format::ZipWriter;

    let mut session = Session::new();
    session.execute("sheet.createData", json!({ "sheet_id": "d-col", "title": "Legacy Groups", "kind": "column", "cols": 3, "rows": 5 })).unwrap();
    let cols = [[10.0, 11.2, 9.8, 10.5, 11.0], [14.2, 15.1, 13.9, 14.8, 15.3], [20.1, 21.4, 19.7, 20.8, 21.2]];
    for (c_idx, vals) in cols.into_iter().enumerate() {
        for (r_idx, v) in vals.into_iter().enumerate() {
            session.execute("table.setCell", json!({ "sheet_id": "d-col", "row": r_idx, "col": c_idx, "value": v })).unwrap();
        }
    }
    session
        .execute("stats.run", json!({ "sheet_id": "res-tg", "source_sheet_id": "d-col", "kind": "unpaired_t", "selected_data_sets": [0, 1] }))
        .unwrap();
    session
        .execute(
            "stats.run",
            json!({ "sheet_id": "res-anova", "source_sheet_id": "d-col", "kind": "ordinary_one_way_anova", "multiplicity": "None" }),
        )
        .unwrap();
    session.execute("graph.create", json!({ "sheet_id": "g-col", "data_sheet_id": "d-col", "option_id": "col.bar_replicates" })).unwrap();
    session
        .execute("graph.setKind", json!({ "sheet_id": "g-col", "kind": "column", "option_id": "col.bar_replicates", "error_bar_metric": "sd" }))
        .unwrap();

    let orig_tg_scalars = session.document().result_sheet(&SheetId::new("res-tg")).unwrap().scalars.clone();
    let orig_anova_scalars = session.document().result_sheet(&SheetId::new("res-anova")).unwrap().scalars.clone();
    let orig_bytes = save_project_bytes(session.document()).unwrap();

    let dir = TempDir::new("legacy-reopen-rerun");
    for schema_ver in 9..=CURRENT_SCHEMA_VERSION {
        let zip = ZipArchive::from_bytes(&orig_bytes).unwrap();
        let mut doc_val: serde_json::Value = serde_json::from_slice(zip.get("document.json").unwrap()).unwrap();
        doc_val["schema_version"] = json!(schema_ver);
        let doc_bytes = serde_json::to_vec(&doc_val).unwrap();
        let mut manifest_val: serde_json::Value = serde_json::from_slice(zip.get("manifest.json").unwrap()).unwrap();
        manifest_val["schema_version"] = json!(schema_ver);
        let crc = doc_bytes.iter().fold(0xFFFF_FFFF_u32, |mut c, &b| {
            c ^= u32::from(b);
            for _ in 0..8 {
                c = if c & 1 != 0 { (c >> 1) ^ 0xEDB8_8320 } else { c >> 1 };
            }
            c
        }) ^ 0xFFFF_FFFF;
        manifest_val["document_crc32"] = json!(crc);
        let mut zw = ZipWriter::new();
        for (name, payload) in zip.iter() {
            if name != "manifest.json" && name != "document.json" {
                zw.add_file(name, payload.to_vec()).unwrap();
            }
        }
        zw.add_file("manifest.json", serde_json::to_vec(&manifest_val).unwrap()).unwrap();
        zw.add_file("document.json", doc_bytes).unwrap();
        let path = dir.child(&format!("legacy-v{schema_ver}.curvebook"));
        fs::write(&path, zw.finish().unwrap()).unwrap();

        let mut reopened = Session::new().with_path_policy(ExternalPathPolicy::workdir(dir.path()).unwrap());
        reopened.execute("project.open", json!({ "path": path.file_name().unwrap().to_string_lossy() })).unwrap();

        // Stored methods, error bars, and cached results match identically on reopen.
        let tg = reopened.document().result_sheet(&SheetId::new("res-tg")).unwrap();
        assert!(matches!(tg.analysis.kind, AnalysisKind::TwoGroupComparison(ref s) if s.method == TwoGroupMethod::UnpairedT));
        assert_eq!(tg.scalars, orig_tg_scalars, "schema v{schema_ver}: cached two-group scalars changed on reopen");

        let anova = reopened.document().result_sheet(&SheetId::new("res-anova")).unwrap();
        assert!(matches!(
            anova.analysis.kind,
            AnalysisKind::OneWayAnova(ref s) if s.method == OneWayMethod::OrdinaryAnova && s.multiplicity.method == MultiplicityMethod::None
        ));
        assert_eq!(anova.scalars, orig_anova_scalars, "schema v{schema_ver}: cached ANOVA scalars changed on reopen");

        let graph = reopened.document().graph_sheet(&SheetId::new("g-col")).unwrap();
        assert!(graph.spec.series.iter().all(|s| s.y_error_bars.is_some_and(|eb| eb.metric == ErrorBarMetric::Sd)));

        // Deterministic rerun produces identical outputs on the same platform.
        reopened.execute("analysis.run", json!({ "sheet_id": "res-tg" })).unwrap();
        reopened.execute("analysis.run", json!({ "sheet_id": "res-anova" })).unwrap();
        assert_eq!(
            reopened.document().result_sheet(&SheetId::new("res-tg")).unwrap().scalars,
            orig_tg_scalars,
            "schema v{schema_ver}: rerun two-group scalars diverged"
        );
        assert_eq!(
            reopened.document().result_sheet(&SheetId::new("res-anova")).unwrap().scalars,
            orig_anova_scalars,
            "schema v{schema_ver}: rerun ANOVA scalars diverged"
        );
    }
}

#[test]
fn headless_default_commands_use_canonical_defaults_and_echo_resolved_settings() {
    use curvebook_doc::{ErrorBarSpec, OneWayAnovaSpec, TwoGroupSpec};

    let mut session = Session::new();
    session.execute("sheet.createData", json!({ "sheet_id": "d-def", "title": "Defaults", "kind": "column", "cols": 3, "rows": 4 })).unwrap();
    for (c_idx, base) in [10.0_f64, 14.0, 20.0].into_iter().enumerate() {
        for r_idx in 0..4 {
            session.execute("table.setCell", json!({ "sheet_id": "d-def", "row": r_idx, "col": c_idx, "value": base + r_idx as f64 * 0.5 })).unwrap();
        }
    }

    let expected_tg_method = serde_json::to_value(TwoGroupSpec::default().method).unwrap();
    let tg_out = session
        .execute("stats.run", json!({ "sheet_id": "r-tg", "source_sheet_id": "d-def", "kind": "t_test", "selected_data_sets": [0, 1] }))
        .unwrap();
    assert_eq!(tg_out.payload["method"], expected_tg_method, "`stats.run` with `kind: t_test` must echo canonical TwoGroupSpec::default().method");

    let expected_anova = OneWayAnovaSpec::default();
    let expected_anova_method = serde_json::to_value(expected_anova.method).unwrap();
    let expected_anova_mult = serde_json::to_value(&expected_anova.multiplicity).unwrap();
    let anova_out = session.execute("stats.run", json!({ "sheet_id": "r-anova", "source_sheet_id": "d-def", "kind": "one_way_anova" })).unwrap();
    assert_eq!(anova_out.payload["method"], expected_anova_method);
    assert_eq!(anova_out.payload["multiplicity"], expected_anova_mult);

    // Omitting `kind` on a Column table also resolves to canonical OneWayAnovaSpec::default() and echoes it.
    let inferred_out = session.execute("analysis.run", json!({ "sheet_id": "r-inferred", "source_sheet_id": "d-def" })).unwrap();
    assert_eq!(inferred_out.payload["method"], expected_anova_method);
    assert_eq!(inferred_out.payload["multiplicity"], expected_anova_mult);

    // Graph creation, initialization, and kind-setting echo resolved error_bar_metric from ErrorBarSpec::default().
    let expected_eb = serde_json::to_value(ErrorBarSpec::default().metric).unwrap();
    let g_create =
        session.execute("graph.create", json!({ "sheet_id": "g-def", "data_sheet_id": "d-def", "option_id": "col.bar_replicates" })).unwrap();
    assert_eq!(g_create.payload["error_bar_metric"], expected_eb);

    let g_init = session.execute("graph.initialize", json!({ "sheet_id": "g-def", "option_id": "col.bar_replicates" })).unwrap();
    assert_eq!(g_init.payload["error_bar_metric"], expected_eb);

    let g_kind = session.execute("graph.setKind", json!({ "sheet_id": "g-def", "kind": "column", "option_id": "col.bar_replicates" })).unwrap();
    assert_eq!(g_kind.payload["error_bar_metric"], expected_eb);

    let g_none = session
        .execute("graph.setKind", json!({ "sheet_id": "g-def", "kind": "column", "option_id": "col.bar_replicates", "error_bar_metric": "none" }))
        .unwrap();
    assert!(g_none.payload["error_bar_metric"].is_null(), "explicit error_bar_metric: none must echo null");
}

#[test]
fn resampling_paths_record_explicit_rng_seed_and_rerun_deterministically() {
    use curvebook_doc::RuntimePValueMethod;

    let mut session = Session::new();

    // 1. Fisher R x C Monte Carlo permutation records seed in RuntimePValueMethod and methods_report.
    session.execute("sheet.createData", json!({ "sheet_id": "d-cont", "title": "RxC", "kind": "contingency", "cols": 3, "rows": 2 })).unwrap();
    for (r, row) in [[12.0, 5.0, 2.0], [3.0, 9.0, 11.0]].into_iter().enumerate() {
        for (c, v) in row.into_iter().enumerate() {
            session.execute("table.setCell", json!({ "sheet_id": "d-cont", "row": r, "col": c, "value": v })).unwrap();
        }
    }
    session.execute("stats.run", json!({ "sheet_id": "r-fisher", "source_sheet_id": "d-cont", "kind": "fisher_exact" })).unwrap();
    let fisher_rs = session.document().result_sheet(&SheetId::new("r-fisher")).unwrap();
    let fisher_seed = curvebook_stats::categorical::FISHER_RXC_MONTE_CARLO_SEED;
    assert_eq!(
        fisher_rs.runtime_p_value_method(),
        Some(&RuntimePValueMethod::MonteCarloPermutation {
            evaluations: curvebook_stats::categorical::FISHER_RXC_MONTE_CARLO_DRAWS as u64,
            seed: Some(fisher_seed),
        })
    );
    let fisher_report = curvebook_engine::methods_report::generate_methods_report(
        session.document(),
        &SheetId::new("r-fisher"),
        curvebook_engine::methods_report::ReportFormat::PlainText,
    )
    .unwrap();
    assert!(fisher_report.contains(&fisher_seed.to_string()), "Fisher RxC methods report must include RNG seed:\n{fisher_report}");
    let fisher_scalars_1 = fisher_rs.scalars.clone();
    session.execute("analysis.run", json!({ "sheet_id": "r-fisher" })).unwrap();
    assert_eq!(session.document().result_sheet(&SheetId::new("r-fisher")).unwrap().scalars, fisher_scalars_1);

    // 2. Brunner-Munzel Monte Carlo permutation WITH OMITTED seed still records actual default seed in result and methods_report.
    session.execute("sheet.createData", json!({ "sheet_id": "d-bm", "title": "BM", "kind": "column", "cols": 2, "rows": 12 })).unwrap();
    for r in 0..12 {
        session.execute("table.setCell", json!({ "sheet_id": "d-bm", "row": r, "col": 0, "value": 10.0 + r as f64 })).unwrap();
        session.execute("table.setCell", json!({ "sheet_id": "d-bm", "row": r, "col": 1, "value": 13.5 + r as f64 })).unwrap();
    }
    session
        .execute(
            "stats.run",
            json!({ "sheet_id": "r-bm", "source_sheet_id": "d-bm", "kind": "brunner_munzel", "permutation_p": true, "permutation_count": 200 }),
        )
        .unwrap();
    let bm_rs = session.document().result_sheet(&SheetId::new("r-bm")).unwrap();
    let bm_seed = match bm_rs.runtime_p_value_method() {
        Some(RuntimePValueMethod::MonteCarloPermutation { seed: Some(s), .. }) => *s,
        other => panic!("expected MonteCarloPermutation with Some(seed), got {other:?}"),
    };
    let bm_report = curvebook_engine::methods_report::generate_methods_report(
        session.document(),
        &SheetId::new("r-bm"),
        curvebook_engine::methods_report::ReportFormat::PlainText,
    )
    .unwrap();
    assert!(bm_report.contains(&bm_seed.to_string()), "Brunner-Munzel methods report must include default RNG seed:\n{bm_report}");
    let bm_scalars_1 = bm_rs.scalars.clone();
    session.execute("analysis.run", json!({ "sheet_id": "r-bm" })).unwrap();
    assert_eq!(session.document().result_sheet(&SheetId::new("r-bm")).unwrap().scalars, bm_scalars_1);

    // 3. K-means++ clustering + Gap statistic records KMeansSeed scalar and methods_report seed.
    session.execute("sheet.createData", json!({ "sheet_id": "d-mv", "title": "MV", "kind": "multiple_variables", "cols": 3, "rows": 8 })).unwrap();
    for (r, row) in
        [[1.0, 1.2, 0.9], [1.1, 0.8, 1.0], [0.9, 1.1, 1.2], [1.2, 1.0, 0.8], [8.0, 8.1, 7.9], [8.2, 7.8, 8.1], [7.9, 8.2, 8.0], [8.1, 8.0, 8.2]]
            .into_iter()
            .enumerate()
    {
        for (c, v) in row.into_iter().enumerate() {
            session.execute("table.setCell", json!({ "sheet_id": "d-mv", "row": r, "col": c, "value": v })).unwrap();
        }
    }
    session.execute("stats.run", json!({ "sheet_id": "r-km", "source_sheet_id": "d-mv", "kind": "clustering", "k_means_k": 2 })).unwrap();
    let km_rs = session.document().result_sheet(&SheetId::new("r-km")).unwrap();
    let km_seed = curvebook_stats::multivariate::KMEANS_DEFAULT_SEED;
    assert_eq!(km_rs.lookup_scalar("KMeansSeed", None), Some(km_seed as f64));
    let km_report = curvebook_engine::methods_report::generate_methods_report(
        session.document(),
        &SheetId::new("r-km"),
        curvebook_engine::methods_report::ReportFormat::PlainText,
    )
    .unwrap();
    assert!(km_report.contains(&km_seed.to_string()), "Clustering methods report must include KMeans RNG seed:\n{km_report}");
    let km_scalars_1 = km_rs.scalars.clone();
    session.execute("analysis.run", json!({ "sheet_id": "r-km" })).unwrap();
    assert_eq!(session.document().result_sheet(&SheetId::new("r-km")).unwrap().scalars, km_scalars_1);
}

#[test]
fn graph_apply_style_from_preserves_vs_resets_overrides_and_copies_missed_fields() {
    use curvebook_doc::{
        AxisSpec, ColorChannelMapping, ColorScale, DataSheet, ErrorBarSpec, FigureStyle, GraphSheet, LegendMode, MultipleVariablesTable,
        PointStyleOverride, ProjectDocument, SheetId, SubcolumnMode, TableArchetype, TickLabelFormat, XyTable,
    };
    use curvebook_palette::{ColorRamp, ColormapId, LineDashStyle, MarkerShape, PaletteId, Rgba8};

    let mut doc = ProjectDocument::new("ApplyStyleComplete").unwrap();
    let mut xy = XyTable::new(SubcolumnMode::RawReplicates(2), 2, 3).unwrap();
    for r in 0..3 {
        xy.set_x_cell(r, curvebook_doc::Cell::number((r + 1) as f64)).unwrap();
        xy.data_sets[0].cells[r][0] = curvebook_doc::Cell::number((r + 2) as f64);
        xy.data_sets[1].cells[r][0] = curvebook_doc::Cell::number((r + 4) as f64);
    }
    let ds_xy = DataSheet::new("d-xy", "XY", TableArchetype::Xy(xy)).unwrap();
    doc.add_data_sheet(ds_xy.clone()).unwrap();

    let mut donor = GraphSheet::new_uninitialized_for_data("g-donor", &ds_xy).unwrap();
    donor.spec.palette = PaletteId::PaulTolVibrant;
    donor.spec.x_axis.gap_width_pt = 9.5;
    donor.spec.x_axis.tick_format = TickLabelFormat::ScientificE;
    donor.spec.x_axis.tick_angle_deg = 45.0;
    donor.spec.y_axis.stroke_width_pt = 1.6;
    donor.spec.y_axis.tick_format = TickLabelFormat::EngineeringSi;
    let mut donor_y2 = AxisSpec::linear("Y2");
    donor_y2.stroke_width_pt = 2.1;
    donor_y2.tick_angle_deg = 30.0;
    donor.spec.y2_axis = Some(donor_y2);
    donor.spec.legend.mode = LegendMode::LegendOnly;
    donor.spec.legend.position_pt = Some((120.0, 48.0));
    donor.spec.figure_style.marker_role.shape_cycle = Some(vec![MarkerShape::Diamond, MarkerShape::TriangleDown]);
    donor.spec.series[0].y_error_bars = Some(ErrorBarSpec {
        dash_style: Some(LineDashStyle::Dashed),
        stroke_width_pt: Some(2.0),
        cap_width_pt: Some(7.0),
        ..ErrorBarSpec::default()
    });
    donor.spec.series[0].x_error_bars = Some(ErrorBarSpec {
        dash_style: Some(LineDashStyle::Dotted),
        stroke_width_pt: Some(1.8),
        cap_width_pt: Some(6.0),
        ..ErrorBarSpec::default()
    });

    let mut target = GraphSheet::new_uninitialized_for_data("g-target", &ds_xy).unwrap();
    target.spec.y2_axis = Some(AxisSpec::linear("Right Y"));
    // Explicit per-series y_error_bars override + default inheriting x_error_bars + point override.
    target.spec.series[0].y_error_bars = Some(ErrorBarSpec { stroke_width_pt: Some(0.65), cap_width_pt: Some(2.5), ..ErrorBarSpec::default() });
    target.spec.series[0].x_error_bars = Some(ErrorBarSpec::default());
    target.spec.point_overrides.push(PointStyleOverride { series_index: 0, point_index: 0, size_pt: Some(8.5), ..PointStyleOverride::default() });

    // Also test Continuous color ramp cloning on Multivariate graphs.
    let mv_tbl = MultipleVariablesTable::new(3, 4).unwrap();
    let ds_mv = DataSheet::new("d-mv", "MV", TableArchetype::MultipleVariables(mv_tbl)).unwrap();
    doc.add_data_sheet(ds_mv.clone()).unwrap();
    let mut mv_donor = GraphSheet::new_uninitialized_for_data("g-mv-donor", &ds_mv).unwrap();
    mv_donor.spec.multivariate.as_mut().unwrap().color = ColorChannelMapping::Continuous {
        column: 2,
        ramp: ColorRamp::Named { id: ColormapId::Plasma, reversed: false },
        domain_clamp: Some((0.0, 10.0)),
        scale: ColorScale::Linear,
        color_bins: Some(6),
        lowclip: Some(Rgba8::rgb(10, 20, 30)),
        highclip: Some(Rgba8::rgb(240, 220, 180)),
        nan_color: Some(Rgba8::rgb(128, 128, 128)),
        center: None,
    };
    let mut mv_target = GraphSheet::new_uninitialized_for_data("g-mv-target", &ds_mv).unwrap();
    mv_target.spec.multivariate.as_mut().unwrap().color = ColorChannelMapping::Continuous {
        column: 2,
        ramp: ColorRamp::Named { id: ColormapId::Viridis, reversed: false },
        domain_clamp: Some((-5.0, 5.0)),
        scale: ColorScale::Linear,
        color_bins: None,
        lowclip: None,
        highclip: None,
        nan_color: None,
        center: None,
    };

    doc.add_graph_sheet(donor).unwrap();
    doc.add_graph_sheet(target).unwrap();
    doc.add_graph_sheet(mv_donor).unwrap();
    doc.add_graph_sheet(mv_target).unwrap();
    let mut session = Session::from_document(doc);

    // 1. Default call (`reset_target_overrides` omitted): missed fields copied, explicit overrides preserved.
    let out_keep = session.execute("graph.applyStyleFrom", json!({ "sheet_id": "g-target", "donor_sheet_id": "g-donor" })).unwrap();
    assert!(out_keep.payload["preserved_override_count"].as_u64().unwrap() >= 2);
    assert_eq!(out_keep.payload["reset_override_count"], json!(0));
    let tgt = &session.document().graph_sheet(&SheetId::new("g-target")).unwrap().spec;
    assert!((tgt.x_axis.gap_width_pt - 9.5).abs() < 1e-9);
    assert_eq!(tgt.x_axis.tick_format, TickLabelFormat::ScientificE);
    assert!((tgt.x_axis.tick_angle_deg - 45.0).abs() < 1e-9);
    assert!((tgt.y2_axis.as_ref().unwrap().stroke_width_pt - 2.1).abs() < 1e-9);
    assert!((tgt.y2_axis.as_ref().unwrap().tick_angle_deg - 30.0).abs() < 1e-9);
    assert_eq!(tgt.legend.mode, LegendMode::LegendOnly);
    assert_eq!(tgt.legend.position_pt, Some((120.0, 48.0)));
    assert_eq!(tgt.figure_style.marker_role.shape_cycle.as_deref(), Some([MarkerShape::Diamond, MarkerShape::TriangleDown].as_slice()));
    // Inheriting x_error_bars adopted donor style, while explicit y_error_bars override + point_overrides were preserved.
    assert_eq!(tgt.series[0].x_error_bars.unwrap().dash_style, Some(LineDashStyle::Dotted));
    assert_eq!(tgt.series[0].y_error_bars.unwrap().stroke_width_pt, Some(0.65));
    assert_eq!(tgt.point_overrides.len(), 1);

    // 2. Explicit `reset_target_overrides: true`: resets overrides and adopts donor y_error_bars; undo restores them.
    let out_reset = session
        .execute("graph.applyStyleFrom", json!({ "sheet_id": "g-target", "donor_sheet_id": "g-donor", "reset_target_overrides": true }))
        .unwrap();
    assert!(out_reset.payload["reset_override_count"].as_u64().unwrap() >= 2);
    assert_eq!(out_reset.payload["preserved_override_count"], json!(0));
    let tgt_reset = &session.document().graph_sheet(&SheetId::new("g-target")).unwrap().spec;
    assert_eq!(tgt_reset.series[0].y_error_bars.unwrap().dash_style, Some(LineDashStyle::Dashed));
    assert_eq!(tgt_reset.series[0].y_error_bars.unwrap().cap_width_pt, Some(7.0));
    assert!(tgt_reset.point_overrides.is_empty());

    session.execute("edit.undo", json!({})).unwrap();
    assert_eq!(session.document().graph_sheet(&SheetId::new("g-target")).unwrap().spec.point_overrides.len(), 1);

    // 3. Multivariate Continuous ramp visual settings copied while preserving target data clamp bounds.
    session.execute("graph.applyStyleFrom", json!({ "sheet_id": "g-mv-target", "donor_sheet_id": "g-mv-donor" })).unwrap();
    let mv_color = &session.document().graph_sheet(&SheetId::new("g-mv-target")).unwrap().spec.multivariate.as_ref().unwrap().color;
    match mv_color {
        ColorChannelMapping::Continuous { ramp, domain_clamp, color_bins, lowclip, highclip, nan_color, .. } => {
            assert_eq!(*ramp, ColorRamp::Named { id: ColormapId::Plasma, reversed: false });
            assert_eq!(*domain_clamp, Some((-5.0, 5.0)));
            assert_eq!(*color_bins, Some(6));
            assert_eq!(*lowclip, Some(Rgba8::rgb(10, 20, 30)));
            assert_eq!(*highclip, Some(Rgba8::rgb(240, 220, 180)));
            assert_eq!(*nan_color, Some(Rgba8::rgb(128, 128, 128)));
        }
        other => panic!("expected Continuous color mapping, got {other:?}"),
    }
    let _ = FigureStyle::unified_v1();
}

#[test]
fn graph_update_figure_style_upgrades_layouts_multivariate_error_bars_and_annotations() {
    use curvebook_doc::{
        AnnotationShapeKind, DataSheet, ErrorBarSpec, FigureStyle, FigureStyleProfile, GraphAnnotation, GraphSheet, JournalWidthPreset, LayoutSheet,
        LayoutSpec, MultipleVariablesTable, MultivariatePlotMode, ProjectDocument, RectPt, SheetId, TableArchetype,
    };
    use curvebook_palette::{LineDashStyle, Rgba8};

    let mut doc = ProjectDocument::new("UpgradeLayoutsAndAnns").unwrap();
    let mv_tbl = MultipleVariablesTable::new(2, 4).unwrap();
    let ds = DataSheet::new("d-mv", "MV", TableArchetype::MultipleVariables(mv_tbl)).unwrap();
    doc.add_data_sheet(ds.clone()).unwrap();

    let mut gs = GraphSheet::new_uninitialized_for_data("g-leg-mv", &ds).unwrap();
    gs.spec.figure_style = FigureStyle::legacy_v1();
    let gdo = gs.spec.series[0].gdo.clone();
    gs.spec.multivariate.as_mut().unwrap().plot_mode =
        MultivariatePlotMode::CategoricalSummary { gdo, y_error_bars: Some(ErrorBarSpec { stroke_width_pt: Some(2.2), ..ErrorBarSpec::default() }) };
    gs.spec.annotations = vec![
        GraphAnnotation::Shape {
            kind: AnnotationShapeKind::Rectangle,
            bounds_pt: RectPt::new(20.0, 20.0, 40.0, 20.0),
            stroke_color: Rgba8::BLACK,
            stroke_width_pt: 2.5,
            fill_color: None,
            dash: LineDashStyle::Solid,
        },
        GraphAnnotation::LineOrArrow {
            start_pt: (10.0, 10.0),
            end_pt: (50.0, 50.0),
            arrowhead: true,
            color: Rgba8::BLACK,
            width_pt: Some(2.25),
            dash: LineDashStyle::Solid,
        },
    ];
    doc.add_graph_sheet(gs).unwrap();

    let mut l_leg = LayoutSpec::from_preset(JournalWidthPreset::SingleColumn85Mm);
    l_leg.style_profile = FigureStyleProfile::LegacyV1;
    let mut l_leg2 = LayoutSpec::from_preset(JournalWidthPreset::DoubleColumn174Mm);
    l_leg2.style_profile = FigureStyleProfile::LegacyV1;
    let l_uni = LayoutSpec::from_preset(JournalWidthPreset::SingleColumn85Mm);
    doc.add_layout_sheet(LayoutSheet::new("ls-leg-1", "Legacy Layout 1", l_leg).unwrap()).unwrap();
    doc.add_layout_sheet(LayoutSheet::new("ls-leg-2", "Legacy Layout 2", l_leg2).unwrap()).unwrap();
    doc.add_layout_sheet(LayoutSheet::new("ls-uni", "Unified Layout", l_uni).unwrap()).unwrap();

    let mut session = Session::from_document(doc);

    // 1. Single LayoutSheet upgrade via sheet_id + undo/redo.
    let out_ls = session.execute("graph.updateFigureStyle", json!({ "sheet_id": "ls-leg-1" })).unwrap();
    assert!(out_ls.mutated);
    assert_eq!(out_ls.payload["updated_layout_ids"], json!(["ls-leg-1"]));
    assert_eq!(out_ls.payload["updated_sheet_ids"], json!(["ls-leg-1"]));
    assert_eq!(session.document().layout_sheet(&SheetId::new("ls-leg-1")).unwrap().spec.style_profile, FigureStyleProfile::UnifiedV1);
    assert_eq!(session.document().layout_sheet(&SheetId::new("ls-leg-2")).unwrap().spec.style_profile, FigureStyleProfile::LegacyV1);

    session.execute("edit.undo", json!({})).unwrap();
    assert_eq!(session.document().layout_sheet(&SheetId::new("ls-leg-1")).unwrap().spec.style_profile, FigureStyleProfile::LegacyV1);

    // 2. `all_graphs: true` upgrades legacy graphs AND legacy layouts while counting preserved overrides.
    let out_all = session.execute("graph.updateFigureStyle", json!({ "all_graphs": true })).unwrap();
    assert!(out_all.mutated);
    assert_eq!(out_all.payload["updated_layout_ids"], json!(["ls-leg-1", "ls-leg-2"]));
    assert_eq!(out_all.payload["skipped_layout_ids"], json!(["ls-uni"]));
    assert_eq!(out_all.payload["updated_sheet_ids"], json!(["g-leg-mv", "ls-leg-1", "ls-leg-2"]));
    // 3 preserved overrides: MV CategoricalSummary y_error_bars (2.2), Shape stroke_width_pt (2.5), LineOrArrow width_pt (2.25).
    assert_eq!(out_all.payload["preserved_override_count"], json!(3));
    assert_eq!(session.document().graph_sheet(&SheetId::new("g-leg-mv")).unwrap().spec.figure_style.profile, FigureStyleProfile::UnifiedV1);
    assert_eq!(session.document().layout_sheet(&SheetId::new("ls-leg-2")).unwrap().spec.style_profile, FigureStyleProfile::UnifiedV1);
}

fn build_pr2_defaults_fixture_doc() -> ProjectDocument {
    use curvebook_doc::{Cell, ColumnDesignHint, ColumnTable, DataSheet, GroupedTable, SubcolumnMode, TableArchetype, ThreeWayColumnGrouping};

    let mut doc = ProjectDocument::new("PR2 Defaults & Saved Reopen").unwrap();

    // Column table for one-way ANOVA.
    let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 3, 5).unwrap();
    for (c, vals) in [(0, [10.0, 11.2, 9.8, 10.5, 10.9]), (1, [14.0, 16.5, 13.2, 15.8, 14.9]), (2, [21.0, 24.5, 19.0, 22.8, 23.1])] {
        for (r, v) in vals.into_iter().enumerate() {
            col.data_sets[c].cells[r][0] = Cell::number(v);
        }
    }
    doc.add_data_sheet(DataSheet::new("col-ow", "Column Groups", TableArchetype::Column(col)).unwrap()).unwrap();

    // 2x3 Grouped table for row tests and 2-way RM ANOVA.
    let mut grp2 = GroupedTable::new(SubcolumnMode::RawReplicates(4), 2, 3).unwrap();
    grp2.row_titles = vec![String::from("T1"), String::from("T2"), String::from("T3")];
    grp2.data_sets[0].title = String::from("Ctrl");
    grp2.data_sets[1].title = String::from("Drug");
    let g2_vals: [[[f64; 4]; 2]; 3] = [
        [[10.0, 10.5, 9.5, 10.2], [11.0, 14.0, 18.0, 22.0]],
        [[12.0, 12.2, 11.8, 12.1], [15.0, 20.0, 25.0, 31.0]],
        [[13.0, 13.4, 12.8, 13.1], [19.0, 26.0, 33.0, 41.0]],
    ];
    for (r, row) in g2_vals.iter().enumerate() {
        for (c, reps) in row.iter().enumerate() {
            for (s, &v) in reps.iter().enumerate() {
                grp2.data_sets[c].cells[r][s] = Cell::number(v);
            }
        }
    }
    doc.add_data_sheet(DataSheet::new("grp-2way", "Grouped 2Way", TableArchetype::Grouped(grp2)).unwrap()).unwrap();

    // 2x2x3 Grouped table for 3-way RM ANOVA via three_way_rm_factors.
    let mut grp3 = GroupedTable::new(SubcolumnMode::RawReplicates(4), 4, 3).unwrap();
    grp3.three_way_grouping = Some(ThreeWayColumnGrouping {
        factor_1_name: String::from("Drug"),
        factor_1_levels: [String::from("Ctrl"), String::from("Active")],
        factor_2_name: String::from("Sex"),
        factor_2_levels: [String::from("F"), String::from("M")],
    });
    grp3.row_factor_title = String::from("Time");
    grp3.row_titles = vec![String::from("T1"), String::from("T2"), String::from("T3")];
    for (c, ds) in grp3.data_sets.iter_mut().enumerate() {
        for (r, row) in ds.cells.iter_mut().enumerate() {
            for (s, cell) in row.iter_mut().enumerate() {
                let v = 10.0 + (r as f64) * 3.0 + (c as f64) * 2.0 + (s as f64) * 1.1 + (((r * 3 + c + s) % 4) as f64) * 0.4;
                *cell = Cell::number(v);
            }
        }
    }
    doc.add_data_sheet(DataSheet::new("grp-3way", "Grouped 3Way", TableArchetype::Grouped(grp3)).unwrap()).unwrap();
    doc
}

#[test]
fn analysis_defaults_command_gg_and_update_params() {
    use curvebook_doc::{RepeatedMeasuresDesign, RmSphericityCorrection};

    let mut session = Session::from_document(build_pr2_defaults_fixture_doc());

    session.execute("analysis.run", json!({ "sheet_id": "new-row", "source_sheet_id": "grp-2way", "kind": "multiple_row_t_tests" })).unwrap();
    assert!(matches!(
        session.document().result_sheet(&SheetId::new("new-row")).unwrap().analysis.kind,
        AnalysisKind::MultipleRowTTests(ref s) if !s.assume_equal_sd
    ));

    session.execute("analysis.run", json!({ "sheet_id": "new-ow", "source_sheet_id": "col-ow", "kind": "one_way_anova" })).unwrap();
    assert!(matches!(
        session.document().result_sheet(&SheetId::new("new-ow")).unwrap().analysis.kind,
        AnalysisKind::OneWayAnova(ref s) if s.compute_effect_sizes
    ));

    session
        .execute(
            "analysis.run",
            json!({ "sheet_id": "new-rm2-gg", "source_sheet_id": "grp-2way", "kind": "two_way_anova", "repeated_measures": "row_factor_matched" }),
        )
        .unwrap();
    assert!(matches!(
        session.document().result_sheet(&SheetId::new("new-rm2-gg")).unwrap().analysis.kind,
        AnalysisKind::FactorialAnova(ref s)
            if s.repeated_measures == RepeatedMeasuresDesign::RowFactorMatched
                && s.sphericity_correction == RmSphericityCorrection::GreenhouseGeisser
    ));

    session
        .execute(
            "analysis.run",
            json!({
                "sheet_id": "new-rm2-none",
                "source_sheet_id": "grp-2way",
                "kind": "two_way_anova",
                "repeated_measures": "row_factor_matched",
                "sphericity_correction": "none"
            }),
        )
        .unwrap();
    assert!(matches!(
        session.document().result_sheet(&SheetId::new("new-rm2-none")).unwrap().analysis.kind,
        AnalysisKind::FactorialAnova(ref s) if s.sphericity_correction == RmSphericityCorrection::None
    ));

    session
        .execute(
            "analysis.run",
            json!({
                "sheet_id": "new-rm2-hf",
                "source_sheet_id": "grp-2way",
                "kind": "two_way_anova",
                "repeated_measures": "row_factor_matched",
                "sphericity_correction": "huynh_feldt"
            }),
        )
        .unwrap();
    assert!(matches!(
        session.document().result_sheet(&SheetId::new("new-rm2-hf")).unwrap().analysis.kind,
        AnalysisKind::FactorialAnova(ref s) if s.sphericity_correction == RmSphericityCorrection::HuynhFeldt
    ));

    // Three-way RM via three_way_rm_factors gets GG by default.
    session
        .execute(
            "analysis.run",
            json!({
                "sheet_id": "new-rm3-gg",
                "source_sheet_id": "grp-3way",
                "kind": "three_way_anova",
                "three_way_rm_factors": [false, false, true]
            }),
        )
        .unwrap();
    assert!(matches!(
        session.document().result_sheet(&SheetId::new("new-rm3-gg")).unwrap().analysis.kind,
        AnalysisKind::FactorialAnova(ref s)
            if s.three_way_rm_factors == Some([false, false, true])
                && s.sphericity_correction == RmSphericityCorrection::GreenhouseGeisser
    ));

    // Switching RM back to None via updateParams clears GG back to None.
    session.execute("analysis.updateParams", json!({ "sheet_id": "new-rm2-gg", "repeated_measures": "none" })).unwrap();
    assert!(matches!(
        session.document().result_sheet(&SheetId::new("new-rm2-gg")).unwrap().analysis.kind,
        AnalysisKind::FactorialAnova(ref s)
            if s.repeated_measures == RepeatedMeasuresDesign::None
                && s.sphericity_correction == RmSphericityCorrection::None
    ));

    // Editing an existing saved RM analysis with sphericity_correction: None NEVER silently adds GG.
    session.execute("analysis.updateParams", json!({ "sheet_id": "new-rm2-none", "ss_type": "type_i" })).unwrap();
    assert!(matches!(
        session.document().result_sheet(&SheetId::new("new-rm2-none")).unwrap().analysis.kind,
        AnalysisKind::FactorialAnova(ref s) if s.sphericity_correction == RmSphericityCorrection::None
    ));
}

#[test]
fn saved_projects_reopen_and_recalculate_identically_after_default_changes() {
    use curvebook_doc::{FactorialAnovaSpec, OneWayAnovaSpec, RepeatedMeasuresDesign, RmSphericityCorrection};

    let mut legacy_session = Session::from_document(build_pr2_defaults_fixture_doc());
    legacy_session
        .execute(
            "analysis.run",
            json!({ "sheet_id": "old-row", "source_sheet_id": "grp-2way", "kind": "multiple_row_t_tests", "assume_equal_sd": true }),
        )
        .unwrap();
    legacy_session
        .execute("analysis.run", json!({ "sheet_id": "old-ow", "source_sheet_id": "col-ow", "kind": "one_way_anova", "compute_effect_sizes": false }))
        .unwrap();
    legacy_session
        .execute(
            "analysis.run",
            json!({
                "sheet_id": "old-rm",
                "source_sheet_id": "grp-2way",
                "kind": "two_way_anova",
                "repeated_measures": "row_factor_matched",
                "sphericity_correction": "none"
            }),
        )
        .unwrap();

    let snapshot_scalars = |s: &Session, id: &str| -> Vec<(String, f64)> {
        s.document().result_sheet(&SheetId::new(id)).unwrap().scalars.iter().map(|sc| (sc.key.clone(), sc.value)).collect()
    };
    let expected_old_row = snapshot_scalars(&legacy_session, "old-row");
    let expected_old_ow = snapshot_scalars(&legacy_session, "old-ow");
    let expected_old_rm = snapshot_scalars(&legacy_session, "old-rm");

    // Strip legacy-defaulted fields from JSON before saving to simulate a pre-PR2 saved archive.
    let mut raw_doc = serde_json::to_value(legacy_session.document()).unwrap();
    for rs in raw_doc["result_sheets"].as_array_mut().unwrap() {
        if rs["id"] == "old-row"
            && let Some(mr) = rs["analysis"]["kind"].get_mut("MultipleRowTTests").and_then(Value::as_object_mut)
        {
            mr.remove("assume_equal_sd");
        }
        if rs["id"] == "old-rm"
            && let Some(fac) = rs["analysis"]["kind"].get_mut("FactorialAnova").and_then(Value::as_object_mut)
        {
            fac.remove("sphericity_correction");
        }
    }
    let stripped_doc: ProjectDocument = serde_json::from_value(raw_doc).unwrap();
    let dir = TempDir::new("pr2-saved-reopen");
    let archive_path = dir.child("legacy.curvebook");
    fs::write(&archive_path, save_project_bytes(&stripped_doc).unwrap()).unwrap();

    let mut reopened = Session::new().with_path_policy(ExternalPathPolicy::workdir(dir.path()).unwrap());
    reopened.execute("project.open", json!({ "path": "legacy.curvebook" })).unwrap();

    for id in ["old-row", "old-ow", "old-rm"] {
        reopened.execute("analysis.run", json!({ "sheet_id": id })).unwrap();
        assert_eq!(reopened.document().result_sheet(&SheetId::new(id)).unwrap().status, ResultStatus::UpToDate);
    }

    assert!(matches!(
        reopened.document().result_sheet(&SheetId::new("old-row")).unwrap().analysis.kind,
        AnalysisKind::MultipleRowTTests(ref s) if s.assume_equal_sd
    ));
    assert!(matches!(
        reopened.document().result_sheet(&SheetId::new("old-ow")).unwrap().analysis.kind,
        AnalysisKind::OneWayAnova(OneWayAnovaSpec { compute_effect_sizes: false, .. })
    ));
    assert!(matches!(
        reopened.document().result_sheet(&SheetId::new("old-rm")).unwrap().analysis.kind,
        AnalysisKind::FactorialAnova(FactorialAnovaSpec {
            repeated_measures: RepeatedMeasuresDesign::RowFactorMatched,
            sphericity_correction: RmSphericityCorrection::None,
            ..
        })
    ));

    assert_eq!(snapshot_scalars(&reopened, "old-row"), expected_old_row, "recalculated saved Student row tests must match exactly");
    assert_eq!(snapshot_scalars(&reopened, "old-ow"), expected_old_ow, "recalculated saved one-way ANOVA must match exactly");
    assert_eq!(snapshot_scalars(&reopened, "old-rm"), expected_old_rm, "recalculated saved uncorrected RM ANOVA must match exactly");
}
