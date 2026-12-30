//! Workflows, hooks, Monte Carlo, Page Layouts, templates, merges, family duplication, frozen
//! results, and Scope B invariants:
//! preserves all 5 original targeted tests + guards `F3`, `F8`, `F9`, `F10`, `F11`, `F13`,
//! `F20`, `F22`, and unguarded Scope B findings (`F16`, `F20-prior`, `F26`, `F30`, `F32`, `F37`).

use super::*;

/// Standalone `PowerAnalysis`, read-only `ImportedSnapshot`, `Transpose`, and `MonteCarloSimulation`
/// session used by the exhaustive 33-variant coverage guard in `mod.rs`.
pub(super) fn standalone_and_monte_carlo_world() -> Session {
    let mut s = table("xy", &["Alfa", "Bravo", "Carla"], 8, 1);
    ok_cmd(&mut s, "table.setXCells", json!({ "sheet_id": "d", "start_row": 0, "values": [1, 2, 3, 4, 5, 6, 7, 8] }));
    fill(&mut s, 8, 3, 1, |r, c, _| json!(2.0 + [0.8, 2.5, 4.0][c] * (r + 1) as f64 + value(r, c, 0) * 0.1));
    ok_cmd(&mut s, "fit.run", json!({ "sheet_id": "lin", "source_sheet_id": "d", "kind": "linear" }));
    ok_cmd(&mut s, "transform.run", json!({ "sheet_id": "tr", "source_sheet_id": "d", "kind": "transpose" }));
    ok_cmd(
        &mut s,
        "stats.run",
        json!({
            "sheet_id": "mc",
            "source_sheet_id": "d",
            "kind": "monte_carlo",
            "seed": 17,
            "iterations": 15,
            "downstream_result_sheet_id": "lin",
            "tracked_scalars": [{ "label": "Bravo slope", "parameter_key": "Slope", "data_set_index": 1 }]
        }),
    );
    ok_cmd(
        &mut s,
        "stats.run",
        json!({ "sheet_id": "pwr", "source_sheet_id": "d", "kind": "power_analysis", "family": "unpaired_t", "alpha": 0.05, "target_power": 0.8, "effect_size": 0.5 }),
    );
    let mut doc = s.document().clone();
    let snap_spec = AnalysisSpec::new(
        "snap",
        "d",
        AnalysisKind::ImportedSnapshot(ImportedSnapshotSpec { original_kind_label: String::from("Imported summary") }),
    )
    .unwrap();
    let snap = ResultSheet::new_imported(snap_spec, "test", "Imported summary", "static snapshot").unwrap();
    doc.add_result_sheet(snap).unwrap();
    Session::from_document(doc)
}

// ---------------------------------------------------------------------------
// Original 5 targeted guard tests (MUST stay green on base commit)
// ---------------------------------------------------------------------------

/// Frozen results keep their numbers under the same names, and so do graphs that show them.
#[test]
fn layout_edits_keep_what_frozen_results_say() {
    let mut wrong = Vec::new();
    for (world, frozen) in [
        (worlds_groups::column_world(), &["control", "tukey", "dunn", "t", "desc"][..]),
        (worlds_xy_mv::xy_world(), &["line", "lines", "curves", "desc"][..]),
        (worlds_xy_mv::survival_world(), &["km", "km-pairs"][..]),
        (worlds_xy_mv::variables_world(), &["desc", "curves-plain", "curves", "risks", "site-yuen"][..]),
    ] {
        let mut base = Session::from_document(world.base.document().clone());
        for id in frozen {
            ok_cmd(&mut base, "sheet.freeze", json!({ "sheet_id": id }));
        }
        let before = look(&base);
        // A frozen result keeps the old names of columns and levels.
        for e in world.edits.iter().filter(|e| e.effect == Effect::Layout && e.renames.is_empty()) {
            let mut s = Session::from_document(base.document().clone());
            if !apply(&mut s, e) {
                continue;
            }
            for (when, unfreeze) in [("frozen", false), ("unfrozen", true)] {
                for id in frozen.iter().filter(|_| unfreeze) {
                    ok_cmd(&mut s, "sheet.unfreeze", json!({ "sheet_id": id }));
                }
                let problems = compare_all(&before, &look(&s), difference);
                wrong.extend(
                    problems
                        .into_iter()
                        .map(|(id, problem)| format!("{} / {id} {when}: {} -> {problem}", world.name, describe(std::slice::from_ref(e)))),
                );
            }
        }
    }
    assert!(wrong.is_empty(), "{} changes:\n{}", wrong.len(), wrong.join("\n"));
}

/// The bracket is drawn with the P value of the groups it was placed on.
#[test]
fn a_bracket_on_a_frozen_result_is_drawn_with_its_own_p_value() {
    let drawn = |s: &mut Session| {
        let out = s.execute("graph.exportSvg", json!({ "sheet_id": "g-control" })).unwrap();
        out.payload["svg"].as_str().unwrap().matches("0.3590").count()
    };
    let mut s = worlds_groups::column_world().base;
    ok_cmd(&mut s, "sheet.freeze", json!({ "sheet_id": "control" }));
    assert_eq!(drawn(&mut s), 1, "Bravo and Delta");
    ok_cmd(&mut s, "table.insertColumn", json!({ "sheet_id": "d", "at_col": 2, "title": "New" }));
    assert_eq!(drawn(&mut s), 1, "Bravo and Delta after the insert");
}

/// Undo brings back the quotes and the data together, also after a one-cell edit that reorders groups.
#[test]
fn undo_restores_quoted_numbers_with_the_groups() {
    let mut s = worlds_xy_mv::variables_world().base;
    ok_cmd(&mut s, "table.setCategoricalOrder", json!({ "sheet_id": "d", "title": "Dose", "order": "entry_order" }));
    let before = look(&s);
    let quoted = |s: &Session| {
        let graph = s.document().graph_sheet(&SheetId::new("g")).unwrap();
        graph.spec.inline_hooks().into_iter().find_map(|hook| match hook {
            HookSource::ResultScalar { result_sheet_id, data_set_index, .. } if result_sheet_id.as_str() == "curves-plain" => data_set_index,
            _ => None,
        })
    };
    assert_eq!(quoted(&s), Some(0));
    // The first row moves from Vehicle to Upper. The order is then Upper, Lower, Middle, Vehicle.
    ok_cmd(&mut s, "table.setCell", json!({ "sheet_id": "d", "row": 0, "col": 1, "value": "Upper" }));
    assert_eq!(quoted(&s), Some(3));
    assert!(s.undo().unwrap());
    assert_eq!(compare_all(&before, &look(&s), difference), Vec::new());
}

