//! `F1` (prior `F14`) exhaustive named-error guard:
//! Whenever a control group, planned pair, preselected cell, GLM/Cox reference level, Cox
//! covariate profile, CMH column, KM cohort, ROC group, two-group/Levene/Welch/RM/Friedman/Nested
//! group, or Normalization/RemoveBaseline reference is excluded, emptied, or reduced to a single
//! observation, the resulting `ResultStatus::Failed` message MUST name the specific missing or
//! degenerate group/column/level/row rather than reporting only a bare numeric index.

use super::*;

#[track_caller]
fn assert_fails_naming(s: &Session, sheet_id: &str, expected_name: &str, context: &str) {
    match &rs(s, sheet_id).status {
        ResultStatus::Failed { message, .. } => {
            assert!(
                message.contains(expected_name),
                "F1 ({context}): `{sheet_id}` failed, but message does not name `{expected_name}`:\n  {message}"
            );
        }
        other => panic!("F1 ({context}): expected `{sheet_id}` to fail naming `{expected_name}`, got {other:?}"),
    }
}

fn exclude_col(s: &mut Session, sheet_id: &str, col: usize, rows: usize, reps: usize) {
    let cells: Vec<Value> = (0..rows).flat_map(|r| (0..reps).map(move |k| json!({ "row": r, "col": col, "subcol": k }))).collect();
    ok_cmd(s, "table.excludeCells", json!({ "sheet_id": sheet_id, "cells": cells, "excluded": true }));
}

fn exclude_col_except_row0(s: &mut Session, sheet_id: &str, col: usize, rows: usize) {
    let cells: Vec<Value> = (1..rows).map(|r| json!({ "row": r, "col": col, "subcol": 0 })).collect();
    ok_cmd(s, "table.excludeCells", json!({ "sheet_id": sheet_id, "cells": cells, "excluded": true }));
}

/// F1: Excluded control columns across One-Way ANOVA (Dunnett & Bonferroni), Welch ANOVA,
/// Kruskal-Wallis (Dunn), RM One-Way ANOVA, Friedman, Nested ANOVA, and Survival Kaplan-Meier
/// must fail naming the excluded control group.
#[test]
fn f1_excluded_control_columns_fail_with_named_group_messages() {
    // 1. Column table: One-Way (Dunnett + Bonferroni), Welch, Kruskal-Wallis, RM ANOVA, Friedman.
    let mut s = table("column", &["Alfa", "Bravo", "Carla", "Delta"], 6, 1);
    fill(&mut s, 6, 4, 1, |r, c, _| json!(value(r, [2, 0, 4, 1][c], 0)));
    run_all(
        &mut s,
        "stats.run",
        &[
            ("ow-dunnett", json!({ "kind": "one_way_anova", "multiplicity": "dunnett", "control_column": 1 })),
            ("ow-bonf", json!({ "kind": "one_way_anova", "multiplicity": "bonferroni", "control_column": 1 })),
            ("welch-ctrl", json!({ "kind": "welch_anova", "multiplicity": "bonferroni", "control_column": 1 })),
            ("kw-dunn", json!({ "kind": "kruskal_wallis", "multiplicity": "dunn", "control_column": 1 })),
            ("rm-ctrl", json!({ "kind": "rm_one_way_anova", "multiplicity": "bonferroni", "control_column": 1 })),
            ("friedman-ctrl", json!({ "kind": "friedman", "multiplicity": "dunn", "control_column": 1 })),
        ],
    );
    exclude_col(&mut s, "d", 1, 6, 1);
    for id in ["ow-dunnett", "ow-bonf", "welch-ctrl", "kw-dunn", "rm-ctrl", "friedman-ctrl"] {
        assert_fails_naming(&s, id, "Bravo", "excluded control column");
    }

    // 2. Nested ANOVA: excluded control column `DrugB`.
    let mut sn = table("nested", &["Ctrl", "DrugA", "DrugB"], 4, 2);
    fill(&mut sn, 4, 3, 2, |r, c, k| json!(value(r, c, k)));
    ok_cmd(
        &mut sn,
        "stats.run",
        json!({ "sheet_id": "nest-ctrl", "source_sheet_id": "d", "kind": "nested_anova", "multiplicity": "bonferroni", "control_column": 2 }),
    );
    exclude_col(&mut sn, "d", 2, 4, 2);
    assert_fails_naming(&sn, "nest-ctrl", "DrugB", "Nested ANOVA excluded control");

    // 3. Survival table Kaplan-Meier: excluded control cohort `Bravo`.
    let mut sk = worlds_xy_mv::survival_world().base;
    exclude_col(&mut sk, "d", 1, 24, 1);
    assert_fails_naming(&sk, "km", "Bravo", "Survival KM excluded control");
}

