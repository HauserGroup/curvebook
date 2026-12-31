//! Wire-vs-typed parity tests for `R16.22` Stage 1 (`EngineCommand`, single execution path,
//! single typed `ExternalPathPolicy`, canonical `to_wire_json()` replay, and deliberate
//! error precedence).
//!
//! Generative `same-everywhere` registry-driven parity guards (explicit vs omitted defaults,
//! shorthand vs full-object transforms/analyses, `selected_data_sets` effectivity, multi-caller
//! & alias parity, and unknown/inapplicable option refusal) live in the companion submodules
//! `same_everywhere_guard.rs` and `same_everywhere_guard_pass2.rs`.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use crate::prelude::*;
use std::fs;
use std::sync::atomic::{AtomicBool, Ordering};

use curvebook_engine::cmd::{analysis, edit, graph, project, sheet, table};
use curvebook_format::MemoryJournalBackend;

#[test]
fn cancellation_and_disabled_precedence_match_between_wire_and_typed() {
    let mut session = Session::new().with_path_policy(ExternalPathPolicy::RejectExternal);
    let cancelled = AtomicBool::new(true);

    // 1. Cancellation beats everything on both wire and typed paths.
    let wire_cancel =
        session.execute_with_caller("sheet.createData", json!({ "sheet_id": "d1" }), Caller::Ui, &cancelled).expect_err("wire cancelled");
    let typed_cancel = session
        .execute_typed_with_caller(
            EngineCommand::SheetCreateData(sheet::CreateDataParams {
                sheet_id: Some(String::from("d1")),
                ..serde_json::from_value(json!({})).unwrap()
            }),
            Caller::Ui,
            &cancelled,
        )
        .expect_err("typed cancelled");
    assert_eq!(wire_cancel.code, ErrorCode::Cancelled);
    assert_eq!(typed_cancel.code, ErrorCode::Cancelled);

    // 2. Disabled (`Conflict`) beats invalid params AND forbidden path policy on both paths.
    // On an empty document, `graph.insertImage` is disabled (`has_graph_sheet` == false).
    let not_cancelled = AtomicBool::new(false);
    let wire_disabled = session
        .execute_with_caller(
            "graph.insertImage",
            json!({ "sheet_id": "", "path": "/etc/passwd", "unexpected_field": 123 }),
            Caller::Ui,
            &not_cancelled,
        )
        .expect_err("wire disabled must return Conflict before decode/path_policy");
    let typed_disabled = session
        .execute_typed_with_caller(
            EngineCommand::GraphInsertImage(graph::GraphInsertImageParams {
                sheet_id: String::from("g1"),
                path: Some(String::from("/etc/passwd")),
                bytes_base64: None,
                asset_id: None,
                bounds_pt: None,
                rotation_deg: None,
                lock_aspect_ratio: None,
                crop: None,
                border: None,
            }),
            Caller::Ui,
            &not_cancelled,
        )
        .expect_err("typed disabled must return Conflict before path_policy");
    assert_eq!(wire_disabled.code, ErrorCode::Conflict);
    assert_eq!(typed_disabled.code, ErrorCode::Conflict);
}

#[test]
fn wire_invalid_params_beats_forbidden_path_deliberate_precedence_pin() {
    // Deliberate R16.22 Stage 1 precedence contract:
    // Because `path_policy` is enforced ONCE on the typed `EngineCommand` after JSON decoding,
    // a wire request with BOTH malformed parameters (e.g. unknown field / wrong type) AND a
    // forbidden path reports `BadInput` (invalid params) rather than `PathEscape`.
    let mut session = Session::new().with_path_policy(ExternalPathPolicy::RejectExternal);
    let err = session
        .execute("project.save", json!({ "path": "../outside/escape.curvebook", "unknown_bogus_field": true }))
        .expect_err("malformed wire params must fail decoding before typed path_policy");
    assert_eq!(err.code, ErrorCode::BadInput, "expected BadInput for wire request with both invalid params and forbidden path, got: {err:?}");

    // Once parameters are valid, the exact same forbidden path hits single typed `path_policy`.
    let path_err = session
        .execute("project.save", json!({ "path": "../outside/escape.curvebook" }))
        .expect_err("valid wire params with forbidden path must fail PathEscape");
    assert_eq!(path_err.code, ErrorCode::PathEscape);
}

