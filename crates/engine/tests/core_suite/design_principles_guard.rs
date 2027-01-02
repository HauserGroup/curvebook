#![forbid(unsafe_code)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Design-principles guard for surfaces, commands, and schemas added or changed in `v0.5.0..HEAD`.
//!
//! Enforces CurveBook's core design-principle invariants through public `Session::execute` JSON
//! commands and public schema/registry APIs:
//! 1. **No silent option drops or unknown nested keys (`Pitfall #37`, `DP1`):**
//!    - Figure exports reject `crop_margin_pt` when `crop_to_content` is `false`/omitted.
//!    - `export.docx` rejects `crop_to_content` / `crop_margin_pt` when `figure_sheet_ids` is empty.
//!    - `table.exportCsv` on `ResultSheet` rejects unsupported `excluded_mode` and honors `include_column_titles: false` by omitting the header row.
//!    - `table.setStudyDesign` rejects unknown nested keys inside `study_design`.
//!    - `analysis.run` rejects unknown nested keys inside `status_codes` and contradictory `status_codes` + `event_code`/`censored_code`.
//!    - `graph.editCaption` rejects inapplicable parameters per `action` and does not push undo steps on no-op calls (`Pitfall #28`).
//! 2. **Schema & remap completeness (`Pitfall #18`, `#35`, `AGENTS.md` §3.5):**
//!    - `table.convertArchetype` preserves and remaps `DataSheet.study_design` instead of silently dropping it.
//!    - `sheet.delete` poisons `StudySourceRef::Sheet` bindings pointing to deleted sheets into `StudySourceRef::Broken`.
//!    - `CaptionBindingTarget::Group` survives column insertion and column rename without false poisoning.
//!    - `document_json_schema()` emits typed schemas (not opaque `{"type":"object"}` or `additionalProperties: true` with signed indices) for new `v0.5.0..HEAD` persisted types, and `cmd::registry()` exposes a typed schema for `table.setStudyDesign`.

use crate::prelude::*;
use curvebook_doc::{CaptionBindingTarget, CaptionSpanKind, StudyDeclaration, StudyNormalizationBasis, StudySourceRef};
use curvebook_engine::cmd;

const UNKNOWN_KEY: &str = "__design_principles_unknown_key__";

fn seed_design_principles_session() -> Session {
    let mut doc = ProjectDocument::new("Design Principles Guard").unwrap();

    // MultipleVariables table with Treatment, Day, Response, Time, Status columns.
    doc.add_data_sheet(mv_sheet(
        "mv-1",
        "Experiment",
        &[],
        &[
            (
                "Treatment",
                Some(VariableRole::Categorical),
                &[Cell::text("Ctrl"), Cell::text("Ctrl"), Cell::text("Ctrl"), Cell::text("Drug"), Cell::text("Drug"), Cell::text("Drug")],
            ),
            (
                "Day",
                Some(VariableRole::Categorical),
                &[Cell::text("D1"), Cell::text("D2"), Cell::text("D3"), Cell::text("D1"), Cell::text("D2"), Cell::text("D3")],
            ),
            (
                "Response",
                Some(VariableRole::Continuous),
                &[Cell::number(10.0), Cell::number(11.0), Cell::number(12.0), Cell::number(18.0), Cell::number(19.0), Cell::number(20.0)],
            ),
            (
                "Time",
                Some(VariableRole::Continuous),
                &[Cell::number(5.0), Cell::number(8.0), Cell::number(12.0), Cell::number(7.0), Cell::number(10.0), Cell::number(15.0)],
            ),
            (
                "Status",
                Some(VariableRole::Continuous),
                &[Cell::number(1.0), Cell::number(0.0), Cell::number(1.0), Cell::number(1.0), Cell::number(1.0), Cell::number(0.0)],
            ),
        ],
    ))
    .unwrap();

    // Column table for graph caption & column remap tests.
    doc.add_data_sheet(col_sheet("col-1", "Groups", &[("Vehicle", &[10.0, 11.0, 12.0, 13.0]), ("Treated", &[18.0, 19.0, 20.0, 21.0])])).unwrap();

    // External reference table for StudySourceRef::Sheet delete-poisoning tests.
    doc.add_data_sheet(col_sheet("ref-1", "Reference", &[("Baseline", &[1.0, 2.0, 3.0])])).unwrap();

    let mut session = Session::from_document(doc);
    session.execute("analysis.run", json!({ "source_sheet_id": "col-1", "kind": "descriptive" })).expect("seed descriptive result");
    session.execute("graph.create", json!({ "data_sheet_id": "col-1" })).expect("seed graph");
    session.execute("layout.create", json!({ "title": "Layout 1" })).expect("seed layout");
    let gs_id = session.document().graph_sheets[0].id.as_str().to_owned();
    let ls_id = session.document().layout_sheets[0].id.as_str().to_owned();
    session.execute("layout.addPanel", json!({ "sheet_id": ls_id, "graph_sheet_id": gs_id })).expect("add graph panel to layout");
    session
}