/// F1: Single-observation (`group_n = 1`) and emptied groups in Welch ANOVA, Two-Group tests,
/// ROC, and Levene's test must name the degenerate group rather than printing bare `group_n = 1`
/// or unnamed `EmptyInput`.
#[test]
fn f1_single_observation_and_empty_groups_fail_with_named_group_messages() {
    // 1. Single-observation group `Delta` in Welch ANOVA & Levene's test.
    let mut s1 = table("column", &["Alfa", "Bravo", "Carla", "Delta"], 6, 1);
    fill(&mut s1, 6, 4, 1, |r, c, _| json!(value(r, [2, 0, 4, 1][c], 0)));
    run_all(
        &mut s1,
        "stats.run",
        &[
            ("welch-n1", json!({ "kind": "welch_anova", "selected_data_sets": [0, 1, 3] })),
            ("levene-n1", json!({ "kind": "levene", "selected_data_sets": [0, 1, 3] })),
        ],
    );
    exclude_col_except_row0(&mut s1, "d", 3, 6);
    assert_fails_naming(&s1, "welch-n1", "Delta", "Welch ANOVA single-observation group_n = 1");
    assert_fails_naming(&s1, "levene-n1", "Delta", "Levene single-observation group");

    // 2. Empty/single-obs group `Bravo` in Unpaired t, Welch t, and ROC.
    let mut s2 = table("column", &["Alfa", "Bravo", "Carla"], 6, 1);
    fill(&mut s2, 6, 3, 1, |r, c, _| json!(value(r, [2, 0, 4][c], 0)));
    run_all(
        &mut s2,
        "stats.run",
        &[
            ("tt", json!({ "kind": "unpaired_t", "selected_data_sets": [0, 1] })),
            ("wt", json!({ "kind": "welch_t", "selected_data_sets": [0, 1] })),
            ("roc", json!({ "kind": "roc", "selected_data_sets": [0, 1] })),
        ],
    );
    exclude_col(&mut s2, "d", 1, 6, 1);
    for id in ["tt", "wt", "roc"] {
        assert_fails_naming(&s2, id, "Bravo", "emptied two-group / ROC column");
    }
}

/// F1: Planned pairs (`selected_pairs`) and preselected cells (`preselected_pairs`) must name
/// the excluded group or cell when a member has no data.
#[test]
fn f1_planned_pairs_and_preselected_pairs_fail_with_named_group_messages() {
    // 1. One-way ANOVA selected_pairs [[0, 3]] with `Delta` excluded.
    let mut s1 = table("column", &["Alfa", "Bravo", "Carla", "Delta"], 6, 1);
    fill(&mut s1, 6, 4, 1, |r, c, _| json!(value(r, [2, 0, 4, 1][c], 0)));
    ok_cmd(
        &mut s1,
        "stats.run",
        json!({ "sheet_id": "ow-pairs", "source_sheet_id": "d", "kind": "one_way_anova", "multiplicity": "bonferroni", "selected_pairs": [[0, 3]] }),
    );
    exclude_col(&mut s1, "d", 3, 6, 1);
    assert_fails_naming(&s1, "ow-pairs", "Delta", "One-way ANOVA selected_pairs");

    // 2. Survival KM selected_pairs [[0, 2]] with `Carla` excluded.
    let mut sk = worlds_xy_mv::survival_world().base;
    exclude_col(&mut sk, "d", 2, 24, 1);
    assert_fails_naming(&sk, "km-pairs", "Carla", "Survival KM selected_pairs");

    // 3. Grouped Two-Way ANOVA preselected_pairs [[0, 5]] (Quartz:Alfa vs Topaz:Bravo) with cell Topaz:Bravo excluded.
    let mut sg = table("grouped", &["Alfa", "Bravo", "Carla"], 3, 2);
    ok_cmd(&mut sg, "table.setRowTitles", json!({ "sheet_id": "d", "titles": ["Quartz", "Topaz", "Beryl"] }));
    fill(&mut sg, 3, 3, 2, |r, c, k| json!(value(r, c, k)));
    ok_cmd(
        &mut sg,
        "stats.run",
        json!({
            "sheet_id": "tw-pre",
            "source_sheet_id": "d",
            "kind": "two_way_anova",
            "multiplicity": "bonferroni",
            "comparison_family_mode": "preselected_pairs",
            "preselected_pairs": [[0, 4]]
        }),
    );
    // Exclude row 1 (`Topaz`), col 1 (`Bravo`) — cell index 4.
    ok_cmd(
        &mut sg,
        "table.excludeCells",
        json!({ "sheet_id": "d", "cells": [{ "row": 1, "col": 1, "subcol": 0 }, { "row": 1, "col": 1, "subcol": 1 }], "excluded": true }),
    );
    match &rs(&sg, "tw-pre").status {
        ResultStatus::Failed { message, .. } => {
            assert!(
                message.contains("Topaz") || message.contains("Bravo"),
                "F1 (preselected_pairs): expected failure naming `Topaz` or `Bravo`, got:\n  {message}"
            );
        }
        other => panic!("F1 (preselected_pairs): expected failure when cell Topaz:Bravo is excluded, got {other:?}"),
    }
}

/// F1: GLM & Cox `reference_levels`, CMH exposure/outcome columns, and Normalization /
/// RemoveBaseline transforms must name the missing/excluded level or column.
#[test]
fn f1_glm_cox_cmh_and_transforms_fail_with_named_group_messages() {
    // 1. GLM & Cox reference_levels (`Vehicle`) when all `Vehicle` responses are excluded.
    let mut sm = worlds_xy_mv::variables_world().base;
    let veh_rows: Vec<Value> = (0..32)
        .filter(|&r| cell_val(&sm, "d", r, 1, 0).is_some_and(|c| c.value == CellValue::Text(String::from("Vehicle"))))
        .map(|r| json!({ "row": r, "col": 0 }))
        .collect();
    ok_cmd(&mut sm, "table.excludeCells", json!({ "sheet_id": "d", "cells": veh_rows, "excluded": true }));
    assert_fails_naming(&sm, "glm", "Vehicle", "GLM excluded reference level");
    assert_fails_naming(&sm, "cox", "Vehicle", "Cox PH excluded reference level");

    // 2. CMH when `Exposure` column is excluded.
    let mut sc = worlds_xy_mv::extended_mv_world().base;
    exclude_col(&mut sc, "d", 0, 16, 1);
    assert_fails_naming(&sc, "cmh", "Exposure", "CMH excluded exposure column");

    // 3. Normalize (ControlColumnMean) and RemoveBaseline (baseline_columns) name the excluded column.
    let mut st = table("column", &["Alfa", "Bravo", "Carla"], 6, 1);
    fill(&mut st, 6, 3, 1, |r, c, _| json!(value(r, [2, 0, 4][c], 0)));
    run_all(
        &mut st,
        "transform.run",
        &[
            (
                "norm",
                json!({ "kind": "normalize", "zero_anchor": { "FixedValue": 0.0 }, "hundred_anchor": { "ControlColumnMean": { "column": 2 } } }),
            ),
            ("base", json!({ "kind": "remove_baseline", "baseline_columns": [1], "operation": "difference" })),
        ],
    );
    exclude_col(&mut st, "d", 2, 6, 1);
    exclude_col(&mut st, "d", 1, 6, 1);
    assert_fails_naming(&st, "norm", "Carla", "Normalize excluded ControlColumnMean");
    assert_fails_naming(&st, "base", "Bravo", "RemoveBaseline excluded baseline column");
}

