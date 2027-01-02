//! Controls, selected pairs, preselected cells and brackets stay on the groups they were chosen for.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::collections::BTreeSet;

use crate::prelude::*;

use super::common::{TempDir, err_cmd, ok_cmd, rs, session_with, xy_sheet};

/// Two-factor table with response `Y`, levels Vehicle/Low/High in entry order, a covariate and an event column.
fn dose_table(s: &mut Session) {
    let y = [1.0, 4.0, 9.0, 1.3, 4.4, 9.5, 0.9, 4.1, 9.2, 1.1, 3.7, 8.8];
    let age = [30, 33, 31, 41, 44, 40, 35, 39, 37, 52, 50, 55];
    let mut edits = Vec::new();
    for row in 0..12 {
        edits.push(json!({ "row": row, "col": 0, "value": y[row] }));
        edits.push(json!({ "row": row, "col": 1, "value": (["Vehicle", "Low", "High"][row % 3]) }));
        edits.push(json!({ "row": row, "col": 2, "value": age[row] }));
        edits.push(json!({ "row": row, "col": 3, "value": 1 }));
        edits.push(json!({ "row": row, "col": 4, "value": (["M", "F"][(row / 3) % 2]) }));
    }
    ok_cmd(
        s,
        "sheet.createData",
        json!({ "sheet_id": "mv", "kind": "multiple_variables", "cols": 5, "rows": 12, "variables": ["Y", "Group", "Age", "Event", "Sex"] }),
    );
    ok_cmd(s, "table.setCells", json!({ "sheet_id": "mv", "edits": edits }));
}

/// Analyses of [`dose_table`] whose control is Vehicle.
const VEHICLE_CONTROLS: [&str; 4] = ["ancova", "factorial", "km", "km-composite"];

fn run_vehicle_controls(s: &mut Session) {
    let km = json!({ "source_sheet_id": "mv", "kind": "kaplan_meier", "mv_time_column": 0, "mv_status_column": 3, "multiplicity": "bonferroni", "control_column": 0 });
    let with = |base: &Value, extra: Value| {
        let mut out = base.clone();
        out.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        out
    };
    for params in [
        json!({ "sheet_id": "ancova", "source_sheet_id": "mv", "kind": "ancova", "response_column": 0, "group_column": 1, "covariate_columns": [2], "multiplicity": "dunnett", "control_column": 0 }),
        json!({ "sheet_id": "factorial", "source_sheet_id": "mv", "kind": "two_way_anova", "multifactor_columns": [1, 4], "response_column": 0, "multiplicity": "dunnett", "control_column": 0 }),
        with(&km, json!({ "sheet_id": "km", "mv_group_column": 1 })),
        with(&km, json!({ "sheet_id": "km-composite", "mv_group_columns": [1, 4] })),
    ] {
        ok_cmd(s, "stats.run", params);
    }
}

/// The group that takes part in every comparison of `id`.
fn common_group(s: &Session, id: &str) -> String {
    let res = rs(s, id);
    assert_eq!(res.status, ResultStatus::UpToDate, "{id}");
    let mut common: Option<BTreeSet<String>> = None;
    for c in &res.pairwise_comparisons {
        // Simple effects are named `level of the other factor | level`.
        let pair = [&c.label_a, &c.label_b].map(|label| label.rsplit(" | ").next().unwrap_or_default().to_owned());
        let pair = BTreeSet::from(pair);
        common = Some(common.map_or(pair.clone(), |seen| &seen & &pair));
    }
    let common = common.unwrap_or_default();
    assert!(res.pairwise_comparisons.len() >= 2 && common.len() == 1, "{id}: {common:?}");
    common.into_iter().next().unwrap()
}

fn assert_vehicle_controls(s: &Session, step: &str) {
    for id in VEHICLE_CONTROLS {
        assert!(common_group(s, id).starts_with("Vehicle"), "{step}: `{id}` compares against {}", common_group(s, id));
    }
}

/// Close and reopen the project through its JSON form, optionally as an older version wrote it.
fn reopen(s: &Session, forget_new_fields: bool) -> Session {
    Session::from_document(without_new_fields(s, forget_new_fields))
}

/// The document of `s`, optionally with bare numbers only, as an older version stored it.
fn without_new_fields(s: &Session, forget_new_fields: bool) -> ProjectDocument {
    fn forget(v: &mut Value) {
        match v {
            Value::Object(map) => {
                for key in ["level_numbering", "control_factor", "cells", "comparison_cells"] {
                    if key != "cells" || map.contains_key("bracket_step_pt") || map.contains_key("label_mode") {
                        map.remove(key);
                    }
                }
                map.values_mut().for_each(forget);
            }
            Value::Array(items) => items.iter_mut().for_each(forget),
            _ => {}
        }
    }
    let mut json = serde_json::to_value(s.document()).unwrap();
    if forget_new_fields {
        forget(&mut json);
    }
    serde_json::from_value(json).unwrap()
}

#[test]
fn a_control_level_keeps_its_group_through_table_edits() {
    let edits = [
        ("table.sortRows", json!({ "sheet_id": "mv", "col": 0, "direction": "desc" })),
        ("table.setCategoricalOrder", json!({ "sheet_id": "mv", "col": 1, "order": "alphabetical" })),
        ("table.excludeCells", json!({ "sheet_id": "mv", "row": 0, "col": 0, "excluded": true })),
        ("table.insertRows", json!({ "sheet_id": "mv", "at_row": 0, "count": 1 })),
        ("table.insertColumn", json!({ "sheet_id": "mv", "at_col": 0, "title": "Note" })),
    ];
    for as_old_file in [false, true] {
        for (command, params) in &edits {
            let mut s = Session::new();
            dose_table(&mut s);
            run_vehicle_controls(&mut s);
            assert_vehicle_controls(&s, "before");
            let mut s = reopen(&s, as_old_file);
            ok_cmd(&mut s, command, params.clone());
            assert_vehicle_controls(&s, command);
            ok_cmd(&mut s, "edit.undo", json!({}));
            assert_vehicle_controls(&s, "undo");
            ok_cmd(&mut s, "edit.redo", json!({}));
            assert_vehicle_controls(&s, "redo");
            let mut s = reopen(&s, false);
            ok_cmd(&mut s, "project.recalculate", json!({}));
            assert_vehicle_controls(&s, "reopened");
        }
    }
}

