//! Editing a table's layout never changes which groups an analysis or graph compares.
//!
//! Sorting, blank rows and columns, reordered levels and renames change no data. Every named
//! comparison, reported number and graph series must therefore be the same afterwards.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::collections::{BTreeMap, BTreeSet};

use crate::prelude::*;

/// Random edit sequences per table, on top of every single edit.
const SEQUENCES: usize = 12;
const SEQUENCE_LENGTH: usize = 4;

/// One table, the analyses and graphs built on it, and the edits that leave its data alone.
struct World {
    name: &'static str,
    base: Session,
    edits: Vec<Edit>,
}

#[derive(Clone)]
struct Edit {
    command: &'static str,
    params: Value,
    /// The names that the edit changes, old to new. `col` of a title change follows the old name.
    renames: Vec<(&'static str, &'static str)>,
    effect: Effect,
}

/// What an edit does to the data, and so what must stay the same.
#[derive(Clone, Copy, PartialEq)]
enum Effect {
    /// Nothing: every name and number stays.
    Layout,
    /// A new row with values: numbers change and names are added, but none is lost.
    FilledRow,
    /// A copy of a column: names are added, but none is lost.
    CopiedColumn,
    /// Leaves out the data of a group and brings it back: meanwhile nothing new is compared.
    ExcludeAndRestore,
}

fn edit(command: &'static str, params: Value) -> Edit {
    Edit { command, params, renames: Vec::new(), effect: Effect::Layout }
}

fn rename(command: &'static str, params: Value, old: &'static str, new: &'static str) -> Edit {
    Edit { command, params, renames: vec![(old, new)], effect: Effect::Layout }
}

/// Exclude every value of row or column `at` of table `d`, then include it again.
fn exclude(axis: &str, at: usize) -> Edit {
    Edit { command: "table.excludeCells", params: json!({ axis: at }), renames: Vec::new(), effect: Effect::ExcludeAndRestore }
}

fn filled_row(at: usize) -> Edit {
    Edit { command: "table.insertRows", params: json!({ "sheet_id": "d", "at_row": at, "count": 1 }), renames: Vec::new(), effect: Effect::FilledRow }
}

fn copied_column(col: usize) -> Edit {
    Edit {
        command: "table.duplicateColumn",
        params: json!({ "sheet_id": "d", "col": col, "title": "Copy" }),
        renames: Vec::new(),
        effect: Effect::CopiedColumn,
    }
}

/// Repeatable values without ties or exact patterns.
fn value(row: usize, col: usize, rep: usize) -> f64 {
    let wobble = ((row * 37 + col * 101 + rep * 59 + row * col * 13) % 97) as f64 / 97.0;
    12.0 + 1.9 * col as f64 + 0.6 * row as f64 + 2.3 * wobble
}

fn table(kind: &str, titles: &[&str], rows: usize, replicates: usize) -> Session {
    let mut s = Session::new();
    ok_cmd(&mut s, "sheet.createData", json!({ "sheet_id": "d", "kind": kind, "cols": titles.len(), "rows": rows, "replicates": replicates }));
    ok_cmd(&mut s, "table.setGroupTitles", json!({ "sheet_id": "d", "titles": titles }));
    s
}

fn fill(s: &mut Session, rows: usize, cols: usize, replicates: usize, cell: impl Fn(usize, usize, usize) -> Value) {
    let mut edits = Vec::new();
    for row in 0..rows {
        for col in 0..cols {
            for rep in 0..replicates {
                edits.push(json!({ "row": row, "col": col, "subcol": rep, "value": cell(row, col, rep) }));
            }
        }
    }
    ok_cmd(s, "table.setCells", json!({ "sheet_id": "d", "edits": edits }));
}

/// Run `command` for each `(id, params)`, on table `d` unless the parameters name another source.
fn run_all(s: &mut Session, command: &str, analyses: &[(&str, Value)]) {
    let mut broken = Vec::new();
    for (id, params) in analyses {
        let mut all = json!({ "sheet_id": id, "source_sheet_id": "d" });
        all.as_object_mut().unwrap().extend(params.as_object().unwrap().clone());
        if let Err(err) = s.execute(command, all) {
            broken.push(format!("{id}: {err}"));
        }
    }
    assert!(broken.is_empty(), "these must work before any edit:\n{}", broken.join("\n"));
}

/// Graph of table `d` with a bracket over comparison number `nth` of `result`.
fn graph(s: &mut Session, id: &str, kind: &str, bracket: Option<(&str, usize)>) {
    ok_cmd(s, "graph.create", json!({ "sheet_id": id, "data_sheet_id": "d", "kind": kind }));
    if let Some((result, nth)) = bracket {
        let cells = |label: &str| kind != "grouped_bar" || label.contains(" | ") || label.contains(':');
        let pair = rs(s, result).pairwise_comparisons.iter().filter(|c| cells(&c.label_a)).nth(nth).unwrap();
        let (a, b) = (pair.group_a, pair.group_b);
        ok_cmd(s, "graph.addComparisonBrackets", json!({ "sheet_id": id, "result_sheet_id": result, "group_a": a, "group_b": b }));
    }
}

/// Text on graph `id` that quotes one number of a result, such as `Carla mean {{result:desc:2:mean}}`.
fn quote(s: &mut Session, id: &str, text: &str) {
    ok_cmd(s, "graph.addAnnotation", json!({ "sheet_id": id, "kind": "text", "text": text, "x_pt": 40, "y_pt": 40 }));
}

/// A parameter fixed to a number of another result.
fn quoted_scalar(result: &str, key: &str, number: usize) -> Value {
    json!({ "ResultScalar": { "result_sheet_id": result, "parameter_key": key, "data_set_index": number } })
}

/// Blank rows and columns at every position, and every sort that `sorts` lists.
fn layout_edits(rows: usize, cols: usize, sorts: &[Value]) -> Vec<Edit> {
    let mut out: Vec<Edit> = sorts
        .iter()
        .map(|sort| {
            let mut params = json!({ "sheet_id": "d" });
            params.as_object_mut().unwrap().extend(sort.as_object().unwrap().clone());
            edit("table.sortRows", params)
        })
        .collect();
    out.extend((0..=rows).map(|row| edit("table.insertRows", json!({ "sheet_id": "d", "at_row": row, "count": 1 + row % 2 }))));
    out.extend((0..=cols).map(|col| edit("table.insertColumn", json!({ "sheet_id": "d", "at_col": col, "title": "New" }))));
    out.extend((0..cols).map(copied_column));
    out
}

fn by_column(cols: &[usize]) -> Vec<Value> {
    cols.iter().flat_map(|col| ["asc", "desc"].map(|direction| json!({ "col": col, "direction": direction }))).collect()
}