/// F39: Deleting the `VsControl` curve column of an XY `NonlinearRegression` via
/// `table.deleteColumns` must mark the result `Failed` without leaking raw sentinel `dataset 1026`,
/// while excluding cells of that control column (without deleting the column) keeps the confirmed
/// `UpToDate` + named excluded-control warning behavior.
#[test]
fn f39_nonlinear_vs_control_delete_fails_without_raw_sentinel() {
    let mut sx = table("xy", &["Alfa", "Bravo", "Vehicle"], 7, 1);
    ok_cmd(&mut sx, "table.setXCells", json!({ "sheet_id": "d", "start_row": 0, "values": [1, 2, 3, 4, 5, 6, 7] }));
    fill(&mut sx, 7, 3, 1, |r, c, _| json!(value(r, c, 0) + (r + 1) as f64 * (c + 1) as f64));
    ok_cmd(
        &mut sx,
        "fit.run",
        json!({
            "sheet_id": "nl",
            "source_sheet_id": "d",
            "kind": "straight_line",
            "parameter_contrasts": {
                "family": { "VsControl": { "control_dataset_index": 2 } },
                "adjustment": "Holm",
                "prefer_profile_ci": false
            }
        }),
    );
    let del = ok_cmd(&mut sx, "table.deleteColumns", json!({ "sheet_id": "d", "col": 2 }));
    assert!(del.warnings.iter().any(|w| w.contains("Vehicle")), "F39: deleteColumns warning must name `Vehicle`: {:?}", del.warnings);
    match &rs(&sx, "nl").status {
        ResultStatus::Failed { message, .. } => {
            assert!(
                !message.contains("1026") && !message.contains("1025"),
                "F39: NonlinearRegression VsControl failure must not leak raw sentinel 1025/1026:\n  {message}"
            );
        }
        other => {
            panic!("F39: deleting VsControl column `Vehicle` must mark NonlinearRegression Failed (not UpToDate with `dataset 1026`), got {other:?}")
        }
    }

    // Confirmed F13 excluded-cells contract remains intact when the control column is excluded (not deleted).
    let mut se = table("xy", &["Alfa", "Bravo", "Vehicle"], 7, 1);
    ok_cmd(&mut se, "table.setXCells", json!({ "sheet_id": "d", "start_row": 0, "values": [1, 2, 3, 4, 5, 6, 7] }));
    fill(&mut se, 7, 3, 1, |r, c, _| json!(value(r, c, 0) + (r + 1) as f64 * (c + 1) as f64));
    ok_cmd(
        &mut se,
        "fit.run",
        json!({
            "sheet_id": "nl",
            "source_sheet_id": "d",
            "kind": "straight_line",
            "parameter_contrasts": {
                "family": { "VsControl": { "control_dataset_index": 2 } },
                "adjustment": "Holm",
                "prefer_profile_ci": false
            }
        }),
    );
    exclude_col(&mut se, "d", 2, 7, 1);
    assert_eq!(rs(&se, "nl").status, ResultStatus::UpToDate, "F39: excluding cells of VsControl curve keeps remaining fits UpToDate");
    assert!(
        rs(&se, "nl").checklist.iter().any(|c| c.explanation.contains("Vehicle")),
        "F39: excluded VsControl curve must still warn naming `Vehicle`: {:?}",
        rs(&se, "nl").checklist
    );
}