#[test]
fn typed_path_policy_enforces_reject_external_and_workdir_on_file_commands() {
    let mut reject = Session::new().with_path_policy(ExternalPathPolicy::RejectExternal);
    reject
        .execute_typed(EngineCommand::SheetCreateData(
            serde_json::from_value(json!({ "sheet_id": "d1", "kind": "Column", "rows": 3, "cols": 1 })).unwrap(),
        ))
        .expect("create data");

    // 1. Direct typed `path` field blocked under RejectExternal.
    let save_err = reject
        .execute_typed(EngineCommand::ProjectSave(project::SaveProjectParams {
            path: Some(String::from("/tmp/escape.curvebook")),
            return_bytes: None,
            unpacked: None,
            overwrite: None,
        }))
        .expect_err("typed project.save must be blocked by RejectExternal");
    assert_eq!(save_err.code, ErrorCode::PathEscape);

    // 2. Typed `table.pasteLink` with `source_path` and nested `link_spec` blocked.
    let paste_err = reject
        .execute_typed(EngineCommand::TablePasteLink(
            serde_json::from_value(json!({ "target_sheet_id": "d1", "source_path": "../outside/secret.csv" })).unwrap(),
        ))
        .expect_err("typed pasteLink source_path must be blocked");
    assert_eq!(paste_err.code, ErrorCode::PathEscape);

    let link_spec_err = reject
        .execute_typed(EngineCommand::TablePasteLink(
            serde_json::from_value(json!({
                "target_sheet_id": "d1",
                "link_spec": {
                    "source": { "ExternalDelimitedFile": { "path": "../outside/secret.csv", "delimiter": "," } },
                    "placement": { "mode": "Replace", "start_row": 0, "start_col": 0 }
                }
            }))
            .unwrap(),
        ))
        .expect_err("typed pasteLink nested link_spec path must be blocked");
    assert_eq!(link_spec_err.code, ErrorCode::PathEscape);

    // 3. Typed `analysis.run` open map `extra` still guards path keys while allowing
    //    `frequency_distribution`'s non-path `"output"` alias.
    let mut freq_extra = Map::new();
    freq_extra.insert(String::from("output"), json!("percentages"));
    reject
        .execute_typed(EngineCommand::TableSetCells(
            serde_json::from_value(json!({
                "sheet_id": "d1",
                "edits": [{ "row": 0, "col": 0, "value": 1.0 }, { "row": 1, "col": 0, "value": 2.0 }, { "row": 2, "col": 0, "value": 3.0 }]
            }))
            .unwrap(),
        ))
        .expect("seed cells");
    reject
        .execute_typed(EngineCommand::AnalysisRun(analysis::RunAnalysisParams {
            sheet_id: Some(String::from("r-freq")),
            source_sheet_id: Some(String::from("d1")),
            spec: None,
            kind: Some(json!("frequency_distribution")),
            overwrite: None,
            title: None,
            confidence_percent: None,
            selected_data_sets: None,
            p_value_format: None,
            show_significance_stars: None,
            experimental_unit: None,
            target_estimand: None,
            study_intent: None,
            create_graph: None,
            graph_sheet_id: None,
            allow_failed: None,
            extra: freq_extra,
        }))
        .expect("typed frequency_distribution output alias must not collide with path policy");

    let mut bad_extra = Map::new();
    bad_extra.insert(String::from("path"), json!("../outside/evil.json"));
    let extra_err = reject
        .execute_typed(EngineCommand::AnalysisRun(analysis::RunAnalysisParams {
            sheet_id: Some(String::from("r-bad")),
            source_sheet_id: Some(String::from("d1")),
            spec: None,
            kind: Some(json!("descriptive")),
            overwrite: None,
            title: None,
            confidence_percent: None,
            selected_data_sets: None,
            p_value_format: None,
            show_significance_stars: None,
            experimental_unit: None,
            target_estimand: None,
            study_intent: None,
            create_graph: None,
            graph_sheet_id: None,
            allow_failed: None,
            extra: bad_extra,
        }))
        .expect_err("typed analysis.run extra.path must be blocked");
    assert_eq!(extra_err.code, ErrorCode::PathEscape);

    // 4. Workdir confinement on typed `EngineCommand`: rejects outside escapes, allows inside paths.
    let ws = TempWorkspace::new("r16-22-typed-workdir");
    let outside_csv = ws.outside.join("secret.csv");
    fs::write(&outside_csv, "99.0\n").expect("write outside csv");
    let inside_csv = ws.workdir.join("allowed.csv");
    fs::write(&inside_csv, "11.0\n22.0\n").expect("write inside csv");
    let wd_policy = ExternalPathPolicy::workdir(&ws.workdir).expect("workdir policy");

    let mut confined = Session::new().with_path_policy(wd_policy);
    confined
        .execute_typed(EngineCommand::SheetCreateData(
            serde_json::from_value(json!({ "sheet_id": "d1", "kind": "Column", "rows": 3, "cols": 1 })).unwrap(),
        ))
        .expect("create data");
    let wd_escape = confined
        .execute_typed(EngineCommand::TableImportCsv(table::ImportCsvParams {
            sheet_id: Some(String::from("d1")),
            path: Some(String::from("../outside/secret.csv")),
            ..Default::default()
        }))
        .expect_err("workdir must block typed outside csv");
    assert_eq!(wd_escape.code, ErrorCode::PathEscape);

    confined
        .execute_typed(EngineCommand::TableImportCsv(table::ImportCsvParams {
            sheet_id: Some(String::from("d1")),
            path: Some(String::from("allowed.csv")),
            ..Default::default()
        }))
        .expect("workdir must allow typed in-workdir csv");
}