#[test]
fn dp_guard_figure_export_rejects_inapplicable_crop_margin_and_docx_empty_figures() {
    let mut session = seed_design_principles_session();
    let gs_id = session.document().graph_sheets[0].id.as_str().to_owned();
    let ls_id = session.document().layout_sheets[0].id.as_str().to_owned();
    let rs_id = session.document().result_sheets[0].id.as_str().to_owned();

    let mut failures = Vec::new();

    // 1. Dynamically discover every figure/layout export command in cmd::registry() that accepts
    //    `crop_margin_pt` + `sheet_id`; every one must reject `crop_margin_pt` when `crop_to_content`
    //    is omitted or false (Pitfall #37: no silent option drop).
    let mut figure_export_cmds: Vec<(&'static str, &str)> = Vec::new();
    for spec in cmd::registry().specs() {
        let schema = (spec.input_schema)();
        let Some(props) = schema.get("properties").and_then(|v| v.as_object()) else {
            continue;
        };
        if props.contains_key("crop_margin_pt") && props.contains_key("sheet_id") {
            let target = if spec.id.starts_with("layout.") { ls_id.as_str() } else { gs_id.as_str() };
            figure_export_cmds.push((spec.id, target));
        }
    }
    assert!(!figure_export_cmds.is_empty(), "expected at least one export command with crop_margin_pt");

    for (cmd_id, sheet_id) in figure_export_cmds {
        for crop_val in [None, Some(false)] {
            let mut params = json!({
                "sheet_id": sheet_id,
                "return_bytes": true,
                "crop_margin_pt": 6.0,
            });
            if let Some(c) = crop_val {
                params.as_object_mut().unwrap().insert(String::from("crop_to_content"), json!(c));
            }
            match session.execute(cmd_id, params) {
                Ok(_) => failures.push(format!("{cmd_id} silently accepted crop_margin_pt=6.0 with crop_to_content={crop_val:?}")),
                Err(e) if e.code != ErrorCode::BadInput => {
                    failures.push(format!("{cmd_id} rejected crop_margin_pt with {:?} instead of BadInput: {e}", e.code))
                }
                Err(_) => {}
            }
        }
    }

    // 2. export.docx with empty figure_sheet_ids must reject crop_to_content and crop_margin_pt.
    for (field, val) in [("crop_to_content", json!(true)), ("crop_margin_pt", json!(4.0))] {
        let mut params = json!({
            "figure_sheet_ids": [],
            "result_sheet_ids": [rs_id],
            "return_bytes": true,
        });
        params.as_object_mut().unwrap().insert(String::from(field), val);
        match session.execute("export.docx", params) {
            Ok(_) => failures.push(format!("export.docx silently accepted `{field}` when figure_sheet_ids is empty")),
            Err(e) if e.code != ErrorCode::BadInput => {
                failures.push(format!("export.docx rejected `{field}` with {:?} instead of BadInput: {e}", e.code));
            }
            Err(_) => {}
        }
    }

    assert!(failures.is_empty(), "Figure export design-principle failures:\n{}", failures.join("\n"));
}

#[test]
fn dp_guard_export_csv_on_result_sheet_rejects_inapplicable_datasheet_policies() {
    let mut session = seed_design_principles_session();
    let rs_id = session.document().result_sheets[0].id.as_str().to_owned();
    let mut failures = Vec::new();

    for mode in ["marked", "blank", "plain_value"] {
        let res = session.execute("table.exportCsv", json!({ "sheet_id": rs_id, "excluded_mode": mode, "return_bytes": true }));
        match res {
            Ok(_) => failures.push(format!("table.exportCsv silently accepted excluded_mode=`{mode}` on ResultSheet `{rs_id}`")),
            Err(e) if e.code != ErrorCode::BadInput => {
                failures.push(format!("table.exportCsv returned {:?} instead of BadInput for excluded_mode=`{mode}`", e.code));
            }
            Err(_) => {}
        }
    }

    let with_titles = ok_cmd(&mut session, "table.exportCsv", json!({ "sheet_id": rs_id, "include_column_titles": true, "return_bytes": true }));
    let without_titles = ok_cmd(&mut session, "table.exportCsv", json!({ "sheet_id": rs_id, "include_column_titles": false, "return_bytes": true }));
    let csv_with = with_titles.payload["csv"].as_str().unwrap_or_default();
    let csv_without = without_titles.payload["csv"].as_str().unwrap_or_default();
    match csv_with.split_once('\n') {
        Some((header, body)) if header.starts_with("result_id") && csv_without == body => {}
        _ => failures.push(format!(
            "table.exportCsv did not honor include_column_titles=false on ResultSheet `{rs_id}` (first line: {:?})",
            csv_without.lines().next()
        )),
    }

    assert!(failures.is_empty(), "CSV export design-principle failures:\n{}", failures.join("\n"));
}

#[test]
fn dp_guard_nested_unknown_keys_and_contradictory_survival_status_rejected() {
    let mut session = seed_design_principles_session();
    let mut failures = Vec::new();

    // 1. table.setStudyDesign nested unknown keys at declaration, source ref, and normalization basis levels.
    let study_cases = [
        ("StudyDeclaration", json!({ "allocation": { "kind": "column", "col": 0 }, UNKNOWN_KEY: true })),
        ("StudySourceRef", json!({ "allocation": { "kind": "column", "col": 0, UNKNOWN_KEY: 1 } })),
        ("StudyNormalizationBasis", json!({ "normalization_basis": { "kind": "custom", "description": "raw", UNKNOWN_KEY: "x" } })),
    ];
    for (label, sd_json) in study_cases {
        let res = session.execute("table.setStudyDesign", json!({ "sheet_id": "mv-1", "study_design": sd_json }));
        match res {
            Ok(_) => failures.push(format!("table.setStudyDesign silently accepted unknown nested key in {label}")),
            Err(e) if e.code != ErrorCode::BadInput => {
                failures.push(format!("table.setStudyDesign returned {:?} instead of BadInput for unknown key in {label}", e.code));
            }
            Err(_) => {}
        }
    }

    // 2. Survival status_codes unknown nested keys & contradictory event_code/censored_code.
    for kind in ["kaplan_meier", "cox_ph"] {
        let base_cols = if kind == "kaplan_meier" {
            json!({ "time_column": 3, "status_column": 4, "group_column": 0 })
        } else {
            json!({ "time_column": 3, "status_column": 4, "predictor_columns": [2] })
        };

        let mut unknown_p = json!({
            "source_sheet_id": "mv-1",
            "kind": kind,
            "status_codes": { "event": "1", "censored": "0", UNKNOWN_KEY: true }
        });
        for (k, v) in base_cols.as_object().unwrap() {
            unknown_p.as_object_mut().unwrap().insert(k.clone(), v.clone());
        }
        match session.execute("analysis.run", unknown_p) {
            Ok(_) => failures.push(format!("analysis.run ({kind}) silently accepted unknown key inside status_codes")),
            Err(e) if e.code != ErrorCode::BadInput => {
                failures.push(format!("analysis.run ({kind}) returned {:?} instead of BadInput for unknown status_codes key", e.code));
            }
            Err(_) => {}
        }

        for legacy_key in ["event_code", "censored_code"] {
            let mut contra_p = json!({
                "source_sheet_id": "mv-1",
                "kind": kind,
                "status_codes": { "event": "1", "censored": "0" },
                legacy_key: 1.0,
            });
            for (k, v) in base_cols.as_object().unwrap() {
                contra_p.as_object_mut().unwrap().insert(k.clone(), v.clone());
            }
            match session.execute("analysis.run", contra_p) {
                Ok(_) => failures.push(format!("analysis.run ({kind}) silently accepted contradictory status_codes + {legacy_key}")),
                Err(e) if e.code != ErrorCode::BadInput => {
                    failures.push(format!("analysis.run ({kind}) returned {:?} instead of BadInput for status_codes + {legacy_key}", e.code));
                }
                Err(_) => {}
            }
        }
    }

    // 3. table.randomizeGroups nested unknown key inside GroupSpecInput::Weighted (F12).
    let rand_res = session.execute(
        "table.randomizeGroups",
        json!({
            "groups": [{ "label": "Control", "weight": 1, UNKNOWN_KEY: 42 }, "Treated"],
            "subject_count": 4,
            "seed": 1
        }),
    );
    match rand_res {
        Ok(_) => failures.push(String::from("table.randomizeGroups silently accepted unknown nested key in Weighted group")),
        Err(e) if e.code != ErrorCode::BadInput => {
            failures.push(format!("table.randomizeGroups returned {:?} instead of BadInput for unknown nested key", e.code));
        }
        Err(_) => {}
    }

    assert!(failures.is_empty(), "Nested unknown-key / contradictory param failures:\n{}", failures.join("\n"));
}

#[test]
fn dp_guard_graph_edit_caption_inapplicable_params_and_noop_undo() {
    let mut session = seed_design_principles_session();
    let gs_id = session.document().graph_sheets[0].id.as_str().to_owned();
    let mut failures = Vec::new();

    // Seed caption first.
    session.execute("graph.editCaption", json!({ "sheet_id": gs_id, "action": "init_auto" })).expect("init_auto");

    // 1. Inapplicable params per action must be rejected with BadInput.
    let bad_combos: &[(&str, serde_json::Value)] = &[
        ("init_auto", json!({ "text": "unused" })),
        ("init_auto", json!({ "span_id": "figure_title" })),
        ("sync", json!({ "text": "unused" })),
        ("sync", json!({ "reason": "unused" })),
        ("reset", json!({ "span_id": "figure_title" })),
        ("reset", json!({ "text": "unused" })),
        ("set_prose", json!({ "text": "hello", "reviewed_value": "42" })),
        ("set_prose", json!({ "text": "hello", "unit": "obs" })),
        ("set_prose", json!({ "text": "hello", "reason": "why" })),
        ("override_fact", json!({ "span_id": "figure_title", "text": "Custom", "insert_index": 0 })),
        ("override_fact", json!({ "span_id": "figure_title", "text": "Custom", "reason": "why" })),
        ("remove_placeholder", json!({ "span_id": "figure_title", "text": "unused" })),
        ("restore_placeholder", json!({ "span_id": "figure_title", "text": "unused" })),
        ("mark_reviewed", json!({ "span_id": "figure_title", "text": "unused" })),
        ("dismiss_review", json!({ "span_id": "figure_title", "insert_index": 0 })),
    ];

    for (action, extra) in bad_combos {
        let mut params = json!({ "sheet_id": gs_id, "action": action });
        for (k, v) in extra.as_object().unwrap() {
            params.as_object_mut().unwrap().insert(k.clone(), v.clone());
        }
        match session.execute("graph.editCaption", params) {
            Ok(_) => failures.push(format!("graph.editCaption `{action}` silently ignored inapplicable params {extra}")),
            Err(e) if e.code != ErrorCode::BadInput => {
                failures.push(format!("graph.editCaption `{action}` returned {:?} instead of BadInput for {extra}", e.code));
            }
            Err(_) => {}
        }
    }

    // 2. No-op actions must not mutate document or push undo snapshots (Pitfall #28).
    let undo_before_sync = session.undo_depth();
    let sync_out = session.execute("graph.editCaption", json!({ "sheet_id": gs_id, "action": "sync" })).expect("idempotent sync");
    if session.undo_depth() != undo_before_sync || sync_out.mutated {
        failures.push(format!(
            "no-op graph.editCaption `sync` mutated/pushed undo (mutated={}, undo {} -> {})",
            sync_out.mutated,
            undo_before_sync,
            session.undo_depth()
        ));
    }

    session.execute("graph.editCaption", json!({ "sheet_id": gs_id, "action": "reset" })).expect("first reset");
    let undo_before_reset2 = session.undo_depth();
    let reset2_out = session.execute("graph.editCaption", json!({ "sheet_id": gs_id, "action": "reset" })).expect("second reset");
    if session.undo_depth() != undo_before_reset2 || reset2_out.mutated {
        failures.push(format!(
            "no-op graph.editCaption `reset` on already-automatic caption mutated/pushed undo (mutated={}, undo {} -> {})",
            reset2_out.mutated,
            undo_before_reset2,
            session.undo_depth()
        ));
    }

    assert!(failures.is_empty(), "graph.editCaption design-principle failures:\n{}", failures.join("\n"));
}

#[test]
fn dp_guard_study_design_survives_archetype_convert_and_poisons_deleted_sheet() {
    let mut session = seed_design_principles_session();
    let mut failures = Vec::new();

    // 1. Set study_design referencing local col 0 (Treatment), col 1 (Day), and external sheet ref-1.
    let decl = StudyDeclaration {
        allocation: Some(StudySourceRef::Column { col: 0 }),
        block: Some(StudySourceRef::Column { col: 1 }),
        reference_group: Some(StudySourceRef::Sheet { sheet_id: SheetId::new("ref-1"), col: Some(0) }),
        quantity_label: Some(String::from("Cell viability")),
        units: Some(String::from("%")),
        normalization_basis: Some(StudyNormalizationBasis::Reference {
            source: StudySourceRef::Sheet { sheet_id: SheetId::new("ref-1"), col: Some(0) },
        }),
        ..StudyDeclaration::default()
    };
    session.execute("table.setStudyDesign", json!({ "sheet_id": "mv-1", "study_design": decl })).expect("set study design");

    // 2. Delete external sheet ref-1 -> StudySourceRef::Sheet bindings must be poisoned to Broken (Pitfall #35).
    session.execute("sheet.delete", json!({ "sheet_id": "ref-1", "cascade": false })).expect("delete ref-1");
    let sd_after_delete = session.document().data_sheet(&SheetId::new("mv-1")).and_then(|ds| ds.study_design.as_ref()).cloned();
    match sd_after_delete {
        None => failures.push(String::from("study_design disappeared after deleting external sheet ref-1")),
        Some(sd) => {
            if !matches!(sd.reference_group, Some(StudySourceRef::Broken { .. })) {
                failures.push(format!("sheet.delete did not poison reference_group StudySourceRef::Sheet to Broken: {:?}", sd.reference_group));
            }
            if !matches!(sd.normalization_basis, Some(StudyNormalizationBasis::Reference { source: StudySourceRef::Broken { .. } })) {
                failures
                    .push(format!("sheet.delete did not poison normalization_basis StudySourceRef::Sheet to Broken: {:?}", sd.normalization_basis));
            }
        }
    }

    // 3. Convert col-1 (Column -> MultipleVariables) with study_design set -> must preserve & remap study_design (Pitfall #18).
    let col_decl = StudyDeclaration {
        allocation: Some(StudySourceRef::Column { col: 0 }),
        quantity_label: Some(String::from("Absorbance")),
        units: Some(String::from("AU")),
        ..StudyDeclaration::default()
    };
    session.execute("table.setStudyDesign", json!({ "sheet_id": "col-1", "study_design": col_decl })).expect("set study design on col-1");
    session
        .execute("table.convertArchetype", json!({ "sheet_id": "col-1", "target_kind": "MultipleVariables", "allow_lossy": true }))
        .expect("convert col-1 to MultipleVariables");
    let sd_after_convert = session.document().data_sheet(&SheetId::new("col-1")).and_then(|ds| ds.study_design.as_ref()).cloned();
    match sd_after_convert {
        None => failures.push(String::from("table.convertArchetype silently dropped DataSheet.study_design")),
        Some(sd) => {
            if sd.quantity_label.as_deref() != Some("Absorbance") || sd.units.as_deref() != Some("AU") {
                failures.push(format!("table.convertArchetype lost study_design metadata: {sd:?}"));
            }
            if sd.allocation.is_none() {
                failures.push(String::from("table.convertArchetype lost study_design.allocation"));
            }
        }
    }

    // 4. Overwrite via table.importCsv (replace: true) and table.simulateXy must preserve study_design (F13).
    session.execute("sheet.createData", json!({ "sheet_id": "xy-sd", "kind": "xy", "cols": 2, "rows": 4 })).expect("create xy-sd");
    session
        .execute(
            "table.setStudyDesign",
            json!({ "sheet_id": "xy-sd", "study_design": { "allocation": { "kind": "column", "col": 0 }, "units": "nM" } }),
        )
        .expect("set study_design on xy-sd");
    session
        .execute("table.importCsv", json!({ "sheet_id": "xy-sd", "replace": true, "csv": "X,Y\n1,2\n3,4\n" }))
        .expect("importCsv replace on xy-sd");
    if session.document().data_sheet(&SheetId::new("xy-sd")).and_then(|d| d.study_design.as_ref()).is_none() {
        failures.push(String::from("table.importCsv (replace: true) silently dropped DataSheet.study_design"));
    }
    session.execute("table.simulateXy", json!({ "sheet_id": "xy-sd", "row_count": 5, "replicates": 2 })).expect("simulateXy overwrite on xy-sd");
    if session.document().data_sheet(&SheetId::new("xy-sd")).and_then(|d| d.study_design.as_ref()).is_none() {
        failures.push(String::from("table.simulateXy overwrite silently dropped DataSheet.study_design"));
    }

    assert!(failures.is_empty(), "StudyDesign remap/poisoning failures:\n{}", failures.join("\n"));
}

#[test]
fn dp_guard_caption_group_binding_survives_column_insert_and_rename() {
    let mut session = seed_design_principles_session();
    let gs_id = session.document().graph_sheets[0].id.as_str().to_owned();
    let mut failures = Vec::new();

    session.execute("graph.editCaption", json!({ "sheet_id": gs_id, "action": "init_auto" })).expect("init caption");

    // Rename column 0 ("Vehicle" -> "Control") and sync caption: group_count:0 must NOT be falsely poisoned to Broken.
    session.execute("table.setTitles", json!({ "sheet_id": "col-1", "col": 0, "title": "Control" })).expect("rename col 0");
    session.execute("graph.editCaption", json!({ "sheet_id": gs_id, "action": "sync" })).expect("sync caption after rename");

    let cap_after_rename = session.document().graph_sheet(&SheetId::new(&gs_id)).unwrap().spec.caption.clone().unwrap();
    let g0_after_rename = cap_after_rename.spans.iter().find(|s| s.id == "group_count:0");
    match g0_after_rename.map(|s| &s.kind) {
        Some(CaptionSpanKind::LinkedClause { binding: CaptionBindingTarget::Group { group_index: 0, .. }, .. }) => {}
        other => failures.push(format!("Renaming column 0 broke/corrupted caption group binding: {other:?}")),
    }

    // Insert a column at index 0 -> col 1 is now "Control" (plotted as group_index 0) and col 2 is "Treated" (group_index 1).
    session.execute("table.insertColumn", json!({ "sheet_id": "col-1", "at_col": 0, "title": "Inserted" })).expect("insert col at 0");
    // Now rename col 1 ("Control" -> "Ctrl") and sync: must update group_index 0, NOT group_index 1 ("Treated").
    session.execute("table.setTitles", json!({ "sheet_id": "col-1", "col": 1, "title": "Ctrl" })).expect("rename shifted col 1");
    session.execute("graph.editCaption", json!({ "sheet_id": gs_id, "action": "sync" })).expect("sync caption after insert + rename");

    let cap_after_insert = session.document().graph_sheet(&SheetId::new(&gs_id)).unwrap().spec.caption.clone().unwrap();
    let has_broken = cap_after_insert.spans.iter().any(|s| {
        matches!(
            &s.kind,
            CaptionSpanKind::LinkedClause { binding: CaptionBindingTarget::Broken { .. }, .. }
                | CaptionSpanKind::OverriddenFact { binding: CaptionBindingTarget::Broken { .. }, .. }
        )
    });
    if has_broken {
        failures.push(format!(
            "Inserting a column at index 0 + renaming shifted col 1 falsely poisoned intact caption group bindings: {:?}",
            cap_after_insert.spans
        ));
    }

    assert!(failures.is_empty(), "Caption remap design-principle failures:\n{}", failures.join("\n"));
}

#[test]
fn dp_guard_new_schemas_are_typed_closed_and_non_negative() {
    let mut failures = Vec::new();
    let doc_schema = serde_json::to_value(curvebook_doc::schema::project_document_schema()).unwrap();

    // 1. GraphSpec.caption must be a typed schema (not bare {"type": ["object", "null"]}).
    let caption_prop = doc_schema.pointer("/$defs/GraphSpec/properties/caption");
    let is_opaque_caption =
        caption_prop.is_none_or(|v| v.get("properties").is_none() && v.get("$ref").is_none() && v.get("anyOf").is_none() && v.get("oneOf").is_none());
    if is_opaque_caption {
        failures.push(format!("GraphSpec.caption schema is untyped/opaque: {caption_prop:?}"));
    }

    // 2. ResultSheet new nested object schemas must set additionalProperties: false and minimum: 0 on data_set_index.
    for (name, ptr) in [
        ("fit_precision_classes", "/$defs/ResultSheet/properties/fit_precision_classes/items"),
        ("fitted_curve_support", "/$defs/ResultSheet/properties/fitted_curve_support/items"),
        ("extrapolated_midpoints", "/$defs/ResultSheet/properties/fitted_curve_support/items/properties/extrapolated_midpoints/items"),
    ] {
        match doc_schema.pointer(ptr) {
            None => failures.push(format!("missing schema node at {ptr}")),
            Some(node) => {
                if node.get("additionalProperties") != Some(&json!(false)) {
                    failures.push(format!("{name} schema sets additionalProperties={:?} instead of false", node.get("additionalProperties")));
                }
            }
        }
    }
    for (name, ptr) in [
        ("fit_precision_classes.data_set_index", "/$defs/ResultSheet/properties/fit_precision_classes/items/properties/data_set_index"),
        ("fitted_curve_support.data_set_index", "/$defs/ResultSheet/properties/fitted_curve_support/items/properties/data_set_index"),
    ] {
        if let Some(node) = doc_schema.pointer(ptr)
            && node.get("minimum") != Some(&json!(0))
        {
            failures.push(format!("{name} schema omits minimum: 0 (got {:?})", node.get("minimum")));
        }
    }

    // 3. table.setStudyDesign command registry schema must expose typed StudyDeclaration properties, not opaque Value.
    if let Some(spec) = cmd::registry().get("table.setStudyDesign") {
        let schema_val = (spec.input_schema)();
        let sd_prop = schema_val.pointer("/properties/study_design");
        let is_opaque = sd_prop.is_none_or(|v| {
            let s = v.to_string();
            !s.contains("allocation") && !s.contains("StudyDeclaration")
        });
        if is_opaque {
            failures.push(format!("table.setStudyDesign params schema erases study_design to opaque Value: {sd_prop:?}"));
        }
    } else {
        failures.push(String::from("table.setStudyDesign missing from cmd::registry()"));
    }

    assert!(failures.is_empty(), "Schema design-principle failures:\n{}", failures.join("\n"));
}