#[test]
fn a_control_level_follows_a_rename() {
    let mut s = Session::new();
    dose_table(&mut s);
    run_vehicle_controls(&mut s);
    ok_cmd(&mut s, "table.recodeLevels", json!({ "sheet_id": "mv", "col": 1, "mappings": { "Vehicle": "Zero dose" } }));
    for id in VEHICLE_CONTROLS {
        assert!(common_group(&s, id).starts_with("Zero dose"), "{id}");
    }
}

#[test]
fn a_control_level_without_data_is_an_error_that_names_it() {
    let mut s = Session::new();
    dose_table(&mut s);
    run_vehicle_controls(&mut s);
    for row in [0, 3, 6, 9] {
        ok_cmd(&mut s, "table.excludeCells", json!({ "sheet_id": "mv", "row": row, "col": 0, "excluded": true }));
    }
    for id in VEHICLE_CONTROLS {
        let ResultStatus::Failed { message, .. } = &rs(&s, id).status else { panic!("{id} should fail, got {:?}", rs(&s, id).status) };
        assert!(message.contains("`Vehicle"), "{id}: {message}");
    }
    let err = err_cmd(&mut s, "analysis.run", json!({ "sheet_id": "ancova" }));
    assert_eq!(err.code, ErrorCode::InsufficientData);

    // The numbers still mean Vehicle when its values come back.
    for row in [0, 3, 6, 9] {
        ok_cmd(&mut s, "table.excludeCells", json!({ "sheet_id": "mv", "row": row, "col": 0, "excluded": false }));
    }
    assert_vehicle_controls(&s, "included again");
}

/// Grouped table with rows `R1..` and columns `C1..`, two replicates per cell.
fn grouped_table(s: &mut Session, rows: usize, filled_rows: usize, cols: usize) {
    ok_cmd(s, "sheet.createData", json!({ "sheet_id": "g", "kind": "grouped", "cols": cols, "rows": rows, "replicates": 2 }));
    ok_cmd(s, "table.setRowTitles", json!({ "sheet_id": "g", "titles": (1..=rows).map(|r| format!("R{r}")).collect::<Vec<_>>() }));
    ok_cmd(s, "table.setGroupTitles", json!({ "sheet_id": "g", "titles": (1..=cols).map(|c| format!("C{c}")).collect::<Vec<_>>() }));
    fill_rows(s, 0..filled_rows, cols);
}

fn fill_rows(s: &mut Session, rows: std::ops::Range<usize>, cols: usize) {
    let mut edits = Vec::new();
    for row in rows {
        for col in 0..cols {
            for (subcol, noise) in [0.0, 0.3].into_iter().enumerate() {
                let value = 3.0 * row as f64 + 1.7 * col as f64 + 0.2 * (row * col) as f64 + noise;
                edits.push(json!({ "row": row, "col": col, "subcol": subcol, "value": value }));
            }
        }
    }
    ok_cmd(s, "table.setCells", json!({ "sheet_id": "g", "edits": edits }));
}

fn run_dunnett(s: &mut Session, control: usize) {
    ok_cmd(
        s,
        "stats.run",
        json!({ "sheet_id": "r", "source_sheet_id": "g", "kind": "two_way_anova", "multiplicity": "dunnett", "control_column": control }),
    );
}

#[test]
fn a_grouped_control_column_stays_a_column_when_rows_gain_data() {
    for as_old_file in [false, true] {
        let mut s = Session::new();
        grouped_table(&mut s, 8, 2, 4);
        run_dunnett(&mut s, 3);
        assert_eq!(common_group(&s, "r"), "C4");
        let mut s = reopen(&s, as_old_file);
        fill_rows(&mut s, 2..4, 4);
        assert_eq!(common_group(&s, "r"), "C4", "rows 3 and 4 filled");
        ok_cmd(&mut s, "table.insertColumn", json!({ "sheet_id": "g", "at_col": 0, "title": "New" }));
        assert_eq!(common_group(&s, "r"), "C4", "column inserted");
        let report = generate_methods_report(s.document(), &SheetId::new("r"), ReportFormat::Markdown).unwrap();
        assert!(report.contains("Control column-factor level for post-hoc comparisons: `C4`."), "{report}");
    }
}

#[test]
fn a_grouped_control_row_follows_sorting_and_fails_by_name_when_excluded() {
    let mut s = Session::new();
    grouped_table(&mut s, 3, 3, 2);
    run_dunnett(&mut s, 1);
    assert_eq!(common_group(&s, "r"), "R2");
    ok_cmd(&mut s, "table.sortRows", json!({ "sheet_id": "g", "by": "row_title", "direction": "descending" }));
    ok_cmd(&mut s, "table.insertRows", json!({ "sheet_id": "g", "at_row": 0, "count": 2 }));
    assert_eq!(common_group(&s, "r"), "R2");
    ok_cmd(
        &mut s,
        "table.excludeCells",
        json!({ "sheet_id": "g", "range": { "start": { "row": 3, "col": 0, "subcol": 0 }, "end": { "row": 3, "col": 1, "subcol": 1 } }, "excluded": true }),
    );
    let ResultStatus::Failed { message, .. } = &rs(&s, "r").status else { panic!("the control has no data: {:?}", rs(&s, "r").pairwise_comparisons) };
    assert!(message.contains("`R2`"), "{message}");
}