/// F9, F10, F12, F17, F18 (2026-12-28 run): grouped & multi-response MV curve fits keep their
/// selected curves, control curves, fitted-equation annotations, and `" | "` level names across
/// column inserts and level reorders, and reject silent `mv_group_columns` changes.
#[test]
fn grouped_and_multi_response_curve_fits_keep_their_curves_across_edits() {
    let mut s = worlds_xy_mv::variables_world().base;
    ok_cmd(
        &mut s,
        "fit.run",
        json!({
            "sheet_id": "curves-sel",
            "source_sheet_id": "d",
            "kind": "straight_line",
            "mv_x_columns": [2],
            "mv_y_columns": [0],
            "mv_group_columns": [1],
            "selected_data_sets": [0, 1, 2],
            "parameter_contrasts": {
                "family": { "VsControl": { "control_dataset_index": 0 } },
                "adjustment": "Holm",
                "prefer_profile_ci": false
            }
        }),
    );
    {
        let mut doc = s.document().clone();
        let gs = doc.graph_sheet_mut(&SheetId::new("g")).unwrap();
        gs.spec.annotations.push(GraphAnnotation::ModelEquation {
            result_sheet_id: SheetId::new("curves-sel"),
            data_set_index: 1,
            mode: EquationDisplayMode::Substituted,
            bounds_pt: RectPt::new(10.0, 10.0, 120.0, 24.0),
            font_size_pt: 9.0,
            bordered: false,
        });
        s = Session::from_document(doc);
    }
    let eq_idx = |s: &Session| {
        s.document()
            .graph_sheet(&SheetId::new("g"))
            .unwrap()
            .spec
            .annotations
            .iter()
            .find_map(|a| match a {
                GraphAnnotation::ModelEquation { result_sheet_id, data_set_index, .. } if result_sheet_id.as_str() == "curves-sel" => {
                    Some(*data_set_index)
                }
                _ => None,
            })
            .unwrap()
    };
    let before = look(&s);
    assert_eq!(eq_idx(&s), 1);

    ok_cmd(&mut s, "table.insertColumn", json!({ "sheet_id": "d", "at_col": 0, "title": "New" }));
    assert_eq!(s.document().result_sheet(&SheetId::new("curves-sel")).unwrap().analysis.selected_data_sets, vec![0, 1, 2]);
    assert_eq!(eq_idx(&s), 1);
    assert_eq!(compare_all(&before, &look(&s), difference), Vec::new());

    ok_cmd(&mut s, "table.setCategoricalOrder", json!({ "sheet_id": "d", "title": "Dose", "levels": ["Upper", "Middle", "Lower", "Vehicle"] }));
    assert_eq!(eq_idx(&s), 2, "Lower moved from 1 to 2");
    assert_eq!(compare_all(&before, &look(&s), difference), Vec::new());

    assert!(
        s.execute("analysis.updateParams", json!({ "sheet_id": "curves-sel", "mv_group_columns": [5] })).is_err(),
        "changing mv_group_columns with inherited VsControl must be rejected"
    );

    let mut sm = worlds_xy_mv::variables_world().base;
    ok_cmd(
        &mut sm,
        "fit.run",
        json!({
            "sheet_id": "curves-multi",
            "source_sheet_id": "d",
            "kind": "straight_line",
            "mv_x_columns": [2],
            "mv_y_columns": [0, 5],
            "mv_group_columns": [1],
            "parameter_contrasts": {
                "family": { "VsControl": { "control_dataset_index": 0 } },
                "adjustment": "Holm",
                "prefer_profile_ci": false
            }
        }),
    );
    let before_m = look(&sm);
    ok_cmd(&mut sm, "table.setCategoricalOrder", json!({ "sheet_id": "d", "title": "Dose", "levels": ["Upper", "Middle", "Lower", "Vehicle"] }));
    assert_eq!(compare_all(&before_m, &look(&sm), difference), Vec::new());

    let mut sp = Session::new();
    ok_cmd(&mut sp, "sheet.createData", json!({ "sheet_id": "p", "kind": "multiple_variables", "cols": 4, "rows": 12 }));
    ok_cmd(&mut sp, "table.setTitles", json!({ "sheet_id": "p", "titles": ["Y", "G1", "G2", "X"] }));
    let mut edits = Vec::new();
    for (r, (g1, g2, x, y)) in [
        ("A | B", "C", 1.0, 2.0),
        ("A | B", "C", 2.0, 4.1),
        ("A | B", "C", 3.0, 6.0),
        ("A", "B | C", 1.0, 1.0),
        ("A", "B | C", 2.0, 2.9),
        ("A", "B | C", 3.0, 5.1),
        ("A | B", "B | C", 1.0, 3.0),
        ("A | B", "B | C", 2.0, 5.0),
        ("A | B", "B | C", 3.0, 7.2),
        ("A", "C", 1.0, 0.5),
        ("A", "C", 2.0, 1.5),
        ("A", "C", 3.0, 2.6),
    ]
    .into_iter()
    .enumerate()
    {
        edits.push(json!({ "row": r, "col": 0, "value": y }));
        edits.push(json!({ "row": r, "col": 1, "value": g1 }));
        edits.push(json!({ "row": r, "col": 2, "value": g2 }));
        edits.push(json!({ "row": r, "col": 3, "value": x }));
    }
    ok_cmd(&mut sp, "table.setCells", json!({ "sheet_id": "p", "edits": edits }));
    ok_cmd(
        &mut sp,
        "fit.run",
        json!({
            "sheet_id": "fit-pipe",
            "source_sheet_id": "p",
            "kind": "straight_line",
            "mv_x_columns": [3],
            "mv_y_columns": [0],
            "mv_group_columns": [1, 2],
            "parameter_contrasts": {
                "family": { "VsControl": { "control_dataset_index": 0 } },
                "adjustment": "Holm",
                "prefer_profile_ci": false
            }
        }),
    );
    let before_p = look(&sp);
    ok_cmd(&mut sp, "table.setCategoricalOrder", json!({ "sheet_id": "p", "title": "G1", "levels": ["A", "A | B"] }));
    assert_eq!(compare_all(&before_p, &look(&sp), difference), Vec::new());
}