/// F44: Excluded boundary row anchors (`NormalizeAnchor::FirstRow`), fully excluded `RowRangeMean`
/// windows (with 1-based row numbers), poisoned `Normalize`/`RemoveBaseline` & Contingency NNT
/// (`nnt_treatment_row`/`nnt_outcome_column`) sentinels, and MV `FactorialAnova` `all_pairs_factor`
/// must all surface clean named errors without leaking raw sentinels `1025`/`1026`.
#[test]
fn f44_excluded_row_anchors_poisoned_transforms_nnt_and_mv_factorial_named_errors() {
    // (a) NormalizeAnchor::FirstRow (Decision #4 / F44b) must hard-fail naming excluded boundary
    // row 0 (`0 min`) and column(s) rather than silently scanning past it.
    let mut sf = table("column", &["Alfa", "Bravo"], 3, 1);
    ok_cmd(&mut sf, "table.setRowTitles", json!({ "sheet_id": "d", "titles": ["0 min", "5 min", "10 min"] }));
    fill(&mut sf, 3, 2, 1, |r, c, _| json!(10.0 + (r + 1) as f64 * 5.0 + c as f64));
    ok_cmd(
        &mut sf,
        "transform.run",
        json!({ "sheet_id": "norm-r0", "source_sheet_id": "d", "kind": "normalize", "zero_anchor": "FirstRow", "hundred_anchor": "ColumnMax" }),
    );
    ok_cmd(&mut sf, "table.excludeCells", json!({ "sheet_id": "d", "cells": [{ "row": 0, "col": 0 }, { "row": 0, "col": 1 }], "excluded": true }));
    match &rs(&sf, "norm-r0").status {
        ResultStatus::Failed { message, .. } => {
            assert!(
                message.contains("0 min") && (message.contains("Alfa") || message.contains("Bravo")),
                "F44(a): Normalize FirstRow with excluded row 0 must fail naming `0 min` and column(s), got:\n  {message}"
            );
        }
        other => panic!("F44(a): Normalize FirstRow with excluded row 0 (`0 min`) must fail, got {other:?}"),
    }

    // (b) RemoveBaseline RowRangeMean fails when every cell in baseline window 0..=1 is excluded,
    // and out-of-range RowRangeMean reports 1-based row numbers (never `0..=`).
    let mut sr = table("column", &["Alfa", "Bravo"], 4, 1);
    ok_cmd(&mut sr, "table.setRowTitles", json!({ "sheet_id": "d", "titles": ["T0", "T1", "T2", "T3"] }));
    fill(&mut sr, 4, 2, 1, |r, c, _| json!(10.0 + r as f64 * 4.0 + c as f64));
    ok_cmd(
        &mut sr,
        "transform.run",
        json!({
            "sheet_id": "rb-win",
            "source_sheet_id": "d",
            "kind": "remove_baseline",
            "baseline_kind": { "RowRangeMean": { "start_row": 0, "end_row": 1 } },
            "operation": "difference"
        }),
    );
    let win_cells: Vec<Value> = (0..2).flat_map(|r| (0..2).map(move |c| json!({ "row": r, "col": c }))).collect();
    ok_cmd(&mut sr, "table.excludeCells", json!({ "sheet_id": "d", "cells": win_cells, "excluded": true }));
    assert!(
        matches!(rs(&sr, "rb-win").status, ResultStatus::Failed { .. }),
        "F44(b): RemoveBaseline RowRangeMean must fail when all window cells are excluded, got {:?}",
        rs(&sr, "rb-win").status
    );
    // Out-of-range RowRangeMean (0..=9 on 4-row table) must report 1-based `1..=10`, not `0..=9`.
    let oob_err = sr
        .execute(
            "transform.run",
            json!({
                "sheet_id": "rb-oob",
                "source_sheet_id": "d",
                "kind": "remove_baseline",
                "baseline_kind": { "RowRangeMean": { "start_row": 0, "end_row": 9 } },
                "operation": "difference"
            }),
        )
        .expect_err("out-of-range RowRangeMean must fail");
    assert!(
        !oob_err.message().contains("0..=9"),
        "F44(b): RowRangeMean out-of-range error must use 1-based row numbers (not `0..=9`): {}",
        oob_err.message()
    );

    // (c) Poisoned Normalize(ControlColumnMean) and RemoveBaseline(baseline_columns) after deleteColumns
    // must NOT leak raw sentinel `1025` or `1026`.
    let mut sp = table("column", &["Alfa", "Bravo", "Vehicle"], 5, 1);
    fill(&mut sp, 5, 3, 1, |r, c, _| json!(value(r, c, 0)));
    run_all(
        &mut sp,
        "transform.run",
        &[
            (
                "norm-del",
                json!({ "kind": "normalize", "zero_anchor": { "FixedValue": 0.0 }, "hundred_anchor": { "ControlColumnMean": { "column": 2 } } }),
            ),
            ("base-del", json!({ "kind": "remove_baseline", "baseline_columns": [2], "operation": "difference" })),
        ],
    );
    ok_cmd(&mut sp, "table.deleteColumns", json!({ "sheet_id": "d", "col": 2 }));
    for id in ["norm-del", "base-del"] {
        match &rs(&sp, id).status {
            ResultStatus::Failed { message, .. } => {
                assert!(
                    !message.contains("1025") && !message.contains("1026"),
                    "F44(c): poisoned `{id}` must not leak raw sentinel 1025/1026:\n  {message}"
                );
            }
            other => panic!("F44(c): poisoned `{id}` must fail, got {other:?}"),
        }
    }

    // (d) Poisoned Contingency NNT (`nnt_treatment_row` on deleteRows, `nnt_outcome_column` on deleteColumns)
    // must NOT leak raw sentinel `1025` or `1026`.
    let mut sc_row = table("contingency", &["Event", "NoEvent"], 2, 1);
    ok_cmd(&mut sc_row, "table.setRowTitles", json!({ "sheet_id": "d", "titles": ["Placebo", "Active"] }));
    fill(&mut sc_row, 2, 2, 1, |r, c, _| json!([[15, 35], [30, 20]][r][c]));
    ok_cmd(
        &mut sc_row,
        "stats.run",
        json!({ "sheet_id": "ct-row", "source_sheet_id": "d", "kind": "chi_square", "nnt_treatment_row": 1, "nnt_outcome_column": 0 }),
    );
    ok_cmd(&mut sc_row, "table.deleteRows", json!({ "sheet_id": "d", "rows": [1] }));
    match &rs(&sc_row, "ct-row").status {
        ResultStatus::Failed { message, .. } => {
            assert!(
                !message.contains("1025") && !message.contains("1026"),
                "F44(d): poisoned Contingency nnt_treatment_row must not leak 1025/1026:\n  {message}"
            );
        }
        other => panic!("F44(d): expected ct-row to fail, got {other:?}"),
    }

    let mut sc_col = table("contingency", &["Event", "NoEvent"], 2, 1);
    ok_cmd(&mut sc_col, "table.setRowTitles", json!({ "sheet_id": "d", "titles": ["Placebo", "Active"] }));
    fill(&mut sc_col, 2, 2, 1, |r, c, _| json!([[15, 35], [30, 20]][r][c]));
    ok_cmd(
        &mut sc_col,
        "stats.run",
        json!({ "sheet_id": "ct-col", "source_sheet_id": "d", "kind": "chi_square", "nnt_treatment_row": 1, "nnt_outcome_column": 1 }),
    );
    ok_cmd(&mut sc_col, "table.deleteColumns", json!({ "sheet_id": "d", "col": 1 }));
    match &rs(&sc_col, "ct-col").status {
        ResultStatus::Failed { message, .. } => {
            assert!(
                !message.contains("1025") && !message.contains("1026"),
                "F44(d): poisoned Contingency nnt_outcome_column must not leak 1025/1026:\n  {message}"
            );
        }
        other => panic!("F44(d): expected ct-col to fail, got {other:?}"),
    }

    // (e) MV FactorialAnova on factor 1 (`Dose`: Low/Med/High) resolves factor 1 instead of factor 0 (`Sex`).
    let mut sm = table("multiple_variables", &["Sex", "Dose", "Y"], 18, 1);
    let mut edits = Vec::new();
    let mut r = 0;
    for sex in ["Female", "Male"] {
        for (di, dose) in ["Low", "Med", "High"].iter().enumerate() {
            for rep in 0..3 {
                edits.push(json!({ "row": r, "col": 0, "value": sex }));
                edits.push(json!({ "row": r, "col": 1, "value": dose }));
                edits.push(json!({ "row": r, "col": 2, "value": 10.0 + di as f64 * 5.0 + rep as f64 }));
                r += 1;
            }
        }
    }
    ok_cmd(&mut sm, "table.setCells", json!({ "sheet_id": "d", "edits": edits }));
    let mut fac = curvebook_doc::FactorialAnovaSpec {
        multifactor_columns: vec![0, 1],
        response_column: Some(2),
        control_factor: Some(1),
        all_pairs_factor: None,
        multiplicity: MultiplicitySpec { method: MultiplicityMethod::Bonferroni, selected_pairs: Some(vec![(0, 2)]), ..MultiplicitySpec::default() },
        ..curvebook_doc::FactorialAnovaSpec::default()
    };
    fac.three_way = false;
    let spec = AnalysisSpec::new("mv-fac-f1", "d", AnalysisKind::FactorialAnova(fac)).unwrap();
    ok_cmd(&mut sm, "analysis.run", json!({ "spec": spec, "allow_failed": true }));
    assert_eq!(rs(&sm, "mv-fac-f1").status, ResultStatus::UpToDate);
    // Exclude all rows with Dose == "High" (index 2 of factor 1; note factor 0 only has 2 levels!).
    let high_rows: Vec<Value> = (0..18)
        .filter(|&row| cell_val(&sm, "d", row, 1, 0).is_some_and(|c| c.value == CellValue::Text(String::from("High"))))
        .map(|row| json!({ "row": row, "col": 2 }))
        .collect();
    ok_cmd(&mut sm, "table.excludeCells", json!({ "sheet_id": "d", "cells": high_rows, "excluded": true }));
    assert_fails_naming(&sm, "mv-fac-f1", "High", "F44(e): MV FactorialAnova control_factor=Some(1) missing level");
}