#[test]
fn a_control_chosen_on_a_transformed_copy_follows_the_source_table() {
    for (control, name) in [(1, "R2"), (3, "C4")] {
        for as_old_file in [false, true] {
            let mut s = Session::new();
            grouped_table(&mut s, 3, 3, 4);
            ok_cmd(&mut s, "transform.run", json!({ "sheet_id": "t", "source_sheet_id": "g", "kind": "math", "y_transform": "log10" }));
            ok_cmd(
                &mut s,
                "stats.run",
                json!({ "sheet_id": "r", "source_sheet_id": "t", "kind": "two_way_anova", "multiplicity": "dunnett", "control_column": control }),
            );
            assert_eq!(common_group(&s, "r"), name);
            let mut s = reopen(&s, as_old_file);
            ok_cmd(&mut s, "table.sortRows", json!({ "sheet_id": "g", "by": "row_title", "direction": "descending" }));
            assert_eq!(common_group(&s, "r"), name, "sorted");
            ok_cmd(&mut s, "table.insertRows", json!({ "sheet_id": "g", "count": 1 }));
            fill_rows(&mut s, 3..4, 4);
            assert_eq!(common_group(&s, "r"), name, "row added");
            ok_cmd(&mut s, "table.insertColumn", json!({ "sheet_id": "g", "at_col": 0, "title": "New" }));
            ok_cmd(&mut s, "table.insertRows", json!({ "sheet_id": "g", "at_row": 0, "count": 1 }));
            assert_eq!(common_group(&s, "r"), name, "row and column inserted");
        }
    }
}

#[test]
fn a_control_level_on_a_selection_of_columns_follows_sorting_and_renaming() {
    let mut s = Session::new();
    dose_table(&mut s);
    let select = |id: &str, source: &str, columns: [usize; 3]| json!({ "sheet_id": id, "source_sheet_id": source, "kind": "select_and_transform", "target_archetype": "MultipleVariables", "selected_data_sets": columns });
    ok_cmd(&mut s, "transform.run", select("t1", "mv", [1, 0, 2]));
    ok_cmd(&mut s, "transform.run", select("t2", "t1", [1, 2, 0]));
    for (id, source, columns) in [("r1", "t1", [1, 0, 2]), ("r2", "t2", [0, 2, 1])] {
        let [response, group, covariate] = columns;
        ok_cmd(
            &mut s,
            "stats.run",
            json!({ "sheet_id": id, "source_sheet_id": source, "kind": "ancova", "response_column": response, "group_column": group, "covariate_columns": [covariate], "multiplicity": "dunnett", "control_column": 0 }),
        );
    }
    for (command, params, name) in [
        ("table.sortRows", json!({ "sheet_id": "mv", "col": 0, "direction": "desc" }), "Vehicle"),
        ("table.recodeLevels", json!({ "sheet_id": "mv", "col": 1, "mappings": { "Vehicle": "Zero dose" } }), "Zero dose"),
    ] {
        ok_cmd(&mut s, command, params);
        assert_eq!([common_group(&s, "r1"), common_group(&s, "r2")], [name, name], "{command}");
    }
}

#[test]
fn group_references_survive_a_project_file_and_a_merge() {
    let dir = TempDir::new("group-reference-files");
    let mut s = Session::new();
    dose_table(&mut s);
    run_vehicle_controls(&mut s);
    grouped_table(&mut s, 3, 3, 3);
    ok_cmd(&mut s, "stats.run", json!({ "sheet_id": "r", "source_sheet_id": "g", "kind": "two_way_anova", "multiplicity": "tukey" }));
    ok_cmd(&mut s, "graph.create", json!({ "sheet_id": "gr", "data_sheet_id": "g", "kind": "grouped_bar" }));
    ok_cmd(&mut s, "graph.addComparisonBrackets", json!({ "sheet_id": "gr", "result_sheet_id": "r", "group_a": 7, "group_b": 8 }));
    for as_old_file in [false, true] {
        let path = dir.child(if as_old_file { "old.curvebook" } else { "new.curvebook" });

        curvebook_format::save_project_file(&path, &without_new_fields(&s, as_old_file)).unwrap();
        for merged in [false, true] {
            let mut opened = Session::new();
            ok_cmd(&mut opened, if merged { "project.merge" } else { "project.open" }, json!({ "path": path.to_string_lossy() }));
            ok_cmd(&mut opened, "table.sortRows", json!({ "sheet_id": "mv", "col": 0, "direction": "desc" }));
            ok_cmd(&mut opened, "table.sortRows", json!({ "sheet_id": "g", "by": "row_title", "direction": "descending" }));
            let step = format!("old file: {as_old_file}, merged: {merged}");
            assert_vehicle_controls(&opened, &step);
            let (a, b, _) = bracket_groups(&opened);
            assert_eq!((a.as_str(), b.as_str()), ("C1 | R2", "C1 | R3"), "{step}");
        }
    }
}

#[test]
fn a_new_control_number_stays_on_its_factor_when_that_factor_has_it() {
    let mut s = Session::new();
    grouped_table(&mut s, 2, 2, 4);
    run_dunnett(&mut s, 3);
    ok_cmd(&mut s, "analysis.updateParams", json!({ "sheet_id": "r", "control_column": 2 }));
    assert_eq!(common_group(&s, "r"), "C3");
    // An explicit factor wins, and a number the factor does not have is resolved again.
    ok_cmd(&mut s, "analysis.updateParams", json!({ "sheet_id": "r", "multiplicity": "bonferroni", "control_factor": 0, "control_column": 1 }));
    assert!(rs(&s, "r").pairwise_comparisons.iter().all(|c| c.label_a.ends_with("R1") && c.label_b.ends_with("R2")));
    ok_cmd(&mut s, "analysis.updateParams", json!({ "sheet_id": "r", "control_column": 3 }));
    assert_eq!(common_group(&s, "r"), "C4");
}

/// Names of the two groups that the first bracket of graph `gr` marks.
fn bracket_groups(s: &Session) -> (String, String, f64) {
    let graph = s.document().graph_sheets.iter().find(|g| g.id.as_str() == "gr").unwrap();
    let bracket = &graph.spec.comparisons[0];
    let res = rs(s, "r");
    let pair = BTreeSet::from([bracket.group_a, bracket.group_b]);
    let rec = res.pairwise_comparisons.iter().find(|c| BTreeSet::from([c.group_a, c.group_b]) == pair).unwrap();
    let mut names = [rec.label_a.clone(), rec.label_b.clone()];
    names.sort();
    let [a, b] = names;
    (a, b, rec.raw_p_or_q)
}