/// F11, F21, F22, F29, F38, F41, F47 (2026-12-28 run): targeted invariants.
#[test]
fn followup_table_edit_findings_stay_on_the_same_groups() {
    // F11: multiple_row_t_tests on a 5-column table keeps its original columns when a 6th column is appended and filled.
    let mut s = worlds_groups::column_world().base;
    ok_cmd(&mut s, "stats.run", json!({ "sheet_id": "rowt", "source_sheet_id": "d", "kind": "multiple_row_t_tests" }));
    let before_rowt = look(&s);
    ok_cmd(&mut s, "table.insertColumn", json!({ "sheet_id": "d", "at_col": 5, "title": "Sixth" }));
    for r in 0..7 {
        ok_cmd(&mut s, "table.setCell", json!({ "sheet_id": "d", "row": r, "col": 5, "value": 99.0 + r as f64 }));
    }
    assert_eq!(
        s.document().result_sheet(&SheetId::new("rowt")).unwrap().analysis.selected_data_sets,
        vec![0, 1, 2, 3, 4],
        "F11: appending a column at the end must pin the original 5 columns"
    );
    assert_eq!(difference(&before_rowt["rowt"], &look(&s)["rowt"]), None, "F11: row t-test values must not change when a 6th column is filled");

    // F21: unfreezing a transformed copy before a frozen t-test built on it keeps Bravo-Delta.
    let mut s21 = worlds_groups::column_world().base;
    ok_cmd(&mut s21, "transform.run", json!({ "sheet_id": "log-c", "source_sheet_id": "d", "kind": "math", "y_transform": "log10" }));
    ok_cmd(&mut s21, "stats.run", json!({ "sheet_id": "t-log", "source_sheet_id": "log-c", "kind": "unpaired_t", "selected_data_sets": [1, 3] }));
    let before_21 = look(&s21);
    ok_cmd(&mut s21, "sheet.freeze", json!({ "sheet_id": "log-c" }));
    ok_cmd(&mut s21, "sheet.freeze", json!({ "sheet_id": "t-log" }));
    ok_cmd(&mut s21, "table.insertColumn", json!({ "sheet_id": "d", "at_col": 0, "title": "New" }));
    ok_cmd(&mut s21, "sheet.unfreeze", json!({ "sheet_id": "log-c" }));
    ok_cmd(&mut s21, "sheet.unfreeze", json!({ "sheet_id": "t-log" }));
    assert_eq!(compare_all(&before_21, &look(&s21), difference), Vec::new());

    // F22: unfreezing a transformed copy of a grouped table after sorting rows keeps Topaz as control.
    let mut s22 = worlds_groups::grouped_world().base;
    ok_cmd(&mut s22, "transform.run", json!({ "sheet_id": "log-g", "source_sheet_id": "d", "kind": "math", "y_transform": "log10" }));
    ok_cmd(
        &mut s22,
        "stats.run",
        json!({
            "sheet_id": "anova-log",
            "source_sheet_id": "log-g",
            "kind": "two_way_anova",
            "multiplicity": "dunnett",
            "control_column": 2,
            "control_factor": 0
        }),
    );
    let before_22 = look(&s22);
    ok_cmd(&mut s22, "sheet.freeze", json!({ "sheet_id": "log-g" }));
    ok_cmd(&mut s22, "table.sortRows", json!({ "sheet_id": "d", "by": "row_title", "direction": "asc" }));
    ok_cmd(&mut s22, "sheet.unfreeze", json!({ "sheet_id": "log-g" }));
    assert_eq!(compare_all(&before_22, &look(&s22), difference), Vec::new());

    // F29: select_and_transform without selection keeps ANOVA control on Bravo after insert at 0.
    let mut s29 = worlds_groups::column_world().base;
    ok_cmd(
        &mut s29,
        "transform.run",
        json!({ "sheet_id": "sel-c", "source_sheet_id": "d", "kind": "select_and_transform", "target_archetype": "column" }),
    );
    ok_cmd(
        &mut s29,
        "stats.run",
        json!({
            "sheet_id": "anova-sel",
            "source_sheet_id": "sel-c",
            "kind": "one_way_anova",
            "multiplicity": "dunnett",
            "control_column": 1
        }),
    );
    let before_29 = look(&s29);
    ok_cmd(&mut s29, "table.insertColumn", json!({ "sheet_id": "d", "at_col": 0, "title": "New" }));
    assert_eq!(compare_all(&before_29, &look(&s29), difference), Vec::new());

    // F38: blank row inserted at top of XY table does not alter OlsLinearWithX baseline.
    let mut s38 = worlds_xy_mv::xy_world().base;
    ok_cmd(
        &mut s38,
        "transform.run",
        json!({
            "sheet_id": "base-ols",
            "source_sheet_id": "d",
            "kind": "remove_baseline",
            "baseline_kind": { "OlsLinearWithX": { "first_k": 2, "last_k": 2 } },
            "operation": "Difference"
        }),
    );
    let first_val = |s: &Session| {
        let az = s.document().result_sheet(&SheetId::new("base-ols")).unwrap().analyzable_data.as_ref().unwrap();
        let TableArchetype::Xy(xy) = &az.archetype else { panic!("expected xy") };
        xy.data_sets[0].cells.iter().find_map(|row| row[0].active_number()).unwrap()
    };
    let v_before = first_val(&s38);
    ok_cmd(&mut s38, "table.insertRows", json!({ "sheet_id": "d", "at_row": 0, "count": 1 }));
    let v_after = first_val(&s38);
    assert!((v_before - v_after).abs() < 1e-12, "F38: blank row changed baseline from {v_before} to {v_after}");

    // F41: renaming a row updates VolcanoSpec::pinned_labels on downstream graphs.
    let mut s41 = worlds_groups::grouped_world().base;
    let g41_id = {
        let mut doc = s41.document().clone();
        let gs = doc.graph_sheets.first_mut().unwrap();
        let gid = gs.id.clone();
        gs.spec.volcano.pinned_labels = vec![String::from("Topaz")];
        s41 = Session::from_document(doc);
        gid
    };
    ok_cmd(&mut s41, "table.setRowTitles", json!({ "sheet_id": "d", "row": 1, "title": "Zinc" }));
    assert_eq!(s41.document().graph_sheet(&g41_id).unwrap().spec.volcano.pinned_labels, vec!["Zinc"]);

    // F47: nested ANOVA skips blank column when all columns are analysed.
    let mut s47 = Session::new();
    ok_cmd(&mut s47, "sheet.createData", json!({ "sheet_id": "n", "kind": "nested", "cols": 2, "rows": 4, "replicates": 2 }));
    ok_cmd(&mut s47, "table.setTitles", json!({ "sheet_id": "n", "titles": ["Ctrl", "Drug"] }));
    let mut nedits = Vec::new();
    for r in 0..4 {
        nedits.push(json!({ "row": r, "col": 0, "subcol": 0, "value": 10.0 + r as f64 }));
        nedits.push(json!({ "row": r, "col": 0, "subcol": 1, "value": 11.0 + r as f64 }));
        nedits.push(json!({ "row": r, "col": 1, "subcol": 0, "value": 20.0 + r as f64 }));
        nedits.push(json!({ "row": r, "col": 1, "subcol": 1, "value": 21.0 + r as f64 }));
    }
    ok_cmd(&mut s47, "table.setCells", json!({ "sheet_id": "n", "edits": nedits }));
    ok_cmd(&mut s47, "stats.run", json!({ "sheet_id": "n-res", "source_sheet_id": "n", "kind": "nested_anova" }));
    ok_cmd(&mut s47, "table.insertColumn", json!({ "sheet_id": "n", "at_col": 0, "title": "Blank" }));
    assert_eq!(s47.document().result_sheet(&SheetId::new("n-res")).unwrap().status, ResultStatus::UpToDate);
}

// ---------------------------------------------------------------------------
// New Workflow, Layout, Hook, Monte Carlo, Template, Merge & Family Guards
// ---------------------------------------------------------------------------

/// F3 & prior F20: Monte Carlo `tracked_scalars` follow column inserts on XY tables, AND MV
/// bootstrap pins `EntryOrder` / maps tracked groups by name so `"Drug"` never contaminates
/// `"Vehicle"`'s simulated distribution when row order flips or a draw drops `"Vehicle"`.
#[test]
fn f3_and_f20_monte_carlo_tracks_named_groups_across_edits_and_mv_bootstrap() {
    // 1. Prior F20: XY Monte Carlo tracked_scalars[0].data_set_index remaps on insertColumn(0).
    let mut sx = standalone_and_monte_carlo_world();
    let mc_mean_before = rs(&sx, "mc").scalars.iter().find(|e| e.key.contains("Mean")).map(|e| e.value).unwrap();
    ok_cmd(&mut sx, "table.insertColumn", json!({ "sheet_id": "d", "at_col": 0, "title": "Lead" }));
    let fill_lead: Vec<Value> = (0..8).map(|r| json!({ "row": r, "col": 0, "value": 50.0 * (r + 1) as f64 })).collect();
    ok_cmd(&mut sx, "table.setCells", json!({ "sheet_id": "d", "edits": fill_lead }));
    match &rs(&sx, "mc").analysis.kind {
        AnalysisKind::MonteCarloSimulation(spec) => {
            assert_eq!(spec.tracked_scalars[0].data_set_index, Some(2), "F20: tracked Bravo slope must shift 1 -> 2");
        }
        other => panic!("expected MonteCarloSimulation, got {other:?}"),
    }
    let mc_mean_after = rs(&sx, "mc").scalars.iter().find(|e| e.key.contains("Mean")).map(|e| e.value).unwrap();
    assert!(close(mc_mean_before, mc_mean_after), "F20: MC Bravo slope mean changed {mc_mean_before} -> {mc_mean_after}");

    // 2. F3: MV bootstrap in EntryOrder ("Vehicle" slope ~0.5, "Drug" slope ~10.0) must never
    // mix "Drug" into "Vehicle"'s tracked slope distribution across bootstrap draws.
    let mut sm = table("multiple_variables", &["X", "Y", "Group"], 16, 1);
    let mut edits = Vec::new();
    for r in 0..8 {
        let x = (r + 1) as f64;
        edits.push(json!({ "row": r, "col": 0, "value": x }));
        edits.push(json!({ "row": r, "col": 1, "value": 1.0 + 0.5 * x + (r % 2) as f64 * 0.05 }));
        edits.push(json!({ "row": r, "col": 2, "value": "Vehicle" }));
    }
    for r in 8..16 {
        let x = (r - 7) as f64;
        edits.push(json!({ "row": r, "col": 0, "value": x }));
        edits.push(json!({ "row": r, "col": 1, "value": 1.0 + 10.0 * x + (r % 3) as f64 * 0.05 }));
        edits.push(json!({ "row": r, "col": 2, "value": "Drug" }));
    }
    ok_cmd(&mut sm, "table.setCells", json!({ "sheet_id": "d", "edits": edits }));
    ok_cmd(
        &mut sm,
        "fit.run",
        json!({ "sheet_id": "fit-mv", "source_sheet_id": "d", "kind": "straight_line", "mv_x_columns": [0], "mv_y_column": 1, "mv_group_columns": [2] }),
    );
    ok_cmd(
        &mut sm,
        "stats.run",
        json!({
            "sheet_id": "mc-mv",
            "source_sheet_id": "d",
            "kind": "monte_carlo",
            "seed": 123,
            "iterations": 40,
            "downstream_result_sheet_id": "fit-mv",
            "tracked_scalars": [{ "label": "Vehicle slope", "parameter_key": "Slope", "data_set_index": 0 }]
        }),
    );
    let mean_slope = rs(&sm, "mc-mv").scalars.iter().find(|e| e.key.contains("Mean")).map(|e| e.value).unwrap();
    assert!((mean_slope - 0.5).abs() < 0.35, "F3: MV bootstrap EntryOrder flipped groups and contaminated Vehicle slope (~0.5) to {mean_slope}");
}

