//! Frozen-sheet snapshot preservation, `FrozenStale` readability in charts & hooks,
//! archetype conversion of upstream sheets, freezing failed results, Monte Carlo vs frozen
//! targets, and non-inheritance of frozen state across clones/templates.

use super::{assert_matches_fresh_recalc, scene_texts};
use crate::prelude::*;
use curvebook_chart::compile_graph;

#[test]
fn fresh_recalc_frozen_snapshot_survives_edits_conversion_and_renders_hooks() {
    // Covers CB-1391 (archetype conversion wipes frozen snapshot), CB-1392 (`FrozenStale` blanks
    // charts and hooks), and CB-1739 (stale P-value brackets must emit a warning).
    let mut s = Session::new();
    ok_cmd(&mut s, "sheet.createData", json!({ "sheet_id": "ds-1", "title": "Cohort", "kind": "Column", "rows": 4, "cols": 2 }));
    ok_cmd(&mut s, "table.setTitles", json!({ "sheet_id": "ds-1", "titles": ["Ctrl", "Treat"] }));
    for r in 0..4 {
        ok_cmd(&mut s, "table.setCell", json!({ "sheet_id": "ds-1", "row": r, "col": 0, "value": 10.0 + r as f64 }));
        ok_cmd(&mut s, "table.setCell", json!({ "sheet_id": "ds-1", "row": r, "col": 1, "value": 30.0 + r as f64 }));
    }

    ok_cmd(
        &mut s,
        "stats.run",
        json!({
            "sheet_id": "res-anova",
            "source_sheet_id": "ds-1",
            "kind": "one_way_anova",
            "multiplicity": "tukey"
        }),
    );
    ok_cmd(&mut s, "stats.run", json!({ "sheet_id": "res-desc", "source_sheet_id": "ds-1", "kind": "descriptive" }));
    ok_cmd(&mut s, "graph.create", json!({ "sheet_id": "g-1", "data_sheet_id": "ds-1" }));
    ok_cmd(&mut s, "graph.addComparisonBrackets", json!({ "sheet_id": "g-1", "result_sheet_id": "res-anova", "group_a": 0, "group_b": 1 }));
    ok_cmd(
        &mut s,
        "graph.addAnnotation",
        json!({ "sheet_id": "g-1", "kind": "text_box", "x_pt": 10.0, "y_pt": 10.0, "width_pt": 120.0, "height_pt": 24.0, "text": "Mean={{result:res-desc:Mean}}" }),
    );

    let snap_anova = rs(&s, "res-anova").clone();
    let snap_desc = rs(&s, "res-desc").clone();
    let initial_mean = snap_desc.lookup_scalar("Mean", Some(0)).expect("initial Mean");

    // Freeze both result sheets.
    ok_cmd(&mut s, "sheet.freeze", json!({ "sheet_id": "res-anova" }));
    ok_cmd(&mut s, "sheet.freeze", json!({ "sheet_id": "res-desc" }));

    // 1. Upstream data edit -> FrozenStale, snapshot untouched, graph hook still resolves, bracket warns.
    ok_cmd(&mut s, "table.setCell", json!({ "sheet_id": "ds-1", "row": 0, "col": 0, "value": 999.0 }));
    for (rid, snap) in [("res-anova", &snap_anova), ("res-desc", &snap_desc)] {
        let cur = rs(&s, rid);
        assert_eq!(cur.status, ResultStatus::FrozenStale, "frozen `{rid}` must become FrozenStale after upstream edit");
        assert_eq!(cur.tabs, snap.tabs, "frozen `{rid}` tabs must stay untouched");
        assert_eq!(cur.scalars, snap.scalars, "frozen `{rid}` scalars must stay untouched");
    }

    let scene = compile_graph(s.document().graph_sheet(&SheetId::new("g-1")).unwrap(), s.document()).unwrap();
    let texts = scene_texts(&scene);
    assert!(
        texts.iter().any(|t| t.contains("Mean=") && !t.contains("{{result:") && t.contains(&format!("{initial_mean:.1}")) || t.contains("11.5")),
        "FrozenStale result hook must remain readable in graph, not blanked; texts={texts:?}"
    );
    assert!(
        scene.warnings.iter().any(|w| w.message.to_lowercase().contains("stale") || w.code.to_lowercase().contains("stale")),
        "FrozenStale P-value bracket must emit a stale warning; warnings={:?}",
        scene.warnings
    );

    // 2. Unfreeze -> recomputes live and matches fresh recalc.
    ok_cmd(&mut s, "sheet.unfreeze", json!({ "sheet_id": "res-desc" }));
    ok_cmd(&mut s, "sheet.unfreeze", json!({ "sheet_id": "res-anova" }));
    assert_eq!(rs(&s, "res-desc").status, ResultStatus::UpToDate);
    assert_ne!(rs(&s, "res-desc").lookup_scalar("Mean", Some(0)).unwrap(), initial_mean);
    assert_matches_fresh_recalc(&s, "after unfreezing results");
}