#[test]
fn a_bracket_keeps_its_two_table_cells() {
    let edits: [&[(&str, Value)]; 5] = [
        &[("table.insertRows", json!({ "sheet_id": "g", "count": 1 }))],
        &[("table.insertRows", json!({ "sheet_id": "g", "at_row": 0, "count": 1 }))],
        &[("table.sortRows", json!({ "sheet_id": "g", "by": "row_title", "direction": "descending" }))],
        &[("table.insertColumn", json!({ "sheet_id": "g", "at_col": 1, "title": "New" }))],
        &[("graph.addComparisonBrackets", json!({ "sheet_id": "gr", "result_sheet_id": "r", "group_a": 7, "group_b": 8 }))],
    ];
    for as_old_file in [false, true] {
        for steps in &edits {
            let mut s = Session::new();
            grouped_table(&mut s, 3, 3, 3);
            ok_cmd(&mut s, "stats.run", json!({ "sheet_id": "r", "source_sheet_id": "g", "kind": "two_way_anova", "multiplicity": "tukey" }));
            ok_cmd(&mut s, "graph.create", json!({ "sheet_id": "gr", "data_sheet_id": "g", "kind": "grouped_bar" }));
            ok_cmd(&mut s, "graph.addComparisonBrackets", json!({ "sheet_id": "gr", "result_sheet_id": "r", "group_a": 7, "group_b": 8 }));
            let (a, b, _) = bracket_groups(&s);
            assert_eq!((a.as_str(), b.as_str()), ("C1 | R2", "C1 | R3"));
            let mut s = reopen(&s, as_old_file);
            for (command, params) in *steps {
                ok_cmd(&mut s, command, params.clone());
                // Fill whatever the edit left blank so that the numbering of the groups changes.
                let table = s.document().data_sheet(&SheetId::new("g")).unwrap().archetype.clone();
                let mut blanks = Vec::new();
                for row in 0..table.row_count() {
                    for col in 0..table.column_count() {
                        for subcol in 0..2 {
                            if super::common::cell_num(&s, "g", row, col, subcol).is_none() {
                                blanks.push(
                                    json!({ "row": row, "col": col, "subcol": subcol, "value": 5.0 + (row + 2 * col) as f64 + 0.4 * subcol as f64 }),
                                );
                            }
                        }
                    }
                }
                if !blanks.is_empty() {
                    ok_cmd(&mut s, "table.setCells", json!({ "sheet_id": "g", "edits": blanks }));
                }
                let (a, b, p) = bracket_groups(&s);
                assert_eq!((a.as_str(), b.as_str()), ("C1 | R2", "C1 | R3"), "{command}, old file: {as_old_file}");
                assert!(p.is_finite());
                assert_eq!(s.document().graph_sheets[0].spec.comparisons.len(), 1, "{command}");
            }
        }
    }
}

fn preselected_labels(s: &Session) -> (String, String) {
    let res = rs(s, "r");
    assert_eq!(res.status, ResultStatus::UpToDate);
    assert_eq!(res.pairwise_comparisons.len(), 1);
    (res.pairwise_comparisons[0].label_a.clone(), res.pairwise_comparisons[0].label_b.clone())
}

fn run_preselected(s: &mut Session, kind: &str, pair: [usize; 2]) {
    ok_cmd(
        s,
        "stats.run",
        json!({
            "sheet_id": "r", "source_sheet_id": "g", "kind": kind, "multiplicity": "bonferroni",
            "comparison_family_mode": "preselected_pairs", "preselected_pairs": [pair],
        }),
    );
}

#[test]
fn preselected_cells_keep_their_place_when_the_table_grows_at_its_end() {
    let mut s = Session::new();
    grouped_table(&mut s, 3, 3, 4);
    // Cells (A1, B1, R2) and (A2, B2, R3).
    run_preselected(&mut s, "three_way_anova", [1, 11]);
    let before = preselected_labels(&s);
    ok_cmd(&mut s, "table.insertRows", json!({ "sheet_id": "g", "count": 2 }));
    fill_rows(&mut s, 3..5, 4);
    assert_eq!(preselected_labels(&s), before);

    let mut s = Session::new();
    grouped_table(&mut s, 3, 3, 4);
    // Cells (R2, C1) and (R3, C4).
    run_preselected(&mut s, "two_way_anova", [4, 11]);
    assert_eq!(preselected_labels(&s), (String::from("R2:C1"), String::from("R3:C4")));
    ok_cmd(&mut s, "table.insertColumn", json!({ "sheet_id": "g", "title": "C5" }));
    assert_eq!(preselected_labels(&s), (String::from("R2:C1"), String::from("R3:C4")));
}

#[test]
fn preselected_cells_keep_their_place_when_a_linked_file_gains_rows() {
    let dir = TempDir::new("linked-cells");
    let path = dir.child("cells.csv");
    let write = |rows: usize| {
        let line = |row: usize| {
            let values: Vec<String> = (0..8).map(|i| format!("{:.2}", 3.0 * row as f64 + 1.7 * (i / 2) as f64 + 0.3 * (i % 2) as f64)).collect();
            values.join(",")
        };
        std::fs::write(&path, (0..rows).map(line).collect::<Vec<_>>().join("\n")).unwrap();
    };
    write(3);
    let mut s = Session::new();
    ok_cmd(&mut s, "sheet.createData", json!({ "sheet_id": "g", "kind": "grouped", "cols": 4, "rows": 3, "replicates": 2 }));
    ok_cmd(
        &mut s,
        "table.importCsv",
        json!({ "sheet_id": "g", "path": path.to_string_lossy(), "delimiter": ",", "has_header": false, "replace": false, "link": true }),
    );
    // Cells (A1, B1, row 1) and (A2, B2, row 2).
    run_preselected(&mut s, "three_way_anova", [0, 10]);
    let before = preselected_labels(&s);
    write(4);
    ok_cmd(&mut s, "project.recalculate", json!({}));
    assert_eq!(s.document().data_sheet(&SheetId::new("g")).unwrap().archetype.row_count(), 4);
    assert_eq!(preselected_labels(&s), before);
}

