//! Proptest command-sweep and corrupt-input fuzzing for `curvebook_engine::Session` (Gap G12).
//!
//! Covers:
//! 1. Exhaustive valid execution of every `CommandSpec` in `curvebook_engine::cmd::registry()`.
//! 2. Exhaustive hostile/malformed-input sweep across every `CommandSpec`.
//! 3. `proptest!` arbitrary corrupt JSON fuzzing across all registered commands.
//! 4. `proptest!` random multi-step command sequences verifying zero internal panics, strict
//!    transactional rollback on error, and exact `ProjectDocument` undo/redo equality.

use crate::prelude::*;
use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use curvebook_engine::cmd;
use proptest::collection::vec;
use proptest::prelude::TestCaseError;
use proptest::strategy::{BoxedStrategy, Just, Strategy};
use proptest::{prop_assert, prop_assert_eq, proptest};

use super::common::{TempDir, col_sheet, col_sheet_opts, mv_sheet, unique_temp_path as next_temp_file, xy_sheet};

fn check_no_panic(command_id: &str, res: &Result<CommandOutcome, EngineError>) {
    if let Err(err) = res {
        assert!(!err.message().contains("recovered from internal panic"), "command `{command_id}` panicked: {}", err.message());
    }
}

fn execute_checked(session: &mut Session, command_id: &str, params: Value) -> Result<CommandOutcome, EngineError> {
    let before = session.clone();
    let res = session.execute(command_id, params);
    check_no_panic(command_id, &res);
    if let Err(ref err) = res {
        assert_eq!(session.document(), before.document(), "failed `{command_id}` mutated doc: {}", err.message());
        assert_eq!(session, &before, "failed `{command_id}` mutated Session: {}", err.message());
    }
    res
}

fn run_valid(session: &mut Session, covered: &mut BTreeSet<&'static str>, command_id: &'static str, params: Value) -> Result<CommandOutcome, String> {
    covered.insert(command_id);
    let outcome = execute_checked(session, command_id, params).map_err(|err| format!("valid sweep `{command_id}` failed: {err}"))?;
    assert_eq!(outcome.command_id, command_id);
    Ok(outcome)
}

fn run_valid_batch(session: &mut Session, covered: &mut BTreeSet<&'static str>, cmds: &[(&'static str, Value)]) -> Result<(), String> {
    for (id, params) in cmds {
        run_valid(session, covered, id, params.clone())?;
    }
    Ok(())
}

fn seed_rich_fixture() -> Result<Session, String> {
    let mut doc = ProjectDocument::new("Sweep Fixture").map_err(|e| e.to_string())?;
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
        ("transform.run", json!({ "sheet_id": "res-xform-seed", "source_sheet_id": "xy-1", "kind": "normalize" })),
        ("stats.run", json!({ "sheet_id": "res-anova-seed", "source_sheet_id": "col-1", "kind": "one_way_anova" })),
        ("fit.run", json!({ "sheet_id": "res-fit-seed", "source_sheet_id": "xy-1", "kind": "linear_regression" })),
        ("graph.create", json!({ "sheet_id": "gr-seed", "data_sheet_id": "col-1", "kind": "column" })),
        ("graph.create", json!({ "sheet_id": "gr-uninit", "data_sheet_id": "xy-1", "initialized": false })),
    ] {
        execute_checked(&mut s, cmd_id, params).map_err(|err| format!("fixture setup `{cmd_id}` failed: {err}"))?;
    }
    Ok(s)
}

#[test]
fn sweep_every_catalog_command_valid_realistic_params() -> Result<(), String> {
    let mut s = seed_rich_fixture()?;
    let mut covered = BTreeSet::new();

    sweep_valid_sheet_and_table_commands(&mut s, &mut covered)?;
    sweep_valid_info_analysis_and_graph_commands(&mut s, &mut covered)?;
    sweep_valid_export_and_project_commands(&mut s, &mut covered)?;

    let registry_ids: BTreeSet<&'static str> = cmd::registry().specs().map(|s| s.id).collect();
    assert_eq!(covered, registry_ids, "valid sweep must cover every registered command");
    Ok(())
}

fn sweep_valid_sheet_and_table_commands(s: &mut Session, covered: &mut BTreeSet<&'static str>) -> Result<(), String> {
    let plate_roles: Vec<Value> = (0..96_usize)
        .map(|i| match i {
            0..=1 => json!("Blank"),
            2..=5 => json!({ "role": "treatment", "group_name": "Dose", "dilution_x": ((i - 2) / 2 + 1) as f64, "replicate": ((i - 2) % 2) + 1 }),
            _ => json!("Excluded"),
        })
        .collect();

    run_valid_batch(
        s,
        covered,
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
                json!({ "sheet_id": "xy-1", "note_id": "sweep-note-1", "body_markdown": "Updated sweep note", "fill_color": "green", "minimized": true }),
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
                json!({ "sheet_id": "xy-extra", "coords": [{ "row": 0, "col": 0 }], "reason_tag": "outlier", "note": "sweep exclusion" }),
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
    )
}