#[test]
fn fresh_recalc_archetype_conversion_preserves_frozen_snapshot() {
    // CB-1391 class invariant: converting an upstream table's archetype must NEVER wipe a frozen
    // ResultSheet's cached snapshot (compatible conversion marks it FrozenStale with tabs/scalars
    // intact; incompatible conversion either blocks cleanly or leaves the snapshot untouched).
    let mut s = Session::new();
    ok_cmd(&mut s, "sheet.createData", json!({ "sheet_id": "ds-conv", "kind": "Column", "rows": 3, "cols": 2 }));
    for r in 0..3 {
        ok_cmd(&mut s, "table.setCell", json!({ "sheet_id": "ds-conv", "row": r, "col": 0, "value": 5.0 + r as f64 }));
        ok_cmd(&mut s, "table.setCell", json!({ "sheet_id": "ds-conv", "row": r, "col": 1, "value": 15.0 + r as f64 }));
    }
    ok_cmd(&mut s, "stats.run", json!({ "sheet_id": "res-conv-desc", "source_sheet_id": "ds-conv", "kind": "descriptive" }));
    let snap_conv = rs(&s, "res-conv-desc").clone();
    ok_cmd(&mut s, "sheet.freeze", json!({ "sheet_id": "res-conv-desc" }));
    ok_cmd(&mut s, "table.convertArchetype", json!({ "sheet_id": "ds-conv", "target_kind": "Grouped" }));
    let after_conv = rs(&s, "res-conv-desc");
    assert_eq!(after_conv.status, ResultStatus::FrozenStale, "compatible archetype conversion must mark frozen result FrozenStale");
    assert_eq!(after_conv.tabs, snap_conv.tabs, "compatible archetype conversion must not wipe frozen tabs");
    assert_eq!(after_conv.scalars, snap_conv.scalars, "compatible archetype conversion must not wipe frozen scalars");

    // Also test an incompatible frozen analysis (Column one_way_anova -> convert to Grouped):
    // conversion must either refuse cleanly or preserve the frozen snapshot untouched (never wipe it!).
    ok_cmd(&mut s, "sheet.createData", json!({ "sheet_id": "ds-incomp", "kind": "Column", "rows": 3, "cols": 2 }));
    for r in 0..3 {
        ok_cmd(&mut s, "table.setCell", json!({ "sheet_id": "ds-incomp", "row": r, "col": 0, "value": 5.0 + r as f64 }));
        ok_cmd(&mut s, "table.setCell", json!({ "sheet_id": "ds-incomp", "row": r, "col": 1, "value": 15.0 + r as f64 }));
    }
    ok_cmd(&mut s, "stats.run", json!({ "sheet_id": "res-incomp", "source_sheet_id": "ds-incomp", "kind": "one_way_anova" }));
    let snap_incomp = rs(&s, "res-incomp").clone();
    ok_cmd(&mut s, "sheet.freeze", json!({ "sheet_id": "res-incomp" }));
    let _ = s.execute("table.convertArchetype", json!({ "sheet_id": "ds-incomp", "target_kind": "Grouped" }));
    let after_incomp = rs(&s, "res-incomp");
    assert_eq!(after_incomp.tabs, snap_incomp.tabs, "archetype conversion wiped frozen incompatible result tabs");
    assert_eq!(after_incomp.scalars, snap_incomp.scalars, "archetype conversion wiped frozen incompatible result scalars");
    assert!(
        matches!(after_incomp.status, ResultStatus::UpToDate | ResultStatus::FrozenStale),
        "archetype conversion turned frozen result into {:?}",
        after_incomp.status
    );
}