#[test]
fn typed_undo_redo_and_journal_rollback_parity_including_set_cell_fast_path() {
    let (backend, fail_flag) = FaultyJournalBackend::with_append_flag();
    let (mut session, mut journal, _) = Session::open_with_recovery(backend, "typed-rollback", 5_000, 1_000).expect("open recovery");

    // Create sheet + seed initial cell via typed path.
    session
        .execute_typed_and_record(
            &mut journal,
            EngineCommand::SheetCreateData(serde_json::from_value(json!({ "sheet_id": "d1", "kind": "Column", "rows": 3, "cols": 1 })).unwrap()),
        )
        .expect("create data");
    session
        .execute_typed_and_record(
            &mut journal,
            EngineCommand::TableSetCell(serde_json::from_value(json!({ "sheet_id": "d1", "row": 0, "col": 0, "value": 10.0 })).unwrap()),
        )
        .expect("set cell 10");

    // Inject journal append failure and attempt a fast-path `table.setCell` via typed path.
    let doc_before_fail = serde_json::to_value(session.document()).unwrap();
    fail_flag.store(true, Ordering::Relaxed);
    let err = session
        .execute_typed_and_record(
            &mut journal,
            EngineCommand::TableSetCell(serde_json::from_value(json!({ "sheet_id": "d1", "row": 0, "col": 0, "value": 99.0 })).unwrap()),
        )
        .expect_err("journal append failure must roll back fast-path setCell");
    assert_eq!(err.code, ErrorCode::IoError);
    assert_eq!(serde_json::to_value(session.document()).unwrap(), doc_before_fail, "fast-path setCell must roll back completely on journal error");

    // Also verify `edit.undo` rolls back completely when journaling fails.
    let undo_err = session
        .execute_typed_and_record(&mut journal, EngineCommand::EditUndo(edit::EmptyEditParams {}))
        .expect_err("journal failure must roll back edit.undo");
    assert_eq!(undo_err.code, ErrorCode::IoError);
    assert_eq!(serde_json::to_value(session.document()).unwrap(), doc_before_fail, "edit.undo must roll back completely on journal error");

    // Clear failure flag: typed undo + redo succeed and match wire behavior.
    fail_flag.store(false, Ordering::Relaxed);
    let undo_ok = session.execute_typed_and_record(&mut journal, EngineCommand::EditUndo(edit::EmptyEditParams {})).expect("typed undo");
    assert!(undo_ok.mutated);
    let redo_ok = session.execute_typed_and_record(&mut journal, EngineCommand::EditRedo(edit::EmptyEditParams {})).expect("typed redo");
    assert!(redo_ok.mutated);
    assert_eq!(serde_json::to_value(session.document()).unwrap(), doc_before_fail);
}