/// F44b (Decision #4): `NormalizeAnchor::FirstRow` and `NormalizeAnchor::LastRow` hard-fail naming
/// the excluded boundary row and column(s) when that boundary row has excluded non-empty cell(s)
/// leaving 0 active values, while unexcluded blank boundary rows on ragged/padded tables still
/// scan cleanly.
#[test]
fn f44b_normalize_first_and_last_row_excluded_boundary_hard_fails_naming_row() {
    // 1. Excluded FirstRow (`0 min`) & LastRow (`10 min`) hard-fail naming row and column(s).
    let mut sf = table("column", &["Alfa", "Bravo"], 3, 1);
    ok_cmd(&mut sf, "table.setRowTitles", json!({ "sheet_id": "d", "titles": ["0 min", "5 min", "10 min"] }));
    fill(&mut sf, 3, 2, 1, |r, c, _| json!(10.0 + (r + 1) as f64 * 5.0 + c as f64));
    run_all(
        &mut sf,
        "transform.run",
        &[
            ("norm-first", json!({ "kind": "normalize", "zero_anchor": "FirstRow", "hundred_anchor": "ColumnMax" })),
            ("norm-last", json!({ "kind": "normalize", "zero_anchor": "ColumnMin", "hundred_anchor": "LastRow" })),
        ],
    );
    ok_cmd(
        &mut sf,
        "table.excludeCells",
        json!({ "sheet_id": "d", "cells": [{ "row": 0, "col": 0 }, { "row": 0, "col": 1 }, { "row": 2, "col": 0 }, { "row": 2, "col": 1 }], "excluded": true }),
    );
    for (id, expected_row) in [("norm-first", "0 min"), ("norm-last", "10 min")] {
        match &rs(&sf, id).status {
            ResultStatus::Failed { message, .. } => {
                assert!(
                    message.contains(expected_row) && message.contains("Alfa"),
                    "F44b ({id}): expected failure naming `{expected_row}` and column `Alfa`, got:\n  {message}"
                );
            }
            other => panic!("F44b ({id}): excluded boundary row `{expected_row}` must hard-fail, got {other:?}"),
        }
    }

    // 2. Unexcluded blank boundary rows (leading blank row 0, trailing blank row 4) still scan cleanly.
    let mut sb = table("column", &["Signal"], 5, 1);
    ok_cmd(&mut sb, "table.setRowTitles", json!({ "sheet_id": "d", "titles": ["BlankStart", "T0", "T1", "T2", "BlankEnd"] }));
    ok_cmd(
        &mut sb,
        "table.setCells",
        json!({ "sheet_id": "d", "edits": [{ "row": 1, "col": 0, "value": 10.0 }, { "row": 2, "col": 0, "value": 30.0 }, { "row": 3, "col": 0, "value": 50.0 }] }),
    );
    ok_cmd(
        &mut sb,
        "transform.run",
        json!({ "sheet_id": "norm-ragged", "source_sheet_id": "d", "kind": "normalize", "zero_anchor": "FirstRow", "hundred_anchor": "LastRow" }),
    );
    let ragged = rs(&sb, "norm-ragged");
    assert_eq!(ragged.status, ResultStatus::UpToDate, "F44b: unexcluded blank boundary rows must scan cleanly, got {:?}", ragged.status);
    let ad = ragged.analyzable_data.as_ref().expect("normalized data");
    let got: Vec<Option<f64>> = (1..=3).map(|r| ad.cell(CellCoord::new(r, 0, 0)).and_then(Cell::active_number)).collect();
    assert_eq!(got, vec![Some(0.0), Some(50.0), Some(100.0)]);
}