fn column_world() -> World {
    let mut s = table("column", &["Alfa", "Bravo", "Carla", "Delta", "Echo"], 7, 1);
    fill(&mut s, 7, 5, 1, |r, c, k| json!(value(r, [2, 0, 4, 1, 3][c], k)));
    let control = |column: usize| json!({ "kind": "one_way_anova", "multiplicity": "bonferroni", "control_column": column });
    run_all(
        &mut s,
        "stats.run",
        &[
            ("control", control(1)),
            // Dunnett's integral is slow, so the other controls use Bonferroni; both store the control the same way.
            ("dunnett-part", json!({ "kind": "one_way_anova", "multiplicity": "dunnett", "control_column": 3, "selected_data_sets": [0, 3, 4] })),
            ("tukey", json!({ "kind": "one_way_anova", "multiplicity": "tukey" })),
            ("pairs", json!({ "kind": "one_way_anova", "multiplicity": "bonferroni", "selected_pairs": [[0, 3], [2, 4]] })),
            ("dunn", json!({ "kind": "kruskal_wallis", "multiplicity": "dunn", "control_column": 2 })),
            ("rm", json!({ "kind": "rm_one_way_anova", "multiplicity": "bonferroni", "control_column": 3 })),
            ("friedman", json!({ "kind": "friedman", "multiplicity": "dunn", "control_column": 3 })),
            ("t", json!({ "kind": "unpaired_t", "selected_data_sets": [1, 3] })),
            ("paired", json!({ "kind": "paired_t", "selected_data_sets": [2, 4] })),
            ("desc", json!({ "kind": "descriptive_stats", "selected_data_sets": [2] })),
            ("bland", json!({ "kind": "bland_altman", "column_a": 1, "column_b": 3 })),
            ("roc", json!({ "kind": "roc", "selected_data_sets": [1, 4] })),
        ],
    );
    run_all(
        &mut s,
        "transform.run",
        &[
            ("log", json!({ "kind": "math", "y_transform": "log10" })),
            (
                "norm",
                json!({ "kind": "normalize", "zero_anchor": { "FixedValue": 0.0 }, "hundred_anchor": { "ControlColumnMean": { "column": 3 } } }),
            ),
            ("base", json!({ "kind": "remove_baseline", "baseline_columns": [1], "operation": "difference" })),
            ("part", json!({ "kind": "select_and_transform", "target_archetype": "Column", "selected_data_sets": [4, 1, 3] })),
            (
                "norm-quoted",
                json!({ "kind": "normalize", "zero_anchor": { "FixedValue": 0.0 }, "hundred_anchor": { "Hooked": quoted_scalar("desc", "mean", 2) } }),
            ),
        ],
    );
    run_all(
        &mut s,
        "stats.run",
        &[
            ("log-control", json!({ "source_sheet_id": "log", "kind": "one_way_anova", "multiplicity": "bonferroni", "control_column": 1 })),
            ("log-t", json!({ "source_sheet_id": "log", "kind": "unpaired_t", "selected_data_sets": [1, 3] })),
            ("norm-t", json!({ "source_sheet_id": "norm", "kind": "unpaired_t", "selected_data_sets": [1, 4] })),
            ("log-desc", json!({ "source_sheet_id": "log", "kind": "descriptive_stats", "selected_data_sets": [1, 3] })),
            ("part-control", json!({ "source_sheet_id": "part", "kind": "one_way_anova", "multiplicity": "bonferroni", "control_column": 1 })),
        ],
    );
    graph(&mut s, "g-control", "column", Some(("control", 2)));
    graph(&mut s, "g-tukey", "column", Some(("tukey", 4)));
    quote(&mut s, "g-control", "Carla mean {{result:desc:2:mean}}");
    quote(&mut s, "g-control", "Delta log mean {{result:log-desc:3:mean}}");
    let mut edits = layout_edits(7, 5, &by_column(&[0, 3]));
    edits.push(rename("table.setGroupTitles", json!({ "sheet_id": "d", "title": "Zulu" }), "Bravo", "Zulu"));
    edits.extend([exclude("col", 1), exclude("col", 3), filled_row(7)]);
    World { name: "column", base: s, edits }
}

/// Two columns and analyses that take both without naming them.
fn pair_world() -> World {
    let mut s = table("column", &["Alfa", "Bravo"], 9, 1);
    fill(&mut s, 9, 2, 1, |r, c, k| json!(value(r, [2, 0][c], k)));
    let kinds = [
        "unpaired_t",
        "welch_t",
        "paired_t",
        "mann_whitney",
        "wilcoxon",
        "bland_altman",
        "passing_bablok",
        "roc",
        "one_way_anova",
        "descriptive_stats",
    ];
    let analyses: Vec<(&str, Value)> = kinds.iter().map(|kind| (*kind, json!({ "kind": kind }))).collect();
    run_all(&mut s, "stats.run", &analyses);
    graph(&mut s, "g", "column", Some(("unpaired_t", 0)));
    let mut edits = layout_edits(9, 2, &by_column(&[0]));
    edits.push(rename("table.setGroupTitles", json!({ "sheet_id": "d", "title": "Zulu" }), "Bravo", "Zulu"));
    World { name: "pair", base: s, edits }
}

/// Row t tests that compare the first two data sets with replicates, or two halves of single columns.
fn row_test_world(kind: &'static str, titles: &[&str], replicates: usize) -> World {
    let cols = titles.len();
    let mut s = table(kind, titles, 4, replicates);
    ok_cmd(&mut s, "table.setRowTitles", json!({ "sheet_id": "d", "titles": ["Quartz", "Topaz", "Beryl", "Mica"] }));
    fill(&mut s, 4, cols, replicates, |r, c, k| json!(value(r, [2, 0, 3, 1][c], k)));
    run_all(&mut s, "stats.run", &[("rows", json!({ "kind": "multiple_row_t_tests" }))]);
    World { name: kind, base: s, edits: layout_edits(4, cols, &[]) }
}

/// X with one or two Y columns and analyses that take them without naming them.
fn small_xy_world(name: &'static str, titles: &[&str]) -> World {
    let cols = titles.len();
    let mut s = table("xy", titles, 9, 1);
    ok_cmd(&mut s, "table.setXCells", json!({ "sheet_id": "d", "start_row": 0, "values": [11, 12, 13, 14, 15, 16, 17, 18, 19] }));
    fill(&mut s, 9, cols, 1, |r, c, k| json!(value(r, [2, 0][c], k) + r as f64 * [0.4, 1.0][c]));
    run_all(
        &mut s,
        "stats.run",
        &[
            ("bland", json!({ "kind": "bland_altman" })),
            ("passing", json!({ "kind": "passing_bablok" })),
            ("passing-last", json!({ "kind": "passing_bablok", "x_column": 0, "y_column": cols })),
            ("correlation", json!({ "kind": "correlation_matrix" })),
        ],
    );
    run_all(&mut s, "fit.run", &[("line", json!({ "kind": "linear" })), ("curve", json!({ "kind": "quadratic" }))]);
    graph(&mut s, "g", "xy", None);
    let mut edits = layout_edits(9, cols, &[json!({ "by": "x", "direction": "desc" })]);
    edits.push(rename("table.setGroupTitles", json!({ "sheet_id": "d", "title": "Zulu" }), "Alfa", "Zulu"));
    World { name, base: s, edits }
}