/// F8: Multi-sheet and result-primary graphs must remap each `ComparisonBracket` and
/// `ModelEquation` according to its `result_sheet_id`'s `source_sheet_id` — never skipping
/// non-primary sources or cross-corrupting unrelated results.
#[test]
fn f8_cross_sheet_and_result_primary_brackets_and_equations_remap_by_result_source() {
    let mut s = Session::new();
    for (sid, bias) in [("data-a", 10.0), ("data-b", 40.0)] {
        ok_cmd(&mut s, "sheet.createData", json!({ "sheet_id": sid, "kind": "xy", "cols": 3, "rows": 7 }));
        ok_cmd(&mut s, "table.setGroupTitles", json!({ "sheet_id": sid, "titles": ["Alfa", "Bravo", "Carla"] }));
        ok_cmd(&mut s, "table.setXCells", json!({ "sheet_id": sid, "start_row": 0, "values": [1, 2, 3, 4, 5, 6, 7] }));
        let edits: Vec<Value> = (0..7)
            .flat_map(|r| (0..3).map(move |c| json!({ "row": r, "col": c, "value": bias + (c + 1) as f64 * (r + 1) as f64 + value(r, c, 0) * 0.1 })))
            .collect();
        ok_cmd(&mut s, "table.setCells", json!({ "sheet_id": sid, "edits": edits }));
    }
    ok_cmd(&mut s, "fit.run", json!({ "sheet_id": "fit-b", "source_sheet_id": "data-b", "kind": "straight_line" }));
    ok_cmd(&mut s, "stats.run", json!({ "sheet_id": "anc-b", "source_sheet_id": "data-b", "kind": "ancova", "multiplicity": "tukey" }));
    ok_cmd(&mut s, "graph.create", json!({ "sheet_id": "g-multi", "data_sheet_id": "data-a", "kind": "xy" }));

    // Attach ModelEquation and ComparisonBracket referencing data-b's results onto data-a-primary graph.
    let pair = rs(&s, "anc-b").pairwise_comparisons[0].clone();
    {
        let mut doc = s.document().clone();
        let gs = doc.graph_sheet_mut(&SheetId::new("g-multi")).unwrap();
        gs.spec.annotations.push(GraphAnnotation::ModelEquation {
            result_sheet_id: SheetId::new("fit-b"),
            data_set_index: 1,
            mode: EquationDisplayMode::Substituted,
            bounds_pt: RectPt::new(10.0, 10.0, 120.0, 24.0),
            font_size_pt: 9.0,
            bordered: false,
        });
        gs.spec.comparisons.push(PairwiseBracketSpec {
            result_sheet_id: SheetId::new("anc-b"),
            group_a: pair.group_a,
            group_b: pair.group_b,
            style: BracketStyle::Square,
            label_mode: BracketLabelMode::NumericPOrQ,
            hide_if_non_significant: false,
            stroke_width_pt: 0.75,
            font_size_pt: 8.0,
            bracket_step_pt: None,
            cells: None,
        });
        s = Session::from_document(doc);
    }
    let eq_idx = |s: &Session| {
        s.document()
            .graph_sheet(&SheetId::new("g-multi"))
            .unwrap()
            .spec
            .annotations
            .iter()
            .find_map(|a| match a {
                GraphAnnotation::ModelEquation { result_sheet_id, data_set_index, .. } if result_sheet_id.as_str() == "fit-b" => {
                    Some(*data_set_index)
                }
                _ => None,
            })
            .unwrap()
    };
    let br_groups = |s: &Session| {
        let b = &s.document().graph_sheet(&SheetId::new("g-multi")).unwrap().spec.comparisons[0];
        (b.group_a, b.group_b)
    };

    // 1. Insert col 0 on data-b -> MUST shift fit-b ModelEquation 1 -> 2 and anc-b bracket +1!
    ok_cmd(&mut s, "table.insertColumn", json!({ "sheet_id": "data-b", "at_col": 0, "title": "LeadB" }));
    assert_eq!(eq_idx(&s), 2, "F8: insertColumn(0) on data-b must remap ModelEquation for fit-b on data-a-primary graph");
    assert_eq!(br_groups(&s), (pair.group_a + 1, pair.group_b + 1), "F8: insertColumn(0) on data-b must remap ComparisonBracket for anc-b");

    // 2. Insert col 0 on data-a -> MUST NOT spuriously shift fit-b ModelEquation or anc-b bracket!
    ok_cmd(&mut s, "table.insertColumn", json!({ "sheet_id": "data-a", "at_col": 0, "title": "LeadA" }));
    assert_eq!(eq_idx(&s), 2, "F8: insertColumn(0) on unrelated data-a must NOT shift fit-b ModelEquation");
    assert_eq!(br_groups(&s), (pair.group_a + 1, pair.group_b + 1), "F8: insertColumn(0) on unrelated data-a must NOT shift anc-b bracket");
}