#[test]
fn fresh_recalc_freezing_failed_result_preserves_failure() {
    // CB-1396 class invariant: freezing a Failed ResultSheet must preserve its Failed status
    // (never hide the failure or convert it to UpToDate / FrozenStale).
    let mut s = Session::new();
    ok_cmd(&mut s, "sheet.createData", json!({ "sheet_id": "ds-1", "kind": "Column", "rows": 2, "cols": 2 }));
    ok_cmd(&mut s, "table.setCell", json!({ "sheet_id": "ds-1", "row": 0, "col": 0, "value": 10.0 }));
    ok_cmd(&mut s, "table.setCell", json!({ "sheet_id": "ds-1", "row": 1, "col": 0, "value": 12.0 }));
    ok_cmd(&mut s, "table.setCell", json!({ "sheet_id": "ds-1", "row": 0, "col": 1, "value": 20.0 }));
    ok_cmd(&mut s, "table.setCell", json!({ "sheet_id": "ds-1", "row": 1, "col": 1, "value": 22.0 }));
    ok_cmd(&mut s, "stats.run", json!({ "sheet_id": "res-t", "source_sheet_id": "ds-1", "kind": "unpaired_t" }));
    ok_cmd(&mut s, "table.clearCells", json!({ "sheet_id": "ds-1", "row_start": 0, "row_end": 1, "col_start": 0, "col_end": 0 }));
    assert!(matches!(rs(&s, "res-t").status, ResultStatus::Failed { .. }));

    // Freezing a Failed result must either keep Failed or refuse with an error — never hide failure!
    let freeze_res = s.execute("sheet.freeze", json!({ "sheet_id": "res-t" }));
    match freeze_res {
        Ok(_) => {
            assert!(
                matches!(rs(&s, "res-t").status, ResultStatus::Failed { .. }),
                "freezing a failed result must keep Failed status, got {:?}",
                rs(&s, "res-t").status
            );
            // Editing upstream while frozen must STILL not hide the failure.
            ok_cmd(&mut s, "table.setCell", json!({ "sheet_id": "ds-1", "row": 0, "col": 0, "value": 10.0 }));
            ok_cmd(&mut s, "table.setCell", json!({ "sheet_id": "ds-1", "row": 1, "col": 0, "value": 12.0 }));
            assert!(
                matches!(rs(&s, "res-t").status, ResultStatus::Failed { .. }),
                "frozen failed result must remain Failed after upstream edit, got {:?}",
                rs(&s, "res-t").status
            );
            // F7: duplicating a frozen Failed result after upstream data was repaired must
            // unfreeze and recompute live to UpToDate (matching fresh recalc).
            ok_cmd(&mut s, "sheet.duplicate", json!({ "sheet_id": "res-t", "new_sheet_id": "res-t-dup" }));
            assert!(!rs(&s, "res-t-dup").frozen, "F7: duplicate of frozen Failed result inherited frozen=true");
            assert_eq!(rs(&s, "res-t-dup").status, ResultStatus::UpToDate, "F7: duplicate of frozen Failed result must recompute live");
            assert_matches_fresh_recalc(&s, "F7 after duplicating frozen Failed result");
        }
        Err(_) => {
            assert!(matches!(rs(&s, "res-t").status, ResultStatus::Failed { .. }));
        }
    }
}