#[test]
fn canonical_to_wire_json_replay_omitted_vs_null_and_open_maps_parity() {
    let steps: Vec<(&str, Value)> = vec![
        ("sheet.createData", json!({ "sheet_id": "d1", "title": "Dose", "kind": "Column", "rows": 3, "cols": 2, "graph_sheet_id": "g1" })),
        (
            "table.setCells",
            json!({
                "sheet_id": "d1",
                "edits": [
                    { "row": 0, "col": 0, "value": 10.0 },
                    { "row": 1, "col": 0, "value": 20.0 },
                    { "row": 2, "col": 0, "value": 30.0 },
                    { "row": 0, "col": 1, "value": 25.0 },
                    { "row": 1, "col": 1, "value": 35.0 },
                    { "row": 2, "col": 1, "value": 45.0 }
                ]
            }),
        ),
        // Open parameter map on `graph.setSpec`
        ("graph.setSpec", json!({ "sheet_id": "g1", "title": "Custom Graph", "orientation": "horizontal" })),
        // Omitted vs explicit `null` on `graph.setAxes.y2_axis`
        ("graph.setAxes", json!({ "sheet_id": "g1", "y2_axis": { "title": "Right Y" } })),
        // Omitted y2_axis preserves Right Y
        ("graph.setAxes", json!({ "sheet_id": "g1", "x_axis": { "title": "Groups" } })),
        // Explicit null clears y2_axis
        ("graph.setAxes", json!({ "sheet_id": "g1", "y2_axis": null })),
        // Open parameter map + omitted vs explicit null on `analysis.run` / `analysis.updateParams`
        ("analysis.run", json!({ "sheet_id": "r1", "source_sheet_id": "d1", "kind": "unpaired_t", "title": "Initial Title" })),
        ("analysis.updateParams", json!({ "sheet_id": "r1", "confidence_percent": 99.0 })),
        ("analysis.updateParams", json!({ "sheet_id": "r1", "title": null })),
        // Pure in-memory post-checkpoint edits replayed from canonical WAL `to_wire_json()` entries:
        ("info.create", json!({ "sheet_id": "info-parity", "title": "Parity Info", "linked_data_sheet_id": "d1", "select": false })),
        ("info.linkToDataSheet", json!({ "data_sheet_id": "d1", "info_sheet_id": null })),
        ("info.linkToDataSheet", json!({ "data_sheet_id": "d1", "info_sheet_id": "info-parity" })),
        ("graph.setAxes", json!({ "sheet_id": "g1", "x_axis": { "title": "Final Groups" } })),
        ("table.setCell", json!({ "sheet_id": "d1", "row": 0, "col": 0, "value": 12.5 })),
    ];

    // 1. Wire execution
    let mut wire_session = Session::new();
    for (cmd_id, params) in &steps {
        wire_session.execute(cmd_id, params.clone()).unwrap_or_else(|e| panic!("wire `{cmd_id}` failed: {e:?}"));
    }

    // 2. Typed execution recorded to WAL via canonical `to_wire_json()`
    let (mut typed_session, mut journal, _) = Session::open_with_recovery(MemoryJournalBackend::new(), "typed-live", 5_000, 1_000).expect("open WAL");
    for (cmd_id, params) in &steps {
        let cmd = EngineCommand::decode_wire(cmd_id, params.clone()).unwrap_or_else(|e| panic!("decode `{cmd_id}` failed: {e:?}"));
        let canonical = cmd.to_wire_json().expect("to_wire_json");
        // Verify omitted vs explicit null survived `to_wire_json()` round-trip!
        if *cmd_id == "graph.setAxes" && params.get("y2_axis") == Some(&Value::Null) {
            assert_eq!(canonical.get("y2_axis"), Some(&Value::Null), "explicit null y2_axis must serialize as null");
        }
        if *cmd_id == "graph.setAxes" && params.get("y2_axis").is_none() {
            assert!(canonical.get("y2_axis").is_none(), "omitted y2_axis must stay omitted");
        }
        if *cmd_id == "analysis.updateParams" && params.get("title") == Some(&Value::Null) {
            assert_eq!(canonical.get("title"), Some(&Value::Null), "explicit null title must serialize as null");
        }
        if *cmd_id == "analysis.updateParams" && params.get("title").is_none() {
            assert!(canonical.get("title").is_none(), "omitted title must stay omitted");
        }
        typed_session.execute_typed_and_record(&mut journal, cmd).unwrap_or_else(|e| panic!("typed `{cmd_id}` failed: {e:?}"));
    }

    // 3. Replay WAL onto a fresh session (`analysis.*` checkpointed; final 2 mutations replay from WAL)
    let web_json = journal.abandon().to_web_storage_json().expect("serialize WAL");
    let restored = MemoryJournalBackend::from_web_storage_json(&web_json).expect("restore WAL");
    let (replayed_session, _j2, report) = Session::open_with_recovery(restored, "typed-replay", 5_000, 7_000).expect("replay WAL");
    assert_eq!(report.recovered_commands.len(), 5, "expected 5 post-checkpoint WAL commands replayed");

    let wire_doc = serde_json::to_value(wire_session.document()).unwrap();
    let typed_doc = serde_json::to_value(typed_session.document()).unwrap();
    let replayed_doc = serde_json::to_value(replayed_session.document()).unwrap();
    assert_eq!(typed_doc, wire_doc, "typed execution must match wire execution field-for-field");
    assert_eq!(replayed_doc, wire_doc, "WAL replay of canonical to_wire_json() must match wire execution field-for-field");

    // Verify y2_axis was cleared by explicit null and custom title was cleared by explicit null.
    assert!(typed_session.document().graph_sheet(&SheetId::new("g1")).unwrap().spec.y2_axis.is_none());
    assert!(typed_session.document().result_sheet(&SheetId::new("r1")).unwrap().analysis.custom_title.is_none());
}