fn sweep_valid_info_analysis_and_graph_commands(s: &mut Session, covered: &mut BTreeSet<&'static str>) -> Result<(), String> {
    let info_id = s.document().info_sheets.first().ok_or_else(|| String::from("missing info sheet"))?.id.as_str().to_owned();
    let eq_dir = TempDir::new("sweep-user-eq");
    execute_checked(s, "sheet.createData", json!({ "sheet_id": "pval-1", "title": "P Stack", "kind": "column", "cols": 1, "rows": 4 }))
        .map_err(|e| e.to_string())?;
    execute_checked(
        s,
        "table.setCells",
        json!({ "sheet_id": "pval-1", "edits": [{ "row": 0, "col": 0, "value": 0.001 }, { "row": 1, "col": 0, "value": 0.02 }, { "row": 2, "col": 0, "value": 0.04 }, { "row": 3, "col": 0, "value": 0.50 }] }),
    )
    .map_err(|e| e.to_string())?;

    run_valid_batch(
        s,
        covered,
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
            ("fit.cloneBuiltinEquation", json!({ "builtin_id": "michaelis_menten", "new_id": "sweep_mm_custom", "dir": eq_dir.path() })),
            ("fit.listUserEquations", json!({ "dir": eq_dir.path() })),
            ("fit.getUserEquation", json!({ "id": "sweep_mm_custom", "dir": eq_dir.path() })),
            (
                "fit.saveUserEquation",
                json!({ "id": "sweep_hill_custom", "name": "Sweep Hill", "dsl_source": "Y = Vmax * X^h / (K^h + X^h)", "overwrite": true, "dir": eq_dir.path() }),
            ),
            ("fit.deleteUserEquation", json!({ "id": "sweep_hill_custom", "dir": eq_dir.path() })),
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
            ("graph.linkAxes", json!({ "axis": "y", "sheet_ids": ["gr-1", "gr-col"], "group_id": "sweep-link-y", "name": "Shared Y" })),
            ("graph.unlinkAxes", json!({ "sheet_id": "gr-col", "axis": "y" })),
            ("graph.dismissAdvisory", json!({ "sheet_id": "gr-col", "code": "advisory_angle_encoding" })),
            ("graph.restoreAdvisories", json!({ "sheet_id": "gr-col" })),
            ("graph.setDirectLabelOffset", json!({ "sheet_id": "gr-1", "series_index": 0, "offset_pt": [4.0, -3.0] })),
            ("graph.applyCanvasPreset", json!({ "sheet_id": "gr-col", "preset": "SingleColumn88mm", "resize_mode": "KeepTypographyPt" })),
            ("graph.preflightCheck", json!({ "sheet_id": "gr-col" })),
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

    const SAMPLE_PNG_2X2_B64: &str = "iVBORw0KGgoAAAANSUhEUgAAAAIAAAACCAYAAABytg0kAAAAFUlEQVR4nGP4z8DwHwyBdMP///8bAEbOCPny53p1AAAAAElFTkSuQmCC";
    let g_img = run_valid(
        s,
        covered,
        "graph.insertImage",
        json!({ "sheet_id": "gr-1", "bytes_base64": SAMPLE_PNG_2X2_B64, "bounds_pt": [12.0, 12.0, 48.0, 48.0], "rotation_deg": 0.0, "lock_aspect_ratio": true, "border": { "width_pt": 1.0, "color": "#222222", "dash": "solid" } }),
    )?;
    let g_ann_idx = g_img.payload.get("annotation_index").and_then(Value::as_u64).unwrap_or(0);
    let g_asset_id = g_img.payload.get("asset_id").and_then(Value::as_str).unwrap_or_default().to_owned();
    run_valid_batch(
        s,
        covered,
        &[
            (
                "graph.updateImage",
                json!({ "sheet_id": "gr-1", "annotation_index": g_ann_idx, "width_pt": 64.0, "rotation_deg": 15.0, "crop": { "left_pt": 2.0, "right_pt": 2.0 }, "border": null }),
            ),
            (
                "layout.insertImage",
                json!({ "sheet_id": "lay-1", "panel_id": "img-sweep-1", "asset_id": g_asset_id, "bounds_pt": [10.0, 170.0, 40.0, 40.0], "badge_override": "C" }),
            ),
            (
                "layout.updateImage",
                json!({ "sheet_id": "lay-1", "panel_id": "img-sweep-1", "height_pt": 48.0, "rotation_deg": -10.0, "crop": { "top_pt": 1.0, "bottom_pt": 1.0 }, "border": { "width_pt": 0.75, "color": "#000000", "dash": "dashed" } }),
            ),
            (
                "edit.pasteImage",
                json!({ "target_sheet_id": "lay-1", "panel_id": "img-sweep-pasted", "bytes_base64": SAMPLE_PNG_2X2_B64, "bounds_pt": [60.0, 170.0, 32.0, 32.0] }),
            ),
            ("layout.removePanel", json!({ "sheet_id": "lay-1", "panel_id": "img-sweep-pasted" })),
        ],
    )
}

fn sweep_valid_export_and_project_commands(s: &mut Session, covered: &mut BTreeSet<&'static str>) -> Result<(), String> {
    let dir = TempDir::new("sweep-exp");
    run_valid_batch(
        s,
        covered,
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
            ("project.createCheckpoint", json!({ "name": "cp-sweep", "note": "sweep baseline" })),
            ("project.listCheckpoints", json!({})),
            ("project.restoreCheckpoint", json!({ "name": "cp-sweep" })),
            ("project.deleteCheckpoint", json!({ "name": "cp-sweep" })),
            ("edit.undo", json!({})),
            ("edit.redo", json!({})),
        ],
    )?;

    let saved = run_valid(s, covered, "project.save", json!({ "path": dir.child("saved.cbproj"), "return_bytes": true }))?;
    let saved_b64 = saved.payload["bytes_base64"].as_str().ok_or_else(|| String::from("missing project bytes_base64"))?.to_owned();
    let tpl_saved = run_valid(s, covered, "project.saveTemplate", json!({ "return_bytes": true }))?;
    let tpl_b64 = tpl_saved.payload["bytes_base64"].as_str().ok_or_else(|| String::from("missing template bytes_base64"))?.to_owned();
    let _ = run_valid(s, covered, "project.exportPzfx", json!({ "path": dir.child("exported.pzfx"), "return_bytes": true }))?;
    let _ =
        run_valid(s, covered, "project.exportPrism", json!({ "path": dir.child("exported.prism"), "experimental": true, "return_bytes": false }))?;

    let mut xlsx_zip = curvebook_format::ZipWriter::new();
    for (name, bytes) in [
        ("xl/workbook.xml", br#"<?xml version="1.0" encoding="UTF-8"?><workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheets><sheet name="Sheet1" sheetId="1" r:id="rId1"/></sheets></workbook>"#.as_slice()),
        ("xl/_rels/workbook.xml.rels", br#"<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/></Relationships>"#.as_slice()),
        ("xl/worksheets/sheet1.xml", br#"<?xml version="1.0" encoding="UTF-8"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData><row r="1"><c r="A1" t="inlineStr"><is><t>X</t></is></c><c r="B1" t="inlineStr"><is><t>Y</t></is></c></row><row r="2"><c r="A2"><v>1</v></c><c r="B2"><v>2</v></c></row></sheetData></worksheet>"#.as_slice()),
    ] {
        xlsx_zip.add_file(name, bytes.to_vec()).map_err(|e| e.to_string())?;
    }
    let xlsx_bytes = xlsx_zip.finish().map_err(|e| e.to_string())?;
    let xlsx_a = dir.child("sweep_a.xlsx");
    let xlsx_b = dir.child("sweep_b.xlsx");
    fs::write(&xlsx_a, &xlsx_bytes).map_err(|e| e.to_string())?;
    fs::write(&xlsx_b, &xlsx_bytes).map_err(|e| e.to_string())?;

    run_valid_batch(
        s,
        covered,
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
    run_valid_batch(
        s,
        covered,
        &[
            ("table.relinkSource", json!({ "sheet_id": xlsx_sheet_id, "region_id": xlsx_region_id, "path": xlsx_b })),
            ("file.new", json!({ "title": "Reset File" })),
            ("project.open", json!({ "bytes_base64": saved_b64 })),
            ("project.merge", json!({ "bytes_base64": saved_b64, "merged_at": "unix:1700000000" })),
            ("project.new", json!({ "title": "Reset Project" })),
            ("project.openExample", json!({ "example_id": "dose-response-4pl", "mode": "starter" })),
            ("project.instantiateTemplate", json!({ "bytes_base64": tpl_b64, "title": "Template Instance" })),
        ],
    )
}

#[test]
fn sweep_every_catalog_command_hostile_and_corrupt_inputs() -> Result<(), String> {
    let base = seed_rich_fixture()?;
    let mut covered = BTreeSet::new();

    let universal_hostile: [Value; 9] = [
        Value::Null,
        json!(false),
        json!(12345),
        json!("not-an-object"),
        json!([]),
        json!({}),
        json!({ "sheet_id": 999, "source_sheet_id": ["bad"], "target_sheet_id": null, "row": u64::MAX, "col": u64::MAX, "subcol": u64::MAX, "index": u64::MAX, "rows": u64::MAX, "cols": u64::MAX, "value": "NaN", "confidence_percent": "Infinity", "kind": 42 }),
        json!({ "sheet_id": "nonexistent-sheet-id", "source_sheet_id": "nonexistent-sheet-id", "target_sheet_id": "nonexistent-sheet-id", "result_sheet_id": "nonexistent-result", "graph_sheet_id": "nonexistent-graph", "bytes_base64": "====invalid-b64====", "xml": "<unclosed><tag>", "csv": "", "path": "/nonexistent_dir_cb_sweep/should_fail.out", "width_px": 0, "height_px": 0, "dpi": 0 }),
        json!({ "sheet_id": "xy-1", "row": "zero", "col": -1, "cells": "not-an-array", "x": "NaN", "y": "Infinity", "bounds_pt": ["bad", "array"] }),
    ];

    let hostile_eq_dir = TempDir::new("sweep-hostile-eq");
    let hostile_eq_policy = ExternalPathPolicy::workdir(hostile_eq_dir.path()).map_err(|e| e.to_string())?;

    for spec in cmd::registry().specs() {
        covered.insert(spec.id);
        let is_user_eq_cmd = spec.id.contains("UserEquation") || spec.id == "fit.cloneBuiltinEquation";
        for hostile in &universal_hostile {
            let mut s = base.clone();
            if is_user_eq_cmd {
                s.set_path_policy(hostile_eq_policy.clone());
            }
            let _ = execute_checked(&mut s, spec.id, hostile.clone());
        }
        let mut targeted_base = base.clone();
        if is_user_eq_cmd {
            targeted_base.set_path_policy(hostile_eq_policy.clone());
        }
        run_targeted_hostile_cases(&targeted_base, spec.id);
    }

    verify_cyclic_and_frozen_protections()?;

    let registry_ids: BTreeSet<&'static str> = cmd::registry().specs().map(|s| s.id).collect();
    assert_eq!(covered, registry_ids, "hostile sweep must cover every registered command");
    Ok(())
}

fn run_targeted_hostile_cases(base: &Session, command_id: &str) {
    let bad_inputs: Vec<Value> = match command_id {
        "sheet.createData" => vec![
            json!({ "sheet_id": "xy-1", "kind": "xy" }),
            json!({ "sheet_id": "bad-dim", "kind": "xy", "rows": u64::MAX }),
            json!({ "sheet_id": "bad-cols", "kind": "xy", "cols": 1025 }),
            json!({ "sheet_id": "bad-rep", "kind": "nested", "replicates": 513 }),
            json!({ "sheet_id": "bad-arch", "kind": "unknown_table_type" }),
        ],
        "table.setCell" | "table.setCells" => vec![
            json!({ "sheet_id": "xy-1", "row": u64::MAX, "col": 0, "value": 1.0 }),
            json!({ "sheet_id": "xy-1", "row": 0, "col": u64::MAX, "value": "NaN" }),
            json!({ "sheet_id": "xy-1", "edits": [{ "row": u64::MAX, "col": 0, "value": "Infinity" }] }),
        ],
        "table.excludeCells" | "table.clearCells" => vec![
            json!({ "sheet_id": "xy-1", "range": { "start": { "row": 0, "col": 0 }, "end": { "row": u64::MAX, "col": 0 } } }),
            json!({ "sheet_id": "xy-1", "row_start": 5, "row_end": 1, "col_start": 0, "col_end": 0 }),
        ],
        "table.insertRows" => vec![
            json!({ "sheet_id": "xy-1", "count": 0 }),
            json!({ "sheet_id": "xy-1", "at_row": 999, "count": 1 }),
            json!({ "sheet_id": "xy-1", "count": u64::MAX }),
            json!({ "sheet_id": "missing", "count": 1 }),
        ],
        "table.deleteRows" => vec![
            json!({ "sheet_id": "xy-1" }),
            json!({ "sheet_id": "xy-1", "start_row": 0, "rows": [0] }),
            json!({ "sheet_id": "xy-1", "rows": [] }),
            json!({ "sheet_id": "xy-1", "rows": [999] }),
            json!({ "sheet_id": "xy-1", "start_row": 0, "count": 0 }),
            json!({ "sheet_id": "missing", "start_row": 0 }),
        ],
        "table.insertColumn" => vec![
            json!({ "sheet_id": "xy-1", "at_col": 999 }),
            json!({ "sheet_id": "xy-1", "role": "Categorical" }),
            json!({ "sheet_id": "missing", "title": "Bad" }),
        ],
        "table.deleteColumns" => vec![
            json!({ "sheet_id": "xy-1" }),
            json!({ "sheet_id": "xy-1", "col": 0, "cols": [0] }),
            json!({ "sheet_id": "xy-1", "cols": [] }),
            json!({ "sheet_id": "xy-1", "col": 999 }),
            json!({ "sheet_id": "missing", "col": 0 }),
        ],
        "table.duplicateColumn" => vec![json!({ "sheet_id": "xy-1", "col": 999 }), json!({ "sheet_id": "missing", "col": 0 })],
        "table.fillSeries" => vec![
            json!({ "sheet_id": "xy-1", "target": { "kind": "data_column", "col": 0 }, "start_row": 0, "count": 0, "start_value": 1.0, "step": 1.0 }),
            json!({ "sheet_id": "xy-1", "target": { "kind": "data_column", "col": 0 }, "start_row": 0, "count": 3, "start_value": 1.0, "step": 0.0 }),
            json!({ "sheet_id": "xy-1", "target": { "kind": "data_column", "col": 0 }, "start_row": 0, "count": 3, "start_value": 0.0, "step": 2.0, "progression": "geometric" }),
            json!({ "sheet_id": "xy-1", "target": { "kind": "data_column", "col": 99 }, "start_row": 0, "count": 3, "start_value": 1.0, "step": 1.0 }),
            json!({ "sheet_id": "missing", "target": { "kind": "row_titles" }, "start_row": 0, "count": 3, "start_value": 1.0, "step": 1.0 }),
        ],
        "table.pasteLink" => vec![
            json!({ "target_sheet_id": "xy-1", "source_sheet_id": "xy-1" }),
            json!({ "target_sheet_id": "xy-dest", "source_sheet_id": "nonexistent" }),
        ],
        "table.relinkSource" => vec![
            json!({ "sheet_id": "xy-1", "region_id": "missing" }),
            json!({ "sheet_id": "missing", "region_id": "r1", "path": "/nonexistent/a.xlsx" }),
        ],
        "table.pasteTranspose" => vec![
            json!({ "sheet_id": "xy-dest" }),
            json!({ "sheet_id": "xy-dest", "rows": [[1.0]], "transpose": false }),
            json!({ "sheet_id": "missing", "text": "1\t2" }),
        ],
        "table.sortRows" => vec![
            json!({ "sheet_id": "col-1", "by": "unknown" }),
            json!({ "sheet_id": "col-1", "by": "x" }),
            json!({ "sheet_id": "col-1", "direction": "sideways" }),
            json!({ "sheet_id": "col-1", "empty_placement": "middle" }),
            json!({ "sheet_id": "col-1", "col": 99 }),
            json!({ "sheet_id": "col-1", "subcol": 99 }),
            json!({ "sheet_id": "col-1", "row_start": 3, "row_end": 1 }),
            json!({ "sheet_id": "col-1", "row_end": 999 }),
        ],
        "table.reverseRows" => vec![
            json!({ "sheet_id": "col-1", "start_row": 3, "end_row": 1 }),
            json!({ "sheet_id": "col-1", "end_row": 999 }),
            json!({ "sheet_id": "missing" }),
        ],
        "sheet.addFloatingNote" | "sheet.updateFloatingNote" | "sheet.deleteFloatingNote" => vec![
            json!({ "sheet_id": "missing", "note_id": "n1", "body_markdown": "hi" }),
            json!({ "sheet_id": "xy-1", "note_id": "   ", "body_markdown": "hi" }),
            json!({ "sheet_id": "xy-1", "note_id": "missing-note", "body_markdown": "hi" }),
            json!({ "sheet_id": "xy-1", "note_id": "n1" }),
            json!({ "sheet_id": "xy-1", "note_id": "n1", "fill_color": "ultraviolet" }),
            json!({ "sheet_id": "xy-1", "note_id": "n1", "bounds_pt": { "x": 0.0, "y": 0.0, "width": -10.0, "height": 20.0 } }),
            json!({ "sheet_id": "xy-1", "note_id": "n1", "body_markdown": "a".repeat(65_537) }),
        ],
        "table.setCalculatedVariable" => vec![
            json!({ "sheet_id": "xy-1", "col": 0, "formula": "= [X] + 1" }),
            json!({ "sheet_id": "mv-1", "col": 0, "formula": "= [MissingVar] * 2" }),
            json!({ "sheet_id": "mv-1", "col": 2, "title": "Scaled", "formula": "= [Scaled] + 1" }),
        ],
        "table.setRowTitlesExpanded" => vec![json!({ "sheet_id": "missing", "expanded": true }), json!({ "sheet_id": "xy-1" })],
        "table.setColumnDesignHint" => vec![
            json!({ "sheet_id": "missing", "design_hint": "PairedRepeatedMeasures" }),
            json!({ "sheet_id": "xy-1", "design_hint": "PairedRepeatedMeasures" }),
            json!({ "sheet_id": "col-1", "design_hint": "PrecomputedError" }),
            json!({ "sheet_id": "col-1", "design_hint": "BogusHint" }),
        ],
        "table.setXyMode" => vec![
            json!({ "sheet_id": "missing", "x_mode": "numbers" }),
            json!({ "sheet_id": "col-1", "x_mode": "numbers" }),
            json!({ "sheet_id": "xy-1", "x_mode": "bogus_mode" }),
            json!({ "sheet_id": "xy-1", "x_mode": { "GeneratedSequence": { "start": 0.0, "step": 0.0, "progression": "Arithmetic" } } }),
            json!({ "sheet_id": "xy-1", "x_mode": { "GeneratedSequence": { "start": 0.0, "step": 2.0, "progression": "Geometric" } } }),
            json!({ "sheet_id": "xy-1", "x_mode": { "GeneratedSequence": { "start": 1.0, "step": -2.0, "progression": "Geometric" } } }),
        ],
        "table.setGroupedStructure" => vec![
            json!({ "sheet_id": "missing", "row_numeric_spacing": [1.0] }),
            json!({ "sheet_id": "xy-1", "row_numeric_spacing": [1.0] }),
            json!({ "sheet_id": "col-1" }),
        ],
        "table.unlinkCalculatedVariable" => {
            vec![json!({ "sheet_id": "xy-1", "col": 0 }), json!({ "sheet_id": "mv-1", "col": 99 }), json!({ "sheet_id": "missing-mv", "col": 0 })]
        }
        "fit.listUserEquations" | "fit.getUserEquation" | "fit.saveUserEquation" | "fit.deleteUserEquation" | "fit.cloneBuiltinEquation" => vec![
            json!({ "dir": "../outside_escape" }),
            json!({ "id": "missing_eq" }),
            json!({ "id": "michaelis_menten", "name": "Collision", "dsl_source": "Y = a * X" }),
            json!({ "id": "bad_dsl", "name": "Bad", "dsl_source": "Y = ((" }),
            json!({ "builtin_id": "nonexistent_builtin_eq" }),
        ],
        "table.simulateXy" => vec![
            json!({ "sheet_id": "sim-bad", "row_count": u64::MAX }),
            json!({ "sheet_id": "sim-bad", "row_count": 0 }),
            json!({ "sheet_id": "sim-bad", "x_min": "NaN", "x_max": 1.0 }),
            json!({ "sheet_id": "sim-bad", "equation": "nonexistent_eq" }),
        ],
        "table.importPzfx" | "table.importPrism" | "table.importXlsx" => {
            vec![json!({ "xml": "<PrismFile><Broken" }), json!({ "bytes_base64": "AA=A" }), json!({ "bytes": [0, 1, 2, 3] })]
        }
        "transform.run" | "stats.run" | "fit.run" | "analyze.run" | "analysis.run" => vec![
            json!({ "source_sheet_id": "missing", "kind": "normalize" }),
            json!({ "source_sheet_id": "xy-1", "kind": "unknown_analysis_kind" }),
            json!({ "source_sheet_id": "col-1", "kind": "one_way_anova", "confidence_percent": 150.0 }),
        ],
        "stats.pvalueStack" => vec![
            json!({}),
            json!({ "source_sheet_id": "missing" }),
            json!({ "source_sheet_id": "col-1", "threshold": 0.05 }),
            json!({ "source_sheet_id": "col-1", "method": "not_a_method", "threshold": 0.05 }),
            json!({ "source_sheet_id": "col-1", "method": "bonferroni", "threshold": 1.5 }),
            json!({ "source_sheet_id": "col-1", "method": "bonferroni", "threshold": 0.0 }),
        ],
        "graph.setAxes" => vec![
            json!({ "sheet_id": "gr-seed", "x_axis": { "min": 100.0, "max": 10.0 } }),
            json!({ "sheet_id": "gr-seed", "axis": "y", "segments": [{}, {}, {}, {}] }),
        ],
        "graph.setSeries" => vec![
            json!({ "sheet_id": "gr-seed", "series_index": 0, "color": "not-a-hex-color" }),
            json!({ "sheet_id": "gr-seed", "series_index": u64::MAX, "color": "#FF0000" }),
        ],
        "graph.initialize"
        | "graph.addComparisonBrackets"
        | "graph.applyStyle"
        | "graph.applyStyleFrom"
        | "graph.updateFigureStyle"
        | "graph.dismissAdvisory"
        | "graph.restoreAdvisories"
        | "graph.setDirectLabelOffset" => vec![
            json!({ "sheet_id": "gr-seed", "donor_sheet_id": "missing-graph", "result_sheet_id": "missing-res" }),
            json!({ "sheet_id": "missing-graph", "kind": "bad_kind" }),
        ],
        "graph.linkAxes" => vec![json!({ "axis": "z", "sheet_ids": ["gr-seed"] }), json!({ "axis": "y", "sheet_ids": [] })],
        "graph.unlinkAxes" => vec![json!({}), json!({ "group_id": "missing-group" })],
        "graph.setCompactLetterDisplay" => vec![
            json!({ "sheet_id": "gr-seed", "enabled": true }),
            json!({ "sheet_id": "gr-seed", "result_sheet_id": "res-anova-seed", "pairwise_display_mode": "invalid_mode" }),
            json!({ "sheet_id": "gr-seed", "result_sheet_id": "res-anova-seed", "alpha_override": 1.5 }),
            json!({ "sheet_id": "gr-seed", "result_sheet_id": "res-anova-seed", "font_size_pt": 0.0 }),
        ],
        "layout.create"
        | "layout.addPanel"
        | "layout.alignOrigins"
        | "layout.distribute"
        | "layout.equalizeScaling"
        | "layout.reorderPanel"
        | "layout.removePanel" => {
            vec![
                json!({ "sheet_id": "", "preset": "nonexistent" }),
                json!({ "sheet_id": "missing-layout", "kind": "graph", "graph_sheet_id": "gr-seed", "bounds_pt": ["bad"] }),
                json!({ "sheet_id": "lay-seed", "mode": "explicit_percent", "percent": 0.5, "panel_index": 999, "action": "invalid_action" }),
            ]
        }
        "edit.pasteResultTable" => vec![
            json!({}),
            json!({ "source_sheet_id": "missing-res", "target_sheet_id": "gr-seed" }),
            json!({ "source_sheet_id": "res-anova-seed", "target_sheet_id": "col-1" }),
            json!({ "source_sheet_id": "res-anova-seed", "target_sheet_id": "gr-seed", "bounds_pt": [10.0, 10.0, -5.0, 20.0] }),
        ],
        "graph.insertImage" | "layout.insertImage" | "edit.pasteImage" => vec![
            json!({}),
            json!({ "sheet_id": "gr-seed", "target_sheet_id": "gr-seed" }),
            json!({ "sheet_id": "gr-seed", "target_sheet_id": "gr-seed", "path": "a.png", "bytes_base64": "aGVsbG8=" }),
            json!({ "sheet_id": "gr-seed", "target_sheet_id": "gr-seed", "path": "https://example.com/a.png" }),
            json!({ "sheet_id": "gr-seed", "target_sheet_id": "gr-seed", "bytes_base64": "PHN2Zz48L3N2Zz4=" }),
            json!({ "sheet_id": "gr-seed", "target_sheet_id": "gr-seed", "bytes_base64": "====" }),
        ],
        "graph.updateImage" | "layout.updateImage" => vec![
            json!({}),
            json!({ "sheet_id": "missing-sheet", "annotation_index": 0, "panel_id": "missing-panel" }),
            json!({ "sheet_id": "gr-seed", "annotation_index": 999, "width_pt": 20.0 }),
            json!({ "sheet_id": "lay-seed", "item_index": 999, "width_pt": -10.0 }),
            json!({ "sheet_id": "lay-seed", "panel_id": "missing", "crop": { "left_pt": 10000.0 } }),
        ],
        "export.png" | "export.tiff" | "export.jpg" | "graph.exportPng" => vec![
            json!({ "sheet_id": "gr-seed", "width_px": u32::MAX, "height_px": u32::MAX }),
            json!({ "sheet_id": "gr-seed", "width_px": 16_384, "height_px": 16_384 }),
            json!({ "sheet_id": "gr-seed", "dpi": 0 }),
            json!({ "sheet_id": "nonexistent", "compression": "bad_codec" }),
        ],
        "graph.applyCanvasPreset" | "layout.applyCanvasPreset" => vec![
            json!({ "sheet_id": "gr-seed", "preset": "nonexistent_preset" }),
            json!({ "sheet_id": "gr-seed", "preset": "SingleColumn88mm", "resize_mode": "unknown_mode" }),
            json!({ "sheet_id": "missing-sheet", "preset": "SingleColumn88mm" }),
        ],
        "graph.preflightCheck" | "graph.exportEmf" | "layout.exportEmf" | "result.generateReport" => {
            vec![json!({ "sheet_id": "missing-sheet", "format": "bad_fmt" }), json!({ "sheet_id": "xy-1" })]
        }
        "project.open" | "project.instantiateTemplate" => vec![
            json!({ "bytes_base64": "====" }),
            json!({ "bytes_base64": "aGVsbG8=" }),
            json!({ "path": next_temp_file("does_not_exist", "cbproj") }),
        ],
        _ => Vec::new(),
    };

    for params in bad_inputs {
        let mut s = base.clone();
        if let Ok(outcome) = execute_checked(&mut s, command_id, params) {
            assert_eq!(outcome.command_id, command_id);
        }
    }
}

fn verify_cyclic_and_frozen_protections() -> Result<(), String> {
    let mut s = seed_rich_fixture()?;
    for id in ["link-a", "link-b", "link-c"] {
        execute_checked(&mut s, "sheet.createData", json!({ "sheet_id": id, "kind": "xy", "cols": 1, "rows": 4 })).map_err(|e| e.to_string())?;
    }
    let link_params = |dst: &str, src: &str, sr: usize| json!({ "target_sheet_id": dst, "source_sheet_id": src, "source_range": { "start": { "row": 0, "col": 0 }, "end": { "row": 1, "col": 0 } }, "start_row": sr, "start_col": 0 });
    execute_checked(&mut s, "table.pasteLink", link_params("link-b", "link-a", 0)).map_err(|e| e.to_string())?;
    execute_checked(&mut s, "table.pasteLink", link_params("link-c", "link-b", 0)).map_err(|e| e.to_string())?;

    for src in ["link-b", "link-c"] {
        assert!(execute_checked(&mut s, "table.pasteLink", link_params("link-a", src, 0)).is_err(), "closing cycle link-a <- {src} must fail");
    }

    // Create floating note BEFORE freezing so update/delete reach the FrozenSheet guard instead of NotFound.
    let note_out = execute_checked(&mut s, "sheet.addFloatingNote", json!({ "sheet_id": "link-b", "body_markdown": "pre-freeze" }))
        .map_err(|e| e.to_string())?;
    let note_id = note_out.payload["note_id"].as_str().unwrap_or("note-1").to_owned();

    execute_checked(&mut s, "sheet.freeze", json!({ "sheet_id": "link-b" })).map_err(|e| e.to_string())?;
    for (cmd_id, params) in [
        ("sheet.rename", json!({ "sheet_id": "link-b", "title": "Hacked" })),
        ("sheet.delete", json!({ "sheet_id": "link-b" })),
        ("sheet.delete", json!({ "sheet_id": "link-a", "cascade": false })),
        ("table.setCell", json!({ "sheet_id": "link-b", "row": 0, "col": 0, "value": 9.0 })),
        ("table.excludeCells", json!({ "sheet_id": "link-b", "cells": [{ "row": 0, "col": 0 }], "excluded": true })),
        ("table.pasteTranspose", json!({ "sheet_id": "link-b", "rows": [["1.0", "2.0"]], "start_row": 2, "start_col": 0 })),
        ("table.sortRows", json!({ "sheet_id": "link-b", "by": "column", "col": 0, "direction": "asc" })),
        ("sheet.addFloatingNote", json!({ "sheet_id": "link-b", "body_markdown": "blocked" })),
        ("sheet.updateFloatingNote", json!({ "sheet_id": "link-b", "note_id": note_id, "minimized": true })),
        ("sheet.deleteFloatingNote", json!({ "sheet_id": "link-b", "note_id": note_id })),
        (
            "table.pasteLink",
            json!({ "target_sheet_id": "link-b", "source_sheet_id": "link-a", "source_range": { "start": { "row": 0, "col": 0 }, "end": { "row": 0, "col": 0 } }, "start_row": 2, "start_col": 0 }),
        ),
    ] {
        let Err(err) = execute_checked(&mut s, cmd_id, params) else {
            return Err(format!("{cmd_id} should fail on frozen state"));
        };
        assert_eq!(err.code, ErrorCode::FrozenSheet, "{cmd_id} failed with unexpected error code: {err}");
    }

    execute_checked(&mut s, "table.setCalculatedVariable", json!({ "sheet_id": "mv-1", "col": 2, "title": "Scaled", "formula": "= [Score] * 2" }))
        .map_err(|e| e.to_string())?;
    assert!(
        execute_checked(
            &mut s,
            "table.setCalculatedVariable",
            json!({ "sheet_id": "mv-1", "col": 1, "title": "Score", "formula": "= [Scaled] + 1" })
        )
        .is_err()
    );
    Ok(())
}

// ---------------------------------------------------------------------------
// Proptest 3: Arbitrary corrupt JSON fuzzing across all catalog commands
// ---------------------------------------------------------------------------

fn corrupt_value_strategy() -> BoxedStrategy<Value> {
    let strings = proptest::sample::select(vec![
        "",
        "NaN",
        "Infinity",
        "-Infinity",
        "xy-1",
        "col-1",
        "mv-1",
        "res-anova-seed",
        "nonexistent",
        "====",
        "<unclosed",
        "= [Missing] + 1",
        "18446744073709551615",
    ])
    .prop_map(|s| Value::String(s.to_owned()));

    let leaf = proptest::prop_oneof![
        Just(Value::Null),
        proptest::arbitrary::any::<bool>().prop_map(Value::Bool),
        proptest::sample::select(vec![json!(0), json!(-1), json!(1), json!(1000001), json!(u64::MAX), json!(1e308), json!(-1e308)]),
        strings,
    ];

    leaf.prop_recursive(3, 16, 4, |inner| {
        let keys = proptest::sample::select(vec![
            "sheet_id",
            "source_sheet_id",
            "target_sheet_id",
            "result_sheet_id",
            "graph_sheet_id",
            "row",
            "col",
            "subcol",
            "rows",
            "cols",
            "replicates",
            "index",
            "value",
            "cells",
            "kind",
            "title",
            "formula",
            "confidence_percent",
            "bounds_pt",
            "bytes_base64",
            "xml",
            "csv",
            "x",
            "y",
            "width_px",
            "height_px",
        ]);
        proptest::prop_oneof![
            vec(inner.clone(), 0..4).prop_map(Value::Array),
            vec((keys, inner), 0..5).prop_map(|pairs| Value::Object(pairs.into_iter().map(|(k, v)| (k.to_owned(), v)).collect())),
        ]
    })
    .boxed()
}

proptest! {
    #![proptest_config(proptest::test_runner::Config::with_cases(64))]

    #[test]
    fn proptest_arbitrary_corrupt_json_across_all_commands(
        steps in vec(((0..cmd::registry().len()).boxed(), corrupt_value_strategy()), 1..20)
    ) {
        let mut session = seed_rich_fixture().map_err(TestCaseError::fail)?;
        let fuzz_eq_dir = TempDir::new("fuzz-user-eq");
        let specs: Vec<_> = cmd::registry().specs().collect();
        for (cmd_idx, mut params) in steps {
            let cmd = specs.get(cmd_idx).ok_or_else(|| TestCaseError::fail(format!("oob cmd idx: {cmd_idx}")))?.id;
            let mut created_temp: Option<PathBuf> = None;
            let is_user_eq_cmd = cmd.contains("UserEquation") || cmd == "fit.cloneBuiltinEquation";
            if let Some(obj) = params.as_object_mut() {
                if obj.contains_key("path") || cmd.starts_with("export.") || cmd.contains("export") || cmd == "project.save" {
                    let safe = next_temp_file("fuzz", "tmp");
                    obj.insert(String::from("path"), json!(&safe));
                    created_temp = Some(safe);
                }
                if is_user_eq_cmd {
                    obj.insert(String::from("dir"), json!(fuzz_eq_dir.path()));
                }
                for dim in ["width_px", "height_px"] {
                    if obj.get(dim).and_then(Value::as_u64).is_some_and(|v| v > 128) {
                        obj.insert(dim.to_owned(), json!(u32::MAX));
                    }
                }
            } else if is_user_eq_cmd {
                session.set_path_policy(ExternalPathPolicy::reject_external());
            }

            let before = session.clone();
            let res = session.execute(cmd, params);
            if let Some(path) = created_temp {
                let _ = fs::remove_file(path);
            }
            if let Err(ref err) = res {
                prop_assert!(!err.message().contains("recovered from internal panic"), "fuzzed `{cmd}` panicked: {}", err.message());
                prop_assert_eq!(session.document(), before.document());
                prop_assert_eq!(&session, &before);
            }
            if is_user_eq_cmd {
                session.set_path_policy(ExternalPathPolicy::unconstrained());
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Proptest 4: Interleaved multi-step sequences + transactional rollback + undo/redo
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
enum SweepStep {
    CreateData { arch_idx: usize, cols: u8, rows: u8, id_tag: u16, corrupt: bool },
    SetCells { target_idx: usize, row: u8, col: u8, val_kind: u8 },
    ExcludeCells { target_idx: usize, row: u8, col: u8, excluded: bool, huge: bool },
    PasteLink { dst_idx: usize, src_idx: usize, cyclic_or_missing: u8 },
    SetCalculatedVariable { target_idx: usize, formula_kind: u8 },
    TransformRun { src_idx: usize, kind_idx: usize },
    StatsRun { src_idx: usize, kind_idx: usize },
    FitRun { src_idx: usize, kind_idx: usize },
    GraphInitialize { src_idx: usize, kind_idx: usize },
    GraphSetAxes { graph_idx: usize, hostile: bool },
    GraphAddComparisonBrackets { graph_idx: usize, res_idx: usize },
    GraphApplyStyleFrom { dst_idx: usize, src_idx: usize },
    LayoutCreate { hostile: bool },
    LayoutAddPanel { lay_idx: usize, graph_idx: usize, slot_idx: u8, hostile: bool },
    ClonePipeline { src_idx: usize },
    Freeze { target_idx: usize },
    Unfreeze { target_idx: usize },
    DeleteSheet { target_idx: usize, cascade: bool },
    Undo,
    Redo,
}

fn sweep_step_strategy() -> BoxedStrategy<SweepStep> {
    proptest::prop_oneof![
        3 => (0..5usize, 1..4u8, 2..6u8, 1..5000u16, proptest::bool::weighted(0.25))
            .prop_map(|(arch_idx, cols, rows, id_tag, corrupt)| SweepStep::CreateData { arch_idx, cols, rows, id_tag, corrupt }),
        3 => (0..8usize, 0..8u8, 0..4u8, 0..6u8)
            .prop_map(|(target_idx, row, col, val_kind)| SweepStep::SetCells { target_idx, row, col, val_kind }),
        2 => (0..8usize, 0..6u8, 0..4u8, proptest::arbitrary::any::<bool>(), proptest::bool::weighted(0.25))
            .prop_map(|(target_idx, row, col, excluded, huge)| SweepStep::ExcludeCells { target_idx, row, col, excluded, huge }),
        2 => (0..8usize, 0..8usize, 0..5u8).prop_map(|(dst_idx, src_idx, cyclic_or_missing)| SweepStep::PasteLink { dst_idx, src_idx, cyclic_or_missing }),
        2 => (0..8usize, 0..5u8).prop_map(|(target_idx, formula_kind)| SweepStep::SetCalculatedVariable { target_idx, formula_kind }),
        2 => (0..8usize, 0..4usize).prop_map(|(src_idx, kind_idx)| SweepStep::TransformRun { src_idx, kind_idx }),
        2 => (0..8usize, 0..4usize).prop_map(|(src_idx, kind_idx)| SweepStep::StatsRun { src_idx, kind_idx }),
        2 => (0..8usize, 0..4usize).prop_map(|(src_idx, kind_idx)| SweepStep::FitRun { src_idx, kind_idx }),
        2 => (0..8usize, 0..5usize).prop_map(|(src_idx, kind_idx)| SweepStep::GraphInitialize { src_idx, kind_idx }),
        2 => (0..8usize, proptest::bool::weighted(0.3)).prop_map(|(graph_idx, hostile)| SweepStep::GraphSetAxes { graph_idx, hostile }),
        2 => (0..8usize, 0..8usize).prop_map(|(graph_idx, res_idx)| SweepStep::GraphAddComparisonBrackets { graph_idx, res_idx }),
        2 => (0..8usize, 0..8usize).prop_map(|(dst_idx, src_idx)| SweepStep::GraphApplyStyleFrom { dst_idx, src_idx }),
        1 => proptest::bool::weighted(0.25).prop_map(|hostile| SweepStep::LayoutCreate { hostile }),
        2 => (0..6usize, 0..8usize, 0..6u8, proptest::bool::weighted(0.25))
            .prop_map(|(lay_idx, graph_idx, slot_idx, hostile)| SweepStep::LayoutAddPanel { lay_idx, graph_idx, slot_idx, hostile }),
        1 => (0..8usize).prop_map(|src_idx| SweepStep::ClonePipeline { src_idx }),
        1 => (0..8usize).prop_map(|target_idx| SweepStep::Freeze { target_idx }),
        1 => (0..8usize).prop_map(|target_idx| SweepStep::Unfreeze { target_idx }),
        1 => (0..8usize, proptest::arbitrary::any::<bool>()).prop_map(|(target_idx, cascade)| SweepStep::DeleteSheet { target_idx, cascade }),
        3 => Just(SweepStep::Undo),
        2 => Just(SweepStep::Redo),
    ]
    .boxed()
}

fn pick_id<T>(items: &[T], idx: usize, fallback: &str, id_of: fn(&T) -> &str) -> String {
    if items.is_empty() { fallback.to_owned() } else { id_of(&items[idx % items.len()]).to_owned() }
}

fn pick_data_id(doc: &ProjectDocument, idx: usize) -> String {
    pick_id(&doc.data_sheets, idx, "missing-data", |s| s.id.as_str())
}

fn pick_mv_or_any_id(doc: &ProjectDocument, idx: usize) -> String {
    let mv: Vec<&str> = doc.data_sheets.iter().filter(|d| d.archetype.kind() == TableKind::MultipleVariables).map(|d| d.id.as_str()).collect();
    if idx % 4 != 3 && !mv.is_empty() { mv[idx % mv.len()].to_owned() } else { pick_data_id(doc, idx) }
}

fn pick_result_id(doc: &ProjectDocument, idx: usize, prefer_pairwise: bool) -> String {
    if prefer_pairwise {
        let with_pw: Vec<&str> = doc.result_sheets.iter().filter(|r| !r.pairwise_comparisons.is_empty()).map(|r| r.id.as_str()).collect();
        if !with_pw.is_empty() {
            return with_pw[idx % with_pw.len()].to_owned();
        }
    }
    pick_id(&doc.result_sheets, idx, "missing-result", |s| s.id.as_str())
}

fn pick_graph_id(doc: &ProjectDocument, idx: usize) -> String {
    pick_id(&doc.graph_sheets, idx, "missing-graph", |s| s.id.as_str())
}

fn pick_any_sheet_id(doc: &ProjectDocument, idx: usize) -> String {
    let all: Vec<&str> = doc
        .data_sheets
        .iter()
        .map(|s| s.id.as_str())
        .chain(doc.result_sheets.iter().map(|s| s.id.as_str()))
        .chain(doc.graph_sheets.iter().map(|s| s.id.as_str()))
        .chain(doc.layout_sheets.iter().map(|s| s.id.as_str()))
        .collect();
    if all.is_empty() { String::from("missing-any") } else { all[idx % all.len()].to_owned() }
}

fn build_step_command(doc: &ProjectDocument, step: &SweepStep, step_num: usize) -> (&'static str, Value) {
    match step {
        SweepStep::CreateData { arch_idx, cols, rows, id_tag, corrupt } => {
            if *corrupt {
                let p = match arch_idx % 3 {
                    0 => json!({ "sheet_id": "bad", "rows": u64::MAX }),
                    1 => json!({ "sheet_id": format!("fuzz-{step_num}"), "archetype": "not_a_table" }),
                    _ => json!({ "sheet_id": pick_data_id(doc, *arch_idx), "kind": "xy" }),
                };
                return ("sheet.createData", p);
            }
            let arch = ["xy", "column", "grouped", "multiple_variables", "nested"][arch_idx % 5];
            let sid = format!("d-{step_num}-{id_tag}");
            if arch == "multiple_variables" {
                (
                    "sheet.createData",
                    json!({ "sheet_id": sid, "kind": "multiple_variables", "cols": 3, "rows": *rows, "variables": [{ "title": "Cohort", "role": "Categorical" }, { "title": "Score", "role": "Continuous" }, { "title": "Scaled", "role": "Continuous" }] }),
                )
            } else {
                ("sheet.createData", json!({ "sheet_id": sid, "kind": arch, "cols": *cols, "rows": *rows }))
            }
        }
        SweepStep::SetCells { target_idx, row, col, val_kind } => {
            let val = match val_kind % 6 {
                0 => json!(10.0 + f64::from(*row)),
                1 => json!(f64::from(*col) * 3.5 + 1.0),
                2 => json!("GroupA"),
                3 => json!("NaN"),
                4 => json!("Infinity"),
                _ => json!([1, 2]),
            };
            let r = if *val_kind == 5 { json!(u64::MAX) } else { json!(*row) };
            ("table.setCells", json!({ "sheet_id": pick_data_id(doc, *target_idx), "edits": [{ "row": r, "col": *col, "value": val }] }))
        }
        SweepStep::ExcludeCells { target_idx, row, col, excluded, huge } => {
            let r = if *huge { u64::MAX } else { u64::from(*row) };
            ("table.excludeCells", json!({ "sheet_id": pick_data_id(doc, *target_idx), "cells": [{ "row": r, "col": *col }], "excluded": *excluded }))
        }
        SweepStep::PasteLink { dst_idx, src_idx, cyclic_or_missing } => {
            let dst = pick_data_id(doc, *dst_idx);
            let src = match cyclic_or_missing % 4 {
                0 => dst.clone(),
                1 => String::from("nonexistent-link-source"),
                _ => pick_data_id(doc, *src_idx),
            };
            (
                "table.pasteLink",
                json!({ "target_sheet_id": dst, "source_sheet_id": src, "source_range": { "start": { "row": 0, "col": 0 }, "end": { "row": 1, "col": 0 } }, "start_row": 0, "start_col": 0 }),
            )
        }
        SweepStep::SetCalculatedVariable { target_idx, formula_kind } => {
            let (col, title, formula) = match formula_kind % 5 {
                0 => (2u64, "Scaled", "= [Score] * 2"),
                1 => (2u64, "Scaled", "= [Score] + 10"),
                2 => (2u64, "Scaled", "= [MissingCol] / 2"),
                3 => (2u64, "Scaled", "= [Scaled] + 1"),
                _ => (u64::MAX, "BadCol", "= 1"),
            };
            (
                "table.setCalculatedVariable",
                json!({ "sheet_id": pick_mv_or_any_id(doc, *target_idx), "col": col, "title": title, "formula": formula }),
            )
        }
        SweepStep::TransformRun { src_idx, kind_idx } => {
            let src = if *kind_idx == 3 { String::from("missing-src") } else { pick_data_id(doc, *src_idx) };
            let kind = ["normalize", "log10", "baseline_subtract", "bogus_xform"][kind_idx % 4];
            ("transform.run", json!({ "sheet_id": format!("rx-{step_num}"), "source_sheet_id": src, "kind": kind }))
        }
        SweepStep::StatsRun { src_idx, kind_idx } => {
            let src = if *kind_idx == 3 { String::from("missing-src") } else { pick_data_id(doc, *src_idx) };
            let kind = ["descriptive_stats", "one_way_anova", "unpaired_t_test", "bogus_stat"][kind_idx % 4];
            ("stats.run", json!({ "sheet_id": format!("rs-{step_num}"), "source_sheet_id": src, "kind": kind }))
        }
        SweepStep::FitRun { src_idx, kind_idx } => {
            let src = if *kind_idx == 3 { String::from("missing-src") } else { pick_data_id(doc, *src_idx) };
            let kind = ["linear_regression", "nonlinear_4pl", "exponential_one_phase_decay", "bogus_fit"][kind_idx % 4];
            ("fit.run", json!({ "sheet_id": format!("rf-{step_num}"), "source_sheet_id": src, "kind": kind }))
        }
        SweepStep::GraphInitialize { src_idx, kind_idx } => {
            let kind = ["xy", "column", "grouped", "multiple_variables", "bad_graph_kind"][kind_idx % 5];
            if let Some(gid) = doc.graph_sheets.iter().find(|g| !g.initialized).map(|g| g.id.as_str().to_owned())
                && *kind_idx != 4
            {
                ("graph.initialize", json!({ "sheet_id": gid, "kind": kind }))
            } else {
                let src = if *kind_idx == 4 { String::from("missing-src") } else { pick_data_id(doc, *src_idx) };
                ("graph.create", json!({ "sheet_id": format!("g-{step_num}"), "data_sheet_id": src, "kind": kind, "initialized": *src_idx % 2 == 0 }))
            }
        }
        SweepStep::GraphSetAxes { graph_idx, hostile } => {
            let gid = pick_graph_id(doc, *graph_idx);
            if *hostile {
                ("graph.setAxes", json!({ "sheet_id": gid, "x_axis": { "min": 50.0, "max": 5.0 }, "axis": "y", "segments": [{}, {}, {}, {}] }))
            } else {
                ("graph.setAxes", json!({ "sheet_id": gid, "x_axis": { "scale": "linear" }, "y_axis": { "scale": "linear" } }))
            }
        }
        SweepStep::GraphAddComparisonBrackets { graph_idx, res_idx } => (
            "graph.addComparisonBrackets",
            json!({ "sheet_id": pick_graph_id(doc, *graph_idx), "result_sheet_id": pick_result_id(doc, *res_idx, true), "significant_only": false }),
        ),
        SweepStep::GraphApplyStyleFrom { dst_idx, src_idx } => {
            ("graph.applyStyleFrom", json!({ "sheet_id": pick_graph_id(doc, *dst_idx), "donor_sheet_id": pick_graph_id(doc, *src_idx) }))
        }
        SweepStep::LayoutCreate { hostile } => {
            if *hostile {
                ("layout.create", json!({ "sheet_id": "", "preset": 123 }))
            } else {
                ("layout.create", json!({ "sheet_id": format!("l-{step_num}"), "preset": "double_column", "grid_template": [2, 2] }))
            }
        }
        SweepStep::LayoutAddPanel { lay_idx, graph_idx, slot_idx, hostile } => {
            let lid = pick_id(&doc.layout_sheets, *lay_idx, "missing-layout", |s| s.id.as_str());
            let gid = pick_graph_id(doc, *graph_idx);
            let bounds = if *hostile {
                json!(["bad"])
            } else {
                let o = f64::from(*slot_idx % 4) * 30.0;
                json!([20.0 + o, 20.0 + o, 180.0, 120.0])
            };
            ("layout.addPanel", json!({ "sheet_id": lid, "kind": "graph", "graph_sheet_id": gid, "bounds_pt": bounds }))
        }
        SweepStep::ClonePipeline { src_idx } => {
            ("sheet.clonePipeline", json!({ "sheet_id": pick_data_id(doc, *src_idx), "prefix": format!("cp{step_num}"), "clear_data": false }))
        }
        SweepStep::Freeze { target_idx } => ("sheet.freeze", json!({ "sheet_id": pick_any_sheet_id(doc, *target_idx) })),
        SweepStep::Unfreeze { target_idx } => ("sheet.unfreeze", json!({ "sheet_id": pick_any_sheet_id(doc, *target_idx) })),
        SweepStep::DeleteSheet { target_idx, cascade } => {
            ("sheet.delete", json!({ "sheet_id": pick_any_sheet_id(doc, *target_idx), "cascade": *cascade }))
        }
        SweepStep::Undo => ("edit.undo", json!({})),
        SweepStep::Redo => ("edit.redo", json!({})),
    }
}

fn execute_tracked_step(
    session: &mut Session,
    undo_model: &mut Vec<ProjectDocument>,
    redo_model: &mut Vec<ProjectDocument>,
    cmd: &str,
    params: Value,
) -> Result<(), TestCaseError> {
    let before_session = session.clone();
    let before_doc = before_session.document().clone();
    match session.execute(cmd, params) {
        Err(err) => {
            prop_assert!(!err.message().contains("recovered from internal panic"), "command `{cmd}` panicked: {}", err.message());
            prop_assert_eq!(session.document(), &before_doc);
            prop_assert_eq!(session, &before_session);
        }
        Ok(outcome) => {
            prop_assert_eq!(outcome.command_id.as_str(), cmd);
            match cmd {
                "edit.undo" => match undo_model.pop() {
                    Some(prev) => {
                        prop_assert!(outcome.mutated);
                        prop_assert_eq!(session.document(), &prev);
                        redo_model.push(before_doc);
                    }
                    None => {
                        prop_assert!(!outcome.mutated);
                        prop_assert_eq!(session.document(), &before_doc);
                    }
                },
                "edit.redo" => match redo_model.pop() {
                    Some(next) => {
                        prop_assert!(outcome.mutated);
                        prop_assert_eq!(session.document(), &next);
                        undo_model.push(before_doc);
                    }
                    None => {
                        prop_assert!(!outcome.mutated);
                        prop_assert_eq!(session.document(), &before_doc);
                    }
                },
                _ if outcome.mutated => {
                    undo_model.push(before_doc);
                    redo_model.clear();
                }
                _ => prop_assert_eq!(session.document(), &before_doc),
            }
        }
    }
    Ok(())
}

proptest! {
    #![proptest_config(proptest::test_runner::Config::with_cases(64))]

    #[test]
    fn proptest_interleaved_sequences_zero_panic_rollback_and_undo_redo(
        steps in vec(sweep_step_strategy(), 12..36)
    ) {
        let initial_doc = seed_rich_fixture().map_err(TestCaseError::fail)?.document().clone();
        let mut session = Session::from_document(initial_doc.clone());
        let (mut undo_model, mut redo_model) = (Vec::new(), Vec::new());

        for (step_num, step) in steps.iter().enumerate() {
            let (cmd, params) = build_step_command(session.document(), step, step_num);
            execute_tracked_step(&mut session, &mut undo_model, &mut redo_model, cmd, params)?;
        }

        while !undo_model.is_empty() {
            execute_tracked_step(&mut session, &mut undo_model, &mut redo_model, "edit.undo", json!({}))?;
        }
        prop_assert_eq!(session.document(), &initial_doc);
        execute_tracked_step(&mut session, &mut undo_model, &mut redo_model, "edit.undo", json!({}))?;
        prop_assert_eq!(session.document(), &initial_doc);

        while !redo_model.is_empty() {
            execute_tracked_step(&mut session, &mut undo_model, &mut redo_model, "edit.redo", json!({}))?;
        }
        let tip_doc = session.document().clone();
        execute_tracked_step(&mut session, &mut undo_model, &mut redo_model, "edit.redo", json!({}))?;
        prop_assert_eq!(session.document(), &tip_doc);
    }
}

#[test]
fn pre_cancelled_analysis_kind_sweep() -> Result<(), String> {
    let cancelled = AtomicBool::new(true);

    let xy = xy_sheet(
        "xy-cancel",
        "Dose Response",
        "X",
        &[0.1, 1.0, 10.0, 100.0, 1000.0, 10000.0],
        &[("A", &[98.0, 85.0, 52.0, 21.0, 8.0, 4.0]), ("B", &[100.0, 90.0, 60.0, 30.0, 12.0, 6.0])],
    );
    let col = col_sheet(
        "col-cancel",
        "Column Groups",
        &[("A", &[10.0, 12.0, 11.0, 13.0, 14.0, 15.0]), ("B", &[24.0, 26.0, 25.0, 27.0, 28.0, 29.0]), ("C", &[40.0, 42.0, 41.0, 43.0, 44.0, 45.0])],
    );
    let mut grouped = DataSheet::new(
        "grp-cancel",
        "Grouped Factorial",
        TableArchetype::Grouped(GroupedTable::new(SubcolumnMode::RawReplicates(2), 2, 2).map_err(|e| e.to_string())?),
    )
    .map_err(|e| e.to_string())?;
    for row in 0..2 {
        for col_idx in 0..2 {
            for sub in 0..2 {
                let val = 10.0 + (row * 4 + col_idx * 2 + sub) as f64;
                grouped.set_cell(CellCoord::new(row, col_idx, sub), Cell::number(val)).map_err(|e| e.to_string())?;
            }
        }
    }
    let mut cont =
        DataSheet::new("cont-cancel", "Contingency 3x3", TableArchetype::Contingency(ContingencyTable::new(3, 3).map_err(|e| e.to_string())?))
            .map_err(|e| e.to_string())?;
    for (r, counts) in [[12.0, 5.0, 3.0], [4.0, 11.0, 6.0], [2.0, 7.0, 14.0]].iter().enumerate() {
        for (c, &v) in counts.iter().enumerate() {
            cont.set_cell(CellCoord::new(r, c, 0), Cell::number(v)).map_err(|e| e.to_string())?;
        }
    }
    let mv = mv_sheet(
        "mv-cancel",
        "Multivariate & Survival",
        &[],
        &[
            (
                "Time",
                Some(VariableRole::Continuous),
                &[Cell::number(1.0), Cell::number(2.0), Cell::number(3.0), Cell::number(4.0), Cell::number(5.0), Cell::number(6.0)],
            ),
            (
                "Event",
                Some(VariableRole::Continuous),
                &[Cell::number(1.0), Cell::number(0.0), Cell::number(1.0), Cell::number(2.0), Cell::number(1.0), Cell::number(0.0)],
            ),
            (
                "Score",
                Some(VariableRole::Continuous),
                &[Cell::number(10.0), Cell::number(15.0), Cell::empty(), Cell::number(25.0), Cell::number(30.0), Cell::number(35.0)],
            ),
            (
                "Arm",
                Some(VariableRole::Categorical),
                &[Cell::text("Ctrl"), Cell::text("Ctrl"), Cell::text("Ctrl"), Cell::text("Drug"), Cell::text("Drug"), Cell::text("Drug")],
            ),
        ],
    );

    let cases: Vec<(&str, &DataSheet, AnalysisKind)> = vec![
        (
            "descriptive_bootstrap",
            &col,
            AnalysisKind::DescriptiveStats(DescriptiveSpec { bootstrap_ci: Some(BootstrapCiSpec::default()), ..DescriptiveSpec::default() }),
        ),
        (
            "two_group_bootstrap",
            &col,
            AnalysisKind::TwoGroupComparison(TwoGroupSpec { bootstrap_ci: Some(BootstrapCiSpec::default()), ..TwoGroupSpec::default() }),
        ),
        (
            "two_group_shift_function",
            &col,
            AnalysisKind::TwoGroupComparison(TwoGroupSpec {
                method: TwoGroupMethod::ShiftFunction,
                bootstrap_ci: Some(BootstrapCiSpec::default()),
                ..TwoGroupSpec::default()
            }),
        ),
        ("one_way_anova", &col, AnalysisKind::OneWayAnova(OneWayAnovaSpec::default())),
        ("factorial_anova", &grouped, AnalysisKind::FactorialAnova(FactorialAnovaSpec::default())),
        (
            "nonlinear_contrasts_profile_ci",
            &xy,
            AnalysisKind::NonlinearRegression(Box::new(NonlinearFitSpec {
                profile_likelihood_ci: true,
                parameter_contrasts: Some(CurveParameterContrastSpec::default()),
                ..NonlinearFitSpec::new("log_agonist_vs_response_4pl")
            })),
        ),
        (
            "glm_profile_ci",
            &mv,
            AnalysisKind::GeneralizedLinearModel(GlmSpec {
                family: GlmFamily::Logistic,
                response_column: 1,
                predictor_columns: vec![0, 2],
                ci_method: RegressionCiMethod::ProfileLikelihood,
                ..GlmSpec::default()
            }),
        ),
        (
            "contingency_rxc_fisher",
            &cont,
            AnalysisKind::Contingency(ContingencySpec { method: ContingencyMethod::FisherExact, ..ContingencySpec::default() }),
        ),
        (
            "pca_parallel_analysis",
            &mv,
            AnalysisKind::Multivariate(MultivariateSpec::Pca {
                standardize: true,
                parallel_analysis_seed: Some(42),
                pcr_outcome_column: None,
                retention_rule: Default::default(),
                emit_extra_matrices: false,
            }),
        ),
        (
            "clustering_gap_statistic",
            &mv,
            AnalysisKind::Multivariate(MultivariateSpec::Clustering {
                k_means_k: Some(2),
                distance: Default::default(),
                linkage: Default::default(),
                k_sweep_max: Some(4),
                consensus_optimal_k: true,
                kmeans_algorithm: Default::default(),
                cluster_direction: Default::default(),
                cut_height: None,
                emit_anova_tab: false,
            }),
        ),
        (
            "mice_imputation",
            &mv,
            AnalysisKind::Multivariate(MultivariateSpec::MultipleImputation {
                imputations_m: 5,
                max_iters: 5,
                seed: 42,
                response_column: None,
                predictor_columns: Vec::new(),
            }),
        ),
        (
            "survival_cox_profile_ci",
            &mv,
            AnalysisKind::Survival(SurvivalAnalysisSpec::CoxProportionalHazards {
                time_column: 0,
                status_column: 1,
                predictor_columns: vec![2],
                reference_levels: Vec::new(),
                tie_method: Default::default(),
                formula: None,
                covariate_profiles: Vec::new(),
                nested_comparison: None,
                emit_cox_snell_residuals: false,
                ci_method: RegressionCiMethod::ProfileLikelihood,
                event_code: None,
                censored_code: None,
                treat_other_as: Default::default(),
            }),
        ),
        ("competing_risks", &mv, AnalysisKind::CompetingRisks(CompetingRisksSpec::default())),
    ];

    for (label, ds, kind) in cases {
        let spec = AnalysisSpec::new(format!("res-{label}"), ds.id.clone(), kind).map_err(|e| e.to_string())?;
        if matches!(spec.kind, AnalysisKind::NonlinearRegression(_)) {
            let fit_res = curvebook_fit::execute_analysis_cancellable(&spec, ds, &curvebook_fit::HookContext::default(), Some(&cancelled));
            assert!(matches!(fit_res, Err(curvebook_fit::FitError::Cancelled)), "expected FitError::Cancelled for `{label}`, got {fit_res:?}");
        } else {
            let stats_res = curvebook_stats::run_analysis_cancellable(ds, &spec, Some(&cancelled));
            assert!(
                matches!(stats_res, Err(curvebook_stats::CancellableStatsError::Cancelled)),
                "expected CancellableStatsError::Cancelled for `{label}`, got {stats_res:?}"
            );
        }

        let mut doc = ProjectDocument::new(format!("Cancel {label}")).map_err(|e| e.to_string())?;
        doc.add_data_sheet(ds.clone()).map_err(|e| e.to_string())?;
        doc.add_result_sheet(ResultSheet::new(spec).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
        let dag_err = curvebook_engine::dag::recalculate_project_with_report_cancellable(&mut doc, Some(&cancelled))
            .expect_err(&format!("DAG recalc for `{label}` must cancel"));
        assert_eq!(dag_err.code, ErrorCode::Cancelled, "expected ErrorCode::Cancelled for `{label}`, got {dag_err}");
    }
    Ok(())
}

fn extract_fn_body<'a>(src: &'a str, fn_sig: &str) -> Result<&'a str, String> {
    let start = src.find(fn_sig).ok_or_else(|| format!("missing function `{fn_sig}`"))?;
    let open = src.get(start..).and_then(|tail| tail.find('{')).map(|i| start + i).ok_or_else(|| format!("missing `{{` for `{fn_sig}`"))?;
    let bytes = src.as_bytes();
    let (mut i, mut depth) = (open, 0usize);
    while i < bytes.len() {
        if bytes.get(i..i + 2) == Some(b"//") {
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        if bytes[i] == b'"' {
            i += 1;
            while i < bytes.len() {
                if bytes[i] == b'\\' {
                    i += 2;
                    continue;
                }
                if bytes[i] == b'"' {
                    i += 1;
                    break;
                }
                i += 1;
            }
            continue;
        }
        match bytes[i] {
            b'{' => depth += 1,
            b'}' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return src.get(open..=i).ok_or_else(|| format!("invalid UTF-8 boundary for `{fn_sig}`"));
                }
            }
            _ => {}
        }
        i += 1;
    }
    Err(format!("unclosed function body for `{fn_sig}`"))
}

fn extract_quoted_literals(body: &str) -> Vec<String> {
    let bytes = body.as_bytes();
    let (mut i, mut out) = (0usize, Vec::new());
    while i < bytes.len() {
        if bytes.get(i..i + 2) == Some(b"//") {
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        if bytes[i] == b'"' {
            let start = i + 1;
            i = start;
            while i < bytes.len() {
                if bytes[i] == b'\\' {
                    i += 2;
                    continue;
                }
                if bytes[i] == b'"' {
                    if let Some(lit) = body.get(start..i) {
                        out.push(lit.to_owned());
                    }
                    i += 1;
                    break;
                }
                i += 1;
            }
            continue;
        }
        i += 1;
    }
    out
}

#[test]
fn ui_and_mcp_command_id_literals_exist_in_registry() -> Result<(), String> {
    let ws_root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .ok_or_else(|| String::from("failed to resolve workspace root from CARGO_MANIFEST_DIR"))?;
    let registry = cmd::registry();

    for (rel_path, fn_sig) in [
        ("crates/mcp/src/protocol/tasks.rs", "fn is_task_eligible_command_id("),
        ("crates/ui-egui/src/egui_shell/intents/executors.rs", "fn created_sheet_id_from_outcome("),
    ] {
        let src = fs::read_to_string(ws_root.join(rel_path)).map_err(|e| format!("failed to read {rel_path}: {e}"))?;
        let body = extract_fn_body(&src, fn_sig)?;
        let dotted: Vec<String> = extract_quoted_literals(body).into_iter().filter(|lit| lit.contains('.')).collect();
        assert!(!dotted.is_empty(), "expected at least one command-ID literal in {rel_path}::{fn_sig}");
        for lit in dotted {
            if lit.ends_with('.') {
                assert!(
                    registry.specs().any(|spec| spec.id.starts_with(lit.as_str())),
                    "{rel_path} ({fn_sig}) references unknown command-ID prefix `{lit}`"
                );
            } else {
                assert!(registry.get(&lit).is_some(), "{rel_path} ({fn_sig}) references nonexistent engine command ID `{lit}`");
            }
        }
    }
    Ok(())
}
