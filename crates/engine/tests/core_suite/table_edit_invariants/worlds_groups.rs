//! Group, Column, Grouped, Contingency, Nested, and Parts-of-Whole table layout-edit worlds,
//! plus `F2` (`RunBlocked` one-way ANOVA missing-control regression).

use super::*;

pub(super) fn column_world() -> World {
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
pub(super) fn pair_world() -> World {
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

pub(super) fn grouped_world() -> World {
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

pub(super) fn contingency_world() -> World {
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

/// Nested table covering `nested_anova` (unselected, vs-control, selected) and `nested_t`.
pub(super) fn nested_world() -> World {
    let mut s = table("nested", &["Alfa", "Bravo", "Carla", "Delta"], 4, 3);
    fill(&mut s, 4, 4, 3, |r, c, k| json!(value(r, [2, 0, 3, 1][c], k)));
    run_all(
        &mut s,
        "stats.run",
        &[
            ("nest-all", json!({ "kind": "nested_anova", "multiplicity": "bonferroni", "control_column": 1 })),
            ("nest-sel", json!({ "kind": "nested_anova", "selected_data_sets": [1, 2, 3], "multiplicity": "bonferroni", "control_column": 2 })),
            ("nest-t", json!({ "kind": "nested_t", "selected_data_sets": [1, 3] })),
        ],
    );
    let mut edits = layout_edits(4, 4, &[]);
    edits.push(rename("table.setGroupTitles", json!({ "sheet_id": "d", "title": "Zulu" }), "Bravo", "Zulu"));
    edits.push(exclude("col", 1));
    World { name: "nested", base: s, edits }
}

/// Parts-of-Whole table covering goodness-of-fit chi-square and fraction-of-total across row edits.
pub(super) fn parts_of_whole_world() -> World {
    let mut s = table("parts_of_whole", &["Counts"], 4, 1);
    ok_cmd(&mut s, "table.setRowTitles", json!({ "sheet_id": "d", "titles": ["Quartz", "Topaz", "Beryl", "Mica"] }));
    fill(&mut s, 4, 1, 1, |r, _, _| json!([18.0, 27.0, 35.0, 20.0][r]));
    run_all(&mut s, "stats.run", &[("chi", json!({ "kind": "chi_square" }))]);
    run_all(&mut s, "transform.run", &[("frac", json!({ "kind": "fraction_of_total", "denominator": "column_total", "output_percent": true }))]);
    graph(&mut s, "g-pow", "parts_of_whole", None);
    let edits = vec![
        edit("table.sortRows", json!({ "sheet_id": "d", "by": "row_title", "direction": "asc" })),
        edit("table.sortRows", json!({ "sheet_id": "d", "by": "row_title", "direction": "desc" })),
        edit("table.insertRows", json!({ "sheet_id": "d", "at_row": 0, "count": 1 })),
        edit("table.insertRows", json!({ "sheet_id": "d", "at_row": 2, "count": 1 })),
        edit("table.insertRows", json!({ "sheet_id": "d", "at_row": 4, "count": 1 })),
    ];
    World { name: "parts_of_whole", base: s, edits }
}

/// Extended Column-table analyses previously absent from the guard:
/// `OutlierDetection`, `LeveneTest`, `FractionOfTotal`, `FrequencyDistribution`.
pub(super) fn extended_column_world() -> World {
    let mut s = table("column", &["Alfa", "Bravo", "Carla", "Delta"], 9, 1);
    fill(&mut s, 9, 4, 1, |r, c, _| {
        let base = value(r, [2, 0, 3, 1][c], 0);
        // Inject one clear outlier in Bravo row 8 so ROUT detects it stably.
        if c == 1 && r == 8 { json!(95.0) } else { json!(base) }
    });
    run_all(
        &mut s,
        "stats.run",
        &[
            ("rout", json!({ "kind": "rout", "selected_data_sets": [1, 3] })),
            ("levene", json!({ "kind": "levene", "selected_data_sets": [0, 2, 3] })),
            ("freq", json!({ "kind": "frequency_distribution", "selected_data_sets": [2] })),
        ],
    );
    run_all(
        &mut s,
        "transform.run",
        &[("frac", json!({ "kind": "fraction_of_total", "denominator": "column_total", "output_percent": true, "selected_data_sets": [1, 3] }))],
    );
    let mut edits = layout_edits(9, 4, &by_column(&[0, 2]));
    edits.push(rename("table.setGroupTitles", json!({ "sheet_id": "d", "title": "Zulu" }), "Bravo", "Zulu"));
    World { name: "extended_column", base: s, edits }
}

/// Column table of P values exercising `PValueStack` under layout edits.
pub(super) fn pvalue_stack_world() -> World {
    let mut s = table("column", &["RunA", "RunB", "RunC"], 6, 1);
    let pvals = [[0.004, 0.012, 0.08, 0.19, 0.41, 0.77], [0.001, 0.025, 0.04, 0.11, 0.35, 0.62], [0.009, 0.031, 0.09, 0.22, 0.54, 0.88]];
    fill(&mut s, 6, 3, 1, |r, c, _| json!(pvals[c][r]));
    run_all(&mut s, "stats.run", &[("pstack", json!({ "kind": "pvalue_stack", "selected_data_sets": [1] }))]);
    let mut edits = layout_edits(6, 3, &by_column(&[0, 1]));
    edits.push(rename("table.setGroupTitles", json!({ "sheet_id": "d", "title": "Zulu" }), "RunB", "Zulu"));
    World { name: "pvalue_stack", base: s, edits }
}

/// Grouped table exercising `RowStatistics` under layout edits.
pub(super) fn row_stats_world() -> World {
    let mut s = table("grouped", &["Alfa", "Bravo", "Carla"], 4, 3);
    ok_cmd(&mut s, "table.setRowTitles", json!({ "sheet_id": "d", "titles": ["Quartz", "Topaz", "Beryl", "Mica"] }));
    fill(&mut s, 4, 3, 3, |r, c, k| json!(value(r, [2, 0, 1][c], k)));
    run_all(&mut s, "transform.run", &[("row-stats", json!({ "kind": "row_statistics", "summary": "mean_sd", "selected_data_sets": [1, 2] }))]);
    let mut edits = layout_edits(4, 3, &[json!({ "by": "row_title", "direction": "desc" })]);
    edits.push(rename("table.setGroupTitles", json!({ "sheet_id": "d", "title": "Zulu" }), "Bravo", "Zulu"));
    World { name: "row_stats", base: s, edits }
}

// ---------------------------------------------------------------------------
// Original 6 group-table guard tests (MUST stay green on base commit)
// ---------------------------------------------------------------------------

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
fn layout_edits_keep_what_a_grouped_table_compares() {
    guard(&grouped_world(), &[]);
}

#[test]
fn layout_edits_keep_what_a_wide_table_compares() {
    guard(&wide_world(), &[]);
}

#[test]
fn layout_edits_keep_what_a_contingency_table_compares() {
    guard(&contingency_world(), &[]);
}

// ---------------------------------------------------------------------------
// Expanded group-table guard tests (Nested, Parts-of-Whole, Outlier/Levene/
// FractionOfTotal/FrequencyDistribution/PValueStack/RowStatistics, and F2)
// ---------------------------------------------------------------------------

#[test]
fn layout_edits_keep_what_a_nested_table_compares() {
    guard(&nested_world(), &[]);
}

#[test]
fn layout_edits_keep_what_a_parts_of_whole_table_compares() {
    guard(&parts_of_whole_world(), &[]);
}

#[test]
fn layout_edits_keep_what_extended_group_analyses_compare() {
    guard(&extended_column_world(), &[]);
    guard(&pvalue_stack_world(), &[]);
    guard(&row_stats_world(), &[]);
}

/// F2: Run-Blocked one-way ANOVA on a Grouped table (`rm_one_way_anova`) must fail naming the
/// missing control column instead of silently falling back to column `0` (`unwrap_or(0)`).
#[test]
fn f2_run_blocked_one_way_anova_fails_naming_missing_control_instead_of_fallback_to_col_zero() {
    // 1. Selecting cols [0, 1] (`Alfa`, `Bravo`) while setting Dunnett control_column = 2 (`Vehicle`)
    // directly hits `run_grouped_run_blocked_anova_sheet` (`rm.rs:661`) `.unwrap_or(0)` on `a1371c443`
    // and silently compares against `Alfa` (col 0) instead of failing naming `Vehicle`.
    let mut s = table("grouped", &["Alfa", "Bravo", "Vehicle"], 4, 2);
    ok_cmd(&mut s, "table.setRowTitles", json!({ "sheet_id": "d", "titles": ["Run1", "Run2", "Run3", "Run4"] }));
    fill(&mut s, 4, 3, 2, |r, c, k| json!(value(r, [2, 0, 3][c], k)));
    let mut spec = AnalysisSpec::new(
        "rb-subset",
        "d",
        AnalysisKind::OneWayAnova(OneWayAnovaSpec {
            method: OneWayMethod::RepeatedMeasures,
            sphericity_correction: curvebook_doc::RmSphericityCorrection::GreenhouseGeisser,
            multiplicity: MultiplicitySpec { method: MultiplicityMethod::Dunnett { control_column: 2 }, ..MultiplicitySpec::default() },
            ..OneWayAnovaSpec::default()
        }),
    )
    .unwrap();
    spec.selected_data_sets = vec![0, 1];
    let out = s.execute("analysis.run", json!({ "spec": spec, "allow_failed": true }));
    match out {
        Err(err) => {
            assert!(err.message().contains("Vehicle"), "F2: RunBlocked subset missing control error must name `Vehicle`, got: {err}");
        }
        Ok(_) => match &rs(&s, "rb-subset").status {
            ResultStatus::Failed { message, .. } => {
                assert!(message.contains("Vehicle"), "F2: RunBlocked subset missing control must name `Vehicle`, got: {message}");
            }
            other => panic!(
                "F2: RunBlocked ANOVA with control_column=2 outside selected_data_sets=[0,1] must fail naming `Vehicle` instead of silently falling back to col 0 (`Alfa`), got {other:?} with pairs {:?}",
                rs(&s, "rb-subset").pairwise_comparisons
            ),
        },
    }

    // 2. Excluding every cell of `Vehicle` (col 2) must fail (never fall back to col 0 `Alfa`).
    let mut s2 = table("grouped", &["Alfa", "Bravo", "Vehicle"], 4, 2);
    ok_cmd(&mut s2, "table.setRowTitles", json!({ "sheet_id": "d", "titles": ["Run1", "Run2", "Run3", "Run4"] }));
    fill(&mut s2, 4, 3, 2, |r, c, k| json!(value(r, [2, 0, 3][c], k)));
    ok_cmd(
        &mut s2,
        "stats.run",
        json!({
            "sheet_id": "rb",
            "source_sheet_id": "d",
            "kind": "rm_one_way_anova",
            "multiplicity": "dunnett",
            "control_column": 2
        }),
    );
    let cells: Vec<Value> = (0..4).flat_map(|r| (0..2).map(move |k| json!({ "row": r, "col": 2, "subcol": k }))).collect();
    ok_cmd(&mut s2, "table.excludeCells", json!({ "sheet_id": "d", "cells": cells, "excluded": true }));
    assert!(
        matches!(rs(&s2, "rb").status, ResultStatus::Failed { .. }),
        "F2: RunBlocked ANOVA must fail when control `Vehicle` is excluded, got {:?}",
        rs(&s2, "rb").status
    );
}

/// F60: Grouped run-blocked `OneWayAnova(RepeatedMeasures)` must respect `selected_pairs` and
/// preserve its baseline group (`Ctrl`) across `table.insertColumn(0)` instead of silently
/// shifting to the newly inserted leading column (`Vehicle`).
#[test]
fn f60_run_blocked_one_way_anova_respects_selected_pairs_and_pins_baseline_on_insert_col_zero() {
    let mut s = table("grouped", &["Ctrl", "Low", "High"], 4, 2);
    ok_cmd(&mut s, "table.setRowTitles", json!({ "sheet_id": "d", "titles": ["Run1", "Run2", "Run3", "Run4"] }));
    fill(&mut s, 4, 3, 2, |r, c, k| json!(10.0 + c as f64 * 12.0 + r as f64 * 1.5 + ((r + c) % 3) as f64 * 0.15 + k as f64 * 0.4));
    run_all(
        &mut s,
        "stats.run",
        &[
            ("rb-bonf", json!({ "kind": "rm_one_way_anova", "multiplicity": "bonferroni" })),
            ("rb-pairs", json!({ "kind": "rm_one_way_anova", "multiplicity": "bonferroni", "selected_pairs": [[1, 2]] })),
        ],
    );
    assert_eq!(rs(&s, "rb-pairs").pairwise_comparisons.len(), 1, "F60: RunBlocked ANOVA must respect selected_pairs [[1, 2]] (Low vs High only)");
    assert!(
        rs(&s, "rb-pairs")
            .pairwise_comparisons
            .iter()
            .all(|c| (c.label_a == "Low" && c.label_b == "High") || (c.label_a == "High" && c.label_b == "Low")),
        "F60: rb-pairs must compare only Low vs High, got {:?}",
        rs(&s, "rb-pairs").pairwise_comparisons
    );
    let before_bonf = result_facts(s.document(), rs(&s, "rb-bonf"));
    let before_pairs = result_facts(s.document(), rs(&s, "rb-pairs"));

    // Insert col 0 (`Vehicle`) and populate values -> baseline of `rb-bonf` MUST stay `Ctrl`, `rb-pairs` MUST stay `Low vs High`!
    ok_cmd(&mut s, "table.insertColumn", json!({ "sheet_id": "d", "at_col": 0, "title": "Vehicle" }));
    let fill_v: Vec<Value> =
        (0..4).flat_map(|r| (0..2).map(move |k| json!({ "row": r, "col": 0, "subcol": k, "value": 90.0 + r as f64 + k as f64 * 0.5 }))).collect();
    ok_cmd(&mut s, "table.setCells", json!({ "sheet_id": "d", "edits": fill_v }));

    assert_eq!(rs(&s, "rb-bonf").status, ResultStatus::UpToDate);
    assert_eq!(
        difference(&before_bonf, &result_facts(s.document(), rs(&s, "rb-bonf"))),
        None,
        "F60: inserting leading col `Vehicle` shifted run-blocked RM ANOVA baseline away from `Ctrl`: {:?}",
        rs(&s, "rb-bonf").pairwise_comparisons
    );
    assert_eq!(
        difference(&before_pairs, &result_facts(s.document(), rs(&s, "rb-pairs"))),
        None,
        "F60: inserting leading col `Vehicle` shifted run-blocked selected_pairs away from `Low vs High`: {:?}",
        rs(&s, "rb-pairs").pairwise_comparisons
    );
}

/// F62: `Contingency` NNT (`nnt_treatment_row`, `nnt_outcome_column`, and implicit default `0`
/// with `nnt_outcome_is_adverse: true`) must survive `insertRows(0)`, `insertColumn(0)`, and
/// `reverseRows` without flipping `NNTB <-> NNTH`, and must fail naming the excluded row on 3x2 exclusion.
#[test]
fn f62_contingency_nnt_tracks_treatment_and_outcome_across_insert_sort_and_exclusion() {
    let has_nnt_label = |s: &Session, sheet_id: &str, needle: &str| {
        rs(s, sheet_id).tabs.iter().flat_map(|t| t.rows.iter().flatten()).any(|c| matches!(c, ResultCell::Text(t) if t.contains(needle)))
    };

    // (a) Explicit 2x2 NNT (`nnt_treatment_row: 0`, `nnt_outcome_column: 0`, `nnt_outcome_is_adverse: true` -> NNTB 5.00).
    let mk_explicit = || {
        let mut s = table("contingency", &["Adverse", "None"], 2, 1);
        ok_cmd(&mut s, "table.setRowTitles", json!({ "sheet_id": "d", "titles": ["Treatment", "Control"] }));
        fill(&mut s, 2, 2, 1, |r, c, _| json!([[10, 90], [30, 70]][r][c]));
        ok_cmd(
            &mut s,
            "stats.run",
            json!({
                "sheet_id": "ct",
                "source_sheet_id": "d",
                "kind": "chi_square",
                "compute_odds_and_risk_ratios": true,
                "nnt_treatment_row": 0,
                "nnt_outcome_column": 0,
                "nnt_outcome_is_adverse": true
            }),
        );
        assert!(has_nnt_label(&s, "ct", "NNTB"), "baseline must report NNTB");
        s
    };

    let mut s_ins_row = mk_explicit();
    ok_cmd(&mut s_ins_row, "table.insertRows", json!({ "sheet_id": "d", "at_row": 0, "count": 1 }));
    assert_eq!(rs(&s_ins_row, "ct").status, ResultStatus::UpToDate, "F62(a1): insertRows(0) must keep Contingency NNT UpToDate");
    assert!(
        has_nnt_label(&s_ins_row, "ct", "NNTB") && !has_nnt_label(&s_ins_row, "ct", "NNTH"),
        "F62(a1): insertRows(0) flipped Contingency NNTB -> NNTH"
    );

    let mut s_ins_col = mk_explicit();
    ok_cmd(&mut s_ins_col, "table.insertColumn", json!({ "sheet_id": "d", "at_col": 0, "title": "Blank" }));
    assert_eq!(rs(&s_ins_col, "ct").status, ResultStatus::UpToDate, "F62(a2): insertColumn(0) must keep Contingency NNT UpToDate");
    assert!(
        has_nnt_label(&s_ins_col, "ct", "NNTB") && !has_nnt_label(&s_ins_col, "ct", "NNTH"),
        "F62(a2): insertColumn(0) flipped Contingency NNTB -> NNTH"
    );

    // (b) Implicit default 0 (`nnt_outcome_is_adverse: true`, omitting `nnt_treatment_row`): reverseRows must keep NNTB.
    let mut s_rev = table("contingency", &["Adverse", "None"], 2, 1);
    ok_cmd(&mut s_rev, "table.setRowTitles", json!({ "sheet_id": "d", "titles": ["Treatment", "Control"] }));
    fill(&mut s_rev, 2, 2, 1, |r, c, _| json!([[10, 90], [30, 70]][r][c]));
    ok_cmd(
        &mut s_rev,
        "stats.run",
        json!({
            "sheet_id": "ct",
            "source_sheet_id": "d",
            "kind": "chi_square",
            "compute_odds_and_risk_ratios": true,
            "nnt_outcome_is_adverse": true
        }),
    );
    assert!(has_nnt_label(&s_rev, "ct", "NNTB"));
    ok_cmd(&mut s_rev, "table.reverseRows", json!({ "sheet_id": "d" }));
    assert!(
        has_nnt_label(&s_rev, "ct", "NNTB") && !has_nnt_label(&s_rev, "ct", "NNTH"),
        "F62(b): reverseRows flipped implicit-default Contingency NNTB -> NNTH"
    );

    // (c) 3x2 table (`Arm0`, `Treatment`, `Control`): excluding all cells of `Arm0` (row 0 = nnt_treatment_row) must fail naming `Arm0`.
    let mut s_ex = table("contingency", &["Adverse", "None"], 3, 1);
    ok_cmd(&mut s_ex, "table.setRowTitles", json!({ "sheet_id": "d", "titles": ["Arm0", "Treatment", "Control"] }));
    fill(&mut s_ex, 3, 2, 1, |r, c, _| json!([[20, 80], [10, 90], [30, 70]][r][c]));
    ok_cmd(
        &mut s_ex,
        "stats.run",
        json!({
            "sheet_id": "ct",
            "source_sheet_id": "d",
            "kind": "chi_square",
            "compute_odds_and_risk_ratios": true,
            "nnt_treatment_row": 0,
            "nnt_outcome_column": 0,
            "nnt_outcome_is_adverse": true
        }),
    );
    ok_cmd(&mut s_ex, "table.excludeCells", json!({ "sheet_id": "d", "cells": [{ "row": 0, "col": 0 }, { "row": 0, "col": 1 }], "excluded": true }));
    match &rs(&s_ex, "ct").status {
        ResultStatus::Failed { message, .. } => {
            assert!(message.contains("Arm0"), "F62(c): excluding nnt_treatment_row `Arm0` must fail naming `Arm0`, got:\n  {message}");
        }
        other => panic!("F62(c): excluding nnt_treatment_row `Arm0` on 3x2 Contingency must fail naming `Arm0`, got {other:?}"),
    }
}

/// F65: 2-way `Standard` Grouped `B within A` simple-effect brackets (`cells: None`) must remap or
/// drop cleanly across `deleteRows` and `reverseRows`, AND deleting col 0 of Grouped run-blocked
/// `OneWayAnova(RepeatedMeasures)` must fail naming `Ctrl` instead of promoting `Low`.
#[test]
fn f65_grouped_simple_effect_brackets_and_run_blocked_col_zero_delete() {
    // (a) 3-row x 2-col Grouped `all_pairs_factor: 1` (`target_f == Some(1)`): `B within A` row 0 is (2, 3).
    let mk_col_f = || {
        let mut s = table("grouped", &["Alfa", "Bravo"], 3, 2);
        ok_cmd(&mut s, "table.setRowTitles", json!({ "sheet_id": "d", "titles": ["R0", "R1", "R2"] }));
        fill(&mut s, 3, 2, 2, |r, c, k| json!(value(r, c, k)));
        ok_cmd(
            &mut s,
            "stats.run",
            json!({ "sheet_id": "tw-col", "source_sheet_id": "d", "kind": "two_way_anova", "all_pairs_factor": 1, "multiplicity": "tukey" }),
        );
        ok_cmd(&mut s, "graph.create", json!({ "sheet_id": "g", "data_sheet_id": "d", "kind": "grouped" }));
        let mut doc = s.document().clone();
        let tw = doc.result_sheet_mut(&SheetId::new("tw-col")).unwrap();
        tw.frozen = true;
        tw.comparison_cells.clear();
        tw.pairwise_comparisons.clear();
        doc.graph_sheet_mut(&SheetId::new("g")).unwrap().spec.comparisons.push(PairwiseBracketSpec {
            result_sheet_id: SheetId::new("tw-col"),
            group_a: 2,
            group_b: 3,
            style: BracketStyle::Square,
            label_mode: BracketLabelMode::NumericPOrQ,
            hide_if_non_significant: false,
            stroke_width_pt: 0.75,
            font_size_pt: 8.0,
            bracket_step_pt: None,
            cells: None,
        });
        Session::from_document(doc)
    };
    let mut s_del = mk_col_f();
    ok_cmd(&mut s_del, "table.deleteRows", json!({ "sheet_id": "d", "rows": [0] }));
    assert!(
        s_del.document().graph_sheet(&SheetId::new("g")).unwrap().spec.comparisons.is_empty(),
        "F65(a1): deleteRows([0]) must drop B-within-A bracket (2, 3) on row 0 instead of leaving it on R1"
    );
    let mut s_rev = mk_col_f();
    ok_cmd(&mut s_rev, "table.reverseRows", json!({ "sheet_id": "d" }));
    let b_rev = &s_rev.document().graph_sheet(&SheetId::new("g")).unwrap().spec.comparisons[0];
    assert_eq!((b_rev.group_a, b_rev.group_b), (6, 7), "F65(a2): reverseRows must remap B-within-A row-0 bracket (2, 3) -> row-2 (6, 7)");

    // (b) 3-row x 2-col Grouped `target_f == None`: `B within A` starts at 3+2+2*3 = 11, so R1 is (13, 14) -> remaps to (8, 9) on deleteRows([0]).
    let mut s_all = table("grouped", &["Alfa", "Bravo"], 3, 2);
    ok_cmd(&mut s_all, "table.setRowTitles", json!({ "sheet_id": "d", "titles": ["R0", "R1", "R2"] }));
    fill(&mut s_all, 3, 2, 2, |r, c, k| json!(value(r, c, k)));
    ok_cmd(&mut s_all, "stats.run", json!({ "sheet_id": "tw-all", "source_sheet_id": "d", "kind": "two_way_anova", "multiplicity": "tukey" }));
    ok_cmd(&mut s_all, "graph.create", json!({ "sheet_id": "g", "data_sheet_id": "d", "kind": "grouped" }));
    {
        let mut doc = s_all.document().clone();
        let tw = doc.result_sheet_mut(&SheetId::new("tw-all")).unwrap();
        tw.frozen = true;
        tw.comparison_cells.clear();
        tw.pairwise_comparisons.clear();
        doc.graph_sheet_mut(&SheetId::new("g")).unwrap().spec.comparisons.push(PairwiseBracketSpec {
            result_sheet_id: SheetId::new("tw-all"),
            group_a: 13,
            group_b: 14,
            style: BracketStyle::Square,
            label_mode: BracketLabelMode::NumericPOrQ,
            hide_if_non_significant: false,
            stroke_width_pt: 0.75,
            font_size_pt: 8.0,
            bracket_step_pt: None,
            cells: None,
        });
        s_all = Session::from_document(doc);
    }
    ok_cmd(&mut s_all, "table.deleteRows", json!({ "sheet_id": "d", "rows": [0] }));
    let all_comps = &s_all.document().graph_sheet(&SheetId::new("g")).unwrap().spec.comparisons;
    assert_eq!(all_comps.len(), 1, "F65(b): surviving B-within-A bracket (13, 14) on R1 must not be dropped");
    assert_eq!((all_comps[0].group_a, all_comps[0].group_b), (8, 9), "F65(b): B-within-A R1 bracket (13, 14) must remap to (8, 9)");

    // (c) Grouped run-blocked OneWayAnova(RepeatedMeasures): deleting implicit baseline col 0 (`Ctrl`) must fail naming `Ctrl`.
    let mut s_rb = table("grouped", &["Ctrl", "Low", "High"], 4, 2);
    ok_cmd(&mut s_rb, "table.setRowTitles", json!({ "sheet_id": "d", "titles": ["Run1", "Run2", "Run3", "Run4"] }));
    fill(&mut s_rb, 4, 3, 2, |r, c, k| json!(10.0 + c as f64 * 12.0 + r as f64 * 1.5 + k as f64 * 0.4));
    ok_cmd(&mut s_rb, "stats.run", json!({ "sheet_id": "rb", "source_sheet_id": "d", "kind": "rm_one_way_anova", "multiplicity": "bonferroni" }));
    let del = ok_cmd(&mut s_rb, "table.deleteColumns", json!({ "sheet_id": "d", "col": 0 }));
    assert!(del.warnings.iter().any(|w| w.contains("Ctrl")), "F65(c): deleteColumns warning must name `Ctrl`: {:?}", del.warnings);
    assert!(
        matches!(rs(&s_rb, "rb").status, ResultStatus::Failed { .. }),
        "F65(c): deleting implicit col 0 (`Ctrl`) of run-blocked RM ANOVA must fail instead of promoting `Low`, got {:?}",
        rs(&s_rb, "rb").status
    );
}