#[test]
fn typed_wire_parity_for_table_delete_reverse_and_fill_series() {
    let steps: Vec<(&str, Value)> = vec![
        ("sheet.createData", json!({ "sheet_id": "xy1", "title": "Dose", "kind": "Xy", "rows": 3, "cols": 3 })),
        (
            "table.fillSeries",
            json!({
                "sheet_id": "xy1",
                "target": { "kind": "x_column" },
                "start_row": 0,
                "count": 5,
                "start_value": 1.0,
                "step": 2.0,
                "progression": "geometric"
            }),
        ),
        (
            "table.fillSeries",
            json!({
                "sheet_id": "xy1",
                "target": { "kind": "row_titles" },
                "start_row": 0,
                "count": 5,
                "start_value": 1.0,
                "step": 1.0,
                "progression": "arithmetic",
                "prefix": "Dose ",
                "suffix": " uM"
            }),
        ),
        ("table.reverseRows", json!({ "sheet_id": "xy1", "start_row": 1, "end_row": 4 })),
        ("table.deleteRows", json!({ "sheet_id": "xy1", "rows": [3, 1] })),
        ("table.deleteColumns", json!({ "sheet_id": "xy1", "cols": [1] })),
    ];

    let mut wire = Session::new();
    let (mut typed, mut journal, _) = Session::open_with_recovery(MemoryJournalBackend::new(), "r348-typed", 5_000, 1_000).expect("open WAL");
    for (cmd_id, params) in &steps {
        wire.execute(cmd_id, params.clone()).unwrap_or_else(|e| panic!("wire `{cmd_id}` failed: {e:?}"));
        let cmd = EngineCommand::decode_wire(cmd_id, params.clone()).unwrap_or_else(|e| panic!("decode `{cmd_id}` failed: {e:?}"));
        typed.execute_typed_and_record(&mut journal, cmd).unwrap_or_else(|e| panic!("typed `{cmd_id}` failed: {e:?}"));
    }

    let web_json = journal.abandon().to_web_storage_json().expect("serialize WAL");
    let restored = MemoryJournalBackend::from_web_storage_json(&web_json).expect("restore WAL");
    let (replayed, _, _) = Session::open_with_recovery(restored, "r348-replay", 5_000, 7_000).expect("replay WAL");

    let wire_doc = serde_json::to_value(wire.document()).unwrap();
    assert_eq!(serde_json::to_value(typed.document()).unwrap(), wire_doc);
    assert_eq!(serde_json::to_value(replayed.document()).unwrap(), wire_doc);
}