#[test]
fn fresh_recalc_monte_carlo_never_reuses_frozen_snapshot() {
    // CB-1388 class invariant: Monte Carlo simulation targeting a frozen downstream analysis
    // must NOT silently reuse the frozen snapshot across simulated draws (producing zero-variance
    // fake identical results); it must compute fresh per iteration.
    let mut s = Session::new();
    ok_cmd(&mut s, "sheet.createData", json!({ "sheet_id": "ds-1", "kind": "Column", "rows": 6, "cols": 2 }));
    for r in 0..6 {
        ok_cmd(&mut s, "table.setCell", json!({ "sheet_id": "ds-1", "row": r, "col": 0, "value": 10.0 + (r as f64) * 1.5 }));
        ok_cmd(&mut s, "table.setCell", json!({ "sheet_id": "ds-1", "row": r, "col": 1, "value": 14.0 + (r as f64) * 1.5 }));
    }
    ok_cmd(&mut s, "stats.run", json!({ "sheet_id": "res-t", "source_sheet_id": "ds-1", "kind": "unpaired_t" }));
    ok_cmd(&mut s, "sheet.freeze", json!({ "sheet_id": "res-t" }));

    let _mc_out = ok_cmd(
        &mut s,
        "analysis.run",
        json!({
            "sheet_id": "res-mc",
            "source_sheet_id": "ds-1",
            "kind": {
                "MonteCarloSimulation": {
                    "iterations": 25,
                    "seed": 77,
                    "downstream_result_sheet_id": "res-t",
                    "tracked_scalars": [
                        { "result_sheet_id": "res-t", "parameter_key": "t", "data_set_index": null, "label": "t_stat" }
                    ]
                }
            }
        }),
    );
    {
        let mc = rs(&s, "res-mc");
        assert_eq!(mc.status, ResultStatus::UpToDate);
        // MC must compute fresh per iteration, not reuse the frozen snapshot (SD must be > 0).
        let sd = mc.scalars.iter().find(|e| e.key.to_lowercase().contains("sd") || e.key.to_lowercase().contains("std")).map(|e| e.value);
        if let Some(sd_val) = sd {
            assert!(sd_val > 0.0, "Monte Carlo reused frozen snapshot (SD == 0.0)!");
        }
        // Also compare against running MC on an unfrozen copy with the same seed!
        let mut s_unfrozen = Session::from_document(s.document().clone());
        ok_cmd(&mut s_unfrozen, "sheet.unfreeze", json!({ "sheet_id": "res-t" }));
        ok_cmd(&mut s_unfrozen, "project.recalculate", json!({}));
        assert_eq!(mc.tabs, rs(&s_unfrozen, "res-mc").tabs, "Monte Carlo against frozen target must match fresh unfrozen Monte Carlo");
    }
}