#[test]
fn preselected_cells_keep_their_place_or_fail_when_new_data_have_fewer_rows() {
    let mut s = Session::new();
    grouped_table(&mut s, 4, 4, 4);
    let line =
        |row: usize| (0..8).map(|i| format!("{:.2}", 3.0 * row as f64 + 1.7 * (i / 2) as f64 + 0.3 * (i % 2) as f64)).collect::<Vec<_>>().join(",");
    let csv = (0..3).map(line).collect::<Vec<_>>().join("\n");
    let import =
        json!({ "sheet_id": "g", "csv": csv, "delimiter": ",", "has_header": false, "replace": true, "replicates": 2, "archetype": "grouped" });
    // Cells (A1, B2, row 2) and (A2, B2, row 3).
    run_preselected(&mut s, "three_way_anova", [5, 14]);
    ok_cmd(&mut s, "table.importCsv", import.clone());
    assert_eq!(s.document().data_sheet(&SheetId::new("g")).unwrap().archetype.row_count(), 3);
    let (a, b) = preselected_labels(&s);
    assert!(a.starts_with("A1:B2:") && a.ends_with('2') && b.starts_with("A2:B2:") && b.ends_with('3'), "{a} vs {b}");

    // Pasting a linked table with more rows moves nothing either.
    let before = preselected_labels(&s);
    let longer = json!({ "sheet_id": "long", "kind": "grouped", "cols": 4, "rows": 5, "replicates": 2 });
    ok_cmd(&mut s, "sheet.createData", longer);
    let cells: Vec<Value> = (0..40).map(|i| json!({ "row": i / 8, "col": i % 8 / 2, "subcol": i % 2, "value": (i * i % 17) as f64 + 0.5 })).collect();
    ok_cmd(&mut s, "table.setCells", json!({ "sheet_id": "long", "edits": cells }));
    ok_cmd(&mut s, "table.pasteLink", json!({ "target_sheet_id": "g", "source_sheet_id": "long" }));
    assert_eq!(s.document().data_sheet(&SheetId::new("g")).unwrap().archetype.row_count(), 5);
    assert_eq!(preselected_labels(&s), before);

    // The fourth row is gone.
    let mut s = Session::new();
    grouped_table(&mut s, 4, 4, 4);
    run_preselected(&mut s, "three_way_anova", [5, 15]);
    let _ = s.execute("table.importCsv", import);
    assert!(matches!(&rs(&s, "r").status, ResultStatus::Failed { code: ErrorCode::BadInput, .. }), "{:?}", rs(&s, "r").status);
}

#[test]
fn switching_three_way_analysis_keeps_the_compared_cells_or_is_refused() {
    let mut s = Session::new();
    grouped_table(&mut s, 4, 4, 4);
    // Cells (R1, C1) and (R1, C2) are (A1, B1, R1) and (A1, B2, R1).
    run_preselected(&mut s, "two_way_anova", [0, 1]);
    let two_way = rs(&s, "r").pairwise_comparisons[0].estimate_diff.unwrap();
    ok_cmd(&mut s, "analysis.updateParams", json!({ "sheet_id": "r", "three_way": true }));
    let (a, b) = preselected_labels(&s);
    assert!(a.ends_with("R1") && b.ends_with("R1") && a != b, "{a} vs {b}");
    assert!((rs(&s, "r").pairwise_comparisons[0].estimate_diff.unwrap() - two_way).abs() < 1e-12);
    ok_cmd(&mut s, "analysis.updateParams", json!({ "sheet_id": "r", "three_way": false }));
    assert_eq!(preselected_labels(&s), (String::from("R1:C1"), String::from("R1:C2")));

    // A control row stays the control; a control column has no counterpart among two crossed factors.
    let mut s = Session::new();
    grouped_table(&mut s, 4, 4, 4);
    run_dunnett(&mut s, 2);
    assert_eq!(common_group(&s, "r"), "R3");
    ok_cmd(&mut s, "analysis.updateParams", json!({ "sheet_id": "r", "three_way": true }));
    assert_eq!(common_group(&s, "r"), "R3");
    ok_cmd(&mut s, "analysis.updateParams", json!({ "sheet_id": "r", "three_way": false }));
    ok_cmd(&mut s, "analysis.updateParams", json!({ "sheet_id": "r", "control_factor": 1 }));
    assert_eq!(common_group(&s, "r"), "C3");
    let err = err_cmd(&mut s, "analysis.updateParams", json!({ "sheet_id": "r", "three_way": true }));
    assert_eq!((err.code, err.details.as_ref().and_then(|d| d.get("pointer")).cloned()), (ErrorCode::BadInput, Some(json!("/three_way"))));
    assert_eq!(common_group(&s, "r"), "C3");
}

#[test]
fn a_dropped_factor_takes_no_other_control_with_it() {
    let mut s = Session::new();
    dose_table(&mut s);
    run_vehicle_controls(&mut s);
    // A new first factor moves Group to the second place.
    ok_cmd(&mut s, "analysis.updateParams", json!({ "sheet_id": "factorial", "multifactor_columns": [4, 1] }));
    assert_eq!(common_group(&s, "factorial"), "Vehicle");
    let err = err_cmd(&mut s, "analysis.updateParams", json!({ "sheet_id": "factorial", "multifactor_columns": [4, 3] }));
    assert_eq!((err.code, err.details.as_ref().and_then(|d| d.get("pointer")).cloned()), (ErrorCode::BadInput, Some(json!("/multifactor_columns"))));
    // A control given with the change counts the new levels, even when the number is the same.
    let events: Vec<Value> = (0..12).map(|row| json!({ "row": row, "col": 3, "value": row % 3 })).collect();
    ok_cmd(&mut s, "table.setCells", json!({ "sheet_id": "mv", "edits": events }));
    ok_cmd(&mut s, "analysis.updateParams", json!({ "sheet_id": "factorial", "multifactor_columns": [3, 4], "control_column": 0 }));
    assert_eq!(common_group(&s, "factorial"), "0");
}