fn grouped_world() -> World {
    let mut s = table("grouped", &["Alfa", "Bravo", "Carla", "Delta"], 4, 3);
    ok_cmd(&mut s, "table.setRowTitles", json!({ "sheet_id": "d", "titles": ["Quartz", "Topaz", "Beryl", "Mica"] }));
    fill(&mut s, 4, 4, 3, |r, c, k| json!(value([1, 3, 0, 2][r], [2, 0, 3, 1][c], k)));
    let two_way = |extra: Value| {
        let mut out = json!({ "kind": "two_way_anova" });
        out.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        out
    };
    run_all(
        &mut s,
        "stats.run",
        &[
            ("row-control", two_way(json!({ "multiplicity": "bonferroni", "control_column": 1 }))),
            ("tukey", two_way(json!({ "multiplicity": "tukey" }))),
            (
                "cells",
                two_way(
                    json!({ "multiplicity": "bonferroni", "comparison_family_mode": "preselected_pairs", "preselected_pairs": [[1, 6], [4, 15]] }),
                ),
            ),
            (
                "three-way",
                json!({ "kind": "three_way_anova", "multiplicity": "bonferroni", "comparison_family_mode": "preselected_pairs", "preselected_pairs": [[1, 11]] }),
            ),
            (
                "three-way-selected",
                json!({ "kind": "three_way_anova", "selected_data_sets": [0, 1, 2, 3], "multiplicity": "bonferroni", "comparison_family_mode": "preselected_pairs", "preselected_pairs": [[1, 11]] }),
            ),
            ("desc", json!({ "kind": "descriptive_stats", "selected_data_sets": [2] })),
            ("rows", json!({ "kind": "multiple_row_t_tests", "selected_data_sets": [1, 3] })),
        ],
    );
    run_all(&mut s, "transform.run", &[("log", json!({ "kind": "math", "y_transform": "log10" }))]);
    run_all(
        &mut s,
        "stats.run",
        &[
            ("log-control", json!({ "source_sheet_id": "log", "kind": "two_way_anova", "multiplicity": "bonferroni", "control_column": 1 })),
            ("log-tukey", json!({ "source_sheet_id": "log", "kind": "two_way_anova", "multiplicity": "tukey" })),
        ],
    );
    graph(&mut s, "g-tukey", "grouped_bar", Some(("tukey", 7)));
    let mut edits = layout_edits(4, 4, &[json!({ "by": "row_title", "direction": "asc" }), json!({ "by": "row_title", "direction": "desc" })]);
    edits.push(rename("table.setGroupTitles", json!({ "sheet_id": "d", "title": "Zulu" }), "Bravo", "Zulu"));
    edits.extend([exclude("row", 1), exclude("col", 1), filled_row(0), filled_row(4)]);
    World { name: "grouped", base: s, edits }
}

/// Fewer rows than columns, so that a control number names a column until rows are added.
fn wide_world() -> World {
    let mut s = table("grouped", &["Alfa", "Bravo", "Carla", "Delta"], 2, 3);
    ok_cmd(&mut s, "table.setRowTitles", json!({ "sheet_id": "d", "titles": ["Quartz", "Beryl"] }));
    fill(&mut s, 2, 4, 3, |r, c, k| json!(value(r, [2, 0, 3, 1][c], k)));
    run_all(&mut s, "transform.run", &[("log", json!({ "kind": "math", "y_transform": "log10" }))]);
    run_all(
        &mut s,
        "stats.run",
        &[
            ("last", json!({ "kind": "two_way_anova", "multiplicity": "bonferroni", "control_column": 3 })),
            ("third", json!({ "kind": "two_way_anova", "multiplicity": "bonferroni", "control_column": 2 })),
            ("log-last", json!({ "source_sheet_id": "log", "kind": "two_way_anova", "multiplicity": "bonferroni", "control_column": 3 })),
            ("tukey", json!({ "kind": "two_way_anova", "multiplicity": "tukey" })),
        ],
    );
    graph(&mut s, "g-tukey", "grouped_bar", Some(("tukey", 3)));
    let mut edits = layout_edits(2, 4, &[json!({ "by": "row_title", "direction": "asc" })]);
    edits.extend([exclude("row", 1), exclude("col", 3), filled_row(0), filled_row(1), filled_row(2)]);
    World { name: "wide", base: s, edits }
}