#[test]
fn fresh_recalc_clones_and_templates_never_inherit_frozen() {
    // CB-1390 class invariant: duplicating sheets, families, pipelines, or instantiating
    // templates from frozen sheets must NEVER copy `frozen = true` to the newly created sheets.
    let mut s = Session::new();
    ok_cmd(&mut s, "sheet.createData", json!({ "sheet_id": "ds-1", "title": "Orig", "kind": "Column", "rows": 3, "cols": 2 }));
    for r in 0..3 {
        ok_cmd(&mut s, "table.setCell", json!({ "sheet_id": "ds-1", "row": r, "col": 0, "value": 10.0 + r as f64 }));
        ok_cmd(&mut s, "table.setCell", json!({ "sheet_id": "ds-1", "row": r, "col": 1, "value": 20.0 + r as f64 }));
    }
    ok_cmd(&mut s, "stats.run", json!({ "sheet_id": "res-1", "source_sheet_id": "ds-1", "kind": "descriptive" }));
    ok_cmd(&mut s, "sheet.freeze", json!({ "sheet_id": "ds-1" }));
    ok_cmd(&mut s, "sheet.freeze", json!({ "sheet_id": "res-1" }));

    // 1. sheet.duplicate on frozen DataSheet and frozen ResultSheet.
    let dup_ds = ok_cmd(&mut s, "sheet.duplicate", json!({ "sheet_id": "ds-1", "new_sheet_id": "ds-dup" }));
    let _ = dup_ds;
    assert!(!s.document().data_sheet(&SheetId::new("ds-dup")).unwrap().frozen, "sheet.duplicate DataSheet inherited frozen=true");

    let dup_rs = ok_cmd(&mut s, "sheet.duplicate", json!({ "sheet_id": "res-1", "new_sheet_id": "res-dup" }));
    let _ = dup_rs;
    assert!(!rs(&s, "res-dup").frozen, "sheet.duplicate ResultSheet inherited frozen=true");

    // Also duplicate a FrozenStale ResultSheet: the duplicate must be unfrozen AND recalculated live!
    ok_cmd(&mut s, "sheet.unfreeze", json!({ "sheet_id": "ds-1" }));
    ok_cmd(&mut s, "table.setCell", json!({ "sheet_id": "ds-1", "row": 0, "col": 0, "value": 100.0 }));
    assert_eq!(rs(&s, "res-1").status, ResultStatus::FrozenStale);
    ok_cmd(&mut s, "sheet.duplicate", json!({ "sheet_id": "res-1", "new_sheet_id": "res-dup-stale" }));
    assert!(!rs(&s, "res-dup-stale").frozen, "sheet.duplicate FrozenStale ResultSheet inherited frozen=true");
    assert_eq!(rs(&s, "res-dup-stale").status, ResultStatus::UpToDate, "sheet.duplicate of FrozenStale must recompute live");
    assert_matches_fresh_recalc(&s, "after duplicating FrozenStale ResultSheet");
    ok_cmd(&mut s, "sheet.freeze", json!({ "sheet_id": "ds-1" }));

    // 2. sheet.duplicateFamily on frozen DataSheet + frozen ResultSheet.
    let fam_out = ok_cmd(&mut s, "sheet.duplicateFamily", json!({ "sheet_id": "ds-1" }));
    if let Some(ids) = fam_out.payload.get("created_sheet_ids").and_then(Value::as_array) {
        for id in ids.iter().filter_map(Value::as_str) {
            if let Some(ds) = s.document().data_sheet(&SheetId::new(id)) {
                assert!(!ds.frozen, "duplicateFamily DataSheet `{id}` inherited frozen=true");
            }
            if let Some(rs_sheet) = s.document().result_sheet(&SheetId::new(id)) {
                assert!(!rs_sheet.frozen, "duplicateFamily ResultSheet `{id}` inherited frozen=true");
            }
        }
    }

    // 3. sheet.clonePipeline from frozen DataSheet + frozen ResultSheet.
    let clone_out = ok_cmd(&mut s, "sheet.clonePipeline", json!({ "sheet_id": "ds-1", "clear_data": false }));
    if let Some(new_ds_id) = clone_out.payload.get("data_sheet_id").and_then(Value::as_str) {
        assert!(!s.document().data_sheet(&SheetId::new(new_ds_id)).unwrap().frozen, "clonePipeline DataSheet inherited frozen=true");
    }
    if let Some(rids) = clone_out.payload.get("result_sheet_ids").and_then(Value::as_array) {
        for rid in rids.iter().filter_map(Value::as_str) {
            assert!(!rs(&s, rid).frozen, "clonePipeline ResultSheet `{rid}` inherited frozen=true");
        }
    }

    // 4. project.saveTemplate + project.instantiateTemplate must clear frozen flags.
    let ws = TempWorkspace::new("fresh-recalc-tmpl");
    let tmpl_path = ws.workdir.join("frozen.cbtemplate");
    let mut s_io = Session::from_document(s.document().clone()).with_path_policy(ExternalPathPolicy::workdir(&ws.workdir).unwrap());
    ok_cmd(&mut s_io, "project.saveTemplate", json!({ "path": tmpl_path.display().to_string() }));
    let mut s_inst = Session::new().with_path_policy(ExternalPathPolicy::workdir(&ws.workdir).unwrap());
    ok_cmd(&mut s_inst, "project.instantiateTemplate", json!({ "path": tmpl_path.display().to_string() }));
    for ds in &s_inst.document().data_sheets {
        assert!(!ds.frozen, "instantiateTemplate DataSheet `{}` inherited frozen=true", ds.id);
    }
    for rs_sheet in &s_inst.document().result_sheets {
        assert!(!rs_sheet.frozen, "instantiateTemplate ResultSheet `{}` inherited frozen=true", rs_sheet.id);
    }
}