/// F9: `LayoutItem::LiveTable` (`selected_rows` / `selected_cols`) and
/// `GraphAnnotation::EmbeddedResultTable` (`selected_cols` & partial row survival) must remap
/// across table edits and result recalculations.
#[test]
fn f9_layout_live_table_and_embedded_result_table_remap_rows_and_cols() {
    let mut s = table("column", &["Alfa", "Bravo", "Carla", "Delta"], 6, 1);
    ok_cmd(&mut s, "table.setRowTitles", json!({ "sheet_id": "d", "titles": ["R0", "R1", "R2", "R3", "R4", "R5"] }));
    fill(&mut s, 6, 4, 1, |r, c, _| json!(value(r, [2, 0, 4, 1][c], 0)));
    ok_cmd(&mut s, "stats.run", json!({ "sheet_id": "desc", "source_sheet_id": "d", "kind": "descriptive_stats" }));
    ok_cmd(&mut s, "stats.run", json!({ "sheet_id": "tukey", "source_sheet_id": "d", "kind": "one_way_anova", "multiplicity": "tukey" }));
    ok_cmd(&mut s, "graph.create", json!({ "sheet_id": "g", "data_sheet_id": "d", "kind": "column" }));
    ok_cmd(&mut s, "layout.create", json!({ "sheet_id": "lay", "title": "Fig 1" }));

    // Paste DataSheet subset (row 1, col 1 = Bravo) onto LayoutSheet.
    ok_cmd(
        &mut s,
        "edit.pasteResultTable",
        json!({ "source_sheet_id": "d", "target_sheet_id": "lay", "panel_id": "lt-data", "selected_rows": [1], "selected_cols": [1] }),
    );
    // Paste DescriptiveStats ResultSheet subset (col 1 = Bravo) onto LayoutSheet AND GraphSheet.
    let desc_tab = rs(&s, "desc").tabs[0].id.clone();
    let bravo_col_in_desc = rs(&s, "desc").tabs[0].column_headers.iter().position(|h| h == "Bravo").unwrap();
    ok_cmd(
        &mut s,
        "edit.pasteResultTable",
        json!({ "source_sheet_id": "desc", "tab_id": desc_tab, "target_sheet_id": "lay", "panel_id": "lt-res", "selected_cols": [bravo_col_in_desc] }),
    );
    ok_cmd(
        &mut s,
        "edit.pasteResultTable",
        json!({ "source_sheet_id": "desc", "tab_id": desc_tab, "target_sheet_id": "g", "selected_cols": [bravo_col_in_desc] }),
    );
    // Paste Tukey multiple-comparisons tab onto GraphSheet selecting two comparison rows:
    // one involving Alfa (which we will later exclude) and one between Bravo & Carla (which survives).
    let mc_tab = rs(&s, "tukey").tabs.iter().find(|t| t.row_labels.iter().any(|l| l.contains("Bravo") && l.contains("Carla"))).unwrap();
    let mc_tab_id = mc_tab.id.clone();
    let alfa_row = mc_tab.row_labels.iter().position(|l| l.contains("Alfa")).unwrap();
    let survive_row = mc_tab.row_labels.iter().position(|l| l.contains("Bravo") && l.contains("Carla")).unwrap();
    let survive_label = mc_tab.row_labels[survive_row].clone();
    ok_cmd(
        &mut s,
        "edit.pasteResultTable",
        json!({ "source_sheet_id": "tukey", "tab_id": mc_tab_id, "target_sheet_id": "g", "selected_rows": [alfa_row, survive_row] }),
    );

    // 1. Insert col 0 (`Lead`) & row 0 -> Layout LiveTable and Graph EmbeddedResultTable must remap!
    ok_cmd(&mut s, "table.insertColumn", json!({ "sheet_id": "d", "at_col": 0, "title": "Lead" }));
    ok_cmd(&mut s, "table.insertRows", json!({ "sheet_id": "d", "at_row": 0, "count": 1 }));

    let lay = s.document().layout_sheet(&SheetId::new("lay")).unwrap();
    let lt_data = lay.spec.items.iter().find(|i| i.id() == "lt-data").unwrap();
    let LayoutItem::LiveTable { selected_rows, selected_cols, .. } = lt_data else { panic!("expected LiveTable") };
    assert_eq!(selected_rows.as_deref(), Some(&[2][..]), "F9: LayoutItem::LiveTable(DataSheet) selected_rows must shift 1 -> 2");
    assert_eq!(selected_cols.as_deref(), Some(&[2][..]), "F9: LayoutItem::LiveTable(DataSheet) selected_cols must shift 1 -> 2");

    let bravo_col_after = rs(&s, "desc").tabs[0].column_headers.iter().position(|h| h == "Bravo").unwrap();
    let lt_res = lay.spec.items.iter().find(|i| i.id() == "lt-res").unwrap();
    let LayoutItem::LiveTable { selected_cols: res_cols, .. } = lt_res else { panic!("expected LiveTable") };
    assert_eq!(res_cols.as_deref(), Some(&[bravo_col_after][..]), "F9: LayoutItem::LiveTable(ResultSheet) selected_cols must track `Bravo` header");

    let g_desc_cols = s
        .document()
        .graph_sheet(&SheetId::new("g"))
        .unwrap()
        .spec
        .annotations
        .iter()
        .find_map(|a| match a {
            GraphAnnotation::EmbeddedResultTable { result_sheet_id, selected_cols, .. } if result_sheet_id.as_str() == "desc" => {
                selected_cols.clone()
            }
            _ => None,
        })
        .unwrap();
    assert_eq!(g_desc_cols, vec![bravo_col_after], "F9: GraphAnnotation::EmbeddedResultTable selected_cols must track `Bravo`");

    // 2. Exclude all cells of `Alfa` (now col 1) so `alfa_row` disappears while `survive_label` survives!
    let alfa_cells: Vec<Value> = (0..7).map(|r| json!({ "row": r, "col": 1 })).collect();
    ok_cmd(&mut s, "table.excludeCells", json!({ "sheet_id": "d", "cells": alfa_cells, "excluded": true }));
    let mc_tab_after = rs(&s, "tukey").tabs.iter().find(|t| t.id == mc_tab_id).unwrap();
    let expected_survive_idx = mc_tab_after.row_labels.iter().position(|l| l == &survive_label).unwrap();
    let g_tukey_rows = s
        .document()
        .graph_sheet(&SheetId::new("g"))
        .unwrap()
        .spec
        .annotations
        .iter()
        .find_map(|a| match a {
            GraphAnnotation::EmbeddedResultTable { result_sheet_id, selected_rows, .. } if result_sheet_id.as_str() == "tukey" => {
                selected_rows.clone()
            }
            _ => None,
        })
        .unwrap();
    assert_eq!(
        g_tukey_rows,
        vec![expected_survive_idx],
        "F9: EmbeddedResultTable selected_rows must keep surviving `{survive_label}` at index {expected_survive_idx} instead of aborting"
    );
}

/// F10: `LayoutSpec::row_labels`, `col_labels`, and `shared_legend.title` expand `{{result:...}}`
/// hooks at render time and must be included in `inline_hooks()` and renumbered on table edits.
#[test]
fn f10_layout_spec_grid_labels_and_shared_legend_title_hooks_remap_across_edits() {
    let mut s = table("column", &["Alfa", "Bravo", "Carla"], 6, 1);
    fill(&mut s, 6, 3, 1, |r, c, _| json!(value(r, [2, 0, 4][c], 0)));
    ok_cmd(&mut s, "stats.run", json!({ "sheet_id": "desc", "source_sheet_id": "d", "kind": "descriptive_stats" }));
    ok_cmd(&mut s, "layout.create", json!({ "sheet_id": "lay", "title": "Fig 1" }));
    {
        let mut doc = s.document().clone();
        let lay = doc.layout_sheet_mut(&SheetId::new("lay")).unwrap();
        lay.spec.row_labels = vec![String::from("R {{result:desc:1:Mean}}")];
        lay.spec.col_labels = vec![String::from("C {{result:desc:1:Mean}}")];
        lay.spec.shared_legend.title = Some(String::from("L {{result:desc:1:Mean}}"));
        s = Session::from_document(doc);
    }
    assert_eq!(
        s.document().layout_sheet(&SheetId::new("lay")).unwrap().spec.inline_hooks().len(),
        3,
        "F10: LayoutSpec::inline_hooks must collect row_labels, col_labels, and shared_legend.title hooks"
    );

    ok_cmd(&mut s, "table.insertColumn", json!({ "sheet_id": "d", "at_col": 0, "title": "Lead" }));
    let lay = s.document().layout_sheet(&SheetId::new("lay")).unwrap();
    assert_eq!(lay.spec.row_labels[0], "R {{result:desc:2:Mean}}", "F10: row_labels hook must shift 1 -> 2");
    assert_eq!(lay.spec.col_labels[0], "C {{result:desc:2:Mean}}", "F10: col_labels hook must shift 1 -> 2");
    assert_eq!(lay.spec.shared_legend.title.as_deref(), Some("L {{result:desc:2:Mean}}"), "F10: shared_legend.title hook must shift 1 -> 2");
}