#[test]
fn table_structure_setters_wire_vs_typed_and_double_option_null_parity() {
    let steps: Vec<(&str, Value)> = vec![
        ("sheet.createData", json!({ "sheet_id": "col-p", "title": "Col Parity", "kind": "Column", "rows": 3, "cols": 2 })),
        ("sheet.createData", json!({ "sheet_id": "xy-p", "title": "XY Parity", "kind": "XY", "rows": 4, "cols": 1 })),
        ("sheet.createData", json!({ "sheet_id": "grp-p", "title": "Grouped Parity", "kind": "Grouped", "rows": 3, "cols": 4, "replicates": 2 })),
        ("table.setRowTitlesExpanded", json!({ "sheet_id": "xy-p", "expanded": true })),
        ("table.setColumnDesignHint", json!({ "sheet_id": "col-p", "design_hint": "PairedRepeatedMeasures" })),
        (
            "table.setXyMode",
            json!({ "sheet_id": "xy-p", "x_mode": { "GeneratedSequence": { "start": 1.0, "step": 2.0, "progression": "Geometric" } } }),
        ),
        ("table.setXyMode", json!({ "sheet_id": "xy-p", "x_mode": "numbers", "materialize_sequence": true })),
        (
            "table.setGroupedStructure",
            json!({
                "sheet_id": "grp-p",
                "three_way_grouping": { "factor_1_name": "Drug", "factor_1_levels": ["Veh", "Tx"], "factor_2_name": "Sex", "factor_2_levels": ["F", "M"] },
                "row_numeric_spacing": [0.0, 15.0, 60.0]
            }),
        ),
        // Omitting `three_way_grouping` preserves it while explicit `null` clears `row_numeric_spacing`.
        ("table.setGroupedStructure", json!({ "sheet_id": "grp-p", "row_numeric_spacing": null })),
        // Explicit `null` clears `three_way_grouping`.
        ("table.setGroupedStructure", json!({ "sheet_id": "grp-p", "three_way_grouping": null })),
    ];

    let mut wire_session = Session::new();
    let mut typed_session = Session::new();
    for (cmd_id, params) in &steps {
        wire_session.execute(cmd_id, params.clone()).unwrap_or_else(|e| panic!("wire `{cmd_id}` failed: {e:?}"));
        let cmd = EngineCommand::decode_wire(cmd_id, params.clone()).unwrap_or_else(|e| panic!("decode `{cmd_id}` failed: {e:?}"));
        let canonical = cmd.to_wire_json().expect("to_wire_json");
        if *cmd_id == "table.setGroupedStructure" {
            if params.get("row_numeric_spacing") == Some(&Value::Null) {
                assert_eq!(canonical.get("row_numeric_spacing"), Some(&Value::Null));
                assert!(canonical.get("three_way_grouping").is_none());
            }
            if params.get("three_way_grouping") == Some(&Value::Null) {
                assert_eq!(canonical.get("three_way_grouping"), Some(&Value::Null));
                assert!(canonical.get("row_numeric_spacing").is_none());
            }
        }
        typed_session.execute_typed(cmd).unwrap_or_else(|e| panic!("typed `{cmd_id}` failed: {e:?}"));
    }

    assert_eq!(
        serde_json::to_value(typed_session.document()).unwrap(),
        serde_json::to_value(wire_session.document()).unwrap(),
        "table-structure setters must match bit-for-bit between wire and typed paths"
    );
}