/// F51: `RemoveBaseline` must fail naming the missing baseline instead of silently producing
/// blanked or one-sided output across `ColumnsRowWise` (cleared numeric col), `RowRangeMean`
/// (single-col excluded window), `PairedEveryOtherColumn` (excluded even baseline col), and
/// `FirstAndLastLinear` / `OlsLinearWithX` (excluded first `k` baseline rows).
#[test]
fn f51_remove_baseline_cleared_numeric_and_excluded_window_or_paired_baselines_fail_naming_source() {
    // (a) ColumnsRowWise on a numeric Column table: clearing `Control` cells to null (not excluded) must fail naming `Control`.
    let mut s_clr = table("column", &["Control", "Treated"], 4, 1);
    fill(&mut s_clr, 4, 2, 1, |r, c, _| json!(10.0 + r as f64 * 2.0 + c as f64 * 5.0));
    ok_cmd(
        &mut s_clr,
        "transform.run",
        json!({ "sheet_id": "rb-clr", "source_sheet_id": "d", "kind": "remove_baseline", "baseline_columns": [0], "operation": "difference" }),
    );
    let clear_edits: Vec<Value> = (0..4).map(|r| json!({ "row": r, "col": 0, "value": null })).collect();
    ok_cmd(&mut s_clr, "table.setCells", json!({ "sheet_id": "d", "edits": clear_edits }));
    assert_fails_naming(&s_clr, "rb-clr", "Control", "F51(a): RemoveBaseline ColumnsRowWise cleared numeric column");

    // (b) RowRangeMean: excluding baseline window rows 0..=1 of `Alfa` ONLY (leaving `Bravo` active) must fail naming `Alfa`.
    let mut s_win = table("column", &["Alfa", "Bravo"], 4, 1);
    fill(&mut s_win, 4, 2, 1, |r, c, _| json!(10.0 + r as f64 * 3.0 + c as f64 * 8.0));
    ok_cmd(
        &mut s_win,
        "transform.run",
        json!({
            "sheet_id": "rb-rowwin",
            "source_sheet_id": "d",
            "kind": "remove_baseline",
            "baseline_kind": { "RowRangeMean": { "start_row": 0, "end_row": 1 } },
            "operation": "difference"
        }),
    );
    ok_cmd(&mut s_win, "table.excludeCells", json!({ "sheet_id": "d", "cells": [{ "row": 0, "col": 0 }, { "row": 1, "col": 0 }], "excluded": true }));
    assert_fails_naming(&s_win, "rb-rowwin", "Alfa", "F51(b): RemoveBaseline RowRangeMean single-column excluded window");

    // (c) PairedEveryOtherColumn: excluding even baseline col 0 (`BaseA`) must fail naming `BaseA`.
    let mut s_pair = table("column", &["BaseA", "TreatA", "BaseB", "TreatB"], 4, 1);
    fill(&mut s_pair, 4, 4, 1, |r, c, _| json!(10.0 + r as f64 * 2.0 + c as f64 * 4.0));
    ok_cmd(
        &mut s_pair,
        "transform.run",
        json!({
            "sheet_id": "rb-paired",
            "source_sheet_id": "d",
            "kind": "remove_baseline",
            "baseline_kind": "PairedEveryOtherColumn",
            "operation": "difference"
        }),
    );
    exclude_col(&mut s_pair, "d", 0, 4, 1);
    assert_fails_naming(&s_pair, "rb-paired", "BaseA", "F51(c): RemoveBaseline PairedEveryOtherColumn excluded even baseline");

    // (d) FirstAndLastLinear & OlsLinearWithX: excluding first 2 baseline rows of `Alfa` must fail naming `Alfa` (or the rows).
    let mut s_lin = table("xy", &["Alfa"], 6, 1);
    ok_cmd(&mut s_lin, "table.setXCells", json!({ "sheet_id": "d", "start_row": 0, "values": [1, 2, 3, 4, 5, 6] }));
    fill(&mut s_lin, 6, 1, 1, |r, _, _| json!(5.0 + (r + 1) as f64 * 3.0));
    run_all(
        &mut s_lin,
        "transform.run",
        &[
            (
                "rb-fl",
                json!({ "kind": "remove_baseline", "baseline_kind": { "FirstAndLastLinear": { "first_k": 2, "last_k": 2 } }, "operation": "difference" }),
            ),
            (
                "rb-ols",
                json!({ "kind": "remove_baseline", "baseline_kind": { "OlsLinearWithX": { "first_k": 2, "last_k": 2 } }, "operation": "difference" }),
            ),
        ],
    );
    ok_cmd(&mut s_lin, "table.excludeCells", json!({ "sheet_id": "d", "cells": [{ "row": 0, "col": 0 }, { "row": 1, "col": 0 }], "excluded": true }));
    for id in ["rb-fl", "rb-ols"] {
        assert_fails_naming(&s_lin, id, "Alfa", "F51(d): RemoveBaseline linear baseline excluded first_k rows");
    }
}

