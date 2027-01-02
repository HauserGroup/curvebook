//! Full-codebase `undo-and-rollback` class guard for `curvebook-engine` (`docs/audit/classes.md`).
//!
//! Guards:
//! 1. Registry-wide `do -> undo -> redo` exactness (`ProjectDocument`, embedded image assets,
//!    checkpoints, graph point formatting, `active_sheet_id`, and `is_dirty()` state) plus
//!    `Effects` read-only / `MODIFIES_IMAGE_ASSETS` / `MODIFIES_CHECKPOINTS` truthfulness.
//! 2. `SingleCellDelta` fast-path undo fidelity for downstream graph point formatting (`CB-1645`)
//!    and secondary sheet mutations (`EmbeddedResultTable` / `LiveTable`).
//! 3. Atomic batch (`Session::execute_atomic_group`) rollback invariance and single-step collapse.
//! 4. Comprehensive frozen `DataSheet` and `ResultSheet` refusal across all mutating commands.
//! 5. Randomized `proptest!` undo/redo/dirty/asset/atomic-rollback state machine.

use crate::prelude::*;
use std::{collections::BTreeSet, fs};

use curvebook_engine::cmd::{self, Effects};
use proptest::collection::vec;
use proptest::prelude::TestCaseError;
use proptest::strategy::{BoxedStrategy, Just, Strategy};
use proptest::{prop_assert, prop_assert_eq, proptest};

use super::common::{TempDir, col_sheet, col_sheet_opts, mv_sheet, xy_sheet};

const SAMPLE_PNG_2X2_B64: &str = "iVBORw0KGgoAAAANSUhEUgAAAAIAAAACCAYAAABytg0kAAAAFUlEQVR4nGP4z8DwHwyBdMP///8bAEbOCPny53p1AAAAAElFTkSuQmCC";

fn seed_undo_fixture() -> Result<Session, String> {
    let mut doc = ProjectDocument::new("Undo Guard Fixture").map_err(|e| e.to_string())?;
    doc.add_info_sheet(InfoSheet::new_preseeded("info-1", "Experiment Info").map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    for sheet in [
        xy_sheet(
            "xy-1",
            "Dose Response",
            "X",
            &[0.1, 1.0, 10.0, 100.0, 1000.0, 10000.0],
            &[("A", &[98.0, 85.0, 52.0, 21.0, 8.0, 4.0]), ("B", &[100.0, 90.0, 60.0, 30.0, 12.0, 6.0])],
        ),
        col_sheet("col-1", "Column Groups", &[("A", &[10.0, 12.0, 11.0, 13.0]), ("B", &[24.0, 26.0, 25.0, 27.0]), ("C", &[40.0, 42.0, 41.0, 43.0])]),
        col_sheet_opts(
            "col-2",
            "Column Retarget",
            ColumnDesignHint::UnpairedReplicates,
            &[
                ("A", &[Some(5.0), Some(6.0), Some(7.0), None]),
                ("B", &[Some(15.0), Some(16.0), Some(17.0), None]),
                ("C", &[Some(25.0), Some(26.0), Some(27.0), None]),
            ],
        ),
        mv_sheet(
            "mv-1",
            "Cohort Table",
            &[],
            &[
                ("Cohort", Some(VariableRole::Categorical), &[Cell::text("Low"), Cell::text("High"), Cell::text("Low")]),
                ("Score", Some(VariableRole::Continuous), &[Cell::number(10.0), Cell::number(20.0), Cell::number(30.0)]),
                ("Scaled", Some(VariableRole::Continuous), &[]),
            ],
        ),
    ] {
        doc.add_data_sheet(sheet).map_err(|e| e.to_string())?;
    }
    let mut s = Session::from_document(doc);
    for (cmd_id, params) in [
        ("sheet.createData", json!({ "sheet_id": "nested-1", "title": "Nested Plates", "kind": "nested", "cols": 2, "rows": 3, "replicates": 2 })),
        ("sheet.createData", json!({ "sheet_id": "xy-dest", "title": "XY Scratch", "kind": "xy", "cols": 2, "rows": 6 })),
        ("sheet.createData", json!({ "sheet_id": "grp-1", "title": "Grouped", "kind": "grouped", "cols": 2, "rows": 3, "replicates": 2 })),
        ("transform.run", json!({ "sheet_id": "res-xform-seed", "source_sheet_id": "xy-1", "kind": "normalize" })),
        ("stats.run", json!({ "sheet_id": "res-anova-seed", "source_sheet_id": "col-1", "kind": "one_way_anova" })),
        ("fit.run", json!({ "sheet_id": "res-fit-seed", "source_sheet_id": "xy-1", "kind": "linear_regression" })),
        ("graph.create", json!({ "sheet_id": "gr-seed", "data_sheet_id": "col-1", "kind": "column" })),
        ("graph.create", json!({ "sheet_id": "gr-uninit", "data_sheet_id": "xy-1", "initialized": false })),
    ] {
        s.execute(cmd_id, params).map_err(|err| format!("fixture setup `{cmd_id}` failed: {err}"))?;
    }
    Ok(s)
}

/// Commands that reset the entire session / undo stack or operate on the undo stack itself.
fn is_session_reset_or_history_cmd(id: &str) -> bool {
    matches!(id, "edit.undo" | "edit.redo" | "file.new" | "project.new" | "project.open" | "project.openExample" | "project.instantiateTemplate")
}

/// Execute `command_id` and assert all undo/redo, dirty-state, and effect-flag invariants.
fn execute_and_verify_undo_invariants(
    session: &mut Session,
    covered: &mut BTreeSet<&'static str>,
    command_id: &'static str,
    params: Value,
) -> Result<CommandOutcome, String> {
    covered.insert(command_id);
    let spec = cmd::registry().get(command_id).ok_or_else(|| format!("command `{command_id}` missing from registry"))?;

    let before_doc = session.document().clone();
    let before_dirty = session.is_dirty();
    let before_undo_depth = session.undo_depth();
    let before_assets = before_doc.image_assets.clone();
    let before_checkpoints = before_doc.checkpoints.clone();

    let outcome = session.execute(command_id, params).map_err(|err| format!("undo guard `{command_id}` failed: {err}"))?;
    assert_eq!(outcome.command_id, command_id);

    let after_doc = session.document().clone();
    let after_dirty = session.is_dirty();
    let doc_changed = after_doc != before_doc;
    let assets_changed = after_doc.image_assets != before_assets;
    let checkpoints_changed = after_doc.checkpoints != before_checkpoints;

    // 1. Read-only classification truthfulness: commands claiming `read_only_hint()` must never
    //    mutate the document, dirty state, or undo stack.
    if spec.effects.read_only_hint() {
        assert!(!outcome.mutated, "read-only command `{command_id}` reported mutated=true");
        assert!(!doc_changed, "read-only command `{command_id}` mutated ProjectDocument");
        assert_eq!(after_dirty, before_dirty, "read-only command `{command_id}` changed dirty state");
        assert_eq!(session.undo_depth(), before_undo_depth, "read-only command `{command_id}` pushed undo entry");
    }

    // 2. Effect flags for undo-snapshot optimizations (`omit_image_assets`, `omit_checkpoints`):
    //    if a command changes image_assets or checkpoints, its spec MUST declare the flag so
    //    `UndoSnapshot` captures them.
    if assets_changed && !is_session_reset_or_history_cmd(command_id) {
        assert!(
            spec.effects.contains(Effects::MODIFIES_IMAGE_ASSETS),
            "command `{command_id}` modified doc.image_assets without Effects::MODIFIES_IMAGE_ASSETS"
        );
    }
    if checkpoints_changed && !is_session_reset_or_history_cmd(command_id) {
        assert!(
            spec.effects.contains(Effects::MODIFIES_CHECKPOINTS),
            "command `{command_id}` modified doc.checkpoints without Effects::MODIFIES_CHECKPOINTS"
        );
    }

    // 3. Exact `do -> undo -> redo` round-trip for every mutating undoable command.
    if outcome.mutated && !is_session_reset_or_history_cmd(command_id) {
        assert!(session.undo_depth() > 0, "mutating undoable command `{command_id}` left undo_depth == 0");
        let undo_out = session.execute("edit.undo", json!({})).map_err(|err| format!("edit.undo after `{command_id}` failed: {err}"))?;
        assert!(undo_out.mutated, "edit.undo after `{command_id}` reported mutated=false");
        assert_eq!(session.document(), &before_doc, "edit.undo after `{command_id}` did not restore exact prior ProjectDocument");
        assert_eq!(session.is_dirty(), before_dirty, "edit.undo after `{command_id}` did not restore prior dirty state ({before_dirty})");

        let redo_out = session.execute("edit.redo", json!({})).map_err(|err| format!("edit.redo after `{command_id}` failed: {err}"))?;
        assert!(redo_out.mutated, "edit.redo after `{command_id}` reported mutated=false");
        assert_eq!(session.document(), &after_doc, "edit.redo after `{command_id}` did not restore exact post-command ProjectDocument");
        assert_eq!(session.is_dirty(), after_dirty, "edit.redo after `{command_id}` did not restore post-command dirty state ({after_dirty})");
    }

    Ok(outcome)
}

fn verify_batch(session: &mut Session, covered: &mut BTreeSet<&'static str>, cmds: &[(&'static str, Value)]) -> Result<(), String> {
    for (id, params) in cmds {
        execute_and_verify_undo_invariants(session, covered, id, params.clone())?;
    }
    Ok(())
}