/// Response, Dose (4 levels), Age, Event, Site (2 levels), Weight.
fn variables_world() -> World {
    let rows = 32;
    let mut s = table("multiple_variables", &["Response", "Dose", "Age", "Event", "Site", "Weight"], rows, 1);
    let doses = ["Vehicle", "Lower", "Middle", "Upper"];
    let mut edits = Vec::new();
    for row in 0..rows {
        let dose = row % 4;
        let noise = |k: usize| ((row * 53 + k * 31 + row * row * 7) % 89) as f64 / 89.0;
        let cells = [
            json!(10.0 + [0.0, 4.0, 1.5, 6.0][dose] + 3.0 * noise(1)),
            json!(doses[dose]),
            json!(30.0 + 25.0 * noise(2)),
            json!(i32::from(noise(3) > 0.25)),
            json!(["North", "South"][(row / 4) % 2]),
            json!(60.0 + 20.0 * noise(4)),
        ];
        edits.extend(cells.into_iter().enumerate().map(|(col, value)| json!({ "row": row, "col": col, "value": value })));
    }
    ok_cmd(&mut s, "table.setCells", json!({ "sheet_id": "d", "edits": edits }));
    let km = |extra: Value| {
        let mut out = json!({ "kind": "kaplan_meier", "mv_time_column": 0, "mv_status_column": 3, "multiplicity": "bonferroni" });
        out.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        out
    };
    let ancova = |extra: Value| {
        let mut out = json!({ "kind": "ancova", "response_column": 0, "group_column": 1, "covariate_columns": [2] });
        out.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        out
    };
    run_all(
        &mut s,
        "stats.run",
        &[
            ("ancova", ancova(json!({ "multiplicity": "bonferroni", "control_column": 0 }))),
            ("ancova-pairs", ancova(json!({ "multiplicity": "bonferroni", "selected_pairs": [[0, 2], [1, 3]] }))),
            (
                "factorial",
                json!({ "kind": "two_way_anova", "multifactor_columns": [1, 4], "response_column": 0, "multiplicity": "bonferroni", "control_column": 0 }),
            ),
            (
                "factorial-cells",
                json!({ "kind": "two_way_anova", "multifactor_columns": [1, 4], "response_column": 0, "multiplicity": "bonferroni",
                        "comparison_family_mode": "preselected_pairs", "preselected_pairs": [[0, 5], [3, 6]] }),
            ),
            ("km", km(json!({ "mv_group_column": 1, "control_column": 0 }))),
            ("km-pairs", km(json!({ "mv_group_column": 1, "selected_pairs": [[0, 2], [1, 3]] }))),
            ("km-composite", km(json!({ "mv_group_columns": [1, 4], "control_column": 0 }))),
            ("site-t", json!({ "kind": "unpaired_t", "mv_group_column": 4, "mv_response_column": 0 })),
            (
                "glm",
                json!({ "kind": "glm", "family": "linear", "response_column": 0, "predictor_columns": [1, 2], "reference_levels": [[1, "Vehicle"]] }),
            ),
            ("glm-default", json!({ "kind": "glm", "family": "linear", "response_column": 0, "predictor_columns": [1, 2] })),
            (
                "cox",
                json!({ "kind": "cox_ph", "time_column": 0, "status_column": 3, "predictor_columns": [1, 2], "reference_levels": [[1, "Vehicle"]] }),
            ),
            ("manova", json!({ "kind": "manova", "group_column": 1, "response_columns": [0, 2, 5] })),
            ("desc", json!({ "kind": "descriptive_stats", "selected_data_sets": [2] })),
            ("bland", json!({ "kind": "bland_altman", "column_a": 2, "column_b": 5 })),
        ],
    );
    let fit = |extra: Value| {
        let mut out = json!({ "kind": "straight_line", "mv_group_columns": [1], "mv_x_columns": [2], "mv_y_column": 0 });
        out.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        out
    };
    run_all(
        &mut s,
        "fit.run",
        &[
            (
                "curves",
                fit(
                    json!({ "parameter_contrasts": { "family": { "VsControl": { "control_dataset_index": 0 } }, "adjustment": "Holm", "prefer_profile_ci": false } }),
                ),
            ),
            ("curves-plain", fit(json!({}))),
            ("curve-constants", fit(json!({ "parameter_rules": [{ "name": "Slope", "scope": { "PerDatasetConstant": [[0, 0.1], [2, 0.4]] } }] }))),
        ],
    );
    run_all(
        &mut s,
        "stats.run",
        &[
            ("risks", json!({ "kind": "competing_risks", "time_column": 0, "status_column": 3, "group_column": 1 })),
            ("site-yuen", json!({ "kind": "yuen_t", "mv_group_column": 4, "mv_response_column": 0 })),
        ],
    );
    graph(&mut s, "g", "column", None);
    quote(&mut s, "g", "Age mean {{result:desc:2:mean}}");
    quote(&mut s, "g", "Vehicle slope {{result:curves-plain:0:Slope}}");
    quote(&mut s, "g", "Middle slope {{result:curves:2:Slope}}");
    quote(&mut s, "g", "Lower events {{result:risks:1:Primary events}}");
    quote(&mut s, "g", "South trimmed mean {{result:site-yuen:1:TrimmedMean}}");
    let mut edits = layout_edits(0, 6, &by_column(&[0, 1, 2]));
    edits.extend([1, 17, 32].map(|row| edit("table.insertRows", json!({ "sheet_id": "d", "at_row": row, "count": 1 }))));
    for order in ["alphabetical", "entry_order"] {
        edits.push(edit("table.setCategoricalOrder", json!({ "sheet_id": "d", "title": "Dose", "order": order })));
    }
    for levels in [["Upper", "Vehicle", "Middle", "Lower"], ["Lower", "Middle", "Upper", "Vehicle"]] {
        edits.push(edit("table.setCategoricalOrder", json!({ "sheet_id": "d", "title": "Dose", "levels": levels })));
    }
    edits.push(edit("table.setCategoricalOrder", json!({ "sheet_id": "d", "title": "Site", "levels": ["South", "North"] })));
    edits.push(rename("table.recodeLevels", json!({ "sheet_id": "d", "title": "Dose", "mappings": { "Vehicle": "Zulu" } }), "Vehicle", "Zulu"));
    edits.push(rename("table.recodeLevels", json!({ "sheet_id": "d", "title": "Dose", "mappings": { "Middle": "Amber" } }), "Middle", "Amber"));
    edits.extend(["Vehicle", "Middle"].map(|level| Edit {
        command: "table.excludeCells",
        params: json!({ "level": level }),
        renames: Vec::new(),
        effect: Effect::ExcludeAndRestore,
    }));
    World { name: "variables", base: s, edits }
}

fn xy_world() -> World {
    let mut s = table("xy", &["Alfa", "Bravo", "Carla", "Delta"], 8, 1);
    ok_cmd(&mut s, "table.setXCells", json!({ "sheet_id": "d", "start_row": 0, "values": [1, 2, 3, 4, 5, 6, 7, 8] }));
    fill(&mut s, 8, 4, 1, |r, c, k| json!(value(r, [2, 0, 3, 1][c], k) + r as f64 * [0.4, 1.0, 0.2, 0.7][c]));
    run_all(&mut s, "fit.run", &[("line", json!({ "kind": "linear", "selected_data_sets": [1, 3] })), ("lines", json!({ "kind": "linear" }))]);
    run_all(
        &mut s,
        "stats.run",
        &[
            ("ancova", json!({ "kind": "ancova", "multiplicity": "bonferroni", "control_column": 1 })),
            ("desc", json!({ "kind": "descriptive_stats", "selected_data_sets": [3] })),
            ("bland", json!({ "kind": "bland_altman", "column_a": 1, "column_b": 3 })),
            ("bland-xy-y2", json!({ "kind": "bland_altman", "xy_compare_x_vs_y": true, "xy_y_column": 2 })),
            ("passing", json!({ "kind": "passing_bablok", "x_column": 0, "y_column": 2 })),
        ],
    );
    run_all(
        &mut s,
        "transform.run",
        &[
            ("log", json!({ "kind": "math", "y_transform": "log10" })),
            (
                "norm",
                json!({ "kind": "normalize", "zero_anchor": { "FixedValue": 0.0 }, "hundred_anchor": { "ControlColumnMean": { "column": 3 } } }),
            ),
            ("base", json!({ "kind": "remove_baseline", "baseline_columns": [2], "operation": "difference" })),
        ],
    );
    let fixed_slope = json!([{ "name": "Slope", "scope": { "HookedConstant": quoted_scalar("line", "Slope", 1) } }]);
    run_all(
        &mut s,
        "fit.run",
        &[
            ("log-line", json!({ "source_sheet_id": "log", "kind": "linear", "selected_data_sets": [2] })),
            ("curves", json!({ "kind": "straight_line" })),
            ("quoted-slope", json!({ "kind": "straight_line", "selected_data_sets": [3], "parameter_rules": fixed_slope })),
        ],
    );
    graph(&mut s, "g", "xy", None);
    quote(&mut s, "g", "Delta slope {{result:line:3:Slope}}");
    quote(&mut s, "g", "Carla log slope {{result:log-line:2:Slope}}");
    quote(&mut s, "g", "Bravo curve slope {{result:curves:1:Slope [DS2]}}");
    ok_cmd(&mut s, "graph.setRegressionOverlay", json!({ "sheet_id": "g", "series_index": 3, "result_sheet_id": "line", "data_set_index": 3 }));
    let mut edits = layout_edits(8, 4, &[json!({ "by": "x", "direction": "desc" }), json!({ "col": 2, "direction": "asc" })]);
    edits.push(rename("table.setGroupTitles", json!({ "sheet_id": "d", "title": "Zulu" }), "Bravo", "Zulu"));
    edits.extend([exclude("col", 1), exclude("col", 3)]);
    World { name: "xy", base: s, edits }
}