#[test]
fn public_power_keys_hook_lookup_gating_and_alias_conflicts() {
    use curvebook_chart::scales::resolve_template_hooks;
    use curvebook_doc::{
        AnalysisKind, ImportedSnapshotSpec, PowerAnalysisSpec, PowerEffectSpec, PowerSolveTarget, PowerTailMode, PowerTestFamily, ResultScalarEntry,
        ResultSheet, ResultStatus, SheetId,
    };

    let mut session = Session::new();
    session.execute("sheet.createData", json!({ "sheet_id": "src-xy", "title": "Seed", "kind": "xy", "cols": 1, "rows": 2 })).unwrap();

    let power_spec = PowerAnalysisSpec {
        family: PowerTestFamily::TwoSampleUnpairedT,
        solve_target: PowerSolveTarget::SampleSize,
        tail_mode: PowerTailMode::TwoSided,
        alpha: 0.05,
        target_power: Some(0.80),
        effect: PowerEffectSpec::Standardized(0.8),
        ..PowerAnalysisSpec::default()
    };
    let kind_json = serde_json::to_value(AnalysisKind::PowerAnalysis(power_spec)).unwrap();
    session.execute("analysis.run", json!({ "sheet_id": "power-1", "source_sheet_id": "src-xy", "kind": kind_json })).unwrap();

    let achieved_count = {
        let rs = session.document().result_sheet(&SheetId::new("power-1")).expect("power-1 result");
        assert_eq!(rs.status, ResultStatus::UpToDate);
        let cnt = rs.scalars.iter().filter(|s| s.key.eq_ignore_ascii_case("AchievedPower")).count();
        assert_eq!(cnt, 1, "AchievedPower must appear exactly once (no duplicate statistic)");
        let val = rs.lookup_scalar("AchievedPower", None).expect("AchievedPower scalar");
        let cont = rs.lookup_scalar("PowerAtContinuousN", None).expect("PowerAtContinuousN scalar");
        assert!((0.80..=1.0).contains(&val) && cont.is_finite());
        assert_eq!(rs.lookup_scalar("achievedpower", None), Some(val), "lookup_scalar must be case-insensitive");
        assert_eq!(rs.lookup_scalar("AchievedPower", Some(0)), None, "global scalar must not match dataset-scoped lookup_scalar");
        // Verify zero duplicate values share a synonym key for AchievedPower outside PowerAtContinuousN.
        let same_val_keys: Vec<&str> = rs.scalars.iter().filter(|s| (s.value - val).abs() < 1e-15).map(|s| s.key.as_str()).collect();
        assert_eq!(same_val_keys, vec!["AchievedPower"], "no duplicate synonym scalar may mirror AchievedPower");

        let rendered = resolve_template_hooks("Power={{result:power-1:AchievedPower}}", session.document(), None);
        assert!(rendered.starts_with("Power=") && !rendered.contains("{{"), "saved AchievedPower hook must resolve: {rendered}");
        let rendered_ds = resolve_template_hooks("Power={{result:power-1:0:AchievedPower}}", session.document(), None);
        assert_eq!(rendered_ds, rendered, "inline indexed hook falls back to global scalar when exact dataset key is absent");
        (cnt, val, rendered)
    };

    // Rerun leaves AchievedPower bit-identical with count == 1.
    session.execute("project.recalculate", json!({})).unwrap();
    let rs_after = session.document().result_sheet(&SheetId::new("power-1")).expect("power-1 after recalc");
    assert_eq!(rs_after.scalars.iter().filter(|s| s.key.eq_ignore_ascii_case("AchievedPower")).count(), achieved_count.0);
    assert_eq!(rs_after.lookup_scalar("AchievedPower", None), Some(achieved_count.1));
    assert_eq!(resolve_template_hooks("Power={{result:power-1:AchievedPower}}", session.document(), None), achieved_count.2);

    // Exercise dataset-scoped isolation and status/provenance gating on a scratch document copy.
    let mut doc = session.document().clone();
    let power_rs = doc.result_sheet_mut(&SheetId::new("power-1")).unwrap();
    power_rs.scalars.push(ResultScalarEntry { key: String::from("GroupMetric"), data_set_index: Some(0), value: 11.0, units: None });
    power_rs.scalars.push(ResultScalarEntry { key: String::from("GroupMetric"), data_set_index: Some(1), value: 22.0, units: None });
    assert_eq!(power_rs.lookup_scalar("GroupMetric", Some(0)), Some(11.0));
    assert_eq!(power_rs.lookup_scalar("GroupMetric", Some(1)), Some(22.0));
    assert_eq!(power_rs.lookup_scalar("GroupMetric", Some(2)), None);
    assert_eq!(resolve_template_hooks("{{result:power-1:1:GroupMetric}}", &doc, None), "22");
    assert_eq!(resolve_template_hooks("{{result:power-1:2:GroupMetric}}", &doc, None), "{{result:power-1:2:GroupMetric}}");

    // FrozenStale remains readable; Dirty and Failed return None and keep hooks literal.
    doc.result_sheet_mut(&SheetId::new("power-1")).unwrap().status = ResultStatus::FrozenStale;
    assert_eq!(doc.result_sheet(&SheetId::new("power-1")).unwrap().lookup_scalar("AchievedPower", None), Some(achieved_count.1));
    for unreadable in
        [ResultStatus::Dirty, ResultStatus::Failed { code: curvebook_doc::ErrorCode::BadInput, message: String::from("synthetic failure") }]
    {
        doc.result_sheet_mut(&SheetId::new("power-1")).unwrap().status = unreadable;
        assert_eq!(doc.result_sheet(&SheetId::new("power-1")).unwrap().lookup_scalar("AchievedPower", None), None);
        assert_eq!(resolve_template_hooks("{{result:power-1:AchievedPower}}", &doc, None), "{{result:power-1:AchievedPower}}");
    }

    // Imported snapshots never leak into live scalar lookups or hooks.
    let imp_spec = curvebook_doc::AnalysisSpec::new(
        "imp-1",
        "src-xy",
        AnalysisKind::ImportedSnapshot(ImportedSnapshotSpec { original_kind_label: String::from("Power") }),
    )
    .unwrap();
    let mut imp_rs = ResultSheet::new_imported(imp_spec, "external", "Power", "snapshot").unwrap();
    imp_rs.scalars.push(ResultScalarEntry { key: String::from("AchievedPower"), data_set_index: None, value: 0.99, units: None });
    doc.result_sheets.push(imp_rs);
    assert_eq!(doc.result_sheet(&SheetId::new("imp-1")).unwrap().lookup_scalar("AchievedPower", None), None);
    assert_eq!(resolve_template_hooks("{{result:imp-1:AchievedPower}}", &doc, None), "{{result:imp-1:AchievedPower}}");

    // Conflicting retired alias + canonical key is rejected on live execution.
    let err = session
        .execute("sheet.rename", json!({ "id": "src-xy", "sheet_id": "src-xy", "title": "Renamed" }))
        .expect_err("conflicting alias+canonical keys must fail");
    assert_eq!(err.code, curvebook_engine::ErrorCode::BadInput);
}