#[test]
fn another_group_column_needs_a_new_control() {
    let mut s = Session::new();
    dose_table(&mut s);
    run_vehicle_controls(&mut s);
    // Sex has two levels, so split it further to get a control with two comparisons.
    let edits: Vec<Value> = (0..12).map(|row| json!({ "row": row, "col": 4, "value": (["M", "F", "X"][(row / 2) % 3]) })).collect();
    ok_cmd(&mut s, "table.setCells", json!({ "sheet_id": "mv", "edits": edits }));
    for (id, key, pointer) in [("ancova", "group_column", "/group_column"), ("km", "mv_group_column", "/mv_group_column")] {
        let err = err_cmd(&mut s, "analysis.updateParams", json!({ "sheet_id": id, key: 4 }));
        assert_eq!((err.code, err.details.as_ref().and_then(|d| d.get("pointer")).cloned()), (ErrorCode::BadInput, Some(json!(pointer))), "{id}");
        assert!(common_group(&s, id).starts_with("Vehicle"));
        ok_cmd(&mut s, "analysis.updateParams", json!({ "sheet_id": id, key: 4, "control_column": 0 }));
        assert_eq!(common_group(&s, id), "M", "{id}");
    }
}

#[test]
fn an_xy_ancova_control_follows_its_data_set() {
    let line = |shift: f64, noise: [f64; 5]| -> Vec<f64> { noise.iter().enumerate().map(|(row, n)| 2.0 * row as f64 + shift + n).collect() };
    let (a, b, c) = (line(0.0, [0.1, -0.2, 0.15, 0.05, -0.1]), line(5.0, [-0.2, 0.15, 0.05, -0.1, 0.1]), line(10.0, [0.15, 0.05, -0.1, 0.1, -0.2]));
    let table = xy_sheet("xy", "XY", "X", &[1.0, 2.0, 3.0, 4.0, 5.0], &[("A", &a), ("B", &b), ("C", &c)]);
    let mut s = session_with("ANCOVA", vec![table]);
    ok_cmd(
        &mut s,
        "stats.run",
        json!({ "sheet_id": "r", "source_sheet_id": "xy", "kind": "ancova", "multiplicity": "dunnett", "control_column": 1 }),
    );
    assert_eq!(common_group(&s, "r"), "B");
    ok_cmd(&mut s, "table.insertColumn", json!({ "sheet_id": "xy", "at_col": 0, "title": "New" }));
    ok_cmd(&mut s, "analysis.updateParams", json!({ "sheet_id": "r", "selected_data_sets": [1, 2, 3] }));
    assert_eq!(common_group(&s, "r"), "B");
    let err = err_cmd(&mut s, "analysis.updateParams", json!({ "sheet_id": "r", "selected_data_sets": [1, 3] }));
    assert_eq!(err.code, ErrorCode::BadInput);
}

fn paired_summary_metric(s: &Session, res_id: &str, needle: &str) -> Result<f64, String> {
    let rs = s.document().result_sheet(&SheetId::new(res_id)).ok_or_else(|| format!("missing result sheet `{res_id}`"))?;
    let tab = rs.tabs.first().ok_or_else(|| String::from("missing summary tab"))?;
    for (r, label) in tab.row_labels.iter().enumerate() {
        if label.contains(needle)
            && let Some(row) = tab.rows.get(r)
            && let Some(v) = row.iter().find_map(curvebook_doc::ResultCell::as_f64)
        {
            return Ok(v);
        }
    }
    Err(format!("metric `{needle}` not found in {:?}", tab.row_labels))
}