/// F11: Unindexed result scalar hooks (`{{result:r1:Mean}}`, `HookSource::ResultScalar { data_set_index: None }`)
/// must stay on the original column 0 (`Ctrl`) rather than silently rebinding to a newly inserted col 0.
#[test]
fn f11_unindexed_result_scalar_hooks_stay_on_original_group_after_col_zero_insert() {
    let mut s = table("column", &["Ctrl", "Drug"], 6, 1);
    fill(&mut s, 6, 2, 1, |r, c, _| json!(if c == 0 { 10.0 + r as f64 } else { 40.0 + r as f64 }));
    ok_cmd(&mut s, "stats.run", json!({ "sheet_id": "r1", "source_sheet_id": "d", "kind": "descriptive_stats" }));
    ok_cmd(&mut s, "graph.create", json!({ "sheet_id": "g", "data_sheet_id": "d", "kind": "column" }));
    quote(&mut s, "g", "Baseline={{result:r1:Mean}}");

    let svg_before = ok_cmd(&mut s, "graph.exportSvg", json!({ "sheet_id": "g" })).payload["svg"].as_str().unwrap().to_owned();
    assert!(svg_before.contains("12.5"), "expected Ctrl mean 12.5 in SVG before insert");

    ok_cmd(&mut s, "table.insertColumn", json!({ "sheet_id": "d", "at_col": 0, "title": "Inserted" }));
    let fill_ins: Vec<Value> = (0..6).map(|r| json!({ "row": r, "col": 0, "value": 900.0 + r as f64 })).collect();
    ok_cmd(&mut s, "table.setCells", json!({ "sheet_id": "d", "edits": fill_ins }));

    let svg_after = ok_cmd(&mut s, "graph.exportSvg", json!({ "sheet_id": "g" })).payload["svg"].as_str().unwrap().to_owned();
    assert!(
        svg_after.contains("12.5") && !svg_after.contains("902.5"),
        "F11: unindexed {{{{result:r1:Mean}}}} must keep quoting Ctrl (12.5) instead of silently rebinding to Inserted (902.5)"
    );
}

/// F13: `sheet.applyPipeline` must renumber `{{result:...}}` quotes when columns permute, remap
/// Grouped row-title orderings, and remap graphs plotted on intermediate transform sheets.
#[test]
fn f13_apply_pipeline_remaps_result_quotes_grouped_rows_and_derived_transform_graphs() {
    // (a) Column permutation renumbers {{result:desc:0:Mean}} and derived-transform graph series.
    let mut s = Session::new();
    ok_cmd(&mut s, "table.importCsv", json!({ "sheet_id": "d1", "archetype": "column", "csv": "Alfa,Bravo\n10,50\n12,52\n14,54\n16,56\n" }));
    ok_cmd(&mut s, "stats.run", json!({ "sheet_id": "desc", "source_sheet_id": "d1", "kind": "descriptive_stats" }));
    ok_cmd(&mut s, "transform.run", json!({ "sheet_id": "log", "source_sheet_id": "d1", "kind": "math", "y_transform": "log10" }));
    ok_cmd(&mut s, "graph.create", json!({ "sheet_id": "g1", "data_sheet_id": "d1", "kind": "column" }));
    quote(&mut s, "g1", "Alfa mean {{result:desc:0:Mean}}");
    ok_cmd(&mut s, "graph.create", json!({ "sheet_id": "g-log", "data_sheet_id": "log", "kind": "column" }));

    ok_cmd(&mut s, "table.importCsv", json!({ "sheet_id": "d2", "archetype": "column", "csv": "Bravo,Alfa\n50,10\n52,12\n54,14\n56,16\n" }));
    let out = ok_cmd(&mut s, "sheet.applyPipeline", json!({ "donor_sheet_id": "d1", "sheet_id": "d2" }));
    let g_ids: Vec<String> = out.payload["graph_sheet_ids"].as_array().unwrap().iter().map(|v| v.as_str().unwrap().to_owned()).collect();
    let cloned_g1 = g_ids
        .iter()
        .find(|id| !s.document().graph_sheet(&SheetId::new(id)).unwrap().spec.inline_hooks().is_empty())
        .expect("cloned graph with result hook");
    let hook = s.document().graph_sheet(&SheetId::new(cloned_g1)).unwrap().spec.inline_hooks().into_iter().next().unwrap();
    let quoted = quoted_value(s.document(), &hook).expect("quoted value on cloned graph");
    assert!(close(quoted, 13.0), "F13(a): applyPipeline must renumber {{{{result:...}}}} to Alfa's mean (13.0), got {quoted} via {hook:?}");

    // (b) Grouped applyPipeline with swapped row titles keeps Dunnett control on `Ctrl`.
    let mut sg = Session::new();
    ok_cmd(
        &mut sg,
        "table.importCsv",
        json!({
            "sheet_id": "gd1",
            "archetype": "grouped",
            "replicates": 2,
            "has_row_titles": true,
            "csv": "Row,Alfa,Alfa,Bravo,Bravo\nCtrl,10,12,20,22\nTreated,30,32,40,42\n"
        }),
    );
    ok_cmd(
        &mut sg,
        "stats.run",
        json!({ "sheet_id": "tw", "source_sheet_id": "gd1", "kind": "two_way_anova", "control_factor": 0, "multiplicity": "bonferroni", "control_column": 0 }),
    );
    ok_cmd(
        &mut sg,
        "table.importCsv",
        json!({
            "sheet_id": "gd2",
            "archetype": "grouped",
            "replicates": 2,
            "has_row_titles": true,
            "csv": "Row,Alfa,Alfa,Bravo,Bravo\nTreated,30,32,40,42\nCtrl,10,12,20,22\n"
        }),
    );
    let out_g = ok_cmd(&mut sg, "sheet.applyPipeline", json!({ "donor_sheet_id": "gd1", "sheet_id": "gd2" }));
    let res_id = out_g.payload["result_sheet_ids"][0].as_str().unwrap();
    assert!(
        rs(&sg, res_id).pairwise_comparisons.iter().all(|c| c.label_b.contains("Ctrl")),
        "F13(b): applyPipeline on Grouped table with swapped rows must keep `Ctrl` as control, got {:?}",
        rs(&sg, res_id).pairwise_comparisons
    );
}

/// F20: `sheet.duplicateFamily` preserves named controls, brackets, quotes, and root
/// `floating_notes`, and emits an explicit warning when stripping incoming `linked_regions`.
#[test]
fn f20_duplicate_family_preserves_groups_floating_notes_and_warns_on_detached_links() {
    let mut s = Session::new();
    ok_cmd(&mut s, "sheet.createData", json!({ "sheet_id": "src", "kind": "column", "cols": 3, "rows": 5 }));
    ok_cmd(&mut s, "table.setGroupTitles", json!({ "sheet_id": "src", "titles": ["Alfa", "Bravo", "Carla"] }));
    let edits: Vec<Value> = (0..5).flat_map(|r| (0..3).map(move |c| json!({ "row": r, "col": c, "value": value(r, [2, 0, 4][c], 0) }))).collect();
    ok_cmd(&mut s, "table.setCells", json!({ "sheet_id": "src", "edits": edits }));
    ok_cmd(&mut s, "sheet.createData", json!({ "sheet_id": "d", "kind": "column", "cols": 3, "rows": 5 }));
    ok_cmd(&mut s, "table.setGroupTitles", json!({ "sheet_id": "d", "titles": ["Alfa", "Bravo", "Carla"] }));
    ok_cmd(&mut s, "table.pasteLink", json!({ "target_sheet_id": "d", "source_sheet_id": "src" }));
    ok_cmd(&mut s, "sheet.addFloatingNote", json!({ "sheet_id": "d", "note_id": "n1", "body_markdown": "Keep note" }));
    ok_cmd(
        &mut s,
        "stats.run",
        json!({ "sheet_id": "anova", "source_sheet_id": "d", "kind": "one_way_anova", "multiplicity": "bonferroni", "control_column": 1 }),
    );
    graph(&mut s, "g", "column", Some(("anova", 0)));

    let dup_out = ok_cmd(&mut s, "sheet.duplicateFamily", json!({ "sheet_id": "d" }));
    let new_data_id = dup_out.payload["sheet_id"].as_str().unwrap().to_owned();
    assert!(!ds(&s, &new_data_id).floating_notes.is_empty(), "F20: sheet.duplicateFamily must preserve root DataSheet floating_notes");
    assert!(!dup_out.warnings.is_empty(), "F20: sheet.duplicateFamily stripping incoming linked_regions must emit an explicit warning");

    // Editing the duplicated data table keeps its cloned ANOVA control on `Bravo`.
    let cloned_res_id = s
        .document()
        .result_sheets
        .iter()
        .find(|r| r.analysis.source_sheet_id.as_ref().map(SheetId::as_str) == Some(new_data_id.as_str()))
        .expect("cloned result")
        .id
        .clone();
    ok_cmd(&mut s, "table.insertColumn", json!({ "sheet_id": new_data_id, "at_col": 0, "title": "Lead" }));
    assert!(
        rs(&s, cloned_res_id.as_str()).pairwise_comparisons.iter().all(|c| c.label_b == "Bravo"),
        "duplicated family control must stay on Bravo across post-duplicate edits"
    );
}