/// F58: `KaplanMeier` on a 3-cohort `Survival` table with `Dunnett { control_column: 2 }` or
/// `selected_pairs: [[0, 2]]` must fail naming `"High"` when `"High"` is excluded (dropping active
/// cohorts from 3 to 2) OR fail when `"High"` is deleted via `table.deleteColumns`.
#[test]
fn f58_kaplan_meier_survival_table_fails_on_excluded_or_deleted_cohort_when_dropping_to_two() {
    let mk_surv = || {
        let mut s = Session::new();
        ok_cmd(
            &mut s,
            "table.importCsv",
            json!({
                "sheet_id": "d",
                "archetype": "survival",
                "csv": "Time,Control,Low,High\n2,1,,\n4,1,,\n6,0,,\n8,1,,\n10,1,,\n3,,1,\n5,,1,\n7,,0,\n9,,1,\n11,,1,\n1,,,1\n3,,,1\n5,,,1\n7,,,0\n9,,,1\n"
            }),
        );
        run_all(
            &mut s,
            "stats.run",
            &[
                ("km-ctrl", json!({ "kind": "kaplan_meier", "multiplicity": "dunnett", "control_column": 2 })),
                ("km-pair", json!({ "kind": "kaplan_meier", "multiplicity": "bonferroni", "selected_pairs": [[0, 2]] })),
            ],
        );
        assert_eq!(rs(&s, "km-ctrl").status, ResultStatus::UpToDate);
        assert_eq!(rs(&s, "km-pair").status, ResultStatus::UpToDate);
        s
    };

    // (a) Excluding all cells of `High` (col 2) drops active cohorts 3 -> 2; MUST fail naming `High`.
    let mut s_excl = mk_surv();
    exclude_col(&mut s_excl, "d", 2, 15, 1);
    assert_fails_naming(&s_excl, "km-ctrl", "High", "F58(a): Survival KM excluded Dunnett control (3 -> 2 cohorts)");
    assert_fails_naming(&s_excl, "km-pair", "High", "F58(a): Survival KM excluded selected_pairs member (3 -> 2 cohorts)");

    // (b) Deleting col 2 (`High`) poisons control_column / selected_pairs; MUST fail (never silently compare Control vs Low).
    let mut s_del = mk_surv();
    let del = ok_cmd(&mut s_del, "table.deleteColumns", json!({ "sheet_id": "d", "col": 2 }));
    assert!(del.warnings.iter().any(|w| w.contains("High")), "F58(b): deleteColumns warning must name `High`: {:?}", del.warnings);
    for id in ["km-ctrl", "km-pair"] {
        assert!(
            matches!(rs(&s_del, id).status, ResultStatus::Failed { .. }),
            "F58(b): deleting referenced cohort `High` on 3-cohort Survival KM must fail `{id}`, got {:?}",
            rs(&s_del, id).status
        );
    }
}