#[test]
fn scientific_baseline_import_pair_analyse_exclude_save_reopen_export_matches_across_clients() -> Result<(), String> {
    use std::sync::atomic::AtomicBool;

    let csv = "\
Subject,Group,Response
S3,Post,35
S1,Pre,10
S5,Pre,50
S2,Post,25
S4,Pre,40
S1,Post,12
S3,Pre,30
S2,Pre,20
S4,Post,46
";
    let not_cancelled = AtomicBool::new(false);
    let mut s = Session::new();
    let tmp = TempDir::new("r39-27-baseline");
    let proj_path = tmp.path().join("baseline.curvebook");
    let csv_out_path = tmp.path().join("data_marked.csv");
    let res_out_path = tmp.path().join("result.csv");

    // 1. Import shuffled tidy Multiple Variables table with an unpaired subject (S5).
    s.execute("table.importCsv", json!({ "sheet_id": "mv-base", "archetype": "multiple_variables", "csv": csv })).map_err(|e| e.to_string())?;

    // 2–3. Pair strictly by Subject ID and run paired t-test (Pre=first, Post=second).
    s.execute(
        "stats.run",
        json!({
            "sheet_id": "res-base",
            "source_sheet_id": "mv-base",
            "kind": "paired_t",
            "mv_group_column": 1,
            "mv_response_column": 2,
            "subject_variable": 0,
            "difference_direction": "second_minus_first"
        }),
    )
    .map_err(|e| e.to_string())?;

    // Differences (Post - Pre) for S1..S4: [2, 5, 5, 6] (S5 unpaired omitted).
    // Note: first discovered group is "Post" (row 0), so second_minus_first computes Pre - Post = -4.5.
    let diff_dir_a = paired_summary_metric(&s, "res-base", "Mean of differences")?;
    let pairs_a = paired_summary_metric(&s, "res-base", "Number of pairs")?;
    let df_a = paired_summary_metric(&s, "res-base", "df")?;
    assert!((pairs_a - 4.0).abs() < 1e-12, "expected 4 complete pairs (S5 omitted), got {pairs_a}");
    assert!((df_a - 3.0).abs() < 1e-12, "expected df=3, got {df_a}");
    assert!((diff_dir_a.abs() - 4.5).abs() < 1e-12, "expected |mean diff| = 4.5, got {diff_dir_a}");

    // Flipping direction reverses the exact sign without changing pair count or df.
    s.execute("analysis.updateParams", json!({ "sheet_id": "res-base", "difference_direction": "first_minus_second" })).map_err(|e| e.to_string())?;
    let diff_dir_b = paired_summary_metric(&s, "res-base", "Mean of differences")?;
    assert!((diff_dir_b + diff_dir_a).abs() < 1e-12, "direction reversal must negate mean diff: {diff_dir_a} vs {diff_dir_b}");

    // Restore second_minus_first before exclusion.
    s.execute("analysis.updateParams", json!({ "sheet_id": "res-base", "difference_direction": "second_minus_first" })).map_err(|e| e.to_string())?;

    // 4. Exclude S4 Post observation (row 8, col 2, value 46) -> remaining pairs [2, 5, 5]: mean=4.0, SD=sqrt(3), SE=1.0, |t|=4.0, df=2.
    s.execute("table.excludeCells", json!({ "sheet_id": "mv-base", "cells": [{ "row": 8, "col": 2 }] })).map_err(|e| e.to_string())?;
    let pairs_excl = paired_summary_metric(&s, "res-base", "Number of pairs")?;
    let df_excl = paired_summary_metric(&s, "res-base", "df")?;
    let diff_excl = paired_summary_metric(&s, "res-base", "Mean of differences")?;
    let t_excl = paired_summary_metric(&s, "res-base", "t")?;
    assert!((pairs_excl - 3.0).abs() < 1e-12, "expected 3 pairs after excluding S4 Post, got {pairs_excl}");
    assert!((df_excl - 2.0).abs() < 1e-12, "expected df=2 after excluding S4 Post, got {df_excl}");
    assert!((diff_excl.abs() - 4.0).abs() < 1e-12, "expected |mean diff|=4.0, got {diff_excl}");
    assert!((t_excl.abs() - 4.0).abs() < 1e-12, "expected |t|=4.0, got {t_excl}");

    // 5–6. Save via CLI caller and reopen via both CLI (path) and MCP (bytes_base64) callers.
    let saved = s
        .execute_with_caller(
            "project.save",
            json!({ "path": proj_path.display().to_string(), "return_bytes": true }),
            curvebook_engine::Caller::Cli,
            &not_cancelled,
        )
        .map_err(|e| e.to_string())?;
    let saved_b64 = saved.payload.get("bytes_base64").and_then(|v| v.as_str()).ok_or("missing bytes_base64")?;

    let mut reopened_cli = Session::new();
    reopened_cli
        .execute_with_caller("project.open", json!({ "path": proj_path.display().to_string() }), curvebook_engine::Caller::Cli, &not_cancelled)
        .map_err(|e| e.to_string())?;

    let mut reopened_mcp = Session::new();
    reopened_mcp
        .execute_with_caller("project.open", json!({ "bytes_base64": saved_b64 }), curvebook_engine::Caller::Mcp, &not_cancelled)
        .map_err(|e| e.to_string())?;

    for (client_name, rsess) in [("CLI", &reopened_cli), ("MCP", &reopened_mcp)] {
        let p = paired_summary_metric(rsess, "res-base", "Number of pairs")?;
        let df = paired_summary_metric(rsess, "res-base", "df")?;
        let d = paired_summary_metric(rsess, "res-base", "Mean of differences")?;
        let t = paired_summary_metric(rsess, "res-base", "t")?;
        assert_eq!(p.to_bits(), pairs_excl.to_bits(), "{client_name} pair count drift");
        assert_eq!(df.to_bits(), df_excl.to_bits(), "{client_name} df drift");
        assert_eq!(d.to_bits(), diff_excl.to_bits(), "{client_name} mean diff drift");
        assert_eq!(t.to_bits(), t_excl.to_bits(), "{client_name} t drift");
        let spec = rsess.document().result_sheet(&SheetId::new("res-base")).ok_or("missing res-base")?;
        match &spec.analysis.kind {
            AnalysisKind::TwoGroupComparison(tg) => {
                assert_eq!(tg.subject_variable, Some(0), "{client_name} lost subject_variable");
                assert_eq!(tg.difference_direction, Some(curvebook_doc::DifferenceDirection::SecondMinusFirst), "{client_name} lost direction");
            }
            other => return Err(format!("{client_name} unexpected analysis kind: {other:?}")),
        }
    }

    // 7. Export data (marked vs blank vs plain_value, with/without headers) and result CSV; verify exact parity.
    let cli_marked = reopened_cli
        .execute_with_caller(
            "table.exportCsv",
            json!({ "sheet_id": "mv-base", "excluded_mode": "marked", "return_bytes": true, "path": csv_out_path.display().to_string() }),
            curvebook_engine::Caller::Cli,
            &not_cancelled,
        )
        .map_err(|e| e.to_string())?;
    let mcp_marked = reopened_mcp
        .execute_with_caller(
            "table.exportCsv",
            json!({ "sheet_id": "mv-base", "excluded_mode": "marked", "return_bytes": true }),
            curvebook_engine::Caller::Mcp,
            &not_cancelled,
        )
        .map_err(|e| e.to_string())?;
    let cli_csv = cli_marked.payload.get("csv").and_then(|v| v.as_str()).ok_or("missing cli csv")?;
    let mcp_csv = mcp_marked.payload.get("csv").and_then(|v| v.as_str()).ok_or("missing mcp csv")?;
    assert_eq!(cli_csv, mcp_csv, "CLI and MCP exported CSV must match byte-for-byte");
    assert!(cli_csv.contains("46*"), "marked export must preserve excluded marker on S4 Post: {cli_csv}");

    let blank_out = reopened_mcp
        .execute_with_caller(
            "table.exportCsv",
            json!({ "sheet_id": "mv-base", "excluded_mode": "blank", "include_column_titles": false }),
            curvebook_engine::Caller::Mcp,
            &not_cancelled,
        )
        .map_err(|e| e.to_string())?;
    assert!(blank_out.warnings.iter().any(|w| w.contains("excluded_flags_dropped")), "blank export must warn about dropped exclusion flags");
    let blank_csv = blank_out.payload.get("csv").and_then(|v| v.as_str()).ok_or("missing blank csv")?;
    assert!(!blank_csv.starts_with("Subject,Group,Response"), "headerless export must omit column titles");

    let cli_res = reopened_cli
        .execute_with_caller(
            "table.exportCsv",
            json!({ "sheet_id": "res-base", "return_bytes": true, "path": res_out_path.display().to_string() }),
            curvebook_engine::Caller::Cli,
            &not_cancelled,
        )
        .map_err(|e| e.to_string())?;
    let mcp_res = reopened_mcp
        .execute_with_caller(
            "table.exportCsv",
            json!({ "sheet_id": "res-base", "return_bytes": true }),
            curvebook_engine::Caller::Mcp,
            &not_cancelled,
        )
        .map_err(|e| e.to_string())?;
    let cli_res_csv = cli_res.payload.get("csv").and_then(|v| v.as_str()).ok_or("missing cli res csv")?;
    let mcp_res_csv = mcp_res.payload.get("csv").and_then(|v| v.as_str()).ok_or("missing mcp res csv")?;
    assert_eq!(cli_res_csv, mcp_res_csv, "CLI and MCP exported result CSV must match byte-for-byte");
    assert!(cli_res_csv.contains("Number of pairs") && cli_res_csv.contains('3'), "result CSV missing pair count: {cli_res_csv}");
    assert!(cli_res_csv.contains("Mean of differences") && cli_res_csv.contains('4'), "result CSV missing mean diff: {cli_res_csv}");

    Ok(())
}