/// F22 (templates): `project.saveTemplate` / `project.instantiateTemplate` must clear stale
/// `graph.spec.point_overrides` on emptied template tables and preserve named controls/brackets
/// when refilled and edited.
#[test]
fn f22_templates_clear_stale_point_overrides_and_keep_groups_after_refill() {
    let mut s = worlds_groups::column_world().base;
    ok_cmd(
        &mut s,
        "graph.formatSelectedPoints",
        json!({ "sheet_id": "g-control", "overrides": [{ "series_index": 1, "point_index": 0, "hidden": true }] }),
    );
    assert!(!s.document().graph_sheet(&SheetId::new("g-control")).unwrap().spec.point_overrides.is_empty());

    let tpl_b64 = ok_cmd(&mut s, "project.saveTemplate", json!({ "return_bytes": true })).payload["bytes_base64"].as_str().unwrap().to_owned();
    let mut inst = Session::new();
    ok_cmd(&mut inst, "project.instantiateTemplate", json!({ "bytes_base64": tpl_b64, "title": "Run 2" }));
    assert!(
        inst.document().graph_sheet(&SheetId::new("g-control")).unwrap().spec.point_overrides.is_empty(),
        "F22: instantiating a template must clear stale point_overrides on emptied tables"
    );

    // Refill data and insert a leading column -> Bravo stays control!
    fill(&mut inst, 7, 5, 1, |r, c, k| json!(value(r, [2, 0, 4, 1, 3][c], k)));
    assert_eq!(rs(&inst, "control").status, ResultStatus::UpToDate);
    let before = look(&inst);
    ok_cmd(&mut inst, "table.insertColumn", json!({ "sheet_id": "d", "at_col": 0, "title": "New" }));
    assert_eq!(difference(&before["control"], &look(&inst)["control"]), None);
    assert_eq!(difference(&before["g-control"], &look(&inst)["g-control"]), None);
}

/// F22 (merge): `project.merge` into a non-empty host with colliding sheet IDs must keep merged
/// group controls, result hooks, and `axis_link_groups` intact across post-merge table edits.
#[test]
fn f22_project_merge_with_id_collisions_preserves_groups_hooks_and_axis_link_groups() {
    let dir = TempDir::new("te-merge-collisions");
    let build = || {
        let mut s = table("column", &["Alfa", "Bravo", "Carla"], 6, 1);
        fill(&mut s, 6, 3, 1, |r, c, _| json!(value(r, [2, 0, 4][c], 0)));
        ok_cmd(
            &mut s,
            "stats.run",
            json!({ "sheet_id": "anova", "source_sheet_id": "d", "kind": "one_way_anova", "multiplicity": "bonferroni", "control_column": 1 }),
        );
        ok_cmd(&mut s, "stats.run", json!({ "sheet_id": "desc", "source_sheet_id": "d", "kind": "descriptive_stats" }));
        graph(&mut s, "g1", "column", Some(("anova", 0)));
        quote(&mut s, "g1", "Bravo mean {{result:desc:1:Mean}}");
        graph(&mut s, "g2", "column", None);
        ok_cmd(&mut s, "graph.linkAxes", json!({ "axis": "y", "sheet_ids": ["g1", "g2"], "name": "LinkedY" }));
        s
    };

    let imp = build();
    let path = dir.child("imp.curvebook");
    curvebook_format::save_project_file(&path, imp.document()).unwrap();

    // Host already has identical IDs `d`, `anova`, `desc`, `g1`, `g2`!
    let mut host = build();
    let host_groups_before = host.document().axis_link_groups.len();
    ok_cmd(&mut host, "project.merge", json!({ "path": path.to_string_lossy() }));

    assert_eq!(host.document().data_sheets.len(), 2, "merged project must create a second collision-free data sheet");
    assert_eq!(
        host.document().axis_link_groups.len(),
        host_groups_before + 1,
        "F22: project.merge must preserve imported axis_link_groups with remapped graph IDs"
    );

    let merged_data_id = host.document().data_sheets[1].id.clone();
    let merged_anova_id = host
        .document()
        .result_sheets
        .iter()
        .find(|r| r.analysis.source_sheet_id.as_ref() == Some(&merged_data_id) && matches!(r.analysis.kind, AnalysisKind::OneWayAnova(_)))
        .unwrap()
        .id
        .clone();
    ok_cmd(&mut host, "table.insertColumn", json!({ "sheet_id": merged_data_id.as_str(), "at_col": 0, "title": "Lead" }));
    assert!(
        rs(&host, merged_anova_id.as_str()).pairwise_comparisons.iter().all(|c| c.label_b == "Bravo"),
        "merged ANOVA must keep Bravo as control after post-merge column insert"
    );
}