fn survival_world() -> World {
    let mut s = table("survival", &["Alfa", "Bravo", "Carla", "Delta"], 24, 1);
    let times: Vec<f64> = (0..24).map(|r| value(r, r % 4, 0)).collect();
    ok_cmd(&mut s, "table.setXCells", json!({ "sheet_id": "d", "start_row": 0, "values": times }));
    let events: Vec<Value> = (0..24).map(|r| json!({ "row": r, "col": r % 4, "value": i32::from(r % 5 != 4) })).collect();
    ok_cmd(&mut s, "table.setCells", json!({ "sheet_id": "d", "edits": events }));
    let km = |extra: Value| {
        let mut out = json!({ "kind": "kaplan_meier", "multiplicity": "bonferroni" });
        out.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        out
    };
    run_all(
        &mut s,
        "stats.run",
        &[
            ("km", km(json!({ "control_column": 1 }))),
            ("km-pairs", km(json!({ "selected_pairs": [[0, 2], [1, 3]] }))),
            ("km-part", km(json!({ "selected_data_sets": [1, 2, 3], "control_column": 2 }))),
            ("km-two", json!({ "kind": "kaplan_meier", "selected_data_sets": [1, 3] })),
        ],
    );
    graph(&mut s, "g", "survival", None);
    let mut edits = layout_edits(5, 4, &[json!({ "by": "x", "direction": "desc" }), json!({ "by": "x", "direction": "asc" })]);
    edits.push(rename("table.setGroupTitles", json!({ "sheet_id": "d", "title": "Zulu" }), "Bravo", "Zulu"));
    edits.push(exclude("col", 1));
    World { name: "survival", base: s, edits }
}

fn contingency_world() -> World {
    let mut s = table("contingency", &["Sick", "Well"], 2, 1);
    ok_cmd(&mut s, "table.setRowTitles", json!({ "sheet_id": "d", "titles": ["Quartz", "Beryl"] }));
    fill(&mut s, 2, 2, 1, |r, c, _| json!([[12, 30], [25, 14]][r][c]));
    run_all(
        &mut s,
        "stats.run",
        &[
            ("fisher", json!({ "kind": "fisher_exact" })),
            ("nnt", json!({ "kind": "fisher_exact", "nnt_treatment_row": 1, "nnt_outcome_column": 0 })),
            ("chi", json!({ "kind": "chi_square" })),
        ],
    );
    let mut edits = layout_edits(2, 2, &[json!({ "by": "row_title", "direction": "asc" }), json!({ "by": "row_title", "direction": "desc" })]);
    // A third column turns Fisher's exact test into a simulation, whose P value varies with the row order.
    edits.retain(|e| e.effect != Effect::CopiedColumn);
    World { name: "contingency", base: s, edits }
}

/// What a reader learns from one result or graph: names with their numbers, never positions.
#[derive(Clone, Debug, PartialEq)]
enum Seen {
    /// Text that must be equal, with numbers that must agree within rounding.
    Facts(BTreeMap<String, Vec<f64>>),
    Failed(String),
}

fn column_name(doc: &ProjectDocument, sheet: &SheetId, col: usize) -> String {
    let data = doc.data_sheet(sheet).or_else(|| doc.result_sheet(sheet).and_then(|r| r.analyzable_data.as_ref()));
    data.and_then(|d| d.archetype.column_title(col)).map_or_else(|| format!("missing column {col}"), str::to_owned)
}

fn result_facts(doc: &ProjectDocument, res: &ResultSheet) -> Seen {
    if let ResultStatus::Failed { message, .. } = &res.status {
        return Seen::Failed(message.clone());
    }
    let mut facts: BTreeMap<String, Vec<f64>> = BTreeMap::new();
    for c in &res.pairwise_comparisons {
        // Reordered levels may swap the two sides, which only turns the sign around.
        let (a, b, sign) = if c.label_a <= c.label_b { (&c.label_a, &c.label_b, 1.0) } else { (&c.label_b, &c.label_a, -1.0) };
        facts.entry(format!("difference: {a} minus {b}")).or_default().push(sign * c.estimate_diff.unwrap_or(f64::NAN));
        facts.entry(format!("P: {a} and {b}")).or_default().push(c.raw_p_or_q);
    }
    let source = res.analysis.source_sheet_id.as_ref();
    for label in res.tabs.iter().filter(|tab| tab.id == "curve_parameter_contrasts").flat_map(|tab| &tab.row_labels) {
        facts.insert(format!("contrast {label}"), Vec::new());
    }
    // These numbers count groups, not columns.
    let by_column = source.filter(|_| match &res.analysis.kind {
        AnalysisKind::Survival(_) | AnalysisKind::CompetingRisks(_) => false,
        AnalysisKind::TwoGroupComparison(two) => two.mv_group_column.is_none(),
        AnalysisKind::NonlinearRegression(fit) => fit.mv_group_columns.is_empty(),
        _ => true,
    });
    for entry in &res.scalars {
        // Durbin-Watson is about the order of the rows.
        // The leading contrast is whichever comes first.
        if ["Durbin", "contrast_leading"].iter().any(|prefix| entry.key.starts_with(prefix)) {
            continue;
        }
        // Turning the two groups around swaps the limits of their difference.
        if by_column.is_none() && ["CILower", "CIUpper"].contains(&entry.key.as_str()) {
            continue;
        }
        let column = by_column.zip(entry.data_set_index).map(|(sheet, col)| column_name(doc, sheet, col));
        if column.as_deref() == Some("New") {
            continue;
        }
        let of = column.map_or_else(String::new, |name| format!(" of {name}"));
        // Reordered levels may turn a sign around; the comparisons above check the direction.
        // `[DS2]` is the position of a curve.
        let key = entry.key.split(" [DS").next().unwrap_or_default();
        facts.entry(format!("{key}{of}")).or_default().push(entry.value.abs());
    }
    if let Some(data) = &res.analyzable_data {
        for col in 0..data.archetype.column_count() {
            let mut values = Vec::new();
            for row in 0..data.archetype.row_count() {
                for rep in 0..3 {
                    values.extend(data.cell(CellCoord::new(row, col, rep)).and_then(|cell| cell.active_number()));
                }
            }
            if !values.is_empty() {
                facts.insert(format!("column {}", column_name(doc, &res.id, col)), values);
            }
        }
    }
    for values in facts.values_mut() {
        values.sort_by(f64::total_cmp);
    }
    Seen::Facts(facts)
}