/// A replaced table keeps its study design on the same columns, wherever they are in the new file.
#[test]
fn replacing_a_table_keeps_the_study_design_on_its_columns() {
    let dir = TempDir::new("study-design-replace");
    let allocation = |s: &Session| {
        let allocation = s.document().data_sheet(&SheetId::new("d")).unwrap().study_design.as_ref().unwrap().allocation.clone();
        serde_json::to_value(allocation).unwrap()
    };
    let by_arm = "arm,site,v\nctl,n,1\ntrt,n,2\nctl,s,3\ntrt,s,5\nctl,n,2\ntrt,s,4\n";
    let by_site = "site,arm,v\nn,ctl,1\nn,trt,2\ns,ctl,3\ns,trt,5\nn,ctl,2\ns,trt,4\n";
    let without_arm = "site,v\nn,1\nn,2\ns,3\ns,5\n";
    for (csv, link, expected) in [
        (by_arm, false, json!({ "kind": "column", "col": 0 })),
        (by_site, false, json!({ "kind": "column", "col": 1 })),
        (by_arm, true, json!({ "kind": "column", "col": 0 })),
        (by_site, true, json!({ "kind": "column", "col": 1 })),
    ] {
        let mut s = Session::new();
        ok_cmd(&mut s, "table.importCsv", json!({ "sheet_id": "d", "archetype": "multiple_variables", "csv": by_arm, "header_rows": 1 }));
        ok_cmd(&mut s, "table.setStudyDesign", json!({ "sheet_id": "d", "study_design": { "allocation": { "kind": "column", "col": 0 } } }));
        let mut params = json!({ "sheet_id": "d", "archetype": "multiple_variables", "replace": true, "header_rows": 1, "link": link });
        if link {
            let path = dir.child("new.csv");
            std::fs::write(&path, csv).unwrap();
            params["path"] = json!(path.to_string_lossy());
        } else {
            params["csv"] = json!(csv);
        }
        ok_cmd(&mut s, "table.importCsv", params);
        assert_eq!(allocation(&s), expected, "link = {link}, file = {csv}");
        ok_cmd(&mut s, "stats.run", json!({ "source_sheet_id": "d", "sheet_id": "r", "kind": "unpaired_t_test" }));
        let AnalysisKind::TwoGroupComparison(spec) = &rs(&s, "r").analysis.kind else { panic!("unexpected analysis") };
        assert_eq!(spec.mv_group_column, expected["col"].as_u64().map(|c| c as usize), "the test must compare the treatment arms");
    }
    let mut s = Session::new();
    ok_cmd(&mut s, "table.importCsv", json!({ "sheet_id": "d", "archetype": "multiple_variables", "csv": by_arm, "header_rows": 1 }));
    ok_cmd(&mut s, "table.setStudyDesign", json!({ "sheet_id": "d", "study_design": { "allocation": { "kind": "column", "col": 2 } } }));
    ok_cmd(
        &mut s,
        "table.importCsv",
        json!({ "sheet_id": "d", "archetype": "multiple_variables", "replace": true, "csv": without_arm, "header_rows": 1 }),
    );
    assert_eq!(allocation(&s), json!({ "kind": "column", "col": 1 }), "a column that moved is followed");
}

/// The methods text names the control group that `reference_group` chose, not the stored column.
#[test]
fn the_methods_text_names_the_reference_group_that_was_used() {
    let mut s = Session::new();
    let csv = "Low,Mid,High\n1,4,9\n1.3,4.4,9.5\n0.9,4.1,9.2\n1.1,3.7,8.8\n";
    ok_cmd(&mut s, "table.importCsv", json!({ "sheet_id": "d", "archetype": "column", "csv": csv, "header_rows": 1 }));
    for reference in [json!({ "kind": "level", "label": "High" }), json!({ "kind": "column", "index": 2 })] {
        ok_cmd(
            &mut s,
            "stats.run",
            json!({ "source_sheet_id": "d", "sheet_id": "r", "kind": "welch_anova", "multiplicity": "dunnett", "reference_group": reference, "overwrite": true }),
        );
        let text =
            curvebook_methods_report::generate_methods_report(s.document(), &SheetId::new("r"), curvebook_methods_report::ReportFormat::PlainText)
                .unwrap();
        assert!(text.contains("Control column for post-hoc comparisons: High"), "{reference}: {text}");
    }
}