/// Unguarded Scope B regression invariants (`F16`, `F30`, `F32`, `F37`) permanently locked in the
/// `table-edits` guard.
#[test]
fn scope_b_transpose_extract_result_graph_and_live_link_invariants() {
    // 1. F16: ANOVA on Transpose copy keeps `Topaz` as control after sorting source rows.
    let mut s16 = table("column", &["Alfa", "Bravo", "Carla"], 3, 1);
    ok_cmd(&mut s16, "table.setRowTitles", json!({ "sheet_id": "d", "titles": ["Quartz", "Topaz", "Beryl"] }));
    fill(&mut s16, 3, 3, 1, |r, c, _| json!(value(r, [2, 0, 1][c], 0)));
    ok_cmd(&mut s16, "transform.run", json!({ "sheet_id": "tr", "source_sheet_id": "d", "kind": "transpose" }));
    ok_cmd(
        &mut s16,
        "stats.run",
        json!({ "sheet_id": "tr-anova", "source_sheet_id": "tr", "kind": "one_way_anova", "multiplicity": "bonferroni", "control_column": 1 }),
    );
    assert!(rs(&s16, "tr-anova").pairwise_comparisons.iter().all(|c| c.label_b == "Topaz"));
    ok_cmd(&mut s16, "table.sortRows", json!({ "sheet_id": "d", "by": "row_title", "direction": "asc" }));
    assert!(
        rs(&s16, "tr-anova").pairwise_comparisons.iter().all(|c| c.label_b == "Topaz"),
        "F16: sorting source rows must keep Transpose ANOVA control on `Topaz`, got {:?}",
        rs(&s16, "tr-anova").pairwise_comparisons
    );

    // 2. F30: sheet.extractResultTab keeps downstream analysis on `Bravo` after source insertColumn(0).
    let mut s30 = table("column", &["Alfa", "Bravo", "Carla"], 6, 1);
    fill(&mut s30, 6, 3, 1, |r, c, _| json!(value(r, [2, 0, 4][c], 0)));
    ok_cmd(&mut s30, "stats.run", json!({ "sheet_id": "desc", "source_sheet_id": "d", "kind": "descriptive_stats" }));
    ok_cmd(&mut s30, "sheet.extractResultTab", json!({ "result_sheet_id": "desc", "sheet_id": "ext", "archetype": "column" }));
    let bravo_idx = (0..ds(&s30, "ext").archetype.column_count())
        .find(|&c| ds(&s30, "ext").archetype.column_title(c) == Some("Bravo"))
        .expect("Bravo col in extracted sheet");
    ok_cmd(
        &mut s30,
        "stats.run",
        json!({ "sheet_id": "ext-desc", "source_sheet_id": "ext", "kind": "descriptive_stats", "selected_data_sets": [bravo_idx] }),
    );
    let mean_before = rs(&s30, "ext-desc").lookup_scalar("Mean", Some(bravo_idx)).unwrap();
    ok_cmd(&mut s30, "table.insertColumn", json!({ "sheet_id": "d", "at_col": 0, "title": "Lead" }));
    let fill_lead: Vec<Value> = (0..6).map(|r| json!({ "row": r, "col": 0, "value": 900.0 + r as f64 })).collect();
    ok_cmd(&mut s30, "table.setCells", json!({ "sheet_id": "d", "edits": fill_lead }));
    let bravo_idx_after = rs(&s30, "ext-desc").analysis.selected_data_sets[0];
    let mean_after = rs(&s30, "ext-desc").lookup_scalar("Mean", Some(bravo_idx_after)).unwrap();
    assert!(close(mean_before, mean_after), "F30: extracted result tab analysis shifted from {mean_before} to {mean_after}");

    // 3. F32: sorting a source table with a partial-row outbound live link emits an explicit warning.
    let mut s32 = table("grouped", &["Alfa", "Bravo"], 4, 1);
    ok_cmd(&mut s32, "table.setRowTitles", json!({ "sheet_id": "d", "titles": ["Quartz", "Topaz", "Beryl", "Mica"] }));
    fill(&mut s32, 4, 2, 1, |r, c, _| json!(value(r, c, 0)));
    ok_cmd(&mut s32, "sheet.createData", json!({ "sheet_id": "part", "kind": "grouped", "cols": 2, "rows": 2 }));
    ok_cmd(
        &mut s32,
        "table.pasteLink",
        json!({
            "target_sheet_id": "part",
            "source_sheet_id": "d",
            "source_range": { "start": { "row": 0, "col": 0, "subcol": 0 }, "end": { "row": 1, "col": 1, "subcol": 0 } }
        }),
    );
    let sort_out = ok_cmd(&mut s32, "table.sortRows", json!({ "sheet_id": "d", "by": "row_title", "direction": "asc" }));
    assert!(!sort_out.warnings.is_empty(), "F32: sorting source of partial-row outbound live link must emit an explicit warning");

    // 4. F37: graph plotted from Kaplan-Meier result keeps custom legend label on `Bravo` after insertColumn(0).
    let mut s37 = worlds_xy_mv::survival_world().base;
    ok_cmd(&mut s37, "graph.create", json!({ "sheet_id": "g-km", "data_sheet_id": "km", "kind": "survival" }));
    {
        let mut doc = s37.document().clone();
        let gs = doc.graph_sheet_mut(&SheetId::new("g-km")).unwrap();
        if let Some(series) = gs.spec.series.get_mut(1) {
            series.legend_label = Some(String::from("MY BRAVO"));
        }
        s37 = Session::from_document(doc);
    }
    ok_cmd(&mut s37, "table.insertColumn", json!({ "sheet_id": "d", "at_col": 0, "title": "Lead" }));
    let bravo_series = s37
        .document()
        .graph_sheet(&SheetId::new("g-km"))
        .unwrap()
        .spec
        .series
        .iter()
        .find(|ser| ser.legend_label.as_deref() == Some("MY BRAVO"))
        .expect("MY BRAVO label override must survive insertColumn(0)");
    assert_eq!(bravo_series.data_set_index, 2, "F37: custom legend label on result-sheet graph must shift from 1 to 2");
}

/// Prior F26 (still live on `a1371c443`!): pivoted `SelectAndTransform` (MV -> Grouped)
/// `preselected_pairs` must stay on the same named cells when the row-factor variable's levels
/// are reordered via `table.setCategoricalOrder`.
#[test]
fn f26_pivoted_grouped_preselected_pairs_stay_on_named_cells_on_row_level_reorder() {
    let mut s26 = worlds_xy_mv::variables_world().base;
    ok_cmd(
        &mut s26,
        "transform.run",
        json!({
            "sheet_id": "piv",
            "source_sheet_id": "d",
            "kind": "select_and_transform",
            "target_archetype": "Grouped",
            "roles": { "row_factor": "Site", "column_factor": "Dose", "response": "Response" }
        }),
    );
    ok_cmd(
        &mut s26,
        "stats.run",
        json!({
            "sheet_id": "piv-2w",
            "source_sheet_id": "piv",
            "kind": "two_way_anova",
            "multiplicity": "bonferroni",
            "comparison_family_mode": "preselected_pairs",
            "preselected_pairs": [[0, 5]]
        }),
    );
    let before_26 = result_facts(s26.document(), rs(&s26, "piv-2w"));
    ok_cmd(&mut s26, "table.setCategoricalOrder", json!({ "sheet_id": "d", "title": "Site", "levels": ["South", "North"] }));
    assert_eq!(difference(&before_26, &result_facts(s26.document(), rs(&s26, "piv-2w"))), None, "F26: pivoted Grouped preselected_pairs shifted");
}

/// F25/12e (Decision #1): XY `NonlinearRegression` with `PerDatasetConstant` prints the actual
/// dataset column title (`"Vehicle = -6"`) in the methods report both before and after inserting a
/// leading column (`"Extra"`), never positional `"DS1"`/`"DS2"`.
#[test]
fn f25_12e_xy_per_dataset_constant_methods_report_prints_column_title_across_insert() {
    let mut s = table("xy", &["Vehicle", "Drug"], 6, 1);
    ok_cmd(&mut s, "table.setXCells", json!({ "sheet_id": "d", "start_row": 0, "values": [1, 2, 3, 4, 5, 6] }));
    fill(&mut s, 6, 2, 1, |r, c, _| {
        let x = (r + 1) as f64;
        json!(if c == 0 { -6.0 + 2.0 * x } else { 1.0 + 3.5 * x })
    });
    ok_cmd(
        &mut s,
        "fit.run",
        json!({
            "sheet_id": "fit",
            "source_sheet_id": "d",
            "kind": "straight_line",
            "parameter_rules": [{ "name": "YIntercept", "scope": { "PerDatasetConstant": [[0, -6.0]] } }]
        }),
    );
    let report_before = generate_methods_report(s.document(), &SheetId::new("fit"), ReportFormat::PlainText).unwrap();
    assert!(
        report_before.contains("YIntercept: fixed per dataset (Vehicle = -6)")
            && !report_before.contains("DS1 =")
            && !report_before.contains("DS2 ="),
        "F25/12e (before insert): expected `Vehicle = -6` without `DS1 =`/`DS2 =`:\n{report_before}"
    );

    ok_cmd(&mut s, "table.insertColumn", json!({ "sheet_id": "d", "at_col": 0, "title": "Extra" }));
    let report_after = generate_methods_report(s.document(), &SheetId::new("fit"), ReportFormat::PlainText).unwrap();
    assert!(
        report_after.contains("YIntercept: fixed per dataset (Vehicle = -6)")
            && !report_after.contains("DS1 =")
            && !report_after.contains("DS2 =")
            && !report_after.contains("Extra = -6"),
        "F25/12e (after insertColumn(0)): expected `Vehicle = -6` without `DS1 =`/`DS2 =`/`Extra = -6`:\n{report_after}"
    );
}