/// F63: `Normalize` (`FirstRow`/`LastRow`) must reject `sortRows`/`reverseRows` that alter the
/// boundary rows; `RemoveBaseline` `OlsLinearWithX` must reject overlapping-window reverses and
/// non-blank `paste` (`insert_rows` / `append_rows`) shifting boundary windows; and multi-column
/// `ColumnsRowWise`, `ColumnsMean`, and `FirstAndLastLinear` must fail naming any excluded
/// baseline column or excluded leading window.
#[test]
fn f63_normalize_and_remove_baseline_boundary_windows_and_multi_col_exclusions() {
    // (a) Normalize (FirstRow / LastRow): sortRows / reverseRows flipping 0% <-> 100% must fail with Conflict.
    let mk_norm = || {
        let mut s = table("column", &["Val"], 3, 1);
        ok_cmd(&mut s, "table.setRowTitles", json!({ "sheet_id": "d", "titles": ["Base", "Mid", "Max"] }));
        fill(&mut s, 3, 1, 1, |r, _, _| json!([10.0, 50.0, 100.0][r]));
        ok_cmd(
            &mut s,
            "transform.run",
            json!({ "sheet_id": "norm-fl", "source_sheet_id": "d", "kind": "normalize", "zero_anchor": "FirstRow", "hundred_anchor": "LastRow" }),
        );
        s
    };
    let mut sn_rev = mk_norm();
    let rev_err =
        sn_rev.execute("table.reverseRows", json!({ "sheet_id": "d" })).expect_err("F63(a): reverseRows must reject Normalize FirstRow/LastRow flip");
    assert_eq!(rev_err.code, ErrorCode::Conflict, "F63(a): expected Conflict on reverseRows, got {rev_err}");
    let mut sn_sort = mk_norm();
    let sort_err = sn_sort
        .execute("table.sortRows", json!({ "sheet_id": "d", "by": "column", "col": 0, "direction": "desc" }))
        .expect_err("F63(a): sortRows desc must reject Normalize FirstRow/LastRow flip");
    assert_eq!(sort_err.code, ErrorCode::Conflict, "F63(a): expected Conflict on sortRows, got {sort_err}");

    // (b) RemoveBaseline OlsLinearWithX with overlapping first_k + last_k > total must still reject reverseRows.
    let mut s_ov = table("xy", &["Alfa"], 5, 1);
    ok_cmd(&mut s_ov, "table.setXCells", json!({ "sheet_id": "d", "start_row": 0, "values": [1, 2, 3, 4, 5] }));
    fill(&mut s_ov, 5, 1, 1, |r, _, _| json!(10.0 + r as f64 * 4.0));
    ok_cmd(
        &mut s_ov,
        "transform.run",
        json!({
            "sheet_id": "rb-ov",
            "source_sheet_id": "d",
            "kind": "remove_baseline",
            "baseline_kind": { "OlsLinearWithX": { "first_k": 3, "last_k": 3 } },
            "operation": "difference"
        }),
    );
    let ov_err = s_ov
        .execute("table.reverseRows", json!({ "sheet_id": "d" }))
        .expect_err("F63(b): reverseRows must reject overlapping OlsLinearWithX (3+3 > 5)");
    assert_eq!(ov_err.code, ErrorCode::Conflict, "F63(b): expected Conflict on overlapping OlsLinearWithX reverseRows, got {ov_err}");

    // (c) RemoveBaseline OlsLinearWithX must reject non-blank table.paste InsertRows and AppendRows shifting baseline windows.
    let mk_ols = || {
        let mut s = table("xy", &["Alfa"], 6, 1);
        ok_cmd(&mut s, "table.setXCells", json!({ "sheet_id": "d", "start_row": 0, "values": [1, 2, 3, 4, 5, 6] }));
        fill(&mut s, 6, 1, 1, |r, _, _| json!(5.0 + r as f64 * 2.0));
        ok_cmd(
            &mut s,
            "transform.run",
            json!({
                "sheet_id": "rb-ols",
                "source_sheet_id": "d",
                "kind": "remove_baseline",
                "baseline_kind": { "OlsLinearWithX": { "first_k": 2, "last_k": 2 } },
                "operation": "difference"
            }),
        );
        s
    };
    let mut s_ins = mk_ols();
    let ins_err = s_ins
        .execute("table.paste", json!({ "sheet_id": "d", "mode": "insert_rows", "start_row": 0, "rows": [[0.5, 999.0]] }))
        .expect_err("F63(c1): non-blank paste InsertRows at row 0 must reject OlsLinearWithX window shift");
    assert_eq!(ins_err.code, ErrorCode::Conflict, "F63(c1): expected Conflict, got {ins_err}");
    let mut s_app = mk_ols();
    let app_err = s_app
        .execute("table.paste", json!({ "sheet_id": "d", "mode": "append_rows", "rows": [[9.5, 999.0]] }))
        .expect_err("F63(c2): non-blank paste AppendRows must reject OlsLinearWithX trailing window shift");
    assert_eq!(app_err.code, ErrorCode::Conflict, "F63(c2): expected Conflict, got {app_err}");

    // (d) Multi-column ColumnsRowWise([0, 1]) & ColumnsMean([0, 1]): excluding `BlankA` while `BlankB` stays active must fail naming `BlankA`.
    let mut sm = table("column", &["BlankA", "BlankB", "Sample"], 4, 1);
    fill(&mut sm, 4, 3, 1, |r, c, _| json!(10.0 + r as f64 * 2.0 + c as f64 * 5.0));
    run_all(
        &mut sm,
        "transform.run",
        &[
            ("rb-rw", json!({ "kind": "remove_baseline", "baseline_kind": { "ColumnsRowWise": [0, 1] }, "operation": "difference" })),
            ("rb-cm", json!({ "kind": "remove_baseline", "baseline_kind": { "ColumnsMean": [0, 1] }, "operation": "difference" })),
        ],
    );
    exclude_col(&mut sm, "d", 0, 4, 1);
    assert_fails_naming(&sm, "rb-rw", "BlankA", "F63(d): multi-col ColumnsRowWise excluded BlankA");
    assert_fails_naming(&sm, "rb-cm", "BlankA", "F63(d): multi-col ColumnsMean excluded BlankA");

    // (e) Multi-column FirstAndLastLinear: excluding row 0 of `ColA` while `ColB` stays active must fail naming `ColA`.
    let mut sfl = table("column", &["ColA", "ColB"], 4, 1);
    fill(&mut sfl, 4, 2, 1, |r, c, _| json!(10.0 + r as f64 * 3.0 + c as f64 * 7.0));
    ok_cmd(
        &mut sfl,
        "transform.run",
        json!({
            "sheet_id": "rb-fl2",
            "source_sheet_id": "d",
            "kind": "remove_baseline",
            "baseline_kind": { "FirstAndLastLinear": { "first_k": 1, "last_k": 1 } },
            "operation": "difference"
        }),
    );
    ok_cmd(&mut sfl, "table.excludeCells", json!({ "sheet_id": "d", "cells": [{ "row": 0, "col": 0 }], "excluded": true }));
    assert_fails_naming(&sfl, "rb-fl2", "ColA", "F63(e): multi-col FirstAndLastLinear excluded row 0 of ColA");
}