fn graph_facts(doc: &ProjectDocument, graph: &GraphSheet) -> Seen {
    let mut facts = BTreeMap::new();
    for series in &graph.spec.series {
        let name = column_name(doc, &series.source_sheet_id, series.data_set_index);
        if let Some(overlay) = &series.regression_overlay {
            facts.insert(format!("{name} shows the fit of {}", overlay.result_sheet_id), Vec::new());
        }
        if name != "New" {
            facts.insert(format!("series {name}"), Vec::new());
        }
    }
    for bracket in &graph.spec.comparisons {
        let Some(res) = doc.result_sheet(&bracket.result_sheet_id) else { continue };
        if matches!(res.status, ResultStatus::Failed { .. }) {
            facts.insert(String::from("bracket on a failed result"), Vec::new());
            continue;
        }
        let pair = BTreeSet::from([bracket.group_a, bracket.group_b]);
        let named = res.pairwise_comparisons.iter().find(|c| BTreeSet::from([c.group_a, c.group_b]) == pair);
        let names = named.map_or_else(
            || String::from("nothing"),
            |c| BTreeSet::from([c.label_a.as_str(), c.label_b.as_str()]).into_iter().collect::<Vec<_>>().join(" and "),
        );
        facts.insert(format!("bracket over {names}"), named.map(|c| c.raw_p_or_q).into_iter().collect());
    }
    for annotation in &graph.spec.annotations {
        let GraphAnnotation::TextBox { markdown, .. } = annotation else { continue };
        let name = markdown.split("{{").next().unwrap_or_default().trim();
        facts.insert(format!("text {name}"), extract_template_hooks(markdown).iter().filter_map(|hook| quoted_value(doc, hook)).collect());
    }
    Seen::Facts(facts)
}

/// The number that `hook` quotes.
fn quoted_value(doc: &ProjectDocument, hook: &HookSource) -> Option<f64> {
    let HookSource::ResultScalar { result_sheet_id, parameter_key, data_set_index } = hook else { return None };
    let scalars = &doc.result_sheet(result_sheet_id)?.scalars;
    scalars.iter().find(|s| s.key.eq_ignore_ascii_case(parameter_key) && s.data_set_index == *data_set_index).map(|s| s.value)
}

fn look(s: &Session) -> BTreeMap<String, Seen> {
    let doc = s.document();
    let results = doc.result_sheets.iter().map(|r| (r.id.to_string(), result_facts(doc, r)));
    let graphs = doc.graph_sheets.iter().map(|g| (g.id.to_string(), graph_facts(doc, g)));
    results.chain(graphs).collect()
}

/// `seen` with the names that an edit gave.
fn renamed(seen: &BTreeMap<String, Seen>, renames: &[(&str, &str)]) -> BTreeMap<String, Seen> {
    let mut out = seen.clone();
    for (old, new) in renames {
        for facts in out.values_mut() {
            let Seen::Facts(map) = facts else { continue };
            let mut moved: BTreeMap<String, Vec<f64>> = BTreeMap::new();
            for (name, values) in std::mem::take(map) {
                // The words of a graph text are the user's own.
                let mut name = if name.starts_with("text ") { name } else { name.replace(old, new) };
                let mut values = values;
                // The two sides of a comparison are named in alphabetical order.
                for (prefix, between) in [("difference: ", " minus "), ("P: ", " and "), ("bracket over ", " and ")] {
                    let pair = name.strip_prefix(prefix).and_then(|pair| pair.split_once(between)).map(|(a, b)| (a.to_owned(), b.to_owned()));
                    if let Some((a, b)) = pair.filter(|(a, b)| a > b) {
                        name = format!("{prefix}{b}{between}{a}");
                        if prefix == "difference: " {
                            values.iter_mut().for_each(|v| *v = -*v);
                        }
                    }
                }
                values.sort_by(f64::total_cmp);
                moved.insert(name, values);
            }
            *map = moved;
        }
    }
    out
}

fn close(a: f64, b: f64) -> bool {
    (a.is_nan() && b.is_nan()) || a == b || (a - b).abs() <= 1e-6 * a.abs().max(b.abs()).max(1e-3)
}

/// The first difference between two looks at one result, or `None`.
fn difference(before: &Seen, after: &Seen) -> Option<String> {
    match (before, after) {
        (Seen::Facts(before), Seen::Facts(after)) => {
            let missing: Vec<&String> = before.keys().filter(|k| !after.contains_key(*k)).collect();
            let extra: Vec<&String> = after.keys().filter(|k| !before.contains_key(*k)).collect();
            if !missing.is_empty() || !extra.is_empty() {
                return Some(format!("lost {:?}, gained {:?}", &missing[..missing.len().min(4)], &extra[..extra.len().min(4)]));
            }
            before.iter().find_map(|(name, old)| {
                let new = &after[name];
                let same = old.len() == new.len() && old.iter().zip(new).all(|(a, b)| close(*a, *b));
                (!same).then(|| format!("{name}: {old:?} became {new:?}"))
            })
        }
        // A failure is a correct answer when it names the blank column, or clearly explains
        // grouped three-way ANOVA's structural 4-column requirement (F6).
        (Seen::Facts(_), Seen::Failed(message)) => {
            let acceptable =
                message.contains("New") || (message.contains("requires exactly 4 columns") && message.contains("explicitly select 4 columns"));
            (!acceptable).then(|| format!("now fails: {message}"))
        }
        _ => None,
    }
}

fn describe(edits: &[Edit]) -> String {
    edits.iter().map(|e| format!("{} {}", e.command, e.params)).collect::<Vec<_>>().join("; ")
}

/// Apply one edit. A refused edit changes nothing, which is also a correct answer.
fn apply(s: &mut Session, e: &Edit) -> bool {
    let mut params = e.params.clone();
    if let ("table.setGroupTitles", [(old, _)]) = (e.command, e.renames.as_slice()) {
        let table = &ds(s, "d").archetype;
        let Some(col) = (0..table.column_count()).find(|col| table.column_title(*col) == Some(*old)) else { return false };
        params["col"] = json!(col);
    }
    if s.execute(e.command, params).is_err() {
        return false;
    }
    if e.effect == Effect::FilledRow {
        let row = e.params["at_row"].as_u64().unwrap() as usize;
        let table = &ds(s, "d").archetype;
        // Untitled rows are named by position, so the new row needs a name of its own.
        let mut titles: Vec<String> = table.row_titles().to_vec();
        titles.resize(table.row_count(), String::new());
        titles[row] = format!("Extra {}", table.row_count());
        let reps = subcolumns(s);
        let cells: Vec<Value> = (0..table.column_count())
            .filter(|col| table.column_title(*col) != Some("New"))
            .flat_map(|col| (0..reps).map(move |rep| json!({ "row": row, "col": col, "subcol": rep, "value": 3.0 + value(row + 5, col, rep) })))
            .collect();
        ok_cmd(s, "table.setRowTitles", json!({ "sheet_id": "d", "titles": titles }));
        ok_cmd(s, "table.setCells", json!({ "sheet_id": "d", "edits": cells }));
    }
    true
}