#[test]
fn undo_rollback_registry_wide_do_undo_redo_and_effects() -> Result<(), String> {
    let mut s = seed_undo_fixture()?;
    let dir = TempDir::new("undo-guard-sweep");
    // Save once so we start from a clean (`is_dirty() == false`) baseline where dirty restoration
    // on `edit.undo` is actively exercised on the very first mutations.
    s.execute("project.save", json!({ "path": dir.child("baseline.curvebook") })).map_err(|e| e.to_string())?;
    assert!(!s.is_dirty(), "baseline save must leave session clean");

    let mut covered = BTreeSet::new();

    let plate_roles: Vec<Value> = (0..96_usize)
        .map(|i| match i {
            0..=1 => json!("Blank"),
            2..=5 => json!({ "role": "treatment", "group_name": "Dose", "dilution_x": ((i - 2) / 2 + 1) as f64, "replicate": ((i - 2) % 2) + 1 }),
            _ => json!("Excluded"),
        })
        .collect();

    verify_batch(
        &mut s,
        &mut covered,
        &[
            ("sheet.createData", json!({ "sheet_id": "xy-extra", "title": "Extra XY", "kind": "xy", "cols": 1, "rows": 3 })),
            ("sheet.rename", json!({ "sheet_id": "xy-extra", "title": "Extra XY Renamed" })),
            ("sheet.duplicate", json!({ "sheet_id": "xy-extra", "new_sheet_id": "xy-dup", "title": "Duplicated XY" })),
            ("sheet.duplicateFamily", json!({ "sheet_id": "xy-1", "prefix": "fam", "clear_data": false })),
            ("sheet.clonePipeline", json!({ "sheet_id": "col-1", "prefix": "pipe", "clear_data": false })),
            ("sheet.freeze", json!({ "sheet_id": "xy-dup" })),
            ("sheet.unfreeze", json!({ "sheet_id": "xy-dup" })),
            ("sheet.setColorTag", json!({ "sheet_id": "xy-extra", "color": "#FF4D4F" })),
            ("sheet.reorder", json!({ "sheet_id": "xy-extra", "index": 0 })),
            ("sheet.select", json!({ "sheet_id": "xy-1" })),
            ("sheet.clearOrigin", json!({ "sheet_id": "xy-1" })),
            ("sheet.addFloatingNote", json!({ "sheet_id": "xy-1", "note_id": "sweep-note-1", "body_markdown": "Sweep note", "fill_color": "blue" })),
            (
                "sheet.updateFloatingNote",
                json!({ "sheet_id": "xy-1", "note_id": "sweep-note-1", "body_markdown": "Updated", "fill_color": "green", "minimized": true }),
            ),
            ("sheet.deleteFloatingNote", json!({ "sheet_id": "xy-1", "note_id": "sweep-note-1" })),
            ("sheet.delete", json!({ "sheet_id": "xy-dup", "cascade": false })),
            ("sheet.extractResultTab", json!({ "result_sheet_id": "res-fit-seed", "sheet_id": "res-tab-sweep", "archetype": "column" })),
            ("table.setCell", json!({ "sheet_id": "xy-extra", "row": 0, "col": 0, "value": 42.0 })),
            ("table.setCells", json!({ "sheet_id": "xy-extra", "edits": [{ "row": 1, "col": 0, "value": 84.0 }] })),
            ("table.setXCells", json!({ "sheet_id": "xy-extra", "edits": [{ "row": 0, "value": 1.0 }, { "row": 1, "value": 2.0 }] })),
            ("sheet.applyPipeline", json!({ "donor_sheet_id": "xy-1", "sheet_id": "xy-extra", "prefix": "Applied " })),
            ("table.setRowTitles", json!({ "sheet_id": "xy-extra", "titles": ["Row A", "Row B"] })),
            ("table.setStudyDesign", json!({ "sheet_id": "xy-extra", "study_design": null })),
            ("table.setGroupTitles", json!({ "sheet_id": "xy-extra", "titles": ["Series One"] })),
            ("table.setTitles", json!({ "sheet_id": "xy-extra", "x_title": "Time", "titles": ["Signal"] })),
            ("table.setSubcolumnTitles", json!({ "sheet_id": "nested-1", "col": 0, "titles": ["Rep 1", "Rep 2"] })),
            ("table.setDisplayDecimals", json!({ "sheet_id": "xy-extra", "col": 0, "decimals": 3 })),
            ("table.excludeCells", json!({ "sheet_id": "xy-extra", "cells": [{ "row": 1, "col": 0 }], "excluded": true })),
            (
                "table.excludeCellsWithReason",
                json!({ "sheet_id": "xy-extra", "coords": [{ "row": 0, "col": 0 }], "reason_tag": "outlier", "note": "sweep" }),
            ),
            ("table.exclusionAuditReport", json!({ "sheet_id": "xy-extra" })),
            ("table.clearCells", json!({ "sheet_id": "xy-extra", "row_start": 0, "row_end": 0, "col_start": 0, "col_end": 0 })),
            ("table.insertRows", json!({ "sheet_id": "xy-extra", "at_row": 1, "count": 2 })),
            ("table.deleteRows", json!({ "sheet_id": "xy-extra", "rows": [1] })),
            ("table.insertColumn", json!({ "sheet_id": "xy-extra", "title": "Inserted Y" })),
            ("table.duplicateColumn", json!({ "sheet_id": "xy-extra", "col": 0, "title": "Duplicated Y" })),
            ("table.deleteColumns", json!({ "sheet_id": "xy-extra", "col": 1 })),
            (
                "table.fillSeries",
                json!({ "sheet_id": "xy-extra", "target": { "kind": "data_column", "col": 0 }, "start_row": 0, "count": 3, "start_value": 1.0, "step": 2.0, "progression": "arithmetic" }),
            ),
            ("table.paste", json!({ "sheet_id": "xy-dest", "start_row": 0, "start_col": 0, "rows": [[1.0, 2.0], [3.0, 4.0]] })),
            ("table.pasteTranspose", json!({ "sheet_id": "xy-dest", "start_row": 0, "start_col": 0, "rows": [[1.0, 2.0], [3.0, 4.0]] })),
            ("table.sortRows", json!({ "sheet_id": "col-1", "by": "column", "col": 0, "direction": "desc" })),
            ("table.reverseRows", json!({ "sheet_id": "col-1" })),
            (
                "table.pasteLink",
                json!({ "target_sheet_id": "xy-dest", "source_sheet_id": "xy-1", "source_range": { "start": { "row": 0, "col": 0 }, "end": { "row": 1, "col": 0 } }, "start_row": 2, "start_col": 0 }),
            ),
            ("table.importCsv", json!({ "sheet_id": "csv-1", "title": "CSV Import", "archetype": "column", "csv": "Ctrl,Drug\n10,20\n12,24\n" })),
            ("table.exportCsv", json!({ "sheet_id": "xy-1" })),
            ("table.setVariableRole", json!({ "sheet_id": "mv-1", "col": 0, "role": "Categorical" })),
            ("table.recodeLevels", json!({ "sheet_id": "mv-1", "col": 0, "mappings": { "Low": "Control" } })),
            ("table.setCategoricalOrder", json!({ "sheet_id": "mv-1", "col": 0, "order": ["Control", "High"] })),
            ("table.setCalculatedVariable", json!({ "sheet_id": "mv-1", "col": 2, "title": "Scaled", "formula": "= [Score] * 2" })),
            ("table.unlinkCalculatedVariable", json!({ "sheet_id": "mv-1", "col": 2 })),
            (
                "table.simulateXy",
                json!({ "sheet_id": "sim-1", "row_count": 6, "replicates": 1, "x_min": 0.0, "x_max": 5.0, "equation_id": "linear", "parameters": { "slope": 2.0, "intercept": 1.0 }, "seed": 7 }),
            ),
            ("table.convertArchetype", json!({ "sheet_id": "csv-1", "target_kind": "Grouped", "allow_lossy": true })),
            ("table.setSubcolumnMode", json!({ "sheet_id": "csv-1", "subcolumn_mode": "raw_replicates", "replicates": 2 })),
            ("table.setRowTitlesExpanded", json!({ "sheet_id": "xy-extra", "expanded": true })),
            ("table.setColumnDesignHint", json!({ "sheet_id": "col-2", "design_hint": "PairedRepeatedMeasures" })),
            ("table.setXyMode", json!({ "sheet_id": "xy-extra", "x_mode": "elapsed_time" })),
            ("table.setGroupedStructure", json!({ "sheet_id": "csv-1", "row_numeric_spacing": [1.0, 2.0] })),
            (
                "table.importPlateMap",
                json!({ "sheet_id": "plate-1", "title": "Plate 96", "geometry": "Wells96", "values": vec![10.0_f64; 96], "roles": plate_roles, "subtract_blank_mean": true }),
            ),
            (
                "table.importTidyLong",
                json!({ "sheet_id": "tidy-1", "title": "Tidy Long", "csv": "Group,Value\nCtrl,10\nCtrl,12\nDrug,20\nDrug,22\n", "mapping": { "group_col": "Group", "value_col": "Value" } }),
            ),
            (
                "table.randomizeGroups",
                json!({ "sheet_id": "rand-1", "groups": [{ "label": "Vehicle", "weight": 1 }, { "label": "Drug", "weight": 1 }], "subject_count": 8, "scheme": "permuted_block", "block_sizes": [4], "seed": 17 }),
            ),
            ("table.randomSampleRows", json!({ "sheet_id": "sample-1", "source_sheet_id": "tidy-1", "sample_size": 2, "seed": 19 })),
            (
                "table.simulateDistributions",
                json!({ "sheet_id": "dist-1", "n_rows": 8, "seed": 23, "columns": [{ "name": "Unif", "distribution": "uniform", "min": 0.0, "max": 1.0 }, { "name": "Norm", "distribution": "gaussian", "mean": 5.0, "sd": 1.5 }] }),
            ),
        ],
    )?;

    let info_id = s.document().info_sheets.first().ok_or_else(|| String::from("missing info sheet"))?.id.as_str().to_owned();
    let eq_dir = TempDir::new("undo-guard-eq");
    s.execute("sheet.createData", json!({ "sheet_id": "pval-1", "title": "P Stack", "kind": "column", "cols": 1, "rows": 4 }))
        .map_err(|e| e.to_string())?;
    s.execute(
        "table.setCells",
        json!({ "sheet_id": "pval-1", "edits": [{ "row": 0, "col": 0, "value": 0.001 }, { "row": 1, "col": 0, "value": 0.02 }, { "row": 2, "col": 0, "value": 0.04 }, { "row": 3, "col": 0, "value": 0.50 }] }),
    )
    .map_err(|e| e.to_string())?;

    verify_batch(
        &mut s,
        &mut covered,
        &[
            ("info.create", json!({ "sheet_id": "info-sweep", "title": "Sweep Info", "preseeded": true, "select": false })),
            ("info.linkToDataSheet", json!({ "data_sheet_id": "pval-1", "info_sheet_id": "info-sweep" })),
            ("info.setNote", json!({ "sheet_id": info_id, "text": "Baseline experimental log" })),
            ("info.setConstant", json!({ "sheet_id": info_id, "name": "TempC", "value": 37.0 })),
            ("info.removeConstant", json!({ "sheet_id": info_id, "name": "TempC" })),
            ("analyze.run", json!({})),
            ("transform.run", json!({ "sheet_id": "res-xform", "source_sheet_id": "xy-1", "kind": "normalize" })),
            ("stats.run", json!({ "sheet_id": "res-anova", "source_sheet_id": "col-1", "kind": "one_way_anova" })),
            (
                "stats.pvalueStack",
                json!({ "sheet_id": "res-pstack", "source_sheet_id": "pval-1", "method": "benjamini_hochberg", "threshold": 0.05 }),
            ),
            ("fit.run", json!({ "sheet_id": "res-fit", "source_sheet_id": "xy-1", "kind": "linear_regression" })),
            ("fit.cloneBuiltinEquation", json!({ "builtin_id": "michaelis_menten", "new_id": "undo_mm_custom", "dir": eq_dir.path() })),
            ("fit.listUserEquations", json!({ "dir": eq_dir.path() })),
            ("fit.getUserEquation", json!({ "id": "undo_mm_custom", "dir": eq_dir.path() })),
            (
                "fit.saveUserEquation",
                json!({ "id": "undo_hill_custom", "name": "Undo Hill", "dsl_source": "Y = Vmax * X^h / (K^h + X^h)", "overwrite": true, "dir": eq_dir.path() }),
            ),
            ("fit.deleteUserEquation", json!({ "id": "undo_hill_custom", "dir": eq_dir.path() })),
            ("analysis.add", json!({ "sheet_id": "res-ba", "source_sheet_id": "col-1", "kind": "stats.bland_altman" })),
            ("analysis.run", json!({ "sheet_id": "res-col", "source_sheet_id": "col-1", "kind": "descriptive_stats" })),
            ("analysis.updateParams", json!({ "sheet_id": "res-anova", "confidence_percent": 99.0 })),
            ("analysis.retargetData", json!({ "sheet_id": "res-anova", "source_sheet_id": "col-2" })),
            ("analysis.exportJson", json!({ "sheet_id": "res-anova" })),
            ("analysis.exportCsv", json!({ "sheet_id": "res-anova" })),
            ("result.generateReport", json!({ "result_sheet_id": "res-anova", "format": "markdown" })),
            ("graph.create", json!({ "sheet_id": "gr-1", "data_sheet_id": "xy-1", "kind": "xy" })),
            ("graph.create", json!({ "sheet_id": "gr-col", "data_sheet_id": "col-2", "initialized": false })),
            ("graph.initialize", json!({ "sheet_id": "gr-col", "kind": "column", "title": "Column Summary" })),
            ("graph.setKind", json!({ "sheet_id": "gr-col", "kind": "column" })),
            ("graph.setSpec", json!({ "sheet_id": "gr-col", "title": "Updated Column Title" })),
            ("graph.setAxes", json!({ "sheet_id": "gr-1", "x_axis": { "scale": "log10" } })),
            (
                "graph.setAdditionalTicks",
                json!({ "sheet_id": "gr-1", "axis": "x", "ticks": [{ "value": 10.0, "label": "EC50", "draw_gridline": true }] }),
            ),
            ("graph.setSeries", json!({ "sheet_id": "gr-1", "series_index": 0, "color": "#1F77B4CC" })),
            ("graph.setRegressionOverlay", json!({ "sheet_id": "gr-1", "result_sheet_id": "res-fit", "series_index": 0 })),
            ("graph.addComparisonBrackets", json!({ "sheet_id": "gr-col", "result_sheet_id": "res-anova", "significant_only": false })),
            (
                "graph.setCompactLetterDisplay",
                json!({ "sheet_id": "gr-col", "result_sheet_id": "res-anova", "pairwise_display_mode": "brackets_and_compact_letter_display", "ordering": "descending_mean", "uppercase": false }),
            ),
            ("graph.addAnnotation", json!({ "sheet_id": "gr-1", "kind": "text", "text": "Peak", "x_pt": 180.0, "y_pt": 60.0 })),
            ("graph.applyStyle", json!({ "sheet_id": "gr-col", "style": { "palette": "PaulTolMuted", "frame_preset": "PlainBoxed" } })),
            ("graph.applyStyleFrom", json!({ "sheet_id": "gr-col", "donor_sheet_id": "gr-1" })),
            ("graph.updateFigureStyle", json!({ "sheet_id": "gr-col" })),
            ("graph.linkAxes", json!({ "axis": "y", "sheet_ids": ["gr-1", "gr-col"], "group_id": "undo-link-y", "name": "Shared Y" })),
            ("graph.unlinkAxes", json!({ "sheet_id": "gr-col", "axis": "y" })),
            ("graph.dismissAdvisory", json!({ "sheet_id": "gr-col", "code": "advisory_angle_encoding" })),
            ("graph.restoreAdvisories", json!({ "sheet_id": "gr-col" })),
            ("graph.setDirectLabelOffset", json!({ "sheet_id": "gr-1", "series_index": 0, "offset_pt": [4.0, -3.0] })),
            ("graph.applyCanvasPreset", json!({ "sheet_id": "gr-col", "preset": "SingleColumn88mm", "resize_mode": "KeepTypographyPt" })),
            ("graph.preflightCheck", json!({ "sheet_id": "gr-col" })),
            ("graph.editCaption", json!({ "sheet_id": "gr-col", "action": "init_auto" })),
            (
                "graph.formatSelectedPoints",
                json!({ "sheet_id": "gr-1", "points": [{ "series_index": 0, "point_index": 0 }], "color": "#D55E00", "symbol": "diamond", "size_pt": 7.0 }),
            ),
            (
                "layout.create",
                json!({ "sheet_id": "lay-1", "title": "Figure 1", "preset": "double_column", "grid_template": [1, 2], "panel_badges": "uppercase" }),
            ),
            ("layout.setSpec", json!({ "sheet_id": "lay-1", "orientation": "landscape" })),
            ("layout.addPanel", json!({ "sheet_id": "lay-1", "kind": "graph", "graph_sheet_id": "gr-1", "bounds_pt": [20.0, 20.0, 220.0, 140.0] })),
            (
                "layout.addPanel",
                json!({ "sheet_id": "lay-1", "kind": "graph", "graph_sheet_id": "gr-col", "bounds_pt": [260.0, 20.0, 220.0, 140.0] }),
            ),
            ("layout.alignOrigins", json!({ "sheet_id": "lay-1", "align": true })),
            ("layout.applyCanvasPreset", json!({ "sheet_id": "lay-1", "preset": "DoubleColumn180mm", "resize_mode": "KeepTypographyPt" })),
            ("edit.pasteResultTable", json!({ "source_sheet_id": "res-fit", "target_sheet_id": "gr-1", "bounds_pt": [40.0, 40.0, 140.0, 60.0] })),
            ("layout.distribute", json!({ "sheet_id": "lay-1", "axis": "horizontal", "mode": "fixed_gap", "gap_pt": 11.34 })),
            ("layout.equalizeScaling", json!({ "sheet_id": "lay-1", "mode": "match_smallest" })),
            ("layout.reorderPanel", json!({ "sheet_id": "lay-1", "panel_index": 0, "action": "bring_to_front" })),
        ],
    )?;

    let g_img = execute_and_verify_undo_invariants(
        &mut s,
        &mut covered,
        "graph.insertImage",
        json!({ "sheet_id": "gr-1", "bytes_base64": SAMPLE_PNG_2X2_B64, "bounds_pt": [12.0, 12.0, 48.0, 48.0], "rotation_deg": 0.0, "lock_aspect_ratio": true, "border": { "width_pt": 1.0, "color": "#222222", "dash": "solid" } }),
    )?;
    let g_ann_idx = g_img.payload.get("annotation_index").and_then(Value::as_u64).unwrap_or(0);
    let g_asset_id = g_img.payload.get("asset_id").and_then(Value::as_str).unwrap_or_default().to_owned();
    verify_batch(
        &mut s,
        &mut covered,
        &[
            (
                "graph.updateImage",
                json!({ "sheet_id": "gr-1", "annotation_index": g_ann_idx, "width_pt": 64.0, "rotation_deg": 15.0, "crop": { "left_pt": 2.0, "right_pt": 2.0 }, "border": null }),
            ),
            (
                "layout.insertImage",
                json!({ "sheet_id": "lay-1", "panel_id": "img-undo-1", "asset_id": g_asset_id, "bounds_pt": [10.0, 170.0, 40.0, 40.0], "badge_override": "C" }),
            ),
            (
                "layout.updateImage",
                json!({ "sheet_id": "lay-1", "panel_id": "img-undo-1", "height_pt": 48.0, "rotation_deg": -10.0, "crop": { "top_pt": 1.0, "bottom_pt": 1.0 }, "border": { "width_pt": 0.75, "color": "#000000", "dash": "dashed" } }),
            ),
            (
                "edit.pasteImage",
                json!({ "target_sheet_id": "lay-1", "panel_id": "img-undo-pasted", "bytes_base64": SAMPLE_PNG_2X2_B64, "bounds_pt": [60.0, 170.0, 32.0, 32.0] }),
            ),
            ("layout.removePanel", json!({ "sheet_id": "lay-1", "panel_id": "img-undo-pasted" })),
        ],
    )?;

    verify_batch(
        &mut s,
        &mut covered,
        &[
            ("export.svg", json!({ "sheet_id": "gr-1", "path": dir.child("g.svg") })),
            ("export.pdf", json!({ "sheet_id": "gr-1", "path": dir.child("g.pdf") })),
            ("export.png", json!({ "sheet_id": "gr-1", "path": dir.child("g.png"), "width_px": 64, "height_px": 48, "dpi": 72 })),
            ("export.tiff", json!({ "sheet_id": "gr-1", "path": dir.child("g.tiff"), "width_px": 64, "height_px": 48, "dpi": 72 })),
            ("export.jpg", json!({ "sheet_id": "gr-1", "path": dir.child("g.jpg"), "width_px": 64, "height_px": 48, "dpi": 72 })),
            ("export.pptx", json!({ "sheet_ids": ["gr-1"], "path": dir.child("deck.pptx"), "dpi": 72 })),
            ("export.docx", json!({ "figure_sheet_ids": ["gr-1"], "path": dir.child("report.docx"), "dpi": 72 })),
            ("graph.exportSvg", json!({ "sheet_id": "gr-col", "path": dir.child("g2.svg") })),
            ("graph.exportPdf", json!({ "sheet_id": "gr-col", "path": dir.child("g2.pdf") })),
            ("graph.exportPng", json!({ "sheet_id": "gr-col", "path": dir.child("g2.png"), "width_px": 64, "height_px": 48, "dpi": 72 })),
            ("graph.exportEmf", json!({ "sheet_id": "gr-col", "path": dir.child("g2.emf") })),
            ("layout.exportEmf", json!({ "sheet_id": "lay-1", "path": dir.child("l1.emf") })),
            ("project.inspect", json!({})),
            ("project.audit", json!({})),
            ("project.recalculate", json!({})),
            ("project.createCheckpoint", json!({ "name": "cp-undo", "note": "undo baseline" })),
            ("project.listCheckpoints", json!({})),
            ("project.restoreCheckpoint", json!({ "name": "cp-undo" })),
            ("project.deleteCheckpoint", json!({ "name": "cp-undo" })),
            ("edit.undo", json!({})),
            ("edit.redo", json!({})),
        ],
    )?;

    let saved =
        execute_and_verify_undo_invariants(&mut s, &mut covered, "project.save", json!({ "path": dir.child("saved.cbproj"), "return_bytes": true }))?;
    let saved_b64 = saved.payload["bytes_base64"].as_str().ok_or_else(|| String::from("missing bytes_base64"))?.to_owned();
    let tpl_saved = execute_and_verify_undo_invariants(&mut s, &mut covered, "project.saveTemplate", json!({ "return_bytes": true }))?;
    let tpl_b64 = tpl_saved.payload["bytes_base64"].as_str().ok_or_else(|| String::from("missing template bytes_base64"))?.to_owned();
    let _ = execute_and_verify_undo_invariants(
        &mut s,
        &mut covered,
        "project.exportPzfx",
        json!({ "path": dir.child("exported.pzfx"), "return_bytes": true }),
    )?;
    let _ = execute_and_verify_undo_invariants(
        &mut s,
        &mut covered,
        "project.exportPrism",
        json!({ "path": dir.child("exported.prism"), "experimental": true, "return_bytes": false }),
    )?;

    let mut xlsx_zip = curvebook_format::ZipWriter::new();
    for (name, bytes) in [
        ("xl/workbook.xml", br#"<?xml version="1.0" encoding="UTF-8"?><workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheets><sheet name="Sheet1" sheetId="1" r:id="rId1"/></sheets></workbook>"#.as_slice()),
        ("xl/_rels/workbook.xml.rels", br#"<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/></Relationships>"#.as_slice()),
        ("xl/worksheets/sheet1.xml", br#"<?xml version="1.0" encoding="UTF-8"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData><row r="1"><c r="A1" t="inlineStr"><is><t>X</t></is></c><c r="B1" t="inlineStr"><is><t>Y</t></is></c></row><row r="2"><c r="A2"><v>1</v></c><c r="B2"><v>2</v></c></row></sheetData></worksheet>"#.as_slice()),
    ] {
        xlsx_zip.add_file(name, bytes.to_vec()).map_err(|e| e.to_string())?;
    }
    let xlsx_bytes = xlsx_zip.finish().map_err(|e| e.to_string())?;
    let xlsx_a = dir.child("undo_a.xlsx");
    let xlsx_b = dir.child("undo_b.xlsx");
    fs::write(&xlsx_a, &xlsx_bytes).map_err(|e| e.to_string())?;
    fs::write(&xlsx_b, &xlsx_bytes).map_err(|e| e.to_string())?;

    verify_batch(
        &mut s,
        &mut covered,
        &[
            ("table.importPrism", json!({ "bytes_base64": saved_b64 })),
            (
                "table.importPzfx",
                json!({ "xml": "<PrismFile><Table ID=\"T1\" TableType=\"XY\"><Title>Imported XY</Title><XColumn><Title>X</Title><Subcolumn><d>1</d><d>2</d></Subcolumn></XColumn><YColumn><Title>Y</Title><Subcolumn><d>10</d><d>20</d></Subcolumn></YColumn></Table></PrismFile>" }),
            ),
            ("table.importXlsx", json!({ "path": xlsx_a, "link": true })),
        ],
    )?;
    let (xlsx_sheet_id, xlsx_region_id) = s
        .document()
        .data_sheets
        .iter()
        .find_map(|ds| ds.linked_regions.first().map(|r| (ds.id.as_str().to_owned(), r.id.clone())))
        .ok_or_else(|| String::from("expected linked region from table.importXlsx"))?;
    verify_batch(
        &mut s,
        &mut covered,
        &[
            ("table.relinkSource", json!({ "sheet_id": xlsx_sheet_id, "region_id": xlsx_region_id, "path": xlsx_b })),
            ("project.merge", json!({ "bytes_base64": saved_b64, "merged_at": "unix:1700000000" })),
            ("file.new", json!({ "title": "Reset File" })),
            ("project.open", json!({ "bytes_base64": saved_b64 })),
            ("project.new", json!({ "title": "Reset Project" })),
            ("project.openExample", json!({ "example_id": "dose-response-4pl", "mode": "starter" })),
            ("project.instantiateTemplate", json!({ "bytes_base64": tpl_b64, "title": "Template Instance" })),
        ],
    )?;

    let registry_ids: BTreeSet<&'static str> = cmd::registry().specs().map(|s| s.id).collect();
    assert_eq!(covered, registry_ids, "undo-and-rollback registry sweep must cover every registered command");
    Ok(())
}

/// Guards `CB-1645`: `SingleCellDelta` fast-path undo must restore downstream graph point
/// formatting removed by recalculation (e.g. a row filter shrinking a derived table and pruning
/// out-of-bounds `point_overrides` on a downstream graph).
#[test]
fn undo_rollback_single_cell_delta_downstream_point_formatting() -> Result<(), String> {
    let mut doc = ProjectDocument::new("CB-1645 Guard").map_err(|e| e.to_string())?;
    doc.add_data_sheet(col_sheet("tbl-1", "Input", &[("A", &[1.0, 2.0, 3.0, 4.0, 5.0])])).map_err(|e| e.to_string())?;
    let mut s = Session::from_document(doc);

    // Filtered transform `[A] > 0` keeps all 5 rows initially.
    s.execute(
        "transform.run",
        json!({
            "sheet_id": "res-filt",
            "source_sheet_id": "tbl-1",
            "kind": "select_and_transform",
            "filter_formula": "[A] > 0"
        }),
    )
    .map_err(|e| format!("select_and_transform failed: {e}"))?;
    s.execute("graph.create", json!({ "sheet_id": "gr-filt", "data_sheet_id": "res-filt", "kind": "column" }))
        .map_err(|e| format!("graph.create failed: {e}"))?;
    s.execute(
        "graph.formatSelectedPoints",
        json!({
            "sheet_id": "gr-filt",
            "points": [{ "series_index": 0, "point_index": 4 }],
            "color": "#D55E00",
            "size_pt": 9.0
        }),
    )
    .map_err(|e| format!("formatSelectedPoints failed: {e}"))?;

    // Save so we also verify dirty-flag restoration across the fast-path `SingleCellDelta`.
    let dir = TempDir::new("cb1645-guard");
    s.execute("project.save", json!({ "path": dir.child("cb1645.curvebook") })).map_err(|e| e.to_string())?;
    assert!(!s.is_dirty());

    let before_doc = s.document().clone();
    let before_overrides =
        before_doc.graph_sheet(&SheetId::new("gr-filt")).ok_or_else(|| String::from("missing gr-filt"))?.spec.point_overrides.clone();
    assert_eq!(before_overrides.len(), 1, "expected 1 point override on point 4 before edit");

    // Trigger `table.setCell` (the `SingleCellDelta` fast path): setting row 4 to -1.0 shrinks
    // `res-filt` from 5 rows to 4 rows, pruning point_index 4's override on `gr-filt`.
    s.execute("table.setCell", json!({ "sheet_id": "tbl-1", "row": 4, "col": 0, "value": -1.0 }))
        .map_err(|e| format!("table.setCell failed: {e}"))?;
    assert!(s.is_dirty());
    let after_doc = s.document().clone();
    let after_overrides =
        after_doc.graph_sheet(&SheetId::new("gr-filt")).ok_or_else(|| String::from("missing gr-filt"))?.spec.point_overrides.clone();
    assert!(after_overrides.is_empty(), "shrinking filtered table should prune point 4 override");

    // Undo MUST restore the exact prior document including point 4's override AND dirty=false.
    s.execute("edit.undo", json!({})).map_err(|e| format!("edit.undo failed: {e}"))?;
    let undone_overrides =
        s.document().graph_sheet(&SheetId::new("gr-filt")).ok_or_else(|| String::from("missing gr-filt"))?.spec.point_overrides.clone();
    assert_eq!(undone_overrides, before_overrides, "CB-1645: edit.undo after SingleCellDelta lost downstream graph point formatting");
    assert_eq!(s.document(), &before_doc, "edit.undo must restore exact prior ProjectDocument");
    assert!(!s.is_dirty(), "edit.undo back to saved state must clear dirty flag");

    // Redo MUST replay the edit and prune point 4's override again.
    s.execute("edit.redo", json!({})).map_err(|e| format!("edit.redo failed: {e}"))?;
    assert_eq!(s.document(), &after_doc, "edit.redo must restore exact post-edit ProjectDocument");
    assert!(s.is_dirty());
    Ok(())
}

/// Guards atomic batch (`Session::execute_atomic_group`) rollback on failure and 1-step collapse
/// on success, including embedded image assets, checkpoints, and dirty-state restoration.
#[test]
fn undo_rollback_atomic_batch_and_failure_invariance() -> Result<(), String> {
    let mut s = seed_undo_fixture()?;
    let dir = TempDir::new("undo-atomic-guard");
    s.execute("project.save", json!({ "path": dir.child("atomic.curvebook") })).map_err(|e| e.to_string())?;
    assert!(!s.is_dirty());

    // 1. Multi-step failing atomic group: cell edit + image insert + checkpoint + failing command.
    let before_session = s.clone();
    let fail_res: Result<(), EngineError> = s.execute_atomic_group(|sess| {
        sess.execute("table.setCell", json!({ "sheet_id": "col-1", "row": 0, "col": 0, "value": 999.0 }))?;
        sess.execute(
            "graph.insertImage",
            json!({ "sheet_id": "gr-seed", "bytes_base64": SAMPLE_PNG_2X2_B64, "bounds_pt": [10.0, 10.0, 40.0, 40.0] }),
        )?;
        sess.execute("project.createCheckpoint", json!({ "name": "cp-rolled-back" }))?;
        // Step 4 fails with NotFound.
        sess.execute("sheet.rename", json!({ "sheet_id": "does-not-exist", "title": "Boom" }))?;
        Ok(())
    });
    assert!(fail_res.is_err(), "atomic group with failing final step must return Err");
    assert_eq!(s.document(), before_session.document(), "failed atomic group must roll back ProjectDocument");
    assert_eq!(s.document().image_assets, before_session.document().image_assets, "failed atomic group must roll back image_assets");
    assert_eq!(s.document().checkpoints, before_session.document().checkpoints, "failed atomic group must roll back checkpoints");
    assert_eq!(s.is_dirty(), before_session.is_dirty(), "failed atomic group must preserve dirty=false");
    assert_eq!(s.undo_depth(), before_session.undo_depth(), "failed atomic group must not push undo entries");
    assert_eq!(s.redo_depth(), before_session.redo_depth(), "failed atomic group must not alter redo stack");

    // 2. Succeeding atomic group collapses all mutations into ONE undo step.
    let pre_group_doc = s.document().clone();
    let pre_group_undo = s.undo_depth();
    s.execute_atomic_group(|sess| -> Result<(), EngineError> {
        sess.execute("table.setCell", json!({ "sheet_id": "col-1", "row": 0, "col": 0, "value": 777.0 }))?;
        sess.execute(
            "graph.insertImage",
            json!({ "sheet_id": "gr-seed", "bytes_base64": SAMPLE_PNG_2X2_B64, "bounds_pt": [12.0, 12.0, 40.0, 40.0] }),
        )?;
        sess.execute("project.createCheckpoint", json!({ "name": "cp-atomic-ok" }))?;
        Ok(())
    })
    .map_err(|e| format!("succeeding atomic group failed: {e}"))?;

    assert_eq!(s.undo_depth(), pre_group_undo + 1, "succeeding atomic group must collapse into 1 undo step");
    assert!(s.is_dirty(), "succeeding atomic group must mark session dirty");
    let post_group_doc = s.document().clone();
    assert!(!post_group_doc.image_assets.is_empty(), "atomic group should have added image asset");
    assert!(!post_group_doc.checkpoints.is_empty(), "atomic group should have added checkpoint");

    // Single Undo restores exact pre-group doc (including empty image_assets & checkpoints) and dirty=false.
    s.execute("edit.undo", json!({})).map_err(|e| e.to_string())?;
    assert_eq!(s.document(), &pre_group_doc, "1 undo after atomic group must restore exact prior doc");
    assert!(!s.is_dirty(), "1 undo after atomic group from clean save must clear dirty");

    // Single Redo restores exact post-group doc and dirty=true.
    s.execute("edit.redo", json!({})).map_err(|e| e.to_string())?;
    assert_eq!(s.document(), &post_group_doc, "1 redo after atomic group must restore exact post-group doc");
    assert!(s.is_dirty());

    // 3. F6: Atomic group containing [project.save, table.setCell] ends dirty; undoing a later
    //    edit back to that unsaved post-group state must stay dirty=true.
    let save_path_f6 = dir.child("f6_atomic.curvebook");
    s.execute_atomic_group(|sess| -> Result<(), EngineError> {
        sess.execute("project.save", json!({ "path": save_path_f6 }))?;
        sess.execute("table.setCell", json!({ "sheet_id": "col-1", "row": 0, "col": 0, "value": 888.0 }))?;
        Ok(())
    })
    .map_err(|e| format!("F6 atomic group failed: {e}"))?;
    assert!(s.is_dirty(), "F6: [save, setCell] atomic group must end dirty");
    s.execute("table.setCell", json!({ "sheet_id": "col-1", "row": 0, "col": 0, "value": 999.0 })).map_err(|e| e.to_string())?;
    s.execute("edit.undo", json!({})).map_err(|e| e.to_string())?;
    assert!(s.is_dirty(), "F6: undoing back to unsaved [save, setCell] state must remain dirty=true");

    // 4. F7: execute_batch_atomic divergent-save rollback must clear clean_undo_depth so editing
    //    and undoing back to baseline stays dirty=true (disk now holds the divergent save).
    let save_path_f7 = dir.child("f7_batch.curvebook");
    s.execute("project.save", json!({ "path": save_path_f7 })).map_err(|e| e.to_string())?;
    assert!(!s.is_dirty());
    let batch_res = s.execute_batch_atomic(
        &[
            curvebook_engine::services::BatchCommandStep::new("table.setCell", json!({ "sheet_id": "col-1", "row": 0, "col": 0, "value": 321.0 })),
            curvebook_engine::services::BatchCommandStep::new("project.save", json!({ "path": save_path_f7 })),
            curvebook_engine::services::BatchCommandStep::new("sheet.rename", json!({ "sheet_id": "missing", "title": "Fail" })),
        ],
        Caller::Ui,
        &std::sync::atomic::AtomicBool::new(false),
    );
    assert!(batch_res.is_err(), "F7 batch must fail on step 3");
    assert!(s.is_dirty(), "F7: divergent same-path save rollback must mark session dirty");
    s.execute("table.setCell", json!({ "sheet_id": "col-1", "row": 0, "col": 0, "value": 654.0 })).map_err(|e| e.to_string())?;
    s.execute("edit.undo", json!({})).map_err(|e| e.to_string())?;
    assert!(s.is_dirty(), "F7: edit+undo after divergent-save rollback must stay dirty=true");

    // 5. F13: SingleCellDelta fast-path undo/redo must restore active_sheet_id selection.
    s.execute("sheet.select", json!({ "sheet_id": "col-2" })).map_err(|e| e.to_string())?;
    assert_eq!(s.document().active_sheet_id.as_ref().map(SheetId::as_str), Some("col-2"));
    s.execute("table.setCell", json!({ "sheet_id": "col-1", "row": 0, "col": 0, "value": 123.0 })).map_err(|e| e.to_string())?;
    s.execute("sheet.select", json!({ "sheet_id": "col-1" })).map_err(|e| e.to_string())?;
    assert_eq!(s.document().active_sheet_id.as_ref().map(SheetId::as_str), Some("col-1"));
    s.execute("edit.undo", json!({})).map_err(|e| e.to_string())?;
    assert_eq!(
        s.document().active_sheet_id.as_ref().map(SheetId::as_str),
        Some("col-2"),
        "F13: SingleCellDelta undo must restore prior active_sheet_id"
    );
    Ok(())
}

/// Guards F11 & F12: upstream MV recodeLevels, column rename, column insert, and sheet rename must
/// never mutate frozen downstream `ResultSheet`s or frozen downstream `DataSheet`s.
#[test]
fn undo_rollback_upstream_edits_never_mutate_frozen_dependents() -> Result<(), String> {
    let mut s = seed_undo_fixture()?;
    s.execute(
        "transform.run",
        json!({
            "sheet_id": "res-mv-frozen",
            "source_sheet_id": "mv-1",
            "kind": "select_and_transform",
            "filter_formula": "[Cohort] == \"Low\" && [Score] > 0"
        }),
    )
    .map_err(|e| e.to_string())?;
    s.execute("sheet.freeze", json!({ "sheet_id": "res-mv-frozen" })).map_err(|e| e.to_string())?;
    let frozen_before =
        s.document().result_sheet(&SheetId::new("res-mv-frozen")).ok_or_else(|| String::from("missing res-mv-frozen"))?.analysis.clone();

    s.execute("table.recodeLevels", json!({ "sheet_id": "mv-1", "col": 0, "mappings": { "Low": "Ctrl" } })).map_err(|e| e.to_string())?;
    s.execute("table.setTitles", json!({ "sheet_id": "mv-1", "titles": ["Arm", "ScoreVal", "Scaled"] })).map_err(|e| e.to_string())?;
    s.execute("table.insertColumn", json!({ "sheet_id": "mv-1", "at_col": 0, "title": "Inserted", "role": "Continuous" }))
        .map_err(|e| e.to_string())?;
    s.execute("sheet.rename", json!({ "sheet_id": "mv-1", "title": "Renamed Cohort" })).map_err(|e| e.to_string())?;

    let frozen_after =
        s.document().result_sheet(&SheetId::new("res-mv-frozen")).ok_or_else(|| String::from("missing res-mv-frozen"))?.analysis.clone();
    assert_eq!(
        frozen_after, frozen_before,
        "F11/F12: upstream recodeLevels/setTitles/insertColumn/rename must never mutate a frozen downstream ResultSheet's AnalysisSpec"
    );
    Ok(())
}

/// Guards frozen `DataSheet` and `ResultSheet` refusal across mutating commands.
#[test]
fn undo_rollback_frozen_data_and_result_sheet_refusal() -> Result<(), String> {
    let mut s = seed_undo_fixture()?;
    // Add a floating note and an info sheet before freezing so update/delete/link reach FrozenSheet.
    let note_out = s.execute("sheet.addFloatingNote", json!({ "sheet_id": "xy-1", "body_markdown": "note" })).map_err(|e| e.to_string())?;
    let note_id = note_out.payload["note_id"].as_str().unwrap_or("note-1").to_owned();
    s.execute("table.setCalculatedVariable", json!({ "sheet_id": "mv-1", "col": 2, "title": "Scaled", "formula": "= [Score] * 2" }))
        .map_err(|e| e.to_string())?;

    // Freeze DataSheets (XY, Column, Grouped, MV, Nested) and ResultSheets (ANOVA, Fit, Transform).
    for sid in ["xy-1", "col-1", "grp-1", "mv-1", "nested-1", "res-anova-seed", "res-fit-seed", "res-xform-seed"] {
        s.execute("sheet.freeze", json!({ "sheet_id": sid })).map_err(|e| format!("freeze `{sid}` failed: {e}"))?;
    }

    let mutating_on_frozen: Vec<(&str, Value)> = vec![
        // Data sheet mutations
        ("sheet.rename", json!({ "sheet_id": "xy-1", "title": "Hacked" })),
        ("sheet.delete", json!({ "sheet_id": "xy-1", "cascade": false })),
        ("sheet.addFloatingNote", json!({ "sheet_id": "xy-1", "body_markdown": "blocked" })),
        ("sheet.updateFloatingNote", json!({ "sheet_id": "xy-1", "note_id": note_id, "minimized": true })),
        ("sheet.deleteFloatingNote", json!({ "sheet_id": "xy-1", "note_id": note_id })),
        ("table.setCell", json!({ "sheet_id": "xy-1", "row": 0, "col": 0, "value": 99.0 })),
        ("table.setCells", json!({ "sheet_id": "xy-1", "edits": [{ "row": 0, "col": 0, "value": 99.0 }] })),
        ("table.setXCells", json!({ "sheet_id": "xy-1", "edits": [{ "row": 0, "value": 99.0 }] })),
        ("table.setRowTitles", json!({ "sheet_id": "xy-1", "titles": ["R1"] })),
        ("table.setGroupTitles", json!({ "sheet_id": "xy-1", "titles": ["G1"] })),
        ("table.setTitles", json!({ "sheet_id": "xy-1", "titles": ["T1"] })),
        ("table.setSubcolumnTitles", json!({ "sheet_id": "nested-1", "col": 0, "titles": ["S1", "S2"] })),
        ("table.setDisplayDecimals", json!({ "sheet_id": "xy-1", "col": 0, "decimals": 4 })),
        ("table.excludeCells", json!({ "sheet_id": "xy-1", "cells": [{ "row": 0, "col": 0 }], "excluded": true })),
        ("table.excludeCellsWithReason", json!({ "sheet_id": "xy-1", "coords": [{ "row": 0, "col": 0 }], "reason_tag": "outlier" })),
        ("table.clearCells", json!({ "sheet_id": "xy-1", "row_start": 0, "row_end": 0, "col_start": 0, "col_end": 0 })),
        ("table.insertRows", json!({ "sheet_id": "xy-1", "at_row": 0, "count": 1 })),
        ("table.deleteRows", json!({ "sheet_id": "xy-1", "rows": [0] })),
        ("table.insertColumn", json!({ "sheet_id": "xy-1", "title": "New" })),
        ("table.duplicateColumn", json!({ "sheet_id": "xy-1", "col": 0 })),
        ("table.deleteColumns", json!({ "sheet_id": "xy-1", "col": 0 })),
        (
            "table.fillSeries",
            json!({ "sheet_id": "xy-1", "target": { "kind": "data_column", "col": 0 }, "start_row": 0, "count": 2, "start_value": 1.0, "step": 1.0, "progression": "arithmetic" }),
        ),
        ("table.paste", json!({ "sheet_id": "xy-1", "start_row": 0, "start_col": 0, "rows": [[1.0]] })),
        ("table.pasteTranspose", json!({ "sheet_id": "xy-1", "start_row": 0, "start_col": 0, "rows": [[1.0]] })),
        ("table.sortRows", json!({ "sheet_id": "col-1", "by": "column", "col": 0, "direction": "asc" })),
        ("table.reverseRows", json!({ "sheet_id": "col-1" })),
        (
            "table.pasteLink",
            json!({ "target_sheet_id": "xy-1", "source_sheet_id": "col-2", "source_range": { "start": { "row": 0, "col": 0 }, "end": { "row": 0, "col": 0 } }, "start_row": 0, "start_col": 0 }),
        ),
        ("table.convertArchetype", json!({ "sheet_id": "col-1", "target_kind": "Grouped", "allow_lossy": true })),
        ("table.setSubcolumnMode", json!({ "sheet_id": "grp-1", "subcolumn_mode": "raw_replicates", "replicates": 3 })),
        ("table.setColumnDesignHint", json!({ "sheet_id": "col-1", "design_hint": "PairedRepeatedMeasures" })),
        ("table.setXyMode", json!({ "sheet_id": "xy-1", "x_mode": "elapsed_time" })),
        ("table.setGroupedStructure", json!({ "sheet_id": "grp-1", "row_numeric_spacing": [1.0, 2.0, 3.0] })),
        ("table.setVariableRole", json!({ "sheet_id": "mv-1", "col": 0, "role": "Continuous" })),
        ("table.recodeLevels", json!({ "sheet_id": "mv-1", "col": 0, "mappings": { "Low": "Ctrl" } })),
        ("table.setCategoricalOrder", json!({ "sheet_id": "mv-1", "col": 0, "order": ["High", "Low"] })),
        ("table.setCalculatedVariable", json!({ "sheet_id": "mv-1", "col": 2, "title": "Scaled", "formula": "= [Score] * 3" })),
        ("table.unlinkCalculatedVariable", json!({ "sheet_id": "mv-1", "col": 2 })),
        ("table.setStudyDesign", json!({ "sheet_id": "col-1", "study_design": null })),
        ("table.setRowTitlesExpanded", json!({ "sheet_id": "xy-1", "expanded": true })),
        ("table.importCsv", json!({ "sheet_id": "col-1", "csv": "A,B\n1,2\n3,4\n", "replace": true })),
        ("table.importCsv", json!({ "sheet_id": "col-1", "csv": "1,2\n3,4\n", "replace": false, "has_header": false })),
        ("info.linkToDataSheet", json!({ "data_sheet_id": "col-1", "info_sheet_id": "info-1" })),
        ("sheet.clearOrigin", json!({ "sheet_id": "xy-1" })),
        ("sheet.setColorTag", json!({ "sheet_id": "xy-1", "color": "#FF0000" })),
        // Result sheet mutations
        ("sheet.rename", json!({ "sheet_id": "res-anova-seed", "title": "Hacked Result" })),
        ("sheet.delete", json!({ "sheet_id": "res-anova-seed", "cascade": false })),
        ("sheet.clearOrigin", json!({ "sheet_id": "res-anova-seed" })),
        ("sheet.setColorTag", json!({ "sheet_id": "res-anova-seed", "color": "#FF0000" })),
        ("sheet.addFloatingNote", json!({ "sheet_id": "res-anova-seed", "body_markdown": "blocked result note" })),
        ("analysis.updateParams", json!({ "sheet_id": "res-anova-seed", "confidence_percent": 99.0 })),
        ("analysis.retargetData", json!({ "sheet_id": "res-anova-seed", "source_sheet_id": "col-2" })),
        ("analysis.updateParams", json!({ "sheet_id": "res-fit-seed", "confidence_percent": 99.0 })),
        ("analysis.updateParams", json!({ "sheet_id": "res-xform-seed", "confidence_percent": 99.0 })),
    ];

    for (cmd_id, params) in mutating_on_frozen {
        let before = s.clone();
        let res = s.execute(cmd_id, params.clone());
        match res {
            Ok(out) => {
                return Err(format!("frozen-sheet violation: `{cmd_id}` succeeded on frozen sheet with params {params} (outcome: {out:?})"));
            }
            Err(err) => {
                assert_eq!(
                    err.code,
                    ErrorCode::FrozenSheet,
                    "`{cmd_id}` on frozen sheet returned {:?} instead of FrozenSheet: {}",
                    err.code,
                    err.message()
                );
                assert_eq!(s, before, "refused `{cmd_id}` mutated Session state");
            }
        }
    }
    Ok(())
}

/// Guards external-donor `sheet.clonePipeline` and `sheet.applyPipeline` undo/redo when the donor
/// contains embedded image assets (ensures `doc.image_assets` is restored cleanly on Undo).
#[test]
fn undo_rollback_external_pipeline_image_assets() -> Result<(), String> {
    let dir = TempDir::new("undo-ext-pipeline-img");
    let donor_path = dir.child("donor.curvebook");

    // Build donor project with a data table, graph, and embedded image annotation.
    let mut donor = Session::from_document({
        let mut d = ProjectDocument::new("Donor").map_err(|e| e.to_string())?;
        d.add_data_sheet(col_sheet("d-col", "Donor Data", &[("A", &[1.0, 2.0, 3.0]), ("B", &[4.0, 5.0, 6.0])])).map_err(|e| e.to_string())?;
        d
    });
    donor.execute("graph.create", json!({ "sheet_id": "d-gr", "data_sheet_id": "d-col", "kind": "column" })).map_err(|e| e.to_string())?;
    donor
        .execute("graph.insertImage", json!({ "sheet_id": "d-gr", "bytes_base64": SAMPLE_PNG_2X2_B64, "bounds_pt": [10.0, 10.0, 32.0, 32.0] }))
        .map_err(|e| e.to_string())?;
    donor.execute("project.save", json!({ "path": donor_path })).map_err(|e| e.to_string())?;
    assert_eq!(donor.document().image_assets.len(), 1);

    // Target session with zero image assets.
    let mut s = Session::from_document({
        let mut d = ProjectDocument::new("Target").map_err(|e| e.to_string())?;
        d.add_data_sheet(col_sheet("t-col", "Target Data", &[("A", &[10.0, 20.0, 30.0]), ("B", &[40.0, 50.0, 60.0])])).map_err(|e| e.to_string())?;
        d
    });
    let mut covered = BTreeSet::new();
    execute_and_verify_undo_invariants(
        &mut s,
        &mut covered,
        "sheet.clonePipeline",
        json!({ "donor_path": donor_path, "sheet_id": "d-col", "prefix": "ext-clone-" }),
    )?;
    execute_and_verify_undo_invariants(
        &mut s,
        &mut covered,
        "sheet.applyPipeline",
        json!({ "donor_path": donor_path, "donor_sheet_id": "d-col", "sheet_id": "t-col", "prefix": "ext-apply-" }),
    )?;
    Ok(())
}

#[derive(Debug, Clone)]
enum UndoFuzzStep {
    SetCell { row: usize, val: f64 },
    FormatPoint { point_idx: usize },
    InsertImage,
    CreateCheckpoint { tag: u8 },
    SaveClean,
    AtomicGood { val: f64 },
    AtomicFail { val: f64 },
    Undo,
    Redo,
}

fn undo_fuzz_strategy() -> BoxedStrategy<UndoFuzzStep> {
    proptest::prop_oneof![
        3 => (0usize..5, -2.0f64..10.0).prop_map(|(row, val)| UndoFuzzStep::SetCell { row, val }),
        2 => (0usize..5).prop_map(|point_idx| UndoFuzzStep::FormatPoint { point_idx }),
        2 => Just(UndoFuzzStep::InsertImage),
        1 => (0u8..8).prop_map(|tag| UndoFuzzStep::CreateCheckpoint { tag }),
        1 => Just(UndoFuzzStep::SaveClean),
        2 => (1.0f64..20.0).prop_map(|val| UndoFuzzStep::AtomicGood { val }),
        2 => (1.0f64..20.0).prop_map(|val| UndoFuzzStep::AtomicFail { val }),
        3 => Just(UndoFuzzStep::Undo),
        2 => Just(UndoFuzzStep::Redo),
    ]
    .boxed()
}

proptest! {
    #![proptest_config(proptest::test_runner::Config::with_cases(32))]

    #[test]
    fn proptest_undo_redo_dirty_assets_and_atomic_rollback(
        steps in vec(undo_fuzz_strategy(), 8..20)
    ) {
        let dir = TempDir::new("undo-prop");
        let save_path = dir.child("prop.curvebook");
        let mut doc = ProjectDocument::new("Undo Prop").map_err(|e| TestCaseError::fail(e.to_string()))?;
        doc.add_data_sheet(col_sheet("c1", "Data", &[("A", &[1.0, 2.0, 3.0, 4.0, 5.0])]))
            .map_err(|e| TestCaseError::fail(e.to_string()))?;
        let mut s = Session::from_document(doc);
        s.execute("transform.run", json!({ "sheet_id": "rf", "source_sheet_id": "c1", "kind": "select_and_transform", "filter_formula": "[A] > 0" }))
            .map_err(|e| TestCaseError::fail(e.to_string()))?;
        s.execute("graph.create", json!({ "sheet_id": "g1", "data_sheet_id": "rf", "kind": "column" }))
            .map_err(|e| TestCaseError::fail(e.to_string()))?;
        // Reset history so the session starts clean at undo_depth == 0 matching the model stacks.
        let mut s = Session::from_document(s.into_document());
        s.execute("project.save", json!({ "path": save_path }))
            .map_err(|e| TestCaseError::fail(e.to_string()))?;

        // Track exact (doc, dirty) history stack.
        let mut undo_stack: Vec<(ProjectDocument, bool)> = Vec::new();
        let mut redo_stack: Vec<(ProjectDocument, bool)> = Vec::new();

        for (i, step) in steps.iter().enumerate() {
            let before_doc = s.document().clone();
            let before_dirty = s.is_dirty();
            match step {
                UndoFuzzStep::SetCell { row, val } => {
                    if let Ok(out) = s.execute("table.setCell", json!({ "sheet_id": "c1", "row": row, "col": 0, "value": val }))
                        && out.mutated
                    {
                        undo_stack.push((before_doc, before_dirty));
                        redo_stack.clear();
                    }
                }
                UndoFuzzStep::FormatPoint { point_idx } => {
                    let res = s.execute("graph.formatSelectedPoints", json!({ "sheet_id": "g1", "points": [{ "series_index": 0, "point_index": point_idx }], "color": "#D55E00" }));
                    match res {
                        Ok(out) if out.mutated => {
                            undo_stack.push((before_doc, before_dirty));
                            redo_stack.clear();
                        }
                        Err(_) => {
                            prop_assert_eq!(s.document(), &before_doc);
                            prop_assert_eq!(s.is_dirty(), before_dirty);
                        }
                        _ => {}
                    }
                }
                UndoFuzzStep::InsertImage => {
                    if let Ok(out) = s.execute("graph.insertImage", json!({ "sheet_id": "g1", "bytes_base64": SAMPLE_PNG_2X2_B64, "bounds_pt": [10.0, 10.0, 20.0, 20.0] }))
                        && out.mutated
                    {
                        undo_stack.push((before_doc, before_dirty));
                        redo_stack.clear();
                    }
                }
                UndoFuzzStep::CreateCheckpoint { tag } => {
                    let name = format!("cp-{tag}-{i}");
                    if let Ok(out) = s.execute("project.createCheckpoint", json!({ "name": name }))
                        && out.mutated
                    {
                        undo_stack.push((before_doc, before_dirty));
                        redo_stack.clear();
                    }
                }
                UndoFuzzStep::SaveClean => {
                    s.execute("project.save", json!({ "path": save_path }))
                        .map_err(|e| TestCaseError::fail(e.to_string()))?;
                    prop_assert!(!s.is_dirty());
                    // After a clean save, any earlier undo/redo state now differs from the saved state.
                    for (_, d) in &mut undo_stack {
                        *d = true;
                    }
                    for (_, d) in &mut redo_stack {
                        *d = true;
                    }
                }
                UndoFuzzStep::AtomicGood { val } => {
                    let res = s.execute_atomic_group(|sess| -> Result<(), EngineError> {
                        sess.execute("table.setCell", json!({ "sheet_id": "c1", "row": 0, "col": 0, "value": val }))?;
                        sess.execute("graph.insertImage", json!({ "sheet_id": "g1", "bytes_base64": SAMPLE_PNG_2X2_B64, "bounds_pt": [5.0, 5.0, 16.0, 16.0] }))?;
                        Ok(())
                    });
                    if res.is_ok() && s.document() != &before_doc {
                        undo_stack.push((before_doc, before_dirty));
                        redo_stack.clear();
                    }
                }
                UndoFuzzStep::AtomicFail { val } => {
                    let res = s.execute_atomic_group(|sess| -> Result<(), EngineError> {
                        sess.execute("table.setCell", json!({ "sheet_id": "c1", "row": 0, "col": 0, "value": val }))?;
                        sess.execute("sheet.rename", json!({ "sheet_id": "nonexistent", "title": "Fail" }))?;
                        Ok(())
                    });
                    prop_assert!(res.is_err());
                    prop_assert_eq!(s.document(), &before_doc);
                    prop_assert_eq!(s.is_dirty(), before_dirty);
                }
                UndoFuzzStep::Undo => {
                    let out = s.execute("edit.undo", json!({})).map_err(|e| TestCaseError::fail(e.to_string()))?;
                    if let Some((prev_doc, prev_dirty)) = undo_stack.pop() {
                        prop_assert!(out.mutated);
                        prop_assert_eq!(s.document(), &prev_doc);
                        prop_assert_eq!(s.is_dirty(), prev_dirty);
                        redo_stack.push((before_doc, before_dirty));
                    } else {
                        prop_assert!(!out.mutated);
                        prop_assert_eq!(s.document(), &before_doc);
                    }
                }
                UndoFuzzStep::Redo => {
                    let out = s.execute("edit.redo", json!({})).map_err(|e| TestCaseError::fail(e.to_string()))?;
                    if let Some((next_doc, next_dirty)) = redo_stack.pop() {
                        prop_assert!(out.mutated);
                        prop_assert_eq!(s.document(), &next_doc);
                        prop_assert_eq!(s.is_dirty(), next_dirty);
                        undo_stack.push((before_doc, before_dirty));
                    } else {
                        prop_assert!(!out.mutated);
                        prop_assert_eq!(s.document(), &before_doc);
                    }
                }
            }
        }
    }
}