/// Exclude or include all values of the row or column that `params` names.
fn set_excluded(s: &mut Session, params: &Value, excluded: bool) {
    let table = &ds(s, "d").archetype;
    let (rows, cols) = (table.row_count(), table.column_count());
    if let Some(level) = params.get("level").and_then(Value::as_str) {
        // All responses of one dose; both columns are found by name because edits move them.
        let named = |name: &str| (0..cols).find(|col| table.column_title(*col) == Some(name)).unwrap();
        let (response, dose) = (named("Response"), named("Dose"));
        let holds = |row: &usize| cell_val(s, "d", *row, dose, 0).is_some_and(|c| c.value == CellValue::Text(level.to_owned()));
        let cells: Vec<Value> = (0..rows).filter(holds).map(|row| json!({ "row": row, "col": response })).collect();
        if !cells.is_empty() {
            ok_cmd(s, "table.excludeCells", json!({ "sheet_id": "d", "cells": cells, "excluded": excluded }));
        }
        return;
    }
    let line = |axis: &str| params.get(axis).and_then(Value::as_u64).map(|at| at as usize);
    let (rows, cols) = match (line("row"), line("col")) {
        (Some(row), _) => (row..row + 1, 0..cols),
        (_, Some(col)) => (0..rows, col..col + 1),
        _ => (0..0, 0..0),
    };
    let reps = subcolumns(s);
    let cells: Vec<Value> =
        rows.flat_map(|row| cols.clone().flat_map(move |col| (0..reps).map(move |rep| json!({ "row": row, "col": col, "subcol": rep })))).collect();
    ok_cmd(s, "table.excludeCells", json!({ "sheet_id": "d", "cells": cells, "excluded": excluded }));
}

fn subcolumns(s: &Session) -> usize {
    (0..3).filter(|rep| ds(s, "d").cell(CellCoord::new(0, 0, *rep)).is_some()).count()
}

/// Comparisons in `after` that `before` did not have.
fn new_comparisons(before: &Seen, after: &Seen) -> Option<String> {
    let (Seen::Facts(before), Seen::Facts(after)) = (before, after) else { return None };
    let gained: Vec<&String> = after.keys().filter(|k| (k.starts_with("P: ") || k.starts_with("contrast ")) && !before.contains_key(*k)).collect();
    (!gained.is_empty()).then(|| format!("without that data it compares {:?}", &gained[..gained.len().min(4)]))
}

/// Comparisons and brackets in `before` that `after` lost, or a failure.
fn lost_comparisons(before: &Seen, after: &Seen) -> Option<String> {
    match (before, after) {
        (Seen::Facts(before), Seen::Facts(after)) => {
            let named = |k: &&String| {
                k.starts_with("text ") || k.starts_with("P: ") || k.starts_with("contrast ") || k.starts_with("bracket ") || k.starts_with("series ")
            };
            let lost: Vec<&String> = before.keys().filter(named).filter(|k| !after.contains_key(*k)).collect();
            let now: Vec<&String> = after.keys().filter(named).filter(|k| !before.contains_key(*k)).collect();
            (!lost.is_empty()).then(|| format!("with more data it lost {:?}, gained {:?}", &lost[..lost.len().min(4)], &now[..now.len().min(4)]))
        }
        _ => difference(before, after),
    }
}

fn compare_all(before: &BTreeMap<String, Seen>, after: &BTreeMap<String, Seen>, by: fn(&Seen, &Seen) -> Option<String>) -> Vec<(String, String)> {
    let compare = |(id, before): (&String, &Seen)| {
        let problem = after.get(id).map_or_else(|| Some(String::from("is gone")), |after| by(before, after))?;
        Some((id.clone(), problem))
    };
    before.iter().filter_map(compare).collect()
}

/// Apply `edits` in order and list every result or graph that no longer says the same.
fn check(world: &World, edits: &[Edit]) -> Vec<(String, String)> {
    let mut s = Session::from_document(world.base.document().clone());
    let mut expected = look(&s);
    for (step, e) in edits.iter().enumerate() {
        let mut wrong = Vec::new();
        if e.effect == Effect::ExcludeAndRestore {
            set_excluded(&mut s, &e.params, true);
            wrong = compare_all(&expected, &look(&s), new_comparisons);
            set_excluded(&mut s, &e.params, false);
        } else if apply(&mut s, e) {
            expected = renamed(&expected, &e.renames);
        }
        let now = look(&s);
        if matches!(e.effect, Effect::FilledRow | Effect::CopiedColumn) {
            wrong.extend(compare_all(&expected, &now, lost_comparisons));
            expected = now;
        } else {
            wrong.extend(compare_all(&expected, &now, difference));
        }
        if !wrong.is_empty() {
            let steps = describe(&edits[..=step]);
            return wrong.into_iter().map(|(id, problem)| (id, format!("{steps} -> {problem}"))).collect();
        }
    }
    Vec::new()
}

/// Every single edit, then random sequences. Reports the first case for each result or graph.
///
/// `known` lists open findings as `(result, finding)`. Each must still show, so that a fix removes it here.
fn guard(world: &World, known: &[(&str, &str)]) {
    let mut sequences: Vec<Vec<Edit>> = world.edits.iter().map(|e| vec![e.clone()]).collect();
    let mut state = 0x9E37_79B9_u64;
    for _ in 0..SEQUENCES {
        let sequence = (0..SEQUENCE_LENGTH).map(|_| {
            state = state.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            world.edits[(state >> 33) as usize % world.edits.len()].clone()
        });
        sequences.push(sequence.collect());
    }
    let mut first: BTreeMap<String, (usize, String)> = BTreeMap::new();
    for sequence in &sequences {
        for (id, problem) in check(world, sequence) {
            first.entry(id).or_insert((0, problem)).0 += 1;
        }
    }
    println!("{}: {} edit sequences on {} results and graphs", world.name, sequences.len(), look(&world.base).len());
    for (id, finding) in known {
        assert!(first.remove(*id).is_some(), "{} / {id}: {finding} no longer shows; remove it from the known findings", world.name);
    }
    let report: Vec<String> = first.iter().map(|(id, (count, problem))| format!("{} / {id} ({count} cases): {problem}", world.name)).collect();
    assert!(report.is_empty(), "{} results or graphs changed their meaning:\n{}", report.len(), report.join("\n"));
}

#[test]
fn layout_edits_keep_what_a_column_table_compares() {
    guard(&column_world(), &[]);
}

#[test]
fn layout_edits_keep_what_a_pair_table_compares() {
    guard(&pair_world(), &[]);
}

#[test]
fn layout_edits_keep_what_row_tests_compare() {
    guard(&row_test_world("grouped", &["Alfa", "Bravo"], 3), &[]);
    guard(&row_test_world("column", &["Alfa", "Bravo", "Carla", "Delta"], 1), &[]);
}

#[test]
fn layout_edits_keep_what_a_small_xy_table_compares() {
    guard(&small_xy_world("one Y", &["Alfa"]), &[]);
}

#[test]
fn layout_edits_keep_what_a_two_y_table_compares() {
    guard(&small_xy_world("two Y", &["Alfa", "Bravo"]), &[]);
}

#[test]
fn layout_edits_keep_what_a_grouped_table_compares() {
    guard(&grouped_world(), &[]);
}

#[test]
fn layout_edits_keep_what_a_wide_table_compares() {
    guard(&wide_world(), &[]);
}

#[test]
fn layout_edits_keep_what_a_variables_table_compares() {
    guard(&variables_world(), &[]);
}

#[test]
fn layout_edits_keep_what_a_xy_table_compares() {
    guard(&xy_world(), &[]);
}

#[test]
fn layout_edits_keep_what_a_survival_table_compares() {
    guard(&survival_world(), &[]);
}

#[test]
fn layout_edits_keep_what_a_contingency_table_compares() {
    guard(&contingency_world(), &[]);
}

/// Frozen results keep their numbers under the same names, and so do graphs that show them.
#[test]
fn layout_edits_keep_what_frozen_results_say() {
    let mut wrong = Vec::new();
    for (world, frozen) in [
        (column_world(), &["control", "tukey", "dunn", "t", "desc"][..]),
        (xy_world(), &["line", "lines", "curves", "desc"][..]),
        (survival_world(), &["km", "km-pairs"][..]),
        (variables_world(), &["desc", "curves-plain", "curves", "risks", "site-yuen"][..]),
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
    let mut s = column_world().base;
    ok_cmd(&mut s, "sheet.freeze", json!({ "sheet_id": "control" }));
    assert_eq!(drawn(&mut s), 1, "Bravo and Delta");
    ok_cmd(&mut s, "table.insertColumn", json!({ "sheet_id": "d", "at_col": 2, "title": "New" }));
    assert_eq!(drawn(&mut s), 1, "Bravo and Delta after the insert");
}

/// Undo brings back the quotes and the data together, also after a one-cell edit that reorders groups.
#[test]
fn undo_restores_quoted_numbers_with_the_groups() {
    let mut s = variables_world().base;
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

/// F9, F10, F12, F17, F18: grouped & multi-response MV curve fits keep their selected curves,
/// control curves, fitted-equation annotations, and `" | "` level names across column inserts
/// and level reorders, and reject silent `mv_group_columns` changes when a control is inherited.
#[test]
fn grouped_and_multi_response_curve_fits_keep_their_curves_across_edits() {
    // F9 + F12 + F18 on variables_world: selected_data_sets, ModelEquation, and updateParams guard.
    let mut s = variables_world().base;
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
    // Attach a ModelEquation annotation for curve 1 (Lower) to graph `g`.
    {
        let mut doc = s.document().clone();
        let gs = doc.graph_sheet_mut(&SheetId::new("g")).unwrap();
        gs.spec.annotations.push(curvebook_doc::GraphAnnotation::ModelEquation {
            result_sheet_id: SheetId::new("curves-sel"),
            data_set_index: 1,
            mode: curvebook_doc::EquationDisplayMode::Substituted,
            bounds_pt: curvebook_doc::RectPt::new(10.0, 10.0, 120.0, 24.0),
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
                curvebook_doc::GraphAnnotation::ModelEquation { result_sheet_id, data_set_index, .. } if result_sheet_id.as_str() == "curves-sel" => {
                    Some(*data_set_index)
                }
                _ => None,
            })
            .unwrap()
    };
    let before = look(&s);
    assert_eq!(eq_idx(&s), 1);

    // Column insert at 0 must NOT shift curve-indexed selected_data_sets or ModelEquation (F9, F18).
    ok_cmd(&mut s, "table.insertColumn", json!({ "sheet_id": "d", "at_col": 0, "title": "New" }));
    assert_eq!(s.document().result_sheet(&SheetId::new("curves-sel")).unwrap().analysis.selected_data_sets, vec![0, 1, 2]);
    assert_eq!(eq_idx(&s), 1);
    assert_eq!(compare_all(&before, &look(&s), difference), Vec::new());

    // Level reorder moves selected_data_sets, control_dataset_index, and ModelEquation together (F9, F18).
    ok_cmd(&mut s, "table.setCategoricalOrder", json!({ "sheet_id": "d", "title": "Dose", "levels": ["Upper", "Middle", "Lower", "Vehicle"] }));
    assert_eq!(eq_idx(&s), 2, "Lower moved from 1 to 2");
    assert_eq!(compare_all(&before, &look(&s), difference), Vec::new());

    // F12: changing mv_group_columns without updating inherited contrasts is rejected.
    assert!(
        s.execute("analysis.updateParams", json!({ "sheet_id": "curves-sel", "mv_group_columns": [5] })).is_err(),
        "changing mv_group_columns with inherited VsControl must be rejected"
    );

    // F10: multi-response curve fit (`mv_y_columns: [0, 5]`) keeps its control after level reorder.
    let mut sm = variables_world().base;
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

    // F17: group names containing " | " keep their control across level reorder.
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

/// F11, F20, F21, F22, F29, F30, F31, F34, F35, F37, F38, F39, F41, F47: targeted invariants.
#[test]
fn followup_table_edit_findings_stay_on_the_same_groups() {
    // F11: multiple_row_t_tests on a 5-column table keeps its original columns when a 6th column is appended and filled.
    let mut s = column_world().base;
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
    let mut s21 = column_world().base;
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
    let mut s22 = grouped_world().base;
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
    let mut s29 = column_world().base;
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
    let mut s38 = xy_world().base;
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
        let curvebook_doc::TableArchetype::Xy(xy) = &az.archetype else { panic!("expected xy") };
        xy.data_sets[0].cells.iter().find_map(|row| row[0].active_number()).unwrap()
    };
    let v_before = first_val(&s38);
    ok_cmd(&mut s38, "table.insertRows", json!({ "sheet_id": "d", "at_row": 0, "count": 1 }));
    let v_after = first_val(&s38);
    assert!((v_before - v_after).abs() < 1e-12, "F38: blank row changed baseline from {v_before} to {v_after}");

    // F41: renaming a row updates VolcanoSpec::pinned_labels on downstream graphs.
    let mut s41 = grouped_world().base;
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
    assert_eq!(s47.document().result_sheet(&SheetId::new("n-res")).unwrap().status, curvebook_doc::ResultStatus::UpToDate);
}
